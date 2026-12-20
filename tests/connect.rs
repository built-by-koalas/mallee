//! A machine's stream end to end: `mallee connect` there, behind a fake ssh that runs it here, followed
//! by `follow_machines` as mallee's screen follows it. Its own test binary: it sets this process's
//! environment.
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn a_machine_is_heard_kept_as_last_seen_when_its_stream_drops_and_heard_again() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let here = dir.join("here");
    assert!(Command::new("git").args(["init", "-q", "-b", "main"]).arg(&here).status().unwrap().success());
    assert!(Command::new("git").current_dir(&here)
        .args(["-c", "user.name=Lab", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "first"])
        .status().unwrap().success());
    assert!(Command::new("git").current_dir(&dir).args(["clone", "-q", "here", "there"]).status().unwrap().success());
    // ssh to `fixture` runs the line here, its pid (the `mallee connect` it execs) kept to end it by
    let ssh = dir.join("ssh");
    std::fs::write(&ssh, r#"#!/bin/sh
while [ "$1" = "-o" ]; do shift 2; done
[ "$1" = fixture ] || exit 255
shift
if [ "$1" = -- ]; then shift; fi
echo $$ > "$(dirname "$0")/pid"
exec sh -c "$*"
"#).unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir_all(dir.join(".local/bin")).unwrap();
    symlink(env!("CARGO_BIN_EXE_mallee"), dir.join(".local/bin/mallee")).unwrap();
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    // SAFETY: set before any thread of this test binary's single test starts
    unsafe {
        std::env::set_var("HOME", &dir);
        std::env::set_var("XDG_CONFIG_HOME", dir.join("config"));
        std::env::set_var("MALLEE_MUX_TMUX_SOCKET", dir.join("socket"));
        std::env::set_var("PATH", &path);
    }
    let add = Command::new(env!("CARGO_BIN_EXE_mallee")).args(["machine", "add", "lab", "fixture"]).current_dir(&here).output().unwrap();
    assert!(add.status.success(), "{add:?}");
    let map = Command::new(env!("CARGO_BIN_EXE_mallee")).args(["machine", "map", "lab", "~/there"]).current_dir(&here).output().unwrap();
    assert!(map.status.success(), "{map:?}");

    let (tx, heard) = mpsc::channel();
    let (_again, asks) = mpsc::channel();
    let root = here.to_string_lossy().into_owned();
    std::thread::spawn(move || mallee::alone::follow_machines(&root, asks, move |ms| tx.send(ms).is_ok()));
    let until = |what: &str, ok: &dyn Fn(&mallee::places::Machine) -> bool| loop {
        let ms = heard.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("never {what}"));
        if let Some(m) = ms.into_iter().find(|m| m.name == "lab" && ok(m)) { return m; }
    };

    let m = until("heard", &|m| m.answers == Some(true) && !m.worktrees.is_empty());
    assert_eq!((m.worktrees[0].name.as_str(), m.worktrees[0].machine.as_str(), m.detail.as_str()), ("there", "lab", ""));
    let seen = m.last_seen.expect("seen");

    // the stream drops: away, its worktrees kept as last seen
    let pid = std::fs::read_to_string(dir.join("pid")).unwrap();
    assert!(Command::new("kill").arg(pid.trim()).status().unwrap().success());
    let away = until("away", &|m| m.answers == Some(false));
    assert_eq!((away.worktrees.len(), away.last_seen), (1, Some(seen)));

    // and it is opened again
    until("heard again", &|m| m.answers == Some(true));
}
