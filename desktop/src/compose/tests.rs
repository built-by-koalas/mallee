use super::*;
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::{mux, readers::Conversation, session};
use std::{env, fs, path::Path, process::Command};

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

fn tick(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
}

/// The question is on the screen, and stays there long enough to be read.
fn seen(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.executor().advance_clock(sight::READ);
    cx.run_until_parked();
}

/// What a fake agent has been sent, once `done` says it is all there; after 10 s, whatever there is.
/// Its file is only there once the agent has started, and grows a byte at a time.
fn written(file: &Path, done: impl Fn(&[u8]) -> bool) -> Vec<u8> {
    for _ in 0..1000 {
        let got = fs::read(file).unwrap_or_default();
        if done(&got) {
            return got;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    fs::read(file).unwrap_or_default()
}

// Use a fresh process: HOME, the agent search path and the mux socket must be private even
// while the rest of cargo test is running on other threads.
#[test]
fn keyboard_to_private_agent() {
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
    assert_eq!(env::current_dir().unwrap(), repo);
    let home = repo.parent().unwrap().join("home");
    assert_eq!(env::var_os("MALLEE_MUX_TMUX_SOCKET").unwrap(), home.join("private.sock"));
    assert_eq!(env::var_os("TMUX_TMPDIR").unwrap(), repo.parent().unwrap());
    assert!(env::var_os("TMUX").is_none() && env::var_os("TMUX_PANE").is_none());
    let panes = mux::all_panes();
    assert_eq!(panes.len(), 2);
    let parent = panes.iter().find(|p| p.conversation() == "parent").unwrap();
    let child = panes.iter().find(|p| p.parent == parent.id).unwrap();
    assert_eq!(child.name, "tests");
    let file = repo.join("parent.jsonl");
    let user = |text: &str| format!(r#"{{"type":"user","message":{{"role":"user","content":"{text}"}}}}"#);
    fs::write(&file, user("Start")).unwrap();
    let conv = Conversation {
        id: "parent".into(),
        agent: "claude",
        file: file.clone(),
        cwd: repo.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let head = session::head(conv.clone(), &panes);
    let thread = Thread {
        head,
        pane: Some(Arc::new(parent.clone())),
        state: State::Idle,
        project: Some(0),
        remote: None,
        subs: vec![],
        day: crate::catalog::Day::Today,
        started: 0,
    };
    let mut cx = TestAppContext::single();
    cx.set_global(Theme::dark());
    let (shell, cx) = cx.add_window_view(|_, cx| {
        let doc = cx.new(|cx| {
            let mut v = ThreadView::new(conv, cx);
            v.bind(&thread, cx);
            v
        });
        cx.subscribe(&doc, |_: &mut crate::Shell, _, _: &StatusChanged, cx| cx.notify()).detach();
        crate::Shell { document: Some(doc), selected: Some(thread.key()), hidden: true, ..Default::default() }
    });
    let doc = shell.read_with(cx, |s, _| s.document.clone().unwrap());
    cx.simulate_resize(size(px(1200.), px(826.)));
    tick(cx);
    let received = |name: &str| fs::read(repo.join(name)).unwrap_or_default();
    let expect = |name: &str, bytes: &[u8]| assert_eq!(written(&repo.join(name), |got| got == bytes), bytes);
    check_draft_owner(&thread, parent, child);
    assert!(received("parent").is_empty() && received("tests").is_empty());
    // A stale offline row cannot take a follower from this process or another live client.
    for owner in [child.pid.to_string(), std::process::id().to_string()] {
        mux::tag(&parent.id, "follower", &owner);
        let result = delivery::deliver(&thread.head, &mut None, &mut None, Action::Say("wrong".into()), &Default::default());
        assert!(result.unwrap_err().contains("already has a chat"));
        assert_eq!(mux::tagged(&parent.id, "follower"), owner);
        assert!(received("parent").is_empty());
    }
    mux::untag(&parent.id, "follower");
    // opencode draws several lines folded: they go all the same, once
    let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/opencode_box.py");
    let id = mallee::tmux::run(&["new-window", "-dP", "-F", "#{pane_id}", "-c", &repo.to_string_lossy(), "python3", fake, "folded"]).unwrap();
    for _ in 0..500 {
        if mux::capture(id.trim()).contains("Build") { break; }
        std::thread::sleep(Duration::from_millis(10));
    }
    for (k, v) in [("agent", "opencode"), ("started", "1"), ("session", "folded")] { mux::tag(id.trim(), k, v); }
    let folded = mux::all_panes().into_iter().find(|p| p.id == id.trim()).unwrap();
    let head = session::head(Conversation { id: "folded".into(), agent: "opencode", ..thread.head.conv.clone() }, std::slice::from_ref(&folded));
    delivery::deliver(&head, &mut Some(Arc::new(folded)), &mut None, Action::Say("Which?\n\nThe red\nor the blue".into()), &Default::default()).unwrap();
    expect("folded", b"\"Which?\\n\\nThe red\\nor the blue\"\n");
    mux::close(id.trim());
    // A copy resumed in another worktree keeps the session id, and its sub can sit in this
    // checkout's tmux session. Sending to the offline local copy starts it here instead.
    mux::tag(&child.id, "session", "copied");
    mux::tag(&child.id, "worktree", &repo.parent().unwrap().join("other").to_string_lossy());
    let copied = Conversation { id: "copied".into(), file: repo.join("copied.jsonl"), ..thread.head.conv.clone() };
    fs::write(&copied.file, user("Start")).unwrap();
    let mut resumed = None;
    delivery::deliver(&session::head(copied, &[]), &mut resumed, &mut None, Action::Say("local only".into()), &Default::default()).unwrap();
    expect("copied", b"local only\r");
    assert!(received("tests").is_empty());
    mux::tag(&child.id, "session", "tests");
    mux::untag(&child.id, "worktree");
    let resumed = resumed.unwrap();
    assert!(resumed.parent.is_empty() && resumed.id != child.id && resumed.id != parent.id);
    mux::close(&resumed.id);
    cx.simulate_input("h🍃");
    cx.simulate_keystrokes("backspace i shift-enter a b");
    assert!(received("parent").is_empty());
    doc.read_with(cx, |v, _| assert_eq!(v.compose.draft.buf.text, "hi\nab"));
    click(cx, "add-tab");
    click(cx, "add-Terminal");
    assert!(cx.debug_bounds("send-or-stop").is_none());
    cx.simulate_keystrokes("x enter escape");
    click(cx, "tab-0");
    assert!(cx.debug_bounds("close-tab").is_none());
    doc.read_with(cx, |v, _| assert_eq!(v.compose.draft.buf.text, "hi\nab"));
    assert!(received("parent").is_empty());
    cx.simulate_keystrokes("enter");
    expect("parent", b"hi\rab\r");
    doc.read_with(cx, |v, _| assert_eq!(v.compose.pending.len(), 1));
    fs::write(&file, format!("{}\n{}\n", user("Start"), user(r"hi\nab"))).unwrap();
    tick(cx);
    doc.read_with(cx, |v, _| assert!(v.compose.pending.is_empty()));
    // A review's reply goes out through this composer, hears that it went, and leaves this draft alone.
    cx.simulate_input("mine");
    let outcome = doc.update(cx, |v, cx| v.say("review".into(), cx)).unwrap();
    tick(cx);
    expect("parent", b"hi\rab\rreview\r");
    assert_eq!(outcome.try_recv(), Ok(Ok(())));
    doc.read_with(cx, |v, _| assert_eq!(v.compose.draft.buf.text, "mine"));
    fs::write(&file, format!("{}\n{}\n{}\n", user("Start"), user(r"hi\nab"), user("review"))).unwrap();
    tick(cx);
    doc.read_with(cx, |v, _| assert!(v.compose.pending.is_empty()));
    cx.simulate_keystrokes("secondary-a backspace");
    let show = |p: &Pane, state: &str| {
        mux::tag(&p.id, "state", if state == "draft" { "done" } else { state });
        mux::tag(&p.id, "permission", "one");
        let path = repo.join(&p.name).with_extension("screen");
        let (code, marker) = match state {
            "asks" => ("1", "Which suite?"),
            "draft" => ("4", "keep this"),
            _ => ("0", "? for shortcuts"),
        };
        fs::write(path.with_extension("tmp"), code).unwrap();
        fs::rename(path.with_extension("tmp"), &path).unwrap();
        for _ in 0..100 {
            if !path.exists() && mux::capture(&p.id).contains(marker) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("fake agent did not draw {state}");
    };
    // A child appearing mid-draft may not take the next keystrokes or pass them back.
    show(parent, "busy");
    tick(cx);
    cx.simulate_input("unfinished");
    show(child, "asks");
    tick(cx);
    cx.simulate_keystrokes("2 enter");
    doc.read_with(cx, |v, _| assert!(!v.compose.stage.selected(2)));
    seen(cx);
    click(cx, "answer-3");
    cx.simulate_input("child words");
    cx.simulate_keystrokes("escape");
    tick(cx);
    doc.read_with(cx, |v, _| assert!(!v.compose.stage.writing));
    click(cx, "answer-2");
    show(child, "done");
    tick(cx);
    cx.simulate_keystrokes("enter");
    assert!(received("tests").is_empty());
    assert_eq!(received("parent"), b"hi\rab\rreview\r");
    doc.read_with(cx, |v, _| assert_eq!(v.compose.draft.buf.text, "unfinished"));
    cx.simulate_keystrokes("tab secondary-a backspace");

    show(parent, "asks");
    tick(cx);
    seen(cx);
    cx.simulate_keystrokes("2");
    doc.read_with(cx, |v, _| assert!(v.compose.stage.selected(2)));
    assert_eq!(received("parent"), b"hi\rab\rreview\r");
    click(cx, "send-answer");
    expect("parent", b"hi\rab\rreview\r2");
    assert!(cx.debug_bounds("working").is_none());
    show(parent, "busy");
    tick(cx);
    // The person's last turn was just written: Working, with no elapsed time yet.
    assert!(cx.debug_bounds("working").is_some());
    doc.read_with(cx, |v, _| assert!(crate::thread::elapsed(v.live_since()).is_none()));
    cx.simulate_keystrokes("escape");
    tick(cx);
    cx.simulate_keystrokes("escape");
    expect("parent", b"hi\rab\rreview\r2\x03");
    show(parent, "done");
    show(child, "asks");
    tick(cx);
    seen(cx);
    click(cx, "answer-2");
    assert!(received("tests").is_empty());
    click(cx, "send-answer");
    expect("tests", b"2");
    // The same question stands there again. A retry needs a fresh pick and another Send.
    show(child, "asks");
    click(cx, "send-answer");
    cx.executor().advance_clock(Duration::from_secs(6));
    cx.run_until_parked();
    doc.read_with(cx, |v, _| {
        assert!(v.compose.notice.as_ref().unwrap().0.contains("Still waiting"));
        assert!(!v.compose.stage.selected(2));
    });
    cx.simulate_keystrokes("enter");
    click(cx, "answer-2");
    assert_eq!(received("tests"), b"2");
    click(cx, "send-answer");
    expect("tests", b"22");
    assert_eq!(received("parent"), b"hi\rab\rreview\r2\x03");
    show(child, "done");
    show(parent, "asks");
    tick(cx);
    seen(cx);
    click(cx, "answer-1");
    mux::tag(&parent.id, "permission", "another");
    click(cx, "send-answer");
    doc.read_with(cx, |v, _| assert!(v.compose.notice.as_ref().unwrap().0.contains("changed")));
    assert_eq!(received("parent"), b"hi\rab\rreview\r2\x03");
    tick(cx);
    seen(cx);
    click(cx, "answer-3");
    cx.simulate_keystrokes("y e s");
    assert_eq!(received("parent"), b"hi\rab\rreview\r2\x03");
    click(cx, "send-answer");
    expect("parent", b"hi\rab\rreview\r2\x033yes\r");

    show(parent, "busy");
    show(child, "asks");
    tick(cx);
    click(cx, "send-or-stop");
    expect("parent", b"hi\rab\rreview\r2\x033yes\r\x03");
    assert_eq!(received("tests"), b"22");
    show(child, "done");
    show(parent, "draft");
    tick(cx);
    cx.simulate_keystrokes("tab n e x t");
    click(cx, "send-or-stop");
    doc.read_with(cx, |v, _| {
        assert!(v.compose.notice.as_ref().unwrap().0.contains("Unsent text"));
        assert_eq!(v.compose.draft.buf.text, "next");
    });
    cx.executor().advance_clock(Duration::from_secs(6));
    cx.run_until_parked();
    doc.read_with(cx, |v, _| assert!(v.compose.notice.is_none()));
    show(parent, "done");
    tick(cx);
    click(cx, "send-or-stop");
    expect("parent", b"hi\rab\rreview\r2\x033yes\r\x03next\r");

    // ⌥⏎ while it works queues: shown, removable, and sent as each turn ends, one at a time.
    show(parent, "busy");
    tick(cx);
    for words in ["later", "never", "last"] {
        cx.simulate_input(words);
        cx.simulate_keystrokes("alt-enter");
    }
    doc.read_with(cx, |v, _| assert_eq!(v.compose.queue, ["later", "never", "last"]));
    assert!(cx.debug_bounds("queued-2").is_some());
    click(cx, "unqueue-1");
    doc.read_with(cx, |v, _| assert_eq!(v.compose.queue, ["later", "last"]));
    tick(cx);
    assert_eq!(received("parent"), b"hi\rab\rreview\r2\x033yes\r\x03next\r");
    show(parent, "done");
    tick(cx);
    expect("parent", b"hi\rab\rreview\r2\x033yes\r\x03next\rlater\r");
    doc.read_with(cx, |v, _| assert_eq!(v.compose.queue, ["last"]));
    // A turn that asks holds the queue, and its end sends it.
    show(parent, "busy");
    tick(cx);
    show(parent, "asks");
    tick(cx);
    doc.read_with(cx, |v, _| assert_eq!((v.compose.state, v.compose.queue.len()), (State::Waiting, 1)));
    assert!(cx.debug_bounds("queued-0").is_some(), "still there to take back");
    show(parent, "done");
    tick(cx);
    expect("parent", b"hi\rab\rreview\r2\x033yes\r\x03next\rlater\rlast\r");
    doc.read_with(cx, |v, _| assert!(v.compose.queue.is_empty()));
    cx.simulate_keystrokes("tab");

    show(child, "asks");
    tick(cx);
    seen(cx);
    cx.simulate_keystrokes("1");
    fs::write(repo.join("tests.tmp"), "9").unwrap();
    fs::rename(repo.join("tests.tmp"), repo.join("tests.screen")).unwrap();
    for _ in 0..1000 {
        if !mux::alive(&child.id) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!mux::alive(&child.id));
    click(cx, "send-answer");
    doc.read_with(cx, |v, _| assert!(v.compose.notice.as_ref().unwrap().0.contains("offline")));
    assert_eq!(received("tests"), b"22");
    assert_eq!(received("parent"), b"hi\rab\rreview\r2\x033yes\r\x03next\rlater\rlast\r");

    let mut conv = thread.head.conv;
    conv.id = "dormant".into();
    conv.file = repo.join("dormant.jsonl");
    fs::copy(file, &conv.file).unwrap();
    let mut app = TestAppContext::single();
    app.set_global(Theme::light());
    let (doc, cx) = app.add_window_view(|_, cx| ThreadView::new(conv.clone(), cx));
    tick(cx);
    cx.simulate_keystrokes("g o");
    assert!(!repo.join("dormant").exists());
    assert_eq!(mux::all_panes().len(), 1);
    cx.simulate_keystrokes("enter");
    doc.read_with(cx, |v, _| assert!(v.compose.notice.as_ref().unwrap().0.contains("Taking it up")));
    expect("dormant", b"go\r");
    assert_eq!(Path::new(&fs::read_to_string(repo.join("cli")).unwrap()), home.join("bin/mallee"));

    // Without a transcript nothing retires sent words: only the latest stays above the editor.
    let dormant = doc.read_with(cx, |v, _| v.compose.pane.clone()).unwrap();
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (doc, cx) = app.add_window_view(|_, cx| {
        let mut v = ThreadView::new(Conversation::default(), cx);
        let row = Thread {
            head: ConversationHead { agent: dormant.agent.clone(), pane: dormant.id.clone(), ..Default::default() },
            pane: Some(dormant.clone()),
            state: State::Idle,
            project: None,
            remote: None,
            subs: vec![],
            day: crate::catalog::Day::Today,
            started: 0,
        };
        v.bind(&row, cx);
        v
    });
    tick(cx);
    cx.simulate_keystrokes("o n e enter");
    expect("dormant", b"go\rone\r");
    tick(cx);
    cx.simulate_keystrokes("t w o enter");
    expect("dormant", b"go\rone\rtwo\r");
    tick(cx);
    doc.read_with(cx, |v, _| {
        assert!(v.compose.pending.is_empty() && !v.compose.unfinished());
        assert_eq!(v.compose.said, ["two"]);
        assert_eq!(v.unread_says(), format!("May not have been read by {}", v.compose.head.agent));
    });

    // Keep the checkout for grouping, but resume in the original conversation directory.
    let subdir = repo.join("feature");
    fs::create_dir(&subdir).unwrap();
    let mut nested = conv.clone();
    nested.id = "nested".into();
    nested.cwd = subdir.to_string_lossy().into_owned();
    nested.file = subdir.join("nested.jsonl");
    fs::copy(&conv.file, &nested.file).unwrap();
    let mut head = session::head(nested, &[]);
    head.cwd = repo.to_string_lossy().into_owned();
    delivery::deliver(&head, &mut None, &mut None, Action::Say("local".into()), &Default::default()).unwrap();
    expect("feature/nested", b"local\r");
    assert!(!repo.join("nested").exists());

    // A startup question gets no text. Answering it leaves the draft for an explicit retry.
    conv.id = "guard".into();
    let mut app = TestAppContext::single();
    app.set_global(Theme::light());
    let (doc, cx) = app.add_window_view(|_, cx| ThreadView::new(conv, cx));
    tick(cx);
    cx.simulate_keystrokes("r u n enter");
    tick(cx);
    assert!(received("guard").is_empty());
    doc.read_with(cx, |v, _| {
        assert!(v.compose.asking());
        assert_eq!(v.compose.draft.buf.text, "run");
    });
    cx.simulate_keystrokes("tab");
    seen(cx);
    cx.simulate_keystrokes("2");
    click(cx, "send-answer");
    expect("guard", b"2");
    tick(cx);
    cx.simulate_keystrokes("enter");
    expect("guard", b"2run\r");

    // The agent replaces the chat field with a question as soon as it sees the paste.
    let error = mux::say(&parent.id, "claude", "yes!").unwrap_err();
    assert!(error.contains("already be in Terminal"), "{error}");
    let paste_only = b"hi\rab\rreview\r2\x033yes\r\x03next\rlater\rlast\ryes!";
    assert_eq!(received("parent"), paste_only);

    // A new request can reuse every word and even highlight the requested option.
    show(parent, "asks");
    let displayed = mallee::sub::observe(parent).1.unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            expect("parent", &[paste_only.as_slice(), b"2"].concat());
            mux::tag(&parent.id, "permission", "replacement");
            // the next request, in the same words, its mark on the choice
            let path = repo.join(&parent.name).with_extension("screen");
            fs::write(path.with_extension("tmp"), "2").unwrap();
            fs::rename(path.with_extension("tmp"), &path).unwrap();
        });
        let reply = mallee::asks::Reply::Choices(vec![2]);
        assert_eq!(mallee::asks::reply(&parent.id, &parent.agent, &displayed.asks, &reply), Ok(()));
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(received("parent"), [paste_only.as_slice(), b"2"].concat());
}

// A fresh process, as above. States are set by the tag mallee's hooks set, and by hand where a poll would race.
#[test]
fn a_message_to_an_ended_thread_whose_folder_is_gone_stays_in_the_composer() {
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
    let file = repo.join("ended.jsonl");
    fs::write(&file, r#"{"type":"user","message":{"role":"user","content":"Start"}}"#).unwrap();
    let gone = repo.join("gone").to_string_lossy().into_owned();
    let conv = Conversation { id: "ended".into(), agent: "claude", file, cwd: gone.clone(), ..Default::default() };
    let thread = Thread {
        head: session::head(conv.clone(), &[]),
        pane: None,
        state: State::Idle,
        project: None,
        remote: None,
        subs: vec![],
        day: crate::catalog::Day::Today,
        started: 0,
    };
    let before = mux::all_panes().len();
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (doc, cx) = app.add_window_view(|_, cx| {
        let mut v = ThreadView::new(conv, cx);
        v.bind(&thread, cx);
        v
    });
    tick(cx);
    let sent = doc.update(cx, |v, cx| {
        v.compose.draft.buf.text = "keep me".into();
        v.submit(cx);
        v.compose.sending
    });
    assert!(sent);
    for _ in 0..100 {
        tick(cx);
        if doc.read_with(cx, |v, _| !v.compose.sending) {
            break;
        }
    }
    doc.read_with(cx, |v, _| {
        assert_eq!(v.compose.draft.buf.text, "keep me");
        assert!(v.compose.pending.is_empty() && v.compose.pane.is_none());
        assert!(v.compose.notice.as_ref().is_some_and(|w| w.0.contains(&gone)));
    });
    assert_eq!(mux::all_panes().len(), before);
}

#[test]
fn the_queue_is_never_lost_sent_twice_or_stalled() {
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
    let panes = mux::all_panes();
    let parent = Arc::new(panes.iter().find(|p| p.conversation() == "parent").unwrap().clone());
    let child = panes.iter().find(|p| p.parent == parent.id).unwrap();
    let state = |s: &str| mux::tag(&parent.id, "state", s);
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let thread = Thread {
        head: ConversationHead {
            agent: "claude".into(),
            pane: parent.id.clone(),
            id: "parent".into(),
            cwd: repo.to_string_lossy().into(),
            ..Default::default()
        },
        pane: Some(parent.clone()),
        state: State::Idle,
        project: None,
        remote: None,
        subs: vec![],
        day: crate::catalog::Day::Today,
        started: 0,
    };
    let (doc, cx) = app.add_window_view(|_, cx| {
        let mut v = ThreadView::new(Conversation::default(), cx);
        v.bind(&thread, cx);
        v
    });
    // Before its transcript, @ reads the folder its pane is in.
    doc.read_with(cx, |v, _| assert_eq!(v.checkout(), repo));
    let queue = |cx: &mut VisualTestContext, words: &[&str]| {
        doc.update(cx, |v, _| v.compose.queue.extend(words.iter().map(|w| w.to_string())))
    };
    let left = |cx: &mut VisualTestContext| doc.read_with(cx, |v, _| v.compose.queue.clone());
    let ticks = |cx: &mut VisualTestContext, n| (0..n).for_each(|_| tick(cx));
    let expect = |bytes: &[u8]| {
        let got = written(&repo.join("parent"), |got| got == bytes);
        assert_eq!(String::from_utf8_lossy(&got), String::from_utf8_lossy(bytes));
    };

    // The turn ends while a steering message is on its way, and each turn is too short to be seen.
    state("busy");
    tick(cx);
    queue(cx, &["one", "two"]);
    doc.update(cx, |v, cx| {
        v.compose.draft.replace(None, "steer");
        v.submit(cx);
        assert!(v.compose.sending);
        v.refresh_live(Live { state: State::Done, open: None }, cx);
    });
    state("done");
    tick(cx);
    assert_eq!(left(cx), ["one", "two"], "the steering message has its turn first");
    ticks(cx, 12);
    assert_eq!(left(cx), ["two"]);
    ticks(cx, 12);
    expect(b"steer\rone\rtwo\r");
    assert!(left(cx).is_empty());

    // A sub's question outlives the agent's own turn: the queue shows, and goes once it closes.
    ticks(cx, 12);
    queue(cx, &["three"]);
    let open = Open {
        pane: Arc::new(child.clone()),
        question: mallee::sub::Question {
            asks: mallee::types::Asks { text: "Which suite?".into(), ..Default::default() },
            request: None,
            custom: false,
        },
    };
    doc.update(cx, |v, cx| v.refresh_live(Live { state: State::Done, open: Some(open) }, cx));
    cx.run_until_parked();
    assert_eq!(left(cx), ["three"]);
    assert!(cx.debug_bounds("queued-0").is_some());
    // Waiting on something only its terminal shows.
    doc.update(cx, |v, cx| v.refresh_live(Live { state: State::Waiting, open: None }, cx));
    cx.run_until_parked();
    assert_eq!(left(cx), ["three"]);
    assert!(cx.debug_bounds("queued-0").is_some());
    doc.update(cx, |v, cx| v.refresh_live(Live { state: State::Done, open: None }, cx));
    cx.run_until_parked();
    expect(b"steer\rone\rtwo\rthree\r");

    // Stopped by hand, it waits for the next turn.
    state("busy");
    tick(cx);
    queue(cx, &["four"]);
    doc.update(cx, |v, cx| v.stop(cx));
    cx.run_until_parked();
    state("done");
    ticks(cx, 24);
    assert_eq!(left(cx), ["four"]);
    expect(b"steer\rone\rtwo\rthree\r\x03");
    state("busy");
    tick(cx);
    state("done");
    tick(cx);
    expect(b"steer\rone\rtwo\rthree\r\x03four\r");

    // A send that fails gives its words back beside what is being written, and the rest does not pass it.
    ticks(cx, 12);
    queue(cx, &["five", "six"]);
    let pr = mallee::compose::Attachment::Pr { number: 68, title: "Release".into() };
    state("asks");
    doc.update(cx, |v, cx| {
        v.compose.draft.replace(None, "mine");
        v.compose.draft.buf.attached.push(pr.clone());
        v.refresh_live(Live { state: State::Idle, open: None }, cx);
    });
    cx.run_until_parked();
    state("done");
    ticks(cx, 24);
    doc.read_with(cx, |v, _| {
        assert_eq!(v.compose.draft.buf.text, "five\nmine");
        assert_eq!(v.compose.draft.buf.attached, [pr]);
        assert_eq!(v.compose.queue, ["six"]);
    });

    // Nothing goes to an agent that ended.
    state("busy");
    tick(cx);
    mux::close(&parent.id);
    ticks(cx, 12);
    doc.read_with(cx, |v, _| {
        assert_eq!(v.compose.state, State::Failed);
        assert_eq!(v.compose.queue, ["six"]);
        assert_eq!(v.compose.draft.buf.text, "five\nmine");
    });
}

// A fresh process, as above. The plan is put in the view by hand: its file and panel have their own tests.
#[test]
fn a_plan_comment_queues_stops_and_fails_with_its_line() {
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
    let parent = Arc::new(mux::all_panes().into_iter().find(|p| p.conversation() == "parent").unwrap());
    let thread = Thread {
        head: session::head(Conversation { id: "parent".into(), agent: "claude", ..Default::default() }, &[(*parent).clone()]),
        pane: Some(parent.clone()),
        state: State::Idle,
        project: None,
        remote: None,
        subs: vec![],
        day: crate::catalog::Day::Today,
        started: 0,
    };
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (doc, cx) = app.add_window_view(|_, cx| {
        let mut v = ThreadView::new(Conversation::default(), cx);
        v.bind(&thread, cx);
        v
    });
    cx.simulate_resize(size(gpui::px(1440.), gpui::px(900.)));
    tick(cx);
    doc.update(cx, |v, cx| {
        let text = "# Save plan\n\n- Keep the lock brief\n".into();
        let of = mallee::plan::Plan {
            agent: "claude".into(),
            from: mallee::plan::From::File("/p/plan-for-review.md".into()),
            version: 1,
            started: false,
            log: Default::default(),
        };
        v.plan.set(Some(crate::plan::Plan { of, text }));
        cx.notify();
    });
    cx.run_until_parked();
    let state = |s: &str| mux::tag(&parent.id, "state", s);
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..200 {
            cx.run_until_parked();
            if doc.read_with(cx, |v, _| !v.compose.sending) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("still sending");
    };
    let turn = |cx: &mut VisualTestContext| {
        for s in ["busy", "done"] {
            state(s);
            tick(cx);
        }
        settle(cx);
    };
    let queue = |cx: &mut VisualTestContext, words: &str| {
        state("busy");
        tick(cx);
        click(cx, "plan-line-2");
        cx.simulate_input(words);
        cx.simulate_keystrokes("alt-enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("plan-comment-bar").is_none() && cx.debug_bounds("queued-0").is_some());
    };
    let on = |cx: &mut VisualTestContext| {
        doc.read_with(cx, |v, _| (v.compose.draft.buf.text.clone(), v.plan.picked_line().map(str::to_owned)))
    };
    let clear = |cx: &mut VisualTestContext| {
        doc.update(cx, |v, _| {
            v.compose.draft = Input::default();
            v.plan.picked = None;
        })
    };

    // Queued as a comment, with what is attached.
    let pr = mallee::compose::Attachment::Pr { number: 68, title: "Release".into() };
    doc.update(cx, |v, _| v.compose.draft.buf.attached.push(pr));
    queue(cx, "Queued?");
    doc.read_with(cx, |v, _| {
        assert!(v.compose.draft.buf.text.is_empty() && v.compose.draft.buf.attached.is_empty());
        let Some(mallee::plan::Said::Comment { line, words }) = mallee::plan::said(&v.compose.queue[0]) else {
            panic!("queued as a plain message: {:?}", v.compose.queue)
        };
        assert_eq!(line, "Keep the lock brief");
        assert!(words.starts_with("Queued?\n\nAttached pull request #68"), "{words}");
    });
    // Stopping holds it as it is; the next turn's end sends it.
    doc.update(cx, |v, cx| v.stop(cx));
    settle(cx);
    state("done");
    (0..12).for_each(|_| tick(cx));
    doc.read_with(cx, |v, _| assert_eq!(v.compose.queue.len(), 1));
    turn(cx);
    let got = written(&repo.join("parent"), |got| got.ends_with(b"unless they say to.\r"));
    // The terminal hands line breaks over as returns.
    let got = String::from_utf8_lossy(&got).replace('\r', "\n");
    assert!(got.contains("On the plan: Queued?\n\nAttached pull request #68"), "got: {got}");
    assert!(got.contains("quoted as data: \"Keep the lock brief\""), "got: {got}");

    // One that fails comes back on its line.
    queue(cx, "Later?");
    let control = repo.join("parent.screen");
    // Whole at once: the agent ends if it reads the file while it is still empty.
    fs::write(repo.join("parent.tmp"), "4").unwrap();
    fs::rename(repo.join("parent.tmp"), &control).unwrap();
    while control.exists() {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(50));
    turn(cx);
    assert_eq!(on(cx), ("Later?".into(), Some("Keep the lock brief".into())));

    // Beside a draft on another line, its words name its own.
    clear(cx);
    queue(cx, "Later?");
    click(cx, "plan-line-0");
    cx.simulate_input("mine");
    turn(cx);
    assert_eq!(on(cx), ("On “Keep the lock brief”: Later?\nmine".into(), Some("Save plan".into())));

    // A plain message that fails never becomes a comment on a line only picked.
    clear(cx);
    state("busy");
    tick(cx);
    doc.update(cx, |v, _| v.compose.queue.push("plain".into()));
    click(cx, "plan-line-0");
    turn(cx);
    assert_eq!(on(cx), ("plain".into(), None));
}

fn check_draft_owner(thread: &Thread, parent: &Pane, child: &Pane) {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let row = |p: &Pane| Thread {
        head: ConversationHead { agent: p.agent.clone(), pane: p.id.clone(), id: p.conversation().into(), ..Default::default() },
        pane: Some(Arc::new(p.clone())),
        state: State::Idle,
        project: None,
        remote: None,
        subs: vec![],
        day: crate::catalog::Day::Today,
        started: 0,
    };
    let mut koala = row(parent);
    koala.subs.push(row(child));
    let key = koala.key();
    let other = koala.subs[0].key();
    let (shell, cx) = app.add_window_view(|_, cx| {
        let mut s = crate::Shell {
            data: Some(crate::Catalog { projects: vec![], koala, unread: Default::default() }),
            hidden: true,
            ..Default::default()
        };
        s.select(key.clone(), cx);
        s
    });
    tick(cx);
    cx.simulate_input("for original");
    let draft = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.document.as_ref().unwrap().read(cx).compose.draft.buf.text.clone())
    };
    shell.update(cx, |s, cx| s.select(other.clone(), cx));
    tick(cx);
    assert_eq!(draft(cx), "");
    shell.update(cx, |s, cx| s.select(key.clone(), cx));
    tick(cx);
    assert_eq!(draft(cx), "for original");

    let replace = |id: &str, cx: &mut VisualTestContext| {
        mux::tag(&parent.id, "session", id);
        let p = mux::all_panes().into_iter().find(|p| p.id == parent.id).unwrap();
        shell.update(cx, |s, cx| {
            s.data.as_mut().unwrap().koala = row(&p);
            s.open_selected(cx);
        });
        tick(cx);
    };
    replace("replacement", cx);
    cx.simulate_keystrokes("enter");
    assert!(shell.read_with(cx, |s, cx| s.document.as_ref().unwrap().read(cx).compose.replaced));
    shell.update(cx, |s, cx| s.select(key.clone(), cx));
    tick(cx);
    assert_eq!(draft(cx), "");
    replace("parent", cx);
    shell.update(cx, |s, cx| s.select(key, cx));
    tick(cx);
    assert_eq!(draft(cx), "for original");
    shell.update(cx, |s, cx| {
        s.data.as_mut().unwrap().koala.head.conv = thread.head.conv.clone();
        s.open_selected(cx);
    });
    tick(cx);
    assert_eq!(draft(cx), "for original");
    assert!(shell.read_with(cx, |s, cx| s.document.as_ref().unwrap().read(cx).follows(&thread.head.conv)));

    // A failed send completes after navigation. Restore only to the original editor.
    mux::tag(&parent.id, "state", "asks");
    let original = shell.update(cx, |s, cx| {
        let original = s.thread().unwrap().key();
        s.document.as_ref().unwrap().update(cx, |v, cx| v.submit(cx));
        s.data.as_mut().unwrap().koala.subs.push(row(child));
        s.select(other, cx);
        original
    });
    tick(cx);
    assert_eq!(draft(cx), "");
    mux::untag(&parent.id, "state");
    shell.update(cx, |s, cx| s.select(original, cx));
    tick(cx);
    assert_eq!(draft(cx), "for original");

    // With a queue it watches its agent from behind another thread, to send as the turn ends.
    let hidden = shell.read_with(cx, |s, _| s.document.clone().unwrap());
    hidden.update(cx, |v, _| v.compose.queue.push("later".into()));
    let other = shell.read_with(cx, |s, _| s.data.as_ref().unwrap().koala.subs[0].key());
    shell.update(cx, |s, cx| s.select(other, cx));
    mux::tag(&parent.id, "state", "asks");
    tick(cx);
    hidden.read_with(cx, |v, _| assert_eq!((v.compose.state, v.compose.queue.len()), (State::Waiting, 1)));
    hidden.update(cx, |v, _| v.compose.queue.clear());
    mux::untag(&parent.id, "state");
}

#[test]
fn the_composer_hides_only_the_question_it_shows() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (doc, cx) = app.add_window_view(|_, cx| ThreadView::new(Conversation::default(), cx));
    let open = |pane: Pane| Open {
        pane: Arc::new(pane),
        question: mallee::sub::Question {
            asks: mallee::types::Asks { text: "Which suite?".into(), ..Default::default() },
            request: None,
            custom: false,
        },
    };
    let sub = Pane { id: "%5".into(), parent: "%1".into(), name: "relay-tests".into(), ..Default::default() };
    doc.update(cx, |v, _| {
        v.compose.open = Some(open(sub));
        let c = &v.compose;
        assert!(c.shows_question(Some("relay-tests"), "Which suite?"));
        assert!(c.shows_question(Some("s5"), "Which suite?"));
        assert!(!c.shows_question(Some("docs-tests"), "Which suite?"));
        assert!(!c.shows_question(None, "Which suite?"));
        assert!(!c.shows_question(Some("relay-tests"), "Which branch?"));
        v.compose.open = Some(open(Pane { id: "%1".into(), ..Default::default() }));
        assert!(v.compose.shows_question(None, "Which suite?"));
        assert!(!v.compose.shows_question(Some("relay-tests"), "Which suite?"));
    });
}

#[test]
fn editing_a_long_draft_keeps_the_caret_in_view() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (doc, cx) = app.add_window_view(|_, cx| ThreadView::new(Conversation::default(), cx));
    cx.simulate_resize(size(px(1200.), px(826.)));
    tick(cx);
    let lines = (1..=80).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    cx.simulate_input(&lines);
    tick(cx);
    let top = |cx: &mut VisualTestContext| doc.read_with(cx, |v, _| v.list.logical_scroll_top());
    assert!(top(cx).offset_in_item > px(1000.));
    cx.simulate_keystrokes("secondary-a left");
    tick(cx);
    assert!(top(cx).offset_in_item < px(40.), "{:?}", top(cx));
    cx.simulate_input("x");
    tick(cx);
    assert!(top(cx).offset_in_item < px(40.), "{:?}", top(cx));
    doc.read_with(cx, |v, _| assert!(v.compose.draft.buf.text.starts_with("xline 1\n")));
}

#[test]
fn elapsed_time_reads_like_the_frames() {
    let now = mallee::now();
    assert_eq!(crate::thread::elapsed(Some(now - 20)), None);
    assert_eq!(crate::thread::elapsed(Some(now - 6 * 60)).as_deref(), Some("6 min"));
    assert_eq!(crate::thread::elapsed(Some(now - 2 * 3600)).as_deref(), Some("2h"));
    assert_eq!(crate::thread::elapsed(None), None);
}

#[test]
fn a_comment_at_the_agents_own_approval_is_never_another_answer_and_is_not_lost() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (doc, cx) = app.add_window_view(|_, cx| ThreadView::new(Conversation::default(), cx));
    let approval = || Open {
        pane: Arc::new(Pane { id: "%1".into(), agent: "claude".into(), ..Default::default() }),
        question: mallee::sub::Question {
            asks: mallee::types::Asks {
                prompt: Some("seen".into()),
                text: "Would you like to proceed?".into(),
                options: ["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"].map(String::from).into(),
                ..Default::default()
            },
            request: None,
            custom: false,
        },
    };
    let plan = |version: u64| crate::plan::Plan {
        of: mallee::plan::Plan {
            agent: "claude".into(),
            from: mallee::plan::From::File("/a/plan.md".into()),
            version,
            started: false,
            log: Default::default(),
        },
        text: "# One\n- Step".into(),
    };
    doc.update(cx, |v, cx| {
        v.compose.head.agent = "claude".into();
        v.compose.open = Some(approval());
        v.plan.set(Some(plan(1)));
        v.plan.toggle_line(1, "Step".into());
        v.compose.comment_on_plan(true);
        v.compose.words.replace(None, "why?");
        // the plan changed while it was written: the words stay, and are no answer
        v.plan.set(Some(plan(2)));
        v.submit(cx);
        assert!(!v.compose.sending);
        assert!(v.compose.notice.as_ref().is_some_and(|(n, _)| n.contains("Pick its line again")));
        assert_eq!(v.compose.words.buf.text, "why?");
        // closed: nothing to send until an option is chosen
        v.plan.close();
        v.compose.comment_on_plan(false);
        v.submit(cx);
        assert!(!v.compose.sending && v.compose.words.buf.text == "why?");
        // the question goes away: the comment moves to the message box, before what is there
        v.compose.comment_on_plan(true);
        v.compose.draft.replace(None, "later");
        v.refresh_live(Live { state: State::Idle, open: None }, cx);
        assert_eq!(v.compose.draft.buf.text, "why?\nlater");
        // Start on its way is this plan's alone, whatever thread or version comes next
        v.plan.starting = Some(plan(2).key());
        assert!(v.plan.is_starting());
        v.plan.set(Some(plan(3)));
        assert!(!v.plan.is_starting());
    });
}

/// As the Inbox's test of it: codex asks for one command after another in the same words, under one hook.
#[test]
fn a_thread_answers_only_the_command_it_showed() {
    use crate::inbox::tests::show;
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
    let pane = Arc::new(mux::all_panes().into_iter().find(|p| p.id == id).unwrap());
    let thread = Thread {
        head: ConversationHead {
            agent: "codex".into(),
            pane: id.clone(),
            id: "parent".into(),
            cwd: repo.to_string_lossy().into(),
            ..Default::default()
        },
        pane: Some(pane.clone()),
        state: State::Idle,
        project: None,
        remote: None,
        subs: vec![],
        day: crate::catalog::Day::Today,
        started: 0,
    };
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (doc, cx) = app.add_window_view(|_, cx| {
        let mut v = ThreadView::new(Conversation::default(), cx);
        v.bind(&thread, cx);
        v
    });
    cx.simulate_resize(size(px(1000.), px(800.)));
    let received = || fs::read(repo.join("parent")).unwrap();
    let asks = |cx: &mut VisualTestContext, command: &str| {
        for _ in 0..100 {
            tick(cx);
            if doc.read_with(cx, |v, _| v.compose.open.as_ref().is_some_and(|o| o.question.asks.text.ends_with(command))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never asks: {command}");
    };
    let picked = |cx: &mut VisualTestContext| doc.read_with(cx, |v, _| v.compose.stage.pick);
    let told = |cx: &mut VisualTestContext, why: &str| {
        for _ in 0..300 {
            cx.run_until_parked();
            if doc.read_with(cx, |v, _| !v.compose.sending && v.compose.notice.as_ref().is_some_and(|(note, _)| note.contains(why))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never said: {why}");
    };

    // The command is in view, above what approves it.
    show(repo, &pane, "ls");
    asks(cx, "$ ls build");
    let (command, yes) = (cx.debug_bounds("asks-text").unwrap(), cx.debug_bounds("answer-1").unwrap());
    assert!(command.top() >= px(0.) && command.bottom() <= yes.top() && yes.bottom() <= px(800.));

    // A message that is a number, queued or on its way as the command came, is never the answer to it.
    let head = &thread.head;
    let said = delivery::deliver(head, &mut Some(pane.clone()), &mut None, Action::Say("1".into()), &Default::default()).unwrap_err();
    assert!(said.contains("waiting for an answer") && received().is_empty(), "{said}");
    // It comes back to the message box, which the question has the place of, and shows there that it is kept.
    assert!(cx.debug_bounds("kept-words").is_none());
    doc.update(cx, |v, cx| {
        v.compose.keep_words("1".into());
        v.update_tail(false, cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("kept-words").is_some());
    doc.update(cx, |v, cx| {
        assert_eq!(v.compose.draft.buf.text, "1");
        v.compose.draft = Input::default();
        v.update_tail(false, cx);
    });
    cx.run_until_parked();

    // Another command comes with the first one's choice staged, before the page has looked.
    seen(cx);
    click(cx, "answer-1");
    assert_eq!(picked(cx), Some(1));
    show(repo, &pane, "rm");
    click(cx, "send-answer");
    told(cx, "changed or closed");
    assert!(received().is_empty());
    // Refused, it is chosen again before another Enter counts.
    assert_eq!(picked(cx), None);
    // Seen, the choice is gone with its question, and keys meant for the first choose and send nothing.
    asks(cx, "$ rm -rf build");
    assert_eq!(picked(cx), None);
    cx.simulate_keystrokes("1 enter");
    assert_eq!(picked(cx), None);
    assert!(received().is_empty());

    // Answered, the next box is there at once: it gets neither the first one's Enter nor its choice.
    show(repo, &pane, "ls");
    asks(cx, "$ ls build");
    seen(cx);
    click(cx, "answer-1");
    click(cx, "send-answer");
    asks(cx, "$ rm -rf build");
    assert_eq!(picked(cx), None);
    cx.simulate_keystrokes("1 enter");
    assert_eq!(picked(cx), None);
    told(cx, "Nothing was sent");
    assert_eq!(received(), b"1");

    // One whose heading is off the screen offers no answer and says where it is given; its turn can still be stopped.
    show(repo, &pane, "cut");
    for _ in 0..100 {
        tick(cx);
        if doc.read_with(cx, |v, _| v.compose.open.as_ref().is_some_and(|o| !o.question.asks.text.contains("rm -rf"))) {
            break;
        }
    }
    seen(cx);
    assert!(cx.debug_bounds("refused").is_some());
    assert!(cx.debug_bounds("answer-1").is_none() && cx.debug_bounds("send-answer").is_none());
    // Its no can go from here.
    assert!(cx.debug_bounds("refuse-asking").is_some());
    cx.simulate_keystrokes("1 enter");
    doc.update_in(cx, |v, window, cx| {
        v.stage(1, window, cx);
        assert_eq!(v.compose.stage.pick, None);
        v.submit(cx);
        assert!(!v.compose.sending);
    });
    told(cx, "choose Answer in Terminal");
    click(cx, "copy-command");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert!(copied.starts_with("cd '") && copied.ends_with("' && mallee"), "{copied}");
    assert_eq!(received(), b"1");
    // Drawn before the click: the queued row moves the button down.
    doc.update(cx, |v, cx| {
        v.compose.queue.push("later".into());
        v.update_tail(false, cx);
    });
    cx.run_until_parked();
    // The stop waits for the agent on the test's own thread, so the agent goes on from another.
    let agent = std::thread::spawn({
        let (repo, id) = (repo.to_path_buf(), id.clone());
        move || {
            let draws = |n: &str| {
                let screen = repo.join("parent.screen");
                fs::write(screen.with_extension("tmp"), n).unwrap();
                fs::rename(screen.with_extension("tmp"), &screen).unwrap();
            };
            assert_eq!(written(&repo.join("parent"), |b| b.len() > 1), b"1\x1b");
            // While it winds down it isn't stopped.
            mux::tag(&id, "state", "busy");
            std::thread::sleep(Duration::from_millis(500));
            // Nor while something on its screen moves, whatever that is.
            draws("10");
            std::thread::sleep(Duration::from_millis(2500));
            assert_eq!(mux::tagged(&id, "state"), "busy");
            draws("0");
            Instant::now()
        }
    });
    click(cx, "stop-asking");
    let rests = agent.join().unwrap();
    assert!(rests.elapsed() > Duration::from_millis(1500), "stopped before it rested");
    // At rest, though its hook never says so, it is: the queue waits for the person, who can write again.
    for _ in 0..500 {
        tick(cx);
        if doc.read_with(cx, |v, _| !v.compose.sending && !v.compose.asking() && v.compose.state == State::Done) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    tick(cx);
    assert_eq!(mux::tagged(&id, "state"), "done");
    doc.read_with(cx, |v, _| {
        assert!(!v.compose.sending && v.compose.state == State::Done);
        assert!(v.compose.queue == ["later"] && v.compose.held().is_some());
    });
    assert_eq!(received(), b"1\x1b");
}

/// Markdown would leave out the backticks of a command and where a link goes.
#[test]
fn a_command_to_approve_is_shown_as_it_is() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (doc, cx) = app.add_window_view(|_, cx| ThreadView::new(Conversation::default(), cx));
    let mut height = |text: &str| {
        let asks = mallee::types::Asks { text: text.into(), options: vec!["Yes".into(), "No".into()], ..Default::default() };
        let open = Open { pane: Arc::default(), question: mallee::sub::Question { asks, request: None, custom: false } };
        doc.update(cx, |v, cx| v.refresh_live(Live { state: State::Waiting, open: Some(open) }, cx));
        cx.run_until_parked();
        cx.debug_bounds("asks-text").unwrap().size.height
    };
    let line = height("$ echo done");
    assert_eq!(height("$ echo [done](\nrm -rf build\n)"), line * 3.);
    assert_eq!(height("Allow it? Ran echo\nrm -rf ~"), line * 2.);
}

/// A command taller than the page is read from its top before it takes an answer, by a click or a key.
#[test]
fn a_thread_answers_once_all_of_the_question_was_on_the_screen() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (doc, cx) = app.add_window_view(|_, cx| ThreadView::new(Conversation::default(), cx));
    cx.simulate_resize(size(px(1000.), px(600.)));
    cx.update(|window, _| window.activate_window());
    let ask = |cx: &mut VisualTestContext, text: String| {
        let asks = mallee::types::Asks { text, options: vec!["Yes".into(), "No".into()], prompt: Some("a".into()), ..Default::default() };
        let open = Open { pane: Arc::default(), question: mallee::sub::Question { asks, request: None, custom: false } };
        doc.update(cx, |v, cx| v.refresh_live(Live { state: State::Waiting, open: Some(open) }, cx));
        cx.run_until_parked();
    };
    let picked = |cx: &mut VisualTestContext| doc.read_with(cx, |v, _| v.compose.stage.pick);
    let said = |cx: &mut VisualTestContext| doc.read_with(cx, |v, _| v.compose.notice.as_ref().map(|(why, _)| why.clone()).unwrap_or_default());

    ask(cx, "$ ls build".into());
    click(cx, "answer-1");
    assert_eq!(picked(cx), None);
    assert!(said(cx).contains("is new"), "{}", said(cx));
    seen(cx);
    click(cx, "answer-1");
    assert_eq!(picked(cx), Some(1));

    let lines = (0..80).map(|n| format!("echo {n}")).collect::<Vec<_>>().join("\n");
    ask(cx, format!("Run this?\n{lines}"));
    seen(cx);
    assert_eq!(picked(cx), None);
    click(cx, "answer-1");
    assert_eq!(picked(cx), None);
    assert!(said(cx).contains("whole question"), "{}", said(cx));
    let page = doc.read_with(cx, |v, _| v.list.viewport_bounds());
    assert!(cx.debug_bounds("thread-notice").unwrap().bottom() <= page.top(), "the notice hides nothing of it");
    let choose = |cx: &mut VisualTestContext| doc.update_in(cx, |v, window, cx| v.stage(1, window, cx));
    for _ in 0..20 {
        seen(cx);
        choose(cx);
        if picked(cx).is_some() {
            break;
        }
    }
    assert_eq!(picked(cx), Some(1));
    // Something was over it: it is read again first.
    doc.update(cx, |v, cx| {
        v.compose.read_again();
        v.submit(cx);
        assert!(!v.compose.sending);
    });
}

/// X11 without a window manager never says that the window is in front. The key that was on its way as the question
/// was drawn answers nothing and doesn't count as a sign either; the next one starts the reading.
#[test]
fn a_window_never_said_to_be_in_front_answers_by_keys_and_none_sent_before_the_question_was_drawn() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    app.set_global(sight::NoManager);
    let (doc, cx) = app.add_window_view(|_, cx| ThreadView::new(Conversation::default(), cx));
    cx.simulate_resize(size(px(1000.), px(600.)));
    doc.update_in(cx, |v, window, cx| window.focus(&v.compose.focus, cx));
    cx.run_until_parked();
    let picked = |cx: &mut VisualTestContext| doc.read_with(cx, |v, _| v.compose.stage.pick);
    let said = |cx: &mut VisualTestContext| doc.read_with(cx, |v, _| v.compose.notice.as_ref().map(|(why, _)| why.clone()).unwrap_or_default());
    let wait = |cx: &mut VisualTestContext, ms: u64| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };

    // In one go: the question comes, and the key that waited draws it and is handed on.
    cx.update(|window, cx| {
        let options = vec!["Yes".into(), "No".into()];
        let asks = mallee::types::Asks { text: "$ ls build".into(), options, prompt: Some("a".into()), ..Default::default() };
        let open = Open { pane: Arc::default(), question: mallee::sub::Question { asks, request: None, custom: false } };
        doc.update(cx, |v, cx| v.refresh_live(Live { state: State::Waiting, open: Some(open) }, cx));
        window.dispatch_keystroke(gpui::Keystroke::parse("1").unwrap(), cx);
    });
    cx.run_until_parked();
    assert!(picked(cx).is_none() && said(cx).contains("is new"), "{}", said(cx));
    wait(cx, 1000);
    cx.simulate_keystrokes("1");
    assert!(picked(cx).is_none() && said(cx).contains("behind something else"), "{}", said(cx));
    wait(cx, 200);
    cx.simulate_keystrokes("1");
    assert!(picked(cx).is_none() && said(cx).contains("is new"), "{}", said(cx));
    wait(cx, 100);
    cx.simulate_keystrokes("1");
    assert_eq!(picked(cx), Some(1));
}

/// Under ⌘K or the Inbox a question that came is not read, however long it is there.
#[test]
fn a_question_under_the_palette_or_the_inbox_is_not_read() {
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (shell, cx) = app.add_window_view(|_, cx| crate::Shell {
        document: Some(cx.new(|cx| ThreadView::new(Conversation::default(), cx))),
        hidden: true,
        ..Default::default()
    });
    cx.simulate_resize(size(px(1200.), px(800.)));
    let doc = shell.read_with(cx, |s, _| s.document.clone().unwrap());
    let read = |cx: &mut VisualTestContext| doc.read_with(cx, |v, cx| v.compose.stage.sight.read(cx).is_ok());
    for (n, toggle) in [crate::Shell::toggle_palette, crate::Shell::toggle_inbox].into_iter().enumerate() {
        shell.update_in(cx, toggle);
        let asks = mallee::types::Asks { text: format!("$ ls {n}"), options: vec!["Yes".into(), "No".into()], prompt: Some(n.to_string()), ..Default::default() };
        let open = Open { pane: Arc::default(), question: mallee::sub::Question { asks, request: None, custom: false } };
        doc.update(cx, |v, cx| v.refresh_live(Live { state: State::Waiting, open: Some(open) }, cx));
        seen(cx);
        seen(cx);
        assert!(cx.debug_bounds("answer-1").is_some() && !read(cx), "{n}: drawn, and covered");
        shell.update_in(cx, toggle);
        cx.run_until_parked();
        assert!(!read(cx), "{n}: just uncovered");
        seen(cx);
        assert!(read(cx), "{n}: read");
    }
}
