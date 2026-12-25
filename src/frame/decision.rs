//! Only a run attached to the thread on screen may take over the Focus strip.
use super::*;
use crate::compose::Composer;
use mallee::factory::{Ask, AskKey, Pick, Run, RunState};

pub(super) struct Question {
    app: Option<String>,
    pub(super) ask: Ask,
}

pub(super) fn waiting(backend: &mut Backend, thread: &mallee::api::ThreadKey) -> Result<Option<Question>, String> {
    let Reply::Changes(changes) = backend.execute(Command::Sync { cursor: Default::default() })? else {
        return Err("Expected workspace changes.".into());
    };
    let matches = |run: Run| {
        (run.origin_thread.as_ref() == Some(thread) && run.state == RunState::NeedsYou).then_some(run.ask).flatten()
    };
    for app in changes.apps {
        if let Some(ask) = app.state.records.into_iter().flat_map(|r| r.runs).find_map(|job| matches(job.run)) {
            return Ok(Some(Question { app: Some(app.manifest.id), ask }));
        }
    }
    Ok(changes.workspace.into_iter().flat_map(|w| w.runs).find_map(matches).map(|ask| Question { app: None, ask }))
}

#[derive(Default)]
pub(super) struct Draft {
    key: Option<AskKey>,
    selected: Option<usize>,
    reason: Composer,
    error: String,
    sending: bool,
}

impl App {
    pub(super) fn decision(&self) -> Option<&Question> {
        if !self.frame.focus.code() && !(self.changes_open() && self.frame.changes.answering) {
            return None;
        }
        self.frame.data.as_ref()?.question.as_ref()
    }

    pub(super) fn update_decision(&mut self) {
        let key = self.decision().map(|q| q.ask.key.clone());
        if key.is_none() || self.frame.decision.key.is_some() && self.frame.decision.key != key {
            if self.frame.changes.answering && self.changes_open() { self.frame.right = true; }
            self.frame.changes.answering = false;
        }
        if self.frame.decision.key != key {
            self.frame.decision = Draft { key, ..Default::default() };
        }
    }

    pub(super) fn decision_failed(&mut self, error: &str) {
        if self.frame.decision.sending {
            self.frame.decision.sending = false;
            self.frame.decision.error = error.to_owned();
        }
    }

    pub(super) fn choose_answer(&mut self, index: usize) {
        if self.frame.decision.sending || !self.decision().is_some_and(|q| index < q.ask.options.len()) {
            return;
        }
        self.frame.right = false;
        self.tabs.typing = None;
        self.frame.decision.selected = Some(index);
        self.frame.decision.error.clear();
    }

    pub(super) fn submit_decision(&mut self) {
        let Some(q) = self.decision() else { return };
        let draft = &self.frame.decision;
        if draft.sending || draft.key.as_ref() != Some(&q.ask.key) {
            return;
        }
        let Some(choice) = draft.selected.and_then(|i| q.ask.options.get(i)) else {
            self.frame.decision.error = "Choose an answer first.".into();
            return;
        };
        let reason = if choice.needs_reason { draft.reason.text.trim() } else { "" };
        if choice.needs_reason && reason.is_empty() {
            self.frame.decision.error = "Say what should change first.".into();
            return;
        }
        let command = Command::Decide {
            app: q.app.clone(),
            key: q.ask.key.clone(),
            pick: choice.pick,
            reason: reason.to_owned(),
        };
        self.frame.decision.sending = true;
        self.request_frame(Request::Answer(Box::new(command)));
    }

    fn writing_reason(&self) -> bool {
        self.decision().and_then(|q| q.ask.options.get(self.frame.decision.selected?)).is_some_and(|o| o.needs_reason)
    }

    pub(crate) fn decision_paste(&mut self, words: &str) -> bool {
        if !self.uses_frame() || self.frame.right || self.decision().is_none() {
            return false;
        }
        if self.writing_reason() && !self.frame.decision.sending {
            self.frame.decision.reason.insert(words);
            self.session.dirty = true;
        }
        true
    }

    pub(super) fn decision_key(&mut self, key: KeyEvent) -> bool {
        if self.frame.right
            || self.decision().is_none()
            || self.keys.starts_panes(key)
            || self.keys.starts_workspace(key)
        {
            return false;
        }
        self.session.dirty = true;
        if self.frame.decision.sending {
            return true;
        }
        let reason = self.writing_reason();
        match key.code {
            KeyCode::Esc if self.frame.changes.answering => {
                self.frame.changes.answering = false;
                self.frame.right = true;
            }
            KeyCode::Esc => self.focus_strip(false),
            KeyCode::Enter => self.submit_decision(),
            KeyCode::Char(c @ '1'..='9') if !reason || self.frame.decision.reason.text.is_empty() => {
                self.choose_answer(c as usize - '1' as usize)
            }
            code if reason && (key.modifiers - ratatui::crossterm::event::KeyModifiers::SHIFT).is_empty() => {
                self.frame.decision.error.clear();
                self.frame.decision.reason.field_key(code);
            }
            _ => {}
        }
        true
    }
}

pub(super) fn draw(app: &mut App, f: &mut Frame) {
    let (w, h) = (f.area().width, f.area().height);
    let Some(q) = app.frame.data.as_ref().and_then(|d| d.question.as_ref()) else { return };
    let d = &app.frame.decision;
    line(f, 2, h - 4, w - 4, &format!("◆ {}", q.ask.question), Style::new().yellow());
    let mut x = 2;
    for (i, o) in q.ask.options.iter().enumerate() {
        let name = match o.pick {
            Pick::Approve => "Approve",
            Pick::SendBack => "Send back",
            _ => &o.label,
        };
        let text = format!("{} {name}", i + 1);
        let width = (Span::raw(&text).width() as u16).min((w - 18).saturating_sub(x));
        if width == 0 {
            break;
        }
        line(
            f,
            x,
            h - 3,
            width,
            &text,
            if d.selected == Some(i) { view::home_key().bold().underlined() } else { view::HOME_TEXT },
        );
        app.frame.targets.push((Rect::new(x, h - 3, width, 1), Target::Answer(i)));
        x += width + 2;
    }
    line(f, w - 15, h - 3, 14, if d.sending { "Sending…" } else { "Send answer" }, view::home_key());
    app.frame.targets.push((Rect::new(w - 15, h - 3, 12, 1), Target::SendAnswer));
    if app.writing_reason() && !app.frame.right {
        d.reason.draw_field(f, Rect::new(2, h - 2, w - 4, 1));
    } else if let Some(o) = d.selected.and_then(|i| q.ask.options.get(i)) {
        line(f, 2, h - 2, w - 4, &o.consequence, view::HOME_META);
    }
    let hint = if app.frame.changes.answering { "Enter  Send answer    Esc  Back to changes" } else if app.frame.right { "⌃Q J to answer" } else { "Enter  Send answer    ⌃Q K  Back to the terminal" };
    line(f, 2, h - 1, w - 4, if d.error.is_empty() { hint } else { &d.error }, view::HOME_META);
}
