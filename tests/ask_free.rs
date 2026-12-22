//! No pane at all is no one's agent: alone in this file, as it sets the environment.
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn asked_for_no_pane_no_mallee_is_asked_to_let_go() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("agents");
    let tmux = |args: &[&str]| String::from_utf8(Command::new("tmux").arg("-S").arg(&socket).args(["-f", "/dev/null"]).args(args).output().unwrap().stdout).unwrap().trim().to_string();
    let pane = tmux(&["new-session", "-d", "-P", "-F", "#{pane_id}", "sleep 60"]);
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
    let _ = other.kill();
    let _ = other.wait();
    tmux(&["kill-server"]);
    assert_eq!((said, wanted.as_str()), (Ok(()), ""));
    assert!(took < Duration::from_secs(1), "{took:?}");
}
