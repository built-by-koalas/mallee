use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

const READ: &str = r#"{"op":"read","log":"lab/l","after":0}"#;

pub(super) fn prove(hello: &Value, account: &str, token: &str, key: &SigningKey) -> Value {
    let origin = hello["origin"].as_str().unwrap();
    let challenge = hello["challenge"].as_str().unwrap();
    let mut session = String::new();
    use std::fmt::Write as _;
    for byte in Sha256::digest(token.as_bytes()) {
        write!(session, "{byte:02x}").unwrap();
    }
    let device = URL_SAFE_NO_PAD.encode(key.verifying_key().as_bytes());
    let signed = format!("mallee-device-v1\0{origin}\0{challenge}\0{account}\0{session}\0{device}");
    json!({"op":"prove","device":device,"signature":URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).to_bytes())})
}

#[test]
fn a_session_requires_proof_from_its_original_device_on_each_pipe() {
    let s = Server::new();
    let mut pipe = Pipe::open(s.path());
    let hello = pipe.receive();
    let login = pipe.request(&json!({"op":"login","name":"ada","password":PASSWORD}).to_string());
    let account = login["user"]["account"].as_str().unwrap();
    let token = login["token"].as_str().unwrap();
    let key = SigningKey::from_bytes(&[7; 32]);
    let proof = prove(&hello, account, token, &key);
    assert_eq!(pipe.request(READ)["op"], "unauthorized");
    assert_eq!(pipe.request(&proof.to_string())["op"], "ready");
    assert_eq!(pipe.request(READ)["op"], "forbidden");
    let resume = json!({"op":"whoami","token":token}).to_string();
    assert_eq!(pipe.request(&resume)["op"], "identity");
    assert_eq!(pipe.request(&proof.to_string())["op"], "unauthorized");
    assert_eq!(pipe.request(READ)["op"], "unauthorized");
    for attempt in ["reused", "other", "wrong-account", "wrong-token", "valid"] {
        let mut next = Pipe::open(s.path());
        let hello = next.receive();
        assert_eq!(next.request(&resume)["op"], "identity");
        assert_eq!(next.request(READ)["op"], "unauthorized");
        let claim = match attempt {
            "reused" => proof.clone(),
            "other" => prove(&hello, account, token, &SigningKey::from_bytes(&[8; 32])),
            "wrong-account" => prove(&hello, "another", token, &key),
            "wrong-token" => prove(&hello, account, "another", &key),
            _ => prove(&hello, account, token, &key),
        };
        let valid = attempt == "valid";
        assert_eq!(next.request(&claim.to_string())["op"], if valid { "ready" } else { "unauthorized" }, "{attempt}");
        assert_eq!(next.request(READ)["op"], if valid { "forbidden" } else { "unauthorized" }, "{attempt}");
    }
}

fn legacy_store(s: &Server, version: u32) -> (tempfile::TempDir, rusqlite::Connection) {
    let older = tempfile::tempdir().unwrap();
    let store = older.path().join("mallee/relay");
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&store).unwrap();
    let db = rusqlite::Connection::open(store.join("relay.db")).unwrap();
    db.execute("ATTACH DATABASE ?1 AS fixture", [s.path().join("mallee/relay/relay.db").to_str().unwrap()]).unwrap();
    db.execute_batch(
        "CREATE TABLE accounts(id TEXT PRIMARY KEY,name TEXT UNIQUE,password_hash TEXT);
        INSERT INTO accounts SELECT * FROM fixture.accounts;
        CREATE TABLE relay AS SELECT * FROM fixture.relay;
        CREATE TABLE attempts(bucket TEXT PRIMARY KEY,until INTEGER,count INTEGER);
        CREATE TABLE events AS SELECT * FROM fixture.thread_events;
        INSERT INTO events VALUES('lab/l',1,'old',x'ff',lower(hex(zeroblob(32))));
        CREATE TABLE sessions(digest BLOB PRIMARY KEY,account TEXT,expires INTEGER,device TEXT NOT NULL);
        INSERT INTO sessions SELECT digest,account,expires,device FROM fixture.sessions;
        DETACH DATABASE fixture;",
    )
    .unwrap();
    if version == 2 {
        db.execute_batch("ALTER TABLE sessions DROP COLUMN device;").unwrap();
    }
    db.pragma_update(None, "user_version", version).unwrap();
    (older, db)
}

#[test]
fn upgrading_a_device_store_keeps_bound_sessions_without_reassigning_the_old_log() {
    let s = Server::new();
    let (older, db) = legacy_store(&s, 3);
    s.ada.init(older.path());
    let mut p = s.ada.pipe(older.path());
    assert_eq!(p.request(READ)["op"], "forbidden");
    assert_eq!(p.manage("lab", json!({"action":"create"}))["op"], "changed");
    assert_eq!(p.manage("lab", json!({"action":"thread_create","thread":"l"}))["op"], "changed");
    use std::os::unix::fs::PermissionsExt;
    let fresh_root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(fresh_root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut mp = s.ada.pipe(older.path());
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
    assert_eq!(p.request(READ), json!({"op":"end","log":"lab/l","seq":0}));
    assert_eq!(db.query_row("SELECT body FROM unscoped_events", [], |r| r.get::<_, Vec<u8>>(0)).unwrap(), [255]);
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 8);
}

#[test]
fn upgrading_a_login_store_preserves_accounts_and_revokes_unbound_sessions() {
    let s = Server::new();
    let prior = s.ada.credentials();
    let (older, db) = legacy_store(&s, 2);
    let query = json!({"op":"whoami","token":prior["token"]});
    assert_eq!(raw(older.path(), &format!("{query}\n")), [json!({"op":"unauthorized"})]);
    let owner = Client::login(older.path(), "ada");
    owner.init(older.path());
    owner.changed(older.path(), "lab", json!({"action":"create"}));
    owner.changed(older.path(), "lab", json!({"action":"thread_create","thread":"l"}));
    owner.membership_init(older.path(), "lab", "l");
    assert_eq!(owner.pipe(older.path()).request(READ), json!({"op":"end","log":"lab/l","seq":0}));
    assert_eq!(db.query_row("SELECT body FROM unscoped_events", [], |r| r.get::<_, Vec<u8>>(0)).unwrap(), [255]);
    let current = owner.credentials();
    assert_eq!(current["origin"], prior["origin"]);
    assert_eq!(current["user"]["account"], prior["user"]["account"]);
    assert_eq!(
        db.query_row("SELECT count(*) FROM sessions WHERE device IS NOT NULL", [], |r| r.get::<_, i64>(0)).unwrap(),
        1
    );
}

#[test]
fn refusal_during_device_proof_does_not_send_a_log_or_draft() {
    let s = Server::new();
    let ada = &s.ada;
    queue(ada, "offline", b"private");
    let key = ada.credentials();
    let hello = json!({"relay":9,"origin":key["origin"],"challenge":"0".repeat(64)});
    let identity = json!({"op":"identity","user":key["user"]});
    let denied = json!({"op":"unauthorized"});
    let mut out = vec![];
    let input = format!("{hello}\n{identity}\n{denied}\n");
    let result = ada.session.sync(ada.root(), "lab/l", &mut input.as_bytes(), &mut out);
    assert!(matches!(result, Err(mallee::relay::client::SyncError::Refused)));
    let ops = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["op"].clone())
        .collect::<Vec<_>>();
    assert_eq!(ops, [json!("whoami"), json!("prove")]);
    sync(ada, &s);
    assert_eq!(read(ada)[0]["id"], "offline");
}

#[test]
fn an_abandoned_or_failed_enrollment_never_issues_a_resumable_session() {
    let s = Server::new();
    for fail in [false, true] {
        let mut p = Pipe::open(s.path());
        let hello = p.receive();
        let login = p.request(&json!({"op":"login","name":"ada","password":PASSWORD}).to_string());
        let token = login["token"].as_str().unwrap();
        let key = SigningKey::from_bytes(&[7; 32]);
        let account = login["user"]["account"].as_str().unwrap();
        if fail {
            let bad = prove(&hello, account, "different", &key);
            assert_eq!(p.request(&bad.to_string())["op"], "unauthorized");
            assert_eq!(p.request(&prove(&hello, account, token, &key).to_string())["op"], "unauthorized");
        }
        drop(p);
        let mut other = Pipe::open(s.path());
        let hello = other.receive();
        let resume = json!({"op":"whoami","token":token});
        assert_eq!(other.request(&resume.to_string())["op"], "unauthorized");
        assert_eq!(other.request(&prove(&hello, account, token, &key).to_string())["op"], "unauthorized");
        assert_eq!(other.request(READ)["op"], "unauthorized");
        assert_eq!(s.db().query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }
}

#[test]
fn a_missing_device_key_prevents_local_access_and_sends_nothing() {
    let s = Server::new();
    let a = &s.ada;
    queue(a, "queued", b"private");
    let stored = a.credentials();
    assert!(stored.get("key").is_none());
    let missing: mallee::relay::client::Session = serde_json::from_value(stored).unwrap();
    let mut out = vec![];
    assert!(missing.read(a.root(), "lab/l", &mut out).is_err());
    assert!(missing.queue(a.root(), "lab/l", "x", &b"bytes"[..]).is_err());
    let mut p = Pipe::open(s.path());
    assert!(missing.sync(a.root(), "lab/l", &mut p.output, &mut out).is_err());
    assert!(out.is_empty());
    sync(a, &s);
    assert_eq!(read(a)[0]["id"], "queued");
}

#[test]
fn a_password_login_waiting_for_device_proof_cannot_outlive_org_revocation() {
    let s = Server::new();
    let member = s.register("bo");
    let other = Client::login_as(s.path(), "bo", PASSWORD, [23; 32]).unwrap();
    member.enroll(s.path(), &other);
    let key = SigningKey::from_bytes(&[23; 32]);
    let begin = || {
        let mut p = Pipe::open(s.path());
        let hello = p.receive();
        let reply = p.request(&json!({"op":"login","name":"bo","password":PASSWORD}).to_string());
        let proof = prove(&hello, reply["user"]["account"].as_str().unwrap(), reply["token"].as_str().unwrap(), &key);
        (p, proof)
    };
    let (mut original, proof) = begin();
    assert_eq!(original.request(&proof.to_string())["op"], "ready");
    assert_eq!(original.manage("lab", json!({"action":"request_device"}))["op"], "changed");
    s.ada.changed(s.path(), "lab", json!({"action":"approve","account":"bo","device":proof["device"]}));
    s.ada.membership_add(s.path(), "lab", "l", "bo", &other);
    assert_eq!(original.request(READ)["op"], "end");
    let (mut delayed, held) = begin();
    s.ada.changed(s.path(), "lab", json!({"action":"revoke","account":"bo"}));
    assert_eq!(original.request(READ)["op"], "forbidden");
    assert_eq!(delayed.request(&held.to_string())["op"], "ready");
    assert_eq!(delayed.request(READ)["op"], "forbidden");
    assert_eq!(delayed.manage("lab", json!({"action":"group_list"}))["op"], "forbidden");
    let (mut fresh, now) = begin();
    assert_eq!(fresh.request(&now.to_string())["op"], "ready");
    assert_eq!(fresh.request(READ)["op"], "end");
}
