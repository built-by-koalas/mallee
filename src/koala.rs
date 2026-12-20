//! A phone can follow the koala on the desktop without replacing the desktop's follower.
use crate::{agents, mux, readers, session};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

fn reported(agent: &str, pid: u32, hook: String) -> Option<String> {
    if !hook.is_empty() { return Some(hook); }
    if matches!(agent, "claude" | "grok") { session::said_session(pid, agent) } else { None }
}

pub(crate) fn identity(pane: &str, agent: &str, pid: u32) -> String {
    reported(agent, pid, mux::tagged(pane, "session")).unwrap_or_else(|| mux::tagged(pane, "conv"))
}

fn other_owns(panes: &[mux::Pane], t: &session::Target, id: &str) -> bool {
    panes.iter().any(|p| p.id != t.pane && p.agent == t.agent && (p.conv == id || p.agent_session == id))
}

/// Without a session hook a cached follower tag can outlive /new in Terminal. An
/// unclaimed newer conversation in the agent directory makes the destination ambiguous.
pub(crate) fn matches(t: &session::Target, pid: u32) -> bool {
    if let Some(id) = reported(&t.agent, pid, mux::tagged(&t.pane, "session")) { return id == t.address(); }
    let cached = mux::tagged(&t.pane, "conv");
    if cached != t.address() { return false; }
    if cached.is_empty() { return true; }
    let Ok(dir) = crate::config_file("agent").canonicalize() else { return false };
    let root = dir.to_string_lossy().into_owned();
    let threads = readers::list(&t.agent, std::slice::from_ref(&root));
    let Some(current) = threads.iter().find(|c| c.id == cached) else { return false };
    let panes = mux::panes(&root);
    if threads.iter().any(|c| c.id != cached && c.active >= current.active && !other_owns(&panes, t, &c.id)) { return false; }
    // A hookless /new can replace the editor before there is a second file.
    visible_exchange(&t.agent, &mux::capture(&t.pane), &readers::read_end(current, 32 * 1024))
}

fn visible_exchange(agent: &str, screen: &str, turns: &[readers::Turn]) -> bool {
    let Some(asked) = turns.iter().rposition(|t| t.kind == "asked") else { return false };
    let answer = turns[asked + 1..].iter().find(|t| t.kind == "said");
    let lines: Vec<_> = screen.lines().collect();
    let end = crate::tmux::editor(agent, &lines).map_or(lines.len(), |r| r.start.saturating_sub(1));
    // Compare complete rows above the editor. A welcome banner or the pasted draft
    // is not a sent message. Pi can draw the user's row without a prompt marker.
    fn first(text: &str) -> &str { text.lines().map(str::trim).find(|s| !s.is_empty()).unwrap_or("") }
    let question = first(&turns[asked].text);
    if question.is_empty() { return false; }
    let reply = answer.map(|t| first(&t.text));
    let (mut seen, mut matched) = (false, false);
    for line in lines[..end].iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        if matches!(line.split_whitespace().next(), Some("/new" | "/clear" | "/reset" | "/resume" | "/fork" | "/session")) {
            (seen, matched) = (false, false);
            continue;
        }
        if seen && reply == Some(line.trim_start_matches(['⏺', '•', '●']).trim()) { matched = true; }
        if let Some(text) = line.strip_prefix(['❯', '›', '>', '┃']) {
            seen = text.trim() == question;
            matched = seen && reply.is_none();
        } else if line == question { seen = true; }
    }
    matched
}

#[test]
fn a_banner_or_draft_does_not_identify_a_conversation_without_hooks() {
    let turn = |kind: &str, text: &str| readers::Turn { kind: kind.into(), text: text.into(), ..Default::default() };
    let history = [turn("asked", "New session"), turn("said", "Hello!")];
    let visible = |screen| visible_exchange("pi", screen, &history);
    assert!(visible("> New session\nHello!\n────────\n \n────────"));
    assert!(!visible("New session\n────────\n \n────────"));
    assert!(!visible("New session\n────────\nHello!\n────────"));
    assert!(!visible("> New session\nHello!\n> /new\n────────\n \n────────"));
    assert!(!visible("> New session\nHello!\n/new\n────────\n \n────────"));
    assert!(!visible("> New session\nHello!\n/resume other\n────────\n \n────────"));
    assert!(visible("/new\n> New session\nHello!\n────────\n \n────────"));
    assert!(!visible_exchange("pi", "New session\n────────\n \n────────", &history[..1]));
}

fn fingerprint(text: &str) -> String {
    use sha2::{Digest, Sha256};
    crate::hex(&Sha256::digest(text.trim()))
}

/// Only a deliberate first send can authorize discovery without a session ID. Keep
/// its timestamp and digest on the pane across Back and reconnect, never its contents.
pub(crate) fn first_send(t: &session::Target, root: &str, words: &str) -> Result<(), String> {
    let hash = fingerprint(words);
    let marker = format!("{}:{hash}", session::now());
    mux::tag(&t.pane, "phone_first", &marker);
    // Publish before looking. Two phones on different panes must not both send
    // identical first prompts while the agent has yet to identify either thread.
    if mux::tagged(&t.pane, "phone_first") != marker || mux::panes(root).iter().any(|p|
        p.id != t.pane && p.agent == t.agent && p.agent_session.is_empty() && p.conv.is_empty()
            && mux::tagged(&p.id, "phone_first").split_once(':').is_some_and(|(_, h)| h == hash)) {
        mux::untag(&t.pane, "phone_first");
        return Err("Choose a distinct first message or wait for the other koala to open.".into());
    }
    Ok(())
}

pub(crate) fn first_thread(t: &session::Target, root: &str) -> Option<readers::Conversation> {
    let marker = mux::tagged(&t.pane, "phone_first");
    let (sent, hash) = marker.split_once(':')?;
    let sent = sent.parse::<i64>().ok()?;
    let panes = mux::panes(root);
    let screen = mux::capture(&t.pane);
    let mut candidates = readers::list(&t.agent, &[root.to_owned()]).into_iter().filter(|c| {
        if c.active < sent - 1 || readers::thread::begun(c) < sent - 1 || other_owns(&panes, t, &c.id) { return false; }
        // An exited sibling can leave the only matching request. Wait for evidence
        // from the agent in this pane before streaming any of that transcript.
        let turns = readers::read(c);
        turns.iter().find(|turn| turn.kind == "asked").is_some_and(|turn| fingerprint(&turn.text) == hash)
            && turns.iter().any(|turn| turn.kind == "said") && visible_exchange(&t.agent, &screen, &turns)
    });
    let c = candidates.next()?;
    if candidates.next().is_some() { return None; }
    let _input = mux::input(&t.pane).ok()?;
    if mux::tagged(&t.pane, "phone_first") != marker || t.check_input().is_err() { return None; }
    // A sibling without a hook or a distinct first message could have written this file first.
    let panes = mux::panes(root);
    if !panes.iter().any(|p| p.id == t.pane) || other_owns(&panes, t, &c.id) { return None; }
    if panes.iter().any(|p| p.id != t.pane && p.agent == t.agent
        && p.conv.is_empty() && p.agent_session.is_empty() && mux::alive(&p.id)
        && mux::tagged(&p.id, "phone_first").split_once(':').is_none_or(|(_, h)| h == hash)) { return None; }
    mux::tag(&t.pane, "conv", &c.id);
    mux::untag(&t.pane, "phone_first");
    Some(c)
}

// Legacy clients publish a follower instead of holding a phone lease. Serialize that claim
// with a sessions client acquiring the lease and checking for a non-desktop follower.
pub(crate) fn claim(pane: &str, project: Option<&std::path::Path>, phone: bool) -> Result<bool, String> {
    let _lease = if phone {
        let Some(lock) = mux::pane_lock(pane, "phone")? else { return Ok(false) };
        Some(lock)
    } else { None };
    mux::claim(pane, project)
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
    use std::os::unix::fs::FileTypeExt;
    let sockets: Vec<_> = files.flatten().filter(|f| f.file_name().to_string_lossy().starts_with("mallee-ui-")
        && f.file_type().is_ok_and(|t| t.is_socket())).collect();
    // Separate UI servers, including sockets left by earlier desktops, can be numerous.
    for group in sockets.chunks(4) {
        use std::process::Stdio;
        let scans: Vec<_> = group.iter().filter_map(|entry| Command::new("tmux").arg("-S").arg(entry.path())
            .args(["list-panes", "-a", "-F", "#{pane_pid} #{pane_current_command} #{session_attached} #{window_active} #{pane_active} #{session_activity}"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()).collect();
        for scan in scans {
            let Ok(output) = scan.wait_with_output() else { continue };
            for row in String::from_utf8_lossy(&output.stdout).lines() {
                if let [pid, "mallee", attached, window, pane, at] = row.split_whitespace().collect::<Vec<_>>()[..] {
                    found.insert(pid.to_owned(), (attached != "0" && window == "1" && pane == "1", at.parse().unwrap_or(0)));
                }
            }
        }
    }
    found
}

pub(crate) fn main_agent(p: &mux::Pane) -> bool {
    p.managed && p.parent.is_empty() && p.pid != 0 && agents::AGENTS.contains(&p.agent.as_str())
        && mux::alive(&p.id)
}

pub(crate) fn current<'a>(panes: &'a [mux::Pane], agent: Option<&str>) -> Option<&'a mux::Pane> {
    if !panes.iter().any(|p| !p.follower.is_empty() && p.parent.is_empty()) { return None; }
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
        let conv = reported(&p.agent, p.pid, p.agent_session.clone()).unwrap_or_else(|| p.conv.clone());
        Self { pane: p.id.clone(), pid: p.pid, agent: p.agent.clone(), conv }
    }

    pub fn selected(s: &session::Session) -> Option<Self> {
        let t = s.target();
        if t.pane.is_empty() { return None; }
        let conv = t.address().to_owned();
        Some(Self { pane: t.pane, pid: t.observing?.0, agent: t.agent, conv })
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
        let mut model = p.model.clone();
        let (mut title, mut last) = (String::new(), String::new());
        if !target.conv.is_empty() && let Some(mut c) = readers::find(Some(&p.agent), &[root.to_owned()], &target.conv) {
            if c.agent == "claude" { readers::claude::refresh(&mut c); }
            let request = c.asked.trim().trim_start_matches("/goal ").trim();
            if !request.starts_with('/') && !crate::handoff::is_handoff(request) { title = short(request); }
            last = short(&c.said);
            if !c.model.is_empty() { model = c.model; }
        }
        let waiting = detail.sign_in || detail.asks.is_some() || p.state == "asks";
        let doing = if detail.sign_in { "Sign in on the machine" }
            else if let Some(a) = &detail.asks { &a.text }
            else if !detail.doing.is_empty() { &detail.doing }
            else if !detail.said.is_empty() { &detail.said }
            else { &last };
        rows.push(json!({"target": target, "model": model, "effort": p.effort,
            "title": title, "doing": short(doing), "busy": detail.working || p.state == "busy",
            "waiting": waiting, "current": current.is_some_and(|c| c.id == p.id)}));
    }
    json!({"event": "koalas", "koalas": rows})
}
