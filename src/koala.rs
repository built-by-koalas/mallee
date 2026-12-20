//! A phone can follow the koala on the desktop without replacing the desktop's follower.
use crate::{agents, mux, readers, session};
use serde_json::{Value, json};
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
    panes.iter().filter(|p| agent.is_none_or(|a| a == p.agent) && visible.get(&p.follower).is_some_and(|(active, _)| *active) && main_agent(p))
        .max_by_key(|p| (visible[&p.follower].1, p.window))
}

/// A pane survives /resume and a tmux server can recycle a pane number.
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
pub(crate) struct Target {
    pub pane: String,
    pub pid: u32,
    pub agent: String,
    pub conv: String,
}

impl Target {
    pub fn of(p: &mux::Pane) -> Self {
        let id = if p.agent_session.is_empty() { &p.conv } else { &p.agent_session };
        Self { pane: p.id.clone(), pid: p.pid, agent: p.agent.clone(), conv: id.clone() }
    }

    pub fn selected(s: &session::Session) -> Option<Self> {
        let t = s.target();
        if t.pane.is_empty() { return None; }
        Some(Self { pane: t.pane, pid: t.observing?.0, agent: t.agent, conv: t.conversation })
    }
}

/// Home is the agent directory's top-level panes only. Don't send the worktree inbox
/// or enumerate saved conversations, including those of subs in this same directory.
pub(crate) fn snapshot(root: &str) -> Value {
    let panes = mux::panes(root);
    let current = current(&panes, None);
    let mut rows = Vec::new();
    let short = |s: &str| s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(180).collect::<String>();
    for p in panes.iter().filter(|p| main_agent(p)) {
        let target = Target::of(p);
        let detail = session::detail_of(&p.agent, &mux::capture(&p.id));
        let mut model = mux::tagged(&p.id, "model");
        let mut title = String::new();
        if !target.conv.is_empty() && let Some(c) = readers::find(Some(&p.agent), &[root.to_owned()], &target.conv) {
            if !c.model.is_empty() { model = c.model; }
            title = short(&c.asked);
        }
        let waiting = detail.sign_in || detail.asks.is_some() || p.state == "asks";
        let doing = if detail.sign_in { "Sign in on the machine" }
            else if let Some(a) = &detail.asks { &a.text }
            else if !detail.doing.is_empty() { &detail.doing }
            else { &detail.said };
        rows.push(json!({"target": target, "model": model, "effort": mux::tagged(&p.id, "effort"),
            "title": title, "doing": short(doing), "busy": detail.working || p.state == "busy",
            "waiting": waiting, "current": current.is_some_and(|c| c.id == p.id)}));
    }
    json!({"event": "koalas", "koalas": rows})
}
