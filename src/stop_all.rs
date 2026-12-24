//! "Stop all agents": the question, who didn't stop, and the lift. What it does is `mallee::halt`'s.

use crate::view::{self, hit, put};
use crate::{App, Hit};
use mallee::halt::{self, EVERYWHERE, How, Met, Stood};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Work,
    /// asked again before anything ends
    AskClose,
    Close,
    Back,
    Lift,
    GoOn,
    /// the screen of the first that didn't stop
    Look,
    Leave,
}

/// What a stop or a close came to, said by the thread that did it.
#[derive(Default)]
struct Done {
    stood: Vec<Stood>,
    /// other machines, and what couldn't be done
    lines: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step { Ask, Close, Sent }

pub(super) struct Menu {
    /// everything on this computer, then the project this window is in where it has agents or a stop
    met: Vec<Met>,
    at: usize,
    step: Step,
    pick: usize,
    done: Arc<Mutex<Option<Done>>>,
    /// since when the second question is on screen
    pub(super) asked: std::cell::Cell<Option<Instant>>,
}

fn count(n: usize, one: &str, many: &str) -> Option<String> { match n { 0 => None, 1 => Some(format!("1 {one}")), n => Some(format!("{n} {many}")) } }

fn what(place: &str) -> String { if place == EVERYWHERE { "everything on this computer".into() } else { halt::named(place) } }

/// "shop is stopped", "All stopped".
pub(super) fn stopped(place: &str) -> String { if place == EVERYWHERE { "All stopped".into() } else { format!("{} is stopped", halt::named(place)) } }

impl Menu {
    fn met(&self) -> &Met { &self.met[self.at] }

    /// A double click or a held key ends nothing: the question has to have been there to read.
    fn read(&self) -> bool { self.step == Step::Close && self.asked.get().is_some_and(|at| at.elapsed() >= Duration::from_millis(700)) }

    /// Its rows: what each does and says.
    fn acts(&self) -> Vec<(Act, String)> {
        let met = self.met();
        match self.step {
            Step::Ask if met.stopped.is_some() => {
                let mut acts = vec![(Act::Lift, "Lift the stop".into())];
                if met.broken_off > 0 { acts.push((Act::GoOn, format!("Lift it, and tell the {} to go on", met.broken_off))); }
                acts
            }
            Step::Ask => vec![(Act::Work, "Stop their work".into()), (Act::AskClose, "Close them all…".into())],
            Step::Close => vec![(Act::Back, "Back".into()), (Act::Close, format!("Close {}", count(met.agents.len(), "agent", "agents").unwrap_or_else(|| "them".into())))],
            Step::Sent => {
                let done = self.done.lock().unwrap_or_else(|e| e.into_inner());
                let Some(done) = done.as_ref() else { return vec![(Act::Leave, "Leave it: it goes on".into())] };
                let mut acts = vec![];
                if let Some(works) = done.stood.iter().find(|s| matches!(s.how, How::Works(_))) {
                    acts = vec![(Act::Work, format!("Try {} again", works.name)), (Act::AskClose, "Close them all…".into()), (Act::Look, format!("Look at {}'s terminal", works.name))];
                }
                acts.push((Act::Leave, "Done".into()));
                acts
            }
        }
    }

    /// What stands over the rows.
    fn says(&self) -> Vec<String> {
        let met = self.met();
        let mut says = vec![];
        match self.step {
            Step::Ask if met.stopped.is_some() => {
                says.push(format!("{}.", stopped(&met.place)));
                let waits: Vec<String> = [count(met.tasks, "task for a helper", "tasks for helpers"), count(met.runs, "factory run", "factory runs")].into_iter().flatten().collect();
                if !waits.is_empty() { says.push(format!("What waits goes when you lift it: {}.", waits.join(", "))); }
                if met.broken_off > 0 { says.push("Those that were stopped rest until you write to them.".into()); }
            }
            Step::Ask => {
                says.push(format!("{} here.", count(met.works, "agent works", "agents work").unwrap_or_else(|| "No agent works".into())));
                says.push("Stopping leaves every thread open. mallee starts and sends nothing by itself until you lift it.".into());
                if met.runs > 0 { says.push(format!("A run finishes its step first: {} until then.", count(met.steps, "agent goes on", "agents go on").unwrap_or_default())); }
                for a in &met.asks { says.push(format!("◆ {} asks you something. Its question stays open.", a.name)); }
                if !met.jobs.is_empty() { says.push(format!("Servers and tests go on: {}.", met.jobs.join(", "))); }
            }
            Step::Close => {
                says.push(format!("Ends all {} here, at rest or not. Their threads can be resumed.", count(met.agents.len(), "agent", "agents").unwrap_or_else(|| "agents".into())));
                says.push("Messages waiting for them, and words not yet sent in a box, may be lost.".into());
                if let Some(tasks) = count(met.tasks, "task kept for a helper is lost", "tasks kept for helpers are lost") { says.push(format!("{tasks}.")); }
            }
            Step::Sent => match self.done.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                None => says.push("Stopping. Nothing new begins.".into()),
                Some(done) => {
                    says.extend(done.stood.iter().map(Stood::said));
                    says.extend(done.lines.iter().cloned());
                    if says.is_empty() { says.push("Nobody is at work.".into()); }
                }
            },
        }
        says
    }

    /// An act, or nothing: Esc and a key that isn't its own close it.
    fn key(&mut self, key: KeyEvent) -> Option<Option<Act>> {
        let n = self.acts().len();
        match key.code {
            KeyCode::Down | KeyCode::Tab => self.pick = (self.pick + 1) % n,
            KeyCode::Up | KeyCode::BackTab => self.pick = (self.pick + n - 1) % n,
            KeyCode::Left | KeyCode::Right if self.step == Step::Ask && self.met.len() > 1 => (self.at, self.pick) = (1 - self.at, 0),
            KeyCode::Enter => return Some(self.acts().into_iter().nth(self.pick.min(n - 1)).map(|a| a.0)),
            KeyCode::Esc => return Some(None),
            _ => {}
        }
        None
    }
}

impl App {
    /// The question, or where something is stopped already, the lift.
    pub(super) fn open_halt(&mut self) {
        let met = match halt::look() {
            Ok(met) => met,
            Err(e) => return self.session.note = format!("The agents can't be listed: {e}"),
        };
        let here = halt::place(&self.sidebar_root());
        let met: Vec<Met> = met.into_iter().filter(|m| m.place == EVERYWHERE || Some(&m.place) == here.as_ref()).collect();
        // (this project first, unless only everything is stopped)
        let at = if met.len() > 1 && !(met[0].stopped.is_some() && met[1].stopped.is_none()) { 1 } else { 0 };
        self.session.dirty = true;
        self.halting = Some(Menu { met, at, step: Step::Ask, pick: 0, done: Default::default(), asked: Default::default() });
    }

    pub(super) fn halt_key(&mut self, key: KeyEvent) {
        let Some(menu) = &mut self.halting else { return };
        match menu.key(key) {
            None => {}
            Some(None) => self.halting = None,
            Some(Some(act)) => self.halt_act(act),
        }
        self.session.dirty = true;
    }

    pub(super) fn halt_act(&mut self, act: Act) {
        let Some(mut menu) = self.halting.take() else { return };
        self.session.dirty = true;
        let place = menu.met().place.clone();
        let tx = self.session.tx.clone();
        let root = if place == EVERYWHERE { None } else { Some(self.sidebar_root()) };
        match act {
            Act::Leave => return,
            Act::Look => {
                let works = menu.done.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|d| d.stood.iter().find(|s| matches!(s.how, How::Works(_))).map(|s| s.pane.clone()));
                if let Some(pane) = works { self.screen_of(&pane); }
                return;
            }
            Act::Back => (menu.step, menu.pick) = (Step::Ask, 0),
            // (the keyboard stands on Back: a second Enter ends nothing)
            Act::AskClose => {
                if menu.step == Step::Sent { let Ok(met) = halt::look() else { return }; let Some(now) = met.into_iter().find(|m| m.place == place) else { return }; menu.met[menu.at] = now; }
                (menu.step, menu.pick) = (Step::Close, 0);
                menu.asked.set(None);
            }
            Act::Work => {
                // here, so that nothing begins from this key on
                let halt = match halt::begin(&place) { Ok(halt) => halt, Err(e) => return self.session.note = format!("Not stopped: {e}") };
                (menu.step, menu.pick, menu.done) = (Step::Sent, 0, Default::default());
                let done = menu.done.clone();
                std::thread::spawn(move || {
                    let (stood, there) = std::thread::scope(|s| {
                        let there = s.spawn(|| halt::stop_elsewhere(root.as_deref()));
                        (halt::stop_work(&halt), there.join().unwrap_or_else(|_| Err("They didn't answer.".into())))
                    });
                    let mut said = Done::default();
                    match stood { Ok(stood) => said.stood = stood, Err(e) => said.lines.push(e) }
                    match there {
                        Err(why) => said.lines.push(format!("Other machines were not stopped: {why}")),
                        Ok(there) => said.lines.extend(there.into_iter().map(|(machine, did)| match did {
                            Err(no) => no.stopping(&machine),
                            Ok(Err(why)) => format!("{machine} is stopped too. Nobody can say who still works there: {why}"),
                            Ok(Ok(stood)) => match stood.iter().filter(|s| matches!(s.how, How::Works(_))).count() {
                                0 => format!("{machine} is stopped too."),
                                n => format!("{machine} is stopped too. {n} still at work there."),
                            },
                        })),
                    }
                    *done.lock().unwrap_or_else(|e| e.into_inner()) = Some(said);
                    let _ = tx.send(mallee::session::Msg::Failed(stopped(&place)));
                });
            }
            Act::Close if !menu.read() => {}
            Act::Close => {
                let stamp = menu.met().stamp();
                (menu.step, menu.pick, menu.done) = (Step::Sent, 0, Default::default());
                let done = menu.done.clone();
                std::thread::spawn(move || {
                    let mut said = Done::default();
                    let note = match halt::close_all(&place, &stamp) {
                        Ok((n, left)) => { said.stood = left; format!("Closed {}", count(n, "agent", "agents").unwrap_or_else(|| "no agent".into())) }
                        Err(e) => { said.lines.push(e.clone()); e }
                    };
                    *done.lock().unwrap_or_else(|e| e.into_inner()) = Some(said);
                    let _ = tx.send(mallee::session::Msg::Failed(note));
                });
            }
            Act::Lift | Act::GoOn => {
                let go_on = act == Act::GoOn;
                let (Some(at), who) = (menu.met().stopped, halt::Who::now()) else { return };
                self.session.note = format!("Lifting the stop of {}…", what(&place));
                std::thread::spawn(move || {
                    let did = if go_on { halt::lift_and_go_on(&place, at, who) } else { halt::lift_shown(&place, at).map(|()| (0, vec![])) };
                    let lifted = did.is_ok();
                    let mut note = match did {
                        Ok((_, missed)) => std::iter::once("Lifted. What waited goes now".to_string()).chain(missed).collect::<Vec<_>>().join(" · "),
                        Err(e) => format!("The stop was not lifted: {e}"),
                    };
                    // (refused here, nothing is lifted anywhere)
                    for (machine, did) in if lifted { halt::lift_elsewhere(root.as_deref()).unwrap_or_default() } else { vec![] } {
                        if let Err(no) = did { note = format!("{note} · {}", no.lifting(&machine)); }
                    }
                    let _ = tx.send(mallee::session::Msg::Failed(note));
                });
                return;
            }
        }
        self.halting = Some(menu);
    }
}

/// The line at the foot of the sidebar: what is stopped, else how many work. None where neither.
pub(super) fn line(app: &App, working: usize) -> Option<(Line<'static>, &'static str)> {
    if let Some(halt) = halt::over(&app.sidebar_root()) {
        return Some((Line::from(vec![Span::styled(" ■ ", Style::new().fg(Color::Yellow)), Span::styled(stopped(&halt.place), Style::new().bold())]), "lift"));
    }
    (working > 0).then(|| (Line::from(vec![Span::styled(" ● ", view::grey()), Span::raw(format!("{working} at work"))]), "stop all"))
}

/// The second question up, not yet drawn.
#[cfg(test)]
pub(super) fn closing() -> Menu {
    Menu { met: vec![Met { place: EVERYWHERE.into(), ..Default::default() }], at: 0, step: Step::Close, pick: 0, done: Default::default(), asked: Default::default() }
}

pub(super) fn draw(app: &App, frame: &mut Frame, menu: &Menu) {
    if menu.step == Step::Close && menu.asked.get().is_none() { menu.asked.set(Some(Instant::now())); }
    let area = frame.area();
    let width = area.width.min(78);
    let inner = width.saturating_sub(6).max(20) as usize;
    let says: Vec<String> = menu.says().iter().flat_map(|s| view::wrap(s, inner)).collect();
    let acts = menu.acts();
    let wheres = (menu.step == Step::Ask && menu.met.len() > 1).then(|| {
        let name = |at: usize| Span::styled(format!(" {} ", what(&menu.met[at].place)), if menu.at == at { Style::new().bold().bg(view::PICKED) } else { view::grey() });
        Line::from(vec![Span::styled("Where  ", view::grey()), name(1), Span::raw(" "), name(0), Span::styled("  ← →", view::grey())])
    });
    let head = 3 + 2 * u16::from(wheres.is_some());
    // the rows to choose from are kept in a small window; what is said over them is cut
    let height = (head + says.len() as u16 + 1 + acts.len() as u16 + 1).min(area.height);
    let room = height.saturating_sub(head + 2 + acts.len() as u16) as usize;
    let rect = Rect::new((area.width - width) / 2, (area.height - height) / 2, width, height).intersection(area);
    frame.render_widget(Clear, rect);
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(view::grey()).style(Style::new().bg(Color::from_u32(0x1c1c1e))), rect);
    let (x, w) = (rect.x + 3, rect.width.saturating_sub(6));
    let title = if menu.met().stopped.is_some() && menu.step == Step::Ask { "Lift the stop" } else { "Stop all agents" };
    put(frame, x, rect.y + 1, w, Line::from(title).style(Style::new().bold()));
    if let Some(line) = wheres { put(frame, x, rect.y + 3, w, line); }
    for (i, said) in says.iter().take(room).enumerate() { put(frame, x, rect.y + head + i as u16, w, Line::from(said.clone())); }
    let first = rect.y + head + says.len().min(room) as u16 + 1;
    let pick = menu.pick.min(acts.len().saturating_sub(1));
    for (i, (act, label)) in acts.into_iter().enumerate() {
        let y = first + i as u16;
        if y + 1 >= rect.bottom() { break; }
        let on = i == pick;
        let line = Line::from(Span::styled(format!("{} {label}", if on { "❯" } else { " " }), if on { Style::new().bold() } else { Style::new() }));
        put(frame, x, y, w, if on { view::filled(line, w as usize, view::PICKED) } else { line });
        hit(app, x, y, w, 1, Hit::HaltAct(act));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(met: Met) -> Menu { Menu { met: vec![met], at: 0, step: Step::Ask, pick: 0, done: Default::default(), asked: Default::default() } }

    /// Nothing ends at one key: the second question stands on Back, and what it says names what is lost.
    #[test]
    fn closing_all_is_asked_again_and_enter_alone_goes_back() {
        let mut m = menu(Met { place: EVERYWHERE.into(), agents: vec![("%1".into(), 1, String::new()), ("%2".into(), 2, String::new())], works: 1, tasks: 1, ..Default::default() });
        let press = |m: &mut Menu, code| m.key(KeyEvent::from(code));
        assert_eq!(press(&mut m, KeyCode::Enter), Some(Some(Act::Work)));
        assert!(m.says().iter().any(|s| s == "1 agent works here."), "{:?}", m.says());
        m.step = Step::Close;
        assert!(!m.read(), "not before it was drawn");
        m.asked.set(Some(Instant::now()));
        assert!(!m.read(), "nor at once");
        m.asked.set(Instant::now().checked_sub(Duration::from_secs(1)));
        assert!(m.read());
        assert_eq!((press(&mut m, KeyCode::Enter), press(&mut m, KeyCode::Esc)), (Some(Some(Act::Back)), Some(None)));
        assert!(m.says().join(" ").contains("1 task kept for a helper is lost"), "{:?}", m.says());
    }

    #[test]
    fn where_it_is_stopped_the_box_lifts_and_go_on_is_never_first() {
        let m = menu(Met { place: EVERYWHERE.into(), stopped: Some(1), broken_off: 3, ..Default::default() });
        assert_eq!(m.acts().iter().map(|a| a.0).collect::<Vec<_>>(), [Act::Lift, Act::GoOn]);
        assert_eq!(m.says()[0], "All stopped.");
    }
}
