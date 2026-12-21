use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn relay(data: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mallee"));
    cmd.arg("relay")
        .current_dir(data)
        .env("XDG_DATA_HOME", data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn run(data: &Path, args: &[&str], input: &[u8]) -> std::process::Output {
    let mut child = relay(data).args(args).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    std::thread::scope(|s| {
        s.spawn(move || stdin.write_all(input).unwrap());
        child.wait_with_output().unwrap()
    })
}

fn serve(data: &Path, input: &str) -> Vec<Value> {
    let result = run(data, &["serve", "--stdio"], input.as_bytes());
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let output = String::from_utf8(result.stdout).unwrap();
    let mut lines = output.lines();
    assert_eq!(lines.next(), Some(r#"{"relay":2}"#));
    lines.map(|l| serde_json::from_str(l).unwrap()).collect()
}

#[test]
fn an_empty_data_home_falls_back_to_the_private_home_store() {
    let dir = tempfile::tempdir().unwrap();
    let result =
        relay(dir.path()).env("XDG_DATA_HOME", "").env("HOME", dir.path()).args(["serve", "--stdio"]).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(dir.path().join(".local/share/mallee/relay/relay.db").is_file());
}

#[test]
fn refuse_a_shared_or_linked_store_before_creating_the_db() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("mallee/relay");
    let target = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(&store).unwrap();
    std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o755)).unwrap();
    let open = || relay(dir.path()).args(["serve", "--stdio"]).output().unwrap();
    assert!(!open().status.success());
    std::fs::remove_dir(&store).unwrap();
    symlink(target.path(), &store).unwrap();
    assert!(!open().status.success());
    assert!(!target.path().join("relay.db").exists());
}

#[test]
fn log_orders_binary_events_and_retries_by_id_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let stored = |log, id, seq| json!({"op":"stored","log":log,"id":id,"seq":seq});
    let first = r#"{"op":"append","log":"a","id":"z","body":"AP8K"}
{"op":"append","log":"b","id":"z","body":""}
{"op":"append","log":"a","id":"b","body":"AP8K"}
"#;
    assert_eq!(serve(dir.path(), first), [stored("a", "z", 1), stored("b", "z", 1), stored("a", "b", 2)]);
    let retry = r#"{"op":"append","log":"a","id":"z","body":"AP8K"}
{"op":"append","log":"a","id":"z","body":"AA=="}
{"op":"append","log":"a","id":"a","body":"AA=="}
{"op":"read","log":"a","after":1,"checkpoint":"34069cedf4dd9d6e31117b04022e1f48e7146968d213c95303cade41d1c05e32"}
{"op":"read","log":"a","after":1,"checkpoint":"0000000000000000000000000000000000000000000000000000000000000000"}
{"op":"read","log":"b","after":1}
{"op":"read","log":"b","after":2}
"#;
    assert_eq!(
        serve(dir.path(), retry),
        [
            stored("a", "z", 1),
            json!({"op":"conflict"}),
            stored("a", "a", 3),
            json!({"op":"event","log":"a","seq":2,"id":"b","body":"AP8K"}),
            json!({"op":"event","log":"a","seq":3,"id":"a","body":"AA=="}),
            json!({"op":"end","log":"a","seq":3}),
            json!({"op":"diverged"}),
            json!({"op":"end","log":"b","seq":1}),
            json!({"op":"ahead"}),
        ]
    );
}

#[test]
fn concurrent_writers_share_one_sequence_and_one_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let barrier = std::sync::Barrier::new(2);
    let writer = |name| {
        let mut input = String::from("{\"op\":\"append\",\"log\":\"l\",\"id\":\"shared\",\"body\":\"\"}\n");
        for i in 0..32 {
            input.push_str(&format!("{{\"op\":\"append\",\"log\":\"l\",\"id\":\"{name}{i}\",\"body\":\"\"}}\n"));
        }
        barrier.wait();
        let replies = serve(dir.path(), &input);
        assert_eq!(replies[0]["seq"], 1);
        replies[1..].iter().map(|r| r["seq"].as_i64().unwrap()).collect::<Vec<_>>()
    };
    let mut seqs = std::thread::scope(|s| {
        let a = s.spawn(|| writer("a"));
        let mut seqs = writer("b");
        seqs.extend(a.join().unwrap());
        seqs
    });
    seqs.sort_unstable();
    assert_eq!(seqs, (2..=65).collect::<Vec<_>>());
}

#[test]
fn racing_different_bytes_for_one_id_commits_only_the_winner() {
    let dir = tempfile::tempdir().unwrap();
    let barrier = std::sync::Barrier::new(2);
    let send = |body| {
        let request = json!({"op":"append","log":"l","id":"one","body":body});
        barrier.wait();
        (body, serve(dir.path(), &format!("{request}\n")).remove(0))
    };
    let replies = std::thread::scope(|s| {
        let a = s.spawn(|| send("YQ=="));
        let b = send("Yg==");
        [a.join().unwrap(), b]
    });
    let rows = serve(dir.path(), "{\"op\":\"read\",\"log\":\"l\",\"after\":0}\n");
    assert_eq!(rows[1], json!({"op":"end","log":"l","seq":1}));
    assert!(replies.iter().any(|(body, _)| rows[0]["body"] == *body));
    for (body, reply) in replies {
        if rows[0]["body"] == body {
            assert_eq!(reply, json!({"op":"stored","log":"l","id":"one","seq":1}));
        } else {
            assert_eq!(reply, json!({"op":"conflict"}));
        }
    }
}

#[test]
fn only_complete_bounded_frames_can_append() {
    let dir = tempfile::tempdir().unwrap();
    let append = |body: &str| format!("{{\"op\":\"append\",\"log\":\"l\",\"id\":\"e\",\"body\":\"{body}\"}}");
    let full = STANDARD.encode([255; 65536]);
    for input in [append("AA=="), " ".repeat(100_000) + "\n"] {
        let mut child = relay(dir.path()).args(["serve", "--stdio"]).spawn().unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        assert!(!child.wait_with_output().unwrap().status.success());
    }
    let too_big = STANDARD.encode([255; 65537]);
    let input = format!(
        "{}\n{}\n{}\n{{\"op\":\"read\",\"log\":\"l\",\"after\":0}}\n",
        append("?!"),
        append(&too_big),
        append(&full)
    );
    assert_eq!(
        serve(dir.path(), &input),
        [
            json!({"op":"invalid"}),
            json!({"op":"invalid"}),
            json!({"op":"stored","log":"l","id":"e","seq":1}),
            json!({"op":"event","log":"l","seq":1,"id":"e","body":full}),
            json!({"op":"end","log":"l","seq":1}),
        ]
    );
}

#[test]
fn malformed_requests_do_not_change_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let input = r#"{
["append","l","array","AA=="]
{"op":"append","log":"l","id":"","body":""}
{"op":"append","log":"l","id":"a","seq":2,"body":""}
{"op":"append","log":"l","id":"a","id":"b","body":""}
{"op":"read","log":"l","after":-1}
{"op":"read","log":"l","after":0,"checkpoint":"0000000000000000000000000000000000000000000000000000000000000000"}
{"op":"read","log":"l","after":0}
"#;
    let mut expected = vec![json!({"op":"invalid"}); 7];
    expected.push(json!({"op":"end","log":"l","seq":0}));
    assert_eq!(serve(dir.path(), input), expected);
}

#[path = "relay/store.rs"]
mod store;
