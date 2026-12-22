use super::*;
use ed25519_dalek::SigningKey;
use mallee::relay::client::SyncError;

const NEW: &str = "new test password after reset";
const READ: &str = r#"{"op":"read","log":"lab/l","after":0}"#;

fn recover(s: &Server, client: &Client, kit: &str, password: &str) -> Result<String, SyncError> {
    let mut p = Pipe::open(s.path());
    let mut next = String::new();
    mallee::relay::recover(
        DeviceSource::Memory(&SigningKey::from_bytes(&client.seed), &[0; 32]),
        "ada",
        &mut p.output,
        p.child.stdin.as_mut().unwrap(),
        |q| {
            Ok(match q {
                Prompt::Save(code) => {
                    next = code.to_owned();
                    next.clone()
                }
                Prompt::Code => kit.to_owned(),
                Prompt::NewPassword | Prompt::ConfirmPassword => password.to_owned(),
                Prompt::Password => panic!("forgotten password must not be required"),
            }
            .into())
        },
    )?;
    Ok(next)
}

#[test]
fn a_password_login_cannot_bootstrap_twice_or_use_an_unverified_device() {
    let s = Server::new();
    let other = Client::login(s.path(), "ada");
    let mut p = other.pipe(s.path());
    for cmd in [json!({"action":"create"}), json!({"action":"request_device"}), json!({"action":"members"})] {
        assert_eq!(p.manage("other", cmd)["op"], "forbidden");
    }
    assert!(other.roster(s.path(), Roster::Init(&other.fingerprint()), "", PASSWORD).is_err());
    assert!(other.roster(s.path(), Roster::Request(&other.fingerprint()), "", PASSWORD).is_err());
    assert!(s.ada.roster(s.path(), Roster::Approve(&other.fingerprint()), "", PASSWORD).is_err());
    s.ada.enroll(s.path(), &other);
    assert!(s.ada.roster(s.path(), Roster::Approve(&other.fingerprint()), "", PASSWORD).is_err());
    assert_eq!(p.manage("lab", json!({"action":"members"}))["op"], "forbidden");
    assert_eq!(p.request(READ)["op"], "forbidden");
    assert_eq!(p.manage("lab", json!({"action":"request_device"}))["op"], "changed");
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"approve","account":"ada","device":other.session.device().unwrap()}),
    );
    s.ada.membership_add(s.path(), "lab", "l", "ada", &other);
    assert_eq!(p.request(READ)["op"], "end");
}

#[test]
fn password_recovery_needs_an_enrolled_key_consumes_the_kit_and_revokes_every_session() {
    let s = Server::new();
    let other = Client::login(s.path(), "ada");
    let mut first = s.pipe();
    let mut second = other.pipe(s.path());
    assert!(recover(&s, &other, &s.ada.kit, NEW).is_err());
    let limits = s.db();
    limits.execute("UPDATE attempts SET count=60 WHERE bucket='*'", []).unwrap();
    let kit = recover(&s, &s.ada, &s.ada.kit, NEW).unwrap();
    assert!(kit != s.ada.kit && !kit.is_empty());
    assert_eq!(first.request(READ)["op"], "unauthorized");
    assert_eq!(second.request(READ)["op"], "unauthorized");
    assert_eq!(limits.query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert!(recover(&s, &s.ada, &s.ada.kit, PASSWORD).is_err());
    limits.execute("DELETE FROM attempts WHERE bucket='*'", []).unwrap();
    assert!(Client::login_as(s.path(), "ada", PASSWORD, s.ada.seed).is_err());
    let restored = Client::login_as(s.path(), "ada", NEW, s.ada.seed).unwrap();
    assert_eq!(restored.pipe(s.path()).request(READ)["op"], "end");
    assert!(recover(&s, &restored, &kit, PASSWORD).is_ok());
}

#[test]
fn recovery_invalidates_a_password_login_waiting_for_its_first_proof() {
    let s = Server::new();
    let mut original = Pipe::open(s.path());
    let hello = original.receive();
    let session = original.request(&json!({"op":"login","name":"ada","password":PASSWORD}).to_string());
    let proof = device::prove(
        &hello,
        session["user"]["account"].as_str().unwrap(),
        session["token"].as_str().unwrap(),
        &SigningKey::from_bytes(&s.ada.seed),
    );
    recover(&s, &s.ada, &s.ada.kit, NEW).unwrap();
    assert_eq!(original.request(&proof.to_string())["op"], "unauthorized");
    assert_eq!(original.request(READ)["op"], "unauthorized");
}

#[test]
fn lost_key_replacement_proves_the_password_and_kit_and_preserves_only_owner_administration() {
    let s = Server::new();
    let bo = s.register("bo");
    bo.changed(s.path(), "studio", json!({"action":"create"}));
    bo.changed(s.path(), "studio", json!({"action":"invite","account":"ada"}));
    s.ada.changed(s.path(), "studio", json!({"action":"accept"}));
    let lost = s.ada.session.device().unwrap();
    bo.changed(s.path(), "studio", json!({"action":"approve","account":"ada","device":lost}));
    let new = Client::login(s.path(), "ada");
    let id = s.ada.fingerprint();
    let replace = |kit: &str, pw: &str| new.roster(s.path(), Roster::Replace(&id), kit, pw);
    let mut owner = s.pipe();
    assert!(replace(&bo.kit, PASSWORD).is_err());
    assert!(replace(&s.ada.kit, NEW).is_err());
    assert_eq!(owner.request(READ)["op"], "end");
    let next = replace(&s.ada.kit, PASSWORD).unwrap();
    assert!(!next.is_empty() && next != s.ada.kit);
    assert_eq!(owner.request(READ)["op"], "unauthorized");
    assert!(Client::login_as(s.path(), "ada", PASSWORD, s.ada.seed).is_err());
    let current = Client::login_as(s.path(), "ada", PASSWORD, new.seed).unwrap();
    let mut p = current.pipe(s.path());
    assert_eq!(p.request(READ)["op"], "forbidden");
    assert_eq!(p.manage("lab", json!({"action":"group_create","group":"new"}))["op"], "changed");
    assert_eq!(p.manage("studio", json!({"action":"group_list"}))["op"], "forbidden");
    assert_eq!(p.manage("lab", json!({"action":"approve","account":"ada","device":lost}))["op"], "forbidden");
    let audit = p.manage("lab", json!({"action":"audit"}));
    assert!(audit["items"].as_array().unwrap().iter().any(|e| e["change"]["action"] == "retired"));
    assert!(recover(&s, &current, &s.ada.kit, NEW).is_err());
}

#[test]
fn an_owner_can_retire_a_key_only_from_a_working_approved_replacement() {
    let s = Server::new();
    let next = Client::login(s.path(), "ada");
    s.ada.enroll(s.path(), &next);
    let lost = s.ada.fingerprint();
    assert!(next.roster(s.path(), Roster::Retire(&lost), "", PASSWORD).is_err());
    assert!(s.ada.roster(s.path(), Roster::Retire(&lost), "", PASSWORD).is_err());
    next.changed(s.path(), "lab", json!({"action":"request_device"}));
    s.ada.changed(s.path(), "lab", json!({"action":"approve","account":"ada","device":next.session.device().unwrap()}));
    s.ada.membership_add(s.path(), "lab", "l", "ada", &next);
    let mut original = s.pipe();
    next.roster(s.path(), Roster::Retire(&lost), "", PASSWORD).unwrap();
    assert_eq!(original.request(READ)["op"], "unauthorized");
    assert!(Client::login_as(s.path(), "ada", PASSWORD, s.ada.seed).is_err());
    assert_eq!(next.pipe(s.path()).request(READ)["op"], "end");
}

#[test]
fn expired_devices_lose_active_pipes_and_cannot_reappear_as_owner() {
    let s = Server::new();
    let mut p = s.pipe();
    s.db().execute("UPDATE device_keys SET expires=unixepoch()", []).unwrap();
    assert_eq!(p.request(READ)["op"], "unauthorized");
    assert_eq!(p.manage("lab", json!({"action":"members"}))["op"], "unauthorized");
    assert!(Client::login_as(s.path(), "ada", PASSWORD, s.ada.seed).is_err());
}

#[test]
fn the_same_account_on_another_device_never_sends_the_original_draft() {
    let s = Server::new();
    queue(&s.ada, "draft", b"never send from a new device");
    let other = Client::login(s.path(), "ada");
    s.ada.enroll(s.path(), &other);
    other.changed(s.path(), "lab", json!({"action":"request_device"}));
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"approve","account":"ada","device":other.session.device().unwrap()}),
    );
    s.ada.membership_add(s.path(), "lab", "l", "ada", &other);
    let mut p = Pipe::open(s.path());
    other.session.sync(s.ada.root(), "lab/l", &mut p.output, p.child.stdin.as_mut().unwrap()).unwrap();
    assert_eq!(s.pipe().request(READ)["op"], "end");
    s.ada.membership(s.path(), Membership::Confirm { org: "lab", thread: "l", reviewed: None }).unwrap();
    sync(&s.ada, &s);
    assert_eq!(read(&s.ada)[0]["id"], "draft");
}

// Change one outbound object while leaving the real command, keys, session, response checks and pipes intact.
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

#[test]
fn the_relay_checks_private_key_possession_and_both_signatures_before_replacing_a_device() {
    let s = Server::new();
    let r = Client::login(s.path(), "ada");
    for field in ["challenge", "signature", "recovery"] {
        let mut p = r.pipe(s.path());
        let mut changed = false;
        let mut writer = Edit {
            sink: p.child.stdin.as_mut().unwrap(),
            pending: vec![],
            edit: |frame: &mut Value| {
                if frame["cmd"] == "commit" {
                    if field == "challenge" {
                        frame["answer"] = json!("wrong");
                    } else {
                        frame["entry"][field] = json!("wrong");
                    }
                    changed = true;
                }
            },
        };
        let result =
            r.session.roster(Roster::Replace(&s.ada.fingerprint()), &mut p.output, &mut writer, &mut Vec::new(), |p| {
                Ok(match p {
                    Prompt::Save(kit) => kit.to_owned(),
                    Prompt::Code => s.ada.kit.clone(),
                    Prompt::Password => PASSWORD.to_owned(),
                    Prompt::NewPassword | Prompt::ConfirmPassword => unreachable!(),
                }
                .into())
            });
        assert!(changed && result.is_err(), "{field}");
        assert_eq!(s.pipe().request(READ)["op"], "end");
        assert_eq!(s.db().query_row("SELECT count(*) FROM roster_events", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }
}

#[test]
fn an_interrupted_roster_transaction_does_not_consume_the_kit_or_lose_the_owner() {
    let s = Server::new();
    let r = Client::login(s.path(), "ada");
    let db = s.db();
    db.execute_batch(
        "CREATE TRIGGER abort_history BEFORE INSERT ON roster_events BEGIN SELECT RAISE(ABORT,'interrupted'); END;",
    )
    .unwrap();
    let replace = || r.roster(s.path(), Roster::Replace(&s.ada.fingerprint()), &s.ada.kit, PASSWORD);
    assert!(replace().is_err());
    assert_eq!(s.pipe().request(READ)["op"], "end");
    assert_eq!(db.query_row("SELECT count(*) FROM device_keys WHERE retired", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(db.query_row("SELECT count(*) FROM recovery_owners", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    db.execute_batch("DROP TRIGGER abort_history").unwrap();
    assert!(replace().is_ok());
}

#[test]
fn concurrent_recovery_consumes_one_kit_exactly_once() {
    let s = Server::new();
    let barrier = std::sync::Barrier::new(2);
    let attempt = |password| {
        barrier.wait();
        recover(&s, &s.ada, &s.ada.kit, password)
    };
    let results = std::thread::scope(|scope| {
        let first = scope.spawn(|| attempt(NEW));
        let second = attempt("other concurrent reset");
        [first.join().unwrap(), second]
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    for (password, result) in [NEW, "other concurrent reset"].into_iter().zip(results) {
        assert_eq!(Client::login_as(s.path(), "ada", password, s.ada.seed).is_ok(), result.is_ok());
    }
}

#[test]
fn a_replacement_needs_other_owner_approval_when_one_is_available() {
    let s = Server::new();
    let bo = s.register("bo");
    s.ada.changed(s.path(), "lab", json!({"action":"role","account":"bo","role":"owner"}));
    let r = Client::login(s.path(), "ada");
    r.roster(s.path(), Roster::Replace(&s.ada.fingerprint()), &s.ada.kit, PASSWORD).unwrap();
    let new = Client::login_as(s.path(), "ada", PASSWORD, r.seed).unwrap();
    let mut p = new.pipe(s.path());
    assert_eq!(p.manage("lab", json!({"action":"members"}))["op"], "forbidden");
    let request = bo.manage(s.path(), "lab", json!({"action":"devices"}));
    let request = request["items"].as_array().unwrap().iter().find(|d| d["account"] == "ada").unwrap();
    assert_eq!(request["approved"], false);
    assert_eq!(request["requires_owner"], true);
    bo.changed(s.path(), "lab", json!({"action":"approve","account":"ada","device":new.session.device().unwrap()}));
    assert_eq!(p.manage("lab", json!({"action":"members"}))["op"], "page");
}

#[test]
fn an_upgraded_owner_must_start_with_an_approved_key() {
    let s = Server::new();
    let untrusted = Client::login(s.path(), "ada");
    s.db()
        .execute_batch(
            "DROP TABLE presence; DROP VIEW eligible_thread_devices; DROP TABLE thread_invites; DROP TABLE thread_members; DROP TABLE thread_membership_events;
        DROP VIEW full_eligible; DROP VIEW eligible; DROP VIEW disabled; DROP VIEW trusted; DROP TABLE recovery_owners; DROP TABLE roster_events;
        DROP TABLE device_keys; DROP TABLE device_requests; CREATE VIEW eligible AS SELECT 1;
        ALTER TABLE threads DROP COLUMN frozen; ALTER TABLE threads DROP COLUMN creator;
        PRAGMA user_version=4;",
        )
        .unwrap();
    let mut unapproved = untrusted.pipe(s.path());
    assert_eq!(unapproved.request(READ)["op"], "forbidden");
    assert!(untrusted.roster(s.path(), Roster::Init(&untrusted.fingerprint()), "", PASSWORD).is_err());
    assert_eq!(s.pipe().request(READ)["op"], "forbidden");
    s.ada.init(s.path());
    use std::os::unix::fs::PermissionsExt;
    let fresh_root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(fresh_root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut mp = s.pipe();
    s.ada
        .session
        .membership(
            fresh_root.path(),
            Membership::Init { org: "lab", thread: "l" },
            &mut mp.output,
            mp.child.stdin.as_mut().unwrap(),
            &mut Vec::new(),
        )
        .unwrap();
    assert_eq!(s.pipe().request(READ)["op"], "end");
    assert_eq!(unapproved.request(READ)["op"], "forbidden");
}

#[test]
fn confirmations_and_request_expiry_are_enforced_before_trusting_a_key() {
    let s = Server::new();
    let b = Client::login(s.path(), "ada");
    b.roster(s.path(), Roster::Request(&s.ada.fingerprint()), "", PASSWORD).unwrap();
    s.db().execute("UPDATE device_requests SET until=unixepoch()", []).unwrap();
    assert!(s.ada.roster(s.path(), Roster::Approve(&b.fingerprint()), "", PASSWORD).is_err());
    let mut p = s.pipe();
    let result =
        s.ada.session.roster(Roster::Backup, &mut p.output, p.child.stdin.as_mut().unwrap(), &mut Vec::new(), |q| {
            Ok(match q {
                Prompt::Save(_) => "not confirmed".to_owned(),
                Prompt::Code => s.ada.kit.clone(),
                Prompt::Password => PASSWORD.to_owned(),
                _ => unreachable!(),
            }
            .into())
        });
    assert!(matches!(result,Err(SyncError::Other(e)) if e.contains("confirmation")));
    recover(&s, &s.ada, &s.ada.kit, NEW).unwrap();
}

#[test]
fn a_kit_alone_cannot_read_the_directory_or_exhaust_the_owner_recovery_budget() {
    let s = Server::new();
    for _ in 0..6 {
        let mut p = Pipe::open(s.path());
        let mut writer = Edit {
            sink: p.child.stdin.as_mut().unwrap(),
            pending: vec![],
            edit: |frame: &mut Value| {
                assert_eq!(frame["cmd"], "recover");
                frame["device_proof"] = json!("wrong");
            },
        };
        let attempt = mallee::relay::recover(
            DeviceSource::Memory(&SigningKey::from_bytes(&s.ada.seed), &[0; 32]),
            "ada",
            &mut p.output,
            &mut writer,
            |q| match q {
                Prompt::Code => Ok(s.ada.kit.clone().into()),
                _ => unreachable!(),
            },
        );
        assert!(matches!(attempt, Err(SyncError::Refused)));
        assert_eq!(p.request(r#"{"op":"roster","cmd":"read","after":0}"#)["op"], "unauthorized");
    }
    let db = s.db();
    assert_eq!(
        db.query_row("SELECT count(*) FROM attempts WHERE bucket LIKE '!%'", [], |r| r.get::<_, u32>(0)).unwrap(),
        0
    );
    let new = Client::login(s.path(), "ada");
    new.roster(s.path(), Roster::Replace(&s.ada.fingerprint()), &s.ada.kit, PASSWORD).unwrap();
}

#[test]
fn only_a_verified_device_with_the_current_kit_can_change_the_kit() {
    let s = Server::new();
    let spare = Client::login(s.path(), "ada");
    let backup = |code: &str, pw: &str| spare.roster(s.path(), Roster::Backup, code, pw);
    assert!(backup(&s.ada.kit, PASSWORD).is_err());
    s.ada.enroll(s.path(), &spare);
    assert!(backup("", PASSWORD).is_err());
    assert!(backup(&s.ada.kit, NEW).is_err());
    let rotated = backup(&s.ada.kit, PASSWORD).unwrap();
    assert_ne!(rotated, s.ada.kit);
    assert!(backup(&s.ada.kit, PASSWORD).is_err());
    assert!(s.ada.roster(s.path(), Roster::Check, &rotated, "").is_ok());
    assert!(s.ada.roster(s.path(), Roster::Check, &s.ada.kit, "").is_err());
    assert!(recover(&s, &s.ada, &s.ada.kit, NEW).is_err());
    assert!(recover(&s, &s.ada, &rotated, NEW).is_ok());
}

#[test]
fn metered_backup_reports_the_limit_and_does_not_block_password_recovery() {
    let s = Server::new();
    let db = s.db();
    db.execute("INSERT INTO attempts SELECT '!p'||id,unixepoch()+60,5 FROM accounts", []).unwrap();
    let res = s.ada.roster(s.path(), Roster::Backup, &s.ada.kit, PASSWORD);
    assert!(matches!(res,Err(SyncError::Other(e)) if e.contains("too many recovery attempts")));
    recover(&s, &s.ada, &s.ada.kit, NEW).unwrap();
}

#[test]
fn an_emergency_owner_cannot_manufacture_a_second_approver_or_self_approve_from_a_spare() {
    let s = Server::new();
    let bo = s.register("bo");
    s.ada.changed(s.path(), "lab", json!({"action":"role","account":"bo","role":"owner"}));
    s.db().execute("DELETE FROM sessions WHERE account=(SELECT id FROM accounts WHERE name='bo')", []).unwrap();
    let spare = Client::login(s.path(), "ada");
    s.ada.enroll(s.path(), &spare);
    spare.changed(s.path(), "lab", json!({"action":"request_device"}));
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"approve","account":"ada","device":spare.session.device().unwrap()}),
    );
    s.ada.membership_add(s.path(), "lab", "l", "ada", &spare);
    let spare2 = Client::login(s.path(), "ada");
    s.ada.enroll(s.path(), &spare2);
    spare2.changed(s.path(), "lab", json!({"action":"request_device"}));
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"approve","account":"ada","device":spare2.session.device().unwrap()}),
    );
    s.ada.membership_add(s.path(), "lab", "l", "ada", &spare2);
    let new = Client::login(s.path(), "ada");
    new.roster(s.path(), Roster::Replace(&s.ada.fingerprint()), &s.ada.kit, PASSWORD).unwrap();
    let recovered = Client::login_as(s.path(), "ada", PASSWORD, new.seed).unwrap();
    let spare = Client::login_as(s.path(), "ada", PASSWORD, spare.seed).unwrap();
    let _spare2 = Client::login_as(s.path(), "ada", PASSWORD, spare2.seed).unwrap();
    let third = Server::signup(s.path(), "third");
    recovered.changed(s.path(), "lab", json!({"action":"invite","account":"third"}));
    third.changed(s.path(), "lab", json!({"action":"accept"}));
    let approve = json!({"action":"approve","account":"ada","device":recovered.session.device().unwrap()});
    for cmd in [
        approve.clone(),
        json!({"action":"approve","account":"third","device":third.session.device().unwrap()}),
        json!({"action":"role","account":"third","role":"owner"}),
        json!({"action":"thread_share","thread":"l","kind":"account","target":"third"}),
    ] {
        assert_eq!(recovered.manage(s.path(), "lab", cmd)["op"], "forbidden");
    }
    assert!(recovered.roster(s.path(), Roster::Retire(&spare.fingerprint()), "", PASSWORD).is_err());
    assert_eq!(
        recovered.manage(
            s.path(),
            "lab",
            json!({"action":"unapprove","account":"ada","device":spare.session.device().unwrap()})
        )["op"],
        "forbidden"
    );
    assert_eq!(spare.pipe(s.path()).request(READ)["op"], "end");
    assert_eq!(spare.manage(s.path(), "lab", approve.clone())["op"], "forbidden");
    spare.changed(
        s.path(),
        "lab",
        json!({"action":"unapprove","account":"ada","device":recovered.session.device().unwrap()}),
    );
    assert_eq!(spare.manage(s.path(), "lab", approve.clone())["op"], "forbidden");
    let co = Client::login_as(s.path(), "bo", PASSWORD, bo.seed).unwrap();
    let requires = || {
        let devices = co.manage(s.path(), "lab", json!({"action":"devices"}));
        let row = devices["items"].as_array().unwrap().iter().find(|r| r["device"] == approve["device"]).unwrap();
        assert_eq!(row["fingerprint"], recovered.fingerprint());
        row["requires_owner"].as_bool().unwrap()
    };
    assert!(requires());
    co.changed(s.path(), "lab", approve.clone());
    assert!(!requires());
    // After org approval, a surviving participant rotates out the lost key and admits the recovered device.
    spare.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    spare.membership_add(s.path(), "lab", "l", "ada", &recovered);
    assert_eq!(recovered.pipe(s.path()).request(READ)["op"], "end");
}

#[test]
fn replacing_a_lost_owner_from_a_preupgrade_spare_device_preserves_recovery_restriction() {
    let s = Server::new();
    let bo = s.register("bo");
    s.ada.changed(s.path(), "studio", json!({"action":"create"}));
    s.ada.changed(s.path(), "studio", json!({"action":"invite","account":"bo"}));
    bo.changed(s.path(), "studio", json!({"action":"accept"}));
    s.ada.changed(s.path(), "studio", json!({"action":"approve","account":"bo","device":bo.session.device().unwrap()}));
    s.ada.changed(s.path(), "studio", json!({"action":"role","account":"bo","role":"owner"}));
    // Simulate a schema-4 spare device already present in devices before roster enrollment:
    // approved in studio (where co-owner bo is active) and unapproved in lab (sole owner).
    let spare = Client::login(s.path(), "ada");
    let spare_key = spare.session.device().unwrap();
    let db = s.db();
    let ada_id: String = db.query_row("SELECT id FROM accounts WHERE name='ada'", [], |r| r.get(0)).unwrap();
    db.execute("INSERT INTO devices VALUES('studio',?1,?2,1)", [&ada_id, &spare_key]).unwrap();
    db.execute("INSERT INTO devices VALUES('lab',?1,?2,0)", [&ada_id, &spare_key]).unwrap();
    spare.roster(s.path(), Roster::Replace(&s.ada.fingerprint()), &s.ada.kit, PASSWORD).unwrap();
    let recovered = Client::login_as(s.path(), "ada", PASSWORD, spare.seed).unwrap();
    assert_eq!(recovered.pipe(s.path()).request(READ)["op"], "forbidden");
    let lab_dev = recovered.manage(s.path(), "lab", json!({"action":"devices"}));
    let lab_row = lab_dev["items"].as_array().unwrap().iter().find(|r| r["device"] == spare_key).unwrap();
    assert_eq!(lab_row["approved"], true);
    assert_eq!(lab_row["requires_owner"], true);
    // In studio, an active co-owner is present, so the pre-upgrade approved=1 row must be downgraded to approved=0.
    let studio_dev = bo.manage(s.path(), "studio", json!({"action":"devices"}));
    let studio_row = studio_dev["items"].as_array().unwrap().iter().find(|r| r["device"] == spare_key).unwrap();
    assert_eq!(studio_row["approved"], false);
    assert_eq!(studio_row["requires_owner"], true);
    // A second pre-upgrade approved spare enrolled via Action::Add must also lose stale pre-upgrade org approval.
    let pre = Client::login(s.path(), "ada");
    let pre_key = pre.session.device().unwrap();
    db.execute("INSERT INTO devices VALUES('lab',?1,?2,1)", [&ada_id, &pre_key]).unwrap();
    recovered.enroll(s.path(), &pre);
    assert_eq!(pre.pipe(s.path()).request(READ)["op"], "forbidden");
    assert_eq!(pre.manage(s.path(), "lab", json!({"action":"members"}))["op"], "forbidden");
}
