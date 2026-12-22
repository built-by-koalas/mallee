//! A thread's subs, drawn in the thread: each in one place, where the agent started it, changing there.

use crate::view::{self, ASKS, FOLD, KEYED, OPENED, SINCE, SPINNING};
use crate::{App, Turn, mux, sub};
use mallee::places::host_label;
use mallee::transcript::{self, SubStanding};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

/// A reply's rows shown before "Show all".
const FOLDED: usize = 3;
/// The narrowest thread two replies are read side by side in.
const BESIDE: usize = 90;

/// How a sub stands now, as its line says it.
#[derive(Clone, Debug, PartialEq)]
enum Now {
    Working(String),
    Asks(String),
    Replied(String),
    Failed(String),
    /// at rest, or no longer running
    Quiet(&'static str),
}

impl Now {
    /// Its mark in its colour, as the sidebar has it.
    fn sign(&self) -> Span<'static> {
        crate::sidebar::state_mark(match self {
            Self::Working(_) => sub::State::Working,
            Self::Asks(_) => sub::State::Waiting,
            Self::Replied(_) => sub::State::Done,
            Self::Failed(_) => sub::State::Failed,
            Self::Quiet(_) => sub::State::Idle,
        })
    }
}

/// One sub of the thread: which turn started it, what was last said of it, and it as it runs.
#[derive(Clone, Debug, Default)]
pub struct Sub {
    /// the turn it is drawn after; the number of turns for one no turn here says was started
    pub at: usize,
    name: String,
    agent: String,
    anchored: bool,
    /// started beside others on the same task, to compare them
    compared: bool,
    news: Option<SubStanding>,
    live: Option<(mux::Pane, Option<sub::Tab>)>,
}

/// The subs the turns tell of, in the order they were started, with those running now.
pub fn found(turns: &[&Turn], live: &[(mux::Pane, Option<sub::Tab>)]) -> Vec<Sub> {
    let mut subs: Vec<Sub> = Vec::new();
    // another agent took the thread over: what it starts is its own
    let mut base = 0;
    for (at, t) in turns.iter().enumerate() {
        match t.kind.as_str() {
            "switch" => base = subs.len(),
            "tool" | "did" => {
                let started = transcript::sub_starts(&t.output);
                let compared = started.len() > 1 && t.shell_command().and_then(|c| c.split_once("sub start "))
                    .and_then(|(_, rest)| rest.split_whitespace().next()).is_some_and(|agents| agents.contains(','));
                subs.extend(started.into_iter().map(|(name, agent)| Sub {
                    at, name: name.into(), agent: agent.into(), anchored: true, compared, ..Default::default()
                }));
            }
            "asked" if t.text.starts_with("[mallee] ") => for news in transcript::sub_news(&t.text) {
                let standing = Some(news.standing());
                match subs[base..].iter_mut().rfind(|s| s.name == news.name) {
                    Some(s) => {
                        s.news = standing;
                        if !s.anchored { s.at = at; }
                    }
                    None => subs.push(Sub { at, name: news.name.into(), agent: news.agent.into(), news: standing, ..Default::default() }),
                }
            },
            _ => {}
        }
    }
    for (pane, tab) in live {
        let running = Some((pane.clone(), tab.clone()));
        match subs[base..].iter_mut().rfind(|s| s.name == pane.name) {
            Some(s) => s.live = running,
            None => subs.push(Sub { at: turns.len(), name: pane.name.clone(), agent: pane.agent.clone(), live: running, ..Default::default() }),
        }
    }
    subs
}

impl Sub {
    /// `offline`: a machine known not to answer.
    fn now(&self, offline: impl Fn(&str) -> bool) -> Now {
        let told = || match &self.news {
            Some(SubStanding::Replied(words)) => Some(Now::Replied(words.clone())),
            Some(SubStanding::Failed(why)) => Some(Now::Failed(why.clone())),
            _ => None,
        };
        let Some((pane, tab)) = &self.live else { return told().unwrap_or(Now::Quiet("not running")) };
        let now = match tab.as_ref().map(|t| (t.state, t)) {
            Some(("working", t)) => Now::Working(t.doing.to_lowercase()),
            Some(("asks", t)) => Now::Asks(t.said.clone()),
            Some(("ended", _)) => told().filter(|n| matches!(n, Now::Failed(_))).unwrap_or(Now::Failed(String::new())),
            Some(("done", t)) if !t.said.trim().is_empty() => Now::Replied(t.said.trim().into()),
            Some(_) => told().unwrap_or(Now::Quiet("at rest")),
            // a sub's own sub: its hooks alone say how it does
            None if pane.alive == Some(false) => Now::Failed(String::new()),
            None => match sub::State::word(&pane.state) {
                Some(sub::State::Working) => Now::Working(String::new()),
                Some(sub::State::Waiting) => Now::Asks(String::new()),
                Some(sub::State::Failed) => Now::Failed(String::new()),
                _ => told().unwrap_or(Now::Quiet("at rest")),
            },
        };
        if !matches!(now, Now::Replied(_)) && offline(&pane.machine) { Now::Failed(format!("{} is offline", pane.machine)) } else { now }
    }

    fn pane(&self) -> Option<&mux::Pane> {
        self.live.as_ref().map(|(p, _)| p)
    }

    /// Its line: logo and state, name, agent, where it runs as far as that fits, and what it did.
    fn line(&self, now: &Now, width: usize) -> Line<'static> {
        let sign = now.sign();
        let c = sign.style;
        let on = self.pane().map_or(String::new(), |p| format!(" on {}", host_label(&p.machine)));
        let of = self.pane().filter(|p| !p.worktree.is_empty() && !p.branch.is_empty()).map_or(String::new(), |p| format!(" in {}", p.branch));
        let mut what = match now {
            Now::Working(doing) => vec![Span::styled(if doing.is_empty() { "working".into() } else { doing.clone() }, view::grey())],
            Now::Asks(_) => vec![Span::styled("asks", c)],
            Now::Replied(_) => vec![Span::styled("replied", view::grey())],
            Now::Failed(why) if why.is_empty() => vec![Span::styled("failed", c)],
            Now::Failed(why) => vec![Span::styled(format!("failed · {why}"), c)],
            Now::Quiet(word) => vec![Span::styled(*word, view::dim())],
        };
        if let (Now::Working(_), Some(since)) = (now, self.pane().and_then(|p| p.since)) {
            what.push(Span::styled(format!("{SINCE}{since}"), view::dim()));
        }
        let row = |place: String| {
            let mut spans = vec![view::agent_mark(&self.agent), sign.clone(), Span::styled(format!(" {}", self.name), Style::new().bold()),
                Span::styled(format!(" · {}{place} — ", self.agent), view::dim())];
            spans.extend(what.iter().cloned());
            spans
        };
        // its place gives way first, never what it did
        let fits = |spans: &Vec<Span>| spans.iter().map(Span::width).sum::<usize>() <= width;
        let spans = [format!("{on}{of}"), on].into_iter().map(row).find(fits).unwrap_or_else(|| row(String::new()));
        view::one_row(spans, width)
    }
}

/// Lines of the thread with the key each fold or action among them opens by.
pub struct Page<'a> {
    pub out: &'a mut Vec<Line<'static>>,
    pub keys: &'a mut Vec<String>,
}

impl Page<'_> {
    fn blank(&mut self) { self.out.push(Line::default()); }

    fn fold(&mut self, mut line: Line<'static>, mark: &'static str, key: String) {
        line.spans.push(Span::styled(mark, view::dim()));
        self.out.push(line);
        self.keys.push(key);
    }

    /// A line taken whole by a click or enter, no fold's mark on it.
    fn action(&mut self, mut line: Line<'static>, key: String) {
        line.spans.push(Span::styled("", KEYED));
        self.out.push(line);
        self.keys.push(key);
    }
}

/// The subs started together: one line each with what hangs under it, folded to one, or compared.
pub fn block(app: &App, style: view::Content<'_>, subs: &[&Sub], width: usize, page: &mut Page<'_>) {
    let offline = |m: &str| !m.is_empty() && app.world.as_ref().is_some_and(|w| w.standing.machines.iter().any(|x| x.name == m && x.answers == Some(false)));
    let all: Vec<(&Sub, Now)> = subs.iter().map(|s| (*s, s.now(offline))).collect();
    page.blank();
    if all.len() > 1 && all.iter().all(|(s, _)| s.compared) { return compare(app, style, &all, width, page); }
    if let [(first, _), _, ..] = all.as_slice() {
        let key = format!("subs|{}|{}", first.name, first.at);
        let folded = app.opened_folds.contains(&key);
        page.action(summary(&all, folded, width), key);
        if folded {
            // a question is never folded away
            for (s, now) in all.iter().filter(|(_, n)| matches!(n, Now::Asks(_))) {
                let mut line = Line::from(vec![Span::styled("│ ", view::branch())]);
                line.spans.extend(s.line(now, width - 4).spans);
                if let (Now::Asks(text), true) = (now, line.width() + 12 < width) {
                    line.spans.push(Span::raw(format!(" · {}", view::cut(text.lines().next().unwrap_or(""), width - line.width() - 5))));
                }
                into(app, s, line, page);
            }
            return;
        }
        page.blank();
    }
    for (i, (s, now)) in all.iter().enumerate() {
        if i > 0 { page.blank(); }
        one(app, style, s, now, width, page);
    }
}

/// "▾ 4 subs" with whose they are and how many stand how: its mark leads it, in one column open or folded.
fn summary(all: &[(&Sub, Now)], folded: bool, width: usize) -> Line<'static> {
    let mut spans = vec![Span::styled(if folded { "▸ " } else { "▾ " }, view::dim()), Span::styled(format!("{} subs ", all.len()), Style::new().bold())];
    for (s, _) in all { spans.extend([Span::raw(" "), view::agent_mark(&s.agent)]); }
    for (word, sample) in [("asks", Now::Asks(String::new())), ("running", Now::Working(String::new())), ("failed", Now::Failed(String::new())), ("replied", Now::Replied(String::new()))] {
        let n = all.iter().filter(|(_, now)| std::mem::discriminant(now) == std::mem::discriminant(&sample)).count();
        if n > 0 { spans.extend([Span::styled(" · ", view::dim()), Span::styled(format!("{n} {word}"), sample.sign().style)]); }
    }
    view::one_row(spans, width)
}

/// A sub's line, going into its thread where it has one to go into.
fn into(app: &App, s: &Sub, line: Line<'static>, page: &mut Page<'_>) {
    match s.pane().filter(|p| app.session.tabs.iter().any(|t| t.pane == p.id)) {
        Some(p) => page.fold(line, FOLD, format!("tab|{}", p.id)),
        None => page.out.push(line),
    }
}

fn one(app: &App, style: view::Content<'_>, s: &Sub, now: &Now, width: usize, page: &mut Page<'_>) {
    // another sub's reply it was given
    if let Some(from) = s.live.as_ref().and_then(|(_, t)| t.as_ref()).map(|t| &t.from).filter(|f| !f.is_empty()) {
        page.out.push(view::one_row(vec![Span::styled("↳ ", Style::new().fg(view::accent())), Span::styled(format!("{from}'s reply → {}", s.name), Style::new().bold())], width));
        page.blank();
    }
    match now {
        Now::Asks(text) => return asks(app, s, text, width, page),
        Now::Failed(why) => {
            let retry = format!("Try {} again: it failed{}.", s.name, if why.is_empty() { String::new() } else { format!(" ({why})") });
            let mut line = s.line(now, width.saturating_sub(10));
            line.spans.push(Span::styled("   Retry", Style::new().fg(view::accent())));
            page.fold(line, FOLD, format!("stage|{retry}"));
        }
        _ => into(app, s, s.line(now, width - 2), page),
    }
    if let Now::Replied(words) = now {
        let rows = reply(style, words, width - 2);
        let key = format!("all|{}|{}", s.name, s.at);
        quote(rows, app.opened_folds.contains(&key), key, page);
    }
    nested(app, s, 0, width, page);
}

fn reply(style: view::Content<'_>, words: &str, width: usize) -> Vec<Line<'static>> {
    let (mut said, mut rows) = (Vec::new(), Vec::new());
    view::reply_lines(style, words, width.min(view::READING as usize), &mut said);
    // wrapped here, so each row keeps the rule beside it
    for l in said { view::hang(Span::raw(""), l.spans, width, &mut rows); }
    rows
}

/// A reply under its sub's line, behind a rule, its first rows until all of it is asked for.
fn quote(mut rows: Vec<Line<'static>>, open: bool, key: String, page: &mut Page<'_>) {
    let n = rows.len();
    // folding one row away would only trade it for the fold's own
    if !open && n > FOLDED + 1 {
        rows.truncate(FOLDED);
        while rows.last().is_some_and(|l| l.width() == 0) { rows.pop(); }
    }
    for mut l in rows {
        l.spans.insert(0, Span::styled("│ ", view::branch()));
        page.out.push(l);
    }
    if n > FOLDED + 1 { show_all(n, open, key, page, "│ "); }
}

fn show_all(n: usize, open: bool, key: String, page: &mut Page<'_>, lead: &'static str) {
    let all = format!("Show all ({n} lines)");
    let text = if open { format!("{:<w$}", "Fold", w = all.len()) } else { all };
    page.fold(Line::from(vec![Span::styled(lead, view::branch()), Span::styled(text, Style::new().fg(view::accent()))]), if open { OPENED } else { FOLD }, key);
}

/// The subs it started itself, and theirs, each a line behind a rule; past two levels down, how many more.
fn nested(app: &App, s: &Sub, depth: usize, width: usize, page: &mut Page<'_>) {
    let Some(parent) = s.pane() else { return };
    for p in app.panes().iter().filter(|p| p.parent == parent.id) {
        let child = Sub { name: p.name.clone(), agent: p.agent.clone(), live: Some((p.clone(), None)), ..Default::default() };
        let lead = "│ ".repeat(depth + 1);
        let mut line = child.line(&child.now(|_| false), width.saturating_sub(lead.len()));
        line.spans.insert(0, Span::styled(lead, view::branch()));
        page.out.push(line);
        if depth < 1 { nested(app, &child, depth + 1, width, page); } else {
            let deeper = app.panes().iter().filter(|q| q.parent == p.id).count();
            if deeper > 0 { page.out.push(Line::styled(format!("{}+{deeper} deeper", "│ ".repeat(depth + 2)), view::dim())); }
        }
    }
}

/// A sub's question where the sub is: whose it is, its choices, and where the answer goes.
fn asks(app: &App, s: &Sub, text: &str, width: usize, page: &mut Page<'_>) {
    let bar = Style::new().fg(Color::Yellow).bg(ASKS);
    let (pane, question) = match &s.live { Some((p, Some(t))) => (Some(p), t.question.as_ref()), Some((p, None)) => (Some(p), None), None => (None, None) };
    let host = pane.map_or(String::new(), |p| format!(" on {}", host_label(&p.machine)));
    // its ground reaches the column's right edge, its words stop two before that
    let inner = width.saturating_sub(4);
    let mut rows: Vec<(Line<'static>, Option<String>)> = Vec::new();
    let head = vec![view::agent_mark(&s.agent), Span::styled(format!("◆ {} · {}{host} asks you", s.name, s.agent), Style::new().fg(Color::Yellow).bold()),
        Span::styled(format!("  ·  sub of {}", app.agent_name()), view::grey())];
    rows.push((view::one_row(head, inner), None));
    let picked = pane.and_then(|p| app.sub_answer.as_ref().filter(|(id, asked, _)| *id == p.id && asked == text).map(|(_, _, n)| *n as usize));
    // ticks, several questions together and words of your own are answered in its own thread
    let quick = question.filter(|q| q.verified() && q.asks.ticked.is_empty() && q.asks.tabs.is_empty());
    let asked = question.map_or_else(|| crate::types::Asks { text: text.into(), ..Default::default() }, |q| q.asks.clone());
    let pick = picked.unwrap_or(asked.selected.max(1) as usize);
    let form = crate::Question { pick: Some(pick - 1), ..Default::default() };
    form.air.set(match asked.options.len() { 0 => 0, 1..=5 => 2, _ => 1 });
    for (line, hit) in view::question_body(&form, &asked, None, inner as u16, crate::tui::Notes::All, usize::MAX) {
        let key = match (hit, pane, quick) { (Some(crate::Hit::Answer(n)), Some(p), Some(_)) => Some(format!("pick|{}|{n}", p.id)), _ => None };
        rows.push((line, key));
    }
    if let Some(p) = pane {
        let button = Style::new().fg(Color::Black).bg(view::accent()).bold();
        let own = question.is_some_and(|q| q.asks.options.get(pick - 1).is_some() && crate::asks::own_key(&q.asks, &p.agent) == Some(pick.to_string()));
        let (label, key) = if app.sending_choice.contains(&p.id) { ("Sending…".to_string(), None) }
            else if quick.is_some() && !own {
                let whole = format!(" ⏎ Send to {}{host} ", s.name);
                // where it goes gives way before whom it goes to
                (if whole.chars().count() > inner { format!(" ⏎ Send to {} ", s.name) } else { whole }, Some(format!("send|{}|{pick}", p.id)))
            } else { (format!(" Open {} to answer ", s.name), Some(format!("tab|{}", p.id))) };
        rows.push((Line::from(Span::styled(label, button)), key));
    }
    rows.insert(0, (Line::default(), None));
    rows.push((Line::default(), None));
    for (line, key) in rows {
        let line = view::filled(line, inner + 2, ASKS);
        let mut spans = vec![Span::styled("▌ ", bar)];
        spans.extend(line.spans);
        match key { Some(key) => page.action(Line::from(spans), key), None => page.out.push(Line::from(spans)) }
    }
}

/// Two or more agents on one task: their replies beside each other once both are in.
fn compare(app: &App, style: view::Content<'_>, all: &[(&Sub, Now)], width: usize, page: &mut Page<'_>) {
    let agents: Vec<&str> = all.iter().map(|(s, _)| s.agent.as_str()).collect();
    let task = all.iter().find_map(|(s, _)| s.pane()).map_or("", |p| p.task.as_str());
    let mut head = vec![Span::styled(format!("Comparing {}", agents.join(" and ")), Style::new().bold())];
    if !task.is_empty() { head.push(Span::styled(format!("  ·  {task}"), view::grey())); }
    page.out.push(view::one_row(head, width));
    page.out.push(Line::styled("─".repeat(width), view::branch()));
    page.blank();
    match all {
        [(a, Now::Replied(x)), (b, Now::Replied(y))] if width >= BESIDE => {
            let half = (width - 2) / 2;
            let (left, right) = (reply(style, x, half - 4), reply(style, y, half - 4));
            let (n, key) = (left.len().max(right.len()), format!("all|{}|{}", a.name, a.at));
            let open = app.opened_folds.contains(&key);
            let shown = if open || n <= 13 { n } else { 12 };
            let edge = view::branch();
            let top = |s: &Sub| {
                let host = s.pane().map_or(String::new(), |p| format!(" · {}", host_label(&p.machine)));
                let title = view::one_row(vec![Span::styled("╭─ ", edge), view::agent_mark(&s.agent), Now::Replied(String::new()).sign(),
                    Span::styled(format!(" {}", s.name), Style::new().bold()), Span::styled(format!(" · {}{host} ", s.agent), view::grey())], half - 1);
                let rest = half - 1 - title.width();
                let mut spans = title.spans;
                spans.push(Span::styled(format!("{}╮", "─".repeat(rest)), edge));
                spans
            };
            let beside = |x: Vec<Span<'static>>, y: Vec<Span<'static>>| Line::from([x, vec![Span::raw(" ".repeat(width - 2 * half))], y].concat());
            page.out.push(beside(top(a), top(b)));
            let boxed = |l: Option<&Line<'static>>| {
                let mut l = l.cloned().unwrap_or_default();
                // a wrapped row keeps the space it broke at, one more than the box holds
                if let Some(last) = l.spans.last_mut() { last.content = last.content.trim_end().to_owned().into(); }
                let pad = (half - 4).saturating_sub(l.width());
                [vec![Span::styled("│ ", edge)], l.spans, vec![Span::styled(format!("{} │", " ".repeat(pad)), edge)]].concat()
            };
            for i in 0..shown { page.out.push(beside(boxed(left.get(i)), boxed(right.get(i)))); }
            let foot = vec![Span::styled(format!("╰{}╯", "─".repeat(half - 2)), edge)];
            page.out.push(beside(foot.clone(), foot));
            if n > 13 { show_all(n, open, key, page, "  "); }
        }
        _ => for (i, (s, now)) in all.iter().enumerate() {
            if i > 0 { page.blank(); }
            one(app, style, s, now, width, page);
        },
    }
    if all.iter().any(|(_, now)| matches!(now, Now::Replied(_))) {
        page.blank();
        for (s, now) in all {
            let Now::Replied(words) = now else { continue };
            let quoted: Vec<String> = words.lines().map(|l| format!("> {l}")).collect();
            page.fold(Line::styled(format!("Continue with {}", s.name), Style::new().fg(view::accent())), FOLD, format!("stage|Continue with {}. Its reply:\n{}", s.name, quoted.join("\n")));
        }
        page.out.push(Line::styled(view::cut("Continue puts its reply in the message box. Nothing is merged or stopped.", width), view::dim()));
    }
}

/// A subagent of the agent's own kind (its Agent tool), as the subs of mallee's are drawn.
pub fn helper(t: &Turn, who: &str, width: usize, page: &mut Page<'_>) {
    let (own, running) = crate::readers::sub_thread(t);
    let steps = own.iter().filter(|x| x.kind == "tool").count();
    let count = format!("{steps} step{}", if steps == 1 { "" } else { "s" });
    let words = transcript::sub_reply(t, &own);
    // its first line with words in it: a report's heading, without the marks
    let found = words.lines().find(|l| l.chars().any(char::is_alphanumeric)).unwrap_or("").trim_start_matches(['#', ' ']).replace("**", "").replace('`', "");
    let mark = |s| { let m = crate::sidebar::state_mark(s); (m.content, m.style) };
    let (sign, c, what) = if running { (SPINNING.into(), mark(sub::State::Working).1, count) }
        else if t.status == "error" { let (m, c) = mark(sub::State::Failed); (m, c, format!("failed · {count}")) }
        else if transcript::sub_stopped(t, &own) { let (m, c) = mark(sub::State::Idle); (m, c, format!("stopped · {count}")) }
        else { let (m, c) = mark(sub::State::Done); (m, c, count) };
    page.blank();
    // the task gives way before how it stands
    let mut spans = view::one_row(vec![view::agent_mark(who), Span::styled(sign.clone(), c), Span::styled(format!(" {}", t.from), Style::new().bold()), Span::styled(format!(" · {}", t.text), view::dim())],
        width.saturating_sub(what.chars().count() + 5)).spans;
    spans.push(Span::styled(format!(" — {what}"), if t.status == "error" && !running { c } else { Style::new().fg(Color::Gray) }));
    let room = width.saturating_sub(spans.iter().map(Span::width).sum::<usize>() + 5);
    if !running && !found.is_empty() && room >= 8 { spans.push(Span::styled(format!(" · {}", view::cut(&found, room)), view::dim())); }
    page.fold(Line::from(spans), FOLD, format!("sub|{}", t.to));
    if running {
        for step in own.iter().filter(|x| x.kind == "tool").rev().take(4).collect::<Vec<_>>().into_iter().rev() {
            let mut row = view::step_row(step).spans;
            row.insert(0, Span::styled("│", view::branch()));
            page.out.push(view::one_row(row, width));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(kind: &str, text: &str, output: &str) -> Turn {
        Turn { kind: kind.into(), text: text.into(), output: output.into(), ..Default::default() }
    }

    fn running(name: &str, state: &'static str, said: &str) -> (mux::Pane, Option<sub::Tab>) {
        let pane = mux::Pane { id: format!("%{name}"), name: name.into(), agent: "codex".into(), machine: "box".into(), alive: Some(true), ..Default::default() };
        let tab = sub::Tab { pane: pane.id.clone(), pid: 0, agent: "codex".into(), name: name.into(), children: vec![], task: String::new(), state, doing: "Running tests".into(),
            said: said.into(), question: None, model: String::new(), place: String::new(), from: String::new(), thread: String::new() };
        (pane, Some(tab))
    }

    fn text(l: &Line) -> String { l.spans.iter().map(|s| s.content.as_ref()).collect() }

    #[test]
    fn a_sub_has_one_place_where_it_was_started_and_changes_there() {
        let started = turn("tool", "Ran mallee sub start codex tests", "tests codex started on its task; mallee sub wait tests for its reply");
        let turns = [
            started.clone(),
            turn("said", "One is on it.", ""),
            turn("asked", "[mallee] x\n[s1] tests codex asks:\nWhich?\n[s2] docs agy replied:\nOld words.", ""),
            turn("asked", "[mallee] x\n[s1] tests codex replied:\nAll pass.\n[s2] docs agy replied:\nNew words.", ""),
        ];
        let turns: Vec<&Turn> = turns.iter().collect();
        let subs = found(&turns, &[]);
        assert_eq!(subs.iter().map(|s| (s.name.as_str(), s.at)).collect::<Vec<_>>(), [("tests", 0), ("docs", 3)], "one with no start in the thread is where it last said something");
        assert_eq!(subs[0].now(|_| false), Now::Replied("All pass.".into()));
        // as it runs now it says so in the same place; one never told of comes last
        let subs = found(&turns, &[running("tests", "working", ""), running("fuzz", "resting", "")]);
        assert_eq!(subs.iter().map(|s| (s.name.as_str(), s.at)).collect::<Vec<_>>(), [("tests", 0), ("docs", 3), ("fuzz", 4)]);
        assert_eq!(subs[0].now(|_| false), Now::Working("running tests".into()));
        // a later sub of the same name is another; after a handoff the names begin again
        let switch = turn("switch", "", "");
        let again = [&started, &started, &switch, turns[3]];
        assert_eq!(found(&again, &[]).iter().map(|s| (s.at, s.news.is_some())).collect::<Vec<_>>(), [(0, false), (1, false), (3, true), (3, true)]);
    }

    #[test]
    fn agents_started_on_one_task_are_compared() {
        let out = "save-claude claude started on its task\nsave-codex codex started on its task";
        let compared = |cmd: &str| found(&[&turn("tool", cmd, out)], &[]).iter().all(|s| s.compared);
        assert!(compared("Ran mallee sub start claude,codex --name save fix it"));
        assert!(!compared("Ran mallee sub start claude a; mallee sub start codex b"));
    }

    #[test]
    fn a_subs_line_says_only_what_is_known() {
        let sub = |live| Sub { name: "tests".into(), agent: "codex".into(), live, ..Default::default() };
        let failed = sub(Some(running("tests", "working", "")));
        assert_eq!(failed.now(|m| m == "box"), Now::Failed("box is offline".into()));
        let line = |s: &Sub, w| text(&s.line(&s.now(|_| false), w));
        assert!(line(&failed, 80).ends_with("● tests · codex on box — running tests"));
        assert!(line(&failed, 38).ends_with("● tests · codex — running tests"), "its place gives way before what it does");
        assert!(line(&sub(None), 80).ends_with("○ tests · codex — not running"));
        // a question asked once is not still asked by one that is gone
        let asked = Sub { news: Some(SubStanding::Asks { text: "Which?".into(), options: vec![] }), ..sub(None) };
        assert_eq!(asked.now(|_| false), Now::Quiet("not running"));
    }

    #[test]
    fn a_fold_keeps_its_mark_in_one_column_open_or_closed() {
        let draw = |open| {
            let (mut out, mut keys) = (Vec::new(), Vec::new());
            quote((1..20).map(|i| Line::from(format!("line {i}"))).collect(), open, "all|x|0".into(), &mut Page { out: &mut out, keys: &mut keys });
            assert_eq!(keys, ["all|x|0"]);
            out
        };
        let (shut, open) = (draw(false), draw(true));
        assert_eq!((shut.len(), text(shut.last().unwrap())), (4, "│ Show all (19 lines) ›".into()));
        assert_eq!(open.len(), 20);
        assert_eq!(open.last().unwrap().width(), shut.last().unwrap().width());
        let subs = [Sub::default(), Sub::default()];
        let all: Vec<_> = subs.iter().map(|s| (s, Now::Quiet("at rest"))).collect();
        assert_eq!(summary(&all, true, 80).width(), summary(&all, false, 80).width());
    }
}
