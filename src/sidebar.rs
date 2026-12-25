//! One tree of conversations. A checkout is a destination, never a thread's parent.
use crate::{mux, types::ConversationHead};
use mallee::kept::{self, ListOptions, Place, Sort};
use mallee::sub;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

mod menu;
pub(super) mod worktrees;
use mallee::worktrees::Key;
use menu::{Menu, boxed, draw_menu};
use worktrees::{Only, Pick, draw_pick, focused, host_focus};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Search,
    Inbox,
    Koala,
    Projects,
    Project(String),
    Thread { id: String, path: String },
    Agent(String),
    /// A factory run, its agents under it.
    Run(String),
    Remote { target: String, pane: String },
    Earlier(String),
    /// A grey label over a group: Pinned, Today, Yesterday.
    Label,
    /// One of your sections, in a project ("" when the list holds every project's).
    Section { project: String, name: String },
    /// The threads hidden until they reply, in a project.
    Hidden(String),
    /// The worktree in focus, of this project.
    Only(String),
    /// New thread, in that worktree.
    NewIn(String),
    /// How many agents wait outside it.
    Elsewhere(String),
    /// A worktree's heading inside a project; `key: None` is the group of deleted worktrees.
    Worktree { project: String, key: Option<Key> },
    /// "3 more worktrees ›" under a project's grouped list.
    MoreWorktrees(String),
    Archived,
    Pane(String),
    New,
    Notes,
    Apps,
    Designs,
    Machines,
}

/// Extra details drawn only on a worktree's heading row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorktreeHead {
    pub branch: String,
    /// Empty when on this computer.
    pub machine: String,
    pub waiting: usize,
    pub working: usize,
    pub failed: usize,
    pub done: usize,
    pub added: u64,
    pub deleted: u64,
    pub in_hand: bool,
    pub deleted_group: bool,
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
    /// No unread bold; the selected row's place says so.
    pub muted: bool,
    /// Grey words at the row's right: its project, how long ago.
    pub aside: Option<String>,
    /// Hidden until it replies: drawn dim.
    pub quiet: bool,
    /// Details drawn only on a worktree heading.
    pub head: Option<WorktreeHead>,
    /// The thread in hand, from outside the worktree in focus.
    pub away: bool,
}

impl Row {
    pub fn new(item: Item, label: impl Into<String>) -> Self {
        Self { item, label: label.into(), depth: 0, sub: false, agent: None, glyph: None, unread: false,
            selected: false, subtitle: None, open: None, count: None, muted: false, aside: None, quiet: false, head: None, away: false }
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
    /// Your section: where it comes in the sections' hand order, and its name.
    pub section: Option<(usize, String)>,
    /// Hidden until it replies.
    pub hidden: bool,
    /// Where the list options put it among its siblings, higher first; else by last activity.
    pub order: Option<i64>,
    /// The folder it runs in: its worktree, once that was worked out (`App::locate`).
    pub at: Key,
    /// The pane of this computer's it lives in; "" for one that only was, or on another machine.
    pub pane: String,
}

impl Thread {
    pub fn new(row: Row) -> Self {
        Self { row, active: None, pinned: false, running: false, children: vec![], section: None, hidden: false, order: None, at: Key::default(), pane: String::new() }
    }

    pub fn history(h: &ConversationHead, pinned: bool) -> Self {
        let title = h.title();
        let mut row = Row::new(Item::Thread { id: h.id.clone(), path: h.cwd.clone() }, title);
        row.agent = Some(h.agent.clone());
        row.glyph = Some(sub::State::word(h.activity).unwrap_or(sub::State::Done));
        Self { active: Some(h.conv.active), pinned, running: h.running, at: Key { path: h.cwd.clone(), ..Default::default() }, ..Self::new(row) }
    }

    /// A live sub can have a transcript of its own. It still belongs under its parent.
    pub fn live(pane: &mux::Pane, history: Option<Self>) -> Self {
        let mut thread = history.unwrap_or_else(|| {
            let short = pane.left_over_row();
            let title = if let Some(short) = &short { short } else if pane.task.is_empty() { &pane.agent } else { &pane.task };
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
        row.glyph = sub::State::word(&pane.state).or(row.glyph).or(Some(sub::State::Idle)); // nothing asked of it yet: no ✓
        thread.running = true;
        thread.pane.clone_from(&pane.id);
        thread
    }

    fn id(&self) -> Option<&str> {
        match &self.row.item { Item::Thread { id, .. } => Some(id), _ => None }
    }

    fn keep(&self) -> bool {
        self.pinned || self.running || self.row.selected
            || matches!(self.row.glyph, Some(sub::State::Waiting | sub::State::Working | sub::State::Failed))
            || self.children.iter().any(Self::keep)
    }

    fn find(&mut self, id: &str) -> Option<&mut Thread> {
        if matches!(&self.row.item, Item::Thread { id: key, .. } if key == id) {
            return Some(self);
        }
        self.children.iter_mut().find_map(|t| t.find(id))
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

/// A thread as the Inbox lists it: its project's folder ("" for koala's) and the name of the one that started it.
pub(super) struct Listed {
    pub row: Row,
    pub pane: String,
    pub at: Key,
    pub active: Option<i64>,
    pub project: String,
    pub under: String,
}

#[derive(Default)]
pub struct Project {
    pub path: String,
    pub threads: Vec<Thread>,
    pub extra: Vec<Row>,
    /// Its worktree in focus, which is then all the list shows.
    pub only: Option<Only>,
    /// The project's worktrees on each machine, as last read (empty until read).
    pub places: Vec<places::Machine>,
    /// Worktree folds kept for this project, read with the thread lists.
    pub wt_folds: mallee::worktrees::Folds,
}

/// The current user's login name, read once per process.
fn current_user() -> &'static str {
    static USER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    USER.get_or_init(|| std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).unwrap_or_default())
}

/// A branch without the person's own "<user>/" prefix.
fn strip_user_prefix<'a>(branch: &'a str, user: &str) -> &'a str {
    if user.is_empty() { return branch; }
    branch.split_once('/').filter(|(head, rest)| *head == user && !rest.is_empty()).map_or(branch, |(_, rest)| rest)
}

fn wt_earlier_key(project: &str, key: Option<&Key>) -> String {
    match key {
        Some(k) => format!("{project}\0{}\0{}", k.machine, k.path),
        None => format!("{project}\0\0"),
    }
}

fn emit_placed(
    placed: &[mallee::worktrees::Placed<'_>],
    by_id: &mut HashMap<String, std::collections::VecDeque<Row>>,
    folds: &Folds,
    rows: &mut Vec<Row>,
    headings: bool,
    under_head: bool,
    quiet: bool,
) {
    let mut skip_above: Option<usize> = None;
    for (idx, p) in placed.iter().enumerate() {
        if let Some(d) = skip_above {
            if p.depth > d { continue; }
            skip_above = None;
        }
        let Some(mut row) = by_id.get_mut(&p.agent.id).and_then(std::collections::VecDeque::pop_front) else { continue };
        row.depth = p.depth + 1;
        row.sub = p.depth > 0;
        if quiet { row.quiet = true; }
        // Under a worktree head, the head already names the worktree: no second line on the thread in hand.
        if under_head && headings {
            row.subtitle = None;
        } else if p.depth == 0 && let Some(place) = &p.place {
            if row.selected { row.subtitle = Some(place.clone()); }
        }
        // A sub that runs in another worktree than its parent shows that worktree's name at the right.
        if p.depth > 0 && let Some(place) = &p.place {
            row.aside = Some(match row.aside.take() {
                Some(old) if !old.is_empty() => format!("{place} · {old}"),
                _ => place.clone(),
            });
        }
        let has_children = placed.get(idx + 1).is_some_and(|next| next.depth > p.depth);
        if has_children {
            let open = folds.open(&row.item, true);
            row.open = Some(open);
            if !open {
                let desc = &placed[idx + 1..];
                let end = desc.iter().position(|d| d.depth <= p.depth).unwrap_or(desc.len());
                let children = &desc[..end];
                row.count = Some(children.iter().filter(|d| d.depth == p.depth + 1).count());
                let max_urg = children.iter().map(|d| d.agent.state).filter(|&s| s > sub::State::Done).max();
                row.glyph = row.glyph.filter(|&g| g > sub::State::Done).max(max_urg).or(row.glyph);
                skip_above = Some(p.depth);
            }
        } else {
            row.open = None;
        }
        rows.push(row);
    }
}

impl Project {
    /// Threads grouped under their worktrees by `mallee::worktrees::groups`. `focus`: only those of the worktree in
    /// focus are left, and `focused` has said the project and the worktree.
    fn emit_worktrees(mut self, rows: &mut Vec<Row>, selected: bool, now: i64, folds: &Folds, focus: bool) {
        if !focus {
            let name = self.path.rsplit('/').next().unwrap_or(&self.path);
            let mut proj = Row::new(Item::Project(self.path.clone()), name);
            let open = folds.open(&proj.item, selected);
            proj.open = Some(open);
            if !selected || !open {
                proj.count = Some(self.threads.len());
                proj.glyph = self.threads.iter().filter_map(Thread::urgency)
                    .chain(self.extra.iter().filter_map(Row::urgency)).max();
            }
            rows.push(proj);
            if !open { return; }
        }

        self.threads.sort_by_key(|t| Reverse(t.order.or(t.active)));
        let mut quiet = 0;
        let mut olds = Vec::with_capacity(self.threads.len());
        for t in &mut self.threads {
            if t.hidden && t.urgency() == Some(sub::State::Waiting) {
                t.row.unread |= !t.row.selected && !t.row.muted;
            }
            let skipped = (t.hidden && t.urgency() != Some(sub::State::Waiting)) || t.pinned || t.section.is_some();
            let old = if skipped || t.keep() {
                false
            } else {
                let recent = t.active.is_some_and(|at| at > now - 2 * 86400);
                quiet += usize::from(recent);
                !recent || quiet > 8
            };
            olds.push(old);
        }

        let mut agents = worktrees::agents(&self.threads);
        let mut rows_flat = Vec::with_capacity(agents.len());
        fn take_rows(t: Thread, out: &mut Vec<Row>) {
            out.push(t.row);
            for child in t.children { take_rows(child, out); }
        }
        for t in self.threads { take_rows(t, &mut rows_flat); }

        let mut by_id: HashMap<String, std::collections::VecDeque<Row>> = HashMap::new();
        let mut id_at = HashMap::new();
        let mut in_hand = None;
        let mut root_i = 0;
        for (idx, (a, row)) in agents.iter_mut().zip(rows_flat).enumerate() {
            if a.parent.is_none() {
                a.old = olds[root_i];
                root_i += 1;
            }
            a.gone = a.at.as_ref().is_some_and(|k| mallee::worktrees::stands(k, &self.places) == Some(false));
            if row.selected && in_hand.is_none() { in_hand = Some(a.id.clone()); }
            id_at.insert(a.id.clone(), idx);
            by_id.entry(a.id.clone()).or_default().push_back(row);
        }
        let groups = mallee::worktrees::groups(&self.places, &agents, in_hand.as_deref(), &self.wt_folds);
        let gap = |rows: &mut Vec<Row>| rows.push(Row { depth: 1, ..Row::new(Item::Label, "") });
        // said over the threads, by a heading or by the row in focus
        let (headings, said) = (groups.headings && !focus, groups.headings || focus);
        let mut had_body = false;

        if !groups.pinned.is_empty() {
            rows.push(Row { depth: 1, ..Row::new(Item::Label, "Pinned") });
            emit_placed(&groups.pinned, &mut by_id, folds, rows, said, focus, false);
            had_body = true;
        }
        for (sec_name, srows) in &groups.sections {
            let item = Item::Section { project: self.path.clone(), name: sec_name.clone() };
            let sec_open = folds.open(&item, true);
            let mut row = Row::new(item, sec_name.as_str());
            row.depth = 1;
            row.open = Some(sec_open);
            if !sec_open {
                row.count = Some(srows.iter().filter(|r| r.depth == 0).count());
                row.glyph = srows.iter().map(|r| r.agent.state).filter(|&s| s > sub::State::Done).max();
            }
            rows.push(row);
            if sec_open { emit_placed(srows, &mut by_id, folds, rows, said, focus, false); }
            had_body = true;
        }
        if !groups.loose.is_empty() {
            emit_placed(&groups.loose, &mut by_id, folds, rows, said, focus, false);
            had_body = true;
        }
        // Safety net: any row the library did not place is drawn right after loose rather than dropped.
        let placed_ids: HashSet<&str> = groups.pinned.iter()
            .chain(&groups.loose)
            .chain(&groups.hidden)
            .chain(groups.sections.iter().flat_map(|(_, r)| r.iter()))
            .chain(groups.trees.iter().flat_map(|g| g.threads.iter().chain(&g.earlier)))
            .map(|p| p.agent.id.as_str())
            .collect();
        let mut left: Vec<_> = by_id.keys().filter(|k| !placed_ids.contains(k.as_str())).cloned().collect();
        left.sort_by_key(|k| id_at.get(k).copied().unwrap_or(usize::MAX));
        for k in left {
            if let Some(mut q) = by_id.remove(&k) {
                while let Some(mut row) = q.pop_front() {
                    row.depth = 1;
                    rows.push(row);
                    had_body = true;
                }
            }
        }

        let user = current_user();
        let mut had_folded = false;
        for g in &groups.trees {
            if headings {
                if g.open {
                    if had_body { gap(rows); }
                    had_folded = false;
                } else if !had_folded {
                    if had_body { gap(rows); }
                    had_folded = true;
                }
                let (added, deleted) = g.key.as_ref().and_then(|k| App::tree(&self.places, k)).map_or((0, 0), |w| (w.added, w.deleted));
                let machine = g.key.as_ref().map(|k| k.machine.clone()).unwrap_or_default();
                let deleted_group = g.key.is_none();
                let mut hrow = Row::new(Item::Worktree { project: self.path.clone(), key: g.key.clone() }, g.name.as_str());
                hrow.depth = 1;
                hrow.open = Some(g.open);
                hrow.head = Some(WorktreeHead {
                    branch: strip_user_prefix(&g.branch, user).to_owned(),
                    machine,
                    waiting: g.waiting,
                    working: g.working,
                    failed: g.failed,
                    done: g.done,
                    added,
                    deleted,
                    in_hand: g.in_hand,
                    deleted_group,
                });
                rows.push(hrow);
                had_body = true;
                if !g.open { continue; }
            }
            emit_placed(&g.threads, &mut by_id, folds, rows, said, true, false);
            if !g.earlier.is_empty() {
                let ekey = if said { wt_earlier_key(&self.path, g.key.as_ref()) } else { self.path.clone() };
                let item = Item::Earlier(ekey);
                let eopen = folds.open(&item, false);
                let mut erow = Row::new(item, "Earlier");
                erow.depth = 1;
                erow.open = Some(eopen);
                rows.push(erow);
                if eopen { emit_placed(&g.earlier, &mut by_id, folds, rows, said, true, false); }
            }
            if !headings { had_body = true; }
        }

        if headings && groups.more > 0 {
            let label = format!("{} more worktree{}", groups.more, if groups.more == 1 { "" } else { "s" });
            rows.push(Row { depth: 1, ..Row::new(Item::MoreWorktrees(self.path.clone()), label) });
            had_body = true;
        }
        let new = selected && !focus;
        if !groups.hidden.is_empty() {
            if headings && had_body { gap(rows); }
            let item = Item::Hidden(self.path.clone());
            let hopen = folds.open(&item, false);
            let mut row = Row::new(item, "Hidden");
            row.depth = 1;
            row.open = Some(hopen);
            if !hopen {
                row.glyph = groups.hidden.iter().map(|r| r.agent.state).filter(|&s| s > sub::State::Done).max();
            }
            rows.push(row);
            if hopen { emit_placed(&groups.hidden, &mut by_id, folds, rows, said, focus, true); }
        } else if headings && new && had_body {
            gap(rows);
        }
        if new { self.extra.push(Row::new(Item::New, "New thread")); }
        for mut row in self.extra {
            row.depth = 1;
            rows.push(row);
        }
    }

    /// Pinned, your sections, the days, Earlier ›, Hidden ›, then New thread. `grouped` is false for the one
    /// list of every project's threads: no project row.
    fn emit(mut self, rows: &mut Vec<Row>, selected: bool, now: i64, folds: &Folds, grouped: bool) {
        if grouped {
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
        }
        self.threads.sort_by_key(|t| Reverse(t.order.or(t.active)));
        let (mut pinned, mut days, mut earlier, mut hidden) = (vec![], vec![], vec![], vec![]);
        let mut sections: Vec<((usize, String), Vec<Thread>)> = vec![];
        // The first two days fit inline, up to eight quiet roots. Live branches don't use that budget.
        let mut quiet = 0;
        for mut thread in self.threads {
            if thread.hidden {
                if thread.urgency() != Some(sub::State::Waiting) { hidden.push(thread); continue; }
                // A sub that asks brings its hidden parent back too, unread as when it replies itself.
                thread.row.unread |= !thread.row.selected && !thread.row.muted;
            }
            if thread.pinned { pinned.push(thread); continue; }
            if let Some(section) = &thread.section {
                match sections.iter_mut().find(|(s, _)| s == section) {
                    Some((_, threads)) => threads.push(thread),
                    None => sections.push((section.clone(), vec![thread])),
                }
                continue;
            }
            if !thread.keep() {
                // Only a thread the days would show takes one of their places.
                let recent = thread.active.is_some_and(|at| at > now - 2 * 86400);
                quiet += usize::from(recent);
                if !recent || quiet > 8 {
                    earlier.push(thread);
                    continue;
                }
            }
            days.push(thread);
        }
        sections.sort_by_key(|((at, _), _)| *at);
        let label = |rows: &mut Vec<Row>, name: &str| {
            let mut row = Row::new(Item::Label, name);
            row.depth = 1;
            rows.push(row);
        };
        // Day labels only part the days from what leads them.
        let labelled = !pinned.is_empty() || !sections.is_empty();
        if !pinned.is_empty() { label(rows, "Pinned"); }
        for thread in pinned { thread.emit(rows, 1, folds); }
        let project = if grouped { self.path.clone() } else { String::new() };
        for ((_, name), threads) in sections {
            let mut row = Row::new(Item::Section { project: project.clone(), name: name.clone() }, name);
            let open = folds.open(&row.item, true);
            row.open = Some(open);
            row.depth = 1;
            if !open {
                row.count = Some(threads.len());
                row.glyph = threads.iter().filter_map(Thread::urgency).max();
            }
            rows.push(row);
            if open { for thread in threads { thread.emit(rows, 1, folds); } }
        }
        let today = |t: &Thread| t.keep() || t.active.is_some_and(|at| at > now - 86400);
        // Each day once, whatever the sort; within it, the sort's order.
        if labelled { days.sort_by_key(|t| !today(t)); }
        let mut day = "";
        for thread in days {
            let this = if today(&thread) { "Today" } else { "Yesterday" };
            if labelled && this != day { label(rows, this); }
            day = this;
            thread.emit(rows, 1, folds);
        }
        let mut group = |item, label: &str, threads: Vec<Thread>| {
            if threads.is_empty() { return; }
            let mut row = Row::new(item, label);
            let open = folds.open(&row.item, false);
            row.open = Some(open);
            row.depth = 1;
            if !open { row.glyph = threads.iter().filter_map(Thread::urgency).max(); }
            rows.push(row);
            if open { for thread in threads { thread.emit(rows, 1, folds); } }
        };
        group(Item::Earlier(self.path.clone()), "Earlier", earlier);
        for t in &mut hidden { t.row.quiet = true; }
        group(Item::Hidden(self.path), "Hidden", hidden);
        if selected { self.extra.push(Row::new(Item::New, "New thread")); }
        for mut row in self.extra {
            row.depth = 1;
            rows.push(row);
        }
    }
}

/// When a thread began: its transcript's birth, else its last activity.
fn born(h: &ConversationHead) -> Option<i64> {
    let at = std::fs::metadata(&h.conv.file).and_then(|m| m.created()).ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
    at.or(Some(h.conv.active))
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

/// How long ago, in a few cells: "now", "8m", "5h", "2d".
fn ago(at: i64, now: i64) -> String {
    match (now - at).max(0) {
        s if s < 60 => "now".into(),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    }
}

pub fn rows(koala: Thread, mut projects: Vec<Project>, now: i64, folds: &Folds, options: &ListOptions) -> Vec<Row> {
    let mut inbox = Row::new(Item::Inbox, "Inbox");
    if koala.urgency() == Some(sub::State::Waiting)
        || projects.iter().flat_map(|p| &p.threads).any(|t| t.urgency() == Some(sub::State::Waiting))
    {
        inbox.glyph = Some(sub::State::Waiting);
    }
    let mut rows = vec![Row::new(Item::Search, "Search"), inbox];
    koala.emit(&mut rows, 0, folds);
    let focus = projects.iter_mut().enumerate().find_map(|(i, p)| Some((i, p.only.take()?)));
    for p in &mut projects {
        let name = p.path.rsplit('/').next().unwrap_or(&p.path).to_owned();
        for t in &mut p.threads {
            let words = [(!options.by_project && focus.is_none()).then(|| name.clone()), t.active.filter(|_| options.time).map(|at| ago(at, now))];
            let words: Vec<_> = words.into_iter().flatten().collect();
            t.row.aside = (!words.is_empty()).then(|| words.join(" · "));
        }
    }
    if let Some((i, only)) = focus {
        rows.extend(focused(projects, i, only, now, folds));
    } else if options.by_project {
        rows.push(Row::new(Item::Projects, "Projects"));
        for (i, project) in projects.into_iter().enumerate() {
            if options.by_worktree && !project.places.is_empty() {
                project.emit_worktrees(&mut rows, i == 0, now, folds, false);
            } else {
                project.emit(&mut rows, i == 0, now, folds, true);
            }
        }
    } else {
        rows.push(Row::new(Item::Projects, "Threads"));
        let mut all = projects.into_iter();
        let mut one = all.next().unwrap_or_default();
        for p in all { one.threads.extend(p.threads); }
        one.emit(&mut rows, true, now, folds, false);
    }
    for row in &mut rows {
        let thread = matches!(row.item, Item::Koala | Item::Thread { .. } | Item::Agent(_) | Item::Remote { .. });
        if thread && !options.logo { row.agent = None; }
        if thread && !options.sub_count { row.count = None; }
    }
    rows.extend([Row::new(Item::Notes, "Notes"), Row::new(Item::Apps, "Apps"), Row::new(Item::Designs, "Designs"), Row::new(Item::Machines, "Machines")]);
    rows
}

use crate::{App, config_file, grid, inbox_key, now, places, projects, tmux, view};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What this machine keeps about threads beside pinned and archived (the app holds those), as
/// `mallee::kept` reads it: read again on each poll and after each change.
#[derive(Default, PartialEq)]
pub(super) struct Marks {
    muted: Vec<String>,
    sections: Vec<(String, String)>,
    hidden: Vec<(String, String)>,
    names: Vec<(String, String)>,
    /// Manual order, first on top.
    order: Vec<String>,
    pub(super) options: ListOptions,
}

impl Marks {
    pub(super) fn read() -> Self {
        Self {
            muted: kept::ids("muted"),
            sections: kept::values("sections"),
            hidden: kept::values("hidden"),
            names: kept::values("names"),
            order: kept::ids("order"),
            options: ListOptions::read(),
        }
    }

    fn value<'a>(list: &'a [(String, String)], id: &str) -> Option<&'a str> {
        list.iter().find(|(i, _)| i == id).map(|(_, v)| v.as_str())
    }

    /// A root thread as you set it apart: its name, mute, section, hidden until it replies, its
    /// place in the list options' sort. `started` is asked only when that sort wants it.
    fn mark(&self, t: &mut Thread, returned: &HashSet<String>, started: impl FnOnce() -> Option<i64>) {
        let Item::Thread { id, .. } = &t.row.item else { return };
        let id = id.clone();
        if let Some(name) = Self::value(&self.names, &id) { t.row.label = name.into(); }
        t.row.muted = self.muted.contains(&id);
        let is = |state| t.row.glyph == Some(state);
        t.hidden = kept::still_hidden(&self.hidden, &id, t.active.unwrap_or(0), is(sub::State::Working), is(sub::State::Waiting));
        // Back from Hidden by itself: unread until it is opened.
        t.row.unread |= !t.hidden && !t.row.selected && (Self::value(&self.hidden, &id).is_some() || returned.contains(&id));
        t.row.unread &= !t.row.muted;
        t.section = Self::value(&self.sections, &id)
            .and_then(|name| self.sections.iter().position(|(_, n)| n == name).map(|at| (at, name.to_owned())));
        t.order = match self.options.sort {
            Sort::Activity => None,
            Sort::Started => started(),
            // ponytail: threads not yet ordered by hand lead, newest first, as a new thread would.
            Sort::Manual => self.order.iter().position(|i| *i == id).map(|at| -(at as i64)),
        };
    }
}

/// The thread a pane runs: the one in hand as this session knows it, even before the agent says so.
fn thread_in<'a>(p: &'a mux::Pane, target: &'a mallee::session::Target) -> &'a str {
    if p.id == target.pane && !target.conversation.is_empty() { &target.conversation }
    else if p.agent_session.is_empty() { &p.conv } else { &p.agent_session }
}

/// Left over by a switch that was cut off, with the other agent still on the same thread: the thread's row is that one's.
fn beside_its_twin(p: &mux::Pane, panes: &[mux::Pane], target: &mallee::session::Target) -> bool {
    p.left_over() && panes.iter().any(|o| o.id != p.id && !o.left_over() && o.alive != Some(false) && o.agent == p.agent && thread_in(o, target) == thread_in(p, target))
}

/// Panes that get no row of their own, and the pane whose row has what they started: one whose agent ended and
/// whose conversation another has now (tmux keeps the ended), and those of archived threads, with no other.
fn rowless<'a>(panes: &'a [mux::Pane], archived: &[String], target: &'a mallee::session::Target) -> HashMap<&'a str, Option<&'a str>> {
    let mut none = HashMap::new();
    for (i, p) in panes.iter().enumerate().filter(|(_, p)| p.id != target.pane) {
        let id = thread_in(p, target);
        if id.is_empty() { continue; }
        if p.parent.is_empty() && id != target.conversation && archived.iter().any(|a| a == id) {
            none.insert(p.id.as_str(), None);
        } else if p.alive == Some(false) {
            let same = |o: &&mux::Pane| o.id != p.id && o.agent == p.agent && thread_in(o, target) == id;
            // the one that runs, else the last that did
            let heir = panes.iter().filter(same).find(|o| o.alive != Some(false) || o.id == target.pane).or_else(|| panes[i..].iter().rfind(same));
            if let Some(heir) = heir { none.insert(p.id.as_str(), Some(heir.id.as_str())); }
        }
    }
    // what an archived thread started goes with it
    while let Some(sub) = panes.iter().find(|p| p.id != target.pane && !none.contains_key(p.id.as_str()) && none.get(p.parent.as_str()) == Some(&None)) {
        none.insert(&sub.id, None);
    }
    none
}

/// The live subs under a thread or a sub (and the pane it runs in, if it does).
fn running_under(panes: &[mux::Pane], target: &mallee::session::Target, item: &Item) -> (Vec<mux::Pane>, Option<mux::Pane>) {
    let own = panes.iter().find(|p| match item {
        Item::Thread { id, .. } => thread_in(p, target) == id,
        Item::Agent(pane) => p.id == *pane,
        _ => false,
    });
    let mut subs: Vec<mux::Pane> = vec![];
    let mut parents: Vec<&str> = own.iter().map(|p| p.id.as_str()).collect();
    while let Some(parent) = parents.pop() {
        for p in panes.iter().filter(|p| p.parent == parent) {
            // A pane labelled its own ancestor is no reason to go round.
            if own.is_some_and(|o| o.id == p.id) || subs.iter().any(|s| s.id == p.id) { continue; }
            subs.push(p.clone());
            parents.push(&p.id);
        }
    }
    (subs, own.cloned())
}

#[derive(Default)]
pub(super) struct State {
    pub(super) switching: Vec<(Item, mux::Pane)>,
    pub(super) marks: Marks,
    pub(super) menu: Option<Menu>,
    pub(super) pick: Option<Pick>,
    /// The worktree in focus and its project (`App::focus` says whether it is there still).
    focus: Option<(String, Key)>,
    focus_gone: bool,
    /// The focus as this session was last told it, or said it. None: not yet.
    focus_said: Option<String>,
    focus_set: Option<Instant>,
    /// Telling it, beside the keys: what the host has, where it didn't take it.
    telling: Option<std::thread::JoinHandle<Option<String>>>,
    /// The worktree of each folder an agent runs in.
    at: HashMap<Key, Key>,
    /// Other projects' worktrees on this machine, read when their picker opens.
    trees: HashMap<String, Vec<places::Worktree>>,
    pub(super) reading_trees: Option<mpsc::Receiver<(String, Vec<places::Worktree>)>>,
    /// Back from Hidden by themselves, and not opened since.
    returned: HashSet<String>,
    folds: Folds,
    /// Each project's worktree folds, read with the thread lists, never while drawing.
    wt_folds: HashMap<String, mallee::worktrees::Folds>,
    drawn: Vec<Row>,
    start: usize,
    history: HashMap<String, Vec<ConversationHead>>,
    loading: Option<mpsc::Receiver<(String, Vec<ConversationHead>)>>,
    refreshed: Option<Instant>,
    pub(super) panes: Vec<mux::Pane>,
    /// The panes, and the focus this session's host has.
    reading: Option<std::thread::JoinHandle<(Vec<mux::Pane>, Option<String>)>>,
    pub(super) polled: Option<Instant>,
}

fn checkout(w: &places::Worktree, branches: bool) -> &str {
    w.label.as_deref().unwrap_or_else(|| {
        if branches && !w.branch.is_empty() { &w.branch } else { &w.name }
    })
}

impl App {
    pub(super) fn sidebar_root(&self) -> String {
        self.world.as_ref().and_then(|m| m.worktrees.iter().find(|w| w.main))
            .map(|w| w.path.clone()).unwrap_or_else(|| self.checkout().to_string_lossy().into_owned())
    }

    /// The pane of the thread in front, once the panes have been read.
    pub(super) fn thread_pane(&self) -> Option<&mux::Pane> {
        let pane = self.session.pane();
        self.sidebar.panes.iter().find(|p| p.id == pane)
    }

    /// Who started the sub in front, by name; None for an agent of yours, or where it isn't known.
    pub(super) fn parent_name(&self) -> Option<&str> {
        let parent = &self.thread_pane().filter(|p| !p.parent.is_empty())?.parent;
        let named = self.session.tabs.iter().find(|t| t.pane == *parent).map(|t| t.name.as_str());
        named.or_else(|| self.panes().iter().find(|p| p.id == *parent).map(|p| if p.name.is_empty() { &p.agent } else { &p.name }.as_str())).filter(|n| !n.is_empty())
    }

    pub(super) fn panes(&self) -> &[mux::Pane] {
        &self.sidebar.panes
    }

    /// The subs of the agent in front as they run, each with what its watcher last saw.
    pub(super) fn running_subs(&self) -> Vec<(mux::Pane, Option<sub::Tab>)> {
        let me = self.session.pane();
        self.sidebar.panes.iter().filter(|p| !me.is_empty() && p.parent == me)
            .map(|p| (p.clone(), self.session.tabs.iter().find(|t| t.pane == p.id).cloned())).collect()
    }

    /// The thread in front rests, and its agent was started again elsewhere, as by a message in the browser: followed, unless
    /// you began something here.
    fn follow_woken(&mut self) {
        let s = &self.session;
        if !s.disconnected() || s.starting.is_some() || s.hand_next.is_some() || s.pending.is_some() || !s.queue.is_empty() { return; }
        let Some(c) = s.conv.clone() else { return };
        let was = s.in_hand();
        let woken = |p: &&mux::Pane| p.id != was && p.machine.is_empty() && p.parent.is_empty() && p.alive != Some(false)
            && mallee::session::matches_conversation(p, &c);
        let [p] = self.sidebar.panes.iter().filter(woken).collect::<Vec<_>>()[..] else { return };
        if mux::starting(&p.id) || mux::held_elsewhere(&p.id) { return; }
        let head = mallee::session::head(c, std::slice::from_ref(p));
        self.session.take_up(head, false);
    }

    /// Neither the multiplexer nor another project's transcript index should block the keys.
    pub(super) fn refresh_sidebar(&mut self) {
        let open = self.left_at.is_some() || self.dash || self.on_inbox() || view::left_open(self, self.cols);
        if self.sidebar.telling.as_ref().is_some_and(|j| j.is_finished()) { self.focus_told(); }
        let state = &mut self.sidebar;
        if state.reading.as_ref().is_some_and(|j| j.is_finished()) && let Some(j) = state.reading.take()
            && let Ok((panes, focus)) = j.join()
        {
            // (one read before it was changed here is old)
            let old = state.focus_set.is_some_and(|set| state.polled.is_none_or(|read| read <= set));
            if panes != state.panes {
                state.panes = panes;
                self.places_read();
                self.follow_woken();
                self.session.dirty = true;
            }
            if !old { self.take_focus(focus); }
        }
        // a new tab has its session's focus from its first picture on
        if self.sidebar.polled.is_none() && self.sidebar.telling.is_none() { self.take_focus(host_focus()); }
        let front = if mallee::attention::on() && !self.dash && self.page.is_none() { self.session.pane() } else { String::new() };
        let state = &mut self.sidebar;
        if state.reading.is_none() && state.polled.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            state.polled = Some(Instant::now());
            // Another mallee, or the desktop, may have set a thread apart since.
            let marks = Marks::read();
            let (pinned, archived) = (kept::ids("pinned"), kept::ids("archived"));
            if marks != state.marks || pinned != self.pinned || archived != self.archived {
                (state.marks, self.pinned, self.archived) = (marks, pinned, archived);
                self.session.dirty = true;
            }
            // (one changed here and not told yet would be read as it was; nobody sees it while no one looks)
            let told = state.telling.is_none() && mallee::attention::on();
            let shown = front.clone();
            state.reading = Some(std::thread::spawn(move || {
                let mut panes = mux::all_panes();
                mallee::acts::limits(&mut panes);
                // (the screens of those without hooks are read for the Inbox alone, but for the one in sight)
                mallee::acts::turns(&mut panes, &shown, |p| (p.id == shown).then(|| sub::state(p)));
                sub::back::note(&panes);
                (panes, told.then(host_focus).flatten())
            }));
            self.read_wt_folds();
            // read in the browser since
            let unread = mallee::alone::unread(&mallee::config_file("unread"), &self.checkout().to_string_lossy());
            if unread != self.finished { (self.finished, self.session.dirty) = (unread, true); }
            // the thread in sight, marked by the Inbox here
            let seen = |k: &String| !front.is_empty() && k.starts_with("local:") && k.rsplit_once('#').is_some_and(|(_, id)| id == front);
            if self.finished.iter().any(seen) {
                self.change_unread(|all| all.retain(|k| !seen(k)));
                self.session.dirty = true;
            }
            if open { self.take_back_hidden(); }
        }
        // the thread names its machine and its subs from the panes; the rest is the sidebar's alone
        if !open { return; }
        self.take_trees();
        let state = &mut self.sidebar;
        let mut read = false;
        if let Some(rx) = &state.loading {
            loop {
                match rx.try_recv() {
                    Ok((path, heads)) => {
                        state.history.insert(path, heads);
                        self.session.dirty = true;
                        read = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => { if read { self.places_read(); } return; }
                    Err(mpsc::TryRecvError::Disconnected) => { state.loading = None; break; }
                }
            }
            if read { self.places_read(); }
        }
        let unread = self.focus().map(|(p, _)| p.clone())
            .filter(|p| *p != self.sidebar_root() && self.sidebar.reading_trees.is_none() && !self.sidebar.trees.contains_key(p));
        let missing = if unread.is_some() { unread } else if self.sidebar.marks.options.grouped_by_worktree()
            && self.sidebar.reading_trees.is_none() && self.layout.projects
            && let Some(m) = &self.world
        {
            let root = self.sidebar_root();
            m.projects.iter().find(|p| **p != root && std::path::Path::new(p.as_str()) != config_file("agent")
                && self.sidebar.folds.open(&Item::Project((*p).clone()), false) && !self.sidebar.trees.contains_key(*p)).cloned()
        } else {
            None
        };
        if let Some(path) = missing { self.read_trees(&path); }
        let focus = self.focus().map(|(p, _)| p.clone()).filter(|p| *p != self.sidebar_root());
        let state = &mut self.sidebar;
        let Some(m) = &self.world else { return };
        if state.refreshed.is_some_and(|t| t.elapsed() < Duration::from_secs(60))
            && focus.as_ref().is_none_or(|path| state.history.contains_key(path))
            && (!self.layout.projects || m.projects.iter().all(|path| state.history.contains_key(path))) { return; }
        let mut folders = if self.layout.projects { m.projects.clone() } else { vec![] };
        if let Some(path) = focus && !folders.contains(&path) { folders.push(path); }
        if self.is_koala() { folders.insert(0, self.sidebar_root()); }
        self.sidebar.refreshed = Some(Instant::now());
        self.sidebar.history.retain(|path, _| folders.contains(path));
        if !folders.is_empty() {
            let (tx, rx) = mpsc::channel();
            projects::load_heads(folders, tx);
            self.sidebar.loading = Some(rx);
        }
    }

    fn read_wt_folds(&mut self) {
        let mut paths = vec![self.sidebar_root()];
        if let Some(world) = &self.world && self.layout.projects {
            for p in &world.projects {
                if std::path::Path::new(p) != config_file("agent") && !paths.contains(p) {
                    paths.push(p.clone());
                }
            }
        }
        self.sidebar.wt_folds = paths.into_iter().map(|p| {
            let f = mallee::worktrees::folds(&p);
            (p, f)
        }).collect();
    }

    fn set_wt_fold(&mut self, project: &str, key: Option<&Key>, open: Option<bool>) {
        match mallee::worktrees::keep_fold(project, key, open) {
            Ok(folds) => { self.sidebar.wt_folds.insert(project.to_owned(), folds); }
            Err(e) => { self.session.note = e; }
        }
        self.session.dirty = true;
    }

    /// Hidden threads that replied or asked come off the list kept, so their next turn doesn't hide them again.
    fn take_back_hidden(&mut self) {
        if self.sidebar.marks.hidden.is_empty() { return; }
        let (_, projects) = self.left_tree();
        let back: Vec<_> = projects.iter().flat_map(|p| &p.threads).filter(|t| !t.hidden || t.urgency() == Some(sub::State::Waiting))
            .filter_map(|t| Some((t.id()?.to_owned(), t.row.selected)))
            .filter(|(id, _)| Marks::value(&self.sidebar.marks.hidden, id).is_some()).collect();
        for (id, selected) in back {
            match kept::set_value("hidden", &id, None) {
                Ok(left) => self.sidebar.marks.hidden = left,
                Err(e) => { self.session.note = e; continue; }
            }
            if !selected { self.sidebar.returned.insert(id); }
            self.session.dirty = true;
        }
    }

    /// Whether a thread, or anything under it, waits on you.
    fn waits(&self, id: &str) -> bool {
        self.left_tree().1.iter_mut().flat_map(|p| &mut p.threads).find_map(|t| t.find(id))
            .is_some_and(|t| t.urgency() == Some(sub::State::Waiting))
    }

    fn selected_agent(&self, row: &mut Row, path: &str, pane: Option<&mux::Pane>) {
        let session = &self.session;
        row.selected = true;
        row.unread = false;
        row.glyph = Some(self.thread_state().unwrap_or(sub::State::Idle));
        if pane.is_none_or(|p| p.parent.is_empty()) && let Some(title) = view::conversation_title(self) {
            row.label = title;
        }
        let wt = self.world.as_ref().and_then(|m| m.here(path));
        let name = pane.map(|p| p.branch.as_str()).filter(|s| !s.is_empty())
            .or_else(|| wt.map(|w| checkout(w, self.layout.branches)))
            .or_else(|| Some(session.branch.as_str()).filter(|b| !b.is_empty()))
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path));
        let host = pane.map(|p| p.machine.as_str()).filter(|s| !s.is_empty() && *s != "local").unwrap_or(places::this_host());
        row.subtitle = Some(format!("{name} · {host}"));
    }

    /// koala, and each project's threads with their subs under them.
    pub(super) fn left_tree(&self) -> (Thread, Vec<Project>) {
        let here = self.checkout().to_string_lossy();
        let target = self.session.target();
        let state = &self.sidebar;
        let mut koala = Thread::new(Row::new(Item::Koala, "koala"));
        koala.row.selected = self.is_koala() && self.session.home();
        koala.row.agent = Some(if koala.row.selected { self.session.agent.clone() } else { "mallee".into() });
        let mut projects = vec![Project { path: self.sidebar_root(), ..Default::default() }];
        let trees = self.world.as_ref().map(|m| m.worktrees.as_slice()).unwrap_or_default();
        if let Some(world) = &self.world && self.layout.projects {
            for path in &world.projects {
                if std::path::Path::new(path) != config_file("agent") && !projects.iter().any(|p| p.path == *path) {
                    projects.push(Project { path: path.clone(), ..Default::default() });
                }
            }
        }
        // in focus from another tab, listed here or not
        if let Some((path, _)) = self.focus() && !projects.iter().any(|p| p.path == *path) {
            projects.push(Project { path: path.clone(), ..Default::default() });
        }
        let mut spaces = HashMap::new();
        for w in trees.iter().filter(|w| !w.path.contains("/.claude/worktrees/")) {
            spaces.insert(tmux::session(&w.path), (0, w.path.as_str()));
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
        let mut seen_runs = std::collections::HashSet::new();
        let runs: Vec<_> = projects.iter().enumerate()
            .flat_map(|(i, p)| crate::pages::factory::rows(self, &p.path).into_iter().map(move |r| (i, r)))
            .filter(|(_, r)| seen_runs.insert(r.id.clone())).collect();
        for (i, run) in &runs {
            let mut row = Row::new(Item::Run(run.id.clone()), &run.title);
            row.glyph = Some(run.state);
            let mut t = Thread::new(row);
            t.at.path = crate::pages::factory::checkout(self, &run.id)
                .map_or_else(|| projects[*i].path.clone(), |at| at.to_string_lossy().into_owned());
            owners.insert(t.row.item.clone(), *i);
            agents.push((run.id.as_str(), None, t));
        }
        let koala_space = tmux::session(&config_file("agent").to_string_lossy());
        let mut selected = false;
        let rowless = rowless(&state.panes, &self.archived, &target);
        // (its agent may have ended: the pane is this thread's still, and one read before it said its conversation says none)
        let mut front = mallee::session::Target { pane: self.session.in_hand(), ..target.clone() };
        // (a terminal of your own can run another thread since)
        if target.pane.is_empty() && state.panes.iter().any(|p| p.id == front.pane && p.terminal.is_some()) { front.pane.clear(); }
        for p in state.panes.iter().filter(|p| !rowless.contains_key(p.id.as_str())) {
            let current = p.id == front.pane;
            let history = if beside_its_twin(p, &state.panes, &front) { None } else { heads.remove(&(p.agent.as_str(), thread_in(p, &front))) };
            let source = history.map(|(i, h)| (i, h.cwd.as_str())).or_else(|| spaces.get(&p.session).copied());
            let mut t = Thread::live(p, history.map(|(_, h)| Thread::history(h, self.pinned.contains(&h.id))));
            let path = if !p.worktree.is_empty() { &p.worktree } else { source.map_or(&*here, |(_, path)| path) };
            // Its own worktree, else the thread's; an agent mallee knows neither of is where its pane is.
            let remote = !p.machine.is_empty() && p.machine != "local";
            t.at = Key {
                machine: if remote { p.machine.clone() } else { String::new() },
                path: if p.worktree.is_empty() && (remote || source.is_none()) && !p.cwd.is_empty() { p.cwd.clone() } else { path.into() },
            };
            // Its screen is read under the checkout here that lists it: a sub's own folder can be on another machine.
            let listed = self.world.iter().flat_map(|w| w.worktrees.iter().chain(&w.inbox))
                .find(|w| w.windows.iter().any(|x| x.pane == p.id)).map_or(path, |w| &w.path);
            let key = inbox_key("local", listed, &p.id);
            let tab = self.session.tabs.iter().find(|tab| tab.pane == p.id);
            let detail = self.details.get(&key);
            if detail.is_some_and(|d| d.asks.is_some() || d.sign_in) { t.row.glyph = Some(sub::State::Waiting); }
            else if let Some(glyph) = tab.and_then(|tab| sub::State::word(tab.state)) {
                t.row.glyph = t.row.glyph.max(Some(glyph));
            } else if p.limit.is_empty() && detail.is_some_and(|d| d.working) { t.row.glyph = Some(sub::State::Working); }
            t.row.unread = p.unread() || self.finished.contains(&key);
            if current {
                self.selected_agent(&mut t.row, path, Some(p));
                selected = true;
            }
            state.marks.mark(&mut t, &state.returned, || p.since.map(|at| at as i64).or_else(|| history.and_then(|(_, h)| born(h))));
            if p.parent.is_empty() && p.session == koala_space {
                t.row.item = Item::Koala;
                t.row.label = "koala".into();
                t.row.subtitle = None;
            } else {
                let i = source.map_or_else(|| owner(&projects, [&p.worktree, &p.cwd]), |(i, _)| i);
                owners.insert(t.row.item.clone(), i);
            }
            let parent = rowless.get(p.parent.as_str()).copied().flatten().unwrap_or(&p.parent);
            // A run's agents are under it, but one started by another of them stays under that one.
            let run = runs.iter().map(|(_, r)| r).find(|r| r.agents.contains(&p.id) && !r.agents.iter().any(|a| a == parent));
            let parent = run.map_or(parent, |r| r.id.as_str());
            agents.push((p.id.as_str(), (!parent.is_empty()).then_some(parent), t));
        }
        for mut t in nest(agents) {
            if t.row.item == Item::Koala {
                if t.row.selected || !koala.row.selected { (koala.row, koala.pane) = (t.row, t.pane); }
                koala.children.append(&mut t.children);
            } else if let Some(&i) = owners.get(&t.row.item) {
                projects[i].threads.push(t);
            }
        }
        for (i, h) in heads.into_values() {
            let mut t = Thread::history(h, self.pinned.contains(&h.id));
            if !selected && h.id == target.conversation {
                self.selected_agent(&mut t.row, &h.cwd, None);
                selected = true;
            }
            state.marks.mark(&mut t, &state.returned, || born(h));
            projects[i].threads.push(t);
        }
        let project = &mut projects[0];
        if !selected && !self.session.home() {
            if self.is_koala() {
                koala.row.agent = Some(self.session.agent.clone());
                self.selected_agent(&mut koala.row, &here, None);
                koala.row.label = "koala".into();
                koala.row.subtitle = None;
            } else {
                let mut row = Row::new(Item::Agent(target.pane.clone()), &self.session.agent);
                row.agent = Some(self.session.agent.clone());
                self.selected_agent(&mut row, &here, None);
                let mut t = Thread::new(row);
                t.active = Some(now());
                t.at.path = here.clone().into_owned();
                project.threads.push(t);
            }
        }
        if archived > 0 { project.extra.push(Row::new(Item::Archived, format!("Archived {archived}"))); }
        project.extra.extend(self.host_panes().into_iter().map(|(id, name)| Row::new(Item::Pane(id), name)));
        self.remote_threads(&mut projects);
        fn place(threads: &mut [Thread], at: &HashMap<Key, Key>) {
            for t in threads {
                if let Some(tree) = at.get(&t.at) { t.at = tree.clone(); }
                place(&mut t.children, at);
            }
        }
        for i in 0..projects.len() {
            place(&mut projects[i].threads, &state.at);
            projects[i].only = self.only(&projects, &projects[i].path);
        }
        if state.marks.options.grouped_by_worktree() || self.focus().is_some() {
            let root = self.sidebar_root();
            let places_list: Vec<_> = (0..projects.len()).map(|i| {
                let path = &projects[i].path;
                let read = if *path == root {
                    self.world.as_ref().is_some_and(|w| !w.worktrees.is_empty())
                } else {
                    state.trees.get(path).is_some_and(|t| !t.is_empty())
                };
                read.then(|| self.places_of(&projects, path))
            }).collect();
            for (i, places) in places_list.into_iter().enumerate() {
                if let Some(places) = places { projects[i].places = places; }
                if let Some(f) = state.wt_folds.get(&projects[i].path) { projects[i].wt_folds = f.clone(); }
            }
        }
        (koala, projects)
    }

    /// Every thread and sub that waits on you or ended since you looked, in no order: the Inbox's.
    pub(super) fn inbox_threads(&self) -> Vec<Listed> {
        fn take(t: Thread, project: &str, under: &str, out: &mut Vec<Listed>) {
            let run = matches!(t.row.item, Item::Run(_));
            // (a run says for itself what it asks)
            let under_it = if run { String::new() } else { t.row.label.clone() };
            for child in t.children { take(child, project, &under_it, out); }
            if !run && (t.row.unread || t.row.glyph == Some(sub::State::Waiting)) {
                out.push(Listed { row: t.row, pane: t.pane, at: t.at, active: t.active, project: project.into(), under: under.into() });
            }
        }
        let (koala, projects) = self.left_tree();
        let mut out = vec![];
        take(koala, "", "", &mut out);
        for p in projects { for t in p.threads { take(t, &p.path, "", &mut out); } }
        out
    }

    fn left_rows(&self) -> Vec<Row> {
        let (koala, projects) = self.left_tree();
        let options = &self.sidebar.marks.options;
        let mut rows = rows(koala, projects, now(), &self.sidebar.folds, options);
        for row in &mut rows {
            match (options.place, &row.item) {
                (_, Item::Only(_)) => {}
                _ if row.away => {}
                (Place::Never, _) => row.subtitle = None,
                (Place::Every, Item::Thread { path, .. }) if row.subtitle.is_none() => {
                    row.subtitle = Some(format!("{} · {}", path.rsplit('/').next().unwrap_or(path), places::this_host()));
                }
                _ => {}
            }
            if self.sidebar.switching.iter().any(|(item, _)| item == &row.item) { row.label.insert_str(0, "✓ "); }
            // at its limit, until when: before any place
            let is = |p: &&mux::Pane| !p.limit.is_empty() && match &row.item { Item::Agent(id) => *id == p.id, Item::Thread { id, .. } => id == p.conversation(), _ => false };
            if row.glyph == Some(sub::State::Failed) && let Some(p) = self.sidebar.panes.iter().find(is) { row.subtitle = Some(p.limit.clone()); }
        }
        rows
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
                    t.at = Key { machine: m.name.clone(), path: w.path.clone() };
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

use crate::pages::Kind;
use crate::{KeyCode, KeyEvent, KeyModifiers, Overlay};
use std::process::Command;

impl App {
    pub(super) fn sidebar_checkout(&self) -> Option<String> {
        match self.left_at.as_ref()? {
            Item::Project(path) if *path == self.sidebar_root() => Some(self.checkout().to_string_lossy().into_owned()),
            Item::Only(project) | Item::NewIn(project) | Item::Elsewhere(project) => self.focus_in(project)
                .filter(|key| key.machine.is_empty()).map_or_else(|| Some(project.clone()), |key| Some(key.path.clone())),
            Item::Worktree { key: Some(key), .. } if key.machine.is_empty() => Some(key.path.clone()),
            Item::Project(path) | Item::Thread { path, .. } => Some(path.clone()),
            _ => None,
        }
    }

    pub(super) fn focus_left(&mut self) {
        self.close_right();
        self.left = true;
        let _ = self.refresh_projects.send(());
        let rows = self.left_rows();
        self.left_at = rows.iter().find(|r| r.selected).or_else(|| rows.iter().find(|r| matches!(r.item, Item::Project(_) | Item::Only(_))))
            .or_else(|| rows.iter().find(|r| r.item == Item::Koala))
            .map(|r| r.item.clone());
        self.session.dirty = true;
    }

    pub(super) fn scroll_left(&mut self, i: usize, key: KeyCode) {
        // An open menu is about the row it was opened on.
        if self.sidebar.menu.is_some() || self.sidebar.pick.is_some() { return; }
        if self.left_at.is_none() { self.left_at = self.sidebar.drawn.get(i).map(|r| r.item.clone()); }
        self.left_key(key.into());
    }

    pub(super) fn click_left(&mut self, i: usize, column: u16, width: u16) {
        let Some(mut row) = self.sidebar.drawn.get(i).cloned() else { return };
        // beside a page the thread behind it isn't drawn as the one shown, but a click must not take it up again
        if self.page.is_some() { row.selected = self.left_rows().iter().any(|r| r.selected && r.item == row.item); }
        if let Some(open) = row.open && column < row.arrow_end(width) {
            match &row.item {
                Item::Worktree { project, key } => self.set_wt_fold(project, key.as_ref(), Some(!open)),
                _ => self.sidebar.folds.set(row.item.clone(), !open),
            }
            if self.left_at.is_some() { self.left_at = Some(row.item); }
            self.session.dirty = true;
        } else {
            self.left_do(row);
        }
    }

    pub(super) fn left_key(&mut self, key: KeyEvent) {
        let mut rows = self.left_rows();
        let mut at = rows.iter().position(|r| Some(&r.item) == self.left_at.as_ref());
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let plain = key.modifiers.is_empty();
        if at.is_none() {
            // The cursor's row went away: land on the selected row, and only move or leave on this key.
            self.focus_left();
            let moves = (plain && matches!(key.code, KeyCode::Down | KeyCode::Up | KeyCode::Char('g' | 'G' | '[' | ']' | 'q') | KeyCode::Esc))
                || (ctrl && matches!(key.code, KeyCode::Char('l' | 'h')));
            if !moves { return; }
            rows = self.left_rows();
            at = rows.iter().position(|r| Some(&r.item) == self.left_at.as_ref());
        }
        let Some(at) = at else { return };
        let row = &rows[at];
        let pickable = |r: &&Row| !matches!(r.item, Item::Projects | Item::Label);
        // Plain keys arrive as their keys.toml action (j as Down); only modified keys arrive as typed.
        match key.code {
            KeyCode::Char('m') if plain => {
                let selected = &mut self.sidebar.switching;
                if let Some(i) = selected.iter().position(|(item, _)| item == &row.item) {
                    selected.remove(i);
                } else if let (_, Some(p)) = running_under(&self.sidebar.panes, &self.session.target(), &row.item) {
                    selected.push((row.item.clone(), p));
                } else { self.session.note = "Mark a running local agent.".into(); return; }
                self.session.note = format!("{} marked · Ctrl+P switches models · Esc clears", selected.len());
            }
            KeyCode::Char('p') if ctrl => self.open_ribbon(),
            KeyCode::Esc if !self.sidebar.switching.is_empty() => {
                self.sidebar.switching.clear();
                self.session.note.clear();
            }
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
            KeyCode::Char('w') if plain => self.open_picker(None),
            KeyCode::Char('n') if plain => self.open_new_wt(),
            KeyCode::Char('z') if plain => {
                let project = self.project_at(&rows, Some(&row.item));
                let heads: Vec<_> = rows.iter().filter_map(|r| match &r.item {
                    Item::Worktree { project: p, key } if p == &project => Some((key.clone(), r.open == Some(true))),
                    _ => None,
                }).collect();
                if !heads.is_empty() {
                    let target = !heads.iter().any(|(_, open)| *open);
                    for (key, _) in heads {
                        self.set_wt_fold(&project, key.as_ref(), Some(target));
                    }
                }
            }
            KeyCode::Char('[') if plain => {
                if let Some(prev) = rows[..at].iter().rev().find(|r| matches!(r.item, Item::Worktree { .. })) {
                    self.left_at = Some(prev.item.clone());
                }
            }
            KeyCode::Char(']') if plain => {
                if let Some(next) = rows[at + 1..].iter().find(|r| matches!(r.item, Item::Worktree { .. })) {
                    self.left_at = Some(next.item.clone());
                }
            }
            KeyCode::Left if plain => match &row.item {
                Item::Worktree { project, key } => self.set_wt_fold(project, key.as_ref(), Some(false)),
                _ if row.open.is_some() => self.sidebar.folds.set(row.item.clone(), false),
                _ => {}
            },
            KeyCode::Right if plain => match &row.item {
                Item::Worktree { project, key } => self.set_wt_fold(project, key.as_ref(), Some(true)),
                _ if row.open.is_some() => self.sidebar.folds.set(row.item.clone(), true),
                _ => self.left_do(row.clone()),
            },
            KeyCode::Char(' ') if plain => match &row.item {
                Item::Worktree { project, key } => self.set_wt_fold(project, key.as_ref(), Some(row.open != Some(true))),
                _ if row.open.is_some() => self.sidebar.folds.set(row.item.clone(), row.open != Some(true)),
                _ => {}
            }
            KeyCode::Enter if plain => self.left_do(row.clone()),
            KeyCode::Char('q') if plain => self.toggle_left(),
            KeyCode::Esc if plain => self.left_at = None,
            KeyCode::Char('.') if plain => self.open_menu(row.item.clone()),
            KeyCode::Char('o') if plain => self.open_menu(Item::Projects),
            KeyCode::Char(c @ ('J' | 'K')) if plain => self.move_by_hand(&rows, at, c == 'J'),
            KeyCode::Char('h') if key.modifiers.contains(KeyModifiers::ALT) => self.open_archived(),
            KeyCode::Char(c @ ('p' | 'a' | 'x')) if key.modifiers.contains(KeyModifiers::ALT) || c == 'a' && plain => {
                if let Item::Thread { id, .. } = &row.item {
                    if let Some(h) = self.head(id) { self.set_apart_head(c, h); }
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

    /// The new thread that has words in it already, in this tab or another, else one opened.
    pub(super) fn new_thread(&mut self, dir: String) {
        let new = Self::path_of(std::path::Path::new(&dir), "terminal-drafts", "");
        if new == self.draft_path() && !self.input.text.trim().is_empty() {
            return self.session.note = "This is the new thread with your words".into();
        }
        if let Some((pane, _)) = Self::held_in(&new) {
            return self.host(&["select-window", "-t", &pane, ";", "select-pane", "-t", &pane], &[]);
        }
        match mux::folder(&dir) {
            Ok(_) => self.in_window(dir, ["--here", "--new"]),
            Err(e) => self.session.note = e,
        }
    }

    /// A page serves until Ctrl-C. Give it a window so stopping it leaves the draft alive.
    fn in_window(&mut self, dir: String, args: [&str; 2]) {
        let exe = mallee::executable().unwrap_or_else(|_| "mallee".into());
        if std::env::var_os("TMUX").is_some() {
            self.host(&["new-window", "-c", &dir, &exe.to_string_lossy(), args[0], args[1]], &[]);
        } else {
            let mut cmd = Command::new(exe);
            cmd.current_dir(dir).args(args);
            self.foreground = Some(cmd);
        }
    }

    /// The pane, in the tmux session mallee is in, of another mallee that has this agent.
    fn tab_with(agent: &str) -> Option<String> {
        std::env::var_os("TMUX")?;
        let pid = mux::tagged(agent, "follower");
        if pid.is_empty() || pid == std::process::id().to_string() { return None; }
        // by its terminal: started from a shell, it is not the pane's own process
        let said = |cmd: &str, args: &[&str]| Some(String::from_utf8_lossy(&Command::new(cmd).args(args).output().ok()?.stdout).trim().to_string());
        let tty = said("ps", &["-o", "tty=", "-p", &pid]).filter(|t| !t.is_empty())?;
        said("tmux", &["list-panes", "-s", "-F", "#{pane_tty} #{pane_id}"])?.lines()
            .find_map(|l| l.strip_prefix("/dev/")?.split_once(' ').filter(|(t, _)| *t == tty).map(|(_, id)| id.into()))
    }

    pub(super) fn left_do(&mut self, row: Row) {
        let focused = self.left_at.take().is_some();
        if let Item::Thread { id, .. } = &row.item { self.sidebar.returned.remove(id); }
        if matches!(row.item, Item::Koala | Item::Project(_) | Item::Thread { .. } | Item::Agent(_) | Item::Remote { .. } | Item::Pane(_) | Item::New | Item::NewIn(_) | Item::Archived)
            && !self.leave_page() { return; }
        match row.item {
            Item::Search => self.open_palette(),
            Item::Inbox => self.toggle_dash(),
            Item::Koala if self.is_koala() => self.to_tab(0),
            Item::Koala => self.koala_agent(),
            Item::Projects => self.open_menu(Item::Projects),
            Item::Label => {}
            Item::Project(ref path) if *path != self.sidebar_root() || self.is_koala() => self.switch_checkout(path.into()),
            Item::Project(_) | Item::Earlier(_) | Item::Section { .. } | Item::Hidden(_) => {
                self.sidebar.folds.set(row.item.clone(), row.open != Some(true));
                if focused { self.left_at = Some(row.item); }
            }
            Item::Worktree { ref project, ref key } => {
                self.set_wt_fold(project, key.as_ref(), Some(row.open != Some(true)));
                if focused { self.left_at = Some(row.item); }
            }
            Item::MoreWorktrees(project) => if !self.open_page(&Kind::Worktrees(project.clone())) { self.open_picker(Some(project)); },
            Item::Only(project) => self.open_picker(Some(project)),
            Item::Elsewhere(_) => if !self.dash { self.toggle_dash() },
            Item::NewIn(project) => self.new_thread_in(&project),
            Item::Archived => self.open_archived(),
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
                // another tab has it, with what is typed there
                else if let Some(tab) = Self::tab_with(&pane) { self.host(&["select-window", "-t", &tab, ";", "select-pane", "-t", &tab], &[]); }
                else { self.screen_of(&pane); }
            }
            Item::Run(id) => if !self.open_page(&Kind::Run(id)) { self.session.note = "That run can't be shown".into(); },
            Item::Remote { target, pane } => self.go_pane(&target, &pane),
            Item::Pane(id) => self.host(&["select-pane", "-t", &id], &[]),
            Item::New => self.new_thread(self.checkout().to_string_lossy().into_owned()),
            Item::Notes if self.open_page(&Kind::Notes) => {}
            Item::Apps => { self.open_page(&Kind::Apps); }
            Item::Designs if self.open_page(&Kind::Designs) => {}
            Item::Machines if self.open_page(&Kind::Machines) => {}
            Item::Notes | Item::Designs => {
                let args = if row.item == Item::Notes { ["notes", "open"] } else { ["design", "open"] };
                self.in_window(self.checkout().to_string_lossy().into_owned(), args);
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

/// How an agent stands, in the one mark and colour it has everywhere.
pub(super) fn state_mark(glyph: sub::State) -> Span<'static> {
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
            Item::Thread { .. } | Item::Agent(_) | Item::Run(_) | Item::Remote { .. } => grid::TITLE + self.deeper(),
            Item::Worktree { .. } | Item::MoreWorktrees(_) | Item::Earlier(_) | Item::Hidden(_) | Item::Label | Item::Section { .. } | Item::New | Item::NewIn(_)
                | Item::Elsewhere(_) | Item::Archived | Item::Pane(_) => grid::LOGO,
            _ => grid::NAME,
        }
    }

    /// Where it starts in a sidebar this wide: the narrowest still shows some of a deep sub's name.
    fn name_in(&self, width: usize) -> usize { (self.name_at() as usize).min(width.saturating_sub(8)).max(1) }

    /// Where a click no longer folds the row: its logo, or its name.
    fn arrow_end(&self, width: u16) -> u16 {
        let shift = self.name_at().saturating_sub(self.name_in(width as usize) as u16);
        let end = if self.name_at() >= grid::TITLE { grid::LOGO + self.deeper() } else { grid::NAME };
        end.saturating_sub(shift)
    }

    /// How far past a thread's columns a sub of one stands. koala's own subs use the thread's.
    fn deeper(&self) -> u16 { grid::SUB * (self.depth as u16).saturating_sub(1) }

    fn line(&self, width: usize, cursor: bool, search: &str) -> Line<'static> {
        let dim = Style::new().fg(Color::Indexed(245));
        if let Some(head) = &self.head {
            return self.worktree_line(head, width, cursor);
        }
        let group = matches!(self.item, Item::Earlier(_) | Item::Hidden(_) | Item::Elsewhere(_) | Item::MoreWorktrees(_));
        let section = matches!(self.item, Item::Section { .. });
        let thread = matches!(self.item, Item::Thread { .. } | Item::Agent(_) | Item::Run(_) | Item::Remote { .. });
        let name_at = self.name_in(width);
        let shift = (self.name_at() as usize).saturating_sub(name_at);

        let mut right = Line::default();
        if let Some(aside) = &self.aside { right.push_span(Span::styled(format!(" {aside}"), dim)); }
        if let Some(n) = self.count.filter(|_| !section) { right.push_span(Span::styled(format!(" {n}"), dim)); }
        if !thread && let Some(glyph) = self.glyph { right.extend([Span::raw(" "), state_mark(glyph)]); }
        if group { right.push_span(Span::styled(if self.open == Some(true) { " ▾" } else { " ›" }, dim)); }
        if section {
            let fold = if self.open == Some(false) { format!(" ▸ {}", self.count.unwrap_or(0)) } else { " ▾".into() };
            right.push_span(Span::styled(fold, dim));
        }
        if self.item == Item::Search { right.push_span(Span::styled(format!(" {search}"), dim)); }
        if matches!(self.item, Item::Only(_)) { right.push_span(Span::styled(if width >= SAYS_ALL { " show all ×" } else { " ×" }, dim)); }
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
                // (its sign also where pictures can be drawn: a logo is two columns wide, and the name would touch it)
                at(grid::ICON, Span::styled(mallee::icons::of("mallee").mark, Style::new().fg(view::mark_color("mallee")).bold()));
                at(grid::ICON + 1, Span::raw(view::CLEAR));
            }
            Item::Search => at(grid::ICON, Span::styled("⌕", dim)),
            Item::Inbox => at(grid::ICON, Span::styled("⌸", dim)),
            Item::Notes => at(grid::ICON, Span::styled("≡", dim)),
            Item::Apps => at(grid::ICON, Span::styled("▦", dim)),
            Item::Designs => at(grid::ICON, Span::styled("⧉", dim)),
            Item::Machines => at(grid::ICON, Span::styled("⌂", dim)),
            Item::Project(_) => if let Some(arrow) = arrow { at(grid::ICON, arrow) },
            Item::Only(_) => at(grid::ICON, Span::styled("⑂", home_key())),
            _ if thread => {
                let rail = self.sub.then(|| Span::styled("│", dim));
                if let Some(mark) = arrow.or(rail) { at(grid::ARROW + self.deeper(), mark); }
                // A Kitty mark occupies two cells and its foreground encodes the image ID.
                if let Some(agent) = &self.agent { at(grid::LOGO + self.deeper(), view::agent_mark(agent)); }
                if let Some(glyph) = self.glyph { at(grid::STATE + self.deeper(), state_mark(glyph)); }
            }
            _ => {}
        }
        // what waits for you is the strongest row, without colour too; one that just asked is unread as well
        let style = if thread && self.glyph == Some(sub::State::Waiting) { HOME_TEXT.bold().fg(Color::Yellow) }
            else if self.selected || self.unread { HOME_TEXT.bold() }
            else if group || section || self.quiet || matches!(self.item, Item::New | Item::NewIn(_) | Item::Archived | Item::Label) { dim }
            else if matches!(self.item, Item::Project(_) | Item::Only(_)) { HOME_TEXT.bold() }
            else if matches!(self.glyph, Some(sub::State::Done | sub::State::Idle)) { HOME_META } else { HOME_TEXT };
        let cells = width.saturating_sub(name_at + right.width());
        let title = if matches!(self.item, Item::Remote { .. }) { view::middle(&self.label, cells) }
            else { cut(&self.label, cells) };
        at(self.name_at(), Span::styled(sidebar_field(&title, cells), style));
        line.extend(right.spans);
        view::one_row(line.spans, width)
    }

    /// A worktree heading row: arrow at col 2, nickname at col 4, dim branch + machine, sums or focus at right, ± from 44 cols.
    fn worktree_line(&self, head: &WorktreeHead, width: usize, cursor: bool) -> Line<'static> {
        let dim = Style::new().fg(Color::Indexed(245));
        let is_open = self.open == Some(true);
        let name_at = self.name_in(width);
        let shift = (self.name_at() as usize).saturating_sub(name_at);

        // Build the right slot first so folded sums are never cut.
        let mut right = Line::default();
        if !is_open {
            let mut push_sum = |sign: &str, n: usize, style: Style| {
                if n == 0 { return; }
                right.push_span(Span::raw(" "));
                right.push_span(Span::styled(format!("{sign}{n}"), style));
            };
            push_sum("◆", head.waiting, Style::new().fg(Color::Yellow).bold());
            push_sum("✕", head.failed, Style::new().fg(Color::Red));
            push_sum("●", head.working, home_key());
            push_sum("✓", head.done, Style::new().fg(Color::Green));
        } else if cursor && !head.deleted_group {
            right.push_span(Span::raw(" "));
            right.push_span(Span::styled("f", home_key()));
            right.push_span(Span::styled(" focus", dim));
        } else if head.in_hand {
            right.push_span(Span::raw(" "));
            right.push_span(Span::styled("focus", HOME_META));
        }
        right.push_span(" ");
        let right_w = right.width();

        // +added −deleted from 44 columns on, aligned before the right slot.
        let mut pm_spans: Vec<Span<'static>> = vec![];
        let mut pm_w = 0usize;
        let mut pm_right_pad = 0usize;
        if width >= 44 && (head.added > 0 || head.deleted > 0) {
            let del_s = if head.deleted > 0 { format!("−{}", head.deleted) } else { String::new() };
            let add_s = if head.added > 0 { format!("+{}", head.added) } else { String::new() };
            let del_len = del_s.chars().count();
            let del_col = del_len.max(6);
            if !add_s.is_empty() {
                pm_spans.push(Span::styled(add_s, Style::new().fg(Color::Green)));
                pm_spans.push(Span::raw(" ".repeat(1 + del_col.saturating_sub(del_len))));
            }
            if !del_s.is_empty() {
                pm_spans.push(Span::styled(del_s, Style::new().fg(Color::Red)));
            }
            pm_w = pm_spans.iter().map(Span::width).sum();
            pm_right_pad = 10usize.saturating_sub(right_w);
        }
        let show_pm = !pm_spans.is_empty() && name_at + 4 + 1 + pm_w + pm_right_pad + right_w <= width;
        let text_room = width.saturating_sub(name_at + right_w + if show_pm { pm_w + pm_right_pad + 1 } else { 0 });

        let mut line = Line::from(Span::styled(if cursor { "›" } else { " " }, home_key().bold()));
        let mut at = |col: u16, span: Span<'static>| {
            let Some(pad) = (col as usize).checked_sub(shift + line.width()) else { return };
            line.extend([Span::raw(" ".repeat(pad)), span]);
        };
        at(grid::ARROW, Span::styled(if is_open { "▾" } else { "▸" }, dim));

        // Nickname before branch: swap these two to flip them.
        let (primary, secondary) = (self.label.as_str(), head.branch.as_str());
        let name_shown = cut(primary, text_room);
        let name_w = Span::raw(&name_shown).width();
        let name_style = if head.deleted_group { HOME_META } else if cursor { HOME_TEXT.bold() } else { HOME_META.bold() };
        at(self.name_at(), Span::styled(name_shown, name_style));

        let mut rem = text_room.saturating_sub(name_w);
        let machine_tail = if head.machine.is_empty() { String::new() } else { format!(" · {}", head.machine) };
        let machine_w = Span::raw(&machine_tail).width();
        if machine_w == 0 {
            if !secondary.is_empty() && rem > 4 {
                let b = cut(secondary, rem - 1);
                let bw = Span::raw(&b).width();
                line.push_span(Span::raw(" "));
                line.push_span(Span::styled(b, dim));
                rem = rem.saturating_sub(1 + bw);
            }
        } else if rem >= machine_w {
            let branch_room = rem.saturating_sub(machine_w + 1);
            if !secondary.is_empty() && branch_room >= 4 {
                let b = cut(secondary, branch_room);
                let bw = Span::raw(&b).width();
                line.push_span(Span::raw(" "));
                line.push_span(Span::styled(b, dim));
                rem = rem.saturating_sub(1 + bw);
            }
            line.push_span(Span::styled(machine_tail, dim));
            rem = rem.saturating_sub(machine_w);
        }

        if rem > 0 { line.push_span(Span::raw(" ".repeat(rem))); }
        if show_pm {
            line.push_span(Span::raw(" "));
            line.extend(pm_spans);
            if pm_right_pad > 0 { line.push_span(Span::raw(" ".repeat(pm_right_pad))); }
        }
        // On a tiny sidebar, trim the left before cutting folded sums.
        if line.width() + right_w > width && right_w <= width {
            let keep_left = width - right_w;
            let mut built = view::one_row(line.spans, keep_left);
            let pad = keep_left.saturating_sub(built.width());
            if pad > 0 { built.push_span(Span::raw(" ".repeat(pad))); }
            built.spans.extend(right.spans);
            return view::one_row(built.spans, width);
        }
        line.extend(right.spans);
        view::one_row(line.spans, width)
    }
}

/// How wide the sidebar has to be for the row in focus to say "show all" beside its ×.
const SAYS_ALL: usize = 28;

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
    let over = view::left_over(app, full.width);
    let drawer = !over && !view::left_open(app, full.width);
    let width = if drawer { full.width } else if over { view::LEFT_OVER } else { view::left_width(app) };
    let right = !drawer && app.layout.sidebar == crate::tui::Side::Right;
    let origin = if right { full.width - width - if view::side_open(app, full.width) { view::side_w(app) } else { 0 } } else { 0 };
    if width < 8 || full.height < 7 {
        frame.render_widget(app.keys.sidebar.hint(&app.keys, KeyCode::Esc, "back"), full);
        return;
    }
    frame.render_widget(ratatui::widgets::Clear, Rect { x: origin, width, ..full });
    if !drawer {
        let edge = if right { origin } else { width - 1 };
        for y in 0..full.height { put(frame, edge, y, 1, Line::styled("│", if over { home_key() } else { branch() })); }
        if over {
            // The thread is only to be seen: a click on it goes back to it, as Esc does.
            app.hits.borrow_mut().clear();
            app.rows.borrow_mut().clear();
            let after = origin + width;
            for (x, w) in [(0, origin), (after, full.width - after)] { hit(app, x, 0, w, full.height, Hit::SideKey(KeyCode::Esc)); }
        } else {
            hit(app, edge, 0, 1, full.height, Hit::Edge(crate::Edge::Nav));
        }
    }
    let x = origin + u16::from(right);
    let w = width - u16::from(!drawer);
    let bottom = full.height - 1;
    let mut rows = app.left_rows();
    // a page's own row is the one shown, not the thread's behind it (drawn only: a click on that thread goes back to it)
    if let Some((kind, _)) = &app.page {
        for row in &mut rows {
            row.selected = match (&row.item, kind) {
                (Item::Run(id), Kind::Run(shown)) => id == shown,
                (Item::Apps, Kind::Apps) | (Item::Inbox, Kind::Inbox) | (Item::Notes, Kind::Notes | Kind::Note(..)) | (Item::Designs, Kind::Designs) | (Item::Machines, Kind::Machines) => true,
                _ => false,
            };
        }
    }
    let footer = rows.len() - 4;
    let tall = full.height >= 16;
    let top = if tall { grid::RULE + 1 } else { 1 };
    // over the projects: what is stopped, else who works and how to stop them all
    let mut halt = crate::stop_all::line(app, rows.iter().filter(|r| r.glyph == Some(sub::State::Working) && r.item != Item::Inbox).count());
    let end = bottom.saturating_sub(4 + u16::from(tall));
    let room = end.saturating_sub(top) as usize;
    let at = rows.iter().position(|r| Some(&r.item) == app.left_at.as_ref());
    let anchor = at.filter(|&i| i < footer).or_else(|| rows.iter().position(|r| r.selected)).unwrap_or(0);
    // the blank row over PROJECTS: kept unless the window is too short to spare it
    let gap = usize::from(tall || room > rows[..footer].iter().map(Row::height).sum::<usize>());
    let taken = if halt.is_some() { 1 + gap } else { 0 };
    let start = scroll(&rows, if app.left_at.is_some() { app.sidebar.start } else { 0 }, anchor, room.saturating_sub(gap + taken));
    // (it stays in sight where the list is scrolled past the projects' title)
    let said_at = rows.iter().position(|r| matches!(r.item, Item::Projects | Item::Only(_))).unwrap_or(0).max(start);
    let mut said = false;
    app.sidebar.start = start;
    let search = app.keys.shown("ctrl-k");
    let rule = || Line::styled("─".repeat(w as usize), branch());
    if tall {
        put(frame, x, grid::RULE, w, rule());
        put(frame, x, end, w, rule());
    }
    let mut y = top;
    // Where each drawn row landed, for a menu to open beside it.
    let mut ys = vec![];
    for (i, row) in rows.iter().enumerate().skip(start) {
        if i >= footer {
            y = bottom - (rows.len() - i) as u16;
        } else if y >= end { continue; }
        if i == said_at && let Some((line, word)) = halt.take() {
            if i > start { y += gap as u16; }
            if y < end {
                put(frame, x, y, w, line);
                put(frame, x + w.saturating_sub(word.chars().count() as u16 + 1), y, word.len() as u16, Line::styled(word, home_key()));
                hit(app, x, y, w, 1, Hit::HaltOpen);
                y += 1;
                said = true;
            }
        }
        if row.item == Item::Projects {
            if i > start || said { y += gap as u16; }
            if y >= end { continue; }
            let grey = Style::new().fg(Color::Indexed(245));
            // ≡ the list options: teal when one isn't the default, or while they are open.
            let set = app.sidebar.marks.options != ListOptions::default() || app.sidebar.menu.as_ref().is_some_and(|m| m.item == Item::Projects);
            let title = format!("{}{}", " ".repeat(grid::ICON as usize), row.label.to_uppercase());
            let pad = (w as usize).saturating_sub(title.chars().count() + 2);
            put(frame, x, y, w, Line::from(vec![Span::styled(title, grey.bold()), Span::raw(" ".repeat(pad)),
                Span::styled("≡", if set { home_key() } else { grey })]));
            hit(app, x, y, w, 1, Hit::Left(i));
            ys.push((i, y));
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
        let only = matches!(row.item, Item::Only(_));
        if only && !cursor { frame.buffer_mut().set_style(area, Style::new().bg(view::MENU_BG)); }
        put(frame, x, y, w, line);
        if h == 2 && let Some(place) = &row.subtitle {
            let name_at = row.name_in(w as usize);
            // the thread in hand from elsewhere: its worktree can be focused on from here
            let focus = if row.away && w as usize >= name_at + 16 { " focus" } else { "" };
            let cells = (w as usize).saturating_sub(name_at + 1 + focus.len());
            // no room for both: the branch, without the machine
            let muted = if row.muted { " · muted" } else { "" };
            let place = if Span::raw(place).width() + Span::raw(muted).width() > cells { place.rsplit_once(" · ").map_or(place.as_str(), |(name, _)| name) } else { place };
            let place = format!("{place}{muted}");
            put(frame, x, y + 1, w, Line::from(vec![
                Span::styled(if only { " " } else { "▌" }, home_key()), Span::raw(" ".repeat(name_at - 1)),
                Span::styled(sidebar_field(&view::middle(&place, cells), cells), HOME_META), Span::styled(focus, HOME_META),
            ]));
        }
        hit(app, x, y, w, h, Hit::Left(i));
        let end = |cells: u16, y: u16| hit(app, x + w.saturating_sub(cells), y, w.min(cells), 1, Hit::SideAll(i));
        if only { end(if w as usize >= SAYS_ALL { 12 } else { 4 }, y); }
        if row.away && h == 2 { end(7, y + 1); }
        if row.open == Some(true) && row.head.as_ref().is_some_and(|head| !head.deleted_group && (cursor || head.in_hand)) { end(if cursor { 9 } else { 7 }, y); }
        ys.push((i, y));
        y += h;
    }
    let narrowed = app.left_at.is_some() && app.focus().is_some();
    app.sidebar.drawn = rows;
    let focused = app.left_at.is_some();
    let keys = &app.keys.sidebar;
    let local = |c, label| keys.hint(&app.keys, KeyCode::Char(c), label);
    let projects = if focused { local('p', "projects") } else { app.keys.hint("ctrl-z p", "projects") };
    let trees = if focused { local('w', "trees") } else { app.keys.hint("ctrl-z w", if w >= 33 { "worktrees" } else { "trees" }) };
    let controls = |frame: &mut Frame, y, items: &[(&str, Hit)]| actions(app, frame, x + 1, y, w - 2, items);
    controls(frame, 0, &[(&projects, Hit::Leader('p')), (&trees, if focused { Hit::SideKey(KeyCode::Char('w')) } else { Hit::Leader('w') })]);
    let back = keys.hint(&app.keys, KeyCode::Esc, "back");
    let tree = local('w', "worktree");
    let new = local('n', "new");
    let away = app.sidebar.drawn.iter().any(|r| r.away && Some(&r.item) == app.left_at.as_ref());
    let focus = local('f', if narrowed && !away { "show all" } else { "focus" });
    let close = local('q', "hide");
    let archive = local('a', "archive");
    let menu = local('.', "menu");
    let options = local('o', "options");
    let hide = app.keys.hint("prefix b", "hide");
    let nav = app.keys.hint("prefix e", "focus");
    let buttons: &[(&str, Hit)] = if narrowed {
        &[(&back, Hit::SideKey(KeyCode::Esc)), (&focus, Hit::SideKey(KeyCode::Char('f'))), (&tree, Hit::SideKey(KeyCode::Char('w')))]
    } else if drawer {
        &[(&back, Hit::ToggleLeft), (&menu, Hit::SideKey(KeyCode::Char('.'))), (&options, Hit::SideKey(KeyCode::Char('o'))), (&new, Hit::Leader('n')), (&focus, Hit::Leader('f'))]
    } else if matches!(app.left_at, Some(Item::Thread { .. } | Item::Agent(_))) {
        &[(&menu, Hit::SideKey(KeyCode::Char('.'))), (&archive, Hit::Archive), (&close, Hit::ToggleLeft), (&options, Hit::SideKey(KeyCode::Char('o')))]
    } else if focused {
        &[(&new, Hit::Leader('n')), (&focus, Hit::Leader('f')), (&close, Hit::ToggleLeft)]
    } else {
        &[(&hide, Hit::ToggleLeft), (&nav, Hit::Leader('e'))]
    };
    if over {
        // Its keys take the whole last row, over the thread's own.
        frame.render_widget(ratatui::widgets::Clear, Rect { y: bottom, height: 1, ..full });
        let [down, open, back] = [(KeyCode::Down, "move"), (KeyCode::Enter, "open"), (KeyCode::Esc, "close")].map(|(k, label)| keys.hint(&app.keys, k, label));
        actions(app, frame, 1, bottom, full.width - 2, &[(&down, Hit::SideKey(KeyCode::Down)), (&open, Hit::SideKey(KeyCode::Enter)),
            (&menu, Hit::SideKey(KeyCode::Char('.'))), (&options, Hit::SideKey(KeyCode::Char('o'))), (&back, Hit::SideKey(KeyCode::Esc)),
            (&new, Hit::Leader('n')), (&focus, Hit::Leader('f'))]);
    } else {
        controls(frame, bottom, buttons);
    }
    // Beside the sidebar, never over the rows it changes; inside the screen when the sidebar is the screen.
    let side = if right { (origin, false) } else { (x + w + 1, true) };
    if app.sidebar.pick.is_some() {
        let y = app.sidebar.drawn.iter().position(|r| r.item == Item::Projects).and_then(|i| ys.iter().find(|(at, _)| *at == i)).map_or(top, |(_, y)| *y);
        draw_pick(app, frame, side, y);
    }
    if let Some(menu) = &app.sidebar.menu {
        let y = app.sidebar.drawn.iter().position(|r| r.item == menu.item)
            .and_then(|i| ys.iter().find(|(at, _)| *at == i)).map_or(top, |(_, y)| *y);
        draw_menu(app, frame, side, y);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_waits_is_yellow_also_unread_and_selected() {
        let mut row = Row::new(Item::Agent("%1".into()), "relay-docs");
        (row.glyph, row.unread, row.selected) = (Some(sub::State::Waiting), true, true);
        let line = row.line(32, false, "");
        let name = line.spans.iter().find(|s| s.content.contains("relay-docs")).expect("its name is drawn");
        assert_eq!(name.style.fg, Some(Color::Yellow));
    }

    use super::*;

    const NOW: i64 = 1_000_000;

    #[test]
    fn the_row_of_a_new_thread_in_another_tab_goes_to_that_tab() {
        crate::plan_comments::alone("the_row_of_a_new_thread_in_another_tab_goes_to_that_tab", || {
            let tmux = |args: &[&str]| String::from_utf8(Command::new("tmux").args(args).output().unwrap().stdout).unwrap().trim().to_string();
            let here = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "tabs", "sleep 60"]);
            let other = tmux(&["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", "tabs:", "sleep 60 & echo $! > pid; wait"]);
            // its mallee was started from a shell there
            let at = std::env::current_dir().unwrap().join("pid");
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let pid = loop {
                let pid = std::fs::read_to_string(&at).unwrap_or_default().trim().to_string();
                if !pid.is_empty() || std::time::Instant::now() > until { break pid; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            let agent = tmux(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "agents", "sleep 60"]);
            tmux(&["set-option", "-p", "-t", &agent, "@mallee_follower", &pid]);
            // mallee is in the first tab (this process is the test's own, with no other thread at work yet)
            unsafe {
                std::env::set_var("TMUX", tmux(&["display-message", "-p", "-t", &here, "#{socket_path},#{pid},0"]));
                std::env::set_var("TMUX_PANE", &here);
            }
            let row = |id: &str| Thread::live(&mux::Pane { id: id.into(), agent: "claude".into(), ..Default::default() }, None).row;
            assert_eq!(row(&agent).glyph, Some(sub::State::Idle), "nothing was asked yet");
            let (mut app, _tx) = crate::plan_comments::app();
            app.left_do(row(&agent));
            let shown = tmux(&["display-message", "-p", "-t", "tabs:", "#{pane_id}"]);
            let bare = app.foreground.is_some();
            tmux(&["kill-server"]);
            assert_eq!((shown, bare), (other, false), "{}", app.session.note);
        });
    }

    fn root(name: &str, path: &str, age: i64) -> Thread {
        let item = Item::Thread { id: name.into(), path: path.into() };
        let mut t = Thread::new(Row::new(item, name));
        t.active = Some(NOW - age);
        t.at.path = path.into();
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
        let by_proj = ListOptions { by_worktree: false, ..Default::default() };
        let tree = rows(koala(), projects, NOW, &Folds::default(), &by_proj);
        assert_eq!(labels(&tree), ["Search", "Inbox", "koala", "Projects", "mallee", "Pinned", "Review", "Today",
            "Save", "Relay plan", "relay-tests", "New thread", "wazo", "Notes", "Apps", "Designs", "Machines"]);
        assert_eq!(tree[12].count, Some(1));
    }

    #[test]
    fn pinned_then_sections_in_hand_order_then_days_and_hidden_last_or_one_list_of_every_project() {
        let marked = |name: &str, age: i64, set: fn(&mut Thread)| { let mut t = root(name, "/mallee", age); set(&mut t); t };
        let threads = || vec![
            marked("Ship notes", 20, |t| t.section = Some((1, "Release 0.3".into()))),
            marked("Rotate keys", 5, |t| t.section = Some((1, "Release 0.3".into()))),
            marked("Phone", 30, |t| t.section = Some((0, "Phone app".into()))),
            marked("Quiet", 40, |t| t.hidden = true),
            marked("Match", 900_000, |t| t.pinned = true),
            root("Save", "/mallee", 10),
            root("Docs", "/mallee", 100_000),
        ];
        let mut folds = Folds::default();
        let by_proj = ListOptions { by_worktree: false, ..Default::default() };
        let tree = rows(koala(), vec![project(threads())], NOW, &folds, &by_proj);
        assert_eq!(&labels(&tree)[4..], ["mallee", "Pinned", "Match", "Phone app", "Phone", "Release 0.3", "Rotate keys",
            "Ship notes", "Today", "Save", "Yesterday", "Docs", "Hidden", "New thread", "Notes", "Apps", "Designs", "Machines"]);
        // A section folds to its count; Hidden opens dim, each row saying it waits for a reply.
        folds.set(Item::Section { project: "/mallee".into(), name: "Release 0.3".into() }, false);
        folds.set(Item::Hidden("/mallee".into()), true);
        let tree = rows(koala(), vec![project(threads())], NOW, &folds, &by_proj);
        assert_eq!(&labels(&tree)[9..17], ["Release 0.3", "Today", "Save", "Yesterday", "Docs", "Hidden", "Quiet", "New thread"]);
        assert_eq!((tree[9].open, tree[9].count), (Some(false), Some(2)));
        let mut asked = marked("Quiet", 40, |t| t.hidden = true);
        asked.children.push(sub("relay-tests", "codex", sub::State::Waiting));
        let back = rows(koala(), vec![project(vec![asked])], NOW, &Folds::default(), &by_proj);
        assert_eq!(&labels(&back)[4..8], ["mallee", "Quiet", "relay-tests", "New thread"]);
        assert!(back[5].unread);
        assert!(tree[15].quiet && tree[15].aside.is_none(), "the heading says it, the title has the room");
        // Group None: one Threads list of every project's, each row ending with its project.
        let mut wazo = project(vec![root("Gpui", "/wazo", 1)]);
        wazo.path = "/wazo".into();
        let none = ListOptions { by_project: false, time: true, ..Default::default() };
        let tree = rows(koala(), vec![project(threads()), wazo], NOW, &Folds::default(), &none);
        assert_eq!(&labels(&tree)[3..15], ["Threads", "Pinned", "Match", "Phone app", "Phone", "Release 0.3", "Rotate keys",
            "Ship notes", "Today", "Gpui", "Save", "Yesterday"]);
        assert_eq!(tree[12].aside.as_deref(), Some("wazo · now"));
        assert_eq!(tree[13].aside.as_deref(), Some("mallee · now"));
        assert!(!tree.iter().any(|r| matches!(r.item, Item::Project(_))));
    }

    #[test]
    fn marks_name_mute_section_and_order_a_thread_and_a_hidden_one_comes_back_unread_when_it_replies() {
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let mut marks = Marks {
            muted: vec!["m".into()],
            sections: vec![pair("x", "Release"), pair("s", "Phone"), pair("y", "Release")],
            hidden: vec![pair("h", &(NOW - 5).to_string())],
            names: vec![pair("s", "Phone app")],
            order: vec!["b".into(), "a".into()],
            options: ListOptions { sort: Sort::Manual, ..Default::default() },
        };
        let marked = |marks: &Marks, id: &str, age: i64| {
            let mut t = root(id, "/mallee", age);
            t.row.unread = id == "m";
            marks.mark(&mut t, &HashSet::from(["r".to_owned()]), || None);
            t
        };
        let s = marked(&marks, "s", 1);
        assert_eq!((s.row.label.as_str(), s.section.clone()), ("Phone app", Some((1, "Phone".into()))));
        assert!(marked(&marks, "m", 1).row.muted && !marked(&marks, "m", 1).row.unread);
        assert!(marked(&marks, "h", 5).hidden);
        let back = marked(&marks, "h", 1);
        assert!(!back.hidden && back.row.unread);
        assert!(marked(&marks, "r", 1).row.unread);
        // What it writes while it works is not its reply yet.
        let mut busy = root("h", "/mallee", 1);
        busy.row.glyph = Some(sub::State::Working);
        marks.mark(&mut busy, &HashSet::new(), || None);
        assert!(busy.hidden && !busy.row.unread);
        assert_eq!([marked(&marks, "a", 1).order, marked(&marks, "b", 1).order, marked(&marks, "c", 1).order], [Some(-1), Some(0), None]);
        marks.options.sort = Sort::Started;
        assert_eq!(marked(&marks, "a", 1).order, None);
    }

    #[test]
    fn old_threads_ordered_first_leave_the_days_their_places() {
        let ordered = |name: &str, age: i64, at: i64| { let mut t = root(name, "/mallee", age); t.order = Some(at); t };
        let mut threads: Vec<_> = (0..9).map(|i| ordered("Old", 300_000, 100 - i)).collect();
        threads.push(ordered("Fresh", 10, 1));
        let tree = rows(koala(), vec![project(threads)], NOW, &Folds::default(), &ListOptions::default());
        assert_eq!(&labels(&tree)[5..8], ["Fresh", "Earlier", "New thread"]);
    }

    #[test]
    fn each_day_comes_once_in_any_sort() {
        let ordered = |name: &str, age: i64, at: i64| { let mut t = root(name, "/mallee", age); t.order = Some(at); t };
        let mut pin = root("Pin", "/mallee", 1);
        pin.pinned = true;
        let p = project(vec![pin, ordered("A", 10, 4), ordered("B", 100_000, 3), ordered("C", 20, 2), ordered("D", 110_000, 1)]);
        let none = ListOptions { by_project: false, ..Default::default() };
        let tree = rows(koala(), vec![p], NOW, &Folds::default(), &none);
        assert_eq!(&labels(&tree)[4..13], ["Pinned", "Pin", "Today", "A", "C", "Yesterday", "B", "D", "New thread"]);
    }

    #[test]
    fn a_move_by_hand_keeps_what_another_window_ordered() {
        let ids = |s: &str| s.chars().map(String::from).collect::<Vec<_>>();
        let moved = |kept, manual, drawn, rest, (id, past), down| menu::by_hand(ids(kept), manual, ids(drawn), ids(rest), (id, past), down).concat();
        // Drawn abcd here; another window has since put d first.
        assert_eq!(moved("dabc", true, "abcd", "abcdz", ("a", "b"), true), "zdbac");
        assert_eq!(moved("dabc", true, "abcd", "abcd", ("c", "b"), false), "dacb");
        // A new thread leads until it is moved.
        assert_eq!(moved("abc", true, "nabc", "nabc", ("n", "a"), true), "anbc");
        // From another sort: as drawn, then as kept, then the rest.
        assert_eq!(moved("cbx", false, "abc", "abcz", ("a", "b"), true), "bacxz");
    }

    #[test]
    fn a_thread_in_hand_runs_in_its_pane_before_the_agent_says_so() {
        let pane = |id: &str, parent: &str, session: &str| mux::Pane { id: id.into(), parent: parent.into(), agent_session: session.into(), ..Default::default() };
        let panes = [pane("%1", "", ""), pane("%2", "%1", ""), pane("%3", "", "other"), pane("%4", "%3", ""), pane("%5", "%2", "")];
        let target = mallee::session::Target { pane: "%1".into(), conversation: "here".into(), ..Default::default() };
        let under = |id: &str| {
            let (subs, own) = running_under(&panes, &target, &Item::Thread { id: id.into(), path: "/mallee".into() });
            (own.map(|p| p.id), subs.into_iter().map(|p| p.id).collect::<Vec<_>>())
        };
        assert_eq!(under("here"), (Some("%1".into()), vec!["%2".into(), "%5".into()]));
        assert_eq!(under("other"), (Some("%3".into()), vec!["%4".into()]));
        assert_eq!(under("gone"), (None, vec![]));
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
            for item in [Item::Agent("%1".into()), Item::Only("/w".into()), Item::NewIn("/w".into()), Item::Elsewhere("/w".into()), Item::Project("/w".into()), Item::Search, Item::Koala,
                Item::Label, Item::Hidden("/w".into()), Item::Section { project: "/w".into(), name: label.into() }] {
                for (depth, width) in (0..6).flat_map(|d| (8..60).map(move |w| (d, w))) {
                    let mut row = Row::new(item.clone(), label);
                    (row.depth, row.sub, row.agent, row.glyph) = (depth, depth > 1, Some("codex".into()), Some(sub::State::Working));
                    (row.count, row.open, row.selected) = (Some(12), Some(true), true);
                    row.aside = (depth % 2 == 1).then(|| "orchard · 5h".into());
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
            let tree = rows(koala(), vec![project(vec![t])], NOW, &folds, &ListOptions::default());
            // An unread sub is bold, not at work: nothing running rolls up nothing.
            assert_eq!(tree[5].glyph, (glyph != sub::State::Done).then_some(glyph));
            assert_eq!(tree[5].count, Some(1));
            assert_eq!(tree[6].item, Item::New);
            let mut k = koala();
            k.children.push(sub("check", "agy", glyph));
            folds.set(Item::Koala, false);
            let tree = rows(k, vec![], NOW, &folds, &ListOptions::default());
            assert_eq!(tree[2].glyph, (glyph != sub::State::Done).then_some(glyph));
            assert_eq!(tree[1].glyph, (glyph == sub::State::Waiting).then_some(glyph));
        }
    }

    #[test]
    fn earlier_reveals_in_place_and_every_worktrees_threads_are_in_the_days() {
        let render = |folds: &Folds| {
            let p = project(vec![root("Old", "/mallee", 200_000), root("Recent", "/mallee", 1),
                root("Other", "/topic", 2), root("Older", "/topic", 300_000)]);
            rows(koala(), vec![p], NOW, folds, &ListOptions { by_worktree: false, ..Default::default() })
        };
        let mut folds = Folds::default();
        let tree = render(&folds);
        assert_eq!(&labels(&tree)[5..9], ["Recent", "Other", "Earlier", "New thread"]);
        assert_eq!(tree[7].count, None);
        folds.set(tree[7].item.clone(), true);
        assert_eq!(&labels(&render(&folds))[7..11], ["Earlier", "Old", "Older", "New thread"]);
    }

    #[test]
    fn one_worktree_in_focus_is_all_the_list_but_the_thread_in_hand_and_who_waits() {
        let at = |mut t: Thread, path: &str| { t.at.path = path.into(); t.running = true; t };
        let render = |path: &str, new: bool, hand: &str, by_project: bool| {
            let mut core = root("Build the core", "/quince", 10);
            core.running = true;
            core.children.push(at(sub("types", "codex", sub::State::Working), "/elsewhere"));
            let mut far = root("Ship it", "/mallee", 20);
            far.running = true;
            far.children.push(at(sub("review", "agy", sub::State::Done), "/quince"));
            far.children.push(at(sub("docs", "agy", sub::State::Waiting), "/mallee"));
            let mut threads = vec![core, far, root("Ended there", "/quince", 30), root("Ended here", "/mallee", 40)];
            for t in &mut threads { t.row.selected = t.row.label == hand; }
            let only = Only { key: Key { path: path.into(), ..Default::default() }, name: "quince".into(), place: "factory-core".into(), new };
            let places = wt_machine(vec![wt_entry("main checkout", "/mallee", "main", true, 0, 0), wt_entry("quince", "/quince", "factory-core", false, 0, 0),
                wt_entry("elsewhere", "/elsewhere", "types", false, 0, 0), wt_entry("empty", "/empty", "empty", false, 0, 0)]);
            let mut asks = root("Asks", "/tea", 1);
            asks.row.glyph = Some(sub::State::Waiting);
            let other = Project { path: "/tea".into(), ..project(vec![asks]) };
            rows(koala(), vec![Project { only: Some(only), places, ..project(threads) }, other], NOW, &Folds::default(), &ListOptions { by_project, ..Default::default() })
        };
        // Its threads, ended ones too; a sub there of a thread elsewhere, under its name; no other project, however listed.
        for by_project in [true, false] {
            let tree = render("/quince", false, "", by_project);
            assert_eq!(&labels(&tree)[3..14], ["One worktree", "quince", "", "Build the core", "types", "Ship it › review", "Ended there",
                "New thread in quince", "", "2 waiting elsewhere", "Notes"]);
            assert_eq!(tree[4].subtitle.as_deref(), Some("factory-core"));
            assert!(tree[7].aside.as_deref().is_some_and(|a| a.contains("elsewhere")), "{:?}", tree[7].aside);
            assert_eq!((tree[8].depth, tree[8].sub), (1, false));
            assert_eq!((tree[1].glyph, tree[10].selected), (Some(sub::State::Waiting), false));
        }
        // What is in hand from elsewhere stays in sight, once, and says where it is.
        let tree = render("/quince", false, "Ended here", true);
        assert_eq!(&labels(&tree)[10..16], ["New thread in quince", "", "Open from another worktree", "Ended here", "", "2 waiting elsewhere"]);
        assert_eq!((tree[13].away, tree[13].selected, tree[13].subtitle.as_deref()), (true, true, Some("main checkout")));
        assert!(!render("/quince", false, "Ended there", true).iter().any(|r| r.away));
        // Nothing there yet, its new thread in hand.
        let tree = render("/empty", true, "", true);
        assert_eq!(&labels(&tree)[6..10], ["No threads here yet", "New thread in quince", "", "2 waiting elsewhere"]);
        assert!(tree[7].selected);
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
        let tree = rows(koala(), vec![p], NOW, &Folds::default(), &ListOptions { by_worktree: false, ..Default::default() });
        assert_eq!(&labels(&tree)[5..15], ["Waiting","relay","relay-tests","Busy","relay","relay-tests",
            "Selected","relay","relay-tests","Run"]);
        assert!(tree[13].selected);
    }

    /// A switch of a helper was cut off: both agents are on one thread, and its row stays the helper's.
    #[test]
    fn a_left_over_agent_never_has_the_row_of_the_other_one() {
        let on = |id: &str, parent: &str, task: &str| mux::Pane { id: id.into(), agent: "claude".into(), agent_session: "c1".into(), parent: parent.into(), task: task.into(), ..Default::default() };
        let (helper, left) = (on("%2", "%1", "Write the tests"), on("%3", "", "claude, from a switch that was cut off"));
        let (both, target) = ([left.clone(), helper.clone()], mallee::session::Target::default());
        assert_eq!([&left, &helper].map(|p| beside_its_twin(p, &both, &target)), [true, false]);
        // alone with it, it is the thread's agent
        assert!(!beside_its_twin(&left, std::slice::from_ref(&left), &target));
        assert!(!beside_its_twin(&left, &[left.clone(), mux::Pane { alive: Some(false), ..helper }], &target));
    }

    #[test]
    fn a_conversation_has_one_row_and_an_archived_one_none() {
        let pane = |id: &str, conv: &str, parent: &str, alive: bool| mux::Pane {
            id: id.into(), agent: "claude".into(), conv: conv.into(), parent: parent.into(), alive: Some(alive), ..Default::default()
        };
        let panes = [pane("%1", "peas", "", false), pane("%2", "peas", "", false), pane("%3", "peas", "", true), pane("%4", "", "%1", true),
            pane("%5", "corn", "", true), pane("%6", "", "%5", true), pane("%7", "", "%6", true), pane("%8", "beans", "", false), pane("%9", "", "", false)];
        let mut target = mallee::session::Target::default();
        let archived = ["corn".to_string()];
        let gone = |t: &mallee::session::Target, panes: &[mux::Pane]| {
            let mut gone: Vec<_> = rowless(panes, &archived, t).into_iter().map(|(p, heir)| (p.to_string(), heir.map(str::to_string))).collect();
            gone.sort();
            gone.into_iter().map(|(p, heir)| format!("{p} {}", heir.unwrap_or_default())).collect::<Vec<_>>()
        };
        assert_eq!(gone(&target, &panes), ["%1 %3", "%2 %3", "%5 ", "%6 ", "%7 "]);
        // none runs: the last that did
        assert_eq!(gone(&target, &panes[..2]), ["%1 %2"]);
        // the archived thread in hand keeps its row, and what it started
        (target.pane, target.conversation) = ("%5".into(), "corn".into());
        assert_eq!(gone(&target, &panes[4..]), [""; 0]);
    }

    #[test]
    fn a_thread_whose_agent_just_ended_keeps_its_one_row_in_front() {
        let mut app = crate::sizes::app("sidebar");
        app.sidebar.nested(&["%1"]);
        app.session.conv = Some(mallee::readers::Conversation { agent: "codex", id: "c1".into(), ..Default::default() });
        let epoch = app.session.target().epoch;
        app.session.take(mallee::session::Msg::Ended(epoch, String::new()));
        assert!(app.session.disconnected());
        // its pane as it was read last, living and without its conversation; then read anew
        for (conv, alive) in [("", true), ("c1", false)] {
            (app.sidebar.panes[0].conv, app.sidebar.panes[0].alive) = (conv.into(), Some(alive));
            let rows: Vec<_> = app.left_tree().1.into_iter().flat_map(|p| p.threads).map(|t| (t.id().map(str::to_owned), t.row.selected)).collect();
            assert_eq!(rows, [(Some("c1".to_string()), true)], "{conv:?} {alive}");
        }
        // a terminal of your own, where another thread asks something since: that one has its own row, and says so
        let pane = &mut app.sidebar.panes[0];
        pane.conv.clear();
        (pane.alive, pane.terminal, pane.agent_session, pane.state) = (Some(true), Some(Default::default()), "c2".into(), "asks".into());
        let mut rows: Vec<_> = app.left_tree().1.into_iter().flat_map(|p| p.threads).map(|t| (t.row.item, t.row.selected, t.row.glyph)).collect();
        rows.sort_by_key(|r| !r.1);
        assert!(matches!(&rows[..], [(Item::Thread { id, .. }, true, Some(sub::State::Failed)), (Item::Agent(pane), false, Some(sub::State::Waiting))]
            if id == "c1" && pane == "%1"), "{rows:?}");
    }

    #[test]
    fn the_sidebar_leaves_out_ended_and_archived_agents() {
        let mut app = crate::sizes::app("sidebar");
        app.sidebar.nested(&["%1", "%2", "%3", "%4", "%5"]);
        // %1's conversation goes on in %5; %3 is archived, and %4 started by it
        for (i, conv) in [(0, "peas"), (2, "corn"), (4, "peas")] { app.sidebar.panes[i].conv = conv.into(); }
        for i in [2, 4] { app.sidebar.panes[i].parent.clear(); }
        app.sidebar.panes[0].alive = Some(false);
        app.archived = vec!["corn".into()];
        fn names(threads: &[Thread], deep: usize, out: &mut Vec<String>) {
            // what a thread started, before it
            for t in threads { names(&t.children, deep + 1, out); out.push(format!("{deep} {:?}", t.row.item)); }
        }
        let shown = |app: &App| {
            let mut out = vec![];
            for p in app.left_tree().1 { names(&p.threads, 0, &mut out); }
            out.retain(|l| l.contains("Agent"));
            out
        };
        assert_eq!(shown(&app), [r#"1 Agent("%2")"#, r#"0 Agent("%5")"#]);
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
        let folded = rows(koala(), vec![project(children.clone())], NOW, &folds, &ListOptions::default());
        assert_eq!(folded[4].count, Some(1));
        assert_eq!(folded[4].glyph, Some(sub::State::Waiting));
        assert_eq!(folded[5].item, Item::Notes);
        let tree = rows(koala(), vec![project(children)], NOW, &Folds::default(), &ListOptions::default());
        assert_eq!(&labels(&tree)[5..8], ["Review the relay", "relay-tests", "fix-auth"]);
        assert_eq!(tree[5..8].iter().map(|r| r.depth).collect::<Vec<_>>(), [1,2,3]);
        assert_eq!(tree[7].agent.as_deref(), Some("agy"));
        assert_eq!(tree[7].glyph, Some(sub::State::Waiting));
        assert_eq!(tree[6].item, Item::Agent("%2".into()));
        assert_eq!(tree[6].glyph, Some(sub::State::Working));
    }

    fn wt_machine(trees: Vec<places::Worktree>) -> Vec<places::Machine> {
        vec![places::Machine { worktrees: trees, ..Default::default() }]
    }

    fn wt_entry(name: &str, path: &str, branch: &str, main: bool, added: u64, deleted: u64) -> places::Worktree {
        places::Worktree { label: Some(name.into()), name: name.into(), path: path.into(), branch: branch.into(), main, added, deleted, ..Default::default() }
    }

    fn row_text(line: &Line<'_>) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn each_thread_sub_and_loose_row_is_drawn_exactly_once() {
        let mut p = project(vec![]);
        p.places = wt_machine(vec![
            wt_entry("main checkout", "/mallee", "staging", true, 0, 0),
            wt_entry("perth", "/mallee.perth", "gift-card-balance", false, 412, 36),
            wt_entry("geelong", "/mallee.geelong", "basket-ui", false, 100, 10),
        ]);
        let mut pin = root("pinned-t", "/mallee.perth", 10);
        pin.pinned = true;
        let mut sec = root("sec-t", "/mallee", 20);
        sec.section = Some((0, "Release".into()));
        let mut hid = root("hid-t", "/mallee", 30);
        hid.hidden = true;
        let mut hid_wait = root("hid-wait", "/mallee.perth", 40);
        hid_wait.hidden = true;
        hid_wait.row.glyph = Some(sub::State::Waiting);
        let mut loose = root("loose-t", "", 50);
        loose.at = Key::default();
        let mut parent = root("parent-t", "/mallee.geelong", 5);
        parent.row.glyph = Some(sub::State::Working);
        let mut far_sub = sub("cart-pages", "codex", sub::State::Working);
        far_sub.at.path = "/mallee.perth".into();
        let mut near_sub = sub("cart-check", "agy", sub::State::Done);
        near_sub.at.path = "/mallee.geelong".into();
        parent.children = vec![far_sub, near_sub];
        let old = root("old-t", "/mallee.geelong", 300_000);
        p.threads = vec![pin, sec, hid, hid_wait, loose, parent, old];

        let mut folds = Folds::default();
        folds.set(Item::Hidden("/mallee".into()), true);
        folds.set(Item::Earlier(wt_earlier_key("/mallee", Some(&Key { machine: String::new(), path: "/mallee.geelong".into() }))), true);
        p.wt_folds.insert(Some(Key { machine: String::new(), path: "/mallee".into() }), true);
        let out = rows(koala(), vec![p], NOW, &folds, &ListOptions::default());

        for expected in ["pinned-t", "sec-t", "hid-t", "hid-wait", "loose-t", "parent-t", "cart-pages", "cart-check", "old-t"] {
            let count = out.iter().filter(|r| r.label == expected).count();
            assert_eq!(count, 1, "{expected} drawn {count} times: {:?}", labels(&out));
        }
        // Only the sub in another worktree gets that worktree's name at the right.
        let paging = out.iter().find(|r| r.label == "cart-pages").unwrap();
        let review = out.iter().find(|r| r.label == "cart-check").unwrap();
        assert_eq!(paging.aside.as_deref(), Some("perth"));
        assert_eq!(review.aside.as_deref(), None);
        // Waiting hidden thread came back out of Hidden.
        let hidden_idx = out.iter().position(|r| matches!(r.item, Item::Hidden(_))).unwrap();
        let wait_idx = out.iter().position(|r| r.label == "hid-wait").unwrap();
        assert!(wait_idx < hidden_idx);
    }

    #[test]
    fn a_waiting_thread_in_a_folded_group_shows_on_its_head_and_inbox() {
        let mut p = project(vec![]);
        let key_a = Key { machine: String::new(), path: "/mallee.a".into() };
        p.places = wt_machine(vec![
            wt_entry("main checkout", "/mallee", "main", true, 0, 0),
            wt_entry("newcastle", "/mallee.a", "fix-empty-carts", false, 10, 2),
        ]);
        let mut waiting = root("wait-t", "/mallee.a", 10);
        waiting.row.glyph = Some(sub::State::Waiting);
        let mut done = root("done-t", "/mallee", 20);
        done.row.glyph = Some(sub::State::Done);
        p.threads = vec![waiting, done];
        p.wt_folds.insert(Some(key_a.clone()), false);

        let out = rows(koala(), vec![p], NOW, &Folds::default(), &ListOptions::default());
        assert_eq!(out[1].item, Item::Inbox);
        assert_eq!(out[1].glyph, Some(sub::State::Waiting));
        let head = out.iter().find(|r| r.item == Item::Worktree { project: "/mallee".into(), key: Some(key_a.clone()) }).unwrap();
        assert_eq!(head.open, Some(false));
        assert_eq!(head.head.as_ref().unwrap().waiting, 1);
        assert!(row_text(&head.line(32, false, "")).contains("◆1"));
    }

    #[test]
    fn the_cursor_stays_on_its_thread_when_groups_change_places() {
        let mut app = crate::sizes::app("sidebar");
        app.sidebar.panes.clear();
        app.sidebar.marks.options = ListOptions::default();
        let root = app.checkout().to_string_lossy().into_owned();
        let beta = format!("{root}.beta");
        app.world = Some(crate::PlaceState {
            worktrees: vec![wt_entry("alpha", &root, "alpha", true, 0, 0), wt_entry("beta", &beta, "beta", false, 0, 0)],
            ..Default::default()
        });
        let head = |id: &str, cwd: &str, activity: &'static str, age: i64| {
            let mut h = ConversationHead { id: id.into(), agent: "codex".into(), cwd: cwd.into(), asked: id.into(), activity, ..Default::default() };
            h.conv.active = now() - age;
            h
        };
        app.session.heads = vec![head("c1", &root, "done", 5), head("b-thread", &beta, "done", 10)];
        let open = [&root, &beta].map(|path| (Some(Key { machine: String::new(), path: path.clone() }), true));
        app.sidebar.wt_folds.insert(app.sidebar_root(), open.into());

        let cursor = Item::Thread { id: "b-thread".into(), path: beta.clone() };
        app.left_at = Some(cursor.clone());
        let before = app.left_rows();
        let i_before = before.iter().position(|r| Some(&r.item) == app.left_at.as_ref()).unwrap();

        app.session.heads[1].activity = "busy";
        let after = app.left_rows();
        let i_after = after.iter().position(|r| Some(&r.item) == app.left_at.as_ref()).unwrap();
        assert!(i_after < i_before, "beta moved above alpha when it began working");
        assert_eq!(app.left_at, Some(cursor.clone()));
        assert_eq!(after[i_after].item, cursor);
    }

    #[test]
    fn a_helper_at_its_limit_says_until_when_with_nobody_having_opened_it() {
        let mut app = crate::sizes::app("sidebar");
        app.sidebar.marks.options = ListOptions::default();
        let helper = |state: &str, limit: &str| mux::Pane { id: "%91".into(), agent: "codex".into(), name: "gate".into(), parent: "-".into(), state: state.into(), limit: limit.into(), ..Default::default() };
        for (state, limit, glyph) in [("busy", "", sub::State::Working), ("failed", "limit reached: goes on 16:59", sub::State::Failed)] {
            app.sidebar.panes = vec![helper(state, limit)];
            let row = app.left_rows().into_iter().find(|r| r.item == Item::Agent("%91".into())).expect("its row");
            assert_eq!((row.glyph, row.subtitle.filter(|s| s.starts_with("limit")).unwrap_or_default().as_str()), (Some(glyph), limit));
        }
    }

    #[test]
    fn worktree_heads_fit_24_32_and_48_columns_without_cutting_sums() {
        assert_eq!(strip_user_prefix("ana/fix-empty-carts", "ana"), "fix-empty-carts");
        assert_eq!(strip_user_prefix("other/fix-empty-carts", "ana"), "other/fix-empty-carts");
        let folded = Row {
            open: Some(false),
            depth: 1,
            head: Some(WorktreeHead {
                branch: strip_user_prefix("ana/a-very-long-branch-name", "ana").into(),
                machine: "box".into(),
                waiting: 1,
                working: 2,
                failed: 1,
                done: 3,
                added: 8420,
                deleted: 10275,
                in_hand: false,
                deleted_group: false,
            }),
            ..Row::new(Item::Worktree { project: "/mallee".into(), key: Some(Key { machine: "box".into(), path: "/mallee.x".into() }) }, "newcastle")
        };
        for width in [24, 32, 48] {
            let line = folded.line(width, false, "");
            assert_eq!(line.width(), width, "folded width {width}: {line}");
            let text = row_text(&line);
            for sum in ["◆1", "✕1", "●2", "✓3"] {
                assert!(text.contains(sum), "{sum} cut at {width}: {text:?}");
            }
            if width >= 44 {
                assert!(text.contains("+8420") && text.contains("−10275"), "missing ± at {width}: {text:?}");
            } else {
                assert!(!text.contains("+8420"), "unexpected ± at {width}: {text:?}");
            }
        }
        let open = Row {
            open: Some(true),
            depth: 1,
            head: Some(WorktreeHead { branch: "basket-ui".into(), added: 8420, deleted: 10275, in_hand: true, ..Default::default() }),
            ..Row::new(Item::Worktree { project: "/mallee".into(), key: Some(Key { machine: String::new(), path: "/mallee.m".into() }) }, "geelong")
        };
        for width in [24, 32, 48] {
            assert_eq!(open.line(width, false, "").width(), width);
            assert_eq!(open.line(width, true, "").width(), width);
        }
        assert!(row_text(&open.line(32, false, "")).contains("focus"));
        assert!(row_text(&open.line(48, true, "")).contains("f focus"));
    }

    #[test]
    fn the_thread_in_hands_group_opens_and_has_no_second_line() {
        let mut p = project(vec![]);
        let key_b = Key { machine: String::new(), path: "/mallee.b".into() };
        p.places = wt_machine(vec![
            wt_entry("alpha", "/mallee.a", "alpha", true, 0, 0),
            wt_entry("beta", "/mallee.b", "beta", false, 0, 0),
        ]);
        let mut a = root("a-thread", "/mallee.a", 5);
        a.row.glyph = Some(sub::State::Done);
        let mut b = root("b-thread", "/mallee.b", 20);
        b.row.glyph = Some(sub::State::Done);
        b.row.selected = true;
        b.row.subtitle = Some("beta · this computer".into());
        p.threads = vec![a, b];

        let out = rows(koala(), vec![p], NOW, &Folds::default(), &ListOptions::default());
        let head = out.iter().find(|r| r.item == Item::Worktree { project: "/mallee".into(), key: Some(key_b.clone()) }).unwrap();
        assert_eq!(head.open, Some(true));
        assert!(head.head.as_ref().unwrap().in_hand);
        let sel = out.iter().find(|r| r.label == "b-thread").unwrap();
        assert_eq!(sel.subtitle, None);
    }

    #[test]
    fn a_project_whose_worktrees_are_not_read_yet_draws_no_heading() {
        let mut p = project(vec![root("a-thread", "/mallee.a", 10), root("b-thread", "/mallee.b", 20)]);
        p.places.clear();
        let out = rows(koala(), vec![p], NOW, &Folds::default(), &ListOptions::default());
        assert!(!out.iter().any(|r| matches!(r.item, Item::Worktree { .. })));
        assert_eq!(out.iter().filter(|r| matches!(r.item, Item::Thread { .. })).count(), 2);
    }

    #[test]
    fn two_rows_without_an_id_are_both_drawn() {
        let mut p = project(vec![]);
        p.places = wt_machine(vec![
            wt_entry("alpha", "/mallee.a", "alpha", true, 0, 0),
            wt_entry("beta", "/mallee.b", "beta", false, 0, 0),
        ]);
        let mut first = Thread::new(Row::new(Item::Pane("%1".into()), "first-unnamed"));
        first.at.path = "/mallee.a".into();
        first.active = Some(NOW); // else it is old, and under Earlier
        let mut second = Thread::new(Row::new(Item::Pane("%2".into()), "second-unnamed"));
        second.at.path = "/mallee.b".into();
        second.active = Some(NOW);
        p.threads = vec![first, second];
        p.wt_folds.insert(Some(Key { machine: String::new(), path: "/mallee.a".into() }), true);
        p.wt_folds.insert(Some(Key { machine: String::new(), path: "/mallee.b".into() }), true);
        let out = rows(koala(), vec![p], NOW, &Folds::default(), &ListOptions::default());
        assert_eq!(out.iter().filter(|r| r.label == "first-unnamed").count(), 1);
        assert_eq!(out.iter().filter(|r| r.label == "second-unnamed").count(), 1);
    }

    #[test]
    fn a_row_without_an_id_keeps_its_sub_under_it() {
        let mut p = project(vec![]);
        p.places = wt_machine(vec![
            wt_entry("alpha", "/mallee.a", "alpha", true, 0, 0),
            wt_entry("beta", "/mallee.b", "beta", false, 0, 0),
        ]);
        let mut parent = Thread::new(Row::new(Item::Pane("%1".into()), "parent-unnamed"));
        parent.at.path = "/mallee.a".into();
        let mut child = sub("child-of-unnamed", "codex", sub::State::Working);
        child.at.path = "/mallee.a".into();
        parent.children = vec![child];
        p.threads = vec![parent];
        let out = rows(koala(), vec![p], NOW, &Folds::default(), &ListOptions::default());
        let pi = out.iter().position(|r| r.label == "parent-unnamed").unwrap();
        let ci = out.iter().position(|r| r.label == "child-of-unnamed").unwrap();
        assert_eq!(ci, pi + 1);
        assert_eq!(out[pi].depth, 1);
        assert_eq!(out[ci].depth, 2);
        assert!(out[ci].sub);
    }

    #[test]
    fn a_failed_old_thread_stays_out_of_earlier() {
        let mut p = project(vec![]);
        p.places = wt_machine(vec![
            wt_entry("alpha", "/mallee.a", "alpha", true, 0, 0),
            wt_entry("beta", "/mallee.b", "beta", false, 0, 0),
        ]);
        let mut failed = root("failed-old", "/mallee.a", 400_000);
        failed.row.glyph = Some(sub::State::Failed);
        let old = root("quiet-old", "/mallee.a", 400_000);
        p.threads = vec![failed, old];
        p.wt_folds.insert(Some(Key { machine: String::new(), path: "/mallee.a".into() }), true);
        let out = rows(koala(), vec![p], NOW, &Folds::default(), &ListOptions::default());
        assert_eq!(out.iter().filter(|r| r.label == "failed-old").count(), 1);
        assert_eq!(out.iter().filter(|r| r.label == "quiet-old").count(), 0);
    }
}
