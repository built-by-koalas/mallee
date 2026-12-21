use super::*;
use ed25519_dalek::SigningKey;
use mallee::relay::client::SyncError;
use rusqlite::Connection;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

fn private_tempdir() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    d
}

fn ops_json(data: &Path, args: &[&str]) -> Value {
    let mut full = vec!["ops"];
    full.extend_from_slice(args);
    let out = run(data, &full, b"");
    assert!(
        out.status.success(),
        "ops {:?} failed:\nstdout: {}\nstderr: {}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    serde_json::from_str(text.trim()).unwrap()
}

fn ops_err(data: &Path, args: &[&str]) -> String {
    let mut full = vec!["ops"];
    full.extend_from_slice(args);
    let out = run(data, &full, b"");
    assert!(!out.status.success(), "ops {:?} unexpectedly succeeded: {}", args, String::from_utf8_lossy(&out.stdout));
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn write_key_file(dir: &Path, name: &str, seed: [u8; 32]) -> (std::path::PathBuf, String) {
    let key = SigningKey::from_bytes(&seed);
    let pub_hex: String = key.verifying_key().as_bytes().iter().map(|b| format!("{b:02x}")).collect();
    let seed_hex: String = seed.iter().map(|b| format!("{b:02x}")).collect();
    let path = dir.join(name);
    std::fs::write(&path, format!("{seed_hex}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    (path, pub_hex)
}

#[test]
fn online_backup_during_writes_and_restore_drill_preserves_revocations_and_quarantines_stale_sync() {
    let s = Server::new();
    let bo = s.register("bo");
    let cam = s.register("cam");
    // Enroll a second device for Bo, approve it, then retire it before backup.
    let bo_spare = Client::login_as(s.path(), "bo", PASSWORD, [77; 32]).unwrap();
    bo.enroll(s.path(), &bo_spare);
    bo_spare.changed(s.path(), "lab", json!({"action":"request_device"}));
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"approve","account":"bo","device":bo_spare.session.device().unwrap()}),
    );
    bo.roster(s.path(), Roster::Retire(&bo_spare.fingerprint()), "", PASSWORD).unwrap();

    // Create a thread and freeze it by unsharing Cam after membership_add.
    s.ada.changed(s.path(), "lab", json!({"action":"thread_create","thread":"frozen_t"}));
    s.ada.membership_init(s.path(), "lab", "frozen_t");
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"thread_share","thread":"frozen_t","kind":"account","target":"cam"}),
    );
    s.ada.membership_add(s.path(), "lab", "frozen_t", "cam", &cam);
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"thread_unshare","thread":"frozen_t","kind":"account","target":"cam"}),
    );

    // Revoke Cam's session in org lab AND log Cam's token out separately on a second session.
    let cam_logged_out = Client::login_as(s.path(), "cam", PASSWORD, [88; 32]).unwrap();
    let mut logout_pipe = Pipe::open(s.path());
    let _ = logout_pipe.receive();
    assert_eq!(
        logout_pipe.request(&json!({"op":"logout","token":cam_logged_out.credentials()["token"]}).to_string())["op"],
        "loggedout"
    );
    s.ada.changed(s.path(), "lab", json!({"action":"revoke","account":"cam"}));

    // Commit seq 1 on lab/l before backup.
    queue(&s.ada, "before-backup", b"post-one");
    sync(&s.ada, &s);

    // Take an online backup WHILE concurrent writes happen on lab/a!
    let backup_dir = private_tempdir();
    let backup_path = backup_dir.path().join("snap.db");
    let barrier = std::sync::Barrier::new(2);
    let report = std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            barrier.wait();
            for i in 0..8 {
                let req = s.ada.append_json("lab/a", &format!("w{i}"), b"concurrent-write");
                assert_eq!(s.serve(&format!("{req}\n"))[0]["op"], "stored");
            }
        });
        barrier.wait();
        let rep = ops_json(s.path(), &["backup", backup_path.to_str().unwrap()]);
        writer.join().unwrap();
        rep
    });

    assert_eq!(report["op"], "backup");
    assert_eq!(report["schema"], 7);
    assert_eq!(report["origin"].as_str().unwrap().len(), 32);
    assert!(report["bytes"].as_u64().unwrap() > 0);
    assert_eq!(report["sha256"].as_str().unwrap().len(), 64);
    assert!(report["elapsed_ms"].is_u64());
    // Backup file must be 0600.
    assert_eq!(std::fs::symlink_metadata(&backup_path).unwrap().mode() & 0o777, 0o600);

    // Backup refuses existing destination, symlink destination, and shared parent dir.
    assert!(ops_err(s.path(), &["backup", backup_path.to_str().unwrap()]).contains("already exists"));
    let sym = backup_dir.path().join("link.db");
    symlink(backup_dir.path().join("nonexistent.db"), &sym).unwrap();
    assert!(!ops_err(s.path(), &["backup", sym.to_str().unwrap()]).is_empty());
    let shared_dir = private_tempdir();
    std::fs::set_permissions(shared_dir.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(
        ops_err(s.path(), &["backup", shared_dir.path().join("x.db").to_str().unwrap()]).contains("writable only")
    );

    // Advance the live server AFTER the backup so Ada's local copy moves ahead to seq 2!
    queue(&s.ada, "after-backup", b"post-two");
    sync(&s.ada, &s);
    assert_eq!(read(&s.ada).len(), 3); // 2 events + end

    // Restore drill into a fresh private directory via --into.
    let dr_dir = private_tempdir();
    let restore_rep = ops_json(
        s.path(),
        &["restore", backup_path.to_str().unwrap(), "--into", dr_dir.path().to_str().unwrap()],
    );
    assert_eq!(restore_rep["op"], "restore");
    assert_eq!(restore_rep["origin"], report["origin"]);
    assert_eq!(restore_rep["schema"], 7);
    assert!(restore_rep["bytes"].as_u64().unwrap() > 0);
    assert!(restore_rep["elapsed_ms"].is_u64());
    let restored_db = Connection::open(dr_dir.path().join("mallee/relay/relay.db")).unwrap();
    assert_eq!(restored_db.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0)).unwrap(), "wal");
    assert_eq!(restored_db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    drop(restored_db);

    // 1. Logged-out session stays revoked on restored server.
    let mut lo_pipe = Pipe::open(dr_dir.path());
    assert!(cam_logged_out.session.resume(&mut lo_pipe.output, lo_pipe.child.stdin.as_mut().unwrap()).is_err());
    // 2. Org-revoked session stays revoked in lab on restored server.
    assert_eq!(cam.manage(dr_dir.path(), "lab", json!({"action":"thread_list"}))["op"], "forbidden");
    // 3. Retired device stays retired (cannot resume OR re-login) on restored server.
    assert!(Client::login_as(dr_dir.path(), "bo", PASSWORD, [77; 32]).is_err());
    // 4. Frozen thread stays frozen on restored server.
    let frozen_req = s.ada.append_json("lab/frozen_t", "blocked-append", b"nope");
    assert_eq!(s.ada.pipe(dr_dir.path()).request(&frozen_req)["op"], "forbidden");

    // 5. Stale restored server (at seq 1) triggers client quarantine when Ada (at seq 2) syncs against it!
    let mut dr_pipe = Pipe::open(dr_dir.path());
    let err = s
        .ada
        .session
        .sync(s.ada.root(), "lab/l", &mut dr_pipe.output, dr_pipe.child.stdin.as_mut().unwrap())
        .unwrap_err();
    assert!(matches!(err, SyncError::Other(ref m) if m.contains("quarantined")), "{err:?}");
    // Once quarantined, further queuing and syncing are blocked even against the original server.
    assert!(s.ada.queue("post-quarantine", b"blocked").unwrap_err().contains("quarantined"));
    assert!(matches!(try_sync(&s.ada, &s).unwrap_err(), SyncError::Other(ref m) if m.contains("quarantined")));

    // Restore refuses non-empty target, symlink target, symlink source, bad schema, and corrupt SQLite file.
    assert!(ops_err(s.path(), &["restore", backup_path.to_str().unwrap(), "--into", dr_dir.path().to_str().unwrap()]).contains("not empty"));
    let sym_target = backup_dir.path().join("sym-dr");
    let empty_fresh = private_tempdir();
    symlink(empty_fresh.path(), &sym_target).unwrap();
    assert!(!ops_err(s.path(), &["restore", backup_path.to_str().unwrap(), "--into", sym_target.to_str().unwrap()]).is_empty());

    let corrupt = backup_dir.path().join("corrupt.db");
    std::fs::write(&corrupt, b"not a sqlite database at all").unwrap();
    assert!(!ops_err(s.path(), &["restore", corrupt.to_str().unwrap(), "--into", empty_fresh.path().to_str().unwrap()]).is_empty());
    assert!(std::fs::read_dir(empty_fresh.path()).unwrap().next().is_none());

    let bad_schema = backup_dir.path().join("bad-schema.db");
    std::fs::copy(&backup_path, &bad_schema).unwrap();
    Connection::open(&bad_schema).unwrap().pragma_update(None, "user_version", 99).unwrap();
    assert!(ops_err(s.path(), &["restore", bad_schema.to_str().unwrap(), "--into", empty_fresh.path().to_str().unwrap()]).contains("schema"));
    assert!(std::fs::read_dir(empty_fresh.path()).unwrap().next().is_none());

    // Restore into current active root works when fresh, and refuses once populated.
    let fresh_root = private_tempdir();
    let into_current = ops_json(fresh_root.path(), &["restore", backup_path.to_str().unwrap()]);
    assert_eq!(into_current["origin"], report["origin"]);
    assert!(ops_err(fresh_root.path(), &["restore", backup_path.to_str().unwrap()]).contains("not empty"));
}

#[test]
fn cross_org_isolation_export_tombstones_and_disk_wal_scrub() {
    let s = Server::new();
    let bo = s.register("bo");
    let carol = Server::signup(s.path(), "carol");

    // Org A = "lab" (ada, bo); create group + thread + post.
    s.ada.changed(s.path(), "lab", json!({"action":"group_create","group":"alpha_grp"}));
    s.ada.changed(s.path(), "lab", json!({"action":"group_add","group":"alpha_grp","account":"bo"}));
    s.ada.changed(s.path(), "lab", json!({"action":"thread_create","thread":"scrub_secret_t"}));
    s.ada.membership_init(s.path(), "lab", "scrub_secret_t");
    let secret_event_id = "EV_SCRUB_MARKER_991188";
    s.ada.session.queue(s.ada.root(), "lab/scrub_secret_t", secret_event_id, &b"sensitive-payload-alpha"[..]).unwrap();
    let mut p = Pipe::open(s.path());
    s.ada.session.sync(s.ada.root(), "lab/scrub_secret_t", &mut p.output, p.child.stdin.as_mut().unwrap()).unwrap();
    // Capture exact ciphertext fragment from relay.db to verify disk/WAL scrub later.
    let raw_cipher: Vec<u8> = s
        .db()
        .query_row("SELECT body FROM thread_events WHERE log='lab/scrub_secret_t' AND id=?1", [secret_event_id], |r| {
            r.get(0)
        })
        .unwrap();
    let env_json: Value = serde_json::from_slice(&raw_cipher).unwrap();
    let ct_needle = env_json["ciphertext"].as_str().unwrap().to_owned();
    assert!(ct_needle.len() >= 16);

    // Org B = "beta_org" (carol only); create group + thread + post.
    carol.changed(s.path(), "beta_org", json!({"action":"create"}));
    carol.changed(s.path(), "beta_org", json!({"action":"group_create","group":"beta_only_grp"}));
    carol.changed(s.path(), "beta_org", json!({"action":"thread_create","thread":"beta_only_thr"}));
    carol.membership_init(s.path(), "beta_org", "beta_only_thr");
    carol.session.queue(carol.root(), "beta_org/beta_only_thr", "BETA_EV_7744", &b"beta-payload"[..]).unwrap();
    let mut cp = Pipe::open(s.path());
    carol.session.sync(carol.root(), "beta_org/beta_only_thr", &mut cp.output, cp.child.stdin.as_mut().unwrap()).unwrap();

    // 1. Export org A ("lab") twice and verify deterministic output, 0600 mode, zero secrets, and zero org B leakage.
    let out_dir = private_tempdir();
    let exp1 = out_dir.path().join("lab1.json");
    let exp2 = out_dir.path().join("lab2.json");
    let r1 = ops_json(s.path(), &["export", "lab", exp1.to_str().unwrap()]);
    let r2 = ops_json(s.path(), &["export", "lab", exp2.to_str().unwrap()]);
    assert_eq!(r1["sha256"], r2["sha256"]);
    assert_eq!(std::fs::read(&exp1).unwrap(), std::fs::read(&exp2).unwrap());
    assert_eq!(std::fs::symlink_metadata(&exp1).unwrap().mode() & 0o777, 0o600);

    let exp_text = std::fs::read_to_string(&exp1).unwrap();
    // Zero org B leakage.
    for forbidden in ["beta_org", "beta_only_grp", "beta_only_thr", "BETA_EV_7744", "carol"] {
        assert!(!exp_text.contains(forbidden), "found cross-org token {forbidden:?} in org A export");
    }
    // Zero password hashes, session tokens/digests, or recovery kit verifiers.
    assert!(!exp_text.contains("$argon2"));
    assert!(!exp_text.contains("password_hash"));
    assert!(!exp_text.contains(&s.ada.kit));
    assert!(!exp_text.contains(s.ada.credentials()["token"].as_str().unwrap()));
    let ada_backup_verifier: String = s
        .db()
        .query_row(
            "SELECT json_extract(entry,'$.change.action.backup') FROM roster_events WHERE json_extract(entry,'$.change.action.backup') IS NOT NULL LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!exp_text.contains(&ada_backup_verifier));

    // 2. Delete thread lab/scrub_secret_t -> disk & WAL scrub + permanent tombstone blocking reuse.
    let del_t = ops_json(s.path(), &["delete", "thread", "lab/scrub_secret_t", "--confirm", "lab/scrub_secret_t"]);
    assert_eq!(del_t["tombstoned"], true);
    assert_eq!(del_t["scrubbed"], true);

    let db_bytes = std::fs::read(s.path().join("mallee/relay/relay.db")).unwrap();
    let wal_path = s.path().join("mallee/relay/relay.db-wal");
    let wal_bytes = if wal_path.exists() { std::fs::read(&wal_path).unwrap() } else { Vec::new() };
    assert_eq!(wal_bytes.len(), 0, "WAL must be truncated after delete scrub");
    for needle in [secret_event_id, "scrub_secret_t", ct_needle.as_str()] {
        assert!(
            !db_bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
            "deleted thread artifact {needle:?} remained in relay.db"
        );
        assert!(
            !wal_bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
            "deleted thread artifact {needle:?} remained in relay.db-wal"
        );
    }
    // Deleted thread name cannot be reused!
    assert_eq!(s.ada.manage(s.path(), "lab", json!({"action":"thread_create","thread":"scrub_secret_t"}))["op"], "forbidden");
    // Sibling thread lab/l still works.
    queue(&s.ada, "sibling-ok", b"still-alive");
    sync(&s.ada, &s);

    // 3. Delete org "lab" -> revokes org-only sessions (ada & bo), leaves beta_org & carol intact, blocks reuse!
    let del_org = ops_json(s.path(), &["delete", "org", "lab", "--confirm", "lab"]);
    assert_eq!(del_org["tombstoned"], true);
    // Bo (only in lab) had session revoked.
    let mut bo_pipe = Pipe::open(s.path());
    assert!(bo.session.resume(&mut bo_pipe.output, bo_pipe.child.stdin.as_mut().unwrap()).is_err());
    // Org "lab" cannot be recreated even after Ada logs back in.
    let ada_fresh = Client::login_as(s.path(), "ada", PASSWORD, s.ada.seed).unwrap();
    assert_eq!(ada_fresh.manage(s.path(), "lab", json!({"action":"create"}))["op"], "conflict");
    // Org B ("beta_org") and Carol's live session are completely untouched!
    carol.session.queue(carol.root(), "beta_org/beta_only_thr", "BETA_AFTER_DEL", &b"still-working"[..]).unwrap();
    let mut cp2 = Pipe::open(s.path());
    carol.session.sync(carol.root(), "beta_org/beta_only_thr", &mut cp2.output, cp2.child.stdin.as_mut().unwrap()).unwrap();
    let mut beta_out = Vec::new();
    carol.session.read(carol.root(), "beta_org/beta_only_thr", &mut beta_out).unwrap();
    let beta_text = String::from_utf8(beta_out).unwrap();
    assert!(beta_text.contains("BETA_EV_7744") && beta_text.contains("BETA_AFTER_DEL"));

    // 4. Delete account "bo" -> revokes sessions and permanently blocks signup reuse of "bo".
    let del_acc = ops_json(s.path(), &["delete", "account", "bo", "--confirm", "bo"]);
    assert_eq!(del_acc["tombstoned"], true);
    let reuse_signup = run(s.path(), &["signup", "bo", "--password-stdin"], PASSWORD.as_bytes());
    assert!(!reuse_signup.status.success());
}

#[test]
fn signed_migration_between_two_distinct_origins_succeeds_and_fails_closed_on_tamper_or_conflict() {
    let source = Server::new();
    let bo = source.register("bo");
    source.ada.changed(source.path(), "lab", json!({"action":"group_create","group":"devs"}));
    source.ada.changed(source.path(), "lab", json!({"action":"group_add","group":"devs","account":"bo"}));
    source.ada.changed(
        source.path(),
        "lab",
        json!({"action":"thread_share","thread":"a","kind":"group","target":"devs"}),
    );
    queue(&source.ada, "mig-ev-1", b"encrypted-before-migration");
    sync(&source.ada, &source);

    // Initialize a separate target relay authority (different origin).
    let target = private_tempdir();
    assert!(raw(target.path(), "").is_empty());
    let target_stats = ops_json(target.path(), &["stats"]);
    let source_stats = ops_json(source.path(), &["stats"]);
    let target_origin = target_stats["origin"].as_str().unwrap().to_owned();
    let source_origin = source_stats["origin"].as_str().unwrap().to_owned();
    assert_ne!(source_origin, target_origin);

    let key_dir = private_tempdir();
    let (key_file, signer_pub) = write_key_file(key_dir.path(), "mig.key", [42; 32]);
    let (_, wrong_pub) = write_key_file(key_dir.path(), "other.key", [99; 32]);

    // Refuses exporting to the same origin (must be separate authorities).
    let self_bundle = key_dir.path().join("self.json");
    assert!(
        ops_err(
            source.path(),
            &[
                "migrate",
                "export",
                "lab",
                self_bundle.to_str().unwrap(),
                "--key",
                key_file.to_str().unwrap(),
                "--target-origin",
                &source_origin,
            ],
        )
        .contains("separate relay authorities")
    );

    // Export signed bundle for target_origin.
    let bundle_path = key_dir.path().join("lab-mig.json");
    let exp_rep = ops_json(
        source.path(),
        &[
            "migrate",
            "export",
            "lab",
            bundle_path.to_str().unwrap(),
            "--key",
            key_file.to_str().unwrap(),
            "--target-origin",
            &target_origin,
        ],
    );
    assert_eq!(exp_rep["source_origin"], source_origin);
    assert_eq!(exp_rep["target_origin"], target_origin);
    assert_eq!(exp_rep["signer_pubkey"], signer_pub);
    assert_eq!(std::fs::symlink_metadata(&bundle_path).unwrap().mode() & 0o777, 0o600);

    // Verify succeeds with right signer and fails with wrong signer.
    let ver_rep = ops_json(target.path(), &["migrate", "verify", bundle_path.to_str().unwrap(), "--signer", &signer_pub]);
    assert_eq!(ver_rep["verified"], true);
    assert!(!ops_err(target.path(), &["migrate", "verify", bundle_path.to_str().unwrap(), "--signer", &wrong_pub]).is_empty());

    // Tampered bundle fails both verify and import!
    let mut tampered: Value = serde_json::from_slice(&std::fs::read(&bundle_path).unwrap()).unwrap();
    tampered["bundle"]["thread_events"][0]["id"] = json!("tampered-id");
    let tampered_path = key_dir.path().join("tampered.json");
    std::fs::write(&tampered_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    assert!(ops_err(target.path(), &["migrate", "verify", tampered_path.to_str().unwrap(), "--signer", &signer_pub]).contains("digest"));
    assert!(ops_err(target.path(), &["migrate", "import", tampered_path.to_str().unwrap(), "--signer", &signer_pub]).contains("digest"));

    // Wrong target_origin fails closed on a third relay!
    let third = private_tempdir();
    assert!(raw(third.path(), "").is_empty());
    assert!(
        ops_err(third.path(), &["migrate", "import", bundle_path.to_str().unwrap(), "--signer", &signer_pub])
            .contains("target_origin")
    );

    // Import into the matching target relay succeeds!
    let imp_rep = ops_json(target.path(), &["migrate", "import", bundle_path.to_str().unwrap(), "--signer", &signer_pub]);
    assert_eq!(imp_rep["org"], "lab");
    assert_eq!(imp_rep["accounts"], 2);
    assert_eq!(imp_rep["groups"], 1);
    assert_eq!(imp_rep["threads"], 4);
    assert_eq!(imp_rep["events"], 1);

    // Target DB has the org/threads/events/audit, ZERO sessions, and locked "!migrated" accounts that refuse login!
    let tdb = Connection::open(target.path().join("mallee/relay/relay.db")).unwrap();
    assert_eq!(tdb.query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(tdb.query_row("SELECT count(*) FROM thread_events WHERE log='lab/l'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert!(tdb.query_row("SELECT count(*) FROM audit WHERE org='lab'", [], |r| r.get::<_, i64>(0)).unwrap() > 0);
    let pw: String = tdb.query_row("SELECT password_hash FROM accounts WHERE name='ada'", [], |r| r.get(0)).unwrap();
    assert_eq!(pw, "!migrated");
    assert!(Client::login_as(target.path(), "ada", PASSWORD, source.ada.seed).is_err());

    // Re-importing the same bundle fails closed (duplicate org/accounts).
    assert!(
        ops_err(target.path(), &["migrate", "import", bundle_path.to_str().unwrap(), "--signer", &signer_pub])
            .contains("already exists")
    );

    // Conflicting account name on a fresh target also fails closed without partial writes!
    let conflict_target = private_tempdir();
    assert!(raw(conflict_target.path(), "").is_empty());
    let conflict_origin = ops_json(conflict_target.path(), &["stats"])["origin"].as_str().unwrap().to_owned();
    let _existing_ada = Server::signup(conflict_target.path(), "ada");
    let conflict_bundle = key_dir.path().join("conflict.json");
    ops_json(
        source.path(),
        &[
            "migrate",
            "export",
            "lab",
            conflict_bundle.to_str().unwrap(),
            "--key",
            key_file.to_str().unwrap(),
            "--target-origin",
            &conflict_origin,
        ],
    );
    assert!(
        ops_err(conflict_target.path(), &["migrate", "import", conflict_bundle.to_str().unwrap(), "--signer", &signer_pub])
            .contains("already exists")
    );
    let cdb = Connection::open(conflict_target.path().join("mallee/relay/relay.db")).unwrap();
    assert_eq!(cdb.query_row("SELECT count(*) FROM organizations WHERE name='lab'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    let _ = bo;
}

#[test]
fn stats_reports_accurate_counts_and_malformed_args_fail_before_touching_disk() {
    // Malformed args on an empty temp dir must fail WITHOUT creating mallee/.
    let empty = private_tempdir();
    for bad_args in [
        &["stats", "extra"][..],
        &["backup"],
        &["restore"],
        &["restore", "a.db", "--into"],
        &["export", "BadOrg", "/tmp/x.json"],
        &["delete", "org", "lab"],
        &["delete", "org", "lab", "--confirm", "wrong"],
        &["delete", "thread", "badlog", "--confirm", "badlog"],
        &["migrate", "export", "lab", "/tmp/b.json"],
        &["migrate", "verify", "/tmp/b.json", "--signer", "not-hex"],
        &["migrate", "import", "/tmp/b.json", "--signer", "short"],
        &["unknown"],
    ] {
        let err = ops_err(empty.path(), bad_args);
        assert!(!err.is_empty());
        assert!(!empty.path().join("mallee").exists(), "args {bad_args:?} touched disk");
    }
    // Stats on nonexistent server store fails closed without creating a store.
    assert!(!ops_err(empty.path(), &["stats"]).is_empty());
    assert!(!empty.path().join("mallee").exists());

    // Stats on a live server reports exact counts and sizes.
    let s = Server::new();
    let _bo = s.register("bo");
    s.ada.changed(s.path(), "lab", json!({"action":"group_create","group":"ops"}));
    queue(&s.ada, "st1", b"hello");
    queue(&s.ada, "st2", b"world");
    sync(&s.ada, &s);

    let st = ops_json(s.path(), &["stats"]);
    assert_eq!(st["schema"], 7);
    assert_eq!(st["origin"].as_str().unwrap().len(), 32);
    assert_eq!(st["accounts"], 2);
    assert_eq!(st["orgs"], 1);
    assert_eq!(st["groups"], 1);
    assert_eq!(st["threads"], 4);
    assert_eq!(st["events"], 2);
    assert_eq!(st["active_sessions"], 2);
    let actual_db = std::fs::metadata(s.path().join("mallee/relay/relay.db")).unwrap().len();
    assert_eq!(st["db_bytes"], actual_db);
    assert!(st["wal_bytes"].is_u64());
}
