use super::*;
use rusqlite::Connection;

#[test]
fn checkpoints_bind_the_log_and_require_exact_lowercase_hex() {
    let d = Server::new();
    let (_, body_a) = d.ada.seal("lab/a", "z", &[0, 255, 10]);
    let (_, body_b) = d.ada.seal("lab/b", "z", &[0, 255, 10]);
    let request = |log, value| json!({"op":"read","log":log,"after":1,"checkpoint":value});
    assert_eq!(
        d.serve(&format!("{}\n", json!({"op":"append","log":"lab/a","id":"z","body":body_a,"epoch":1})))[0]["op"],
        "stored"
    );
    let checkpoint: String = d
        .db()
        .query_row("SELECT digest FROM thread_events WHERE log='lab/a' AND seq=1", [], |r| r.get(0))
        .unwrap();
    let mut input = format!("{}\n", request("lab/a", json!(checkpoint)));
    input.push_str(&format!(
        "{}\n{}\n",
        json!({"op":"append","log":"lab/b","id":"z","body":body_b,"epoch":1}),
        request("lab/b", json!(checkpoint))
    ));
    for bad in [
        Value::Null,
        json!(""),
        json!("0".repeat(63)),
        json!("0".repeat(65)),
        json!("g".repeat(64)),
        json!(checkpoint.to_uppercase()),
    ] {
        input.push_str(&format!("{}\n", request("lab/a", bad)));
    }
    let replies = d.serve(&input);
    assert_eq!(replies[0], json!({"op":"end","log":"lab/a","seq":1}));
    assert_eq!(replies[2], json!({"op":"diverged"}));
    assert_eq!(replies[3..], vec![json!({"op":"invalid"}); 6]);
}

#[test]
fn incompatible_databases_are_refused_before_the_greeting() {
    let d = tempfile::tempdir().unwrap();
    assert!(raw(d.path(), "").is_empty());
    let db = Connection::open(d.path().join("mallee/relay/relay.db")).unwrap();
    let version = || db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(version(), 8);
    for bad in [0, 1, 591] {
        db.pragma_update(None, "user_version", bad).unwrap();
        let result = run(d.path(), &["serve", "--stdio"], b"");
        assert!(!result.status.success() && result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains("relay schema"));
        assert_eq!(version(), bad);
    }
}

#[test]
fn first_openers_agree_on_one_versioned_wal_store() {
    let d = tempfile::tempdir().unwrap();
    let gate = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                gate.wait();
                let result = run(d.path(), &["serve", "--stdio"], b"");
                assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
                assert!(!result.stdout.is_empty());
            });
        }
    });
    let db = Connection::open(d.path().join("mallee/relay/relay.db")).unwrap();
    assert_eq!(db.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0)).unwrap(), "wal");
    assert_eq!(db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
}

#[test]
fn refuse_relative_and_symlinked_data_roots_before_creating_a_store() {
    let d = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let result = relay(d.path()).env("XDG_DATA_HOME", "relative").args(["serve", "--stdio"]).output().unwrap();
    assert!(!result.status.success() && !d.path().join("relative").exists());
    std::os::unix::fs::symlink(other.path(), d.path().join("mallee")).unwrap();
    let result = run(d.path(), &["serve", "--stdio"], b"");
    assert!(!result.status.success() && !other.path().join("relay").exists());
}

#[test]
fn worst_case_escaped_ids_fit_with_a_full_body_and_bad_ids_are_refused() {
    let d = Server::new();
    let org = "o".repeat(32);
    let thread = "t".repeat(32);
    d.ada.changed(d.path(), &org, json!({"action":"create"}));
    d.ada.changed(d.path(), &org, json!({"action":"thread_create","thread":thread}));
    d.ada.membership_init(d.path(), &org, &thread);
    let log = format!("{org}/{thread}");
    let id = "\\".repeat(128);
    let (_, body) = d.ada.seal(&log, &id, &[0xff; 44 * 1024]);
    let append = json!({"op":"append","log":log,"id":id,"body":body,"epoch":1});
    let read = json!({"op":"read","log":log,"after":0});
    let rows = d.serve(&format!("{append}\n{read}\n"));
    assert_eq!(rows[0]["op"], "stored");
    assert!(rows[1]["body"] == body && rows[1]["log"] == log && rows[1]["id"] == id);
    assert_eq!(rows[2]["op"], "end");
    for field in ["id", "log"] {
        for invalid in ["x".repeat(129), "x\0".into(), "a\nb".into()] {
            let mut bad = json!({"op":"append","log":"lab/l","id":"e","body":"","epoch":1});
            bad[field] = json!(invalid);
            assert_eq!(d.serve(&format!("{bad}\n")), [json!({"op":"invalid"})]);
        }
    }
}

#[test]
fn refuse_a_writable_parent_and_leave_unknown_journal_modes_alone() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let parent = d.path().join("mallee");
    std::fs::create_dir(&parent).unwrap();
    let set_mode = |mode| std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(mode)).unwrap();
    set_mode(0o777);
    let shared = run(d.path(), &["serve", "--stdio"], b"");
    set_mode(0o755);
    assert!(!shared.status.success() && !parent.join("relay").exists());
    assert!(raw(d.path(), "").is_empty());
    let file = parent.join("relay/relay.db");
    let db = Connection::open(&file).unwrap();
    db.pragma_update(None, "user_version", 591).unwrap();
    db.pragma_update(None, "journal_mode", "DELETE").unwrap();
    drop(db);
    let before = std::fs::read(&file).unwrap();
    let result = run(d.path(), &["serve", "--stdio"], b"");
    assert!(!result.status.success() && result.stdout.is_empty());
    assert!(std::fs::read(&file).unwrap() == before);
    assert!(!file.with_extension("db-wal").exists());
}
