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
pub enum Act { Turn, Agent, Thread }

/// Whom it stops is settled as it opens: another thread coming forward changes nothing in it.
pub(super) struct Menu {
    pane: mux::Pane,
    name: String,
    subs: usize,
    acts: Vec<Act>,
    pick: usize,
}

impl Menu {
    fn label(&self, act: Act) -> String {
        match (act, self.subs) {
            (Act::Turn, _) => "Stop this turn".into(),
            (Act::Agent, 0) => format!("Stop {}", self.name),
            (Act::Agent, 1) => format!("Stop {} and its sub", self.name),
            (Act::Agent, n) => format!("Stop {} and its {n} subs", self.name),
            (Act::Thread, _) => "End the thread, keep checkout".into(),
        }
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
        // koala's own thread is where mallee comes back to: it is stopped, not ended
        if self.is_koala() && pane.parent.is_empty() { acts.pop(); }
        self.stop = Some(Menu { name: self.agent_name().to_owned(), subs: sub::under(&panes, &pane.id).len(), pane, acts, pick: 0 });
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
        let Some(Menu { pane, name, .. }) = self.stop.take() else { return };
        let front = self.session.pane() == pane.id;
        self.session.note = match act {
            Act::Turn if front => return self.session.interrupt(),
            Act::Turn => sub::stop_turn(&pane).map(|()| format!("Stopped {name}'s turn")),
            Act::Agent => sub::stop_agent(&pane).map(|n| match n {
                0 => format!("Stopped {name}"),
                n => format!("Stopped {name} and {n} sub{}", if n == 1 { "" } else { "s" }),
            }),
            Act::Thread => sub::stop_agent(&pane).and_then(|_| {
                let id = pane.conversation();
                if !id.is_empty() { self.archived = mallee::kept::set("archived", id, true)?; }
                if front { self.koala_agent(); }
                Ok(format!("Ended {name}'s thread: it is in the archive, its checkout stays"))
            }),
        }.unwrap_or_else(|e| format!("Could not stop {name}: {e}"));
        self.session.dirty = true;
    }
}

/// Its first row: right over the composer, else right under it; a window with room for neither shows it whole.
fn place((top, bottom): (u16, u16), height: u16, rows: u16) -> u16 {
    if top >= height { top - height } else if bottom + height <= rows { bottom } else { 0 }
}

pub(super) fn draw(app: &App, frame: &mut Frame, menu: &Menu) {
    let area = frame.area();
    let (x, w) = view::column(app, app.cols);
    let stays = "Its checkout, thread and jobs stay.";
    let width = (menu.acts.iter().map(|a| Span::raw(menu.label(*a)).width() as u16 + 12).max().unwrap_or(0)).max(stays.len() as u16 + 4).min(w);
    let height = menu.acts.len() as u16 + 5;
    let rect = Rect::new((x + w).saturating_sub(width), place(app.composer_at.get(), height, area.height), width, height).intersection(area);
    frame.render_widget(Clear, rect);
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(view::grey()).style(Style::new().bg(Color::from_u32(0x1c1c1e))), rect);
    let (x, w) = (rect.x + 2, rect.width.saturating_sub(4));
    put(frame, x, rect.y + 1, w, Line::from(format!("Stop {}?", menu.name)).style(Style::new().bold()));
    put(frame, x, rect.y + 2, w, Line::styled(stays, view::grey()));
    for (i, act) in menu.acts.iter().enumerate() {
        let on = i == menu.pick;
        let key = match act { Act::Turn => app.keys.shown("esc"), Act::Agent => app.keys.shown("ctrl-x"), Act::Thread => String::new() };
        let label = format!("{} {}", if on { "❯" } else { " " }, menu.label(*act));
        let pad = (w as usize).saturating_sub(Span::raw(&label).width() + Span::raw(&key).width());
        let line = Line::from(vec![Span::styled(label, if on { Style::new().bold() } else { Style::new() }), Span::raw(" ".repeat(pad)), Span::styled(key, if on { Style::new().fg(view::accent()) } else { view::grey() })]);
        let y = rect.y + 4 + i as u16;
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
        let menu = |acts: &[Act]| Menu { pane: mux::Pane::default(), name: "codex".into(), subs: 2, acts: acts.to_vec(), pick: 0 };
        let press = |m: &mut Menu, code| m.key(KeyEvent::from(code));
        let mut m = menu(&[Act::Turn, Act::Agent, Act::Thread]);
        assert_eq!(press(&mut m, KeyCode::Esc), Some(Some(Act::Turn)));
        assert_eq!(m.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL)), Some(Some(Act::Agent)));
        assert_eq!((press(&mut m, KeyCode::Up), press(&mut m, KeyCode::Enter)), (None, Some(Some(Act::Thread))));
        assert_eq!(press(&mut m, KeyCode::Char('n')), Some(None));
        // at rest there is no turn to stop: esc only closes it
        assert_eq!(press(&mut menu(&[Act::Agent, Act::Thread]), KeyCode::Esc), Some(None));
        assert_eq!(m.label(Act::Agent), "Stop codex and its 2 subs");
    }
}
