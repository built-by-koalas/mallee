//! A person's own status line can hold a key: it reaches the claude mallee starts, and never a command line, which everybody on
//! the computer can read. claude is a stand-in, in a pane of a private tmux, in a home of its own.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

const KEY: &str = "made-up-key-4711";
/// Says what it was started with, and stays.
const CLAUDE: &str = "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/args.new\"; mv \"$HOME/args.new\" \"$HOME/args\"\nprintf '? for shortcuts\\n❯ '\nexec sleep 60\n";

struct Lab { home: PathBuf, _temp: tempfile::TempDir }

impl Drop for Lab {
    fn drop(&mut self) { let _ = self.command("tmux").arg("-S").arg(self.home.join("mux")).arg("kill-server").output(); }
}

impl Lab {
    /// `theirs`: the person's own settings of claude.
    fn new(theirs: Option<&str>) -> Lab {
        let temp = tempfile::Builder::new().prefix("mallee-line-").tempdir_in("/tmp").unwrap();
        // (a home can have such a name too)
        let lab = Lab { home: temp.path().canonicalize().unwrap().join("it's home"), _temp: temp };
        for d in ["bin", "shop", ".claude", ".config/mallee"] { std::fs::create_dir_all(lab.home.join(d)).unwrap(); }
        std::fs::write(lab.home.join(".config/mallee/hooks-off"), "").unwrap();
        let claude = lab.home.join("bin/claude");
        std::fs::write(&claude, CLAUDE).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        if let Some(theirs) = theirs { std::fs::write(lab.home.join(".claude/settings.json"), theirs).unwrap(); }
        for args in [&["init", "-q", "-b", "main"][..], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "a"]] {
            assert!(lab.command("git").args(args).status().unwrap().success());
        }
        lab
    }

    /// Starts a claude, and does this while it runs: what it was started with, a line for each.
    fn started<T>(&self, name: &str, then: impl FnOnce() -> T) -> (String, T) {
        let _ = std::fs::remove_file(self.home.join("args"));
        let mut start = self.command(env!("CARGO_BIN_EXE_mallee")).args(["sub", "start", "claude", "--name", name, "Trim the API"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let args = (0..200).find_map(|_| { std::thread::sleep(Duration::from_millis(100)); std::fs::read_to_string(self.home.join("args")).ok() });
        let told = then();
        let _ = (start.kill(), start.wait());
        (args.expect("the stand-in was started"), told)
    }

    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.current_dir(self.home.join("shop")).env("HOME", &self.home).env("XDG_CONFIG_HOME", self.home.join(".config")).env("XDG_CACHE_HOME", self.home.join(".cache"))
            .env("PATH", format!("{}:{}", self.home.join("bin").display(), std::env::var("PATH").unwrap())).env("SHELL", "/bin/sh").env("TMUX_TMPDIR", &self.home)
            .env("MALLEE_MUX_TMUX_SOCKET", self.home.join("mux")).env_remove("CLAUDE_CONFIG_DIR").env_remove("TMUX").env_remove("TMUX_PANE").stdin(Stdio::null());
        c
    }
}

#[test]
fn a_key_in_the_persons_status_line_is_in_no_command_line() {
    let theirs = json!({"statusLine": {"type": "command", "command": format!("weather --key {KEY}")}}).to_string();
    let lab = Lab::new(Some(&theirs));
    // while it runs: all that runs here, and what tmux says it started
    let (args, (ps, panes)) = lab.started("lines", || (Command::new("ps").args(["-axww", "-o", "args="]).output().unwrap(),
        lab.command("tmux").arg("-S").arg(lab.home.join("mux")).args(["list-panes", "-a", "-F", "#{pane_start_command}"]).output().unwrap()));
    let file = PathBuf::from(args.lines().skip_while(|a| *a != "--settings").nth(1).expect(&args));
    let seen = [ps.stdout, panes.stdout].map(|o| String::from_utf8_lossy(&o).into_owned());
    // (not looked past: the file's name is there, the key isn't)
    let name = file.file_name().unwrap().to_str().unwrap();
    for s in &seen { assert!(s.contains(name), "{s}"); }
    assert!(!args.contains(KEY) && seen.iter().all(|s| !s.contains(KEY)));
    // it is in the file, which is the person's alone; and their own is as it was
    let line: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert!(line["statusLine"]["command"].as_str().unwrap().contains(KEY));
    assert_eq!([file.as_path(), file.parent().unwrap()].map(|f| f.metadata().unwrap().permissions().mode() & 0o777), [0o600, 0o700]);
    assert_eq!(std::fs::read_to_string(lab.home.join(".claude/settings.json")).unwrap(), theirs);
}

#[test]
fn who_has_no_status_line_gets_none_before_they_turn_it_on() {
    let lab = Lab::new(None);
    let args = lab.started("before", || ()).0;
    assert!(!args.contains("--settings"), "{args}");
    assert!(lab.command(env!("CARGO_BIN_EXE_mallee")).args(["status-line", "on"]).status().unwrap().success());
    let args = lab.started("after", || ()).0;
    assert!(args.contains("--settings"), "{args}");
}
