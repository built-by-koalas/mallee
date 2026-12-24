//! What another mallee has in hand, and no pane at all, which is no one's agent: alone in this file, as it sets the environment.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn an_agent_another_terminal_has_is_neither_taken_nor_asked_for_by_no_name() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("agents");
    let tmux = |args: &[&str]| String::from_utf8(Command::new("tmux").arg("-S").arg(&socket).args(["-f", "/dev/null"]).args(args).output().unwrap().stdout).unwrap().trim().to_string();
    let pane = tmux(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-c", dir.path().to_str().unwrap(), "sleep 60"]);
    // another mallee, still running, follows the agent in the pane tmux takes for the current one
    let mut other = Command::new("sleep").arg("60").spawn().unwrap();
    tmux(&["set-option", "-p", "-t", &pane, "@mallee_follower", &other.id().to_string()]);
    // SAFETY: the only test in this process, before anything else reads the environment.
    unsafe {
        for k in ["MALLEE_MUX", "TMUX"] { std::env::remove_var(k); }
        std::env::set_var("MALLEE_MUX_TMUX_SOCKET", &socket);
        std::env::set_var("TMUX_PANE", &pane);
    }
    let began = Instant::now();
    let said = mallee::mux::ask_free("");
    let (took, wanted) = (began.elapsed(), tmux(&["show-options", "-pqv", "-t", &pane, "@mallee_wanted"]));
    // an agent picked in a terminal here, that another terminal has: it stays that one's
    let conv = mallee::readers::Conversation { agent: "claude", id: "c1".into(), cwd: dir.path().to_string_lossy().into_owned(), ..Default::default() };
    for (k, v) in [("@mallee_agent", "claude"), ("@mallee_conv", "c1")] { tmux(&["set-option", "-p", "-t", &pane, k, v]); }
    let (tx, rx) = std::sync::mpsc::channel();
    let mut session = mallee::Session::new(dir.path().into(), "claude".into(), Default::default(), tx, rx);
    let head = mallee::session::head(conv, &mallee::mux::all_panes());
    assert_eq!(head.pane, pane);
    session.take_up(head, false);
    let (follower, has) = (tmux(&["show-options", "-pqv", "-t", &pane, "@mallee_follower"]), other.id().to_string());
    let _ = other.kill();
    let _ = other.wait();
    tmux(&["kill-server"]);
    assert_eq!((said, wanted.as_str()), (Ok(()), ""));
    assert_eq!((follower, session.home(), session.note.as_str()), (has, true, "This agent already has a chat open."));
    assert!(took < Duration::from_secs(1), "{took:?}");
}
