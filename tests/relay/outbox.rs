use super::*;
use rusqlite::Connection;
use std::io::{BufRead, BufReader};

use mallee::relay::client::SyncError;

fn copy(data: &Client) -> std::path::PathBuf {
    let key = data.credentials();
    let origin = key["origin"].as_str().unwrap();
    let account = key["user"]["account"].as_str().unwrap();
    data.root().join(format!("relay/client-{origin}-{account}-{}.db", data.session.device().unwrap()))
}

fn local(data: &Client) -> Connection {
    Connection::open(copy(data)).unwrap()
}

fn failure(result: Result<(), SyncError>) -> String {
    let Err(SyncError::Other(error)) = result else { panic!("expected sync error, got {result:?}") };
    error
}

#[test]
fn a_concurrent_sync_must_recheck_the_new_prefix_before_publishing_to_a_restore() {
    let original = Server::new();
    let restored = original.snapshot();
    let data = &original.ada;
    let mut server = Pipe::open(restored.path());
    let (mut client, mut wire) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut requests = BufReader::new(wire.try_clone().unwrap()).lines();
    std::thread::scope(|scope| {
        let stale = scope.spawn(move || {
            let mut input = BufReader::new(client.try_clone().unwrap());
            data.session.sync(data.root(), "lab/l", &mut input, &mut client)
        });
        writeln!(wire, "{}", server.receive()).unwrap();
        let resume = server.request(&requests.next().unwrap().unwrap());
        assert_eq!(resume["op"], "identity");
        writeln!(wire, "{resume}").unwrap();
        let ready = server.request(&requests.next().unwrap().unwrap());
        assert_eq!(ready["op"], "ready");
        writeln!(wire, "{ready}").unwrap();
        // Forward the signed membership fetch (epoch 1 + epoch 2 from snapshot + null terminator).
        loop {
            let mreq = requests.next().unwrap().unwrap();
            let mres = server.request(&mreq);
            let done = mres["op"] == "membership" && mres["entry"].is_null();
            writeln!(wire, "{mres}").unwrap();
            if done {
                break;
            }
        }
        let request = requests.next().unwrap().unwrap();
        let empty = server.request(&request);
        assert_eq!(empty, json!({"op":"end","log":"lab/l","seq":0}));
        // Hold this end(0) while the other connection commits X and the user queues Y.
        queue(data, "x", b"original");
        sync(data, &original);
        queue(data, "y", b"new draft");
        writeln!(wire, "{empty}").unwrap();
        let next = requests.next().unwrap().unwrap();
        let response = server.request(&next);
        writeln!(wire, "{response}").unwrap();
        wire.shutdown(std::net::Shutdown::Write).unwrap();
        let next: Value = serde_json::from_str(&next).unwrap();
        assert_eq!(next["op"], "read");
        assert_eq!(next["after"], 1);
        assert_eq!(next["checkpoint"].as_str().unwrap().len(), 64);
        assert!(failure(stale.join().unwrap()).contains("behind"));
        assert_eq!(restored.serve(&format!("{request}\n")), [empty]);
    });
    // Stale restore quarantined `lab/l`, refusing further sync until resolved.
    assert!(failure(try_sync(data, &original)).contains("quarantined"));
}

#[test]
fn an_interior_gap_stops_sync_before_any_post_or_partial_offline_read() {
    let s = Server::new();
    let data = &s.ada;
    for key in ["a", "b", "c"] {
        queue(data, key, b"body");
    }
    sync(data, &s);
    queue(data, "draft", b"waiting");
    let db = local(data);
    db.execute("DELETE FROM thread_events WHERE seq=2", []).unwrap();
    assert_eq!(db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    let (result, requests) = data.scripted_result(
        "lab/l",
        br#"{"op":"end","log":"lab/l","seq":3}
"#,
    );
    assert!(failure(result).contains("gap") && requests.is_empty());
    let mut out = vec![];
    assert!(data.session.read(data.root(), "lab/l", &mut out).unwrap_err().contains("gap") && out.is_empty());
    assert_eq!(db.query_row("SELECT id FROM thread_outbox", [], |r| r.get::<_, String>(0)).unwrap(), "draft");
}

#[test]
fn reading_a_missing_copy_creates_nothing_and_a_wrong_version_is_refused() {
    let s = Server::new();
    let data = &s.ada;
    assert_eq!(read(data), [json!({"op":"end","log":"lab/l","seq":0})]);
    queue(data, "draft", b"waiting");
    let db = local(data);
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0)).unwrap(), 8);
    db.pragma_update(None, "user_version", 920).unwrap();
    assert!(data.session.read(data.root(), "lab/l", &mut vec![]).unwrap_err().contains("relay schema"));
}

#[test]
fn fifo_selection_uses_the_log_and_ticket_index_without_a_sort() {
    let s = Server::new();
    queue(&s.ada, "z", b"first");
    queue(&s.ada, "a", b"second");
    let db = local(&s.ada);
    let mut explain = db
        .prepare("EXPLAIN QUERY PLAN SELECT id, body FROM thread_outbox WHERE log = ?1 ORDER BY ticket LIMIT 1")
        .unwrap();
    let plan = explain
        .query_map(["lab/l"], |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join(" ");
    assert!(plan.contains("outbox_fifo") && !plan.contains("TEMP B-TREE"), "{plan}");
}

#[test]
fn a_peer_id_collision_preserves_the_draft_and_does_not_freeze_replay() {
    let s = &Server::new();
    let (a, b) = (&s.ada, &s.register("bo"));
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
        let error = failure(try_sync(a, s));
        assert!(error.contains("log \"lab/l\"") && error.contains("clash") && error.contains("retained"));
        for text in ["private-draft", "peer-body", "also-waiting"] {
            assert!(!error.contains(text) && !error.contains(&STANDARD.encode(text)));
        }
        assert_eq!(read(a), read(b));
        assert_eq!(read(a).iter().rev().nth(1).unwrap()["id"], id);
    }
    let cmd = local(a);
    let drafts = cmd
        .prepare("SELECT id,body FROM thread_outbox ORDER BY ticket")
        .unwrap()
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(drafts.len(), 2);
    assert_eq!((&drafts[0].0, &drafts[1].0), (&"clash".to_owned(), &"blocked".to_owned()));
    // Outbox holds ciphertext only — never raw plaintext.
    assert!(!drafts[0].1.windows(b"private-draft".len()).any(|w| w == b"private-draft"));
    assert!(!drafts[1].1.windows(b"also-waiting".len()).any(|w| w == b"also-waiting"));
}

#[test]
fn a_retired_id_cannot_be_requeued_with_different_bytes() {
    let s = Server::new();
    let data = &s.ada;
    queue(data, "same", b"original");
    sync(data, &s);
    let message = data.queue("same", b"different").unwrap_err();
    assert!(message.contains("log \"lab/l\"") && message.contains("same") && !message.contains("original"));
    assert_eq!(local(data).query_row("SELECT count(*) FROM thread_outbox", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn a_failed_outbox_delete_rolls_back_the_local_event_insert() {
    let s = Server::new();
    let data = &s.ada;
    queue(data, "pending", b"draft");
    let db = local(data);
    db.execute_batch(
        "CREATE TRIGGER fail_delete BEFORE DELETE ON thread_outbox BEGIN SELECT RAISE(ABORT,'injected delete failure'); END;",
    )
    .unwrap();
    assert!(failure(try_sync(data, &s)).contains("injected delete failure"));
    assert_eq!(db.query_row("SELECT count(*) FROM thread_events", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    let kept: Vec<u8> = db.query_row("SELECT body FROM thread_outbox", [], |r| r.get(0)).unwrap();
    assert!(!kept.windows(b"draft".len()).any(|w| w == b"draft"));
    db.execute_batch("DROP TRIGGER fail_delete").unwrap();
    sync(data, &s);
    assert_eq!(read(data)[0]["id"], "pending");
    assert_eq!(read(data)[1]["seq"], 1);
    assert_eq!(db.query_row("SELECT count(*) FROM thread_outbox", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn a_failed_replay_batch_keeps_the_last_whole_prefix_and_resumes_once() {
    let server = &Server::new();
    let data = &server.ada;
    let events = (1..=67)
        .map(|i| format!("{}\n", data.append_json("lab/l", &i.to_string(), &[0])))
        .collect::<String>();
    assert_eq!(server.serve(&events).last().unwrap()["seq"], 67);
    queue(data, "waiting", b"draft");
    let db = local(data);
    db.execute_batch("CREATE TRIGGER stop_batch BEFORE INSERT ON thread_events WHEN NEW.seq=66 BEGIN SELECT RAISE(ABORT,'injected batch failure'); END;").unwrap();
    assert!(failure(try_sync(data, server)).contains("injected batch failure"));
    assert_eq!(read(data).last().unwrap()["seq"], 64);
    assert_eq!(db.query_row("SELECT id FROM thread_outbox", [], |r| r.get::<_, String>(0)).unwrap(), "waiting");
    db.execute_batch("DROP TRIGGER stop_batch").unwrap();
    sync(data, server);
    let rows = read(data);
    assert_eq!(rows[67]["id"], "waiting");
    assert_eq!(rows[68]["seq"], 68);
}

#[test]
fn a_conflict_after_catch_up_fetches_the_winner_before_returning() {
    let s = Server::new();
    let data = &s.ada;
    queue(data, "race", b"private");
    let (_, winner) = data.seal("lab/l", "race", &[0]);
    let input = format!(
        "{{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":0}}\n{{\"op\":\"conflict\"}}\n{{\"op\":\"event\",\"log\":\"lab/l\",\"seq\":1,\"id\":\"race\",\"body\":\"{winner}\"}}\n{{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":1}}\n"
    );
    assert!(failure(data.scripted_result("lab/l", input.as_bytes()).0).contains("race"));
    assert_eq!(read(data)[0]["body"], "AA==");
    let kept: Vec<u8> = local(data).query_row("SELECT body FROM thread_outbox", [], |r| r.get(0)).unwrap();
    assert!(!kept.windows(b"private".len()).any(|w| w == b"private"));
}

#[test]
fn missing_copy_fast_path_refuses_shared_directories_and_dangling_links() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let s = Server::new();
    let fresh = Client::login(s.path(), "ada");
    let data = &fresh;
    let store = data.root().join("relay");
    let refuse = || {
        let mut out = vec![];
        assert!(data.session.read(data.root(), "lab/l", &mut out).is_err() && out.is_empty());
    };
    std::fs::create_dir_all(&store).unwrap();
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o755)).unwrap();
    refuse();
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o700)).unwrap();
    symlink("missing", copy(data)).unwrap();
    refuse();
    assert!(!store.join("missing").exists());
    let other = tempfile::tempdir().unwrap();
    symlink(store, other.path().join("mallee")).unwrap();
    assert!(data.session.read(&other.path().join("mallee"), "lab/l", &mut vec![]).is_err());
}

#[test]
fn a_bad_replay_terminator_cannot_commit_the_buffered_batch() {
    let s = Server::new();
    let data = &s.ada;
    queue(data, "mine", b"draft");
    let (_, other_body) = data.seal("lab/l", "other", &[0]);
    for terminator in [r#"{"op":"end","log":"lab/l","seq":1}"#, r#"{"op":"invalid"}"#, "bad-json"] {
        let input = format!(
            r#"{{"op":"end","log":"lab/l","seq":0}}
{{"op":"stored","log":"lab/l","seq":2,"id":"mine"}}
{{"op":"event","log":"lab/l","seq":1,"id":"other","body":"{other_body}"}}
{terminator}
"#
        );
        assert!(!data.scripted("lab/l", input.as_bytes()).0);
        assert_eq!(read(data)[0]["seq"], 0);
    }
}

#[test]
fn upgrade_archives_unscoped_history_and_never_sends_old_drafts_to_a_matching_thread() {
    for version in [2, 3] {
        let s = Server::new();
        let a = &s.ada;
        queue(a, "one", b"committed");
        sync(a, &s);
        queue(a, "two", b"pending");
        let db = local(a);
        db.execute_batch(
            "DROP TABLE roster_pin; DROP TABLE thread_pin; DROP TABLE thread_membership_events;
             ALTER TABLE thread_events RENAME TO events;
             ALTER TABLE thread_outbox RENAME TO outbox;",
        )
        .unwrap();
        db.pragma_update(None, "user_version", version).unwrap();
        assert_eq!(read(a), [json!({"op":"end","log":"lab/l","seq":0})]);
        assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 8);
        assert_eq!(
            db.query_row("SELECT id FROM unscoped_events", [], |r| r.get::<_, String>(0)).unwrap(),
            "one"
        );
        assert_eq!(
            db.query_row("SELECT id FROM unscoped_outbox", [], |r| r.get::<_, String>(0)).unwrap(),
            "two"
        );
        sync(a, &s);
        assert_eq!(read(a)[1], json!({"op":"end","log":"lab/l","seq":1}));
        assert_eq!(s.db().query_row("SELECT count(*) FROM thread_events", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }
}
