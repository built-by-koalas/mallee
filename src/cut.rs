//! Two agents on one conversation, after a switch that was cut off: a person chooses here which one stays. It stands over the
//! message line, whose words stay as they are. Only the one an arrow or a click chose is kept, by its pane and process: Enter
//! is never for what came to stand there meanwhile.
use std::sync::mpsc;

use mallee::switching::{self, At, Side, Switch};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use crate::{App, Hit, Overlay, STOOD, mux, sub, view};

/// The switch, and pane and process of the two.
type Two = (String, [(String, u32); 2]);

#[derive(Default)]
pub(super) struct Cut {
    pick: Option<(Two, usize)>,
    /// the choice is being carried out
    keeps: Option<mpsc::Receiver<Result<(), String>>>,
    said: Option<String>,
}

pub(super) const ROWS: u16 = 4;

fn two((id, sides): &(String, [Side; 2])) -> Two { (id.clone(), sides.each_ref().map(|s| (s.pane.clone(), s.pid))) }

fn named(agent: &str, model: &str, effort: &str) -> String {
    [agent, &mallee::session::model_name(model), effort].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// What was cut off: an agent that was told nothing yet doesn't have the conversation.
pub(super) fn cut_off(sides: &[Side; 2]) -> &'static str {
    if sides[1].untold { "The hand-over was cut off." } else { "Two agents have this conversation." }
}

fn active(s: &Side) -> String {
    match s.acted.map(|at| view::ago_secs((at / 1000) as i64)).as_deref() {
        _ if s.works => "at work".into(),
        None => "not known when last active".into(),
        Some("now") => "active just now".into(),
        Some("yesterday") => "last active yesterday".into(),
        Some(ago) => format!("last active {ago} ago"),
    }
}

impl App {
    /// The two, one of them the one in hand: a question of that one comes first, and once it has ended there is no choice.
    pub(super) fn cut(&self) -> Option<&(String, [Side; 2])> {
        self.session.cut.as_ref().filter(|(_, sides)| self.overlay == Overlay::None && self.session.state.asks.is_none() && sides.iter().any(|s| s.pane == self.session.pane()))
    }

    /// Both stood in the last frame: scrolled up, or in a low window, they don't.
    fn cut_seen(&self) -> bool {
        let hits = self.hits.borrow();
        [0, 1].iter().all(|&i| hits.iter().any(|(_, h)| *h == Hit::Stays(Some(i))))
    }

    fn cut_pick(&self) -> Option<usize> {
        let now = two(self.cut()?);
        self.cut.pick.as_ref().filter(|(of, _)| *of == now).map(|(_, i)| *i)
    }

    pub(super) fn cut_choose(&mut self, i: usize) {
        self.cut.said = None;
        self.cut.pick = self.cut().map(|c| (two(c), i));
    }

    pub(super) fn cut_keep(&mut self) {
        if self.cut.keeps.is_some() { return; }
        if self.stood_still() {
            (self.cut.pick, self.cut.said) = (None, Some(STOOD.into()));
            return;
        }
        let Some((i, (id, sides))) = self.cut_pick().zip(self.cut().map(two)) else {
            return self.cut.said = Some("Choose with ↑ or ↓ which one stays.".into());
        };
        let (tx, rx) = mpsc::channel();
        (self.cut.keeps, self.cut.said) = (Some(rx), None);
        std::thread::spawn(move || {
            let [(a, pa), (b, pb)] = &sides;
            let _ = tx.send(switching::keep(&sides[i].0, &id, [(a.as_str(), *pa), (b.as_str(), *pb)]));
        });
    }

    /// What the last choice came to.
    pub(super) fn cut_tick(&mut self) {
        let Some(rx) = &self.cut.keeps else { return };
        let came = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("It isn't known whether that was done. Look, then choose again.".into()),
            Ok(came) => came,
        };
        self.cut = Cut::default();
        match came {
            Ok(()) => {
                self.session.cut = None;
                self.session.note = "The other agent is closed. Nothing was sent.".into();
            }
            // (the two can be gone from here by now, and their rows with them)
            Err(why) if self.session.cut.is_none() => self.session.note = why,
            Err(why) => self.cut.said = Some(why),
        }
        self.session.dirty = true;
    }

    /// Whether the key was the choice's. All others are the message line's, and so is a command's Enter.
    pub(super) fn cut_key(&mut self, key: KeyEvent) -> bool {
        let card = self.sub_card.as_ref().is_some_and(|on| *on != (String::new(), 1));
        if !key.modifiers.is_empty() || card || self.input.text.starts_with('/') || self.cut().is_none() || !self.menu().is_empty() { return false; }
        let ours = matches!(key.code, KeyCode::Up | KeyCode::Down | KeyCode::Enter);
        if !self.cut_seen() {
            // (none is chosen or closed that isn't seen: the first key only brings them into view)
            self.cut.pick = None;
            if ours && self.scroll == 0 && let Some((_, sides)) = &self.session.cut { self.session.note = format!("{} Make this window taller to choose which one stays.", cut_off(sides)); }
            if ours { (self.scroll, self.session.dirty) = (0, true); }
            return ours;
        }
        match key.code {
            _ if self.cut.keeps.is_some() => return ours,
            KeyCode::Up => self.cut_choose(0),
            KeyCode::Down => self.cut_choose(self.cut_pick().map_or(0, |_| 1)),
            KeyCode::Enter => self.cut_keep(),
            KeyCode::Esc => return self.cut_stop(),
            _ => return false,
        }
        true
    }

    /// Stops the one chosen, whichever of the two is in hand.
    fn cut_stop(&mut self) -> bool {
        let Some(side) = self.cut_pick().and_then(|i| Some(self.cut()?.1[i].clone())).filter(|s| s.works) else { return false };
        if side.pane == self.session.pane() {
            self.session.interrupt();
            return true;
        }
        let tx = self.session.tx.clone();
        std::thread::spawn(move || {
            let there = mux::all_panes().into_iter().find(|p| p.id == side.pane && p.pid == side.pid);
            let stopped = there.ok_or("That agent isn't there any more.".to_string()).and_then(|p| sub::stop_turn(&p));
            if let Err(e) = stopped { let _ = tx.send(mallee::Msg::Failed(e)); }
        });
        true
    }

    /// The switch that waits, goes on or failed, to be shown; where it left two agents, those are.
    pub(super) fn switch_shown(&self) -> Option<&Switch> {
        self.session.switch.as_ref().filter(|s| self.overlay == Overlay::None && self.session.cut.is_none() && s.at != At::Done && !s.put_away)
    }

    pub(super) fn switch_waits(&self) -> bool { self.session.switch.as_ref().is_some_and(|s| s.at == At::Waits) }

    /// Taken back while it waits; of one that failed the word is put away. What waited behind that is held still.
    pub(super) fn switch_back(&mut self) {
        let Some(s) = self.session.switch.clone().filter(|s| matches!(s.at, At::Waits | At::Failed) && !s.put_away) else { return };
        let (t, tx) = (self.session.target(), self.session.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(match switching::take_back(&t.pane, &s.id) {
                Ok(()) => mallee::Msg::Switch(t.epoch, (s.at == At::Failed).then(|| Switch { put_away: true, ..s }), None),
                Err(e) => mallee::Msg::Failed(e),
            });
        });
    }

    pub(super) fn switch_row(&self) -> Option<(Line<'static>, Option<Hit>)> {
        let s = self.switch_shown()?;
        let name = named(&s.agent, &s.model, &s.effort);
        let runs = self.session.runs();
        // (alt ↑ takes the message beside it first)
        let back = if self.session.queue.is_empty() { "  alt ↑ ×" } else { "  ×" };
        let (words, style, back) = match (s.at, s.why) {
            // (another agent was to take over. The reasons are a switch's)
            (At::Failed, _) if !s.agent.is_empty() => (format!("not handed over to {name}"), Style::new().fg(Color::Yellow), back),
            _ if !s.agent.is_empty() => (format!("handing over to {name}…"), view::grey(), ""),
            (At::Failed, why) => (format!("not switched to {name}{}", why.map(|w| format!(": {}", w.said())).unwrap_or_default()), Style::new().fg(Color::Yellow), back),
            (At::Waits, None) => (format!("switches to {name} when {runs} is done"), view::grey(), back),
            (At::Waits, Some(why)) => (format!("switches to {name} later: {}", why.said()), view::grey(), back),
            (At::Going | At::Done, _) => (format!("switching to {name}…"), view::grey(), ""),
        };
        Some((Line::from(vec![Span::styled("( ", view::dim()), Span::styled(words, style), Span::styled(back, view::dim()), Span::styled(" )", view::dim())]), (!back.is_empty()).then_some(Hit::SwitchBack)))
    }

    pub(super) fn cut_lines(&self) -> Vec<(Line<'static>, Option<Hit>)> {
        let Some((_, sides)) = self.cut() else { return Vec::new() };
        let (pick, amber) = (self.cut_pick(), Style::new().fg(Color::Yellow));
        let names = sides.each_ref().map(|s| named(&s.agent, &s.model, &s.effort));
        let untold = sides[1].untold;
        let wide = names.iter().map(|n| Span::raw(n.as_str()).width()).max().unwrap_or(0);
        let mut out = vec![(Line::from(Span::styled(format!("{} Which {} stays?", cut_off(sides), if untold { "agent" } else { "one" }), amber.bold())), None)];
        for (i, (side, name)) in sides.iter().zip(names).enumerate() {
            let on = pick == Some(i);
            let gap = " ".repeat(wide - Span::raw(name.as_str()).width() + 2);
            let role = match i {
                0 => format!("was here first · {}", active(side)),
                _ if untold => format!("doesn't know this conversation yet{}", if side.works { " · at work" } else { "" }),
                _ => format!("was to take over · {}", active(side)),
            };
            let stop = if on && side.works { " · Esc stops it" } else { "" };
            let style = if on { view::HOME_TEXT.bold() } else { view::HOME_TEXT };
            let row = vec![Span::styled(if on { "❯ " } else { "  " }, view::home_key()), Span::styled(name, style), Span::styled(format!("{gap}{role}{stop}"), view::grey())];
            out.push((Line::from(row), Some(Hit::Stays(Some(i)))));
        }
        out.push(match (&self.cut.keeps, &self.cut.said, pick) {
            (Some(_), ..) => (Line::from(Span::styled("  Closing the other one…", view::grey())), None),
            (_, Some(why), _) => (Line::from(Span::styled(format!("  {why}"), amber)), None),
            (.., Some(i)) if untold => (Line::from(vec![Span::styled("  Enter keeps it", view::home_key()), Span::styled(if i == 0 { " and closes the other, which was told nothing yet." } else { " and closes the other. The one you keep was told nothing yet." }, view::grey())]), Some(Hit::Stays(None))),
            (.., None) if untold => (Line::from(vec![Span::styled("  ↑↓ choose", view::home_key()), Span::styled(" · the new one was told nothing yet", view::grey())]), None),
            (.., Some(_)) => (Line::from(vec![Span::styled("  Enter keeps it", view::home_key()), Span::styled(" and closes the other. It may not know what was said to that one.", view::grey())]), Some(Hit::Stays(None))),
            (.., None) => (Line::from(vec![Span::styled("  ↑↓ choose", view::home_key()), Span::styled(" · the one that stays may not know what was said to the other", view::grey())]), None),
        });
        out
    }
}
