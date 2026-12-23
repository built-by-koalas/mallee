use super::*;
use crate::{Catalog, Project, State, Thread, ThreadKey, catalog::Day};
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::{agents::Model, compose::Attachment, mux, types::ConversationHead};
use std::{env, fs, path::Path, process::Command, time::Duration};

fn agent(name: &str, models: &[&str], efforts: &[&str]) -> AgentInfo {
    AgentInfo {
        name: name.into(),
        models: models.iter().map(|m| Model { id: (*m).into(), label: String::new(), ..Default::default() }).collect(),
        efforts: efforts.iter().map(|e| (*e).into()).collect(),
        installed: true,
        ..Default::default()
    }
}

fn thread(pane: &str, title: &str, cwd: &str) -> Thread {
    Thread {
        head: ConversationHead {
            pane: pane.into(),
            asked: title.into(),
            agent: "codex".into(),
            cwd: cwd.into(),
            ..Default::default()
        },
        pane: None,
        state: State::Idle,
        project: Some(0),
        remote: None,
        subs: vec![],
        day: Day::Today,
        started: 0,
    }
}

fn shell<'a>(app: &'a mut TestAppContext, root: &str) -> (Entity<Shell>, &'a mut VisualTestContext) {
    app.set_global(Theme::dark());
    app.update(|cx| {
        cx.bind_keys(crate::bindings(cfg!(target_os = "macos")));
        cx.on_action(crate::palette::open);
    });
    let catalog = Catalog {
        projects: vec![Project { root: root.into(), threads: vec![thread("%1", "Make saving atomic", root)] }],
        koala: thread("%9", "", root),
        unread: Default::default(),
    };
    let agents = vec![agent("claude", &["opus"], &["high", "max"]), agent("codex", &["gpt-6.3"], &["high"]), AgentInfo {
        installed: false,
        ..agent("grok", &[], &[])
    }];
    let (view, cx) = app.add_window_view(|_, _| Shell {
        data: Some(catalog),
        selected: Some(ThreadKey::Pane("%1".into())),
        agents: Some(Arc::new(agents)),
        // Never this machine's own, read in their place.
        agents_read: Some(gpui::Task::ready(())),
        ..Default::default()
    });
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();
    (view, cx)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")).center();
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
}

fn new(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<NewThread> {
    view.read_with(cx, |s, _| s.new_thread.clone().expect("new thread open"))
}

#[test]
fn the_palette_and_the_sidebar_open_a_new_thread_and_the_picker_sets_agent_model_and_effort() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, "/dev/null/mallee");
    // ⌘⏎ in the palette: a new thread with what was typed, in the sidebar's project.
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_input("save");
    cx.simulate_keystrokes("secondary-enter");
    let n = new(&view, cx);
    view.read_with(cx, |s, _| assert!(s.palette.is_none() && s.selected.is_none()));
    n.read_with(cx, |v, _| {
        assert_eq!(v.draft.buf.text, "save");
        assert!(!v.koala);
        assert_eq!(v.cwd, "/dev/null/mallee");
    });
    assert!(cx.debug_bounds("send-or-stop").is_none(), "the thread's status bar gives way to the picker");
    // Typing goes to the new thread's composer.
    cx.simulate_input(" it");
    n.read_with(cx, |v, _| assert_eq!(v.draft.buf.text, "save it"));
    // Agent, then model and effort from that agent's lists; another agent drops what it has not.
    click(cx, "chip-agent");
    assert!(cx.debug_bounds("option-grok").is_none(), "an agent not installed is not offered");
    click(cx, "option-claude");
    click(cx, "chip-model");
    click(cx, "option-opus");
    click(cx, "chip-effort");
    click(cx, "option-Max");
    n.read_with(cx, |v, _| assert_eq!((&*v.agent, &*v.model, &*v.effort, v.menu), ("claude", "opus", "max", None)));
    click(cx, "chip-agent");
    click(cx, "option-codex");
    n.read_with(cx, |v, _| assert_eq!((&*v.agent, &*v.model, &*v.effort), ("codex", "", "")));
    click(cx, "chip-effort");
    click(cx, "option-High");
    n.read_with(cx, |v, _| assert_eq!(v.effort, "high"));
    // Selecting a thread leaves it; the sidebar's New thread row comes back to what was written, once.
    click(cx, "Make saving atomic");
    view.read_with(cx, |s, _| assert!(s.new_thread.is_none() && s.selected.is_some()));
    click(cx, "New thread");
    let n = new(&view, cx);
    n.read_with(cx, |v, _| assert_eq!((&*v.draft.buf.text, &*v.effort), ("save it", "high")));
    cx.simulate_keystrokes("secondary-a backspace");
    click(cx, "Make saving atomic");
    click(cx, "New thread");
    let n = new(&view, cx);
    n.read_with(cx, |v, _| assert!(v.draft.buf.text.is_empty() && !v.koala));
    // Sending nothing starts nothing.
    cx.simulate_keystrokes("enter");
    n.read_with(cx, |v, _| assert!(v.starting.is_none() && v.notice.is_some()));
    // New koala, from the palette.
    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.simulate_input("new koala");
    cx.simulate_keystrokes("enter");
    new(&view, cx).read_with(cx, |v, _| assert!(v.koala && v.blank(), "the search is not a message"));
}

#[test]
fn a_model_never_follows_to_an_agent_that_does_not_list_it() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, "/dev/null/mallee");
    let agents = view.update(cx, |s, _| s.agents.take().unwrap());
    let n = cx.new(|cx| NewThread::new(false, "/dev/null/mallee", "/dev/null/mallee", "", cx));
    n.update(cx, |v, cx| {
        // The last one used is not installed here: the first that is comes with its own default.
        (v.agent, v.model) = ("grok".into(), "grok-9".into());
        v.set_agents(agents, vec![], cx);
        assert_eq!((&*v.agent, &*v.model), ("claude", ""));
        // One whose models are still being read.
        v.model = "opus".into();
        v.agents = Some(Arc::new(vec![agent("claude", &["opus"], &[]), agent("pi", &[], &[])]));
        v.pick_agent("claude".into());
        assert_eq!(v.model, "opus");
        v.pick_agent("pi".into());
        assert_eq!(v.model, "");
    });
}

#[test]
fn at_opens_a_picker_under_the_composer_and_the_attachment_rides_on_the_message() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, "/dev/null/mallee");
    click(cx, "New thread");
    let n = new(&view, cx);
    n.update(cx, |v, _| {
        v.attach.set_all(vec![
            Attachment::Note { slug: "plan/app-parity".into(), title: "App parity".into() },
            Attachment::Frame { design: "mac-simple".into(), frame: "new-agent".into() },
            Attachment::Pr { number: 68, title: "Release 0.3.0".into() },
        ])
    });
    cx.simulate_input("Match @");
    assert!(cx.debug_bounds("attach-2").is_some(), "every attachment is offered");
    cx.simulate_input("new");
    assert!(cx.debug_bounds("attach-0").is_some() && cx.debug_bounds("attach-1").is_none());
    // Narrowing goes back to the first row.
    cx.simulate_keystrokes("backspace backspace backspace down down");
    cx.simulate_input("new");
    n.read_with(cx, |v, _| assert_eq!(v.attach.picked(), 0));
    // While it still reads, enter waits: it neither attaches nor sends.
    let all = n.update(cx, |v, _| v.attach.take_all());
    cx.simulate_keystrokes("enter");
    n.update(cx, |v, _| {
        assert!(v.starting.is_none() && v.notice.is_none());
        assert_eq!(v.draft.buf.text, "Match @new");
        v.attach.set_all(all);
    });
    cx.simulate_keystrokes("enter");
    n.read_with(cx, |v, _| {
        assert_eq!(v.draft.buf.text, "Match ");
        assert_eq!(v.draft.buf.attached, [Attachment::Frame { design: "mac-simple".into(), frame: "new-agent".into() }]);
        assert!(v.starting.is_none(), "enter took the row, it did not send");
    });
    assert!(cx.debug_bounds("attach-menu").is_none());
    cx.simulate_input("@68");
    click(cx, "attach-0");
    cx.simulate_input("@plan");
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("attach-menu").is_none());
    click(cx, "unattach-0");
    n.read_with(cx, |v, _| {
        assert_eq!(v.draft.buf.attached, [Attachment::Pr { number: 68, title: "Release 0.3.0".into() }]);
        assert_eq!(v.draft.buf.clone().sent(), "Match @plan\n\nAttached pull request #68: read it with `gh pr view 68`.");
    });
}

#[test]
fn an_empty_project_and_a_koala_never_started_open_a_composer_until_there_is_a_thread() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, "/dev/null/mallee");
    view.update(cx, |s, cx| {
        let data = s.data.as_mut().unwrap();
        data.projects.push(Project { root: "/dev/null/empty".into(), threads: vec![] });
        data.koala = thread("", "koala", "");
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "koala");
    let n = new(&view, cx);
    n.read_with(cx, |v, _| assert!(v.koala && v.project == "/dev/null/mallee"));
    cx.simulate_input("hello");
    n.read_with(cx, |v, _| assert_eq!(v.draft.buf.text, "hello"));
    click(cx, "empty");
    let n = new(&view, cx);
    n.read_with(cx, |v, _| assert!(!v.koala && v.project == "/dev/null/empty" && v.blank()));
    // A later read finds a thread: written words hold the page, a blank one gives way.
    cx.simulate_input("x");
    view.update(cx, |s, cx| {
        s.data.as_mut().unwrap().projects[1].threads.push(thread("%3", "Found late", "/dev/null/empty"));
        assert!(s.follow_new_thread(cx));
    });
    cx.simulate_keystrokes("backspace");
    view.update(cx, |s, cx| {
        assert!(!s.follow_new_thread(cx));
        assert_eq!(s.thread().unwrap().title(), "Found late");
        assert!(s.new_thread.is_none());
    });
}

/// The test run again in a fresh process, where HOME, the agent search path and the mux socket are private
/// (tests/compose.py): the repository there, None out here.
fn fixture() -> Option<std::path::PathBuf> {
    if let Some(root) = env::var_os("MALLEE_DESKTOP_FIXTURE") {
        return Some(root.into());
    }
    let result = Command::new("python3")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/compose.py"))
        .arg(env::current_exe().unwrap())
        .arg(std::thread::current().name().unwrap())
        .status()
        .unwrap();
    assert!(result.success());
    None
}

#[test]
fn an_open_menu_has_the_keyboard_and_nothing_reaches_the_draft_or_is_sent() {
    let Some(repo) = fixture() else { return };
    let panes = || mux::all_panes().len();
    let before = panes();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, &repo.to_string_lossy());
    click(cx, "New thread");
    let n = new(&view, cx);
    cx.simulate_input("fix it");
    n.update(cx, |v, _| (v.agent, v.model, v.effort) = ("claude".into(), String::new(), String::new()));
    let picked = |cx: &mut VisualTestContext| n.read_with(cx, |v, _| (v.agent.clone(), v.model.clone(), v.effort.clone()));
    let quiet = |cx: &mut VisualTestContext, said: &str, after: &str| {
        n.read_with(cx, |v, _| {
            assert_eq!((&*v.draft.buf.text, v.draft.buf.at), (said, said.chars().count()), "{after}");
            assert!(v.starting.is_none() && v.notice.is_none(), "sent by {after}: {:?}", v.notice);
        });
        assert_eq!(panes(), before, "started by {after}");
    };
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("pasted".into()));
    for chip in ["chip-agent", "chip-model", "chip-effort"] {
        click(cx, chip);
        cx.simulate_input("z 1");
        quiet(cx, "fix it", "typing");
        assert!(n.read_with(cx, |v, _| !v.editable()), "a Mac's text input goes round the keys");
        for key in ["backspace", "delete", "left", "home", "shift-enter", "alt-enter", "secondary-enter", "secondary-a", "secondary-v"] {
            cx.simulate_keystrokes(key);
            quiet(cx, "fix it", &format!("{key} in {chip}"));
        }
        assert!(cx.debug_bounds("new-menu").is_some(), "{chip} stays open");
        cx.simulate_keystrokes("escape");
        assert!(cx.debug_bounds("new-menu").is_none());
    }
    // The arrows and Tab go round from the one in hand, and Enter takes the one they are on.
    let take = |cx: &mut VisualTestContext, chip, keys: &'static str| {
        click(cx, chip);
        cx.simulate_keystrokes(keys);
        cx.simulate_keystrokes("enter");
        quiet(cx, "fix it", keys);
        assert!(cx.debug_bounds("new-menu").is_none());
        picked(cx)
    };
    let is = |a: &str, m: &str, e: &str| (a.to_owned(), m.to_owned(), e.to_owned());
    assert_eq!(take(cx, "chip-effort", "down down"), is("claude", "", "max"));
    assert_eq!(take(cx, "chip-effort", "up"), is("claude", "", "high"));
    assert_eq!(take(cx, "chip-model", "up"), is("claude", "opus", "high"));
    assert_eq!(take(cx, "chip-agent", "down"), is("codex", "", "high"));
    assert_eq!(take(cx, "chip-agent", "tab"), is("claude", "", "high"));
    assert_eq!(take(cx, "chip-agent", "shift-tab"), is("codex", "", "high"));
    // One with nothing in it yet waits.
    let agents = n.update(cx, |v, _| v.agents.take());
    click(cx, "chip-agent");
    cx.simulate_keystrokes("down enter");
    quiet(cx, "fix it", "enter on no agents");
    assert!(cx.debug_bounds("new-menu").is_some());
    n.update(cx, |v, _| v.agents = agents);
    cx.simulate_keystrokes("escape");

    // @: Enter where nothing matches closes it, and Tab takes the row. Here and in a thread.
    let pr = || Attachment::Pr { number: 68, title: "Release".into() };
    n.update(cx, |v, _| v.attach.set_all(vec![pr()]));
    cx.simulate_input(" @zz");
    cx.simulate_keystrokes("enter");
    quiet(cx, "fix it @zz", "enter on no match");
    assert!(cx.debug_bounds("attach-menu").is_none());
    cx.simulate_input(" @68");
    cx.simulate_keystrokes("tab");
    quiet(cx, "fix it @zz ", "tab in @");
    n.read_with(cx, |v, _| assert_eq!(v.draft.buf.attached, [pr()]));
    let parent = Arc::new(mux::all_panes().into_iter().find(|p| p.conversation() == "parent").unwrap());
    view.update(cx, |s, cx| {
        let mut t = thread(&parent.id, "Parent", &repo.to_string_lossy());
        (t.head.agent, t.pane) = ("claude".into(), Some(parent.clone()));
        s.data.as_mut().unwrap().projects[0].threads.push(t);
        s.select(ThreadKey::Pane(parent.id.clone()), cx);
    });
    cx.run_until_parked();
    let doc = view.read_with(cx, |s, _| s.document.clone().unwrap());
    doc.update(cx, |v, _| v.compose.attach.set_all(vec![pr()]));
    for (words, key, left, took) in [("@zz", "enter", "@zz", 0), (" @zz", "alt-enter", "@zz @zz", 0), (" @68", "alt-enter", "@zz @zz ", 1)] {
        cx.simulate_input(words);
        cx.simulate_keystrokes(key);
        doc.update(cx, |v, _| {
            assert_eq!(v.compose.draft.buf.text, left, "{key}");
            assert_eq!(std::mem::take(&mut v.compose.draft.buf.attached).len(), took);
            assert!(!v.compose.sending && v.compose.queue.is_empty(), "sent by {key}");
        });
    }
    cx.simulate_input("@68");
    cx.simulate_keystrokes("tab");
    doc.read_with(cx, |v, _| assert_eq!((&*v.compose.draft.buf.text, v.compose.draft.buf.attached.len()), ("@zz @zz ", 1)));
    assert_eq!(fs::read(repo.join("parent")).unwrap(), b"");
}

/// A new thread that is listed while the Inbox or ⌘K is open opens behind it, and takes no key from it.
#[test]
fn a_thread_that_opens_behind_the_inbox_or_the_palette_gets_none_of_its_keys() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, "/dev/null/mallee");
    // One with neither a transcript nor a pane has no page to open. Drawn, still selected, before the click: a row
    // no longer selected is lower, and New thread moves up from under the mouse.
    view.update(cx, |s, cx| {
        let thread = &mut s.data.as_mut().unwrap().projects[0].threads[0];
        (thread.head.conv.id, thread.head.conv.file) = ("one".into(), "/dev/null/mallee/one.jsonl".into());
        s.selected = Some(thread.key());
        cx.notify();
    });
    cx.run_until_parked();
    for inbox in [true, false] {
        click(cx, "New thread");
        new(&view, cx).update(cx, |v, _| v.pane = Some("%1".into()));
        view.update_in(cx, |s, window, cx| if inbox { s.toggle_inbox(window, cx) } else { s.toggle_palette(window, cx) });
        cx.run_until_parked();
        view.update(cx, |s, cx| {
            assert!(!s.follow_new_thread(cx));
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("2");
        cx.run_until_parked();
        let doc = view.read_with(cx, |s, _| {
            assert_eq!((s.inbox.is_some(), s.palette.is_some()), (inbox, !inbox));
            s.document.clone().unwrap()
        });
        assert!(!cx.update(|window, cx| doc.read(cx).compose.focus.is_focused(window)));
        doc.read_with(cx, |v, _| assert!(v.compose.draft.buf.text.is_empty() && !v.compose.sending));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        // Closed, the thread that came has the keyboard, not the page it took the place of.
        assert!(cx.update(|window, cx| doc.read(cx).compose.focus.is_focused(window)));
    }
}

#[test]
fn words_typed_while_the_agent_starts_wait_in_its_threads_composer() {
    let Some(repo) = fixture() else { return };
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, &repo.to_string_lossy());
    let start = |cx: &mut VisualTestContext, agent: &str, effort: &str, words: &str, then: &[&'static str]| {
        click(cx, "New thread");
        let n = new(&view, cx);
        assert_eq!(n.read_with(cx, |v, _| v.draft.buf.text.clone()), "", "a page of its own");
        cx.simulate_input(words);
        n.update(cx, |v, _| (v.agent, v.model, v.effort) = (agent.into(), "opus".into(), effort.into()));
        // Typed at once, before anything of the start is done.
        cx.update(|window, cx| {
            for key in std::iter::once("enter").chain(then.iter().copied()) {
                window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
            }
        });
        n.read_with(cx, |v, _| assert!(v.starting.is_some() && v.pane.is_none()));
        n
    };
    let started = |cx: &mut VisualTestContext, n: &Entity<NewThread>| {
        until(cx, "the agent", |cx| n.read_with(cx, |v, _| v.pane.is_some()));
        n.read_with(cx, |v, _| v.pane.clone().unwrap())
    };
    let list = |cx: &mut VisualTestContext, pane: &str| {
        view.update(cx, |s, _| {
            let mut t = thread(pane, "", &repo.to_string_lossy());
            t.head.agent = "claude".into();
            t.pane = mux::all_panes().into_iter().find(|p| p.id == pane).map(Arc::new);
            s.data.as_mut().unwrap().projects[0].threads.push(t);
        });
    };
    let composer = |cx: &mut VisualTestContext| {
        view.read_with(cx, |s, cx| {
            let c = &s.document.as_ref().unwrap().read(cx).compose;
            assert!(!c.sending && c.queue.is_empty() && c.draft.marked.is_none());
            c.draft.buf.text.clone()
        })
    };

    // Before it is there and after, and Enter sends none of it.
    let n = start(cx, "claude", "high", "first", &["a", "l", "s", "o"]);
    let pane = started(cx, &n);
    cx.simulate_input(" this");
    cx.simulate_keystrokes("enter");
    n.update(cx, |v, _| v.draft.marked = Some(0..4));
    list(cx, &pane);
    view.update(cx, |s, cx| assert!(!s.follow_new_thread(cx)));
    cx.run_until_parked();
    assert_eq!(composer(cx), "also this");
    cx.simulate_input("!");
    assert_eq!(composer(cx), "also this!");

    // The page left meanwhile: they are there when its thread is opened.
    let n = start(cx, "claude", "max", "second", &["m", "o", "r", "e"]);
    view.update(cx, |s, cx| s.select(ThreadKey::Pane("%1".into()), cx));
    let pane = started(cx, &n);
    list(cx, &pane);
    view.update(cx, |s, cx| s.select(ThreadKey::Pane(pane.clone()), cx));
    cx.run_until_parked();
    assert_eq!(composer(cx), "more");
    // Or its thread was opened before the page heard that it started.
    click(cx, "New thread");
    let n = new(&view, cx);
    cx.simulate_input("early");
    view.update(cx, |s, cx| s.select(ThreadKey::Pane(pane.clone()), cx));
    n.update(cx, |v, cx| {
        v.pane = Some(pane.clone());
        cx.emit(Started);
    });
    cx.run_until_parked();
    assert_eq!(composer(cx), "early\nmore");

    // One that asks something first: the message it did not take, then these.
    let n = start(cx, "claude", "guard", "third", &["y"]);
    let pane = started(cx, &n);
    list(cx, &pane);
    view.update(cx, |s, cx| assert!(!s.follow_new_thread(cx)));
    cx.run_until_parked();
    view.read_with(cx, |s, cx| assert_eq!(s.document.as_ref().unwrap().read(cx).compose.draft.buf.text, "third\ny"));

    // Called off while it starts: its agent comes up without it, and its thread opens with it in the message box.
    let n = start(cx, "claude", "off", "not this", &["escape"]);
    n.read_with(cx, |v, _| {
        assert_eq!((v.draft.buf.text.as_str(), v.sent.is_none()), ("not this", true));
        assert_eq!(v.notice.as_deref(), Some(mallee::session::CALLED_OFF));
    });
    let pane = started(cx, &n);
    list(cx, &pane);
    view.update(cx, |s, cx| assert!(!s.follow_new_thread(cx)));
    cx.run_until_parked();
    assert_eq!(composer(cx), "not this");

    // Closed before its thread opened, or never started: both stay here.
    let n = start(cx, "claude", "low", "fourth", &["z"]);
    mux::close(&started(cx, &n));
    until(cx, "the page to say so", |cx| n.read_with(cx, |v, _| v.starting.is_none()));
    n.read_with(cx, |v, _| assert_eq!(v.draft.buf.text, "fourth\nz"));
    cx.simulate_keystrokes("secondary-a backspace");
    click(cx, "Make saving atomic");
    let n = start(cx, "nope", "high", "fifth", &["w"]);
    until(cx, "the start to fail", |cx| n.read_with(cx, |v, _| v.starting.is_none()));
    n.read_with(cx, |v, _| {
        assert_eq!(v.draft.buf.text, "fifth\nw");
        assert!(v.pane.is_none() && v.notice.is_some());
    });
    // Left meanwhile with nothing more written: the message is there to come back to.
    cx.simulate_keystrokes("secondary-a backspace");
    click(cx, "Make saving atomic");
    let n = start(cx, "nope", "high", "sixth", &[]);
    view.update(cx, |s, cx| s.select(ThreadKey::Pane("%1".into()), cx));
    until(cx, "the start to fail", |cx| n.read_with(cx, |v, _| v.starting.is_none()));
    click(cx, "New thread");
    assert!(new(&view, cx) == n);
    n.read_with(cx, |v, _| assert_eq!(v.draft.buf.text, "sixth"));
    assert_eq!(fs::read(repo.join("high")).unwrap(), b"first\r");
    assert_eq!(fs::read(repo.join("max")).unwrap(), b"second\r");
    assert_eq!(fs::read(repo.join("guard")).unwrap(), b"");
    assert_eq!(fs::read(repo.join("off")).unwrap(), b"");
}

#[test]
fn new_thread_starts_a_private_agent_with_the_picked_model_and_effort() {
    let Some(root) = fixture() else { return };
    let repo = root.as_path();
    let home = repo.parent().unwrap().join("home");
    assert_eq!(env::var_os("MALLEE_MUX_TMUX_SOCKET").unwrap(), home.join("private.sock"));
    assert!(env::var_os("TMUX").is_none() && env::var_os("TMUX_PANE").is_none());
    let before: Vec<String> = mux::all_panes().into_iter().map(|p| p.id).collect();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, &repo.to_string_lossy());
    click(cx, "New thread");
    let n = new(&view, cx);
    cx.simulate_input("fix the save");
    click(cx, "chip-agent");
    click(cx, "option-claude");
    click(cx, "chip-model");
    click(cx, "option-opus");
    click(cx, "chip-effort");
    click(cx, "option-High");
    // Nothing starts before the message is sent.
    assert_eq!(mux::all_panes().len(), before.len());
    cx.simulate_keystrokes("enter");
    // The fake agent writes what it is told to a file named by its last argument: `--effort high`.
    let said = repo.join("high");
    for _ in 0..300 {
        if fs::read(&said).is_ok_and(|b| b == b"fix the save\r") {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fs::read(&said).unwrap(), b"fix the save\r");
    let started = mux::all_panes().into_iter().find(|p| !before.contains(&p.id)).expect("a new pane");
    assert_eq!(started.agent, "claude");
    assert!(started.since.is_some(), "the sidebar lists it by this before it has a transcript");
    assert_eq!(fs::read_to_string(home.join("config/mallee/last")).unwrap(), "claude\nopus\n");
    // The page stays until the sidebar lists the new agent, then its thread is selected.
    n.read_with(cx, |v, _| assert_eq!(v.pane.as_ref(), Some(&started.id)));
    assert!(view.read_with(cx, |s, _| s.new_thread.is_some()));
    n.read_with(cx, |v, _| assert!(v.draft.buf.text.is_empty()));
    view.update(cx, |s, cx| {
        let mut t = thread(&started.id, "", &repo.to_string_lossy());
        t.head.agent = "claude".into();
        s.data.as_mut().unwrap().projects[0].threads.push(t);
        assert!(!s.follow_new_thread(cx));
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.new_thread.is_none());
        assert_eq!(s.selected, Some(ThreadKey::Pane(started.id.clone())));
    });
    mux::close(&started.id);

    // An agent that asks something first keeps its pane: its thread opens with the message unsent in it.
    let before: Vec<String> = mux::all_panes().into_iter().map(|p| p.id).collect();
    click(cx, "New thread");
    let n = new(&view, cx);
    cx.simulate_input("not yet");
    n.update(cx, |v, _| (v.agent, v.model, v.effort) = ("claude".into(), "opus".into(), "guard".into()));
    cx.simulate_keystrokes("enter");
    // Left while it starts: the page comes back with its agent, not one to start again.
    view.update(cx, |s, cx| s.select(ThreadKey::Pane("%1".into()), cx));
    for _ in 0..300 {
        if n.read_with(cx, |v, _| v.pane.is_some()) {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    let asking = mux::all_panes().into_iter().find(|p| !before.contains(&p.id)).expect("a new pane");
    click(cx, "New thread");
    assert!(new(&view, cx) == n);
    n.update(cx, |v, cx| {
        assert!(v.notice.as_ref().is_some_and(|w| w.contains("asks something first")), "{:?}", v.notice);
        v.send(cx);
    });
    assert_eq!(mux::all_panes().len(), before.len() + 1, "sending again starts no second agent");
    view.update(cx, |s, cx| {
        let mut t = thread(&asking.id, "", &repo.to_string_lossy());
        t.pane = Some(Arc::new(asking.clone()));
        s.data.as_mut().unwrap().projects[0].threads.push(t);
        assert!(!s.follow_new_thread(cx));
        let doc = s.document.as_ref().unwrap().read(cx);
        assert_eq!(doc.compose.draft.buf.text, "not yet");
    });
    assert_eq!(fs::read(repo.join("guard")).unwrap(), b"");
    mux::close(&asking.id);

    // A checkout that is gone starts nothing (tmux would take the home folder), and the words stay.
    let gone = repo.join("gone").to_string_lossy().into_owned();
    let before = mux::all_panes().len();
    click(cx, "New thread");
    let n = new(&view, cx);
    cx.simulate_input("keep me");
    n.update(cx, |v, _| (v.agent, v.cwd) = ("claude".into(), gone.clone()));
    cx.simulate_keystrokes("enter");
    for _ in 0..300 {
        if n.read_with(cx, |v, _| v.notice.is_some()) {
            break;
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    n.update(cx, |v, _| {
        assert!(v.notice.as_ref().is_some_and(|w| w.contains(&gone)), "{:?}", v.notice);
        assert_eq!(v.draft.buf.text, "keep me");
        assert!(v.pane.is_none() && v.starting.is_none());
        (v.draft, v.cwd) = (Input::default(), repo.to_string_lossy().into_owned());
    });
    assert_eq!(mux::all_panes().len(), before);

    // One that closes before the sidebar lists it gives the words back, to send again.
    click(cx, "New thread");
    let n = new(&view, cx);
    cx.simulate_input("lost?");
    n.update(cx, |v, _| (v.agent, v.model, v.effort) = ("claude".into(), "opus".into(), "high".into()));
    cx.simulate_keystrokes("enter");
    let mut closed = false;
    for _ in 0..300 {
        if let Some(pane) = n.read_with(cx, |v, _| v.pane.clone())
            && !std::mem::replace(&mut closed, true)
        {
            mux::close(&pane);
        }
        if closed && n.read_with(cx, |v, _| v.starting.is_none()) {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    n.read_with(cx, |v, _| {
        assert!(v.pane.is_none() && v.starting.is_none());
        assert_eq!(v.draft.buf.text, "lost?");
        assert!(v.notice.as_ref().is_some_and(|w| w.contains("closed")));
    });
}

fn until(cx: &mut VisualTestContext, what: &str, ready: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..1000 {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("waited for {what}");
}

// Private as the one above is.
#[test]
fn a_thread_starts_in_the_worktree_picked_or_in_a_new_one_made_when_it_is_sent() {
    let Some(root) = fixture() else { return };
    let repo = fs::canonicalize(root).unwrap();
    let git = |args: &[&str]| {
        let ran = Command::new("git").current_dir(&repo).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output();
        assert!(ran.unwrap().status.success(), "git {args:?}");
    };
    git(&["init", "-qb", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "start"]);
    let root = repo.to_str().unwrap().to_owned();
    let beside = |name: &str| format!("{root}.{name}");
    for name in ["busy", "quiet"] {
        git(&["worktree", "add", "-qb", &format!("{name}-work"), &beside(name)]);
    }
    let mut app = TestAppContext::single();
    app.executor().allow_parking();
    let (view, cx) = shell(&mut app, &root);
    view.update(cx, |s, _| {
        let mut busy = thread("%99", "Busy", &beside("busy"));
        busy.pane = Some(Arc::new(mux::Pane { id: "%99".into(), ..Default::default() }));
        s.data.as_mut().unwrap().projects[0].threads.push(busy);
    });

    // The list narrowed to a worktree: New thread is there already, and its chip lists it with the others here,
    // the one with an agent first.
    click(cx, "worktrees");
    until(cx, "the worktrees", |cx| cx.debug_bounds("worktree-garden.quiet").is_some());
    cx.simulate_input("quiet");
    cx.simulate_keystrokes("enter");
    click(cx, "New thread in garden.quiet");
    let n = new(&view, cx);
    let names = |cx: &mut VisualTestContext| n.read_with(cx, |v, _| v.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>());
    until(cx, "its worktrees", |cx| names(cx) == ["garden.busy", "garden", "garden.quiet"]);
    assert_eq!(n.read_with(cx, |v, _| (v.cwd.clone(), v.here().unwrap().branch.clone())), (beside("quiet"), "quiet-work".into()));
    cx.simulate_input("fix the save");
    let typed = |cx: &mut VisualTestContext| n.read_with(cx, |v, _| v.draft.buf.text.clone());
    // What is typed in the list, and Escape, are not the message's. The worktrees cannot be changed from it.
    click(cx, "chip-checkout");
    cx.simulate_input("busy");
    assert!(cx.debug_bounds("worktree-garden.busy").is_some() && cx.debug_bounds("worktree-garden.quiet").is_none());
    assert!(cx.debug_bounds("worktree-more").is_none());
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("pasted".into()));
    let quiet = |cx: &mut VisualTestContext, after: &str| {
        n.read_with(cx, |v, _| {
            assert_eq!((&*v.draft.buf.text, v.draft.buf.at), ("fix the save", 12), "{after}");
            assert!(v.starting.is_none() && v.notice.is_none(), "sent by {after}: {:?}", v.notice);
            assert!(!v.editable(), "a Mac's text input goes round the keys");
        });
        assert!(cx.debug_bounds("worktree-picker").is_some(), "{after} keeps it open");
    };
    // With the list in hand, naming a new worktree, and once the page behind it took the keyboard: the list takes it back.
    for part in ["list", "name", "page"] {
        match part {
            "name" => click(cx, "worktrees-new"),
            "page" => {
                cx.simulate_keystrokes("escape");
                let focus = n.read_with(cx, |v, _| v.focus.clone());
                cx.update(|window, cx| window.focus(&focus, cx));
            }
            _ => {}
        }
        for key in ["right", "shift-enter", "alt-enter", "secondary-enter", "secondary-a", "secondary-v", "backspace", "delete", "left", "home", "tab", "shift-tab", "z"] {
            cx.simulate_keystrokes(key);
            quiet(cx, &format!("{key} in the {part}"));
        }
        assert!(cx.debug_bounds("worktree-menu").is_none());
    }
    cx.simulate_keystrokes("enter");
    quiet(cx, "enter on the page");
    cx.simulate_keystrokes("escape escape");
    assert!(cx.debug_bounds("worktree-picker").is_none());
    cx.simulate_input(" now");
    assert_eq!(typed(cx), "fix the save now");
    click(cx, "chip-checkout");
    cx.simulate_input("busy");
    cx.simulate_keystrokes("enter");
    assert_eq!(n.read_with(cx, |v, _| v.cwd.clone()), beside("busy"));

    // Its list opened before the worktrees were read ticks the one it is in once they are.
    n.update(cx, |v, _| v.entries.clear());
    click(cx, "chip-checkout");
    let ticked = |cx: &mut VisualTestContext| n.read_with(cx, |v, cx| v.places.as_ref().unwrap().read(cx).current.as_ref().map(|k| k.path.clone()));
    until(cx, "the tick", |cx| ticked(cx) == Some(beside("busy")));
    // Keys pressed while a word is composed in the list pass it by: they do not send or edit the message.
    n.update(cx, |v, cx| v.places.as_ref().unwrap().update(cx, |p, _| p.input_mut().marked = Some(0..0)));
    cx.simulate_keystrokes("backspace enter");
    assert_eq!(typed(cx), "fix the save now");
    assert!(n.read_with(cx, |v, _| v.starting.is_none()));
    n.update(cx, |v, cx| v.places.as_ref().unwrap().update(cx, |p, _| p.input_mut().marked = None));
    cx.simulate_keystrokes("escape");

    // A new one: what was typed is its branch's name, with the project's prefix. One that exists is said and picked.
    mallee::branch::set_prefix(&repo, "me/").unwrap();
    git(&["branch", "me/kept"]);
    let name = |cx: &mut VisualTestContext, branch: &str| {
        click(cx, "chip-checkout");
        cx.simulate_input(branch);
        click(cx, "worktrees-new");
        let says = |cx: &mut VisualTestContext| n.read_with(cx, |v, cx| v.places.as_ref().unwrap().read(cx).named().map(|n| n.1));
        until(cx, "the branches", |cx| says(cx).is_some());
        let says = says(cx).unwrap();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        says
    };
    let at = |cx: &mut VisualTestContext| n.read_with(cx, |v, _| (v.cwd.clone(), v.tree.clone()));
    assert_eq!(name(cx, "quiet-work"), "quiet-work is already in the worktree garden.quiet");
    assert_eq!(at(cx), (beside("quiet"), None));
    // Git judges the whole name.
    for bad in ["two words", "fix/", "fix.", "fix.lock", "a..b"] {
        name(cx, bad);
        let note = |cx: &mut VisualTestContext| n.read_with(cx, |v, cx| v.places.as_ref().unwrap().read(cx).note.clone());
        until(cx, "why not", |cx| note(cx).is_some());
        assert!(note(cx).unwrap().contains(&format!("me/{bad}")));
        cx.simulate_keystrokes("escape escape");
    }
    assert!(name(cx, "kept").starts_with("me/kept exists already · "));
    until(cx, "the branch", |cx| at(cx).1.as_deref() == Some("me/kept"));
    // Another worktree picked after all.
    click(cx, "chip-checkout");
    cx.simulate_input("quiet");
    cx.simulate_keystrokes("enter");
    assert_eq!(at(cx), (beside("quiet"), None));
    assert!(name(cx, "fix-save").starts_with("me/fix-save from main · "));
    until(cx, "the branch", |cx| at(cx).1.as_deref() == Some("me/fix-save"));
    assert!(!Path::new(&beside("me-fix-save")).exists(), "made when it is sent");

    // New thread in the listed worktree is not this one, which waits for a worktree of its own.
    click(cx, "New thread in garden.quiet");
    assert!(new(&view, cx) != n);
    view.update(cx, |s, cx| {
        s.new_thread = s.kept_new.pop();
        n.update(cx, |v, _| v.focus_on_open = true);
        cx.notify();
    });
    cx.run_until_parked();

    // It cannot be made: why, and the words stay.
    n.update(cx, |v, _| (v.agent, v.model, v.effort) = ("claude".into(), "opus".into(), "high".into()));
    fs::create_dir(beside("me-fix-save")).unwrap();
    let before = mux::all_panes().len();
    cx.simulate_keystrokes("enter");
    until(cx, "why not", |cx| n.read_with(cx, |v, _| v.starting.is_none()));
    assert!(n.read_with(cx, |v, _| v.notice.is_some() && v.tree.is_some()));
    assert_eq!((typed(cx).as_str(), mux::all_panes().len()), ("fix the save now", before));
    fs::remove_dir(beside("me-fix-save")).unwrap();

    // The agent does not start: nothing is made for one that is not there; else what was made goes again, but not
    // once something is in it, nor a branch that was there before.
    let bin = repo.parent().unwrap().join("home/bin");
    let branch = |name: &str| Command::new("git").current_dir(&repo).args(["rev-parse", "-q", "--verify", name]).output().unwrap().status.success();
    let refused = |cx: &mut VisualTestContext, tree: &str| {
        n.update(cx, |v, cx| {
            (v.agent, v.cwd, v.tree) = ("codex".into(), beside("quiet"), Some(tree.into()));
            v.send(cx);
        });
        until(cx, "why not", |cx| n.read_with(cx, |v, _| v.starting.is_none()));
        assert_eq!((typed(cx).as_str(), mux::all_panes().len()), ("fix the save now", before));
        n.read_with(cx, |v, _| v.notice.clone().unwrap())
    };
    let why = refused(cx, "me/try");
    assert!(why.contains("taken away again"), "{why}");
    assert_eq!(at(cx), (beside("quiet"), Some("me/try".into())));
    assert!(!Path::new(&beside("me-try")).exists() && !branch("me/try"));
    let why = refused(cx, "me/kept");
    assert!(why.contains("taken away again"), "{why}");
    assert!(!Path::new(&beside("me-kept")).exists() && branch("me/kept"));
    fs::write(bin.join("codex"), "#!/bin/sh\necho mine > mine\nexit 1\n").unwrap();
    let why = refused(cx, "me/try");
    assert!(why.contains("still there"), "{why}");
    assert_eq!(at(cx), (beside("me-try"), None));
    assert!(Path::new(&beside("me-try/mine")).exists() && branch("me/try"));
    fs::remove_file(bin.join("codex")).unwrap();
    assert_eq!(refused(cx, "me/none"), "codex is not installed here");
    assert!(!branch("me/none"));
    // Its branch was taken since: said, and there when it is sent again.
    git(&["worktree", "add", "-qb", "me/taken", &beside("taken")]);
    n.update(cx, |v, _| v.agent = "claude".into());
    n.update(cx, |v, cx| {
        v.tree = Some("me/taken".into());
        v.send(cx);
    });
    until(cx, "where it is", |cx| n.read_with(cx, |v, _| v.starting.is_none()));
    assert!(n.read_with(cx, |v, _| v.notice.clone().unwrap()).contains("already in the worktree garden.taken"));
    assert_eq!(at(cx), (beside("taken"), None));
    // Its worktree went: no agent starts in the home folder in its place, and the chip says so.
    git(&["worktree", "remove", &beside("taken")]);
    cx.simulate_keystrokes("enter");
    until(cx, "that it is gone", |cx| n.read_with(cx, |v, _| v.starting.is_none() && v.gone.is_some()));
    assert!(n.read_with(cx, |v, _| v.notice.clone().unwrap()).contains("is gone"));
    assert_eq!((typed(cx).as_str(), mux::all_panes().len()), ("fix the save now", before));
    // Left and come back to, it knows the worktrees there are now.
    n.update(cx, |v, _| (v.cwd, v.trees) = (beside("quiet"), vec![]));
    view.update(cx, |s, cx| s.select(ThreadKey::Pane("%1".into()), cx));
    cx.run_until_parked();
    click(cx, "New thread in garden.quiet");
    assert!(new(&view, cx) == n);
    until(cx, "its worktrees", |cx| n.read_with(cx, |v, _| !v.trees.is_empty()));
    n.update(cx, |v, _| v.tree = Some("me/fix-save".into()));

    // Made, and its agent told the words there. The sidebar shows it: the list is no longer another worktree's.
    cx.simulate_keystrokes("enter");
    let said = format!("{}/high", beside("me-fix-save"));
    until(cx, "the words", |_| fs::read(&said).is_ok_and(|b| b == b"fix the save now\r"));
    until(cx, "its pane", |cx| n.read_with(cx, |v, _| v.pane.is_some() && v.blank()));
    let pane = n.read_with(cx, |v, _| (v.pane.clone().unwrap(), v.cwd.clone(), v.tree.clone()));
    assert_eq!((&pane.1, &pane.2), (&beside("me-fix-save"), &None));
    assert!(view.read_with(cx, |s, _| s.worktree_filter().is_some()));
    view.update(cx, |s, cx| {
        s.data.as_mut().unwrap().projects[0].threads.push(thread(&pane.0, "", &pane.1));
        assert!(!s.follow_new_thread(cx));
        assert!(s.worktree_filter().is_none());
        assert_eq!(s.selected, Some(ThreadKey::Pane(pane.0.clone())));
    });
    mux::close(&pane.0);
    // ⌘K and the filter have the new worktree too.
    let known = |cx: &mut VisualTestContext, name: &str| view.read_with(cx, |s, _| s.worktree_entries().into_iter().find(|e| e.name == name));
    until(cx, "the new worktree", |cx| known(cx, "me-fix-save").is_some());

    // A worktree inside the main checkout is not the main checkout's.
    git(&["worktree", "add", "-qb", "inner", "trees/inner"]);
    let main = known(cx, "garden").unwrap().key;
    view.update(cx, |s, cx| {
        s.show_worktree(Some(main), cx);
        s.reread_worktrees(&root, false, cx);
    });
    until(cx, "the inner one", |cx| known(cx, "inner").is_some());
    click(cx, "New thread in garden");
    let inner = format!("{root}/trees/inner");
    new(&view, cx).update(cx, |v, _| (v.pane, v.cwd) = (Some("%77".into()), inner.clone()));
    view.update(cx, |s, cx| {
        s.data.as_mut().unwrap().projects[0].threads.push(thread("%77", "", &inner));
        assert!(!s.follow_new_thread(cx));
        assert!(s.worktree_filter().is_none());
    });
}

// Private as those above are.
#[test]
fn words_typed_while_a_worktree_is_made_and_its_agent_starts_are_kept() {
    let Some(root) = fixture() else { return };
    let repo = fs::canonicalize(root).unwrap();
    let git = |args: &[&str]| {
        let ran = Command::new("git").current_dir(&repo).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output();
        assert!(ran.unwrap().status.success(), "git {args:?}");
    };
    git(&["init", "-qb", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "start"]);
    let root = repo.to_str().unwrap().to_owned();
    let beside = |name: &str| format!("{root}.{name}");
    let mut app = TestAppContext::single();
    app.executor().allow_parking();
    let (view, cx) = shell(&mut app, &root);
    // Sent, and more typed at once: before anything of the start is done. Enter again sends none of it.
    let start = |cx: &mut VisualTestContext, agent: &str, effort: &str, tree: &str| {
        click(cx, "New thread");
        let n = new(&view, cx);
        cx.simulate_keystrokes("secondary-a backspace");
        cx.simulate_input("first");
        n.update(cx, |v, _| {
            (v.agent, v.model, v.effort) = (agent.into(), "opus".into(), effort.into());
            (v.cwd, v.tree, v.made) = (root.clone(), Some(tree.into()), false);
        });
        // And more as its worktree is there and its agent is not.
        cx.update(|_, cx| {
            cx.observe(&n, |n, cx| {
                if n.read(cx).made && n.read(cx).draft.buf.text == "mak" {
                    n.update(cx, |v, _| {
                        assert!(v.starting.is_some() && v.pane.is_none() && v.tree.is_none() && v.editable());
                        v.draft.buf.insert("ing");
                    });
                }
            })
            .detach();
        });
        cx.update(|window, cx| {
            for key in ["enter", "m", "a", "k", "enter"] {
                window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
            }
        });
        n.read_with(cx, |v, _| assert!(v.starting.is_some() && v.tree.is_some() && !v.made && v.pane.is_none()));
        n
    };
    let failed = |cx: &mut VisualTestContext, n: &Entity<NewThread>, words: &str, why: &str| {
        until(cx, "why not", |cx| n.read_with(cx, |v, _| v.starting.is_none()));
        n.read_with(cx, |v, _| {
            assert_eq!(v.draft.buf.text, words);
            assert!(v.notice.as_ref().unwrap().contains(why), "{:?}", v.notice);
            assert!(v.sent.is_none() && v.pane.is_none());
        });
    };

    // It cannot be made, or its branch was taken since.
    fs::create_dir(beside("full")).unwrap();
    fs::write(beside("full/file"), "").unwrap();
    let n = start(cx, "claude", "high", "full");
    failed(cx, &n, "first\nmak", "");
    git(&["worktree", "add", "-qb", "taken", &beside("taken")]);
    let n = start(cx, "claude", "high", "taken");
    failed(cx, &n, "first\nmak", "Send again to start there");

    // Made, and then its agent does not start: the worktree goes again, or stays with what is in it.
    let codex = repo.parent().unwrap().join("home/bin/codex");
    for (with, why) in [("", "taken away again"), ("echo mine > mine", "still there")] {
        fs::write(&codex, format!("#!/bin/sh\n{with}\nexit 1\n")).unwrap();
        let n = start(cx, "codex", "", "try");
        let stays = !with.is_empty();
        failed(cx, &n, "first\nmaking", why);
        assert_eq!(Path::new(&beside("try")).exists(), stays);
        assert_eq!(n.read_with(cx, |v, _| v.tree.is_none()), stays);
    }

    // It starts: what was typed waits in its thread's composer, opened by itself, or by hand where the page was left.
    for (tree, effort, left) in [("one", "high", false), ("two", "max", true)] {
        let n = start(cx, "claude", effort, tree);
        if left {
            view.update(cx, |s, cx| s.select(ThreadKey::Pane("%1".into()), cx));
        }
        until(cx, "its pane", |cx| n.read_with(cx, |v, _| v.pane.is_some()));
        let (pane, cwd) = n.read_with(cx, |v, _| (v.pane.clone().unwrap(), v.cwd.clone()));
        assert_eq!(cwd, beside(tree));
        view.update(cx, |s, cx| {
            let mut t = thread(&pane, "", &cwd);
            t.head.agent = "claude".into();
            t.pane = mux::all_panes().into_iter().find(|p| p.id == pane).map(Arc::new);
            s.data.as_mut().unwrap().projects[0].threads.push(t);
            if left {
                s.select(ThreadKey::Pane(pane.clone()), cx);
            } else {
                assert!(!s.follow_new_thread(cx));
            }
            assert_eq!(s.selected, Some(ThreadKey::Pane(pane.clone())));
            let c = &s.document.as_ref().unwrap().read(cx).compose;
            assert_eq!(c.draft.buf.text, "making");
            assert!(!c.sending && c.queue.is_empty());
        });
        until(cx, "the words", |_| fs::read(format!("{cwd}/{effort}")).is_ok_and(|b| b == b"first\r"));
        mux::close(&pane);
    }
}

/// The app with no project: its first page.
fn bare(app: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let (view, cx) = shell(app, "/dev/null/mallee");
    cx.update(|_, cx| {
        cx.on_action(welcome::open);
    });
    view.update(cx, |s, cx| {
        let data = s.data.as_mut().unwrap();
        data.projects.clear();
        data.koala = thread("", "", "");
        (s.selected, s.document) = (None, None);
        s.open_selected(cx);
    });
    cx.run_until_parked();
    (view, cx)
}

#[test]
fn with_no_project_there_is_a_composer_the_agents_here_and_a_folder_to_open() {
    let (home, _one) = crate::sidebar::tests::private_home();
    let mut app = TestAppContext::single();
    let (view, cx) = bare(&mut app);
    for id in ["welcome", "open-folder", "sidebar-open-folder", "agent-claude", "agent-codex", "agents-missing", "new-send"] {
        assert!(cx.debug_bounds(id).is_some(), "missing {id}");
    }
    assert!(cx.debug_bounds("agent-grok").is_none() && cx.debug_bounds("chip-checkout").is_none());
    // The composer has the keyboard; @ has nothing to offer without a project.
    cx.simulate_input("fix @the tests");
    let first = new(&view, cx);
    first.read_with(cx, |v, _| assert_eq!(v.draft.buf.text, "fix @the tests"));
    // Backing out of the picker changes nothing.
    cx.simulate_keystrokes("secondary-o");
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        None
    });
    cx.run_until_parked();
    assert_eq!(new(&view, cx), first);
    // A folder picked: kept for every app, its new thread open at once with the words, which are not koala's now.
    let dir = home.join("shop");
    fs::create_dir_all(&dir).unwrap();
    click(cx, "open-folder");
    cx.simulate_path_prompt_response(|_| Some(vec![dir.clone()]));
    cx.run_until_parked();
    let root = dir.to_str().unwrap().to_owned();
    assert_eq!(mallee::alone::projects(&mallee::config_file("projects")), std::slice::from_ref(&root));
    let page = new(&view, cx);
    page.read_with(cx, |v, _| {
        assert_eq!((&v.project, &v.cwd, v.koala), (&root, &root, false));
        assert_eq!(v.draft.buf.text, "fix @the tests");
    });
    assert!(cx.debug_bounds("welcome").is_none() && cx.debug_bounds("sidebar-open-folder").is_none());
    // A reading that began before has it too, until one that knows it.
    view.update(cx, |s, _| {
        let mut old = Catalog { projects: vec![], koala: thread("", "", ""), unread: Default::default() };
        s.with_opened(&mut old);
        assert_eq!(old.projects[0].root, root);
        s.with_opened(&mut old);
        assert!(s.opened.is_none());
    });
}

#[test]
fn the_first_page_gives_way_to_a_project_that_turns_up_and_says_when_nothing_can_start() {
    let (home, _one) = crate::sidebar::tests::private_home();
    let mut app = TestAppContext::single();
    let (view, cx) = bare(&mut app);
    // koala's own thread does not take its place; a project's does.
    view.update(cx, |s, cx| {
        s.data.as_mut().unwrap().koala = thread("%9", "", "");
        assert!(s.follow_new_thread(cx));
        s.data.as_mut().unwrap().projects.push(Project { root: "/dev/null/shop".into(), threads: vec![] });
        assert!(!s.follow_new_thread(cx));
        s.data.as_mut().unwrap().projects.clear();
    });
    // No agent here: what is written stays, and why.
    let page = new(&view, cx);
    page.update(cx, |v, cx| v.set_agents(Arc::new(vec![AgentInfo { installed: false, ..agent("grok", &[], &[]) }]), vec![], cx));
    cx.simulate_input("hello");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    page.read_with(cx, |v, _| {
        assert!(v.starting.is_none() && v.draft.buf.text == "hello");
        assert!(v.notice.as_ref().unwrap().contains("No agent is installed"));
    });
    // The home folder is no project.
    assert!(welcome::keep(home, home).is_err());
    assert!(welcome::keep(Path::new("/"), home).is_err());
    assert!(!mallee::config_file("projects").exists());
}

/// Sent after a restart, the words would have gone to a plain agent, in the checkout and not in a worktree of their own.
#[test]
fn a_draft_comes_back_with_its_new_worktree_or_its_workflow_and_branch() {
    let Some(root) = fixture() else { return };
    let root = root.to_str().unwrap();
    let bug_fix = Some((mallee::factory::Origin::Template, "bug_fix".to_owned()));
    for workflow in [None, bug_fix] {
        let mut app = TestAppContext::single();
        app.executor().allow_parking();
        let (view, cx) = shell(&mut app, root);
        view.update(cx, |s, cx| {
            s.restore_new_threads(cx);
            s.kept_new.clear();
            // An older one is left behind: a start opens the one that was open.
            s.open_new_thread(false, "Older", cx);
            s.open_new_thread(false, "Keep my draft", cx);
        });
        let n = new(&view, cx);
        n.update(cx, |v, cx| {
            v.pick_workflow(workflow.clone(), cx);
            v.tree = Some("me/keep".into());
            v.run_takes_tree(cx);
        });
        cx.executor().advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
        let was = n.read_with(cx, |v, cx| v.unsent(cx).unwrap());
        assert_eq!((was.tree.as_deref(), &was.workflow), (Some("me/keep"), &workflow));
        let mut app = TestAppContext::single();
        app.executor().allow_parking();
        let (view, cx) = shell(&mut app, root);
        view.update(cx, |s, cx| {
            s.restore_new_threads(cx);
            s.open_new_thread(false, "", cx);
        });
        cx.run_until_parked();
        let n = new(&view, cx);
        n.read_with(cx, |v, cx| assert_eq!((v.unsent(cx), v.starting.is_none()), (Some(was), true)));
    }
}

/// Each state of the checkout chip's list from the click that opens it until a pick, Escape or a click beside it
/// closes it, reached with everything it reads held back. The list has the keyboard in all of them, also once the
/// page behind it took it: nothing typed is the message's, and nothing is sent.
#[test]
fn no_key_reaches_the_message_from_the_opening_of_the_list_to_its_close() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, "/dev/null/app");
    let tree = |name: &str| Entry {
        key: Key { machine: String::new(), path: format!("/dev/null/{name}") },
        name: name.into(),
        branch: format!("{name}-work"),
        main: false,
        running: 0,
        waiting: 0,
        unreachable: false,
        agents: vec![("codex".into(), State::Working)],
    };
    click(cx, "New thread");
    let n = new(&view, cx);
    // Read by hand from here on.
    n.update(cx, |v, _| v.read = gpui::Task::ready(()));
    cx.simulate_input("fix the save");
    let list = |cx: &mut VisualTestContext| n.read_with(cx, |v, _| v.places.clone());
    // As fast as they can come: nothing that was asked for in the background answers between two keys.
    let press = |cx: &mut VisualTestContext, keys: &'static str| {
        for key in keys.split(' ') {
            let key = gpui::Keystroke::parse(key).unwrap();
            cx.update(|window, cx| window.dispatch_keystroke(key, cx));
        }
    };
    let rows = |cx: &mut VisualTestContext, names: &[&str]| n.update(cx, |v, cx| v.set_entries(names.iter().map(|n| tree(n)).collect(), cx));
    let quiet = |cx: &mut VisualTestContext, state: &str| {
        assert!(list(cx).is_some(), "{state}: still open");
        n.read_with(cx, |v, _| {
            assert_eq!(v.draft.buf.text, "fix the save", "{state}");
            assert!(v.starting.is_none() && v.sent.is_none() && v.notice.is_none(), "{state}: nothing is sent");
        });
    };
    let branches = || {
        let names = mallee::branch::Names::default();
        Some(Ok(mallee::branch::NewWorktreeContext { root: "/dev/null/app".into(), checkout: String::new(), names, from: vec!["main".into()], current_from: None }))
    };
    // What is reached, the keys that lead there from an open list, and whether its rows and the branches were read.
    let states = [
        ("nothing read yet", "", false, false),
        ("searching before anything is read", "t a x", false, false),
        ("rows listed", "down", true, false),
        ("searching", "a", true, false),
        ("nothing found", "q q q", true, false),
        ("naming, no branches read", "a enter", false, false),
        ("naming", "q q q enter", true, true),
        ("its name being checked", "q q q enter enter", true, true),
        ("a name refused", "q . . q enter enter", true, true),
    ];
    for (state, keys, listed, read) in states {
        for stolen in [false, true] {
            click(cx, "chip-checkout");
            rows(cx, if listed { &["arusha", "moshi"] } else { &[] });
            for key in keys.split(' ').filter(|k| !k.is_empty()) {
                press(cx, key);
                if read {
                    list(cx).unwrap().update(cx, |p, _| p.branches_for_test(branches()));
                }
            }
            if state == "a name refused" {
                assert!(cx.debug_bounds("worktree-place").is_some());
                until(cx, "why not", |cx| list(cx).unwrap().read_with(cx, |p, _| p.note.is_some()));
                assert!(cx.debug_bounds("worktree-place").is_none(), "no folder, and no Enter, for a name that is refused");
            }
            quiet(cx, state);
            if stolen {
                let page = n.read_with(cx, |v, _| v.focus.clone());
                cx.update(|window, cx| window.focus(&page, cx));
            }
            let before = list(cx).unwrap().read_with(cx, |p, _| p.input().buf.text.clone());
            press(cx, "z left right home end up down backspace z shift-enter y");
            quiet(cx, &format!("{state}, stolen: {stolen}"));
            let after = list(cx).unwrap().read_with(cx, |p, _| p.input().buf.text.clone());
            assert!(after != before && after.contains('y'), "{state}, stolen: {stolen}: the list has the keyboard, {after:?}");
            // What was asked for answers late: what was typed since is not lost to it.
            rows(cx, &["arusha", "moshi", "tax"]);
            cx.run_until_parked();
            quiet(cx, state);
            press(cx, "escape");
            if list(cx).is_some() {
                press(cx, "escape");
            }
            assert!(list(cx).is_none(), "{state}: Escape closes it");
        }
    }

    // In the smallest window it is as wide as there is room.
    let wide = cx.update(|window, _| window.viewport_size());
    cx.simulate_resize(gpui::size(px(640.), px(400.)));
    click(cx, "chip-checkout");
    let at = cx.debug_bounds("worktree-picker").unwrap();
    assert!(at.right() <= px(640.) && at.size.width > px(300.), "{at:?}");
    press(cx, "escape");
    cx.simulate_resize(wide);

    // The row picked by hand goes before Enter comes: Enter takes no other in its place, and the words after it are
    // the search's.
    let cwd = |cx: &mut VisualTestContext| n.read_with(cx, |v, _| v.cwd.clone());
    let was = cwd(cx);
    click(cx, "chip-checkout");
    rows(cx, &["arusha", "moshi"]);
    press(cx, "down");
    rows(cx, &["arusha"]);
    press(cx, "enter");
    quiet(cx, "its row gone");
    assert!(cx.debug_bounds("worktree-list").is_some(), "nothing was picked");
    press(cx, "t a x enter");
    quiet(cx, "its row gone, and more typed");
    assert_eq!(cwd(cx), was);
    press(cx, "escape escape");

    // The panels that open over it by a key, and a click anywhere else, close it, and have the keyboard.
    let focused = |cx: &mut VisualTestContext| {
        let page = n.read_with(cx, |v, _| v.focus.clone());
        cx.update(|window, _| page.is_focused(window))
    };
    for palette in [true, false] {
        click(cx, "chip-checkout");
        let toggle = |cx: &mut VisualTestContext| {
            view.update_in(cx, |s, window, cx| if palette { s.toggle_palette(window, cx) } else { s.toggle_inbox(window, cx) });
            cx.run_until_parked();
        };
        toggle(cx);
        press(cx, "t a x");
        assert!(list(cx).is_none() && !focused(cx));
        n.read_with(cx, |v, _| assert_eq!(v.draft.buf.text, "fix the save"));
        toggle(cx);
        assert!(focused(cx), "the message has the keyboard again");
    }
    click(cx, "chip-checkout");
    click(cx, "list-options");
    assert!(list(cx).is_none() && !focused(cx) && view.read_with(cx, |s, _| s.list_options.is_some()));
    press(cx, "escape");
    click(cx, "chip-checkout");
    view.update_in(cx, |s, window, cx| s.open_told("", window, cx));
    assert!(list(cx).is_none() && focused(cx), "and a notification that was clicked");
    click(cx, "chip-checkout");
    click(cx, "chip-checkout");
    assert!(list(cx).is_none() && focused(cx), "its own chip closes it");

    // Offered for want of a thread, it gives way to one that turns up, but not with its list open.
    n.update(cx, |v, _| (v.offered, v.draft) = (true, Input::default()));
    click(cx, "chip-checkout");
    view.update(cx, |s, cx| assert!(s.follow_new_thread(cx)));
    press(cx, "t a x");
    assert!(list(cx).is_some() && n.read_with(cx, |v, _| v.blank()));
    press(cx, "escape");
    view.update(cx, |s, cx| assert!(!s.follow_new_thread(cx)));
}

/// In the smallest window the chips take another line and what sends stays in it, with the lists above them; with room
/// they are on one. A long branch is cut short.
#[test]
fn the_bars_chips_and_what_sends_fit_the_smallest_window() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, "/dev/null/app");
    click(cx, "New thread");
    let n = new(&view, cx);
    let all = ["chip-checkout", "chip-workflow", "chip-agent", "chip-model", "chip-effort", "new-send"];
    let at = |cx: &mut VisualTestContext, id: &'static str| cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_resize(gpui::size(px(1200.), px(700.)));
    cx.run_until_parked();
    assert!(all.iter().all(|id| at(cx, id).center().y == at(cx, "new-send").center().y));
    cx.simulate_resize(gpui::size(px(640.), px(400.)));
    for branch in [None, Some("a-very-long-branch-name-that-says-everything-about-the-change-and-then-more".to_owned())] {
        n.update(cx, |v, cx| {
            v.tree = branch;
            cx.notify();
        });
        cx.run_until_parked();
        for id in all {
            let b = at(cx, id);
            assert!(b.right() <= px(640.) && b.bottom() <= px(400.), "{id}: {b:?}");
        }
        for (chip, list) in [("chip-checkout", "worktree-picker"), ("chip-agent", "new-menu")] {
            click(cx, chip);
            let (list, top) = (at(cx, list), at(cx, "chip-checkout").top());
            assert!(list.bottom() <= top && list.top() >= px(0.) && list.right() <= px(640.), "{chip}: {list:?}, {top:?}");
            cx.simulate_keystrokes("escape");
        }
    }
}
