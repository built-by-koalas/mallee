//! The phone's home: every thread on this machine and on those mallee reaches, as one flat list, read only
//! once a phone asks for it (`watch`). Another machine is asked by running the same `mallee connect --koala
//! --sessions` there over ssh, one stream each, so one that is away or older never holds the others up.
use crate::{
    Msg, alone,
    catalog::{Sources, work_name},
    job::Job,
    kept, koala, mux, places,
    readers::Conversation,
    remote::machine as hosts,
    session, sub,
    types::ConversationHead,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc::{Receiver, RecvTimeoutError, Sender, channel}};
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State { Asks, Working, Unread, Failed, #[default] #[serde(other)] Idle }

/// A thread as the phone lists it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub thread: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub machine: String,
    pub project: String,
    /// "" in the main checkout
    pub worktree: String,
    pub branch: String,
    pub agent: String,
    pub model: String,
    pub effort: String,
    /// a helper's
    pub name: String,
    pub title: String,
    pub state: State,
    pub doing: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asks: Option<String>,
    /// when it came into this state, once seen to
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    pub active: i64,
    pub koala: bool,
    pub current: bool,
    pub live: bool,
    pub helpers: usize,
    /// As set apart in the terminal: told only where `watch` asked for the marks.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// Between two hosts only, never the phone's: its folder and pane there, by which the TUI here keeps it unread.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// The id it was listed under until its agent named the conversation: what a phone kept under that moves here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
}

impl Row {
    /// Asked for by the id it has or the one it had.
    pub fn is(&self, id: &str) -> bool { self.thread == id || self.was.as_deref() == Some(id) }
}

/// A thread of this machine's, with what reaches it.
#[derive(Clone, Default)]
pub struct Thread {
    pub(crate) question: Option<sub::Question>,
    pub row: Row,
    pub pane: Option<mux::Pane>,
    pub head: ConversationHead,
    pub unread: Vec<(String, String)>,
    /// archived or hidden, or under one that is: not in the list, and opened by its address
    pub away: bool,
    /// of those that are away: archived, not hidden until it replies
    pub archived: bool,
}

/// What this machine keeps about its threads, for a list that shows them as the terminal's does (`sidebar::Marks`). Only
/// read: one hidden that is back is taken off its list by the terminal.
#[derive(Default)]
struct Marks {
    archived: HashSet<String>,
    pinned: HashSet<String>,
    muted: HashSet<String>,
    hidden: Vec<(String, String)>,
    names: HashMap<String, String>,
}

impl Marks {
    fn read() -> Self {
        let ids = |list| kept::ids(list).into_iter().collect();
        Self { archived: ids("archived"), pinned: ids("pinned"), muted: ids("muted"), hidden: kept::values("hidden"), names: kept::values("names").into_iter().collect() }
    }

    /// Threads of yours carry them, not koala's nor helpers. What one started goes away with it. One that asks, itself or a
    /// helper of it, is in the list for as long as it does, hidden or archived: nobody waits unseen.
    fn put(&self, threads: &mut [Thread]) {
        let above: HashMap<String, String> = threads.iter().filter_map(|t| Some((t.row.thread.clone(), t.row.parent.clone()?))).collect();
        let top = |id: &str| {
            let (mut id, mut seen) = (id, HashSet::new());
            while let Some(up) = above.get(id).filter(|_| seen.insert(id)) { id = up; }
            id.to_owned()
        };
        let asking: HashSet<String> = threads.iter().filter(|t| t.row.state == State::Asks).map(|t| top(&t.row.thread)).collect();
        let (mut away, mut archived) = (HashSet::new(), HashSet::new());
        for t in threads.iter_mut().filter(|t| !t.row.koala && t.row.parent.is_none() && t.pane.as_ref().is_none_or(|p| p.parent.is_empty())) {
            let id = if t.head.conv.id.is_empty() { &t.head.id } else { &t.head.conv.id };
            if id.is_empty() { continue; }
            if let Some(name) = self.names.get(id) { t.row.title.clone_from(name); }
            (t.row.pinned, t.row.muted) = (self.pinned.contains(id), self.muted.contains(id));
            if t.row.muted && t.row.state == State::Unread { t.row.state = State::Idle; }
            let asks = asking.contains(&t.row.thread);
            if !asks && (self.archived.contains(id) || kept::still_hidden(&self.hidden, id, t.row.active, t.row.state == State::Working, false)) {
                away.insert(t.row.thread.clone());
                if self.archived.contains(id) { archived.insert(t.row.thread.clone()); }
            }
        }
        for t in threads {
            let top = top(&t.row.thread);
            (t.away, t.archived) = (away.contains(&top), archived.contains(&top));
        }
    }
}

pub enum News {
    /// what is on this machine, read again
    Here(Box<Sources>, Vec<Thread>, Option<Vec<Job>>),
    /// another machine's stream, by its name
    There(String, Word),
    /// a thread at rest that was said something: its agent's pane, if it started, and how saying it went
    Resumed(String, Option<Arc<mux::Pane>>, Result<(), (String, bool)>),
    /// a phone's `start`, by its request: the thread, and why its words were not said
    Began(Value, Result<String, crate::serve::Refusal>, Option<(String, bool, Option<crate::koala::Target>)>),
    /// what a phone asked for that is read off the session's thread (changes, agents), by its request
    Reviewed(Value, Result<Value, String>),
    /// what was asked was done beside, or refused: the answer as it goes out
    Answered(Value),
}

pub enum Word {
    /// it answers: what is sent there, and what it calls itself
    Up(Sender<String>, String),
    Down(Reach, String),
    Said(Value),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach { Ok, Connecting, Offline, Old }

/// Another machine as last heard. Away, it keeps the threads it had.
pub struct Link {
    pub name: String,
    pub state: Reach,
    pub(crate) offline_since: Option<i64>,
    pub said: String,
    /// what it calls itself, in its own rows
    pub(crate) calls: String,
    rows: Vec<Row>,
    /// how many at rest it left out
    more: u64,
    send: Option<Sender<String>>,
    /// where a thread can start there, as it last said
    pub(crate) places: Option<Value>,
}

impl Link {
    pub(crate) fn new(name: String) -> Self {
        Self { name, state: Reach::Connecting, offline_since: None, said: String::new(), calls: String::new(), rows: vec![], more: 0, send: None, places: None }
    }

    /// Its thread ids are its own: here they say whose they are.
    pub(crate) fn id(&self, thread: &str) -> String { format!("@{}/{thread}", self.name) }

    pub(crate) fn adopt(&self, mut row: Row) -> Row {
        row.thread = self.id(&row.thread);
        row.parent = row.parent.map(|p| self.id(&p));
        row.was = row.was.map(|w| self.id(&w));
        if row.machine == self.calls { row.machine.clone_from(&self.name); }
        row.current = false;
        row
    }

    pub(crate) fn send(&self, line: &Value) -> Result<(), String> {
        let away = || format!("{} is offline. Nothing was sent.", self.name);
        self.send.as_ref().ok_or_else(away)?.send(line.to_string()).map_err(|_| away())
    }
}

/// Its own requests' id on another machine's stream: their answers are nobody's.
pub(crate) const HOST: &str = "host";

pub struct Home {
    pub host: String,
    pub(crate) project: PathBuf,
    pub(crate) watched: bool,
    /// asked by another machine's host, which reaches the rest itself
    pub(crate) only_here: bool,
    pub(crate) sources: Sources,
    pub(crate) threads: Vec<Thread>,
    /// the background commands that run on this machine, every checkout's. None: they can't be read
    pub(crate) jobs: Option<Vec<Job>>,
    /// this machine's threads were read at least once, and how many times
    pub(crate) read: bool,
    pub(crate) reads: u64,
    pub(crate) links: Vec<Link>,
    /// the pane in sight here, "" for none: a turn that ends there is read
    pub(crate) front: Arc<Mutex<String>>,
    /// it shows this machine's marks, and says whether it is seen: `mallee web`
    marks: bool,
    /// asked by `mallee web` on this machine, which says so as it starts it: what only the browser may do. No phone can
    pub(crate) web: bool,
    pub(crate) peer_models: bool,
    pub(crate) new_layout: bool,
    last: Value,
    /// told only what changed since the last list
    changes: bool,
    pub(crate) phone: crate::open::Phone,
}

impl Home {
    pub fn new(project: PathBuf) -> Self {
        Self { host: places::host_name().unwrap_or_else(|| "computer".into()), project, watched: false, only_here: false,
            sources: Sources::default(), threads: vec![], jobs: None, read: false, reads: 0, links: vec![], front: Arc::default(), marks: false, web: false, peer_models: false, new_layout: false, last: Value::Null, changes: false, phone: Default::default() }
    }

    /// `marks`: for `mallee web` alone, on this machine: names, pins and what is put away stay on it.
    pub fn watch(&mut self, only_here: bool, changes: bool, marks: bool, tx: &Sender<Msg>) {
        (self.last, self.changes, self.marks) = (Value::Null, changes, marks);
        if std::mem::replace(&mut self.watched, true) { return; }
        self.only_here = only_here;
        read(self.project.clone(), self.host.clone(), marks, self.new_layout, self.front.clone(), tx.clone());
        if only_here { return; }
        // ponytail: the machines as they are now; one added later shows when the phone connects again
        for m in mallee_machines::Store::mallee().all().unwrap_or_default() {
            if m.name == mallee_machines::LOCAL || m.name == self.host || self.links.iter().any(|l| l.name == m.name) { continue; }
            self.links.push(Link::new(m.name.clone()));
            let tx = tx.clone();
            let models = self.web && self.new_layout;
            thread::spawn(move || follow(&m.name, &tx, models));
        }
    }

    /// The pane in front here, where it is known to be seen: a phone put away, or another machine's window, keeps its thread open
    /// and says nothing. They read for themselves what they show.
    pub(crate) fn in_sight(&self, pane: String, seen: bool) -> String { if self.marks && seen { pane } else { String::new() } }

    /// Takes the news in. What another machine said besides its list is given back, with its name.
    pub fn hear(&mut self, news: News) -> Option<(String, Value)> {
        match news {
            News::Here(sources, threads, jobs) => {
                self.jobs = jobs;
                (self.sources, self.threads, self.read) = (*sources, threads, true);
                self.reads += 1;
            }
            News::Resumed(..) | News::Began(..) | News::Reviewed(..) | News::Answered(..) => {}
            News::There(name, word) => {
                let link = self.links.iter_mut().find(|l| l.name == name)?;
                match word {
                    Word::Up(send, calls) => {
                        (link.state, link.send, link.calls) = (Reach::Ok, Some(send), calls);
                        link.offline_since = None;
                        link.said.clear();
                    }
                    Word::Down(state, said) => {
                        if state == Reach::Offline {
                            link.offline_since.get_or_insert_with(session::now);
                        } else {
                            link.offline_since = None;
                        }
                        (link.state, link.said, link.send) = (state, said, None);
                        if state == Reach::Old { (link.rows, link.more) = (vec![], 0); }
                    }
                    Word::Said(v) if v["event"] == "home" => {
                        // a row this mallee cannot read is left out, not the machine
                        let rows = v["threads"].as_array().into_iter().flatten()
                            .filter_map(|t| Row::deserialize(t).ok()).map(|r| link.adopt(r)).collect();
                        (link.rows, link.more) = (rows, v["machines"][0]["more"].as_u64().unwrap_or(0));
                    }
                    Word::Said(v) => return (v["id"] != HOST).then_some((name, v)),
                }
            }
        }
        None
    }

    /// The list, when it is not as last told: whole, or what changed of it where that was asked for.
    pub fn changed(&mut self) -> Option<Value> {
        if !self.watched || !self.read { return None; }
        let now = self.list();
        if now == self.last { return None; }
        let was = std::mem::replace(&mut self.last, now);
        if !self.changes || was.is_null() { return Some(self.last.clone()); }
        let mut before: HashMap<&str, &Value> = rows_of(&was).collect();
        let new: Vec<&Value> = rows_of(&self.last).filter(|(id, row)| before.remove(id) != Some(row)).map(|(_, row)| row).collect();
        let gone: Vec<&str> = before.into_keys().collect();
        let mut told = json!({"event": "home", "changes": true, "host": self.host, "machines": self.last["machines"], "threads": new, "gone": gone});
        // (whole each time: missing, nothing is stopped)
        if let Some(stopped) = self.last.get("stopped") { told["stopped"] = stopped.clone(); }
        Some(told)
    }

    fn list(&self) -> Value {
        let (mine, left_out) = latest(&self.threads.iter().filter(|t| !t.away).collect::<Vec<_>>());
        let away = self.threads.iter().filter(|t| t.away && t.row.parent.is_none()).count();
        let machine = |name: &str, state: Reach, said: &str, more: u64| {
            let mut m = json!({"name": name, "state": state, "said": said});
            if more > 0 { m["more"] = json!(more); }
            m
        };
        let mut machines = vec![machine(&self.host, Reach::Ok, "", left_out)];
        if away > 0 { machines[0]["away"] = json!(away); }
        machines.extend(self.links.iter().map(|l| machine(&l.name, l.state, &l.said, l.more)));
        let mut list = json!({"event": "home", "host": self.host, "machines": machines, "threads": self.beside(mine)});
        let stopped: Vec<Value> = crate::halt::all().iter().map(crate::web::halt_said).collect();
        if !stopped.is_empty() {
            list["stopped"] = stopped.into();
            // (asked of tmux only while something is stopped)
            let held: HashSet<&str> = self.threads.iter().filter(|t| !t.away && t.pane.as_ref().is_some_and(|p| crate::halt::of(&p.id).is_some()))
                .map(|t| t.row.thread.as_str()).collect();
            for row in list["threads"].as_array_mut().into_iter().flatten() {
                if row["thread"].as_str().is_some_and(|t| held.contains(t)) { row["held"] = true.into(); }
            }
        }
        list
    }

    /// This machine's rows with the others' after them.
    fn beside(&self, mut rows: Vec<Row>) -> Vec<Row> {
        if self.only_here { return rows; }
        for r in &mut rows { r.at = None; }
        for link in &self.links {
            // an agent running there from a pane here is one thread: this one, which can be spoken to
            let mine: HashSet<String> = rows.iter().filter(|r| r.live && r.machine == link.name).map(|r| link.id(&r.thread)).collect();
            rows.extend(link.rows.iter().filter(|r| !mine.contains(&r.thread)).map(|r| {
                let unread = r.state == State::Idle && !self.kept_unread(&link.name, r).is_empty();
                Row { at: None, state: if unread { State::Unread } else { r.state }, ..r.clone() }
            }));
        }
        rows
    }

    /// Lines on this machine's disk that say another's thread is unread.
    fn kept_unread(&self, machine: &str, row: &Row) -> Vec<(String, String)> {
        let Some(target) = row.at.as_ref().map(|at| format!("{machine}:{at}")) else { return vec![] };
        self.sources.unread.iter().filter(|(_, t)| *t == target).cloned().collect()
    }

    /// The machine a thread is on, by its id, and the id it has there.
    pub(crate) fn elsewhere<'a>(&self, thread: &'a str) -> Option<(&Link, &'a str)> {
        let (name, id) = thread.strip_prefix('@')?.split_once('/')?;
        Some((self.links.iter().find(|l| l.name == name)?, id))
    }

    /// Marks a thread read. None: there is no such thread.
    pub fn mark_read(&mut self, thread: &str) -> Option<Result<(), String>> {
        let file = crate::config_file("unread");
        if let Some((link, id)) = self.elsewhere(thread) {
            let row = link.rows.iter().find(|r| r.is(thread))?;
            let lines = self.kept_unread(&link.name, row);
            let sent = link.send(&json!({"id": HOST, "method": "read", "params": {"thread": id}}));
            if sent.is_ok() {
                self.sources.unread.retain(|l| !lines.contains(l));
                alone::keep_read(&file, lines);
            }
            return Some(sent);
        }
        let t = self.threads.iter_mut().find(|t| t.row.is(thread))?;
        alone::keep_read(&file, std::mem::take(&mut t.unread));
        if t.row.state == State::Unread { t.row.state = State::Idle; }
        Some(Ok(()))
    }
}

/// A told list's rows by their ids.
fn rows_of(list: &Value) -> impl Iterator<Item = (&str, &Value)> {
    list["threads"].as_array().into_iter().flatten().filter_map(|t| Some((t["thread"].as_str()?, t)))
}

/// How many threads at rest a machine lists: the whole list goes over a phone's connection at each change.
const AT_REST: usize = 100;

/// The rows a phone is sent, the latest first as they come: every one that runs, is pinned or wants something, all above
/// it, and the latest at rest, of each folder and in all; and how many were left out.
pub(crate) fn latest(threads: &[&Thread]) -> (Vec<Row>, u64) {
    let rows = || threads.iter().map(|t| &t.row);
    let above: HashMap<&str, &str> = rows().filter_map(|r| Some((r.thread.as_str(), r.parent.as_deref()?))).collect();
    let mut kept: HashSet<String> = HashSet::new();
    for r in rows().filter(|r| r.live || r.pinned || r.state != State::Idle || r.at.is_some()) {
        let mut id = Some(r.thread.as_str());
        while let Some(i) = id.filter(|i| kept.insert((*i).to_owned())) { id = above.get(i).copied(); }
    }
    let (mut rest, mut folders) = (0, HashMap::<&str, usize>::new());
    let rows: Vec<Row> = threads.iter().filter(|t| {
        let cwd = t.head.conv.cwd.as_str();
        let nth = folders.entry(cwd).or_default();
        *nth += 1;
        kept.contains(&t.row.thread) || (cwd.is_empty() || *nth <= session::A_FOLDER) && { rest += 1; rest <= AT_REST }
    }).map(|t| t.row.clone()).collect();
    let left_out = (threads.len() - rows.len()) as u64;
    (rows, left_out)
}

/// Reads this machine's threads until nobody listens: their transcripts as they change, their panes every 2 s.
fn read(project: PathBuf, host: String, marks: bool, new_layout: bool, front: Arc<Mutex<String>>, tx: Sender<Msg>) {
    let latest: Arc<Mutex<Option<(Sources, Vec<Conversation>)>>> = Arc::default();
    let listening = Arc::new(());
    let (tell, told) = std::sync::mpsc::channel();
    let (heard, open) = (latest.clone(), Arc::downgrade(&listening));
    thread::spawn(move || session::watch_all_histories(|| {
        let (mut paths, mut sources) = Sources::read(&project);
        // A saved folder can disappear while its transcript still exists. Never take a path from a browser link.
        if new_layout {
            let saved = std::fs::read_to_string(crate::config_file("projects")).unwrap_or_default();
            for path in saved.lines() {
                if !sources.folders.contains_key(path) && crate::api::panes::missing_checkout(std::path::Path::new(path)) {
                    sources.folders.insert(path.to_owned(), sources.roots.len());
                    sources.roots.push(path.to_owned());
                    paths.push(path.to_owned());
                }
            }
        }
        (paths, sources)
    }, |sources, conversations| {
        *heard.lock().unwrap() = Some((sources.clone(), conversations));
        let _ = tell.send(());
        open.strong_count() > 0
    }));
    thread::spawn(move || {
        let _listening = listening;
        let mut seen = Seen::default();
        loop {
            let now = latest.lock().unwrap().clone();
            let Some((mut sources, conversations)) = now else {
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            sources.look();
            sources.name_begun(&conversations);
            let front = front.lock().unwrap().clone();
            let Sources { panes, states, .. } = &mut sources;
            crate::acts::turns(panes, &front, |p| states.get(&p.id).copied());
            crate::sub::back::note(panes);
            // a pane with no transcript yet has no time of its own: 0, and the time it was first seen below
            let heads = sources.every_head(conversations, 0);
            let home = crate::tmux::session(&sources.home);
            let koalas: Vec<_> = sources.panes.iter().filter(|p| p.session == home && p.parent.is_empty()).cloned().collect();
            let current = koala::current(&koalas, None).map(|p| p.id.clone());
            let mut threads = threads(&sources, heads, &host, current.as_deref(), session::now(), &mut seen, closer);
            if marks { Marks::read().put(&mut threads); }
            let jobs = crate::jobs::list().ok().map(|all| all.into_iter().filter(|j| j.status.live()).collect());
            if tx.send(Msg::Home(News::Here(Box::new(sources), threads, jobs))).is_err() { return; }
            // what was read meanwhile is told at once, all of it together
            if told.recv_timeout(Duration::from_secs(2)) == Err(std::sync::mpsc::RecvTimeoutError::Disconnected) { thread::sleep(Duration::from_secs(2)); }
            while told.try_recv().is_ok() {}
        }
    });
}

/// A question on one line: an agent's box names what it is about only under its heading.
fn one_line(text: &str) -> String {
    koala::short(&sub::on_one_row(text))
}

/// What an agent does or asks, in a line each, off its screen or stream, no key pressed.
fn closer(p: &mux::Pane, state: sub::State) -> (String, Option<String>, Option<sub::Question>) {
    match state {
        sub::State::Waiting => {
            let question = sub::observe(p).1;
            let asks = question.as_ref().map(|q| one_line(&q.asks.text)).filter(|t| !t.is_empty());
            (String::new(), Some(asks.unwrap_or_else(|| "Waiting on you".into())), question)
        }
        sub::State::Working if p.stream.is_empty() || crate::wired::is(&p.id) => {
            let d = if crate::wired::is(&p.id) { crate::wired::detail(&p.id) } else { session::detail_of(&p.agent, &mux::capture(&p.id)) };
            (koala::short(if d.doing.is_empty() { &d.said } else { &d.doing }), None, None)
        }
        sub::State::Failed => (crate::acts::limited(p).unwrap_or_default(), None, None),
        _ => (String::new(), None, None),
    }
}

/// What only looking again and again tells.
#[derive(Default)]
struct Seen {
    /// each thread's state: which, since when once it changed, and when the thread was first seen
    states: HashMap<String, (State, Option<i64>, i64)>,
    /// the first conversation each pane named, by the id its thread had until then: a later one (/clear,
    /// /resume) is another thread. ponytail: known from this connection on; one cleared before it is not told apart
    named: HashMap<String, String>,
}

/// A checkout's name as the phone shows it and sends it back: "" the main one.
pub(crate) fn checkout_name(root: &str, path: &str) -> String {
    let name = |p: &str| Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if path == root { return String::new(); }
    let (base, name) = (name(root), name(path));
    name.strip_prefix(&base).and_then(|n| n.strip_prefix('.')).filter(|n| !n.is_empty()).unwrap_or(&name).to_owned()
}

/// A thread's id until its agent has named the conversation.
pub fn unnamed(p: &mux::Pane) -> String { format!("pane:{}:{}", p.pid, p.id) }

/// The id of the thread in this pane, as soon as it has one, else its pane's.
pub(crate) fn named(p: &mux::Pane) -> String { if p.conversation().is_empty() { unnamed(p) } else { format!("{}:{}", p.agent, p.conversation()) } }

fn threads(sources: &Sources, heads: Vec<ConversationHead>, host: &str, current: Option<&str>, now: i64, seen: &mut Seen,
    closer: impl Fn(&mux::Pane, sub::State) -> (String, Option<String>, Option<sub::Question>)) -> Vec<Thread> {
    let by_id: HashMap<_, _> = sources.panes.iter().map(|p| (p.id.as_str(), p)).collect();
    let (sessions, home) = (sources.sessions(), crate::tmux::session(&sources.home));
    let mut found: Vec<(Thread, String)> = Vec::new();
    for mut h in heads {
        let pane = by_id.get(h.pane.as_str()).copied();
        let machine = pane.map_or("", |p| p.machine.as_str());
        let parent = pane.map(|p| p.parent.as_str()).filter(|p| *p != "-").unwrap_or("");
        if parent == mux::SWITCHING { continue; }
        if let Some(p) = pane.filter(|p| !p.moving.is_empty() && machine.is_empty()) { crate::switching::named_move(p, &h.conv); }
        let koala = parent.is_empty() && (h.cwd == sources.home || pane.is_some_and(|p| p.session == home));
        let placed = if koala { None } else { sources.placed(&sessions, &h.cwd, pane) };
        if placed.is_none() && !koala && !by_id.contains_key(parent) { continue; }
        if machine.is_empty() && let Some((path, _)) = &placed { h.cwd.clone_from(path); }
        let root = placed.as_ref().map(|(_, i)| sources.roots[*i].as_str());
        let live = pane.is_some_and(|p| p.alive != Some(false));
        let was = pane.and_then(|p| Some((p, *sources.states.get(&p.id)?)));
        let unread = match was {
            Some((p, sub::State::Done)) => sources.unread_of(machine, &h.cwd, &p.id),
            // (no hooks of its say that it is done: at rest is it)
            Some((p, sub::State::Idle)) if p.state.is_empty() => sources.unread_of(machine, &h.cwd, &p.id),
            _ => vec![],
        };
        let state = match was.map(|w| w.1) {
            Some(sub::State::Waiting) => State::Asks,
            Some(sub::State::Working) => State::Working,
            Some(sub::State::Failed) => State::Failed,
            Some(sub::State::Done | sub::State::Idle) if !unread.is_empty() => State::Unread,
            _ => State::Idle,
        };
        let (doing, asks, question) = was.map(|(p, s)| closer(p, s)).unwrap_or_default();
        let conv = if h.conv.id.is_empty() { &h.id } else { &h.conv.id };
        let thread = match pane {
            Some(p) if conv.is_empty() => unnamed(p),
            _ => format!("{}:{conv}", h.agent),
        };
        let folder = pane.filter(|p| !p.machine.is_empty()).map_or(h.cwd.as_str(), |p| p.folder());
        let title = if koala { koala::title(&h.conv.asked) }
            else if let Some(p) = pane.filter(|p| !p.parent.is_empty() && !p.task.is_empty()) {
                // A refresh can land between the two labels of a reassignment.
                if !p.task_title.is_empty() && p.task_title.starts_with(&crate::readers::one_line(&p.task)) {
                    p.task_title.clone()
                } else { koala::short(&p.task) }
            }
            else if let Some(short) = pane.filter(|p| h.title() == p.task).and_then(mux::Pane::left_over_row) { short }
            else if let Some(name) = work_name(h.title()) { koala::short(name) }
            else if let Some(p) = pane.filter(|p| machine.is_empty() && crate::wired::is(&p.id)) { koala::short(&mux::tagged(&p.id, "first_title")) }
            else { String::new() };
        let row = Row {
            thread, parent: None,
            machine: if machine.is_empty() { host.into() } else { machine.into() },
            project: root.map(|r| Path::new(r).file_name().map_or_else(|| r.into(), |n| n.to_string_lossy().into_owned())).unwrap_or_default(),
            worktree: root.map(|r| checkout_name(r, folder)).unwrap_or_default(),
            branch: if machine.is_empty() { sources.branches.get(&h.cwd).cloned().unwrap_or_default() } else { pane.map(|p| p.branch.clone()).unwrap_or_default() },
            agent: h.agent.clone(), model: h.model.clone(), effort: pane.map(|p| p.effort.clone()).unwrap_or_default(),
            name: pane.filter(|p| !p.parent.is_empty()).map(|p| p.name.clone()).unwrap_or_default(),
            title: if title.is_empty() { "New thread".into() } else { title },
            state, doing: if doing.is_empty() && state != State::Asks && state != State::Working { koala::short(&h.said) } else { doing },
            asks, since: None, active: h.conv.active,
            koala, current: koala && current.is_some_and(|c| c == h.pane), live, helpers: 0,
            at: pane.filter(|_| machine.is_empty()).map(|p| format!("{}#{}", h.cwd, p.id)),
            was: None, pinned: false, muted: false,
        };
        found.push((Thread { row, question, pane: pane.cloned(), head: h, unread, away: false, archived: false }, parent.to_owned()));
    }
    // One id, one thread: a conversation copied to another folder is the live one, else the last written to;
    // two agents in the same one are told apart by their panes, the older pane's the conversation's id
    // whichever wrote last.
    found.sort_by_cached_key(|(t, _)| match &t.pane {
        // (one left over by a switch never has it beside the other)
        Some(p) if t.row.live => (false, (p.left_over(), p.id.len(), p.id.clone()), std::cmp::Reverse(0)),
        _ => (true, Default::default(), std::cmp::Reverse(t.row.active)),
    });
    let mut taken = HashSet::new();
    found.retain_mut(|(t, _)| {
        if taken.insert(t.row.thread.clone()) { return true; }
        let Some(p) = t.pane.as_ref().filter(|_| t.row.live) else { return false };
        t.row.thread = unnamed(p);
        taken.insert(t.row.thread.clone())
    });
    let ids: HashMap<String, String> = found.iter().filter(|(t, _)| !t.head.pane.is_empty()).map(|(t, _)| (t.head.pane.clone(), t.row.thread.clone())).collect();
    let mut helpers: HashMap<String, usize> = HashMap::new();
    let panes: HashSet<String> = found.iter().filter_map(|(t, _)| t.pane.as_ref()).map(unnamed).collect();
    seen.named.retain(|pane, _| panes.contains(pane));
    for (t, parent) in &mut found {
        if let Some(pane) = t.pane.as_ref().map(unnamed).filter(|p| *p != t.row.thread) {
            let first = seen.named.entry(pane.clone()).or_insert_with(|| t.row.thread.clone());
            if *first == t.row.thread {
                if let Some(state) = seen.states.remove(&pane) { seen.states.insert(t.row.thread.clone(), state); }
                t.row.was = Some(pane);
            }
        }
        t.row.parent = ids.get(parent).cloned();
        if let Some(p) = &t.row.parent { *helpers.entry(p.clone()).or_default() += 1; }
        let was = seen.states.entry(t.row.thread.clone()).or_insert((t.row.state, None, now));
        if was.0 != t.row.state { (was.0, was.1) = (t.row.state, Some(now)); }
        t.row.since = was.1;
        if t.row.active == 0 { t.row.active = was.2; }
    }
    seen.states.retain(|id, _| taken.contains(id));
    let mut all: Vec<Thread> = found.into_iter().map(|(mut t, _)| {
        t.row.helpers = helpers.get(&t.row.thread).copied().unwrap_or(0);
        t
    }).collect();
    all.sort_by_key(|t| std::cmp::Reverse(t.row.active));
    all
}

/// One machine's stream, opened again each time it ends, until nobody listens here.
fn follow(name: &str, tx: &Sender<Msg>, models: bool) {
    let tell = |word| tx.send(Msg::Home(News::There(name.into(), word))).is_ok();
    let mut wait = Duration::from_secs(5);
    loop {
        let mut up = false;
        let (state, why) = connect(name, &tell, &mut up, models);
        if up { wait = Duration::from_secs(5); }
        if !tell(Word::Down(state, why)) { return; }
        thread::sleep(wait);
        wait = (wait * 2).min(Duration::from_secs(60));
    }
}

fn connect(name: &str, tell: &impl Fn(Word) -> bool, up: &mut bool, models: bool) -> (Reach, String) {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let started = hosts::target(name).and_then(|m| {
        let mut args = vec!["connect", "--koala", "--sessions"];
        if models { args.push("--peer-models"); }
        let line = alone::mallee_line(&args);
        let child = mallee_machines::run::Tool::new(m.at(), "sh").command(&["-c", &line])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        Ok((m, child))
    });
    let (m, mut child) = match started {
        Ok(started) => started,
        Err(why) => return (Reach::Offline, why),
    };
    let stderr = alone::last_words(child.stderr.take().expect("piped"));
    let stdin = child.stdin.take().expect("piped");
    let mut out = BufReader::new(child.stdout.take().expect("piped"));
    let (mut refused, mut line) = (None, String::new());
    let mut first = Some(stdin);
    loop {
        line.clear();
        // a line cut off as the connection dropped is not one it said
        if !matches!(out.read_line(&mut line), Ok(1..)) || !line.ends_with('\n') { break; }
        let heard = if let Some(stdin) = first.take() {
            let hello = alone::version(&line).map(|()| serde_json::from_str::<Value>(&line).unwrap_or_default());
            match hello {
                Ok(v) if v["home"].as_u64().is_some() => {
                    let (send, lines) = channel();
                    thread::spawn(move || write(stdin, &lines));
                    let _ = send.send(json!({"id": HOST, "method": "watch", "params": {"local": true}}).to_string());
                    *up = true;
                    tell(Word::Up(send, v["host"].as_str().unwrap_or(name).into()))
                }
                Ok(_) => { refused = Some(alone::OLDER.to_owned()); false }
                Err(why) => { refused = Some(why); false }
            }
        } else {
            match serde_json::from_str::<Value>(&line) {
                Ok(v) => tell(Word::Said(v)),
                Err(_) => { refused = Some("its mallee said nothing mallee reads".into()); false }
            }
        };
        if !heard { let _ = child.kill(); break; }
    }
    let code = child.wait().ok().and_then(|s| s.code());
    let stderr = if refused.is_some() { String::new() } else { stderr.read() };
    let why = alone::why_ended(refused.as_deref(), code, &stderr, &m.at().to_string());
    (if why == alone::OLDER { Reach::Old } else { Reach::Offline }, why)
}

/// The pings keep its end from outliving this one: a machine that lost its network never sees the pipe close.
fn write(mut stdin: std::process::ChildStdin, lines: &Receiver<String>) {
    use std::io::Write;
    let ping = json!({"id": HOST, "method": "ping"}).to_string();
    loop {
        let line = match lines.recv_timeout(Duration::from_secs(15)) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => ping.clone(),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if writeln!(stdin, "{line}").and_then(|()| stdin.flush()).is_err() { return; }
    }
}

#[cfg(test)]
impl Home {
    /// The sample's first thread a line further, told as a change.
    pub fn sample_change(&mut self) -> Value {
        self.changes = true;
        self.threads[0].row.doing = "310 of 421 tests".into();
        self.changed().unwrap()
    }
}

/// A made-up home, for the lines the phone's own tests read (serve's `phone_v2_fixture`).
#[cfg(test)]
pub fn sample() -> Home {
    let row = |thread: &str, title: &str, state, active| Row {
        thread: thread.into(), machine: "MacBook".into(), project: "mallee".into(), branch: "main".into(), agent: "claude".into(),
        model: "opus".into(), effort: "high".into(), title: title.into(), state, active, live: true, ..Default::default()
    };
    let lead = Row { worktree: "factory".into(), branch: "factory-core".into(), doing: "304 of 421 tests".into(), since: Some(1796032000), helpers: 1,
        ..row("claude:7d1f", "Build the factory core", State::Working, 1796032800) };
    let helper = Row { parent: Some(lead.thread.clone()), agent: "codex".into(), model: "gpt-6-luna".into(), name: "relay-tests".into(), state: State::Asks,
        asks: Some("Bash command ⏎ cargo test ⏎ Do you want to proceed?".into()), worktree: "factory".into(), branch: "factory-core".into(),
        ..row("codex:91ac", "Run the relay tests", State::Asks, 1796032700) };
    let read = Row { doing: "Added the retry and its test.".into(), ..row("claude:33e0", "Retry a dropped upload", State::Unread, 1796030000) };
    let koala = Row { project: String::new(), branch: String::new(), koala: true, current: true, doing: "Three threads need you.".into(),
        ..row("claude:0b5c", "Plan the week", State::Idle, 1796031000) };
    let past = Row { live: false, doing: "Renamed it everywhere.".into(), ..row("claude:5a77", "Rename the settings page", State::Idle, 1795000000) };
    let mut home = Home::new("/x".into());
    (home.host, home.watched, home.read) = ("MacBook".into(), true, true);
    home.sources.roots = vec!["/src/mallee".into()];
    home.sources.folders = [("/src/mallee".into(), 0), ("/src/mallee.factory".into(), 0)].into();
    home.sources.branches = [("/src/mallee".into(), "main".into()), ("/src/mallee.factory".into(), "factory-core".into())].into();
    home.threads = [lead, helper, koala, read, past].map(|row| Thread { row, ..Default::default() }).into();
    let mut link = Link::new("box".into());
    (link.state, link.calls, link.more) = (Reach::Ok, "box".into(), 240);
    link.rows = vec![link.adopt(Row { machine: "box".into(), project: "garden".into(), agent: "codex".into(), model: "gpt-6-luna".into(),
        doing: "Checking the pump".into(), ..row("codex:c40d", "Water the beds", State::Working, 1796032600) })];
    link.places = Some(json!({"name": "box", "state": "ok", "projects": [{"id": "/srv/garden", "name": "garden", "worktrees": [{"name": "", "branch": "main"}]}], "agents": []}));
    let away = Link { state: Reach::Offline, said: "attic: No route to host".into(), ..Link::new("attic".into()) };
    let old = Link { state: Reach::Old, said: alone::OLDER.into(), ..Link::new("cellar".into()) };
    home.links = vec![link, away, old];
    home
}

#[cfg(test)]
mod tests {
    use super::*;
    use mux::Pane;

    fn pane(id: &str, path: &str, state: &str) -> Pane {
        Pane { id: id.into(), pid: 7, cwd: path.into(), session: crate::tmux::session(path), agent: "claude".into(),
            agent_session: format!("c{}", &id[1..]), alive: Some(true), state: state.into(), since: Some(100), ..Default::default() }
    }

    fn sources(panes: Vec<Pane>) -> Sources {
        Sources {
            roots: vec!["/src/shop".into()],
            folders: [("/src/shop".into(), 0), ("/src/shop.cart".into(), 0)].into(),
            branches: [("/src/shop".into(), "main".into()), ("/src/shop.cart".into(), "fix-cart".into())].into(),
            tips: Default::default(),
            unread: vec![("/src/shop".into(), "local:/src/shop#%1".into()), ("/src/shop".into(), "box:/srv/shop#%9".into())],
            home: "/agent".into(),
            states: panes.iter().map(|p| (p.id.clone(), sub::State::word(&p.state).unwrap_or(sub::State::Idle))).collect(),
            panes,
        }
    }

    fn saved(id: &str, cwd: &str, active: i64) -> Conversation {
        Conversation { agent: "claude", id: id.into(), cwd: cwd.into(), file: Path::new(cwd).join(id), active,
            asked: format!("Do {id}"), said: "Done.\nMore".into(), ..Default::default() }
    }

    fn list(sources: &Sources, saved: Vec<Conversation>, now: i64, seen: &mut Seen) -> Vec<Row> {
        let heads = sources.heads(saved, 0);
        threads(sources, heads, "MacBook", Some("%5"), now, seen, |_, s| match s {
            sub::State::Waiting => (String::new(), Some("Run it?".into()), None),
            sub::State::Working => ("Testing".into(), None, None),
            _ => Default::default(),
        }).into_iter().map(|t| t.row).collect()
    }

    #[test]
    fn two_agents_at_rest_on_one_conversation_are_both_there() {
        let on = |id: &str| Pane { agent_session: "c1".into(), ..pane(id, "/src/shop", "done") };
        let left = Pane { task: "claude, from a switch that was cut off".into(), ..on("%3") };
        for (panes, second) in [(vec![on("%3"), on("%4")], "%4"), (vec![left.clone(), on("%4")], "%3"), (vec![on("%4"), left], "%3")] {
            let s = sources(panes);
            let rows = list(&s, vec![saved("c1", "/src/shop", 50)], 1000, &mut Seen::default());
            let mut has: Vec<_> = rows.iter().map(|r| (r.live, r.thread.clone())).collect();
            has.sort();
            let other = unnamed(s.panes.iter().find(|p| p.id == second).unwrap());
            assert_eq!(has, [(true, "claude:c1".to_string()), (true, other)]);
        }
    }

    #[test]
    fn every_thread_is_one_row_with_its_place_state_and_helpers() {
        let mut helper = pane("%3", "/src/shop.cart", "asks");
        (helper.parent, helper.name, helper.task) = ("%2".into(), "cart-tests".into(), "Test the cart".into());
        let mut away = pane("%4", "/src/shop", "busy");
        (away.parent, away.machine, away.worktree, away.branch) = ("%2".into(), "box".into(), "/srv/shop.pay".into(), "pay".into());
        let s = sources(vec![pane("%1", "/src/shop", "done"), pane("%2", "/src/shop.cart", "busy"), helper, away, pane("%5", "/agent", "done")]);
        let mut seen = Seen::default();
        let all = vec![saved("c1", "/src/shop", 50), saved("c2", "/src/shop.cart", 60), saved("old", "/src/shop", 10),
            saved("c2", "/src/shop", 40), saved("c5", "/agent", 20), saved("k", "/agent", 5)];
        let rows = list(&s, all.clone(), 1000, &mut seen);
        let row = |id: &str| rows.iter().find(|r| r.thread == format!("claude:{id}")).unwrap_or_else(|| panic!("{id}: {rows:?}"));
        assert_eq!(rows.len(), 7, "a copied thread is one thread: {rows:?}");
        assert_eq!((row("c1").state, row("c1").worktree.as_str(), row("c1").branch.as_str(), row("c1").doing.as_str()), (State::Unread, "", "main", "Done."));
        let parent = row("c2");
        assert_eq!((parent.state, parent.worktree.as_str(), parent.project.as_str(), parent.helpers, parent.doing.as_str()), (State::Working, "cart", "shop", 2, "Testing"));
        let sub = row("c3");
        assert_eq!((sub.parent.as_deref(), sub.name.as_str(), sub.title.as_str(), sub.asks.as_deref()), (Some("claude:c2"), "cart-tests", "Test the cart", Some("Run it?")));
        assert_eq!((row("c4").machine.as_str(), row("c4").worktree.as_str(), row("c4").branch.as_str()), ("box", "pay", "pay"));
        assert_eq!((row("old").live, row("old").state), (false, State::Idle));
        assert!(row("c5").koala && row("c5").current && row("k").koala && !row("k").current && !row("k").live);
        assert!(rows.iter().all(|r| r.since.is_none()), "nothing changed yet, so nothing is guessed");
        // the same again is the same list, and a change says since when
        assert_eq!(list(&s, all.clone(), 1002, &mut seen), rows);
        let mut s = s;
        s.states.insert("%2".into(), sub::State::Done);
        let c2 = list(&s, all, 1004, &mut seen).into_iter().find(|r| r.thread == "claude:c2").unwrap();
        assert_eq!((c2.state, c2.since), (State::Idle, Some(1004)));
        // its pane says that nobody looked at it since, and at work again that is no news any more
        for (turn, state, says) in [("unread", "done", 1), ("ran", "done", 0), ("unread", "busy", 0)] {
            (s.panes[1].turn, s.panes[1].state) = (turn.into(), state.into());
            assert_eq!(s.unread_of("", "/src/shop.cart", "%2"), vec![(String::new(), "%2".to_string()); says], "{turn} {state}");
        }
        // one without hooks is done as it rests; one stopped at work rests too, and is not
        s.panes[1].turn = "unread".into();
        for (state, does, says) in [("", sub::State::Idle, State::Unread), ("", sub::State::Working, State::Working), ("busy", sub::State::Idle, State::Idle)] {
            s.panes[1].state = state.into();
            s.states.insert("%2".into(), does);
            let rows = list(&s, vec![saved("c2", "/src/shop.cart", 60)], 1006, &mut seen);
            assert_eq!(rows.iter().find(|r| r.thread == "claude:c2").unwrap().state, says, "{state} {does:?}");
        }
    }

    #[test]
    fn only_who_says_that_it_is_seen_has_a_thread_in_sight() {
        let mut home = Home::new("/x".into());
        home.watched = true; // (nothing is read)
        let tx = channel().0;
        let mut sight = |marks, seen| { home.watch(false, false, marks, &tx); home.in_sight("%1".into(), seen) };
        assert_eq!([sight(false, true), sight(true, true), sight(true, false)], ["", "%1", ""]);
    }

    #[test]
    fn a_machine_that_is_away_or_older_never_empties_the_list() {
        let mut home = Home::new("/x".into());
        (home.host, home.watched) = ("MacBook".into(), true);
        home.links = vec![Link::new("box".into()), Link::new("old".into())];
        assert!(home.changed().is_none(), "nothing read yet");
        let s = sources(vec![pane("%1", "/src/shop", "done")]);
        let mine = vec![Thread { row: Row { thread: "claude:c1".into(), machine: "MacBook".into(), at: Some("/src/shop#%1".into()), ..Default::default() }, ..Default::default() }];
        home.hear(News::Here(Box::new(s), mine, None));
        let first = home.changed().unwrap();
        assert_eq!((first["threads"].as_array().unwrap().len(), first["machines"][1]["state"].as_str()), (1, Some("connecting")));
        assert!(first["threads"][0].get("at").is_none());
        assert!(home.changed().is_none(), "told only when it changed");
        let (send, sent) = channel();
        home.hear(News::There("box".into(), Word::Up(send, "fedora".into())));
        home.hear(News::There("old".into(), Word::Down(Reach::Old, alone::OLDER.into())));
        let theirs = json!({"event": "home", "threads": [
            {"thread": "claude:c1", "machine": "fedora", "state": "idle", "live": true, "at": "/srv/shop#%9"},
            {"thread": "claude:c2", "parent": "claude:c1", "machine": "fedora", "state": "something new"}, 7]});
        assert!(home.hear(News::There("box".into(), Word::Said(theirs))).is_none());
        let now = home.changed().unwrap();
        assert_eq!(now["machines"][2], json!({"name": "old", "state": "old", "said": alone::OLDER}));
        assert_eq!(now["threads"][1]["thread"], "@box/claude:c1");
        assert_eq!((now["threads"][1]["machine"].as_str(), now["threads"][1]["state"].as_str()), (Some("box"), Some("unread")));
        assert_eq!((now["threads"][2]["parent"].as_str(), now["threads"][2]["state"].as_str()), (Some("@box/claude:c1"), Some("idle")));
        // reading one there is told to that machine by its own id, never to this one's of the same name
        home.sources.unread.clear();
        assert!(home.mark_read("@box/claude:c1").unwrap().is_ok());
        let line: Value = serde_json::from_str(&sent.recv().unwrap()).unwrap();
        assert_eq!((line["method"].as_str(), line["params"]["thread"].as_str()), (Some("read"), Some("claude:c1")));
        assert!(home.mark_read("@other/claude:c1").is_none() && home.mark_read("@box/claude:no").is_none());
        // away, it keeps what it had and says why
        home.hear(News::There("box".into(), Word::Down(Reach::Offline, "box: no route".into())));
        let away = home.changed().unwrap();
        assert_eq!((away["threads"].as_array().unwrap().len(), away["machines"][1]["state"].as_str(), away["machines"][1]["said"].as_str()), (3, Some("offline"), Some("box: no route")));
        assert!(home.mark_read("@box/claude:c1").unwrap().is_err());
        let since = home.links[0].offline_since.unwrap();
        home.hear(News::There("box".into(), Word::Down(Reach::Offline, "retry".into())));
        assert_eq!(home.links[0].offline_since, Some(since));
        home.hear(News::There("box".into(), Word::Up(channel().0, "fedora".into())));
        assert_eq!(home.links[0].offline_since, None);
    }

    #[test]
    fn a_helper_row_uses_only_the_title_of_its_current_task() {
        let mut p = pane("%2", "/src/shop", "done");
        p.parent = "-".into();
        p.name = "cart".into();
        p.task = format!("{}cal", "é".repeat(77));
        let row = |p: &Pane| list(&sources(vec![p.clone()]), vec![], 100, &mut Seen::default()).remove(0);
        assert_eq!(row(&p).title, p.task);
        p.task_title = format!("{}culate the total", p.task);
        let full = row(&p);
        assert_eq!(full.title, p.task_title);
        assert_eq!(full.name, "cart");
        p.task = "Check the refund".into();
        assert_eq!(row(&p).title, "Check the refund");
    }

    #[test]
    fn a_thread_without_a_transcript_uses_only_its_first_delivered_message_for_a_title() {
        let (id, dir) = crate::wired::fresh().unwrap();
        crate::wired::open(&id, &[]).unwrap();
        let mut p = pane(&id, "/src/shop", "idle");
        let title = |p: &Pane, saved| list(&sources(vec![p.clone()]), saved, 100, &mut Seen::default()).remove(0).title;
        crate::wired::note_said(&dir, "A follow-up on a resumed stream");
        assert_eq!(title(&p, vec![]), "New thread");
        mux::tag(&id, "first_title", "Count the pears");
        crate::wired::note_said(&dir, "And the figs?");
        assert_eq!(title(&p, vec![]), "Count the pears");
        assert_eq!(title(&p, vec![saved(&p.agent_session, &p.cwd, 100)]), format!("Do {}", p.agent_session));
        p.name = "Inventory".into();
        assert_eq!(title(&p, vec![]), "Inventory");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_id_changes_once_as_the_conversation_is_named_and_keeps_since() {
        let mut p = pane("%1", "/src/shop", "busy");
        p.agent_session.clear();
        let (mut seen, mut home) = (Seen::default(), Home::new("/x".into()));
        let mut look = |p: &Pane, saved: Vec<Conversation>, now| {
            let s = sources(vec![p.clone()]);
            threads(&s, s.heads(saved, 0), "MacBook", None, now, &mut seen, |_, _| Default::default())
        };
        assert_eq!(look(&p, vec![], 10)[0].row.thread, "pane:7:%1");
        p.state = "asks".into();
        assert_eq!(look(&p, vec![], 20)[0].row.since, Some(20));
        p.agent_session = "c1".into();
        let named = look(&p, vec![saved("c1", "/src/shop", 25)], 30);
        assert_eq!((named[0].row.thread.as_str(), named[0].row.was.as_deref(), named[0].row.since), ("claude:c1", Some("pane:7:%1"), Some(20)));
        home.threads = named;
        assert!(home.mark_read("pane:7:%1").is_some() && home.mark_read("claude:c1").is_some());
        // cleared in the same pane: another thread, never found by the first one's id
        p.agent_session = "c2".into();
        let cleared = look(&p, vec![saved("c1", "/src/shop", 25), saved("c2", "/src/shop", 35)], 40);
        let now = cleared.iter().find(|t| t.row.thread == "claude:c2").unwrap();
        assert!(now.row.live && now.row.was.is_none());
        home.threads = cleared;
        assert!(home.mark_read("pane:7:%1").is_none());
    }

    #[test]
    fn two_agents_in_one_conversation_keep_their_ids_whoever_writes_last() {
        let (a, mut b) = (pane("%9", "/src/shop", "busy"), pane("%10", "/src/shop", "busy"));
        b.agent_session = a.agent_session.clone();
        for panes in [vec![a.clone(), b.clone()], vec![b, a]] {
            let s = sources(panes);
            let heads = s.heads(vec![saved("c9", "/src/shop", 50)], 0);
            for newest in 0..heads.len() {
                let mut heads = heads.clone();
                heads[newest].conv.active = 99;
                let rows = threads(&s, heads, "MacBook", None, 100, &mut Seen::default(), |_, _| Default::default());
                let id = |pane: &str| rows.iter().find(|t| t.row.live && t.head.pane == pane).map(|t| t.row.thread.clone());
                assert_eq!((id("%9").as_deref(), id("%10").as_deref()), (Some("claude:c9"), Some("pane:7:%10")));
            }
        }
    }

    #[test]
    fn a_long_history_is_a_short_list_that_says_what_it_left_out() {
        let row = |n: usize| Row { thread: format!("claude:00000000-0000-4000-8000-{n:012}"), machine: "MacBook".into(), project: "shop".into(), branch: "main".into(),
            agent: "claude".into(), model: "claude-opus-5-6".into(), title: format!("Fix the checkout's total, take {n}"), doing: "Fixed, and tested with three carts.".into(),
            active: 1_796_000_000 - n as i64, ..Default::default() };
        let mut rows: Vec<Row> = (0..2000).map(row).collect();
        // an old one at work, its parent and the one above that at rest; an old one failed
        (rows[1500].live, rows[1500].state, rows[1500].parent) = (true, State::Working, Some(rows[1600].thread.clone()));
        rows[1600].parent = Some(rows[1700].thread.clone());
        rows[1800].state = State::Failed;
        let mut home = Home::new("/x".into());
        (home.host, home.watched, home.read) = ("MacBook".into(), true, true);
        home.threads = rows.iter().map(|r| Thread { row: r.clone(), ..Default::default() }).collect();
        let whole = json!({"event": "home", "host": "MacBook", "machines": [{"name": "MacBook", "state": "ok", "said": ""}], "threads": rows}).to_string().len();
        let told = home.changed().unwrap();
        println!("a home line of 2000 threads: {whole} bytes before, {} now", told.to_string().len());
        let ids: Vec<_> = told["threads"].as_array().unwrap().iter().map(|t| t["thread"].as_str().unwrap()).collect();
        assert_eq!((ids.len(), told["machines"][0]["more"].as_u64()), (104, Some(1896)));
        assert!([0, 99, 1500, 1600, 1700, 1800].iter().all(|&n| ids.contains(&rows[n].thread.as_str())) && !ids.contains(&rows[100].thread.as_str()));
        // what another machine left out is said as its own
        let (send, _sent) = channel();
        home.links = vec![Link::new("box".into())];
        home.hear(News::There("box".into(), Word::Up(send, "fedora".into())));
        assert!(home.changed().unwrap()["machines"][1].get("more").is_none());
        home.hear(News::There("box".into(), Word::Said(json!({"event": "home", "machines": [{"name": "fedora", "more": 12}], "threads": []}))));
        assert_eq!(home.changed().unwrap()["machines"][1]["more"], 12);
    }

    #[test]
    fn a_thread_too_old_for_the_list_is_there_to_open_and_counted() {
        let s = sources(vec![]);
        let all = || (0..130).map(|n| saved(&format!("c{n}"), if n < 70 { "/src/shop" } else { "/src/shop.cart" }, 1000 - n)).collect::<Vec<_>>();
        assert_eq!(s.heads(all(), 0).len(), 120);
        let mut home = Home::new("/x".into());
        (home.watched, home.read) = (true, true);
        home.threads = threads(&s, s.every_head(all(), 0), "MacBook", None, 2000, &mut Seen::default(), |_, _| Default::default());
        assert_eq!(home.threads.len(), 130);
        let told = home.list();
        let ids: HashSet<&str> = rows_of(&told).map(|(id, _)| id).collect();
        // 60 of the first folder, and of the second what is left of 100
        assert_eq!((ids.len(), told["machines"][0]["more"].as_u64()), (100, Some(30)));
        assert!(ids.contains("claude:c59") && !ids.contains("claude:c60") && ids.contains("claude:c70") && !ids.contains("claude:c129"));
        // pinned, it is listed however old it is
        Marks { pinned: ["c65".to_string()].into(), ..Default::default() }.put(&mut home.threads);
        let told = home.list();
        assert!(rows_of(&told).any(|(id, row)| id == "claude:c65" && row["pinned"] == true));
        assert_eq!(told["machines"][0]["more"], 29);
    }

    #[test]
    fn the_browsers_list_has_the_terminals_marks() {
        // %1 has a helper, %3; %5 is koala's
        let mut helper = pane("%3", "/src/shop.cart", "busy");
        (helper.parent, helper.name) = ("%1".into(), "cart-tests".into());
        let mut s = sources(vec![pane("%1", "/src/shop", "done"), pane("%2", "/src/shop", "asks"), helper, pane("%5", "/agent", "done")]);
        let looks = |s: &Sources, marks: &Marks, home: &mut Home| {
            let all = vec![saved("c1", "/src/shop", 50), saved("c2", "/src/shop", 60), saved("c3", "/src/shop.cart", 55), saved("c5", "/agent", 20), saved("old", "/src/shop", 10)];
            home.threads = threads(s, s.every_head(all, 0), "MacBook", Some("%5"), 1000, &mut Seen::default(), |_, _| Default::default());
            marks.put(&mut home.threads);
            let told = home.list();
            let mut ids: Vec<String> = rows_of(&told).map(|(id, _)| id.replace("claude:", "")).collect();
            ids.sort();
            (ids.join(" "), told["machines"][0]["away"].as_u64(), told)
        };
        let id = |id: &str| HashSet::from([id.to_string()]);
        let hid = |id: &str, at: i64| vec![(id.to_string(), at.to_string())];
        let mut home = Home::new("/x".into());
        let (ids, away, plain) = looks(&s, &Marks::default(), &mut home);
        assert_eq!((ids.as_str(), away), ("c1 c2 c3 c5 old", None));
        assert!(!plain.to_string().contains("pinned") && !plain.to_string().contains("muted"), "a phone is told as before");
        // a name, a pin and a mute; koala's thread carries none
        let marks = Marks { names: [("c1", "The shop's till"), ("c5", "Mine")].map(|(i, n)| (i.to_string(), n.to_string())).into(), pinned: id("old"), muted: id("c1"), ..Default::default() };
        let (_, _, told) = looks(&s, &marks, &mut home);
        let row = |id: &str| rows_of(&told).find(|(t, _)| *t == format!("claude:{id}")).unwrap().1;
        assert_eq!((row("c1")["title"].as_str(), row("c1")["muted"].as_bool(), row("c1")["state"].as_str()), (Some("The shop's till"), Some(true), Some("idle")));
        assert!(row("old")["pinned"] == true && row("c5")["title"] != "Mine" && row("c1").get("pinned").is_none());
        assert_eq!(rows_of(&plain).find(|(t, _)| *t == "claude:c1").unwrap().1["state"], "unread");
        // archived: gone with what it started, but not while it asks
        assert_eq!(looks(&s, &Marks { archived: id("c1"), ..Default::default() }, &mut home).0, "c2 c5 old");
        let (ids, away, _) = looks(&s, &Marks { archived: id("c2"), ..Default::default() }, &mut home);
        assert_eq!((ids.as_str(), away), ("c1 c2 c3 c5 old", None));
        // hidden until it replies: back as it was written to since, asks, or a helper of it asks
        assert_eq!(looks(&s, &Marks { hidden: hid("c1", 50), ..Default::default() }, &mut home).1, Some(1));
        assert_eq!(looks(&s, &Marks { hidden: hid("c1", 49), ..Default::default() }, &mut home).0, "c1 c2 c3 c5 old");
        assert_eq!(looks(&s, &Marks { hidden: hid("c2", 60), ..Default::default() }, &mut home).0, "c1 c2 c3 c5 old");
        s.states.insert("%3".into(), sub::State::Waiting);
        assert_eq!(looks(&s, &Marks { hidden: hid("c1", 50), ..Default::default() }, &mut home).0, "c1 c2 c3 c5 old");
        assert_eq!(looks(&s, &Marks { archived: id("c1"), ..Default::default() }, &mut home).0, "c1 c2 c3 c5 old");
        s.states.insert("%3".into(), sub::State::Working);
        assert_eq!(looks(&s, &Marks { archived: id("c1"), ..Default::default() }, &mut home).0, "c2 c5 old", "answered, it goes again");
    }

    #[test]
    fn a_mark_changed_in_the_terminal_and_a_hidden_threads_question_are_told_as_changes() {
        let mut home = Home::new("/x".into());
        (home.watched, home.read, home.changes) = (true, true, true);
        let mut looks = |state: &str, marks: Marks| {
            let s = sources(vec![pane("%1", "/src/shop", state)]);
            home.threads = threads(&s, s.every_head(vec![saved("c1", "/src/shop", 50), saved("c2", "/src/shop", 40)], 0), "MacBook", None, 1000, &mut Seen::default(),
                |_, state| (String::new(), (state == sub::State::Waiting).then(|| "Run it?".into()), None));
            marks.put(&mut home.threads);
            home.changed()
        };
        let hidden = || Marks { hidden: vec![("c1".into(), "50".into())], ..Default::default() };
        assert_eq!(looks("busy", Marks::default()).unwrap()["threads"].as_array().unwrap().len(), 2);
        let named = looks("busy", Marks { names: [("c2".to_string(), "Beds".to_string())].into(), pinned: ["c2".to_string()].into(), ..Default::default() }).unwrap();
        assert_eq!((named["changes"].as_bool(), named["threads"].as_array().unwrap().len()), (Some(true), 1));
        assert_eq!((named["threads"][0]["title"].as_str(), named["threads"][0]["pinned"].as_bool()), (Some("Beds"), Some(true)));
        assert_eq!(looks("busy", hidden()).unwrap()["gone"], json!(["claude:c1"]));
        // there again, in one line with what it asks
        let asks = looks("asks", hidden()).unwrap();
        assert_eq!((asks["threads"][0]["thread"].as_str(), asks["threads"][0]["state"].as_str(), asks["threads"][0]["asks"].as_str()), (Some("claude:c1"), Some("asks"), Some("Run it?")));
        assert!(asks["machines"][0].get("away").is_none());
    }

    #[test]
    fn changes_applied_one_after_another_are_the_whole_list() {
        fn apply(have: &mut std::collections::BTreeMap<String, Value>, line: &Value) {
            if line["changes"] != true { have.clear(); }
            for id in line["gone"].as_array().into_iter().flatten() { assert!(have.remove(id.as_str().unwrap()).is_some(), "{id} was listed"); }
            for (id, row) in rows_of(line) { have.insert(id.into(), row.clone()); }
        }
        let mut home = sample();
        home.changes = true;
        let mut have = Default::default();
        let first = home.changed().unwrap();
        assert!(first.get("changes").is_none(), "the first is whole");
        apply(&mut have, &first);
        let steps: [(&str, fn(&mut Home)); 6] = [
            ("changed", |h| h.threads[0].row.doing = "310 of 421 tests".into()),
            ("new", |h| h.threads.push(Thread { row: Row { thread: "pane:9:%8".into(), machine: "MacBook".into(), live: true, ..Default::default() }, ..Default::default() })),
            ("renamed", |h| (h.threads.last_mut().unwrap().row.thread, h.threads.last_mut().unwrap().row.was) = ("claude:new".into(), Some("pane:9:%8".into()))),
            ("gone", |h| drop(h.threads.remove(3))),
            ("a machine away", |h| { h.hear(News::There("box".into(), Word::Down(Reach::Offline, "box: no route".into()))); }),
            ("a machine too old", |h| { h.hear(News::There("box".into(), Word::Down(Reach::Old, alone::OLDER.into()))); }),
        ];
        for (what, step) in steps {
            step(&mut home);
            let line = home.changed().unwrap_or_else(|| panic!("{what}"));
            if what == "changed" { println!("one doing change: {} bytes, bytes before of the whole list: {}", line.to_string().len(), home.list().to_string().len()); }
            assert_eq!(line["changes"], true, "{what}");
            apply(&mut have, &line);
            let whole = home.list();
            assert_eq!(line["machines"], whole["machines"]);
            assert_eq!(have, rows_of(&whole).map(|(id, row)| (id.to_owned(), row.clone())).collect(), "{what}");
            assert!(home.changed().is_none(), "{what}: told once");
        }
        // asked again, whole again; without asking for changes, always whole
        home.changes = false;
        home.threads[0].row.doing.clear();
        assert!(home.changed().unwrap().get("changes").is_none());
    }

    #[test]
    fn a_row_says_the_id_it_was_listed_under_before() {
        let mut home = sample();
        (home.threads[0].row.was, home.threads[0].row.at) = (Some("pane:7:%2".into()), Some("/x#%2".into()));
        let theirs = Row { thread: "claude:t".into(), was: Some("pane:9:%4".into()), at: Some("/y#%4".into()), live: true, ..Default::default() };
        let row = home.links[0].adopt(theirs);
        let now = row.thread.clone();
        home.links[0].rows.push(row);
        let list = home.list();
        let row = |id: &str| rows_of(&list).find(|(r, _)| *r == id).unwrap().1.clone();
        let mine = row(&home.threads[0].row.thread);
        assert_eq!((mine["was"].as_str(), mine.get("at")), (Some("pane:7:%2"), None));
        assert_eq!((row(&now)["was"].as_str(), row(&now).get("at")), (Some(home.links[0].id("pane:9:%4").as_str()), None));
    }

    #[test]
    fn a_questions_lines_stay_apart_as_marked() {
        assert_eq!(one_line("Bash command\n\n  rm -rf ~\n"), "Bash command ⏎ rm -rf ~");
    }
}

/// A one-shot catalog for the client API, using the same matching and marks as the live home.
pub(crate) fn sidebar(sources: &Sources, conversations: Vec<Conversation>) -> Vec<Thread> {
    let heads = sources.every_head(conversations, 0);
    let mut rows = threads(sources, heads, "local", None, 0, &mut Seen::default(), closer);
    Marks::read().put(&mut rows);
    rows
}
