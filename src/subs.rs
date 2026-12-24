//! A thread's subs, drawn in the thread: each in one place, where the agent started it, changing there.

use crate::ask_card;
use crate::view::{self, FOLD, KEYED, OPENED, SINCE, SPINNING};
use crate::{App, Turn, sub};
use mallee::places::host_label;
use mallee::sub::{Now, Sub};
use mallee::transcript;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

/// Said on a question's card when what was clicked or pressed was for the one before it.
pub const CHANGED: &str = "The question changed. Nothing was sent.";

/// A reply's rows shown before "Show all".
const FOLDED: usize = 3;
/// A question's rows shown in the thread before all of it is asked for: its choices stay in sight at 80x24.
const ASKED: usize = 5;
/// The narrowest thread two replies are read side by side in.
const BESIDE: usize = 90;

/// Its mark in its colour, as the sidebar has it.
fn sign(now: &Now) -> Span<'static> { crate::sidebar::state_mark(now.state()) }

/// A sub's line: logo and state, name, agent, where it runs as far as that fits, and what it did.
fn sub_line(s: &Sub, now: &Now, width: usize) -> Line<'static> {
    let sign = sign(now);
    let c = sign.style;
    let on = s.pane().map_or(String::new(), |p| format!(" on {}", host_label(&p.machine)));
    let of = s.pane().filter(|p| !p.worktree.is_empty() && !p.branch.is_empty()).map_or(String::new(), |p| format!(" in {}", p.branch));
    let mut what = match now {
        Now::Working(doing) => vec![Span::styled(if doing.is_empty() { "working".into() } else { doing.clone() }, view::grey())],
        Now::Asks(_) => vec![Span::styled("asks", c)],
        Now::Replied(_) => vec![Span::styled("replied", view::grey())],
        Now::Failed(why) if why.is_empty() => vec![Span::styled("failed", c)],
        Now::Failed(why) => vec![Span::styled(format!("failed · {why}"), c)],
        Now::Quiet(word) => vec![Span::styled(*word, view::dim())],
    };
    if let (Now::Working(_), Some(since)) = (now, s.pane().and_then(|p| p.since)) {
        what.push(Span::styled(format!("{SINCE}{since}"), view::dim()));
    }
    let row = |place: String| {
        let mut spans = vec![view::agent_mark(&s.agent), sign.clone(), Span::styled(format!("{}{}", view::CLEAR, s.name), Style::new().bold()),
            Span::styled(format!(" · {}{place} — ", s.agent), view::dim())];
        spans.extend(what.iter().cloned());
        spans
    };
    // its place gives way first, never what it did
    let fits = |spans: &Vec<Span>| spans.iter().map(Span::width).sum::<usize>() <= width;
    let spans = [format!("{on}{of}"), on].into_iter().map(row).find(fits).unwrap_or_else(|| row(String::new()));
    view::one_row(spans, width)
}

/// Lines of the thread with the key each fold or action among them opens by.
pub struct Page<'a> {
    pub out: &'a mut Vec<Line<'static>>,
    pub keys: &'a mut Vec<String>,
}

impl Page<'_> {
    fn blank(&mut self) { self.out.push(Line::default()); }

    fn fold(&mut self, mut line: Line<'static>, mark: &'static str, key: String) {
        line.spans.extend([Span::styled(mark, view::dim()), Span::styled("", KEYED)]);
        self.out.push(line);
        self.keys.push(key);
    }

    /// A line taken whole by a click or enter, no fold's mark on it.
    fn action(&mut self, line: Line<'static>, key: String) { self.actions(line, vec![key]); }

    /// The same, its end (`Enter send`) with a key of its own: the last.
    fn actions(&mut self, mut line: Line<'static>, keys: Vec<String>) {
        line.spans.extend(keys.iter().map(|_| Span::styled("", KEYED)));
        self.out.push(line);
        self.keys.extend(keys);
    }
}

/// The subs started together: one line each with what hangs under it, folded to one, or compared.
pub fn block(app: &App, style: view::Content<'_>, subs: &[&Sub], width: usize, page: &mut Page<'_>) {
    let offline = |m: &str| !m.is_empty() && app.world.as_ref().is_some_and(|w| w.standing.machines.iter().any(|x| x.name == m && x.answers == Some(false)));
    let all: Vec<(&Sub, Now)> = subs.iter().map(|s| (*s, s.now(offline))).collect();
    page.blank();
    if all.len() > 1 && all.iter().all(|(s, _)| s.compared) { return compare(app, style, &all, width, page); }
    if let [(first, _), _, ..] = all.as_slice() {
        let key = format!("subs|{}", first.key);
        let folded = app.opened_folds.contains(&key);
        page.action(summary(&all, folded, width), key);
        if folded {
            // a question is never folded away
            for (s, now) in all.iter().filter(|(_, n)| matches!(n, Now::Asks(_))) {
                let mut line = Line::from(vec![Span::styled("│ ", view::branch())]);
                line.spans.extend(sub_line(s, now, width.saturating_sub(4)).spans);
                if let (Now::Asks(text), true) = (now, line.width() + 12 < width) {
                    line.spans.push(Span::raw(format!(" · {}", view::cut(&sub::on_one_row(text), width.saturating_sub(line.width() + 5)))));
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
    for (s, _) in all { spans.extend([Span::raw(view::CLEAR), view::agent_mark(&s.agent)]); }
    for (word, sample) in [("asks", Now::Asks(String::new())), ("running", Now::Working(String::new())), ("failed", Now::Failed(String::new())), ("replied", Now::Replied(String::new()))] {
        let n = all.iter().filter(|(_, now)| std::mem::discriminant(now) == std::mem::discriminant(&sample)).count();
        if n > 0 { spans.extend([Span::styled(" · ", view::dim()), Span::styled(format!("{n} {word}"), sign(&sample).style)]); }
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
            let mut line = sub_line(s, now, width.saturating_sub(10));
            line.spans.push(Span::styled("   Retry", Style::new().fg(view::accent())));
            page.fold(line, FOLD, format!("stage|{retry}"));
        }
        _ => into(app, s, sub_line(s, now, width.saturating_sub(2)), page),
    }
    if let Now::Replied(words) = now {
        let rows = reply(style, words, width.saturating_sub(2));
        let key = format!("all|{}", s.key);
        quote(rows, app.opened_folds.contains(&key), key, page);
    }
    nested(app, s, 0, width, page);
}

fn reply(style: view::Content<'_>, words: &str, width: usize) -> Vec<Line<'static>> {
    let mut rows = Vec::new();
    view::laid("sub", words, width, &mut rows, |rows| {
        let mut said = Vec::new();
        view::reply_lines(style, words, width.min(view::READING as usize), &mut said);
        // wrapped here, so each row keeps the rule beside it
        for l in said {
            let from = rows.len();
            view::hang(Span::raw(""), l.spans, width, rows);
            // a word wider than the row (an address, a sentence without spaces) is cut where it must be
            for mut row in rows.split_off(from) {
                if let Some(last) = row.spans.iter_mut().rfind(|s| !s.content.is_empty()) { last.content = last.content.trim_end().to_owned().into(); }
                if row.width() <= width { rows.push(row); } else { rows.extend(view::rows_of(row.spans, width).into_iter().map(Line::from)); }
            }
        }
    });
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
        let child = Sub::running(p, None);
        let lead = "│ ".repeat(depth + 1);
        let mut line = sub_line(&child, &child.now(|_| false), width.saturating_sub(lead.len()));
        line.spans.insert(0, Span::styled(lead, view::branch()));
        page.out.push(line);
        if depth < 1 { nested(app, &child, depth + 1, width, page); } else {
            let deeper = app.panes().iter().filter(|q| q.parent == p.id).count();
            if deeper > 0 { page.out.push(Line::styled(format!("{}+{deeper} deeper", "│ ".repeat(depth + 2)), view::dim())); }
        }
    }
}

/// Whether a line of the thread, its gutter before it, is one of a sub's question that has the keys.
pub fn asked(line: &Line) -> bool { line.spans.get(1).is_some_and(|s| *s == ask_card::bar(true)) }

/// The lines of the sub's question that line `at` of the thread is of.
pub fn card_at(lines: &[Line], at: usize) -> Option<std::ops::Range<usize>> {
    let of_card = |l: &&Line| l.spans.get(1).is_some_and(|s| *s == ask_card::bar(true) || *s == ask_card::bar(false));
    let end = at + lines.get(at..)?.iter().take_while(of_card).count();
    let start = at - lines[..at].iter().rev().take_while(of_card).count();
    (at < end).then_some(start..end)
}

/// The lines of the thread's last question of a sub, where nothing but empty lines follows it.
pub fn last_card(lines: &[Line]) -> Option<std::ops::Range<usize>> {
    card_at(lines, lines.iter().rposition(|l| l.spans.iter().any(|s| !s.content.trim().is_empty()))?)
}

/// A choice's line with `Enter send` at its end as one that opens the sub's thread.
pub fn opens(line: &Line<'static>) -> Line<'static> {
    let mut opens = line.clone();
    if let Some(end) = opens.spans.iter_mut().rfind(|s| s.content == SEND) { end.content = OPEN.into(); }
    opens
}

pub(crate) const SEND: &str = "Enter send";
pub(crate) const OPEN: &str = "Enter open";

/// agy's two long yeses, short, with what they are for whole. Only in the very words known: any other choice keeps the agent's own.
fn agy_says(option: &str) -> Option<String> {
    const HERE: &str = "Yes, and always allow in this conversation for commands that start with ";
    const SAVED: &str = "Yes, and always allow for commands that start with ";
    let (says, of) = match option.strip_prefix(HERE) {
        Some(of) => ("Yes, always in this thread", of),
        None => ("Yes, always, saved in settings", option.strip_prefix(SAVED)?.strip_suffix(" (Persist to settings.json)")?),
    };
    // (every command that begins so, not this one alone)
    let of = of.strip_prefix('\'')?.strip_suffix('\'')?;
    Some(format!("{says}: {} …", of.strip_suffix("...").or(of.strip_suffix('…')).unwrap_or(of).trim_end()))
}

/// A sub's question where the sub is: whose it is, its choices, and where the answer goes.
fn asks(app: &App, s: &Sub, text: &str, width: usize, page: &mut Page<'_>) {
    let (pane, question) = match &s.live { Some((p, Some(t))) => (Some(p), t.question.as_ref()), Some((p, None)) => (Some(p), None), None => (None, None) };
    let inner = ask_card::text_width(width);
    let host = pane.map_or(String::new(), |p| format!(" · {}", host_label(&p.machine)));
    let wait = pane.map_or(String::new(), |p| view::helper_wait(app, &p.id));
    // on a canvas one card stands of all that wait: where it is in the line, at its head's right end
    let order = app.asked_order.borrow();
    let count = pane.filter(|_| app.canvas_on() && order.len() > 1).and_then(|p| order.iter().position(|o| o.0 == p.id))
        .map(|at| format!("{} of {} · tab next", at + 1, order.len()));
    drop(order);
    let taken = count.as_ref().map_or(0, |c| Line::from(c.as_str()).width() + 2);
    let mut who = view::one_row(vec![view::agent_mark(&s.agent), Span::styled(format!("◆{}", view::CLEAR), Style::new().fg(Color::Yellow)),
        Span::styled(format!("{} asks{wait} · {}, sub of {}{host}", s.name, s.agent, app.agent_name()), view::grey())], inner.saturating_sub(taken));
    if let Some(count) = count {
        let pad = inner.saturating_sub(who.width() + taken - 2);
        who.spans.extend([Span::raw(" ".repeat(pad)), Span::styled(count, view::grey())]);
    }
    // what a stream asks is answered in it; a sub on another machine has its pane here
    // (nor claude's yes to a plan, whose words are in its own thread)
    let terminal = |q: &sub::Question| q.request.is_none() && crate::asks::unread(&s.agent, &q.asks) || mallee::plan::claudes(&s.agent, &q.asks);
    // ticks, several questions together and words of your own are answered in its own thread, and where there is no room to read it
    let quick = question.filter(|q| q.verified() && q.asks.ticked.is_empty() && q.asks.tabs.is_empty() && !terminal(q) && inner >= 13);
    let picked = pane.zip(quick).and_then(|(p, q)| app.sub_answer.get(&p.id).filter(|(asked, _)| *asked == q.key()).map(|(_, n)| *n));
    // chosen or sent for a question that is no longer this one (agy's gets another key once its call is written): nothing goes
    // till something is chosen in this one, for the agent's own mark can stand on a yes
    // (not while an answer is on its way: it may have gone, and this is the next question already)
    let sending = pane.is_some_and(|p| app.sending_choice.contains(&p.id));
    let stale = pane.zip(question).filter(|_| !sending).is_some_and(|(p, q)| app.sub_changed.get(&p.id).is_some_and(|asked| *asked != q.key())
        || quick.is_some() && app.sub_answer.get(&p.id).is_some_and(|(asked, _)| *asked != q.key()));
    let keyed = quick.is_some() && app.session.state.asks.is_none() && pane.is_some_and(|p| app.sub_card.as_ref().is_some_and(|(on, _)| *on == p.id));
    let asked = question.map_or_else(|| crate::types::Asks { text: text.into(), ..Default::default() }, |q| q.asks.clone());
    // what it asks, as every question's text is laid out: a row of our own making told from a line of the command, a diff in its colours
    let mut body = view::question_body(&crate::Question::default(), &asked, None, inner as u16, crate::tui::Notes::All, usize::MAX);
    let long = view::question_text(&body);
    body.truncate(long);
    // the text cut, never the question it is known by; once opened it stays so
    let whole = format!("ask|{}|{}", s.key, question.map_or(0, |q| q.key()));
    let fits = long <= ASKED + 1;
    let cut = !fits && !app.opened_folds.contains(&whole);
    if cut { body.truncate(ASKED); }
    let choices: Vec<(String, String, Option<String>)> = asked.options.iter().enumerate().map(|(i, option)| {
        let (option, advised) = mallee::transcript::recommended(option);
        let about = asked.notes.get(i).map_or(String::new(), |note| sub::drawn(note));
        let about = match (advised, about.is_empty()) { (false, _) => about, (true, true) => "recommended".into(), (true, false) => format!("recommended · {about}") };
        match agy_says(option).filter(|_| s.agent == "agy") {
            Some(short) => (sub::drawn(&short), about, Some(format!("In agy's words: {}", sub::drawn(option)))),
            None => (sub::drawn(option), about, None),
        }
    }).collect();
    let choices: Vec<ask_card::Choice> = choices.iter().enumerate()
        .map(|(i, (label, about, exact))| ask_card::Choice { label, about, exact: exact.as_deref(), ticked: asked.ticked.get(i).copied() }).collect();
    // anything but a no to a text cut here is said in its own thread, which knows what of it was shown; so are words of your own
    let sends = pane.zip(picked).is_some_and(|(p, n)| crate::asks::own_key(&asked, &p.agent) != Some(n.to_string()) && (fits || !sub::grants(&asked, n)));
    let foot = pane.map(|p| {
        use ratatui::crossterm::event::KeyCode;
        let refused = crate::CARD_REFUSED.into_iter().find(|w| app.session.note == *w);
        let keys = |action, label| app.keys.questions.hint(&app.keys, action, label);
        let (said, style) = if sending { ("Sending…".into(), view::grey()) }
            else if quick.is_none() { (format!("Open {} to answer", s.name), Style::new().fg(Color::Yellow)) }
            else if let Some(refused) = refused { (refused.to_string(), Style::new().fg(Color::Yellow)) }
            else if stale { (CHANGED.to_string(), Style::new().fg(Color::Yellow)) }
            else if app.session.state.asks.is_some() { (format!("Answer {} first", app.running_name()), view::grey()) }
            // (reading as vim does, Tab goes from fold to fold)
            else if app.nav.is_some() { ("Click to answer".into(), view::grey()) }
            else if !keyed { (app.keys.hint("tab", if fits { "or click to answer" } else { "or click to answer · a yes needs all of it shown" }), view::grey()) }
            else if picked.is_none() { (format!("Nothing picked yet. {}{}, a number or a click picks.", keys(KeyCode::Up, ""), keys(KeyCode::Down, "")), view::grey()) }
            else if !fits && picked.is_some_and(|n| sub::grants(&asked, n)) {
                (format!("{} · {}", if cut { "A yes needs all of it shown" } else { "A yes this long is given in its thread" }, keys(KeyCode::Esc, "message box")), view::grey())
            }
            // (what Enter does stands at the choice's end, as only the drawing knows whether the card is whole in view)
            else { (format!("{}{} or number · {}", keys(KeyCode::Up, ""), keys(KeyCode::Down, ""), keys(KeyCode::Esc, "message box")), view::grey()) };
        (view::one_row(vec![Span::styled(said, style)], inner), (quick.is_none() && !sending).then(|| format!("tab|{}", p.id)))
    });
    let (foot, opens) = foot.map_or((None, None), |(line, key)| (Some(line), key));
    let card = ask_card::rows(&ask_card::Ask { who, text: "", command: None, choices: &choices, picked: picked.map(|n| n as usize - 1),
        send: (picked.is_some() && !sending).then_some(if sends { "send" } else { "open" }), keys: keyed, foot }, width);
    page.blank();
    // a canvas's card stands over the writing line with three rows of the thread over it, and choices are never cut: where
    // they don't fit, one line that opens the sub's thread
    if app.canvas_on() && card.len() + 3 > usize::from(app.card_room) && let Some(p) = pane {
        let line = view::one_row(vec![Span::styled("◆ ", Style::new().fg(Color::Yellow)), Span::styled(format!("{} asks · tab or click to answer", s.name), Style::new().bold())], width);
        page.actions(line, vec![format!("fit|{}", p.id)]);
        return page.blank();
    }
    let mut card = card.into_iter();
    page.out.extend(card.next().map(|row| row.line));
    let barred = |line: Line<'static>| {
        let mut spans = vec![ask_card::bar(keyed)];
        spans.extend(line.spans);
        Line::from(spans).style(line.style)
    };
    page.out.extend(body.into_iter().map(|(line, _)| barred(line)));
    if cut { page.action(barred(Line::styled(format!("{} · Show all ›", view::more_lines(long - ASKED)), Style::new().fg(Color::Yellow))), whole); }
    for row in card {
        let keys: Vec<String> = match (pane, quick) {
            (Some(p), Some(q)) => row.hits.iter().filter_map(|(_, part)| Some(match part {
                ask_card::Part::Foot => return None,
                ask_card::Part::Pick(n) => format!("pick|{}|{}|{n}", p.id, q.key()),
                ask_card::Part::Send if sends => format!("send|{}|{}|{}", p.id, q.key(), picked?),
                ask_card::Part::Send => format!("tab|{}", p.id),
            })).collect(),
            _ if row.hits.iter().any(|(_, part)| *part == ask_card::Part::Foot) => opens.iter().cloned().collect(),
            _ => Vec::new(),
        };
        if keys.is_empty() { page.out.push(row.line) } else { page.actions(row.line, keys) }
    }
    page.blank();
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
            let half = width.saturating_sub(2) / 2;
            let (left, right) = (reply(style, x, half.saturating_sub(4)), reply(style, y, half.saturating_sub(4)));
            let (n, key) = (left.len().max(right.len()), format!("all|{}", a.key));
            let open = app.opened_folds.contains(&key);
            let shown = if open || n <= 13 { n } else { 12 };
            let edge = view::branch();
            let top = |s: &Sub| {
                let host = s.pane().map_or(String::new(), |p| format!(" · {}", host_label(&p.machine)));
                let title = view::one_row(vec![Span::styled("╭─ ", edge), view::agent_mark(&s.agent), sign(&Now::Replied(String::new())),
                    Span::styled(format!("{}{}", view::CLEAR, s.name), Style::new().bold()), Span::styled(format!(" · {}{host} ", s.agent), view::grey())], half.saturating_sub(1));
                let rest = half.saturating_sub(1 + title.width());
                let mut spans = title.spans;
                spans.push(Span::styled(format!("{}╮", "─".repeat(rest)), edge));
                spans
            };
            let beside = |x: Vec<Span<'static>>, y: Vec<Span<'static>>| Line::from([x, vec![Span::raw(" ".repeat(width.saturating_sub(2 * half)))], y].concat());
            page.out.push(beside(top(a), top(b)));
            let boxed = |l: Option<&Line<'static>>| {
                let l = l.cloned().unwrap_or_default();
                let pad = half.saturating_sub(4 + l.width());
                [vec![Span::styled("│ ", edge)], l.spans, vec![Span::styled(format!("{} │", " ".repeat(pad)), edge)]].concat()
            };
            for i in 0..shown { page.out.push(beside(boxed(left.get(i)), boxed(right.get(i)))); }
            let foot = vec![Span::styled(format!("╰{}╯", "─".repeat(half.saturating_sub(2))), edge)];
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
        let note = ["Continue puts its reply in the message box. Nothing is merged or stopped.", "Nothing is merged or stopped."];
        if let Some(note) = note.into_iter().find(|n| n.len() <= width) { page.out.push(Line::styled(note, view::dim())); }
    }
}

type Thread = std::rc::Rc<(Vec<Turn>, bool)>;
/// A thread as read: from which state of its file (None for an agent whose file isn't known), and when.
type Read = (Option<crate::readers::SubFile>, std::time::Instant, Thread);

thread_local! {
    /// Each subagent's thread by its place and how its call stands.
    /// ponytail: kept for as long as mallee runs; let go by thread if many are opened in one
    static READ: std::cell::RefCell<std::collections::HashMap<(String, String), Read>> = Default::default();
}

/// Its own thread, read again only when its file changed; of an agent whose file isn't known, once a second
/// until its call is answered.
fn thread_of(t: &Turn) -> Thread {
    let now = crate::readers::SubFile::watch(t);
    READ.with(|read| {
        let mut read = read.borrow_mut();
        let key = (t.note.clone(), t.status.clone());
        if !t.note.is_empty() && let Some((was, when, thread)) = read.get(&key) && *was == now
            && (now.is_some() || !t.status.is_empty() || when.elapsed() < std::time::Duration::from_secs(1)) {
            return thread.clone();
        }
        let thread = Thread::new(crate::readers::sub_thread(t));
        read.insert(key, (now, std::time::Instant::now(), thread.clone()));
        thread
    })
}

/// A subagent of the agent's own kind (its Agent tool), as the subs of mallee's are drawn.
pub fn helper(t: &Turn, who: &str, width: usize, page: &mut Page<'_>) {
    let read = thread_of(t);
    let (own, running) = (&read.0, read.1);
    let steps = own.iter().filter(|x| x.kind == "tool").count();
    let count = format!("{steps} step{}", if steps == 1 { "" } else { "s" });
    let words = transcript::sub_reply(t, own);
    // its first line with words in it: a report's heading, without the marks
    let found = words.lines().find(|l| l.chars().any(char::is_alphanumeric)).unwrap_or("").trim_start_matches(['#', ' ']).replace("**", "").replace('`', "");
    let mark = |s| { let m = crate::sidebar::state_mark(s); (m.content, m.style) };
    let (sign, c, what) = if running { (SPINNING.into(), mark(sub::State::Working).1, count) }
        else if t.status == "error" { let (m, c) = mark(sub::State::Failed); (m, c, format!("failed · {count}")) }
        else if transcript::sub_stopped(t, own) { let (m, c) = mark(sub::State::Idle); (m, c, format!("stopped · {count}")) }
        else { let (m, c) = mark(sub::State::Done); (m, c, count) };
    page.blank();
    // the task gives way before how it stands
    let mut spans = view::one_row(vec![view::agent_mark(who), Span::styled(sign.clone(), c), Span::styled(format!("{}{}", view::CLEAR, t.from), Style::new().bold()), Span::styled(format!(" · {}", t.text), view::dim())],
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
    use crate::mux;
    use mallee::transcript::SubStanding;

    fn running(name: &str, state: &'static str, said: &str) -> (mux::Pane, Option<sub::Tab>) {
        let pane = mux::Pane { id: format!("%{name}"), name: name.into(), agent: "codex".into(), machine: "box".into(), alive: Some(true), ..Default::default() };
        let tab = sub::Tab { pane: pane.id.clone(), pid: 0, agent: "codex".into(), name: name.into(), children: vec![], task: String::new(), state, doing: "Running tests".into(),
            said: said.into(), question: None, model: String::new(), place: String::new(), from: String::new(), thread: String::new() };
        (pane, Some(tab))
    }

    #[test]
    fn the_moment_before_a_key_counts_runs_from_the_frame_written_out() {
        use std::time::{Duration, Instant};
        crate::plan_comments::alone("subs::tests::the_moment_before_a_key_counts_runs_from_the_frame_written_out", || {
            // each clock a frame starts: what puts it on the screen, and the clock
            type Row = (&'static str, fn() -> App, fn(&App) -> Option<Instant>);
            fn asked() -> App {
                let (mut app, _tx) = crate::plan_comments::app();
                app.session.state.asks = Some(crate::plan_comments::runs("cargo test"));
                app
            }
            let mut rows: Vec<(&str, App, fn(&App) -> Option<Instant>)> = Vec::new();
            let drawn: [Row; 7] = [
                ("question", asked, |app| app.question.up.get()),
                ("its Send", || { let mut app = asked(); app.question.pick = Some(0); app }, |app| app.question.send.get().map(|s| s.1)),
                ("a sub's card", || {
                    let (mut app, _tx) = crate::plan_comments::app();
                    let (mut pane, tab) = running("docs", "asks", "");
                    pane.parent = app.session.pane();
                    app.sidebar.panes.push(pane);
                    let question = sub::Question { asks: crate::plan_comments::runs("cargo test"), request: None, custom: false };
                    app.session.tabs.push(sub::Tab { question: Some(question), ..tab.unwrap() });
                    app
                }, |app| app.card_rows.borrow().values().filter_map(|row| row.1).max()),
                ("the dashboard", || {
                    let (mut app, tx) = crate::dash_moves::dashboard();
                    crate::dash_moves::asking(&mut app, &tx, &["side"]);
                    app
                }, |app| app.dash_shown.borrow().as_ref().map(|shown| shown.2)),
                ("stop all", || {
                    let (mut app, _tx) = crate::plan_comments::app();
                    app.halting = Some(crate::stop_all::closing());
                    app
                }, |app| app.halting.as_ref()?.asked.get()),
                // (a question just gone, as each is noted when it goes)
                ("a question gone", || { let mut app = asked(); app.gone = Some(Instant::now()); app }, |app| app.gone),
                ("one answered elsewhere", || { let mut app = asked(); app.closed = Some(Instant::now()); app }, |app| app.closed),
            ];
            rows.extend(drawn.into_iter().map(|(name, open, clock)| (name, open(), clock)));
            for (name, kind, page) in crate::pages::asking() {
                let mut app = crate::plan_comments::app().0;
                app.page = Some((kind, page()));
                rows.push((name, app, |app| app.page.as_ref()?.1.clock()));
            }
            let mut early = Vec::new();
            for (name, mut app, clock) in rows {
                (app.cols, app.reading) = (140, 74);
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
                // a frame that takes a while to reach the screen
                let mut slow = |app: &mut App| {
                    if !app.dash { app.layout_thread(); }
                    t.draw(|f| { view::draw(app, f); std::thread::sleep(Duration::from_millis(200)); }).unwrap();
                    app.on_screen();
                };
                slow(&mut app);
                let since = clock(&app).unwrap_or_else(|| panic!("{name}: not drawn"));
                if since.elapsed() >= Duration::from_millis(100) { early.push((name, since.elapsed())); }
                // drawn again where it stands: it has stood since it was first seen
                slow(&mut app);
                assert_eq!(clock(&app), Some(since), "{name}");
            }
            assert!(early.is_empty(), "{early:?}");
        });
    }

    fn text(l: &Line) -> String { l.spans.iter().map(|s| s.content.as_ref()).collect() }

    #[test]
    fn a_subs_line_says_only_what_is_known() {
        let sub = |live: Option<(mux::Pane, Option<sub::Tab>)>| { let mut s = Sub::running(&running("tests", "", "").0, None); s.live = live; s };
        let failed = sub(Some(running("tests", "working", "")));
        assert_eq!(failed.now(|m| m == "box"), Now::Failed("box is offline".into()));
        let line = |s: &Sub, w| text(&sub_line(s, &s.now(|_| false), w));
        assert!(line(&failed, 80).ends_with("●\u{a0}tests · codex on box — running tests"));
        assert!(line(&failed, 38).ends_with("●\u{a0}tests · codex — running tests"), "its place gives way before what it does");
        assert!(line(&sub(None), 80).ends_with("○\u{a0}tests · codex — not running"));
        // a question asked once is not still asked by one that is gone
        let mut asked = sub(None);
        asked.news = Some(SubStanding::Asks { text: "Which?".into(), options: vec![] });
        assert_eq!(asked.now(|_| false), Now::Quiet("not running"));
    }

    #[test]
    fn a_subagents_thread_is_read_once_for_each_state_of_its_file() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let t = Turn { kind: "sub".into(), note: file.path().to_string_lossy().into(), status: "ok".into(), ..Default::default() };
        let first = thread_of(&t);
        assert!(std::rc::Rc::ptr_eq(&first, &thread_of(&t)));
        std::fs::write(file.path(), "{}\n").unwrap();
        assert!(!std::rc::Rc::ptr_eq(&first, &thread_of(&t)));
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

    #[test]
    fn two_replies_stand_in_boxes_of_one_width_from_edge_to_edge() {
        crate::plan_comments::alone("subs::tests::two_replies_stand_in_boxes_of_one_width_from_edge_to_edge", || {
            let (app, _tx) = crate::plan_comments::app();
            let sub = |name: &str, agent: &str| { let mut s = Sub::default(); (s.name, s.agent, s.key, s.compared) = (name.into(), agent.into(), name.into(), true); s };
            let (a, b) = (sub("save-claude", "claude"), sub("save-codex", "codex"));
            let long = "A reply of many words that has to wrap in its own box, 東京 in it, and ends with a list.\n\nhttps://example.com/a/very/long/address/that/no/box/here/can/hold/without/cutting/it\n\n東京の返事には空白がないので箱の幅で切らなければならないし二行目もそうである\n\n- one\n- two";
            let all = [(&a, Now::Replied(long.into())), (&b, Now::Replied("Short.".into()))];
            for width in [90, 91, 96, 123] {
                let (mut out, mut keys) = (Vec::new(), Vec::new());
                compare(&app, view::tests::content(), &all, width, &mut Page { out: &mut out, keys: &mut keys });
                let top = out.iter().position(|l| text(l).starts_with('╭')).unwrap();
                let end = out.iter().position(|l| text(l).starts_with('╰')).unwrap();
                assert!(end > top + 3);
                // where the bars of a row stand, in columns
                let bars = |l: &Line| { let s = text(l); s.char_indices().filter(|(_, c)| "╭╮│╰╯".contains(*c)).map(|(i, _)| Span::raw(&s[..i]).width()).collect::<Vec<_>>() };
                let half = (width - 2) / 2;
                for l in &out[top..=end] {
                    assert_eq!((l.width(), bars(l)), (width, vec![0, half - 1, width - half, width - 1]), "{width}: {}", text(l));
                }
            }
        });
    }

    #[test]
    fn agys_long_yeses_are_short_only_in_the_words_known() {
        let here = "Yes, and always allow in this conversation for commands that start with 'rm'";
        let saved = "Yes, and always allow for commands that start with 'rm -rf 'a b'' (Persist to settings.json)";
        assert_eq!(agy_says(here).as_deref(), Some("Yes, always in this thread: rm …"));
        assert_eq!(agy_says(saved).as_deref(), Some("Yes, always, saved in settings: rm -rf 'a b' …"));
        let cut = "Yes, and always allow in this conversation for commands that start with 'git show 4ec...'";
        assert_eq!(agy_says(cut).as_deref(), Some("Yes, always in this thread: git show 4ec …"));
        for other in ["Yes, run command", "No, cancel", "Yes, and always allow for commands that start with 'rm'", "Yes, and always allow in this conversation for commands that start with rm"] {
            assert_eq!(agy_says(other), None, "{other}");
        }
    }

    fn stood(app: &mut App) {
        app.card_rows.get_mut().values_mut().for_each(|at| at.1 = None);
    }

    // For the tests of what follows a press that build the rows without a terminal.
    fn press_shown(app: &mut App, key: &str) {
        app.card_drawn(key, 0);
        stood(app);
        app.open_row(key);
    }

    #[test]
    fn a_click_for_the_question_before_answers_nothing() {
        crate::plan_comments::alone("subs::tests::a_click_for_the_question_before_answers_nothing", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let question = |text: &str| sub::Question { asks: crate::types::Asks { prompt: Some("seen".into()), text: text.into(), options: vec!["Yes".into(), "No".into()], ..Default::default() }, request: None, custom: false };
            let (mut pane, tab) = running("docs", "asks", "");
            pane.parent = app.session.pane();
            app.sidebar.panes = vec![pane.clone()];
            // its state is news already, the row clicked is the one drawn before it
            app.session.tabs = vec![sub::Tab { question: Some(question("Delete the new log?")), ..tab.unwrap() }];
            app.sub_answer.insert(pane.id.clone(), (question("Delete the old log?").key(), 1));
            press_shown(&mut app, &format!("send|{}|{}|1", pane.id, question("Delete the old log?").key()));
            assert_eq!(app.session.note, CHANGED);
            assert!(app.sending_choice.is_empty());
        });
    }

    #[test]
    fn a_choice_made_for_the_question_before_is_not_sent_as_another() {
        crate::plan_comments::alone("subs::tests::a_choice_made_for_the_question_before_is_not_sent_as_another", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let question = |id: &str| sub::Question { asks: crate::types::Asks { prompt: Some(id.into()), text: "Delete the old log?".into(),
                options: vec!["Yes, delete it".into(), "Keep it".into()], selected: 1, ..Default::default() }, request: None, custom: false };
            let (mut pane, tab) = running("docs", "asks", "");
            pane.parent = app.session.pane();
            let mut s = Sub::running(&pane, None);
            s.live = Some((pane, Some(sub::Tab { question: Some(question("its call written")), ..tab.unwrap() })));
            let draw = |app: &App| {
                let (mut out, mut keys) = (Vec::new(), Vec::new());
                asks(app, &s, "Delete the old log?", 60, &mut Page { out: &mut out, keys: &mut keys });
                (out.iter().map(text).collect::<String>(), keys)
            };
            app.sub_answer.insert("%docs".into(), (question("as first drawn").key(), 2));
            app.sub_card = Some(("%docs".into(), 0));
            let (rows, keys) = draw(&app);
            assert!(rows.contains(CHANGED) && !keys.iter().any(|k| k.starts_with("send|")), "{rows} {keys:?}");
            // chosen in this one, it goes, and as chosen
            press_shown(&mut app, keys.iter().find(|k| k.starts_with("pick|") && k.ends_with("|2")).unwrap());
            let (rows, keys) = draw(&app);
            assert!(!rows.contains(CHANGED) && keys.iter().any(|k| k.starts_with("send|") && k.ends_with("|2")), "{rows} {keys:?}");
            // only what was chosen goes, never the sub's own mark
            let mark = format!("send|%docs|{}|1", question("its call written").key());
            app.sub_answer.clear();
            press_shown(&mut app, &mark);
            assert!(app.sending_choice.is_empty() && app.session.note == crate::CLICK_FIRST, "{}", app.session.note);
            press_shown(&mut app, keys.iter().find(|k| k.starts_with("pick|") && k.ends_with("|2")).unwrap());
            // its Send not drawn anew yet, still that of the yes
            app.session.note.clear();
            press_shown(&mut app, &mark);
            assert!(app.sending_choice.is_empty() && app.session.note == crate::CLICK_FIRST, "{}", app.session.note);
            // nor does a choice in another sub's card take this one's back
            press_shown(&mut app, "pick|%tests|5|1");
            app.sub_card = Some(("%docs".into(), 0));
            let (rows, keys) = draw(&app);
            assert!(!rows.contains(CHANGED) && keys.iter().any(|k| k.starts_with("send|") && k.ends_with("|2")), "{rows} {keys:?}");
        });
    }

    #[test]
    fn a_click_right_after_a_subs_card_moved_chooses_nothing() {
        crate::plan_comments::alone("subs::tests::a_click_right_after_a_subs_card_moved_chooses_nothing", || {
            let (mut app, _tx) = crate::plan_comments::app();
            // (its second choice takes two rows)
            let options = vec!["Yes".to_string(), format!("No, {}", "and always ask before a command like this ".repeat(3))];
            let question = |id: &str| sub::Question { asks: crate::types::Asks { prompt: Some(id.into()), options: options.clone(), ..crate::plan_comments::runs("npm test") }, request: None, custom: false };
            let (mut pane, tab) = running("docs", "asks", "");
            pane.parent = app.session.pane();
            app.sidebar.panes = vec![pane];
            let tab = tab.unwrap();
            let draw = |app: &mut App, id: &str| {
                app.session.tabs = vec![sub::Tab { question: Some(question(id)), ..tab.clone() }];
                (app.cols, app.reading) = (80, 74);
                app.layout_thread();
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 60)).unwrap();
                t.draw(|f| view::draw(app, f)).unwrap();
                t.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>()
            };
            assert!(draw(&mut app, "two").contains("Tab or click to answer"));
            assert!(app.folds.iter().filter(|(_, k)| k.starts_with("pick|") && k.ends_with("|2")).count() > 1);
            // Reading the thread, Enter and o on a fresh choice must wait too.
            use ratatui::crossterm::event::KeyCode;
            for key in [KeyCode::Enter, KeyCode::Char('o')] {
                let at = app.folds.iter().find(|(_, k)| k.starts_with("pick|")).unwrap().0;
                app.nav = Some(crate::nav::Nav::at_end(at + 1));
                app.key(key.into());
                assert!(app.sub_answer.is_empty() && app.session.note == crate::CARD_MOVED, "{key:?}");
                app.nav = None;
            }
            // a click right after the card moved was meant for what stood there before
            let row = |app: &App, of: &str| crate::Hit::Row(view::row_id(app.folds.iter().map(|(_, k)| k).find(|k| k.starts_with(of) && k.ends_with("|2")).unwrap()));
            app.card_rows.borrow_mut().values_mut().for_each(|at| *at = (at.0 + 3, None));
            draw(&mut app, "two");
            let hit = row(&app, "pick|");
            crate::plan_comments::click(&mut app, hit);
            assert!(app.session.note == crate::CARD_MOVED && app.sub_answer.get("%docs").is_none_or(|(of, _)| *of != question("two").key()));
            // enter after it is the card's, and sends nothing
            app.input.set("my draft");
            app.key(ratatui::crossterm::event::KeyCode::Enter.into());
            assert!(app.input.text == "my draft" && app.session.pending.is_none() && app.sending_choice.is_empty(), "{}", app.session.note);
            app.input.clear();
            stood(&mut app);
            // drawn again where it stands: not moved, however many rows a choice has
            draw(&mut app, "two");
            let hit = row(&app, "pick|");
            crate::plan_comments::click(&mut app, hit);
            assert_eq!(app.sub_answer.get("%docs"), Some(&(question("two").key(), 2)));
            // the thread's own question takes the card's place and goes: back where it stood, with its mark, the card has
            // only just come, and a click at once on Send sends nothing
            draw(&mut app, "two");
            stood(&mut app);
            app.session.state.asks = Some(crate::plan_comments::runs("ls"));
            app.session.dirty = true;
            draw(&mut app, "two");
            app.session.state.asks = None;
            app.session.dirty = true;
            draw(&mut app, "two");
            let hit = row(&app, "send|");
            crate::plan_comments::click(&mut app, hit);
            assert!(app.session.note == crate::CARD_MOVED && app.sending_choice.is_empty(), "{} {:?}", app.session.note, app.sending_choice);
        });
    }

    #[test]
    fn a_subs_card_takes_keys_after_tab_and_sends_only_what_was_chosen_in_it() {
        crate::plan_comments::alone("subs::tests::a_subs_card_takes_keys_after_tab_and_sends_only_what_was_chosen_in_it", || {
            use ratatui::crossterm::event::KeyCode;
            let (mut app, tx) = crate::plan_comments::app();
            let question = |id: &str| sub::Question { asks: crate::types::Asks { prompt: Some(id.into()), ..crate::plan_comments::runs("npm test") }, request: None, custom: false };
            let (mut pane, tab) = running("docs", "asks", "");
            pane.parent = app.session.pane();
            app.sidebar.panes = vec![pane];
            let tab = tab.unwrap();
            let draw = |app: &mut App, id: &str| {
                app.session.tabs = vec![sub::Tab { question: Some(question(id)), ..tab.clone() }];
                (app.cols, app.reading) = (80, 74);
                app.layout_thread();
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 60)).unwrap();
                t.draw(|f| view::draw(app, f)).unwrap();
                t.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>()
            };
            assert!(draw(&mut app, "one").contains("Tab or click to answer"));
            // a number is the message box's till the card has the keys
            app.key(KeyCode::Char('2').into());
            assert!(app.input.text == "2" && app.sub_answer.is_empty());
            app.input.clear();
            app.key(KeyCode::Tab.into());
            assert!(draw(&mut app, "one").contains("Nothing picked yet"));
            // the sub's own mark is no choice of yours
            app.key(KeyCode::Enter.into());
            assert!(app.sending_choice.is_empty() && draw(&mut app, "one").contains(crate::CHOOSE));
            // the keys given back, the card says again how it gets them
            app.key(KeyCode::Esc.into());
            assert!(draw(&mut app, "one").contains("Tab or click"));
            stood(&mut app);
            app.key(KeyCode::Tab.into());
            app.key(KeyCode::Char('2').into());
            assert_eq!(app.sub_answer.get("%docs"), Some(&(question("one").key(), 2)));
            // its button is still drawn for the yes: enter in the same moment sends neither
            app.key(KeyCode::Enter.into());
            assert!(app.sending_choice.is_empty());
            assert!(draw(&mut app, "one").contains(SEND));
            // the thread asks as well: enter meant for the sub is no answer to that
            crate::plan_comments::drawn(&mut app, crate::plan_comments::runs("rm -rf build"));
            for _ in 0..3 { app.key(KeyCode::Enter.into()); }
            assert!(!app.question.sending && app.sending_choice.is_empty());
            app.session.state.asks = None;
            app.key(KeyCode::Tab.into());
            // another question in its place: a number and enter pressed for the one before choose nothing in it and send nothing
            let seen = draw(&mut app, "two");
            assert!(seen.contains(CHANGED) && !seen.contains(SEND), "{seen}");
            app.key(KeyCode::Char('1').into());
            app.key(KeyCode::Enter.into());
            assert!(app.sending_choice.is_empty() && app.sub_answer.get("%docs").is_none_or(|(of, _)| *of != question("two").key()));
            // chosen in this one and drawn: enter sends it, and the card keeps the keys, so a second enter is no draft's
            stood(&mut app);
            app.key(KeyCode::Down.into());
            draw(&mut app, "two");
            app.input.set("half written");
            // Send itself is new, even where the choice has stood a while. A remapped submit waits too.
            app.keys = crate::keys::Keys::from("[questions]\nsubmit=['s', 'enter']").0;
            app.key(KeyCode::Char('s').into());
            assert!(app.sending_choice.is_empty() && app.session.note == crate::CARD_MOVED, "{}", app.session.note);
            stood(&mut app);
            app.key(KeyCode::Enter.into());
            assert!(app.sending_choice.contains("%docs"), "{}", app.session.note);
            app.key(KeyCode::Enter.into());
            assert!(app.input.text == "half written" && app.session.pending.is_none());
            // it came back, whatever it says: enter alone sends it no second time
            crate::plan_comments::hear(&mut app, &tx, mallee::session::Msg::InboxAnswered("%docs".into(), Err("The menu moved. Check the selected option.".into())));
            for _ in 0..3 {
                draw(&mut app, "two");
                app.key(KeyCode::Enter.into());
                assert!(app.sending_choice.is_empty() && app.input.text == "half written", "{}", app.session.note);
            }
            // the question gone: a number and enter meant for it are no message to the agent
            app.input.clear();
            let tabs = std::mem::take(&mut app.session.tabs);
            app.layout_thread();
            app.key(KeyCode::Char('2').into());
            app.key(KeyCode::Enter.into());
            assert!(app.input.text.is_empty() && app.session.pending.is_none(), "{}", app.input.text);
            // nor is Enter held, with a draft in the box, till Esc gives the keys back
            app.input.set("my draft");
            for _ in 0..5 { app.key(KeyCode::Enter.into()); }
            assert!(app.input.text == "my draft" && app.session.pending.is_none() && app.session.note == crate::CARD_GONE);
            // (said while the agent works, too)
            app.session.busy = true;
            let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 60)).unwrap();
            t.draw(|f| view::draw(&mut app, f)).unwrap();
            let seen = t.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>();
            assert!(app.session.working() && seen.contains("That question is gone"), "{seen}");
            app.session.busy = false;
            app.key(KeyCode::Tab.into());
            app.key(KeyCode::Enter.into());
            assert!(app.input.text == "my draft" && app.session.pending.is_none());
            app.key(KeyCode::Esc.into());
            assert!(app.sub_card.is_none() && app.input.text == "my draft" && app.session.note.is_empty());
            app.input.clear();
            app.session.tabs = tabs;
            app.sending_choice.clear();
            draw(&mut app, "two");
            app.key(KeyCode::Tab.into());
            // letters are the message box's again, and enter after them no answer
            app.key(KeyCode::Char('n').into());
            assert!(app.sub_card.is_none() && app.input.text == "n");
            // vim's keys on the draft: Tab gives them to the card all the same
            app.sending_choice.clear();
            draw(&mut app, "three");
            stood(&mut app);
            app.vim = true;
            app.key(KeyCode::Tab.into());
            assert!(app.sub_card.is_some() && !app.vim);
            app.key(KeyCode::Char('1').into());
            app.key(KeyCode::Enter.into());
            assert!(app.input.text == "n" && app.session.pending.is_none(), "{}", app.session.note);
            app.sending_choice.clear();
            // and a choice clicked has them, as the card says
            draw(&mut app, "three");
            stood(&mut app);
            app.vim = true;
            app.open_row(&format!("pick|%docs|{}|2", question("three").key()));
            draw(&mut app, "three");
            stood(&mut app);
            app.key(KeyCode::Enter.into());
            assert!(app.input.text == "n" && app.sending_choice.contains("%docs"), "{}", app.session.note);
            // its thread can't be opened (a message waits here): Enter again is still not the draft's
            app.sending_choice.clear();
            draw(&mut app, "three");
            app.open_row(&format!("pick|%docs|{}|2", question("three").key()));
            draw(&mut app, "three");
            app.sub_sends.borrow_mut().clear();
            app.session.queue.push("waits".to_string().into());
            for _ in 0..2 { app.key(KeyCode::Enter.into()); }
            assert!(app.input.text == "n" && app.session.pending.is_none() && app.sub_card.is_some() && app.sending_choice.is_empty(), "{}", app.session.note);
            app.session.queue.clear();
            // nor after reading on, nor after a Send clicked with nothing chosen
            app.key(KeyCode::PageUp.into());
            assert!(app.sub_card.is_some());
            app.scroll = 0;
            (app.sub_card, app.vim) = (None, true);
            app.sub_answer.clear();
            app.open_row(&format!("send|%docs|{}|2", question("three").key()));
            app.key(KeyCode::Enter.into());
            assert!(app.input.text == "n" && app.session.pending.is_none() && app.sending_choice.is_empty(), "{}", app.session.note);
            // nor after a key the card has no use for: it stays with the card, and the draft as it was
            app.sub_answer.clear();
            for key in [KeyCode::Right, KeyCode::Left, KeyCode::Home, KeyCode::End, KeyCode::Backspace, KeyCode::Delete, KeyCode::Char('7')] {
                app.key(key.into());
                app.key(KeyCode::Enter.into());
                assert!(app.sub_card.is_some() && app.input.text == "n" && app.session.pending.is_none() && app.sending_choice.is_empty(), "{key:?} {}", app.session.note);
            }
            // nor does a command begun in the box take that Enter for its menu, nor Tab, a number and Enter
            app.sending_choice.clear();
            app.input.set("/comp");
            (app.sub_card, app.scroll) = (None, 0);
            app.sub_answer.clear();
            draw(&mut app, "four");
            stood(&mut app);
            app.key(KeyCode::Tab.into());
            app.key(KeyCode::Char('2').into());
            app.key(KeyCode::Enter.into());
            assert!(app.input.text == "/comp" && app.session.pending.is_none(), "{} {}", app.input.text, app.session.note);
            app.sending_choice.clear();
            app.open_row(&format!("pick|%docs|{}|2", question("four").key()));
            draw(&mut app, "four");
            stood(&mut app);
            app.key(KeyCode::Enter.into());
            assert!(app.input.text == "/comp" && app.sending_choice.contains("%docs"), "{}", app.session.note);
            // two clicks at a choice's end, where its send stood before the keys were given back: the first picks, the second sends nothing
            app.sending_choice.clear();
            app.sub_answer.clear();
            app.session.note.clear();
            draw(&mut app, "five");
            stood(&mut app);
            let key = |of: &str| crate::Hit::Row(view::row_id(&format!("{of}|%docs|{}|1", question("five").key())));
            app.open_row(&format!("pick|%docs|{}|1", question("five").key()));
            draw(&mut app, "five");
            app.key(KeyCode::Esc.into());
            draw(&mut app, "five");
            stood(&mut app);
            crate::plan_comments::click(&mut app, key("pick"));
            draw(&mut app, "five");
            crate::plan_comments::click(&mut app, key("send"));
            assert!(app.sending_choice.is_empty() && app.session.note == crate::CARD_MOVED, "{}", app.session.note);
        });
    }

    #[test]
    fn the_next_question_does_not_say_that_nothing_went_while_an_answer_is_on_its_way() {
        crate::plan_comments::alone("subs::tests::the_next_question_does_not_say_that_nothing_went_while_an_answer_is_on_its_way", || {
            let (mut app, tx) = crate::plan_comments::app();
            let question = |id: &str| sub::Question { asks: crate::types::Asks { prompt: Some(id.into()), ..crate::plan_comments::runs("npm test") }, request: None, custom: false };
            let (mut pane, tab) = running("docs", "asks", "");
            pane.parent = app.session.pane();
            app.sidebar.panes = vec![pane];
            // the same words asked again, before the answer to the first is known to have arrived
            app.session.tabs = vec![sub::Tab { question: Some(question("two")), ..tab.unwrap() }];
            let first = question("one").key();
            app.sub_answer.insert("%docs".into(), (first, 2));
            app.sub_changed.insert("%docs".into(), first);
            app.sending_choice.insert("%docs".into());
            let rows = |app: &mut App| { (app.cols, app.reading) = (80, 74); app.layout_thread(); view::plain(&app.shown).join("\n") };
            let seen = rows(&mut app);
            assert!(seen.contains("Sending…") && !seen.contains(CHANGED), "{seen}");
            // refused: then it is true
            crate::plan_comments::hear(&mut app, &tx, mallee::session::Msg::InboxAnswered("%docs".into(), Err(sub::CHANGED.into())));
            assert_eq!(app.session.note, sub::CHANGED);
            let seen = rows(&mut app);
            assert!(seen.contains(CHANGED), "{seen}");
            // it went, and its task didn't yet: no doubt about the answer, and no "Nothing was sent"
            let left = format!("{} Its task was not sent yet.", sub::ANSWER_WENT);
            crate::plan_comments::hear(&mut app, &tx, mallee::session::Msg::InboxAnswered("%docs".into(), Err(left)));
            assert_eq!(app.session.note, "Your answer went. Its task was not sent yet.");
        });
    }

    #[test]
    fn a_subs_question_stands_still_while_the_agent_writes_its_reply() {
        crate::plan_comments::alone("subs::tests::a_subs_question_stands_still_while_the_agent_writes_its_reply", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let question = sub::Question { asks: crate::plan_comments::runs("npm test"), request: None, custom: false };
            let (mut pane, tab) = running("docs", "asks", "");
            pane.parent = app.session.pane();
            app.sidebar.panes = vec![pane];
            app.session.tabs = vec![sub::Tab { question: Some(question.clone()), ..tab.unwrap() }];
            app.session.sub_waits.insert("%docs".into(), std::time::Instant::now() - std::time::Duration::from_secs(75));
            app.session.busy = true;
            let no = crate::Hit::Row(view::row_id(&format!("pick|%docs|{}|2", question.key())));
            let mut at = |lines: usize| {
                app.session.state.live.writing = (0..lines).map(|n| format!("- line {n}\n")).collect();
                (app.cols, app.reading) = (80, 74);
                app.layout_thread();
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 40)).unwrap();
                t.draw(|f| view::draw(&mut app, f)).unwrap();
                let screen = t.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>();
                assert!(screen.contains(&format!("line {}", lines - 1)));
                assert_eq!(screen.matches("docs asks · 1 min").count(), 1, "{screen}");
                app.hits.borrow().iter().find(|(_, h)| *h == no).map(|(r, _)| r.y)
            };
            let first = at(60);
            assert!(first.is_some() && at(61) == first && at(120) == first, "{first:?}");
        });
    }

    /// agy draws its box again and again, on a tmux that counts that, and nobody knows which call it is about.
    #[test]
    fn a_choice_for_an_agy_that_draws_on_stands_and_answers_one_question() {
        use std::{os::unix::fs::PermissionsExt, process::Command, time::Duration};
        let Some(dir) = std::env::var_os("MALLEE_TEST_COUNTED").map(std::path::PathBuf::from) else {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().canonicalize().unwrap();
            let real = Command::new("sh").args(["-c", "command -v tmux"]).output().unwrap().stdout;
            // a number that grows with each look in place of the counter, and no client kept, which would ask past this
            std::fs::write(dir.join("tmux"), format!("#!/bin/sh\nfor a do\n  shift\n  [ \"$a\" = -C ] && exit 1\n  b=${{a%'#{{pane_output_generation}}'}}\n  [ \"$b\" = \"$a\" ] || {{ echo >> '{0}/looks'; b=$b$(($(wc -l < '{0}/looks'))); }}\n  set -- \"$@\" \"$b\"\ndone\nexec '{1}' \"$@\"\n",
                dir.display(), String::from_utf8(real).unwrap().trim())).unwrap();
            std::fs::set_permissions(dir.join("tmux"), std::fs::Permissions::from_mode(0o700)).unwrap();
            let out = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env("MALLEE_TEST_COUNTED", &dir).env("HOME", &dir).env("XDG_CONFIG_HOME", dir.join("config")).env("XDG_DATA_HOME", dir.join("data"))
                .env("MALLEE_MUX_TMUX_SOCKET", dir.join("mux")).env("PATH", format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()))
                .env_remove("TMUX").env_remove("TMUX_PANE").env_remove("MALLEE_MUX").current_dir(&dir).output().unwrap();
            let _ = Command::new("tmux").arg("-S").arg(dir.join("mux")).arg("kill-server").output();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        };
        // each key it is sent is written down, and the same box stands there again at once
        std::fs::write(dir.join("agy.py"), r#"import os, select, tty
rows = ["Command", "─" * 118, "", "Requesting permission for:", "   rm -rf build", "", "Run this command?", "> 1. Yes, run command",
        "  2. Yes, and always allow in this conversation for commands that start with 'rm'", "  3. Yes, and always allow for commands that start with 'rm' (Persist to settings.json)",
        "  4. No, cancel", "", "  ↑/↓ Navigate · tab Amend · ctrl+g edit/expand command", "esc to cancel"]
tty.setraw(0)
while True:
    os.write(1, ("\033[2J\033[H" + "\r\n".join(rows)).encode())
    if select.select([0], [], [], .5)[0]:
        with open("typed", "ab") as out: out.write(os.read(0, 1))
"#).unwrap();
        let id = &mallee::tmux::run(&["new-session", "-d", "-x", "130", "-y", "24", "-P", "-F", "#{pane_id}", "-n", "agy", "-c", dir.to_str().unwrap(), "exec python3 agy.py"]).unwrap().trim().to_string();
        let (mut app, tx) = crate::plan_comments::app();
        app.session.tx = tx;
        for (k, v) in [("agent", "agy"), ("parent", app.session.pane().as_str()), ("name", "docs")] { mux::tag(id, k, v); }
        let typed = || std::fs::read_to_string(dir.join("typed")).unwrap_or_default();
        // what it asks now, read as its watcher does, and its card: the rows and what they do
        let read = |app: &mut App| {
            let pane = mux::all_panes().into_iter().find(|p| p.id == *id).unwrap();
            let question = (0..50).find_map(|_| sub::observe(&pane).1.or_else(|| { std::thread::sleep(Duration::from_millis(100)); None }));
            assert!(question.is_some(), "{}", mux::capture(id));
            app.sidebar.panes = vec![pane.clone()];
            app.session.tabs = vec![sub::Tab { pane: id.clone(), agent: "agy".into(), name: "docs".into(), state: "asks", question, ..Default::default() }];
            let mut s = Sub::running(&pane, None);
            s.live = Some((pane, app.session.tabs.first().cloned()));
            let (mut out, mut keys) = (Vec::new(), Vec::new());
            asks(app, &s, "", 100, &mut Page { out: &mut out, keys: &mut keys });
            (out.iter().map(text).collect::<Vec<_>>().join("\n"), keys)
        };
        // (one answer looks at tmux many times, and a machine at work takes its time for each: this only ends one that hangs)
        let send = |app: &mut App, key: &str| {
            press_shown(app, key);
            for _ in 0..1200 {
                if app.sending_choice.is_empty() { return app.session.note.clone(); }
                std::thread::sleep(Duration::from_millis(50));
                app.drain();
            }
            panic!("no word of the answer in a minute");
        };

        let (rows, keys) = read(&mut app);
        press_shown(&mut app, keys.iter().find(|k| k.starts_with("pick|") && k.ends_with("|4")).unwrap_or_else(|| panic!("no choice to take in\n{rows}")));
        let mut key = String::new();
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(600));
            let (rows, keys) = read(&mut app);
            key = keys.into_iter().find(|k| k.starts_with("send|") && k.ends_with("|4")).unwrap_or_else(|| panic!("the choice fell back in\n{rows}"));
        }
        let said = send(&mut app, &key);
        assert_eq!(typed(), "4", "{said}");
        // it went, though the same words stand there again: the card doesn't say that nothing did
        assert!(!app.sub_answer.contains_key(id), "{said}");
        // (as if chosen still: it is the question's id that refuses it)
        let asked = |key: &str| key.split('|').nth(2).unwrap().parse::<u64>().unwrap();
        app.sub_answer.insert(id.clone(), (asked(&key), 4));
        // Send again on the card as it was drawn, before the next question is read, and after
        let said = send(&mut app, &key);
        assert_eq!(typed(), "4", "the next question was answered: {said}");
        assert!(said.contains("question changed"), "{said}");
        let (rows, keys) = read(&mut app);
        assert!(rows.contains(CHANGED) && !keys.iter().any(|k| k.starts_with("send|")), "{rows} {keys:?}");
        assert_eq!(send(&mut app, &key), CHANGED);
        assert_eq!(typed(), "4");

        // a yes, after eight answers in the same words: the next box stands there with its mark on yes as well, and gets nothing
        // (held while the same words stand there, for nobody knows whether they are new; then a reader saw them gone)
        assert!(!mux::tagged(id, "tried").is_empty());
        mux::untag(id, "tried");
        mux::tag(id, "answered", &[mux::tagged(id, "answered").as_str(); 8].join(" "));
        let (rows, keys) = read(&mut app);
        press_shown(&mut app, keys.iter().find(|k| k.starts_with("pick|") && k.ends_with("|1")).unwrap_or_else(|| panic!("no choice to take in\n{rows}")));
        let (rows, keys) = read(&mut app);
        let key = keys.into_iter().find(|k| k.starts_with("send|") && k.ends_with("|1")).unwrap_or_else(|| panic!("the choice fell back in\n{rows}"));
        let said = send(&mut app, &key);
        assert_eq!(typed(), "4\r", "the choice marked takes one Enter, and no more goes: {said}");
        app.sub_answer.insert(id.clone(), (asked(&key), 1));
        let said = send(&mut app, &key);
        assert_eq!(typed(), "4\r", "the next question was answered: {said}");
        let (rows, keys) = read(&mut app);
        assert!(rows.contains(CHANGED) && !keys.iter().any(|k| k.starts_with("send|")), "{rows} {keys:?}");
    }

    #[test]
    fn a_subs_long_question_is_cut_over_its_choices_and_a_yes_waits_for_all_of_it() {
        crate::plan_comments::alone("subs::tests::a_subs_long_question_is_cut_over_its_choices_and_a_yes_waits_for_all_of_it", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let command: Vec<String> = (1..=40).map(|n| format!("   rm -rf build/part-{n:02}")).collect();
            let question = sub::Question { asks: crate::types::Asks { prompt: Some("seen".into()), text: format!("Bash command\n{}\nDo you want to proceed?", command.join("\n")),
                options: vec!["Yes".into(), "No".into()], ..Default::default() }, request: None, custom: false };
            let (mut pane, tab) = running("docs", "asks", "");
            pane.parent = app.session.pane();
            let mut s = Sub::running(&pane, None);
            s.live = Some((pane, Some(sub::Tab { question: Some(question.clone()), ..tab.unwrap() })));
            let draw = |app: &App| {
                let (mut out, mut keys) = (Vec::new(), Vec::new());
                asks(app, &s, &question.asks.text, 60, &mut Page { out: &mut out, keys: &mut keys });
                (out.iter().map(text).collect::<Vec<_>>(), keys)
            };
            let (rows, keys) = draw(&app);
            assert!(rows.len() <= 14, "{rows:#?}");
            let more = rows.iter().position(|r| r.contains("37 more lines · Show all")).unwrap();
            assert!(rows[more + 2].contains("1 Yes"));
            assert!(rows.iter().any(|r| r.contains("a yes needs all of it shown")) && !keys.iter().any(|k| k.starts_with("send|")));
            // a yes only opens it, the no can be sent as it is
            app.sub_card = Some(("%docs".into(), question.key()));
            app.sub_answer.insert("%docs".into(), (question.key(), 1));
            let (rows, end) = draw(&app);
            assert!(rows.iter().any(|r| r.contains("1 Yes") && r.contains(OPEN)) && end.iter().any(|k| k == "tab|%docs") && !end.iter().any(|k| k.starts_with("send|")));
            app.sub_answer.insert("%docs".into(), (question.key(), 2));
            assert!(draw(&app).1.iter().any(|k| k.starts_with("send|") && k.ends_with("|2")));
            app.sub_answer.clear();
            app.open_row(keys.iter().find(|k| k.starts_with("ask|")).unwrap());
            let (rows, keys) = draw(&app);
            assert!(rows.iter().any(|r| r.contains("part-40")) && !rows.iter().any(|r| r.contains("more lines")));
            assert!(!keys.iter().any(|k| k.starts_with("send|") || k == "tab|%docs"));
            // opened it is for reading: its last rows alone may be in view
            app.sub_answer.insert("%docs".into(), (question.key(), 1));
            let keys = draw(&app).1;
            assert!(keys.iter().any(|k| k == "tab|%docs") && !keys.iter().any(|k| k.starts_with("send|")));
        });
    }

    #[test]
    fn what_only_a_subs_terminal_answers_opens_it_also_on_another_machine() {
        crate::plan_comments::alone("subs::tests::what_only_a_subs_terminal_answers_opens_it_also_on_another_machine", || {
            let (mut app, _tx) = crate::plan_comments::app();
            // an edit whose box shows only its name
            let asked = crate::types::Asks { drawn: String::new(), across: true, ..crate::plan_comments::runs("ls") };
            for machine in ["", "box"] {
                for (request, does) in [(None, "tab|%docs"), (Some("r1".to_string()), "send|%docs")] {
                    let question = sub::Question { asks: asked.clone(), request, custom: false };
                    let (mut pane, tab) = running("docs", "asks", "");
                    (pane.parent, pane.machine) = (app.session.pane(), machine.into());
                    let mut s = Sub::running(&pane, None);
                    s.live = Some((pane, Some(sub::Tab { question: Some(question.clone()), ..tab.unwrap() })));
                    app.sub_answer.insert("%docs".into(), (question.key(), 1));
                    app.sub_card = Some(("%docs".into(), question.key()));
                    let (mut out, mut keys) = (Vec::new(), Vec::new());
                    asks(&app, &s, &asked.text, 60, &mut Page { out: &mut out, keys: &mut keys });
                    let button = keys.iter().rfind(|k| k.starts_with("tab|") || k.starts_with("send|")).unwrap();
                    assert!(button.starts_with(does), "{machine}: {button}");
                }
            }
        });
    }

    #[test]
    fn a_subs_yes_goes_from_the_thread_only_with_its_question_in_view() {
        crate::plan_comments::alone("subs::tests::a_subs_yes_goes_from_the_thread_only_with_its_question_in_view", || {
            // the button as drawn at 80 columns and this height, with its key
            let under = |over: &dyn Fn(&mut App), command: &str, n: u64, h: u16| {
                let (mut app, _tx) = crate::plan_comments::app();
                let question = sub::Question { asks: crate::plan_comments::runs(command), request: None, custom: false };
                let (mut pane, tab) = running("docs", "asks", "");
                pane.parent = app.session.pane();
                app.sidebar.panes = vec![pane];
                app.session.tabs = vec![sub::Tab { question: Some(question.clone()), ..tab.unwrap() }];
                app.sub_answer.insert("%docs".into(), (question.key(), n));
                app.sub_card = Some(("%docs".into(), question.key()));
                (app.cols, app.reading) = (80, 74);
                // (the heights below are Chat's)
                app.layout.mode = crate::tui::Mode::Chat;
                app.layout_thread();
                over(&mut app);
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, h)).unwrap();
                t.draw(|f| view::draw(&mut app, f)).unwrap();
                let rows: String = t.backend().buffer().content.iter().map(|c| c.symbol()).collect();
                if let Some((i, _)) = app.folds.iter().find(|(_, k)| k.starts_with("send|")) {
                    let (send, opens) = (&app.shown[*i], super::opens(&app.shown[*i]));
                    assert!(super::asked(send) && super::asked(&opens) && opens.width() == send.width(), "{send:?} {opens:?}");
                }
                // Time as Open must not count towards the wait for Send on this same row.
                if rows.contains(OPEN) { assert!(!app.card_seen.borrow().iter().any(|k| k.starts_with("send|")), "{h} {rows}"); }
                // its own line may go into it too: the button is the last
                let key = app.folds.iter().map(|(_, k)| k).rfind(|k| k.starts_with("send|") || k.starts_with("tab|%docs")).map(|k| app.drawn_key(k)).unwrap_or_default();
                (rows, key.split('|').next().unwrap_or_default().to_owned())
            };
            let long = (1..=40).map(|n| format!("rm -rf build/part-{n:02}")).collect::<Vec<_>>().join("\n");
            for (command, n, h, says, does) in [("rm -rf ~", 1, 60, SEND, "send"), ("rm -rf ~", 1, 14, OPEN, "tab"),
                ("rm -rf ~", 2, 14, SEND, "send"), (&long, 1, 24, OPEN, "tab"), (&long, 1, 60, OPEN, "tab"), (&long, 2, 24, SEND, "send")] {
                let (rows, key) = under(&|_| (), command, n, h);
                assert!(rows.contains(says) && key == does, "{n} at {h}: {key} {rows}");
            }
            // cut, a yes says why it only opens; a no needs no reason
            for (n, says) in [(1, true), (2, false)] {
                assert_eq!(under(&|_| (), &long, n, 60).0.contains("A yes needs all of it shown"), says, "{n}");
            }
            // another sub that asks has its row over the message box, but not where the card is whole only without it
            let another = |a: &mut App| {
                let (_, tab) = running("tests", "asks", "Which first?");
                a.session.tabs.insert(0, sub::Tab::default());
                a.session.tabs.push(tab.unwrap());
            };
            let mut gave_way = false;
            for h in 12..40 {
                let (alone, _) = under(&|_| (), "rm -rf ~", 1, h);
                let (rows, key) = under(&another, "rm -rf ~", 1, h);
                assert_eq!(rows.contains(SEND), alone.contains(SEND), "{h}: {rows}");
                assert!(!rows.contains(SEND) || key == "send", "{h}: {key}");
                gave_way |= rows.contains(SEND) && !rows.contains("Which first?");
                assert!(h < 39 || rows.contains("Which first?"), "{rows}");
            }
            assert!(gave_way);
            // Canvas, the layout where nobody chose: cut, a yes only opens there too
            let (rows, key) = under(&|a: &mut App| { a.layout.mode = crate::tui::Mode::Canvas; a.layout_thread(); }, &long, 1, 24);
            assert!(rows.contains(OPEN) && !rows.contains(SEND) && key == "tab", "{key} {rows}");
            // scrolled, a yes goes only with the card's last row in view as well as its first
            let mut seen = [false; 2];
            for scroll in 0..14 {
                let (rows, key) = under(&|a: &mut App| {
                    a.session.live.insert(1, Box::new(Turn { n: 1, kind: "said".into(), text: "a line\n\n".repeat(60), ..Default::default() }));
                    a.layout_thread();
                    a.scroll = scroll;
                }, "rm -rf ~", 1, 40);
                let whole = rows.contains("docs asks ·") && rows.contains("message box");
                assert!(!rows.contains(SEND) || whole && key == "send", "{scroll}: {key} {rows}");
                seen = [seen[0] || rows.contains(SEND), seen[1] || rows.contains(OPEN)];
            }
            assert_eq!(seen, [true; 2]);
            // first drawn with something over it: a click on what is left of its Send opens the sub's thread
            let overs: [(&str, fn(&mut App)); 2] = [("the agents' panel", |a| a.overlay = crate::Overlay::Subs), ("a long note", |a| a.session.note = "one\ntwo\nthree".into())];
            for (name, over) in overs { assert_eq!(under(&over, "rm -rf ~", 1, 60).1, "tab", "{name}"); }
        });
    }

    #[test]
    fn a_claude_subs_plan_is_answered_in_its_own_thread() {
        crate::plan_comments::alone("subs::tests::a_claude_subs_plan_is_answered_in_its_own_thread", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let question = sub::Question { asks: crate::plan_comments::claudes_plan(), request: None, custom: false };
            let (pane, tab) = running("docs", "asks", "");
            app.sidebar.panes = vec![mux::Pane { parent: app.session.pane(), agent: "claude".into(), ..pane }];
            app.session.tabs = vec![sub::Tab { question: Some(question.clone()), agent: "claude".into(), ..tab.unwrap() }];
            app.sub_answer.insert("%docs".into(), (question.key(), 1));
            app.sub_card = Some(("%docs".into(), question.key()));
            (app.cols, app.reading) = (80, 74);
            app.layout_thread();
            let thread = view::plain(&app.shown).join("\n");
            assert!(thread.contains("Open docs to answer"), "{thread}");
            assert!(!app.folds.iter().any(|(_, k)| k.starts_with("pick|") || k.starts_with("send|")), "{:?}", app.folds);
        });
    }

    /// A yes is chosen and its Send stands there, then the panel opens over the thread.
    #[test]
    fn nothing_of_a_subs_card_is_pressed_beside_the_panel() {
        crate::plan_comments::alone("subs::tests::nothing_of_a_subs_card_is_pressed_beside_the_panel", || {
            use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
            let (mut app, _tx) = crate::plan_comments::app();
            let question = sub::Question { asks: crate::plan_comments::runs("rm -rf ~"), request: None, custom: false };
            let (mut pane, tab) = running("docs", "asks", "");
            pane.parent = app.session.pane();
            app.sidebar.panes = vec![pane];
            app.session.tabs = vec![sub::Tab { question: Some(question.clone()), ..tab.unwrap() }];
            app.sub_answer.insert("%docs".into(), (question.key(), 1));
            // (its Send stands there only while the card has the keys)
            app.sub_card = Some(("%docs".into(), question.key()));
            // no sidebar at either side: a plan has one of its own
            (app.left, app.plan_closed) = (false, app.session.plan().map(|p| p.key()));
            app.session.live.insert(1, Box::new(Turn { n: 1, kind: "said".into(), text: "a line\n\n".repeat(60), ..Default::default() }));
            app.input.set("keep my draft");
            (app.cols, app.reading) = (140, 74);
            app.layout_thread();
            let draw = |app: &mut App| {
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
                t.draw(|f| view::draw(app, f)).unwrap();
                t.backend().buffer().clone()
            };
            let of_the_card = |app: &App, of: &str| {
                let ids: Vec<_> = app.folds.iter().map(|(_, k)| k).filter(|k| k.starts_with(of)).map(|k| crate::Hit::Row(view::row_id(k))).collect();
                app.hits.borrow().iter().find(|(_, h)| ids.contains(h)).map(|(r, _)| *r)
            };
            draw(&mut app);
            let (pick, send) = (of_the_card(&app, "pick|").expect("its choices"), of_the_card(&app, "send|").expect("its Send"));
            assert!(!app.sub_sends.borrow().is_empty(), "a click there would send the yes");
            let opens = |app: &mut App| {
                app.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
                assert!(app.overlay == crate::Overlay::Ribbon, "{}", app.session.note);
                let screen = draw(app);
                let end = (0..40).rev().find(|&y| screen[(22, y)].symbol() == "╰").expect("the box in the middle");
                // (the card is drawn there: else nothing could be pressed anyway)
                let row = |y: u16| (0..140).map(|x| screen[(x, y)].symbol()).collect::<String>();
                assert!((end + 1..36).any(|y| row(y).contains(SEND)), "its Send isn't under the box");
                end
            };
            let end = opens(&mut app);
            assert!(end < send.y, "its Send stands under the box: {end} {send:?}");
            assert!(!app.hits.borrow().iter().any(|(_, h)| matches!(h, crate::Hit::Row(_) | crate::Hit::Fold)));
            app.key(KeyCode::Esc.into());
            for (x, y) in [pick.x + 2, send.x + 1].into_iter().flat_map(|x| (end + 1..36).map(move |y| (x, y))) {
                opens(&mut app);
                app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y, modifiers: KeyModifiers::NONE });
                assert!(app.overlay == crate::Overlay::None && app.input.text == "keep my draft", "{x} {y}");
                assert!(app.sending_choice.is_empty() && app.sub_answer.get("%docs") == Some(&(question.key(), 1)), "{x} {y}");
            }
            // Coming back from the panel, Send must stand again even if the row did not move.
            app.to_card("%docs", question.key());
            draw(&mut app);
            stood(&mut app);
            opens(&mut app);
            app.key(KeyCode::Esc.into());
            draw(&mut app);
            assert!(app.sub_card.is_some() && !app.sub_sends.borrow().is_empty());
            app.key(KeyCode::Enter.into());
            assert!(app.sending_choice.is_empty() && app.session.note == crate::CARD_MOVED, "{}", app.session.note);
        });
    }

    #[test]
    fn a_subs_two_commands_are_two_in_its_card_and_under_the_fold() {
        crate::plan_comments::alone("subs::tests::a_subs_two_commands_are_two_in_its_card_and_under_the_fold", || {
            let (mut app, _tx) = crate::plan_comments::app();
            // (two cards on one page: a canvas stands one at a time)
            app.layout.mode = crate::tui::Mode::Chat;
            let question = sub::Question { asks: crate::plan_comments::runs("echo\nrm -rf ~"), request: None, custom: false };
            for name in ["docs", "tests"] {
                let (mut pane, tab) = running(name, "asks", &question.asks.text);
                pane.parent = app.session.pane();
                app.sidebar.panes.push(pane);
                app.session.tabs.push(sub::Tab { question: Some(question.clone()), ..tab.unwrap() });
            }
            app.reading = 120;
            let read = |app: &App| { let (out, folds) = view::lines(app); (out.iter().map(text).collect::<Vec<_>>(), folds.into_iter().map(|(_, k)| k).collect::<Vec<_>>()) };
            let (rows, keys) = read(&app);
            assert!(crate::plan_comments::two(&rows) && !rows.iter().any(|r| r.contains('⏎')), "{rows:#?}");
            // under the fold a summary: its line's end seen, and nothing there says yes
            app.opened_folds.insert(keys.iter().find(|k| k.starts_with("subs|")).unwrap().clone());
            let (rows, keys) = read(&app);
            assert!(rows.iter().any(|r| r.contains("Bash command ⏎ echo ⏎ rm -rf ~")), "{rows:#?}");
            assert!(!keys.iter().any(|k| k.starts_with("send|") || k.starts_with("pick|")), "{keys:?}");
        });
    }

    #[test]
    fn a_reply_that_ends_in_a_folds_mark_takes_no_ones_key() {
        crate::plan_comments::alone("subs::tests::a_reply_that_ends_in_a_folds_mark_takes_no_ones_key", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.layout.mode = crate::tui::Mode::Chat;
            for (n, text) in [(2, "Press ` ›`\n\nthen ` ⌄`"), (3, "| a | b |\n|---|---|\n| x | ` ›` |")] {
                app.session.live.insert(n, Box::new(Turn { n, kind: "said".into(), text: text.into(), ..Default::default() }));
            }
            let mut ask = |name: &str| {
                let (mut pane, tab) = running(name, "asks", "");
                pane.parent = app.session.pane();
                let question = sub::Question { asks: crate::types::Asks { prompt: Some("seen".into()), text: format!("{name}?"), options: vec![format!("{name} yes"), format!("No, {name} no")], ..Default::default() }, request: None, custom: false };
                app.sidebar.panes.push(pane);
                app.session.tabs.push(sub::Tab { question: Some(question), ..tab.unwrap() });
            };
            ask("docs");
            ask("tests");
            // Tab shows the card it gives the keys to, also where the next one fills the window
            (app.cols, app.reading) = (80, 74);
            app.layout_thread();
            let draw = |app: &mut App, h: u16| {
                app.layout_thread();
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, h)).unwrap();
                t.draw(|f| view::draw(app, f)).unwrap();
                t.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>()
            };
            draw(&mut app, 16);
            for name in ["tests", "docs"] {
                app.key(ratatui::crossterm::event::KeyCode::Tab.into());
                let rows = draw(&mut app, 16);
                assert!(app.sub_card.as_ref().is_some_and(|(on, _)| *on == format!("%{name}")) && rows.contains(&format!("{name} no")) && rows.contains("Nothing picked yet"), "{name} {rows}");
            }
            let tab = ratatui::crossterm::event::KeyCode::Tab;
            let key_of = |app: &App, i: usize| app.session.tabs[i].question.as_ref().unwrap().key();
            // a no goes only if its row was in view
            let no = (key_of(&app, 0), 2);
            app.sub_answer.insert("%docs".into(), no);
            let mut sent = [false; 2];
            for h in 12..40 {
                (app.sub_card, app.scroll) = (Some(("%docs".into(), no.0)), 0);
                let seen = draw(&mut app, h).contains("docs no");
                let goes = app.drawn_key(&format!("send|%docs|{}|2", no.0)).starts_with("send|");
                assert_eq!(goes, seen, "{h}");
                sent[usize::from(goes)] = true;
            }
            assert_eq!(sent, [true; 2]);
            // The option was on screen in the last frame, but the keys cannot choose it off screen.
            stood(&mut app);
            assert!(!draw(&mut app, 6).contains("docs no"));
            app.key(ratatui::crossterm::event::KeyCode::Char('1').into());
            assert!(!app.sub_answer.contains_key("%docs") && app.session.note == crate::CARD_MOVED, "{:?}", app.sub_answer);
            app.session.note.clear();
            draw(&mut app, 39);
            // Canvas: the keys back with the message box, the draft that enter sends is in view again
            app.layout.mode = crate::tui::Mode::Canvas;
            app.session.dirty = true;
            app.sub_answer.clear();
            // (18 rows: at 16 the card would leave the thread under three lines, and is one line instead)
            for keys in [&[tab, tab, tab][..], &[tab, tab, ratatui::crossterm::event::KeyCode::Esc]] {
                (app.sub_card, app.scroll) = (None, 0);
                for key in keys { draw(&mut app, 18); app.key((*key).into()); }
                assert!(app.sub_card.is_none() && app.scroll == 0, "{keys:?} {}", app.scroll);
            }
            // a yes chosen, then a draft over all of the page: Tab shows the card, before that nothing goes from it
            let yes = (key_of(&app, 1), 1);
            app.sub_answer.insert("%tests".into(), yes);
            app.sub_card = Some(("%tests".into(), yes.0));
            draw(&mut app, 40);
            assert!(!app.sub_sends.borrow().is_empty());
            app.sub_card = None;
            app.input.set(&"a line\n".repeat(60));
            draw(&mut app, 18);
            assert!(app.sub_sends.borrow().is_empty());
            // (the one asked first is in hand, the other waits behind it)
            app.key(tab.into());
            assert!(draw(&mut app, 18).contains("docs no"));
            app.input.clear();
            app.layout.mode = crate::tui::Mode::Chat;
            app.sub_answer.clear();
            (app.sub_card, app.scroll) = (None, 0);
            let asked = app.session.tabs[0].question.as_ref().unwrap().key();
            app.sub_answer.insert("%docs".into(), (asked, 1));
            app.sub_card = Some(("%docs".into(), asked));
            let (out, folds) = view::lines(&app);
            assert!(out.iter().filter(|l| text(l).trim_end().ends_with(['›', '⌄'])).count() >= 2);
            for name in ["docs", "tests"] {
                let row = |start: String, end: &str| folds.iter().find(|(_, k)| k.starts_with(&start) && k.ends_with(end)).map(|(r, _)| text(&out[*r])).unwrap_or_default();
                assert_eq!(row(format!("send|%{name}|"), "|1").contains(&format!("{name} yes")), name == "docs", "{folds:?}");
                assert!(row(format!("pick|%{name}|"), "|2").contains(&format!("{name} no")), "{folds:?}");
            }
        });
    }
}
