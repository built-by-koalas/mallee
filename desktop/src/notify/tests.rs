use super::*;
use crate::{Project, Theme, ThreadKey, catalog::Day, settings::Prefs, sidebar::tests::private_home};
use gpui::{SystemNotificationResponse, TestAppContext};
use mallee::{kept, types::ConversationHead};

fn thread(id: &str, state: State, subs: Vec<Thread>) -> Thread {
    let head = ConversationHead { id: id.into(), pane: format!("%{id}"), agent: "codex".into(), ..Default::default() };
    Thread { head, pane: None, state, project: Some(0), remote: None, subs, day: Day::Today, started: 0 }
}

/// Every thread at once: two roots, the first with a sub, and a muted one with a sub.
fn catalog(one: State, sub: State, two: State, muted: State) -> Catalog {
    let threads = vec![
        thread("n-1", one, vec![thread("n-2", sub, vec![])]),
        thread("n-3", two, vec![]),
        thread("n-4", muted, vec![thread("n-5", muted, vec![])]),
    ];
    let projects = vec![Project { root: "/dev/null/mallee".into(), other_checkouts: vec![], threads }];
    Catalog { projects, koala: thread("", State::Idle, vec![]), waiting: false, unread: Default::default() }
}

#[test]
fn behind_other_windows_a_question_and_an_end_notify_unless_muted_or_off_and_a_click_opens_the_thread() {
    use State::*;
    let (_home, _one) = private_home();
    kept::set("muted", "n-4", true).unwrap();
    kept::set_value("names", "n-3", Some("Rotate keys")).unwrap();
    notify::set_on(true).unwrap();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme::dark());
        cx.set_global(Prefs::read());
        start(cx);
    });
    let (shell, cx) = app.add_window_view(|_, _| Shell { marks: Marks::read(), ..Default::default() });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let read = |cx: &mut gpui::VisualTestContext, new: Catalog| {
        let before = cx.shown_system_notifications().len();
        shell.update(cx, |s, cx| {
            s.notify_since(&new, cx);
            s.data = Some(new);
        });
        let shown = cx.shown_system_notifications().split_off(before);
        shown.iter().map(|n| format!("{} {}: {}", n.tag, n.title, n.body)).collect::<Vec<_>>()
    };
    let none: [String; 0] = [];
    cx.deactivate_window();
    assert_eq!(read(cx, catalog(Waiting, Working, Working, Working)), none, "the first reading is all old");
    read(cx, catalog(Working, Working, Working, Working));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(read(cx, catalog(Waiting, Working, Working, Working)), none, "in front, the app shows it");
    cx.deactivate_window();
    let said = read(cx, catalog(Done, Waiting, Done, Waiting));
    assert_eq!(said, ["%n-1 New Thread: codex finished", "%n-2 New Thread: codex is waiting on you", "%n-3 Rotate keys: codex finished"]);
    assert_eq!(read(cx, catalog(Done, Waiting, Done, Waiting)), none, "once");
    read(cx, catalog(Working, Working, Working, Working));
    assert_eq!(read(cx, catalog(Failed, Done, Idle, Failed)), ["%n-1 New Thread: codex failed"]);
    // Off in Settings.
    notify::set_on(false).unwrap();
    assert_eq!(read(cx, catalog(Waiting, Waiting, Waiting, Waiting)), none);
    notify::set_on(true).unwrap();
    // A click, on a sub too, opens its thread over whatever was open.
    shell.update_in(cx, |s, window, cx| s.toggle_inbox(window, cx));
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: "%n-2".into(), action_id: None });
    cx.run_until_parked();
    shell.read_with(cx, |s, _| {
        assert!(s.inbox.is_none());
        assert_eq!(s.selected, Some(ThreadKey::Pane("%n-2".into())));
    });
    cx.deactivate_window();
    // Its reader slow, a reading misses a thread; it finished all the same.
    read(cx, catalog(Working, Working, Working, Working));
    let mut partial = catalog(Working, Working, Working, Working);
    partial.projects[0].threads.remove(1);
    assert_eq!(read(cx, partial), none);
    let written = |pane: &str| {
        let mut data = catalog(Working, Working, Done, Working);
        let t = &mut data.projects[0].threads[1];
        t.head.pane = pane.into();
        (t.head.conv.id, t.head.conv.file) = ("n-3".into(), "/dev/null/n-3.jsonl".into());
        data
    };
    assert_eq!(read(cx, written("%n-3")), ["%n-3 Rotate keys: codex finished"]);
    // Its pane closed before the click: its transcript opens.
    read(cx, written(""));
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: "%n-3".into(), action_id: None });
    cx.run_until_parked();
    let key = ThreadKey::Transcript("n-3".into(), "/dev/null/n-3.jsonl".into());
    shell.read_with(cx, |s, _| assert_eq!(s.selected, Some(key.clone())));
    // One that has gone changes nothing.
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: "%gone".into(), action_id: None });
    shell.read_with(cx, |s, _| assert_eq!(s.selected, Some(key.clone())));
}

#[test]
fn only_a_program_inside_an_app_can_notify_on_macos() {
    let of = |path: &str| in_app(Path::new(path));
    assert!(of("/Applications/Mallee.app/Contents/MacOS/mallee-desktop"));
    assert!(of("/Users/me/My Apps/Mallee.app/Contents/MacOS/mallee-desktop"));
    for path in [
        "/src/mallee/desktop/target/debug/mallee-desktop",
        "/opt/homebrew/bin/mallee-desktop",
        "/Applications/Mallee.app/mallee-desktop",
        "/Applications/Mallee.app/Contents/Helpers/mallee-desktop",
        "/src/Contents/MacOS/mallee-desktop",
        "/Contents/MacOS/mallee-desktop",
        "mallee-desktop",
        "",
    ] {
        assert!(!of(path), "{path}");
    }
}

#[test]
fn a_runs_question_is_said_once_by_koala_or_by_the_agent_that_asks() {
    use State::*;
    let said = |run, sub| {
        let mut data = catalog(run, sub, Idle, Idle);
        data.projects[0].threads[0].head.pane = "factory:0a1b2c3d".into();
        let was = HashMap::from([("factory:0a1b2c3d".to_owned(), Working), ("%n-2".to_owned(), Working)]);
        since(&was, &data, &Marks::default()).iter().map(|(post, ..)| format!("{}: {}", post.tag, post.body)).collect::<Vec<_>>()
    };
    assert_eq!(said(Waiting, Done), ["factory:0a1b2c3d: koala is waiting on you"]);
    assert_eq!(said(Waiting, Waiting), ["%n-2: codex is waiting on you"]);
    assert_eq!(said(Done, Done), ["factory:0a1b2c3d: koala finished"]);
}
