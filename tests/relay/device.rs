use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

const READ: &str = r#"{"op":"read","log":"l","after":0}"#;

fn prove(hello: &Value, account: &str, token: &str, key: &SigningKey) -> Value {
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
    assert_eq!(pipe.request(READ)["op"], "end");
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
        assert_eq!(next.request(READ)["op"], if valid { "end" } else { "unauthorized" }, "{attempt}");
    }
}

#[test]
fn upgrading_a_login_store_preserves_accounts_and_revokes_unbound_sessions() {
    let s = Server::new();
    let db = s.db();
    let prior = s.ada.credentials();
    db.execute_batch("ALTER TABLE sessions DROP COLUMN device; PRAGMA user_version=2;").unwrap();
    let query = json!({"op":"whoami","token":prior["token"]});
    assert_eq!(raw(s.path(), &format!("{query}\n")), [json!({"op":"unauthorized"})]);
    let current = Client::login(s.path(), "ada").credentials();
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
    let hello = json!({"relay":4,"origin":key["origin"],"challenge":"0".repeat(64)});
    let identity = json!({"op":"identity","user":key["user"]});
    let denied = json!({"op":"unauthorized"});
    let mut out = vec![];
    let input = format!("{hello}\n{identity}\n{denied}\n");
    let result = ada.session.sync(ada.root(), "l", &mut input.as_bytes(), &mut out);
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
    assert!(missing.read(a.root(), "l", &mut out).is_err());
    assert!(missing.queue(a.root(), "l", "x", &b"bytes"[..]).is_err());
    let mut p = Pipe::open(s.path());
    assert!(missing.sync(a.root(), "l", &mut p.output, &mut out).is_err());
    assert!(out.is_empty());
    sync(a, &s);
    assert_eq!(read(a)[0]["id"], "queued");
}
