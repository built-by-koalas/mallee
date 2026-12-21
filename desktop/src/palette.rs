//! ⌘K: threads, open tabs and jobs, files, notes and commands, matched as the TUI's ⌃K matches them.
use crate::compose::input::{Field, Input};
use crate::{
    Shell, Theme, TogglePanel, ToggleShell,
    catalog::{State, Thread, ThreadKey},
    icons::{agent_icon, state_glyph},
    tabs::Tab,
};
use gpui::{
    Context, Div, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, Role, ScrollHandle, Stateful, Window,
    div, prelude::*, px,
};
use mallee::{alone, notes};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Threads,
    Tabs,
    Files,
    Notes,
    Commands,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Self::Threads => "Threads",
            Self::Tabs => "Tabs & terminals",
            Self::Files => "Files",
            Self::Notes => "Notes",
            Self::Commands => "Commands",
        }
    }

    /// How many matches a group shows, as the TUI's ⌃K caps them.
    fn cap(self) -> usize {
        match self {
            Self::Threads => 30,
            Self::Files => 20,
            Self::Notes => 10,
            Self::Tabs | Self::Commands => usize::MAX,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Sidebar,
    Panel,
    Shell,
    NewShell,
}

/// What Enter on a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Go {
    /// A thread, with the project whose list holds it (None for koala's).
    Thread(Option<usize>, ThreadKey),
    Tab(Tab),
    Do(Command),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    File,
    Diff,
    Term,
    Note,
    Sidebar,
    Panel,
}

#[derive(Clone, Debug)]
struct Row {
    group: Group,
    title: String,
    /// The second line of a thread or tab; beside the title on the others.
    meta: String,
    /// What the row is matched against besides its title and meta.
    words: String,
    agent: Option<String>,
    state: State,
    mark: Option<Mark>,
    hint: String,
    go: Go,
}

impl Row {
    fn new(group: Group, title: String, meta: String, go: Go) -> Self {
        Self { group, title, meta, words: String::new(), agent: None, state: State::Idle, mark: None, hint: String::new(), go }
    }

    fn two_lines(&self) -> bool {
        matches!(self.group, Group::Threads | Group::Tabs)
    }
}

pub(crate) enum Event {
    Go(Go),
    Dismiss,
}

pub(crate) struct Palette {
    query: Input,
    focus: FocusHandle,
    rows: Vec<Row>,
    shown: Vec<usize>,
    picked: usize,
    scroll: ScrollHandle,
    pub(crate) read: Option<gpui::Task<()>>,
    /// What had focus when it opened, focused again when it closes.
    back: Option<FocusHandle>,
}

impl EventEmitter<Event> for Palette {}

impl Palette {
    fn new(rows: Vec<Row>, checkout: Option<PathBuf>, back: Option<FocusHandle>, cx: &mut Context<Self>) -> Self {
        let read = checkout.map(|root| {
            let found = cx.background_spawn(async move { found(&root) });
            cx.spawn(async move |this, cx| {
                let found = found.await;
                this.update(cx, |p, cx| {
                    p.rows.extend(found);
                    p.rows.sort_by_key(|r| r.group);
                    p.read = None;
                    p.filter();
                    cx.notify();
                })
                .ok();
            })
        });
        let mut palette =
            Self { query: Input::default(), focus: cx.focus_handle(), rows, shown: vec![], picked: 0, scroll: ScrollHandle::new(), read, back };
        palette.filter();
        palette
    }

    /// The rows that fit what is typed, each group capped. Files and notes wait for a word.
    fn filter(&mut self) {
        let q = self.query.buf.text.trim();
        let picked = self.shown.get(self.picked).map(|&i| self.rows[i].go.clone());
        let mut taken = (Group::Threads, 0);
        self.shown = (0..self.rows.len())
            .filter(|&i| {
                let r = &self.rows[i];
                if q.is_empty() && matches!(r.group, Group::Files | Group::Notes) {
                    return false;
                }
                if !mallee::fits(q, &format!("{} {} {}", r.title, r.meta, r.words)) {
                    return false;
                }
                taken = if taken.0 == r.group { (r.group, taken.1 + 1) } else { (r.group, 1) };
                taken.1 <= r.group.cap()
            })
            .collect();
        // The pick stays on its row while it still fits, else goes to the best match.
        self.picked = picked.and_then(|go| self.shown.iter().position(|&i| self.rows[i].go == go)).unwrap_or(0);
    }

    fn pick(&mut self, by: isize, cx: &mut Context<Self>) {
        let n = self.shown.len() as isize;
        if n > 0 {
            self.picked = (self.picked as isize + by).rem_euclid(n) as usize;
            self.scroll.scroll_to_item(self.child_of(self.picked));
            cx.notify();
        }
    }

    /// A row's place among the list's children, after the headings and rules before it.
    fn child_of(&self, at: usize) -> usize {
        let mut groups = self.shown[..=at].iter().map(|&i| self.rows[i].group).collect::<Vec<_>>();
        groups.dedup();
        at + groups.len() * 2 - 1
    }

    fn go(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(&i) = self.shown.get(at) {
            cx.emit(Event::Go(self.rows[i].go.clone()));
        }
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.marked.is_some() {
            return;
        }
        let m = e.keystroke.modifiers;
        let plain = !m.modified();
        let ctrl = m.control && !m.platform && !m.alt && !m.shift;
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
            _ if self.query.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn row(&self, at: usize, row: &Row, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let on = at == self.picked;
        let hover = t.hov;
        let two = row.two_lines();
        let badge = div().flex().flex_none().w(px(27.)).items_center().justify_center().gap(px(2.));
        let badge = match (&row.agent, row.mark) {
            (Some(agent), _) => badge.child(agent_icon(agent, 14., t)).children(state_glyph(row.state, t)),
            (None, Some(mark)) => badge.child(match mark {
                Mark::File => icon!("file", t.t2).size(px(14.)),
                Mark::Diff => icon!("split", t.t2).size(px(14.)),
                Mark::Term => icon!("term", t.t2).size(px(14.)),
                Mark::Note => icon!("note", t.t2).size(px(14.)),
                Mark::Sidebar => icon!("sidebar", t.t2).size(px(14.)),
                Mark::Panel => icon!("inspector", t.t2).size(px(14.)),
            }),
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
                .child(div().flex_none().child(row.title.clone()))
                .child(div().min_w_0().truncate().text_size(px(13.)).text_color(t.t2).child(row.meta.clone()))
        };
        let hint = match &row.go {
            Go::Do(Command::Panel) => window.keystroke_text_for(&TogglePanel, cx),
            Go::Do(Command::Shell) => window.keystroke_text_for(&ToggleShell, cx),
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
            let mut row = Row::new(Group::Files, name.to_owned(), dir.to_owned(), Go::Tab(Tab::File(root.join(&path))));
            row.mark = Some(Mark::File);
            row
        })
        .collect();
    let notes = notes::repo_dir_in(root).and_then(|dir| notes::read_files(&dir).ok()).unwrap_or_default();
    rows.extend(notes.into_iter().map(|n| {
        let mut row = Row::new(Group::Notes, n.title, n.slug.clone(), Go::Tab(Tab::Note(n.slug)));
        row.mark = Some(Mark::Note);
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
        self.filter();
        self.scroll.scroll_to_item(0);
        cx.notify();
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            let row = &self.rows[i];
            if group != Some(row.group) {
                if group.is_some() {
                    list = list.child(div().flex_none().h(px(1.)).mx(px(4.)).my(px(6.)).bg(t.line));
                }
                group = Some(row.group);
                list = list.child(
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
                );
            }
            list = list.child(self.row(at, row, window, cx));
        }
        if self.shown.is_empty() {
            let note = if self.read.is_some() { "Reading files and notes…" } else { "No matches." };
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
    // ponytail: the one window when none is active (a run in the background); pick by focus if there are more.
    let window = cx.active_window().or_else(|| cx.windows().first().copied());
    if let Some(window) = window.and_then(|w| w.downcast::<Shell>()) {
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
                let title = if root { "koala" } else { t.title() };
                let meta = name(t.project.or(list)).into_iter().map(str::to_owned).chain([t.place()]).collect::<Vec<_>>();
                let mut row = Row::new(Group::Threads, title.to_owned(), meta.join(" · "), Go::Thread(list, t.key()));
                row.words = format!("{} {}", t.head.agent, t.head.asked);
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
        let place = self.thread().map(|t| {
            let project = self.status_project().map(|p| p.name().to_owned());
            project.into_iter().chain([t.place()]).collect::<Vec<_>>().join(" · ")
        });
        let place = place.unwrap_or_default();
        let open = self.current_tabs().map(|t| t.other.clone()).unwrap_or_default();
        let jobs = self.job_list.as_ref().map(|j| j.read(cx).rows.clone()).unwrap_or_default();
        for tab in &open {
            let (kind, mark, hint) = match tab {
                Tab::File(_) => ("file", Mark::File, "Tab"),
                Tab::Diff(_) => ("diff", Mark::Diff, "Tab"),
                Tab::Note(_) => ("note", Mark::Note, "Tab"),
                Tab::Shell(_) => ("shell", Mark::Term, "Terminal"),
                Tab::Job(_) => ("job", Mark::Term, "Terminal"),
            };
            let job = jobs.iter().rev().find(|j| matches!(tab, Tab::Job(n) if *n == j.job.run.name));
            let mut row = Row::new(Group::Tabs, format!("{} · {kind}", tab.label()), place.clone(), Go::Tab(tab.clone()));
            row.mark = Some(mark);
            row.hint = hint.into();
            if let Some(job) = job {
                row.title.push_str(job_word(job));
                (row.mark, row.state) = (None, job_state(job));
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
            let mut row = Row::new(Group::Tabs, format!("{name} · job{}", job_word(job)), place.clone(), Go::Tab(Tab::Job(name.clone())));
            (row.state, row.hint) = (job_state(job), "Terminal".into());
            rows.push(row);
        }
        let side = if self.hidden { "Show sidebar" } else { "Hide sidebar" };
        let panel = if self.panel.is_some() { "Hide right sidebar" } else { "Show right sidebar" };
        let mut commands = vec![(side, Mark::Sidebar, Command::Sidebar), (panel, Mark::Panel, Command::Panel)];
        if self.selected.is_some() {
            commands.extend([("Open shell", Mark::Term, Command::Shell), ("New shell", Mark::Term, Command::NewShell)]);
        }
        for (title, mark, command) in commands {
            let mut row = Row::new(Group::Commands, title.into(), String::new(), Go::Do(command));
            row.mark = Some(mark);
            if matches!(command, Command::Shell | Command::NewShell) {
                row.meta.clone_from(&place);
            }
            rows.push(row);
        }
        rows
    }

    pub(crate) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return self.close_palette(window, cx);
        }
        let rows = self.palette_rows(cx);
        let checkout = self.tree.as_ref().filter(|_| self.selected.is_some()).map(|t| PathBuf::from(&t.path));
        let back = window.focused(cx);
        let palette = cx.new(|cx| Palette::new(rows, checkout, back, cx));
        cx.subscribe_in(&palette, window, |shell, _, event: &Event, window, cx| match event {
            Event::Dismiss => shell.close_palette(window, cx),
            Event::Go(go) => {
                shell.close_palette(window, cx);
                shell.palette_go(go.clone(), cx);
            }
        })
        .detach();
        let focus = palette.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.palette = Some(palette);
        cx.notify();
    }

    /// Focus goes back where it was; a target that takes focus (a thread's composer, a shell) takes it after.
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.take() else { return };
        match palette.read(cx).back.clone() {
            Some(back) => window.focus(&back, cx),
            None => {
                if let Some(doc) = self.document.as_ref().filter(|_| self.active_tab().is_none()) {
                    doc.update(cx, |v, _| v.compose.focus_on_open = true);
                }
            }
        }
        cx.notify();
    }

    fn palette_go(&mut self, go: Go, cx: &mut Context<Self>) {
        match go {
            Go::Thread(list, key) => {
                if let Some(i) = list.filter(|&i| i != self.project) {
                    (self.project, self.earlier, self.other_checkouts) = (i, false, false);
                }
                self.project_folded = false;
                self.select(key, cx);
                if let Some(doc) = self.document.as_ref().filter(|_| self.active_tab().is_none()) {
                    doc.update(cx, |v, _| v.compose.focus_on_open = true);
                }
            }
            Go::Tab(tab) => self.open_tab(tab, cx),
            Go::Do(Command::Sidebar) => {
                self.hidden = !self.hidden;
                cx.notify();
            }
            Go::Do(Command::Panel) => self.toggle_panel(cx),
            Go::Do(Command::Shell) => self.toggle_shell(cx),
            Go::Do(Command::NewShell) => {
                let shell = self.current_tabs().map_or(Tab::Shell(1), |t| t.next_shell());
                self.open_tab(shell, cx);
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
            key(cx, crate::PALETTE_KEY);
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
