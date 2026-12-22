//! The checkout's review read along its reading path: one stop at a time, the change around its line with the
//! findings on it, and a reply about a line sent to the thread's agent.
use crate::compose::input::{Field, Input};
use crate::{Theme, tabs::Tab, thread};
use gpui::{
    Context, Div, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, MouseButton, Role, SharedString, Task,
    Transformation, Window, anchored, deferred, div, prelude::*, px, radians,
};
use mallee::review::{Listed, Reviews, Row, State, Stop, Thread as Finding};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::PathBuf,
    time::Duration,
};

/// Words for the thread's agent, quoting the line they are about.
pub(crate) struct Reply(pub String);
/// The review shown changed, here or outside: the panel reads it again.
pub(crate) struct Wrote;

impl EventEmitter<Reply> for ReviewView {}
impl EventEmitter<Wrote> for ReviewView {}
impl EventEmitter<Tab> for ReviewView {}

/// Which numbers a row shows: both sides in one stream, or one half of a split.
#[derive(Clone, Copy, PartialEq)]
enum Half {
    Both,
    Old,
    New,
}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Base,
    More,
}

/// What the page is asked to show: a stop on the reading path, or a finding by its id.
#[derive(Clone)]
pub(crate) enum Step {
    Stop(usize),
    Finding(String),
}

/// The page's steps are the path's stops, then the findings.
fn index(state: &State, to: &Step) -> Option<usize> {
    match to {
        Step::Stop(n) => (*n < state.path.len()).then_some(*n),
        Step::Finding(id) => state.threads.iter().position(|f| f.id == *id).map(|i| state.path.len() + i),
    }
}

fn finding_at(state: &State, step: usize) -> Option<&Finding> {
    state.threads.get(step.checked_sub(state.path.len())?)
}

/// The stop at `step`; a finding is a stop at its own line.
fn stop_at(state: &State, step: usize) -> Option<Stop> {
    let finding = |f: &Finding| Stop {
        id: f.id.clone(),
        file: f.file.clone(),
        line: f.line,
        side: f.side.clone(),
        why: f.first.clone(),
        detached: outdated(f),
        ..Default::default()
    };
    state.path.get(step).cloned().or_else(|| finding_at(state, step).map(finding))
}

/// Open, or a fix claimed: whether its line is still there or not.
fn live(f: &Finding) -> bool {
    matches!(f.standing.as_str(), "open" | "addressed")
}

/// Its line has changed since: no row has it any more.
pub(crate) fn outdated(f: &Finding) -> bool {
    f.state == "detached"
}

/// The row an outdated finding shows under on another step: the last one no further down than its line was, else the first.
fn was_at(rows: &[Row], f: &Finding) -> usize {
    let number = |r: &Row| if f.side == "old" { r.old } else { r.new };
    rows.iter().rposition(|r| number(r).is_some_and(|n| n <= f.line)).unwrap_or(0)
}

/// How often an open Review tab checks whether its review changed: an agent files, answers and lays out the path.
// ponytail: a few git calls per open Review tab per recheck; watch the review's file if tabs pile up.
const RECHECK: Duration = Duration::from_secs(2);

pub(crate) struct ReviewView {
    root: PathBuf,
    /// The review chosen under "Against …"; none is the checkout's own.
    pub(crate) slug: Option<String>,
    state: Option<Result<State, String>>,
    /// The reviews kept here, which the base picker offers.
    kept: Vec<Listed>,
    base: String,
    pub step: usize,
    /// Asked for before the review that has it was read.
    want: Option<Step>,
    /// The person went to this step or clicked a line on it: a path written meanwhile leaves them there.
    chosen: bool,
    /// Stops passed on the way to this one.
    pub seen: HashSet<usize>,
    pub split: bool,
    /// Each file's rows as the review has them, read when a stop first shows it.
    rows: HashMap<String, Result<Vec<Row>, String>>,
    /// The row a reply quotes, by its index in the stop's file; none is the stop's own line.
    line: Option<usize>,
    /// The reply quotes its line until × drops it.
    quoting: bool,
    reply: Input,
    focus: FocusHandle,
    /// Who the reply reaches ("claude on fedora") and the person's initial, as the thread's composer has them;
    /// none when no thread here can take it.
    pub to: Option<String>,
    pub initial: SharedString,
    menu: Option<Menu>,
    /// Why the last write failed (Resolve), and why the reply was not sent.
    write_note: Option<String>,
    reply_note: Option<String>,
    /// Findings being resolved, whose Resolve is gone until the write lands.
    resolving: HashSet<String>,
    /// The reply is on its way to the agent.
    replying: bool,
    /// The review, finding and words of the reply on its way, kept under the finding once the agent has it.
    about: Option<(String, String, String)>,
    /// Who has the last reply, until the next words or another step.
    sent: Option<String>,
    mono: &'static str,
    read: Option<Task<()>>,
    rows_read: Option<Task<()>>,
}

/// A severity as the frames write it: capitalised ("Major").
pub(crate) fn severity(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A stop's why as its title and what follows: "Check the plan before sending. A draft can outlive…"
/// splits after its first sentence, one at least 12 characters long (so "e.g. " is no end).
pub(crate) fn title(why: &str) -> (&str, &str) {
    let why = why.trim();
    match why.match_indices(". ").map(|(i, _)| i).find(|&i| why[..i].chars().count() >= 12) {
        Some(i) => (&why[..i], why[i + 2..].trim()),
        None if why.ends_with("...") => (why, ""),
        None => (why.strip_suffix('.').unwrap_or(why), ""),
    }
}

/// A finding filed by an agent (a first pass), not by a person or pulled from GitHub.
pub(crate) fn by_agent(f: &Finding) -> bool {
    !matches!(f.sender.as_str(), "" | "you" | "github")
}

/// The row of a stop's line, on its side; none for a detached stop or a line the rows don't have.
fn stop_row(rows: &[Row], stop: &Stop) -> Option<usize> {
    let (line, old) = (stop.line, stop.side == "old");
    if stop.detached || line == 0 {
        return None;
    }
    rows.iter().position(|r| if old { r.old == Some(line) && r.kind != "add" } else { r.new == Some(line) && r.kind != "del" })
}

/// The rows shown for a stop: the change around its row as the TUI leaves it unfolded, at most 20 rows each way.
fn hunk(rows: &[Row], at: usize) -> Range<usize> {
    let folds = mallee::review::folds(rows, &HashSet::new(), false);
    let start = folds.iter().map(|f| f.1).filter(|&end| end <= at).max().unwrap_or(0);
    let end = folds.iter().map(|f| f.0).filter(|&start| start > at).min().unwrap_or(rows.len());
    start.max(at.saturating_sub(20))..end.min(at + 21)
}

/// A menu's rows, the chosen one ticked; `close` is called for a click outside it.
pub(crate) fn menu<V: 'static>(
    id: &'static str, items: Vec<(String, bool, gpui::Stateful<Div>)>, close: fn(&mut V), t: &Theme, cx: &Context<V>,
) -> gpui::Deferred {
    let hover = t.hov;
    let menu = div()
        .id(id)
        .role(Role::Menu)
        .min_w(px(170.))
        .p(px(5.))
        .rounded(px(8.))
        .bg(t.pop)
        .shadow_lg()
        .border_1()
        .border_color(t.line2)
        .text_color(t.t1)
        .occlude()
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |view, _, _, cx| {
                close(view);
                cx.notify();
            }),
        )
        .children(items.into_iter().map(move |(label, on, item)| {
            item.role(Role::MenuItem)
                .aria_label(label.clone())
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .px(px(8.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(div().w(px(12.)).child(if on { "✓" } else { "" }))
                .child(label)
        }));
    deferred(anchored().snap_to_window_with_margin(px(8.)).child(menu))
}

/// A range between two whole commit hashes, as a factory's reviews are named, with each cut to seven.
fn short_ends(label: &str) -> String {
    let cut = |end: &str| if end.len() == 40 && end.bytes().all(|b| b.is_ascii_hexdigit()) { end[..7].to_owned() } else { end.to_owned() };
    label.split("..").map(cut).collect::<Vec<_>>().join("..")
}

impl ReviewView {
    pub(crate) fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            root,
            slug: None,
            state: None,
            kept: vec![],
            base: String::new(),
            step: 0,
            want: None,
            chosen: false,
            seen: HashSet::new(),
            split: false,
            rows: HashMap::new(),
            line: None,
            quoting: true,
            reply: Input::default(),
            focus: cx.focus_handle(),
            to: None,
            initial: SharedString::default(),
            menu: None,
            write_note: None,
            reply_note: None,
            resolving: HashSet::new(),
            replying: false,
            about: None,
            sent: None,
            mono: crate::theme::mono(cx),
            read: None,
            rows_read: None,
        };
        view.read(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(RECHECK).await;
                if this.update(cx, |view, cx| view.refresh(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        view
    }

    #[cfg(any(test, all(debug_assertions, feature = "proof")))]
    pub(crate) fn loaded(&self) -> bool {
        self.read.is_none() && self.rows_read.is_none()
    }

    fn state(&self) -> Option<&State> {
        self.state.as_ref()?.as_ref().ok()
    }

    pub(crate) fn stops(&self) -> usize {
        self.state().map_or(0, |s| s.path.len() + s.threads.len())
    }

    fn stop(&self) -> Option<Stop> {
        stop_at(self.state()?, self.step)
    }

    /// The step to show of `new`, just read: the one asked for, else the one shown before, else the first.
    fn place(&mut self, new: &State) -> usize {
        if let Some(step) = self.want.take().and_then(|to| index(new, &to)) {
            return step;
        }
        let first = if new.path.is_empty() { new.threads.iter().position(live).unwrap_or(0) } else { 0 };
        let Some(old) = self.state().filter(|s| s.slug == new.slug) else { return first };
        if old.path.is_empty() && !new.path.is_empty() && !self.chosen && self.reply.buf.text.is_empty() {
            return first;
        }
        match finding_at(old, self.step) {
            Some(f) => index(new, &Step::Finding(f.id.clone())).unwrap_or(first),
            None if old.path.is_empty() || new.path.is_empty() => first,
            None => self.step.min(new.path.len() - 1),
        }
    }

    /// The review read again: after a write, or another review picked.
    fn read(&mut self, cx: &mut Context<Self>) {
        let (root, slug) = (self.root.clone(), self.slug.clone());
        let task = cx.background_spawn(async move {
            let reviews = Reviews::at(&root);
            let state = match &slug {
                Some(slug) => reviews.on(slug).state().map(Some),
                None => reviews.checkout_state(),
            };
            let state = state
                .map_err(|e| e.to_string())
                .and_then(|s| s.ok_or_else(|| "This checkout has no review yet.".to_owned()));
            (state, reviews.list().unwrap_or_default(), reviews.base().unwrap_or_default())
        });
        self.read = Some(cx.spawn(async move |this, cx| {
            let (state, kept, base) = task.await;
            this.update(cx, |view, cx| {
                view.read = None;
                let same = view.state.as_ref() == Some(&state) && view.kept == kept && view.base == base;
                (view.kept, view.base) = (kept, base);
                if view.state.as_ref().is_some_and(|s| *s != state) {
                    cx.emit(Wrote);
                }
                if let Ok(s) = &state {
                    view.step = view.place(s);
                }
                view.state = Some(state);
                // The stop's file shows as it was until it is read again; the others are read when shown.
                let file = view.stop().map(|s| s.file);
                view.rows.retain(|f, _| Some(f) == file.as_ref());
                view.read_rows(true, cx);
                if !same {
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// Another review than the one shown, from its start.
    pub(crate) fn show_kept(&mut self, slug: String, cx: &mut Context<Self>) {
        self.slug = Some(slug);
        // Rows still being read are the other review's.
        (self.want, self.rows_read, self.sent) = (None, None, None);
        (self.step, self.chosen, self.line, self.quoting, self.menu) = (0, false, None, true, None);
        self.seen.clear();
        self.read(cx);
    }

    /// The review read again unless a read is under way: on every recheck, the tab shown again, or another view
    /// wrote to it.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.read.is_none() && self.rows_read.is_none() {
            self.read(cx);
        }
    }

    /// Where the panel's reading path is: none while another review than the checkout's is picked.
    pub(crate) fn walk(&self) -> Option<(usize, HashSet<usize>)> {
        self.slug.is_none().then(|| (self.step, self.seen.clone()))
    }

    /// The stop's file read: once, or `again`.
    fn read_rows(&mut self, again: bool, cx: &mut Context<Self>) {
        let Some(state) = self.state() else { return };
        let Some(stop) = self.stop().filter(|s| !s.file.is_empty()) else { return };
        if !again && self.rows.contains_key(&stop.file) {
            return;
        }
        let (root, slug, file) = (self.root.clone(), state.slug.clone(), stop.file.clone());
        let task = cx.background_spawn(async move {
            let rows = Reviews::at(&root).on(&slug).file(&file).map_err(|e| e.to_string());
            (file, rows)
        });
        self.rows_read = Some(cx.spawn(async move |this, cx| {
            let (file, rows) = task.await;
            this.update(cx, |view, cx| {
                view.rows_read = None;
                if view.rows.get(&file) != Some(&rows) {
                    view.follow_line(&file, &rows);
                    view.rows.insert(file, rows);
                    cx.notify();
                }
                view.read_rows(false, cx);
            })
            .ok();
        }));
    }

    /// The line clicked keeps its text as the file changes around it; one that is gone is no longer quoted.
    fn follow_line(&mut self, file: &str, new: &Result<Vec<Row>, String>) {
        let Some(i) = self.line.filter(|_| self.stop().is_some_and(|s| s.file == file)) else { return };
        let Some(Ok(old)) = self.rows.get(file) else { return };
        let same = |r: &Row| old.get(i).is_some_and(|o| (&o.kind, &o.text) == (&r.kind, &r.text));
        let rows = new.as_deref().unwrap_or_default();
        self.line = (0..rows.len()).filter(|&j| same(&rows[j])).min_by_key(|j| j.abs_diff(i));
        self.quoting &= self.line.is_some();
    }

    /// The stop `step` of the path shown; the one left counts as seen.
    pub(crate) fn go(&mut self, step: usize, cx: &mut Context<Self>) {
        if step >= self.stops() || step == self.step {
            return;
        }
        if self.state().is_some_and(|s| self.step < s.path.len()) {
            self.seen.insert(self.step);
        }
        (self.step, self.chosen) = (step, true);
        (self.line, self.quoting, self.menu, self.sent) = (None, true, None, None);
        self.read_rows(false, cx);
        cx.notify();
    }

    /// The checkout's own review at `to`, read again when it is not in the one shown.
    fn show(&mut self, to: Step, cx: &mut Context<Self>) {
        if self.slug.is_none() && let Some(step) = self.state().and_then(|s| index(s, &to)) {
            return self.go(step, cx);
        }
        if self.slug.take().is_some() {
            self.seen.clear();
        }
        (self.want, self.chosen, self.line, self.quoting, self.menu) = (Some(to), true, None, true, None);
        self.read(cx);
        cx.notify();
    }

    fn resolve(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(slug) = self.state().map(|s| s.slug.clone()) else { return };
        if !self.resolving.insert(id.clone()) {
            return;
        }
        let root = self.root.clone();
        let task = cx.background_spawn(async move { Reviews::at(&root).on(&slug).resolve(&id).map(|_| id) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |view, cx| {
                view.write_note = result.as_ref().err().map(|e| e.to_string());
                view.read(cx);
            })
            .ok();
            // Resolve comes back, if it failed, once the review has been read again.
            this.update(cx, |view, cx| {
                match result {
                    Ok(id) => view.resolving.remove(&id),
                    Err(_) => std::mem::take(&mut view.resolving).is_empty(),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The stop's rows, and the one its line is on when they have it.
    fn stop_rows(&self) -> Option<(&[Row], Option<usize>)> {
        let stop = self.stop()?;
        let rows = self.rows.get(&stop.file)?.as_ref().ok()?;
        Some((rows, stop_row(rows, &stop)))
    }

    /// The row a reply quotes: the one clicked, else the stop's own.
    fn quoted(&self) -> Option<usize> {
        self.line.or(self.stop_rows()?.1)
    }

    /// The line a reply quotes: where it is, and its text; for an outdated finding, the line as it was.
    fn quote(&self) -> Option<(String, String)> {
        let stop = self.stop()?;
        let opened = self.state().and_then(|s| finding_at(s, self.step));
        if let Some(f) = opened.filter(|f| self.line.is_none() && outdated(f) && !f.anchor_text.trim().is_empty()) {
            return Some((format!("{}:{} as it was", f.file, f.line), f.anchor_text.trim().to_owned()));
        }
        let (rows, _) = self.stop_rows()?;
        let row = rows.get(self.quoted()?)?;
        let number = if row.kind == "del" { row.old } else { row.new };
        Some((format!("{}:{}", stop.file, number?), row.text.trim().to_owned()))
    }

    /// The finding a reply answers: the one opened, else the first open one on the quoted line.
    fn answered(&self) -> Option<&Finding> {
        let state = self.state().filter(|_| self.quoting)?;
        let row = self.stop_rows().and_then(|(rows, _)| Some((rows, self.quoted()?)));
        let file = self.stop().map(|s| s.file);
        let on = |f: &&Finding| row.is_some_and(|(rows, i)| {
            rows.get(i).is_some_and(|r| r.threads.contains(&f.id)) || outdated(f) && file.as_ref() == Some(&f.file) && was_at(rows, f) == i
        });
        // Another line clicked is about that line.
        let opened = finding_at(state, self.step).filter(|f| self.line.is_none() || on(f));
        opened.or_else(|| state.threads.iter().find(|f| live(f) && on(f)))
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let text = self.reply.buf.text.trim();
        if text.is_empty() || self.replying || self.to.is_none() {
            return;
        }
        let mut words = String::new();
        if let Some((place, line)) = self.quote().filter(|_| self.quoting) {
            words += &format!("{place} `{line}`\n\n");
        }
        let finding = self.answered();
        if let Some(f) = finding {
            let severity = if f.severity.is_empty() { String::new() } else { format!(", {}", f.severity) };
            let body: Vec<_> = f.posts.first().map_or(f.first.as_str(), |p| &p.body).lines().map(|l| format!("> {l}")).collect();
            words += &format!("Review finding {}{severity}, from {}:\n{}\n\n", f.id, f.sender, body.join("\n"));
        }
        words += text;
        self.about = self.state().zip(finding).map(|(s, f)| (s.slug.clone(), f.id.clone(), text.to_owned()));
        cx.emit(Reply(words));
    }

    /// The thread is delivering the reply.
    pub(crate) fn replying(&mut self, cx: &mut Context<Self>) {
        (self.replying, self.reply_note, self.sent) = (true, None, None);
        cx.notify();
    }

    /// How the delivery ended: the reply goes once the agent has it, else it stays here, saying why.
    pub(crate) fn delivered(&mut self, outcome: Result<(), String>, cx: &mut Context<Self>) {
        self.replying = false;
        match outcome {
            Ok(()) => {
                (self.reply, self.reply_note, self.sent) = (Input::default(), None, self.to.clone());
                self.keep_reply(cx);
            }
            Err(why) => self.reply_note = Some(format!("Not sent: {why}")),
        }
        cx.notify();
    }

    /// The reply sent, written under the finding it answers.
    fn keep_reply(&mut self, cx: &mut Context<Self>) {
        let Some((slug, id, words)) = self.about.take() else { return };
        let root = self.root.clone();
        let task = cx.background_spawn(async move { Reviews::at(&root).on(&slug).reply(&id, &words) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |view, cx| {
                view.write_note = result.err().map(|e| format!("Sent, but not kept in the review: {e}"));
                view.read(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.reply.marked.is_some() {
            return;
        }
        match e.keystroke.key.as_str() {
            "enter" if !e.keystroke.modifiers.modified() => {
                if !e.is_held {
                    self.send(cx);
                }
            }
            _ if self.reply.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// What it is against: a range's base as written, else the repository's base branch.
    fn against(&self, state: &State) -> String {
        let revset = &state.target.revset;
        match revset.split_once("..") {
            Some((base, _)) if state.target.kind == "range" && !base.is_empty() => base.to_owned(),
            _ => self.base.clone(),
        }
    }

    fn button(&self, id: impl Into<gpui::ElementId>, t: &Theme) -> gpui::Stateful<Div> {
        let (hover, focus) = (t.hov, t.tint_s);
        div()
            .id(id)
            .role(Role::Button)
            .focusable()
            .tab_stop(true)
            .focus_visible(move |s| s.bg(focus))
            .hover(move |s| s.bg(hover))
            .cursor_pointer()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .h(px(24.))
            .rounded(px(5.))
    }

    fn menu(&self, items: Vec<(String, bool, gpui::Stateful<Div>)>, t: &Theme, cx: &Context<Self>) -> Div {
        div().absolute().right_0().top(px(26.)).child(menu("review-menu", items, |view: &mut Self| view.menu = None, t, cx))
    }

    fn path_bar(&self, state: &State, t: &Theme, cx: &Context<Self>) -> Div {
        // The path and the findings are counted apart.
        let stops = state.path.len();
        let (what, from, n) = if self.step < stops { ("", 0, stops) } else { ("Finding ", stops, state.threads.len()) };
        let stop = self.stop();
        let part = state.path.get(..=self.step).into_iter().flatten().rev().map(|s| s.part.as_str()).find(|p| !p.is_empty());
        let crumb = part.or(stop.as_ref().map(|s| title(&s.why).0)).unwrap_or_default().to_owned();
        let review = match state.target.number {
            Some(n) if state.target.kind == "pr" => format!("Review #{n}"),
            _ => "Review".to_owned(),
        };
        let arrow = |id: &'static str, back: bool, enabled: bool| {
            let chev = icon!("chev", if enabled { t.t2 } else { t.t3 }).size(px(13.));
            self.button(id, t)
                .debug_selector(move || id.into())
                .w(px(21.))
                .justify_center()
                .aria_label(if back { "Previous stop" } else { "Next stop" })
                .when(!enabled, |d| d.opacity(0.5))
                .child(if back { chev.with_transformation(Transformation::rotate(radians(std::f32::consts::PI))) } else { chev })
                .on_click(cx.listener(move |view, _, _, cx| {
                    if enabled {
                        view.go(if back { view.step - 1 } else { view.step + 1 }, cx);
                    }
                }))
        };
        // The picker swaps the review shown: it names the one shown, by its label once the list is read.
        let against = self.kept.iter().find(|r| r.slug == state.slug).map_or_else(|| format!("against {}", self.against(state)), |r| short_ends(&r.label));
        let base_open = self.menu == Some(Menu::Base);
        let base = self
            .button("review-base", t)
            .debug_selector(|| "review-base".into())
            .relative()
            .px(px(4.))
            .aria_label(format!("Switch review, showing {against}"))
            .aria_expanded(base_open)
            .child(format!("Review: {against}"))
            .child(icon!("down", t.t3).size(px(11.)))
            .on_click(cx.listener(move |view, _, _, cx| {
                // A click on the open menu's button has already closed it (a click outside the menu).
                view.menu = if base_open { None } else { Some(Menu::Base) };
                cx.notify();
            }))
            .when(base_open, |d| {
                let items = self
                    .kept
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let slug = r.slug.clone();
                        let item = div().id(("review-kept", i)).on_click(cx.listener(move |view, _, _, cx| {
                            view.show_kept(slug.clone(), cx);
                        }));
                        (short_ends(&r.label), r.slug == state.slug, item)
                    })
                    .collect();
                d.child(self.menu(items, t, cx))
            });
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(53.))
            .gap(px(8.))
            .text_size(px(13.))
            .text_color(t.t2)
            .child(div().flex_none().text_color(t.t1).child(review))
            .child(icon!("chev", t.t3).size(px(13.)))
            .child(div().min_w_0().truncate().child(crumb))
            .child(div().flex_1())
            .child(base)
            .when(n > 0, |d| {
                d.child(div().flex_none().ml(px(6.)).debug_selector(|| "review-count".into()).child(format!("{what}{} of {n}", self.step - from + 1)))
                    .child(arrow("review-previous", true, self.step > 0))
                    .child(arrow("review-next", false, self.step + 1 < from + n))
            })
    }

    fn finding(&self, f: &Finding, t: &Theme, cx: &Context<Self>) -> Div {
        let id = f.id.clone();
        let body = f.posts.first().map_or(f.first.as_str(), |p| p.body.as_str());
        let (head, rest) = body.split_once('\n').unwrap_or((body, ""));
        let agent = by_agent(f);
        let who = if agent { format!("{} · First pass", f.sender) } else { f.sender.clone() };
        let busy = self.resolving.contains(&f.id);
        let selector = format!("resolve-{id}");
        let resolve = self
            .button(SharedString::from(selector.clone()), t)
            .debug_selector(move || selector)
            .px(px(4.))
            .aria_label(format!("Resolve {}", f.first))
            .child("Resolve");
        div()
            .ml(px(68.))
            .mr(px(14.))
            .my(px(11.))
            .pl(px(13.))
            .pb(px(1.))
            .border_l_2()
            .border_color(t.tint)
            .font_family(".SystemUIFont")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(t.t2)
                    .when(!f.severity.is_empty(), |d| {
                        d.child(div().text_color(t.wait).font_weight(FontWeight::MEDIUM).child(severity(&f.severity))).child("·")
                    })
                    .when(outdated(f), |d| d.child(div().flex_none().text_color(t.wait).child("Outdated")).child("·"))
                    .when(agent, |d| d.child(crate::icons::agent_icon(&f.sender, 14., t)))
                    .child(div().min_w_0().truncate().child(who))
                    .child(div().flex_1())
                    .when(busy, |d| d.child("Resolving…"))
                    .when(!live(f), |d| d.child(severity(&f.standing)))
                    .when(!busy && live(f), |d| d.child(resolve.on_click(cx.listener(move |view, _, _, cx| view.resolve(id.clone(), cx))))),
            )
            .when(outdated(f) && !f.anchor_text.trim().is_empty(), |d| {
                let selector = format!("was-{}", f.id);
                let line = div().min_w_0().truncate().font_family(self.mono).text_color(t.t1).child(f.anchor_text.trim().to_owned());
                d.child(
                    div()
                        .debug_selector(move || selector)
                        .mt(px(5.))
                        .flex()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .text_color(t.t2)
                        .child(div().flex_none().child(format!("Line {} was", f.line)))
                        .child(line),
                )
            })
            .child(
                div()
                    .mt(px(5.))
                    .mb(px(2.))
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.t1)
                    .child(head.trim().to_owned()),
            )
            .when(!rest.trim().is_empty(), |d| {
                d.child(div().text_size(px(14.)).line_height(px(21.)).text_color(t.t1).child(rest.trim().to_owned()))
            })
            // What was said on it since.
            .children(f.posts.iter().enumerate().skip(1).map(|(i, p)| {
                let selector = format!("reply-{}-{i}", f.id);
                div()
                    .debug_selector(move || selector)
                    .mt(px(8.))
                    .child(div().text_size(px(12.5)).line_height(px(18.)).text_color(t.t2).child(p.author.clone()))
                    .child(div().text_size(px(14.)).line_height(px(21.)).text_color(t.t1).child(p.body.clone()))
            }))
    }

    /// One side of a row: its number, sign and text, the quoted line lit.
    fn side(&self, row: Option<&Row>, i: usize, half: Half, lang: &str, t: &Theme) -> Div {
        let Some(row) = row else { return div().flex_1().min_w_0().h(px(20.)) };
        let (sign, number) = match (row.kind.as_str(), half) {
            ("add", _) => ("+", row.new),
            ("del", _) => ("-", row.old),
            (_, Half::Old) => (" ", row.old),
            (_, Half::New) => (" ", row.new),
            (_, Half::Both) => (" ", row.new.or(row.old)),
        };
        let quoted = self.quoting && self.quoted() == Some(i);
        let text = div()
            .flex_none()
            .when(quoted, |d| d.bg(t.tint_s).border_b_1().border_color(t.tint))
            .child(thread::code(&row.text, lang, t));
        thread::code_row(number, Some(sign), text, t).flex_1().min_w_0().overflow_hidden().h(px(20.))
    }

    fn card(&self, state: &State, t: &Theme, cx: &Context<Self>) -> Div {
        let Some(stop) = &self.stop() else { return div() };
        // The finding opened, which shows whatever its state and even with no line to sit on.
        let opened = finding_at(state, self.step);
        let frame = div().flex().flex_col().border_1().border_color(t.line2).rounded(px(6.)).overflow_hidden();
        if stop.file.is_empty() {
            return frame.children(opened.map(|f| self.finding(f, t, cx)));
        }
        let file = state.files.iter().find(|f| f.path == stop.file);
        let (folder, name) = stop.file.rsplit_once('/').map_or(("", stop.file.as_str()), |(d, n)| (d, n));
        let layout = if self.split { "Split" } else { "Unified" };
        let more_open = self.menu == Some(Menu::More);
        let header = div()
            .flex()
            .items_center()
            .h(px(32.))
            .px(px(14.))
            .gap(px(8.))
            .text_size(px(12.5))
            .text_color(t.t2)
            .border_b_1()
            .border_color(t.line)
            .child(icon!("file", t.t3).size(px(13.)))
            .when(!folder.is_empty(), |d| d.child(div().min_w_0().truncate().child(format!("{} /", folder.replace('/', " / ")))))
            .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(t.t1).child(name.to_owned()))
            .when_some(file, |d, f| {
                d.child(div().text_color(t.addt).child(format!("+{}", f.added)))
                    .child(div().text_color(t.delt).child(format!("−{}", f.removed)))
            })
            .child(div().flex_1())
            .child(
                self.button("review-layout", t)
            .debug_selector(|| "review-layout".into())
                    .px(px(4.))
                    .aria_label(format!("{layout}, show {}", if self.split { "unified" } else { "split" }))
                    .child(layout)
                    .child(icon!("down", t.t3).size(px(11.)))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.split = !view.split;
                        cx.notify();
                    })),
            )
            .child(
                self.button("review-more", t)
            .debug_selector(|| "review-more".into())
                    .relative()
                    .w(px(22.))
                    .justify_center()
                    .aria_label("More")
                    .child("⋯")
                            .on_click(cx.listener(move |view, _, _, cx| {
                        view.menu = if more_open { None } else { Some(Menu::More) };
                        cx.notify();
                    }))
                    .when(more_open, |d| {
                        let path = self.root.join(&stop.file);
                        let open = |id: &'static str, tab: Tab| {
                            div().id(id).debug_selector(move || id.into()).on_click(cx.listener(move |view, _, _, cx| {
                                view.menu = None;
                                cx.emit(tab.clone());
                            }))
                        };
                        let items = vec![
                            ("Open diff".to_owned(), false, open("review-open-diff", Tab::Diff(path.clone()))),
                            ("Open file".to_owned(), false, open("review-open-file", Tab::File(path))),
                        ];
                        d.child(self.menu(items, t, cx))
                    }),
            );
        let card = frame.child(header);
        let rows = match self.rows.get(&stop.file) {
            Some(Ok(rows)) => rows,
            // Its file can be out of the change altogether.
            Some(Err(error)) => {
                return card.children(opened.map(|f| self.finding(f, t, cx))).child(div().p(px(14.)).text_color(t.t3).child(error.clone()));
            }
            None => return card.child(div().p(px(14.)).text_color(t.t3).child("Reading…")),
        };
        let row = stop_row(rows, stop);
        let loose = opened.filter(|f| row.is_none_or(|i| !rows[i].threads.contains(&f.id)));
        let card = card.children(loose.map(|f| self.finding(f, t, cx)));
        let Some(at) = row else {
            let what = if opened.is_some() { "finding" } else { "stop" };
            let why = match (stop.line, stop.detached) {
                (0, false) => format!("This {what} is about the whole file."),
                (_, true) => format!("This {what}'s line is gone from the change."),
                _ => format!("This {what}'s line is not in the change."),
            };
            return card.child(div().p(px(14.)).text_color(t.t3).debug_selector(|| "review-no-line".into()).child(why));
        };
        let lang = stop.file.rsplit('.').next().unwrap_or_default();
        let pairs = if self.split { mallee::review::pairs(rows) } else { vec![] };
        let mut range = hunk(rows, at);
        // Split from the start of a change the hunk starts inside, so no line loses the one it faces.
        while self.split && range.start > 0 && rows[range.start].kind != "context" && rows[range.start - 1].kind != "context" {
            range.start -= 1;
        }
        // A row (or half of one) that quotes its line when clicked.
        let pick = |line: Div, i: usize| {
            div()
                .id(("review-row", i))
                .debug_selector(move || format!("review-row-{i}"))
                .cursor_pointer()
                .child(line)
                .on_click(cx.listener(move |view, _, window, cx| {
                    (view.line, view.quoting, view.chosen) = (Some(i), true, true);
                    window.focus(&view.focus, cx);
                    cx.notify();
                }))
        };
        let gone: Vec<_> = state.threads.iter().filter(|f| f.file == stop.file && outdated(f) && live(f) && opened.is_none_or(|o| o.id != f.id))
            .map(|f| (was_at(rows, f), f)).collect();
        let mut code = div().py(px(7.)).font_family(self.mono).text_size(px(13.)).line_height(px(20.)).whitespace_nowrap();
        for i in range {
            let row = &rows[i];
            let facing = pairs.get(i).copied().flatten();
            let line = if self.split {
                // A removed line sits left of the added line it faces; that added line was drawn with it.
                if row.kind == "add" && facing.is_some() {
                    continue;
                }
                let (left, right) = match row.kind.as_str() {
                    "del" => (Some(i), facing),
                    "add" => (None, Some(i)),
                    _ => (Some(i), Some(i)),
                };
                // Each half is half the card, whatever its line holds; a changed half quotes its own line.
                let half = |j: Option<usize>, h: Half| {
                    let side = self.side(j.map(|j| &rows[j]), j.unwrap_or(i), h, lang, t);
                    let side = match j.filter(|_| left != right) {
                        Some(j) => pick(side, j).into_any_element(),
                        None => side.into_any_element(),
                    };
                    div().w_1_2().flex_none().overflow_hidden().flex().child(side)
                };
                let both = div().flex().child(half(left, Half::Old)).child(div().w(px(1.)).bg(t.line)).child(half(right, Half::New));
                if left == right { pick(both, i).into_any_element() } else { both.into_any_element() }
            } else {
                pick(self.side(Some(row), i, Half::Both, lang, t), i).into_any_element()
            };
            code = code.child(line);
            let ids = row.threads.iter().chain(facing.filter(|_| self.split).into_iter().flat_map(|j| &rows[j].threads));
            for id in ids {
                if let Some(f) = state.threads.iter().find(|f| f.id == *id && (live(f) || opened.is_some_and(|o| o.id == *id))) {
                    code = code.child(self.finding(f, t, cx));
                }
            }
            for (_, f) in gone.iter().filter(|(at, _)| *at == i || self.split && facing == Some(*at)) {
                code = code.child(self.finding(f, t, cx));
            }
        }
        card.child(code)
    }

    fn reply_bar(&self, t: &Theme, cx: &Context<Self>) -> Div {
        let quote = self.quote().filter(|_| self.quoting);
        let finding = self.answered().map(|f| f.first.clone());
        let hint = match (&finding, &quote) {
            (Some(_), _) => "Reply to this finding…",
            (None, Some(_)) => "Reply about this line…",
            _ => "Reply…",
        };
        let close = self
            .button("review-unquote", t)
            .debug_selector(|| "review-unquote".into())
            .w(px(18.))
            .h(px(18.))
            .justify_center()
            .aria_label("Don't quote the line")
            .child(icon!("x", t.t2).size(px(10.)))
            .on_click(cx.listener(|view, _, _, cx| {
                view.quoting = false;
                cx.notify();
            }));
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .mb(px(7.))
            .pl(px(11.))
            .py(px(1.))
            .border_l_2()
            .border_color(t.tint)
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(t.t2)
            .when_some(quote, |d, (place, line)| {
                // The finding's words say what the line is about.
                let line = div().min_w_0().truncate().font_family(self.mono).text_color(t.t1).child(line);
                d.child(div().flex_none().child(place)).when(finding.is_none(), |d| d.child(line))
            })
            .when_some(finding, |d, first| d.child(div().min_w_0().truncate().text_color(t.t1).child(first)))
            .child(div().flex_1())
            .when_some(self.to.clone(), |d, to| d.child(div().flex_none().debug_selector(|| "review-to".into()).child(format!("To {to}"))))
            .when(self.quoting, |d| d.child(close));
        let avatar = div()
            .absolute()
            .left(px(-40.))
            .top(px(1.))
            .size(px(22.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgb(0x5e6ad2))
            .text_color(gpui::rgb(0xffffff))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(10.))
            .child(self.initial.clone());
        let field = div()
            .text_size(px(16.))
            .line_height(px(23.))
            .on_key_down(cx.listener(Self::key_down))
            .child(self.field(hint.into(), 23., t, cx));
        let bar = div().relative().mt(px(22.)).ml(px(40.)).mb(px(36.)).child(avatar).child(head);
        let Some(to) = self.to.clone() else {
            return bar.child(div().text_size(px(13.)).text_color(t.t3).debug_selector(|| "review-no-agent".into())
                .child("No agent here to reply to: open this checkout's thread to reply."));
        };
        bar.child(self.bind_field(field, cx).id("review-reply").debug_selector(|| "review-reply".into()).role(Role::TextInput).aria_label(format!("Reply to {to}")))
            .when(self.replying, |d| d.child(div().mt(px(6.)).text_size(px(12.5)).text_color(t.t3).child(format!("Sending to {to}…"))))
            .when_some(self.sent.clone(), |d, to| d.child(div().mt(px(6.)).text_size(px(12.5)).text_color(t.t3).debug_selector(|| "review-sent".into()).child(format!("Sent to {to}."))))
            .when_some(self.reply_note.clone(), |d, note| d.child(div().mt(px(6.)).text_size(px(12.5)).text_color(t.t3).debug_selector(|| "review-reply-note".into()).child(note)))
    }
}

impl Field for ReviewView {
    fn input(&self) -> &Input {
        &self.reply
    }
    fn input_mut(&mut self) -> &mut Input {
        &mut self.reply
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.focus
    }
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        self.sent = None;
        cx.notify();
    }
}

impl Render for ReviewView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let page = div()
            .id("review-page")
            .debug_selector(|| "review-page".into())
            .size_full()
            .overflow_y_scroll()
            .px(px(36.))
            .font_family(".SystemUIFont")
            .text_color(t.t1)
            .when(self.menu.is_some(), |p| {
                p.capture_key_down(cx.listener(|view, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        view.menu = None;
                        cx.notify();
                    }
                }))
            });
        let message = |text: String| page_message(text, t);
        let state = match &self.state {
            Some(Ok(state)) => state,
            Some(Err(error)) => return page.child(message(error.clone())),
            None => return page.child(message("Reading the review…".into())),
        };
        let page = page.child(self.path_bar(state, t, cx));
        let Some(stop) = self.stop() else {
            return page.child(message("Nothing to read here yet: no findings, and no reading path (`mallee review path set` writes one).".into()));
        };
        let (heading, why) = title(&stop.why);
        // A finding says itself under its line.
        let page = if self.step >= state.path.len() { page } else { page.child(
            div()
                .mt(px(5.))
                .mb(px(6.))
                .text_size(px(21.))
                .line_height(px(26.))
                .font_weight(FontWeight::SEMIBOLD)
                .debug_selector(|| "review-title".into())
                .child(heading.to_owned()),
        )
        .child(div().mb(px(19.)).text_size(px(14.)).line_height(px(20.)).text_color(t.t2).child(if why.is_empty() {
            format!("{}:{}", stop.file, stop.line)
        } else {
            why.to_owned()
        })) };
        page.when_some(self.write_note.clone(), |d, note| d.child(div().mb(px(10.)).text_size(px(12.5)).text_color(t.fail).child(note)))
        .child(self.card(state, t, cx))
        .child(self.reply_bar(t, cx))
    }
}

impl crate::Shell {
    /// The selected thread's Review view, made for its checkout on first use; `step` goes there.
    pub(crate) fn review_view(&mut self, step: Option<Step>, cx: &mut Context<Self>) -> Option<gpui::Entity<ReviewView>> {
        let root = self.tree.as_ref()?.path.clone();
        // A thread being switched away from (its composer replaced) takes no reply.
        let (to, initial) = self
            .document
            .as_ref()
            .map(|doc| doc.read(cx))
            .filter(|doc| !doc.compose.replaced)
            .map_or_else(|| (None, crate::thread::initial()), |doc| (Some(doc.compose.recipient()), doc.initial.clone()));
        let tabs = self.tabs.get_mut(self.selected.as_ref()?)?;
        let view = match &tabs.review {
            Some((read, view)) if *read == root => view.clone(),
            _ => {
                let view = cx.new(|cx| ReviewView::new(root.clone().into(), cx));
                cx.subscribe(&view, |shell, view, Reply(words): &Reply, cx| {
                    let Some(outcome) = shell.document.as_ref().and_then(|doc| doc.update(cx, |d, cx| d.say(words.clone(), cx))) else {
                        let why = "the agent can't take a message now".to_owned();
                        return view.update(cx, |v, cx| v.delivered(Err(why), cx));
                    };
                    view.update(cx, |v, cx| v.replying(cx));
                    cx.spawn(async move |_, cx| {
                        let outcome = outcome.recv().await.unwrap_or_else(|_| Err("the thread closed".into()));
                        view.update(cx, |v, cx| v.delivered(outcome, cx));
                    })
                    .detach();
                })
                .detach();
                cx.subscribe(&view, |shell, view, _: &Wrote, cx| {
                    shell.reread_panel(cx);
                    // Other threads' tabs on this checkout show the same review.
                    let root = view.read(cx).root.clone();
                    let others: Vec<_> = shell.tabs.values().filter_map(|t| t.review.as_ref()).map(|(_, v)| v.clone()).filter(|v| *v != view && v.read(cx).root == root).collect();
                    for other in others {
                        other.update(cx, |v, cx| v.refresh(cx));
                    }
                })
                .detach();
                cx.subscribe(&view, |shell, _, tab: &Tab, cx| shell.open_tab(tab.clone(), cx)).detach();
                cx.observe(&view, |shell, _, cx| shell.sync_walk(cx)).detach();
                tabs.review = Some((root, view.clone()));
                view
            }
        };
        let asked = tabs.review_asked.take();
        view.update(cx, |v, cx| {
            if let Some(slug) = asked {
                v.show_kept(slug, cx);
            }
            if let Some(step) = step {
                v.show(step, cx);
            }
            if v.to != to || v.initial != initial {
                (v.to, v.initial) = (to, initial);
                cx.notify();
            }
        });
        Some(view)
    }

    /// The Review tab shown, at `step` when one is given.
    pub(crate) fn open_review(&mut self, step: Option<Step>, cx: &mut Context<Self>) {
        self.open_tab(Tab::Review, cx);
        self.review_view(step, cx);
        self.sync_walk(cx);
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl crate::Shell {
    /// `MALLEE_DESKTOP_OPEN=review`: opens the Review tab, walks to the third stop, quotes its line and drafts a
    /// reply, then saves `MALLEE_DESKTOP_SHOT`. With `MALLEE_DESKTOP_FRAMES=<dir>` it saves a frame every 100 ms
    /// while it steps, splits, goes back from the panel's path, and types and sends the reply.
    pub(crate) fn proof_review(&mut self, cx: &mut Context<Self>) -> bool {
        if std::env::var("MALLEE_DESKTOP_OPEN").as_deref() != Ok("review") {
            return false;
        }
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        let shot = std::env::var_os("MALLEE_DESKTOP_SHOT").unwrap();
        let frames = std::env::var_os("MALLEE_DESKTOP_FRAMES").map(PathBuf::from);
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(std::time::Duration::from_millis(ms));
            wait(1500).await;
            let Ok(Some(view)) = this.update(cx, |s, cx| {
                s.open_review(None, cx);
                s.review_view(None, cx)
            }) else {
                eprintln!("No checkout to review");
                return cx.update(|cx| cx.quit());
            };
            while !cx.update(|cx| view.read(cx).loaded()) {
                wait(50).await;
            }
            wait(500).await;
            let window = cx.update(|cx| cx.windows()[0]);
            let mut n = 0;
            // `count` frames 100 ms apart (or just the wait, with no frames asked for), so reads land between them.
            macro_rules! frames {
                ($count:expr) => {
                    for _ in 0..$count {
                        if let Some(dir) = &frames {
                            window
                                .update(cx, |_, w, cx| {
                                    w.draw(cx).clear(cx);
                                    w.render_to_image().expect("render").save(dir.join(format!("frame-{n:04}.png"))).expect("save");
                                })
                                .ok();
                            n += 1;
                        }
                        wait(100).await;
                    }
                };
            }
            let act = |cx: &mut gpui::AsyncApp, f: &dyn Fn(&mut ReviewView, &mut Window, &mut Context<ReviewView>)| {
                window.update(cx, |_, w, cx| view.update(cx, |v, cx| f(v, w, cx))).ok();
            };
            frames!(6);
            for step in [1, 2] {
                act(cx, &|v, _, cx| v.go(step, cx));
                wait(300).await;
                frames!(6);
            }
            if frames.is_some() {
                act(cx, &|v, _, cx| {
                    v.split = true;
                    cx.notify();
                });
                frames!(8);
                act(cx, &|v, _, cx| {
                    v.split = false;
                    cx.notify();
                });
                // Back to the first stop from the panel's path, and on to the third again.
                this.update(cx, |s, cx| s.open_review(Some(Step::Stop(0)), cx)).ok();
                frames!(6);
                this.update(cx, |s, cx| s.open_review(Some(Step::Stop(2)), cx)).ok();
                frames!(4);
            }
            act(cx, &|v, w, cx| {
                v.line = v.quoted();
                w.focus(&v.focus, cx);
                cx.notify();
            });
            frames!(3);
            let text = "Compare the plan ID too. Add a test that switches between two plans at revision 4.";
            for c in text.chars() {
                // ponytail: a few bytes leaked per key, once, in a proof run.
                let key: &'static str = if c == ' ' { "space" } else { c.to_string().leak() };
                if let Ok(stroke) = gpui::Keystroke::parse(key) {
                    window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke, cx)).ok();
                }
                frames!(1);
            }
            if frames.is_some() {
                frames!(5);
                window.update(cx, |_, w, cx| w.dispatch_keystroke(gpui::Keystroke::parse("enter").unwrap(), cx)).ok();
                frames!(30);
            }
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

fn page_message(text: String, t: &Theme) -> Div {
    div().pt(px(36.)).text_center().text_color(t.t3).child(text)
}

#[cfg(test)]
pub(crate) mod tests;
