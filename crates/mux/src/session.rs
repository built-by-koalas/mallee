//! A session's windows told apart: what each pane is for (its kind, as mallee marks it), what an agent
//! in it says it is doing (the title it gives its pane), whether it is at work now, and how long it
//! has been quiet. A session is a worktree's (tmux's session, Herdr's space), a window one of its
//! tabs, a pane a terminal in it.

use std::time::{Duration, SystemTime};

/// What a pane is for, kept on it as tmux's pane option @mallee_kind (Herdr's label mallee.kind), so
/// tmux, mallee and the apps all read it the same; a pane started by hand has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Agent,
    Shell,
    Editor,
    Server,
    Tests,
    Logs,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Agent, Kind::Shell, Kind::Editor, Kind::Server, Kind::Tests, Kind::Logs];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Agent => "agent",
            Kind::Shell => "shell",
            Kind::Editor => "editor",
            Kind::Server => "server",
            Kind::Tests => "tests",
            Kind::Logs => "logs",
        }
    }
}

impl std::str::FromStr for Kind {
    type Err = String;
    fn from_str(s: &str) -> Result<Kind, String> {
        Kind::ALL.into_iter().find(|k| k.name() == s).ok_or_else(|| format!("no kind {s:?}: a pane is one of {}", Kind::ALL.map(Kind::name).join(", ")))
    }
}

/// What mallee knows of a pane it starts: its kind, and its label, the title shown for it
/// ("claude", "nvim · main.go", "api :8080"), "" when its command and folder say it as they go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct What {
    pub kind: Kind,
    pub label: String,
}

/// A pane of a session, as the multiplexer lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pane {
    /// its window's number: tmux's index, Herdr's tab from 1
    pub index: u64,
    /// its window's name
    pub window: String,
    pub pid: u32,
    /// what runs in it now
    pub command: String,
    /// when its window last printed anything
    pub activity: Option<SystemTime>,
    /// its window is the session's front one
    pub active: bool,
    /// tmux's %12, Herdr's t5f
    pub id: String,
    pub kind: Option<Kind>,
    /// the title mallee gave it, "" for none
    pub label: String,
    pub title: String,
}

/// A window of a session, told apart from the others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    pub index: u64,
    pub name: String,
    pub command: String,
    pub pid: u32,
    /// how long since it last printed anything
    pub quiet: Duration,
    pub active: bool,
    /// what its first pane is for, as mallee marked it
    pub kind: Option<Kind>,
    /// what an agent in it says it is doing, from its pane's title; "" for anything else
    pub agent: String,
    /// the agent in it is at work now, as the spinner before its title says
    pub working: bool,
    /// the app it runs, as `app` named it; "" when none does
    pub app: String,
    /// how many panes the window is split into
    pub panes: usize,
}

/// A session's windows, from its panes (the first pane of each says it). `app` names the app a
/// pane runs from its command and title, and says whether only its title told (as a manifest
/// does); `|_, _| None` names none.
pub fn windows_with(panes: &[Pane], app: impl Fn(&str, &str) -> Option<(String, bool)>) -> Vec<Window> {
    let host = crate::at::command(&std::process::Command::new("hostname")).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let mut windows: Vec<Window> = vec![];
    for pane in panes {
        if let Some(w) = windows.iter_mut().find(|w| w.index == pane.index) {
            w.panes += 1;
            continue;
        }
        let (mut name, mut command) = (pane.window.clone(), pane.command.clone());
        if version(&command) {
            // a binary named for its version is the agent mallee marked the pane for; unmarked,
            // claude's: its installer names it so, and tmux calls the window 2.1.316
            command = if pane.kind == Some(Kind::Agent) && !pane.label.is_empty() { pane.label.clone() } else { "claude".into() };
            if version(&name) {
                name = command.clone();
            }
        }
        // pi runs as node, and says who it is in its pane's title: "π - <folder>"
        if pi_title(&command, &pane.title) {
            if name == command {
                name = "pi".into();
            }
            command = "pi".into();
        }
        let app = match app(&command, &pane.title) {
            Some((a, true)) => {
                if name == command {
                    name = a.clone();
                }
                command = a.clone();
                a
            }
            Some((a, false)) => a,
            None => String::new(),
        };
        let mut agent = agent_title(&pane.title);
        if command == "claude" && agent.is_empty() && !host_title(pane.title.trim(), &host) {
            agent = pane.title.trim().to_string(); // claude does not always mark it
        }
        if agent == "Claude Code" {
            agent.clear(); // its name until it has something to say
        }
        let quiet = pane.activity.and_then(|a| a.elapsed().ok()).unwrap_or_default();
        windows.push(Window { index: pane.index, name, command, pid: pane.pid, quiet, active: pane.active, kind: pane.kind, working: !agent.is_empty() && spinning(&pane.title), agent, app, panes: 1 });
    }
    windows
}

/// `^[0-9]+(\.[0-9]+)+$`: a binary named for its version.
fn version(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() > 1 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether a pane's title is only the machine's name, as tmux titles a pane no program has.
fn host_title(title: &str, host: &str) -> bool {
    let name = title.split('.').next().unwrap_or_default();
    let short = host.split('.').next().unwrap_or_default();
    !short.is_empty() && name.eq_ignore_ascii_case(short) && !title.contains([' ', '\t'])
}

/// Whether a pane running `command` under `title` is pi: node (or bun), its title "π - <folder>"
/// or "pi - <folder>".
fn pi_title(command: &str, title: &str) -> bool {
    let title = title.trim();
    (command == "node" || command == "bun") && (title.starts_with('π') || title.starts_with("pi - "))
}

/// Whether a title begins with the braille spinner an agent puts before it while it works.
pub fn spinning(title: &str) -> bool {
    title.chars().next().is_some_and(|c| ('\u{2800}'..='\u{28FF}').contains(&c))
}

/// What claude says it is doing in its pane's title ("✳ Fix the retry loop" idle, a braille
/// spinner before it at work), without the mark; "" for any other title.
pub fn agent_title(title: &str) -> String {
    let mut chars = title.chars();
    match chars.next() {
        Some(c) if c == '✳' || spinning(title) => chars.as_str().trim().to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_works_only_while_its_title_spins() {
        assert!(spinning("⠋ Fix the retry loop") && !spinning("✳ Fix the retry loop") && !spinning("") && !spinning("shop"));
        assert_eq!(agent_title("✳ Fix the retry loop"), "Fix the retry loop");
        assert_eq!(agent_title("⠋ Fix it"), "Fix it");
        assert_eq!(agent_title("~/src/shop"), "");
    }

    #[test]
    fn a_node_pane_titled_pi_is_pi() {
        for (command, title, want) in [("node", "π - shop", true), ("node", "pi - shop:🚧", true), ("node", "pipeline - shop", false), ("bun", " π - shop", true), ("node", "shop", false), ("zsh", "π - shop", false), ("claude", "π - shop", false)] {
            assert_eq!(pi_title(command, title), want, "{command} {title}");
        }
    }

    #[test]
    fn windows_are_told_apart() {
        let p = |index, window: &str, command: &str, title: &str| Pane { index, window: window.into(), command: command.into(), title: title.into(), ..Default::default() };
        let mut codex = p(3, "2.1.316", "2.1.316", "x");
        codex.kind = Some(Kind::Agent);
        codex.label = "codex".into();
        let panes = [p(1, "shell", "zsh", "box.lan"), p(1, "shell", "nvim", ""), p(2, "2.1.316", "2.1.316", "⠋ Fix the retry"), codex, p(4, "node", "node", "π - shop"), p(5, "python", "python", "serve :8080"), p(6, "x", "2.1.9", "Claude Code")];
        let w = windows_with(&panes, |c, t| match (c, t) {
            ("python", t) if t.starts_with("serve") => Some(("api".into(), true)),
            _ => None,
        });
        let said: Vec<(&str, &str, &str, bool, usize)> = w.iter().map(|w| (w.name.as_str(), w.command.as_str(), w.agent.as_str(), w.working, w.panes)).collect();
        assert_eq!(said, [("shell", "zsh", "", false, 2), ("claude", "claude", "Fix the retry", true, 1), ("codex", "codex", "", false, 1), ("pi", "pi", "", false, 1), ("api", "api", "", false, 1), ("x", "claude", "", false, 1)]);
        assert_eq!(w[4].app, "api");
        assert!(host_title("box.lan", "Box.local") && !host_title("box lan", "box") && !host_title("box", ""));
        assert!(version("2.1.316") && !version("2") && !version("2.") && !version("v2.1"));
        assert_eq!("tests".parse::<Kind>(), Ok(Kind::Tests));
        assert!("bot".parse::<Kind>().is_err());
    }
}
