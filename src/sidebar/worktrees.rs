//! Focus: one worktree at a time (`f`, or picked with `w`), its threads alone in the sidebar. It goes to that worktree;
//! what is in hand stays whole wherever it is from. The mallee tabs of one session of mallee's own host share it, for
//! they are one window; anywhere else it is this process's. The Inbox and notifications don't know it.

use super::*;
use mallee::places::{Machine, Worktree};
use mallee::worktrees::{self, Agent, Entry, Key};

/// The worktree in focus, as its row says it.
pub struct Only {
    pub key: Key,
    pub name: String,
    /// Its branch, and its machine where that is another.
    pub place: String,
    /// The page in hand is a new thread's there.
    pub new: bool,
}

/// The focus as mallee's host keeps it: in letters no tmux changes as it prints them. "-" shows all.
fn written(focus: Option<&(String, Key)>) -> String {
    focus.map_or("-".into(), |(project, k)| serde_json::json!([project, k.machine, k.path]).to_string().bytes().map(|b| format!("{b:02x}")).collect())
}

fn read(said: &str) -> Option<(String, Key)> {
    let bytes: Option<Vec<u8>> = said.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
    let (project, machine, path) = serde_json::from_slice(&bytes?).ok()?;
    Some((project, Key { machine, path }))
}

/// tmux on mallee's own host, about this session: never the person's server. None without one.
fn on_host(args: &[&str]) -> Option<String> {
    let (socket, pane) = (crate::own_host()?, std::env::var("TMUX_PANE").ok()?);
    let out = Command::new("tmux").args(["-S", &socket, args[0], "-t", &pane]).args(&args[1..]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// What this session is focused on, as `written`; "" where none of its tabs has said.
pub(super) fn host_focus() -> Option<String> {
    on_host(&["display-message", "-p", "#{@mallee_focus}"])
}

/// Its own among all rows' agents, whatever the machine.
pub(crate) fn id(item: &Item) -> String {
    match item {
        Item::Thread { id, .. } | Item::Agent(id) | Item::Run(id) => id.clone(),
        Item::Remote { target, pane } => format!("{pane} {target}"),
        _ => String::new(),
    }
}

/// A worktree's name without the project's in front, which is said over it: shop.pear is pear.
fn short<'a>(name: &'a str, project: &str) -> &'a str {
    let repo = project.rsplit('/').next().unwrap_or(project);
    name.strip_prefix(repo).and_then(|n| n.strip_prefix('.')).unwrap_or(name)
}

pub(crate) fn agents(threads: &[Thread]) -> Vec<Agent> {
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

/// The thread in hand, wherever it hangs.
fn in_hand(threads: &[Thread]) -> Option<&Thread> {
    threads.iter().find_map(|t| if t.row.selected { Some(t) } else { in_hand(&t.children) })
}

/// The list in focus, of `projects[i]`'s worktree: its row, its threads, New thread there, the thread in hand where that
/// is from elsewhere, and how many wait out of sight.
pub(super) fn focused(mut projects: Vec<Project>, i: usize, only: Only, now: i64, folds: &Folds) -> Vec<Row> {
    let row = |item, label: String| Row { depth: 1, ..Row::new(item, label) };
    let gap = || row(Item::Label, String::new());
    let all: Vec<_> = projects.iter().map(|p| agents(&p.threads)).collect();
    let ids: HashSet<&str> = worktrees::shown(&only.key, &all[i]).agents.into_iter().map(|(a, _)| a.id.as_str()).collect();
    let hand = projects.iter().find_map(|p| in_hand(&p.threads).map(|t| (p, t, id(&t.row.item))));
    let each: Vec<_> = all.iter().map(Vec::as_slice).collect();
    let waiting = worktrees::waiting_elsewhere(&only.key, hand.as_ref().map(|(.., id)| id.as_str()), &each).len();
    let away = hand.filter(|(.., id)| !ids.contains(id.as_str())).map(|(p, t, _)| Row {
        depth: 1, sub: false, open: None, count: None, aside: None, away: true,
        subtitle: if t.at.path.is_empty() { t.row.subtitle.clone() } else { Some(tree_name(&p.places, &t.at, &p.path)) }, ..t.row.clone()
    });

    let mut p = projects.swap_remove(i);
    let path = p.path.clone();
    let mut rows = vec![Row::new(Item::Projects, "One worktree"),
        Row { subtitle: Some(only.place).filter(|place| !place.is_empty()), ..Row::new(Item::Only(path.clone()), only.name.as_str()) }, gap()];
    let (before, known) = (rows.len(), !p.places.is_empty());
    p.threads = std::mem::take(&mut p.threads).into_iter().flat_map(|t| t.narrowed(&ids, None)).collect();
    p.extra.clear();
    p.emit_worktrees(&mut rows, true, now, folds, true);
    if rows.len() == before && known { rows.push(row(Item::Label, "No threads here yet".into())); }
    rows.push(Row { selected: only.new, ..row(Item::NewIn(path.clone()), format!("New thread in {}", only.name)) });
    if let Some(away) = away { rows.extend([gap(), row(Item::Label, "Open from another worktree".into()), away]); }
    if waiting > 0 { rows.extend([gap(), Row { glyph: Some(sub::State::Waiting), ..row(Item::Elsewhere(path), format!("{waiting} waiting elsewhere")) }]); }
    rows
}

/// What a worktree is called, as over its threads in the whole list; its folder's name while it isn't known.
fn tree_name(places: &[Machine], key: &Key, project: &str) -> String {
    match App::tree(places, key) {
        Some(Worktree { label: Some(label), .. }) => label,
        Some(w) if w.main => "main checkout".into(),
        Some(w) if !w.name.is_empty() => short(&w.name, project).to_owned(),
        _ => short(key.path.rsplit('/').next().unwrap_or_default(), project).to_owned(),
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
        at.and_then(|at| rows[..at].iter().rev().find_map(|r| match &r.item { Item::Project(path) | Item::Only(path) => Some(path.clone()), _ => None }))
            .unwrap_or_else(|| self.sidebar_root())
    }

    fn project_in_hand(&self) -> String {
        self.project_at(&self.left_rows(), self.left_at.as_ref())
    }

    /// A project's worktrees, machine by machine, as last read.
    pub(crate) fn places_of(&self, projects: &[Project], path: &str) -> Vec<Machine> {
        let world = self.world.as_ref();
        let here = if path == self.sidebar_root() { world.map(|w| &w.worktrees) } else { self.sidebar.trees.get(path) };
        let mut places = vec![Machine { worktrees: here.cloned().unwrap_or_default(), ..Default::default() }];
        for m in world.iter().flat_map(|w| &w.standing.machines).filter(|m| m.name != mallee_machines::LOCAL) {
            let mine = |w: &&Worktree| remote_home(projects, &w.path).is_some_and(|i| projects[i].path == path);
            places.push(Machine { worktrees: m.worktrees.iter().filter(mine).cloned().collect(), ..m.clone() });
        }
        places
    }

    pub(crate) fn tree(places: &[Machine], key: &Key) -> Option<Worktree> {
        fn norm(s: &str) -> &str { if s == mallee_machines::LOCAL { "" } else { s } }
        fn path(p: &str) -> &str { if p.len() > 1 { p.trim_end_matches('/') } else { p } }
        places.iter().find(|m| norm(&m.name) == norm(&key.machine))?
            .worktrees.iter().find(|w| path(&w.path) == path(&key.path)).cloned()
    }

    /// The project and worktree in focus. One that isn't there any more isn't: everything shows, and it does again
    /// should it only not have been read yet.
    pub(crate) fn focus(&self) -> Option<&(String, Key)> {
        self.sidebar.focus.as_ref().filter(|_| !self.sidebar.focus_gone)
    }

    /// The worktree in focus, where that is one of `project`'s.
    pub(super) fn focus_in(&self, project: &str) -> Option<&Key> {
        self.focus().filter(|(p, _)| p == project).map(|(_, key)| key)
    }

    /// The worktree of `project` in focus, named as it is now.
    pub(super) fn only(&self, projects: &[Project], project: &str) -> Option<Only> {
        let key = self.focus_in(project)?.clone();
        let places = self.places_of(projects, project);
        let branch = Self::tree(&places, &key).unwrap_or_default().branch;
        let host = (!key.machine.is_empty()).then(|| places::host_label(&key.machine));
        let place = [Some(strip_user_prefix(&branch, current_user()).to_owned()).filter(|b| !b.is_empty()), host];
        Some(Only { name: tree_name(&places, &key, project), place: place.into_iter().flatten().collect::<Vec<_>>().join(" · "), new: self.new_page_in(&key), key })
    }

    /// The same, for what is drawn beside the sidebar.
    pub(crate) fn in_focus(&self) -> Option<Only> {
        let (project, _) = self.focus()?;
        self.only(&self.left_tree().1, project)
    }

    /// The page in hand is a new thread's in this worktree.
    fn new_page_in(&self, key: &Key) -> bool {
        let here = Key::new("", &self.checkout().to_string_lossy());
        self.session.home() && self.session.target().conversation.is_empty() && key == self.sidebar.at.get(&here).unwrap_or(&here)
    }

    /// Which worktree each agent runs in, worked out once a reading: it looks folders up on disk.
    fn locate(&mut self) {
        self.sidebar.at.clear();
        let (_, projects) = self.left_tree();
        let mut found = HashMap::new();
        for p in &projects {
            if !self.sidebar.marks.options.grouped_by_worktree() && self.focus_in(&p.path).is_none() && self.sidebar.pick.as_ref().is_none_or(|pick| pick.project != p.path) { continue; }
            let places = self.places_of(&projects, &p.path);
            for at in agents(&p.threads).into_iter().filter_map(|a| a.at) {
                found.entry(at).or_insert_with_key(|at| Key::of(&at.machine, &at.path, &places));
            }
        }
        // the folder in hand too, which can be reached through a link
        let here = Key::new("", &self.checkout().to_string_lossy());
        let key = Key::of("", &here.path, &self.places_of(&projects, &self.sidebar_root()));
        found.insert(here, key);
        self.sidebar.at = found;
    }

    /// The panes, the worktrees or the machines were read again.
    pub(crate) fn places_read(&mut self) {
        let root = self.sidebar_root();
        // Opened before the first reading, it took this checkout for the project.
        let here = self.checkout().to_string_lossy().into_owned();
        if let Some(pick) = self.sidebar.pick.as_mut().filter(|pick| pick.project == here) { pick.project = root.clone(); }
        // The first tab of a session begins where the last window was. Another may have said meanwhile: then that holds.
        if self.sidebar.focus_said.is_none() && self.sidebar.polled.is_some() && self.world.as_ref().is_some_and(|w| !w.worktrees.is_empty()) {
            self.sidebar.focus = worktrees::last_focus(worktrees::App::Terminal, &root).map(|key| (root, key));
            self.tell_focus("-qo", vec![]);
        }
        self.sidebar.focus_gone = self.sidebar.focus.as_ref().is_some_and(|(project, key)| {
            worktrees::stands(key, &self.places_of(&self.left_tree().1, project)) == Some(false)
        });
        if self.sidebar.marks.options.grouped_by_worktree() || self.focus().is_some() || self.sidebar.pick.is_some() { self.locate(); }
    }

    /// What this session is focused on, as another of its tabs may have set it since.
    pub(super) fn take_focus(&mut self, said: Option<String>) {
        let Some(said) = said.filter(|s| !s.is_empty() && self.sidebar.focus_said.as_ref() != Some(s)) else { return };
        self.sidebar.focus = read(&said);
        self.sidebar.focus_said = Some(said);
        self.places_read();
        // the cursor's row can be gone with it: another's would take its key
        if self.left_at.as_ref().is_some_and(|at| !self.left_rows().iter().any(|r| r.item == *at)) {
            self.left_at = Some(self.focus().map_or(Item::Projects, |(project, _)| Item::Only(project.clone())));
        }
        self.session.dirty = true;
    }

    /// The sidebar on one worktree, or on all of them again: here, in this session's other tabs, and for a window opened
    /// later to begin with.
    pub(super) fn set_focus(&mut self, focus: Option<(String, Key)>) {
        self.sidebar.focus_set = Some(Instant::now());
        let before = std::mem::replace(&mut self.sidebar.focus, focus.clone());
        let left = before.filter(|(p, _)| focus.as_ref().is_none_or(|(now, _)| now != p));
        let kept = left.iter().map(|(p, _)| (p.clone(), None)).chain(focus.iter().map(|(p, key)| (p.clone(), Some(key.clone())))).collect();
        self.tell_focus("-q", kept);
        let head = match (&focus, left) {
            (Some((project, _)), _) => Some(Item::Only(project.clone())),
            (None, Some((project, key))) => {
                self.sidebar.folds.set(Item::Project(project.clone()), true);
                Some(if self.sidebar.marks.options.grouped_by_worktree() { Item::Worktree { project, key: Some(key) } } else { Item::Project(project) })
            }
            _ => None,
        };
        if self.left_at.is_some() && head.is_some() { self.left_at = head; }
        self.places_read();
        // among them all a worktree without a thread has no row, nor has a project where nothing is grouped: the next key would only find the cursor a row
        if focus.is_none() && let Some(Item::Worktree { project, .. } | Item::Project(project)) = &self.left_at {
            let (project, rows) = (Item::Project(project.clone()), self.left_rows());
            if !rows.iter().any(|r| Some(&r.item) == self.left_at.as_ref()) {
                self.left_at = Some(if rows.iter().any(|r| r.item == project) { project } else { Item::Projects });
            }
        }
        self.session.dirty = true;
    }

    /// Tells the focus to this session's other tabs and keeps it, after whatever was told before. `how`: tmux's own
    /// flags, "-qo" where one said already holds.
    fn tell_focus(&mut self, how: &'static str, kept: Vec<(String, Option<Key>)>) {
        let (said, before) = (written(self.sidebar.focus.as_ref()), self.sidebar.telling.take());
        self.sidebar.focus_said = Some(said.clone());
        self.sidebar.telling = Some(std::thread::spawn(move || {
            if let Some(before) = before { let _ = before.join(); }
            let refused = crate::own_host().is_some() && on_host(&["set-option", how, "@mallee_focus", &said]).is_none();
            for (project, key) in kept {
                if let Err(e) = worktrees::keep_focus(worktrees::App::Terminal, &project, key.as_ref()) { mallee::session::log(format!("keep the focus: {e}")); }
            }
            refused.then(|| host_focus().unwrap_or_default())
        }));
    }

    /// Waits until it is told. Where the host didn't take it, this tab keeps its own: what the host has is no news.
    pub(super) fn focus_told(&mut self) {
        if let Some(telling) = self.sidebar.telling.take() && let Ok(Some(there)) = telling.join() {
            self.sidebar.focus_said = Some(there);
            self.session.note = "Your other tabs were not told of this focus".into();
            self.session.dirty = true;
        }
    }

    /// Another project's worktrees, read beside the keys.
    pub(crate) fn read_trees(&mut self, project: &str) {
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

    /// × on the row of the worktree in focus; "focus" on another's, or on the thread in hand from elsewhere.
    pub(crate) fn show_all(&mut self, i: usize) {
        match self.sidebar_row(i) {
            Some(Item::Only(_)) => self.set_focus(None),
            row => self.focus_row(row),
        }
    }

    /// `f`: the worktree of the row in hand, else of the thread in hand, or all of them again.
    pub(crate) fn focus_tree(&mut self) {
        self.focus_row(self.left_at.clone());
    }

    pub(super) fn focus_row(&mut self, row: Option<Item>) {
        let (_, projects) = self.left_tree();
        let all: Vec<_> = projects.iter().map(|p| (&p.path, agents(&p.threads))).collect();
        let row_id = row.as_ref().map(id).filter(|id| !id.is_empty());
        let thread = |id: &str| all.iter().find_map(|(p, agents)| agents.iter().find(|a| a.id == id)?.at.clone().map(|at| ((*p).clone(), at)));
        if let Some((project, key)) = self.focus() {
            let shown = |id: &str| all.iter().filter(|(p, _)| *p == project).any(|(_, agents)| worktrees::shown(key, agents).agents.iter().any(|(a, _)| a.id == id));
            // Only from the thread that is open from elsewhere does it go on to another.
            let away = row_id.filter(|id| !shown(id)).and_then(|id| thread(&id));
            return match away {
                Some((project, key)) => self.focus_on(project, key),
                None => self.set_focus(None),
            };
        }
        let hand = || projects.iter().find_map(|p| in_hand(&p.threads)).and_then(|t| thread(&id(&t.row.item)));
        let (project, at) = match &row {
            Some(Item::Worktree { project, key: Some(key) }) => (project.clone(), key.clone()),
            Some(Item::Worktree { key: None, .. }) => return self.session.note = "These worktrees are deleted".into(),
            Some(item) if row_id.is_none() => (self.project_at(&self.left_rows(), Some(item)),
                Key::new("", &self.sidebar_checkout().unwrap_or_else(|| self.checkout().to_string_lossy().into_owned()))),
            _ => row_id.and_then(|id| thread(&id)).or_else(hand)
                .unwrap_or_else(|| (self.sidebar_root(), Key::new("", &self.checkout().to_string_lossy()))),
        };
        let places = self.places_of(&projects, &project);
        let key = Key::of(&at.machine, &at.path, &places);
        if Self::tree(&places, &key).is_some() { self.focus_on(project, key); } else { self.open_picker(Some(project)); }
    }

    /// Focuses on a worktree and goes there: to the thread `goes_to` names, else to its new thread's page. What is in hand
    /// stays where it is there already, a new thread's page with words begun too; its words are kept as at any other
    /// move. From the sidebar the cursor stays there, and a thread that waits isn't opened in another window: its row says
    /// so, for the person to open. Where the move is refused (a queue waits here), its reason is said and only the sidebar changes.
    pub(crate) fn focus_on(&mut self, project: String, key: Key) {
        self.set_focus(Some((project.clone(), key.clone())));
        let new = self.new_page_in(&key);
        if new && (!self.input.text.trim().is_empty() || !self.input.images.is_empty()) { return; }
        let (_, projects) = self.left_tree();
        let threads = projects.iter().find(|p| p.path == project).map_or(&[][..], |p| &p.threads[..]);
        let hand = in_hand(threads).map(|t| id(&t.row.item));
        let agents = agents(threads);
        let to = worktrees::goes_to(&key, hand.as_deref(), &agents);
        if to.is_some_and(|a| Some(&a.id) == hand.as_ref()) { return; }
        // the window it goes to begins with this focus: told before it is opened
        self.focus_told();
        match to {
            // (never a sub, so among the first)
            Some(a) => if let Some(t) = threads.iter().find(|t| id(&t.row.item) == a.id) {
                // the sidebar keeps the keys: its next Enter would answer what mallee, not the person, opened
                let side = self.left_at.clone();
                let here = match &t.row.item {
                    Item::Thread { id, path } => self.session.heads.iter().any(|h| h.id == *id && (h.pane.is_empty() || !mux::held_elsewhere(&h.pane))) && std::path::Path::new(path) == self.session.root,
                    Item::Agent(pane) => self.session.tabs.iter().any(|t| t.pane == *pane),
                    _ => false,
                };
                // another window would have them
                if side.is_some() && !here && t.urgency() == Some(sub::State::Waiting) {
                    return self.session.note = format!("{} waits for you", t.row.label);
                }
                self.left_do(t.row.clone());
                if here { self.left_at = side; }
            }
            None if new => {}
            None => {
                self.left_at = None;
                self.new_thread_in(&project);
            }
        }
    }

    /// `w`: which one worktree of a project to show, the project in hand if none is said.
    pub(crate) fn open_picker(&mut self, project: Option<String>) {
        if self.left_at.is_none() { self.focus_left(); }
        let project = project.unwrap_or_else(|| self.project_in_hand());
        let on = self.focus_in(&project).map_or(On::All, |key| On::Tree(key.clone()));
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
            On::All => self.set_focus(None),
            On::Tree(key) => self.focus_on(pick.project, key),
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
    pub(crate) fn rename_tree(&mut self, project: &str, path: &str, name: &str) {
        let exe = mallee::executable().unwrap_or_else(|_| "mallee".into());
        let done = Command::new(exe).current_dir(path).args(["worktree", "rename", if name.is_empty() { "--clear" } else { name }]).output();
        self.session.note = match done {
            Ok(out) => String::from_utf8_lossy(if out.status.success() { &out.stdout } else { &out.stderr }).trim().into(),
            Err(e) => e.to_string(),
        };
        self.read_trees(project);
    }

    /// New thread in the worktree in focus; one on another machine is only opened there.
    pub(super) fn new_thread_in(&mut self, project: &str) {
        let Some(key) = self.focus_in(project).cloned() else { return };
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
    let current = app.focus_in(&pick.project);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_focus_leaves_what_is_in_hand_and_is_the_sessions() {
        crate::plan_comments::alone("sidebar::worktrees::tests::a_focus_leaves_what_is_in_hand_and_is_the_sessions", || {
            let odd = ("/src/a $HOME ~".to_string(), Key { machine: "box".into(), path: "/src/#{x} é 'y'\nz\\".into() });
            let said = written(Some(&odd));
            assert!(said.bytes().all(|b| b.is_ascii_hexdigit()));
            assert_eq!((read(&said), read("-"), read("7é")), (Some(odd), None, None));

            let mut app = crate::sizes::app("sidebar");
            let here = app.checkout().to_string_lossy().into_owned();
            let tree = |n: usize, name: &str| Worktree { name: name.into(), path: if n == 0 { here.clone() } else { format!("{here}.{n}") }, main: n == 0, ..Default::default() };
            app.world = Some(crate::PlaceState { worktrees: vec![tree(0, "shop"), tree(1, "pear")], ..Default::default() });
            app.places_read();
            assert!(app.focus().is_none());
            let kept = |app: &mut App| {
                app.sidebar.telling.take().unwrap().join().unwrap();
                worktrees::last_focus(worktrees::App::Terminal, &here)
            };
            // the thread in hand is there: it stays, and nothing is opened
            app.focus_tree();
            let own = Key::new("", &here);
            assert_eq!(app.focus(), Some(&(here.clone(), own.clone())));
            assert!(app.foreground.is_none() && app.left_at.is_none());
            assert_eq!(kept(&mut app), Some(own));
            app.focus_tree();
            assert!(app.focus().is_none() && kept(&mut app).is_none());

            // set in another tab of this session: the list alone changes, and what was kept is that one's to keep
            let pear = (here.clone(), Key::new("", &format!("{here}.1")));
            app.take_focus(Some(written(Some(&pear))));
            for said in [None, Some(String::new())] {
                app.take_focus(said);
                assert_eq!(app.focus(), Some(&pear));
            }
            let labels: Vec<_> = app.left_rows().into_iter().map(|r| r.label).collect();
            assert!(["pear", "New thread in pear", "Open from another worktree"].iter().all(|l| labels.iter().any(|r| r == l)), "{labels:?}");
            assert!(app.foreground.is_none() && app.sidebar.telling.is_none());
            // left by its key, it has no thread and so no row among them all: the key after that still does what it says
            for by_project in [true, false] {
                app.sidebar.marks.options.by_project = by_project;
                app.left_at = Some(Item::Only(here.clone()));
                app.left_key(KeyCode::Char('f').into());
                assert!(app.focus().is_none() && app.left_rows().iter().any(|r| Some(&r.item) == app.left_at.as_ref()), "{by_project} {:?}", app.left_at);
                app.left_key(KeyCode::Char('w').into());
                assert_eq!(app.sidebar.pick.take().map(|pick| pick.project), Some(here.clone()), "{by_project}");
                app.take_focus(Some(written(Some(&pear))));
            }
            app.sidebar.marks.options.by_project = true;
            app.left_at = None;
            app.take_focus(Some("-".into()));
            assert!(app.focus().is_none());
            // one that isn't there any more hides nothing
            app.take_focus(Some(written(Some(&(here.clone(), Key::new("", &format!("{here}.9")))))));
            assert!(app.focus().is_none());

            // from the sidebar, a thread that waits isn't opened in another window, which would have the keys; one that doesn't is
            let mut head = ConversationHead { id: "there".into(), agent: "codex".into(), cwd: pear.1.path.clone(), asked: "there".into(), ..Default::default() };
            head.conv.active = now();
            for (activity, opens) in [("asks", false), ("done", true)] {
                app.take_focus(Some("-".into()));
                head.activity = activity;
                app.session.heads.retain(|h| h.id != "there");
                app.session.heads.push(head.clone());
                app.left_at = Some(Item::Worktree { project: here.clone(), key: Some(pear.1.clone()) });
                app.focus_tree();
                let opened = app.later.take().is_some();
                assert_eq!((app.focus(), opened), (Some(&pear), opens), "{activity}");
                assert_eq!(app.left_at, (!opens).then(|| Item::Only(here.clone())), "{activity}");
                assert!(app.foreground.is_none());
            }

            // one that opens in this window leaves the keys in the sidebar: they answer nothing there
            head.cwd = here.clone();
            head.activity = "asks";
            app.session.heads.retain(|h| h.id != "there");
            app.session.heads.push(head);
            app.take_focus(Some("-".into()));
            // (what is in hand is from the other worktree)
            app.sidebar.panes.clear();
            app.session.heads.iter_mut().find(|h| h.id == "c1").unwrap().cwd = pear.1.path.clone();
            app.left_at = Some(Item::Worktree { project: here.clone(), key: Some(Key::new("", &here)) });
            app.focus_tree();
            assert!(app.later.take().is_some());
            assert_eq!(app.left_at, Some(Item::Only(here.clone())));
            app.session.state.asks = Some(Default::default());
            app.key(KeyCode::Down.into());
            assert!(app.left_at.as_ref().is_some_and(|at| !matches!(at, Item::Only(_))) && !app.question.sending);

            // the cursor's row went in another tab: it goes to the head, and takes no other row's key
            app.left_at = Some(Item::Thread { id: "gone".into(), path: here.clone() });
            app.take_focus(Some("-".into()));
            assert_eq!(app.left_at, Some(Item::Projects));
        });
    }
}
