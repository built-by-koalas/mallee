//! One tree of conversations. A checkout is a destination, never a thread's parent.
use crate::{mux, types::ConversationHead};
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
    Job(String),
    Pane(String),
    New,
    Notes,
    Designs,
    Machines,
}

// Declaration order is the priority of a folded row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Glyph { Done, Working, Failed, Waiting }

impl Glyph {
    pub fn from_state(state: &str) -> Option<Self> {
        match state {
            "asks" | "ask" => Some(Self::Waiting),
            "failed" | "ended" => Some(Self::Failed),
            "working" | "busy" | "run" => Some(Self::Working),
            "done" => Some(Self::Done),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub item: Item,
    pub label: String,
    pub depth: usize,
    pub agent: Option<String>,
    pub glyph: Option<Glyph>,
    pub unread: bool,
    pub selected: bool,
    pub subtitle: Option<String>,
    pub open: Option<bool>,
    pub count: Option<usize>,
}

impl Row {
    pub fn new(item: Item, label: impl Into<String>) -> Self {
        Self { item, label: label.into(), depth: 0, agent: None, glyph: None, unread: false,
            selected: false, subtitle: None, open: None, count: None }
    }

    fn urgency(&self) -> Option<Glyph> {
        self.glyph.filter(|g| *g != Glyph::Done).max(self.unread.then_some(Glyph::Working))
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
        let title = if h.asked.is_empty() { &h.said } else { &h.asked };
        let mut row = Row::new(Item::Thread { id: h.id.clone(), path: h.cwd.clone() }, title);
        row.agent = Some(h.agent.clone());
        row.glyph = Some(Glyph::from_state(h.activity).unwrap_or(Glyph::Done));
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
        row.glyph = Glyph::from_state(&pane.state).or(row.glyph).or(Some(Glyph::Done));
        thread.running = true;
        thread
    }

    fn keep(&self) -> bool {
        self.pinned || self.running || self.row.selected
            || matches!(self.row.glyph, Some(Glyph::Waiting | Glyph::Working))
            || self.children.iter().any(Self::keep)
    }

    fn find(&mut self, id: &str) -> Option<&mut Thread> {
        if matches!(&self.row.item, Item::Thread { id: key, .. } if key == id) {
            return Some(self);
        }
        self.children.iter_mut().find_map(|t| t.find(id))
    }

    fn urgency(&self) -> Option<Glyph> {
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
            for child in self.children { child.emit(rows, depth + 1, folds); }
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
    pub fn job(&mut self, thread: Option<&str>, row: Row) {
        if let Some(parent) = thread.and_then(|id| self.threads.iter_mut().find_map(|t| t.find(id))) {
            parent.children.push(Thread::new(row));
        } else {
            self.extra.push(row);
        }
    }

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

pub fn rows(koala: Thread, projects: Vec<Project>, here: &str, now: i64, folds: &Folds) -> Vec<Row> {
    let mut inbox = Row::new(Item::Inbox, "Inbox");
    if koala.urgency() == Some(Glyph::Waiting)
        || projects.iter().flat_map(|p| &p.threads).any(|t| t.urgency() == Some(Glyph::Waiting))
    {
        inbox.glyph = Some(Glyph::Waiting);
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

    fn sub(name: &str, agent: &str, glyph: Glyph) -> Thread {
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
        let mut child = sub("relay-tests", "codex", Glyph::Working);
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
    fn folds_roll_up_descendants_in_priority_order() {
        for (glyph, expected) in [(Glyph::Waiting, Glyph::Waiting), (Glyph::Failed, Glyph::Failed),
            (Glyph::Working, Glyph::Working), (Glyph::Done, Glyph::Working)] {
            let mut t = root("Save", "/mallee", 1);
            let mut a = sub("review-50", "claude", Glyph::Done);
            a.row.unread = true;
            a.children.push(sub("check-paths", "agy", glyph));
            if glyph == Glyph::Waiting { a.children.push(sub("check-diff", "pi", Glyph::Failed)); }
            t.children.push(a);
            let mut folds = Folds::default();
            folds.set(t.row.item.clone(), false);
            let tree = rows(koala(), vec![project(vec![t])], "/mallee", NOW, &folds);
            assert_eq!(tree[5].glyph, Some(expected));
            assert_eq!(tree[5].count, Some(1));
            assert_eq!(tree[6].item, Item::New);
            let mut k = koala();
            k.children.push(sub("check", "agy", glyph));
            folds.set(Item::Koala, false);
            let tree = rows(k, vec![], "/mallee", NOW, &folds);
            assert_eq!(tree[2].glyph, (glyph != Glyph::Done).then_some(glyph));
            assert_eq!(tree[1].glyph, (glyph == Glyph::Waiting).then_some(glyph));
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
        for (name, state) in [("Waiting", Glyph::Waiting), ("Busy", Glyph::Working), ("Selected", Glyph::Done)] {
            let mut t = root(name, "/topic", 500_000);
            let mut a = sub("relay", "codex", Glyph::Done);
            let mut b = sub("relay-tests", "claude", state);
            b.row.selected = state == Glyph::Done;
            a.children.push(b);
            t.children.push(a);
            work.push(t);
        }
        let mut running = root("Run", "/mallee", 500_000);
        running.running = true;
        work.push(running);
        let mut p = project(work);
        p.job(Some("Run"), Row::new(Item::Job("j1".into()), "server"));
        let tree = rows(koala(), vec![p], "/mallee", NOW, &Folds::default());
        assert_eq!(&labels(&tree)[5..16], ["Waiting","relay","relay-tests","Busy","relay","relay-tests",
            "Selected","relay","relay-tests","Run","server"]);
        assert!(tree[13].selected);
        assert_eq!(tree[15].depth, 2);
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
            ("%3", Some("%2"), sub("fix-auth", "agy", Glyph::Waiting)),
            ("%1", None, root("Review the relay", "/mallee", 5)),
        ]);
        let mut folds = Folds::default();
        folds.set(Item::Project("/mallee".into()), false);
        let folded = rows(koala(), vec![project(children.clone())], "/mallee", NOW, &folds);
        assert_eq!(folded[4].count, Some(1));
        assert_eq!(folded[4].glyph, Some(Glyph::Waiting));
        assert_eq!(folded[5].item, Item::Notes);
        let tree = rows(koala(), vec![project(children)], "/mallee", NOW, &Folds::default());
        assert_eq!(&labels(&tree)[5..8], ["Review the relay", "relay-tests", "fix-auth"]);
        assert_eq!(tree[5..8].iter().map(|r| r.depth).collect::<Vec<_>>(), [1,2,3]);
        assert_eq!(tree[7].agent.as_deref(), Some("agy"));
        assert_eq!(tree[7].glyph, Some(Glyph::Waiting));
        assert_eq!(tree[6].item, Item::Agent("%2".into()));
        assert_eq!(tree[6].glyph, Some(Glyph::Working));
    }
}
