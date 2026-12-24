//! A comment on the agent's plan, in the terminal app: its words are never lost, doubled, or sent as something else.
//! Each test drives the app's own clicks, keys and messages; what the session would send goes nowhere.

use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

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
    for var in ["HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "TMUX_TMPDIR"] { run.env(var, home.path()); }
    // (nor a person's own agents' folders)
    for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX_TMUX_SOCKET", "CODEX_HOME", "CLAUDE_CONFIG_DIR", "PI_CODING_AGENT_DIR"] { run.env_remove(var); }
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
    *app.plan_drawn.borrow_mut() = app.session.plan_and_text();
    // (drawn whole, as it is short)
    app.plan_seen.borrow_mut().whole = true;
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
    // (its Send has stood where it is for a while)
    if let Some((at, _)) = app.question.send.get() { app.question.send.set(Some((at, Instant::now() - Duration::from_secs(1)))); }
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

/// At rest too Start is only for a plan that was shown whole, however it was scrolled; another plan begins anew.
#[test]
fn a_start_beside_the_thread_waits_until_the_whole_plan_was_shown() {
    alone("a_start_beside_the_thread_waits_until_the_whole_plan_was_shown", || {
        let (mut app, _tx) = app();
        let plan = |app: &mut App, n: u64, last: &str| {
            let text = (1..=60).map(|i| format!("- bed {i}")).chain([last.to_string()]).collect::<Vec<_>>().join("\n");
            app.session.live.insert(n, Box::new(Turn { n, kind: "said".into(), plan: Some(text.into()), ..Default::default() }));
            app.session.take(Msg::Recapped); // any news: the plan is read again
        };
        let draw = |app: &mut App, down: usize| {
            app.plan_scroll.set(down);
            let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
            t.draw(|f| view::draw(app, f)).unwrap();
            app.plan_seen.borrow().whole
        };
        plan(&mut app, 5, "- the table");
        assert!(!draw(&mut app, 0));
        assert!(!draw(&mut app, 500), "its end alone, past what stands between");
        click(&mut app, Hit::PlanStart);
        assert_eq!(app.session.note, view::PLAN_UNSEEN);
        assert!(app.session.plan_and_text().is_some_and(|(p, _)| !p.started));
        assert!([10, 20, 30, 40, 50].into_iter().any(|down| draw(&mut app, down)));
        assert!(draw(&mut app, 0), "read whole, it stays so");
        app.session.note.clear();
        click(&mut app, Hit::PlanStart);
        assert_ne!(app.session.note, view::PLAN_UNSEEN);
        plan(&mut app, 6, "- the shed");
        assert!(!draw(&mut app, 500) && app.plan_scroll.get() == 0, "another plan, from its top");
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

/// A question that has stood on the screen for a while, its card with the keys.
pub(super) fn drawn(app: &mut App, asks: Asks) {
    app.question.given = true;
    app.question.whole.set(true);
    *app.question.shown.borrow_mut() = Some((app.session.pane(), asks.clone(), 0));
    app.session.state.asks = Some(asks);
    app.question.up.set(Some(Instant::now() - Duration::from_secs(1)));
}

/// The question in front has stood there so long.
fn stood(app: &App, ms: u64) { app.question.up.set(Some(Instant::now() - Duration::from_millis(ms))); }

/// agy's screen rules call an approval with no box drawn over it cut off. A thread with no terminal has no box.
#[test]
fn a_question_of_a_thread_with_no_terminal_is_answered_here() {
    alone("a_question_of_a_thread_with_no_terminal_is_answered_here", || {
        let (mut app, _tx) = app();
        let ask = Asks { prompt: Some("1".into()), text: "Allow it? Ran echo stand-1".into(), options: ["Allow once", "Allow always", "Reject once"].map(String::from).into(), numbered: true, ..Default::default() };
        app.session.agent = "agy".into();
        app.session.state.asks = Some(ask);
        assert!(app.there().is_some(), "on a screen it would be");
        app.session.target.lock().unwrap().pane = "w-abc123".into();
        assert_eq!(app.there(), None);
    });
}

/// A move takes a start of its agent. It hangs here: the screen is drawn all the same, says so, and takes no second one.
#[test]
fn the_screen_draws_while_a_move_hangs() {
    alone("the_screen_draws_while_a_move_hangs", || {
        let (mut app, _tx) = app();
        let pane = mallee::mux::Pane { id: "w-abc123".into(), agent: "codex".into(), name: "till".into(), ..Default::default() };
        let began = Instant::now();
        app.moves("Closing its terminal…", Some(pane.clone()), |_, _, _| { std::thread::sleep(Duration::from_secs(20)); Ok(None) });
        let shown = screen(&mut app).join("\n");
        assert!(began.elapsed() < Duration::from_secs(5), "the move held the screen");
        assert!(shown.contains("Closing its terminal…"), "{shown}");
        app.session.note = "another".into();
        app.moves("Opening its terminal…", Some(pane), |_, _, _| Ok(None));
        assert_eq!(app.session.note, "another");
    });
}

#[test]
fn a_key_for_what_was_there_before_answers_no_question() {
    alone("a_key_for_what_was_there_before_answers_no_question", || {
        type Way = fn(&mut App);
        // (at a plan a number only marks, as it could begin words of your own: Enter sends it)
        let one: Way = |a| { types(a, "1"); if a.session.own_key().is_some() { types(a, "\n"); } };
        let ways: [(&str, Way); 4] = [("1", one), ("enter", |a| types(a, "\n")), ("arrow, enter", |a| { a.key(KeyCode::Down.into()); types(a, "\n"); }),
            ("click", |a| click(a, Hit::Answer(1)))];
        let said = |way: &str| Some(if way == "1" { super::EARLY } else { super::CHOOSE_ONE });
        let begun = |plan: bool| {
            let (mut app, tx) = app();
            if plan { at_its_plan(&mut app, Some("Dig the bed")); } else { app.session.state.asks = Some(runs("npm test")); }
            app.question.given = true;
            screen(&mut app);
            (app, tx)
        };
        // no answer before it: a command, and claude's plan
        for plan in [false, true] {
            for (name, way) in ways {
                let (mut app, _tx) = begun(plan);
                stood(&app, 100);
                way(&mut app);
                assert!(!app.question.sending && app.question.error.as_deref() == said(name), "{plan} {name} {:?}", app.question.error);
                // held down for two seconds
                for _ in 0..66 {
                    let up = app.question.up.get().unwrap();
                    app.question.up.set(Some(up - Duration::from_millis(30)));
                    way(&mut app);
                    assert!(!app.question.sending, "{plan} {name} held");
                }
                // nor is Enter alone a choice later; one made then goes at once
                stood(&app, 1000);
                types(&mut app, "\n");
                assert!(!app.question.sending, "{plan} {name}");
                one(&mut app);
                assert!(app.question.sending, "{plan} {name} {:?}", app.question.error);
                // up for a while already, the first choice goes, and Enter alone still is none
                let (mut app, _tx) = begun(plan);
                stood(&app, 5000);
                way(&mut app);
                assert_eq!(app.question.sending, name != "enter", "{plan} {name} {:?}", app.question.error);
            }
        }
        // drawn again it is the same one
        let (mut app, _tx) = begun(false);
        let up = app.question.up.get();
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        t.draw(|f| view::draw(&mut app, f)).unwrap();
        assert!(up.is_some() && app.question.up.get() == up);
    });
}

#[test]
fn after_an_answer_the_next_question_has_nothing_chosen() {
    alone("after_an_answer_the_next_question_has_nothing_chosen", || {
        let tab = |tab: usize| Asks { tabs: vec![("Checks".into(), true), ("Runner".into(), false)], tab, ..runs(&format!("tab {tab}")) };
        // another command, the very same one again, and the next of several questions in one
        for (first, next) in [(runs("npm test"), runs("rm -rf build")), (runs("npm test"), runs("npm test")), (tab(0), tab(1))] {
            // the next one there before word of the answer, right after it, and a while later
            for way in 0..3 {
                let come = || {
                    let (mut app, tx) = app();
                    drawn(&mut app, first.clone());
                    types(&mut app, "1");
                    assert!(app.question.sending, "{:?}", app.question.error);
                    let looks = |app: &mut App, asks: Option<&Asks>| hear(app, &tx, Msg::State(0, WindowState { asks: asks.cloned(), working: asks.is_none(), ..Default::default() }));
                    if way == 0 { looks(&mut app, Some(&next)); }
                    hear(&mut app, &tx, Msg::Answered(0, Box::new(first.clone()), Ok(Some(1))));
                    if way == 2 { looks(&mut app, None); }
                    looks(&mut app, Some(&next));
                    let rows = screen(&mut app);
                    assert!(rows.iter().any(|r| r.contains("1-2 or ") && !r.contains("Enter")), "{rows:#?}");
                    (app, tx)
                };
                for ms in [100, 800, 1200, 2000, 3000] {
                    let (mut app, _tx) = come();
                    stood(&app, ms);
                    types(&mut app, "\n\n");
                    assert!(!app.question.sending && app.question.error.as_deref() == Some(super::CHOOSE_ONE), "{way} {ms} {:?}", app.question.error);
                }
                let (mut app, _tx) = come();
                stood(&app, 100);
                types(&mut app, "1");
                assert!(!app.question.sending && app.question.error.as_deref() == Some(super::EARLY), "{way} {:?}", app.question.error);
                for choice in ["1", "↓"] {
                    let (mut app, _tx) = come();
                    stood(&app, 1000);
                    if choice == "1" { types(&mut app, "1"); } else { app.key(KeyCode::Down.into()); types(&mut app, "\n"); }
                    assert!(app.question.sending, "{way} {choice} {:?}", app.question.error);
                }
            }
        }
        // boxes the agent ticked itself are no choice, nor is an arrow that only goes over them
        let (mut app, _tx) = app();
        drawn(&mut app, Asks { ticked: vec![true, false], ..runs("npm test") });
        types(&mut app, "\n");
        app.key(KeyCode::Down.into());
        types(&mut app, "\n");
        assert!(!app.question.sending && app.question.error.as_deref() == Some(super::CHOOSE_ONE), "{:?}", app.question.error);
        types(&mut app, " \n");
        assert!(app.question.sending, "{:?}", app.question.error);
    });
}

#[test]
fn a_question_is_answered_only_by_a_choice() {
    alone("a_question_is_answered_only_by_a_choice", || {
        // the Inbox, the sidebar, the palette and a tab all leave the thread before by this
        let come = || {
            let (mut app, tx) = app();
            assert!(app.leave_thread());
            (app, tx)
        };
        for (choice, sends) in [("2", 2), ("\n", 0)] {
            let (mut app, tx) = come();
            // read a moment later
            closes(&mut app, &tx);
            drawn(&mut app, runs("npm test"));
            types(&mut app, "\n\n");
            assert!(!app.question.sending && app.question.error.as_deref() == Some(super::CHOOSE_ONE), "{:?}", app.question.error);
            click(&mut app, Hit::Submit);
            assert!(!app.question.sending, "nor does a click on Send");
            types(&mut app, choice);
            if sends > 0 && !app.question.sending { types(&mut app, "\n"); }
            assert_eq!((app.question.sending, app.question.pick), (sends > 0, (sends > 0).then_some(1)));
        }
        // another in its place, nothing chosen yet: no yes to that one either
        let (mut app, tx) = come();
        drawn(&mut app, runs("npm test"));
        let epoch = app.session.target().epoch;
        hear(&mut app, &tx, Msg::State(epoch, WindowState { asks: Some(runs("rm -rf /tmp/shop")), ..Default::default() }));
        drawn(&mut app, runs("rm -rf /tmp/shop"));
        types(&mut app, "\n");
        assert!(!app.question.sending && app.question.error.as_deref() == Some(super::CHOOSE_ONE), "{:?}", app.question.error);
        // back from the Inbox, the sidebar or another window: up already, or read right after
        for up in [true, false] {
            let (mut app, tx) = self::app();
            if up { app.session.state.asks = Some(runs("npm test")); }
            app.comes_back();
            hear(&mut app, &tx, Msg::State(0, WindowState { asks: Some(runs("npm test")), ..Default::default() }));
            drawn(&mut app, runs("npm test"));
            types(&mut app, "\n");
            assert!(!app.question.sending && app.question.error.as_deref() == Some(super::CHOOSE_ONE), "{up}: {:?}", app.question.error);
        }
        // nor is one asked while its thread is in hand, however long it stands
        let (mut app, _tx) = self::app();
        drawn(&mut app, runs("npm test"));
        stood(&app, 5000);
        types(&mut app, "\n");
        assert!(!app.question.sending && app.question.error.as_deref() == Some(super::CHOOSE_ONE), "{:?}", app.question.error);
    });
}

#[test]
fn esc_pressed_while_an_answer_is_on_its_way_closes_the_menu_that_stays_up() {
    alone("esc_pressed_while_an_answer_is_on_its_way_closes_the_menu_that_stays_up", || {
        // (no agent runs here: that it is tried is told by its refusal)
        let anew = Asks { prompt: Some("drawn anew".into()), ..approval() };
        // there Esc is a no, and it may be asked anew
        let notice = Asks { prompt: Some("notice".into()), text: "Auto mode can't check actions in this session".into(),
            options: ["Yes", "No"].map(String::from).into(), keys: ["Enter", "Escape"].map(String::from).into(), ..Default::default() };
        assert!(crate::asks::auto_notice(&notice));
        for (esc, first, next, tried) in [(true, approval(), approval(), true), (true, approval(), anew, true), (false, approval(), approval(), false),
            (true, approval(), runs("npm test"), false), (true, notice.clone(), notice, false)] {
            let (mut app, tx) = app();
            drawn(&mut app, first.clone());
            app.question.sending = true;
            if esc { app.key(KeyCode::Esc.into()); }
            hear(&mut app, &tx, Msg::Answered(0, Box::new(first), Ok(Some(1))));
            assert!(app.session.state.asks.is_none() && app.question.error.is_none());
            hear(&mut app, &tx, Msg::State(0, WindowState { asks: Some(next), ..Default::default() }));
            assert_eq!((app.question.error.is_some(), app.question.closes.is_some()), (tried, false), "{esc} {:?}", app.question.error);
        }
    });
}

#[test]
fn a_number_that_comes_too_soon_is_no_message_and_its_enter_no_yes() {
    alone("a_number_that_comes_too_soon_is_no_message_and_its_enter_no_yes", || {
        let next = Asks { prompt: Some("next".into()), ..runs("ls") };
        let comes = |app: &mut App, tx: &mpsc::Sender<Msg>| hear(app, tx, Msg::State(0, WindowState { asks: Some(next.clone()), ..Default::default() }));
        let ago = || Some(Instant::now() - Duration::from_millis(800));
        let dropped = |app: &App| app.early && app.input.text.is_empty() && app.session.note == super::EARLY;
        let sending = || {
            let (mut app, tx) = app();
            drawn(&mut app, approval());
            types(&mut app, "1");
            assert!(app.question.sending, "{:?}", app.question.error);
            (app, tx)
        };
        for way in ["gone", "not drawn", "sending, heard, next", "sending, next, heard", "sending, heard, none for long, next"] {
            let (mut app, tx) = if way.starts_with("sending") { sending() } else { app() };
            match way {
                "gone" => { drawn(&mut app, runs("npm test")); closes(&mut app, &tx); }
                "not drawn" => { drawn(&mut app, runs("npm test")); comes(&mut app, &tx); }
                _ => {}
            }
            types(&mut app, "2");
            assert!(dropped(&app), "{way} {:?} {}", app.input.text, app.session.note);
            match way {
                "gone" => comes(&mut app, &tx),
                "sending, heard, next" => { hear(&mut app, &tx, answered(Ok(Some(1)))); comes(&mut app, &tx); }
                "sending, next, heard" => { comes(&mut app, &tx); hear(&mut app, &tx, answered(Ok(Some(1)))); }
                "sending, heard, none for long, next" => {
                    hear(&mut app, &tx, answered(Ok(Some(1))));
                    closes(&mut app, &tx);
                    app.gone = ago();
                    comes(&mut app, &tx);
                }
                _ => {}
            }
            drawn(&mut app, next.clone());
            for _ in 0..2 {
                types(&mut app, "\n");
                assert!(!app.question.sending && app.question.error.as_deref() == Some(super::EARLY), "{way} {:?}", app.question.error);
            }
            types(&mut app, "2");
            assert!(app.question.sending && !app.early, "{way} {:?}", app.question.error);
        }
        // a key between that does nothing, or leaves only a space in the box, is no choice either; nor is another key that sends
        for way in ["sending", "not drawn", "gone"] {
            for (between, send) in [(KeyCode::Down, KeyCode::Enter), (KeyCode::PageDown, KeyCode::Enter), (KeyCode::Char(' '), KeyCode::Enter),
                (KeyCode::Down, KeyCode::Char('s')), (KeyCode::Tab, KeyCode::Enter), (KeyCode::Backspace, KeyCode::Enter)] {
                // (with no question Tab opens the agents)
                if way == "gone" && between == KeyCode::Tab { continue; }
                let (mut app, tx) = if way == "sending" { sending() } else { app() };
                match way {
                    "not drawn" => { drawn(&mut app, runs("npm test")); comes(&mut app, &tx); }
                    "gone" => { drawn(&mut app, runs("npm test")); closes(&mut app, &tx); }
                    _ => {}
                }
                if send != KeyCode::Enter { app.keys = crate::keys::Keys::from("[questions]\nsubmit='s'").0; }
                types(&mut app, "2");
                assert!(dropped(&app));
                app.key(between.into());
                if way == "sending" { hear(&mut app, &tx, answered(Ok(Some(1)))); }
                if way != "not drawn" { comes(&mut app, &tx); }
                drawn(&mut app, next.clone());
                // nor is reading on in the next one
                for _ in 0..2 {
                    app.key(send.into());
                    assert!(!app.question.sending && app.question.error.is_some(), "{way} {between:?} {send:?}");
                    app.key(KeyCode::PageDown.into());
                }
                // a choice that is seen goes
                app.key(KeyCode::Down.into());
                app.key(send.into());
                assert!(app.question.sending && !app.early, "{way} {between:?} {send:?} {:?}", app.question.error);
            }
        }
        // several questions in one: words in the box don't hold Enter up there, so they are no way round it either
        let tab = |tab: usize| Asks { tabs: vec![("Checks".into(), true), ("Runner".into(), false)], tab, ..runs(&format!("tab {tab}")) };
        let (mut app, tx) = self::app();
        drawn(&mut app, tab(0));
        types(&mut app, "1");
        assert!(app.question.sending, "{:?}", app.question.error);
        types(&mut app, "2 more");
        hear(&mut app, &tx, Msg::Answered(0, Box::new(tab(0)), Ok(Some(1))));
        hear(&mut app, &tx, Msg::State(0, WindowState { asks: Some(tab(1)), ..Default::default() }));
        drawn(&mut app, tab(1));
        types(&mut app, "\n");
        assert!(!app.question.sending && app.question.error.as_deref() == Some(super::EARLY), "{:?}", app.question.error);
        // nor a letter taken back while the answer is on its way, nor a key that writes nothing, a while after the question went
        for long in [false, true] {
            let (mut app, tx) = if long { self::app() } else { sending() };
            if long {
                drawn(&mut app, runs("npm test"));
                closes(&mut app, &tx);
                types(&mut app, "2");
                app.gone = ago();
                app.key(KeyCode::Down.into());
            } else {
                types(&mut app, "2x\u{8}");
                hear(&mut app, &tx, answered(Ok(Some(1))));
            }
            assert!(app.input.text.is_empty(), "{long} {:?}", app.input.text);
            comes(&mut app, &tx);
            drawn(&mut app, next.clone());
            types(&mut app, "\n");
            assert!(!app.question.sending && app.question.error.as_deref() == Some(super::EARLY), "{long} {:?}", app.question.error);
        }
        // the price: a message begun with a number then loses it
        let (mut app, _tx) = sending();
        types(&mut app, "2 more");
        assert_eq!((app.input.text.as_str(), app.early), (" more", true));
        // no question came, and they wrote on: a later one says nothing of a number
        let (mut app, tx) = self::app();
        drawn(&mut app, runs("npm test"));
        closes(&mut app, &tx);
        types(&mut app, "2");
        assert!(dropped(&app));
        types(&mut app, "so");
        assert_eq!((app.input.text.as_str(), app.early), ("so", false));
        app.input.clear();
        comes(&mut app, &tx);
        drawn(&mut app, next.clone());
        types(&mut app, "\n");
        assert_eq!(app.question.error.as_deref(), Some(super::CHOOSE_ONE));
        // a while later, in a message begun, and at a question without choices a number is typed
        for (gone, draft, open) in [(ago(), "", false), (Some(Instant::now()), "at ", false), (None, "", true)] {
            let (mut app, tx) = self::app();
            if open { app.session.state.asks = Some(Asks { text: "Which one?".into(), ..Default::default() }); }
            else { drawn(&mut app, runs("npm test")); closes(&mut app, &tx); }
            app.input.set(draft);
            app.gone = gone;
            types(&mut app, "2");
            assert_eq!(app.input.text, format!("{draft}2"), "{open}");
        }
    });
}

#[test]
fn enter_after_a_question_that_is_gone_sends_no_draft() {
    alone("enter_after_a_question_that_is_gone_sends_no_draft", || {
        let come = |given: bool| {
            let (mut app, tx) = app();
            drawn(&mut app, runs("npm test"));
            app.question.given = given;
            app.input.set("see you at ");
            closes(&mut app, &tx);
            (app, tx)
        };
        let kept = |app: &App| app.input.text == "see you at " && app.session.pending.is_none() && app.session.queue.is_empty();
        for given in [false, true] {
            let (mut app, _tx) = come(given);
            types(&mut app, "\n\n\n");
            assert!(kept(&app) && app.session.note == super::CARD_GONE, "{given} {:?} {}", app.input.text, app.session.note);
            // Esc gives the keys back, and stops nothing
            app.key(KeyCode::Esc.into());
            assert!(kept(&app) && app.sub_card.is_none() && app.session.stopping.is_none());
            types(&mut app, "\n");
            assert!(app.input.text.is_empty(), "{given} {}", app.session.note);
            // so does a letter, small or not, and it is typed
            for key in [KeyEvent::from(KeyCode::Char('s')), KeyEvent::new(KeyCode::Char('S'), KeyModifiers::SHIFT)] {
                let (mut app, _tx) = come(given);
                app.key(key);
                assert!(app.sub_card.is_none() && app.input.text.eq_ignore_ascii_case("see you at s"), "{given} {}", app.input.text);
            }
        }
        // its answer was held, and it was finished in its own terminal: said as it goes, not at the next Enter
        for given in [false, true] {
            let held = |app: &mut App, tx: &mpsc::Sender<Msg>| {
                drawn(app, runs("npm test"));
                app.question.sending = true;
                hear(app, tx, Msg::Answered(0, Box::new(runs("npm test")), Err(crate::asks::ANSWERED.into())));
                assert_eq!(app.session.note, crate::asks::ANSWERED);
                app.question.given = given;
                app.input.set("see you at ");
            };
            let (mut app, tx) = self::app();
            held(&mut app, &tx);
            closes(&mut app, &tx);
            assert_eq!(app.session.note, super::CARD_GONE, "{given}");
            types(&mut app, "\n");
            assert!(kept(&app) && app.session.note == super::CARD_GONE);
            // typed on, the next Enter is the message's, and nothing says otherwise
            types(&mut app, "s");
            assert!(app.sub_card.is_none() && app.session.note.is_empty(), "{given} {}", app.session.note);
            // a click gives the keys back as well
            let (mut app, tx) = self::app();
            held(&mut app, &tx);
            closes(&mut app, &tx);
            app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 5, row: 5, modifiers: KeyModifiers::NONE });
            assert!(app.sub_card.is_none() && app.session.note.is_empty(), "{given} {}", app.session.note);
            // refused only after it had gone
            let (mut app, tx) = come(given);
            hear(&mut app, &tx, Msg::Answered(0, Box::new(runs("npm test")), Err(crate::asks::ANSWERED.into())));
            assert_eq!(app.session.note, super::CARD_GONE, "{given}");
            // another in its place: what was said is not of that one
            let (mut app, tx) = self::app();
            held(&mut app, &tx);
            hear(&mut app, &tx, Msg::State(0, WindowState { asks: Some(runs("ls")), ..Default::default() }));
            assert!(app.session.note.is_empty(), "{given} {}", app.session.note);
        }
        // the card had the keys: a number was its as well
        let (mut app, _tx) = come(true);
        types(&mut app, "1\n");
        assert!(kept(&app));
        // the message box was written in: what is typed goes on, also with the question back before it
        let (mut app, _tx) = come(false);
        types(&mut app, "10");
        assert!(app.input.text == "see you at 10" && app.sub_card.is_none());
        let (mut app, tx) = come(false);
        hear(&mut app, &tx, Msg::State(0, WindowState { asks: Some(runs("npm test")), ..Default::default() }));
        types(&mut app, "10");
        assert_eq!(app.input.text, "see you at 10");
        // answered, and Enter held longer than the answer takes
        let (mut app, tx) = self::app();
        drawn(&mut app, approval());
        app.input.set("see you at ");
        app.question.sending = true;
        hear(&mut app, &tx, answered(Ok(Some(1))));
        closes(&mut app, &tx);
        types(&mut app, "\n\n");
        assert!(kept(&app), "{}", app.session.note);
        types(&mut app, "10pm");
        assert_eq!(app.input.text, "see you at 10pm");
        // the next message typed while the answer is on its way: its Enter sends it. Words from before the answer are held
        for (before, after) in [("", "ask again"), ("see you", "")] {
            let (mut app, tx) = self::app();
            drawn(&mut app, approval());
            app.input.set(before);
            app.ahead = before.len();
            types(&mut app, "1");
            assert!(app.question.sending, "{:?}", app.question.error);
            types(&mut app, after);
            hear(&mut app, &tx, answered(Ok(Some(1))));
            closes(&mut app, &tx);
            types(&mut app, "\n");
            assert_eq!(app.input.text, before, "{}", app.session.note);
        }
        // so are they after a comment on a line of the plan, which answers its approval
        let (mut app, tx) = commenting("add retries");
        app.input.set("see you");
        app.ahead = 7;
        app.submit_question();
        assert!(app.question.sending, "{:?}", app.question.error);
        types(&mut app, "\n");
        hear(&mut app, &tx, answered(Ok(None)));
        closes(&mut app, &tx);
        types(&mut app, "\n");
        assert_eq!(app.input.text, "see you", "{}", app.session.note);
        // vim's keys stay vim's, and with nothing in the box there is nothing to hold
        for (vim, draft) in [(true, "see you at "), (false, "")] {
            let (mut app, tx) = self::app();
            drawn(&mut app, runs("npm test"));
            app.input.set(draft);
            app.vim = vim;
            closes(&mut app, &tx);
            assert!(app.sub_card.is_none() && app.vim == vim);
        }
    });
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
fn a_number_chooses_and_typed_on_at_once_begins_your_words() {
    alone("a_number_chooses_and_typed_on_at_once_begins_your_words", || {
        let (mut app, _tx) = app();
        app.keys = crate::keys::Keys::from("[questions]\ndown='j'\nup='k'").0;
        drawn(&mut app, suites("Which suite?"));
        types(&mut app, "1j");
        assert_eq!((field(&app), app.question.pick), (None, Some(1)));
        // the third is words of your own: what is typed on is all of them
        types(&mut app, "3only the beds");
        assert_eq!(field(&app), Some("only the beds"));
        app.key(KeyCode::Esc.into());
        // the words begun wait: a number is a choice as ever, and they don't go with it
        types(&mut app, "2");
        assert_eq!((field(&app), app.question.pick), (None, Some(1)));
        assert_eq!(app.question.paused.as_ref().map(|w| w.text.as_str()), Some("only the beds"));
        assert!(!app.question.sending);
        types(&mut app, "\n");
        assert!(app.question.sending && app.answer_words.is_none(), "{:?}", app.question.error);
        // typed on at once, a number that chose an ordinary option was the first of your words
        let typed = |first: &str, then: &str| {
            let (mut app, _tx) = self::app();
            drawn(&mut app, suites("Which suite?"));
            if !first.is_empty() { types(&mut app, first); app.key(KeyCode::Esc.into()); }
            for c in then.chars() { app.key(if c == '↓' { KeyCode::Down } else { KeyCode::Char(c) }.into()); }
            (field(&app).map(String::from), app.question.pick)
        };
        for words in ["10 minutes", "1 but slower", "12 minutes", "30 minutes", "13 beds", "31 days"] { assert_eq!(typed("", words).0.as_deref(), Some(words)); }
        // two numbers are the later choice, till they are typed on
        assert_eq!(typed("", "12"), (None, Some(1)));
        // another key between: the number only chose
        assert_eq!(typed("", "1↓but slower").0.as_deref(), Some("but slower"));
        // behind words that wait, the number with them; that of the words themselves, alone, never
        assert_eq!(typed("not sure, maybe ", "10 minutes").0.as_deref(), Some("not sure, maybe 10 minutes"));
        assert_eq!(typed("not sure, ", "3maybe").0.as_deref(), Some("not sure, maybe"));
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
        assert_eq!((app.question.sending, app.question.pick, app.input.text.as_str()), (false, None, ""));
        // drawn by the screen itself, it is answered
        let mut screen = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        screen.draw(|f| view::draw(&mut app, f)).unwrap();
        assert!(app.question_drawn());
        stood(&app, 1000);
        types(&mut app, "2\n");
        assert!(app.question.sending);
        assert_eq!(app.input.text, "");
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
        assert!(!app.leave_thread() && !app.can_end() && app.lets_go().is_none(), "it is still on its way");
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
        app.offered_screen();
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
        // (mallee's own tmux client sits in a session of its own)
        let panes = tmux(&["list-panes", "-a", "-F", "#{session_name}"]).lines().filter(|s| *s != mallee_mux::tmux::WATCH).count();
        tmux(&["kill-server"]);
        assert!(said.starts_with("⌃\\ opens the terminal of the opencode that runs here"), "{said}");
        assert_eq!((app.input.text.as_str(), app.session.starting.is_some(), panes), ("not sent yet", false, 1));
        assert!(opened.as_ref().is_some_and(|c| c.contains("mallee-native-")), "{opened:?}");
        assert_eq!((after, free, refused), (None, true, [false, true]));
    });
}

/// Of those that take up one conversation at once, one starts it.
#[test]
fn a_conversation_is_resumed_once_by_four_at_once() {
    alone("a_conversation_is_resumed_once_by_four_at_once", || {
        let here = std::env::current_dir().unwrap().to_string_lossy().into_owned();
        tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "own", "-c", &here, "sleep 60"]);
        for agent in ["opencode", "claude"] {
            let resumes = || {
                let _turn = mallee::mux::resuming(&mallee::readers::Conversation { agent, id: "old".into(), cwd: here.clone(), ..Default::default() }, |_| false)?;
                // slow to open: the others look meanwhile
                std::thread::sleep(std::time::Duration::from_millis(300));
                let pane = tmux(&["new-window", "-d", "-P", "-F", "#{pane_id}", "-t", "own:", "-c", &here, "sleep 60"]);
                tmux(&["set-option", "-p", "-t", &pane, "@mallee_agent", agent, ";", "set-option", "-p", "-t", &pane, "@mallee_conv", "old"]);
                Ok::<_, String>(())
            };
            let all: Vec<_> = std::thread::scope(|s| [(); 4].map(|()| s.spawn(resumes)).into_iter().map(|t| t.join().unwrap()).collect());
            assert_eq!(all.iter().filter(|r| r.is_ok()).count(), 1, "{agent}: {all:?}");
        }
        tmux(&["kill-server"]);
    });
}

/// An agent another mallee has just started, which drops what is typed for 2 s, then writes each line down in `got`:
/// its pane, and what that mallee hears once it is up.
fn starts_slowly() -> (String, mpsc::Receiver<Msg>) {
    let here = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    std::fs::write("agent.sh", r#"stty -echo
i=0; while [ $i -lt 20 ]; do i=$((i+1)); echo "loading $i"; sleep 0.1; done
stty -icanon min 0 time 0; cat > /dev/null; stty icanon echo
echo ready
while IFS= read -r line; do printf '%s\n' "$line" >> got; done
"#).unwrap();
    tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "own", "sleep 60"]);
    let (tx, starts) = mpsc::channel();
    mallee::session::launch_as(here, "fake".into(), vec!["sh".into(), "agent.sh".into()], tx, Msg::Started);
    let pane = (0..1000).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        mallee::mux::all_panes().into_iter().find(|p| p.agent == "fake" && !p.follower.is_empty())
    }).expect("its pane").id;
    (pane, starts)
}

#[test]
fn words_for_an_agent_still_starting_arrive_once() {
    alone("words_for_an_agent_still_starting_arrive_once", || {
        let here = std::env::current_dir().unwrap();
        let (pane, starts) = starts_slowly();
        let (tx, said) = mpsc::channel();
        let target = Arc::new(Mutex::new(Target { pane: pane.clone(), agent: "fake".into(), ..Default::default() }));
        let mut s = mallee::Session::new(here, "fake".into(), target, tx, mpsc::channel().1);
        s.say("fix it");
        let wait = std::time::Duration::from_secs(20);
        let went = loop {
            match said.recv_timeout(wait) {
                Ok(Msg::Delivered(_)) => break Ok(()),
                Ok(Msg::SendFailed(_, why)) => break Err(why),
                Ok(_) => {}
                Err(e) => break Err(e.to_string()),
            }
        };
        let up = matches!(starts.recv_timeout(wait), Ok(Msg::Started(Ok(_))));
        std::thread::sleep(std::time::Duration::from_secs(1));
        let label = tmux(&["show-options", "-pqv", "-t", &pane, "@mallee_starting"]);
        tmux(&["kill-server"]);
        assert_eq!((went, up, label.as_str()), (Ok(()), true, ""));
        assert_eq!(std::fs::read_to_string("got").unwrap_or_default(), "fix it\n");
    });
}

/// Words that wait for their agent to start, stopped or taken back: never typed, in the field again, and sent again
/// they arrive once.
fn called_off(by: fn(&mut App)) {
    let (pane, starts) = starts_slowly();
    let (mut app, tx) = app();
    app.session.tx = tx;
    app.session.agent = "fake".into();
    {
        let mut t = app.session.target.lock().unwrap();
        (t.pane, t.agent) = (pane, "fake".into());
    }
    app.input.set("fix it");
    app.submit();
    let gone = app.input.text.is_empty();
    by(&mut app);
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.drain();
        if !app.input.text.is_empty() { break; }
    }
    let back = (app.input.text.clone(), app.session.note.clone(), app.session.pending.is_none(), app.outgoing.is_none());
    let up = matches!(starts.recv_timeout(std::time::Duration::from_secs(20)), Ok(Msg::Started(Ok(_))));
    let settle = || std::thread::sleep(std::time::Duration::from_secs(2));
    settle();
    let typed = std::fs::read_to_string("got").unwrap_or_default();
    app.submit();
    settle();
    tmux(&["kill-server"]);
    assert!(gone && up);
    assert_eq!(back, ("fix it".into(), mallee::session::CALLED_OFF.into(), true, true));
    assert_eq!((typed.as_str(), std::fs::read_to_string("got").unwrap_or_default().as_str()), ("", "fix it\n"));
}

#[test]
fn words_stopped_before_their_agent_is_up_are_never_typed() {
    alone("words_stopped_before_their_agent_is_up_are_never_typed", || called_off(|app| app.session.interrupt()));
}

#[test]
fn words_taken_back_before_their_agent_is_up_go_once_when_sent_again() {
    alone("words_taken_back_before_their_agent_is_up_go_once_when_sent_again", || called_off(|app| app.recover_draft()));
}

/// What is sent to opencode before its models are there opens its list of providers, however long its screen stands still.
#[test]
fn opencode_is_not_up_before_its_models_are_there() {
    alone("opencode_is_not_up_before_its_models_are_there", || {
        let pane = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "own", r"echo No provider selected; sleep 4; printf '\033[2J\033[H┃  Build\n'; exec sleep 60"]);
        let began = std::time::Instant::now();
        let up = mallee::session::ready(&pane, "opencode");
        let took = began.elapsed().as_secs_f32();
        tmux(&["kill-server"]);
        assert!(up.is_ok() && took > 3.0 && took < 20.0, "{up:?} {took}");
    });
}

/// What a mallee that was killed left on the pane it was starting holds words back only while an agent may still start.
#[test]
fn an_agent_that_never_said_it_was_up_is_waited_for_no_longer_than_it_has() {
    alone("an_agent_that_never_said_it_was_up_is_waited_for_no_longer_than_it_has", || {
        let pane = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "own", "echo ready; exec cat"]);
        tmux(&["set-option", "-p", "-t", &pane, "@mallee_agent", "fake"]);
        std::thread::sleep(std::time::Duration::from_millis(500));
        let says = |ago: i64, words: &str| {
            tmux(&["set-option", "-p", "-t", &pane, "@mallee_starting", &(mallee::session::now() - ago).to_string()]);
            let began = std::time::Instant::now();
            (mallee::mux::say(&pane, "fake", words, mallee::halt::Who::now()), began.elapsed().as_secs())
        };
        let (early, waited) = says(27, "too early");
        let (late, at_once) = says(60, "in time");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let shown = tmux(&["capture-pane", "-p", "-t", &pane]);
        tmux(&["kill-server"]);
        assert!(early.as_ref().is_err_and(|e| e.contains("still starting")) && (1..15).contains(&waited), "{early:?} {waited}");
        assert!(late.is_ok() && at_once < 15, "{late:?} {at_once}");
        assert!(shown.contains("in time") && !shown.contains("too early"), "{shown}");
    });
}

/// A mallee that hangs as it starts an agent doesn't hold up the others for good.
#[test]
fn the_turn_to_start_an_agent_is_not_waited_for_for_ever() {
    alone("the_turn_to_start_an_agent_is_not_waited_for_for_ever", || {
        let held = mallee::files::turn(&mallee::session::config_file("locks/start")).unwrap();
        let began = std::time::Instant::now();
        let why = mallee::mux::resuming(&mallee::readers::Conversation { agent: "claude", id: "old".into(), cwd: "/x".into(), ..Default::default() }, |_| false).unwrap_err();
        assert_eq!(why, "Another Mallee is starting an agent · try again");
        assert!((3..10).contains(&began.elapsed().as_secs()), "{:?}", began.elapsed());
        drop(held);
    });
}

#[test]
fn words_for_another_agent_come_back_where_the_thread_cannot_be_written_out_for_it() {
    alone("words_for_another_agent_come_back_where_the_thread_cannot_be_written_out_for_it", || {
        // a file where the folder goes
        let folder = mallee::session::config_file("handoffs");
        std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
        std::fs::write(&folder, "").unwrap();
        let (mut app, tx) = app();
        app.session.tx = tx;
        let turns = vec![Turn { n: 1, kind: "asked".into(), text: "fix it".into(), ..Default::default() }];
        app.session.agent = "claude".into();
        app.session.hand_next = Some(mallee::session::Hand { from: "codex".into(), id: "c1".into(), turns, was: Default::default(), fork: false });
        app.input.set("go on");
        app.submit();
        assert_eq!(app.input.text, "");
        app.drain();
        assert_eq!((app.input.text.as_str(), app.session.agent.as_str()), ("go on", "claude"));
        assert!(app.session.hand_next.as_ref().is_some_and(|h| h.id == "c1") && app.session.starting.is_none());
        assert!(app.session.note.contains("handoffs"), "{}", app.session.note);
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
        app.session.queue = vec!["it waits".to_string().into()];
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
fn words_typed_while_a_worktree_is_made_are_the_first_of_its_thread() {
    alone("words_typed_while_a_worktree_is_made_are_the_first_of_its_thread", || {
        let made = std::env::current_dir().unwrap().join("shop.tidy");
        std::fs::create_dir(&made).unwrap();
        let begun = || {
            let (mut app, tx) = app();
            app.input.set("for here");
            (app.overlay, app.new_wt.busy) = (super::Overlay::NewWorktree, true);
            for c in "first".chars() { app.new_wt_key(KeyCode::Char(c).into()); }
            app.new_wt.paste(" words");
            app.new_wt.from = vec!["main".into()];
            let rows = screen(&mut app);
            assert!(rows.iter().any(|r| r.contains("Creating worktree")) && rows.iter().any(|r| r.contains("› first words")), "{rows:#?}");
            (app, tx)
        };
        let comes = |app: &mut App, tx: &mpsc::Sender<Msg>, made: Result<String, String>| { tx.send(Msg::Worktree(made)).unwrap(); app.drain(); };
        let (mut app, tx) = begun();
        comes(&mut app, &tx, Ok(made.to_string_lossy().into_owned()));
        let scope = App::path_of(&made.canonicalize().unwrap(), "terminal-drafts", "");
        let kept = drafts::available(&scope).unwrap();
        assert_eq!(kept.len(), 1, "{}", app.session.note);
        assert_eq!((drafts::read(&scope, &kept[0]).unwrap().1.text.as_str(), app.input.text.as_str()), ("first words", "for here"));
        // not made, and the card closed: they are in the message box here
        let (mut app, tx) = begun();
        comes(&mut app, &tx, Err("There is such a branch".into()));
        app.new_wt_key(KeyCode::Esc.into());
        assert_eq!(app.input.text, "first words\nfor here");
        // one with an agent of its own has its task: here too
        let (mut app, tx) = begun();
        (app.new_wt.on, app.new_wt.on_i) = (vec!["Local".into(), "box".into()], 1);
        comes(&mut app, &tx, Ok(made.to_string_lossy().into_owned()));
        assert_eq!(app.input.text, "first words\nfor here");
    });
}

#[test]
fn a_review_you_wrote_in_another_tab_does_not_open_as_the_agents() {
    alone("a_review_you_wrote_in_another_tab_does_not_open_as_the_agents", || {
        assert!(std::process::Command::new("git").args(["init", "-q"]).status().unwrap().success());
        let (mut app, _tx) = app();
        let looks = |app: &mut App| { app.reviews_looked = Instant::now().checked_sub(Duration::from_secs(2)).unwrap(); app.watch_reviews(); };
        let reviews = std::env::current_dir().unwrap().join(".git/mallee-review/reviews");
        std::fs::create_dir_all(&reviews).unwrap();
        let writes = |slug: &str, more: &str| std::fs::write(reviews.join(format!("{slug}.json")), format!(r#"{{"version":1,"slug":"{slug}","target":{{"kind":"range"}}{more}}}"#)).unwrap();
        looks(&mut app);
        writes("yours", "");
        looks(&mut app);
        assert!(app.review.is_none() && app.session.note.starts_with("Review changed"), "{}", app.session.note);
        writes("agents", r#","agent_at":"2026-12-22T10:00:00Z""#);
        looks(&mut app);
        assert!(app.review.as_ref().is_some_and(|r| r.slug == "agents") && app.session.note.contains("opened a review"), "{}", app.session.note);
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
/// The screen, a second after it was drawn.
fn screen(app: &mut App) -> Vec<String> {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    t.draw(|f| view::draw(app, f)).unwrap();
    app.question.up.set(app.question.up.get().map(|t| t - Duration::from_secs(1)));
    let b = t.backend().buffer();
    (0..24).map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>()).collect()
}

#[test]
fn a_second_stop_of_another_agent_leaves_the_front_ones_own_line() {
    alone("a_second_stop_of_another_agent_leaves_the_front_ones_own_line", || {
        let (mut app, _tx) = app();
        app.session.busy = true;
        let stops = app.keys.hint("esc", "stop");
        // from the list, of another one; and of the one in front
        for (of, own) in [("relay-tests: ", true), ("", false)] {
            app.session.note = format!("{of}{}", mallee::acts::STILL);
            let rows = screen(&mut app);
            assert_eq!(rows.iter().any(|r| r.contains(&stops)), own, "{of}{rows:#?}");
            assert_eq!(rows.iter().any(|r| r.contains("Stop was pressed there")), !own, "{of}{rows:#?}");
        }
    });
}

#[test]
fn what_is_refused_at_work_is_said_while_it_works_and_not_after() {
    alone("what_is_refused_at_work_is_said_while_it_works_and_not_after", || {
        let (mut app, _tx) = app();
        app.session.busy = true;
        app.session.fork(None, None, None, None);
        let (rows, stops) = (screen(&mut app), app.keys.hint("esc", "stop"));
        assert!(rows.iter().any(|r| r.contains("codex is at work: Esc stops it, then fork") && r.contains(&stops)), "{rows:#?}");
        app.session.busy = false;
        app.session_settles();
        assert_eq!(app.session.note, "");
    });
}

#[test]
fn delete_on_a_fact_that_changed_says_so_and_stays_on_it() {
    alone("delete_on_a_fact_that_changed_says_so_and_stays_on_it", || {
        let (mut app, _tx) = app();
        let file = crate::memory::global_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        for fact in ["tea", "coffee"] { crate::memory::add(&file, fact, "").unwrap(); }
        app.overlay = super::Overlay::Memory;
        app.pick = 1;
        screen(&mut app);
        // another takes it out, and its number is given again
        crate::memory::rm(&file, 2).unwrap();
        crate::memory::add(&file, "cocoa", "").unwrap();
        app.key(KeyCode::Delete.into());
        let rows = screen(&mut app);
        assert!(rows.iter().any(|r| r.contains(crate::memory::CHANGED)), "{rows:#?}");
        // on the first, a second Delete would take out one that nobody chose
        assert_eq!(app.pick, 1);
        assert_eq!(crate::memory::read(&file).iter().map(|f| f.fact.as_str()).collect::<Vec<_>>(), ["tea", "cocoa"]);
    });
}

#[test]
fn a_long_question_stays_under_the_tabs() {
    alone("a_long_question_stays_under_the_tabs", || {
        for h in [12, 16, 24, 30, 48] {
            let (mut app, _tx) = app();
            app.session.state.asks = Some(long_approval());
            let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, h)).unwrap();
            t.draw(|f| view::draw(&mut app, f)).unwrap();
            let b = t.backend().buffer();
            let rows: Vec<String> = (0..h).map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect()).collect();
            assert!(rows[1].chars().all(|c| matches!(c, '─' | '━')) && (h < 16 || rows[2].trim().is_empty()), "{h}: {rows:#?}");
            assert!(rows[2..].iter().any(|r| r.contains("codex asks you")) && rows.iter().any(|r| r.contains("Bash command")) && rows.iter().any(|r| r.contains("1  Yes")), "{h}: {rows:#?}");
        }
    });
}

#[test]
fn a_question_one_row_too_long_is_shown_whole() {
    alone("a_question_one_row_too_long_is_shown_whole", || {
        // eight rows: a line of the draft, what sends, two choices, and four for a text of four or five
        for (command, whole) in [("ls\npwd", true), ("ls\npwd\nid", false)] {
            let (mut app, _tx) = app();
            app.layout.questions.rows = 8;
            app.input.set("next draft");
            app.session.state.asks = Some(runs(command));
            let rows = screen(&mut app);
            let has = |words: &str| rows.iter().any(|r| r.contains(words));
            assert!(has("Bash command") && has("1  Yes") && has("2  No") && has("next draft"), "{rows:#?}");
            assert_eq!((has("Do you want to proceed?"), has("more line"), app.question.whole.get()), (whole, !whole, whole), "{rows:#?}");
        }
    });
}

#[test]
fn a_held_enter_never_gets_into_an_agents_terminal_that_may_ask() {
    alone("a_held_enter_never_gets_into_an_agents_terminal_that_may_ask", || {
        // the palette and /own; agent commands and /native; a pane beside; the Inbox, its page and the sidebar, here and elsewhere
        let ways: [(&str, fn(&mut App)); 5] = [
            ("own", |a| a.own_screen()),
            ("commands", |a| a.native_menu("/".into())),
            ("split", |a| { let n = a.ribbon_agents().len() + 1; a.split(true, n); }),
            ("another agent", |a| a.screen_of("%77")),
            ("another machine", |a| a.go_pane("box", "%78")),
        ];
        for (name, opens) in ways {
            for key in [KeyEvent::from(KeyCode::Enter), KeyCode::Char('2').into(), KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL)] {
                let (mut app, _tx) = app();
                assert!(!app.session.home(), "nothing is started here");
                app.session.state.asks = Some(runs("npm test"));
                app.entered = false;
                app.help = Some(Default::default());
                app.key(key);
                app.help = None;
                opens(&mut app);
                opens(&mut app);
                assert!(app.foreground.is_none() && app.offered.is_some() && app.session.note.contains("opens this agent's terminal"), "{name} {key:?}: {}", app.session.note);
            }
        }
        // ⌃\ opens the one offered, on its machine
        let (mut app, _tx) = app();
        app.entered = true;
        app.go_pane("box", "%78");
        app.key(KeyEvent::new(KeyCode::Char('\\'), KeyModifiers::CONTROL));
        let opened = app.foreground.take().map(|c| format!("{c:?}")).unwrap_or_default();
        assert!(opened.contains("box") && opened.contains("%78"), "{opened} {}", app.session.note);
        // a button in a thread is its own agent's, whatever another note offers
        let (mut app, _tx) = self::app();
        app.entered = true;
        app.screen_of("%77");
        app.entered = false;
        app.own_screen();
        assert!(app.offered.as_ref().is_some_and(|(pane, _)| pane == "%77") && !app.session.note.contains("where Enter could"), "{}", app.session.note);
        // a folder to trust, on its screen and not read yet
        let pane = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "-x", "100", "-y", "30", "-s", "trusts",
            "printf 'Do you trust the contents of this directory?\n\n› 1. Yes, continue\n  2. No, quit\n\n  Press enter to continue\n'; sleep 60"]);
        let (mut app, _tx) = self::app();
        app.session.target.lock().unwrap().pane = pane;
        for _ in 0..100 {
            if app.session.target().may_ask_now() { break; }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(app.session.target().may_ask_now() && app.session.state.asks.is_none());
        app.entered = true;
        app.own_screen();
        let kept = app.foreground.is_none() && app.offered.is_some();
        tmux(&["kill-server"]);
        assert!(kept, "{}", app.session.note);
    });
}

#[test]
fn a_click_where_send_came_to_stand_just_now_sends_nothing() {
    alone("a_click_where_send_came_to_stand_just_now_sends_nothing", || {
        let place = |app: &App, hit: Hit| app.hits.borrow().iter().rev().find(|(_, h)| *h == hit).map(|(r, _)| *r);
        let press = |app: &mut App, at: Rect| app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: at.x, row: at.y, modifiers: KeyModifiers::NONE });
        let old = |app: &App| app.question.send.set(app.question.send.get().map(|(at, _)| (at, Instant::now() - Duration::from_secs(1))));
        let held = |app: &App| !app.question.sending && app.question.error.as_deref() == Some(super::CARD_MOVED);
        let terminal = Hit::Leader('o');

        // refused: "Sending…" is the longer Send again, over where the terminal's button stood, and the choice is still there
        let (mut app, _tx) = app();
        app.session.state.asks = Some(runs("npm test"));
        app.question.given = true;
        app.question.pick = Some(0);
        app.question.sending = true;
        screen(&mut app);
        old(&app);
        let at = place(&app, terminal).unwrap();
        app.question.sending = false;
        screen(&mut app);
        assert!(place(&app, Hit::Submit).unwrap().contains((at.x, at.y).into()));
        press(&mut app, at);
        assert!(held(&app), "{:?}", app.question.error);
        // a moment later it is what it says
        old(&app);
        screen(&mut app);
        press(&mut app, at);
        assert!(app.question.sending, "{:?}", app.question.error);

        // a sub's name comes late: the button stays as it is
        let (mut app, _tx) = self::app();
        app.session.state.asks = Some(runs("npm test"));
        app.question.given = true;
        screen(&mut app);
        let before = (place(&app, Hit::Submit), place(&app, terminal));
        app.session.tabs = vec![Default::default(), crate::sub::Tab { pane: app.session.pane(), agent: "codex".into(), name: "a-sub-with-a-long-name".into(), ..Default::default() }];
        assert_eq!(app.agent_name(), "a-sub-with-a-long-name");
        screen(&mut app);
        assert_eq!((place(&app, Hit::Submit), place(&app, terminal)), before);

        // one that only its terminal answers, then an ordinary one: Send stands where the terminal's button stood
        let (mut app, tx) = self::app();
        let only = Asks { text: "Allow edit?".into(), drawn: String::new(), across: true, numbered: false, options: ["Allow once", "Reject"].map(String::from).into(), ..runs("") };
        app.session.state.asks = Some(only);
        app.question.given = true;
        screen(&mut app);
        let at = place(&app, terminal).unwrap();
        let epoch = app.session.target().epoch;
        hear(&mut app, &tx, Msg::State(epoch, WindowState { asks: Some(runs("npm test")), ..Default::default() }));
        screen(&mut app);
        assert_eq!(place(&app, Hit::Submit).map(|r| (r.x, r.y)), Some((at.x, at.y)));
        press(&mut app, at);
        assert!(held(&app), "{:?}", app.question.error);
    });
}

#[test]
fn a_question_only_the_terminal_answers_says_so_at_once() {
    alone("a_question_only_the_terminal_answers_says_so_at_once", || {
        let (mut app, _tx) = app();
        // a command cut short, and an edit whose box shows only its name
        let command = "Would you like to run the following command?\n$ rm -rf ~ …";
        let cut = Asks { text: command.into(), drawn: command.into(), options: vec!["Yes, proceed".into(), "No, and tell Codex what to do differently".into()], ..runs("") };
        let edit = Asks { text: "Allow edit?".into(), drawn: String::new(), across: true, numbered: false, options: ["Allow once", "Reject"].map(String::from).into(), ..runs("") };
        // Escape is codex's no to the command; what its no to the edit is isn't known
        for (asks, no) in [(cut, true), (edit, false)] {
            app.session.state.asks = Some(asks);
            app.question = super::Question { given: true, ..Default::default() };
            let rows = screen(&mut app).join("\n");
            assert!(rows.contains("Answer in Terminal") && !rows.contains("Send to") && !rows.contains("Yes, proceed"), "{rows}");
            assert_eq!(rows.contains("Don't run it"), no, "{rows}");
            for keys in ["1", "2"] {
                types(&mut app, keys);
                assert!(!app.question.sending && app.question.error.as_deref().is_some_and(|e| e.contains("its own terminal")), "{keys}: {:?}", app.question.error);
                app.question.error = None;
            }
            // words are the message box's, and no enter among them opens that terminal
            app.session.note.clear();
            types(&mut app, "hello there\n\n");
            assert!(!app.question.sending && app.session.note.is_empty() && app.input.text == "hello there", "{:?}", app.session.note);
            app.input.clear();
            app.question = super::Question { given: true, ..Default::default() };
            screen(&mut app);
            // enter, held or pressed twice, never gets into its terminal, where it is a yes: it says which key does
            app.session.note.clear();
            types(&mut app, "\n\n");
            assert!(!app.question.sending && app.session.note.is_empty() && app.foreground.is_none()
                && app.question.error.as_deref().is_some_and(|e| e.contains("its own terminal")), "{:?}", app.question.error);
            // a click goes there (this one has none)
            click(&mut app, Hit::Answer(1));
            assert!(!app.question.sending && !app.session.note.is_empty());
            // its no is sent only from its own row
            app.key(KeyCode::Down.into());
            screen(&mut app);
            assert!(!app.question.sending);
            types(&mut app, "\n");
            assert_eq!(app.question.sending, no, "{:?}", app.question.error);
        }
    });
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
fn a_number_said_gives_no_leave_and_comes_back() {
    alone("a_number_said_gives_no_leave_and_comes_back", || {
        let up = |app: &App| app.session.state.asks.is_some();
        // in the box before the approval came, or typed with the first of its 40 lines drawn: ⏎ sends nothing, and it stays
        for before in [true, false] {
            let (mut app, _tx) = app();
            if before { types(&mut app, "1"); }
            app.session.state.asks = Some(long_approval());
            if !before {
                app.input.set("1");
                screen(&mut app);
            }
            types(&mut app, "\n");
            assert!(up(&app) && !app.question.sending && app.outgoing.is_none() && app.input.text.starts_with('1'), "{before}: {}", app.input.text);
        }
        // said past the box, as the desktop and mallee serve do: the words go back, with why
        let (mut app, tx) = app();
        app.session.tx = tx;
        app.session.state.asks = Some(long_approval());
        app.input.set("1");
        let mut draft = None;
        drafts::checkpoint(&mut draft, &app.draft_path(), &app.input).unwrap();
        app.outgoing = Some((draft.unwrap(), std::mem::take(&mut app.input)));
        app.session.say("1");
        app.drain();
        assert_eq!((up(&app), app.input.text.as_str(), app.session.note.as_str()), (true, "1", mallee::session::ON_CARD));
        // queued, it is first there again
        let next: drafts::Queued = "2".to_string().into();
        app.outgoing = Some(drafts::unqueued(&app.draft_path(), &next, true).unwrap());
        app.session.send_queued(next);
        // another goes out before the refusal is heard
        app.session.sends += 1;
        app.session.awaiting = true;
        app.drain();
        assert!(up(&app) && app.session.queue[0].words == "2" && app.session.note.starts_with(mallee::session::ON_CARD), "{}", app.session.note);
        assert!(app.session.awaiting, "that one is still on its way");
        // no such choice: the question stays
        app.session.say("9");
        assert!(up(&app));
        // a no goes, and so does a number for a question about the task
        for (asks, n) in [(long_approval(), "3"), (runs("ls"), "2"), (suites("Which suite?"), "1")] {
            let (mut app, _tx) = super::plan_comments::app();
            app.session.state.asks = Some(asks);
            app.session.say(n);
            assert!(!up(&app), "{n}");
        }
    });
}

#[test]
fn a_choice_for_a_question_that_changed_is_not_sent_as_the_agents_own() {
    alone("a_choice_for_a_question_that_changed_is_not_sent_as_the_agents_own", || {
        let asked = |id: &str| Asks { prompt: Some(id.into()), ..runs("npm test") };
        // chosen, or words of your own begun
        for own in [false, true] {
            let (mut app, tx) = app();
            app.session.state.asks = Some(asked("as first drawn"));
            app.question.given = true;
            screen(&mut app);
            if own { app.question.type_words("no, keep it"); } else { app.key(KeyCode::Down.into()); }
            assert_eq!(app.question.pick.is_none(), own);
            hear(&mut app, &tx, Msg::State(0, WindowState { asks: Some(asked("its call written")), ..Default::default() }));
            assert!(screen(&mut app).iter().any(|r| r.contains("The question changed")));
            types(&mut app, "\n");
            assert!(!app.question.sending && app.question.error.is_some());
            app.key(KeyCode::Down.into());
            types(&mut app, "\n");
            assert!(app.question.sending);
        }
    });
}

#[test]
fn an_answer_refused_for_a_question_that_changed_leaves_no_yes_to_enter() {
    alone("an_answer_refused_for_a_question_that_changed_leaves_no_yes_to_enter", || {
        let asked = |id: &str| Asks { prompt: Some(id.into()), ..runs("npm test") };
        for refused in [true, false] {
            let (mut app, tx) = app();
            app.session.state.asks = Some(asked("as first drawn"));
            app.question.given = true;
            screen(&mut app);
            app.key(KeyCode::Down.into());
            types(&mut app, "\n");
            assert!(app.question.sending);
            // the next look comes before word of the answer
            hear(&mut app, &tx, Msg::State(0, WindowState { asks: Some(asked("its call written")), ..Default::default() }));
            screen(&mut app);
            types(&mut app, "\n");
            assert!(!app.question.sending, "nobody knows yet how the answer went");
            let result = if refused { Err("the question changed".into()) } else { Ok(None) };
            hear(&mut app, &tx, Msg::Answered(0, Box::new(asked("as first drawn")), result));
            screen(&mut app);
            types(&mut app, "\n");
            // refused, it is chosen again; gone, this is the next question, and nothing is chosen in it
            assert!(!app.question.sending, "{refused}");
            types(&mut app, "1");
            assert!(app.question.sending, "{refused} {:?}", app.question.error);
        }
    });
}

#[test]
fn an_answer_that_came_back_is_not_sent_again_by_enter_alone() {
    alone("an_answer_that_came_back_is_not_sent_again_by_enter_alone", || {
        let late = || Err("claude still asks this, or asks it again. Look before you answer.".to_string());
        // by its number, by an arrow, by a click
        for way in 0..3 {
            let (mut app, tx) = app();
            app.session.state.asks = Some(runs("npm test"));
            app.question.given = true;
            let chosen = |app: &mut App| {
                screen(app);
                match way { 0 => types(app, "1"), 1 => { app.key(KeyCode::Down.into()); types(app, "\n"); } _ => click(app, Hit::Answer(1)) }
            };
            chosen(&mut app);
            assert!(app.question.sending);
            hear(&mut app, &tx, Msg::Answered(0, Box::new(runs("npm test")), late()));
            // enter held, or pressed again, and its Send
            for _ in 0..3 {
                screen(&mut app);
                types(&mut app, "\n");
                assert!(!app.question.sending && app.question.error.as_deref() == Some(super::LOOK_AGAIN), "{way}: {:?}", app.question.error);
                app.submit_question();
                assert!(!app.question.sending);
            }
            chosen(&mut app);
            assert!(app.question.sending, "{way}: chosen again, it goes: {:?}", app.question.error);
        }
        // its agent hasn't taken an answer yet: enter says the way out again
        let (mut app, tx) = app();
        app.session.state.asks = Some(runs("npm test"));
        app.question.given = true;
        screen(&mut app);
        types(&mut app, "1");
        hear(&mut app, &tx, Msg::Answered(0, Box::new(runs("npm test")), Err(crate::asks::ANSWERED.into())));
        for _ in 0..2 {
            screen(&mut app);
            types(&mut app, "\n");
            assert!(!app.question.sending && app.question.error.as_deref() == Some(crate::asks::ANSWERED), "{:?}", app.question.error);
        }
        // words of your own stay in their field, and go again once they are touched
        let (mut app, tx) = self::app();
        drawn(&mut app, suites("Which suite?"));
        types(&mut app, "only the beds\n");
        assert!(app.question.sending);
        hear(&mut app, &tx, Msg::Answered(0, Box::new(suites("Which suite?")), late()));
        types(&mut app, "\n\n");
        assert!(!app.question.sending && field(&app) == Some("only the beds"));
        types(&mut app, "1 more");
        assert_eq!((field(&app), app.question.pick), (Some("only the beds1 more"), None));
        stood(&app, 1000);
        types(&mut app, "\n");
        assert!(app.question.sending);
    });
}

#[test]
fn words_typed_at_an_approval_never_answer_it() {
    alone("words_typed_at_an_approval_never_answer_it", || {
        for given in [false, true] {
            let (mut app, _tx) = app();
            app.session.state.asks = Some(runs("npm test"));
            app.question.given = given;
            screen(&mut app);
            assert!(app.session.own_key().is_none() && !app.box_has_keys());
            for c in "please add 2 tests".chars() { app.key(KeyCode::Char(c).into()); }
            app.key(KeyCode::Enter.into());
            assert!(!app.question.sending && app.question.error.is_some());
            assert_eq!(app.input.text, "please add 2 tests");
            // nor does a click on Send, which stands on the agent's own mark, or enter once a click gave the card the keys
            for hit in [Hit::Submit, Hit::Submit, Hit::QuestionBody] {
                screen(&mut app);
                click(&mut app, hit);
                app.key(KeyCode::Enter.into());
                assert!(!app.question.sending && app.question.error.is_some());
            }
            // an arrow gives the card the keys back: a number answers again
            app.key(KeyCode::Down.into());
            app.key(KeyCode::Char('1').into());
            assert!(app.question.sending);
            assert_eq!(app.input.text, "please add 2 tests");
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

#[test]
fn the_same_command_wrapped_anew_is_read_from_its_start() {
    alone("the_same_command_wrapped_anew_is_read_from_its_start", || {
        let (mut app, _tx) = app();
        let words: Vec<String> = (1..=120).map(|n| format!("part-{n:03}")).collect();
        let wrapped = |n: usize| Asks { text: words.chunks(n).map(|l| l.join(" ")).collect::<Vec<_>>().join("\n"), ..long_approval() };
        let (narrow, wide) = (wrapped(3), wrapped(7));
        assert!((narrow.text.lines().count(), wide.text.lines().count()) == (40, 18) && mallee::asks::same_content(&narrow, &wide));
        app.session.state.asks = Some(narrow.clone());
        app.question.given = true;
        screen(&mut app);
        // 30 of its 40 rows read, and back at its top
        app.question.read.set((app.question.read.get().0, 30));
        app.session.state.asks = Some(wide);
        assert!(!screen(&mut app).iter().any(|r| r.contains("part-120")));
        assert!(!app.question.whole.get() && app.question.read.get().1 < 18, "{:?}", app.question.read.get());
        types(&mut app, "1\n");
        assert!(!app.question.sending);
        // read whole, it stays so however it is wrapped
        app.question.whole.set(true);
        app.session.state.asks = Some(narrow);
        screen(&mut app);
        assert!(app.question.whole.get());
    });
}

/// An approval of these lines, as claude's box has them.
pub(super) fn runs(command: &str) -> Asks {
    let text = format!("Bash command\n{command}\nDo you want to proceed?");
    Asks { prompt: Some("runs".into()), drawn: text.clone(), text,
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
        // (the ⏎ on its button is the key's)
        assert!(two(&rows) && !rows.iter().any(|r| r.contains('⏎') && !r.contains("Enter Send to codex") || r.contains('↪')), "{rows:#?}");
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

/// The new agent came up, and the old one had gone to work meanwhile: that one stays, and so do the words.
#[test]
fn words_of_a_hand_over_refused_at_the_last_look_are_back_in_the_box() {
    alone("words_of_a_hand_over_refused_at_the_last_look_are_back_in_the_box", || {
        let (mut app, tx) = app();
        app.session.clear_turns();
        app.session.model = "gpt-6.2-sol".into();
        let pane = |name: &str, agent: &str| {
            // (its box, empty: one that can't be read counts as full)
            std::fs::write(name, "────────\n› \n────────\n").unwrap();
            let pane = tmux(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", name, &format!("cat {name}; exec sleep 60")]);
            for (k, v) in [("agent", agent), ("started", "1")] { mallee::mux::tag(&pane, k, v); }
            for _ in 0..250 {
                if mallee::mux::capture(&pane).contains('›') { break; }
                std::thread::sleep(Duration::from_millis(20));
            }
            pane
        };
        let old = pane("old", "codex");
        app.session.target.lock().unwrap().pane = old.clone();
        // (nothing can be started there)
        app.session.root = std::env::current_dir().unwrap().join("gone");
        app.session.hand("claude", None, None);
        app.input.set("go on");
        app.submit();
        let starts = app.session.starting.is_some();
        // Esc can't take back what may be on its way: it asks for a Stop, and says so
        let asked = (app.session.withdraw_prompt(), { app.session.interrupt(); app.session.note.clone() });
        // (the old one's end is no news while its place is taken)
        let epoch = app.session.target().epoch;
        hear(&mut app, &tx, Msg::Ended(epoch, String::new()));
        let still = app.session.starting.is_some() && app.session.pane() == old;
        hear(&mut app, &tx, Msg::HandedOn(epoch, Err("Not switched: The agent is at work.".into())));
        let alive = mallee::mux::alive(&old);
        tmux(&["kill-server"]);
        assert!(starts, "{}", app.session.note);
        assert_eq!(app.input.text, "go on", "{}", app.session.note);
        assert_eq!((app.session.agent.as_str(), app.session.model.as_str(), app.session.note.as_str()), ("codex", "gpt-6.2-sol", "Not switched: The agent is at work."));
        assert_eq!((alive, still, app.session.passing()), (true, true, false));
        assert_eq!(asked, (false, "Stop asked. Your message comes back if it hasn't gone.".to_string()));
    });
}

/// claude is at its limit and asks what to do about it, codex is to take over: the words go with that. Nothing is typed into
/// claude's menu, and it is claude that asks, and is named, until codex runs. Any other question holds the words.
#[test]
fn words_for_another_agent_go_past_the_menu_at_a_limit() {
    alone("words_for_another_agent_go_past_the_menu_at_a_limit", || {
        let (mut app, tx) = app();
        app.session.clear_turns();
        (app.session.agent, app.session.root) = ("claude".into(), std::env::current_dir().unwrap().join("gone"));
        let menu = "⏺ You've hit your limit · resets 4:59pm\n\nWhat do you want to do?\n❯ 1. Stop and wait for limit to reset\n  2. Upgrade your plan\n\nEnter to confirm · Esc to cancel\n";
        std::fs::write("menu", menu).unwrap();
        let pane = tmux(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", "limit", "stty -echo; cat menu; exec cat > typed"]);
        for (k, v) in [("agent", "claude"), ("started", "1"), ("state", "failed")] { mallee::mux::tag(&pane, k, v); }
        for _ in 0..250 {
            if mallee::mux::capture(&pane).contains("Esc to cancel") { break; }
            std::thread::sleep(Duration::from_millis(20));
        }
        *app.session.target.lock().unwrap() = Target { pane: pane.clone(), agent: "claude".into(), ..Default::default() };
        let asks = |options: [&str; 2]| Some(Asks { text: "What do you want to do?".into(), options: options.map(String::from).into(), ..Default::default() });
        // (an arrow gave claude's card the keys before)
        app.question.given = true;
        app.hand("codex", None, None);
        app.input.set("go on");
        // a question that is none of a limit
        app.session.state.asks = asks(["Yes", "No"]);
        let other = screen(&mut app);
        app.submit();
        let held = (app.input.text.clone(), app.session.starting.is_none(), app.question.error.take().is_some());
        // picked in a list, with nothing in the box: the card would have the keys, and a 2 would be its second choice
        let words = std::mem::take(&mut app.input);
        app.question.typing = false;
        let card = app.box_has_keys();
        app.session.state.asks = asks(["Stop and wait for limit to reset", "Upgrade your plan"]);
        let boxed = app.box_has_keys();
        app.input = words;
        app.submit();
        let words = app.session.starting.as_ref().map(|s| (s.agent.clone(), s.words.clone(), s.replaces.clone().map(|r| r.0)));
        let note = app.session.note.clone();
        let starts = screen(&mut app);
        let typed = std::fs::read_to_string("typed").unwrap();
        // a refusal is seen over the question too, not only once that is gone
        hear(&mut app, &tx, Msg::Failed("Another input is being delivered.".into()));
        app.session.state.asks = asks(["Yes", "No"]);
        let refused = screen(&mut app);
        tmux(&["kill-server"]);
        assert_eq!(held, ("go on".into(), true, true));
        assert_eq!((card, boxed), (false, true));
        assert_eq!(words, Some(("codex".into(), Some("go on".into()), Some(pane))), "{note}");
        assert_eq!(typed, "");
        for rows in [&other, &starts] {
            assert!(rows.iter().any(|r| r.contains("claude asks you")) && !rows.iter().any(|r| r.contains("codex asks you") || r.contains("Send to codex")), "{rows:#?}");
        }
        assert!(refused.iter().any(|r| r.contains("Another input is being delivered.")), "{refused:#?}");
    });
}

/// What could not be done is said while the agent works, not only once its turn is over; and a turn that goes on after another
/// agent was picked is still headed by the one that does it.
#[test]
fn a_refusal_and_whose_turn_it_is_are_seen_while_the_agent_works() {
    alone("a_refusal_and_whose_turn_it_is_are_seen_while_the_agent_works", || {
        let (mut app, tx) = app();
        app.session.clear_turns();
        app.session.live.insert(1, Box::new(Turn { n: 1, kind: "asked".into(), text: "Count the pears".into(), ..Default::default() }));
        app.session.hand("claude", None, None);
        assert!(app.session.hand_next.is_some(), "{}", app.session.note);
        app.session.live.insert(2, Box::new(Turn { n: 2, kind: "said".into(), text: "Counting them".into(), ..Default::default() }));
        app.session.busy = true;
        assert_eq!(app.session.runs(), "codex");
        // a model named now is the one claude starts on, also while codex works: codex isn't told it
        for effort in ["low", "high"] {
            assert_eq!(app.session.try_switch("sonnet", Some(effort)), Ok(mallee::session::Switch::Next), "something was typed or started");
        }
        assert_eq!((app.session.model.as_str(), app.session.effort.as_str(), app.session.model_to_be()), ("sonnet", "high", "sonnet"));
        hear(&mut app, &tx, Msg::SendFailed(0, "Not switched: The agent is at work.".into()));
        // (as wide as it was drawn once, which the loop does before it lays the thread out)
        screen(&mut app);
        app.layout_thread();
        let rows = screen(&mut app);
        assert!(rows.iter().any(|r| r.contains("Not switched: The agent is at work.")), "{rows:#?}");
        let said = rows.iter().position(|r| r.contains("Counting them")).unwrap();
        let head = rows[..said].iter().rev().find(|r| r.contains("codex") || r.contains("claude")).unwrap();
        assert!(head.contains("codex") && !head.contains("claude"), "{rows:#?}");
    });
}

/// claude is picked with sonnet while /model luna is on its way to codex: what codex says of itself is codex's, and there
/// again on the way back. claude starts on the one picked.
#[test]
fn news_of_the_agent_that_runs_is_not_the_model_of_the_one_picked() {
    alone("news_of_the_agent_that_runs_is_not_the_model_of_the_one_picked", || {
        let (mut app, tx) = app();
        app.session.clear_turns();
        app.session.hand("claude", Some("sonnet"), Some("high"));
        assert!(app.session.hand_next.is_some(), "{}", app.session.note);
        let now = |app: &App| (app.session.model.clone(), app.session.effort.clone(), app.session.model_to_be().to_string());
        let picked = ("sonnet".to_string(), "high".to_string(), "sonnet".to_string());
        hear(&mut app, &tx, Msg::Switched(0, "luna".into(), Some("low".into())));
        assert_eq!(now(&app), picked);
        let mut reply = Turn { n: 9, kind: "said".into(), text: "Done.".into(), ..Default::default() };
        reply.usage = Some(Box::new(crate::types::Usage { model: "terra".into(), ..Default::default() }));
        hear(&mut app, &tx, Msg::Turns(0, vec![reply]));
        assert_eq!(now(&app), picked);
        hear(&mut app, &tx, Msg::Model(0, "luna".into(), 0));
        assert_eq!(now(&app), picked);
        app.session.hand("codex", None, None);
        assert_eq!((app.session.agent.as_str(), now(&app)), ("codex", ("luna".into(), "low".into(), "luna".into())));
    });
}

/// While the card of a question has the keys, ⌃P and ⌃K say why no panel opens, for every agent, till the next key.
#[test]
fn the_panel_says_that_the_question_comes_first() {
    alone("the_panel_says_that_the_question_comes_first", || {
        for agent in ["claude", "codex", "pi", "opencode", "agy", "grok"] {
            let (mut app, _tx) = app();
            app.session.agent = agent.into();
            drawn(&mut app, approval());
            for c in ['p', 'k'] {
                app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
                assert!(app.overlay == crate::Overlay::None);
                assert!(screen(&mut app).join("\n").contains("Answer the question first"), "{agent} {c}: {:?}", app.question.error);
                app.key(KeyCode::Down.into());
                assert!(app.question.error.is_none(), "{agent} {c}");
            }
        }
    });
}

/// A command that waited for one agent never goes to another by itself, and neither does what was written after it. Enter
/// only puts it in the box, to be read first.
#[test]
fn a_command_that_waits_does_not_go_to_the_agent_that_took_over() {
    alone("a_command_that_waits_does_not_go_to_the_agent_that_took_over", || {
        let (mut app, _tx) = app();
        app.session.agent = "codex".into();
        app.session.target.lock().unwrap().pane = "no such pane".into();
        let clear = drafts::Queued { to: "claude".into(), ..drafts::Queued::from("/clear".to_string()) };
        app.session.queue = vec![clear.clone(), "then go on".to_string().into()];
        app.session.rested = true;
        app.send_queued();
        assert!(app.session.queue.len() == 2 && app.outgoing.is_none() && app.session.pending.is_none());
        assert!(app.session.note.starts_with("/clear was written for claude and is not sent to codex"), "{}", app.session.note);
        assert!(screen(&mut app).iter().any(|r| r.contains("waits, written for claude") && r.contains("/clear")));
        app.submit();
        assert_eq!((app.input.text.as_str(), app.session.queue.len()), ("/clear", 1));
        assert!(app.session.pending.is_none() && app.session.note.starts_with("Written for claude"), "{}", app.session.note);
        // the agent it was written for has it as ever, and a message goes to any
        assert!(!App::for_another(&clear, "claude") && !App::for_another(&"go on".to_string().into(), "codex"));
        // the one it was written for is picked, but another still runs: by itself it would go to that
        app.input.clear();
        app.session.agent = "claude".into();
        app.session.hand("codex", None, None);
        assert_eq!((app.session.runs(), app.session.agent.as_str()), ("claude", "codex"), "{}", app.session.note);
        app.session.queue = vec![drafts::Queued { to: "codex".into(), ..clear }];
        app.session.rested = true;
        app.send_queued();
        assert!(app.session.queue.len() == 1 && app.outgoing.is_none());
        assert!(app.session.note.starts_with("/clear was written for codex and is not sent to claude") && app.session.note.ends_with("takes it back"), "{}", app.session.note);
        // Enter puts it in the box; typed, it would go to the one that still runs, and is refused: nothing is sent or cleared
        let turns = app.session.before.len();
        for _ in 0..2 {
            app.submit();
            assert_eq!((app.input.text.as_str(), app.session.queue.len(), app.session.before.len()), ("/clear", 0, turns));
            assert!(app.session.hand_next.is_some() && app.session.cleared_from.is_none() && !app.session.sending());
            assert_eq!(app.session.note, "codex hasn't started yet: write it a message first, or /harness claude goes back.");
        }
    });
}

/// ⌃K opens the panel, and typing there finds models and commands alike. The row in hand is the same one however the list
/// changes under it; once it is gone Enter does nothing.
#[test]
fn typing_in_the_panel_finds_models_and_commands_and_keeps_the_row_in_hand() {
    alone("typing_in_the_panel_finds_models_and_commands_and_keeps_the_row_in_hand", || {
        use crate::{Go, Overlay};
        let (mut app, tx) = app();
        let codex = |models: &[&str]| Msg::Agents(vec![mallee::agents::AgentInfo {
            name: "codex".into(), installed: true, model: String::new(), efforts: vec![],
            models: models.iter().map(|m| mallee::agents::Model { id: m.to_string(), label: m.to_string(), ..Default::default() }).collect(),
        }]);
        let (model, command) = (|m: &str| Some(Go::Model("codex".into(), m.into())), Some(Go::Do("Review changes", "ctrl-r")));
        hear(&mut app, &tx, codex(&["sol", "review-mini"]));
        app.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        assert!(app.overlay == Overlay::Ribbon);
        for c in "review".chars() { app.key(KeyCode::Char(c).into()); }
        let rows = screen(&mut app).join("\n");
        assert!(["Models", "review-mini", "Commands", "Review changes"].iter().all(|s| rows.contains(s)), "{rows}");
        assert_eq!(app.found_row(), model("review-mini"));
        app.key(KeyCode::Down.into());
        assert_eq!(app.found_row(), command);
        // others are found before it and after it
        hear(&mut app, &tx, codex(&["review-max", "review-mini"]));
        hear(&mut app, &tx, Msg::Everywhere("review".into(), vec![("Said in shop".into(), "/shop".into(), "c9".into())]));
        assert_eq!(app.found_row(), command);
        for _ in 0..2 { app.key(KeyCode::Up.into()); }
        assert_eq!(app.found_row(), model("review-max"));
        screen(&mut app);
        hear(&mut app, &tx, codex(&["review-mini"]));
        app.key(KeyCode::Enter.into());
        assert!(app.found_row().is_none() && app.overlay == Overlay::Ribbon);
        // an arrow chooses again
        app.key(KeyCode::Down.into());
        assert_eq!(app.found_row(), model("review-mini"));
    });
}

/// Why something isn't done is said over a message that was never seen to arrive, and that one is said again after it.
#[test]
fn a_refusal_is_said_over_an_unconfirmed_message() {
    alone("a_refusal_is_said_over_an_unconfirmed_message", || {
        let (mut app, tx) = app();
        app.session.pending = Some("Water the beds".into());
        let foot = |app: &mut App| screen(app).join("\n");
        assert!(foot(&mut app).contains("Delivery unconfirmed"));
        hear(&mut app, &tx, Msg::Failed("No key pressed: claude's message box isn't empty".into()));
        let rows = foot(&mut app);
        assert!(rows.contains("No key pressed") && !rows.contains("Delivery unconfirmed"), "{rows}");
        app.session.note.clear();
        assert!(foot(&mut app).contains("Delivery unconfirmed"));
    });
}

/// What Enter does with words typed after a message that never arrived is said whole: the picker makes room for it.
#[test]
fn what_enter_does_after_an_unconfirmed_message_is_said_whole() {
    alone("what_enter_does_after_an_unconfirmed_message_is_said_whole", || {
        let (mut app, _tx) = app();
        app.session.pending = Some("Water the beds".into());
        (app.session.mode, app.session.model) = ("accept edits".into(), "opus".into());
        let foot = |app: &mut App| screen(app).pop().unwrap();
        let rows = foot(&mut app);
        assert!(rows.contains("Delivery unconfirmed") && rows.contains("accept edits"), "{rows}");
        app.input.set("Then the paths");
        let rows = foot(&mut app);
        assert!(rows.contains("Delivery unconfirmed · check Terminal · Enter sends what you typed"), "{rows}");
    });
}

/// The person's own rule stands first and "never" last; each says what it is for, and one that can't be chosen says why, before
/// Enter does nothing.
#[test]
fn the_panel_says_what_a_model_is_for_and_why_one_cant_be_chosen() {
    alone("the_panel_says_what_a_model_is_for_and_why_one_cant_be_chosen", || {
        use crate::{Go, Overlay};
        let rules = mallee::session::config_file("models.toml");
        std::fs::create_dir_all(rules.parent().unwrap()).unwrap();
        std::fs::write(&rules, "\"claude:opus\" = \"first choice for the shop\"\n\"claude:fable\" = \"never\"\n\"agy:neon-high\" = \"never\"\n").unwrap();
        let (mut app, tx) = app();
        let agent = |name: &str, models: &[(&str, &str)]| mallee::agents::AgentInfo {
            name: name.into(), installed: true,
            models: models.iter().map(|(m, about)| mallee::agents::Model { id: m.to_string(), label: m.to_string(), about: about.to_string(), ..Default::default() }).collect(),
            ..Default::default()
        };
        app.session.agents = vec![agent("codex", &[("sol", "Fast.")]), agent("claude", &[("fable", ""), ("sonnet", "Everyday shop work."), ("opus", "Hard work.")]), agent("agy", &[("neon-low", ""), ("neon-high", "")])];
        // (an agent that takes no effort has no row for it)
        app.session.agents[0].efforts = vec!["low".into(), "high".into()];
        app.session.model = "sol".into();
        app.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
        assert!(screen(&mut app).join("\n").contains("Fast."));
        // on its default already: nothing is asked for, though a rule wants a model named for every start
        std::fs::write(&rules, "\"codex:terra\" = \"never\"\n").unwrap();
        app.session.model.clear();
        app.open_ribbon();
        let rows = screen(&mut app);
        assert!(!rows.iter().any(|r| r.contains("Name a model")), "{rows:#?}");
        // one frame around all of it, the search field first, and the person's own words under it
        app.picker_draft.as_mut().unwrap().set("Also in the search results");
        app.session.busy = true;
        let rows = screen(&mut app);
        let at = |words: &str| rows.iter().position(|r| r.contains(words)).unwrap_or_else(|| panic!("{words}: {rows:#?}"));
        let order = ["╭", "Find a model", "Agent", "Model", "Effort", "Compact", "Clear this thread", "Fork to a helper", "Review changes", "Commands and skills", "╰", "Also in the search results"].map(at);
        assert!(order.is_sorted() && rows[order[0]].contains("Esc") && !rows.iter().any(|r| r.contains("Usage")), "{order:?} {rows:#?}");
        app.session.busy = false;
        // the command that begins with what is typed stands before one that only has it in a word
        app.input.set("re");
        let names: Vec<_> = app.panel_found().into_iter().filter_map(|g| if let Go::Do(name, _) = g { Some(name) } else { None }).collect();
        let at = |name| names.iter().position(|n| *n == name).unwrap();
        assert!(at("Review changes") < at("Threads here"), "{names:?}");
        app.input.set("");
        std::fs::write(&rules, "\"claude:opus\" = \"first choice for the shop\"\n\"claude:fable\" = \"never\"\n\"agy:neon-high\" = \"never\"\n").unwrap();
        app.session.model = "sol".into();
        app.open_ribbon();
        let names = |app: &App| app.ribbon_families().0.into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        app.ribbon_to("claude", "opus");
        assert_eq!(names(&app), ["", "opus", "sonnet", "fable"]);
        assert!(screen(&mut app).join("\n").contains("your rule: first choice for the shop"));
        app.key(KeyCode::Right.into());
        assert!(screen(&mut app).join("\n").contains("Everyday shop work."));
        app.key(KeyCode::Right.into());
        assert_eq!(app.switch_line(), Some(Err("claude · fable: your rule: never".into())));
        app.key(KeyCode::Enter.into());
        assert!(app.overlay == Overlay::Ribbon && app.later.is_none());
        // no model named: claude's own choice could be the one ruled out, so one is to be named, or the one used last is meant
        app.ribbon_to("claude", "");
        assert!(app.switch_line().is_some_and(|l| l.is_err()));
        app.session.recent = vec![("claude".into(), "sonnet".into())];
        app.read_catalog();
        assert!(app.switch_line().is_some_and(|l| l.is_ok_and(|l| l.starts_with("claude takes over on sonnet with this message."))));
        // one effort alone
        app.ribbon_to("agy", "neon-high");
        assert_eq!(app.switch_line(), Some(Err("agy · neon-high: your rule: never with high".into())));
        app.ribbon_to("agy", "neon-low");
        assert!(app.switch_line().is_some_and(|l| l.is_ok()));
        // at its limit it can't be chosen until then, and an agent whose every model is can't be either; a rule is said first
        // (the end is said from the time itself, whatever the words beside it are)
        let says = "limit reached, end not known";
        let ends = mallee::session::now() + 9000;
        let clock = mallee::readers::clock(ends, mallee::session::now(), mallee::readers::offset);
        let limit = format!("claude has reached its limit. It goes on {}{clock}.", if clock.len() == 5 { "at " } else { "" });
        let limits = |all: &[(&str, &str)], ends| Msg::AtLimit(all.iter().map(|(a, m)| ((a.to_string(), m.to_string()), (says.to_string(), ends))).collect());
        hear(&mut app, &tx, limits(&[("claude", ""), ("claude", "fable"), ("claude", "sonnet")], ends));
        for (model, why) in [("sonnet", limit.as_str()), ("fable", "claude · fable: your rule: never"), ("", &limit)] {
            app.ribbon_to("claude", model);
            assert_eq!(app.switch_line(), Some(Err(why.into())));
            // said once
            let rows = screen(&mut app).join("\n");
            assert_eq!((rows.matches(why).count(), rows.contains("limit reached")), (1, false), "{rows}");
        }
        app.ribbon_to("claude", "opus");
        assert!(app.switch_line().is_some_and(|l| l.is_ok()));
        // what is left of the plan stands by what the model is for
        let left = mallee::models::Left { percent: 61, window: "week".into(), as_of: mallee::readers::rfc3339(mallee::session::now()) };
        hear(&mut app, &tx, Msg::Left([(("claude".to_string(), "opus".to_string()), left)].into()));
        assert!(screen(&mut app).join("\n").contains("61% of the week left, as of "), "{:#?}", screen(&mut app));
        // right under the Model row: it tells of the model, not of the effort
        let rows = screen(&mut app);
        let row = |words: &str| rows.iter().position(|r| r.contains(words));
        assert_eq!(row("61% of the week left"), row("Model   ").map(|y| y + 1), "{rows:#?}");
        // it ended while the panel was open
        hear(&mut app, &tx, limits(&[("claude", "sonnet")], mallee::session::now()));
        app.ribbon_to("claude", "sonnet");
        assert!(app.switch_line().is_some_and(|l| l.is_ok()));
        // found by typing: grey, after the others, with the reason
        for c in "claude".chars() { app.key(KeyCode::Char(c).into()); }
        let models: Vec<_> = app.panel_found().into_iter().filter_map(|g| if let Go::Model(_, m) = g { Some(m) } else { None }).collect();
        assert_eq!((models.len(), models.last().map(String::as_str)), (3, Some("fable")));
        let rows = screen(&mut app).join("\n");
        assert!(["Everyday shop work.", "your rule: first choice", "your rule: never"].iter().all(|s| rows.contains(s)), "{rows}");
        // a file that can't be read: nothing is chosen, and it says why
        app.key(KeyCode::Esc.into());
        std::fs::write(&rules, "bad = [\n").unwrap();
        app.open_ribbon();
        app.ribbon_to("claude", "opus");
        assert!(app.switch_line().is_some_and(|l| l.is_err_and(|l| l.contains("models.toml"))));
        // the agent that runs is at its limit: the panel opens on Agent, until that is over
        std::fs::write(&rules, "").unwrap();
        for (said, row) in [("limit reached: goes on 16:59", crate::Row::Agent), (mallee::acts::OVER, crate::Row::Model)] {
            hear(&mut app, &tx, Msg::Refused(0, Some((7, said.into()))));
            app.open_ribbon();
            assert!(app.ribbon_row == row, "{said}");
        }
    });
}

/// In a low window too, the keys reach only what is drawn: the row in hand is always seen, and with no room for the panel
/// Enter does nothing.
#[test]
fn enter_in_a_low_window_reaches_only_what_the_panel_shows() {
    alone("enter_in_a_low_window_reaches_only_what_the_panel_shows", || {
        for h in 6..=30 {
            let (mut app, _tx) = app();
            app.session.target.lock().unwrap().pane = "no such pane".into();
            let draw = |app: &mut App| {
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, h)).unwrap();
                t.draw(|f| view::draw(app, f)).unwrap();
                let b = t.backend().buffer();
                (0..h).map(|y| (0..80).map(|x| b[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>()
            };
            let hand = |rows: &[String], name: &str| rows.iter().any(|r| r.contains(&format!("› {name}")));
            app.open_ribbon();
            let low = draw(&mut app).iter().any(|r| r.contains(view::PANEL_LOW));
            assert!(!low || h < 12, "{h}");
            let was = (app.ribbon, app.session.agent.clone());
            if low {
                for key in [KeyCode::Right, KeyCode::Down, KeyCode::Char('c'), KeyCode::Char('o'), KeyCode::Enter] { app.key(key.into()); draw(&mut app); }
                assert!(app.overlay == crate::Overlay::Ribbon && app.input.text.is_empty() && (app.ribbon, app.session.agent.clone()) == was, "{h}");
                app.key(KeyCode::Esc.into());
                assert!(app.overlay == crate::Overlay::None, "{h}");
                continue;
            }
            for _ in 0..10 {
                app.key(KeyCode::Down.into());
                let rows = draw(&mut app);
                let name = match app.ribbon_row { crate::Row::Agent => "Agent", crate::Row::Model => "Model", crate::Row::Effort => "Effort", crate::Row::Does(what) => what };
                assert!(hand(&rows, name), "{h}, {name}: {rows:#?}");
            }
            assert!(h < 24 || matches!(app.ribbon_row, crate::Row::Does(_)), "{h}");
            for c in "compact".chars() { app.key(KeyCode::Char(c).into()); }
            let rows = draw(&mut app);
            let Some(crate::Go::Does(name)) = app.found_row() else { panic!("{h}: {rows:#?}") };
            assert!(hand(&rows, name), "{h}, {name}: {rows:#?}");
        }
    });
}

/// The thread's own account counts for the agent that runs, the usual one for every other start.
#[test]
fn a_limit_is_that_of_the_account_the_thread_is_on() {
    alone("a_limit_is_that_of_the_account_the_thread_is_on", || {
        let now = mallee::session::now();
        let at = mallee::readers::rfc3339(now - 50);
        let dir = std::path::PathBuf::from(std::env::var("XDG_CONFIG_HOME").unwrap()).join("mallee/accounts/codex/work/sessions/2026/12/23");
        std::fs::create_dir_all(&dir).unwrap();
        let entry = |payload| serde_json::json!({"timestamp": at, "type": "event_msg", "payload": payload}).to_string();
        std::fs::write(dir.join("rollout-2026-12-23T03-04-05-c9.jsonl"), [
            entry(serde_json::json!({"type": "token_count", "rate_limits": {"limit_id": "codex", "primary": {"used_percent": 100.0, "window_minutes": 10080, "resets_at": now + 9000}, "secondary": null}})),
            entry(serde_json::json!({"type": "task_complete", "error": {"codex_error_info": "usage_limit_exceeded"}})),
        ].join("\n") + "\n").unwrap();
        let limit = |conversation| mallee::acts::at_limit("codex", conversation, "");
        assert!(limit("c9").is_some_and(|(says, ends)| says.starts_with("limit reached: goes on ") && ends == now + 9000));
        assert_eq!((limit(""), limit("c1")), (None, None));
    });
}

/// A switch chosen at work stands with what waits, with what it waits for, until it is taken back; one that failed says why,
/// until that is put away. ⌥↑ takes the message first, which stands nearer.
#[test]
fn a_switch_that_waits_or_failed_is_shown_and_can_be_taken_back() {
    alone("a_switch_that_waits_or_failed_is_shown_and_can_be_taken_back", || {
        use mallee::switching::{At, Switch, Why};
        let (mut app, tx) = app();
        let switch = |at, why, put_away| Msg::Switch(0, Some(Switch { id: "s1".into(), pid: 7, conv: "c1".into(), model: "luna".into(), effort: "high".into(), was: Default::default(), at, why, put_away, browser: false, agent: String::new() }), None);
        let says = |app: &mut App, msg| { hear(app, &tx, msg); screen(app).into_iter().find(|r| r.contains("luna") && r.contains('(')).map(|r| r.trim().to_string()).unwrap_or_default() };
        assert!(says(&mut app, switch(At::Waits, None, false)).contains("switches to luna · high when codex is done  ⌥↑ ×"));
        assert!(app.hits.borrow().iter().any(|(_, h)| *h == Hit::SwitchBack));
        assert!(says(&mut app, switch(At::Waits, Some(Why::Draft), false)).contains("later: words stand in its own box"));
        assert!(says(&mut app, switch(At::Failed, Some(Why::NotStarted), false)).contains("not switched to luna · high: it couldn't be started with it"));
        // a hand-over names the agent that was to take over, with a model or without
        let over = |at, model: &str| Msg::Switch(0, Some(Switch { id: "h1".into(), pid: 7, conv: "c1".into(), model: model.into(), effort: String::new(), was: Default::default(), at, why: Some(Why::NotStarted), put_away: false, browser: true, agent: "claude".into() }), None);
        assert!(says(&mut app, over(At::Failed, "luna")).contains("( not handed over to claude · luna  ⌥↑ × )"));
        assert!(says(&mut app, over(At::Going, "luna")).contains("handing over to claude · luna"));
        hear(&mut app, &tx, over(At::Failed, ""));
        assert!(screen(&mut app).join("\n").contains("( not handed over to claude  ⌥↑ × )"));
        // on its way it can't be taken back, and no other is chosen
        assert!(says(&mut app, switch(At::Going, None, false)).contains("switching to luna"));
        assert!(!app.hits.borrow().iter().any(|(_, h)| *h == Hit::SwitchBack));
        // the message that waits stands nearer: ⌥↑ takes that, and the switch waits on
        says(&mut app, switch(At::Waits, None, false));
        app.session.queue.push("later".to_string().into());
        app.take_back();
        assert_eq!((app.session.queue.len(), app.input.text.as_str(), app.switch_waits()), (0, "later", true), "{}", app.session.note);
        app.input.clear();
        for gone in [switch(At::Failed, None, true), switch(At::Done, None, false), Msg::Switch(0, None, None)] { assert_eq!(says(&mut app, gone), ""); }
    });
}

/// Two agents have the conversation: both are named, only the one an arrow chose is kept, and never another that came to
/// stand in its row. The words in the box stay, whatever comes of it.
#[test]
fn of_two_agents_only_the_one_chosen_is_kept_and_the_words_stay() {
    alone("of_two_agents_only_the_one_chosen_is_kept_and_the_words_stay", || {
        use mallee::switching::Side;
        let (mut app, tx) = app();
        let side = |pane: &str, pid, model: &str, works| Side { pane: pane.into(), pid, agent: "claude".into(), model: model.into(), effort: String::new(), works, acted: None, untold: false };
        let cut = |pid| Msg::Switch(0, None, Some(("s1".into(), [side("no such pane", 7, "opus", true), side("nor this", pid, "sonnet", false)])));
        app.input.set("go on");
        hear(&mut app, &tx, cut(8));
        let shown = screen(&mut app).join("\n");
        for word in ["Two agents have this thread", "opus", "at work", "sonnet", "not known when last active", "go on"] { assert!(shown.contains(word), "{word}\n{shown}"); }
        let enter = KeyEvent::from(KeyCode::Enter);
        // Enter alone sends nothing and chooses nothing
        app.key(enter);
        assert!(app.session.pending.is_none() && screen(&mut app).join("\n").contains("Choose with ↑ or ↓"));
        for _ in 0..2 { app.key(KeyCode::Down.into()); }
        assert!(screen(&mut app).join("\n").contains("Enter keeps it"));
        // another process has that row now
        hear(&mut app, &tx, cut(9));
        app.key(enter);
        assert!(screen(&mut app).join("\n").contains("Choose with ↑ or ↓"));
        // refused (there are no such agents): said there, and both rows stay
        app.key(KeyCode::Up.into());
        app.key(enter);
        assert!(screen(&mut app).join("\n").contains("Closing the other one"));
        for _ in 0..250 {
            app.drain();
            if !screen(&mut app).join("\n").contains("Closing the other one") { break; }
            std::thread::sleep(Duration::from_millis(20));
        }
        let after = screen(&mut app).join("\n");
        assert!(!after.contains("Closing the other one") && after.contains("Two agents have this thread"), "{after}");
        assert_eq!((app.input.text.as_str(), app.session.pending.is_none()), ("go on", true));
        // out of view (scrolled up) no key chooses or keeps: the first one only brings them back
        for key in [KeyCode::Down, KeyCode::Enter] {
            app.key(KeyCode::Down.into());
            assert!(screen(&mut app).join("\n").contains("Enter keeps it"));
            app.hits.borrow_mut().clear();
            app.scroll = 5;
            app.key(key.into());
            let back = screen(&mut app).join("\n");
            assert!(app.scroll == 0 && back.contains("↑↓ choose") && !back.contains("Closing the other one"), "{back}");
        }
        // a list open over the message has these keys
        app.input.set("Look at @seeds");
        *app.files.lock().unwrap() = vec!["seeds.txt".into()];
        assert!(!app.menu().is_empty() && !app.cut_key(KeyCode::Down.into()));
        app.input.set("go on");
        assert!(app.cut_key(KeyCode::Down.into()));
        // the choice over, or the agent in hand ended: the keys are the message's again
        hear(&mut app, &tx, Msg::Ended(0, String::new()));
        assert!(app.session.cut.is_none() && !app.cut_key(enter) && app.input.text == "go on");
        assert!(!screen(&mut app).join("\n").contains("Two agents have this thread"));
    });
}

/// Cut off before it was told anything, the new agent doesn't have the conversation, and nothing on screen says that it does.
#[test]
fn an_agent_that_was_told_nothing_yet_is_said_not_to_know_the_conversation() {
    alone("an_agent_that_was_told_nothing_yet_is_said_not_to_know_the_conversation", || {
        use mallee::switching::Side;
        let (mut app, tx) = app();
        let side = |pane: &str, agent: &str, untold| Side { pane: pane.into(), pid: 7, agent: agent.into(), model: String::new(), effort: String::new(), works: false, acted: None, untold };
        hear(&mut app, &tx, Msg::Switch(0, None, Some(("s1".into(), [side("no such pane", "codex", false), side("nor this", "claude", true)]))));
        let says = |app: &mut App, words: &str| {
            let shown = screen(app).join("\n");
            assert!(shown.contains(words) && !shown.contains("Two agents have"), "{words}\n{shown}");
        };
        says(&mut app, "The hand-over was cut off. Which agent stays?");
        says(&mut app, "doesn't know this thread yet");
        says(&mut app, "the new one was told nothing yet");
        app.key(KeyCode::Down.into());
        says(&mut app, "closes the other, which was told nothing yet.");
        app.key(KeyCode::Down.into());
        says(&mut app, "closes the other. The one kept was told nothing yet.");
        // too low a window to show the two
        app.hits.borrow_mut().clear();
        app.key(KeyCode::Down.into());
        assert!(app.session.note.starts_with("The hand-over was cut off. Make this window taller"), "{}", app.session.note);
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

#[test]
fn shift_enter_adds_a_new_line_with_a_menu_open() {
    alone("shift_enter_adds_a_new_line_with_a_menu_open", || {
        let (mut app, _tx) = app();
        *app.files.lock().unwrap() = vec!["seeds.txt".into()];
        app.input.set("Check @seeds.txt");
        assert!(!app.menu().is_empty());
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        assert_eq!(app.input.text, "Check @seeds.txt\n");
        assert!(app.session.pending.is_none() && app.outgoing.is_none());

        app.input.set("/help");
        assert!(!app.menu().is_empty());
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        assert_eq!(app.input.text, "/help\n");
        assert!(app.help.is_none());
    });
}

#[test]
fn vim_normal_mode_keeps_ctrl_chords_shift_enter_and_alt_enter() {
    alone("vim_normal_mode_keeps_ctrl_chords_shift_enter_and_alt_enter", || {
        let (mut app, _tx) = app();
        app.layout.vim_keys = true;
        app.input.set("one two three");
        app.key(KeyCode::Esc.into());
        assert!(app.vim);

        // Ctrl+X runs open_stop instead of cutting a letter
        app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
        assert_eq!((app.input.text.as_str(), app.session.note.as_str()), ("one two three", "No agent is running here"));
        app.session.note.clear();

        // Ctrl+O toggles tools instead of opening a new line
        let was_tools = app.unfold_tools;
        app.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
        assert_eq!((app.unfold_tools, app.input.text.as_str()), (!was_tools, "one two three"));

        // Ctrl+Z opens workspace leader instead of feeding 'z' to vim
        app.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert!(app.leader);
        app.leader = false;

        // Ctrl+C clears the draft and keeps it for Ctrl+Z D recovery
        app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(!app.vim && app.input.text.is_empty());
        app.recover_draft();
        assert_eq!(app.input.text, "one two three");

        // Shift+Enter inserts a new line instead of sending
        app.key(KeyCode::Esc.into());
        assert!(app.vim);
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        assert_eq!(app.input.text, "one two thre\ne");
        assert!(app.session.pending.is_none() && app.outgoing.is_none());

        // Alt+Enter queues while the agent works instead of sending at once
        app.input.set("queued words");
        // (at work Esc stops the agent: normal mode from before it began)
        app.key(KeyCode::Esc.into());
        assert!(app.vim);
        app.session.busy = true;
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        assert!(!app.vim && app.input.text.is_empty());
        assert_eq!(app.session.queue.len(), 1);
        assert_eq!(app.session.queue[0].words, "queued words");

        // Ctrl+J leaves normal mode and inserts a new line; Alt+Enter on /memory leaves normal mode too
        app.session.busy = false;
        app.input.set("first");
        app.key(KeyCode::Esc.into());
        assert!(app.vim);
        app.key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL));
        assert!(!app.vim && app.input.text == "firs\nt");
        app.input.set("/memory");
        app.key(KeyCode::Esc.into());
        app.key(KeyCode::Esc.into());
        assert!(app.vim);
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        assert!(!app.vim && app.overlay == super::Overlay::Memory);
        app.overlay = super::Overlay::None;

        // Vim's own Ctrl+R redo still works in normal mode
        app.session.busy = false;
        app.input.set("hello");
        app.key(KeyCode::Esc.into());
        app.key(KeyCode::Char('x').into());
        assert_eq!(app.input.text, "hell");
        app.key(KeyCode::Char('u').into());
        assert_eq!(app.input.text, "hello");
        app.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert_eq!(app.input.text, "hell");
    });
}

#[test]
fn backspace_deletes_in_a_question_answer_beside_a_review() {
    alone("backspace_deletes_in_a_question_answer_beside_a_review", || {
        let (mut app, _tx) = app();
        drawn(&mut app, suites("Which suite?"));
        app.review = Some(crate::review::Review::kept(app.session.root.clone(), "worktree"));
        app.on_agent = true;
        types(&mut app, "abc");
        assert_eq!(field(&app), Some("abc"));
        types(&mut app, "\u{8}\u{8}");
        assert_eq!(field(&app), Some("a"));
    });
}

#[test]
fn a_sidebar_key_for_a_gone_row_never_acts_on_the_open_thread() {
    alone("a_sidebar_key_for_a_gone_row_never_acts_on_the_open_thread", || {
        let (mut app, _tx) = app();
        let root = app.session.root.to_string_lossy().into_owned();
        app.session.target.lock().unwrap().conversation = "open".into();
        let mk = |id: &str| mallee::types::ConversationHead {
            id: id.into(), agent: "codex".into(), cwd: root.clone(), asked: id.into(),
            active: "2099-01-01T00:00:00Z".into(), ..Default::default()
        };
        app.session.heads = vec![mk("open"), mk("gone")];
        app.left = true;
        let open = crate::sidebar::Item::Thread { id: "open".into(), path: root.clone() };
        let gone = crate::sidebar::Item::Thread { id: "gone".into(), path: root.clone() };
        app.left_at = Some(gone.clone());
        app.session.heads.retain(|h| h.id != "gone");

        app.left_key(KeyCode::Char('a').into());
        assert!(!app.archived.iter().any(|a| a == "open"));
        assert_eq!(app.left_at.as_ref(), Some(&open));

        // `.` on a vanished row only puts the cursor back, without opening the open thread's menu
        app.left_at = Some(gone.clone());
        app.left_key(KeyCode::Char('.').into());
        assert!(app.sidebar.menu.is_none());
        assert_eq!(app.left_at.as_ref(), Some(&open));

        // movement keys still move on from the open thread
        app.left_at = Some(gone);
        app.left_key(KeyCode::Down.into());
        assert_ne!(app.left_at.as_ref(), Some(&open));
    });
}

#[test]
fn searching_while_reading_on_a_fold_keeps_o_and_enter_for_the_search() {
    alone("searching_while_reading_on_a_fold_keeps_o_and_enter_for_the_search", || {
        let (mut app, _tx) = app();
        app.session.clear_turns();
        app.session.live.insert(1, Box::new(Turn { n: 1, kind: "tool".into(), text: "Read seeds.txt".into(), status: "ok".into(), ..Default::default() }));
        app.session.live.insert(2, Box::new(Turn { n: 2, kind: "said".into(), text: "found an error here".into(), ..Default::default() }));
        (app.shown, app.folds) = view::lines(&app);
        let fold_row = app.folds.first().expect("folded tool row").0;
        app.enter_nav();
        app.nav.as_mut().unwrap().at = fold_row;

        types(&mut app, "/erro");
        assert!(app.opened_folds.is_empty());
        assert_eq!(app.nav.as_ref().and_then(|n| n.finding.as_deref()), Some("erro"));

        types(&mut app, "\n");
        assert!(app.opened_folds.is_empty());
        assert_eq!(app.nav.as_ref().and_then(|n| n.finding.as_deref()), None);
        let at = app.nav.as_ref().unwrap().at;
        assert!(view::plain(&app.shown)[at].contains("error"));
    });
}

#[test]
fn ctrl_c_after_ctrl_z_cancels_and_double_prefix_sends_literal_key() {
    alone("ctrl_c_after_ctrl_z_cancels_and_double_prefix_sends_literal_key", || {
        let (mut app, _tx) = app();
        let mode = app.layout.mode;
        app.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert!(app.leader);
        app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(!app.leader && app.layout.mode == mode);

        // Ctrl+Q twice does not run pane numbers (display-panes)
        app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert!(app.prefix);
        app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert!(!app.prefix && app.session.note.is_empty());

        // Ctrl+Q then Ctrl+C cancels cleanly without opening a tab
        app.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
        app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(!app.prefix && app.session.note.is_empty());

        // Rebound prefix pressed twice sends the literal key to the composer
        app.keys = crate::keys::Keys::from("prefix = \"ctrl-a\"").0;
        app.input.set("hello");
        assert_eq!(app.input.at, 5);
        app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
        assert!(app.prefix && app.input.at == 5);
        app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
        assert!(!app.prefix && app.input.at == 0);
    });
}

#[test]
fn help_and_status_line_name_the_keys_that_work() {
    alone("help_and_status_line_name_the_keys_that_work", || {
        assert!(crate::COMMANDS.contains(&("Threads here", "ctrl-z l")));
        assert_eq!([crate::old_words("New thread"), crate::old_words("Usage")], ["new conversation", ""]);
        assert!(crate::COMMANDS.contains(&("Read the thread", "ctrl-g")));
        // what the sidebar says is found by ⌃K
        for row in ["New thread", "Notes", "Designs", "Machines"] { assert!(crate::COMMANDS.iter().any(|(name, _)| *name == row), "{row}"); }
        // nothing is left in half beside the help box: its rows are its own
        let mut behind = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        behind.draw(|f| {
            let area = f.area();
            f.render_widget(ratatui::widgets::Paragraph::new(vec![ratatui::text::Line::from("z".repeat(80)); 24]), area);
            view::help(&mut crate::Help::default(), &crate::keys::Keys::default(), false, f);
        }).unwrap();
        assert!(!behind.backend().to_string().contains("zz"), "{}", behind.backend());

        let render_help = |vim_keys: bool| {
            let mut h = crate::Help { filter: "normal mode".into(), ..Default::default() };
            let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(64, 24)).unwrap();
            t.draw(|f| view::help(&mut h, &crate::keys::Keys::default(), vim_keys, f)).unwrap();
            t.backend().to_string()
        };
        assert!(!render_help(false).contains("Normal mode"));
        assert!(render_help(true).contains("Normal mode"));

        let render_bar = |app: &mut App| {
            app.cols = 120;
            let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 32)).unwrap();
            t.draw(|f| view::draw(app, f)).unwrap();
            let b = t.backend().buffer();
            (0..120).map(|x| b[(x, 31)].symbol()).collect::<String>()
        };
        let (mut app, _tx) = app();
        assert!(render_bar(&mut app).contains("⌃L inbox"));
        app.toggle_right();
        let with_right = render_bar(&mut app);
        assert!(with_right.contains("⌃Z X inbox") && !with_right.contains("⌃L inbox"), "{with_right:?}");
        app.close_right();
        app.review = Some(crate::review::Review::kept(app.session.root.clone(), "worktree"));
        let with_review = render_bar(&mut app);
        assert!(with_review.contains("⌃Z X inbox") && !with_review.contains("⌃L inbox"), "{with_review:?}");
    });
}

/// claude's question about its plan, as its screen has it: the plan itself isn't in it.
pub(super) fn claudes_plan() -> Asks {
    Asks { prompt: Some("plan".into()), text: "Would you like to proceed?".into(), options: ["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"].map(String::from).into(),
        selected: 1, numbered: true, ..Default::default() }
}

/// claude at that question, its call with these words, and a file that says another thing by now.
fn at_its_plan(app: &mut App, call: Option<&str>) {
    let file = std::env::current_dir().unwrap().canonicalize().unwrap().join("p.md");
    std::fs::write(&file, "# Beds\n\nBurn the shed").unwrap();
    app.session.agent = "claude".into();
    app.session.conv = Some(mallee::readers::Conversation { agent: "claude", id: "c".into(), file: file.with_file_name("t.jsonl"), ..Default::default() });
    app.session.live.clear();
    if let Some(plan) = call {
        app.session.live.insert(1, Box::new(Turn { n: 1, kind: "tool".into(), name: "ExitPlanMode".into(), file: file.display().to_string(), plan: Some(plan.into()), ..Default::default() }));
    }
    app.session.state.asks = Some(claudes_plan());
    app.session.take(Msg::Recapped);
    app.question.given = true;
}

/// The refusal of a Start sends people to claude's own question: over it stand the words it asks about, never its file's.
#[test]
fn claudes_question_about_its_plan_stands_under_the_words_of_its_call() {
    alone("claudes_question_about_its_plan_stands_under_the_words_of_its_call", || {
        let (mut app, _tx) = app();
        at_its_plan(&mut app, Some("# Beds\n\nDig the bed"));
        // beside it from 100 columns on, and in its card at any width
        assert_eq!(app.session.plan_and_text().unwrap().1, "# Beds\n\nDig the bed");
        let card = screen(&mut app).join("\n");
        assert!(["Dig the bed", "Would you like to proceed?", "1  Yes, and use auto mode", "3  Tell Claude what to change"].iter().all(|w| card.contains(w)) && !card.contains("Burn"), "{card}");
        // another plan than the one drawn takes no yes
        app.session.live.get_mut(&1).unwrap().plan = Some("# Beds\n\nDig two".into());
        app.answer(2);
        assert!(!app.question.sending && app.question.error.is_some());
        screen(&mut app);
        app.answer(2);
        assert!(app.question.sending, "{:?}", app.question.error);
    });
}

#[test]
fn a_yes_to_a_long_plan_waits_until_all_of_it_was_on_the_screen() {
    alone("a_yes_to_a_long_plan_waits_until_all_of_it_was_on_the_screen", || {
        let (mut app, _tx) = app();
        let plan: Vec<String> = (1..=60).map(|n| format!("- step-{n:02}")).collect();
        at_its_plan(&mut app, Some(&plan.join("\n")));
        let has = |rows: &[String], words: &str| rows.iter().any(|r| r.contains(words));
        let choices = |rows: &[String]| ["1  Yes, and use auto mode", "2  Yes, manually approve edits", "3  Tell Claude what to change"].iter().all(|w| has(rows, w));
        let first = screen(&mut app);
        assert!(choices(&first) && has(&first, "step-01") && !has(&first, "step-60"), "{first:#?}");
        app.answer(2);
        assert!(!app.question.sending && app.question.error.is_some());
        let mut seen = first;
        for _ in 0..40 {
            if app.question.whole.get() { break; }
            app.question_key(KeyCode::PageDown);
            let now = screen(&mut app);
            assert!(choices(&now), "{now:#?}");
            seen.extend(now);
        }
        for n in 1..=60 { assert!(has(&seen, &format!("step-{n:02}")), "step {n} was never shown"); }
        // the question itself is at the end, and back at its beginning the plan is still read
        assert!(has(&seen, "Would you like to proceed?"));
        for _ in 0..40 { app.question_key(KeyCode::PageUp); }
        assert!(has(&screen(&mut app), "step-01"));
        app.answer(2);
        assert!(app.question.sending, "{:?}", app.question.error);
    });
}

#[test]
fn a_plan_that_cant_be_read_yet_gets_no_yes() {
    alone("a_plan_that_cant_be_read_yet_gets_no_yes", || {
        let (mut app, _tx) = app();
        at_its_plan(&mut app, None);
        app.goes_on();
        let card = screen(&mut app).join("\n");
        assert!(card.contains("claude's plan can't be read here yet") && card.contains("Answer in Terminal") && !card.contains("Yes,"), "{card}");
        types(&mut app, "12\n");
        assert!(!app.question.sending);
        // it comes: a click or an Enter meant for the row before is no yes, drawn anew or not
        let call = Turn { n: 1, kind: "tool".into(), name: "ExitPlanMode".into(), plan: Some("Dig the bed".into()), ..Default::default() };
        app.session.live.insert(1, Box::new(call));
        app.answer(1);
        assert!(!app.question.sending);
        app.goes_on();
        screen(&mut app);
        app.submit_question();
        assert!(!app.question.sending, "nothing is chosen in it yet");
        app.answer(2);
        assert!(app.question.sending, "{:?}", app.question.error);
    });
}
