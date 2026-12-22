use super::*;
use crate::{Catalog, State, ThreadKey, catalog::Day};
use gpui::{TestAppContext, VisualTestContext, size};
use std::process::Command;

struct Fixture {
    top: PathBuf,
    dir: PathBuf,
}

/// A repository of its own with two notes: one of three versions with a comment, one of one.
fn fixture(name: &str) -> Fixture {
    let top = std::env::temp_dir().join(format!("mallee-notes-{name}-{}", std::process::id()));
    std::fs::create_dir(&top).unwrap();
    assert!(Command::new("git").args(["init", "-qb", "main"]).arg(&top).status().unwrap().success());
    let dir = notes::repo_dir_in(&top).unwrap();
    let mut store = Notes::open(&dir).unwrap();
    let mut write = |slug: &str, title: &str, body: &str, by: &str| {
        store.write(slug, Some(title.into()), Some("What leaves".into()), body.into(), None, by, None).unwrap();
    };
    write("plan/roadmap", "Roadmap", "What shipped.", "claude");
    write("plan/relay", "Sharing a thread", "# Sharing a thread\n\nFirst.\n\n## Joining\n\nSee posts by default.", "you");
    write("plan/relay", "Sharing a thread", "# Sharing a thread\n\nFirst.\n\n## Joining\n\nSee past posts.", "claude");
    write("plan/relay", "Sharing a thread", "# Sharing a thread\n\nFirst.\n\n## Joining\n\nSee future posts.", "codex");
    store.comment_at("plan/relay", "future posts", 0, "And quotes?", "claude").unwrap();
    Fixture { top, dir }
}

fn open<'a>(f: &Fixture, app: &'a mut TestAppContext) -> (Entity<Shell>, &'a mut VisualTestContext) {
    app.set_global(Theme::dark());
    app.update(|cx| cx.bind_keys(crate::bindings(cfg!(target_os = "macos"))));
    let head = || mallee::types::ConversationHead { cwd: f.top.to_str().unwrap().into(), pane: "%1".into(), ..Default::default() };
    let thread = |project| crate::Thread {
        head: head(), pane: None, state: State::Idle, project, remote: None, subs: vec![], day: Day::Today, started: 0,
    };
    let data = Catalog {
        projects: vec![crate::Project { root: f.top.to_str().unwrap().into(), threads: vec![thread(Some(0))] }],
        koala: crate::Thread { head: Default::default(), ..thread(None) },
        unread: Default::default(),
    };
    let (shell, cx) = app.add_window_view(|_, _| Shell { data: Some(data), selected: Some(ThreadKey::Pane("%1".into())), ..Default::default() });
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();
    (shell, cx)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn write_text(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

#[test]
fn the_place_lists_searches_reads_answers_comments_and_restores_versions() {
    let f = fixture("place");
    let mut app = TestAppContext::single();
    let (shell, cx) = open(&f, &mut app);
    click(cx, "sidebar-notes");
    let view = shell.read_with(cx, |s, _| s.notes.clone().unwrap());
    let slugs = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.listed().iter().map(|n| n.slug.clone()).collect::<Vec<_>>());
    assert_eq!(slugs(cx).len(), 2);
    // Typing filters by a note's text, not only its title; Enter opens the picked one.
    write_text(cx, "shipped");
    assert_eq!(slugs(cx), ["plan/roadmap"]);
    keys(cx, "escape");
    assert_eq!(slugs(cx).len(), 2);
    click(cx, "notes-sort");
    click(cx, "notes-sort-Title");
    assert_eq!(slugs(cx), ["plan/roadmap", "plan/relay"]);
    // Back from a thread, the keys are the list's again.
    let away_and_back = |cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| s.select(ThreadKey::Pane("%1".into()), cx));
        cx.run_until_parked();
        click(cx, "sidebar-notes");
    };
    away_and_back(cx);
    keys(cx, "down enter");
    assert_eq!(view.read_with(cx, |v, _| v.page.clone()), Page::Note("plan/relay".into()));

    // The comment sits beside its words; a reply joins it, Resolve closes both.
    let card = cx.debug_bounds("notes-talk-1").unwrap();
    assert!(card.left() > cx.debug_bounds("notes-title").unwrap().right());
    click(cx, "notes-reply");
    write_text(cx, "Hide them");
    keys(cx, "enter");
    let comments = || Notes::open(&f.dir).unwrap().comments(Some("plan/relay")).unwrap();
    let said: Vec<_> = comments().into_iter().map(|c| (c.by, c.text, c.quote)).collect();
    assert_eq!(said[1], ("you".into(), "Hide them".into(), "future posts".into()));
    // Narrow: the card goes under the words.
    cx.simulate_resize(size(px(900.), px(900.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("notes-talk-1").unwrap().left() < cx.debug_bounds("notes-title").unwrap().right());
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();
    click(cx, "notes-resolve");
    assert_eq!(comments(), []);
    assert!(cx.debug_bounds("notes-talk-1").is_none());

    // Versions: the one before first, then the picked one, restored as a new version.
    click(cx, "notes-versions");
    let changed = |cx: &mut VisualTestContext| {
        view.read_with(cx, |v, _| {
            let (version, changes) = v.shelf.as_ref().unwrap().as_ref().unwrap().old.clone().unwrap();
            (version, changes.into_iter().map(|c| (c.heading, c.old.unwrap(), c.new.unwrap())).collect::<Vec<_>>())
        })
    };
    let one = |old: &str| vec![("Joining".to_owned(), old.to_owned(), "See future posts.".to_owned())];
    assert_eq!(changed(cx), (2, one("See past posts.")));
    // Down is the older one, up the newer, and neither goes past the ends.
    cx.simulate_keystrokes("up");
    assert_eq!(changed(cx).0, 2);
    cx.simulate_keystrokes("down down");
    assert_eq!(changed(cx).0, 1);
    away_and_back(cx);
    cx.simulate_keystrokes("up");
    assert_eq!(changed(cx).0, 2);
    click(cx, "notes-v1");
    assert_eq!(changed(cx), (1, one("See posts by default.")));
    click(cx, "notes-restore");
    let now = Notes::open(&f.dir).unwrap().read("plan/relay").unwrap().unwrap();
    assert_eq!((now.version, now.by.as_str(), now.body.contains("by default")), (4, "you", true));
    assert_eq!(view.read_with(cx, |v, _| (v.page.clone(), v.note().unwrap().version)), (Page::Note("plan/relay".into()), 4));

    // An agent's write shows by itself.
    Notes::open(&f.dir).unwrap().write("plan/relay", None, None, "New words.".into(), None, "codex", None).unwrap();
    cx.executor().advance_clock(RECHECK);
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.note().unwrap().body.clone()), "New words.");

    // ⌘W leaves Notes for the thread; the sidebar brings the page back.
    cx.update(|_, cx| {
        cx.on_action(|_: &crate::Close, cx| crate::close(cx));
    });
    keys(cx, "secondary-w");
    assert!(cx.debug_bounds("tab-0").is_some() && cx.debug_bounds("notes-title").is_none());
    click(cx, "sidebar-notes");
    assert!(cx.debug_bounds("notes-title").is_some());
    std::fs::remove_dir_all(&f.top).unwrap();
}

#[test]
fn an_edit_is_kept_until_saved_and_never_writes_over_what_it_has_not_seen() {
    let f = fixture("edit");
    let mut app = TestAppContext::single();
    let (shell, cx) = open(&f, &mut app);
    let read = |slug: &str| Notes::open(&f.dir).unwrap().read(slug).unwrap();
    let slug = "plan/relay";
    shell.update(cx, |s, cx| s.open_tab(Tab::Note(slug.into()), cx));
    cx.run_until_parked();
    let tab = |cx: &mut VisualTestContext| shell.read_with(cx, |s, cx| s.active_tab().map(|t| s.tab_label(t, cx)));
    assert_eq!(tab(cx).as_deref(), Some("Sharing a thread"));
    // Saving nothing makes no version. The title's heading is not shown twice, and is kept.
    click(cx, "notes-Edit");
    keys(cx, "secondary-s");
    assert_eq!(read(slug).unwrap().version, 3);
    click(cx, "notes-Edit");
    write_text(cx, "Mine.");
    keys(cx, "enter");
    // Not left behind by Escape or by closing its tab.
    keys(cx, "escape");
    shell.update(cx, |s, cx| s.close_tab(cx));
    cx.run_until_parked();
    assert!(tab(cx).is_some() && cx.debug_bounds("notes-problem").is_some());
    // An agent wrote meanwhile: refused, then saved after it when asked to.
    Notes::open(&f.dir).unwrap().write(slug, None, None, "Theirs.".into(), None, "codex", None).unwrap();
    click(cx, "notes-Save");
    assert_eq!(read(slug).unwrap().body, "Theirs.");
    assert!(cx.debug_bounds("notes-moved").is_some());
    click(cx, "notes-over");
    let now = read(slug).unwrap();
    assert_eq!((now.version, now.by.as_str()), (5, "you"));
    assert!(now.body.starts_with("# Sharing a thread\n\nMine.\nFirst."), "{}", now.body);
    shell.update(cx, |s, cx| s.close_tab(cx));
    assert_eq!(tab(cx), None);

    // A new note needs a title, and never takes the name of one there is.
    Notes::open(&f.dir).unwrap().write("roadmap", Some("Roadmap".into()), None, "Old.".into(), None, "codex", None).unwrap();
    click(cx, "sidebar-notes");
    click(cx, "notes-New Note");
    click(cx, "notes-Save");
    assert!(cx.debug_bounds("notes-problem").is_some());
    write_text(cx, "Roadmap");
    // A thread and back keeps the edit.
    shell.update(cx, |s, cx| s.select(ThreadKey::Pane("%1".into()), cx));
    click(cx, "sidebar-notes");
    assert!(cx.debug_bounds("field-Title").is_some());
    click(cx, "field-Write in Markdown");
    write_text(cx, "New.");
    click(cx, "notes-Save");
    assert_eq!(read("roadmap").unwrap().body, "Old.");
    assert_eq!(read("roadmap-2").unwrap().body, "New.");
    std::fs::remove_dir_all(&f.top).unwrap();
}

fn write(dir: &Path, slug: &str, body: &str, by: &str) {
    Notes::open(dir).unwrap().write(slug, None, None, body.into(), None, by, None).unwrap();
}

fn read(dir: &Path, slug: &str) -> Note {
    Notes::open(dir).unwrap().read(slug).unwrap().unwrap()
}

#[test]
fn restoring_waits_for_a_version_not_shown_and_an_edit_can_be_saved_over_one() {
    let f = fixture("moved");
    let mut app = TestAppContext::single();
    let (shell, cx) = open(&f, &mut app);
    let slug = "plan/relay";
    click(cx, "sidebar-notes");
    let view = shell.read_with(cx, |s, _| s.notes.clone().unwrap());
    view.update(cx, |v, cx| v.go(Page::Versions(slug.into(), None), cx));
    cx.run_until_parked();
    write(&f.dir, slug, "Theirs.", "codex");
    click(cx, "notes-restore");
    assert_eq!((read(&f.dir, slug).version, read(&f.dir, slug).body.as_str()), (4, "Theirs."));
    assert!(cx.debug_bounds("notes-problem").is_some());
    // Shown now, it can be.
    click(cx, "notes-restore");
    assert_eq!(read(&f.dir, slug).version, 5);

    // Met on save, then the text put back as it was: still saved over theirs when asked.
    click(cx, "notes-Edit");
    let was = read(&f.dir, slug).body;
    write_text(cx, "x");
    write(&f.dir, slug, "Theirs again.", "codex");
    click(cx, "notes-Save");
    click(cx, "field-Write in Markdown");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(notes::body_without_title(&was, "Sharing a thread").into()));
    keys(cx, "secondary-a secondary-v");
    // Pressed while another write runs: nothing is lost or taken as seen.
    view.update(cx, |v, _| v.busy = true);
    click(cx, "notes-over");
    view.update(cx, |v, _| v.busy = false);
    assert!(view.read_with(cx, |v, _| v.draft.as_ref().is_some_and(|d| d.moved.is_some() && d.note.as_ref().unwrap().1 == 5)));
    click(cx, "notes-over");
    assert_eq!((read(&f.dir, slug).version, read(&f.dir, slug).body), (7, was));
    std::fs::remove_dir_all(&f.top).unwrap();
}

#[test]
fn notes_follow_the_project_and_never_mix_two() {
    let (f, other) = (fixture("one"), fixture("two"));
    let mut app = TestAppContext::single();
    let (shell, cx) = open(&f, &mut app);
    let project = |f: &Fixture| crate::Project { root: f.top.to_str().unwrap().into(), threads: vec![] };
    shell.update(cx, |s, _| s.data.as_mut().unwrap().projects.push(project(&other)));
    click(cx, "sidebar-notes");
    let view = shell.read_with(cx, |s, _| s.notes.clone().unwrap());
    let shown = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| (v.dir.clone(), v.page.clone()));
    let leave = |cx: &mut VisualTestContext, project: usize| {
        shell.update(cx, |s, _| (s.in_notes, s.project) = (false, project));
        click(cx, "sidebar-notes");
    };
    // An edit left open is not dropped for the other project's notes.
    click(cx, "notes-New Note");
    write_text(cx, "Mine");
    leave(cx, 1);
    assert_eq!(shown(cx).0.as_ref(), Some(&f.dir));
    assert!(cx.debug_bounds("notes-problem").is_some());
    click(cx, "notes-Cancel");
    click(cx, "sidebar-notes");
    assert_eq!(shown(cx), (Some(other.dir.clone()), Page::List));

    // Edit pressed, then another place opened before the note was read: it does not open there.
    let first = Place { name: "one".into(), root: Some(f.top.clone()) };
    view.update(cx, |v, cx| {
        v.go(Page::Note("plan/relay".into()), cx);
        v.edit(cx);
        v.switch(first, cx);
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.draft.is_none()));
    assert_eq!(shown(cx), (Some(f.dir.clone()), Page::List));

    // Saved before the notes folder was found: found then, not dropped.
    click(cx, "notes-New Note");
    write_text(cx, "Early");
    view.update(cx, |v, cx| {
        v.dir = None;
        v.save(cx);
    });
    cx.run_until_parked();
    assert_eq!(read(&f.dir, "early").title, "Early");

    // Cancelled while it saved, and another begun: the first's name and version are not given to it.
    view.update(cx, |v, cx| v.go(Page::Note("early".into()), cx));
    cx.run_until_parked();
    click(cx, "notes-Edit");
    write_text(cx, "More.");
    view.update(cx, |v, cx| {
        v.save(cx);
        v.draft = None;
        v.draft(None, Unsaved::default(), cx);
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.draft.as_ref().unwrap().note.is_none()));
    assert!(read(&f.dir, "early").body.contains("More."));
    view.update(cx, |v, _| v.draft = None);

    // A folder that keeps no notes says so and offers no new one.
    let plain = std::env::temp_dir().join(format!("mallee-notes-plain-{}", std::process::id()));
    std::fs::create_dir(&plain).unwrap();
    view.update(cx, |v, cx| v.switch(Place { name: "plain".into(), root: Some(plain.clone()) }, cx));
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| matches!(v.shelf, Some(Err(_)))));
    assert!(cx.debug_bounds("notes-New Note").is_none());
    for dir in [&f.top, &other.top, &plain] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_note_is_seen_only_on_screen_and_opened_from_the_threads_project() {
    let f = fixture("seen");
    let mut app = TestAppContext::single();
    let (shell, cx) = open(&f, &mut app);
    let unseen = || Notes::open(&f.dir).unwrap().unseen().unwrap().iter().any(|n| n.slug == "plan/relay");
    // The thread runs in a repository of its own inside the project; the listed notes are the project's.
    let inner = f.top.join("inner");
    assert!(Command::new("git").args(["init", "-qb", "main"]).arg(&inner).status().unwrap().success());
    shell.update(cx, |s, cx| {
        s.data.as_mut().unwrap().projects[0].threads[0].head.cwd = inner.to_str().unwrap().into();
        s.open_tab(Tab::Note("plan/relay".into()), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("notes-title").is_some());
    assert!(!unseen());
    // Behind the thread it is read again, not seen.
    shell.update(cx, |s, cx| s.activate_tab(0, cx));
    write(&f.dir, "plan/relay", "Newer.", "codex");
    cx.executor().advance_clock(RECHECK);
    cx.run_until_parked();
    assert!(unseen());
    shell.update(cx, |s, cx| s.activate_tab(1, cx));
    cx.run_until_parked();
    assert!(!unseen());

    // Resolve closes what is still open when an agent has resolved one of them.
    let mut store = Notes::open(&f.dir).unwrap();
    store.resolve(1).unwrap();
    let ids = ["One", "Two"].map(|text| store.comment("plan/relay", "Newer.", text, "claude").unwrap());
    cx.executor().advance_clock(RECHECK);
    cx.run_until_parked();
    store.resolve(ids[0]).unwrap();
    click(cx, "notes-resolve");
    assert!(store.comments(Some("plan/relay")).unwrap().iter().all(|c| !ids.contains(&c.id)));
    std::fs::remove_dir_all(&f.top).unwrap();
}

#[test]
fn files_alone_are_read_without_making_a_database_and_a_summary_is_a_change() {
    let dir = std::env::temp_dir().join(format!("mallee-notes-files-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("a.md"), "# A\n\nWords.").unwrap();
    let shelf = Shelf::read(&dir, &Page::Note("a".into()), None).unwrap();
    assert_eq!((shelf.notes.len(), shelf.notes[0].title.as_str()), (1, "A"));
    assert!(!dir.join("notes.db").exists());
    std::fs::remove_dir_all(&dir).unwrap();

    let now = Note { title: "A".into(), summary: "New".into(), body: "Same.".into(), ..Default::default() };
    let change = PassageChange { heading: "Summary".into(), old: Some("Old".into()), new: Some("New".into()) };
    assert_eq!(notes::changes("A", "Old", "Same.", &now), [change]);
}

/// Selects with the mouse from one place to another.
fn drag(cx: &mut VisualTestContext, from: gpui::Point<Pixels>, to: gpui::Point<Pixels>) {
    cx.simulate_mouse_down(from, gpui::MouseButton::Left, Default::default());
    cx.simulate_mouse_move(to, gpui::MouseButton::Left, Default::default());
    cx.simulate_mouse_up(to, gpui::MouseButton::Left, Default::default());
    cx.run_until_parked();
}

#[test]
fn a_comment_goes_on_the_words_selected_or_says_why_not_and_keeps_what_was_typed() {
    let f = fixture("comment");
    let mut app = TestAppContext::single();
    let (shell, cx) = open(&f, &mut app);
    let slug = "plan/relay";
    let comments = || Notes::open(&f.dir).unwrap().comments(Some(slug)).unwrap();
    shell.update(cx, |s, cx| s.open_tab(Tab::Note(slug.into()), cx));
    cx.run_until_parked();
    let view = shell.read_with(cx, |s, _| s.current_tabs().unwrap().notes[&Tab::Note(slug.into())].clone());
    // The blocks: "First.", "Joining" (a heading), "See future posts."
    let block = |cx: &mut VisualTestContext, id| cx.debug_bounds(id).unwrap();
    let line = |b: gpui::Bounds<Pixels>| (gpui::point(b.left() + px(1.), b.center().y), gpui::point(b.right() - px(1.), b.center().y));

    // Part of a line, by the mouse, then the key: on those words, beside them, and over another comment's.
    let (left, _) = line(block(cx, "notes-block-2"));
    drag(cx, left, left + gpui::point(px(80.), px(0.)));
    let texts = ["First.", "Joining", "See future posts."].map(str::to_owned);
    let (quote, _) = view.read_with(cx, |v, _| v.selected.clone().unwrap().quote(&texts)).unwrap();
    assert!(texts[2].starts_with(&quote) && quote.len() > 4 && quote.len() < texts[2].len(), "{quote}");
    assert!(cx.debug_bounds("notes-comment").is_some());
    keys(cx, "c");
    write_text(cx, "Says cc who?");
    keys(cx, "enter");
    let said = comments().pop().unwrap();
    assert_eq!((said.quote.as_str(), said.occurrence, said.text.as_str(), said.by.as_str()), (quote.as_str(), 0, "Says cc who?", "you"));
    let card = cx.debug_bounds("notes-talk-2").unwrap();
    assert!(card.left() > block(cx, "notes-block-2").right());
    assert!(cx.debug_bounds("notes-new-comment").is_none());

    // Over a heading and a paragraph: said plainly, nothing to press.
    let (heading, _) = line(block(cx, "notes-block-1"));
    let (_, end) = line(block(cx, "notes-block-2"));
    drag(cx, heading, end);
    assert!(cx.debug_bounds("notes-why-not").is_some() && cx.debug_bounds("notes-comment").is_none());
    // A click takes the selection back.
    drag(cx, heading, heading);
    assert!(cx.debug_bounds("notes-new-comment").is_none());

    // The words change while the comment is written: refused, the text kept, then sent on the words selected next.
    let (left, right) = line(block(cx, "notes-block-0"));
    drag(cx, left, right);
    click(cx, "notes-comment");
    write_text(cx, "Which?");
    write(&f.dir, slug, "Second.\n\nSecond.", "codex");
    keys(cx, "enter");
    assert_eq!(comments().len(), 2);
    assert!(cx.debug_bounds("notes-why-not").is_some());
    // Not dropped for an edit, a reply or a closed tab either.
    click(cx, "notes-Edit");
    shell.update(cx, |s, cx| s.close_tab(cx));
    cx.run_until_parked();
    let (left, right) = line(block(cx, "notes-block-1"));
    drag(cx, left, right);
    click(cx, "field-Comment");
    keys(cx, "enter");
    let said = comments().pop().unwrap();
    assert_eq!((said.quote.as_str(), said.occurrence, said.text.as_str()), ("Second.", 1, "Which?"));
    assert!(view.read_with(cx, |v, _| v.writing.is_none() && v.selected.is_none() && v.problem.is_none()));

    // Code says it can't be marked.
    write(&f.dir, slug, "```\nlet a = 1;\n```", "codex");
    cx.executor().advance_clock(RECHECK);
    cx.run_until_parked();
    let (left, right) = line(block(cx, "notes-block-0"));
    drag(cx, left, right);
    assert!(cx.debug_bounds("notes-why-not").is_some() && cx.debug_bounds("notes-comment").is_none());
    std::fs::remove_dir_all(&f.top).unwrap();
}

#[test]
fn a_thread_that_turns_up_opens_behind_notes_and_new_thread_leaves_them() {
    let f = fixture("behind");
    let mut app = TestAppContext::single();
    let (shell, cx) = open(&f, &mut app);
    // New thread offered with nothing on it gives way to the first thread listed: selected, but not over the notes.
    shell.update(cx, |s, cx| {
        s.agents = Some(Default::default());
        (s.selected, s.document) = (None, None);
        s.offer_new_thread(cx);
    });
    click(cx, "sidebar-notes");
    shell.update(cx, |s, cx| s.follow_new_thread(cx));
    cx.run_until_parked();
    assert!(shell.read_with(cx, |s, _| s.selected.is_some() && s.new_thread.is_none()));
    assert!(cx.debug_bounds("field-Search notes").is_some());
    click(cx, "New thread");
    assert!(cx.debug_bounds("field-Search notes").is_none());
    std::fs::remove_dir_all(&f.top).unwrap();
}

// 29. An edit not saved went with the app, and nothing was asked.
#[test]
fn an_edit_not_saved_is_offered_back_after_a_restart_and_never_written_over_a_newer_version() {
    let f = fixture("unsaved");
    let (keeps, slug) = (f.top.join("kept"), "plan/roadmap");
    // Each run ends as one that is killed: nothing is told to quit.
    let run = |page: Page, go: &dyn Fn(&Entity<NotesView>, &mut VisualTestContext)| {
        let mut app = TestAppContext::single();
        app.set_global(Keeps(keeps.clone()));
        let (shell, cx) = open(&f, &mut app);
        click(cx, "sidebar-notes");
        let view = shell.read_with(cx, |s, _| s.notes.clone().unwrap());
        view.update(cx, |v, cx| v.go(page, cx));
        cx.run_until_parked();
        go(&view, cx);
    };
    let note = || Page::Note(slug.into());
    let words = |view: &Entity<NotesView>, cx: &mut VisualTestContext| view.read_with(cx, |v, cx| v.draft.as_ref().unwrap().words(cx));
    let files = || std::fs::read_dir(keeps.join("desktop-drafts")).map_or(0, Iterator::count);

    run(note(), &|_, cx| {
        assert!(cx.debug_bounds("notes-unsaved").is_none());
        click(cx, "notes-Edit");
        write_text(cx, "Unsaved words. ");
    });
    assert_eq!(read(&f.dir, slug).body, "What shipped.");
    // Offered in its note alone, and Edit goes on with it too: a new edit would be written over it.
    run(Page::Note("plan/relay".into()), &|_, cx| assert!(cx.debug_bounds("notes-unsaved").is_none()));
    run(note(), &|view, cx| {
        assert!(cx.debug_bounds("notes-unsaved").is_some());
        assert!(view.read_with(cx, |v, _| v.draft.is_none()), "offered, not opened by itself");
        click(cx, "notes-Edit");
        assert!(words(view, cx).body.contains("Unsaved words."));
        assert!(cx.debug_bounds("notes-moved").is_none());
    });
    // An agent wrote meanwhile: Save says so and writes nothing, until the person says to.
    write(&f.dir, slug, "What shipped since.", "claude");
    let newer = read(&f.dir, slug).version;
    run(note(), &|view, cx| {
        click(cx, "notes-Continue");
        assert!(words(view, cx).body.contains("Unsaved words."));
        assert!(cx.debug_bounds("notes-moved").is_some());
        click(cx, "notes-Save");
        assert_eq!((read(&f.dir, slug).version, read(&f.dir, slug).body.as_str()), (newer, "What shipped since."));
        assert_eq!(files(), 1);
        click(cx, "notes-over");
        assert!(read(&f.dir, slug).body.contains("Unsaved words."));
        assert_eq!((read(&f.dir, slug).version, files()), (newer + 1, 0));
        assert!(cx.debug_bounds("notes-unsaved").is_none());
        // Cancelled, it is not offered again.
        click(cx, "notes-Edit");
        write_text(cx, "Never mind. ");
        assert_eq!(files(), 1);
        click(cx, "notes-Cancel");
        assert!(cx.debug_bounds("notes-unsaved").is_none());
        assert_eq!(files(), 0);
    });
    // A new note's words are offered over the list.
    run(Page::List, &|_, cx| {
        click(cx, "notes-New Note");
        write_text(cx, "An idea");
    });
    run(Page::List, &|view, cx| {
        click(cx, "notes-Continue");
        assert_eq!(words(view, cx).title, "An idea");
    });
    run(Page::List, &|_, cx| {
        click(cx, "notes-Discard");
        assert!(cx.debug_bounds("notes-unsaved").is_none());
        assert_eq!(files(), 0);
    });
    std::fs::remove_dir_all(&f.top).unwrap();
}
