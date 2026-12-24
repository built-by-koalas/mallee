//! The Team page (experimental): the threads on the team's relay. Read them, write under the line that says who
//! reads it, and see who is here. All of it goes through `mallee relay`, run beside the screen: the page holds no
//! key and speaks to no relay itself.
mod setup;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType};
use mallee::relay::ui::{grouped, sanitize};
use serde::Deserialize;

use super::{Did, Page, keys};
use crate::view::{HOME_META, HOME_SELECTED, HOME_TEXT, SOLID_BACKGROUND, YOURS, cut, grey, home_key, put};
use crate::App;

const REREAD: Duration = Duration::from_secs(10);
/// An Enter this soon after the readers changed was meant for the ones shown before.
const LOOK: Duration = Duration::from_millis(700);
const WARN: Style = Style::new().fg(Color::Yellow);
/// Names and words stand this far in from the signs, as a thread's do.
const IN: &str = "   ";
const SEND: &str = "Enter Send";

/// Words typed and not sent, by thread, so they are there again.
static KEPT: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

#[derive(Deserialize, Clone)]
struct Row {
    log: String,
    unread: i64,
    frozen: bool,
}

#[derive(Deserialize)]
struct Index {
    threads: Vec<Row>,
}

#[derive(Deserialize)]
struct Text {
    text: String,
    #[serde(default)]
    omitted: usize,
}

impl Text {
    /// What is shown of it, and how much is not: all of it is what a held post sends.
    fn shown(&self) -> String {
        match self.omitted {
            0 => self.text.clone(),
            more => format!("{}\n… {more} more characters not shown here", self.text),
        }
    }
}

#[derive(Deserialize)]
struct Post {
    author: String,
    name: Option<String>,
    mine: bool,
    new: bool,
    body: Option<Text>,
    rejected: Option<String>,
    #[serde(default)]
    at: Option<i64>,
    /// Their clock was more than 5 minutes off when the post reached this computer.
    #[serde(default)]
    off: bool,
}

#[derive(Deserialize)]
struct Reader {
    posts: Vec<Post>,
}

#[derive(Deserialize, Clone)]
struct Person {
    account: String,
    name: Option<String>,
    fingerprint: String,
    you: bool,
}

#[derive(Deserialize)]
struct Since {
    added: Vec<Person>,
}

#[derive(Deserialize)]
struct Review {
    recipients: Vec<Person>,
    /// The change since this device last wrote here; none before it ever did.
    since: Option<Since>,
    code: String,
}

#[derive(Deserialize)]
struct Draft {
    id: String,
    held: bool,
    text: Option<Text>,
}

#[derive(Deserialize)]
struct Drafts {
    epoch: u32,
    head: String,
    recipients: Vec<Person>,
    drafts: Vec<Draft>,
}

/// Posts written for other readers than there are now: they go only when the person says so.
struct Held {
    epoch: u32,
    head: String,
    readers: Vec<Person>,
    ids: Vec<String>,
    texts: Vec<String>,
}

fn held(log: &str, relay: Run) -> Option<Held> {
    let drafts = relay(&["drafts", log, "--json"], "").and_then(parsed::<Drafts>).ok()?;
    let (ids, texts): (Vec<String>, Vec<String>) =
        drafts.drafts.into_iter().filter(|d| d.held).map(|d| (d.id, d.text.map_or_else(String::new, |t| t.shown()))).unzip();
    (!ids.is_empty()).then_some(Held { epoch: drafts.epoch, head: drafts.head, readers: drafts.recipients, ids, texts })
}

#[derive(Deserialize)]
struct Here {
    account: String,
}

/// One thread as last read.
struct Seen {
    posts: Vec<Post>,
    /// Who reads what is written now; why nothing can be written where it can't.
    readers: Result<Vec<Person>, String>,
    /// Those of them who did not read what this device wrote last.
    added: Vec<Person>,
    held: Option<Held>,
    /// Accepted their invitation and not yet let in.
    waiting: Vec<Person>,
    here: Vec<String>,
    /// Why the relay wasn't reached: what is shown is this computer's copy.
    offline: Option<String>,
}

enum Msg {
    Listed(Result<Vec<Row>, String>),
    Read(String, Result<Seen, String>),
    /// Sent, or only queued with why; or not sent because the readers are others than were shown.
    Sent(String, Result<Option<String>, String>, Option<Vec<Person>>),
    Dropped(String, Result<(), String>),
}

/// `mallee relay …`: what it printed, or the last line of why not.
fn relay(args: &[&str], input: &str) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .arg("relay")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    // (a command that reads nothing closes it early)
    let _ = child.stdin.take().map(|mut to| to.write_all(input.as_bytes()));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("relay failed").to_owned())
}

fn parsed<T: serde::de::DeserializeOwned>(said: String) -> Result<T, String> {
    serde_json::from_str(&said).map_err(|e| e.to_string())
}

/// `mallee relay`, or in a test what stands in for it.
type Run<'a> = &'a dyn Fn(&[&str], &str) -> Result<String, String>;

/// The machine the relay pinned under this team's name is on.
fn pinned(team: &str, relay: Run) -> Option<String> {
    let listed = relay(&["remote", "list"], "").unwrap_or_default();
    listed.lines().find_map(|l| {
        let mut parts = l.split('\t');
        (parts.next() == Some(team)).then(|| parts.next().unwrap_or_default().to_owned())
    })
}

/// The team's relay: the one pinned under its name, else the one on this computer. Never another team's.
fn remote(team: &str, relay: Run) -> Vec<String> {
    match pinned(team, relay) {
        Some(_) => vec!["--remote".into(), team.into()],
        None => Vec::new(),
    }
}

/// The relay said no to this device, so nothing written here would ever arrive.
fn shut_out(why: &str) -> bool {
    why.starts_with("relay access denied") || why.starts_with("relay session refused") || why.contains("run mallee relay login")
}

fn online(command: &str, log: &str, relay: Run) -> Result<String, String> {
    let at = remote(log.split('/').next().unwrap_or_default(), relay);
    let args: Vec<&str> = [command, log].into_iter().chain(at.iter().map(String::as_str)).collect();
    relay(&args, "")
}

fn read(log: &str, relay: Run) -> Result<Seen, String> {
    // (a held post stops a sync after it has fetched: the relay is there)
    let offline = online("sync", log, relay).err().filter(|why| !why.starts_with("thread audience changed"));
    let posts = parsed::<Reader>(relay(&["show", log, "--json"], "")?)?.posts;
    let review = relay(&["review", log, "--json"], "").and_then(parsed::<Review>);
    let shut = offline.as_deref().filter(|why| shut_out(why));
    let added = review.as_ref().ok().and_then(|r| r.since.as_ref()).map(|s| s.added.clone()).unwrap_or_default();
    let readers = match shut {
        Some(why) => Err(format!("Nothing can be written from here: {why}\nWhat you see is this computer's copy. To sign in again, press j on the list.")),
        None => review.map(|r| r.recipients),
    };
    let here = match &offline {
        Some(_) => Vec::new(),
        None => online("presence", log, relay)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Here>(l).ok())
            .map(|h| h.account)
            .collect(),
    };
    let (team, thread) = log.split_once('/').unwrap_or_default();
    let at = remote(team, relay);
    let args: Vec<&str> = ["membership", "list", team, thread].into_iter().chain(at.iter().map(String::as_str)).collect();
    let waiting = if offline.is_none() { waiting(&relay(&args, "").unwrap_or_default()) } else { Default::default() };
    Ok(Seen { posts, readers, added, held: held(log, relay), waiting, here, offline })
}

/// The same devices, so what the person was shown still holds.
fn same(shown: &[Person], now: &[Person]) -> bool {
    let prints = |of: &[Person]| {
        let mut all: Vec<&str> = of.iter().map(|p| p.fingerprint.as_str()).collect();
        all.sort_unstable();
        all.join(" ")
    };
    prints(shown) == prints(now)
}

/// Sends only to the readers that stood on the screen.
fn send(log: &str, words: &str, shown: &[Person], relay: Run) -> Msg {
    // The newest readers there are, before they are compared with the ones shown.
    if let Err(why) = online("sync", log, relay)
        && shut_out(&why)
    {
        return Msg::Sent(log.into(), Err(why), None);
    }
    // (the time is the writer's own claim, inside what is encrypted)
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let post = serde_json::json!({"v": 1, "kind": "comment", "text": words, "at": now}).to_string();
    let review = match relay(&["review", log, "--json"], &post).and_then(parsed::<Review>) {
        Ok(review) => review,
        Err(why) => return Msg::Sent(log.into(), Err(why), None),
    };
    if !same(shown, &review.recipients) {
        return Msg::Sent(log.into(), Err("who reads this has changed: look, then Enter again".into()), Some(review.recipients));
    }
    if let Err(why) = relay(&["post", log, "--review", &review.code], &post) {
        return Msg::Sent(log.into(), Err(why), None);
    }
    let later = online("sync", log, relay).err();
    match held(log, relay) {
        Some(_) => Msg::Sent(log.into(), Err("Not sent: who reads this changed meanwhile. It is held below".into()), None),
        None => Msg::Sent(log.into(), Ok(later), None),
    }
}

fn throw_away(log: &str, ids: &[String], relay: Run) -> Msg {
    let gone = ids.iter().try_for_each(|id| relay(&["drop", log, id], "").map(|_| ()));
    Msg::Dropped(log.into(), gone)
}

/// Send the held posts to the readers of this epoch and head, which stood on the screen.
fn confirm(log: &str, epoch: u32, head: &str, relay: Run) -> Msg {
    let (team, thread) = log.split_once('/').unwrap_or_default();
    let at = remote(team, relay);
    let epoch = epoch.to_string();
    let args: Vec<&str> =
        ["membership", "confirm", team, thread, &epoch, head].into_iter().chain(at.iter().map(String::as_str)).collect();
    let sent = relay(&args, "");
    Msg::Sent(log.into(), sent.map(|_| online("sync", log, relay).err()), None)
}

fn named(account: &str, name: Option<&str>) -> String {
    name.map_or_else(|| account.chars().take(8).collect(), str::to_owned)
}

/// Text cut into lines no wider than `width` cells, between words where it can be; its own line ends stay.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut part = String::new();
        for c in line.chars() {
            part.push(c);
            if Span::raw(part.as_str()).width() > width.max(2) {
                part.pop();
                if c == ' ' {
                    out.push(std::mem::take(&mut part));
                    continue;
                }
                let rest = match part.rfind(' ') {
                    Some(at) if !part[..at].trim().is_empty() => part.split_off(at + 1),
                    _ => String::new(),
                };
                out.push(std::mem::replace(&mut part, rest));
                part.push(c);
            }
        }
        out.push(part);
    }
    out
}

#[cfg(test)]
impl Seen {
    /// The codes `rotate --admit` wants: exactly those waiting, each as it stood on the screen.
    fn admit(&self) -> Vec<String> {
        self.waiting.iter().map(|p| p.fingerprint.clone()).collect()
    }
}

/// Of `membership list`: those who accepted and wait to be let in.
fn waiting(listed: &str) -> Vec<Person> {
    listed
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|item| item["kind"] == "invite" && item["accepted"] == true)
        .map(|item| {
            let text = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
            Person { account: text("id"), name: Some(sanitize(&text("account"))), fingerprint: text("fingerprint"), you: false }
        })
        .collect()
}

/// Let in those who accepted: a new key, for exactly the codes that stood on the screen.
fn admit(log: &str, codes: &[String], relay: Run) -> Result<(), String> {
    let (team, thread) = log.split_once('/').unwrap_or_default();
    let at = remote(team, relay);
    let args: Vec<&str> = ["membership", "rotate", team, thread, "--admit"]
        .into_iter()
        .chain(codes.iter().map(String::as_str))
        .chain(at.iter().map(String::as_str))
        .collect();
    relay(&args, "").map(|_| ())
}

/// A code as two people compare it by eye: two rows of eight groups.
fn two_rows(code: &str) -> String {
    let groups = grouped(code);
    let groups: Vec<&str> = groups.split_whitespace().collect();
    groups.chunks(8).map(|row| row.join(" ")).collect::<Vec<_>>().join("\n")
}

struct Open {
    log: String,
    /// The row of those waiting to be let in is the one Enter opens.
    picked: bool,
    seen: Option<Seen>,
    words: String,
    /// Lines up from the end: of what is typed first, where that has more than fits, then of the posts.
    up: usize,
    /// When the line saying who reads last changed.
    readers_new: Option<Instant>,
    /// The readers an Enter was already given for, where somebody had been added.
    agreed: Vec<String>,
    /// Ctrl-D was pressed once on what is held.
    throwing: bool,
}

impl Open {
    /// Others read this than were shown: who is new is named, their code with them, and Enter waits.
    fn readers_changed(&mut self, readers: Vec<Person>) {
        let Some(seen) = &mut self.seen else { return };
        for p in &readers {
            let shown = seen.readers.as_ref().is_ok_and(|r| r.iter().any(|s| s.fingerprint == p.fingerprint));
            if !shown && !seen.added.iter().any(|a| a.fingerprint == p.fingerprint) {
                seen.added.push(p.clone());
            }
        }
        seen.readers = Ok(readers);
        self.readers_new = Some(Instant::now());
    }

    fn show(&mut self, seen: Seen) {
        let before = self.seen.as_ref().and_then(|s| s.readers.as_ref().ok());
        let other = match (before, &seen.readers) {
            (Some(before), Ok(now)) => !same(before, now),
            (before, now) => before.is_some() || now.is_ok(),
        };
        let held = |s: &Seen| s.held.as_ref().map(|h| h.head.clone());
        if other || self.seen.as_ref().and_then(held) != held(&seen) {
            self.readers_new = Some(Instant::now());
        }
        self.seen = Some(seen);
    }
}

struct Team {
    threads: Option<Result<Vec<Row>, String>>,
    selected: usize,
    open: Option<Open>,
    form: Option<setup::Setup>,
    /// The window is too low to show who reads and all that would be sent.
    low: bool,
    busy: bool,
    sending: bool,
    read_at: Option<Instant>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

pub fn open(_app: &mut App) -> Option<Box<dyn Page>> {
    let mut page = Team::new();
    page.load();
    Some(Box::new(page))
}

impl Team {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Team { threads: None, selected: 0, open: None, form: None, low: false, busy: false, sending: false, read_at: None, tx, rx }
    }

    fn load(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.read_at = Some(Instant::now());
        let (tx, log) = (self.tx.clone(), self.open.as_ref().map(|o| o.log.clone()));
        thread::spawn(move || {
            let _ = tx.send(match log {
                Some(log) => {
                    let seen = read(&log, &relay);
                    Msg::Read(log, seen)
                }
                None => Msg::Listed(relay(&["threads", "--json"], "").and_then(parsed::<Index>).map(|i| i.threads)),
            });
        });
    }

    fn took(&mut self, app: &mut App, msg: Msg) {
        match msg {
            Msg::Listed(threads) => {
                self.busy = false;
                self.threads = Some(threads);
            }
            Msg::Read(log, seen) => {
                self.busy = false;
                match (&mut self.open, seen) {
                    (Some(open), Ok(seen)) if open.log == log => open.show(seen),
                    (Some(open), Err(why)) if open.log == log => app.session.note = why,
                    // (another was opened meanwhile)
                    (Some(_), _) => self.read_at = None,
                    _ => {}
                }
            }
            Msg::Dropped(log, gone) => {
                self.sending = false;
                if self.open.as_ref().is_some_and(|o| o.log == log) {
                    app.session.note = gone.map_or_else(|why| why, |()| "Thrown away".into());
                    self.read_at = None;
                }
            }
            Msg::Sent(log, sent, readers) => {
                self.sending = false;
                let Some(open) = self.open.as_mut().filter(|o| o.log == log) else { return };
                if let Some(readers) = readers {
                    open.readers_changed(readers);
                }
                match sent {
                    Ok(queued) => {
                        open.words.clear();
                        KEPT.lock().unwrap_or_else(|e| e.into_inner()).remove(&log);
                        app.session.note = queued.map_or_else(|| "Sent".into(), |why| format!("Kept, goes out later · {why}"));
                        self.read_at = None;
                    }
                    Err(why) => {
                        app.session.note = why;
                        self.read_at = None;
                    }
                }
            }
        }
    }

    fn enter(&mut self, app: &mut App) {
        let Some(open) = &self.open else {
            let Some(Ok(threads)) = &self.threads else { return };
            let Some(row) = threads.get(self.selected) else { return };
            let words = KEPT.lock().unwrap_or_else(|e| e.into_inner()).get(&row.log).cloned().unwrap_or_default();
            self.open = Some(Open { log: row.log.clone(), seen: None, words, up: 0, readers_new: None, agreed: Vec::new(), throwing: false, picked: false });
            self.busy = false;
            return self.load();
        };
        if self.low || self.sending || open.readers_new.is_some_and(|at| at.elapsed() < LOOK) {
            return;
        }
        if let Some(held) = open.seen.as_ref().and_then(|s| s.held.as_ref()) {
            // What is held goes first: words typed since would only queue behind it.
            if !open.words.trim().is_empty() && !held.texts.iter().any(|t| t.trim() == open.words.trim()) {
                app.session.note = "Send what is held first: empty the line, then Enter".into();
                return;
            }
            self.sending = true;
            let (log, epoch, head, tx) = (open.log.clone(), held.epoch, held.head.clone(), self.tx.clone());
            thread::spawn(move || {
                let _ = tx.send(confirm(&log, epoch, &head, &relay));
            });
            return;
        }
        if open.words.trim().is_empty() {
            return;
        }
        let Some(Seen { readers: Ok(shown), added, .. }) = &open.seen else {
            app.session.note = "Nobody can be shown as reading this, so nothing is sent".into();
            return;
        };
        // Somebody who did not read the last words gets these only after being named and agreed to.
        let prints: Vec<String> = shown.iter().map(|p| p.fingerprint.clone()).collect();
        if !added.is_empty() && open.agreed != prints {
            let new: Vec<String> = added.iter().map(|p| named(&p.account, p.name.as_deref())).collect();
            app.session.note = format!("{} now reads this too. Enter again to send", new.join(", "));
            if let Some(open) = &mut self.open {
                open.agreed = prints;
                open.readers_new = Some(Instant::now());
            }
            return;
        }
        self.sending = true;
        let (log, words, shown, tx) = (open.log.clone(), open.words.clone(), shown.clone(), self.tx.clone());
        thread::spawn(move || {
            let _ = tx.send(send(&log, &words, &shown, &relay));
        });
    }

    /// Twice, as it can't be had back.
    fn throw(&mut self, app: &mut App) {
        if self.sending {
            return;
        }
        let Some(open) = &mut self.open else { return };
        let Some(held) = open.seen.as_ref().and_then(|s| s.held.as_ref()) else { return };
        if !open.throwing {
            open.throwing = true;
            app.session.note = "Ctrl-D again throws away what is held. It was never sent".into();
            return;
        }
        self.sending = true;
        // (the same words typed here go with it)
        if held.texts.iter().any(|t| t.trim() == open.words.trim()) {
            open.words.clear();
            KEPT.lock().unwrap_or_else(|e| e.into_inner()).remove(&open.log);
        }
        let (log, ids, tx) = (open.log.clone(), held.ids.clone(), self.tx.clone());
        thread::spawn(move || {
            let _ = tx.send(throw_away(&log, &ids, &relay));
        });
    }

    fn typed(&mut self, change: impl FnOnce(&mut String)) {
        // (the words on their way stay as they were sent)
        if let Some(open) = self.open.as_mut().filter(|_| !self.sending) {
            change(&mut open.words);
            // What can't be seen on this line must not go from it.
            open.words = sanitize(&open.words).replace('\t', " ");
            open.up = 0;
            KEPT.lock().unwrap_or_else(|e| e.into_inner()).insert(open.log.clone(), open.words.clone());
        }
    }

    fn head(&self) -> Line<'static> {
        let mut spans = vec![Span::styled("Team", HOME_TEXT.bold())];
        if let Some(open) = &self.open {
            spans.push(Span::styled(format!(" · {}", open.log), HOME_TEXT));
        }
        spans.push(Span::styled("  experimental", HOME_META));
        match self.open.as_ref().and_then(|o| o.seen.as_ref()).and_then(|s| s.offline.as_ref()) {
            Some(why) => spans.push(Span::styled(format!("  offline · {why}"), WARN)),
            None if self.busy => spans.push(Span::styled("  reading…", HOME_META)),
            None => {}
        }
        Line::from(spans)
    }

    fn list_lines(&self, width: usize) -> Vec<Line<'static>> {
        let say = |text: &str| wrap(text, width.saturating_sub(3)).into_iter().map(|l| Line::styled(format!("{IN}{l}"), HOME_META)).collect::<Vec<_>>();
        // a key to a line, in the foot's colour
        let steps = |lines: &mut Vec<Line<'static>>, all: &[(&'static str, &'static str)]| {
            lines.push(Line::default());
            lines.extend(all.iter().map(|(key, does)| {
                Line::from(vec![Span::raw(IN), Span::styled(*key, home_key().bold()), Span::styled(format!("  {does}"), HOME_META)])
            }));
        };
        const STEPS: [(&str, &str); 7] = [
            ("s", "start a team"),
            ("j", "join a team"),
            ("c", "accept an invitation"),
            ("i", "invite somebody"),
            ("l", "let them in"),
            ("n", "make a thread"),
            ("o", "open one you are invited to"),
        ];
        match &self.threads {
            None => say("Reading…"),
            Some(Err(why)) => {
                let mut lines = say(why);
                steps(&mut lines, &STEPS[..2]);
                lines
            }
            Some(Ok(threads)) if threads.is_empty() => {
                let mut lines = say("No team threads on this computer yet.");
                steps(&mut lines, &STEPS);
                lines
            }
            Some(Ok(threads)) => threads
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let note = match (t.frozen, t.unread) {
                        (true, _) => "you can't write here".to_owned(),
                        (_, 0) => String::new(),
                        (_, n) => format!("{n} new"),
                    };
                    let name = cut(&t.log, width.saturating_sub(note.len() + 5));
                    let gap = width.saturating_sub(3 + Span::raw(name.as_str()).width() + note.len()).max(2);
                    let mark = if i == self.selected { "›  " } else { IN };
                    let line = Line::from(vec![Span::styled(mark, home_key().bold()), Span::styled(name, HOME_TEXT), Span::raw(" ".repeat(gap)), Span::styled(note, HOME_META)]);
                    if i == self.selected { line.style(Style::new().bg(HOME_SELECTED)) } else { line }
                })
                .collect(),
        }
    }

    /// The posts, then who reads and who is here, then the line written on.
    fn thread_lines(open: &Open, width: usize, height: usize) -> Vec<Line<'static>> {
        let mut posts = Vec::new();
        let mut under = Vec::new();
        if let Some(seen) = &open.seen {
            let inner = width.saturating_sub(3);
            for post in &seen.posts {
                if !posts.is_empty() {
                    posts.push(Line::default());
                }
                let (text, style) = match (&post.body, &post.rejected) {
                    (_, Some(why)) => (format!("not shown: {why}"), WARN),
                    (Some(body), None) => (body.shown(), HOME_TEXT),
                    (None, None) => ("written before you joined".into(), HOME_META),
                };
                if post.mine {
                    // (as your words stand in a thread: a block at the right, on a ground)
                    let lines = wrap(&text, inner.min(58).saturating_sub(2));
                    let wide = lines.iter().map(|l| Span::raw(l.as_str()).width()).max().unwrap_or(0);
                    for l in lines {
                        let fill = " ".repeat(wide - Span::raw(l.as_str()).width());
                        let pad = " ".repeat(width.saturating_sub(wide + 2));
                        posts.push(Line::from(vec![Span::raw(pad), Span::styled(format!(" {l}{fill} "), style.bg(YOURS))]));
                    }
                    continue;
                }
                let who = named(&post.author, post.name.as_deref());
                let mut head = vec![Span::raw(IN), Span::styled(who, home_key().bold())];
                if let Some(at) = post.at.filter(|at| (1..4_000_000_000).contains(at)) {
                    let said = mallee::readers::clock(at, mallee::session::now(), mallee::readers::offset);
                    let whose = if post.off { " by their clock" } else { "" };
                    head.push(Span::styled(format!("  {said}{whose}"), HOME_META));
                }
                if post.new {
                    head.push(Span::styled("  new", HOME_META));
                }
                posts.push(Line::from(head));
                posts.extend(wrap(&text, inner).into_iter().map(|l| Line::styled(format!("{IN}{l}"), style)));
            }
            let (reads, style) = match &seen.readers {
                Ok(readers) => {
                    let others: Vec<String> =
                        readers.iter().filter(|p| !p.you).map(|p| named(&p.account, p.name.as_deref())).collect();
                    let mut reads = if others.is_empty() {
                        "Only you read this".to_owned()
                    } else {
                        format!("Read by {} and you", others.join(", "))
                    };
                    let here: Vec<String> = readers
                        .iter()
                        .filter(|p| !p.you && seen.here.contains(&p.account))
                        .map(|p| named(&p.account, p.name.as_deref()))
                        .collect();
                    if !here.is_empty() {
                        reads += &format!(" · here now: {}", here.join(", "));
                    }
                    (reads, HOME_META)
                }
                Err(why) => (why.clone(), WARN),
            };
            under.extend(wrap(&reads, inner).into_iter().map(|l| Line::styled(format!("{IN}{l}"), style)));
            if !seen.added.is_empty() {
                let new: Vec<String> = seen.added.iter().map(|p| named(&p.account, p.name.as_deref())).collect();
                let new = format!("New since you last wrote: {}", new.join(", "));
                under.extend(wrap(&new, inner).into_iter().map(|l| Line::styled(format!("{IN}{l}"), WARN)));
            }
            // Names are the relay's word. Where somebody is new, their code is here to compare.
            let new = match &seen.held {
                Some(held) => &held.readers,
                None => &seen.added,
            };
            if seen.held.is_some() || !seen.added.is_empty() {
                for p in new.iter().filter(|p| !p.you) {
                    let code = format!("{}'s code:\n{}", named(&p.account, p.name.as_deref()), two_rows(&p.fingerprint));
                    under.extend(wrap(&code, inner).into_iter().map(|l| Line::styled(format!("{IN}{l}"), HOME_META)));
                }
            }
            if !seen.waiting.is_empty() {
                let names: Vec<String> = seen.waiting.iter().map(|p| named(&p.account, p.name.as_deref())).collect();
                let mark = if open.picked { "❯  " } else { IN };
                under.push(Line::default());
                under.push(Line::styled(format!("{mark}{} accepted", names.join(", ")), WARN));
            }
            if let Some(held) = &seen.held {
                let names: Vec<String> =
                    held.readers.iter().filter(|p| !p.you).map(|p| named(&p.account, p.name.as_deref())).collect();
                let names = if names.is_empty() { "only you".into() } else { names.join(", ") };
                for text in &held.texts {
                    posts.push(Line::default());
                    posts.push(Line::styled(format!("{IN}held, not sent"), WARN));
                    posts.extend(wrap(text, inner).into_iter().map(|l| Line::styled(format!("{IN}{l}"), WARN)));
                }
                let ask = format!("Held: who reads this changed. Empty line and Enter sends it to {names}; ctrl-d throws it away");
                under.extend(wrap(&ask, inner).into_iter().map(|l| Line::styled(format!("{IN}{l}"), WARN)));
            }
        } else {
            under.push(Line::styled(format!("{IN}Reading…"), HOME_META));
        }
        // the composer, as a thread's: a rule, ❯, and two free rows where the window has them
        under.push(Line::default());
        under.push(Line::styled("─".repeat(width), Style::new().fg(Color::Indexed(238))));
        let free = if height >= 14 { 2 } else { 0 };
        // All that would be sent is shown, or how much of it is above.
        let room_to_type = width.saturating_sub(3 + SEND.chars().count() + 2);
        let mut typed = wrap(&open.words, room_to_type);
        if typed.is_empty() || open.words.ends_with('\n') {
            typed.push(String::new());
        }
        let fits = height.saturating_sub(under.len() + free).max(2);
        let mut up = open.up;
        if typed.len() > fits {
            let shown = fits - 1;
            let off = up.min(typed.len() - shown);
            up -= off;
            let end = typed.len() - off;
            let note = match (end - shown, off) {
                (above, 0) => format!("+{above} lines above · pgup"),
                (0, below) => format!("+{below} lines below · pgdn"),
                (above, below) => format!("+{above} lines above · +{below} below · pgup pgdn"),
            };
            typed = typed.drain(end - shown..end).collect();
            under.push(Line::styled(note, WARN));
        }
        let last = typed.len().saturating_sub(1);
        for (i, line) in typed.into_iter().enumerate() {
            let mark = if i == 0 { "❯  " } else { IN };
            // (while the row of those waiting is picked, Enter isn't this line's)
            let cursor = if i == last && !open.picked { "▏" } else { "" };
            let marked = if open.picked { HOME_META.add_modifier(Modifier::DIM) } else { home_key().bold() };
            let mut spans = vec![Span::styled(mark, marked), Span::styled(line, HOME_TEXT), Span::styled(cursor, HOME_META)];
            if open.words.is_empty() {
                spans.push(Span::styled(cut(&format!("Message {}…", open.log), room_to_type), HOME_META));
            }
            if i == 0 {
                let used: usize = spans.iter().map(Span::width).sum();
                spans.push(Span::raw(" ".repeat(width.saturating_sub(used + SEND.chars().count()))));
                spans.push(Span::styled(SEND, HOME_META));
            }
            under.push(Line::from(spans));
        }
        under.resize(under.len() + free, Line::default());
        if under.len() >= height {
            // (longer than the window where it can't all be seen: `draw` says so, and Enter sends nothing)
            return under;
        }
        let room = height.saturating_sub(under.len() + 1);
        let end = posts.len().saturating_sub(up.min(posts.len().saturating_sub(room)));
        let shown: Vec<Line> = posts.drain(end.saturating_sub(room)..end).collect();
        let mut out = vec![Line::default(); room - shown.len()];
        out.extend(shown);
        out.push(Line::default());
        out.extend(under);
        out
    }
}

#[cfg(test)]
pub(super) use tests::sample;

impl Page for Team {
    fn on_screen(&mut self, seen: &dyn Fn(Instant) -> Instant) {
        if let Some(open) = &mut self.open { open.readers_new = open.readers_new.map(seen); }
    }
    #[cfg(test)]
    fn clock(&self) -> Option<Instant> { self.open.as_ref()?.readers_new }

    fn draw(&mut self, _app: &App, frame: &mut Frame, area: Rect) {
        // (the area has the signs' margin already; words end three from the pane's right edge)
        let (x, w) = (area.x, area.width.saturating_sub(1));
        put(frame, x, area.y, w, self.head());
        let height = area.height.saturating_sub(2) as usize;
        if let Some(form) = &mut self.form {
            // a box at the bottom, as Ctrl-P's
            let lines = form.display(w.saturating_sub(4) as usize, height.saturating_sub(2));
            let tall = (lines.len() + 2).min(height) as u16;
            let top = area.y + area.height - tall;
            let ground = Block::bordered().border_type(BorderType::Rounded).border_style(grey()).style(HOME_TEXT.bg(SOLID_BACKGROUND));
            frame.render_widget(ground, Rect::new(x, top, w, tall).intersection(frame.area()));
            put(frame, (x + w).saturating_sub(5), top, 5, Line::styled(" Esc ", HOME_META));
            for (i, line) in lines.into_iter().take(tall.saturating_sub(2) as usize).enumerate() {
                put(frame, x + 2, top + 1 + i as u16, w.saturating_sub(4), line);
            }
            self.low = false;
            return;
        }
        let mut lines = match &self.open {
            Some(open) => Self::thread_lines(open, w as usize, height),
            None => {
                let lines = self.list_lines(w as usize);
                let from = (self.selected + 1).saturating_sub(height);
                lines.into_iter().skip(from).collect()
            }
        };
        self.low = self.open.is_some() && lines.len() > height;
        if self.low {
            lines = vec![Line::styled("Make the window taller: who reads and what you'd send don't fit", WARN)];
        }
        for (i, line) in lines.into_iter().take(height).enumerate() {
            // (the composer's rule goes from edge to edge)
            let rule = line.spans.first().is_some_and(|s| s.content.starts_with('─'));
            let (x, w) = if rule { (area.x.saturating_sub(2), area.width + 4) } else { (x, w) };
            let line = if rule { Line::styled("─".repeat(w as usize), line.style) } else { line };
            put(frame, x, area.y + 2 + i as u16, w, line);
        }
    }

    fn hints(&self, app: &App) -> (Line<'static>, Line<'static>) {
        let all: &[(&str, &str)] = match &self.open {
            _ if self.form.as_ref().is_some_and(setup::Setup::done) => &[("enter", "close")],
            _ if self.form.is_some() => {
                let does = self.form.as_ref().map_or("next", setup::Setup::verb);
                return (keys(app, &[("enter", does), ("esc", "close")]), Line::default());
            }
            Some(o) if o.seen.as_ref().is_some_and(|s| s.held.is_some()) => {
                &[("enter", "send what is held"), ("ctrl-d", "throw away"), ("esc", "threads")]
            }
            Some(o) if o.seen.as_ref().is_some_and(|s| !s.waiting.is_empty()) => match o.picked {
                true => &[("enter", "see their code"), ("down", "back to writing"), ("esc", "threads")],
                false => &[("enter", "send"), ("up", "who accepted"), ("esc", "threads")],
            },
            Some(_) => &[("enter", "send"), ("pgup", "earlier"), ("esc", "threads")],
            None if matches!(&self.threads, Some(Ok(t)) if !t.is_empty()) => &[("enter", "open"), ("esc", "back")],
            None => &[("esc", "back")],
        };
        (keys(app, all), Line::default())
    }

    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did {
        let held = self.form.is_none()
            && self.open.as_ref().is_some_and(|o| o.seen.as_ref().is_some_and(|s| s.held.is_some()));
        if held && key.code == KeyCode::Char('d') && key.modifiers == KeyModifiers::CONTROL {
            self.throw(app);
            return Did::Kept;
        }
        if let Some(open) = &mut self.open {
            open.throwing = false;
        }
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return Did::Passed;
        }
        if let Some(form) = &mut self.form {
            if !form.key(key.code) {
                self.form = None;
                self.read_at = None;
            }
            return Did::Kept;
        }
        if let Some(open) = &mut self.open
            && open.picked && key.code == KeyCode::Enter {
            open.picked = false;
            if let Some(seen) = open.seen.as_ref().filter(|s| !s.waiting.is_empty()) {
                self.form = Some(setup::Setup::let_read(&open.log, &seen.waiting));
            }
            return Did::Kept;
        }
        if let Some(open) = &mut self.open
        {
            match key.code {
                KeyCode::Up if !held && open.seen.as_ref().is_some_and(|s| !s.waiting.is_empty()) => {
                    open.picked = true;
                    return Did::Kept;
                }
                // (any other key is writing again)
                _ => open.picked = false,
            }
        }
        match key.code {
            KeyCode::Char(c @ ('s' | 'j' | 'c' | 'i' | 'l' | 'n' | 'o')) if self.open.is_none() => {
                self.form = Some(setup::Setup::new(match c {
                    's' => setup::Kind::Start,
                    'j' => setup::Kind::Join,
                    'c' => setup::Kind::Accept,
                    'i' => setup::Kind::Invite,
                    'n' => setup::Kind::NewThread,
                    'o' => setup::Kind::OpenThread,
                    _ => setup::Kind::LetIn,
                }));
            }
            KeyCode::Enter => self.enter(app),
            KeyCode::Esc if self.open.is_some() => {
                self.open = None;
                self.busy = false;
                self.load();
            }
            KeyCode::Up if self.open.is_none() => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down if self.open.is_none() => {
                let n = self.threads.as_ref().and_then(|t| t.as_ref().ok()).map_or(0, Vec::len);
                self.selected = (self.selected + 1).min(n.saturating_sub(1));
            }
            KeyCode::PageUp => self.open.iter_mut().for_each(|o| o.up += 5),
            KeyCode::PageDown => self.open.iter_mut().for_each(|o| o.up = o.up.saturating_sub(5)),
            KeyCode::Backspace => self.typed(|w| _ = w.pop()),
            KeyCode::Char(c) if self.open.is_some() => self.typed(|w| w.push(c)),
            _ => return Did::Passed,
        }
        Did::Kept
    }

    fn scroll(&mut self, _app: &mut App, down: bool) {
        match &mut self.open {
            Some(open) => open.up = if down { open.up.saturating_sub(1) } else { open.up + 1 },
            None => {}
        }
    }

    fn paste(&mut self, _app: &mut App, text: &str) {
        if let Some(form) = &mut self.form {
            return form.paste(text);
        }
        self.typed(|w| w.push_str(&text.replace("\r\n", "\n").replace('\r', "\n")));
    }

    fn tick(&mut self, app: &mut App) -> (bool, Did) {
        let mut again = self.form.as_mut().is_some_and(setup::Setup::tick);
        while let Ok(msg) = self.rx.try_recv() {
            self.took(app, msg);
            again = true;
        }
        if self.read_at.is_none_or(|at| at.elapsed() >= REREAD) {
            self.load();
            again = true;
        }
        (again, Did::Kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str, print: &str) -> Person {
        Person { account: format!("{name}-account"), name: Some(name.into()), fingerprint: print.into(), you: name == "ada" }
    }

    /// A thread open, with somebody new among its readers.
    pub(in crate::pages) fn sample() -> Box<dyn Page> {
        let seen = Seen { posts: Vec::new(), readers: Ok(vec![person("bo", "b")]), added: Vec::new(), held: None, waiting: Vec::new(), here: Vec::new(), offline: None };
        let mut open = Open { log: "shop/cart".into(), seen: Some(seen), words: "Try the till".into(), up: 0, readers_new: None, agreed: Vec::new(), throwing: false, picked: false };
        open.readers_changed(vec![person("bo", "b"), person("cy", "c")]);
        Box::new(Team { open: Some(open), ..Team::new() })
    }

    fn drawn(open: &Open) -> Vec<String> {
        Team::thread_lines(open, 60, 8).iter().map(Line::to_string).collect()
    }

    /// A made-up relay: says what it was told to, and notes what it was asked.
    fn stand_in(asked: &std::cell::RefCell<Vec<String>>, held: bool, sync: &'static str) -> impl Fn(&[&str], &str) -> Result<String, String> {
        move |args: &[&str], _: &str| {
            let line = args.join(" ");
            asked.borrow_mut().push(line.clone());
            let bo = r#"{"account":"bo-account","name":"bo","fingerprint":"b","you":false}"#;
            Ok(match args[0] {
                "review" => format!(r#"{{"recipients":[{bo}],"since":null,"code":"c"}}"#),
                "drafts" => format!(
                    r#"{{"epoch":3,"head":"h","recipients":[{bo}],"drafts":[{{"id":"d","held":{held},"text":{{"text":"Try the till"}}}}]}}"#
                ),
                "show" => r#"{"posts":[]}"#.into(),
                "sync" if !sync.is_empty() => return Err(sync.into()),
                _ => String::new(),
            })
        }
    }

    #[test]
    fn a_post_the_relay_holds_is_said_and_keeps_its_words() {
        let asked = Default::default();
        let Msg::Sent(_, sent, _) = send("shop/cart", "Try the till", &[person("bo", "b")], &stand_in(&asked, true, "")) else {
            panic!("no answer")
        };
        assert!(sent.is_err_and(|why| why.starts_with("Not sent")));
        assert!(asked.borrow().iter().position(|a| a.starts_with("sync")) < asked.borrow().iter().position(|a| a.starts_with("review")));
    }

    #[test]
    fn a_held_post_is_not_a_relay_that_is_away() {
        let asked = Default::default();
        let held = stand_in(&asked, true, "thread audience changed since draft \"d\" was queued (epoch 2 -> 3)");
        let seen = read("shop/cart", &held).unwrap();
        assert!(seen.offline.is_none() && seen.held.is_some());
        assert!(asked.borrow().iter().any(|a| a.starts_with("presence")));
    }

    #[test]
    fn words_are_not_cut_and_nothing_typed_is_lost() {
        assert_eq!(wrap("check the receipt printer too", 17), ["check the receipt", "printer too"]);
        assert_eq!(wrap("check the receipt printer", 15), ["check the ", "receipt printer"]);
        assert_eq!(wrap("  indented\nabcdefghij", 4), ["  in", "dent", "ed", "abcd", "efgh", "ij"]);
    }

    #[test]
    fn what_is_cut_off_a_post_is_said() {
        let cut: Text = serde_json::from_str(r#"{"text":"the start","omitted":12}"#).unwrap();
        assert_eq!(cut.shown(), "the start\n… 12 more characters not shown here");
    }

    #[test]
    fn a_new_readers_code_stands_on_the_screen_before_enter_counts() {
        let seen = Seen { posts: Vec::new(), readers: Ok(vec![person("bo", "b")]), added: Vec::new(), held: None, waiting: Vec::new(), here: Vec::new(), offline: None };
        let mut open = Open { log: "shop/cart".into(), seen: Some(seen), words: "Try the till".into(), up: 0, readers_new: None, agreed: Vec::new(), throwing: false, picked: false };
        open.readers_changed(vec![person("bo", "b"), person("cy", "c")]);
        assert!(drawn(&open).iter().any(|l| l.contains("cy's code")), "{:#?}", drawn(&open));
        assert!(open.readers_new.is_some() && open.seen.unwrap().added.iter().any(|p| p.fingerprint == "c"));
    }

    #[test]
    fn a_post_goes_with_its_writers_time_and_is_shown_as_their_claim() {
        let given = std::cell::RefCell::new(Vec::new());
        let bo = r#"{"account":"bo-account","name":"bo","fingerprint":"b","you":false}"#;
        let relay = |args: &[&str], input: &str| {
            given.borrow_mut().push((args[0].to_owned(), input.to_owned()));
            Ok(match args[0] {
                "review" => format!(r#"{{"recipients":[{bo}],"since":null,"code":"c"}}"#),
                _ => String::new(),
            })
        };
        send("shop/till", "Try the till", &[person("bo", "b")], &relay);
        let given = given.borrow();
        let of = |what: &str| given.iter().find(|g| g.0 == what).unwrap().1.clone();
        let post: serde_json::Value = serde_json::from_str(&of("post")).unwrap();
        assert!(post["text"] == "Try the till" && post["kind"] == "comment" && post["at"].as_i64().unwrap() > 1_700_000_000);
        assert_eq!(of("review"), of("post"), "what was reviewed is what goes");

        let theirs: Post = serde_json::from_str(r#"{"author":"b","name":"bo","mine":false,"new":false,"body":{"text":"hi"},"rejected":null,"at":1766000000}"#).unwrap();
        let seen = Seen { posts: vec![theirs], readers: Ok(vec![person("bo", "b")]), added: Vec::new(), held: None, waiting: Vec::new(), here: Vec::new(), offline: None };
        let open = Open { log: "shop/till".into(), seen: Some(seen), words: String::new(), up: 0, readers_new: None, agreed: Vec::new(), throwing: false, picked: false };
        let lines: Vec<String> = Team::thread_lines(&open, 60, 20).iter().map(Line::to_string).collect();
        // the time alone; "by their clock" only where their clock was off
        let head = lines.iter().find(|l| l.trim_start().starts_with("bo  ")).unwrap();
        assert!(head.contains(':') && !head.contains("by their clock"), "{lines:#?}");
        let mut open = open;
        open.seen.as_mut().unwrap().posts[0].off = true;
        assert!(Team::thread_lines(&open, 60, 20).iter().any(|l| l.to_string().contains("by their clock")));
    }

    #[test]
    fn whoever_accepted_is_shown_with_their_code_and_let_in_for_that_code() {
        let relay = |args: &[&str], _: &str| {
            Ok(match args[0] {
                "membership" => r#"{"kind":"member","account":"me","fingerprint":"a","stays":true}
{"kind":"invite","account":"bo","id":"bo-id","fingerprint":"b","accepted":true}
{"kind":"invite","account":"cy","id":null,"fingerprint":"c","accepted":false}"#.into(),
                "show" => r#"{"posts":[]}"#.into(),
                "review" => r#"{"recipients":[],"since":null,"code":"c"}"#.into(),
                _ => String::new(),
            })
        };
        let seen = read("shop/till", &relay).unwrap();
        assert_eq!(seen.waiting.iter().map(|p| p.fingerprint.as_str()).collect::<Vec<_>>(), ["b"]);
        assert_eq!(seen.admit(), ["b"]);
        let asked = std::cell::RefCell::new(String::new());
        _ = admit("shop/till", &seen.admit(), &|args: &[&str], _: &str| {
            *asked.borrow_mut() = args.join(" ");
            Ok(String::new())
        });
        // (one --admit before all of them, as the command takes it)
        assert_eq!(*asked.borrow(), "membership rotate shop till --admit b");
        let open = Open { log: "shop/till".into(), seen: Some(seen), words: String::new(), up: 0, readers_new: None, agreed: Vec::new(), throwing: false, picked: false };
        let lines: Vec<String> = Team::thread_lines(&open, 60, 20).iter().map(Line::to_string).collect();
        let lines = lines.join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(lines.contains("bo accepted"), "{lines}");
    }

    #[test]
    fn a_code_is_two_rows_of_eight_and_a_waiting_reader_is_a_row_of_their_own() {
        let code = "ab12".repeat(16);
        let rows = two_rows(&code);
        assert_eq!(rows.lines().collect::<Vec<_>>(), ["ab12 ".repeat(8).trim_end(); 2]);
        let bo = person("bo", &code);
        let seen = Seen { posts: Vec::new(), readers: Ok(Vec::new()), added: Vec::new(), held: None, waiting: vec![bo], here: Vec::new(), offline: None };
        let open = Open { log: "shop/till".into(), seen: Some(seen), words: String::new(), up: 0, readers_new: None, agreed: Vec::new(), throwing: false, picked: false };
        let lines: Vec<String> = Team::thread_lines(&open, 74, 20).iter().map(|l| l.to_string().trim().to_owned()).collect();
        let reads = lines.iter().position(|l| l == "Only you read this").unwrap();
        assert_eq!(&lines[reads + 1..reads + 3], ["", "bo accepted"], "{lines:#?}");
        // the box: the code whole, and no Enter for 0.7 s
        let mut form = setup::Setup::let_read("shop/till", &open.seen.as_ref().unwrap().waiting);
        let said: Vec<String> = form.lines(74).iter().map(|l| l.to_string().trim().to_owned()).collect();
        assert!(rows.lines().all(|row| said.iter().any(|l| l == row)), "{said:#?}");
        assert_eq!(form.verb(), "let them read");
        assert!(form.key(KeyCode::Enter) && form.verb() == "let them read", "an Enter at once does nothing");
        assert!(!form.key(KeyCode::Esc));
    }

    #[test]
    fn a_picked_row_takes_the_caret_and_the_code_stands_apart() {
        let bo = person("bo", &"ab12".repeat(16));
        let seen = Seen { posts: Vec::new(), readers: Ok(Vec::new()), added: Vec::new(), held: None, waiting: vec![bo], here: Vec::new(), offline: None };
        let mut open = Open { log: "shop/till".into(), seen: Some(seen), words: String::new(), up: 0, readers_new: None, agreed: Vec::new(), throwing: false, picked: false };
        let caret = |open: &Open| Team::thread_lines(open, 74, 20).iter().any(|l| l.to_string().contains('▏'));
        assert!(caret(&open));
        open.picked = true;
        assert!(!caret(&open), "while the row is picked, the line isn't being written on");
        let form = setup::Setup::let_read("shop/till", &open.seen.as_ref().unwrap().waiting);
        let said: Vec<String> = form.lines(74).iter().map(|l| l.to_string().trim().to_owned()).collect();
        let at = said.iter().position(|l| l == "Compare with what bo sees:").expect("on its own line");
        assert!(said[at + 1].starts_with("ab12") && said[at + 2].starts_with("ab12") && said[at + 3].is_empty(), "{said:#?}");
        // no threads: a key to a line, and no Enter for what isn't there
        let mut team = Team::new();
        team.threads = Some(Ok(Vec::new()));
        let none: Vec<String> = team.list_lines(74).iter().map(|l| l.to_string().trim().to_owned()).collect();
        assert!(none.contains(&"j  join a team".to_owned()) && !none.iter().any(|l| l.contains('·')), "{none:#?}");
    }

    #[test]
    fn somebody_shut_out_can_write_nothing() {
        let asked = Default::default();
        let shut = stand_in(&asked, false, "relay access denied or no change. Check the grants");
        assert!(read("shop/cart", &shut).unwrap().readers.is_err());
        let Msg::Sent(_, sent, _) = send("shop/cart", "Try the till", &[person("bo", "b")], &shut) else { panic!("no answer") };
        assert!(sent.is_err() && !asked.borrow().iter().any(|a| a.starts_with("post")));
    }

    #[test]
    fn the_readers_stand_above_the_line_written_on_and_others_than_were_shown_stop_the_send() {
        let readers = vec![person("ada", "a"), person("bo", "b")];
        let seen = Seen { posts: Vec::new(), readers: Ok(readers.clone()), added: Vec::new(), held: None, waiting: Vec::new(), here: vec!["bo-account".into()], offline: None };
        let open = Open { log: "shop/cart".into(), seen: Some(seen), words: "Try the till".into(), up: 0, readers_new: None, agreed: Vec::new(), throwing: false, picked: false };
        let lines = drawn(&open);
        assert_eq!(lines[4], "   Read by bo and you · here now: bo", "{lines:#?}");
        assert!(lines[6].starts_with('─') && lines[7].starts_with("❯  Try the till▏") && lines[7].ends_with("Enter Send"), "{lines:#?}");
        // a long paste: what is above is said, and can be gone to
        let long: Vec<String> = (1..=12).map(|n| format!("line {n}")).collect();
        let mut open = Open { words: long.join("\n"), ..open };
        let lines = drawn(&open);
        assert!(lines.iter().any(|l| l.starts_with("+8 lines above")) && lines.iter().any(|l| l.contains("line 12")), "{lines:#?}");
        open.up = 100;
        assert!(drawn(&open).iter().any(|l| l.starts_with("❯  line 1 ")), "{:#?}", drawn(&open));
        assert!(same(&readers, &[person("bo", "b"), person("ada", "a")]));
        assert!(!same(&readers, &[person("ada", "a"), person("bo", "b"), person("cy", "c")]));
        assert!(!same(&readers, &[person("ada", "a"), person("bo", "other key")]));
    }
}
