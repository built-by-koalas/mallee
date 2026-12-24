//! The phone speaks the existing worktree stream and session protocol over one pipe.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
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
    std::fs::write(config.join("runtimes.json"), r#"[{"name":"lab","ssh":"fixture"},{"name":"local","ssh":""}]"#).unwrap();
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
    let instructions = std::fs::read_to_string(config.join("agent/AGENTS.md")).unwrap();
    assert!(instructions.contains("MALLEE_KOALA_PROJECT"));
    assert!(!instructions.contains(repo.to_str().unwrap()));
    let input = child.stdin.as_mut().unwrap();
    writeln!(input, "{}", json!({"id": 0, "method":"ping"})).unwrap();
    writeln!(input, "{}", json!({"id": 1, "method":"inbox-answer", "params":{"worktree":"my repo","pane":"%42","prompt":"old","n":1}})).unwrap();
    writeln!(input, "{}", json!({"id": 2, "method":"state"})).unwrap();
    let (mut pong, mut snapshot, mut refused, mut idle) = (false, false, false, false);
    while !(pong && snapshot && refused && idle) {
        let row = next();
        if row["id"] == 0 { assert_eq!(row["result"], true, "{row}"); pong = true; }
        if row.is_array() { assert_eq!(row[0]["path"], json!(repo)); snapshot = true; }
        if row["id"] == 1 { assert_eq!(row["error"], "The agent's terminal changed"); refused = true; }
        if row["id"] == 2 { assert_eq!(row["result"]["busy"], false); idle = true; }
    }
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());

    // Opening another folder, even outside git, must not change the first koala's instructions.
    std::fs::write(config.join("runtimes.json"), "{unfinished").unwrap();
    let output = command.current_dir(&home).stdin(Stdio::null()).output().unwrap();
    assert!(output.status.success());
    let greeting: Value = serde_json::from_slice(output.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(greeting, json!({"connect":1,"koala":1,"machines":[],"projects":[]}));
    assert_eq!(std::fs::read_to_string(config.join("agent/AGENTS.md")).unwrap(), instructions);
    let misplaced = Command::new(env!("CARGO_BIN_EXE_mallee"))
        .current_dir(&repo).args(["connect", ".", "--koala"]).env_clear().env("HOME", &home).output().unwrap();
    assert!(!misplaced.status.success());
    assert!(String::from_utf8_lossy(&misplaced.stderr).contains("mallee connect"));

    // An SSH reader can disappear before stdin closes. The first snapshot must end the session cleanly.
    let mut child = command.current_dir(&repo).stdin(Stdio::piped()).spawn().unwrap();
    drop(child.stdout.take());
    expect_exit(child);
}

#[test]
fn serve_stops_after_a_reply_pipe_breaks_even_without_snapshots_or_pings() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("hooks-off"), "").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mallee"))
        .current_dir(home.path()).args(["serve", "--new"])
        .env_clear().env("PATH", std::env::var_os("PATH").unwrap()).env("HOME", home.path())
        .env("MALLEE_MUX_TMUX_SOCKET", home.path().join("private.sock"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(reader.next().unwrap().unwrap().contains("opened"));
    assert!(reader.next().unwrap().unwrap().contains("state"));
    drop(reader);
    writeln!(child.stdin.as_mut().unwrap(), "{}", json!({"method":"state","id":1})).unwrap();
    expect_exit(child);
}

fn expect_exit(mut child: Child) {
    for _ in 0..100 {
        if let Some(exit) = child.try_wait().unwrap() {
            assert!(exit.success());
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    panic!("session stayed open without a reader");
}
