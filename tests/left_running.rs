//! A mallee whose terminal is gone ends itself once nothing can be lost, and one no one looks at starts
//! next to no programs. Each test has a home, repository and tmux servers of its own.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Seconds a host waits for its terminal here (MALLEE_HOST_GRACE).
const GRACE: u64 = 2;
/// Programs a mallee may start in a minute while no one looks, besides the one look for its terminal. It was
/// 158 to 461.
const A_MINUTE: usize = 6;

/// Answers what it is told once, and keeps a transcript as claude does.
const CLAUDE: &str = r#"#!/bin/sh
case " $* " in *" -p "*) exit;; esac
printf '? for shortcuts\n❯ '
read said
id=a1b2c3d4-0000-4000-8000-000000000001 at=$(date -u +%Y-%m-%dT%H:%M:%SZ) here=$(pwd)
to="$HOME/.claude/projects/$(pwd | sed 's/[^a-zA-Z0-9]/-/g')"
mkdir -p "$HOME/.claude/sessions" "$to"
printf '{"pid":%s,"sessionId":"%s","cwd":"%s"}' $$ $id "$here" > "$HOME/.claude/sessions/$$.json"
printf '{"type":"user","sessionId":"%s","cwd":"%s","timestamp":"%s","message":{"role":"user","content":"%s"}}\n' $id "$here" $at "$said" > "$to/$id.jsonl"
printf '{"type":"assistant","sessionId":"%s","cwd":"%s","timestamp":"%s","message":{"role":"assistant","model":"claude-opus-5-6","stop_reason":"end_turn","content":[{"type":"text","text":"All done here."}]}}\n' $id "$here" $at >> "$to/$id.jsonl"
printf '\033[2J\033[H? for shortcuts\n❯ '
while read more; do :; done
"#;

struct Lab {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Lab {
    fn new() -> Lab {
        let dir = tempfile::Builder::new().prefix("mallee-left-").tempdir_in("/tmp").unwrap();
        let lab = Lab { root: dir.path().canonicalize().unwrap(), _dir: dir };
        for d in ["home/bin", "home/config/mallee", "home/.cache/mallee/driver", "shop"] { std::fs::create_dir_all(lab.root.join(d)).unwrap(); }
        for agent in ["pi", "opencode", "agy", "grok"] { std::fs::write(lab.root.join(format!("home/.cache/mallee/driver/models-{agent}.json")), "[]").unwrap(); }
        lab.program("claude", CLAUDE);
        for args in [&["init", "-q", "-b", "main"][..], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "a"]] {
            assert!(lab.run("git", args).status.success());
        }
        lab
    }

    fn program(&self, name: &str, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = self.root.join("home/bin").join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn run(&self, program: &str, args: &[&str]) -> std::process::Output {
        let home = self.root.join("home");
        let path = std::env::var("PATH").unwrap();
        Command::new(program).args(args).current_dir(if self.root.join("shop").is_dir() { self.root.join("shop") } else { self.root.clone() })
            .env_clear().env("HOME", &home).env("PATH", format!("{}:{path}", home.join("bin").display())).env("TERM", "xterm-256color").env("LANG", "C.UTF-8").env("SHELL", "/bin/sh")
            .env("XDG_CONFIG_HOME", home.join("config")).env("XDG_DATA_HOME", home.join("data")).env("TMUX_TMPDIR", &self.root)
            .env("MALLEE_MUX_TMUX_SOCKET", self.root.join("agents")).env("MALLEE_HOST_GRACE", GRACE.to_string())
            .stdin(Stdio::null()).output().unwrap()
    }

    fn tmux(&self, socket: &Path, args: &[&str]) -> String {
        let out = self.run("tmux", &[&["-u", "-S", socket.to_str().unwrap(), "-f", "/dev/null"], args].concat());
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// The terminal mallee is opened in, with a shell under it as a terminal has.
    fn terminal(&self) -> PathBuf { self.root.join("pty") }

    fn open(&self, args: &str) -> PathBuf {
        let before = self.hosts();
        if self.tmux(&self.terminal(), &["list-panes"]).is_empty() {
            self.tmux(&self.terminal(), &["new-session", "-d", "-x", "120", "-y", "34", "env", "-u", "TMUX", "-u", "TMUX_PANE", "/bin/sh"]);
        }
        self.keys(&[&format!("{} {args}", env!("CARGO_BIN_EXE_mallee")), "Enter"]);
        until("a host", || self.hosts().into_iter().find(|h| !before.contains(h)))
    }

    fn keys(&self, keys: &[&str]) { self.tmux(&self.terminal(), &[&["send-keys"], keys].concat()); }

    fn screen(&self) -> String { self.tmux(&self.terminal(), &["capture-pane", "-p"]) }

    fn sees(&self, text: &str) {
        until(&format!("{text:?} on the screen"), || { let s = self.screen(); if s.contains(text) { Some(()) } else { LAST.set(s); None } });
    }

    /// Closed as a window is: its programs lose their terminal.
    fn close(&self) { self.tmux(&self.terminal(), &["kill-server"]); }

    /// Hosts that answer.
    fn hosts(&self) -> Vec<PathBuf> {
        let folders = std::fs::read_dir(&self.root).unwrap().flatten().filter(|d| d.file_name().to_string_lossy().starts_with("tmux-"));
        folders.flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()).map(|f| f.path())
            .filter(|f| f.file_name().unwrap().to_string_lossy().starts_with("mallee-ui-") && !self.tmux(f, &["list-panes", "-a"]).is_empty()).collect()
    }

    fn ends(&self, host: &Path) {
        until("the host's end", || self.tmux(host, &["list-panes", "-a"]).is_empty().then_some(()));
    }

    /// Longer than a host with nothing to lose would last.
    fn stays(&self, host: &Path) {
        std::thread::sleep(Duration::from_secs(GRACE * 2 + 1));
        assert!(!self.tmux(host, &["list-panes", "-a"]).is_empty(), "the host ended");
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let hosts = self.hosts();
        for s in hosts.iter().chain([&self.root.join("agents"), &self.terminal()]) { self.tmux(s, &["kill-server"]); }
    }
}

thread_local! { static LAST: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) }; }

fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(25) {
        if let Some(t) = look() { return t; }
        std::thread::sleep(Duration::from_millis(60));
    }
    panic!("no {what}\n{}", LAST.take());
}

#[test]
fn a_host_with_nothing_to_lose_ends_and_its_agent_and_draft_stay() {
    let lab = Lab::new();
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.keys(&["half a thought"]);
    lab.sees("half a thought");
    lab.close();
    lab.ends(&host);
    assert!(!host.exists(), "its socket is left");
    let agents = lab.tmux(&lab.root.join("agents"), &["list-panes", "-a", "-F", "#{pane_dead} #{@mallee_agent}"]);
    assert!(agents.contains("0 claude"), "its agent ended: {agents}");
    lab.open("claude --here --thread a1b2c3d4-0000-4000-8000-000000000001");
    lab.sees("All done here.");
    assert!(!lab.screen().contains("half a thought"));
    lab.keys(&["C-z", "d"]);
    lab.sees("half a thought");
}

#[test]
fn a_program_in_a_shell_tab_keeps_its_host() {
    let lab = Lab::new();
    let host = lab.open("--here");
    lab.sees("shop");
    lab.tmux(&host, &["new-window", "-d", "sleep 300"]);
    lab.close();
    lab.stays(&host);
}

#[test]
fn a_terminal_of_yours_beside_the_thread_keeps_its_host_until_it_ends() {
    let lab = Lab::new();
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.keys(&["C-q", "T"]);
    let agents = lab.root.join("agents");
    let shell = until("a shell", || lab.tmux(&agents, &["list-panes", "-a", "-F", "#{session_name}"]).lines().find(|s| s.starts_with("mallee-shell-")).map(String::from));
    lab.tmux(&agents, &["send-keys", "-t", &shell, "sleep 300", "Enter"]);
    lab.close();
    lab.stays(&host);
    let shells = lab.tmux(&agents, &["list-panes", "-t", &shell, "-F", "#{pane_current_command}"]);
    assert!(shells.contains("sleep"), "its program ended: {shells}");
    lab.tmux(&agents, &["kill-session", "-t", &shell]);
    lab.ends(&host);
}

#[test]
fn a_host_told_how_to_be_come_back_to_stays_while_its_folder_does() {
    let lab = Lab::new();
    let host = lab.open("--here");
    lab.sees("shop");
    lab.tmux(&host, &["detach-client"]);
    lab.sees("Resume with tmux -L mallee-ui-");
    lab.close();
    lab.stays(&host);
    let name = host.file_name().unwrap().to_str().unwrap();
    lab.tmux(&lab.terminal(), &["new-session", "-d", "-x", "120", "-y", "34", "env", "-u", "TMUX", "tmux", "-L", name, "attach"]);
    lab.sees("shop");
    lab.close();
    std::fs::remove_dir_all(lab.root.join("shop")).unwrap();
    lab.ends(&host);
}

#[test]
fn a_mallee_no_one_looks_at_starts_next_to_nothing() {
    let lab = Lab::new();
    let log = lab.root.join("started");
    for name in ["git", "tmux", "ps", "ssh", "opencode"] {
        let real = std::env::split_paths(&std::env::var_os("PATH").unwrap()).map(|d| d.join(name)).find(|p| p.is_file());
        let then = real.map_or("echo '{\"data\":[]}'".into(), |r| format!("exec {} \"$@\"", r.display()));
        let then = if name == "opencode" { "echo '{\"data\":[]}'".into() } else { then };
        lab.program(name, &format!("#!/bin/sh\necho {name} \"$@\" >> {}\n{then}\n", log.display()));
    }
    // an opencode somewhere goes on writing
    let data = lab.root.join("home/data/opencode");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("opencode.db"), "").unwrap();
    // what git says of files just written is asked again
    std::thread::sleep(Duration::from_secs(4));
    lab.open("--here");
    lab.sees("shop");
    std::thread::sleep(Duration::from_secs(3));
    lab.keys(&["-H", "1b", "5b", "4f"]); // the terminal goes behind
    std::thread::sleep(Duration::from_secs(1));
    let started = || std::fs::read_to_string(&log).unwrap().lines().filter(|l| !l.contains("send-keys") && !l.starts_with("ps ")).map(String::from).collect::<Vec<_>>();
    let before = started().len();
    for n in 0..22 {
        std::fs::write(data.join("opencode.db-wal"), "x".repeat(n)).unwrap();
        std::thread::sleep(Duration::from_secs(1));
    }
    let now = started();
    // two rounds of what it asks every ten seconds
    assert!(now.len() - before <= A_MINUTE / 3, "{:#?}", now[before..].iter().map(|l| l.chars().take(120).collect::<String>()).collect::<Vec<_>>());
    // in front again: opencode is asked at once
    lab.keys(&["-H", "1b", "5b", "49"]);
    until("a look at opencode", || started()[now.len()..].iter().any(|l| l.starts_with("opencode api")).then_some(()));
}
