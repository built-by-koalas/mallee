//! The checkout beside the thread. Only the visible section owns a read.
mod model;
mod rows;

use crate::compose::input::{Field, Input};
use crate::{Shell, Theme, review::Step, tabs::Tab};
use gpui::{
    Context, Div, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, MouseButton, Role, Task,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};
use mallee::{alone::{self, Change}, places::Worktree};
use model::{Entry, Section};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

pub(super) struct Panel {
    section: Section,
    tree: Option<Worktree>,
    checkout: String,
    expanded: HashSet<PathBuf>,
    filter: Input,
    /// The filter text the rows were last matched against.
    query: String,
    focus: FocusHandle,
    searching: bool,
    entries: Vec<Entry>,
    marks: HashMap<PathBuf, Change>,
    open: u64,
    stops: usize,
    /// The Review tab's stop and the stops passed, when it is open.
    walk: Option<(usize, HashSet<usize>)>,
    visible: Vec<usize>,
    selected: Option<Entry>,
    scroll: UniformListScrollHandle,
    read: Option<Task<()>>,
    /// This section of this checkout has been read once; later reads keep its rows until they land.
    loaded: bool,
    error: Option<String>,
    mono: &'static str,
}

impl EventEmitter<Tab> for Panel {}

/// A stop on the reading path or a finding was clicked: the Review tab goes to it.
impl EventEmitter<Step> for Panel {}

impl Panel {
    pub(super) fn new(cx: &Context<Self>) -> Self {
        Self {
            section: Section::Files,
            tree: None,
            checkout: String::new(),
            expanded: HashSet::new(),
            filter: Input::default(),
            query: String::new(),
            focus: cx.focus_handle().tab_stop(true),
            searching: false,
            entries: vec![],
            marks: HashMap::new(),
            open: 0,
            stops: 0,
            walk: None,
            visible: vec![],
            selected: None,
            scroll: UniformListScrollHandle::default(),
            read: None,
            loaded: false,
            error: None,
            mono: crate::theme::mono(cx),
        }
    }

    /// Files and Changes read again when the checkout or its status changed, and on every poll while there
    /// are uncommitted edits: the status only counts them. Review and Notes change without either (an agent
    /// resolves a finding, writes a note), so they read on every poll.
    pub(super) fn sync(&mut self, tree: Option<&Worktree>, checkout: String, cx: &mut Context<Self>) {
        if self.tree.as_ref() == tree && self.checkout == checkout {
            let dirty = tree.is_some_and(|t| t.dirty);
            if (dirty || matches!(self.section, Section::Review | Section::Notes)) && self.read.is_none() {
                self.refresh(cx);
            }
            return;
        }
        let switched = self.tree.as_ref().map(|t| &t.path) != tree.map(|t| &t.path);
        self.tree = tree.cloned();
        self.checkout = checkout;
        if switched {
            self.expanded.clear();
            self.selected = None;
            self.switch(self.section, cx);
        } else {
            self.refresh(cx);
        }
    }

    fn switch(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        self.filter = Input::default();
        self.query.clear();
        self.searching = false;
        self.scroll = UniformListScrollHandle::default();
        self.entries.clear();
        self.visible.clear();
        self.loaded = false;
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(tree) = self.tree.clone() else {
            (self.read, self.error) = (None, None);
            return;
        };
        let (section, expanded, searching) = (self.section, self.expanded.clone(), self.searching);
        let read = cx.background_spawn(async move { model::read(&tree, section, &expanded, searching) });
        self.read = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            this.update(cx, |panel, cx| {
                (panel.read, panel.loaded, panel.error) = (None, true, None);
                let listing = result.map_err(|error| panel.error = Some(error)).unwrap_or_default();
                (panel.entries, panel.marks, panel.open, panel.stops) = (listing.entries, listing.marks, listing.open, listing.stops);
                panel.visible = model::filter(&panel.entries, &panel.query);
                cx.notify();
            }).ok();
        }));
    }

    fn open(&mut self, entry: Entry, cx: &mut Context<Self>) {
        if let Entry::Folder(path, _) = entry {
            return self.toggle(path, cx);
        }
        match entry {
            Entry::Stop { n, .. } => return cx.emit(Step::Stop(n)),
            Entry::Finding { id, .. } => return cx.emit(Step::Finding(id)),
            _ => {}
        }
        let Some(tab) = self.tree.as_ref().and_then(|t| entry.tab(Path::new(&t.path))) else { return };
        self.selected = Some(entry);
        cx.emit(tab);
        cx.notify();
    }

    /// Opening a folder reads just its rows; closing one drops them.
    fn toggle(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(at) = self.entries.iter().position(|e| matches!(e, Entry::Folder(p, _) if *p == folder)) else { return };
        if self.expanded.remove(&folder) {
            self.entries.drain(at + 1..model::folder_end(&self.entries, at));
            self.visible = model::filter(&self.entries, &self.query);
            // A read under way began with the folder open.
            return if self.read.is_some() { self.refresh(cx) } else { cx.notify() };
        }
        self.expanded.insert(folder.clone());
        if self.read.is_some() {
            return self.refresh(cx);
        }
        let Some(tree) = self.tree.clone() else { return };
        let (dir, expanded, marks) = (folder.clone(), self.expanded.clone(), self.marks.clone());
        let read = cx.background_spawn(async move { model::tree_rows(Path::new(&tree.path), &dir, &expanded, &marks) });
        cx.spawn(async move |this, cx| {
            let rows = read.await;
            this.update(cx, |panel, cx| {
                // A full read or a close since has already settled this folder's rows.
                let Some(at) = panel.entries.iter().position(|e| matches!(e, Entry::Folder(p, _) if *p == folder)) else { return };
                if !panel.expanded.contains(&folder) || model::folder_end(&panel.entries, at) > at + 1 {
                    return;
                }
                match rows {
                    Ok(rows) => drop(panel.entries.splice(at + 1..at + 1, rows)),
                    Err(error) => panel.error = Some(error),
                }
                panel.visible = model::filter(&panel.entries, &panel.query);
                cx.notify();
            }).ok();
        }).detach();
    }

    fn set_walk(&mut self, walk: Option<(usize, HashSet<usize>)>, cx: &mut Context<Self>) {
        if self.walk != walk {
            self.walk = walk;
            cx.notify();
        }
    }

    #[cfg(all(debug_assertions, feature = "proof"))]
    pub(super) fn proof_section(&mut self, name: &str, cx: &mut Context<Self>) {
        let all = [Section::Files, Section::Changes, Section::Review, Section::Notes];
        if let Some(section) = all.into_iter().find(|s| s.name().eq_ignore_ascii_case(name)) {
            self.switch(section, cx);
        }
    }

    #[cfg(all(debug_assertions, feature = "proof"))]
    pub(super) fn loaded(&self) -> bool {
        self.read.is_none()
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter.marked.is_some() {
            return;
        }
        match e.keystroke.key.as_str() {
            "escape" | "enter" if e.keystroke.modifiers.modified() => return,
            "escape" if self.filter.buf.text.is_empty() => return,
            "escape" => {
                self.filter = Input::default();
                self.edited(window, cx);
            }
            "enter" => {
                if !e.is_held && let Some(i) = self.visible.iter().find(|&&i| !self.entries[i].still()) {
                    self.open(self.entries[*i].clone(), cx);
                }
            }
            _ if self.filter.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn header(&self, t: &Theme, cx: &Context<Self>) -> Div {
        let mut tabs = div().id("panel-tabs").flex().flex_none().h(px(36.)).px(px(8.)).gap(px(2.))
            .border_b_1().border_color(t.line).role(Role::TabList).aria_label("Checkout");
        for section in [Section::Files, Section::Changes, Section::Review, Section::Notes] {
            let active = self.section == section;
            let color = if active { t.t1 } else { t.t3 };
            let icon = match section {
                Section::Files => icon!("file", color),
                Section::Changes => icon!("branch", color),
                Section::Review => icon!("review", color),
                Section::Notes => icon!("note", color),
            };
            let (hover, focus) = (t.hov, t.tint_s);
            tabs = tabs.child(
                div().id(section.name()).debug_selector(move || format!("panel-{}", section.name()))
                    .role(Role::Tab).aria_label(section.name()).aria_selected(active)
                    .focusable().tab_stop(true).focus_visible(move |s| s.bg(focus))
                    .relative().flex().w(px(34.)).items_center().justify_center()
                    .cursor_pointer().hover(move |s| s.bg(hover)).child(icon)
                    .when(active, |d| d.child(div().absolute().bottom(px(-1.)).w(px(18.)).h(px(2.)).rounded(px(1.)).bg(t.t1)))
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        if panel.section != section {
                            panel.switch(section, cx);
                        }
                    })),
            );
        }
        let name = self.section.name();
        let filter = div().relative().flex().flex_none().items_center().h(px(26.)).gap(px(6.)).px(px(8.))
            .mx(px(10.)).mb(px(6.)).rounded(px(6.)).bg(t.bg).border_1().border_color(t.line2)
            .text_size(px(12.)).cursor_text().debug_selector(|| "panel-filter".into())
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)))
            .on_key_down(cx.listener(Self::key_down))
            .child(icon!("search", t.t3).size(px(12.)))
            .child(self.field("Filter".into(), 18., t, cx).flex_1().min_w_0().overflow_hidden().whitespace_nowrap());
        div().flex().flex_col().flex_none().child(tabs)
            .child(div().flex().items_center().h(px(34.)).px(px(12.)).gap(px(8.))
                .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(name))
                .child(div().min_w_0().flex_1().truncate().text_size(px(12.)).text_color(t.t3).child(self.checkout.clone())))
            .child(self.bind_field(filter, cx).id("panel-filter").role(Role::SearchInput)
                .aria_label(format!("Filter {name}")).aria_value(self.filter.buf.text.clone()))
    }
}

impl Field for Panel {
    fn input(&self) -> &Input { &self.filter }
    fn input_mut(&mut self) -> &mut Input { &mut self.filter }
    fn field_focus(&self) -> &FocusHandle { &self.focus }

    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = &mut self.filter.buf.text;
        if text.contains(['\n', '\r', '\t']) {
            *text = text.replace(['\n', '\r', '\t'], " ");
        }
        // The caret or selection moved: the rows and their scroll stay.
        if *text == self.query {
            window.notify_text_selection_changed(&self.focus);
            return cx.notify();
        }
        self.query.clone_from(text);
        let text = &self.query;
        window.notify_text_input_changed(&self.focus);
        self.scroll = UniformListScrollHandle::default();
        let searching = !text.trim().is_empty();
        if self.section == Section::Files && searching != self.searching {
            self.searching = searching;
            self.entries.clear();
            self.visible.clear();
            self.loaded = false;
            self.refresh(cx);
        } else {
            self.visible = model::filter(&self.entries, text);
            cx.notify();
        }
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let mut panel = div().flex_none().flex().flex_col().w(px(300.)).h_full().overflow_hidden()
            .debug_selector(|| "checkout-panel".into())
            .border_l_1().border_color(t.line).bg(t.side).text_color(t.t1)
            .font_family(".SystemUIFont").text_size(px(13.)).line_height(px(18.))
            .child(self.header(t, cx));
        if self.error.is_none() {
            panel = panel.children(self.summary(t));
        }
        if self.visible.is_empty() {
            let label = self.error.as_deref().unwrap_or_else(|| {
                if self.tree.is_none() { return "No local checkout for this thread." }
                if !self.loaded { return "Loading…" }
                if !self.filter.buf.text.trim().is_empty() { return "No matches." }
                match self.section {
                    Section::Files => "No files.",
                    Section::Changes => "No changes.",
                    Section::Review => "No review findings.",
                    Section::Notes => "No repository notes.",
                }
            });
            return panel.child(div().px(px(12.)).pt(px(5.)).text_size(px(12.)).text_color(t.t3).child(label.to_owned()));
        }
        let rows = uniform_list("checkout-rows", self.visible.len(), cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
            range.map(|i| this.row(i, cx)).collect::<Vec<_>>()
        })).track_scroll(&self.scroll).flex_1().min_h_0().w_full();
        panel.child(rows)
    }
}


/// The checkout as the status bar shows it. Its +/− totals are, by one rule, the sum of every row
/// Changes lists: the branch's commits since its base, as core counts them, and the uncommitted edits.
pub(crate) fn checkout_status(root: &str, cwd: &str) -> Option<Worktree> {
    let mut tree = alone::checkout_status(root, cwd)?;
    let (added, deleted) = model::totals(&alone::checkout_edits(Path::new(&tree.path)).unwrap_or_default());
    (tree.added, tree.deleted) = (tree.added + added, tree.deleted + deleted);
    Some(tree)
}

impl Shell {
    pub(super) fn sync_panel(&self, cx: &mut Context<Self>) {
        let Some(panel) = &self.panel else { return };
        let tree = self.tree.as_ref().filter(|_| self.selected.is_some());
        let checkout = if let Some(remote) = self.thread().and_then(|t| t.remote.as_ref()) {
            if remote.branch.is_empty() { remote.machine.clone() } else { format!("{} · {}", remote.branch, remote.machine) }
        } else if let Some(tree) = tree {
            let branch = if tree.branch.is_empty() { &tree.name } else { &tree.branch };
            format!("{branch} · {}", mallee::places::this_host())
        } else {
            String::new()
        };
        panel.update(cx, |panel, cx| panel.sync(tree, checkout, cx));
        self.sync_walk(cx);
    }

    /// The panel's reading path follows the Review tab's stop.
    pub(super) fn sync_walk(&self, cx: &mut Context<Self>) {
        let Some(panel) = &self.panel else { return };
        let walk = self.current_tabs().and_then(|t| t.review.as_ref()).and_then(|(_, view)| view.read(cx).walk());
        panel.update(cx, |panel, cx| panel.set_walk(walk, cx));
    }

    /// The review changed here: Review reads it again.
    pub(super) fn reread_panel(&self, cx: &mut Context<Self>) {
        if let Some(panel) = &self.panel {
            panel.update(cx, |panel, cx| {
                if panel.section == Section::Review {
                    panel.refresh(cx);
                }
            });
        }
    }

    /// By its button or its key: closed by a click, or while its filter was typed in, the composer has the keyboard.
    pub(super) fn press_panel(&mut self, clicked: bool, window: &Window, cx: &mut Context<Self>) {
        let inside = clicked || self.panel.as_ref().is_some_and(|p| p.read(cx).focus.is_focused(window));
        self.toggle_panel(cx);
        if inside && self.panel.is_none() {
            self.focus_composer(cx);
        }
    }

    pub(super) fn toggle_panel(&mut self, cx: &mut Context<Self>) {
        // It is beside a thread: from a page that has the window's width it is shown, not hidden unseen.
        if self.whole_width() {
            (self.in_notes, self.machines, self.page) = (false, None, None);
            self.leave_designs(cx);
            self.offer_new_thread(cx);
            if self.panel.is_some() {
                return cx.notify();
            }
        }
        if self.panel.take().is_none() {
            let panel = cx.new(|cx| Panel::new(cx));
            cx.subscribe(&panel, |shell, _, tab: &Tab, cx| shell.open_tab(tab.clone(), cx)).detach();
            cx.subscribe(&panel, |shell, _, step: &Step, cx| shell.open_review(Some(step.clone()), cx)).detach();
            self.panel = Some(panel);
            self.sync_panel(cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
