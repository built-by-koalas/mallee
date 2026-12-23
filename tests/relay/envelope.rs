use super::*;
use mallee::relay::client::SyncError;
use rusqlite::Connection;

fn copy_path(data: &Client) -> std::path::PathBuf {
    let key = data.credentials();
    let origin = key["origin"].as_str().unwrap();
    let account = key["user"]["account"].as_str().unwrap();
    data.root().join(format!("relay/client-{origin}-{account}-{}.db", data.session.device().unwrap()))
}

fn scan_dir_for_plaintext(dir: &Path, markers: &[&str]) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            for marker in markers {
                assert!(
                    !bytes.windows(marker.len()).any(|w| w == marker.as_bytes()),
                    "found raw plaintext {marker:?} in {}",
                    path.display()
                );
                let b64 = STANDARD.encode(marker.as_bytes());
                assert!(
                    !bytes.windows(b64.len()).any(|w| w == b64.as_bytes()),
                    "found base64 plaintext {marker:?} in {}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn zero_seeded_plaintext_reaches_server_or_client_databases_wal_or_errors() {
    let s = Server::new();
    let m1 = "SEEDED_COMMITTED_SECRET_ALPHA_918273";
    let m2 = "SEEDED_OFFLINE_DRAFT_BETA_645382";
    let m3 = "SEEDED_RESEALED_DRAFT_GAMMA_552211";
    let id1 = s.ada.session.post(s.ada.root(), "lab/l", m1.as_bytes()).unwrap();
    assert_eq!(id1.len(), 32);
    assert!(id1.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    sync(&s.ada, &s);
    // Queue an offline draft at epoch 1, then add Bo (epoch 2), confirm (re-seals draft in memory), and queue a fresh draft at epoch 2.
    queue(&s.ada, "held", m3.as_bytes());
    let bo = s.register("bo");
    let err = try_sync(&s.ada, &s).unwrap_err();
    let msg = format!("{err:?}");
    for m in [m1, m2, m3] {
        assert!(!msg.contains(m));
    }
    s.ada.membership(s.path(), Membership::Confirm { org: "lab", thread: "l", reviewed: None }).unwrap();
    let id2 = s.ada.session.post(s.ada.root(), "lab/l", m2.as_bytes()).unwrap();
    assert_ne!(id1, id2);
    // Scan BOTH server and client directories (SQLite DB + WAL + SHM) BEFORE syncing id2 (while held+id2 sit in thread_outbox).
    scan_dir_for_plaintext(&s.path().join("mallee/relay"), &[m1, m2, m3]);
    scan_dir_for_plaintext(&s.ada.root().join("relay"), &[m1, m2, m3]);
    sync(&s.ada, &s);
    sync(&bo, &s);
    scan_dir_for_plaintext(&s.path().join("mallee/relay"), &[m1, m2, m3]);
    scan_dir_for_plaintext(&s.ada.root().join("relay"), &[m1, m2, m3]);
    scan_dir_for_plaintext(&bo.root().join("relay"), &[m1, m2, m3]);
    // Ada decrypts all three; Bo sees m1 locked (pre-join epoch 1) and decrypts m3 and m2 cleanly!
    let ada_rows = read(&s.ada);
    assert_eq!(ada_rows[0]["body"], STANDARD.encode(m1));
    assert_eq!(ada_rows[1]["body"], STANDARD.encode(m3));
    assert_eq!(ada_rows[2]["body"], STANDARD.encode(m2));
    let bo_rows = read(&bo);
    assert_eq!(bo_rows[0]["locked"], true);
    assert!(bo_rows[0].get("body").is_none());
    assert_eq!(bo_rows[0]["epoch"], 1);
    assert_eq!(bo_rows[1]["body"], STANDARD.encode(m3));
    assert_eq!(bo_rows[2]["body"], STANDARD.encode(m2));
}

#[test]
fn tampering_spoofing_and_raw_plaintext_are_rejected_by_server_and_clients() {
    let s = Server::new();
    let bo = s.register("bo");
    // 1. Server refuses unencrypted raw bytes on Append.
    assert_eq!(
        s.pipe().request(r#"{"op":"append","log":"lab/l","id":"raw","body":"AA==","epoch":2}"#)["op"],
        "invalid"
    );
    // 2. Server refuses valid envelope sealed by Ada when submitted by Bo (author/device mismatch).
    let (ep, ada_body) = s.ada.seal("lab/l", "spoof", b"from-ada");
    let spoof_req = json!({"op":"append","log":"lab/l","id":"spoof","body":ada_body,"epoch":ep}).to_string();
    assert_eq!(bo.pipe(s.path()).request(&spoof_req)["op"], "invalid");
    // 3. Server refuses envelope with tampered ciphertext byte or wrong ID.
    let mut env: Value = serde_json::from_slice(&STANDARD.decode(&ada_body).unwrap()).unwrap();
    let wrong_id = json!({"op":"append","log":"lab/l","id":"other-id","body":ada_body,"epoch":ep}).to_string();
    assert_eq!(s.pipe().request(&wrong_id)["op"], "invalid");
    let orig_ct = env["ciphertext"].as_str().unwrap().to_owned();
    let flipped = match orig_ct.strip_prefix('A') {
        Some(rest) => format!("B{rest}"),
        None => format!("A{}", &orig_ct[1..]),
    };
    env["ciphertext"] = json!(flipped);
    let bad_ct = STANDARD.encode(serde_json::to_vec(&env).unwrap());
    let bad_req = json!({"op":"append","log":"lab/l","id":"spoof","body":bad_ct,"epoch":ep}).to_string();
    assert_eq!(s.pipe().request(&bad_req)["op"], "invalid");

    // 4. Client refuses a compromised relay returning tampered ciphertext or wrong-log replay during sync AND offline read!
    assert_eq!(s.pipe().request(&spoof_req)["op"], "stored");
    sync(&bo, &s);
    assert_eq!(read(&bo)[0]["body"], STANDARD.encode("from-ada"));
    // Corrupt stored ciphertext in Bo's local DB -> offline read fails closed!
    let bdb = Connection::open(copy_path(&bo)).unwrap();
    bdb.execute("UPDATE thread_events SET body=?1 WHERE log='lab/l' AND seq=1", [serde_json::to_vec(&env).unwrap()])
        .unwrap();
    assert!(bo.session.read(bo.root(), "lab/l", &mut Vec::new()).is_err());
    // Compromised relay serving tampered ciphertext on sync -> fresh member refuses without storing!
    let cam = s.register("cam");
    s.db().execute("UPDATE thread_events SET body=?1 WHERE log='lab/l' AND seq=1", [serde_json::to_vec(&env).unwrap()])
        .unwrap();
    assert!(try_sync(&cam, &s).is_err());
    assert_eq!(read(&cam), [json!({"op":"end","log":"lab/l","seq":0})]);
}

#[test]
fn removed_member_retains_prior_posts_offline_but_cannot_decrypt_post_removal_epochs() {
    let s = Server::new();
    let bo = s.register("bo");
    queue(&s.ada, "before-removal", b"shared-at-epoch-2");
    sync(&s.ada, &s);
    sync(&bo, &s);
    assert_eq!(read(&bo)[0]["body"], STANDARD.encode("shared-at-epoch-2"));
    // Remove Bo and rotate to epoch 3; Ada posts confidential epoch-3 message.
    s.ada.changed(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"account","target":"bo"}));
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    queue(&s.ada, "after-removal", b"secret-at-epoch-3");
    sync(&s.ada, &s);
    // Bo still reads his cached epoch-2 post offline.
    assert_eq!(read(&bo)[0]["body"], STANDARD.encode("shared-at-epoch-2"));
    // Bo still holds his epoch-2 key and can forge an epoch-2 envelope after removal.
    let (_, bo_old_epoch_b64) = bo.seal("lab/l", "late-inject", b"injected-after-removal");
    // Even if Bo copies epoch 3's raw ciphertext AND epoch 3's membership entry from the server, Bo cannot decrypt it.
    let e3_body: Vec<u8> = s
        .db()
        .query_row("SELECT body FROM thread_events WHERE log='lab/l' AND id='after-removal'", [], |r| r.get(0))
        .unwrap();
    let e3_mem: (String, String) = s
        .db()
        .query_row(
            "SELECT digest, entry FROM thread_membership_events WHERE org='lab' AND thread='l' AND epoch=3",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let bdb = Connection::open(copy_path(&bo)).unwrap();
    bdb.execute(
        "INSERT INTO thread_membership_events(log,epoch,digest,entry) VALUES('lab/l',3,?1,?2)",
        rusqlite::params![e3_mem.0, e3_mem.1],
    )
    .unwrap();
    bdb.execute("UPDATE thread_pin SET epoch=3, digest=?1 WHERE log='lab/l'", [&e3_mem.0]).unwrap();
    bdb.execute(
        "INSERT INTO thread_events(log,seq,id,body,digest) VALUES('lab/l',2,'after-removal',?1,?2)",
        rusqlite::params![e3_body, "0".repeat(64)],
    )
    .unwrap();
    let rows = read(&bo);
    assert_eq!(rows[0]["body"], STANDARD.encode("shared-at-epoch-2"));
    assert_eq!(rows[1]["locked"], true);
    assert!(rows[1].get("body").is_none());

    // Compromised relay injecting removed Bo's epoch-2 envelope AFTER Ada's epoch-3 post is rejected on sync AND read!
    let bo_old_raw = STANDARD.decode(&bo_old_epoch_b64).unwrap();
    s.db()
        .execute(
            "INSERT INTO thread_events(log,seq,id,body,digest) VALUES('lab/l',3,'late-inject',?1,?2)",
            rusqlite::params![bo_old_raw, "2".repeat(64)],
        )
        .unwrap();
    let err = try_sync(&s.ada, &s).unwrap_err();
    assert!(matches!(err, SyncError::Other(ref m) if m.contains("older epoch")), "{err:?}");
    let adb = Connection::open(copy_path(&s.ada)).unwrap();
    adb.execute(
        "INSERT INTO thread_events(log,seq,id,body,digest) VALUES('lab/l',3,'late-inject',?1,?2)",
        rusqlite::params![bo_old_raw, "2".repeat(64)],
    )
    .unwrap();
    assert!(s.ada.session.read(s.ada.root(), "lab/l", &mut Vec::new()).unwrap_err().contains("non-monotonic epoch"));
}

#[test]
fn signed_checkpoints_detect_split_views_and_quarantine_stale_restores() {
    let s = Server::new();
    let bo = s.register("bo");
    queue(&s.ada, "m1", b"hello");
    sync(&s.ada, &s);
    sync(&bo, &s);
    let ada_cp = s.ada.session.checkpoint(s.ada.root(), "lab/l").unwrap();
    let bo_cp = bo.session.checkpoint(bo.root(), "lab/l").unwrap();
    let ada_json = serde_json::to_vec(&ada_cp).unwrap();
    let bo_json = serde_json::to_vec(&bo_cp).unwrap();
    assert!(bo.session.verify_checkpoint(bo.root(), "lab/l", &ada_json[..]).unwrap().contains("match"));
    assert!(s.ada.session.verify_checkpoint(s.ada.root(), "lab/l", &bo_json[..]).unwrap().contains("match"));

    // Outsider's forged checkpoint is rejected without quarantining Ada.
    let outsider = Server::signup(s.path(), "eve");
    let mut bad_cp = bo_cp.clone();
    bad_cp.signature = "0".repeat(86);
    assert!(s.ada.session.verify_checkpoint(s.ada.root(), "lab/l", &serde_json::to_vec(&bad_cp).unwrap()[..]).is_err());
    let _ = outsider;
    // Ada is NOT quarantined by a bad/untrusted signature.
    assert!(s.ada.session.checkpoint(s.ada.root(), "lab/l").is_ok());

    // Simulate split view: snapshot relay at seq 1, Bo appends "fork-bo" on snapshot while Ada appends "fork-ada" on original!
    let fork = s.snapshot();
    queue(&s.ada, "fork-ada", b"view-a");
    sync(&s.ada, &s);
    let bo_fork = Client::login_as(fork.path(), "bo", PASSWORD, bo.seed).unwrap();
    // Sync bo_fork on the forked relay so it gets seq 1, then post seq 2 on the forked relay.
    let mut p = Pipe::open(fork.path());
    bo_fork.session.sync(bo_fork.root(), "lab/l", &mut p.output, p.child.stdin.as_mut().unwrap()).unwrap();
    queue(&bo_fork, "fork-bo", b"view-b");
    let mut p2 = Pipe::open(fork.path());
    bo_fork.session.sync(bo_fork.root(), "lab/l", &mut p2.output, p2.child.stdin.as_mut().unwrap()).unwrap();
    let forked_cp = serde_json::to_vec(&bo_fork.session.checkpoint(bo_fork.root(), "lab/l").unwrap()).unwrap();

    // Ada compares Bo's signed checkpoint -> detects split view and QUARANTINES lab/l!
    let err = s.ada.session.verify_checkpoint(s.ada.root(), "lab/l", &forked_cp[..]).unwrap_err();
    assert!(err.contains("split view") && err.contains("quarantined"), "{err}");
    assert!(s.ada.queue("blocked", b"nope").unwrap_err().contains("quarantined"));
    let sync_err = try_sync(&s.ada, &s).unwrap_err();
    assert!(matches!(sync_err, SyncError::Other(ref m) if m.contains("quarantined")), "{sync_err:?}");
}

#[test]
fn schema_6_upgrade_archives_plaintext_thread_data_without_silent_conversion() {
    let s = Server::new();
    let sdb = s.db();
    // Insert synthetic plaintext directly and downgrade server + client to Schema 6 shape.
    sdb.execute(
        "INSERT INTO thread_events(log,seq,id,body,digest) VALUES('lab/l',1,'legacy',?1,?2)",
        rusqlite::params![b"old-plaintext".as_slice(), "1".repeat(64)],
    )
    .unwrap();
    sdb.execute_batch("DROP TABLE presence; PRAGMA user_version=6;").unwrap();

    let cdb = Connection::open(copy_path(&s.ada)).unwrap();
    cdb.execute_batch(
        "DROP TABLE thread_membership_events;
         ALTER TABLE thread_pin DROP COLUMN quarantined;
         INSERT INTO thread_events(log,seq,id,body,digest) VALUES('lab/l',1,'legacy',X'6f6c64', '1111111111111111111111111111111111111111111111111111111111111111');
         INSERT INTO thread_outbox(log,id,body,epoch) VALUES('lab/l','old-draft',X'6472616674',1);
         PRAGMA user_version=6;",
    )
    .unwrap();
    // Opening on the current schema archives both plaintext tables without importing or sending old drafts.
    assert_eq!(read(&s.ada), [json!({"op":"end","log":"lab/l","seq":0})]);
    assert_eq!(cdb.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 8);
    assert_eq!(
        cdb.query_row("SELECT id FROM plaintext_thread_outbox", [], |r| r.get::<_, String>(0)).unwrap(),
        "old-draft"
    );
    sync(&s.ada, &s);
    assert_eq!(sdb.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 8);
    assert_eq!(
        sdb.query_row("SELECT body FROM plaintext_thread_events", [], |r| r.get::<_, Vec<u8>>(0)).unwrap(),
        b"old-plaintext"
    );
    assert_eq!(sdb.query_row("SELECT count(*) FROM thread_events", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn locked_store_and_malformed_post_or_checkpoint_commands_fail_closed() {
    let d = tempfile::tempdir().unwrap();
    for args in [
        &["post", "../bad"][..],
        &["queue", "../bad"],
        &["checkpoint", "../bad"],
        &["checkpoint", "verify", "../bad"],
    ] {
        let out = run(d.path(), args, b"");
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(!d.path().join("mallee").exists());
    }
    // Without a keychain session, `post` and `checkpoint` refuse before touching disk.
    for args in [&["post", "lab/l"][..], &["checkpoint", "lab/l"], &["checkpoint", "verify", "lab/l"]] {
        let out = run(d.path(), args, b"");
        assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("keychain"));
        assert!(!d.path().join("mallee").exists());
    }
    // A session without its wrapping key (simulating locked/missing wrap entry) fails closed on read/post/sync/checkpoint.
    let s = Server::new();
    queue(&s.ada, "one", b"confidential");
    sync(&s.ada, &s);
    let mut locked_session: mallee::relay::client::Session = serde_json::from_value(s.ada.credentials()).unwrap();
    let _ = &mut locked_session;
    assert!(locked_session.read(s.ada.root(), "lab/l", &mut Vec::new()).is_err());
    assert!(locked_session.post(s.ada.root(), "lab/l", &b"nope"[..]).is_err());
    assert!(locked_session.checkpoint(s.ada.root(), "lab/l").is_err());
}

#[test]
fn an_old_clients_post_without_an_epoch_or_in_plain_text_is_refused() {
    let s = Server::new();
    for old in [
        json!({"op":"append","log":"lab/l","id":"a","body":"AA=="}),
        json!({"op":"append","log":"lab/l","id":"b","body":STANDARD.encode("plain"),"epoch":1}),
    ] {
        assert_eq!(s.serve(&format!("{old}\n")), [json!({"op":"invalid"})]);
    }
    let events: i64 = s.db().query_row("SELECT count(*) FROM thread_events", [], |r| r.get(0)).unwrap();
    assert_eq!(events, 0);
}
