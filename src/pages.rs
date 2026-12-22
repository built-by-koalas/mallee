//! Pages that stand in the thread's place, under the tab line and beside the sidebar: the one place they are
//! hooked in. Each is a file of its own in pages/, whose `open` says nothing until it is written: what its row or
//! command did before is done then. A page draws, takes keys, clicks and pastes, and keeps its own words.
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;

use crate::App;

mod designs;
mod factory;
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
    /// the list of notes, or one of them by its slug
    Notes(Option<String>),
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
}

impl App {
    /// Shows a page. false where it is not written yet, or where the one shown would not go.
    pub(super) fn open_page(&mut self, kind: &Kind) -> bool {
        let made = match kind {
            Kind::Inbox => inbox::open(self),
            Kind::Factory => factory::open(self, None),
            Kind::Run(id) => factory::open(self, Some(id)),
            Kind::Notes(slug) => notes::open(self, slug.as_deref()),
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
        if !goes { self.page = Some(page); }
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

    pub(super) fn page_click(&mut self, n: u32) {
        let did = self.with_page(|page, app| page.click(app, n));
        self.did(did);
    }

    pub(super) fn page_scroll(&mut self, down: bool) { self.with_page(|page, app| page.scroll(app, down)); }

    pub(super) fn page_paste(&mut self, text: &str) { self.with_page(|page, app| page.paste(app, text)); }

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
}
