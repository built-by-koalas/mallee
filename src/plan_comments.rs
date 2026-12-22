//! A comment on the agent's plan, in the terminal app: its words are never lost, doubled, or sent as something else.
//! Each test drives the app's own clicks, keys and messages; what the session would send goes nowhere.

use std::sync::{Arc, Mutex, mpsc};

use mallee::session::{Msg, Target, Warm};
use mallee::types::{Asks, Turn, WindowState};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use super::{App, Hit, drafts, view};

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

pub(super) fn click(app: &mut App, hit: Hit) {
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
        let queued = &app.session.queue[0].words;
        assert!(matches!(mallee::plan::said(queued), Some(mallee::plan::Said::Comment { line, words: "add retries" }) if line == "Step two"), "{queued}");
        hear(&mut app, &tx, Msg::SendFailed(0, "offline".into()));
        assert_eq!((app.input.text.as_str(), app.plan_pick()), ("", None));
    });
}

fn suites(text: &str) -> Asks {
    Asks { prompt: Some(text.into()), text: text.into(), options: ["Unit", "All", "Type something."].map(String::from).into(), ..Default::default() }
}

fn types(app: &mut App, keys: &str) {
    for c in keys.chars() {
        app.key(match c { '\n' => KeyCode::Enter, '\u{8}' => KeyCode::Backspace, c => KeyCode::Char(c) }.into());
    }
}

/// A question on the screen, its card with the keys.
fn drawn(app: &mut App, asks: Asks) {
    app.question.given = true;
    app.question.whole.set(true);
    *app.question.shown.borrow_mut() = Some((app.session.pane(), asks.clone(), 0));
    app.session.state.asks = Some(asks);
}

#[test]
fn what_is_typed_while_an_answer_is_on_its_way_waits_in_the_message_box() {
    alone("what_is_typed_while_an_answer_is_on_its_way_waits_in_the_message_box", || {
        for result in [Ok(Some(1)), Err("codex is locked".to_string())] {
            let (mut app, tx) = app();
            app.input.set("later: ");
            drawn(&mut app, suites("Which suite?"));
            types(&mut app, "1\n");
            assert!(app.question.sending);
            // the ↵ too many and the Backspace leave the draft from before alone
            types(&mut app, "\n\u{8}");
            assert_eq!(app.input.text, "later: ");
            types(&mut app, "2x\u{8} beds\nand corn");
            assert_eq!(app.input.text, "later: 2 beds\nand corn");
            let failed = result.is_err();
            hear(&mut app, &tx, Msg::Answered(0, Box::new(suites("Which suite?")), result));
            assert_eq!((app.question.sending, app.session.state.asks.is_some()), (false, failed));
            assert_eq!((app.input.text.as_str(), app.session.pending.is_none()), ("later: 2 beds\nand corn", true));
        }
    });
}

#[test]
fn a_number_marks_then_moves_or_goes_on_with_the_words_begun() {
    alone("a_number_marks_then_moves_or_goes_on_with_the_words_begun", || {
        let (mut app, _tx) = app();
        app.keys = crate::keys::Keys::from("[questions]\ndown='j'\nup='k'").0;
        drawn(&mut app, suites("Which suite?"));
        types(&mut app, "1j");
        assert_eq!((field(&app), app.question.pick, app.question.digit), (None, Some(1), None));
        types(&mut app, "1 or");
        assert_eq!(field(&app), Some("1 or"));
        app.key(KeyCode::Esc.into());
        // the first number shows what goes with it
        types(&mut app, "2");
        assert_eq!(field(&app), Some("1 or2"));
        assert!(!app.question.sending);
    });
}

#[test]
fn no_key_or_click_answers_a_question_that_was_not_on_the_screen() {
    alone("no_key_or_click_answers_a_question_that_was_not_on_the_screen", || {
        let (mut app, tx) = app();
        drawn(&mut app, suites("Which suite?"));
        types(&mut app, "1\n");
        // the next one comes in the place of the first
        hear(&mut app, &tx, Msg::State(0, WindowState { asks: Some(suites("Delete the old ones?")), ..Default::default() }));
        assert_eq!(app.session.state.asks.as_ref().unwrap().text, "Delete the old ones?");
        types(&mut app, "2\n");
        click(&mut app, Hit::Answer(1));
        click(&mut app, Hit::Submit);
        assert_eq!((app.question.sending, app.question.pick, app.input.text.as_str()), (false, None, "2\n"));
        // drawn by the screen itself, it is answered
        let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        screen.draw(|f| view::draw(&mut app, f)).unwrap();
        assert!(app.question_drawn());
        types(&mut app, "2\n");
        assert!(app.question.sending);
        assert_eq!(app.input.text, "2\n");
        // gone and asked again, it is another
        hear(&mut app, &tx, Msg::State(0, WindowState { working: true, ..Default::default() }));
        assert!(!app.question_drawn());
    });
}

#[test]
fn an_answer_of_your_own_that_failed_or_was_left_is_in_the_message_box_once() {
    alone("an_answer_of_your_own_that_failed_or_was_left_is_in_the_message_box_once", || {
        let start = app;
        let answering = || {
            let (mut app, tx) = start();
            drawn(&mut app, suites("Which suite?"));
            types(&mut app, "only the beds\n");
            assert!(app.question.sending);
            (app, tx)
        };
        let says = |result| Msg::Answered(0, Box::new(suites("Which suite?")), result);
        // its question still up: in its field
        let (mut app, tx) = answering();
        hear(&mut app, &tx, says(Err("no".into())));
        assert_eq!((field(&app), app.input.text.as_str()), (Some("only the beds"), ""));
        // gone meanwhile
        let (mut app, tx) = answering();
        closes(&mut app, &tx);
        assert!(!app.leave_thread() && !app.can_end(), "it is still on its way");
        hear(&mut app, &tx, says(Err("no".into())));
        hear(&mut app, &tx, says(Err("no".into())));
        assert_eq!(app.input.text, "only the beds");
        let (mut app, tx) = answering();
        closes(&mut app, &tx);
        hear(&mut app, &tx, says(Ok(None)));
        assert_eq!(app.input.text, "");
        // the agent ended
        let (mut app, tx) = answering();
        hear(&mut app, &tx, Msg::Ended(0, String::new()));
        hear(&mut app, &tx, says(Err("no".into())));
        assert_eq!(app.input.text, "only the beds");
        // begun, and another thread opened: kept with this one
        let (mut app, _tx) = start();
        drawn(&mut app, suites("Which suite?"));
        types(&mut app, "only the");
        let scope = app.draft_path();
        assert!(app.leave_thread(), "{}", app.session.note);
        let kept = drafts::available(&scope).unwrap();
        assert_eq!((kept.len(), drafts::read(&scope, &kept[0]).unwrap().1.text.as_str()), (1, "only the"));
    });
}

#[test]
fn a_mallee_with_something_on_its_way_does_not_end() {
    alone("a_mallee_with_something_on_its_way_does_not_end", || {
        let ends = |with: fn(&mut App)| { let (mut app, _tx) = app(); with(&mut app); app.can_end() };
        assert!(ends(|_| {}));
        assert!(!ends(|a| a.question.sending = true), "an answer");
        assert!(!ends(|a| { a.sending_choice.insert("shop".into()); }), "an answer from the Inbox");
        assert!(!ends(|a| a.queued.push(super::Queued::new("shop", "hi".into(), super::Telling::Look))), "a message queued for another worktree");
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

/// The screen as 80x24 shows it, each row its words.
fn screen(app: &mut App) -> Vec<String> {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| view::draw(app, f)).unwrap();
    let b = t.backend().buffer();
    (0..24).map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>()).collect()
}

/// An approval of a command of 40 lines.
fn long_approval() -> Asks {
    let command: Vec<String> = (1..=40).map(|n| format!("   rm -rf build/part-{n:02}")).collect();
    Asks { prompt: Some("long".into()), text: format!("Bash command\n\n{}\n\nDo you want to proceed?", command.join("\n")),
        options: ["Yes", "Yes, and don't ask again", "No, and say what to do"].map(String::from).into(), selected: 1, numbered: true, ..Default::default() }
}

#[test]
fn a_yes_to_a_long_command_waits_until_all_of_it_was_on_the_screen() {
    alone("a_yes_to_a_long_command_waits_until_all_of_it_was_on_the_screen", || {
        let (mut app, _tx) = app();
        app.session.state.asks = Some(long_approval());
        app.question.given = true;
        let has = |rows: &[String], words: &str| rows.iter().any(|r| r.contains(words));
        let choices = |rows: &[String]| has(rows, "1  Yes") && has(rows, "2  Yes, and") && has(rows, "3  No, and") && has(rows, "Send to");
        let first = screen(&mut app);
        assert!(choices(&first) && has(&first, "part-01") && !has(&first, "part-40"), "{first:#?}");
        let says = first.iter().position(|r| r.contains("more lines · ") && r.contains("shows all")).unwrap();
        assert!(first[says + 1].contains("1  Yes"), "right over the choices");
        // a yes by its number, by enter and by a click: not sent
        types(&mut app, "1");
        assert!(!app.question.sending && app.question.error.is_some());
        types(&mut app, "\n");
        click(&mut app, Hit::Answer(2));
        click(&mut app, Hit::Submit);
        assert!(!app.question.sending);
        // read to its end, keys coming faster than the screen is drawn pass nothing by; the choices stay where they are
        let mut seen: Vec<String> = first.clone();
        for _ in 0..40 {
            if app.question.whole.get() { break; }
            for _ in 0..3 { app.question_key(KeyCode::PageDown); }
            let now = screen(&mut app);
            assert!(choices(&now), "{now:#?}");
            seen.extend(now);
        }
        for n in 1..=40 { assert!(has(&seen, &format!("part-{n:02}")), "line {n} was never shown"); }
        assert!(app.question.whole.get());
        // back at its top it was still read
        for _ in 0..9 { app.question_key(KeyCode::PageUp); }
        assert!(has(&screen(&mut app), "part-01"));
        assert_eq!(app.session.state.asks.as_ref().unwrap().text, long_approval().text, "only what is drawn is cut");
        types(&mut app, "1\n");
        assert!(app.question.sending);
    });
}

#[test]
fn a_question_that_came_under_something_else_takes_no_answer_before_it_is_drawn() {
    alone("a_question_that_came_under_something_else_takes_no_answer_before_it_is_drawn", || {
        type Way = (&'static str, fn(&mut App), fn(&mut App));
        let ways: [Way; 5] = [
            ("the right sidebar", |a| a.toggle_right(), |a| a.close_right()),
            ("the left sidebar", |a| a.focus_left(), |a| a.left_at = None),
            ("help", |a| a.help = Some(super::Help::default()), |a| a.help = None),
            ("the leader's keys", |a| a.leader = true, |a| a.leader = false),
            ("the stop menu", |a| a.stop = Some(super::stop::Menu::of_no_pane()), |a| a.stop_key(KeyCode::Esc.into())),
        ];
        for (name, open, close) in ways {
            let (mut app, _tx) = app();
            app.cols = 80;
            screen(&mut app);
            open(&mut app);
            screen(&mut app);
            assert!(view::covered(&app, 80), "{name}");
            app.session.state.asks = Some(runs("rm -rf ~"));
            app.question.given = true;
            screen(&mut app);
            // what closes it and the yes come at once, no draw between them
            close(&mut app);
            app.on_agent = true;
            types(&mut app, "1\n");
            assert!(!app.question.sending && app.question.shown.borrow().is_none(), "{name}");
            app.input.clear();
            app.ahead = 0;
            app.question.given = true;
            screen(&mut app);
            types(&mut app, "1\n");
            assert!(app.question.sending, "{name}");
        }
    });
}

#[test]
fn esc_beside_a_review_is_the_questions_while_one_is_up() {
    alone("esc_beside_a_review_is_the_questions_while_one_is_up", || {
        let (mut app, _tx) = app();
        app.review = Some(super::review::Review::kept(std::env::current_dir().unwrap(), "worktree"));
        app.on_agent = true;
        app.session.state.asks = Some(runs("ls"));
        app.question.given = true;
        screen(&mut app);
        app.question.type_words("half a no");
        app.key(KeyCode::Esc.into());
        assert!(app.on_agent && app.question.words.is_none());
        app.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert!(!app.on_agent);
    });
}

#[test]
fn a_no_to_a_long_command_goes_at_once_and_another_command_is_read_anew() {
    alone("a_no_to_a_long_command_goes_at_once_and_another_command_is_read_anew", || {
        let (mut app, _tx) = app();
        app.session.state.asks = Some(long_approval());
        app.question.given = true;
        screen(&mut app);
        app.question.whole.set(true);
        app.session.state.asks.as_mut().unwrap().text.push_str("\n\nNow?");
        screen(&mut app);
        assert!(!app.question.whole.get());
        // its agent's window wider, the same command in fewer rows: read anew, though more rows than it has were read
        let short: String = app.session.state.asks.as_ref().unwrap().text.lines().take(18).collect::<Vec<_>>().join("\n");
        app.question.read.set((app.question.read.get().0, 30));
        app.session.state.asks.as_mut().unwrap().text = short;
        screen(&mut app);
        assert!(!app.question.whole.get() && app.question.read.get().1 < 18);
        types(&mut app, "3\n");
        assert!(app.question.sending);
    });
}

/// An approval of these lines, as claude's box has them.
pub(super) fn runs(command: &str) -> Asks {
    Asks { prompt: Some("runs".into()), text: format!("Bash command\n{command}\nDo you want to proceed?"),
        options: vec!["Yes".into(), "No".into()], selected: 1, numbered: true, ..Default::default() }
}

/// Whether two commands show as two: on rows of their own, or on one with the line's end seen.
pub(super) fn two(rows: &[String]) -> bool {
    rows.iter().any(|r| r.contains("rm -rf ~")) && !rows.iter().any(|r| r.contains("echo rm") || r.contains("echorm"))
        && rows.iter().all(|r| !(r.contains("echo") && r.contains("rm -rf")) || r.contains("echo ⏎ rm -rf ~"))
}

#[test]
fn the_card_shows_a_commands_own_lines_and_marks_the_rows_it_makes() {
    alone("the_card_shows_a_commands_own_lines_and_marks_the_rows_it_makes", || {
        let (mut app, _tx) = app();
        app.session.state.asks = Some(runs("echo\nrm -rf ~"));
        let rows = screen(&mut app);
        assert!(two(&rows) && !rows.iter().any(|r| r.contains('⏎') || r.contains('↪')), "{rows:#?}");
        // a character that hides is spelled out, and the question kept as it came
        app.session.state.asks = Some(runs("echo a\u{202e}b"));
        assert!(screen(&mut app).iter().any(|r| r.contains("echo a\\u{202e}b")));
        assert!(app.session.state.asks.as_ref().unwrap().text.contains('\u{202e}'));
    });
}

#[test]
fn a_sub_that_asks_is_told_on_one_row_with_its_lines_ends_seen() {
    alone("a_sub_that_asks_is_told_on_one_row_with_its_lines_ends_seen", || {
        for width in [80, 160] {
            let (mut app, _tx) = app();
            let main = app.session.pane();
            app.plan_closed = app.session.plan().map(|p| p.key());
            app.session.tabs = vec![mallee::sub::Tab { pane: main, ..tab("codex", "") }, mallee::sub::Tab { said: "echo\nrm -rf ~".into(), ..tab("docs", "asks") }];
            let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 40)).unwrap();
            t.draw(|f| view::draw(&mut app, f)).unwrap();
            let b = t.backend().buffer();
            let rows: Vec<String> = (0..40).map(|y| (0..width).map(|x| b[(x, y)].symbol()).collect()).collect();
            assert!(rows.iter().any(|r| r.contains("echo ⏎ rm")) && !rows.iter().any(|r| r.contains("echo rm")), "{width}: {rows:#?}");
        }
    });
}

fn tab(name: &str, state: &'static str) -> mallee::sub::Tab {
    mallee::sub::Tab { pane: format!("%{name}"), pid: 0, agent: "codex".into(), name: name.into(), children: vec![], task: String::new(), state, doing: String::new(),
        said: String::new(), question: None, model: String::new(), place: String::new(), from: String::new(), thread: String::new() }
}
