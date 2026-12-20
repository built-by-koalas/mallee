//! A phone can follow the koala on the desktop without replacing the desktop's follower.
use crate::{agents, mux};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

pub(crate) fn identity(pane: &str) -> String {
    let id = mux::tagged(pane, "session");
    if id.is_empty() { mux::tagged(pane, "conv") } else { id }
}

/// The UI and the agents are on different tmux servers. Match the follower to its
/// actual UI pane. Session activity records input; window activity includes redraws.
pub(crate) fn desktops() -> HashMap<String, (bool, u64)> {
    let mut found = HashMap::new();
    if mux::under() != mallee_mux::Mux::Tmux { return found; }
    let socket = PathBuf::from(mallee_mux::tmux::socket());
    let Some(parent) = socket.parent() else { return found };
    let dir = if let Some(tmp) = std::env::var_os("TMUX_TMPDIR").filter(|v| !v.is_empty()) {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = socket.metadata() else { return found };
        PathBuf::from(tmp).join(format!("tmux-{}", meta.uid()))
    } else {
        parent.to_owned()
    };
    let Ok(files) = std::fs::read_dir(dir) else { return found };
    for entry in files.flatten().filter(|f| f.file_name().to_string_lossy().starts_with("mallee-ui-")) {
        use std::os::unix::fs::FileTypeExt;
        if !entry.file_type().is_ok_and(|t| t.is_socket()) { continue; }
        let Ok(output) = Command::new("tmux").arg("-S").arg(entry.path())
            .args(["list-panes", "-a", "-F", "#{pane_pid} #{pane_current_command} #{session_attached} #{window_active} #{pane_active} #{session_activity}"])
            .output() else { continue };
        for row in String::from_utf8_lossy(&output.stdout).lines() {
            if let [pid, "mallee", attached, window, pane, at] = row.split_whitespace().collect::<Vec<_>>()[..] {
                found.insert(pid.to_owned(), (attached != "0" && window == "1" && pane == "1", at.parse().unwrap_or(0)));
            }
        }
    }
    found
}

pub(crate) fn main_agent(p: &mux::Pane) -> bool {
    p.parent.is_empty() && p.terminal.is_none() && p.pid != 0 && agents::AGENTS.contains(&p.agent.as_str())
        && mux::alive(&p.id) && mux::tagged(&p.id, "started") == "1" && mux::tagged(&p.id, "agent") == p.agent
}

pub(crate) fn current<'a>(panes: &'a [mux::Pane], agent: Option<&str>) -> Option<&'a mux::Pane> {
    let visible = desktops();
    panes.iter().filter(|p| agent.is_none_or(|a| a == p.agent) && visible.contains_key(&p.follower) && main_agent(p))
        .max_by_key(|p| (visible[&p.follower], p.window))
}
