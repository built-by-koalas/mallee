//! Documents in one conversation. Host windows and the live agent list have their own keys.
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

use mallee::web::terminal::Shared;
use mallee::job::{Job, Status};
use mallee::sub::State;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::{App, Hit, Overlay, review, view};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tab {
    Thread,
    File(String),
    // Two reviews can show different changes to the same path.
    Diff { path: String, slug: String },
    Note { title: String, slug: String, mine: bool },
    Design(String),
    Terminal(u32),
    Job(String),
    Preview(String),
}

pub(super) struct Strip {
    pub(super) open: Vec<Tab>,
    pub(super) active: usize,
    // job tabs closed: the jobs still run, shown again from the popup
    pub(super) hidden: HashSet<String>,
    // a terminal or job tab beside the thread
    pub(super) split: Option<Tab>,
    // which thread's tabs, to name its shells by
    pub(super) id: u64,
    // shells a mallee before this one started, by their number
    pub(super) shells: HashMap<u32, String>,
    pub(super) shared: HashMap<u32, Shared>,
}

#[derive(Default)]
struct Saved {
    strip: Strip,
    review: Option<review::Review>,
    parked: Option<review::Review>,
    on_agent: bool,
}

impl Default for Strip {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self { open: vec![Tab::Thread], active: 0, hidden: HashSet::new(), split: None, shells: HashMap::new(), shared: HashMap::new(), id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }
    }
}

impl Strip {
    pub(super) fn open(&mut self, tab: Tab) -> usize {
        if let Some(i) = self.open.iter().position(|t| *t == tab) { return i; }
        self.open.push(tab);
        self.open.len() - 1
    }

    pub(super) fn close(&mut self, i: usize) {
        if i == 0 || i >= self.open.len() { return; }
        let tab = self.open.remove(i);
        if self.split.as_ref() == Some(&tab) { self.split = None; }
        if let Tab::Job(id) = tab { self.hidden.insert(id); }
        if i <= self.active { self.active -= 1; }
    }

    /// The active tab now shows `tab`: where it is open already, that one, the active one closed into it.
    fn retarget(&mut self, tab: Tab) {
        match self.open.iter().position(|t| *t == tab) {
            Some(j) if j == self.active => {}
            Some(j) => {
                self.open.remove(self.active);
                self.active = if j > self.active { j - 1 } else { j };
            }
            None => self.open[self.active] = tab,
        }
    }

    fn step(&self, by: isize) -> usize {
        (self.active as isize + by).rem_euclid(self.open.len() as isize) as usize
    }
}

#[derive(Default, PartialEq, Eq, Hash)]
enum Thread {
    #[default]
    New,
    Pane(String),
    Conversation(String),
}

#[derive(Default)]
pub struct Tabs {
    thread: Thread,
    pub(super) strip: Strip,
    others: HashMap<Thread, Saved>,
    hover: Option<usize>,
    body: Option<Rect>,
    pub(super) jobs: Vec<Job>,
    pub(super) ports: HashMap<String, u16>,
    designs: Vec<String>,
    pub(super) available: Option<Vec<Shared>>,
    /// ⌃Q ⏎'s list of every tab, and the row picked in it
    list: Option<usize>,
    /// where the tab line was drawn, for the list under its end
    pub(super) line: Cell<Rect>,
    pub(super) term: crate::terminals::Screen,
    pub(super) typing: Option<crate::terminals::Typing>,
    // shell sessions this mallee started, ended as it quits
    pub(super) shells: Vec<String>,
    // the tmux server they run on
    pub(super) server: String,
}

// Reserve the two counters before fitting neighbours. The pinned title yields to the active name.
#[derive(Debug, PartialEq)]
struct Layout {
    pin: usize,
    visible: Range<usize>,
    room: usize,
}

fn counter(n: usize) -> usize {
    if n == 0 { 0 } else { n.to_string().len() + 1 + GAP }
}

fn layout(width: usize, widths: &[usize], active: usize) -> Layout {
    let n = widths.len();
    let free = width.saturating_sub(2); // +
    if widths.iter().sum::<usize>() <= free || n == 1 {
        return Layout { pin: widths[0].min(free), visible: 1..n, room: free };
    }
    let mut visible = active.max(1)..active + 1;
    let mut used = if active == 0 { 0 } else { widths[active] };
    let available = |r: &Range<usize>| free.saturating_sub(counter(r.start - 1) + counter(n - r.end));
    let space = available(&visible);
    let pin = widths[0].min(if active == 0 { space } else { (space / 2).max(space.saturating_sub(used)) });
    while visible.start > 1 && pin + used + widths[visible.start - 1] <= available(&(visible.start - 1..visible.end)) {
        visible.start -= 1;
        used += widths[visible.start];
    }
    while visible.end < n && pin + used + widths[visible.end] <= available(&(visible.start..visible.end + 1)) {
        used += widths[visible.end];
        visible.end += 1;
    }
    Layout { pin, room: available(&visible) - pin, visible }
}

/// A job's state, as an agent's is marked: live, ended well, failed.
pub(super) fn job_dot(status: &Status) -> Span<'static> {
    match status {
        Status::Running | Status::Ready => Span::styled("●", view::home_key()),
        Status::Exited(0) => Span::raw("✓").green(),
        Status::Exited(_) | Status::Signal(_) => Span::raw("✕").red(),
    }
}

fn job_status(status: &Status) -> Span<'static> {
    let dot = job_dot(status);
    if dot.content == "✕" { Span::styled(format!("✕ {}", status.label()), dot.style) } else { dot }
}

/// Blank cells between two tabs.
const GAP: usize = 3;

const DIM: Style = Style::new().fg(Color::Indexed(246));

#[derive(Default)]
pub(super) struct Label {
    prefix: Vec<Span<'static>>,
    name: String,
    detail: Option<String>,
}

impl Label {
    /// Its words and the gap after them, the same after every tab; × has room of its own on the tab in front.
    fn width(&self, close: bool) -> usize {
        self.marks().iter().map(Span::width).sum::<usize>()
            + Span::raw(&self.name).width().min(32)
            + self.detail.as_ref().map_or(0, |s| Span::raw(s).width())
            + GAP + if close { 2 } else { 0 }
    }

    /// The marks before its name, a space after each; a drawn logo's state stands right beside it.
    fn marks(&self) -> Vec<Span<'static>> {
        let last = self.prefix.len().saturating_sub(1);
        self.prefix.iter().enumerate().flat_map(|(i, mark)| {
            let beside = i < last && mark.width() == 2;
            [Some(mark.clone()), (!beside).then(|| Span::raw(view::CLEAR))].into_iter().flatten()
        }).collect()
    }

    fn line(self, mut room: usize, active: bool) -> Line<'static> {
        let mut parts = vec![];
        for mark in self.marks() {
            if mark.width() >= room { break; }
            room -= mark.width();
            parts.push(mark);
        }
        let detail = self.detail.map(|s| Span::styled(s, DIM))
            .filter(|s| s.width() + Span::raw(&self.name).width().min(32) <= room);
        let name = view::cut(&self.name, room - detail.as_ref().map_or(0, Span::width));
        parts.push(Span::styled(name, if active { view::HOME_TEXT.bold() } else { DIM }));
        parts.extend(detail);
        Line::from(parts)
    }
}

impl Tabs {
    pub(super) fn update_jobs(&mut self, jobs: Vec<Job>) {
        // a live job's port: the last local address it printed; a job that ended has none
        self.ports.retain(|id, _| jobs.iter().any(|j| j.run.id == *id && j.status.live()));
        for j in jobs.iter().filter(|j| j.status.live()) {
            if let Ok(text) = mallee::jobs::preview(j) && let Some(p) = mallee::jobs::port_in(&text) {
                self.ports.insert(j.run.id.clone(), p);
            }
        }
        self.jobs = jobs;
    }

    pub(super) fn has_thread(&self) -> bool {
        self.thread != Thread::New
    }

    pub(super) fn read_designs(&mut self, common: &Path) {
        let dir = common.join("mallee-designs");
        // opening the designs makes their folder: only where there is one
        self.designs = if !dir.is_dir() { vec![] } else {
            mallee::design::Designs::open(&dir).and_then(|d| d.list()).unwrap_or_default().into_iter().map(|d| d.slug).collect()
        };
    }

    fn label(&self, tab: &Tab, title: &str, agent: &str, state: Option<Span<'static>>, top_row: bool) -> Label {
        let icon = |s| vec![Span::styled(s, DIM)];
        let file = |s: &str| mallee::tab::file_word(Path::new(s));
        match tab {
            Tab::Thread => Label {
                prefix: std::iter::once(view::agent_mark(agent)).chain(state).collect(),
                name: if top_row { "Thread".into() } else { title.into() },
                detail: (!top_row).then(|| format!(" · {agent}")),
            },
            Tab::File(path) => Label { prefix: icon("≡"), name: file(path), ..Default::default() },
            Tab::Diff { path, slug } => Label {
                prefix: icon("±"), name: file(path),
                detail: Some(if slug == review::UNCOMMITTED { " · uncommitted" } else { " · diff" }.into()),
            },
            Tab::Note { title, .. } => Label { prefix: icon("▤"), name: title.clone(), ..Default::default() },
            Tab::Design(name) => Label { prefix: icon("⧉"), name: name.clone(), ..Default::default() },
            Tab::Terminal(n) => Label { prefix: icon("$"), name: self.strip.shell_name(*n), ..Default::default() },
            Tab::Preview(url) => Label {
                prefix: icon("↗"),
                name: url.split_once("://").map_or(url.as_str(), |(_, s)| s).trim_end_matches('/').to_owned(),
                ..Default::default()
            },
            Tab::Job(id) => {
                let Some(job) = self.jobs.iter().find(|j| j.run.id == *id) else {
                    return Label { name: "Job removed".into(), ..Default::default() };
                };
                let mut prefix = vec![];
                if let Some((owner, _)) = job.run.owner.split_once(' ')
                    && crate::agents::AGENTS.contains(&owner) {
                    prefix.push(view::agent_mark(owner));
                }
                prefix.push(job_status(&job.status));
                let detail = self.ports.get(id).map(|port| format!(" :{port}"));
                Label { prefix, name: job.run.name.clone(), detail }
            }
        }
    }
}

impl App {
    /// Whether a shell runs here of the thread left in this pane. Where its conversation isn't known, of any left.
    pub(super) fn left_shell(&self, pane: &str) -> bool {
        let panes = mallee::mux::all_panes();
        let id = panes.iter().find(|p| p.id == pane).map_or("", |p| p.conversation());
        self.tabs.others.iter().any(|(thread, saved)| {
            let its = match thread {
                Thread::Pane(p) => p == pane,
                Thread::Conversation(c) => id.is_empty() || c == id,
                Thread::New => false,
            };
            its && saved.strip.open.iter().any(|t| matches!(t, Tab::Terminal(n) if crate::terminals::mine(&self.shell_of(&saved.strip, *n))))
        })
    }

    pub(super) fn follow_thread_tabs(&mut self) {
        let thread = if let Some(c) = &self.session.conv {
            Thread::Conversation(c.id.clone())
        } else if let pane = self.session.pane() && !pane.is_empty() {
            Thread::Pane(pane)
        } else { Thread::New };
        if thread == self.tabs.thread { return; }
        // a page stays, with what is beside it and what has the keys: only the thread behind them changes
        let front = self.page.take().map(|page| {
            let review = if self.right.is_some() && self.split_review() { self.review.take() } else { None };
            (page, review, self.right.take(), self.on_agent, self.left_at.clone())
        });
        self.change_thread_tabs(thread);
        let row = &self.tabs.strip;
        if let Thread::Conversation(id) = &self.tabs.thread
            && row.open.len() == 1 && row.split.is_none() && row.hidden.is_empty() && self.review.is_none()
        {
            let id = id.clone();
            self.tabs_again(&id);
        }
        if let Some((page, review, right, on_agent, left_at)) = front {
            if review.is_some() || self.split_review() {
                self.put_away_review();
                self.tabs.strip.active = 0;
            }
            if review.is_some() { self.review = review; }
            (self.page, self.right, self.on_agent, self.left_at, self.tabs.typing) = (Some(page), right, on_agent, left_at, None);
        }
    }

    fn change_thread_tabs(&mut self, thread: Thread) {
        let old = std::mem::replace(&mut self.tabs.thread, thread);
        // a pane left before its first transcript: its tabs, kept under the pane, are this conversation's
        let next = self.tabs.others.remove(&self.tabs.thread).or_else(|| match &self.tabs.thread {
            Thread::Conversation(_) => self.tabs.others.remove(&Thread::Pane(self.session.pane())),
            _ => None,
        });
        // The first transcript names the pane we were already looking at.
        if next.is_none() && (matches!(&old, Thread::Pane(p) if *p == self.session.pane())
            // started from the home: retarget clears `sent`, the words wait in `first` or `pending`
            || old == Thread::New && (self.session.sent.is_some() || self.session.first.is_some() || self.session.pending.is_some())) { return; }
        let mut next = next.unwrap_or_default();
        std::mem::swap(&mut self.tabs.strip, &mut next.strip);
        std::mem::swap(&mut self.review, &mut next.review);
        std::mem::swap(&mut self.parked, &mut next.parked);
        std::mem::swap(&mut self.on_agent, &mut next.on_agent);
        // a new thread's tabs are its own: the next new thread starts without them
        if old != Thread::New && (next.strip.open.len() > 1 || !next.strip.hidden.is_empty() || next.review.is_some() || next.parked.is_some()) {
            self.tabs.others.insert(old, next);
        }
        self.tabs.hover = None;
        self.review_slide = None;
    }

    /// The review beside the thread (⌃R) has no tab of its own. A file or diff tab follows the file its
    /// review shows, in place: moving through the tree never adds a tab (Enter does, `review_entered`).
    pub(super) fn sync_review_tab(&mut self) {
        // (on_agent is the page's then, not the thread's)
        if self.page.is_some() { return; }
        let Some(r) = &self.review else { return };
        let row = &mut self.tabs.strip;
        match row.open[row.active] {
            Tab::Thread => return,
            Tab::File(_) | Tab::Diff { .. } => {}
            // ⌃R over a note or a terminal: the review beside the thread, as it opens there
            _ => return row.active = 0,
        }
        let gone = shown_only(&r.slug);
        let showing = if r.home || gone { None } else { review_tab(r) };
        // what an agent showed has no tab: beside the thread, as it opens there
        if gone { return row.active = 0; }
        // the keys to the agent (⌃H, backspace, ⌃⌥H, fix, attach): the thread, never half of one
        // (asked every turn: with a comment half written it stays, and need not say why)
        if self.on_agent { return if !self.writing_review() { self.select_tab(0) }; }
        self.review_slide = None;
        if let Some(tab) = showing { row.retarget(tab); }
    }

    /// Enter on a file in the review's tree (it went from the files to the diff): that file in a tab.
    pub(super) fn review_entered(&mut self) {
        // In the right sidebar's Review section the review stays there, beside the thread.
        if self.right.is_some() { return; }
        let Some(r) = self.review.as_ref().filter(|r| r.side == review::Side::Diff && !r.home) else { return };
        let Some(tab) = review_tab(r) else { return };
        if self.tabs.strip.open[self.tabs.strip.active] != tab { self.show_tab(tab); }
    }

    pub(super) fn split_review(&self) -> bool {
        self.review.is_some() && self.tabs.strip.active == 0
    }

    pub(super) fn only_thread(&self) -> bool {
        self.tabs.strip.open.len() == 1
    }

    /// What an agent showed (`show_review` without the keys) is beside the thread, never behind a tab.
    pub(super) fn beside_thread(&mut self) {
        self.tabs.strip.active = 0;
    }

    pub(super) fn put_away_review(&mut self) {
        if let Some(r) = self.review.take() {
            // a comment half written is in no file yet: it is never what gives way
            let written = self.parked.as_ref().is_some_and(|p| p.writing.is_some());
            if r.writing.is_some() || !written && parks_over(self.parked.as_ref().map(|p| p.slug.as_str()), &r.slug, self.tabs.strip.active != 0) {
                self.parked = Some(r);
            }
            self.on_agent = false;
            self.review_slide = None;
            self.reviews_rebase = true;
        }
    }

    pub(super) fn writing_review(&self) -> bool {
        self.review.as_ref().is_some_and(|r| r.writing.is_some())
    }

    /// Whether a comment half written in a review keeps things as they are; the note says so.
    pub(super) fn mid_comment(&mut self) -> bool {
        let writing = self.writing_review();
        if writing { self.session.note = "Finish or cancel your comment in the review first".into(); }
        writing
    }

    pub(super) fn show_tab(&mut self, tab: Tab) {
        if self.mid_comment() || !self.leave_page() { return; }
        if self.uses_frame() && matches!(tab, Tab::Job(_) | Tab::Preview(_)) {
            return self.show_frame_job(tab);
        }
        let tab = match tab {
            Tab::File(path) => Tab::File(mallee::tab::normalize(Path::new(&path)).to_string_lossy().into_owned()),
            tab => tab,
        };
        let i = self.tabs.strip.open(tab);
        self.select_tab(i);
    }

    pub(super) fn select_tab(&mut self, i: usize) {
        let Some(tab) = self.tabs.strip.open.get(i).cloned() else { return };
        if self.mid_comment() || !self.leave_page() { return; }
        self.left_at = None;
        self.tabs.hover = None;
        self.put_away_review();
        self.tabs.strip.active = i;
        match tab {
            Tab::File(path) => {
                if let Some(r) = self.parked.take_if(|r| r.browse && r.shown_path == path) {
                    self.show_review(r, true);
                } else {
                    self.open_link(view::Link::File(path, 1));
                    if self.review.is_none() { self.tabs.strip.active = 0; }
                }
            }
            Tab::Diff { path, slug } => {
                let mut r = self.parked.take_if(|r| !r.browse && r.slug == slug)
                    .unwrap_or_else(|| review::Review::kept(self.checkout().to_path_buf(), &slug));
                r.tab_file(path);
                self.show_review(r, true);
            }
            Tab::Terminal(n) => if let Err(e) = self.ensure_shell(n) { self.session.note = e; },
            _ => {}
        }
        self.session.dirty = true;
    }

    pub(super) fn close_tab(&mut self, i: usize) {
        let active = self.tabs.strip.active;
        if i == 0 || i == active && (self.mid_comment() || !self.leave_page()) { return; }
        if let Some(&Tab::Terminal(n)) = self.tabs.strip.open.get(i) { self.close_shell(n); }
        // the closed tab's review put away as a tab's, before the one left of it is shown
        if i == active { self.put_away_review(); }
        self.tabs.strip.close(i);
        self.tabs.hover = None;
        if i == active { self.select_tab(self.tabs.strip.active); }
    }

    pub(super) fn document_key(&mut self, c: char) {
        // a page's tab is the last, and in front: X closes it, not one behind it, and n and p go on from it
        if self.page.is_some() && matches!(c, 'X' | 'n' | 'p') {
            if self.overlay != Overlay::None { return; }
            let to = if c == 'n' { 0 } else { self.tabs.strip.open.len() - 1 };
            if c == 'X' { self.leave_page(); } else { self.select_tab(to); }
            return;
        }
        if self.overlay != Overlay::None || self.dash || self.mid_comment() || !self.leave_page() { return; }
        self.sync_review_tab();
        match c {
            'X' => self.close_tab(self.tabs.strip.active),
            'p' | 'n' => self.select_tab(self.tabs.strip.step(if c == 'n' { 1 } else { -1 })),
            'g' => {
                self.left_at = None;
                self.put_away_review();
                let r = self.unpark(true);
                self.show_review(r, true);
            }
            _ => {}
        }
    }

    pub(super) fn document_input(&mut self, key: KeyEvent) -> bool {
        if self.overlay != Overlay::None || self.review.is_some() || self.tabs.strip.active == 0 { return false; }
        if self.terminal_input(key) { return true; }
        match (key.code, key.modifiers) {
            (KeyCode::Esc | KeyCode::Char('q'), _) => self.select_tab(0),
            (KeyCode::Char('k'), KeyModifiers::CONTROL) => self.open_palette(),
            (_, m) if chord(m) => return false,
            _ => {}
        }
        true
    }

    pub(super) fn document_hover(&mut self, m: MouseEvent) {
        self.tabs.hover = self.hits.borrow().iter().rev().find_map(|(r, hit)| match hit {
            Hit::Document(i) if r.contains((m.column, m.row).into()) => Some(*i),
            _ => None,
        });
    }

    pub(super) fn document_click(&mut self, m: MouseEvent, hit: Option<Hit>) -> bool {
        if m.kind != MouseEventKind::Down(MouseButton::Left) || self.overlay != Overlay::None { return false; }
        // a click off the list of tabs only puts it away
        if self.tabs.list.take().is_some() && !matches!(hit, Some(Hit::Document(_))) {
            self.session.dirty = true;
            return true;
        }
        match hit {
            Some(Hit::Document(i)) if i == self.tabs.strip.active && !self.split_review() && self.page.is_none() => return true,
            Some(Hit::Document(i)) => self.select_tab(i),
            Some(Hit::CloseDocument(i)) if i == self.tabs.strip.open.len() => { self.leave_page(); }
            Some(Hit::CloseDocument(i)) => self.close_tab(i),
            Some(Hit::Palette) => self.open_palette(),
            Some(Hit::Term(act)) => self.term_act(act),
            _ => return false,
        }
        true
    }

    /// ⌃Q ⏎: every tab of this thread in a list, the active one picked.
    pub(super) fn tabs_listed(&self) -> bool {
        self.tabs.list.is_some()
    }

    pub(super) fn open_tab_list(&mut self) {
        if self.overlay != Overlay::None || self.dash || self.mid_comment() { return; }
        self.read_shared();
        if let Some(tabs) = self.tabs.available.clone() {
            // A shell may have exited in the browser. Its number can already belong to another shell.
            for i in (1..self.tabs.strip.open.len()).rev() {
                if let Tab::Terminal(n) = self.tabs.strip.open[i]
                    && let Some(old) = self.tabs.strip.shared.get(&n)
                    && !tabs.iter().any(|t| t.id == old.id)
                {
                    if self.tabs.strip.active == i { self.tabs.strip.active = 0; }
                    self.close_shell(n);
                    self.tabs.strip.close(i);
                }
            }
            for tab in tabs { self.tabs.strip.shared_tab(tab); }
        }
        if self.only_thread() && self.tabs.available.is_none() { return; }
        self.tabs.list = Some(self.tabs.strip.active);
    }

    /// The list's keys: ↑ ↓ pick, ⏎ goes to the tab, x closes it; any other key puts the list away.
    pub(super) fn tab_list_key(&mut self, key: KeyEvent) {
        let Some(pick) = self.tabs.list.take() else { return };
        let n = self.tabs.strip.open.len();
        match key.code {
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => self.tabs.list = Some((pick + 1) % n),
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => self.tabs.list = Some((pick + n - 1) % n),
            KeyCode::Char('s') if self.tabs.available.is_some() => self.open_shared(None),
            KeyCode::Enter => {
                let shared = matches!(self.tabs.strip.open[pick], Tab::Terminal(n) if self.tabs.strip.shared.contains_key(&n));
                if pick != self.tabs.strip.active || self.page.is_some() { self.select_tab(pick); }
                if shared && self.tabs.strip.active == pick { self.term_act(crate::terminals::Act::Attach); }
            }
            KeyCode::Char('x') => {
                self.close_tab(pick);
                self.tabs.list = Some(pick.min(self.tabs.strip.open.len() - 1));
            }
            _ => {}
        }
        self.session.dirty = true;
    }

    /// ⌃Q ⏎'s list under the tab line's end: each tab, what kind it is, and the keys.
    pub(super) fn tab_list(&self, frame: &mut Frame) {
        let Some(pick) = self.tabs.list else { return };
        let line = self.tabs.line.get();
        let row = &self.tabs.strip;
        let mut rows: Vec<(Vec<Span<'static>>, Span<'static>, Vec<Span<'static>>)> = self.labels().into_iter().zip(&row.open).enumerate().map(|(i, (l, tab))| {
            let mut left = vec![];
            let mut right = vec![Span::styled(kind(tab), DIM)];
            match tab {
                Tab::Thread => left = l.marks(),
                Tab::Job(_) => right.extend(l.prefix.last().cloned().map(|state| [Span::raw(" "), state]).into_iter().flatten()),
                _ => {}
            }
            let name = if matches!(tab, Tab::Job(_)) { format!("{}{}", l.name, l.detail.unwrap_or_default()) } else { l.name };
            (left, Span::styled(name, if i == row.active { view::HOME_TEXT.bold() } else { view::HOME_TEXT }), right)
        }).collect();
        let width = |spans: &[Span]| spans.iter().map(Span::width).sum::<usize>();
        // every name in one column: the thread's marks keep their room in the rows without any
        let marks = rows.iter().map(|(l, _, _)| width(l)).max().unwrap_or(0);
        for (left, _, _) in &mut rows { left.push(Span::raw(" ".repeat(marks - width(left)))); }
        let kinds = rows.iter().map(|(_, _, r)| width(r)).max().unwrap_or(0);
        let names = rows.iter().map(|(l, name, _)| width(l) + name.width()).max().unwrap_or(0);
        let area = frame.area();
        // as wide as its longest name, up to a long title's worth: a longer one is cut
        let w = ((names + kinds + 7) as u16).clamp(if self.tabs.available.is_some() { 40 } else { 30 }, 46).min(line.width.saturating_sub(1));
        let room = area.height.saturating_sub(crate::grid::RULE + 3);
        let shown = (rows.len() as u16).min(room.saturating_sub(4)) as usize;
        if w < 16 || shown == 0 { return; }
        let rect = Rect::new(line.right().saturating_sub(w + 1), crate::grid::RULE + 1, w, shown as u16 + 4);
        frame.render_widget(ratatui::widgets::Clear, rect);
        frame.buffer_mut().set_style(rect, Style::new().bg(view::MENU_BG));
        frame.render_widget(ratatui::widgets::Block::bordered().border_type(ratatui::widgets::BorderType::Rounded).border_style(DIM), rect);
        let inner = rect.width - 4;
        let x = rect.x + 2;
        let keys = format!("{}/{} step", self.keys.shown("prefix n"), self.keys.panes.shown('p'));
        view::put(frame, x, rect.y + 1, inner, Line::from(vec![Span::styled(format!("{} tab{}   ", rows.len(), if rows.len() == 1 { "" } else { "s" }), DIM.bold()), Span::styled(keys, DIM)]));
        let start = (pick + 1).saturating_sub(shown);
        for (i, (mut left, name, right)) in rows.into_iter().enumerate().skip(start).take(shown) {
            let y = rect.y + 2 + (i - start) as u16;
            let kind_w = width(&right) as u16;
            let room = (inner as usize).saturating_sub(kind_w as usize + 1 + width(&left));
            left.push(Span::styled(view::cut(&name.content, room), name.style));
            if i == pick { frame.buffer_mut().set_style(Rect::new(rect.x + 1, y, rect.width - 2, 1), Style::new().bg(view::HOME_SELECTED)); }
            view::put(frame, x, y, inner.saturating_sub(kind_w + 1), Line::from(left));
            view::put(frame, x + inner - kind_w.min(inner), y, kind_w.min(inner), Line::from(right));
            self.hits.borrow_mut().push((Rect::new(rect.x + 1, y, rect.width - 2, 1), Hit::Document(i)));
        }
        let shared = matches!(row.open.get(pick), Some(Tab::Terminal(n)) if row.shared.contains_key(n));
        let mut footer = vec![Span::styled("Enter", view::home_key()), Span::styled(" go   ", DIM), Span::styled("x", view::home_key()), Span::styled(if shared { " detach" } else { " close tab" }, DIM)];
        if self.tabs.available.is_some() { footer.extend([Span::styled("   s", view::home_key()), Span::styled(" shared", DIM)]); }
        view::put(frame, x, rect.bottom() - 2, inner, Line::from(footer));
    }

    pub(super) fn tab_choices(&self, rows: &mut Vec<crate::Go>, fits: impl Fn(&str) -> bool) {
        let mut add = |label: String, tab| {
            if fits(&label) { rows.push(crate::Go::Document(label, tab)); }
        };
        for name in &self.tabs.designs {
            add(format!("Design · {name}"), Tab::Design(name.clone()));
        }
        let n = (1..).find(|i| !self.tabs.strip.open.contains(&Tab::Terminal(*i))).unwrap();
        add(format!("New terminal tab · {}", mallee::tab::shell_word(n)), Tab::Terminal(n));
        for j in self.tabs.jobs.iter().filter(|j| j.status.live() && Path::new(&j.run.wt) == self.checkout()) {
            add(format!("Job · {}  {}", j.run.name, j.status.label()), Tab::Job(j.run.id.clone()));
            if let Some(p) = self.tabs.ports.get(&j.run.id) {
                add(format!("Preview · localhost:{p}"), Tab::Preview(format!("http://localhost:{p}")));
            }
        }
        if let Some(shared) = &self.tabs.available {
            for tab in shared {
                let label = format!("Shared terminal {} · {}", tab.n, tab.title);
                if fits(&label) { rows.push(crate::Go::Shared(label, Some(tab.clone()))); }
            }
            let label = "New shared terminal";
            if fits(label) { rows.push(crate::Go::Shared(label.into(), None)); }
        }
    }

    pub(super) fn file_choices(&self, rows: &mut Vec<crate::Go>, fits: impl Fn(&str) -> bool) {
        let files = self.files.lock().unwrap();
        for path in files.iter().filter(|p| fits(p)).take(20) {
            let row = crate::Go::File(path.clone());
            if path == self.input.text.trim() { rows.insert(0, row); } else { rows.push(row); }
        }
    }

    /// How the thread in hand stands, on its tab and its row in the sidebar; None before anything is said.
    pub(super) fn thread_state(&self) -> Option<State> {
        let (s, sub) = (&self.session, self.current_sub().map(|s| s.state));
        if s.state.asks.is_some() || s.state.sign_in || s.hook == "asks" && !s.working() || sub == Some("asks") {
            Some(State::Waiting)
        } else if s.failed.is_some() || s.hook == "failed" || s.disconnected() && s.starting.is_none() || sub == Some("ended") {
            Some(State::Failed)
        } else if s.working() || s.starting.is_some() || sub == Some("working") {
            Some(State::Working)
        } else if s.done.is_some() || sub == Some("done") || s.live.values().rev()
            .find(|t| matches!(t.kind.as_str(), "said" | "asked")).is_some_and(|t| t.kind == "said") {
            Some(State::Done)
        } else { None }
    }

    fn top_row_shown(&self) -> bool {
        self.host_socket.is_some() && self.layout.tabs != crate::tui::Bar::Hidden
    }

    pub(super) fn labels(&self) -> Vec<Label> {
        let title = &self.active_title().unwrap_or_else(|| String::from(if self.is_koala() { "koala" } else { "New thread" }));
        let state = self.thread_state().map(crate::sidebar::state_mark);
        let top_row = self.top_row_shown();
        let mut labels: Vec<_> = self.tabs.strip.open.iter().map(|t| self.tabs.label(t, title, &self.session.agent, state.clone(), top_row)).collect();
        // a sub's chat: whose sub it is where both names fit (as the title row had it), and the machine
        // it runs on when not this one
        if let Some(t) = self.current_sub() {
            let parent = &self.session.tabs[0].name;
            if self.cols as usize >= Span::raw(parent).width() + Span::raw(&t.name).width() + 32 {
                labels[0].prefix.push(Span::styled(format!("{parent} ›"), DIM));
            }
            if t.place.starts_with('@') {
                labels[0].detail = Some(format!(" {}{}", t.place, labels[0].detail.take().unwrap_or_default()));
            }
        }
        // a page's, after them all: only drawn, never one of the thread's
        if let Some((kind, page)) = &self.page {
            let (sign, name) = kind.tab();
            let prefix = if sign.is_empty() { vec![] } else { vec![Span::styled(sign, DIM)] };
            labels.push(Label { prefix, name: page.title().unwrap_or_else(|| name.into()), detail: None });
        }
        labels
    }

    /// The tab in front, by its place among the labels: a page's while one is shown.
    fn front(&self) -> usize { if self.page.is_some() { self.tabs.strip.open.len() } else { self.tabs.strip.active } }

    /// Whether tab `i` is on screen: the active one, or the terminal beside the thread.
    fn in_front(&self, i: usize) -> bool {
        let row = &self.tabs.strip;
        i == self.front() || self.page.is_none() && self.split_terminal() && self.split_tab() == row.open.get(i)
    }

    /// The tabs from `x`; where they end, for what the title row says after them.
    pub(super) fn tab_line(&self, frame: &mut Frame, x: u16, width: u16, labels: Vec<Label>) -> u16 {
        let width = self.checkout_label(frame, x, width);
        self.tabs.line.set(Rect::new(x, 0, width, 1));
        let front = self.front();
        let widths: Vec<_> = labels.iter().enumerate().map(|(i, l)| l.width(self.in_front(i) && i > 0)).collect();
        let plan = layout(width as usize, &widths, front);
        let end = x + width;
        let mut at = x;
        let button = |frame: &mut Frame, at: &mut u16, text: String, hit: Hit| {
            let text = Span::styled(text, DIM);
            let area = Rect::new(*at, 0, (text.width() as u16).min(end - *at), 1);
            frame.render_widget(text, area);
            self.hits.borrow_mut().push((area, hit));
            *at += area.width;
        };
        for (i, label) in labels.into_iter().enumerate() {
            if i == 1 && plan.visible.start > 1 {
                button(frame, &mut at, format!("‹{}{:GAP$}", plan.visible.start - 1, ""), Hit::Document(plan.visible.start - 1));
            }
            if i != 0 && !plan.visible.contains(&i) { continue; }
            let w = if i == 0 { plan.pin } else { widths[i].min(plan.room) };
            let active = self.in_front(i);
            let w = (w as u16).min(end - at);
            // the gap is not the tab's, but the hovered one's × stands in it
            let area = Rect::new(at, 0, w.saturating_sub(GAP as u16), 1);
            let mark = if active && i > 0 { 2 } else { 0 };
            let line = label.line(area.width.saturating_sub(mark) as usize, active);
            // a detail left out takes its room with it: the next tab stands as near as any
            let room = area.width.saturating_sub(mark).min(line.width() as u16);
            let area = Rect { width: area.width.min(room + mark), ..area };
            let close = i > 0 && room > 0 && (active || self.tabs.hover == Some(i));
            let hovered = Rect { width: room + 2, ..area };
            if i == 0 && active && !self.split_review() {
                if self.session.recap.is_some() { self.hits.borrow_mut().push((area, Hit::Recap)); }
            } else {
                self.hits.borrow_mut().push((if i > 0 { hovered } else { area }, Hit::Document(i)));
            }
            frame.render_widget(line, Rect { width: room, ..area });
            if close {
                let button = Rect::new(at + room + 1, 0, 1, 1);
                frame.render_widget(Span::styled("×", DIM), button);
                self.hits.borrow_mut().push((button, Hit::CloseDocument(i)));
            }
            // the rule under the tab in front is lit; under the terminal beside the thread, only heavier
            if active && area.width > 0 && frame.area().height > 1 && matches!(self.overlay, Overlay::None | Overlay::Modes | Overlay::Split(_)) {
                let style = if i == front { Style::new().fg(view::accent()) } else { DIM };
                frame.render_widget(Span::styled("━".repeat(area.width as usize + 2), style), Rect::new(at - 1, crate::grid::RULE, area.width + 2, 1));
            }
            at += w.min(area.width + GAP as u16);
        }
        let after = widths.len() - plan.visible.end;
        if after > 0 { button(frame, &mut at, format!("{after}›{:GAP$}", ""), Hit::Document(plan.visible.end)); }
        button(frame, &mut at, "+".into(), Hit::Palette);
        at
    }
}

/// A picture or checklist an agent showed: nothing to come back to once put away.
fn shown_only(slug: &str) -> bool {
    matches!(slug, "picture" | "checklist")
}

/// Whether a review put away takes the parked one's place. A tab's own review comes back with its tab
/// and a picture with nothing, so neither goes over a parked review that would be lost.
/// The diffs of the Changes list are their tab's alone: ⌃R and the Review section show the checkout's review.
fn parks_over(parked: Option<&str>, slug: &str, in_tab: bool) -> bool {
    !matches!(slug, review::CHANGES | review::UNCOMMITTED) && (parked.is_none_or(shown_only) || !in_tab && !shown_only(slug))
}

/// A ⌃ or ⌥ key over a note, design or terminal tab: the screen's, as over the thread.
fn chord(m: KeyModifiers) -> bool {
    m.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

/// What a tab is, in the list of them.
fn kind(tab: &Tab) -> &'static str {
    match tab {
        Tab::Thread => "thread",
        Tab::File(_) => "file",
        Tab::Diff { .. } => "diff",
        Tab::Note { .. } => "note",
        Tab::Design(_) => "design",
        Tab::Terminal(_) => "",
        Tab::Job(_) => "job",
        Tab::Preview(_) => "preview",
    }
}

fn review_tab(r: &review::Review) -> Option<Tab> {
    let f = r.files.get(r.file)?;
    Some(if r.browse { Tab::File(f.path.clone()) } else { Tab::Diff { path: f.path.clone(), slug: r.slug.clone() } })
}

impl review::Review {
    pub(super) fn tab_file(&mut self, path: String) {
        self.home = false;
        if self.files.is_empty() && self.waiting() {
            self.want = Some(review::Want::File(path));
        } else if self.shown_path != path {
            self.opened = None;
            self.stop = None;
            self.anchor = None;
            if !self.go_to(&path, 1) {
                self.home = true;
                self.note = format!("{path} is no longer in this review");
            }
        }
    }
}

impl Tabs {
    pub(super) fn clear_body(&mut self) { self.body = None; }

    pub(super) fn body_width(&self) -> Option<u16> { self.body.map(|b| b.width) }

    /// Where a click lands in the review: in its tab's body, or beside the thread from (x, top).
    pub(super) fn review_point(&self, m: MouseEvent, x: u16, top: u16) -> Option<(u16, u16)> {
        match self.body {
            Some(area) => area.contains((m.column, m.row).into()).then(|| (m.column - area.x, m.row - area.y)),
            None if self.strip.active == 0 => Some((m.column.checked_sub(x)?, m.row.checked_sub(top)?)),
            None => None,
        }
    }
}

impl App {
    pub(super) fn thread_visible(&self) -> bool {
        self.page.is_none() && (self.tabs.strip.active == 0 || self.overlay != Overlay::None)
    }

    pub(super) fn tab_action_space(&self, width: u16, labels: &[Label]) -> u16 {
        // the branch and machine controls take what the tabs leave, never room they need: the tabs and their +
        if !self.only_thread() || self.page.is_some() {
            let tabs = labels.iter().enumerate().map(|(i, l)| l.width(self.in_front(i) && i > 0)).sum::<usize>() as u16 + 2;
            return (width / 2).min(width.saturating_sub(tabs));
        }
        if self.opened_in.is_some() { return width.saturating_sub(76); }
        if self.host_socket.is_some() && self.canvas_on() && self.current_sub().is_none() {
            return width.saturating_sub(if self.active_title().is_some() { 42 } else { 18 });
        }
        let keep = self.current_sub().map_or(20, |t| Span::raw(&t.name).width() as u16 + 10);
        (width / 2).min(width.saturating_sub(keep))
    }

    // The coordinator's folder and the checkout its commands act on can be different.
    fn checkout_label(&self, frame: &mut Frame, x: u16, width: u16) -> u16 {
        if !self.only_thread() || self.page.is_some() || self.current_sub().is_some() { return width; }
        let text = if let Some(project) = &self.opened_in {
            let root = &self.session.root;
            let mut text = format!("koala in {}", view::home_path(root));
            let both = format!("{text}   Project {}", view::home_path(project));
            if Span::raw(&both).width() + 24 <= width as usize { both }
            else {
                if Span::raw(&text).width() + 6 > width as usize && let Some(dir) = root.ancestors().nth(2) {
                    text = format!("koala in …{}", root.strip_prefix(dir).unwrap_or(root).display());
                }
                text
            }
        } else if self.host_socket.is_some() && self.canvas_on() && self.active_title().is_some() {
            view::middle(&view::home_path(&self.session.root), width.saturating_sub(22) as usize)
        } else { return width };
        let label = Span::styled(text, DIM);
        let len = label.width() as u16;
        if len + 6 > width { return width; }
        frame.render_widget(label, Rect::new(x + width - len, 0, len, 1));
        width - len
    }

    pub(super) fn leave_review(&mut self) {
        if self.split_review() {
            self.on_agent = true;
            self.review_slide = Some((std::time::Instant::now(), false));
        } else {
            self.select_tab(0);
        }
    }

    pub(super) fn open_choice(&mut self, row: crate::Go, mods: KeyModifiers) {
        // (over a page `go` does so, for what is not beside it)
        // (a switch or a row of the panel leaves the review beside the thread)
        let own = matches!(row, crate::Go::Model(..) | crate::Go::Does(_));
        if self.page.is_none() && (self.tabs.strip.active != 0 || self.review.is_some() && !own) { self.select_tab(0); }
        if let crate::Go::File(path) = &row && mods == KeyModifiers::ALT {
            self.close_filter();
            self.terminal(Some(&format!("nvim {}", crate::tmux::quote(path))));
        } else {
            self.go(row);
        }
    }

    pub(super) fn draw_tab(&mut self, frame: &mut Frame, area: Rect) -> bool {
        if self.overlay != Overlay::None { return false; }
        let row = &self.tabs.strip;
        let message = match &row.open[row.active].clone() {
            Tab::Thread => return false,
            Tab::File(_) | Tab::Diff { .. } => {
                let Some(r) = &self.review else { return false };
                if area.width < 8 || area.height < 4 { return true; }
                // the review keeps its first two columns for its marks: they stand in the margin
                let area = Rect { x: area.x - crate::grid::MARGIN, width: area.width + crate::grid::MARGIN, ..area };
                self.tabs.body = Some(area);
                r.x.set(area.x);
                // Review lays out both its cells and click targets relative to its own origin.
                let (drawn, _) = view::off_screen(area.width, area.height, |f| review::draw(r, f, f.area(), self.left_at.is_none()));
                view::paste(frame, area, &drawn);
                if r.rule.get() > 0 {
                    self.hits.borrow_mut().push((Rect::new(area.x + r.rule.get(), area.y, 1, area.height), Hit::Edge(crate::Edge::Files)));
                }
                return true;
            }
            Tab::Note { slug, mine, .. } => format!("Open in mallee notes   ·   mallee notes read {slug}{}", if *mine { " --mine" } else { "" }),
            Tab::Design(name) => format!("Open in mallee design   ·   mallee design open {name}"),
            tab @ (Tab::Terminal(_) | Tab::Job(_) | Tab::Preview(_)) => {
                self.draw_terminal(frame, area, tab);
                return true;
            }
        };
        frame.render_widget(Line::styled(message, view::HOME_META), area);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_keeps_the_thread_and_active_tab_between_exact_counts() {
        let widths = [27, 14, 12, 10, 14];
        assert_eq!(layout(79, &widths, 2).visible, 1..5);
        assert_eq!(layout(61, &widths, 2).visible, 1..3);
        assert_eq!(layout(55, &widths, 2), Layout { pin: 27, visible: 2..3, room: 16 });
        assert_eq!(layout(45, &widths, 3), Layout { pin: 23, visible: 3..4, room: 10 });
        assert_eq!(layout(50, &widths, 0).visible, 1..2);
        for width in 0..100 {
            for active in 0..widths.len() {
                let plan = layout(width, &widths, active);
                assert!(active == 0 || plan.visible.contains(&active));
                let used = plan.pin + counter(plan.visible.start - 1) + counter(widths.len() - plan.visible.end)
                    + widths[plan.visible].iter().sum::<usize>().min(plan.room);
                if width >= 12 { assert!(used + 2 <= width); }
            }
        }
    }

    #[test]
    fn close_keeps_the_left_neighbour_and_never_loses_the_thread() {
        let mut row = Strip::default();
        let file = Tab::File("src/store.rs".into());
        row.open(file.clone());
        row.open(Tab::Terminal(1));
        row.active = row.open(Tab::Terminal(2));
        assert_eq!(row.open(file.clone()), 1);
        assert_eq!(row.step(1), 0);
        row.close(0);
        row.close(2);
        assert_eq!(row.open[row.active], Tab::Terminal(2));
        row.close(row.active);
        assert_eq!(row.open[row.active], file);
        row.close(row.active);
        assert_eq!(row.open, [Tab::Thread]);
        assert_eq!(row.step(-1), 0);
    }

    #[test]
    fn moving_through_the_tree_retargets_the_tab_and_never_adds_one() {
        let diff = |p: &str| Tab::Diff { path: p.into(), slug: "worktree".into() };
        let mut row = Strip::default();
        row.open(diff("a.rs"));
        row.active = row.open(diff("b.rs"));
        for p in ["c.rs", "d.rs", "e.rs"] { row.retarget(diff(p)); }
        assert_eq!(row.open, [Tab::Thread, diff("a.rs"), diff("e.rs")]);
        assert_eq!(row.active, 2);
        // onto a file open in another tab: that tab, the one moved from closed into it
        row.retarget(diff("a.rs"));
        assert_eq!((row.open.as_slice(), row.active), ([Tab::Thread, diff("a.rs")].as_slice(), 1));
    }

    #[test]
    fn a_review_put_away_never_goes_over_one_it_would_lose() {
        // an agent's picture over a diff tab: the diff's review stays parked, the picture has nothing to come back to
        assert!(!parks_over(Some("worktree"), "picture", false));
        // thread, a file's tab, the thread: the file's review comes back with its tab, ⌃R's keeps its place
        assert!(!parks_over(Some("worktree"), "files", true));
        assert!(parks_over(None, "files", true));
        assert!(parks_over(Some("picture"), "files", true));
        // a Changes row's diff never comes back as the checkout's review
        assert!(!parks_over(None, review::UNCOMMITTED, true));
        // the review beside the thread is the one to come back to
        assert!(parks_over(Some("worktree"), "pr-12", false));
    }

    #[test]
    fn ctrl_and_alt_keys_pass_a_document_tab_alone_or_together() {
        assert!(chord(KeyModifiers::CONTROL));
        assert!(chord(KeyModifiers::ALT));
        assert!(chord(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT));
        assert!(!chord(KeyModifiers::SHIFT));
        assert!(!chord(KeyModifiers::NONE));
    }

    #[test]
    fn jobs_show_their_state() {
        assert_eq!(job_status(&Status::Running), Span::styled("●", view::home_key()));
        assert_eq!(job_status(&Status::Ready), job_status(&Status::Running), "a live job is one colour everywhere");
        assert_eq!(job_status(&Status::Exited(0)), Span::raw("✓").green());
        assert_eq!(job_status(&Status::Exited(2)), Span::raw("✕ exit 2").red());
        assert_eq!(job_status(&Status::Signal("TERM".into())).content, "✕ stopped TERM");
    }

    #[test]
    fn tab_words_match_the_mac_app() {
        let mut tabs = Tabs::default();
        for (name, status) in [("save", Status::Running), ("web", Status::Ready)] {
            tabs.jobs.push(Job {
                run: mallee::job::Run {
                    id: name.into(), name: name.into(), wt: "/work".into(), cwd: "/work".into(),
                    owner: "sam".into(), thread: None, program: "npm".into(), head: "abc".into(), branch: None, started: 1,
                },
                session: name.into(), pane: "%1".into(), status,
            });
        }
        tabs.ports.insert("web".into(), 5173);
        let words = |tab| tabs.label(&tab, "Make saving atomic", "codex", None, true).line(80, true).to_string();
        assert_eq!(words(Tab::Thread), format!("{}\u{a0}Thread", view::agent_mark("codex").content));
        assert_eq!(words(Tab::Diff { path: "src/store.rs".into(), slug: "worktree".into() }), "±\u{a0}store.rs · diff");
        assert_eq!(words(Tab::File("src/store.rs".into())), "≡\u{a0}store.rs");
        assert_eq!(words(Tab::Terminal(1)), "$\u{a0}shell");
        assert_eq!(words(Tab::Terminal(2)), "$\u{a0}shell 2");
        assert_eq!(words(Tab::Job("save".into())), "●\u{a0}save");
        assert_eq!(words(Tab::Job("web".into())), "●\u{a0}web :5173");
        assert_eq!(words(Tab::Note { title: "Atomic saves".into(), slug: "plan/save".into(), mine: false }), "▤\u{a0}Atomic saves");
        assert_eq!(words(Tab::Design("phone".into())), "⧉\u{a0}phone");
        assert_eq!(words(Tab::Preview("http://localhost:5173/".into())), "↗\u{a0}localhost:5173");
    }

    #[test]
    fn the_first_tab_says_thread_whatever_the_title() {
        let tabs = Tabs::default();
        for title in ["Make saving atomic", "#[fg=red]x", "koala", ""] {
            let label = tabs.label(&Tab::Thread, title, "claude", Some(crate::sidebar::state_mark(State::Working)), true);
            assert_eq!(label.name, "Thread");
            assert_eq!(label.detail, None);
            let line = label.line(80, true).to_string();
            assert!(line.ends_with("●\u{a0}Thread"), "{line:?}");
            assert!(title.is_empty() || !line.contains(title), "{line:?}");
        }
        // Changing state sign never changes the tab's width.
        let widths = [State::Waiting, State::Working, State::Done, State::Failed, State::Idle]
            .map(|s| tabs.label(&Tab::Thread, "Any title", "claude", Some(crate::sidebar::state_mark(s)), true).width(false));
        assert!(widths.windows(2).all(|w| w[0] == w[1]), "{widths:?}");
    }

    #[test]
    fn first_tab_keeps_title_without_the_top_row() {
        let mut app = crate::sizes::app("sidebar");
        let title = app.active_title().unwrap();
        // No host socket (someone's own tmux or none): keeps title and agent.
        app.host_socket = None;
        app.layout.tabs = crate::tui::Bar::Top;
        let first = &app.labels()[0];
        assert_eq!(first.name, title);
        assert_eq!(first.detail.as_deref(), Some(" · codex"));
        // Own host socket, but tabs hidden in settings: keeps title and agent.
        app.host_socket = Some("/tmp/mallee-ui-test".into());
        app.layout.tabs = crate::tui::Bar::Hidden;
        let first = &app.labels()[0];
        assert_eq!(first.name, title);
        assert_eq!(first.detail.as_deref(), Some(" · codex"));
        // Own host socket with top row shown: says Thread with no agent suffix.
        app.layout.tabs = crate::tui::Bar::Top;
        let first = &app.labels()[0];
        assert_eq!(first.name, "Thread");
        assert_eq!(first.detail, None);
    }

    #[test]
    fn at_80_and_48_columns_no_tab_is_lost_without_its_number() {
        let widths = [12, 18, 14, 10, 14, 16];
        for width in [48usize, 80] {
            for active in 0..widths.len() {
                let plan = layout(width, &widths, active);
                assert!(active == 0 || plan.visible.contains(&active), "active {active} lost at {width}");
                let hidden_left = plan.visible.start - 1;
                let hidden_right = widths.len() - plan.visible.end;
                assert_eq!(1 + plan.visible.len() + hidden_left + hidden_right, widths.len());
                let used = plan.pin + counter(hidden_left) + counter(hidden_right)
                    + widths[plan.visible.clone()].iter().sum::<usize>().min(plan.room);
                assert!(used + 2 <= width, "overflowed {width}: {used}");
            }
        }
    }

    #[test]
    fn logo_width_includes_both_kitty_cells_not_the_combining_marks() {
        let mark = Span::raw("\u{10eeee}\u{305}\u{305}\u{10eeee}\u{305}\u{30d}");
        let label = Label { prefix: vec![mark, Span::raw("◆")], name: "界".into(), detail: None };
        assert_eq!((label.width(false), label.width(true)), (6 + GAP, 8 + GAP));
        let line = label.line(6, true);
        assert_eq!(line.width(), 6);
        assert!(line.to_string().ends_with("◆\u{a0}界"));
    }
}
