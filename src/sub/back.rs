//! After a restart of the computer or of tmux, one offer: "These were working. Go on?". Whoever lists the agents notes
//! who is at work; nothing is started but by a person's yes to the list they were shown, and nothing is sent.
use super::close::{self, Closed};
use super::State;
use crate::{halt, mux, session, tmux};
use std::io::IsTerminal;

#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
struct Working {
    /// the tmux server they ran in, and its socket: once it doesn't answer there, they are lost
    server: String,
    agents: Vec<Closed>,
}

fn read(name: &str) -> Working { std::fs::read(session::config_file(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

fn write(name: &str, w: &Working) {
    let to = session::config_file(name);
    let new = to.with_extension("new");
    // (renamed into place: a crash leaves the one before)
    let _ = serde_json::to_vec(w).map_err(std::io::Error::from).and_then(|b| std::fs::write(&new, b)).and_then(|()| std::fs::rename(&new, &to));
}

fn lock() -> Option<std::fs::File> {
    let to = session::config_file("working.lock");
    std::fs::create_dir_all(to.parent()?).ok()?;
    let file = std::fs::File::options().write(true).create(true).truncate(false).open(to).ok()?;
    file.lock().ok()?;
    Some(file)
}

const SERVER: &str = "#{pid}.#{start_time}";

fn server() -> String { tmux::run(&["display-message", "-p", &format!("{SERVER} #{{socket_path}}")]).map(|s| s.trim().to_string()).unwrap_or_default() }

/// Whether it surely runs no more. Another socket's server may run on beside this one; a look that failed says nothing.
fn gone(server: &str) -> bool {
    let Some((id, socket)) = server.split_once(' ') else { return false };
    std::process::Command::new("tmux").args(["-S", socket, "display-message", "-p", SERVER]).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() != id)
}

fn add(to: &mut Vec<Closed>, more: Vec<Closed>) {
    for c in more { if !to.iter().any(|t| t.conv == c.conv) { to.push(c); } }
}

/// The agents at work or asking, and the leads they are under, as they are listed now. Off the screen's thread.
// ponytail: by the state its hooks or plugin say: agy and grok say none, and are not offered
pub fn note(panes: &[mux::Pane]) {
    if mux::under() != mallee_mux::Mux::Tmux { return; }
    let Some(_lock) = lock() else { return };
    let server = server();
    if server.is_empty() { return; }
    let mut before = read("working.json");
    if !before.server.is_empty() && before.server != server {
        // ponytail: of two servers at once, the first noted alone is kept
        if !gone(&before.server) { return; }
        let mut lost = read("lost.json");
        add(&mut lost.agents, std::mem::take(&mut before.agents));
        write("lost.json", &lost);
    }
    let here = |p: &&mux::Pane| p.alive != Some(false) && p.stream.is_empty() && p.machine.is_empty() && !p.conversation().is_empty() && !p.conversation().contains(['/', '.']);
    let at_work = |p: &&mux::Pane| matches!(State::word(&p.state), Some(State::Working | State::Waiting));
    let mut now: Vec<&mux::Pane> = panes.iter().filter(here).filter(at_work).collect();
    let mut i = 0;
    while i < now.len() {
        let lead = panes.iter().filter(here).find(|l| l.id == now[i].parent && !now.iter().any(|n| n.id == l.id));
        now.extend(lead);
        i += 1;
    }
    // (their labels are asked for only when who is at work has changed)
    let lead_of = |p: &mux::Pane| panes.iter().find(|l| l.id == p.parent).map_or("", |l| l.conversation()).to_string();
    let same = before.server == server && before.agents.len() == now.len()
        && now.iter().all(|p| before.agents.iter().any(|c| c.conv == p.conversation() && c.lead == lead_of(p)));
    if same { return; }
    let agents = now.iter().map(|p| {
        let worktree = super::tag(&p.id, "worktree");
        let cwd = if worktree.is_empty() { p.cwd.clone() } else { worktree };
        close::record(panes, p, &super::folder_of(p), p.conversation().to_string(), cwd)
    }).collect();
    write("working.json", &Working { server, agents });
}

/// One that was ended on purpose is not offered.
pub(super) fn forget(conv: &str) {
    if conv.is_empty() { return; }
    let Some(_lock) = lock() else { return };
    for name in ["working.json", "lost.json"] {
        let mut w = read(name);
        let had = w.agents.len();
        w.agents.retain(|c| c.conv != conv);
        if w.agents.len() != had { write(name, &w); }
    }
}

/// Those that were lost, leads first, given once: from here they are among the closed, for `mallee sub resume`.
pub(crate) fn take() -> Vec<Closed> {
    let Some(_lock) = lock() else { return vec![] };
    let mut all = read("lost.json").agents;
    let working = read("working.json");
    let stale = gone(&working.server);
    if stale { add(&mut all, working.agents); }
    all.retain(|c| close::keep(c).is_ok());
    let _ = std::fs::remove_file(session::config_file("lost.json"));
    if stale { let _ = std::fs::remove_file(session::config_file("working.json")); }
    let mut ordered: Vec<Closed> = vec![];
    while !all.is_empty() {
        let next = all.iter().position(|c| !all.iter().any(|l| l.conv == c.lead)).unwrap_or(0);
        ordered.push(all.remove(next));
    }
    ordered
}

/// Starts exactly those, by a person's yes; what became of each.
pub(crate) fn go_on(shown: &[Closed]) -> Vec<String> {
    shown.iter().map(|c| close::start(c, halt::Who::now()).unwrap_or_else(|e| e)).collect()
}

/// Asked in a person's terminal before mallee's screen, once. Anything but yes starts nothing.
pub fn ask() {
    if halt::by_agent() || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() { return; }
    let lost = take();
    if lost.is_empty() { return; }
    println!("These were working. Go on?");
    for c in &lost {
        let called = if c.name.is_empty() { &c.agent } else { &c.name };
        println!("  {called:<16}  {:<8}  {}  [{}]", c.agent, c.task, c.cwd);
    }
    println!("They start again on their conversations, asking for leave, and nothing is sent to them.");
    print!("Go on? [y/N] ");
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let mut said = String::new();
    let _ = std::io::stdin().read_line(&mut said);
    if matches!(said.trim(), "y" | "Y" | "yes") {
        for line in go_on(&lost) { println!("{line}"); }
    } else {
        println!("Nothing was started. mallee sub resume lists them.");
    }
}
