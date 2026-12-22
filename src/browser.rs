//! "Open in the browser": the thread in front, in mallee in this computer's browser (`mallee web`). The server is a program
//! of its own that goes on without this one; `mallee::web` starts it, finds it and ends it.

use crate::App;
use mallee::session::Msg;
use mallee::web::{self, Opened};

/// A thread's id as the browser's list has it. Err: it can't be shown there.
fn thread(conv: Option<(&str, &str)>, pane: Option<&mallee::mux::Pane>) -> Result<Option<String>, String> {
    if let Some(p) = pane.filter(|p| !p.machine.is_empty()) {
        return Err(format!("This thread runs on {}. The browser shows only this computer's", p.machine));
    }
    // (an agent that has just started has no conversation yet)
    Ok(conv.filter(|(_, id)| !id.is_empty()).map(|(agent, id)| format!("{agent}:{id}")).or_else(|| pane.map(mallee::pane_thread)))
}

fn opened(said: Opened) -> String {
    match said {
        Opened::Browser => "Opened in the browser. /web stop closes it there".into(),
        // the address on a line of its own, to be copied whole
        Opened::Address(address) => format!("No browser opens here: this is another computer over ssh, or one without a screen.\n\
            Open this address in a browser on this same computer. It works once, for a few minutes:\n\n{address}\n\n\
            /web stop ends it. Nothing outside this computer can reach it."),
    }
}

impl App {
    pub(super) fn open_in_browser(&mut self) {
        let conv = self.session.conv.as_ref().map(|c| (c.agent, c.id.as_str()));
        match thread(conv, self.thread_pane()) {
            Ok(id) => self.browser("Opening in the browser…", move || web::open(id.as_deref()).map(opened)),
            Err(e) => self.session.note = e,
        }
    }

    pub(super) fn stop_browser(&mut self) {
        self.browser("Closing it in the browser…", || Ok(if web::stop()? { "Mallee in the browser is closed. Your agents go on" } else { "Mallee is not open in the browser" }.into()));
    }

    /// One at a time: a start takes seconds, and each open is a tab in the browser.
    fn browser(&mut self, note: &str, does: impl FnOnce() -> Result<String, String> + Send + 'static) {
        if self.browsing.as_ref().is_some_and(|j| !j.is_finished()) { return; }
        self.session.note = note.into();
        self.session.dirty = true;
        let tx = self.session.tx.clone();
        self.browsing = Some(std::thread::spawn(move || {
            let said = does().unwrap_or_else(|e| format!("Not done in the browser: {e}"));
            let _ = tx.send(Msg::Failed(said));
        }));
    }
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
    fn pressed_twice_it_is_opened_once() {
        alone("browser::tests::pressed_twice_it_is_opened_once", || {
            let (mut app, _tx) = app();
            let (tx, rx) = mpsc::channel();
            app.session.tx = tx;
            let (go, wait) = mpsc::channel::<()>();
            app.browser("Opening…", move || { let _ = wait.recv(); Ok("first".into()) });
            app.browser("Again…", || Ok("second".into()));
            assert_eq!(app.session.note, "Opening…");
            go.send(()).unwrap();
            app.browsing.take().unwrap().join().unwrap();
            assert!(matches!(rx.try_recv(), Ok(Msg::Failed(said)) if said == "first") && rx.try_recv().is_err());
        });
    }

    #[test]
    fn an_address_stands_on_a_line_of_its_own() {
        let said = opened(Opened::Address("http://127.0.0.1:7447/#c=abc".into()));
        assert!(said.lines().any(|l| l == "http://127.0.0.1:7447/#c=abc"));
        assert_eq!(opened(Opened::Browser).lines().count(), 1);
    }
}
