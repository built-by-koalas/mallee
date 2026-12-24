//! The local cursor is the last committed row. A receipt alone cannot advance it.
use super::{Hello, Reply, Request, VERSION, checkpoint, decode, frame, head, line, open, record, send, valid};
use super::{
    auth, device, envelope,
    keychain::{self, Forget},
    membership, org, roster,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::SigningKey;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub(super) const OUTBOX: &str = "CREATE TABLE thread_outbox(
    ticket INTEGER PRIMARY KEY, log TEXT NOT NULL, id TEXT NOT NULL, body BLOB NOT NULL,
    epoch INTEGER NOT NULL, UNIQUE(log, id)
);
CREATE INDEX outbox_fifo ON thread_outbox(log, ticket);";

/// When each post reached this computer, and when the relay had last been asked before that: a writer's time
/// outside that window is their clock's doing, not the wait's. This computer's own, kept beside the copy.
pub(super) const ARRIVED: &str = "CREATE TABLE IF NOT EXISTS thread_heard(log TEXT PRIMARY KEY, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS thread_arrived(log TEXT NOT NULL, id TEXT NOT NULL, asked INTEGER, got INTEGER NOT NULL, PRIMARY KEY(log, id))";

fn heard(db: &Connection, log: &str) -> Result<(), String> {
    db.execute_batch(ARRIVED).map_err(|e| e.to_string())?;
    db.execute("INSERT OR REPLACE INTO thread_heard(log, at) VALUES (?1, unixepoch())", [log])
        .map(drop)
        .map_err(|e| e.to_string())
}

pub(super) fn database(origin: &str, account: &str, signing: &str) -> String {
    format!("client-{origin}-{account}-{signing}.db")
}

pub(super) const FORBIDDEN: &str = "relay access denied or no change. Check the organization, device and thread grants";
pub(super) const DENIED: &str = "relay session refused or expired; run mallee relay login";
pub(super) const DROPPED: &str = "relay disconnected";
const NEW_EPOCH: &str = "thread membership changed; reconnecting to refresh it";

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
        password: impl FnOnce() -> Result<Zeroizing<String>, String>,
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

    /// Revoke the session on its relay, then forget it here.
    pub(super) fn log_out(
        &self,
        root: &Path,
        what: Forget,
        input: &mut impl BufRead,
        out: &mut impl Write,
    ) -> Result<(), String> {
        self.check_origin(input)?;
        self.revoke(input, out)?;
        keychain::forget(root, Some(self), what)
    }

    fn warn_legacy(&self, root: &Path) {
        let legacy = format!("client-{}-{}.db", self.origin, self.user.account);
        if root.join("relay").join(&legacy).is_file() {
            eprintln!("Older relay copy and drafts remain in {legacy}. Inspect them separately before deleting it.");
        }
    }

    pub fn read(&self, root: &Path, log: &str, out: &mut impl Write) -> Result<(), String> {
        self.read_from(root, log, 0, out).map(|_| ())
    }

    /// Print verified local events strictly after `after`, then `end`. Returns the last sequence printed.
    fn read_from(&self, root: &Path, log: &str, after: i64, out: &mut impl Write) -> Result<i64, String> {
        let name = self.copy_name(log)?;
        self.warn_legacy(root);
        match super::directory(root, false).and_then(|_| root.join("relay").join(name).symlink_metadata()) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return send(out, &Reply::End { log: log.into(), seq: 0, more: false }).map(|()| 0);
            }
            Err(e) => return Err(e.to_string()),
            Ok(metadata) if !metadata.is_file() => return Err("expected a regular relay client database".into()),
            Ok(_) => {}
        }
        let db = self.client(root, log)?;
        if !self.active() {
            return Err(DENIED.into());
        }
        let me = self.device_record()?;
        let wrap = self.wrap.as_ref().ok_or("missing relay wrapping key. Unlock the OS keychain and retry")?;
        let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
        let last = head(&db, log).map_err(|e| e.to_string())?;
        if last == 0 {
            return send(out, &Reply::End { log: log.into(), seq: 0, more: false }).map(|()| 0);
        }
        let (history, _quarantined) = membership::load_local_history(&db, &self.origin, log, &me, wrap)?;
        let mut stmt = db
            .prepare("SELECT seq, id, body FROM thread_events WHERE log = ?1 AND seq > ?2 ORDER BY seq")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query(params![log, after]).map_err(|e| e.to_string())?;
        let mut seq = after;
        // The first new event must not step back behind the epoch already shown.
        let mut min_epoch = last_epoch(&db, &self.origin, org, thread, log, after)?;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            if !self.active() {
                return Err(DENIED.into());
            }
            let row_seq: i64 = row.get(0).map_err(|e| e.to_string())?;
            let id: String = row.get(1).map_err(|e| e.to_string())?;
            let body: Vec<u8> = row.get(2).map_err(|e| e.to_string())?;
            if seq.checked_add(1) != Some(row_seq) {
                return Err(format!("gap in local relay log {log}. Preserve the database and restore a complete copy"));
            }
            let opened = envelope::open(&body, &self.origin, org, thread, &id, &history, &me, wrap)?;
            let h = &opened.header;
            if h.epoch < min_epoch {
                return Err("local relay log has a non-monotonic epoch".into());
            }
            min_epoch = h.epoch;
            match opened.plaintext {
                Some(pt) => {
                    let encoded = Zeroizing::new(STANDARD.encode(&*pt));
                    send(
                        out,
                        &serde_json::json!({
                            "op": "event",
                            "log": log,
                            "id": id,
                            "seq": row_seq,
                            "epoch": h.epoch,
                            "author": h.author,
                            "device": h.device,
                            "body": &*encoded,
                        }),
                    )?
                }
                None => send(
                    out,
                    &serde_json::json!({
                        "op": "event",
                        "log": log,
                        "id": id,
                        "seq": row_seq,
                        "epoch": h.epoch,
                        "author": h.author,
                        "device": h.device,
                        "locked": true,
                    }),
                )?,
            }
            seq = row_seq;
        }
        send(out, &Reply::End { log: log.into(), seq, more: false }).map(|()| seq)
    }

    pub(in crate::relay) fn copy_name(&self, log: &str) -> Result<String, String> {
        let name = self.store_name()?;
        if !org::valid_log(log) {
            return Err("invalid relay log ID".into());
        }
        Ok(name)
    }

    pub(in crate::relay) fn store_name(&self) -> Result<String, String> {
        if self.key.is_none() || !self.active() || !hex(&self.origin, 32) || !hex(&self.user.account, 32) {
            return Err(DENIED.into());
        }
        // Never adopt pre-login client.db or another account's unsent data.
        Ok(database(&self.origin, &self.user.account, &self.device()?))
    }

    pub(super) fn client(&self, root: &Path, log: &str) -> Result<Connection, String> {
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

    pub fn seal_post(&self, root: &Path, log: &str, id: &str, plaintext: &[u8]) -> Result<(u32, Vec<u8>), String> {
        if !valid(id) {
            return Err("invalid relay event ID".into());
        }
        let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
        let key = self.key.as_ref().ok_or("missing device key")?;
        let wrap = self.wrap.as_ref().ok_or("missing relay wrapping key. Unlock the OS keychain and retry")?;
        let me = self.device_record()?;
        let db = self.client(root, log)?;
        let (history, quarantined) = membership::load_local_history(&db, &self.origin, log, &me, wrap)?;
        if quarantined {
            return Err(format!(
                "thread {log} is quarantined after a rollback or split view. Preserve the database and inspect before resuming"
            ));
        }
        let epoch = history.epoch();
        let entry = history.entries.last().ok_or("missing signed thread membership")?;
        let epoch_key = membership::unwrap_epoch_key(entry, &me, wrap)?;
        let sealed = envelope::seal(&self.origin, org, thread, epoch, id, &me, &epoch_key, key, plaintext)?;
        Ok((epoch, sealed))
    }

    pub fn post(&self, root: &Path, log: &str, input: impl Read) -> Result<String, String> {
        let id = envelope::new_id()?;
        self.queue(root, log, &id, input)?;
        Ok(id)
    }

    pub fn queue(&self, root: &Path, log: &str, id: &str, input: impl Read) -> Result<(), String> {
        self.enqueue(root, log, id, input, None)
    }

    /// Queue `input` with a fresh ID only if its text and the signed audience still match `review`'s code.
    /// [`Self::queue`] for a text whose readers were shown.
    pub(super) fn queue_reviewed(&self, root: &Path, log: &str, id: &str, review: &str, input: impl Read) -> Result<(), String> {
        self.enqueue(root, log, id, input, Some(review))
    }

    /// Ask the relay who the thread's accounts are, so that offline views can say names. They are unsigned.
    pub fn learn_names(
        &self,
        root: &Path,
        log: &str,
        input: &mut impl BufRead,
        out: &mut impl Write,
    ) -> Result<(), SyncError> {
        let (org, thread) = log.split_once('/').ok_or("invalid relay log ID")?;
        let command = org::Command {
            org: Some(org.into()),
            command: org::Action::ThreadNames { thread: thread.into() },
            offset: 0,
        };
        let mut lines = Vec::new();
        manage(command, input, out, &mut lines)?;
        let db = self.client(root, log)?;
        db.execute_batch(super::ui::NAMES_TABLE).map_err(|e| e.to_string())?;
        for line in lines.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            let item: serde_json::Value = serde_json::from_slice(line).map_err(|e| e.to_string())?;
            if let (Some(account), Some(name)) = (item["account"].as_str(), item["name"].as_str())
                && auth::name_ok(name)
            {
                db.execute("INSERT OR REPLACE INTO thread_names VALUES (?1,?2,?3)", [log, account, name])
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn post_reviewed(&self, root: &Path, log: &str, review: &str, input: impl Read) -> Result<String, String> {
        let id = envelope::new_id()?;
        self.enqueue(root, log, &id, input, Some(review))?;
        Ok(id)
    }

    fn enqueue(&self, root: &Path, log: &str, id: &str, input: impl Read, review: Option<&str>) -> Result<(), String> {
        if !valid(id) {
            return Err("invalid relay event ID".into());
        }
        let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
        let key = self.key.as_ref().ok_or("missing device key")?;
        let wrap = self.wrap.as_ref().ok_or("missing relay wrapping key. Unlock the OS keychain and retry")?;
        let me = self.device_record()?;
        let mut plaintext = Zeroizing::new(Vec::new());
        input
            .take(envelope::MAX_PLAINTEXT as u64 + 1)
            .read_to_end(&mut plaintext)
            .map_err(|e| e.to_string())?;
        if plaintext.len() > envelope::MAX_PLAINTEXT {
            return Err(format!("relay post exceeds {} bytes", envelope::MAX_PLAINTEXT));
        }
        let mut db = self.client(root, log)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let (history, quarantined) = membership::load_local_history(&tx, &self.origin, log, &me, wrap)?;
        if quarantined {
            return Err(format!(
                "thread {log} is quarantined after a rollback or split view. Preserve the database and inspect before resuming"
            ));
        }
        super::share::gate(&tx, log, history.members.values(), &plaintext)?;
        if review.is_some_and(|code| super::ui::review_code(log, history.head(), &plaintext) != code) {
            return Err("the text or the thread audience changed since the review. Run mallee relay review again".into());
        }
        if !known_plaintext(&tx, &self.origin, org, thread, log, id, &plaintext, &history, &me, wrap)? {
            let epoch = history.epoch();
            let entry = history.entries.last().ok_or("missing signed thread membership")?;
            let epoch_key = membership::unwrap_epoch_key(entry, &me, wrap)?;
            let sealed = envelope::seal(&self.origin, org, thread, epoch, id, &me, &epoch_key, key, &plaintext)?;
            tx.execute(
                "INSERT INTO thread_outbox(log, id, body, epoch) VALUES (?1, ?2, ?3, ?4)",
                params![log, id, sealed, epoch],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn checkpoint(&self, root: &Path, log: &str) -> Result<envelope::SignedCheckpoint, String> {
        let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
        let key = self.key.as_ref().ok_or("missing device key")?;
        let wrap = self.wrap.as_ref().ok_or("missing relay wrapping key. Unlock the OS keychain and retry")?;
        let me = self.device_record()?;
        let db = self.client(root, log)?;
        let (history, quarantined) = membership::load_local_history(&db, &self.origin, log, &me, wrap)?;
        if quarantined {
            return Err(format!(
                "thread {log} is quarantined after a rollback or split view. Preserve the database and inspect before resuming"
            ));
        }
        let seq = head(&db, log).map_err(|e| e.to_string())?;
        let log_checkpoint = checkpoint(&db, log, seq).map_err(|e| e.to_string())?.unwrap_or_default();
        Ok(envelope::SignedCheckpoint::sign(
            &self.origin,
            org,
            thread,
            seq,
            log_checkpoint,
            history.epoch(),
            history.head().to_owned(),
            key,
        ))
    }

    pub fn verify_checkpoint(&self, root: &Path, log: &str, input: impl Read) -> Result<String, String> {
        let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
        let wrap = self.wrap.as_ref().ok_or("missing relay wrapping key. Unlock the OS keychain and retry")?;
        let me = self.device_record()?;
        let mut raw = Vec::new();
        input.take(4096).read_to_end(&mut raw).map_err(|e| e.to_string())?;
        let cp: envelope::SignedCheckpoint =
            serde_json::from_slice(&raw).map_err(|_| "invalid signed checkpoint JSON".to_owned())?;
        if !cp.valid(&self.origin, org, thread) {
            return Err("invalid checkpoint signature or thread identity".into());
        }
        let mut db = self.client(root, log)?;
        let (history, _) = membership::load_local_history(&db, &self.origin, log, &me, wrap)?;
        // Signer must be a verified member device in our signed membership history.
        let known_signer = if (cp.epoch as usize) <= history.entries.len() {
            history.entries[cp.epoch as usize - 1].change.members.iter().any(|m| m.signing == cp.signer)
        } else {
            history.members.values().any(|m| m.signing == cp.signer)
        };
        if !known_signer {
            return Err("checkpoint signer is not a verified member of this thread".into());
        }
        if (cp.epoch as usize) <= history.heads.len() && history.heads[cp.epoch as usize - 1] != cp.membership_head {
            membership::quarantine(&mut db, log)?;
            return Err(format!(
                "split view detected on {log} membership at epoch {}; thread quarantined",
                cp.epoch
            ));
        }
        let local_seq = head(&db, log).map_err(|e| e.to_string())?;
        if cp.seq <= local_seq {
            let local_at = checkpoint(&db, log, cp.seq).map_err(|e| e.to_string())?.unwrap_or_default();
            if local_at != cp.log_checkpoint {
                membership::quarantine(&mut db, log)?;
                return Err(format!(
                    "split view detected on {log} log history at seq {}; thread quarantined",
                    cp.seq
                ));
            }
        }
        if cp.seq == local_seq && cp.epoch == history.epoch() {
            Ok(format!("checkpoint match at epoch {} seq {}", cp.epoch, cp.seq))
        } else if cp.seq > local_seq || cp.epoch > history.epoch() {
            Ok(format!("checkpoint consistent; peer ahead (epoch {} seq {})", cp.epoch, cp.seq))
        } else {
            Ok(format!("checkpoint consistent; local ahead (epoch {} seq {})", history.epoch(), local_seq))
        }
    }

    /// Sign in, then verify and store the membership and posts this copy is missing. Sends no draft.
    pub(super) fn pull(
        &self,
        root: &Path,
        log: &str,
        input: &mut impl BufRead,
        out: &mut impl Write,
    ) -> Result<(Connection, membership::ThreadHistory, i64), SyncError> {
        let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
        let me = self.device_record()?;
        let wrap = self.wrap.as_ref().ok_or("missing relay wrapping key. Unlock the OS keychain and retry")?;
        self.resume(input, out)?;
        let mut history = membership::sync_history(self, root, log, input, out)?;
        let mut db = self.client(root, log)?;
        let after = head(&db, log).map_err(|e| e.to_string())?;
        let after =
            catch_up_verified(self, root, &mut db, log, org, thread, &me, wrap, &mut history, after, None, input, out)?;
        Ok((db, history, after))
    }

    /// Catch up with the relay, then send this thread's drafts in order.
    pub fn sync(
        &self,
        root: &Path,
        log: &str,
        input: &mut impl BufRead,
        out: &mut impl Write,
    ) -> Result<(), SyncError> {
        let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
        let me = self.device_record()?;
        let wrap = self.wrap.as_ref().ok_or("missing relay wrapping key. Unlock the OS keychain and retry")?;
        // Learn what committed before a lost receipt, then send the oldest remaining item.
        let (mut db, mut history, mut after) = self.pull(root, log, input, out)?;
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
                after = catch_up_verified(
                    self,
                    root,
                    &mut db,
                    log,
                    org,
                    thread,
                    &me,
                    wrap,
                    &mut history,
                    current,
                    None,
                    input,
                    out,
                )?;
                continue;
            }
            if blocked {
                return Err(conflict(log, &id).into());
            }
            let epoch = history.epoch();
            if draft_epoch != epoch {
                return Err(format!(
                    "thread audience changed since draft {id:?} was queued (epoch {draft_epoch} -> {epoch}). Inspect with mallee relay membership list and confirm with mallee relay membership confirm"
                )
                .into());
            }
            if envelope::verify_outer(&body, &self.origin, org, thread, &id, Some(epoch), Some((&me.account, &me.signing)))
                .is_err()
            {
                return Err("local draft is not a valid sealed post envelope".into());
            }
            send(out, &Request::Append { log: log.into(), id: id.clone(), body: STANDARD.encode(&body), epoch })?;
            let seq = match receive(input)? {
                Reply::Stored { log: name, id: stored, seq } if name == log && stored == id && seq > after => seq,
                Reply::Unauthorized => return Err(SyncError::Refused),
                Reply::Forbidden => {
                    if let Ok(fresh) = membership::sync_history(self, root, log, input, out)
                        && fresh.epoch() != epoch
                    {
                        return Err(format!(
                            "thread audience changed while sending draft {id:?} (epoch {epoch} -> {}). Inspect with mallee relay membership list and confirm with mallee relay membership confirm",
                            fresh.epoch()
                        )
                        .into());
                    }
                    return Err(FORBIDDEN.into());
                }
                Reply::Quota => {
                    return Err(format!("relay quota reached for {log}; draft {id:?} is still queued").into());
                }
                Reply::Conflict => {
                    catch_up_verified(
                        self,
                        root,
                        &mut db,
                        log,
                        org,
                        thread,
                        &me,
                        wrap,
                        &mut history,
                        after,
                        None,
                        input,
                        out,
                    )?;
                    return Err(conflict(log, &id).into());
                }
                _ => return Err("unexpected relay receipt".into()),
            };
            // Other clients may have appended between our read and our write.
            after = catch_up_verified(
                self,
                root,
                &mut db,
                log,
                org,
                thread,
                &me,
                wrap,
                &mut history,
                after,
                Some(Event { seq, id, body }),
                input,
                out,
            )?;
        }
    }
}

impl Session {
    #[allow(clippy::too_many_arguments)]
    /// Sync, then verify and store live events as the relay commits them, printing each like `read`.
    /// Returns only with an error. `shown` is the last sequence printed, kept across reconnects.
    /// `caught_up` turns true once the relay's replay boundary arrives.
    pub fn watch(
        &self,
        root: &Path,
        log: &str,
        input: &mut impl BufRead,
        out: &mut impl Write,
        display: &mut impl Write,
        shown: &mut Option<i64>,
        caught_up: &mut bool,
    ) -> Result<(), SyncError> {
        self.sync(root, log, input, out)?;
        self.stream(root, log, input, out, |after| {
            *caught_up = true;
            if shown.is_none_or(|seq| after > seq) {
                // Another local sync may have stored more than this stream has delivered.
                *shown = Some(self.read_from(root, log, shown.unwrap_or(0), display)?);
            }
            Ok(())
        })
    }

    /// Verify and store live events on a caught-up connection. `each` runs at the replay boundary, after
    /// every later burst and on heartbeats, with the last stored sequence. Returns only with an error.
    pub(super) fn stream(
        &self,
        root: &Path,
        log: &str,
        input: &mut impl BufRead,
        out: &mut impl Write,
        mut each: impl FnMut(i64) -> Result<(), String>,
    ) -> Result<(), SyncError> {
        let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
        let me = self.device_record()?;
        let wrap = self.wrap.as_ref().ok_or("missing relay wrapping key. Unlock the OS keychain and retry")?;
        let mut db = self.client(root, log)?;
        let (history, _) = membership::load_local_history(&db, &self.origin, log, &me, wrap)?;
        let mut after = head(&db, log).map_err(|e| e.to_string())?;
        let checkpoint = checkpoint(&db, log, after).map_err(|e| e.to_string())?;
        send(out, &Request::Watch { log: log.into(), after, checkpoint })?;
        loop {
            after = match round(&mut db, &self.origin, log, org, thread, &me, wrap, &history, after, None, input)? {
                CatchUp::Done(seq) | CatchUp::More(seq) => seq,
                CatchUp::NeedEpoch(_) => return Err(NEW_EPOCH.into()),
            };
            each(after)?;
        }
    }

    /// Announce this device for `ttl` seconds (0 leaves) and print who is here. Nothing enters the log.
    pub fn presence(
        &self,
        log: &str,
        ttl: u32,
        input: &mut impl BufRead,
        out: &mut impl Write,
        display: &mut impl Write,
    ) -> Result<(), SyncError> {
        self.resume(input, out)?;
        for item in self.here(log, Some(ttl), input, out)? {
            send(display, &item)?;
        }
        Ok(())
    }

    /// The presence request on a signed-in connection. No `ttl` neither announces nor leaves. The answer is the relay's unsigned claim.
    pub(super) fn here(
        &self,
        log: &str,
        ttl: Option<u32>,
        input: &mut impl BufRead,
        out: &mut impl Write,
    ) -> Result<Vec<super::Here>, SyncError> {
        send(out, &Request::Presence { log: log.into(), ttl })?;
        match receive(input)? {
            Reply::Present { here } => Ok(here),
            Reply::Unauthorized => Err(SyncError::Refused),
            Reply::Forbidden => Err(FORBIDDEN.into()),
            _ => Err("unexpected relay presence reply".into()),
        }
    }
}

/// Reconnect delays double from one second to a minute. After 15 minutes without reaching the
/// replay boundary, give up and report the relay unreachable.
pub(super) struct Backoff {
    pub delay: Duration,
    pub since: Option<Instant>,
}

impl Backoff {
    const FIRST: Duration = Duration::from_secs(1);
    const MAX: Duration = Duration::from_secs(60);
    pub const HORIZON: Duration = Duration::from_secs(15 * 60);

    pub fn new() -> Self {
        Self { delay: Self::FIRST, since: None }
    }
    pub fn reset(&mut self) {
        *self = Self::new();
    }
    // ponytail: no jitter; add it if many clients reconnect to one relay at once.
    pub fn next(&mut self, now: Instant) -> Option<Duration> {
        let since = *self.since.get_or_insert(now);
        if now.duration_since(since) >= Self::HORIZON {
            return None;
        }
        let delay = self.delay;
        self.delay = (delay * 2).min(Self::MAX);
        Some(delay)
    }
}

/// Only a lost connection or a new epoch is worth another attempt. Everything else, including a refusal,
/// rollback, tampered post or full quota, is an answer and must stop the client.
pub(super) fn retryable(error: &str) -> bool {
    disconnected(error) || error == NEW_EPOCH
}

/// The connection was lost, so the relay gave no answer.
pub(super) fn disconnected(error: &str) -> bool {
    error == DROPPED || error == super::TORN
}

pub(super) fn unreachable(error: &str) -> String {
    format!("relay unreachable for 15 minutes ({error}). Your local copy and drafts are kept")
}

/// Follow a log across connection drops, network changes and relay restarts.
fn follow(
    root: &Path,
    session: &Session,
    log: &str,
    mut open: impl FnMut() -> Result<super::remote::Link, String>,
) -> Result<(), String> {
    let mut backoff = Backoff::new();
    let mut shown = None;
    loop {
        let mut caught_up = false;
        let result = open().map_err(SyncError::Other).and_then(|mut link| {
            let (input, out) = (&mut link.input, &mut link.output);
            let result = session.watch(root, log, input, out, &mut io::stdout(), &mut shown, &mut caught_up);
            // The relay may still be streaming, and a watch never reads its input again.
            drop((link.input, link.output));
            let _ = link.child.kill();
            let _ = link.child.wait();
            result
        });
        let error = match result {
            Ok(()) => return Ok(()),
            Err(SyncError::Refused) => {
                keychain::forget(root, Some(session), Forget::Session)?;
                return Err(DENIED.into());
            }
            Err(SyncError::Other(e)) if retryable(&e) => e,
            Err(SyncError::Other(e)) => return Err(e),
        };
        if caught_up {
            backoff.reset();
        }
        let Some(delay) = backoff.next(Instant::now()) else {
            return Err(unreachable(&error));
        };
        eprintln!("relay connection lost ({error}); retrying in {} s", delay.as_secs());
        std::thread::sleep(delay);
    }
}

fn conflict(log: &str, id: &str) -> String {
    format!("relay log {log:?}, event {id:?} has different bytes. Any pending draft was retained")
}

#[allow(clippy::too_many_arguments)]
fn known_plaintext(
    db: &Connection,
    origin: &str,
    org: &str,
    thread: &str,
    log: &str,
    id: &str,
    plaintext: &[u8],
    history: &membership::ThreadHistory,
    me: &roster::Device,
    wrap: &super::keys::Secret,
) -> Result<bool, String> {
    let mut stmt = db
        .prepare(
            "SELECT body FROM thread_outbox WHERE log = ?1 AND id = ?2
             UNION ALL SELECT body FROM thread_events WHERE log = ?1 AND id = ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows: Vec<Vec<u8>> = stmt
        .query_map(params![log, id], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    if rows.is_empty() {
        return Ok(false);
    }
    for body in rows {
        let Ok(opened) = envelope::open(&body, origin, org, thread, id, history, me, wrap) else {
            return Err(conflict(log, id));
        };
        if opened.plaintext.as_deref().map(Vec::as_slice) != Some(plaintext) {
            return Err(conflict(log, id));
        }
    }
    Ok(true)
}

pub(super) fn receive<T: serde::de::DeserializeOwned>(input: &mut impl BufRead) -> Result<T, String> {
    let bytes = line(input)?.ok_or(DROPPED)?;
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
    db.execute_batch(ARRIVED).map_err(|e| e.to_string())?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    for Event { id, seq, body } in events {
        tx.execute(
            "INSERT OR IGNORE INTO thread_arrived(log, id, asked, got)
             VALUES (?1, ?2, (SELECT at FROM thread_heard WHERE log=?1), unixepoch())",
            [log, id],
        )
        .map_err(|e| e.to_string())?;
        if record(&tx, log, id, body).map_err(|e| e.to_string())? != Some(*seq) {
            return Err("inconsistent relay sequence".into());
        }
        // Another writer can claim a pending ID. Keep its log entry and preserve our different draft.
        tx.execute("DELETE FROM thread_outbox WHERE log = ?1 AND id = ?2 AND body = ?3", params![log, id, body])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

enum CatchUp {
    Done(i64),
    More(i64),
    NeedEpoch(i64),
}

#[allow(clippy::too_many_arguments)]
fn catch_up_verified(
    session: &Session,
    root: &Path,
    db: &mut Connection,
    log: &str,
    org: &str,
    thread: &str,
    me: &roster::Device,
    wrap: &super::keys::Secret,
    history: &mut membership::ThreadHistory,
    after: i64,
    receipt: Option<Event>,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<i64, SyncError> {
    match catch_up(db, &session.origin, log, org, thread, me, wrap, history, after, receipt.as_ref(), input, out)? {
        CatchUp::Done(seq) | CatchUp::More(seq) => Ok(seq),
        CatchUp::NeedEpoch(progress) => {
            *history = membership::sync_history(session, root, log, input, out)?;
            match catch_up(db, &session.origin, log, org, thread, me, wrap, history, progress, receipt.as_ref(), input, out)? {
                CatchUp::Done(seq) | CatchUp::More(seq) => Ok(seq),
                CatchUp::NeedEpoch(_) => Err("relay sent post for unknown membership epoch".into()),
            }
        }
    }
}

pub(super) fn last_epoch(db: &Connection, origin: &str, org: &str, thread: &str, log: &str, after: i64) -> Result<u32, String> {
    if after <= 0 {
        return Ok(0);
    }
    let (id, body): (String, Vec<u8>) = db
        .query_row("SELECT id, body FROM thread_events WHERE log=?1 AND seq=?2", params![log, after], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|e| e.to_string())?;
    Ok(envelope::verify_outer(&body, origin, org, thread, &id, None, None)?.header.epoch)
}

#[allow(clippy::too_many_arguments)]
fn catch_up(
    db: &mut Connection,
    origin: &str,
    log: &str,
    org: &str,
    thread: &str,
    me: &roster::Device,
    wrap: &super::keys::Secret,
    history: &membership::ThreadHistory,
    mut after: i64,
    receipt: Option<&Event>,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<CatchUp, SyncError> {
    // Each read returns one bounded page. Ask again from its end until the snapshot is complete.
    loop {
        let checkpoint = checkpoint(db, log, after).map_err(|e| e.to_string())?;
        send(out, &Request::Read { log: log.into(), after, checkpoint })?;
        match round(db, origin, log, org, thread, me, wrap, history, after, receipt, input)? {
            CatchUp::More(seq) => after = seq,
            done => return Ok(done),
        }
    }
}

/// Receive frames up to one `end`, verifying and storing each event in order.
#[allow(clippy::too_many_arguments)]
fn round(
    db: &mut Connection,
    origin: &str,
    log: &str,
    org: &str,
    thread: &str,
    me: &roster::Device,
    wrap: &super::keys::Secret,
    history: &membership::ThreadHistory,
    mut after: i64,
    receipt: Option<&Event>,
    input: &mut impl BufRead,
) -> Result<CatchUp, SyncError> {
    let start = after;
    // The rule spans pages and live bursts: start from the last stored event's epoch.
    let mut min_epoch = last_epoch(db, origin, org, thread, log, after)?;
    // Bound the buffer to 4 MiB of bodies. Never wait on a remote peer with a SQLite lock.
    let mut batch = Vec::new();
    let mut need_epoch = false;
    loop {
        let incoming = line(input);
        let Ok(Some(bytes)) = incoming else {
            // A torn final frame must not erase the complete prefix received before it.
            remember(db, log, &batch)?;
            return Err(incoming.err().unwrap_or_else(|| DROPPED.into()).into());
        };
        let reply = frame(&bytes).ok_or("invalid relay response")?;
        let Reply::Event { log: name, id, seq, body } = reply else {
            return match reply {
                // A page that claims more must have advanced, or a relay could loop the client forever.
                Reply::End { log: name, seq, more }
                    if name == log
                        && (need_epoch
                            || seq == after && (if more { seq > start } else { receipt.is_none_or(|e| e.seq <= seq) })) =>
                {
                    remember(db, log, &batch)?;
                    if !need_epoch && !more {
                        heard(db, log)?;
                    }
                    Ok(if need_epoch {
                        CatchUp::NeedEpoch(after)
                    } else if more {
                        CatchUp::More(seq)
                    } else {
                        CatchUp::Done(seq)
                    })
                }
                Reply::Unauthorized => Err(SyncError::Refused),
                Reply::Forbidden => Err(FORBIDDEN.into()),
                Reply::Ahead => {
                    membership::quarantine(db, log)?;
                    Err("relay is behind the local copy; thread quarantined".into())
                }
                Reply::Diverged => {
                    membership::quarantine(db, log)?;
                    Err("relay history differs from the local copy; thread quarantined".into())
                }
                _ => Err("unexpected event or gap in relay replay".into()),
            };
        };
        if need_epoch {
            continue;
        }
        if name != log || !valid(&id) || after.checked_add(1) != Some(seq) {
            return Err("unexpected event or gap in relay replay".into());
        }
        let body = decode(&body).ok_or("invalid relay body")?;
        if let Some(sent) = receipt
            && ((seq == sent.seq) != (id == sent.id) || seq == sent.seq && body != sent.body)
        {
            return Err("receipt does not match relay replay".into());
        }
        // Verify envelope signature, author membership, routing context, monotonic epoch, and AEAD tag before storing.
        match envelope::verify_outer(&body, origin, org, thread, &id, None, None) {
            Ok(env) if env.header.epoch > history.epoch() => {
                remember(db, log, &batch)?;
                batch.clear();
                need_epoch = true;
                continue;
            }
            Ok(_) => {
                let opened = envelope::open(&body, origin, org, thread, &id, history, me, wrap)?;
                if opened.header.epoch < min_epoch {
                    return Err("relay replayed an older epoch post after a newer epoch".into());
                }
                min_epoch = opened.header.epoch;
            }
            Err(e) => return Err(e.into()),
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

fn password(from_stdin: bool) -> Result<Zeroizing<String>, String> {
    let secret = if from_stdin {
        if io::stdin().is_terminal() {
            return Err("use the hidden password prompt on a terminal".into());
        }
        let mut line = Zeroizing::new(String::with_capacity(auth::MAX_PASSWORD_INPUT + 3));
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
            .map(Zeroizing::new)
            .map_err(|_| "cannot prompt for a password on the controlling terminal")?
    };
    auth::normalized_password(&secret)
        .ok_or_else(|| "choose a password of 15–128 characters without line breaks or NUL".into())
}

/// One organization command on a pipe already resumed. Each item found is a JSON line on `display`.
pub(super) fn manage(
    command: org::Command,
    input: &mut impl BufRead,
    out: &mut impl Write,
    display: &mut impl Write,
) -> Result<String, SyncError> {
    let mut request = Request::Manage(command);
    loop {
        send(out, &request)?;
        let Request::Manage(command) = &mut request else { unreachable!() };
        match receive(input)? {
            Reply::Changed { still } if !command.query() => {
                return Ok(still.iter().fold("updated".into(), |said, s| format!("{said}\nbut {s}, by another grant")));
            }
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

pub(super) fn register(
    name: &str,
    password: impl FnOnce() -> Result<Zeroizing<String>, String>,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<(), String> {
    hello(input)?;
    match sign_in(Request::Signup { name: name.into(), password: password()? }, input, out)? {
        Reply::Registered => Ok(()),
        _ => Err("relay registration failed".into()),
    }
}

/// Sign in and keep the session in the OS keychain. One that cannot be kept is revoked.
pub(super) fn log_in(
    root: &Path,
    name: &str,
    password: impl FnOnce() -> Result<Zeroizing<String>, String>,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<Session, String> {
    let session = Session::login(DeviceSource::Keychain(root), name, password, input, out)?;
    if let Err(e) = keychain::save(root, &session) {
        session.revoke(input, out).map_err(|_| format!("{e}. Remote session revocation unconfirmed"))?;
        return Err(e);
    }
    Ok(session)
}

enum Operation<'a> {
    Signup { name: &'a str, from_stdin: bool },
    Login { name: &'a str, from_stdin: bool },
    Logout(Forget),
    Device,
    Whoami,
    Sync(&'a str),
    Watch(&'a str),
    Presence(&'a str),
    Manage(org::Command),
    Roster(roster::Roster<'a>),
    /// `roster init` with the kit through pipes, for a screen that shows it itself.
    KitPiped(roster::Roster<'a>),
    Membership(membership::Membership<'a>),
    Rotate { org: &'a str, thread: &'a str, admit: Option<Vec<&'a str>>, remote: Option<&'a str>, stdio: bool },
    Recover(&'a str),
}

fn confirm_rotate(prompt: &str) -> Result<bool, String> {
    let mut err = io::stderr().lock();
    err.write_all(prompt.as_bytes()).and_then(|()| err.flush()).map_err(|e| e.to_string())?;
    let mut answer = String::new();
    if io::stdin().read_line(&mut answer).map_err(|e| e.to_string())? == 0 {
        return Ok(false);
    }
    Ok(matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes"))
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
            register(name, || password(from_stdin), input, out)?;
            Ok(format!("registered {name}"))
        }
        (Operation::Login { name, from_stdin }, None) => {
            log_in(root, name, || password(from_stdin), input, out)?;
            Ok(format!("signed in as {name}"))
        }
        (Operation::Logout(what), Some(session)) => {
            session.log_out(root, what, input, out)?;
            Ok("signed out".into())
        }
        (op, Some(session)) => {
            let result = match op {
                Operation::Roster(command) => session
                    .resume(input, out)
                    .and_then(|()| session.roster(command, input, out, display, roster::prompt)),
                Operation::KitPiped(command) => session
                    .resume(input, out)
                    .and_then(|()| session.roster(command, input, out, display, roster::piped_prompt)),
                Operation::Membership(command) => {
                    session.resume(input, out).and_then(|()| session.membership(root, command, input, out, display))
                }
                Operation::Rotate { org, thread, admit, remote, stdio } => session.resume(input, out).and_then(|()| {
                    let mut ask = confirm_rotate;
                    let interactive = !stdio && io::stdin().is_terminal() && io::stderr().is_terminal();
                    session.rotate_with(
                        root,
                        org,
                        thread,
                        admit.as_deref(),
                        remote,
                        stdio,
                        input,
                        out,
                        display,
                        interactive.then_some(&mut ask as membership::ConfirmRotate<'_>),
                    )
                }),
                Operation::Manage(command) => {
                    session.resume(input, out).and_then(|()| manage(command, input, out, display))
                }
                Operation::Device => session.resume(input, out).and_then(|()| session.device().map_err(Into::into)),
                Operation::Whoami => session.resume(input, out).map(|()| session.user.name.clone()),
                Operation::Sync(log) => {
                    session.warn_legacy(root);
                    session
                        .sync(root, log, input, out)
                        .and_then(|()| session.learn_names(root, log, input, out))
                        .map(|()| String::new())
                }
                Operation::Watch(log) => {
                    session.watch(root, log, input, out, display, &mut None, &mut false).map(|()| String::new())
                }
                Operation::Presence(log) => {
                    session.presence(log, PRESENCE_TTL, input, out, display).map(|()| String::new())
                }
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

fn is_pipe(fd: impl std::os::fd::AsFd) -> bool {
    rustix::fs::fstat(fd).is_ok_and(|s| rustix::fs::FileType::from_raw_mode(s.st_mode) == rustix::fs::FileType::Fifo)
}

/// Asked for again once a minute: the rest is for the way there, so that nobody drops out between two asks.
pub(super) const PRESENCE_TTL: u32 = 90;

pub(super) fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let (args, remote_name) = match args {
        [args @ .., "--remote", name] => (args, Some(*name)),
        _ => (args, None),
    };
    let (args, stdio) = args.strip_suffix(&["--stdio"]).map_or((args, false), |args| (args, true));
    let (args, piped) = args.strip_suffix(&["--kit-pipe"]).map_or((args, false), |args| (args, true));
    if stdio && remote_name.is_some() {
        return Err(super::HELP.into());
    }
    let op = match args {
        ["roster", rest @ ..] => Operation::Roster(roster::Roster::parse(rest).ok_or(super::HELP)?),
        ["membership", rest @ ..] if rest.first() == Some(&"rotate") => {
            let (org, thread, admit) = membership::parse_rotate(rest).ok_or(super::HELP)?;
            Operation::Rotate { org, thread, admit, remote: remote_name, stdio }
        }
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
        ["watch", log] if org::valid_log(log) => Operation::Watch(log),
        ["presence", log] if org::valid_log(log) => Operation::Presence(log),
        _ => return Err(super::HELP.into()),
    };
    // A kit is never written where a person's terminal or a file would keep it by accident.
    let op = match op {
        Operation::Roster(command @ roster::Roster::Init(_)) if piped && !stdio => {
            if io::stdin().is_terminal() || io::stdout().is_terminal() || !is_pipe(io::stdout()) {
                return Err("--kit-pipe is for a program that reads the kit through a pipe".into());
            }
            // (an agent's tool shell reads pipes too: the kit is a person's alone)
            // (what gave it away is said, so that a person wrongly taken for one has a way out)
            if let Some(why) = super::agent_here() {
                return Err(format!(
                    "--kit-pipe is refused where an agent runs ({why}): a recovery kit is for a person. Start mallee from a terminal of your own, outside any agent, or unset it if you set it yourself"
                )
                .into());
            }
            Operation::KitPiped(command)
        }
        _ if piped => return Err(super::HELP.into()),
        op => op,
    };
    // Refuse bad names before the keychain, the disk or the network is touched.
    if let Operation::Login { name, .. } | Operation::Signup { name, .. } = op
        && !auth::name_ok(name)
    {
        return Err(
            "account names start with a lowercase ASCII letter, then letters, digits, - or _ (32 maximum). \"you\" is taken".into()
        );
    }
    let remote = remote_name.map(|name| super::remote::find(root, name)).transpose()?;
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
    } else if let (Operation::Watch(log), Some(session)) = (&op, &session) {
        follow(root, session, log, || super::remote::open(remote.as_ref()))?;
    } else {
        let mut link = super::remote::open(remote.as_ref())?;
        let result = exchange(root, op, session, &mut link.input, &mut link.output, &mut io::stdout());
        // Close both ends, or a relay still replaying after a client error would block on its output.
        drop((link.input, link.output));
        let status = link.child.wait().map_err(|e| e.to_string())?;
        let message = result?;
        if !status.success() {
            return Err("relay exited unexpectedly".into());
        }
        if !message.is_empty() {
            println!("{message}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnects_back_off_to_a_minute_and_give_up_at_the_horizon() {
        let start = Instant::now();
        let mut b = Backoff::new();
        let delays: Vec<u64> = (0..8).map(|_| b.next(start).unwrap().as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 32, 60, 60]);
        assert!(b.next(start + Backoff::HORIZON - Duration::from_secs(1)).is_some());
        assert!(b.next(start + Backoff::HORIZON).is_none());
        // Reaching the replay boundary starts a fresh horizon at one second.
        b.reset();
        assert_eq!(b.next(start + Backoff::HORIZON * 2), Some(Backoff::FIRST));
    }

    fn session(root: &Path) -> Session {
        let key = SigningKey::from_bytes(&[7; 32]);
        Session {
            origin: "a".repeat(32),
            user: auth::Identity {
                account: "b".repeat(32),
                name: "ada".into(),
                expires: crate::notes::now() + 3600,
            },
            token: "c".repeat(64),
            key: Some(key),
            new_key: false,
            root: Some(root.to_owned()),
            wrap: Some(Zeroizing::new([9; 32])),
        }
    }

    /// Follow scripted relays in turn. Returns the final error and how many connections were opened.
    fn followed(scripts: &[&str]) -> (String, usize) {
        let home = tempfile::tempdir().unwrap();
        let hello = format!(r#"{{"relay":{VERSION},"origin":"{}","challenge":"{}"}}"#, "a".repeat(32), "d".repeat(64));
        let mut opened = 0;
        let error = follow(home.path(), &session(home.path()), "lab/l", || {
            let script = scripts.get(opened).ok_or("no more relays")?;
            opened += 1;
            let mut cmd = std::process::Command::new("/bin/sh");
            cmd.args(["-c", &format!("echo '{hello}'; read -r _; {script}")]);
            super::super::remote::connect(cmd, None)
        })
        .unwrap_err();
        (error, opened)
    }

    #[test]
    fn an_answer_from_the_relay_stops_a_watch_even_if_the_relay_then_fails() {
        // Only the transport may be retried, whatever status the process ends with.
        for script in [r#"echo '{"op":"forbidden"}'; exit 1"#, "echo garbage; exit 255"] {
            let (error, opened) = followed(&[script, "exit 0"]);
            assert_eq!(opened, 1, "{script}: {error}");
            assert_ne!(error, "no more relays");
        }
        // A lost connection and a torn frame are retried, even if the process exits cleanly.
        for script in ["exit 0", "exit 255", r#"printf '{"op":'"#] {
            assert_eq!(followed(&[script]), ("no more relays".into(), 1), "{script}");
        }
    }

    #[test]
    fn a_refusal_or_damaged_history_is_never_retryable() {
        for fatal in [
            FORBIDDEN,
            "relay is behind the local copy; thread quarantined",
            "relay history differs from the local copy; thread quarantined",
            "relay replayed an older epoch post after a newer epoch",
            "relay quota reached for lab/l; draft \"x\" is still queued",
            "oversized relay frame",
            "invalid relay response",
        ] {
            assert!(!retryable(fatal), "{fatal}");
        }
        for lost in [DROPPED, NEW_EPOCH, super::super::TORN] {
            assert!(retryable(lost), "{lost}");
        }
    }
}
