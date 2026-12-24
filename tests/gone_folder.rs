//! An agent is started in its folder or not at all: tmux opens a pane for a folder that is gone in the
//! home folder, without a word. Its own test binary: it sets this process's environment.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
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
    let _server = Server(socket.clone());
    let tmux = |from: &Path, args: &[&str]| {
        let out = Command::new("tmux").arg("-S").arg(&socket).args(args).current_dir(from).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    // The server runs from a checkout deleted since (the person's own, or one left from before): whatever
    // folder it is then asked for, tmux opens a pane in that one.
    let garden = home.join("garden");
    std::fs::create_dir(&garden).unwrap();
    tmux(&garden, &["-f", "/dev/null", "new-session", "-d", "-s", "theirs", "sleep 300"]);
    std::fs::remove_dir(&garden).unwrap();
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
    assert!(mallee::mux::open(&gone.to_string_lossy(), &gone.to_string_lossy(), "claude", &["claude".into()], mallee::halt::Who::now()).is_err(), "mallee sub and mallee thread resume");
    // The words reach the agent as they are, whatever is in them and in the folder's name.
    let odd = home.join("-a b's");
    std::fs::create_dir(&odd).unwrap();
    std::fs::write(&agent, "#!/bin/sh\nfor a in \"$PWD\" \"$@\"; do printf '%s\\0' \"$a\"; done > \"$HOME/part\"\nmv \"$HOME/part\" \"$HOME/said\"\nexec sleep 60\n").unwrap();
    let (odd, words) = (odd.to_string_lossy().into_owned(), ["claude", "-x", "it's \"$HOME\"", "two\nlines", "", "a;"].map(String::from));
    let pane = mallee::mux::open(&odd, &odd, "claude", &words, mallee::halt::Who::now()).unwrap();
    let said = home.join("said");
    for _ in 0..200 {
        if std::fs::read(&said).is_ok_and(|s| !s.is_empty()) { break; }
        std::thread::sleep(Duration::from_millis(20));
    }
    let expected: String = std::iter::once(&odd).chain(&words[1..]).map(|w| format!("{w}\0")).collect();
    assert_eq!(std::fs::read_to_string(&said).unwrap(), expected);
    mallee::mux::close(&pane);
    // A server mallee starts doesn't run from the folder mallee is in: shells and jobs have only its -c.
    tmux(&home, &["kill-server"]);
    std::fs::create_dir(&garden).unwrap();
    std::env::set_current_dir(&garden).unwrap();
    let shop = shop.to_string_lossy().into_owned();
    mallee::mux::open(&shop, &shop, "claude", &["claude".into()], mallee::halt::Who::now()).unwrap();
    std::fs::remove_dir(&garden).unwrap();
    let shell = tmux(&home, &["new-session", "-d", "-s", "shell", "-c", &shop, "-P", "-F", "#{pane_id}", "sleep 60"]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(mallee::mux::cwd(&shell), shop);
    // One that ended is still listed, in its folder, whatever tmux says of its process (3.8 nothing).
    std::fs::write(&agent, "#!/bin/sh\nexit 3\n").unwrap();
    // (many times: what tells the pane to stay must come before the end, however soon that is)
    for round in 0..100 {
        let ended = mallee::mux::open(&shop, &shop, "claude", &["claude".into()], mallee::halt::Who::now()).unwrap();
        for _ in 0..200 {
            if !mallee::mux::alive(&ended) { break; }
            std::thread::sleep(Duration::from_millis(20));
        }
        let all = mallee::mux::try_all_panes().map(|all| all.into_iter().map(|p| (p.id, p.agent, p.alive, p.cwd)).collect::<Vec<_>>());
        let row = tmux(&home, &["list-panes", "-a", "-F", "#{pane_id} pid=#{pane_pid} dead=#{pane_dead} agent=#{@mallee_agent} started=#{@mallee_started}"]);
        let listed = all.as_ref().ok().and_then(|all| all.iter().find(|p| p.0 == ended).cloned());
        assert_eq!(listed, Some((ended.clone(), "claude".into(), Some(false), shop.clone())),
            "round {round}, {ended}: there {}\nlisted: {all:?}\ntmux:\n{row}", mallee::mux::there(&ended));
        assert_eq!(mallee::mux::cwd(&ended), shop);
        mallee::mux::close(&ended);
    }
}
