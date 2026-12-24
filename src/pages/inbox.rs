//! The Inbox: every question that waits, on every machine, and what ended since you looked. The one in hand is drawn
//! whole, or says how much of it is not; the others are a row each. A factory run that asks is a row that opens the run.
//! An answer is held to the very question it was chosen for: that one is read again before anything is sent.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mallee::asks::{self, Reply};
use mallee::compose::Composer;
use mallee::drafts;
use mallee::mux::Pane;
use mallee::sub::{self, State};
use mallee::types::Asks;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use super::{Did, Kind, Page, factory, keys};
use crate::view::{HOME_META, HOME_TEXT, accent, agent_mark, branch, cut, filled, hit, more_lines, put, question_body, question_text};
use crate::{App, Hit};

const HERE: &str = "this computer";
/// The ground of a command and of what sends the answer.
pub(super) const CARD: Color = Color::from_u32(0x1c1c1f);
pub(super) const AMBER: Style = Style::new().fg(Color::Yellow);
/// What another in the list takes: a blank row, a rule and its two rows.
const ENTRY: u16 = 4;
/// How long what was answered is not listed again while its old question is still read there.
const SETTLES: Duration = Duration::from_secs(15);
const CHANGED: &str = "The question changed. Nothing was sent.";

pub fn open(app: &mut App) -> Option<Box<dyn Page>> {
    app.refresh_inbox();
    Some(Box::new(Inbox { items: list(app), ..Default::default() }))
}

/// Where an agent is.
#[derive(Clone, Debug, PartialEq)]
enum At {
    /// in a pane of this computer's (it may work on another)
    Here(Box<Pane>),
    /// on another machine, by its worktree's name there, with what was read of its question
    There { target: String, pane: String, asks: Option<Asks> },
    /// a factory run, and what it asks
    Run(String, String),
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    key: String,
    title: String,
    agent: String,
    state: State,
    /// its project and worktree: "mallee / phone-app"
    place: String,
    host: String,
    since: Option<i64>,
    conversation: String,
    folder: String,
    at: At,
}

impl Item {
    fn waits(&self) -> bool { self.state == State::Waiting }

    /// Its logo and its state, four columns with the space after them.
    fn marks(&self) -> Vec<Span<'static>> {
        let logo = if matches!(self.at, At::Run(..)) { Span::styled("⚙", HOME_META) } else { agent_mark(&self.agent) };
        let pad = " ".repeat(2usize.saturating_sub(logo.width()));
        vec![logo, Span::raw(pad), crate::sidebar::state_mark(self.state), Span::raw(" ")]
    }

    fn whose(&self) -> String {
        if matches!(self.at, At::Run(..)) { "factory run".into() } else { format!("{} on {}", self.agent, self.host) }
    }

    fn age(&self) -> String {
        let Some(at) = self.since else { return String::new() };
        match crate::view::ago_secs(at) {
            now if now == "now" => "just now".into(),
            day if day == "yesterday" => day,
            a => match a.strip_suffix('m') { Some(n) => format!("{n} min ago"), None => format!("{a} ago") },
        }
    }

    fn opens(&self) -> Did {
        match &self.at {
            At::Here(p) => Did::Thread { pane: p.id.clone(), conversation: self.conversation.clone(), folder: self.folder.clone() },
            At::There { target, pane, .. } => Did::Terminal { at: Some(target.clone()), pane: pane.clone() },
            At::Run(id, _) => Did::Open(Kind::Run(id.clone())),
        }
    }
}

/// Waiting first, the newest at the top, then what ended since you looked.
fn list(app: &App) -> Vec<Item> {
    use crate::sidebar::Item as Row;
    let name = |path: &str| path.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string();
    let mut all: Vec<Item> = app.inbox_threads().into_iter().filter_map(|t| {
        let far = !t.at.machine.is_empty() && t.at.machine != "local";
        let host = if far { t.at.machine.clone() } else { HERE.into() };
        let pane = app.sidebar.panes.iter().find(|p| p.id == t.pane);
        let (at, title) = match &t.row.item {
            Row::Remote { target, pane } => {
                let (from, to) = (format!("{}:", t.at.machine), format!("#{pane}"));
                let asks = app.details.iter().find(|(k, _)| k.starts_with(&from) && k.ends_with(&to))
                    .and_then(|(_, d)| Some(Asks { prompt: d.prompt.clone(), ..d.asks.clone()? }));
                let title = t.row.label.strip_suffix(&format!(" @{}", t.at.machine)).unwrap_or(&t.row.label).to_string();
                (At::There { target: target.clone(), pane: pane.clone(), asks }, title)
            }
            _ => (At::Here(Box::new(pane?.clone())), t.row.label.clone()),
        };
        let folder = if t.at.path.is_empty() { pane.map_or(String::new(), |p| p.cwd.clone()) } else { t.at.path.clone() };
        let (project, tree) = (if t.project.is_empty() { "koala".into() } else { name(&t.project) }, name(&folder));
        let tree = tree.strip_prefix(&format!("{project}.")).unwrap_or(&tree);
        let place = if tree.is_empty() || tree == project || t.project.is_empty() { project } else { format!("{project} / {tree}") };
        let conversation = match &t.row.item {
            Row::Thread { id, .. } => id.clone(),
            _ => pane.map_or(String::new(), |p| if p.agent_session.is_empty() { p.conv.clone() } else { p.agent_session.clone() }),
        };
        let key = match &at { At::There { target, pane, .. } => format!("{target}#{pane}"), _ => t.pane.clone() };
        Some(Item {
            key, place, host, conversation, folder, at,
            title: if t.under.is_empty() { title } else { format!("{} › {title}", t.under) },
            agent: t.row.agent.clone().unwrap_or_default(),
            state: t.row.glyph.unwrap_or(State::Done),
            since: t.active.or_else(|| pane?.since.map(|s| s as i64)),
        })
    }).collect();
    all.extend(factory::asks(app).into_iter().map(|a| Item {
        key: format!("run {}", a.run), title: a.title, agent: String::new(), state: State::Waiting, place: "Factory".into(), host: HERE.into(),
        since: None, conversation: String::new(), folder: String::new(), at: At::Run(a.run, a.words),
    }));
    all.sort_by_key(|i| (!i.waits(), std::cmp::Reverse(i.since)));
    all
}

/// What is known of a question that waits.
enum Ask {
    Reading,
    Asked(Box<sub::Question>),
    /// it waits for something no list can show: a sign-in, several questions at once
    Unseen,
    MovedOn,
}

/// Where a question is answered.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Way { #[default] Here, Thread, Terminal }

fn way(item: &Item, q: &sub::Question) -> Way {
    let unread = q.request.is_none() && asks::unread(&item.agent, &q.asks);
    let plan = mallee::plan::claudes(&item.agent, &q.asks);
    match &item.at {
        At::There { .. } if unread || !q.verified() || !q.asks.tabs.is_empty() || !q.asks.ticked.is_empty() => Way::Terminal,
        At::There { .. } if plan => Way::Terminal,
        // (the words of the plan are in its thread)
        _ if plan || !q.asks.tabs.is_empty() => Way::Thread,
        _ if unread => Way::Terminal,
        // this list can't tell it from another in the same words
        _ if !q.verified() => Way::Thread,
        _ => Way::Here,
    }
}

/// Answered just now, and nothing else is asked there yet: its old question can stand a moment longer.
fn hidden(sent: &HashMap<String, (sub::Question, Instant)>, read: &Read, item: &Item) -> bool {
    let Some((q, at)) = sent.get(&item.key).filter(|_| item.waits()) else { return false };
    let now = match &item.at {
        At::Here(p) => read.get(&p.id).and_then(|r| r.asks.as_ref()).is_none_or(|now| same(now, q)),
        At::There { asks, .. } => asks.as_ref().is_none_or(|now| now.prompt == q.asks.prompt),
        At::Run(..) => false,
    };
    now && at.elapsed() < SETTLES
}

/// What a click lands on, by its number.
enum Click { Item(String), Choice(usize), Send, Terminal, Open }

/// What was read of an agent: its state, its question, and the words begun for that one before.
#[derive(Clone, Debug, PartialEq)]
struct Seen { state: State, asks: Option<sub::Question>, words: String }

type Read = HashMap<String, Seen>;

/// An answer of your own, and what of it is kept in its file.
#[derive(Default)]
pub(super) struct Typed {
    pub(super) words: Composer,
    pub(super) kept: String,
    /// another mallee's words came into these, and all of them were not yet on the screen at once
    joined: bool,
}

impl Typed {
    /// Written down, never over words another mallee kept there since: those come first, then these. Whether there were any.
    pub(super) fn keep(&mut self, file: &Path) -> Result<bool, String> {
        if self.words.text == self.kept { return Ok(false); }
        let there: String = drafts::kept(file);
        let theirs = !there.is_empty() && there != self.kept && there != self.words.text;
        if theirs {
            self.joined = true;
            self.words.set(if self.words.text.is_empty() { there } else { format!("{there}\n{}", self.words.text) });
        }
        drafts::keep(file, &self.words.text).map_err(|e| format!("Your answer is not kept: {e}"))?;
        self.kept.clone_from(&self.words.text);
        Ok(theirs)
    }
}

/// The words begun for this very question: its id tells it from another in the same words.
fn words_file(p: &Pane, q: &sub::Question) -> Option<PathBuf> {
    let id = q.request.as_ref().or(q.asks.prompt.as_ref()).filter(|id| !id.is_empty())?;
    let whose = format!("{} {}", if p.agent_session.is_empty() { &p.conv } else { &p.agent_session }, p.id);
    Some(mallee::config_file("page-drafts").join(format!("inbox-{}", drafts::note_file(Path::new(&whose), &format!("{id}\0{}", q.asks.text)))))
}

fn same(a: &sub::Question, b: &sub::Question) -> bool {
    a.request == b.request && asks::same(&a.asks, &b.asks)
}

/// The row that takes words of your own, from 0: the agent's own, else one after its choices.
fn own_row(agent: &str, q: &sub::Question) -> Option<usize> {
    let key = asks::own_key(&q.asks, agent);
    if asks::takes_note(&q.asks) || !q.custom && key.is_none() { return None; }
    let n = q.asks.options.len();
    Some(key.and_then(|k| k.parse::<usize>().ok()).filter(|k| (1..=n).contains(k)).map_or(n, |k| k - 1))
}

const STRAY: &str = "Words aren't taken here: ↑↓ choose an answer";

#[derive(Default)]
struct Inbox {
    items: Vec<Item>,
    listed: Option<Instant>,
    /// the one in hand, by its key; none for the first that waits
    open: Option<String>,
    read: Read,
    reading: Option<JoinHandle<Read>>,
    polled: Option<Instant>,
    /// the question drawn last, whose, and how far it was shown (its cells)
    shown: Option<(String, sub::Question)>,
    pick: Option<usize>,
    /// letters were typed, which nothing here takes: no digit and no ↵ among them answers, till an arrow or ⌃L
    stray: bool,
    ticks: Vec<bool>,
    /// the pick or the words are yours, not only what the agent's cursor stood on
    mine: bool,
    /// the question on the screen went by itself, with what became of what you did in it, and another took its place or
    /// you had begun something: until you turn to the one now in hand yourself (⌃L or a click) no other key is for it.
    /// (Not arrows: they come in runs, and choose.)
    gone: Option<&'static str>,
    /// the one whose answer is on its way left the hand by itself
    passed: bool,
    /// an answer to the one in hand came back with this
    failed: Option<String>,
    /// that key may have gone all the same, and be read late: no other goes till a row is chosen again, or the words are others
    refused: bool,
    /// `gone` stood on the screen: what was pressed before it did was still meant for the one that went
    gone_seen: bool,
    /// the row for words of your own, and the file they are kept in
    own: Option<usize>,
    file: Option<PathBuf>,
    typed: HashMap<PathBuf, Typed>,
    /// the words in the field did not stand on the screen yet as they are: another mallee's came in, or there is no room
    unseen: bool,
    /// a box was ticked here: the agent's own ticks are no answer of yours
    ticked: bool,
    /// the choices that stood on the screen as it was drawn last
    seen: Vec<usize>,
    sending: Option<(String, sub::Question, mpsc::Receiver<Result<String, String>>)>,
    sent: HashMap<String, (sub::Question, Instant)>,
    /// what it said last without being asked: the next key takes it off
    told: String,
    q: crate::Question,
    clicks: Vec<Click>,
    /// the question in hand is cut, and where it is answered: for the hint line
    more: bool,
    way: Way,
}

impl Inbox {
    /// Whom to read: who waits, and who was answered just now, though not listed: its next question lists it again.
    fn to_read(&self, app: &App) -> Vec<Pane> {
        let listed = |id: &str| self.items.iter().any(|i| i.waits() && i.key == id);
        self.items.iter().filter(|i| i.waits()).filter_map(|i| match &i.at { At::Here(p) => Some((**p).clone()), _ => None })
            .chain(app.sidebar.panes.iter().filter(|p| self.sent.contains_key(&p.id) && !listed(&p.id)).cloned()).collect()
    }

    fn waiting(&self) -> Vec<&Item> { self.items.iter().filter(|i| i.waits()).collect() }

    /// The one in hand: the one opened while it waits, else the first that does.
    fn in_hand(&self) -> Option<&Item> {
        let waiting = self.waiting();
        waiting.iter().find(|i| Some(&i.key) == self.open.as_ref()).or(waiting.first()).copied()
    }

    fn ask(&self, item: &Item) -> Ask {
        match &item.at {
            At::Here(p) => match self.read.get(&p.id) {
                None => Ask::Reading,
                Some(Seen { asks: Some(q), .. }) => Ask::Asked(Box::new(q.clone())),
                Some(Seen { state: State::Waiting, .. }) => Ask::Unseen,
                Some(_) => Ask::MovedOn,
            },
            At::There { asks: Some(a), .. } =>
                Ask::Asked(Box::new(sub::Question { custom: asks::own_key(a, &item.agent).is_some(), asks: a.clone(), request: None })),
            _ => Ask::Unseen,
        }
    }

    fn next(&mut self, app: &mut App) {
        // the one that came in its place is the next one
        if self.gone.take().is_some() {
            self.heard(app);
            if let Some(key) = self.in_hand().map(|i| i.key.clone()) { self.take_up(key); }
            return;
        }
        let waiting = self.waiting();
        let at = self.in_hand().and_then(|i| waiting.iter().position(|w| w.key == i.key));
        match at {
            Some(at) if waiting.len() > 1 => {
                let next = waiting[(at + 1) % waiting.len()].key.clone();
                self.take_up(next);
            }
            Some(_) => app.session.note = "Nothing else waits on you".into(),
            None => app.session.note = "Nothing waits on you".into(),
        }
    }

    fn opens(&self) -> Did { self.in_hand().or(self.items.first()).map_or(Did::Passed, Item::opens) }

    /// Enter where there is no question to answer: the run, or what ended; never past one still being read.
    fn opens_other(&self) -> Did {
        if self.in_hand().is_some_and(|i| !matches!(i.at, At::Run(..))) { Did::Kept } else { self.opens() }
    }

    fn terminal(&self) -> Did {
        match self.in_hand().map(|i| &i.at) {
            Some(At::Here(p)) => Did::Terminal { at: None, pane: p.id.clone() },
            Some(At::There { target, pane, .. }) => Did::Terminal { at: Some(target.clone()), pane: pane.clone() },
            _ => Did::Passed,
        }
    }

    /// What Enter would send, by number: the pick, or every box ticked.
    fn chosen(&self) -> Vec<u64> {
        if self.ticks.is_empty() { return self.pick.map(|i| i as u64 + 1).into_iter().collect(); }
        self.ticks.iter().enumerate().filter(|(_, on)| **on).map(|(i, _)| i as u64 + 1).collect()
    }

    /// Whether that may let the agent go ahead. Words of your own are taken as if.
    fn grants(&self, a: &Asks) -> bool { self.pick == self.own || self.chosen().iter().any(|&n| sub::grants(a, n)) }

    /// The question drawn last, while it is the one that is asked; else the pick goes, and the note says so.
    fn still(&mut self, app: &mut App) -> Option<(Item, sub::Question)> {
        let (key, was) = self.shown.as_ref()?;
        let item = self.items.iter().find(|i| i.key == *key && i.waits());
        if let Some(item) = item && let Ask::Asked(now) = self.ask(item) && same(was, &now) { return Some((item.clone(), was.clone())); }
        self.dropped(app);
        None
    }

    /// The question in hand is no longer asked: nothing that was meant for it goes to another.
    fn dropped(&mut self, app: &mut App) {
        let mine = std::mem::take(&mut self.mine);
        // (with nothing begun too: "1" and Enter can be on their way in the fingers)
        if !mine && self.in_hand().is_some() { self.gone = self.gone.or(Some("nothing was sent")); }
        self.gone_seen = false;
        if mine {
            let words = self.file.as_ref().filter(|_| self.pick == self.own).and_then(|f| self.typed.get(f)).map(|t| sub::on_one_row(&t.words.text)).filter(|w| !w.is_empty());
            // (what is known of an answer that was tried stands, and is never said to be nothing)
            let failed = self.failed.take();
            let became = if failed.is_some() { "see below how your answer went" } else if words.is_some() { "your words are kept" } else { "nothing was sent" };
            self.gone = Some(became);
            app.session.note = failed.unwrap_or_else(|| words.map_or(CHANGED.into(), |w| format!("{CHANGED} Your words were: {w}")));
        }
        self.let_go();
    }

    /// Whatever comes in hand next is drawn before a key counts for it.
    fn let_go(&mut self) {
        (self.shown, self.pick, self.own, self.file, self.failed) = (None, None, None, None, None);
        self.mine = false;
        self.ticks.clear();
    }

    /// Goes to one that waits, as the person said.
    fn take_up(&mut self, key: String) {
        self.let_go();
        (self.open, self.gone, self.passed) = (Some(key), None, false);
    }

    /// Nothing was chosen in it here: Enter alone sends nothing.
    fn unchosen(&self) -> bool { self.pick.is_none() || !self.ticks.is_empty() && !self.ticked && self.pick != self.own }

    fn too_soon(&mut self, app: &mut App) -> bool {
        if !self.q.too_soon() { return false; }
        // (words of your own keep their field)
        if !self.typing() { self.pick = None; }
        app.session.note = crate::CHOOSE_ONE.into();
        true
    }

    fn choose(&mut self, app: &mut App, i: usize) {
        if self.way != Way::Here || self.still(app).is_none() { return; }
        // (what a cut or covered list doesn't show can't be picked by its number)
        if !self.seen.contains(&i) || self.too_soon(app) { return; }
        if self.pick_to(i) && Some(i) != self.own && let Some(on) = self.ticks.get_mut(i) { (*on, self.ticked) = (!*on, true); }
    }

    /// The pick on a row that is there.
    fn pick_to(&mut self, i: usize) -> bool {
        let rows = self.shown.as_ref().map_or(0, |(_, q)| q.asks.options.len()).max(self.own.map_or(0, |i| i + 1));
        if i < rows { (self.pick, self.mine, self.refused) = (Some(i), true, false); }
        i < rows
    }

    fn step(&mut self, app: &mut App, down: bool) {
        if self.way != Way::Here || self.still(app).is_none() || self.too_soon(app) { return; }
        match self.pick {
            Some(i) if down => { self.pick_to(i + 1); }
            Some(i) => { self.pick_to(i.saturating_sub(1)); }
            None => { self.pick_to(0); }
        }
    }

    fn heard(&mut self, app: &mut App) {
        let told = std::mem::take(&mut self.told);
        if !told.is_empty() && app.session.note == told { app.session.note.clear(); }
    }

    fn typing(&self) -> bool { self.file.is_some() && self.pick == self.own }

    /// A change to the words in the field, kept at once.
    fn edit(&mut self, app: &mut App, change: impl FnOnce(&mut Composer)) {
        if self.still(app).is_none() { return; }
        let Some(file) = &self.file else { return };
        let Some(typed) = self.typed.get_mut(file) else { return };
        let was = typed.words.text.clone();
        change(&mut typed.words);
        self.mine = true;
        self.refused &= typed.words.text == was;
        match typed.keep(file) {
            Ok(false) => {}
            Ok(true) => {
                self.unseen = true;
                app.session.note = "Another mallee kept words for this too: both are here now".into();
            }
            Err(e) => app.session.note = e,
        }
    }

    /// The answer on its way, to the question that was drawn and no other: it is read again there before a key is sent.
    fn send(&mut self, app: &mut App) -> Did {
        if self.sending.is_some() {
            app.session.note = "An answer is still on its way".into();
            return Did::Kept;
        }
        if app.stood_still() {
            self.pick = None;
            app.session.note = crate::STOOD.into();
            return Did::Kept;
        }
        let Some((item, q)) = self.still(app) else { return Did::Kept };
        match way(&item, &q) {
            Way::Here => {}
            Way::Thread => return item.opens(),
            Way::Terminal => return self.terminal(),
        }
        // (an Enter held, or pressed twice: what it would send again, the agent could take for its next question)
        if self.refused {
            // (its agent hasn't taken an answer yet, this one or the one before)
            let held = self.failed.as_ref().is_some_and(|why| why.ends_with(crate::asks::ANSWERED));
            app.session.note = if held { crate::asks::ANSWERED } else { crate::LOOK_AGAIN }.into();
            return Did::Kept;
        }
        if self.too_soon(app) { return Did::Kept; }
        let Some(pick) = self.pick.filter(|_| !self.unchosen()) else {
            app.session.note = "Choose an answer first".into();
            return Did::Kept;
        };
        let own = self.own == Some(pick);
        let there = matches!(item.at, At::There { .. });
        if own && there { return self.terminal(); }
        if own && self.file.is_none() { return item.opens(); }
        let chosen = self.chosen();
        let typed = self.file.as_ref().filter(|_| own).and_then(|f| self.typed.get(f)).map(|t| t.words.text.clone());
        let stop = if typed.as_ref().is_some_and(|w| w.trim().is_empty()) { Some("Type your answer first") }
            else if own && self.unseen && self.file.as_ref().and_then(|f| self.typed.get(f)).is_some_and(|t| t.joined) { Some("Another mallee's words are in it too, and not all in sight: make it shorter first") }
            else if own && self.unseen { Some("Your answer is not all in sight yet") }
            else if chosen.is_empty() { Some("Choose at least one") }
            else if !self.q.whole.get() && self.grants(&q.asks) { Some("Read all of it before you say yes") }
            else if !own && self.ticks.is_empty() && !self.seen.contains(&pick) { Some("That choice is out of sight") }
            else { None };
        if let Some(why) = stop {
            app.session.note = why.into();
            return Did::Kept;
        }
        let (tx, rx) = mpsc::channel();
        let (news, root) = (app.session.tx.clone(), app.checkout().to_string_lossy().into_owned());
        let (key, shown, ticks, file) = (item.key.clone(), q.clone(), self.ticks.clone(), self.file.clone().filter(|_| own));
        (self.failed, self.passed) = (None, false);
        self.sending = Some((key.clone(), q, rx));
        std::thread::spawn(move || {
            let said = format!("Sent to {} on {}", item.agent, item.host);
            let sent = match (&item.at, typed) {
                (At::Here(p), Some(words)) => sub::answer_shown(p, &shown, ticks, Reply::Words(words.clone())).map(|()| {
                    // (not what another mallee wrote there meanwhile)
                    if let Some(file) = file && drafts::kept::<String>(&file) == words { let _ = drafts::keep(&file, &String::new()); }
                }),
                (At::Here(p), None) => sub::answer_shown(p, &shown, ticks, Reply::Choices(chosen)),
                (At::There { target, pane, .. }, _) => match (&chosen[..], &shown.asks.prompt) {
                    (&[n], Some(id)) if asks::quick_choice(&shown.asks, &item.agent, n) =>
                        mallee::alone::ask(target, &root, "inbox-answer", &[pane, id, &n.to_string()]).map(|_| ()),
                    _ => Err("Answer this one in its terminal. Nothing was sent.".into()),
                },
                (At::Run(..), _) => Err("Open the run to answer. Nothing was sent.".into()),
            }.map(|()| said);
            // the page may have gone: then the thread's own line says how it went
            if let Err(mpsc::SendError(sent)) = tx.send(sent) { let _ = news.send(mallee::session::Msg::InboxAnswered(key, sent)); }
        });
        Did::Kept
    }

    /// What came of the answer on its way, and whether the question in hand is still asked. Whether to draw again.
    fn follow(&mut self, app: &mut App) -> bool {
        let mut news = false;
        if let Some(said) = self.sending.as_ref().and_then(|(.., rx)| match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("It is not known whether your answer went. Look before you answer again.".into())),
            Ok(said) => Some(said),
        }) && let Some((key, q, _)) = self.sending.take() {
            news = true;
            self.polled = None;
            if said.is_ok() {
                if let Some(file) = self.file.as_ref().filter(|_| self.shown.as_ref().is_some_and(|(k, _)| *k == key) && self.pick == self.own) { self.typed.remove(file); }
                // the next one comes with nothing chosen: a second Enter is not for it
                if self.shown.as_ref().is_some_and(|(k, _)| *k == key) { self.let_go(); }
                self.sent.insert(key, (q, Instant::now()));
                self.items.retain(|i| !hidden(&self.sent, &self.read, i));
                app.refresh_inbox();
            }
            else if self.passed || self.shown.as_ref().is_some_and(|(k, _)| *k == key) {
                (self.mine, self.failed) = (true, said.as_ref().err().cloned());
                // another was drawn in its place meanwhile: the keys that follow are not for that one
                if std::mem::take(&mut self.passed) { self.dropped(app); }
                // (words of your own keep their field, and the letters that follow are theirs)
                else {
                    self.refused = true;
                    self.q.up.set(None);
                    if !self.typing() { self.pick = None; }
                }
            }
            app.session.note = said.unwrap_or_else(|e| e);
        }
        self.sent.retain(|_, (_, at)| at.elapsed() < SETTLES);
        if self.shown.is_some() && !self.on_its_way() && self.still(app).is_none() { news = true; }
        news
    }

    /// The one drawn last is the one whose answer is on its way.
    fn on_its_way(&self) -> bool { self.sending.is_some() && self.sending.as_ref().map(|(k, ..)| k) == self.shown.as_ref().map(|(k, _)| k) }

    fn page_by(&self, down: bool) {
        let (at, by) = (self.q.offset.get(), self.q.page.get().max(1));
        self.q.offset.set(if down { (at + by).min(self.q.overflow.get()) } else { at.saturating_sub(by) });
    }

    fn click_at(&mut self, app: &App, at: Rect, what: Click) {
        hit(app, at.x, at.y, at.width, at.height, Hit::Page(self.clicks.len() as u32));
        self.clicks.push(what);
    }

    /// Another in the list, in two rows, a rule over it.
    fn entry(&mut self, app: &App, frame: &mut Frame, at: Rect, item: &Item, next: bool) {
        let Rect { x, y, width: w, .. } = at;
        put(frame, x, y + 1, w, Line::styled("─".repeat(w as usize), branch()));
        let right = if next { keys(app, &[("ctrl-l", "next")]) } else { Line::styled(item.age(), HOME_META) };
        let rw = right.width() as u16;
        let room = w.saturating_sub(rw + 2) as usize;
        let mut line = item.marks();
        line.push(Span::styled(cut(&item.title, room.saturating_sub(4)), HOME_TEXT.bold()));
        put(frame, x, y + 2, w, Line::from(line));
        put(frame, x + w.saturating_sub(rw), y + 2, rw.min(w), right);
        let about = match &item.at { At::Run(_, words) => sub::on_one_row(words), _ => format!("{} · {}", item.place, item.whose()) };
        put(frame, x + 4, y + 3, w.saturating_sub(4), Line::styled(cut(&about, w.saturating_sub(4) as usize), HOME_META));
        self.click_at(app, Rect { x, y: y + 2, width: w, height: 2 }, Click::Item(item.key.clone()));
    }

    /// The question in hand, from `at` down, `foot` rows of it wanted for what follows. The row after it.
    fn question(&mut self, app: &App, frame: &mut Frame, at: Rect, foot: u16, item: &Item, wide: bool) -> u16 {
        let Rect { x, mut y, width: w, .. } = at;
        let end = at.bottom();
        let ask = self.ask(item);
        self.q.air.set(if wide { 2 } else { 0 });
        let (mut heading, mut text, mut tail, mut choices) = (None, vec![], None, vec![]);
        let mut approval = false;
        if let Ask::Asked(q) = &ask {
            let same = self.shown.as_ref().is_some_and(|(key, was)| *key == item.key && same(was, q));
            approval = sub::leave(&q.asks);
            if !same {
                self.passed |= self.on_its_way();
                self.q = crate::Question { air: std::cell::Cell::new(self.q.air.get()), ..Default::default() };
                self.own = own_row(&item.agent, q);
                self.ticks.clone_from(&q.asks.ticked);
                (self.mine, self.unseen, self.refused, self.ticked) = (false, false, false, false);
                self.file = match &item.at { At::Here(p) if self.own.is_some() && self.ticks.is_empty() && way(item, q) == Way::Here => words_file(p, q), _ => None };
                // nothing is chosen for you, whatever its agent has marked and however you came to it
                self.pick = None;
                if let (Some(file), At::Here(p)) = (&self.file, &item.at) {
                    let kept = || self.read.get(&p.id).map_or(String::new(), |r| r.words.clone());
                    // (words begun for it stand in their row)
                    self.typed.entry(file.clone()).or_insert_with(|| {
                        let mut t = Typed { kept: kept(), ..Default::default() };
                        t.words.set(t.kept.clone());
                        t
                    });
                }
            } else if self.q.read.get().0 != w || self.shown.as_ref().is_some_and(|(_, was)| was.asks.text != q.asks.text) {
                // laid out anew: as many rows are not the same rows
                self.q.read.set((w, 0));
                if !self.q.whole.get() { self.q.offset.set(0); }
            }
            self.shown = Some((item.key.clone(), (**q).clone()));
            self.way = way(item, q);
            self.q.pick = Some(self.pick.unwrap_or(usize::MAX));
            let mut a = q.asks.clone();
            if self.way != Way::Here { (a.options, a.notes, a.ticked) = Default::default(); }
            self.q.ticks = (!a.ticked.is_empty()).then(|| self.ticks.clone());
            if let Some(own) = self.own.filter(|_| self.way == Way::Here) {
                let begun = self.file.as_ref().and_then(|f| self.typed.get(f)).filter(|t| !t.words.text.trim().is_empty() && self.pick != self.own);
                let there = match (&self.file, &item.at) { (Some(_), _) => "", (None, At::There { .. }) => " in its terminal", _ => " in its thread" };
                let label = begun.map_or_else(|| format!("Tell {} something else{there}…", item.agent), |t| crate::view::cut(&sub::on_one_row(&t.words.text), w as usize - 12));
                if own < a.options.len() { a.options[own] = label; } else { a.options.push(label); }
            }
            // its words two columns in, the choices from the edge: their mark stands there
            let lay = |w: u16| question_body(&self.q, &a, None, w, crate::tui::Notes::All, usize::MAX);
            let blank = |l: &Line| l.to_string().trim().is_empty();
            choices = lay(w);
            let n = question_text(&choices);
            choices.drain(..(n + 1).min(choices.len()));
            while choices.last().is_some_and(|(l, _)| blank(l)) { choices.pop(); }
            text = lay(w - 2);
            let n = question_text(&text);
            text.truncate(n);
            while text.last().is_some_and(|(l, _)| blank(l)) { text.pop(); }
            let said = sub::drawn(&q.asks.text);
            let mut lines = said.lines().map(str::trim).filter(|l| !l.is_empty());
            let (first, last) = (lines.next(), lines.next_back());
            let is = |row: Option<&(Line, Option<Hit>)>, line: Option<&str>| row.is_some_and(|(l, _)| Some(l.to_string().trim()) == line);
            // its first line stands over it where one row holds it all, and the line that asks right over the choices
            if is(text.first(), first) { heading = Some(text.remove(0).0); }
            if approval && last.is_some_and(|l| l.ends_with('?')) && is(text.last(), last) { tail = text.pop(); }
            while text.last().is_some_and(|(l, _)| blank(l)) { text.pop(); }
            while text.first().is_some_and(|(l, _)| blank(l)) { text.remove(0); }
        } else {
            self.passed |= self.on_its_way();
            self.let_go();
            (self.way, self.q) = (Way::Here, Default::default());
        }

        let whose = |mut line: Vec<Span<'static>>| {
            line.extend([Span::styled(item.agent.clone(), HOME_TEXT.bold()), Span::styled(format!(" · {}   ·   {}", item.host, item.place), HOME_META)]);
            Line::from(line)
        };
        let heading = heading.unwrap_or_else(|| Line::styled(cut(&item.title, w.saturating_sub(2) as usize), HOME_TEXT.bold()));
        if wide {
            let age = Line::styled(item.age(), HOME_META);
            let aw = age.width() as u16;
            let mut line = item.marks();
            line.push(Span::styled(cut(&item.title, (w / 2) as usize), HOME_TEXT.bold()));
            line.push(Span::styled(format!("    {}", item.whose()), HOME_META));
            put(frame, x, y, w.saturating_sub(aw + 2), Line::from(line));
            put(frame, x + w - aw.min(w), y, aw, age);
            put(frame, x + 4, y + 1, w.saturating_sub(4), Line::styled(item.place.clone(), HOME_META));
            if matches!(ask, Ask::Asked(_)) { put(frame, x + 2, y + 3, w - 2, heading); y += 5; } else { y += 3; }
        } else {
            put(frame, x, y, 2, Line::from(crate::sidebar::state_mark(item.state)));
            put(frame, x + 2, y, w - 2, heading);
            put(frame, x + 2, y + 1, w - 2, if matches!(item.at, At::Run(..)) { Line::styled(item.whose(), HOME_META) } else { whose(item.marks()) });
            y += 3;
        }

        let Ask::Asked(q) = &ask else {
            let says = match (&item.at, &ask) {
                (At::Run(_, words), _) => sub::on_one_row(words),
                (_, Ask::Reading) => "Reading the question…".into(),
                (_, Ask::MovedOn) => format!("{} has gone on: it asks nothing now.", item.agent),
                (At::There { .. }, _) => format!("{} waits for you in its own terminal.", item.agent),
                _ => format!("{} waits for you in its thread.", item.agent),
            };
            if y >= end { return end; }
            put(frame, x + 2, y, w - 2, Line::styled(cut(&says, w as usize - 2), HOME_META));
            if matches!(ask, Ask::Unseen) && y + 2 < end {
                let what = if matches!(item.at, At::Run(..)) { "Open the run" } else { "Open it" };
                self.button(app, frame, Rect { x: x + 2, y: y + 2, width: w - 2, height: 1 }, &app.keys.button(what, "o"), Click::Open);
                return y + 3;
            }
            return y + 1;
        };

        // the text, a blank row, the line that asks, the choices, and what sends the answer
        for (line, _) in &mut text {
            if approval {
                // a command in plain letters on a ground of its own
                let plain = |s: Style| if s == Style::new().bold() { HOME_TEXT } else { s };
                line.style = plain(line.style);
                for s in &mut line.spans { s.style = plain(s.style); }
            }
            *line = set_in(std::mem::take(line), w, approval);
        }
        let mut under: Vec<(Line<'static>, Option<Hit>)> = vec![];
        if !text.is_empty() { under.push((Line::default(), None)); }
        if let Some((line, _)) = tail {
            under.push((set_in(line, w, false), None));
            if wide { under.push((Line::default(), None)); }
        }
        under.append(&mut choices);
        // the field for words of your own stands in what sends them
        let field = self.file.as_ref().filter(|_| self.pick.is_some() && self.pick == self.own).and_then(|f| self.typed.get(f))
            .map(|t| t.words.layout(w as usize - 6));
        let joined = field.is_some() && self.file.as_ref().and_then(|f| self.typed.get(f)).is_some_and(|t| t.joined);
        let lines = field.as_ref().map_or(0, |(rows, _)| rows.len().clamp(1, if joined { 10 } else { 4 }) as u16);
        let (large, small) = (5 + lines, 2 + lines.min(1));
        let mut card = if self.way != Way::Here { 2 } else if !self.unchosen() { large } else { 0 };
        let mut avail = end.saturating_sub(y + foot) as usize;
        let need = |card: u16, text: usize| under.len() + card as usize + text;
        if card == large && need(large, text.len()) > avail { card = small; }
        if need(card, text.len().min(4)) > avail { avail = end.saturating_sub(y) as usize; }
        let mut room = avail.saturating_sub(need(card, 0));
        // where the choices leave the text no two rows, all of it goes by together
        if need(card, 0) > avail || text.len() > room && room < 3 {
            text.append(&mut under);
            room = avail.saturating_sub(card as usize);
        }
        let total = text.len();
        let win = if total <= room { total } else { room.saturating_sub(1) };
        let max = total - win;
        let skip = self.q.offset.get().min(max);
        self.q.offset.set(skip);
        self.q.overflow.set(max);
        self.q.page.set(win.saturating_sub(1));
        let covered = crate::view::covered(app, frame.area().width);
        if covered || app.overlay != crate::Overlay::None { self.q.up.set(None); }
        if !covered {
            let read = self.q.read.get().1;
            let read = if skip <= read { read.max(skip + win) } else { read };
            self.q.read.set((w, read));
            if read >= total { self.q.whole.set(true); }
        }
        let whole = self.q.whole.get();
        self.more = max > 0;
        let mut rows: Vec<_> = text.into_iter().skip(skip).take(win).collect();
        if max > 0 {
            let left = total - skip - win;
            let says = if left > 0 { Line::styled(format!("{} · {}", more_lines(left), app.keys.hint("pgdn", "shows all")), AMBER) }
                else { Line::styled(format!("All {total} lines shown · {}", app.keys.hint("pgup", "goes back")), HOME_META) };
            rows.push((set_in(says, w, approval), None));
        }
        rows.append(&mut under);
        for (mut line, target) in rows {
            if y >= end { return end; }
            if let Some(Hit::Answer(n)) = target {
                // a yes is only to what was shown whole
                if !whole && sub::grants(&q.asks, n) { for s in &mut line.spans { s.style = s.style.fg(Color::DarkGray); } }
                if let Some(mark) = line.spans.first_mut().filter(|s| s.content.starts_with('❯')) { mark.content = mark.content.replacen('❯', "▌", 1).into(); }
                self.click_at(app, Rect { x, y, width: w, height: 1 }, Click::Choice(n as usize - 1));
                if !covered {
                    self.seen.push(n as usize - 1);
                    if self.q.up.get().is_none() { self.q.up.set(Some(Instant::now())); }
                }
            }
            put(frame, x, y, w, line);
            y += 1;
        }
        if field.is_some() { self.unseen = true; }
        if card == 0 || y + card > end { return y; }
        y += 1;
        if self.way != Way::Here {
            let (says, what) = if self.way == Way::Terminal { (app.keys.button("Answer in Terminal", "ctrl-\\"), Click::Terminal) }
                else { (app.keys.button("Answer in its thread", "o"), Click::Open) };
            self.button(app, frame, Rect { x: x + 2, y, width: w - 2, height: 1 }, &says, what);
            return y + 1;
        }
        if self.unchosen() { return y; }
        let big = card == large;
        for row in 0..card - 1 { put(frame, x, y + row, w, filled(Line::default(), w as usize, CARD)); }
        let going = self.sending.as_ref().is_some_and(|(key, ..)| *key == item.key);
        let ready = whole || !self.grants(&q.asks) || self.pick == self.own && self.file.is_none();
        let key = |k: KeyCode, does: &str| app.keys.questions.hint(&app.keys, k, does);
        // words of your own that this page can't take are written where it leads
        let elsewhere = self.pick == self.own && self.file.is_none();
        let enter = key(KeyCode::Enter, "");
        let send = format!("{} {}", enter.as_str(), if elsewhere { "Open it" } else { "Send answer" });
        let mut right = if going { Line::styled(format!("Sending to {}…", item.agent), HOME_META) }
            else if ready { Line::from(vec![Span::styled("↑↓ change  ", HOME_META), button(&send)]) }
            else { Line::styled(key(KeyCode::PageDown, "shows the rest first"), AMBER) };
        right.spans.iter_mut().for_each(|s| if s.style.bg.is_none() { s.style = right.style.patch(s.style).bg(CARD); });
        let rw = (right.width() as u16).min(w - 4);
        let (title, top, sends) = if big { (y + 1, y + 2, y + 2 + lines) } else { (y + lines.min(1), y, y + lines.min(1)) };
        let room = (w as usize).saturating_sub(4 + if big { 0 } else { rw as usize + 2 });
        let whom = format!("{} on {}", item.agent, item.host);
        let chosen = self.chosen();
        let says: String = if elsewhere { "Your own answer is written there".into() }
            else if self.pick == self.own { format!("Your own answer to {whom}") }
            else if chosen.len() > 1 { format!("Send {} answers to {whom}?", chosen.len()) }
            else if let Some(option) = chosen.first().and_then(|n| q.asks.options.get(*n as usize - 1)) {
                let words = sub::on_one_row(mallee::transcript::recommended(option).0);
                format!("Send “{}” to {whom}?", cut(&words, room.saturating_sub(Span::raw(&whom).width() + 12).max(8)))
            } else { "Choose at least one".into() };
        put(frame, x + 2, title, room as u16, Line::styled(cut(&says, room), HOME_TEXT.bg(CARD).bold()));
        if let Some((rows, (row, col))) = field {
            let room = if big { lines as usize } else { 1 };
            let whole = rows.len() <= room;
            let first = (row + 1).saturating_sub(room);
            put(frame, x + 2, top, 2, Line::styled("›", Style::new().fg(accent()).bg(CARD)));
            for (i, line) in rows.into_iter().skip(first).take(room).enumerate() { put(frame, x + 4, top + i as u16, w - 6, Line::styled(line, HOME_TEXT.bg(CARD))); }
            if !covered && !going && app.overlay == crate::Overlay::None && app.left_at.is_none() && (app.right.is_none() || app.on_agent) {
                frame.set_cursor_position((x + 4 + col as u16, top + (row - first) as u16));
            }
            self.unseen = covered || joined && !whole;
            if joined && !self.unseen && let Some(t) = self.file.as_ref().and_then(|f| self.typed.get_mut(f)) { t.joined = false; }
        }
        if big { put(frame, x + 2, sends, w - 4 - rw, Line::styled(if wide { "Only the selected answer will be sent." } else { "Only this answer." }, HOME_META.bg(CARD))); }
        put(frame, x + w - 2 - rw, sends, rw, right);
        if ready && !going {
            let bw = (Span::raw(&send).width() as u16 + 2).min(rw);
            self.click_at(app, Rect { x: x + w - 2 - bw, y: sends, width: bw, height: 1 }, Click::Send);
        }
        y + card - 1
    }

    fn button(&mut self, app: &App, frame: &mut Frame, at: Rect, says: &str, what: Click) {
        let line = Line::from(button(says));
        let at = Rect { width: at.width.min(line.width() as u16), ..at };
        put(frame, at.x, at.y, at.width, line);
        self.click_at(app, at, what);
    }

    fn paint(&mut self, app: &App, frame: &mut Frame, area: Rect, items: &[Item], open: Option<usize>) {
        let Rect { x, y, width: w, .. } = area;
        let wide = w >= 90 && area.height >= 24;
        let end = area.bottom();
        let waiting = items.iter().filter(|i| i.waits()).count();
        let bold = |s: &'static str| Span::styled(s, HOME_TEXT.bold());
        let Some(at) = open else {
            put(frame, x, y, w, Line::from(bold("Nothing waits on you")));
            self.says_gone(app, frame, Rect { y: y + 1, height: area.height.saturating_sub(1).min(1), ..area }, false);
            return self.rest(app, frame, Rect { y: y + 1, height: area.height - 1, ..area }, items.iter().map(|i| (i, false)).collect());
        };
        let item = &items[at];
        let count = if !wide { format!("   {} of {waiting}", at + 1) } else if waiting == 1 { "   1 item".into() } else { format!("   {waiting} items") };
        put(frame, x, y, w, Line::from(vec![bold("Waiting on you"), Span::styled(count, HOME_META)]));
        let right = if !wide { Line::styled(item.age(), HOME_META) } else if waiting > 1 { keys(app, &[("ctrl-l", "next waiting")]) } else { Line::default() };
        let rw = right.width() as u16;
        if w > rw + 30 { put(frame, x + w - rw, y, rw, right); }
        self.says_gone(app, frame, Rect { y: y + 1, height: area.height.saturating_sub(1).min(1), ..area }, true);
        let mut top = y + 2;
        if wide {
            put(frame, x, top, w, Line::styled("─".repeat(w as usize), branch()));
            top += 2;
        }
        // those after it first, as the key goes through them
        let others: Vec<_> = items[at + 1..waiting].iter().chain(&items[..at]).enumerate().map(|(n, i)| (i, n == 0))
            .chain(items[waiting..].iter().map(|i| (i, false))).collect();
        let foot = if others.is_empty() { 0 } else { ENTRY };
        let y = if top + 4 <= end { self.question(app, frame, Rect { x, y: top, width: w, height: end - top }, foot, item, wide) } else { end };
        self.rest(app, frame, Rect { y, height: end.saturating_sub(y), ..area }, others);
    }

    /// In the row under the title, for as long as keys do nothing: why, and what ends it.
    fn says_gone(&mut self, app: &App, frame: &mut Frame, at: Rect, another: bool) {
        let Some(became) = self.gone.filter(|_| at.height > 0) else { return };
        let key = app.keys.shown("ctrl-l");
        // (where nothing waits there is nothing to click)
        let (turn, what) = if another { (format!("{key} or a click"), " to answer this one") } else { (key, " to go on") };
        let whole = format!("That question is gone, {became} · {turn}{what}");
        let short = format!("It is gone, {became} · {turn}");
        let says = if Span::raw(&whole).width() <= at.width as usize { whole } else { short };
        put(frame, at.x, at.y, at.width, Line::styled(cut(&says, at.width as usize), AMBER));
        if !crate::view::covered(app, frame.area().width) && app.overlay == crate::Overlay::None { self.gone_seen = true; }
    }

    /// The others, as many as there is room for, and the machines whose agents can't be asked now.
    // ponytail: no scrolling; ⌃L goes through all that wait, and one that ended goes from the list once it is opened
    fn rest(&mut self, app: &App, frame: &mut Frame, area: Rect, others: Vec<(&Item, bool)>) {
        let (mut y, end) = (area.y, area.bottom());
        for (n, (item, next)) in others.iter().enumerate() {
            if y + ENTRY > end {
                if y + 1 < end { put(frame, area.x, y + 1, area.width, Line::styled(format!("{} more", others.len() - n), HOME_META)); }
                return;
            }
            self.entry(app, frame, Rect { y, ..area }, item, *next);
            y += ENTRY;
        }
        for m in app.world.iter().flat_map(|w| &w.standing.machines).filter(|m| m.name != "local" && m.answers == Some(false)) {
            if y + 1 >= end { return; }
            let says = format!("○ {0} offline   ·   You can read its threads, not answer, until {0} reconnects.", m.name);
            put(frame, area.x, y + 1, area.width, Line::styled(cut(&says, area.width as usize), HOME_META));
            y += 2;
        }
    }
}

pub(super) fn button(says: &str) -> Span<'static> { Span::styled(format!(" {says} "), Style::new().fg(Color::Black).bg(accent()).bold()) }

/// Two columns in, on the ground of a command where it is one.
fn set_in(mut line: Line<'static>, w: u16, command: bool) -> Line<'static> {
    line.spans.insert(0, Span::raw("  "));
    if command { filled(line, w as usize, CARD) } else { line }
}

/// The questions of the agents of this computer, off the screen's thread. Nothing is pressed.
fn read(panes: Vec<Pane>) -> Read {
    panes.into_iter().map(|p| {
        let (state, mut q) = sub::observe(&p);
        if let Some(q) = q.as_mut().filter(|q| q.request.is_none()) { q.asks.prompt = asks::pane_prompt(&p.id, &p.agent, &q.asks); }
        let words = q.as_ref().and_then(|q| words_file(&p, q)).map_or(String::new(), |f| drafts::kept(&f));
        (p.id, Seen { state, asks: q, words })
    }).collect()
}

#[cfg(test)]
pub(super) use tests::sample;

impl Page for Inbox {
    fn on_screen(&mut self, seen: &dyn Fn(Instant) -> Instant) { self.q.up.set(self.q.up.get().map(seen)); }
    #[cfg(test)]
    fn clock(&self) -> Option<Instant> { self.q.up.get() }

    fn draw(&mut self, app: &App, frame: &mut Frame, area: Rect) {
        self.clicks.clear();
        self.seen.clear();
        self.more = false;
        if area.width < 20 || area.height == 0 { return; }
        let open = self.in_hand().and_then(|i| self.items.iter().position(|o| o.key == i.key));
        // it stays in hand when a newer one comes
        if let Some(i) = open { self.open = Some(self.items[i].key.clone()); }
        let items = std::mem::take(&mut self.items);
        self.paint(app, frame, area, &items, open);
        self.items = items;
    }

    fn hints(&self, app: &App) -> (Line<'static>, Line<'static>) {
        let mut all = vec![];
        if self.more { all.push(("pgdn", "shows all")); }
        let item = self.in_hand();
        if item.is_some() && self.way == Way::Terminal { all.push(("ctrl-\\", "Terminal")); }
        if let Some(i) = item.or(self.items.first()).filter(|_| !self.typing()) { all.push(("o", match i.at { At::Run(..) => "open run", At::There { .. } => "open its terminal", At::Here(_) => "open thread" })); }
        let mut left = keys(app, &all);
        // (nothing is chosen yet: Enter alone sends nothing)
        if self.way == Way::Here && self.gone.is_none() && self.unchosen() && let Some((_, q)) = &self.shown {
            let key = |k| app.keys.questions.hint(&app.keys, k, "");
            let n = match q.asks.options.len().max(self.own.map_or(0, |i| i + 1)).min(9) { 1 => "1".into(), n => format!("1-{n}") };
            let choose = [Span::styled(format!("{n} or {}{}", key(KeyCode::Up), key(KeyCode::Down)), crate::view::home_key().bold()), Span::styled(if left.spans.is_empty() { " choose" } else { " choose  " }, HOME_META)];
            left.spans.splice(0..0, choose);
        }
        let waiting = self.waiting().len();
        if waiting > 1 {
            if !left.spans.is_empty() { left.push_span("  "); }
            left.spans.extend(keys(app, &[("ctrl-l", "")]).spans);
            left.push_span(Span::styled(format!("◆{waiting}"), AMBER));
        }
        if !left.spans.is_empty() { left.push_span("  "); }
        left.spans.extend(keys(app, &[("esc", "back")]).spans);
        let right = item.filter(|i| !matches!(i.at, At::Run(..))).map_or(Line::default(), |i| {
            let mut line = i.marks();
            line.extend([Span::styled(i.agent.clone(), HOME_TEXT.bold()), Span::styled(format!(" · {}", i.host), HOME_META)]);
            Line::from(line)
        });
        (left, right)
    }

    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did {
        if self.gone.is_none() { self.heard(app); }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let typing = self.typing();
        // answered, it can still be read, and left
        let going = self.on_its_way();
        match key.code {
            KeyCode::Char('l') if ctrl => { self.stray = false; self.next(app); return Did::Kept; }
            KeyCode::Char('\\' | '4') if ctrl && self.gone.is_none() => return self.terminal(),
            KeyCode::Char('u') if ctrl && typing && !going => { self.edit(app, Composer::clear); return Did::Kept; }
            KeyCode::Char('w') if ctrl && typing && !going => { self.edit(app, Composer::kill_word); return Did::Kept; }
            KeyCode::Char('j') if ctrl && typing && !going => { self.edit(app, |w| w.insert("\n")); return Did::Kept; }
            KeyCode::Enter if key.modifiers == KeyModifiers::SHIFT => {
                if typing && !going { self.edit(app, |w| w.insert("\n")); }
                return Did::Kept;
            }
            KeyCode::Esc => return Did::Passed,
            _ if !(key.modifiers - KeyModifiers::SHIFT).is_empty() => return Did::Passed,
            // meant for the one that went, whatever keys.toml makes of a letter
            _ if self.gone.is_some() => {
                if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) { self.page_by(key.code == KeyCode::PageDown); }
                return Did::Kept;
            }
            _ => {}
        }
        if self.stray && !typing && !going {
            if !matches!(key.code, KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown) {
                app.session.note = STRAY.into();
                return Did::Kept;
            }
            self.stray &= matches!(key.code, KeyCode::PageUp | KeyCode::PageDown);
        }
        // a letter is the field's while it has the keys, whatever it does elsewhere
        let does = app.keys.questions.action(key.code).filter(|_| !typing || !matches!(key.code, KeyCode::Char(_)));
        match does {
            Some(KeyCode::PageDown | KeyCode::PageUp) => self.page_by(does == Some(KeyCode::PageDown)),
            _ if going => app.session.note = "Your answer is on its way".into(),
            Some(KeyCode::Up | KeyCode::Down) => self.step(app, does == Some(KeyCode::Down)),
            Some(KeyCode::Enter) => return if self.shown.is_some() { self.send(app) } else { self.opens_other() },
            _ if typing => self.edit(app, |words| words.field_key(key.code)),
            Some(KeyCode::Char(' ')) if !self.ticks.is_empty() => if let Some(i) = self.pick { self.choose(app, i); },
            _ => match key.code {
                KeyCode::Char('o') => return self.opens(),
                KeyCode::Char('r') => app.refresh_inbox(),
                KeyCode::Char(c @ '1'..='9') => self.choose(app, c as usize - '1' as usize),
                KeyCode::Char(c) if c.is_alphabetic() && self.shown.is_some() => {
                    (self.stray, self.pick) = (true, None);
                    app.session.note = STRAY.into();
                }
                _ => return Did::Passed,
            },
        }
        Did::Kept
    }

    fn paste(&mut self, app: &mut App, text: &str) {
        if self.gone.is_some() { return; }
        // it goes to the field, and to none that is not on the screen
        if self.sending.is_none() && self.shown.is_some() && self.way == Way::Here && !self.typing() && self.too_soon(app) { return; }
        if self.sending.is_none() && self.file.is_some() && self.own.is_some_and(|i| self.seen.contains(&i)) && self.still(app).is_some() {
            self.pick = self.own;
            return self.edit(app, |words| words.insert(text));
        }
        // nor does an ↵ after it answer
        if self.shown.is_some() { (self.stray, self.pick) = (true, None); }
        app.session.note = "Nothing here takes a paste".into();
    }

    /// Words that could not be written down: the rest is kept as it is typed.
    fn unsaved(&self) -> bool { self.typed.values().any(|t| t.words.text != t.kept) }

    fn leave(&mut self, app: &mut App) -> bool {
        // (an answer on its way takes its own words from their file, once it went)
        for (file, typed) in &mut self.typed {
            if let Err(e) = typed.keep(file) {
                app.session.note = e;
                return false;
            }
        }
        // what came of an answer meanwhile is still said: nobody reads it here any more
        if self.sending.is_some() { self.follow(app); }
        true
    }

    fn click(&mut self, app: &mut App, n: u32) -> Did {
        // (one on what was drawn before the other went is for neither)
        if self.gone.is_some() && !self.gone_seen { return Did::Kept; }
        self.heard(app);
        self.stray = false;
        // it may have been aimed at a row of the other: it only turns to this one, or goes to the one clicked
        if self.gone.take().is_some() && !matches!(self.clicks.get(n as usize), Some(Click::Item(_))) { return Did::Kept; }
        match self.clicks.get(n as usize) {
            Some(Click::Item(key)) => match self.items.iter().find(|i| i.key == *key) {
                Some(i) if i.waits() => { let key = key.clone(); self.take_up(key); }
                Some(i) => return i.opens(),
                None => {}
            },
            Some(&Click::Choice(i)) if self.sending.is_none() => self.choose(app, i),
            Some(Click::Choice(_)) => app.session.note = "An answer is still on its way".into(),
            Some(Click::Send) => return self.send(app),
            Some(Click::Terminal) => return self.terminal(),
            Some(Click::Open) => return self.opens(),
            None => {}
        }
        Did::Kept
    }

    fn scroll(&mut self, _app: &mut App, down: bool) { self.page_by(down); }

    fn tick(&mut self, app: &mut App) -> (bool, Did) {
        let mut news = false;
        if app.session.dirty || self.listed.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.listed = Some(Instant::now());
            let mut now = list(app);
            now.retain(|i| !hidden(&self.sent, &self.read, i));
            if now != self.items { (self.items, news) = (now, true); }
        }
        if self.reading.as_ref().is_some_and(|j| j.is_finished()) && let Some(job) = self.reading.take()
            && let Ok(now) = job.join() && now != self.read { (self.read, news) = (now, true); }
        if self.reading.is_none() && self.polled.is_none_or(|t| t.elapsed() >= Duration::from_millis(1500)) {
            let panes = self.to_read(app);
            if !panes.is_empty() {
                self.polled = Some(Instant::now());
                self.reading = Some(std::thread::spawn(move || read(panes)));
            }
        }
        let before = app.session.note.clone();
        news |= self.follow(app);
        if app.session.note != before { self.told.clone_from(&app.session.note); }
        (news, Did::Kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_comments::{alone, app};

    const SUITE: &[&str] = &["Unit", "All", "Type something."];

    fn asked(id: &str, text: &str, options: &[&str]) -> sub::Question {
        let asks = Asks { prompt: Some(id.into()), text: text.into(), drawn: text.into(), options: options.iter().map(|o| o.to_string()).collect(), selected: 1, numbered: true, ..Default::default() };
        sub::Question { custom: asks::own_key(&asks, "claude").is_some(), asks, request: None }
    }

    fn long() -> sub::Question {
        let command: Vec<String> = (1..=40).map(|n| format!("   rm -rf build/part-{n:02}")).collect();
        asked("long", &format!("Bash command\n\n{}\n\nDo you want to proceed?", command.join("\n")), &["Yes", "No"])
    }

    fn pane() -> Pane { Pane { id: "%9".into(), agent: "claude".into(), conv: "c9".into(), ..Default::default() } }

    fn seen(q: sub::Question) -> Read {
        let words = words_file(&pane(), &q).map_or(String::new(), |f| drafts::kept(&f));
        HashMap::from([("%9".into(), Seen { state: State::Waiting, asks: Some(q), words })])
    }

    /// One agent of this computer that asks this, the page just opened.
    fn page(q: sub::Question) -> Inbox {
        let item = Item { key: "%9".into(), title: "Fix the search".into(), agent: "claude".into(), state: State::Waiting, place: "shop".into(), host: HERE.into(),
            since: None, conversation: "c9".into(), folder: String::new(), at: At::Here(Box::new(pane())) };
        Inbox { items: vec![item], read: seen(q), ..Default::default() }
    }

    pub(in crate::pages) fn sample() -> Box<dyn Page> { Box::new(page(asked("one", "Run it?", &["Yes", "No"]))) }

    /// Drawn, and it has stood there for a second.
    fn draw(page: &mut Inbox, app: &mut App, w: u16, h: u16) -> String {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| page.draw(app, f, Rect::new(2, 3, w.saturating_sub(4), h.saturating_sub(5)))).unwrap();
        stood(page, 1000);
        terminal.backend().to_string()
    }

    fn stood(page: &Inbox, ms: u64) { page.q.up.set(page.q.up.get().map(|_| Instant::now() - Duration::from_millis(ms))); }

    fn types(page: &mut Inbox, app: &mut App, keys: &str) {
        for c in keys.chars() { page.key(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }.into()); }
    }

    fn ctrl_l() -> KeyEvent { KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL) }

    #[test]
    fn a_pick_is_for_the_question_it_was_made_on() {
        alone("pages::inbox::tests::a_pick_is_for_the_question_it_was_made_on", || {
            // the same words asked again are another question
            for text in ["Which suite?", "Which tests?"] {
                let (mut app, _tx) = app();
                let mut p = page(asked("one", "Which suite?", SUITE));
                assert!(!draw(&mut p, &mut app, 80, 24).contains("Send “"), "the agent's own choice is not yours, though you came to it");
                types(&mut p, &mut app, "\n");
                assert!(p.sending.is_none() && app.session.note.contains("Choose"), "{}", app.session.note);
                types(&mut p, &mut app, "2");
                assert!(draw(&mut p, &mut app, 80, 24).contains("Send “All” to claude"));
                p.read = seen(asked("two", text, SUITE));
                // the key comes before it is drawn, and again after
                types(&mut p, &mut app, "\n");
                assert!(p.sending.is_none() && p.pick.is_none() && app.session.note.contains("changed"), "{}", app.session.note);
                assert!(!draw(&mut p, &mut app, 80, 24).contains("Send “"), "nothing is chosen in the one that took its place");
                types(&mut p, &mut app, "2\n");
                assert!(p.sending.is_none() && p.pick.is_none(), "nor is a key taken for it");
                p.key(&mut app, ctrl_l());
                draw(&mut p, &mut app, 80, 24);
                types(&mut p, &mut app, "2\n");
                assert!(p.sending.as_ref().is_some_and(|(_, q, _)| q.asks.prompt.as_deref() == Some("two")));
            }
        });
    }

    #[test]
    fn words_typed_at_a_question_never_answer_it() {
        alone("pages::inbox::tests::words_typed_at_a_question_never_answer_it", || {
            let (mut app, _tx) = app();
            let mut p = page(asked("one", "Which suite?", SUITE));
            assert!(!draw(&mut p, &mut app, 80, 24).contains("Send “"));
            for words in ["hello\n", "please add 2 tests\n"] {
                types(&mut p, &mut app, words);
                draw(&mut p, &mut app, 80, 24);
                types(&mut p, &mut app, "\n");
                assert!(p.sending.is_none() && p.pick.is_none() && app.session.note == STRAY, "{words:?}: {}", app.session.note);
            }
            p.key(&mut app, KeyCode::Down.into());
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "2\n");
            assert!(p.sending.is_some(), "an arrow, and it answers again");
        });
    }

    /// The same, and a second agent (%8) that asks `b` and is not in hand.
    fn two(a: sub::Question, b: sub::Question, words: &str) -> Inbox {
        let mut p = page(a);
        let other = Pane { id: "%8".into(), conv: "c8".into(), ..pane() };
        p.items.push(Item { key: "%8".into(), title: "Fix the list".into(), at: At::Here(Box::new(other)), ..p.items[0].clone() });
        p.read.insert("%8".into(), Seen { state: State::Waiting, asks: Some(b), words: words.into() });
        p
    }

    #[test]
    fn keys_meant_for_a_question_that_went_never_answer_the_next() {
        alone("pages::inbox::tests::keys_meant_for_a_question_that_went_never_answer_the_next", || {
            let yes = || asked("b", "Do you want to proceed?", &["Yes", "No"]);
            // half a sentence, or only a choice, on the first
            // (or nothing yet: the keys for it can be on their way)
            for (begun, said) in [("3run ", "your words are kept"), ("2", "nothing was sent"), ("", "nothing was sent")] {
                // it goes from the list, or its agent asks something new in its place
                for replaced in [false, true] {
                    let (mut app, _tx) = app();
                    // (another each time: the words begun for the one before are kept, and come back for it)
                    let mut p = two(asked(&format!("a {begun} {replaced}"), "Which suite?", SUITE), yes(), "");
                    draw(&mut p, &mut app, 80, 24);
                    types(&mut p, &mut app, begun);
                    if replaced { p.read.get_mut("%9").unwrap().asks = Some(yes()); } else { p.items.remove(0); }
                    p.follow(&mut app);
                    // before it is drawn, and after: the rest of a run of arrows, and what follows it
                    for _ in 0..2 {
                        for _ in 0..3 { p.key(&mut app, KeyCode::Down.into()); }
                        types(&mut p, &mut app, "\n1\no");
                        p.paste(&mut app, "1");
                        assert!(p.sending.is_none() && p.pick.is_none() && p.gone.is_some());
                        let screen = draw(&mut p, &mut app, 80, 24);
                        assert!(screen.contains(said) && screen.contains("1  Yes") && !screen.contains("Send “"), "{screen}");
                    }
                    // a click aimed at a row of the first turns to it, and chooses nothing yet; so does ⌃L
                    if replaced {
                        let row = p.clicks.iter().position(|c| matches!(c, Click::Choice(0))).unwrap();
                        p.click(&mut app, row as u32);
                    } else { p.key(&mut app, ctrl_l()); }
                    assert!(p.gone.is_none() && p.pick.is_none());
                    draw(&mut p, &mut app, 80, 24);
                    types(&mut p, &mut app, "\n");
                    assert!(p.sending.is_none() && app.session.note.contains("Choose"), "{}", app.session.note);
                    types(&mut p, &mut app, "2\n");
                    assert!(p.sending.as_ref().is_some_and(|(_, q, _)| q.asks.prompt.as_deref() == Some("b")), "{}", app.session.note);
                }
            }

            // ⌃L turns to the one that came in its place, and not past it
            let (mut app, _tx) = app();
            let mut p = two(asked("another", "Which suite?", SUITE), yes(), "");
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "3run");
            p.items.remove(0);
            p.follow(&mut app);
            draw(&mut p, &mut app, 80, 24);
            p.key(&mut app, ctrl_l());
            assert!(p.gone.is_none() && p.open.as_deref() == Some("%8"));

            // and ends it where nothing waits
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "2");
            p.items.clear();
            p.follow(&mut app);
            assert!(draw(&mut p, &mut app, 80, 24).contains("to go on"));
            p.key(&mut app, ctrl_l());
            assert!(p.gone.is_none());
        });
    }

    #[test]
    fn who_was_answered_just_now_is_read_for_its_next_question() {
        alone("pages::inbox::tests::who_was_answered_just_now_is_read_for_its_next_question", || {
            let (mut app, _tx) = app();
            app.sidebar.panes = vec![pane()];
            let mut p = page(asked("one", "Run it?", &["Yes", "No"]));
            let item = p.items[0].clone();
            assert_eq!(p.to_read(&app).len(), 1);
            p.sent.insert("%9".into(), (asked("one", "Run it?", &["Yes", "No"]), Instant::now()));
            assert_eq!(p.to_read(&app).len(), 1, "once, listed or not");
            assert!(hidden(&p.sent, &p.read, &item));
            p.items.clear();
            assert_eq!(p.to_read(&app).len(), 1);
            p.read = seen(asked("two", "Run that?", &["Yes", "No"]));
            assert!(!hidden(&p.sent, &p.read, &item));
        });
    }

    #[test]
    fn nothing_is_chosen_for_you_in_one_you_did_not_go_to() {
        alone("pages::inbox::tests::nothing_is_chosen_for_you_in_one_you_did_not_go_to", || {
            let (mut app, _tx) = app();
            let mut p = two(asked("a", "Which suite?", SUITE), asked("b", "Which branch?", SUITE), "");
            // the one you went to goes before it was drawn
            p.take_up("%9".into());
            p.items.remove(0);
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "\n");
            assert!(p.pick.is_none() && p.sending.is_none());
        });
    }

    #[test]
    fn after_an_answer_that_went_the_next_one_takes_keys() {
        alone("pages::inbox::tests::after_an_answer_that_went_the_next_one_takes_keys", || {
            // the first is gone from the list before the word that it went, or after
            for early in [true, false] {
                let (mut app, _tx) = app();
                let q = asked("a", "Which suite?", SUITE);
                let mut p = two(q.clone(), asked("b", "Do you want to proceed?", &["Yes", "No"]), "");
                draw(&mut p, &mut app, 80, 24);
                let (tx, rx) = mpsc::channel();
                p.sending = Some(("%9".into(), q, rx));
                if early { p.items.remove(0); p.follow(&mut app); draw(&mut p, &mut app, 80, 24); }
                tx.send(Ok("Sent".into())).unwrap();
                p.follow(&mut app);
                draw(&mut p, &mut app, 80, 24);
                assert!(p.gone.is_none() && p.pick.is_none());
                types(&mut p, &mut app, "2\n");
                assert!(p.sending.as_ref().is_some_and(|(k, ..)| k == "%8"), "{}", app.session.note);
            }
        });
    }

    #[test]
    fn a_question_that_has_just_come_takes_no_choice() {
        alone("pages::inbox::tests::a_question_that_has_just_come_takes_no_choice", || {
            type Way = fn(&mut Inbox, &mut App);
            let ways: [(&str, Way); 4] = [("1, enter", |p, a| types(p, a, "1\n")), ("arrow, enter", |p, a| { p.key(a, KeyCode::Up.into()); types(p, a, "\n"); }),
                ("click, enter", |p, a| {
                    let row = p.clicks.iter().position(|c| matches!(c, Click::Choice(0))).unwrap();
                    p.click(a, row as u32);
                    types(p, a, "\n");
                }),
                ("enter", |p, a| types(p, a, "\n"))];
            for (name, way) in ways {
                let (mut app, _tx) = app();
                let q = asked("a", "Which suite?", SUITE);
                let mut p = two(q.clone(), asked("b", "Delete the old build folder?", &["Delete it", "Keep it"]), "");
                draw(&mut p, &mut app, 80, 24);
                types(&mut p, &mut app, "1");
                let (tx, rx) = mpsc::channel();
                p.sending = Some(("%9".into(), q, rx));
                tx.send(Ok("Sent".into())).unwrap();
                p.follow(&mut app);
                assert!(draw(&mut p, &mut app, 80, 24).contains("Delete it"));
                // pressed twice, and held down for two seconds
                stood(&p, 100);
                for _ in 0..66 {
                    way(&mut p, &mut app);
                    assert!(p.sending.is_none() && p.pick.is_none(), "{name}");
                    let up = p.q.up.get().unwrap();
                    p.q.up.set(Some(up - Duration::from_millis(30)));
                }
                // seen for a moment, a choice counts, and Enter alone still is none
                stood(&p, 1000);
                way(&mut p, &mut app);
                assert_eq!(p.sending.is_some(), name != "enter", "{name}: {}", app.session.note);
            }
            // the agent's own ticks are not yours
            let (mut app, _tx) = app();
            let mut q = asked("a", "Which of them?", &["Unit", "All"]);
            q.asks.ticked = vec![false, true];
            let mut p = page(q);
            draw(&mut p, &mut app, 80, 24);
            stood(&p, 100);
            p.key(&mut app, KeyCode::Down.into());
            types(&mut p, &mut app, " \n");
            assert!(p.sending.is_none() && p.pick.is_none() && p.ticks == [false, true]);
            stood(&p, 1000);
            p.key(&mut app, KeyCode::Down.into());
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_none() && app.session.note.contains("Choose"), "{}", app.session.note);
            types(&mut p, &mut app, " \n");
            assert!(p.sending.is_some(), "{}", app.session.note);
        });
    }

    #[test]
    fn a_line_under_the_palette_was_not_seen() {
        alone("pages::inbox::tests::a_line_under_the_palette_was_not_seen", || {
            let (mut app, _tx) = app();
            let mut p = two(asked("a", "Which suite?", SUITE), asked("b", "Which branch?", SUITE), "");
            draw(&mut p, &mut app, 80, 24);
            p.items.remove(0);
            p.follow(&mut app);
            app.overlay = crate::Overlay::Palette;
            draw(&mut p, &mut app, 80, 24);
            assert!(p.gone.is_some() && !p.gone_seen);
            app.overlay = crate::Overlay::None;
            draw(&mut p, &mut app, 80, 24);
            assert!(p.gone_seen);
        });
    }

    #[test]
    fn a_refused_answer_says_so_once_and_the_question_in_its_place_gets_no_key() {
        alone("pages::inbox::tests::a_refused_answer_says_so_once_and_the_question_in_its_place_gets_no_key", || {
            // the agent of the first goes on and another's question is drawn, before the refusal comes; unless you went there
            for went in [false, true] {
                let (mut app, _tx) = app();
                let q = asked("a", "Which suite?", SUITE);
                let mut p = two(q.clone(), asked("b", "Do you want to proceed?", &["Yes", "No"]), "");
                draw(&mut p, &mut app, 80, 24);
                let (tx, rx) = mpsc::channel();
                p.sending = Some(("%9".into(), q, rx));
                if went { p.key(&mut app, ctrl_l()); } else { p.items.remove(0); }
                p.follow(&mut app);
                draw(&mut p, &mut app, 80, 24);
                tx.send(Err("It is not known whether it went".into())).unwrap();
                p.follow(&mut app);
                assert_eq!((p.gone.is_some(), app.session.note.as_str()), (!went, "It is not known whether it went"));
                draw(&mut p, &mut app, 80, 24);
                types(&mut p, &mut app, "2\n");
                assert_eq!(p.sending.is_some(), went);
            }

            // the same one still stands there: its key may be read yet, so Enter alone, held or pressed again, sends no second.
            // Where the agent hasn't taken an answer yet, the way out is said again
            for (why, again) in [("claude still asks this", crate::LOOK_AGAIN), (crate::asks::ANSWERED, crate::asks::ANSWERED)] {
                let (mut app, _tx) = app();
                let q = asked("a", "Do you want to proceed?", &["Yes", "No"]);
                let mut p = page(q.clone());
                draw(&mut p, &mut app, 80, 24);
                types(&mut p, &mut app, "1");
                let (tx, rx) = mpsc::channel();
                p.sending = Some(("%9".into(), q, rx));
                types(&mut p, &mut app, "\n\n");
                tx.send(Err(why.into())).unwrap();
                p.follow(&mut app);
                assert_eq!(app.session.note, why);
                for _ in 0..3 {
                    types(&mut p, &mut app, "\n");
                    assert!(p.sending.is_none() && !draw(&mut p, &mut app, 80, 24).contains("Send “") && app.session.note == again, "{}", app.session.note);
                }
                types(&mut p, &mut app, "1\n");
                assert!(p.sending.is_some(), "chosen again, it goes");
            }

            // words of your own: their field keeps the letters, "1" too, and Enter alone sends them no second time
            {
                let (mut app, _tx) = app();
                let q = asked("a", "Which suite?", &["Unit", "All", "Type something."]);
                let mut p = page(q.clone());
                draw(&mut p, &mut app, 80, 24);
                for _ in 0..3 { p.key(&mut app, KeyCode::Down.into()); }
                draw(&mut p, &mut app, 80, 24);
                assert!(p.typing(), "{:?} {:?}", p.pick, p.own);
                types(&mut p, &mut app, "only the beds");
                let (tx, rx) = mpsc::channel();
                p.sending = Some(("%9".into(), q, rx));
                tx.send(Err("claude still asks this".into())).unwrap();
                p.follow(&mut app);
                draw(&mut p, &mut app, 80, 24);
                types(&mut p, &mut app, "\n\n");
                assert!(p.sending.is_none() && app.session.note == crate::LOOK_AGAIN, "{}", app.session.note);
                types(&mut p, &mut app, "1 more");
                let words = |p: &Inbox| p.typed[p.file.as_ref().unwrap()].words.text.clone();
                assert!(p.typing() && words(&p) == "only the beds1 more", "{:?} {}", p.pick, words(&p));
                draw(&mut p, &mut app, 80, 24);
                types(&mut p, &mut app, "\n");
                assert!(p.sending.is_some() && p.typing(), "other words go, and no choice: {}", app.session.note);
            }

            // the new one is read before the refusal comes, or after
            for early in [true, false] {
                let (mut app, _tx) = app();
                let q = asked("a", "Which suite?", SUITE);
                let mut p = page(q.clone());
                draw(&mut p, &mut app, 80, 24);
                let (tx, rx) = mpsc::channel();
                p.sending = Some(("%9".into(), q, rx));
                let anew = || seen(asked("b", "Do you want to proceed?", &["Yes", "No"]));
                if early { p.read = anew(); p.follow(&mut app); draw(&mut p, &mut app, 80, 24); }
                tx.send(Err("It is not known whether it went".into())).unwrap();
                p.follow(&mut app);
                if !early { p.read = anew(); p.follow(&mut app); }
                assert_eq!(app.session.note, "It is not known whether it went");
                assert!(draw(&mut p, &mut app, 80, 24).contains("see below how your answer went"));
                types(&mut p, &mut app, "1\n");
                assert!(p.sending.is_none() && p.pick.is_none());
            }
        });
    }

    #[test]
    fn words_begun_are_sent_only_once_you_chose_them() {
        alone("pages::inbox::tests::words_begun_are_sent_only_once_you_chose_them", || {
            let (mut app, _tx) = app();
            let mut p = two(asked("a", "Which suite?", SUITE), asked("b", "Which branch?", SUITE), "half of");
            draw(&mut p, &mut app, 80, 24);
            // the first was answered: the other comes by itself, its words in sight
            p.let_go();
            p.items.remove(0);
            assert!(draw(&mut p, &mut app, 80, 24).contains("half of"));
            types(&mut p, &mut app, "\n");
            assert!(p.pick.is_none() && p.sending.is_none() && app.session.note.contains("Choose"), "{}", app.session.note);
            // nor where you came to it yourself
            p.take_up("%8".into());
            let shown = draw(&mut p, &mut app, 80, 24);
            assert!(shown.contains("half of") && !shown.contains("› half of"), "{shown}");
            types(&mut p, &mut app, "\n");
            assert!(p.pick.is_none() && p.sending.is_none());
            types(&mut p, &mut app, "3");
            assert!(draw(&mut p, &mut app, 80, 24).contains("› half of"));
        });
    }

    #[test]
    fn another_mallees_words_are_not_sent_before_all_of_them_were_shown() {
        alone("pages::inbox::tests::another_mallees_words_are_not_sent_before_all_of_them_were_shown", || {
            let (mut app, _tx) = app();
            let mut p = page(asked("one", "Which suite?", SUITE));
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "3mine");
            let theirs: Vec<String> = (0..30).map(|n| format!("theirs {n}")).collect();
            drafts::keep(&p.file.clone().unwrap(), &theirs.join("\n")).unwrap();
            types(&mut p, &mut app, "!");
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_none() && app.session.note.contains("Another mallee"), "{}", app.session.note);
            p.key(&mut app, KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
            types(&mut p, &mut app, "mine");
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_some(), "{}", app.session.note);
        });
    }

    #[test]
    fn what_came_of_an_answer_is_said_as_the_page_goes() {
        alone("pages::inbox::tests::what_came_of_an_answer_is_said_as_the_page_goes", || {
            let (mut app, _tx) = app();
            let q = asked("one", "Which suite?", SUITE);
            let mut p = page(q.clone());
            draw(&mut p, &mut app, 80, 24);
            let (tx, rx) = mpsc::channel();
            p.sending = Some(("%9".into(), q, rx));
            tx.send(Err("Nothing was sent: it is busy".into())).unwrap();
            assert!(p.leave(&mut app));
            assert!(app.session.note.contains("it is busy"), "{}", app.session.note);
        });
    }

    #[test]
    fn a_yes_waits_until_all_was_on_the_screen_and_a_no_does_not() {
        alone("pages::inbox::tests::a_yes_waits_until_all_was_on_the_screen_and_a_no_does_not", || {
            let (mut app, _tx) = app();
            let mut p = page(long());
            let first = draw(&mut p, &mut app, 80, 24);
            assert!(first.contains("more lines") && first.contains("1  Yes") && first.contains("2  No") && !first.contains("Send “"), "{first}");
            types(&mut p, &mut app, "1\n");
            assert!(p.sending.is_none() && app.session.note.contains("Read all"), "{}", app.session.note);
            for _ in 0..60 {
                p.key(&mut app, KeyCode::PageDown.into());
                draw(&mut p, &mut app, 80, 24);
            }
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_some(), "{}", app.session.note);

            let mut p = page(long());
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "2\n");
            assert!(p.sending.is_some(), "{}", app.session.note);
        });
    }

    #[test]
    fn words_begun_come_back_for_their_own_question_only() {
        alone("pages::inbox::tests::words_begun_come_back_for_their_own_question_only", || {
            let (mut app, _tx) = app();
            let mut p = page(asked("one", "Which suite?", SUITE));
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "310 minutes");
            assert!(draw(&mut p, &mut app, 80, 24).contains("› 10 minutes"));
            assert!(p.leave(&mut app));
            let mut other = page(asked("two", "Which suite?", SUITE));
            assert!(!draw(&mut other, &mut app, 80, 24).contains("10 minutes"));
            let mut back = page(asked("one", "Which suite?", SUITE));
            assert!(draw(&mut back, &mut app, 80, 24).contains("10 minutes"));
            types(&mut back, &mut app, "3");
            assert!(draw(&mut back, &mut app, 80, 24).contains("› 10 minutes"));

            // what another mallee wrote there meanwhile is not written over, nor sent before it was seen
            let file = back.file.clone().unwrap();
            drafts::keep(&file, &"theirs".to_string()).unwrap();
            types(&mut back, &mut app, "!\n");
            assert_eq!(drafts::kept::<String>(&file), "theirs\n10 minutes!");
            assert!(back.sending.is_none());
            draw(&mut back, &mut app, 80, 24);
            types(&mut back, &mut app, "\n");
            assert!(back.sending.is_some());
        });
    }

    #[test]
    fn what_this_page_cannot_answer_it_leads_to() {
        alone("pages::inbox::tests::what_this_page_cannot_answer_it_leads_to", || {
            let (mut app, _tx) = app();
            // no id: another in the same words can't be told from it
            let mut q = asked("one", "Which suite?", SUITE);
            q.asks.prompt = None;
            let mut p = page(q);
            assert!(draw(&mut p, &mut app, 80, 24).contains("Answer in its thread"));
            types(&mut p, &mut app, "2");
            assert!(p.pick.is_none());
            assert!(matches!(p.key(&mut app, KeyCode::Enter.into()), Did::Thread { .. }) && p.sending.is_none());

            let mut p = page(asked("one", "Which suite?", SUITE));
            p.items[0].at = At::Run("r1".into(), "Approve the plan?".into());
            assert!(draw(&mut p, &mut app, 80, 24).contains("Approve the plan?"));
            assert_eq!(p.key(&mut app, KeyCode::Enter.into()), Did::Open(Kind::Run("r1".into())));
        });
    }

    #[test]
    fn it_draws_at_every_size() {
        alone("pages::inbox::tests::it_draws_at_every_size", || {
            let (mut app, _tx) = app();
            let mut boxes = asked("ticks", "Which of them?", SUITE);
            boxes.asks.ticked = vec![false; 3];
            for q in [asked("one", "Which suite?", SUITE), long(), boxes] {
                for (w, h) in (1..=130).step_by(3).flat_map(|w| (1..=50).map(move |h| (w, h))) {
                    let mut p = page(q.clone());
                    draw(&mut p, &mut app, w, h);
                    types(&mut p, &mut app, "3x");
                    draw(&mut p, &mut app, w, h);
                }
            }
        });
    }

    #[test]
    fn shift_enter_and_ctrl_j_add_a_new_line_in_inbox_instead_of_sending() {
        alone("pages::inbox::tests::shift_enter_and_ctrl_j_add_a_new_line_in_inbox_instead_of_sending", || {
            let (mut app, _tx) = app();
            let mut p = page(asked("one", "Which suite?", SUITE));
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "3first line");
            p.key(&mut app, KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
            assert!(p.sending.is_none());
            types(&mut p, &mut app, "second");
            p.key(&mut app, KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL));
            types(&mut p, &mut app, "third");
            assert!(p.sending.is_none());
            let file = p.file.as_ref().unwrap();
            assert_eq!(p.typed.get(file).map(|t| t.words.text.as_str()), Some("first line\nsecond\nthird"));
            draw(&mut p, &mut app, 80, 24);
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_some());
        });
    }
    #[test]
    fn claudes_plan_is_answered_in_its_thread() {
        alone("pages::inbox::tests::claudes_plan_is_answered_in_its_thread", || {
            let (mut app, _tx) = app();
            let mut p = page(sub::Question { asks: crate::plan_comments::claudes_plan(), request: None, custom: true });
            let shown = draw(&mut p, &mut app, 80, 24);
            assert!(!shown.contains("manually approve edits"), "{shown}");
            assert_eq!(p.way, Way::Thread);
            types(&mut p, &mut app, "2\n");
            assert!(p.sending.is_none());
            let there = Item { at: At::There { target: "box".into(), pane: "%9".into(), asks: None }, ..p.items[0].clone() };
            assert_eq!(way(&there, &sub::Question { asks: crate::plan_comments::claudes_plan(), request: None, custom: true }), Way::Terminal);
        });
    }
}
