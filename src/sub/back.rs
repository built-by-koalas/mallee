//! After a restart of the computer or of tmux, one offer: "These were working. Go on?". Whoever lists the agents notes
//! who is at work; nothing is started but by a person's yes to the list they were shown, and nothing is sent.
use super::close::{self, Closed};
use super::State;
use crate::{halt, mux, session, tmux};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::crossterm::terminal;
use std::io::IsTerminal;
use std::time::{Duration, Instant};

#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
struct Working {
    /// the tmux server they ran in, and its socket: once it doesn't answer there, they are lost
    server: String,
    agents: Vec<Closed>,
    /// an agy or grok was open: they say no state, so are never among `agents`
    unlisted: bool,
}

fn read(name: &str) -> Working { std::fs::read(session::config_file(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

fn write(name: &str, w: &Working) -> bool {
    let to = session::config_file(name);
    let new = to.with_extension("new");
    // (renamed into place: a crash leaves the one before)
    serde_json::to_vec(w).map_err(std::io::Error::from).and_then(|b| std::fs::write(&new, b)).and_then(|()| std::fs::rename(&new, &to)).is_ok()
}

fn lock() -> Option<std::fs::File> {
    let to = session::config_file("working.lock");
    std::fs::create_dir_all(to.parent()?).ok()?;
    let file = std::fs::File::options().write(true).create(true).truncate(false).open(to).ok()?;
    file.lock().ok()?;
    Some(file)
}

const SERVER: &str = "#{pid}.#{start_time}";

/// Asked every look: named by a pane, though it is the same of each, so that it goes over the client tmux keeps and no
/// program is started for it.
fn server(pane: &str) -> String { tmux::run(&["display-message", "-p", "-t", pane, &format!("{SERVER} #{{socket_path}}")]).map(|s| s.trim().to_string()).unwrap_or_default() }

/// Whether it surely runs no more. Another socket's server may run on beside this one; a look that failed says nothing.
fn gone(server: &str) -> bool {
    let Some((id, socket)) = server.split_once(' ') else { return false };
    std::process::Command::new("tmux").args(["-S", socket, "display-message", "-p", SERVER]).output().is_ok_and(|o| says_gone(id, o.status.success(), &o.stdout, &o.stderr))
}

/// Another server answered, or tmux says that none is there. Anything else (a tmux upgraded under it) is a look that failed.
fn says_gone(id: &str, answered: bool, out: &[u8], err: &[u8]) -> bool {
    let (out, err) = (String::from_utf8_lossy(out), String::from_utf8_lossy(err));
    if answered { return !out.trim().is_empty() && out.trim() != id; }
    err.contains("no server running") || err.contains("error connecting")
}

/// An agent's words on one row, with nothing in them that could hide or rewrite another.
pub(super) fn plain(words: &str) -> String { words.chars().map(|c| if c.is_control() { ' ' } else { c }).collect() }

fn add(to: &mut Vec<Closed>, more: Vec<Closed>) {
    for c in more { if !to.iter().any(|t| t.conv == c.conv) { to.push(c); } }
}

/// The agents at work or asking, and the leads they are under, as they are listed now. Off the screen's thread.
// ponytail: by the state its hooks or plugin say: agy and grok say none, and are not offered
pub fn note(panes: &[mux::Pane]) {
    put_away_lost(panes);
    if mux::under() != mallee_mux::Mux::Tmux { return; }
    let Some(_lock) = lock() else { return };
    // (none listed: no server, or the list failed)
    let Some(pane) = panes.iter().find(|p| p.machine.is_empty() && !crate::wired::is(&p.id)) else { return };
    let server = server(&pane.id);
    if server.is_empty() { return; }
    let mut before = read("working.json");
    if !before.server.is_empty() && before.server != server {
        // ponytail: of two servers at once, the first noted alone is kept
        if !gone(&before.server) { return; }
        let mut lost = read("lost.json");
        add(&mut lost.agents, std::mem::take(&mut before.agents));
        lost.unlisted |= before.unlisted;
        let _ = write("lost.json", &lost);
    }
    let here = |p: &&mux::Pane| p.alive != Some(false) && p.factory.is_empty() && p.stream.is_empty() && p.machine.is_empty() && !p.conversation().is_empty() && !p.conversation().contains(['/', '.']);
    let at_work = |p: &&mux::Pane| matches!(State::word(&p.state), Some(State::Working | State::Waiting));
    let mut now: Vec<&mux::Pane> = panes.iter().filter(here).filter(at_work).collect();
    let mut i = 0;
    while i < now.len() {
        let lead = panes.iter().filter(here).find(|l| l.id == now[i].parent && !now.iter().any(|n| n.id == l.id));
        now.extend(lead);
        i += 1;
    }
    let unlisted = panes.iter().any(|p| p.alive != Some(false) && matches!(p.agent.as_str(), "agy" | "grok"));
    // (their labels are asked for only when who is at work has changed)
    let lead_of = |p: &mux::Pane| panes.iter().find(|l| l.id == p.parent).map_or("", |l| l.conversation()).to_string();
    let same = before.server == server && before.unlisted == unlisted && before.agents.len() == now.len()
        && now.iter().all(|p| before.agents.iter().any(|c| c.conv == p.conversation() && c.lead == lead_of(p)));
    if same { return; }
    let agents = now.iter().map(|p| {
        let worktree = super::tag(&p.id, "worktree");
        let cwd = if worktree.is_empty() { p.cwd.clone() } else { worktree };
        close::record(panes, p, &super::folder_of(p), p.conversation().to_string(), cwd)
    }).collect();
    let _ = write("working.json", &Working { server, agents, unlisted });
}

/// A thread with no terminal whose holder is gone without a word (killed, or the computer restarted) goes from the
/// list, as a pane goes with its server, and is kept among the closed for `mallee sub resume`.
// ponytail: not in the "These were working. Go on?" offer: whether it was at work can't be told afterwards
fn put_away_lost(panes: &[mux::Pane]) {
    for p in panes.iter().filter(|p| crate::wired::is(&p.id) && mallee_driver::wire::lost(&crate::wired::dir(&p.id))) {
        if !p.conversation().is_empty() {
            let worktree = super::tag(&p.id, "worktree");
            let cwd = if worktree.is_empty() { p.cwd.clone() } else { worktree };
            // one that couldn't be written down stays listed
            if close::keep(&close::record(panes, p, &super::folder_of(p), p.conversation().to_string(), cwd)).is_err() { continue; }
        }
        crate::wired::close(&p.id);
    }
}

/// One that was ended on purpose is not offered.
pub(super) fn forget(conv: &str) {
    if conv.is_empty() { return; }
    let Some(_lock) = lock() else { return };
    for name in ["working.json", "lost.json"] {
        let mut w = read(name);
        let had = w.agents.len();
        w.agents.retain(|c| c.conv != conv);
        if w.agents.len() != had { let _ = write(name, &w); }
    }
}

/// Those that were lost, leads first, and whether an agy or grok was open then. They stay until answered; `lock` held.
fn lost() -> (Vec<Closed>, bool) {
    let Working { agents: mut all, mut unlisted, .. } = read("lost.json");
    let working = read("working.json");
    if gone(&working.server) {
        unlisted |= working.unlisted;
        add(&mut all, working.agents);
        // (kept where it was until it stands in the other)
        if write("lost.json", &Working { server: String::new(), agents: all.clone(), unlisted }) {
            let _ = std::fs::remove_file(session::config_file("working.json"));
        }
    }
    let mut ordered: Vec<Closed> = vec![];
    while !all.is_empty() {
        let next = all.iter().position(|c| !all.iter().any(|l| l.conv == c.lead)).unwrap_or(0);
        ordered.push(all.remove(next));
    }
    (ordered, unlisted)
}

/// Which list this is: an answer is to the one that was shown.
fn stamp(lost: &[Closed]) -> String { lost.iter().map(|c| c.conv.as_str()).collect::<Vec<_>>().join(",") }

#[derive(serde::Serialize)]
pub(crate) struct Row { pub name: String, pub agent: String, pub task: String, pub folder: String }

/// What is asked, the same in the terminal and the browser.
#[derive(serde::Serialize)]
pub(crate) struct Offer { pub stamp: String, pub rows: Vec<Row>, pub notes: Vec<String> }

/// The offer that waits for an answer, if one does.
pub(crate) fn offer() -> Option<Offer> {
    let (lost, unlisted) = { let _lock = lock()?; lost() };
    if lost.is_empty() { return None; }
    let rows = lost.iter().map(|c| row(c, || close::conversation(&c.agent, &c.conv, &c.cwd).map(|t| t.asked).unwrap_or_default())).collect();
    let mut notes = vec![];
    if unlisted { notes.push("agy and grok aren't in this list.".into()); }
    notes.push("They come back in their threads and ask before they change anything. Nothing is sent to them.".into());
    // (it has no such question to put: `agents::may`)
    if lost.iter().any(|c| c.agent == "pi") { notes.push("pi asks for nothing: it changes things without asking.".into()); }
    let everywhere = halt::all().iter().any(|h| h.place == halt::EVERYWHERE);
    notes.extend(stopped(everywhere, lost.iter().filter_map(|c| halt::over(&c.cwd)).map(|h| plain(&halt::named(&h.place))).collect()));
    Some(Offer { stamp: stamp(&lost), rows, notes })
}

/// The answer to the offer with that stamp, once, wherever it is given: what became of each that was started. Either
/// way they are among the closed from here on, for `mallee sub resume`. An error: it was answered already, or changed.
pub(crate) fn answer(shown: &str, yes: bool, who: halt::Who) -> Result<Vec<String>, String> {
    let list = {
        let _lock = lock().ok_or("The list couldn't be read. Nothing was started.")?;
        let (list, _) = lost();
        if list.is_empty() || stamp(&list) != shown { return Err("It was answered already, or the list changed. Nothing was started.".into()); }
        if let Some(c) = list.iter().find(|c| close::keep(c).is_err()) { return Err(format!("{} couldn't be written down. Nothing was started.", plain(c.called()))); }
        let _ = std::fs::remove_file(session::config_file("lost.json"));
        list
    };
    if !yes { return Ok(vec![]); }
    Ok(list.iter().map(|c| close::start(c, who).unwrap_or_else(|e| e)).collect())
}

/// As long as a sub's name can be.
const NAME: usize = 16;

/// What a row says. One without a name goes by its thread's `title`, cut to a name's width.
fn row(c: &Closed, title: impl FnOnce() -> String) -> Row {
    let mut name = plain(c.called());
    if name.is_empty() {
        let title = plain(&title());
        name = match title.trim() {
            "" => "no name".into(),
            t if t.chars().count() > NAME => t.chars().take(NAME - 1).chain(['…']).collect(),
            t => t.into(),
        };
    }
    Row { name, agent: c.agent.clone(), task: plain(&c.task).chars().take(40).collect(), folder: plain(&c.cwd) }
}

/// One line each, in straight columns: name, agent, task, and the folder last.
fn columns(rows: &[Row]) -> Vec<String> {
    let wide = |of: fn(&Row) -> &String| rows.iter().map(|r| of(r).chars().count()).max().unwrap_or(0);
    let (name, agent, task) = (wide(|r| &r.name), wide(|r| &r.agent), wide(|r| &r.task));
    rows.iter().map(|r| {
        let t = if task == 0 { String::new() } else { format!("{:<task$}  ", r.task) };
        format!("  {:<name$}  {:<agent$}  {t}{}", r.name, r.agent, r.folder)
    }).collect()
}

/// What is said of a stop that holds some of them: everything, or the projects by name.
fn stopped(everywhere: bool, mut places: Vec<String>) -> Option<String> {
    places.sort();
    places.dedup();
    let who = if everywhere { "All agents".to_string() } else if places.is_empty() { return None } else { format!("The agents of {}", places.join(" and ")) };
    Some(format!("{who} are stopped: nothing goes to them until you lift that."))
}

/// How long the question has to stand, with nothing typed, before a key answers it.
const STANDS: Duration = Duration::from_millis(700);

/// What a key says to the question that has stood so long: yes, no, or nothing.
fn answers(key: &KeyEvent, stood: Duration) -> Option<bool> {
    // (no, and out of the way, whenever)
    if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) { return Some(false); }
    if stood < STANDS { return None; }
    match key.code {
        _ if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => None,
        KeyCode::Char('y' | 'Y') => Some(true),
        KeyCode::Char('n' | 'N') | KeyCode::Enter | KeyCode::Esc => Some(false),
        _ => None,
    }
}

/// Words being typed as it opens never answer: any key that is no answer has it stand anew. None: `gone` said that it
/// was answered elsewhere meanwhile.
fn pressed(gone: impl Fn() -> bool) -> Option<bool> {
    if terminal::enable_raw_mode().is_err() { return Some(false); }
    let mut drawn = Instant::now();
    let said = loop {
        match event::poll(Duration::from_millis(500)) {
            Ok(false) => if gone() { break None },
            Ok(true) => match event::read() {
                Ok(Event::Key(key)) if key.kind == KeyEventKind::Press => match answers(&key, drawn.elapsed()) {
                    Some(said) => break Some(said),
                    None => drawn = Instant::now(),
                },
                Err(_) => break Some(false),
                _ => {}
            },
            Err(_) => break Some(false),
        }
    };
    let _ = terminal::disable_raw_mode();
    said
}

/// Asked in a person's terminal before mallee's screen, once. Anything but yes starts nothing.
pub fn ask() {
    if halt::by_agent() || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() { return; }
    let Some(offer) = offer() else { return };
    println!("These were working:");
    for line in columns(&offer.rows) { println!("{line}"); }
    for note in &offer.notes { println!("{note}"); }
    print!("Go on? [y/N] ");
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let gone = || lock().is_some_and(|_lock| stamp(&lost().0) != offer.stamp);
    let Some(yes) = pressed(gone) else {
        let left = lock().is_some_and(|_lock| !lost().0.is_empty());
        return println!("\n{}", if left { "The list changed. Nothing was started: mallee asks again next time." } else { "Answered elsewhere." });
    };
    println!("{}", if yes { "y" } else { "n" });
    match answer(&offer.stamp, yes, halt::Who::now()) {
        Err(e) => println!("{e}"),
        Ok(said) if yes => for line in said { println!("{line}"); },
        Ok(_) => println!("Nothing was started. mallee sub resume lists them."),
    }
}

#[cfg(test)]
#[test]
fn only_a_server_that_surely_runs_no_more_is_gone() {
    let gone = |answered, out: &str, err: &str| says_gone("7.100", answered, out.as_bytes(), err.as_bytes());
    assert!(gone(true, "9.200\n", "") && gone(false, "", "no server running on /tmp/x") && gone(false, "", "error connecting to /tmp/x (No such file or directory)"));
    assert!(!gone(true, "7.100\n", "") && !gone(true, "", "") && !gone(false, "", "protocol version mismatch (client 8, server 7)"));
    assert_eq!(plain("Paint\x1b[2K\rthe shelf\n"), "Paint [2K the shelf ");
}

#[cfg(test)]
#[test]
fn the_list_stands_in_columns_and_a_stop_names_its_project() {
    let one = |name: &str, task: &str, cwd: &str| Closed { name: name.into(), agent: "claude".into(), task: task.into(), cwd: cwd.into(), ..Default::default() };
    let koala = Closed { root: session::config_file("agent").to_string_lossy().into_owned(), ..one("", "", "/home/agent") };
    let lead = |title: &str| row(&one("", "", "/shop"), || title.into());
    assert_eq!(columns(&[lead("Mind the shop while I am out"), lead("")]), ["  Mind the shop w…  claude  /shop", "  no name           claude  /shop"]);
    assert_eq!(columns(&[row(&koala, String::new), row(&one("painter", "Paint the shelf", "/shop"), String::new)]),
        ["  koala    claude                   /home/agent", "  painter  claude  Paint the shelf  /shop"]);
    assert_eq!(stopped(false, vec!["shop".into(), "shop".into()]).unwrap(), "The agents of shop are stopped: nothing goes to them until you lift that.");
    assert!(stopped(true, vec!["shop".into()]).unwrap().starts_with("All agents are") && stopped(false, vec![]).is_none());
}

#[cfg(test)]
#[test]
fn a_key_answers_only_once_the_question_has_stood() {
    let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
    let (soon, later) = (Duration::from_millis(600), STANDS);
    assert_eq!([answers(&key(KeyCode::Char('y')), soon), answers(&key(KeyCode::Enter), soon)], [None, None]);
    assert_eq!([KeyCode::Char('y'), KeyCode::Char('n'), KeyCode::Enter, KeyCode::Char('w')].map(|c| answers(&key(c), later)), [Some(true), Some(false), Some(false), None]);
}
