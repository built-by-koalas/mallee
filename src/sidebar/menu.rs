//! The sidebar's menus: a thread's or a sub's (`.`, a right-click), and the list options (`o`, ≡).

use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum GroupMode {
    Worktree,
    Project,
    None,
}

/// What a menu row does.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    Rename,
    Pin,
    Sections,
    /// Into this section (out of it, when it is in it already), or New section… with None.
    Section(Option<String>),
    Mute,
    Hide,
    HideUntil,
    Unhide,
    Archive,
    Copy,
    CopyText(String),
    Stop,
    Delete,
    FocusTree,
    OpenTree,
    NewThreadHere,
    StackTree,
    /// A new worktree, from this one's branch.
    NewFrom,
    Sort(Sort),
    Group(GroupMode),
    Logo,
    Place,
    Time,
    SubCount,
    MarkRead,
    /// One worktree of the project alone.
    Worktree,
    /// A grey heading, or with no words a rule.
    Header,
}

struct Entry {
    label: String,
    key: Option<char>,
    right: String,
    /// A check column, as the list options and sections have.
    check: Option<bool>,
    act: Act,
}

fn entry(label: &str, key: Option<char>, right: &str, act: Act) -> Entry {
    Entry { label: label.into(), key, right: right.into(), check: None, act }
}

fn check(label: &str, on: bool, act: Act) -> Entry {
    Entry { check: Some(on), ..entry(label, None, "", act) }
}

/// A menu over the sidebar: a thread's (`.`, a right-click) or the list options (`o`, ≡).
pub(crate) struct Menu {
    pub(super) item: Item,
    at: usize,
    /// An open submenu, and its cursor.
    sub: Option<(Act, usize)>,
    /// Rename… or New section…, as typed so far.
    typing: Option<(Act, String)>,
    /// Delete… asks first.
    asking: Option<Asking>,
}

/// What Delete… asks, and what it named: yes stops these and no others.
struct Asking {
    label: String,
    said: String,
    subs: Vec<mux::Pane>,
    own: Option<mux::Pane>,
}

impl Asking {
    fn stops(&self) -> HashSet<&str> {
        self.subs.iter().chain(&self.own).map(|p| p.id.as_str()).collect()
    }
}

impl Menu {
    pub(super) fn new(item: Item) -> Self {
        // The list options begin with a heading.
        Self { at: usize::from(item == Item::Projects), item, sub: None, typing: None, asking: None }
    }
}

impl App {
    pub(super) fn head(&self, id: &str) -> Option<ConversationHead> {
        // Threads of other projects are not in this session's timeline: find them in theirs.
        self.session.heads.iter().chain(self.sidebar.history.values().flatten()).find(|h| h.id == id).cloned()
    }

    fn pane(&self, id: &str) -> Option<mux::Pane> {
        self.sidebar.panes.iter().find(|p| p.id == id).cloned()
    }

    fn wt_info(&self, project: &str, key: &Key) -> Option<places::Worktree> {
        let (_, projects) = self.left_tree();
        Self::tree(&self.places_of(&projects, project), key)
    }

    /// `.` or a right-click: the menu of a thread, a sub or a worktree head; `o` or ≡: the list options.
    pub(crate) fn open_menu(&mut self, item: Item) {
        if matches!(item, Item::Thread { .. } | Item::Agent(_) | Item::Projects | Item::Worktree { key: Some(_), .. }) {
            if item != Item::Projects { self.left_at = Some(item.clone()); }
            self.sidebar.menu = Some(Menu::new(item));
            self.session.dirty = true;
        }
    }

    fn entries(&self, item: &Item, level: Option<&Act>) -> Vec<Entry> {
        let marks = &self.sidebar.marks;
        let o = &marks.options;
        let rule = || entry("", None, "", Act::Header);
        let heading = |label: &str| entry(label, None, "", Act::Header);
        let rows = self.left_rows();
        let at = rows.iter().position(|r| r.item == *item);
        let row = at.map(|i| rows[i].clone());
        let shown = |c| self.keys.sidebar.hint(&self.keys, KeyCode::Char(c), "");
        match (item, level) {
            (Item::Projects, _) => {
                let place = match o.place { Place::Selected => "selected", Place::Every => "every row", Place::Never => "never" };
                vec![
                    heading("Sort"),
                    check("Last activity", o.sort == Sort::Activity, Act::Sort(Sort::Activity)),
                    check("Started", o.sort == Sort::Started, Act::Sort(Sort::Started)),
                    Entry { right: format!("{} {}", shown('J'), shown('K')).trim().into(), ..check("Manual", o.sort == Sort::Manual, Act::Sort(Sort::Manual)) },
                    rule(), heading("Group"),
                    check("By worktree", o.grouped_by_worktree(), Act::Group(GroupMode::Worktree)),
                    check("By project", o.by_project && !o.by_worktree, Act::Group(GroupMode::Project)),
                    check("None", !o.by_project, Act::Group(GroupMode::None)),
                    rule(), heading("Show"),
                    check("Agent logo", o.logo, Act::Logo),
                    Entry { right: format!("{place} ›"), ..check("Worktree · machine", o.place == Place::Every, Act::Place) },
                    check("Last activity time", o.time, Act::Time),
                    check("Sub count when folded", o.sub_count, Act::SubCount),
                    rule(),
                    Entry { key: Some('w'), ..check("One worktree…", self.focus().is_some(), Act::Worktree) },
                    check("Mark all read", false, Act::MarkRead),
                ]
            }
            (Item::Worktree { project, key: Some(key) }, None) => {
                let mut list = vec![entry("Focus", Some('f'), "", Act::FocusTree), entry("Open", Some('o'), "", Act::OpenTree)];
                if key.machine.is_empty() {
                    list.push(entry("New thread here", Some('t'), "", Act::NewThreadHere));
                    list.push(rule());
                    list.push(entry("Rename…", Some('r'), "", Act::Rename));
                    if self.checkout() == std::path::Path::new(&key.path) {
                        list.push(entry("Stack", Some('s'), "", Act::StackTree));
                    }
                    list.push(entry("New worktree from it…", Some('n'), "", Act::NewFrom));
                    let main = self.world.as_ref().and_then(|w| w.here(&key.path)).is_none_or(|w| w.main);
                    if project == &self.sidebar_root() && !main {
                        list.push(rule());
                        list.push(entry("Delete…", Some('d'), "", Act::Delete));
                    }
                }
                list
            }
            (Item::Thread { id, .. }, None) => vec![
                entry("Rename…", Some('r'), "", Act::Rename),
                entry(if self.pinned.contains(id) { "Unpin" } else { "Pin" }, Some('p'), "", Act::Pin),
                entry("Add to section", Some('s'), "›", Act::Sections),
                entry(if marks.muted.contains(id) { "Unmute" } else { "Mute" }, Some('m'), "", Act::Mute),
                if row.is_some_and(|r| r.quiet) { entry("Unhide · until reply", Some('h'), "", Act::Unhide) } else { entry("Hide", Some('h'), "›", Act::Hide) },
                entry("Copy", Some('c'), "›", Act::Copy),
                rule(),
                entry("Delete…", Some('d'), "", Act::Delete),
            ],
            // A sub lives under its parent: it isn't pinned, sectioned or hidden.
            (_, None) => {
                let mut list = vec![
                    entry("Copy", Some('c'), "›", Act::Copy),
                    entry("Stop", None, "", Act::Stop),
                    rule(),
                    entry("Delete…", Some('d'), "", Act::Delete),
                ];
                // Only a sub's name is mallee's: an agent on its own is named by its thread, once it has one.
                if matches!(item, Item::Agent(p) if self.pane(p).is_some_and(|p| !p.parent.is_empty())) {
                    list.insert(0, entry("Rename…", Some('r'), "", Act::Rename));
                }
                list
            }
            (Item::Thread { id, .. }, Some(Act::Sections)) => {
                // The project's sections, as drawn between its row and the next.
                let at = at.unwrap_or(0);
                let from = rows[..at].iter().rposition(|r| matches!(r.item, Item::Project(_) | Item::Projects)).unwrap_or(0);
                let to = rows[at..].iter().position(|r| matches!(r.item, Item::Project(_) | Item::Notes)).map_or(rows.len(), |n| at + n);
                let current = Marks::value(&marks.sections, id);
                let mut list: Vec<_> = rows[from..to].iter().filter_map(|r| match &r.item {
                    Item::Section { name, .. } => Some(check(&cut(name, 32), current == Some(name.as_str()), Act::Section(Some(name.clone())))),
                    _ => None,
                }).collect();
                if !list.is_empty() { list.push(rule()); }
                list.push(entry("New section…", None, "", Act::Section(None)));
                list
            }
            (_, Some(Act::Hide)) => vec![entry("Until it replies", None, "", Act::HideUntil), entry("For good", Some('a'), "", Act::Archive)],
            (_, Some(Act::Copy)) => {
                let Some(row) = row else { return vec![] };
                let pane = match item { Item::Agent(p) => self.pane(p), _ => None };
                let parent = at.and_then(|i| rows[..i].iter().rev().find(|r| r.depth < row.depth))
                    .filter(|r| matches!(r.item, Item::Koala | Item::Thread { .. } | Item::Agent(_)));
                let name = parent.map_or(row.label.clone(), |p| format!("{} › {}", p.label, row.label));
                let title = pane.as_ref().filter(|p| !p.task.is_empty()).map_or(row.label.clone(), |p| p.task.clone());
                let (path, id) = match item {
                    Item::Thread { id, path } => (path.clone(), id.clone()),
                    _ => pane.map(|p| (if p.worktree.is_empty() { p.cwd } else { p.worktree }, p.agent_session)).unwrap_or_default(),
                };
                let resume = if id.is_empty() { String::new() } else { format!("mallee thread resume {id}") };
                [("Title", title), ("Name", name), ("Checkout path", path), ("Resume command", resume)].into_iter()
                    .filter(|(_, text)| !text.is_empty())
                    .map(|(label, text)| entry(label, None, "", Act::CopyText(text))).collect()
            }
            _ => vec![],
        }
    }

    /// Keys while a sidebar menu is open: they never reach the thread.
    pub(crate) fn menu_key(&mut self, key: KeyEvent) {
        if self.sidebar.pick.is_some() { return self.pick_key(key); }
        let Some(menu) = self.sidebar.menu.as_mut() else { return };
        self.session.dirty = true;
        if let Some((_, text)) = menu.typing.as_mut() {
            match key.code {
                KeyCode::Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => text.push(c),
                KeyCode::Backspace => { text.pop(); }
                KeyCode::Esc => menu.typing = None,
                KeyCode::Enter => {
                    let (act, text) = menu.typing.take().unwrap_or((Act::Header, String::new()));
                    let item = menu.item.clone();
                    self.sidebar.menu = None;
                    self.named(&item, act, text.trim());
                }
                _ => {}
            }
            return;
        }
        if let Some(asked) = menu.asking.take() {
            let item = menu.item.clone();
            let yes = matches!(key.code, KeyCode::Enter | KeyCode::Char('d' | 'y'));
            // not before opencode has said what it holds
            if yes && self.deleting.as_ref().is_some_and(|d| d.menu && d.seen.is_none()) { return menu.asking = Some(asked); }
            self.sidebar.menu = None;
            let look = self.deleting.take().filter(|d| d.menu);
            if yes { self.delete_row(item, asked, look.and_then(|d| d.seen)); }
            return;
        }
        let item = menu.item.clone();
        let level = menu.sub.as_ref().map(|(act, _)| act.clone());
        let entries = self.entries(&item, level.as_ref());
        let Some(menu) = self.sidebar.menu.as_mut() else { return };
        let at = match menu.sub.as_mut() { Some((_, at)) => at, None => &mut menu.at };
        let step = |from: usize, down: bool| {
            let mut i = from;
            loop {
                i = if down { i + 1 } else { i.wrapping_sub(1) };
                match entries.get(i) {
                    Some(e) if e.act == Act::Header => continue,
                    Some(_) => return i,
                    None => return from,
                }
            }
        };
        let options = item == Item::Projects;
        let in_sub = level.is_some();
        // The letter an entry shows is its own; any other key does what it does in the sidebar.
        if let KeyCode::Char(c) = key.code && let Some(e) = entries.iter().find(|e| e.key == Some(c)) {
            return self.menu_do(e.act.clone());
        }
        let code = match (self.keys.sidebar.action(key.code), key.code) {
            (Some(action), _) => action,
            (None, KeyCode::Char(_)) => return,
            (None, code) => code,
        };
        match code {
            KeyCode::Down => *at = step(*at, true),
            KeyCode::Up => *at = step(*at, false),
            KeyCode::Esc | KeyCode::Left if in_sub => menu.sub = None,
            KeyCode::Esc | KeyCode::Char('q') => self.sidebar.menu = None,
            KeyCode::Char('o') if options => self.sidebar.menu = None,
            KeyCode::Char('.') if !options => self.sidebar.menu = None,
            // → only goes where › points: it never runs Stop or Delete….
            KeyCode::Right => if let Some(e) = entries.get(*at).filter(|e| e.right.ends_with('›')) { self.menu_do(e.act.clone()); }
            KeyCode::Enter | KeyCode::Char(' ') => if let Some(e) = entries.get(*at) { self.menu_do(e.act.clone()); }
            _ => {}
        }
    }

    pub(crate) fn sidebar_row(&self, i: usize) -> Option<Item> {
        self.sidebar.drawn.get(i).map(|r| r.item.clone())
    }

    pub(crate) fn click_menu(&mut self, sub: bool, i: usize) {
        if self.sidebar.pick.is_some() { return self.click_pick(sub, i); }
        let Some(menu) = self.sidebar.menu.as_mut() else { return };
        // A name being typed and a question asked are answered by keys.
        if menu.typing.is_some() || menu.asking.is_some() { return; }
        if !sub { menu.sub = None; }
        let level = menu.sub.as_ref().map(|(act, _)| act.clone());
        let item = menu.item.clone();
        let Some(e) = self.entries(&item, level.as_ref()).into_iter().nth(i).filter(|e| e.act != Act::Header) else { return };
        if let Some(menu) = self.sidebar.menu.as_mut() {
            match menu.sub.as_mut() { Some((_, at)) => *at = i, None => menu.at = i }
        }
        self.menu_do(e.act);
    }

    fn menu_do(&mut self, act: Act) {
        let Some(menu) = self.sidebar.menu.as_ref() else { return };
        let item = menu.item.clone();
        let in_sub = menu.sub.is_some();
        let id = match &item { Item::Thread { id, .. } => id.clone(), _ => String::new() };
        let rows = self.left_rows();
        let row = rows.iter().find(|r| r.item == item).cloned();
        // The list options stay open: one is often changed after another.
        let close = !matches!(act, Act::Sort(_) | Act::Group(_) | Act::Logo | Act::Time | Act::SubCount | Act::Place);
        let option = |change: &mut dyn FnMut(&mut ListOptions)| ListOptions::change(change).map(|()| String::new());
        let done: Result<String, String> = match act {
            Act::Header => return,
            Act::Worktree => return self.open_picker(None),
            Act::Sections | Act::Copy | Act::Hide if !in_sub => {
                if act == Act::Hide && self.waits(&id) {
                    Err(kept::WAITING_ON_YOU.into())
                } else {
                    let at = self.entries(&item, None).iter().position(|e| e.act == act).unwrap_or(0);
                    return self.set_menu(|m| (m.at, m.sub) = (at, Some((act, 0))));
                }
            }
            Act::Sections | Act::Copy | Act::Hide => return,
            Act::Rename => {
                let name = match &item {
                    Item::Worktree { project, key: Some(key) } => self.wt_info(project, key)
                        .map(|w| w.label.unwrap_or(w.name))
                        .or_else(|| row.map(|r| r.label))
                        .unwrap_or_default(),
                    _ => row.map(|r| r.label).unwrap_or_default(),
                };
                return self.set_menu(|m| m.typing = Some((Act::Rename, name)));
            }
            Act::FocusTree => {
                self.sidebar.menu = None;
                return self.focus_row(Some(item));
            }
            Act::NewFrom => {
                self.sidebar.menu = None;
                self.left_at = Some(item);
                return self.open_new_wt();
            }
            Act::OpenTree => {
                let Item::Worktree { project, key: Some(key) } = &item else { return };
                self.sidebar.menu = None;
                match self.wt_info(project, key) {
                    Some(w) => {
                        self.left_at = None;
                        if key.machine.is_empty() { self.switch_checkout(key.path.clone().into()); }
                        else { self.go_there(&format!("{}@{}", w.name, key.machine)); }
                    }
                    None => self.session.note = "it is gone".into(),
                }
                return self.session.dirty = true;
            }
            Act::NewThreadHere => {
                let Item::Worktree { key: Some(key), .. } = &item else { return };
                self.sidebar.menu = None;
                if key.machine.is_empty() {
                    self.left_at = None;
                    self.new_thread(key.path.clone());
                }
                return self.session.dirty = true;
            }
            Act::StackTree => {
                self.sidebar.menu = None;
                self.open_stack();
                return;
            }
            Act::Section(None) => return self.set_menu(|m| m.typing = Some((Act::Section(None), String::new()))),
            Act::Section(Some(name)) => {
                let leave = Marks::value(&self.sidebar.marks.sections, &id) == Some(name.as_str());
                if leave { kept::set_value("sections", &id, None).map(|_| format!("out of {name}")) } else { self.into_section(&id, &name) }
            }
            Act::Pin | Act::Archive => {
                if let Some(h) = self.head(&id) { self.set_apart_head(if act == Act::Pin { 'p' } else { 'a' }, h); }
                let said = self.session.note.clone();
                if act == Act::Pin && self.pinned.contains(&id) { self.unhide(&id).map(|()| said) } else { Ok(said) }
            }
            Act::Unhide => self.unhide(&id).map(|()| "back in the list".into()),
            Act::Mute => {
                let muted = self.sidebar.marks.muted.contains(&id);
                kept::set("muted", &id, !muted).map(|_| (if muted { "unmuted" } else { "muted: no unread mark" }).into())
            }
            Act::HideUntil => {
                let active = self.head(&id).map_or(0, |h| h.conv.active);
                kept::hide(&id, active, self.waits(&id)).map(|()| "hidden until it replies".into())
            }
            Act::CopyText(text) => mallee::compose::copy(&text).map(|()| format!("copied {}", cut(&text, 40))),
            Act::Stop => match &item {
                Item::Agent(pane) => self.pane(pane).ok_or_else(|| "it has stopped already".into()).and_then(|p| sub::end(&sub::folder_of(&p), &p)),
                _ => return,
            },
            Act::Delete => {
                if let Item::Worktree { project, key: Some(key) } = &item {
                    self.sidebar.menu = None;
                    match self.wt_info(project, key) {
                        Some(w) => self.pending_projects = Some(projects::Start::Remove(w.name)),
                        None => self.session.note = "it is gone".into(),
                    }
                    return self.session.dirty = true;
                }
                let Some(row) = row else { return };
                match self.question(&item, row.label) {
                    Ok(asking) => return self.ask_delete(item, asking),
                    Err(e) => Err(e),
                }
            }
            Act::Sort(sort) => option(&mut |o| o.sort = sort),
            Act::Group(mode) => option(&mut |o| match mode {
                GroupMode::Worktree => { o.by_project = true; o.by_worktree = true; }
                GroupMode::Project => { o.by_project = true; o.by_worktree = false; }
                GroupMode::None => { o.by_project = false; o.by_worktree = true; }
            }),
            Act::Logo => option(&mut |o| o.logo = !o.logo),
            Act::Time => option(&mut |o| o.time = !o.time),
            Act::SubCount => option(&mut |o| o.sub_count = !o.sub_count),
            Act::Place => option(&mut |o| {
                o.place = match o.place { Place::Selected => Place::Every, Place::Every => Place::Never, Place::Never => Place::Selected };
            }),
            Act::MarkRead => {
                self.change_unread(|all| all.clear());
                for p in self.sidebar.panes.iter_mut().filter(|p| p.unread()) {
                    mallee::acts::read(&p.id);
                    p.turn.clear();
                }
                self.sidebar.returned.clear();
                Ok("all read".into())
            }
        };
        if close { self.sidebar.menu = None; }
        self.session.note = match done { Ok(said) | Err(said) => said };
        self.sidebar.marks = Marks::read();
        self.session.dirty = true;
    }

    fn set_menu(&mut self, change: impl FnOnce(&mut Menu)) {
        if let Some(m) = self.sidebar.menu.as_mut() { change(m); }
        self.session.dirty = true;
    }

    /// Rename… or New section…, typed and ⏎.
    fn named(&mut self, item: &Item, act: Act, text: &str) {
        let done = match (&act, item) {
            (Act::Rename, Item::Thread { id, .. }) => kept::set_value("names", id, Some(text)).map(|_| format!("renamed {text}")),
            (Act::Rename, Item::Agent(pane)) => sub::rename(pane, text),
            (Act::Rename, Item::Worktree { project, key: Some(key) }) if key.machine.is_empty() => {
                self.rename_tree(project, &key.path, text);
                return;
            }
            (Act::Section(None), Item::Thread { id, .. }) if !text.is_empty() => self.into_section(id, text),
            _ => return,
        };
        self.session.note = match done { Ok(said) | Err(said) => said };
        self.sidebar.marks = Marks::read();
        self.session.dirty = true;
    }

    /// Back from For good or Until it replies.
    fn unhide(&mut self, id: &str) -> Result<(), String> {
        self.archived = kept::set("archived", id, false)?;
        kept::set_value("hidden", id, None).map(drop)
    }

    /// Into a section, which a thread leaves Pinned or Hidden for.
    fn into_section(&mut self, id: &str, name: &str) -> Result<String, String> {
        kept::set_value("sections", id, Some(name))?;
        self.unhide(id)?;
        if self.pinned.iter().any(|p| p == id) { self.pinned = kept::set("pinned", id, false)?; }
        Ok(format!("in {name}"))
    }

    /// Delete…'s question as things stand now, naming what it stops.
    fn question(&mut self, item: &Item, label: String) -> Result<Asking, String> {
        // Not the last poll's: a sub may have started since.
        self.sidebar.panes = mux::try_all_panes()?;
        let (subs, own) = running_under(&self.sidebar.panes, &self.session.target(), item);
        // An agent that exited leaves its pane, with its subs still under it.
        if own.as_ref().is_some_and(|p| p.alive.unwrap_or_else(|| mux::alive(&p.id))) {
            return Err("its agent is running: stop it first".into());
        }
        if own.is_none() && self.transcript(item, None).is_none() { return Err("nothing to delete".into()); }
        let names = subs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
        let stops = match subs.len() {
            0 => String::new(),
            1 => format!("\nStops 1 running sub ({names})"),
            n => format!("\nStops {n} running subs ({names})"),
        };
        let said = format!("Delete “{}”?{stops}", cut(&label, 32));
        Ok(Asking { label, said, subs, own })
    }

    /// The transcript of a thread, or of the agent in a pane.
    fn transcript(&self, item: &Item, own: Option<&mux::Pane>) -> Option<ConversationHead> {
        match item {
            Item::Thread { id, .. } => self.head(id),
            _ => own.and_then(|p| self.head(thread_in(p, &self.session.target()))),
        }
    }

    /// The question on the screen, and its thread looked at.
    fn ask_delete(&mut self, item: Item, asking: Asking) {
        self.deleting = None;
        if let Some(h) = self.transcript(&item, asking.own.as_ref()) { self.look_before_delete(&h, true); }
        self.sidebar.menu = Some(Menu { asking: Some(asking), ..Menu::new(item) });
        self.session.dirty = true;
    }

    /// Delete…, answered yes. `seen`: its thread as it was written when that was asked; None: it had none.
    fn delete_row(&mut self, item: Item, asked: Asking, seen: Option<Result<String, String>>) {
        let now = match self.question(&item, asked.label.clone()) {
            Ok(now) => now,
            Err(e) => return self.session.note = e,
        };
        if now.stops() != asked.stops() {
            self.session.note = "what it runs has changed: look again".into();
            return self.ask_delete(item, now);
        }
        let head = self.transcript(&item, now.own.as_ref());
        // (written to since, it is asked again with what stands there now)
        if let (Some(h), Some(Ok(was))) = (&head, &seen) && h.conv.agent != "opencode" && mallee::kept::written(&h.conv).is_ok_and(|is| is != *was) {
            self.session.note = mallee::kept::CHANGED.into();
            return self.ask_delete(item, now);
        }
        let own = now.own.map(|p| (p, matches!(item, Item::Agent(_))));
        match (head, seen) {
            (_, Some(Err(e))) => self.session.note = e,
            (Some(head), Some(Ok(seen))) => self.delete_thread(crate::Leaving { head, subs: now.subs, own }, seen),
            (Some(_), None) => self.session.note = "what it runs has changed: look again".into(),
            (None, _) => {
                self.session.note = "stopped".into();
                self.stop_named(&now.subs, own.as_ref());
            }
        }
    }

    /// What the question named, stopped.
    pub(crate) fn stop_named(&mut self, subs: &[mux::Pane], own: Option<&(mux::Pane, bool)>) {
        // each is tried: one that runs on doesn't keep the others
        let one = |p: &mux::Pane, agents: bool| if agents { sub::end(&sub::folder_of(p), p).map(|_| ()) } else { sub::end_agent(p) };
        let left: Vec<String> = subs.iter().map(|p| (p, true)).chain(own.map(|(p, agents)| (p, *agents))).filter_map(|(p, agents)| one(p, agents).err()).collect();
        if !left.is_empty() { return self.session.note = format!("{} · {}", self.session.note, left.join(" · ")); }
        self.sidebar.panes.retain(|p| own.is_none_or(|(o, _)| o.id != p.id) && !subs.iter().any(|s| s.id == p.id));
    }

    /// J or K: the thread (or section) under the cursor moved by hand, and the sort made Manual.
    pub(super) fn move_by_hand(&mut self, rows: &[Row], at: usize, down: bool) {
        let row = &rows[at];
        // The next row at its depth, if it is one of its kind: a move never leaves its group.
        let next = |want: fn(&Item) -> bool| {
            let found = if down { (at + 1..rows.len()).find(|&i| rows[i].depth <= row.depth) } else { (0..at).rev().find(|&i| rows[i].depth <= row.depth) };
            found.filter(|&i| rows[i].depth == row.depth && want(&rows[i].item)).map(|i| &rows[i].item)
        };
        // A section passes the threads between it and the next, within its project.
        let section = |r: &&Row| matches!(r.item, Item::Section { .. });
        let beside = if down { rows[at + 1..].iter().take_while(|r| r.depth > 0).find(section) }
            else { rows[..at].iter().rev().take_while(|r| r.depth > 0).find(section) };
        let done = match &row.item {
            Item::Section { name, .. } => match beside.map(|r| &r.item) {
                Some(Item::Section { name: other, .. }) => {
                    let (a, b) = if down { (other, name) } else { (name, other) };
                    kept::move_before("sections", a, b).map(drop)
                }
                _ => return,
            },
            // Past one it can't see, it would land where nobody put it.
            Item::Thread { .. } if self.focus().is_some() => Err("Show all worktrees to move a thread".into()),
            Item::Thread { id, .. } if row.depth == 1 => {
                let Some(Item::Thread { id: other, .. }) = next(|i| matches!(i, Item::Thread { .. })) else { return };
                let drawn: Vec<String> = rows.iter().filter(|r| r.depth == 1).filter_map(|r| match &r.item {
                    Item::Thread { id, .. } => Some(id.clone()),
                    _ => None,
                }).collect();
                // Those folded away too, or they would lead as new threads do.
                let mut rest: Vec<_> = self.session.heads.iter().chain(self.sidebar.history.values().flatten()).collect();
                rest.sort_by_key(|h| Reverse(h.conv.active));
                let rest = rest.into_iter().map(|h| h.id.clone()).collect();
                let manual = ListOptions::read().sort == Sort::Manual;
                kept::change("order", |order| *order = by_hand(std::mem::take(order), manual, drawn, rest, (id, other), down))
                    .and_then(|_| ListOptions::change(|o| o.sort = Sort::Manual))
            }
            _ => return,
        };
        if let Err(e) = done { self.session.note = e; }
        self.sidebar.marks = Marks::read();
    }
}

/// A menu's box, over what was drawn and could be clicked there.
pub(super) fn boxed(app: &App, frame: &mut Frame, rect: Rect) {
    app.hits.borrow_mut().retain(|(r, _)| !rect.intersects(*r));
    frame.render_widget(ratatui::widgets::Clear, rect);
    frame.render_widget(ratatui::widgets::Block::bordered().border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(Style::new().fg(Color::Indexed(245))).style(Style::new().bg(view::MENU_BG)), rect);
}

/// The hand order `kept` with one thread moved just past another. Threads not in it yet lead it, as drawn; when
/// the list was in another sort, it is as drawn that they are first put in order.
pub(super) fn by_hand(kept: Vec<String>, manual: bool, drawn: Vec<String>, rest: Vec<String>, (id, past): (&str, &str), down: bool) -> Vec<String> {
    let ordered: HashSet<String> = if manual { kept.iter().cloned().collect() } else { HashSet::new() };
    let new = |ids: Vec<String>| ids.into_iter().filter(|x| !ordered.contains(x)).collect::<Vec<_>>();
    let lists = if manual { [new(drawn), new(rest), kept] } else { [drawn, kept, rest] };
    let mut seen = HashSet::new();
    let mut order: Vec<String> = lists.into_iter().flatten().filter(|x| x != id && seen.insert(x.clone())).collect();
    let at = order.iter().position(|x| x == past).map_or(0, |at| at + usize::from(down));
    order.insert(at, id.to_owned());
    order
}

/// A sidebar menu, and its open submenu to the right of it, at row `y` beside the sidebar's edge
/// (`side`: the edge's column, and whether the menu opens rightwards of it).
pub(super) fn draw_menu(app: &App, frame: &mut Frame, side: (u16, bool), y: u16) {
    let Some(menu) = &app.sidebar.menu else { return };
    let area = frame.area();
    let grey = Style::new().fg(Color::Indexed(245));
    let options = menu.item == Item::Projects;
    let lines = |entries: &[Entry], at: usize| -> Vec<Line<'static>> {
        let checks = entries.iter().any(|e| e.check.is_some());
        let cells = |s: &str| Span::raw(s).width();
        let label = entries.iter().map(|e| cells(&e.label)).max().unwrap_or(0);
        let right = entries.iter().map(|e| cells(&e.right) + e.key.map_or(0, |_| 2)).max().unwrap_or(0);
        let width = 2 + usize::from(checks) * 2 + label + 3 + right + 1;
        entries.iter().enumerate().map(|(i, e)| {
            if e.act == Act::Header && e.label.is_empty() { return Line::styled("─".repeat(width), grey); }
            if e.act == Act::Header { return Line::styled(format!(" {}", e.label), grey.bold()); }
            let mut l = Line::raw(" ");
            if checks { l.push_span(Span::styled(if e.check == Some(true) { "✓ " } else { "  " }, home_key())); }
            let style = if matches!(e.act, Act::Delete) { Style::new().fg(Color::Red) } else { HOME_TEXT };
            l.push_span(Span::styled(e.label.clone(), if i == at { style.bold() } else { style }));
            let tail = [e.key.map(String::from).unwrap_or_default(), e.right.clone()].into_iter()
                .filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
            l.push_span(Span::raw(" ".repeat(width.saturating_sub(l.width() + cells(&tail) + 1))));
            l.push_span(Span::styled(tail, grey));
            if i == at { l = l.style(Style::new().bg(view::HOME_SELECTED)); }
            l
        }).collect()
    };
    let level = menu.sub.as_ref().map(|(act, _)| act);
    let main = app.entries(&menu.item, None);
    let mut first = lines(&main, menu.at);
    if options {
        let key = app.keys.sidebar.hint(&app.keys, KeyCode::Char('o'), "");
        let or = if key.is_empty() { "Esc closes" } else { " or Esc closes" };
        first.push(Line::from(vec![Span::raw(" "), Span::styled(key, home_key()), Span::styled(or, grey)]));
    }
    let mut boxes = vec![(false, first, menu.at)];
    // A name being typed takes the submenu's place.
    if let Some(act) = level.filter(|_| menu.typing.is_none()) {
        let at = menu.sub.as_ref().map_or(0, |(_, at)| *at);
        boxes.push((true, lines(&app.entries(&menu.item, Some(act)), at), at));
    }
    if let Some((act, text)) = &menu.typing {
        let ask = if *act == Act::Rename { "Name" } else { "New section" };
        boxes.push((true, vec![Line::from(vec![Span::styled(format!(" {ask}: "), grey), Span::styled(format!("{text}▏"), HOME_TEXT),
            Span::styled("  Enter keep · Esc", grey)])], 0));
    }
    if let Some(ask) = &menu.asking {
        let mut said: Vec<_> = ask.said.lines().flat_map(|l| view::wrap(l, area.width.saturating_sub(4) as usize)).map(|l| Line::styled(format!(" {l} "), HOME_TEXT)).collect();
        // it can be deleted only once it was looked at
        let not = match app.deleting.as_ref().filter(|d| d.menu).map(|d| &d.seen) { Some(None) => Some(crate::LOOKING), Some(Some(Err(e))) => Some(e.as_str()), _ => None };
        if let Some(why) = not { said.extend(view::wrap(why, area.width.saturating_sub(4) as usize).into_iter().map(|l| Line::styled(format!(" {l} "), grey))); }
        let mut keys = vec![Span::raw(" ")];
        if not.is_none() { keys.extend([Span::styled("Enter", home_key()), Span::styled(" delete · ", grey)]); }
        keys.extend([Span::styled("Esc", home_key()), Span::styled(" keep it", grey)]);
        said.push(Line::from(keys));
        boxes = vec![(false, said, 0)];
    }
    let (edge, rightwards) = side;
    let wide = |lines: &[Line]| (lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 2).min(area.width);
    // Room for the submenu too, so on a narrow screen it never covers its menu.
    let mut all: u16 = boxes.iter().map(|(_, lines, _)| wide(lines)).sum();
    // No room beside it: the submenu has the screen until it is left.
    if all > area.width && let Some(sub) = boxes.pop() {
        all = wide(&sub.1);
        boxes = vec![sub];
    }
    let mut x = if rightwards { edge.min(area.width.saturating_sub(all)) } else { edge.max(all.min(area.width)) };
    let mut top = y;
    for (sub, lines, at) in boxes {
        let w = wide(&lines);
        let h = (lines.len() as u16 + 2).min(area.height);
        // On a short screen the menu scrolls to its cursor.
        let room = h.saturating_sub(2) as usize;
        let skip = (at + 1).saturating_sub(room);
        let left = if rightwards { x.min(area.width.saturating_sub(w)) } else { x.saturating_sub(w) };
        let at_y = top.min(area.height.saturating_sub(h));
        let rect = Rect { x: left, y: at_y, width: w.min(area.width), height: h };
        boxed(app, frame, rect);
        for (i, line) in lines.into_iter().enumerate().skip(skip).take(room) {
            let ly = at_y + 1 + (i - skip) as u16;
            put(frame, left + 1, ly, w - 2, line);
            hit(app, left + 1, ly, w - 2, 1, Hit::SideMenu(sub, i));
        }
        // The submenu opens beside its entry.
        let open = if menu.sub.is_some() { menu.at } else { 0 };
        top = at_y + 1 + open.saturating_sub(skip) as u16;
        x = if rightwards { left + w } else { left };
    }
}
