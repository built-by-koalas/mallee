use super::ui::local;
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
    // Holding direct access still cannot let ben manufacture backup routes via groups he belongs to or joins.
    assert_eq!(
        b.manage("lab", json!({"action":"thread_share","thread":"l","kind":"group","target":"selfg"}))["op"],
        "forbidden"
    );
    assert_eq!(b.manage("lab", json!({"action":"group_add","group":"granted","account":"ben"}))["op"], "forbidden");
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
    ben.membership_list(s.path(), "lab", "l");
    assert_eq!(b.request(READ)["op"], "end");
    assert_eq!(b.request(r#"{"op":"append","log":"lab/l","id":"old-ep","body":"AA==","epoch":1}"#)["op"], "forbidden");
    assert_eq!(b.request(&ben.append_json("lab/l", "ok", &[0]))["op"], "stored");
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
fn a_new_key_is_for_exactly_the_devices_that_were_shown() {
    let s = Server::new();
    let (bo, cy) = (Server::signup(s.path(), "bo"), Server::signup(s.path(), "cy"));
    for (name, client) in [("bo", &bo), ("cy", &cy)] {
        s.ada.changed(s.path(), "lab", json!({"action":"invite","account":name}));
        client.changed(s.path(), "lab", json!({"action":"accept"}));
        let device = client.session.device().unwrap();
        s.ada.changed(s.path(), "lab", json!({"action":"approve","account":name,"device":device}));
        s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"account","target":name}));
        let fingerprint = client.fingerprint();
        s.ada.membership(s.path(), Membership::Invite { org: "lab", thread: "l", account: name, fingerprint: &fingerprint }).unwrap();
        let issuer_fingerprint = s.ada.fingerprint();
        client.membership(s.path(), Membership::Accept { org: "lab", thread: "l", issuer_fingerprint: &issuer_fingerprint }).unwrap();
    }
    let admit = |devices: &[String]| s.ada.membership(s.path(), Membership::Admit { org: "lab", thread: "l", devices });
    let (ada, bo, cy) = (s.ada.fingerprint(), bo.fingerprint(), cy.fingerprint());
    let inside = || s.ada.membership_list(s.path(), "lab", "l").iter().filter(|l| l["kind"] == "member").count();
    let gone = "0".repeat(64);
    // Someone accepted since, someone's invitation ran out since, or this device itself was not named.
    for shown in [vec![], vec![&ada], vec![&ada, &bo], vec![&ada, &bo, &cy, &gone], vec![&bo, &cy]] {
        let shown: Vec<_> = shown.into_iter().cloned().collect();
        let error = format!("{:?}", admit(&shown).unwrap_err());
        assert!(error.contains("Nobody was let in"), "{error}");
        assert_eq!(inside(), 1);
    }
    admit(&[cy.clone(), bo.clone(), ada.clone()]).unwrap();
    assert_eq!(inside(), 3);
    // Out by the relay's word: named as such, and not kept by someone who was shown it stays.
    s.ada.changed(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"account","target":"bo"}));
    let list = s.ada.membership_list(s.path(), "lab", "l");
    let out: Vec<_> = list.iter().filter(|l| l["stays"] == false).map(|l| l["fingerprint"].as_str().unwrap()).collect();
    assert_eq!(out, [&bo]);
    let error = format!("{:?}", admit(&[ada.clone(), bo, cy.clone()]).unwrap_err());
    assert!(error.contains("changed since they were shown"), "{error}");
    admit(&[ada, cy]).unwrap();
    assert_eq!(inside(), 2);
}

#[test]
fn cli_rotate_lists_waiting_devices_asks_and_refuses_without_a_terminal() {
    let s = Server::new();
    let (bo, cy) = (Server::signup(s.path(), "bo"), Server::signup(s.path(), "cy"));
    let invite_and_accept = |name: &str, client: &Client| {
        s.ada.changed(s.path(), "lab", json!({"action":"invite","account":name}));
        client.changed(s.path(), "lab", json!({"action":"accept"}));
        let device = client.session.device().unwrap();
        s.ada.changed(s.path(), "lab", json!({"action":"approve","account":name,"device":device}));
        s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"account","target":name}));
        let fp = client.fingerprint();
        s.ada.membership(s.path(), Membership::Invite { org: "lab", thread: "l", account: name, fingerprint: &fp }).unwrap();
        let issuer = s.ada.fingerprint();
        client.membership(s.path(), Membership::Accept { org: "lab", thread: "l", issuer_fingerprint: &issuer }).unwrap();
        fp
    };
    type Confirm<'a> = &'a mut dyn FnMut(&str) -> Result<bool, String>;
    let rotate = |admit: Option<&[&str]>, remote: Option<&str>, stdio: bool, confirm: Option<Confirm<'_>>| {
        let mut p = Pipe::open(s.path());
        let mut out = Vec::new();
        s.ada.session.resume(&mut p.output, p.child.stdin.as_mut().unwrap())?;
        let summary = s.ada.session.rotate_with(
            s.ada.root(),
            "lab",
            "l",
            admit,
            remote,
            stdio,
            &mut p.output,
            p.child.stdin.as_mut().unwrap(),
            &mut out,
            confirm,
        )?;
        Ok::<(String, String), SyncError>((summary, String::from_utf8(out).unwrap()))
    };
    let inside = || s.ada.membership_list(s.path(), "lab", "l").iter().filter(|l| l["kind"] == "member").count();

    let ada_fp = s.ada.fingerprint();
    let bo_fp = invite_and_accept("bo", &bo);

    // 1. Without a terminal, refuse and print Stays, waiting device, unsigned-name notice, signed inviter, and exact --admit command.
    let err = format!("{:?}", rotate(None, Some("team"), false, None).unwrap_err());
    assert!(err.contains("Stays (1):"), "{err}");
    assert!(err.contains(&mallee::relay::ui::grouped(&ada_fp)), "{err}");
    assert!(err.contains("bo (relay-supplied name, not signed"), "{err}");
    assert!(err.contains("Names come from the relay and are not signed"), "{err}");
    assert!(err.contains(&format!("(signed): {}", mallee::relay::ui::grouped(&ada_fp))), "{err}");
    assert!(err.contains(&mallee::relay::ui::grouped(&bo_fp)), "{err}");
    assert!(err.contains(&format!("mallee relay membership rotate lab l --admit {bo_fp} --remote team")), "{err}");
    assert_eq!(inside(), 1);

    // 2. Interactive decline aborts cleanly and admits nobody; prompt includes stays, unsigned-name note and signed issuer.
    let mut seen_prompt = String::new();
    let mut decline = |prompt: &str| {
        seen_prompt = prompt.to_owned();
        Ok(false)
    };
    let err = format!("{:?}", rotate(None, None, false, Some(&mut decline)).unwrap_err());
    assert!(err.contains("aborted"), "{err}");
    assert!(seen_prompt.contains("Stays (1):"), "{seen_prompt}");
    assert!(seen_prompt.contains("bo (relay-supplied name, not signed"), "{seen_prompt}");
    assert!(seen_prompt.contains(&mallee::relay::ui::grouped(&bo_fp)), "{seen_prompt}");
    assert!(seen_prompt.contains(&format!("(signed): {}", mallee::relay::ui::grouped(&ada_fp))), "{seen_prompt}");
    assert_eq!(inside(), 1);

    // 3. A second device accepting while the user is answering the prompt is rejected by Membership::Admit.
    let mut cy_fp = String::new();
    let mut race = |_: &str| {
        cy_fp = invite_and_accept("cy", &cy);
        Ok(true)
    };
    let err = format!("{:?}", rotate(None, None, false, Some(&mut race)).unwrap_err());
    assert!(err.contains("Nobody was let in"), "{err}");
    assert_eq!(inside(), 1);

    // 4. Partial or mismatched --admit refuses and reports what the relay currently has (without claiming nothing ever happened).
    let err = format!("{:?}", rotate(Some(&[bo_fp.as_str()]), None, true, None).unwrap_err());
    assert!(err.contains("do not match --admit") && err.contains("now has 2 waiting device(s)"), "{err}");
    assert!(!err.contains("Nobody was let in"), "{err}");
    assert_eq!(inside(), 1);

    // 5. Exact --admit succeeds non-interactively, prints the full audience listing, and admits exactly bo and cy.
    let (_, shown) = rotate(Some(&[bo_fp.as_str(), cy_fp.as_str()]), None, true, None).unwrap();
    assert!(shown.contains("Stays (1):") && shown.contains("Waiting to admit (2):"), "{shown}");
    assert_eq!(inside(), 3);

    // 5b. F3: rerunning the same --admit after the rotation already committed (e.g. lost answer) says they are already members.
    let err = format!("{:?}", rotate(Some(&[bo_fp.as_str(), cy_fp.as_str()]), None, true, None).unwrap_err());
    assert!(err.contains("already members") && err.contains("epoch 2"), "{err}");
    assert!(!err.contains("Nobody was let in"), "{err}");

    // 6. F1: pure removal rotation (0 waiting devices) asks on a terminal, showing Stays and Left out.
    s.ada.changed(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"account","target":"cy"}));
    let mut removal_prompt = String::new();
    let mut decline_removal = |prompt: &str| {
        removal_prompt = prompt.to_owned();
        Ok(false)
    };
    let err = format!("{:?}", rotate(None, None, false, Some(&mut decline_removal)).unwrap_err());
    assert!(err.contains("aborted"), "{err}");
    assert!(removal_prompt.contains("Stays (2):"), "{removal_prompt}");
    assert!(removal_prompt.contains(&mallee::relay::ui::grouped(&ada_fp)), "{removal_prompt}");
    assert!(removal_prompt.contains(&mallee::relay::ui::grouped(&bo_fp)), "{removal_prompt}");
    assert!(removal_prompt.contains("Left out (1):"), "{removal_prompt}");
    assert!(removal_prompt.contains(&mallee::relay::ui::grouped(&cy_fp)), "{removal_prompt}");
    assert_eq!(inside(), 3);

    // Non-terminal pure removal prints Stays and Left out before committing via Membership::Admit.
    let (_, shown) = rotate(None, None, true, None).unwrap();
    assert!(shown.contains("Stays (2):") && shown.contains("Left out (1):") && shown.contains(&mallee::relay::ui::grouped(&cy_fp)), "{shown}");
    assert_eq!(inside(), 2);

    // 7. Interactive confirmation with no intervening change admits the shown device.
    let cy_again = Server::signup(s.path(), "da");
    let da_fp = invite_and_accept("da", &cy_again);
    let mut accept_prompt = String::new();
    let mut approve = |prompt: &str| {
        accept_prompt = prompt.to_owned();
        Ok(true)
    };
    rotate(None, None, false, Some(&mut approve)).unwrap();
    assert!(accept_prompt.contains(&mallee::relay::ui::grouped(&da_fp)), "{accept_prompt}");
    assert!(accept_prompt.contains("Stays (2):"), "{accept_prompt}");
    assert_eq!(inside(), 3);

    // 8. Malformed --admit CLI args fail before touching keychain or disk.
    let empty = tempfile::tempdir().unwrap();
    for bad in [
        &["membership", "rotate", "lab", "l", "--admit"][..],
        &["membership", "rotate", "lab", "l", "--admit", "not-hex"][..],
        &["membership", "rotate", "lab", "l", "--admit", &da_fp, &da_fp][..],
    ] {
        let out = run(empty.path(), bad, &[]);
        assert!(!out.status.success(), "{bad:?}");
        assert!(!empty.path().join("relay").exists(), "{bad:?}");
    }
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
    s.ada.kept(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"account","target":"bo"}));
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "still-open", &[0]))["op"], "stored");
    assert_eq!(bo.pipe(s.path()).request(READ)["op"], "event");
    // Removing the last route (group unshare) freezes immediately and severs bo.
    s.ada.changed(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"group","target":"design"}));
    assert_eq!(bo.pipe(s.path()).request(READ)["op"], "forbidden");
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "frozen", &[0]))["op"], "forbidden");
    // Surviving member ada can still read pre-freeze history.
    assert_eq!(s.pipe().request(READ)["op"], "event");
    // Re-sharing MUST NOT revive bo or unfreeze the thread!
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"account","target":"bo"}));
    assert_eq!(bo.pipe(s.path()).request(READ)["op"], "forbidden");
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "still-frozen", &[0]))["op"], "forbidden");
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
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "unfrozen", &[0]))["op"], "stored");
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
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "after-exp", &[0]))["op"], "forbidden");
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "after-rot", &[0]))["op"], "stored");

    // 2. Org unapprove + immediate re-approve does not revive thread membership.
    let cam = s.register("cam");
    let cam_key = cam.session.device().unwrap();
    s.ada.changed(s.path(), "lab", json!({"action":"unapprove","account":"cam","device":cam_key}));
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "f1", &[0]))["op"], "forbidden");
    s.ada.changed(s.path(), "lab", json!({"action":"approve","account":"cam","device":cam_key}));
    assert_eq!(cam.pipe(s.path()).request(READ)["op"], "forbidden");
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "f2", &[0]))["op"], "forbidden");
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "ok5", &[0]))["op"], "stored");

    // 3. Roster retire freezes thread; surviving member rotates out retired device.
    let dan = s.register("dan");
    let dan2 = Client::login(s.path(), "dan");
    dan.enroll(s.path(), &dan2);
    dan2.roster(s.path(), Roster::Retire(&dan.fingerprint()), "", PASSWORD).unwrap();
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "f3", &[0]))["op"], "forbidden");
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "ok7", &[0]))["op"], "stored");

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
    s.ada.membership(s.path(), Membership::Confirm { org: "lab", thread: "l", reviewed: None }).unwrap();
    sync(&s.ada, &s);
    assert_eq!(read(&s.ada)[1]["id"], "held");
    // Truncating thread_membership_events to epoch 1 triggers client rollback refusal!
    let db = s.db();
    db.execute("DELETE FROM thread_membership_events WHERE org='lab' AND thread='l' AND epoch=2", []).unwrap();
    let rollback = try_sync(&s.ada, &s).unwrap_err();
    assert!(matches!(rollback, SyncError::Other(ref m) if m.contains("rolled back or diverged")), "{rollback:?}");
}

/// SHARE.md: before EACH post the readers are read. A held draft that is confirmed is made anew, so it asks too.
#[test]
fn held_drafts_of_a_shared_thread_are_not_resealed_past_its_readers() {
    let s = Server::new();
    queue(&s.ada, "held", b"wait-for-the-owner");
    let cdb = rusqlite::Connection::open(s.ada.root().join(format!(
        "relay/client-{}-{}-{}.db",
        s.ada.credentials()["origin"].as_str().unwrap(),
        s.ada.credentials()["user"]["account"].as_str().unwrap(),
        s.ada.session.device().unwrap()
    )))
    .unwrap();
    // Shared, and what the owner agreed to is not who reads it from here on (no command makes a share yet).
    cdb.execute_batch(
        "CREATE TABLE IF NOT EXISTS thread_share(log TEXT PRIMARY KEY, conversation TEXT NOT NULL, readers TEXT NOT NULL,
             stopped INTEGER NOT NULL DEFAULT 0 CHECK(stopped IN (0,1)));
         INSERT INTO thread_share(log, conversation, readers) VALUES ('lab/l', 'c1', '[]');",
    )
    .unwrap();
    let _bo = s.register("bo");
    assert!(try_sync(&s.ada, &s).is_err());
    let err = s.ada.membership(s.path(), Membership::Confirm { org: "lab", thread: "l", reviewed: None }).unwrap_err();
    assert!(format!("{err:?}").contains("who reads this thread has changed"), "{err:?}");
    let epoch: i64 = cdb.query_row("SELECT epoch FROM thread_outbox WHERE id='held'", [], |r| r.get(0)).unwrap();
    assert_eq!(epoch, 1, "it was made anew for the new readers");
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
        "DROP TABLE presence; DROP VIEW eligible_thread_devices; DROP TABLE thread_invites; DROP TABLE thread_members; DROP TABLE thread_membership_events;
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
        "DROP TABLE thread_pin; DROP TABLE thread_membership_events;
         ALTER TABLE thread_outbox RENAME TO old_o;
         CREATE TABLE thread_outbox(ticket INTEGER PRIMARY KEY, log TEXT NOT NULL, id TEXT NOT NULL, body BLOB NOT NULL, UNIQUE(log, id));
         INSERT INTO thread_outbox SELECT ticket, log, id, body FROM old_o;
         DROP TABLE old_o;
         CREATE INDEX outbox_fifo ON thread_outbox(log, ticket);
         PRAGMA user_version=5;",
    )
    .unwrap();
    // Opening on the current schema archives old unsigned events & drafts, restores creator from audit, and blocks non-creator init.
    let bo = Server::signup(s.path(), "bo");
    join_org(&s, &s.ada, &bo, "bo");
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"account","target":"bo"}));
    assert_eq!(read(&s.ada), [json!({"op":"end","log":"lab/l","seq":0})]);
    assert_eq!(cdb.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 8);
    assert_eq!(
        cdb.query_row("SELECT id FROM unsigned_thread_events", [], |r| r.get::<_, String>(0)).unwrap(),
        "one"
    );
    assert_eq!(
        cdb.query_row("SELECT id FROM unsigned_thread_outbox", [], |r| r.get::<_, String>(0)).unwrap(),
        "two"
    );
    assert_eq!(s.pipe().request(READ)["op"], "forbidden");
    assert_eq!(sdb.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 8);
    assert_eq!(
        sdb.query_row("SELECT id FROM unsigned_thread_events", [], |r| r.get::<_, String>(0)).unwrap(),
        "one"
    );
    assert!(bo.membership(s.path(), Membership::Init { org: "lab", thread: "l" }).is_err());
    // Even if creator is NULL (missing audit row), only an owner may anchor init, never a regular member.
    sdb.execute("UPDATE threads SET creator=NULL WHERE org='lab' AND name='l'", []).unwrap();
    assert!(bo.membership(s.path(), Membership::Init { org: "lab", thread: "l" }).is_err());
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
            let _ = b.request(&bo.append_json("lab/l", &format!("r{i}"), &[0]));
        }
        remover.join().unwrap();
    });
    // After removal committed, neither bo nor ada can append at epoch 2 until rotation.
    assert_eq!(b.request(&bo.append_json("lab/l", "after-b", &[0]))["op"], "forbidden");
    assert_eq!(a.request(&s.ada.append_json("lab/l", "after-a", &[0]))["op"], "forbidden");
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(a.request(&s.ada.append_json("lab/l", "after-rot", &[0]))["op"], "stored");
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
    second.membership_list(s.path(), "lab", "l");
    assert_eq!(second.pipe(s.path()).request(READ)["op"], "end");
    // Retiring the original device freezes the thread; second device survives and rotates to epoch 3.
    second.roster(s.path(), Roster::Retire(&s.ada.fingerprint()), "", PASSWORD).unwrap();
    assert_eq!(second.pipe(s.path()).request(&second.append_json("lab/l", "frozen", &[0]))["op"], "forbidden");
    second.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(second.pipe(s.path()).request(&second.append_json("lab/l", "ok", &[0]))["op"], "stored");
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

#[test]
fn rotate_cannot_evict_surviving_member_and_severed_issuer_drops_invite_and_audit_logs_events() {
    let s = Server::new();
    let bo = s.register("bo");
    let cam = Server::signup(s.path(), "cam");
    join_org(&s, &s.ada, &cam, "cam");
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"account","target":"cam"}));

    // 1. A malicious participant (bo) forging a Rotate that drops surviving ada must be rejected.
    // Feed a forged ThreadState missing ada's key into bo's client so bo signs a valid Rotate containing only bo.
    let mut p = bo.pipe(s.path());
    let mut forged = false;
    struct HideAda<'a, R> {
        inner: &'a mut R,
        ada_signing: String,
        hid: &'a mut bool,
        buf: Vec<u8>,
        pos: usize,
    }
    impl<R: std::io::BufRead> std::io::Read for HideAda<'_, R> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let avail = std::io::BufRead::fill_buf(self)?;
            let n = avail.len().min(out.len());
            out[..n].copy_from_slice(&avail[..n]);
            std::io::BufRead::consume(self, n);
            Ok(n)
        }
    }
    impl<R: std::io::BufRead> std::io::BufRead for HideAda<'_, R> {
        fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
            if self.pos >= self.buf.len() {
                self.buf.clear();
                self.pos = 0;
                let mut line = String::new();
                if self.inner.read_line(&mut line)? > 0 {
                    if let Ok(mut v) = serde_json::from_str::<Value>(&line)
                        && v["op"] == "threadstate"
                    {
                        v["surviving"].as_array_mut().unwrap().retain(|x| x[1] != self.ada_signing);
                        *self.hid = true;
                        line = format!("{v}\n");
                    }
                    self.buf.extend_from_slice(line.as_bytes());
                }
            }
            Ok(&self.buf[self.pos..])
        }
        fn consume(&mut self, amt: usize) {
            self.pos += amt;
        }
    }
    let ada_signing = s.ada.session.device().unwrap();
    let mut reader = HideAda { inner: &mut p.output, ada_signing, hid: &mut forged, buf: vec![], pos: 0 };
    assert!(
        bo.session
            .membership(
                bo.root(),
                Membership::Rotate { org: "lab", thread: "l" },
                &mut reader,
                p.child.stdin.as_mut().unwrap(),
                &mut Vec::new()
            )
            .is_err()
    );
    assert!(forged);
    // Ada is still a member at epoch 2.
    assert_eq!(s.pipe().request(READ)["op"], "end");
    assert_eq!(s.ada.membership_list(s.path(), "lab", "l").last().unwrap()["epoch"], 2);

    // 2. Bo invites cam, cam accepts; Ada cannot overwrite cam's already-accepted invite.
    bo.membership(
        s.path(),
        Membership::Invite { org: "lab", thread: "l", account: "cam", fingerprint: &cam.fingerprint() },
    )
    .unwrap();
    cam.membership(s.path(), Membership::Accept { org: "lab", thread: "l", issuer_fingerprint: &bo.fingerprint() })
        .unwrap();
    assert!(
        s.ada
            .membership(
                s.path(),
                Membership::Invite { org: "lab", thread: "l", account: "cam", fingerprint: &cam.fingerprint() }
            )
            .is_err()
    );

    // 3. Severing bo (via unapprove) drops bo's accepted invite so ada's rotate excludes BOTH bo and cam.
    s.ada.changed(s.path(), "lab", json!({"action":"unapprove","account":"bo","device":bo.session.device().unwrap()}));
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    assert_eq!(cam.pipe(s.path()).request(READ)["op"], "forbidden");
    let list = s.ada.membership_list(s.path(), "lab", "l");
    assert_eq!(list.last().unwrap()["epoch"], 3);
    assert_eq!(list.iter().filter(|x| x["kind"] == "member").count(), 1);

    // 4. Org audit recorded init, invite, accept, severed, and rotate.
    let actions: Vec<String> = s
        .pipe()
        .manage("lab", json!({"action":"audit"}))["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["change"]["action"].as_str().unwrap().to_owned())
        .collect();
    for expected in [
        "membership_init",
        "membership_invite",
        "membership_accept",
        "membership_severed",
        "membership_rotate",
    ] {
        assert!(actions.iter().any(|a| a == expected), "missing {expected} in {actions:?}");
    }

    // 5. Empty history on a rolled-back relay is rejected BEFORE signing by both `list` and `init`.
    let db = s.db();
    db.execute("DELETE FROM thread_membership_events WHERE org='lab' AND thread='l'", []).unwrap();
    let list_err = s.ada.membership(s.path(), Membership::List { org: "lab", thread: "l" }).unwrap_err();
    assert!(matches!(list_err, SyncError::Other(ref m) if m.contains("rolled back or diverged")), "{list_err:?}");
    let init_err = s.ada.membership(s.path(), Membership::Init { org: "lab", thread: "l" }).unwrap_err();
    assert!(
        matches!(init_err, SyncError::Other(ref m) if m.contains("rolled back or diverged") || m.contains("quarantined")),
        "{init_err:?}"
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM thread_membership_events WHERE org='lab' AND thread='l'", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn confirm_refuses_if_audience_advanced_after_last_inspection() {
    let s = Server::new();
    queue(&s.ada, "held", b"for-epoch-1");
    let bo = s.register("bo");
    // Ada syncs -> pins epoch 2 and holds draft.
    let err = try_sync(&s.ada, &s).unwrap_err();
    assert!(matches!(err, SyncError::Other(ref m) if m.contains("audience changed")), "{err:?}");
    // Before Ada runs confirm, Bo adds Cam (advancing to epoch 3).
    let cam = Server::signup(s.path(), "cam");
    join_org(&s, &s.ada, &cam, "cam");
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"account","target":"cam"}));
    bo.membership_add(s.path(), "lab", "l", "cam", &cam);
    // Ada's confirm must refuse because epoch advanced 2 -> 3 since her last inspection!
    let err = s.ada.membership(s.path(), Membership::Confirm { org: "lab", thread: "l", reviewed: None }).unwrap_err();
    assert!(matches!(err, SyncError::Other(ref m) if m.contains("audience changed")), "{err:?}");
    // After inspecting epoch 3 via list, confirm succeeds and sync publishes.
    assert_eq!(s.ada.membership_list(s.path(), "lab", "l").last().unwrap()["epoch"], 3);
    s.ada.membership(s.path(), Membership::Confirm { org: "lab", thread: "l", reviewed: None }).unwrap();
    sync(&s.ada, &s);
    assert_eq!(read(&s.ada)[0]["id"], "held");
}

#[test]
fn confirming_sends_only_to_the_audience_that_was_shown() {
    let s = Server::new();
    queue(&s.ada, "held", b"for-epoch-1");
    let bo = s.register("bo");
    try_sync(&s.ada, &s).unwrap_err();
    // Shown: ada and bo. Then bo lets cam in.
    let shown = |c: &Client| {
        let drafts = c.session.drafts(c.root(), "lab/l").unwrap();
        (drafts.epoch, drafts.head)
    };
    let two = shown(&s.ada);
    let confirm = |(epoch, head): &(u32, String)| {
        s.ada.membership(s.path(), Membership::Confirm { org: "lab", thread: "l", reviewed: Some((*epoch, head)) })
    };
    let refused = |reviewed: &(u32, String)| {
        let err = format!("{:?}", confirm(reviewed).unwrap_err());
        assert!(err.contains("audience changed"), "{err}");
        let drafts = s.ada.session.drafts(s.ada.root(), "lab/l").unwrap().drafts;
        assert!(drafts[0].held && drafts[0].queued_epoch == 1, "sealed again for someone unseen");
    };
    let cam = Server::signup(s.path(), "cam");
    join_org(&s, &s.ada, &cam, "cam");
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"account","target":"cam"}));
    bo.membership_add(s.path(), "lab", "l", "cam", &cam);
    // Something else on this device, a list of the people or the live thread, learns of cam before the yes.
    assert_eq!(s.ada.membership_list(s.path(), "lab", "l").last().unwrap()["epoch"], 3);
    refused(&two);
    let three = shown(&s.ada);
    assert_eq!(three.0, 3);
    refused(&(3, two.1));
    // Or while it goes on, between its look at the relay and the sealing: the pin moves as soon as it is written.
    let db = local(&s.ada);
    db.execute_batch(
        "CREATE TRIGGER newer AFTER UPDATE ON thread_pin BEGIN
            UPDATE thread_pin SET epoch=4, digest='newer' WHERE log='lab/l'; END",
    )
    .unwrap();
    let err = format!("{:?}", confirm(&three).unwrap_err());
    assert!(err.contains("audience changed (epoch 3 -> 4)"), "{err}");
    let queued: u32 = db.query_row("SELECT epoch FROM thread_outbox", [], |r| r.get(0)).unwrap();
    assert_eq!(queued, 1);
    db.execute_batch("DROP TRIGGER newer").unwrap();
    db.execute("UPDATE thread_pin SET epoch=?1, digest=?2 WHERE log='lab/l'", (three.0, &three.1)).unwrap();
    confirm(&three).unwrap();
    sync(&s.ada, &s);
    assert_eq!(read(&s.ada)[0]["id"], "held");
}

#[test]
fn global_prune_never_leaks_triggering_actor_across_organizations() {
    let s = Server::new();
    let bo = s.register("bo");
    let cam = Server::signup(s.path(), "cam");
    cam.changed(s.path(), "other", json!({"action":"create"}));
    cam.changed(s.path(), "other", json!({"action":"thread_create","thread":"priv"}));
    cam.membership_init(s.path(), "other", "priv");
    cam.changed(s.path(), "other", json!({"action":"invite","account":"bo"}));
    bo.changed(s.path(), "other", json!({"action":"accept"}));
    cam.changed(s.path(), "other", json!({"action":"approve","account":"bo","device":bo.session.device().unwrap()}));
    cam.changed(s.path(), "other", json!({"action":"thread_share","thread":"priv","kind":"account","target":"bo"}));
    cam.membership_add(s.path(), "other", "priv", "bo", &bo);
    // Bo's device expires; ada (not in `other`) triggers global prune by unsharing bo in `lab`.
    s.db()
        .execute("UPDATE device_keys SET expires=unixepoch() WHERE signing=?1", [bo.session.device().unwrap()])
        .unwrap();
    s.ada.changed(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"account","target":"bo"}));
    // `other`'s audit must record bo's severance attributed to bo's own expired device, NEVER leaking ada!
    let other_audit = cam.pipe(s.path()).manage("other", json!({"action":"audit"}));
    let items = other_audit["items"].as_array().unwrap();
    let severed = items
        .iter()
        .find(|row| row["change"]["action"] == "membership_severed")
        .expect("missing membership_severed in other");
    assert_eq!(severed["actor"], "bo");
    assert_eq!(severed["device"], bo.session.device().unwrap());
    assert!(items.iter().all(|row| row["actor"] != "ada"));
}
