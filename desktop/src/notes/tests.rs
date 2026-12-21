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
        head: head(), pane: None, state: State::Idle, project, remote: None, subs: vec![], day: Day::Today,
    };
    let data = Catalog {
        projects: vec![crate::Project { root: f.top.to_str().unwrap().into(), threads: vec![thread(Some(0))], other_checkouts: vec![] }],
        koala: crate::Thread { head: Default::default(), ..thread(None) },
        waiting: false,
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
