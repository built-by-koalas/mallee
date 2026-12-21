use super::*;
use mallee::relay::client::SyncError;

const READ: &str = r#"{"op":"read","log":"lab/l","after":0}"#;

fn join_org(s: &Server, manager: &Client, member: &Client, name: &str) {
    manager.changed(s.path(), "lab", json!({"action":"invite","account":name}));
    member.changed(s.path(), "lab", json!({"action":"accept"}));
    manager.changed(
        s.path(),
        "lab",
        json!({"action":"approve","account":name,"device":member.session.device().unwrap()}),
    );
}

#[test]
fn admins_cannot_grant_themselves_thread_access_and_org_grants_alone_never_issue_keys() {
    let s = Server::new();
    let ben = Server::signup(s.path(), "ben");
    join_org(&s, &s.ada, &ben, "ben");
    s.ada.changed(s.path(), "lab", json!({"action":"role","account":"ben","role":"admin"}));
    let mut b = ben.pipe(s.path());
    // Direct self-grant is forbidden.
    assert_eq!(
        b.manage("lab", json!({"action":"thread_share","thread":"l","kind":"account","target":"ben"}))["op"],
        "forbidden"
    );
    // Creating a group, joining it, then sharing a thread he lacks with that group is forbidden.
    ben.changed(s.path(), "lab", json!({"action":"group_create","group":"selfg"}));
    ben.changed(s.path(), "lab", json!({"action":"group_add","group":"selfg","account":"ben"}));
    assert_eq!(
        b.manage("lab", json!({"action":"thread_share","thread":"l","kind":"group","target":"selfg"}))["op"],
        "forbidden"
    );
    // Sharing a thread with an empty group, then adding himself to that group is also forbidden.
    ben.changed(s.path(), "lab", json!({"action":"group_create","group":"granted"}));
    ben.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"group","target":"granted"}));
    assert_eq!(b.manage("lab", json!({"action":"group_add","group":"granted","account":"ben"}))["op"], "forbidden");
    // Even after a DIFFERENT owner grants ben org access, ben STILL cannot read/append or self-enroll into thread keys.
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"account","target":"ben"}));
    assert_eq!(b.request(READ)["op"], "forbidden");
    assert_eq!(b.request(r#"{"op":"append","log":"lab/l","id":"no","body":"AA==","epoch":1}"#)["op"], "forbidden");
    assert!(ben.membership(s.path(), Membership::Init { org: "lab", thread: "l" }).is_err());
    assert!(ben.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).is_err());
    // Audit records ada's grant visibly.
    let audit = s.pipe().manage("lab", json!({"action":"audit"}));
    assert!(audit["items"].as_array().unwrap().iter().any(|e| {
        e["actor"] == "ada"
            && e["change"] == json!({"action":"thread_share","thread":"l","kind":"account","target":"ben"})
    }));
    // Only after current participant ada invites + ben accepts + ada rotates does ben gain access at epoch 2.
    s.ada.membership_add(s.path(), "lab", "l", "ben", &ben);
    assert_eq!(b.request(READ)["op"], "end");
    assert_eq!(b.request(r#"{"op":"append","log":"lab/l","id":"old-ep","body":"AA==","epoch":1}"#)["op"], "forbidden");
    assert_eq!(b.request(r#"{"op":"append","log":"lab/l","id":"ok","body":"AA==","epoch":2}"#)["op"], "stored");
}

#[test]
fn uninitialized_threads_require_creator_anchor_and_invitations_check_fingerprints_and_possession() {
    let s = Server::new();
    let bo = Server::signup(s.path(), "bo");
    join_org(&s, &s.ada, &bo, "bo");
    bo.changed(s.path(), "lab", json!({"action":"thread_create","thread":"notes"}));
    // Uninitialized thread blocks append and read even for the creator.
    assert_eq!(bo.pipe(s.path()).request(r#"{"op":"read","log":"lab/notes","after":0}"#)["op"], "forbidden");
    assert_eq!(
        bo.pipe(s.path()).request(r#"{"op":"append","log":"lab/notes","id":"x","body":"AA==","epoch":1}"#)["op"],
        "forbidden"
    );
    // Ada shares bo's thread with herself (nope - self-grant blocked!) — share with cam instead; cam cannot steal creator Init.
    let cam = Server::signup(s.path(), "cam");
    join_org(&s, &s.ada, &cam, "cam");
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"notes","kind":"account","target":"cam"}));
    assert!(cam.membership(s.path(), Membership::Init { org: "lab", thread: "notes" }).is_err());
    // Creator bo initializes epoch 1.
    bo.membership_init(s.path(), "lab", "notes");
    assert_eq!(bo.pipe(s.path()).request(r#"{"op":"read","log":"lab/notes","after":0}"#)["op"], "end");
    // Wrong target fingerprint fails invite; wrong issuer fingerprint fails accept.
    assert!(
        bo.membership(
            s.path(),
            Membership::Invite { org: "lab", thread: "notes", account: "cam", fingerprint: &"0".repeat(64) }
        )
        .is_err()
    );
    bo.membership(
        s.path(),
        Membership::Invite { org: "lab", thread: "notes", account: "cam", fingerprint: &cam.fingerprint() },
    )
    .unwrap();
    assert!(
        cam.membership(
            s.path(),
            Membership::Accept { org: "lab", thread: "notes", issuer_fingerprint: &"0".repeat(64) }
        )
        .is_err()
    );
    // Expired invitation cannot be accepted.
    s.db().execute("UPDATE thread_invites SET until=unixepoch()", []).unwrap();
    assert!(
        cam.membership(
            s.path(),
            Membership::Accept { org: "lab", thread: "notes", issuer_fingerprint: &bo.fingerprint() }
        )
        .is_err()
    );
    // Fresh invite + tampered HPKE challenge answer fails accept.
    bo.membership(
        s.path(),
        Membership::Invite { org: "lab", thread: "notes", account: "cam", fingerprint: &cam.fingerprint() },
    )
    .unwrap();
    let mut p = cam.pipe(s.path());
    let mut tampered = false;
    struct Edit<'a, F> {
        sink: &'a mut std::process::ChildStdin,
        pending: Vec<u8>,
        edit: F,
    }
    impl<F: FnMut(&mut Value)> Write for Edit<'_, F> {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.pending.extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            let mut frame: Value = serde_json::from_slice(&self.pending).unwrap();
            (self.edit)(&mut frame);
            self.pending.clear();
            writeln!(self.sink, "{frame}")
        }
    }
    let mut writer = Edit {
        sink: p.child.stdin.as_mut().unwrap(),
        pending: vec![],
        edit: |f: &mut Value| {
            if f["cmd"] == "accept" {
                f["answer"] = json!("wrong");
                tampered = true;
            }
        },
    };
    assert!(
        cam.session
            .membership(
                cam.root(),
                Membership::Accept { org: "lab", thread: "notes", issuer_fingerprint: &bo.fingerprint() },
                &mut p.output,
                &mut writer,
                &mut Vec::new()
            )
            .is_err()
    );
    assert!(tampered);
    // Valid accept + rotate succeeds, and single-use invitation cannot be replayed.
    cam.membership(s.path(), Membership::Accept { org: "lab", thread: "notes", issuer_fingerprint: &bo.fingerprint() })
        .unwrap();
    assert!(
        cam.membership(
            s.path(),
            Membership::Accept { org: "lab", thread: "notes", issuer_fingerprint: &bo.fingerprint() }
        )
        .is_err()
    );
    bo.membership(s.path(), Membership::Rotate { org: "lab", thread: "notes" }).unwrap();
    // Cam unwraps epoch 2 key cleanly on list/sync, and epoch 1 has no envelope for cam.
    let list = cam.membership_list(s.path(), "lab", "notes");
    assert_eq!(list.last().unwrap()["epoch"], 2);
    let e1: Value = serde_json::from_str(
        &s.db()
            .query_row(
                "SELECT entry FROM thread_membership_events WHERE org='lab' AND thread='notes' AND epoch=1",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(e1["change"]["envelopes"].as_array().unwrap().len(), 1);
    assert_eq!(e1["change"]["envelopes"][0]["signing"], bo.session.device().unwrap());
}

#[test]
fn removal_freezes_immediately_never_revives_on_regrant_and_rotates_cleanly() {
    let s = Server::new();
    let bo = s.register("bo");
    // Overlapping routes: add bo to group design too.
    s.ada.changed(s.path(), "lab", json!({"action":"group_create","group":"design"}));
    s.ada.changed(s.path(), "lab", json!({"action":"group_add","group":"design","account":"bo"}));
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"group","target":"design"}));
    // Removing only the direct grant preserves access (overlapping group grant remains) and does NOT freeze.
    s.ada.changed(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"account","target":"bo"}));
    assert_eq!(
        s.pipe().request(r#"{"op":"append","log":"lab/l","id":"still-open","body":"AA==","epoch":2}"#)["op"],
        "stored"
    );
    assert_eq!(bo.pipe(s.path()).request(READ)["op"], "event");
    // Removing the last route (group unshare) freezes immediately and severs bo.
    s.ada.changed(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"group","target":"design"}));
    assert_eq!(bo.pipe(s.path()).request(READ)["op"], "forbidden");
    assert_eq!(
        s.pipe().request(r#"{"op":"append","log":"lab/l","id":"frozen","body":"AA==","epoch":2}"#)["op"],
        "forbidden"
    );
    // Surviving member ada can still read pre-freeze history.
    assert_eq!(s.pipe().request(READ)["op"], "event");
    // Re-sharing MUST NOT revive bo or unfreeze the thread!
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"account","target":"bo"}));
    assert_eq!(bo.pipe(s.path()).request(READ)["op"], "forbidden");
    assert_eq!(
        s.pipe().request(r#"{"op":"append","log":"lab/l","id":"still-frozen","body":"AA==","epoch":2}"#)["op"],
        "forbidden"
    );
    // Cannot invite bo before rotating bo out of epoch 2.
    assert!(
        s.ada
            .membership(
                s.path(),
                Membership::Invite { org: "lab", thread: "l", account: "bo", fingerprint: &bo.fingerprint() }
            )
            .is_err()
    );
    // Surviving participant ada rotates to epoch 3 (excluding bo, fresh key wrapped ONLY to ada).
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(
        s.pipe().request(r#"{"op":"append","log":"lab/l","id":"unfrozen","body":"AA==","epoch":3}"#)["op"],
        "stored"
    );
    assert_eq!(bo.pipe(s.path()).request(READ)["op"], "forbidden");
    // Verify epoch 3 key commit differs from epoch 2 and only has ada's envelope.
    let db = s.db();
    let e2: Value = serde_json::from_str(
        &db.query_row(
            "SELECT entry FROM thread_membership_events WHERE org='lab' AND thread='l' AND epoch=2",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap(),
    )
    .unwrap();
    let e3: Value = serde_json::from_str(
        &db.query_row(
            "SELECT entry FROM thread_membership_events WHERE org='lab' AND thread='l' AND epoch=3",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap(),
    )
    .unwrap();
    assert_ne!(e2["change"]["key_commit"], e3["change"]["key_commit"]);
    assert_eq!(e3["change"]["envelopes"].as_array().unwrap().len(), 1);
    assert_eq!(e3["change"]["envelopes"][0]["signing"], s.ada.session.device().unwrap());
}

#[test]
fn expiry_unapprove_retire_replace_and_org_remove_all_freeze_and_last_participant_loss_stays_frozen() {
    // 1. Device expiry immediately blocks writes without any admin command.
    let s = Server::new();
    let bo = s.register("bo");
    let mut b = bo.pipe(s.path());
    s.db()
        .execute("UPDATE device_keys SET expires=unixepoch() WHERE signing=?1", [bo.session.device().unwrap()])
        .unwrap();
    assert_eq!(b.request(READ)["op"], "unauthorized");
    assert_eq!(
        s.pipe().request(r#"{"op":"append","log":"lab/l","id":"after-exp","body":"AA==","epoch":2}"#)["op"],
        "forbidden"
    );
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(
        s.pipe().request(r#"{"op":"append","log":"lab/l","id":"after-rot","body":"AA==","epoch":3}"#)["op"],
        "stored"
    );

    // 2. Org unapprove + immediate re-approve does not revive thread membership.
    let cam = s.register("cam");
    let cam_key = cam.session.device().unwrap();
    s.ada.changed(s.path(), "lab", json!({"action":"unapprove","account":"cam","device":cam_key}));
    assert_eq!(
        s.pipe().request(r#"{"op":"append","log":"lab/l","id":"f1","body":"AA==","epoch":4}"#)["op"],
        "forbidden"
    );
    s.ada.changed(s.path(), "lab", json!({"action":"approve","account":"cam","device":cam_key}));
    assert_eq!(cam.pipe(s.path()).request(READ)["op"], "forbidden");
    assert_eq!(
        s.pipe().request(r#"{"op":"append","log":"lab/l","id":"f2","body":"AA==","epoch":4}"#)["op"],
        "forbidden"
    );
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(s.pipe().request(r#"{"op":"append","log":"lab/l","id":"ok5","body":"AA==","epoch":5}"#)["op"], "stored");

    // 3. Roster retire freezes thread; surviving member rotates out retired device.
    let dan = s.register("dan");
    let dan2 = Client::login(s.path(), "dan");
    dan.enroll(s.path(), &dan2);
    dan2.roster(s.path(), Roster::Retire(&dan.fingerprint()), "", PASSWORD).unwrap();
    assert_eq!(
        s.pipe().request(r#"{"op":"append","log":"lab/l","id":"f3","body":"AA==","epoch":6}"#)["op"],
        "forbidden"
    );
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(s.pipe().request(r#"{"op":"append","log":"lab/l","id":"ok7","body":"AA==","epoch":7}"#)["op"], "stored");

    // 4. Lost-key replacement of the LAST participant leaves the thread permanently frozen.
    let solo = Server::new();
    let co = Server::signup(solo.path(), "co");
    join_org(&solo, &solo.ada, &co, "co");
    solo.ada.changed(solo.path(), "lab", json!({"action":"role","account":"co","role":"owner"}));
    let replacement = Client::login(solo.path(), "ada");
    replacement.roster(solo.path(), Roster::Replace(&solo.ada.fingerprint()), &solo.ada.kit, PASSWORD).unwrap();
    let restored = Client::login_as(solo.path(), "ada", PASSWORD, replacement.seed).unwrap();
    co.changed(
        solo.path(),
        "lab",
        json!({"action":"approve","account":"ada","device":restored.session.device().unwrap()}),
    );
    // Ada was the sole participant in lab/l and lost her key: thread stays permanently frozen; neither restored nor co can bootstrap a new reader.
    assert_eq!(restored.pipe(solo.path()).request(READ)["op"], "forbidden");
    assert!(restored.membership(solo.path(), Membership::Rotate { org: "lab", thread: "l" }).is_err());
    assert!(restored.membership(solo.path(), Membership::Init { org: "lab", thread: "l" }).is_err());
    assert!(co.membership(solo.path(), Membership::Rotate { org: "lab", thread: "l" }).is_err());
}

#[test]
fn held_drafts_require_explicit_confirmation_after_audience_change_and_pin_rejects_rollback() {
    let s = Server::new();
    // Queue a draft at epoch 1.
    queue(&s.ada, "held", b"wait-for-review");
    // Add bo -> advances thread to epoch 2.
    let bo = s.register("bo");
    queue(&bo, "peer", b"from-bo");
    sync(&bo, &s);
    // Ada's sync catches up bo's post but MUST stop before sending her epoch-1 draft!
    let err = try_sync(&s.ada, &s).unwrap_err();
    assert!(matches!(err, SyncError::Other(ref m) if m.contains("audience changed")), "{err:?}");
    let rows = read(&s.ada);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["id"], "peer");
    assert_eq!(
        s.db().query_row("SELECT count(*) FROM thread_events WHERE log='lab/l'", [], |r| r.get::<_, i64>(0)).unwrap(),
        1
    );
    // Explicit confirmation allows sending the draft at epoch 2.
    s.ada.membership(s.path(), Membership::Confirm { org: "lab", thread: "l" }).unwrap();
    sync(&s.ada, &s);
    assert_eq!(read(&s.ada)[1]["id"], "held");
    // Truncating thread_membership_events to epoch 1 triggers client rollback refusal!
    let db = s.db();
    db.execute("DELETE FROM thread_membership_events WHERE org='lab' AND thread='l' AND epoch=2", []).unwrap();
    let rollback = try_sync(&s.ada, &s).unwrap_err();
    assert!(matches!(rollback, SyncError::Other(ref m) if m.contains("rolled back or diverged")), "{rollback:?}");
}

#[test]
fn schema_5_upgrade_archives_unsigned_thread_data_without_silent_conversion() {
    let s = Server::new();
    queue(&s.ada, "one", b"old-event");
    sync(&s.ada, &s);
    queue(&s.ada, "two", b"old-draft");
    // Downgrade server and client databases to schema 5 shape.
    let sdb = s.db();
    sdb.execute_batch(
        "DROP VIEW eligible_thread_devices; DROP TABLE thread_invites; DROP TABLE thread_members; DROP TABLE thread_membership_events;
         ALTER TABLE threads DROP COLUMN frozen; ALTER TABLE threads DROP COLUMN creator;
         PRAGMA user_version=5;",
    )
    .unwrap();
    let key = s.ada.credentials();
    let cpath = s.ada.root().join(format!(
        "relay/client-{}-{}-{}.db",
        key["origin"].as_str().unwrap(),
        key["user"]["account"].as_str().unwrap(),
        s.ada.session.device().unwrap()
    ));
    let cdb = rusqlite::Connection::open(&cpath).unwrap();
    cdb.execute_batch(
        "DROP TABLE thread_pin;
         ALTER TABLE thread_outbox RENAME TO old_o;
         CREATE TABLE thread_outbox(ticket INTEGER PRIMARY KEY, log TEXT NOT NULL, id TEXT NOT NULL, body BLOB NOT NULL, UNIQUE(log, id));
         INSERT INTO thread_outbox SELECT ticket, log, id, body FROM old_o;
         DROP TABLE old_o;
         CREATE INDEX outbox_fifo ON thread_outbox(log, ticket);
         PRAGMA user_version=5;",
    )
    .unwrap();
    // Opening on schema 6 archives old unsigned events & drafts and blocks access until membership init.
    assert_eq!(read(&s.ada), [json!({"op":"end","log":"lab/l","seq":0})]);
    assert_eq!(cdb.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 6);
    assert_eq!(
        cdb.query_row("SELECT body FROM unsigned_thread_events", [], |r| r.get::<_, Vec<u8>>(0)).unwrap(),
        b"old-event"
    );
    assert_eq!(
        cdb.query_row("SELECT body FROM unsigned_thread_outbox", [], |r| r.get::<_, Vec<u8>>(0)).unwrap(),
        b"old-draft"
    );
    assert_eq!(s.pipe().request(READ)["op"], "forbidden");
    assert_eq!(sdb.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 6);
    assert_eq!(
        sdb.query_row("SELECT body FROM unsigned_thread_events", [], |r| r.get::<_, Vec<u8>>(0)).unwrap(),
        b"old-event"
    );
    // Initializing membership on the upgraded thread starts cleanly at seq 1 with zero silent draft replay.
    s.ada.membership_init(s.path(), "lab", "l");
    sync(&s.ada, &s);
    assert_eq!(read(&s.ada), [json!({"op":"end","log":"lab/l","seq":0})]);
    assert_eq!(sdb.query_row("SELECT count(*) FROM thread_events", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn concurrent_removal_and_append_never_allows_writes_after_removal_commits() {
    let s = Server::new();
    let bo = s.register("bo");
    let barrier = std::sync::Barrier::new(2);
    let mut b = bo.pipe(s.path());
    let mut a = s.pipe();
    std::thread::scope(|scope| {
        let remover = scope.spawn(|| {
            barrier.wait();
            assert_eq!(
                a.manage("lab", json!({"action":"thread_unshare","thread":"l","kind":"account","target":"bo"}))["op"],
                "changed"
            );
        });
        barrier.wait();
        for i in 0..8 {
            let _ = b.request(
                &json!({"op":"append","log":"lab/l","id":format!("r{i}"),"body":"AA==","epoch":2}).to_string(),
            );
        }
        remover.join().unwrap();
    });
    // After removal committed, neither bo nor ada can append at epoch 2 until rotation.
    assert_eq!(b.request(r#"{"op":"append","log":"lab/l","id":"after-b","body":"AA==","epoch":2}"#)["op"], "forbidden");
    assert_eq!(a.request(r#"{"op":"append","log":"lab/l","id":"after-a","body":"AA==","epoch":2}"#)["op"], "forbidden");
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(a.request(r#"{"op":"append","log":"lab/l","id":"after-rot","body":"AA==","epoch":3}"#)["op"], "stored");
}

#[test]
fn second_device_of_same_account_needs_explicit_invitation_and_survives_retiring_first_device() {
    let s = Server::new();
    let second = Client::login(s.path(), "ada");
    s.ada.enroll(s.path(), &second);
    second.changed(s.path(), "lab", json!({"action":"request_device"}));
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"approve","account":"ada","device":second.session.device().unwrap()}),
    );
    // Even though second belongs to ada (thread creator) and is org-approved, it is NOT in signed thread membership yet.
    assert_eq!(second.pipe(s.path()).request(READ)["op"], "forbidden");
    s.ada.membership_add(s.path(), "lab", "l", "ada", &second);
    assert_eq!(second.pipe(s.path()).request(READ)["op"], "end");
    // Retiring the original device freezes the thread; second device survives and rotates to epoch 3.
    second.roster(s.path(), Roster::Retire(&s.ada.fingerprint()), "", PASSWORD).unwrap();
    assert_eq!(
        second.pipe(s.path()).request(r#"{"op":"append","log":"lab/l","id":"frozen","body":"AA==","epoch":2}"#)["op"],
        "forbidden"
    );
    second.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(
        second.pipe(s.path()).request(r#"{"op":"append","log":"lab/l","id":"ok","body":"AA==","epoch":3}"#)["op"],
        "stored"
    );
}

#[test]
fn malformed_membership_commands_fail_before_keychain_or_database_access() {
    let d = tempfile::tempdir().unwrap();
    for args in [
        &["membership"][..],
        &["membership", "bogus", "lab", "l"],
        &["membership", "init", "../lab", "l"],
        &["membership", "invite", "lab", "l", "bo", "not-a-fingerprint"],
        &["membership", "accept", "lab", "l", "short"],
        &["membership", "rotate", "lab", "l", "extra"],
    ] {
        let result = run(d.path(), args, b"");
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && result.stdout.is_empty() && err.contains("mallee relay membership"),
            "{args:?}: {err}"
        );
        assert!(!d.path().join("mallee").exists());
    }
    let signed_out = run(d.path(), &["membership", "init", "lab", "l"], b"");
    assert!(!signed_out.status.success() && String::from_utf8_lossy(&signed_out.stderr).contains("keychain"));
    assert!(!d.path().join("mallee").exists());
}
