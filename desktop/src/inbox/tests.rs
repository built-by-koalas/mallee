use super::*;
use crate::catalog::{Catalog, Day, Project};
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::{mux, readers::Conversation, session};
use std::{env, fs, path::Path, process::Command, time::Duration};

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

/// One transcript for every thread of a test: different session ids can share a file.
fn transcript() -> std::path::PathBuf {
    let file = env::temp_dir().join(format!("mallee-inbox-{}.jsonl", std::process::id()));
    let line = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"hello"}]}}"#;
    fs::write(&file, format!("{line}\n")).unwrap();
    file
}

fn thread(title: &str, agent: &'static str, state: State, ago: i64, pane: Option<Pane>) -> Thread {
    let active = mallee::session::now() - ago;
    let file = if pane.is_none() { transcript() } else { Default::default() };
    let mut head = session::head(
        Conversation { id: title.into(), asked: title.into(), agent, active, file, ..Default::default() },
        &[],
    );
    head.said = format!("{title}: done");
    if let Some(p) = &pane {
        head.pane.clone_from(&p.id);
    }
    Thread { head, pane: pane.map(Arc::new), state, project: Some(0), remote: None, subs: vec![], day: Day::Today }
}

fn shell(data: Catalog, cx: &mut TestAppContext) -> (gpui::Entity<Shell>, &mut VisualTestContext) {
    cx.set_global(Theme::dark());
    let (view, cx) = cx.add_window_view(|_, _| Shell { data: Some(data), ..Default::default() });
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        cx.bind_keys(crate::bindings(cfg!(target_os = "macos")));
        cx.on_action(open);
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (view, cx)
}

/// Waits (in real time: questions are read off the main thread) until the open Inbox says `ready`.
fn until(cx: &mut VisualTestContext, view: &gpui::Entity<Shell>, ready: impl Fn(&Inbox) -> bool) {
    for _ in 0..300 {
        cx.run_until_parked();
        if view.read_with(cx, |s, cx| s.inbox.as_ref().is_some_and(|i| ready(i.read(cx)))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the Inbox never got there");
}

fn places(view: &gpui::Entity<Shell>, cx: &mut VisualTestContext) -> Vec<(String, State)> {
    view.read_with(cx, |s, cx| {
        s.inbox.as_ref().unwrap().read(cx).items.iter().map(|i| (i.place.clone(), i.state)).collect()
    })
}

#[test]
fn the_inbox_lists_who_waits_newest_first_then_unread_ones_and_opens_their_threads() {
    // Panes already gone: their questions are read as nothing, without asking tmux.
    let gone = |id: &str| Pane { id: id.into(), agent: "codex".into(), alive: Some(false), ..Default::default() };
    let mut koala = thread("koala", "claude", State::Idle, 0, None);
    koala.subs.push(thread("relay-tests", "codex", State::Waiting, 60, Some(gone("%2"))));
    let done = thread("Match comments to plans", "claude", State::Done, 720, None);
    let unread = HashMap::from([(done.key(), vec![])]);
    let read = thread("Read but finished", "claude", State::Done, 10, None);
    let read_key = read.key();
    let project = Project {
        root: "/dev/null/mallee".into(),
        other_checkouts: vec![],
        threads: vec![
            thread("Start the phone app", "codex", State::Waiting, 360, Some(gone("%1"))),
            done,
            thread("Rotate relay keys", "claude", State::Idle, 30, None),
            read,
        ],
    };
    let mut app = TestAppContext::single();
    let data = Catalog { projects: vec![project], koala, waiting: true, unread };
    let (view, cx) = shell(data, &mut app);
    view.update(cx, |s, _| s.read.insert(read_key, i64::MAX));
    click(cx, "sidebar-inbox");
    assert_eq!(
        places(&view, cx),
        [
            ("koala › relay-tests".into(), State::Waiting),
            ("Start the phone app".into(), State::Waiting),
            ("Match comments to plans".into(), State::Done),
        ]
    );
    let inbox = cx.debug_bounds("inbox").unwrap();
    assert_eq!((inbox.left(), inbox.top(), inbox.size.width), (px(10.), px(134.), px(430.)));
    assert!(cx.debug_bounds("icon-codex").is_some() && cx.debug_bounds("icon-claude").is_some());
    until(cx, &view, |i| i.asked.len() == 2);
    // Neither question can be shown, so Enter opens the thread instead.
    cx.simulate_keystrokes("down enter");
    view.read_with(cx, |s, _| {
        assert!(s.inbox.is_none());
        assert_eq!(s.thread().unwrap().title(), "Start the phone app");
    });
    cx.simulate_keystrokes("ctrl-l");
    cx.run_until_parked();
    assert!(view.read_with(cx, |s, _| s.inbox.is_some()));
    click(cx, "inbox-row-2");
    view.read_with(cx, |s, _| {
        assert!(s.inbox.is_none());
        assert_eq!(s.thread().unwrap().title(), "Match comments to plans");
    });
    // ⌃L toggles; Esc closes.
    cx.simulate_keystrokes("ctrl-l");
    cx.run_until_parked();
    assert_eq!(places(&view, cx).len(), 2, "an opened thread is read");
    cx.simulate_keystrokes("ctrl-l");
    cx.run_until_parked();
    assert!(view.read_with(cx, |s, _| s.inbox.is_none()));
    cx.simulate_keystrokes("ctrl-l escape");
    cx.run_until_parked();
    assert!(view.read_with(cx, |s, _| s.inbox.is_none()));
}

/// Shows `state` on a scripted agent of `tests/compose.py`: a question (asks), a prompt (busy, done).
fn show(repo: &Path, p: &Pane, state: &str) {
    mux::tag(&p.id, "state", state);
    mux::tag(&p.id, "permission", "one");
    let path = repo.join(&p.name).with_extension("screen");
    let (code, marker) = if state == "asks" { ("1", "Which suite?") } else { ("0", "? for shortcuts") };
    fs::write(path.with_extension("tmp"), code).unwrap();
    fs::rename(path.with_extension("tmp"), &path).unwrap();
    for _ in 0..100 {
        if !path.exists() && mux::capture(&p.id).contains(marker) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("fake agent did not draw {state}");
}

// A fresh process on a private home and tmux server, as the composer's test runs.
#[test]
fn the_inbox_answers_a_private_agent_and_its_sub_only_while_the_question_stands() {
    let Some(root) = env::var_os("MALLEE_DESKTOP_FIXTURE") else {
        let result = Command::new("python3")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compose.py"))
            .arg(env::current_exe().unwrap())
            .arg(std::thread::current().name().unwrap())
            .status()
            .unwrap();
        assert!(result.success());
        return;
    };
    let repo = Path::new(&root);
    let home = repo.parent().unwrap().join("home");
    assert_eq!(env::var_os("MALLEE_MUX_TMUX_SOCKET").unwrap(), home.join("private.sock"));
    assert!(env::var_os("TMUX").is_none() && env::var_os("TMUX_PANE").is_none());
    let panes = mux::all_panes();
    let parent = panes.iter().find(|p| p.conversation() == "parent").unwrap().clone();
    let child = panes.iter().find(|p| p.parent == parent.id).unwrap().clone();
    show(repo, &parent, "asks");
    show(repo, &child, "asks");
    let received = |name: &str| fs::read(repo.join(name)).unwrap();
    let expect = |name: &str, bytes: &[u8]| {
        for _ in 0..200 {
            if received(name) == bytes {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(received(name), bytes);
    };
    let mut top = thread("Pick the suite", "claude", State::Waiting, 300, Some(parent.clone()));
    top.subs.push(thread("tests", "claude", State::Waiting, 60, Some(child.clone())));
    let project = Project { root: repo.to_string_lossy().into_owned(), other_checkouts: vec![], threads: vec![top] };
    let mut app = TestAppContext::single();
    let (view, cx) = shell(Catalog { projects: vec![project], koala: thread("koala", "claude", State::Idle, 0, None), waiting: true, unread: HashMap::new() }, &mut app);
    click(cx, "sidebar-inbox");
    assert_eq!(places(&view, cx)[0].0, "Pick the suite › tests");
    until(cx, &view, |i| i.asked.values().flatten().count() == 2);
    // The top agent's line: its question, two choices and its write-in, which belongs to the thread.
    cx.simulate_keystrokes("down enter");
    assert!(cx.debug_bounds("inbox-answer-2").is_some());
    view.read_with(cx, |s, cx| {
        let inbox = s.inbox.as_ref().unwrap().read(cx);
        assert_eq!(inbox.open.as_ref().unwrap().0, parent.id);
    });
    click(cx, "inbox-send");
    view.read_with(cx, |s, cx| {
        let inbox = s.inbox.as_ref().unwrap().read(cx);
        assert!(inbox.note.as_ref().unwrap().1.contains("Choose"));
    });
    cx.simulate_keystrokes("2");
    assert!(received("parent").is_empty(), "a choice stays staged until Send");
    cx.simulate_keystrokes("enter");
    expect("parent", b"2\r");
    until(cx, &view, |i| i.sending.is_none() && i.sent.is_some());
    assert!(received("tests").is_empty());
    // The sub's question closes while a choice is staged: nothing is typed into what comes next.
    cx.simulate_keystrokes("up enter 1");
    show(repo, &child, "busy");
    click(cx, "inbox-send");
    until(cx, &view, |i| i.sending.is_none() && i.note.as_ref().is_some_and(|(_, why)| why.contains("changed or closed")));
    assert!(received("tests").is_empty());
    // Asked again, it is answered from the list as `mallee sub answer` would.
    show(repo, &child, "asks");
    view.update(cx, |s, cx| s.sync_inbox(cx));
    until(cx, &view, |i| matches!(i.asked.get(&child.id), Some(Some(_))));
    click(cx, "inbox-row-0");
    click(cx, "inbox-answer-1");
    click(cx, "inbox-send");
    expect("tests", b"1\r");
    assert_eq!(received("parent"), b"2\r");
    show(repo, &parent, "done");
    show(repo, &child, "done");
}
