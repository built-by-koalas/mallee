//! The thread's right-click menu, a section's, the list options, and the asks they open: a name, or Delete.
use super::Marks;
use crate::{
    Shell, Theme,
    catalog::{State, Thread, ThreadKey},
    compose::input::{Field, Input},
};
use gpui::{
    ClipboardItem, Context, Div, Entity, EventEmitter, FocusHandle, KeyDownEvent, MouseButton,
    Pixels, Point, Role, Stateful, Window, anchored, deferred, div, point, prelude::*, px,
};
use mallee::kept::{self, Place, Sort};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sub {
    Section,
    Hide,
    Copy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A thread, and whether it is a sub (its menu is shorter).
    Thread(ThreadKey, bool),
    /// A section's label.
    Section(String),
    /// A team thread, as `org/thread`.
    Team(String),
}

pub(crate) struct Menu {
    pub target: Target,
    at: Point<Pixels>,
    pub open: Option<Sub>,
    /// The row the keys are on, in the menu or its open submenu.
    pub picked: Option<Act>,
    /// Why the last choice was refused.
    pub note: Option<String>,
    focus: FocusHandle,
}

impl Menu {
    pub fn ringed(&self, key: &ThreadKey) -> bool {
        matches!(&self.target, Target::Thread(k, _) if k == key)
    }
}

/// The list options menu, open beside the sidebar at its icon's height.
pub(crate) struct OptionsMenu {
    y: Pixels,
    pub place_open: bool,
    pub picked: Option<Opt>,
    note: Option<String>,
    focus: FocusHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Copied {
    Title,
    Name,
    Path,
    Resume,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Rename,
    Pin(bool),
    Open(Sub),
    Section(String),
    NewSection,
    Mute(bool),
    Until,
    ForGood,
    Unhide,
    Copy(Copied),
    Stop,
    Delete,
    Leave,
    /// A section moved before the one named.
    Before(String, String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Opt {
    Sort(Sort),
    ByProject(bool),
    Logo,
    PlaceMenu,
    Place(Place),
    Time,
    Subs,
    MarkAllRead,
    /// The worktree picker, where this menu was.
    Worktrees,
}

pub(super) struct Item<A> {
    label: String,
    hint: &'static str,
    act: A,
    check: bool,
    more: bool,
    pub(super) enabled: bool,
    /// What it is set to, grey before its chevron.
    value: &'static str,
}

pub(super) fn item<A>(label: impl Into<String>, hint: &'static str, act: A) -> Option<Item<A>> {
    Some(Item { label: label.into(), hint, act, check: false, more: false, enabled: true, value: "" })
}

type Items<A> = Vec<Option<Item<A>>>;

/// A submenu: the row it opens beside, its rows, and whether they have room for a check.
struct Beside<A> {
    of: A,
    items: Items<A>,
    checks: bool,
}

/// What a key does in a menu.
#[derive(Debug, PartialEq, Eq)]
enum Step<A> {
    Pick(A),
    /// Opens the row's submenu.
    Open(A),
    /// Leaves the submenu for the row it is beside.
    Back(A),
    Go(A),
}

/// Up and down move over the rows that can be chosen, Enter chooses, right opens a submenu, left and Esc leave it.
fn step<A: Clone + PartialEq>(key: &str, main: &Items<A>, beside: Option<&Beside<A>>, picked: Option<&A>) -> Option<Step<A>> {
    let has = |items: &Items<A>| items.iter().flatten().any(|i| Some(&i.act) == picked);
    let inside = beside.filter(|b| has(&b.items));
    let rows: Vec<&Item<A>> = inside.map_or(main, |b| &b.items).iter().flatten().filter(|i| i.enabled).collect();
    let at = rows.iter().position(|i| Some(&i.act) == picked);
    let to = |i: usize| rows.get(i).map(|i| Step::Pick(i.act.clone()));
    match key {
        "down" => to(at.map_or(0, |i| (i + 1) % rows.len())),
        "up" => to(at.unwrap_or(0).checked_sub(1).unwrap_or(rows.len().saturating_sub(1))),
        "right" | "enter" if rows.get(at?)?.more => Some(Step::Open(picked?.clone())),
        "enter" => Some(Step::Go(rows.get(at?)?.act.clone())),
        "left" | "escape" => inside.map(|b| Step::Back(b.of.clone())),
        _ => None,
    }
}

fn first<A: Clone>(items: &Items<A>) -> Option<A> {
    items.iter().flatten().find(|i| i.enabled).map(|i| i.act.clone())
}

const ITEM: f32 = 22.;
const RULE: f32 = 9.;
const PAD: f32 = 5.;

pub(crate) fn panel(id: &'static str, width: f32, t: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Menu)
        .occlude()
        .w(px(width))
        .p(px(PAD))
        .flex()
        .flex_col()
        .rounded(px(8.))
        .shadow_lg()
        .bg(t.pop)
        .border_1()
        .border_color(t.line2)
        .text_size(px(13.))
        .line_height(px(17.))
        .text_color(t.t1)
}

fn rule(t: &Theme) -> Div {
    div().flex_none().h(px(1.)).mx(px(5.)).my(px(4.)).bg(t.line)
}

fn caption(text: &'static str, t: &Theme) -> Div {
    div()
        .flex_none()
        .h(px(ITEM))
        .pl(px(26.))
        .pt(px(4.))
        .text_size(px(11.5))
        .text_color(t.t3)
        .child(text)
}

/// Rows of a menu; a submenu, when given, opens beside the row whose act it belongs to.
pub(super) fn rows<A: Clone + PartialEq + 'static>(
    mut menu: Stateful<Div>,
    items: Vec<Option<Item<A>>>,
    checks: bool,
    beside: Option<(A, f32, Stateful<Div>)>,
    picked: Option<&A>,
    t: &Theme,
    go: impl Fn(&A, bool, &mut Window, &mut gpui::App) + Clone + 'static,
) -> Stateful<Div> {
    let mut y = PAD;
    let mut beside = beside;
    for it in items {
        let Some(it) = it else {
            menu = menu.child(rule(t));
            y += RULE;
            continue;
        };
        let (hover, sel) = (t.sel, t.sel);
        let open = beside.as_ref().is_some_and(|(a, _, _)| *a == it.act);
        let on = picked == Some(&it.act);
        let label = it.label.clone();
        let (click, over) = (go.clone(), go.clone());
        let (act, act2) = (it.act.clone(), it.act.clone());
        let more = it.more;
        menu = menu.child(
            div()
                .id(gpui::SharedString::from(format!("menu-{label}")))
                .debug_selector(move || format!("menu-{label}"))
                .role(Role::MenuItem)
                .aria_label(it.label.clone())
                .aria_selected(on)
                .flex()
                .flex_none()
                .items_center()
                .h(px(ITEM))
                .px(px(10.))
                .gap(px(6.))
                .rounded(px(4.))
                .when(!it.enabled, |r| r.text_color(t.t3))
                .when(it.enabled, |r| {
                    r.cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, window, cx| click(&act, false, window, cx))
                        .on_hover(move |&on, window, cx| {
                            if on {
                                over(&act2, true, window, cx)
                            }
                        })
                })
                .when(open || on, |r| r.bg(sel))
                .when(checks, |r| {
                    r.pl(px(6.)).child(
                        div().flex_none().w(px(14.)).text_size(px(12.)).child(if it.check { "✓" } else { "" }),
                    )
                })
                .child(div().flex_1().min_w_0().truncate().child(it.label))
                .when(!it.value.is_empty(), |r| {
                    r.child(div().flex_none().text_size(px(12.)).text_color(t.t3).child(it.value))
                })
                .when(!it.hint.is_empty(), |r| {
                    r.child(div().flex_none().text_size(px(12.)).text_color(t.t3).child(it.hint))
                })
                .when(more, |r| r.child(icon!("chev", t.t3).size(px(11.)))),
        );
        if open && let Some((_, width, sub)) = beside.take() {
            menu = menu.child(div().absolute().left(px(width - 4.)).top(px(y - PAD)).child(sub));
        }
        y += ITEM;
    }
    menu
}

/// A name typed for a thread or a new section; Enter keeps it, Esc lets it go.
pub(crate) struct Naming {
    input: Input,
    focus: FocusHandle,
    placeholder: &'static str,
}

pub(crate) enum Named {
    Done(String),
    Dismiss,
}

impl EventEmitter<Named> for Naming {}

impl Field for Naming {
    fn input(&self) -> &Input {
        &self.input
    }
    fn input_mut(&mut self) -> &mut Input {
        &mut self.input
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.focus
    }
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = &mut self.input.buf.text;
        if text.contains(['\n', '\r', '\t']) {
            *text = text.replace(['\n', '\r', '\t'], " ");
        }
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
}

impl Naming {
    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.marked.is_some() {
            return;
        }
        match e.keystroke.key.as_str() {
            "escape" => cx.emit(Named::Dismiss),
            "enter" => cx.emit(Named::Done(self.input.buf.text.trim().to_owned())),
            _ if self.input.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Naming {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        self.bind_field(
            self.field(self.placeholder.into(), 18., t, cx).whitespace_nowrap().overflow_hidden(),
            cx,
        )
        .id("naming")
        .debug_selector(|| "naming".into())
        .role(Role::TextInput)
        .aria_value(self.input.buf.text.clone())
        .px(px(8.))
        .py(px(4.))
        .rounded(px(5.))
        .border_1()
        .border_color(t.tint)
        .on_key_down(cx.listener(Self::key_down))
    }
}

pub(crate) enum Ask {
    Rename,
    NewSection,
    /// Delete…, saying which running subs it stops.
    Delete(Vec<String>),
}

pub(crate) struct Prompt {
    pub key: ThreadKey,
    at: Point<Pixels>,
    pub ask: Ask,
    field: Option<Entity<Naming>>,
    /// The ask's own, when it has no field to type in.
    focus: Option<FocusHandle>,
    pub note: Option<String>,
}

const RUNNING: &str = "Its agent is running: stop it first.";
const DELETING: &str = "Deleting…";

/// The transcript moved away, and only then its running subs stopped: a refused delete stops nothing.
pub(super) fn take_away<P>(conv: &mallee::readers::Conversation, subs: Vec<P>, stop: impl Fn(P)) -> Result<(), String> {
    kept::delete(conv)?;
    subs.into_iter().for_each(stop);
    Ok(())
}

/// Back from For good or Until it replies.
fn unhide(id: &str) -> Result<(), String> {
    kept::set("archived", id, false)?;
    kept::set_value("hidden", id, None).map(drop)
}

/// Every thread on a thread's way down, from its root.
fn path<'a>(t: &'a Thread, key: &ThreadKey, out: &mut Vec<&'a Thread>) -> bool {
    out.push(t);
    if t.key() == *key || t.subs.iter().any(|s| path(s, key, out)) {
        return true;
    }
    out.pop();
    false
}

fn running(t: &Thread, out: &mut Vec<(String, std::sync::Arc<mallee::mux::Pane>)>, marks: &Marks) {
    for sub in &t.subs {
        if let Some(pane) = sub.pane.clone().filter(|_| sub.state >= State::Working) {
            out.push((marks.name(sub).to_owned(), pane));
        }
        running(sub, out, marks);
    }
}

fn remove(threads: &mut Vec<Thread>, key: &ThreadKey) {
    threads.retain(|t| t.key() != *key);
    for t in threads {
        remove(&mut t.subs, key);
    }
}

impl Shell {
    /// The thread's path from its root (koala's tree included), and the project whose list holds it.
    fn locate(&self, key: &ThreadKey) -> Option<(Vec<&Thread>, Option<usize>)> {
        let data = self.data.as_ref()?;
        let mut out = vec![];
        if path(&data.koala, key, &mut out) {
            let project = out.last()?.project;
            return Some((out, project));
        }
        data.projects.iter().enumerate().find_map(|(i, p)| {
            let mut out = vec![];
            p.threads.iter().any(|t| path(t, key, &mut out)).then_some((out, Some(i)))
        })
    }

    /// The sections of a project's threads, in their order.
    fn sections_in(&self, project: Option<usize>) -> Vec<String> {
        let Some(p) = project.and_then(|i| self.data.as_ref()?.projects.get(i)) else { return vec![] };
        let mut names: Vec<String> = vec![];
        for (id, name) in &self.marks.sections {
            if !names.contains(name) && p.threads.iter().any(|t| t.head.id == *id) {
                names.push(name.clone());
            }
        }
        names
    }

    pub(super) fn close_menus(&mut self, cx: &mut Context<Self>) {
        (self.menu, self.list_options, self.prompt) = (None, None, None);
        cx.notify();
    }

    /// Another panel or thread comes up: a menu or ask still open would lie over it, its keys going elsewhere. Whether
    /// one was; the keyboard is nobody's then.
    pub(crate) fn leave_menus(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.menu.is_some() || self.list_options.is_some() || self.prompt.is_some();
        if open {
            self.close_menus(cx);
            window.blur(cx);
        }
        open
    }

    pub(crate) fn open_menu(&mut self, key: ThreadKey, sub: bool, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menus(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.menu = Some(Menu { target: Target::Thread(key, sub), at, open: None, picked: None, note: None, focus });
    }

    pub(crate) fn open_section_menu(&mut self, name: String, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menus(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.menu = Some(Menu { target: Target::Section(name), at, open: None, picked: None, note: None, focus });
    }

    pub(crate) fn open_team_menu(&mut self, log: String, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menus(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.menu = Some(Menu { target: Target::Team(log), at, open: None, picked: None, note: None, focus });
    }

    pub(crate) fn toggle_list_options(&mut self, y: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.list_options.is_none();
        self.close_menus(cx);
        if open {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            self.list_options = Some(OptionsMenu { y, place_open: false, picked: None, note: None, focus });
        }
    }

    fn marks_changed(&mut self, done: Result<(), String>, cx: &mut Context<Self>) {
        self.marks = Marks::read();
        match done {
            Ok(()) => self.close_menus(cx),
            Err(e) => {
                if let Some(m) = &mut self.menu {
                    m.note = Some(e);
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &self.menu else { return };
        let key = match &menu.target {
            Target::Thread(key, _) => key.clone(),
            Target::Section(_) => {
                if let Act::Before(moving, before) = act {
                    let done = kept::move_before("sections", &moving, &before).map(drop);
                    self.marks_changed(done, cx);
                }
                return;
            }
            Target::Team(log) => {
                let log = log.clone();
                self.close_menus(cx);
                return self.leave_team(log, cx);
            }
        };
        let at = menu.at;
        let Some((path, project)) = self.locate(&key) else { return self.close_menus(cx) };
        let t = *path.last().unwrap();
        let id = t.head.id.clone();
        // Before its first transcript a thread has no id to keep anything by.
        if id.is_empty() && !matches!(act, Act::Open(Sub::Copy) | Act::Copy(_) | Act::Stop | Act::Delete) {
            return;
        }
        let done = match act {
            Act::Open(sub) => {
                if let Some(m) = &mut self.menu {
                    (m.open, m.note) = (Some(sub), None);
                }
                return cx.notify();
            }
            Act::Pin(on) => kept::set("pinned", &id, on).and_then(|_| if on { unhide(&id) } else { Ok(()) }),
            Act::Mute(on) => kept::set("muted", &id, on).map(drop),
            Act::Section(name) => {
                let on = self.marks.section(t) != Some(name.as_str());
                kept::set_value("sections", &id, on.then_some(name.as_str())).and_then(|_| if on { unhide(&id) } else { Ok(()) })
            }
            Act::Until => kept::hide(&id, t.head.conv.active, t.activity() == State::Waiting),
            Act::ForGood => kept::set("archived", &id, true).map(drop),
            Act::Unhide => unhide(&id),
            Act::Copy(what) => {
                let text = match what {
                    Copied::Title => self.marks.name(t).to_owned(),
                    Copied::Name => {
                        let koala = self.data.as_ref().is_some_and(|d| std::ptr::eq(path[0], &d.koala));
                        path.iter()
                            .enumerate()
                            .map(|(i, p)| if koala && i == 0 { "koala" } else { self.marks.name(p) })
                            .collect::<Vec<_>>()
                            .join(" › ")
                    }
                    Copied::Path => match &t.remote {
                        Some(r) => mallee::remote::place(r.host(), &t.head.cwd),
                        None => t.head.cwd.clone(),
                    },
                    Copied::Resume => resume(t),
                };
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                Ok(())
            }
            Act::Stop => {
                let root = self.project_root(project);
                if let Some(pane) = t.pane.clone() {
                    cx.background_spawn(async move { mallee::sub::end(&root, &pane) }).detach();
                }
                Ok(())
            }
            Act::Rename | Act::NewSection => {
                let rename = act == Act::Rename;
                let text = if rename { self.marks.name(t).to_owned() } else { String::new() };
                let placeholder = if rename { "Thread name" } else { "Section name" };
                let field = cx.new(|cx| {
                    let mut input = Input::default();
                    input.buf.at = text.chars().count();
                    input.buf.text = text;
                    Naming { input, focus: cx.focus_handle(), placeholder }
                });
                cx.subscribe_in(&field, window, |shell, _, e: &Named, window, cx| match e {
                    Named::Dismiss => shell.close_menus(cx),
                    Named::Done(name) => shell.named(name.clone(), window, cx),
                })
                .detach();
                window.focus(&field.read(cx).focus.clone(), cx);
                let ask = if rename { Ask::Rename } else { Ask::NewSection };
                self.menu = None;
                self.prompt = Some(Prompt { key, at, ask, field: Some(field), focus: None, note: None });
                return cx.notify();
            }
            Act::Delete => {
                if t.conversation().is_none() {
                    Err("It has no transcript to delete yet.".into())
                } else if t.pane.is_some() {
                    Err(RUNNING.into())
                } else {
                    let mut subs = vec![];
                    running(t, &mut subs, &self.marks);
                    let names = subs.into_iter().map(|(n, _)| n).collect();
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    self.menu = None;
                    self.prompt = Some(Prompt { key, at, ask: Ask::Delete(names), field: None, focus: Some(focus), note: None });
                    return cx.notify();
                }
            }
            Act::Before(..) | Act::Leave => return,
        };
        self.marks_changed(done, cx);
    }

    fn project_root(&self, project: Option<usize>) -> String {
        project
            .and_then(|i| Some(self.data.as_ref()?.projects.get(i)?.root.clone()))
            .unwrap_or_else(|| mallee::config_file("agent").to_string_lossy().into_owned())
    }

    fn named(&mut self, name: String, _: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = &self.prompt else { return };
        let key = prompt.key.clone();
        let Some((path, _)) = self.locate(&key) else { return self.close_menus(cx) };
        let id = path.last().unwrap().head.id.clone();
        let done = match prompt.ask {
            Ask::Rename => kept::set_value("names", &id, Some(&name)).map(drop),
            Ask::NewSection if name.is_empty() => Ok(()),
            Ask::NewSection => kept::set_value("sections", &id, Some(&name)).and_then(|_| unhide(&id)),
            Ask::Delete(_) => return,
        };
        self.marks = Marks::read();
        match done {
            Ok(()) => self.close_menus(cx),
            Err(e) => {
                if let Some(p) = &mut self.prompt {
                    p.note = Some(e);
                }
                cx.notify();
            }
        }
    }

    /// Delete… confirmed: its transcript moved where it can be taken back from, then its running subs stopped.
    pub(crate) fn delete(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = &mut self.prompt else { return };
        let key = prompt.key.clone();
        prompt.note = Some(DELETING.into());
        let Some((path, project)) = self.locate(&key) else { return self.close_menus(cx) };
        let t = *path.last().unwrap();
        // Resumed since it was asked.
        if t.pane.is_some() {
            if let Some(p) = &mut self.prompt {
                p.note = Some(RUNNING.into());
            }
            return cx.notify();
        }
        let mut subs = vec![];
        running(t, &mut subs, &self.marks);
        let conv = t.head.conv.clone();
        let root = self.project_root(project);
        let done = cx.background_spawn(async move {
            take_away(&conv, subs, |(_, pane)| {
                mallee::sub::end(&root, &pane);
            })
        });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |shell, cx| match done {
                Ok(()) => {
                    if let Some(data) = &mut shell.data {
                        remove(&mut data.koala.subs, &key);
                        for p in &mut data.projects {
                            remove(&mut p.threads, &key);
                        }
                    }
                    if shell.selected.as_ref().is_some_and(|s| *s == key || shell.locate(s).is_none()) {
                        shell.selected = None;
                        shell.open_selected(cx);
                    }
                    shell.close_menus(cx);
                }
                Err(e) => {
                    if let Some(p) = &mut shell.prompt {
                        p.note = Some(e);
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn set_option(&mut self, opt: Opt, window: &mut Window, cx: &mut Context<Self>) {
        let mut o = self.marks.options;
        match opt {
            Opt::PlaceMenu => {
                if let Some(m) = &mut self.list_options {
                    m.place_open = true;
                }
                return cx.notify();
            }
            Opt::MarkAllRead => return self.mark_all_read(cx),
            Opt::Worktrees => {
                let Some(y) = self.list_options.as_ref().map(|m| m.y) else { return };
                return self.toggle_worktrees(y, window, cx);
            }
            Opt::Sort(sort) => o.sort = sort,
            Opt::ByProject(on) => o.by_project = on,
            Opt::Logo => o.logo = !o.logo,
            Opt::Place(place) => o.place = place,
            Opt::Time => o.time = !o.time,
            Opt::Subs => o.sub_count = !o.sub_count,
        }
        match o.keep() {
            Ok(()) => {
                self.marks.options = o;
                self.close_menus(cx);
            }
            Err(e) => {
                if let Some(m) = &mut self.list_options {
                    m.note = Some(e);
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn mark_all_read(&mut self, cx: &mut Context<Self>) {
        let mut seen = vec![];
        if let Some(data) = &self.data {
            data.each(&mut |t| seen.push((t.key(), t.head.conv.active)));
        }
        for (key, active) in seen {
            self.read.insert(key.clone(), active);
            self.mark_read(&key, cx);
        }
        self.close_menus(cx);
    }

    /// The open menu's rows, and its open submenu's.
    fn menu_items(&self) -> Option<(Items<Act>, Option<Beside<Act>>)> {
        let menu = self.menu.as_ref()?;
        let (key, sub) = match &menu.target {
            Target::Thread(key, sub) => (key, *sub),
            Target::Section(name) => return Some((self.section_items(name)?, None)),
            Target::Team(_) => return Some((vec![item("Leave…", "", Act::Leave)], None)),
        };
        let (path, project) = self.locate(key)?;
        let thread = *path.last()?;
        let marked = !thread.head.id.is_empty();
        let disabled = |mut i: Option<Item<Act>>, on: bool| {
            if let Some(i) = &mut i {
                i.enabled = on;
            }
            i
        };
        let more = |mut i: Option<Item<Act>>| {
            if let Some(i) = &mut i {
                i.more = true;
            }
            i
        };
        let items = if sub {
            vec![
                disabled(item("Rename…", "r", Act::Rename), marked),
                more(item("Copy", "c", Act::Open(Sub::Copy))),
                disabled(item("Stop", "", Act::Stop), thread.pane.is_some()),
                None,
                item("Delete…", "d", Act::Delete),
            ]
        } else {
            let pinned = self.marks.pinned(thread);
            let muted = self.marks.muted(thread);
            vec![
                disabled(item("Rename…", "r", Act::Rename), marked),
                disabled(item(if pinned { "Unpin" } else { "Pin" }, "p", Act::Pin(!pinned)), marked),
                disabled(more(item("Add to section", "s", Act::Open(Sub::Section))), marked),
                disabled(item(if muted { "Unmute" } else { "Mute" }, "m", Act::Mute(!muted)), marked),
                if self.marks.put_away(thread) {
                    item("Unhide", "h", Act::Unhide)
                } else {
                    disabled(more(item("Hide", "h", Act::Open(Sub::Hide))), marked)
                },
                more(item("Copy", "c", Act::Open(Sub::Copy))),
                None,
                item("Delete…", "d", Act::Delete),
            ]
        };
        let beside = menu.open.map(|open| {
            let (items, checks) = match open {
                Sub::Section => {
                    let current = self.marks.section(thread);
                    let mut items: Vec<_> = self
                        .sections_in(project)
                        .into_iter()
                        .map(|name| {
                            let check = current == Some(name.as_str());
                            Some(Item { check, ..item(name.clone(), "", Act::Section(name)).unwrap() })
                        })
                        .collect();
                    if !items.is_empty() {
                        items.push(None);
                    }
                    items.push(item("New section…", "", Act::NewSection));
                    (items, true)
                }
                Sub::Hide => (vec![item("Until it replies", "", Act::Until), item("For good", "", Act::ForGood)], false),
                Sub::Copy => {
                    let resumable = thread.conversation().is_some();
                    let items = vec![
                        item("Title", "", Act::Copy(Copied::Title)),
                        item("Name", "", Act::Copy(Copied::Name)),
                        item("Checkout path", "", Act::Copy(Copied::Path)),
                        disabled(item("Resume command", "", Act::Copy(Copied::Resume)), resumable),
                    ];
                    (items, false)
                }
            };
            Beside { of: Act::Open(open), items, checks }
        });
        Some((items, beside))
    }

    fn thread_menu(&self, menu: &Menu, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let t = cx.global::<Theme>();
        let (items, beside) = self.menu_items()?;
        let picked = menu.picked.as_ref();
        let beside = beside.zip(menu.open).map(|(b, open)| {
            let (id, width) = match open {
                Sub::Section => ("submenu-section", 160.),
                Sub::Hide => ("submenu-hide", 160.),
                Sub::Copy => ("submenu-copy", 170.),
            };
            (b.of, 187., rows(panel(id, width, t), b.items, b.checks, None, picked, t, self.goer(cx)))
        });
        let mut menu_box = rows(panel("thread-menu", 187., t), items, false, beside, picked, t, self.goer(cx));
        if let Some(note) = &menu.note {
            menu_box = menu_box.child(
                div().flex_none().w_full().px(px(10.)).py(px(4.)).text_size(px(12.)).text_color(t.wait).child(note.clone()),
            );
        }
        Some(menu_box)
    }

    /// What a click (or a hover, `over`) on a thread menu's row does.
    fn goer(&self, cx: &Context<Self>) -> impl Fn(&Act, bool, &mut Window, &mut gpui::App) + Clone + 'static {
        let shell = cx.entity().downgrade();
        move |act: &Act, over: bool, window: &mut Window, cx: &mut gpui::App| {
            let act = act.clone();
            shell
                .update(cx, |s, cx| {
                    if !over {
                        return s.act(act, window, cx);
                    }
                    let Some(m) = &mut s.menu else { return };
                    if let Act::Open(sub) = act {
                        m.open = Some(sub);
                    }
                    // The mouse has the row now, not the keys: Esc closes it all.
                    m.picked = None;
                    cx.notify();
                })
                .ok();
        }
    }

    fn section_items(&self, name: &str) -> Option<Items<Act>> {
        let order: Vec<String> = self.marks.groups(self.listed()).sections.into_iter().map(|(n, _)| n).collect();
        let at = order.iter().position(|n| n == name)?;
        let (before, after) = (at.checked_sub(1).map(|i| &order[i]), order.get(at + 1));
        let mut up = item("Move up", "", Act::Before(name.to_owned(), before.cloned().unwrap_or_default()));
        // Down: the next section moves before this one.
        let mut down = item("Move down", "", Act::Before(after.cloned().unwrap_or_default(), name.to_owned()));
        if let Some(i) = &mut up {
            i.enabled = before.is_some();
        }
        if let Some(i) = &mut down {
            i.enabled = after.is_some();
        }
        Some(vec![up, down])
    }

    fn short_menu(&self, id: &'static str, menu: &Menu, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let t = cx.global::<Theme>();
        let (items, _) = self.menu_items()?;
        Some(rows(panel(id, 150., t), items, false, None, menu.picked.as_ref(), t, self.goer(cx)))
    }

    /// The list options: Sort, Group, Show and what is below them; then Show's open submenu.
    fn option_items(&self, m: &OptionsMenu) -> ([Items<Opt>; 4], Option<Beside<Opt>>) {
        let o = self.marks.options;
        let check = |label: &str, on: bool, opt: Opt| Some(Item { check: on, ..item(label.to_owned(), "", opt).unwrap() });
        let place = match o.place {
            Place::Selected => "Selected row only",
            Place::Every => "Every row",
            Place::Never => "Never",
        };
        let sort = vec![
            check("Last activity", o.sort == Sort::Activity, Opt::Sort(Sort::Activity)),
            check("Started", o.sort == Sort::Started, Opt::Sort(Sort::Started)),
            // ponytail: no drag to order by hand yet, so Manual waits.
            Some(Item { enabled: false, ..check("Manual", o.sort == Sort::Manual, Opt::Sort(Sort::Manual)).unwrap() }),
        ];
        let group = vec![
            check("By project", o.by_project, Opt::ByProject(true)),
            check("None", !o.by_project, Opt::ByProject(false)),
        ];
        let show = vec![
            check("Agent logo", o.logo, Opt::Logo),
            Some(Item { more: true, value: place, ..item("Worktree and machine", "", Opt::PlaceMenu).unwrap() }),
            check("Time of last activity", o.time, Opt::Time),
            check("Sub count when folded", o.sub_count, Opt::Subs),
        ];
        let places = m.place_open.then(|| Beside {
            of: Opt::PlaceMenu,
            items: vec![
                check("Selected row only", o.place == Place::Selected, Opt::Place(Place::Selected)),
                check("Every row", o.place == Place::Every, Opt::Place(Place::Every)),
                check("Never", o.place == Place::Never, Opt::Place(Place::Never)),
            ],
            checks: true,
        });
        ([sort, group, show, vec![item("Show one worktree…", "", Opt::Worktrees), item("Mark all read", "", Opt::MarkAllRead)]], places)
    }

    fn options_menu(&self, m: &OptionsMenu, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let picked = m.picked.as_ref();
        let shell = cx.entity().downgrade();
        let go = move |opt: &Opt, over: bool, window: &mut Window, cx: &mut gpui::App| {
            let opt = opt.clone();
            shell
                .update(cx, |s, cx| {
                    if !over {
                        return s.set_option(opt, window, cx);
                    }
                    let Some(m) = &mut s.list_options else { return };
                    m.place_open |= opt == Opt::PlaceMenu;
                    m.picked = None;
                    cx.notify();
                })
                .ok();
        };
        let ([sort, group, show, rest], places) = self.option_items(m);
        let section = |menu: Stateful<Div>, title: &'static str, items: Items<Opt>| {
            rows(menu.child(caption(title, t)), items, true, None, picked, t, go.clone())
        };
        let places = places.map(|b| (b.of, 326., rows(panel("submenu-place", 170., t), b.items, b.checks, None, picked, t, go.clone())));
        let mut menu = panel("options-menu", 326., t);
        menu = section(menu, "Sort", sort).child(rule(t));
        menu = section(menu, "Group", group).child(rule(t));
        // The submenu sits beside its row: rows() counts from the top of the rows it lays out.
        let show_menu = rows(panel("show", 316., t).p_0().border_0().shadow_none().rounded_none(), show, true, places, picked, t, go.clone());
        menu = menu.child(caption("Show", t)).child(show_menu);
        menu = rows(menu.child(rule(t)), rest, true, None, picked, t, go);
        if let Some(note) = &m.note {
            menu = menu.child(div().px(px(10.)).text_size(px(12.)).text_color(t.delt).child(note.clone()));
        }
        menu
    }

    fn prompt_box(&self, p: &Prompt, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let title = self.locate(&p.key).and_then(|(path, _)| Some(self.marks.name(path.last()?).to_owned())).unwrap_or_default();
        let mut panel = panel("prompt", 260., t).p(px(10.)).gap(px(8.));
        let button = |label: &'static str, t: &Theme| {
            let hover = t.sel;
            div()
                .id(label)
                .debug_selector(move || format!("prompt-{label}"))
                .role(Role::Button)
                .px(px(10.))
                .py(px(3.))
                .rounded(px(5.))
                .bg(t.hov)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(label)
        };
        panel = match &p.ask {
            Ask::Rename | Ask::NewSection => {
                let heading = if matches!(p.ask, Ask::Rename) { "Rename thread" } else { "New section" };
                panel
                    .child(div().text_size(px(12.)).text_color(t.t3).child(heading))
                    .children(p.field.clone())
                    .child(div().text_size(px(11.5)).text_color(t.t3).child("⏎ keep · Esc cancel"))
            }
            Ask::Delete(subs) => {
                let stops = match subs.len() {
                    0 => None,
                    1 => Some(format!("Stops 1 running sub ({})", subs[0])),
                    n => Some(format!("Stops {n} running subs ({})", subs.join(", "))),
                };
                panel
                    .child(div().child(format!("Delete “{title}”?")))
                    .children(stops.map(|s| div().debug_selector(|| "prompt-stops".into()).text_size(px(12.)).text_color(t.wait).child(s)))
                    .child(div().text_size(px(12.)).text_color(t.t3).child("Its transcript is kept in ~/.local/share/mallee/deleted."))
                    .when(p.note.as_deref() != Some(DELETING), |d| d.child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(6.))
                            .child(button("Cancel", t).on_click(cx.listener(|s, _, _, cx| s.close_menus(cx))))
                            .child(button("Delete", t).text_color(t.delt).on_click(cx.listener(|s, _, _, cx| s.delete(cx)))),
                    ))
            }
        };
        panel.children(p.note.clone().map(|n| div().text_size(px(12.)).text_color(t.wait).child(n)))
    }

    fn menu_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.modifiers.modified() {
            return;
        }
        if self.menu_step(&e.keystroke.key, window, cx) {
            return cx.stop_propagation();
        }
        if e.keystroke.key == "escape" {
            cx.stop_propagation();
            return self.close_menus(cx);
        }
        let Some(Menu { target: Target::Thread(_, sub), .. }) = &self.menu else { return };
        let sub = *sub;
        let act = match e.keystroke.key.as_str() {
            "r" => Act::Rename,
            "c" => Act::Open(Sub::Copy),
            "d" => Act::Delete,
            "p" if !sub => {
                let on = self.menu_thread().is_some_and(|t| !self.marks.pinned(t));
                Act::Pin(on)
            }
            "m" if !sub => {
                let on = self.menu_thread().is_some_and(|t| !self.marks.muted(t));
                Act::Mute(on)
            }
            "s" if !sub => Act::Open(Sub::Section),
            "h" if !sub && self.menu_thread().is_some_and(|t| self.marks.put_away(t)) => Act::Unhide,
            "h" if !sub => Act::Open(Sub::Hide),
            _ => return,
        };
        cx.stop_propagation();
        if let Act::Open(_) = act {
            return self.open_beside(act, window, cx);
        }
        self.act(act, window, cx);
    }

    /// A submenu opened by a key has its first row picked.
    fn open_beside(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        self.act(act.clone(), window, cx);
        let picked = self.menu_items().and_then(|(_, beside)| first(&beside?.items));
        if let Some(m) = self.menu.as_mut().filter(|m| m.open.is_some()) {
            m.picked = picked.or(Some(act));
        }
    }

    /// A key that moves in the open menu or chooses its picked row; false when it is not one.
    fn menu_step(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(m) = &self.list_options {
            let (sections, beside) = self.option_items(m);
            let main: Items<Opt> = sections.into_iter().flatten().collect();
            let Some(step) = step(key, &main, beside.as_ref(), m.picked.as_ref()) else { return false };
            if let Step::Go(opt) = step {
                self.set_option(opt, window, cx);
                return true;
            }
            let Some(m) = &mut self.list_options else { return false };
            match step {
                Step::Pick(opt) => {
                    m.place_open &= matches!(opt, Opt::Place(_));
                    m.picked = Some(opt);
                }
                Step::Back(opt) => (m.place_open, m.picked) = (false, Some(opt)),
                Step::Open(_) => (m.place_open, m.picked) = (true, Some(Opt::Place(Place::Selected))),
                Step::Go(_) => {}
            }
            cx.notify();
            return true;
        }
        let Some((main, beside)) = self.menu_items() else { return false };
        let picked = self.menu.as_ref().and_then(|m| m.picked.as_ref());
        let Some(step) = step(key, &main, beside.as_ref(), picked) else { return false };
        let inside = |act: &Act| beside.as_ref().is_some_and(|b| b.items.iter().flatten().any(|i| i.act == *act));
        let Some(m) = &mut self.menu else { return false };
        match step {
            Step::Pick(act) => {
                if !inside(&act) {
                    m.open = None;
                }
                m.picked = Some(act);
            }
            Step::Back(act) => (m.open, m.picked) = (None, Some(act)),
            Step::Open(act) => self.open_beside(act, window, cx),
            Step::Go(act) => self.act(act, window, cx),
        }
        cx.notify();
        true
    }

    fn menu_thread(&self) -> Option<&Thread> {
        let Some(Menu { target: Target::Thread(key, _), .. }) = &self.menu else { return None };
        self.locate(key)?.0.last().copied()
    }

    /// The open menu or ask over a scrim that takes the next click away from the window.
    pub(crate) fn sidebar_menus(&self, cx: &Context<Self>) -> Option<Div> {
        let (at, content, focus) = if let Some(m) = &self.menu {
            let content = match &m.target {
                Target::Thread(..) => self.thread_menu(m, cx),
                Target::Section(_) => self.short_menu("section-menu", m, cx),
                Target::Team(_) => self.short_menu("team-menu", m, cx),
            }?;
            (m.at, content, Some(m.focus.clone()))
        } else if let Some(m) = &self.list_options {
            (point(px(246.), m.y - px(10.)), self.options_menu(m, cx), Some(m.focus.clone()))
        } else {
            let p = self.prompt.as_ref()?;
            (p.at, self.prompt_box(p, cx), p.focus.clone())
        };
        let content = match focus {
            Some(focus) => content.track_focus(&focus).on_key_down(cx.listener(Self::menu_key)),
            None => content,
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .debug_selector(|| "menu-scrim".into())
                // Tab moves in a menu, and never to what is behind it.
                .on_action(cx.listener(|s, _: &crate::Next, window, cx| _ = s.menu_step("down", window, cx)))
                .on_action(cx.listener(|s, _: &crate::Previous, window, cx| _ = s.menu_step("up", window, cx)))
                .on_mouse_down(MouseButton::Left, cx.listener(|s, _, _, cx| s.close_menus(cx)))
                .on_mouse_down(MouseButton::Right, cx.listener(|s, _, _, cx| s.close_menus(cx)))
                .child(deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(content))),
        )
    }
}

/// The line that resumes a thread here: into its folder, then its agent's own resume.
fn resume(t: &Thread) -> String {
    let words: Vec<String> = mallee::readers::resume(&t.head.conv).iter().map(|w| mallee::remote::quote(w)).collect();
    format!("cd {} && {}", mallee::remote::quote(&t.head.cwd), words.join(" "))
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl Shell {
    /// `MALLEE_DESKTOP_SIDEBAR`: `sections` right-clicks "Rotate relay keys" and opens Add to section ›,
    /// `options` opens the list options, `ungrouped` lists every project's threads with Hidden open; each saves
    /// `MALLEE_DESKTOP_SHOT`. `record` (with `MALLEE_DESKTOP_FRAMES=<dir>`, a frame every 100 ms) makes a new
    /// section, hides a thread until it replies, is refused hiding a waiting one, and groups by None and back.
    pub(crate) fn proof_sidebar(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(step) = std::env::var("MALLEE_DESKTOP_SIDEBAR") else { return false };
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        let shot = std::env::var_os("MALLEE_DESKTOP_SHOT").unwrap();
        let frames = std::env::var_os("MALLEE_DESKTOP_FRAMES").map(std::path::PathBuf::from);
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(std::time::Duration::from_millis(ms));
            let window = cx.update(|cx| cx.windows()[0]);
            let mut n = 0;
            macro_rules! frames {
                ($count:expr) => {
                    for _ in 0..$count {
                        window
                            .update(cx, |_, w, cx| {
                                w.draw(cx).clear(cx);
                                if let Some(dir) = &frames {
                                    w.render_to_image().expect("render").save(dir.join(format!("frame-{n:04}.png"))).expect("save");
                                }
                            })
                            .ok();
                        n += 1;
                        wait(100).await;
                    }
                };
            }
            // A right-click on the row titled so, where it was drawn.
            let menu = |cx: &mut gpui::AsyncApp, title: &str| {
                window
                    .update(cx, |_, w, cx| {
                        let Some(shell) = this.upgrade() else { return };
                        shell.update(cx, |s, cx| {
                            let spot = s.proof_spots.borrow().get(title).copied();
                            let mut key = None;
                            if let Some(data) = &s.data {
                                data.each(&mut |t| {
                                    if key.is_none() && s.marks.name(t) == title {
                                        key = Some(t.key());
                                    }
                                });
                            }
                            match (key, spot) {
                                (Some(key), Some(at)) => s.open_menu(key, false, at.center() + point(px(40.), px(0.)), w, cx),
                                _ => eprintln!("No row {title} in the sidebar"),
                            }
                        });
                    })
                    .ok();
            };
            let act = |cx: &mut gpui::AsyncApp, act: Act| {
                window.update(cx, |_, w, cx| {
                    if let Some(shell) = this.upgrade() {
                        shell.update(cx, |s, cx| s.act(act, w, cx));
                    }
                })
                .ok();
            };
            let options = |cx: &mut gpui::AsyncApp, opt: Option<Opt>| {
                window.update(cx, |_, w, cx| {
                    this.update(cx, |s, cx| match opt {
                        Some(opt) => s.set_option(opt, w, cx),
                        None => {
                            let y = s.proof_spots.borrow().get("list-options").map_or(px(195.), |b| b.top());
                            s.toggle_list_options(y, w, cx);
                        }
                    })
                    .ok();
                })
                .ok();
            };
            let typed = |cx: &mut gpui::AsyncApp, key: &'static str| {
                if let Ok(stroke) = gpui::Keystroke::parse(key) {
                    window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke, cx)).ok();
                }
            };
            wait(2500).await;
            frames!(3);
            match step.as_str() {
                "sections" => {
                    menu(cx, "Rotate relay keys");
                    frames!(2);
                    act(cx, Act::Open(Sub::Section));
                }
                "options" => options(cx, None),
                "ungrouped" => {
                    this.update(cx, |s, cx| {
                        s.marks.options.by_project = false;
                        s.hidden_open = true;
                        cx.notify();
                    })
                    .ok();
                }
                _ => {
                    frames!(8);
                    menu(cx, "Start the phone app");
                    frames!(6);
                    act(cx, Act::Open(Sub::Section));
                    frames!(8);
                    act(cx, Act::NewSection);
                    frames!(4);
                    for c in ["P", "h", "o", "n", "e"] {
                        typed(cx, c);
                        frames!(2);
                    }
                    frames!(4);
                    typed(cx, "enter");
                    frames!(12);
                    menu(cx, "Relay plan review");
                    frames!(6);
                    act(cx, Act::Open(Sub::Hide));
                    frames!(8);
                    act(cx, Act::Until);
                    frames!(8);
                    this.update(cx, |s, cx| {
                        s.hidden_open = true;
                        cx.notify();
                    })
                    .ok();
                    frames!(12);
                    // The fixture runs no agents, so this one is marked waiting here, as in the frame; again
                    // right before Hide, as the catalog's next read puts it back.
                    let waiting = |cx: &mut gpui::AsyncApp| {
                        this.update(cx, |s, cx| {
                            if let Some(p) = s.data.as_mut().and_then(|d| d.projects.first_mut()) {
                                for t in p.threads.iter_mut().filter(|t| t.title() == "Make saving atomic") {
                                    t.state = State::Waiting;
                                }
                            }
                            cx.notify();
                        })
                        .ok();
                    };
                    waiting(cx);
                    frames!(4);
                    menu(cx, "Make saving atomic");
                    frames!(4);
                    act(cx, Act::Open(Sub::Hide));
                    frames!(6);
                    waiting(cx);
                    act(cx, Act::Until);
                    frames!(16);
                    this.update(cx, |s, cx| s.close_menus(cx)).ok();
                    frames!(4);
                    options(cx, None);
                    frames!(10);
                    options(cx, Some(Opt::ByProject(false)));
                    frames!(14);
                    options(cx, None);
                    frames!(8);
                    options(cx, Some(Opt::ByProject(true)));
                    frames!(10);
                }
            }
            frames!(3);
            window
                .update(cx, |_, w, cx| {
                    w.draw(cx).clear(cx);
                    w.render_to_image().expect("render").save(&shot).expect("save");
                })
                .ok();
            cx.update(|cx| cx.quit());
        })
        .detach();
        true
    }
}
