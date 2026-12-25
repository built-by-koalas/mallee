//! The opt-in terminal frame. Only focus, the sidebar cursor and hit targets live here.
use crate::{App, Overlay, pages, view};
use mallee::api::{
    Backend, Command, Reply,
    actions::{Action as Shortcut, Menu as KeyMenu, Where},
    panes::{Action, Page, PaneSide, Panes, Tab},
    side::{Group, Kind, Row, State},
};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind},
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
};
use std::{sync::mpsc, time::Duration};

enum Request {
    Refresh,
    Place(bool, u8),
    Change(Action),
    Group(Group),
    Fold(String, bool),
}
struct Snapshot {
    rows: Vec<Row>,
    panes: Panes,
    actions: Vec<Shortcut>,
}
struct Worker {
    checkout: String,
    send: mpsc::Sender<Request>,
    receive: mpsc::Receiver<Result<Snapshot, String>>,
}
impl Worker {
    fn start(checkout: String) -> Self {
        let (send, requests) = mpsc::channel();
        let (updates, receive) = mpsc::channel();
        let root = checkout.clone();
        std::thread::spawn(move || {
            let mut backend = match Backend::open(std::path::Path::new(&root)) {
                Ok(b) => b,
                Err(e) => {
                    let _ = updates.send(Err(e));
                    return;
                }
            };
            let (mut right, mut sides) = (false, 1);
            let mut request = Request::Refresh;
            loop {
                let result = (|| {
                    let panes = match request {
                        Request::Change(action) => backend.pane_action(&root, action)?,
                        other => {
                            match other {
                                Request::Place(r, n) => {
                                    right = r;
                                    sides = n;
                                }
                                Request::Group(g) => {
                                    backend.execute(Command::SideSet { group: Some(g), fold: None })?;
                                }
                                Request::Fold(id, fold) => {
                                    backend.execute(Command::SideSet { group: None, fold: Some((id, fold)) })?;
                                }
                                _ => {}
                            }
                            backend.panes(&root, None)?.0
                        }
                    };
                    let Reply::Side(rows) = backend.execute(Command::Side { group: None })? else {
                        return Err("Expected sidebar rows.".into());
                    };
                    let thread = match current(&panes.left) {
                        Some(Tab::Thread(t)) => Some(t.clone()),
                        _ => None,
                    };
                    let tab = current(if right && panes.right_open { &panes.right } else { &panes.left }).cloned();
                    let actions = backend.actions(&Where { checkout: root.clone(), thread, tab, sides, room: None })?;
                    Ok(Snapshot { rows, panes, actions })
                })();
                if updates.send(result).is_err() {
                    break;
                }
                request = match requests.recv_timeout(Duration::from_secs(2)) {
                    Ok(r) => r,
                    Err(mpsc::RecvTimeoutError::Timeout) => Request::Refresh,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
            }
        });
        Self { checkout, send, receive }
    }
}
#[derive(Clone)]
enum Target {
    Search,
    Inbox,
    Koala,
    Row(usize),
    Tool(Page),
    Settings,
    Open(Tab),
    Close(Tab),
    Add(bool),
}
#[derive(Default)]
pub(super) struct Window {
    worker: Option<Worker>,
    data: Option<Snapshot>,
    hidden: bool,
    pub(super) begin: bool,
    cursor: Option<usize>,
    offset: usize,
    right: bool,
    picker: Option<usize>,
    targets: Vec<(Rect, Target)>,
    side_width: u16,
    right_x: Option<u16>,
    place: (bool, u8),
    left_insert: Option<(std::time::Instant, String)>,
    menu_offset: usize,
    menu_end: usize,
    buttons: Vec<(Rect, usize)>,
}
fn current(side: &PaneSide) -> Option<&Tab> {
    let pane = side.panes.get(side.front as usize)?;
    pane.tabs.get(pane.current as usize)
}
fn page_kind(t: &Tab) -> Option<pages::Kind> {
    use pages::Kind as K;
    Some(match t {
        Tab::Run { run } => K::Run(run.clone()),
        Tab::Note { name } => K::Note(name.clone(), None),
        Tab::Page { page } => match page {
            Page::Apps | Page::App(_) => K::Apps,
            Page::Machines => K::Machines,
            Page::Notes => K::Notes,
            Page::Designs => K::Designs,
            Page::Inbox => K::Inbox,
            Page::Usage => K::Usage,
            _ => return None,
        },
        _ => return None,
    })
}
const TOOLS: [Page; 6] = [Page::Inbox, Page::Notes, Page::Apps, Page::Designs, Page::Machines, Page::Usage];
fn mark(state: Option<State>) -> &'static str {
    match state {
        Some(State::Asks) => "◆ ",
        Some(State::Working) => "● ",
        Some(State::Done) => "✓ ",
        Some(State::Failed) => "✕ ",
        Some(State::Stopped) => "■ ",
        _ => "",
    }
}
fn label(tab: &Tab, rows: &[Row]) -> String {
    match tab {
        Tab::Thread(t) => {
            let row = rows.iter().find(|r| r.thread.as_ref() == Some(t));
            format!(
                "{} {}{}",
                mallee::icons::of(&t.agent).mark,
                mark(row.and_then(|r| r.state)),
                row.map_or(t.id.as_str(), |r| r.name.as_str())
            )
        }
        Tab::Chooser => "New tab".into(),
        Tab::Begin { .. } => "+ New thread".into(),
        Tab::Terminal { .. } => "$ Terminal".into(),
        Tab::File { path } => path.clone(),
        Tab::Design { name } => format!("⧉ {name}"),
        Tab::Note { name } => format!("≡ {name}"),
        Tab::Step { step, .. } => step.clone(),
        Tab::Setup { app } => app.clone(),
        Tab::Run { run } => format!("▦ {run}"),
        Tab::Page { page } => match page_kind(tab) {
            Some(k) => {
                let (sign, name) = k.tab();
                format!("{sign} {name}")
            }
            None => format!("{page:?}"),
        },
    }
}
impl App {
    pub(super) fn uses_frame(&self) -> bool {
        self.layout.new_layout
            && !self.dash
            && self.overlay == Overlay::None
            && self.review.is_none()
            && self.right.is_none()
            && self.page.as_ref().is_none_or(|(k, _)| {
                self.frame.right && !matches!(k, pages::Kind::Settings | pages::Kind::Welcome | pages::Kind::SignIn)
            })
    }
    pub(super) fn frame_tick(&mut self) {
        if !self.layout.new_layout {
            if self.frame.worker.is_some() {
                self.frame = Window::default();
            }
            return;
        }
        let checkout = self.checkout().to_string_lossy().into_owned();
        if self.frame.worker.as_ref().is_none_or(|w| w.checkout != checkout) {
            self.frame =
                Window { worker: Some(Worker::start(checkout)), hidden: !self.layout.sidebar_open, ..Default::default() };
        }
        while let Some(reply) = self.frame.worker.as_ref().and_then(|w| w.receive.try_recv().ok()) {
            self.session.dirty = true;
            let data = match reply {
                Ok(d) => d,
                Err(e) => {
                    self.session.note = e;
                    continue;
                }
            };
            let changed = self.frame.data.as_ref().is_none_or(|old| old.panes != data.panes);
            if changed && self.uses_frame() {
                if !data.panes.right_open {
                    if self.frame.right && !self.leave_page() {
                        continue;
                    }
                    self.frame.right = false;
                    self.frame.picker = None;
                } else if let Some(kind) = current(&data.panes.right).and_then(page_kind) {
                    if self.page.as_ref().map(|(k, _)| k) == Some(&kind) || self.open_page(&kind) {
                        self.frame.picker = None;
                        self.frame.right = true
                    }
                } else {
                    self.frame.picker.get_or_insert(0);
                    self.frame.right = true;
                }
            }
            self.frame.data = Some(data);
        }
        let (side, left) = dimensions(self.cols, self.layout.sidebar_width, self.frame.hidden, true);
        let place = (self.frame.right, if left + side < self.cols { 2 } else { 1 });
        if self.frame.place != place {
            self.frame.place = place;
            self.request_frame(Request::Place(place.0, place.1));
        }
    }
    fn request_frame(&self, r: Request) {
        if let Some(worker) = &self.frame.worker {
            let _ = worker.send.send(r);
        }
    }
    fn frame_sidebar(&mut self, show: bool) {
        if self.frame.hidden == show {
            if let Err(e) = self.change_layout(|l| l.sidebar_open = show) {
                self.session.note = e;
                return;
            }
            self.frame.hidden = !show;
        }
    }

    fn frame_begin(&mut self, dir: String) {
        if !self.leave_page() || !self.leave_thread() {
            return;
        }
        self.frame.begin = true;
        self.switch_to = Some((dir.into(), None, None));
    }
    fn frame_choose(&mut self, target: Target) {
        let send = |app: &Self, a| app.request_frame(Request::Change(a));
        self.session.dirty = true;
        self.frame.cursor = None;
        match target {
            Target::Search => self.open_palette(),
            Target::Inbox => self.frame_choose(Target::Tool(Page::Inbox)),
            Target::Koala => self.koala_agent(),
            Target::Settings => {
                self.open_page(&pages::Kind::Settings);
            }
            Target::Tool(page) => self.frame_choose(Target::Open(Tab::Page { page })),
            Target::Close(tab) => {
                if self.frame.right
                    && self.frame.data.as_ref().is_some_and(|d| current(&d.panes.right) == Some(&tab))
                    && !self.leave_page()
                {
                    return;
                }
                send(self, Action::Close { tab })
            }
            Target::Open(tab) => {
                if let Tab::Thread(t) = &tab {
                    if !self.leave_page() {
                        return;
                    }
                    self.frame.right = false;
                    if !self.session.conv.as_ref().is_some_and(|c| c.id == t.id && c.agent == t.agent) {
                        if self.session.heads.iter().any(|h| h.id == t.id && h.agent == t.agent) {
                            self.take_up(&t.id, false)
                        } else {
                            self.open_checkout(t.cwd.clone().into(), Some(t.id.clone()))
                        }
                    }
                    if t.cwd != self.checkout().to_string_lossy() {
                        return;
                    }
                } else {
                    self.frame.picker = None;
                    self.frame.right = true;
                    if let Some(k) = page_kind(&tab)
                        && !self.open_page(&k)
                    {
                        return;
                    }
                }
                send(self, Action::Open { tab })
            }
            Target::Add(false) => self.frame_begin(self.checkout().to_string_lossy().into_owned()),
            Target::Add(true) => {
                if !self.leave_page() {
                    return;
                }
                self.frame.picker = Some(0);
                self.frame.right = true;
                send(self, Action::Right { open: true })
            }
            Target::Row(i) => {
                let Some(row) = self.frame.data.as_ref().and_then(|d| d.rows.get(i)).cloned() else {
                    return;
                };
                match row.kind {
                    Kind::Thread => {
                        if let Some(t) = row.thread {
                            self.frame_choose(Target::Open(Tab::Thread(t)))
                        }
                    }
                    Kind::Run => self.frame_choose(Target::Open(Tab::Run { run: row.id.trim_start_matches("run:").into() })),
                    Kind::New => self.frame_begin(row.project),
                    Kind::Design => self.frame_choose(Target::Tool(Page::Designs)),
                    Kind::Note => self.frame_choose(Target::Tool(Page::Notes)),
                    _ => {
                        self.frame.cursor =
                            Some(3 + self.frame.data.as_ref().unwrap().rows[..i].iter().filter(|r| !r.hidden).count());
                        self.request_frame(Request::Fold(row.id, !row.folded))
                    }
                }
            }
        }
    }
    pub(super) fn frame_read(&mut self) {
        self.enter_nav();
        self.frame.left_insert = Some((std::time::Instant::now(), self.session.pane()));
    }
    fn frame_read_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if !self.layout.vim_keys || self.nav.as_ref().is_none_or(|n| n.finding.is_some() || n.anchor.is_some()) {
            return false;
        }
        let second = self.frame.left_insert.take();
        if !key.modifiers.is_empty() {
            return false;
        }
        match key.code {
            Esc if second.is_some_and(|(at, pane)| at.elapsed() < Duration::from_secs(1) && pane == self.session.pane())
                && (self.session.working() || self.session.passing()) =>
            {
                self.session.interrupt();
            }
            Char(' ') => self.leader = true,
            Char('?') => self.leader_key('?'),
            Char('/') => self.open_palette(),
            Char('q') => {
                if let Some(t) = self.frame.data.as_ref().and_then(|d| current(&d.panes.left)) {
                    self.frame_choose(Target::Close(t.clone()))
                }
            }
            Char('j') | Down if self.nav.as_ref().is_some_and(|n| n.at + 1 >= self.shown.len()) => {}
            _ => return false,
        }
        self.session.dirty = true;
        true
    }
    pub(super) fn frame_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if !self.uses_frame() || self.frame.data.is_none() {
            return false;
        }
        let data = self.frame.data.as_ref().unwrap();
        if self.prefix || self.leader {
            use ratatui::crossterm::event::KeyModifiers;
            if matches!(key.code, Up | Down) && self.frame.menu_end > 0 {
                self.frame.menu_offset = if key.code == Up {
                    self.frame.menu_offset.saturating_sub(1)
                } else {
                    (self.frame.menu_offset + 1).min(self.frame.menu_end)
                };
                self.session.dirty = true;
                return true;
            }
            let menu = if self.prefix { KeyMenu::Q } else { KeyMenu::Space };
            let code = if key.modifiers.contains(KeyModifiers::SHIFT) {
                match key.code {
                    Char('5') => Char('%'),
                    Char(';') => Char(':'),
                    Char('\\') => Char('|'),
                    Char(c) => Char(c.to_ascii_uppercase()),
                    k => k,
                }
            } else {
                key.code
            };
            let name = mallee::keys::label((code, key.modifiers - KeyModifiers::SHIFT));
            let number = if self.prefix { name.parse::<usize>().ok().filter(|n| (1..=9).contains(n)) } else { None };
            let hit = data.actions.iter().position(|a| {
                let key = if a.menu == KeyMenu::None {
                    if a.id.starts_with("pane.") != self.prefix {
                        return false;
                    }
                    format!("{} {name}", a.leader)
                } else if a.menu != menu {
                    return false;
                } else if number.is_some() {
                    "1–9".to_owned()
                } else {
                    name.clone()
                };
                a.key == key || a.aliases.contains(&key)
            });
            self.end_menu();
            if code != Esc {
                if let Some(i) = hit {
                    self.run_shortcut(i, number)
                } else {
                    self.session.note = format!("Nothing on {name}. Ctrl+Z then ? lists the keys.")
                }
            }
        } else if !self.frame.right && self.frame.cursor.is_none() && self.nav.is_some() {
            return self.frame_read_key(key);
        } else if self.keys.starts_workspace(key) || self.keys.starts_panes(key) {
            return false;
        } else if key.code == Char('l') && key.modifiers.contains(ratatui::crossterm::event::KeyModifiers::CONTROL) {
            self.frame_choose(Target::Inbox);
        } else if let Some(at) = self.frame.cursor {
            let items = side_items(&data.rows);
            let end = items.len() - 1;
            let i = at.min(end);
            match key.code {
                Char('j') | Down => self.frame.cursor = Some((i + 1).min(end)),
                Char('k') | Up => self.frame.cursor = Some(i.saturating_sub(1)),
                Char('g') => self.frame.cursor = Some(0),
                Char('G') => self.frame.cursor = Some(end),
                Esc => self.frame.cursor = None,
                Enter | Char('l') | Right => self.frame_choose(items[i].clone()),
                Char('h') | Left => {
                    if let Target::Row(n) = items[i] {
                        let row = &data.rows[n];
                        if !row.folded && matches!(row.kind, Kind::Heading | Kind::Project | Kind::More | Kind::Worktree) {
                            self.frame_choose(items[i].clone())
                        } else if let Some(j) =
                            items[..i].iter().rposition(|t| matches!(t,Target::Row(m) if data.rows[*m].depth<row.depth))
                        {
                            self.frame.cursor = Some(j)
                        }
                    }
                }
                _ => {
                    return !key.modifiers.contains(ratatui::crossterm::event::KeyModifiers::CONTROL);
                }
            }
        } else if self.frame.right && key.code == Esc && self.page.as_ref().is_none_or(|(_, p)| !p.unsaved()) {
            if self.leave_page() {
                self.frame.right = false;
                self.frame.picker = None;
                self.request_frame(Request::Change(Action::Right { open: false }));
            }
        } else if self.frame.right
            && key.code == Char('q')
            && self.frame.picker.is_none()
            && self.page.as_ref().is_none_or(|(_, p)| !p.unsaved())
        {
            if let Some(t) = current(&data.panes.right) {
                self.frame_choose(Target::Close(t.clone()))
            }
        } else if let Some(i) = self.frame.picker {
            match key.code {
                Up | Char('k') => self.frame.picker = Some(i.saturating_sub(1)),
                Down | Char('j') => self.frame.picker = Some((i + 1).min(TOOLS.len() - 1)),
                Enter => self.frame_choose(Target::Tool(TOOLS[i].clone())),
                _ => {
                    return !key.modifiers.contains(ratatui::crossterm::event::KeyModifiers::CONTROL);
                }
            }
        } else {
            return false;
        }
        self.session.dirty = true;
        true
    }
    fn end_menu(&mut self) {
        self.prefix = false;
        self.leader = false;
        self.frame.buttons.clear();
        self.frame.menu_offset = 0;
        self.frame.menu_end = 0;
        self.session.dirty = true;
    }
    fn run_shortcut(&mut self, index: usize, number: Option<usize>) {
        let Some(data) = self.frame.data.as_ref() else { return };
        let Some(a) = data.actions.get(index) else { return };
        if let Some(reason) = &a.blocked {
            self.session.note = reason.clone();
            return;
        }
        let side = if self.frame.right { &data.panes.right } else { &data.panes.left };
        match a.id.as_str() {
            "pane.sidebar" | "workspace.sidebar" => {
                self.frame_sidebar(self.frame.hidden);
                self.frame.cursor = None;
            }
            "pane.enter_sidebar" | "workspace.enter_sidebar" => {
                self.frame_sidebar(true);
                self.frame.cursor = Some(0);
            }
            "workspace.conversations" | "workspace.projects" => {
                let group = if a.id == "workspace.projects" { Group::Project } else { Group::State };
                self.frame_sidebar(true);
                self.request_frame(Request::Group(group));
            }
            "workspace.inbox" => self.frame_choose(Target::Inbox),
            "workspace.usage" => self.frame_choose(Target::Tool(Page::Usage)),
            "workspace.find" | "pane.commands" => self.open_palette(),
            "pane.all_documents" => self.frame_choose(Target::Add(true)),
            "pane.new_tab" => self.frame_choose(Target::Add(self.frame.right)),
            "pane.close_document" => {
                if let Some(t) = current(side) {
                    self.frame_choose(Target::Close(t.clone()))
                }
            }
            "pane.next_tab" | "pane.previous_tab" | "pane.number" | "pane.last_tab" => {
                let Some(p) = side.panes.get(side.front as usize) else {
                    self.session.note = "Open a tab first.".into();
                    return;
                };
                let count = p.tabs.len();
                let next = match a.id.as_str() {
                    "pane.number" => number.unwrap_or(1) - 1,
                    "pane.last_tab" => count - 1,
                    "pane.next_tab" => (p.current as usize + 1) % count,
                    _ => (p.current as usize + count - 1) % count,
                };
                if let Some(t) = p.tabs.get(next) {
                    self.frame_choose(Target::Open(t.clone()))
                } else {
                    self.session.note = "There’s no tab there.".into()
                }
            }
            "workspace.right_sidebar" => {
                let open = !self.frame.right;
                let kind = current(&data.panes.right).and_then(page_kind);
                if !open && !self.leave_page() {
                    return;
                }
                if open {
                    if let Some(k) = kind {
                        if !self.open_page(&k) {
                            return;
                        }
                    } else {
                        self.frame.picker = Some(0)
                    }
                } else {
                    self.frame.picker = None
                }
                self.frame.right = open;
                self.request_frame(Request::Change(Action::Right { open }));
            }
            "pane.shortcuts" => self.leader_key('?'),
            "pane.worktrees" => self.leader_key('w'),
            "pane.focus_tree" => self.leader_key('f'),
            "pane.terminal" => self.leader_key('o'),
            "pane.read" => self.enter_nav(),
            "pane.browse_files" => self.document_key('g'),
            "pane.split_terminal" => self.terminal_key('T'),
            "pane.new_shell" | "workspace.shell" => self.terminal_key('C'),
            id => {
                let name = id.trim_start_matches("workspace.").replace('_', "-");
                if let Some(c) = mallee::keys::workspace_action(&name) {
                    self.leader_key(c)
                } else {
                    self.session.note = format!("{} isn’t available in this view yet.", a.name)
                }
            }
        }
    }
    pub(super) fn frame_mouse(&mut self, event: MouseEvent) -> bool {
        if self.uses_frame() && (self.prefix || self.leader) {
            match event.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    let hit =
                        self.frame.buttons.iter().find(|(r, _)| r.contains((event.column, event.row).into())).map(|(_, i)| *i);
                    self.end_menu();
                    if let Some(i) = hit {
                        self.run_shortcut(i, None)
                    }
                }
                MouseEventKind::ScrollUp => self.frame.menu_offset = self.frame.menu_offset.saturating_sub(1),
                MouseEventKind::ScrollDown => self.frame.menu_offset = (self.frame.menu_offset + 1).min(self.frame.menu_end),
                _ => {}
            }
            self.session.dirty = true;
            return true;
        }
        if !self.uses_frame()
            || self.address.is_some()
            || self.stop.is_some()
            || self.halting.is_some()
            || self.help.is_some()
            || self.layout_edit.is_some()
            || self.prefix
            || self.leader
        {
            return false;
        }
        if event.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some((_, target)) =
                self.frame.targets.iter().rev().find(|(area, _)| area.contains((event.column, event.row).into()))
        {
            self.frame_choose(target.clone());
            return true;
        }
        if matches!(event.kind, MouseEventKind::ScrollDown | MouseEventKind::ScrollUp) {
            let down = event.kind == MouseEventKind::ScrollDown;
            if event.column < self.frame.side_width {
                self.frame.offset = if down { self.frame.offset + 3 } else { self.frame.offset.saturating_sub(3) };
                self.session.dirty = true;
                return true;
            }
            if self.frame.right_x.is_some_and(|x| event.column >= x) {
                self.page_scroll(down);
                return true;
            }
        }
        false
    }
}
fn side_items(rows: &[Row]) -> Vec<Target> {
    let mut items = vec![Target::Search, Target::Inbox, Target::Koala];
    items.extend(rows.iter().enumerate().filter(|(_, r)| !r.hidden).map(|(i, _)| Target::Row(i)));
    items.extend([Page::Notes, Page::Apps, Page::Designs, Page::Machines].map(Target::Tool));
    items.push(Target::Settings);
    items
}

const RULE: Style = Style::new().fg(Color::Indexed(240));
fn line(f: &mut Frame, x: u16, y: u16, w: u16, text: &str, style: Style) {
    view::put(f, x, y, w, Line::styled(view::cut(text, w as usize), style));
}
fn divider(f: &mut Frame, x: u16) {
    for y in 0..f.area().height {
        line(f, x, y, 1, "│", RULE)
    }
}
fn dimensions(width: u16, custom: u16, hide: bool, right: bool) -> (u16, u16) {
    let sidebar = if hide || width < 110 {
        0
    } else if custom > 0 {
        custom.min(width - 61) + 1
    } else if width >= 190 {
        48
    } else if width >= 170 {
        43
    } else {
        37
    };
    let room = width - sidebar;
    let left = if right && room >= 110 { (room * 2 / 5).max(46) } else { room };
    (sidebar, left)
}
fn sidebar(window: &mut Window, f: &mut Frame, width: u16) {
    let Some(data) = &window.data else { return };
    let h = f.area().height;
    line(f, 1, 0, width - 1, "Mallee", view::HOME_TEXT.bold());
    line(f, 0, 1, width, &"─".repeat(width.into()), RULE);
    line(f, 0, h - 7, width, &"─".repeat(width.into()), RULE);
    let items = side_items(&data.rows);
    let room = (h - 14) as usize;
    let end = items.len() - 5;
    if let Some(i) = window.cursor
        && (3..end).contains(&i)
    {
        window.offset = window.offset.min(i - 3).max((i - 2).saturating_sub(room))
    }
    window.offset = window.offset.min((end - 3).saturating_sub(room));
    line(
        f,
        1,
        6,
        width - 1,
        if data.rows.first().is_some_and(|r| r.kind == Kind::Heading) { "THREADS" } else { "PROJECTS" },
        view::HOME_META,
    );
    let waiting = data.rows.iter().filter(|r| r.kind == Kind::Thread && r.state == Some(State::Asks)).count();
    for (i, target) in items.into_iter().enumerate() {
        let y = if i < 3 {
            i as u16 + 2
        } else if i >= end {
            h - 6 + (i - end) as u16
        } else if (3 + window.offset..3 + window.offset + room).contains(&i) {
            7 + (i - 3 - window.offset) as u16
        } else {
            continue;
        };
        let mut selected = false;
        let mut style = Style::new();
        let text = match &target {
            Target::Search => "⌕ Search".into(),
            Target::Inbox => "⌸ Inbox".into(),
            Target::Koala => "⚇ koala".into(),
            Target::Row(n) => {
                let r = &data.rows[*n];
                selected = matches!(current(&data.panes.left),Some(Tab::Thread(t)) if Some(t)==r.thread.as_ref());
                let icon = match r.kind {
                    Kind::Thread => mallee::icons::of(r.agent.as_deref().unwrap_or("")).mark,
                    Kind::Run => "▦",
                    Kind::Design => "⧉",
                    Kind::Note => "≡",
                    Kind::New => "+",
                    _ => {
                        style = view::HOME_TEXT.bold();
                        if r.folded { "▸" } else { "▾" }
                    }
                };
                let mut text = format!("{}{icon} {}{}", " ".repeat(r.depth.into()), mark(r.state), r.name);
                if !r.note.is_empty() {
                    let room = (width as usize).saturating_sub(3 + Span::raw(&r.note).width());
                    text = view::cut(&text, room);
                }
                text
            }
            Target::Tool(p) => label(&Tab::Page { page: p.clone() }, &data.rows),
            Target::Settings => "⚙ Settings".into(),
            _ => continue,
        };
        if selected || window.cursor == Some(i) {
            style = style.bg(view::HOME_SELECTED);
            f.buffer_mut().set_style(Rect::new(0, y, width, 1), style);
            line(f, 0, y, 1, "▌", view::home_key().bg(view::HOME_SELECTED));
        }
        line(f, 1, y, width - 2, &text, style);
        if let Target::Row(n) = &target {
            let r = &data.rows[*n];
            if !r.note.is_empty() {
                let end = Span::raw(&r.note).width().min((width / 2) as usize) as u16;
                let x = if r.kind == Kind::Worktree {
                    (Span::raw(&text).width() as u16 + 2).min(width - end - 1)
                } else {
                    width - end - 1
                };
                line(f, x, y, end, &r.note, view::HOME_META)
            }
        }
        if i == 0 {
            line(f, width - 4, y, 3, "⌃K", view::HOME_META)
        }
        if i == 1 && waiting > 0 {
            line(f, width - 7, y, 6, &format!("◆ {waiting}"), Style::new().yellow())
        }
        window.targets.push((Rect::new(0, y, width, 1), target));
    }
    if window.cursor.is_some() {
        line(f, 1, h - 1, width - 1, "j k move  Enter open  Esc back", view::HOME_META)
    }
}
fn tabs(window: &mut Window, f: &mut Frame, x: u16, w: u16, right: bool) {
    let Some(data) = &window.data else { return };
    let side = if right { &data.panes.right } else { &data.panes.left };
    let pane = side.panes.get(side.front as usize);
    line(f, x, 1, w, &"─".repeat(w as usize), RULE);
    let mut at = x + 2;
    if let Some(p) = pane {
        let available = w.saturating_sub(8);
        let span = (available / p.tabs.len().max(1) as u16).clamp(12, 38).min(available);
        let count = (available / span.max(1)).max(1) as usize;
        let start = (p.current as usize + 1).saturating_sub(count);
        if start > 0 {
            line(f, x, 0, 1, "‹", RULE)
        }
        for (i, tab) in p.tabs.iter().enumerate().skip(start).take(count) {
            let selected = i == p.current as usize;
            let name = view::cut(&label(tab, &data.rows), span.saturating_sub(4) as usize);
            let len = Span::raw(&name).width() as u16;
            line(f, at, 0, len, &name, if selected { view::HOME_TEXT.bold() } else { view::HOME_META });
            window.targets.push((Rect::new(at, 0, len, 2), Target::Open(tab.clone())));
            at += len;
            if selected {
                let style = if window.right == right && window.cursor.is_none() { view::home_key() } else { RULE };
                line(f, at - len - 1, 1, len + 4, &"━".repeat((len + 4) as usize), style);
                line(f, at + 1, 0, 1, "×", view::HOME_META);
                window.targets.push((Rect::new(at + 1, 0, 1, 1), Target::Close(tab.clone())));
                at += 2;
            }
            at += 3;
        }
        if p.tabs.len() > start + count {
            line(f, x + w - 1, 0, 1, "›", RULE)
        }
    }
    at = at.min(x + w - 3);
    line(f, at, 0, 1, "+", view::HOME_META);
    window.targets.push((Rect::new(at - 1, 0, 3, 1), Target::Add(right)));
}
pub(super) fn draw(app: &mut App, f: &mut Frame) {
    let Rect { width: w, height: h, .. } = f.area();
    app.frame.targets.clear();
    if w < 60 || h < 18 {
        return line(f, 0, 0, w, "Make the window at least 60 by 18.", view::HOME_META);
    }
    let open = app.frame.data.as_ref().is_some_and(|d| d.panes.right_open);
    let (side, left) = dimensions(w, app.layout.sidebar_width, app.frame.hidden, open);
    let split = left < w - side;
    let cover = side == 0 && app.frame.cursor.is_some();
    app.frame.side_width = if cover { w } else { side };
    app.frame.right_x = None;
    if cover {
        return sidebar(&mut app.frame, f, w);
    }
    if side > 0 {
        sidebar(&mut app.frame, f, side - 1);
        divider(f, side - 1)
    }
    if !open || split || !app.frame.right {
        let page = app.page.take();
        let old_left = std::mem::take(&mut app.left);
        let start = app.hits.borrow().len();
        let (buffer, cursor) = view::off_screen(left, h, |inner| view::screen(app, inner));
        app.left = old_left;
        app.page = page;
        view::paste(f, Rect::new(side, 0, left, h), &buffer);
        for (r, _) in app.hits.borrow_mut().iter_mut().skip(start) {
            r.x += side;
            if r.y < 2 {
                r.width = 0
            }
        }
        for (r, _) in app.rows.borrow_mut().iter_mut() {
            r.x += side
        }
        if !app.frame.right
            && app.frame.cursor.is_none()
            && let Some(pos) = cursor
            && pos.y > 1
        {
            f.set_cursor_position((pos.x + side, pos.y))
        }
    }
    if open && (split || app.frame.right) {
        let x = if split { side + left + 1 } else { side };
        if split {
            divider(f, x - 1)
        }
        app.frame.right_x = Some(x);
        let width = w - x;
        if let Some(i) = app.frame.picker {
            for (n, page) in TOOLS.iter().enumerate() {
                let name = label(&Tab::Page { page: page.clone() }, &[]);
                let y = 3 + n as u16;
                line(f, x + 2, y, width - 4, &name, if n == i { view::home_key().bold() } else { view::HOME_TEXT });
                app.frame.targets.push((Rect::new(x, y, width, 1), Target::Tool(page.clone())));
            }
        } else if app.page.is_some() {
            pages::draw(app, f, Rect::new(x + 2, 3, width - 4, h - 4))
        }
        line(
            f,
            x + 2,
            h - 1,
            width - 3,
            if app.layout.hints && app.frame.picker.is_none() && width >= 61 {
                "↑↓ choose  Enter open  Esc back to the agent  q close tab"
            } else if app.layout.hints && width >= 47 {
                "↑↓ choose  Enter open  Esc back to the agent"
            } else {
                "Esc back to the agent"
            },
            view::HOME_META,
        );
    }
    for y in 0..2 {
        line(f, side, y, w - side, &" ".repeat((w - side) as usize), Style::new())
    }
    let single = open && !split;
    let tw = if single { left / 2 } else { left };
    tabs(&mut app.frame, f, side, tw, false);
    if open {
        let x = side + tw;
        line(f, x, 0, 1, "│", RULE);
        line(f, x, 1, 1, "│", RULE);
        tabs(&mut app.frame, f, x + 1, w - x - 1, true);
    }
}
#[test]
fn frame_sizes() {
    assert_eq!(dimensions(200, 0, false, true), (48, 60));
    assert_eq!(dimensions(120, 0, false, true), (37, 83));
    assert_eq!(dimensions(80, 0, false, true), (0, 80));
    assert_eq!(dimensions(170, 0, false, true), (43, 50));
    assert_eq!(dimensions(120, 0, true, true), (0, 48));
}

pub(super) fn menu(app: &mut App, f: &mut Frame) {
    let Rect { width, height, .. } = f.area();
    if width < 60 || height < 18 {
        return;
    }
    let window = &mut app.frame;
    let Some(data) = window.data.as_ref() else { return };
    let menu = if app.prefix { KeyMenu::Q } else { KeyMenu::Space };
    let mut groups: Vec<(&str, Vec<(usize, &Shortcut)>)> = Vec::new();
    for (index, a) in data.actions.iter().enumerate().filter(|(_, a)| a.menu == menu) {
        if groups.last().is_none_or(|g| g.0 != a.group) {
            groups.push((&a.group, Vec::new()))
        }
        groups.last_mut().unwrap().1.push((index, a));
    }
    if groups.is_empty() {
        return;
    }
    let cols = groups.len().min((width / 30) as usize);
    let col = width / cols as u16;
    let rows = |chunk: &[(&str, Vec<(usize, &Shortcut)>)]| chunk.iter().map(|g| g.1.len()).max().unwrap_or(0) + 2;
    let total = groups.chunks(cols).map(rows).sum::<usize>() - 1;
    let room = total.min(height as usize * 2 / 3 - 2);
    let y = height - room as u16 - 2;
    window.menu_end = total - room;
    window.menu_offset = window.menu_offset.min(window.menu_end);
    window.buttons.clear();
    let area = Rect::new(0, y, width, height - y);
    f.render_widget(ratatui::widgets::Clear, area);
    f.buffer_mut().set_style(area, Style::default().bg(view::MENU_BG));
    line(f, 0, y, width, &"─".repeat(width as usize), RULE);
    let mut top = 0;
    for chunk in groups.chunks(cols) {
        for (column, (name, items)) in chunk.iter().enumerate() {
            let x = column as u16 * col + 2;
            for row in 0..=items.len() {
                let Some(at) = (top + row).checked_sub(window.menu_offset).filter(|n| *n < room) else {
                    continue;
                };
                let py = y + 1 + at as u16;
                if row == 0 {
                    line(f, x, py, col - 2, name, view::HOME_META.bold());
                    continue;
                }
                let (index, item) = items[row - 1];
                let muted = item.blocked.is_some();
                let key = match item.key.as_str() {
                    "Space" => "␣",
                    "Enter" => "⏎",
                    other => other,
                };
                line(f, x, py, 5, key, if muted { view::HOME_META } else { view::home_key().bold() });
                line(f, x + 5, py, col - 7, &item.name, if muted { view::HOME_META } else { view::HOME_TEXT });
                window.buttons.push((Rect::new(x, py, col - 2, 1), index));
            }
        }
        top += rows(chunk);
    }
    line(f, 2, height - 1, width - 2, if window.menu_end > 0 { "Esc close  ↑ ↓ scroll" } else { "Esc close" }, view::HOME_META);
}
