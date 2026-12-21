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
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use zeroize::Zeroizing;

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
        let db = self.client(root, log)?;
        if !self.active() {
            return Err(DENIED.into());
        }
        let me = self.device_record()?;
        let wrap = self.wrap.as_ref().ok_or("missing relay wrapping key. Unlock the OS keychain and retry")?;
        let Some((org, thread)) = log.split_once('/') else { return Err("invalid relay log ID".into()) };
        let last = head(&db, log).map_err(|e| e.to_string())?;
        if last == 0 {
            return send(out, &Reply::End { log: log.into(), seq: 0 });
        }
        let (history, _quarantined) = membership::load_local_history(&db, &self.origin, log, &me, wrap)?;
        let mut stmt = db
            .prepare("SELECT seq, id, body FROM thread_events WHERE log = ?1 ORDER BY seq")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query([log]).map_err(|e| e.to_string())?;
        let mut seq = 0i64;
        let mut min_epoch = 0u32;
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
        send(out, &Reply::End { log: log.into(), seq })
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
        self.resume(input, out)?;
        self.warn_legacy(root);
        let mut history = membership::sync_history(self, root, log, input, out)?;
        let mut db = self.client(root, log)?;
        // Learn what committed before a lost receipt, then send the oldest remaining item.
        let mut after = head(&db, log).map_err(|e| e.to_string())?;
        after = catch_up_verified(self, root, &mut db, log, org, thread, &me, wrap, &mut history, after, None, input, out)?;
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

enum CatchUp {
    Done(i64),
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
        CatchUp::Done(seq) => Ok(seq),
        CatchUp::NeedEpoch(progress) => {
            *history = membership::sync_history(session, root, log, input, out)?;
            match catch_up(db, &session.origin, log, org, thread, me, wrap, history, progress, receipt.as_ref(), input, out)? {
                CatchUp::Done(seq) => Ok(seq),
                CatchUp::NeedEpoch(_) => Err("relay sent post for unknown membership epoch".into()),
            }
        }
    }
}

fn last_epoch(db: &Connection, origin: &str, org: &str, thread: &str, log: &str, after: i64) -> Result<u32, String> {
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
    let mut min_epoch = last_epoch(db, origin, org, thread, log, after)?;
    let checkpoint = checkpoint(db, log, after).map_err(|e| e.to_string())?;
    send(out, &Request::Read { log: log.into(), after, checkpoint })?;
    // Bound the buffer to 4 MiB of bodies. Never wait on a remote peer with a SQLite lock.
    let mut batch = Vec::new();
    let mut need_epoch = false;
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
                    if name == log && (need_epoch || seq == after && receipt.is_none_or(|e| e.seq <= seq)) =>
                {
                    remember(db, log, &batch)?;
                    Ok(if need_epoch { CatchUp::NeedEpoch(after) } else { CatchUp::Done(seq) })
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
