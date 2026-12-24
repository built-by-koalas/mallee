//! The dashboard's row in hand when a refresh comes: it is never moved to another agent's question, which the
//! next digit would answer.

use std::sync::mpsc;

use mallee::session::{Detail, Msg};
use mallee::types::Asks;
use ratatui::{Terminal, backend::TestBackend, layout::Rect, style::Color, crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind}};
use serde_json::json;

use super::plan_comments::{alone, app, hear};
use super::{App, Hit, inbox_key};

/// `side`, `near` and `shop` here, and `far` on a machine, which comes last at rest.
pub(super) fn dashboard() -> (App, mpsc::Sender<Msg>) {
    let (mut app, tx) = app();
    app.dash = true;
    let tree = |name: &str, pane: &str| json!({"name": name, "path": format!("/w/{name}"), "windows": [{"kind": "agent", "name": "claude", "agent": "claude", "pane": pane}]});
    hear(&mut app, &tx, Msg::Place("worktrees".into(), json!([tree("side", "%1"), tree("near", "%2"), tree("shop", "%4")])));
    far(&mut app, &tx, json!([{"kind": "agent", "name": "claude", "agent": "claude", "pane": "%3"}]));
    (app, tx)
}

fn far(app: &mut App, tx: &mpsc::Sender<Msg>, windows: serde_json::Value) {
    let trees = json!([{"name": "far", "path": "/w/far", "windows": windows}]);
    hear(app, tx, Msg::Place("machines-inbox".into(), json!([{"name": "mini", "answers": true, "worktrees": trees}])));
}

/// A reading of the agents here, those named asking.
pub(super) fn asking(app: &mut App, tx: &mpsc::Sender<Msg>, names: &[&str]) {
    let read = [("side", "%1"), ("near", "%2"), ("shop", "%4")].map(|(name, pane)| {
        let asks = names.contains(&name).then(|| Asks { prompt: Some(name.into()), text: "Which size?".into(), options: vec!["Basic".into(), "All".into()], numbered: true, ..Default::default() });
        (inbox_key("local", &format!("/w/{name}"), pane), Detail { pane: pane.into(), asks, ..Default::default() })
    });
    hear(app, tx, Msg::Details(read.into()));
}

/// Drawn, then the key: what is drawn says what a digit can answer.
fn press(app: &mut App, key: char) {
    draw(app);
    app.dash_key(KeyCode::Char(key).into());
}

/// The screen a second after it was drawn: the agent on the line in hand and the question open under it, "" for none.
fn draw(app: &mut App) -> (String, String) {
    let mut t = Terminal::new(TestBackend::new(140, 40)).unwrap();
    t.draw(|f| super::view::draw(app, f)).unwrap();
    if let Some(shown) = app.dash_shown.borrow_mut().as_mut() { shown.2 -= std::time::Duration::from_secs(1); }
    let screen = t.backend().buffer();
    let line = |y: u16| (0..140).map(|x| screen[(x, y)].symbol()).collect::<String>();
    let word = |y: u16, with: &str| line(y).split_whitespace().find(|w| w.starts_with(with)).unwrap_or_default().to_owned();
    let hand = (5..40).find(|&y| (0..140).any(|x| screen[(x, y)].bg == Color::Indexed(236)) && !word(y, "agent-").is_empty());
    let asks = (5..40).find(|&y| !word(y, "Question-").is_empty());
    (hand.map(|y| word(y, "agent-")).unwrap_or_default(), asks.map(|y| word(y, "Question-")).unwrap_or_default())
}

fn picked(app: &App) -> String { app.dash_held.as_ref().map(|r| r.name.clone()).unwrap_or_default() }

fn sent(app: &App) -> Vec<&str> { app.sending_choice.iter().map(|k| ["side", "near", "shop"].into_iter().find(|n| k.contains(n)).unwrap()).collect() }

#[test]
fn a_row_that_leaves_gives_no_other_its_digit() {
    alone("a_row_that_leaves_gives_no_other_its_digit", || {
        let (mut app, tx) = dashboard();
        asking(&mut app, &tx, &["side", "near", "shop"]);
        press(&mut app, 'G');
        assert_eq!(picked(&app), "far");
        far(&mut app, &tx, json!([]));
        assert_eq!(picked(&app), "shop", "the one beside it is shown");
        // no key but one that moves you picks it
        for key in ['1', 'r', '1', 'a', 'a', '1'] { press(&mut app, key); }
        assert!(sent(&app).is_empty() && app.session.note.contains("left the list"), "{}", app.session.note);
        // nor is a command written for it
        for key in ['x', 't'] {
            app.session.note.clear();
            press(&mut app, key);
            assert!(app.input.text.is_empty() && app.session.note.contains("left the list"), "{key}: {}", app.input.text);
        }
        // nor once it is back, until you pick
        far(&mut app, &tx, json!([{"kind": "agent", "name": "claude", "agent": "claude", "pane": "%3"}]));
        press(&mut app, '1');
        assert!(sent(&app).is_empty());
        press(&mut app, 'g');
        press(&mut app, '1');
        assert_eq!(sent(&app).len(), 1);
        press(&mut app, 'x');
        assert_eq!(app.input.text, format!("/remove {}", picked(&app)));
    });
}

#[test]
fn a_row_listed_without_its_pane_stays_in_hand() {
    alone("a_row_listed_without_its_pane_stays_in_hand", || {
        let (mut app, tx) = dashboard();
        asking(&mut app, &tx, &["side", "near"]);
        press(&mut app, 'G');
        for pane in ["", "%3"] {
            far(&mut app, &tx, json!([{"kind": "agent", "name": "claude", "agent": "claude", "pane": pane}]));
            assert_eq!((picked(&app).as_str(), app.dash_lost), ("far", false));
            press(&mut app, '1');
            assert!(sent(&app).is_empty());
        }
    });
}

#[test]
fn a_question_that_comes_is_in_hand_only_until_you_move() {
    alone("a_question_that_comes_is_in_hand_only_until_you_move", || {
        let (mut app, tx) = dashboard();
        asking(&mut app, &tx, &["near"]);
        assert_eq!(picked(&app), "near");
        press(&mut app, 'G');
        // one reading misses it
        asking(&mut app, &tx, &[]);
        asking(&mut app, &tx, &["near"]);
        assert_eq!(picked(&app), "far");
        press(&mut app, '1');
        assert!(sent(&app).is_empty());
    });
}

#[test]
fn a_question_answered_elsewhere_leaves_you_on_its_row() {
    alone("a_question_answered_elsewhere_leaves_you_on_its_row", || {
        let (mut app, tx) = dashboard();
        asking(&mut app, &tx, &["side", "near"]);
        press(&mut app, 'g');
        let (here, other) = if picked(&app) == "side" { ("side", "near") } else { ("near", "side") };
        asking(&mut app, &tx, &[other]);
        assert_eq!(picked(&app), here);
        press(&mut app, '1');
        assert!(sent(&app).is_empty());
    });
}

#[test]
fn only_your_own_answer_moves_you_on() {
    alone("only_your_own_answer_moves_you_on", || {
        for yours in [true, false] {
            let (mut app, tx) = dashboard();
            asking(&mut app, &tx, &["side", "near"]);
            press(&mut app, 'g');
            let row = app.dash_rows()[0].clone();
            // as /auto does it
            if yours { press(&mut app, '1') } else { app.answer_row(&row.key, 1).unwrap() }
            assert_eq!(app.sending_choice.len(), 1);
            hear(&mut app, &tx, Msg::InboxAnswered(row.key.clone(), Ok("Answered".into())));
            assert_eq!(app.dash_held.as_ref().unwrap().key == row.key, !yours);
            assert_eq!(app.dash_held.as_ref().unwrap().key != row.key, yours);
        }
    });
}

#[test]
fn a_number_pressed_twice_answers_not_the_agent_it_moved_you_to() {
    alone("a_number_pressed_twice_answers_not_the_agent_it_moved_you_to", || {
        let one = |app: &mut App| app.dash_key(KeyCode::Char('1').into());
        let ago = |app: &App, ms| if let Some(shown) = app.dash_shown.borrow_mut().as_mut() { shown.2 -= std::time::Duration::from_millis(ms); };
        let (mut app, tx) = dashboard();
        asking(&mut app, &tx, &["side", "near"]);
        press(&mut app, 'g');
        press(&mut app, '1');
        let first = app.dash_held.clone().unwrap();
        assert_eq!(sent(&app), [first.name.as_str()]);
        hear(&mut app, &tx, Msg::InboxAnswered(first.key.clone(), Ok("Answered".into())));
        assert_ne!(picked(&app), first.name, "on to the next one");
        draw(&mut app);
        app.dash_shown.borrow_mut().as_mut().unwrap().2 = std::time::Instant::now();
        // pressed twice, and held down for two seconds
        for _ in 0..66 {
            one(&mut app);
            assert!(sent(&app).is_empty() && app.session.note == super::EARLY, "{}", app.session.note);
            ago(&app, 30);
        }
        // seen for a moment, it is answered
        ago(&app, 1000);
        // (nor is one that only marks taken sooner, for Enter to send)
        app.layout.questions.confirm = true;
        app.dash_shown.borrow_mut().as_mut().unwrap().2 = std::time::Instant::now();
        one(&mut app);
        assert!(app.inbox_pick.is_none() && app.session.note == super::CHOOSE_ONE, "{}", app.session.note);
        app.layout.questions.confirm = false;
        ago(&app, 1000);
        one(&mut app);
        assert_eq!(sent(&app), [picked(&app).as_str()]);
    });
}

/// An agent's hook says it waits: its row is first at once, and no reading has said a word of it here.
fn hook(app: &mut App, pane: &str) {
    app.sidebar.panes = vec![mallee::mux::Pane { id: pane.into(), state: "asks".into(), ..Default::default() }];
}

#[test]
fn a_row_that_comes_to_ask_moves_the_others_and_not_you() {
    alone("a_row_that_comes_to_ask_moves_the_others_and_not_you", || {
        // drawn anew before the key, and not
        for drawn in [true, false] {
            let (mut app, tx) = dashboard();
            asking(&mut app, &tx, &["shop"]);
            press(&mut app, 'g');
            press(&mut app, 'j');
            assert_eq!(picked(&app), "side");
            hook(&mut app, "%2");
            assert_eq!(app.dash_rows()[1].name, "shop", "where you were");
            if drawn { draw(&mut app); }
            app.dash_key(KeyCode::Char('1').into());
            assert!(sent(&app).is_empty(), "{:?}", sent(&app));
            // nor does the next reading hold the wrong one
            asking(&mut app, &tx, &["shop", "near"]);
            assert_eq!(picked(&app), "side");
        }
    });
}

#[test]
fn a_click_is_on_the_row_that_was_drawn() {
    alone("a_click_is_on_the_row_that_was_drawn", || {
        let (mut app, tx) = dashboard();
        asking(&mut app, &tx, &["shop"]);
        press(&mut app, 'g');
        let at = app.hits.borrow().iter().find_map(|(r, h)| matches!(h, Hit::Inbox(1)).then_some(*r)).unwrap();
        hook(&mut app, "%2");
        app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: at.x + 1, row: at.y, modifiers: KeyModifiers::NONE });
        assert_eq!(picked(&app), "side");
    });
}

#[test]
fn a_click_on_home_opens_the_row_that_was_drawn() {
    alone("a_click_on_home_opens_the_row_that_was_drawn", || {
        let (mut app, _tx) = dashboard();
        draw(&mut app);
        let i = app.dash_drawn.borrow().iter().position(|r| r.name == "side").unwrap();
        // home, where that row is, and you have not moved; then the first question comes
        app.dash = false;
        app.hits.replace(vec![(Rect::new(4, 4, 20, 1), Hit::Needs(i))]);
        assert!(!app.dash_moved);
        hook(&mut app, "%2");
        assert_eq!(app.dash_rows()[0].name, "near");
        app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 5, row: 4, modifiers: KeyModifiers::NONE });
        assert_eq!(picked(&app), "side");
        assert!(app.session.note.contains("this agent's terminal"), "opened: {}", app.session.note);
    });
}

/// Thousands of steps in an order no one would think of: a digit answers the row and the question last on the
/// screen, on the row you went to, or nobody.
#[test]
fn a_digit_answers_what_was_last_drawn_in_hand_or_nobody() {
    alone("a_digit_answers_what_was_last_drawn_in_hand_or_nobody", || {
        const SEED: u64 = 0x433;
        println!("seed {SEED:#x}");
        let mut seed = SEED;
        let mut any = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let (mut app, tx) = app();
        app.dash = true;
        let all: Vec<usize> = (0..6).collect();
        let (mut here, mut asks) = (all.clone(), [None::<usize>; 6]);
        // the row you went to, and what the screen last said
        let (mut mine, mut seen) = (String::new(), (String::new(), String::new()));
        let (mut answered, mut kept) = (0, 0);
        for step in 0..4000 {
            let what = any(14);
            match what {
                // rows come and go, in another order
                0 => {
                    here = all.iter().copied().filter(|_| any(5) > 0).collect();
                    for i in (1..here.len()).rev() { here.swap(i, any(i + 1)); }
                }
                // a question comes, changes or goes, for a reading to say; two agents can ask the same
                1..=3 => asks[any(6)] = (any(3) > 0).then(|| any(3)),
                // a hook says so first
                4 => {
                    let (id, state) = (format!("%{}", any(6)), ["asks", "working", "idle"][any(3)]);
                    app.sidebar.panes.retain(|p| p.id != id);
                    app.sidebar.panes.push(mallee::mux::Pane { id, state: state.into(), ..Default::default() });
                }
                5 | 6 => {
                    let key = ['j', 'k', 'g', 'G', 'r', 'a', 'j', 'k'][any(8)];
                    app.dash_key(KeyCode::Char(key).into());
                    if !matches!(key, 'r' | 'a') { mine = picked(&app); }
                }
                7 => {
                    let hits: Vec<_> = app.hits.borrow().iter().filter_map(|(r, h)| if let Hit::Inbox(i) = h { Some((*r, *i)) } else { None }).collect();
                    if hits.is_empty() { continue; }
                    let (at, i) = hits[any(hits.len())];
                    let on = app.dash_drawn.borrow()[i].name.clone();
                    // a click on the row in hand opens it
                    if on == picked(&app) { continue; }
                    app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: at.x + 1, row: at.y, modifiers: KeyModifiers::NONE });
                    mine = on;
                }
                8..=10 => {
                    let was = std::mem::replace(&mut seen, draw(&mut app));
                    if was.0 != seen.0 && seen.0 != mine && !mine.is_empty() {
                        assert!(app.dash_lost, "step {step} of seed {SEED:#x}: from {was:?} to {seen:?}, {mine} still listed");
                    }
                }
                _ => {
                    let mine_seen = seen.0 == mine || mine.is_empty();
                    app.dash_key(KeyCode::Char('1').into());
                    let Some(key) = app.sending_choice.iter().next().cloned() else { kept += 1; continue };
                    let to = key.split(['/', '#']).find(|w| w.starts_with("agent-")).unwrap().to_owned();
                    let question = app.details[&key].asks.as_ref().unwrap().text.clone();
                    assert_eq!((&to, &question), (&seen.0, &seen.1), "step {step} of seed {SEED:#x}: not what was on the screen");
                    assert!(mine_seen, "step {step} of seed {SEED:#x}: {to} answered, on {mine}");
                    answered += 1;
                    let i: usize = to[6..].parse().unwrap();
                    asks[i] = None;
                    let on = picked(&app) == to;
                    hear(&mut app, &tx, Msg::InboxAnswered(key, Ok("Answered".into())));
                    if on && !mine.is_empty() { mine = picked(&app); }
                }
            }
            match what {
                0 => {
                    let trees: Vec<_> = here.iter().map(|i| json!({"name": format!("agent-{i}"), "path": format!("/w/agent-{i}"), "windows": [{"kind": "agent", "name": "claude", "agent": "claude", "pane": format!("%{i}")}]})).collect();
                    hear(&mut app, &tx, Msg::Place("worktrees".into(), json!(trees)));
                }
                1..=3 => {
                    // one agent now and then is missed
                    let read = here.iter().filter(|_| any(8) > 0).map(|&i| {
                        let question = asks[i].map(|v| Asks { prompt: Some(v.to_string()), text: format!("Question-{v}"), options: vec!["Yes".into(), "No".into()], numbered: true, ..Default::default() });
                        (inbox_key("local", &format!("/w/agent-{i}"), &format!("%{i}")), Detail { pane: format!("%{i}"), asks: question, ..Default::default() })
                    }).collect();
                    hear(&mut app, &tx, Msg::Details(read));
                }
                _ => {}
            }
        }
        println!("{answered} answered, {kept} digits kept");
        assert!(answered > 50 && kept > 50, "{answered} answered, {kept} kept");
    });
}

#[test]
fn a_helper_that_is_done_is_no_news_and_its_lead_is() {
    alone("a_helper_that_is_done_is_no_news_and_its_lead_is", || {
        let (mut app, tx) = dashboard();
        let win = |pane: &str, more: serde_json::Value| { let mut w = json!({"kind": "agent", "name": "claude", "agent": "claude", "pane": pane}); w.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); w };
        far(&mut app, &tx, json!([win("%3", json!({})), win("%5", json!({"parent": "%3"})), win("%6", json!({"parent": "-"}))]));
        // (no hooks say what these do: they go by their screens)
        app.sidebar.panes = [("%1", ""), ("%2", "%1"), ("%4", "-")].map(|(id, parent)| mallee::mux::Pane { id: id.into(), parent: parent.into(), ..Default::default() }).into();
        for working in [true, false] {
            let does = |pane: &str| Detail { pane: pane.into(), working, ..Default::default() };
            app.update_details([(inbox_key("local", "/w/side", "%1"), does("%1")), (inbox_key("local", "/w/near", "%2"), does("%2")), (inbox_key("local", "/w/shop", "%4"), does("%4"))].into(), false);
            app.update_details(["%3", "%5", "%6"].map(|pane| (inbox_key("mini", "/w/far", pane), does(""))).into(), true);
        }
        assert_eq!(app.finished, [("local", "/w/side", "%1"), ("local", "/w/shop", "%4"), ("mini", "/w/far", "%3"), ("mini", "/w/far", "%6")].map(|(m, path, pane)| inbox_key(m, path, pane)).into(), "one started from a shell has no lead");
    });
}

#[test]
fn two_commands_are_two_in_the_inbox_and_its_summary_takes_no_answer() {
    alone("two_commands_are_two_in_the_inbox_and_its_summary_takes_no_answer", || {
        let screen = |app: &mut App, h: u16| {
            let mut t = Terminal::new(TestBackend::new(140, h)).unwrap();
            t.draw(|f| super::view::draw(app, f)).unwrap();
            let b = t.backend().buffer();
            (0..h).map(|y| (0..140).map(|x| b[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>()
        };
        let (mut app, tx) = dashboard();
        let ask = Detail { pane: "%2".into(), asks: Some(super::plan_comments::runs("echo\nrm -rf ~")), ..Default::default() };
        hear(&mut app, &tx, Msg::Details([(inbox_key("local", "/w/near", "%2"), ask)].into()));
        let rows = screen(&mut app, 40);
        assert!(super::plan_comments::two(&rows) && rows.iter().any(|r| r.contains("1  Yes")), "{rows:#?}");
        // no room for all of it: one row, and a yes by its number goes nowhere
        let rows = screen(&mut app, 16);
        assert!(rows.iter().any(|r| r.contains("echo ⏎ rm -rf ~")) && !rows.iter().any(|r| r.contains("1  Yes")), "{rows:#?}");
        app.dash_key(KeyCode::Char('1').into());
        assert!(sent(&app).is_empty() && app.inbox_pick.is_none());
    });
}

/// `near` here or `far` on another machine asks to run this, by this prompt.
fn asks_to_run(app: &mut App, tx: &mpsc::Sender<Msg>, there: bool, prompt: &str, command: &str) {
    let asks = Asks { prompt: Some(prompt.into()), ..super::plan_comments::runs(command) };
    if there {
        let inbox = json!({"said": "", "doing": "", "sign_in": false, "question": asks.text, "prompt": prompt, "options": asks.options, "notes": [], "own": ""});
        far(app, tx, json!([{"kind": "agent", "name": "claude", "agent": "claude", "pane": "%3", "inbox": inbox}]));
    } else {
        hear(app, tx, Msg::Details([(inbox_key("local", "/w/near", "%2"), Detail { pane: "%2".into(), asks: Some(asks), ..Default::default() })].into()));
    }
}

#[test]
fn an_answer_given_as_the_question_changes_goes_to_neither() {
    alone("an_answer_given_as_the_question_changes_goes_to_neither", || {
        let digit = |app: &mut App| app.dash_key(KeyCode::Char('1').into());
        let click = |app: &mut App| super::plan_comments::click(app, Hit::InboxAnswer(1));
        let enter = |app: &mut App| app.dash_key(KeyCode::Enter.into());
        let confirm = |app: &mut App| super::plan_comments::click(app, Hit::InboxConfirm);
        // its choice marked first, where choices are confirmed
        let ways: [(&str, bool, &dyn Fn(&mut App)); 4] = [("digit", false, &digit), ("click", false, &click), ("enter", true, &enter), ("confirm", true, &confirm)];
        for there in [false, true] {
            // another command, or the same one asked again
            for (prompt, command) in [("p1", "rm -rf ~"), ("p2", "ls")] {
                for (name, marked, way) in ways {
                    let (mut app, tx) = dashboard();
                    app.layout.questions.confirm = marked;
                    asks_to_run(&mut app, &tx, there, "p1", "ls");
                    draw(&mut app);
                    if marked {
                        digit(&mut app);
                        assert!(app.inbox_pick.is_some(), "{name}, there: {there}");
                        draw(&mut app);
                    }
                    asks_to_run(&mut app, &tx, there, prompt, command);
                    way(&mut app);
                    assert!(app.sending_choice.is_empty() && app.inbox_pick.is_none() && app.session.note.contains("changed"), "{name}, there: {there}, {prompt} {command}: {}", app.session.note);
                }
            }
        }
        // drawn, it is answered
        let (mut app, tx) = dashboard();
        asks_to_run(&mut app, &tx, false, "p1", "ls");
        press(&mut app, '1');
        assert_eq!(sent(&app), ["near"]);
    });
}

#[test]
fn a_question_that_came_under_help_is_not_answered_in_the_inbox() {
    alone("a_question_that_came_under_help_is_not_answered_in_the_inbox", || {
        let (mut app, tx) = dashboard();
        app.help = Some(super::Help::default());
        asks_to_run(&mut app, &tx, false, "p1", "rm -rf ~");
        draw(&mut app);
        app.help = None;
        app.dash_key(KeyCode::Char('1').into());
        assert!(app.sending_choice.is_empty());
        press(&mut app, '1');
        assert_eq!(sent(&app), ["near"]);
    });
}

/// Its words aren't in the row: a yes to claude's plan is given in its thread.
#[test]
fn claudes_plan_takes_no_yes_from_its_row() {
    alone("claudes_plan_takes_no_yes_from_its_row", || {
        let (mut app, tx) = dashboard();
        let key = inbox_key("local", "/w/side", "%1");
        let plan = Detail { pane: "%1".into(), asks: Some(super::plan_comments::claudes_plan()), ..Default::default() };
        hear(&mut app, &tx, Msg::Details([(key.clone(), plan)].into()));
        for (w, h) in [(140, 40), (80, 24)] {
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| super::view::draw(&mut app, f)).unwrap();
            assert!(!t.backend().to_string().contains("manually approve edits"), "{w}");
        }
        // with /auto on it waits all the same, and its row says no other thing
        let row = app.dash_rows().into_iter().find(|r| r.key == key).unwrap();
        app.hold(Some(&row));
        app.auto.push(row.target);
        app.auto_answer();
        let mut t = Terminal::new(TestBackend::new(140, 40)).unwrap();
        t.draw(|f| super::view::draw(&mut app, f)).unwrap();
        let screen = t.backend().to_string();
        assert!(screen.contains("Open thread to review and answer") && !screen.contains("answered yes without you"), "{screen}");
        for n in 1..=3 { assert!(app.answer_row(&key, n).unwrap_err().contains("Open this thread"), "{n}"); }
        assert!(sent(&app).is_empty());
    });
}

/// A request that offers only no (codex's input to a running command, a kind mallee doesn't know): /auto has no yes to give.
#[test]
fn auto_gives_no_yes_where_only_no_is_offered() {
    alone("auto_gives_no_yes_where_only_no_is_offered", || {
        let (mut app, tx) = dashboard();
        let key = inbox_key("local", "/w/side", "%1");
        let asks = Asks { prompt: Some("one".into()), text: "Not a new command: send input to the running make shop".into(), options: vec!["No".into()], numbered: true, ..Default::default() };
        hear(&mut app, &tx, Msg::Details([(key.clone(), Detail { pane: "%1".into(), asks: Some(asks), ..Default::default() })].into()));
        let row = app.dash_rows().into_iter().find(|r| r.key == key).unwrap();
        app.auto.push(row.target);
        app.auto_answer();
        assert!(app.sending_choice.is_empty() && sent(&app).is_empty(), "{}", app.session.note);
    });
}

/// /auto leaves factory runs and manual approvals to the person.
#[test]
fn auto_leaves_an_agent_of_a_run_to_the_person() {
    alone("auto_leaves_an_agent_of_a_run_to_the_person", || {
        let question = "Do you want to proceed?";
        for (run, text, held) in [
            ("0a1b2c3d", question, true),
            ("", "Auto mode can't check actions in this session, so this one needs your approval", true),
            ("", "Auto mode can't check actions in this\n session, so this one needs your approval", true),
            ("", question, false),
        ] {
            let (mut app, tx) = dashboard();
            let key = inbox_key("local", "/w/side", "%1");
            let asks = Asks { prompt: Some("one".into()), text: text.into(), options: vec!["Yes".into(), "No".into()], numbered: true, ..Default::default() };
            hear(&mut app, &tx, Msg::Details([(key.clone(), Detail { pane: "%1".into(), asks: Some(asks), ..Default::default() })].into()));
            app.sidebar.panes.retain(|p| p.id != "%1");
            app.sidebar.panes.push(mallee::mux::Pane { id: "%1".into(), agent: "claude".into(), factory: run.into(), ..Default::default() });
            let row = app.dash_rows().into_iter().find(|r| r.key == key).unwrap();
            app.auto.push(row.target);
            app.auto_answer();
            assert_eq!(app.sending_choice.is_empty(), held, "{run} {text}: {}", app.session.note);
        }
    });
}

/// On a line of its own: after the other sentence it is past the edge at 80 columns.
#[test]
fn auto_says_whole_that_claudes_plans_still_wait() {
    alone("auto_says_whole_that_claudes_plans_still_wait", || {
        let (mut app, _tx) = dashboard();
        app.dash = false;
        app.place_command("auto side", &["auto", "side"]);
        assert_eq!(app.auto, ["side"]);
        let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
        t.draw(|f| super::view::draw(&mut app, f)).unwrap();
        let screen = t.backend().to_string();
        assert!(screen.contains("side is answered yes without you") && screen.contains("Plans from claude still wait for you."), "{screen}");
    });
}
