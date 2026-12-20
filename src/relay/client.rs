//! The local cursor is the last committed row. A receipt alone cannot advance it.
use super::{
    Hello, MAX_BODY, Reply, Request, VERSION, checkpoint, decode, frame, head, line, open, record, send, valid,
};
use super::{auth, keychain};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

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

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Session {
    origin: String,
    user: auth::Identity,
    token: String,
}

fn hex(s: &str, size: usize) -> bool {
    s.len() == size && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn hello(input: &mut impl BufRead) -> Result<String, String> {
    let Hello { relay, origin } = receive(input)?;
    if relay != VERSION || !hex(&origin, 32) {
        return Err("unsupported relay greeting".into());
    }
    Ok(origin)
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
    pub fn login(
        name: &str,
        password: impl FnOnce() -> Result<String, String>,
        input: &mut impl BufRead,
        out: &mut impl Write,
    ) -> Result<Self, String> {
        let origin = hello(input)?;
        let password = password()?;
        match sign_in(Request::Login { name: name.into(), password }, input, out)? {
            Reply::Session { user, token }
                if user.name == name && auth::name_ok(name) && hex(&user.account, 32) && hex(&token, 64) =>
            {
                let session = Self { origin, user, token };
                if !session.active() || session.user.expires > crate::notes::now() + auth::LIFETIME + 300 {
                    session.revoke(input, out)?;
                    return Err("invalid session expiry. Check the relay and client clocks".into());
                }
                Ok(session)
            }
            _ => Err("unexpected relay login reply".into()),
        }
    }

    fn check_origin(&self, input: &mut impl BufRead) -> Result<(), String> {
        if hello(input)? != self.origin {
            return Err("different relay; no credentials sent".into());
        }
        Ok(())
    }

    pub(super) fn active(&self) -> bool {
        let now = crate::notes::now();
        now > 0 && self.user.expires > now
    }

    fn resume(&self, input: &mut impl BufRead, out: &mut impl Write) -> Result<(), SyncError> {
        self.check_origin(input)?;
        send(out, &Request::Whoami { token: self.token.clone() })?;
        match receive(input)? {
            Reply::Identity { user } if user == self.user && self.active() => Ok(()),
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
        super::replay(
            &self.client(root)?,
            log.into(),
            0,
            None,
            || {
                if self.active() { Ok(true) } else { Err(DENIED.into()) }
            },
            out,
        )
    }

    fn client(&self, root: &Path) -> Result<Connection, String> {
        if !self.active() || !hex(&self.origin, 32) || !hex(&self.user.account, 32) {
            return Err(DENIED.into());
        }
        // Never adopt pre-login client.db or another account's unsent data.
        let db = open(root, &format!("client-{}-{}.db", self.origin, self.user.account))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS outbox(
        ticket INTEGER PRIMARY KEY, log TEXT NOT NULL, id TEXT NOT NULL, body BLOB NOT NULL, UNIQUE(log, id)
    );",
        )
        .map_err(|e| e.to_string())?;
        Ok(db)
    }

    pub fn queue(&self, root: &Path, log: &str, id: &str, input: impl Read) -> Result<(), String> {
        let mut body = Vec::new();
        input.take(MAX_BODY as u64 + 1).read_to_end(&mut body).map_err(|e| e.to_string())?;
        if body.len() > MAX_BODY {
            return Err("relay body exceeds 64 KiB".into());
        }
        let mut db = self.client(root)?;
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
        let mut db = self.client(root)?;
        // Learn what committed before a lost receipt, then send the oldest remaining item.
        let mut after = head(&db, log).map_err(|e| e.to_string())?;
        after = catch_up(&mut db, log, after, None, input, out)?;
        loop {
            let next: Option<(String, Vec<u8>)> = db
                .query_row("SELECT id, body FROM outbox WHERE log = ?1 ORDER BY ticket LIMIT 1", [log], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()
                .map_err(|e| e.to_string())?;
            let Some((id, body)) = next else { return Ok(()) };
            send(out, &Request::Append { log: log.into(), id: id.clone(), body: STANDARD.encode(body) })?;
            let seq = match receive(input)? {
                Reply::Stored { log: name, id: stored, seq } if name == log && stored == id && seq > after => seq,
                Reply::Unauthorized => return Err(SyncError::Refused),
                Reply::Conflict => return Err("relay event ID already used for different bytes".into()),
                _ => return Err("unexpected relay receipt".into()),
            };
            // Other clients may have appended between our read and our write.
            after = catch_up(&mut db, log, after, Some((seq, &id)), input, out)?;
        }
    }
}

fn known(db: &Connection, log: &str, id: &str, body: &[u8]) -> Result<bool, String> {
    let same: Option<bool> = db
        .query_row(
            "SELECT body = ?3 FROM outbox WHERE log = ?1 AND id = ?2
         UNION ALL SELECT body = ?3 FROM events WHERE log = ?1 AND id = ?2",
            params![log, id, body],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    match same {
        Some(false) => Err("different bytes for the same relay event ID".into()),
        _ => Ok(same.is_some()),
    }
}

fn receive<T: serde::de::DeserializeOwned>(input: &mut impl BufRead) -> Result<T, String> {
    let bytes = line(input)?.ok_or("relay disconnected")?;
    frame(&bytes).ok_or_else(|| "invalid relay response".into())
}

fn remember(db: &mut Connection, log: &str, id: &str, seq: i64, body: &[u8]) -> Result<(), String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    known(&tx, log, id, body)?;
    if record(&tx, log, id, body).map_err(|e| e.to_string())? != Some(seq) {
        return Err("inconsistent relay sequence".into());
    }
    tx.execute("DELETE FROM outbox WHERE log = ?1 AND id = ?2", params![log, id]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

fn catch_up(
    db: &mut Connection,
    log: &str,
    mut after: i64,
    receipt: Option<(i64, &str)>,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<i64, SyncError> {
    let checkpoint = checkpoint(db, log, after).map_err(|e| e.to_string())?;
    send(out, &Request::Read { log: log.into(), after, checkpoint })?;
    loop {
        match receive(input)? {
            Reply::Event { log: name, id, seq, body } if name == log && valid(&id) && seq == after + 1 => {
                if let Some((at, expected)) = receipt
                    && (seq == at) != (id == expected)
                {
                    return Err("receipt does not match relay replay".into());
                }
                let body = decode(&body).ok_or("invalid relay body")?;
                remember(db, log, &id, seq, &body)?;
                after = seq;
            }
            Reply::End { log: name, seq } if name == log && seq == after && receipt.is_none_or(|(at, _)| at <= seq) => {
                return Ok(seq);
            }
            Reply::Unauthorized => return Err(SyncError::Refused),
            Reply::Ahead => return Err("relay is behind the local copy".into()),
            Reply::Diverged => return Err("relay history differs from the local copy".into()),
            _ => return Err("unexpected event or gap in relay replay".into()),
        }
    }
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
    from_stdin: bool,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<String, String> {
    match args {
        ["signup", name] => {
            hello(input)?;
            let password = password(name, from_stdin)?;
            match sign_in(Request::Signup { name: name.to_string(), password }, input, out)? {
                Reply::Registered => Ok(format!("registered {name}")),
                _ => Err("relay registration failed".into()),
            }
        }
        ["login", name] => {
            let session = Session::login(name, || password(name, from_stdin), input, out)?;
            if let Err(e) = keychain::save(root, &session) {
                session.revoke(input, out).map_err(|_| format!("{e}. Remote session revocation unconfirmed"))?;
                return Err(e);
            }
            Ok(format!("signed in as {name}"))
        }
        ["logout"] => {
            let session = keychain::load(root)?;
            session.check_origin(input)?;
            session.revoke(input, out)?;
            keychain::forget(root, Some(&session))?;
            Ok("signed out".into())
        }
        _ => {
            let session = keychain::load(root)?;
            let result = match args {
                ["whoami"] => session.resume(input, out).map(|()| session.user.name.clone()),
                ["sync", log] => session.sync(root, log, input, out).map(|()| String::new()),
                _ => Err(super::HELP.into()),
            };
            match result {
                Ok(message) => Ok(message),
                Err(SyncError::Refused) => {
                    keychain::forget(root, Some(&session))?;
                    Err(DENIED.into())
                }
                Err(SyncError::Other(e)) => Err(e),
            }
        }
    }
}

pub(super) fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let (args, stdio, from_stdin) = match args {
        ["login" | "signup", _, "--password-stdin"] => (&args[..2], false, true),
        ["login" | "signup" | "sync", _, "--stdio"] => (&args[..2], true, false),
        ["whoami" | "logout", "--stdio"] => (&args[..1], true, false),
        ["login" | "signup" | "sync", _] | ["whoami" | "logout"] => (args, false, false),
        _ => return Err(super::HELP.into()),
    };
    if args[0] == "login" {
        keychain::available(root)?;
    }
    if stdio {
        let message = exchange(root, args, false, &mut io::stdin().lock(), &mut io::stdout().lock())?;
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
