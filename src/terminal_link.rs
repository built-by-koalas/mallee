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
