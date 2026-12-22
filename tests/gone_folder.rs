//! An agent is started in its folder or not at all: tmux opens a pane for a folder that is gone in the
//! home folder, without a word. Its own test binary: it sets this process's environment.
use mallee::readers::Conversation;
use mallee::session::{self, Session, Target};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// The private tmux server, ended with the test.
struct Server(std::path::PathBuf);
impl Drop for Server {
    fn drop(&mut self) { let _ = Command::new("tmux").arg("-S").arg(&self.0).arg("kill-server").output(); }
}

fn session(root: &Path) -> Session {
    let (tx, rx) = mpsc::channel();
    Session::new(root.into(), "claude".into(), Arc::new(Mutex::new(Target::default())), tx, rx)
}

/// What came of the start: where the agent runs, or why there is none.
fn came_to(mut s: Session) -> Result<String, String> {
    if s.starting.is_some() {
        let msg = s.rx.recv_timeout(Duration::from_secs(40)).unwrap();
        s.take(msg);
    }
    if s.home() { return Err(s.note.clone()); }
    let at = mallee::mux::cwd(&s.pane());
    mallee::mux::close(&s.pane());
    Ok(at)
}

#[test]
fn an_agent_is_never_started_in_the_home_folder_for_one_that_is_gone() {
    let temp = tempfile::Builder::new().prefix("mallee-gone-").tempdir_in("/tmp").unwrap();
    let home = temp.path().canonicalize().unwrap();
    let (gone, shop, socket) = (home.join("gone"), home.join("shop"), home.join("private.sock"));
    for dir in ["bin", "shop"] { std::fs::create_dir_all(home.join(dir)).unwrap(); }
    let agent = home.join("bin/claude");
    std::fs::write(&agent, "#!/bin/sh\necho '? for shortcuts'\nexec sleep 60\n").unwrap();
    std::fs::set_permissions(&agent, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let path = format!("{}:{}", home.join("bin").display(), std::env::var("PATH").unwrap());
    // SAFETY: set before any thread of this test binary's single test starts
    unsafe {
        for var in ["TMUX", "TMUX_PANE"] { std::env::remove_var(var); }
        for (var, to) in [("HOME", &home), ("TMUX_TMPDIR", &home), ("XDG_CONFIG_HOME", &home.join("config")),
            ("XDG_DATA_HOME", &home.join("data")), ("MALLEE_MUX_TMUX_SOCKET", &socket)] { std::env::set_var(var, to); }
        std::env::set_var("MALLEE_MUX", "tmux");
        std::env::set_var("PATH", &path);
    }
    let _server = Server(socket);
    let start = |root: &Path| {
        let mut s = session(root);
        s.start(Some("fix the save"));
        came_to(s)
    };
    let resume = |cwd: &Path| {
        let conv = Conversation { agent: "claude", id: "a1b2".into(), file: home.join("a1b2.jsonl"), cwd: cwd.to_string_lossy().into(), ..Default::default() };
        let mut s = session(&shop);
        s.take_up(session::head(conv, &[]), false);
        came_to(s)
    };
    // A folder that is there, and koala's own, are started in and resumed in.
    let koala = session::koala_home().unwrap();
    for dir in [&shop, &koala] {
        let there = Ok(dir.to_string_lossy().into_owned());
        assert_eq!((start(dir), resume(dir)), (there.clone(), there));
    }
    let refused = Err(format!("The folder {} is gone. Nothing was started.", gone.display()));
    assert_eq!((start(&gone), resume(&gone)), (refused.clone(), refused));
    assert_eq!(resume(Path::new("")), Err("mallee doesn't know which folder this thread ran in. Nothing was started.".into()));
    assert!(mallee::mux::all_panes().is_empty());
    assert!(mallee::mux::open(&gone.to_string_lossy(), &gone.to_string_lossy(), "claude", &["claude".into()]).is_err(), "mallee sub and mallee thread resume");
}
