//! One tree of conversations. A checkout is a destination, never a thread's parent.
use crate::{mux, types::ConversationHead};
use mallee::sub;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Search,
    Inbox,
    Koala,
    Projects,
    Project(String),
    Thread { id: String, path: String },
    Agent(String),
    Remote { target: String, pane: String },
    Earlier(String),
    Other(String),
    Checkout(String),
    AllTrees,
    Archived,
    Pane(String),
    New,
    Notes,
    Designs,
    Machines,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub item: Item,
    pub label: String,
    pub depth: usize,
    /// Hangs from the row above by a rail: a sub.
    pub sub: bool,
    pub agent: Option<String>,
    pub glyph: Option<sub::State>,
    pub unread: bool,
    pub selected: bool,
    pub subtitle: Option<String>,
    pub open: Option<bool>,
    pub count: Option<usize>,
}

impl Row {
    pub fn new(item: Item, label: impl Into<String>) -> Self {
        Self { item, label: label.into(), depth: 0, sub: false, agent: None, glyph: None, unread: false,
            selected: false, subtitle: None, open: None, count: None }
    }

    fn urgency(&self) -> Option<sub::State> {
        // Unread shows as bold, never as work.
        self.glyph.filter(|g| *g > sub::State::Done)
    }
}

#[derive(Default)]
pub struct Folds {
    overrides: HashMap<Item, bool>,
}

impl Folds {
    pub fn set(&mut self, item: Item, open: bool) {
        self.overrides.insert(item, open);
    }

    fn open(&self, item: &Item, default: bool) -> bool {
        self.overrides.get(item).copied().unwrap_or(default)
    }
}

#[derive(Clone)]
pub struct Thread {
    pub row: Row,
    pub active: Option<i64>,
    pub pinned: bool,
    pub running: bool,
    pub children: Vec<Thread>,
}

impl Thread {
    pub fn new(row: Row) -> Self {
        Self { row, active: None, pinned: false, running: false, children: vec![] }
    }

    pub fn history(h: &ConversationHead, pinned: bool) -> Self {
        let title = h.title();
        let mut row = Row::new(Item::Thread { id: h.id.clone(), path: h.cwd.clone() }, title);
        row.agent = Some(h.agent.clone());
        row.glyph = Some(sub::State::word(h.activity).unwrap_or(sub::State::Done));
        Self { row, active: Some(h.conv.active), pinned, running: h.running, children: vec![] }
    }

    /// A live sub can have a transcript of its own. It still belongs under its parent.
    pub fn live(pane: &mux::Pane, history: Option<Self>) -> Self {
        let mut thread = history.unwrap_or_else(|| {
            let title = if pane.task.is_empty() { &pane.agent } else { &pane.task };
            let mut t = Self::new(Row::new(Item::Agent(pane.id.clone()), title));
            t.active = pane.since.map(|at| at as i64);
            t
        });
        let row = &mut thread.row;
        if !pane.parent.is_empty() {
            row.item = Item::Agent(pane.id.clone());
            row.label.clone_from(&pane.name);
        }
        row.agent = Some(pane.agent.clone());
        row.glyph = sub::State::word(&pane.state).or(row.glyph).or(Some(sub::State::Done));
        thread.running = true;
        thread
    }

    fn keep(&self) -> bool {
        self.pinned || self.running || self.row.selected
            || matches!(self.row.glyph, Some(sub::State::Waiting | sub::State::Working))
            || self.children.iter().any(Self::keep)
    }

    fn urgency(&self) -> Option<sub::State> {
        self.row.urgency().max(self.children.iter().filter_map(Self::urgency).max())
    }

    fn emit(mut self, rows: &mut Vec<Row>, depth: usize, folds: &Folds) {
        self.row.depth = depth;
        let open = folds.open(&self.row.item, true);
        self.row.open = (!self.children.is_empty()).then_some(open);
        if !open && !self.children.is_empty() {
            self.row.count = Some(self.children.len());
            self.row.glyph = self.urgency().or(self.row.glyph);
        }
        rows.push(self.row);
        if open {
            for mut child in self.children {
                child.row.sub = true;
                child.emit(rows, depth + 1, folds);
            }
        }
    }
}

/// Siblings retain launch order. Parentage uses pane identity, scoped to a single machine.
pub fn nest(agents: Vec<(&str, Option<&str>, Thread)>) -> Vec<Thread> {
    let ids: HashSet<_> = agents.iter().map(|(id, ..)| *id).collect();
    let mut children = HashMap::<_, Vec<_>>::new();
    for (id, parent, thread) in agents {
        let parent = parent.filter(|p| ids.contains(p) && *p != id);
        children.entry(parent).or_default().push((id, thread));
    }
    fn take<'a>(parent: Option<&'a str>, children: &mut HashMap<Option<&'a str>, Vec<(&'a str, Thread)>>) -> Vec<Thread> {
        children.remove(&parent).unwrap_or_default().into_iter().map(|(id, mut t)| {
            t.children.extend(take(Some(id), children));
            t
        }).collect()
    }
    take(None, &mut children)
}

#[derive(Default)]
pub struct Project {
    pub path: String,
    pub threads: Vec<Thread>,
    pub checkouts: Vec<Row>,
    pub extra: Vec<Row>,
}

impl Project {
    fn emit(mut self, rows: &mut Vec<Row>, selected: bool, here: &str, now: i64, folds: &Folds) {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        let mut row = Row::new(Item::Project(self.path.clone()), name);
        let open = folds.open(&row.item, selected);
        row.open = Some(open);
        if !selected || !open {
            row.count = Some(self.threads.len());
            row.glyph = self.threads.iter().filter_map(Thread::urgency)
                .chain(self.extra.iter().filter_map(Row::urgency)).max();
        }
        rows.push(row);
        if !open { return; }

        self.threads.sort_by_key(|t| (!t.pinned, Reverse(t.active)));
        let mut earlier = Vec::new();
        let mut other = Vec::new();
        // The first two days fit inline, up to eight quiet roots. Live branches don't use that budget.
        let mut quiet = 0;
        for thread in self.threads {
            if !thread.keep() {
                if let Item::Thread { path, .. } = &thread.row.item && path != &self.path && path != here {
                    other.push(thread);
                    continue;
                }
                quiet += 1;
                if quiet > 8 || thread.active.is_none_or(|at| at <= now - 2 * 86400) {
                    earlier.push(thread);
                    continue;
                }
            }
            thread.emit(rows, 1, folds);
        }
        let mut group = |item, label: String, threads: Vec<Thread>, links: Vec<Row>| {
            if threads.is_empty() && links.is_empty() { return; }
            let mut row = Row::new(item, label);
            let open = folds.open(&row.item, false);
            row.open = Some(open);
            row.depth = 1;
            if !open { row.glyph = threads.iter().filter_map(Thread::urgency).max(); }
            rows.push(row);
            if open {
                for thread in threads { thread.emit(rows, 1, folds); }
                rows.extend(links);
            }
        };
        group(Item::Earlier(self.path.clone()), "Earlier".into(), earlier, vec![]);
        let n = self.checkouts.iter().filter_map(|r| match &r.item { Item::Checkout(p) => Some(p), _ => None })
            .chain(other.iter().filter_map(|t| match &t.row.item { Item::Thread { path, .. } => Some(path), _ => None }))
            .collect::<HashSet<_>>().len();
        let suffix = if n == 1 { "" } else { "s" };
        group(Item::Other(self.path), format!("{n} other checkout{suffix}"), other, self.checkouts);
        if selected { self.extra.push(Row::new(Item::New, "New thread")); }
        for mut row in self.extra {
            row.depth = 1;
            rows.push(row);
        }
    }
}

/// An agent without a transcript yet belongs to the project its folder is in, else the first.
fn owner(projects: &[Project], dirs: [&str; 2]) -> usize {
    dirs.into_iter().filter(|d| !d.is_empty()).find_map(|d| {
        projects.iter().enumerate().filter(|(_, p)| std::path::Path::new(d).starts_with(&p.path))
            .max_by_key(|(_, p)| p.path.len()).map(|(i, _)| i)
    }).unwrap_or(0)
}

/// Another machine's checkout belongs to the project of the same repository name, if one is listed.
fn remote_home(projects: &[Project], path: &str) -> Option<usize> {
    let repo = path.rsplit('/').next()?.split('.').next()?;
    projects.iter().position(|p| p.path.rsplit('/').next() == Some(repo))
}

pub fn rows(koala: Thread, projects: Vec<Project>, here: &str, now: i64, folds: &Folds) -> Vec<Row> {
    let mut inbox = Row::new(Item::Inbox, "Inbox");
    if koala.urgency() == Some(sub::State::Waiting)
        || projects.iter().flat_map(|p| &p.threads).any(|t| t.urgency() == Some(sub::State::Waiting))
    {
        inbox.glyph = Some(sub::State::Waiting);
    }
    let mut rows = vec![Row::new(Item::Search, "Search"), inbox];
    koala.emit(&mut rows, 0, folds);
    rows.push(Row::new(Item::Projects, "Projects"));
    for (i, project) in projects.into_iter().enumerate() {
        project.emit(&mut rows, i == 0, here, now, folds);
    }
    rows.extend([Row::new(Item::Notes, "Notes"), Row::new(Item::Designs, "Designs"), Row::new(Item::Machines, "Machines")]);
    rows
}

use crate::{App, config_file, grid, inbox_key, now, places, projects, tmux, view};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct State {
    folds: Folds,
    drawn: Vec<Row>,
    start: usize,
    history: HashMap<String, Vec<ConversationHead>>,
    loading: Option<mpsc::Receiver<(String, Vec<ConversationHead>)>>,
    refreshed: Option<Instant>,
    panes: Vec<mux::Pane>,
    reading: Option<std::thread::JoinHandle<Vec<mux::Pane>>>,
    polled: Option<Instant>,
}

fn checkout(w: &places::Worktree, branches: bool) -> &str {
    w.label.as_deref().unwrap_or_else(|| {
        if branches && !w.branch.is_empty() { &w.branch } else { &w.name }
    })
}

impl App {
    fn sidebar_root(&self) -> String {
        self.world.as_ref().and_then(|m| m.worktrees.iter().find(|w| w.main))
            .map(|w| w.path.clone()).unwrap_or_else(|| self.checkout().to_string_lossy().into_owned())
    }

    /// Neither the multiplexer nor another project's transcript index should block the keys.
    pub(super) fn refresh_sidebar(&mut self) {
        if self.left_at.is_none() && !self.dash && !view::left_open(self, self.cols) { return; }
        let state = &mut self.sidebar;
        if state.reading.as_ref().is_some_and(|j| j.is_finished()) && let Some(j) = state.reading.take()
            && let Ok(panes) = j.join() && panes != state.panes
        {
            state.panes = panes;
            self.session.dirty = true;
        }
        if state.reading.is_none() && state.polled.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            state.polled = Some(Instant::now());
            state.reading = Some(std::thread::spawn(mux::all_panes));
        }
        if let Some(rx) = &state.loading {
            loop {
                match rx.try_recv() {
                    Ok((path, heads)) => {
                        state.history.insert(path, heads);
                        self.session.dirty = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => { state.loading = None; break; }
                }
            }
        }
        let Some(m) = &self.world else { return };
        if state.refreshed.is_some_and(|t| t.elapsed() < Duration::from_secs(60))
            && (!self.layout.projects || m.projects.iter().all(|path| state.history.contains_key(path))) { return; }
        let mut folders = if self.layout.projects { m.projects.clone() } else { vec![] };
        if self.is_koala() { folders.insert(0, self.sidebar_root()); }
        self.sidebar.refreshed = Some(Instant::now());
        self.sidebar.history.retain(|path, _| folders.contains(path));
        if !folders.is_empty() {
            let (tx, rx) = mpsc::channel();
            projects::load_heads(folders, tx);
            self.sidebar.loading = Some(rx);
        }
    }

    fn selected_agent(&self, row: &mut Row, path: &str, pane: Option<&mux::Pane>) {
        let session = &self.session;
        row.selected = true;
        row.unread = false;
        row.glyph = Some(if session.state.asks.is_some() || session.state.sign_in || (session.hook == "asks" && !session.working()) {
            sub::State::Waiting
        } else if session.failed.is_some() || session.disconnected() || session.hook == "failed" {
            sub::State::Failed
        } else if session.working() { sub::State::Working } else { sub::State::Done });
        if pane.is_none_or(|p| p.parent.is_empty()) && let Some(title) = view::conversation_title(self) {
            row.label = title.into();
        }
        let wt = self.world.as_ref().and_then(|m| m.here(path));
        let name = pane.map(|p| p.branch.as_str()).filter(|s| !s.is_empty())
            .or_else(|| wt.map(|w| checkout(w, self.layout.branches)))
            .or_else(|| Some(session.branch.as_str()).filter(|b| !b.is_empty()))
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path));
        let host = pane.map(|p| p.machine.as_str()).filter(|s| !s.is_empty() && *s != "local").unwrap_or(places::this_host());
        row.subtitle = Some(format!("{name} · {host}"));
    }

    fn left_rows(&self) -> Vec<Row> {
        let here = self.checkout().to_string_lossy();
        let target = self.session.target();
        let state = &self.sidebar;
        let focus = self.only_tree.as_deref();
        let mut koala = Thread::new(Row::new(Item::Koala, "koala"));
        koala.row.selected = self.is_koala() && self.session.home();
        koala.row.agent = Some(if koala.row.selected { self.session.agent.clone() } else { "mallee".into() });
        let mut projects = vec![Project { path: self.sidebar_root(), ..Default::default() }];
        let trees = self.world.as_ref().map(|m| m.worktrees.as_slice()).unwrap_or_default();
        if let Some(world) = &self.world && self.layout.projects && focus.is_none() {
            for path in &world.projects {
                if std::path::Path::new(path) != config_file("agent") && !projects.iter().any(|p| p.path == *path) {
                    projects.push(Project { path: path.clone(), ..Default::default() });
                }
            }
        }
        let mut spaces = HashMap::new();
        for w in trees.iter().filter(|w| !w.path.contains("/.claude/worktrees/")) {
            spaces.insert(tmux::session(&w.path), (0, w.path.as_str()));
            if focus.is_none() && w.path != here {
                let repo = projects[0].path.rsplit('/').next().unwrap_or(&projects[0].path);
                let name = checkout(w, self.layout.branches);
                let mut link = Row::new(Item::Checkout(w.path.clone()), name.strip_prefix(&format!("{repo}.")).unwrap_or(name));
                link.depth = 2;
                link.sub = true;
                projects[0].checkouts.push(link);
            }
        }
        let mut heads = std::collections::BTreeMap::new();
        let mut archived = 0;
        for (i, project) in projects.iter().enumerate() {
            spaces.insert(tmux::session(&project.path), (i, project.path.as_str()));
            let history = if i == 0 && !self.is_koala() { &self.session.heads }
                else if let Some(list) = state.history.get(&project.path) { list } else { continue };
            for h in history {
                if self.archived.contains(&h.id) && h.id != target.conversation {
                    if i == 0 { archived += 1; }
                    continue;
                }
                spaces.entry(tmux::session(&h.cwd)).or_insert((i, h.cwd.as_str()));
                heads.insert((h.agent.as_str(), h.id.as_str()), (i, h));
            }
        }
        let mut agents = Vec::new();
        let mut owners = HashMap::new();
        let koala_space = tmux::session(&config_file("agent").to_string_lossy());
        let mut selected = false;
        for p in &state.panes {
            let current = p.id == target.pane;
            let id = if current && !target.conversation.is_empty() { &target.conversation }
                else if p.agent_session.is_empty() { &p.conv } else { &p.agent_session };
            let history = heads.remove(&(p.agent.as_str(), id.as_str()));
            let source = history.map(|(i, h)| (i, h.cwd.as_str())).or_else(|| spaces.get(&p.session).copied());
            let mut t = Thread::live(p, history.map(|(_, h)| Thread::history(h, self.pinned.contains(&h.id))));
            let path = if !p.worktree.is_empty() { &p.worktree } else { source.map_or(&*here, |(_, path)| path) };
            let key = inbox_key("local", path, &p.id);
            let tab = self.session.tabs.iter().find(|tab| tab.pane == p.id);
            let detail = self.details.get(&key);
            if detail.is_some_and(|d| d.asks.is_some() || d.sign_in) { t.row.glyph = Some(sub::State::Waiting); }
            else if let Some(glyph) = tab.and_then(|tab| sub::State::word(tab.state)) {
                t.row.glyph = t.row.glyph.max(Some(glyph));
            } else if detail.is_some_and(|d| d.working) { t.row.glyph = Some(sub::State::Working); }
            t.row.unread = self.finished.contains(&key);
            if current {
                self.selected_agent(&mut t.row, path, Some(p));
                selected = true;
            }
            if p.parent.is_empty() && p.session == koala_space {
                t.row.item = Item::Koala;
                t.row.label = "koala".into();
                t.row.subtitle = None;
            } else if focus.is_none_or(|f| f == path) {
                let i = source.map_or_else(|| owner(&projects, [&p.worktree, &p.cwd]), |(i, _)| i);
                owners.insert(t.row.item.clone(), i);
            }
            agents.push((p.id.as_str(), (!p.parent.is_empty()).then_some(p.parent.as_str()), t));
        }
        for mut t in nest(agents) {
            if t.row.item == Item::Koala {
                if t.row.selected || !koala.row.selected { koala.row = t.row; }
                koala.children.append(&mut t.children);
            } else if let Some(&i) = owners.get(&t.row.item) {
                projects[i].threads.push(t);
            }
        }
        for (i, h) in heads.into_values() {
            if focus.is_some_and(|path| path != h.cwd) { continue; }
            let mut t = Thread::history(h, self.pinned.contains(&h.id));
            if !selected && h.id == target.conversation {
                self.selected_agent(&mut t.row, &h.cwd, None);
                selected = true;
            }
            projects[i].threads.push(t);
        }
        let project = &mut projects[0];
        if !selected && !self.session.home() && focus.is_none_or(|path| path == here) {
            if self.is_koala() {
                koala.row.agent = Some(self.session.agent.clone());
                self.selected_agent(&mut koala.row, &here, None);
                koala.row.label = "koala".into();
                koala.row.subtitle = None;
            } else {
                let mut row = Row::new(Item::Agent(target.pane), &self.session.agent);
                row.agent = Some(self.session.agent.clone());
                self.selected_agent(&mut row, &here, None);
                let mut t = Thread::new(row);
                t.active = Some(now());
                project.threads.push(t);
            }
        }
        if let Some(path) = focus {
            let name = trees.iter().find(|w| w.path == path).map(|w| w.name.as_str()).unwrap_or(path);
            let name = name.strip_prefix(&format!("{}.", project.path.rsplit('/').next().unwrap_or(&project.path))).unwrap_or(name);
            project.extra.push(Row::new(Item::AllTrees, format!("‹ All worktrees · {name}")));
        } else {
            if archived > 0 { project.extra.push(Row::new(Item::Archived, format!("Archived {archived}"))); }
            project.extra.extend(self.host_panes().into_iter().map(|(id, name)| Row::new(Item::Pane(id), name)));
            self.remote_threads(&mut projects);
        }
        rows(koala, projects, focus.unwrap_or(&here), now(), &state.folds)
    }

    fn remote_threads(&self, projects: &mut [Project]) {
        let Some(world) = &self.world else { return };
        for m in world.standing.machines.iter().filter(|m| m.name != "local" && m.answers == Some(true)) {
            let mut agents = vec![];
            let mut homes = HashMap::new();
            for w in m.worktrees.iter().filter(|w| !w.path.contains("/.claude/worktrees/")) {
                let Some(i) = remote_home(projects, &w.path) else { continue };
                for win in w.windows.iter().filter(|x| x.kind == "agent" && !x.pane.is_empty()) {
                    let key = inbox_key(&m.name, &w.path, &win.pane);
                    let detail = self.details.get(&key);
                    let target = format!("{}@{}", w.name, m.name);
                    let label = if !win.name.is_empty() && win.name != win.agent { &win.name }
                        else { w.label.as_ref().unwrap_or(&w.name) };
                    let mut row = Row::new(Item::Remote { target, pane: win.pane.clone() }, format!("{label} @{}", m.name));
                    row.agent = Some(if win.agent.is_empty() { &win.name } else { &win.agent }.clone());
                    row.glyph = Some(if detail.is_some_and(|d| d.asks.is_some() || d.sign_in) { sub::State::Waiting }
                        else if win.failed { sub::State::Failed }
                        else if win.working || detail.is_some_and(|d| d.working) { sub::State::Working }
                        else { sub::State::Done });
                    row.unread = self.finished.contains(&key);
                    let mut t = Thread::new(row);
                    t.running = true;
                    t.active = win.since.map(|at| at as i64);
                    homes.insert(win.pane.as_str(), i);
                    agents.push((win.pane.as_str(), win.parent.as_deref(), t));
                }
            }
            for t in nest(agents) {
                if let Item::Remote { pane, .. } = &t.row.item && let Some(&i) = homes.get(pane.as_str()) {
                    projects[i].threads.push(t);
                }
            }
        }
    }
}

use crate::{KeyCode, KeyEvent, KeyModifiers, Overlay};
use std::process::Command;

impl App {
    pub(super) fn sidebar_checkout(&self) -> Option<String> {
        match self.left_at.as_ref()? {
            Item::Project(path) if *path == self.sidebar_root() => Some(self.checkout().to_string_lossy().into_owned()),
            Item::Checkout(path) | Item::Project(path) | Item::Thread { path, .. } => Some(path.clone()),
            _ => None,
        }
    }

    pub(super) fn focus_tree(&mut self) {
        if self.only_tree.is_none() && matches!(self.left_at, Some(Item::Remote { .. })) { return; }
        if self.only_tree.take().is_none() {
            let path = self.sidebar_checkout().unwrap_or_else(|| self.checkout().to_string_lossy().into_owned());
            if self.world.as_ref().and_then(|m| m.here(&path)).is_some() {
                self.only_tree = Some(path);
                self.sidebar.folds.set(Item::Project(self.sidebar_root()), true);
            }
        }
        self.focus_left();
        if self.only_tree.is_some() { self.left_at = Some(Item::AllTrees); }
    }

    pub(super) fn focus_left(&mut self) {
        self.close_right();
        self.left = true;
        let _ = self.refresh_projects.send(());
        let rows = self.left_rows();
        self.left_at = rows.iter().find(|r| r.selected).or_else(|| rows.iter().find(|r| matches!(r.item, Item::Project(_))))
            .map(|r| r.item.clone());
        self.session.dirty = true;
    }

    pub(super) fn scroll_left(&mut self, i: usize, key: KeyCode) {
        if self.left_at.is_none() { self.left_at = self.sidebar.drawn.get(i).map(|r| r.item.clone()); }
        self.left_key(key.into());
    }

    pub(super) fn click_left(&mut self, i: usize, column: u16) {
        let Some(row) = self.sidebar.drawn.get(i).cloned() else { return };
        if let Some(open) = row.open && (column as usize) < row.depth * 2 + 3 {
            self.sidebar.folds.set(row.item.clone(), !open);
            if self.left_at.is_some() { self.left_at = Some(row.item); }
            self.session.dirty = true;
        } else {
            self.left_do(row);
        }
    }

    pub(super) fn left_key(&mut self, key: KeyEvent) {
        let mut rows = self.left_rows();
        let mut at = rows.iter().position(|r| Some(&r.item) == self.left_at.as_ref());
        if at.is_none() {
            // The cursor's row went away (archived, say): land on the selected row and still take the key.
            self.focus_left();
            rows = self.left_rows();
            at = rows.iter().position(|r| Some(&r.item) == self.left_at.as_ref());
        }
        let Some(at) = at else { return };
        let row = &rows[at];
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let plain = key.modifiers.is_empty();
        let pickable = |r: &&Row| r.item != Item::Projects;
        // Plain keys arrive as their keys.toml action (j as Down); only modified keys arrive as typed.
        match key.code {
            KeyCode::Char('f') if plain => self.focus_tree(),
            KeyCode::Down if plain => if let Some(next) = rows[at+1..].iter().find(pickable) {
                self.left_at = Some(next.item.clone());
            }
            KeyCode::Up if plain => if let Some(prev) = rows[..at].iter().rev().find(pickable) {
                self.left_at = Some(prev.item.clone());
            }
            KeyCode::Char('g') if plain => self.left_at = Some(Item::Search),
            KeyCode::Char('G') if plain => self.left_at = Some(Item::Machines),
            KeyCode::Char('l') if ctrl => self.left_at = None,
            KeyCode::Char('h') if ctrl => {
                if mux::through_hc() {
                    self.left_by = Some(false);
                    crate::herdr::go("left");
                }
                return;
            }
            KeyCode::Char('p') if plain => self.pending_projects = Some(projects::Start::Projects),
            KeyCode::Char('w') if plain => self.pending_projects = Some(projects::Start::Trees(self.sidebar_checkout())),
            KeyCode::Char('n') if plain => self.open_new_wt(),
            KeyCode::Left if plain => {
                if row.open.is_some() { self.sidebar.folds.set(row.item.clone(), false); }
            }
            KeyCode::Right if plain => {
                if row.open.is_some() { self.sidebar.folds.set(row.item.clone(), true); }
                else { self.left_do(row.clone()); }
            }
            KeyCode::Char(' ') if plain => if let Some(open) = row.open {
                self.sidebar.folds.set(row.item.clone(), !open);
            }
            KeyCode::Enter if plain => self.left_do(row.clone()),
            KeyCode::Char('q') if plain => self.toggle_left(),
            KeyCode::Esc if plain => self.left_at = None,
            KeyCode::Char('h') if key.modifiers.contains(KeyModifiers::ALT) => self.open_archived(),
            KeyCode::Char(c @ ('p' | 'a' | 'x')) if key.modifiers.contains(KeyModifiers::ALT) || c == 'a' && plain => {
                if let Item::Thread { id, .. } = &row.item {
                    // Threads of other projects are not in this session's timeline: find them in theirs.
                    let head = self.session.heads.iter().chain(self.sidebar.history.values().flatten())
                        .find(|h| &h.id == id).cloned();
                    if let Some(h) = head { self.set_apart_head(c, h); }
                    let next = self.left_rows();
                    if !next.iter().any(|r| r.item == row.item) {
                        self.left_at = next.get(at).or_else(|| next.last()).map(|r| r.item.clone());
                    }
                }
            }
            _ => { self.left_at = None; return self.key(key); }
        }
        self.session.dirty = true;
    }

    fn open_archived(&mut self) {
        self.left_at = None;
        self.open_filter(Overlay::Timeline);
        self.show_archived = true;
        self.pick = 0;
    }

    fn left_do(&mut self, row: Row) {
        let focused = self.left_at.take().is_some();
        match row.item {
            Item::Search => self.open_palette(),
            Item::Inbox => self.toggle_dash(),
            Item::Koala if self.is_koala() => self.to_tab(0),
            Item::Koala => self.koala_agent(),
            Item::Projects => {}
            Item::Project(ref path) if *path != self.sidebar_root() || self.is_koala() => self.switch_checkout(path.into()),
            Item::Project(_) | Item::Earlier(_) | Item::Other(_) => {
                self.sidebar.folds.set(row.item.clone(), row.open != Some(true));
                if focused { self.left_at = Some(row.item); }
            }
            Item::AllTrees => self.focus_tree(),
            Item::Archived => self.open_archived(),
            Item::Checkout(path) => self.switch_checkout(path.into()),
            // the thread whole from a tab; a review already beside it stays
            Item::Thread { .. } if row.selected => if !self.split_review() { self.show_tab(crate::tabs::Tab::Thread) },
            Item::Agent(_) if row.selected => {}
            Item::Thread { id, path } if !self.session.heads.iter().any(|h| h.id == id) => {
                self.open_checkout(path.into(), Some(id));
            }
            Item::Thread { id, .. } => {
                self.show_archived = false;
                self.session.note = "taking it up…".into();
                self.later = Some(Box::new(move |app: &mut App| app.take_up(&id, false)));
            }
            Item::Agent(pane) => {
                if let Some(i) = self.session.tabs.iter().position(|t| t.pane == pane) { self.to_tab(i); }
                else { self.show_terminal(&pane); }
            }
            Item::Remote { target, pane } => self.go_pane(&target, &pane),
            Item::Pane(id) => self.host(&["select-pane", "-t", &id], &[]),
            Item::New | Item::Notes | Item::Designs => {
                let exe = mallee::executable().unwrap_or_else(|_| "mallee".into());
                let args = match row.item {
                    Item::Notes => ["notes", "open"],
                    Item::Designs => ["design", "open"],
                    _ => ["--here", "--new"],
                };
                // A page serves until Ctrl-C. Give it a window so stopping it leaves the draft alive.
                if std::env::var_os("TMUX").is_some() {
                    let dir = self.checkout().to_string_lossy().into_owned();
                    if row.item == Item::New && let Err(e) = mux::folder(&dir) { return self.session.note = e; }
                    self.host(&["new-window", "-c", &dir, &exe.to_string_lossy(), args[0], args[1]], &[]);
                } else {
                    let mut cmd = Command::new(exe);
                    cmd.current_dir(self.checkout()).args(args);
                    self.foreground = Some(cmd);
                }
            }
            Item::Machines => self.open_places(),
        }
        self.session.dirty = true;
    }
}

use crate::Hit;
use ratatui::{Frame, layout::Rect, style::{Color, Style}, text::{Line, Span}};
use view::{HOME_META, HOME_TEXT, actions, branch, cut, hit, home_key, put, sidebar_field};

impl State {
    /// Agents, each started by the one before it, as if just read.
    #[cfg(test)]
    pub(super) fn nested(&mut self, ids: &[&str]) {
        self.panes = ids.iter().enumerate().map(|(i, id)| mux::Pane { id: (*id).into(), agent: "codex".into(), name: format!("深い-{i}"),
            parent: i.checked_sub(1).map_or(String::new(), |up| ids[up].into()), state: "working".into(), ..Default::default() }).collect();
    }

    /// A deleted thread leaves every project's list at once, not at the next refresh.
    pub(super) fn forget(&mut self, id: &str) {
        for list in self.history.values_mut() { list.retain(|h| h.id != id); }
    }

    pub(super) fn window_state(&self, machine: &str, win: Option<&places::Window>) -> &'static str {
        let Some(win) = win else { return "rest" };
        let hook = self.panes.iter().find(|p| machine == "local" && p.id == win.pane)
            .and_then(|p| sub::State::word(&p.state));
        match hook {
            Some(sub::State::Waiting) => "asks",
            Some(sub::State::Failed) => "failed",
            Some(sub::State::Working) => "working",
            _ if win.failed => "failed",
            _ if win.working => "working",
            _ => "rest",
        }
    }
}

pub(super) fn inbox_mark(state: &str) -> Span<'static> {
    state_mark(sub::State::word(state).unwrap_or(sub::State::Idle))
}

fn state_mark(glyph: sub::State) -> Span<'static> {
    match glyph {
        sub::State::Waiting => Span::styled("◆", Style::new().fg(Color::Yellow)),
        sub::State::Failed => Span::styled("✕", Style::new().fg(Color::Red)),
        sub::State::Working => Span::styled("●", home_key()),
        sub::State::Done => Span::styled("✓", Style::new().fg(Color::Green)),
        sub::State::Idle => Span::styled("○", HOME_META),
    }
}

impl Row {
    fn height(&self) -> usize { 1 + usize::from(self.subtitle.is_some()) }

    /// Where the label starts, on the grid.
    fn name_at(&self) -> u16 {
        match self.item {
            Item::Thread { .. } | Item::Agent(_) | Item::Remote { .. } => grid::TITLE + self.deeper(),
            Item::Checkout(_) => grid::LOGO + self.deeper() + 2,
            Item::Earlier(_) | Item::Other(_) | Item::New | Item::Archived | Item::AllTrees | Item::Pane(_) => grid::LOGO,
            _ => grid::NAME,
        }
    }

    /// Where it starts in a sidebar this wide: the narrowest still shows some of a deep sub's name.
    fn name_in(&self, width: usize) -> usize { (self.name_at() as usize).min(width.saturating_sub(8)).max(1) }

    /// How far past a thread's columns a sub of one stands. koala's own subs use the thread's.
    fn deeper(&self) -> u16 { grid::SUB * (self.depth as u16).saturating_sub(1) }

    fn line(&self, width: usize, cursor: bool, search: &str) -> Line<'static> {
        let dim = Style::new().fg(Color::Indexed(245));
        let group = matches!(self.item, Item::Earlier(_) | Item::Other(_));
        let thread = matches!(self.item, Item::Thread { .. } | Item::Agent(_) | Item::Remote { .. });
        let name_at = self.name_in(width);
        let shift = (self.name_at() as usize).saturating_sub(name_at);

        let mut right = Line::default();
        if let Some(n) = self.count { right.push_span(Span::styled(format!(" {n}"), dim)); }
        if !thread && let Some(glyph) = self.glyph { right.extend([Span::raw(" "), state_mark(glyph)]); }
        if group { right.push_span(Span::styled(if self.open == Some(true) { " ▾" } else { " ›" }, dim)); }
        if self.item == Item::Search { right.push_span(Span::styled(format!(" {search}"), dim)); }
        // every checkout listed is on this machine: its name has the room first ("this computer" is long)
        let host = Span::styled(format!(" {}", places::this_host()), dim);
        if matches!(self.item, Item::Checkout(_)) && name_at + Span::raw(&self.label).width() + host.width() + 1 < width {
            right.push_span(host);
        }
        right.push_span(" ");

        let mut line = Line::from(Span::styled(if cursor { "›" } else if self.selected { "▌" } else { " " }, home_key().bold()));
        let mut at = |col: u16, span: Span<'static>| {
            // a mark whose column is past the left edge of a narrow sidebar is left out
            let Some(pad) = (col as usize).checked_sub(shift + line.width()) else { return };
            line.extend([Span::raw(" ".repeat(pad)), span]);
        };
        let arrow = self.open.map(|open| Span::styled(if open { "▾" } else { "▸" }, dim));
        match self.item {
            Item::Koala => {
                at(grid::ICON, Span::styled("♣", home_key()));
                // Ghostty stretches this sign over a plain space after it, up to the name; not over a no-break one
                at(grid::ICON + 1, Span::raw("\u{a0}"));
            }
            Item::Search => at(grid::ICON, Span::styled("⌕", dim)),
            Item::Inbox => at(grid::ICON, Span::styled("⌸", dim)),
            Item::Notes => at(grid::ICON, Span::styled("≡", dim)),
            Item::Designs => at(grid::ICON, Span::styled("◫", dim)),
            Item::Machines => at(grid::ICON, Span::styled("⌂", dim)),
            Item::Project(_) => if let Some(arrow) = arrow { at(grid::ICON, arrow) },
            Item::Checkout(_) => {
                at(grid::ARROW + self.deeper(), Span::styled("│", dim));
                at(grid::LOGO + self.deeper(), Span::styled("⑂", dim));
            }
            _ if thread => {
                let rail = self.sub.then(|| Span::styled("│", dim));
                if let Some(mark) = arrow.or(rail) { at(grid::ARROW + self.deeper(), mark); }
                // A Kitty mark occupies two cells and its foreground encodes the image ID.
                if let Some(agent) = &self.agent { at(grid::LOGO + self.deeper(), view::agent_mark(agent)); }
                if let Some(glyph) = self.glyph { at(grid::STATE + self.deeper(), state_mark(glyph)); }
            }
            _ => {}
        }
        let style = if self.selected || self.unread { HOME_TEXT.bold() }
            else if group || matches!(self.item, Item::New | Item::Checkout(_) | Item::Archived) { dim }
            else if matches!(self.item, Item::Project(_)) { HOME_TEXT.bold() }
            else if matches!(self.glyph, Some(sub::State::Done | sub::State::Idle)) { HOME_META } else { HOME_TEXT };
        let cells = width.saturating_sub(name_at + right.width());
        let title = if matches!(self.item, Item::Remote { .. }) { view::middle(&self.label, cells) }
            else { cut(&self.label, cells) };
        at(self.name_at(), Span::styled(sidebar_field(&title, cells), style));
        line.extend(right.spans);
        view::one_row(line.spans, width)
    }
}

/// Scroll in rows, accounting for the selected thread's second line.
fn scroll(rows: &[Row], start: usize, at: usize, room: usize) -> usize {
    let mut start = start.min(at);
    let mut used: usize = rows[start..=at].iter().map(Row::height).sum();
    while used > room && start < at {
        used -= rows[start].height();
        start += 1;
    }
    start
}

pub(super) fn draw(app: &mut App, frame: &mut Frame) {
    let full = frame.area();
    let drawer = !view::left_open(app, full.width);
    let width = if drawer { full.width } else { view::left_width(app) };
    let right = !drawer && app.layout.sidebar == crate::tui::Side::Right;
    let origin = if right { full.width - width - if view::side_open(app, full.width) { view::side_w(app) } else { 0 } } else { 0 };
    if width < 8 || full.height < 7 {
        frame.render_widget(app.keys.sidebar.hint(&app.keys, KeyCode::Esc, "back"), full);
        return;
    }
    frame.render_widget(ratatui::widgets::Clear, Rect { x: origin, width, ..full });
    if !drawer {
        let edge = if right { origin } else { width - 1 };
        for y in 0..full.height { put(frame, edge, y, 1, Line::styled("│", branch())); }
        hit(app, edge, 0, 1, full.height, Hit::Edge(crate::Edge::Nav));
    }
    let x = origin + u16::from(right);
    let w = width - u16::from(!drawer);
    let bottom = full.height - 1;
    let rows = app.left_rows();
    let footer = rows.len() - 3;
    let tall = full.height >= 16;
    let top = if tall { grid::RULE + 1 } else { 1 };
    let end = bottom - 3 - u16::from(tall);
    let room = (end - top) as usize;
    let at = rows.iter().position(|r| Some(&r.item) == app.left_at.as_ref());
    let anchor = at.filter(|&i| i < footer).or_else(|| rows.iter().position(|r| r.selected)).unwrap_or(0);
    // the blank row over PROJECTS: kept unless the window is too short to spare it
    let gap = usize::from(tall || room > rows[..footer].iter().map(Row::height).sum::<usize>());
    let start = scroll(&rows, if app.left_at.is_some() { app.sidebar.start } else { 0 }, anchor, room - gap);
    app.sidebar.start = start;
    let search = app.keys.shown("ctrl-k");
    let rule = || Line::styled("─".repeat(w as usize), branch());
    if tall {
        put(frame, x, grid::RULE, w, rule());
        put(frame, x, end, w, rule());
    }
    let mut y = top;
    for (i, row) in rows.iter().enumerate().skip(start) {
        if i >= footer {
            y = bottom - (rows.len() - i) as u16;
        } else if y >= end { continue; }
        if row.item == Item::Projects {
            if i > start { y += gap as u16; }
            if y >= end { continue; }
            put(frame, x, y, w, Line::styled(format!("{}PROJECTS", " ".repeat(grid::ICON as usize)), Style::new().fg(Color::Indexed(245)).bold()));
            y += 1;
            continue;
        }
        let cursor = at == Some(i);
        let line = row.line(w as usize, cursor, &search);
        let h = if i < footer { (row.height() as u16).min(end - y) } else { 1 };
        let area = Rect { x, y, width: w, height: h };
        if cursor || row.selected {
            frame.buffer_mut().set_style(area, Style::new().bg(if cursor { view::HOME_SELECTED } else { Color::from_u32(0x12302c) }));
        }
        put(frame, x, y, w, line);
        if h == 2 && let Some(place) = &row.subtitle {
            let name_at = row.name_in(w as usize);
            let cells = (w as usize).saturating_sub(name_at + 1);
            // no room for both: the branch, without the machine
            let place = if Span::raw(place).width() > cells { place.rsplit_once(" · ").map_or(place.as_str(), |(name, _)| name) } else { place };
            put(frame, x, y + 1, w, Line::from(vec![
                Span::styled("▌", home_key()), Span::raw(" ".repeat(name_at - 1)),
                Span::styled(view::middle(place, cells), HOME_META),
            ]));
        }
        hit(app, x, y, w, h, Hit::Left(i));
        y += h;
    }
    app.sidebar.drawn = rows;
    let focused = app.left_at.is_some();
    let keys = &app.keys.sidebar;
    let local = |c, label| keys.hint(&app.keys, KeyCode::Char(c), label);
    let projects = if focused { local('p', "projects") } else { app.keys.hint("ctrl-z p", "projects") };
    let trees = if focused { local('w', "trees") } else { app.keys.hint("ctrl-z w", if w >= 33 { "worktrees" } else { "trees" }) };
    let controls = |frame: &mut Frame, y, items: &[(&str, Hit)]| actions(app, frame, x + 1, y, w - 2, items);
    controls(frame, 0, &[(&projects, Hit::Leader('p')), (&trees, Hit::Leader('w'))]);
    let back = keys.hint(&app.keys, KeyCode::Esc, "back");
    let new = local('n', "new");
    let focus = local('f', "focus");
    let close = local('q', "hide");
    let archive = local('a', "Archive");
    let hide = app.keys.hint("prefix b", "hide");
    let nav = app.keys.hint("prefix e", "focus");
    let buttons: &[(&str, Hit)] = if drawer {
        &[(&back, Hit::ToggleLeft), (&new, Hit::Leader('n')), (&focus, Hit::Leader('f'))]
    } else if matches!(app.left_at, Some(Item::Thread { .. })) {
        &[(&archive, Hit::Archive), (&close, Hit::ToggleLeft)]
    } else if focused {
        &[(&new, Hit::Leader('n')), (&focus, Hit::Leader('f')), (&close, Hit::ToggleLeft)]
    } else {
        &[(&hide, Hit::ToggleLeft), (&nav, Hit::Leader('e'))]
    };
    controls(frame, bottom, buttons);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000_000;

    fn root(name: &str, path: &str, age: i64) -> Thread {
        let item = Item::Thread { id: name.into(), path: path.into() };
        let mut t = Thread::new(Row::new(item, name));
        t.active = Some(NOW - age);
        t
    }

    fn sub(name: &str, agent: &str, glyph: sub::State) -> Thread {
        let mut row = Row::new(Item::Agent(name.into()), name);
        row.agent = Some(agent.into());
        row.glyph = Some(glyph);
        Thread::new(row)
    }

    fn project(threads: Vec<Thread>) -> Project {
        Project { path: "/mallee".into(), threads, ..Default::default() }
    }

    fn koala() -> Thread { Thread::new(Row::new(Item::Koala, "koala")) }

    fn labels(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.label.as_str()).collect()
    }

    #[test]
    fn one_tree_pinned_first_then_root_activity_and_new_last() {
        let mut old = root("Relay plan", "/mallee", 1800);
        let mut child = sub("relay-tests", "codex", sub::State::Working);
        child.active = Some(NOW);
        old.children.push(child);
        let mut pin = root("Review", "/mallee", 900_000);
        pin.pinned = true;
        let mut other = project(vec![root("One", "/wazo", 1)]);
        other.path = "/wazo".into();
        let projects = vec![project(vec![old, pin, root("Save", "/mallee", 10)]), other];
        let tree = rows(koala(), projects, "/mallee", NOW, &Folds::default());
        assert_eq!(labels(&tree), ["Search", "Inbox", "koala", "Projects", "mallee", "Review",
            "Save", "Relay plan", "relay-tests", "New thread", "wazo", "Notes", "Designs", "Machines"]);
        assert_eq!(tree[10].count, Some(1));
    }

    #[test]
    fn an_agent_without_a_transcript_belongs_to_the_project_it_runs_in() {
        let at = |path: &str| Project { path: path.into(), ..Default::default() };
        let projects = [at("/src/mallee"), at("/src/wazo"), at("/src/wazo/site")];
        assert_eq!(owner(&projects, ["/src/wazo/.claude/worktrees/fix", ""]), 1);
        assert_eq!(owner(&projects, ["", "/src/wazo/site/docs"]), 2);
        assert_eq!(owner(&projects, ["/src/wazo.pemba", "/elsewhere"]), 0);
        assert_eq!(owner(&projects, ["", ""]), 0);
    }

    #[test]
    fn another_machines_checkout_belongs_to_its_repositorys_project() {
        let at = |path: &str| Project { path: path.into(), ..Default::default() };
        let projects = [at("/Users/k/src/mallee"), at("/Users/k/src/wazo")];
        assert_eq!(remote_home(&projects, "/home/k/src/wazo"), Some(1));
        assert_eq!(remote_home(&projects, "/home/k/code/mallee.relay-tests"), Some(0));
        assert_eq!(remote_home(&projects, "/home/k/src/notes"), None);
    }

    #[test]
    fn a_row_fills_its_width_and_no_more_however_deep_or_wide_its_name() {
        for label in ["review-50", "修正検索の空の結果を直す", "🐨🐨 keep the koalas awake"] {
            for item in [Item::Agent("%1".into()), Item::Checkout("/w".into()), Item::Other("/w".into()), Item::Project("/w".into()), Item::Search, Item::Koala] {
                for (depth, width) in (0..6).flat_map(|d| (8..60).map(move |w| (d, w))) {
                    let mut row = Row::new(item.clone(), label);
                    (row.depth, row.sub, row.agent, row.glyph) = (depth, depth > 1, Some("codex".into()), Some(sub::State::Working));
                    (row.count, row.open, row.selected) = (Some(12), Some(true), true);
                    let line = row.line(width, true, "⌃K");
                    assert_eq!(line.width(), width, "{item:?} {depth} deep: {line}");
                }
            }
        }
    }

    #[test]
    fn idle_reads_as_an_open_circle_and_never_rolls_up() {
        assert_eq!(sub::State::word("rest"), Some(sub::State::Idle));
        assert_eq!(inbox_mark("rest").content, "○");
        assert_eq!(inbox_mark("done").content, "✓");
        let mut idle = Row::new(Item::Agent("%1".into()), "relay-tests");
        idle.glyph = Some(sub::State::Idle);
        assert_eq!(idle.urgency(), None);
    }

    #[test]
    fn folds_roll_up_descendants_in_priority_order() {
        for glyph in [sub::State::Waiting, sub::State::Failed, sub::State::Working, sub::State::Done] {
            let mut t = root("Save", "/mallee", 1);
            let mut a = sub("review-50", "claude", sub::State::Done);
            a.row.unread = true;
            a.children.push(sub("check-paths", "agy", glyph));
            if glyph == sub::State::Waiting { a.children.push(sub("check-diff", "pi", sub::State::Failed)); }
            t.children.push(a);
            let mut folds = Folds::default();
            folds.set(t.row.item.clone(), false);
            let tree = rows(koala(), vec![project(vec![t])], "/mallee", NOW, &folds);
            // An unread sub is bold, not at work: nothing running rolls up nothing.
            assert_eq!(tree[5].glyph, (glyph != sub::State::Done).then_some(glyph));
            assert_eq!(tree[5].count, Some(1));
            assert_eq!(tree[6].item, Item::New);
            let mut k = koala();
            k.children.push(sub("check", "agy", glyph));
            folds.set(Item::Koala, false);
            let tree = rows(k, vec![], "/mallee", NOW, &folds);
            assert_eq!(tree[2].glyph, (glyph != sub::State::Done).then_some(glyph));
            assert_eq!(tree[1].glyph, (glyph == sub::State::Waiting).then_some(glyph));
        }
    }

    #[test]
    fn earlier_and_quiet_checkouts_reveal_independently_in_place() {
        let render = |folds: &Folds| {
            let p = project(vec![root("Old", "/mallee", 200_000), root("Recent", "/mallee", 1),
                root("Other", "/topic", 2), root("Older", "/topic", 300_000), root("Here", "/current", 3)]);
            rows(koala(), vec![p], "/current", NOW, folds)
        };
        let mut folds = Folds::default();
        let tree = render(&folds);
        assert_eq!(&labels(&tree)[5..10], ["Recent", "Here", "Earlier", "1 other checkout", "New thread"]);
        assert_eq!(tree[7].count, None);
        folds.set(tree[7].item.clone(), true);
        assert_eq!(&labels(&render(&folds))[7..11], ["Earlier", "Old", "1 other checkout", "New thread"]);
        folds.set(tree[8].item.clone(), true);
        assert_eq!(&labels(&render(&folds))[9..13], ["1 other checkout", "Other", "Older", "New thread"]);
    }

    #[test]
    fn automatic_groups_never_hide_a_live_or_selected_branch() {
        let mut work = Vec::new();
        for (name, state) in [("Waiting", sub::State::Waiting), ("Busy", sub::State::Working), ("Selected", sub::State::Done)] {
            let mut t = root(name, "/topic", 500_000);
            let mut a = sub("relay", "codex", sub::State::Done);
            let mut b = sub("relay-tests", "claude", state);
            b.row.selected = state == sub::State::Done;
            a.children.push(b);
            t.children.push(a);
            work.push(t);
        }
        let mut running = root("Run", "/mallee", 500_000);
        running.running = true;
        work.push(running);
        let p = project(work);
        let tree = rows(koala(), vec![p], "/mallee", NOW, &Folds::default());
        assert_eq!(&labels(&tree)[5..15], ["Waiting","relay","relay-tests","Busy","relay","relay-tests",
            "Selected","relay","relay-tests","Run"]);
        assert!(tree[13].selected);
    }

    #[test]
    fn nesting_uses_pane_identity_and_short_names_at_every_depth() {
        let pane = mux::Pane {
            id: "%2".into(), parent: "%1".into(), name: "relay-tests".into(), agent: "codex".into(),
            state: "busy".into(), ..Default::default()
        };
        let head = ConversationHead { id: "history".into(), asked: "A long request".into(), ..Default::default() };
        let child = Thread::live(&pane, Some(Thread::history(&head, false)));
        let children = nest(vec![
            (&pane.id, Some(&pane.parent), child),
            ("%3", Some("%2"), sub("fix-auth", "agy", sub::State::Waiting)),
            ("%1", None, root("Review the relay", "/mallee", 5)),
        ]);
        let mut folds = Folds::default();
        folds.set(Item::Project("/mallee".into()), false);
        let folded = rows(koala(), vec![project(children.clone())], "/mallee", NOW, &folds);
        assert_eq!(folded[4].count, Some(1));
        assert_eq!(folded[4].glyph, Some(sub::State::Waiting));
        assert_eq!(folded[5].item, Item::Notes);
        let tree = rows(koala(), vec![project(children)], "/mallee", NOW, &Folds::default());
        assert_eq!(&labels(&tree)[5..8], ["Review the relay", "relay-tests", "fix-auth"]);
        assert_eq!(tree[5..8].iter().map(|r| r.depth).collect::<Vec<_>>(), [1,2,3]);
        assert_eq!(tree[7].agent.as_deref(), Some("agy"));
        assert_eq!(tree[7].glyph, Some(sub::State::Waiting));
        assert_eq!(tree[6].item, Item::Agent("%2".into()));
        assert_eq!(tree[6].glyph, Some(sub::State::Working));
    }

    #[test]
    fn a_checkouts_name_has_the_room_before_its_host() {
        let line = |name: &str, width| {
            let mut row = Row::new(Item::Checkout("/src/shop.cart".into()), name);
            row.depth = 2;
            let line = row.line(width, false, "");
            assert_eq!(line.width(), width);
            line.to_string()
        };
        assert!(line("cart", 40).contains(places::this_host()));
        let narrow = line("Checkout UI", 22);
        assert!(narrow.contains("⑂ Checkout UI") && !narrow.contains("this"), "{narrow}");
        assert!(line("Client checkout review", 22).contains('…'));
    }
}
