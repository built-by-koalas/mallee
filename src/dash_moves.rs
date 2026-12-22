//! The dashboard's row in hand when a refresh comes: it is never moved to another agent's question, which the
//! next digit would answer.

use std::sync::mpsc;

use mallee::session::{Detail, Msg};
use mallee::types::Asks;
use ratatui::{Terminal, backend::TestBackend, crossterm::event::KeyCode};
use serde_json::json;

use super::plan_comments::{alone, app, hear};
use super::{App, inbox_key};

/// `side` and `near` here, and `far` on a machine, which comes last at rest.
fn dashboard() -> (App, mpsc::Sender<Msg>) {
    let (mut app, tx) = app();
    app.dash = true;
    let tree = |name: &str, pane: &str| json!({"name": name, "path": format!("/w/{name}"), "windows": [{"kind": "agent", "name": "claude", "agent": "claude", "pane": pane}]});
    hear(&mut app, &tx, Msg::Place("worktrees".into(), json!([tree("side", "%1"), tree("near", "%2")])));
    far(&mut app, &tx, json!([{"kind": "agent", "name": "claude", "agent": "claude", "pane": "%3"}]));
    (app, tx)
}

fn far(app: &mut App, tx: &mpsc::Sender<Msg>, windows: serde_json::Value) {
    let trees = json!([{"name": "far", "path": "/w/far", "windows": windows}]);
    hear(app, tx, Msg::Place("machines-inbox".into(), json!([{"name": "mini", "answers": true, "worktrees": trees}])));
}

/// A reading of the agents here, those named asking.
fn asking(app: &mut App, tx: &mpsc::Sender<Msg>, names: &[&str]) {
    let read = [("side", "%1"), ("near", "%2")].map(|(name, pane)| {
        let asks = names.contains(&name).then(|| Asks { prompt: Some(name.into()), text: "Which size?".into(), options: vec!["Basic".into(), "All".into()], numbered: true, ..Default::default() });
        (inbox_key("local", &format!("/w/{name}"), pane), Detail { pane: pane.into(), asks, ..Default::default() })
    });
    hear(app, tx, Msg::Details(read.into()));
}

/// Drawn, then the key: what is drawn says what a digit can answer.
fn press(app: &mut App, key: char) {
    Terminal::new(TestBackend::new(140, 40)).unwrap().draw(|f| super::view::draw(app, f)).unwrap();
    app.dash_key(KeyCode::Char(key).into());
}

fn picked(app: &App) -> String { app.dash_rows()[app.dash_pick].name.clone() }

fn sent(app: &App) -> Vec<&str> { app.sending_choice.iter().map(|k| if k.contains("near") { "near" } else { "side" }).collect() }

#[test]
fn a_row_that_leaves_gives_no_other_its_digit() {
    alone("a_row_that_leaves_gives_no_other_its_digit", || {
        let (mut app, tx) = dashboard();
        asking(&mut app, &tx, &["side", "near"]);
        press(&mut app, 'G');
        assert_eq!(picked(&app), "far");
        far(&mut app, &tx, json!([]));
        assert_eq!(app.dash_rows()[app.dash_pick].state, "asks", "what is in its place");
        press(&mut app, '1');
        assert!(sent(&app).is_empty() && app.session.note.contains("left the list"), "{}", app.session.note);
        // nor once it is back, until you pick
        far(&mut app, &tx, json!([{"kind": "agent", "name": "claude", "agent": "claude", "pane": "%3"}]));
        press(&mut app, '1');
        assert!(sent(&app).is_empty());
        press(&mut app, 'g');
        press(&mut app, '1');
        assert_eq!(sent(&app).len(), 1);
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
            assert_eq!(app.dash_rows()[app.dash_pick].key == row.key, !yours);
            assert_eq!(app.dash_rows()[app.dash_pick].state == "asks", yours);
        }
    });
}
