//! A phone can follow the koala on the desktop without replacing the desktop's follower.
use crate::{agents, mux, readers, session};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

fn reported(agent: &str, pid: u32, hook: String) -> Option<String> {
    if !hook.is_empty() { return Some(hook); }
    if matches!(agent, "claude" | "grok" | "agy") { session::said_session(pid, agent) } else { None }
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
    // a sub with no screen has nothing to draw a conversation on: its stream is its own
    if cached.is_empty() || t.opened.as_ref().is_some_and(|p| !p.stream.is_empty()) { return true; }
    let root = if t.folder.is_empty() {
        let Ok(dir) = crate::config_file("agent").canonicalize() else { return false };
        dir.to_string_lossy().into_owned()
    } else { t.folder.clone() };
    let threads = readers::list(&t.agent, std::slice::from_ref(&root));
    let Some(current) = threads.iter().find(|c| c.id == cached) else { return false };
    let panes = mux::panes(&root);
    let screen = crate::tmux::screen(&t.pane, &t.agent);
    let shows = |c| visible_exchange(&t.agent, &screen, &readers::read_end(c, 32 * 1024));
    // opencode's screen holds one conversation alone: another is this pane's only if it is the one drawn there
    let others = threads.iter().filter(|c| c.id != cached && c.active >= current.active && !other_owns(&panes, t, &c.id));
    if others.into_iter().any(|c| t.agent != "opencode" || shows(c)) { return false; }
    // A hookless /new can replace the editor before there is a second file.
    shows(current)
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
    let whole = |text: &str| text.split_whitespace().collect::<String>();
    let (question, reply) = (whole(question), reply.map(whole));
    // How many of these rows draw the line, a long one being wrapped.
    fn drawn(rows: &[&str], line: &str, bullets: &[char]) -> Option<usize> {
        let mut so_far = String::new();
        for (i, row) in rows.iter().enumerate() {
            so_far.extend(if i == 0 { row.trim_start_matches(bullets) } else { row }.split_whitespace());
            if !line.is_empty() && so_far == line { return Some(i + 1); }
            if !line.starts_with(&so_far) { return None; }
        }
        None
    }
    let opencode = agent == "opencode";
    // it draws a sidebar right of the conversation, which is as wide as its box's foot
    // ponytail: counted in characters; double-width ones beside a sidebar keep some of it, and are refused
    let foot = lines.iter().rfind(|l| opencode && l.trim_start().starts_with("╹▀▀")).map_or(usize::MAX, |l| l.trim_end().chars().count());
    let lines: Vec<&str> = lines[..end].iter().map(|l| l.char_indices().nth(foot).map_or(*l, |(at, _)| &l[..at]).trim()).collect();
    let (mut seen, mut matched, mut i) = (false, false, 0);
    while i < lines.len() {
        // rows that belong together: up to an empty one, or all of a box's
        let boxed = lines[i].starts_with('┃');
        let len = lines[i..].iter().take_while(|l| if boxed { l.starts_with('┃') } else { !l.is_empty() }).count();
        let marked = lines[i].starts_with(['❯', '›', '>', '┃']);
        let rows: Vec<&str> = lines[i..i + len].iter().enumerate()
            .map(|(n, l)| if boxed || n == 0 { l.trim_start_matches(['❯', '›', '>', '┃']).trim() } else { l }).collect();
        if len == 0 { i += 1; continue; }
        if matches!(rows.iter().find_map(|r| r.split_whitespace().next()), Some("/new" | "/clear" | "/reset" | "/resume" | "/fork" | "/session")) {
            (seen, matched) = (false, false);
            i += if boxed { len } else { 1 };
        } else if marked {
            let asked = drawn(&rows, &question, &[]);
            // opencode's screen holds one conversation alone, and what a tool printed stands in a box as well
            if asked.is_some() || !opencode { (seen, matched) = (asked.is_some(), asked.is_some() && reply.is_none()); }
            i += if boxed { len } else { asked.unwrap_or(1) };
        } else if seen && let Some(n) = reply.as_ref().and_then(|r| drawn(&rows, r, &['⏺', '•', '●'])) {
            matched = true;
            i += n;
        } else if let Some(n) = drawn(&rows, &question, &[]) {
            seen = true;
            i += n;
        } else { i += 1; }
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

#[test]
fn a_long_message_and_opencodes_box_identify_their_conversation() {
    let turn = |kind: &str, text: &str| readers::Turn { kind: kind.into(), text: text.into(), ..Default::default() };
    let words = "This is a check of a phone app. Never edit files and never run git. Reply with just the word READY and use no tool.";
    let history = [turn("asked", words), turn("said", "READY")];
    let other = [turn("asked", "Phone app check"), turn("said", "READY")];
    // opencode 2.5 itself, with its tabs and its sidebar
    let real = include_str!("testdata/opencode-reply.screen");
    assert!(visible_exchange("opencode", real, &history));
    assert!(!visible_exchange("opencode", real, &other), "its title is no message");
    assert!(!visible_exchange("opencode", real, &[turn("asked", words), turn("said", "NOT READY")]));
    let open = |above: &str, draft: &str| format!("{above}\n\n  ┃\n  ┃  {draft}\n  ┃\n  ┃  Build · Kimi\n  ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀\n");
    let asked = "  ┃\n  ┃  This is a check of a phone app. Never edit files and\n  ┃  never run git. Reply with just the word READY and use no\n  ┃  tool.\n  ┃\n";
    let seen = |above: &str, draft: &str| visible_exchange("opencode", &open(above, draft), &history);
    assert!(seen(&format!("{asked}\n     READY"), ""));
    assert!(seen(&format!("{asked}\n  ┃  # Lists files\n  ┃  $ ls\n\n     READY\n\n  ┃  $ pwd"), ""), "a tool's box is no message");
    assert!(!seen(asked, ""), "its reply is not there");
    assert!(!seen("     READY", words), "a draft");
    assert!(!seen(&format!("{asked}\n     READY\n\n  ┃  /new"), ""));
    assert!(!seen("  ┃  Something else\n\n     READY", ""));
    assert!(!visible_exchange("opencode", &open("  ┃  hi\n  ┃  READY", ""), &[turn("asked", "hi"), turn("said", "READY")]), "of the message itself");
    // the others wrap it with no mark on the rows after the first
    let visible = |screen: &str| visible_exchange("pi", &format!("{screen}\n────────\n \n────────"), &history);
    let wrapped = "This is a check of a phone app. Never edit files and\n  never run git. Reply with just the word READY and use no\n  tool.";
    assert!(visible(&format!("> {wrapped}\nREADY")) && visible(&format!(" {wrapped}\n\n READY")));
    assert!(!visible(&format!("> {wrapped}")) && !visible(&format!("> {wrapped}\nREADY\n> /new")) && !visible(&format!("> {wrapped}\nREADY\n> Next")));
    assert!(!visible("> This is a check of a phone app. Never edit files and\nREADY"), "a part of it");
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

/// The first line of what was said, cut for a row.
pub(crate) fn short(s: &str) -> String {
    s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(180).collect()
}

/// What a koala's thread is called by what it was first asked: never a command or a handoff.
pub(crate) fn title(asked: &str) -> String {
    let request = asked.trim().trim_start_matches("/goal ").trim();
    if request.starts_with('/') || crate::handoff::is_handoff(request) { String::new() } else { short(request) }
}

/// Home is the agent directory's top-level panes only. Don't send the worktree inbox
/// or enumerate saved conversations, including those of subs in this same directory.
pub(crate) fn snapshot(root: &str) -> Value {
    let panes = mux::panes(root);
    let current = current(&panes, None);
    let mut rows = Vec::new();
    for p in panes.iter().filter(|p| main_agent(p)) {
        let target = Target::of(p);
        let detail = session::detail_of(&p.agent, &mux::capture(&p.id));
        let mut model = p.model.clone();
        let (mut title, mut last) = (String::new(), String::new());
        if !target.conv.is_empty() && let Some(mut c) = readers::find(Some(&p.agent), &[root.to_owned()], &target.conv) {
            if c.agent == "claude" { readers::claude::refresh(&mut c); }
            title = self::title(&c.asked);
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
