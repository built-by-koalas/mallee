//! A relay connection carries only ordered bytes. No agent session, repository or network listener.
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use rustix::fs::{Mode, OFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};

mod auth;
pub mod client;
mod device;
mod envelope;
mod keychain;
mod keys;
mod membership;
mod org;
mod roster;
pub mod ui;
pub use envelope::SignedCheckpoint;
pub use membership::Membership;
pub use roster::{Prompt, Roster, recover};

const HELP: &str = "mallee relay serve --stdio
mallee relay signup <name> [--stdio]   create a Mallee account
mallee relay login <name> [--stdio]    store a session in the OS keychain
mallee relay whoami [--stdio]          check the live session
mallee relay device [--stdio]          show the proven device public key
mallee relay roster fingerprint|list|renew|backup|check
mallee relay roster init|request|approve|retire|replace <fingerprint>
mallee relay recover <name>            reset with an offline kit on a verified device
mallee relay logout [--stdio]          revoke and forget the session
mallee relay logout --forget-device [--stdio]   also erase this local device key
mallee relay logout --local [--forget-device | --forget-all-devices]   forget without remote revocation
mallee relay org list
mallee relay org create|accept|members|devices|request-device|audit <org>
mallee relay org invite|remove|revoke <org> <account>
mallee relay org role <org> <account> <owner|admin|member>
mallee relay org approve|unapprove <org> <account> <public-key>
mallee relay group create <org> <group>   ·   group list <org>
mallee relay group add|remove <org> <group> <account>
mallee relay thread create <org> <thread>   ·   thread list <org>
mallee relay thread share|unshare <org> <thread> <group|account> <name>
mallee relay membership init|list|rotate|confirm <org> <thread>
mallee relay membership invite <org> <thread> <account> <fingerprint>
mallee relay membership accept <org> <thread> <issuer-fingerprint>
mallee relay post <log>           encrypt, sign and queue stdin with a random 128-bit ID
mallee relay queue <log> [<id>]   encrypt, sign and queue stdin (random 128-bit ID if omitted)
mallee relay sync <log> [--stdio] exchange JSON lines with a relay until caught up
mallee relay read <log>           verify and decrypt the local committed copy offline
mallee relay checkpoint <log>     print a signed checkpoint for out-of-band comparison
mallee relay checkpoint verify <log>  verify a peer's signed checkpoint on stdin; quarantine forks
Use org/thread for <log>. Names start with a lowercase letter and use a-z, digits, - or _ (32 maximum).
Event IDs use 1–128 visible ASCII characters without spaces. Add --stdio to org, group, thread or membership for a pipe.
Without --stdio, connect to the local relay. Passwords are prompted on the terminal.
Local signup and login can read a single password from a pipe with --password-stdin.
Posts are end-to-end encrypted and signed per epoch; routing metadata and timing remain visible to the relay.
Offline views (no network; nothing is sent to an agent or terminal):";
const VERSION: u8 = 8;
const SCHEMA: i64 = 7;
const MAX_BODY: usize = 64 * 1024;
const MAX_FRAME: u64 = 96 * 1024; // base64 plus the JSON envelope, including the newline

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    relay: u8,
    origin: String,
    challenge: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Signup {
        name: String,
        password: String,
    },
    Login {
        name: String,
        password: String,
    },
    Whoami {
        token: String,
    },
    Logout {
        token: String,
    },
    Prove {
        device: String,
        signature: String,
    },
    Manage(org::Command),
    Roster(roster::Command),
    Membership(membership::Command),
    Append {
        log: String,
        id: String,
        body: String,
        epoch: u32,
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
    Ready,
    Registered,
    Roster {
        entry: Option<Box<roster::Entry>>,
    },
    Membership {
        entry: Option<Box<membership::Entry>>,
    },
    MemberDevice {
        device: roster::Device,
    },
    Invite {
        invite: Box<membership::SignedInvite>,
    },
    ThreadState {
        frozen: bool,
        surviving: Vec<(String, String)>,
        accepted: Vec<membership::SignedAcceptance>,
        pending: Vec<membership::PendingSummary>,
    },
    Challenge {
        sealed: keys::Envelope,
    },
    Candidate {
        claim: roster::Claim,
    },
    Recovery {
        previous: String,
    },
    Changed,
    Forbidden,
    Page {
        items: Vec<org::Item>,
        more: bool,
    },
    Session {
        token: String,
        user: auth::Identity,
    },
    Identity {
        user: auth::Identity,
    },
    LoggedOut,
    Unauthorized,
    Limited,
    Stored {
        log: String,
        id: String,
        seq: i64,
    },
    Event {
        log: String,
        id: String,
        seq: i64,
        body: String,
    },
    End {
        log: String,
        seq: i64,
    },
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
    if !fresh && !(2..=SCHEMA).contains(&version) {
        return Err(format!(
            "unsupported relay schema {version} in {name} (expected {SCHEMA}). Use a matching build or a fresh data directory"
        ));
    }
    require_wal(&db)?;
    db.pragma_update(None, "synchronous", "FULL").map_err(|e| e.to_string())?;
    if version != SCHEMA {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        // The old namespace accepted any string, including "org/thread". Never adopt it as a grant.
        let server = name == "relay.db";
        if version < 4 {
            if !fresh {
                tx.execute_batch("ALTER TABLE events RENAME TO unscoped_events;").map_err(|e| e.to_string())?;
                if !server {
                    tx.execute_batch("DROP INDEX outbox_fifo; ALTER TABLE outbox RENAME TO unscoped_outbox;")
                        .map_err(|e| e.to_string())?;
                } else if version == 2 {
                    // Passwords and the relay ID survive. Earlier tokens have no device binding.
                    tx.execute_batch("ALTER TABLE sessions ADD COLUMN device TEXT; DELETE FROM sessions;")
                        .map_err(|e| e.to_string())?;
                }
            }
            tx.execute_batch(
                "CREATE TABLE thread_events(
                log TEXT NOT NULL, seq INTEGER NOT NULL CHECK(seq>0), id TEXT NOT NULL,
                body BLOB NOT NULL, digest TEXT NOT NULL CHECK(length(digest)=64),
                PRIMARY KEY(log, seq), UNIQUE(log, id)
            );",
            )
            .map_err(|e| e.to_string())?;
            if fresh || !server {
                tx.execute_batch(schema).map_err(|e| e.to_string())?;
            }
            if server {
                tx.execute_batch(org::SCHEMA).map_err(|e| e.to_string())?;
            }
        }
        if version < 5 {
            if server {
                tx.execute_batch(include_str!("relay/roster.sql")).map_err(|e| e.to_string())?;
            } else {
                tx.execute_batch("CREATE TABLE roster_pin(id INTEGER PRIMARY KEY CHECK(id=1),seq INTEGER NOT NULL,digest TEXT NOT NULL,expires INTEGER);")
                    .map_err(|e| e.to_string())?;
            }
        }
        if version < 6 {
            if !fresh && version >= 4 {
                tx.execute_batch(
                    "ALTER TABLE thread_events RENAME TO unsigned_thread_events;
                     CREATE TABLE thread_events(
                        log TEXT NOT NULL, seq INTEGER NOT NULL CHECK(seq>0), id TEXT NOT NULL,
                        body BLOB NOT NULL, digest TEXT NOT NULL CHECK(length(digest)=64),
                        PRIMARY KEY(log, seq), UNIQUE(log, id)
                    );",
                )
                .map_err(|e| e.to_string())?;
                if !server {
                    tx.execute_batch(
                        "DROP INDEX outbox_fifo; ALTER TABLE thread_outbox RENAME TO unsigned_thread_outbox;",
                    )
                    .map_err(|e| e.to_string())?;
                    tx.execute_batch(schema).map_err(|e| e.to_string())?;
                }
            }
            if server {
                tx.execute_batch(include_str!("relay/membership.sql")).map_err(|e| e.to_string())?;
            } else {
                tx.execute_batch("CREATE TABLE thread_pin(log TEXT PRIMARY KEY NOT NULL,epoch INTEGER NOT NULL,digest TEXT NOT NULL);")
                    .map_err(|e| e.to_string())?;
            }
        }
        if version < 7 {
            if !fresh && version == 6 {
                tx.execute_batch(
                    "ALTER TABLE thread_events RENAME TO plaintext_thread_events;
                     CREATE TABLE thread_events(
                        log TEXT NOT NULL, seq INTEGER NOT NULL CHECK(seq>0), id TEXT NOT NULL,
                        body BLOB NOT NULL, digest TEXT NOT NULL CHECK(length(digest)=64),
                        PRIMARY KEY(log, seq), UNIQUE(log, id)
                    );",
                )
                .map_err(|e| e.to_string())?;
                if !server {
                    tx.execute_batch(
                        "DROP INDEX outbox_fifo; ALTER TABLE thread_outbox RENAME TO plaintext_thread_outbox;",
                    )
                    .map_err(|e| e.to_string())?;
                    tx.execute_batch(schema).map_err(|e| e.to_string())?;
                }
            }
            if !server {
                tx.execute_batch(
                    "ALTER TABLE thread_pin ADD COLUMN quarantined INTEGER NOT NULL DEFAULT 0;
                     CREATE TABLE thread_membership_events(
                        log TEXT NOT NULL, epoch INTEGER NOT NULL CHECK(epoch>0),
                        digest TEXT NOT NULL CHECK(length(digest)=64), entry TEXT NOT NULL,
                        PRIMARY KEY(log, epoch)
                    );",
                )
                .map_err(|e| e.to_string())?;
            }
        }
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
    db.query_row("SELECT coalesce(max(seq), 0) FROM thread_events WHERE log = ?1", [log], |r| r.get(0))
}

fn checkpoint(db: &Connection, log: &str, seq: i64) -> rusqlite::Result<Option<String>> {
    if seq == 0 {
        return Ok(None);
    }
    db.query_row("SELECT digest FROM thread_events WHERE log = ?1 AND seq = ?2", params![log, seq], |r| r.get(0))
        .map(Some)
}

/// The write lock covers lookup and sequence assignment. Only a committed event gets a receipt.
fn append(
    db: &mut Connection,
    origin: &str,
    binding: &auth::Binding,
    log: String,
    id: String,
    body: &[u8],
    epoch: u32,
) -> rusqlite::Result<Reply> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(reply) = membership::denied(&tx, binding, &log, Some(epoch))? {
        return Ok(reply);
    }
    let Some(digest) = binding else { return Ok(Reply::Unauthorized) };
    let Some((org, thread)) = log.split_once('/') else { return Ok(Reply::Invalid) };
    let (account, device): (String, String) =
        tx.query_row("SELECT account, device FROM sessions WHERE digest=?1", [digest.as_slice()], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    if envelope::verify_outer(body, origin, org, thread, &id, Some(epoch), Some((&account, &device))).is_err() {
        return Ok(Reply::Invalid);
    }
    let seq = record(&tx, &log, &id, body)?;
    tx.commit()?;
    Ok(match seq {
        Some(seq) => Reply::Stored { log, id, seq },
        None => Reply::Conflict,
    })
}

fn record(tx: &Transaction<'_>, log: &str, id: &str, body: &[u8]) -> rusqlite::Result<Option<i64>> {
    let prior = tx
        .query_row("SELECT seq, body = ?3 FROM thread_events WHERE log = ?1 AND id = ?2", params![log, id, body], |r| {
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
        "INSERT INTO thread_events(log, seq, id, body, digest) VALUES (?1, ?2, ?3, ?4, ?5)",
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
    log: &str,
    mut after: i64,
    expected: Option<String>,
    denied: impl Fn() -> Result<Option<Reply>, String>,
    out: &mut impl Write,
) -> Result<(), String> {
    if let Some(reply) = denied()? {
        return send(out, &reply);
    }
    let finish = |out: &mut _, reply: Reply| send(out, &denied()?.unwrap_or(reply));
    let end = head(db, log).map_err(|e| e.to_string())?;
    if after > end {
        return finish(out, Reply::Ahead);
    }
    if expected.is_some() && checkpoint(db, log, after).map_err(|e| e.to_string())? != expected {
        return finish(out, Reply::Diverged);
    }
    let mut row =
        db.prepare("SELECT id, body FROM thread_events WHERE log = ?1 AND seq = ?2").map_err(|e| e.to_string())?;
    while after < end {
        after += 1;
        let (id, body): (String, Vec<u8>) =
            row.query_row(params![log, after], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        if let Some(reply) = denied()? {
            return send(out, &reply);
        }
        send(out, &Reply::Event { log: log.into(), seq: after, id, body: STANDARD.encode(body) })?;
    }
    finish(out, Reply::End { log: log.into(), seq: end })
}

fn serve(db: &mut Connection, input: &mut impl BufRead, out: &mut impl Write) -> Result<(), String> {
    db.pragma_update(None, "foreign_keys", true).map_err(|e| e.to_string())?;
    let origin =
        db.query_row("SELECT origin FROM relay WHERE id=1", [], |row| row.get(0)).map_err(|e| e.to_string())?;
    let hello = Hello { relay: VERSION, origin, challenge: crate::hex(&auth::random::<32>()?) };
    send(out, &hello)?;
    let mut challenge = Some(&hello);
    let mut roster_pending = None;
    let mut membership_pending = None;
    let mut pending: Option<auth::Pending> = None;
    let mut binding = None;
    while let Some(bytes) = line(input)? {
        let request = frame(&bytes);
        if !matches!(request, Some(Request::Roster(_))) {
            roster_pending = None;
        }
        if !matches!(request, Some(Request::Membership(_))) {
            membership_pending = None;
        }
        let reply = match request {
            None => {
                // A malformed reauthentication must not leave the previous account bound.
                binding = None;
                pending = None;
                Reply::Invalid
            }
            Some(Request::Prove { device, signature }) => {
                binding = None;
                if let (Some(hello), Some(session)) = (challenge.take(), pending.take())
                    && device::verify(db, hello, &session, &device, &signature).map_err(|e| e.to_string())?
                {
                    binding = Some(session.digest);
                    Reply::Ready
                } else {
                    Reply::Unauthorized
                }
            }
            Some(Request::Roster(command)) => {
                pending = None;
                if matches!(command, roster::Command::Recover { .. } | roster::Command::Reset { .. }) {
                    binding = None;
                    if matches!(command, roster::Command::Recover { .. }) && challenge.take().is_none() {
                        roster_pending = None;
                        send(out, &Reply::Unauthorized)?;
                        continue;
                    }
                }
                roster::handle(db, &hello.origin, &hello.challenge, &binding, &mut roster_pending, command)?
            }
            Some(Request::Membership(command)) => {
                pending = None;
                membership::handle(db, &hello.origin, &binding, &mut membership_pending, command)?
            }
            Some(Request::Manage(command)) => org::handle(db, &binding, command).map_err(|e| e.to_string())?,
            Some(Request::Append { .. } | Request::Read { .. }) if binding.is_none() => Reply::Unauthorized,
            Some(Request::Append { log, id, body, epoch }) if org::valid_log(&log) && valid(&id) && epoch > 0 => {
                match decode(&body) {
                    Some(body) => append(db, &hello.origin, &binding, log, id, &body, epoch).map_err(|e| e.to_string())?,
                    None => Reply::Invalid,
                }
            }
            Some(Request::Read { after: 0, checkpoint: Some(_), .. }) => Reply::Invalid,
            Some(Request::Read { log, after, checkpoint }) if org::valid_log(&log) && after >= 0 => {
                replay(
                    db,
                    &log,
                    after,
                    checkpoint,
                    || membership::denied(db, &binding, &log, None).map_err(|e| e.to_string()),
                    out,
                )?;
                continue;
            }
            Some(
                req
                @ (Request::Signup { .. } | Request::Login { .. } | Request::Whoami { .. } | Request::Logout { .. }),
            ) => {
                binding = None;
                auth::handle(db, &mut pending, req)?
            }
            _ => Reply::Invalid,
        };
        send(out, &reply)?;
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args == ["help"] || args.iter().any(|s| matches!(s.as_str(), "-h" | "--help")) {
        println!("{HELP}\n{}", ui::HELP);
        return Ok(());
    }
    let root = crate::data_dir();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    if !matches!(args.first(), Some(&"read" | &"queue" | &"post" | &"checkpoint"))
        && args.ends_with(&["--stdio"])
        && (io::stdin().is_terminal() || io::stdout().is_terminal())
    {
        return Err("relay --stdio requires a private duplex pipe".into());
    }
    match args.as_slice() {
        ["serve", "--stdio"] => {
            serve(&mut open(&root, "relay.db", auth::SCHEMA)?, &mut io::stdin().lock(), &mut io::stdout().lock())
        }
        ["logout", "--local"] | ["logout", "--local", "--forget-device" | "--forget-all-devices"] => {
            let what = match args.get(2) {
                Some(&"--forget-all-devices") => keychain::Forget::AllDevices,
                Some(_) => keychain::Forget::Device,
                None => keychain::Forget::Session,
            };
            keychain::forget(&root, None, what)?;
            eprintln!("Local session cleared. A remote token may remain valid until it expires.");
            Ok(())
        }
        ["post" | "queue" | "sync" | "read", log, ..] if !org::valid_log(log) => {
            Err(format!("invalid relay log ID\n{HELP}"))
        }
        ["checkpoint", "verify", log] if !org::valid_log(log) => Err(format!("invalid relay log ID\n{HELP}")),
        ["checkpoint", log] if *log != "verify" && !org::valid_log(log) => {
            Err(format!("invalid relay log ID\n{HELP}"))
        }
        ["post", _, "--review", _]
        | ["threads" | "view", ..]
        | ["show" | "review" | "drafts" | "handoff", _, ..] => ui::run(&root, &args),
        ["queue", _, id] if !valid(id) => Err(format!("invalid relay event ID\n{HELP}")),
        ["post", log] | ["queue", log] => {
            let id = keychain::load_with_device(&root)?.post(&root, log, io::stdin().lock())?;
            println!("{id}");
            Ok(())
        }
        ["queue", log, id] => keychain::load_with_device(&root)?.queue(&root, log, id, io::stdin().lock()),
        ["read", log] => keychain::load_with_device(&root)?.read(&root, log, &mut io::stdout().lock()),
        ["checkpoint", log] => {
            let cp = keychain::load_with_device(&root)?.checkpoint(&root, log)?;
            send(&mut io::stdout().lock(), &cp)
        }
        ["checkpoint", "verify", log] => {
            let msg = keychain::load_with_device(&root)?.verify_checkpoint(&root, log, io::stdin().lock())?;
            println!("{msg}");
            Ok(())
        }
        _ => client::run(&root, &args),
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
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let m = directory(d.path(), true).unwrap().metadata().unwrap();
        assert!(private(&m, m.uid()));
        assert!(!private(&m, m.uid().wrapping_add(1)));
    }
}
