use super::*;
use crate::{Catalog, Project, Shell, Thread, catalog::Day, tabs::Tab};
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::{mux, readers::Conversation, session};
use std::{env, fs, io::Write, path::Path, process::Command, sync::Arc, time::{Duration, UNIX_EPOCH}};

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

fn tick(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
}

fn write_plan(path: &Path, body: &str, secs: u64) {
    fs::write(path, body).unwrap();
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

fn write_tool_turn(plan_file: &str) -> String {
    serde_json::json!({
        "type": "assistant",
        "timestamp": "2023-11-14T22:13:20Z",
        "message": {
            "role": "assistant",
            "model": "claude-opus-5-5",
            "content": [{
                "type": "tool_use",
                "id": "call_plan",
                "name": "Write",
                "input": { "file_path": plan_file, "content": "# Plan" }
            }]
        }
    })
    .to_string()
}

fn user_turn(text: &str, at: &str) -> String {
    serde_json::json!({
        "type": "user",
        "timestamp": at,
        "message": { "role": "user", "content": text }
    })
    .to_string()
}

#[test]
fn a_line_is_quoted_without_its_marks_and_as_itself() {
    assert_eq!(plan::quote_line("  - Use `rename` last"), "Use `rename` last");
    assert_eq!(plan::quote_line("## Risks"), "Risks");
    assert_eq!(plan::quote_line("2. Fsync"), "2. Fsync");
    assert_eq!(plan::quote_line("- "), "");
}

fn plan_of(file: &str, version: u64, text: &str) -> Plan {
    let of = plan::Plan { agent: "claude".into(), from: plan::From::File(file.into()), version, started: false, log: Default::default() };
    Plan { of, text: text.into() }
}

#[test]
fn plan_state_clears_stale_pick_on_new_version_or_different_file_and_reopens_on_update() {
    let mut state = PlanState::default();
    let p1 = plan_of("/a/plan-for-review.md", 10, "# One\n- Step");
    assert!(state.set(Some(p1.clone())));
    assert!(!state.set(Some(p1.clone())));
    assert_eq!(state.shown(), Some(&p1));

    state.toggle_line(1, "Step".into());
    assert_eq!(state.picked_line(), Some("Step"));
    assert_eq!(state.comment("why?"), Some((p1.of.clone(), Reply::Comment { line: "Step".into(), words: "why?".into() })));

    // Same version on a different file must never reuse the old plan's pick.
    state.current = Some(plan_of("/b/plan-for-review.md", 10, "# Two"));
    assert_eq!(state.picked_line(), None);
    assert_eq!(state.comment("why?"), None);

    state.current = Some(p1.clone());
    state.close();
    assert_eq!(state.shown(), None);
    assert_eq!(state.picked_line(), None);

    // Same version stays closed; a newer version reopens automatically.
    assert!(!state.set(Some(p1.clone())));
    assert_eq!(state.shown(), None);
    let p2 = plan_of("/a/plan-for-review.md", 20, "# One\n- Step");
    assert!(state.set(Some(p2.clone())));
    assert_eq!(state.shown(), Some(&p2));
}

#[test]
fn a_plan_appears_beside_the_thread_follows_disk_edits_and_closes_when_started() {
    let dir = env::temp_dir().join(format!("mallee-desktop-plan-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let plan_path = dir.join("plan-for-review.md");
    let plan_str = plan_path.to_string_lossy().into_owned();
    write_plan(&plan_path, "# Atomic saves\n\n- Write to temp file\n- Rename over target\n", 1_700_000_000);

    let log_path = dir.join("thread.jsonl");
    {
        let mut f = fs::File::create(&log_path).unwrap();
        writeln!(f, "{}", user_turn("Plan atomic saves", "2023-11-14T22:13:18Z")).unwrap();
        writeln!(f, "{}", write_tool_turn(&plan_str)).unwrap();
    }

    let conv = Conversation {
        id: "plan-test".into(),
        agent: "claude",
        file: log_path.clone(),
        cwd: dir.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (view, cx) = app.add_window_view(|_, cx| ThreadView::new(conv, cx));
    cx.simulate_resize(size(px(1440.), px(900.)));
    tick(cx);

    assert!(cx.debug_bounds("plan-panel").is_some(), "plan panel should open automatically");
    assert!(cx.debug_bounds("plan-start").is_some());
    assert!(cx.debug_bounds("plan-reopen").is_none());

    // Live edit on disk with no new transcript turns updates the shown plan.
    write_plan(
        &plan_path,
        "# Atomic saves\n\n- Write to temp file\n- Fsync before rename\n- Rename over target\n",
        1_700_000_010,
    );
    tick(cx);
    view.read_with(cx, |v, _| {
        assert!(v.plan.shown().unwrap().text.contains("Fsync before rename"));
    });

    // Clicking a line picks it and shows the comment bar; clicking again clears it.
    click(cx, "plan-line-3");
    assert!(cx.debug_bounds("plan-comment-bar").is_some());
    view.read_with(cx, |v, _| assert_eq!(v.plan.picked_line(), Some("Fsync before rename")));
    click(cx, "plan-line-3");
    assert!(cx.debug_bounds("plan-comment-bar").is_none());

    // Escape clears a picked line.
    click(cx, "plan-line-3");
    assert!(cx.debug_bounds("plan-comment-bar").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("plan-comment-bar").is_none());

    // A newer disk revision clears a stale pick.
    click(cx, "plan-line-3");
    assert!(cx.debug_bounds("plan-comment-bar").is_some());
    write_plan(&plan_path, "# Atomic saves v3\n\n- Updated step\n", 1_700_000_020);
    tick(cx);
    assert!(cx.debug_bounds("plan-comment-bar").is_none());
    view.read_with(cx, |v, _| assert!(v.plan.shown().unwrap().text.contains("Updated step")));

    // Closing hides the panel and reveals the reopen chip; clicking reopen restores it.
    click(cx, "plan-close");
    assert!(cx.debug_bounds("plan-panel").is_none());
    assert!(cx.debug_bounds("plan-reopen").is_some());
    cx.simulate_input("typed on");
    view.read_with(cx, |v, _| assert_eq!(v.compose.draft.buf.text, "typed on"));
    click(cx, "plan-reopen");
    assert!(cx.debug_bounds("plan-panel").is_some());
    assert!(cx.debug_bounds("plan-reopen").is_none());

    // Closing stays closed until a newer version arrives, which reopens automatically.
    click(cx, "plan-close");
    tick(cx);
    assert!(cx.debug_bounds("plan-panel").is_none());
    write_plan(&plan_path, "# Atomic saves v4\n\n- Final step\n", 1_700_000_030);
    tick(cx);
    assert!(cx.debug_bounds("plan-panel").is_some());

    // Starting the plan hides it completely once the turn lands after its mtime.
    {
        let mut f = fs::OpenOptions::new().append(true).open(&log_path).unwrap();
        writeln!(f, "{}", user_turn(&plan::start_words(&plan_str), "2023-11-14T22:14:00Z")).unwrap();
    }
    tick(cx);
    assert!(cx.debug_bounds("plan-panel").is_none());
    assert!(cx.debug_bounds("plan-reopen").is_none());
    view.read_with(cx, |v, _| assert!(!v.has_plan()));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn palette_show_plan_reopens_closed_plan_and_returns_to_thread_tab() {
    let dir = env::temp_dir().join(format!("mallee-desktop-plan-pal-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let plan_path = dir.join("plan-for-review.md");
    let plan_str = plan_path.to_string_lossy().into_owned();
    write_plan(&plan_path, "# Plan\n\n- First step\n", 1_700_000_000);
    let log_path = dir.join("thread.jsonl");
    {
        let mut f = fs::File::create(&log_path).unwrap();
        writeln!(f, "{}", write_tool_turn(&plan_str)).unwrap();
    }
    let conv = Conversation {
        id: "pal-plan".into(),
        agent: "claude",
        file: log_path,
        cwd: dir.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let head = session::head(conv.clone(), &[]);
    let thread = Thread {
        head,
        pane: None,
        state: State::Idle,
        project: Some(0),
        remote: None,
        subs: vec![],
        started: 0,
        day: Day::Today,
    };
    let key = thread.key();
    let other = Thread {
        head: session::head(
            Conversation { id: "other".into(), file: dir.join("other.jsonl"), agent: "claude", ..Default::default() },
            &[],
        ),
        pane: None,
        state: State::Idle,
        project: Some(0),
        remote: None,
        subs: vec![],
        started: 0,
        day: Day::Today,
    };
    let (first, second) = (key.clone(), other.key());
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    app.update(|cx| {
        cx.bind_keys(crate::bindings(cfg!(target_os = "macos")));
        cx.on_action(crate::palette::open);
    });
    let (shell, cx) = app.add_window_view(|_, cx| {
        let doc = cx.new(|cx| ThreadView::new(conv, cx));
        Shell {
            data: Some(Catalog {
                projects: vec![Project {
                    root: dir.to_string_lossy().into_owned(),
                    other_checkouts: vec![],
                    threads: vec![thread, other],
                }],
                koala: Thread {
                    head: Default::default(),
                    pane: None,
                    state: State::Idle,
                    project: None,
                    remote: None,
                    subs: vec![],
                    started: 0,
                    day: Day::Today,
                },
                waiting: false,
                unread: Default::default(),
            }),
            selected: Some(key),
            document: Some(doc),
            ..Default::default()
        }
    });
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1440.), px(900.)));
    tick(cx);
    assert!(cx.debug_bounds("plan-panel").is_some());

    // A closed plan stays closed over a visit to another thread.
    click(cx, "plan-close");
    for key in [second.clone(), first.clone()] {
        shell.update(cx, |s, cx| s.select(key, cx));
        tick(cx);
    }
    assert!(cx.debug_bounds("plan-panel").is_none());
    click(cx, "plan-reopen");

    // A comment being written keeps its line over a visit to another thread.
    click(cx, "plan-line-2");
    cx.simulate_input("half a comment");
    for key in [second, first] {
        shell.update(cx, |s, cx| s.select(key, cx));
        tick(cx);
    }
    let doc = shell.read_with(cx, |s, _| s.document.clone().unwrap());
    doc.update(cx, |v, _| {
        assert_eq!(v.compose.draft.buf.text, "half a comment");
        assert_eq!(v.plan.picked_line(), Some("First step"));
        v.compose.draft = Default::default();
        v.plan.picked = None;
    });

    // Close the plan and switch to another tab; ⌘K "Show the plan" returns to tab 0 and reopens it.
    click(cx, "plan-close");
    assert!(cx.debug_bounds("plan-panel").is_none());
    shell.update(cx, |s, cx| s.open_tab(Tab::Note("notes".into()), cx));
    cx.run_until_parked();
    assert!(shell.read_with(cx, |s, _| s.active_tab().is_some()));

    cx.simulate_keystrokes(crate::PALETTE_KEY);
    cx.run_until_parked();
    cx.simulate_input("Show the plan");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert!(shell.read_with(cx, |s, _| s.active_tab().is_none()));
    assert!(cx.debug_bounds("plan-panel").is_some());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn start_and_line_comment_deliver_to_private_agent_and_keep_draft_on_start() {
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
    let parent = panes.iter().find(|p| p.conversation() == "parent").unwrap();
    let plan_path = repo.join("plan-for-review.md");
    let plan_str = plan_path.to_string_lossy().into_owned();
    write_plan(&plan_path, "# Save plan\n\n- Keep the lock brief\n", 1_700_000_000);

    let file = repo.join("parent.jsonl");
    {
        let mut f = fs::File::create(&file).unwrap();
        writeln!(f, "{}", user_turn("Write a plan", "2023-11-14T22:13:18Z")).unwrap();
        writeln!(f, "{}", write_tool_turn(&plan_str)).unwrap();
    }
    let conv = Conversation {
        id: "parent".into(),
        agent: "claude",
        file: file.clone(),
        cwd: repo.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let thread = Thread {
        head: session::head(conv.clone(), &panes),
        pane: Some(Arc::new(parent.clone())),
        state: State::Idle,
        project: Some(0),
        remote: None,
        subs: vec![],
        started: 0,
        day: Day::Today,
    };
    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    let (shell, cx) = app.add_window_view(|_, cx| {
        let doc = cx.new(|cx| {
            let mut v = ThreadView::new(conv, cx);
            v.bind(&thread, cx);
            v
        });
        Shell { document: Some(doc), selected: Some(thread.key()), hidden: true, ..Default::default() }
    });
    let doc = shell.read_with(cx, |s, _| s.document.clone().unwrap());
    cx.simulate_resize(size(px(1440.), px(900.)));
    tick(cx);

    let wait_received = |needle: &str| {
        for _ in 0..100 {
            let got = fs::read_to_string(repo.join("parent")).unwrap_or_default();
            if got.contains(needle) {
                return got;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        fs::read_to_string(repo.join("parent")).unwrap_or_default()
    };

    // Clicking a plan line and typing sends a quoted plan comment, then clears the pick.
    click(cx, "plan-line-2");
    cx.simulate_input("Why brief?");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let got = wait_received("unless they say to.\r");
    assert!(got.contains("quoted as data: \"Keep the lock brief\""), "got: {got}");
    assert!(got.contains(&plan_str), "got: {got}");
    doc.read_with(cx, |v, _| assert_eq!(v.plan.picked_line(), None));

    // A comment that cannot be delivered comes back with its line still picked.
    let screen = |n: &str| {
        let control = repo.join("parent.screen");
        // Whole at once: the agent ends if it reads the file while it is still empty.
        fs::write(repo.join("parent.tmp"), n).unwrap();
        fs::rename(repo.join("parent.tmp"), &control).unwrap();
        while control.exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    screen("4");
    click(cx, "plan-line-2");
    cx.simulate_input("Which lock?");
    cx.simulate_keystrokes("enter");
    for _ in 0..200 {
        cx.run_until_parked();
        if doc.read_with(cx, |v, _| !v.compose.sending) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    doc.read_with(cx, |v, _| {
        assert_eq!(v.compose.draft.buf.text, "Which lock?");
        assert_eq!(v.plan.picked_line(), Some("Keep the lock brief"));
    });
    screen("0");
    doc.update(cx, |v, _| {
        v.compose.draft = Default::default();
        v.plan.picked = None;
    });

    // A Start that cannot be delivered gives back the line of the comment being written.
    let settled = |cx: &mut VisualTestContext| {
        for _ in 0..200 {
            cx.run_until_parked();
            if doc.read_with(cx, |v, _| !v.compose.sending && !v.plan.is_starting()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    click(cx, "plan-line-2");
    cx.simulate_input("half a comm");
    screen("4");
    click(cx, "plan-start");
    settled(cx);
    doc.read_with(cx, |v, _| {
        assert_eq!(v.compose.draft.buf.text, "half a comm");
        assert_eq!(v.plan.picked_line(), Some("Keep the lock brief"), "the line is not lost with the Start");
    });
    screen("0");
    doc.update(cx, |v, _| {
        v.compose.draft = Default::default();
        v.plan.picked = None;
    });

    // Clicking Start sends Start while keeping any unsent composer draft intact.
    cx.simulate_input("unsent draft");
    cx.run_until_parked();
    // Enter on a focused button presses it: the draft is not sent.
    cx.update(|window, cx| window.focus_next(cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    doc.read_with(cx, |v, _| assert_eq!(v.compose.draft.buf.text, "unsent draft"));
    click(cx, "plan-start");
    let got = wait_received("have edited it.\r");
    assert!(got.contains(&format!("The plan is in {plan_str}")), "got: {got}");
    doc.read_with(cx, |v, _| assert_eq!(v.compose.draft.buf.text, "unsent draft"));

    // Until the thread has it, a second click does not send it again.
    tick(cx);
    click(cx, "plan-start");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(fs::read_to_string(repo.join("parent")).unwrap().matches("Start the plan").count(), 1);
}
