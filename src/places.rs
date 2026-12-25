//! What mallee knows of the worktrees here and on other machines: who waits on you, who works, what
//! finished unread, each worktree and the agents' windows in it.

use serde::{Deserialize, Serialize};

/// How a local checkout names its machine, on a Mac too.
pub fn this_host() -> &'static str { "this computer" }

/// This machine's own name, for a list read on another device: there "this computer" would be the wrong one.
pub fn host_name() -> Option<String> {
    let out = std::process::Command::new("hostname").arg("-s").stdin(std::process::Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|name| !name.is_empty())
}

/// Who waits on you, who works, what finished unread, on every machine .
#[derive(Deserialize, Default, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Standing {
    pub waiting: Vec<Signal>,
    pub working: Vec<Signal>,
    pub done_unread: Vec<Signal>,
    pub machines: Vec<Machine>,
}

#[derive(Deserialize, Default, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Signal {
    pub repository: String,
    /// the repository's folder
    pub root: String,
    pub worktree: String,
    pub machine: String,
    pub agent: String,
    pub kind: String,
    pub line: String,
    pub since: String,
}

#[derive(Deserialize, Serialize, Default, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Machine {
    pub name: String,
    pub ssh: String,
    /// None when no SSH result exists (for example, the checkout failed local validation).
    pub answers: Option<bool>,
    pub detail: String,
    pub worktrees: Vec<Worktree>,
    /// When it last said its worktrees (seconds since 1970): kept while it is away.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<u64>,
    /// Round-trip time in milliseconds from the last probe that answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
}

/// A worktree.
#[derive(Deserialize, Serialize, Default, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Worktree {
    /// Display only. Remote actions still use the checkout's original name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub name: String,
    pub path: String,
    pub branch: String,
    pub main: bool,
    pub dirty: bool,
    pub session: bool,
    pub machine: String,
    pub unreachable: bool,
    pub added: u64,
    pub deleted: u64,
    /// files changed and not committed, and commits on its base
    pub changed: u64,
    pub ahead: u64,
    pub windows: Vec<Window>,
}

#[derive(Deserialize, Serialize, Default, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Window {
    pub index: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pane: String,
    /// Parent pane on this machine, even when the sub has its own checkout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// A locally owned pane may run its agent over SSH.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub machine: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inbox: Option<crate::session::InboxPreview>,
    pub name: String,
    pub kind: String,
    pub agent: String,
    pub working: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
}

impl Window {
    pub fn label(&self) -> String {
        if self.machine.is_empty() { self.name.clone() } else { format!("{} @{}", self.name, self.machine) }
    }
}

/// How a machine is shown to the person: "this computer", otherwise the machine's mallee name.
pub fn host_label(machine: &str) -> String {
    if machine.is_empty() || machine == mallee_machines::LOCAL {
        this_host().into()
    } else {
        machine.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_label_names_this_machine_and_keeps_remote_names() {
        assert_eq!(host_label(""), "this computer");
        assert_eq!(host_label(mallee_machines::LOCAL), "this computer");
        assert_eq!(host_label("box"), "box");
        assert_eq!(host_label("fedora"), "fedora");
    }
}

/// Sidebar state shared by local and remote windows.
pub fn window_state(win: &Window, hook: Option<crate::sub::State>) -> &'static str {
    use crate::sub;
    match hook {
        Some(sub::State::Waiting) => "asks",
        Some(sub::State::Failed) => "failed",
        Some(sub::State::Working) => "working",
        _ if win.failed => "failed",
        _ if win.working => "working",
        _ => "rest",
    }
}
