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
    }
}

/// Whether the person sits at another computer: tmux renews this at each attach, our own environment is the first one's.
fn away() -> bool {
    std::env::var_os("TMUX").is_some() && std::process::Command::new("tmux").args(["show-environment", "SSH_CONNECTION"]).output()
        .is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"SSH_CONNECTION="))
}

impl App {
    pub(super) fn open_in_browser(&mut self) { self.open_browser(false); }

    /// `address`: shown in any case, for who sits elsewhere and nothing here can tell.
    pub(super) fn open_browser(&mut self, address: bool) {
        if self.browsing.as_ref().is_some_and(|j| !j.is_finished()) { return self.session.note = "Still opening the browser…".into(); }
        let conv = self.session.conv.as_ref().map(|c| (c.agent, c.id.as_str()));
        match thread(conv, self.thread_pane()) {
            Ok(id) => self.browsing = Some(self.browser("Opening in the browser…", move || web::open(id.as_deref(), address || away()).map(opened))),
            Err(e) => self.session.note = e,
        }
    }

    /// (also while an open hangs)
    pub(super) fn stop_browser(&mut self) {
        self.browser("Closing it in the browser…", || Ok((if web::stop()? { "Mallee in the browser is closed. Your agents go on" } else { "Mallee is not open in the browser" }.into(), None)));
    }

    /// Off the drawing thread: a start can take seconds.
    fn browser(&mut self, note: &str, does: impl FnOnce() -> Result<(String, Option<String>), String> + Send + 'static) -> std::thread::JoinHandle<()> {
        self.session.note = note.into();
        self.session.dirty = true;
        let tx = self.session.tx.clone();
        std::thread::spawn(move || {
            let (said, address) = does().unwrap_or_else(|e| (format!("Not done in the browser: {e}"), None));
            let _ = tx.send(Msg::Browser(said, address));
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
    let mut rows = words("No browser opened: you are here over ssh, or this computer has no screen. Open this address in a browser on this computer:");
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
    use crate::plan_comments::{alone, app};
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
    fn opened_again_too_soon_it_says_so_and_a_stop_goes_through() {
        alone("browser::tests::opened_again_too_soon_it_says_so_and_a_stop_goes_through", || {
            let (mut app, _tx) = app();
            let (tx, rx) = mpsc::channel();
            app.session.tx = tx;
            let (go, wait) = mpsc::channel::<()>();
            app.browsing = Some(app.browser("Opening…", move || { let _ = wait.recv(); Ok(("first".into(), None)) }));
            app.open_in_browser();
            assert_eq!(app.session.note, "Still opening the browser…");
            // the way /web stop goes
            app.browser("Closing…", || Ok(("closed".into(), None))).join().unwrap();
            assert!(matches!(rx.try_recv(), Ok(Msg::Browser(said, None)) if said == "closed"));
            go.send(()).unwrap();
            app.browsing.take().unwrap().join().unwrap();
            assert!(matches!(rx.try_recv(), Ok(Msg::Browser(said, None)) if said == "first"));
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

    #[test]
    fn an_enter_meant_for_a_question_that_closed_elsewhere_sends_no_draft() {
        alone("browser::tests::an_enter_meant_for_a_question_that_closed_elsewhere_sends_no_draft", || {
            let (mut app, _tx) = app();
            app.input.set("not to be sent");
            app.closed = Some(std::time::Instant::now());
            app.key(KeyCode::Enter.into());
            assert_eq!((app.input.text.as_str(), app.session.note.as_str()), ("not to be sent", "That question has just closed. Press it again."));
            app.key(KeyCode::Char('1').into());
            assert_eq!(app.input.text, "not to be sent1", "with no other question it is a letter as any");
        });
    }
}
