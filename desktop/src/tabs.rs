use crate::{Shell, Theme, ThreadKey, ThreadView, terminal::TerminalView};
use gpui::{Context, Div, Entity, EventEmitter, ScrollHandle, div, prelude::*, px};
use std::collections::HashMap;
use std::path::PathBuf;

mod source;

/// The thread is always at index zero. Only these tabs can be opened or closed.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum Tab {
    File(PathBuf),
    Diff(PathBuf),
    /// Only the file's uncommitted edits, against HEAD.
    Uncommitted(PathBuf),
    /// Only what the branch committed of the file, against its base.
    Committed(PathBuf),
    /// An interactive shell, numbered so several can be open.
    Shell(u32),
    /// A named job (`mallee run`) in this checkout, by its name; it shows the latest run.
    Job(String),
    /// A note by its name. The right sidebar's Notes opens these.
    Note(String),
    /// The checkout's review, read along its path.
    Review,
    /// A page served on this computer, by its port.
    Preview(u16),
}

impl EventEmitter<Tab> for ThreadView {}

pub(crate) use mallee::tab::normalize;

impl Tab {
    pub fn label(&self) -> String {
        match self {
            Self::File(path) | Self::Diff(path) | Self::Uncommitted(path) | Self::Committed(path) => mallee::tab::file_word(path),
            Self::Shell(n) => mallee::tab::shell_word(*n),
            Self::Job(name) | Self::Note(name) => name.clone(),
            Self::Review => "Review".into(),
            Self::Preview(port) => format!("localhost:{port}"),
        }
    }
}

#[derive(Default)]
pub(super) struct Tabs {
    pub other: Vec<Tab>,
    pub active: usize,
    pub scroll: ScrollHandle,
    layout: Option<(gpui::Pixels, bool)>,
    /// Open file and diff tabs keep reading their file, and their place, while another tab is shown.
    sources: HashMap<Tab, (String, Entity<source::Source>)>,
    /// The Review tab's view and the checkout it reads.
    pub review: Option<(String, Entity<crate::review::ReviewView>)>,
    /// The review asked for by name, until that view is there to show it: the checkout may not be read yet.
    pub review_asked: Option<String>,
    /// Open shells and job screens; a shell lives until its tab closes.
    pub terminals: HashMap<Tab, Entity<TerminalView>>,
    /// Open previews by port; each holds its web view until its tab closes.
    pub previews: HashMap<u16, Entity<crate::preview::PreviewView>>,
    /// Open notes, with any edit in them.
    pub notes: HashMap<Tab, Entity<crate::notes::NotesView>>,
    /// While `.1`, a terminal, is the active tab, `.0` is shown beside it (None is the thread).
    pub split: Option<(Option<Tab>, Tab)>,
    /// The tab shown before the active one (None is the thread), which a split puts beside it.
    pub previous: Option<Tab>,
    /// Brought back by a restart, with its jobs not read yet: which of its job and preview tabs still show something.
    unsure: bool,
}

impl Tabs {
    /// The tabs a restart can bring back and which is in front. A shell ends with the app.
    pub fn kept(&self) -> (Vec<Tab>, usize) {
        let other: Vec<_> = self.other.iter().filter(|t| !matches!(t, Tab::Shell(_))).cloned().collect();
        let active = Self::place(&other, self.front());
        (other, active)
    }

    pub fn back(other: Vec<Tab>, active: usize) -> Self {
        let unsure = other.iter().any(|t| matches!(t, Tab::Job(_) | Tab::Preview(_)));
        Self { active: active.min(other.len()), other, unsure, ..Self::default() }
    }

    /// The jobs are read: tabs brought back for one that is gone, or a page no longer served, go. True when it was asked.
    pub fn settle(&mut self, jobs: &[crate::jobs::JobInfo]) -> bool {
        if !std::mem::take(&mut self.unsure) {
            return false;
        }
        let front = self.front().cloned();
        self.other.retain(|t| match t {
            Tab::Job(name) => jobs.iter().any(|j| j.job.run.name == *name),
            Tab::Preview(port) => jobs.iter().any(|j| j.port == Some(*port)),
            _ => true,
        });
        self.active = Self::place(&self.other, front.as_ref());
        true
    }

    fn front(&self) -> Option<&Tab> {
        self.other.get(self.overflow_index()?)
    }

    /// A tab's index in the strip, or the thread's.
    fn place(tabs: &[Tab], tab: Option<&Tab>) -> usize {
        tab.and_then(|tab| tabs.iter().position(|t| t == tab)).map_or(0, |i| i + 1)
    }

    pub fn resize(&mut self, width: gpui::Pixels, sidebar_hidden: bool) {
        let layout = (width, sidebar_hidden);
        if self.layout.replace(layout) != Some(layout) {
            self.activate(self.active);
        }
    }

    fn overflow_index(&self) -> Option<usize> {
        self.active.checked_sub(1)
    }

    fn activate(&mut self, index: usize) {
        if index <= self.other.len() {
            if index != self.active {
                self.previous = self.active.checked_sub(1).and_then(|i| self.other.get(i).cloned());
            }
            self.active = index;
            if let Some(i) = self.overflow_index() {
                self.scroll.scroll_to_item(i);
            }
        }
    }

    fn open(&mut self, tab: Tab) {
        let i = self
            .other
            .iter()
            .position(|t| t == &tab)
            .unwrap_or_else(|| {
                self.other.push(tab);
                self.other.len() - 1
            });
        self.activate(i + 1);
    }

    pub fn next_shell(&self) -> Tab {
        let last = self.other.iter().filter_map(|t| match t {
            Tab::Shell(n) => Some(*n),
            _ => None,
        });
        Tab::Shell(last.max().unwrap_or(0) + 1)
    }

    fn close(&mut self) {
        if let Some(i) = self.overflow_index() {
            let tab = self.other.remove(i);
            self.sources.remove(&tab);
            self.terminals.remove(&tab);
            if let Tab::Preview(port) = tab {
                self.previews.remove(&port);
            }
            self.notes.remove(&tab);
            if tab == Tab::Review {
                (self.review, self.review_asked) = (None, None);
            }
            if self.split.as_ref().is_some_and(|(with, of)| of == &tab || with.as_ref() == Some(&tab)) {
                self.split = None;
            }
            self.activate(self.active.min(self.other.len()));
            let now = self.active.checked_sub(1).and_then(|i| self.other.get(i));
            if self.previous.as_ref().is_some_and(|p| p == &tab || Some(p) == now) {
                self.previous = None;
            }
        }
    }
}

impl Shell {
    pub(super) fn follow_tabs(&mut self, key: Option<&ThreadKey>) {
        // A pane selected before its first turn acquires a transcript key on refresh.
        if let (Some(old @ ThreadKey::Pane(_)), Some(new @ ThreadKey::Transcript(..))) =
            (&self.selected, key)
            && self.thread().is_some()
            && let Some(tabs) = self.tabs.remove(old)
        {
            self.tabs.entry(new.clone()).or_insert(tabs);
        }
    }

    /// Tabs of threads the catalog no longer lists go with them.
    pub(super) fn prune_tabs(&mut self) {
        let Some(data) = &self.data else { return };
        let mut listed = std::collections::HashSet::new();
        data.each(&mut |t| {
            listed.insert(t.key());
        });
        // A thread's tabs, and the shells in them, follow it to its new key.
        let mut moved = vec![];
        for key in self.tabs.keys().filter(|k| !listed.contains(*k)) {
            if let Some(new) = data.now(key).filter(|new| !self.tabs.contains_key(new)) {
                moved.push((key.clone(), new));
            }
        }
        for (old, new) in moved {
            if let Some(tabs) = self.tabs.remove(&old) {
                self.tabs.insert(new, tabs);
            }
        }
        // An open note may hold an edit not saved.
        // ponytail: a shell whose thread is gone keeps running unseen until the app quits; list them if that piles up.
        let selected = self.selected.as_ref();
        self.tabs.retain(|key, tabs| listed.contains(key) || Some(key) == selected || !tabs.terminals.is_empty() || !tabs.notes.is_empty());
    }

    pub(super) fn current_tabs(&self) -> Option<&Tabs> {
        self.tabs.get(self.selected.as_ref()?)
    }

    pub(super) fn active_tab(&self) -> Option<&Tab> {
        let tabs = self.current_tabs()?;
        tabs.other.get(tabs.overflow_index()?)
    }

    pub(super) fn open_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(key) = self.selected.clone() {
            // Asked for again, a page in a window of its own comes forward. Only showing its tab leaves it where it is.
            #[cfg(not(target_os = "macos"))]
            if let Tab::Preview(port) = tab
                && let Some(view) = self.tabs.get(&key).and_then(|t| t.previews.get(&port)).cloned()
            {
                view.update(cx, |v, cx| v.show_window(cx));
            }
            self.tabs.entry(key).or_default().open(tab);
            self.tab_changed(cx);
        }
    }

    pub(super) fn activate_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tabs) = self.selected.as_ref().and_then(|k| self.tabs.get_mut(k)) {
            tabs.activate(index);
        }
        self.tab_changed(cx);
    }

    pub(super) fn close_tab(&mut self, cx: &mut Context<Self>) {
        let note = self.active_tab().and_then(|tab| self.current_tabs()?.notes.get(tab).cloned());
        if note.is_some_and(|view| !view.update(cx, |v, cx| v.settled(cx))) {
            return;
        }
        if let Some(tabs) = self.selected.as_ref().and_then(|k| self.tabs.get_mut(k)) {
            tabs.close();
        }
        self.tab_changed(cx);
    }

    fn tab_changed(&mut self, cx: &mut Context<Self>) {
        // With no thread there are no tabs to show in a page's place.
        if self.selected.is_none() {
            return;
        }
        (self.in_notes, self.machines, self.page) = (false, None, None);
        self.leave_designs(cx);
        self.adding_tab = None;
        // A terminal starts when its tab is shown, not when the window next draws.
        if let Some(tab @ (Tab::Shell(_) | Tab::Job(_))) = self.active_tab().cloned() {
            self.terminal(&tab, cx);
        }
        self.sync_terminals(cx);
        // The Review tab shown again reads the review again: it may have changed outside.
        if self.active_tab() == Some(&Tab::Review)
            && let Some((_, view)) = self.current_tabs().and_then(|t| t.review.clone())
        {
            view.update(cx, |v, cx| v.refresh(cx));
        }
        self.sync_walk(cx);
        self.focus_preview(cx);
        if self.active_tab().is_none()
            && let Some(doc) = &self.document
        {
            doc.update(cx, |v, cx| {
                v.compose.focus_on_open = true;
                cx.notify();
            });
        }
        cx.notify();
    }

    /// The page takes the keyboard when its tab, or the thread it is in front of, is shown.
    pub(super) fn focus_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(&Tab::Preview(port)) = self.active_tab()
            && let Some(view) = self.current_tabs().and_then(|t| t.previews.get(&port)).cloned()
        {
            view.update(cx, |v, cx| {
                v.focus_on_show = true;
                cx.notify();
            });
        }
        // A run's question takes a digit and Enter as soon as it is opened.
        if self.active_tab().is_none()
            && let Some(page) = self.run_view(cx)
        {
            page.update(cx, |v, cx| {
                v.focus_on_open = true;
                cx.notify();
            });
        }
    }

    /// The active tab, beside the tab shown before it while split.
    pub(super) fn tab_content(&mut self, wide: bool, cx: &mut Context<Self>) -> Div {
        let active = self.current_tabs().map_or(0, |t| t.active);
        let beside = self.current_tabs().and_then(|t| {
            let (with, of) = t.split.as_ref()?;
            (Some(of) == self.active_tab()).then(|| with.as_ref().map_or(Some(0), |w| Some(t.other.iter().position(|o| o == w)? + 1)))?
        });
        let main = self.tab_pane(active, cx);
        match beside {
            Some(other) => {
                let first = self.tab_pane(other, cx);
                self.split_panes(first, main, wide, cx)
            }
            None => main,
        }
    }

    /// One tab's content by its index in the strip; 0 is the thread.
    fn tab_pane(&mut self, index: usize, cx: &mut Context<Self>) -> Div {
        let pane = div().flex_1().min_h_0().min_w_0();
        let message = |pane: Div, text: &'static str, cx: &Context<Self>| {
            pane.pt(px(36.)).text_center().text_color(cx.global::<Theme>().t3).child(text)
        };
        let tab = index.checked_sub(1).and_then(|i| self.current_tabs()?.other.get(i).cloned());
        let Some(tab) = tab else {
            if let Some(run) = self.run_view(cx) {
                return pane.child(run);
            }
            let empty = self.selected.is_some() && self.document.is_none();
            let pane = pane.children(self.document.clone());
            return if empty { message(pane, "No local transcript yet.", cx) } else { pane };
        };
        match &tab {
            Tab::Job(_) | Tab::Preview(_) if self.current_tabs().is_some_and(|t| t.unsure) => pane,
            Tab::File(path) | Tab::Diff(path) | Tab::Uncommitted(path) | Tab::Committed(path) => {
                let Some(root) = self.checkout().map(|(_, root)| root.to_owned()) else {
                    return message(pane, "No local checkout for this thread.", cx);
                };
                let run = self.run().map(|r| r.id.clone());
                let Some(tabs) = self.selected.as_ref().and_then(|k| self.tabs.get_mut(k)) else {
                    return pane;
                };
                let source = match tabs.sources.get(&tab) {
                    Some((read, source)) if *read == root => source.clone(),
                    _ => {
                        let shown = match tab {
                            Tab::Diff(_) => source::Shown::Diff,
                            Tab::Uncommitted(_) => source::Shown::Uncommitted,
                            Tab::Committed(_) => source::Shown::Committed,
                            _ => run.map_or(source::Shown::File, source::Shown::Run),
                        };
                        let (at, path) = (root.clone().into(), path.clone());
                        let source = cx.new(|cx| source::Source::new(at, path, shown, cx));
                        tabs.sources.insert(tab.clone(), (root, source.clone()));
                        source
                    }
                };
                pane.child(source)
            }
            Tab::Shell(_) | Tab::Job(_) => match self.terminal(&tab, cx) {
                Some(view) => pane.flex().child(view),
                None if matches!(tab, Tab::Job(_)) => message(pane, "This job has no run in this checkout.", cx),
                None => message(pane, "No checkout to open a shell in.", cx),
            },
            Tab::Review => match self.review_view(None, cx) {
                Some(view) => pane.flex().child(view),
                None => message(pane, "No local checkout for this thread.", cx),
            },
            Tab::Preview(port) => {
                let Some(tabs) = self.selected.as_ref().and_then(|k| self.tabs.get_mut(k)) else {
                    return pane;
                };
                let view = tabs.previews.entry(*port).or_insert_with(|| cx.new(|_| crate::preview::PreviewView::new(*port)));
                pane.flex().child(view.clone())
            }
            Tab::Note(slug) => match self.note_view(slug, cx) {
                Some(view) => pane.child(view),
                None => message(pane, "No local checkout for this thread.", cx),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn only_the_tabs_after_the_thread_scroll_and_close() {
        let mut tabs = Tabs::default();
        tabs.close();
        assert_eq!(tabs.overflow_index(), None);
        let file = Tab::File("src/store.rs".into());
        let diff = Tab::Diff("src/store.rs".into());
        tabs.open(file.clone());
        assert_eq!(tabs.overflow_index(), Some(0));
        tabs.open(diff.clone());
        tabs.open(Tab::File("tests/store.rs".into()));
        assert_eq!(tabs.overflow_index(), Some(2));
        tabs.open(file);
        assert_eq!((tabs.active, tabs.other.len()), (1, 3));
        tabs.activate(0);
        tabs.close();
        assert_eq!((tabs.overflow_index(), tabs.other.len()), (None, 3));
        tabs.activate(1);
        tabs.close();
        assert_eq!(tabs.other[0], diff);
        assert_eq!(tabs.overflow_index(), Some(0));
        tabs.activate(2);
        tabs.close();
        assert_eq!(tabs.active, 1);
        tabs.close();
        assert_eq!(tabs.active, 0);
    }

    #[test]
    fn a_split_and_the_tab_before_are_kept_by_tab_and_end_with_either() {
        let mut tabs = Tabs::default();
        let (a, b) = (Tab::Shell(1), Tab::Shell(2));
        tabs.open(a.clone());
        tabs.open(b.clone());
        assert_eq!(tabs.previous, Some(a.clone()));
        tabs.split = Some((tabs.previous.clone(), b.clone()));
        tabs.activate(1);
        tabs.close();
        assert_eq!((tabs.split.clone(), tabs.previous.clone()), (None, None));
        tabs.close();
        assert_eq!((tabs.active, tabs.previous.clone()), (0, None));
    }

    #[test]
    fn one_file_named_two_ways_opens_one_tab() {
        let mut tabs = Tabs::default();
        for name in ["/repo/./src/store.rs", "/repo/src/../src/store.rs", "/repo/src/store.rs"] {
            tabs.open(Tab::File(normalize(Path::new(name))));
        }
        assert_eq!(tabs.other, [Tab::File("/repo/src/store.rs".into())]);
        assert_eq!(normalize(Path::new("../a/./b/..")), Path::new("../a"));
    }

    #[test]
    fn a_path_without_a_file_name_is_its_own_label() {
        assert_eq!(Tab::File("/repo/src/..".into()).label(), "/repo/src/..");
        assert_eq!(Tab::Diff("/repo/src/store.rs".into()).label(), "store.rs");
    }

    #[test]
    fn tabs_of_threads_no_longer_listed_are_dropped() {
        let mut shell = Shell {
            data: Some(crate::Catalog {
                projects: vec![],
                koala: crate::Thread {
                    head: Default::default(),
                    pane: None,
                    state: crate::State::Idle,
                    project: None,
                    remote: None,
                    subs: vec![],
                    day: crate::catalog::Day::Today,
                    started: 0,
                },
                unread: Default::default(),
            }),
            selected: Some(ThreadKey::Pane("open".into())),
            ..Default::default()
        };
        for key in ["open", "gone"] {
            shell.tabs.entry(ThreadKey::Pane(key.into())).or_default().open(Tab::Note(key.into()));
        }
        shell.prune_tabs();
        assert_eq!(shell.tabs.keys().collect::<Vec<_>>(), [&ThreadKey::Pane("open".into())]);
    }

    // 29. A restart brought back no tab.
    #[test]
    fn a_job_or_page_that_ended_with_the_app_away_leaves_no_tab() {
        use crate::jobs::{JobInfo, tests::info};
        let web = JobInfo { port: Some(5173), ..info(mallee::job::Status::Ready) };
        let mut tabs = Tabs::default();
        let file = Tab::File("a.rs".into());
        let all = [Tab::Shell(1), Tab::Job("gone".into()), file.clone(), Tab::Job("web".into()), Tab::Preview(5173), Tab::Preview(4000)];
        for tab in all {
            tabs.open(tab);
        }
        tabs.open(Tab::Preview(5173));
        let (other, active) = tabs.kept();
        assert!(!other.contains(&Tab::Shell(1)));
        let mut back = Tabs::back(other.clone(), active);
        assert!(back.settle(std::slice::from_ref(&web)));
        assert_eq!(back.other, [file, Tab::Job("web".into()), Tab::Preview(5173)]);
        assert_eq!(back.front(), Some(&Tab::Preview(5173)));
        // Only once: a job that ends later keeps its tab.
        assert!(!back.settle(&[]) && back.other.len() == 3);
        // The one in front is gone: the thread is.
        let mut back = Tabs::back(other, active);
        back.settle(&[]);
        assert_eq!((back.other.len(), back.active), (1, 0));
    }

    #[test]
    fn several_shells_and_a_named_job_have_distinct_tabs() {
        let mut tabs = Tabs::default();
        tabs.open(tabs.next_shell());
        tabs.open(Tab::Job("save".into()));
        tabs.open(tabs.next_shell());
        tabs.open(Tab::Job("save".into()));
        assert_eq!(
            tabs.other.iter().map(Tab::label).collect::<Vec<_>>(),
            ["shell", "save", "shell 2"]
        );
        assert_eq!(tabs.active, 2);
    }

    #[test]
    fn resumed_threads_in_different_checkouts_keep_separate_tabs() {
        let a = ThreadKey::Transcript("session".into(), "first.jsonl".into());
        let b = ThreadKey::Transcript("session".into(), "copy.jsonl".into());
        let mut shell = Shell::default();
        let file = Tab::File("a.rs".into());
        shell.tabs.entry(a.clone()).or_default().open(file.clone());
        shell.selected = Some(b.clone());
        assert_eq!(shell.active_tab(), None);
        shell
            .tabs
            .entry(b)
            .or_default()
            .open(Tab::Note("plan".into()));
        assert_eq!(shell.active_tab(), Some(&Tab::Note("plan".into())));
        shell.selected = Some(a);
        assert_eq!(shell.active_tab(), Some(&file));
    }

    #[test]
    fn the_edited_name_and_diff_header_open_the_same_path_in_different_views() {
        let file = std::env::temp_dir().join(format!("mallee-edits-{}.jsonl", std::process::id()));
        std::fs::write(&file, concat!(
            r#"{"type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","call_id":"a","input":"*** Begin Patch\n*** Update File: src/store.rs\n@@\n-before\n+after\n*** End Patch"}}"#,
            "\n",
            r#"{"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"a","output":"Exit code: 0"}}"#,
            "\n",
        )).unwrap();
        let mut app = gpui::TestAppContext::single();
        app.set_global(Theme::dark());
        let (view, cx) = app.add_window_view(|_, cx| {
            ThreadView::new(
                mallee::readers::Conversation {
                    file: file.clone(),
                    cwd: "/project/nested".into(),
                    agent: "codex",
                    ..Default::default()
                },
                cx,
            )
        });
        let mut opened = cx.events::<Tab, _>(&view);
        cx.simulate_resize(gpui::size(px(960.), px(640.)));
        cx.run_until_parked();
        let path = PathBuf::from("/project/nested/src/store.rs");
        for (id, expected) in [
            ("edit-file", Tab::File(path.clone())),
            ("edit-diff", Tab::Diff(path)),
        ] {
            let bounds = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"));
            cx.simulate_click(bounds.center(), Default::default());
            cx.run_until_parked();
            assert_eq!(opened.try_recv().unwrap(), expected);
        }
        std::fs::remove_file(file).unwrap();
    }
}
