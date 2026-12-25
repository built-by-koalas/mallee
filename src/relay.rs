//! A relay connection carries only ordered bytes. No agent session, repository or network listener.
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use rustix::fs::{Mode, OFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::sync::mpsc;
use std::time::{Duration, Instant};

mod auth;
pub mod client;
mod device;
mod envelope;
mod keychain;
mod keys;
mod membership;
mod ops;
mod org;
mod remote;
mod roster;
mod share;
pub mod ui;
pub mod team;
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
mallee relay membership init|list <org> <thread>
mallee relay membership rotate <org> <thread> [--admit <fingerprint>...]
mallee relay membership confirm <org> <thread> [<epoch> <head>]
mallee relay membership invite <org> <thread> <account> <fingerprint>
mallee relay membership accept <org> <thread> <issuer-fingerprint>
mallee relay post <log>           show who would read stdin; nothing is queued or sent
mallee relay post <log> --review <code>   encrypt, sign and queue exactly what was shown
mallee relay queue <log> [<id>] [--review <code>]   the same, with your own event ID
mallee relay sync <log> [--stdio] exchange JSON lines with a relay until caught up
mallee relay read <log>           verify and decrypt the local committed copy offline
mallee relay checkpoint <log>     print a signed checkpoint for out-of-band comparison
mallee relay checkpoint verify <log>  verify a peer's signed checkpoint on stdin; quarantine forks
mallee relay watch <log>          sync, then follow live posts, reconnecting with backoff
mallee relay presence <log>       announce this device for 90 s and list who is here
mallee relay remote add <name> <ssh-target> [--command <remote command>]   pin a relay reached over SSH
mallee relay remote list   ·   remote remove <name>
mallee relay ops backup <dest>    online SQLite snapshot into a new 0600 file
mallee relay ops restore <src> [--into <dir>]   restore and verify into a fresh 0700 dir
mallee relay ops export <org> <dest>   export one org's auditable metadata and ciphertext
mallee relay ops delete account|org|thread <target> --confirm <target>   tombstone and scrub
mallee relay ops migrate export|verify|import ...   signed read-only archive migration
mallee relay ops stats            print server operational sizes and counts
Use org/thread for <log>. Names start with a lowercase letter and use a-z, digits, - or _ (32 maximum).
Event IDs use 1–128 visible ASCII characters without spaces. Add --stdio to roster, recover, org, group, thread, membership, watch or presence for a pipe.
Without --stdio, connect to the local relay, or add --remote <name> for a pinned SSH relay. Passwords are prompted on the terminal.
Local signup and login can read a single password from a pipe with --password-stdin.
Posts are end-to-end encrypted and signed per epoch; routing metadata and timing remain visible to the relay.
Offline views (no network; nothing is sent to an agent or terminal):";
const VERSION: u8 = 9;
const SCHEMA: i64 = 8;
const MAX_BODY: usize = 64 * 1024;
const TORN: &str = "incomplete relay frame";
const MAX_FRAME: u64 = 96 * 1024; // base64 plus the JSON envelope, including the newline

/// Bounds for one relay connection. Per-source and connection-count limits belong to the SSH edge.
#[doc(hidden)]
pub struct Limits {
    /// Events in one `read` reply before `more`.
    pub page: i64,
    /// How often a watch checks the store for commits.
    pub poll: Duration,
    /// Longest quiet gap in a watch before an `end` heartbeat rechecks access.
    pub heartbeat: Duration,
    /// A connection closes after this long. Clients reconnect.
    pub lifetime: Duration,
    /// How long a full outgoing queue may wait for a slow reader before the connection closes.
    pub patience: Duration,
    pub thread_events: i64,
    pub store_bytes: i64,
}

pub const LIMITS: Limits = Limits {
    page: 256,
    poll: Duration::from_millis(100),
    heartbeat: Duration::from_secs(15),
    lifetime: Duration::from_secs(3600),
    patience: Duration::from_secs(30),
    thread_events: 100_000,
    store_bytes: 8 << 30,
};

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
        password: zeroize::Zeroizing<String>,
    },
    Login {
        name: String,
        password: zeroize::Zeroizing<String>,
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
    /// Replay like `read`, then stream later commits. The last request on a pipe.
    Watch {
        log: String,
        after: i64,
        #[serde(default, deserialize_with = "read_checkpoint", skip_serializing_if = "Option::is_none")]
        checkpoint: Option<String>,
    },
    /// Expiring presence, kept outside the ordered log. `ttl` 0 leaves. Without one it only asks who is here.
    Presence {
        log: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ttl: Option<u32>,
    },
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Here {
    pub account: String,
    pub device: String,
    pub expires: i64,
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
    /// `still`: after taking access away, who has it all the same, by another grant.
    Changed {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        still: Vec<String>,
    },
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
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    Present {
        here: Vec<Here>,
    },
    Quota,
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
        if version < 8 && server {
            // Presence expires and is never part of a thread log.
            tx.execute_batch(
                "CREATE TABLE presence(
                    org TEXT NOT NULL, thread TEXT NOT NULL, account TEXT NOT NULL, device TEXT NOT NULL,
                    expires INTEGER NOT NULL, PRIMARY KEY(org, thread, account, device)
                );",
            )
            .map_err(|e| e.to_string())?;
        }
        tx.pragma_update(None, "user_version", SCHEMA).map_err(|e| e.to_string())?;
        if server {
            tx.execute_batch(ops::OPS_SCHEMA).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
    } else if name == "relay.db" {
        ops::ensure_ops_tables(&mut db)?;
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

#[allow(clippy::too_many_arguments)]
/// The write lock covers lookup and sequence assignment. Only a committed event gets a receipt.
fn append(
    db: &mut Connection,
    limits: &Limits,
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
    // A retry of a committed ID still gets its receipt when the log is full.
    let known: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM thread_events WHERE log=?1 AND id=?2)",
        params![log, id],
        |r| r.get(0),
    )?;
    let used: i64 = tx.query_row(
        "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
        [],
        |r| r.get(0),
    )?;
    if !known && (head(&tx, &log)? >= limits.thread_events || used >= limits.store_bytes) {
        return Ok(Reply::Quota);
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
        // A torn frame means the connection dropped. An oversized one breaks the protocol.
        return Err(if bytes.len() as u64 == MAX_FRAME { "oversized relay frame" } else { TORN }.into());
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
    // A frame may hold a password: room for the longest, so none is left behind as it grows, then wiped.
    let mut text = zeroize::Zeroizing::new(Vec::with_capacity(8192));
    serde_json::to_writer(&mut *text, frame).map_err(|e| e.to_string())?;
    text.push(b'\n');
    out.write_all(&text).and_then(|()| out.flush()).map_err(|e| e.to_string())
}

/// Frames queue for a writer thread. A reader that leaves the queue full past `patience` is cut off,
/// so it cannot hold a relay worker. Keeping the queue small bounds both memory (4 frames of 96 KiB)
/// and how many frames are buffered ahead of a logout or revocation check.
const PACED_QUEUE: usize = 4;

struct Paced {
    queue: Option<mpsc::SyncSender<Vec<u8>>>,
    done: mpsc::Receiver<()>,
    patience: Duration,
}

impl Paced {
    fn new(mut out: impl Write + Send + 'static, patience: Duration) -> Self {
        let (queue, frames) = mpsc::sync_channel::<Vec<u8>>(PACED_QUEUE);
        let (finished, done) = mpsc::channel();
        std::thread::spawn(move || {
            for frame in frames {
                if out.write_all(&frame).and_then(|()| out.flush()).is_err() {
                    break;
                }
            }
            let _ = finished.send(());
        });
        Self { queue: Some(queue), done, patience }
    }
}

impl Write for Paced {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let queue = self.queue.as_ref().ok_or(io::ErrorKind::BrokenPipe)?;
        let start = Instant::now();
        let mut frame = buf.to_vec();
        loop {
            frame = match queue.try_send(frame) {
                Ok(()) => return Ok(buf.len()),
                Err(mpsc::TrySendError::Disconnected(_)) => return Err(io::ErrorKind::BrokenPipe.into()),
                Err(mpsc::TrySendError::Full(frame)) => frame,
            };
            if start.elapsed() >= self.patience {
                self.queue = None;
                return Err(io::Error::new(io::ErrorKind::TimedOut, "slow relay reader disconnected"));
            }
            // ponytail: 10 ms polling of a full queue; a waker if many workers ever stall at once.
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Paced {
    // Deliver queued replies before exit, but never wait on a stalled reader for longer than patience.
    // A reader that write() already cut off has had its wait.
    fn drop(&mut self) {
        if self.queue.take().is_some() {
            let _ = self.done.recv_timeout(self.patience);
        }
    }
}

// Freeze the end, then release each SQLite read before waiting on the pipe.
// Returns the last sequence sent when the reply ended normally. Past the deadline it stops between
// frames without an `end`, and the caller closes the connection.
#[allow(clippy::too_many_arguments)]
fn replay(
    db: &Connection,
    log: &str,
    mut after: i64,
    expected: Option<String>,
    page: i64,
    deadline: Instant,
    denied: impl Fn() -> Result<Option<Reply>, String>,
    out: &mut impl Write,
) -> Result<Option<i64>, String> {
    if let Some(reply) = denied()? {
        return send(out, &reply).map(|()| None);
    }
    let finish = |out: &mut _, reply: Reply| {
        let reply = denied()?.unwrap_or(reply);
        let last = match reply {
            Reply::End { seq, .. } => Some(seq),
            _ => None,
        };
        send(out, &reply).map(|()| last)
    };
    let end = head(db, log).map_err(|e| e.to_string())?;
    if after > end {
        return finish(out, Reply::Ahead);
    }
    if expected.is_some() && checkpoint(db, log, after).map_err(|e| e.to_string())? != expected {
        return finish(out, Reply::Diverged);
    }
    let stop = end.min(after.saturating_add(page));
    let mut row =
        db.prepare("SELECT id, body FROM thread_events WHERE log = ?1 AND seq = ?2").map_err(|e| e.to_string())?;
    while after < stop {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        after += 1;
        let (id, body): (String, Vec<u8>) =
            row.query_row(params![log, after], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        if let Some(reply) = denied()? {
            return send(out, &reply).map(|()| None);
        }
        send(out, &Reply::Event { log: log.into(), seq: after, id, body: STANDARD.encode(body) })?;
    }
    finish(out, Reply::End { log: log.into(), seq: stop, more: stop < end })
}

fn data_version(db: &Connection) -> Result<i64, String> {
    db.query_row("PRAGMA data_version", [], |r| r.get(0)).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
/// Replay to the current head, whose `end` is the boundary, then stream later commits in order.
/// Any commit in the store, and every quiet heartbeat, rechecks access, so a removal, revocation or
/// expiry ends the stream before another event goes out. The log is the only source, so a commit
/// racing the boundary is sent exactly once.
fn watch(
    db: &Connection,
    log: &str,
    after: i64,
    expected: Option<String>,
    limits: &Limits,
    deadline: Instant,
    denied: impl Fn() -> Result<Option<Reply>, String>,
    out: &mut impl Write,
) -> Result<(), String> {
    // Taken before the replay, so a commit that races the boundary still wakes the first poll.
    let mut version = data_version(db)?;
    let Some(mut last) = replay(db, log, after, expected, i64::MAX, deadline, &denied, out)? else {
        return Ok(());
    };
    let mut quiet = Instant::now();
    while Instant::now() < deadline {
        std::thread::sleep(limits.poll);
        let current = data_version(db)?;
        let beat = quiet.elapsed() >= limits.heartbeat;
        if current == version && !beat {
            continue;
        }
        version = current;
        if !beat && head(db, log).map_err(|e| e.to_string())? == last {
            if let Some(reply) = denied()? {
                return send(out, &reply);
            }
            continue;
        }
        match replay(db, log, last, None, i64::MAX, deadline, &denied, out)? {
            Some(seq) => last = seq,
            None => return Ok(()),
        }
        quiet = Instant::now();
    }
    Ok(())
}

/// Announce, leave or neither, then list unexpired devices that are still thread members, still eligible for the
/// thread and still signed in. EXISTS keeps a member with several grants to one row.
fn presence(db: &mut Connection, binding: &auth::Binding, log: &str, ttl: Option<u32>) -> rusqlite::Result<Reply> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(reply) = membership::denied(&tx, binding, log, None)? {
        return Ok(reply);
    }
    let (Some(digest), Some((org, thread))) = (binding, log.split_once('/')) else { return Ok(Reply::Invalid) };
    tx.execute("DELETE FROM presence WHERE expires <= unixepoch()", [])?;
    if ttl.is_some() {
        tx.execute(
            "DELETE FROM presence WHERE org=?1 AND thread=?2
             AND (account, device) IN (SELECT account, device FROM sessions WHERE digest=?3)",
            params![org, thread, digest.as_slice()],
        )?;
    }
    if let Some(ttl @ 1..) = ttl {
        tx.execute(
            "INSERT INTO presence(org, thread, account, device, expires)
             SELECT ?1, ?2, account, device, unixepoch() + ?3 FROM sessions WHERE digest=?4",
            params![org, thread, ttl, digest.as_slice()],
        )?;
    }
    let here = tx
        .prepare(
            "SELECT p.account, p.device, p.expires FROM presence p JOIN thread_members m
             USING (org, thread, account, device) WHERE p.org=?1 AND p.thread=?2
             AND EXISTS(SELECT 1 FROM eligible_thread_devices e WHERE e.org=p.org AND e.thread=p.thread
                        AND e.account=p.account AND e.device=p.device)
             AND EXISTS(SELECT 1 FROM full_eligible f WHERE f.org=p.org AND f.account=p.account
                        AND f.device=p.device)
             ORDER BY 1, 2",
        )?
        .query_map(params![org, thread], |r| Ok(Here { account: r.get(0)?, device: r.get(1)?, expires: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;
    tx.commit()?;
    Ok(Reply::Present { here })
}

fn serve(db: &mut Connection, limits: &Limits, input: &mut impl BufRead, out: &mut impl Write) -> Result<(), String> {
    let deadline = Instant::now() + limits.lifetime;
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
        // Past its lifetime a connection serves nothing more. The client reconnects.
        if Instant::now() >= deadline {
            break;
        }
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
            Some(
                Request::Append { .. } | Request::Read { .. } | Request::Watch { .. } | Request::Presence { .. },
            ) if binding.is_none() => Reply::Unauthorized,
            Some(Request::Append { log, id, body, epoch }) if org::valid_log(&log) && valid(&id) && epoch > 0 => {
                match decode(&body) {
                    Some(body) => append(db, limits, &hello.origin, &binding, log, id, &body, epoch)
                        .map_err(|e| e.to_string())?,
                    None => Reply::Invalid,
                }
            }
            Some(
                Request::Read { after: 0, checkpoint: Some(_), .. }
                | Request::Watch { after: 0, checkpoint: Some(_), .. },
            ) => Reply::Invalid,
            Some(Request::Read { log, after, checkpoint }) if org::valid_log(&log) && after >= 0 => {
                let denied = || membership::denied(db, &binding, &log, None).map_err(|e| e.to_string());
                replay(db, &log, after, checkpoint, limits.page, deadline, denied, out)?;
                if Instant::now() >= deadline {
                    break;
                }
                continue;
            }
            Some(Request::Watch { log, after, checkpoint }) if org::valid_log(&log) && after >= 0 => {
                let denied = || membership::denied(db, &binding, &log, None).map_err(|e| e.to_string());
                return watch(db, &log, after, checkpoint, limits, deadline, denied, out);
            }
            Some(Request::Presence { log, ttl }) if org::valid_log(&log) && ttl.is_none_or(|t| t <= 300) => {
                presence(db, &binding, &log, ttl).map_err(|e| e.to_string())?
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

/// Serve one connection with explicit limits. Tests use this to shrink them.
#[doc(hidden)]
pub fn serve_with(
    root: &std::path::Path,
    limits: &Limits,
    mut input: impl BufRead,
    out: impl Write + Send + 'static,
) -> Result<(), String> {
    serve(&mut open(root, "relay.db", auth::SCHEMA)?, limits, &mut input, &mut Paced::new(out, limits.patience))
}

pub fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args == ["help"] || args.iter().any(|s| matches!(s.as_str(), "-h" | "--help")) {
        println!("{HELP}\n{}", ui::HELP);
        return Ok(());
    }
    let root = crate::data_dir();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    not_for_an_agent(&root, &args)?;
    if !matches!(args.first(), Some(&"read" | &"queue" | &"post" | &"checkpoint" | &"ops"))
        && args.ends_with(&["--stdio"])
        && (io::stdin().is_terminal() || io::stdout().is_terminal())
    {
        return Err("relay --stdio requires a private duplex pipe".into());
    }
    match args.as_slice() {
        ["ops", rest @ ..] => ops::run(&root, rest),
        ["serve", "--stdio"] => {
            // An idle pipe blocks in read. Past its lifetime, and time to finish one slow write and drain
            // the queue, end the worker.
            std::thread::spawn(|| {
                std::thread::sleep(LIMITS.lifetime + LIMITS.patience * 2 + Duration::from_secs(5));
                std::process::exit(0);
            });
            serve_with(&root, &LIMITS, io::stdin().lock(), io::stdout())
        }
        ["remote", rest @ ..] => remote::run(&root, rest),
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
        ["post", ..] | ["queue", _, "--review", _] | ["queue", _, _, "--review", _]
        | ["threads" | "view" | "show" | "review" | "drafts" | "drop" | "handoff", ..] => ui::run(&root, &args),
        ["queue", _, id] if !valid(id) => Err(format!("invalid relay event ID\n{HELP}")),
        ["queue", _] | ["queue", _, _] => ui::run(&root, &args),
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

/// Why an agent is taken to run this, if it is: said in the refusal, so that a person wrongly taken for one has a way out.
fn agent_here() -> Option<String> {
    if crate::sub::by_an_agent() {
        Some("this pane is an agent's".into())
    } else if let Some(var) = crate::notes::guard_mark() {
        Some(format!("{var} is set here"))
    } else {
        // (`halt`'s knows mallee's reviewers, which have no pane of their own)
        crate::halt::by_agent().then(|| "a mallee reviewer runs here".into())
    }
}

const OWN_TERMINAL: &str = "Use a terminal of your own, outside any agent, or unset it if you set it yourself";

/// SHARE.md: an agent neither posts as the person nor changes who reads a thread, and doesn't read a shared one. A
/// guard, not a wall: it runs as the same user and can leave its pane's environment. The share's own check
/// (`share::gate`) stops its posts at any change of readers, whoever made it.
fn not_for_an_agent(root: &std::path::Path, args: &[&str]) -> Result<(), String> {
    let shared = match args {
        // (looking at who is there is anyone's)
        ["membership" | "group" | "thread", "list", ..] | ["org", "list" | "members" | "devices" | "audit", ..] => return Ok(()),
        ["roster", "list" | "check" | "fingerprint", ..] => return Ok(()),
        // and every other word of these changes who reads, or may one day: the person's
        ["post" | "queue" | "membership" | "org" | "group" | "thread" | "roster" | "recover", ..] => None,
        ["read" | "show" | "review" | "handoff" | "watch", log, ..] if org::valid_log(log) => Some(*log),
        _ => return Ok(()),
    };
    let Some(why) = agent_here() else { return Ok(()) };
    match shared {
        None => Err(format!("relay: refused where an agent runs ({why}): posting and changing who reads are a person's. {OWN_TERMINAL}")),
        Some(log) if share::exists(&keychain::load_with_device(root)?.client(root, log)?, log)? => {
            Err(format!("relay: this thread is shared, and isn't read where an agent runs ({why}). {OWN_TERMINAL}"))
        }
        Some(_) => Ok(()),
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
    fn paced_frames_arrive_in_order_and_a_stalled_reader_is_cut_off() {
        let (mut reader, writer) = io::pipe().unwrap();
        let mut out = Paced::new(writer, Duration::from_millis(200));
        for i in 0..100 {
            send(&mut out, &Reply::End { log: "lab/l".into(), seq: i, more: false }).unwrap();
        }
        drop(out);
        let mut text = String::new();
        reader.read_to_string(&mut text).unwrap();
        let seq = |l| serde_json::from_str::<serde_json::Value>(l).unwrap()["seq"].as_i64().unwrap();
        let seqs: Vec<i64> = text.lines().map(seq).collect();
        assert_eq!(seqs, (0..100).collect::<Vec<_>>());

        let (_stalled, writer) = io::pipe().unwrap();
        let mut out = Paced::new(writer, Duration::from_secs(2));
        let frame = vec![b'x'; 64 * 1024];
        let started = Instant::now();
        let err = (0..1000).find_map(|_| out.write_all(&frame).err()).expect("a stalled reader must be cut off");
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(out.write(b"x").unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        // The cut-off reader has had its patience. Closing must not wait for it a second time.
        let closing = Instant::now();
        drop(out);
        assert!(closing.elapsed() < Duration::from_secs(1), "{:?}", closing.elapsed());
    }

    fn store() -> (tempfile::TempDir, Connection) {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let db = open(d.path(), "relay.db", auth::SCHEMA).unwrap();
        (d, db)
    }

    fn insert(db: &mut Connection, id: &str) {
        let tx = db.transaction().unwrap();
        record(&tx, "lab/l", id, b"x").unwrap().unwrap();
        tx.commit().unwrap();
    }

    fn parsed(out: &[u8]) -> Vec<serde_json::Value> {
        assert!(out.is_empty() || out.ends_with(b"\n"), "a frame was cut short");
        out.split(|b| *b == b'\n').filter(|l| !l.is_empty()).map(|l| serde_json::from_slice(l).unwrap()).collect()
    }

    #[test]
    fn a_commit_racing_the_boundary_does_not_wait_for_a_heartbeat() {
        let (d, db) = store();
        let writer = std::cell::RefCell::new(open(d.path(), "relay.db", auth::SCHEMA).unwrap());
        let calls = std::cell::Cell::new(0);
        // The second access check runs after the replay froze its end and before the boundary goes out.
        let denied = || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                insert(&mut writer.borrow_mut(), "raced");
            }
            Ok(None)
        };
        let limits = Limits { heartbeat: Duration::from_secs(3600), poll: Duration::from_millis(10), ..LIMITS };
        let mut out = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        watch(&db, "lab/l", 0, None, &limits, deadline, denied, &mut out).unwrap();
        let frames = parsed(&out);
        assert_eq!(frames[0]["seq"], 0);
        assert!(frames.iter().any(|f| f["id"] == "raced"), "{frames:?}");
    }

    #[test]
    fn a_large_replay_stops_between_frames_at_the_deadline() {
        let (_d, mut db) = store();
        for i in 0..100 {
            insert(&mut db, &format!("e{i}"));
        }
        let slow = || {
            std::thread::sleep(Duration::from_millis(20));
            Ok(None)
        };
        let mut out = Vec::new();
        let started = Instant::now();
        let deadline = started + Duration::from_millis(300);
        watch(&db, "lab/l", 0, None, &LIMITS, deadline, slow, &mut out).unwrap();
        assert!(started.elapsed() < Duration::from_millis(1500), "{:?}", started.elapsed());
        let frames = parsed(&out);
        assert!(!frames.is_empty() && frames.len() < 100, "{}", frames.len());
        assert!(frames.iter().all(|f| f["op"] == "event"), "a cut replay must not claim to be complete");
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
