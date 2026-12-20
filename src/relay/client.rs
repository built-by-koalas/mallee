//! The local cursor is the last committed row. A receipt alone cannot advance it.
use super::{
    Hello, MAX_BODY, Reply, Request, VERSION, checkpoint, decode, frame, head, line, open, record, send, valid,
};
use super::{
    auth, device,
    keychain::{self, Forget},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::SigningKey;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

const OUTBOX: &str = "CREATE TABLE outbox(
    ticket INTEGER PRIMARY KEY, log TEXT NOT NULL, id TEXT NOT NULL, body BLOB NOT NULL, UNIQUE(log, id)
);
CREATE INDEX outbox_fifo ON outbox(log, ticket);";

const DENIED: &str = "relay session refused or expired; run mallee relay login";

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
}

fn hex(s: &str, size: usize) -> bool {
    s.len() == size && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn hello(input: &mut impl BufRead) -> Result<Hello, String> {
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

impl Session {
    /// Pass a data root for an existing OS-backed key, or None for an ephemeral device.
    pub fn login(
        root: Option<&Path>,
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
                let mut session = Self { origin: hello.origin.clone(), user, token, key: None, new_key: false };
                let mut enroll = || -> Result<(), String> {
                    if !session.active() || session.user.expires > crate::notes::now() + auth::LIFETIME + 300 {
                        return Err("invalid session expiry. Check the relay and client clocks".into());
                    }
                    let saved = root.map(|p| keychain::device(p, &session)).transpose()?.flatten();
                    session.new_key = saved.is_none();
                    session.key = Some(match saved {
                        Some(key) => key,
                        None => SigningKey::from_bytes(&auth::random()?),
                    });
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
            Reply::Ready => Ok(()),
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

    pub fn read(&self, root: &Path, log: &str, out: &mut impl Write) -> Result<(), String> {
        let name = self.copy_name(log)?;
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
            log.into(),
            0,
            None,
            || {
                if self.active() { Ok(true) } else { Err(DENIED.into()) }
            },
            out,
        )
    }

    fn copy_name(&self, log: &str) -> Result<String, String> {
        if self.key.is_none() || !self.active() || !hex(&self.origin, 32) || !hex(&self.user.account, 32) {
            return Err(DENIED.into());
        }
        if !valid(log) {
            return Err("invalid relay log ID".into());
        }
        // Never adopt pre-login client.db or another account's unsent data.
        Ok(format!("client-{}-{}.db", self.origin, self.user.account))
    }

    fn client(&self, root: &Path, log: &str) -> Result<Connection, String> {
        let db = open(root, &self.copy_name(log)?, OUTBOX)?;
        // Positive unique sequences make count == max equivalent to a complete prefix.
        let gap: bool = db
            .query_row("SELECT count(*) <> coalesce(max(seq), 0) FROM events WHERE log=?1", [log], |r| r.get(0))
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
        if !known(&tx, log, id, &body)? {
            tx.execute("INSERT INTO outbox(log, id, body) VALUES (?1, ?2, ?3)", params![log, id, body])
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
        let mut db = self.client(root, log)?;
        // Learn what committed before a lost receipt, then send the oldest remaining item.
        let mut after = head(&db, log).map_err(|e| e.to_string())?;
        after = catch_up(&mut db, log, after, None, input, out)?;
        loop {
            // The prefix and the next draft must come from one SQLite snapshot.
            let next = db
                .query_row(
                    "SELECT id, body, (SELECT coalesce(max(seq),0) FROM events WHERE log=?1),
                    EXISTS(SELECT 1 FROM events WHERE log=?1 AND id=o.id)
                 FROM outbox o WHERE log = ?1 ORDER BY ticket LIMIT 1",
                    [log],
                    |r| Ok(Draft { id: r.get(0)?, body: r.get(1)?, current: r.get(2)?, conflict: r.get(3)? }),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some(Draft { id, body, current, conflict: blocked }) = next else { return Ok(()) };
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
            send(out, &Request::Append { log: log.into(), id: id.clone(), body: STANDARD.encode(&body) })?;
            let seq = match receive(input)? {
                Reply::Stored { log: name, id: stored, seq } if name == log && stored == id && seq > after => seq,
                Reply::Unauthorized => return Err(SyncError::Refused),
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
                SELECT body = ?3 AS same FROM outbox WHERE log = ?1 AND id = ?2
                UNION ALL SELECT body = ?3 FROM events WHERE log = ?1 AND id = ?2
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

fn receive<T: serde::de::DeserializeOwned>(input: &mut impl BufRead) -> Result<T, String> {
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
        tx.execute("DELETE FROM outbox WHERE log = ?1 AND id = ?2 AND body = ?3", params![log, id, body])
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

fn exchange(
    root: &Path,
    args: &[&str],
    session: Option<Session>,
    from_stdin: bool,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<String, String> {
    match (args, session) {
        (["signup", name], None) => {
            hello(input)?;
            let password = password(name, from_stdin)?;
            match sign_in(Request::Signup { name: name.to_string(), password }, input, out)? {
                Reply::Registered => Ok(format!("registered {name}")),
                _ => Err("relay registration failed".into()),
            }
        }
        (["login", name], None) => {
            let session = Session::login(Some(root), name, || password(name, from_stdin), input, out)?;
            if let Err(e) = keychain::save(root, &session) {
                session.revoke(input, out).map_err(|_| format!("{e}. Remote session revocation unconfirmed"))?;
                return Err(e);
            }
            Ok(format!("signed in as {name}"))
        }
        (["logout", ..], Some(session)) => {
            session.check_origin(input)?;
            session.revoke(input, out)?;
            keychain::forget(
                root,
                Some(&session),
                if args.ends_with(&["--forget-device"]) { Forget::Device } else { Forget::Session },
            )?;
            Ok("signed out".into())
        }
        (_, Some(session)) => {
            let result = match args {
                ["device"] => session.resume(input, out).and_then(|()| session.device().map_err(Into::into)),
                ["whoami"] => session.resume(input, out).map(|()| session.user.name.clone()),
                ["sync", log] => session.sync(root, log, input, out).map(|()| String::new()),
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
    let (args, stdio, from_stdin) = match args {
        ["login" | "signup", _, "--password-stdin"] => (&args[..2], false, true),
        ["login" | "signup" | "sync", _, "--stdio"] => (&args[..2], true, false),
        ["logout", "--forget-device", "--stdio"] => (&args[..2], true, false),
        ["whoami" | "device" | "logout", "--stdio"] => (&args[..1], true, false),
        ["login" | "signup" | "sync", _] | ["whoami" | "device" | "logout"] | ["logout", "--forget-device"] => {
            (args, false, false)
        }
        _ => return Err(super::HELP.into()),
    };
    // A signed-out command must not start a local server and create an empty store.
    let session = match args[0] {
        "login" => {
            keychain::available(root)?;
            None
        }
        "signup" => None,
        "logout" => Some(keychain::load(root)?),
        _ => Some(keychain::load_with_device(root)?),
    };
    if stdio {
        let message = exchange(root, args, session, false, &mut io::stdin().lock(), &mut io::stdout().lock())?;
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
            args,
            session,
            from_stdin,
            &mut BufReader::new(child.stdout.take().unwrap()),
            &mut child.stdin.take().unwrap(),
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
