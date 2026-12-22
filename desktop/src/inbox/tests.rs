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

/// The open question is on the screen, and stays there long enough to be read.
fn seen(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(crate::compose::sight::READ);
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
    Thread { head, pane: pane.map(Arc::new), state, project: Some(0), remote: None, subs: vec![], started: active, day: Day::Today }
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
        threads: vec![
            thread("Start the phone app", "codex", State::Waiting, 360, Some(gone("%1"))),
            done,
            thread("Rotate relay keys", "claude", State::Idle, 30, None),
            read,
        ],
    };
    let mut app = TestAppContext::single();
    let data = Catalog { projects: vec![project], koala, unread };
    let (view, cx) = shell(data, &mut app);
    view.update(cx, |s, _| s.read.insert(read_key, i64::MAX));
    // Names you gave show here as they do in the sidebar.
    view.update(cx, |s, _| {
        s.marks.names = vec![("relay-tests".into(), "Relay".into()), ("Start the phone app".into(), "Phone".into())];
    });
    click(cx, "sidebar-inbox");
    assert_eq!(
        places(&view, cx),
        [
            ("koala › Relay".into(), State::Waiting),
            ("Phone".into(), State::Waiting),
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
    // A shell keeps ⌃L to clear its screen.
    let ctrl_l = [gpui::Keystroke::parse("ctrl-l").unwrap()];
    let opens = |context: &str, cx: &mut VisualTestContext| {
        let stack = [gpui::KeyContext::parse(context).unwrap()];
        cx.update(|_, cx| {
            let (found, _) = cx.key_bindings().borrow().bindings_for_input(&ctrl_l, &stack);
            found.iter().any(|b| b.action().partial_eq(&crate::ToggleInbox))
        })
    };
    assert!(opens("Inbox", cx) && !opens("Terminal", cx));
    let _ = fs::remove_file(transcript());
}

/// Keys with no frame drawn between them.
fn press(i: &mut Inbox, keys: &[&'static str], window: &mut Window, cx: &mut Context<Inbox>) {
    for key in keys {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        i.key_down(&KeyDownEvent { keystroke, is_held: false, prefer_character_input: false }, window, cx);
    }
}

#[test]
fn an_open_line_shows_all_it_asks_and_only_the_picked_line_takes_a_digit() {
    let gone = |id: &str| Pane { id: id.into(), agent: "codex".into(), alive: Some(false), ..Default::default() };
    let waits = |name: &str, id: &str, ago| thread(name, "codex", State::Waiting, ago, Some(gone(id)));
    let project = Project {
        root: "/dev/null/mallee".into(),
        threads: vec![
            waits("Permission", "%1", 10),
            waits("Write-in", "%2", 20),
            waits("In parts", "%3", 30),
            waits("Unverified", "%4", 40),
        ],
    };
    let mut app = TestAppContext::single();
    let koala = thread("koala", "claude", State::Idle, 0, None);
    let (view, cx) = shell(Catalog { projects: vec![project], koala, unread: HashMap::new() }, &mut app);
    // A thread is open behind the Inbox, so a shell could open too.
    view.update(cx, |s, cx| {
        let key = s.data.as_ref().unwrap().projects[0].threads[3].key();
        s.select(key, cx);
    });
    click(cx, "sidebar-inbox");
    until(cx, &view, |i| i.asked.len() == 4);
    let ask = |text: &str, custom: bool, prompt: Option<&str>| {
        let options = vec!["Yes".to_owned(), "No".to_owned()];
        let asks = mallee::types::Asks { text: text.into(), options, prompt: prompt.map(Into::into), ..Default::default() };
        Some(Question { asks, request: None, custom })
    };
    let mut parts = ask("Which client?", false, Some("c"));
    parts.as_mut().unwrap().asks.tabs = vec![("Client".into(), false), ("Server".into(), false)];
    let read = vec![
        ("%1".to_owned(), ask("Bash command\n\n  rm -rf build\n  Clean the build", false, Some("a"))),
        ("%2".to_owned(), ask("Which platform?", true, Some("b"))),
        ("%3".to_owned(), parts),
        ("%4".to_owned(), ask("Go on?", false, None)),
    ];
    let inbox = view.read_with(cx, |s, _| s.inbox.clone().unwrap());
    let tell = |cx: &mut VisualTestContext| {
        inbox.update(cx, |i, cx| i.asked_now(read.clone(), cx));
        cx.run_until_parked();
    };
    let open = |cx: &mut VisualTestContext| {
        inbox.read_with(cx, |i, _| i.open.as_ref().map(|(id, stage)| (id.clone(), stage.pick)))
    };
    tell(cx);
    // A permission's command is under its heading: never approved unseen.
    assert!(cx.debug_bounds("inbox-question-rest").is_none());
    cx.simulate_keystrokes("enter");
    assert!(cx.debug_bounds("inbox-question-rest").is_some());
    assert_eq!(after_first_line("Bash command\n\n  rm -rf build\n  Clean"), "  rm -rf build\n  Clean");
    // The pick moves to a question in parts, which its thread answers: a digit there stages nothing on %1.
    cx.simulate_keystrokes("down down 1");
    assert_eq!(open(cx), Some(("%1".into(), None)));
    assert!(view.read_with(cx, |s, _| s.inbox.is_some()));
    // On a line that can be answered it opens that line to be read, and then stages the choice there.
    cx.simulate_keystrokes("up 1");
    assert_eq!(open(cx), Some(("%2".into(), None)));
    seen(cx);
    cx.simulate_keystrokes("1");
    assert_eq!(open(cx), Some(("%2".into(), Some(1))));
    assert!(cx.debug_bounds("inbox-answer-3").is_some(), "the write-in after codex's options");
    // The line above leaves, with a choice staged on this one: Enter and a digit are not for the line in its
    // place, until it is picked.
    cx.simulate_keystrokes("up");
    let all = inbox.read_with(cx, |i, _| i.items.clone());
    inbox.update(cx, |i, cx| {
        i.set_items(all[1..].to_vec(), cx);
        i.reading = None; // these panes are not there to read
    });
    cx.simulate_keystrokes("2 enter");
    assert_eq!(open(cx), Some(("%2".into(), Some(1))));
    inbox.read_with(cx, |i, _| assert!(i.lost && i.sending.is_none() && i.note.is_none()));
    cx.simulate_keystrokes("down 2");
    assert_eq!(open(cx), Some(("%2".into(), Some(2))));
    inbox.update(cx, |i, cx| {
        i.set_items(all, cx);
        i.reading = None; // these panes are not there to read
    });
    assert_eq!(inbox.read_with(cx, |i, _| i.picked), 1, "back above it");
    // Another question comes to the open line, and the keys meant for the last one before the next frame: it is
    // opened to be read, and nothing is chosen or sent.
    inbox.update_in(cx, |i, window, cx| {
        assert_eq!(i.open.as_ref().map(|(id, stage)| (id.as_str(), stage.pick)), Some(("%2", Some(2))));
        i.asked_now(vec![("%2".to_owned(), ask("Delete it all?", true, Some("d")))], cx);
        press(i, &["2", "enter"], window, cx);
        assert_eq!(i.open.as_ref().map(|(id, stage)| (id.as_str(), stage.pick)), Some(("%2", None)));
        assert!(i.sending.is_none() && i.note.is_some());
        i.collapse(cx);
    });
    // The window draws it before each key, and still nobody has read it.
    cx.simulate_keystrokes("2 enter 2 enter");
    assert_eq!(open(cx), Some(("%2".into(), None)));
    inbox.read_with(cx, |i, _| {
        assert!(i.sending.is_none() && i.note.as_ref().is_some_and(|(_, why)| why.contains("is new")));
    });
    seen(cx);
    cx.simulate_keystrokes("2");
    assert_eq!(open(cx), Some(("%2".into(), Some(2))));
    inbox.update_in(cx, |i, window, cx| {
        press(i, &["enter"], window, cx);
        assert!(i.sending.is_some(), "seen, it goes");
    });
    until(cx, &view, |i| i.sending.is_none());
    inbox.update(cx, |i, _| i.reading = None);
    tell(cx);
    // A question that cannot be verified is only shown, and stays open while it is unchanged.
    click(cx, "inbox-row-3");
    tell(cx);
    assert_eq!(open(cx), Some(("%4".into(), None)));
    assert!(cx.debug_bounds("inbox-send").is_none() && cx.debug_bounds("inbox-open-thread").is_some());
    // Behind the Inbox, a shell's key opens none.
    cx.simulate_keystrokes("ctrl-`");
    cx.run_until_parked();
    assert!(view.read_with(cx, |s, _| s.active_tab().is_none() && s.inbox.is_some()));
    // A question in parts opens its thread.
    click(cx, "inbox-row-2");
    view.read_with(cx, |s, _| {
        assert!(s.inbox.is_none());
        assert_eq!(s.thread().unwrap().title(), "In parts");
    });
    // Its thread shows even when a file or shell tab was left open over it.
    view.update(cx, |s, cx| s.open_tab(crate::tabs::Tab::File("README.md".into()), cx));
    assert!(view.read_with(cx, |s, _| s.active_tab().is_some()));
    click(cx, "sidebar-inbox");
    until(cx, &view, |i| i.asked.len() == 4);
    click(cx, "inbox-row-2");
    assert!(view.read_with(cx, |s, _| s.inbox.is_none() && s.active_tab().is_none()));
}

/// Shows `state` on a scripted agent of `tests/compose.py`: a question (asks), codex's approval of a command (ls, then
/// rm, or one cut off), a prompt (busy, done).
pub(crate) fn show(repo: &Path, p: &Pane, state: &str) {
    let (code, marker) = match state {
        "asks" => ("1", "Which suite?"),
        "ls" => ("5", "$ ls build"),
        "rm" => ("6", "$ rm -rf build"),
        "cut" => ("7", "$ cargo test"),
        _ => ("0", "? for shortcuts"),
    };
    mux::tag(&p.id, "state", if code == "0" { state } else { "asks" });
    mux::tag(&p.id, "permission", "one");
    let path = repo.join(&p.name).with_extension("screen");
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
    let project = Project { root: repo.to_string_lossy().into_owned(), threads: vec![top] };
    let mut app = TestAppContext::single();
    let (view, cx) = shell(Catalog { projects: vec![project], koala: thread("koala", "claude", State::Idle, 0, None), unread: HashMap::new() }, &mut app);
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
    seen(cx);
    click(cx, "inbox-send");
    view.read_with(cx, |s, cx| {
        let inbox = s.inbox.as_ref().unwrap().read(cx);
        assert!(inbox.note.as_ref().unwrap().1.contains("Choose"));
    });
    cx.simulate_keystrokes("2");
    assert!(received("parent").is_empty(), "a choice stays staged until Send");
    cx.simulate_keystrokes("enter");
    expect("parent", b"2");
    // Taken: it closes with nothing to say, and its question is gone with it.
    until(cx, &view, |i| i.sending.is_none() && i.open.is_none() && i.note.is_none() && matches!(i.asked.get(&parent.id), Some(None)));
    assert!(received("tests").is_empty());
    // The sub's question closes while a choice is staged: nothing is typed into what comes next.
    cx.simulate_keystrokes("up enter");
    seen(cx);
    cx.simulate_keystrokes("1");
    show(repo, &child, "busy");
    click(cx, "inbox-send");
    until(cx, &view, |i| i.sending.is_none() && i.note.as_ref().is_some_and(|(_, why)| why.contains("changed or closed")));
    assert!(received("tests").is_empty());
    // Asked again, it is answered from the list as `mallee sub answer` would.
    show(repo, &child, "asks");
    view.update(cx, |s, cx| s.sync_inbox(cx));
    until(cx, &view, |i| matches!(i.asked.get(&child.id), Some(Some(_))));
    click(cx, "inbox-row-0");
    seen(cx);
    click(cx, "inbox-answer-1");
    click(cx, "inbox-send");
    expect("tests", b"1");
    assert_eq!(received("parent"), b"2");
    // An agent that ended keeps its question on its screen: the list, read before that, does not answer it.
    show(repo, &parent, "busy");
    view.update(cx, |s, cx| s.sync_inbox(cx));
    until(cx, &view, |i| i.sent.as_ref().is_none_or(|(id, _)| *id != parent.id));
    show(repo, &parent, "asks");
    view.update(cx, |s, cx| s.sync_inbox(cx));
    until(cx, &view, |i| matches!(i.asked.get(&parent.id), Some(Some(_))));
    cx.simulate_keystrokes("down enter");
    seen(cx);
    cx.simulate_keystrokes("1");
    let tmux = |args: &[&str]| {
        let out = Command::new("tmux").arg("-S").arg(env::var_os("MALLEE_MUX_TMUX_SOCKET").unwrap()).args(args).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    tmux(&["set-option", "-p", "-t", &parent.id, "remain-on-exit", "on"]);
    fs::write(repo.join("parent.tmp"), "9").unwrap();
    fs::rename(repo.join("parent.tmp"), repo.join("parent.screen")).unwrap();
    for _ in 0..200 {
        if !mux::alive(&parent.id) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let screen = mux::capture(&parent.id);
    assert!(!mux::alive(&parent.id) && screen.contains("Integration"), "{screen}");
    click(cx, "inbox-send");
    until(cx, &view, |i| i.sending.is_none() && i.note.as_ref().is_some_and(|(_, why)| why.contains("is offline")));
    // No hook names its question: it is answered here only on a tmux that counts what a pane draws (3.8).
    show(repo, &child, "asks");
    mux::tag(&child.id, "permission", "");
    let counts = Command::new("tmux").arg("-S").arg(env::var_os("MALLEE_MUX_TMUX_SOCKET").unwrap())
        .args(["display", "-p", "-t", &child.id, "#{pane_output_generation}"]).output().unwrap().stdout.trim_ascii() != b"";
    view.update(cx, |s, cx| s.sync_inbox(cx));
    until(cx, &view, |i| matches!(i.asked.get(&child.id), Some(Some(q)) if q.verified() == counts));
    show(repo, &child, "done");
}

#[test]
fn the_mark_beside_inbox_is_on_only_and_always_when_a_line_waits() {
    let pane = || Some(Pane { id: "%1".into(), agent: "codex".into(), alive: Some(false), ..Default::default() });
    let mut top = thread("Rotate relay keys", "claude", State::Idle, 30, None);
    top.subs.push(thread("relay-tests", "codex", State::Waiting, 60, pane()));
    let done = thread("Match comments to plans", "claude", State::Done, 720, None);
    let unread = HashMap::from([(done.key(), vec![])]);
    let project = Project { root: "/dev/null/mallee".into(), threads: vec![top, done] };
    let mut app = TestAppContext::single();
    let (view, cx) = shell(Catalog { projects: vec![project], koala: thread("koala", "claude", State::Idle, 0, None), unread }, &mut app);
    let marked = |cx: &mut VisualTestContext| {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let lines = view.read_with(cx, |s, _| s.inbox_items().iter().filter(|i| i.state == State::Waiting).count());
        let on = cx.debug_bounds("state-inbox").is_some();
        assert_eq!(on, lines > 0);
        on
    };
    assert!(marked(cx));
    // Nothing done to the sidebar puts it out.
    view.update(cx, |s, _| s.project_folded = true);
    assert!(marked(cx), "in a folded project");
    view.update(cx, |s, _| s.project = 1);
    assert!(marked(cx), "in a project not shown");
    let ids = || vec!["Rotate relay keys".to_owned(), "relay-tests".to_owned()];
    view.update(cx, |s, _| s.marks.muted = ids());
    assert!(marked(cx), "muted");
    view.update(cx, |s, _| s.marks.hidden = ids().into_iter().map(|id| (id, i64::MAX.to_string())).collect());
    assert!(marked(cx), "hidden");
    view.update(cx, |s, _| s.marks.archived = ids());
    assert!(marked(cx), "archived");
    // Nor is it out of sight with the sidebar: its button in the title bar has it then.
    let toggle = |cx: &mut VisualTestContext| cx.debug_bounds("state-toggle").is_some();
    assert!(!toggle(cx));
    view.update(cx, |s, cx| s.toggle_sidebar(cx));
    cx.run_until_parked();
    assert!(toggle(cx));
    view.update(cx, |s, cx| s.toggle_sidebar(cx));
    cx.run_until_parked();
    assert!(!toggle(cx));
    // One the list cannot show waits without a line, and a line that only finished waits for nothing.
    let sub = |s: &mut Shell, change: &dyn Fn(&mut Thread)| change(&mut s.data.as_mut().unwrap().projects[0].threads[0].subs[0]);
    view.update(cx, |s, _| sub(s, &|t| t.pane = None));
    assert!(!marked(cx), "no line");
    view.update(cx, |s, _| sub(s, &|t| (t.pane, t.state) = (pane().map(Arc::new), State::Done)));
    assert!(!marked(cx), "answered");
    view.update(cx, |s, cx| s.toggle_sidebar(cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("sidebar-toggle").is_some() && !toggle(cx));
}

/// codex asks for one command after another in the same words, under one hook: only the one that was read is answered.
#[test]
fn the_inbox_answers_only_the_command_it_showed() {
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
    let id = mux::all_panes().into_iter().find(|p| p.name == "parent").unwrap().id;
    mux::tag(&id, "agent", "codex");
    let pane = mux::all_panes().into_iter().find(|p| p.id == id).unwrap();
    show(repo, &pane, "ls");
    let received = || fs::read(repo.join("parent")).unwrap();
    let waits = thread("Clean up", "codex", State::Waiting, 60, Some(pane.clone()));
    let project = Project { root: repo.to_string_lossy().into_owned(), threads: vec![waits] };
    let mut app = TestAppContext::single();
    let koala = thread("koala", "claude", State::Idle, 0, None);
    let (view, cx) = shell(Catalog { projects: vec![project], koala, unread: HashMap::new() }, &mut app);
    click(cx, "sidebar-inbox");
    let asks = |i: &Inbox, command: &str| i.question(&pane.id).is_some_and(|q| q.asks.text.ends_with(command));
    // Read again and again, as the catalog has it done: one look can find the box half drawn.
    let read_until = |cx: &mut VisualTestContext, ready: &dyn Fn(&Inbox) -> bool| {
        for _ in 0..300 {
            view.update(cx, |s, cx| s.sync_inbox(cx));
            cx.run_until_parked();
            if view.read_with(cx, |s, cx| ready(s.inbox.as_ref().unwrap().read(cx))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let now = view.read_with(cx, |s, cx| s.inbox.as_ref().unwrap().read(cx).question(&pane.id).map(|q| q.asks.text.clone()));
        panic!("the Inbox never read it: {now:?}, on the screen:\n{}", mux::capture(&pane.id));
    };
    let read = |cx: &mut VisualTestContext, command: &str| read_until(cx, &|i| asks(i, command));
    let picked = |cx: &mut VisualTestContext| view.read_with(cx, |s, cx| s.inbox.as_ref().unwrap().read(cx).open.as_ref().map(|(_, stage)| stage.pick));
    let told = |cx: &mut VisualTestContext, why: &str| {
        until(cx, &view, |i| i.sending.is_none() && i.note.as_ref().is_some_and(|(_, note)| note.contains(why)));
    };

    // The command is on the open line, above what approves it, which nothing before that does.
    read(cx, "$ ls build");
    assert!(cx.debug_bounds("inbox-send").is_none() && cx.debug_bounds("inbox-question-rest").is_none());
    cx.simulate_keystrokes("enter");
    let (command, yes) = (cx.debug_bounds("inbox-question-rest").unwrap(), cx.debug_bounds("inbox-answer-1").unwrap());
    assert!(command.size.height > px(0.) && command.bottom() <= yes.top());

    // Another command comes with the first one's choice staged, before the list has read it.
    seen(cx);
    cx.simulate_keystrokes("1");
    assert_eq!(picked(cx), Some(Some(1)));
    show(repo, &pane, "rm");
    cx.simulate_keystrokes("enter");
    told(cx, "changed or closed");
    assert!(received().is_empty());
    // Refused, it is chosen again before another Enter counts.
    assert_ne!(picked(cx), Some(Some(1)));
    // Read, the choice is gone with its question; keys meant for the first open the second to be read, no more.
    read(cx, "$ rm -rf build");
    assert_ne!(picked(cx), Some(Some(1)));
    show(repo, &pane, "ls");
    read(cx, "$ ls build");
    if picked(cx).is_none() {
        cx.simulate_keystrokes("enter");
    }
    show(repo, &pane, "rm");
    let (_, now) = sub::observe(&mux::all_panes().into_iter().find(|p| p.id == id).unwrap());
    let inbox = view.read_with(cx, |s, _| s.inbox.clone().unwrap());
    inbox.update_in(cx, |i, window, cx| {
        i.reading = None;
        i.asked_now(vec![(id.clone(), now)], cx);
        press(i, &["1", "enter"], window, cx);
        assert!(i.open.as_ref().is_none_or(|(_, stage)| stage.pick.is_none()) && i.sending.is_none());
    });
    assert!(received().is_empty());

    // Answered, the next box is there at once: it gets neither the first one's Enter nor its choice.
    show(repo, &pane, "ls");
    read(cx, "$ ls build");
    if picked(cx).is_none() {
        cx.simulate_keystrokes("enter");
    }
    seen(cx);
    cx.simulate_keystrokes("1");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    // Not for "sent": the next box, read in the same step, has taken its place by then.
    until(cx, &view, |i| i.sending.is_none());
    read(cx, "$ rm -rf build");
    assert_ne!(picked(cx), Some(Some(1)));
    assert_eq!(received(), b"1");

    // One whose heading is off the screen offers no answer and says where it is given.
    show(repo, &pane, "cut");
    read_until(cx, &|i| i.question(&pane.id).is_some_and(|q| !q.asks.text.contains("rm -rf")));
    if picked(cx).is_none() {
        cx.simulate_keystrokes("enter");
    }
    seen(cx);
    cx.simulate_keystrokes("1 enter");
    assert_eq!(picked(cx), Some(None));
    assert!(cx.debug_bounds("inbox-refused").is_some() && cx.debug_bounds("inbox-open-thread").is_some());
    assert!(cx.debug_bounds("inbox-answer-1").is_none() && cx.debug_bounds("inbox-send").is_none());
    click(cx, "inbox-copy-command");
    told(cx, "Copied: cd '");
    assert_eq!(received(), b"1");
}

/// The last of a full list opens where its command and choices can be read, and one taller than the list is read
/// to its end before it takes an answer.
#[test]
fn an_answer_counts_once_all_of_the_question_was_on_the_screen() {
    let waits = |id: &str, ago| {
        let pane = Pane { id: id.into(), agent: "codex".into(), alive: Some(false), ..Default::default() };
        thread(id, "codex", State::Waiting, ago, Some(pane))
    };
    let threads = vec![waits("%1", 10), waits("%2", 20), waits("%3", 30), waits("%4", 40)];
    let project = Project { root: "/dev/null/mallee".into(), threads };
    let mut app = TestAppContext::single();
    let koala = thread("koala", "claude", State::Idle, 0, None);
    let (view, cx) = shell(Catalog { projects: vec![project], koala, unread: HashMap::new() }, &mut app);
    cx.simulate_resize(size(px(1440.), px(430.)));
    click(cx, "sidebar-inbox");
    until(cx, &view, |i| i.asked.len() == 4);
    let inbox = view.read_with(cx, |s, _| s.inbox.clone().unwrap());
    let ask = |cx: &mut VisualTestContext, text: &str| {
        let read = ["%1", "%2", "%3", "%4"].map(|id| {
            let options = vec!["Yes".to_owned(), "No".to_owned()];
            let asks = mallee::types::Asks { text: text.into(), options, prompt: Some(id.into()), ..Default::default() };
            (id.to_owned(), Some(Question { asks, request: None, custom: false }))
        });
        inbox.update(cx, |i, cx| i.asked_now(read.into(), cx));
        cx.run_until_parked();
    };
    let pick = |cx: &mut VisualTestContext| inbox.read_with(cx, |i, _| i.open.as_ref().map(|(id, stage)| (id.clone(), stage.pick)));
    let inside = |cx: &mut VisualTestContext, id: &'static str| {
        let (list, part) = (cx.debug_bounds("inbox-rows").unwrap(), cx.debug_bounds(id).unwrap());
        part.top() >= list.top() - px(1.) && part.bottom() <= list.bottom() + px(1.)
    };

    ask(cx, "Would you like to run the following command?\n\n$ rm -rf build");
    assert!(!inside(cx, "inbox-row-3"), "the list is full");
    cx.simulate_keystrokes("up enter");
    cx.run_until_parked();
    assert!(inside(cx, "inbox-question-rest") && inside(cx, "inbox-answer-2") && inside(cx, "inbox-send"));
    seen(cx);
    cx.simulate_keystrokes("1");
    assert_eq!(pick(cx), Some(("%4".into(), Some(1))));

    // Two commands of one approval are two lines, and closed the line says that there is a second.
    assert_eq!(in_short("Allow it? Ran echo\nrm -rf ~"), "Allow it? Ran echo …");
    assert_eq!(in_short("\nAllow it? Ran ec\u{200b}ho\n"), "Allow it? Ran ec\\u{200b}ho");
    let mut under = |text: &str| {
        ask(cx, text);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.debug_bounds("inbox-question-rest").unwrap().size.height
    };
    let one = under("Allow it? Ran echo\nrm -rf ~");
    assert_eq!(under("Allow it? Ran echo\nrm -rf ~\nls"), one + px(18.));

    // Forty lines: a digit moves on through them, and chooses only when the last choice was in view too.
    let lines = (0..40).map(|n| format!("echo {n}")).collect::<Vec<_>>().join("\n");
    ask(cx, &format!("Run this?\n{lines}"));
    assert_eq!(pick(cx), None);
    cx.simulate_keystrokes("enter");
    seen(cx);
    let (list, row) = (cx.debug_bounds("inbox-rows").unwrap(), cx.debug_bounds("inbox-row-3").unwrap());
    assert!((row.top() - list.top()).abs() <= px(1.), "from its top");
    cx.simulate_keystrokes("1 enter");
    assert_eq!(pick(cx), Some(("%4".into(), None)));
    inbox.read_with(cx, |i, _| {
        assert!(i.sending.is_none() && i.note.as_ref().is_some_and(|(_, why)| why.contains("whole question")));
    });
    for _ in 0..20 {
        seen(cx);
        cx.simulate_keystrokes("1");
        if pick(cx) == Some(("%4".into(), Some(1))) {
            break;
        }
    }
    assert_eq!(pick(cx), Some(("%4".into(), Some(1))));
    assert!(inside(cx, "inbox-answer-2"));
}
