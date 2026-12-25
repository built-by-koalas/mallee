//! Mallee killed at every step a message takes: into the queue, off it, written down as sent, sent, arrived.
//! It is told once at most, to its own thread. Where it can't be known whether it arrived, you choose (⌃Z D).
use super::*;
use mallee::session::Target;
use plan_comments::alone;
use std::{cell::Cell, panic::{catch_unwind, AssertUnwindSafe}, sync::{mpsc, Arc, Mutex}};

const PANE: &str = "no such pane";

fn open(conversation: &str, pane: &str) -> App {
    let (tx, rx) = mpsc::channel();
    let target = Target { pane: pane.into(), agent: "codex".into(), conversation: conversation.into(), ..Default::default() };
    let mut session = mallee::Session::new(std::env::current_dir().unwrap(), "codex".into(), Arc::new(Mutex::new(target)), tx, rx);
    session.tx = mpsc::channel().0;
    if !pane.is_empty() { session.live.insert(1, asked(1, "before", "2020-01-01T00:00:00.000Z")); }
    let app = App::new(session, Default::default(), Default::default(), Default::default(), mpsc::sync_channel(1).0, mpsc::channel().0);
    app.pane_run.replace((PANE.into(), Some("its agent".into())));
    app
}

fn asked(n: u64, text: &str, at: &str) -> Box<Turn> {
    Box::new(Turn { n, kind: "asked".into(), text: text.into(), at: at.into(), ..Default::default() })
}

/// What the loop does after a key.
fn key(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
    let old = app.input.clone();
    app.key(KeyEvent::new(code, modifiers));
    let scope = app.draft_path();
    if old != app.input { drafts::checkpoint(&mut app.draft, &scope, &app.input).unwrap(); }
    app.keep_queue();
}

fn turns_ends(app: &mut App) {
    (app.session.busy, app.session.rested) = (false, true);
    app.send_queued();
}

fn takes(app: &mut App, msg: Msg) {
    let (tx, rx) = mpsc::channel();
    app.session.rx = rx;
    tx.send(msg).unwrap();
    app.drain();
}

fn hears(app: &mut App, text: &str) {
    let n = app.session.live.keys().next_back().unwrap() + 1;
    takes(app, Msg::Turns(0, vec![*asked(n, text, "2099-01-01T00:00:00.000Z")]));
}

fn offered(app: &App) -> Option<String> {
    let scope = app.draft_path();
    drafts::available(&scope).ok()?.first().and_then(|p| Some(drafts::read(&scope, p).ok()?.0.id()))
}

/// The first of the queue was sent, and its machine is offline.
fn refused(app: &mut App, words: &str) {
    let id = app.outgoing.as_ref().map(|(draft, _)| draft.id()).or(offered(app)).unwrap();
    let q = drafts::Queued { id, words: words.into(), to: String::new() };
    takes(app, Msg::Unsent(0, app.session.sends, mallee::session::Held::Queued(q, words.into(), false), "mini is offline.".into()));
}

fn wait(app: &mut App, words: &[&str]) {
    app.session.queue = words.iter().map(|w| w.to_string().into()).collect();
    assert!(app.keep_queue());
}

/// Nothing kept from the round before. Its messages are told by threads of their own, which can still put a lock in there:
/// the folder isn't empty then as it is taken away, and what was kept would come back.
fn fresh() {
    let folder = mallee::config_file("");
    let began = std::time::Instant::now();
    while let Err(e) = std::fs::remove_dir_all(&folder) {
        if e.kind() == std::io::ErrorKind::NotFound && !folder.exists() { return; }
        assert!(began.elapsed() < std::time::Duration::from_secs(10), "{e}");
    }
}

/// `does` ended at its n-th step, for every n it has; `then` sees what is left. How many steps there were.
fn at_every_step(set_up: impl Fn() -> App, does: impl Fn(&mut App), then: impl Fn(u32, App)) -> u32 {
    for n in 0.. {
        fresh();
        let mut app = set_up();
        drafts::STEPS_LEFT.set(Some(n));
        let killed = catch_unwind(AssertUnwindSafe(|| does(&mut app))).is_err();
        drafts::STEPS_LEFT.set(None);
        then(n, app);
        if !killed { return n; }
    }
    unreachable!()
}

/// How often the words wait to go by themselves, and how often they are yours to send.
fn places(app: &App, words: &str) -> (usize, usize) {
    let scope = app.draft_path();
    let yours = drafts::available(&scope).unwrap().iter().filter(|p| drafts::read(&scope, p).unwrap().1.text == words).count();
    (app.session.queue.iter().filter(|q| q.words == words).count(), yours + usize::from(app.input.text == words))
}

#[test]
fn what_waits_stays_with_a_thread_that_is_ended() {
    alone("killed::what_waits_stays_with_a_thread_that_is_ended", || {
        let mut app = open("c1", PANE);
        app.session.queue = ["one", "two"].map(|w| w.to_string().into()).into();
        app.keep_draft().unwrap();
        app.leave_queue();
        // the loop goes on till it has gone elsewhere
        assert!(app.keep_queue() && app.session.queue.is_empty());
        let mut again = open("c1", PANE);
        again.put_words_back();
        assert_eq!(again.session.queue.iter().map(|q| q.words.as_str()).collect::<Vec<_>>(), ["one", "two"]);
    });
}

#[test]
fn a_waiting_message_is_sent_once_at_most() {
    alone("killed::a_waiting_message_is_sent_once_at_most", || {
        for arrived in [false, true] {
            let steps = at_every_step(|| {
                let mut app = open("c1", PANE);
                wait(&mut app, &["one", "two"]);
                app
            }, |app| {
                turns_ends(app);
                // nothing goes over one that is unconfirmed
                turns_ends(app);
                assert_eq!((app.session.sends, app.session.queue.len()), (1, 1));
                hears(app, "one");
                turns_ends(app);
            }, |n, app| {
                let told = u64::from(app.session.sends);
                let heard = told == 2 || told == 1 && app.outgoing.as_ref().is_none_or(|(_, input)| input.text != "one");
                drop(app);
                let mut app = open("c1", PANE);
                for (i, words) in ["one", "two"].iter().enumerate().filter(|(i, _)| arrived && (*i as u64) < told) {
                    app.session.live.insert(i as u64 + 2, asked(i as u64 + 2, words, "2099-01-01T00:00:00.000Z"));
                }
                app.put_words_back();
                for (i, words) in ["one", "two"].iter().enumerate() {
                    let (goes, yours) = places(&app, words);
                    if (i as u64) < told {
                        assert_eq!(goes, 0, "step {n}: {words} goes twice");
                        // heard of before the end, it is let go of
                        assert!(if arrived { yours == 0 } else { yours == 1 || i == 0 && heard }, "step {n}: {words} told, {yours}");
                    } else {
                        assert_eq!(goes + yours, 1, "step {n}: {words} not told, ({goes}, {yours})");
                    }
                }
            });
            assert!(steps >= 8, "{steps}");
        }
    });
}

#[test]
fn a_waiting_message_that_is_refused_waits_again_in_one_place() {
    alone("killed::a_waiting_message_that_is_refused_waits_again_in_one_place", || {
        let set_up = || { let mut app = open("c1", PANE); wait(&mut app, &["one", "two"]); app };
        let mut app = set_up();
        turns_ends(&mut app);
        refused(&mut app, "one");
        assert_eq!(app.session.queue.iter().map(|q| q.words.as_str()).collect::<Vec<_>>(), ["one", "two"]);
        assert!(app.outgoing.is_none() && app.input.text.is_empty());
        // not again at once
        turns_ends(&mut app);
        assert_eq!((app.session.sends, app.session.rested), (1, true));
        drop(app);
        let steps = at_every_step(set_up, |app| { turns_ends(app); refused(app, "one"); }, |n, app| {
            drop(app);
            let mut app = open("c1", PANE);
            app.put_words_back();
            let (goes, yours) = places(&app, "one");
            assert_eq!((goes + yours, places(&app, "two")), (1, (1, 0)), "step {n}: ({goes}, {yours})");
        });
        assert!(steps >= 6, "{steps}");
        // its agent ended first: offered to you then, it does not wait as well, and is known never to have gone
        let ended = || { let mut app = set_up(); turns_ends(&mut app); takes(&mut app, Msg::Ended(0, String::new(), None)); app };
        at_every_step(ended, |app| refused(app, "one"), |n, app| {
            drop(app);
            let mut app = open("c1", PANE);
            app.put_words_back();
            assert_eq!((places(&app, "one"), places(&app, "two")), ((0, 1), (1, 0)), "step {n}");
        });
        fresh();
        let mut app = ended();
        refused(&mut app, "one");
        assert_eq!((app.input.text.as_str(), places(&app, "one"), places(&app, "two")), ("", (0, 1), (1, 0)));
        let yours = drafts::available(&app.draft_path()).unwrap();
        assert_eq!(yours.iter().map(|p| drafts::kind(p)).collect::<Vec<_>>(), [drafts::Kept::Unsent]);
        assert!(app.session.note.starts_with("mini is offline.") && app.session.note.ends_with("recover private draft"), "{}", app.session.note);
    });
}

#[test]
fn the_same_words_said_twice_are_two_messages() {
    alone("killed::the_same_words_said_twice_are_two_messages", || {
        let again = || {
            let mut app = open("c1", PANE);
            app.put_words_back();
            app
        };
        // said by hand while the same waits: only that one may have arrived
        let mut app = open("c1", PANE);
        wait(&mut app, &["go on"]);
        app.session.busy = true;
        for c in "go on".chars() { key(&mut app, KeyCode::Char(c), KeyModifiers::NONE); }
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!((app.session.sends, app.session.queue.len()), (1, 1));
        drop(app);
        assert_eq!(places(&again(), "go on"), (1, 1));
        // written, and not sent
        fresh();
        let mut app = open("c1", PANE);
        wait(&mut app, &["go on"]);
        for c in "go on".chars() { key(&mut app, KeyCode::Char(c), KeyModifiers::NONE); }
        drop(app);
        let app = again();
        assert_eq!((app.session.queue.len(), app.input.text.as_str()), (1, "go on"));
        drop(app);
        // two that wait, the first of them sent; the files' times are as one
        at_every_step(|| { let mut app = open("c1", PANE); wait(&mut app, &["go on", "go on"]); app }, turns_ends, |n, app| {
            let sent = u64::from(app.session.sends);
            drop(app);
            let now = std::time::SystemTime::now();
            for file in ["terminal-drafts", "terminal-queues"].iter().filter_map(|f| std::fs::read_dir(mallee::config_file(f)).ok()).flatten().flatten() {
                std::fs::File::open(file.path()).unwrap().set_modified(now).unwrap();
            }
            let (goes, yours) = places(&again(), "go on");
            assert!(goes + yours == 2 && goes >= 1 && (sent == 0 || goes == 1), "step {n}: ({goes}, {yours})");
        });
    });
}

#[test]
fn what_waits_for_an_opencode_goes_by_itself_only_to_the_conversation_its_window_says() {
    alone("killed::what_waits_for_an_opencode_goes_by_itself_only_to_the_conversation_its_window_says", || {
        let open = |conversation: &str| {
            let mut app = open(conversation, PANE);
            app.session.agent = "opencode".into();
            app.session.target.lock().unwrap().agent = "opencode".into();
            app
        };
        // its window says none
        let mut app = open("c1");
        wait(&mut app, &["one"]);
        turns_ends(&mut app);
        assert_eq!((app.session.sends, app.session.queue.len()), (0, 1));
        // /new: another conversation, and what waited is still the first one's
        app.session.target.lock().unwrap().conversation = "c2".into();
        assert!(app.keep_queue() && app.session.queue.is_empty());
        drop(app);
        let mut app = open("c1");
        app.put_words_back();
        assert_eq!(places(&app, "one"), (1, 0));
        // you send it
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!((app.session.sends, app.session.queue.len()), (1, 0));
        drop(app);
        // never said: its process's, there again, and yours to send
        let mut app = open("");
        wait(&mut app, &["one"]);
        for c in "two".chars() { key(&mut app, KeyCode::Char(c), KeyModifiers::NONE); }
        drop(app);
        let mut app = open("");
        app.session.live.clear();
        app.put_words_back();
        assert_eq!((app.input.text.as_str(), places(&app, "one")), ("two", (1, 0)));
        turns_ends(&mut app);
        assert_eq!((app.session.sends, app.session.queue.len()), (0, 1));
    });
}

#[test]
fn a_message_taken_back_leaves_what_was_in_the_field_as_a_draft() {
    alone("killed::a_message_taken_back_leaves_what_was_in_the_field_as_a_draft", || {
        at_every_step(|| {
            let mut app = open("c1", PANE);
            wait(&mut app, &["one"]);
            for c in "two".chars() { key(&mut app, KeyCode::Char(c), KeyModifiers::NONE); }
            app
        }, |app| key(app, KeyCode::Up, KeyModifiers::ALT), |n, mut app| {
            // (at a kill the field is only on the disk)
            app.input.clear();
            drop(app);
            let mut app = open("c1", PANE);
            app.put_words_back();
            let scope = app.draft_path();
            let has = |app: &App, words: &str| app.input.text == words
                || app.session.queue.iter().any(|q| q.words == words)
                || drafts::available(&scope).unwrap().iter().any(|p| drafts::read(&scope, p).unwrap().1.text == words);
            assert!(has(&app, "one") && has(&app, "two"), "step {n}");
            let (goes, yours) = places(&app, "one");
            assert_eq!(goes + yours, 1, "step {n}");
        });
    });
}

#[test]
fn a_message_to_an_agent_that_ended_is_yours_to_send_again_or_not() {
    alone("killed::a_message_to_an_agent_that_ended_is_yours_to_send_again_or_not", || {
        let transcript = std::env::current_dir().unwrap().join("c1.jsonl");
        let line = |at: &str| serde_json::json!({ "type": "user", "uuid": "u", "timestamp": at, "message": { "role": "user", "content": "one" } }).to_string() + "\n";
        // typed to it: it can't be known. Its turn written at the last: it arrived
        for (at, left) in [("2020-01-01T00:00:00.000Z", 1), ("2099-01-01T00:00:00.000Z", 0)] {
            fresh();
            std::fs::write(&transcript, line(at)).unwrap();
            let mut app = open("c1", PANE);
            app.session.conv = Some(Conversation { agent: "claude", id: "c1".into(), file: transcript.clone(), ..Default::default() });
            app.input.set("one");
            key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
            takes(&mut app, Msg::Delivered(0));
            takes(&mut app, Msg::Ended(0, "out of credits".into(), None));
            assert_eq!((app.input.text.as_str(), places(&app, "one")), ("", (0, left)), "{at}");
            assert_eq!(app.session.note.starts_with("Delivery unconfirmed"), left == 1, "{}", app.session.note);
            // why it ended is said either way
            assert!(app.session.note.contains("out of credits"), "{}", app.session.note);
        }
        // held for one that was starting: it never went
        fresh();
        let mut app = open("c1", PANE);
        app.input.set("one");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        app.session.first = Some("one".into());
        takes(&mut app, Msg::Ended(0, String::new(), None));
        assert_eq!(app.input.text, "one");
    });
}

/// The agent dropped a letter of it, so its turn is not known as this message's.
#[test]
fn a_message_whose_turn_is_not_known_keeps_no_other_mallee_waiting() {
    alone("killed::a_message_whose_turn_is_not_known_keeps_no_other_mallee_waiting", || {
        let mut app = open("c1", PANE);
        app.input.set("one");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.lets_go().is_none(), "it is still on its way");
        hears(&mut app, "on");
        assert!(app.outgoing.is_some() && app.session.pending.is_none());
        assert!(app.lets_go().is_none(), "it is still typed");
        takes(&mut app, Msg::PlanReplied);
        app.question.sending = true;
        assert!(app.lets_go().is_none(), "an answer is on its way");
        app.question.sending = false;
        assert_eq!(app.lets_go(), Some(Ok(())));
        drop(app);
        // offered by the next one, and never sent by itself
        let mut app = open("c1", PANE);
        app.put_words_back();
        assert!(app.session.note.starts_with("Delivery unconfirmed"), "{}", app.session.note);
        assert_eq!(places(&app, "one"), (0, 1));
        turns_ends(&mut app);
        assert!(app.outgoing.is_none() && app.session.pending.is_none() && app.input.text.is_empty());
        assert_eq!(places(&app, "one"), (0, 1));
        // a command that waited has no turn at all
        fresh();
        let mut app = open("c1", PANE);
        wait(&mut app, &["/compact"]);
        turns_ends(&mut app);
        assert!(app.outgoing.is_some() && app.session.pending.is_none());
        assert!(app.lets_go().is_none(), "it is still typed");
        takes(&mut app, Msg::PlanReplied);
        assert_eq!(app.lets_go(), Some(Ok(())));
    });
}

/// A stop in the agent's own terminal drops what waited there: no turn of it ever comes.
#[test]
fn a_message_that_never_arrives_keeps_no_other_waiting() {
    alone("killed::a_message_that_never_arrives_keeps_no_other_waiting", || {
        let mut app = open("c1", PANE);
        app.put_words_back();
        app.input.set("one");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let sent = |app: &App| app.outgoing.as_ref().map(|(_, input)| input.text.clone());
        app.input.set("two");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!((sent(&app).as_deref(), app.input.text.as_str(), app.session.sends), (Some("one"), "two", 1), "just sent");
        (app.session.sent, app.session.busy) = (None, false);
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!((sent(&app).as_deref(), app.input.text.as_str(), app.session.sends), (Some("one"), "two", 1), "still being typed: refused, it would hand back the wrong words");
        takes(&mut app, Msg::PlanReplied);
        (app.session.sent, app.session.busy) = (None, false);
        assert_eq!(app.session.sends, 1, "nothing goes by itself");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!((sent(&app).as_deref(), app.input.text.as_str(), app.session.sends), (Some("two"), "", 2));
        assert_eq!(app.session.pending.as_deref(), Some("two"));
        // the first is kept, to choose, and said so; the second's turn doesn't take it away
        assert!(app.session.note.starts_with("Delivery unconfirmed"), "{}", app.session.note);
        assert_eq!(places(&app, "one"), (0, 1));
        hears(&mut app, "two");
        app.put_words_back();
        assert!(app.outgoing.is_none());
        assert_eq!((places(&app, "one"), places(&app, "two"), app.session.sends), ((0, 1), (0, 0), 2));
        // it came after all
        hears(&mut app, "one");
        app.put_words_back();
        assert_eq!((app.session.note.as_str(), places(&app, "one")), ("", (0, 0)));
    });
}

#[test]
fn a_turn_that_comes_late_confirms_its_message() {
    alone("killed::a_turn_that_comes_late_confirms_its_message", || {
        let mut app = open("c1", PANE);
        wait(&mut app, &["one"]);
        turns_ends(&mut app);
        drop(app);
        let mut app = open("c1", PANE);
        app.session.note = "something else".into();
        app.put_words_back();
        assert!(app.session.note.starts_with("Delivery unconfirmed"), "{}", app.session.note);
        app.put_words_back();
        assert!(app.session.note.starts_with("Delivery unconfirmed"));
        hears(&mut app, "one");
        app.put_words_back();
        assert_eq!((app.session.note.as_str(), places(&app, "one")), ("", (0, 0)));
    });
}

#[test]
fn a_message_taken_from_the_queue_or_put_in_it_is_in_one_place() {
    alone("killed::a_message_taken_from_the_queue_or_put_in_it_is_in_one_place", || {
        let does: [(&str, fn(&mut App)); 3] = [
            ("queued", |app| {
                app.session.busy = true;
                app.input.set("one");
                key(app, KeyCode::Enter, KeyModifiers::ALT);
            }),
            ("taken back", |app| key(app, KeyCode::Up, KeyModifiers::ALT)),
            ("sent by a key", |app| key(app, KeyCode::Enter, KeyModifiers::NONE)),
        ];
        for (what, does) in does {
            at_every_step(|| {
                let mut app = open("c1", PANE);
                if what == "queued" {
                    app.input.set("one");
                    let scope = app.draft_path();
                    drafts::checkpoint(&mut app.draft, &scope, &app.input).unwrap();
                } else { wait(&mut app, &["one"]); }
                app
            }, does, |n, app| {
                let told = u64::from(app.session.sends);
                drop(app);
                let mut app = open("c1", PANE);
                app.put_words_back();
                let (goes, yours) = places(&app, "one");
                assert_eq!(goes + yours, 1, "{what}, step {n}: ({goes}, {yours})");
                assert!(told == 0 || goes == 0, "{what}, step {n}: goes twice");
            });
        }
    });
}

#[test]
fn queues_of_two_windows_become_one_with_each_message_once() {
    alone("killed::queues_of_two_windows_become_one_with_each_message_once", || {
        at_every_step(|| {
            let (mut a, mut b) = (open("c1", PANE), open("c1", PANE));
            wait(&mut a, &["one"]);
            wait(&mut b, &["two"]);
            open("c1", PANE)
        }, App::put_words_back, |n, app| {
            drop(app);
            let mut app = open("c1", PANE);
            app.put_words_back();
            assert_eq!((places(&app, "one"), places(&app, "two")), ((1, 0), (1, 0)), "step {n}");
        });
    });
}

#[test]
fn a_message_for_a_thread_with_no_id_yet_goes_to_no_other() {
    alone("killed::a_message_for_a_thread_with_no_id_yet_goes_to_no_other", || {
        let set_up = |then: (&'static str, &'static str)| move || {
            let mut app = open("", PANE);
            wait(&mut app, &["one", "two"]);
            drop(app);
            open(then.0, then.1)
        };
        // another new thread: offered, and nothing waits to go by itself
        at_every_step(set_up(("", "")), App::put_words_back, |n, app| {
            drop(app);
            let mut app = open("", "");
            app.put_words_back();
            assert_eq!((places(&app, "one"), places(&app, "two")), ((0, 1), (0, 1)), "step {n}");
            assert_eq!(app.input.text, "");
        });
        // another agent's thread: nothing of it
        at_every_step(set_up(("c2", "another pane")), App::put_words_back, |_, app| assert_eq!(places(&app, "one"), (0, 0)));
        // its own, whose id is known now
        at_every_step(set_up(("c1", PANE)), App::put_words_back, |n, app| {
            drop(app);
            let mut app = open("c1", PANE);
            app.put_words_back();
            assert_eq!((places(&app, "one"), places(&app, "two")), ((1, 0), (1, 0)), "step {n}");
        });
        // found while mallee runs
        at_every_step(|| { let mut app = open("", PANE); wait(&mut app, &["one"]); app }, |app| {
            app.session.target.lock().unwrap().conversation = "c1".into();
            app.keep_queue();
        }, |n, app| {
            drop(app);
            let mut app = open("c1", PANE);
            app.put_words_back();
            assert_eq!(places(&app, "one"), (1, 0), "step {n}");
        });
    });
}

#[test]
fn a_draft_for_a_thread_with_no_id_yet_stays_with_it() {
    alone("killed::a_draft_for_a_thread_with_no_id_yet_stays_with_it", || {
        let typed = |app: &mut App, words: &str| {
            let scope = app.draft_path();
            app.input.set(words);
            drafts::checkpoint(&mut app.draft, &scope, &app.input).unwrap();
        };
        let set_up = |then: (&'static str, &'static str)| move || {
            let mut app = open("", PANE);
            typed(&mut app, "one");
            drop(app);
            open(then.0, then.1)
        };
        // another new thread: there to choose, not in its field
        at_every_step(set_up(("", "")), App::put_words_back, |n, app| {
            drop(app);
            let mut app = open("", "");
            app.put_words_back();
            assert_eq!(app.input.text, "", "step {n}");
            assert!(app.session.note.contains("recover private draft"), "{}", app.session.note);
            app.recover_draft();
            assert_eq!(app.input.text, "one", "step {n}");
        });
        // the page's own words come back, and the others are still there to choose
        let own = set_up(("", ""))();
        drop(own);
        let mut app = open("", "");
        typed(&mut app, "two");
        drop(app);
        let mut app = open("", "");
        app.put_words_back();
        assert_eq!(app.input.text, "two");
        assert!(app.session.note.contains("recover private draft"), "{}", app.session.note);
        drop(app);
        // another agent's thread has nothing of it; its own has it in the field
        at_every_step(set_up(("c2", "another pane")), App::put_words_back, |_, app| assert_eq!((app.input.text.as_str(), app.session.note.as_str()), ("", "")));
        at_every_step(set_up(("c1", PANE)), App::put_words_back, |n, app| {
            drop(app);
            let mut app = open("c1", PANE);
            app.put_words_back();
            assert_eq!(app.input.text, "one", "step {n}");
        });
        // the first message, sent from the page of a new thread: with the thread it began
        at_every_step(|| {
            let mut app = open("", "");
            typed(&mut app, "one");
            app.submit();
            assert!(app.outgoing.is_some());
            app
        }, |app| {
            app.session.target.lock().unwrap().pane = PANE.into();
            app.pane_run.replace((PANE.into(), Some("its agent".into())));
            app.put_words_back();
            app.session.target.lock().unwrap().conversation = "c1".into();
            app.put_words_back();
        }, |n, app| {
            drop(app);
            let all = std::fs::read_dir(mallee::config_file("terminal-drafts")).unwrap().count();
            assert_eq!(all, 1, "step {n}");
            if n < 2 { return; }
            let mut app = open("c1", PANE);
            app.put_words_back();
            assert_eq!(places(&app, "one"), (0, 1), "step {n}");
            assert!(app.session.note.starts_with("Delivery unconfirmed"));
        });
    });
}

#[test]
fn words_come_back_also_from_a_thread_left_before_its_conversation_was_known() {
    alone("killed::words_come_back_also_from_a_thread_left_before_its_conversation_was_known", || {
        for known in [false, true] {
            let mut app = open("c1", PANE);
            app.put_words_back();
            app.input.set("half a message");
            assert!(app.leave_thread() && app.input.text.is_empty());
            // a sub's thread in front, for a moment or longer
            let goes = |app: &mut App, pane: &str, conversation: &str| {
                let mut t = app.session.target.lock().unwrap();
                (t.pane, t.conversation) = (pane.into(), conversation.into());
            };
            goes(&mut app, "the sub's pane", if known { "c2" } else { "" });
            app.put_words_back();
            assert!(app.input.text.is_empty());
            assert!(app.leave_thread());
            goes(&mut app, PANE, "c1");
            // a list opened before they are back: they don't go into its filter, where closing it would lose them
            app.open_filter(crate::Overlay::Palette);
            app.put_words_back();
            assert!(app.input.text.is_empty() && app.draft.is_none());
            app.close_filter();
            app.put_words_back();
            assert_eq!(app.input.text, "half a message", "{known}: {}", app.session.note);
            // once only
            app.put_words_back();
            assert_eq!(app.input.text, "half a message");
            app.input.clear();
            app.keep_yours().unwrap();
        }
    });
}

#[test]
fn what_is_kept_of_an_agent_not_known_or_dead_is_offered() {
    alone("killed::what_is_kept_of_an_agent_not_known_or_dead_is_offered", || {
        let typed = |app: &mut App| {
            wait(app, &["two"]);
            let scope = app.draft_path();
            app.input.set("one");
            drafts::checkpoint(&mut app.draft, &scope, &app.input).unwrap();
        };
        let offered = |what: &str| {
            let mut app = open("", "");
            app.put_words_back();
            assert_eq!((app.input.text.as_str(), app.session.queue.len()), ("", 0), "{what}");
            assert!(app.session.note.contains("recover private draft"), "{what}: {}", app.session.note);
            app.recover_draft();
            assert!(app.input.text == "one" || !app.draft_choices.is_empty(), "{what}");
            fresh();
        };
        // its process is not known: with this mallee only, until the thread has its id
        let mut app = open("", "%9");
        typed(&mut app);
        app.put_words_back();
        assert_eq!(app.input.text, "one");
        drop(app);
        let mut app = open("c1", "%9");
        app.put_words_back();
        assert_eq!((app.input.text.as_str(), app.session.queue.len()), ("", 0));
        drop(app);
        offered("not known");
        let mut app = open("", "%9");
        typed(&mut app);
        app.session.target.lock().unwrap().conversation = "c1".into();
        app.put_words_back();
        app.keep_queue();
        assert_eq!((app.input.text.as_str(), app.session.queue.len()), ("one", 1));
        drop(app);
        fresh();

        // a pane kept open after its agent ended
        let socket = std::env::current_dir().unwrap().join("s");
        unsafe { std::env::set_var("MALLEE_MUX_TMUX_SOCKET", &socket) };
        let tmux = |args: &[&str]| {
            let out = std::process::Command::new("tmux").arg("-S").arg(&socket).args(["-f", "/dev/null"]).args(args).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        let pane = tmux(&["new-session", "-d", "-s", "a", "-n", "codex", "-P", "-F", "#{pane_id}", "sleep 600", ";", "set-option", "-w", "remain-on-exit", "on"]);
        let mut app = open("", &pane);
        typed(&mut app);
        assert!(app.pane_run.borrow().1.is_some());
        drop(app);
        let mut page = open("", "");
        page.put_words_back();
        assert_eq!(page.session.note, "", "it runs: they are its own");
        drop(page);
        let pid = tmux(&["display-message", "-p", "-t", &pane, "#{pane_pid}"]);
        assert!(std::process::Command::new("kill").arg(&pid).status().unwrap().success());
        for _ in 0..100 {
            if tmux(&["display-message", "-p", "-t", &pane, "#{pane_dead}"]) == "1" { break; }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(mux::try_all_panes().unwrap().len(), 1);
        offered("dead");
        tmux(&["kill-session", "-t", "a"]);
    });
}

#[test]
fn a_turn_said_before_is_not_the_one_just_sent() {
    alone("killed::a_turn_said_before_is_not_the_one_just_sent", || {
        let sends = |live: bool, conversation: &str| {
            let mut app = open(conversation, PANE);
            if !live { app.session.live.clear(); }
            app.input.set("go on");
            app.submit();
            assert!(app.outgoing.is_some());
            app
        };
        let told = Cell::new(0);
        let hears = |app: &mut App, n: u64, at: &str| {
            let (tx, rx) = mpsc::channel();
            app.session.rx = rx;
            tx.send(Msg::Turns(0, vec![*asked(n, "go on", at)])).unwrap();
            app.drain();
            told.set(told.get() + 1);
            app.outgoing.is_none()
        };
        // read again from its start, with no time
        assert!(!hears(&mut sends(false, "c1"), 2, ""));
        // the thread was here, or is new
        assert!(hears(&mut sends(true, "c1"), 2, ""));
        assert!(hears(&mut sends(false, ""), 1, ""));
        // a time says it
        assert!(!hears(&mut sends(false, "c1"), 2, "2020-01-01T00:00:00Z"));
        assert!(hears(&mut sends(false, "c1"), 2, "2099-01-01T00:00:00Z"));
        assert_eq!(told.get(), 5);
    });
}

#[test]
fn an_image_added_to_words_put_back_stays_with_them() {
    alone("killed::an_image_added_to_words_put_back_stays_with_them", || {
        for touched in [false, true] {
            let mut app = open("c1", PANE);
            app.input.set("look");
            let scope = app.draft_path();
            drafts::checkpoint(&mut app.draft, &scope, &app.input).unwrap();
            drop(app);
            let mut app = open("c1", PANE);
            app.put_words_back();
            assert_eq!(app.input.text, "look");
            if touched { app.input.images.push("/tmp/peas.png".into()); }
            app.session.target.lock().unwrap().conversation = "c2".into();
            app.put_words_back();
            assert_eq!(app.input.images.len(), usize::from(touched));
            app.input.clear();
            drafts::checkpoint(&mut app.draft, &scope, &app.input).unwrap();
            let _ = std::fs::remove_dir_all(mallee::config_file("terminal-drafts"));
        }
    });
}

#[test]
fn comments_kept_by_two_windows_are_both_offered() {
    alone("killed::comments_kept_by_two_windows_are_both_offered", || {
        let root = std::env::current_dir().unwrap();
        let scope = App::path_of(&root, "terminal-reviews", "worktree");
        let mut kept = [None, None];
        for (file, words) in kept.iter_mut().zip(["why corn", "why peas"]) {
            let images = vec!["a.rs:1".into(), words.to_string()];
            drafts::checkpoint(file, &scope, &compose::Composer { images, ..Default::default() }).unwrap();
        }
        drop(kept);
        let mut app = open("c1", PANE);
        app.review = Some(review::Review::kept(root, "worktree"));
        app.keep_comment();
        let held = app.review.as_ref().unwrap().unsent().images.join("\n");
        assert!(held.contains("why corn") && held.contains("why peas"), "{held}");
        app.keep_comment();
        drop(app);
        assert_eq!(drafts::available(&scope).unwrap().len(), 1);
        // killed while the two become one
        let root = std::env::current_dir().unwrap();
        let opened = || {
            let mut app = open("c1", PANE);
            app.review = Some(review::Review::kept(root.clone(), "worktree"));
            app
        };
        let steps = at_every_step(|| {
            let mut kept = [None, None];
            for (file, words) in kept.iter_mut().zip(["why corn", "why peas"]) {
                let images = vec!["a.rs:1".into(), words.to_string()];
                drafts::checkpoint(file, &scope, &compose::Composer { images, ..Default::default() }).unwrap();
            }
            opened()
        }, App::keep_comment, |n, app| {
            drop(app);
            let mut app = opened();
            app.keep_comment();
            let held = app.review.as_ref().unwrap().unsent().images[1..].join("\n");
            for words in ["why corn", "why peas"] { assert_eq!(held.matches(words).count(), 1, "step {n}: {held}"); }
        });
        assert!(steps >= 2, "{steps}");
    });
}

#[test]
fn a_turn_is_the_message_only_where_it_is_known_to_have_come_after() {
    alone("killed::a_turn_is_the_message_only_where_it_is_known_to_have_come_after", || {
        let (draft, input) = drafts::unqueued(&mallee::config_file("terminal-drafts").join("c1"), &"one".to_string().into(), true).unwrap();
        for (at, n, since, is) in [
            ("2099-01-01T00:00:00.000Z", 1, None, true),
            ("2020-01-01T00:00:00.000Z", 9, Some(0), false),
            ("", 9, None, false),
            ("", 9, Some(9), false),
            ("", 10, Some(9), true),
        ] {
            assert_eq!(has_turn(&draft, &input, std::iter::once(&*asked(n, "one", at)), since), is, "{at} {n} {since:?}");
            assert!(!has_turn(&draft, &input, std::iter::once(&*asked(n, "two", at)), since));
        }
    });
}

#[test]
fn a_thread_is_left_stopped_or_ended_under_one_rule() {
    alone("killed::a_thread_is_left_stopped_or_ended_under_one_rule", || {
        let does: [(&str, fn(&mut App) -> bool); 3] = [
            ("left", App::leave_thread),
            ("stopped", |app| app.keep_draft().is_ok()),
            ("ended", App::can_end),
        ];
        for (how, does) in does {
            let on_its_way: [(&str, fn(&mut App)); 4] = [
                ("a message", |app| app.session.pending = Some("one".into())),
                ("first words", |app| app.session.first = Some("one".into())),
                ("an answer", |app| app.question.sending = true),
                ("a command begun", |app| app.input.set("/model")),
            ];
            for (what, with) in on_its_way {
                let mut app = open("c1", PANE);
                with(&mut app);
                assert!(!does(&mut app), "{how} with {what}");
            }
            // a palette is open over a draft: the draft is kept, what it is searched for is not
            fresh();
            let mut app = open("c1", PANE);
            app.input.set("one");
            app.open_palette();
            app.input.set("theme");
            assert!(does(&mut app), "{how}: {}", app.session.note);
            drop(app);
            let mut app = open("c1", PANE);
            app.put_words_back();
            assert_eq!((places(&app, "one").1 > 0, places(&app, "theme")), (true, (0, 0)), "{how}");
        }
    });
}

/// Two windows say they have the thread picked, so it is refused after the one here was left.
#[test]
fn a_thread_that_is_refused_leaves_what_was_written_in_the_field() {
    alone("killed::a_thread_that_is_refused_leaves_what_was_written_in_the_field", || {
        let here = std::env::current_dir().unwrap().to_string_lossy().into_owned();
        let tmux = |args: &[&str]| String::from_utf8(Command::new("tmux").args(args).output().unwrap().stdout).unwrap().trim().to_string();
        for name in ["a", "b"] {
            let pane = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "-s", name, "-c", &here, "sleep 60"]);
            for (label, says) in [("@mallee_agent", "claude"), ("@mallee_session", "c9")] { tmux(&["set-option", "-p", "-t", &pane, label, says]); }
        }
        let mut app = open("c1", PANE);
        let conv = Conversation { agent: "claude", id: "c9".into(), cwd: here, ..Default::default() };
        app.session.heads = vec![head(conv, &[])];
        app.put_words_back();
        app.input.set("one");
        // (as words put back and not touched since)
        app.put_back = Some(app.input.clone());
        app.take_up("c9", false);
        app.put_words_back();
        for name in ["a", "b"] { tmux(&["kill-session", "-t", name]); }
        assert!(app.session.note.contains("open in two places"), "{}", app.session.note);
        assert_eq!((app.input.text.as_str(), app.session.target().conversation.as_str()), ("one", "c1"));
        // one draft still, the field's
        assert!(app.draft.is_some() && drafts::available(&app.draft_path()).unwrap().is_empty());
    });
}

/// The list read before one window took the thread up: it is joined there, not refused as open.
#[test]
fn a_thread_taken_up_since_the_list_was_read_is_joined() {
    alone("killed::a_thread_taken_up_since_the_list_was_read_is_joined", || {
        let here = std::env::current_dir().unwrap().to_string_lossy().into_owned();
        let tmux = |args: &[&str]| String::from_utf8(Command::new("tmux").args(args).output().unwrap().stdout).unwrap().trim().to_string();
        let pane = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "a", "-c", &here, "sleep 60"]);
        for (label, says) in [("@mallee_agent", "claude"), ("@mallee_session", "c9")] { tmux(&["set-option", "-p", "-t", &pane, label, says]); }
        let mut app = open("c1", PANE);
        let conv = Conversation { agent: "claude", id: "c9".into(), cwd: here, ..Default::default() };
        app.session.heads = vec![head(conv, &[])];
        app.take_up("c9", false);
        tmux(&["kill-session", "-t", "a"]);
        assert_eq!((app.session.target().pane, app.session.starting.is_some()), (pane, false), "{}", app.session.note);
    });
}

/// Its label says the thread picked, its own process another since a /clear there: it isn't joined for that thread.
#[test]
fn an_agent_that_went_on_to_another_thread_is_not_joined_for_the_one_it_left() {
    alone("killed::an_agent_that_went_on_to_another_thread_is_not_joined_for_the_one_it_left", || {
        let here = std::env::current_dir().unwrap().to_string_lossy().into_owned();
        let tmux = |args: &[&str]| String::from_utf8(Command::new("tmux").args(args).output().unwrap().stdout).unwrap().trim().to_string();
        // (the second says nothing, so that no claude is started here: it may have the thread)
        let [pane, _] = ["a", "b"].map(|name| {
            let pane = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "-s", name, "-c", &here, "exec sleep 60"]);
            tmux(&["set-option", "-p", "-t", &pane, "@mallee_agent", "claude"]);
            pane
        });
        tmux(&["set-option", "-p", "-t", &pane, "@mallee_conv", "c9"]);
        let says = std::path::Path::new(&std::env::var("HOME").unwrap()).join(".claude/sessions");
        std::fs::create_dir_all(&says).unwrap();
        std::fs::write(says.join(format!("{}.json", mux::pid(&pane).unwrap())), r#"{"sessionId":"c10"}"#).unwrap();
        let mut app = open("c1", PANE);
        let conv = Conversation { agent: "claude", id: "c9".into(), cwd: here, active: mallee::session::now(), ..Default::default() };
        app.session.heads = vec![head(conv, &mux::all_panes())];
        app.input.set("one");
        app.take_up("c9", false);
        let label = mux::tagged(&pane, "conv");
        for name in ["a", "b"] { tmux(&["kill-session", "-t", name]); }
        assert_eq!((app.session.target().conversation.as_str(), app.input.text.as_str(), label.as_str()), ("c1", "one", "c10"), "{}", app.session.note);
        assert!(app.session.note.contains("may be this one"), "{}", app.session.note);
    });
}

/// The dashboard over two worktrees: another agent at work in `side`, in this conversation.
fn beside(thread: &str) -> App {
    let mut app = open("c1", PANE);
    app.dash = true;
    let main = app.session.root.to_string_lossy().into_owned();
    let side = places::Worktree {
        name: "side".into(), path: format!("{main}.side"),
        windows: vec![places::Window { pane: "%9".into(), name: "codex".into(), kind: "agent".into(), agent: "codex".into(), ..Default::default() }],
        ..Default::default()
    };
    app.world = Some(PlaceState { worktrees: vec![places::Worktree { name: "main".into(), path: main, main: true, ..Default::default() }, side], ..Default::default() });
    in_side(&mut app, thread, true);
    app.next_back();
    app
}

fn in_side(app: &mut App, thread: &str, working: bool) {
    let key = inbox_key("local", &format!("{}.side", app.session.root.display()), "%9");
    app.details.insert(key, Detail { pane: "%9".into(), thread: thread.into(), working, ..Default::default() });
}

/// Its turn ends.
fn rests(app: &mut App, thread: &str) {
    in_side(app, thread, false);
    app.run_queue();
}

/// What is there for `side` and how it stands: waiting to go by itself, or yours.
fn for_side(app: &App) -> Vec<(&str, bool)> {
    app.queued.iter().map(|q| (q.words.as_str(), matches!(q.telling, Telling::Waits(_)))).collect()
}

/// ⌥↑, with the dashboard closed.
fn takes_it_back(app: &mut App) {
    app.dash = false;
    key(app, KeyCode::Up, KeyModifiers::ALT);
}

fn slow() -> String { format!("mini is slow. It {} there.", mallee::remote::machine::MAYBE_SENT) }

#[test]
fn esc_takes_back_words_that_wait_for_an_agent_that_starts() {
    alone("killed::esc_takes_back_words_that_wait_for_an_agent_that_starts", || {
        for (code, with) in [(KeyCode::Esc, KeyModifiers::NONE), (KeyCode::Char('c'), KeyModifiers::CONTROL)] {
            let mut app = open("c1", PANE);
            app.outgoing = Some(drafts::unqueued(&app.draft_path(), &"one".to_string().into(), true).unwrap());
            (app.session.first, app.session.pending, app.session.busy) = (Some("one".into()), Some("one".into()), true);
            key(&mut app, code, with);
            assert_eq!((app.input.text.as_str(), app.session.first.as_deref(), app.quit), ("one", None, false), "{}", app.session.note);
        }
    });
}

#[test]
fn a_queue_that_cannot_be_read_is_said_and_stays() {
    alone("killed::a_queue_that_cannot_be_read_is_said_and_stays", || {
        let mut app = open("c1", PANE);
        let broken = app.here("terminal-queues").with_extension("0123456789abcdef");
        std::fs::create_dir_all(broken.parent().unwrap()).unwrap();
        std::fs::write(&broken, "[\"half").unwrap();
        app.queue_back();
        assert!(app.session.note.contains("can't be read") && app.session.note.contains("0123456789abcdef"), "{}", app.session.note);
        assert_eq!(std::fs::read_to_string(&broken).unwrap(), "[\"half");
        // beside what is said of a draft kept there too, and where none of its files can be looked at
        let scope = app.draft_path();
        drop(drafts::unqueued(&scope, &"one".to_string().into(), true).unwrap());
        let folder = broken.parent().unwrap();
        for whole in [false, true] {
            if whole {
                std::fs::remove_dir_all(folder).unwrap();
                std::fs::write(folder, "").unwrap();
            }
            let mut app = open("c1", PANE);
            app.put_words_back();
            assert!(app.session.note.starts_with("What waited here can't be read") && app.session.note.contains("Delivery unconfirmed"), "{whole}: {}", app.session.note);
            if !whole { continue; }
            hears(&mut app, "one");
            app.put_words_back();
            assert!(app.session.note.starts_with("What waited here can't be read") && !app.session.note.contains("Delivery"), "{}", app.session.note);
        }
    });
}

#[test]
fn a_command_of_mallees_own_is_never_queued_for_the_agent() {
    alone("killed::a_command_of_mallees_own_is_never_queued_for_the_agent", || {
        let mut app = open("c1", PANE);
        for (typed, own) in [("/open ../shop", true), ("/memory", true), ("/next side go on", true), ("/openly", false), ("/model", false), ("open it", false)] {
            app.input.set(typed);
            assert_eq!(app.own_command(), own, "{typed}");
        }
    });
}

#[test]
fn a_message_for_another_agent_that_cannot_be_read_is_said_and_stays() {
    alone("killed::a_message_for_another_agent_that_cannot_be_read_is_said_and_stays", || {
        let mut app = beside("t1");
        app.say_next("side", "one".into());
        let scope = app.next_scope();
        drop(app);
        let broken = scope.with_extension("0123456789abcdef");
        std::fs::write(&broken, "[\"half").unwrap();
        let app = beside("t1");
        assert_eq!(for_side(&app), [("one", true)], "the others are there");
        assert!(app.session.note.contains("can't be read") && app.session.note.contains("0123456789abcdef"), "{}", app.session.note);
        assert_eq!(std::fs::read_to_string(broken).unwrap(), "[\"half");
    });
}

#[test]
fn words_for_another_agent_are_said_once_at_most() {
    alone("killed::words_for_another_agent_are_said_once_at_most", || {
        let set_up = || {
            let mut app = beside("t1");
            app.say_next("side", "one".into());
            app.say_next("side", "two".into());
            assert_eq!(for_side(&app), [("one", true), ("two", true)]);
            app
        };
        let steps = at_every_step(set_up, |app| {
            rests(app, "t1");
            app.told(app.queued[0].id, "side".into(), Ok(()));
        }, |n, app| {
            // marked as sent, or let go of: it may have been said
            let said = app.queued.iter().find(|q| q.words == "one").is_none_or(|q| q.kept.as_ref().unwrap().name().starts_with("sent-"));
            drop(app);
            let app = beside("t1");
            let there = for_side(&app);
            let one: Vec<_> = there.iter().filter(|(words, _)| *words == "one").collect();
            assert!(if said { one.iter().all(|(_, goes)| !goes) } else { one.len() == 1 && one[0].1 }, "step {n}: {there:?}");
            assert_eq!(there.iter().filter(|(words, _)| *words == "two").count(), 1, "step {n}");
        });
        assert!(steps >= 2, "{steps}");
        // refused, it waits again; one that may be there is yours, now and after a restart
        for (said, goes) in [("mini is offline.".to_string(), true), (slow(), false)] {
            fresh();
            let mut app = set_up();
            rests(&mut app, "t1");
            assert!(app.queued[0].telling == Telling::Now);
            app.told(app.queued[0].id, "side".into(), Err(said));
            assert_eq!(for_side(&app), [("one", goes), ("two", true)]);
            drop(app);
            assert_eq!(for_side(&beside("t1")), [("one", goes), ("two", true)]);
        }
        // a second window of the project does not say them as well
        fresh();
        let _first = set_up();
        assert!(beside("t1").queued.is_empty());
    });
}

/// `hc send` pastes and presses Enter in one go, and can fail after that.
#[test]
fn words_herdr_sent_and_then_failed_on_are_not_said_again() {
    alone("killed::words_herdr_sent_and_then_failed_on_are_not_said_again", || {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::current_dir().unwrap();
        let rule = "─".repeat(40);
        std::fs::write("screen", format!("● Done.\n{rule}\n❯ \n{rule}\n  ⏸ manual mode on\n")).unwrap();
        // hc's own commands, and no server: a claude at its prompt in terminal t1, in conversation t1
        std::fs::write("hc", r#"#!/bin/sh
cd "$HOME"
case $1 in
get) echo '{"address":"t1","state":"live","labels":{"mallee":"1","mallee_agent":"claude","mallee_state":"done","mallee_session":"t1"}}' ;;
ls) echo '{"terminals":[{"address":"t1"}]}' ;;
read) cat screen ;;
send) echo "$3" >> sent; echo "server lost" >&2; exit 1 ;;
*) exit 1 ;;
esac
"#).unwrap();
        std::fs::set_permissions("hc", std::fs::Permissions::from_mode(0o700)).unwrap();
        // SAFETY: this process runs only this test, and it has begun no thread yet
        unsafe {
            std::env::set_var("PATH", format!("{}:/usr/bin:/bin", home.display()));
            std::env::set_var("MALLEE_MUX", "hc");
            std::env::remove_var("HC_TERMINAL_SOCKET");
        }
        let mut app = beside("t1");
        app.say_next("side", "one".into());
        // (what this begins is for a terminal that isn't there: the words are said by hand below)
        rests(&mut app, "t1");
        assert!(app.queued[0].telling == Telling::Now);
        let said = mux::say_in("t1", "claude", "t1", "one", false);
        assert!(said.as_ref().is_err_and(|e| e.contains("server lost")), "{said:?}");
        app.told(app.queued[0].id, "side".into(), said);
        assert_eq!(for_side(&app), [("one", false)], "{}", app.session.note);
        drop(app);
        let mut app = beside("t1");
        rests(&mut app, "t1");
        assert_eq!(for_side(&app), [("one", false)]);
        assert_eq!(std::fs::read_to_string("sent").unwrap(), "one\n");
    });
}

#[test]
fn words_for_another_agent_go_to_no_other_conversation() {
    alone("killed::words_for_another_agent_go_to_no_other_conversation", || {
        let queue = |thread: &str| {
            fresh();
            let mut app = beside(thread);
            app.say_next("side", "one".into());
            app
        };
        // while it waits, and after a restart
        let mut app = queue("t1");
        rests(&mut app, "t2");
        assert_eq!(for_side(&app), [("one", false)]);
        drop(app);
        let mut app = beside("t2");
        rests(&mut app, "t2");
        assert_eq!(for_side(&app), [("one", false)]);
        drop(app);
        // its own again
        let mut app = beside("t1");
        rests(&mut app, "t1");
        assert!(app.queued[0].telling == Telling::Now);
        // not known as it was written: yours, whatever is known later, and after a restart
        let mut app = queue("");
        assert!(app.session.note.contains("does not say which thread"), "{}", app.session.note);
        rests(&mut app, "t2");
        assert_eq!(for_side(&app), [("one", false)]);
        drop(app);
        let mut app = beside("t2");
        rests(&mut app, "t2");
        assert_eq!(for_side(&app), [("one", false)]);
        // it left while they were on their way: refused where they are typed, here, there, and by a mallee there that
        // can't check
        for why in [format!("The agent {}. Nothing was sent.", mux::ANOTHER), next::told_there("mallee worktree <read|answer|tell> <dir>".into())] {
            let mut app = queue("t1");
            rests(&mut app, "t1");
            app.told(app.queued[0].id, "side".into(), Err(why));
            assert_eq!(for_side(&app), [("one", false)]);
            // (mux::ANOTHER keeps the old word: an older mallee on another machine says it, and it is matched)
            assert!(app.session.note.contains("conversation") || app.session.note.contains("thread"), "{}", app.session.note);
        }
        // an opencode whose window does not say it, whatever is remembered of it
        fresh();
        let opencode = || {
            let mut app = beside("t1");
            app.world.as_mut().unwrap().worktrees[1].windows[0].agent = "opencode".into();
            app
        };
        let mut app = opencode();
        app.say_next("side", "one".into());
        rests(&mut app, "t1");
        assert_eq!(for_side(&app), [("one", false)]);
    });
}

#[test]
fn words_for_another_agent_taken_back_are_not_lost_or_doubled() {
    alone("killed::words_for_another_agent_taken_back_are_not_lost_or_doubled", || {
        let set_up = || { let mut app = beside("t1"); app.say_next("side", "one".into()); app };
        at_every_step(set_up, takes_it_back, |n, app| {
            drop(app);
            assert_eq!(for_side(&beside("t1")).len(), 1, "step {n}");
        });
        // in the field when Mallee ended: yours, not said by itself
        fresh();
        let mut app = set_up();
        takes_it_back(&mut app);
        assert_eq!((app.input.text.as_str(), app.queued.len()), ("/next side one", 0));
        drop(app);
        let mut app = beside("t1");
        assert_eq!(for_side(&app), [("one", false)]);
        // changed and queued again, it is one message still, wherever that is cut off
        at_every_step(|| {
            let mut app = set_up();
            takes_it_back(&mut app);
            key(&mut app, KeyCode::Char('!'), KeyModifiers::NONE);
            app
        }, |app| key(app, KeyCode::Enter, KeyModifiers::NONE), |n, now| {
            drop(now);
            let app = beside("t1");
            let there = for_side(&app);
            assert!(there.len() == 1 && (there[0].0 == "one!" || !there[0].1), "step {n}: {there:?}");
        });
        // made into another command, or one that is refused: there till its words are somewhere else
        for typed in ["/all one", "/next side", "/next", "/all", "/theme one"] {
            fresh();
            app = set_up();
            takes_it_back(&mut app);
            app.input.set(typed);
            app.keep_queue();
            if typed != "/all one" {
                app.submit();
                app.keep_queue();
                assert_eq!(app.input.text, typed);
            }
            drop(app);
            assert_eq!(for_side(&beside("t1")), [("one", false)], "{typed}");
        }
        at_every_step(|| {
            let mut app = set_up();
            takes_it_back(&mut app);
            app.input.set("/all one");
            app
        }, |app| key(app, KeyCode::Enter, KeyModifiers::NONE), |n, now| {
            drop(now);
            let app = beside("t1");
            let there = for_side(&app);
            assert!(!there.is_empty() && there.iter().all(|(words, goes)| *words == "one" && !goes), "step {n}: {there:?}");
        });
        // a message of this thread now: its draft has the words
        fresh();
        app = set_up();
        takes_it_back(&mut app);
        app.input.set("on");
        key(&mut app, KeyCode::Char('e'), KeyModifiers::NONE);
        assert!(app.input.text.contains("on") && app.draft.is_some());
        drop(app);
        assert!(beside("t1").queued.is_empty());
        // let go of by you
        fresh();
        app = set_up();
        takes_it_back(&mut app);
        app.input.clear();
        app.keep_queue();
        drop(app);
        assert!(beside("t1").queued.is_empty());
    });
}

/// Another worktree beside `side`, with an agent whose screen was not read yet.
fn and_far(app: &mut App) {
    let trees = &mut app.world.as_mut().unwrap().worktrees;
    let mut far = trees[1].clone();
    (far.name, far.path, far.windows[0].pane) = ("far".into(), format!("{}.far", trees[0].path), "%8".into());
    trees.push(far);
}

fn tells_all(app: &mut App, words: &str) {
    let to = app.dash_rows().into_iter().filter(|r| !r.here).collect();
    app.say_all(to, words);
}

#[test]
fn words_for_every_agent_are_each_a_message_of_its_own() {
    alone("killed::words_for_every_agent_are_each_a_message_of_its_own", || {
        // one whose conversation is not known is not left out, nor told whatever comes there later
        let set_up = || { let mut app = beside("t1"); and_far(&mut app); app };
        let mut app = set_up();
        tells_all(&mut app, "hi");
        assert!(app.session.note.starts_with("telling 1 agent · 1 not told"), "{}", app.session.note);
        let far = app.queued.iter().find(|q| q.target == "far").unwrap();
        assert!(far.telling == Telling::Look && far.kept.is_some());
        // offline, then in another conversation: not tried again there
        let side = app.queued.iter().find(|q| q.target == "side").unwrap().id;
        app.told(side, "side".into(), Err("mini is offline.".into()));
        assert!(for_side(&app).contains(&("hi", true)));
        rests(&mut app, "t2");
        assert_eq!(for_side(&app), [("hi", false), ("hi", false)]);
        // killed at any step, every one begun is there, and none goes by itself
        at_every_step(set_up, |app| tells_all(app, "hi"), |n, app| {
            let kept = app.queued.len();
            drop(app);
            let app = beside("t1");
            assert!(app.queued.len() >= kept, "step {n}");
            assert!(app.queued.iter().all(|q| q.telling == Telling::Look), "step {n}");
        });

        // the same words twice to one agent: the second is refused first
        fresh();
        let mut app = beside("t1");
        for _ in 0..2 { tells_all(&mut app, "go on"); }
        let (first, second) = (app.queued[0].id, app.queued[1].id);
        app.told(second, "side".into(), Err("mini is offline.".into()));
        assert!(app.queued[0].telling == Telling::Now && matches!(app.queued[1].telling, Telling::Waits(_)));
        app.told(first, "side".into(), Ok(()));
        assert_eq!(app.queued.iter().map(|q| q.id).collect::<Vec<_>>(), [second]);
        drop(app);
        assert_eq!(for_side(&beside("t1")), [("go on", true)]);
    });
}

#[test]
fn a_worktree_with_a_space_in_its_name_is_found_again() {
    alone("killed::a_worktree_with_a_space_in_its_name_is_found_again", || {
        let named = || {
            let mut app = beside("t1");
            app.world.as_mut().unwrap().worktrees[1].name = "my side".into();
            app
        };
        let mut app = named();
        app.say_next("my side", "one\ntwo".into());
        assert_eq!(for_side(&app), [("one\ntwo", true)]);
        // as a mallee before this wrote them
        let scope = app.next_scope();
        for kept in ["to 5 side t1\nthree", "to 6 my side t1\nfour", "to 7 side \nfive"] {
            let (mut file, mut words) = (None, compose::Composer::default());
            words.set(kept);
            drafts::checkpoint(&mut file, &scope, &words).unwrap();
        }
        drop(app);
        let mut app = named();
        let there: Vec<_> = app.queued.iter().map(|q| (q.target.as_str(), q.words.as_str(), q.telling != Telling::Look)).collect();
        assert_eq!(there, [("side", "three", true), ("my side", "four", true), ("side", "five", false), ("my side", "one\ntwo", true)]);
        rests(&mut app, "t1");
        assert!(app.queued[1].telling == Telling::Now);
    });
}

#[test]
fn a_command_of_mallees_own_never_waits_for_this_threads_agent() {
    alone("killed::a_command_of_mallees_own_never_waits_for_this_threads_agent", || {
        let mut app = beside("t1");
        app.session.busy = true;
        app.say_next("side", "one".into());
        takes_it_back(&mut app);
        let queues = |app: &mut App, typed: &str| {
            app.input.set(typed);
            key(app, KeyCode::Enter, KeyModifiers::ALT);
            app.session.queue.iter().map(|q| q.words.clone()).collect::<Vec<_>>()
        };
        // made into no command of these, words taken back stay in the field and on disk
        assert!(app.session.working() && queues(&mut app, "/nxt side one").is_empty());
        assert_eq!((app.input.text.as_str(), app.next_taken.is_some()), ("/nxt side one", true));
        assert!(queues(&mut app, "/next side one").is_empty() && app.next_taken.is_none() && app.input.text.is_empty());
        assert_eq!((app.queued.len(), app.queued[0].target.as_str(), app.queued[0].words.as_str()), (1, "side", "one"));
        assert!(queues(&mut app, "/all two").is_empty() && app.queued.len() == 2);
        // the agent's own, and an image's path first, wait for it as before
        assert_eq!(queues(&mut app, "/compact"), ["/compact"]);
        app.input.images = vec!["/all/a.png".into()];
        assert_eq!(queues(&mut app, "[Image #1] look"), ["/compact", "'/all/a.png' look"]);
        assert_eq!(queues(&mut app, "/places").len(), 2);
        assert!(app.overlay == Overlay::Places);
    });
}

#[test]
fn next_is_for_the_longest_name_it_begins_with() {
    alone("killed::next_is_for_the_longest_name_it_begins_with", || {
        let mut app = beside("t1");
        let trees = &mut app.world.as_mut().unwrap().worktrees;
        let mut my = trees[1].clone();
        trees[1].name = "my side".into();
        (my.name, my.path, my.windows[0].pane) = ("my".into(), format!("{}.my", trees[0].path), "%8".into());
        // one with no agent
        trees.push(places::Worktree { name: "my other".into(), path: format!("{}.other", trees[0].path), ..Default::default() });
        trees.push(my);
        let mut says = |typed: &str| {
            app.input.set(typed);
            app.submit();
            app.queued.drain(..).map(|q| (q.target, q.words)).collect::<Vec<_>>()
        };
        for (typed, target, words) in [
            ("/next my side words  here", "my side", "words  here"), ("/next my side\none\ntwo", "my side", "one\ntwo"),
            ("/next my other words", "my other", "words"), ("/next my sides words", "my", "sides words"), ("/next none words", "none", "words"),
        ] {
            assert_eq!(says(typed), [(target.to_string(), words.to_string())], "{typed}");
        }
        // nothing said: not "side" to `my`
        assert!(says("/next my side").is_empty());
        assert_eq!(app.input.text, "/next my side");
        // the one mallee wrote there stays, whatever follows: `t` on its row, picked in the menu, or taken back
        let sent = |app: &mut App| {
            app.submit();
            app.queued.drain(..).map(|q| (q.target, q.words)).collect::<Vec<_>>()
        };
        let to = |target: &str, words: &str| [(target.to_string(), words.to_string())];
        let on_its_row = |app: &mut App| {
            app.input.clear();
            app.dash = true;
            let row = app.dash_rows().into_iter().find(|r| r.target == "my").unwrap();
            app.hold(Some(&row));
            app.dash_key(KeyCode::Char('t').into());
            assert_eq!(app.input.text, "/next my ");
        };
        on_its_row(&mut app);
        app.input.insert("side words");
        app.edited();
        assert_eq!(sent(&mut app), to("my", "side words"));
        // sent with nothing said first
        on_its_row(&mut app);
        assert!(sent(&mut app).is_empty());
        app.input.insert(" side words");
        app.edited();
        assert_eq!(sent(&mut app), to("my", "side words"));
        app.dash = false;
        app.input.set("/next my");
        app.pick = app.menu().iter().position(|item| item.insert == "/next my ").unwrap();
        key(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        app.input.insert("side words");
        assert_eq!(sent(&mut app), to("my", "side words"));
        app.say_next("my", "side one".into());
        takes_it_back(&mut app);
        assert_eq!(sent(&mut app), to("my", "side one"));
        // cleared, and typed by you
        on_its_row(&mut app);
        app.input.clear();
        app.edited();
        app.input.set("/next my side words");
        assert_eq!(sent(&mut app), to("my side", "words"));
        // gone since its words were taken back: not "side one" to `my`
        app.say_next("my side", "one".into());
        takes_it_back(&mut app);
        app.world.as_mut().unwrap().worktrees.retain(|w| w.name != "my side");
        app.submit();
        assert_eq!((app.queued.len(), app.queued[0].target.as_str(), app.queued[0].words.as_str()), (1, "my side", "one"));
    });
}

fn git(args: &[&str]) {
    let said = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@example.org"]).args(args).output().unwrap();
    assert!(said.status.success(), "{args:?} {}", String::from_utf8_lossy(&said.stderr));
}

#[test]
fn what_waits_is_the_projects_before_its_worktrees_are_read() {
    alone("killed::what_waits_is_the_projects_before_its_worktrees_are_read", || {
        git(&["init", "-q", "shop"]);
        git(&["-C", "shop", "commit", "-q", "--allow-empty", "-m", "one"]);
        git(&["-C", "shop", "worktree", "add", "-q", "../side"]);
        std::env::set_current_dir("side").unwrap();
        let mut app = open("c1", PANE);
        // the machines are read first
        app.world = Some(Default::default());
        let before = app.next_scope();
        app.input.set("/all hi");
        app.submit();
        assert_eq!(app.input.text, "/all hi", "not to some of them");
        app.world.as_mut().unwrap().worktrees = super::alone::worktrees(".");
        assert_eq!(before, app.next_scope());
        std::env::set_current_dir("../shop").unwrap();
        assert_eq!(before, open("c1", PANE).next_scope());
    });
}

/// An agent's terminal in `folder`, as Mallee starts one: its pane.
fn agent_in(folder: &str, conversation: &str) -> String {
    let session = tmux::session(folder);
    let pane = tmux::run(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", &session, "-c", folder, "cat"]).unwrap().trim().to_string();
    for (label, says) in [("started", "1"), ("agent", "codex"), ("session", conversation)] { mux::tag(&pane, label, says); }
    pane
}

#[test]
fn a_question_read_while_home_showed_is_not_shown_as_asked_once_nobody_looked() {
    alone("killed::a_question_read_while_home_showed_is_not_shown_as_asked_once_nobody_looked", || {
        git(&["init", "-q", "shop"]);
        git(&["-C", "shop", "commit", "-q", "--allow-empty", "-m", "one"]);
        let mut app = beside("t0");
        app.dash = true;
        let asks = mallee::types::Asks { text: "Allow it? Ran make".into(), options: vec!["Yes".into(), "No".into()], ..Default::default() };
        app.details.insert("local:shop#%9".into(), Detail { pane: "%9".into(), asks: Some(asks), ..Default::default() });
        app.sync_watch();
        assert!(app.details.values().any(|d| d.asks.is_some()), "read now: shown");
        // into a thread, where it is answered or its thread stopped: nothing here is read
        app.dash = false;
        app.sync_watch();
        assert!(app.details.values().all(|d| d.asks.is_none()));
    });
}

#[test]
fn words_are_for_the_conversation_there_when_they_were_written() {
    alone("killed::words_are_for_the_conversation_there_when_they_were_written", || {
        git(&["init", "-q", "shop"]);
        git(&["-C", "shop", "commit", "-q", "--allow-empty", "-m", "one"]);
        let tree = super::alone::worktrees("shop").remove(0);
        let pane = agent_in(&tree.path, "t1");
        // written in a thread, where nobody reads the other agents
        let mut app = beside("t0");
        app.dash = false;
        app.world.as_mut().unwrap().worktrees[1].windows[0].pane.clone_from(&pane);
        app.say_next("side", "one".into());
        assert_eq!(for_side(&app), [("one", true)]);
        // /new there, before they are read
        mux::tag(&pane, "session", "t2");
        let key = inbox_key("local", &format!("{}.side", app.session.root.display()), &pane);
        app.details.insert(key, Detail { pane: pane.clone(), thread: "t2".into(), ..Default::default() });
        app.run_queue();
        let still = for_side(&app) == [("one", false)];

        // and where they are typed: here, and asked by another machine
        let refused = |said: Result<(), String>| said.is_err_and(|e| e.contains(mux::ANOTHER));
        let here = refused(mux::say_in(&pane, "codex", "t1", "WORDS", false));
        let its_own = refused(mux::say_in(&pane, "codex", "t2", "WORDS", false));
        let ask = |to: &str| {
            let words = ["inbox-tell", &tree.path, &tree.name, &pane, "codex", "OTHERS", to].map(String::from);
            refused(super::alone::run(&words).map(|_| ()))
        };
        let there = (ask("t1"), ask("t2"));
        // one that waited on another machine: not after a Stop there, which holds on
        mallee::acts::hold(&pane);
        let waited = ["inbox-tell", &tree.path, &tree.name, &pane, "codex", "WAITED", "t2", "waited"].map(String::from);
        let stopped = super::alone::run(&waited).is_err_and(|e| e.contains(mallee::acts::HELD)) && mallee::acts::held(&pane) && !mux::capture(&pane).contains("WAITED");
        mallee::acts::goes_on(&pane, mallee::acts::now());
        // nor before a sub's first task, kept for it still
        let waits = |label: &str| {
            mux::tag(&pane, "pending", label);
            mux::say_in(&pane, "codex", "t2", "EARLY", false).is_err_and(|e| e.contains("first task yet") && !mallee::sub::maybe_sent(&e))
        };
        let early = (waits("its task"), mux::capture(&pane).contains("EARLY"), waits(""));
        let screen = mux::capture(&pane);
        tmux::run(&["kill-session", "-t", &format!("={}", tmux::session(&tree.path))]).unwrap();
        assert!(still, "it went, or waits for another thread");
        assert_eq!((here, its_own, there), (true, false, (true, false)), "{screen}");
        assert!(stopped, "{screen}");
        assert_eq!(early, (true, false, false), "{screen}");
    });
}

#[test]
fn a_sub_on_another_machine_is_known_by_its_terminal_and_its_start() {
    alone("killed::a_sub_on_another_machine_is_known_by_its_terminal_and_its_start", || {
        git(&["init", "-q", "shop"]);
        let folder = std::fs::canonicalize("shop").unwrap().to_string_lossy().into_owned();
        // its hooks are there: it says no conversation here
        let pane = agent_in(&folder, "");
        let mut app = beside("");
        app.world.as_mut().unwrap().worktrees[1].windows[0].pane.clone_from(&pane);
        let key = inbox_key("local", &format!("{}.side", app.session.root.display()), &pane);
        app.details.insert(key, Detail { pane: pane.clone(), working: true, ..Default::default() });
        let mut waits = |labels: &[(&str, &str)]| {
            for (label, says) in labels { mux::tag(&pane, label, says); }
            app.queued.clear();
            app.say_next("side", "one".into());
            (app.queued[0].to.clone(), for_side(&app) == [("one", true)])
        };
        let here = waits(&[]);
        let unsaid = waits(&[("machine", "mini"), ("ssh", "fixture")]);
        let first = waits(&[("since", "100")]);
        // another sub since then
        mux::tag(&pane, "since", "200");
        app.run_queue();
        let still = for_side(&app) == [("one", false)];
        let now = |label: &str, says: &str| { mux::tag(&pane, label, says); mux::in_conversation(&pane, "codex") };
        let (stream, said) = (now("stream", "/tmp/s"), now("session", "t1"));
        tmux::run(&["kill-session", "-t", &format!("={}", tmux::session(&folder))]).unwrap();
        assert_eq!((here, unsaid), ((String::new(), false), (String::new(), false)), "one that says nothing is offered");
        assert_eq!(first, (format!("{pane} since 100"), true));
        assert!(still, "it went, or waits for another sub");
        assert_eq!((stream.as_str(), said.as_str()), ("", "t1"));
    });
}

/// ⌃R in the moment a closed review slides out was taken by that review, which then went away all the same.
#[test]
fn ctrl_r_opens_the_review_while_another_still_slides_out() {
    alone("killed::ctrl_r_opens_the_review_while_another_still_slides_out", || {
        let mut app = open("c1", PANE);
        let files = |app: &mut App| {
            let root = app.checkout().to_path_buf();
            app.show_review(review::Review::files(root), true);
            app.leave_review();
            assert!(app.review.is_some() && matches!(app.review_slide, Some((_, false))));
        };
        files(&mut app);
        key(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        assert!(app.review.as_ref().is_some_and(|r| !r.browse), "the review, not the files that close");
        assert!(matches!(app.review_slide, Some((_, true))) && !app.on_agent);
        // a second Esc gives nothing back to what closes: the letters after it are the message's
        app.put_away_review();
        files(&mut app);
        key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        key(&mut app, KeyCode::Char('x'), KeyModifiers::NONE);
        assert_eq!(app.input.text, "x");
    });
}
