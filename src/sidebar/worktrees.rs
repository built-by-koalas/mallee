//! One worktree of a project at a time: the picker (`w`), and what picking one leaves of the project's list.
//! A filter of this window's, never kept; the Inbox, the marks on folded rows and notifications don't know it.

use super::*;
use mallee::places::{Machine, Worktree};
use mallee::worktrees::{self, Agent, Entry, Key};

/// The worktree a project's list is narrowed to, as its row says it.
pub struct Only {
    pub key: Key,
    pub name: String,
    /// Its branch and machine.
    pub place: String,
}

/// Its own among all rows' agents, whatever the machine.
pub(super) fn id(item: &Item) -> String {
    match item {
        Item::Thread { id, .. } | Item::Agent(id) | Item::Run(id) => id.clone(),
        Item::Remote { target, pane } => format!("{pane} {target}"),
        _ => String::new(),
    }
}

/// A worktree's name without the project's in front, which is said over it: mallee.arusha is arusha.
fn short<'a>(name: &'a str, project: &str) -> &'a str {
    let repo = project.rsplit('/').next().unwrap_or(project);
    name.strip_prefix(repo).and_then(|n| n.strip_prefix('.')).unwrap_or(name)
}

pub(super) fn agents(threads: &[Thread]) -> Vec<Agent> {
    fn add(t: &Thread, parent: Option<&str>, all: &mut Vec<Agent>) {
        let own = id(&t.row.item);
        // Empty ids get their pre-order index so siblings don't collide and subs stay under their parent.
        let id = if own.is_empty() { format!("\0{}", all.len()) } else { own };
        all.push(Agent {
            id: id.clone(), parent: parent.map(Into::into), agent: t.row.agent.clone().unwrap_or_default(),
            at: (!t.at.path.is_empty()).then(|| t.at.clone()), state: t.row.glyph.unwrap_or(sub::State::Idle), live: t.running,
            active: t.active, pinned: t.pinned, section: t.section.clone(), hidden: t.hidden, ..Default::default()
        });
        for child in &t.children { add(child, Some(&id), all); }
    }
    let mut all = vec![];
    for t in threads { add(t, None, &mut all); }
    all
}

impl Thread {
    /// Itself where it is shown, with all it started; else those of its subs that are, each under its parent's name.
    fn narrowed(mut self, shown: &HashSet<&str>, parent: Option<&str>) -> Vec<Thread> {
        if shown.contains(id(&self.row.item).as_str()) {
            if let Some(parent) = parent { self.row.label = format!("{parent} › {}", self.row.label); }
            return vec![self];
        }
        let (name, active) = (self.row.label, self.active);
        // On its own row it needs a time to be placed by: its parent's, if it has none.
        self.children.into_iter().map(|t| Thread { active: t.active.or(active), ..t }).flat_map(|t| t.narrowed(shown, Some(&name))).collect()
    }
}

impl Project {
    /// Narrowed to its worktree, if one is picked: that one's row, its threads, New thread there, and how many
    /// agents the other worktrees have.
    pub(super) fn narrow(&mut self) {
        let Some(only) = self.only.take() else { return };
        let agents = agents(&self.threads);
        let shown = worktrees::shown(&only.key, &agents);
        let ids = shown.agents.iter().map(|(a, _)| a.id.as_str()).collect();
        self.threads = std::mem::take(&mut self.threads).into_iter().flat_map(|t| t.narrowed(&ids, None)).collect();
        let row = |item, label: String| Row { depth: 1, ..Row::new(item, label) };
        self.tail = vec![row(Item::NewIn(self.path.clone()), format!("New thread in {}", only.name))];
        if shown.left_out > 0 {
            self.tail.extend([row(Item::Label, String::new()), row(Item::Elsewhere(self.path.clone()), format!("{} in other worktrees", shown.left_out))]);
        }
        self.head = vec![Row { subtitle: Some(only.place), ..row(Item::Only(self.path.clone()), only.name) }];
        if self.threads.is_empty() { self.head.push(row(Item::Label, "No threads here yet".into())); }
        self.extra.clear();
    }
}

/// Where the picker's cursor is: by what it is on, as the list moves under it while agents work.
#[derive(Clone, Debug, PartialEq)]
enum On {
    All,
    Tree(Key),
    More,
    New,
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Open,
    Rename,
    Stack,
    Delete,
}

/// The picker, open beside the sidebar.
pub(crate) struct Pick {
    project: String,
    typed: String,
    on: On,
    /// The worktrees without agents too, every one.
    all: bool,
    /// A worktree's own menu: its cursor, and the name being typed.
    menu: Option<(Key, usize, Option<String>)>,
}

/// The picker's rows, and how many agents the project has.
struct Listing {
    rows: Vec<(On, Option<Entry>)>,
    agents: usize,
    more: usize,
}

impl App {
    /// The project a row belongs to: the one over it, else the one in hand.
    pub(super) fn project_at(&self, rows: &[Row], item: Option<&Item>) -> String {
        match item {
            Some(Item::Project(path) | Item::Only(path) | Item::NewIn(path) | Item::Elsewhere(path)
                | Item::Worktree { project: path, .. } | Item::MoreWorktrees(path)) => return path.clone(),
            _ => {}
        }
        let at = rows.iter().position(|r| Some(&r.item) == item && r.depth > 0);
        at.and_then(|at| rows[..at].iter().rev().find_map(|r| match &r.item { Item::Project(path) => Some(path.clone()), _ => None }))
            .unwrap_or_else(|| self.sidebar_root())
    }

    fn project_in_hand(&self) -> String {
        self.project_at(&self.left_rows(), self.left_at.as_ref())
    }

    /// A project's worktrees, machine by machine, as last read.
    pub(super) fn places_of(&self, projects: &[Project], path: &str) -> Vec<Machine> {
        let world = self.world.as_ref();
        let here = if path == self.sidebar_root() { world.map(|w| &w.worktrees) } else { self.sidebar.trees.get(path) };
        let mut places = vec![Machine { worktrees: here.cloned().unwrap_or_default(), ..Default::default() }];
        for m in world.iter().flat_map(|w| &w.standing.machines).filter(|m| m.name != mallee_machines::LOCAL) {
            let mine = |w: &&Worktree| remote_home(projects, &w.path).is_some_and(|i| projects[i].path == path);
            places.push(Machine { worktrees: m.worktrees.iter().filter(mine).cloned().collect(), ..m.clone() });
        }
        places
    }

    pub(super) fn tree(places: &[Machine], key: &Key) -> Option<Worktree> {
        fn norm(s: &str) -> &str { if s == mallee_machines::LOCAL { "" } else { s } }
        fn path(p: &str) -> &str { if p.len() > 1 { p.trim_end_matches('/') } else { p } }
        places.iter().find(|m| norm(&m.name) == norm(&key.machine))?
            .worktrees.iter().find(|w| path(&w.path) == path(&key.path)).cloned()
    }

    /// What `project` is narrowed to, named as its worktree is now.
    pub(super) fn only(&self, projects: &[Project], project: &str) -> Option<Only> {
        let key = self.sidebar.only.get(project)?.clone();
        let tree = Self::tree(&self.places_of(projects, project), &key).unwrap_or_default();
        let name = tree.label.or((!tree.name.is_empty()).then_some(tree.name)).unwrap_or_else(|| key.path.rsplit('/').next().unwrap_or_default().into());
        let name = short(&name, project).to_owned();
        let host = places::host_label(&key.machine);
        let place = if tree.branch.is_empty() { host } else { format!("{} · {host}", tree.branch) };
        Some(Only { key, name, place })
    }

    /// Which worktree each agent runs in, worked out once a reading: it looks folders up on disk.
    fn locate(&mut self) {
        self.sidebar.at.clear();
        let (_, projects) = self.left_tree();
        let mut found = HashMap::new();
        for p in &projects {
            if !self.sidebar.marks.options.grouped_by_worktree() && !self.sidebar.only.contains_key(&p.path) && self.sidebar.pick.as_ref().is_none_or(|pick| pick.project != p.path) { continue; }
            let places = self.places_of(&projects, &p.path);
            for at in agents(&p.threads).into_iter().filter_map(|a| a.at) {
                found.entry(at).or_insert_with_key(|at| Key::of(&at.machine, &at.path, &places));
            }
        }
        self.sidebar.at = found;
    }

    /// The panes, the worktrees or the machines were read again.
    pub(crate) fn places_read(&mut self) {
        let root = self.sidebar_root();
        // Opened before the first reading, it took this checkout for the project.
        let here = self.checkout().to_string_lossy().into_owned();
        if let Some(pick) = self.sidebar.pick.as_mut().filter(|pick| pick.project == here) { pick.project = root.clone(); }
        let gone = |key: &Key| key.machine.is_empty() && self.world.as_ref().is_some_and(|w| w.here(&key.path).is_none());
        if self.sidebar.only.get(&root).is_some_and(gone) { self.sidebar.only.remove(&root); }
        if self.sidebar.marks.options.grouped_by_worktree() || !self.sidebar.only.is_empty() || self.sidebar.pick.is_some() { self.locate(); }
    }

    /// Another project's worktrees, read beside the keys.
    pub(super) fn read_trees(&mut self, project: &str) {
        if project == self.sidebar_root() {
            let _ = self.refresh_projects.send(());
            return;
        }
        let ((tx, rx), path) = (mpsc::channel(), project.to_owned());
        std::thread::spawn(move || tx.send((path.clone(), mallee::alone::worktrees(&path))));
        self.sidebar.reading_trees = Some(rx);
    }

    pub(super) fn take_trees(&mut self) {
        match self.sidebar.reading_trees.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok((path, trees))) => {
                self.sidebar.trees.insert(path, trees);
                self.sidebar.reading_trees = None;
                self.places_read();
                self.session.dirty = true;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => self.sidebar.reading_trees = None,
            _ => {}
        }
    }

    /// The project's list narrowed to a worktree, or whole again.
    pub(super) fn show_only(&mut self, project: String, key: Option<Key>) {
        self.sidebar.folds.set(Item::Project(project.clone()), true);
        if self.left_at.is_some() {
            self.left_at = Some(if key.is_some() { Item::Only(project.clone()) } else { Item::Project(project.clone()) });
        }
        match key {
            Some(key) => { self.sidebar.only.insert(project, key); }
            None => { self.sidebar.only.remove(&project); }
        }
        self.locate();
        self.session.dirty = true;
    }

    /// × on its row.
    pub(crate) fn show_all(&mut self, i: usize) {
        if let Some(Item::Only(project)) = self.sidebar_row(i) { self.show_only(project, None); }
    }

    /// `f`: the worktree of the row in hand alone, or all of them again.
    pub(crate) fn focus_tree(&mut self) {
        if self.left_at.is_none() { self.focus_left(); }
        let project = self.project_in_hand();
        if self.sidebar.only.contains_key(&project) { return self.show_only(project, None); }
        let (_, mut projects) = self.left_tree();
        let places = self.places_of(&projects, &project);
        let row = self.left_at.as_ref().map(id).filter(|id| !id.is_empty());
        let thread = row.and_then(|row| projects.iter_mut().flat_map(|p| agents(&p.threads)).find(|a| a.id == row)).and_then(|a| a.at);
        let at = thread.unwrap_or_else(|| Key {
            path: self.sidebar_checkout().unwrap_or_else(|| self.checkout().to_string_lossy().into_owned()), ..Default::default()
        });
        let key = Key::of(&at.machine, &at.path, &places);
        if Self::tree(&places, &key).is_some() { self.show_only(project, Some(key)); } else { self.open_picker(Some(project)); }
    }

    /// `w`: which one worktree of a project to show, the project in hand if none is said.
    pub(crate) fn open_picker(&mut self, project: Option<String>) {
        if self.left_at.is_none() { self.focus_left(); }
        let project = project.unwrap_or_else(|| self.project_in_hand());
        let on = self.sidebar.only.get(&project).map_or(On::All, |key| On::Tree(key.clone()));
        self.read_trees(&project);
        let _ = self.refresh_machines.try_send(());
        self.sidebar.menu = None;
        self.sidebar.pick = Some(Pick { project, typed: String::new(), on, all: false, menu: None });
        self.locate();
        self.session.dirty = true;
    }

    fn listing(&self, pick: &Pick) -> Listing {
        let (_, projects) = self.left_tree();
        let agents = projects.iter().find(|p| p.path == pick.project).map(|p| agents(&p.threads)).unwrap_or_default();
        let mut all = worktrees::entries(&self.places_of(&projects, &pick.project), &agents);
        for e in &mut all { e.name = short(&e.name, &pick.project).to_owned(); }
        let typed = !pick.typed.trim().is_empty();
        let (busy, mut idle): (Vec<_>, Vec<_>) = all.into_iter().filter(|e| !typed || worktrees::matches(e, &pick.typed)).partition(|e| !e.agents.is_empty());
        // Two of those without agents, then how many more; one more is as short as saying so.
        let more = if pick.all || typed || idle.len() <= 3 { 0 } else { idle.len() - 2 };
        idle.truncate(idle.len() - more);
        let mut rows = vec![];
        if !typed { rows.push((On::All, None)); }
        rows.extend(busy.into_iter().chain(idle).map(|e| (On::Tree(e.key.clone()), Some(e))));
        if more > 0 { rows.push((On::More, None)); }
        rows.push((On::New, None));
        Listing { rows, agents: agents.iter().filter(|a| a.live).count(), more }
    }

    fn acts(&self, pick: &Pick, key: &Key) -> Vec<(char, &'static str, Act)> {
        let mut acts = vec![('o', "Open", Act::Open)];
        if !key.machine.is_empty() { return acts; }
        acts.push(('r', "Rename…", Act::Rename));
        // Its page is about the checkout in hand.
        if self.checkout() == std::path::Path::new(&key.path) { acts.push(('s', "Stack", Act::Stack)); }
        let main = self.world.as_ref().and_then(|w| w.here(&key.path)).is_none_or(|w| w.main);
        if pick.project == self.sidebar_root() && !main { acts.push(('d', "Delete…", Act::Delete)); }
        acts
    }

    /// Keys while the picker is open: letters are what is looked for.
    pub(super) fn pick_key(&mut self, key: KeyEvent) {
        let Some(mut pick) = self.sidebar.pick.take() else { return };
        self.session.dirty = true;
        let plain = (key.modifiers - KeyModifiers::SHIFT).is_empty();
        let step = |at: usize, len: usize| match key.code {
            KeyCode::Down => (at + 1).min(len.saturating_sub(1)),
            KeyCode::Up => at.saturating_sub(1),
            _ => at,
        };
        if let Some((tree, at, name)) = pick.menu.as_mut() {
            if let Some(name) = name {
                match key.code {
                    KeyCode::Char(c) if plain => name.push(c),
                    KeyCode::Backspace => { name.pop(); }
                    KeyCode::Esc => pick.menu = None,
                    KeyCode::Enter => {
                        let (path, name) = (tree.path.clone(), name.trim().to_owned());
                        pick.menu = None;
                        self.rename_tree(&pick.project, &path, &name);
                    }
                    _ => {}
                }
                self.sidebar.pick = Some(pick);
                return;
            }
            let (tree, at) = (tree.clone(), *at);
            let acts = self.acts(&pick, &tree);
            let act = match key.code {
                KeyCode::Enter => acts.get(at),
                KeyCode::Char(c) if plain => acts.iter().find(|(k, ..)| *k == c),
                _ => None,
            }.map(|(.., act)| *act);
            if let Some(act) = act { return self.tree_do(pick, tree, act); }
            pick.menu = if matches!(key.code, KeyCode::Esc | KeyCode::Left | KeyCode::Char('.')) { None } else { Some((tree, step(at, acts.len()), None)) };
            self.sidebar.pick = Some(pick);
            return;
        }
        let rows = self.listing(&pick).rows;
        let at = rows.iter().position(|(on, _)| *on == pick.on).unwrap_or(0);
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Up | KeyCode::Down => pick.on = rows[step(at, rows.len())].0.clone(),
            KeyCode::Enter => return self.pick_do(pick, rows[at].0.clone()),
            KeyCode::Char('.') if plain => if let On::Tree(key) = &rows[at].0 { pick.menu = Some((key.clone(), 0, None)); }
            KeyCode::Char(_) | KeyCode::Backspace if plain => {
                if let KeyCode::Char(c) = key.code { pick.typed.push(c); } else { pick.typed.pop(); }
                // The first it finds is in hand.
                pick.on = self.listing(&pick).rows[0].0.clone();
            }
            _ => {}
        }
        self.sidebar.pick = Some(pick);
    }

    pub(super) fn click_pick(&mut self, menu: bool, i: usize) {
        let Some(pick) = self.sidebar.pick.take() else { return };
        self.session.dirty = true;
        match &pick.menu {
            Some((tree, _, None)) if menu => {
                let tree = tree.clone();
                if let Some((.., act)) = self.acts(&pick, &tree).get(i).copied() { return self.tree_do(pick, tree, act); }
            }
            None if !menu => if let Some((on, _)) = self.listing(&pick).rows.into_iter().nth(i) { return self.pick_do(pick, on); }
            _ => {}
        }
        // Over its own menu, a click on the list only puts that away.
        self.sidebar.pick = Some(Pick { menu: None, ..pick });
    }

    fn pick_do(&mut self, pick: Pick, on: On) {
        match on {
            On::All => self.show_only(pick.project, None),
            On::Tree(key) => self.show_only(pick.project, Some(key)),
            On::More => self.sidebar.pick = Some(Pick { all: true, on: On::All, ..pick }),
            On::New => {
                self.left_at = Some(Item::Project(pick.project));
                self.open_new_wt();
            }
        }
    }

    fn tree_do(&mut self, pick: Pick, tree: Key, act: Act) {
        let (_, projects) = self.left_tree();
        let Some(w) = Self::tree(&self.places_of(&projects, &pick.project), &tree) else { return self.session.note = "it is gone".into() };
        match act {
            Act::Open => {
                self.left_at = None;
                if tree.machine.is_empty() { self.switch_checkout(tree.path.into()); } else { self.go_there(&format!("{}@{}", w.name, tree.machine)); }
            }
            Act::Rename => self.sidebar.pick = Some(Pick { menu: Some((tree, 0, Some(w.label.unwrap_or(w.name)))), ..pick }),
            Act::Stack => self.open_stack(),
            // The page asks, and refuses one with work in it.
            Act::Delete => self.pending_projects = Some(projects::Start::Remove(w.name)),
        }
    }

    /// Its display name; none typed gives the folder's back.
    pub(super) fn rename_tree(&mut self, project: &str, path: &str, name: &str) {
        let exe = mallee::executable().unwrap_or_else(|_| "mallee".into());
        let done = Command::new(exe).current_dir(path).args(["worktree", "rename", if name.is_empty() { "--clear" } else { name }]).output();
        self.session.note = match done {
            Ok(out) => String::from_utf8_lossy(if out.status.success() { &out.stdout } else { &out.stderr }).trim().into(),
            Err(e) => e.to_string(),
        };
        self.read_trees(project);
    }

    /// New thread in the worktree a project is narrowed to, on its machine.
    pub(super) fn new_thread_in(&mut self, project: &str) {
        let Some(key) = self.sidebar.only.get(project).cloned() else { return };
        if key.machine.is_empty() { return self.new_thread(key.path); }
        let (_, projects) = self.left_tree();
        if let Some(w) = Self::tree(&self.places_of(&projects, project), &key) { self.go_there(&format!("{}@{}", w.name, key.machine)); }
    }
}

/// The picker beside the sidebar, its first row level with `y`.
pub(super) fn draw_pick(app: &App, frame: &mut Frame, side: (u16, bool), y: u16) {
    let Some(pick) = &app.sidebar.pick else { return };
    let area = frame.area();
    let grey = Style::new().fg(Color::Indexed(245));
    let (edge, rightwards) = side;
    let beside = if rightwards { area.width.saturating_sub(edge) } else { edge };
    // Beside the sidebar where there is room to read it, else over it.
    let w = 66.min(if beside >= 40 { beside } else { area.width });
    let left = if rightwards { edge.min(area.width - w) } else { edge.saturating_sub(w) };
    let inner = w.saturating_sub(2) as usize;
    let list = app.listing(pick);
    let at = list.rows.iter().position(|(on, _)| *on == pick.on).unwrap_or(0);

    // Its columns: ✓, name, branch, machine, each agent's logo and state.
    let roomy = inner >= 60;
    let host = if roomy { places::host_label("").chars().count().max(11) } else { 8 };
    let agents_w = if roomy { 20 } else { 9 };
    let words = inner.saturating_sub(3 + 1 + 1 + host + 1 + agents_w + 1);
    // Names whole, as far as the branches leave room: those get half of it at most.
    let longest = |of: fn(&Entry) -> &str| list.rows.iter().filter_map(|(_, e)| e.as_ref()).map(|e| Span::raw(of(e)).width()).max().unwrap_or(0);
    let name_w = longest(|e| &e.name).min(words - longest(|e| &e.branch).min(words / 2));
    let branch_w = words.saturating_sub(name_w);
    let current = app.sidebar.only.get(&pick.project);
    let check = |on: bool| Span::styled(if on { " ✓ " } else { "   " }, home_key());
    let tree = |e: &Entry| {
        let mut l = Line::from(vec![
            check(current == Some(&e.key)),
            Span::styled(sidebar_field(&e.name, name_w), if e.agents.is_empty() { HOME_TEXT } else { HOME_TEXT.bold() }), Span::raw(" "),
            Span::styled(sidebar_field(&view::middle(&e.branch, branch_w), branch_w), grey), Span::raw(" "),
            Span::styled(sidebar_field(&places::host_label(&e.key.machine), host), grey), Span::raw(" "),
        ]);
        if e.unreachable { l.push_span(Span::styled("no answer", grey)); return l; }
        let fit = (agents_w + 2) / 5;
        let shown = if e.agents.len() > fit { fit - 1 } else { e.agents.len() };
        for (agent, state) in &e.agents[..shown] {
            let logo = view::agent_mark(agent);
            let gap = " ".repeat(2usize.saturating_sub(logo.width()));
            l.extend([logo, Span::raw(gap), state_mark(*state), Span::raw("  ")]);
        }
        if e.agents.len() > shown { l.push_span(Span::styled(format!("+{}", e.agents.len() - shown), grey)); }
        l
    };
    let rule = || Line::styled("─".repeat(inner), grey);
    let project = pick.project.rsplit('/').next().unwrap_or(&pick.project);
    let search = if pick.typed.is_empty() { Span::styled("type to find a worktree or branch", grey) } else { Span::styled(format!("{}▏", pick.typed), HOME_TEXT) };
    let head = vec![
        Line::from(vec![Span::styled(" Show one worktree", HOME_TEXT.bold()), Span::styled(format!("   {project}"), grey)]),
        Line::from(vec![Span::styled(" ⌕ ", grey), search]),
        rule(),
    ];
    let mut body: Vec<(Option<usize>, Line)> = vec![];
    let mut idle = false;
    for (i, (on, entry)) in list.rows.iter().enumerate() {
        if let Some(e) = entry && e.agents.is_empty() && !idle {
            idle = true;
            if !body.is_empty() { body.push((None, rule())); }
            body.push((None, Line::styled("   No agents", grey)));
        }
        let line = match (on, entry) {
            (_, Some(e)) => tree(e),
            (On::All, _) => {
                let count = format!("{} agent{}", list.agents, if list.agents == 1 { "" } else { "s" });
                let words = sidebar_field("All worktrees", inner.saturating_sub(3 + agents_w + 1));
                Line::from(vec![check(current.is_none()), Span::styled(words, HOME_TEXT), Span::styled(count, grey)])
            }
            (On::More, _) => Line::styled(format!("   {} more  ›", list.more), grey),
            _ => continue,
        };
        body.push((Some(i), line));
    }
    if !list.rows.iter().any(|(_, e)| e.is_some()) {
        let said = if !pick.typed.trim().is_empty() { "No worktree has that in its name, branch or machine" }
            else if app.sidebar.reading_trees.is_some() || app.world.is_none() { "Reading the worktrees…" } else { "Not a Git repository: it has no worktrees" };
        body.push((None, Line::styled(format!("   {said}"), grey)));
    }
    let hint = |key: &'static str, does: &'static str| [Span::styled(format!(" {key}"), home_key()), Span::styled(format!(" {does} "), grey)];
    let more = if roomy { "open, rename, stack, delete" } else { "more" };
    let mut foot = vec![
        (None, rule()), (Some(list.rows.len() - 1), Line::styled("   + New worktree…", grey)),
        (None, Line::from([hint("⏎", "show"), hint(".", more), hint("esc", "close")].concat())),
    ];
    let mut head: Vec<_> = head.into_iter().map(|l| (None, l)).collect();
    let h = ((head.len() + body.len() + foot.len()) as u16 + 2).min(area.height);
    let room = h.saturating_sub(2) as usize;
    // Too short to keep them in place: they scroll with the rest.
    if room < 9 { head.append(&mut body); head.append(&mut foot); body = std::mem::take(&mut head); }
    let rows = room - head.len() - foot.len();
    // Not among them it is on the foot's own row, under the last of them.
    let cursor = body.iter().position(|(i, _)| *i == Some(at)).map_or(body.len(), |i| i + 1);
    body.drain(..cursor.saturating_sub(rows).min(body.len()));
    body.truncate(rows);
    let rect = Rect { x: left, y: y.min(area.height - h), width: w, height: h };
    boxed(app, frame, rect);
    let mut open = rect.y + 1;
    for (line_at, (i, line)) in head.into_iter().chain(body).chain(foot).enumerate() {
        let ly = rect.y + 1 + line_at as u16;
        let here = i == Some(at);
        if here {
            open = ly + 1;
            frame.buffer_mut().set_style(Rect { x: left + 1, y: ly, width: inner as u16, height: 1 }, Style::new().bg(view::HOME_SELECTED));
        }
        put(frame, left + 1, ly, inner as u16, line);
        if let Some(i) = i { hit(app, left + 1, ly, inner as u16, 1, Hit::SideMenu(false, i)); }
    }
    let Some((key, at, name)) = &pick.menu else { return };
    let lines: Vec<Line> = match name {
        Some(name) => vec![Line::from(vec![Span::styled(" Name: ", grey), Span::styled(format!("{name}▏"), HOME_TEXT), Span::styled("  ⏎ keep · esc ", grey)])],
        None => app.acts(pick, key).into_iter().enumerate().map(|(i, (key, does, act))| {
            let style = if act == Act::Delete { Style::new().fg(Color::Red) } else { HOME_TEXT };
            let l = Line::from(vec![Span::styled(format!(" {}", sidebar_field(does, 12)), style), Span::styled(format!("{key} "), grey)]);
            if i == *at { l.style(Style::new().bg(view::HOME_SELECTED)) } else { l }
        }).collect(),
    };
    let w = (lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 2).min(area.width);
    let h = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect { x: (left + 4).min(area.width - w), y: open.min(area.height - h), width: w, height: h };
    boxed(app, frame, rect);
    for (i, line) in lines.into_iter().enumerate().take(h.saturating_sub(2) as usize) {
        let ly = rect.y + 1 + i as u16;
        put(frame, rect.x + 1, ly, w.saturating_sub(2), line);
        if name.is_none() { hit(app, rect.x + 1, ly, w.saturating_sub(2), 1, Hit::SideMenu(true, i)); }
    }
}
