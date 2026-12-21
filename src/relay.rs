//! A relay connection carries only ordered bytes. No agent session, repository or network listener.
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use rustix::fs::{Mode, OFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};

mod client;

const HELP: &str = "mallee relay serve --stdio
mallee relay queue <log> <id>     queue raw bytes from stdin
mallee relay sync <log> --stdio   exchange JSON lines with a relay until caught up
mallee relay read <log>           read the local committed copy
Log and event IDs must be 1–128 visible ASCII characters without spaces.
Experimental. No authentication or encryption. Use synthetic data only.";
const VERSION: u8 = 2;
const SCHEMA: i64 = 1;
const MAX_BODY: usize = 64 * 1024;
const MAX_FRAME: u64 = 96 * 1024; // base64 plus the JSON envelope, including the newline

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    relay: u8,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Append {
        log: String,
        id: String,
        body: String,
    },
    Read {
        log: String,
        after: i64,
        #[serde(default, deserialize_with = "read_checkpoint", skip_serializing_if = "Option::is_none")]
        checkpoint: Option<String>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Reply {
    Stored { log: String, id: String, seq: i64 },
    Event { log: String, id: String, seq: i64, body: String },
    End { log: String, seq: i64 },
    Conflict,
    Ahead,
    Diverged,
    Invalid,
}

fn private(metadata: &std::fs::Metadata, user: u32) -> bool {
    metadata.uid() == user && metadata.mode() & 0o777 == 0o700
}

fn directory(root: &std::path::Path, create: bool) -> io::Result<std::fs::File> {
    if !root.is_absolute() {
        return Err(io::Error::other("set an absolute XDG_DATA_HOME or HOME for the relay"));
    }
    if create {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(root)?;
    }
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let user = rustix::process::geteuid().as_raw();
    let parent = std::fs::File::from(rustix::fs::open(root, flags, Mode::empty())?);
    let metadata = parent.metadata()?;
    if metadata.uid() != user || metadata.mode() & 0o022 != 0 {
        return Err(io::Error::other(format!(
            "{} must be owned by the relay user and writable only by that user",
            root.display()
        )));
    }
    if create
        && let Err(e) = rustix::fs::mkdirat(&parent, "relay", Mode::from_raw_mode(0o700))
        && e != rustix::io::Errno::EXIST
    {
        return Err(e.into());
    }
    let init = std::fs::File::from(rustix::fs::openat(&parent, "relay", flags, Mode::empty())?);
    if !private(&init.metadata()?, user) {
        return Err(io::Error::other(format!(
            "{} must be owned by the relay user with mode 0700",
            root.join("relay").display()
        )));
    }
    Ok(init)
}

fn require_wal(db: &Connection) -> Result<(), String> {
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if mode != "wal" {
        return Err(format!("relay requires SQLite WAL, got {mode}. Use a local filesystem that supports WAL"));
    }
    Ok(())
}

fn open(root: &std::path::Path, name: &str, schema: &str) -> Result<Connection, String> {
    let init = directory(root, true).map_err(|e| e.to_string())?;
    // Concurrent first opens can fail the switch to WAL without waiting for SQLite's busy timeout.
    init.lock().map_err(|e| e.to_string())?;
    let mut db = crate::notes::connect_database(&root.join("relay"), name)?;
    // WAL mode persists in the file. Refuse unknown stores before changing their header.
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let fresh = version == 0
        && db
            .query_row("SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| r.get::<_, bool>(0))
            .map_err(|e| e.to_string())?;
    if !fresh && version != SCHEMA {
        return Err(format!(
            "unsupported relay schema {version} in {name} (expected {SCHEMA}). Use a matching build or a fresh data directory"
        ));
    }
    require_wal(&db)?;
    db.pragma_update(None, "synchronous", "FULL").map_err(|e| e.to_string())?;
    if fresh {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        tx.execute_batch(
            "CREATE TABLE events(
                log TEXT NOT NULL, seq INTEGER NOT NULL CHECK(seq>0), id TEXT NOT NULL,
                body BLOB NOT NULL, digest TEXT NOT NULL CHECK(length(digest)=64),
                PRIMARY KEY(log, seq), UNIQUE(log, id)
            );",
        )
        .map_err(|e| e.to_string())?;
        tx.execute_batch(schema).map_err(|e| e.to_string())?;
        tx.pragma_update(None, "user_version", SCHEMA).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    Ok(db)
}

// Only omission disables the check. Explicit null is not a checkpoint.
fn read_checkpoint<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    let value = String::deserialize(input)?;
    if value.len() != 64 || !value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(serde::de::Error::custom("invalid relay checkpoint"));
    }
    Ok(Some(value))
}

fn head(db: &Connection, log: &str) -> rusqlite::Result<i64> {
    db.query_row("SELECT coalesce(max(seq), 0) FROM events WHERE log = ?1", [log], |r| r.get(0))
}

fn checkpoint(db: &Connection, log: &str, seq: i64) -> rusqlite::Result<Option<String>> {
    if seq == 0 {
        return Ok(None);
    }
    db.query_row("SELECT digest FROM events WHERE log = ?1 AND seq = ?2", params![log, seq], |r| r.get(0)).map(Some)
}

/// The write lock covers lookup and sequence assignment. Only a committed event gets a receipt.
fn append(db: &mut Connection, log: &str, id: &str, body: &[u8]) -> rusqlite::Result<Option<i64>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let seq = record(&tx, log, id, body)?;
    tx.commit()?;
    Ok(seq)
}

fn record(tx: &Transaction<'_>, log: &str, id: &str, body: &[u8]) -> rusqlite::Result<Option<i64>> {
    let prior = tx
        .query_row("SELECT seq, body = ?3 FROM events WHERE log = ?1 AND id = ?2", params![log, id, body], |r| {
            Ok((r.get(0)?, r.get::<_, bool>(1)?))
        })
        .optional()?;
    if let Some((seq, same)) = prior {
        return Ok(same.then_some(seq));
    }
    let seq = head(tx, log)? + 1;
    // A restored relay can reuse a sequence, even with the same last event but a different prefix.
    let previous = checkpoint(tx, log, seq - 1)?.unwrap_or_default();
    let mut hash = Sha256::new();
    hash.update(b"mallee-relay-checkpoint-v1\0");
    for field in [log, &previous, id] {
        hash.update(field.as_bytes());
        hash.update([0]);
    }
    hash.update(body);
    let digest = crate::hex(&hash.finalize());
    tx.execute(
        "INSERT INTO events(log, seq, id, body, digest) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![log, seq, id, body, digest],
    )?;
    Ok(Some(seq))
}

fn valid(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_graphic())
}

fn decode(body: &str) -> Option<Vec<u8>> {
    STANDARD.decode(body).ok().filter(|b| b.len() <= MAX_BODY)
}

fn line(input: &mut impl BufRead) -> Result<Option<Vec<u8>>, String> {
    let mut bytes = Vec::new();
    if input.take(MAX_FRAME).read_until(b'\n', &mut bytes).map_err(|e| e.to_string())? == 0 {
        return Ok(None);
    }
    if !bytes.ends_with(b"\n") {
        return Err("incomplete or oversized relay frame".into());
    }
    Ok(Some(bytes))
}

// Serde also accepts positional arrays for these types. Relay frames are always objects.
fn frame<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    if !bytes.trim_ascii_start().starts_with(b"{") {
        return None;
    }
    serde_json::from_slice(bytes).ok()
}

fn send(out: &mut impl Write, frame: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_string(frame).map_err(|e| e.to_string())?;
    writeln!(out, "{text}").and_then(|()| out.flush()).map_err(|e| e.to_string())
}

// Freeze the end, then release each SQLite read before waiting on the pipe.
fn replay(
    db: &Connection,
    log: String,
    mut after: i64,
    expected: Option<String>,
    out: &mut impl Write,
) -> Result<(), String> {
    let end = head(db, &log).map_err(|e| e.to_string())?;
    if after > end {
        return send(out, &Reply::Ahead);
    }
    if expected.is_some() && checkpoint(db, &log, after).map_err(|e| e.to_string())? != expected {
        return send(out, &Reply::Diverged);
    }
    let mut row = db.prepare("SELECT id, body FROM events WHERE log = ?1 AND seq = ?2").map_err(|e| e.to_string())?;
    while after < end {
        after += 1;
        let (id, body): (String, Vec<u8>) =
            row.query_row(params![log, after], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        send(out, &Reply::Event { log: log.clone(), seq: after, id, body: STANDARD.encode(body) })?;
    }
    send(out, &Reply::End { log, seq: end })
}

fn serve(db: &mut Connection, input: &mut impl BufRead, out: &mut impl Write) -> Result<(), String> {
    send(out, &Hello { relay: VERSION })?;
    while let Some(bytes) = line(input)? {
        let reply = match frame(&bytes) {
            Some(Request::Append { log, id, body }) if valid(&log) && valid(&id) => {
                let Some(body) = decode(&body) else {
                    send(out, &Reply::Invalid)?;
                    continue;
                };
                match append(db, &log, &id, &body).map_err(|e| e.to_string())? {
                    Some(seq) => Reply::Stored { log, id, seq },
                    None => Reply::Conflict,
                }
            }
            Some(Request::Read { after: 0, checkpoint: Some(_), .. }) => Reply::Invalid,
            Some(Request::Read { log, after, checkpoint }) if valid(&log) && after >= 0 => {
                replay(db, log, after, checkpoint, out)?;
                continue;
            }
            _ => Reply::Invalid,
        };
        send(out, &reply)?;
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args == ["help"] || args.iter().any(|s| matches!(s.as_str(), "-h" | "--help")) {
        println!("{HELP}");
        return Ok(());
    }
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["serve", "--stdio"] => {
            serve(&mut open(&crate::data_dir(), "relay.db", "")?, &mut io::stdin().lock(), &mut io::stdout().lock())
        }
        ["queue" | "sync" | "read", log, ..] if !valid(log) => Err(format!("invalid relay log ID\n{HELP}")),
        ["queue", _, id] if !valid(id) => Err(format!("invalid relay event ID\n{HELP}")),
        ["queue", log, id] => client::queue(log, id, io::stdin().lock()),
        ["sync", log, "--stdio"] => client::sync(log, &mut io::stdin().lock(), &mut io::stdout().lock()),
        ["read", log] => client::read(log, &mut io::stdout().lock()),
        _ => Err(HELP.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wal_must_actually_be_active() {
        let db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        assert!(require_wal(&db).unwrap_err().contains("requires SQLite WAL"));
    }

    #[test]
    fn private_mode_alone_cannot_authorize_another_owners_directory() {
        let d = tempfile::tempdir().unwrap();
        let m = directory(d.path(), true).unwrap().metadata().unwrap();
        assert!(private(&m, m.uid()));
        assert!(!private(&m, m.uid().wrapping_add(1)));
    }
}
