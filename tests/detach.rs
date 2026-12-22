//! However a mallee ends, its tmux control client detaches and the session it watched from goes with the last one.
//! tmux's server (seen on 3.4 and 3.7b) crashes when a session ends by itself (destroy-unattached) under a client leaving it.
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

struct Lab { dir: PathBuf, _temp: tempfile::TempDir }

impl Drop for Lab {
    fn drop(&mut self) { let _ = self.command("tmux").arg("-S").arg(self.dir.join("mux")).arg("kill-server").output(); }
}

impl Lab {
    /// A repository, a private server, and a tmux that writes down what each control client is told.
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        for d in ["bin", "repo"] { std::fs::create_dir(dir.join(d)).unwrap(); }
        let real = String::from_utf8(Command::new("sh").args(["-c", "command -v tmux"]).output().unwrap().stdout).unwrap();
        let tmux = dir.join("bin/tmux");
        std::fs::write(&tmux, format!("#!/bin/sh\ncase \"$*\" in *'-C attach'*) tee -a \"$HOME/told\" | {0} \"$@\";; *) exec {0} \"$@\";; esac\n", real.trim())).unwrap();
        std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o700)).unwrap();
        let lab = Lab { dir, _temp: temp };
        assert!(lab.command("git").args(["init", "-q"]).status().unwrap().success());
        assert!(lab.command("tmux").arg("-S").arg(lab.dir.join("mux")).args(["-f", "/dev/null", "new-session", "-d", "sleep 600"]).status().unwrap().success());
        lab
    }

    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.current_dir(self.dir.join("repo")).env("HOME", &self.dir).env("MALLEE_MUX", "tmux").env("MALLEE_MUX_TMUX_SOCKET", self.dir.join("mux")).env("TMUX_TMPDIR", &self.dir)
            .env("PATH", format!("{}:{}", self.dir.join("bin").display(), std::env::var("PATH").unwrap()));
        for k in ["TMUX", "TMUX_PANE", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"] { c.env_remove(k); }
        c
    }

    fn told(&self) -> String { std::fs::read_to_string(self.dir.join("told")).unwrap_or_default() }

    fn soon(&self, what: &str, ok: impl Fn(&str) -> bool) {
        for _ in 0..150 {
            if ok(&self.told()) { return; }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{what}: {:?}", self.told());
    }
}

#[test]
fn a_control_client_detaches_however_its_mallee_ends() {
    // to the group, as Ctrl-C at its terminal is; not -INT itself, which a test run started with & has ignored
    for (signal, group) in [("-KILL", false), ("-TERM", true)] {
        let lab = Lab::new();
        let mallee = lab.command(env!("CARGO_BIN_EXE_mallee")).args(["connect", "."]).process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        lab.soon("no control client", |t| t.contains("destroy-unattached"));
        assert!(!lab.told().contains("detach-client"));
        let to = format!("{}{}", if group { "-" } else { "" }, mallee.id());
        assert!(Command::new("kill").args([signal, "--", &to]).status().unwrap().success());
        let ended = mallee.wait_with_output().unwrap();
        assert!(std::os::unix::process::ExitStatusExt::signal(&ended.status).is_some(), "{signal} did not end it: {ended:?}");
        lab.soon(signal, |t| t.ends_with("detach-client\n"));
        assert!(lab.told().contains("set-option destroy-unattached off\n"));
        let sessions = || String::from_utf8(lab.command("tmux").arg("-S").arg(lab.dir.join("mux")).args(["list-sessions", "-F", "#{session_name}"]).output().unwrap().stdout).unwrap();
        lab.soon("the watch session is left", |_| !sessions().contains("_watch"));
        assert_eq!(sessions().lines().count(), 1, "the person's own is still there");
    }
}

#[test]
fn a_mallee_ends_soon_though_its_tmux_answers_nothing() {
    let lab = Lab::new();
    let mut mallee = lab.command(env!("CARGO_BIN_EXE_mallee")).args(["connect", "."]).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
    lab.soon("no control client", |t| t.contains("destroy-unattached"));
    let server = lab.command("tmux").arg("-S").arg(lab.dir.join("mux")).args(["display-message", "-p", "#{pid}"]).output().unwrap();
    let server = String::from_utf8(server.stdout).unwrap();
    let signal = |s: &str| assert!(Command::new("kill").args([s, server.trim()]).status().unwrap().success());
    signal("-STOP");
    drop(mallee.stdin.take());
    let ended = (0..50).any(|_| { std::thread::sleep(Duration::from_millis(100)); mallee.try_wait().unwrap().is_some() });
    signal("-CONT");
    if !ended { let _ = mallee.kill(); }
    let _ = mallee.wait();
    assert!(ended, "still waiting on tmux 5 seconds after it was told to end");
}
