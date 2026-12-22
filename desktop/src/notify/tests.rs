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
    let data = Some(catalog(Working, Working, Working, Working));
    let (shell, cx) = app.add_window_view(|_, _| Shell { data, marks: Marks::read(), ..Default::default() });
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
    // One that has gone changes nothing.
    cx.simulate_system_notification_response(SystemNotificationResponse { tag: "%gone".into(), action_id: None });
    shell.read_with(cx, |s, _| assert_eq!(s.selected, Some(ThreadKey::Pane("%n-2".into()))));
}
