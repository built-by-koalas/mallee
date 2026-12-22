//! Notes: the sidebar's Notes place (a project's notes or yours: list, search, read, edit, versions) and a
//! thread's note tab. Everything is read and written through `mallee::notes`, as `mallee notes` does.
mod page;
pub(crate) mod text;

use crate::{Shell, Theme, restart::Keeps, icons::agent_icon, review::menu, settings::prose, tabs::Tab, thread};
use gpui::{
    Context, Div, ElementId, Entity, FocusHandle, FontWeight, ListAlignment, ListState, MouseButton, Pixels, Role,
    ScrollHandle, Stateful, Task, TextLayout, Window, canvas, div, linear_color_stop, linear_gradient, list, prelude::*, px,
};
use jiff::Zoned;
use mallee::drafts;
use mallee::notes::{self, Comment, Note, Notes, PassageChange};
use page::{Kind, Picked, Talk};
use std::{
    cell::Cell,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, SystemTime},
};
use text::{Key, Text};

/// How often shown notes check whether someone wrote to them.
const RECHECK: Duration = Duration::from_secs(3);

/// A row of the list: its title, its summary and the space around them.
const ROW: f32 = 82.;

/// Whose notes: a project's, or yours everywhere (no root).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    pub name: String,
    pub root: Option<PathBuf>,
}

impl Place {
    fn yours() -> Self {
        Self { name: "Yours, everywhere".into(), root: None }
    }

    fn dir(&self) -> Result<PathBuf, String> {
        match &self.root {
            Some(root) => notes::repo_dir_in(root).ok_or_else(|| "Not a git repository, so it keeps no notes.".into()),
            None => Ok(notes::global_dir()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Page {
    List,
    Note(String),
    /// A note's versions, one of them beside what it says now: the one before it until another is picked.
    Versions(String, Option<i64>),
}

impl Page {
    fn slug(&self) -> Option<&str> {
        match self {
            Self::List => None,
            Self::Note(slug) | Self::Versions(slug, _) => Some(slug),
        }
    }
}

/// Versions listed until Earlier is asked for.
const SHOWN: usize = 5;

/// What was read: the notes, their open comments, and on the Versions page that note's versions.
#[derive(Default)]
struct Shelf {
    notes: Vec<Note>,
    comments: Vec<Comment>,
    /// Each version, its writer and time, the newest first.
    history: Vec<(i64, String, i64)>,
    /// The picked version and what changed since.
    old: Option<(i64, Vec<PassageChange>)>,
    /// The page's note and its version, when you have not read it yet.
    unseen: Option<(String, i64)>,
    /// The page's edit from before, or on the list a new note's, not saved when the app ended.
    unsaved: Option<Unsaved>,
}

fn changes(title: &str, summary: &str, body: &str, now: &Note) -> Vec<PassageChange> {
    let mut out = vec![];
    let said = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    for (heading, old, new) in [("Title", title, &now.title), ("Summary", summary, &now.summary)] {
        if old != new {
            out.push(PassageChange { heading: heading.into(), old: said(old), new: said(new) });
        }
    }
    out.extend(notes::diff_passages(notes::body_without_title(body, title), notes::body_without_title(&now.body, &now.title)));
    out
}

impl Shelf {
    /// Without a database there are only the files, and reading makes none.
    fn read(dir: &Path, page: &Page, keeps: Option<&Path>) -> Result<Self, String> {
        let unsaved = keeps.map(|k| drafts::kept(&unsaved_file(k, dir, page.slug().unwrap_or_default())));
        let unsaved = unsaved.filter(|u| *u != Unsaved::default());
        if !dir.join("notes.db").exists() {
            return Ok(Self { notes: notes::read_files(dir)?, unsaved, ..Self::default() });
        }
        let store = Notes::open(dir)?;
        let mut shelf = Self { notes: store.list()?, comments: store.comments(None)?, unsaved, ..Self::default() };
        let Some(note) = page.slug().and_then(|slug| shelf.notes.iter().find(|n| n.slug == slug)) else { return Ok(shelf) };
        shelf.unseen = store.unseen()?.into_iter().find(|n| n.slug == note.slug).map(|n| (n.slug, n.version));
        if let Page::Versions(slug, picked) = page {
            shelf.history = store.history(slug)?.into_iter().map(|(version, by, at, _)| (version, by, at)).collect();
            if let Some(v) = picked.or_else(|| shelf.history.get(1).map(|h| h.0))
                && let Some((title, summary, body, _, _)) = store.version(slug, v)?
            {
                shelf.old = Some((v, changes(&title, &summary, &body, note)));
            }
        }
        Ok(shelf)
    }
}

type Stamp = [Option<(SystemTime, u64)>; 4];

/// Changes when the notes do. ponytail: a file edited by hand that is not the note shown waits for the next write.
fn stamp(dir: &Path, page: &Page) -> Stamp {
    let file = page.slug().map_or_else(PathBuf::new, |slug| dir.join(format!("{slug}.md")));
    [dir.to_owned(), dir.join("notes.db"), dir.join("notes.db-wal"), file]
        .map(|path| std::fs::metadata(path).and_then(|m| Ok((m.modified()?, m.len()))).ok())
}

/// A note as its fields say it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Words {
    title: String,
    summary: String,
    body: String,
}

/// An edit as typed, on disk until it is saved or cancelled: the app may be ended at any time.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Unsaved {
    /// The version it was made from; 0 for a new note.
    base: i64,
    heading: bool,
    words: Words,
}

fn unsaved_file(keeps: &Path, dir: &Path, slug: &str) -> PathBuf {
    keeps.join("desktop-drafts").join(drafts::note_file(dir, slug))
}

struct Draft {
    /// The note edited and the version it was read at; none for a new note.
    note: Option<(String, i64)>,
    title: Entity<Text>,
    summary: Entity<Text>,
    body: Entity<Text>,
    /// The fields as they were read or last saved.
    was: Words,
    /// The body began with the title as a heading: left out of the field, put back on save.
    heading: bool,
    /// Someone else's newer version, met on save.
    moved: Option<(i64, String)>,
    /// What is on disk of it.
    kept: Unsaved,
    list: ListState,
}

impl Draft {
    fn words(&self, cx: &gpui::App) -> Words {
        let text = |field: &Entity<Text>| field.read(cx).text().to_owned();
        Words { title: text(&self.title).trim().into(), summary: text(&self.summary).trim().into(), body: text(&self.body) }
    }
}

enum Saved {
    Done(Note),
    Moved(Note),
}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Place,
    Sort,
}

/// What a comment being written is on: another's words, as a reply, or the words selected.
#[derive(Clone)]
enum On {
    Comment(Comment),
    Picked,
}

pub(crate) struct NotesView {
    place: Place,
    /// The project the sidebar's Notes was last opened from.
    home: Option<PathBuf>,
    /// The places its title bar offers.
    pub places: Vec<Place>,
    /// A thread's tab: one note, its actions on the page instead of the title bar.
    tab: bool,
    page: Page,
    /// The notes folder, once found.
    dir: Option<PathBuf>,
    shelf: Option<Result<Shelf, String>>,
    search: Entity<Text>,
    query: String,
    picked: usize,
    by_title: bool,
    draft: Option<Draft>,
    /// The comment being written, and what it is on.
    writing: Option<(On, Entity<Text>)>,
    /// The words selected, and those being selected with the mouse down.
    selected: Option<Picked>,
    drag: Option<Picked>,
    /// The note's page, for its keys.
    focus: FocusHandle,
    /// The page takes the keyboard when next drawn.
    focus_page: bool,
    all_versions: bool,
    menu: Option<Menu>,
    /// A write is under way.
    busy: bool,
    /// Goes up with each page and edit opened, so what a write leads to is left out once the person is elsewhere.
    turn: u64,
    problem: Option<String>,
    /// The page's width as last laid out: comments and versions go beside the text when there is room.
    width: Rc<Cell<Pixels>>,
    scroll: ScrollHandle,
    mono: &'static str,
    read: Option<Task<()>>,
}

fn message(text: impl Into<gpui::SharedString>, t: &Theme) -> Div {
    div().pt(px(36.)).text_center().text_color(t.t3).child(text.into())
}

fn button(id: impl Into<ElementId>, name: &'static str, t: &Theme) -> Stateful<Div> {
    let focus = t.tint_s;
    div()
        .id(id)
        .debug_selector(move || format!("notes-{name}"))
        .role(Role::Button)
        .aria_label(name)
        .focusable()
        .tab_stop(true)
        .focus_visible(move |s| s.bg(focus))
        .cursor_pointer()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.))
        .rounded(px(6.))
}

/// Text that acts: "Edit", "Reply…", "v9".
fn link(id: impl Into<ElementId>, name: &'static str, t: &Theme) -> Stateful<Div> {
    let hover = t.hov;
    button(id, name, t).text_color(t.t2).hover(move |s| s.bg(hover))
}

/// A title bar's action.
fn action(name: &'static str, t: &Theme) -> Stateful<Div> {
    link(name, name, t).px(px(8.)).h(px(24.)).text_size(px(13.))
}

fn primary(name: &'static str, label: String, t: &Theme) -> Stateful<Div> {
    button(name, name, t)
        .h(px(26.))
        .px(px(11.))
        .bg(t.pri)
        .hover(|s| s.opacity(0.9))
        .text_color(t.on_pri)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
}

fn who(by: &str) -> &str {
    if by == "you" { "You" } else { by }
}

/// Who wrote it: an agent with its logo, or you.
fn credit(by: &str, t: &Theme) -> Div {
    let agent = by.split('@').next().filter(|a| mallee::mux::AGENTS.contains(a));
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .children(agent.map(|a| agent_icon(a, 14., t)))
        .child(div().min_w_0().truncate().child(who(by).to_owned()))
}

/// A note's words as its page shows them, without its title.
pub(crate) fn words(title: &str, body: &str, mono: &'static str, t: &Theme, cx: &gpui::App) -> Vec<Div> {
    page::blocks(notes::body_without_title(body, title)).iter().map(|b| block(b, &[], mono, t, cx).0).collect()
}

/// The block as drawn, and where its words are when they can be selected.
fn block(block: &page::Block, marks: &[Range<usize>], mono: &'static str, t: &Theme, cx: &gpui::App) -> (Div, Option<TextLayout>) {
    let styled = thread::marked(&block.text, marks, t, mono);
    let layout = (!matches!(block.kind, Kind::Code(_) | Kind::Table | Kind::Rule)).then(|| styled.layout().clone());
    let words = || styled;
    let block = match &block.kind {
        Kind::Heading => div()
            .mt(px(31.))
            .mb(px(8.))
            .text_size(prose(18., cx))
            .line_height(prose(25., cx))
            .font_weight(FontWeight::SEMIBOLD)
            .child(words()),
        Kind::Text => div().mb(px(16.)).child(words()),
        Kind::Quote => div()
            .mt(px(19.))
            .mb(px(22.))
            .py(px(1.))
            .pl(px(18.))
            .border_l_2()
            .border_color(t.line2)
            .text_size(prose(16., cx))
            .line_height(prose(24., cx))
            .child(words()),
        Kind::Item(mark, indent) => div()
            .flex()
            .mb(px(6.))
            .pl(px(*indent as f32 * 8.))
            .gap(px(8.))
            .child(div().flex_none().min_w(px(16.)).text_color(t.t3).child(mark.clone()))
            .child(div().flex_1().min_w_0().child(words())),
        Kind::Code(lang) => div()
            .mb(px(16.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(6.))
            .bg(t.code)
            .font_family(mono)
            .text_size(px(13.))
            .line_height(px(20.))
            .children(block.text.lines().map(|line| div().min_h(px(20.)).child(thread::code(line, lang, t)))),
        // ponytail: equal columns; size them by their words if wide tables are common.
        Kind::Table => div().mb(px(16.)).text_size(px(14.)).line_height(px(21.)).children(
            page::cells(&block.text).into_iter().enumerate().map(|(i, row)| {
                div()
                    .flex()
                    .gap(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(t.line)
                    .when(i == 0, |d| d.font_weight(FontWeight::MEDIUM))
                    .children(row.into_iter().map(|cell| div().flex_1().min_w_0().child(thread::marked(cell, &[], t, mono))))
            }),
        ),
        Kind::Rule => div().my(px(16.)).h(px(1.)).bg(t.line2),
    };
    (block, layout)
}

fn title(note: &Note) -> &str {
    if note.title.is_empty() { &note.slug } else { &note.title }
}

impl NotesView {
    pub(crate) fn new(place: Place, note: Option<String>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| Text::new("", "Search notes", 21., cx).focused());
        cx.subscribe(&search, |view, search, key: &Key, cx| match key {
            Key::Enter => view.open_picked(cx),
            Key::Up => view.pick(view.picked.saturating_sub(1), cx),
            Key::Down => view.pick(view.picked + 1, cx),
            Key::Escape => search.update(cx, |s, cx| s.clear(cx)),
            Key::Save => {}
        })
        .detach();
        cx.observe(&search, |view, search, cx| {
            let query = search.read(cx).text();
            if view.query != query {
                (view.query, view.picked) = (query.to_owned(), 0);
                cx.notify();
            }
        })
        .detach();
        let mut view = Self {
            home: place.root.clone(),
            place,
            places: vec![],
            tab: note.is_some(),
            page: note.map_or(Page::List, Page::Note),
            dir: None,
            shelf: None,
            search,
            query: String::new(),
            picked: 0,
            by_title: false,
            draft: None,
            writing: None,
            selected: None,
            drag: None,
            focus: cx.focus_handle(),
            focus_page: false,
            all_versions: false,
            menu: None,
            busy: false,
            turn: 0,
            problem: None,
            width: Rc::default(),
            scroll: ScrollHandle::new(),
            mono: crate::theme::mono(cx),
            read: None,
        };
        view.watch(cx);
        view
    }

    /// Reads the page's notes now, and again whenever they change while it is open.
    fn watch(&mut self, cx: &mut Context<Self>) {
        let (place, page, mut dir) = (self.place.clone(), self.page.clone(), self.dir.clone());
        let keeps = cx.try_global::<Keeps>().map(|k| k.0.clone());
        self.read = Some(cx.spawn(async move |this, cx| {
            let mut seen = None;
            loop {
                let (at, page, keeps, known, last) = (place.clone(), page.clone(), keeps.clone(), dir.clone(), seen);
                let read = cx.background_spawn(async move {
                    let dir = known.map_or_else(|| at.dir(), Ok)?;
                    let now = stamp(&dir, &page);
                    let shelf = if last == Some(now) { None } else { Some(Shelf::read(&dir, &page, keeps.as_deref())?) };
                    Ok((dir, now, shelf))
                });
                let shelf = match read.await {
                    Ok((found, now, shelf)) => {
                        (dir, seen) = (Some(found), Some(now));
                        shelf.map(Ok)
                    }
                    Err(error) => {
                        seen = None;
                        Some(Err(error))
                    }
                };
                if let Some(shelf) = shelf {
                    let dir = dir.clone();
                    let shown = this.update(cx, |view, cx| {
                        (view.dir, view.shelf) = (dir, Some(shelf));
                        cx.notify();
                    });
                    if shown.is_err() {
                        break;
                    }
                }
                cx.background_executor().timer(RECHECK).await;
            }
        }));
    }

    /// One write to the notes off the main thread, then what follows from it. One at a time.
    fn act<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&mut Notes) -> Result<T, String> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if std::mem::replace(&mut self.busy, true) {
            return;
        }
        let (place, dir) = (self.place.clone(), self.dir.clone());
        let done = cx.background_spawn(async move { work(&mut Notes::open(&dir.map_or_else(|| place.dir(), Ok)?)?) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |view, cx| {
                (view.busy, view.problem) = (false, None);
                match done {
                    Ok(done) => then(view, done, cx),
                    Err(error) => view.problem = Some(error),
                }
                view.watch(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Whether the page can be left: an edit not saved or a comment not sent stays, and says so.
    pub(crate) fn settled(&mut self, cx: &mut Context<Self>) -> bool {
        let edited = self.draft.as_ref().is_some_and(|d| d.words(cx) != d.was);
        if edited || self.writing.as_ref().is_some_and(|(_, field)| !field.read(cx).text().trim().is_empty()) {
            let what = if edited { "Save or cancel this edit first." } else { "Send your comment with Enter, or drop it with Escape, first." };
            self.problem = Some(what.into());
            cx.notify();
            return false;
        }
        self.draft = None;
        true
    }

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if !self.settled(cx) {
            return;
        }
        if self.page.slug() != page.slug() {
            (self.writing, self.selected, self.drag, self.all_versions) = (None, None, None, false);
        }
        if std::mem::discriminant(&self.page) != std::mem::discriminant(&page) {
            self.scroll = ScrollHandle::new();
        }
        if let Some(Ok(shelf)) = &mut self.shelf {
            // Another note's versions are not this one's.
            if !matches!((&self.page, &page), (Page::Versions(a, _), Page::Versions(b, _)) if a == b) {
                shelf.history.clear();
            }
            shelf.old = None;
        }
        (self.page, self.problem, self.menu) = (page, None, None);
        self.take_keyboard(cx);
        self.turn += 1;
        self.watch(cx);
        cx.notify();
    }

    /// Up and down go over the list, or the versions, from when it is next drawn.
    fn take_keyboard(&mut self, cx: &mut Context<Self>) {
        self.focus_page = matches!(self.page, Page::Versions(..));
        if self.page == Page::List {
            self.search.update(cx, |s, _| s.focus_on_open = true);
        }
    }

    /// The next older version listed beside the note, or newer: what it says now has nothing to compare.
    fn step_version(&mut self, by: isize, cx: &mut Context<Self>) {
        let (Some(note), Some(Ok(shelf))) = (self.note(), &self.shelf) else { return };
        let shown = if self.all_versions { usize::MAX } else { SHOWN };
        let old: Vec<i64> = shelf.history.iter().take(shown).map(|h| h.0).filter(|v| *v != note.version).collect();
        let at = shelf.old.as_ref().and_then(|(v, _)| old.iter().position(|o| o == v));
        let to = at.and_then(|at| old.get(at.checked_add_signed(by)?)).copied();
        let slug = note.slug.clone();
        if let Some(version) = to {
            self.go(Page::Versions(slug, Some(version)), cx);
        }
    }

    /// Shows another place's notes. False when an edit keeps this one.
    fn switch(&mut self, place: Place, cx: &mut Context<Self>) -> bool {
        self.menu = None;
        cx.notify();
        if place.root == self.place.root {
            return true;
        }
        if !self.settled(cx) {
            return false;
        }
        (self.place, self.dir, self.shelf, self.picked) = (place, None, None, 0);
        self.go(Page::List, cx);
        true
    }

    #[cfg(test)]
    pub(crate) fn open(&mut self, slug: &str, cx: &mut Context<Self>) {
        self.go(Page::Note(slug.into()), cx);
    }

    /// Whose notes are shown and the note open.
    pub(crate) fn at(&self) -> (Option<PathBuf>, Option<String>) {
        (self.place.root.clone(), self.page.slug().map(str::to_owned))
    }

    fn note(&self) -> Option<&Note> {
        let slug = self.page.slug()?;
        self.shelf.as_ref()?.as_ref().ok()?.notes.iter().find(|n| n.slug == slug)
    }

    /// The note's title, once read: its tab's name.
    pub(crate) fn title(&self) -> Option<&str> {
        self.note().map(title)
    }

    /// The notes that say what is typed, in the order picked.
    fn listed(&self) -> Vec<&Note> {
        let Some(Ok(shelf)) = &self.shelf else { return vec![] };
        let said = |n: &&Note| mallee::fits(&self.query, &format!("{} {} {} {}", n.title, n.summary, n.slug, n.body));
        let mut notes: Vec<&Note> = shelf.notes.iter().filter(said).collect();
        if self.by_title {
            notes.sort_by_key(|n| title(n).to_lowercase());
        }
        notes
    }

    fn pick(&mut self, at: usize, cx: &mut Context<Self>) {
        self.picked = at.min(self.listed().len().saturating_sub(1));
        // The rows are one height, below the search field.
        let (top, view, offset) = (px(110. + ROW * self.picked as f32), self.scroll.bounds().size.height, self.scroll.offset());
        let y = offset.y.min(view - top - px(ROW)).max(-top);
        self.scroll.set_offset(gpui::point(offset.x, y));
        cx.notify();
    }

    fn open_picked(&mut self, cx: &mut Context<Self>) {
        if let Some(slug) = self.listed().get(self.picked).map(|n| n.slug.clone()) {
            self.go(Page::Note(slug), cx);
        }
    }

    fn unsaved_at(&self, slug: &str, cx: &gpui::App) -> Option<PathBuf> {
        let dir = self.dir.clone().or_else(|| self.place.dir().ok())?;
        Some(unsaved_file(&cx.try_global::<Keeps>()?.0, &dir, slug))
    }

    /// Writes the edit down as it is typed.
    fn keep_edit(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else { return };
        let words = draft.words(cx);
        let base = draft.note.as_ref().map_or(0, |n| n.1);
        let now = if words == draft.was { Unsaved::default() } else { Unsaved { base, heading: draft.heading, words } };
        if now != draft.kept {
            self.write_edit(now, cx);
        }
    }

    fn write_edit(&mut self, now: Unsaved, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.draft else { return };
        draft.kept = now.clone();
        let slug = draft.note.as_ref().map_or(String::new(), |n| n.0.clone());
        if let Some(Err(e)) = self.unsaved_at(&slug, cx).map(|file| drafts::keep(&file, &now)) {
            self.problem = Some(format!("This edit can't be kept for a restart: {e}"));
        }
    }

    /// Nothing of the edit is left to come back to: it was saved or cancelled.
    fn forget_edit(&mut self, cx: &mut Context<Self>) {
        self.write_edit(Unsaved::default(), cx);
        if let Some(Ok(shelf)) = &mut self.shelf {
            shelf.unsaved = None;
        }
    }

    /// The edit from before, dropped without opening it.
    fn discard(&mut self, cx: &mut Context<Self>) {
        let file = self.unsaved_at(self.page.slug().unwrap_or_default(), cx);
        self.problem = file.and_then(|file| drafts::keep(&file, &Unsaved::default()).err()).map(|e| e.to_string());
        self.watch(cx);
    }

    /// Edits the note as it is now, or a new one: with the edit from before, when one was not saved.
    fn edit(&mut self, cx: &mut Context<Self>) {
        let kept = self.unsaved_at(self.page.slug().unwrap_or_default(), cx);
        let kept = move || kept.map(|file| drafts::kept::<Unsaved>(&file)).unwrap_or_default();
        let Some(slug) = self.page.slug().map(str::to_owned) else { return self.draft(None, kept(), cx) };
        if !self.settled(cx) {
            return;
        }
        let turn = self.turn;
        self.act(
            move |notes| Ok((notes.read(&slug)?.ok_or_else(|| format!("There is no note {slug} any more."))?, kept())),
            move |view, (note, kept), cx| {
                if view.turn == turn {
                    view.draft(Some(note), kept, cx);
                }
            },
            cx,
        );
    }

    fn draft(&mut self, note: Option<Note>, kept: Unsaved, cx: &mut Context<Self>) {
        let new = note.is_none();
        let back = kept != Unsaved::default();
        // An edit from before goes on from the version it was made from, so it is never written over a newer one.
        let at = note.as_ref().map(|n| (n.slug.clone(), if back { kept.base } else { n.version }));
        let moved = note.as_ref().filter(|n| back && n.version != kept.base).map(|n| (n.version, n.by.clone()));
        let note = note.unwrap_or_default();
        let body = notes::body_without_title(&note.body, &note.title);
        let was = Words { title: note.title.trim().into(), summary: note.summary.trim().into(), body: body.to_owned() };
        let words = if back { &kept.words } else { &was };
        let list = ListState::new(1, ListAlignment::Top, px(200.));
        let title = cx.new(|cx| {
            let field = Text::new(&words.title, "Title", 35., cx);
            if new { field.focused() } else { field }
        });
        let summary = cx.new(|cx| Text::new(&words.summary, "Summary", 21., cx));
        let text = cx.new(|cx| {
            let field = Text::new(&words.body, "Write in Markdown", 26., cx).lines(list.clone());
            if new { field } else { field.focused() }
        });
        for field in [&title, &summary, &text] {
            cx.subscribe(field, |view, _, key: &Key, cx| match key {
                Key::Save => view.save(cx),
                Key::Escape => {
                    // Only an edit with nothing to lose is left by a key.
                    if view.settled(cx) {
                        view.problem = None;
                    }
                    cx.notify();
                }
                _ => {}
            })
            .detach();
            cx.observe(field, |view, _, cx| {
                view.keep_edit(cx);
                cx.notify();
            })
            .detach();
        }
        let heading = if back { kept.heading } else { body.len() != note.body.len() };
        (self.writing, self.selected, self.problem) = (None, None, None);
        self.turn += 1;
        self.draft = Some(Draft { note: at, title, summary, body: text, was, heading, moved, kept, list });
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.save_over(None, cx);
    }

    /// With `over`, the draft becomes the version after that one, someone else's, which stays in Versions.
    fn save_over(&mut self, over: Option<i64>, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else { return };
        let words = draft.words(cx);
        if words == draft.was && draft.note.is_some() && over.is_none() {
            self.draft = None;
            return cx.notify();
        }
        if words.title.is_empty() && draft.note.is_none() {
            self.problem = Some("Give the note a title.".into());
            draft.title.update(cx, |title, _| title.focus_on_open = true);
            return cx.notify();
        }
        let at = draft.note.clone().map(|(slug, base)| (slug, over.unwrap_or(base)));
        let (saved, turn) = (words.clone(), self.turn);
        let Words { title, summary, mut body } = words;
        if draft.heading && !title.is_empty() {
            body = format!("# {title}\n\n{body}");
        }
        self.act(
            move |notes| {
                let Some((slug, base)) = at else {
                    // A name no note has or had: writing over one is never what New Note means.
                    let name = notes::slugify(&title);
                    let mut slug = name.clone();
                    for n in 2.. {
                        if notes.history(&slug)?.is_empty() {
                            break;
                        }
                        slug = format!("{name}-{n}");
                    }
                    return notes.write(&slug, Some(title), Some(summary), body, None, "you", Some(0)).map(Saved::Done);
                };
                match notes.write(&slug, Some(title), Some(summary), body, None, "you", Some(base)) {
                    Ok(note) => Ok(Saved::Done(note)),
                    Err(error) => match notes.read(&slug)? {
                        Some(now) if now.version != base => Ok(Saved::Moved(now)),
                        _ => Err(error),
                    },
                }
            },
            move |view, done, cx| {
                let Some(draft) = view.draft.as_mut().filter(|_| view.turn == turn) else { return };
                match done {
                    Saved::Moved(now) => draft.moved = Some((now.version, now.by)),
                    // Typed on while it saved: the edit goes on from the version just written.
                    Saved::Done(note) if draft.words(cx) != saved => {
                        // A new note's edit is kept under its name from now on.
                        view.forget_edit(cx);
                        if let Some(draft) = &mut view.draft {
                            (draft.note, draft.was, draft.moved) = (Some((note.slug, note.version)), saved, None);
                        }
                        view.keep_edit(cx);
                    }
                    Saved::Done(note) => {
                        view.forget_edit(cx);
                        view.draft = None;
                        view.go(Page::Note(note.slug), cx);
                    }
                }
            },
            cx,
        );
    }

    /// Makes an older version the newest, unless someone wrote after `base`, the newest shown.
    fn restore(&mut self, slug: String, version: i64, base: i64, cx: &mut Context<Self>) {
        let turn = self.turn;
        self.act(
            move |notes| {
                let done = notes.revert(&slug, version, "you", Some(base));
                match (done, notes.read(&slug)?) {
                    (Err(_), Some(now)) if now.version != base => {
                        Err(format!("{} wrote v{} meanwhile, so nothing was restored.", who(&now.by), now.version))
                    }
                    (done, _) => done,
                }
            },
            move |view, note, cx| {
                if view.turn == turn {
                    view.go(Page::Note(note.slug), cx);
                }
            },
            cx,
        );
    }

    /// A comment on the words selected, or a reply to another. One at a time: what is typed in one is not dropped for it.
    fn write(&mut self, on: On, cx: &mut Context<Self>) {
        if !self.settled(cx) {
            return;
        }
        let hint = if matches!(on, On::Picked) { "Comment" } else { "Reply" };
        let field = cx.new(|cx| Text::new("", hint, 20., cx).focused());
        cx.subscribe(&field, |view, field, key: &Key, cx| match key {
            Key::Enter => {
                let text = field.read(cx).text().trim().to_owned();
                let Some((on, _)) = view.writing.as_ref().filter(|_| !text.is_empty()) else { return };
                let (on, picked, slug) = (on.clone(), view.selected.clone(), view.page.slug().unwrap_or_default().to_owned());
                view.act(
                    move |notes| {
                        let (quote, occurrence) = match on {
                            On::Comment(to) => (to.quote, to.occurrence),
                            On::Picked => {
                                // Found again in the note as it is now: it may have changed since it was read.
                                let note = notes.read(&slug)?.ok_or_else(|| format!("There is no note {slug} any more."))?;
                                let texts = page::shown(&page::blocks(notes::body_without_title(&note.body, &note.title)));
                                picked.ok_or(page::CHANGED)?.quote(&texts)?
                            }
                        };
                        notes.comment_at(&slug, &quote, occurrence, &text, "you")
                    },
                    move |view, _, _| {
                        if let Some((On::Picked, _)) = view.writing.take_if(|(_, open)| *open == field) {
                            view.selected = None;
                        }
                    },
                    cx,
                );
            }
            Key::Escape => {
                (view.writing, view.selected, view.problem) = (None, None, None);
                cx.notify();
            }
            _ => {}
        })
        .detach();
        self.writing = Some((on, field));
        self.problem = None;
        cx.notify();
    }

    /// The mouse let go: words are selected, or a click takes the selection back unless a comment is being written on it.
    fn drop_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        if !drag.is_empty() {
            self.selected = Some(drag);
        } else if !matches!(self.writing, Some((On::Picked, _))) {
            self.selected = None;
        }
        cx.notify();
    }

    fn menu_button(&self, which: Menu, name: &'static str, label: String, t: &Theme, cx: &Context<Self>) -> Div {
        let open = self.menu == Some(which);
        let button = link(name, name, t)
            .aria_expanded(open)
            .px(px(4.))
            .child(label)
            .child(icon!("down", t.t3).size(px(13.)))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.menu = (!open).then_some(which);
                cx.notify();
            }));
        let items = || match which {
            Menu::Place => self
                .places
                .iter()
                .enumerate()
                .map(|(i, place)| {
                    let to = place.clone();
                    let item = div().id(("place", i)).debug_selector(move || format!("notes-place-{i}"));
                    let item = item.on_click(cx.listener(move |view, _, _, cx| {
                        view.switch(to.clone(), cx);
                    }));
                    (place.name.clone(), *place == self.place, item)
                })
                .collect(),
            Menu::Sort => [("Last edited", false), ("Title", true)]
                .into_iter()
                .map(|(name, by_title)| {
                    let item = div().id(name).debug_selector(move || format!("notes-sort-{name}"));
                    let item = item.on_click(cx.listener(move |view, _, _, cx| {
                        (view.by_title, view.menu, view.picked) = (by_title, None, 0);
                        view.search.update(cx, |s, _| s.focus_on_open = true);
                        cx.notify();
                    }));
                    (name.to_owned(), by_title == self.by_title, item)
                })
                .collect(),
        };
        div().relative().flex_none().child(button).when(open, |d| {
            let menu = menu("notes-menu", items(), |view: &mut Self| view.menu = None, t, cx);
            d.child(div().absolute().top(px(26.)).when(which == Menu::Sort, |d| d.right_0()).child(menu))
        })
    }

    /// Where the page is: Notes › the note › Versions, and whose notes they are.
    pub(crate) fn crumbs(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let mut names: Vec<(&'static str, String, Option<Page>)> = vec![("Notes", "Notes".into(), Some(Page::List))];
        if self.draft.as_ref().is_some_and(|d| d.note.is_none()) {
            names.push(("new", "New Note".into(), None));
        } else if let Some(slug) = self.page.slug() {
            names.push(("crumb", self.title().unwrap_or(slug).to_owned(), Some(Page::Note(slug.to_owned()))));
        }
        if matches!(self.page, Page::Versions(..)) && self.draft.is_none() {
            names.push(("Versions", "Versions".into(), None));
        }
        let last = names.len() - 1;
        let mut bar = div().flex().min_w_0().items_center().text_size(px(13.5));
        for (i, (id, name, page)) in names.into_iter().enumerate() {
            let words = div().min_w_0().truncate().child(name);
            bar = if i == last {
                bar.child(words.debug_selector(|| "notes-here".into()))
            } else {
                let page = page.unwrap_or(Page::List);
                bar.child(link(id, id, t).min_w_0().text_color(t.t3).child(words).on_click(cx.listener(move |view, _, _, cx| {
                    view.go(page.clone(), cx);
                })))
                .child(div().flex_none().mx(px(6.)).text_color(t.t3).child("›"))
            };
        }
        let place = format!("{} · {}", self.place.name, mallee::places::this_host());
        let place = self.menu_button(Menu::Place, "place", place, t, cx);
        bar.child(place.ml(px(6.)).text_size(px(12.)))
    }

    /// The edit the app ended with, over the note it is of; a new note's over the list.
    fn offer(&self, cx: &Context<Self>) -> Option<Div> {
        let t = cx.global::<Theme>();
        let shelf = self.shelf.as_ref()?.as_ref().ok()?;
        let unsaved = shelf.unsaved.as_ref().filter(|_| self.draft.is_none())?;
        let words = match &self.page {
            Page::Versions(..) => return None,
            Page::Note(_) => {
                let now = self.note()?;
                let by = if now.version == unsaved.base { String::new() } else { format!(" {} wrote v{} since.", who(&now.by), now.version) };
                format!("Your edit of v{} was not saved.{by}", unsaved.base)
            }
            Page::List => match unsaved.words.title.as_str() {
                "" => "A new note was not saved.".into(),
                title => format!("The new note “{title}” was not saved."),
            },
        };
        Some(
            div()
                .debug_selector(|| "notes-unsaved".into())
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .px(px(20.))
                .py(px(8.))
                .border_b_1()
                .border_color(t.line)
                .text_size(px(13.))
                .text_color(t.t2)
                .child(div().flex_1().min_w_0().child(words))
                .child(action("Discard", t).child("Discard").on_click(cx.listener(|view, _, _, cx| view.discard(cx))))
                .child(primary("Continue", "Continue editing".into(), t).on_click(cx.listener(|view, _, _, cx| view.edit(cx)))),
        )
    }

    /// What can be done with the page.
    pub(crate) fn actions(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let bar = div().flex().flex_none().items_center().gap(px(4.));
        if self.draft.is_some() {
            return bar
                .child(action("Cancel", t).child("Cancel").on_click(cx.listener(|view, _, _, cx| {
                    view.forget_edit(cx);
                    (view.draft, view.problem) = (None, None);
                    if view.page == Page::List {
                        view.search.update(cx, |s, _| s.focus_on_open = true);
                    }
                    cx.notify();
                })))
                .child(primary("Save", "Save".into(), t).on_click(cx.listener(|view, _, _, cx| view.save(cx))));
        }
        match &self.page {
            Page::List if matches!(self.shelf, Some(Err(_))) => bar,
            Page::List => bar.child(
                action("New Note", t)
                    .child(icon!("compose", t.t2).size(px(14.)))
                    .child("New Note")
                    .on_click(cx.listener(|view, _, _, cx| view.edit(cx))),
            ),
            Page::Note(_) if self.note().is_none() => bar,
            Page::Note(_) => bar.child(
                action("Edit", t)
                    .child(icon!("pencil", t.t2).size(px(14.)))
                    .child("Edit")
                    .on_click(cx.listener(|view, _, _, cx| view.edit(cx))),
            ),
            Page::Versions(slug, _) => {
                let note = Page::Note(slug.clone());
                bar.child(action("Done", t).child("Done").on_click(cx.listener(move |view, _, _, cx| view.go(note.clone(), cx))))
            }
        }
    }

    fn library(&self, t: &Theme, cx: &Context<Self>) -> Div {
        let find = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(40.))
            .mb(px(16.))
            .gap(px(9.))
            .border_b_1()
            .border_color(t.line2)
            .text_size(px(16.))
            .line_height(px(21.))
            .child(icon!("search", t.t2).size(px(16.)))
            .child(div().relative().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(self.search.clone()))
            .child(
                self.menu_button(Menu::Sort, "sort", if self.by_title { "Title" } else { "Last edited" }.into(), t, cx)
                    .text_size(px(13.)),
            );
        let page = div().w_full().max_w(px(798.)).mx_auto().mt(px(54.)).pb(px(36.)).child(find);
        let shelf = match &self.shelf {
            Some(Ok(shelf)) => shelf,
            Some(Err(error)) => return page.child(message(error.clone(), t)),
            None => return page.child(message("Reading notes…", t)),
        };
        let notes = self.listed();
        if notes.is_empty() {
            let none = if self.query.trim().is_empty() { "No notes yet." } else { "No matches." };
            return page.child(message(none, t));
        }
        let (now, last) = (Zoned::now(), notes.len() - 1);
        let hover = t.hov;
        page.children(notes.into_iter().enumerate().map(|(i, note)| {
            let on = i == self.picked;
            let said = shelf.comments.iter().filter(|c| c.slug == note.slug).count();
            let slug = note.slug.clone();
            div()
                .id(("note", i))
                .debug_selector(move || format!("notes-row-{i}"))
                .role(Role::ListBoxOption)
                .aria_label(title(note).to_owned())
                .aria_selected(on)
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(12.))
                .mx(px(-14.))
                .px(px(14.))
                .h(px(ROW))
                .relative()
                .rounded(px(8.))
                .text_size(px(13.))
                .line_height(px(21.))
                .text_color(t.t2)
                .when(on, |r| r.bg(t.sel))
                .when(!on, |r| r.hover(move |s| s.bg(hover)))
                .when(!on && i < last, |r| {
                    r.child(div().absolute().left(px(14.)).right(px(14.)).bottom_0().h(px(1.)).bg(t.line))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .mb(px(3.))
                                .truncate()
                                .text_size(px(17.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.t1)
                                .child(title(note).to_owned()),
                        )
                        .child(div().min_h(px(21.)).truncate().text_size(px(14.)).child(note.summary.clone())),
                )
                .child(div().flex().flex_none().w(px(46.)).items_center().gap(px(5.)).when(said > 0, |d| {
                    d.child(icon!("comment", t.t2).size(px(13.))).child(said.to_string())
                }))
                .child(credit(&note.by, t).flex_none().w(px(80.)))
                .child(div().flex_none().w(px(96.)).text_right().child(page::when(note.at, &now, false)))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.picked = i;
                    view.go(Page::Note(slug.clone()), cx);
                }))
        }))
        .child(
            div()
                .flex()
                .mt(px(16.))
                .justify_end()
                .text_size(px(12.5))
                .text_color(t.t2)
                .child(link("open", "open", t).px(px(6.)).child("↩").child("Open note").on_click(cx.listener(|view, _, _, cx| view.open_picked(cx)))),
        )
    }

    /// Whether there is room beside the text.
    fn wide(&self) -> bool {
        self.width.get() >= px(1000.)
    }

    /// The text's column, set off to the left when there is room for what goes beside it.
    fn column(&self, t: &Theme, cx: &gpui::App) -> Div {
        div()
            .relative()
            .w_full()
            .max_w(px(666.))
            .when(self.wide(), |d| d.left(px(-108.)))
            .mx_auto()
            .mt(px(53.))
            .pb(px(60.))
            .text_size(prose(17., cx))
            .line_height(prose(26., cx))
            .text_color(t.t1)
    }

    fn heading(&self, note: &Note) -> Div {
        div()
            .mb(px(7.))
            .text_size(px(28.))
            .line_height(px(35.))
            .font_weight(FontWeight::SEMIBOLD)
            .debug_selector(|| "notes-title".into())
            .child(title(note).to_owned())
    }

    /// Comments on the same words: beside them when there is room, else under them.
    fn card(&self, talk: &Talk, t: &Theme, cx: &Context<Self>) -> Div {
        let first = &talk.comments[0];
        let id = first.id;
        let now = Zoned::now();
        let card = div()
            .debug_selector(move || format!("notes-talk-{id}"))
            .border_l_2()
            .border_color(t.tint)
            .pl(px(15.))
            .py(px(1.))
            .mb(px(12.))
            .text_size(px(14.))
            .line_height(px(20.))
            .when(talk.at.is_none() && !first.quote.is_empty(), |d| {
                d.child(div().text_color(t.t3).child(format!("On words no longer here: “{}”", first.quote)))
            })
            .children(talk.comments.iter().map(|c| {
                div()
                    .mb(px(6.))
                    .child(
                        div()
                            .flex()
                            .mb(px(5.))
                            .gap(px(7.))
                            .text_size(px(13.))
                            .child(credit(&c.by, t).font_weight(FontWeight::MEDIUM))
                            .child(div().flex_none().text_color(t.t2).child(page::when(c.at, &now, false))),
                    )
                    .child(c.text.clone())
            }));
        if let Some((_, field)) = self.writing.as_ref().filter(|(on, _)| matches!(on, On::Comment(to) if to.id == id)) {
            return card.child(div().relative().py(px(4.)).border_b_1().border_color(t.line2).child(field.clone()));
        }
        let ids: Vec<i64> = talk.comments.iter().map(|c| c.id).collect();
        let to = first.clone();
        card.child(
            div()
                .flex()
                .gap(px(10.))
                .ml(px(-4.))
                .text_size(px(13.))
                .child(
                    link(("reply", id as usize), "reply", t)
                        .px(px(4.))
                        .child("Reply…")
                        .on_click(cx.listener(move |view, _, _, cx| view.write(On::Comment(to.clone()), cx))),
                )
                .child(link(("resolve", id as usize), "resolve", t).px(px(4.)).child("Resolve").on_click(cx.listener(
                    move |view, _, _, cx| {
                        let ids = ids.clone();
                        // One an agent resolved meanwhile is done already.
                        let resolve = move |notes: &mut Notes| {
                            let open = notes.comments(None)?;
                            open.iter().filter(|c| ids.contains(&c.id)).try_for_each(|c| notes.resolve(c.id))
                        };
                        view.act(resolve, |_, _, _| {}, cx);
                    },
                ))),
        )
    }

    /// Beside the words selected, as the comments are: Comment, its field, or why they can't have one.
    fn new_card(&self, picked: &Picked, texts: &[String], t: &Theme, cx: &Context<Self>) -> Div {
        let card = div()
            .debug_selector(|| "notes-new-comment".into())
            .border_l_2()
            .border_color(t.tint)
            .pl(px(15.))
            .py(px(1.))
            .mb(px(12.))
            .text_size(px(14.))
            .line_height(px(20.));
        let why = picked.place(texts).err();
        let card = card.children(why.map(|why| div().debug_selector(|| "notes-why-not".into()).text_color(t.t2).child(why)));
        match &self.writing {
            Some((On::Picked, field)) => card.child(div().relative().py(px(4.)).border_b_1().border_color(t.line2).child(field.clone())),
            _ if why.is_some() => card,
            _ => card.child(
                div().flex().ml(px(-4.)).text_size(px(13.)).child(
                    link("comment", "comment", t)
                        .px(px(4.))
                        .child(icon!("comment", t.t2).size(px(13.)))
                        .child("Comment")
                        .child(div().text_color(t.t3).child("C"))
                        .on_click(cx.listener(|view, _, _, cx| view.write(On::Picked, cx))),
                ),
            ),
        }
    }

    /// A block whose words can be selected with the mouse, by where they are laid out; code and tables only say they can't.
    fn selectable(&self, i: usize, block: Div, layout: Option<TextLayout>, texts: &[String], cx: &Context<Self>) -> Div {
        let said = layout.is_some().then(|| texts[i].clone());
        let (start, text) = (layout.clone(), texts[i].clone());
        let at = |layout: &Option<TextLayout>, text: &str, e| {
            layout.as_ref().map_or(0, |l| text.floor_char_boundary(l.index_for_position(e).unwrap_or_else(|i| i)))
        };
        block
            .debug_selector(move || format!("notes-block-{i}"))
            .when(layout.is_some(), |d| d.cursor_text())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, e: &gpui::MouseDownEvent, _, cx| {
                    let from = (i, at(&start, said.as_deref().unwrap_or_default(), e.position));
                    view.drag = Some(Picked { from, to: from, said: said.clone() });
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |view, e: &gpui::MouseMoveEvent, _, cx| {
                if let Some(drag) = view.drag.as_mut().filter(|_| e.pressed_button == Some(MouseButton::Left)) {
                    // Any drag in code is one to answer.
                    drag.to = (i, if layout.is_some() { at(&layout, &text, e.position) } else { 1 });
                    cx.notify();
                }
            }))
    }

    fn article(&self, note: &Note, comments: &[Comment], t: &Theme, cx: &Context<Self>) -> Div {
        let blocks = page::blocks(notes::body_without_title(&note.body, &note.title));
        let texts = page::shown(&blocks);
        let own = comments.iter().filter(|c| c.slug == note.slug).cloned().collect();
        let (placed, loose): (Vec<Talk>, Vec<Talk>) = page::talks(&blocks, own).into_iter().partition(|t| t.at.is_some());
        let versions = Page::Versions(note.slug.clone(), None);
        let dot = || div().child("·");
        let meta = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .mb(px(31.))
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(t.t2)
            .child(note.slug.clone())
            .when(!note.by.is_empty(), |d| d.child(dot()).child(credit(&note.by, t)))
            .when(note.version > 0, |d| {
                d.child(dot()).child(
                    link("versions", "versions", t)
                        .child(format!("v{}", note.version))
                        .child(icon!("down", t.t2).size(px(13.)))
                        .on_click(cx.listener(move |view, _, _, cx| view.go(versions.clone(), cx))),
                )
            });
        let mut article = self.column(t, cx).child(self.heading(note)).child(meta);
        // Cards beside neighbouring blocks would run into each other: they stack from the first.
        let mut beside: Vec<(usize, Vec<Option<&Talk>>)> = vec![];
        let mut on: Vec<(usize, Option<&Talk>)> = placed.iter().filter_map(|talk| Some((talk.at.as_ref()?.0, Some(talk)))).collect();
        // The words selected have a card too (None), once the mouse is let go.
        let picked = self.selected.as_ref().filter(|_| self.drag.is_none());
        on.extend(picked.map(|p| (p.place(&texts).map_or(p.from.0.min(blocks.len().saturating_sub(1)), |at| at.0), None)));
        let selected = self.drag.as_ref().or(self.selected.as_ref());
        on.sort_by_key(|(i, _)| *i);
        let mut last = 0;
        for (i, talk) in on {
            match beside.last_mut() {
                Some((at, talks)) if i == *at || self.wide() && i <= last + 2 => talks.push(talk),
                _ => beside.push((i, vec![talk])),
            }
            last = i;
        }
        for (i, block) in blocks.iter().enumerate() {
            let mut marks: Vec<_> = placed.iter().filter_map(|t| t.at.clone()).filter(|at| at.0 == i).map(|at| at.1).collect();
            marks.extend(selected.and_then(|p| p.within(i, &texts)));
            let (block, layout) = self::block(block, &marks, self.mono, t, cx);
            let mut row = div().relative().child(self.selectable(i, block, layout, &texts, cx));
            if let Some((_, talks)) = beside.iter().find(|(at, _)| *at == i) {
                let cards = div().children(talks.iter().filter_map(|talk| match talk {
                    Some(talk) => Some(self.card(talk, t, cx)),
                    None => picked.map(|picked| self.new_card(picked, &texts, t, cx)),
                }));
                row = row.child(if self.wide() {
                    cards.absolute().top_0().left(px(666. + 55.)).w(px(205.))
                } else {
                    cards.mb(px(16.))
                });
            }
            article = article.child(row);
        }
        article.children(loose.iter().map(|talk| self.card(talk, t, cx).mt(px(16.))))
    }

    fn versions(&self, note: &Note, shelf: &Shelf, t: &Theme, cx: &Context<Self>) -> Div {
        let info = |text: String| div().mb(px(28.)).text_size(px(13.)).line_height(px(20.)).text_color(t.t2).child(text);
        let picked = shelf.old.as_ref().map(|(v, _)| *v);
        let now = Zoned::now();
        let shown = if self.all_versions { usize::MAX } else { SHOWN };
        let rail = div()
            .text_size(px(13.5))
            .line_height(px(20.))
            .child(div().mt(px(6.)).mb(px(10.)).text_size(px(13.)).text_color(t.t2).child("Versions"))
            .children(shelf.history.iter().take(shown).map(|(version, by, at)| {
                let (version, current) = (*version, *version == note.version);
                let slug = note.slug.clone();
                let (on, hover) = (picked == Some(version), t.hov);
                div()
                    .id(("version", version as usize))
                    .debug_selector(move || format!("notes-v{version}"))
                    .role(Role::Button)
                    .aria_label(format!("Version {version}"))
                    .aria_selected(on)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .mx(px(-10.))
                    .my(px(2.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(7.))
                    .when(on, |r| r.bg(t.sel))
                    .when(!on, |r| r.hover(move |s| s.bg(hover)))
                    .child(div().flex_none().min_w(px(31.)).child(format!("v{version}")))
                    .child(credit(by, t).flex_1())
                    .child(div().flex_none().text_size(px(12.5)).text_color(t.t2).child(if current {
                        "Current".into()
                    } else {
                        page::when(*at, &now, true)
                    }))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let slug = slug.clone();
                        view.go(if current { Page::Note(slug) } else { Page::Versions(slug, Some(version)) }, cx);
                    }))
            }))
            .when(shelf.history.len() > shown, |rail| {
                rail.child(
                    link("Earlier", "Earlier", t)
                        .mt(px(16.))
                        .text_size(px(13.))
                        .child("Earlier")
                        .child(icon!("chev", t.t2).size(px(13.)))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.all_versions = true;
                            cx.notify();
                        })),
                )
            });
        let mut column = self.column(t, cx).child(self.heading(note));
        if let Some((old, changed)) = &shelf.old {
            let count = match changed.len() {
                0 => "nothing in its text".into(),
                1 => "1 passage".into(),
                n => format!("{n} passages"),
            };
            column = column.child(info(format!("Changes from v{old} to v{}  ·  {count}", note.version)));
            let mut heading = "";
            for change in changed {
                if change.heading != heading {
                    heading = &change.heading;
                    column = column.child(
                        div().mt(px(32.)).mb(px(13.)).text_size(px(18.)).line_height(px(25.)).font_weight(FontWeight::SEMIBOLD).child(heading.to_owned()),
                    );
                }
                let sides = [(&change.old, *old, t.del, t.delt), (&change.new, note.version, t.add, t.addt)];
                column = column.children(sides.into_iter().filter_map(|(text, version, wash, ink)| {
                    Some(
                        div()
                            .flex()
                            .my(px(3.))
                            .py(px(7.))
                            .pl(px(13.))
                            .border_l_2()
                            .border_color(ink)
                            .bg(linear_gradient(90., linear_color_stop(wash, 0.), linear_color_stop(wash.opacity(0.), 1.)))
                            .text_size(px(16.5))
                            .line_height(px(25.))
                            .child(div().flex_none().w(px(42.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(ink).child(format!("v{version}")))
                            .child(div().flex_1().min_w_0().child(thread::marked(text.as_ref()?, &[], t, self.mono))),
                    )
                }));
            }
            let (slug, old, base) = (note.slug.clone(), *old, note.version);
            column = column.child(
                div()
                    .flex()
                    .items_center()
                    .mt(px(33.))
                    .pt(px(17.))
                    .gap(px(20.))
                    .border_t_1()
                    .border_color(t.line)
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(t.t2)
                    .child(div().flex_1().min_w_0().child(format!("Restoring v{old} makes a new copy. You can still open v{} in Versions.", note.version)))
                    .child(
                        primary("restore", format!("Restore as v{}", base + 1), t)
                            .on_click(cx.listener(move |view, _, _, cx| view.restore(slug.clone(), old, base, cx))),
                    ),
            );
        } else if shelf.history.len() == 1 {
            column = column.child(info("This is its only version.".into()));
        }
        column.child(if self.wide() { rail.absolute().top_0().left(px(666. + 55.)).w(px(214.)) } else { rail.mt(px(36.)).px(px(10.)) })
    }

    fn editor(&self, draft: &Draft, t: &Theme, cx: &Context<Self>) -> Div {
        let slug = match &draft.note {
            Some((slug, version)) => format!("{slug}  ·  from v{version}"),
            None => match draft.title.read(cx).text().trim() {
                "" => String::new(),
                title => notes::slugify(title),
            },
        };
        self.column(t, cx)
            .child(div().relative().mb(px(7.)).text_size(px(28.)).line_height(px(35.)).font_weight(FontWeight::SEMIBOLD).child(draft.title.clone()))
            .child(div().min_h(px(20.)).mb(px(12.)).text_size(px(13.)).line_height(px(20.)).text_color(t.t2).child(slug))
            .child(div().relative().mb(px(19.)).pb(px(12.)).border_b_1().border_color(t.line).text_size(px(14.)).line_height(px(21.)).text_color(t.t2).child(draft.summary.clone()))
            .when_some(draft.moved.clone(), |d, (version, by)| {
                d.child(
                    div()
                        .debug_selector(|| "notes-moved".into())
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .mb(px(16.))
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .text_color(t.wait)
                        .child(div().flex_1().min_w_0().child(format!("{} wrote v{version} while you were editing. Your edit is kept here; v{version} stays in Versions.", who(&by))))
                        .child(primary("over", format!("Save as v{}", version + 1), t).on_click(cx.listener(move |view, _, _, cx| view.save_over(Some(version), cx)))),
                )
            })
            .child(div().relative().child(draft.body.clone()))
    }

    fn content(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = cx.global::<Theme>().clone();
        if let Some(draft) = &self.draft {
            let page = list(draft.list.clone(), cx.processor(move |view, _, _, cx| match &view.draft {
                Some(draft) => div().px(px(36.)).child(view.editor(draft, &t, cx)).into_any_element(),
                None => div().into_any_element(),
            }));
            return page.size_full().into_any_element();
        }
        let page = div().id("notes-page").size_full().px(px(36.)).overflow_y_scroll().track_scroll(&self.scroll);
        let page = page.when(matches!(self.page, Page::Note(_)), |page| {
            page.track_focus(&self.focus)
                .on_mouse_up(MouseButton::Left, cx.listener(|view, _, _, cx| view.drop_drag(cx)))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|view, _, _, cx| view.drop_drag(cx)))
                .on_key_down(cx.listener(|view, e: &gpui::KeyDownEvent, window, cx| {
                    // Not what is typed in a comment on the page.
                    if view.selected.is_none() || e.keystroke.modifiers.modified() || !view.focus.is_focused(window) {
                        return;
                    }
                    match e.keystroke.key.as_str() {
                        "c" => view.write(On::Picked, cx),
                        "escape" if view.writing.is_none() => view.selected = None,
                        _ => return,
                    }
                    cx.stop_propagation();
                    cx.notify();
                }))
        });
        let page = page.when(matches!(self.page, Page::Versions(..)), |page| {
            page.track_focus(&self.focus).on_key_down(cx.listener(|view, e: &gpui::KeyDownEvent, _, cx| {
                let by = match e.keystroke.key.as_str() {
                    _ if e.keystroke.modifiers.modified() => return,
                    "up" => -1,
                    "down" => 1,
                    _ => return,
                };
                cx.stop_propagation();
                view.step_version(by, cx);
            }))
        });
        let body = match (&self.shelf, &self.page) {
            (_, Page::List) => self.library(&t, cx),
            (None, _) => message("Reading the note…", &t),
            (Some(Err(error)), _) => message(error.clone(), &t),
            (Some(Ok(shelf)), page) => match (self.note(), page) {
                (None, _) => message(format!("There is no note {} here.", page.slug().unwrap_or_default()), &t),
                (Some(note), Page::Versions(..)) => self.versions(note, shelf, &t, cx),
                (Some(note), _) => self.article(note, &shelf.comments, &t, cx),
            },
        };
        page.child(body).into_any_element()
    }
}

impl Render for NotesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A version is read when it is on screen: a page kept behind another one, or an edit, does not read it.
        if let (None, Some(Ok(shelf)), Some(dir)) = (&self.draft, &mut self.shelf, &self.dir)
            && let Some((slug, version)) = shelf.unseen.take_if(|(slug, _)| self.page.slug() == Some(slug))
        {
            let dir = dir.clone();
            cx.background_spawn(async move { Notes::open(&dir)?.seen(&slug, version) }).detach();
        }
        if std::mem::take(&mut self.focus_page) {
            window.focus(&self.focus.clone(), cx);
        }
        let content = self.content(cx);
        let t = cx.global::<Theme>();
        let (width, view) = (self.width.clone(), cx.entity());
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(".SystemUIFont")
            .text_color(t.t1)
            .when(self.menu.is_some(), |d| {
                d.capture_key_down(cx.listener(|view, e: &gpui::KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        view.menu = None;
                        cx.notify();
                    }
                }))
            })
            .when(self.tab, |d| {
                let versions = matches!(self.page, Page::Versions(..)) && self.draft.is_none();
                let place = if versions { "Versions" } else { "" };
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(px(36.))
                        .pl(px(19.))
                        .pr(px(14.))
                        .border_b_1()
                        .border_color(t.line)
                        .text_size(px(12.5))
                        .text_color(t.t2)
                        .child(div().flex_1().child(place))
                        .child(self.actions(cx)),
                )
            })
            .when_some(self.problem.clone(), |d, problem| {
                d.child(
                    div()
                        .debug_selector(|| "notes-problem".into())
                        .id("problem")
                        .role(Role::Alert)
                        .flex_none()
                        .px(px(20.))
                        .py(px(8.))
                        .border_b_1()
                        .border_color(t.line)
                        .text_size(px(13.))
                        .text_color(t.fail)
                        .child(problem),
                )
            })
            .children(self.offer(cx))
            .child(
                div().relative().flex_1().min_h_0().child(content).child(
                    canvas(
                        move |bounds, _, cx| {
                            if width.replace(bounds.size.width) != bounds.size.width {
                                // Laid out for another width: once more, when this frame is done.
                                cx.defer(move |cx| view.update(cx, |_, cx| cx.notify()));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                ),
            )
    }
}

impl Shell {
    fn note_places(&self) -> Vec<Place> {
        let projects = self.data.iter().flat_map(|d| &d.projects);
        projects.map(|p| Place { name: p.name().to_owned(), root: Some(p.root.clone().into()) }).chain([Place::yours()]).collect()
    }

    /// The sidebar's Notes: the project's list, or the page left open there. From the place itself, back to the list.
    pub(crate) fn open_notes(&mut self, cx: &mut Context<Self>) {
        let project = self.data.as_ref().and_then(|d| d.projects.get(self.project));
        let place = project.map_or_else(Place::yours, |p| Place { name: p.name().to_owned(), root: Some(p.root.clone().into()) });
        self.leave_designs(cx);
        let view = self.notes.get_or_insert_with(|| {
            let view = cx.new(|cx| NotesView::new(place.clone(), None, cx));
            cx.observe(&view, |shell, _, cx| shell.keep_place(cx)).detach();
            view
        });
        (self.page, self.machines) = (None, None);
        let here = std::mem::replace(&mut self.in_notes, true);
        view.update(cx, |v, cx| {
            if v.home != place.root {
                // Another project than last time: its notes, once an edit left open is saved or cancelled.
                let home = place.root.clone();
                if v.switch(place, cx) {
                    v.home = home;
                }
            } else if here {
                v.go(Page::List, cx);
            } else {
                v.take_keyboard(cx);
            }
        });
        cx.notify();
    }

    /// The notes open when the app last ended, where their project is still here.
    pub(crate) fn resume_notes(&mut self, root: Option<PathBuf>, slug: Option<String>, cx: &mut Context<Self>) {
        self.open_notes(cx);
        let place = self.note_places().into_iter().find(|p| p.root == root);
        if let Some((view, place)) = self.notes.clone().zip(place) {
            view.update(cx, |v, cx| {
                v.switch(place, cx);
                if let Some(slug) = slug {
                    v.go(Page::Note(slug), cx);
                }
            });
        }
    }

    /// The place shown in the title bar and the page, when it is open.
    pub(crate) fn notes_place(&mut self, cx: &mut Context<Self>) -> Option<Entity<NotesView>> {
        let view = self.notes.clone().filter(|_| self.in_notes)?;
        let places = self.note_places();
        view.update(cx, |v, _| v.places = places);
        Some(view)
    }

    /// A note tab's view, made when the tab is first shown.
    pub(crate) fn note_view(&mut self, slug: &str, cx: &mut Context<Self>) -> Option<Entity<NotesView>> {
        // The project's, as the right sidebar and ⌘K list them: the thread may run in a repository inside it.
        let root = self.checkout().map(|(root, _)| PathBuf::from(root));
        let tabs = self.tabs.get_mut(self.selected.as_ref()?)?;
        let tab = Tab::Note(slug.to_owned());
        if let Some(view) = tabs.notes.get(&tab) {
            return Some(view.clone());
        }
        let place = Place { name: String::new(), root: Some(root?) };
        let view = cx.new(|cx| NotesView::new(place, Some(slug.to_owned()), cx));
        cx.observe(&view, |_, _, cx| cx.notify()).detach();
        tabs.notes.insert(tab, view.clone());
        Some(view)
    }

    /// A tab's name: a note's is its title once it has been read.
    pub(crate) fn tab_label(&self, tab: &Tab, cx: &gpui::App) -> String {
        let view = self.current_tabs().and_then(|t| t.notes.get(tab));
        view.and_then(|v| v.read(cx).title().map(str::to_owned)).unwrap_or_else(|| tab.label())
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl Shell {
    /// `MALLEE_DESKTOP_OPEN=notes`: opens Notes and does what `MALLEE_DESKTOP_KEYS` says, one step a second:
    /// "edit", "save", "versions", "list", "pick:words" (selects them), "comment", "type:words" or "key:down". Then saves `MALLEE_DESKTOP_SHOT`
    /// where gpui can render to an image, or waits to be grabbed, and quits.
    pub(crate) fn proof_notes(&mut self, cx: &mut Context<Self>) -> bool {
        if std::env::var("MALLEE_DESKTOP_OPEN").as_deref() != Ok("notes") {
            return false;
        }
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(Duration::from_millis(ms));
            let window = cx.update(|cx| cx.windows()[0]);
            wait(1500).await;
            this.update(cx, |s, cx| s.open_notes(cx)).ok();
            wait(1500).await;
            for step in std::env::var("MALLEE_DESKTOP_KEYS").unwrap_or_default().split(';').filter(|s| !s.is_empty()) {
                let view = this.read_with(cx, |s, _| s.notes.clone()).ok().flatten();
                let Some(view) = view else { break };
                let press = |cx: &mut gpui::AsyncApp, key: &str| {
                    let stroke = gpui::Keystroke::parse_with_os(key, cx.update(|cx| cx.platform_info().os)).expect("key");
                    window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke, cx)).ok();
                };
                match step.split_once(':') {
                    Some(("type", words)) => {
                        for c in words.chars() {
                            press(cx, &if c == ' ' { "space".into() } else { c.to_string() });
                            wait(40).await;
                        }
                    }
                    Some(("key", key)) => press(cx, key),
                    Some(("pick", words)) => view.update(cx, |v, cx| {
                        let note = v.note().expect("a note");
                        let texts = page::shown(&page::blocks(notes::body_without_title(&note.body, &note.title)));
                        let (i, at) = texts.iter().enumerate().find_map(|(i, t)| Some((i, t.find(words)?))).expect("its words");
                        v.selected = Some(Picked { from: (i, at), to: (i, at + words.len()), said: Some(texts[i].clone()) });
                        cx.notify();
                    }),
                    _ => view.update(cx, |v, cx| match step {
                        "versions" => v.go(Page::Versions(v.page.slug().unwrap_or_default().to_owned(), None), cx),
                        "edit" => v.edit(cx),
                        "save" => v.save(cx),
                        "comment" => v.write(On::Picked, cx),
                        "list" => v.go(Page::List, cx),
                        step => eprintln!("no step {step}"),
                    }),
                }
                wait(1000).await;
            }
            window
                .update(cx, |_, w, cx| {
                    w.draw(cx).clear(cx);
                    if let (Ok(image), Some(path)) = (w.render_to_image(), std::env::var_os("MALLEE_DESKTOP_SHOT")) {
                        image.save(path).expect("save");
                    }
                })
                .ok();
            eprintln!("ready");
            wait(9000).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests;
