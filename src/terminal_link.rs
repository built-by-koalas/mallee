//! Identity of a live agent in a Mallee shell. tmux keeps the pane after its foreground job exits.
use mallee_threads::Conversation;

/// Pane numbers start over on every tmux server. Scope pending displays to this socket's lifetime.
pub fn show_file(pane: &str) -> Option<std::path::PathBuf> {
    use std::{env, os::unix::fs::MetadataExt, path::PathBuf, sync::OnceLock};
    let dir = PathBuf::from(env::var_os("HOME")?).join(".cache/mallee/show");
    if let Some(id) = pane.strip_prefix('%').and_then(|id| id.parse::<u32>().ok()) {
        static SOCKET: OnceLock<PathBuf> = OnceLock::new();
        if SOCKET.get().is_none() {
            let mut tmux = std::process::Command::new("tmux");
            if let Some(s) = env::var_os("MALLEE_MUX_TMUX_SOCKET").filter(|s| !s.is_empty()) { tmux.arg("-S").arg(s); }
            let out = tmux.args(["display-message", "-p", "#{socket_path}"]).output().ok()?;
            if !out.status.success() { return None; }
            let _ = SOCKET.set(PathBuf::from(std::str::from_utf8(&out.stdout).ok()?.trim_end()));
        }
        let socket = SOCKET.get()?.metadata().ok()?;
        let born = socket.created().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_nanos());
        return Some(dir.join(format!("tmux-{}-{}-{born}-{id}", socket.dev(), socket.ino())));
    }
    let name: String = pane.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    Some(dir.join(name))
}

pub const FORMAT: &str = "#{session_name}\t#{?@mallee_checkout,#{@mallee_checkout},#{session_path}}\t#{pane_id}\t#{pane_pid}\t#{pane_current_command}\t#{@mallee_agent}\t#{@mallee_state}\t#{@mallee_session}\t#{@mallee_adopted}\t#{pane_dead}\t#{pane_current_path}\t#{pane_title}";

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Shell {
    pub name: String,
    pub wt: String,
    pub pane: String,
    pub cmd: String,
    pub agent: String,
    pub state: String,
    pub session: String,
    pub group: u32,
    pub title: String,
}

pub fn foreground(pid: u32) -> Option<u32> {
    let out = std::process::Command::new("ps").args(["-p", &pid.to_string(), "-o", "tpgid="]).output().ok()?;
    std::str::from_utf8(&out.stdout).ok()?.trim().parse().ok().filter(|&id| id > 1)
}

/// A process as `ps` tells it, with when it began: its number is another's later.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Process { pid: u32, parent: u32, group: u32, front: u32, began: String, runs: String }

impl Process {
    fn read(line: &str) -> Option<Self> {
        let mut w = line.split_whitespace();
        let mut n = || w.next()?.parse::<i64>().ok().map(|n| n.max(0) as u32);
        let (pid, parent, group, front) = (n()?, n()?, n()?, n()?);
        // (ended, and nobody asked how: it runs no more)
        if w.next()?.starts_with('Z') { return None; }
        let began = w.by_ref().take(5).collect::<Vec<_>>().join(" ");
        Some(Self { pid, parent, group, front, began, runs: w.collect::<Vec<_>>().join(" ") })
    }

    fn is(&self, agent: &str) -> bool {
        let name = |word: &str| word.rsplit('/').next().unwrap_or("").trim_end_matches(".js").to_owned();
        let mut words = self.runs.split(' ');
        let first = name(words.next().unwrap_or(""));
        // (claude can go by its version. 7z is none)
        let version = || { let mut n = first.split('.'); (0..2).all(|_| n.next().is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))) };
        first == agent || agent == "claude" && version()
            || matches!(first.as_str(), "node" | "bun" | "deno") && words.find(|w| !w.starts_with('-')).is_some_and(|w| name(w) == agent)
    }
}

fn processes() -> Option<Vec<Process>> {
    let columns = ["pid=", "ppid=", "pgid=", "tpgid=", "stat=", "lstart=", "args="];
    let out = std::process::Command::new("ps").env("LC_ALL", "C").args(["-A", "-ww"]).args(columns.iter().flat_map(|c| ["-o", c])).output().ok()?;
    let all: Vec<_> = String::from_utf8_lossy(&out.stdout).lines().filter_map(Process::read).collect();
    (out.status.success() && !all.is_empty()).then_some(all)
}

/// This one, and after it all it started.
fn with_its_own(all: &[Process], first: &Process) -> Vec<Process> {
    let mut its = vec![first.clone()];
    let mut i = 0;
    while i < its.len() {
        let more: Vec<_> = all.iter().filter(|p| p.parent == its[i].pid && !its.iter().any(|q| q.pid == p.pid)).cloned().collect();
        its.extend(more);
        i += 1;
    }
    its
}

/// The agent that was taken in as the job `taken` of the shell `shell`, and after it all it started; none, it has ended.
/// None: it can't be told for sure. Never by what is in front now alone, and never the job as a whole: a script of the
/// person's that started it is in that too.
fn its(all: &[Process], shell: u32, agent: &str, taken: Option<u32>) -> Option<Vec<Process>> {
    let root = all.iter().find(|p| p.pid == shell)?;
    // (without a shell the pane's own process is the agent)
    let taken = taken.or_else(|| root.is(agent).then_some(root.group))?;
    let job: Vec<_> = all.iter().filter(|p| p.group == taken).collect();
    let below = with_its_own(all, root);
    // The job is over: nothing of it is the shell's any more, nor in front. What the agent had started can run on in it, as a
    // server does. (Closed and begun again there, it says so only with its first hook: that one runs)
    if root.front != taken && !job.iter().any(|p| p.is(agent) || below.contains(p)) { return (!below.iter().any(|p| p.is(agent))).then(Vec::new); }
    let agents: Vec<_> = job.iter().copied().filter(|p| p.is(agent)).collect();
    let mut first = agents.iter().copied().filter(|p| !agents.iter().any(|q| q.pid == p.parent));
    let (Some(one), None) = (first.next(), first.next()) else { return None };
    (root.front == taken).then(|| with_its_own(all, one))
}

/// `its`, as things are now.
pub(crate) fn its_now(shell: u32, agent: &str, taken: Option<u32>) -> Option<Vec<Process>> { its(&processes()?, shell, agent, taken) }

/// Asks them to end, and looks for 3 seconds whether the first one has. Never more than asked: killed, it would leave the
/// person's shell without echo, and what it was writing half done.
pub(crate) fn end(its: &[Process]) -> bool {
    use rustix::process::{Pid, Signal, kill_process};
    let Some(first) = its.first() else { return true };
    // (`mallee stop` can be the agent's own)
    for p in its.iter().filter(|p| p.pid != std::process::id()) {
        if let Some(pid) = Pid::from_raw(p.pid as i32) { let _ = kill_process(pid, Signal::TERM); }
    }
    let began = std::time::Instant::now();
    while began.elapsed() < std::time::Duration::from_secs(3) {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if processes().is_some_and(|all| !all.iter().any(|p| (p.pid, &p.began) == (first.pid, &first.began))) { return true; }
    }
    false
}

/// An agent that ended without a word to its terminal leaves the mouse, its keys and its second screen to the shell.
pub(crate) fn leaves_screen(pane: &str) {
    let Ok(said) = crate::tmux::run(&["display", "-p", "-t", pane, "#{alternate_on} #{pane_tty}"]) else { return };
    let Some((second, tty)) = said.trim().split_once(' ').filter(|(_, tty)| tty.starts_with("/dev/")) else { return };
    let modes = format!("{}\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[>4;0m\x1b[?25h", if second == "1" { "\x1b[?1049l" } else { "" });
    // (held with ctrl+s it takes nothing: never waited for)
    use rustix::fs::{Mode, OFlags, open};
    if let Ok(to) = open(tty, OFlags::WRONLY | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty()) { let _ = rustix::io::write(&to, modes.as_bytes()); }
}

fn codex_title(title: &str) -> (&str, &'static str) {
    let title = title.trim();
    // The symbol between the brackets blinks while Codex waits for an answer.
    let waiting = title.split_once(" | ").filter(|(s, _)| s.starts_with('[') && s.ends_with("] Action Required")).map(|(_, name)| name);
    let title = waiting.unwrap_or(title);
    let spinning = title.starts_with(|c: char| ('\u{2800}'..='\u{28ff}').contains(&c));
    let bare = title.trim_start_matches(|c: char| ('\u{2800}'..='\u{28ff}').contains(&c) || matches!(c, '✳' | '✻' | '✓' | '●' | '•' | '○' | '◉' | '■' | '✦')).trim();
    let state = if waiting.is_some() { "asks" } else if spinning { "busy" } else { "" };
    (bare.rsplit_once(" | ").map_or(bare, |(name, _)| name.trim()), state)
}

/// A `mallee run` job's session, a shell tab's or the one its tmux client is on: mallee's, but never an agent's thread.
pub fn not_a_thread(session: &str) -> bool {
    session.starts_with("mallee-job-") || session.starts_with("mallee-shell-") || session == mallee_mux::tmux::WATCH
}

impl Shell {
    pub fn parse(line: &str) -> Option<Self> {
        let mut f = line.splitn(12, '\t');
        let (name, wt, pane, pid, cmd) = (f.next()?, f.next()?, f.next()?, f.next()?, f.next()?);
        if !name.starts_with("mallee-") || not_a_thread(name) { return None; }
        let (agent, state, session, adopted, dead, cwd, title) = (f.next()?, f.next()?, f.next()?, f.next()?, f.next()?, f.next()?, f.next()?);
        let mut sh = Self { name: name.into(), wt: wt.into(), pane: pane.into(), cmd: cmd.into(), ..Self::default() };
        if dead != "0" { return Some(sh); }
        let direct = matches!(cmd, "codex" | "claude" | "pi" | "grok" | "opencode" | "agy");
        // Claude Code can use its version number as the process name.
        let version = cmd.starts_with(|c: char| c.is_ascii_digit());
        if !direct && agent.is_empty() && !version { return Some(sh); }
        let cwd = std::path::Path::new(cwd);
        if !cwd.starts_with(wt) && !std::fs::canonicalize(wt).is_ok_and(|w| cwd.canonicalize().is_ok_and(|d| d.starts_with(w))) {
            return Some(sh);
        }
        let Some(group) = pid.parse().ok().and_then(foreground) else { return Some(sh) };
        let adopted_here = adopted.strip_prefix("group:").and_then(|g| g.parse().ok()) == Some(group)
            || (adopted == "1" && (cmd == agent || (agent == "claude" && cmd.starts_with(|c: char| c.is_ascii_digit()))));
        if !direct && !adopted_here {
            if !version { return Some(sh); }
            let Some(id) = mallee_threads::thread::session(&group.to_string(), "claude") else { return Some(sh) };
            sh.session = id;
            sh.agent = "claude".into();
            sh.group = group;
            return Some(sh);
        }
        sh.group = group;
        sh.agent = if direct { cmd } else { agent }.into();
        if sh.agent == agent && (adopted_here || adopted.is_empty()) {
            sh.session = session.into();
            sh.state = state.into();
        }
        if sh.agent == "codex" {
            let (name, status) = codex_title(title);
            sh.title = name.into();
            if !status.is_empty() && (status == "asks" || sh.state.is_empty()) { sh.state = status.into(); }
        } else if sh.session.is_empty() {
            sh.session = mallee_threads::thread::session(&group.to_string(), &sh.agent).unwrap_or_default();
        }
        Some(sh)
    }

    pub fn same_process(&self, other: &Self) -> bool {
        self.group != 0 && self.group == other.group && self.pane == other.pane && self.name == other.name
            && self.agent == other.agent && self.wt == other.wt
    }

    /// Codex with a shared app server may have no in-pane hook. Only accept an exact, unique
    /// title in this checkout. Never use the most recent file as a substitute for identity.
    pub fn thread<'a>(&self, threads: impl Iterator<Item = &'a Conversation>) -> Option<&'a Conversation> {
        let mut matched = threads.filter(|c| c.cwd == self.wt && c.agent == self.agent && if self.session.is_empty() {
            self.agent == "codex" && !self.title.is_empty() && c.asked == self.title
        } else { c.id == self.session });
        let first = matched.next()?;
        matched.next().is_none().then_some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_agent_that_was_taken_in_is_ended_and_what_it_started() {
        let day = "Wed Dec 23 13:00:00 2026";
        let table = |rows: &[&str]| rows.iter().filter_map(|r| { let (n, runs) = r.split_once(" | ").unwrap(); Process::read(&format!("{n} {day} {runs}")) }).collect::<Vec<_>>();
        let of = |all: &[Process], agent: &str, taken| its(all, 10, agent, taken).map(|its| its.iter().map(|p| p.pid).collect::<Vec<_>>());
        // a script of the person's started it, and runs something else beside
        let all = table(&["1 0 1 -1 Ss | init", "10 1 10 20 Ss | -zsh", "11 10 11 20 S | npm run dev", "20 10 20 20 S+ | bash ./work.sh", "21 20 20 20 S+ | claude --resume",
            "22 21 22 20 S | zsh -c npm test", "23 22 22 20 S | node /shop/test.js", "24 20 20 20 S+ | tee log", "25 21 20 20 Z+ | claude"]);
        assert_eq!(of(&all, "claude", Some(20)), Some(vec![21, 22, 23]));
        assert_eq!(all[4].began, day);
        // another one is there than was taken in; nothing says which was taken in
        assert_eq!((of(&all, "claude", Some(11)), of(&all, "claude", None), of(&all, "codex", Some(20))), (None, None, None));
        // it is gone, or gone and begun again in the same shell, in front or laid aside: that one runs
        assert_eq!((of(&all, "codex", Some(99)), of(&all, "claude", Some(99))), (Some(vec![]), None));
        assert_eq!(of(&table(&["10 1 10 10 Ss+ | -zsh", "30 10 30 10 T | node /usr/bin/codex"]), "codex", Some(20)), None);
        // it ended and left a program it had started, while the shell runs another; and what it isn't sure of: that program is in
        // front, a script that began the agent goes on, or another one was begun there
        let gone = |shell: &str, more: &str| of(&table(&[shell, "22 1 20 20 S | node /shop/server.js", more]), "claude", Some(20));
        assert_eq!(gone("10 1 10 30 Ss | -bash", "30 10 30 30 S+ | sleep 985"), Some(vec![]));
        assert_eq!((gone("10 1 10 20 Ss | -bash", "31 1 31 -1 S | cat"), gone("10 1 10 30 Ss | -bash", "20 10 20 30 T | bash ./work.sh"), gone("10 1 10 30 Ss | -bash", "30 10 30 30 S+ | claude")), (None, None, None));
        // claude by its version, and another program that begins with a digit
        let named = |runs: &str| of(&table(&["10 1 10 20 Ss | -zsh", &format!("20 10 20 20 S+ | {runs}")]), "claude", Some(20));
        assert_eq!((named("/opt/claude/2.1.7 --resume"), named("7z x shop.7z")), (Some(vec![20]), None));
        // laid aside with ctrl+z: the shell is in front
        let aside = table(&["10 1 10 10 Ss+ | -zsh", "20 10 20 10 T | claude"]);
        assert_eq!(of(&aside, "claude", Some(20)), None);
        // node's codex is a program and the one it starts; a pane can be the agent's own
        let codex = table(&["10 1 10 10 Ss+ | node --no-warnings /usr/bin/codex", "12 10 10 10 S+ | /usr/lib/codex/codex"]);
        assert_eq!(of(&codex, "codex", None), Some(vec![10, 12]));
        // on another machine, or two of them in one job
        let far = table(&["10 1 10 20 Ss | -zsh", "20 10 20 20 S+ | ssh box claude"]);
        let two = table(&["10 1 10 20 Ss | -zsh", "20 10 20 20 S+ | claude -p a", "21 10 20 20 S+ | claude -p b"]);
        assert_eq!((of(&far, "claude", Some(20)), of(&two, "claude", Some(20))), (None, None));
    }

    #[test]
    fn a_job_or_shell_tab_is_never_adopted_as_a_thread() {
        let row = |name: &str| format!("{name}\t/demo\t%1\t1\tclaude\t\t\t\t\t0\t/demo\t");
        assert!(Shell::parse(&row("mallee-demo-1")).is_some());
        assert!(Shell::parse(&row("mallee-shell-0a1b2c-42-1-1")).is_none());
        assert!(Shell::parse(&row("mallee-job-0a1b2c-web")).is_none());
    }

    #[test]
    fn codex_in_two_panes_is_matched_by_id_or_one_unambiguous_name() {
        let (name, busy) = codex_title("⠋ Test changes end to end | demo.west");
        assert_eq!(busy, "busy");
        assert_eq!(codex_title("[ ! ] Action Required | Test changes end to end | demo.west"), (name, "asks"));
        assert_eq!(codex_title("[ . ] Action Required | Test changes end to end | demo.west"), (name, "asks"));
        assert_eq!(codex_title("Test changes end to end | demo.west"), (name, ""));
        let mut sh = Shell { agent: "codex".into(), wt: "/demo".into(), title: name.into(), ..Default::default() };
        let first = Conversation { id: "one".into(), agent: "codex", cwd: "/demo".into(), asked: name.into(), ..Default::default() };
        let mut second = first.clone();
        second.cwd = "/elsewhere".into();
        second.id = "two".into();
        assert_eq!(sh.thread([&first, &second].into_iter()).unwrap().id, "one");
        second.cwd = first.cwd.clone();
        assert!(sh.thread([&first, &second].into_iter()).is_none());
        sh.session = "two".into();
        assert_eq!(sh.thread([&first, &second].into_iter()).unwrap().id, "two");
        assert!(sh.thread([&first].into_iter()).is_none());
    }
}
