//! The stop menu: this turn, the agent with its subs, or the thread, for the agent it was opened on.

use crate::view::{self, hit, put};
use crate::{App, Hit, mux, sub};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act { Turn, Agent, Thread, All }

/// Whom it stops is settled as it opens: another thread coming forward changes nothing in it.
pub(super) struct Menu {
    pane: mux::Pane,
    name: String,
    /// its subs as it opened, and theirs: only these are stopped with it
    subs: Vec<mux::Pane>,
    /// asked again: they were others when the first answer came
    changed: bool,
    /// why the last act was refused: nothing was stopped
    refused: Option<String>,
    /// messages in its queue as it opened: they stay with the thread
    waiting: usize,
    acts: Vec<Act>,
    pick: usize,
}

/// What an ended thread keeps for when it is opened again.
fn stays(waiting: usize) -> String {
    match waiting { 0 => String::new(), 1 => ", 1 message stays waiting".into(), n => format!(", {n} messages stay waiting") }
}

impl Menu {
    #[cfg(test)]
    pub(super) fn of_no_pane() -> Menu {
        Menu { pane: Default::default(), name: "codex".into(), subs: vec![], changed: false, refused: None, waiting: 0, acts: vec![Act::Agent, Act::Thread], pick: 0 }
    }

    fn label(&self, act: Act) -> String {
        match (act, self.subs.len()) {
            (Act::Turn, _) => "Stop this turn".into(),
            (Act::Agent, 0) => format!("Stop {}", self.name),
            (Act::Agent, 1) => format!("Stop {} and its sub", self.name),
            (Act::Agent, n) => format!("Stop {} and its {n} subs", self.name),
            (Act::Thread, _) => format!("End the thread: it goes to the archive{}", stays(self.waiting)),
            (Act::All, _) => "All agents…".into(),
        }
    }

    /// Why nothing was stopped, else which subs are under it, where there are any.
    fn names(&self) -> Option<String> {
        if self.refused.is_some() { return self.refused.clone(); }
        let names = self.subs.iter().map(|p| if p.name.is_empty() { p.agent.as_str() } else { p.name.as_str() }).collect::<Vec<_>>().join(", ");
        if self.changed { return Some(if names.is_empty() { "Changed since: no subs now".into() } else { format!("Changed since: now {names}") }); }
        (!names.is_empty()).then(|| format!("With {names}"))
    }

    /// What a key does in it: an act, or nothing for a key that closes it. Esc is the turn's while one runs.
    fn key(&mut self, key: KeyEvent) -> Option<Option<Act>> {
        let n = self.acts.len();
        match key.code {
            KeyCode::Down | KeyCode::Tab => self.pick = (self.pick + 1) % n,
            KeyCode::Up | KeyCode::BackTab => self.pick = (self.pick + n - 1) % n,
            KeyCode::Enter => return Some(Some(self.acts[self.pick])),
            KeyCode::Esc => return Some(self.acts.contains(&Act::Turn).then_some(Act::Turn)),
            KeyCode::Char('x') if key.modifiers.contains(KeyModifiers::CONTROL) => return Some(Some(Act::Agent)),
            _ => return Some(None),
        }
        None
    }
}

impl App {
    pub(super) fn open_stop(&mut self) {
        let id = self.session.pane();
        let panes = mux::all_panes();
        let Some(pane) = panes.iter().find(|p| !id.is_empty() && p.id == id).cloned() else {
            return self.session.note = "No agent is running here".into();
        };
        let mut acts = vec![Act::Agent, Act::Thread];
        if self.session.working() { acts.insert(0, Act::Turn); }
        // a sub's thread is its parent's to come back to, koala's own is mallee's: stopped, not ended
        if self.is_koala() || !pane.parent.is_empty() { acts.pop(); }
        acts.push(Act::All);
        let subs = sub::under(&panes, &pane.id).into_iter().cloned().collect();
        self.stop = Some(Menu { name: self.agent_name().to_owned(), subs, changed: false, refused: None, waiting: self.session.queue.len(), pane, acts, pick: 0 });
    }

    pub(super) fn stop_key(&mut self, key: KeyEvent) {
        let Some(menu) = &mut self.stop else { return };
        match menu.key(key) {
            None => {}
            Some(None) => self.stop = None,
            Some(Some(act)) => self.stop_act(act),
        }
    }

    pub(super) fn stop_act(&mut self, act: Act) {
        if act == Act::All {
            self.stop = None;
            return self.open_halt();
        }
        let Some(mut menu) = self.stop.take() else { return };
        self.session.dirty = true;
        match self.stopped(act, &menu) {
            Ok(None) => return,
            Ok(Some(subs)) => (menu.subs, menu.changed, menu.refused) = (subs, true, None),
            // said in the menu: under it a working agent's line has the note's place
            Err(e) => menu.refused = Some(format!("Not stopped: {e}")),
        }
        self.stop = Some(menu);
    }

    /// Does it; the subs under the agent now, where they are not those the menu names and so none was stopped.
    fn stopped(&mut self, act: Act, menu: &Menu) -> Result<Option<Vec<mux::Pane>>, String> {
        let Menu { pane, name, subs, .. } = menu;
        let front = self.session.pane() == pane.id;
        if act == Act::Turn {
            if front {
                pane.current(&mux::all_panes())?;
                self.session.interrupt();
            } else {
                self.session.note = format!("Stopping {name}'s turn…");
                let (tx, pane, name) = (self.session.tx.clone(), pane.clone(), name.clone());
                std::thread::spawn(move || tx.send(mallee::session::Msg::Failed(match sub::stop_turn(&pane) {
                    Ok(()) => format!("Stopped {name}'s turn"),
                    // (with whose it is: under another thread it would read as if that one were meant)
                    Err(e) if e == mallee::acts::STILL => format!("{name}: {e}"),
                    Err(e) => format!("{name} was not stopped: {e}"),
                })));
            }
            return Ok(None);
        }
        // what leaving the thread would lose is asked before anything ends
        if act == Act::Thread && front { self.keep_draft()?; }
        match sub::stop_agent(pane, subs)? {
            sub::Stopped::All => {}
            sub::Stopped::Changed(now) => return Ok(Some(now)),
            sub::Stopped::Part(e) => return Err(e),
        }
        if act == Act::Agent {
            self.session.note = match subs.len() {
                0 => format!("Stopped {name}"),
                n => format!("Stopped {name} and {n} sub{}", if n == 1 { "" } else { "s" }),
            };
            return Ok(None);
        }
        // its hooks may not have said its conversation; the thread in front knows it
        let id = match pane.conversation() {
            "" if front => self.session.conv.as_ref().map(|c| c.id.clone()).unwrap_or_default(),
            id => id.to_owned(),
        };
        let stays = if front { stays(self.session.queue.len()) } else { String::new() };
        self.session.note = if id.is_empty() { format!("Stopped {name}. It had no thread to put in the archive{stays}") } else {
            match mallee::kept::set("archived", &id, true) {
                Ok(all) => { self.archived = all; format!("Ended {name}'s thread: it is in the archive, its checkout stays{stays}") }
                Err(e) => format!("Stopped {name}. Its thread is not in the archive: {e}"),
            }
        };
        if front {
            self.input.clear();
            self.draft = None;
            self.leave_queue();
            self.koala_agent();
        }
        Ok(None)
    }

    /// The draft and the queue saved with their thread, before the thread ends; or why it can't end yet.
    pub(super) fn keep_draft(&mut self) -> Result<(), String> {
        // the next Mallee here says them, not koala's, which opens now
        if !self.queued.is_empty() { return Err("a message for another agent waits. Send it or take it back first".into()); }
        self.keep_yours()
    }
}

/// Its first row: right over the composer, else right under it; a window with room for neither shows it whole.
fn place((top, bottom): (u16, u16), height: u16, rows: u16) -> u16 {
    if top >= height { top - height } else if bottom + height <= rows { bottom } else { 0 }
}

pub(super) fn draw(app: &App, frame: &mut Frame, menu: &Menu) {
    let area = frame.area();
    let (x, w) = view::column(app, app.cols);
    let stays = "Its checkout and jobs stay.";
    let names = menu.names();
    let width = (menu.acts.iter().map(|a| Span::raw(menu.label(*a)).width() as u16 + 12).max().unwrap_or(0)).max(stays.len() as u16 + 4)
        .max(names.as_ref().map_or(0, |n| Span::raw(n).width() as u16 + 4)).min(w);
    let height = menu.acts.len() as u16 + 5 + u16::from(names.is_some());
    let rect = Rect::new((x + w).saturating_sub(width), place(app.composer_at.get(), height, area.height), width, height).intersection(area);
    frame.render_widget(Clear, rect);
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(view::grey()).style(Style::new().bg(Color::from_u32(0x1c1c1e))), rect);
    let (x, w) = (rect.x + 2, rect.width.saturating_sub(4));
    // in a window too short for it, what is left out can't be clicked either
    let row = |i: u16| Some(rect.y + i).filter(|y| y + 1 < rect.bottom());
    let head = [Line::from(format!("Stop {}?", menu.name)).style(Style::new().bold()), Line::styled(stays, view::grey())];
    let names = names.map(|n| Line::styled(view::cut(&n, w as usize), if menu.changed || menu.refused.is_some() { Style::new().fg(Color::Yellow) } else { view::grey() }));
    let first = 4 + names.iter().len() as u16;
    for (i, line) in head.into_iter().chain(names).enumerate() {
        if let Some(y) = row(1 + i as u16) { put(frame, x, y, w, line); }
    }
    for (i, act) in menu.acts.iter().enumerate() {
        let on = i == menu.pick;
        let key = match act { Act::Turn => app.keys.shown("esc"), Act::Agent => app.keys.shown("ctrl-x"), Act::Thread | Act::All => String::new() };
        let label = format!("{} {}", if on { "❯" } else { " " }, menu.label(*act));
        let pad = (w as usize).saturating_sub(Span::raw(&label).width() + Span::raw(&key).width());
        let line = Line::from(vec![Span::styled(label, if on { Style::new().bold() } else { Style::new() }), Span::raw(" ".repeat(pad)), Span::styled(key, if on { Style::new().fg(view::accent()) } else { view::grey() })]);
        let Some(y) = row(first + i as u16) else { break };
        put(frame, x, y, w, if on { view::filled(line, w as usize, view::PICKED) } else { line });
        hit(app, x, y, w, 1, Hit::StopAct(*act));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_off_the_composer_and_shows_its_last_line() {
        // 80x24: a message box, a tall draft, a question's card; then a draft at the top of a Canvas
        for (top, bottom) in [(19, 22), (12, 22), (9, 23), (3, 6)] {
            let y = place((top, bottom), 8, 24);
            assert!((y + 8 <= top || y >= bottom) && y + 8 <= 24, "{top}: {y}");
        }
        assert_eq!(place((4, 11), 8, 12), 0);
    }

    #[test]
    fn its_keys_say_what_they_stop_and_any_other_closes_it() {
        let menu = |acts: &[Act]| Menu { pane: mux::Pane::default(), name: "codex".into(), changed: false, refused: None, waiting: 0,
            subs: ["tests", "docs"].map(|n| mux::Pane { name: n.into(), ..Default::default() }).into(), acts: acts.to_vec(), pick: 0 };
        let press = |m: &mut Menu, code| m.key(KeyEvent::from(code));
        let mut m = menu(&[Act::Turn, Act::Agent, Act::Thread]);
        assert_eq!(press(&mut m, KeyCode::Esc), Some(Some(Act::Turn)));
        assert_eq!(m.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL)), Some(Some(Act::Agent)));
        assert_eq!((press(&mut m, KeyCode::Up), press(&mut m, KeyCode::Enter)), (None, Some(Some(Act::Thread))));
        assert_eq!(press(&mut m, KeyCode::Char('n')), Some(None));
        // at rest there is no turn to stop: esc only closes it
        assert_eq!(press(&mut menu(&[Act::Agent, Act::Thread]), KeyCode::Esc), Some(None));
        assert_eq!(m.label(Act::Agent), "Stop codex and its 2 subs");
        assert_eq!(m.names().as_deref(), Some("With tests, docs"));
        m.waiting = 1;
        assert_eq!(m.label(Act::Thread), "End the thread: it goes to the archive, 1 message stays waiting");
        (m.subs, m.changed) = (vec![], true);
        assert_eq!(m.names().as_deref(), Some("Changed since: no subs now"));
    }

    #[test]
    fn its_row_in_the_palette_does_what_its_key_does() {
        crate::plan_comments::alone("stop::tests::its_row_in_the_palette_does_what_its_key_does", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.go(crate::Go::Do("Stop the turn, the agent or the thread", "ctrl-x"));
            assert_eq!(app.session.note, "No agent is running here");
        });
    }

    #[test]
    fn an_answer_half_written_is_kept_with_the_thread_that_is_left() {
        crate::plan_comments::alone("stop::tests::an_answer_half_written_is_kept_with_the_thread_that_is_left", || {
            let words = |text: &str| { let mut c = crate::compose::Composer::default(); c.set(text); Some(c) };
            // every draft on disk
            let kept = |app: &App| std::fs::read_dir(app.draft_path().parent().unwrap()).map(|all| all.flatten().filter_map(|f| std::fs::read_to_string(f.path()).ok()).collect::<String>()).unwrap_or_default();
            // the thread ended, its answer in hand or put aside
            for (aside, answer) in [(false, "only on Mondays"), (true, "only on Tuesdays")] {
                let (mut app, _tx) = crate::plan_comments::app();
                app.input.set("and a draft");
                if aside { app.question.paused = words(answer) } else { app.question.words = words(answer) }
                app.keep_draft().unwrap();
                assert!(kept(&app).contains(answer) && kept(&app).contains("and a draft"), "{}", kept(&app));
            }
            // another agent opened: the draft is on disk, not in the box of the one gone to
            let (mut app, _tx) = crate::plan_comments::app();
            app.question.words = words("only on Wednesdays");
            assert!(app.leave_thread());
            assert!(app.input.text.is_empty());
            assert!(kept(&app).contains("only on Wednesdays"));
            // one on its way is neither lost nor doubled, and one that starts as a command does is not dropped
            let (mut app, _tx) = crate::plan_comments::app();
            (app.question.words, app.question.sending) = (words("yes"), true);
            assert!(!app.leave_thread() && app.keep_draft().is_err() && app.question.words.is_some());
            let (mut app, _tx) = crate::plan_comments::app();
            app.question.words = words("/tmp/log is the one");
            assert!(!app.leave_thread());
            assert_eq!(app.input.text, "/tmp/log is the one");
        });
    }
}
