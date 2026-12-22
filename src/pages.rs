//! Pages that stand in the thread's place, under the tab line and beside the sidebar: the one place they are
//! hooked in. Each is a file of its own in pages/, whose `open` says nothing until it is written: what its row or
//! command did before is done then. A page draws, takes keys, clicks and pastes, and keeps its own words.
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;

use std::path::{Path, PathBuf};

use crate::App;
use crate::tabs::Tab;

mod designs;
pub mod factory;
mod inbox;
mod machines;
mod notes;
mod people;
mod settings;
mod sign_in;
mod welcome;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// every question that waits, on every machine: ⌃L and its row come here once it is written; ⌃L on it is its own key to close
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
    /// orgs, their groups and people
    People,
}

/// What a page did with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    Kept,
    /// not one of its own: Esc closes it then, ⌃K searches, and nothing reaches the thread's message box behind it
    Passed,
    /// it closes, or has opened a thread, a tab or another page
    Closed,
}

pub trait Page {
    /// Under the tab line, `area` wide and high; its clicks with `view::hit` as Hit::Page(n), n its own.
    fn draw(&mut self, app: &App, frame: &mut Frame, area: Rect);
    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did;
    fn click(&mut self, _app: &mut App, _n: u32) -> Did { Did::Kept }
    fn scroll(&mut self, _app: &mut App, _down: bool) {}
    fn paste(&mut self, app: &mut App, _text: &str) { app.session.note = "Nothing here takes a paste".into(); }
    /// Once a turn of the screen's loop: what its own threads have read since. Whether to draw again.
    fn tick(&mut self, _app: &mut App) -> bool { false }
    /// Words here that are not yet kept anywhere: mallee does not end by itself meanwhile.
    fn unsaved(&self) -> bool { false }
    /// Before it goes: its words are kept (drafts::keep), so that they are there again. false, with a note that
    /// says why, where that failed: it stays.
    fn leave(&mut self, _app: &mut App) -> bool { true }
    /// The checkout the right sidebar shows beside it, where that is not the thread's behind it. From memory: it is
    /// asked while drawing.
    fn checkout(&self, _app: &App) -> Option<PathBuf> { None }
}

impl App {
    /// Shows a page. false where it is not written yet, or where the one shown would not go.
    pub(super) fn open_page(&mut self, kind: &Kind) -> bool {
        let made = match kind {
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
            Kind::People => people::open(self),
        };
        let Some(page) = made else { return false };
        if !self.leave_page() { return true; }
        if self.dash { self.toggle_dash(); }
        // (it showed the thread's checkout, or another page's)
        self.close_right();
        self.overlay = crate::Overlay::None;
        self.left_at = None;
        self.page = Some(page);
        self.session.dirty = true;
        true
    }

    /// The page goes, its words kept. false where it stays, and says why.
    pub(super) fn leave_page(&mut self) -> bool {
        let Some(mut page) = self.page.take() else { return true };
        let goes = page.leave(self);
        if !goes { self.page = Some(page); } else if page.checkout(self).is_some() { self.close_right(); }
        self.session.dirty = true;
        goes
    }

    /// The page, lent out of the app it is given: back in its place unless another was opened meanwhile.
    fn with_page<T>(&mut self, with: impl FnOnce(&mut dyn Page, &mut App) -> T) -> Option<T> {
        let mut page = self.page.take()?;
        let said = with(page.as_mut(), self);
        if self.page.is_none() { self.page = Some(page); } else { page.leave(self); }
        self.session.dirty = true;
        Some(said)
    }

    fn did(&mut self, did: Option<Did>) {
        if did == Some(Did::Closed) { self.leave_page(); }
    }

    /// Whether the page took the key: all but those that go between the parts of the screen.
    pub(super) fn page_key(&mut self, key: KeyEvent) -> bool {
        if self.page.is_none() || self.overlay != crate::Overlay::None { return false; }
        // The right sidebar beside it has the keys once it was clicked or opened. What it leaves is the page's, never
        // the message box's behind it.
        if self.right.is_some() && !self.on_agent {
            if self.right_key(key) { return true; }
            if self.split_review() { return false; }
        }
        let did = self.with_page(|page, app| page.key(app, key));
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match (did, key.code) {
            (Some(Did::Passed), KeyCode::Esc) => { self.leave_page(); }
            (Some(Did::Passed), KeyCode::Char('c')) if ctrl => { self.leave_page(); }
            (Some(Did::Passed), KeyCode::Char('k')) if ctrl => self.open_palette(),
            (Some(Did::Passed), KeyCode::Char('l')) if ctrl => self.toggle_dash(),
            (Some(Did::Passed), KeyCode::Char('h')) if ctrl => self.focus_left(),
            _ => self.did(did),
        }
        true
    }

    /// For a page, which closes then: a sub's thread, by its pane while that lives, else its conversation.
    pub(super) fn page_thread(&mut self, pane: &str, conversation: &str, folder: &str) {
        if let Some(i) = self.session.tabs.iter().position(|t| !pane.is_empty() && t.pane == pane) { return self.to_tab(i); }
        if self.session.heads.iter().any(|h| !conversation.is_empty() && h.id == conversation) { return self.take_up(conversation, false); }
        if !conversation.is_empty() { return self.open_checkout(folder.into(), Some(conversation.into())); }
        if !pane.is_empty() { return self.show_terminal(pane); }
        self.session.note = "This agent left no conversation to open".into();
    }

    /// A note, at a version where its page can show one.
    pub(super) fn page_note(&mut self, slug: &str, version: Option<u64>) {
        if self.open_page(&Kind::Note(slug.into(), version)) { return; }
        self.show_tab(Tab::Note { title: slug.into(), slug: slug.into(), mine: false });
        if let Some(v) = version { self.session.note = format!("Its newest version, not v{v}"); }
    }

    /// Review in a checkout, at this review and no other: the name travels with the switch.
    pub(super) fn page_review(&mut self, checkout: &Path, slug: &str) {
        if checkout == self.session.root { return self.show_named_review(slug); }
        if !checkout.is_dir() { return self.session.note = format!("Missing folder: {}", checkout.display()); }
        self.next_review = Some(slug.into());
        self.open_checkout(checkout.into(), None);
        // (it went to a window that was open there, or not at all: no later switch takes the name)
        if self.switch_to.is_none() { self.next_review = None; }
    }

    pub(super) fn show_named_review(&mut self, slug: &str) {
        // (no name would mean the checkout's current one)
        if slug.is_empty() { return self.session.note = "That review has no name to open it by".into(); }
        self.show_review(crate::review::Review::named(self.session.root.clone(), slug), true);
    }

    pub(super) fn page_click(&mut self, n: u32) {
        self.on_agent = self.right.is_some();
        let did = self.with_page(|page, app| page.click(app, n));
        self.did(did);
    }

    pub(super) fn page_scroll(&mut self, down: bool) { self.with_page(|page, app| page.scroll(app, down)); }

    pub(super) fn page_paste(&mut self, text: &str) {
        if !self.paste_right(text) { self.with_page(|page, app| page.paste(app, text)); }
    }

    pub(super) fn page_tick(&mut self) {
        let dirty = self.session.dirty;
        let again = self.with_page(|page, app| page.tick(app)).unwrap_or(false);
        self.session.dirty = dirty || again;
    }
}

pub fn draw(app: &mut App, frame: &mut Frame, area: Rect) {
    let Some(mut page) = app.page.take() else { return };
    page.draw(app, frame, area);
    app.page = Some(page);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Hit;

    /// A page with a field, which keeps its words unless told it can't.
    #[derive(Default)]
    struct Field { words: String, stuck: bool, said: std::rc::Rc<std::cell::RefCell<Vec<String>>> }

    impl Page for Field {
        fn draw(&mut self, app: &App, _frame: &mut Frame, area: Rect) { crate::view::hit(app, area.x, area.y, area.width, 1, Hit::Page(7)); }
        fn key(&mut self, app: &mut App, key: KeyEvent) -> Did {
            match key.code {
                KeyCode::Char('q') if self.words.is_empty() => Did::Closed,
                KeyCode::F(2) => { app.page = Some(Box::<Field>::default()); Did::Kept }
                KeyCode::Char(c) if key.modifiers.is_empty() => { self.words.push(c); Did::Kept }
                _ => Did::Passed,
            }
        }
        fn click(&mut self, _app: &mut App, n: u32) -> Did { self.said.borrow_mut().push(format!("click {n}")); Did::Kept }
        fn paste(&mut self, _app: &mut App, text: &str) { self.words.push_str(text); }
        fn unsaved(&self) -> bool { !self.words.is_empty() }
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
            app.page = Some(Box::new(Field { said: said.clone(), ..Default::default() }));
            for c in "beans".chars() { key(&mut app, KeyCode::Char(c), KeyModifiers::NONE); }
            app.page_paste(" and corn");
            app.page_click(7);
            assert!(app.page.as_ref().unwrap().unsaved() && !app.thread_visible());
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
            app.page = Some(Box::new(Field { words: "beans".into(), stuck: true, ..Default::default() }));
            key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
            app.toggle_dash();
            app.show_tab(crate::tabs::Tab::Thread);
            assert!(app.page.is_some() && !app.dash);
            assert_eq!(app.session.note, "no room on the disk");
        });
    }

    #[test]
    fn a_page_can_open_another_in_its_place() {
        crate::plan_comments::alone("pages::tests::a_page_can_open_another_in_its_place", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let said = std::rc::Rc::<std::cell::RefCell<Vec<String>>>::default();
            app.page = Some(Box::new(Field { words: "old".into(), said: said.clone(), ..Default::default() }));
            key(&mut app, KeyCode::F(2), KeyModifiers::NONE);
            assert!(!app.page.as_ref().unwrap().unsaved(), "the new one");
            assert_eq!(*said.borrow(), ["kept old"], "the one that went kept its words");
        });
    }

    #[test]
    fn what_the_right_sidebar_leaves_is_the_pages() {
        crate::plan_comments::alone("pages::tests::what_the_right_sidebar_leaves_is_the_pages", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.input.set("a draft");
            app.page = Some(Box::<Field>::default());
            app.toggle_right();
            assert!(app.right.is_some() && !app.on_agent);
            for c in "qxz".chars() { assert!(app.page_key(KeyCode::Char(c).into()), "{c} went on to the message box"); }
            app.page_click(7);
            key(&mut app, KeyCode::Char('b'), KeyModifiers::NONE);
            assert!(app.page.as_ref().unwrap().unsaved(), "a click gives the page the keys");
            assert_eq!(app.input.text, "a draft");
        });
    }
}
