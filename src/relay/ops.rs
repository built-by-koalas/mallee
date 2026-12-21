//! Self-hosted relay operations: online backup, verified restore drill, single-org export,
//! tombstoned deletion with disk/WAL scrub, signed single-writer migration, and operational stats.
use super::{MAX_BODY, SCHEMA, auth, client, keys, membership, org, require_wal, send, valid};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use rustix::fs::{self as rfs, AtFlags, Mode, OFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Instant;
use zeroize::Zeroizing;

pub(super) const TOMBSTONES_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS tombstones(
    digest TEXT PRIMARY KEY NOT NULL CHECK(length(digest)=64),
    kind TEXT NOT NULL CHECK(kind IN ('account','org','thread')),
    deleted_at INTEGER NOT NULL
);";

const OPS_HELP: &str = "mallee relay ops backup <dest>
mallee relay ops restore <src> [--into <dir>]
mallee relay ops export <org> <dest>
mallee relay ops delete account <name> --confirm <name>
mallee relay ops delete org <org> --confirm <org>
mallee relay ops delete thread <org/thread> --confirm <org/thread>
mallee relay ops migrate export <org> <dest> --key <signing-key-file> --target-origin <origin>
mallee relay ops migrate verify <bundle> --signer <hex-pubkey>
mallee relay ops migrate import <bundle> --signer <hex-pubkey>
mallee relay ops stats";

const MIGRATION_SIG: &str = "mallee-relay-migration-v1";
const TOMBSTONE_DOMAIN: &str = "mallee-relay-tombstone-v1";
const MAX_BUNDLE_BYTES: u64 = 64 * 1024 * 1024;
const EXPORT_FORMAT: u8 = 1;
const MIGRATION_VERSION: u8 = 1;

const REQUIRED_SERVER_TABLES: &[&str] = &[
    "relay",
    "accounts",
    "sessions",
    "attempts",
    "organizations",
    "invitations",
    "members",
    "devices",
    "revocations",
    "groups",
    "group_members",
    "threads",
    "account_grants",
    "group_grants",
    "audit",
    "roster_events",
    "device_keys",
    "device_requests",
    "recovery_owners",
    "thread_membership_events",
    "thread_members",
    "thread_invites",
    "thread_events",
];

pub(super) fn tombstone_digest(kind: &str, scope: &str, name: &str) -> String {
    keys::digest(TOMBSTONE_DOMAIN, &(kind, scope, name))
}

pub(super) fn ensure_tombstones(db: &mut Connection) -> Result<(), String> {
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='tombstones')",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        tx.execute_batch(TOMBSTONES_SCHEMA).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OrgExportFile {
    sha256: String,
    data: OrgExportPayload,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OrgExportPayload {
    format: u8,
    origin: String,
    org: String,
    members: Vec<ExportMember>,
    devices: Vec<ExportDevice>,
    groups: Vec<ExportGroup>,
    threads: Vec<ExportThread>,
    thread_membership_events: Vec<ExportMembershipEvent>,
    thread_events: Vec<ExportThreadEvent>,
    org_audit: Vec<ExportAudit>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportMember {
    account_id: String,
    account_name: String,
    role: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportDevice {
    account_id: String,
    account_name: String,
    device: String,
    approved: bool,
    recovery_restricted: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportGroup {
    name: String,
    members: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportThread {
    name: String,
    frozen: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    creator: Option<String>,
    account_grants: Vec<String>,
    group_grants: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportMembershipEvent {
    thread: String,
    epoch: u32,
    digest: String,
    entry: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportThreadEvent {
    log: String,
    thread: String,
    seq: i64,
    id: String,
    body_base64: String,
    digest: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportAudit {
    seq: i64,
    at: i64,
    actor_id: String,
    actor_name: String,
    device: String,
    entry: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MigrationManifest {
    version: u8,
    source_origin: String,
    target_origin: String,
    org: String,
    manifest_sha256: String,
    signer_pubkey: String,
    issued_at: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MigrationBundle {
    manifest: MigrationManifest,
    signature: String,
    bundle: OrgExportPayload,
}

enum DeleteTarget<'a> {
    Account(&'a str),
    Org(&'a str),
    Thread(&'a str, &'a str),
}

enum OpsCommand<'a> {
    Backup { dest: &'a Path },
    Restore { src: &'a Path, into: Option<&'a Path> },
    Export { org: &'a str, dest: &'a Path },
    Delete { target: DeleteTarget<'a> },
    MigrateExport { org: &'a str, dest: &'a Path, key_file: &'a Path, target_origin: &'a str },
    MigrateVerify { bundle: &'a Path, signer: &'a str },
    MigrateImport { bundle: &'a Path, signer: &'a str },
    Stats,
}

fn parse<'a>(args: &'a [&'a str]) -> Result<OpsCommand<'a>, String> {
    match args {
        ["backup", dest] if !dest.is_empty() => Ok(OpsCommand::Backup { dest: Path::new(dest) }),
        ["restore", src] if !src.is_empty() => Ok(OpsCommand::Restore { src: Path::new(src), into: None }),
        ["restore", src, "--into", dir] if !src.is_empty() && !dir.is_empty() => {
            Ok(OpsCommand::Restore { src: Path::new(src), into: Some(Path::new(dir)) })
        }
        ["export", org, dest] if auth::name_ok(org) && !dest.is_empty() => {
            Ok(OpsCommand::Export { org, dest: Path::new(dest) })
        }
        ["delete", "account", name, "--confirm", confirm] if auth::name_ok(name) && name == confirm => {
            Ok(OpsCommand::Delete { target: DeleteTarget::Account(name) })
        }
        ["delete", "org", org, "--confirm", confirm] if auth::name_ok(org) && org == confirm => {
            Ok(OpsCommand::Delete { target: DeleteTarget::Org(org) })
        }
        ["delete", "thread", log, "--confirm", confirm] if org::valid_log(log) && log == confirm => {
            let (org, thread) = log.split_once('/').ok_or_else(|| OPS_HELP.to_owned())?;
            Ok(OpsCommand::Delete { target: DeleteTarget::Thread(org, thread) })
        }
        ["delete", "thread", org, thread, "--confirm", confirm]
            if auth::name_ok(org) && auth::name_ok(thread) && *confirm == format!("{org}/{thread}") =>
        {
            Ok(OpsCommand::Delete { target: DeleteTarget::Thread(org, thread) })
        }
        ["migrate", "export", org, dest, rest @ ..] if auth::name_ok(org) && !dest.is_empty() => {
            let mut key_file = None;
            let mut target_origin = None;
            let mut i = 0;
            while i < rest.len() {
                match rest.get(i..i + 2) {
                    Some(["--key", p]) if key_file.is_none() && !p.is_empty() => key_file = Some(Path::new(p)),
                    Some(["--target-origin", o]) if target_origin.is_none() && client::hex(o, 32) => {
                        target_origin = Some(*o)
                    }
                    _ => return Err(format!("invalid migrate export arguments\n{OPS_HELP}")),
                }
                i += 2;
            }
            let (Some(key_file), Some(target_origin)) = (key_file, target_origin) else {
                return Err(format!("migrate export requires --key and --target-origin\n{OPS_HELP}"));
            };
            Ok(OpsCommand::MigrateExport { org, dest: Path::new(dest), key_file, target_origin })
        }
        ["migrate", "verify", bundle, "--signer", signer] if !bundle.is_empty() && client::hex(signer, 64) => {
            Ok(OpsCommand::MigrateVerify { bundle: Path::new(bundle), signer })
        }
        ["migrate", "import", bundle, "--signer", signer] if !bundle.is_empty() && client::hex(signer, 64) => {
            Ok(OpsCommand::MigrateImport { bundle: Path::new(bundle), signer })
        }
        ["stats"] => Ok(OpsCommand::Stats),
        _ => Err(format!("invalid relay ops command\n{OPS_HELP}")),
    }
}

pub(super) fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    if args.is_empty() || args == ["help"] {
        println!("{OPS_HELP}");
        return Ok(());
    }
    let command = parse(args)?;
    let out = &mut io::stdout().lock();
    match command {
        OpsCommand::Backup { dest } => backup(root, dest, out),
        OpsCommand::Restore { src, into } => restore(root, src, into, out),
        OpsCommand::Export { org, dest } => export_org(root, org, dest, out),
        OpsCommand::Delete { target } => delete_target(root, target, out),
        OpsCommand::MigrateExport { org, dest, key_file, target_origin } => {
            migrate_export(root, org, dest, key_file, target_origin, out)
        }
        OpsCommand::MigrateVerify { bundle, signer } => migrate_verify(bundle, signer, out),
        OpsCommand::MigrateImport { bundle, signer } => migrate_import(root, bundle, signer, out),
        OpsCommand::Stats => stats(root, out),
    }
}

fn dir_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

fn resolve_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("empty path".into());
    }
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir().map(|cwd| cwd.join(path)).map_err(|e| e.to_string())
    }
}

fn split_parent_leaf(path: &Path) -> Result<(PathBuf, String), String> {
    let abs = resolve_path(path)?;
    let leaf = abs
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .ok_or_else(|| format!("invalid target path: {}", path.display()))?
        .to_owned();
    let parent = abs.parent().ok_or_else(|| format!("missing parent directory for {}", path.display()))?.to_path_buf();
    Ok((parent, leaf))
}

fn open_safe_parent(parent: &Path) -> Result<File, String> {
    let user = rustix::process::geteuid().as_raw();
    let fd = File::from(rfs::open(parent, dir_flags(), Mode::empty()).map_err(|e| {
        format!("{}: {}", parent.display(), io::Error::from(e))
    })?);
    let meta = fd.metadata().map_err(|e| e.to_string())?;
    if meta.uid() != user || meta.mode() & 0o022 != 0 {
        return Err(format!(
            "{} must be owned by the relay user and writable only by that user",
            parent.display()
        ));
    }
    Ok(fd)
}

fn ensure_absent(parent_fd: &File, leaf: &str, dest: &Path) -> Result<(), String> {
    match rfs::statat(parent_fd, leaf, AtFlags::SYMLINK_NOFOLLOW) {
        Err(rustix::io::Errno::NOENT) => Ok(()),
        Ok(_) => Err(format!("destination already exists: {}", dest.display())),
        Err(e) => Err(format!("{}: {}", dest.display(), io::Error::from(e))),
    }
}

fn open_regular_nofollow(path: &Path) -> Result<(File, std::fs::Metadata), String> {
    let (parent, leaf) = split_parent_leaf(path)?;
    let parent_fd = File::from(rfs::open(&parent, dir_flags(), Mode::empty()).map_err(|e| {
        format!("{}: {}", parent.display(), io::Error::from(e))
    })?);
    let file = File::from(
        rfs::openat(&parent_fd, &leaf, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
            .map_err(|e| format!("{}: {}", path.display(), io::Error::from(e)))?,
    );
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(format!("{} must be a regular file", path.display()));
    }
    Ok((file, meta))
}

fn open_existing_server(root: &Path, exclusive_lock: bool) -> Result<(File, Connection), String> {
    let init = super::directory(root, false).map_err(|e| e.to_string())?;
    if exclusive_lock {
        init.lock().map_err(|e| e.to_string())?;
    }
    // Verify relay.db exists and is a regular file (never follow symlinks or create a fresh DB).
    let file = File::from(
        rfs::openat(&init, "relay.db", OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
            .map_err(|e| format!("{}: {}", root.join("relay/relay.db").display(), io::Error::from(e)))?,
    );
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("relay.db must be a regular file".into());
    }
    drop(file);
    let relay_dir = root.join("relay").canonicalize().map_err(|e| e.to_string())?;
    let db_path = relay_dir.join("relay.db");
    let db = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW)
        .map_err(|e| format!("{}: {e}", db_path.display()))?;
    db.busy_timeout(std::time::Duration::from_secs(10)).map_err(|e| e.to_string())?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if version != SCHEMA {
        return Err(format!("unsupported relay schema {version} in relay.db (expected {SCHEMA})"));
    }
    let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if mode != "wal" {
        return Err(format!("relay requires SQLite WAL, got {mode}"));
    }
    db.pragma_update(None, "foreign_keys", true).map_err(|e| e.to_string())?;
    Ok((init, db))
}

fn validate_server_db(db: &Connection) -> Result<String, String> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if version != SCHEMA {
        return Err(format!("unsupported relay schema {version} (expected {SCHEMA})"));
    }
    let checks: Vec<String> = db
        .prepare("PRAGMA integrity_check")
        .map_err(|e| e.to_string())?
        .query_map([], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    if checks != ["ok"] {
        return Err(format!("SQLite integrity check failed: {}", checks.join("; ")));
    }
    let fk_errors: usize = db
        .prepare("PRAGMA foreign_key_check")
        .map_err(|e| e.to_string())?
        .query_map([], |_| Ok(()))
        .map_err(|e| e.to_string())?
        .count();
    if fk_errors > 0 {
        return Err(format!("SQLite foreign key check failed ({fk_errors} violations)"));
    }
    for table in REQUIRED_SERVER_TABLES {
        let present: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
                [table],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !present {
            return Err(format!("missing required relay server table {table:?}"));
        }
    }
    let origin: String = db
        .query_row("SELECT origin FROM relay WHERE id=1", [], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "missing relay origin row".to_owned())?;
    if !client::hex(&origin, 32) {
        return Err("invalid relay origin in database".into());
    }
    Ok(origin)
}

fn sha256_file(file: &mut File) -> Result<(u64, String), String> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((total, crate::hex(&hasher.finalize())))
}

fn write_private_new_file(dest: &Path, bytes: &[u8]) -> Result<u64, String> {
    let (parent, leaf) = split_parent_leaf(dest)?;
    let parent_fd = open_safe_parent(&parent)?;
    ensure_absent(&parent_fd, &leaf, dest)?;
    let tmp_name = format!(".mallee-ops-{}.tmp", crate::hex(&auth::random::<16>()?));
    let mut tmp = File::from(
        rfs::openat(
            &parent_fd,
            &tmp_name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        )
        .map_err(|e| format!("{}: {}", dest.display(), io::Error::from(e)))?,
    );
    let write_res = (|| -> Result<(), String> {
        rfs::fchmod(&tmp, Mode::from_raw_mode(0o600)).map_err(|e| io::Error::from(e).to_string())?;
        tmp.write_all(bytes).map_err(|e| e.to_string())?;
        tmp.sync_all().map_err(|e| e.to_string())?;
        Ok(())
    })();
    drop(tmp);
    if let Err(e) = write_res {
        let _ = rfs::unlinkat(&parent_fd, &tmp_name, AtFlags::empty());
        return Err(e);
    }
    let link_res = rfs::linkat(&parent_fd, &tmp_name, &parent_fd, &leaf, AtFlags::empty());
    let _ = rfs::unlinkat(&parent_fd, &tmp_name, AtFlags::empty());
    if let Err(e) = link_res {
        return Err(format!("{}: {}", dest.display(), io::Error::from(e)));
    }
    let _ = parent_fd.sync_all();
    Ok(bytes.len() as u64)
}

fn backup(root: &Path, dest: &Path, out: &mut impl Write) -> Result<(), String> {
    let start = Instant::now();
    let (parent, leaf) = split_parent_leaf(dest)?;
    let parent_fd = open_safe_parent(&parent)?;
    ensure_absent(&parent_fd, &leaf, dest)?;
    let (_init, db) = open_existing_server(root, false)?;

    // Stage the VACUUM INTO snapshot inside a private 0700 directory in the destination parent
    // so the file is never accessible to other users before chmod 0600, then linkat atomically.
    let stage_name = format!(".mallee-backup-{}", crate::hex(&auth::random::<16>()?));
    rfs::mkdirat(&parent_fd, &stage_name, Mode::from_raw_mode(0o700))
        .map_err(|e| format!("cannot create backup staging directory: {}", io::Error::from(e)))?;
    let cleanup = |stage_fd: Option<&File>| {
        if let Some(sfd) = stage_fd {
            let _ = rfs::unlinkat(sfd, "snapshot.db", AtFlags::empty());
        }
        let _ = rfs::unlinkat(&parent_fd, &stage_name, AtFlags::REMOVEDIR);
    };
    let stage_fd = match rfs::openat(&parent_fd, &stage_name, dir_flags(), Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(e) => {
            cleanup(None);
            return Err(format!("cannot open backup staging directory: {}", io::Error::from(e)));
        }
    };
    let res = (|| -> Result<(String, u64, String), String> {
        rfs::fchmod(&stage_fd, Mode::from_raw_mode(0o700)).map_err(|e| io::Error::from(e).to_string())?;
        let canonical_parent = parent.canonicalize().map_err(|e| e.to_string())?;
        let stage_file = canonical_parent.join(&stage_name).join("snapshot.db");
        let stage_str = stage_file.to_str().ok_or("non-UTF-8 destination path")?;
        db.execute("VACUUM INTO ?1", [stage_str]).map_err(|e| format!("SQLite backup failed: {e}"))?;

        let mut snap_file = File::from(
            rfs::openat(&stage_fd, "snapshot.db", OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
                .map_err(|e| io::Error::from(e).to_string())?,
        );
        rfs::fchmod(&snap_file, Mode::from_raw_mode(0o600)).map_err(|e| io::Error::from(e).to_string())?;
        snap_file.sync_all().map_err(|e| e.to_string())?;

        // Verify the snapshot's integrity, schema, foreign keys, and origin before publishing.
        let verify_db = Connection::open_with_flags(
            &stage_file,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|e| format!("cannot verify backup snapshot: {e}"))?;
        let origin = validate_server_db(&verify_db)?;
        drop(verify_db);

        let (bytes, sha256) = sha256_file(&mut snap_file)?;
        drop(snap_file);

        rfs::linkat(&stage_fd, "snapshot.db", &parent_fd, &leaf, AtFlags::empty())
            .map_err(|e| format!("{}: {}", dest.display(), io::Error::from(e)))?;
        let _ = parent_fd.sync_all();
        Ok((origin, bytes, sha256))
    })();
    cleanup(Some(&stage_fd));
    let (origin, bytes, sha256) = res?;
    let elapsed_ms = start.elapsed().as_millis() as u64;
    send(
        out,
        &serde_json::json!({
            "op": "backup",
            "path": dest.display().to_string(),
            "origin": origin,
            "schema": SCHEMA,
            "bytes": bytes,
            "sha256": sha256,
            "elapsed_ms": elapsed_ms,
        }),
    )
}

fn dir_is_empty(path: &Path) -> Result<bool, String> {
    let mut entries = std::fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(entries.next().is_none())
}

fn prepare_fresh_restore_relay_dir(root: &Path, into: Option<&Path>) -> Result<(PathBuf, File), String> {
    let user = rustix::process::geteuid().as_raw();
    let target_root = if let Some(dir) = into {
        let abs = resolve_path(dir)?;
        match rfs::open(&abs, dir_flags(), Mode::empty()) {
            Ok(fd) => {
                let fd = File::from(fd);
                let meta = fd.metadata().map_err(|e| e.to_string())?;
                if meta.uid() != user || meta.mode() & 0o777 != 0o700 {
                    return Err(format!("{} must be owned by the relay user with mode 0700", abs.display()));
                }
                if !dir_is_empty(&abs)? {
                    return Err(format!("restore target {} is not empty", abs.display()));
                }
            }
            Err(rustix::io::Errno::NOENT) => {
                let (parent, leaf) = split_parent_leaf(&abs)?;
                let parent_fd = open_safe_parent(&parent)?;
                ensure_absent(&parent_fd, &leaf, &abs)?;
                rfs::mkdirat(&parent_fd, &leaf, Mode::from_raw_mode(0o700))
                    .map_err(|e| format!("{}: {}", abs.display(), io::Error::from(e)))?;
            }
            Err(e) => return Err(format!("{}: {}", abs.display(), io::Error::from(e))),
        }
        abs.join("mallee")
    } else {
        if !root.is_absolute() {
            return Err("set an absolute XDG_DATA_HOME or HOME for the relay".into());
        }
        match rfs::open(root, dir_flags(), Mode::empty()) {
            Ok(fd) => {
                let fd = File::from(fd);
                let meta = fd.metadata().map_err(|e| e.to_string())?;
                if meta.uid() != user || meta.mode() & 0o022 != 0 {
                    return Err(format!(
                        "{} must be owned by the relay user and writable only by that user",
                        root.display()
                    ));
                }
                match rfs::openat(&fd, "relay", dir_flags(), Mode::empty()) {
                    Ok(rfd) => {
                        let rfd = File::from(rfd);
                        let rmeta = rfd.metadata().map_err(|e| e.to_string())?;
                        if rmeta.uid() != user || rmeta.mode() & 0o777 != 0o700 {
                            return Err(format!(
                                "{} must be owned by the relay user with mode 0700",
                                root.join("relay").display()
                            ));
                        }
                        if !dir_is_empty(&root.join("relay"))? {
                            return Err(format!("restore target {} is not empty", root.join("relay").display()));
                        }
                    }
                    Err(rustix::io::Errno::NOENT) => {}
                    Err(e) => return Err(format!("{}: {}", root.join("relay").display(), io::Error::from(e))),
                }
            }
            Err(rustix::io::Errno::NOENT) => {
                let (parent, _) = split_parent_leaf(root)?;
                let _ = open_safe_parent(&parent)?;
            }
            Err(e) => return Err(format!("{}: {}", root.display(), io::Error::from(e))),
        }
        root.to_path_buf()
    };

    // Create target_root and target_root/relay with strict 0700 permissions.
    if let Err(e) = rfs::open(&target_root, dir_flags(), Mode::empty()) {
        if e != rustix::io::Errno::NOENT {
            return Err(format!("{}: {}", target_root.display(), io::Error::from(e)));
        }
        let (parent, leaf) = split_parent_leaf(&target_root)?;
        let parent_fd = open_safe_parent(&parent)?;
        rfs::mkdirat(&parent_fd, &leaf, Mode::from_raw_mode(0o700))
            .map_err(|err| format!("{}: {}", target_root.display(), io::Error::from(err)))?;
    }
    let root_fd = File::from(
        rfs::open(&target_root, dir_flags(), Mode::empty())
            .map_err(|e| format!("{}: {}", target_root.display(), io::Error::from(e)))?,
    );
    if let Err(e) = rfs::mkdirat(&root_fd, "relay", Mode::from_raw_mode(0o700))
        && e != rustix::io::Errno::EXIST
    {
        return Err(format!("{}: {}", target_root.join("relay").display(), io::Error::from(e)));
    }
    let relay_fd = File::from(
        rfs::openat(&root_fd, "relay", dir_flags(), Mode::empty())
            .map_err(|e| format!("{}: {}", target_root.join("relay").display(), io::Error::from(e)))?,
    );
    let rmeta = relay_fd.metadata().map_err(|e| e.to_string())?;
    if rmeta.uid() != user || rmeta.mode() & 0o777 != 0o700 {
        return Err(format!("{} must be owned by the relay user with mode 0700", target_root.join("relay").display()));
    }
    if !dir_is_empty(&target_root.join("relay"))? {
        return Err(format!("restore target {} is not empty", target_root.join("relay").display()));
    }
    Ok((target_root.join("relay"), relay_fd))
}

fn restore(root: &Path, src: &Path, into: Option<&Path>, out: &mut impl Write) -> Result<(), String> {
    let start = Instant::now();
    // Validate source backup file BEFORE creating or touching any target directory.
    let (mut src_file, _) = open_regular_nofollow(src)?;
    let (src_parent, src_leaf) = split_parent_leaf(src)?;
    let canonical_src = src_parent.canonicalize().map_err(|e| e.to_string())?.join(&src_leaf);
    {
        let precheck = Connection::open_with_flags(
            &canonical_src,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|e| format!("cannot open backup {}: {e}", src.display()))?;
        let _ = validate_server_db(&precheck)?;
    }

    let (relay_dir, relay_fd) = prepare_fresh_restore_relay_dir(root, into)?;
    relay_fd.lock().map_err(|e| e.to_string())?;
    let dest_db_path = relay_dir.join("relay.db");
    let cleanup = || {
        for name in ["relay.db", "relay.db-wal", "relay.db-shm"] {
            let _ = rfs::unlinkat(&relay_fd, name, AtFlags::empty());
        }
    };

    let copy_res = (|| -> Result<(), String> {
        let mut dst = File::from(
            rfs::openat(
                &relay_fd,
                "relay.db",
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o600),
            )
            .map_err(|e| format!("{}: {}", dest_db_path.display(), io::Error::from(e)))?,
        );
        rfs::fchmod(&dst, Mode::from_raw_mode(0o600)).map_err(|e| io::Error::from(e).to_string())?;
        io::copy(&mut src_file, &mut dst).map_err(|e| e.to_string())?;
        dst.sync_all().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = copy_res {
        cleanup();
        return Err(e);
    }

    let finish_res = (|| -> Result<(String, u64), String> {
        let canonical_dir = relay_dir.canonicalize().map_err(|e| e.to_string())?;
        let mut db = Connection::open_with_flags(
            canonical_dir.join("relay.db"),
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|e| e.to_string())?;
        db.busy_timeout(std::time::Duration::from_secs(10)).map_err(|e| e.to_string())?;
        db.pragma_update(None, "foreign_keys", true).map_err(|e| e.to_string())?;
        let origin = validate_server_db(&db)?;
        require_wal(&db)?;
        db.pragma_update(None, "synchronous", "FULL").map_err(|e| e.to_string())?;
        ensure_tombstones(&mut db)?;

        // Harden restored state in one transaction: never revive revoked/expired sessions,
        // retired/expired devices, or unfrozen threads with ineligible members.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM sessions WHERE expires <= unixepoch()
             OR EXISTS(SELECT 1 FROM disabled k WHERE k.account=sessions.account AND k.signing=sessions.device)",
            [],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM devices WHERE EXISTS(
                 SELECT 1 FROM disabled k WHERE k.account=devices.account AND k.signing=devices.device
             )",
            [],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE threads SET frozen=1 WHERE EXISTS(
                 SELECT 1 FROM thread_members tm
                 WHERE tm.org=threads.org AND tm.thread=threads.name
                 AND NOT EXISTS(
                     SELECT 1 FROM eligible_thread_devices e
                     WHERE e.org=tm.org AND e.thread=tm.thread AND e.account=tm.account AND e.device=tm.device
                 )
             )",
            [],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM thread_members WHERE NOT EXISTS(
                 SELECT 1 FROM eligible_thread_devices e
                 WHERE e.org=thread_members.org AND e.thread=thread_members.thread
                 AND e.account=thread_members.account AND e.device=thread_members.device
             )",
            [],
        )
        .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM thread_invites WHERE until <= unixepoch()", []).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM device_requests WHERE until <= unixepoch()", []).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;

        let _ = validate_server_db(&db)?;
        drop(db);
        let bytes = std::fs::symlink_metadata(&dest_db_path).map_err(|e| e.to_string())?.len();
        Ok((origin, bytes))
    })();
    match finish_res {
        Ok((origin, bytes)) => {
            let elapsed_ms = start.elapsed().as_millis() as u64;
            send(
                out,
                &serde_json::json!({
                    "op": "restore",
                    "path": dest_db_path.display().to_string(),
                    "origin": origin,
                    "schema": SCHEMA,
                    "bytes": bytes,
                    "elapsed_ms": elapsed_ms,
                }),
            )
        }
        Err(e) => {
            cleanup();
            Err(e)
        }
    }
}

fn build_org_export(db: &mut Connection, org_name: &str) -> Result<OrgExportPayload, String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Deferred).map_err(|e| e.to_string())?;
    let origin: String = tx.query_row("SELECT origin FROM relay WHERE id=1", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let exists: bool = tx
        .query_row("SELECT EXISTS(SELECT 1 FROM organizations WHERE name=?1)", [org_name], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if !exists {
        return Err(format!("organization {org_name:?} not found"));
    }

    let members: Vec<ExportMember> = {
        let mut stmt = tx
            .prepare(
                "SELECT m.account, a.name, m.role FROM members m JOIN accounts a ON a.id=m.account
                 WHERE m.org=?1 ORDER BY a.name, m.account",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_map([org_name], |r| {
            Ok(ExportMember { account_id: r.get(0)?, account_name: r.get(1)?, role: r.get(2)? })
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?
    };

    let devices: Vec<ExportDevice> = {
        let mut stmt = tx
            .prepare(
                "SELECT d.account, a.name, d.device, d.approved,
                        EXISTS(SELECT 1 FROM recovery_owners r WHERE r.org=d.org AND r.account=d.account AND r.device=d.device)
                 FROM devices d JOIN accounts a ON a.id=d.account
                 WHERE d.org=?1 ORDER BY a.name, d.account, d.device",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_map([org_name], |r| {
            Ok(ExportDevice {
                account_id: r.get(0)?,
                account_name: r.get(1)?,
                device: r.get(2)?,
                approved: r.get(3)?,
                recovery_restricted: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?
    };

    let groups: Vec<ExportGroup> = {
        let mut g_stmt =
            tx.prepare("SELECT name FROM groups WHERE org=?1 ORDER BY name").map_err(|e| e.to_string())?;
        let names: Vec<String> = g_stmt
            .query_map([org_name], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        let mut m_stmt = tx
            .prepare("SELECT account FROM group_members WHERE org=?1 AND team=?2 ORDER BY account")
            .map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            let group_members: Vec<String> = m_stmt
                .query_map([org_name, name.as_str()], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?;
            out.push(ExportGroup { name, members: group_members });
        }
        out
    };

    let threads: Vec<ExportThread> = {
        let mut t_stmt = tx
            .prepare("SELECT name, frozen, creator FROM threads WHERE org=?1 ORDER BY name")
            .map_err(|e| e.to_string())?;
        let rows: Vec<(String, bool, Option<String>)> = t_stmt
            .query_map([org_name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        let mut ag_stmt = tx
            .prepare("SELECT account FROM account_grants WHERE org=?1 AND thread=?2 ORDER BY account")
            .map_err(|e| e.to_string())?;
        let mut gg_stmt = tx
            .prepare("SELECT team FROM group_grants WHERE org=?1 AND thread=?2 ORDER BY team")
            .map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(rows.len());
        for (name, frozen, creator) in rows {
            let account_grants: Vec<String> = ag_stmt
                .query_map([org_name, name.as_str()], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?;
            let group_grants: Vec<String> = gg_stmt
                .query_map([org_name, name.as_str()], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?;
            out.push(ExportThread { name, frozen, creator, account_grants, group_grants });
        }
        out
    };

    let thread_membership_events: Vec<ExportMembershipEvent> = {
        let mut stmt = tx
            .prepare(
                "SELECT thread, epoch, digest, entry FROM thread_membership_events
                 WHERE org=?1 ORDER BY thread, epoch",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_map([org_name], |r| {
            Ok(ExportMembershipEvent { thread: r.get(0)?, epoch: r.get(1)?, digest: r.get(2)?, entry: r.get(3)? })
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?
    };

    let thread_events: Vec<ExportThreadEvent> = {
        let lo = format!("{org_name}/");
        let hi = format!("{org_name}0");
        let mut stmt = tx
            .prepare("SELECT log, seq, id, body, digest FROM thread_events WHERE log >= ?1 AND log < ?2 ORDER BY log, seq")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([&lo, &hi], |r| {
                let log: String = r.get(0)?;
                let seq: i64 = r.get(1)?;
                let id: String = r.get(2)?;
                let body: Vec<u8> = r.get(3)?;
                let digest: String = r.get(4)?;
                Ok((log, seq, id, body, digest))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (log, seq, id, body, digest) = row.map_err(|e| e.to_string())?;
            let Some((_, thread)) = log.split_once('/') else {
                return Err("malformed log ID in thread_events".into());
            };
            out.push(ExportThreadEvent {
                log: log.clone(),
                thread: thread.to_owned(),
                seq,
                id,
                body_base64: STANDARD.encode(body),
                digest,
            });
        }
        out
    };

    let org_audit: Vec<ExportAudit> = {
        let mut stmt = tx
            .prepare(
                "SELECT j.seq, j.at, j.actor, a.name, j.device, j.entry
                 FROM audit j JOIN accounts a ON a.id=j.actor
                 WHERE j.org=?1 ORDER BY j.seq",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_map([org_name], |r| {
            Ok(ExportAudit {
                seq: r.get(0)?,
                at: r.get(1)?,
                actor_id: r.get(2)?,
                actor_name: r.get(3)?,
                device: r.get(4)?,
                entry: r.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?
    };

    Ok(OrgExportPayload {
        format: EXPORT_FORMAT,
        origin,
        org: org_name.to_owned(),
        members,
        devices,
        groups,
        threads,
        thread_membership_events,
        thread_events,
        org_audit,
    })
}

fn export_org(root: &Path, org_name: &str, dest: &Path, out: &mut impl Write) -> Result<(), String> {
    let (parent, leaf) = split_parent_leaf(dest)?;
    let parent_fd = open_safe_parent(&parent)?;
    ensure_absent(&parent_fd, &leaf, dest)?;
    drop(parent_fd);
    let (_init, mut db) = open_existing_server(root, false)?;
    let payload = build_org_export(&mut db, org_name)?;
    let payload_bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let sha256 = crate::hex(&Sha256::digest(&payload_bytes));
    let threads = payload.threads.len();
    let events = payload.thread_events.len();
    let audit_entries = payload.org_audit.len();
    let origin = payload.origin.clone();
    let file_obj = OrgExportFile { sha256: sha256.clone(), data: payload };
    let mut encoded = serde_json::to_vec(&file_obj).map_err(|e| e.to_string())?;
    encoded.push(b'\n');
    let bytes = write_private_new_file(dest, &encoded)?;
    send(
        out,
        &serde_json::json!({
            "op": "export",
            "org": org_name,
            "path": dest.display().to_string(),
            "origin": origin,
            "sha256": sha256,
            "bytes": bytes,
            "threads": threads,
            "events": events,
            "audit_entries": audit_entries,
        }),
    )
}

fn delete_legacy_log_rows(tx: &rusqlite::Transaction<'_>, by_org: Option<&str>, by_log: Option<&str>) -> Result<(), String> {
    for table in ["unscoped_events", "unsigned_thread_events", "plaintext_thread_events"] {
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
                [table],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !exists {
            continue;
        }
        if let Some(org_name) = by_org {
            let lo = format!("{org_name}/");
            let hi = format!("{org_name}0");
            tx.execute(&format!("DELETE FROM {table} WHERE log >= ?1 AND log < ?2"), [&lo, &hi])
                .map_err(|e| e.to_string())?;
        } else if let Some(log) = by_log {
            tx.execute(&format!("DELETE FROM {table} WHERE log = ?1"), [log]).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn delete_target(root: &Path, target: DeleteTarget<'_>, out: &mut impl Write) -> Result<(), String> {
    let (_init, mut db) = open_existing_server(root, true)?;
    db.pragma_update(None, "secure_delete", "ON").map_err(|e| e.to_string())?;
    ensure_tombstones(&mut db)?;

    let (kind, target_str) = match target {
        DeleteTarget::Account(name) => ("account", name.to_owned()),
        DeleteTarget::Org(org_name) => ("org", org_name.to_owned()),
        DeleteTarget::Thread(org_name, thread) => ("thread", format!("{org_name}/{thread}")),
    };

    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    match target {
        DeleteTarget::Account(name) => {
            let id: String = tx
                .query_row("SELECT id FROM accounts WHERE name=?1", [name], |r| r.get(0))
                .optional()
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("account {name:?} not found"))?;
            // Freeze any threads where this account held active signed device membership.
            tx.execute(
                "UPDATE threads SET frozen=1 WHERE EXISTS(
                     SELECT 1 FROM thread_members tm
                     WHERE tm.org=threads.org AND tm.thread=threads.name AND tm.account=?1
                 )",
                [&id],
            )
            .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM thread_members WHERE account=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM thread_invites WHERE target_account=?1 OR issuer_account=?1", [&id])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM sessions WHERE account=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM invitations WHERE account=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM revocations WHERE account=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM members WHERE account=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM device_requests WHERE account=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM device_keys WHERE account=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM roster_events WHERE account=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM audit WHERE actor=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute("UPDATE threads SET creator=NULL WHERE creator=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute(
                "DELETE FROM attempts WHERE bucket IN (?1, ?2, ?3, ?4)",
                params![name, format!("+{name}"), format!("!{id}"), format!("!p{id}")],
            )
            .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM accounts WHERE id=?1", [&id]).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT OR IGNORE INTO tombstones(digest,kind,deleted_at) VALUES(?1,'account',unixepoch())",
                [tombstone_digest("account", "", name)],
            )
            .map_err(|e| e.to_string())?;
        }
        DeleteTarget::Org(org_name) => {
            let exists: bool = tx
                .query_row("SELECT EXISTS(SELECT 1 FROM organizations WHERE name=?1)", [org_name], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            if !exists {
                return Err(format!("organization {org_name:?} not found"));
            }
            // Revoke sessions of accounts whose only org membership is this organization.
            // Accounts in other organizations keep their session for those organizations,
            // while losing all access to the deleted org immediately.
            tx.execute(
                "DELETE FROM sessions WHERE account IN (
                     SELECT m.account FROM members m WHERE m.org=?1
                     AND NOT EXISTS(SELECT 1 FROM members m2 WHERE m2.account=m.account AND m2.org<>?1)
                 )",
                [org_name],
            )
            .map_err(|e| e.to_string())?;
            let lo = format!("{org_name}/");
            let hi = format!("{org_name}0");
            tx.execute("DELETE FROM thread_events WHERE log >= ?1 AND log < ?2", [&lo, &hi])
                .map_err(|e| e.to_string())?;
            delete_legacy_log_rows(&tx, Some(org_name), None)?;
            tx.execute("DELETE FROM thread_invites WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM thread_members WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM thread_membership_events WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM account_grants WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM group_grants WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM threads WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM group_members WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM groups WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM recovery_owners WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM devices WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM members WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM invitations WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM revocations WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM audit WHERE org=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM organizations WHERE name=?1", [org_name]).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT OR IGNORE INTO tombstones(digest,kind,deleted_at) VALUES(?1,'org',unixepoch())",
                [tombstone_digest("org", "", org_name)],
            )
            .map_err(|e| e.to_string())?;
        }
        DeleteTarget::Thread(org_name, thread) => {
            let exists: bool = tx
                .query_row("SELECT EXISTS(SELECT 1 FROM threads WHERE org=?1 AND name=?2)", [org_name, thread], |r| {
                    r.get(0)
                })
                .map_err(|e| e.to_string())?;
            if !exists {
                return Err(format!("thread {org_name}/{thread} not found"));
            }
            let log = format!("{org_name}/{thread}");
            tx.execute("DELETE FROM thread_events WHERE log=?1", [&log]).map_err(|e| e.to_string())?;
            delete_legacy_log_rows(&tx, None, Some(&log))?;
            tx.execute("DELETE FROM thread_invites WHERE org=?1 AND thread=?2", [org_name, thread])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM thread_members WHERE org=?1 AND thread=?2", [org_name, thread])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM thread_membership_events WHERE org=?1 AND thread=?2", [org_name, thread])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM account_grants WHERE org=?1 AND thread=?2", [org_name, thread])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM group_grants WHERE org=?1 AND thread=?2", [org_name, thread])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM audit WHERE org=?1 AND json_extract(entry,'$.thread')=?2", [org_name, thread])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM threads WHERE org=?1 AND name=?2", [org_name, thread])
                .map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT OR IGNORE INTO tombstones(digest,kind,deleted_at) VALUES(?1,'thread',unixepoch())",
                [tombstone_digest("thread", org_name, thread)],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;

    // Rebuild the database file and truncate WAL so deleted ciphertext/metadata is scrubbed from disk.
    db.execute_batch("VACUUM;").map_err(|e| format!("SQLite VACUUM failed: {e}"))?;
    let (busy, _, _): (i64, i64, i64) = db
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|e| format!("WAL checkpoint failed: {e}"))?;
    if busy != 0 {
        return Err("cannot truncate WAL while another reader or writer is active; stop relay workers and retry".into());
    }
    let _ = validate_server_db(&db)?;
    send(
        out,
        &serde_json::json!({
            "op": "delete",
            "kind": kind,
            "target": target_str,
            "tombstoned": true,
            "scrubbed": true,
        }),
    )
}

fn decode_hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    for (i, chunk) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let hi = (chunk[0] as char).to_digit(16)?;
        let lo = (chunk[1] as char).to_digit(16)?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Some(out)
}

fn load_signing_key(path: &Path) -> Result<SigningKey, String> {
    let user = rustix::process::geteuid().as_raw();
    let (mut file, meta) = open_regular_nofollow(path)?;
    if meta.uid() != user || meta.mode() & 0o077 != 0 {
        return Err(format!("signing key {} must be owned by the relay user with mode 0600 or 0400", path.display()));
    }
    if meta.len() > 256 {
        return Err("invalid signing key file".into());
    }
    let mut raw = Zeroizing::new(Vec::new());
    file.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let seed: Zeroizing<[u8; 32]> = if raw.len() == 32 {
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&raw);
        Zeroizing::new(arr)
    } else {
        let text = std::str::from_utf8(&raw).map_err(|_| "invalid signing key encoding")?.trim();
        let bytes = decode_hex::<32>(text).ok_or("signing key must be 32 raw bytes or 64 hex characters")?;
        Zeroizing::new(bytes)
    };
    Ok(SigningKey::from_bytes(&seed))
}

fn parse_signer_pubkey(hex_key: &str) -> Result<VerifyingKey, String> {
    if !client::hex(hex_key, 64) {
        return Err("signer public key must be 64 lowercase hex characters".into());
    }
    let raw = decode_hex::<32>(hex_key).ok_or("invalid signer public key hex")?;
    let vk = VerifyingKey::from_bytes(&raw).map_err(|_| "invalid Ed25519 signer public key")?;
    if vk.is_weak() {
        return Err("weak Ed25519 signer public key".into());
    }
    Ok(vk)
}

fn migrate_export(
    root: &Path,
    org_name: &str,
    dest: &Path,
    key_file: &Path,
    target_origin: &str,
    out: &mut impl Write,
) -> Result<(), String> {
    let (parent, leaf) = split_parent_leaf(dest)?;
    let parent_fd = open_safe_parent(&parent)?;
    ensure_absent(&parent_fd, &leaf, dest)?;
    drop(parent_fd);
    let signing_key = load_signing_key(key_file)?;
    let signer_pubkey = crate::hex(signing_key.verifying_key().as_bytes());

    let (_init, mut db) = open_existing_server(root, false)?;
    let bundle = build_org_export(&mut db, org_name)?;
    if bundle.origin == target_origin {
        return Err("source_origin and target_origin must be separate relay authorities".into());
    }
    let bundle_bytes = serde_json::to_vec(&bundle).map_err(|e| e.to_string())?;
    let manifest_sha256 = crate::hex(&Sha256::digest(&bundle_bytes));
    let issued_at = crate::notes::now();
    if issued_at <= 0 {
        return Err("invalid system clock".into());
    }
    let manifest = MigrationManifest {
        version: MIGRATION_VERSION,
        source_origin: bundle.origin.clone(),
        target_origin: target_origin.to_owned(),
        org: org_name.to_owned(),
        manifest_sha256: manifest_sha256.clone(),
        signer_pubkey: signer_pubkey.clone(),
        issued_at,
    };
    let sig = signing_key.sign(&keys::bytes(MIGRATION_SIG, &manifest)).to_bytes();
    let signature = crate::hex(&sig);
    let full = MigrationBundle { manifest: manifest.clone(), signature, bundle };
    let mut encoded = serde_json::to_vec(&full).map_err(|e| e.to_string())?;
    encoded.push(b'\n');
    let _ = write_private_new_file(dest, &encoded)?;
    send(
        out,
        &serde_json::json!({
            "op": "migrate_export",
            "org": org_name,
            "path": dest.display().to_string(),
            "source_origin": manifest.source_origin,
            "target_origin": manifest.target_origin,
            "manifest_sha256": manifest.manifest_sha256,
            "signer_pubkey": manifest.signer_pubkey,
            "issued_at": manifest.issued_at,
        }),
    )
}

fn check_bundle_account<'a>(
    id_to_name: &mut BTreeMap<&'a str, &'a str>,
    name_to_id: &mut BTreeMap<&'a str, &'a str>,
    id: &'a str,
    name: &'a str,
) -> Result<(), String> {
    if !client::hex(id, 32) || !auth::name_ok(name) {
        return Err("invalid account identity in migration bundle".into());
    }
    if let Some(&prev) = id_to_name.get(id)
        && prev != name
    {
        return Err("conflicting account name for ID in migration bundle".into());
    }
    if let Some(&prev) = name_to_id.get(name)
        && prev != id
    {
        return Err("conflicting account ID for name in migration bundle".into());
    }
    id_to_name.insert(id, name);
    name_to_id.insert(name, id);
    Ok(())
}

fn verify_bundle_file(bundle_path: &Path, signer_hex: &str) -> Result<MigrationBundle, String> {
    let vk = parse_signer_pubkey(signer_hex)?;
    let (file, meta) = open_regular_nofollow(bundle_path)?;
    if meta.len() > MAX_BUNDLE_BYTES {
        return Err("migration bundle exceeds maximum supported size".into());
    }
    let mut raw = Vec::new();
    file.take(MAX_BUNDLE_BYTES + 1).read_to_end(&mut raw).map_err(|e| e.to_string())?;
    if raw.len() as u64 > MAX_BUNDLE_BYTES {
        return Err("migration bundle exceeds maximum supported size".into());
    }
    let parsed: MigrationBundle =
        serde_json::from_slice(&raw).map_err(|_| "invalid migration bundle JSON".to_owned())?;
    let m = &parsed.manifest;
    let b = &parsed.bundle;
    if m.version != MIGRATION_VERSION
        || b.format != EXPORT_FORMAT
        || !client::hex(&m.source_origin, 32)
        || !client::hex(&m.target_origin, 32)
        || m.source_origin == m.target_origin
        || !auth::name_ok(&m.org)
        || b.org != m.org
        || b.origin != m.source_origin
        || m.issued_at <= 0
        || m.signer_pubkey != signer_hex
        || !client::hex(&m.manifest_sha256, 64)
        || !client::hex(&parsed.signature, 128)
    {
        return Err("migration manifest validation failed".into());
    }
    let actual_sha256 = crate::hex(&Sha256::digest(&serde_json::to_vec(b).map_err(|e| e.to_string())?));
    if actual_sha256 != m.manifest_sha256 {
        return Err("migration bundle digest mismatch".into());
    }
    let sig_bytes = decode_hex::<64>(&parsed.signature).ok_or("invalid migration signature hex")?;
    let sig = Signature::from_bytes(&sig_bytes);
    vk.verify_strict(&keys::bytes(MIGRATION_SIG, m), &sig)
        .map_err(|_| "migration manifest signature verification failed".to_owned())?;

    // Validate internal bundle structure and strict single-org isolation.
    let mut id_to_name: BTreeMap<&str, &str> = BTreeMap::new();
    let mut name_to_id: BTreeMap<&str, &str> = BTreeMap::new();

    let mut member_ids = BTreeSet::new();
    for mem in &b.members {
        if !matches!(mem.role.as_str(), "owner" | "admin" | "member") {
            return Err("invalid member role in migration bundle".into());
        }
        check_bundle_account(&mut id_to_name, &mut name_to_id, &mem.account_id, &mem.account_name)?;
        if !member_ids.insert(mem.account_id.as_str()) {
            return Err("duplicate member in migration bundle".into());
        }
    }
    for dev in &b.devices {
        check_bundle_account(&mut id_to_name, &mut name_to_id, &dev.account_id, &dev.account_name)?;
        if !member_ids.contains(dev.account_id.as_str()) || super::device::public_key(&dev.device).is_none() {
            return Err("invalid device record in migration bundle".into());
        }
    }
    let mut group_names = BTreeSet::new();
    for grp in &b.groups {
        if !auth::name_ok(&grp.name) || !group_names.insert(grp.name.as_str()) {
            return Err("invalid or duplicate group in migration bundle".into());
        }
        for acc in &grp.members {
            if !member_ids.contains(acc.as_str()) {
                return Err("group member missing from org members in migration bundle".into());
            }
        }
    }
    let mut thread_names = BTreeSet::new();
    for thr in &b.threads {
        if !auth::name_ok(&thr.name) || !thread_names.insert(thr.name.as_str()) {
            return Err("invalid or duplicate thread in migration bundle".into());
        }
        if let Some(creator) = &thr.creator
            && !client::hex(creator, 32)
        {
            return Err("invalid thread creator in migration bundle".into());
        }
        for acc in &thr.account_grants {
            if !member_ids.contains(acc.as_str()) {
                return Err("thread account grant missing from org members in migration bundle".into());
            }
        }
        for grp in &thr.group_grants {
            if !group_names.contains(grp.as_str()) {
                return Err("thread group grant missing from org groups in migration bundle".into());
            }
        }
    }

    // Verify signed thread membership chain metadata per thread.
    let mut expected_epoch: BTreeMap<&str, u32> = BTreeMap::new();
    for ev in &b.thread_membership_events {
        if !thread_names.contains(ev.thread.as_str()) || !client::hex(&ev.digest, 64) {
            return Err("invalid thread membership event in migration bundle".into());
        }
        let next = expected_epoch.get(ev.thread.as_str()).copied().unwrap_or(0).checked_add(1).ok_or("epoch overflow")?;
        if ev.epoch != next {
            return Err("non-contiguous membership epoch in migration bundle".into());
        }
        let entry: membership::Entry =
            serde_json::from_str(&ev.entry).map_err(|_| "invalid membership entry JSON in migration bundle")?;
        if entry.change.origin != m.source_origin
            || entry.change.org != m.org
            || entry.change.thread != ev.thread
            || entry.change.epoch != ev.epoch
            || entry.digest() != ev.digest
        {
            return Err("membership event digest or scope mismatch in migration bundle".into());
        }
        expected_epoch.insert(ev.thread.as_str(), next);
    }

    // Verify thread_events belong strictly to m.org and have valid checkpoint chains.
    let mut seq_state: BTreeMap<&str, (i64, String)> = BTreeMap::new();
    for ev in &b.thread_events {
        let expected_log = format!("{}/{}", m.org, ev.thread);
        if !thread_names.contains(ev.thread.as_str())
            || ev.log != expected_log
            || !valid(&ev.id)
            || !client::hex(&ev.digest, 64)
        {
            return Err("invalid or cross-org thread event in migration bundle".into());
        }
        let body = STANDARD.decode(&ev.body_base64).map_err(|_| "invalid event body base64 in migration bundle")?;
        if body.len() > MAX_BODY {
            return Err("oversized event body in migration bundle".into());
        }
        let (last_seq, prev_digest) = seq_state.get(ev.log.as_str()).cloned().unwrap_or((0, String::new()));
        if last_seq.checked_add(1) != Some(ev.seq) {
            return Err("non-contiguous event sequence in migration bundle".into());
        }
        let mut hash = Sha256::new();
        hash.update(b"mallee-relay-checkpoint-v1\0");
        for field in [ev.log.as_str(), prev_digest.as_str(), ev.id.as_str()] {
            hash.update(field.as_bytes());
            hash.update([0]);
        }
        hash.update(&body);
        if crate::hex(&hash.finalize()) != ev.digest {
            return Err("thread event checkpoint digest mismatch in migration bundle".into());
        }
        seq_state.insert(ev.log.as_str(), (ev.seq, ev.digest.clone()));
    }

    let mut last_audit = 0i64;
    for row in &b.org_audit {
        if row.seq <= last_audit || row.at <= 0 || super::device::public_key(&row.device).is_none() {
            return Err("invalid audit entry in migration bundle".into());
        }
        check_bundle_account(&mut id_to_name, &mut name_to_id, &row.actor_id, &row.actor_name)?;
        let _: serde_json::Value =
            serde_json::from_str(&row.entry).map_err(|_| "invalid audit entry JSON in migration bundle")?;
        last_audit = row.seq;
    }

    Ok(parsed)
}

fn migrate_verify(bundle_path: &Path, signer_hex: &str, out: &mut impl Write) -> Result<(), String> {
    let parsed = verify_bundle_file(bundle_path, signer_hex)?;
    let m = parsed.manifest;
    send(
        out,
        &serde_json::json!({
            "op": "migrate_verify",
            "verified": true,
            "org": m.org,
            "source_origin": m.source_origin,
            "target_origin": m.target_origin,
            "manifest_sha256": m.manifest_sha256,
            "signer_pubkey": m.signer_pubkey,
            "issued_at": m.issued_at,
        }),
    )
}

fn migrate_import(root: &Path, bundle_path: &Path, signer_hex: &str, out: &mut impl Write) -> Result<(), String> {
    let parsed = verify_bundle_file(bundle_path, signer_hex)?;
    let m = &parsed.manifest;
    let b = &parsed.bundle;

    let (_init, mut db) = open_existing_server(root, true)?;
    ensure_tombstones(&mut db)?;

    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    let local_origin: String =
        tx.query_row("SELECT origin FROM relay WHERE id=1", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if local_origin != m.target_origin {
        return Err(format!(
            "migration target_origin {} does not match this relay's origin {}",
            m.target_origin, local_origin
        ));
    }
    if local_origin == m.source_origin {
        return Err("cannot import migration bundle into its own source authority".into());
    }

    // Refuse conflicting or tombstoned org, account, or thread names; never merge authorities.
    let org_conflict: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM organizations WHERE name=?1)
             OR EXISTS(SELECT 1 FROM tombstones WHERE digest=?2)",
            params![&m.org, tombstone_digest("org", "", &m.org)],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if org_conflict {
        return Err(format!("organization {:?} already exists or was deleted on target relay", m.org));
    }

    let mut accounts: BTreeMap<&str, &str> = BTreeMap::new();
    for mem in &b.members {
        accounts.insert(mem.account_id.as_str(), mem.account_name.as_str());
    }
    for dev in &b.devices {
        accounts.insert(dev.account_id.as_str(), dev.account_name.as_str());
    }
    for row in &b.org_audit {
        accounts.insert(row.actor_id.as_str(), row.actor_name.as_str());
    }
    for (&acc_id, &acc_name) in &accounts {
        let conflict: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 OR name=?2)
                 OR EXISTS(SELECT 1 FROM tombstones WHERE digest=?3)",
                params![acc_id, acc_name, tombstone_digest("account", "", acc_name)],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if conflict {
            return Err(format!("account {acc_name:?} already exists or was deleted on target relay"));
        }
    }
    for thr in &b.threads {
        let log = format!("{}/{}", m.org, thr.name);
        let conflict: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM threads WHERE org=?1 AND name=?2)
                 OR EXISTS(SELECT 1 FROM thread_events WHERE log=?3)
                 OR EXISTS(SELECT 1 FROM tombstones WHERE digest=?4)",
                params![&m.org, &thr.name, &log, tombstone_digest("thread", &m.org, &thr.name)],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if conflict {
            return Err(format!("thread {log:?} already exists or was deleted on target relay"));
        }
    }

    // Insert org and locked migrated accounts (never import password hashes, sessions, or recovery verifiers).
    tx.execute("INSERT INTO organizations(name) VALUES(?1)", [&m.org]).map_err(|e| e.to_string())?;
    for (&acc_id, &acc_name) in &accounts {
        tx.execute(
            "INSERT INTO accounts(id, name, password_hash) VALUES(?1, ?2, '!migrated')",
            params![acc_id, acc_name],
        )
        .map_err(|e| e.to_string())?;
    }
    for mem in &b.members {
        tx.execute(
            "INSERT INTO members(org, account, role) VALUES(?1, ?2, ?3)",
            params![&m.org, &mem.account_id, &mem.role],
        )
        .map_err(|e| e.to_string())?;
    }
    for dev in &b.devices {
        tx.execute(
            "INSERT INTO devices(org, account, device, approved) VALUES(?1, ?2, ?3, ?4)",
            params![&m.org, &dev.account_id, &dev.device, dev.approved],
        )
        .map_err(|e| e.to_string())?;
        if dev.recovery_restricted {
            tx.execute(
                "INSERT INTO recovery_owners(org, account, device) VALUES(?1, ?2, ?3)",
                params![&m.org, &dev.account_id, &dev.device],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    for grp in &b.groups {
        tx.execute("INSERT INTO groups(org, name) VALUES(?1, ?2)", params![&m.org, &grp.name])
            .map_err(|e| e.to_string())?;
        for acc_id in &grp.members {
            tx.execute(
                "INSERT INTO group_members(org, team, account) VALUES(?1, ?2, ?3)",
                params![&m.org, &grp.name, acc_id],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    for thr in &b.threads {
        tx.execute(
            "INSERT INTO threads(org, name, frozen, creator) VALUES(?1, ?2, ?3, ?4)",
            params![&m.org, &thr.name, thr.frozen, thr.creator],
        )
        .map_err(|e| e.to_string())?;
        for acc_id in &thr.account_grants {
            tx.execute(
                "INSERT INTO account_grants(org, thread, account) VALUES(?1, ?2, ?3)",
                params![&m.org, &thr.name, acc_id],
            )
            .map_err(|e| e.to_string())?;
        }
        for grp_name in &thr.group_grants {
            tx.execute(
                "INSERT INTO group_grants(org, thread, team) VALUES(?1, ?2, ?3)",
                params![&m.org, &thr.name, grp_name],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    for ev in &b.thread_membership_events {
        tx.execute(
            "INSERT INTO thread_membership_events(org, thread, epoch, digest, entry) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![&m.org, &ev.thread, ev.epoch, &ev.digest, &ev.entry],
        )
        .map_err(|e| e.to_string())?;
    }
    for ev in &b.thread_events {
        let body = STANDARD.decode(&ev.body_base64).map_err(|_| "invalid event body base64")?;
        tx.execute(
            "INSERT INTO thread_events(log, seq, id, body, digest) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![&ev.log, ev.seq, &ev.id, body, &ev.digest],
        )
        .map_err(|e| e.to_string())?;
    }
    for row in &b.org_audit {
        tx.execute(
            "INSERT INTO audit(org, seq, actor, device, at, entry) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![&m.org, row.seq, &row.actor_id, &row.device, row.at, &row.entry],
        )
        .map_err(|e| e.to_string())?;
    }
    let fk_errors: usize = tx
        .prepare("PRAGMA foreign_key_check")
        .map_err(|e| e.to_string())?
        .query_map([], |_| Ok(()))
        .map_err(|e| e.to_string())?
        .count();
    if fk_errors > 0 {
        return Err(format!("migration import failed foreign key check ({fk_errors} violations)"));
    }
    tx.commit().map_err(|e| e.to_string())?;

    send(
        out,
        &serde_json::json!({
            "op": "migrate_import",
            "org": m.org,
            "source_origin": m.source_origin,
            "target_origin": m.target_origin,
            "manifest_sha256": m.manifest_sha256,
            "accounts": accounts.len(),
            "groups": b.groups.len(),
            "threads": b.threads.len(),
            "events": b.thread_events.len(),
            "audit_entries": b.org_audit.len(),
        }),
    )
}

fn stats(root: &Path, out: &mut impl Write) -> Result<(), String> {
    let (_init, mut db) = open_existing_server(root, false)?;
    let relay_dir = root.join("relay");
    let db_bytes = std::fs::symlink_metadata(relay_dir.join("relay.db")).map_err(|e| e.to_string())?.len();
    let wal_bytes = match std::fs::symlink_metadata(relay_dir.join("relay.db-wal")) {
        Ok(m) if m.is_file() => m.len(),
        _ => 0,
    };
    let tx = db.transaction_with_behavior(TransactionBehavior::Deferred).map_err(|e| e.to_string())?;
    let origin: String = tx.query_row("SELECT origin FROM relay WHERE id=1", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let schema: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let accounts: i64 = tx.query_row("SELECT count(*) FROM accounts", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let orgs: i64 = tx.query_row("SELECT count(*) FROM organizations", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let groups: i64 = tx.query_row("SELECT count(*) FROM groups", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let threads: i64 = tx.query_row("SELECT count(*) FROM threads", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let events: i64 = tx.query_row("SELECT count(*) FROM thread_events", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let active_sessions: i64 = tx
        .query_row(
            "SELECT count(*) FROM sessions s WHERE s.expires > unixepoch()
             AND NOT EXISTS(SELECT 1 FROM disabled k WHERE k.account=s.account AND k.signing=s.device)",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    send(
        out,
        &serde_json::json!({
            "origin": origin,
            "schema": schema,
            "db_bytes": db_bytes,
            "wal_bytes": wal_bytes,
            "accounts": accounts,
            "orgs": orgs,
            "groups": groups,
            "threads": threads,
            "events": events,
            "active_sessions": active_sessions,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_arg_parser_rejects_malformed_inputs_before_disk_access() {
        assert!(parse(&["stats"]).is_ok());
        assert!(parse(&["stats", "extra"]).is_err());
        assert!(parse(&["backup"]).is_err());
        assert!(parse(&["backup", ""]).is_err());
        assert!(parse(&["restore", "snap.db"]).is_ok());
        assert!(parse(&["restore", "snap.db", "--into", "/tmp/dr"]).is_ok());
        assert!(parse(&["restore", "snap.db", "--into"]).is_err());
        assert!(parse(&["export", "BadOrg", "/tmp/out.json"]).is_err());
        assert!(parse(&["export", "lab", "/tmp/out.json"]).is_ok());
        assert!(parse(&["delete", "account", "ada", "--confirm", "bo"]).is_err());
        assert!(parse(&["delete", "account", "ada"]).is_err());
        assert!(parse(&["delete", "org", "lab", "--confirm", "lab"]).is_ok());
        assert!(parse(&["delete", "thread", "lab/demo", "--confirm", "lab/demo"]).is_ok());
        assert!(parse(&["delete", "thread", "lab", "demo", "--confirm", "lab/demo"]).is_ok());
        assert!(parse(&["delete", "thread", "lab/demo", "--confirm", "lab/other"]).is_err());
        let origin = "a".repeat(32);
        let pubkey = "b".repeat(64);
        assert!(
            parse(&["migrate", "export", "lab", "/tmp/b.json", "--key", "/tmp/k", "--target-origin", &origin]).is_ok()
        );
        assert!(
            parse(&["migrate", "export", "lab", "/tmp/b.json", "--target-origin", &origin, "--key", "/tmp/k"]).is_ok()
        );
        assert!(parse(&["migrate", "export", "lab", "/tmp/b.json", "--key", "/tmp/k"]).is_err());
        assert!(parse(&["migrate", "verify", "/tmp/b.json", "--signer", "short"]).is_err());
        assert!(parse(&["migrate", "verify", "/tmp/b.json", "--signer", &pubkey]).is_ok());
        assert!(parse(&["migrate", "import", "/tmp/b.json", "--signer", &pubkey]).is_ok());
    }

    #[test]
    fn tombstone_digest_is_domain_separated_across_kinds_and_scopes() {
        let a = tombstone_digest("account", "", "lab");
        let o = tombstone_digest("org", "", "lab");
        let t1 = tombstone_digest("thread", "lab", "demo");
        let t2 = tombstone_digest("thread", "other", "demo");
        assert_eq!(a.len(), 64);
        assert_ne!(a, o);
        assert_ne!(t1, t2);
        assert_ne!(a, t1);
    }
}
