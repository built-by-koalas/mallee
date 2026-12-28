//! The opt-in terminal frame. Only focus, the sidebar cursor and hit targets live here.
mod begin;
mod panels;
mod around;
mod program;
mod tasks;
mod usage;
mod picker;
mod focus;
mod decision;
mod jobs;
mod changes;
mod documents;
mod runs;
mod builder;
use mallee::api::{actions::Focus, offers::PaneSide as OfferSide};
use mallee::api::offers::{Offer, Opens};
use crate::{App, Overlay, pages, view};
use mallee::api::{
    Backend, Command, Reply, Terminal,
    actions::{Action as Shortcut, Menu as KeyMenu, Where},
    panes::{Action, Page, Pane, PaneSide, Panes, Room, Split, Tab},
    side::{Group, Kind, Row, State},
    story::{Body, Item, Of, Part},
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
    Run(Box<runs::Work>, mpsc::Sender<Result<runs::ResultOf, String>>),
    Revision(Option<(Tab,i64)>),
    Refresh,
    Answer(Box<Command>),
    Preview(String, bool, mpsc::Sender<Vec<Line<'static>>>),
    Import(String, u64, mpsc::Sender<Result<Reply, String>>),
    Cover(bool),
    Execute(Box<Command>, mpsc::Sender<Result<Reply, String>>),
    Mode(String),
    Place(bool, u16, u16),
    Shell,
    List(OfferSide, mpsc::Sender<Result<Vec<Offer>, String>>),
    Launch(Opens),
    End(String, bool),
    Restart(String),
    Change(Action),
    Group(Group),
    Fold(String, bool),
}
struct Snapshot {
    machines: Vec<mallee::api::machines::Machine>,
    around: around::Around,
    tasks: Result<Vec<mallee::api::inbox::Task>,String>,
    builder: Result<Option<builder::View>,String>,
    runs: runs::Pages,
    documents: documents::Pages,
    changes: changes::PageData,
    question: Option<decision::Question>,
    mode: crate::tui::Mode,
    rows: Vec<Row>,
    panes: Panes,
    actions: Vec<Shortcut>,
    shells: Vec<mallee::terminal::Shared>,
    editors: std::collections::HashMap<String, mallee::terminal::Editor>,
    busy: Option<(String, String)>,
    launched: bool,
    conversations: Vec<(mallee::api::ThreadKey, Vec<Item>)>,
}
struct Worker {
    notify: mpsc::Sender<(String, begin::Update)>,
    started: mpsc::Receiver<(String, begin::Update)>,
    checkout: String,
    send: mpsc::Sender<Request>,
    receive: mpsc::Receiver<(bool, Result<Snapshot, String>)>,
}
impl Worker {
    fn start(checkout: String) -> Self {
        let (send, requests) = mpsc::channel();
        let (updates, receive) = mpsc::channel();
        let root = checkout.clone();
        std::thread::spawn(move || {
            let mut backend = match Backend::polling_window(std::path::Path::new(&root)) {
                Ok(b) => b,
                Err(e) => {
                    let _ = updates.send((false, Err(e)));
                    return;
                }
            };
            let (mut right, mut width, mut height) = (false, 0, 0);
            let mut covered=false;
            let mut watch=around::Watch::default();
            let mut local: Option<Panes> = None;
            let mut pin = None;
            // A checkout opened on a thread must never draw the default tab over that transcript.
            let Ok(mut request) = requests.recv() else { return };
            loop {
                // Reading a modal must not rebuild every pane after each key.
                loop {
                    match request {
                        Request::List(side, tx) => {
                            let thread = local.as_ref().and_then(|p| match current(&p.left) {
                                Some(Tab::Thread(t)) => Some(t.clone()),
                                _ => None,
                            });
                            let _ = tx.send(backend.offers(&root, thread, side, String::new()));
                        }
                        Request::Execute(command, tx) if matches!(*command, Command::Story { .. }) => {
                            // Search spans projects, unlike the open checkout's panes.
                            let _ = tx.send(Backend::everywhere().and_then(|mut b| b.execute(*command)));
                        }
                        Request::Execute(command, tx) if matches!(*command, Command::Find { .. } | Command::Settings { .. }) => {
                            let _ = tx.send(backend.execute(*command));
                        }
                        _ => break,
                    }
                    request = match requests.recv_timeout(Duration::from_secs(2)) {
                        Ok(r) => r,
                        Err(mpsc::RecvTimeoutError::Timeout) => Request::Refresh,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    };
                }
                let refresh = matches!(request, Request::Refresh | Request::Place(..));
                let launched = matches!(request, Request::Launch(_));
                let result = (|| {
                    let mut mode = None;
                    let mut busy = None;
                    let moves_left = match &request {
                        Request::Change(Action::Began { .. }) | Request::Launch(Opens::Agent { .. }) => true,
                        Request::Change(Action::Open { tab } | Action::Close { tab } | Action::Split { tab, .. })
                        | Request::Launch(Opens::Tab { tab }) => matches!(tab, Tab::Thread(_) | Tab::Chooser | Tab::Begin { .. } | Tab::Step { .. } | Tab::Setup { .. }),
                        _ => false,
                    };
                    let mut panes = match request {
                        Request::Run(work, tx) => {
                            let _ = tx.send(work.execute(&mut backend));
                            backend.panes(&root, None)?.0
                        }
                        Request::Revision(revision) => {
                            pin = revision;
                            backend.panes(&root, None)?.0
                        }
                        Request::Preview(path, before, tx) => {
                            let _ = tx.send(changes::preview(&root, &path, before));
                            backend.panes(&root, None)?.0
                        }
                        Request::Import(folder, revision, tx) => {
                            let path = std::path::Path::new(&root).join(folder);
                            let result = mallee::apps::Edit::from_folder(&path)
                                .and_then(|edit| backend.execute(Command::Edit { revision, edit }));
                            let _ = tx.send(result);
                            backend.panes(&root, None)?.0
                        }
                        Request::Cover(on) => { covered=on; backend.panes(&root,None)?.0 }
                        Request::Execute(command, tx) => {
                            let _ = tx.send(backend.execute(*command));
                            backend.panes(&root, None)?.0
                        }
                        Request::Answer(command) => {
                            backend.execute(*command)?;
                            backend.panes(&root, None)?.0
                        }
                        Request::Launch(opens) => {
                            let tab = backend.open_offer(&root, opens)?;
                            backend.pane_action(&root, Action::Open { tab })?
                        }
                        Request::Shell => {
                            let Reply::Terminal(t) = backend.execute(Command::Terminal { action: Terminal::Create })? else {
                                return Err("Expected a shell.".into());
                            };
                            backend.pane_action(&root, Action::Open { tab: Tab::Terminal { tab: t.id } })?
                        }
                        Request::End(tab, sure) => match backend.close_terminal(&tab, sure) {
                            Ok(()) => backend.pane_action(&root, Action::Close { tab: Tab::Terminal { tab } })?,
                            Err(e @ mallee::terminal::CloseError::Busy(_)) => {
                                busy = Some((tab, e.to_string()));
                                backend.panes(&root, None)?.0
                            }
                            Err(e) => return Err(e.to_string()),
                        },
                        Request::Restart(tab) => {
                            backend.execute(Command::Terminal { action: Terminal::Restart { tab } })?;
                            backend.panes(&root, None)?.0
                        }
                        Request::Refresh if local.as_ref().is_some_and(|p| p.right_open &&
                            p.right.panes.iter().any(|pane| pane.tabs.iter().any(|t| matches!(t, Tab::Terminal { .. })))) =>
                            backend.panes(&root, None)?.0,
                        Request::Change(action) => backend.pane_action(&root, action)?,
                        other => {
                            match other {
                                Request::Mode(target) => mode = Some(target),
                                Request::Place(r, w, h) => {
                                    right = r;
                                    width = w;
                                    height = h;
                                }
                                Request::Group(g) => {
                                    backend.execute(Command::SideSet { forget_missing: None, forget_project: None, group: Some(g), fold: None })?;
                                }
                                Request::Fold(id, fold) => {
                                    backend.execute(Command::SideSet { forget_missing: None, forget_project: None, group: None, fold: Some((id, fold)) })?;
                                }
                                _ => {}
                            }
                            match &local {
                                Some(p) => Panes::clone(p),
                                None => backend.panes(&root, None)?.0,
                            }
                        }
                    };
                    // A tool refresh may return another window's latest thread as the default.
                    if !moves_left && let Some(old) = &local && matches!(current(&old.left), Some(Tab::Thread(_))) {
                        panes.left.clone_from(&old.left);
                    }
                    local = Some(panes.clone());
                    let thread = match current(&panes.left) {
                        Some(Tab::Thread(t)) => Some(t.clone()),
                        _ => None,
                    };
                    let tab = current(if right && panes.right_open { &panes.right } else { &panes.left }).cloned();
                    let at = Where {
                        checkout: root.clone(),
                        thread,
                        tab,
                        sides: if width >= 89 { 2 } else { 1 },
                        room: Some(Room::Cells { width, height }),
                    };
                    if let Some(target) = mode {
                        backend.execute(Command::Do { id: "workspace.mode".into(), at: at.clone(), target: Some(target) })?;
                    }
                    let mallee::api::side::WindowState { rows, machines, waiting, news } =
                        watch.read(&mut backend, if covered { None } else { at.tab.as_ref() })?;
                    let around = around::Around { waiting, news };
                    let actions = backend.actions(&at)?;
                    let mode = crate::tui::load()?.mode;
                    let shells = if panes.right_open
                        && panes.right.panes.iter().any(|p| matches!(p.tabs[p.current as usize], Tab::Terminal { .. }))
                    {
                        mallee::terminal::list(std::path::Path::new(&root))?
                    } else {
                        vec![]
                    };
                    let mut editors = std::collections::HashMap::new();
                    for t in &shells {
                        if t.running.as_deref() == Some("nvim") && t.ours
                            && let Ok(Reply::Editor(Some(place))) = backend.execute(Command::Editor { tab: t.id.clone(), checkout: None })
                        {
                            editors.insert(t.id.clone(), place);
                        }
                    }
                    let mut conversations = Vec::new();
                    let linked=rows.iter().any(|r|matches!(r.kind,Kind::Note|Kind::Design|Kind::Run)&&r.thread.as_ref()==at.thread.as_ref());
                    if panes.left.panes.len() == 2 || linked {
                        for p in &panes.left.panes {
                            if let Tab::Thread(t) = &p.tabs[p.current as usize]
                                && (linked || current(&panes.left) != Some(&p.tabs[p.current as usize]))
                                && let Ok(Reply::Story { items, .. }) = backend.execute(Command::Story {
                                    of: Of::Thread(t.clone()),
                                    before: None,
                                    limit: 60,
                                })
                            {
                                conversations.push((t.clone(), items))
                            }
                        }
                    }
                    if pin.as_ref().is_some_and(|(tab,_)|current(&panes.right)!=Some(tab)||!panes.right_open) {pin=None}
                    let documents=documents::read(&mut backend,&root,&panes,at.thread.as_ref(),pin.as_ref());
                    let changes = changes::read(&mut backend, &root, &panes, at.thread.as_ref());
                    let question = if (!shells.is_empty() || changes.diff.is_some()) && let Some(t) = &at.thread
                        && rows.iter().any(|r| r.kind == Kind::Thread && r.thread.as_ref() == Some(t) && r.state == Some(State::Asks))
                    {
                        decision::waiting(&mut backend, t)?
                    } else { None };
                    let runs = runs::read(&mut backend, &panes, &conversations);
                    let builder = builder::read(&mut backend, &panes);
                    let tasks=tasks::read(&mut backend,&root,&panes);
                    Ok(Snapshot { machines, tasks, around, builder, runs, documents, changes, question, mode, rows, panes, actions, shells, conversations, editors, busy, launched })
                })();
                let interval = if result.as_ref().is_ok_and(|d| !d.shells.is_empty() || d.runs.active()) {
                    Duration::from_millis(500)
                } else {
                    Duration::from_secs(2)
                };
                if updates.send((refresh, result)).is_err() {
                    break;
                }
                request = match requests.recv_timeout(interval) {
                    Ok(r) => r,
                    Err(mpsc::RecvTimeoutError::Timeout) => Request::Refresh,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
            }
        });
        let (notify, started) = mpsc::channel();
        Self { checkout, send, receive, notify, started }
    }
}
#[derive(Clone)]
enum Target {
    OpenFolder,
    RetryWorkspace,
    QuitWorkspace,
    CopyWorkspaceError(String),
    ResumeTurn,
    FinalScreen,
    ForgetFolder,
    ConfirmForget,
    KeepFolder,
    InstallHelp,
    Build(String),
    Run(runs::Hit),
    Focus,
    ChooseFocus(Focus),
    File(usize),
    Strip(bool),
    Answer(usize),
    SendAnswer,
    Change(usize, KeyCode),
    Document(Option<(usize, usize)>, Option<KeyCode>),
    Job(crate::tabs::Tab),
    JobAction(crate::tabs::Tab, crate::terminals::Act),
    Search,
    Group(Group),
    Inbox,
    Notice,
    Koala,
    Row(usize),
    Tool(Page),
    Settings,
    Options(Tab),
    Back,
    Open(Tab),
    Close(Tab),
    Add(bool),
    Pick(usize),
    BeginKey(KeyCode),
    Model(String, usize),
}
#[derive(Default, Clone, Copy, PartialEq)]
enum Forget {
    #[default]
    Offer,
    Confirm,
    Done,
}

#[derive(Default)]
pub(super) struct Window {
    pub(super) selected_koala: bool,
    forget: Forget,
    install_help: bool,
    pub(super) missing_folder: bool,
    panel: Option<panels::Panel>,
    missing_link: Option<Rect>,
    around: around::Local,
    program: program::Local,
    tasks: tasks::Local,
    usage: usage::Local,
    worker: Option<Worker>,
    pub(super) loading_since: Option<std::time::Instant>,
    fresh: bool,
    load_error: Option<String>,
    copied: String,
    data: Option<Snapshot>,
    focus: focus::State,
    decision: decision::Draft,
    changes: changes::Local,
    docs: documents::Local,
    builder: builder::Local,
    runs: runs::Local,
    job: Option<crate::tabs::Tab>,
    hidden: bool,
    opening: Option<String>,
    begun: Option<(String, begin::Destination)>,
    drafts: std::collections::HashMap<String, begin::Draft>,
    cursor: Option<usize>,
    offset: usize,
    right: bool,
    picker: Option<picker::List>,
    targets: Vec<(Rect, Target)>,
    side_width: u16,
    right_x: Option<u16>,
    place: (bool, u16, u16),
    zoom: bool,
    choose: usize,
    regions: Vec<(Rect, bool, usize)>,
    pending_shell: bool,
    pub(super) input_area: Option<(Rect, bool)>,
    pub(super) screens: std::collections::HashMap<String, crate::terminals::Screen>,
    warned: Option<(String, String, std::time::Instant)>,
    pending_thread: Option<mallee::api::ThreadKey>,
    held_page: Option<(pages::Kind, Box<dyn pages::Page>)>,
    observed_thread: Option<mallee::api::ThreadKey>,
    other_page: Option<(pages::Kind, Box<dyn pages::Page>)>,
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
        Tab::Page { page } => match page {
            Page::Machines => K::Machines,


            _ => return None,
        },
        _ => return None,
    })
}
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
        Tab::Page { page: Page::Tasks } => "○ Tasks".into(),
        Tab::Page { page: Page::Usage } => "▤ Usage".into(),
        Tab::Page { page: Page::Inbox } => "⌸ Inbox".into(),
        Tab::Page { page: Page::Apps } => "▦ Apps".into(),
        Tab::Page { page: Page::App(id) } => format!("▦ {id}"),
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
    pub(super) fn draw_panel(&mut self, f: &mut Frame) { panels::draw(&mut self.frame, f); }
    pub(super) fn machine_data(&self) -> Option<(&[mallee::api::machines::Machine], &[Row])> {
        self.frame.data.as_ref().map(|d| (d.machines.as_slice(), d.rows.as_slice()))
    }
    pub(super) fn machine_thread(&mut self, thread: mallee::api::ThreadKey) {
        self.frame_choose(Target::Open(Tab::Thread(thread)));
    }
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
    pub(super) fn editing_frame(&self) -> bool {
        self.frame.docs.editing() || self.frame.builder.editing()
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
                Window { selected_koala: self.frame.selected_koala, worker: Some(Worker::start(checkout.clone())), hidden: !self.layout.sidebar_open,
                    loading_since: Some(std::time::Instant::now()), ..Default::default() };
            if self.session.conv.as_ref().is_none_or(|c| c.cwd != checkout) {
                self.request_frame(Request::Refresh);
            }
        }
        if self.frame.loading_since.is_some_and(|at| at.elapsed() >= Duration::from_millis(300)) {
            self.frame.loading_since = None;
            self.session.dirty = true;
        }
        if let Some(c) = &self.session.conv
            && c.cwd == checkout
        {
            let key = mallee::api::ThreadKey { agent: c.agent.into(), id: c.id.clone(), cwd: c.cwd.clone() };
            if self.frame.observed_thread.as_ref() != Some(&key) {
                self.frame.observed_thread = Some(key.clone());
                let tab = Tab::Thread(key);
                if self.frame.data.as_ref().is_none_or(|d| current(&d.panes.left) != Some(&tab)) {
                    self.request_frame(Request::Change(Action::Open { tab }));
                }
            }
        }
        while let Some((refresh, reply)) = self.frame.worker.as_ref().and_then(|w| w.receive.try_recv().ok()) {
            self.session.dirty = true;
            self.frame.missing_folder = mallee::api::panes::missing_checkout(self.checkout());
            if !self.frame.missing_folder { self.frame.forget = Forget::Offer; }
            self.frame.loading_since = None;
            if self.frame.data.is_none() && let Err(error) = &reply {
                self.frame.load_error = Some(error.clone());
                continue;
            }
            self.frame.load_error = None;
            let mut data = match reply {
                Ok(d) => d,
                Err(e) => {
                    self.decision_failed(&e);
                    if self.frame.pending_shell { self.frame.focus.mode = None; }
                    self.frame.pending_shell = false;
                    self.frame.opening = None;
                    self.frame.pending_thread = None;
                    if e == mallee::api::panes::GONE {
                        self.frame.missing_link = Some(Rect::default());
                        self.frame.right = false;
                    } else if !refresh || !self.frame.missing_folder { self.session.note = e; }
                    continue;
                }
            };
            if let Some((tab, message)) = &data.busy {
                self.frame.warned = Some((tab.clone(), message.clone(), std::time::Instant::now()));
            }
            if data.launched { self.frame.pending_shell = false; }
            if data.mode != self.layout.mode {
                self.apply_layout(crate::tui::Layout { mode: data.mode, ..self.layout.clone() });
                self.session.note = match data.mode {
                    crate::tui::Mode::Canvas => "Canvas: your next line is under the last reply.",
                    crate::tui::Mode::Chat => "Chat: the box stays at the bottom.",
                }
                .into();
            }
            // Never exec into the new checkout before the old tab change is durable.
            if let Some((id, _)) = &self.frame.begun
                && !data.panes.left.panes.iter().flat_map(|p| &p.tabs).any(|t| matches!(t, Tab::Begin{id:i,..} if i==id))
                && let Some((id, destination)) = self.frame.begun.take()
            {
                self.frame.drafts.remove(&id);
                match destination {
                    begin::Destination::Remote(Ok(command)) => self.foreground = Some(command),
                    begin::Destination::Remote(Err(e)) => self.session.note = format!("Started. Check Machines before retrying. {e}"),
                    begin::Destination::Local(t) => {
                        if t.cwd != self.checkout().to_string_lossy()
                            || self.frame_head(&t).is_none()
                        {
                            let target = crate::ThreadTarget { id: t.id, agent: Some(t.agent) };
                            self.open_checkout_at(t.cwd.into(), Some(target), None);
                            continue;
                        }
                        if matches!(current(&data.panes.left), Some(Tab::Thread(key)) if key == &t) {
                            self.frame.pending_thread = Some(t);
                        }
                    }
                }
            }
            // Koala lives outside the project. Keep its selected conversation in front of
            // saved project tabs without writing a foreign thread into that checkout.
            if self.frame.opening.is_some() { self.frame.selected_koala = false; }
            if self.frame.selected_koala {
                data.panes.left = PaneSide::default();
            }
            let changed = self.frame.data.as_ref().is_none_or(|old| old.panes != data.panes);
            let tools_changed = self
                .frame
                .data
                .as_ref()
                .is_none_or(|old| old.panes.right != data.panes.right || old.panes.right_open != data.panes.right_open);
            let left_changed = self.frame.data.as_ref().is_some_and(|old| old.panes.left != data.panes.left);
            // Selecting the already-saved tab need not change the layout. A refresh alone must not resume it.
            let picked = matches!(current(&data.panes.left),Some(Tab::Thread(k)) if self.frame.pending_thread.as_ref() == Some(k));
            if picked { self.frame.pending_thread = None; }
            if (picked || left_changed && !self.fresh_composer())
                && let Some(Tab::Thread(t)) = current(&data.panes.left)
                && self.frame.observed_thread.as_ref() != Some(t)
                && self.session.starting.is_none()
                && let Some(head) = self.frame_head(t).cloned()
            {
                self.take_up_head(head, false);
            }
            if left_changed && matches!(current(&data.panes.left), Some(Tab::Chooser)) {
                self.frame.choose = 0;
            }
            if changed && !tools_changed {
                self.frame.zoom = false;
            }
            if !self.frame.program.show && self.frame.focus.menu.is_none() && (tools_changed && !(self.frame.selected_koala && self.frame.data.is_none())
                || (self.frame.right
                    && self.tabs.typing.is_none()
                    && !self.frame.pending_shell
                    && self.frame.picker.is_none()
                    && self.frame.cursor.is_none()
                    && matches!(current(&data.panes.right), Some(Tab::Terminal { .. }))))
                && self.uses_frame()
            {
                self.frame.pending_shell = false;
                self.frame.zoom = false;
                self.tabs.typing = None;
                for shell in &data.shells {
                    if !data
                        .panes
                        .right
                        .panes
                        .iter()
                        .any(|p| matches!(&p.tabs[p.current as usize],Tab::Terminal{tab} if tab==&shell.id))
                    {
                        continue;
                    }
                    if let crate::tabs::Tab::Terminal(n) = self.tabs.strip.shared_tab(shell.clone()) {
                        match self.ensure_shell(n) {
                            Err(e) => self.session.note = e,
                            Ok(session) if matches!(current(&data.panes.right),Some(Tab::Terminal{tab}) if tab==&shell.id) => {
                                self.type_in_shell(session);
                            }
                            _ => {}
                        }
                    }
                }
                if !data.panes.right_open {
                    if self.frame.right && !self.leave_page() {
                        continue;
                    }
                    self.frame.right = false;
                    self.frame.picker = None;
                } else if matches!(current(&data.panes.right), Some(Tab::Terminal { .. })) {
                    self.frame.picker = None;
                    self.frame.right = true;
                } else if let Some(kind) = current(&data.panes.right).and_then(page_kind) {
                    if self.page.as_ref().map(|(k, _)| k) == Some(&kind) || self.open_page(&kind) {
                        self.frame.picker = None;
                        self.frame.right = true
                    }
                } else {
                    if self.frame.picker.is_none() && matches!(current(&data.panes.right), None | Some(Tab::Page { page: Page::New })) {
                        self.list_tabs(true);
                    }
                    self.frame.right = true;
                }
            }
            if let Some(kind) = current(&data.panes.right).and_then(page_kind)
                && data.panes.right_open
                && !self.frame.right
            {
                if self.frame.held_page.as_ref().is_none_or(|(k, _)| k != &kind) {
                    self.frame.held_page = self.make_page(&kind).map(|page| (kind, page));
                }
            } else {
                self.frame.held_page = None;
            }
            if data.panes.right.panes.len() == 2 {
                let inactive = &data.panes.right.panes[1 - data.panes.right.front as usize];
                if let Some(kind) = page_kind(&inactive.tabs[inactive.current as usize]) {
                    if self.frame.other_page.as_ref().is_none_or(|(k, _)| k != &kind) {
                        self.frame.other_page = self.make_page(&kind).map(|page| (kind, page));
                    }
                } else {
                    self.frame.other_page = None
                }
            } else {
                self.frame.other_page = None
            }
            if self.frame.focus.code() && !self.frame.pending_shell
                && (!data.panes.right_open || !matches!(current(&data.panes.right), Some(Tab::Terminal { .. }))) {
                self.frame.focus.mode = None;
            }
            self.frame.screens.retain(|id, _| self.frame.program.id.as_ref()==Some(id) || data.shells.iter().any(|t| t.id == *id));
            self.frame.changes.update(self.frame.data.as_ref(), &data);
            self.frame.docs.update(&data);
            self.frame.around.update(&mut data.around);
            // The five fixed tools don't move when newly discovered threads fill the list above them.
            if let Some(at) = &mut self.frame.cursor && let Some(old) = &self.frame.data {
                let footer = |rows: &[Row]| 3 + rows.iter().filter(|r| !r.hidden).count();
                if let Some(index) = at.checked_sub(footer(&old.rows)) {
                    *at = footer(&data.rows) + index;
                }
            }
            self.frame.data = Some(data);

        }
        if self.frame.around.expired(){self.session.dirty=true;}
        self.usage_tick();
        self.task_tick();
        self.panel_tick();
        self.program_tick();
        self.builder_tick();
        self.run_tick();
        self.document_tick();
        self.changes_tick();
        self.poll_review();
        self.update_decision();
        self.poll_tabs();
        self.begin_tick();
    }
    pub(super) fn frame_mode(&self) {
        if let Some(target) = self
            .frame
            .data
            .as_ref()
            .and_then(|d| d.actions.iter().find(|a| a.id == "workspace.mode"))
            .and_then(|a| a.target.clone())
        {
            self.request_frame(Request::Mode(target));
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

    fn type_in_shell(&mut self, session: String) {
        self.tabs.typing = Some(crate::terminals::Typing {
            session,
            at: std::time::Instant::now(),
            size: (0, 0),
            cursor: None,
        });
    }

    fn focus_frame_pane(&mut self, right: bool, index: usize) {
        let Some(data) = &self.frame.data else { return };
        let side = if right { &data.panes.right } else { &data.panes.left };
        let Some(p) = side.panes.get(index) else { return };
        let tab = p.tabs[p.current as usize].clone();
        let composer = !right && self.frame.fresh && index == side.front as usize;
        self.frame.zoom = false;
        self.frame.cursor = None;
        self.tabs.typing = None;
        if !right {
            self.frame.picker = None;
            if !self.leave_page() {
                return;
            }
            self.frame.right = false;
            // Focusing the composer must not activate the saved tab behind it.
            if composer { return; }
        }
        if matches!(tab, Tab::Chooser | Tab::Begin { .. } | Tab::Step { .. } | Tab::Setup { .. }) {
            self.request_frame(Request::Change(Action::Open { tab }));
        } else {
            self.frame_choose(Target::Open(tab));
        }
    }
    fn new_shell(&mut self) {
        if !self.leave_page() {
            return;
        }
        self.frame.right = true;
        self.frame.picker = None;
        self.tabs.typing = None;
        self.frame.pending_shell = true;
        self.request_frame(Request::Shell)
    }
    pub(super) fn frame_terminal_key(&mut self, code: KeyCode) -> bool {
        if self.frame.program.show || !self.uses_frame() || !self.frame.right || self.prefix {
            return false;
        }
        if code == KeyCode::F(12) {
            self.frame_choose(Target::Back);
            return true;
        }
        let Some(data) = &self.frame.data else { return false };
        let Some(Tab::Terminal { tab }) = current(&data.panes.right) else { return false };
        if data.shells.iter().any(|t| t.id == *tab && t.ended.is_some()) {
            if code == KeyCode::Enter {
                self.request_frame(Request::Restart(tab.clone()));
            }
            return true;
        }
        false
    }
    fn frame_choose(&mut self, target: Target) {
        if !matches!(target, Target::Pick(_) | Target::Focus) {
            self.frame.picker = None;
        }
        if let Target::Close(Tab::Terminal { tab }) = target {
            let sure = self.frame.warned.take().is_some_and(|(id, _, when)| id == tab && when.elapsed() < Duration::from_secs(5));
            self.request_frame(Request::End(tab, sure));
            return;
        }
        let send = |app: &Self, a| app.request_frame(Request::Change(a));
        self.session.dirty = true;
        self.frame.cursor = None;
        self.frame.zoom = false;
        self.tabs.typing = None;
        match target {
            Target::InstallHelp => self.frame.install_help = !self.frame.install_help,
            Target::RetryWorkspace => self.frame.worker = None,
            Target::QuitWorkspace => self.quit = true,
            Target::CopyWorkspaceError(words) => {
                self.frame.copied = crate::compose::copy(&words).map_or_else(|e| e, |_| "Copied.".into());
            }
            Target::ResumeTurn => {
                if self.can_resume_turn() {
                    self.input.set("Go on from where you stopped.");
                    self.submit();
                }
            }
            Target::FinalScreen => {
                if let Some((_, screen)) = self.session.ended_early() {
                    let tail = screen.lines().rev().take(16).collect::<Vec<_>>();
                    self.session.note = format!("{} · Final terminal screen\n{}", self.session.agent,
                        tail.into_iter().rev().collect::<Vec<_>>().join("\n"));
                }
            }
            Target::KeepFolder => self.frame.forget = Forget::Offer,
            Target::ForgetFolder => self.frame.forget = Forget::Confirm,
            Target::ConfirmForget if self.frame.forget == Forget::Confirm && self.frame.missing_folder => {
                match mallee::api::side::forget_missing(&self.checkout().to_string_lossy()) {
                    Ok(()) => self.frame.forget = Forget::Done,
                    Err(e) => { self.frame.forget = Forget::Offer; self.session.note = e; }
                }
            }
            Target::ConfirmForget => {}
            Target::OpenFolder => self.pending_projects = Some(crate::projects::Start::Folder),
            Target::Build(id) => self.builder_click(id),
            Target::Run(hit) => self.run_click(hit),
            Target::Focus => self.toggle_focus(),
            Target::ChooseFocus(mode) => self.set_frame_focus(mode),
            Target::File(i) => self.review_file(i),
            Target::Strip(strip) => self.focus_strip(strip),
            Target::Answer(i) => self.choose_answer(i),
            Target::SendAnswer => self.submit_decision(),
            Target::Document(at,key) => self.frame_doc_click(at,key),
            Target::Change(i, key) => {
                self.frame.right = true;
                self.frame.changes.cursor = i;
                self.changes_key(KeyEvent::from(key));
            }
            Target::Job(tab) => self.show_frame_job(tab),
            Target::JobAction(tab, action) => {
                if self.frame_job() == Some(&tab) { self.term_act(action); }
            }
            Target::Model(id, i) => {
                if let Some(d) = self.frame.drafts.get_mut(&id) {
                    d.pick(i)
                }
            }
            Target::BeginKey(code) => {
                self.frame.right = false;
                self.begin_key(KeyEvent::from(code));
            }
            Target::Options(tab) => {
                self.frame_choose(Target::Open(tab));
                self.prefix = true;
            }
            Target::Back => {
                self.frame.focus.mode = None;
                self.frame.right = false;
                self.frame.picker = None;
            }
            Target::Search => self.open_panel(false),
            Target::Group(g) => self.request_frame(Request::Group(g)),
            Target::Notice => self.open_notice(),
            Target::Inbox => self.frame_choose(Target::Tool(Page::Inbox)),
            Target::Koala => self.koala_agent(),
            Target::Settings => self.open_panel(true),
            Target::Tool(Page::Files) => {
                self.toggle_right();
                self.select_right(crate::right::Section::Files);
            }
            Target::Tool(page) => self.frame_choose(Target::Open(Tab::Page { page })),
            Target::Close(tab) => {
                if let Tab::Begin { id, .. } = &tab
                    && self.frame.drafts.get(id).is_some_and(|d| d.sending)
                {
                    return;
                }
                if self.frame.right
                    && self.frame.data.as_ref().is_some_and(|d| current(&d.panes.right) == Some(&tab))
                    && !self.leave_page()
                {
                    return;
                }
                send(self, Action::Close { tab })
            }
            Target::Open(tab) => {
                if matches!(tab, Tab::Chooser | Tab::Begin { .. } | Tab::Step { .. } | Tab::Setup { .. }) {
                    if !self.leave_page() {
                        return;
                    }
                    self.frame.selected_koala = false;
                    self.frame.right = false;
                    send(self, Action::Open { tab });
                    return;
                }
                if let Tab::Thread(t) = &tab {
                    if let Some((root, machine, remote)) = self.frame.data.as_ref()
                        .and_then(|data| data.rows.iter().find(|r| r.thread.as_ref() == Some(t) && r.remote.is_some()))
                        .and_then(|row| Some((row.project.clone(), row.machine.clone()?, row.remote.clone()?)))
                    {
                        if remote.offline {
                            self.session.note = format!("{machine} doesn't answer. Your words are kept.");
                        } else if remote.pane.is_empty() {
                            self.frame.missing_link = Some(Rect::default());
                        } else {
                            self.go_pane_at(root.as_ref(), &remote.target, &remote.pane);
                        }
                        return;
                    }
                    if !self.leave_page() {
                        return;
                    }
                    self.frame.right = false;
                    self.frame.picker = None;
                    let here = self.session.conv.as_ref().is_some_and(|c| c.id == t.id && c.agent == t.agent && c.cwd == t.cwd);
                    if t.cwd != self.checkout().to_string_lossy() || self.session.root != self.checkout()
                        || !here && self.frame_head(t).is_none()
                    {
                        let target = crate::ThreadTarget { id: t.id.clone(), agent: Some(t.agent.clone()) };
                        self.open_checkout_at(t.cwd.clone().into(), Some(target), None);
                        return;
                    }
                    if self.frame.observed_thread.as_ref() != Some(t) {
                        self.frame.pending_thread = Some(t.clone());
                    }
                } else {
                    self.frame.picker = None;
                    self.frame.right = true;
                    // A visible split already has an attachment. Its first keystroke can precede the save reply.
                    if let Tab::Terminal { tab: id } = &tab
                        && self.frame.data.as_ref().is_some_and(|d| d.panes.right.panes.iter().any(|p| p.tabs[p.current as usize] == tab))
                        && let Some((&n, _)) = self.tabs.strip.shared.iter().find(|(_, t)| &t.id == id)
                        && let session = self.shell(n)
                        && self.tabs.shells.contains(&session)
                    {
                        self.type_in_shell(session);
                    }
                    if let Some(k) = page_kind(&tab)
                        && !self.open_page(&k)
                    {
                        return;
                    }
                }
                send(self, Action::Open { tab })
            }
            Target::Pick(i) => self.pick_tab(i),
            Target::Add(false) => {
                if self.leave_page() {
                    self.list_tabs(false);
                }
            }
            Target::Add(true) => {
                if !self.leave_page() {
                    return;
                }
                self.list_tabs(true);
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
                    Kind::New => self.new_conversation(row.project, false),
                    Kind::Design | Kind::Note => {
                        let name=row.name;
                        if let Some(t)=row.thread {
                            if t.cwd!=self.checkout().to_string_lossy(){
                                self.session.note="Open the thread’s checkout first.".into();
                                return;
                            }
                            self.frame_choose(Target::Open(Tab::Thread(t)));
                        }
                        self.frame_choose(Target::Open(if row.kind==Kind::Design{Tab::Design{name}}else{Tab::Note{name}}));
                    }
                    _ => {
                        self.frame.cursor =
                            Some(3 + self.frame.data.as_ref().unwrap().rows[..i].iter().filter(|r| !r.hidden).count());
                        self.request_frame(Request::Fold(row.id, !row.folded))
                    }
                }
            }
        }
    }
    fn frame_head(&self, t: &mallee::api::ThreadKey) -> Option<&crate::ConversationHead> {
        self.session.heads.iter().find(|h| h.id == t.id && h.agent == t.agent && h.cwd == t.cwd)
    }
    fn fresh_composer(&self) -> bool {
        self.session.home() && self.session.conv.is_none() && self.frame.observed_thread.is_none()
    }
    pub(super) fn frame_waiting(&self) -> bool {
        self.uses_frame()
            && (self.frame.focus.menu.is_some() || self.frame.pending_shell
                || self.frame.pending_thread.is_some()
                || self.frame.data.as_ref().is_some_and(|d| {
                    if self.frame.right {
                        matches!(current(&d.panes.right), Some(Tab::Terminal { .. })) && self.tabs.typing.is_none()
                    } else {
                        // A fresh composer has no thread to match against the previously saved tab.
                        !self.fresh_composer()
                            && matches!(current(&d.panes.left), Some(Tab::Thread(t)) if self.frame.observed_thread.as_ref() != Some(t))
                    }
                }))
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
    pub(super) fn shows_resume_turn(&self) -> bool {
        self.frame.targets.iter().any(|(_, t)| matches!(t, Target::ResumeTurn))
    }

    fn can_resume_turn(&self) -> bool {
        let stopped = self.session.state.interrupted && !self.session.busy && self.session.state.background == 0
            && self.session.state.asks.is_none() && self.session.at_limit().is_none()
            && matches!(self.session.note.as_str(), "" | "Interrupted");
        (self.session.ended_early().is_some() || stopped) && self.input.text.is_empty() && self.input.images.is_empty()
            && self.session.queue.is_empty() && !self.sending() && self.session.pending.is_none()
            && !self.frame.missing_folder && self.waiting_comments() == 0
    }

    fn first_action(&self) -> Option<Target> {
        let data = self.frame.data.as_ref()?;
        if !data.panes.left.panes.is_empty() || !self.welcome() || !self.input.text.is_empty() {
            return None;
        }
        if self.opened_in.is_some() && self.is_koala() && data.machines.first()?.projects.is_empty() {
            return Some(Target::OpenFolder);
        }
        (!self.session.agents.is_empty() && !self.session.agents.iter().any(|a| a.installed))
            .then_some(Target::InstallHelp)
    }
    pub(super) fn frame_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if !self.uses_frame() { return false; }
        if self.frame.data.is_none() {
            use ratatui::crossterm::event::KeyModifiers;
            if key.code == Esc || key.code == Char('c') && key.modifiers == KeyModifiers::CONTROL {
                self.quit = true;
                return true;
            }
            if key.modifiers.is_empty() && let Some((_, target)) = self.frame.targets.iter().find(|(_, t)|
                matches!((key.code, t), (Enter, Target::RetryWorkspace) | (Char('c'), Target::CopyWorkspaceError(_)))) {
                self.frame_choose(target.clone());
            }
            return self.frame.load_error.is_some() && key.modifiers.is_empty();
        }
        if self.frame.program.show && !self.prefix { return self.program_key(key); }
        if !self.prefix && !self.leader && key.code == Char('k') && key.modifiers == ratatui::crossterm::event::KeyModifiers::CONTROL {
            self.open_panel(false);
            return true;
        }
        if self.frame.docs.editing() && self.frame.right && !self.frame.program.show {
            self.frame_doc_key(key);
            return true;
        }
        if !self.prefix && !self.leader && self.frame.picker.is_none() && self.frame.cursor.is_none() && self.frame.focus.mode.is_none() {
            if !self.frame.right && self.frame.panel.is_none() && (self.shows_resume_turn() || self.session.ended_early().is_some())
                && self.session.note.lines().count() <= 1 && self.overlay == super::Overlay::None {
                if let Some((_, target)) = self.frame.targets.iter().find(|(_,t)| matches!((key.code,t),
                    (F(5),Target::ResumeTurn) | (F(6),Target::FinalScreen))) {
                    self.frame_choose(target.clone());
                    return true;
                }
            }
            if !self.frame.right && self.frame.missing_folder && self.frame.panel.is_none()
                && (self.frame.forget == Forget::Confirm || key.code == Tab)
                && self.frame.targets.iter().any(|(_,t)| matches!(t, Target::ForgetFolder | Target::ConfirmForget)) {
                match (self.frame.forget, key.code) {
                    (Forget::Offer, Tab) => self.frame_choose(Target::ForgetFolder),
                    (Forget::Confirm, Enter) => self.frame_choose(Target::ConfirmForget),
                    (Forget::Confirm, Esc | Tab) => self.frame_choose(Target::KeepFolder),
                    _ => {}
                }
                return true;
            }
            if !self.frame.right && let Some(action) = self.first_action()
                && (key.code == Enter || key.code == Esc && self.frame.install_help && matches!(action, Target::InstallHelp)) {
                self.frame_choose(action);
                return true;
            }
            if !self.frame.right && self.frame.docs.selected && key.code==Esc && self.input.text.is_empty() {
                self.frame.right=true;
                return true;
            }
            if self.usage_key(key) || self.tasks_key(key) || self.inbox_key(key) || self.builder_key(key) || self.run_key(key) || self.decision_key(key) || self.frame_doc_key(key) || self.changes_key(key) { return true; }
        }
        if !self.prefix && !self.leader && self.focus_key(key) { return true; }
        if !self.prefix && !self.leader && self.frame.picker.is_some() && self.frame.cursor.is_none() {
            return self.picker_key(key);
        }
        if !self.prefix && !self.leader && self.begin_key(key) {
            return true;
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
            let code = match code {
                Char(c @ ('J' | 'K')) if self.prefix && self.frame.focus.code() => Char(c.to_ascii_lowercase()),
                code => code,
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
        } else if self.frame.right && self.frame.cursor.is_none() && self.tabs.typing.is_none()
            && matches!(current(&data.panes.right), Some(self::Tab::Terminal { .. }))
            && !self.keys.starts_panes(key)
        {
            if key.code == F(12) { self.frame_choose(Target::Back); }
            return true;
        } else if self.frame_waiting() && key.modifiers.is_empty() && self.frame.cursor.is_none() {
            return true;
        } else if self.frame.zoom && key.code == Esc {
            self.frame.zoom = false;
        } else if !self.frame.right
            && self.frame.cursor.is_none()
            && matches!(current(&data.panes.left), Some(self::Tab::Chooser))
            && key.modifiers.is_empty()
        {
            let rows = available(data);
            match key.code {
                Up | Char('k') => self.frame.choose = self.frame.choose.saturating_sub(1),
                Down | Char('j') => self.frame.choose = (self.frame.choose + 1).min(rows.len()),
                Enter if self.frame.choose == 0 => self.frame_choose(Target::Add(false)),
                Enter => {
                    if let Some(&n) = rows.get(self.frame.choose - 1) {
                        self.frame_choose(Target::Row(n))
                    }
                }
                Esc => self.focus_frame_pane(false, 0),
                _ => {}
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
                Char('g') | Home => self.frame.cursor = Some(0),
                Char('G') | End => self.frame.cursor = Some(end),
                PageUp | PageDown => {
                    let page = self.frame.place.2.saturating_sub(14).max(1) as usize;
                    self.frame.cursor = Some(if key.code == PageUp { i.saturating_sub(page) } else { (i + page).min(end) });
                }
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
        } else if self.frame.right && matches!(current(&data.panes.right), Some(self::Tab::Page { page: Page::Jobs })) {
            return self.job_key(key);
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
        if self.frame.program.show {
            let open=a.id=="pane.notice";
            if open || a.id=="pane.left" { self.hide_program(); if open {self.open_notice()} }
            return;
        }
        // A resize may be newer than the menu. Split checks the current room atomically.
        if let Some(reason) = &a.blocked
            && !matches!(a.id.as_str(), "pane.split_right" | "pane.split_down")
        {
            self.session.note = reason.clone();
            return;
        }
        let side = if self.frame.right { &data.panes.right } else { &data.panes.left };
        if self.frame.focus.mode.is_some() && !matches!(a.id.as_str(), "pane.focus" | "workspace.focus" | "pane.down" | "pane.up" | "workspace.mode") {
            self.frame.focus.mode = None;
        }
        if !self.frame.right && self.frame.fresh && matches!(a.id.as_str(), "pane.close_document" | "pane.split_right" | "pane.split_down") {
            self.session.note = "Open or start a thread first.".into();
            return;
        }
        match a.id.as_str() {
            "pane.focus" | "workspace.focus" => self.toggle_focus(),
            "pane.down" | "pane.up" if self.frame.focus.code() => self.focus_strip(a.id == "pane.down"),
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
            "workspace.new_worktree" => self.new_conversation(self.checkout().to_string_lossy().into_owned(), true),
            "workspace.mode" => self.frame_mode(),
            "workspace.popups" => self.frame_popup(""),
            "workspace.notice" | "pane.notice" => self.open_notice(),
            "workspace.inbox" => self.frame_choose(Target::Inbox),
            "workspace.review" => self.frame_choose(Target::Tool(Page::Changes)),
            "workspace.jobs" => self.frame_choose(Target::Tool(Page::Jobs)),
            "workspace.usage" => self.frame_choose(Target::Tool(Page::Usage)),
            "workspace.find" | "pane.commands" => self.open_panel(false),
            "workspace.layout" => self.open_panel(true),
            "pane.all_documents" => self.frame_choose(Target::Add(true)),
            "pane.new_tab" => self.frame_choose(Target::Add(self.frame.right)),
            "pane.zoom" | "workspace.zoom" => self.frame.zoom = !self.frame.zoom,
            "pane.split_right" | "pane.split_down" => {
                if let Some(tab) = current(side) {
                    let (_, width, height) = self.frame.place;
                    let split = if a.id == "pane.split_right" { Split::Beside } else { Split::Below };
                    self.request_frame(Request::Change(Action::Split {
                        tab: tab.clone(),
                        split,
                        room: Room::Cells { width, height },
                    }))
                }
            }
            "pane.left" | "pane.up" | "pane.right" | "pane.down" | "pane.next_pane" => {
                let next = a.id == "pane.next_pane";
                let vertical = matches!(a.id.as_str(), "pane.up" | "pane.down");
                let forward = matches!(a.id.as_str(), "pane.right" | "pane.down") || next;
                let index = (side.front as usize).checked_add_signed(if forward { 1 } else { -1 });
                if (next || vertical == (side.split == Split::Below))
                    && let Some(i) = index.filter(|n| *n < side.panes.len())
                {
                    self.focus_frame_pane(self.frame.right, i)
                } else if next {
                    self.focus_frame_pane(!self.frame.right && data.panes.right_open, 0)
                } else if !vertical && forward && !self.frame.right && data.panes.right_open {
                    self.focus_frame_pane(true, 0)
                } else if !vertical && !forward && self.frame.right {
                    self.focus_frame_pane(false, data.panes.left.panes.len().saturating_sub(1))
                } else if a.id == "pane.left" && !self.frame.right {
                    self.frame.zoom = false;
                    self.frame_sidebar(true);
                    self.frame.cursor = Some(0)
                }
            }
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
                let terminal = current(&data.panes.right).is_some_and(documents::handles) || matches!(current(&data.panes.right), Some(Tab::Terminal { .. } | Tab::Page { page: Page::Jobs | Page::Changes | Page::App(_) | Page::Apps }));
                if !open && !self.leave_page() {
                    return;
                }
                if open {
                    if let Some(k) = kind {
                        if !self.open_page(&k) {
                            return;
                        }
                    } else if !terminal {
                        self.list_tabs(true);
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
            "pane.split_terminal" | "pane.new_shell" | "workspace.shell" => self.new_shell(),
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
        if self.panel_mouse(event) { return true; }
        if self.frame.program.show && !self.prefix {self.program_mouse(event);return true;}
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
        if self.frame.docs.editing() && self.frame.right {
            if event.kind==MouseEventKind::Down(MouseButton::Left)
                && let Some((_,Target::Document(None,Some(key))))=self.frame.targets.iter().rev().find(|(r,_)|r.contains((event.column,event.row).into())){
                self.frame_doc_key(KeyEvent::from(*key));
            }
            return true;
        }
        if self.frame.focus.menu.is_some() {
            if event.kind == MouseEventKind::Down(MouseButton::Left) {
                let hit = self.frame.targets.iter().find(|(r, _)| r.contains((event.column, event.row).into()));
                if let Some((_, Target::ChooseFocus(mode))) = hit { self.set_frame_focus(*mode); }
                else { self.toggle_focus(); }
            }
            return true;
        }
        if let Some((area, mouse)) = self.frame.input_area
            && self.tabs.typing.is_some()
            && area.contains((event.column, event.row).into())
        {
            if event.modifiers.contains(ratatui::crossterm::event::KeyModifiers::SHIFT) {
                if event.kind == MouseEventKind::Down(MouseButton::Left) {
                    let point = (event.row, event.column);
                    self.selection = Some(crate::Selection { start: point, end: point, state: crate::SelectionState::Dragging });
                    return true;
                }
                return false;
            }
            if mouse && self.send_mouse(event, area) {
                return true;
            }
        }
        if event.kind == MouseEventKind::Down(MouseButton::Right)
            && let Some((_, Target::Open(tab))) =
                self.frame.targets.iter().rev().find(|(r, _)| r.contains((event.column, event.row).into()))
        {
            self.frame_choose(Target::Options(tab.clone()));
            return true;
        }
        if event.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some((_, target)) =
                self.frame.targets.iter().rev().find(|(area, _)| area.contains((event.column, event.row).into()))
        {
            self.frame_choose(target.clone());
            return true;
        }
        if event.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(&(_, right, index)) =
                self.frame.regions.iter().find(|(r, _, _)| r.contains((event.column, event.row).into()))
            && let Some(data) = &self.frame.data
            && (self.frame.right != right || index != if right { data.panes.right.front } else { data.panes.left.front } as usize)
        {
            self.focus_frame_pane(right, index);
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
                if self.changes_open() {
                    self.frame.changes.step(if down { 3 } else { -3 });
                    self.session.dirty = true;
                    return true;
                }
                self.page_scroll(down);
                return true;
            }
            if self.scroll_models(down) { return true; }
        }
        false
    }
}
fn available(data: &Snapshot) -> Vec<usize> {
    data.rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let t = r.thread.as_ref()?;
            (r.kind == Kind::Thread
                && data.panes.left.panes.iter().flat_map(|p| &p.tabs).any(|tab| matches!(tab,Tab::Thread(k) if k.cwd == t.cwd))
                && !data.panes.left.panes.iter().any(|p| p.tabs.contains(&Tab::Thread(t.clone()))))
            .then_some(i)
        })
        .collect()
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
    // Leave at least 49 columns for tools alongside a readable conversation.
    let left = if right && room >= 110 { (u32::from(room) * 2 / 5).max(60) as u16 } else { room };
    (sidebar, left)
}
fn sidebar(window: &mut Window, f: &mut Frame, width: u16) {
    let Some(data) = &window.data else { return };
    let h = f.area().height;
    line(f, 1, 0, width - 1, "Mallee", view::HOME_TEXT.bold());
    line(f, 0, 1, width, &"─".repeat(width.into()), RULE);
    line(f, 0, h - 7, width, &"─".repeat(width.into()), RULE);
    let items = side_items(&data.rows);
    let note_width = |r: &Row| Span::raw(&r.note).width().min((width / 2) as usize);
    let room = (h - 14) as usize;
    let end = items.len() - 5;
    window.cursor = window.cursor.map(|i| i.min(items.len() - 1));
    if let Some(i) = window.cursor
        && (3..end).contains(&i)
    {
        window.offset = window.offset.min(i - 3).max((i - 2).saturating_sub(room))
    }
    window.offset = window.offset.min((end - 3).saturating_sub(room));
    let by_state = data.rows.first().is_some_and(|r| r.kind == Kind::Heading);
    let (title, group) = if by_state { ("THREADS  ⇄ Projects", Group::Project) } else { ("PROJECTS  ⇄ Status", Group::State) };
    line(f, 1, 6, width - 1, title, view::HOME_META);
    window.targets.push((Rect::new(0, 6, width, 1), Target::Group(group)));
    let waiting = data.around.waiting.len();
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
                if matches!(r.kind, Kind::Project | Kind::Worktree) {
                    text.push_str(&format!(" ({})", r.count));
                    if r.kind == Kind::Worktree && window.worker.as_ref().is_some_and(|w| r.id.strip_prefix("tree:") == Some(w.checkout.as_str())) {
                        text.insert_str(0, "• ");
                    }
                }
                if !r.note.is_empty() {
                    let room = (width as usize).saturating_sub(3 + note_width(r));
                    text = view::cut(&text, room);
                }
                text
            }
            Target::Tool(p) => label(&Tab::Page { page: p.clone() }, &data.rows),
            Target::Settings => "⚙ Settings".into(),
            _ => continue,
        };
        if window.cursor.map_or(selected && !window.fresh, |at| at == i) {
            style = style.bg(view::HOME_SELECTED);
            f.buffer_mut().set_style(Rect::new(0, y, width, 1), style);
            line(f, 0, y, 1, "▌", view::home_key().bg(view::HOME_SELECTED));
        }
        line(f, 1, y, width - 2, &text, style);
        if let Target::Row(n) = &target {
            let r = &data.rows[*n];
            if !r.note.is_empty() {
                let end = note_width(r) as u16;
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
fn tabs(window: &mut Window, f: &mut Frame, area: Rect, right: bool, pane: Option<&Pane>, front: bool) {
    let Rect { x, y, width: w, .. } = area;
    let Some(data) = &window.data else { return };
    line(f, x, y + 1, w, &"─".repeat(w as usize), RULE);
    let mut at = x + 2;
    if front && window.picker.as_ref().is_some_and(|p| p.right == right) {
        let name = "+ New tab";
        line(f, at, y, w.saturating_sub(2), name, view::HOME_TEXT.bold());
        line(f, at - 1, y + 1, w.saturating_sub(1), "━━━━━━━━━━━", view::home_key());
        return;
    }
    let w = if !right && front && !window.zoom && w >= 32 {
        line(f, x+w-6, y, 5, "Focus", view::HOME_META);
        window.targets.push((Rect::new(x+w-6,y,5,1), Target::Focus));
        w-7
    } else { w };
    if !right && window.selected_koala {
        line(f, x + 1, y, w.saturating_sub(9), "Koala · selected thread", view::HOME_TEXT.bold());
        at += 24;
    }
    // The saved tab remains clickable, but it does not own a fresh composer.
    let fresh = !right && front && window.fresh && !window.selected_koala;
    let (x, w) = if fresh {
        line(f, at, y, w.saturating_sub(2), "New thread", view::HOME_TEXT.bold());
        line(f, at - 1, y + 1, w.saturating_sub(1), "━━━━━━━━━━━━", view::home_key());
        at += 13;
        (x + 13, w.saturating_sub(13))
    } else { (x, w) };
    if let Some(p) = pane {
        let available = w.saturating_sub(if window.zoom { 16 } else { 8 });
        let span = (available / p.tabs.len().max(1) as u16).clamp(12, 38).min(available);
        let count = (available / span.max(1)).max(1) as usize;
        let start = (p.current as usize + 1).saturating_sub(count);
        if start > 0 {
            line(f, x, y, 1, "‹", RULE)
        }
        for (i, tab) in p.tabs.iter().enumerate().skip(start).take(count) {
            let selected = !fresh && i == p.current as usize;
            let title = match tab {
                Tab::Terminal { tab } => {
                    let shell = data.shells.iter().find(|t| t.id == *tab);
                    let running = shell.and_then(|t| t.running.as_deref());
                    let machine = shell.and_then(|t| t.machine.as_ref()).map_or(String::new(), |m| format!("{m} · "));
                    let dirty = data.editors.get(tab).is_some_and(|e| e.unsaved);
                    format!("$ {machine}{}{}{}", running.unwrap_or("Terminal"), if dirty { " +" } else { "" }, if running.is_some() { " ●" } else { "" })
                }
                Tab::Setup{app} => window.builder.title(app),
                Tab::Run {run} => data.runs.title(run).unwrap_or_else(||label(tab,&data.rows)),
                Tab::Page { page: Page::Changes } => data.changes.title(),
                _ => label(tab, &data.rows),
            };
            let name = view::cut(&title, span.saturating_sub(6) as usize);
            let len = Span::raw(&name).width() as u16;
            line(f, at, y, len, &name, if selected { view::HOME_TEXT.bold() } else { view::HOME_META });
            window.targets.push((Rect::new(at, y, len, 2), Target::Open(tab.clone())));
            at += len;
            if selected {
                let style = if front && window.right == right && window.cursor.is_none() { view::home_key() } else { RULE };
                line(f, at - len - 1, y + 1, len + 4, &"━".repeat((len + 4) as usize), style);
                line(f, at + 1, y, 1, "×", view::HOME_META);
                window.targets.push((Rect::new(at + 1, y, 1, 1), Target::Close(tab.clone())));
                line(f, at + 3, y, 1, "⋯", view::HOME_META);
                window.targets.push((Rect::new(at + 3, y, 1, 1), Target::Options(tab.clone())));
                at += 4;
            }
            at += 3;
        }
        if p.tabs.len() > start + count {
            line(f, x + w - 1, y, 1, "›", RULE)
        }
    }
    if window.zoom && w > 18 {
        line(f, x + w - 8, y, 8, "Zoomed", view::home_key())
    }
    at = at.min(x + w - 3);
    line(f, at, y, 1, "+", view::HOME_META);
    window.targets.push((Rect::new(at - 1, y, 3, 1), Target::Add(right)));
}
fn merged_tabs(side: &PaneSide) -> Option<Pane> {
    let index = usize::from(side.front);
    let active = side.panes.get(index)?;
    let offset = side.panes[..index].iter().map(|p| p.tabs.len()).sum::<usize>();
    Some(Pane {
        current: u16::try_from(offset + usize::from(active.current)).ok()?,
        tabs: side.panes.iter().flat_map(|p| p.tabs.iter().cloned()).collect(),
    })
}

fn regions(side: &PaneSide, area: Rect, zoom: bool, room: u16) -> Vec<(Rect, usize)> {
    let current = side.front as usize;
    if zoom || side.panes.len() < 2 {
        return vec![(area, current)];
    }
    let Rect { x, y, width: w, height: h } = area;
    match side.split {
        Split::Beside if w >= 89 => vec![(Rect::new(x, y, (w - 1) / 2, h), 0), (Rect::new(x + (w - 1) / 2 + 1, y, w / 2, h), 1)],
        Split::Below if h >= 30 && room >= 89 => {
            vec![(Rect::new(x, y, w, h / 2), 0), (Rect::new(x, y + h / 2, w, h - h / 2), 1)]
        }
        _ => vec![(area, current)],
    }
}

fn chat(app: &mut App, f: &mut Frame, area: Rect) {
    let Rect { x, y, width: w, .. } = area;
    let h=documents::caption(app,f,area);
    let h=runs::preview(app,f,Rect::new(x,y,w,h));
    let h = if app.frame.missing_folder && h >= 8 {
        let folder = view::middle(&view::home_path(app.checkout()), w.saturating_sub(26) as usize);
        let rows = if app.frame.forget == Forget::Confirm { 3 } else { 2 };
        line(f, x+5, y+h-rows, w.saturating_sub(6), &format!("The folder {folder} is gone."), view::HOME_TEXT);
        let mut button = |x: u16, row: u16, label: &str, target| {
            let width = (label.len() as u16).min((area.right()-1).saturating_sub(x));
            line(f,x,row,width,label,view::home_key());
            app.frame.targets.push((Rect::new(x,row,width,1),target));
        };
        if app.frame.forget == Forget::Confirm {
            // A second click where Forget stood must never confirm it.
            button(x+5,y+h-2,"Enter Remove from recent projects",Target::ConfirmForget);
            button(x+5,y+h-1,"Esc Cancel",Target::KeepFolder);
        } else {
            button(x+5,y+h-1,"Enter Find it",Target::OpenFolder);
            if app.frame.forget == Forget::Offer {
                button(x+20,y+h-1,"Tab Forget this project",Target::ForgetFolder);
            } else {
                line(f,x+20,y+h-1,w.saturating_sub(21),"Removed from recent projects.",view::HOME_META);
            }
        }
        h-rows
    } else if h >= 9 && w >= 36 && let Some((reason, screen)) = app.session.ended_early() {
        let width = w-5;
        line(f,x+3,y+h-3,width,&format!("✕ {} ended before it was done.",app.session.agent),view::HOME_TEXT);
        let why = if reason.is_empty() { "The files it changed are kept.".into() } else { format!("It said: {reason}") };
        line(f,x+3,y+h-2,width,&why,view::HOME_META);
        let mut at = x+3;
        for (show,key,label,target) in [(app.can_resume_turn(),"f5","Go on",Target::ResumeTurn),
            (!screen.is_empty(),"f6","Show its terminal",Target::FinalScreen)] {
            if !show { continue; }
            let label = app.keys.hint(key,label);
            let len = (label.len() as u16).min((area.right()-1).saturating_sub(at));
            line(f,at,y+h-1,len,&label,view::home_key());
            app.frame.targets.push((Rect::new(at,y+h-1,len,1),target));
            at += len+2;
        }
        h-3
    } else if h >= 9 && w >= 36 && app.session.state.interrupted && app.can_resume_turn() {
        let label = app.keys.hint("f5","Continue");
        line(f,x+3,y+h-1,11,"■ Stopped.",view::HOME_TEXT);
        line(f,x+14,y+h-1,w-15,&label,view::home_key());
        app.frame.targets.push((Rect::new(x+14,y+h-1,label.len() as u16,1),Target::ResumeTurn));
        h-1
    } else { h };
    let count = app.waiting_comments();
    let h = if count > 0 && h > 6 {
        let note = format!("With {count} comment{}   ⌃Z V show", if count==1 {""} else {"s"});
        line(f,x+2,y+h-1,w.saturating_sub(4),&note,view::home_key());
        app.frame.targets.push((Rect::new(x,y+h-1,w,1),Target::Tool(Page::Changes)));
        h-1
    } else {h};
    let area = Rect::new(x,y,w,h);
    let page = app.page.take();
    // The frame owns navigation. Legacy sidebar focus would cover the entire chat.
    app.left_at = None;
    let old_left = std::mem::take(&mut app.left);
    let reading = view::column(app, w).1;
    if app.reading != reading {
        app.reading = reading;
        app.layout_thread();
    }
    let start = app.hits.borrow().len();
    let first_target=app.frame.targets.len();
    let (buffer, cursor) = view::off_screen(w, h, |inner| view::screen(app, inner));
    for (r,_) in &mut app.frame.targets[first_target..] {
        r.x+=x;
        r.y+=y;
    }
    app.left = old_left;
    app.page = page;
    view::paste(f, area, &buffer);
    for (r, _) in app.hits.borrow_mut().iter_mut().skip(start) {
        if r.y < 2 {
            r.width = 0
        }
        r.x += x;
        r.y += y;
    }
    for (r, _) in app.rows.borrow_mut().iter_mut() {
        r.x += x;
        r.y += y;
    }
    if !app.frame.right
        && app.frame.cursor.is_none()
        && let Some(pos) = cursor
        && pos.y > 1
    {
        f.set_cursor_position((pos.x + x, pos.y + y))
    }
}

// Keep line breaks and short code indentation when the conversation loses focus.
fn preview_rows(text: &str, width: usize) -> impl Iterator<Item = String> + '_ {
    text.lines().flat_map(move |line| {
        if Span::raw(line).width() <= width { vec![line.to_owned()] } else { view::wrap(line, width) }
    })
}

#[test]
fn preview_keeps_paragraphs_and_short_code() {
    let rows = preview_rows("okay\n\n  x = 1\nlonger words", 8).collect::<Vec<_>>();
    assert_eq!(rows, ["okay", "", "  x = 1", "longer", "words"]);
}

fn left_pane(app: &mut App, f: &mut Frame, area: Rect, tab: Option<&Tab>, front: bool) {
    let Rect { x, y, width: w, height: h } = area;
    if front && app.frame.picker.as_ref().is_some_and(|p| !p.right) {
        picker::draw(&mut app.frame, f, area);
    } else if front && let Some(id) = app.frame.opening.clone() {
        begin::draw(app, f, area, &id, front);
    } else if tab.is_none() && front && let Some(action) = app.first_action() {
        let (title, words, label) = match action {
            Target::InstallHelp if app.frame.install_help => ("Get an agent",
                "Install Claude Code from https://claude.com/claude-code or Codex from https://openai.com/codex. Run claude or codex in a terminal to sign in, then reopen Mallee.", "Enter Back"),
            Target::InstallHelp => ("No agents here yet",
                "Mallee works with claude, codex, agy, grok, opencode and pi.", "Enter How to install one"),
            _ => ("No projects yet", "A project is a folder your agents work in. It doesn't need git.", "Enter Open a folder"),
        };
        line(f,x+5,y+3,w-6,title,view::HOME_TEXT.bold());
        f.render_widget(ratatui::widgets::Paragraph::new(words).style(view::HOME_META)
            .wrap(ratatui::widgets::Wrap { trim: true }),Rect::new(x+5,y+5,w-6,5));
        let button=Rect::new(x+5,y+if app.frame.install_help {11} else {8},label.len() as u16,1);
        line(f,button.x,button.y,button.width,label,view::home_key());
        app.frame.targets.push((button,action));
        line(f,x+2,y+h-1,w-3,&format!("{label}  ⌃C quit"),view::HOME_META);
    } else if let Some(Tab::Setup {app:id}) = tab {
        builder::settings(app,f,area,id);
    } else if let Some(Tab::Step {run,step,..}) = tab {
        runs::agent(app,f,area,run,step);
    } else if let Some(Tab::Begin { id, .. }) = tab {
        begin::draw(app, f, area, id, front);
    } else if matches!(tab, Some(Tab::Chooser)) {
        if let Some(data) = &app.frame.data {
            let mut items = vec![Target::Add(false)];
            items.extend(available(data).into_iter().map(Target::Row));
            let start = (app.frame.choose + 1).saturating_sub((h - 4) as usize);
            for (i, t) in items.into_iter().enumerate().skip(start).take((h - 4) as usize) {
                let text = match &t {
                    Target::Row(n) => &data.rows[*n].name,
                    _ => "New thread",
                };
                let py = y + 3 + (i - start) as u16;
                line(
                    f,
                    x + 2,
                    py,
                    w - 4,
                    text,
                    if i == app.frame.choose && front { view::home_key().bold() } else { view::HOME_TEXT },
                );
                app.frame.targets.push((Rect::new(x, py, w, 1), t));
            }
        }
    } else if !front && let Some(Tab::Thread(t)) = tab {
        if let Some((_, turns)) = app.frame.data.as_ref().and_then(|d| d.conversations.iter().find(|(key, _)| key == t)) {
            let mut lines = Vec::new();
            let mut previous = None;
            let settings = app.layout.thread();
            for item in turns {
                if !lines.is_empty() {
                    lines.push((String::new(), view::HOME_META));
                }
                let mut words = |sign: &str, text: &str, style| {
                    for (i, part) in preview_rows(text, (w - 8) as usize).enumerate() {
                        lines.push((format!("{}  {part}", if i == 0 { sign } else { " " }), style));
                    }
                };
                match &item.body {
                    Body::You { text, pictures, comments, .. } => {
                        if !text.is_empty() { words("❯", text, view::HOME_TEXT.bold()); }
                        for c in comments {
                            let name = c.file.rsplit('/').next().unwrap_or(&c.file);
                            words("❯", &format!("{name}, line {}  {}", c.line, c.text), view::home_key());
                        }
                        for p in pictures {
                            words("▣", &format!("{}  {} × {}", p.name, p.width, p.height), view::HOME_META);
                        }
                    }
                    Body::Agent { by, parts, why, .. } => {
                        let time = if item.at > 0 && previous.replace(item.at).is_none_or(|last| item.at.saturating_sub(last) >= 300) {
                            format!("  {}", view::clock(item.at))
                        } else {
                            String::new()
                        };
                        words(mallee::icons::of(by).mark, &format!("{by}{time}"), view::HOME_TEXT.bold());
                        for part in parts {
                            match part {
                                Part::Text(text) => words(" ", text, view::HOME_TEXT),
                                Part::Thought(text) if settings.thoughts == crate::tui::Detail::Expanded => words(" ", text, view::HOME_META),
                                Part::Did { what, target, .. } if settings.tools != crate::tui::Detail::Hidden => {
                                    words("≡", &view::cut(&format!("{what} {target}"), (w - 8) as usize), view::HOME_META)
                                }
                                _ => {}
                            }
                        }
                        if let Some(reason) = why {
                            words("✕", reason, view::HOME_META);
                        }
                    }
                    Body::Ask { text, answer, .. } => {
                        words("◆", text, view::HOME_TEXT);
                        if !answer.is_empty() {
                            words("❯", answer, view::HOME_TEXT);
                        }
                    }
                    Body::Note { text } => words(" ", text, view::HOME_META),
                    Body::App { name, text } => words("▦", &format!("{name}  {text}"), view::HOME_TEXT),
                    Body::Doc { name, version } | Body::Design { name, version } => words(" ", &format!("{name} · v{version}"), view::HOME_META),
                    Body::Run { title, .. } => words("▦", title, view::HOME_TEXT),
                }
            }
            let start = lines.len().saturating_sub((h - 6) as usize);
            for (i, (text, style)) in lines[start..].iter().enumerate() {
                line(f, x + 2, y + 3 + i as u16, w - 4, text, *style)
            }
        }
        line(f, x + 2, y + h - 2, w - 4, &format!("❯  Message {}, or type / to run an app", t.agent), view::HOME_META);
    } else if front {
        chat(app, f, area)
    }
}

fn tools(app: &mut App, f: &mut Frame, area: Rect, tab: Option<&Tab>, front: bool) {
    let Rect { x, y, width: w, height: h } = area;
    if front && app.frame.picker.as_ref().is_some_and(|p| p.right) {
        return picker::draw(&mut app.frame, f, area);
    }
    if let Some(Tab::Page{page:page @ (Page::Apps|Page::App(_))})=tab {
        return builder::draw(app,f,area,page);
    }
    if let Some(Tab::Run {run})=tab {
        return runs::draw(app,f,area,run);
    }
    if let Some(tab)=tab.filter(|t|documents::handles(t)) {
        return documents::draw(app,f,area,tab,front);
    }
    if matches!(tab, Some(Tab::Page { page: Page::Changes })) {
        return changes::draw(app, f, area, front);
    }
    if matches!(tab, Some(Tab::Page { page: Page::Usage })) {return usage::draw(app,f,area,front)}
    if matches!(tab, Some(Tab::Page { page: Page::Tasks })) {return tasks::draw(app,f,area,front)}
    if matches!(tab, Some(Tab::Page { page: Page::Inbox })) {return around::inbox(app,f,area,front)}
    if matches!(tab, Some(Tab::Page { page: Page::Jobs })) {
        return jobs::draw(app, f, area, front);
    }
    let body = Rect::new(x + 2, y + 3, w - 4, h - 4);
    if let Some(Tab::Terminal { tab }) = tab
        && let Some((&n, _)) = app.tabs.strip.shared.iter().find(|(_, t)| t.id == *tab)
    {
        let start = app.hits.borrow().len();
        app.draw_terminal(f, Rect::new(x, y + 2, w, h - 3), &crate::tabs::Tab::Terminal(n));
        // The legacy strip's actions use its single active terminal, not this pane.
        app.hits.borrow_mut().truncate(start);
        let target = Tab::Terminal { tab: tab.clone() };
        let click = if app.frame.focus.code() { Target::Strip(false) } else { Target::Open(target.clone()) };
        app.frame.targets.push((Rect::new(x, y + 2, w, h - 3), click));
        app.frame.targets.push((Rect::new(x + w - 1, y + 2, 1, 1), Target::Close(target)));
        if front && app.frame.right {
            app.frame.targets.push((Rect::new(x + w - 10, y + 2, 6, 1), Target::Back));
        }
        let shell = app.frame.data.as_ref().and_then(|d| d.shells.iter().find(|t| t.id == *tab));
        let hint = if let Some((id, warning, when)) = &app.frame.warned
            && id == tab && when.elapsed() < Duration::from_secs(5) {
            warning.clone()
        } else if let Some(t) = shell && let Some(status) = t.ended {
            let code = if status == 0 { String::new() } else { format!(": {status}") };
            format!("{} ended{code}.  Enter Run again", t.title)
        } else {
            if app.frame.focus.code() { return; }
            "⌃Q H to the agent  ⌃Q panes  every other key goes to the program".to_owned()
        };
        line(f, x + 1, y + h - 1, w - 2, &hint, view::HOME_META);
        return;
    }
    if matches!(tab, None | Some(Tab::Page { page: Page::New })) {
        line(f, x + 2, y + 3, w - 4, "Open something, or run a command", view::HOME_META);
    } else if front && app.page.is_some() {
        pages::draw(app, f, body)
    } else if front && let Some(mut held) = app.frame.held_page.take() {
        held.1.draw(app, f, body);
        app.frame.held_page = Some(held);
    } else if !front && let Some(mut held) = app.frame.other_page.take() {
        held.1.draw(app, f, body);
        app.frame.other_page = Some(held);
    }
    let hint = if front && !app.page_said.is_empty() && app.session.note == app.page_said {
        &app.page_said
    } else if app.layout.hints && app.frame.picker.is_none() && w >= 61 {
        "↑↓ choose  Enter open  Esc back to the agent  q close tab"
    } else if app.layout.hints && w >= 47 {
        "↑↓ choose  Enter open  Esc back to the agent"
    } else {
        "Esc back to the agent"
    };
    line(f, x + 2, y + h - 1, w - 3, hint, view::HOME_META);
}

pub(super) fn draw(app: &mut App, f: &mut Frame) {
    let Rect { width: w, height: h, .. } = f.area();
    app.frame.targets.clear();
    app.frame.input_area = None;
    app.frame.regions.clear();
    if w < 60 || h < 18 {
        return line(f, 0, 0, w, "Make the window at least 60 by 18.", view::HOME_META);
    }
    app.frame.right_x = None;
    app.frame.side_width = 0;
    if app.frame.focus.menu.is_some() { return focus::menu(&mut app.frame, f); }
    if app.frame.focus.mode.is_some() { return focus::draw(app, f); }
    let zoom = app.frame.zoom;
    let Some(data) = &app.frame.data else {
        if let Some(error) = &app.frame.load_error {
            let words = view::cut(&format!("This didn’t work: {}", error.lines().next().unwrap_or("")), (w - 4) as usize);
            line(f,2,2,w-4,&words,view::HOME_TEXT);
            line(f,2,3,w-4,"Your draft stays here.",view::HOME_META);
            for (x,label,target) in [(2,"Enter Try again",Target::RetryWorkspace),(20,"c Copy details",Target::CopyWorkspaceError(error.clone())),(38,"Esc Close",Target::QuitWorkspace)] {
                let width = label.len() as u16;
                line(f,x,5,width,label,view::home_key());
                app.frame.targets.push((Rect::new(x,5,width,1),target));
            }
            line(f,2,7,w-4,&app.frame.copied,view::HOME_META);
        } else if app.frame.loading_since.is_none() && app.frame.worker.is_some() {
            line(f,2,2,w-4,"Opening the workspace…  Esc Close",view::HOME_META);
        }
        return;
    };
    app.frame.fresh = app.session.conv.is_none() && app.frame.observed_thread.is_none()
        && app.frame.pending_thread.is_none() && matches!(current(&data.panes.left), Some(Tab::Thread(_)));
    let panes = data.panes.clone();
    let open = panes.right_open;
    let (side, mut left) = dimensions(w, app.layout.sidebar_width, app.frame.hidden || zoom, open);
    let room = w - side;
    let place = (app.frame.right, room, h);
    if place != app.frame.place {
        app.frame.place = place;
        app.request_frame(Request::Place(place.0, room, h));
    }
    let cols = |s: &PaneSide| if s.panes.len() == 2 && s.split == Split::Beside { 2u16 } else { 1 };
    let (a, b) = (cols(&panes.left), cols(&panes.right));
    if open && a + b > 2 && room >= 46 * a + 45 * b + 1 {
        left = (u32::from(room) * u32::from(2 * a) / u32::from(2 * a + 3 * b)) as u16;
        left = left.clamp(46 * a, room - 45 * b - 1);
    }
    let both = !zoom && left < room;
    let compact_doc=open && !both && !zoom && (app.frame.right||app.frame.docs.selected)
        && matches!(current(&panes.right),Some(Tab::Note{..}|Tab::Design{..}))
        && matches!(current(&panes.left),Some(Tab::Thread(_)));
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
    if both {
        divider(f, side + left)
    }
    for right in [false, true] {
        if right && !open {
            continue;
        }
        let s = if right { &panes.right } else { &panes.left };
        let single = open && !both;
        if single && !zoom && right != (app.frame.right||compact_doc) {
            continue;
        }
        if zoom && right != app.frame.right {
            continue;
        }
        let area = if both && right {
            Rect::new(side + left + 1, 0, room - left - 1, h)
        } else {
            Rect::new(side, 0, if both { left } else { room }, h)
        };
        if right {
            app.frame.right_x = Some(area.x)
        }
        let parts = regions(s, area, zoom || single, room);
        let collapsed = parts.len() == 1 && s.panes.len() == 2 && !zoom;
        for (r, i) in parts {
            let front = i == s.front as usize;
            let p = s.panes.get(i);
            let tab = p.and_then(|p| p.tabs.get(p.current as usize));
            app.frame.regions.push((r, right, i));
            if r.x > area.x {
                divider(f, r.x - 1)
            }
            if right {
                if compact_doc {
                    tools(app,f,Rect::new(r.x,r.y,r.width,r.height-3),tab,front);
                    documents::compact(app,f,r);
                }else{
                    tools(app, f, r, tab, front)
                }
            } else {
                left_pane(app, f, r, tab, front)
            }
            let merged = if collapsed && !single { merged_tabs(s) } else { None };
            if !single || zoom {
                for y in r.y..r.y + 2 {
                    line(f, r.x, y, r.width, &" ".repeat(r.width as usize), Style::new())
                }
                tabs(&mut app.frame, f, r, right, merged.as_ref().or(p), front);
            }
        }
    }
    if open && !both && !zoom {
        for y in 0..2 {
            line(f, side, y, room, &" ".repeat(room as usize), Style::new());
            line(f, side + room / 2, y, 1, "│", RULE);
        }
        for (right, s) in [(false, &panes.left), (true, &panes.right)] {
            let mid = room / 2;
            let strip = if right { Rect::new(side + mid + 1, 0, room - mid - 1, 2) } else { Rect::new(side, 0, mid, 2) };
            tabs(&mut app.frame, f, strip, right, merged_tabs(s).as_ref(), true)
        }
    }
    if app.decision().is_some() {
        f.render_widget(ratatui::widgets::Clear, Rect::new(0, h-4, w, 4));
        decision::draw(app, f);
    }else if !app.frame.program.show {around::notice(app,f)}
    if app.frame.program.show {program::draw(app,f)}

}
#[test]
fn frame_chat_dismisses_legacy_sidebar() {
    let mut app = crate::sizes::app("thread");
    app.layout.new_layout = true;
    for width in [54, 90] {
        app.focus_left();
        assert!(app.left_at.is_some());
        let (buffer, _) = view::off_screen(width, 32, |f| chat(&mut app, f, f.area()));
        let text: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
        assert!(!text.contains("PROJECTS") && text.contains("Message codex"), "{text}");
        assert!(app.left_at.is_none());
    }
}

#[test]
fn a_copied_thread_stays_in_the_selected_checkout() {
    let mut app = crate::sizes::app("thread");
    let copy = |cwd: &str| mallee::session::head(crate::Conversation {
        id: "same".into(), agent: "claude", cwd: cwd.into(), ..Default::default()
    }, &[]);
    app.session.heads = vec![copy("/first"), copy("/second")];
    let mut key = mallee::api::ThreadKey { agent: "claude".into(), id: "same".into(), cwd: "/second".into() };
    assert_eq!(app.frame_head(&key).unwrap().cwd, "/second");
    key.agent = "codex".into();
    assert!(app.frame_head(&key).is_none());
}

#[test]
fn frame_sizes() {
    assert_eq!(dimensions(110, 0, true, true), (0, 60));
    assert_eq!(dimensions(200, 0, false, true), (48, 60));
    assert_eq!(dimensions(120, 0, false, true), (37, 83));
    assert_eq!(dimensions(80, 0, false, true), (0, 80));
    assert_eq!(dimensions(170, 0, false, true), (43, 60));
    assert_eq!(dimensions(120, 0, true, true), (0, 60));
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
