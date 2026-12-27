//! "Open in the browser": the thread in front, in mallee in this computer's browser (`mallee web`). The server is a program
//! of its own that goes on without this one; `mallee::web` starts it, finds it and ends it.

use crate::App;
use mallee::session::Msg;
use mallee::web::{self, Opened};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use std::sync::atomic::Ordering::SeqCst;

/// A thread's id as the browser's list has it. Err: it can't be shown there.
fn thread(conv: Option<(&str, &str)>, pane: Option<&mallee::mux::Pane>) -> Result<Option<String>, String> {
    if let Some(p) = pane.filter(|p| !p.machine.is_empty()) {
        return Err(format!("This thread runs on {}. The browser shows only this computer's", p.machine));
    }
    // (an agent that has just started has no conversation yet)
    Ok(conv.filter(|(_, id)| !id.is_empty()).map(|(agent, id)| format!("{agent}:{id}")).or_else(|| pane.map(mallee::pane_thread)))
}

/// Where no browser opened: the address, on a card of its own until Esc. It works once, so it can't be shown again.
pub(super) struct Address { url: String, copied: Option<Result<(), String>> }

fn opened(said: Opened) -> (String, Option<String>) {
    match said {
        Opened::Browser => ("Opened in the browser. /web stop closes it there".into(), None),
        Opened::Address(url) => (String::new(), Some(url)),
        // (no card: it would come over what the person types by now)
        Opened::Unused(_) => ("The browser hasn't come to it yet. Shows nothing? /web address".into(), None),
    }
}

/// Whether the person sits at another computer: tmux renews this at each attach, our own environment is the first one's.
fn away() -> bool {
    std::env::var_os("TMUX").is_some() && std::process::Command::new("tmux").args(["show-environment", "SSH_CONNECTION"]).output()
        .is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"SSH_CONNECTION="))
}

impl App {
    pub(super) fn open_app_builder(&mut self) {
        if self.browsing.as_ref().is_none_or(|j| j.is_finished()) {
            self.browsing = Some(self.browser("Opening the app builder…", || web::open_page(None, away(), true).map(opened)));
        }
    }

    pub(super) fn open_design_browser(&mut self, name: String) {
        let checkout = self.checkout().to_string_lossy().into_owned();
        self.browsing = Some(self.browser("Opening the design…", move || web::open_design(&checkout, &name, away()).map(opened)));
    }

    pub(super) fn open_in_browser(&mut self) { self.open_browser(false); }

    /// `address`: shown in any case, for who sits elsewhere and nothing here can tell.
    pub(super) fn open_browser(&mut self, address: bool) {
        // (the address is asked for while a browser that shows an error is still waited for)
        if !address && self.browsing.as_ref().is_some_and(|j| !j.is_finished()) { return self.session.note = "Still opening the browser…".into(); }
        let conv = self.session.conv.as_ref().map(|c| (c.agent, c.id.as_str()));
        let note = if address { "Getting the address…" } else { "Opening in the browser… Shows nothing? /web address" };
        match thread(conv, self.thread_pane()) {
            Ok(id) => self.browsing = Some(self.browser(note, move || web::open(id.as_deref(), address || away()).map(opened))),
            Err(e) => self.session.note = e,
        }
    }

    /// (also while an open hangs)
    pub(super) fn stop_browser(&mut self) {
        self.browser("Closing it in the browser…", || Ok((if web::stop()? { "Mallee in the browser is closed. Your agents go on" } else { "Mallee is not open in the browser" }.into(), None)));
    }

    /// Off the drawing thread: a start can take seconds. One that ends after a newer one began has nothing more to say, but
    /// for an address, which was asked for.
    fn browser(&mut self, note: &str, does: impl FnOnce() -> Result<(String, Option<String>), String> + Send + 'static) -> std::thread::JoinHandle<()> {
        self.session.note = note.into();
        self.session.dirty = true;
        let (tx, jobs) = (self.session.tx.clone(), self.browser_jobs.clone());
        let mine = jobs.fetch_add(1, SeqCst) + 1;
        std::thread::spawn(move || {
            let (said, address) = does().unwrap_or_else(|e| (format!("Not done in the browser: {e}"), None));
            if address.is_some() || jobs.load(SeqCst) == mine { let _ = tx.send(Msg::Browser(said, address)); }
        })
    }

    pub(super) fn browser_said(&mut self, said: String, address: Option<String>) {
        self.session.note = said;
        if let Some(url) = address { self.address = Some(Address { url, copied: None }); }
        self.session.dirty = true;
    }

    /// The card has every key: what lies under it is not seen.
    pub(super) fn address_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.address = None,
            KeyCode::Char('c' | 'C') if (key.modifiers - KeyModifiers::SHIFT).is_empty() => if let Some(a) = &mut self.address { a.copied = Some(mallee::compose::copy(&a.url)); },
            _ => {}
        }
        self.session.dirty = true;
    }
}

/// The card's rows. The address is never cut: it goes on in the next row, with nothing put between.
fn rows(a: &Address, w: usize) -> Vec<Line<'static>> {
    let words = |text: &str| crate::view::wrap(text, w).into_iter().map(|l| Line::styled(l, crate::view::grey())).collect::<Vec<_>>();
    let mut rows = words("Open this address in a browser on this computer:");
    rows.push(Line::default());
    let url: Vec<char> = a.url.chars().collect();
    rows.extend(url.chunks(w.max(1)).map(|part| Line::raw(part.iter().collect::<String>())));
    rows.push(Line::default());
    if let Some(port) = a.url.strip_prefix("http://127.0.0.1:").and_then(|r| r.split('/').next()) {
        rows.extend(words(&format!("From the computer you sit at, first run there: ssh -L {port}:127.0.0.1:{port} and this computer's name.")));
    }
    rows.extend(words("It works once, for a few minutes. Open in the browser again for a new one."));
    match &a.copied {
        Some(Ok(())) => rows.extend(words("Copied.")),
        Some(Err(e)) => rows.extend(words(&format!("Not copied: {e}"))),
        None => {}
    }
    rows
}

pub(super) fn draw(a: &Address, keys: &crate::keys::Keys, frame: &mut Frame) {
    let area = frame.area();
    let w = area.width.min(68);
    if w < 8 || area.height < 3 { return; }
    let rows = rows(a, w as usize - 4);
    let h = (rows.len() as u16 + 2).min(area.height);
    let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
    frame.render_widget(Clear, rect);
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(crate::view::grey()).title(" Open in the browser ")
        .title_bottom(format!(" {}   {} ", keys.hint("c", "copy"), keys.hint("esc", "close"))), rect);
    frame.render_widget(Paragraph::new(rows), Rect::new(rect.x + 2, rect.y + 1, w - 4, h - 2));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_comments::{alone, app, click, drawn, hear, runs};
    use mallee::types::{Asks, WindowState};
    use mallee::mux::Pane;
    use std::sync::mpsc;

    #[test]
    fn the_thread_in_front_is_named_as_the_browsers_list_names_it() {
        let pane = Pane { id: "%1".into(), pid: 7, ..Default::default() };
        assert_eq!(thread(Some(("claude", "c1")), Some(&pane)), Ok(Some("claude:c1".into())));
        // at rest, just started, and none open
        assert_eq!(thread(Some(("claude", "c1")), None), Ok(Some("claude:c1".into())));
        assert_eq!(thread(None, Some(&pane)), Ok(Some("pane:7:%1".into())));
        assert_eq!(thread(Some(("claude", "")), None), Ok(None));
        let far = Pane { machine: "hobart".into(), ..pane };
        assert!(thread(Some(("claude", "c1")), Some(&far)).unwrap_err().contains("runs on hobart"));
    }

    #[test]
    fn opened_again_too_soon_it_says_so_and_a_stop_goes_through_and_has_the_last_word() {
        alone("browser::tests::opened_again_too_soon_it_says_so_and_a_stop_goes_through_and_has_the_last_word", || {
            let (mut app, _tx) = app();
            let (tx, rx) = mpsc::channel();
            app.session.tx = tx;
            let (go, wait) = mpsc::channel::<()>();
            let (go_too, wait_too) = mpsc::channel::<()>();
            let address = app.browser("Getting…", move || { let _ = wait_too.recv(); Ok((String::new(), Some("the address".into()))) });
            app.browsing = Some(app.browser("Opening…", move || { let _ = wait.recv(); Ok(("first".into(), None)) }));
            app.open_in_browser();
            assert_eq!(app.session.note, "Still opening the browser…");
            // the way /web stop goes
            app.browser("Closing…", || Ok(("closed".into(), None))).join().unwrap();
            assert!(matches!(rx.try_recv(), Ok(Msg::Browser(said, None)) if said == "closed"));
            go.send(()).unwrap();
            app.browsing.take().unwrap().join().unwrap();
            assert!(rx.try_recv().is_err(), "said over what came after it");
            go_too.send(()).unwrap();
            address.join().unwrap();
            assert!(matches!(rx.try_recv(), Ok(Msg::Browser(_, Some(url))) if url == "the address"));
        });
    }

    #[test]
    fn an_address_is_whole_at_any_width_and_stays_until_esc() {
        let url = "http://127.0.0.1:7447/#c=0123456789abcdef0123456789abcdef";
        for w in [4, 16, 36, 64] {
            let all: String = rows(&Address { url: url.into(), copied: None }, w).iter().map(|l| l.to_string()).collect();
            assert!(all.contains(url), "{w}: {all}");
        }
        alone("browser::tests::an_address_is_whole_at_any_width_and_stays_until_esc", || {
            let (mut app, _tx) = app();
            app.browser_said(String::new(), Some(url.into()));
            app.input.set("half a message");
            for key in [KeyCode::Char('1'), KeyCode::Enter, KeyCode::Char('q')] { app.key(key.into()); }
            app.browser_said("something else is said".into(), None);
            assert!(app.address.as_ref().is_some_and(|a| a.url == url) && app.input.text == "half a message");
            app.key(KeyCode::Esc.into());
            assert!(app.address.is_none());
        });
    }

    /// Suspended or hung, this window shows what was asked before: a key that comes as it goes on answers nothing.
    #[test]
    fn a_window_that_stood_still_answers_nothing_until_it_has_looked_again() {
        alone("browser::tests::a_window_that_stood_still_answers_nothing_until_it_has_looked_again", || {
            use std::time::{Duration, Instant, SystemTime};
            let ago = |ms| Instant::now().checked_sub(Duration::from_millis(ms)).unwrap();
            let goes_on = |app: &mut App, ms| { app.step = (ago(ms), SystemTime::now()); app.goes_on(); };
            for key in [KeyCode::Enter, KeyCode::Char('1')] {
                let new = || { let (mut app, tx) = app(); drawn(&mut app, runs("npm test")); (app, tx) };
                // slow at every step, as on a computer at work, and longer in all than a standstill: the answer goes (Enter alone is none)
                let chosen = key != KeyCode::Enter;
                let (mut slow, _tx) = new();
                for _ in 0..4 { goes_on(&mut slow, 500); }
                slow.key(key.into());
                assert_eq!(slow.question.sending, chosen, "{key:?} {:?}", slow.question.error);
                // over a slow line every step takes longer than a second: stopped once, and the next choice goes. Hung, it doesn't
                for (then, goes) in [(1200, true), (5000, false)] {
                    let (mut line, _tx) = new();
                    goes_on(&mut line, 1200);
                    line.key(key.into());
                    assert!(!line.question.sending, "{key:?}");
                    line.stood = Some(ago(1600));
                    goes_on(&mut line, then);
                    line.key(KeyCode::Char('1').into());
                    assert_eq!(line.question.sending, goes, "{key:?} {then} {:?}", line.question.error);
                }
                // the computer slept: its one clock stood, the other didn't
                let (mut slept, _tx) = new();
                slept.step = (Instant::now(), SystemTime::now() - Duration::from_secs(60));
                slept.goes_on();
                slept.key(key.into());
                assert!(!slept.question.sending, "{key:?}");
                // it stood still: twice pressed as well, and a choice made before is made anew
                let (mut app, _tx) = new();
                app.question.pick = Some(0);
                goes_on(&mut app, 5000);
                assert!(app.question.pick.is_none());
                for _ in 0..2 { app.key(key.into()); }
                assert!(!app.question.sending && app.question.error.as_deref() == Some(crate::STOOD), "{key:?} {:?}", app.question.error);
                // looked at since: Enter alone takes nothing for chosen, a choice goes
                app.stood = Some(ago(1600));
                app.key(KeyCode::Enter.into());
                assert!(!app.question.sending && app.question.error.as_deref() == Some(crate::STOOD), "{key:?} {:?}", app.question.error);
                app.key(KeyCode::Char('1').into());
                assert!(app.question.sending, "{key:?} {:?}", app.question.error);
                // the same words asked again in the same conversation, under the same id (tmux 3.4, no hooks): nothing but the
                // standstill tells the two apart, whether the new one is taken in before the key or not
                let asks = Asks { prompt: Some("one".into()), conv: "c1".into(), text: "Which fruit?".into(), options: vec!["Apple".into(), "Pear".into()],
                    selected: 1, numbered: true, ..Default::default() };
                for (agent, came) in ["claude", "codex", "grok"].into_iter().flat_map(|a| [(a, false), (a, true)]) {
                    for (stood, goes) in [(500, true), (1000, false), (3000, false)] {
                        let (mut app, tx) = new();
                        app.session.agent = agent.into();
                        drawn(&mut app, asks.clone());
                        goes_on(&mut app, stood);
                        if came { hear(&mut app, &tx, Msg::State(0, WindowState { asks: Some(asks.clone()), ..Default::default() })); }
                        app.key(key.into());
                        assert_eq!(app.question.sending, goes && chosen, "{agent} {came} {stood} {key:?} {:?}", app.question.error);
                    }
                }
            }
        });
    }

    #[test]
    fn a_key_meant_for_a_question_answered_in_the_browser_answers_not_the_next() {
        alone("browser::tests::a_key_meant_for_a_question_answered_in_the_browser_answers_not_the_next", || {
            use mallee::asks;
            use std::time::{Duration, Instant};
            let new = app;
            // whose key moved which question on last: this window's, or the browser's
            let here = |a: &Asks| asks::mark(a);
            let there = |a: &Asks| format!("x{}", asks::mark(a));
            let hears = |app: &mut App, tx: &mpsc::Sender<Msg>, asks: Option<&Asks>, moved_on: &str| {
                hear(app, tx, Msg::State(0, WindowState { asks: asks.cloned(), working: asks.is_none(), moved_on: moved_on.into(), ..Default::default() }));
                if let Some(a) = asks { drawn(app, a.clone()); }
            };
            // the looks one after another, and whether 1 then answers what is asked
            let goes = |looks: &[(Option<&Asks>, &str)]| {
                let (mut app, tx) = new();
                for (asks, mark) in looks { hears(&mut app, &tx, *asks, mark); }
                app.key(KeyCode::Char('1').into());
                assert_eq!(app.question.error.as_deref(), (!app.question.sending).then_some(crate::CHOOSE_AGAIN));
                app.question.sending
            };
            let (a, b, c) = (runs("npm test"), runs("rm -rf build"), runs("ls"));
            let again = Asks { prompt: Some("drawn anew".into()), ..a.clone() };
            type Way = fn(&mut App);
            let enter: Way = |a| a.key(KeyCode::Enter.into());
            let ways: [Way; 4] = [|a| a.key(KeyCode::Char('1').into()), enter, |a| click(a, crate::Hit::Answer(1)),
                |a| { a.key(KeyCode::Down.into()); a.key(KeyCode::Enter.into()); }];
            // the next one there at once, or a look at the screen later
            for gap in [false, true] {
                for (i, way) in ways.iter().enumerate() {
                    let (mut app, tx) = new();
                    let by = there(&a);
                    hears(&mut app, &tx, Some(&a), "");
                    if gap { hears(&mut app, &tx, None, &by); }
                    hears(&mut app, &tx, Some(&b), &by);
                    // pressed twice as well. (Enter alone has chosen nothing)
                    let said = if i == 1 { crate::CHOOSE_ONE } else { crate::CHOOSE_AGAIN };
                    for _ in 0..2 {
                        way(&mut app);
                        assert!(!app.question.sending && app.question.error.as_deref() == Some(said), "{gap} {i} {:?}", app.question.error);
                    }
                    // later, Enter alone still takes nothing for chosen; a choice goes
                    app.closed = Some(Instant::now() - crate::CLOSED);
                    enter(&mut app);
                    assert!(!app.question.sending, "{gap} {i}");
                    app.key(KeyCode::Char('1').into());
                    assert!(app.question.sending, "{gap} {i} {:?}", app.question.error);
                }
            }
            // gone by itself, or answered on the agent's own screen; by an answer from here, its box read once more after it
            assert!(goes(&[(Some(&a), ""), (Some(&b), "")]));
            let own = here(&a);
            assert!(goes(&[(Some(&a), ""), (Some(&again), &own), (Some(&b), &own)]));
            // two answered there between two looks; one answered there before it was first shown here; then an own answer
            let (first, second) = (there(&a), there(&b));
            assert!(!goes(&[(Some(&a), ""), (Some(&c), &second)]));
            assert!(!goes(&[(Some(&a), &first), (Some(&b), &first)]));
            assert!(goes(&[(Some(&a), &first), (Some(&b), &own)]));
            // an old one, of a question before, holds nothing; and one that held a question holds no other
            assert!(goes(&[(Some(&c), &first), (Some(&b), &first)]));
            let (mut app, tx) = new();
            hears(&mut app, &tx, Some(&a), "");
            hears(&mut app, &tx, Some(&b), &first);
            assert!(app.closed.take().is_some());
            for asks in [&a, &c] { hears(&mut app, &tx, Some(asks), &first); }
            assert!(app.closed.is_none());
            // drawn anew under another id, or gone for a moment, as its agent is slow to go on: held from when it is gone
            for between in [Some(&again), None] {
                let (mut app, tx) = new();
                hears(&mut app, &tx, Some(&a), "");
                for asks in [between, Some(&again)] { hears(&mut app, &tx, asks, &first); }
                app.closed = Some(Instant::now() - Duration::from_millis(800));
                hears(&mut app, &tx, Some(&b), &first);
                app.key(KeyCode::Char('1').into());
                assert!(!app.question.sending);
            }
            // the one in front has its answer from there already as it is first seen here: its mark holds the one after it as well
            let (mut app, tx) = new();
            hears(&mut app, &tx, Some(&a), "");
            hears(&mut app, &tx, Some(&b), &second);
            app.closed = Some(Instant::now() - Duration::from_millis(800));
            hears(&mut app, &tx, Some(&c), &second);
            app.key(KeyCode::Char('1').into());
            assert!(!app.question.sending);
            // the same words asked again, their box drawn over and over: they are held once. Answered here, the next is not
            let (mut app, tx) = new();
            hears(&mut app, &tx, Some(&a), "");
            hears(&mut app, &tx, None, &first);
            assert!(app.closed.take().is_some());
            for id in ["1", "2", "3"] {
                hears(&mut app, &tx, Some(&Asks { prompt: Some(id.into()), ..a.clone() }), &first);
                assert!(app.closed.is_none(), "{id}");
            }
            app.key(KeyCode::Char('1').into());
            assert!(app.question.sending, "{:?}", app.question.error);
            hear(&mut app, &tx, Msg::Answered(0, Box::new(Asks { prompt: Some("3".into()), ..a.clone() }), Ok(Some(1))));
            assert!(app.session.state.asks.is_none() && app.closed.is_none());
            hears(&mut app, &tx, Some(&b), &here(&a));
            app.key(KeyCode::Char('1').into());
            assert!(app.question.sending, "{:?}", app.question.error);
            // the same words at once under another id: an agy's is another call, and a key can be meant for the one before
            for (agent, held) in [("agy", true), ("claude", false), ("codex", false)] {
                let (mut app, tx) = new();
                app.session.agent = agent.into();
                hears(&mut app, &tx, Some(&a), "");
                hears(&mut app, &tx, Some(&again), &first);
                assert_eq!(app.closed.take().is_some(), held, "{agent}");
                // (and drawn anew it is the same)
                hears(&mut app, &tx, Some(&again), &first);
                assert!(app.closed.is_none(), "{agent}");
            }
            // several questions in one: their next tab, come to from here or from there
            let set = |tab: usize| Asks { tabs: vec![("Checks".into(), true), ("Runner".into(), false), ("Style".into(), false)], tab, ..runs(&format!("tab {tab}")) };
            assert!(goes(&[(Some(&set(0)), ""), (Some(&set(1)), &here(&set(0)))]));
            assert!(!goes(&[(Some(&set(0)), ""), (Some(&set(1)), &there(&set(0)))]));
            // not read whole, it says that, and a no after it goes
            let (mut app, tx) = new();
            hears(&mut app, &tx, Some(&a), "");
            hears(&mut app, &tx, Some(&b), &first);
            app.question.whole.set(false);
            app.key(KeyCode::Char('1').into());
            assert!(!app.question.sending && app.question.error.as_ref().is_some_and(|e| e.contains("shows the rest")), "{:?}", app.question.error);
            app.key(KeyCode::Char('2').into());
            assert!(app.question.sending, "{:?}", app.question.error);
        });
    }
}
