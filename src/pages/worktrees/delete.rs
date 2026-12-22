//! Deleting a worktree from the Worktrees page: what is in it is looked at first, then `remove` typed. What may go is
//! `mallee::removal`'s to say, as from the Projects page. All of it is about the worktree it was asked for, by its
//! folder and what was found there (the preview's stamp), wherever its row has gone since.
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::mpsc;

use mallee::impact::Preview;
use mallee::places::Worktree;
use mallee::removal;
use mallee::session::Msg;
use mallee::worktrees::Key;
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use crate::pages::{Did, keys};
use crate::view::{HOME_META, HOME_TEXT, accent, branch, covered, home_path, put};
use crate::{App, Overlay, projects};

const LOST: &str = "It is not known whether it was deleted. Look before you try again.";
const LARGER: &str = "Make the window larger to delete it";

type Said<T> = mpsc::Receiver<Result<T, String>>;

/// What looks into a worktree, and what takes it away. Tests have their own.
#[derive(Clone, Copy)]
pub(super) struct Ways {
    look: fn(&str, &Worktree, &Path) -> Result<Preview, String>,
    remove: fn(&str, &str, Option<&str>, bool) -> Result<String, String>,
}

pub(super) const WAYS: Ways = Ways { look: projects::removable, remove: removal::remove };

enum Now {
    Looking(Said<Preview>),
    /// `seen`: all of it stood on the screen. No key before that is for it.
    Asks { found: Box<Preview>, typed: String, seen: bool },
    /// It can't go, or it is not known whether it went: why.
    Stays(String),
    /// and the project's list as it is afterwards, for where the page has gone by then
    Deleting(Said<String>, mpsc::Receiver<(String, Vec<Worktree>)>),
}

pub(super) struct Delete { project: String, key: Key, name: String, now: Now, ways: Ways }

impl Delete {
    pub(super) fn ask(app: &App, project: &str, key: &Key, tree: &Worktree, name: &str, ways: Ways) -> Result<Self, String> {
        if !key.machine.is_empty() { return Err(format!("Delete it on {}", key.machine)); }
        let ((tx, rx), root, tree, here) = (mpsc::channel(), project.to_owned(), tree.clone(), app.checkout().to_owned());
        std::thread::spawn(move || tx.send((ways.look)(&root, &tree, &here)));
        Ok(Self { project: project.into(), key: key.clone(), name: name.into(), now: Now::Looking(rx), ways })
    }

    pub(super) fn key_of(&self) -> &Key { &self.key }

    fn deleting(&self) -> bool { matches!(self.now, Now::Deleting(..)) }

    /// `remove` is typed: what was found goes, if it is still as it was found.
    fn go(&mut self, app: &App) {
        let Now::Asks { found, .. } = &self.now else { return };
        // (no room in it: an answer nobody takes comes back, also one sent just as the page goes)
        let ((tx, rx), remove, root, path, stamp) = (mpsc::sync_channel(0), self.ways.remove, self.project.clone(), found.path.clone(), found.stamp.clone());
        let (list, later) = mpsc::channel();
        let (name, news, refresh) = (self.name.clone(), app.session.tx.clone(), app.refresh_projects.clone());
        std::thread::spawn(move || {
            let said = catch_unwind(AssertUnwindSafe(|| remove(&root, &path, Some(&stamp), false))).unwrap_or_else(|_| Err(LOST.into()));
            // the page has gone meanwhile: then the thread's own line says it
            if let Err(mpsc::SendError(said)) = tx.send(said) {
                let _ = news.send(Msg::Failed(said.unwrap_or_else(|e| format!("{name} · {e}"))));
                let _ = refresh.send(());
                let _ = list.send((root.clone(), mallee::alone::worktrees(&root)));
            }
        });
        self.now = Now::Deleting(rx, later);
    }

    /// What its threads said since. `there`: the worktree is still in the list. Whether to draw again.
    pub(super) fn tick(slot: &mut Option<Self>, app: &mut App, there: bool) -> bool {
        let Some(d) = slot else { return false };
        if !there && matches!(d.now, Now::Looking(_) | Now::Asks { .. }) {
            app.session.note = format!("{} is no longer in the list. Nothing was deleted here.", d.name);
            *slot = None;
            return true;
        }
        let lost = |e: mpsc::TryRecvError| if e == mpsc::TryRecvError::Empty { None } else { Some(Err(LOST.to_owned())) };
        match &d.now {
            Now::Looking(rx) => {
                let found = match rx.try_recv() {
                    Ok(found) => found,
                    Err(mpsc::TryRecvError::Empty) => return false,
                    Err(_) => Err("What is in it could not be read. Nothing was deleted.".into()),
                };
                d.now = match found {
                    Ok(p) => Now::Asks { found: Box::new(p), typed: String::new(), seen: false },
                    Err(why) => Now::Stays(why),
                };
            }
            Now::Deleting(rx, _) => {
                let Some(said) = rx.try_recv().map_or_else(lost, Some) else { return false };
                app.read_trees(&d.project);
                match said {
                    Ok(said) => { app.session.note = said; *slot = None; }
                    Err(why) => d.now = Now::Stays(why),
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn key(slot: &mut Option<Self>, app: &mut App, key: KeyCode) -> Did {
        let Some(d) = slot else { return Did::Passed };
        if key == KeyCode::Esc {
            // (nothing stops it any more: the page goes, and what came of it is said in the thread)
            if d.deleting() { return Did::Closed; }
            *slot = None;
            return Did::Kept;
        }
        if d.deleting() { app.session.note = format!("{} is being deleted", d.name); }
        let Now::Asks { typed, seen: true, .. } = &mut d.now else { return Did::Kept };
        match key {
            KeyCode::Enter if typed.as_str() == "remove" => d.go(app),
            KeyCode::Enter => app.session.note = "Type remove to delete it".into(),
            KeyCode::Backspace => { typed.pop(); }
            KeyCode::Char(c) => typed.push(c),
            _ => {}
        }
        Did::Kept
    }

    pub(super) fn paste(&self, app: &mut App) { app.session.note = "Type it yourself: a paste deletes nothing".into(); }

    pub(super) fn unsaved(&self) -> bool { self.deleting() || matches!(&self.now, Now::Asks { typed, .. } if !typed.is_empty()) }

    /// The page goes: what came of it is said, or that it is not over.
    pub(super) fn leave(slot: &mut Option<Self>, app: &mut App) {
        if !slot.as_ref().is_some_and(Self::deleting) { return; }
        Self::tick(slot, app, true);
        match slot.take() {
            Some(Self { name, now: Now::Stays(why), .. }) => app.session.note = format!("{name} · {why}"),
            Some(Self { name, project, now: Now::Deleting(_, later), .. }) => {
                app.session.note = format!("{name} is still being deleted");
                // (this window's own project is read by `refresh_projects`)
                if project != app.sidebar_root() { app.sidebar.reading_trees = Some(later); }
            }
            _ => {}
        }
    }

    fn says(&self) -> Vec<Line<'static>> {
        let head = |says: String, more: String| Line::from(vec![Span::styled(says, HOME_TEXT.bold()), Span::styled(more, HOME_TEXT)]);
        let (asks, meta) = (format!("Delete {}?", self.name), |s: String| Line::styled(s, HOME_META));
        match &self.now {
            Now::Looking(_) => vec![head(asks, String::new()), meta("Looking at what is in it…".into())],
            Now::Asks { found, .. } => {
                // its second line is what becomes of the branch
                let kept = removal::describe(found).lines().nth(1).unwrap_or_default().to_owned();
                vec![head(asks, format!("  {kept}")), meta(format!("{} · nothing uncommitted, nothing running", home_path(Path::new(&found.path))))]
            }
            Now::Stays(why) => vec![head(self.name.clone(), String::new()), meta(why.clone())],
            Now::Deleting(..) => vec![head(format!("Deleting {}…", self.name), String::new()), meta(home_path(Path::new(&self.key.path)))],
        }
    }

    /// The rows it wants at this width, the rule over it with them.
    pub(super) fn height(&self, width: u16) -> u16 {
        // (words wrap: any two rows that follow hold more than one row's cells, so twice as many are always enough)
        let rows = |l: &Line| match l.width().div_ceil(width.max(1) as usize) { 0 | 1 => 1, n => 2 * n };
        1 + self.says().iter().map(rows).sum::<usize>() as u16 + if matches!(self.now, Now::Asks { .. }) { 2 } else { 0 }
    }

    pub(super) fn draw(&mut self, app: &App, frame: &mut Frame, area: Rect) {
        let Rect { x, y, width: w, height: h } = area;
        if w == 0 || h == 0 { return; }
        let (whole, says) = (h >= self.height(w), self.says());
        put(frame, x, y, w, Line::styled("─".repeat(w as usize), branch()));
        let field = matches!(self.now, Now::Asks { .. });
        let room = Rect { y: y + 1, height: (h - 1).saturating_sub(u16::from(field)), ..area };
        frame.render_widget(Paragraph::new(says).wrap(Wrap { trim: true }), room);
        let Now::Asks { typed, seen, .. } = &mut self.now else { return };
        let mut line = vec![Span::styled("❯ ", Style::new().fg(accent())), Span::styled(format!("{typed}▍"), HOME_TEXT), Span::styled("    type remove to delete it", HOME_META)];
        if !whole { line = vec![Span::styled(LARGER, HOME_META)]; }
        if h > 1 { put(frame, x, y + h - 1, w, Line::from(line)); }
        if !whole { *seen = false; }
        else if !covered(app, frame.area().width) && app.overlay == Overlay::None { *seen = true; }
    }

    pub(super) fn hints(&self, app: &App) -> Line<'static> {
        match self.now {
            Now::Asks { .. } => keys(app, &[("enter", "delete"), ("esc", "keep it")]),
            Now::Deleting(..) => keys(app, &[("esc", "leave it to finish")]),
            _ => keys(app, &[("esc", "back")]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_comments::{alone, app};
    use std::time::Duration;

    /// Stand-ins, told by files in the project's folder: `wait` holds them, `break` has the second one die.
    fn held(root: &str) { while Path::new(root).join("wait").exists() { std::thread::sleep(Duration::from_millis(5)); } }

    fn look(root: &str, tree: &Worktree, _: &Path) -> Result<Preview, String> {
        held(root);
        Ok(Preview { name: tree.name.clone(), path: tree.path.clone(), branch: Some("feature".into()), stamp: "found".into(), ..Default::default() })
    }

    fn remove(root: &str, path: &str, stamp: Option<&str>, ignored: bool) -> Result<String, String> {
        use std::io::Write;
        let mut log = std::fs::File::options().create(true).append(true).open(Path::new(root).join("log")).unwrap();
        writeln!(log, "{path} {stamp:?} {ignored}").unwrap();
        held(root);
        assert!(!Path::new(root).join("break").exists());
        std::fs::write(Path::new(root).join("ended"), "").unwrap();
        Ok("removed it".into())
    }

    const STANDS_IN: Ways = Ways { look, remove };

    fn tree(path: &str) -> (Key, Worktree) {
        (Key { path: path.into(), ..Default::default() }, Worktree { name: "shop.one".into(), path: path.into(), branch: "feature".into(), ..Default::default() })
    }

    fn asked(app: &App, root: &str, ways: Ways, (key, tree): (Key, Worktree)) -> Option<Delete> { Some(Delete::ask(app, root, &key, &tree, "one", ways).unwrap()) }

    /// Till a thread of its own has said something.
    fn news(d: &mut Option<Delete>, app: &mut App) {
        for _ in 0..2000 {
            if Delete::tick(d, app, true) { return; }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("nothing was heard");
    }

    fn drawn(d: &mut Option<Delete>, app: &App, w: u16, h: u16) -> String {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| d.as_mut().unwrap().draw(app, f, f.area())).unwrap();
        terminal.backend().to_string()
    }

    fn types(d: &mut Option<Delete>, app: &mut App, keys: &str) {
        for c in keys.chars() { Delete::key(d, app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }); }
    }

    fn log(root: &str) -> String { std::fs::read_to_string(Path::new(root).join("log")).unwrap_or_default() }

    fn folder() -> String { std::env::current_dir().unwrap().canonicalize().unwrap().to_str().unwrap().into() }

    #[test]
    fn only_the_word_typed_after_the_question_was_seen_deletes_and_once() {
        alone("pages::worktrees::delete::tests::only_the_word_typed_after_the_question_was_seen_deletes_and_once", || {
            let ((mut app, _tx), root) = (app(), folder());
            let mut d = asked(&app, &root, STANDS_IN, tree("/work/shop.one"));
            types(&mut d, &mut app, "remove\n");
            news(&mut d, &mut app);
            types(&mut d, &mut app, "remove\n");
            // nor where it was not all in sight, or under the palette
            assert!(drawn(&mut d, &app, 80, 3).contains(LARGER));
            types(&mut d, &mut app, "remove\n");
            app.overlay = Overlay::Palette;
            drawn(&mut d, &app, 80, 5);
            types(&mut d, &mut app, "remove\n");
            app.overlay = Overlay::None;
            let screen = drawn(&mut d, &app, 80, 5);
            assert!(["Delete one?", "Branch feature stays", "/work/shop.one", "❯ ▍"].iter().all(|s| screen.contains(s)), "{screen}");
            for not in ["\n", "remov\n", "ed\n"] { types(&mut d, &mut app, not); }
            d.as_ref().unwrap().paste(&mut app);
            assert!(d.as_ref().unwrap().unsaved() && log(&root).is_empty());
            types(&mut d, &mut app, "\n");
            assert!(d.as_ref().unwrap().unsaved() && log(&root).is_empty(), "“removed” is not the word");
            Delete::key(&mut d, &mut app, KeyCode::Backspace);
            std::fs::write("wait", "").unwrap();
            types(&mut d, &mut app, "\n\nremove\n");
            assert_eq!(Delete::key(&mut d, &mut app, KeyCode::Esc), Did::Closed, "it is not kept any more");
            // it is gone from the list before the word comes
            assert!(!Delete::tick(&mut d, &mut app, false) && d.is_some());
            std::fs::remove_file("wait").unwrap();
            news(&mut d, &mut app);
            assert!(d.is_none() && app.session.note == "removed it");
            assert_eq!(log(&root), "/work/shop.one Some(\"found\") false\n");
        });
    }

    #[test]
    fn it_closes_with_its_worktree_and_esc_keeps_that() {
        alone("pages::worktrees::delete::tests::it_closes_with_its_worktree_and_esc_keeps_that", || {
            let ((mut app, _tx), root) = (app(), folder());
            for goes in [true, false] {
                let mut d = asked(&app, &root, STANDS_IN, tree("/work/shop.one"));
                news(&mut d, &mut app);
                drawn(&mut d, &app, 80, 5);
                types(&mut d, &mut app, "remove");
                if goes { assert!(Delete::tick(&mut d, &mut app, false) && app.session.note.contains("one is no longer in the list")); }
                else { assert_eq!(Delete::key(&mut d, &mut app, KeyCode::Esc), Did::Kept); }
                assert!(d.is_none());
                types(&mut d, &mut app, "\n");
            }
            assert!(log(&root).is_empty());
        });
    }

    #[test]
    fn what_came_of_it_is_said_when_the_page_has_gone_and_when_it_is_not_known() {
        alone("pages::worktrees::delete::tests::what_came_of_it_is_said_when_the_page_has_gone_and_when_it_is_not_known", || {
            let ((mut app, _tx), root) = (app(), folder());
            let (tx, rx) = mpsc::channel();
            app.session.tx = tx;
            // (another project than the window's)
            app.world = Some(crate::PlaceState { worktrees: vec![Worktree { path: "/work/other".into(), main: true, ..Default::default() }], ..Default::default() });
            for (breaks, closed) in [(false, true), (true, true), (true, false)] {
                if breaks { std::fs::write("break", "").unwrap(); }
                let mut d = asked(&app, &root, STANDS_IN, tree("/work/shop.one"));
                news(&mut d, &mut app);
                drawn(&mut d, &app, 80, 5);
                std::fs::write("wait", "").unwrap();
                types(&mut d, &mut app, "remove\n");
                if closed {
                    Delete::leave(&mut d, &mut app);
                    assert_eq!(app.session.note, "one is still being deleted");
                    assert!(d.is_none());
                }
                std::fs::remove_file("wait").unwrap();
                if closed {
                    let Ok(Msg::Failed(said)) = rx.recv_timeout(Duration::from_secs(10)) else { panic!("nothing was said") };
                    assert_eq!(said, if breaks { format!("one · {LOST}") } else { "removed it".into() });
                    let list = app.sidebar.reading_trees.take().unwrap().recv_timeout(Duration::from_secs(10));
                    assert_eq!(list.unwrap().0, root, "and its project's list is read after that");
                } else {
                    news(&mut d, &mut app);
                    assert!(drawn(&mut d, &app, 80, 5).contains("It is not known whether it was deleted"));
                }
            }
        });
    }

    #[test]
    fn an_answer_sent_just_as_the_page_goes_is_still_said() {
        alone("pages::worktrees::delete::tests::an_answer_sent_just_as_the_page_goes_is_still_said", || {
            let ((mut app, _tx), root) = (app(), folder());
            let (tx, rx) = mpsc::channel();
            app.session.tx = tx;
            let mut d = asked(&app, &root, STANDS_IN, tree("/work/shop.one"));
            news(&mut d, &mut app);
            drawn(&mut d, &app, 80, 5);
            types(&mut d, &mut app, "remove\n");
            for _ in 0..2000 { if Path::new("ended").exists() { break; } std::thread::sleep(Duration::from_millis(5)); }
            // it stands in its send: the page had looked before that, and goes now
            std::thread::sleep(Duration::from_millis(200));
            drop(d.take());
            assert!(matches!(rx.recv_timeout(Duration::from_secs(10)), Ok(Msg::Failed(said)) if said == "removed it"));
        });
    }

    #[test]
    fn elsewhere_the_main_one_and_the_one_in_hand_are_refused() {
        alone("pages::worktrees::delete::tests::elsewhere_the_main_one_and_the_one_in_hand_are_refused", || {
            let ((mut app, _tx), root) = (app(), folder());
            let (mut there, w) = tree("/work/shop.one");
            there.machine = "box".into();
            assert_eq!(Delete::ask(&app, &root, &there, &w, "one", STANDS_IN).err().as_deref(), Some("Delete it on box"));
            let (in_hand, mut main) = (tree(&app.checkout().to_string_lossy()), tree("/work/shop"));
            main.1.main = true;
            for t in [in_hand, main] {
                let mut d = asked(&app, &root, WAYS, t);
                news(&mut d, &mut app);
                let screen = drawn(&mut d, &app, 80, 5);
                assert!(screen.contains("main and current checkouts must stay") && !screen.contains('❯'), "{screen}");
            }
        });
    }

    #[test]
    fn in_a_real_repository_only_what_was_shown_goes() {
        alone("pages::worktrees::delete::tests::in_a_real_repository_only_what_was_shown_goes", || {
            let ((mut app, _tx), home) = (app(), folder());
            // (not the checkout in hand, which is this folder)
            let root = format!("{home}/shop");
            std::fs::create_dir(&root).unwrap();
            let git = |args: &[&str]| {
                let out = std::process::Command::new("git").current_dir(&root).args(["-c", "user.name=t", "-c", "user.email=t@example.org"]).args(args).output().unwrap();
                assert!(out.status.success(), "{args:?} {out:?}");
            };
            git(&["init", "-q", "-b", "main"]);
            std::fs::write(format!("{root}/.gitignore"), ".env\n").unwrap();
            git(&["add", "."]);
            git(&["commit", "-qm", "start"]);
            let made = mallee_branches::Repo::open(Path::new(&root)).unwrap().create("feature", None, Some("one")).unwrap();
            let path = made.path.to_str().unwrap().to_owned();
            let ask = |app: &mut App| {
                let mut d = asked(app, &root, WAYS, tree(&path));
                news(&mut d, app);
                (drawn(&mut d, app, 160, 8), d)
            };

            // a file that git ignores is named, and there is nothing to type into
            std::fs::write(made.path.join(".env"), "secret").unwrap();
            let (screen, mut d) = ask(&mut app);
            assert!(screen.contains(".env") && !screen.contains('❯'), "{screen}");
            // with the command that can
            let Now::Stays(why) = &d.as_ref().unwrap().now else { panic!("{screen}") };
            assert!(["preview", "remove"].iter().all(|does| why.contains(&format!("mallee worktree {does} '{root}' '{path}'"))) && why.ends_with("--include-ignored"), "{why}");
            types(&mut d, &mut app, "remove\n");
            assert!(matches!(d.as_ref().unwrap().now, Now::Stays(_)));
            std::fs::remove_file(made.path.join(".env")).unwrap();

            // changed after it was shown: nothing goes
            for late in ["notes", ".env"] {
                let (screen, mut d) = ask(&mut app);
                assert!(screen.contains("Branch feature stays"), "{screen}");
                std::fs::write(made.path.join(late), "mine").unwrap();
                types(&mut d, &mut app, "remove\n");
                news(&mut d, &mut app);
                assert!(matches!(d.as_ref().unwrap().now, Now::Stays(_)) && made.path.join(late).is_file());
                std::fs::remove_file(made.path.join(late)).unwrap();
            }

            // one that lies in it and has lost its .git: Git takes that folder for the outer one, which stays
            let inner = format!("{path}/inner");
            git(&["worktree", "add", "-q", "-b", "inner", &inner]);
            for file in std::fs::read_dir(&inner).unwrap() { std::fs::remove_file(file.unwrap().path()).unwrap(); }
            let mut d = asked(&app, &root, WAYS, tree(&inner));
            news(&mut d, &mut app);
            let screen = drawn(&mut d, &app, 200, 8);
            assert!(screen.contains("lost its .git") && !screen.contains('❯'), "{screen}");
            std::fs::remove_dir(&inner).unwrap();

            let (_, mut d) = ask(&mut app);
            types(&mut d, &mut app, "remove\n");
            news(&mut d, &mut app);
            assert!(d.is_none() && !made.path.exists(), "{}", app.session.note);
            git(&["rev-parse", "--verify", "feature"]);
        });
    }
}
