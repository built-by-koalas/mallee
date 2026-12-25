//! A factory run and what it asks. The person answers it here: the answer is held to the very question that was drawn,
//! and a yes to one that was read to its end. Workflow setup remains separate from answering a run.
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mallee::compose::Composer;
use mallee::drafts;
use mallee::factory::{self, AnswerError, AskKind, Pick, RunState, Screen};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::inbox::{AMBER, CARD, Typed, button};
use super::{Did, Page, keys};
use crate::view::{HOME_META, HOME_TEXT, accent, cut, filled, hit, more_lines, put, rows_of, wrap};
use crate::{App, Hit};

/// How often the runs are read: files only, so a question is in the Inbox soon after it is asked.
const READ: Duration = Duration::from_secs(2);
const MOVED: &str = "What you saw has changed. Nothing was sent.";
const SOON: &str = "That came too soon and was not taken. Choose again.";
const STRAY: &str = "Words aren't taken here.";
/// How long a question stands before a key counts for it: one pressed as it came was meant for what stood there before.
const STANDS: Duration = Duration::from_millis(700);
/// The rows words of your own have.
const FIELD: usize = 4;

/// The runs as last read, by a thread of this page's; the rest of the app asks them while it draws.
#[derive(Default)]
pub struct Runs {
    /// by project. One whose runs can't be read now keeps those read last
    known: BTreeMap<String, Vec<factory::Run>>,
    reading: Option<JoinHandle<Vec<(String, Vec<factory::Run>)>>>,
    read: Option<Instant>,
}

impl Runs {
    /// Each once: two projects can be checkouts of one repository.
    fn all(&self) -> impl Iterator<Item = &factory::Run> {
        let mut seen = HashSet::new();
        self.known.values().flatten().filter(move |r| seen.insert(r.id.as_str()))
    }
}

/// A run's row in its project's list, its agents' panes under it.
pub struct Run {
    pub id: String,
    pub title: String,
    pub state: mallee::sub::State,
    pub agents: Vec<String>,
}

/// What a run asks: a line in the Inbox that opens it, never answered there.
pub struct Ask {
    pub run: String,
    pub title: String,
    pub words: String,
}

pub fn open(app: &mut App, run: Option<&str>) -> Option<Box<dyn Page>> {
    let run = app.factory.all().find(|r| Some(r.id.as_str()) == run)?.clone();
    Some(Box::new(RunPage::of(run)))
}

/// Once a turn of the screen's loop, the page open or not. Whether something new was read.
pub fn turn(app: &mut App) -> bool {
    let mut news = false;
    if app.factory.reading.as_ref().is_some_and(|j| j.is_finished()) && let Some(job) = app.factory.reading.take() {
        for (project, runs) in job.join().unwrap_or_default() {
            if app.factory.known.get(&project).map_or(!runs.is_empty(), |was| *was != runs) {
                app.factory.known.insert(project, runs);
                news = true;
            }
        }
    }
    if app.factory.reading.is_none() && app.factory.read.is_none_or(|t| t.elapsed() >= READ) {
        let mut projects = vec![app.sidebar_root()];
        projects.extend(app.world.iter().flat_map(|w| w.projects.iter().cloned()));
        app.factory.read = Some(Instant::now());
        app.factory.reading = Some(std::thread::spawn(move || {
            let pending = mallee::apps::Registry::open().and_then(|mut r|r.waiting()).ok().map(|runs|("apps".into(), runs));
            pending.into_iter().chain(projects.into_iter().filter_map(|p| factory::runs(Path::new(&p)).ok().map(|runs| (p, runs)))).collect()
        }));
    }
    news
}

pub fn rows(app: &App, project: &str) -> Vec<Run> {
    use mallee::sub::State;
    app.factory.known.get(project).into_iter().flatten().map(|r| {
        let state = match r.state {
            RunState::Preparing | RunState::Working | RunState::Stopping => State::Working,
            RunState::NeedsYou => State::Waiting,
            RunState::Unknown { .. } | RunState::Stopped { .. } => State::Failed,
            RunState::Finished { .. } => State::Done,
        };
        let agents = app.sidebar.panes.iter().filter(|p| p.factory == r.id && factory::names(r, &p.id))
            .map(|p| p.id.clone()).collect();
        Run { id: r.id.clone(), title: name(r), state, agents }
    }).collect()
}

pub fn asks(app: &App) -> Vec<Ask> {
    app.factory.all().filter_map(|r| asked(r).map(|a| Ask { run: r.id.clone(), title: name(r), words: a.question.lines().map(plainly).collect::<Vec<_>>().join(" ") })).collect()
}

/// Whether an agent of a run is in this pane: nothing answers it but the person.
pub fn has(app: &App, pane: &str) -> bool {
    app.sidebar.panes.iter().any(|p| p.id == pane && !p.factory.is_empty()) || app.factory.all().any(|r| factory::names(r, pane))
}

/// Where a run works; none once that is gone.
pub fn checkout(app: &App, run: &str) -> Option<PathBuf> {
    let path = app.factory.all().find(|r| r.id == run)?.worktree.as_ref()?;
    Some(PathBuf::from(path)).filter(|p| p.is_dir())
}

/// What it asks the person now: one being stopped asks nothing more.
fn asked(run: &factory::Run) -> Option<&factory::Ask> { run.ask.as_ref().filter(|_| run.state == RunState::NeedsYou) }

fn name(run: &factory::Run) -> String {
    let goal = run.setup.input.goal.lines().map(str::trim).find(|l| !l.is_empty());
    plainly(goal.unwrap_or(&run.setup.workflow.title))
}

/// A line as it is, on one row: what would move, hide or turn the words around it is written out.
fn plainly(line: &str) -> String {
    line.chars().fold(String::new(), |mut out, c| {
        match c {
            '\t' => out += "    ",
            '\u{61c}' | '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
            | '\u{180e}' | '\u{3164}' | '\u{115f}' | '\u{1160}' | '\u{ffa0}' | '\u{e0000}'..='\u{e007f}' => out += &format!("<U+{:04X}>", c as u32),
            c if c.is_control() => out += &format!("<U+{:04X}>", c as u32),
            c => out.push(c),
        }
        out
    })
}

/// Whether it lets the run go on with what was shown, rather than back, or to its end.
fn grants(pick: Pick) -> bool { !matches!(pick, Pick::SendBack | Pick::No | Pick::Stop) }

/// The words begun for this answer at this step: a question drawn anew for a later commit offers them again.
fn words_file(ask: &factory::Ask, pick: Pick) -> PathBuf {
    let whose = format!("{}\0{pick:?}", ask.key.step);
    mallee::config_file("page-drafts").join(format!("run-{}", drafts::note_file(Path::new(&ask.key.run), &whose)))
}

enum Click { Choice(usize), Send, Turn }

type Sent = Result<factory::Run, AnswerError>;

struct RunPage {
    run: factory::Run,
    /// it can't be read now, and why
    lost: Option<String>,
    reading: Option<JoinHandle<Result<factory::Run, String>>>,
    read: Option<Instant>,
    /// the question drawn last: no other is answered
    shown: Option<factory::Ask>,
    /// since when it stands on the screen
    since: Option<Instant>,
    pick: Option<Pick>,
    /// since when that choice is drawn: the rows move as it is, and a second click can land on another
    chosen: Option<Instant>,
    /// Why keys do nothing: they were meant for another question, or were words. Until ⌃L or a click, as in the Inbox.
    held: Option<&'static str>,
    /// the words of the pick that takes some, and their file
    words: Typed,
    file: Option<PathBuf>,
    /// those words were not on the screen yet as they are
    unseen: bool,
    /// the answers stood on the screen as it was drawn last, with nothing over them
    stood: bool,
    offset: usize,
    overflow: usize,
    page: usize,
    /// how far it was shown, row after row from the first, at that width; and that all of it was, once
    upto: (u16, usize),
    whole: bool,
    sending: Option<mpsc::Receiver<Sent>>,
    clicks: Vec<Click>,
}

impl RunPage {
    fn of(run: factory::Run) -> Self {
        RunPage {
            run, lost: None, reading: None, read: None, shown: None, since: None, pick: None, chosen: None, held: None, words: Typed::default(), file: None, unseen: false, stood: false,
            offset: 0, overflow: 0, page: 0, upto: (0, 0), whole: false, sending: None, clicks: vec![],
        }
    }

    /// The run as it is now. What was chosen for a question that is no longer asked goes with it; its words stay in their file.
    fn take(&mut self, app: &mut App, run: factory::Run) {
        // (a reading begun before the answer went)
        if run.revision < self.run.revision { return; }
        self.run = run;
        if self.shown.is_none() || self.shown.as_ref() == asked(&self.run) { return; }
        self.moved(app);
    }

    /// Another question, or none, stands where the one shown was: no key that was meant for that one is for this.
    fn moved(&mut self, app: &mut App) {
        let another = asked(&self.run).is_some();
        let mut says = if another { MOVED } else { "This is no longer asked. Nothing was sent." }.to_owned();
        if self.unsaved() { says += &format!(" Your words were: {}", self.words.words.text); }
        else if !self.words.kept.trim().is_empty() { says += " Your words are kept."; }
        app.session.note = says;
        self.held = another.then_some(MOVED);
        self.let_go();
    }

    fn let_go(&mut self) {
        (self.shown, self.since, self.pick, self.file, self.words) = (None, None, None, None, Typed::default());
        (self.offset, self.upto, self.whole, self.stood) = (0, (0, 0), false, false);
    }

    fn options(&self) -> &[factory::Choose] { self.shown.as_ref().map_or(&[], |a| &a.options) }

    /// It hasn't stood in sight for a moment. Each key that comes so early begins the moment anew: one held down never counts.
    fn too_soon(&mut self, app: &mut App) -> bool {
        if self.since.is_some_and(|t| t.elapsed() >= STANDS) { return false; }
        self.since = Some(Instant::now());
        app.session.note = SOON.into();
        true
    }

    fn choose(&mut self, app: &mut App, i: usize) {
        if !self.stood || self.too_soon(app) { return; }
        let Some((ask, option)) = self.shown.as_ref().and_then(|a| Some((a, a.options.get(i)?))) else { return };
        if self.pick == Some(option.pick) { return; }
        let file = option.needs_reason.then(|| words_file(ask, option.pick));
        let pick = option.pick;
        if !self.keep(app) { return; }
        self.words = Typed::default();
        if let Some(file) = &file {
            self.words.kept = drafts::kept(file);
            self.words.words.set(self.words.kept.clone());
        }
        self.unseen = !self.words.kept.is_empty();
        (self.pick, self.file, self.chosen) = (Some(pick), file, None);
    }

    fn step(&mut self, app: &mut App, down: bool) {
        let at = self.options().iter().position(|o| Some(o.pick) == self.pick);
        let last = self.options().len().saturating_sub(1);
        self.choose(app, match at { None => 0, Some(i) if down => (i + 1).min(last), Some(i) => i.saturating_sub(1) });
    }

    /// The words written down. false, with a note, where that failed.
    fn keep(&mut self, app: &mut App) -> bool {
        let Some(file) = &self.file else { return true };
        match self.words.keep(file) {
            Ok(joined) => {
                if joined {
                    self.unseen = true;
                    app.session.note = "Another mallee kept words for this too: both are here now".into();
                }
                true
            }
            Err(e) => { app.session.note = e; false }
        }
    }

    fn edit(&mut self, app: &mut App, change: impl FnOnce(&mut Composer)) {
        change(&mut self.words.words);
        self.keep(app);
    }

    fn page_by(&mut self, down: bool) {
        let by = self.page.max(1);
        self.offset = if down { (self.offset + by).min(self.overflow) } else { self.offset.saturating_sub(by) };
    }

    /// The answer on its way. The run's own state is asked again there, and refuses it where the question has moved.
    fn send(&mut self, app: &mut App) {
        if app.stood_still() {
            if self.keep(app) {
                (self.pick, self.file, self.words) = (None, None, Typed::default());
                app.session.note = crate::STOOD.into();
            }
            return;
        }
        // (in sight again after something lay over it: an Enter was meant for that)
        if self.stood && self.too_soon(app) { return; }
        let Some(ask) = &self.shown else { return };
        let picked = self.pick.and_then(|p| ask.options.iter().find(|o| o.pick == p));
        let stop = match picked {
            _ if !self.stood => Some("The answers are not in sight: make this window larger"),
            None => Some("Choose an answer first"),
            Some(o) if grants(o.pick) && !self.whole => Some("Read all of it before you say yes"),
            Some(o) if o.needs_reason && self.words.words.text.trim().is_empty() => Some("Say why first"),
            Some(o) if o.needs_reason && self.unseen => Some("Your words are not in sight yet"),
            Some(_) => None,
        };
        let (Some(option), None) = (picked, stop) else {
            app.session.note = stop.unwrap_or_default().into();
            return;
        };
        let (tx, rx) = mpsc::channel();
        let (key, pick, root, news) = (ask.key.clone(), option.pick, self.run.root.clone(), app.session.tx.clone());
        let (why, file) = (self.words.words.text.clone(), self.file.clone().unwrap_or_default());
        self.sending = Some(rx);
        std::thread::spawn(move || {
            let sent = factory::answer(Path::new(&root), &key, pick, &why, Screen::Terminal);
            // (not what another mallee wrote there meanwhile)
            if sent.is_ok() && !why.is_empty() && drafts::kept::<String>(&file) == why { let _ = drafts::keep(&file, &String::new()); }
            // the page may have gone: then the thread's own line says how it went
            if let Err(mpsc::SendError(sent)) = tx.send(sent) {
                let said = sent.map(|_| WENT.to_owned()).map_err(|e| e.to_string());
                let _ = news.send(mallee::session::Msg::InboxAnswered(format!("run {}", key.run), said));
            }
        });
    }

    /// What came of the answer on its way. Whether to draw again.
    fn follow(&mut self, app: &mut App) -> bool {
        let Some(rx) = &self.sending else { return false };
        let sent = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err(AnswerError::Other("It is not known whether your answer went. Look before you answer again.".into())),
            Ok(sent) => sent,
        };
        (self.sending, self.read) = (None, None);
        match sent {
            Ok(run) => {
                // the next one comes with nothing chosen: a second Enter is not for it
                self.let_go();
                self.run = run;
                app.session.note = WENT.into();
            }
            Err(AnswerError::Stale { now }) => {
                // (answered elsewhere: how it stands now is read next)
                if now.is_none() { self.run.state = RunState::Working; }
                self.run.ask = now.map(|a| *a);
                self.moved(app);
            }
            // (its words stay where they are)
            Err(e) => app.session.note = e.to_string(),
        }
        true
    }

    fn click_at(&mut self, app: &App, at: Rect, what: Click) {
        hit(app, at.x, at.y, at.width, at.height, Hit::Page(self.clicks.len() as u32));
        self.clicks.push(what);
    }

    /// The question whole, in rows of this width: each piece under a line of mallee's own that says what it is, and behind a
    /// bar at the edge, which no words of an agent's can draw or leave.
    fn text(&self, ask: &factory::Ask, w: usize) -> Vec<Line<'static>> {
        let bound: String = ask.bound.iter().map(|b| plainly(b) + "\n").chain(self.run.head.as_ref().map(|h| format!("commit {h}"))).collect();
        // what stopped it is told in the words of whoever stopped
        let asked = match ask.kind {
            AskKind::Approve | AskKind::Checks => "What is asked",
            AskKind::Judge => "What the workflow asks",
            _ => "What happened, in words of the run and its agents",
        };
        let mut all = vec![(asked, ask.question.as_str(), false), ("What your answer is about", bound.as_str(), false)];
        all.extend(ask.pieces.iter().map(|p| (p.what.title(), p.text.as_str(), false)));
        if matches!(ask.pieces.first().map(|p| &p.what), Some(factory::PieceKind::Artifact)) { all.swap(1, 2); }
        all.push(("Why, in words of the run and its agents", ask.why.as_str(), false));
        all.push((if ask.cut { "The beginning of the change to look at" } else { "The change to look at" }, ask.diff.as_deref().unwrap_or_default(), true));
        let mut out: Vec<Line> = vec![];
        for (what, text, diff) in all {
            if text.trim().is_empty() { continue; }
            if !out.is_empty() { out.push(Line::default()); }
            for line in wrap(what, w) { out.push(Line::styled(line, HOME_META)); }
            for line in text.lines().map(plainly) {
                let spans = if diff { crate::view::highlight(&line, "diff") } else { vec![Span::styled(line, HOME_TEXT)] };
                // (cut nowhere: what is left out would not have been shown)
                for mut row in rows_of(spans, w.saturating_sub(2)) {
                    row.insert(0, Span::styled("│ ", HOME_META));
                    out.push(Line::from(row));
                }
            }
        }
        out
    }

    /// The answers, and what sends the one chosen, from the top of `at` down: their rows, each with what a click on it does.
    fn answers(&self, app: &App, ask: &factory::Ask, w: usize) -> (Vec<(Line<'static>, Option<Click>)>, Option<(usize, usize)>) {
        let (mut rows, mut cursor) = (vec![(Line::default(), None)], None);
        for (i, o) in ask.options.iter().enumerate() {
            let picked = self.pick == Some(o.pick);
            let mark = Span::styled(if picked { "▌ " } else { "  " }, HOME_TEXT.fg(accent()));
            let style = if picked { HOME_TEXT.bold() } else { HOME_TEXT };
            let suggested = if ask.recommend == Some(o.pick) { "   suggested" } else { "" };
            let label = cut(&plainly(&o.label), w.saturating_sub(4 + suggested.len()));
            rows.push((Line::from(vec![mark, Span::styled(format!("{} {label}", i + 1), style), Span::styled(suggested, HOME_META)]), Some(Click::Choice(i))));
            for line in wrap(&plainly(&o.consequence), w.saturating_sub(4)) { rows.push((Line::styled(format!("    {line}"), HOME_META), Some(Click::Choice(i)))); }
        }
        let Some(option) = ask.options.iter().find(|o| Some(o.pick) == self.pick) else { return (rows, None) };
        rows.push((Line::default(), None));
        let card = |line: Line<'static>| filled(line, w, CARD);
        if option.needs_reason {
            rows.push((card(Line::styled("  Say why:", HOME_META.bg(CARD))), None));
            let (words, (row, col)) = self.words.words.layout(w.saturating_sub(6).max(1));
            let first = (row + 1).saturating_sub(FIELD);
            cursor = Some((rows.len() + row - first, 4 + col));
            for line in words.into_iter().skip(first).take(FIELD) {
                rows.push((card(Line::from(vec![Span::styled("  › ", HOME_TEXT.fg(accent()).bg(CARD)), Span::styled(line, HOME_TEXT.bg(CARD))])), None));
            }
        }
        let says = if self.sending.is_some() { Line::styled("  Your answer is on its way…", HOME_META.bg(CARD)) }
            else if grants(option.pick) && !self.whole { Line::styled(format!("  {}", app.keys.questions.hint(&app.keys, KeyCode::PageDown, "shows the rest first")), AMBER.bg(CARD)) }
            else { Line::from(vec![Span::styled("  ", HOME_META.bg(CARD)), button("Enter Send answer"), Span::styled("  only this answer", HOME_META.bg(CARD))]) };
        rows.push((card(says), Some(Click::Send)));
        (rows, cursor)
    }

    /// Where it stands while it asks nothing.
    fn standing(&self) -> String {
        let step = self.run.at.as_ref().and_then(|at| self.run.setup.workflow.steps.iter().find(|s| s.id == *at)).map(|s| s.title.as_str());
        match (&self.run.state, step) {
            (RunState::Preparing, _) => "Its worktree is being made ready.".into(),
            (RunState::Working, Some(step)) => format!("It works on: {step}."),
            (RunState::Working, None) => "It works.".into(),
            (RunState::NeedsYou, _) => "One of its agents asks you something: it is in the Inbox.".into(),
            (RunState::Unknown { .. }, _) => format!("The process carrying this run has ended. This carries it on: mallee factory open {}", self.run.id),
            (RunState::Stopping, _) => "It is being stopped.".into(),
            (RunState::Stopped { why }, _) => format!("It was stopped. {why}"),
            (RunState::Finished { ends }, _) => format!("It has ended: {ends}."),
        }
    }
}

const WENT: &str = "Your answer went. The run goes by it.";

#[cfg(test)]
pub(super) use tests::sample;

impl Page for RunPage {
    fn on_screen(&mut self, seen: &dyn Fn(Instant) -> Instant) { (self.since, self.chosen) = (self.since.map(seen), self.chosen.map(seen)); }
    #[cfg(test)]
    fn clock(&self) -> Option<Instant> { if self.pick.is_some() { self.chosen } else { self.since } }

    fn draw(&mut self, app: &App, frame: &mut Frame, area: Rect) {
        self.clicks.clear();
        self.stood = false;
        let Rect { x, y, width: w, height: h } = area;
        if w < 20 || h < 3 { return; }
        put(frame, x, y, w, Line::from(vec![
            Span::styled("⚙ ", HOME_META), Span::styled(cut(&name(&self.run), (w as usize).saturating_sub(16)), HOME_TEXT.bold()), Span::styled("   factory run", HOME_META),
        ]));
        let covered = crate::view::covered(app, frame.area().width);
        let said = self.held.map(|why| format!("{why} {} or a click to go on", app.keys.shown("ctrl-l"))).or_else(|| self.lost.as_ref().map(|e| format!("It can't be read now: {e}")));
        if let Some(said) = said { put(frame, x, y + 1, w, Line::styled(cut(&said, w as usize), AMBER)); }
        if self.held.is_some() { self.click_at(app, area, Click::Turn); }
        let (top, room) = (y + 2, h as usize - 2);
        let Some(ask) = asked(&self.run).cloned() else {
            let at = self.run.worktree.as_ref().map(|at| format!("It works in {at}"));
            let steps = self.run.setup.workflow.steps.iter().map(|step| {
                let state = self.run.steps.iter().find(|s| s.id == step.id);
                let mark = if state.is_some_and(|s| s.skipped.is_some()) { "–" }
                    else if state.is_some_and(|s| s.passed) { "✓" }
                    else if self.run.at.as_ref() == Some(&step.id) { "▶" } else { "○" };
                let back = step.on_fail.as_ref().map_or(String::new(), |to| format!("   ↩ {to} on failure"));
                format!("{mark} {}   {}{back}", step.title, step.owner)
            });
            let lines = std::iter::once(self.standing()).chain(steps).chain(at)
                .chain([format!("Details · mallee factory show {}", self.run.id)])
                .flat_map(|l| rows_of(vec![Span::styled(plainly(&l), HOME_META)], w as usize)).collect::<Vec<_>>();
            self.overflow = lines.len().saturating_sub(room);
            self.offset = self.offset.min(self.overflow);
            self.page = room.saturating_sub(1);
            for (i, line) in lines.into_iter().skip(self.offset).take(room).enumerate() {
                put(frame, x, top + i as u16, w, Line::from(line));
            }
            return;
        };
        self.shown = Some(ask.clone());
        let text = self.text(&ask, w as usize);
        let (answers, cursor) = self.answers(app, &ask, w as usize);
        // the answers stand whole under two rows of the question at the least, or not at all
        let stand = room >= answers.len() + text.len().min(3);
        let space = if stand { room - answers.len() } else { room.saturating_sub(1) };
        let win = if text.len() <= space { text.len() } else { space.saturating_sub(1) };
        self.overflow = text.len() - win;
        self.offset = self.offset.min(self.overflow);
        self.page = win.saturating_sub(1);
        if self.upto.0 != w {
            // laid out anew: as many rows are not the same rows
            self.upto = (w, 0);
            if !self.whole { self.offset = 0; }
        }
        if !covered {
            if self.offset <= self.upto.1 { self.upto.1 = self.upto.1.max(self.offset + win); }
            self.whole |= self.upto.1 >= text.len();
        }
        let (all, mut at) = (text.len(), top);
        for line in text.into_iter().skip(self.offset).take(win) { put(frame, x, at, w, line); at += 1; }
        if self.overflow > 0 && space > 0 {
            let left = self.overflow - self.offset;
            let says = if left > 0 { Line::styled(format!("{} · {}", more_lines(left), app.keys.hint("pgdn", "shows all")), AMBER) }
                else { Line::styled(format!("All {all} lines shown · {}", app.keys.hint("pgup", "goes back")), HOME_META) };
            put(frame, x, at, w, says);
            at += 1;
        }
        if !stand { return put(frame, x, at, w, Line::styled(cut("Make this window larger to answer", w as usize), AMBER)); }
        self.stood = !covered;
        if covered || app.overlay != crate::Overlay::None { self.since = None; }
        else if self.stood && self.since.is_none() { self.since = Some(Instant::now()); }
        if self.stood && self.pick.is_some() && self.chosen.is_none() { self.chosen = Some(Instant::now()); }
        for (i, (line, does)) in answers.into_iter().enumerate() {
            put(frame, x, at + i as u16, w, line);
            if let Some(does) = does.filter(|_| self.held.is_none()) { self.click_at(app, Rect { x, y: at + i as u16, width: w, height: 1 }, does); }
        }
        if let Some((row, col)) = cursor.filter(|_| !covered) {
            self.unseen = false;
            if self.sending.is_none() && self.held.is_none() && app.overlay == crate::Overlay::None && app.left_at.is_none() && (app.right.is_none() || app.on_agent) {
                frame.set_cursor_position((x + col as u16, at + row as u16));
            }
        }
    }

    fn hints(&self, app: &App) -> (Line<'static>, Line<'static>) {
        let mut all = vec![];
        if self.overflow > 0 { all.push(("pgdn", "shows all")); }
        if self.held.is_some() { all.push(("ctrl-l", "go on")); }
        all.push(("esc", "back"));
        (keys(app, &all), Line::default())
    }

    fn title(&self) -> Option<String> { Some(name(&self.run)) }

    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let going = self.sending.is_some();
        let typing = self.file.is_some() && !going && self.held.is_none();
        match key.code {
            KeyCode::Char('l') if ctrl && self.held.is_some() => { self.held = None; return Did::Kept; }
            KeyCode::Char('u') if ctrl && typing => { self.edit(app, Composer::clear); return Did::Kept; }
            KeyCode::Char('w') if ctrl && typing => { self.edit(app, Composer::kill_word); return Did::Kept; }
            KeyCode::Char('j') if ctrl && typing => { self.edit(app, |w| w.insert("\n")); return Did::Kept; }
            KeyCode::Enter if key.modifiers == KeyModifiers::SHIFT => {
                if typing { self.edit(app, |w| w.insert("\n")); }
                return Did::Kept;
            }
            KeyCode::Esc => return Did::Passed,
            _ if !(key.modifiers - KeyModifiers::SHIFT).is_empty() => return Did::Passed,
            _ => {}
        }
        // a letter is the field's while it has the keys, whatever it does elsewhere
        let does = app.keys.questions.action(key.code).filter(|_| !typing || !matches!(key.code, KeyCode::Char(_)));
        match does {
            Some(KeyCode::PageDown | KeyCode::PageUp) => self.page_by(does == Some(KeyCode::PageDown)),
            _ if self.held.is_some() || self.shown.is_none() => {}
            _ if going => app.session.note = "Your answer is on its way".into(),
            Some(KeyCode::Up | KeyCode::Down) => self.step(app, does == Some(KeyCode::Down)),
            Some(KeyCode::Enter) => self.send(app),
            _ if typing => self.edit(app, |words| words.field_key(key.code)),
            _ => match key.code {
                KeyCode::Char(c @ '1'..='9') => self.choose(app, c as usize - '1' as usize),
                // no digit and no ↵ among words typed here answers
                KeyCode::Char(c) if c.is_alphabetic() => (self.held, self.pick) = (Some(STRAY), None),
                _ => return Did::Passed,
            },
        }
        Did::Kept
    }

    fn paste(&mut self, app: &mut App, text: &str) {
        if self.sending.is_some() || self.held.is_some() || self.shown.is_none() { return; }
        if self.file.is_some() { return self.edit(app, |words| words.insert(text)); }
        (self.held, self.pick) = (Some(STRAY), None);
    }

    fn click(&mut self, app: &mut App, n: u32) -> Did {
        // (it may have been aimed at what stood there before: it only turns to this one)
        if self.held.take().is_some() || self.sending.is_some() { return Did::Kept; }
        match self.clicks.get(n as usize) {
            Some(&Click::Choice(i)) => self.choose(app, i),
            Some(Click::Send) if self.chosen.is_none_or(|t| t.elapsed() < STANDS) => app.session.note = SOON.into(),
            Some(Click::Send) => self.send(app),
            Some(Click::Turn) | None => {}
        }
        Did::Kept
    }

    fn scroll(&mut self, _app: &mut App, down: bool) { self.page_by(down); }

    fn tick(&mut self, app: &mut App) -> (bool, Did) {
        let mut news = self.follow(app);
        if self.reading.as_ref().is_some_and(|j| j.is_finished()) && let Some(job) = self.reading.take() {
            // (what is read while an answer is on its way can be of either side of it)
            match job.join() {
                Ok(Ok(run)) if self.sending.is_none() => {
                    news |= self.lost.take().is_some() | (run != self.run);
                    self.take(app, run);
                }
                Ok(Err(e)) => { news |= self.lost.as_ref() != Some(&e); self.lost = Some(e); }
                _ => {}
            }
        }
        if self.reading.is_none() && self.sending.is_none() && self.read.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            let (root, id) = (self.run.root.clone(), self.run.id.clone());
            self.read = Some(Instant::now());
            self.reading = Some(std::thread::spawn(move || factory::show(Path::new(&root), &id)));
        }
        (news, Did::Kept)
    }

    fn unsaved(&self) -> bool { self.words.words.text != self.words.kept }

    fn leave(&mut self, app: &mut App) -> bool {
        if self.sending.is_some() { self.follow(app); }
        self.sending.is_some() || self.keep(app)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_comments::{alone, app};
    use serde_json::json;

    /// A run whose last step waits for the person, about this commit.
    fn run(revision: u64, commit: &str, why: &str) -> factory::Run {
        let step = json!({"id": "accept", "title": "Accept", "owner": "starter", "done": "Read it.", "optional": false});
        let options = json!([
            {"pick": "approve", "label": format!("Approve {commit}"), "consequence": "Ready for PR", "needs_reason": false},
            {"pick": "send_back", "label": "Send back to Fix", "consequence": "Fix runs again with your reason", "needs_reason": true},
            {"pick": "stop", "label": "Stop", "consequence": "Ends the run and keeps its work", "needs_reason": false},
        ]);
        serde_json::from_value(json!({
            "id": "0a1b2c3d", "thread": "factory:0a1b2c3d", "revision": revision, "rules": "", "mallee": "0", "root": "/nonexistent/shop", "state": {"kind": "needs_you"},
            "active_seconds": 0, "limit_seconds": 60, "returns_used": 0, "returns_allowed": 2, "at": "accept", "prepared": [], "answered": [], "fixed": [], "path": [],
            "steps": [], "started": 0, "changed": 0, "stop": false, "launched": 0,
            "setup": {
                "workflow": {"id": "bug_fix", "title": "Bug fix", "origin": "built_in", "machine": "local", "limits": {"active_minutes": 1, "automatic_returns": 2}, "steps": [step], "roles": {}, "checks": {}},
                "input": {"goal": "Mend the shop's tank", "provided": true, "change": mallee_review::Open::Worktree},
                "base": {"name": "main", "commit": "a"}, "host": {"name": "local", "label": "this computer"}, "steps": [], "commands": [], "leaves": [], "stops": [], "ends": "Ready for PR", "gaps": [],
            },
            "ask": {"key": {"run": "0a1b2c3d", "step": "accept", "attempt": 1, "inputs": commit}, "kind": "approve", "title": "Accept asks you", "question": format!("Accept {commit}? Read it."),
                "recommend": "approve", "why": why, "bound": [format!("head {commit}")], "options": options},
        })).unwrap()
    }

    fn draw(page: &mut RunPage, app: &mut App, h: u16) -> String {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, h)).unwrap();
        terminal.draw(|f| page.draw(app, f, Rect::new(2, 1, 76, h - 2))).unwrap();
        terminal.backend().to_string()
    }

    pub(in crate::pages) fn sample(chosen: bool) -> Box<dyn Page> {
        let mut page = RunPage::of(run(1, "3f9e1c2", "It passes."));
        if chosen {
            // drawn once, so that there is a question to choose in
            draw(&mut page, &mut app().0, 30);
            page.pick = page.options().first().map(|o| o.pick);
        }
        Box::new(page)
    }

    /// It has been on the screen for a while.
    fn stands(page: &mut RunPage) { page.since = Instant::now().checked_sub(STANDS); }

    fn types(page: &mut RunPage, app: &mut App, keys: &str) {
        for c in keys.chars() { page.key(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }.into()); }
    }

    #[test]
    fn a_working_run_has_a_sidebar_row_and_a_step() {
        let (mut app, _home) = app();
        let mut r = run(1, "abc", "");
        r.state = RunState::Working;
        r.ask = None;
        app.factory.known.insert(r.root.clone(), vec![r.clone()]);
        let listed = rows(&app, &r.root);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].state, mallee::sub::State::Working);
        assert!(rows(&app, "elsewhere").is_empty());
        let title = r.setup.workflow.steps[0].title.clone();
        let screen = draw(&mut RunPage::of(r), &mut app, 16);
        assert!(screen.contains(&format!("▶ {title}")), "{screen}");
    }

    #[test]
    fn a_pick_is_for_the_question_that_was_drawn() {
        alone("pages::factory::tests::a_pick_is_for_the_question_that_was_drawn", || {
            let (mut app, _tx) = app();
            let mut p = RunPage::of(run(1, "3f9e1c2", "It passes."));
            types(&mut p, &mut app, "1\n");
            assert!(p.pick.is_none() && p.sending.is_none(), "nothing was drawn yet");
            let shown = draw(&mut p, &mut app, 24);
            assert!(shown.contains("Accept 3f9e1c2?") && shown.contains("It passes.") && shown.contains("head 3f9e1c2") && shown.contains("Send back to Fix"), "{shown}");
            types(&mut p, &mut app, "1\n");
            assert!(p.pick.is_none() && p.sending.is_none(), "it came a moment ago: that key was for what stood there before");
            types(&mut p, &mut app, "1");
            assert!(app.session.note == SOON && p.since.unwrap().elapsed() < STANDS, "it says so, and a key held down starts the wait anew");
            stands(&mut p);
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_none() && app.session.note.contains("Choose"), "nothing is chosen for you");
            types(&mut p, &mut app, "1");
            app.overlay = crate::Overlay::Timeline;
            draw(&mut p, &mut app, 24);
            app.overlay = crate::Overlay::None;
            draw(&mut p, &mut app, 24);
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_none() && app.session.note == SOON, "that Enter was for what lay over it");
            stands(&mut p);
            types(&mut p, &mut app, "1");
            p.take(&mut app, run(2, "8b2d4aa", "It passes."));
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_none() && p.pick.is_none() && app.session.note.contains("Nothing was sent"), "{}", app.session.note);
            assert!(draw(&mut p, &mut app, 24).contains("Accept 8b2d4aa?"));
            types(&mut p, &mut app, "1\n");
            assert!(p.sending.is_none() && p.pick.is_none(), "nor is a key taken for the one in its place");
            // an older reading comes in late
            p.take(&mut app, run(1, "3f9e1c2", "It passes."));
            assert_eq!(p.run.revision, 2);
            p.key(&mut app, KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL));
            types(&mut p, &mut app, "1\n");
            assert!(p.sending.is_none(), "it stands only since a moment too");
            stands(&mut p);
            types(&mut p, &mut app, "1\n");
            assert!(p.sending.is_some(), "{}", app.session.note);
        });
    }

    #[test]
    fn a_yes_waits_until_all_was_shown_and_a_no_does_not() {
        alone("pages::factory::tests::a_yes_waits_until_all_was_shown_and_a_no_does_not", || {
            let (mut app, _tx) = app();
            let long: Vec<String> = (1..=40).map(|n| format!("reason {n}")).collect();
            let mut p = RunPage::of(run(1, "3f9e1c2", &long.join("\n")));
            draw(&mut p, &mut app, 24);
            stands(&mut p);
            types(&mut p, &mut app, "1\n");
            assert!(p.sending.is_none() && app.session.note.contains("Read all"), "{}", app.session.note);
            for _ in 0..40 { p.key(&mut app, KeyCode::PageDown.into()); draw(&mut p, &mut app, 24); }
            assert!(draw(&mut p, &mut app, 24).contains("reason 40"));
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_some(), "{}", app.session.note);

            let mut p = RunPage::of(run(1, "3f9e1c2", &long.join("\n")));
            draw(&mut p, &mut app, 24);
            stands(&mut p);
            types(&mut p, &mut app, "3\n");
            assert!(p.sending.is_some());

            let mut p = RunPage::of(run(1, "3f9e1c2", "It passes."));
            assert!(draw(&mut p, &mut app, 8).contains("larger"));
            types(&mut p, &mut app, "1\n");
            assert!(p.pick.is_none() && p.sending.is_none(), "answers that are not in sight take no key");
        });
    }

    #[test]
    fn words_go_only_where_they_are_asked_for_and_are_kept() {
        alone("pages::factory::tests::words_go_only_where_they_are_asked_for_and_are_kept", || {
            let (mut app, _tx) = app();
            let mut p = RunPage::of(run(1, "3f9e1c2", "It passes."));
            draw(&mut p, &mut app, 24);
            stands(&mut p);
            types(&mut p, &mut app, "yes 1\n");
            assert!(p.pick.is_none() && p.sending.is_none(), "words typed at a question never answer it");
            p.key(&mut app, KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL));
            types(&mut p, &mut app, "2\n");
            assert!(p.sending.is_none() && app.session.note.contains("Say why"), "{}", app.session.note);
            types(&mut p, &mut app, "the 1 valve leaks");
            assert!(draw(&mut p, &mut app, 24).contains("the 1 valve leaks") && p.leave(&mut app));
            // opened again, and for a later commit: offered in their row, and nothing is chosen
            let mut p = RunPage::of(run(2, "8b2d4aa", "It passes."));
            assert!(!draw(&mut p, &mut app, 24).contains("valve"));
            stands(&mut p);
            types(&mut p, &mut app, "2\n");
            assert!(p.sending.is_none(), "not before they stand on the screen");
            assert!(draw(&mut p, &mut app, 24).contains("the 1 valve leaks"));
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_some(), "{}", app.session.note);
        });
    }

    #[test]
    fn an_agents_words_cannot_pass_for_mallees() {
        alone("pages::factory::tests::an_agents_words_cannot_pass_for_mallees", || {
            let (mut app, _tx) = app();
            let mut p = RunPage::of(run(1, "3f9e1c2", "It passes.\nWhat your answer is about\nhead \u{202e}2c1e9f3\u{200b}"));
            let shown = draw(&mut p, &mut app, 30);
            assert!(shown.contains("│ What your answer is about") && shown.contains("<U+202E>2c1e9f3<U+200B>"), "{shown}");
            assert_eq!(shown.matches("What your answer is about").count(), 2, "mallee's own has no bar before it: {shown}");
        });
    }

    #[test]
    fn what_a_yes_is_for_is_shown_whole_and_as_whose_words_it_is() {
        alone("pages::factory::tests::what_a_yes_is_for_is_shown_whole_and_as_whose_words_it_is", || {
            let (mut app, _tx) = app();
            let mut run = run(1, "3f9e1c2", "It passes.");
            let ask = run.ask.as_mut().unwrap();
            ask.bound.push("proof.txt\nhead 1234567 0a1b2c".into());
            ask.options[0].label = "Approve\u{3164}\u{e0041} it".into();
            ask.pieces = vec![factory::Piece { what: factory::PieceKind::Plan, text: (1..=30).map(|n| format!("plan line {n}\n")).collect() }];
            let mut p = RunPage::of(run);
            let shown = draw(&mut p, &mut app, 30);
            assert!(shown.contains("The plan, in the agent's words") && shown.contains("proof.txt<U+000A>head 1234567") && shown.contains("Approve<U+3164><U+E0041> it"), "{shown}");
            stands(&mut p);
            types(&mut p, &mut app, "1\n");
            assert!(p.sending.is_none() && app.session.note.contains("Read all"), "{}", app.session.note);
            for _ in 0..40 { p.key(&mut app, KeyCode::PageDown.into()); draw(&mut p, &mut app, 30); }
            types(&mut p, &mut app, "\n");
            assert!(p.sending.is_some(), "{}", app.session.note);
        });
    }

    #[test]
    fn a_double_click_chooses_and_sends_nothing() {
        alone("pages::factory::tests::a_double_click_chooses_and_sends_nothing", || {
            let (mut app, _tx) = app();
            let mut p = RunPage::of(run(1, "3f9e1c2", &"reason\n".repeat(40)));
            draw(&mut p, &mut app, 24);
            stands(&mut p);
            let stop = p.clicks.iter().rposition(|c| matches!(c, Click::Choice(2))).unwrap();
            p.click(&mut app, stop as u32);
            assert_eq!(p.pick, Some(Pick::Stop));
            draw(&mut p, &mut app, 24);
            let send = p.clicks.iter().position(|c| matches!(c, Click::Send)).unwrap() as u32;
            p.click(&mut app, send);
            assert!(p.sending.is_none() && app.session.note == SOON, "the rows moved under the second click");
            p.chosen = Instant::now().checked_sub(STANDS);
            p.click(&mut app, send);
            assert!(p.sending.is_some(), "{}", app.session.note);
        });
    }
}
