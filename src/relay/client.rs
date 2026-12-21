//! The local cursor is the last committed row. A receipt alone cannot advance it.
use super::{
    Hello, MAX_BODY, Reply, Request, VERSION, checkpoint, decode, frame, head, line, open, record, send, valid,
};
use super::{
    auth, device,
    keychain::{self, Forget},
    membership, org, roster,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::SigningKey;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

pub(super) const OUTBOX: &str = "CREATE TABLE thread_outbox(
    ticket INTEGER PRIMARY KEY, log TEXT NOT NULL, id TEXT NOT NULL, body BLOB NOT NULL,
    epoch INTEGER NOT NULL, UNIQUE(log, id)
);
CREATE INDEX outbox_fifo ON thread_outbox(log, ticket);";

pub(super) fn database(origin: &str, account: &str, signing: &str) -> String {
    format!("client-{origin}-{account}-{signing}.db")
}

const FORBIDDEN: &str = "relay access denied or no change. Check the organization, device and thread grants";
pub(super) const DENIED: &str = "relay session refused or expired; run mallee relay login";

#[derive(Debug)]
pub enum SyncError {
    Refused,
    Other(String),
}

impl<T: Into<String>> From<T> for SyncError {
    fn from(message: T) -> Self {
        Self::Other(message.into())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub(super) origin: String,
    pub(super) user: auth::Identity,
    pub(super) token: String,
    #[serde(skip)]
    pub(super) key: Option<SigningKey>,
    #[serde(skip)]
    pub(super) new_key: bool,
    #[serde(skip)]
    pub(super) root: Option<std::path::PathBuf>,
    #[serde(skip)]
    pub(super) wrap: Option<super::keys::Secret>,
}

pub(super) fn hex(s: &str, size: usize) -> bool {
    s.len() == size && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn hello(input: &mut impl BufRead) -> Result<Hello, String> {
    let hello: Hello = receive(input)?;
    if hello.relay != VERSION || !hex(&hello.origin, 32) || !hex(&hello.challenge, 64) {
        return Err("unsupported relay greeting".into());
    }
    Ok(hello)
}

fn sign_in(req: Request, input: &mut impl BufRead, out: &mut impl Write) -> Result<Reply, String> {
    send(out, &req)?;
    match receive(input)? {
        Reply::Limited => Err("too many relay attempts; retry in one minute".into()),
        Reply::Unauthorized => Err("relay refused account or password".into()),
        reply => Ok(reply),
    }
}

/// Long-lived CLI keys stay in the OS store. Embedded clients can supply their own key pair.
pub enum DeviceSource<'a> {
    Keychain(&'a Path),
    Memory(&'a SigningKey, &'a [u8; 32]),
}

impl Session {
    pub fn login(
        source: DeviceSource<'_>,
        name: &str,
        password: impl FnOnce() -> Result<String, String>,
        input: &mut impl BufRead,
        out: &mut impl Write,
    ) -> Result<Self, String> {
        let hello = hello(input)?;
        let password = password()?;
        match sign_in(Request::Login { name: name.into(), password }, input, out)? {
            Reply::Session { user, token }
                if user.name == name && auth::name_ok(name) && hex(&user.account, 32) && hex(&token, 64) =>
            {
                let mut session = Self {
                    origin: hello.origin.clone(),
                    user,
                    token,
                    key: None,
                    new_key: false,
                    root: match source {
                        DeviceSource::Keychain(root) => Some(root.to_owned()),
                        _ => None,
                    },
                    wrap: None,
                };
                let mut enroll = || -> Result<(), String> {
                    if !session.active() || session.user.expires > crate::notes::now() + auth::LIFETIME + 300 {
                        return Err("invalid session expiry. Check the relay and client clocks".into());
                    }
                    let saved = match source {
                        DeviceSource::Keychain(root) => keychain::device(root, &session)?,
                        DeviceSource::Memory(signing, _) => Some(signing.clone()),
                    };
                    session.new_key = saved.is_none();
                    session.key = Some(match saved {
                        Some(key) => key,
                        None => SigningKey::from_bytes(&auth::random()?),
                    });
                    session.wrap = match source {
                        DeviceSource::Keychain(p) => keychain::wrapping(p, &session, false)?,
                        DeviceSource::Memory(_, seed) => Some(zeroize::Zeroizing::new(*seed)),
                    };
                    session.prove(&hello, input, out).map_err(|e| match e {
                        SyncError::Refused => "relay device proof refused".into(),
                        SyncError::Other(message) => message,
                    })
                };
                if let Err(e) = enroll() {
                    session.revoke(input, out).map_err(|_| format!("{e}. Remote session revocation unconfirmed"))?;
                    return Err(e);
                }
                Ok(session)
            }
            _ => Err("unexpected relay login reply".into()),
        }
    }

    fn check_origin(&self, input: &mut impl BufRead) -> Result<Hello, String> {
        let hello = hello(input)?;
        if hello.origin != self.origin {
            return Err("different relay; no credentials sent".into());
        }
        Ok(hello)
    }

    fn prove(&self, hello: &Hello, input: &mut impl BufRead, out: &mut impl Write) -> Result<(), SyncError> {
        let key = self.key.as_ref().ok_or("missing device key. Sign out and log in again")?;
        send(out, &device::proof(hello, &self.user.account, &self.token, key))?;
        match receive(input)? {
            Reply::Ready => self.check_roster(input, out),
            Reply::Unauthorized => Err(SyncError::Refused),
            _ => Err("unexpected relay proof reply".into()),
        }
    }

    pub fn device(&self) -> Result<String, String> {
        self.key.as_ref().map(device::public).ok_or_else(|| "missing device key".into())
    }

    pub(super) fn active(&self) -> bool {
        let now = crate::notes::now();
        now > 0 && self.user.expires > now
    }

    pub fn resume(&self, input: &mut impl BufRead, out: &mut impl Write) -> Result<(), SyncError> {
        if self.key.is_none() {
            return Err("missing device key. Sign out and log in again".into());
        }
        let hello = self.check_origin(input)?;
        send(out, &Request::Whoami { token: self.token.clone() })?;
        match receive(input)? {
            Reply::Identity { user } if user == self.user && self.active() => self.prove(&hello, input, out),
            Reply::Identity { user } if user == self.user => Err("session expired locally. Check your clock".into()),
            Reply::Unauthorized => Err(SyncError::Refused),
            _ => Err("relay identity does not match session".into()),
        }
    }

    fn revoke(&self, input: &mut impl BufRead, out: &mut impl Write) -> Result<(), String> {
        send(out, &Request::Logout { token: self.token.clone() })?;
        match receive(input)? {
            Reply::LoggedOut => Ok(()),
            _ => Err("relay logout was not confirmed".into()),
        }
    }

    fn warn_legacy(&self, root: &Path) {
        let legacy = format!("client-{}-{}.db", self.origin, self.user.account);
        if root.join("relay").join(&legacy).is_file() {
            eprintln!("Older relay copy and drafts remain in {legacy}. Inspect them separately before deleting it.");
        }
    }

    pub fn read(&self, root: &Path, log: &str, out: &mut impl Write) -> Result<(), String> {
        let name = self.copy_name(log)?;
        self.warn_legacy(root);
        match super::directory(root, false).and_then(|_| root.join("relay").join(name).symlink_metadata()) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return send(out, &Reply::End { log: log.into(), seq: 0 });
            }
            Err(e) => return Err(e.to_string()),
            Ok(metadata) if !metadata.is_file() => return Err("expected a regular relay client database".into()),
            Ok(_) => {}
        }
        super::replay(
            &self.client(root, log)?,
            log,
            0,
            None,
            || {
                if self.active() { Ok(None) } else { Err(DENIED.into()) }
            },
            out,
        )
    }

    pub(in crate::relay) fn copy_name(&self, log: &str) -> Result<String, String> {
        if self.key.is_none() || !self.active() || !hex(&self.origin, 32) || !hex(&self.user.account, 32) {
            return Err(DENIED.into());
        }
        if !org::valid_log(log) {
            return Err("invalid relay log ID".into());
        }
        // Never adopt pre-login client.db or another account's unsent data.
        Ok(database(&self.origin, &self.user.account, &self.device()?))
    }

    fn client(&self, root: &Path, log: &str) -> Result<Connection, String> {
        let db = open(root, &self.copy_name(log)?, OUTBOX)?;
        if db
            .query_row(
                "SELECT coalesce((SELECT expires<=unixepoch() FROM roster_pin),?1)",
                [self.root.is_some()],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|e| e.to_string())?
        {
            return Err("device not enrolled or expired".into());
        }
        // Positive unique sequences make count == max equivalent to a complete prefix.
        let gap: bool = db
            .query_row("SELECT count(*) <> coalesce(max(seq), 0) FROM thread_events WHERE log=?1", [log], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if gap {
            return Err(format!("gap in local relay log {log}. Preserve the database and restore a complete copy"));
        }
        Ok(db)
    }

    pub fn queue(&self, root: &Path, log: &str, id: &str, input: impl Read) -> Result<(), String> {
        if !valid(id) {
            return Err("invalid relay event ID".into());
        }
        let mut body = Vec::new();
        input.take(MAX_BODY as u64 + 1).read_to_end(&mut body).map_err(|e| e.to_string())?;
        if body.len() > MAX_BODY {
            return Err("relay body exceeds 64 KiB".into());
        }
        let mut db = self.client(root, log)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let epoch = membership::pin_epoch(&tx, log)?;
        if !known(&tx, log, id, &body)? {
            tx.execute(
                "INSERT INTO thread_outbox(log, id, body, epoch) VALUES (?1, ?2, ?3, ?4)",
                params![log, id, body, epoch],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn sync(
        &self,
        root: &Path,
        log: &str,
        input: &mut impl BufRead,
        out: &mut impl Write,
    ) -> Result<(), SyncError> {
        self.resume(input, out)?;
        self.warn_legacy(root);
        let epoch = membership::sync_pin(self, root, log, input, out)?;
        let mut db = self.client(root, log)?;
        // Learn what committed before a lost receipt, then send the oldest remaining item.
        let mut after = head(&db, log).map_err(|e| e.to_string())?;
        after = catch_up(&mut db, log, after, None, input, out)?;
        loop {
            // The prefix and the next draft must come from one SQLite snapshot.
            let next = db
                .query_row(
                    "SELECT id, body, epoch, (SELECT coalesce(max(seq),0) FROM thread_events WHERE log=?1),
                    EXISTS(SELECT 1 FROM thread_events WHERE log=?1 AND id=o.id)
                 FROM thread_outbox o WHERE log = ?1 ORDER BY ticket LIMIT 1",
                    [log],
                    |r| {
                        Ok(Draft {
                            id: r.get(0)?,
                            body: r.get(1)?,
                            epoch: r.get(2)?,
                            current: r.get(3)?,
                            conflict: r.get(4)?,
                        })
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some(Draft { id, body, epoch: draft_epoch, current, conflict: blocked }) = next else { return Ok(()) };
            if current < after {
                return Err("local relay history changed during sync".into());
            }
            if current > after {
                after = catch_up(&mut db, log, current, None, input, out)?;
                continue;
            }
            if blocked {
                return Err(conflict(log, &id).into());
            }
            if draft_epoch != epoch {
                return Err(format!(
                    "thread audience changed since draft {id:?} was queued (epoch {draft_epoch} -> {epoch}). Inspect with mallee relay membership list and confirm with mallee relay membership confirm"
                )
                .into());
            }
            send(out, &Request::Append { log: log.into(), id: id.clone(), body: STANDARD.encode(&body), epoch })?;
            let seq = match receive(input)? {
                Reply::Stored { log: name, id: stored, seq } if name == log && stored == id && seq > after => seq,
                Reply::Unauthorized => return Err(SyncError::Refused),
                Reply::Forbidden => return Err(FORBIDDEN.into()),
                Reply::Conflict => {
                    catch_up(&mut db, log, after, None, input, out)?;
                    return Err(conflict(log, &id).into());
                }
                _ => return Err("unexpected relay receipt".into()),
            };
            // Other clients may have appended between our read and our write.
            after = catch_up(&mut db, log, after, Some(Event { seq, id, body }), input, out)?;
        }
    }
}

fn conflict(log: &str, id: &str) -> String {
    format!("relay log {log:?}, event {id:?} has different bytes. Any pending draft was retained")
}

fn known(db: &Connection, log: &str, id: &str, body: &[u8]) -> Result<bool, String> {
    let same: Option<bool> = db
        .query_row(
            "SELECT min(same) FROM (
                SELECT body = ?3 AS same FROM thread_outbox WHERE log = ?1 AND id = ?2
                UNION ALL SELECT body = ?3 FROM thread_events WHERE log = ?1 AND id = ?2
            )",
            params![log, id, body],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    match same {
        Some(false) => Err(conflict(log, id)),
        _ => Ok(same.is_some()),
    }
}

pub(super) fn receive<T: serde::de::DeserializeOwned>(input: &mut impl BufRead) -> Result<T, String> {
    let bytes = line(input)?.ok_or("relay disconnected")?;
    frame(&bytes).ok_or_else(|| "invalid relay response".into())
}

struct Event {
    seq: i64,
    id: String,
    body: Vec<u8>,
}

fn remember(db: &mut Connection, log: &str, events: &[Event]) -> Result<(), String> {
    if events.is_empty() {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    for Event { id, seq, body } in events {
        if record(&tx, log, id, body).map_err(|e| e.to_string())? != Some(*seq) {
            return Err("inconsistent relay sequence".into());
        }
        // Another writer can claim a pending ID. Keep its log entry and preserve our different draft.
        tx.execute("DELETE FROM thread_outbox WHERE log = ?1 AND id = ?2 AND body = ?3", params![log, id, body])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

fn catch_up(
    db: &mut Connection,
    log: &str,
    mut after: i64,
    receipt: Option<Event>,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<i64, SyncError> {
    let checkpoint = checkpoint(db, log, after).map_err(|e| e.to_string())?;
    send(out, &Request::Read { log: log.into(), after, checkpoint })?;
    // Bound the buffer to 4 MiB of bodies. Never wait on a remote peer with a SQLite lock.
    let mut batch = Vec::new();
    loop {
        let incoming = line(input);
        let Ok(Some(bytes)) = incoming else {
            // A torn final frame must not erase the complete prefix received before it.
            remember(db, log, &batch)?;
            return Err(incoming.err().unwrap_or_else(|| "relay disconnected".into()).into());
        };
        let reply = frame(&bytes).ok_or("invalid relay response")?;
        let Reply::Event { log: name, id, seq, body } = reply else {
            return match reply {
                Reply::End { log: name, seq }
                    if name == log && seq == after && receipt.is_none_or(|e| e.seq <= seq) =>
                {
                    remember(db, log, &batch)?;
                    Ok(seq)
                }
                Reply::Unauthorized => Err(SyncError::Refused),
                Reply::Forbidden => Err(FORBIDDEN.into()),
                Reply::Ahead => Err("relay is behind the local copy".into()),
                Reply::Diverged => Err("relay history differs from the local copy".into()),
                _ => Err("unexpected event or gap in relay replay".into()),
            };
        };
        if name != log || !valid(&id) || after.checked_add(1) != Some(seq) {
            return Err("unexpected event or gap in relay replay".into());
        }
        let body = decode(&body).ok_or("invalid relay body")?;
        if let Some(sent) = &receipt
            && ((seq == sent.seq) != (id == sent.id) || seq == sent.seq && body != sent.body)
        {
            return Err("receipt does not match relay replay".into());
        }
        batch.push(Event { seq, id, body });
        after = seq;
        if batch.len() == 64 {
            remember(db, log, &batch)?;
            batch.clear();
        }
    }
}

struct Draft {
    id: String,
    body: Vec<u8>,
    epoch: u32,
    current: i64,
    conflict: bool,
}

fn password(name: &str, from_stdin: bool) -> Result<String, String> {
    if !auth::name_ok(name) {
        return Err(
            "account names start with a lowercase ASCII letter, then letters, digits, - or _ (32 maximum)".into()
        );
    }
    let secret = if from_stdin {
        if io::stdin().is_terminal() {
            return Err("use the hidden password prompt on a terminal".into());
        }
        let mut line = String::new();
        io::stdin()
            .lock()
            .take(auth::MAX_PASSWORD_INPUT as u64 + 3)
            .read_to_string(&mut line)
            .map_err(|_| "cannot read password")?;
        if line.ends_with('\n') {
            line.pop();
            if line.ends_with('\r') {
                line.pop();
            }
        }
        line
    } else {
        rpassword::prompt_password("Mallee password: ")
            .map_err(|_| "cannot prompt for a password on the controlling terminal")?
    };
    auth::normalized_password(&secret)
        .ok_or_else(|| "choose a password of 15–128 characters without line breaks or NUL".into())
}

fn manage(
    session: &Session,
    command: org::Command,
    input: &mut impl BufRead,
    out: &mut impl Write,
    display: &mut impl Write,
) -> Result<String, SyncError> {
    let mut request = Request::Manage(command);
    session.resume(input, out)?;
    loop {
        send(out, &request)?;
        let Request::Manage(command) = &mut request else { unreachable!() };
        match receive(input)? {
            Reply::Changed if !command.query() => return Ok("updated".into()),
            Reply::Page { items, more } if command.query() && items.len() <= 64 && (!more || items.len() == 64) => {
                for item in items {
                    send(display, &item)?;
                }
                if !more {
                    return Ok(String::new());
                }
                command.offset = command.offset.checked_add(64).ok_or("too many relay results")?;
            }
            Reply::Unauthorized => return Err(SyncError::Refused),
            Reply::Forbidden => return Err(FORBIDDEN.into()),
            Reply::Conflict => return Err("organization name unavailable".into()),
            Reply::Invalid => return Err("invalid organization request".into()),
            _ => return Err("unexpected management response".into()),
        }
    }
}

enum Operation<'a> {
    Signup { name: &'a str, from_stdin: bool },
    Login { name: &'a str, from_stdin: bool },
    Logout(Forget),
    Device,
    Whoami,
    Sync(&'a str),
    Manage(org::Command),
    Roster(roster::Roster<'a>),
    Membership(membership::Membership<'a>),
    Recover(&'a str),
}

fn exchange(
    root: &Path,
    op: Operation<'_>,
    session: Option<Session>,
    input: &mut impl BufRead,
    out: &mut impl Write,
    display: &mut impl Write,
) -> Result<String, String> {
    match (op, session) {
        (Operation::Recover(name), None) => {
            roster::recover(DeviceSource::Keychain(root), name, input, out, roster::prompt).map_err(|e| match e {
                SyncError::Refused => "recovery refused".into(),
                SyncError::Other(e) => e,
            })
        }
        (Operation::Signup { name, from_stdin }, None) => {
            hello(input)?;
            let password = password(name, from_stdin)?;
            match sign_in(Request::Signup { name: name.to_string(), password }, input, out)? {
                Reply::Registered => Ok(format!("registered {name}")),
                _ => Err("relay registration failed".into()),
            }
        }
        (Operation::Login { name, from_stdin }, None) => {
            let session =
                Session::login(DeviceSource::Keychain(root), name, || password(name, from_stdin), input, out)?;
            if let Err(e) = keychain::save(root, &session) {
                session.revoke(input, out).map_err(|_| format!("{e}. Remote session revocation unconfirmed"))?;
                return Err(e);
            }
            Ok(format!("signed in as {name}"))
        }
        (Operation::Logout(what), Some(session)) => {
            session.check_origin(input)?;
            session.revoke(input, out)?;
            keychain::forget(root, Some(&session), what)?;
            Ok("signed out".into())
        }
        (op, Some(session)) => {
            let result = match op {
                Operation::Roster(command) => session
                    .resume(input, out)
                    .and_then(|()| session.roster(command, input, out, display, roster::prompt)),
                Operation::Membership(command) => {
                    session.resume(input, out).and_then(|()| session.membership(root, command, input, out, display))
                }
                Operation::Manage(command) => manage(&session, command, input, out, display),
                Operation::Device => session.resume(input, out).and_then(|()| session.device().map_err(Into::into)),
                Operation::Whoami => session.resume(input, out).map(|()| session.user.name.clone()),
                Operation::Sync(log) => session.sync(root, log, input, out).map(|()| String::new()),
                _ => Err(super::HELP.into()),
            };
            match result {
                Ok(message) => Ok(message),
                Err(SyncError::Refused) => {
                    keychain::forget(root, Some(&session), Forget::Session)?;
                    Err(DENIED.into())
                }
                Err(SyncError::Other(e)) => Err(e),
            }
        }
        _ => Err(super::HELP.into()),
    }
}

pub(super) fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let (args, stdio) = args.strip_suffix(&["--stdio"]).map_or((args, false), |args| (args, true));
    let op = match args {
        ["roster", rest @ ..] => Operation::Roster(roster::Roster::parse(rest).ok_or(super::HELP)?),
        ["membership", rest @ ..] => Operation::Membership(membership::Membership::parse(rest).ok_or(super::HELP)?),
        ["recover", name] if auth::name_ok(name) => Operation::Recover(name),
        ["org" | "group" | "thread", ..] => Operation::Manage(org::Command::parse(args).ok_or(super::HELP)?),
        ["login", name] => Operation::Login { name, from_stdin: false },
        ["signup", name] => Operation::Signup { name, from_stdin: false },
        ["login", name, "--password-stdin"] if !stdio => Operation::Login { name, from_stdin: true },
        ["signup", name, "--password-stdin"] if !stdio => Operation::Signup { name, from_stdin: true },
        ["logout"] => Operation::Logout(Forget::Session),
        ["logout", "--forget-device"] => Operation::Logout(Forget::Device),
        ["whoami"] => Operation::Whoami,
        ["device"] => Operation::Device,
        ["sync", log] => Operation::Sync(log),
        _ => return Err(super::HELP.into()),
    };
    // A signed-out command must not start a local server and create an empty store.
    let session = match op {
        Operation::Login { .. } | Operation::Recover(_) => {
            keychain::available(root)?;
            None
        }
        Operation::Signup { .. } => None,
        Operation::Logout(_) => Some(keychain::load(root)?),
        Operation::Roster(roster::Roster::Fingerprint | roster::Roster::Request(_) | roster::Roster::Replace(_)) => {
            let mut s = keychain::load_with_device(root)?;
            s.wrap = keychain::wrapping(root, &s, true)?;
            Some(s)
        }
        _ => Some(keychain::load_with_device(root)?),
    };
    if stdio {
        let message =
            exchange(root, op, session, &mut io::stdin().lock(), &mut io::stdout().lock(), &mut io::stderr())?;
        if !message.is_empty() {
            eprintln!("{message}");
        }
    } else {
        let mut child = Command::new(crate::executable().map_err(|e| e.to_string())?)
            .args(["relay", "serve", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let result = exchange(
            root,
            op,
            session,
            &mut BufReader::new(child.stdout.take().unwrap()),
            &mut child.stdin.take().unwrap(),
            &mut io::stdout(),
        );
        let status = child.wait().map_err(|e| e.to_string())?;
        let message = result?;
        if !status.success() {
            return Err("local relay exited unexpectedly".into());
        }
        if !message.is_empty() {
            println!("{message}");
        }
    }
    Ok(())
}
