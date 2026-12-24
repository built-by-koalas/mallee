use super::*;
use crate::relay::{
    Reply, Request, auth,
    client::{DeviceSource, Session, SyncError, receive},
    keychain, open, send,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use std::{
    io::{BufRead, Write},
    path::Path,
};
use zeroize::Zeroizing;

const NO_KEY: &str = "missing relay wrapping key. Use roster fingerprint on a new device or recover the lost device";
const DENIED: &str = "roster change refused. Check the device, recovery kit and current roster";
const MISMATCH: &str = "fingerprint mismatch. Compare the full fingerprints independently";

pub enum Roster<'a> {
    Fingerprint,
    List,
    Init(&'a str),
    Request(&'a str),
    Approve(&'a str),
    Retire(&'a str),
    Renew,
    Backup,
    Check,
    Replace(&'a str),
}

impl<'a> Roster<'a> {
    pub(in crate::relay) fn parse(args: &[&'a str]) -> Option<Self> {
        match args {
            ["fingerprint"] => Some(Self::Fingerprint),
            ["list"] => Some(Self::List),
            ["backup"] => Some(Self::Backup),
            ["check"] => Some(Self::Check),
            ["renew"] => Some(Self::Renew),
            [action, fp] if client::hex(fp, 64) => Some(match *action {
                "init" => Self::Init(fp),
                "request" => Self::Request(fp),
                "approve" => Self::Approve(fp),
                "retire" => Self::Retire(fp),
                "replace" => Self::Replace(fp),
                _ => return None,
            }),
            _ => None,
        }
    }
}

pub enum Prompt<'a> {
    Save(&'a str),
    Code,
    Password,
    NewPassword,
    ConfirmPassword,
}

/// [`prompt`] for a parent that shows the kit itself: the kit goes out as one line, and is read back as one.
/// Only between private pipes, which the caller checks.
pub(in crate::relay) fn piped_prompt(p: Prompt<'_>) -> Result<Zeroizing<String>, String> {
    let Prompt::Save(kit) = p else { return prompt(p) };
    let mut out = std::io::stdout().lock();
    writeln!(out, "{kit}").and_then(|()| out.flush()).map_err(|_| "cannot hand over the kit")?;
    // Long enough for the kit, so that no copy is left behind as it grows.
    let mut typed = Zeroizing::new(String::with_capacity(512));
    std::io::stdin().read_line(&mut typed).map_err(|_| "cannot read the kit back")?;
    Ok(Zeroizing::new(typed.trim_end().to_owned()))
}

pub(in crate::relay) fn prompt(p: Prompt<'_>) -> Result<Zeroizing<String>, String> {
    let text = match p {
        Prompt::Code => "Offline recovery kit: ",
        Prompt::Password => "Current Mallee password: ",
        Prompt::NewPassword => "New Mallee password: ",
        Prompt::ConfirmPassword => "Confirm new Mallee password: ",
        Prompt::Save(kit) => {
            let mut tty =
                std::fs::OpenOptions::new().write(true).open("/dev/tty").map_err(|_| "private terminal required")?;
            writeln!(tty, "Save this single-use kit offline before continuing. Keep it private.\n{kit}")
                .map_err(|_| "cannot display kit")?;
            "Confirm saved kit: "
        }
    };
    rpassword::prompt_password(text).map(Zeroizing::new).map_err(|_| "cannot prompt on the controlling terminal".into())
}

fn new_kit(
    origin: &str,
    name: &str,
    account: &str,
    prompt: &mut impl FnMut(Prompt<'_>) -> Result<Zeroizing<String>, String>,
) -> Result<String, String> {
    let key = SigningKey::from_bytes(&auth::random()?);
    let kit = Zeroizing::new(format!("mallee1.{origin}.{name}.{account}.{}", B64.encode(key.as_bytes())));
    let saved = prompt(Prompt::Save(&kit))?;
    if *kit != *saved {
        return Err("kit confirmation did not match. Nothing changed".into());
    }
    Ok(device::public(&key))
}

fn read_kit<'a>(value: &'a str, origin: &str, name: &str) -> Result<(&'a str, SigningKey), String> {
    let mut fields = value.split('.');
    if fields.next() != Some("mallee1") || fields.next() != Some(origin) || fields.next() != Some(name) {
        return Err("recovery kit does not match this relay or account".into());
    }
    let id = fields.next().filter(|id| client::hex(id, 32)).ok_or(DENIED)?;
    let seed = Zeroizing::new(B64.decode(fields.next().ok_or(DENIED)?).map_err(|_| DENIED)?);
    if fields.next().is_some() {
        return Err(DENIED.into());
    }
    Ok((id, SigningKey::from_bytes(seed.as_slice().try_into().map_err(|_| DENIED)?)))
}

fn ask(command: Command, input: &mut impl BufRead, out: &mut impl Write) -> Result<Reply, SyncError> {
    send(out, &Request::Roster(command))?;
    match receive(input)? {
        Reply::Unauthorized => Err(SyncError::Refused),
        Reply::Limited => Err("too many recovery attempts. Retry in one minute".into()),
        Reply::Forbidden => Err(DENIED.into()),
        reply => Ok(reply),
    }
}

fn fetch(origin: &str, account: &str, input: &mut impl BufRead, out: &mut impl Write) -> Result<History, SyncError> {
    let mut history = History::default();
    loop {
        let after = u32::try_from(history.heads.len()).map_err(|_| INVALID)?;
        let Reply::Roster { entry } = ask(Command::Read { after }, input, out)? else { return Err(INVALID.into()) };
        let Some(entry) = entry else { return Ok(history) };
        history.apply(origin, account, &entry, crate::notes::now())?;
    }
}

// Update only after verifying an extension of the previously observed chain. Never hold a lock across the pipe.
fn pin(root: &Path, origin: &str, account: &str, signing: &str, history: &History) -> Result<(), String> {
    if !client::hex(origin, 32) || !client::hex(account, 32) || device::public_key(signing).is_none() {
        return Err(INVALID.into());
    }
    let name = client::database(origin, account, signing);
    let mut db = open(root, &name, client::OUTBOX)?;
    let sql = |e: rusqlite::Error| e.to_string();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let last: Option<(u32, String)> = tx
        .query_row("SELECT seq,digest FROM roster_pin WHERE id=1", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(sql)?;
    if let Some((seq, digest)) = last
        && (seq == 0 || history.heads.get(seq as usize - 1) != Some(&digest))
    {
        return Err("device roster rolled back or diverged. Preserve the database and verify the relay".into());
    }
    if !history.heads.is_empty() {
        let expires = history.active.get(signing).map_or(0, |c| c.expires);
        tx.execute(
            "INSERT OR REPLACE INTO roster_pin VALUES(1,?1,?2,?3)",
            params![history.heads.len() as i64, history.head(), expires],
        )
        .map_err(sql)?;
    }
    tx.commit().map_err(sql)
}

impl Session {
    pub(in crate::relay) fn device_record(&self) -> Result<Device, String> {
        Ok(Device {
            origin: self.origin.clone(),
            account: self.user.account.clone(),
            signing: self.device()?,
            wrapping: keys::public(self.wrap.as_ref().ok_or(NO_KEY)?),
        })
    }

    pub fn fingerprint(&self) -> Result<String, String> {
        Ok(self.device_record()?.fingerprint())
    }

    pub(in crate::relay) fn check_roster(
        &self,
        input: &mut impl BufRead,
        out: &mut impl Write,
    ) -> Result<(), SyncError> {
        if let Some(root) = &self.root {
            let chain = fetch(&self.origin, &self.user.account, input, out)?;
            let device = self.device()?;
            pin(root, &self.origin, &self.user.account, &device, &chain)?;
            if let Some(claim) = chain.active.get(&device)
                && (claim.device != self.device_record()? || claim.expires <= crate::notes::now())
            {
                return Err(INVALID.into());
            }
        }
        Ok(())
    }

    /// Use after authenticating this pipe. The UI must display the kit privately and require confirmation.
    pub fn roster(
        &self,
        command: Roster<'_>,
        input: &mut impl BufRead,
        out: &mut impl Write,
        display: &mut impl Write,
        mut prompt: impl FnMut(Prompt<'_>) -> Result<Zeroizing<String>, String>,
    ) -> Result<String, SyncError> {
        let key = self.key.as_ref().ok_or(NO_KEY)?;
        if matches!(command, Roster::Fingerprint) {
            return self.fingerprint().map_err(Into::into);
        }
        let mut history = fetch(&self.origin, &self.user.account, input, out)?;
        if let Some(root) = &self.root {
            pin(root, &self.origin, &self.user.account, &self.device()?, &history)?;
        }
        if matches!(command, Roster::List) {
            let device = self.device_record().ok();
            for item in history.active.values() {
                send(
                    display,
                    &serde_json::json!({"fingerprint":item.device.fingerprint(),"signing":item.device.signing,
                    "expires":item.expires,"current":Some(&item.device)==device.as_ref(),"expired":item.expires<=crate::notes::now()}),
                )?;
            }
            send(
                display,
                &serde_json::json!({"revision":history.heads.len(),"head":history.head(), "last_recovery_or_backup":history.last_recovery}),
            )?;
            return Ok(String::new());
        }
        let device = self.device_record()?;
        let fp = device.fingerprint();
        let now = crate::notes::now();
        let expires = now + YEAR;
        let claim = Claim { device: device.clone(), expires, signature: keys::sign(key, CARD, &(&device, expires)) };
        let find = |fp: &str| history.active.values().find(|c| c.device.fingerprint() == fp).ok_or(MISMATCH);
        let backup = |p: &mut _| new_kit(&self.origin, &self.user.name, &self.user.account, p);
        if matches!(command, Roster::Backup) && find(&fp)?.expires <= now {
            return Err(DENIED.into());
        }
        if let Roster::Replace(target) = command {
            find(target)?;
            if history.used.contains(&device.signing) || history.used.contains(&device.wrapping) {
                return Err("use a new device to replace a lost key, or retire it from an approved spare".into());
            }
        }
        let mut password = None;
        let recovery = if matches!(command, Roster::Replace(_) | Roster::Backup | Roster::Check) {
            let code = prompt(Prompt::Code)?;
            let (account, code) = read_kit(&code, &self.origin, &self.user.name)?;
            if account != self.user.account || device::public(&code) != history.backup {
                return Err("kit does not match the current signed roster".into());
            }
            if matches!(command, Roster::Check) {
                return Ok("kit matches the current signed roster".into());
            }
            Some(code)
        } else {
            None
        };
        let action = match command {
            Roster::Init(_) if !history.heads.is_empty() => {
                return Err("device roster already initialized. Use roster request from a new device".into());
            }
            Roster::Init(confirmed) if confirmed == fp => {
                Some(Action::Init { claim: claim.clone(), backup: backup(&mut prompt)? })
            }
            Roster::Request(anchor) if find(anchor)?.expires <= now => {
                return Err("approving device credential has expired".into());
            }
            Roster::Request(_) => None,
            Roster::Approve(expected) => {
                let Reply::Candidate { claim } = ask(Command::Lookup { fingerprint: expected.into() }, input, out)?
                else {
                    return Err(DENIED.into());
                };
                if claim.device.fingerprint() != expected {
                    return Err(MISMATCH.into());
                }
                Some(Action::Add { claim })
            }
            Roster::Retire(target) => Some(Action::Retire { lost: find(target)?.device.signing.clone() }),
            Roster::Renew if find(&fp)?.expires >= expires => {
                return Err("already renewed. Check the device clock or retry later".into());
            }
            Roster::Renew => Some(Action::Renew { claim: claim.clone() }),
            Roster::Backup => {
                password = Some(prompt(Prompt::Password)?);
                Some(Action::Backup { backup: backup(&mut prompt)? })
            }
            Roster::Replace(target) => {
                let lost = find(target)?.device.signing.clone();
                password = Some(prompt(Prompt::Password)?);
                Some(Action::Replace { claim: claim.clone(), lost, backup: backup(&mut prompt)? })
            }
            _ => return Err(MISMATCH.into()),
        };
        let Reply::Challenge { sealed } = ask(Command::Challenge { device: device.clone() }, input, out)? else {
            return Err(DENIED.into());
        };
        let secret = sealed.open(self.wrap.as_ref().ok_or(NO_KEY)?, &device.context()).ok_or(DENIED)?;
        let answer = B64.encode(&secret[..]);
        let Some(action) = action else {
            return if matches!(ask(Command::Request { claim, answer }, input, out)?, Reply::Changed { .. }) {
                Ok(format!("compare this fingerprint on the approving device: {fp}"))
            } else {
                Err(DENIED.into())
            };
        };
        let change = Change {
            origin: self.origin.clone(),
            account: self.user.account.clone(),
            previous: history.head().to_owned(),
            at: crate::notes::now().max(history.latest),
            signer: device.signing.clone(),
            action,
        };
        let entry = Box::new(Entry::signed(change, key, recovery.as_ref()));
        history.apply(&self.origin, &self.user.account, &entry, crate::notes::now())?;
        let advice = entry
            .change
            .action
            .backup()
            .map(|_| "Keep both kits. Reconnect and use mallee relay roster check to identify the active kit");
        confirm(ask(Command::Commit { entry, answer, password }, input, out), advice)?;
        if let Some(root) = &self.root {
            pin(root, &self.origin, &self.user.account, &device.signing, &history)?;
        }
        if matches!(command, Roster::Replace(_)) {
            if let Some(root) = &self.root {
                keychain::forget(root, Some(self), keychain::Forget::Session)?;
            }
            return Ok("lost key retired and kit replaced. Sign in again".into());
        }
        Ok(format!("device roster revision {}  {}", history.heads.len(), history.head()))
    }
}

fn confirm(reply: Result<Reply, SyncError>, advice: Option<&str>) -> Result<(), SyncError> {
    match reply {
        Ok(Reply::Changed { .. }) => Ok(()),
        Err(SyncError::Other(e)) => Err(match advice {
            Some(a) => format!("{e}. {a}").into(),
            None => SyncError::Other(e),
        }),
        Err(e) => Err(e),
        _ => Err(DENIED.into()),
    }
}

pub fn recover(
    source: DeviceSource<'_>,
    name: &str,
    input: &mut impl BufRead,
    out: &mut impl Write,
    mut prompt: impl FnMut(Prompt<'_>) -> Result<Zeroizing<String>, String>,
) -> Result<String, SyncError> {
    let hello = client::hello(input)?;
    let kit = prompt(Prompt::Code)?;
    let (account, code) = read_kit(&kit, &hello.origin, name)?;
    let (root, key) = match source {
        DeviceSource::Keychain(root) => (
            Some(root),
            keychain::signing(root, &hello.origin, account)?
                .ok_or("use a previously verified device to reset a password")?,
        ),
        DeviceSource::Memory(key, _) => (None, key.clone()),
    };
    let origin = &hello.origin;
    let device = device::public(&key);
    let context = &(origin, account, &device, &hello.challenge);
    let proof = keys::sign(&code, "mallee-recovery-start-v1", context);
    let device_proof = keys::sign(&key, "mallee-recovery-device-v1", context);
    let Reply::Recovery { previous } =
        ask(Command::Recover { account: account.into(), device: device.clone(), proof, device_proof }, input, out)?
    else {
        return Err(DENIED.into());
    };
    let mut history = fetch(origin, account, input, out)?;
    if history.head() != previous || history.backup != device::public(&code) {
        return Err(DENIED.into());
    }
    if let Some(root) = root {
        pin(root, origin, account, &device, &history)?;
    }
    let password = auth::normalized_password(&prompt(Prompt::NewPassword)?).ok_or("invalid new password")?;
    if auth::normalized_password(&prompt(Prompt::ConfirmPassword)?).as_ref() != Some(&password) {
        return Err("password confirmation did not match".into());
    }
    let action =
        Action::Reset { challenge: hello.challenge.clone(), backup: new_kit(origin, name, account, &mut prompt)? };
    let change = Change {
        origin: origin.clone(),
        account: account.into(),
        signer: device.clone(),
        previous,
        at: crate::notes::now().max(history.latest),
        action,
    };
    let entry = Box::new(Entry::signed(change, &key, Some(&code)));
    history.apply(origin, account, &entry, crate::notes::now())?;
    confirm(
        ask(Command::Reset { entry, password }, input, out),
        Some(
            "Keep both kits. Sign in with the new password, or the old one if that fails, and use mallee relay roster check to identify the active kit",
        ),
    )?;
    if let Some(root) = root {
        pin(root, origin, account, &device, &history)?;
    }
    Ok("password and recovery kit replaced. Sign in again".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_history_rejects_a_restored_database_or_a_different_prefix() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let save = |heads: &[&str]| {
            let chain = History { heads: heads.iter().map(|v| v.to_string()).collect(), ..Default::default() };
            pin(
                root.path(),
                &"0".repeat(32),
                &"1".repeat(32),
                &device::public(&SigningKey::from_bytes(&[3; 32])),
                &chain,
            )
        };
        save(&["first", "second"]).unwrap();
        assert!(save(&[]).is_err());
        assert!(save(&["first"]).is_err());
        assert!(save(&["first", "replacement", "third"]).is_err());
        save(&["first", "second", "third"]).unwrap();
        assert!(save(&["first", "second"]).is_err());
    }

    #[test]
    fn check_roster_refuses_a_rolled_back_relay_history() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let origin = "0".repeat(32);
        let account = "1".repeat(32);
        let key = SigningKey::from_bytes(&[3; 32]);
        let wrap = Zeroizing::new([4; 32]);
        let now = crate::notes::now();
        let device = Device {
            origin: origin.clone(),
            account: account.clone(),
            signing: device::public(&key),
            wrapping: keys::public(&wrap),
        };
        let claim =
            |expires| Claim { signature: keys::sign(&key, CARD, &(&device, expires)), device: device.clone(), expires };
        let init = Entry::signed(
            Change {
                origin: origin.clone(),
                account: account.clone(),
                previous: String::new(),
                signer: device.signing.clone(),
                at: now,
                action: Action::Init {
                    claim: claim(now + YEAR - 100),
                    backup: device::public(&SigningKey::from_bytes(&[5; 32])),
                },
            },
            &key,
            None,
        );
        let renew = Entry::signed(
            Change {
                origin: origin.clone(),
                account: account.clone(),
                previous: init.digest(),
                signer: device.signing.clone(),
                at: now,
                action: Action::Renew { claim: claim(now + YEAR) },
            },
            &key,
            None,
        );
        let session = Session {
            origin: origin.clone(),
            user: auth::Identity { account: account.clone(), name: "ada".into(), expires: now + 3600 },
            token: "a".repeat(64),
            key: Some(key),
            new_key: false,
            root: Some(root.path().to_owned()),
            wrap: Some(wrap),
        };
        let feed = |entries: &[&Entry]| {
            let mut bytes = Vec::new();
            for entry in entries {
                writeln!(
                    bytes,
                    "{}",
                    serde_json::to_string(&Reply::Roster {
                        entry: Some(Box::new(serde_json::from_str(&serde_json::to_string(entry).unwrap()).unwrap()))
                    })
                    .unwrap()
                )
                .unwrap();
            }
            writeln!(bytes, "{}", serde_json::to_string(&Reply::Roster { entry: None }).unwrap()).unwrap();
            session.check_roster(&mut bytes.as_slice(), &mut Vec::new())
        };
        feed(&[&init, &renew]).unwrap();
        let err = feed(&[&init]).unwrap_err();
        assert!(matches!(err, SyncError::Other(m) if m.contains("rolled back or diverged")));
    }
}
