use super::*;
use crate::relay::{
    Reply, Request, auth,
    client::{Session, SyncError, receive},
    open, send,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use std::{
    io::{BufRead, Write},
    path::Path,
};
use zeroize::Zeroizing;

const NO_KEY: &str = "missing relay wrapping key. Enroll this device before using thread membership";
const DENIED: &str = "thread membership change refused. Check grants, device approval and current epoch";
const UNSEEN: &str = "the devices of this thread changed since they were shown. Nobody was let in, and its key is the same. Compare them again";
const MISMATCH: &str = "fingerprint mismatch. Compare the full fingerprints independently";

pub enum Membership<'a> {
    Init { org: &'a str, thread: &'a str },
    List { org: &'a str, thread: &'a str },
    Invite { org: &'a str, thread: &'a str, account: &'a str, fingerprint: &'a str },
    Accept { org: &'a str, thread: &'a str, issuer_fingerprint: &'a str },
    Rotate { org: &'a str, thread: &'a str },
    /// Rotate to exactly the devices with these fingerprints, which the person was shown: who stays and who comes in.
    /// Anything else fails and changes nothing.
    Admit { org: &'a str, thread: &'a str, devices: &'a [String] },
    /// Send the held drafts to the audience of this epoch and head, which the person was shown ([`Drafts`]), or to the
    /// one this device last saw. Any other fails and re-seals nothing.
    ///
    /// [`Drafts`]: crate::relay::ui::Drafts
    Confirm { org: &'a str, thread: &'a str, reviewed: Option<(u32, &'a str)> },
}

impl<'a> Membership<'a> {
    pub(in crate::relay) fn parse(args: &[&'a str]) -> Option<Self> {
        match args {
            ["init", org, thread] if auth::name_ok(org) && auth::name_ok(thread) => Some(Self::Init { org, thread }),
            ["list", org, thread] if auth::name_ok(org) && auth::name_ok(thread) => Some(Self::List { org, thread }),
            ["confirm", org, thread] if auth::name_ok(org) && auth::name_ok(thread) => {
                Some(Self::Confirm { org, thread, reviewed: None })
            }
            ["confirm", org, thread, epoch, head]
                if auth::name_ok(org) && auth::name_ok(thread) && client::hex(head, 64) =>
            {
                Some(Self::Confirm { org, thread, reviewed: Some((epoch.parse().ok()?, head)) })
            }
            ["invite", org, thread, account, fp]
                if auth::name_ok(org) && auth::name_ok(thread) && auth::name_ok(account) && client::hex(fp, 64) =>
            {
                Some(Self::Invite { org, thread, account, fingerprint: fp })
            }
            ["accept", org, thread, fp] if auth::name_ok(org) && auth::name_ok(thread) && client::hex(fp, 64) => {
                Some(Self::Accept { org, thread, issuer_fingerprint: fp })
            }
            _ => None,
        }
    }
}

pub(in crate::relay) fn parse_rotate<'a>(args: &[&'a str]) -> Option<(&'a str, &'a str, Option<Vec<&'a str>>)> {
    match args {
        ["rotate", org, thread] if auth::name_ok(org) && auth::name_ok(thread) => Some((org, thread, None)),
        ["rotate", org, thread, "--admit", fps @ ..]
            if auth::name_ok(org)
                && auth::name_ok(thread)
                && !fps.is_empty()
                && fps.iter().all(|fp| client::hex(fp, 64))
                && fps.iter().copied().collect::<BTreeSet<_>>().len() == fps.len() =>
        {
            Some((org, thread, Some(fps.to_vec())))
        }
        _ => None,
    }
}

fn ask(command: Command, input: &mut impl BufRead, out: &mut impl Write) -> Result<Reply, SyncError> {
    send(out, &Request::Membership(command))?;
    match receive(input)? {
        Reply::Unauthorized => Err(SyncError::Refused),
        Reply::Forbidden => Err(DENIED.into()),
        Reply::Invalid => Err("invalid thread membership request".into()),
        reply => Ok(reply),
    }
}

fn fetch(
    origin: &str,
    org: &str,
    thread: &str,
    me: &roster::Device,
    wrap: &keys::Secret,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<ThreadHistory, SyncError> {
    let mut history = ThreadHistory::default();
    loop {
        let after = history.epoch();
        let Reply::Membership { entry } =
            ask(Command::Read { org: org.into(), thread: thread.into(), after }, input, out)?
        else {
            return Err(INVALID.into());
        };
        let Some(entry) = entry else { return Ok(history) };
        history.apply(origin, org, thread, &entry, crate::notes::now())?;
        verify_my_envelope(&entry, me, wrap)?;
    }
}

fn pinned_epoch(root: &Path, session: &Session, log: &str) -> Result<u32, String> {
    let name = session.copy_name(log)?;
    if !root.join("relay").join(&name).exists() {
        return Ok(0);
    }
    let db = open(root, &name, client::OUTBOX)?;
    db.query_row("SELECT epoch FROM thread_pin WHERE log=?1", [log], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())
        .map(|e| e.unwrap_or(0))
}

/// Pin `history` if it extends the local chain. Returns `Ok(false)` when another local connection
/// advanced `thread_pin` while this fetch was in flight and `history` is a verified prefix at or
/// past `observed_before`, leaving the newer local pin intact instead of falsely quarantining.
fn pin(
    root: &Path,
    session: &Session,
    log: &str,
    observed_before: u32,
    history: &ThreadHistory,
) -> Result<bool, String> {
    let name = session.copy_name(log)?;
    if history.heads.is_empty() && !root.join("relay").join(&name).exists() {
        return Ok(true);
    }
    let mut db = open(root, &name, client::OUTBOX)?;
    let sql = |e: rusqlite::Error| e.to_string();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    let last: Option<(u32, String, bool)> = tx
        .query_row("SELECT epoch,digest,quarantined FROM thread_pin WHERE log=?1", [log], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()
        .map_err(sql)?;
    if let Some((epoch, digest, quarantined)) = last {
        if quarantined {
            return Err(format!(
                "thread {log} is quarantined after a rollback or split view. Preserve the database and inspect before resuming"
            ));
        }
        if history.epoch() < epoch {
            let is_prefix = history.epoch() >= observed_before
                && (history.heads.is_empty()
                    || tx
                        .query_row(
                            "SELECT digest FROM thread_membership_events WHERE log=?1 AND epoch=?2",
                            params![log, history.epoch()],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()
                        .map_err(sql)?
                        .as_deref()
                        == Some(history.head()));
            if is_prefix {
                return Ok(false);
            }
            tx.execute("UPDATE thread_pin SET quarantined=1 WHERE log=?1", [log]).map_err(sql)?;
            tx.commit().map_err(sql)?;
            return Err(
                "thread membership rolled back or diverged; thread quarantined. Preserve the database and verify the relay"
                    .into(),
            );
        }
        if epoch == 0 || history.heads.get(epoch as usize - 1) != Some(&digest) {
            tx.execute("UPDATE thread_pin SET quarantined=1 WHERE log=?1", [log]).map_err(sql)?;
            tx.commit().map_err(sql)?;
            return Err(
                "thread membership rolled back or diverged; thread quarantined. Preserve the database and verify the relay"
                    .into(),
            );
        }
    }
    if !history.heads.is_empty() {
        for (entry, digest) in history.entries.iter().zip(history.heads.iter()) {
            let raw = serde_json::to_string(entry).map_err(|_| INVALID.to_owned())?;
            tx.execute(
                "INSERT OR IGNORE INTO thread_membership_events(log,epoch,digest,entry) VALUES(?1,?2,?3,?4)",
                params![log, entry.change.epoch, digest, raw],
            )
            .map_err(sql)?;
        }
        tx.execute(
            "INSERT INTO thread_pin(log,epoch,digest,quarantined) VALUES(?1,?2,?3,0)
             ON CONFLICT(log) DO UPDATE SET epoch=excluded.epoch,digest=excluded.digest",
            params![log, history.epoch(), history.head()],
        )
        .map_err(sql)?;
    }
    tx.commit().map_err(sql)?;
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn fetch_and_pin(
    session: &Session,
    root: &Path,
    org: &str,
    thread: &str,
    log: &str,
    me: &roster::Device,
    wrap: &keys::Secret,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<(u32, ThreadHistory), SyncError> {
    let before = pinned_epoch(root, session, log)?;
    let history = fetch(&session.origin, org, thread, me, wrap, input, out)?;
    if !pin(root, session, log, before, &history)? {
        let db = open(root, &session.copy_name(log)?, client::OUTBOX)?;
        let (newer, quarantined) = load_local_history(&db, &session.origin, log, me, wrap)?;
        if quarantined {
            return Err(format!(
                "thread {log} is quarantined after a rollback or split view. Preserve the database and inspect before resuming"
            )
            .into());
        }
        return Ok((before, newer));
    }
    Ok((before, history))
}

pub(in crate::relay) fn quarantine(db: &mut rusqlite::Connection, log: &str) -> Result<(), String> {
    let sql = |e: rusqlite::Error| e.to_string();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    tx.execute("UPDATE thread_pin SET quarantined=1 WHERE log=?1", [log]).map_err(sql)?;
    tx.commit().map_err(sql)
}

pub(in crate::relay) fn load_local_history(
    db: &rusqlite::Connection,
    origin: &str,
    log: &str,
    me: &roster::Device,
    wrap: &keys::Secret,
) -> Result<(ThreadHistory, bool), String> {
    let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
    let sql = |e: rusqlite::Error| e.to_string();
    let pinned: Option<(u32, String, bool)> = db
        .query_row("SELECT epoch,digest,quarantined FROM thread_pin WHERE log=?1", [log], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()
        .map_err(sql)?;
    let Some((pin_epoch, pin_digest, quarantined)) = pinned.filter(|(e, _, _)| *e > 0) else {
        return Err(format!(
            "thread {log} has no verified signed membership locally; run mallee relay membership init or sync first"
        ));
    };
    let mut history = ThreadHistory::default();
    let mut stmt = db
        .prepare("SELECT epoch,digest,entry FROM thread_membership_events WHERE log=?1 ORDER BY epoch")
        .map_err(sql)?;
    let rows = stmt
        .query_map([log], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
        .map_err(sql)?;
    let now = crate::notes::now();
    for row in rows {
        let (epoch, digest, raw) = row.map_err(sql)?;
        let entry: Entry = serde_json::from_str(&raw).map_err(|_| INVALID.to_owned())?;
        history.apply(origin, org, thread, &entry, now)?;
        if history.epoch() != epoch || history.head() != digest {
            return Err("local signed membership history is inconsistent".into());
        }
        verify_my_envelope(&entry, me, wrap)?;
    }
    if history.heads.is_empty() {
        return Err(format!(
            "local signed membership cache for {log} is missing after upgrade; run mallee relay sync {log} first"
        ));
    }
    if history.epoch() != pin_epoch || history.head() != pin_digest {
        return Err("local signed membership history does not match pin".into());
    }
    Ok((history, quarantined))
}

pub(in crate::relay) fn sync_history(
    session: &Session,
    root: &Path,
    log: &str,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<ThreadHistory, SyncError> {
    let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
    let me = session.device_record()?;
    let wrap = session.wrap.as_ref().ok_or(NO_KEY)?;
    let (_, history) = fetch_and_pin(session, root, org, thread, log, &me, wrap, input, out)?;
    if history.epoch() == 0 {
        return Err(format!(
            "thread {log} has no signed membership yet; creator must run mallee relay membership init {org} {thread}"
        )
        .into());
    }
    if !history.members.contains_key(&(me.account.clone(), me.signing.clone())) {
        return Err(DENIED.into());
    }
    Ok(history)
}

/// Confirmation callback for interactive CLI rotation prompts.
#[doc(hidden)]
pub type ConfirmRotate<'a> = &'a mut dyn FnMut(&str) -> Result<bool, String>;

impl Session {
    pub fn membership(
        &self,
        root: &Path,
        command: Membership<'_>,
        input: &mut impl BufRead,
        out: &mut impl Write,
        display: &mut impl Write,
    ) -> Result<String, SyncError> {
        let key = self.key.as_ref().ok_or(NO_KEY)?;
        let wrap = self.wrap.as_ref().ok_or(NO_KEY)?;
        let me = self.device_record()?;
        let now = crate::notes::now();
        match command {
            Membership::Init { org, thread } => {
                let log = format!("{org}/{thread}");
                let (before, mut history) = fetch_and_pin(self, root, org, thread, &log, &me, wrap, input, out)?;
                if !history.heads.is_empty() {
                    return Err("thread membership already initialized".into());
                }
                let thread_key = Zeroizing::new(auth::random()?);
                let members = vec![me.clone()];
                let (key_commit, envelopes) = seal_for(&self.origin, org, thread, "", 1, &members, &thread_key)
                    .ok_or("cannot seal thread key")?;
                let change = Change {
                    origin: self.origin.clone(),
                    org: org.into(),
                    thread: thread.into(),
                    previous: String::new(),
                    epoch: 1,
                    signer: me.signing.clone(),
                    at: now,
                    action: Action::Init { creator: me.clone() },
                    members,
                    key_commit,
                    envelopes,
                };
                let entry = Box::new(Entry::signed(change, key));
                history.apply(&self.origin, org, thread, &entry, now)?;
                verify_my_envelope(&entry, &me, wrap)?;
                if !matches!(
                    ask(Command::Commit { org: org.into(), thread: thread.into(), entry }, input, out)?,
                    Reply::Changed { .. }
                ) {
                    return Err(DENIED.into());
                }
                pin(root, self, &log, before, &history)?;
                Ok(format!("thread membership epoch {}  {}", history.epoch(), history.head()))
            }
            Membership::List { org, thread } => {
                let log = format!("{org}/{thread}");
                let (_, history) = fetch_and_pin(self, root, org, thread, &log, &me, wrap, input, out)?;
                let Reply::ThreadState { frozen, surviving, accepted, pending } =
                    ask(Command::State { org: org.into(), thread: thread.into() }, input, out)?
                else {
                    return Err(INVALID.into());
                };
                for m in history.members.values() {
                    send(
                        display,
                        &serde_json::json!({
                            "kind": "member",
                            "account": m.account,
                            "signing": m.signing,
                            "fingerprint": m.fingerprint(),
                            "current": *m == me,
                            // The relay's word. The next key leaves out whoever does not stay.
                            "stays": surviving.contains(&(m.account.clone(), m.signing.clone())),
                        }),
                    )?;
                }
                // Signed by both sides for this epoch, as `Rotate` wants it. Anything else let nobody in.
                let sound = |a: &&SignedAcceptance| {
                    a.valid(&self.origin, org, thread)
                        && a.invite.invite.previous == history.head()
                        && a.invite.invite.epoch == history.epoch()
                };
                let accepted: Vec<_> = accepted.iter().filter(sound).map(|a| &a.acceptance.target).collect();
                for p in pending {
                    // Its fingerprint covers its account ID, so comparing the one confirms the other.
                    let target = accepted.iter().find(|t| t.fingerprint() == p.fingerprint);
                    send(
                        display,
                        &serde_json::json!({
                            "kind": "invite",
                            "account": p.account,
                            "id": target.map(|t| &t.account),
                            "signing": p.signing,
                            "fingerprint": p.fingerprint,
                            "accepted": target.is_some(),
                            "expires": p.expires,
                        }),
                    )?;
                }
                send(
                    display,
                    &serde_json::json!({
                        "kind": "summary",
                        "epoch": history.epoch(),
                        "head": history.head(),
                        "frozen": frozen,
                        "creator": history.creator.as_ref().map(|c| c.fingerprint()),
                    }),
                )?;
                Ok(String::new())
            }
            Membership::Invite { org, thread, account, fingerprint } => {
                let log = format!("{org}/{thread}");
                let (_, history) = fetch_and_pin(self, root, org, thread, &log, &me, wrap, input, out)?;
                if history.heads.is_empty() {
                    return Err("thread membership not initialized".into());
                }
                let Reply::MemberDevice { device: target } = ask(
                    Command::LookupDevice {
                        org: org.into(),
                        thread: thread.into(),
                        account: account.into(),
                        fingerprint: fingerprint.into(),
                    },
                    input,
                    out,
                )?
                else {
                    return Err(DENIED.into());
                };
                if target.origin != self.origin || target.fingerprint() != fingerprint {
                    return Err(MISMATCH.into());
                }
                let invite = SignedInvite::sign(
                    Invite {
                        origin: self.origin.clone(),
                        org: org.into(),
                        thread: thread.into(),
                        previous: history.head().to_owned(),
                        epoch: history.epoch(),
                        issuer: me.clone(),
                        target,
                        expires: now + INVITE_TTL,
                    },
                    key,
                );
                if !matches!(
                    ask(
                        Command::Invite { org: org.into(), thread: thread.into(), invite: Box::new(invite) },
                        input,
                        out,
                    )?,
                    Reply::Changed { .. }
                ) {
                    return Err(DENIED.into());
                }
                Ok(format!("compare issuer fingerprint on the invited device: {}", me.fingerprint()))
            }
            Membership::Accept { org, thread, issuer_fingerprint } => {
                let Reply::Invite { invite } =
                    ask(Command::LookupInvite { org: org.into(), thread: thread.into() }, input, out)?
                else {
                    return Err(DENIED.into());
                };
                if !invite.valid(&self.origin, org, thread)
                    || invite.invite.target != me
                    || invite.invite.issuer.fingerprint() != issuer_fingerprint
                {
                    return Err(MISMATCH.into());
                }
                if invite.invite.expires <= now {
                    return Err("thread invitation has expired".into());
                }
                let digest = invite.digest();
                let Reply::Challenge { sealed } = ask(
                    Command::AcceptChallenge { org: org.into(), thread: thread.into(), invite_digest: digest.clone() },
                    input,
                    out,
                )?
                else {
                    return Err(DENIED.into());
                };
                let ctx = accept_context(&self.origin, org, thread, &digest, &me);
                let secret = sealed.open(wrap, &ctx).ok_or(DENIED)?;
                let answer = B64.encode(&secret[..]);
                let signed = SignedAcceptance::sign(*invite, now, key);
                if !matches!(
                    ask(
                        Command::Accept {
                            org: org.into(),
                            thread: thread.into(),
                            acceptance: Box::new(signed.acceptance),
                            signature: signed.signature,
                            answer,
                        },
                        input,
                        out,
                    )?,
                    Reply::Changed { .. }
                ) {
                    return Err(DENIED.into());
                }
                Ok("invitation accepted; ask a current participant to run mallee relay membership rotate".into())
            }
            Membership::Rotate { org, thread } | Membership::Admit { org, thread, .. } => {
                let log = format!("{org}/{thread}");
                let (before, mut history) = fetch_and_pin(self, root, org, thread, &log, &me, wrap, input, out)?;
                if history.heads.is_empty() {
                    return Err("thread membership not initialized".into());
                }
                let Reply::ThreadState { surviving, accepted, .. } =
                    ask(Command::State { org: org.into(), thread: thread.into() }, input, out)?
                else {
                    return Err(INVALID.into());
                };
                let surviving_set: BTreeSet<(String, String)> = surviving.into_iter().collect();
                // Take surviving devices strictly from the previously signed epoch, never mutable server keys.
                let removed: Vec<String> = history
                    .members
                    .iter()
                    .filter(|(k, _)| !surviving_set.contains(*k))
                    .map(|(_, v)| v.fingerprint())
                    .collect();
                let mut next_members: BTreeMap<(String, String), roster::Device> = history
                    .members
                    .iter()
                    .filter(|(k, _)| surviving_set.contains(*k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if !next_members.contains_key(&(me.account.clone(), me.signing.clone())) {
                    return Err(DENIED.into());
                }
                let mut joins = Vec::new();
                for acc in accepted {
                    if !acc.valid(&self.origin, org, thread)
                        || acc.invite.invite.previous != history.head()
                        || acc.invite.invite.epoch != history.epoch()
                    {
                        return Err(INVALID.into());
                    }
                    let issuer = &acc.invite.invite.issuer;
                    let ikey = (issuer.account.clone(), issuer.signing.clone());
                    if !surviving_set.contains(&ikey) || history.members.get(&ikey) != Some(issuer) {
                        return Err(INVALID.into());
                    }
                    let target = acc.acceptance.target.clone();
                    let tkey = (target.account.clone(), target.signing.clone());
                    if next_members.contains_key(&tkey) {
                        continue;
                    }
                    next_members.insert(tkey, target);
                    joins.push(acc);
                }
                let members: Vec<roster::Device> = next_members.into_values().collect();
                // Someone may have come or gone since, and the relay picks what it lists.
                if let Membership::Admit { devices: shown, .. } = &command {
                    let next: BTreeSet<String> = members.iter().map(roster::Device::fingerprint).collect();
                    if next != shown.iter().cloned().collect() {
                        return Err(UNSEEN.into());
                    }
                }
                if members.len() > MAX_MEMBERS {
                    return Err(format!("thread membership exceeds maximum of {MAX_MEMBERS} devices").into());
                }
                let next_epoch = history.epoch().checked_add(1).ok_or(INVALID)?;
                let thread_key = Zeroizing::new(auth::random()?);
                let (key_commit, envelopes) =
                    seal_for(&self.origin, org, thread, history.head(), next_epoch, &members, &thread_key)
                        .ok_or("cannot seal thread key")?;
                let change = Change {
                    origin: self.origin.clone(),
                    org: org.into(),
                    thread: thread.into(),
                    previous: history.head().to_owned(),
                    epoch: next_epoch,
                    signer: me.signing.clone(),
                    at: now.max(history.latest),
                    action: Action::Rotate { joins },
                    members,
                    key_commit,
                    envelopes,
                };
                let entry = Box::new(Entry::signed(change, key));
                history.apply(&self.origin, org, thread, &entry, now)?;
                verify_my_envelope(&entry, &me, wrap)?;
                if !matches!(
                    ask(Command::Commit { org: org.into(), thread: thread.into(), entry }, input, out)?,
                    Reply::Changed { .. }
                ) {
                    return Err(DENIED.into());
                }
                pin(root, self, &log, before, &history)?;
                let suffix = if removed.is_empty() {
                    String::new()
                } else {
                    format!("  removed={}", removed.join(","))
                };
                Ok(format!("thread membership epoch {}  {}{suffix}", history.epoch(), history.head()))
            }
            Membership::Confirm { org, thread, reviewed } => {
                let log = format!("{org}/{thread}");
                let name = self.copy_name(&log)?;
                let pinned = |db: &rusqlite::Connection| -> Result<(u32, String), String> {
                    let pin = db
                        .query_row("SELECT epoch,digest,quarantined FROM thread_pin WHERE log=?1", [&log], |r| {
                            Ok(((r.get(0)?, r.get(1)?), r.get(2)?))
                        })
                        .optional()
                        .map_err(|e| e.to_string())?;
                    match pin {
                        Some((_, true)) => Err(format!(
                            "thread {log} is quarantined after a rollback or split view. Preserve the database and inspect before resuming"
                        )),
                        pin => Ok(pin.map(|(pin, _)| pin).unwrap_or_default()),
                    }
                };
                let last = pinned(&open(root, &name, client::OUTBOX)?)?;
                let reviewed = reviewed.map_or(last, |(epoch, head)| (epoch, head.to_owned()));
                let same = |now: (u32, String)| {
                    if now == reviewed {
                        return Ok(());
                    }
                    Err(format!(
                        "thread audience changed (epoch {} -> {}); inspect with mallee relay membership list {org} {thread} before confirming",
                        reviewed.0, now.0
                    ))
                };
                let history = sync_history(self, root, &log, input, out)?;
                let epoch = history.epoch();
                same((epoch, history.head().to_owned()))?;
                let new_entry = history.entries.last().ok_or(INVALID)?;
                let new_key = unwrap_epoch_key(new_entry, &me, wrap)?;
                let mut db = open(root, &name, client::OUTBOX)?;
                let sql = |e: rusqlite::Error| e.to_string();
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
                // Another connection may have learned of a newer audience meanwhile.
                same(pinned(&tx)?)?;
                let drafts: Vec<(i64, String, Vec<u8>, u32)> = {
                    let mut stmt = tx
                        .prepare("SELECT ticket,id,body,epoch FROM thread_outbox WHERE log=?1 AND epoch<>?2 ORDER BY ticket")
                        .map_err(sql)?;
                    stmt.query_map(params![log, epoch], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                        .map_err(sql)?
                        .collect::<rusqlite::Result<Vec<_>>>()
                        .map_err(sql)?
                };
                let mut updated = 0usize;
                for (ticket, id, body, draft_epoch) in drafts {
                    let opened = crate::relay::envelope::open(&body, &self.origin, org, thread, &id, &history, &me, wrap)?;
                    if opened.header.epoch != draft_epoch
                        || opened.header.author != me.account
                        || opened.header.device != me.signing
                    {
                        return Err("cannot re-seal held draft: unexpected author or epoch".into());
                    }
                    let plaintext = opened.plaintext.ok_or("cannot decrypt held draft for re-sealing")?;
                    // (made anew for who reads now: a shared thread asks its share first)
                    crate::relay::share::gate(&tx, &log, history.members.values(), &plaintext)?;
                    let resealed = crate::relay::envelope::seal(
                        &self.origin,
                        org,
                        thread,
                        epoch,
                        &id,
                        &me,
                        &new_key,
                        key,
                        &plaintext,
                    )?;
                    tx.execute(
                        "UPDATE thread_outbox SET body=?1, epoch=?2 WHERE ticket=?3",
                        params![resealed, epoch, ticket],
                    )
                    .map_err(sql)?;
                    updated += 1;
                }
                tx.commit().map_err(sql)?;
                Ok(format!("confirmed {updated} held draft(s) for {log} at epoch {epoch}"))
            }
        }
    }

    /// CLI rotation: list every waiting accepted device with its account and full grouped fingerprint,
    /// ask on a terminal (or refuse without one and print the `--admit` command), then commit through
    /// [`Membership::Admit`] for exactly the confirmed device set.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn rotate_with(
        &self,
        root: &Path,
        org: &str,
        thread: &str,
        admit: Option<&[&str]>,
        remote: Option<&str>,
        stdio: bool,
        input: &mut impl BufRead,
        out: &mut impl Write,
        display: &mut impl Write,
        confirm: Option<ConfirmRotate<'_>>,
    ) -> Result<String, SyncError> {
        let wrap = self.wrap.as_ref().ok_or(NO_KEY)?;
        let me = self.device_record()?;
        let log = format!("{org}/{thread}");
        let (_, history) = fetch_and_pin(self, root, org, thread, &log, &me, wrap, input, out)?;
        if history.heads.is_empty() {
            return Err("thread membership not initialized".into());
        }
        let Reply::ThreadState { surviving, accepted, pending, .. } =
            ask(Command::State { org: org.into(), thread: thread.into() }, input, out)?
        else {
            return Err(INVALID.into());
        };
        let surviving_set: BTreeSet<(String, String)> = surviving.into_iter().collect();
        let next_surviving: BTreeMap<(String, String), roster::Device> = history
            .members
            .iter()
            .filter(|(k, _)| surviving_set.contains(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if !next_surviving.contains_key(&(me.account.clone(), me.signing.clone())) {
            return Err(DENIED.into());
        }
        let mut stays: Vec<(String, String, bool)> = next_surviving
            .values()
            .map(|d| (d.fingerprint(), d.account.clone(), *d == me))
            .collect();
        stays.sort_by(|a, b| a.0.cmp(&b.0));
        let mut left_out: Vec<(String, String)> = history
            .members
            .iter()
            .filter(|(k, _)| !surviving_set.contains(*k))
            .map(|(_, d)| (d.fingerprint(), d.account.clone()))
            .collect();
        left_out.sort_by(|a, b| a.0.cmp(&b.0));
        struct WaitingDevice {
            account: String,
            name: Option<String>,
            issuer_account: String,
            issuer_fingerprint: String,
            issuer_is_me: bool,
        }
        let mut waiting: BTreeMap<String, WaitingDevice> = BTreeMap::new();
        for acc in accepted {
            if !acc.valid(&self.origin, org, thread)
                || acc.invite.invite.previous != history.head()
                || acc.invite.invite.epoch != history.epoch()
            {
                return Err(INVALID.into());
            }
            let issuer = &acc.invite.invite.issuer;
            let ikey = (issuer.account.clone(), issuer.signing.clone());
            if !surviving_set.contains(&ikey) || history.members.get(&ikey) != Some(issuer) {
                return Err(INVALID.into());
            }
            let target = &acc.acceptance.target;
            let tkey = (target.account.clone(), target.signing.clone());
            if next_surviving.contains_key(&tkey) {
                continue;
            }
            let fp = target.fingerprint();
            let name = pending
                .iter()
                .find(|p| p.fingerprint == fp)
                .map(|p| p.account.as_str())
                .filter(|n| auth::name_ok(n))
                .map(str::to_owned);
            waiting.entry(fp).or_insert_with(|| WaitingDevice {
                account: target.account.clone(),
                name,
                issuer_account: issuer.account.clone(),
                issuer_fingerprint: issuer.fingerprint(),
                issuer_is_me: *issuer == me,
            });
        }
        let mut listing = format!("New key audience for {log} (epoch {} -> {}):\n", history.epoch(), history.epoch() + 1);
        listing.push_str(&format!("Stays ({}):\n", stays.len()));
        for (fp, account, is_me) in &stays {
            if *is_me {
                listing.push_str(&format!("  this device (account {account})\n"));
            } else {
                listing.push_str(&format!("  account {account}\n"));
            }
            listing.push_str(&format!("    {}\n", crate::relay::ui::grouped(fp)));
        }
        if !left_out.is_empty() {
            listing.push_str(&format!("Left out ({}):\n", left_out.len()));
            for (fp, account) in &left_out {
                listing.push_str(&format!("  account {account}\n"));
                listing.push_str(&format!("    {}\n", crate::relay::ui::grouped(fp)));
            }
        }
        if !waiting.is_empty() {
            listing.push_str(&format!("Waiting to admit ({}):\n", waiting.len()));
            for (fp, dev) in &waiting {
                match &dev.name {
                    Some(name) => {
                        listing.push_str(&format!("  {name} (relay-supplied name, not signed; account {})\n", dev.account));
                    }
                    None => listing.push_str(&format!("  account {}\n", dev.account)),
                }
                listing.push_str(&format!("    {}\n", crate::relay::ui::grouped(fp)));
                let by = if dev.issuer_is_me {
                    format!("this device (account {})", dev.issuer_account)
                } else {
                    format!("account {}", dev.issuer_account)
                };
                listing.push_str(&format!(
                    "    invited by {by} (signed): {}\n",
                    crate::relay::ui::grouped(&dev.issuer_fingerprint)
                ));
            }
        }
        let surviving_fps: BTreeSet<String> = stays.iter().map(|(fp, _, _)| fp.clone()).collect();
        let waiting_fps: BTreeSet<String> = waiting.keys().cloned().collect();
        match admit {
            Some(named) => {
                let named_fps: BTreeSet<String> = named.iter().map(|s| (*s).to_owned()).collect();
                if named_fps != waiting_fps {
                    if named_fps.is_subset(&surviving_fps) {
                        return Err(format!(
                            "the named device(s) are already members of {log} at epoch {} (a previous rotation may have committed). The relay now has {} member(s) and {} waiting device(s); this call made no change",
                            history.epoch(),
                            next_surviving.len(),
                            waiting_fps.len()
                        )
                        .into());
                    }
                    return Err(format!(
                        "waiting devices for {log} do not match --admit: the relay now has {} waiting device(s) at epoch {}. Compare them again; this call made no change",
                        waiting_fps.len(),
                        history.epoch()
                    )
                    .into());
                }
                write!(display, "{listing}").map_err(|e| e.to_string())?;
            }
            None => match confirm {
                Some(ask_user) => {
                    let prompt = if waiting.is_empty() {
                        format!(
                            "{listing}Compare who stays and who is left out. Issue the new key for these devices in {log}? [y/N]: "
                        )
                    } else {
                        format!(
                            "{listing}Names come from the relay and are not signed. Compare every fingerprint independently. Issue the new key for these devices in {log}? [y/N]: "
                        )
                    };
                    if !ask_user(&prompt)? {
                        return Err("aborted; the thread key is unchanged".into());
                    }
                }
                None if !waiting.is_empty() => {
                    let fps: Vec<&str> = waiting.keys().map(String::as_str).collect();
                    let mut cmd = format!("mallee relay membership rotate {org} {thread} --admit {}", fps.join(" "));
                    if let Some(remote) = remote {
                        cmd.push_str(&format!(" --remote {remote}"));
                    } else if stdio {
                        cmd.push_str(" --stdio");
                    }
                    return Err(format!(
                        "{listing}Names come from the relay and are not signed. Refusing to admit waiting devices without a terminal. Compare every fingerprint independently, then run:\n  {cmd}"
                    )
                    .into());
                }
                None => {
                    write!(display, "{listing}").map_err(|e| e.to_string())?;
                }
            },
        }
        let mut expected: Vec<String> = next_surviving.values().map(roster::Device::fingerprint).collect();
        expected.extend(waiting.into_keys());
        self.membership(root, Membership::Admit { org, thread, devices: &expected }, input, out, display)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use std::{io, os::unix::fs::PermissionsExt};

    fn make_session(seed: u8) -> (Session, SigningKey, roster::Device, keys::Secret) {
        let key = SigningKey::from_bytes(&[seed; 32]);
        let wrap = Zeroizing::new([seed.wrapping_add(10); 32]);
        let origin = "a".repeat(32);
        let account = "b".repeat(32);
        let me = roster::Device {
            origin: origin.clone(),
            account: account.clone(),
            signing: crate::relay::device::public(&key),
            wrapping: keys::public(&wrap),
        };
        let session = Session {
            origin,
            user: crate::relay::auth::Identity { account, name: "ada".into(), expires: i64::MAX },
            token: "c".repeat(64),
            key: Some(key.clone()),
            new_key: false,
            root: None,
            wrap: Some(wrap.clone()),
        };
        (session, key, me, wrap)
    }

    fn extend(
        history: &mut ThreadHistory,
        session: &Session,
        key: &SigningKey,
        me: &roster::Device,
        wrap: &keys::Secret,
        thread_key: [u8; 32],
        at: i64,
    ) {
        let epoch = history.epoch() + 1;
        let members = vec![me.clone()];
        let (key_commit, envelopes) =
            seal_for(&session.origin, "lab", "l", history.head(), epoch, &members, &Zeroizing::new(thread_key)).unwrap();
        let action = if epoch == 1 { Action::Init { creator: me.clone() } } else { Action::Rotate { joins: vec![] } };
        let change = Change {
            origin: session.origin.clone(),
            org: "lab".into(),
            thread: "l".into(),
            previous: history.head().to_owned(),
            epoch,
            signer: me.signing.clone(),
            at,
            action,
            members,
            key_commit,
            envelopes,
        };
        let entry = Entry::signed(change, key);
        history.apply(&session.origin, "lab", "l", &entry, at).unwrap();
        verify_my_envelope(&entry, me, wrap).unwrap();
    }

    fn pin_state(root: &Path, session: &Session, log: &str) -> (u32, bool) {
        let db = open(root, &session.copy_name(log).unwrap(), client::OUTBOX).unwrap();
        db.query_row("SELECT epoch,quarantined FROM thread_pin WHERE log=?1", [log], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    }

    #[test]
    fn pin_allows_stale_concurrent_prefix_but_quarantines_rollbacks_and_forks() {
        let (session, key, me, wrap) = make_session(7);
        let now = crate::notes::now();
        let mut e3 = ThreadHistory::default();
        extend(&mut e3, &session, &key, &me, &wrap, [1; 32], now - 30);
        extend(&mut e3, &session, &key, &me, &wrap, [2; 32], now - 20);
        extend(&mut e3, &session, &key, &me, &wrap, [3; 32], now - 10);
        let prefix = |n: usize| {
            let mut h = ThreadHistory::default();
            for entry in &e3.entries[..n] {
                let raw = serde_json::to_string(entry).unwrap();
                let copy: Entry = serde_json::from_str(&raw).unwrap();
                h.apply(&session.origin, "lab", "l", &copy, now).unwrap();
            }
            h
        };
        let e1 = prefix(1);
        let e2 = prefix(2);
        let mut fork2 = prefix(1);
        extend(&mut fork2, &session, &key, &me, &wrap, [9; 32], now - 19);

        let dir = || {
            let d = tempfile::tempdir().unwrap();
            std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
            d
        };

        // 1. Concurrent stale fetch (observed epoch 1, another connection pinned epoch 2): keep epoch 2, no quarantine.
        let home = dir();
        assert!(pin(home.path(), &session, "lab/l", 0, &e1).unwrap());
        assert!(pin(home.path(), &session, "lab/l", 1, &e2).unwrap());
        assert!(!pin(home.path(), &session, "lab/l", 1, &e1).unwrap());
        assert_eq!(pin_state(home.path(), &session, "lab/l"), (2, false));

        // 2. Concurrent pre-init fetch (observed epoch 0, another connection pinned epoch 1): keep epoch 1, no quarantine.
        let home = dir();
        assert!(pin(home.path(), &session, "lab/l", 0, &e1).unwrap());
        assert!(!pin(home.path(), &session, "lab/l", 0, &ThreadHistory::default()).unwrap());
        assert_eq!(pin_state(home.path(), &session, "lab/l"), (1, false));

        // 3. Genuine rollback (observed epoch 2 before fetch, relay returns epoch 1): quarantine.
        let home = dir();
        assert!(pin(home.path(), &session, "lab/l", 0, &e2).unwrap());
        assert!(pin(home.path(), &session, "lab/l", 2, &e1).unwrap_err().contains("quarantined"));
        assert_eq!(pin_state(home.path(), &session, "lab/l"), (2, true));

        // 4. Genuine rollback to epoch 0 (observed epoch 1 before fetch, relay returns empty): quarantine.
        let home = dir();
        assert!(pin(home.path(), &session, "lab/l", 0, &e1).unwrap());
        assert!(pin(home.path(), &session, "lab/l", 1, &ThreadHistory::default()).unwrap_err().contains("quarantined"));
        assert_eq!(pin_state(home.path(), &session, "lab/l"), (1, true));

        // 5. Concurrent divergent fork (observed epoch 1, local pin at honest e3, stale fetch returns fork2): quarantine.
        let home = dir();
        assert!(pin(home.path(), &session, "lab/l", 0, &e3).unwrap());
        assert!(pin(home.path(), &session, "lab/l", 1, &fork2).unwrap_err().contains("quarantined"));
        assert_eq!(pin_state(home.path(), &session, "lab/l"), (3, true));
    }

    /// A relay's answer, before which something else happens here.
    struct Late<F: FnMut()>(F, io::Cursor<Vec<u8>>);
    impl<F: FnMut()> io::Read for Late<F> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            (self.0)();
            self.1.read(buf)
        }
    }

    #[test]
    fn an_older_answer_is_harmless_once_and_a_rollback_when_it_comes_again() {
        let (session, key, me, wrap) = make_session(7);
        let now = crate::notes::now();
        let mut e1 = ThreadHistory::default();
        extend(&mut e1, &session, &key, &me, &wrap, [1; 32], now - 20);
        let mut answer = Vec::new();
        let entry = serde_json::from_str(&serde_json::to_string(&e1.entries[0]).unwrap()).unwrap();
        send(&mut answer, &Reply::Membership { entry: Some(entry) }).unwrap();
        send(&mut answer, &Reply::Membership { entry: None }).unwrap();
        let home = tempfile::tempdir().unwrap();
        std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(pin(home.path(), &session, "lab/l", 0, &e1).unwrap());
        let mut e2 = e1;
        extend(&mut e2, &session, &key, &me, &wrap, [2; 32], now - 10);
        let fetched = |meanwhile: &mut dyn FnMut()| {
            let mut input = io::BufReader::new(Late(meanwhile, io::Cursor::new(answer.clone())));
            fetch_and_pin(&session, home.path(), "lab", "l", "lab/l", &me, &wrap, &mut input, &mut io::sink())
        };
        // Another connection pins epoch 2 while epoch 1 is on its way: go on with epoch 2, never with the old one.
        let mut other = Some(|| assert!(pin(home.path(), &session, "lab/l", 1, &e2).unwrap()));
        let (before, history) = fetched(&mut || other.take().map_or((), |pin| pin())).ok().unwrap();
        assert_eq!((before, history.epoch(), history.head()), (1, 2, e2.head()));
        assert_eq!(pin_state(home.path(), &session, "lab/l"), (2, false));
        // The same answer to a question asked after that is the relay going back.
        assert!(fetched(&mut || ()).is_err());
        assert_eq!(pin_state(home.path(), &session, "lab/l"), (2, true));
    }
}
