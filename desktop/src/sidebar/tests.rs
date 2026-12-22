use super::*;
use super::menu::{Act, Opt, Sub};
use mallee::kept::Place;
use crate::{Catalog, catalog::Day};
use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
use mallee::types::ConversationHead;
use std::{
    path::PathBuf,
    sync::{Mutex, MutexGuard, OnceLock},
};

/// One private config and data folder for every test here, where `mallee::kept` writes its lists, taken
/// by one test at a time: the list options are one file.
pub(crate) fn private_home() -> (&'static PathBuf, MutexGuard<'static, ()>) {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    static ONE: Mutex<()> = Mutex::new(());
    let home = HOME.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("mallee-sidebar-v4-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: set once, before any test here reads or writes a list.
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", dir.join("config"));
            std::env::set_var("XDG_DATA_HOME", dir.join("data"));
        }
        dir
    });
    let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    // What a test that failed left behind.
    let _ = std::fs::remove_dir_all(home.join("config"));
    (home, one)
}

pub(crate) fn thread(id: &str, title: &str, state: State, day: Day) -> Thread {
    Thread {
        head: ConversationHead {
            id: id.into(),
            pane: format!("%{id}"),
            asked: title.into(),
            agent: "codex".into(),
            worktree: "atomic-save".into(),
            ..Default::default()
        },
        pane: None,
        state,
        project: Some(0),
        remote: None,
        subs: vec![],
        day,
        started: 0,
    }
}

fn shell(app: &mut TestAppContext, threads: Vec<Thread>, koala: Vec<Thread>) -> (gpui::Entity<Shell>, &mut VisualTestContext) {
    app.set_global(Theme::dark());
    let catalog = Catalog {
        projects: vec![
            Project { root: "/dev/null/mallee".into(), threads },
            Project {
                root: "/dev/null/wazo".into(),
                threads: vec![Thread { project: Some(1), ..thread("wazo-1", "Bench the notes index", State::Idle, Day::Today) }],
            },
        ],
        koala: Thread { subs: koala, ..thread("", "koala", State::Idle, Day::Today) },
        unread: Default::default(),
    };
    let (view, cx) = app.add_window_view(|_, _| Shell { data: Some(catalog), marks: Marks::read(), ..Default::default() });
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();
    (view, cx)
}

fn bounds(cx: &mut VisualTestContext, name: &'static str) -> Bounds<gpui::Pixels> {
    cx.debug_bounds(name).unwrap_or_else(|| panic!("missing {name}"))
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = bounds(cx, name).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn right_click(cx: &mut VisualTestContext, name: &'static str) {
    let at = bounds(cx, name).center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
}

fn hover(cx: &mut VisualTestContext, name: &'static str) {
    let at = bounds(cx, name).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
}

#[test]
fn every_root_has_one_home_and_a_hidden_one_returns_when_it_replies_or_asks() {
    let mut threads = [
        ("g-pin", Day::Earlier),
        ("g-release", Day::Today),
        ("g-phone", Day::Yesterday),
        ("g-release-2", Day::Yesterday),
        ("g-today", Day::Today),
        ("g-yesterday", Day::Yesterday),
        ("g-archived", Day::Today),
        ("g-hidden", Day::Today),
    ]
    .map(|(id, day)| thread(id, id, State::Done, day));
    threads[7].head.conv.active = 50;
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let marks = Marks {
        pinned: vec!["g-pin".into()],
        archived: vec!["g-archived".into()],
        sections: vec![pair("g-phone", "Phone"), pair("g-release", "Release 0.3"), pair("g-release-2", "Release 0.3")],
        hidden: vec![pair("g-hidden", "50")],
        ..Default::default()
    };
    let ids = |rows: &[Listed]| rows.iter().map(|l| l.thread.head.id.clone()).collect::<Vec<_>>();
    fn listed(threads: &[Thread]) -> Vec<Listed<'_>> {
        threads.iter().map(|thread| Listed { thread, project: None, parent: None }).collect()
    }
    let g = marks.groups(listed(&threads));
    assert_eq!(ids(&g.pinned), ["g-pin"]);
    let sections: Vec<_> = g.sections.iter().map(|(n, rows)| (n.as_str(), ids(rows))).collect();
    assert_eq!(sections, [("Phone", vec!["g-phone".to_owned()]), ("Release 0.3", vec!["g-release".into(), "g-release-2".into()])]);
    assert_eq!(ids(&g.today), ["g-today"]);
    assert_eq!(ids(&g.yesterday), ["g-yesterday"]);
    // For good is Archived's, today's thread too, not Earlier or Hidden.
    assert!(g.earlier.is_empty());
    assert_eq!(ids(&g.archived), ["g-archived"]);
    assert_eq!(ids(&g.hidden), ["g-hidden"]);
    // A reply brings it back to its day; so does a question.
    threads[7].head.conv.active = 51;
    assert_eq!(ids(&marks.groups(listed(&threads)).today), ["g-today", "g-hidden"]);
    threads[7].head.conv.active = 50;
    threads[7].state = State::Waiting;
    assert!(marks.groups(listed(&threads)).hidden.is_empty());
}

#[test]
fn the_thread_menu_rings_its_row_and_pin_and_mute_change_the_row() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(
        &mut app,
        vec![thread("m-1", "Rotate relay keys", State::Done, Day::Today), thread("m-2", "Ship the notes", State::Idle, Day::Today)],
        vec![],
    );
    assert!(cx.debug_bounds("ring").is_none());
    right_click(cx, "Rotate relay keys");
    let ring = bounds(cx, "ring");
    let row = bounds(cx, "Rotate relay keys");
    assert!(ring.top() == row.top() && ring.left() > row.left());
    let menu = bounds(cx, "thread-menu");
    assert!(menu.left() >= row.left() && menu.top() >= row.top());
    for item in ["menu-Rename…", "menu-Pin", "menu-Add to section", "menu-Mute", "menu-Hide", "menu-Copy", "menu-Delete…"] {
        assert!(cx.debug_bounds(item).is_some(), "{item}");
    }
    assert!(cx.debug_bounds("menu-Stop").is_none());
    click(cx, "menu-Pin");
    assert!(cx.debug_bounds("thread-menu").is_none() && cx.debug_bounds("ring").is_none());
    assert!(kept::ids("pinned").contains(&"m-1".to_owned()));
    assert!(bounds(cx, "label-Pinned").bottom() <= bounds(cx, "Rotate relay keys").top());
    assert!(bounds(cx, "Rotate relay keys").bottom() <= bounds(cx, "label-Today").top());
    // Muted: no unread bold, a bell-slash at the row's right.
    view.update(cx, |s, cx| {
        s.data.as_mut().unwrap().projects[0].threads[0].head.conv.active = s.opened_at + 1;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("unread-Rotate relay keys").is_some());
    right_click(cx, "Rotate relay keys");
    cx.simulate_keystrokes("m");
    cx.run_until_parked();
    assert!(kept::ids("muted").contains(&"m-1".to_owned()));
    assert!(cx.debug_bounds("unread-Rotate relay keys").is_none());
    assert!(bounds(cx, "muted-Rotate relay keys").right() <= bounds(cx, "Rotate relay keys").right());
    // Esc closes the menu without acting.
    right_click(cx, "Rotate relay keys");
    cx.simulate_keystrokes("escape");
    assert!(view.read_with(cx, |s, _| s.menu.is_none()));
    kept::set("pinned", "m-1", false).unwrap();
    kept::set("muted", "m-1", false).unwrap();
}

#[test]
fn a_new_section_is_named_in_place_folds_and_moves_by_hand() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    kept::set_value("sections", "s-3", Some("Release 0.3")).unwrap();
    let (view, cx) = shell(
        &mut app,
        vec![
            thread("s-1", "Rotate relay keys", State::Idle, Day::Today),
            thread("s-2", "Start the phone app", State::Idle, Day::Today),
            thread("s-3", "Ship the notes", State::Idle, Day::Today),
        ],
        vec![],
    );
    right_click(cx, "Rotate relay keys");
    hover(cx, "menu-Add to section");
    let submenu = bounds(cx, "submenu-section");
    assert!(submenu.left() >= bounds(cx, "thread-menu").right() - px(8.));
    assert!(cx.debug_bounds("menu-Release 0.3").is_some());
    click(cx, "menu-New section…");
    assert!(cx.debug_bounds("thread-menu").is_none());
    assert!(cx.debug_bounds("naming").is_some());
    cx.simulate_input("Phone");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(view.read_with(cx, |s, _| s.prompt.is_none()));
    assert!(kept::values("sections").contains(&("s-1".into(), "Phone".into())));
    // Sections as made: Release 0.3, then Phone; both above Today.
    assert!(bounds(cx, "section-Release 0.3").top() < bounds(cx, "section-Phone").top());
    assert!(bounds(cx, "Rotate relay keys").bottom() <= bounds(cx, "label-Today").top());
    // Another thread joins it from the submenu, which ticks the section it is in.
    right_click(cx, "Start the phone app");
    hover(cx, "menu-Add to section");
    click(cx, "menu-Phone");
    assert!(kept::values("sections").contains(&("s-2".into(), "Phone".into())));
    assert!(cx.debug_bounds("label-Today").is_none());
    // Folding hides its quiet rows.
    click(cx, "section-Phone");
    assert!(cx.debug_bounds("Start the phone app").is_none());
    click(cx, "section-Phone");
    assert!(cx.debug_bounds("Start the phone app").is_some());
    // Ordered by hand: Phone moves up above Release 0.3.
    right_click(cx, "section-Phone");
    click(cx, "menu-Move up");
    assert!(bounds(cx, "section-Phone").top() < bounds(cx, "section-Release 0.3").top());
    for id in ["s-1", "s-2", "s-3"] {
        kept::set_value("sections", id, None).unwrap();
    }
}

#[test]
fn hide_until_it_replies_folds_the_row_under_hidden_refuses_a_waiting_thread_and_returns_it_unread() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(
        &mut app,
        vec![
            thread("h-1", "Try the old diff view", State::Done, Day::Today),
            thread("h-2", "Start the phone app", State::Waiting, Day::Today),
        ],
        vec![],
    );
    right_click(cx, "Start the phone app");
    hover(cx, "menu-Hide");
    click(cx, "menu-Until it replies");
    let note = view.read_with(cx, |s, _| s.menu.as_ref().and_then(|m| m.note.clone()));
    assert_eq!(note.as_deref(), Some("It's waiting on you: answer or stop it first."));
    assert!(!kept::values("hidden").iter().any(|(id, _)| id == "h-2"));
    cx.simulate_keystrokes("escape");
    view.update(cx, |s, _| s.read.insert(ThreadKey::Pane("%h-1".into()), 0));
    right_click(cx, "Try the old diff view");
    hover(cx, "menu-Hide");
    click(cx, "menu-Until it replies");
    assert!(cx.debug_bounds("Try the old diff view").is_none());
    let hidden = bounds(cx, "Hidden");
    assert!(hidden.top() >= bounds(cx, "Start the phone app").bottom());
    click(cx, "Hidden");
    let row = bounds(cx, "Try the old diff view");
    assert!(row.top() >= hidden.bottom());
    assert!(cx.debug_bounds("unread-Try the old diff view").is_none());
    // The agent replies: back in Today, bold.
    view.update(cx, |s, cx| {
        s.data.as_mut().unwrap().projects[0].threads[0].head.conv.active += 1;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("Hidden").is_none());
    assert!(bounds(cx, "unread-Try the old diff view").bottom() <= bounds(cx, "New thread").top());
    kept::set_value("hidden", "h-1", None).unwrap();
}

#[test]
fn list_options_open_beside_the_sidebar_and_group_none_lists_every_project() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, vec![thread("o-1", "Make saving atomic", State::Done, Day::Today)], vec![]);
    let icon = bounds(cx, "list-options");
    click(cx, "list-options");
    let menu = bounds(cx, "options-menu");
    assert!(menu.left() >= px(240.), "opens right of the sidebar");
    assert!((menu.top() - icon.top()).abs() < px(20.), "at the icon's height");
    for item in [
        "menu-Last activity",
        "menu-Started",
        "menu-By project",
        "menu-None",
        "menu-Agent logo",
        "menu-Worktree and machine",
        "menu-Time of last activity",
        "menu-Sub count when folded",
        "menu-Mark all read",
    ] {
        assert!(cx.debug_bounds(item).is_some(), "{item}");
    }
    assert!(cx.debug_bounds("Bench the notes index").is_none());
    click(cx, "menu-None");
    assert!(!ListOptions::read().by_project);
    assert!(cx.debug_bounds("mallee").is_none(), "no project rows");
    let a = bounds(cx, "Make saving atomic");
    let b = bounds(cx, "Bench the notes index");
    assert_eq!(a.left(), b.left());
    click(cx, "list-options");
    click(cx, "menu-By project");
    assert_eq!(ListOptions::read(), ListOptions::default());
    // Show: the logo goes, and the worktree shows on every row.
    click(cx, "list-options");
    click(cx, "menu-Agent logo");
    assert!(cx.debug_bounds("icon-codex").is_none());
    click(cx, "list-options");
    hover(cx, "menu-Worktree and machine");
    click(cx, "menu-Every row");
    assert_eq!(bounds(cx, "Make saving atomic").size.height, px(44.));
    ListOptions::default().keep().unwrap();
    // Mark all read.
    view.update(cx, |s, cx| {
        s.marks = Marks::read();
        s.data.as_mut().unwrap().projects[0].threads[0].head.conv.active = s.opened_at + 1;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("unread-Make saving atomic").is_some());
    click(cx, "list-options");
    click(cx, "menu-Mark all read");
    assert!(cx.debug_bounds("unread-Make saving atomic").is_none());
}

#[test]
fn a_sub_has_the_short_menu_copies_its_name_and_renames_in_place() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    let mut sub = thread("r-2", "relay-tests", State::Done, Day::Today);
    sub.head.cwd = "/dev/null/mallee.relay".into();
    let (view, cx) = shell(&mut app, vec![thread("r-1", "Make saving atomic", State::Idle, Day::Today)], vec![sub]);
    right_click(cx, "relay-tests");
    for item in ["menu-Rename…", "menu-Copy", "menu-Stop", "menu-Delete…"] {
        assert!(cx.debug_bounds(item).is_some(), "{item}");
    }
    for item in ["menu-Pin", "menu-Add to section", "menu-Hide", "menu-Mute"] {
        assert!(cx.debug_bounds(item).is_none(), "{item}");
    }
    hover(cx, "menu-Copy");
    click(cx, "menu-Name");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("koala › relay-tests"));
    right_click(cx, "relay-tests");
    hover(cx, "menu-Copy");
    click(cx, "menu-Checkout path");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("/dev/null/mallee.relay"));
    right_click(cx, "Make saving atomic");
    cx.simulate_keystrokes("r");
    cx.run_until_parked();
    assert!(cx.debug_bounds("naming").is_some());
    // The name comes in whole and selected: typing replaces it.
    cx.simulate_input("Make saving writes");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(kept::values("names").contains(&("r-1".into(), "Make saving writes".into())));
    assert!(cx.debug_bounds("Make saving writes").is_some());
    view.read_with(cx, |s, _| assert!(s.prompt.is_none()));
    kept::set_value("names", "r-1", None).unwrap();
}

#[test]
fn delete_asks_first_naming_the_running_subs_it_stops_then_takes_the_thread_away() {
    let (home, _one) = private_home();
    let mut app = TestAppContext::single();
    let file = home.join("d-1-transcript.jsonl");
    std::fs::write(&file, "{}\n").unwrap();
    let mut parent = thread("d-1", "Make saving atomic", State::Done, Day::Today);
    parent.head.conv = mallee::readers::Conversation { id: "d-1".into(), agent: "codex", file: file.clone(), ..Default::default() };
    parent.subs = vec![thread("d-2", "relay-docs", State::Idle, Day::Today)];
    let (view, cx) = shell(&mut app, vec![parent], vec![]);
    right_click(cx, "Make saving atomic");
    click(cx, "menu-Delete…");
    assert!(cx.debug_bounds("prompt").is_some());
    click(cx, "prompt-Cancel");
    assert!(cx.debug_bounds("Make saving atomic").is_some() && file.exists());
    // A running sub is named before it is stopped.
    view.update(cx, |s, cx| {
        let sub = &mut s.data.as_mut().unwrap().projects[0].threads[0].subs[0];
        sub.state = State::Working;
        sub.pane = Some(std::sync::Arc::new(mallee::mux::Pane { id: "%d-2".into(), ..Default::default() }));
        cx.notify();
    });
    right_click(cx, "Make saving atomic");
    click(cx, "menu-Delete…");
    let asked = view.read_with(cx, |s, _| match &s.prompt.as_ref().unwrap().ask {
        menu::Ask::Delete(subs) => subs.clone(),
        _ => vec![],
    });
    assert_eq!(asked, ["relay-docs"]);
    assert!(cx.debug_bounds("prompt-stops").is_some());
    // Esc lets it go.
    cx.simulate_keystrokes("escape");
    assert!(view.read_with(cx, |s, _| s.prompt.is_none()) && file.exists());
    // The sub's pane is this test's own, with nothing to stop.
    view.update(cx, |s, cx| {
        s.data.as_mut().unwrap().projects[0].threads[0].subs[0].pane = None;
        cx.notify();
    });
    // An agent at rest still holds its transcript: refused, and refused if it came back since it was asked.
    let live = |view: &gpui::Entity<Shell>, cx: &mut VisualTestContext, on: bool| {
        view.update(cx, |s, cx| {
            let pane = on.then(|| std::sync::Arc::new(mallee::mux::Pane { id: "%d-1".into(), ..Default::default() }));
            s.data.as_mut().unwrap().projects[0].threads[0].pane = pane;
            cx.notify();
        });
    };
    live(&view, cx, true);
    right_click(cx, "Make saving atomic");
    click(cx, "menu-Delete…");
    assert!(view.read_with(cx, |s, _| s.prompt.is_none() && s.menu.as_ref().unwrap().note.is_some()));
    cx.simulate_keystrokes("escape");
    live(&view, cx, false);
    right_click(cx, "Make saving atomic");
    click(cx, "menu-Delete…");
    live(&view, cx, true);
    click(cx, "prompt-Delete");
    assert!(file.exists());
    live(&view, cx, false);
    // Once under way it can't be asked for again.
    view.update(cx, |s, cx| s.delete(cx));
    assert!(cx.debug_bounds("prompt").is_some() && cx.debug_bounds("prompt-Delete").is_none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("Make saving atomic").is_none());
    assert!(!file.exists());
    assert!(home.join("data/mallee/deleted/codex/d-1-transcript.jsonl").exists());
}

#[test]
fn a_refused_delete_stops_no_sub() {
    let (home, _one) = private_home();
    let file = home.join("k-1.jsonl");
    std::fs::write(&file, "{}\n").unwrap();
    let stopped = std::cell::RefCell::new(vec![]);
    let stop = |id| stopped.borrow_mut().push(id);
    // Its file doesn't say its id: one kept with every other thread.
    let mut conv = mallee::readers::Conversation { id: "other".into(), agent: "codex", file: file.clone(), ..Default::default() };
    assert!(menu::take_away(&conv, vec!["%1", "%2"], stop).is_err());
    assert!(stopped.borrow().is_empty() && file.exists());
    conv.id = "k-1".into();
    menu::take_away(&conv, vec!["%1", "%2"], stop).unwrap();
    assert_eq!(*stopped.borrow(), ["%1", "%2"]);
    assert!(!file.exists());
}

#[test]
fn ungrouped_a_thread_of_another_project_opens_its_subs_line_up_and_sections_move_across_projects() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    ListOptions { by_project: false, sort: Sort::Started, ..Default::default() }.keep().unwrap();
    kept::set_value("sections", "u-9", Some("Archived only")).unwrap();
    kept::set("archived", "u-9", true).unwrap();
    kept::set_value("sections", "u-1", Some("Release")).unwrap();
    kept::set_value("sections", "wazo-1", Some("Notes")).unwrap();
    let mut parent = thread("u-1", "Make saving atomic", State::Idle, Day::Today);
    parent.subs = vec![thread("u-2", "relay-docs", State::Idle, Day::Today)];
    // Started order comes from the catalog's read, not from the files as it draws.
    let early = Thread { started: 1, ..thread("u-3", "Began first", State::Idle, Day::Today) };
    let late = Thread { started: 2, ..thread("u-4", "Began last", State::Idle, Day::Today) };
    let (view, cx) = shell(&mut app, vec![parent, early, late, thread("u-9", "Old", State::Idle, Day::Today)], vec![]);
    assert!(bounds(cx, "Began last").top() < bounds(cx, "Began first").top());
    assert_eq!(bounds(cx, "badge-relay-docs").left() - bounds(cx, "badge-Make saving atomic").left(), px(16.));
    // Notes is of the other project, and the section of an archived thread is not in the list.
    right_click(cx, "section-Notes");
    click(cx, "menu-Move up");
    assert!(bounds(cx, "section-Notes").top() < bounds(cx, "section-Release").top());
    click(cx, "Bench the notes index");
    view.read_with(cx, |s, _| {
        assert_eq!(s.thread().unwrap().title(), "Bench the notes index");
        assert_eq!(s.project, 1);
    });
}

#[test]
fn hide_for_good_puts_todays_thread_in_a_folded_archived_row_last_before_new_thread() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    kept::hide("a-3", 0, false).unwrap();
    let threads = [("a-1", "Try the old diff view", Day::Today), ("a-2", "Old plan", Day::Earlier), ("a-3", "Ship the notes", Day::Today)];
    let (_, cx) = shell(&mut app, threads.map(|(id, title, day)| thread(id, title, State::Idle, day)).into(), vec![]);
    right_click(cx, "Try the old diff view");
    hover(cx, "menu-Hide");
    click(cx, "menu-For good");
    assert!(cx.debug_bounds("Try the old diff view").is_none() && cx.debug_bounds("label-Today").is_none());
    click(cx, "Earlier");
    click(cx, "Hidden");
    assert!(cx.debug_bounds("Try the old diff view").is_none());
    let archived = bounds(cx, "Archived");
    assert!(bounds(cx, "Earlier").bottom() <= bounds(cx, "Hidden").top());
    assert!(bounds(cx, "Ship the notes").bottom() <= archived.top());
    click(cx, "Archived");
    let row = bounds(cx, "Try the old diff view");
    assert!(archived.bottom() <= row.top() && row.bottom() <= bounds(cx, "New thread").top());
    kept::set("archived", "a-1", false).unwrap();
    kept::set_value("hidden", "a-3", None).unwrap();
}

#[test]
fn a_hidden_or_archived_thread_can_be_unhidden_and_pinning_brings_it_back() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    kept::set("archived", "b-1", true).unwrap();
    kept::hide("b-2", 0, false).unwrap();
    let (view, cx) = shell(
        &mut app,
        vec![thread("b-1", "Rotate relay keys", State::Idle, Day::Today), thread("b-2", "Ship the notes", State::Idle, Day::Today)],
        vec![],
    );
    view.update(cx, |s, cx| {
        (s.archived_open, s.hidden_open) = (true, true);
        cx.notify();
    });
    right_click(cx, "Rotate relay keys");
    assert!(cx.debug_bounds("menu-Hide").is_none());
    click(cx, "menu-Unhide");
    assert!(kept::ids("archived").is_empty());
    assert!(cx.debug_bounds("Archived").is_none() && cx.debug_bounds("label-Today").is_some());
    right_click(cx, "Ship the notes");
    click(cx, "menu-Pin");
    assert!(kept::values("hidden").is_empty());
    assert!(bounds(cx, "label-Pinned").bottom() <= bounds(cx, "Ship the notes").top());
}

#[test]
fn a_working_thread_stays_hidden_until_its_reply_and_its_next_turn_does_not_hide_it_again() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    kept::hide("w-1", 50, false).unwrap();
    let mut one = thread("w-1", "Rotate relay keys", State::Working, Day::Today);
    one.head.conv.active = 60;
    let (view, cx) = shell(&mut app, vec![one], vec![]);
    let turn = |cx: &mut VisualTestContext, state: State, active: i64| {
        view.update(cx, |s, _| {
            let t = &mut s.data.as_mut().unwrap().projects[0].threads[0];
            (t.state, t.head.conv.active) = (state, active);
            s.marks.take_back(s.data.as_ref().unwrap());
            s.marks.hidden(&s.data.as_ref().unwrap().projects[0].threads[0])
        })
    };
    assert!(turn(cx, State::Working, 70), "still writing");
    assert!(!turn(cx, State::Done, 80), "replied");
    assert!(kept::values("hidden").is_empty());
    assert!(!turn(cx, State::Working, 90), "its next turn");
}

#[test]
fn menu_keys_leave_shortcuts_and_threads_without_an_id_alone_and_esc_closes_the_options() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    let mut fresh = thread("", "Just started", State::Idle, Day::Today);
    fresh.head.pane = "%fresh".into();
    let (view, cx) = shell(&mut app, vec![thread("e-1", "Rotate relay keys", State::Idle, Day::Today), fresh], vec![]);
    right_click(cx, "Rotate relay keys");
    cx.simulate_keystrokes("secondary-m secondary-p");
    assert!(kept::ids("muted").is_empty() && kept::ids("pinned").is_empty());
    cx.simulate_keystrokes("escape");
    right_click(cx, "Just started");
    cx.simulate_keystrokes("p m r s h");
    assert!(kept::ids("muted").is_empty() && kept::ids("pinned").is_empty());
    assert!(view.read_with(cx, |s, _| s.prompt.is_none() && s.menu.as_ref().unwrap().open.is_none()));
    cx.simulate_keystrokes("escape");
    click(cx, "list-options");
    assert!(cx.debug_bounds("options-menu").is_some());
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("options-menu").is_none());
}

/// The keys went to what lay behind the menu, or came up under it.
#[test]
fn a_menu_gives_way_to_what_comes_up_and_lets_no_key_behind_it() {
    let (_home, _one) = private_home();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, vec![thread("1", "Rotate relay keys", State::Idle, Day::Today), thread("2", "Match comments", State::Idle, Day::Today)], vec![]);
    cx.update(|_, cx| {
        cx.bind_keys(crate::bindings(cfg!(target_os = "macos")));
        cx.on_action(crate::palette::open);
        cx.on_action(crate::inbox::open);
        cx.on_action(|_: &crate::Close, cx| crate::close(cx));
    });
    let menu = |cx: &mut VisualTestContext, ask: bool| {
        right_click(cx, "Rotate relay keys");
        if ask {
            cx.simulate_keystrokes("r");
            cx.run_until_parked();
        }
        assert!(cx.debug_bounds("menu-scrim").is_some());
    };
    let open = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.debug_bounds("menu-scrim").is_some()
    };
    for ask in [false, true] {
        // Tab stays in it.
        menu(cx, ask);
        let focus = cx.update(|window, cx| window.focused(cx));
        cx.simulate_keystrokes("tab shift-tab tab");
        assert!(open(cx));
        assert_eq!(cx.update(|window, cx| window.focused(cx)), focus);
        // ⌘W closes the menu, not the window or a tab behind it.
        cx.simulate_keystrokes("secondary-w");
        assert!(!open(cx) && cx.update(|_, cx| cx.windows().len()) == 1);
        menu(cx, ask);
        cx.simulate_keystrokes("ctrl-l");
        assert!(!open(cx) && view.read_with(cx, |s, _| s.inbox.is_some()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        menu(cx, ask);
        cx.simulate_keystrokes(crate::PALETTE_KEY);
        assert!(!open(cx) && view.read_with(cx, |s, _| s.palette.is_some()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        // A notification's thread comes up with nothing over it.
        menu(cx, ask);
        view.update_in(cx, |s, window, cx| {
            s.told.insert("2".into(), (None, ThreadKey::Pane("%2".into())));
            s.open_told("2", window, cx);
        });
        assert!(!open(cx));
        assert_eq!(view.read_with(cx, |s, _| s.selected.clone()), Some(ThreadKey::Pane("%2".into())));
    }
}

#[test]
fn a_menu_and_its_submenu_are_used_by_arrow_keys() {
    let _home = private_home();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, vec![thread("k-1", "Rotate relay keys", State::Idle, Day::Today)], vec![]);
    let at = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.menu.as_ref().map(|m| (m.open, m.picked.clone())));
    right_click(cx, "label-Today");
    assert!(at(cx).is_none(), "a day has no menu");
    right_click(cx, "Rotate relay keys");
    // Up from none is the last row, down from it the first.
    cx.simulate_keystrokes("up");
    assert_eq!(at(cx), Some((None, Some(Act::Delete))));
    cx.simulate_keystrokes("down down down right");
    assert_eq!(at(cx), Some((Some(Sub::Section), Some(Act::NewSection))));
    // Left and Esc go back to the row, and Esc there closes the menu.
    cx.simulate_keystrokes("left");
    assert_eq!(at(cx), Some((None, Some(Act::Open(Sub::Section)))));
    cx.simulate_keystrokes("enter escape");
    assert_eq!(at(cx), Some((None, Some(Act::Open(Sub::Section)))));
    cx.simulate_keystrokes("down down enter down down up");
    assert_eq!(at(cx), Some((Some(Sub::Hide), Some(Act::ForGood))), "two rows, round and back");
    cx.simulate_keystrokes("enter");
    assert!(at(cx).is_none());
    assert_eq!(kept::ids("archived"), ["k-1"]);

    click(cx, "list-options");
    cx.simulate_keystrokes("down down down");
    let option = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.list_options.as_ref().map(|m| (m.place_open, m.picked.clone())));
    assert_eq!(option(cx), Some((false, Some(Opt::ByProject(true)))), "Manual is passed over");
    cx.simulate_keystrokes("down down down right down");
    assert_eq!(option(cx), Some((true, Some(Opt::Place(Place::Every)))));
    cx.simulate_keystrokes("enter");
    assert!(option(cx).is_none() && view.read_with(cx, |s, _| s.marks.options.place == Place::Every));
}
