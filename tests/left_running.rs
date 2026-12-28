//! A mallee whose terminal is gone ends itself once nothing can be lost, and one no one looks at starts
//! next to no programs. Each test has a home, repository and tmux servers of its own.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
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
printf '? for shortcuts\n❯ \n'
read said
id=a1b2c3d4-0000-4000-8000-000000000001; case $said in second*) id=a1b2c3d4-0000-4000-8000-000000000002;; esac
at=$(date -u +%Y-%m-%dT%H:%M:%SZ) here=$(pwd)
to="$HOME/.claude/projects/$(pwd | sed 's/[^a-zA-Z0-9]/-/g')"
mkdir -p "$HOME/.claude/sessions" "$to"
printf '{"pid":%s,"sessionId":"%s","cwd":"%s"}' $$ $id "$here" > "$HOME/.claude/sessions/$$.json"
printf '{"type":"user","sessionId":"%s","cwd":"%s","timestamp":"%s","message":{"role":"user","content":"%s"}}\n' $id "$here" $at "$said" > "$to/$id.jsonl"
case $said in ask*)
# as mallee's hooks say it: the same question through each redraw
[ "$said" = ask ] && tmux set -p -t $TMUX_PANE @mallee_permission one ';' set -p -t $TMUX_PANE @mallee_state asks
q() { printf '\033[2J\033[HWhich test suite?\r\n%s 1. Unit\r\n%s 2. Type something.\r\nEnter to select · ↑/↓ to navigate · Esc to cancel' "$1" "$2"; }
stty raw -echo; q '❯' ' '; dd bs=1 count=1 2>/dev/null >/dev/null; q ' ' '❯'; exec sleep 300;;
esac
printf '{"type":"assistant","sessionId":"%s","cwd":"%s","timestamp":"%s","message":{"role":"assistant","model":"claude-opus-5-6","stop_reason":"end_turn","content":[{"type":"text","text":"All done here."}]}}\n' $id "$here" $at >> "$to/$id.jsonl"
printf '\033[2J\033[H? for shortcuts\n❯ \n'
while read more; do
printf '{"type":"user","sessionId":"%s","cwd":"%s","timestamp":"%s","message":{"role":"user","content":"%s"}}\n' $id "$here" $(date -u +%Y-%m-%dT%H:%M:%SZ) "$more" >> "$to/$id.jsonl"
case $more in hooked*) tmux set -p -t $TMUX_PANE @mallee_state busy;; esac
printf '\033[2J\033[H✻ Working… (esc to interrupt)\n'
sleep 14
printf '{"type":"assistant","sessionId":"%s","cwd":"%s","timestamp":"%s","message":{"role":"assistant","model":"claude-opus-5-6","stop_reason":"end_turn","content":[{"type":"text","text":"The long turn is done."}]}}\n' $id "$here" $(date -u +%Y-%m-%dT%H:%M:%SZ) >> "$to/$id.jsonl"
case $more in hooked*) tmux set -p -t $TMUX_PANE @mallee_state done;; esac
printf '\033[2J\033[H? for shortcuts\n❯ \n'
done
"#;

struct Lab {
    _dir: tempfile::TempDir,
    root: PathBuf,
    grace: u64,
}

impl Lab {
    fn new() -> Lab {
        let dir = tempfile::Builder::new().prefix("mallee-left-").tempdir_in("/tmp").unwrap();
        let lab = Lab { root: dir.path().canonicalize().unwrap(), _dir: dir, grace: GRACE };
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
            .env("MALLEE_MUX_TMUX_SOCKET", self.root.join("agents")).env("MALLEE_HOST_GRACE", self.grace.to_string())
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

    /// Each agent's process, still there or not.
    fn agents(&self) -> Vec<String> {
        let all = self.tmux(&self.root.join("agents"), &["list-panes", "-a", "-F", "#{@mallee_agent} #{pane_pid} #{pane_dead}"]);
        let mut all: Vec<_> = all.lines().filter(|l| l.starts_with("claude ") && l.ends_with(" 0")).map(String::from).collect();
        all.retain(|l| Command::new("kill").args(["-0", l.split(' ').nth(1).unwrap()]).status().unwrap().success());
        all.sort();
        all
    }

    fn thread(&self) -> String {
        let dir = std::fs::read_dir(self.root.join("home/.claude/projects")).unwrap().flatten().next().unwrap().path();
        std::fs::read_to_string(dir.join("a1b2c3d4-0000-4000-8000-000000000001.jsonl")).unwrap()
    }

    fn sees(&self, text: &str) {
        until(&format!("{text:?} on the screen"), || { let s = self.screen(); if s.contains(text) { Some(()) } else { LAST.set(s); None } });
    }

    /// The screen is another than `was`, and stays as it is a while.
    fn settles(&self, was: &str) {
        let mut last = (Instant::now(), self.screen());
        until("a screen at rest", || {
            let now = self.screen();
            if now != last.1 { last = (Instant::now(), now); }
            (last.1 != was && last.0.elapsed() > Duration::from_millis(900)).then_some(())
        });
    }

    /// Closed as a window is: its programs lose their terminal.
    fn close(&self) { self.tmux(&self.terminal(), &["kill-server"]); }

    /// Hosts that answer.
    fn hosts(&self) -> Vec<PathBuf> {
        let folders = std::fs::read_dir(&self.root).unwrap().flatten().filter(|d| d.file_name().to_string_lossy().starts_with("tmux-"));
        folders.flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()).map(|f| f.path())
            .filter(|f| f.file_name().unwrap().to_string_lossy().starts_with("mallee-ui-") && !self.tmux(f, &["list-panes", "-a"]).is_empty()).collect()
    }

    /// The drafts kept.
    fn kept(&self) -> Vec<String> {
        std::fs::read_dir(self.root.join("home/config/mallee/terminal-drafts")).into_iter().flatten().flatten().map(|f| std::fs::read_to_string(f.path()).unwrap()).collect()
    }

    fn ends(&self, host: &Path) {
        until("the host's end", || {
            let ps = self.run("ps", &["-A", "-ww", "-o", "pid=,ppid=,stat=,etime=,args="]);
            let name = host.file_name().unwrap().to_str().unwrap();
            let there: Vec<_> = String::from_utf8_lossy(&ps.stdout).lines().filter(|l| l.contains(name)).map(String::from).collect();
            LAST.set(format!("{}\nclients: {}\npanes: {}\n{}", self.tmux(host, &["capture-pane", "-p"]), self.tmux(host, &["list-clients"]),
                self.tmux(host, &["list-panes", "-a", "-F", "#{pane_pid} ready #{@mallee_ready} told #{@mallee_resume}"]), there.iter().map(|l| l.chars().take(170).collect::<String>()).collect::<Vec<_>>().join("\n")));
            self.tmux(host, &["list-panes", "-a"]).is_empty().then_some(())
        });
    }

    /// Longer than a host with nothing to lose would last.
    fn stays(&self, host: &Path) {
        std::thread::sleep(Duration::from_secs(GRACE * 2 + 1));
        assert!(!self.tmux(host, &["list-panes", "-a"]).is_empty(), "the host ended: {:?}", self.kept());
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        if self.root.join("home/.cache/mallee/streams").is_dir() {
            self.run(env!("CARGO_BIN_EXE_mallee"), &["stop"]);
        }
        let hosts = self.hosts();
        for s in hosts.iter().chain([&self.root.join("agents"), &self.root.join("back"), &self.root.join("own"), &self.terminal()]) { self.tmux(s, &["kill-server"]); }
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
    lab.keys(&["half a thought", "BTab"]); // the modes, open over the draft at once
    lab.sees("plan");
    let agents = lab.agents();
    assert_eq!(agents.len(), 1);
    lab.close();
    lab.ends(&host);
    assert_eq!(lab.agents(), agents, "its agent went with it");
    lab.open("claude --here --thread a1b2c3d4-0000-4000-8000-000000000001");
    lab.sees("All done here.");
    until("its socket taken away", || (!host.exists()).then_some(()));
    lab.sees("half a thought");
}

/// A thread with a file and a shell open, the file in front, and a command said in the shell.
fn with_tabs(lab: &Lab) -> String {
    std::fs::write(lab.root.join("shop/peas.txt"), "sow them in rows\n").unwrap();
    lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    lab.keys(&["C-q", "C"]);
    let agents = lab.root.join("agents");
    let shell = until("a shell", || lab.tmux(&agents, &["list-panes", "-a", "-F", "#{session_name}"]).lines().find(|s| s.starts_with("mallee-shell-")).map(String::from));
    lab.tmux(&agents, &["send-keys", "-t", &shell, "echo said-$((40+2))", "Enter"]);
    lab.sees("said-42");
    lab.keys(&["C-\\"]); // out of its own screen
    lab.sees("fix it claude");
    lab.settles("");
    lab.keys(&["C-q", "g"]);
    lab.sees("sow them in rows");
    lab.keys(&["Enter"]);
    lab.settles("");
    shell
}

#[test]
fn claude_opens_its_last_thread_with_its_tabs_after_a_kill() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let shell = with_tabs(&lab);
    let agents = lab.agents();
    for h in lab.hosts() { lab.tmux(&h, &["kill-server"]); }
    lab.close();
    lab.open("claude");
    // the file in front, the shell as it was left behind
    lab.sees("sow them in rows");
    lab.sees("shell");
    lab.keys(&["C-q", "p"]);
    lab.settles("");
    if !lab.screen().contains("said-42") { lab.keys(&["C-q", "p"]); }
    lab.sees("said-42");
    lab.keys(&["C-q", "p"]);
    assert_eq!(lab.agents(), agents, "another agent was started");
    let shells = lab.tmux(&lab.root.join("agents"), &["list-sessions", "-F", "#{session_name}"]);
    assert_eq!(shells.lines().filter(|s| s.starts_with("mallee-shell-")).collect::<Vec<_>>(), [shell]);
}

#[test]
fn claude_opens_its_last_thread_with_its_tabs_after_the_computer_restarts() {
    let mut lab = Lab::new();
    lab.grace = 600;
    with_tabs(&lab);
    for h in lab.hosts().iter().chain([&lab.root.join("agents")]) { lab.tmux(h, &["kill-server"]); }
    lab.close();
    lab.open("claude");
    lab.sees("sow them in rows");
    // a new shell in the old one's tab
    lab.keys(&["C-q", "p"]);
    lab.sees("shell · /");
    assert!(!lab.screen().contains("said-42"));
}

#[test]
fn a_shell_open_as_its_terminal_was_closed_goes_on_in_the_next_mallee() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let shell = with_tabs(&lab);
    let host = lab.hosts().remove(0);
    lab.close();
    lab.open(TAKE_UP);
    lab.sees("sow them in rows");
    lab.ends(&host);
    let shells = lab.tmux(&lab.root.join("agents"), &["list-sessions", "-F", "#{session_name}"]);
    assert_eq!(shells.lines().filter(|s| s.starts_with("mallee-shell-")).collect::<Vec<_>>(), [shell]);
}

/// tmux keeps the pane of an agent that ended (3.8 without its process id): it gets no row beside the one that
/// went on with its conversation, however often that happens.
#[test]
fn a_thread_whose_agent_ended_has_one_row_when_it_goes_on() {
    let mut lab = Lab::new();
    lab.grace = 600;
    lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    let agents = lab.root.join("agents");
    // every agent's row, by its mark
    let rows = || lab.screen().lines().skip(1).filter_map(|l| Some(l.split_once('│')?.0.trim().to_string())).filter(|l| l.contains('✳')).collect::<Vec<_>>();
    let named = || until("its name", || { let r = rows(); LAST.set(format!("{r:?}")); r.iter().any(|r| r.ends_with("fix it")).then_some(()) });
    for (n, words) in ["the corn", "the peas"].iter().enumerate() {
        let was = lab.agents();
        assert_eq!(was.len(), 1);
        assert!(Command::new("kill").arg(was[0].split(' ').nth(1).unwrap()).status().unwrap().success());
        lab.sees("claude ended");
        named();
        assert_eq!(rows().len(), 1, "{:?}", rows());
        lab.keys(&[words, "Enter"]);
        until("another agent", || { LAST.set(lab.screen()); (lab.agents().len() == 1 && lab.agents() != was).then_some(()) });
        lab.sees("All done here.");
        // the sidebar is read anew every few seconds
        std::thread::sleep(Duration::from_secs(6));
        let ended = lab.tmux(&agents, &["list-panes", "-a", "-F", "#{@mallee_agent} #{pane_dead}"]).lines().filter(|l| *l == "claude 1").count();
        assert_eq!((ended, rows().len()), (n + 1, 1), "{:?}", rows());
    }
}

/// The agent a tab prepared is no other tab's once that tab is closed: neither one's open on its home, nor a new one's.
#[test]
fn a_home_keeps_its_agent_when_another_tab_is_closed() {
    let mut lab = Lab::new();
    lab.grace = 600;
    lab.program("codex", include_str!("../crates/driver/src/wire/codex/stand_in.py"));
    // all six are here, so agy is the fifth in the menu
    for agent in ["pi", "opencode", "grok"] { lab.program(agent, "#!/bin/sh\nexit 1\n"); }
    lab.program("agy", "#!/bin/sh\nprintf '? for shortcuts\\n› \\n'\nwhile read -r said; do printf '%s\\n' \"$said\" >> \"$HOME/agy-was-told\"; done\n");
    std::fs::write(lab.root.join("home/config/mallee/last"), "codex\n\n").unwrap();
    let host = lab.open("--here");
    lab.sees("What should codex work on?");
    lab.keys(&["C-q", "c"]);
    lab.sees("New thread with");
    lab.keys(&["5"]);
    lab.sees("What should agy work on?");
    let agents = lab.root.join("agents");
    let prepared = || lab.tmux(&agents, &["list-panes", "-a", "-F", "#{@mallee_agent} #{@mallee_starting} #{pane_dead}"]).lines().any(|l| l == "agy  0");
    until("the agent it prepares", || prepared().then_some(()));
    // the × on its tab, then y
    let (row, column) = until("the ×", || lab.screen().lines().enumerate().filter(|(_, l)| l.contains("+ New tab"))
        .find_map(|(i, l)| Some((i + 1, l.split_once('×')?.0.chars().count() + 1))));
    for end in ["M", "m"] { lab.keys(&["-l", &format!("\x1b[<0;{column};{row}{end}")]); }
    lab.sees("Close this tab?");
    lab.keys(&["y"]);
    lab.sees("What should codex work on?");
    // the first tab became agy's within a second or so
    std::thread::sleep(Duration::from_secs(4));
    assert!(prepared(), "it ended with its tab: this shows nothing");
    lab.sees("What should codex work on?");
    // nor does a new one's home begin with it
    lab.tmux(&host, &["new-window", "-c", lab.root.join("shop").to_str().unwrap(), &format!("{} --here", env!("CARGO_BIN_EXE_mallee"))]);
    until("a second tab", || (lab.tmux(&host, &["list-windows"]).lines().count() == 2).then_some(()));
    lab.settles("");
    lab.sees("What should codex work on?");
    lab.tmux(&host, &["kill-window"]);
    lab.settles("");
    lab.keys(&["meant for the first tab", "Enter"]);
    // Only the app-server replies with the words it received.
    lab.sees("done: meant for the first tab");
    assert!(!lab.root.join("home/agy-was-told").exists(), "another tab's agent was told");
}

const TAKE_UP: &str = "claude --here --thread a1b2c3d4-0000-4000-8000-000000000001";

#[test]
fn a_thread_whose_terminal_was_closed_comes_to_the_next_mallee_at_once() {
    // long before its host would end by itself
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    let agents = lab.agents();
    lab.keys(&["half a thought"]);
    lab.sees("half a thought");
    lab.close();
    lab.open(TAKE_UP);
    lab.sees("All done here.");
    lab.ends(&host);
    assert_eq!(lab.agents(), agents, "another agent was started, or its own ended");
    lab.sees("half a thought");
    lab.keys(&["C-u", "a long one", "Enter"]);
    until("the message", || lab.thread().contains("a long one").then_some(()));
}

/// Its claude writes what it is told after its first words with the last letter gone, as an agent may drop one: that
/// message is never found word for word in its thread.
fn drops_a_letter(lab: &Lab) {
    let drops = CLAUDE.replace(r#""$more" >> "$to"#, r#""${more%?}" >> "$to"#);
    assert_ne!(drops, CLAUDE);
    lab.program("claude", &drops);
}

/// Not answered by the mallee left behind, the next one would start a second agent.
#[test]
fn a_thread_whose_last_message_lost_a_letter_comes_to_the_next_mallee() {
    let mut lab = Lab::new();
    lab.grace = 600;
    drops_a_letter(&lab);
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    lab.keys(&["water the peas", "Enter"]);
    until("the message", || lab.thread().contains("\"water the pea\"").then_some(()));
    let agents = lab.agents();
    assert_eq!(agents.len(), 1);
    lab.close();
    lab.open("claude");
    lab.sees("water the pea");
    lab.ends(&host);
    assert_eq!(lab.agents(), agents, "another agent was started, or its own ended");
    assert!(lab.kept().iter().any(|d| d.contains("water the peas")), "the words as you wrote them are gone");
}

/// The same of the thread now in hand, as one it left is asked for.
#[test]
fn a_thread_left_is_given_up_though_the_next_ones_last_message_lost_a_letter() {
    let mut lab = Lab::new();
    lab.grace = 600;
    drops_a_letter(&lab);
    let host = two_threads(&lab, || {});
    lab.keys(&["water the peas", "Enter"]);
    until("its turn", || { let s = lab.screen(); (s.contains("water the pea") && !s.contains("water the peas")).then_some(()) });
    let agents = lab.agents();
    lab.close();
    lab.open(TAKE_UP);
    lab.sees("fix it claude");
    assert!(lab.hosts().contains(&host), "the first mallee ended");
    assert_eq!(lab.agents(), agents, "another agent was started, or one ended");
}

#[test]
fn what_waits_in_a_thread_comes_with_it_and_goes_once() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    lab.keys(&["hooked and long", "Enter"]);
    until("the turn", || lab.thread().contains("hooked and long").then_some(()));
    lab.keys(&["then the peas", "M-Enter"]);
    lab.sees("⌥↑");
    lab.close();
    lab.open(TAKE_UP);
    lab.ends(&host);
    lab.sees("then the peas");
    assert!(!lab.thread().contains("then the peas"), "sent before the turn was over");
    until("its turn", || { LAST.set(lab.screen()); lab.thread().contains("then the peas").then_some(()) });
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(lab.thread().matches("\"content\":\"then the peas\"").count(), 1);
}

#[test]
fn a_comment_half_written_in_a_review_comes_with_its_thread() {
    let mut lab = Lab::new();
    lab.grace = 600;
    std::fs::write(lab.root.join("shop/new.txt"), "a\nb\n").unwrap();
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    for k in [&["C-r"][..], &["Enter"], &["c"], &["half a comment"]] { let was = lab.screen(); lab.keys(k); lab.settles(&was); }
    lab.sees("half a comment");
    lab.close();
    lab.open(TAKE_UP);
    lab.ends(&host);
    // the review is the tab in front, as it was
    lab.sees("new.txt · diff");
    lab.settles("");
    lab.sees("Unsent comment on new.txt:1");
    lab.keys(&["Enter", "c"]);
    lab.sees("half a comment");
}

/// What a sub came to is not the old mallee's to keep: the next one finds it, and tells it once.
#[test]
fn a_subs_reply_not_yet_told_is_told_once_by_the_next_mallee() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    let agents = lab.root.join("agents");
    let main = lab.tmux(&agents, &["list-panes", "-a", "-f", "#{==:#{@mallee_agent},claude}", "-F", "#{socket_path},#{pid},0 #{pane_id}"]);
    let (tmux, pane) = main.trim().split_once(' ').unwrap();
    lab.keys(&["hooked and long", "Enter"]);
    until("the turn", || lab.thread().contains("hooked and long").then_some(()));
    let sub = lab.run("env", &[&format!("TMUX={tmux}"), &format!("TMUX_PANE={pane}"), env!("CARGO_BIN_EXE_mallee"), "sub", "start", "claude", "--name", "weeds", "second bed"]);
    assert!(sub.status.success(), "{}", String::from_utf8_lossy(&sub.stderr));
    lab.sees("weeds");
    // it has replied, its reply seen, the main agent still at work
    std::thread::sleep(Duration::from_secs(6));
    assert!(!lab.thread().contains("what your subs came to"), "told before the turn was over");
    lab.close();
    lab.open(TAKE_UP);
    lab.ends(&host);
    until("the reply told", || { LAST.set(lab.screen()); lab.thread().contains("what your subs came to").then_some(()) });
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(lab.thread().matches("what your subs came to").count(), 1);
}

fn real_tmux() -> String {
    let real = Command::new("sh").args(["-c", "command -v tmux"]).output().unwrap();
    String::from_utf8(real.stdout).unwrap().trim().to_string()
}

/// The terminal comes back to the old mallee's host at one step of the hand-over: its tmux, asked for that step,
/// opens the terminal first (`before`) or right after. The old one never ends in front of it.
fn come_back(step: &str, before: bool, grace: u64) -> (Lab, PathBuf, Vec<String>) {
    let mut lab = Lab::new();
    lab.grace = grace;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    let agents = lab.agents();
    lab.keys(&["half a thought"]);
    lab.sees("half a thought");
    lab.close();
    back_at(&lab, &host, step, before);
    (lab, host, agents)
}

/// The host's next terminal comes as tmux is asked for `step`.
fn back_at(lab: &Lab, host: &Path, step: &str, before: bool) {
    until("no terminal", || lab.tmux(host, &["list-clients"]).is_empty().then_some(()));
    let (real, root, on) = (real_tmux(), lab.root.display(), host.display());
    let come = format!("rm {root}/step; {real} -S {root}/back -f /dev/null new-session -d -x 120 -y 34 \"env -u TMUX -u TMUX_PANE {real} -S {on} attach || sleep 60\"; i=0; while [ $i -lt 20 ] && [ -z \"$({real} -S {on} list-clients 2>/dev/null)\" ]; do i=$((i+1)); sleep .1; done");
    let (first, then) = if before { (come.as_str(), "") } else { ("", come.as_str()) };
    // (the pane that asked may be gone by then: its signal is not this script's)
    lab.program("tmux", &format!("#!/bin/sh\ncase \"$*\" in *{step}*) if [ -e {root}/step ]; then trap '' HUP; {first}\n{real} \"$@\"; s=$?; {then}\nexit $s; fi;; esac\nexec {real} \"$@\"\n"));
    std::fs::write(lab.root.join("step"), "").unwrap();
}

fn stays_in_front(step: &str, before: bool) {
    let (lab, host, agents) = come_back(step, before, 600);
    lab.open(TAKE_UP);
    lab.sees("This thread is open in another terminal window");
    let back = lab.root.join("back");
    // it goes on where it was, the new one with nothing to write in
    lab.tmux(&back, &["send-keys", " goes on"]);
    until("the old one in hand", || lab.tmux(&back, &["capture-pane", "-p"]).contains("half a thought goes on").then_some(()));
    assert!(!lab.root.join("step").exists() && !lab.tmux(&host, &["list-clients"]).is_empty());
    assert!(!lab.screen().contains("All done here."), "{}", lab.screen());
    assert_eq!(lab.agents(), agents);
    lab.tmux(&back, &["kill-server"]);
}

#[test]
fn a_terminal_back_before_the_old_mallee_looks_keeps_it() { stays_in_front("list-clients", true); }

#[test]
fn a_terminal_back_after_the_old_mallee_looked_keeps_it() { stays_in_front("list-clients", false); }

#[test]
fn a_terminal_back_as_the_old_mallee_ends_keeps_it() { stays_in_front("if-shell*session_attached", true); }

#[test]
fn a_terminal_back_too_late_finds_no_mallee_and_the_thread_is_in_the_next() {
    let (lab, host, agents) = come_back("if-shell*session_attached", false, 600);
    lab.open(TAKE_UP);
    lab.sees("half a thought");
    lab.ends(&host);
    assert_eq!(lab.agents(), agents);
    lab.tmux(&lab.root.join("back"), &["kill-server"]);
}

/// The same for a mallee that ends by itself, asked by no other.
#[test]
fn a_terminal_back_as_a_mallee_ends_by_itself_keeps_it() {
    let steps = ["list-clients", "if-shell*session_attached"];
    std::thread::scope(|s| for (step, before) in [(steps[0], true), (steps[0], false), (steps[1], true)] {
        s.spawn(move || {
            let (lab, host, _) = come_back(step, before, GRACE);
            until("the terminal back", || (!lab.root.join("step").exists()).then_some(()));
            lab.stays(&host);
            let back = lab.root.join("back");
            lab.tmux(&back, &["send-keys", " goes on"]);
            until("it goes on", || lab.tmux(&back, &["capture-pane", "-p"]).contains("half a thought goes on").then_some(()));
            lab.tmux(&back, &["kill-server"]);
            lab.ends(&host);
        });
    });
}

/// Its name is about to be told as another asks: detached, the words not yet said.
#[test]
fn a_mallee_whose_name_is_about_to_be_told_stays() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    let real = real_tmux();
    lab.program("tmux", &format!("#!/bin/sh\ncase \"$*\" in *'set -g @mallee_resume 1'*) touch {0}/telling; while [ ! -e {0}/tell ]; do sleep .1; done;; esac\nexec {real} \"$@\"\n", lab.root.display()));
    lab.tmux(&host, &["detach-client"]);
    until("the name about to be told", || lab.root.join("telling").exists().then_some(()));
    assert!(!lab.screen().contains("Resume with"), "said before it was marked");
    let other = lab.root.join("one");
    lab.tmux(&other, &["new-session", "-d", "-x", "120", "-y", "34", &format!("env -u TMUX -u TMUX_PANE {} {TAKE_UP}; sleep 60", env!("CARGO_BIN_EXE_mallee"))]);
    until("no thread for the other", || lab.tmux(&other, &["capture-pane", "-p"]).contains("try again in a moment").then_some(()));
    std::fs::write(lab.root.join("tell"), "").unwrap();
    lab.sees("Resume with tmux -L mallee-ui-");
    assert!(!lab.tmux(&host, &["list-panes", "-a"]).is_empty(), "it ended as its name was told");
    for t in [&other, &host] { lab.tmux(t, &["kill-server"]); }
}

/// Told a pane that is another's, it closes neither that one nor its own.
#[test]
fn a_mallee_told_a_wrong_pane_closes_none() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("--here");
    lab.sees("shop");
    let first = lab.tmux(&host, &["list-panes", "-a", "-F", "#{pane_id}"]).trim().to_string();
    lab.tmux(&host, &["new-window", &format!("exec env TMUX_PANE={first} {} claude --here --say 'fix it'", env!("CARGO_BIN_EXE_mallee"))]);
    lab.sees("All done here.");
    lab.close();
    lab.open(TAKE_UP);
    lab.sees("try again in a moment");
    assert_eq!(lab.tmux(&host, &["list-panes", "-a"]).lines().count(), 2, "one was closed");
    lab.tmux(&host, &["kill-server"]);
}

#[test]
fn a_mallee_whose_hosts_socket_was_taken_away_still_ends() {
    let lab = Lab::new();
    let host = lab.open("--here");
    lab.sees("shop");
    let pid = lab.tmux(&host, &["list-panes", "-a", "-F", "#{pane_pid}"]).trim().to_string();
    lab.close();
    std::fs::remove_dir_all(host.parent().unwrap()).unwrap();
    until("its end", || (!Command::new("kill").args(["-0", &pid]).stderr(Stdio::null()).status().unwrap().success()).then_some(()));
}

/// A terminal comes back at a moment of its own while a mallee ends, by itself or for another. However often:
/// either it finds no mallee, or it keeps the one it finds. MALLEE_ROUNDS each, MALLEE_AT_ONCE side by side:
/// `cargo test --test left_running -- --ignored --nocapture a_terminal_back_at_any_moment`.
fn at_any_moment(for_another: bool) {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let from = |name: &str, or: usize| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (rounds, at_once) = (from("MALLEE_ROUNDS", 2000), from("MALLEE_AT_ONCE", 16));
    let (next, kept, late) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|s| for _ in 0..at_once {
        s.spawn(|| while next.fetch_add(1, Relaxed) < rounds {
            let mut lab = Lab::new();
            lab.grace = if for_another { 600 } else { 1 };
            let host = lab.open("claude --here --say 'fix it'");
            lab.sees("All done here.");
            lab.close();
            if for_another { lab.open(TAKE_UP); }
            // it goes 0 to 2 s after it is asked for, or .5 to 3 s after its terminal
            let chance = std::collections::hash_map::RandomState::new();
            let chance = std::hash::Hasher::finish(&std::hash::BuildHasher::build_hasher(&chance)) % 3000;
            std::thread::sleep(Duration::from_millis(chance));
            let back = lab.root.join("back");
            lab.tmux(&back, &["new-session", "-d", "-x", "120", "-y", "34", &format!("env -u TMUX -u TMUX_PANE tmux -S {} attach; echo left; sleep 60", host.display())]);
            std::thread::sleep(Duration::from_millis(4000));
            let screen = lab.tmux(&back, &["capture-pane", "-p"]);
            // a client that was on the host says how it lost it; one that came too late, that there is none
            assert!(!["[exited]", "[server exited", "[lost", "[detached"].iter().any(|w| screen.contains(w)), "closed on a terminal:\n{screen}");
            if screen.contains("left") { late.fetch_add(1, Relaxed); } else {
                assert!(!lab.tmux(&host, &["list-clients"]).is_empty(), "{screen}");
                kept.fetch_add(1, Relaxed);
            }
            lab.tmux(&back, &["kill-server"]);
        });
    });
    let (kept, late) = (kept.into_inner(), late.into_inner());
    println!("{rounds} rounds: {kept} came in time and kept it, {late} came too late, none was closed on");
    assert_eq!(kept + late, rounds);
    assert!(kept * 10 > rounds && late * 10 > rounds, "too few on one side of the moment");
}

#[test]
#[ignore = "thousands of rounds, minutes long"]
fn a_terminal_back_at_any_moment_of_a_hand_over() { at_any_moment(true); }

#[test]
#[ignore = "thousands of rounds, minutes long"]
fn a_terminal_back_at_any_moment_of_an_end() { at_any_moment(false); }

#[test]
fn a_mallee_someone_was_told_to_come_back_to_is_not_ended_for_another() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.tmux(&host, &["detach-client"]);
    lab.sees("Resume with tmux -L mallee-ui-");
    until("the host marked", || (!lab.tmux(&host, &["show", "-gqv", "@mallee_resume"]).is_empty()).then_some(()));
    lab.open(TAKE_UP);
    lab.sees("attach · this thread waits there");
    assert!(!lab.tmux(&host, &["list-panes", "-a"]).is_empty());
    lab.tmux(&host, &["kill-server"]);
}

/// A click on a thread's row.
fn pick(lab: &Lab, thread: &str) {
    let row = 1 + until("its row", || lab.screen().lines().position(|l| l.contains(thread)));
    for end in ["M", "m"] { lab.keys(&["-l", &format!("\x1b[<0;12;{row}{end}")]); }
}

/// A mallee with "fix it" left (after `first` there) for "second bed", now in hand: its host.
fn two_threads(lab: &Lab, first: impl FnOnce()) -> PathBuf {
    lab.open("claude --here --say 'second bed'");
    lab.sees("All done here.");
    lab.settles("");
    lab.keys(&["/quit", "Enter"]);
    until("no mallee", || lab.hosts().is_empty().then_some(()));
    let host = lab.open("claude --here --new --say 'fix it'");
    lab.sees("All done here.");
    until("both agents", || (lab.agents().len() == 2).then_some(()));
    lab.settles("");
    first();
    pick(lab, "second bed");
    lab.sees("second bed claude");
    lab.settles("");
    host
}

/// The agent of "fix it" is killed, and the mallee that has it in hand says so.
fn agent_ends(lab: &Lab) {
    let pid = lab.tmux(&lab.root.join("agents"), &["list-panes", "-a", "-f", "#{m:*0001,#{@mallee_conv}}", "-F", "#{pane_pid}"]);
    assert!(Command::new("kill").arg(pid.trim()).status().unwrap().success(), "{pid}");
    lab.sees("claude ended");
}

/// The terminal closed after the agent ended: the next mallee has the thread at once, and starts one agent for it.
#[test]
fn a_thread_whose_agent_ended_comes_to_the_next_mallee_at_once() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    agent_ends(&lab);
    lab.close();
    lab.open(TAKE_UP);
    lab.ends(&host);
    until("its agent", || (lab.agents().len() == 1).then_some(()));
    lab.sees("All done here.");
}

/// Its agent ended and another thread picked, in a terminal that stays: the first is anyone's.
#[test]
fn a_thread_left_after_its_agent_ended_is_no_longer_that_terminals() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = two_threads(&lab, || agent_ends(&lab));
    lab.tmux(&lab.terminal(), &["new-window", "env", "-u", "TMUX", "-u", "TMUX_PANE", "/bin/sh"]);
    lab.open(TAKE_UP);
    until("its agent", || { LAST.set(lab.screen()); (lab.agents().len() == 2).then_some(()) });
    lab.sees("All done here.");
    assert!(lab.hosts().contains(&host), "the first mallee ended");
}

/// Which mallee follows each agent.
fn owners(lab: &Lab) -> String {
    lab.tmux(&lab.root.join("agents"), &["list-panes", "-a", "-f", "#{==:#{@mallee_agent},claude}", "-F", "#{@mallee_follower}"])
}

#[test]
fn asked_for_a_thread_it_left_a_mallee_gives_up_only_that_one() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = two_threads(&lab, || {});
    lab.keys(&["words of the second"]);
    lab.sees("words of the second");
    let agents = lab.agents();
    let owners = || owners(&lab);
    let old = owners().lines().next().unwrap().to_string();
    assert_eq!(owners().matches(&old).count(), 2, "{}", owners());
    lab.close();
    lab.open(TAKE_UP);
    lab.sees("All done here.");
    until("one each", || (owners().matches(&old).count() == 1).then_some(()));
    std::thread::sleep(Duration::from_secs(2));
    assert!(lab.tmux(&host, &["capture-pane", "-p"]).contains("words of the second"), "it ended, or lost its thread");
    assert_eq!(lab.agents(), agents);
    lab.tmux(&host, &["kill-server"]);
}

/// Its shell can't go to the next mallee while this one runs, and no tab here would show it.
#[test]
fn a_thread_left_with_a_shell_running_is_not_given_up() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = two_threads(&lab, || {
        lab.keys(&["C-q", "C"]);
        lab.sees("shell · /");
        lab.keys(&["echo said-$((40+2))", "Enter"]);
        lab.sees("said-42");
        lab.keys(&["C-\\"]);
        lab.settles("");
    });
    let was = owners(&lab);
    lab.close();
    lab.open(TAKE_UP);
    lab.sees("attach · a shell of that thread runs there");
    assert_eq!(owners(&lab), was);
    lab.tmux(&host, &["kill-server"]);
}

#[test]
fn a_thread_left_is_not_given_up_once_a_terminal_is_back() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = two_threads(&lab, || {});
    let was = owners(&lab);
    lab.close();
    // right after the look that found none
    back_at(&lab, &host, "list-clients", false);
    lab.open(TAKE_UP);
    lab.sees("This thread is open in another terminal window");
    assert!(!lab.root.join("step").exists());
    assert_eq!(owners(&lab), was);
    for s in [&lab.root.join("back"), &host] { lab.tmux(s, &["kill-server"]); }
}

#[test]
fn words_typed_while_another_thread_is_asked_for_stay_where_they_were_typed() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'second bed'");
    lab.sees("All done here.");
    lab.close();
    lab.open("claude --here --new --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    pick(&lab, "second bed");
    lab.keys(&["half a line"]);
    lab.sees("That thread is free now, open it again");
    lab.ends(&host);
    lab.keys(&[" and the rest"]);
    lab.sees("half a line and the rest");
    lab.sees("fix it claude");
    lab.settles("");
    pick(&lab, "second bed");
    lab.sees("second bed claude");
    lab.settles("");
    assert!(!lab.screen().contains("half a line"), "{}", lab.screen());
}

#[test]
fn a_thread_open_in_two_places_is_said_to_be() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    let agents = lab.root.join("agents");
    let first = lab.tmux(&agents, &["list-panes", "-a", "-f", "#{==:#{@mallee_agent},claude}", "-F", "#{pane_id}"]);
    let second = lab.tmux(&agents, &["split-window", "-d", "-P", "-F", "#{pane_id}", "-c", lab.root.join("shop").to_str().unwrap(), "-t", first.trim(), "sleep 300"]);
    for (k, v) in [("@mallee_started", "1"), ("@mallee_agent", "claude"), ("@mallee_conv", "a1b2c3d4-0000-4000-8000-000000000001")] { lab.tmux(&agents, &["set-option", "-p", "-t", second.trim(), k, v]); }
    lab.close();
    lab.open(TAKE_UP);
    lab.sees("This thread is open in two places");
    assert!(!lab.tmux(&host, &["list-panes", "-a"]).is_empty());
    lab.tmux(&host, &["kill-server"]);
}

/// A phone opens a thread that a terminal has in hand (`mallee serve`): it reads it and writes in it, and the
/// terminal keeps it, there and once the phone is gone.
#[test]
fn a_phone_joins_a_thread_that_a_terminal_has_in_hand() {
    let lab = Lab::new();
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    let (was, agents) = (owners(&lab), lab.agents());
    assert!(!was.trim().is_empty());
    let open = r#"{"id":1,"method":"open","params":{"id":"a1b2c3d4-0000-4000-8000-000000000001"}}"#;
    let (turns, say) = (r#"{"id":2,"method":"turns"}"#, r#"{"id":3,"method":"say","params":{"text":"from the phone"}}"#);
    // what would end or change the terminal's agent
    let theirs = [r#""hand","params":{"agent":"codex"}"#, r#""fork","params":{}"#, r#""model","params":{"model":"opus"}"#, r#""mode","params":{"mode":"plan"}"#,
        r#""open","params":{"id":"a1b2c3d4-0000-4000-8000-000000000001","hand":true}"#].map(|m| format!("echo '{{\"id\":9,\"method\":{m}}}'; ")).concat();
    let phone = format!("(echo '{open}'; sleep 4; echo '{turns}'; {theirs}echo '{say}'; sleep 4) | {} serve --new --agent claude", env!("CARGO_BIN_EXE_mallee"));
    let out = std::thread::scope(|s| {
        let phone = s.spawn(|| lab.run("/bin/sh", &["-c", &phone]));
        lab.sees("from the phone");
        assert_eq!(owners(&lab), was, "the phone took it");
        phone.join().unwrap()
    });
    let said = String::from_utf8_lossy(&out.stdout);
    let read = said.lines().find(|l| l.contains(r#""id":2"#)).unwrap_or_default();
    assert!(read.contains("All done here."), "{said}{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(said.lines().filter(|l| l.contains(r#""id":9"#) && l.contains("open in Mallee on the computer")).count(), 5, "{said}");
    assert_eq!(lab.thread().matches("from the phone").count(), 1);
    // the terminal goes on with it
    assert_eq!((owners(&lab), lab.agents(), lab.hosts()), (was, agents, vec![host]));
    lab.keys(&["and from here"]);
    lab.sees("and from here");
}

/// The other way round: a terminal opens a thread that a phone has open, at once, and the phone goes on.
#[test]
fn a_terminal_opens_a_thread_that_a_phone_has_open() {
    let lab = Lab::new();
    lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    lab.keys(&["/quit", "Enter"]);
    until("no mallee", || lab.hosts().is_empty().then_some(()));
    lab.close();
    let agents = lab.agents();
    let was = owners(&lab);
    let open = r#"{"id":1,"method":"open","params":{"id":"a1b2c3d4-0000-4000-8000-000000000001"}}"#;
    let say = r#"{"id":2,"method":"say","params":{"text":"from the phone"}}"#;
    let there = lab.root.join("there");
    let phone = format!("(echo '{open}'; i=0; while [ ! -e {} ] && [ $i -lt 250 ]; do i=$((i+1)); sleep .1; done; echo '{say}'; sleep 4) | {} serve --new --agent claude", there.display(), env!("CARGO_BIN_EXE_mallee"));
    std::thread::scope(|s| {
        s.spawn(|| lab.run("/bin/sh", &["-c", &phone]));
        let phones = until("the phone's", || Some(owners(&lab)).filter(|o| *o != was && !o.trim().is_empty()));
        lab.open(TAKE_UP);
        lab.sees("All done here.");
        until("the terminal's", || (owners(&lab) != phones).then_some(()));
        std::fs::write(&there, "").unwrap();
        lab.sees("from the phone");
    });
    assert_eq!(lab.agents(), agents);
}

/// A phone still on a thread whose agent ended, and a terminal has taken it up since: its words go to that one.
#[test]
fn a_phones_words_go_to_the_agent_a_terminal_started_again() {
    let lab = Lab::new();
    lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    lab.keys(&["/quit", "Enter"]);
    until("no mallee", || lab.hosts().is_empty().then_some(()));
    lab.close();
    let (first, was) = (lab.agents(), owners(&lab));
    let open = r#"{"id":1,"method":"open","params":{"id":"a1b2c3d4-0000-4000-8000-000000000001"}}"#;
    let say = r#"{"id":2,"method":"say","params":{"text":"from the phone"}}"#;
    let there = lab.root.join("there");
    let phone = format!("(echo '{open}'; i=0; while [ ! -e {} ] && [ $i -lt 600 ]; do i=$((i+1)); sleep .1; done; echo '{say}'; sleep 4) | {} serve --new --agent claude", there.display(), env!("CARGO_BIN_EXE_mallee"));
    let agents = lab.root.join("agents");
    std::thread::scope(|s| {
        let phone = s.spawn(|| lab.run("/bin/sh", &["-c", &phone]));
        until("the phone's", || Some(owners(&lab)).filter(|o| *o != was && !o.trim().is_empty()));
        assert!(Command::new("kill").args(["-9", first[0].split(' ').nth(1).unwrap()]).status().unwrap().success());
        until("its agent's end", || lab.agents().is_empty().then_some(()));
        lab.open(TAKE_UP);
        until("the terminal's agent", || (lab.agents().len() == 1 && lab.tmux(&agents, &["list-panes", "-a", "-f", "#{==:#{pane_dead},0}", "-F", "#{@mallee_conv}"]).contains("a1b2c3d4")).then_some(()));
        lab.settles("");
        // of the one that runs: the phone lets go of the one that ended
        let follows = || lab.tmux(&agents, &["list-panes", "-a", "-f", "#{&&:#{==:#{@mallee_agent},claude},#{==:#{pane_dead},0}}", "-F", "#{@mallee_follower}"]);
        let (now, has) = (lab.agents(), follows());
        assert!(!has.trim().is_empty(), "no one follows it");
        std::fs::write(&there, "").unwrap();
        until("the phone's words", || lab.thread().contains("from the phone").then_some(()));
        let out = phone.join().unwrap();
        assert!(!String::from_utf8_lossy(&out.stdout).contains("already has a chat open"), "{out:?}");
        assert_eq!((lab.agents(), follows()), (now, has), "another was started, or the phone took it");
    });
}

/// A phone that goes from one thread to another keeps nothing of the first.
#[test]
fn a_phone_lets_go_of_the_thread_it_left() {
    let lab = Lab::new();
    two_threads(&lab, || {});
    lab.keys(&["/quit", "Enter"]);
    until("no mallee", || lab.hosts().is_empty().then_some(()));
    lab.close();
    let lines = || owners(&lab).lines().map(String::from).collect::<Vec<_>>();
    let was = lines();
    let open = |n: u8| format!(r#"{{"id":{n},"method":"open","params":{{"id":"a1b2c3d4-0000-4000-8000-00000000000{n}"}}}}"#);
    let phone = format!("(echo '{}'; sleep 4; echo '{}'; sleep 6) | {} serve --new --agent claude", open(1), open(2), env!("CARGO_BIN_EXE_mallee"));
    std::thread::scope(|s| {
        s.spawn(|| lab.run("/bin/sh", &["-c", &phone]));
        let first = until("the first", || lines().iter().zip(&was).position(|(l, w)| l != w && !l.is_empty()));
        let phones = lines()[first].clone();
        until("the second", || (lines()[1 - first] == phones).then_some(()));
        until("the first let go of", || lines()[first].is_empty().then_some(()));
    });
}

/// In a host with no word of who opened it no mallee can end: the agent ready for a first message stays as it is.
#[test]
fn an_agent_ready_for_a_first_message_ends_only_with_its_mallee() {
    let lab = Lab::new();
    let host = lab.open("claude --here");
    let ready = until("the agent", || Some(lab.agents()).filter(|a| a.len() == 1));
    lab.settles("");
    let opener = lab.tmux(&host, &["show", "-gqv", "@mallee_opener"]);
    assert!(!opener.trim().is_empty());
    lab.tmux(&host, &["set", "-gu", "@mallee_opener"]);
    lab.close();
    for _ in 0..GRACE * 40 {
        assert_eq!(lab.agents(), ready, "ended, or another started");
        std::thread::sleep(Duration::from_millis(100));
    }
    lab.tmux(&host, &["set", "-g", "@mallee_opener", opener.trim()]);
    lab.ends(&host);
    until("its agent's end", || lab.agents().is_empty().then_some(()));
}

#[test]
fn of_two_mallees_that_ask_at_once_one_has_the_thread_and_the_other_says_so() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    let agents = lab.agents();
    lab.close();
    let two = [lab.root.join("one"), lab.root.join("two")];
    std::thread::scope(|s| for t in &two {
        let lab = &lab;
        s.spawn(move || lab.tmux(t, &["new-session", "-d", "-x", "120", "-y", "34", &format!("env -u TMUX -u TMUX_PANE {} {TAKE_UP}; sleep 60", env!("CARGO_BIN_EXE_mallee"))]));
    });
    let screens = || two.iter().map(|t| lab.tmux(t, &["capture-pane", "-p"])).collect::<Vec<_>>();
    until("one with it, one refused", || {
        let all = screens();
        LAST.set(all.join("\n"));
        (all.iter().filter(|s| s.contains("All done here.")).count() == 1 && all.iter().filter(|s| s.contains("Enter closes this")).count() == 1).then_some(())
    });
    lab.ends(&host);
    assert_eq!(lab.agents(), agents);
    for t in &two { lab.tmux(t, &["kill-server"]); }
}

/// No agent runs in the thread: the two would each start one on its conversation.
#[test]
fn of_two_mallees_that_go_on_with_an_ended_thread_one_starts_its_agent() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    agent_ends(&lab);
    lab.keys(&["/quit", "Enter"]);
    lab.ends(&host);
    lab.close();
    let two = [lab.root.join("one"), lab.root.join("two")];
    std::thread::scope(|s| for t in &two {
        let lab = &lab;
        s.spawn(move || lab.tmux(t, &["new-session", "-d", "-x", "120", "-y", "34", &format!("env -u TMUX -u TMUX_PANE {} {TAKE_UP}; sleep 60", env!("CARGO_BIN_EXE_mallee"))]));
    });
    until("one with it, one refused", || {
        let all: Vec<_> = two.iter().map(|t| lab.tmux(t, &["capture-pane", "-p"])).collect();
        LAST.set(all.join("\n"));
        (all.iter().filter(|s| s.contains("All done here.")).count() == 1 && all.iter().filter(|s| s.contains("Enter closes this")).count() == 1).then_some(())
    });
    assert_eq!(lab.agents().len(), 1);
    for t in &two { lab.tmux(t, &["kill-server"]); }
}

/// What a place file names is opened only where it is this folder's and still there, and nothing it names is
/// ended that no mallee started.
#[test]
fn a_place_file_opens_and_ends_nothing_that_is_not_its_own() {
    let mut lab = Lab::new();
    lab.grace = 600;
    with_tabs(&lab);
    let agents = lab.root.join("agents");
    let places = lab.root.join("home/config/mallee/terminal-places");
    // (its lock lies beside it)
    let place = until("the tabs written", || std::fs::read_dir(&places).ok()?.flatten().filter(|f| !f.file_name().to_string_lossy().starts_with('.'))
        .map(|f| f.path()).find(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("peas.txt"))));
    for h in lab.hosts() { lab.tmux(&h, &["kill-server"]); }
    lab.close();
    // no process has these numbers; the mark, right but for whose it is, is every session's by inheritance
    let foreign = ["mallee-shell-0a1b2c3d4e5f-99999999-1-1", "work-99999999-1-1", "notes"];
    for s in foreign { lab.tmux(&agents, &["new-session", "-d", "-s", s, "sleep 300"]); }
    let id = lab.tmux(&agents, &["display-message", "-p", "-t", &format!("={}:", foreign[0]), "#{session_id}"]);
    lab.tmux(&agents, &["set-option", "-g", "@mallee_shell", &format!("99999999.ab {}", id.trim())]);
    let mut all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&place).unwrap()).unwrap();
    let t = &mut all[0];
    let server = t["server"].clone();
    assert!(!server.as_str().unwrap().is_empty());
    t["tabs"].as_array_mut().unwrap().extend([
        serde_json::json!({"File": "gone.txt"}), serde_json::json!({"Terminal": 11}), serde_json::json!({"Terminal": 12}),
        serde_json::json!({"Terminal": 13}), serde_json::json!({"Terminal": 14}), serde_json::json!({"Terminal": 15}), serde_json::json!({"Job": "x"}),
        serde_json::json!({"Note": {"title": "Lost", "slug": "../lost", "mine": false}}),
    ]);
    for (n, s) in [("11", foreign[0]), ("12", foreign[1]), ("13", foreign[2]), ("14", "mallee-shell-0a1b2c3d4e5f-99999998-1-1")] { t["shells"][n] = serde_json::json!({"session": s, "mark": "99999999.ab"}); }
    t["split"] = serde_json::json!({"Terminal": 11});
    let mine = t.clone();
    std::fs::write(&place, all.to_string()).unwrap();
    lab.open("claude");
    lab.sees("sow them in rows");
    let left = || { let all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&place).unwrap()).unwrap(); all[0].clone() };
    until("only its own tabs", || (left()["tabs"].as_array().unwrap().len() == 3).then_some(()));
    assert_eq!((left()["shells"].as_object().unwrap().len(), left()["split"].is_null()), (1, true), "{}", left());
    let sessions = || lab.tmux(&agents, &["list-sessions", "-F", "#{session_name}"]);
    lab.keys(&["C-q", "p"]);
    lab.sees("said-42");
    lab.keys(&["C-q", "p"]);
    lab.sees("All done here.");
    lab.settles("");
    lab.keys(&["/quit", "Enter"]);
    // quit: its own shell ends, no other
    until("its shell ended", || (sessions().matches("mallee-shell-").count() == 1).then_some(()));
    for s in foreign { assert!(sessions().lines().any(|l| l == s), "{s} was ended"); }
    // another worktree's: its tabs are not opened over this folder's files
    let mut other = mine;
    other["cwd"] = "/another/worktree".into();
    std::fs::write(&place, serde_json::json!([other]).to_string()).unwrap();
    lab.close();
    lab.open(TAKE_UP);
    lab.sees("All done here.");
    lab.settles("");
    assert!(!lab.screen().contains("peas.txt"), "{}", lab.screen());
    for s in foreign { assert!(sessions().lines().any(|l| l == s), "{s} was ended"); }
}

/// A session that has the very name of the next shell is someone's: not marked, not shown, not ended.
#[test]
fn a_session_with_the_name_of_a_shell_is_left_alone() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let shell = with_tabs(&lab);
    let agents = lab.root.join("agents");
    let next = format!("{}-2", shell.rsplit_once('-').unwrap().0);
    lab.tmux(&agents, &["new-session", "-d", "-s", &next, "sleep 300"]);
    lab.keys(&["C-q", "C"]);
    lab.sees("duplicate session");
    lab.settles("");
    let own = lab.tmux(&agents, &["show-options", "-t", &format!("={next}:")]);
    assert!(!own.contains("@mallee"), "{own}");
    let host = lab.hosts().remove(0);
    lab.close();
    lab.open(TAKE_UP);
    lab.ends(&host);
    lab.sees("fix it claude");
    assert!(lab.tmux(&agents, &["list-sessions", "-F", "#{session_name}"]).lines().any(|l| l == next), "it was ended");
}

/// Shells closed as mallee was quit, with no agent's server left: their tabs are there again.
#[test]
fn a_shells_tab_comes_again_with_no_server_running() {
    let mut lab = Lab::new();
    lab.grace = 600;
    with_tabs(&lab);
    lab.keys(&["C-q", "p"]);
    lab.sees("said-42");
    lab.keys(&["C-q", "p"]);
    lab.sees("All done here.");
    lab.settles("");
    lab.keys(&["/quit", "Enter"]);
    until("no mallee", || lab.hosts().is_empty().then_some(()));
    lab.tmux(&lab.root.join("agents"), &["kill-server"]);
    lab.open("claude");
    lab.sees("$\u{a0}shell");
}

#[test]
fn a_thread_that_cannot_come_is_refused_and_starts_nothing() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    let agents = lab.agents();
    lab.keys(&["/model opus"]);
    lab.sees("/model opus");
    // a second terminal, the first still there
    lab.tmux(&lab.terminal(), &["new-window", "env", "-u", "TMUX", "-u", "TMUX_PANE", "/bin/sh"]);
    lab.open(TAKE_UP);
    lab.sees("This thread is open in another terminal window");
    lab.close();
    std::thread::sleep(Duration::from_secs(1));
    lab.open(TAKE_UP);
    lab.sees("half-written words are there");
    assert!(!lab.tmux(&host, &["list-panes", "-a"]).is_empty(), "it ended with words not kept");
    assert_eq!(lab.agents(), agents, "another agent was started, or its own ended");
}

/// From koala: a window host never takes an agent down with it.
#[test]
fn an_agent_in_the_middle_of_a_turn_finishes_it_after_its_host_is_gone() {
    let lab = Lab::new();
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    let agents = lab.agents();
    assert_eq!(agents.len(), 1);
    lab.keys(&["a long one", "Enter"]);
    until("the turn", || lab.thread().contains("a long one").then_some(()));
    lab.close();
    lab.ends(&host);
    assert!(!lab.thread().contains("The long turn is done."), "the turn was over before its host");
    assert_eq!(lab.agents(), agents, "its agent went with it");
    until("the turn's end", || lab.thread().contains("The long turn is done.").then_some(()));
    assert_eq!(lab.agents(), agents);
}

#[test]
fn an_agent_whose_own_screen_is_open_outlives_its_host() {
    let lab = Lab::new();
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    let agents = lab.agents();
    assert_eq!(agents.len(), 1);
    lab.settles("");
    lab.keys(&["C-\\"]);
    let shown = || lab.tmux(&lab.root.join("agents"), &["list-clients", "-F", "#{client_control_mode}"]).lines().filter(|l| *l == "0").count();
    until("its own screen", || { LAST.set(lab.screen()); (shown() == 1).then_some(()) });
    lab.close();
    lab.ends(&host);
    assert_eq!(lab.agents(), agents, "its agent went with it");
    assert_eq!(shown(), 0, "the view is left");
}

#[test]
fn a_terminal_gone_without_a_hang_up_ends_mallee_as_a_hang_up_does() {
    // what was being written is kept: a message, or an answer
    for (say, sees, typed) in [("fix it", "All done here.", "half a thought"), ("ask", "Which test suite?", "half an answer")] { gone(say, sees, typed); }
}

fn gone(say: &str, sees: &str, typed: &str) {
    let lab = Lab::new();
    let left = lab.root.join("left");
    lab.tmux(&lab.terminal(), &["new-session", "-d", "-x", "120", "-y", "34", "/bin/sh"]);
    // a shell that runs only this: dash at a prompt ends with its terminal, before it says how mallee ended
    lab.keys(&[&format!("exec /bin/sh -c 'trap \"\" HUP; MALLEE_START=here {} claude --here --say \"{say}\"; echo $? > {}'", env!("CARGO_BIN_EXE_mallee"), left.display()), "Enter"]);
    lab.sees(sees);
    // (an agent's first question is read anew once its thread is found)
    if say == "ask" { std::thread::sleep(Duration::from_secs(4)); }
    lab.keys(&[typed]);
    lab.sees(typed);
    let agents = lab.agents();
    assert_eq!(agents.len(), 1);
    lab.close();
    let code = until("its end", || std::fs::read_to_string(&left).ok().filter(|s| s.ends_with('\n')));
    assert_eq!(code.trim(), "129", "ended, not aborted");
    assert_eq!(lab.agents(), agents, "its agent went with it");
    assert!(lab.kept().concat().contains(typed), "{:?}", lab.kept());
    until("its client let go", || lab.tmux(&lab.root.join("agents"), &["list-clients"]).is_empty().then_some(()));
}

#[test]
fn a_mallee_come_back_to_wakes_at_once() {
    // its own look for a terminal comes only once a minute
    let mut lab = Lab::new();
    lab.grace = 600;
    let log = lab.root.join("started");
    lab.program("opencode", &format!("#!/bin/sh\necho \"$@\" >> {}\necho '{{\"data\":[]}}'\n", log.display()));
    let data = lab.root.join("home/data/opencode");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("opencode.db"), "").unwrap();
    let host = lab.open("--here");
    lab.sees("shop");
    std::thread::sleep(Duration::from_secs(3)); // it has asked for the focus by now
    lab.tmux(&host, &["detach-client"]);
    lab.sees("Resume with tmux -L mallee-ui-");
    lab.close();
    std::thread::sleep(Duration::from_secs(1));
    std::fs::write(data.join("opencode.db"), "more").unwrap();
    let asked = || std::fs::read_to_string(&log).unwrap_or_default().lines().filter(|l| l.starts_with("api")).count();
    let before = asked();
    std::thread::sleep(Duration::from_secs(12));
    assert_eq!(asked(), before, "asked with no one there");
    lab.tmux(&lab.terminal(), &["new-session", "-d", "-x", "120", "-y", "34", "env", "-u", "TMUX", "tmux", "-L", host.file_name().unwrap().to_str().unwrap(), "attach"]);
    until("a look at opencode", || (asked() > before).then_some(()));
    lab.tmux(&host, &["kill-server"]);
}

#[test]
fn a_terminal_come_without_a_word_of_it_gets_the_logos() {
    // a tmux of someone's own: it tells of no focus, and the terminal is of the size the session has
    let lab = Lab::new();
    let terms = lab.run("/bin/sh", &["-c", "infocmp xterm-256color | sed 's/^xterm-256color/xterm-kitty/' | tic -x -o \"$HOME/.terminfo\" -"]);
    assert!(terms.status.success(), "{}", String::from_utf8_lossy(&terms.stderr));
    let own = lab.root.join("own");
    lab.tmux(&own, &["new-session", "-d", "-x", "120", "-y", "34", "/bin/sh", ";", "set", "-g", "status", "off", ";", "set", "-g", "allow-passthrough", "on", ";", "set", "-s", "focus-events", "off"]);
    lab.tmux(&own, &["send-keys", &format!("MALLEE_START=here {} claude --here --say 'fix it'", env!("CARGO_BIN_EXE_mallee")), "Enter"]);
    let screen = || lab.tmux(&own, &["capture-pane", "-p"]);
    until("the reply", || screen().contains("All done here.").then_some(()));
    std::thread::sleep(Duration::from_secs(7)); // it has looked, and found none
    assert!(!screen().contains('\u{10EEEE}'), "logos with no terminal to draw them");
    lab.tmux(&lab.terminal(), &["new-session", "-d", "-x", "120", "-y", "34", "env", "-u", "TMUX", "TERM=xterm-kitty", "tmux", "-S", own.to_str().unwrap(), "attach"]);
    until("the logos", || screen().contains('\u{10EEEE}').then_some(()));
    assert_eq!(lab.tmux(&own, &["display", "-p", "#{window_width}x#{window_height} #{focus-events}"]).trim(), "120x34 0");
    lab.tmux(&own, &["kill-server"]);
}

#[test]
fn someone_back_at_an_agents_own_screen_is_not_put_out_of_it() {
    let lab = Lab::new();
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    lab.settles("");
    lab.keys(&["C-\\"]);
    let on = |server: &Path| lab.tmux(server, &["list-clients", "-F", "#{client_control_mode}"]).lines().filter(|l| *l == "0").count();
    let agents = lab.root.join("agents");
    until("its own screen", || (on(&agents) == 1).then_some(()));
    // as one attached since ps was read: by a name ps doesn't tell as the host's
    let (link, back) = (lab.root.join("link"), lab.root.join("back"));
    std::os::unix::fs::symlink(&host, &link).unwrap();
    lab.tmux(&back, &["new-session", "-d", "-x", "120", "-y", "34", "env", "-u", "TMUX", "tmux", "-S", link.to_str().unwrap(), "attach"]);
    until("them back", || (on(&host) == 2).then_some(()));
    lab.close();
    lab.stays(&host);
    assert_eq!((on(&host), on(&agents)), (1, 1), "put out of the agent's screen");
    lab.tmux(&back, &["kill-server"]);
    lab.ends(&host);
}

/// Whether the host stays for what `keys` left on the screen, and ends once `undo` has taken it away.
fn keeps(args: &str, keys: &[&[&str]], sees: &str, undo: &[&str]) {
    let lab = Lab::new();
    std::fs::write(lab.root.join("shop/new.txt"), "a\nb\n").unwrap();
    let host = lab.open(args);
    lab.sees(if args.ends_with("ask") { "Which test suite?" } else { "shop" });
    // (an agent's first question is read anew once its thread is found)
    if args.ends_with("ask") { std::thread::sleep(Duration::from_secs(4)); }
    lab.settles("");
    for k in keys { let was = lab.screen(); lab.keys(k); lab.settles(&was); }
    lab.sees(sees);
    lab.close();
    lab.stays(&host);
    lab.tmux(&host, &[&["send-keys"], undo].concat());
    lab.ends(&host);
}

#[test]
fn a_fact_half_written_in_memory_keeps_its_host() {
    keeps("--here", &[&["/memory", "Enter"], &["half a fact"]], "half a fact", &["Escape"]);
}

#[test]
fn a_command_half_written_keeps_its_host() {
    keeps("--here", &[&["/model opus"]], "/model opus", &["C-u"]);
}

#[test]
fn a_branch_half_named_on_the_new_worktree_card_keeps_its_host() {
    keeps("--here", &[&["/worktree", "Enter"], &["feat-half"]], "feat-half", &["C-u"]);
}

#[test]
fn a_branch_half_named_on_the_projects_page_keeps_its_host() {
    keeps("--here", &[&["/projects", "Enter"], &["Enter"], &["n"], &["feat-half"]], "feat-half", &["C-u"]);
}

#[test]
fn an_answer_half_written_keeps_its_host() {
    keeps("claude --here --say ask", &[&["half an answer"]], "half an answer", &["C-u"]);
}

#[test]
fn an_answer_half_written_to_a_question_that_goes_becomes_a_draft() {
    let lab = Lab::new();
    // with no hooks, a question redrawn is another question
    let host = lab.open("claude --here --say 'ask anew'");
    lab.sees("Which test suite?");
    lab.keys(&["half an answer"]);
    lab.sees("half an answer");
    lab.close();
    lab.tmux(&lab.root.join("agents"), &["kill-server"]);
    lab.ends(&host);
    assert!(lab.kept().iter().any(|d| d.contains("half an answer")), "{:?}", lab.kept());
}

#[test]
fn a_comment_half_written_in_a_review_keeps_its_host() {
    keeps("--here", &[&["C-r"], &["Enter"], &["c"], &["half a comment"]], "half a comment", &["BSpace"; 20]);
}

#[test]
fn answers_given_for_you_keep_their_host() {
    keeps("--here", &[&["/auto shop", "Enter"]], "answered yes without you", &["/auto shop", "Enter"]);
}

#[test]
fn a_host_told_how_to_be_come_back_to_just_as_it_ends_stays() {
    let lab = Lab::new();
    let host = lab.open("--here");
    lab.sees("shop");
    lab.keys(&["/model opus"]);
    lab.sees("/model opus");
    lab.close();
    lab.stays(&host);
    // it would end at the next key; its name is told an instant before
    lab.tmux(&host, &["set", "-g", "@mallee_resume", "1", ";", "send-keys", "C-u"]);
    lab.stays(&host);
}

#[test]
fn two_mallees_in_a_host_end_together() {
    let lab = Lab::new();
    let host = lab.open("--here");
    lab.sees("shop");
    lab.tmux(&host, &["new-window", &format!("exec {} --here", env!("CARGO_BIN_EXE_mallee"))]);
    lab.sees("shop");
    std::thread::sleep(Duration::from_secs(1));
    lab.keys(&["/model opus"]);
    lab.sees("/model opus");
    lab.close();
    lab.stays(&host);
    assert_eq!(lab.tmux(&host, &["list-panes", "-a"]).lines().count(), 2, "one ended beside the other");
    lab.tmux(&host, &["send-keys", "C-u"]);
    lab.ends(&host);
}

#[test]
fn opencode_answers_every_mallee_at_once_and_its_errors_are_not_kept() {
    let lab = Lab::new();
    let (log, well) = (lab.root.join("started"), lab.root.join("well"));
    lab.program("opencode", &format!("#!/bin/sh\ncase \"$1 $2\" in \"api GET\") echo api >> {}; [ -e {} ] || exit 1;; esac\necho '{{\"data\":[]}}'\n", log.display(), well.display()));
    let data = lab.root.join("home/data/opencode");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("opencode.db"), "").unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let asked = || std::fs::read_to_string(&log).unwrap_or_default().lines().count();
    lab.open("--here");
    lab.sees("shop");
    let lock = lab.root.join("home/.cache/mallee-threads/opencode-1.lock");
    until("the failed lookup", || (asked() == 1 && lock.metadata().is_ok_and(|m| m.len() > 0)).then_some(()));
    std::fs::write(&well, "").unwrap();
    lab.keys(&["C-p"]);
    let kept = lab.root.join("home/.cache/mallee-threads/opencode-1.json");
    until("an answer kept", || kept.exists().then_some(()));
    let before = asked();
    lab.close();
    lab.open("--here");
    lab.sees("shop");
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(asked(), before, "asked again with nothing new");
}

#[test]
fn a_stalled_opencode_does_not_delay_start_or_another_agents_models() {
    let lab = Lab::new();
    for name in ["opencode", "pi"] {
        std::fs::remove_file(lab.root.join(format!("home/.cache/mallee/driver/models-{name}.json"))).unwrap();
    }
    lab.program("opencode", r#"#!/bin/sh
test "$1" = models || exit 1
touch "$HOME/waiting"
while test -d "$HOME" && ! test -e "$HOME/finish"; do sleep .1; done
"#);
    lab.program("pi", "#!/bin/sh\necho shop kumquat\n");
    lab.open("--here");
    until("OpenCode waiting", || lab.root.join("home/waiting").exists().then_some(()));
    lab.sees("shop");
    lab.keys(&["C-p", "kumq"]);
    lab.sees("kumquat");
    std::fs::write(lab.root.join("home/finish"), "").unwrap();
}

#[test]
fn two_windows_share_one_busy_opencode_until_the_models_are_requested() {
    let lab = Lab::new();
    let log = lab.root.join("started");
    lab.program("opencode", &format!(r#"#!/bin/sh
case "$1" in api|models) echo "$1" >> {};; *) exit 1;; esac
echo "address already in use" >&2
exit 1
"#, log.display()));
    std::fs::create_dir_all(lab.root.join("home/data/opencode")).unwrap();
    std::fs::remove_file(lab.root.join("home/.cache/mallee/driver/models-opencode.json")).unwrap();
    let calls = || std::fs::read_to_string(&log).unwrap_or_default();
    lab.open("--here");
    lab.sees("shop");
    until("opencode discovery", || (!calls().is_empty()).then_some(()));
    lab.tmux(&lab.terminal(), &["new-window", "/bin/sh"]);
    lab.open("--here");
    lab.sees("shop");
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(calls().lines().count(), 1, "{}", calls());
    lab.keys(&["C-p"]);
    until("opening the models retries immediately", || (calls().lines().count() == 2).then_some(()));
    assert!(calls().ends_with("models\n"));
    let lock = lab.root.join("home/.cache/mallee-threads/opencode-1.lock");
    until("the second failure", || lock.metadata().ok().filter(|m| m.len() > 0));
    lab.program("opencode", "#!/bin/sh\nif [ \"$1\" = models ]; then echo shop/kiwi; else echo '{\"data\":[]}' ; fi\n");
    let list = lab.run(env!("CARGO_BIN_EXE_mallee"), &["agents", "opencode", "--json"]);
    assert!(list.status.success() && String::from_utf8_lossy(&list.stdout).contains("shop/kiwi"));
    // The first window still has its empty list. Opening it picks up the other window's result.
    lab.tmux(&lab.terminal(), &["previous-window"]);
    lab.keys(&["C-p", "kiw"]);
    lab.sees("kiwi");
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
    until("the host marked", || (!lab.tmux(&host, &["show", "-gqv", "@mallee_resume"]).is_empty()).then_some(()));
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

#[test]
fn a_mallee_open_as_the_agents_server_dies_carries_on() {
    let lab = Lab::new();
    lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    assert_eq!(lab.agents().len(), 1);
    let agents = lab.root.join("agents");
    let pid = lab.tmux(&agents, &["display-message", "-p", "#{pid}"]);
    assert!(Command::new("kill").args(["-KILL", pid.trim()]).status().unwrap().success());
    until("the server's end", || lab.agents().is_empty().then_some(()));
    // it looks on, and hears its keys
    lab.sees("claude ended");
    lab.keys(&["/model opus"]);
    lab.sees("/model opus");
}

/// A shell in a tmux that is not a host, with the name of a host long gone in its environment, as every shell of a
/// server has that a mallee once started.
fn stale(lab: &Lab, server: &Path) {
    lab.tmux(server, &["new-session", "-d", "-s", "own", "-x", "120", "-y", "34", "env", "MALLEE_UI_HOST=mallee-ui-da0e", "/bin/sh"]);
}

#[test]
fn a_host_long_gone_keeps_no_mallee_from_its_own() {
    let lab = Lab::new();
    stale(&lab, &lab.terminal());
    lab.keys(&[&format!("MALLEE_START=here {} --here", env!("CARGO_BIN_EXE_mallee")), "Enter"]);
    lab.sees("shop");
    assert!(lab.hosts().is_empty(), "told to start right there");
    lab.tmux(&lab.terminal(), &["kill-server"]);
    until("its end", || lab.tmux(&lab.terminal(), &["list-panes"]).is_empty().then_some(()));
    stale(&lab, &lab.terminal());
    lab.open("--here");
    lab.sees("New tab");
}

#[test]
fn a_mallee_in_a_hosts_tab_opens_no_host_in_it() {
    let mut lab = Lab::new();
    lab.grace = 600;
    let host = lab.open("claude --here --say 'fix it'");
    lab.sees("All done here.");
    let agents = lab.root.join("agents");
    let env = lab.tmux(&agents, &["show-environment", "-g"]);
    assert!(env.contains("HOME=") && !env.contains("MALLEE_UI_HOST") && !env.contains("MALLEE_START"), "{env}");
    let drawn = |server: &Path, pane: &str, how: &str| {
        until(how, || {
            let screen = lab.tmux(server, &["capture-pane", "-p", "-t", pane]);
            let there = screen.contains("projects") || screen.contains("New tab");
            LAST.set(screen);
            there.then_some(())
        });
        assert_eq!(lab.hosts(), [host.clone()], "{how}: a host in a host");
    };
    let starts = |server: &Path, pane: &str, how: &str| {
        lab.tmux(server, &["send-keys", "-t", pane, &format!("{} --here", env!("CARGO_BIN_EXE_mallee")), "Enter"]);
        drawn(server, pane, how);
    };
    let shell = |server: &Path, args: &[&str]| lab.tmux(server, &[args, &["-P", "-F", "#{pane_id}"]].concat()).trim().to_string();
    // a thread's Terminal tab, which no terminal is attached to
    lab.settles("");
    lab.keys(&["C-q", "C"]);
    let own = until("a shell", || lab.tmux(&agents, &["list-panes", "-a", "-F", "#{session_name} #{pane_id}"]).lines()
        .find(|s| s.starts_with("mallee-shell-")).map(|s| s.split(' ').nth(1).unwrap().to_string()));
    starts(&agents, &own, "a Terminal tab");
    // a new worktree's, begun before any tab attaches to it
    lab.tmux(&agents, &["new-session", "-d", "-s", "made", "-x", "120", "-y", "34", &format!("{} --here", env!("CARGO_BIN_EXE_mallee"))]);
    drawn(&agents, "=made:", "a session no tab shows yet");
    // a shell in a tab
    let tab = shell(&host, &["new-window", "-d"]);
    starts(&host, &tab, "a shell in a tab");
    // a worktree's own session, open in a tab, its shell told of a host long gone
    stale(&lab, &agents);
    lab.tmux(&host, &["new-window", "-d", &format!("unset TMUX; exec tmux -S {} attach -t =own", agents.display())]);
    until("its client", || lab.tmux(&agents, &["list-clients", "-t", "=own"]).contains("own").then_some(()));
    starts(&agents, "=own:", "a session in a tab");
}
