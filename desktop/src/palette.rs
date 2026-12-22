//! ⌘K: threads, open tabs and jobs, files, notes and commands, matched as the TUI's ⌃K matches them.
use crate::compose::input::{Field, Input};
use crate::{
    OpenFolder, OpenSettings, Shell, Theme, TogglePanel, ToggleShell,
    catalog::{State, Thread, ThreadKey},
    icons::{agent_icon, state_glyph},
    machines::At,
    tabs::Tab,
};
use gpui::{
    Context, Div, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, Role, ScrollHandle, Stateful, Window,
    div, prelude::*, px,
};
use mallee::{
    alone, notes,
    places::{Worktree, host_label},
    worktrees::Key,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

macro_rules! svg {
    ($name:literal) => {
        Some(&include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/icons/", $name, ".svg"))[..])
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Threads,
    Tabs,
    Files,
    Notes,
    Worktrees,
    Commands,
    /// New thread, always last, under no heading.
    New,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Self::Threads => "Threads",
            Self::Tabs => "Tabs & terminals",
            Self::Files => "Files",
            Self::Notes => "Notes",
            Self::Worktrees => "Worktrees",
            Self::Commands => "Commands",
            Self::New => "",
        }
    }

    /// How many matches a group shows, as the TUI's ⌃K caps them.
    fn cap(self) -> usize {
        match self {
            Self::Threads => 30,
            Self::Files => 20,
            Self::Notes | Self::Worktrees => 10,
            Self::Tabs | Self::Commands | Self::New => usize::MAX,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Sidebar,
    Panel,
    Shell,
    NewShell,
    Review,
    ShowPlan,
    Factory,
    Stack,
    Worktree,
    Designs,
    Settings,
    OpenFolder,
}

/// What Enter on a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Go {
    /// A thread, with the root of the project whose list holds it (None for koala's).
    Thread(Option<String>, ThreadKey),
    /// A team thread, as `org/thread`.
    Team(String),
    Tab(Tab),
    Do(Command),
    /// The project's list narrowed to a worktree.
    Worktree(Key),
    /// A new thread (or koala) with what is typed as its first words.
    New { koala: bool },
}

#[derive(Clone, Debug)]
struct Row {
    group: Group,
    title: String,
    /// The second line of a thread or tab; beside the title on the others.
    meta: String,
    /// Title, meta and any other words it is found by, in lower case.
    hay: String,
    /// Where the title ends in it.
    named: usize,
    agent: Option<String>,
    state: State,
    icon: Option<&'static [u8]>,
    hint: String,
    go: Go,
}

impl Row {
    fn new(group: Group, title: String, meta: String, words: &str, go: Go) -> Self {
        let mut hay = title.to_lowercase();
        let named = hay.len();
        hay.push_str(&format!(" {meta} {words}").to_lowercase());
        Self { group, title, meta, hay, named, agent: None, state: State::Idle, icon: None, hint: String::new(), go }
    }
}

enum Event {
    Go(Go),
    New { koala: bool, words: String },
    Dismiss,
}

/// ⌘⏎ on macOS, ctrl ⏎ elsewhere: a new thread with what is typed.
const NEW_KEY: &str = if cfg!(target_os = "macos") { "⌘⏎" } else { "Ctrl+⏎" };

/// The checkout's files and notes, read once per checkout status and kept between opens.
#[derive(Default)]
pub(crate) struct Found {
    tree: Option<Worktree>,
    rows: Arc<Vec<Row>>,
    read: Option<(Worktree, gpui::Task<()>)>,
}

pub(crate) struct Palette {
    query: Input,
    /// What the rows were last filtered by, so caret moves do not change the pick.
    searched: String,
    focus: FocusHandle,
    /// Threads, tabs and commands; the files and notes in `found` go before the commands.
    rows: Vec<Row>,
    found: Arc<Vec<Row>>,
    reading: bool,
    shown: Vec<usize>,
    picked: usize,
    /// It was moved there, not only the best match.
    moved: bool,
    scroll: ScrollHandle,
    /// What had focus when it opened, focused again when it closes.
    back: Option<FocusHandle>,
}

impl EventEmitter<Event> for Palette {}

impl Palette {
    fn new(rows: Vec<Row>, back: Option<FocusHandle>, cx: &mut Context<Self>) -> Self {
        let mut palette = Self {
            query: Input::default(),
            searched: String::new(),
            focus: cx.focus_handle(),
            rows,
            found: Arc::default(),
            reading: false,
            shown: vec![],
            picked: 0,
            moved: false,
            scroll: ScrollHandle::new(),
            back,
        };
        palette.filter(None, false);
        palette
    }

    /// The `i`th row of threads, tabs, files, notes, worktrees, then commands.
    fn get(&self, i: usize) -> &Row {
        let split = self.rows.iter().position(|r| r.group >= Group::Worktrees).unwrap_or(self.rows.len());
        if i < split {
            &self.rows[i]
        } else if i < split + self.found.len() {
            &self.found[i - split]
        } else {
            &self.rows[i - self.found.len()]
        }
    }

    /// The rows that fit what is typed, each group capped, those whose title says it first. Files and notes wait for two letters, as in the TUI.
    /// The pick stays on what `picked` opens while that still fits. When a row picked by hand is gone after a `refresh`,
    /// nothing is picked until the person picks or types; otherwise the best match is picked.
    fn filter(&mut self, picked: Option<Go>, refresh: bool) {
        let was_at = self.picked;
        let q = self.query.buf.text.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        let wide = q.chars().count() >= 2;
        let (total, mut shown) = (self.rows.len() + self.found.len(), vec![]);
        let mut i = 0;
        while i < total {
            let group = self.get(i).group;
            let (mut by_title, mut others) = (vec![], vec![]);
            while i < total && self.get(i).group == group {
                let r = self.get(i);
                if !wide && matches!(group, Group::Files | Group::Notes | Group::Worktrees) {
                } else if group == Group::New || words.iter().all(|w| r.hay[..r.named].contains(w)) {
                    by_title.push(i);
                } else if words.iter().all(|w| r.hay.contains(w)) {
                    others.push(i);
                }
                i += 1;
            }
            shown.extend(by_title.into_iter().chain(others).take(group.cap()));
        }
        self.shown = shown;
        let kept = picked.and_then(|go| self.shown.iter().position(|&i| self.get(i).go == go));
        self.picked = if refresh && self.moved {
            kept.unwrap_or(self.shown.len())
        } else {
            self.moved &= kept.is_some();
            kept.unwrap_or(0)
        };
        if self.picked < self.shown.len() && (!refresh || self.picked != was_at) {
            self.scroll.scroll_to_item(self.child_of(self.picked));
        }
    }

    /// Read before `rows` or `found` are replaced: `shown` counts in the old ones.
    fn picked_go(&self) -> Option<Go> {
        self.shown.get(self.picked).map(|&i| self.get(i).go.clone())
    }

    fn set_found(&mut self, found: Arc<Vec<Row>>, cx: &mut Context<Self>) {
        let picked = self.picked_go();
        (self.found, self.reading) = (found, false);
        self.filter(picked, true);
        cx.notify();
    }

    fn pick(&mut self, by: isize, cx: &mut Context<Self>) {
        let n = self.shown.len() as isize;
        if n > 0 {
            // With nothing picked, down goes to the first and up to the last.
            let at = if by > 0 && self.picked as isize >= n { -1 } else { self.picked as isize };
            self.picked = (at + by).rem_euclid(n) as usize;
            self.moved = true;
            self.scroll.scroll_to_item(self.child_of(self.picked));
            cx.notify();
        }
    }

    /// A row's place among the list's children, after the headings and rules before it.
    fn child_of(&self, at: usize) -> usize {
        let mut groups = self.shown[..=at].iter().map(|&i| self.get(i).group).collect::<Vec<_>>();
        groups.dedup();
        at + groups.len() * 2 - 1
    }

    fn go(&mut self, at: usize, cx: &mut Context<Self>) {
        match self.shown.get(at).map(|&i| self.get(i).go.clone()) {
            Some(Go::New { koala }) => self.new_thread(koala, cx),
            Some(go) => cx.emit(Event::Go(go)),
            None => {}
        }
    }

    fn new_thread(&mut self, koala: bool, cx: &mut Context<Self>) {
        // New koala is found by its name, New thread by the words it starts with.
        let words = if koala { String::new() } else { self.query.buf.text.trim().to_owned() };
        cx.emit(Event::New { koala, words });
    }

    /// The New thread row's words: what is typed, quoted, and the project it starts in.
    fn title(&self, row: &Row) -> String {
        let q = self.query.buf.text.trim();
        match row.go {
            Go::New { koala: false } if q.is_empty() => format!("New thread in {}", row.meta),
            Go::New { koala: false } => format!("New thread “{q}” in {}", row.meta),
            _ => row.title.clone(),
        }
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.marked.is_some() {
            return;
        }
        let m = e.keystroke.modifiers;
        let plain = !m.modified();
        let ctrl = m.control && !m.platform && !m.alt && !m.shift;
        let secondary = if cfg!(target_os = "macos") { m.platform && !m.control } else { ctrl };
        match e.keystroke.key.as_str() {
            "escape" if plain => cx.emit(Event::Dismiss),
            "up" if plain => self.pick(-1, cx),
            "p" if ctrl => self.pick(-1, cx),
            "down" if plain => self.pick(1, cx),
            "n" if ctrl => self.pick(1, cx),
            "enter" if plain => {
                if !e.is_held {
                    self.go(self.picked, cx);
                }
            }
            "enter" if secondary && !m.alt && !m.shift => {
                if !e.is_held {
                    self.new_thread(false, cx);
                }
            }
            _ if self.query.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn row(&self, at: usize, row: &Row, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let on = at == self.picked;
        let hover = t.hov;
        let two = matches!(row.group, Group::Threads | Group::Tabs);
        let new = row.group == Group::New;
        let badge = div().flex().flex_none().w(px(27.)).items_center().justify_center().gap(px(2.));
        let badge = match (&row.agent, row.icon) {
            (Some(agent), _) => badge.child(agent_icon(agent, 14., t)).children(state_glyph(row.state, t)),
            (None, Some(icon)) => badge.child(gpui::svg().data(icon).size(px(14.)).flex_none().text_color(t.t2)),
            (None, None) => badge.children(state_glyph(row.state, t)),
        };
        let text = if two {
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().truncate().line_height(px(17.)).child(row.title.clone()))
                .child(div().truncate().text_size(px(12.)).line_height(px(15.)).text_color(t.t3).child(row.meta.clone()))
        } else {
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().flex_none().when(new, |d| d.flex_1().min_w_0().truncate()).child(self.title(row)))
                .when(!new, |d| d.child(div().min_w_0().truncate().text_size(px(13.)).text_color(t.t2).child(row.meta.clone())))
        };
        let hint = match &row.go {
            Go::Do(Command::Panel) => window.keystroke_text_for(&TogglePanel, cx),
            Go::Do(Command::Shell) => window.keystroke_text_for(&ToggleShell, cx),
            Go::Do(Command::OpenFolder) => window.keystroke_text_for(&OpenFolder, cx),
            Go::Do(Command::Settings) => window.keystroke_text_for(&OpenSettings, cx),
            Go::New { koala: false } => NEW_KEY.into(),
            _ if on && row.hint.is_empty() => "⏎".into(),
            _ => row.hint.clone(),
        };
        div()
            .id(at)
            .debug_selector(move || format!("palette-row-{at}"))
            .role(Role::ListBoxOption)
            .aria_label(row.title.clone())
            .aria_selected(on)
            .flex()
            .flex_none()
            .items_center()
            .h(px(if two { 44. } else { 32. }))
            .px(px(10.))
            .gap(px(10.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(on, |r| r.bg(t.sel))
            .when(!on, |r| r.hover(move |s| s.bg(hover)))
            .child(badge)
            .child(text)
            .child(div().flex_none().text_size(px(12.)).text_color(t.t3).child(hint))
            .on_click(cx.listener(move |p, _, _, cx| {
                p.picked = at;
                p.go(at, cx);
            }))
    }
}

/// The checkout's files and notes, read off the main thread when the palette opens.
fn found(root: &Path) -> Vec<Row> {
    let mut rows: Vec<Row> = alone::checkout_files(root)
        .unwrap_or_default()
        .into_iter()
        .map(|path| {
            let (dir, name) = path.rsplit_once('/').map_or(("", path.as_str()), |(d, n)| (d, n));
            let mut row = Row::new(Group::Files, name.to_owned(), dir.to_owned(), "", Go::Tab(Tab::File(root.join(&path))));
            row.icon = svg!("file");
            row
        })
        .collect();
    let notes = notes::repo_dir_in(root).and_then(|dir| notes::read_files(&dir).ok()).unwrap_or_default();
    rows.extend(notes.into_iter().map(|n| {
        let mut row = Row::new(Group::Notes, n.title, n.slug.clone(), "", Go::Tab(Tab::Note(n.slug)));
        row.icon = svg!("note");
        row
    }));
    rows
}

impl Field for Palette {
    fn input(&self) -> &Input {
        &self.query
    }
    fn input_mut(&mut self) -> &mut Input {
        &mut self.query
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.focus
    }

    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = &mut self.query.buf.text;
        if text.contains(['\n', '\r', '\t']) {
            *text = text.replace(['\n', '\r', '\t'], " ");
        }
        window.notify_text_input_changed(&self.focus);
        let query = self.query.buf.text.trim();
        if self.searched != query {
            self.searched = query.to_owned();
            let picked = self.picked_go().filter(|_| self.moved);
            self.filter(picked, false);
        }
        cx.notify();
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Drawn after what is behind it, which may have taken the keyboard: a thread that opened by itself does.
        // It gets it back at the end: what had it before can be gone.
        if !self.focus.contains_focused(window, cx) {
            self.back = window.focused(cx).or(self.back.take());
            window.focus(&self.focus, cx);
        }
        let t = cx.global::<Theme>();
        let dark = t.bg.l < 0.5;
        let mut list = div()
            .id("palette-rows")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .max_h(window.viewport_size().height - px(114. + 46. + 32. + 48.))
            .px(px(6.))
            .pt(px(2.))
            .pb(px(8.))
            .flex()
            .flex_col();
        let mut group = None;
        for (at, &i) in self.shown.iter().enumerate() {
            let row = self.get(i);
            if group != Some(row.group) {
                if group.is_some() {
                    list = list.child(div().flex_none().h(px(1.)).mx(px(4.)).my(px(6.)).bg(t.line));
                }
                group = Some(row.group);
                list = list.when(row.group != Group::New, |l| l.child(
                    div()
                        .flex_none()
                        .px(px(10.))
                        .pt(px(if at == 0 { 4. } else { 8. }))
                        .pb(px(4.))
                        .text_size(px(11.5))
                        .line_height(px(14.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.t3)
                        .child(row.group.name()),
                ));
            }
            list = list.child(self.row(at, row, window, cx));
        }
        if self.shown.is_empty() {
            let note = if self.reading { "Reading files and notes…" } else { "No matches." };
            list = list.child(div().px(px(10.)).py(px(8.)).text_color(t.t3).child(note));
        }
        let field = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(46.))
            .px(px(14.))
            .gap(px(10.))
            .border_b_1()
            .border_color(t.line)
            .child(icon!("search", t.t2))
            .child(
                self.bind_field(
                    self.field("Search threads, files, notes and commands".into(), 20., t, cx)
                        .text_size(px(15.))
                        .line_height(px(20.))
                        .whitespace_nowrap()
                        .overflow_hidden(),
                    cx,
                )
                .id("palette-query")
                .role(Role::SearchInput)
                .aria_label("Search")
                .aria_value(self.query.buf.text.clone())
                .flex_1()
                .min_w_0()
                .on_key_down(cx.listener(Self::key_down)),
            )
            .child(div().flex_none().text_size(px(11.5)).text_color(t.t3).child("Esc"));
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(32.))
            .px(px(14.))
            .gap(px(16.))
            .border_t_1()
            .border_color(t.line)
            .text_size(px(11.5))
            .text_color(t.t3)
            .child("↑↓ move")
            .child("⏎ open")
            .child(format!("{NEW_KEY} new thread"))
            .child(div().flex_1())
            .child(window.keystroke_text_for(&crate::OpenPalette, cx));
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(114.))
            .bg(gpui::black().opacity(if dark { 0.46 } else { 0.2 }))
            .occlude()
            .key_context("Palette")
            // Window keys bound before key_down stay behind the palette: Tab moves the pick, ⌘W closes it.
            .on_action(cx.listener(|p, _: &crate::Next, _, cx| p.pick(1, cx)))
            .on_action(cx.listener(|p, _: &crate::Previous, _, cx| p.pick(-1, cx)))
            .on_action(cx.listener(|_, _: &crate::Close, _, cx| cx.emit(Event::Dismiss)))
            .on_action(|_: &TogglePanel, _, _| {})
            .on_action(|_: &ToggleShell, _, _| {})
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(Event::Dismiss)))
            .child(
                div()
                    .id("palette")
                    .debug_selector(|| "palette".into())
                    .role(Role::Dialog)
                    .aria_label("Search")
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(px(604.))
                    .flex()
                    .flex_col()
                    .bg(t.pop)
                    .border_1()
                    .border_color(t.line2)
                    .rounded(px(12.))
                    .shadow_lg()
                    .overflow_hidden()
                    .text_size(px(13.5))
                    .line_height(px(18.))
                    .text_color(t.t1)
                    .child(field)
                    .child(list)
                    .child(footer),
            )
    }
}

/// ⌘K from anywhere in the window, a focused field or none.
pub(crate) fn open(_: &crate::OpenPalette, cx: &mut gpui::App) {
    // The window is still dispatching the key; open it once that is done.
    if let Some(window) = crate::shell_window(cx) {
        cx.defer(move |cx| {
            window.update(cx, |shell, window, cx| shell.toggle_palette(window, cx)).ok();
        });
    }
}

impl Shell {
    /// Every thread, then the open tabs and this checkout's jobs, then the commands that apply here.
    fn palette_rows(&self, cx: &Context<Self>) -> Vec<Row> {
        let mut rows = vec![];
        if let Some(data) = &self.data {
            let name = |project: Option<usize>| project.and_then(|i| data.projects.get(i)).map(|p| p.name());
            let mut add = |t: &Thread, list: Option<usize>, root: bool| {
                let title = if root { "koala" } else { self.marks.name(t) };
                let meta = name(t.project.or(list)).into_iter().map(str::to_owned).chain([t.place()]).collect::<Vec<_>>();
                let words = format!("{} {}", t.head.agent, t.head.asked);
                let list_root = list.map(|i| data.projects[i].root.clone());
                let mut row = Row::new(Group::Threads, title.to_owned(), meta.join(" · "), &words, Go::Thread(list_root, t.key()));
                row.agent = Some(if root { "koala".into() } else { t.head.agent.clone() });
                row.state = t.state;
                rows.push(row);
            };
            fn walk(t: &Thread, list: Option<usize>, add: &mut impl FnMut(&Thread, Option<usize>, bool)) {
                for sub in &t.subs {
                    add(sub, list, false);
                    walk(sub, list, add);
                }
            }
            add(&data.koala, None, true);
            walk(&data.koala, None, &mut add);
            for (i, project) in data.projects.iter().enumerate() {
                for t in &project.threads {
                    add(t, Some(i), false);
                    walk(t, Some(i), &mut add);
                }
            }
        }
        for team in self.relay.iter().flat_map(|r| r.read(cx).threads(&self.marks.archived)) {
            let (org, name) = team.log.split_once('/').unwrap_or(("", &team.log));
            rows.push(Row::new(Group::Threads, format!("◇ {name}"), org.to_owned(), "team", Go::Team(team.log.clone())));
        }
        let place = self.thread().map(|t| {
            let project = self.status_project().map(|p| p.name().to_owned());
            project.into_iter().chain([t.place()]).collect::<Vec<_>>().join(" · ")
        });
        let place = place.unwrap_or_default();
        let open = self.current_tabs().map(|t| t.other.clone()).unwrap_or_default();
        let jobs = self.job_list.as_ref().map(|j| j.read(cx).rows.clone()).unwrap_or_default();
        for tab in &open {
            let (kind, icon, hint) = match tab {
                Tab::File(_) => ("file", svg!("file"), "Tab"),
                Tab::Diff(_) => ("diff", svg!("split"), "Tab"),
                Tab::Uncommitted(_) => ("uncommitted", svg!("split"), "Tab"),
                Tab::Committed(_) => ("committed", svg!("split"), "Tab"),
                Tab::Note(_) => ("note", svg!("note"), "Tab"),
                Tab::Review => ("review", svg!("review"), "Tab"),
                Tab::Preview(_) => ("preview", svg!("globe"), "Tab"),
                Tab::Shell(_) => ("shell", svg!("term"), "Terminal"),
                Tab::Job(_) => ("job", svg!("term"), "Terminal"),
            };
            let job = jobs.iter().rev().find(|j| matches!(tab, Tab::Job(n) if *n == j.job.run.name));
            let title = format!("{} · {kind}{}", self.tab_label(tab, cx), job.map_or("", job_word));
            let mut row = Row::new(Group::Tabs, title, place.clone(), "", Go::Tab(tab.clone()));
            row.hint = hint.into();
            match job {
                Some(job) => row.state = job_state(job),
                None => row.icon = icon,
            }
            rows.push(row);
        }
        let mut named = vec![];
        for job in jobs.iter().rev() {
            let name = &job.job.run.name;
            if named.contains(name) || open.contains(&Tab::Job(name.clone())) {
                continue;
            }
            named.push(name.clone());
            let mut row = Row::new(Group::Tabs, format!("{name} · job{}", job_word(job)), place.clone(), "", Go::Tab(Tab::Job(name.clone())));
            (row.state, row.hint) = (job_state(job), "Terminal".into());
            rows.push(row);
        }
        for e in self.worktree_entries() {
            let host = host_label(&e.key.machine);
            let place = if e.branch.is_empty() || e.branch == e.name { host } else { format!("{} · {host}", e.branch) };
            let mut row = Row::new(Group::Worktrees, e.name, place, "worktree", Go::Worktree(e.key));
            row.icon = svg!("branch");
            rows.push(row);
        }
        let side = if self.sidebar_away() { "Show sidebar" } else { "Hide sidebar" };
        let panel = if self.panel.is_some() { "Hide right sidebar" } else { "Show right sidebar" };
        let mut commands = vec![(side, svg!("sidebar"), Command::Sidebar), (panel, svg!("inspector"), Command::Panel)];
        if self.selected.is_some() {
            commands.extend([("Open shell", svg!("term"), Command::Shell), ("New shell", svg!("term"), Command::NewShell)]);
            commands.push(("Review", svg!("review"), Command::Review));
        }
        if self.document.as_ref().is_some_and(|d| d.read(cx).has_plan()) {
            commands.push(("Show the plan", svg!("note"), Command::ShowPlan));
        }
        let project = self.status_project().map(|p| p.name().to_owned()).unwrap_or_default();
        let branch = self.found_tree().map(|t| t.branch.clone()).filter(|b| !b.is_empty());
        if branch.is_some() {
            commands.extend([
                ("Stack · restack branch", svg!("stack"), Command::Stack),
                ("Worktree · switch or create", svg!("branch"), Command::Worktree),
            ]);
        }
        if self.project().is_some() {
            commands.push(("Designs", svg!("design"), Command::Designs));
            commands.push(("Factory", svg!("stack"), Command::Factory));
        }
        commands.push(("Open folder…", svg!("folder"), Command::OpenFolder));
        commands.push(("Settings", svg!("gear"), Command::Settings));
        for (title, icon, command) in commands {
            let meta = match command {
                Command::Shell | Command::NewShell => place.clone(),
                Command::Stack => format!("{project} · {}", branch.as_deref().unwrap_or_default()),
                Command::Worktree => project.clone(),
                Command::Factory => self.project().map(|p| p.name().to_owned()).unwrap_or_default(),
                Command::Sidebar | Command::Panel | Command::Review | Command::ShowPlan | Command::Designs | Command::OpenFolder | Command::Settings => String::new(),
            };
            let mut row = Row::new(Group::Commands, title.into(), meta, "", Go::Do(command));
            row.icon = icon;
            rows.push(row);
        }
        if let Some(project) = self.project() {
            let name = project.name().to_owned();
            let mut koala = Row::new(Group::Commands, "New koala".into(), name.clone(), "", Go::New { koala: true });
            koala.agent = Some("koala".into());
            let mut new = Row::new(Group::New, "New thread".into(), name, "", Go::New { koala: false });
            new.icon = svg!("plus");
            rows.extend([koala, new]);
        }
        rows
    }

    pub(crate) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return self.close_palette(window, cx);
        }
        if self.inbox.is_some() {
            self.toggle_inbox(window, cx);
        }
        let rows = self.palette_rows(cx);
        self.leave_menus(window, cx);
        let back = self.close_worktrees(window, cx);
        let palette = cx.new(|cx| Palette::new(rows, back, cx));
        cx.subscribe_in(&palette, window, |shell, _, event: &Event, window, cx| match event {
            Event::Dismiss => shell.close_palette(window, cx),
            Event::Go(go) => {
                shell.close_palette(window, cx);
                shell.palette_go(go.clone(), cx);
                if matches!(go, Go::Worktree(_)) {
                    shell.focus_filter(window, cx);
                }
            }
            Event::New { koala, words } => {
                shell.close_palette(window, cx);
                shell.in_notes = false;
                shell.open_new_thread(*koala, words, cx);
            }
        })
        .detach();
        let focus = palette.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.palette = Some(palette);
        self.read_found(cx);
        self.worktrees_for_palette(cx);
        cx.notify();
    }

    /// The open palette's own rows again, once more worktrees are known.
    pub(crate) fn refresh_palette(&mut self, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.clone() else { return };
        let rows = self.palette_rows(cx);
        palette.update(cx, |p, cx| {
            let picked = p.picked_go();
            p.rows = rows;
            p.filter(picked, true);
            cx.notify();
        });
    }

    fn found_tree(&self) -> Option<&Worktree> {
        self.tree.as_ref().filter(|_| self.selected.is_some())
    }

    /// The open palette gets this checkout's files and notes: kept from the last read while the tree is the same,
    /// else read once in the background. Called again when the tree arrives or changes.
    pub(crate) fn read_found(&mut self, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.clone() else { return };
        let Some(tree) = self.found_tree().cloned() else { return };
        if self.found.tree.as_ref() == Some(&tree) {
            let rows = self.found.rows.clone();
            return palette.update(cx, |p, cx| p.set_found(rows, cx));
        }
        palette.update(cx, |p, cx| {
            p.set_found(Arc::default(), cx);
            p.reading = true;
        });
        if self.found.read.as_ref().is_some_and(|(t, _)| *t == tree) {
            return;
        }
        let root = PathBuf::from(&tree.path);
        let read = cx.background_spawn(async move { found(&root) });
        let task = cx.spawn(async move |this, cx| {
            let rows = Arc::new(read.await);
            this.update(cx, |shell, cx| {
                if let Some((tree, _)) = shell.found.read.take() {
                    (shell.found.tree, shell.found.rows) = (Some(tree), rows);
                    shell.read_found(cx);
                }
            })
            .ok();
        });
        self.found.read = Some((tree, task));
    }

    /// Focus goes back where it was; a target that takes focus (a thread's composer, a shell) takes it after.
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.take() else { return };
        let back = palette.read(cx).back.clone();
        self.focus_back(back, window, cx);
    }

    /// Focus as a popover found it; with none, the open thread's composer.
    pub(crate) fn focus_back(&mut self, back: Option<FocusHandle>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = &self.document {
            doc.update(cx, |v, cx| {
                v.compose.read_again();
                cx.notify();
            });
        }
        match back {
            Some(back) => window.focus(&back, cx),
            None => self.focus_composer(cx),
        }
        cx.notify();
    }

    /// The open thread's composer has the keyboard, when it is what is shown.
    pub(crate) fn focus_composer(&mut self, cx: &mut Context<Self>) {
        if let Some(doc) = self.document.as_ref().filter(|_| self.active_tab().is_none()) {
            doc.update(cx, |v, cx| {
                v.compose.focus_on_open = true;
                cx.notify();
            });
        }
    }

    /// Opens a thread in the project list that holds it (None: koala's), its composer focused.
    pub(crate) fn go_thread(&mut self, list: Option<String>, key: ThreadKey, cx: &mut Context<Self>) {
        let list = list.and_then(|root| self.data.as_ref()?.projects.iter().position(|p| p.root == root));
        if let Some(i) = list.filter(|&i| i != self.project) {
            (self.project, self.earlier) = (i, false);
        }
        self.project_folded = false;
        self.select(key, cx);
        if let Some(doc) = self.document.as_ref().filter(|_| self.active_tab().is_none()) {
            doc.update(cx, |v, _| v.compose.focus_on_open = true);
        }
    }

    fn palette_go(&mut self, go: Go, cx: &mut Context<Self>) {
        match go {
            Go::Thread(list, key) => {
                self.go_thread(list, key, cx);
                // The thread was asked for, not the tab last open beside it.
                self.activate_tab(0, cx);
            }
            Go::Team(log) => self.open_team(log, cx),
            Go::Tab(tab) => self.open_tab(tab, cx),
            Go::New { .. } => {}
            Go::Worktree(key) => {
                if self.sidebar_away() {
                    self.toggle_sidebar(cx);
                }
                self.show_worktree(Some(key), cx);
            }
            Go::Do(Command::Sidebar) => self.toggle_sidebar(cx),
            Go::Do(Command::Panel) => self.toggle_panel(cx),
            Go::Do(Command::Stack) => {
                if let Some(path) = self.tree.as_ref().map(|t| t.path.clone()) {
                    self.open_machines(At::Stack(path), cx);
                }
            }
            Go::Do(Command::Worktree) => self.open_machines(At::New, cx),
            Go::Do(Command::Designs) => self.open_designs(cx),
            Go::Do(Command::OpenFolder) => self.open_folder(cx),
            Go::Do(Command::Settings) => crate::settings::open(&OpenSettings, cx),
            Go::Do(Command::Shell) => {
                // Opens or shows a shell; unlike ⌃` it never hides one.
                let open = self.current_tabs().and_then(|t| t.other.iter().find(|t| matches!(t, Tab::Shell(_))).cloned());
                self.open_tab(open.unwrap_or(Tab::Shell(1)), cx);
            }
            Go::Do(Command::NewShell) => {
                let shell = self.current_tabs().map_or(Tab::Shell(1), |t| t.next_shell());
                self.open_tab(shell, cx);
            }
            Go::Do(Command::Factory) => self.open_factory(self.project, cx),
            Go::Do(Command::Review) => self.open_tab(Tab::Review, cx),
            Go::Do(Command::ShowPlan) => {
                self.activate_tab(0, cx);
                if let Some(doc) = &self.document {
                    doc.update(cx, |v, cx| v.reopen_plan(cx));
                }
            }
        }
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl Shell {
    /// `MALLEE_DESKTOP_PALETTE=<query>`: opens ⌘K, types the query and saves `MALLEE_DESKTOP_SHOT`.
    /// With `MALLEE_DESKTOP_FRAMES=<dir>` it saves a frame every 100 ms, then moves down and opens the row.
    pub(crate) fn proof_palette(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(query) = std::env::var("MALLEE_DESKTOP_PALETTE") else { return false };
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        let shot = std::env::var_os("MALLEE_DESKTOP_SHOT").unwrap();
        let frames = std::env::var_os("MALLEE_DESKTOP_FRAMES").map(PathBuf::from);
        cx.spawn(async move |_, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(std::time::Duration::from_millis(ms));
            let window = cx.update(|cx| cx.windows()[0]);
            let mut n = 0;
            let mut save = |cx: &mut gpui::AsyncApp, path: Option<PathBuf>| {
                let path = path.or_else(|| frames.as_ref().map(|dir| dir.join(format!("frame-{n:04}.png"))));
                n += 1;
                window
                    .update(cx, |_, w, cx| {
                        w.draw(cx).clear(cx);
                        if let Some(path) = path {
                            w.render_to_image().expect("render").save(path).expect("save");
                        }
                    })
                    .ok();
            };
            let key = |cx: &mut gpui::AsyncApp, key: &str| {
                let stroke = gpui::Keystroke::parse_with_os(key, cx.update(|cx| cx.platform_info().os));
                window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke.expect("key"), cx)).ok();
            };
            wait(2500).await;
            for _ in 0..5 {
                save(cx, None);
                wait(100).await;
            }
            if let Some(shell) = window.downcast::<Shell>() {
                shell.update(cx, |s, window, cx| s.toggle_palette(window, cx)).ok();
            }
            for c in query.chars() {
                wait(150).await;
                save(cx, None);
                key(cx, &if c == ' ' { "space".into() } else { c.to_string() });
            }
            for _ in 0..15 {
                wait(100).await;
                save(cx, None);
            }
            if frames.is_some() {
                for k in ["down", "down", "up", "enter"] {
                    key(cx, k);
                    for _ in 0..6 {
                        wait(100).await;
                        save(cx, None);
                    }
                }
                for _ in 0..15 {
                    wait(100).await;
                    save(cx, None);
                }
            }
            save(cx, Some(PathBuf::from(shot)));
            cx.update(|cx| cx.quit());
        })
        .detach();
        true
    }
}

fn job_word(job: &crate::jobs::JobInfo) -> &'static str {
    match job_state(job) {
        State::Working => " · running",
        State::Failed => " · failed",
        _ => " · done",
    }
}

fn job_state(job: &crate::jobs::JobInfo) -> State {
    if job.job.status.live() {
        State::Working
    } else if job.failed() {
        State::Failed
    } else {
        State::Done
    }
}

#[cfg(test)]
mod tests;
