//! Run state and allowed actions come from the same backend as the browser.
use super::*;
use crate::compose::Composer;
use mallee::api::{
    ThreadKey,
    composer::{self, StartCard},
    graph::{Can, Graph, GraphAction, GraphOf, StepCommand, StepKind, StepView},
};
use mallee::factory::{Pick, Screen};
use std::collections::BTreeMap;

pub(super) struct Pages {
    graphs: BTreeMap<String, Result<Graph, String>>,
    stories: BTreeMap<(String, String), Result<Vec<Item>, String>>,
    inline: Option<String>,
}
impl Pages {
    fn get(&self, id: &str) -> Option<&Graph> {
        self.graphs.get(id)?.as_ref().ok()
    }
    pub(super) fn active(&self) -> bool {
        self.graphs.values().any(|r| r.as_ref().is_ok_and(|g| g.state == State::Working))
    }
    pub(super) fn title(&self, id: &str) -> Option<String> {
        let g = self.get(id)?;
        Some(format!("▦ {} {}", g.title, mark(Some(g.state))))
    }
}
pub(super) fn read(backend: &mut Backend, panes: &Panes, conversations: &[(ThreadKey, Vec<Item>)]) -> Pages {
    let mut ids = vec![];
    let mut stories = BTreeMap::new();
    if panes.right_open {
        for pane in &panes.right.panes {
            if let Some(Tab::Run { run }) = pane.tabs.get(pane.current as usize) {
                ids.push(run.clone())
            }
        }
    }
    let inline =
        conversations.iter().find(|(t, _)| current(&panes.left) == Some(&Tab::Thread(t.clone()))).and_then(|(_, items)| {
            items.iter().rev().find_map(|item| match &item.body {
                Body::Run { run, .. } => Some(run.clone()),
                _ => None,
            })
        });
    ids.extend(inline.iter().cloned());
    for pane in &panes.left.panes {
        if let Some(Tab::Step { run, .. }) = pane.tabs.get(pane.current as usize) {
            ids.push(run.clone())
        }
    }
    ids.sort();
    ids.dedup();
    let graphs: BTreeMap<_, _> = ids
        .into_iter()
        .map(|id| {
            let result = backend.graph(GraphOf::Run(id.clone()));
            (id, result)
        })
        .collect();
    for p in &panes.left.panes {
        if let Some(Tab::Step { run, step, .. }) = p.tabs.get(p.current as usize)
            && let Some(Ok(g)) = graphs.get(run)
            && let Some(a) = g.rows.iter().flatten().find(|s| &s.id == step).and_then(|s| s.attempts.last())
        {
            let of = Of::Step { run: run.clone(), step: step.clone(), attempt: a.number };
            stories.insert((run.clone(), step.clone()), backend.story(&of, None, 60).map(|r| r.0));
        }
    }
    Pages { graphs, stories, inline }
}

pub(super) struct Preview {
    source: ThreadKey,
    text: String,
    card: StartCard,
    graph: Graph,
    request: String,
    expanded: bool,
}
pub(super) enum Work {
    Preview(ThreadKey, String),
    Start(GraphOf, String, String, ThreadKey),
    Control(String, String, GraphAction),
    Answer { run: String, key: String, seen: String, pick: Pick, reason: String },
}
pub(super) enum ResultOf {
    Preview(Box<Preview>),
    Other(ThreadKey, String),
    Started(String),
    Updated,
}
impl Work {
    pub(super) fn execute(self, backend: &mut Backend) -> Result<ResultOf, String> {
        match self {
            Self::Preview(source, text) => {
                let Some(card) = composer::before(&source.cwd, &text)? else { return Ok(ResultOf::Other(source, text)) };
                let graph = backend.graph(card.of())?;
                let request = format!("tui-{:x}", getrandom::u64().map_err(|e| e.to_string())?);
                return Ok(ResultOf::Preview(Box::new(Preview { source, text, graph, card, request, expanded: false })));
            }
            Self::Start(of, revision, request, source) => {
                let graph = backend.graph_start(of, revision, request, Some(source))?;
                return Ok(ResultOf::Started(graph.id));
            }
            Self::Control(id, revision, action) => {
                backend.graph_control(id, revision, action)?;
            }
            Self::Answer { run, key, seen, pick, reason } => {
                backend.graph_answer(run, key, seen, pick, reason, Screen::Terminal)?;
            }
        }
        Ok(ResultOf::Updated)
    }
}
#[derive(Clone)]
pub(super) enum Hit {
    Card(KeyCode),
    Step(String, String),
    Key(String, String, KeyCode),
}
#[derive(Default)]
pub(super) struct Local {
    waiting: Option<mpsc::Receiver<Result<ResultOf, String>>>,
    preview: Option<Box<Preview>>,
    fallback: bool,
    inline: Option<String>,
    selection: Option<(String, String)>,
    answer: Option<(String, usize)>,
    message: Option<(String, String, u32)>,
    field: Composer,
    confirm: Option<(String, String)>,
    error: String,
}
fn selected<'a>(g: &'a Graph, local: &Local) -> Option<&'a StepView> {
    let all = || g.rows.iter().flatten();
    local
        .selection
        .as_ref()
        .filter(|(id, _)| *id == g.id)
        .and_then(|(_, step)| all().find(|s| s.id == *step))
        .or_else(|| all().find(|s| s.state == State::Asks))
        .or_else(|| all().find(|s| matches!(s.state, State::Working | State::Stopped)))
        .or_else(|| all().last())
}
fn focused<'a>(d: &'a Snapshot, right: bool, local: &Local) -> Option<(&'a Graph, Option<&'a str>)> {
    match current(if right { &d.panes.right } else { &d.panes.left })? {
        Tab::Run { run } if d.panes.right_open => Some((d.runs.get(run)?, None)),
        Tab::Step { run, step, .. } => Some((d.runs.get(run)?, Some(step))),
        Tab::Thread(_) if local.inline.is_some() && local.inline == d.runs.inline => {
            let graph = d.runs.get(local.inline.as_deref()?)?;
            graph.waits.as_ref()?;
            Some((graph, None))
        }
        _ => None,
    }
}
impl App {
    fn send_run(&mut self, work: Work) {
        if self.frame.runs.waiting.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.frame.runs.waiting = Some(rx);
        self.frame.runs.error.clear();
        self.request_frame(Request::Run(Box::new(work), tx));
    }
    pub(crate) fn preview_run(&mut self) -> bool {
        if !self.uses_frame() || std::mem::take(&mut self.frame.runs.fallback) {
            return false;
        }
        let Some(Tab::Thread(t)) = self.frame.data.as_ref().and_then(|d| current(&d.panes.left)) else { return false };
        if self.frame.observed_thread.as_ref() != Some(t) {
            return false;
        }
        self.menu_shut = true;
        self.send_run(Work::Preview(t.clone(), self.input.text.clone()));
        true
    }
    pub(super) fn run_tick(&mut self) {
        let Some(rx) = self.frame.runs.waiting.as_ref() else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("The connection closed. Check the run before trying again.".into()),
        };
        self.session.dirty = true;
        self.frame.runs.waiting = None;
        let same = |t: &ThreadKey, text: &str| self.frame.observed_thread.as_ref() == Some(t) && self.input.text == text;
        match result {
            Err(e) => {
                self.session.note = e.clone();
                self.frame.runs.error = e
            }
            Ok(ResultOf::Other(t, text)) => {
                if same(&t, &text) {
                    self.frame.runs.fallback = true;
                    self.submit();
                    self.frame.runs.fallback = false;
                }
            }
            Ok(ResultOf::Preview(p)) => {
                if same(&p.source, &p.text) {
                    self.frame.runs.preview = Some(p)
                }
            }
            Ok(ResultOf::Started(id)) => {
                if let Some(p) = self.frame.runs.preview.take()
                    && same(&p.source, &p.text)
                {
                    self.input.clear();
                    if let Err(e) = self.save_draft() {
                        self.session.note = e.to_string()
                    }
                }
                self.frame_choose(Target::Open(super::Tab::Run { run: id }));
            }
            Ok(ResultOf::Updated) => {
                let l = &mut self.frame.runs;
                l.confirm = None;
                if l.answer.take().is_some() {
                    l.selection = None;
                    l.inline = None;
                }
                l.message = None;
                l.field.clear();
            }
        }
    }
    pub(super) fn run_click(&mut self, hit: Hit) {
        match hit {
            Hit::Card(code) => {
                self.run_key(code.into());
            }
            Hit::Step(run, step) => {
                self.frame.right = true;
                self.frame.runs.selection = Some((run, step));
            }
            Hit::Key(run, rev, code) => {
                if self
                    .frame
                    .data
                    .as_ref()
                    .and_then(|d| focused(d, self.frame.right, &self.frame.runs))
                    .is_some_and(|(g, _)| g.id == run && g.revision == rev)
                {
                    self.run_key(code.into());
                }
            }
        }
    }
    pub(crate) fn run_paste(&mut self, text: &str) -> bool {
        if !self.uses_frame() {
            return false;
        }
        let Some((g, _)) = self.frame.data.as_ref().and_then(|d| focused(d, self.frame.right, &self.frame.runs)) else {
            return self.frame.runs.preview.is_some();
        };
        let l = &mut self.frame.runs;
        if l.waiting.is_none() && (l.message.is_some() || choice(g, l).is_some_and(|c| c.needs_words)) {
            l.field.insert(text)
        }
        true
    }
    pub(super) fn run_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if self.keys.starts_workspace(key) || self.keys.starts_panes(key) {
            return false;
        }
        let l = &mut self.frame.runs;
        if l.waiting.is_some() {
            return true;
        }
        if let Some(p) = &mut l.preview {
            match key.code {
                Esc => {
                    l.preview = None;
                    l.error.clear()
                }
                Char('s') | Tab => p.expanded = !p.expanded,
                Enter if p.graph.gaps.is_empty() => {
                    let work = Work::Start(p.card.of(), p.graph.revision.clone(), p.request.clone(), p.source.clone());
                    self.send_run(work)
                }
                _ => {}
            }
            return true;
        }
        let Some(data) = self.frame.data.as_ref() else { return false };
        let Some((g, agent)) = focused(data, self.frame.right, l) else {
            if !self.frame.right
                && key.code == Up
                && self.input.text.is_empty()
                && let Some(id) = &data.runs.inline
            {
                if data.runs.get(id).is_some_and(|g| g.waits.is_some()) {
                    l.inline = Some(id.clone());
                } else {
                    self.frame_choose(Target::Open(super::Tab::Run { run: id.clone() }));
                }
                return true;
            }
            return false;
        };
        let Some(s) = agent.and_then(|id| g.rows.iter().flatten().find(|s| s.id == id)).or_else(|| selected(g, l)) else {
            return false;
        };
        let run = g.id.clone();
        let revision = g.revision.clone();
        let attempt = s.attempts.last().map_or(0, |a| a.number);
        let step =
            |command| Work::Control(run.clone(), revision.clone(), GraphAction::Step { step: s.id.clone(), attempt, command });
        if let Some((id, rev)) = &l.confirm {
            if id != &run || rev != &revision || key.code == Esc {
                l.confirm = None
            } else if key.code == Enter {
                self.send_run(Work::Control(run, revision, GraphAction::StopRun))
            }
            return true;
        }
        if let Some((id, name, n)) = &l.message {
            if key.code == Esc {
                l.message = None;
                l.field.clear();
                l.error.clear()
            } else if key.code == Enter && !l.field.text.trim().is_empty() {
                if id != &run || name != &s.id {
                    l.error = "Open the original step or press Esc to cancel.".into()
                } else if *n != attempt {
                    l.error = "That try is over. Send it to the new one? Enter Send  Esc Cancel".into();
                    l.message = Some((run, s.id.clone(), attempt));
                } else {
                    let work = step(StepCommand::Message { text: l.field.text.clone() });
                    self.send_run(work)
                }
            } else {
                l.field.field_key(key.code)
            }
            return true;
        }
        if let Some(c) = choice(g, l)
            && let Some(q) = &g.waits
        {
            if key.code == Esc {
                l.answer = None;
                l.field.clear();
                l.error.clear();
                return true;
            }
            if key.code == Enter {
                if c.needs_words && l.field.text.trim().is_empty() {
                    l.error.clear();
                    return true;
                }
                let Ok(pick) = c.id.parse() else {
                    l.error = "Unknown answer.".into();
                    return true;
                };
                let work = Work::Answer { run, key: q.key.clone(), seen: q.seen.clone(), pick, reason: l.field.text.clone() };
                self.send_run(work);
                return true;
            }
            if c.needs_words {
                l.field.field_key(key.code);
                l.error.clear();
                return true;
            }
        }
        l.error.clear();
        match key.code {
            Char(n @ '1'..='9') if g.waits.is_some() => {
                let i = n as usize - '1' as usize;
                if let Some(q) = &g.waits
                    && i < q.choices.len()
                {
                    l.answer = Some((q.key.clone(), i));
                    l.field.clear();
                    l.selection = Some((run, q.step.clone()))
                }
            }
            Esc if !self.frame.right && l.inline.is_some() => l.inline = None,
            Enter if !self.frame.right && l.inline.is_some() => {
                l.inline = None;
                self.frame_choose(Target::Open(super::Tab::Run { run }));
            }
            Char('S') if g.ends.is_none() => l.confirm = Some((run, revision)),
            Char('x') if s.can.contains(&Can::Stop) => self.send_run(step(StepCommand::Stop)),
            Char('c') if s.can.contains(&Can::GoOn) => self.send_run(step(StepCommand::GoOn)),
            Char('r') if s.can.contains(&Can::StartOver) => self.send_run(step(StepCommand::StartOver)),
            Char('m') if s.can.contains(&Can::Message) => {
                l.field.clear();
                l.message = Some((run, s.id.clone(), attempt))
            }
            Char('f') => l.selection = None,
            Char('e') => self.frame_choose(Target::Tool(Page::App(g.app.clone()))),
            Enter if agent.is_none() && s.kind == StepKind::Agent => {
                self.frame_choose(Target::Open(super::Tab::Step { run, step: s.id.clone(), kept: false }));
            }
            Esc | Enter if agent.is_some() => self.frame_choose(Target::Open(super::Tab::Run { run })),
            Esc => self.frame_choose(Target::Back),
            Up | Down | Left | Right if agent.is_none() => {
                if let Some(i) = g.rows.iter().position(|r| r.iter().any(|t| t.id == s.id)) {
                    let j = g.rows[i].iter().position(|t| t.id == s.id).unwrap_or(0);
                    let r = match key.code {
                        Up => i.saturating_sub(1),
                        Down => i + 1,
                        _ => i,
                    };
                    let c = match key.code {
                        Left => j.saturating_sub(1),
                        Right => j + 1,
                        _ => j,
                    };
                    if let Some(row) = g.rows.get(r)
                        && let Some(next) = row.get(c.min(row.len().saturating_sub(1)))
                    {
                        l.selection = Some((run, next.id.clone()));
                    }
                }
            }
            Tab | Char('q') => return false,
            _ => {}
        }
        true
    }
}
fn choice<'a>(g: &'a Graph, l: &Local) -> Option<&'a mallee::api::graph::Choice> {
    let (key, i) = l.answer.as_ref()?;
    let q = g.waits.as_ref()?;
    if key != &q.key {
        return None;
    }
    q.choices.get(*i)
}

fn face(s: &StepView) -> &str {
    match s.kind {
        StepKind::Question => "❯",
        StepKind::Command => "$",
        StepKind::Transform => "›",
        StepKind::Agent => match s.by.as_str() {
            "claude" => "✻",
            "codex" => "✿",
            "pi" => "π",
            _ => "●",
        },
    }
}
fn description(s: &StepView) -> String {
    let n = s.attempts.last().map_or(0, |a| a.number);
    let suffix = match n % 100 {
        11..=13 => "th",
        _ => match n % 10 {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        },
    };
    let tries = if n > 1 { format!("{n}{suffix} try · ") } else { String::new() };
    let what = match s.state {
        State::Asks => "Waiting on you",
        State::Stopped => "Stopped",
        _ => &s.line,
    };
    format!("{} · {tries}{what}", s.by)
}
fn key_hit(targets: &mut Vec<(Rect, Target)>, r: Rect, g: &Graph, key: KeyCode) {
    targets.push((r, Target::Run(Hit::Key(g.id.clone(), g.revision.clone(), key))));
}
fn footer(l: &Local, targets: &mut Vec<(Rect, Target)>, f: &mut Frame, r: Rect, g: &Graph, agent: bool) -> u16 {
    let x = r.x + 2;
    let w = r.width.saturating_sub(4);
    let mut y = r.bottom() - 1;
    let hint = if l.waiting.is_some() {
        "Working…"
    } else if !l.error.is_empty() {
        &l.error
    } else if l.confirm.is_some() {
        "Enter Stop run   Esc Keep running"
    } else if l.message.is_some() {
        "Enter Send   Esc Cancel"
    } else if choice(g, l).is_some() {
        "Enter Send answer   Esc Cancel"
    } else if agent {
        "m write   x stop   c continue   r start over   Esc graph"
    } else {
        "↑↓←→ step  Enter open  m write  x stop  c continue  r retry  S stop run  f follow  Esc back"
    };
    line(f, x, y, w, hint, view::HOME_META);
    if l.error.is_empty() && l.waiting.is_none() {
        for (label, key) in [
            ("Enter", KeyCode::Enter),
            ("Esc", KeyCode::Esc),
            ("m write", KeyCode::Char('m')),
            ("x stop", KeyCode::Char('x')),
            ("c continue", KeyCode::Char('c')),
            ("r retry", KeyCode::Char('r')),
            ("r start over", KeyCode::Char('r')),
            ("S stop run", KeyCode::Char('S')),
            ("f follow", KeyCode::Char('f')),
        ] {
            if let Some((prefix, tail)) = hint.split_once(label) {
                let offset = Span::raw(prefix).width() as u16;
                let len = (label.len() + tail.split("  ").next().unwrap_or_default().len()) as u16;
                if offset + len <= w {
                    key_hit(targets, Rect::new(x + offset, y, len, 1), g, key)
                }
            }
        }
    }

    if l.confirm.as_ref().is_some_and(|(id, _)| id == &g.id) {
        y -= 1;
        let n = g.rows.iter().flatten().filter(|s| s.state == State::Working).count();
        line(f, x, y, w, &format!("Stop {}? {n} working. Their work is kept.", g.title), Style::new().yellow());
    } else if l.message.is_some() || choice(g, l).is_some_and(|c| c.needs_words) {
        y -= 1;
        l.field.draw_field(f, Rect::new(x, y, w, 1));
        y -= 1;
        line(f, x, y, w, if l.message.is_some() { "Message this agent" } else { "◆ What should change?" }, view::home_key())
    } else if let Some(q) = &g.waits {
        for (i, c) in q.choices.iter().enumerate().rev() {
            if y <= r.y + 8 {
                break;
            }
            y -= 1;
            let picked = choice(g, l) == Some(c);
            line(
                f,
                x,
                y,
                w,
                &format!("{} {}  {}", i + 1, c.name, c.note),
                if picked { view::home_key().bold() } else { view::HOME_TEXT },
            );
            if let Some(n) = char::from_digit(i as u32 + 1, 10) {
                key_hit(targets, Rect::new(x, y, w, 1), g, KeyCode::Char(n))
            }
        }
        if let Some(about) = q.about.first()
            && y > r.y + 9
        {
            y -= 1;
            line(f, x, y, w, about.lines().next().unwrap_or(""), view::HOME_META)
        }
        y -= 1;
        line(f, x, y, w, &format!("◆ {}", q.words), Style::new().yellow());
    } else if let Some(end) = &g.ends {
        if let Some(last) = g.answers.last()
            && let Some(source) = last.from
        {
            y -= 1;
            let place = match source {
                Screen::Browser => "the browser",
                Screen::Terminal => "the terminal",
                Screen::Api => "the API",
            };
            line(f, x, y, w, &format!("Answered in {place} · {:?}", last.pick), view::HOME_META);
        }
        y -= 1;
        line(f, x, y, w, end, view::HOME_TEXT)
    } else if selected(g, l).is_some_and(|s| s.state == State::Stopped) {
        y -= 1;
        line(f, x, y, w, "Stopped. The run waits here.   c Continue   r Start over", view::HOME_TEXT)
    }
    y
}

pub(super) fn preview(app: &mut App, f: &mut Frame, r: Rect) -> u16 {
    let l = &app.frame.runs;
    if r.height < 13 || r.width < 22 {
        return r.height;
    }
    let x = r.x + 2;
    let w = r.width - 4;
    if let Some(p) = &l.preview {
        let mut lines = vec![(format!("▦ {}   nothing runs until you do", p.graph.title), view::home_key().bold())];
        for (name, value) in &p.graph.about {
            let value = if value.is_empty() { "None" } else { value };
            for part in view::wrap(&format!("{name}: {value}"), w as usize) {
                lines.push((part, view::HOME_TEXT));
            }
        }
        if p.expanded {
            for row in &p.graph.rows {
                lines.push((row.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(" + "), view::HOME_META))
            }
        }
        if !l.error.is_empty() {
            lines.push((l.error.clone(), Style::new().yellow()))
        }
        for gap in &p.graph.gaps {
            lines.push((gap.clone(), Style::new().yellow()))
        }
        let height = (lines.len() as u16 + 2).min(r.height - 7);
        let start = r.bottom() - height;
        for (i, (s, style)) in lines.into_iter().take((height - 1) as usize).enumerate() {
            line(f, x, start + i as u16, w, &s, style)
        }
        let mut at = x;
        for (name, key) in
            [("Enter Start", KeyCode::Enter), ("s See the steps", KeyCode::Char('s')), ("Esc Cancel", KeyCode::Esc)]
        {
            let width = (name.len() as u16).min((x + w).saturating_sub(at));
            if width == 0 {
                break;
            }
            line(f, at, r.bottom() - 1, width, name, view::home_key());
            app.frame.targets.push((Rect::new(at, r.bottom() - 1, width, 1), Target::Run(Hit::Card(key))));
            at += width + 2;
        }
        return r.height - height;
    }
    r.height
}
impl App {
    pub(crate) fn draw_thread_run(&mut self, f: &mut Frame, r: Rect) -> u16 {
        if r.width < 16 || r.height < 4 || self.frame.runs.preview.is_some() {
            return r.height;
        }
        let Some(g) = self.frame.data.as_ref().and_then(|d| d.runs.get(d.runs.inline.as_deref()?)) else { return r.height };
        let l = &self.frame.runs;
        let x = r.x;
        let w = r.width;
        let answering = !self.frame.right && l.inline.as_ref() == Some(&g.id) && g.waits.is_some();
        let bottom = if answering && r.height >= 12 { footer(l, &mut self.frame.targets, f, r, g, false) } else { r.bottom() };
        let mut lines = vec![];
        let mut focus = 0;
        if let Some(end) = &g.ends {
            lines.push(vec![(end.clone(), view::HOME_TEXT)])
        } else {
            for row in &g.rows {
                let columns = if w >= 100 && row.len() == 2 { 2 } else { 1 };
                for (index, group) in row.chunks(columns).enumerate() {
                    for s in group {
                        if g.back.iter().any(|b| b.to == s.id && b.taken) {
                            lines.push(vec![(format!("↩ Back to {}", s.name), view::home_key())])
                        }
                        if matches!(s.state, State::Asks | State::Working | State::Stopped) {
                            focus = lines.len();
                        }
                    }
                    let branch = if row.len() == 1 || columns == 2 {
                        "  "
                    } else if index + 1 == row.len() {
                        "╰─"
                    } else {
                        "├─"
                    };
                    lines.push(
                        group
                            .iter()
                            .map(|s| {
                                (
                                    format!("{branch}{}{} {}  {}", mark(Some(s.state)), face(s), s.name, description(s)),
                                    if s.state == State::Idle { view::HOME_META } else { view::HOME_TEXT },
                                )
                            })
                            .collect(),
                    );
                }
            }
        }
        let height = (lines.len() as u16 + 1).min((bottom - r.y) / 2);
        let y = bottom - height;
        let hint = if g.waits.is_some() && !answering { "↑ Answer" } else { "Open graph" };
        line(f, x, y, w, &format!("▦ {}   {} of {} steps done   {hint}", g.title, g.done, g.total), view::home_key());
        let visible = height.saturating_sub(1) as usize;
        let start = (focus + 1).saturating_sub(visible);
        for (i, cells) in lines.into_iter().skip(start).take(visible).enumerate() {
            let width = w / cells.len() as u16;
            for (col, (text, style)) in cells.into_iter().enumerate() {
                line(f, x + col as u16 * width, y + 1 + i as u16, width, &text, style)
            }
        }
        self.frame.targets.push((Rect::new(x, y, w, height), Target::Open(super::Tab::Run { run: g.id.clone() })));
        y - r.y
    }
}
pub(super) fn agent(app: &mut App, f: &mut Frame, r: Rect, id: &str, step: &str) {
    if r.height < 12 || r.width < 18 {
        return;
    }
    let key = (id.to_owned(), step.to_owned());
    let Some(pages) = app.frame.data.as_ref().map(|d| &d.runs) else { return };
    let Some(g) = pages.get(id) else { return };
    let x = r.x + 2;
    let w = r.width - 4;
    line(f, x, r.y + 3, w, &format!("A step of {}    ‹ Graph", g.title), view::home_key());
    app.frame.targets.push((Rect::new(x, r.y + 3, w, 1), Target::Open(super::Tab::Run { run: id.into() })));
    let mut lines = vec![];
    let mut push = |words: &str, style| {
        for part in view::wrap(words, w as usize) {
            lines.push((part, style))
        }
    };
    match pages.stories.get(&key) {
        Some(Ok(items)) => {
            for item in items {
                match &item.body {
                    Body::App { name, text } => {
                        push(name, view::home_key());
                        push(text, view::HOME_TEXT)
                    }
                    Body::You { text, .. } => push(&format!("❯ {text}"), view::HOME_TEXT),
                    Body::Agent { by, parts, .. } => {
                        push(by, view::home_key());
                        for part in parts {
                            match part {
                                Part::Text(s) => push(s, view::HOME_TEXT),
                                Part::Did { what, .. } => push(what, view::HOME_META),
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Some(Err(e)) => push(e, view::HOME_META),
        None => push("This step has not started.", view::HOME_META),
    }
    let y = r.y + 5;
    let end = if !app.frame.right { footer(&app.frame.runs, &mut app.frame.targets, f, r, g, true) } else { r.bottom() };
    let skip = lines.len().saturating_sub(end.saturating_sub(y) as usize);
    for (i, (s, style)) in lines.into_iter().skip(skip).enumerate() {
        line(f, x, y + i as u16, w, &s, style)
    }
}

pub(super) fn draw(app: &mut App, f: &mut Frame, r: Rect, id: &str) {
    if r.width < 18 || r.height < 12 {
        return;
    }
    let Some(d) = &app.frame.data else { return };
    let l = &app.frame.runs;
    let x = r.x + 2;
    let w = r.width - 4;
    let Some(result) = d.runs.graphs.get(id) else { return };
    let g = match result {
        Ok(g) => g,
        Err(e) => {
            line(f, x, r.y + 3, w, e, Style::new().yellow());
            return;
        }
    };
    line(f, x, r.y + 3, w, &format!("{}   Run  Edit    {} of {} steps done", g.title, g.done, g.total), view::HOME_TEXT.bold());
    let Some(chosen) = selected(g, l) else { return };
    let end = if app.frame.right { footer(l, &mut app.frame.targets, f, r, g, false) } else { r.bottom() - 1 };
    let two = app.frame.right_x.is_some_and(|v| v > app.frame.side_width);
    diagram(f, r, end, two, &g.rows, &g.back, chosen, &mut app.frame.targets, |step| {
        Target::Run(Hit::Step(id.into(), step.into()))
    });
}

pub(super) fn diagram(
    f: &mut Frame,
    r: Rect,
    end: u16,
    two: bool,
    rows: &[Vec<StepView>],
    back: &[mallee::api::graph::Back],
    chosen: &StepView,
    targets: &mut Vec<(Rect, Target)>,
    hit: impl Fn(&str) -> Target,
) {
    let x = r.x + 2;
    let w = r.width - 4;
    let top = r.y + 5;
    if top >= end {
        return;
    }
    let space = (end - top) as usize;
    let wide = r.width >= 86 && space >= 4 && two && rows.iter().all(|row| row.len() <= 2);
    if !wide {
        let mut items = vec![];
        for row in rows {
            for (j, s) in row.iter().enumerate() {
                items.push((
                    s,
                    if row.len() == 1 {
                        "  "
                    } else if j + 1 == row.len() {
                        "╰─"
                    } else {
                        "├─"
                    },
                ))
            }
        }
        let selected = items.iter().position(|(s, _)| s.id == chosen.id).unwrap_or(0);
        let stride = if items.len() * 2 <= space { 2 } else { 1 };
        let visible = space / stride;
        let start = selected.saturating_sub(visible / 2).min(items.len().saturating_sub(visible));
        for (i, (s, prefix)) in items.into_iter().skip(start).take(visible).enumerate() {
            let y = top + (i * stride) as u16;
            if stride == 2 && i > 0 {
                line(f, x, y - 1, 1, "│", RULE)
            }
            let active = s.id == chosen.id;
            let style = if active {
                view::home_key().bold()
            } else if s.state == State::Asks {
                Style::new().yellow()
            } else {
                view::HOME_TEXT
            };
            if active {
                line(f, r.x, y, 1, "▌", style)
            }
            let mut space = w;
            if let Some(b) = back.iter().find(|b| b.from == s.id)
                && let Some(to) = rows.iter().flatten().find(|s| s.id == b.to)
            {
                let text = format!("↩ {}", to.name);
                let len = (Span::raw(&text).width() as u16).min(w / 3);
                line(f, x + w - len, y, len, &text, if b.taken { Style::new().yellow() } else { view::HOME_META });
                space -= len + 1;
            }
            let sign = if s.state == State::Idle { "○ " } else { mark(Some(s.state)) };
            line(f, x, y, space, &format!("{prefix}{sign}{} {}  {}", face(s), s.name, description(s)), style);
            targets.push((Rect::new(x, y, w, 1), hit(&s.id)));
        }
        return;
    }
    let at = rows.iter().position(|row| row.iter().any(|s| s.id == chosen.id)).unwrap_or(0);
    let visible = (space + 2) / 6;
    let start = at.saturating_sub(visible / 2).min(rows.len().saturating_sub(visible));
    let mid = x + w / 2;
    for (index, row) in rows.iter().enumerate().skip(start).take(visible) {
        let y = top + ((index - start) * 6) as u16;
        let pair = row.len() == 2;
        if index != start {
            if pair || rows[index - 1].len() == 2 {
                let bar = if pair {
                    "╭─────────────────┴─────────────────╮"
                } else {
                    "╰─────────────────┬─────────────────╯"
                };
                line(f, mid - 18, y - 2, 37, bar, RULE)
            } else {
                line(f, mid, y - 2, 1, "│", RULE)
            }
        }
        for (j, s) in row.iter().enumerate() {
            let width = if pair { 30 } else { 34 };
            let cx = if !pair {
                mid
            } else if j == 0 {
                mid - 18
            } else {
                mid + 18
            };
            let left = cx - width / 2;
            if index != start {
                line(f, cx, y - 1, 1, "▼", RULE)
            }
            let active = s.id == chosen.id;
            let border = if active {
                view::home_key()
            } else if s.state == State::Asks {
                Style::new().yellow()
            } else {
                RULE
            };
            let (tl, tr, bl, br, h, v) =
                if active { ("┏", "┓", "┗", "┛", "━", "┃") } else { ("╭", "╮", "╰", "╯", "─", "│") };
            let bar = h.repeat(width as usize - 2);
            line(f, left, y, width, &format!("{tl}{bar}{tr}"), border);
            line(f, left, y + 3, width, &format!("{bl}{bar}{br}"), border);
            for py in [y + 1, y + 2] {
                line(f, left, py, 1, v, border);
                line(f, left + width - 1, py, 1, v, border)
            }
            line(f, left + 2, y + 1, width - 6, &format!("{} {}", face(s), s.name), view::HOME_TEXT.bold());
            line(
                f,
                left + width - 3,
                y + 1,
                2,
                if s.state == State::Idle { "○" } else { mark(Some(s.state)) },
                if s.state == State::Asks { Style::new().yellow() } else { view::home_key() },
            );
            line(f, left + 2, y + 2, width - 4, &description(s), view::HOME_META);
            targets.push((Rect::new(left, y, width, 4), hit(&s.id)));
            for b in back.iter().filter(|b| b.from == s.id) {
                let Some(dest) = rows.iter().position(|r| r.iter().any(|t| t.id == b.to)) else { continue };
                let edge = if pair && j == 0 { x } else { x + w - 1 };
                let style = if b.taken { Style::new().yellow() } else { RULE };
                let from = if edge < mid { edge } else { left + width };
                let n = if edge < mid { left - edge } else { edge - from };
                line(f, from, y + 2, n, &"╌".repeat(n as usize), style);
                let stop = if dest < start { top } else { top + ((dest - start) * 6) as u16 + 1 };
                for py in stop..=y + 2 {
                    line(f, edge, py, 1, "┆", style)
                }
                if dest >= start && rows[dest].len() == 1 {
                    let from = if edge < mid { edge + 1 } else { mid + 17 };
                    let n = if edge < mid { mid - 17 - from } else { edge - from };
                    line(f, from, stop, n, &"╌".repeat(n as usize), style);
                    line(f, if edge < mid { mid - 18 } else { mid + 17 }, stop, 1, if edge < mid { "▶" } else { "◀" }, style);
                }
            }
        }
    }
}
