//! A comment on the agent's plan, in the terminal app: its words are never lost, doubled, or sent as something else.
//! Each test drives the app's own clicks, keys and messages; what the session would send goes nowhere.

use std::sync::{Arc, Mutex, mpsc};

use mallee::session::{Msg, Target, Warm};
use mallee::types::{Asks, Turn, WindowState};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use super::{App, Hit};

/// Runs the test in a process of its own, with a home of its own: sending keeps drafts on disk.
pub(super) fn alone(name: &str, test: impl FnOnce()) {
    if std::env::var_os("MALLEE_PLAN_COMMENTS").is_some() { return test(); }
    let home = tempfile::tempdir().unwrap();
    let mut run = std::process::Command::new(std::env::current_exe().unwrap());
    // the test's own module, where the caller says none
    let whole = if name.contains("::") { name.to_string() } else { format!("{}::{name}", std::thread::current().name().unwrap().rsplit_once("::").unwrap().0) };
    run.args(["--exact", &whole, "--nocapture"]).current_dir(home.path()).env("MALLEE_PLAN_COMMENTS", "1");
    for var in ["HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "TMUX_TMPDIR"] { run.env(var, home.path()); }
    for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX_TMUX_SOCKET"] { run.env_remove(var); }
    let out = run.output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
}

/// A tmux of the test's own, by the folder `alone` gives it.
fn tmux(args: &[&str]) -> String {
    String::from_utf8(std::process::Command::new("tmux").args(args).output().unwrap().stdout).unwrap().trim().to_string()
}

/// codex with a plan of two lines waiting, and the sender its news comes by.
pub(super) fn app() -> (App, mpsc::Sender<Msg>) {
    let (tx, rx) = mpsc::channel();
    let target = Arc::new(Mutex::new(Target { pane: "no such pane".into(), agent: "codex".into(), ..Default::default() }));
    let root = std::env::current_dir().unwrap();
    let mut session = mallee::Session::new(root, "codex".into(), target, tx.clone(), rx);
    session.tx = mpsc::channel().0;
    let (machines, projects) = (mpsc::sync_channel(1).0, mpsc::channel().0);
    let mut app = App::new(session, Default::default(), Default::default(), Default::default(), machines, projects);
    gives_plan(&mut app, 1);
    *app.plan_lines.borrow_mut() = vec!["Step one".into(), "Step two".into()];
    (app, tx)
}

fn gives_plan(app: &mut App, n: u64) {
    let turn = Turn { n, kind: "said".into(), plan: Some("- Step one\n- Step two".into()), ..Default::default() };
    app.session.live.insert(n, Box::new(turn));
    app.session.take(Msg::Recapped); // any news: the plan is read again
}

fn approval() -> Asks {
    Asks {
        prompt: Some("seen".into()),
        text: "Implement this plan?".into(),
        options: ["Yes, implement this plan", "Yes, clear context and implement", "No, stay in Plan mode"].map(String::from).into(),
        ..Default::default()
    }
}

fn asks(app: &mut App) { app.session.state.asks = Some(approval()); }

pub(super) fn hear(app: &mut App, tx: &mpsc::Sender<Msg>, msg: Msg) {
    tx.send(msg).unwrap();
    app.drain();
}

fn answered(result: Result<Option<u64>, String>) -> Msg { Msg::Answered(0, Box::new(approval()), result) }

/// The agent goes on: its question is gone at once (one only missing from its screen is waited for a moment).
fn closes(app: &mut App, tx: &mpsc::Sender<Msg>) {
    hear(app, tx, Msg::State(0, WindowState { working: true, ..Default::default() }));
    assert!(app.session.state.asks.is_none());
}

fn click(app: &mut App, hit: Hit) {
    *app.hits.borrow_mut() = vec![(Rect::new(5, 5, 1, 1), hit)];
    app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 5, row: 5, modifiers: KeyModifiers::NONE });
}

fn field(app: &App) -> Option<&str> { app.question.words.as_ref().map(|w| w.text.as_str()) }

/// A line picked at the agent's own approval and a comment on it typed.
fn commenting(words: &str) -> (App, mpsc::Sender<Msg>) {
    let (mut app, tx) = app();
    asks(&mut app);
    click(&mut app, Hit::PlanLine(1));
    app.question.type_words(words);
    (app, tx)
}

#[test]
fn a_comment_that_arrived_is_not_put_in_the_message_box() {
    alone("a_comment_that_arrived_is_not_put_in_the_message_box", || {
        let (mut app, tx) = commenting("add retries");
        app.submit_question();
        assert!(app.question.sending);
        hear(&mut app, &tx, answered(Ok(None)));
        closes(&mut app, &tx);
        assert_eq!(app.input.text, "");
        // nor by what fails later: that is not this comment
        hear(&mut app, &tx, Msg::SendFailed(0, "offline".into()));
        assert_eq!((app.input.text.as_str(), app.plan_pick()), ("", None));
    });
}

#[test]
fn a_delivered_comment_is_not_picked_again_by_a_later_failure() {
    alone("a_delivered_comment_is_not_picked_again_by_a_later_failure", || {
        let (mut app, tx) = app();
        click(&mut app, Hit::PlanLine(1));
        app.input.set("add retries");
        app.submit();
        assert_eq!((app.input.text.as_str(), app.plan_pick()), ("", None), "{}", app.session.note);
        hear(&mut app, &tx, Msg::Delivered(0));
        hear(&mut app, &tx, answered(Err("another question".into())));
        assert_eq!(app.plan_pick(), None);
    });
}

#[test]
fn a_comment_refused_after_the_approval_closed_comes_back_once_with_its_line() {
    alone("a_comment_refused_after_the_approval_closed_comes_back_once_with_its_line", || {
        let (mut app, tx) = commenting("add retries");
        app.input.set("later");
        app.submit_question();
        closes(&mut app, &tx);
        assert_eq!(app.input.text, "later", "still on its way");
        hear(&mut app, &tx, answered(Err("codex is locked".into())));
        assert_eq!((app.input.text.as_str(), app.plan_pick()), ("add retries\nlater", Some("Step two")));
        assert_eq!(app.session.note, "codex is locked");
        hear(&mut app, &tx, answered(Err("again".into())));
        assert_eq!(app.input.text, "add retries\nlater");
    });
}

#[test]
fn a_comment_refused_while_the_approval_stays_is_kept_only_in_its_field() {
    alone("a_comment_refused_while_the_approval_stays_is_kept_only_in_its_field", || {
        let (mut app, tx) = commenting("add retries");
        app.submit_question();
        hear(&mut app, &tx, answered(Err("not now".into())));
        assert_eq!((field(&app), app.input.text.as_str(), app.plan_pick()), (Some("add retries"), "", Some("Step two")));
    });
}

#[test]
fn a_comment_being_written_outlives_the_approval() {
    alone("a_comment_being_written_outlives_the_approval", || {
        let (mut app, tx) = commenting("add retr");
        app.input.set("later");
        closes(&mut app, &tx);
        assert_eq!((app.input.text.as_str(), app.plan_pick()), ("add retr\nlater", Some("Step two")));
    });
}

#[test]
fn picking_another_line_or_closing_the_plan_keeps_what_was_typed() {
    alone("picking_another_line_or_closing_the_plan_keeps_what_was_typed", || {
        let (mut app, _tx) = commenting("add retries");
        click(&mut app, Hit::PlanLine(0));
        assert_eq!((field(&app), app.plan_pick()), (Some("add retries"), Some("Step one")));
        click(&mut app, Hit::PlanClose);
        assert_eq!((field(&app), app.question.on_plan), (None, false), "no field left to send it from as an answer");
        app.question.type_words("");
        assert_eq!(field(&app), Some("add retries"));
    });
}

#[test]
fn a_comment_on_a_plan_that_changed_is_not_sent_as_an_answer() {
    alone("a_comment_on_a_plan_that_changed_is_not_sent_as_an_answer", || {
        let (mut app, _tx) = commenting("add retries");
        gives_plan(&mut app, 2);
        app.submit_question();
        assert!(!app.question.sending);
        assert_eq!((field(&app), app.question.error.as_deref()), (Some("add retries"), Some("The plan changed. Pick its line again")));
    });
}

#[test]
fn an_answer_of_your_own_is_not_made_a_comment_by_a_line_picked_before() {
    alone("an_answer_of_your_own_is_not_made_a_comment_by_a_line_picked_before", || {
        let (mut app, _tx) = app();
        click(&mut app, Hit::PlanLine(1));
        asks(&mut app);
        app.question.type_words("start over");
        app.submit_question();
        assert_eq!((app.plan_sent.is_none(), app.plan_words.as_deref(), app.plan_pick()), (true, None, Some("Step two")));
    });
}

#[test]
fn a_comment_refused_at_once_comes_back_once() {
    alone("a_comment_refused_at_once_comes_back_once", || {
        let (mut app, tx) = app();
        click(&mut app, Hit::PlanStart);
        click(&mut app, Hit::PlanLine(1));
        app.input.set("add retries");
        app.submit();
        assert_eq!((app.input.text.as_str(), app.plan_pick(), app.session.note.as_str()), ("add retries", Some("Step two"), "Start is sent"));
        // thrown away by the person, it stays away
        app.input.clear();
        hear(&mut app, &tx, Msg::SendFailed(0, "offline".into()));
        assert_eq!(app.input.text, "");
        // the same at the approval, where the words stay in their field
        let (mut app, _tx) = commenting("add retries");
        click(&mut app, Hit::PlanStart);
        app.submit_question();
        assert_eq!((field(&app), app.input.text.as_str(), app.plan_pick()), (Some("add retries"), "", Some("Step two")));
        assert_eq!((app.question.sending, app.question.error.as_deref()), (false, Some("Start is sent")));
    });
}

#[test]
fn a_queued_comment_is_not_picked_again_by_another_messages_failure() {
    alone("a_queued_comment_is_not_picked_again_by_another_messages_failure", || {
        let (mut app, tx) = app();
        click(&mut app, Hit::PlanLine(1));
        app.session.busy = true;
        app.input.set("add retries");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        let queued = &app.session.queue[0];
        assert!(matches!(mallee::plan::said(queued), Some(mallee::plan::Said::Comment { line, words: "add retries" }) if line == "Step two"), "{queued}");
        hear(&mut app, &tx, Msg::SendFailed(0, "offline".into()));
        assert_eq!((app.input.text.as_str(), app.plan_pick()), ("", None));
    });
}

/// An opencode that doesn't say its conversation may be in the thread picked: none is started beside it, what was
/// being written stays, and ⌃\ opens its terminal while the note says so.
#[test]
fn an_opencode_that_may_have_the_thread_is_offered_and_no_second_one_started() {
    alone("an_opencode_that_may_have_the_thread_is_offered_and_no_second_one_started", || {
        let here = std::env::current_dir().unwrap().to_string_lossy().into_owned();
        let pane = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "own", "-c", &here, "sleep 60"]);
        tmux(&["set-option", "-p", "-t", &pane, "@mallee_agent", "opencode"]);
        let conv = mallee::readers::Conversation { agent: "opencode", id: "ses_old".into(), cwd: here.clone(), ..Default::default() };
        let (mut app, _tx) = app();
        app.session.root = here.into();
        app.session.heads = vec![mallee::session::head(conv, &[])];
        let picks = |app: &mut App| { app.input.set("not sent yet"); app.take_up("ses_old", false); };
        picks(&mut app);
        let said = app.session.note.clone();
        app.own_screen();
        let opened = app.foreground.take().map(|c| format!("{c:?}"));
        // gone with its note
        picks(&mut app);
        app.session.note = "something else".into();
        let after = app.takes_offer();
        // the one this mallee is starting ahead is closed for it, another mallee's is not
        let conv = app.session.heads[0].conv.clone();
        app.session.warm = Some(Warm::Starting("opencode".into(), String::new(), String::new()));
        let refused = [std::process::id(), 1].map(|pid| {
            tmux(&["set-option", "-p", "-t", &pane, "@mallee_follower", &pid.to_string()]);
            app.offers_terminal(&conv)
        });
        app.session.warm = None;
        // one that says another conversation is no reason
        tmux(&["set-option", "-p", "-t", &pane, "@mallee_session", "ses_other"]);
        let free = !app.offers_terminal(&conv);
        let panes = tmux(&["list-panes", "-a"]).lines().count();
        tmux(&["kill-server"]);
        assert!(said.starts_with("⌃\\ opens the terminal of the opencode that runs here"), "{said}");
        assert_eq!((app.input.text.as_str(), app.session.starting.is_some(), panes), ("not sent yet", false, 1));
        assert!(opened.as_ref().is_some_and(|c| c.contains("mallee-native-")), "{opened:?}");
        assert_eq!((after, free, refused), (None, true, [false, true]));
    });
}

/// Of those that take up one opencode conversation at once, one starts it.
#[test]
fn an_opencode_conversation_is_resumed_once_by_two_at_once() {
    alone("an_opencode_conversation_is_resumed_once_by_two_at_once", || {
        let here = std::env::current_dir().unwrap().to_string_lossy().into_owned();
        tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "own", "-c", &here, "sleep 60"]);
        let resumes = || {
            let _turn = mallee::mux::resuming("opencode", "ses_old", &here, |_| false)?;
            // slow to open: the others look meanwhile
            std::thread::sleep(std::time::Duration::from_millis(300));
            let pane = tmux(&["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", "own:", "-c", &here, "sleep 60"]);
            tmux(&["set-option", "-p", "-t", &pane, "@mallee_agent", "opencode"]);
            Ok::<_, String>(())
        };
        let all: Vec<_> = std::thread::scope(|s| [(); 4].map(|()| s.spawn(resumes)).into_iter().map(|t| t.join().unwrap()).collect());
        tmux(&["kill-server"]);
        assert_eq!(all.iter().filter(|r| r.is_ok()).count(), 1, "{all:?}");
    });
}

/// Another mallee's agent in a pane here, asked for twice: words typed after the first time still hold the change back.
/// And a sub that could not be gone to is not kept from the others, but for one this mallee had.
#[test]
fn a_thread_not_gone_to_takes_no_words_and_is_not_kept() {
    alone("a_thread_not_gone_to_takes_no_words_and_is_not_kept", || {
        let pane = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "own", "sleep 60"]);
        let owner = || tmux(&["show-options", "-pqv", "-t", &pane, "@mallee_follower"]);
        let (mut app, _tx) = app();
        let me = std::process::id().to_string();
        app.session.queue = vec!["it waits".into()];
        app.session.tabs = vec![mallee::sub::Tab { pane: pane.clone(), agent: "codex".into(), name: "docs".into(), ..Default::default() }];
        app.to_tab(0);
        let free = owner();
        tmux(&["set-option", "-p", "-t", &pane, "@mallee_follower", &me]);
        app.to_tab(0);
        let had = owner();
        let mut other = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        tmux(&["set-option", "-p", "-t", &pane, "@mallee_follower", &other.id().to_string()]);
        app.asking = Some(super::Asking { thread: "c2".into(), from: app.session.pane(), typed: true });
        let asks = app.asks_for(&pane, std::path::Path::new("/x"), "c2");
        let typed = app.asking.as_ref().is_some_and(|a| a.typed);
        app.freed("/x".into(), "c2".into(), Ok(()));
        let _ = other.kill();
        let _ = other.wait();
        tmux(&["kill-server"]);
        assert_eq!((free.as_str(), had == me), ("", true));
        assert!(asks && typed);
        assert_eq!((app.session.note.as_str(), app.switch_to.is_none()), ("That thread is free now, open it again", true));
    });
}

#[test]
fn a_mallee_with_something_on_its_way_does_not_end() {
    alone("a_mallee_with_something_on_its_way_does_not_end", || {
        let ends = |with: fn(&mut App)| { let (mut app, _tx) = app(); with(&mut app); app.can_end() };
        assert!(ends(|_| {}));
        assert!(!ends(|a| a.question.sending = true), "an answer");
        assert!(!ends(|a| { a.sending_choice.insert("shop".into()); }), "an answer from the Inbox");
        assert!(!ends(|a| a.queued.push(super::Queued { target: "shop".into(), words: "hi".into(), telling: super::Telling::Look })), "a message queued for another worktree");
        assert!(!ends(|a| a.later = Some(Box::new(|_: &mut App| {}))), "what comes after this frame");
        assert!(!ends(|a| a.new_wt.busy = true), "a worktree being made");
        assert!(!ends(|a| a.auto.push("shop".into())), "answers given for you");
        assert!(!ends(|a| {
            a.input.set("hi");
            assert!(a.can_end(), "a draft is kept");
            a.outgoing = Some((a.draft.take().unwrap(), std::mem::take(&mut a.input)));
        }), "a message");
    });
}

#[test]
fn words_for_an_agent_whose_folder_is_gone_stay_in_the_composer() {
    alone("words_for_an_agent_whose_folder_is_gone_stay_in_the_composer", || {
        let gone = std::env::current_dir().unwrap().join("gone").to_string_lossy().into_owned();
        let why = mallee::mux::folder(&gone).unwrap_err();
        assert!(why.contains(&gone), "{why}");
        // said on the home, to one being started and to the one started as mallee opened
        for warm in [false, true] {
            let (mut app, tx) = app();
            app.session.live.clear();
            app.session.target.lock().unwrap().pane.clear();
            app.session.root = gone.clone().into();
            app.session.warm = warm.then(|| Warm::Starting("codex".into(), String::new(), String::new()));
            app.input.set("fix the save");
            app.submit();
            assert_eq!((app.input.text.as_str(), app.session.starting.is_some()), ("", true));
            hear(&mut app, &tx, if warm { Msg::Warmed(Err(why.clone())) } else { Msg::Started(Err(why.clone())) });
            assert_eq!((app.input.text.as_str(), &app.session.note), ("fix the save", &why), "warm: {warm}");
        }
        // a thread picked with a draft here: the draft and the thread on screen stay
        let (mut app, _tx) = app();
        let conv = mallee::readers::Conversation { agent: "claude", id: "old".into(), cwd: gone.clone(), ..Default::default() };
        app.session.heads = vec![mallee::session::head(conv, &[])];
        app.input.set("not sent yet");
        app.take_up("old", false);
        assert_eq!((app.input.text.as_str(), &app.session.note, app.session.live.len()), ("not sent yet", &why, 1));
        assert!(app.session.starting.is_none());
    });
}

/// The agent ended, another picked: the next message starts that one, and only that one.
#[test]
fn an_agent_picked_once_the_other_ended_has_the_next_message() {
    alone("an_agent_picked_once_the_other_ended_has_the_next_message", || {
        let gone = std::env::current_dir().unwrap().join("gone").to_string_lossy().into_owned();
        for typed in [true, false] {
            let (mut app, tx) = app();
            app.session.clear_turns();
            // (nothing can be started there)
            app.session.root = gone.clone().into();
            app.session.conv = Some(mallee::readers::Conversation { agent: "codex", id: "c1".into(), cwd: gone.clone(), ..Default::default() });
            hear(&mut app, &tx, Msg::Ended(0, String::new()));
            assert!(app.session.disconnected());
            if typed {
                app.input.set("/harness claude");
                app.submit();
            } else {
                app.ribbon = (app.ribbon_agents().iter().position(|a| a == "claude").unwrap(), 0);
                app.take_ribbon();
            }
            assert!(app.session.hand_next.is_some(), "typed: {typed}, {}", app.session.note);
            app.input.set("go on");
            app.submit();
            let s = app.session.starting.as_ref().expect("one starts");
            assert_eq!((s.agent.as_str(), s.words.as_deref(), s.conv.is_none()), ("claude", Some("go on"), true), "typed: {typed}");
            // no second one while it starts
            app.session.hand("pi", None, None);
            app.session.fork(None, None, None, None);
            assert!(app.session.hand_next.is_none());
            // it could not start: the words are back, and the agent shown is the one they would go to
            hear(&mut app, &tx, Msg::Started(Err("not installed".into())));
            assert_eq!((app.input.text.as_str(), app.session.agent.as_str()), ("go on", "codex"));
        }
        // picked, then another thread gone to: that thread's words are its own
        let (mut app, _tx) = app();
        app.session.hand("claude", None, None);
        assert!(app.session.hand_next.is_some());
        app.session.tabs = vec![mallee::sub::Tab { agent: "codex".into(), name: "docs".into(), ..Default::default() }];
        app.to_tab(0);
        assert!(app.session.hand_next.is_none());
    });
}

/// grok's turns have no time. The same words sent again: the old turn, read again as the thread is taken up, is not them.
#[test]
fn an_old_turn_read_again_does_not_take_a_draft_for_sent() {
    alone("an_old_turn_read_again_does_not_take_a_draft_for_sent", || {
        let (mut app, tx) = app();
        app.session.target.lock().unwrap().conversation = "c1".into();
        app.session.sent_after = 8;
        app.input.set("go on");
        let mut draft = None;
        drafts::checkpoint(&mut draft, &app.draft_path(), &app.input).unwrap();
        app.outgoing = Some((draft.unwrap(), std::mem::take(&mut app.input)));
        app.session.clear_turns();
        let asked = |n| Msg::Turns(0, vec![Turn { n, kind: "asked".into(), text: "go on".into(), ..Default::default() }]);
        hear(&mut app, &tx, asked(9));
        assert!(app.outgoing.is_some(), "the only copy went");
        app.session.sent_after = 9;
        hear(&mut app, &tx, asked(10));
        assert!(app.outgoing.is_none());
    });
}
