use super::*;
use rusqlite::Connection;
use sha2::{Digest, Sha256};

fn call(dir: &Path, req: Value) -> Value {
    let frames = raw(dir, &format!("{req}\n"));
    assert_eq!(frames.len(), 1);
    frames.into_iter().next().unwrap()
}

const READ: &str = r#"{"op":"read","log":"lab/l","after":0}"#;
const POST: &str = r#"{"op":"append","log":"lab/l","id":"no","body":"AA==","epoch":1}"#;

#[test]
fn anonymous_log_operations_are_refused_without_disclosing_the_head() {
    let dir = tempfile::tempdir().unwrap();
    let requests = format!("{READ}\n{POST}\n{{\"op\":\"read\",\"log\":\"lab/l\",\"after\":99}}\n");
    assert_eq!(raw(dir.path(), &requests), vec![json!({"op":"unauthorized"}); 3]);
    let db = Connection::open(dir.path().join("mallee/relay/relay.db")).unwrap();
    assert_eq!(db.query_row("SELECT count(*) FROM thread_events", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn expired_sessions_cannot_identify_append_or_replay_even_on_an_open_pipe() {
    let s = Server::new();
    let mut pipe = s.pipe();
    let key = s.ada.credentials();
    let resume = json!({"op":"whoami","token":key["token"]});
    assert_eq!(pipe.request(READ)["op"], "end");
    s.db().execute("UPDATE sessions SET expires=unixepoch()", []).unwrap();
    for line in [READ, POST] {
        assert_eq!(pipe.request(line), json!({"op":"unauthorized"}));
    }
    assert_eq!(call(s.path(), resume), json!({"op":"unauthorized"}));
    assert!(try_sync(&s.ada, &s).is_err());
    assert_eq!(s.db().query_row("SELECT count(*) FROM thread_events", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn logout_revokes_only_that_session_and_failed_reauthentication_clears_the_pipe() {
    let s = Server::new();
    let key = s.ada.credentials();
    let other = Client::login(s.path(), "ada");
    s.ada.enroll(s.path(), &other);
    other.changed(s.path(), "lab", json!({"action":"request_device"}));
    s.ada.changed(
        s.path(),
        "lab",
        json!({"action":"approve","account":"ada","device":other.session.device().unwrap()}),
    );
    s.ada.membership_add(s.path(), "lab", "l", "ada", &other);
    let mut pipe = other.pipe(s.path());
    let second = other.credentials();
    assert!(second["token"].is_string() && second["token"] != key["token"]);
    assert_eq!(pipe.request(READ)["op"], "end");
    assert_eq!(call(s.path(), json!({"op":"logout","token":second["token"]}))["op"], "loggedout");
    assert_eq!(pipe.request(POST)["op"], "unauthorized");
    let user = pipe.request(&json!({"op":"whoami","token":key["token"]}).to_string());
    assert_eq!(user, json!({"op":"identity","user":key["user"]}));
    assert_eq!(pipe.request(r#"{"op":"whoami","token":"no"}"#)["op"], "unauthorized");
    assert_eq!(pipe.request(READ)["op"], "unauthorized");
    sync(&s.ada, &s);
}

#[test]
fn credentials_are_salted_and_only_session_digests_reach_sqlite() {
    let s = Server::new();
    let bo = s.register("bo");
    let db = s.db();
    let mut stmt = db.prepare("SELECT password_hash FROM accounts").unwrap();
    let hashes = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(hashes.len(), 2);
    assert!(hashes[0] != hashes[1] && hashes.iter().all(|h| h.starts_with("$argon2id$v=19$m=19456,t=2,p=1$")));
    for client in [&s.ada, &bo] {
        let key = client.credentials();
        let token = key["token"].as_str().unwrap();
        let digest = Sha256::digest(token.as_bytes());
        let row = db
            .query_row("SELECT account, expires-unixepoch() FROM sessions WHERE digest=?1", [digest.as_slice()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .unwrap();
        assert_eq!(row.0, key["user"]["account"]);
        assert!((86300..=86400).contains(&row.1));
        for file in std::fs::read_dir(s.path().join("mallee/relay")).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            for secret in [PASSWORD, token] {
                assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
            }
        }
    }
}

#[test]
fn attempts_across_workers_are_limited_and_the_window_expires() {
    let s = Server::new();
    let sign = |name: &str, pw: &str| call(s.path(), json!({"op":"login","name":name,"password":pw}));
    let refused = json!({"op":"unauthorized"});
    assert_eq!(sign("unknown-account", PASSWORD), refused);
    let gate = std::sync::Barrier::new(6);
    let results = std::thread::scope(|scope| {
        let calls = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    gate.wait();
                    sign("ada", "an incorrect password")
                })
            })
            .collect::<Vec<_>>();
        calls.into_iter().map(|t| t.join().unwrap()).collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|r| **r == refused).count(), 5);
    assert_eq!(sign("ada", PASSWORD)["op"], "limited");
    let db = s.db();
    db.execute("UPDATE attempts SET until=unixepoch()+30 WHERE bucket='ada'", []).unwrap();
    let until = || db.query_row("SELECT until FROM attempts WHERE bucket='ada'", [], |r| r.get::<_, i64>(0)).unwrap();
    let fixed = until();
    assert_eq!(sign("ada", PASSWORD)["op"], "limited");
    assert_eq!(until(), fixed);
    db.execute("UPDATE attempts SET until=unixepoch() WHERE bucket='ada'", []).unwrap();
    assert_eq!(sign("ada", PASSWORD)["op"], "session");
    db.execute("UPDATE attempts SET count=60 WHERE bucket='*'", []).unwrap();
    assert_eq!(sign("another", PASSWORD)["op"], "limited");
    sync(&s.ada, &s);
}

#[test]
fn invalid_or_duplicate_signups_never_replace_an_account() {
    let s = Server::new();
    let signup = |name: &str, pw: &str| call(s.path(), json!({"op":"signup","name":name,"password":pw}));
    for (name, password) in [("bob", "short"), ("Bad Name", PASSWORD), ("../a", PASSWORD), ("c", &"x".repeat(129))] {
        assert_eq!(signup(name, password)["op"], "invalid");
    }
    assert_eq!(signup("ada", "different valid password")["op"], "unauthorized");
    let login = call(s.path(), json!({"op":"login","name":"ada","password":PASSWORD}));
    assert_eq!(login["user"]["account"], s.ada.credentials()["user"]["account"]);
}

#[test]
fn malformed_reauthentication_cannot_keep_a_previous_identity() {
    let s = Server::new();
    for bad in [r#"{"op":"login","name":"bo"}"#, r#"{"op":"whoami","token":42}"#, "[]"] {
        let replies = s.serve(&format!("{bad}\n{READ}\n{POST}\n"));
        assert_eq!(replies, [json!({"op":"invalid"}), json!({"op":"unauthorized"}), json!({"op":"unauthorized"})]);
    }
}

#[test]
fn logout_stops_a_slow_replay_before_the_next_unbuffered_event() {
    let s = Server::new();
    // More than fits in the server's output queue and the child pipe. A single successful read must not authorize the whole stream.
    s.db()
        .execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<64)
        INSERT INTO thread_events SELECT 'lab/l',i,'event-'||i,zeroblob(65536),lower(hex(zeroblob(32))) FROM n;",
        )
        .unwrap();
    let mut pipe = s.pipe();
    let token = &s.ada.credentials()["token"];
    assert_eq!(pipe.request(READ)["op"], "event");
    assert_eq!(call(s.path(), json!({"op":"logout","token":token}))["op"], "loggedout");
    let mut received = 1;
    loop {
        let row = pipe.receive();
        if row["op"] == "unauthorized" {
            break;
        }
        assert_eq!(row["op"], "event");
        received += 1;
    }
    assert!(received < 64, "received {received}");
    assert_eq!(pipe.request(POST)["op"], "unauthorized");
}

#[test]
fn switching_accounts_on_one_machine_cannot_transfer_offline_posts() {
    let s = Server::new();
    let ada = &s.ada;
    let bo = s.register("bo");
    queue(ada, "first", b"a");
    sync(ada, &s);
    queue(ada, "waiting", b"b");
    let mut out = Vec::new();
    bo.session.read(ada.root(), "lab/l", &mut out).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&out).unwrap(), json!({"op":"end","log":"lab/l","seq":0}));
    let mut p = Pipe::open(s.path());
    bo.session.sync(ada.root(), "lab/l", &mut p.output, p.child.stdin.as_mut().unwrap()).unwrap();
    assert_eq!(s.serve(&format!("{READ}\n")).last().unwrap()["seq"], 1);
    let response = b"{\"op\":\"unauthorized\"}\n";
    let (ok, requests) = ada.scripted("lab/l", response);
    assert!(!ok && requests.len() == 1 && requests[0]["op"] == "read");
    sync(ada, &s);
    assert_eq!(read(ada)[1]["id"], "waiting");
}

#[test]
fn a_bad_greeting_never_prompts_and_a_multiline_password_is_never_truncated() {
    let dir = tempfile::tempdir().unwrap();
    let mut output = Vec::new();
    let mut old = &b"{\"relay\":1}\n"[..];
    assert!(
        mallee::relay::client::Session::login(
            DeviceSource::Keychain(dir.path()),
            "ada",
            || panic!("password requested"),
            &mut old,
            &mut output
        )
        .is_err()
    );
    assert!(output.is_empty());
    for input in [format!("{PASSWORD}\nmore"), "🦀".repeat(129), format!("{PASSWORD}\0")] {
        let result = run(dir.path(), &["signup", "ada", "--password-stdin"], input.as_bytes());
        assert!(!result.status.success());
        assert!(!String::from_utf8_lossy(&result.stderr).contains(PASSWORD));
    }
    let result =
        run(dir.path(), &["signup", "ada", "--password-stdin"], format!("{}\r\n", "🦀".repeat(128)).as_bytes());
    assert!(result.status.success());
}

#[test]
fn expired_local_identity_cannot_read_or_queue_offline() {
    let s = Server::new();
    let fresh = Client::login(s.path(), "ada");
    let mut credentials = fresh.credentials();
    credentials["user"]["expires"] = json!(1);
    let expired: mallee::relay::client::Session = serde_json::from_value(credentials).unwrap();
    let mut out = Vec::new();
    assert!(expired.queue(fresh.root(), "lab/l", "x", &b"draft"[..]).is_err());
    assert!(expired.read(fresh.root(), "lab/l", &mut out).is_err());
    assert!(out.is_empty());
    assert!(!fresh.root().join("relay").exists());
}

#[test]
fn password_length_and_login_use_normalized_unicode() {
    let dir = tempfile::tempdir().unwrap();
    let request = |op, password| call(dir.path(), json!({"op":op,"name":"ada","password":password}));
    assert_eq!(request("signup", "e\u{301}".repeat(14))["op"], "invalid");
    assert_eq!(request("signup", "e\u{301}".repeat(15))["op"], "registered");
    assert_eq!(request("login", "é".repeat(15))["op"], "session");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
#[ignore = "requires an unlocked native keychain, uses a disposable temporary data root"]
fn native_keychain_cli_lifecycle() {
    struct Local(tempfile::TempDir);
    impl Drop for Local {
        fn drop(&mut self) {
            let _ = relay(self.0.path()).args(["logout", "--local", "--forget-all-devices"]).output();
        }
    }
    let local = Local(tempfile::tempdir().unwrap());
    let dir = local.0.path();
    let cli = |args: &[&str], input: &[u8]| run(dir, args, input);
    let whoami = || cli(&["whoami"], b"");
    let login = || cli(&["login", "ada", "--password-stdin"], PASSWORD.as_bytes()).status.success();
    assert!(cli(&["signup", "ada", "--password-stdin"], PASSWORD.as_bytes()).status.success());
    assert!(login());
    assert_eq!(whoami().stdout, b"ada\n");
    let before = cli(&["roster", "list"], b"");
    assert!(before.status.success());
    assert_eq!(serde_json::from_slice::<Value>(&before.stdout).unwrap()["revision"], 0);
    assert!(!cli(&["queue", "lab/l", "pending"], b"test").status.success());
    let key = cli(&["device"], b"").stdout;
    assert_eq!(key.len(), 44);
    let duplicate = cli(&["login", "ada", "--stdio"], b"");
    assert!(!duplicate.status.success());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("already signed in"));
    let wrong_hello = json!({"relay":9,"origin":"0".repeat(32),"challenge":"0".repeat(64)});
    let wrong = cli(&["logout", "--stdio"], format!("{wrong_hello}\n").as_bytes());
    assert!(!wrong.status.success() && wrong.stdout.is_empty());
    assert_eq!(whoami().stdout, b"ada\n");
    let db = Connection::open(dir.join("mallee/relay/relay.db")).unwrap();
    let sessions = || db.query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(sessions(), 1);
    assert!(cli(&["logout", "--local"], b"").status.success());
    assert!(!whoami().status.success());
    assert_eq!(sessions(), 1);
    assert!(cli(&["logout", "--local", "--forget-device"], b"").status.success());
    assert!(login());
    let replacement = cli(&["device"], b"").stdout;
    assert_ne!(replacement, key);
    db.execute("DELETE FROM sessions", []).unwrap();
    assert!(!whoami().status.success());
    assert!(!cli(&["read", "lab/l"], b"").status.success());
    assert!(login());
    assert_eq!(replacement, cli(&["device"], b"").stdout);
    assert!(cli(&["logout", "--forget-device"], b"").status.success());
    assert!(login());
    assert_ne!(replacement, cli(&["device"], b"").stdout);
    assert!(cli(&["logout", "--forget-device"], b"").status.success());
    assert_eq!(sessions(), 0);
    assert!(!whoami().status.success());
}

#[test]
fn a_signed_out_cli_does_not_create_a_local_copy_or_relay() {
    let d = tempfile::tempdir().unwrap();
    for args in [
        &["read", "lab/l"][..],
        &["queue", "lab/l", "draft"],
        &["org", "list"],
        &["org", "create", "lab", "--stdio"],
        &["group", "list", "lab"],
        &["thread", "create", "lab", "l"],
        &["whoami"],
        &["sync", "lab/l"],
        &["logout"],
        &["whoami", "--stdio"],
        &["sync", "lab/l", "--stdio"],
        &["logout", "--stdio"],
    ] {
        let result = run(d.path(), args, b"");
        assert!(!result.status.success() && result.stdout.is_empty(), "{args:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("keychain"));
        assert!(!d.path().join("mallee").exists(), "{args:?}");
    }
}
