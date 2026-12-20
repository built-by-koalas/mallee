//! The phone speaks the existing worktree stream and session protocol over one pipe.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn koala_stays_in_its_home_and_streams_the_opened_project() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let repo = home.join("my repo");
    assert!(Command::new("git").args(["init", "-q"]).arg(&repo).status().unwrap().success());
    let config = home.join(".config/mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("hooks-off"), "").unwrap();
    std::fs::write(config.join("runtimes.json"), r#"[{"name":"lab","ssh":"fixture"}]"#).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mallee"));
    command.current_dir(&repo).args(["connect", "--koala", "--new", "--agent", "claude", "--model", "opus"])
        .env_clear().env("PATH", std::env::var_os("PATH").unwrap()).env("HOME", &home)
        .env("MALLEE_MUX_TMUX_SOCKET", home.join("private.sock"))
        .stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines() {
            if tx.send(serde_json::from_str::<Value>(&line.unwrap()).unwrap()).is_err() { break; }
        }
    });
    let next = || rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let hello = next();
    assert_eq!(hello["connect"], 1);
    assert_eq!(hello["koala"], 1);
    assert_eq!(hello["machines"], json!(["lab"]));
    let opened = next();
    assert_eq!(opened["event"], "opened");
    assert_eq!(opened["root"], json!(config.join("agent")));
    assert_eq!(opened["pane"], "");
    assert!(std::fs::read_to_string(config.join("agent/AGENTS.md")).unwrap().contains(repo.to_str().unwrap()));
    let input = child.stdin.as_mut().unwrap();
    writeln!(input, "{}", json!({"id": 1, "method":"inbox-answer", "params":{"worktree":"my repo","pane":"%42","prompt":"old","n":1}})).unwrap();
    writeln!(input, "{}", json!({"id": 2, "method":"state"})).unwrap();
    let (mut snapshot, mut refused, mut idle) = (false, false, false);
    while !(snapshot && refused && idle) {
        let row = next();
        if row.is_array() { assert_eq!(row[0]["path"], json!(repo)); snapshot = true; }
        if row["id"] == 1 { assert_eq!(row["error"], "The agent's terminal changed"); refused = true; }
        if row["id"] == 2 { assert_eq!(row["result"]["busy"], false); idle = true; }
    }
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());

    // An SSH reader can disappear before stdin closes. The first snapshot must end the session cleanly.
    let mut child = command.spawn().unwrap();
    drop(child.stdout.take());
    for _ in 0..100 {
        if let Some(exit) = child.try_wait().unwrap() {
            assert!(exit.success());
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    panic!("connect stayed open without a reader");
}
