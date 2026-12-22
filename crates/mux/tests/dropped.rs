//! A tmux server that goes takes no mallee with it: what was asked of it is answered with None at once. A file of
//! its own, so that its socket can be named for the whole process.
use mallee_mux::tmux::Control;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn a_server_killed_ends_what_is_asked_of_it() {
    let socket = std::env::temp_dir().join(format!("mallee-mux-dropped-{}", std::process::id()));
    // SAFETY: the only test here, before it starts a thread
    unsafe { std::env::set_var("MALLEE_MUX_TMUX_SOCKET", &socket) };
    let tmux = |args: &[&str]| Command::new("tmux").arg("-S").arg(&socket).args(["-f", "/dev/null"]).args(args).stdin(Stdio::null()).output().unwrap();
    let kill = |signal: &str, pid: &str| assert!(Command::new("kill").args([signal, pid]).status().unwrap().success());
    for under_way in [true, false] {
        assert!(tmux(&["new-session", "-d", "sleep 60"]).status.success());
        let pid = String::from_utf8(tmux(&["display-message", "-p", "#{pid}"]).stdout).unwrap().trim().to_owned();
        let mut control = Control::open().expect("a client");
        assert!(control.ask("list-panes -a").expect("an answer").is_ok());
        // stopped, it takes the question and gives no answer
        if under_way { kill("-STOP", &pid); } else { kill("-KILL", &pid); std::thread::sleep(Duration::from_millis(200)); }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let said = control.ask("list-panes -a").is_none();
            let began = Instant::now();
            drop(control);
            let _ = tx.send((said, began.elapsed()));
        });
        if under_way {
            assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "answered by a stopped server");
            kill("-KILL", &pid);
        }
        let (none, letting_go) = rx.recv_timeout(Duration::from_secs(5)).expect("still waiting for a server that is gone");
        assert!(none && letting_go < Duration::from_secs(1), "{letting_go:?}");
    }
    let _ = std::fs::remove_file(&socket);
}
