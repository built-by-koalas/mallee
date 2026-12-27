//! Pages that stand in the thread's place, under the tab line and beside the sidebar: the one place they are
//! hooked in. Each is a file of its own in pages/, whose `open` says nothing until it is written: what its row or
//! command did before is done then. A page draws, takes keys, clicks and pastes, and keeps its own words.
#![allow(dead_code)] // until every page is written
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::App;
use crate::tabs::Tab;

mod apps;
pub(crate) mod builder;
mod designs;
pub mod factory;
mod inbox;
mod machines;
mod notes;
mod settings;
mod sign_in;
mod team;
mod usage;
mod welcome;
mod worktrees;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// every question that waits, on every machine: ⌃L and its row come here; ⌃L on it goes to the next that waits
    Inbox,
    /// a new factory run set up, previewed and started
    Factory,
    /// one run, by its id
    Run(String),
    Notes,
    /// one note by its slug, at a version
    Note(String, Option<u64>),
    Designs,
    Machines,
    Settings,
    /// first start
    Welcome,
    SignIn,
    /// the team's threads on its relay
    Team,
    /// all worktrees of a project across machines
    Worktrees(String),
    /// plan limits and token counts at API rates
    Apps,
    Builder,
    Usage,
}

impl Kind {
    /// The sign and name on its tab: the sidebar's sign where it has a row there.
    pub(super) fn tab(&self) -> (&'static str, &str) {
        match self {
            Kind::Inbox => ("⌸", "Inbox"),
            Kind::Factory => ("⚙", "Factory"),
            Kind::Run(id) => ("⚙", id),
            Kind::Notes => ("≡", "Notes"),
            Kind::Note(slug, _) => ("≡", slug),
            Kind::Designs => ("⧉", "Designs"),
            Kind::Machines => ("⌂", "Machines"),
            Kind::Settings => ("", "Settings"),
            Kind::Welcome => ("⚇", "Welcome"),
            Kind::SignIn => ("⚇", "Mallee Relay · Sign in"),
            Kind::Team => ("◇", "Team"),
            Kind::Worktrees(_) => ("⑂", "Worktrees"),
            Kind::Builder => ("▦", "App builder"),
            Kind::Apps => ("▦", "Apps"),
            Kind::Usage => ("", "Usage"),
        }
    }
}

/// What a page did with a key or a click. Where it leads somewhere else it only says so: the app has it keep its
/// words first, and where that fails nothing opens and the page stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    Kept,
    /// not one of its own: Esc closes it then, ⌃K searches, and nothing reaches the thread's message box behind it
    Passed,
    Closed,
    /// another page in its place
    Open(Kind),
    RemoteNew(String),
    /// a sub's thread, by its pane while that lives, else its conversation in its folder
    Thread { pane: String, conversation: String, folder: String },
    /// An agent's own terminal, by its pane: of this computer, or `at` another as `mallee go` names it (tree@machine)
    Terminal { at: Option<String>, pane: String },
    /// Review in a checkout, at the review of this name and no other
    Review { checkout: PathBuf, slug: String },
}

pub trait Page {
    /// Under the tab line and over the hint line, `area` wide and high; its clicks with `view::hit` as Hit::Page(n), n its own.
    fn draw(&mut self, app: &App, frame: &mut Frame, area: Rect);
    /// A top line of its own in place of the tabs, `area` high with the rule and the blank row under it: true where it
    /// drew one, or wants none. It still says how to get back (Esc); its clicks are Hit::Page, as `draw`'s are.
    /// view::rule_under_tabs draws the rule, view::right_button the ◨ and gives the width left of it.
    fn top(&mut self, _app: &App, _frame: &mut Frame, _area: Rect) -> bool { false }
    /// The last row: its keys at the left (`keys`), who it is about at the right. What it says in the note to a key,
    /// click or paste stands there instead, till the next one.
    fn hints(&self, app: &App) -> (Line<'static>, Line<'static>) { (keys(app, &[("esc", "back")]), Line::default()) }
    /// The name on its tab, where its kind doesn't say it: a run's title, the design shown. From memory, as it draws.
    fn title(&self) -> Option<String> { None }
    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did;
    fn click(&mut self, _app: &mut App, _n: u32) -> Did { Did::Kept }
    fn scroll(&mut self, _app: &mut App, _down: bool) {}
    fn paste(&mut self, app: &mut App, _text: &str) { app.session.note = "Nothing here takes a paste".into(); }
    /// Once a turn of the screen's loop while it is shown: what its own threads have read since. Whether to draw
    /// again, and where it leads now. That is followed only while the page has the keys, so it says it again each time.
    fn tick(&mut self, _app: &mut App) -> (bool, Did) { (false, Did::Kept) }
    fn streaming(&self) -> bool { false }
    /// Words here that are not yet kept anywhere: mallee does not end by itself meanwhile.
    fn unsaved(&self) -> bool { false }
    /// Before it goes: its words are kept (drafts::keep), so that they are there again. false, with a note that
    /// says why, where that failed: it stays.
    fn leave(&mut self, _app: &mut App) -> bool { true }
    /// The checkout the right sidebar shows beside it, where that is not the thread's behind it. From memory: it is
    /// asked while drawing.
    fn checkout(&self, _app: &App) -> Option<PathBuf> { None }
    /// Its frame has been written out: each moment before a key counts is moved by `seen` (App::on_screen).
    fn on_screen(&mut self, _seen: &dyn Fn(Instant) -> Instant) {}
    #[cfg(test)]
    fn clock(&self) -> Option<Instant> { None }
}

/// The pages a key answers from, each with something to answer and its clock not yet started.
#[cfg(test)]
pub(crate) fn asking() -> [(&'static str, Kind, fn() -> Box<dyn Page>); 4] {
    // (made after the app they are opened in, as a page and its news are)
    [("the Inbox page", Kind::Inbox, inbox::sample), ("a factory's question", Kind::Run("0a1b2c3d".into()), || factory::sample(false)),
        ("its choice", Kind::Run("0a1b2c3d".into()), || factory::sample(true)), ("the team page", Kind::Team, team::sample)]
}

impl App {
    pub(super) fn make_page(&mut self, kind: &Kind) -> Option<Box<dyn Page>> {
        match kind {
            Kind::Inbox => inbox::open(self),
            Kind::Factory => factory::open(self, None),
            Kind::Run(id) => factory::open(self, Some(id)),
            Kind::Notes => notes::open(self, None),
            Kind::Note(slug, version) => notes::open(self, Some((slug, *version))),
            Kind::Designs => designs::open(self),
            Kind::Machines => machines::open(self),
            Kind::Settings => settings::open(self),
            Kind::Welcome => welcome::open(self),
            Kind::SignIn => sign_in::open(self),
            Kind::Team => team::open(self),
            Kind::Worktrees(project) => worktrees::open(self, project),
            Kind::Builder => builder::open(self),
            Kind::Apps => apps::open(self),
            Kind::Usage => usage::open(self),
        }
    }

    /// Shows a page. false where it is not written yet, or where the one shown would not go.
    pub(super) fn open_page(&mut self, kind: &Kind) -> bool {
        // first, as the one that opens may read what this one writes as it goes
        if !self.leave_page() { return true; }
        let Some(page) = self.make_page(kind) else { return false };
        if !self.clear_for_page() { return true; }
        if self.dash { self.toggle_dash(); }
        self.overlay = crate::Overlay::None;
        self.left_at = None;
        // (a shell beside the thread had the keys)
        self.tabs.typing = None;
        self.page = Some((kind.clone(), page));
        if self.on_inbox() { self.sync_watch(); }
        self.session.dirty = true;
        true
    }

    /// What is beside the thread goes before a page takes its place. false, with a note, while a comment is written there
    /// or in a tab: nobody would see it under the page.
    fn clear_for_page(&mut self) -> bool {
        if self.mid_comment() { return false; }
        // (the right sidebar showed the thread's checkout, or another page's)
        self.close_right();
        // a review of ⌃R has no sidebar to close with: it would be drawn beside the page, and take its clicks
        if self.split_review() { self.put_away_review(); }
        true
    }

    /// The page goes, its words kept. false where it stays, and says why.
    pub(super) fn leave_page(&mut self) -> bool {
        let Some((kind, mut page)) = self.page.take() else { return true };
        let goes = page.leave(self);
        if !goes { self.page = Some((kind, page)); } else {
            self.close_right_of_page();
            // (the agents' screens are read for it alone, unless something else asks for them)
            if kind == Kind::Inbox { self.drop_old_details(); self.sync_watch(); }
        }
        self.session.dirty = true;
        goes
    }

    /// The page, lent out of the app it is given: back in its place unless another was opened meanwhile.
    fn with_page<T>(&mut self, with: impl FnOnce(&mut dyn Page, &mut App) -> T) -> Option<T> {
        let (kind, mut page) = self.page.take()?;
        let said = with(page.as_mut(), self);
        debug_assert!(self.page.is_none(), "a page opens another by Did::Open");
        self.page = Some((kind, page));
        self.session.dirty = true;
        Some(said)
    }

    fn did(&mut self, did: Option<Did>) {
        match did {
            None | Some(Did::Kept | Did::Passed) => {}
            Some(Did::Closed) => { self.leave_page(); }
            Some(Did::RemoteNew(project)) => self.new_conversation(project, false),
            Some(Did::Open(Kind::Note(slug, version))) => self.page_note(&slug, version),
            Some(Did::Open(kind)) => {
                let before = self.session.note.clone();
                // (it may have said why itself)
                if !self.open_page(&kind) && self.session.note == before { self.session.note = "That page can't be shown".into(); }
            }
            Some(Did::Thread { pane, conversation, folder }) => self.page_thread(&pane, &conversation, &folder),
            Some(Did::Terminal { at, pane }) => self.page_terminal(at.as_deref(), &pane),
            Some(Did::Review { checkout, slug }) => self.page_review(&checkout, &slug),
        }
    }

    /// A key, click or paste of the page's. What it was told to the last one goes first; a note that came by itself
    /// (a message that wasn't sent, what `tick` said) stands.
    fn page_answers(&mut self, act: impl FnOnce(&mut App)) {
        if self.session.note == self.page_said { self.session.note.clear(); }
        let before = self.session.note.clone();
        act(self);
        self.page_said = if self.session.note == before { String::new() } else { self.session.note.clone() };
    }

    /// Whether the page took the key: all but those that go between the parts of the screen.
    pub(super) fn page_key(&mut self, key: KeyEvent) -> bool {
        if self.page.is_none() || self.overlay != crate::Overlay::None { return false; }
        // The right sidebar beside it has the keys once it was clicked or opened. What it leaves is the page's, never
        // the message box's behind it.
        if self.right.is_some() && !self.on_agent {
            if self.right_key(key) { return true; }
            // (a chord that means the thread is not the review's either)
            if self.split_review() && ((key.modifiers - KeyModifiers::SHIFT).is_empty() || self.writing_review()) { return false; }
        }
        self.page_answers(|app| {
            let did = app.with_page(|page, app| page.key(app, key));
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            if did != Some(Did::Passed) { return app.did(did); }
            match key.code {
                KeyCode::Esc => { app.leave_page(); }
                KeyCode::Char('c') if ctrl => { app.leave_page(); }
                KeyCode::Char('k') if ctrl => app.open_palette(),
                KeyCode::Char('l') if ctrl => app.toggle_dash(),
                KeyCode::Char('h') if ctrl => app.focus_left(),
                _ => {}
            }
        });
        true
    }

    fn page_thread(&mut self, pane: &str, conversation: &str, folder: &str) {
        if pane.is_empty() && conversation.is_empty() {
            return self.session.note = "This agent left no thread to open".into();
        }
        if !self.leave_page() { return; }
        if let Some(i) = self.session.tabs.iter().position(|t| !pane.is_empty() && t.pane == pane) { return self.to_tab(i); }
        if conversation.is_empty() { return self.screen_of(pane); }
        if self.session.heads.iter().any(|h| h.id == conversation) { return self.take_up(conversation, false); }
        self.open_checkout(folder.into(), Some(conversation.into()));
    }

    /// Back from it, the thread is in front: the page has gone, its words kept.
    fn page_terminal(&mut self, at: Option<&str>, pane: &str) {
        if pane.is_empty() { return self.session.note = "This agent has no terminal to open".into(); }
        if !self.leave_page() { return; }
        match at {
            Some(target) => self.go_pane(target, pane),
            None => self.screen_of(pane),
        }
    }

    /// A note, at a version where its page can show one.
    fn page_note(&mut self, slug: &str, version: Option<u64>) {
        if self.open_page(&Kind::Note(slug.into(), version)) || !self.leave_page() { return; }
        self.show_tab(Tab::Note { title: slug.into(), slug: slug.into(), mine: false });
        if let Some(v) = version { self.session.note = format!("Its newest version, not v{v}"); }
    }

    fn page_review(&mut self, checkout: &Path, slug: &str) {
        // (no name would mean the checkout's current one)
        if slug.is_empty() { return self.session.note = "That review has no name to open it by".into(); }
        if !checkout.is_dir() { return self.session.note = format!("Missing folder: {}", checkout.display()); }
        if !self.leave_page() { return; }
        if checkout == self.session.root { return self.show_named_review(slug); }
        self.open_checkout_at(checkout.into(), None, Some(slug.into()));
    }

    pub(super) fn show_named_review(&mut self, slug: &str) {
        if slug.is_empty() { return self.session.note = "That review has no name to open it by".into(); }
        self.show_tab(Tab::Thread);
        self.show_review(crate::review::Review::named(self.session.root.clone(), slug), true);
    }

    pub(super) fn page_click(&mut self, n: u32) {
        self.on_agent = self.right.is_some();
        self.page_answers(|app| {
            let did = app.with_page(|page, app| page.click(app, n));
            app.did(did);
        });
    }

    pub(super) fn page_scroll(&mut self, down: bool) { self.with_page(|page, app| page.scroll(app, down)); }

    pub(super) fn page_paste(&mut self, text: &str) {
        if self.paste_right(text) { return; }
        self.page_answers(|app| { app.with_page(|page, app| page.paste(app, text)); });
    }

    pub(super) fn page_tick(&mut self) {
        let dirty = self.session.dirty;
        let (again, did) = self.with_page(|page, app| page.tick(app)).unwrap_or((false, Did::Kept));
        self.session.dirty = dirty || again;
        // (not from under someone who types in ⌃K, the sidebar or the one on the right, nor under help or a menu)
        if self.overlay == crate::Overlay::None && self.left_at.is_none() && (self.right.is_none() || self.on_agent) && !crate::view::covered(self, self.cols) { self.did(Some(did)); }
    }
}

/// Keys and what each does, as the hint line has them: `keys(app, &[("pgdn", "shows all"), ("esc", "back")])`.
pub fn keys(app: &App, all: &[(&str, &str)]) -> Line<'static> {
    let mut line = Line::default();
    for (key, does) in all {
        if !line.spans.is_empty() { line.push_span("  "); }
        line.push_span(Span::styled(app.keys.hint(key, "").trim_end().to_owned(), crate::view::home_key().bold()));
        line.push_span(Span::styled(format!(" {does}"), crate::view::HOME_META));
    }
    line
}

/// The last row under a page: what it was just told, else its hints, with a note that came by itself at the right.
pub fn foot(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16) {
    let Some((_, page)) = &app.page else { return };
    let note = app.session.note.lines().collect::<Vec<_>>().join(" · ");
    let said = |room: usize| Line::styled(crate::view::cut(&note, room), crate::view::HOME_META);
    if !note.is_empty() && app.session.note == app.page_said { return crate::view::put(frame, x, y, w, said(w as usize)); }
    let (mut left, mut right) = page.hints(app);
    if !note.is_empty() {
        // it can stand long: the way back stays beside it, the other keys where there is room
        if left.width() + 2 + Span::raw(&note).width() > w as usize { left = keys(app, &[("esc", "back")]); }
        right = said((w as usize).saturating_sub(left.width() + 2));
    }
    let (lw, rw) = (left.width() as u16, right.width() as u16);
    crate::view::put(frame, x, y, w, left);
    // the keys come first where there is no room for both
    if rw > 0 && lw + 2 + rw <= w { crate::view::put(frame, x + w - rw, y, rw, right); }
}

/// Whether the page shown drew the top line itself.
pub fn top(app: &mut App, frame: &mut Frame, area: Rect) -> bool {
    let Some(mut page) = app.page.take() else { return false };
    let hits = app.hits.borrow().len();
    let own = page.1.top(app, frame, area);
    // (under ⌃K it takes no clicks, as the rest of the page)
    if app.overlay != crate::Overlay::None { app.hits.borrow_mut().truncate(hits); }
    // where the list of tabs opens
    if own { app.tabs.line.set(Rect { height: 1, ..area }); }
    app.page = Some(page);
    own
}

pub fn draw(app: &mut App, frame: &mut Frame, area: Rect) {
    let Some(mut page) = app.page.take() else { return };
    page.1.draw(app, frame, area);
    app.page = Some(page);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Hit;

    /// A page with a field, which keeps its words unless told it can't.
    #[derive(Default)]
    struct Field { own: bool, folder: Option<PathBuf>, words: String, stuck: bool, done: bool, said: std::rc::Rc<std::cell::RefCell<Vec<String>>> }

    impl Page for Field {
        fn draw(&mut self, app: &App, frame: &mut Frame, area: Rect) {
            frame.render_widget("the page's words", area);
            crate::view::hit(app, area.x, area.y, area.width, 1, Hit::Page(7));
        }
        fn top(&mut self, app: &App, frame: &mut Frame, area: Rect) -> bool {
            if self.own {
                frame.render_widget("Window  Keys  esc back", area);
                crate::view::hit(app, area.x, area.y, 6, 1, Hit::Page(9));
            }
            self.own
        }
        fn key(&mut self, _app: &mut App, key: KeyEvent) -> Did {
            match key.code {
                KeyCode::Char('q') if self.words.is_empty() => Did::Closed,
                KeyCode::F(2) => Did::Open(Kind::Machines),
                KeyCode::F(3) => Did::Review { checkout: std::env::temp_dir(), slug: "a-review".into() },
                KeyCode::F(4) => Did::Terminal { at: Some("shop@box".into()), pane: "%7".into() },
                KeyCode::Char(c) if key.modifiers.is_empty() => { self.words.push(c); Did::Kept }
                _ => Did::Passed,
            }
        }
        fn click(&mut self, _app: &mut App, n: u32) -> Did { self.said.borrow_mut().push(format!("click {n}")); Did::Kept }
        fn paste(&mut self, _app: &mut App, text: &str) { self.words.push_str(text); }
        fn checkout(&self, _app: &App) -> Option<PathBuf> { self.folder.clone().filter(|f| f.is_dir()) }
        fn unsaved(&self) -> bool { !self.words.is_empty() }
        fn tick(&mut self, _app: &mut App) -> (bool, Did) { (false, if self.done { Did::Closed } else { Did::Kept }) }
        fn leave(&mut self, app: &mut App) -> bool {
            if self.stuck { app.session.note = "no room on the disk".into(); return false; }
            self.said.borrow_mut().push(format!("kept {}", self.words));
            true
        }
    }

    fn key(app: &mut App, code: KeyCode, with: KeyModifiers) { app.page_key(KeyEvent::new(code, with)); }

    #[test]
    fn a_page_has_the_keys_and_its_words_are_kept_as_it_goes() {
        crate::plan_comments::alone("pages::tests::a_page_has_the_keys_and_its_words_are_kept_as_it_goes", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.input.set("a draft");
            let said = std::rc::Rc::<std::cell::RefCell<Vec<String>>>::default();
            app.page = Some((Kind::Designs, Box::new(Field { said: said.clone(), ..Default::default() })));
            for c in "beans".chars() { key(&mut app, KeyCode::Char(c), KeyModifiers::NONE); }
            app.page_paste(" and corn");
            app.page_click(7);
            assert!(app.page.as_ref().unwrap().1.unsaved() && !app.thread_visible());
            assert_eq!(app.input.text, "a draft", "nothing reaches the thread behind it");
            key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
            assert!(app.page.is_none());
            assert_eq!(*said.borrow(), ["click 7", "kept beans and corn"]);
            // a key no page has goes to the thread again
            assert!(!app.page_key(KeyCode::Char('x').into()));
        });
    }

    #[test]
    fn a_page_that_cannot_keep_its_words_stays() {
        crate::plan_comments::alone("pages::tests::a_page_that_cannot_keep_its_words_stays", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.page = Some((Kind::Designs, Box::new(Field { words: "beans".into(), stuck: true, ..Default::default() })));
            key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
            app.toggle_dash();
            app.show_tab(crate::tabs::Tab::Thread);
            assert!(app.page.is_some() && !app.dash);
            assert_eq!(app.session.note, "no room on the disk");
        });
    }

    #[test]
    fn where_a_page_leads_it_keeps_its_words_first_and_stays_if_it_cannot() {
        crate::plan_comments::alone("pages::tests::where_a_page_leads_it_keeps_its_words_first_and_stays_if_it_cannot", || {
            let (mut app, _tx) = crate::plan_comments::app();
            for (stuck, to) in [(true, 2), (true, 3), (false, 3)] {
                app.switch_to = None;
                app.page = Some((Kind::Designs, Box::new(Field { words: "beans".into(), stuck, ..Default::default() })));
                key(&mut app, KeyCode::F(to), KeyModifiers::NONE);
                if stuck { assert!(app.page.is_some() && app.switch_to.is_none(), "F{to}: nothing goes on without its words"); }
                else {
                    assert!(app.page.is_none());
                    let review = app.switch_to.as_ref().and_then(|(.., review)| review.as_deref());
                    assert_eq!(review, Some("a-review"), "the name goes with the switch, and with it when it is called off");
                }
            }
        });
    }

    #[test]
    fn a_page_leads_on_by_itself_only_while_it_has_the_keys() {
        crate::plan_comments::alone("pages::tests::a_page_leads_on_by_itself_only_while_it_has_the_keys", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.page = Some((Kind::Designs, Box::new(Field { done: true, ..Default::default() })));
            app.open_palette();
            app.page_tick();
            assert!(app.page.is_some() && app.overlay == crate::Overlay::Ribbon, "not while you search");
            app.overlay = crate::Overlay::None;
            app.page_tick();
            assert!(app.page.is_none());
        });
    }

    #[test]
    fn what_is_done_to_the_thread_puts_the_page_away_first() {
        crate::plan_comments::alone("pages::tests::what_is_done_to_the_thread_puts_the_page_away_first", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let shown = |app: &mut App, stuck| app.page = Some((Kind::Designs, Box::new(Field { words: "beans".into(), stuck, ..Default::default() })));
            shown(&mut app, false);
            app.leader_key('?');
            assert!(app.page.is_some(), "help is over it");
            assert!(!app.tell("fix it"), "never to an agent that isn't seen");
            app.leader_key('t');
            assert!(app.page.is_none());
            shown(&mut app, true);
            let was = app.unfold_tools;
            app.leader_key('t');
            app.go(crate::Go::Do("Show or fold tool calls", ""));
            app.show_tab(Tab::Thread);
            assert!(app.page.is_some() && app.unfold_tools == was, "its words can't be kept: nothing is done");
        });
    }

    #[test]
    fn no_key_or_click_reaches_the_thread_behind_a_page_that_stays() {
        crate::plan_comments::alone("pages::tests::no_key_or_click_reaches_the_thread_behind_a_page_that_stays", || {
            let (mut app, _tx) = crate::plan_comments::app();
            assert!(crate::view::plan_shown(&app).is_some());
            app.page = Some((Kind::Designs, Box::new(Field { words: "beans".into(), stuck: true, ..Default::default() })));
            assert!(crate::view::plan_shown(&app).is_none(), "its plan is not started from beside a page");
            assert!(app.unsaved(), "mallee does not end, nor give its agent up");
            for c in ['g', 'X', 'n', 'p'] { app.document_key(c); }
            for c in ['T', 'C', 'v', '['] { app.pane_key(KeyCode::Char(c)); }
            for hit in [Hit::Document(0), Hit::Subs, Hit::Stop, Hit::Recap, Hit::PlanStart] {
                crate::plan_comments::click(&mut app, hit);
                assert!(app.page.is_some() && app.overlay == crate::Overlay::None && app.stop.is_none() && !app.recap_open, "{hit:?}");
            }
            assert!(app.review.is_none() && app.nav.is_none() && app.foreground.is_none() && app.tabs.strip.open.len() == 1);
        });
    }

    #[test]
    fn a_click_on_the_threads_tab_goes_back_to_it() {
        crate::plan_comments::alone("pages::tests::a_click_on_the_threads_tab_goes_back_to_it", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            crate::plan_comments::click(&mut app, Hit::Document(0));
            assert!(app.page.is_none() && app.thread_visible());
        });
    }

    #[test]
    fn a_thread_that_comes_free_does_not_take_a_pages_place() {
        crate::plan_comments::alone("pages::tests::a_thread_that_comes_free_does_not_take_a_pages_place", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.asking = Some(crate::Asking { thread: "t1".into(), from: app.session.pane(), typed: false });
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            app.freed(std::env::temp_dir(), "t1".into(), Ok(()));
            assert!(app.page.is_some() && app.switch_to.is_none());
            assert_eq!(app.session.note, "That thread is free now, open it again");
        });
    }

    #[test]
    fn what_the_right_sidebar_leaves_is_the_pages() {
        crate::plan_comments::alone("pages::tests::what_the_right_sidebar_leaves_is_the_pages", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.input.set("a draft");
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            app.toggle_right();
            assert!(app.right.is_some() && !app.on_agent);
            for c in "qxz".chars() { assert!(app.page_key(KeyCode::Char(c).into()), "{c} went on to the message box"); }
            app.page_click(7);
            key(&mut app, KeyCode::Char('b'), KeyModifiers::NONE);
            assert!(app.page.as_ref().unwrap().1.unsaved(), "a click gives the page the keys");
            assert_eq!(app.input.text, "a draft");
        });
    }

    /// What the screen shows, 100 by 40.
    fn drawn(app: &mut App) -> String {
        app.cols = 100;
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
        t.draw(|f| crate::view::draw(app, f)).unwrap();
        t.backend().buffer().content.iter().map(|c| c.symbol()).collect()
    }

    #[test]
    fn a_review_beside_the_thread_goes_before_a_page_comes() {
        crate::plan_comments::alone("pages::tests::a_review_beside_the_thread_goes_before_a_page_comes", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.review = Some(crate::review::Review::kept(std::env::current_dir().unwrap(), "worktree"));
            app.review.as_mut().unwrap().writing = Some("why this?".into());
            assert!(!app.clear_for_page() && app.review.is_some(), "not with a comment half written");
            app.review.as_mut().unwrap().writing = None;
            assert!(app.right.is_none() && app.clear_for_page());
            assert!(app.review.is_none(), "it would be drawn beside the page, or over it");
            assert_eq!(app.parked.as_ref().map(|r| r.slug.as_str()), Some("worktree"));
        });
    }

    #[test]
    fn a_comment_half_written_in_a_tab_is_not_dropped_for_a_page() {
        crate::plan_comments::alone("pages::tests::a_comment_half_written_in_a_tab_is_not_dropped_for_a_page", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let review = |slug: &str| crate::review::Review::kept(std::env::current_dir().unwrap(), slug);
            app.tabs.strip.open.push(Tab::Diff { path: "Cargo.toml".into(), slug: "a-tab".into() });
            app.tabs.strip.active = 1;
            (app.review, app.parked) = (Some(review("a-tab")), Some(review("worktree")));
            app.review.as_mut().unwrap().writing = Some("why this?".into());
            assert!(!app.clear_for_page());
            assert_eq!(app.review.as_ref().unwrap().writing.as_deref(), Some("why this?"));
            // put away all the same (its thread changed, say), it waits in the place of one with nothing written
            app.put_away_review();
            assert_eq!(app.parked.as_ref().unwrap().writing.as_deref(), Some("why this?"));
            app.review = Some(review("another"));
            app.tabs.strip.active = 0;
            app.put_away_review();
            assert_eq!(app.parked.as_ref().unwrap().writing.as_deref(), Some("why this?"), "nor is it written over");
        });
    }

    #[test]
    fn a_review_of_a_folder_that_went_does_not_stay_beside_the_thread() {
        crate::plan_comments::alone("pages::tests::a_review_of_a_folder_that_went_does_not_stay_beside_the_thread", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let run = tempfile::tempdir().unwrap();
            app.page = Some((Kind::Designs, Box::new(Field { folder: Some(run.path().into()), ..Default::default() })));
            app.toggle_right();
            crate::plan_comments::click(&mut app, Hit::RightSection(crate::right::Section::Review));
            assert_eq!(app.review.as_ref().map(|r| r.root.as_path()), Some(run.path()));
            run.close().unwrap();
            assert!(app.leave_page() && app.right.is_none() && app.review.is_none(), "its findings would go to the thread's agent");
            // the thread's own folder stays beside it
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            app.toggle_right();
            assert!(app.leave_page() && app.right.is_some());
        });
    }

    #[test]
    fn a_half_written_comment_behind_a_page_says_why_nothing_opens() {
        crate::plan_comments::alone("pages::tests::a_half_written_comment_behind_a_page_says_why_nothing_opens", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.tabs.strip.open.push(Tab::File("Cargo.toml".into()));
            app.tabs.strip.active = 1;
            app.review = Some(crate::review::Review::files(std::env::current_dir().unwrap()));
            app.review.as_mut().unwrap().writing = Some("why this?".into());
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            for what in [|app: &mut App| app.open_palette(), |app: &mut App| app.select_tab(0), |app: &mut App| app.show_tab(Tab::Thread)] {
                app.session.note.clear();
                what(&mut app);
                assert!(app.page.is_some() && app.overlay == crate::Overlay::None);
                assert_eq!(app.session.note, "Finish or cancel your comment in the review first");
            }
            // the screen's own loop asks each turn, and says nothing of it
            app.page = None;
            app.on_agent = true;
            app.session.note.clear();
            app.sync_review_tab();
            assert!(app.session.note.is_empty());
        });
    }

    #[test]
    fn a_command_beside_a_page_leaves_it_with_a_file_tab_behind() {
        crate::plan_comments::alone("pages::tests::a_command_beside_a_page_leaves_it_with_a_file_tab_behind", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.tabs.strip.open.push(Tab::File("Cargo.toml".into()));
            app.tabs.strip.active = 1;
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            app.open_palette();
            app.open_choice(crate::Go::Do("Keyboard shortcuts", ""), KeyModifiers::NONE);
            assert!(app.page.is_some() && app.tabs.strip.active == 1);
            app.help = None;
            app.open_palette();
            app.open_choice(crate::Go::Do("Show or fold tool calls", ""), KeyModifiers::NONE);
            assert!(app.page.is_none() && app.tabs.strip.active == 0, "what is done to the thread shows it");
        });
    }

    #[test]
    fn words_put_in_the_conversations_list_are_searched_for() {
        crate::plan_comments::alone("pages::tests::words_put_in_the_conversations_list_are_searched_for", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.open_filter(crate::Overlay::Timeline);
            app.pick = 3;
            app.session.said_in.insert("an older search".into(), Default::default());
            app.input.insert("beans");
            app.filter_changed();
            assert!(app.pick == 0 && app.session.said_in.is_empty(), "searched anew");
        });
    }

    #[test]
    fn a_page_has_a_tab_after_the_threads_and_its_x_closes_it() {
        crate::plan_comments::alone("pages::tests::a_page_has_a_tab_after_the_threads_and_its_x_closes_it", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let shown = |app: &mut App, stuck| app.page = Some((Kind::Designs, Box::new(Field { words: "beans".into(), stuck, ..Default::default() })));
            shown(&mut app, true);
            let screen: Vec<char> = drawn(&mut app).chars().collect();
            let tabs: String = screen.iter().take(100).collect();
            assert!(tabs.contains("Designs") && tabs.contains('×'), "{tabs}");
            let close = app.hits.borrow().iter().find(|(_, h)| *h == Hit::CloseDocument(1)).map(|(r, _)| *r).expect("its ×");
            let t = ratatui::layout::Position { x: close.x - 2, y: 0 };
            assert!(app.hits.borrow().iter().any(|(r, h)| *h == Hit::Document(1) && r.contains(t)));
            assert_eq!(app.tabs.strip.open, [Tab::Thread], "it is drawn, not one of the thread's");
            crate::plan_comments::click(&mut app, Hit::Document(1));
            crate::plan_comments::click(&mut app, Hit::CloseDocument(1));
            assert!(app.page.is_some(), "its words can't be kept: it stays");
            // ⌃Q X closes the tab in front, never one behind it
            app.tabs.strip.open.push(Tab::File("Cargo.toml".into()));
            app.tabs.strip.active = 1;
            shown(&mut app, false);
            app.document_key('X');
            assert!(app.page.is_none() && app.tabs.strip.open.len() == 2);
            shown(&mut app, false);
            crate::plan_comments::click(&mut app, Hit::CloseDocument(2));
            assert!(app.page.is_none() && app.tabs.strip.open.len() == 2);
            shown(&mut app, false);
            app.document_key('n');
            assert!(app.page.is_none() && app.tabs.strip.active == 0, "after the last tab comes the first");
        });
    }

    #[test]
    fn an_agents_terminal_opens_once_the_pages_words_are_kept() {
        crate::plan_comments::alone("pages::tests::an_agents_terminal_opens_once_the_pages_words_are_kept", || {
            let (mut app, _tx) = crate::plan_comments::app();
            for stuck in [true, false] {
                app.page = Some((Kind::Designs, Box::new(Field { words: "beans".into(), stuck, ..Default::default() })));
                key(&mut app, KeyCode::F(4), KeyModifiers::NONE);
                assert_eq!((app.page.is_some(), app.foreground.is_some()), (stuck, !stuck));
            }
            let args: Vec<_> = app.foreground.as_ref().unwrap().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
            assert_eq!(args, ["go", "shop@box", "--pane", "%7"]);
        });
    }

    #[test]
    fn a_page_can_draw_the_top_line_itself() {
        crate::plan_comments::alone("pages::tests::a_page_can_draw_the_top_line_itself", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.page = Some((Kind::Designs, Box::new(Field { own: true, ..Default::default() })));
            let screen = drawn(&mut app);
            assert!(screen.contains("Window  Keys  esc back") && screen.contains("the page's words"));
            let has = |app: &App, what: fn(&Hit) -> bool| app.hits.borrow().iter().any(|(_, h)| what(h));
            assert!(!has(&app, |h| matches!(h, Hit::Document(_) | Hit::CloseDocument(_))), "no tabs beside it");
            assert!(has(&app, |h| *h == Hit::Page(9)));
            app.open_palette();
            drawn(&mut app);
            assert!(!has(&app, |h| matches!(h, Hit::Page(_))), "it takes no click under a list");
        });
    }

    #[test]
    fn what_a_page_was_told_is_seen_on_the_last_row_till_the_next_key() {
        crate::plan_comments::alone("pages::tests::what_a_page_was_told_is_seen_on_the_last_row_till_the_next_key", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.session.note.clear();
            app.cols = 80;
            let last = |app: &mut App| {
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
                t.draw(|f| crate::view::draw(app, f)).unwrap();
                let rows: Vec<String> = t.backend().buffer().content.chunks(80).map(|r| r.iter().map(|c| c.symbol()).collect()).collect();
                assert!(rows[22].trim().is_empty(), "a blank row over it: {}", rows[22]);
                rows[23].trim().to_string()
            };
            app.page = Some((Kind::Designs, Box::new(Field { words: "beans".into(), stuck: true, ..Default::default() })));
            let hints = last(&mut app);
            assert!(hints.to_lowercase().contains("esc back"), "{hints}");
            key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
            assert!(app.page.is_some());
            assert_eq!(last(&mut app), "no room on the disk", "why it stays is seen");
            key(&mut app, KeyCode::Char('x'), KeyModifiers::NONE);
            assert_eq!(last(&mut app), hints, "the line is the hints' again");
            // the thread's own comes by itself, and is not the page's to take off
            let own = "The network is down, and this goes on for longer than the row is wide. Kept, to send later.";
            app.session.note = own.into();
            key(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
            app.page_paste("z");
            crate::plan_comments::click(&mut app, Hit::Page(7));
            let row = last(&mut app);
            assert!(row.to_lowercase().starts_with("esc back") && row.contains("The network is down"), "{row}");
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
            assert!(app.page.is_none());
            assert_eq!(app.session.note, own, "the thread has it still");
        });
    }

    #[test]
    fn a_menu_over_a_page_has_the_page_behind_it() {
        crate::plan_comments::alone("pages::tests::a_menu_over_a_page_has_the_page_behind_it", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            assert!(drawn(&mut app).contains("the page's words"));
            assert!(app.hits.borrow().iter().any(|(_, h)| matches!(h, Hit::Page(_))));
            app.open_palette();
            assert!(drawn(&mut app).contains("the page's words"));
            let hits = app.hits.borrow();
            assert!(hits.iter().any(|(_, h)| matches!(h, Hit::Agent(_))));
            assert!(!hits.iter().any(|(_, h)| matches!(h, Hit::Page(_) | Hit::Row(_) | Hit::Fold | Hit::Sub(_))));
        });
    }

    #[test]
    fn an_agents_terminal_does_not_open_over_a_page() {
        crate::plan_comments::alone("pages::tests::an_agents_terminal_does_not_open_over_a_page", || {
            let (mut app, tx) = crate::plan_comments::app();
            app.native_command = Some("/model".into());
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            crate::plan_comments::hear(&mut app, &tx, mallee::session::Msg::Warmed(Err("no".into())));
            assert!(app.foreground.is_none() && app.native_command.is_none(), "nor later, by itself");
            assert_eq!(app.session.note, "/model was not opened: a page is in front");
        });
    }

    #[test]
    fn arrows_in_a_review_leave_the_agent_a_thread_starts_with() {
        crate::plan_comments::alone("pages::tests::arrows_in_a_review_leave_the_agent_a_thread_starts_with", || {
            let mut app = crate::sizes::app("home");
            app.input.clear();
            app.review = Some(crate::review::Review::kept(std::env::current_dir().unwrap(), "worktree"));
            app.on_agent = false;
            let was = app.session.agent.clone();
            app.key(KeyCode::Right.into());
            assert_eq!(app.session.agent, was);
            app.on_agent = true;
            app.key(KeyCode::Right.into());
            assert_ne!(app.session.agent, was, "in the message box they choose it");
        });
    }

    #[test]
    fn a_click_that_is_not_the_pages_puts_it_away_first() {
        crate::plan_comments::alone("pages::tests::a_click_that_is_not_the_pages_puts_it_away_first", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let shown = |app: &mut App, stuck| app.page = Some((Kind::Designs, Box::new(Field { words: "beans".into(), stuck, ..Default::default() })));
            for hit in [Hit::Machines, Hit::Sub(0), Hit::Tab(0), Hit::Terminal, Hit::Picker, Hit::Row(1), Hit::Fold] {
                shown(&mut app, true);
                crate::plan_comments::click(&mut app, hit);
                assert!(app.page.is_some() && app.overlay == crate::Overlay::None && !app.unfold_tools, "{hit:?}");
            }
            shown(&mut app, false);
            crate::plan_comments::click(&mut app, Hit::Machines);
            assert!(app.page.is_none(), "the machines are listed over the thread, never over a page");
        });
    }

    #[test]
    fn no_other_thread_is_taken_up_behind_a_page() {
        crate::plan_comments::alone("pages::tests::no_other_thread_is_taken_up_behind_a_page", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let shown = |app: &mut App, stuck| app.page = Some((Kind::Designs, Box::new(Field { words: "beans".into(), stuck, ..Default::default() })));
            shown(&mut app, true);
            app.input.set("a draft");
            assert!(!app.leave_thread() && app.page.is_some());
            assert_eq!((app.input.text.as_str(), app.session.note.as_str()), ("a draft", "no room on the disk"));
            shown(&mut app, false);
            assert!(app.leave_thread() && app.page.is_none());
        });
    }

    #[test]
    fn the_review_section_beside_a_page_leaves_the_page() {
        crate::plan_comments::alone("pages::tests::the_review_section_beside_a_page_leaves_the_page", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.tabs.strip.open.push(Tab::File("Cargo.toml".into()));
            app.tabs.strip.active = 1;
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            app.toggle_right();
            crate::plan_comments::click(&mut app, Hit::RightSection(crate::right::Section::Review));
            assert!(app.page.is_some() && app.right.is_some() && app.split_review());
            // ⌃R in the sidebar's other sections shows a review without the sidebar: not here
            crate::plan_comments::click(&mut app, Hit::RightSection(crate::right::Section::Files));
            key(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
            assert!(app.page.is_some() && app.right.is_some());
        });
    }

    #[test]
    fn a_thread_that_changes_behind_a_page_moves_no_keys() {
        crate::plan_comments::alone("pages::tests::a_thread_that_changes_behind_a_page_moves_no_keys", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.follow_thread_tabs();
            let first = app.session.pane();
            app.review = Some(crate::review::Review::kept(std::env::current_dir().unwrap(), "worktree"));
            app.session.target.lock().unwrap().pane = "another".into();
            app.follow_thread_tabs();
            assert!(app.review.is_none(), "it is the first thread's");
            app.page = Some((Kind::Designs, Box::<Field>::default()));
            app.toggle_right();
            app.on_agent = true;
            app.left_at = Some(crate::sidebar::Item::Machines);
            app.session.target.lock().unwrap().pane = first;
            app.follow_thread_tabs();
            assert!(app.page.is_some() && app.right.is_some() && app.on_agent && app.left_at.is_some());
            assert!(app.review.is_none() && app.parked.is_some(), "its review waits, not beside the page");
        });
    }
}
