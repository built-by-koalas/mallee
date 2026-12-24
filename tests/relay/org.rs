use super::*;

const READ: &str = r#"{"op":"read","log":"lab/l","after":0}"#;
const APPEND: &str = r#"{"op":"append","log":"lab/l","id":"no","body":"AA==","epoch":1}"#;
const LIST: &str = r#"{"op":"manage","command":{"action":"list"}}"#;

fn denied(reply: Value) {
    assert_eq!(reply, json!({"op":"forbidden"}));
}

fn admin(s: &Server) -> Client {
    let ben = s.register("ben");
    s.ada.changed(s.path(), "lab", json!({"action":"role","account":"ben","role":"admin"}));
    ben
}

fn join(s: &Server, manager: &Client, member: &Client, name: &str) {
    manager.changed(s.path(), "lab", json!({"action":"invite","account":name}));
    member.changed(s.path(), "lab", json!({"action":"accept"}));
    manager.changed(
        s.path(),
        "lab",
        json!({"action":"approve","account":name,"device":member.session.device().unwrap()}),
    );
}

#[test]
fn two_orgs_and_group_removal_cut_off_an_open_pipe_and_keep_the_offline_draft() {
    let s = Server::new();
    let ben = admin(&s);
    let cam = Server::signup(s.path(), "cam");
    cam.changed(s.path(), "other", json!({"action":"create"}));
    cam.changed(s.path(), "other", json!({"action":"thread_create","thread":"l"}));
    cam.membership_init(s.path(), "other", "l");
    join(&s, &ben, &cam, "cam");
    let mut member = cam.pipe(s.path());
    let mut manager = ben.pipe(s.path());
    let labs = member.request(LIST);
    assert_eq!(
        labs["items"],
        json!([
            {"kind":"organization","org":"lab","role":"member","approved":true},
            {"kind":"organization","org":"other","role":"owner","approved":true}
        ])
    );
    for (org, pipe) in [("lab", &mut manager), ("other", &mut member)] {
        assert_eq!(pipe.manage(org, json!({"action":"group_create","group":"backend"}))["op"], "changed");
        assert_eq!(pipe.manage(org, json!({"action":"group_add","group":"backend","account":"cam"}))["op"], "changed");
    }
    denied(manager.manage("other", json!({"action":"group_remove","group":"backend","account":"cam"})));
    denied(manager.manage("other", json!({"action":"audit"})));
    denied(member.request(READ));
    ben.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"group","target":"backend"}));
    s.ada.membership_add(s.path(), "lab", "l", "cam", &cam);
    queue(&s.ada, "first", b"synthetic");
    sync(&s.ada, &s);
    sync(&cam, &s);
    assert_eq!(read(&cam), read(&s.ada));
    assert_eq!(
        member.manage("lab", json!({"action":"thread_list"}))["items"],
        json!([{"kind":"thread","thread":"l","access":true}])
    );
    queue(&cam, "offline", b"unsent");
    ben.changed(s.path(), "lab", json!({"action":"group_remove","group":"backend","account":"cam"}));
    for request in
        [READ, APPEND, r#"{"op":"read","log":"lab/l","after":99}"#, r#"{"op":"read","log":"lab/unknown","after":0}"#]
    {
        denied(member.request(request));
    }
    assert_eq!(member.manage("lab", json!({"action":"thread_list"}))["items"], json!([]));
    assert_eq!(member.manage("lab", json!({"action":"group_list"}))["items"], json!([]));
    assert!(matches!(try_sync(&cam,&s),Err(mallee::relay::client::SyncError::Other(e)) if e.contains("refused")));
    assert_eq!(read(&cam), read(&s.ada)); // A cached copy cannot be recalled.
    let (ok, requests) = cam.scripted("lab/l", b"{\"op\":\"forbidden\"}\n");
    assert!(!ok && requests.len() == 1 && requests[0]["op"] == "read");
    assert_eq!(member.request(&cam.append_json("other/l", "first", &[0]))["seq"], 1);
    assert_eq!(member.manage("other", json!({"action":"group_list"}))["items"][0]["account"], "cam");
    assert_eq!(s.serve(&format!("{READ}\n")).last().unwrap()["seq"], 1);
    // Re-adding to the group does not revive cam's severed thread membership.
    ben.changed(s.path(), "lab", json!({"action":"group_add","group":"backend","account":"cam"}));
    denied(member.request(READ));
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    s.ada.membership_add(s.path(), "lab", "l", "cam", &cam);
    assert!(
        matches!(try_sync(&cam, &s), Err(mallee::relay::client::SyncError::Other(e)) if e.contains("audience changed"))
    );
    cam.membership(s.path(), Membership::Confirm { org: "lab", thread: "l", reviewed: None }).unwrap();
    sync(&cam, &s);
    assert_eq!(read(&cam)[1]["id"], "offline");
    let log = manager.manage("lab", json!({"action":"audit"}));
    let removed =
        log["items"].as_array().unwrap().iter().find(|row| row["change"]["action"] == "group_remove").unwrap();
    assert_eq!(removed["actor"], "ben");
    assert_eq!(removed["change"], json!({"action":"group_remove","group":"backend","account":"cam"}));
}

#[test]
fn members_cannot_administer_or_share_even_their_own_threads() {
    let s = Server::new();
    let bo = s.register("bo");
    let mut p = bo.pipe(s.path());
    assert_eq!(p.manage("lab", json!({"action":"thread_create","thread":"private"}))["op"], "changed");
    bo.membership_init(s.path(), "lab", "private");
    let private = r#"{"op":"read","log":"lab/private","after":0}"#;
    assert_eq!(p.request(private)["op"], "end");
    denied(s.pipe().request(private));
    let threads = s.pipe().manage("lab", json!({"action":"thread_list"}));
    assert_eq!(
        threads["items"].as_array().unwrap().last().unwrap(),
        &json!({"kind":"thread","thread":"private","access":false})
    );
    for command in [
        json!({"action":"group_create","group":"design"}),
        json!({"action":"invite","account":"new"}),
        json!({"action":"role","account":"bo","role":"admin"}),
        json!({"action":"thread_share","thread":"private","kind":"account","target":"ada"}),
        json!({"action":"thread_unshare","thread":"l","kind":"account","target":"ada"}),
        json!({"action":"members"}),
        json!({"action":"audit"}),
        json!({"action":"revoke","account":"ada"}),
        json!({"action":"remove","account":"ada"}),
    ] {
        denied(p.manage("lab", command));
    }
    assert_eq!(p.manage("lab", json!({"action":"devices"}))["items"].as_array().unwrap().len(), 1);
    assert_eq!(p.manage("lab", json!({"action":"group_create","group":"design","actor":"ada"}))["op"], "invalid");
    assert_eq!(p.request(LIST)["op"], "unauthorized");
    assert_eq!(raw(s.path(), &format!("{LIST}\n")), [json!({"op":"unauthorized"})]);
}

#[test]
fn an_admin_cannot_promote_a_member_or_disable_an_owner_or_peer() {
    let s = Server::new();
    let ben = admin(&s);
    let cam = s.register("cam");
    let mut p = ben.pipe(s.path());
    denied(p.manage("lab", json!({"action":"role","account":"cam","role":"owner"})));
    s.ada.changed(s.path(), "lab", json!({"action":"role","account":"cam","role":"admin"}));
    let replacement = Client::login(s.path(), "ada");
    s.ada.enroll(s.path(), &replacement);
    replacement.changed(s.path(), "lab", json!({"action":"request_device"}));
    denied(p.manage("lab", json!({"action":"approve","account":"ada","device":replacement.session.device().unwrap()})));
    for (account, client) in [("ada", &s.ada), ("cam", &cam), ("ben", &ben)] {
        for action in ["remove", "revoke"] {
            denied(p.manage("lab", json!({"action":action,"account":account})));
        }
        denied(p.manage("lab", json!({"action":"role","account":account,"role":"member"})));
        denied(
            p.manage("lab", json!({"action":"unapprove","account":account,"device":client.session.device().unwrap()})),
        );
        assert_eq!(client.pipe(s.path()).request(READ)["op"], "end");
    }
}

#[test]
fn invitations_and_approvals_use_the_target_account_and_proven_key() {
    let s = Server::new();
    let bo = Server::signup(s.path(), "bo");
    let cam = Server::signup(s.path(), "cam");
    let mut owner = s.pipe();
    let mut b = bo.pipe(s.path());
    let key = bo.session.device().unwrap();
    s.ada.changed(s.path(), "lab", json!({"action":"invite","account":"bo"}));
    assert_eq!(b.request(LIST)["items"], json!([{"kind":"organization","org":"lab","role":null,"approved":false}]));
    denied(cam.manage(s.path(), "lab", json!({"action":"accept"})));
    denied(b.manage("lab", json!({"action":"request_device"})));
    s.ada.changed(s.path(), "lab", json!({"action":"remove","account":"bo"}));
    denied(b.manage("lab", json!({"action":"accept"})));
    s.ada.changed(s.path(), "lab", json!({"action":"invite","account":"bo"}));
    bo.changed(s.path(), "lab", json!({"action":"accept"}));
    denied(b.manage("lab", json!({"action":"accept"})));
    denied(b.manage("lab", json!({"action":"thread_create","thread":"new"})));
    denied(owner.manage("lab", json!({"action":"role","account":"bo","role":"owner"})));
    denied(owner.manage("lab", json!({"action":"approve","account":"bo","device":cam.session.device().unwrap()})));
    denied(b.manage("lab", json!({"action":"approve","account":"bo","device":key})));
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"account","target":"bo"}));
    denied(b.request(READ));
    assert_eq!(b.request(LIST)["items"][0]["approved"], false);
    s.ada.changed(s.path(), "lab", json!({"action":"approve","account":"bo","device":key}));
    s.ada.membership_add(s.path(), "lab", "l", "bo", &bo);
    assert_eq!(b.request(READ)["op"], "end");
    let second = Client::login(s.path(), "bo");
    bo.enroll(s.path(), &second);
    denied(second.pipe(s.path()).request(READ));
    denied(owner.manage("lab", json!({"action":"approve","account":"bo","device":second.session.device().unwrap()})));
    second.changed(s.path(), "lab", json!({"action":"request_device"}));
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"approve","account":"bo","device":second.session.device().unwrap()}),
    );
    bo.membership_add(s.path(), "lab", "l", "bo", &second);
    s.ada.changed(s.path(), "lab", json!({"action":"unapprove","account":"bo","device":key}));
    denied(b.request(READ));
    denied(b.manage("lab", json!({"action":"group_list"})));
    assert_eq!(second.pipe(s.path()).request(READ)["op"], "end");
}

#[test]
fn a_departing_owner_cannot_rely_on_a_signed_out_or_revoked_coowner() {
    for revoked in [false, true] {
        let s = Server::new();
        let bo = s.register("bo");
        s.ada.changed(s.path(), "lab", json!({"action":"role","account":"bo","role":"owner"}));
        let fresh = Client::login(s.path(), "bo");
        bo.enroll(s.path(), &fresh);
        if revoked {
            s.ada.changed(s.path(), "lab", json!({"action":"revoke","account":"bo"}));
        } else {
            let logout = json!({"op":"logout","token":bo.credentials()["token"]});
            assert_eq!(raw(s.path(), &format!("{logout}\n"))[0]["op"], "loggedout");
        }
        let mut owner = s.pipe();
        denied(owner.manage("lab", json!({"action":"role","account":"ada","role":"admin"})));
        denied(owner.manage("lab", json!({"action":"remove","account":"ada"})));
        assert_eq!(owner.request(LIST)["items"][0]["role"], "owner");
        let fresh = Client::login_as(s.path(), "bo", PASSWORD, fresh.seed).unwrap();
        fresh.changed(s.path(), "lab", json!({"action":"request_device"}));
        let key = fresh.session.device().unwrap();
        s.ada.changed(s.path(), "lab", json!({"action":"approve","account":"bo","device":key}));
        let expire = |seconds| {
            s.db()
                .execute("UPDATE sessions SET expires=unixepoch()+?1 WHERE device=?2", rusqlite::params![seconds, key])
                .unwrap();
        };
        expire(0);
        denied(owner.manage("lab", json!({"action":"remove","account":"ada"})));
        expire(300);
        s.ada.changed(s.path(), "lab", json!({"action":"remove","account":"ada"}));
    }
}

#[test]
fn concurrent_owner_departures_leave_an_approved_owner() {
    let s = Server::new();
    let bo = s.register("bo");
    let mut owner = s.pipe();
    denied(owner.manage("lab", json!({"action":"remove","account":"ada"})));
    denied(owner.manage("lab", json!({"action":"unapprove","account":"ada","device":s.ada.session.device().unwrap()})));
    s.ada.changed(s.path(), "lab", json!({"action":"role","account":"bo","role":"owner"}));
    denied(owner.manage("lab", json!({"action":"remove","account":"bo"})));
    denied(owner.manage("lab", json!({"action":"role","account":"bo","role":"admin"})));
    denied(owner.manage("lab", json!({"action":"unapprove","account":"bo","device":bo.session.device().unwrap()})));
    let gate = std::sync::Barrier::new(2);
    let mut second = bo.pipe(s.path());
    let step_down = |pipe: &mut Pipe, account: &str| {
        gate.wait();
        pipe.manage("lab", json!({"action":"role","account":account,"role":"member"}))
    };
    let replies = std::thread::scope(|scope| {
        let first = scope.spawn(|| step_down(&mut owner, "ada"));
        [step_down(&mut second, "bo"), first.join().unwrap()]
    });
    assert_eq!(replies.iter().filter(|r| r["op"] == "changed").count(), 1);
    assert_eq!(replies.iter().filter(|r| r["op"] == "forbidden").count(), 1);
    let roles = [owner.request(LIST), second.request(LIST)];
    assert_eq!(
        roles.iter().filter(|r| r["items"][0]["role"] == "owner" && r["items"][0]["approved"] == true).count(),
        1
    );
}

#[test]
fn revocation_is_limited_to_one_organization_and_all_current_sessions_of_the_member() {
    let s = Server::new();
    let ben = admin(&s);
    let cam = s.register("cam");
    cam.changed(s.path(), "other", json!({"action":"create"}));
    cam.changed(s.path(), "other", json!({"action":"thread_create","thread":"l"}));
    cam.membership_init(s.path(), "other", "l");
    let second = Client::login(s.path(), "cam");
    cam.enroll(s.path(), &second);
    second.changed(s.path(), "lab", json!({"action":"request_device"}));
    ben.changed(s.path(), "lab", json!({"action":"approve","account":"cam","device":second.session.device().unwrap()}));
    cam.membership_add(s.path(), "lab", "l", "cam", &second);
    let mut old = cam.pipe(s.path());
    let mut other = second.pipe(s.path());
    assert_eq!(old.request(READ)["op"], "end");
    assert_eq!(other.request(READ)["op"], "end");
    ben.changed(s.path(), "lab", json!({"action":"revoke","account":"cam"}));
    for pipe in [&mut old, &mut other] {
        denied(pipe.request(READ));
        denied(pipe.request(APPEND));
        denied(pipe.manage("lab", json!({"action":"group_list"})));
        denied(pipe.manage("lab", json!({"action":"request_device"})));
    }
    denied(cam.pipe(s.path()).request(READ));
    assert_eq!(
        old.request(LIST)["items"],
        json!([{"kind":"organization","org":"other","role":"owner","approved":true}])
    );
    assert_eq!(old.request(r#"{"op":"read","log":"other/l","after":0}"#)["op"], "end");
    assert_eq!(s.pipe().request(READ)["op"], "end");
    let new = Client::login(s.path(), "cam");
    cam.enroll(s.path(), &new);
    new.changed(s.path(), "lab", json!({"action":"request_device"}));
    ben.changed(s.path(), "lab", json!({"action":"approve","account":"cam","device":new.session.device().unwrap()}));
    s.ada.membership_add(s.path(), "lab", "l", "cam", &new);
    assert_eq!(new.pipe(s.path()).request(READ)["op"], "end");
    denied(old.request(READ));
    assert_eq!(
        raw(s.path(), &format!("{}\n", json!({"op":"logout","token":cam.credentials()["token"]})))[0]["op"],
        "loggedout"
    );
    assert_eq!(s.db().query_row("SELECT count(*) FROM revoked", [], |r| r.get::<_, u32>(0)).unwrap(), 1);
    ben.changed(s.path(), "lab", json!({"action":"revoke","account":"cam"}));
    denied(new.pipe(s.path()).request(READ));
    assert_eq!(s.db().query_row("SELECT count(*) FROM revocations", [], |r| r.get::<_, u32>(0)).unwrap(), 1);
}

#[test]
fn access_is_the_union_of_grants_and_rejoining_restores_none_of_them() {
    let s = Server::new();
    let bo = s.register("bo");
    let mut b = bo.pipe(s.path());
    let grant = |action, kind, target| {
        s.ada.changed(s.path(), "lab", json!({"action":action,"thread":"l","kind":kind,"target":target}))
    };
    s.ada.changed(s.path(), "lab", json!({"action":"group_create","group":"design"}));
    s.ada.changed(s.path(), "lab", json!({"action":"group_add","group":"design","account":"bo"}));
    let kept = |kind, target| {
        s.ada.kept(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":kind,"target":target}))
    };
    grant("thread_share", "group", "design");
    kept("account", "bo");
    assert_eq!(b.request(READ)["op"], "end");
    grant("thread_share", "account", "bo");
    kept("group", "design");
    assert_eq!(b.request(READ)["op"], "end");
    grant("thread_share", "group", "design");
    s.ada.changed(s.path(), "lab", json!({"action":"remove","account":"bo"}));
    denied(b.request(READ));
    denied(b.manage("lab", json!({"action":"request_device"})));
    denied(s.pipe().manage("lab", json!({"action":"group_add","group":"design","account":"bo"})));
    denied(s.pipe().manage("lab", json!({"action":"thread_share","thread":"l","kind":"account","target":"bo"})));
    join(&s, &s.ada, &bo, "bo");
    denied(b.request(READ));
    assert_eq!(b.manage("lab", json!({"action":"group_list"}))["items"], json!([]));
    assert_eq!(
        s.db().query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, u32>(0)).unwrap(),
        0
    );
}

#[test]
fn losing_the_last_group_grant_interrupts_an_in_progress_replay() {
    let s = Server::new();
    let bo = Server::signup(s.path(), "bo");
    join(&s, &s.ada, &bo, "bo");
    s.ada.changed(s.path(), "lab", json!({"action":"group_create","group":"design"}));
    s.ada.changed(s.path(), "lab", json!({"action":"group_add","group":"design","account":"bo"}));
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"group","target":"design"}));
    s.ada.membership_add(s.path(), "lab", "l", "bo", &bo);
    s.db()
        .execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<64)
         INSERT INTO thread_events SELECT 'lab/l',i,'event-'||i,zeroblob(65536),lower(hex(zeroblob(32))) FROM n;",
        )
        .unwrap();
    let mut pipe = bo.pipe(s.path());
    assert_eq!(pipe.request(READ)["op"], "event");
    s.ada.changed(s.path(), "lab", json!({"action":"group_remove","group":"design","account":"bo"}));
    for _ in 1..64 {
        let row = pipe.receive();
        if row["op"] == "forbidden" {
            denied(pipe.request(APPEND));
            return;
        }
        assert_eq!(row["op"], "event");
    }
    panic!("relay sent every event despite group removal");
}

#[test]
fn an_audit_failure_rolls_back_the_change_and_successes_page_in_sequence() {
    use std::io::BufRead;
    let s = Server::new();
    let db = s.db();
    let mut pipe = s.pipe();
    let before = pipe.manage("lab", json!({"action":"audit"}))["items"].as_array().unwrap().len();
    db.execute_batch("CREATE TRIGGER stop_audit BEFORE INSERT ON audit BEGIN SELECT RAISE(ABORT,'audit failed'); END;")
        .unwrap();
    let command = json!({"op":"manage","org":"lab","command":{"action":"group_create","group":"blocked"}});
    writeln!(pipe.child.stdin.as_mut().unwrap(), "{command}").unwrap();
    assert_eq!(pipe.output.read_line(&mut String::new()).unwrap(), 0);
    assert!(!pipe.child.wait().unwrap().success());
    db.execute_batch("DROP TRIGGER stop_audit").unwrap();
    let mut pipe = s.pipe();
    assert_eq!(pipe.manage("lab", json!({"action":"group_list"}))["items"], json!([]));
    for i in 0..65 {
        assert_eq!(pipe.manage("lab", json!({"action":"group_create","group":format!("group-{i}")}))["op"], "changed");
    }
    denied(pipe.manage("lab", json!({"action":"group_create","group":"group-0"})));
    let first = pipe.manage("lab", json!({"action":"audit"}));
    let last = pipe.request(r#"{"op":"manage","org":"lab","command":{"action":"audit"},"offset":64}"#);
    assert_eq!(first["more"], true);
    assert_eq!(first["items"].as_array().unwrap().len(), 64);
    assert_eq!(last["more"], false);
    let rows = first["items"].as_array().unwrap().iter().chain(last["items"].as_array().unwrap()).collect::<Vec<_>>();
    assert_eq!(rows.len(), before + 65);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row["seq"], i + 1);
        assert_eq!(row["actor"], "ada");
        assert_eq!(row["device"], s.ada.session.device().unwrap());
        assert!(row["at"].as_i64().unwrap() > 0);
        assert!(!row.to_string().contains(s.ada.credentials()["token"].as_str().unwrap()));
    }
    assert_eq!(rows.last().unwrap()["change"], json!({"action":"group_create","group":"group-64"}));
    assert_eq!(
        pipe.request(r#"{"op":"manage","org":"lab","command":{"action":"group_create","group":"x"},"offset":64}"#)["op"],
        "invalid"
    );
}

#[test]
fn path_aliases_and_forged_management_fields_are_rejected() {
    let s = Server::new();
    for bad in ["lab", "/l", "lab/", "lab/./l", "lab/l/x", "lab/L", "lab/a b", "../l", "lab/l\0"] {
        let req = json!({"op":"append","log":bad,"id":"a","body":"AA==","epoch":1});
        assert_eq!(s.pipe().request(&req.to_string())["op"], "invalid");
        assert!(s.ada.session.queue(s.ada.root(), bad, "a", &b"ignored"[..]).is_err());
    }
    for bad in [
        r#"{"op":"manage","org":"lab","role":"owner","command":{"action":"audit"}}"#,
        r#"{"op":"manage","org":"lab","command":{"action":"create","owner":"ada"}}"#,
        r#"{"op":"manage","org":"lab","command":{"action":"role","account":"ada","role":"root"}}"#,
        r#"{"op":"manage","org":"lab/private","command":{"action":"create"}}"#,
        r#"{"op":"manage","org":"lab","command":{"action":"thread_create","thread":"l/t"}}"#,
    ] {
        let response = s.pipe().request(bad);
        assert!(matches!(response["op"].as_str(), Some("invalid" | "forbidden")), "{response}");
    }
}

#[test]
fn a_coowner_can_contain_a_lost_device_without_stripping_ownership() {
    let s = Server::new();
    let bo = s.register("bo");
    s.ada.changed(s.path(), "lab", json!({"action":"role","account":"bo","role":"owner"}));
    let spare = Client::login(s.path(), "bo");
    bo.enroll(s.path(), &spare);
    spare.changed(s.path(), "lab", json!({"action":"request_device"}));
    s.ada.changed(s.path(), "lab", json!({"action":"approve","account":"bo","device":spare.session.device().unwrap()}));
    let mut old = bo.pipe(s.path());
    let disable = json!({"action":"unapprove","account":"bo","device":bo.session.device().unwrap()});
    denied(s.pipe().manage("lab", disable.clone()));
    s.ada.changed(s.path(), "lab", json!({"action":"revoke","account":"bo"}));
    denied(old.request(READ));
    denied(old.manage("lab", json!({"action":"members"})));
    // A long-lost key still marked approved cannot stand in for a verified replacement.
    denied(s.pipe().manage("lab", disable.clone()));
    let fresh = Client::login(s.path(), "bo");
    bo.enroll(s.path(), &fresh);
    fresh.changed(s.path(), "lab", json!({"action":"request_device"}));
    s.ada.changed(s.path(), "lab", json!({"action":"approve","account":"bo","device":fresh.session.device().unwrap()}));
    s.ada.membership_add(s.path(), "lab", "l", "bo", &fresh);
    s.db().execute("UPDATE revocations SET at=unixepoch()-900", []).unwrap();
    denied(s.pipe().manage("lab", disable.clone()));
    s.db().execute("UPDATE revocations SET at=unixepoch()", []).unwrap();
    s.ada.changed(s.path(), "lab", disable);
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"unapprove","account":"bo","device":spare.session.device().unwrap()}),
    );
    assert_eq!(fresh.pipe(s.path()).request(LIST)["items"][0]["role"], "owner");
    denied(
        s.pipe().manage("lab", json!({"action":"unapprove","account":"bo","device":fresh.session.device().unwrap()})),
    );
    denied(s.pipe().manage("lab", json!({"action":"remove","account":"bo"})));
    assert_eq!(fresh.pipe(s.path()).request(READ)["op"], "end");
}

#[test]
fn malformed_org_commands_fail_before_keychain_or_local_database_access() {
    let d = tempfile::tempdir().unwrap();
    for args in [
        &["org"][..],
        &["org", "bogus"],
        &["org", "role", "lab", "ada", "root"],
        &["org", "approve", "lab", "ada", "malformed"],
        &["group", "add", "lab", "missing"],
        &["thread", "share", "lab", "demo", "invalid", "bo"],
        &["thread", "create", "../lab", "demo"],
        &["org", "list", "extra", "--stdio"],
        &["group", "list", "lab", "--bogus"],
    ] {
        let result = run(d.path(), args, b"");
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && result.stdout.is_empty() && err.contains("mallee relay org list"),
            "{args:?}: {err}"
        );
        assert!(!d.path().join("mallee").exists());
    }
}

#[test]
fn coowner_revocations_allow_time_to_recover() {
    let s = Server::new();
    let bo = s.register("bo");
    s.ada.changed(s.path(), "lab", json!({"action":"role","account":"bo","role":"owner"}));
    let revoke = json!({"action":"revoke","account":"bo"});
    s.ada.changed(s.path(), "lab", revoke.clone());
    denied(bo.pipe(s.path()).request(READ));
    denied(s.pipe().manage("lab", revoke.clone()));
    s.db().execute("UPDATE revocations SET at=unixepoch()-900", []).unwrap();
    s.ada.changed(s.path(), "lab", revoke);
}

#[test]
fn unsharing_one_grant_says_who_still_reads_by_another() {
    let s = Server::new();
    let _bo = s.register("bo");
    let mut owner = s.ada.pipe(s.path());
    let mut say = |action: Value| owner.manage("lab", action);
    say(json!({"action":"group_create","group":"backend"}));
    say(json!({"action":"group_add","group":"backend","account":"bo"}));
    say(json!({"action":"thread_share","thread":"l","kind":"group","target":"backend"}));
    let unshare = |kind: &str, target: &str| json!({"action":"thread_unshare","thread":"l","kind":kind,"target":target});
    assert_eq!(say(unshare("account", "bo")), json!({"op":"changed","still":["bo can still read lab/l"]}));
    assert_eq!(say(unshare("group", "backend")), json!({"op":"changed"}));
}
