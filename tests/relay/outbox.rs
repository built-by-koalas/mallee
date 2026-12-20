use super::*;
use rusqlite::Connection;
use std::io::{BufRead, BufReader};

fn local(data: &Path) -> Connection {
    Connection::open(data.join("mallee/relay/client.db")).unwrap()
}

#[test]
fn a_concurrent_sync_must_recheck_the_new_prefix_before_publishing_to_a_restore() {
    let original = tempfile::tempdir().unwrap();
    let restored = tempfile::tempdir().unwrap();
    let client = tempfile::tempdir().unwrap();
    let data = client.path();
    let mut stale = relay(data).args(["sync", "l", "--stdio"]).spawn().unwrap();
    let mut input = stale.stdin.take().unwrap();
    let mut requests = BufReader::new(stale.stdout.take().unwrap()).lines();
    writeln!(input, "{}", json!({"relay":2})).unwrap();
    let request = requests.next().unwrap().unwrap();
    let empty = serve(restored.path(), &format!("{request}\n"));
    assert_eq!(empty, [json!({"op":"end","log":"l","seq":0})]);
    // Hold this end(0) while the other connection commits X and the user queues Y.
    queue(data, "x", b"original");
    sync(data, original.path());
    queue(data, "y", b"new draft");
    writeln!(input, "{}", empty[0]).unwrap();
    let next = requests.next().unwrap().unwrap();
    let response = serve(restored.path(), &format!("{next}\n"));
    writeln!(input, "{}", response[0]).unwrap();
    drop(input);
    let done = stale.wait_with_output().unwrap();
    let next: Value = serde_json::from_str(&next).unwrap();
    assert_eq!(next["op"], "read");
    assert_eq!(next["after"], 1);
    assert_eq!(next["checkpoint"].as_str().unwrap().len(), 64);
    assert!(!done.status.success() && String::from_utf8_lossy(&done.stderr).contains("behind"));
    assert_eq!(serve(restored.path(), &format!("{request}\n")), empty);
    sync(data, original.path());
    assert_eq!(read(data)[1]["id"], "y");
}

#[test]
fn an_interior_gap_stops_sync_before_any_post_or_partial_offline_read() {
    let s = tempfile::tempdir().unwrap();
    let d = tempfile::tempdir().unwrap();
    let data = d.path();
    for key in ["a", "b", "c"] {
        queue(data, key, b"body");
    }
    sync(data, s.path());
    queue(data, "draft", b"waiting");
    let db = local(data);
    db.execute("DELETE FROM events WHERE seq=2", []).unwrap();
    assert_eq!(db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    let sync = run(data, &["sync", "l", "--stdio"], b"{\"relay\":2}\n{\"op\":\"end\",\"log\":\"l\",\"seq\":3}\n");
    let read = run(data, &["read", "l"], b"");
    for result in [sync, read] {
        assert!(!result.status.success() && result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains("gap"));
    }
    assert_eq!(db.query_row("SELECT id FROM outbox", [], |r| r.get::<_, String>(0)).unwrap(), "draft");
}

#[test]
fn reading_a_missing_copy_creates_nothing_and_a_wrong_version_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path();
    assert_eq!(read(data), [json!({"op":"end","log":"l","seq":0})]);
    assert!(!data.join("mallee").exists());
    queue(data, "draft", b"waiting");
    let db = local(data);
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0)).unwrap(), 1);
    db.pragma_update(None, "user_version", 920).unwrap();
    let out = run(data, &["read", "l"], b"");
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("relay schema"));
}

#[test]
fn fifo_selection_uses_the_log_and_ticket_index_without_a_sort() {
    let d = tempfile::tempdir().unwrap();
    queue(d.path(), "z", b"first");
    queue(d.path(), "a", b"second");
    let db = local(d.path());
    let mut explain =
        db.prepare("EXPLAIN QUERY PLAN SELECT id, body FROM outbox WHERE log = ?1 ORDER BY ticket LIMIT 1").unwrap();
    let plan =
        explain.query_map(["l"], |r| r.get::<_, String>(3)).unwrap().collect::<Result<Vec<_>, _>>().unwrap().join(" ");
    assert!(plan.contains("outbox_fifo") && !plan.contains("TEMP B-TREE"), "{plan}");
}

#[test]
fn a_peer_id_collision_preserves_the_draft_and_does_not_freeze_replay() {
    let s = tempfile::tempdir().unwrap();
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (a, b, s) = (a.path(), b.path(), s.path());
    queue(a, "clash", b"private-draft");
    queue(a, "blocked", b"also-waiting");
    queue(b, "clash", b"peer-body");
    queue(b, "next", b"second");
    sync(b, s);
    for id in ["next", "later"] {
        if id == "later" {
            queue(b, id, b"third");
            sync(b, s);
        }
        let result = try_sync(a, s);
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(
            !result.status.success()
                && error.contains("log \"l\"")
                && error.contains("clash")
                && error.contains("retained")
        );
        for text in ["private-draft", "peer-body", "also-waiting"] {
            assert!(!error.contains(text) && !error.contains(&STANDARD.encode(text)));
        }
        assert_eq!(read(a), read(b));
        assert_eq!(read(a).iter().rev().nth(1).unwrap()["id"], id);
    }
    let cmd = local(a);
    let drafts = cmd
        .prepare("SELECT id,body FROM outbox ORDER BY ticket")
        .unwrap()
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(drafts, [("clash".into(), b"private-draft".to_vec()), ("blocked".into(), b"also-waiting".to_vec())]);
}

#[test]
fn a_retired_id_cannot_be_requeued_with_different_bytes() {
    let s = tempfile::tempdir().unwrap();
    let d = tempfile::tempdir().unwrap();
    let data = d.path();
    queue(data, "same", b"original");
    sync(data, s.path());
    let result = run(data, &["queue", "l", "same"], b"different");
    assert!(!result.status.success());
    let message = String::from_utf8(result.stderr).unwrap();
    assert!(message.contains("log \"l\"") && message.contains("same") && !message.contains("original"));
    assert_eq!(local(data).query_row("SELECT count(*) FROM outbox", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn a_failed_outbox_delete_rolls_back_the_local_event_insert() {
    let s = tempfile::tempdir().unwrap();
    let d = tempfile::tempdir().unwrap();
    let data = d.path();
    queue(data, "pending", b"draft");
    let db = local(data);
    db.execute_batch(
        "CREATE TRIGGER fail_delete BEFORE DELETE ON outbox BEGIN SELECT RAISE(ABORT,'injected delete failure'); END;",
    )
    .unwrap();
    let result = try_sync(data, s.path());
    assert!(!result.status.success() && String::from_utf8_lossy(&result.stderr).contains("injected delete failure"));
    assert_eq!(db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(db.query_row("SELECT body FROM outbox", [], |r| r.get::<_, Vec<u8>>(0)).unwrap(), b"draft");
    db.execute_batch("DROP TRIGGER fail_delete").unwrap();
    sync(data, s.path());
    assert_eq!(read(data)[0]["id"], "pending");
    assert_eq!(read(data)[1]["seq"], 1);
    assert_eq!(db.query_row("SELECT count(*) FROM outbox", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn a_failed_replay_batch_keeps_the_last_whole_prefix_and_resumes_once() {
    let s = tempfile::tempdir().unwrap();
    let d = tempfile::tempdir().unwrap();
    let (data, server) = (d.path(), s.path());
    let events = (1..=67)
        .map(|i| format!("{}\n", json!({"op":"append","log":"l","id":i.to_string(),"body":"AA=="})))
        .collect::<String>();
    assert_eq!(serve(server, &events).last().unwrap()["seq"], 67);
    queue(data, "waiting", b"draft");
    let db = local(data);
    db.execute_batch("CREATE TRIGGER stop_batch BEFORE INSERT ON events WHEN NEW.seq=66 BEGIN SELECT RAISE(ABORT,'injected batch failure'); END;").unwrap();
    let result = try_sync(data, server);
    assert!(!result.status.success() && String::from_utf8_lossy(&result.stderr).contains("injected batch failure"));
    assert_eq!(read(data).last().unwrap()["seq"], 64);
    assert_eq!(db.query_row("SELECT id FROM outbox", [], |r| r.get::<_, String>(0)).unwrap(), "waiting");
    db.execute_batch("DROP TRIGGER stop_batch").unwrap();
    sync(data, server);
    let rows = read(data);
    assert_eq!(rows[67]["id"], "waiting");
    assert_eq!(rows[68]["seq"], 68);
}

#[test]
fn a_conflict_after_catch_up_fetches_the_winner_before_returning() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path();
    queue(data, "race", b"private");
    let input = br#"{"relay":2}
{"op":"end","log":"l","seq":0}
{"op":"conflict"}
{"op":"event","log":"l","seq":1,"id":"race","body":"AA=="}
{"op":"end","log":"l","seq":1}
"#;
    let result = run(data, &["sync", "l", "--stdio"], input);
    assert!(!result.status.success() && String::from_utf8_lossy(&result.stderr).contains("race"));
    assert_eq!(read(data)[0]["body"], "AA==");
    assert_eq!(local(data).query_row("SELECT body FROM outbox", [], |r| r.get::<_, Vec<u8>>(0)).unwrap(), b"private");
}

#[test]
fn missing_copy_fast_path_refuses_shared_directories_and_dangling_links() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let d = tempfile::tempdir().unwrap();
    let store = d.path().join("mallee/relay");
    let refuse = || {
        let result = run(d.path(), &["read", "l"], b"");
        assert!(!result.status.success() && result.stdout.is_empty());
    };
    std::fs::create_dir_all(&store).unwrap();
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o755)).unwrap();
    refuse();
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o700)).unwrap();
    symlink("missing", store.join("client.db")).unwrap();
    refuse();
    assert!(!store.join("missing").exists());
    let other = tempfile::tempdir().unwrap();
    symlink(store, other.path().join("mallee")).unwrap();
    assert!(!run(other.path(), &["read", "l"], b"").status.success());
}

#[test]
fn a_bad_replay_terminator_cannot_commit_the_buffered_batch() {
    let d = tempfile::tempdir().unwrap();
    queue(d.path(), "mine", b"draft");
    for terminator in [r#"{"op":"end","log":"l","seq":1}"#, r#"{"op":"invalid"}"#, "bad-json"] {
        let input = format!(
            r#"{{"relay":2}}
{{"op":"end","log":"l","seq":0}}
{{"op":"stored","log":"l","seq":2,"id":"mine"}}
{{"op":"event","log":"l","seq":1,"id":"other","body":"AA=="}}
{terminator}
"#
        );
        assert!(!run(d.path(), &["sync", "l", "--stdio"], input.as_bytes()).status.success());
        assert_eq!(read(d.path())[0]["seq"], 0);
    }
}
