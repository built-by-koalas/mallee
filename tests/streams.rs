//! `follow_projects`, one connection to a machine for all projects: behind a fake ssh that runs the lines here, with
//! this mallee as the one there. Its own test binary: it sets this process's environment.
use mallee::places::Machine;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

#[test]
fn a_connection_says_all_again_when_asked_is_replaced_when_dead_and_ends_with_its_machine() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let here = dir.join("here");
    let git = |args: &[&str], at: &std::path::Path| {
        let ok = Command::new("git").current_dir(at).args(["-c", "user.name=Lab", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"]).args(args).status().unwrap();
        assert!(ok.success(), "{args:?}");
    };
    git(&["init", "-q", "-b", "main", "here"], &dir);
    git(&["commit", "-q", "--allow-empty", "-m", "first"], &here);
    git(&["clone", "-q", "here", "there"], &dir);
    // the line that says the projects keeps its pid, to stop and end it by; `away` is no machine at all; with `trying`
    // that line fails after 4 s, as one to a machine that does not answer; with `dead`
    // the connection all share is there and leads nowhere, until it is told to stop
    let ssh = dir.join("ssh");
    std::fs::write(&ssh, r#"#!/bin/sh
at="$(dirname "$0")"
[ -e "$at/away" ] && exit 255
own=
while [ "$1" = "-o" ]; do [ "$2" = ControlPath=none ] && own=1; shift 2; done
[ "$1" = fixture ] || exit 255
shift
case "$*" in
  "-O check") [ -e "$at/dead" ]; exit ;;
  "-O stop") rm -f "$at/dead"; exit ;;
esac
if [ "$1" = -- ]; then shift; fi
case "$*" in *worktrees*)
  [ -e "$at/trying" ] && { echo >> "$at/tries"; sleep 4; exit 255; }
  echo $$ > "$at/pid" ;;
esac
[ -e "$at/dead" ] && [ -z "$own" ] && exec sleep 100
exec sh -c "exec $*"
"#).unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir_all(dir.join(".local/bin")).unwrap();
    // the mallee there takes 20 s to read the project `slow`
    let slow = dir.join("slow");
    git(&["clone", "-q", "here", "slow"], &dir);
    let mallee_there = dir.join(".local/bin/mallee");
    std::fs::write(&mallee_there, format!("#!/bin/sh\ncase \"$1 $PWD\" in 'worktrees '*/slow) sleep 20 ;; esac\nexec {} \"$@\"\n", env!("CARGO_BIN_EXE_mallee"))).unwrap();
    std::fs::set_permissions(&mallee_there, std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    // SAFETY: set before any thread of this test binary's single test starts
    unsafe {
        std::env::set_var("HOME", &dir);
        std::env::set_var("XDG_CONFIG_HOME", dir.join("config"));
        std::env::set_var("MALLEE_MUX_TMUX_SOCKET", dir.join("socket"));
        std::env::set_var("PATH", &path);
    }
    let mallee = |words: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_mallee")).args(words).current_dir(&here).output().unwrap();
        assert!(out.status.success(), "{words:?} {out:?}");
    };
    mallee(&["machine", "add", "lab", "fixture"]);
    mallee(&["machine", "map", "lab", "~/there"]);

    let ((follow, roots), (tx, heard)) = (channel(), channel());
    std::thread::spawn(move || mallee::alone::follow_projects(roots, move |_, m| tx.send(m).is_ok()));
    let all = vec![here.to_string_lossy().into_owned()];
    fn until(heard: &Receiver<Machine>, what: &str, ok: impl Fn(&Machine) -> bool) {
        while !ok(&heard.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| panic!("never {what}"))) {}
    }
    let there = |m: &Machine| m.answers == Some(true) && !m.worktrees.is_empty();
    // once it has been the same for a while: a connection may just be being opened
    let pid = || {
        let read = || std::fs::read_to_string(dir.join("pid")).unwrap_or_default().trim().to_owned();
        let (mut now, mut since) = (read(), Instant::now());
        while now.is_empty() || since.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(50));
            let next = read();
            if next != now { (now, since) = (next, Instant::now()); }
        }
        now
    };
    let signal = |how: &str, pid: &str| assert!(Command::new("kill").args([how, pid]).status().unwrap().success());
    follow.send(all.clone()).unwrap();
    until(&heard, "heard", there);

    // The project leaves the list and is back at once: nothing changed there, and it is said again all the same.
    follow.send(vec![]).unwrap();
    follow.send(all.clone()).unwrap();
    until(&heard, "said again", there);
    // So it is when only asked for, on the connection that stands.
    let stands = pid();
    follow.send(all.clone()).unwrap();
    until(&heard, "said again when asked", there);
    assert_eq!(pid(), stands, "a connection that gives signs is kept");
    // A worktree there with an @ in its name is asked of that machine, not of one named by the rest.
    let why = mallee::alone::ask("fix@2@lab", &all[0], "read", &[]).unwrap_err();
    assert!(!why.contains("2@lab"), "{why}");

    // Dead without a word: once asked it is replaced, well before it counts as silent, and not by one that shares
    // what it was on. Until then nothing old is said as if it held; the new one says it, changed or not.
    std::fs::write(dir.join("dead"), "").unwrap();
    signal("-STOP", &stands);
    // with what says `.` for it while a project is read
    let under = Command::new("pgrep").args(["-P", &stands]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    for pid in under.lines() { let _ = Command::new("kill").args(["-STOP", pid]).status(); }
    while heard.recv_timeout(Duration::from_secs(1)).is_ok() {}
    follow.send(all.clone()).unwrap();
    let asked = Instant::now();
    assert!(heard.recv_timeout(Duration::from_secs(10)).is_err(), "said before the machine gave a sign");
    // then it is away, before the new one speaks
    assert_eq!(heard.recv_timeout(Duration::from_secs(20)).expect("never away").answers, Some(false));
    while pid() == stands {
        assert!(asked.elapsed() < Duration::from_secs(40), "the dead connection was kept");
    }
    for pid in under.lines() { let _ = Command::new("kill").args(["-CONT", pid]).status(); }
    assert!(!dir.join("dead").exists(), "the new one shares the dead connection");
    until(&heard, "said by the new connection", there);

    // The project can't be told from another here any more: what was said of it is not said to hold, but why.
    std::fs::rename(here.join(".git"), dir.join("kept.git")).unwrap();
    signal("-KILL", &pid());
    until(&heard, "said not to be asked", |m| m.answers.is_none() && !m.detail.is_empty() && !m.worktrees.is_empty());
    std::fs::rename(dir.join("kept.git"), here.join(".git")).unwrap();
    follow.send(all.clone()).unwrap();
    until(&heard, "heard again", there);

    // One that takes 20 s to read comes first, and all are asked for meanwhile: the connection is kept through it, and
    // the one after it is heard.
    while heard.recv_timeout(Duration::from_secs(1)).is_ok() {}
    let before = pid();
    let both = vec![slow.to_string_lossy().into_owned(), all[0].clone()];
    follow.send(both.clone()).unwrap();
    while pid() == before {}
    let stands = pid();
    follow.send(both).unwrap();
    until(&heard, "heard after a slow one", |m| there(m) && m.worktrees[0].name == "there");
    assert_eq!(pid(), stands, "a slow project is not a dead connection");
    follow.send(all.clone()).unwrap();
    until(&heard, "heard without the slow one", there);

    // Asked for while an attempt is failing, and back since: tried again at once, not after the wait that has grown.
    let stands = pid();
    std::fs::write(dir.join("trying"), "").unwrap();
    signal("-KILL", &stands);
    let began = Instant::now();
    while std::fs::read(dir.join("tries")).map_or(0, |tries| tries.len()) < 2 {
        assert!(began.elapsed() < Duration::from_secs(60), "not tried twice");
        std::thread::sleep(Duration::from_millis(50));
    }
    while heard.recv_timeout(Duration::from_millis(100)).is_ok() {}
    std::fs::remove_file(dir.join("trying")).unwrap();
    follow.send(all.clone()).unwrap();
    let asked = Instant::now();
    until(&heard, "heard once back", there);
    assert!(asked.elapsed() < Duration::from_secs(15), "the ask was lost: {:?}", asked.elapsed());

    // Its machine goes away and is then forgotten: no word of it any more, however often it is asked for.
    std::fs::write(dir.join("away"), "").unwrap();
    signal("-KILL", &pid());
    until(&heard, "away", |m| m.answers == Some(false));
    mallee(&["machine", "remove", "lab"]);
    while heard.recv_timeout(Duration::from_secs(1)).is_ok() {}
    for _ in 0..2 {
        follow.send(all.clone()).unwrap();
        assert!(heard.recv_timeout(Duration::from_secs(4)).is_err(), "a forgotten machine was said");
    }
}
