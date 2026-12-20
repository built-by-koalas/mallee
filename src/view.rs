//! Drawing: Mallee's eucalyptus grove on the
//! home; the field is the agent's own prompt, `claude ›`, with nothing drawn
//! around it; one status line under it. Menus are no boxes: they grow up out
//! of the prompt as a tree (/), a ribbon of agents with their models (tab), a
//! timeline of the repository's conversations (↑), a path that opens folder
//! by folder (@); ⌃Z turns the status line into its keys.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};

use crate::types::{ConversationHead, Turn};
use crate::slash::{self, Item};
use crate::tui::{Bar, Button, Detail, Output};
use crate::{App, Go, Hit, Overlay};

const SPIN: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn color(agent: &str) -> Color {
    match agent {
        "claude" => Color::Yellow,
        "pi" => Color::Blue,
        "codex" => Color::Green,
        "opencode" => Color::Magenta,
        "agy" => Color::Cyan,
        "grok" => Color::LightRed,
        _ => Color::White,
    }
}
fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}
fn grey() -> Style {
    Style::new().fg(Color::Gray)
}
fn branch() -> Style {
    Style::new().fg(Color::Indexed(240))
}
/// How far the baton has run: quickly at first, slowing as it nears the
/// end, where it waits for the first reply.
fn run_for(since: Instant) -> f32 {
    // runs the length of the line again and again while it waits, never stopping at the head
    (since.elapsed().as_secs_f32() / 1.6).fract()
}

/// A conversation handed over: each agent's logo and name, empty space between them and a ball going
/// back and forth across it while it goes on (p, how far through a run there and back); done (p None),
/// the ball resting by the one that took it.
fn baton(from: Option<&str>, to: &str, p: Option<f32>) -> Vec<Span<'static>> {
    const N: usize = 14;
    let mut spans = vec![];
    if let Some(f) = from {
        spans.extend(logo(f));
        spans.push(Span::styled(f.to_string(), Style::new().fg(color(f)).bold()));
    }
    let ball = Style::new().fg(color(to)).bold();
    // there and back: up the space in the first half of a run, down it in the second
    let at = match p {
        Some(p) => {
            let q = if p < 0.5 { p * 2.0 } else { 2.0 - p * 2.0 };
            (q * (N - 1) as f32).round() as usize
        }
        None => N - 1,
    };
    spans.push(Span::raw(" ".repeat(at + 2)));
    spans.push(Span::styled("●", if p.is_some() { ball } else { ball.remove_modifier(Modifier::BOLD).add_modifier(Modifier::DIM) }));
    spans.push(Span::raw(" ".repeat(N - at + 1)));
    spans.extend(logo(to));
    spans.push(Span::styled(to.to_string(), Style::new().fg(color(to)).bold()));
    spans
}

/// The spinner's frame, by the clock: timed from a start it stood still where there was none yet
/// (waking an agent, nothing sent), or one just now.
/// Where the thread shows a spinner: drawn in as its frame turns, the thread laid out once and not ten
/// times a second (a long thread's layout cost a core while its agent worked).
const SPINNING: &str = "\u{E000}";
/// A span saying how long something runs, from the unix second after it: drawn in as the seconds go.
const SINCE: char = '\u{E001}';

/// A line of the thread as it is drawn now: its spinners turned, its running times counted.
fn live<'a>(line: &'a Line<'static>) -> std::borrow::Cow<'a, Line<'static>> {
    use std::borrow::Cow;
    if !line.spans.iter().any(|s| s.content.contains(SPINNING) || s.content.starts_with(SINCE)) { return Cow::Borrowed(line); }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let mut l = line.clone();
    for s in &mut l.spans {
        if let Some(at) = s.content.strip_prefix(SINCE) {
            s.content = format!("  {}", took((now - at.parse::<i64>().unwrap_or(now)).max(0))).into();
        } else if s.content.contains(SPINNING) {
            s.content = s.content.replace(SPINNING, spin()).into();
        }
    }
    Cow::Owned(l)
}

fn spin() -> &'static str {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as usize);
    SPIN[ms / 100 % SPIN.len()]
}
fn put(frame: &mut Frame, x: u16, y: u16, w: u16, line: Line) {
    if y < frame.area().height && w > 0 {
        frame.render_widget(line, Rect { x, y, width: w, height: 1 });
    }
}
/// A line set against the right end of the span of width w starting at x.
fn put_right(frame: &mut Frame, x: u16, y: u16, w: u16, line: Line) {
    let lw = (line.width() as u16).min(w);
    put(frame, x + w - lw, y, lw, line);
}
/// Where something a click can land on was drawn.
fn hit(app: &App, x: u16, y: u16, w: u16, h: u16, what: Hit) {
    app.hits.borrow_mut().push((Rect { x, y, width: w, height: h }, what));
}

fn actions(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, items: &[(&str, Hit)]) {
    let mut at = x;
    for &(text, action) in items {
        let width = Line::from(text).width() as u16;
        if at + width > x + w { continue; }
        let style = match action {
            Hit::Stop => Style::new().fg(Color::Yellow),
            Hit::Send | Hit::Terminal | Hit::Submit | Hit::PlanStart => Style::new().fg(accent()).bold(),
            _ => grey(),
        };
        put(frame, at, y, width, Line::styled(text, style));
        hit(app, at, y, width, 1, action);
        at += width + 2;
    }
}

/// A card: round corners, a quiet edge, its inside from x to x+w (the edge two columns out).
/// The prompt's place: a thin rule over it and one under it, no box (as Agent View's).
fn card(frame: &mut Frame, x: u16, y: u16, w: u16, h: u16) {
    let area = frame.area();
    let (x0, width) = (x.saturating_sub(2), (w + 4).min(area.width.saturating_sub(x.saturating_sub(2))));
    for row in [y, y + h.saturating_sub(1)].into_iter().filter(|r| *r < area.height) {
        frame.render_widget(Paragraph::new(Line::styled("─".repeat(width as usize), Style::new().fg(Color::Indexed(238)))), Rect { x: x0, y: row, width, height: 1 });
    }
}
fn edged(frame: &mut Frame, x: u16, y: u16, w: u16, h: u16, edge: Style) {
    let area = frame.area();
    let r = Rect { x: x.saturating_sub(2), y, width: (w + 4).min(area.width.saturating_sub(x.saturating_sub(2))), height: h.min(area.height.saturating_sub(y)) };
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(edge), r);
}

/// What the agent asks, with options to take.
fn asking(app: &App) -> Option<&crate::types::Asks> {
    app.session.state.asks.as_ref().filter(|a| !a.options.is_empty() && app.overlay == Overlay::None)
}

/// Approvals can include commands. Keep the literal quotes, spacing and newlines.
fn question_lines(text: &str, w: usize) -> Vec<String> {
    // the screen's own wraps undone: a line begun in lower case carries on the one above; one
    // indented further (a command, code) stays as it is
    // a blank line (or several) parts two paragraphs by one empty row
    let mut said: Vec<String> = Vec::new();
    let (mut literal, mut gap) = (false, false);
    // the margin a screen sets every line in by (codex's two columns), off first: what is indented past it is literal
    // (one indented line alone is a command, not a margin)
    let set_in: Vec<usize> = text.lines().skip(1).filter(|l| !l.trim().is_empty() && diff_row(l).is_none()).map(|l| l.len() - l.trim_start().len()).collect();
    let margin = set_in.iter().copied().min().unwrap_or(0);
    let margin = if margin >= 2 && set_in.len() >= 2 { margin } else { 0 };
    for raw in text.lines() {
        let raw = if raw.len() - raw.trim_start().len() >= margin { &raw[margin..] } else { raw };
        let l = raw.trim();
        if l.is_empty() { gap = !said.is_empty(); continue; }
        // a diff's numbered line: the screen's one column of margin off, its numbers kept aligned
        if diff_row(raw).is_some() {
            if gap { said.push(String::new()); }
            said.push(raw.strip_prefix(' ').unwrap_or(raw).trim_end().to_string());
            (literal, gap) = (true, false);
            continue;
        }
        let indented = raw.starts_with("  ");
        if gap { said.push(String::new()); }
        match said.last_mut() {
            Some(prev) if !gap && !indented && !literal && l.starts_with(char::is_lowercase) => { prev.push(' '); prev.push_str(l); }
            _ => said.push(if indented { raw.trim_end().to_string() } else { l.to_string() }),
        }
        (literal, gap) = (indented, false);
    }
    let mut rows = Vec::new();
    for whole in said.iter().map(String::as_str) {
        // a numbered line of a diff (5 +    code) carries on under its code, not at the card's edge
        let hang = diff_row(whole).map_or(0, |(n, _)| n);
        let hang = if hang + 8 <= w { hang } else { 0 };
        let (mut line, mut lead) = (whole, String::new());
        loop {
            let room = w.saturating_sub(lead.len()).max(1);
            let cells = crate::compose::chars_at(line, room as u16).max(1);
            let Some((end, next)) = line.char_indices().nth(cells) else {
                rows.push(format!("{lead}{line}"));
                break;
            };
            let split = if next == ' ' { Some(end) } else { line[..end].rfind(' ').filter(|&i| i > 0) };
            rows.push(format!("{lead}{}", &line[..split.unwrap_or(end)]));
            line = &line[split.map_or(end, |i| i + 1)..];
            lead = " ".repeat(hang);
        }
    }
    rows
}

/// A line of a diff as a question shows it (" 5 +    code"): where its code starts, and its sign.
fn diff_row(l: &str) -> Option<(usize, char)> {
    let digits = l.trim_start().chars().take_while(char::is_ascii_digit).count();
    if digits == 0 { return None; }
    let at = l.len() - l.trim_start().len() + digits;
    let rest = &l[at..];
    let sign = rest.chars().nth(1).filter(|c| matches!(c, '+' | '-')).unwrap_or(' ');
    (rest.is_empty() || rest.starts_with("  ") || rest.starts_with(" +") || rest.starts_with(" -")).then(|| (at + 2 + if sign == ' ' { 0 } else { 1 } + rest.get(2 + usize::from(sign != ' ')..).map_or(0, |r| r.len() - r.trim_start().len()), sign))
}

/// The approval text, answers and click targets must wrap identically when measuring and drawing.
fn question_body(q: &crate::Question, a: &crate::types::Asks, own: Option<String>, w: u16, notes: crate::tui::Notes, room: usize) -> Vec<(Line<'static>, Option<Hit>)> {
    let mut rows = Vec::new();
    let mut detail = Vec::new();
    let (mut after, mut longest) = (0, 0);
    let amber = Style::new().fg(Color::Yellow);
    let pick = q.pick.unwrap_or((a.selected as usize).saturating_sub(1));
    let ticks = q.ticks.as_ref().unwrap_or(&a.ticked);
    let own = own.and_then(|key| key.parse::<u64>().ok());
    let written = own.filter(|_| !ticks.is_empty() && q.words.as_ref().is_some_and(|w| !w.text.trim().is_empty()));
    let mut in_diff = false;
    for line in question_lines(&a.text, w as usize) {
        // a diff's numbered lines in its colours, as the agent shows them; a line carried on keeps its line's
        let sign = match diff_row(&line) { Some((_, s)) => { in_diff = true; Some(s) } None if in_diff && line.starts_with(' ') => None, None => { in_diff = false; None } };
        let style = match sign {
            Some('+') => Style::new().fg(Color::Green),
            Some('-') => Style::new().fg(Color::Red),
            Some(_) => Style::new(),
            None if in_diff => rows.last().map_or(Style::new(), |(l, _): &(Line, _)| l.style),
            None => Style::new().bold(),
        };
        rows.push((Line::styled(line, style), None));
    }
    rows.push((Line::default(), None));
    for (i, option) in a.options.iter().enumerate() {
        let n = i as u64 + 1;
        let on = i == pick && (q.words.is_none() || crate::asks::takes_note(a));
        let tick = match if written == Some(n) { Some(&true) } else { ticks.get(i) } {
            Some(true) => Span::styled("[✔] ", Style::new().fg(Color::Green)),
            Some(false) => Span::styled("[ ] ", grey()),
            None => Span::raw(""),
        };
        let marker = format!("{} {n}  ", if on { "›" } else { " " });
        let indent = marker.chars().count() + tick.width();
        for (j, part) in question_lines(option, (w as usize).saturating_sub(indent)).into_iter().enumerate() {
            let mut spans = if j == 0 { vec![Span::styled(marker.clone(), amber.bold()), tick.clone()] } else { vec![Span::raw(" ".repeat(indent))] };
            spans.push(Span::styled(part, if on { Style::new().bold() } else { grey() }));
            let line = Line::from(spans);
            rows.push((if on { line.bg(Color::Indexed(236)) } else { line }, Some(Hit::Answer(n))));
        }
        if own == Some(n) && q.paused.is_some() {
            rows.push((Line::styled(cut("     Resume typed answer", w as usize), amber), Some(Hit::Answer(n))));
        }
        if let Some(note) = a.notes.get(i) {
            let parts = question_lines(note, (w as usize).saturating_sub(indent));
            let focused = notes == crate::tui::Notes::Focused;
            let target = if focused {
                longest = longest.max(parts.len());
                if !on { continue; }
                after = rows.len();
                &mut detail
            } else { &mut rows };
            for (j, part) in parts.into_iter().enumerate() {
                let label = if focused && j == 0 { format!(" #{n}") } else { String::new() };
                target.push((Line::styled(format!("{label:indent$}{part}"), grey()), Some(Hit::Answer(n))));
            }
        }
    }
    // Keep mouse targets still. If the note won't fit below the list, scroll it with its option.
    let reserve = longest.min(room.saturating_sub(rows.len()));
    if detail.len() > reserve {
        rows.splice(after..after, detail);
    } else if reserve > 0 {
        let height = rows.len() + reserve;
        rows.extend(detail);
        rows.resize_with(height, || (Line::default(), None));
    }
    rows
}

fn answer_rows(q: &crate::Question, w: u16) -> usize {
    q.words.as_ref().map_or(0, |words| words.layout(w.saturating_sub(2) as usize).0.len().min(4))
}

fn selected_count(q: &crate::Question, a: &crate::types::Asks, own: Option<String>) -> usize {
    let custom = own.filter(|_| q.words.as_ref().is_some_and(|w| !w.text.trim().is_empty()))
        .and_then(|k| k.parse::<usize>().ok());
    q.ticks.as_ref().unwrap_or(&a.ticked).iter().enumerate().filter(|(i, tick)| **tick || Some(i + 1) == custom).count()
}

/// Keep the current step and the submit button visible while the options scroll.
fn question(app: &App, frame: &mut Frame, x: u16, mut y: u16, w: u16, n: u16, a: &crate::types::Asks) {
    if n == 0 || w == 0 { return; }
    let q = &app.question;
    let bottom = y + n;
    hit(app, x, y, w, n, Hit::QuestionBody);
    let notes = crate::asks::takes_note(a);
    let last = notes && a.tab + 1 == a.tabs.len();
    if !a.tabs.is_empty() && n >= 3 {
        let review = a.tab == a.tabs.len();
        let mut at = x;
        let titles: Vec<_> = a.tabs.iter().map(|(name, done)| format!("{}{} ", if *done { "✓ " } else { "" }, name)).collect();
        let step = if review { "Review answers".into() } else { format!("{} of {}", a.tab + 1, a.tabs.len()) };
        if titles.iter().map(|s| shown(s) + 1).sum::<usize>() + step.len() <= w as usize {
            for (i, name) in titles.iter().enumerate() {
                let style = if i == a.tab { Style::new().fg(accent()).bold().underlined() } else { grey() };
                let len = shown(name) as u16;
                put(frame, at, y, len, Line::styled(name.clone(), style));
                hit(app, at, y, len, 1, Hit::Question(i));
                at += len + 1;
            }
            put_right(frame, x, y, w, Line::styled(step, grey()));
        } else {
            let title = a.tabs.get(a.tab).map_or(step.clone(), |(name, _)| format!("{step}  {name}"));
            put(frame, x + 2, y, w.saturating_sub(4), Line::from(cut(&title, w.saturating_sub(4) as usize)).bold());
            if a.tab > 0 { actions(app, frame, x, y, w, &[("‹", Hit::Question(a.tab - 1))]); }
            if !review && !last { actions(app, frame, x + w - 1, y, 1, &[("›", Hit::Question(a.tab + 1))]); }
        }
        y += 1;
    }
    let editing = answer_rows(q, w).min(bottom.saturating_sub(y + 2) as usize);
    let room = bottom.saturating_sub(y + 1) as usize - editing;
    let rows = question_body(q, a, app.session.own_key(), w, app.layout.questions.notes, room);
    let max = rows.len().saturating_sub(room);
    let mut skip = q.offset.get().min(max);
    let pick = q.pick.map_or(a.selected.max(1), |i| i as u64 + 1);
    let on = |(_, h): &(_, Option<Hit>)| *h == Some(Hit::Answer(pick));
    if let Some(first) = rows.iter().position(on) {
        if q.follow.replace(false) {
            let last = rows.iter().rposition(on).unwrap_or(first);
            skip = skip.max((last + 1).saturating_sub(room)).min(first);
        }
        q.offscreen.set(!(skip..skip + room).contains(&first));
    }
    q.offset.set(skip);
    q.overflow.set(max);
    for (i, (line, target)) in rows.into_iter().skip(skip).take(room).enumerate() {
        let row = y + i as u16;
        if let Some(t) = target { hit(app, x, row, w, 1, t); }
        put(frame, x, row, w, line);
    }
    let row = bottom - 1;
    if let Some(words) = &q.words && editing > 0 && w > 2 {
        let (lines, (r, c)) = words.rows_at((w - 2) as usize);
        let first = (r + 1).saturating_sub(editing);
        let top = row - editing as u16;
        put(frame, x, top, 2, Line::styled("› ", Style::new().fg(accent())));
        for (i, (start, line)) in lines.into_iter().skip(first).take(editing).enumerate() {
            hit(app, x + 2, top + i as u16, w - 2, 1, Hit::AnswerText(start, line.chars().count()));
            put(frame, x + 2, top + i as u16, w - 2, Line::from(line));
        }
        if app.left_at.is_none() && (app.on_agent || app.review.is_none()) {
            frame.set_cursor_position((x + 2 + c as u16, top + (r - first) as u16));
        }
    }
    let count = selected_count(q, a, app.session.own_key());
    let choose = if q.sending { "Sending…".into() }
        else if notes && q.words.is_some() { format!("Send #{pick} + note") }
        else if q.words.is_some() { if w < 42 { "Send".into() } else { "Send answer".into() } }
        else if !a.ticked.is_empty() {
            let verb = if a.tabs.is_empty() { "Submit" } else { "Next" };
            if w < 42 { format!("{verb} ({count})") } else { format!("{verb} · {count} selected") }
        } else if q.offscreen.get() { format!("Show #{pick}") }
        else if app.session.own_key() == Some(pick.to_string()) { "Write answer".into() }
        else if last { format!("Submit all · {pick}") }
        else if !a.tabs.is_empty() && a.tab < a.tabs.len() { format!("Next · {pick}") }
        else if !a.tabs.is_empty() && a.options.get(pick as usize - 1).is_some_and(|s| s == "Submit answers") { "Submit answers".into() }
        else { format!("Choose {pick}") };
    let terminal = if w >= 42 { app.keys.button("Answer in Terminal", "ctrl-\\") } else { "Terminal".into() };
    let mut items = vec![(choose.as_str(), Hit::Submit)];
    if q.words.is_some() { items.push(("Back", Hit::AnswerBack)); }
    else if !q.sending && notes { items.push((if q.paused.is_some() { "Resume note" } else { "Add note" }, Hit::AddNote)); }
    else if !q.sending && q.edited_checks(a) { items.push(("Reset", Hit::ResetChecks)); }
    items.push((&terminal, Hit::Leader('o')));
    actions(app, frame, x, row, w, &items);
    let used = items.iter().map(|(s, _)| shown(s) + 2).sum::<usize>();
    if max > 0 {
        let range = format!("{}–{} / {}", skip + 1, skip + room, max + room);
        if used + shown(&range) <= w as usize { put_right(frame, x, row, w, Line::styled(range, grey())); }
    } else if !app.session.mode.is_empty() {
        let chip = Line::from(mode_chip(app));
        if used + chip.width() <= w as usize {
            hit(app, x + w - chip.width() as u16, row, chip.width() as u16, 1, Hit::Mode);
            put_right(frame, x, row, w, chip);
        }
    }
}

/// A mode's colour, by what it lets the agent do: going ahead green, asking
/// quiet, edits only amber, planning blue; pi's thinking levels mauve.
fn mode_color(mode: &str) -> Color {
    match mode {
        "auto" | "build" | "auto-review" => Color::Green,
        "always-approve" => Color::Yellow,
        "default" => Color::Gray,
        "accept edits" => Color::Yellow,
        "plan" => Color::Blue,
        "manual" | "ask" => Color::Gray,
        _ => Color::Magenta,
    }
}

/// The mode as a chip at the card's left: ( plan ); a click opens the agent's modes.
fn mode_chip(app: &App) -> Vec<Span<'static>> {
    if app.session.mode.is_empty() {
        return vec![Span::styled("+  ", dim())];
    }
    vec![
        Span::styled("( ", branch()),
        Span::styled(app.session.mode.clone(), Style::new().fg(mode_color(&app.session.mode)).bold()),
        Span::styled(" )  ", branch()),
    ]
}

/// shift+tab: the agent's modes as the ribbon has its models, each with what it
/// lets the agent do, grown up from `bottom`; its top row.
fn modes_menu(app: &App, frame: &mut Frame, x: u16, bottom: u16, w: u16) -> u16 {
    let modes = crate::live::modes(&app.session.agent);
    let top = (bottom + 1).saturating_sub(modes.len() as u16 + 1);
    wipe(frame, top.saturating_sub(1), bottom + 1);
    let what = if app.session.agent == "pi" { "  its thinking" } else { "  its modes" };
    let mut head = logo(&app.session.agent);
    head.extend([Span::styled(app.session.agent.clone(), Style::new().fg(color(&app.session.agent)).bold()), Span::styled(what, HOME_META)]);
    put(frame, x, top, w, Line::from(head));
    let width = modes.iter().map(|(m, _)| m.len()).max().unwrap_or(0) + 3;
    let first = (app.mode_pick + 1).saturating_sub(bottom as usize);
    for (i, (m, does)) in modes.iter().enumerate().skip(first).take(bottom as usize) {
        let on = i == app.mode_pick;
        let y = top + 1 + (i - first) as u16;
        let mut line = vec![
            Span::styled(if i + 1 == modes.len() { "└─ " } else { "├─ " }, branch()),
            Span::styled(if on { "› " } else { "  " }, Style::new().fg(color(&app.session.agent))),
            Span::styled(format!("{m:<width$}"), if on { Style::new().fg(mode_color(m)).bold() } else { Style::new().fg(mode_color(m)) }),
            Span::styled(does.to_string(), HOME_META),
        ];
        if *m == app.session.mode {
            line.push(Span::styled("  now", Style::new().fg(Color::Green)));
        }
        hit(app, x, y, w, 1, Hit::ModeRow(i));
        let line = Line::from(line);
        put(frame, x, y, w, if on { line.bg(HOME_SELECTED) } else { line });
    }
    top
}

// Two speaker labels, one line each for the question and reply, two gaps and turn stats.
const TURN_ROWS: u16 = 7;

/// On short screens the choices share one row beside the draft.
fn modes_row(app: &App, frame: &mut Frame, row: Rect) {
    let choices = crate::live::modes(&app.session.agent).iter().enumerate().map(|(i, (mode, _))| {
        if i == app.mode_pick { Line::styled(format!("› {mode} "), HOME_TEXT.bold().bg(HOME_SELECTED)) }
        else { Line::styled(format!("  {mode} "), HOME_META) }
    }).collect();
    choice_row(app, frame, row, choices, app.mode_pick, Hit::ModeRow);
}

/// ⌃⌥| or ⌃⌥-: what the new pane holds, each with what it is.
fn split_menu(app: &App, frame: &mut Frame, x: u16, bottom: u16, w: u16, right: bool) -> u16 {
    // as the dock: every agent its mark, then what else a pane holds; the one in hand opened to its
    // name and what it is, on a band; ← → move, ⏎ opens it
    let wt = app.session.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let agents = app.ribbon_agents();
    let views = [("▢", "Terminal".to_string(), format!("a shell in {wt}")), ("◰", format!("{}'s screen", app.session.agent), "the agent's own".to_string()), ("±", "Review".to_string(), "the changes".to_string())];
    let top = bottom.saturating_sub(2);
    wipe(frame, top.saturating_sub(1), bottom + 1);
    let hint = format!("   {} pick · {} · {}", app.keys.shown("left / right"), app.keys.hint("enter", "open"), app.keys.shown("esc"));
    put(frame, x, top, w, Line::from(vec![Span::styled(if right { "a pane at the right" } else { "a pane under" }, Style::new().bold()), Span::styled(hint, dim())]));
    let mut choices = Vec::new();
    let held = Style::new().bg(Color::Indexed(236));
    for i in 0..agents.len() + views.len() {
        let on = i == app.pick;
        let (mut sign, name, what) = match agents.get(i) {
            Some(a) => {
                let mut l = logo(a);
                if l.is_empty() {
                    l.push(Span::styled(format!("{} ", a.chars().next().unwrap_or('?')), Style::new().fg(color(a))));
                }
                (l, a.clone(), "a new thread".to_string())
            }
            None => {
                let (ic, n, wh) = &views[i - agents.len()];
                (vec![Span::styled(format!("{ic} "), dim())], n.clone(), wh.clone())
            }
        };
        if on {
            sign = std::iter::once(Span::styled(" ", held)).chain(sign.into_iter().map(|s| s.patch_style(held))).collect();
            sign.push(Span::styled(name.clone(), held.bold()));
            sign.push(Span::styled(format!(" {what} "), held.fg(Color::DarkGray)));
        }
        sign.push(Span::raw("  "));
        if i == agents.len() { sign.insert(0, Span::styled("│  ", branch())); }
        choices.push(Line::from(sign));
    }
    choice_row(app, frame, Rect::new(x, top + 1, w, 1), choices, app.pick, Hit::Choice);
    top
}

/// Scroll just far enough to keep the picked label and its click target together.
fn choice_row(app: &App, frame: &mut Frame, row: Rect, choices: Vec<Line<'static>>, pick: usize, select: fn(usize) -> Hit) {
    let mut start = 0;
    let mut used = choices.iter().take(pick + 1).map(Line::width).sum::<usize>();
    while used > row.width as usize && start < pick.min(choices.len()) {
        used -= choices[start].width();
        start += 1;
    }
    let mut at = row.x;
    for (i, line) in choices.into_iter().enumerate().skip(start) {
        if at >= row.right() { break; }
        let width = (line.width() as u16).min(row.right() - at);
        hit(app, at, row.y, width, 1, select(i));
        put(frame, at, row.y, width, one_row(line.spans, width as usize).style(line.style));
        at += width;
    }
}

/// Under the card, at the right (as Delta's bar has them): the agent's mode, then the agent and its model,
/// each a click away from its menu. Their spans, and where the mode ends and the picker starts.
fn controls(app: &App, width: u16) -> (Vec<Span<'static>>, u16) {
    let mut spans = Vec::new();
    if !app.session.mode.is_empty() {
        spans.push(Span::styled(app.session.mode.clone(), Style::new().fg(mode_color(&app.session.mode))));
        spans.push(Span::styled("   ", dim()));
    }
    let mode_w = spans.iter().map(|s| s.width() as u16).sum();
    spans.extend(picker(app, width.saturating_sub(mode_w)).spans);
    (spans, mode_w)
}

fn logo(agent: &str) -> Vec<Span<'static>> {
    if !crate::mux::AGENTS.contains(&agent) { return vec![]; }
    vec![agent_mark(agent), Span::raw(" ")]
}

/// The agent and model, as a picker.
fn picker(app: &App, width: u16) -> Line<'static> {
    let mut spans = logo(&app.session.agent);
    let home = app.koala_welcome() || app.canvas_on();
    let agent = if home { HOME_TEXT } else { Style::new().fg(color(&app.session.agent)) };
    let name = app.agent_name();
    spans.push(Span::styled(name.to_owned(), agent.bold()));
    let kind_at = spans.len();
    if !app.session.model.is_empty() {
        spans.push(Span::styled(format!(" · {}", model_name(&app.session.model)), if home { HOME_TEXT } else { grey() }));
    }
    spans.push(if home { Span::styled(" ▾", HOME_META) } else { Span::styled("  ⌄", dim()) });
    if name.rsplit('-').next() != Some(&app.session.agent) && spans.iter().map(Span::width).sum::<usize>() + 3 + app.session.agent.len() <= width as usize {
        spans.insert(kind_at, Span::styled(format!(" · {}", app.session.agent), grey()));
    }
    Line::from(spans)
}

/// The chips over the line you type on: each message that waits for the turn.
fn chips(app: &App) -> Vec<Line<'static>> {
    app.session.queue
        .iter()
        .take(2)
        .map(|q| {
            Line::from(vec![
                Span::styled("( ", Style::new().fg(Color::Indexed(240))),
                Span::styled("waits  ", dim()),
                Span::styled(q.clone(), grey().add_modifier(Modifier::ITALIC)),
                Span::styled("  alt ↑ ", dim()),
                Span::styled(")", Style::new().fg(Color::Indexed(240))),
            ])
        })
        .collect()
}

fn wipe(frame: &mut Frame, from: u16, to: u16) {
    let to = to.min(frame.area().height);
    if to > from {
        frame.render_widget(Clear, Rect { x: 0, y: from, width: frame.area().width, height: to - from });
    }
}

// ---- amounts and times -------------------------------------------------------

fn short(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..10_000 => format!("{:.1}k", n as f64 / 1e3),
        10_000..1_000_000 => format!("{}k", n / 1_000),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}
fn took(secs: i64) -> String {
    if secs < 60 { format!("{secs}s") } else { format!("{}m {}s", secs / 60, secs % 60) }
}
/// How long ago a time was, as the timeline says it.
/// Which part of the past a time is in, as the sidebar heads its threads: now (this hour), today, yesterday,
/// this week, earlier.
pub fn when(at: &str) -> &'static str {
    let Some(then) = crate::types::seconds(at) else { return "earlier" };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    match (now - then).max(0) {
        s if s < 3600 => "now",
        s if s < 86400 => "today",
        s if s < 2 * 86400 => "yesterday",
        s if s < 7 * 86400 => "this week",
        _ => "earlier",
    }
}

/// How long ago, in three columns or fewer: now, 12m, 3h, 2d, 5w.
pub(crate) fn age(at: &str) -> String {
    let Some(then) = crate::types::seconds(at) else { return String::new() };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    match (now - then).max(0) {
        s if s < 120 => "now".into(),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86400 => format!("{}h", s / 3600),
        s if s < 14 * 86400 => format!("{}d", s / 86400),
        s => format!("{}w", s / (7 * 86400)),
    }
}

pub fn ago(at: &str) -> String {
    crate::types::seconds(at).map(ago_secs).unwrap_or_default()
}

/// When a machine away was last seen (seconds since 1970): "seen 5m ago", "seen just now".
pub fn seen(then: u64) -> String {
    match ago_secs(then as i64).as_str() {
        "now" => "seen just now".into(),
        "yesterday" => "seen yesterday".into(),
        a => format!("seen {a} ago"),
    }
}

/// How long ago a time in seconds since 1970 was, as `ago` says it.
pub fn ago_secs(then: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    match (now - then).max(0) {
        s if s < 120 => "now".into(),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86400 => format!("{}h", s / 3600),
        s if s < 2 * 86400 => "yesterday".into(),
        s => format!("{}d", s / 86400),
    }
}

/// What the open conversation has taken: how full the context is, and what it
/// cost where the agent says. claude's several entries of a reply count once.
/// How many tokens a model holds, by its family.
// ponytail: a table of families, 200k where none matches; read the agent's own figure if one ever says it.
fn window(model: &str) -> u64 {
    let m = model.to_lowercase();
    if m.contains("1m") || m.contains("gemini") {
        1_000_000
    } else if m.contains("gpt") || m.contains("codex") {
        400_000
    } else if m.contains("kimi") {
        256_000
    } else if m.contains("deepseek") {
        128_000
    } else {
        200_000
    }
}

/// What the agent holds of its context: tokens used, of how many, and what the conversation cost.
pub fn memory(app: &App) -> Option<(u64, u64, f64)> {
    let last = app.session.live.values().map(|t| &**t).rev().find_map(|t| t.usage.as_ref())?;
    let mut cost = 0.0;
    if app.layout.thread().turn_stats {
        let mut seen = std::collections::HashSet::new();
        for u in app.session.live.values().map(|t| &**t).rev().filter_map(|t| t.usage.as_ref()) {
            if u.message.is_empty() || seen.insert(&u.message) { cost += u.cost; }
        }
    }
    let model = if last.model.is_empty() { app.session.model.as_str() } else { last.model.as_str() };
    Some((last.input + last.cache_read + last.cache_write + last.out, window(model), cost))
}

/// Memory at the right of an answer's header: a dial filling as the context does, amber near full.
fn dial(used: u64, of: u64, cost: f64) -> Vec<Span<'static>> {
    // The model family gives only an estimate. A larger count disproves it.
    if used > of || of == 0 {
        let mut text = format!("{used} tokens");
        if cost > 0.0 { text += &format!(" · ${cost:.2}"); }
        return vec![Span::styled(text, grey())];
    }
    let p = used as f64 / of as f64;
    let ink = Style::new().fg(if p >= FULL { Color::Yellow } else { LINK });
    let glyph = ["○", "◔", "◑", "◕", "●"][((p * 4.0).round() as usize).min(4)];
    let mut words = format!("{}% memory", (p * 100.0).round() as u64);
    if p >= FULL { words.push_str(" · /compact"); }
    if cost > 0.0 {
        words += &format!(" · ${cost:.2}");
    }
    vec![Span::styled(format!("{glyph} "), ink), Span::styled(words, if p >= FULL { ink } else { HOME_META })]
}

/// How full the context is when mallee says so.
const FULL: f64 = 0.8;

// ---- the conversation --------------------------------------------------------

fn tool_spans(text: &str) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    for (i, word) in text.split(' ').enumerate() {
        // nothing removed says nothing
        if word == "−0" { continue; }
        let sep = if i == 0 { "" } else { " " };
        let style = if word.starts_with('+') && word.len() > 1 {
            Style::new().fg(Color::Green)
        } else if word.starts_with('−') {
            Style::new().fg(Color::Red)
        } else if i == 0 {
            dim()
        } else {
            grey()
        };
        out.push(Span::styled(format!("{sep}{word}"), style));
    }
    out
}

/// Inline markdown in a line: `code` in grey, **bold** as bold.
fn inline(l: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    // bold runs across code: **`a` b** is bold throughout, the code in it too
    let mut bold = false;
    for (i, part) in l.split('`').enumerate() {
        if i % 2 == 1 {
            // a file of the repository's, or a review kept here: a link, ↵ on its line opens it
            // code in a colour of its own, no box (as Agent View draws it)
            let style = if link(part).is_some() { Style::new().fg(LINK).underlined() } else { Style::new().fg(Color::Magenta) };
            spans.push(Span::styled(part.to_string(), if bold { style.bold() } else { style }));
        } else {
            for (j, p) in part.split("**").enumerate() {
                bold ^= j > 0;
                let style = if bold { base.bold() } else { base };
                // a link [words](where) is its words, underlined
                let mut rest = p;
                while let Some(mid) = rest.find("](") {
                    let (Some(open), Some(close)) = (rest[..mid].rfind('['), rest[mid..].find(')')) else { break };
                    spans.push(Span::styled(rest[..open].to_string(), style));
                    spans.push(Span::styled(rest[open + 1..mid].to_string(), style.underlined()));
                    rest = &rest[mid + close + 1..];
                }
                spans.extend(math(rest, style));
            }
        }
    }
    spans
}

/// Words with inline math ($x^2$) in them, the math as Unicode in italics (mallee::tex). A $ is math's
/// only when it opens on a non-space and closes after one, not before a digit: $5 and $10 stay money.
fn math(words: &str, style: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut rest = words;
    while let Some(open) = rest.find('$') {
        let after = &rest[open + 1..];
        let close = after.char_indices().find(|&(k, c)| {
            c == '$' && k > 0 && !after[..k].ends_with(' ') && !after[k + 1..].starts_with(|d: char| d.is_ascii_digit())
        });
        match close {
            Some((k, _)) if !after.starts_with(' ') => {
                spans.push(Span::styled(rest[..open].to_string(), style));
                spans.push(Span::styled(mallee::tex::plain(&after[..k]), style.italic()));
                rest = &after[k + 1..];
            }
            _ => {
                spans.push(Span::styled(rest[..open + 1].to_string(), style));
                rest = after;
            }
        }
    }
    spans.push(Span::styled(rest.to_string(), style));
    spans
}

/// Where a link goes: a file of the repository's (at a line), or a review kept here (its slug).
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    File(String, usize),
    Review(String),
}

thread_local! { static ACCENT: std::cell::Cell<Color> = const { std::cell::Cell::new(Color::Cyan) }; }

pub fn use_accent(hex: &str) {
    clear_lines();
    ACCENT.set(mallee::look::rgb(hex).map(|(r, g, b)| Color::Rgb(r, g, b)).unwrap_or(Color::Cyan));
}

fn accent() -> Color { ACCENT.get() }

const LINK: Color = Color::Indexed(117);

// Use xterm colours with stable contrast on dark terminals, independent of ANSI "bright black".
pub(super) const SOLID_BACKGROUND: Color = Color::from_u32(0x181e25);

/// What mallee paints behind itself and its terminals; None leaves the terminal's own showing.
pub fn background(b: crate::tui::Background) -> Option<Color> {
    match b {
        crate::tui::Background::Black => Some(Color::from_u32(0x000000)),
        crate::tui::Background::Solid => Some(SOLID_BACKGROUND),
        crate::tui::Background::Transparent => None,
    }
}
pub(super) const HOME_TEXT: Style = Style::new().fg(Color::Indexed(255));
pub(super) const HOME_META: Style = Style::new().fg(Color::Indexed(250));
pub(super) const HOME_SELECTED: Color = Color::from_u32(0x204b59);
const MENU_BG: Color = Color::from_u32(0x232c35);

pub(super) fn home_key() -> Style {
    Style::new().fg(if accent() == Color::Cyan { LINK } else { accent() })
}

/// The repository and where its reviews are kept, for links to be told from other words; set once at start.
pub static LINK_ROOT: std::sync::OnceLock<(std::path::PathBuf, std::path::PathBuf)> = std::sync::OnceLock::new();

/// A word as a link, where it is one: a path to a file here (app/src/a.rs, with :12 or :12:3 after it, or
/// whole under the repository), or a range a review here was opened on (master..HEAD).
pub fn link(word: &str) -> Option<Link> {
    use std::sync::Mutex;
    static KNOWN: Mutex<Option<std::collections::HashMap<String, Option<Link>>>> = Mutex::new(None);
    let (root, reviews) = LINK_ROOT.get()?;
    let word = word.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | '.' | '"' | '\'' | '`'));
    if word.len() < 3 || word.contains(char::is_whitespace) {
        return None;
    }
    if let Some(k) = KNOWN.lock().unwrap().get_or_insert_with(Default::default).get(word) {
        return k.clone();
    }
    let found = if word.contains("..") && !word.contains('/') {
        let slug = format!("range_{}", word.replace('~', "-"));
        reviews.join(format!("{slug}.json")).is_file().then_some(Link::Review(slug))
    } else if word.contains('/') || word.contains('.') {
        let mut parts = word.split(':');
        let path = parts.next().unwrap_or("");
        let line = parts.next().and_then(|n| n.split(['-', '–']).next()?.parse().ok()).unwrap_or(1);
        let rel = path.strip_prefix(&format!("{}/", root.display())).unwrap_or(path);
        (!rel.is_empty() && root.join(rel).is_file()).then(|| Link::File(rel.to_string(), line))
    } else {
        None
    };
    KNOWN.lock().unwrap().get_or_insert_with(Default::default).insert(word.to_string(), found.clone());
    found
}

/// The first link in a line of the thread, as it is read: a cited block's head (a path, then its lines) counts.
pub fn link_in(line: &str) -> Option<Link> {
    let words: Vec<&str> = line.split_whitespace().collect();
    words.iter().enumerate().find_map(|(i, w)| {
        let l = link(w)?;
        // the head of a cited block: its lines after it
        Some(match (l, words.get(i + 1).and_then(|n| n.split(['–', '-']).next()?.parse::<usize>().ok())) {
            (Link::File(p, 1), Some(n)) if !w.contains(':') => Link::File(p, n),
            (l, _) => l,
        })
    })
}

/// A code block's panel, and its head row, a shade darker.
const PANEL: Color = Color::Indexed(235);
const PANEL_HEAD: Color = Color::Indexed(236);
/// What you said is on this band, so it stands apart from what the agent said.
const YOURS: Color = Color::from_u32(0x2c3b49);
/// The space a code row starts with inside its panel.
const PAD: &str = "  ";
/// What an empty row of code is as text, so a block of code is copied whole (Y stops at a blank line);
/// copying takes it out again.
pub const EMPTY_CODE: char = '\u{2800}';


/// A code block's fence: a language (```rust), or a citation of lines in a file as Cursor's agents write
/// one (```246:249:app/src/a.rs): its file, its lines said (246–249), its language by the file's kind,
/// and where its numbers start.
fn cited(named: &str) -> (String, String, String, Option<usize>) {
    let mut parts = named.splitn(3, ':');
    if let (Some(a), Some(b), Some(path)) = (parts.next(), parts.next(), parts.next())
        && let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>())
    {
        let ext = path.rsplit('.').next().unwrap_or("");
        let lang = match ext { "rs" => "rust", "py" => "python", "ts" | "tsx" => "typescript", "js" | "jsx" => "javascript", "go" => "go", "sh" => "sh", "md" => "markdown", "lua" => "lua", e => e };
        let said = if a == b { a.to_string() } else { format!("{a}–{b}") };
        return (path.to_string(), said, lang.to_string(), Some(a));
    }
    (String::new(), String::new(), named.to_string(), None)
}

/// A reply's markdown as a terminal reads it: headings bold without their #, lists with bullets,
/// quotes dim, code blocks on a panel headed by their file and lines, language and how to copy them.
/// What a turn's text lays out as at a width, laid out once: a long thread laid out again (each change,
/// the spinner) took 100-300 ms, most of it its replies' markdown and its pictures, the same each time.
// Kept: what the last layout used, so a thread of any length is laid out once and what it no longer shows
// (another thread's, another width's) is let go rather than held.
#[derive(Clone, Copy)]
struct Content<'a> {
    chat: bool,
    thread: &'a crate::tui::Thread,
    copy: &'a str,
}

type Laid = std::collections::HashMap<(&'static str, u64, usize), Vec<Line<'static>>>;
// (the last layout's, this one's)
thread_local! { static LAID: std::cell::RefCell<(Laid, Laid)> = Default::default(); }

pub fn clear_lines() { LAID.with(|l| *l.borrow_mut() = Default::default()); }

/// A line's neighbouring spans of one style as one: a reply wrapped word by word was a span (and a string)
/// a word, half a million of them in a long thread. Empty spans stay: one ends a softly wrapped line.
fn joined(line: &mut Line<'static>) {
    let mut spans: Vec<Span<'static>> = Vec::with_capacity(line.spans.len());
    for s in line.spans.drain(..) {
        match spans.last_mut() {
            Some(last) if last.style == s.style && !last.content.is_empty() && !s.content.is_empty() => last.content.to_mut().push_str(&s.content),
            _ => spans.push(s),
        }
    }
    line.spans = spans;
}

/// How many of a thread's first turns are not laid out, so that its last `depth` are: cut where a question
/// was asked, else where the count says.
fn unlaid(turns: &[&Turn], depth: usize) -> usize {
    if turns.len() <= depth { return 0; }
    let from = turns.len() - depth;
    (from..turns.len()).find(|&i| turns[i].kind == "asked").unwrap_or(from)
}

/// A layout ended: what it used is what the next one finds.
fn laid_done() { LAID.with(|l| { let mut l = l.borrow_mut(); l.0 = std::mem::take(&mut l.1); }); }

fn laid(kind: &'static str, text: &str, width: usize, out: &mut Vec<Line<'static>>, lay: impl FnOnce(&mut Vec<Line<'static>>)) {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    let key = (kind, h.finish(), width);
    let kept = LAID.with(|l| {
        let mut l = l.borrow_mut();
        let lines = l.1.get(&key).cloned().or_else(|| l.0.remove(&key))?;
        out.extend(lines.iter().cloned());
        l.1.entry(key).or_insert(lines);
        Some(())
    });
    if kept.is_some() { return; }
    let from = out.len();
    lay(out);
    for l in &mut out[from..] { joined(l); }
    LAID.with(|l| { l.borrow_mut().1.insert(key, out[from..].to_vec()); });
}

// A longer outer fence can contain shorter examples, even during streaming.
fn fence_info<'a>(line: &'a str, open: &mut String) -> Option<&'a str> {
    let t = line.trim_start();
    let marker = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = t.trim_start_matches(marker);
    let run = &t[..t.len() - rest.len()];
    if run.len() < 3 { return None; }
    if open.is_empty() {
        if marker == '`' && rest.contains('`') { return None; }
        open.push_str(run);
    } else if run.starts_with(open.as_str()) && rest.trim().is_empty() {
        open.clear();
    } else {
        return None;
    }
    Some(rest.trim())
}

fn reply_lines(style: Content<'_>, text: &str, width: usize, out: &mut Vec<Line<'static>>) {
    let words = |t: &str, out: &mut Vec<Line<'static>>| {
        if style.thread.markdown { said_lines(style, t, width, out); }
        else { out.extend(t.lines().map(|s| Line::raw(s.to_string()))); }
    };
    // an image's path on a line of its own (a screenshot the agent took, say): the path, the picture under it
    let (mut part, mut fence) = (String::new(), false);
    for l in text.lines() {
        fence ^= l.trim_start().starts_with("```");
        match (!fence && style.thread.images).then(|| reply_image(l)).flatten() {
            Some(path) => {
                part.push_str(l);
                words(&std::mem::take(&mut part), out);
                if let Some(lines) = crate::review::picture(&path, width, 24) { out.extend(lines); }
            }
            None => { part.push_str(l); part.push('\n'); }
        }
    }
    if !part.is_empty() { words(&part, out); }
}

/// The image a reply's line is, alone on it: its path bare or in backticks, or a markdown link or image to it.
fn reply_image(line: &str) -> Option<String> {
    let t = line.trim().trim_matches('`');
    let t = t.strip_suffix(')').and_then(|r| r.rsplit_once("](")).map_or(t, |(text, path)| {
        if text.trim_start_matches('!').starts_with('[') { path } else { t }
    });
    crate::dropped_image(t)
}

fn said_lines(style: Content<'_>, text: &str, width: usize, out: &mut Vec<Line<'static>>) {
    let code = Style::new().fg(Color::Gray);
    let block = width;
    // prose, tables and code fill the column (as /width sets it)
    let prose = width;
    let mut fence = String::new();
    let mut lang = String::new();
    // a cited block's next line number (```246:249:app/src/a.rs), for its gutter
    let mut number: Option<usize> = None;
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        i += 1;
        let t = l.trim_start();
        // display math: $$ … $$, on one line or over several, centred as Unicode (mallee::tex)
        if fence.is_empty() && t.starts_with("$$") {
            let mut tex = t[2..].to_string();
            while !tex.trim_end().ends_with("$$") && i < lines.len() {
                tex.push(' ');
                tex.push_str(lines[i].trim());
                i += 1;
            }
            let shown = mallee::tex::plain(tex.trim().trim_end_matches("$$").trim());
            let pad = prose.saturating_sub(shown.chars().count()) / 2;
            out.push(Line::from(Span::styled(format!("{}{shown}", " ".repeat(pad)), Style::new().italic())));
            continue;
        }
        // a table: a row of |, a row of |---| under it, its rows after
        if fence.is_empty() && t.starts_with('|') && lines.get(i).is_some_and(|n| is_rule_row(n)) {
            let mut rows = vec![cells(t)];
            i += 1;
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                rows.push(cells(lines[i].trim_start()));
                i += 1;
            }
            out.extend(table(&rows, prose));
            continue;
        }
        if let Some(named) = fence_info(t, &mut fence) {
            let (path, lines_said, named_lang, start) = cited(named);
            lang = named_lang;
            number = start;
            // a panel, as Zed draws a code block: a head row (the file and its lines, its language, how to copy it), the code under it
            if !fence.is_empty() {
                let head = Style::new().bg(PANEL_HEAD);
                let mut spans = vec![Span::styled("  ", head)];
                if !path.is_empty() {
                    let linked = link(&path).is_some();
                    spans.push(Span::styled(path, if linked { head.fg(LINK).underlined() } else { head.fg(Color::Gray) }));
                    spans.push(Span::styled(format!("  {lines_said}"), dim().bg(PANEL_HEAD)));
                }
                let right = if style.copy.is_empty() { lang.clone() } else { format!("{}   {} copy  ", lang, style.copy) };
                let used: usize = spans.iter().map(|s| s.width()).sum();
                spans.push(Span::styled(" ".repeat(block.saturating_sub(used + right.chars().count())), head));
                spans.push(Span::styled(lang.clone(), dim().bg(PANEL_HEAD)));
                if !style.copy.is_empty() {
                    spans.push(Span::styled("   ", head));
                    spans.push(Span::styled(format!("{} ", style.copy), Style::new().bold().bg(PANEL_HEAD)));
                    spans.push(Span::styled("copy  ", dim().bg(PANEL_HEAD)));
                }
                out.push(one_row(spans, block));
                lang = lang.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
            } else {
                out.push(Line::from(Span::styled(" ".repeat(block), Style::new().bg(PANEL))));
            }
            continue;
        }
        if !fence.is_empty() {
            // a long line wrapped, as the rest of a reply is, not cut where it would have run on
            let row = l.replace('\t', "    ");
            let coloured = if style.thread.highlight {
                highlight(&row, &lang).into_iter().map(|s| if s.style.fg.is_some() { s } else { s.patch_style(code) }).collect()
            } else { vec![Span::styled(row.clone(), code)] };
            // its rest indented past the line's own indent, as an editor wraps, so it reads as that line's
            let hang = (row.len() - row.trim_start().len() + 4).min(block / 3);
            let panel = Style::new().bg(PANEL);
            let gutter = number.map_or(0, |n| (n + 999).to_string().len() + 2);
            let shown = number;
            number = number.map(|n| n + 1);
            for (k, part) in rows_of(coloured, block.saturating_sub(4 + hang + gutter).max(8)).into_iter().enumerate() {
                let mut spans = vec![Span::styled(PAD, panel)];
                if let Some(n) = shown {
                    let said = if k == 0 { n.to_string() } else { String::new() };
                    spans.push(Span::styled(format!("{said:>w$}  ", w = gutter - 2), dim().bg(PANEL)));
                }
                if k > 0 {
                    spans.push(Span::styled(" ".repeat(hang), panel));
                }
                spans.extend(part.into_iter().map(|s| s.patch_style(panel)));
                let used: usize = spans.iter().map(|s| s.width()).sum();
                spans.push(Span::styled(" ".repeat(block.saturating_sub(used)), panel));
                out.push(Line::from(spans));
            }
            continue;
        }
        let indent = l.len() - t.len();
        let pad = " ".repeat(indent);
        let line = if let Some(h) = t.strip_prefix("### ").or_else(|| t.strip_prefix("## ")).or_else(|| t.strip_prefix("# ")) {
            // a heading stands off what it heads by a row, as Delta's does
            out.push(Line::from(inline(h, Style::new().bold().fg(accent()))));
            if lines.get(i).is_some_and(|n| !n.trim().is_empty()) {
                out.push(Line::default());
            }
            continue;
        } else if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("• ")) {
            // a task: ✔ done (its words dimmed) or ☐ to do, in place of the bullet and its box
            if let Some(done) = item.strip_prefix("[x] ").or_else(|| item.strip_prefix("[X] ")) {
                hang(Span::styled(format!("{pad}✔ "), Style::new().fg(Color::Green)), inline(done, dim()), prose, out);
            } else if let Some(todo) = item.strip_prefix("[ ] ") {
                hang(Span::styled(format!("{pad}☐ "), dim()), inline(todo, Style::new()), prose, out);
            } else {
                hang(Span::styled(format!("{pad}• "), dim()), inline(item, Style::new()), prose, out);
            }
            continue;
        } else if let Some((n, item)) = numbered(t) {
            hang(Span::raw(format!("{pad}{n} ")), inline(item, Style::new()), prose, out);
            continue;
        } else if let Some(q) = t.strip_prefix("> ") {
            Line::from(inline(q, dim().add_modifier(Modifier::ITALIC)))
        } else if t.chars().all(|c| c == '-' || c == '*' || c == '_') && t.len() >= 3 {
            Line::styled("·  ·  ·", dim())
        } else if t.is_empty() {
            Line::default()
        } else {
            hang(Span::raw(pad), inline(t, Style::new()), prose, out);
            continue;
        };
        out.push(line);
    }
}

/// "12. text" or "3) text": its number and its text.
fn numbered(t: &str) -> Option<(&str, &str)> {
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    let rest = &t[digits..];
    (digits > 0 && (rest.starts_with(". ") || rest.starts_with(") "))).then(|| (&t[..digits + 1], &rest[2..]))
}

/// A list item wrapped to `width` by words, its later rows starting under its text, not under its bullet.
/// An empty span closing a row that a paragraph goes on from (drawn as nothing): copied, the rows are
/// one paragraph again.
const WRAPPED: Style = Style::new().fg(Color::Indexed(16));
/// What plain() ends such a row with, for nav::clean to join it to the next.
pub const SOFT: char = '\u{2060}';

fn hang(mark: Span<'static>, body: Vec<Span<'static>>, width: usize, out: &mut Vec<Line<'static>>) {
    let indent = mark.content.chars().count();
    let room = width.saturating_sub(indent).max(8);
    // words with the spaces after them, each in its span's style
    let mut words: Vec<Span<'static>> = Vec::new();
    for s in body {
        for w in s.content.split_inclusive(' ') {
            words.push(Span::styled(w.to_string(), s.style));
        }
    }
    let mut row = vec![mark];
    let mut used = 0;
    for w in words {
        let n = w.content.trim_end().chars().count();
        if used > 0 && used + n > room {
            row.push(Span::styled("", WRAPPED));
            out.push(Line::from(std::mem::replace(&mut row, vec![Span::raw(" ".repeat(indent))])));
            used = 0;
        }
        used += w.content.chars().count();
        row.push(w);
    }
    out.push(Line::from(row));
}

/// Spans cut into rows of at most `width` characters, each span's style kept.
fn rows_of(spans: Vec<Span<'static>>, width: usize) -> Vec<Vec<Span<'static>>> {
    let mut rows = vec![Vec::new()];
    let mut used = 0;
    for s in spans {
        let mut rest: &str = &s.content;
        while !rest.is_empty() {
            if used == width {
                rows.push(Vec::new());
                used = 0;
            }
            let count = crate::compose::chars_at(rest, (width - used) as u16);
            if count == 0 && used > 0 {
                used = width;
                continue;
            }
            let take = rest.char_indices().nth(count.max(1)).map_or(rest.len(), |(i, _)| i);
            used += shown(&rest[..take]);
            rows.last_mut().unwrap().push(Span::styled(rest[..take].to_string(), s.style));
            rest = &rest[take..];
        }
    }
    rows
}

/// Words a language keeps for itself, across the languages replies show most.
const KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "pub", "use", "mod", "impl", "struct", "enum", "trait", "match", "if", "else", "for", "while", "loop", "in",
    "return", "break", "continue", "def", "class", "import", "from", "as", "with", "try", "except", "finally", "raise", "lambda",
    "pass", "yield", "async", "await", "func", "package", "go", "defer", "chan", "select", "case", "switch", "default", "type",
    "interface", "var", "const", "function", "new", "this", "self", "export", "extends", "of", "do", "true", "false", "nil",
    "null", "None", "True", "False", "undefined", "static", "where", "dyn", "ref", "move", "unsafe", "and", "or", "not", "is",
    "then", "fi", "done", "echo", "local", "elif", "range", "map", "struct", "throw", "catch", "void", "int", "string", "bool",
];

/// A line of code coloured as an editor would: keywords, strings, numbers,
/// calls and comments.
// ponytail: one word list for every language and no state across lines (a block comment
// colours its first line only); a real grammar (syntect) when that falls short.
pub fn highlight(line: &str, lang: &str) -> Vec<Span<'static>> {
    // Keep the sign in the copied text. Only the marker gets the change colour.
    if matches!(lang, "diff" | "patch") {
        if ["@@", "diff --git", "--- ", "+++ "].iter().any(|s| line.starts_with(s)) {
            return vec![Span::styled(line.to_owned(), Style::new().fg(Color::Cyan).bold())];
        }
        if let Some(sign @ ('+' | '-')) = line.chars().next() {
            let color = if sign == '+' { Color::Green } else { Color::Red };
            let mut spans = vec![Span::styled(sign.to_string(), Style::new().fg(color).bold())];
            spans.extend(highlight(&line[1..], ""));
            return spans;
        }
    }
    // prose has no keywords: "from" in a .txt or .md is a word
    if matches!(lang, "txt" | "text" | "md" | "markdown") {
        return vec![Span::from(line.to_string())];
    }
    let hash = matches!(lang, "python" | "py" | "sh" | "bash" | "zsh" | "shell" | "ruby" | "rb" | "yaml" | "yml" | "toml" | "r" | "perl");
    let (kw, st, num, call, com) = (
        Style::new().fg(Color::Magenta),
        Style::new().fg(Color::Green),
        Style::new().fg(Color::Yellow),
        Style::new().fg(Color::Blue),
        Style::new().fg(Color::DarkGray).add_modifier(Modifier::ITALIC),
    );
    let cs: Vec<char> = line.chars().collect();
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut plain = String::new();
    let mut i = 0;
    let push = |out: &mut Vec<Span<'static>>, plain: &mut String, s: String, st: Style| {
        if !plain.is_empty() {
            out.push(Span::from(std::mem::take(plain)));
        }
        out.push(Span::styled(s, st));
    };
    while i < cs.len() {
        let c = cs[i];
        let rest = &cs[i..];
        // (// after a letter or a colon is a path's or an address's, not a comment's)
        let free = i == 0 || cs[i - 1].is_whitespace();
        if (free && rest.starts_with(&['/', '/'])) || (hash && c == '#') || rest.starts_with(&['-', '-', ' ']) && matches!(lang, "sql" | "lua" | "haskell") {
            push(&mut out, &mut plain, rest.iter().collect(), com);
            break;
        }
        if matches!(c, '"' | '\'' | '`') {
            let end = cs[i + 1..].iter().enumerate().find(|(k, ch)| **ch == c && cs[i + k] != '\\').map_or(cs.len(), |(k, _)| i + 2 + k);
            push(&mut out, &mut plain, cs[i..end].iter().collect(), st);
            i = end;
            continue;
        }
        if c.is_ascii_digit() && (i == 0 || !(cs[i - 1].is_alphanumeric() || cs[i - 1] == '_')) {
            let end = cs[i..].iter().position(|ch| !(ch.is_ascii_alphanumeric() || *ch == '.' || *ch == '_')).map_or(cs.len(), |k| i + k);
            push(&mut out, &mut plain, cs[i..end].iter().collect(), num);
            i = end;
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let end = cs[i..].iter().position(|ch| !(ch.is_alphanumeric() || *ch == '_')).map_or(cs.len(), |k| i + k);
            let word: String = cs[i..end].iter().collect();
            if KEYWORDS.contains(&word.as_str()) {
                push(&mut out, &mut plain, word, kw);
            } else if cs.get(end).is_some_and(|ch| *ch == '(' || *ch == '!') {
                push(&mut out, &mut plain, word, call);
            } else {
                plain.push_str(&word);
            }
            i = end;
            continue;
        }
        plain.push(c);
        i += 1;
    }
    if !plain.is_empty() {
        out.push(Span::from(plain));
    }
    out
}

/// A table's row of rules: | --- | :---: |
fn is_rule_row(l: &str) -> bool {
    let t = l.trim();
    t.starts_with('|') && t.contains('-') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// A table row's cells, its outer bars left off.
fn cells(row: &str) -> Vec<String> {
    let t = row.trim().trim_start_matches('|').trim_end_matches('|');
    t.split('|').map(|c| c.trim().to_string()).collect()
}

/// How wide a cell's words show: without the ** and ` drawn as bold and code.
fn shown(text: &str) -> usize {
    Span::raw(text.replace("**", "").replace('`', "")).width()
}

/// Words wrapped to `w` columns as they show, a word longer than that cut where it must.
fn wrap(text: &str, w: usize) -> Vec<String> {
    wrap_by(text, w, shown)
}

fn wrap_by(text: &str, w: usize, cells: fn(&str) -> usize) -> Vec<String> {
    let w = w.max(1);
    let (mut rows, mut row) = (Vec::new(), String::new());
    for word in text.split_whitespace() {
        let mut word = word.to_string();
        while cells(&word) > w {
            if !row.is_empty() {
                rows.push(std::mem::take(&mut row));
            }
            let end = crate::compose::chars_at(&word, w as u16).max(1);
            rows.push(word.chars().take(end).collect());
            word = word.chars().skip(end).collect();
        }
        if !row.is_empty() && cells(&row) + 1 + cells(&word) > w {
            rows.push(std::mem::take(&mut row));
        }
        if !row.is_empty() && !word.is_empty() {
            row.push(' ');
        }
        row.push_str(&word);
    }
    if !row.is_empty() || rows.is_empty() {
        rows.push(row);
    }
    rows
}

/// A table drawn in a box as wide as it needs and no wider than `width`: its
/// header bold, each cell's words wrapped in its column, the widest columns
/// giving way first; rows of more than one line ruled apart.
fn table(rows: &[Vec<String>], width: usize) -> Vec<Line<'static>> {
    let n = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if n == 0 {
        return vec![];
    }
    let room = width.saturating_sub(3 * n + 1).max(n * 4);
    // no column wider than all the room: narrowed a cell at a time from a long cell's length, each step
    // wrapping every cell again, one table took 100 ms
    let mut widths: Vec<usize> = (0..n).map(|i| rows.iter().map(|r| r.get(i).map_or(0, |c| shown(c))).max().unwrap_or(0).clamp(1, room)).collect();
    // a column gives way where that adds the fewest lines to its cells (the widest, of those alike), not
    // below its longest word while another can still wrap
    let words: Vec<usize> = (0..n).map(|i| rows.iter().filter_map(|r| r.get(i)).flat_map(|c| c.split_whitespace()).map(shown).max().unwrap_or(1)).collect();
    let tall = |widths: &[usize]| -> usize {
        // every cell's lines: a short cell broken costs, even beside a tall one
        rows.iter().map(|r| (0..n).map(|i| wrap(r.get(i).map_or("", |c| c.as_str()), widths[i]).len()).sum::<usize>()).sum()
    };
    while widths.iter().sum::<usize>() > room {
        let mut can: Vec<usize> = (0..n).filter(|i| widths[*i] > words[*i]).collect();
        if can.is_empty() { can = (0..n).filter(|i| widths[*i] > 4).collect(); }
        let Some(at) = can.into_iter().min_by_key(|&i| {
            let mut w = widths.clone();
            w[i] -= 1;
            (tall(&w), std::cmp::Reverse(widths[i]))
        }) else { break };
        widths[at] -= 1;
    }
    let edge = branch();
    // no box: a rule under the header and one between columns (as Agent View draws one)
    let rule = || Line::styled(widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().join("─┼─"), edge);
    let wrapped: Vec<Vec<Vec<String>>> = rows.iter().map(|r| (0..n).map(|i| wrap(r.get(i).map_or("", |c| c.as_str()), widths[i])).collect()).collect();
    let tall = wrapped.iter().skip(1).any(|r| r.iter().any(|c| c.len() > 1));
    let mut out = Vec::new();
    for (k, row) in wrapped.iter().enumerate() {
        let h = row.iter().map(|c| c.len()).max().unwrap_or(1);
        for line in 0..h {
            let mut spans = Vec::new();
            for (i, cell) in row.iter().enumerate() {
                if i > 0 { spans.push(Span::styled(" │ ", edge)); }
                let text = cell.get(line).cloned().unwrap_or_default();
                let room = widths[i].saturating_sub(shown(&text));
                spans.extend(inline(&text, if k == 0 { Style::new().bold() } else { Style::new() }));
                spans.push(Span::from(" ".repeat(room)));
            }
            out.push(Line::from(spans));
        }
        if k == 0 || (tall && k + 1 < wrapped.len()) {
            out.push(rule());
        }
    }
    out
}

pub use crate::model_name;

/// One row of a line, cut with … where it would wrap.
fn one_row(spans: Vec<Span<'static>>, width: usize) -> Line<'static> {
    if width == 0 { return Line::default(); }
    if spans.iter().map(Span::width).sum::<usize>() <= width { return Line::from(spans); }
    let mut out = Vec::new();
    let mut left = width - 1;
    for s in spans {
        let w = s.width();
        if w <= left {
            left -= w;
            out.push(s);
        } else {
            out.push(Span::styled(format!("{}…", cell_prefix(&s, left)), s.style));
            break;
        }
    }
    Line::from(out)
}

/// How wide the conversation reads before the terminal is measured.
pub const READING: u16 = 100;

/// Steps counted by kind, each its sign and a word: ≡ 1 read  ✎ 2 edited +7 −3
/// $ 3 ran  ⌕ 2 searched  ◇ claude-in-chrome ×5; a tool of no kind here by its own name.
fn counted(steps: &[&Turn]) -> Vec<Span<'static>> {
    let mut kinds: Vec<(String, &str, &str, usize)> = Vec::new(); // (key, one, many, how many)
    let (mut add, mut del, mut failed, mut thought, mut edits) = (0i64, 0i64, 0, false, false);
    let mut count = |key: String, one: &'static str, many: &'static str| match kinds.iter_mut().find(|k| k.0 == key) {
        Some(k) => k.3 += 1,
        None => kinds.push((key, one, many, 1)),
    };
    for t in steps {
        if t.kind == "thought" {
            thought = true;
            continue;
        }
        // what a tool showed (a browser's screenshot): counted, drawn only when the fold is opened
        if t.kind == "image" {
            count("showed".into(), "picture", "pictures");
            continue;
        }
        if matches!(t.status.as_str(), "rejected" | "interrupted") {
            count(t.status.clone(), "", "");
            continue;
        }
        failed += usize::from(t.status == "error");
        let verb = t.text.split(' ').next().unwrap_or("");
        for w in t.text.split(' ') {
            if let Some(n) = w.strip_prefix('+').and_then(|n| n.parse::<i64>().ok()) {
                add += n;
            } else if let Some(n) = w.strip_prefix('−').and_then(|n| n.parse::<i64>().ok()) {
                del += n;
            }
        }
        match verb {
            "Read" => count("read".into(), "file", "files"),
            "Edited" | "Wrote" | "Updated" | "Created" => {
                edits |= matches!(verb, "Edited" | "Updated");
                count("edited".into(), "file", "files")
            }
            "Ran" => count("ran".into(), "shell command", "shell commands"),
            "Searched" | "Grep" | "Glob" => count("searched".into(), "time", "times"),
            "Listed" => count("listed".into(), "folder", "folders"),
            "Fetched" => count("fetched".into(), "page", "pages"),
            "Used" => {
                // "Used the skill mallee-sub" is the mallee-sub skill
                if let Some(skill) = t.text.strip_prefix("Used the skill ") {
                    count(format!("used the {} skill", skill.trim()), "", "")
                } else {
                    let what = t.text.rsplit(" of ").next().filter(|_| t.text.contains(" of ")).unwrap_or_else(|| t.text.trim_start_matches("Used ").split(' ').next().unwrap_or(""));
                    count(format!("used {what}"), "", "")
                }
            }
            "" => {}
            other => count(format!("used {other}"), "", ""),
        }
    }
    let mut parts: Vec<Span<'static>> = Vec::new();
    let said = |text: String, style: Style, parts: &mut Vec<Span<'static>>| {
        if !parts.is_empty() {
            parts.push(Span::styled("  ", dim()));
        }
        parts.push(Span::styled(text, style));
    };
    // Put actionable outcomes ahead of anything that can be clipped in a split.
    if failed > 0 {
        said(format!("{failed} failed"), Style::new().fg(Color::Red), &mut parts);
    }
    for (key, _, _, n) in &kinds {
        if matches!(key.as_str(), "rejected" | "interrupted") {
            said(format!("{n} {key}"), Style::new().fg(Color::Yellow), &mut parts);
        }
    }
    if thought {
        said("∴ thought".into(), grey(), &mut parts);
    }
    for (key, _, _, n) in &kinds {
        let text = match key.as_str() {
            "read" => format!("≡ {n} read"),
            // files only written (made whole) say so; any edited among them, edited
            "edited" => format!("✎ {n} {}", if edits { "edited" } else { "wrote" }),
            "ran" => format!("$ {n} ran"),
            "rejected" | "interrupted" => continue,
            "searched" => format!("⌕ {n} searched"),
            "listed" => format!("▤ {n} listed"),
            "fetched" => format!("↓ {n} fetched"),
            "showed" => format!("▣ {n} shown"),
            used => {
                let what = used.trim_start_matches("used ");
                if *n > 1 { format!("◇ {what} ×{n}") } else { format!("◇ {what}") }
            }
        };
        said(text, grey(), &mut parts);
        if key == "edited" && (add > 0 || del > 0) {
            parts.push(Span::styled(format!(" +{add}"), Style::new().fg(Color::Green)));
            if del > 0 { parts.push(Span::styled(format!(" −{del}"), Style::new().fg(Color::Red))); }
        }
    }
    parts
}

/// A step under way, as it is said while it runs: Running a shell command… and
/// the command (said under it), Reading retry.go…
fn running(text: &str) -> (String, Option<String>) {
    let (verb, rest) = text.split_once(' ').unwrap_or((text, ""));
    match verb {
        "Ran" => ("Running a shell command…".into(), Some(rest.to_string())),
        "Read" => (format!("Reading {rest}…"), None),
        "Edited" | "Updated" => (format!("Editing {}…", rest.split(" +").next().unwrap_or(rest)), None),
        "Wrote" | "Created" => (format!("Writing {rest}…"), None),
        "Searched" => (format!("Searching {rest}…"), None),
        "Listed" => (format!("Listing {rest}…"), None),
        "Fetched" => (format!("Fetching {rest}…"), None),
        "Used" => (format!("Using {rest}…"), None),
        _ => (format!("{text}…"), None),
    }
}

/// Keep the whole turn together, including quoted text, code and attached pictures.
fn yours(style: Content<'_>, text: &str, width: usize, out: &mut Vec<Line<'static>>) {
    // your picture where the terminal can draw it, else ❯
    out.push(match crate::review::mark("you") {
        Some(m) => Line::from(Span::styled(format!("{}{MARKED}", m.content), m.style)),
        None => Line::from(Span::styled(YOU, home_key())),
    });
    let start = out.len();
    let width = if style.chat { (width * 3 / 4).max(20).min(width) } else { width };
    // its fenced code drawn as an answer's is (kept as written, highlighted); the words around it as yours
    let (mut words, mut code, mut fence) = (String::new(), String::new(), String::new());
    for l in text.lines() {
        if fence_info(l, &mut fence).is_some() {
            if fence.is_empty() {
                code.push_str(l);
                said_lines(style, &std::mem::take(&mut code), width, out);
            } else {
                your_words(style, &std::mem::take(&mut words), width, out);
                code.push_str(l.trim_start());
                code.push('\n');
            }
        } else if !fence.is_empty() {
            code.push_str(l);
            code.push('\n');
        } else {
            words.push_str(l);
            words.push('\n');
        }
    }
    // a fence left open is still code
    if !fence.is_empty() {
        code.push_str(&fence);
        said_lines(style, &code, width, out);
    }
    your_words(style, &words, width, out);
    if style.chat {
        for row in &mut out[start..] { row.alignment = Some(ratatui::layout::Alignment::Right); }
    }
}

/// Your words, wrapped, bold; a line starting "> " a quote.
fn your_words(style: Content<'_>, text: &str, width: usize, out: &mut Vec<Line<'static>>) {
    // a line that is an image file's path (as an image sent is) is the image, drawn; the rest words
    let mut words = String::new();
    for l in text.lines() {
        match crate::dropped_image(l) {
            Some(path) => {
                your_text(style, &std::mem::take(&mut words), width, out);
                match style.thread.images.then(|| crate::review::picture(&path, width, 12)).flatten() {
                    Some(lines) => out.extend(lines),
                    None => out.push(Line::styled(format!("▣ {path}"), dim())),
                }
            }
            None => {
                words.push_str(l);
                words.push('\n');
            }
        }
    }
    your_text(style, &words, width, out);
}

/// Your words, wrapped, bold; a line starting "> " a quote.
fn your_text(style: Content<'_>, text: &str, width: usize, out: &mut Vec<Line<'static>>) {
    if text.trim().is_empty() {
        return;
    }
    let pad = usize::from(style.chat);
    let mut all = Vec::new();
    let mut widest = 0;
    for l in text.lines() {
        let (quote, l) = l.strip_prefix("> ").map_or((false, l), |q| (true, q));
        let bar = if quote { 2 } else { 0 };
        let room = width.saturating_sub(2 * pad + bar).max(1);
        let rows = if Span::raw(l).width() <= room { vec![l.to_owned()] } else { wrap_by(l, room, |s| Span::raw(s).width()) };
        let last = rows.len() - 1;
        for (i, row) in rows.into_iter().enumerate() {
            let used = Span::raw(&row).width() + bar;
            widest = widest.max(used);
            all.push((quote, row, used, i != last));
        }
    }
    let on = if style.thread.message_band { Style::new().bg(YOURS) } else { Style::new() };
    for (quote, row, used, soft) in all {
        let mut spans = Vec::new();
        if style.chat { spans.push(Span::styled(" ", on)); }
        if quote {
            spans.extend([Span::styled("│ ", branch().patch(on)), Span::styled(row, HOME_META.patch(on).italic())]);
        } else {
            spans.push(Span::styled(row, on.bold()));
        }
        if style.chat { spans.push(Span::styled(" ".repeat(widest - used + 1), on)); }
        if soft { spans.push(Span::styled("", WRAPPED)); }
        out.push(Line::from(spans));
    }
}

/// Who answers, as Delta marks it: the agent's sign in its colour, in the gutter of its answer's
/// first line (the model is the bar's to say).
pub(crate) fn agent_mark(who: &str) -> Span<'static> {
    if let Some(mark) = crate::review::mark(who) { return mark; }
    let sign = match who {
        "claude" => "✳",
        "codex" => "◎",
        "grok" => "✦",
        // not ◆: that is "waits on you"
        "agy" => "▲",
        "pi" => "π",
        "opencode" => "◧",
        _ => "●",
    };
    Span::styled(sign, Style::new().fg(color(who)).bold())
}

fn header(who: &str, _model: &str) -> Line<'static> {
    let m = agent_mark(who);
    Line::from(vec![Span::styled(format!("{}{MARKED}", m.content), m.style), Span::styled(who.to_owned(), HOME_TEXT.bold())])
}

/// What you said is marked in the gutter by this; an answer by its agent's sign (header).
const YOU: &str = "❯\u{2060}";
/// Ends a mark: a sign alone on its line goes into the gutter of the line after it.
const MARKED: &str = "\u{2060}";
/// The gutter the marks are in, before every line of the thread.
pub const GUTTER: usize = 3;

/// The marks put in the gutter, and every other line moved past it.
fn guttered(out: Vec<Line<'static>>, roles: bool) -> Vec<Line<'static>> {
    let is_mark = |l: &Line| l.spans.first().is_some_and(|s| s.content.ends_with(MARKED));
    let blank = |l: &Line| l.spans.iter().all(|s| s.content.trim().is_empty());
    let mut done: Vec<Line<'static>> = Vec::with_capacity(out.len());
    let mut mark: Option<Span<'static>> = None;
    let mut after_role = false;
    for mut l in out {
        if is_mark(&l) {
            let s = l.spans.remove(0);
            // padded by what it takes on screen (a picture's cells are many characters each)
            let shown = s.content.trim_end_matches(MARKED).to_string();
            let pad = GUTTER.saturating_sub(Span::raw(shown.clone()).width());
            let icon = Span::styled(format!("{shown}{}", " ".repeat(pad)), s.style);
            if roles {
                let label = l.spans.pop().unwrap_or_else(|| Span::styled("You", home_key().bold()));
                done.push(Line::from(vec![icon, label]));
                after_role = true;
            } else {
                mark = Some(icon);
            }
            continue;
        }
        // one blank line between things, never two, and none to begin with: each part of the thread
        // (what you said, an answer, its steps, its words) adds its own, and they meet
        if blank(&l) && (after_role || done.last().is_none_or(&blank)) {
            continue;
        }
        after_role = false;
        let lead = match (&mark, blank(&l)) {
            (Some(_), false) => mark.take().unwrap_or_default(),
            _ => Span::raw(" ".repeat(GUTTER)),
        };
        l.spans.insert(0, lead);
        done.push(l);
    }
    // a sign with nothing after it yet: the agent that will answer, at work
    if let Some(m) = mark {
        done.push(Line::from(m));
    }
    done
}

/// The live card owns the pending group. Once answered, pair replies by turn ID in the view only.
fn question_history(turns: &mut Vec<&Turn>, active: Option<&crate::types::Asks>) {
    if let Some(a) = active {
        let count = a.tabs.len().max(1);
        let start = turns.len().saturating_sub(count);
        let group = &turns[start..];
        if group.len() == count && group.iter().all(|t| t.kind == "question" && t.answer.is_empty())
            && (group.iter().any(|t| words(&t.text) == words(&a.text))
                || a.tab == count && a.options.first().is_some_and(|o| o == "Submit answers")) {
            turns.truncate(start);
        }
    }
    let paired = |t: &Turn| t.kind == "question" || (t.kind == "answer" && t.question != 0);
    for group in turns.chunk_by_mut(|a, b| paired(a) && paired(b)) {
        if group.len() >= 3 && group[0].kind == "question" && group[1].kind == "question"
            && group.iter().any(|t| t.kind == "answer") {
            group.sort_by_key(|t| if t.kind == "answer" { t.question } else { t.n });
        }
    }
}

/// The conversation as lines, as design V1 has it: what you said at the left after a ❯, each answer under its agent and model, what it thought and did
/// before answering one ▸ line (⌃O and ⌃T open it), the answer as markdown, its
/// time under it, and a handoff as a rule the baton runs on. With it, each fold's row and its key (its first
/// step), for ↵ on one to open it.
pub fn lines(app: &App) -> (Vec<Line<'static>>, Vec<(usize, String)>) {
    let thread = app.layout.thread();
    let copy = app.keys.shown("Y");
    let style = Content { chat: app.layout.mode == crate::tui::Mode::Chat, thread, copy: &copy };
    // A conversation taken up again after a switch has its earlier turns
    // already shown above the band: only what it wrote since is its own here.
    let fresh = |t: &&Turn| app.session.live_from.is_none_or(|from| crate::types::seconds(&t.at).is_none_or(|at| at >= from));
    let mut turns: Vec<&Turn> = app.session.before.iter().chain(app.session.live.values().map(|t| &**t).filter(fresh)).collect();
    let mut who = turns.iter().find(|t| t.kind == "switch").map_or(app.session.agent.clone(), |t| t.from.clone());
    let width = (app.reading as usize).saturating_sub(GUTTER);
    let mut out: Vec<Line<'static>> = Vec::new();
    // a subagent opened: its own thread in place of this one, a trail back over it; what
    // it was asked is said as its caller's, not yours
    let sub = app.sub_open.as_ref().and_then(|id| turns.iter().find(|t| t.kind == "sub" && t.to == *id).map(|t| (*t).clone()));
    let sub_turns: Vec<Turn> = match &sub {
        Some(t) => {
            let (mut own, running) = crate::readers::sub_thread(t);
            if let Some(first) = own.iter_mut().find(|x| x.kind == "asked") {
                first.kind = "said".into();
                first.text = format!("{} asked it: {}", app.session.agent, first.text);
            }
            let mut trail = vec![Span::styled(format!("{} ", app.session.agent), dim()), Span::styled("›  ", dim()), agent_mark(&app.session.agent), Span::styled(format!(" {}", t.from), Style::new().fg(accent()).bold()), Span::styled(format!("  {}", t.text), grey())];
            trail.push(if running { Span::styled(format!("    {SPINNING} at work"), Style::new().fg(accent())) } else { Span::styled("    ✓ done", Style::new().fg(Color::Green)) });
            out.push(Line::from(trail));
            out.push(Line::styled("─".repeat(width.min(120)), dim()));
            own
        }
        None => Vec::new(),
    };
    if sub.is_some() {
        turns = sub_turns.iter().collect();
        who = app.session.agent.clone();
    }
    // a long thread laid out from where it ends: its last `depth` turns, from a question asked (where an
    // exchange begins, nothing of the one before carried on), the rest a row saying they are there.
    // Scrolled up to, read up to or searched, more is laid out (App::earlier)
    let unlaid = if sub.is_none() { unlaid(&turns, app.depth) } else { 0 };
    // and the tool calls compressed behind them
    let earlier = unlaid + if unlaid > 0 { app.session.frozen() } else { 0 };
    app.earlier.set(earlier);
    if unlaid > 0 {
        if let Some(s) = turns[..unlaid].iter().rev().find(|t| t.kind == "switch") { who = s.to.clone(); }
        turns.drain(..unlaid);
        out.push(Line::styled(format!("↑ {earlier} earlier turns · scroll up to read them"), dim()));
        out.push(Line::default());
    } else if sub.is_none() && app.session.more_before() {
        out.push(Line::styled("↑ earlier turns · scroll up to read them", dim()));
        out.push(Line::default());
    }
    // the band the baton runs on: the last switch, while its agent starts
    let last_switch: Option<&Turn> = app.session.before.iter().rev().find(|t| t.kind == "switch");
    let mut folded: Vec<&Turn> = Vec::new();
    let (mut asked_at, mut elapsed, mut model) = (None, None, String::new());
    // where this answer's header is, once it has begun
    let mut head: Option<usize> = None;
    // mallee's handoff was the last thing said: the agent reading its file is mallee's doing, not shown
    let mut handed = false;
    // returns whether it drew the steps of the turn at work, on one line
    // a block of steps: each on a line of its own while unfolded, else counted on one, as design AA1 has it
    let keys = std::cell::RefCell::new(Vec::new());
    let flush = |folded: &mut Vec<&Turn>, out: &mut Vec<Line<'static>>| {
        if folded.is_empty() {
            return;
        }
        let key = format!("{}|{}", folded[0].at, folded[0].n);
        if app.opened_folds.contains(&key) {
            // opened alone: its count over it, ⌄ to close it, each step and thought under it
            let mut head = one_row(counted(folded), width.saturating_sub(2)).spans;
            head.push(Span::styled(OPENED, dim()));
            out.push(Line::from(head));
            keys.borrow_mut().push(key);
            for t in folded.iter() {
                if t.kind == "image" {
                    fold_picture(style, &t.text, width, out);
                } else if t.kind == "thought" {
                    thought_lines(&t.text, "  ", width, out);
                } else {
                    expanded_step(style, t, None, width, out);
                }
            }
        } else {
            // the › kept whole however the count is cut: it is what marks a fold
            let mut spans = one_row(counted(folded), width.saturating_sub(2)).spans;
            spans.push(Span::styled(FOLD, dim()));
            out.push(Line::from(spans));
            keys.borrow_mut().push(key);
        }
        folded.clear();
    };
    // an answer ends: its header says who and on what, a line under it how long it took
    // an answer's usage, each reply's latest (claude says a reply's so far, again and again): (reply, out, cost)
    let mut spent: Vec<(String, u64, f64)> = Vec::new();
    let close = |out: &mut Vec<Line<'static>>, head: &mut Option<usize>, who: &str, model: &str, elapsed: Option<i64>, spent: &mut Vec<(String, u64, f64)>, steps: &mut usize, done: bool| {
        let took_steps = std::mem::take(steps);
        let Some(h) = head.take() else { return };
        if h + 1 == out.len() && !thread.turn_stats {
            out.pop();
            spent.clear();
            return;
        }
        out[h] = header(who, model);
        // still being written: no footer yet, or it reads as finished with its reply not come
        if !done || !app.layout.thread().turn_stats {
            spent.clear();
            out.push(Line::default());
            return;
        }
        // its footer, as Delta ends a turn: how long it took (under a second says nothing: some agents keep
        // their times to the second), on what, what it wrote and cost
        let mut said: Vec<String> = Vec::new();
        if let Some(secs) = elapsed.filter(|s| *s > 0) {
            said.push(took(secs));
        }
        if !model.is_empty() {
            said.push(model_name(model));
        }
        let (tokens, cost) = spent.drain(..).fold((0, 0.0), |(t, c), (_, o, k)| (t + o, c + k));
        if tokens > 0 {
            said.push(format!("{} tokens", short(tokens)));
        }
        if cost >= 0.005 {
            said.push(format!("${cost:.2}"));
        }
        // how much it did on the way: every agent's transcript has that, where some keep no times
        if took_steps > 0 {
            said.push(format!("{took_steps} step{}", if took_steps == 1 { "" } else { "s" }));
        }
        if !said.is_empty() {
            // apart from the reply, as claude's "Worked for" line is
            if out.last().is_some_and(|l| l.width() > 0) { out.push(Line::default()); }
            let stats = said.join("  ·  ");
            let stats = if app.short_window && Span::raw(&stats).width() > width { said.join("  ") } else { stats };
            out.push(Line::styled(stats, HOME_META));
        }
        out.push(Line::default());
    };
    let last_turn: Option<*const Turn> = turns.last().map(|l| *l as *const Turn);
    question_history(&mut turns, app.session.state.asks.as_ref().filter(|_| sub.is_none()));
    // the images in what you said last, by name, and the last step a tool took: its read of one is not drawn again
    let mut sent_images: Vec<String> = Vec::new();
    let mut last_tool = String::new();
    let mut hidden_picture = false;
    // what each kind of turn cost to lay out, for the log when a layout is slow: each turn is charged
    // the time to the next one's start
    let mut costs: Vec<(String, Duration)> = Vec::new();
    let mut since = (Instant::now(), String::from("start"));
    let mut charge = |kind: &str, since: &mut (Instant, String)| {
        let spent = since.0.elapsed();
        match costs.iter_mut().find(|(k, _)| *k == since.1) {
            Some((_, d)) => *d += spent,
            None => costs.push((since.1.clone(), spent)),
        }
        *since = (Instant::now(), kind.to_string());
    };
    let mut steps = 0usize;
    for t in turns {
        charge(&t.kind, &mut since);
        // The live question card already shows this request. It isn't a permission prompt.
        if last_turn == Some(t as *const Turn) && t.status.is_empty() && matches!(t.kind.as_str(), "tool" | "did")
            && let Some(a) = &app.session.state.asks
            && (matches!(t.name.as_str(), "request_user_input" | "AskUserQuestion") || crate::asks::auto_notice(a)) { continue; }
        if matches!(t.kind.as_str(), "tool" | "did" | "sub") {
            steps += 1;
        }
        // the agent reading mallee's handoff file is mallee's doing, however it reads it (Read, cat, …)
        if matches!(t.kind.as_str(), "tool" | "did") && (t.text.contains("mallee/handoffs/") || (handed && t.text.starts_with("Read") && t.text.contains(".md"))) {
            handed = false;
            continue;
        }
        if matches!(t.kind.as_str(), "asked" | "switch" | "command") {
            flush(&mut folded, &mut out);
            close(&mut out, &mut head, &who, &model, elapsed.take(), &mut spent, &mut steps, true);
            model.clear();
            asked_at = crate::types::seconds(&t.at);
        } else if t.kind == "took" {
            if let Ok(ms) = t.text.parse::<u64>() {
                elapsed = Some((ms / 1000) as i64);
                asked_at = None;
            }
            continue;
        } else {
            if let Some(start) = asked_at && let Some(at) = crate::types::seconds(&t.at) {
                elapsed = Some(at - start);
            }
            // (what claude says itself of an error names no model: <synthetic>)
            if let Some(u) = t.usage.as_ref().filter(|u| app.layout.thread().turn_stats && !u.model.starts_with('<')) {
                model = u.model.clone();
                match spent.iter_mut().find(|s| !u.message.is_empty() && s.0 == u.message) {
                    Some(s) => (s.1, s.2) = (u.out, u.cost),
                    None => spent.push((u.message.clone(), u.out, u.cost)),
                }
            }
            if head.is_none() && matches!(t.kind.as_str(), "said" | "tool" | "did" | "thought" | "question") {
                out.push(Line::default());
                head = Some(out.len());
                out.push(Line::default());
            }
        }
        // An agent waiting for approval is at rest, but its requested tool hasn't run.
        if matches!(t.kind.as_str(), "tool" | "did") {
            last_tool = t.text.clone();
            if last_turn == Some(t as *const Turn) && t.status.is_empty() && app.session.state.asks.is_some() {
                flush(&mut folded, &mut out);
                let what = if t.name.is_empty() { "Tool" } else { &t.name };
                out.push(Line::styled(format!("? {what} requested · awaiting approval"), Style::new().fg(Color::Yellow)));
                continue;
            }
        }
        let done = !t.status.is_empty() || last_turn != Some(t as *const Turn) || !app.session.working() || !app.session.state.live.writing.is_empty();
        // a picture a tool showed (not one you sent, drawn with what you said) goes with the tool's steps
        let tools_picture = t.kind == "image" && !folded.is_empty();
        let one_you_sent = t.kind == "image" && !sent_images.is_empty() && sent_images.iter().any(|n| last_tool.contains(n.as_str()));
        if t.kind != "image" { hidden_picture = false; }
        if one_you_sent || hidden_picture {
            continue;
        }
        let mut output = None;
        let detail = match t.kind.as_str() {
            "tool" | "did" if done => {
                let (detail, preview) = thread.tool_detail(&who, &t.name);
                output = preview;
                let detail = if app.unfold_tools { thread.tools.toggled() } else { detail };
                Some(if detail == Detail::Hidden && matches!(t.status.as_str(), "error" | "rejected" | "interrupted") {
                    Detail::Folded
                } else { detail })
            }
            "thought" => Some(match if app.unfold_thought { thread.thoughts.toggled() } else { thread.thoughts } {
                // a summary of a line or two reads as claude shows it; longer reasoning stays folded
                Detail::Folded if short_thought(&t.text) => Detail::Expanded,
                d => d,
            }),
            "image" if tools_picture => Some(Detail::Folded),
            _ => None,
        };
        match detail {
            Some(Detail::Hidden) => { hidden_picture = t.kind != "thought"; continue; }
            Some(Detail::Folded) => { folded.push(t); continue; }
            _ => {}
        }
        flush(&mut folded, &mut out);
        match t.kind.as_str() {
            "asked" if (!app.session.handed.is_empty() && t.text == app.session.handed) || is_handoff(&t.text) => {
                handed = true;
                // only what was said with it: the handoff itself is the rule above
                if let Some((_, said)) = t.text.split_once(crate::handoff::SAID) {
                    out.push(Line::default());
                    yours(style, said, width, &mut out);
                }
            }
            // a subagent it sent: a card, its steps live while it works, one line once done
            "sub" => {
                let key = format!("sub|{}", t.to);
                sub_card(style, t, &who, width, &mut out);
                keys.borrow_mut().push(key);
            }
            "asked" if t.text.starts_with("[Request interrupted") => out.push(Line::styled("⏹ stopped", dim())),
            "asked" if t.text.starts_with("[mallee] ") => subs_news(style, &t.text, width, &mut out),
            // nothing said (a turn of only what mallee or the agent put in): no turn of yours
            "asked" if t.text.trim().is_empty() => {}
            "asked" => {
                out.push(Line::default());
                laid("asked", &t.text, width, &mut out, |o| yours(style, &t.text, width, o));
                sent_images = t.text.lines().filter_map(crate::dropped_image).filter_map(|p| p.rsplit('/').next().map(String::from)).collect();
            }
            "said" => {
                handed = false;
                out.push(Line::default());
                laid("said", &t.text, width, &mut out, |o| reply_lines(style, &t.text, width, o));
            }
            // a picture: pasted into the thread, or shown by a tool (a screenshot, an image it read)
            "image" => {
                out.push(Line::default());
                laid("image", &t.text, width, &mut out, |o| match thread.images.then(|| crate::review::picture(&t.text, width, 24)).flatten() {
                    Some(lines) => o.extend(lines),
                    None => o.push(Line::styled(format!("▣ {}", t.text), dim())),
                });
            }
            "thought" => thought_lines(&t.text, "", width, &mut out),
            "tool" | "did" if done => {
                // on its own, not under a fold's count: level with the words around it
                let mut step = Vec::new();
                expanded_step(style, t, output, width + 2, &mut step);
                out.extend(step.into_iter().map(|mut l| {
                    if let Some(first) = l.spans.first_mut() && let Some(rest) = first.content.strip_prefix("  ") {
                        first.content = rest.to_string().into();
                    }
                    l
                }));
            }
            "tool" | "did" => {
                // the step under way, on a line of its own: what it is doing, a command dim under a └
                // a command shows itself, as claude's tool line does; the status line says what it is doing
                let (doing, command) = running(&t.text);
                let (doing, command) = match command { Some(c) => (format!("$ {c}"), None), None => (doing, command) };
                let mut spans = vec![Span::styled(format!("{SPINNING} "), Style::new().fg(Color::Blue)), Span::styled(doing, grey())];
                if let Some(at) = crate::types::seconds(&t.at) {
                    spans.push(Span::styled(format!("{SINCE}{at}"), dim()));
                }
                out.push(one_row(spans, width));
                if let Some(c) = command {
                    out.push(one_row(vec![Span::styled("└ ", branch()), Span::styled(format!("$ {c}"), dim())], width));
                }
            }
            "question" if !thread.question_options => out.push(Line::styled(format!("? {}", t.text), Style::new().fg(Color::Yellow))),
            "question" => {
                let amber = Style::new().fg(Color::Yellow);
                // the question and its options wrapped inside the box, an option's rest under its words
                let room = width.saturating_sub(4).max(8);
                let mut rows: Vec<Line> = question_lines(&t.text, room).into_iter().map(Line::raw).collect();
                for (i, o) in t.options.iter().enumerate() {
                    for (k, part) in question_lines(o, room.saturating_sub(2)).into_iter().enumerate() {
                        let n = if k == 0 { format!("{} ", i + 1) } else { "  ".into() };
                        rows.push(Line::from(vec![Span::styled(n, amber.bold()), Span::styled(part, grey())]));
                    }
                }
                let inner = rows.iter().map(|r| r.width()).max().unwrap_or(0).min(room);
                out.push(Line::default());
                out.push(Line::styled(format!("╭{}╮", "─".repeat(inner + 2)), amber));
                for r in rows {
                    let pad = inner.saturating_sub(r.width());
                    let mut spans = vec![Span::styled("│ ", amber)];
                    spans.extend(r.spans);
                    spans.push(Span::styled(format!("{} │", " ".repeat(pad)), amber));
                    out.push(Line::from(spans));
                }
                out.push(Line::styled(format!("╰{}╯", "─".repeat(inner + 2)), amber));
            }
            "answer" => for (i, line) in question_lines(&t.text, width.saturating_sub(2)).into_iter().enumerate() {
                let mark = if i == 0 { "→ " } else { "  " };
                out.push(Line::styled(format!("{mark}{line}"), Style::new().fg(accent())));
            },
            // a commit carries its hash and subject, no text: "◆ 1a2b3c4 fix the parser", on one row
            "commit" if thread.commits => out.push(one_row(vec![
                Span::styled("◆ ", Style::new().fg(Color::Green)),
                Span::styled(format!("{} ", t.hash), dim()),
                Span::raw(if t.subject.is_empty() { t.text.clone() } else { t.subject.clone() }),
            ], width)),
            "compacted" if thread.compactions => {
                let was = t.text.parse().unwrap_or(0);
                let left = t.usage.as_ref().map_or(0, |u| u.input);
                out.push(Line::styled(format!("⎯ compacted · {} → {}", short(was), short(left)), dim()));
            }
            "switch" => {
                // the rule the conversation changed hands on, the baton running on it while the agent starts
                out.push(Line::default());
                let last = last_switch.is_some_and(|l| std::ptr::eq(l, t));
                // waiting for what is said next: the dot at the start; then running
                let running = if last && app.session.hand_next.is_some() { Some(0.0) } else { app.session.hand_started.filter(|_| last).map(run_for) };
                let mid = if t.from != t.to {
                    baton(Some(&t.from), &t.to, running)
                } else {
                    let mut v = logo(&t.from);
                    v.push(Span::styled(t.from.clone(), Style::new().fg(color(&t.from)).bold()));
                    v
                };
                // only the two agents and the ball: what happened is plain from them
                let w: usize = mid.iter().map(|s| s.width()).sum::<usize>() + 2;
                let side = width.saturating_sub(w) / 2;
                let mut spans = vec![Span::styled(format!("{} ", "─".repeat(side)), branch())];
                spans.extend(mid);
                spans.push(Span::styled(format!(" {}", "─".repeat(width.saturating_sub(w + side))), branch()));
                out.push(Line::from(spans));
                who = t.to.clone();
            }
            kind => {
                if let Some(format) = thread.event_format(&who, kind) {
                    let text = if t.text.is_empty() { &t.output } else { &t.text };
                    let reply = (kind == "command" && !t.note.is_empty()).then_some(t.note.as_str());
                    let title = if reply.is_some() { text.lines().next().unwrap_or("") } else { kind };
                    let mut label = format!("◇ {who} · {title}");
                    label.retain(|c| !c.is_control());
                    out.push(Line::styled(cut(&label, width), dim()));
                    output_preview(style, format, reply.unwrap_or(text), t.lines, width, &mut out);
                }
            }
        }
    }
    flush(&mut folded, &mut out);
    // the reply as the agent's screen shows it being written, until its transcript has it
    // the agent's screen echoes what was said to it over lines like its reply's: those are not the reply
    let sent = {
        let asked = app.session.live.values().map(|t| &**t).rev().find(|t| t.kind == "asked").map_or("", |t| t.text.as_str());
        words(&format!("{} {} {asked}", app.session.handed, app.session.pending.as_deref().unwrap_or("")))
    };
    let writing = not_echo(&app.session.state.live.writing, &sent);
    let writing = &writing;
    let last_said = app.session.live.values().map(|t| &**t).rev().find(|t| t.kind == "said").map_or("", |t| t.text.as_str());
    if app.session.working() && !writing.is_empty() && !last_said.trim_start().starts_with(writing.lines().next().unwrap_or("")) {
        let mut said = Vec::new();
        reply_lines(style, writing, width, &mut said);
        out.push(Line::default());
        // as the answer will read: only the cursor at its end says it is still being written
        out.extend(said);
        if let Some(l) = out.last_mut() {
            l.spans.push(Span::styled("▍", Style::new().fg(Color::Yellow)));
        }
    }
    // a question open is the turn still going: no stats under it yet
    if app.session.working() || app.session.state.asks.is_some() {
        // the answer has begun: its header says who already
        if let Some(h) = head {
            let m = if model.is_empty() && who == app.session.agent { app.session.model.clone() } else { model.clone() };
            out[h] = header(&who, &m);
        }
    } else if app.session.pending.is_none() {
        let model = if model.is_empty() && who == app.session.agent { app.session.model.clone() } else { model };
        close(&mut out, &mut head, &who, &model, elapsed, &mut spent, &mut steps, !app.session.working());
    }
    // what was said and is on its way: the agent has it, or is starting with it (not mallee's handoff)
    let starting_with = app.session.starting.as_ref().and_then(|s| s.words.as_ref()).filter(|w| !is_handoff(w) && app.session.pending.is_none());
    if let Some(p) = app.session.pending.as_ref().or(starting_with).filter(|p| !p.trim().is_empty()) {
        out.push(Line::default());
        yours(style, p, width, &mut out);
    }
    // an agent starting, or reading what it was handed: the mallee waits where its answer will be
    // at work on what was just said, or starting with it, before its transcript shows the answer:
    // its header says who answers (what goes on is the title line's to say, the mallee's)
    let streaming = app.session.working() && !writing.is_empty();
    if app.session.state.asks.is_none() && !streaming && ((app.session.working() && (head.is_none() || app.session.pending.is_some())) || (app.session.hand_started.is_some() && head.is_none())) {
        out.push(Line::default());
        // not a mark alone: a spinner by it says the answer is on its way
        out.push(header(&app.session.agent, &app.session.model));
        out.push(Line::styled(SPINNING, Style::new().fg(Color::Blue)));
    }
    charge("end", &mut since);
    laid_done();
    costs.sort_by_key(|(_, d)| std::cmp::Reverse(*d));
    COSTS.with(|c| *c.borrow_mut() = costs.iter().take(4).map(|(k, d)| format!("{k} {}ms", d.as_millis())).collect::<Vec<_>>().join(", "));
    // never two blank lines running, none at the ends
    let blank = |l: &Line| l.spans.iter().all(|s| s.content.trim().is_empty());
    // doubled and leading blanks guttered() folds away
    while out.last().is_some_and(blank) {
        out.pop();
    }
    let compact = thread.compact || app.short_window;
    if compact { out.retain(|line| !line.spans.is_empty()); }
    let out = guttered(out, app.layout.mode == crate::tui::Mode::Canvas && !compact);
    // each fold drawn in order, its key in the same order: put together here, once
    let folds = out.iter().enumerate().filter(|(_, l)| is_fold(l)).map(|(i, _)| i).zip(keys.into_inner()).collect();
    (out, folds)
}

thread_local! {
    /// The kinds of turn the last layout spent most on, and how long: for the log of a slow one.
    pub static COSTS: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// A subagent sent, as Delta shows one: at work, a card with its last steps under it; done, one line
/// with how many steps it took and the first words of what it found. ↵ on it (› ends its line) opens its thread.
fn sub_card(style: Content<'_>, t: &Turn, who: &str, width: usize, out: &mut Vec<Line<'static>>) {
    // its agent's mark first, so a glance tells which agent works; its state at the row's end
    let mark = agent_mark(who);
    let (own, running) = crate::readers::sub_thread(t);
    let steps: Vec<&Turn> = own.iter().filter(|x| x.kind == "tool").collect();
    let n = steps.len();
    let cyan = Style::new().fg(accent());
    out.push(Line::default());
    if running {
        out.push(Line::from(vec![
            Span::styled("╭─ ", dim()),
            mark,
            Span::styled(format!(" {}", t.from), cyan.bold()),
            Span::styled(format!(" · {}", cut(&t.text, width.saturating_sub(30))), Style::new().bold()),
            Span::styled(format!("  {SPINNING} {n} step{}", if n == 1 { "" } else { "s" }), cyan),
            Span::styled(FOLD, dim()),
        ]));
        for st in steps.iter().rev().take(if style.thread.subagent_steps { 4 } else { 0 }).rev() {
            let mut row = step_row(st).spans;
            row.insert(0, Span::styled("│", dim()));
            // one row each, inside the card's edge
            out.push(one_row(row, width));
        }
        out.push(Line::styled("╰─ Open thread", dim()));
    } else {
        // what it found: its last words, else what came back to its caller (not that it was sent off)
        let words = own.iter().rev().find(|x| x.kind == "said").map(|x| x.text.clone()).filter(|w| !w.trim().is_empty());
        // claude's answer to the call is what it found; another agent's says only that it was sent
        let words = words.unwrap_or_else(|| if t.note.contains(':') || t.output.starts_with("Async agent launched") { String::new() } else { t.output.clone() });
        // its first line with words in it: a report's heading, without the marks
        let found = words.lines().find(|l| l.chars().any(char::is_alphanumeric)).unwrap_or("").trim_start_matches(['#', ' ']).replace("**", "").replace('`', "");
        let failed = t.status == "error";
        let head = format!("◇ {} · {}", t.from, t.text);
        // stopped: its call cut short, or sent off to run on its own and never handing back
        let stopped = matches!(t.status.as_str(), "rejected" | "interrupted")
            || (t.output.starts_with("Async agent launched") && !t.note.is_empty() && !own.iter().any(|x| x.note == "handback"));
        let tail = format!("  {} {n} step{}{}", if failed { "✕ failed ·" } else if stopped { "⏹ stopped ·" } else { "✓" }, if n == 1 { "" } else { "s" }, if found.is_empty() { "" } else { " · " });
        let room = width.saturating_sub(head.chars().count() + tail.chars().count() + 4);
        // one row however narrow: what it found where there is room for some of it, the task cut before the count
        let found = if room >= 8 { cut(&found, room) } else { String::new() };
        let tail = if found.is_empty() { tail.trim_end_matches(" · ").to_string() } else { tail };
        let mut row = one_row(vec![
            mark,
            Span::styled(format!(" {}", t.from), Style::new().fg(Color::Green).bold()),
            Span::styled(format!(" · {}", t.text), Style::new().bold()),
        ], width.saturating_sub(tail.chars().count() + found.chars().count() + FOLD.chars().count())).spans;
        row.extend([
            Span::styled(tail, Style::new().fg(if failed { Color::Red } else if stopped { Color::Yellow } else { Color::Green })),
            Span::styled(found, grey()),
            Span::styled(FOLD, dim()),
        ]);
        out.push(Line::from(row));
    }
}

/// A thought, dim and slanted after a ∴, its words wrapped under the first and its `code` drawn as code.
fn thought_lines(text: &str, lead: &str, width: usize, out: &mut Vec<Line<'static>>) {
    let style = dim().add_modifier(Modifier::ITALIC);
    for para in text.lines().filter(|l| !l.trim().is_empty()) {
        for (i, row) in wrap(para.trim(), width.saturating_sub(lead.len() + 2)).into_iter().enumerate() {
            let mut spans = vec![Span::styled(format!("{lead}{}", if i == 0 { "∴ " } else { "  " }), style)];
            spans.extend(inline(&row, style));
            out.push(Line::from(spans));
        }
    }
}

fn short_thought(text: &str) -> bool {
    text.trim().chars().count() <= 240 && text.lines().filter(|l| !l.trim().is_empty()).count() <= 2
}

/// The end of a line of steps folded away: a click (or ⌃O) opens them.
const FOLD: &str = " ›";
/// Ends a fold opened alone.
const OPENED: &str = " ⌄";

fn expanded_step(style: Content<'_>, t: &Turn, output: Option<Output>, width: usize, out: &mut Vec<Line<'static>>) {
    out.push(step_row(t));
    let auto = output.is_none() || t.output.is_empty();
    // Older transcripts keep only trimmed, nonblank additions. Never infer removed
    // lines from today's checkout, which may have changed since the turn.
    let shell = matches!(t.name.to_ascii_lowercase().as_str(), "bash" | "shell" | "exec_command" | "shell_command");
    let (kind, text) = if auto && (t.output.starts_with("diff --git ") || t.output.starts_with("--- ") && t.output.contains("\n+++ ")) {
        ("diff · output", t.output.clone())
    } else if auto && !t.patch.is_empty() {
        return said_patch(&t.patch, width, out);
    } else if auto && !t.wrote.is_empty() {
        ("diff · additions", t.wrote.iter().map(|l| format!("+{l}")).collect::<Vec<_>>().join("\n"))
    } else {
        // a command of several lines whole, then what it printed
        if auto && shell {
            // the step row shows its first line; the rest under it, as typed
            let rest: Vec<&str> = t.note.lines().skip(1).collect();
            for (i, l) in rest.iter().take(4).enumerate() {
                let l = if i == 3 && rest.len() > 4 { "…" } else { l };
                out.push(Line::styled(format!("      {}", cut(l, width.saturating_sub(6))), dim()));
            }
        }
        if let Some(format) = output { return output_preview(style, format, &t.output, t.lines, width, out); }
        if style.thread.output_lines > 0 { said_output(&t.output, t.lines, style.thread.output_lines.into(), width, out); }
        return;
    };
    literal_block(style, kind, &text, width, out);
}

/// An edit as the agent's hunks say it, as claude shows it: each line numbered where the hunks say
/// where (a removed one by where it was, the rest by where they are now), removed in red, added in
/// green, hunks apart by ⋮; a patch of several files (codex's) names each.
fn said_patch(patch: &str, width: usize, out: &mut Vec<Line<'static>>) {
    const MOST: usize = 24;
    let (mut old, mut new, mut drawn, mut left, mut hunk) = (0u64, 0u64, 0usize, 0usize, false);
    let many = patch.lines().filter(|l| l.starts_with("*** ")).count() > 1;
    // the widest number: the last line a hunk reaches (its start and count, less one)
    let digits = patch.lines().filter_map(|l| l.strip_prefix("@@ -")).filter_map(|h| {
        let (o, rest) = h.split_once(' ')?;
        let n = |x: &str| x.split(',').map(|v| v.trim_start_matches('+').parse::<u64>().unwrap_or(0)).sum::<u64>().saturating_sub(1);
        Some(n(o).max(n(rest.split_once(' ')?.0)).to_string().len() + 1)
    }).max().unwrap_or(0);
    let mut push = |line: Line<'static>, out: &mut Vec<Line<'static>>| {
        if drawn == MOST { left += 1 } else { drawn += 1; out.push(line) }
    };
    for l in patch.lines() {
        if let Some(file) = l.strip_prefix("*** ") {
            hunk = false;
            if many { push(Line::styled(format!("    {file}"), grey()), out); }
            continue;
        }
        if let Some(h) = l.strip_prefix("@@") {
            if hunk { push(Line::styled(format!("    {:>w$}", "⋮", w = digits.saturating_sub(1)), dim()), out); }
            hunk = true;
            if let Some((o, rest)) = h.strip_prefix(" -").and_then(|h| h.split_once(' ')) {
                let start = |x: &str| x.split(',').next().and_then(|v| v.trim_start_matches('+').parse::<u64>().ok()).unwrap_or(1);
                (old, new) = (start(o), start(rest));
            }
            continue;
        }
        hunk = true;
        let (sign, body) = l.split_at(l.char_indices().nth(1).map_or(l.len(), |(i, _)| i));
        let n = match sign { "-" => { old += 1; old - 1 } "+" => { new += 1; new - 1 } _ => { old += 1; new += 1; new - 1 } };
        let style = match sign { "-" => Style::new().fg(Color::Red), "+" => Style::new().fg(Color::Green), _ => Style::new() };
        let mut body = body.replace('\t', "    ");
        body.retain(|c| !c.is_control());
        let number = if digits > 0 { format!("{n:>w$} ", w = digits - 1) } else { String::new() };
        // a long line wrapped under itself, as claude wraps it, not cut
        let room = width.saturating_sub(digits + 6).max(8);
        let chars: Vec<char> = body.chars().collect();
        // at the last space that fits, a word cut only where none does
        let mut pieces: Vec<String> = Vec::new();
        let mut at = 0;
        while at < chars.len() {
            let mut end = (at + room).min(chars.len());
            if end < chars.len() && let Some(sp) = chars[at..end].iter().rposition(|c| *c == ' ').filter(|&i| i > 0) { end = at + sp + 1; }
            pieces.push(chars[at..end].iter().collect());
            at = end;
        }
        let many = pieces.len() > 4;
        for (k, chunk) in pieces.into_iter().enumerate().take(4) {
            let chunk = if k == 3 && many { cut(&format!("{}…", chunk.trim_end()), room) } else { chunk.trim_end().to_string() };
            let lead = if k == 0 { format!("    {number}") } else { " ".repeat(4 + number.chars().count()) };
            push(Line::from(vec![
                Span::styled(lead, dim()),
                Span::styled(format!("{}{chunk}", if k == 0 { sign } else { " " }), style),
            ]), out);
        }
        if chars.is_empty() { push(Line::from(vec![Span::styled(format!("    {number}"), dim()), Span::styled(sign.to_string(), style)]), out); }
    }
    if left > 0 { out.push(Line::styled(format!("    … +{left} line{}", if left == 1 { "" } else { "s" }), dim())); }
}

/// What a tool printed, dim under a ⎿: its last lines (all a transcript keeps), how many came before.
fn said_output(text: &str, lines: u64, limit: usize, width: usize, out: &mut Vec<Line<'static>>) {
    let all: Vec<&str> = text.trim_end().lines().collect();
    let mut shown = &all[all.len().saturating_sub(limit)..];
    while shown.first().is_some_and(|l| l.trim().is_empty()) { shown = &shown[1..]; }
    if shown.is_empty() { return; }
    let more = (lines as usize).max(all.len()).saturating_sub(shown.len());
    let mut rows: Vec<String> = shown.iter().map(|l| { let mut l = l.replace('\t', "  "); l.retain(|c| !c.is_control()); l }).collect();
    if more > 0 { rows.insert(0, format!("… +{more} line{}", if more == 1 { "" } else { "s" })); }
    for (i, l) in rows.iter().enumerate() {
        out.push(Line::styled(format!("    {} {}", if i == 0 { "⎿" } else { " " }, cut(l, width.saturating_sub(6))), dim()));
    }
}

fn output_preview(style: Content<'_>, format: Output, text: &str, lines: u64, width: usize, out: &mut Vec<Line<'static>>) {
    if text.is_empty() { return; }
    let limit = match style.thread.output_lines { 0 => 8, n => usize::from(n) };
    let mut preview = text.lines().take(limit).map(|s| cut(s, 160)).collect::<Vec<_>>().join("\n");
    preview.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    let retained = text.lines().count();
    if lines > retained as u64 { preview.insert_str(0, "…\n"); }
    if retained > limit { preview.push_str("\n…"); }
    match format {
        Output::Markdown => said_lines(style, &preview, width, out),
        Output::Diff => literal_block(style, "diff · output", &preview, width, out),
        Output::Text => literal_block(style, "text · output", &preview, width, out),
    }
}

fn literal_block(style: Content<'_>, kind: &str, text: &str, width: usize, out: &mut Vec<Line<'static>>) {
    // A command can itself contain Markdown. Its contents must stay literal.
    let longest = text.lines().map(|l| l.trim_start().chars().take_while(|c| *c == '`').count()).max().unwrap_or(0);
    let fence = "`".repeat(3.max(longest + 1));
    said_lines(style, &format!("{fence}{kind}\n{text}\n{fence}"), width, out);
}

/// A step of a fold opened: ✗ when it failed, else •, and what it did.
fn step_row(t: &Turn) -> Line<'static> {
    let (verb, rest) = t.text.split_once(' ').unwrap_or((t.text.as_str(), ""));
    // a sign says what it did, as Delta's tool cards do; the verb then said by it, not again
    let sign = match verb {
        "Read" => Some("≡"),
        "Edited" | "Wrote" | "Updated" | "Created" => Some("✎"),
        "Ran" => Some("$"),
        "Searched" | "Grep" | "Glob" => Some("⌕"),
        "Listed" => Some("▸"),
        "Fetched" => Some("⇣"),
        _ => None,
    };
    let failed = t.status == "error";
    let style = if failed { Style::new().fg(Color::Red) } else { dim() };
    let mut spans = vec![Span::styled(format!("  {} ", if failed { "✗" } else { sign.unwrap_or("◎") }), style)];
    match sign {
        Some(_) if !rest.is_empty() => spans.extend(tool_spans(rest).into_iter().map(|s| if s.content.starts_with(['+', '−', ' ']) { s } else { s.style(grey()) })),
        _ => spans.extend(tool_spans(&t.text)),
    }
    if failed {
        spans.push(Span::styled("  failed", Style::new().fg(Color::Red)));
    } else if matches!(t.status.as_str(), "rejected" | "interrupted") {
        spans.push(Span::styled(format!("  {}", t.status), Style::new().fg(Color::Yellow)));
    }
    Line::from(spans)
}

/// The signs a step of an opened fold starts with (what a click on one opens or closes).
const STEP_SIGNS: [&str; 10] = ["≡", "✎", "$", "⌕", "▸", "⇣", "◎", "✗", "•", "∴"];

fn is_step(s: &Span) -> bool {
    s.content.strip_prefix("  ").is_some_and(|r| STEP_SIGNS.iter().any(|g| r.starts_with(g)))
}

/// A picture a tool showed, in its opened fold: under its steps, smaller than one said in the thread.
fn fold_picture(style: Content<'_>, path: &str, width: usize, out: &mut Vec<Line<'static>>) {
    match style.thread.images.then(|| crate::review::picture(path, width.saturating_sub(4), 12)).flatten() {
        Some(lines) => out.extend(lines.into_iter().map(|mut l| {
            l.spans.insert(0, Span::raw("    "));
            l
        })),
        None => out.push(Line::styled(format!("    ▣ {path}"), dim())),
    }
}

/// A fold's line: thinking and tool calls counted, closed (›) or opened alone (⌄).
fn is_fold(l: &Line) -> bool {
    l.spans.last().is_some_and(|s| s.content == FOLD || s.content == OPENED)
}

/// Text with its spaces as one: for telling whether one is part of another.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What an agent's screen shows it writing, without the lines at its start that
/// are what was said to it (`sent`, its spaces as one), echoed back.
fn not_echo(writing: &str, sent: &str) -> String {
    let lines: Vec<&str> = writing.lines().collect();
    // (a short line, Done., may be in what was said and be the reply all the same)
    let echoed = |l: &str| l.trim().is_empty() || (words(l).len() >= 8 && sent.contains(&words(l)));
    let from = lines.iter().position(|l| !echoed(l)).unwrap_or(lines.len());
    lines[from..].join("\n")
}

pub use crate::handoff::is_handoff;

/// Draws lines bottom-up into area, each wrapped, `scroll` rows up from the end.
fn draw_lines(app: &App, frame: &mut Frame, area: Rect, lines: &[Line<'static>], scroll: usize) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let w = area.width;
    let mut skip = scroll;
    let mut y = area.bottom();
    // reading as vim does: the line in hand lit, the lines chosen shaded
    let lit = |i: usize| -> Style {
        match &app.nav {
            Some(n) if i == n.at.min(lines.len().saturating_sub(1)) => Style::new().bg(Color::Indexed(238)),
            Some(n) if n.anchor.is_some() && (n.chosen().0..=n.chosen().1).contains(&i) => Style::new().bg(Color::Indexed(236)),
            _ => Style::new(),
        }
    };
    let g = GUTTER as u16;
    for (i, line) in lines.iter().enumerate().rev() {
        // the gutter drawn on its own, the words wrapped beside it: a long line's next rows keep its column
        let line = live(line);
        let (mark, words) = gutter_split(&line);
        // Move the gutter and the selectable text together, without adding spaces to copied text.
        let offset = if line.alignment == Some(ratatui::layout::Alignment::Right) { w.saturating_sub(line.width().min(w as usize) as u16) } else { 0 };
        let area = Rect::new(area.x + offset, area.y, w - offset, area.height);
        let h = app.height(i, w);
        let w = area.width;
        if skip >= h as usize {
            skip -= h as usize;
            continue;
        }
        let h = h - skip as u16;
        skip = 0;
        let soft = line.spans.last().is_some_and(|s| s.content.is_empty() && s.style == WRAPPED);
        for row in (y.saturating_sub(h).max(area.y)..y).rev() {
            let rect = Rect::new(area.x + g, row, w.saturating_sub(g), 1);
            app.rows.borrow_mut().push((rect, row + 1 < y || soft));
        }
        if y < area.y + h {
            let shown = y - area.y;
            if shown > 0 {
                let p = Paragraph::new(words).wrap(Wrap { trim: false }).scroll((h - shown, 0)).style(lit(i));
                frame.render_widget(p, Rect { x: area.x + g, y: area.y, width: w.saturating_sub(g), height: shown });
            }
            break;
        }
        y -= h;
        // what was done before an answer, folded: a click opens it, and every other one
        let first = line.spans.get(1);
        if line.spans.last().is_some_and(|s| s.content == FOLD) || first.is_some_and(is_step) {
            hit(app, area.x, y, line.width().min(w as usize) as u16, 1, Hit::Fold);
        }
        frame.render_widget(Paragraph::new(mark).style(lit(i)), Rect { x: area.x, y, width: g.min(w), height: 1 });
        frame.render_widget(Paragraph::new(words).wrap(Wrap { trim: false }).style(lit(i)), Rect { x: area.x + g, y, width: w.saturating_sub(g), height: h });
    }
}

/// Use the final cells so styled backgrounds and wide glyphs agree with the clipboard.
pub fn mouse_selection(frame: &mut Frame, rows: &[(Rect, bool)], sel: &crate::Selection) -> String {
    let from = sel.start.min(sel.end);
    let to = sel.start.max(sel.end);
    let buf = frame.buffer_mut();
    let mut text = String::new();
    let mut soft = false;
    for &(rect, wraps) in rows.iter().rev() {
        if rect.y < from.0 || rect.y > to.0 { continue; }
        let mut line = String::new();
        let mut x = rect.x;
        while x < rect.right() {
            let cell = &mut buf[(x, rect.y)];
            let next = x + (Span::raw(cell.symbol()).width() as u16).max(1);
            if (rect.y, next - 1) >= from && (rect.y, x) <= to {
                line.push_str(cell.symbol());
                cell.set_bg(Color::Indexed(31)).set_fg(Color::White);
            }
            x = next;
        }
        if soft {
            text.push(' ');
            text.push_str(line.trim());
        } else {
            if !text.is_empty() { text.push('\n'); }
            text.push_str(line.trim_end());
        }
        soft = wraps;
    }
    text
}

/// The thread's lines as text, without the gutter its marks are in: for reading and copying them as vim does.
pub fn plain(lines: &[Line]) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            let words = &l.spans[l.spans.len().min(1)..];
            // a code block's head is not text to copy; its rows are their code, the panel's pad left out
            if words.first().is_some_and(|s| s.style.bg == Some(PANEL_HEAD)) {
                return String::new();
            }
            if words.first().is_some_and(|s| s.style.bg == Some(PANEL) && s.content == PAD) {
                let code: String = words[1..].iter().map(|s| s.content.as_ref()).collect::<String>().trim_end().to_string();
                return if code.is_empty() { EMPTY_CODE.to_string() } else { code };
            }
            let soft = words.last().is_some_and(|s| s.content.is_empty() && s.style == WRAPPED);
            let text: String = words.iter().map(|s| s.content.as_ref()).collect();
            if soft { format!("{}{SOFT}", text.trim_end()) } else { text }
        })
        .collect()
}

/// A thread line's gutter (its first span, GUTTER wide) and its words.
fn gutter_split<'a>(line: &Line<'a>) -> (Line<'a>, Line<'a>) {
    let mut words = line.clone();
    let mark = if words.spans.is_empty() { Span::raw("") } else { words.spans.remove(0) };
    (Line::from(mark), words)
}

/// How many rows a thread line takes at `width`: its words wrapped beside its gutter.
pub fn rows(line: &Line, width: u16) -> u16 {
    let (_, words) = gutter_split(line);
    Paragraph::new(words).wrap(Wrap { trim: false }).line_count(width.saturating_sub(GUTTER as u16).max(1)).max(1) as u16
}

// ---- the prompt and the status line ----------------------------------------------

/// The prompt line: the agent's name in its colour, then what you type. A
/// question takes it; the ribbon takes it while you choose an agent.
fn prompt(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, n: u16) {
    if app.overlay == Overlay::Ribbon {
        ribbon(app, frame, x, y, w);
        return;
    }
    if let Some(a) = asking(app) {
        return question(app, frame, x, y, w, n, a);
    }
    let asks = app.session.state.asks.as_ref().filter(|a| !a.options.is_empty());
    let (head, hint): (Vec<Span>, String) = if app.overlay == Overlay::Timeline {
        (vec![Span::from("↑ ").bold()], "find a conversation".into())
    } else if app.overlay == Overlay::Palette && !app.popup_choices.is_empty() {
        (vec![Span::styled("› ", home_key().bold())], "Search popups…".into())
    } else if app.overlay == Overlay::Palette {
        (vec![Span::styled(format!("{} ", app.keys.shown("ctrl-k")), Style::new().fg(accent()).bold())], "a command, or a conversation here".into())
    } else if app.overlay == Overlay::Memory {
        (vec![Span::styled("/memory ", Style::new().fg(accent())), Span::styled("keep: ", dim())], "a fact every agent here should start with".into())
    } else {
        // an agent starting or reading what it was handed: the title line's mallee says so
        let hint = if app.session.starting.is_some() || (app.session.hand_started.is_some() && app.session.hand_next.is_none() && !app.session.handed.is_empty() && app.session.working()) {
            String::new()
        } else if app.dash && !app.dash_card {
            format!("i  tell the main agent · / what {} does", "mallee")
        } else if app.dash {
            "tell the main agent what to do".to_string()
        } else if app.koala_welcome() {
            " What should koala work on?".to_string()
        } else if app.session.home() {
            format!("What should {} work on?", app.session.agent)
        } else if app.session.working() {
            format!("{} · {}", app.keys.hint("enter", "steers"), app.keys.hint("alt-enter", "queues"))
        } else {
            // the choices its reply ends on, each by its key; else where every command is
            let offered = app.offered();
            if offered.is_empty() { format!("Message {}…", app.agent_name()) } else { offered.iter().enumerate().map(|(i, o)| format!("⌥{} {o}", i + 1)).collect::<Vec<_>>().join("   ") }
        };
        // the mode, the agent and its model are under the card, not in it
        if !app.koala_welcome() && !app.dash {
            (canvas_lead(), if hint.is_empty() { hint } else { format!(" {hint}") })
        } else {
            (vec![Span::styled("❯ ", Style::new().fg(accent()))], hint)
        }
    };
    let _ = asks;
    let hw: u16 = head.iter().map(|s| s.width() as u16).sum();
    if app.input.text.is_empty() {
        let mut spans = head;
        spans.push(Span::styled(hint, HOME_META));
        put(frame, x, y, w, Line::from(spans));
        hit(app, x + hw, y, w.saturating_sub(hw), 1, Hit::Draft(0, 0));
        if app.home_pick.is_none() && app.layout_edit.is_none() { frame.set_cursor_position((x + hw, y)); }
        return;
    }
    // the composer: wrapped under itself, its rows starting where the words do
    let (rows, (cr, cc)) = app.input.rows_at(w.saturating_sub(hw).max(10) as usize);
    let chosen = app.vim_chosen();
    let skip = (cr + 1).saturating_sub(n as usize);
    for (i, row) in rows.iter().skip(skip).take(n as usize).enumerate() {
        let mut spans = if i == 0 { head.clone() } else { vec![Span::from(" ".repeat(hw as usize))] };
        spans.extend(lit_row(row, &chosen));
        hit(app, x + hw, y + i as u16, w.saturating_sub(hw), 1, Hit::Draft(row.0, row.1.chars().count()));
        let line = Line::from(spans);
        put(frame, x, y + i as u16, w, line);
    }
    if app.layout_edit.is_none() { frame.set_cursor_position((x + hw + cc as u16, y + (cr - skip) as u16)); }
}

fn canvas_lead() -> Vec<Span<'static>> {
    let you = crate::review::mark("you").unwrap_or_else(|| Span::styled("❯", home_key().bold()));
    let pad = GUTTER.saturating_sub(you.width());
    vec![you, Span::raw(" ".repeat(pad))]
}

/// Menu search fields borrow the prompt. Mode choices leave the actual draft in place.
fn draft_visible(app: &App) -> bool {
    matches!(app.overlay, Overlay::None | Overlay::Modes | Overlay::Split(_) | Overlay::Subs)
}

/// One wrapping pass for both layouts, including cursor and mouse positions around images.
struct Draft {
    lines: Vec<(Line<'static>, Option<Hit>)>,
    cursor: (usize, usize),
    width: u16,
    send: Option<String>,
}

fn draft(app: &App, w: u16) -> Draft {
    let label = format!(" {} ", app.keys.button("Send", "enter"));
    let len = Span::raw(&label).width() as u16;
    let send = (draft_visible(app) && w >= len + 16 && !app.session.disconnected() && !app.session.unconfirmed()).then_some(label);
    let w = if send.is_some() { w - len - 2 } else { w };
    if app.koala_welcome() || !draft_visible(app) || app.input.text.is_empty() {
        return Draft { lines: Vec::new(), cursor: (0, 0), width: w, send };
    }
    let width = w.saturating_sub(GUTTER as u16).max(1) as usize;
    let (rows, (cr, cc)) = app.input.rows_at(width);
    // vim's visual mode: the chosen words lit, in characters
    let chosen = app.vim_chosen();
    // each image under the row its tag ends on, found where it sits in the draft (its first [Image #n]),
    // not by the rows' text: a tag wrapped over two rows is still found, one typed again not drawn twice
    let under: Vec<(usize, usize)> = (0..app.input.images.len())
        .filter_map(|k| {
            let tag = format!("[Image #{}]", k + 1);
            let at = app.input.text.find(&tag)?;
            let mut c = app.input.clone();
            c.at = app.input.text[..at].chars().count() + tag.chars().count() - 1;
            Some((c.layout(width).1 .0, k))
        })
        .collect();
    let mut out = Vec::new();
    let mut cursor = (0, cc);
    for (i, row) in rows.iter().enumerate() {
        if i == cr {
            cursor.0 = out.len();
        }
        let mut line = if i == 0 { canvas_lead() } else { vec![Span::raw(" ".repeat(GUTTER))] };
        line.extend(lit_row(row, &chosen));
        out.push((Line::from(line), Some(Hit::Draft(row.0, row.1.chars().count()))));
        for &(_, k) in under.iter().filter(|(r, _)| *r == i) {
            let path = &app.input.images[k];
            for mut l in crate::review::picture(path, width, 12).unwrap_or_default() {
                l.spans.insert(0, Span::raw(" ".repeat(GUTTER)));
                out.push((l, None));
            }
            out.push((Line::from(vec![Span::raw(" ".repeat(GUTTER)), Span::styled(format!("[Image #{}]  {}", k + 1, path.rsplit('/').next().unwrap_or(path)), HOME_META)]), None));
        }
    }
    Draft { lines: out, cursor, width: w, send }
}

impl Draft {
    fn draw(self, app: &App, frame: &mut Frame, area: Rect, skip: usize, pad: u16, quiet: bool) {
        if area.is_empty() { return; }
        let (x, y, w) = (area.x, area.y, self.width);
        let home = app.koala_welcome();
        let inline = app.canvas_on() && !home;
        if !inline && draft_visible(app) {
            let margin = u16::from(home);
            let rect = Rect::new(x - margin, y.saturating_sub(pad), area.width + 2 * margin, area.height + 2 * pad);
            frame.render_widget(Block::default().style(HOME_TEXT.bg(YOURS)), rect);
        }
        let ready = quiet && !app.input.text.trim().is_empty();
        if let Some(send) = self.send && (!inline || ready && app.scroll == 0) {
            let row = area.bottom() - 1;
            let len = Span::raw(&send).width() as u16;
            let style = if !ready {
                HOME_META.bg(Color::Indexed(235))
            } else {
                hit(app, area.right() - len, row, len, 1, Hit::Send);
                if inline { home_key().bold() } else { Style::new().fg(SOLID_BACKGROUND).bg(LINK).bold() }
            };
            put_right(frame, x, row, area.width, Line::styled(send, style));
        }
        if self.lines.is_empty() {
            return prompt(app, frame, x, y, w, area.height);
        }
        let at = x + GUTTER as u16;
        for (i, (line, action)) in self.lines.into_iter().skip(skip).take(area.height as usize).enumerate() {
            let row = y + i as u16;
            put(frame, x, row, w, line);
            if let Some(action) = action { hit(app, at, row, w.saturating_sub(GUTTER as u16), 1, action); }
        }
        let (cr, cc) = self.cursor;
        if app.layout_edit.is_none() && (skip..skip + area.height as usize).contains(&cr) {
            frame.set_cursor_position((at + cc as u16, y + (cr - skip) as u16));
        }
    }
}

/// A row of the draft (with the character it starts at), what vim's visual mode chose in it lit.
fn lit_row((start, row): &(usize, String), chosen: &Option<std::ops::Range<usize>>) -> Vec<Span<'static>> {
    let n = row.chars().count();
    match chosen {
        Some(c) if c.start < start + n && c.end > *start => {
            let (a, b) = (c.start.saturating_sub(*start), (c.end - start).min(n));
            let cut = |x: usize, y: usize| Span::from(row.chars().skip(x).take(y - x).collect::<String>());
            vec![cut(0, a), cut(a, b).style(Style::new().bg(Color::DarkGray)), cut(b, n)]
        }
        _ => vec![Span::from(row.clone())],
    }
}

/// The composer grows to this many rows at most.
const COMPOSER_ROWS: u16 = 8;

// Leave a line between the draft and activity, and a bottom margin on taller terminals.
fn footer_spacing(height: u16) -> (u16, u16) {
    (u16::from(height >= 12), u16::from(height >= 16))
}

/// How many rows the composer takes now.
fn composer_rows(app: &App, w: u16, height: u16) -> u16 {
    if let Some(a) = asking(app) {
        let prefs = app.layout.questions;
        let room = height.saturating_sub(5 + composer_chips(app));
        let limit = if prefs.rows == 0 { room } else { room.min(prefs.rows) } as usize;
        let fixed = 1 + (!a.tabs.is_empty()) as usize + answer_rows(&app.question, w);
        let rows = question_body(&app.question, a, app.session.own_key(), w, prefs.notes, limit.saturating_sub(fixed));
        return (rows.len() + fixed).min(limit) as u16;
    }
    if app.input.text.is_empty() || app.overlay != Overlay::None {
        return 1;
    }
    // as wide as prompt() lays the words out: inside the card's room, after its ❯
    let w = w.saturating_sub(4);
    (app.input.layout(w.max(10) as usize).0.len() as u16).clamp(1, COMPOSER_ROWS)
}

/// The one status line: ⌃Z's keys while it waits; an open menu's count and
/// keys; what is going on; a note; at rest, where you are and what it took.
fn status(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, menu: &[Item]) {
    let key = |k: &str| Span::styled(k.split_whitespace().map(|s| app.keys.hint(s, "").trim_end().to_owned()).collect::<Vec<_>>().join(" "), home_key().bold());
    let word = |t: &str| Span::styled(t.to_string(), HOME_META);
    let (left, right): (Vec<Span>, Vec<Span>) = if let Some(n) = &app.nav {
        // reading as vim does: what is looked for as it is typed, else where it is and what was done
        match &n.finding {
            Some(q) => (vec![key("/"), Span::from(q.clone())], vec![]),
            None => {
                let mut l = vec![Span::styled("NORMAL", Style::new().fg(Color::Blue).bold()), word(&format!("  {}/{}", n.at.min(app.shown.len().saturating_sub(1)) + 1, app.shown.len()))];
                if n.anchor.is_some() {
                    l.push(word(&format!("  ·  {} chosen", n.chosen().1 - n.chosen().0 + 1)));
                }
                if !app.session.note.is_empty() {
                    l.push(word(&format!("  ·  {}", app.session.note)));
                }
                let on_fold = app.folds.iter().any(|(r, _)| *r == n.at) || app.shown.get(n.at).is_some_and(|l| link_in(&l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).is_some());
                let r = vec![key("tab"), word(" folds  "), key("v"), word(" choose  "), key("c"), word(" comment  "), key("m"), word(" remember  "), key("y"), word(" copy  "), key("enter"), word(if on_fold { " opens" } else { " reply" })];
                (l, r)
            }
        }
    } else if app.vim {
        let visual = matches!(app.vim_ed.mode, mallee::vim::Mode::Visual { .. });
        let mode = if visual { "VISUAL" } else { "NORMAL" };
        (vec![Span::styled(mode, Style::new().fg(Color::Blue).bold()), word(&format!("  in the card  {}", app.vim_ed.pending))], vec![key("i a o"), word(" type  "), key("v V"), word(" choose  "), key("u ctrl-r"), word(" undo redo  "), key("enter"), word(" send")])
    } else if app.leader {
        (vec![key("ctrl-z"), word("  Projects & tools")], vec![])
    } else if app.overlay == Overlay::Timeline {
        let heads = app.timeline();
        let what = heads.get(app.pick.min(heads.len().saturating_sub(1))).map(|h| app.session.take_up_says(h)).unwrap_or_default();
        let mut l = vec![key("enter"), word(&format!(" {what}   ")), key("tab"), word(&format!(" hand it to {}   ", app.session.agent))];
        for (k, what) in [("alt-p", " pin "), ("alt-a", if app.show_archived { " unarchive " } else { " archive " }), ("alt-x", " delete "), ("alt-h", if app.show_archived { " all" } else { " archived" })] {
            l.extend([key(k), word(what)]);
        }
        // what was just done to one (pinned, archived…), else how many there are
        let right = if app.session.note.is_empty() { format!("{} in this {}", heads.len(), if app.session.branch.is_empty() { "folder" } else { "repository" }) } else { app.session.note.clone() };
        (l, vec![word(&right)])
    } else if app.overlay == Overlay::Palette {
        let n = app.palette().len();
        let mut hints = vec![key("enter"), word(" open   "), key("up down"), word(" move")];
        if w >= 52 { hints.push(word(&format!("   ·   {n} {}", if n == 1 { "match" } else { "matches" }))); }
        (hints, vec![key("esc"), word(" back")])
    } else if app.overlay == Overlay::Memory {
        let enter = if app.input.text.trim().is_empty() { " its thread   " } else { " keeps what you type   " };
        (vec![key("enter"), word(enter), key("up down"), word(" pick   "), key("delete"), word(" takes it out   "), key("esc")], vec![])
    } else if app.overlay == Overlay::Modes {
        let hints = if w < 38 {
            vec![key("shift-tab"), word(" next  "), key("enter"), word(" pick  "), key("esc")]
        } else {
            vec![key("shift-tab"), word(" next · "), key("enter"), word(" choose · "), key("esc"), word(" cancel")]
        };
        (hints, vec![])
    } else if app.overlay == Overlay::Ribbon {
        let mut hints = vec![key("enter"), word(" select  "), key("up down"), word(" model")];
        if app.input.text.is_empty() {
            let (families, at) = app.ribbon_families();
            if families.get(at).is_some_and(|(_, es)| es.len() > 1) { hints.extend([word("  "), key("left right"), word(" effort")]); }
            else if w < 34 { hints.extend([word("  "), key("tab"), word(" agent")]); }
        }
        let back = if w >= 48 { vec![key("esc"), word(" back")] } else { vec![key("esc")] };
        (hints, back)
    } else if !menu.is_empty() {
        let pick = app.pick.min(menu.len() - 1);
        let item = &menu[pick];
        let what = if item.group == "files" || !item.run && item.insert.trim_end() != app.input.text.trim_end() { " insert   " }
            else if item.insert.starts_with("/native") { " terminal   " } else { " run   " };
        let mut hints = vec![key("enter"), word(what), key("tab"), word(" complete   "), key("up down")];
        if w >= 48 { hints.push(word(" move")); }
        hints.extend([word("   "), key("esc")]);
        (hints, vec![])
    } else if app.session.state.asks.as_ref().is_some_and(|a| !a.options.is_empty()) {
        if let Some(error) = &app.question.error {
            return put(frame, x, y, w, Line::styled(error.clone(), Style::new().fg(Color::Yellow)));
        }
        use ratatui::crossterm::event::KeyCode;
        let hint = |k, what| app.keys.questions.hint(&app.keys, k, what);
        let arrows = format!("{}{}", hint(KeyCode::Up, ""), hint(KeyCode::Down, ""));
        let submit = hint(KeyCode::Enter, "choose");
        let note = app.session.state.asks.as_ref().filter(|a| crate::asks::takes_note(a))
            .map(|_| hint(KeyCode::Tab, if app.question.paused.is_some() { "resume note" } else { "add note" }));
        let mut help = if app.question.sending { "Sending answer…".into() }
            else if app.question.words.is_some() { format!("{} · {} · {}", app.keys.hint("enter", "answer"), app.keys.hint("esc", "back"), app.keys.hint("ctrl-j", "newline")) }
            else if app.session.state.asks.as_ref().is_some_and(|a| !a.ticked.is_empty()) { format!("{} · {}", hint(KeyCode::Char(' '), "toggle"), hint(KeyCode::Enter, "continue")) }
            else if let Some(note) = &note { format!("{arrows} or number · {submit} · {note}") }
            else if app.session.own_key().is_some() { format!("{arrows} or number · {submit} · or type your answer") }
            else if app.layout.questions.preview() { format!("{arrows} or number to preview · {submit}") }
            else { format!("{arrows} move · {submit} · or press a number") };
        if !app.question.sending && shown(&help) > w as usize {
            help = if app.question.words.is_some() { format!("{} · {}", app.keys.hint("enter", "send"), app.keys.hint("esc", "back")) }
                else if let Some(note) = note { format!("{arrows} {submit} · {note}") }
                else if app.layout.questions.preview() { format!("{arrows} preview · {submit}") }
                else { format!("{arrows} move · {submit}") };
        }
        if app.question.words.is_none() && !app.question.sending {
            let mut add = |label: String| {
                if shown(&help) + shown(&label) + 3 <= w as usize { help.push_str(" · "); help.push_str(&label); }
            };
            if app.session.state.asks.as_ref().is_some_and(|a| app.question.edited_checks(a)) {
                add(hint(KeyCode::Backspace, "reset"));
            }
            if app.session.state.asks.as_ref().is_some_and(|a| !a.tabs.is_empty()) {
                add(format!("{}{} question", hint(KeyCode::Left, ""), hint(KeyCode::Right, "")));
            }
            if app.question.overflow.get() > 0 {
                add(format!("{} / {} scroll", hint(KeyCode::PageUp, ""), hint(KeyCode::PageDown, "")));
            }
        }
        (vec![word(&help)], vec![])
    } else if app.session.stopping.is_some() {
        (vec![Span::styled(format!("{} Stopping {}", spin(), app.session.agent), Style::new().fg(Color::Yellow))], vec![])
    } else if app.session.state.sign_in {
        (vec![Span::styled("Sign in via Open Terminal", Style::new().fg(Color::Yellow))], vec![])
    } else if app.session.note.starts_with("Stop not confirmed") || app.session.note.starts_with("Couldn't stop") {
        (vec![Span::styled(app.session.note.clone(), Style::new().fg(Color::Yellow))], vec![])
    } else if app.session.unconfirmed() && app.session.failed.is_none() && !app.session.note.starts_with("Draft ") {
        let mut label = "Delivery unconfirmed · check Terminal".to_string();
        if app.outgoing.is_some() { label += &format!(" · {}", app.keys.hint("ctrl-z d", "recover")); }
        (vec![Span::styled(label, Style::new().fg(Color::Yellow))], vec![])
    } else if loading(app) && !app.session.note.starts_with("Draft ") {
        // what goes on while it works or starts: here, at the bottom, by the card (the mallee up top keeps its face)
        let (_, says, c) = mallee(app);
        let left = vec![Span::styled(format!("{}  {says}", spin()), Style::new().fg(c))];
        let right = if app.session.working() { vec![Span::raw(app.keys.hint("esc", "stop")).bold()] } else { vec![] };
        (left, right)
    } else if app.session.state.background > 0 && matches!(app.session.note.as_str(), "" | "Interrupted") {
        let prefix = if app.session.stopped.is_some() { "Turn stopped · " } else { "" };
        let terminal = app.keys.button("Terminal", "ctrl-\\");
        (vec![Span::styled(format!("{prefix}{} still running · {terminal} then /ps", app.session.state.background), Style::new().fg(Color::Yellow))], vec![])
    } else if app.session.note.lines().count() > 1 {
        (vec![word(&app.keys.hint("esc", "close"))], vec![])
    } else if app.koala_welcome() && !app.session.note.is_empty() && y > 0 {
        // A persistent notice such as "Keys reloaded" must not displace the home controls.
        put(frame, x, y - 1, w, Line::from(word(&app.session.note)));
        (vec![], vec![])
    } else if !app.session.note.is_empty() {
        (vec![word(&app.session.note)], vec![])
    } else if app.canvas_on() || !app.session.home() || app.koala_welcome() || (app.layout.hints && !left_open(app, frame.area().width)) {
        (vec![], vec![])
    } else {
        let l = vec![word(&if app.session.branch.is_empty() { app.place.clone() } else { format!("{}:{}", app.place, app.session.branch) })];
        let open = app.session.heads.iter().filter(|h| h.running && h.cwd == app.session.root.to_string_lossy()).count();
        let r = if let Some(c) = mallee_counts(app) {
            c
        } else if app.session.home() {
            vec![word(&if open > 0 { format!("{open} open ↑") } else { "↑ conversations".to_string() })]
        } else {
            vec![]
        };
        (l, r)
    };
    // Keep the activity or question readable before spending space on the picker.
    let (mut left, mut right) = (left, right);
    let width = |s: &[Span]| s.iter().map(Span::width).sum::<usize>() as u16;
    let idle = left.is_empty() && right.is_empty();
    if app.session.state.asks.is_none() && app.nav.is_none() && app.overlay == Overlay::None && menu.is_empty() && !app.vim {
        if idle && app.koala_welcome() { return home_footer(app, frame, x, y, w); }
        let (mut spans, mut mode_w) = controls(app, w);
        if idle && app.canvas_on() && app.input.text.is_empty() && width(&spans) + 25 <= w {
            let tab = app.keys.shortcut("tab");
            if !tab.is_empty() { spans.push(Span::styled(format!("  {tab}"), home_key())); }
        }
        if idle && width(&spans) > w {
            spans = vec![agent_mark(&app.session.agent), Span::raw(format!(" {} ⌄", app.agent_name()))];
            mode_w = 0;
        }
        let cw = width(&spans);
        if idle || cw + width(&right) + width(&left).min(30) + 6 <= w {
            // at rest, one footer as Agent View's: keys at the left; mode · agent · model, then memory, at the right
            let usage = if idle && app.layout.thread().context_meter && let Some((used, of, cost)) = memory(app) { dial(used, of, cost) } else { vec![] };
            let tail = if !usage.is_empty() && width(&usage) + cw + 14 <= w { width(&usage) + 3 } else { 0 };
            let at = if idle { x + w.saturating_sub(cw + tail) } else { x + w - cw };
            if mode_w > 0 {
                hit(app, at, y, mode_w.saturating_sub(3), 1, Hit::Mode);
            }
            hit(app, at + mode_w, y, cw.min(w).saturating_sub(mode_w), 1, Hit::Picker);
            if idle {
                right = spans;
                if tail > 0 { right.push(Span::raw("   ")); right.extend(usage); }
                let mut add = |binding: &str, label: &str, action| {
                    let text = app.keys.hint(binding, label);
                    let start = width(&left) + if left.is_empty() { 0 } else { 3 };
                    let len = shown(&text) as u16;
                    if start + len + 3 > w.saturating_sub(width(&right)) { return; }
                    hit(app, x + start, y, len, 1, action);
                    if start > 0 { left.push(Span::raw("   ")); }
                    if let Some(key) = text.strip_suffix(label) {
                        left.push(Span::styled(key.to_string(), home_key()));
                    }
                    left.push(word(label));
                };
                if app.welcome() && app.layout.hints && !left_open(app, frame.area().width) {
                    add("ctrl-z p", "projects", Hit::Leader('p'));
                }
                add(if app.input.text.is_empty() { "ctrl-k" } else { "prefix :" }, "find", Hit::Palette);
                add("ctrl-r", "review", Hit::Control('r'));
                if app.canvas_on() && app.layout.hints {
                    add("ctrl-z ,", "layout", Hit::Leader(','));
                    add("f1", "shortcuts", Hit::Leader('?'));
                }
            } else {
                if !right.is_empty() { right.push(Span::raw("   ")); }
                right.extend(spans);
            }
        }
    }
    if !idle && !left.is_empty() && width(&right) + 3 + width(&left).min(14) > w {
        right.clear();
    }
    let rw = width(&right);
    let lw = if rw == 0 { w } else { w.saturating_sub(rw + 3) };
    put(frame, x, y, lw, one_row(left, lw as usize));
    if !right.is_empty() {
        // Esc stop, first on the right while it works, is also where a click stops it
        if matches!(app.overlay, Overlay::Ribbon | Overlay::Palette) {
            hit(app, x + w.saturating_sub(rw), y, rw, 1, Hit::Back);
        } else if app.overlay == Overlay::None && loading(app) && app.session.working() && app.session.stopping.is_none() {
            hit(app, x + w.saturating_sub(rw), y, right[0].width() as u16, 1, Hit::Stop);
        }
        put_right(frame, x, y, w, Line::from(right));
    }
}

// ---- menus --------------------------------------------------------------------

/// Inline completions leave room above them for the part of the page being edited.
fn completion_room(app: &App, bottom: u16) -> u16 {
    if app.canvas_on() && !app.koala_welcome() && !app.dash { bottom / 2 } else { bottom.saturating_sub(1) }
}

/// Menu rows share the same selection and reserve the right column before truncating text.
fn menu_line(spans: Vec<Span<'static>>, right: &str, w: u16, selected: bool) -> Line<'static> {
    let right = cut(right, w.saturating_sub(6) as usize);
    let n = shown(&right);
    let mut line = one_row(spans, (w as usize).saturating_sub(n + if n > 0 { 3 } else { 1 }));
    if n > 0 {
        let gap = (w as usize).saturating_sub(line.width() + n + 1);
        line.push_span(Span::raw(" ".repeat(gap)));
        line.push_span(Span::styled(right, if selected { HOME_TEXT.bold() } else { home_key() }));
    }
    line.bg(if selected { HOME_SELECTED } else { MENU_BG })
}

/// The rows behind a menu must not receive clicks or contribute text to a drag.
fn clear_menu(app: &App, frame: &mut Frame, x: u16, top: u16, w: u16, bottom: u16) {
    let rect = Rect::new(x.saturating_sub(2), top, w.saturating_add(4), bottom.saturating_sub(top) + 1).intersection(frame.area());
    app.hits.borrow_mut().retain(|(r, _)| !rect.intersects(*r));
    app.rows.borrow_mut().retain(|(r, _)| !rect.intersects(*r));
    frame.render_widget(Clear, rect);
}

/// Show the command, its purpose and its configured key on one selectable row.
fn tree(app: &App, frame: &mut Frame, x: u16, bottom: u16, w: u16, menu: &[Item]) -> u16 {
    let pick = app.pick.min(menu.len() - 1);
    let skill = app.session.skills.iter().find(|s| format!("/{}", s.name) == menu[pick].label);
    let under = skill.filter(|_| bottom >= 6).map(|s| {
        Line::from(vec![
            Span::styled("  claude ", HOME_META),
            Span::styled(slash::call_skill("claude", &s.name, "…"), HOME_TEXT),
            Span::styled("   pi ", HOME_META),
            Span::styled(slash::call_skill("pi", &s.name, "…"), HOME_TEXT),
            Span::styled("   codex is told in words", HOME_META),
        ])
    });
    let heading = u16::from(bottom >= 5);
    let room = completion_room(app, bottom).saturating_sub(heading + u16::from(under.is_some())).clamp(1, 10) as usize;
    let count = room.min(menu.len());
    let start = pick.saturating_sub(count / 2).min(menu.len() - count);
    let top = (bottom + 1).saturating_sub(count as u16 + heading + u16::from(under.is_some()));
    clear_menu(app, frame, x, top.saturating_sub(1), w, bottom + 1);
    if heading > 0 {
        let choice = &menu[pick];
        let mut title = vec![Span::styled("Commands", HOME_TEXT.bold())];
        if !choice.group.is_empty() {
            title.push(Span::styled("   ·   ", HOME_META));
            title.extend(logo(&choice.agent));
            title.push(Span::styled(choice.group.clone(), HOME_META));
        }
        let count = format!("{} of {}", pick + 1, menu.len());
        put(frame, x, top, w.saturating_sub(count.len() as u16 + 1), Line::from(title));
        put_right(frame, x, top, w, Line::styled(count, HOME_META));
    }
    let col = menu.iter().map(|m| shown(&m.label)).max().unwrap_or(0).clamp(12, 28).min(w as usize * 2 / 5);
    for (i, item) in menu.iter().enumerate().skip(start).take(count) {
        let on = i == pick;
        let y = top + heading + (i - start) as u16;
        let key = if item.key.is_empty() && item.group != menu[pick].group {
            item.group.clone()
        } else { app.keys.shortcut(&item.key) };
        let label = sidebar_field(&item.label, col);
        let mut spans = vec![Span::styled(if on { "› " } else { "  " }, home_key().bold())];
        spans.push(Span::styled(label, if on { HOME_TEXT.bold() } else { HOME_TEXT }));
        spans.push(Span::styled(format!("  {}", item.hint), if on { HOME_TEXT } else { HOME_META }));
        hit(app, x, y, w, 1, Hit::Menu(i));
        put(frame, x, y, w, menu_line(spans, &key, w, on));
    }
    if let Some(under) = under { put(frame, x, bottom, w, under); }
    top
}

/// @: what the folder holds, across the line, as a shell completes.
fn path(app: &App, frame: &mut Frame, x: u16, bottom: u16, w: u16, menu: &[Item]) -> u16 {
    let pick = app.pick.min(menu.len() - 1);
    let folder = if menu[0].hint.is_empty() { "./".to_string() } else { menu[0].hint.clone() };
    let mut lines: Vec<Line> = Vec::new();
    let (mut row, mut used): (Vec<Span>, usize) = (vec![], 0);
    // each item's line, column and width, for a click
    let mut cells: Vec<(usize, usize, usize, usize)> = vec![];
    for (i, item) in menu.iter().enumerate() {
        let cell = format!(" {} ", middle(&item.label, w.saturating_sub(2) as usize));
        let len = shown(&cell);
        if used + len > w as usize && !row.is_empty() {
            lines.push(Line::from(std::mem::take(&mut row)));
            used = 0;
        }
        cells.push((lines.len(), used, len, i));
        used += len + 2;
        let style = if i == pick { HOME_TEXT.bg(HOME_SELECTED).bold() }
            else if item.label.ends_with('/') { home_key() } else { HOME_TEXT };
        row.push(Span::styled(cell, style));
        row.push(Span::from("  "));
    }
    if !row.is_empty() {
        lines.push(Line::from(row));
    }
    let count = lines.len().min(completion_room(app, bottom).saturating_sub(1).clamp(1, 7) as usize);
    let start = (cells[pick].0 + 1).saturating_sub(count);
    let top = bottom - count as u16;
    clear_menu(app, frame, x, top.saturating_sub(1), w, bottom + 1);
    put(frame, x, top, w, Line::styled(middle(&folder, w as usize), HOME_META));
    for (i, l) in lines.into_iter().skip(start).take(count).enumerate() {
        put(frame, x, top + 1 + i as u16, w, l);
    }
    for (line, col, cw, i) in cells.into_iter().filter(|c| (start..start + count).contains(&c.0)) {
        hit(app, x + col as u16, top + 1 + (line - start) as u16, cw as u16, 1, Hit::Menu(i));
    }
    top
}

/// How hard a model thinks, as a model's name ends ("gemini-4-neon-high"): one family's efforts.
const EFFORTS: [&str; 7] = ["minimal", "none", "low", "medium", "high", "xhigh", "max"];

/// The models as families, each with its efforts and where each is in the list: ("gemini-4-neon",
/// [("high", 1), ("xhigh", 2)]); a model with no effort in its name is a family of one, effort "".
pub fn families(models: &[String]) -> Vec<(String, Vec<(String, usize)>)> {
    let mut out: Vec<(String, Vec<(String, usize)>)> = Vec::new();
    for (i, m) in models.iter().enumerate() {
        let (fam, effort) = match m.rsplit_once('-') {
            Some((f, e)) if EFFORTS.contains(&e) => (f.to_string(), e.to_string()),
            _ => (m.clone(), String::new()),
        };
        match out.iter_mut().find(|(f, _)| *f == fam && !fam.is_empty()) {
            Some((_, es)) => es.push((effort, i)),
            None => out.push((fam, vec![(effort, i)])),
        }
    }
    out
}

/// A single scrollable list above the search field. The model being used and the keyboard
/// selection are independent, including when searching across agents.
fn ribbon(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16) {
    let agents = app.ribbon_agents();
    let (ai, mi) = app.ribbon;
    let Some(agent) = agents.get(ai) else { return };
    let models = app.session.models_of(agent);
    let families = families(&models);
    let query = &app.input.text;
    let searching = !query.is_empty();
    let found = if searching { app.ribbon_found() } else { vec![] };
    let (count, at) = if searching {
        (found.len(), mi.min(found.len().saturating_sub(1)))
    } else {
        let held = families.iter().position(|(_, es)| es.iter().any(|(_, i)| *i == mi)).unwrap_or(0);
        (families.len(), held)
    };
    let to = if searching { found.get(at).map(|(i, _)| &agents[*i]) } else { Some(agent) };
    let carry = !app.session.home() && to.is_some_and(|a| *a != app.session.agent) && !app.session.target().conversation.is_empty();
    let recent = app.session.recent_models();
    let current_models = if *agent == app.session.agent { &models } else { &app.session.models_of(&app.session.agent) };
    let current = current_model(current_models, &app.session.model).map(|i| &current_models[i]);
    let heading = u16::from(y >= 8);
    let tabs = u16::from(y >= 5);
    let gap = u16::from(y >= 14);
    let history = !recent.is_empty() && !searching && y >= 12;
    let note = carry && y >= 7;
    let fixed = heading + tabs + gap + u16::from(history) + u16::from(note) + 1;
    let room = y.saturating_sub(fixed + 3).clamp(1, 10) as usize;
    let visible = count.max(1).min(room);
    let start = at.saturating_sub(visible / 2).min(count.saturating_sub(visible));
    let top = y.saturating_sub(fixed + visible as u16);
    clear_menu(app, frame, x, top.saturating_sub(1), w, y);
    if heading > 0 {
        let mut title = if searching { "All models" } else { "Models" }.to_string();
        if let Some(target) = to.filter(|_| carry) { title += &format!(" · Hand off to {target}"); }
        let pos = if count == 0 { "0 matches".into() } else { format!("{} of {count}", at + 1) };
        put(frame, x, top, w.saturating_sub(pos.len() as u16 + 1), Line::styled(title, HOME_TEXT.bold()));
        put_right(frame, x, top, w, Line::styled(pos, HOME_META));
    }
    if tabs > 0 { dock(app, frame, x, top + heading, w); }
    let first = top + heading + tabs + gap;
    if searching {
        if found.is_empty() { put(frame, x, first, w, Line::styled("  No matching models", HOME_META)); }
        for (k, (a, model)) in found.iter().enumerate().skip(start).take(visible) {
            let provider = &agents[*a];
            let on = k == at;
            let row = first + (k - start) as u16;
            let mut line = vec![Span::styled(if on { "› " } else { "  " }, home_key().bold())];
            line.extend(logo(provider));
            line.push(Span::styled(sidebar_field(provider, 10), HOME_META));
            let tag = if *provider == app.session.agent && current == Some(model) { "✓ Current" } else { "" };
            let room = (w as usize).saturating_sub(line.iter().map(Span::width).sum::<usize>() + shown(tag) + 3);
            line.extend(lit_words(&middle(model, room), query, if on { HOME_TEXT.bold() } else { HOME_TEXT }));
            put(frame, x, row, w, menu_line(line, tag, w, on));
            hit(app, x, row, w, 1, Hit::Model(k));
        }
    } else {
        let col = families.iter().map(|(name, _)| shown(name)).max().unwrap_or(0).clamp(14, 40).min(w as usize / 2);
        for (k, (family, efforts)) in families.iter().enumerate().skip(start).take(visible) {
            let row = first + (k - start) as u16;
            let on = k == at;
            let active = efforts.iter().position(|(_, i)| *agent == app.session.agent && current == models.get(*i));
            let index = efforts.iter().position(|(_, i)| *i == mi).or(active).unwrap_or(0);
            let id = efforts[index].1;
            let tag = match active {
                Some(j) if j != index => format!("Current · {}", if efforts[j].0.is_empty() { "auto" } else { &efforts[j].0 }),
                Some(_) => "✓ Current".into(),
                None => String::new(),
            };
            let name = if family.is_empty() { "Agent default" } else { family.as_str() };
            let has_effort = efforts.iter().any(|(e, _)| !e.is_empty());
            // Stepping between efforts should leave the arrow targets in the same columns.
            let tag_w = active.filter(|_| efforts.len() > 1).map_or(shown(&tag), |j| shown("Current · ") + shown(&efforts[j].0).max(4));
            let available = (w as usize).saturating_sub(tag_w + 5);
            let name_w = if has_effort { col.min(available.saturating_sub(12)) } else { available };
            let mut line = vec![
                Span::styled(if on { "› " } else { "  " }, home_key().bold()),
                Span::styled(sidebar_field(&middle(name, name_w), name_w), if on { HOME_TEXT.bold() } else { HOME_TEXT }),
            ];
            hit(app, x, row, w, 1, Hit::Model(id));
            if has_effort {
                let full = efforts.iter().map(|(e, _)| if e.is_empty() { 6 } else { shown(e) + 2 }).sum::<usize>() <= available - name_w;
                for (j, (effort, i)) in efforts.iter().enumerate() {
                    if !full && j != index { continue; }
                    let effort = if effort.is_empty() { "auto" } else { effort.as_str() };
                    let label = if full { format!(" {effort} ") } else { format!("‹ {effort} ›") };
                    let at = x + line.iter().map(Span::width).sum::<usize>() as u16;
                    let len = (shown(&label) as u16).min((x + w).saturating_sub(at));
                    hit(app, at, row, len, 1, Hit::Model(*i));
                    if !full && len >= 3 {
                        hit(app, at, row, 1, 1, Hit::Effort(efforts[j.saturating_sub(1)].1));
                        hit(app, at + len - 1, row, 1, 1, Hit::Effort(efforts[(j + 1).min(efforts.len() - 1)].1));
                    }
                    line.push(Span::styled(label, if *i == mi { HOME_TEXT.bold().underlined() } else { HOME_META }));
                }
            }
            put(frame, x, row, w, menu_line(line, &tag, w, on));
        }
    }
    let mut row = first + visible as u16;
    if history {
        let mut line = Line::styled("Recent   ", HOME_META);
        for (k, (a, m)) in recent.iter().enumerate() {
            let mut entry = logo(a);
            entry.push(Span::styled(m.clone(), HOME_TEXT));
            let at = line.width() as u16;
            let len = entry.iter().map(Span::width).sum::<usize>() as u16;
            if at + len > w { break; }
            hit(app, x + at, row, len, 1, Hit::Recent(k));
            line.extend(entry);
            line.push_span(Span::raw("   "));
        }
        put(frame, x, row, w, line);
        row += 1;
    }
    if note {
        put(frame, x, row, w, Line::styled(if w >= 70 { "Handoff includes messages and steps. Thoughts and tool output stay here." } else { "Handoff shares messages and steps only" }, HOME_META));
    }
    app.input.draw_field(frame, Rect::new(x, y, w, 1));
    if !searching {
        put(frame, x + 3, y, w.saturating_sub(3), Line::styled("Search models across agents", HOME_META));
    }
    hit(app, x, y, w, 1, Hit::Search);
}

/// A versioned model may match both its family and an exact effort variant.
pub fn current_model(listed: &[String], current: &str) -> Option<usize> {
    listed.iter().enumerate()
        .filter(|(_, m)| *m == current || !m.is_empty() && current.contains(m.as_str()))
        .max_by_key(|(_, m)| m.len()).map(|(i, _)| i)
}

/// ↑: the repository's conversations on a timeline: when at the left, a dot in
/// each agent's colour on a dotted stem, the last thing said under the one in hand.
fn timeline(app: &App, frame: &mut Frame, x: u16, bottom: u16, w: u16) -> u16 {
    let heads = app.timeline();
    if heads.is_empty() {
        wipe(frame, bottom, bottom + 1);
        put(frame, x, bottom, w, Line::styled(if !app.heads_read { "finding conversations…" } else if app.show_archived { "nothing archived: ⌥H shows the rest" } else if app.session.heads.iter().all(|h| app.archived.contains(&h.id)) && !app.session.heads.is_empty() { "every conversation here is archived: ⌥H shows them" } else if app.session.heads.is_empty() { "no conversations here yet" } else { "nothing matches" }, dim()));
        return bottom;
    }
    let pick = app.pick.min(heads.len() - 1);
    let fit = ((bottom as usize).saturating_sub(3) / 2).clamp(1, 12);
    let start = (pick + 1).saturating_sub(fit);
    let shown: Vec<&ConversationHead> = heads.iter().skip(start).take(fit).copied().collect();
    let top = bottom + 1 - (shown.len() * 2) as u16;
    wipe(frame, top.saturating_sub(2), bottom + 1);
    let q = app.input.text.trim().to_string();
    let mut title = vec![Span::styled(format!("{}conversations in {}", if app.show_archived { "archived " } else { "" }, app.repo), dim())];
    if !q.is_empty() {
        title.extend([Span::styled(format!("   {} of {} say ", heads.len(), app.session.heads.len()), dim()), Span::styled(q.clone(), Style::new().fg(Color::Yellow).bold()), Span::styled(" · every turn searched", dim())]);
    }
    let action = if app.show_archived { "Restore" } else { "Archive" };
    let y = top.saturating_sub(2);
    put(frame, x, y, w.saturating_sub(9), Line::from(title));
    if w >= 10 { actions(app, frame, x + w - 8, y, 8, &[(action, Hit::Archive)]); }
    let axis = x + 11;
    for (k, head) in shown.iter().enumerate() {
        let y = top + (k * 2) as u16;
        let on = start + k == pick;
        hit(app, x, y, w, 2, Hit::Timeline(start + k));
        put_right(frame, x, y, 9, Line::styled(ago(&head.active), if on { grey() } else { dim() }));
        put(frame, axis, y, 1, Line::styled("●", Style::new().fg(color(&head.agent))));
        let mut right = vec![Span::styled(format!("{}  {}", head.agent, head.worktree), dim())];
        if head.running {
            right.push(Span::styled("  ● open", Style::new().fg(Color::Green)));
        }
        if app.pinned.contains(&head.id) {
            right.push(Span::styled("  pinned", Style::new().fg(Color::Yellow)));
        }
        let rw: u16 = right.iter().map(|s| s.width() as u16).sum();
        let tw = (x + w).saturating_sub(axis + 2 + rw + 2);
        let asked = if head.asked.is_empty() {
            "(nothing said yet)"
        } else if is_handoff(&head.asked) {
            head.asked.split_once(crate::handoff::SAID).map_or("↳ handed over", |(_, s)| s)
        } else {
            &head.asked
        };
        let text: String = asked.chars().take(tw as usize).collect();
        put(frame, axis + 2, y, tw, Line::styled(text, if on { Style::new().bold() } else { grey() }));
        put_right(frame, x, y, w, Line::from(right));
        // a turn that says what is typed, the words in yellow, and how many more do
        if let Some(m) = app.session.said_in.get(&head.id).filter(|m| !m.is_empty()) {
            let more = if m.len() > 1 { format!("  + {} more", m.len() - 1) } else { String::new() };
            let room = (w.saturating_sub(13) as usize).saturating_sub(more.chars().count() + 2);
            let mut l = vec![Span::styled(match m[0].kind.as_str() { "asked" => "❯ ", "tool" => "▸ ", "thought" => "∴ ", _ => "● " }, dim())];
            l.extend(lit_words(&cut(&readers_line(&m[0].text, &q), room), &q, if on { Style::new() } else { grey() }));
            l.push(Span::styled(more, dim()));
            put(frame, axis + 2, y + 1, w.saturating_sub(13), Line::from(l));
        } else if on && !head.said.is_empty() {
            let said: String = head.said.replace("**", "").replace('`', "");
            let q: String = format!("“{}”", said.trim_start_matches(['#', '-', '•', ' '])).chars().take((w.saturating_sub(13)) as usize).collect();
            put(frame, axis + 2, y + 1, w.saturating_sub(13), Line::styled(q, dim().add_modifier(Modifier::ITALIC)));
        } else if k + 1 < shown.len() {
            put(frame, axis, y + 1, 1, Line::styled("┊", branch()));
        }
    }
    top.saturating_sub(2)
}

/// Keep the entire form and its cursor visible even with the review or sidebar open.
fn new_wt_card(app: &App, frame: &mut Frame) {
    use ratatui::crossterm::event::KeyCode as K;
    let area = frame.area();
    let cancel = app.keys.hint("esc", "cancel");
    if !crate::NewWt::fits(area.width, area.height) {
        return frame.render_widget(format!("Enlarge terminal · {cancel}"), area);
    }
    let n = &app.new_wt;
    let w = (area.width - 4).min(76);
    let x = (area.width - w) / 2;
    let rows = if n.on.is_empty() { 2 } else { 5 };
    let pad = u16::from(area.height >= rows + 8);
    let height = rows + 4 + pad * 2;
    let y = (area.height - height) / 2;
    if y > 0 { card(frame, x, y - 1, w, height + 2); }
    let accent = Style::new().fg(accent()).bold();
    let repo = n.checkout.rsplit('/').next().unwrap_or(&n.checkout);
    put(frame, x, y, w, Line::from(vec![Span::styled("New worktree", accent), Span::styled(format!("  ·  {repo}"), dim())]));
    let shell = n.shell();
    let labels = ["Branch", "From", "On", "With", if shell { "Command" } else { "Task" }];
    let field = x + 9;
    let width = w - 9;
    for (row, label) in labels.iter().enumerate().take(n.rows()) {
        let top = y + 1 + pad + row as u16;
        let active = n.row == row;
        hit(app, x, top, w, 1, Hit::Worktree(row, K::Null));
        put(frame, x, top, 9, Line::styled(*label, if active { accent } else { dim() }));
        if row == 0 || row == 4 {
            let input = if row == 0 { &n.branch } else if shell { &n.command } else { &n.task };
            if active && !n.busy {
                input.draw_field(frame, Rect::new(field, top, width, 1));
            } else if !input.text.is_empty() {
                put(frame, field + 2, top, width - 2, Line::from(input.text.as_str()));
            }
            if input.text.is_empty() {
                put(frame, field + 2, top, width - 2, Line::styled(if row == 0 { "fix/login" } else { "Optional" }, dim()));
            }
        } else {
            let (choices, i, skip) = match row {
                1 => (&n.from, n.from_i, 0),
                2 => (&n.on, n.on_i, 0),
                _ => (&n.with, n.with_i, usize::from(n.on_i > 0)),
            };
            let value = cut(&choices[i], (width - 4) as usize);
            let mut line = Line::from(format!("  {value}"));
            if choices.len() - skip > 1 {
                line = Line::from(vec![Span::styled("‹ ", dim()), Span::styled(value, Style::new().bold()), Span::styled(" ›", dim())]);
                hit(app, field, top, 2, 1, Hit::Worktree(row, K::Left));
                hit(app, field + 2, top, width - 2, 1, Hit::Worktree(row, K::Right));
            }
            put(frame, field, top, width, line);
        }
    }
    let bottom = y + height - 1;
    if !n.on.is_empty() {
        let remote;
        let root = if n.on_i > 0 {
            remote = mallee::remote::machine::folder(&n.checkout, &n.on[n.on_i]).unwrap_or_else(|_| "Mapping unavailable".into());
            &remote
        } else { &n.root };
        let place = if n.on_i == 0 { n.names.place.as_deref() } else { None };
        let path = crate::projects::destination(root, &n.branch.text, place, width - 2);
        put(frame, x, bottom - 2, 9, Line::styled("Folder", dim()));
        put(frame, field + 2, bottom - 2, width - 2, Line::from(path));
    }
    let info = if n.busy { Line::styled(format!("{} Creating worktree…", spin()), accent) }
        else if !n.error.is_empty() { Line::styled(n.error.as_str(), Style::new().yellow()) }
        else if !n.names.prefix.is_empty() {
            let typed = n.branch.text.trim();
            let name = n.names.worktree(if typed.is_empty() { "fix/login" } else { typed });
            Line::styled(format!("Git branch · {name}"), dim())
        }
        else if n.on.is_empty() { Line::styled("Mallee sets up this checkout", dim()) }
        else if n.with_i == 0 { Line::styled("Open here · With ←→ agent or shell", dim()) }
        else if shell { Line::styled("Run the command in the new checkout", dim()) }
        else { Line::styled("Send the task to the selected agent", dim()) };
    put(frame, x, bottom - 1, w, info);
    if !n.busy {
        let create = app.keys.hint("enter", "create");
        let (a, b) = (shown(&create) as u16, shown(&cancel) as u16);
        put(frame, x, bottom, w, Line::styled(create, accent));
        hit(app, x, bottom, a, 1, Hit::Worktree(n.row, K::Enter));
        let nav = format!("{} move  {} pick", app.keys.shown("up / down"), app.keys.shown("left / right"));
        if w >= a + b + 4 + shown(&nav) as u16 { put(frame, x + a + 2, bottom, w - a - b - 4, Line::styled(nav, dim())); }
        put_right(frame, x, bottom, w, Line::from(cancel));
        hit(app, x + w - b, bottom, b, 1, Hit::Worktree(n.row, K::Esc));
    }
}

/// ⌃K: the commands, each with its keys at the right, then the conversations
/// here, newest first; what is typed narrows both, its words lit. Drawn up from the bottom.
fn palette_card(app: &App, frame: &mut Frame, x: u16, bottom: u16, w: u16) -> u16 {
    let rows = app.palette();
    let q = app.input.text.trim().to_string();
    let pick = app.pick.min(rows.len().saturating_sub(1));
    let mut lines: Vec<Line> = Vec::new();
    let mut picked_line = 0;
    let mut choices = Vec::new();
    let mut threads_begun = false;
    let popups = !app.popup_choices.is_empty();
    if popups { lines.push(Line::styled("Popups", HOME_TEXT.bold())); }
    if rows.is_empty() {
        lines.push(Line::styled("nothing matches", HOME_META));
    }
    for (k, row) in rows.iter().enumerate() {
        let on = k == pick;
        let lead = Span::styled(if on { "› " } else { "  " }, home_key().bold());
        let text_style = if on { HOME_TEXT.bold() } else { HOME_TEXT };
        if !popups && k == 0 && matches!(row, Go::Do(..) | Go::Button(..) | Go::Popup(_) | Go::Draft(..) | Go::Link(..)) {
            lines.push(Line::styled(if !app.draft_choices.is_empty() { "Recover draft · newest first" } else if app.links.is_some() { "thread links and bookmarks" } else { "Commands" }, HOME_TEXT.bold()));
        }
        if k == pick {
            picked_line = lines.len();
        }
        match row {
            Go::Connect(name) => {
                lines.push(Line::from(vec![lead, Span::raw(format!("Connect machine context {name} · trust remote memory and cache recent messages"))]));
            }
            Go::Agent(agent) => {
                let mut l = vec![lead, agent_mark(agent)];
                l.extend(lit_words(&format!(" Switch agent · {agent}"), &q, text_style));
                lines.push(Line::from(l));
            }
            Go::Popup(p) => {
                let label = if popups { format!("/popup {}", p.name) } else { format!("Popup · {}", p.name) };
                let mut l = vec![lead];
                l.extend(lit_words(&label, &q, text_style));
                lines.push(Line::from(l));
            }
            Go::Machine(label, _, _) | Go::Draft(label, _) | Go::Link(label, _) | Go::Worktree(label, _) | Go::Button(label, _)
                | Go::Found(label, _, _) | Go::Fact(label, _) | Go::Note(label, _) => {
                let label = cut(label, (w as usize).saturating_sub(3));
                let mut l = vec![lead];
                l.extend(lit_words(&label, &q, text_style));
                lines.push(Line::from(l));
            }
            Go::Do(name, _) => {
                let mut l = vec![lead];
                l.extend(lit_words(name, &q, text_style));
                lines.push(Line::from(l));
            }
            Go::File(path) => {
                let mut l = vec![lead, Span::styled("File · ", HOME_META)];
                l.extend(lit_words(path, &q, text_style));
                lines.push(Line::from(l));
            }
            Go::Carry(m) => {
                let mut l = vec![lead];
                l.extend(lit_words(&format!("Continue on {m}"), &q, text_style));
                l.push(Span::styled("  its branch, work and thread, carried", HOME_META));
                lines.push(Line::from(l));
            }
            Go::Thread(id) => {
                let Some(h) = app.session.heads.iter().find(|h| h.id == *id) else { continue };
                if !threads_begun {
                    threads_begun = true;
                    if k > 0 {
                        lines.push(Line::from(""));
                    }
                    lines.push(Line::styled("Conversations here", HOME_TEXT.bold()));
                    if k == pick {
                        picked_line = lines.len();
                    }
                }
                let right = format!("{}  {}  {}", ago(&h.active), h.agent, h.worktree);
                let room = (w as usize).saturating_sub(right.chars().count() + 6);
                let asked = if h.asked.is_empty() { "(nothing said yet)".to_string() } else { cut(&h.asked.replace('\n', " "), room) };
                let mut l = vec![lead, Span::styled("● ", Style::new().fg(color(&h.agent)))];
                l.extend(lit_words(&asked, &q, if on { Style::new().bold() } else { grey() }));
                if app.pinned.contains(&h.id) {
                    l.push(Span::styled("  pinned", Style::new().fg(Color::Yellow)));
                }
                let used: usize = l.iter().map(|s| s.width()).sum();
                l.push(Span::raw(" ".repeat((w as usize).saturating_sub(used + right.chars().count() + 1))));
                l.push(Span::styled(right, HOME_META));
                lines.push(Line::from(l));
            }
        }
        if let Some(line) = lines.last_mut() {
            let key = match row {
                Go::Popup(p) => cut(p.hint(), w.saturating_sub(16) as usize),
                Go::Do(_, k) if k.contains(' ') => app.keys.shown(k),
                Go::Do(_, k) => app.keys.hint(k, "").trim_end().to_owned(),
                _ => String::new(),
            };
            *line = menu_line(std::mem::take(&mut line.spans), &key, w, on);
        }
        choices.push((lines.len() - 1, k));
    }
    // as many as fit, the picked one kept in sight
    let room = (bottom as usize).saturating_sub(1).clamp(1, 11);
    let skip = picked_line.saturating_sub(room / 2).min(lines.len().saturating_sub(room));
    let shown: Vec<Line> = lines.into_iter().skip(skip).take(room).collect();
    let top = bottom + 1 - shown.len() as u16;
    clear_menu(app, frame, x, top.saturating_sub(1), w, bottom + 1);
    for (row, k) in choices.into_iter().filter(|(row, _)| (skip..skip + shown.len()).contains(row)) {
        hit(app, x, top + (row - skip) as u16, w, 1, Hit::Choice(k));
    }
    for (k, l) in shown.into_iter().enumerate() {
        put(frame, x, top + k as u16, w, l);
    }
    top
}

/// A workspace of its own. The list scrolls between a fixed checkout line and its actions.
fn stack_page(app: &App, frame: &mut Frame) {
    use ratatui::crossterm::event::KeyCode as K;
    let area = frame.area();
    let back = app.keys.hint("esc", if app.stack_naming.is_some() { "cancel" } else { "back" });
    if area.width < 26 || area.height < 7 {
        return frame.render_widget(format!("{back} · Enlarge terminal"), area);
    }
    let w = (area.width - 2 * u16::from(area.width >= 34)).min(112);
    let x = (area.width - w) / 2;
    let pad = u16::from(area.height >= 16);
    let pr = !app.stack_pr.is_empty();
    let n = if pr { app.stack_pr.len() } else { app.stack.len() };
    let current = app.stack.iter().find(|l| l.current).map_or("—", |l| l.branch.as_str());
    let title = if pr { "PR commands" } else { "Branch stack" };
    let back_w = shown(&back).min(w as usize / 2) as u16;
    let mut heading = vec![Span::styled(title, HOME_TEXT.bold())];
    let room = (w - back_w).saturating_sub(title.len() as u16 + 6);
    if room >= 8 {
        heading.push(Span::styled(format!("   {}", middle(&home_path(app.checkout()), room as usize)), HOME_META));
    }
    put(frame, x, pad, w - back_w, Line::from(heading));
    put_right(frame, x, pad, w, Line::styled(back, home_key()));
    hit(app, x + w - back_w, pad, back_w, 1, Hit::Back);
    let count = match (pr, n) { (true, 1) => "command", (true, _) => "commands", (false, 1) => "branch", _ => "branches" };
    let summary = format!("{n} {count} · base first");
    let label = "● Checked out  ";
    let room = w as usize - shown(label);
    if room >= shown(current) + shown(&summary) + 3 {
        put_right(frame, x, pad + 1, w, Line::styled(summary, HOME_META));
    }
    put(frame, x, pad + 1, w, Line::from(vec![Span::styled(label, home_key()), Span::styled(middle(current, room), HOME_TEXT.bold())]));

    let naming = app.stack_naming.is_some();
    let compact = w < 44;
    let actions: &[(&str, &str, &str, K)] = if naming {
        &[("enter", "create", "create", K::Enter), ("esc", "cancel", "cancel", K::Esc)]
    } else if pr {
        &[("up", "", "", K::Up), ("down", "scroll", "scroll", K::Down)]
    } else {
        &[("up", "", "", K::Up), ("down", "select", "", K::Down), ("enter", "switch", "go", K::Enter),
          ("v", "review", "diff", K::Char('v')), ("x", "remove", "out", K::Char('x')),
          ("n", "new layer", "new", K::Char('n')), ("i", "insert", "insert", K::Char('i')),
          ("r", "restack", "restack", K::Char('r')), ("p", "copy PRs", "PRs", K::Char('p'))]
    };
    // Wrap whole controls, keeping their mouse targets in the same cells as their labels.
    let mut buttons = vec![];
    let (mut col, mut row) = (0, 0);
    for &(key, full, short, action) in actions {
        let name = if compact { short } else { full };
        let mark = app.keys.hint(key, "");
        let mut label = Line::styled(mark.trim_end().to_owned(), home_key().bold());
        if !name.is_empty() {
            if !mark.is_empty() { label.push_span(" "); }
            label.push_span(Span::styled(name, HOME_TEXT));
        }
        let len = (label.width() as u16).min(w);
        if len == 0 { continue; }
        if col > 0 && (col + len > w || key == "n" && (44..100).contains(&w)) { row += 1; col = 0; }
        buttons.push((col, row, len, label, action));
        col += len + if key == "up" { 0 } else if compact { 1 } else if w < 60 { 2 } else { 3 };
    }
    let info = pad + 2;
    let head_y = info + 1;
    let top = head_y + u16::from(area.height > head_y + row + 2);
    let height = area.height.saturating_sub(top + row + 1 + pad).max(1) as usize;
    app.stack_page.set(height);
    let pick = app.pick.min(n.saturating_sub(1));
    let start = pick.saturating_sub(height / 2).min(n.saturating_sub(height));
    let end = (start + height).min(n);
    let width = w as usize;
    let digits = n.to_string().len();
    let state_w = if width >= 56 { 15 } else { 0 };
    let worktree_w = if width >= 74 { (width / 5).min(22) } else { 0 };
    let ahead_w = if width >= 92 { 7 } else { 0 };
    let room = width.saturating_sub(5 + digits + state_w + worktree_w + ahead_w);
    let branch_w = room.div_ceil(2);
    let parent_w = room - branch_w;
    let field = |s: &str, width: usize| sidebar_field(&middle(s, width.saturating_sub(1)), width);
    let header = if pr { "  Run in order after pushing".into() } else {
        format!("    {:>digits$} {}{}{}{}{}", "#", field("Branch", branch_w), field("Parent", parent_w),
                field("Worktree", worktree_w), field("Ahead", ahead_w), field("State", state_w))
    };
    if top > head_y { put(frame, x, head_y, w, Line::styled(header, HOME_META.bold())); }
    for i in start..end {
        let y = top + (i - start) as u16;
        let selected = i == pick;
        let marker = if selected { "› " } else { "  " };
        let mut spans = vec![Span::styled(marker, home_key().bold())];
        if pr {
            spans.push(Span::styled(app.stack_pr[i].clone(), HOME_TEXT));
        } else {
            let l = &app.stack[i];
            let base = l.parent == l.branch || l.parent.is_empty();
            let state = if l.needs_restack { "needs restack" } else if l.base_moved { "base moved" }
                        else if !base && l.landed { "in base" } else if l.current { "checked out" } else { "" };
            let warn = l.needs_restack || l.base_moved;
            let dot = if l.current { "●" } else if warn && state_w == 0 { "!" } else { " " };
            let number = format!("{dot} {:>digits$} ", i + 1);
            spans.push(Span::styled(number, if l.current { home_key().bold() } else if warn { Style::new().fg(Color::Yellow) } else { HOME_META }));
            spans.push(Span::styled(field(&l.branch, branch_w), if selected || l.current { HOME_TEXT.bold() } else { HOME_TEXT }));
            spans.push(Span::styled(field(if base { "Base" } else { &l.parent }, parent_w), HOME_META));
            spans.push(Span::styled(field(l.worktree.as_deref().unwrap_or(""), worktree_w), HOME_META));
            spans.push(Span::styled(field(&if l.ahead > 0 { format!("+{}", l.ahead) } else { String::new() }, ahead_w), HOME_TEXT));
            spans.push(Span::styled(field(state, state_w), if warn { Style::new().fg(Color::Yellow) } else { home_key() }));
            if !naming { hit(app, x, y, w, 1, Hit::Choice(i)); }
        }
        let bg = if selected { HOME_SELECTED } else { MENU_BG };
        put(frame, x, y, w, one_row(spans, width).bg(bg));
    }
    if let Some(insert) = app.stack_naming {
        let label = if insert { "Insert after" } else { "New on" };
        let name = middle(current, width.saturating_sub(label.len() + 13).min(width / 3));
        let prompt = format!("{label} {name}  ");
        let len = shown(&prompt) as u16;
        put(frame, x, info, len, Line::styled(prompt, home_key()));
        let area = Rect::new(x + len, info, w - len, 1);
        app.input.draw_field(frame, area);
        hit(app, area.x, info, area.width, 1, Hit::Search);
    } else {
        let warning = app.stack.iter().find(|l| l.needs_restack || l.base_moved);
        if !app.session.note.is_empty() {
            put(frame, x, info, w, Line::styled(cut(&app.session.note, width), HOME_TEXT));
        } else if !pr && state_w == 0 && let Some(l) = warning {
            let why = if l.needs_restack { "needs restack" } else { "base moved" };
            let name = middle(&l.branch, width.saturating_sub(why.len() + 3));
            put(frame, x, info, w, Line::styled(format!("! {name} {why}"), Style::new().fg(Color::Yellow)));
        } else if n > height {
            put(frame, x, info, w, Line::styled(format!("{}–{end} of {n} · PgUp / PgDn", start + 1), HOME_META));
        } else if !pr && n == 1 {
            put(frame, x, info, w, Line::styled(app.keys.hint("n", "Create first layer"), HOME_META));
        }
    }
    for (col, row, len, label, action) in buttons {
        let y = top + (end - start) as u16 + pad + row;
        put(frame, x + col, y, len, label);
        hit(app, x + col, y, len, 1, Hit::StackKey(action));
    }
}

/// /memory: what every agent here starts with, yours then this repository's, each
/// fact's thread, and how each agent has it. Drawn up from the bottom, as the timeline is.
fn memory_card(app: &App, frame: &mut Frame, x: u16, bottom: u16, w: u16) -> u16 {
    let facts = crate::memory::listed();
    let pick = app.pick.min(facts.len().saturating_sub(1));
    let mut lines: Vec<Line> = vec![Line::from(vec![Span::styled("memory", Style::new().bold()), Span::styled(format!("   what every agent here starts with · {} facts", facts.len()), dim())]), Line::from("")];
    if facts.is_empty() {
        lines.push(Line::styled(format!("Type a fact below · {}", app.keys.hint("enter", "save")), dim()));
    }
    for (k, (global, f)) in facts.iter().enumerate() {
        // a heading where yours end and this repository's begin
        if k == 0 || facts[k - 1].0 != *global {
            if k > 0 {
                lines.push(Line::from(""));
            }
            let (t, about) = if *global { ("everywhere", "  yours, in every repository") } else { ("this repository", "  every worktree of it") };
            lines.push(Line::from(vec![Span::styled(t, Style::new().bold()), Span::styled(about, dim())]));
        }
        let on = k == pick;
        let mut l = vec![Span::styled(if on { "▌ " } else { "  " }, Style::new().fg(accent()).bold()), Span::styled(format!("{:<3}", f.n), dim())];
        let room = (w as usize).saturating_sub(5 + if f.from.is_empty() { 0 } else { 20 });
        l.push(Span::styled(cut(&f.fact, room), if on { Style::new().bold() } else { Style::new() }));
        if !f.from.is_empty() {
            l.push(Span::styled(format!("  ← thread {}", f.from), Style::new().fg(Color::Magenta)));
        }
        lines.push(Line::from(l));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("who has it  ", dim()),
        Span::styled("claude  codex  pi  opencode  grok", Style::new().fg(Color::Green)),
        Span::styled(" at their start   ", dim()),
        Span::raw("agy"),
        Span::styled(" as mallee's sub", dim()),
    ]));
    // facts the conversation in hand came to, proposed; ⌃A keeps the first
    match &app.session.suggested {
        Some((from, None)) => {
            lines.push(Line::from(""));
            lines.push(Line::styled(format!("reading thread {from} for facts to keep…"), dim()));
        }
        Some((from, Some(facts))) if !facts.is_empty() => {
            lines.push(Line::from(""));
            lines.push(Line::styled(format!("suggested from thread {from}   {}", app.keys.hint("ctrl-a", "keeps the first")), dim()));
            for f in facts.iter().take(4) {
                lines.push(Line::from(vec![Span::styled("  + ", Style::new().fg(Color::Green)), Span::styled(cut(f, (w as usize).saturating_sub(6)), grey())]));
            }
        }
        _ => {}
    }
    // as many as fit, the picked one kept in sight
    let room = (bottom as usize).saturating_sub(3);
    let skip = lines.len().saturating_sub(room).min(pick);
    let shown: Vec<Line> = lines.into_iter().skip(skip).take(room).collect();
    let top = bottom + 1 - shown.len() as u16;
    wipe(frame, top, bottom + 1);
    for (k, l) in shown.into_iter().enumerate() {
        put(frame, x, top + k as u16, w, l);
    }
    top
}

/// A turn on one line, from near the first word typed so that it shows.
fn readers_line(text: &str, q: &str) -> String {
    // the whole turn on one line (one_line cuts at 200, and the word may come later)
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let first = q.split_whitespace().next().unwrap_or("").to_lowercase();
    match crate::threads::word_at(&line.to_lowercase(), &first, 0) {
        // a little before it, on a char boundary
        Some(i) if i > 30 => {
            let from = line.char_indices().map(|(b, _)| b).filter(|b| *b <= i - 20).next_back().unwrap_or(0);
            format!("…{}", &line[from..])
        }
        _ => line,
    }
}

/// Text with each word typed in it in bold yellow, the rest in `style`.
fn lit_words(text: &str, q: &str, style: Style) -> Vec<Span<'static>> {
    let words: Vec<String> = q.split_whitespace().map(str::to_lowercase).filter(|w| !w.is_empty()).collect();
    let low = text.to_lowercase();
    // lowercasing can change a text's byte length: then it is shown plain
    if low.len() != text.len() || words.is_empty() {
        return vec![Span::styled(text.to_string(), style)];
    }
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let next = words.iter().filter_map(|w| crate::threads::word_at(&low, w, at).map(|i| (i, w.len()))).min();
        let Some((i, n)) = next else { break };
        if i > at {
            out.push(Span::styled(text[at..i].to_string(), style));
        }
        out.push(Span::styled(text[i..i + n].to_string(), Style::new().fg(Color::Yellow).bold()));
        at = i + n;
    }
    if at < text.len() {
        out.push(Span::styled(text[at..].to_string(), style));
    }
    out
}

// ---- the screen ------------------------------------------------------------------

/// Where the conversation and its card stand: centered, as wide as /width
/// says (0 the whole width), a margin at each side.
/// How long the review takes to slide in or out.
pub const SLIDE: std::time::Duration = std::time::Duration::from_millis(180);

/// How far the review is in: 0 to 1, eased out (fast, then settling).
fn slide(app: &App) -> f32 {
    let Some((at, opening)) = app.review_slide else { return 1.0 };
    let t = (at.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
    let e = 1.0 - (1.0 - t).powi(3);
    if opening { e } else { 1.0 - e }
}

pub const SPLIT_MIN: u16 = 96;

/// How wide mallee is beside a review: the review keeps the larger part.
pub fn side_width(total: u16) -> u16 {
    (total * 2 / 5).clamp(40.min(total), 90)
}

/// mallee's width beside a review: as you dragged it, kept 40 columns each side at least, else side_width's.
pub fn split_side(app: &App, total: u16) -> u16 {
    dragged_side(app.review_side, total)
}

fn dragged_side(dragged: Option<u16>, total: u16) -> u16 {
    dragged.map_or_else(|| side_width(total), |w| w.clamp(40.min(total), total.saturating_sub(40).max(40.min(total))))
}

#[test]
fn the_rule_beside_a_review_goes_where_it_is_dragged_leaving_each_side_room() {
    assert_eq!(dragged_side(None, 200), side_width(200));
    assert_eq!(dragged_side(Some(120), 200), 120);
    assert_eq!(dragged_side(Some(5), 200), 40);
    assert_eq!(dragged_side(Some(199), 200), 160);
}

/// Page controls and menus span the space between the two sidebars.
fn workspace(app: &App, width: u16) -> (u16, u16) {
    let navigation = if left_open(app, width) { left_width(app, width) } else { 0 };
    let left = if app.layout.sidebar == crate::tui::Side::Left { navigation } else { 0 };
    let width = if side_open(app, width) { width - side_w(app) } else { width } - navigation;
    let margin = if navigation > 0 && width >= 80 { 4 }
        else if app.host_socket.is_some() || width < 80 { 2 } else { 3 };
    (left + margin, width.saturating_sub(margin * 2))
}

pub fn column(app: &App, width: u16) -> (u16, u16) {
    let (x, most) = workspace(app, width);
    if app.koala_welcome() { return (x, most); }
    // the width said is the whole of it, the card's edges two columns out at each side included
    let w = if app.layout.width == 0 { most } else { app.layout.width.saturating_sub(4).min(most) };
    (x + if app.layout.centered { (most - w) / 2 } else { 0 }, w)
}

/// The left sidebar's width: as dragged, else as set, else a quarter of the screen.
pub fn left_width(app: &App, cols: u16) -> u16 {
    app.nav_width.unwrap_or(match app.layout.sidebar_width { 0 => (cols / 4).clamp(32, 44), width => width })
}

fn sidebar_prefix(app: &App) -> String {
    app.keys.pane_prefix().map(crate::keys::label).unwrap_or_else(|| app.keys.shown("ctrl-z"))
}

/// Whether the left sidebar is open with enough room beside the thread.
pub fn left_open(app: &App, width: u16) -> bool {
    app.left && !app.dash && !app.is_koala() && width >= left_width(app, width) + 50 + if side_open(app, width) { side_w(app) } else { 0 }
}

fn cell_prefix(span: &Span, mut left: usize) -> String {
    let mut out = String::new();
    for g in span.styled_graphemes(Style::default()) {
        let n = Span::raw(g.symbol).width();
        if n > left { break; }
        out.push_str(g.symbol);
        left -= n;
    }
    out
}

/// Leave activity in its own column, even for wide glyphs and joined emoji.
pub(crate) fn sidebar_field(text: &str, cells: usize) -> String {
    let mut out = cut(text, cells);
    let used = Span::raw(&out).width();
    out.push_str(&" ".repeat(cells.saturating_sub(used)));
    out
}

/// The left sidebar: the projects, then the open project's threads, the
/// pinned first, each worktree's under it with its stack layer at its right, the subs of the thread in
/// hand under it; the thread in hand lit, the picked row reversed while it has the keys.
fn left_sidebar(app: &App, frame: &mut Frame) {
    let full = frame.area();
    let bottom = full.height.saturating_sub(1);
    let drawer = !left_open(app, full.width);
    let width = if drawer { full.width } else { left_width(app, full.width) };
    let right = !drawer && app.layout.sidebar == crate::tui::Side::Right;
    let start_x = if right { full.width - width - if side_open(app, full.width) { side_w(app) } else { 0 } } else { 0 };
    if width < 8 || full.height < 5 {
        frame.render_widget(app.keys.sidebar.hint(&app.keys, ratatui::crossterm::event::KeyCode::Esc, "back"), full);
        return;
    }
    if !drawer {
        frame.render_widget(ratatui::widgets::Clear, Rect { x: start_x, width, ..full });
        let edge = if right { start_x } else { width - 1 };
        for y in 0..=bottom {
            put(frame, edge, y, 1, Line::styled("│", branch()));
        }
        hit(app, edge, 0, 1, bottom + 1, Hit::Edge(crate::Edge::Nav));
    }
    let pad = if width >= 40 { 4 } else { 2 };
    let x = start_x + u16::from(right) + pad;
    let w = width - 2 * pad;
    let origin = x - 2; // the fold arrow and its hit area
    let rows = app.left_rows();
    let now = app.session.target().conversation;
    let here = app.session.root.to_string_lossy().into_owned();
    let current = if app.session.disconnected() { "" }
        else if app.session.state.asks.is_some() || app.session.hook == "asks" { "ask" }
        else if app.session.working() { "run" }
        else if !app.session.pane().is_empty() { "open" } else { "" };
    let activity = |h: &crate::types::ConversationHead| if h.id == now { current } else { h.activity };
    let first_project = rows.iter().position(|r| matches!(r, crate::LeftRow::Project(_)));
    // A place and its branch are one stop, even when they occupy two lines.
    let first_row = if app.canvas_on() && full.height >= 16 { 2 } else { 1 };
    let room = bottom.saturating_sub(first_row + 1) as usize;
    let repo = app.world.as_ref().and_then(|m| m.worktrees.iter().find(|x| x.main)).map(|x| format!("{}.", x.name)).unwrap_or_default();
    let places: Vec<_> = rows.iter().enumerate().map(|(i, row)| {
        let crate::LeftRow::Wt(name, path, _) = row else { return None };
        let m = app.world.as_ref()?;
        let tree = m.here(path)?;
        let label = tree.label.as_deref().unwrap_or_else(|| name.strip_prefix(&repo).unwrap_or(name));
        let branch = tree.branch.as_str();
        let stack = rows[i + 1..].iter().find(|r| !matches!(r, crate::LeftRow::LiveJob(_)));
        let show = app.layout.branches && room > 1 && !app.folded_trees.contains(path) && !matches!(stack, Some(crate::LeftRow::Layer { .. }))
            && !branch.is_empty() && branch != label && crate::alone::worktree_name(branch) != label;
        Some((label, branch, show))
    }).collect();
    let fit = |end: usize| {
        let mut left = room;
        let mut first = end;
        while first > 0 {
            let height = if matches!(places[first - 1], Some((_, _, true))) { 2 } else { 1 };
            if height > left { break; }
            first -= 1;
            left -= height;
        }
        first
    };
    let mut start = app.left_start.get().min(fit(rows.len()));
    if let Some(at) = app.left_at.filter(|i| *i < rows.len())
        .or_else(|| rows.iter().position(|r| matches!(r, crate::LeftRow::Thread(id) if *id == now)))
        .or_else(|| rows.iter().position(|r| matches!(r, crate::LeftRow::Wt(_, p, _) if *p == here)))
    {
        start = start.min(at).max(fit(at + 1));
    }
    app.left_start.set(start);
    let mut y = first_row;
    // Walk the ancestors above the viewport too, so scrolling never changes a thread's depth.
    let mut in_wt = 0;
    let mut day = "";
    let last_group = rows.iter().rposition(|r| matches!(r, crate::LeftRow::Day(..) | crate::LeftRow::Older(None, _)));
    let guide = Style::new().fg(Color::Indexed(246));
    let (fork, end, line, gap) = if w >= 32 { ("├─", "└─", "│  ", "   ") } else { ("├", "└", "│ ", "  ") };
    let join = |last| if last { end } else { fork };
    let rail = |last| if last { gap } else { line };
    for (k, row) in rows.iter().enumerate().take(start + room) {
        if y > bottom.saturating_sub(2) { break; }
        match row {
            crate::LeftRow::Head(_) => { in_wt = 0; day = ""; }
            crate::LeftRow::Wt(_, _, depth) => { in_wt = depth + 1; day = ""; }
            crate::LeftRow::Day(..) if in_wt > 0 => day = rail(Some(k) == last_group),
            _ => {}
        }
        if k < start { continue; }
        let last_thread = || !matches!(rows[k + 1..].iter().find(|r| !matches!(r, crate::LeftRow::Tab(_))),
            Some(crate::LeftRow::Thread(_) | crate::LeftRow::Older(Some(_), _)));
        let picked = app.left_at == Some(k);
        let mut subtitle = None;
        let l: Vec<Span> = match row {
            crate::LeftRow::AllTrees => vec![Span::styled("‹ All worktrees", home_key().bold())],
            crate::LeftRow::LiveJob(id) => {
                let Some(j) = app.live_jobs.iter().find(|j| j.run.id == *id) else { continue };
                let label = j.status.label();
                let lead = format!("{}▸ ", "  ".repeat(in_wt.max(1)));
                let room = (w as usize).saturating_sub(Span::raw(&lead).width() + label.len() + 2);
                vec![Span::styled(lead, branch()), Span::raw(sidebar_field(&j.run.name, room)),
                    Span::styled(format!("  {label}"), Style::new().fg(Color::Green))]
            }
            crate::LeftRow::Layer { branch: name, number, parent, current, .. } => {
                let lead = format!("{}{} {number} ", "  ".repeat(in_wt), if *current { "●" } else { "│" });
                let room = (w as usize).saturating_sub(shown(&lead));
                let relation = if room < 15 { String::new() } else { parent.map_or_else(|| "  base".into(), |n| format!("  on #{n}")) };
                let cells = room.saturating_sub(relation.len());
                vec![Span::styled(lead, if *current { home_key().bold() } else { HOME_META }),
                     Span::styled(sidebar_field(&middle(name, cells), cells), if *current { HOME_TEXT.bold() } else { HOME_TEXT }),
                     Span::styled(relation, HOME_META)]
            }
            crate::LeftRow::StackMore(path, n) => {
                let label = if app.expanded_stacks.contains(path) { "▴ Collapse stack".into() } else { format!("▾ Show all {n} branches") };
                vec![Span::styled(format!("{}{label}", "  ".repeat(in_wt)), Style::new().fg(accent()))]
            }
            crate::LeftRow::Archived(n) => vec![Span::styled(format!("  Archived · {n}"), grey())],
            crate::LeftRow::Day(t, n) => {
                let open = !app.folded_days.contains(t);
                let mut c = t.chars();
                let title = c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default();
                let lead = if in_wt > 0 { format!("{} ", join(Some(k) == last_group)) } else { String::new() };
                vec![Span::styled(lead, guide), Span::styled(if open { "▾ " } else { "▸ " }, home_key().bold()),
                     Span::styled(title, HOME_TEXT.bold()), Span::styled(format!("  {n}"), HOME_META)]
            }
            crate::LeftRow::Older(wt, n) => {
                let pad = if wt.is_some() || in_wt > 0 { format!("{}{end} ", "  ".repeat(in_wt.saturating_sub(1))) } else { String::new() };
                vec![Span::styled(cut(&format!("{pad}{n} older · ↵ more · {} to search", app.keys.shown("ctrl-k")), w as usize), HOME_META)]
            }
            crate::LeftRow::Head(t) => {
                let title = t.to_uppercase();
                let rule = "─".repeat((w as usize).saturating_sub(title.len() + 1));
                vec![Span::styled(title, HOME_TEXT.bold()), Span::styled(format!(" {rule}"), branch())]
            }
            crate::LeftRow::Project(p) => {
                let name = p.rsplit('/').next().unwrap_or(p).to_string();
                let this = first_project == Some(k);
                vec![Span::styled(if this { "● " } else { "  " }, Style::new().fg(accent())), Span::styled(cut(&name, w as usize - 2), if this { Style::new().bold() } else { grey() })]
            }
            crate::LeftRow::Wt(name, path, d) => {
                let this = *path == here;
                let icon = if app.folded_trees.contains(path) { "▸" } else { "▾" };
                put(frame, origin, y, 1, Line::styled(icon, home_key().bold()));
                let (name, branch_of, show_branch) = places[k].unwrap_or((name, "", false));
                // in the stack in hand: to restack onto what moved under it, or landed
                // landed goes unsaid: nothing to do there
                let state = app.stack.iter().find(|l| l.branch == branch_of).filter(|_| app.stack.len() > 1).map(|l| if l.needs_restack { "restack" } else { "" }).unwrap_or_default();
                // The active pane can start before its transcript appears.
                let mut run = usize::from(this && current == "run");
                let mut ask = usize::from(this && current == "ask");
                for h in app.session.heads.iter().filter(|h| h.cwd == *path && h.id != now) {
                    match h.activity { "ask" => ask += 1, "run" => run += 1, _ => {} }
                }
                let jobs = app.live_jobs.iter().filter(|j| j.run.wt == *path).count();
                let mut status = String::new();
                if ask > 0 { status += &format!("  {ask} ask"); }
                if run > 0 { status += &format!("  {run} run"); }
                if jobs > 0 { status += &format!("  {jobs} job{}", if jobs == 1 { "" } else { "s" }); }
                if !state.is_empty() { status += "  restack"; }
                if status.is_empty() && app.folded_trees.contains(path) {
                    let n = app.session.heads.iter().filter(|h| h.cwd == *path && !app.archived.contains(&h.id) && !app.pinned.contains(&h.id)).count();
                    if n > 0 { status = format!("  {n} chat{}", if n == 1 { "" } else { "s" }); }
                }
                // a layer under the one it is on, a corner joining them
                let lead = if *d == 0 { String::new() } else { format!("{}└ ", "  ".repeat(d - 1)) };
                let marker = if this { " ●" } else { "" };
                let indent = 2 + lead.chars().count();
                let space = (w as usize).saturating_sub(indent);
                if show_branch {
                    let short = if Span::raw(branch_of).width() > space {
                        branch_of.rsplit('/').next().unwrap_or(branch_of)
                    } else { branch_of };
                    subtitle = Some(format!("{}{}", " ".repeat(indent), sidebar_field(short, space)));
                }
                let space = space.saturating_sub(marker.chars().count());
                if space < status.len() + 8 {
                    status.clear();
                    if ask > 0 { status += &format!("  ?{ask}"); }
                    if run > 0 { status += &format!("  ▶{run}"); }
                    if jobs > 0 { status += &format!("  ▸{jobs}"); }
                    if !state.is_empty() { status += "  !"; }
                }
                let n = space.saturating_sub(Span::raw(&status).width());
                vec![
                    Span::styled(lead, branch()),
                    Span::styled("⑂ ", if this { Style::new().fg(accent()) } else { branch() }),
                    Span::styled(sidebar_field(name, n), if this { Style::new().fg(accent()).bold() } else { Style::new().bold() }),
                    Span::styled(marker, Style::new().fg(accent())),
                    Span::styled(status, if ask > 0 || !state.is_empty() { Style::new().fg(Color::Yellow) } else if run + jobs > 0 { Style::new().fg(Color::Green) } else { grey() }),
                ]
            }
            crate::LeftRow::Thread(id) => {
                let Some(h) = app.session.heads.iter().find(|h| h.id == *id) else { continue };
                let this = *id == now;
                let words = if h.asked.is_empty() { h.said.clone() } else { h.asked.clone() };
                if this { put(frame, x - 1, y, 1, Line::styled("▌", home_key().bold())); }
                let link = format!("{}{day}{} ", "  ".repeat(in_wt.saturating_sub(1)), join(last_thread()));
                let mut l = vec![Span::styled(link, if this { home_key() } else { guide })];
                // its agent's sign, as its answers are marked; its age at the right
                // Kitty encodes the image id in the foreground colour. Keep the span intact.
                let mark = agent_mark(&h.agent);
                l.extend([mark, Span::raw(" ")]);
                let (status, style) = match activity(h) {
                    "ask" => ("ask".to_string(), Style::new().fg(Color::Yellow).bold()),
                    "run" => ("run".to_string(), Style::new().fg(Color::Green).bold()),
                    _ => (age(&h.active), HOME_META),
                };
                let n = (w as usize).saturating_sub(l.iter().map(Span::width).sum::<usize>() + 6);
                l.push(Span::styled(sidebar_field(&words, n), if this { HOME_TEXT.bold() } else { HOME_TEXT }));
                l.push(Span::styled(format!("  {status:>4}"), style));
                l
            }
            crate::LeftRow::Tab(t) => {
                let Some(tab) = app.session.tabs.get(*t) else { continue };
                let last = *t + 1 == app.session.tabs.len();
                let (mark, c) = match tab.state {
                    "working" => ("◆", Color::Blue),
                    "asks" => ("?", Color::Yellow),
                    "done" => ("✓", Color::Green),
                    "ended" => ("×", Color::Red),
                    _ => ("◇", Color::DarkGray),
                };
                let selected = tab.pane == app.session.pane();
                let mut line = vec![
                    Span::styled(format!("{}{day}{}{} ", "  ".repeat(in_wt.saturating_sub(1)), rail(last_thread()), join(last)), guide),
                    Span::styled(format!("{mark} "), Style::new().fg(c).bold()),
                ];
                line.extend(logo(&tab.agent));
                let free = (w as usize).saturating_sub(line.iter().map(Span::width).sum());
                line.push(Span::styled(middle(&tab.name, free), if selected { HOME_TEXT.bold() } else { HOME_TEXT }));
                if tab.place.starts_with('@') && free > tab.name.len() + 2 {
                    line.push(Span::styled(format!(" {}", cut(&tab.place, free - tab.name.len() - 1)), HOME_META));
                }
                line
            }
            crate::LeftRow::Pane(_, what) => vec![Span::styled("  ▢ ", Style::new().fg(Color::DarkGray)), Span::styled(cut(what, (w as usize).saturating_sub(4)), grey())],
            crate::LeftRow::Remote { key, target, agent, name, .. } => {
                let d = app.details.get(key);
                let (mark, c) = if d.is_some_and(|d| d.asks.is_some() || d.sign_in) { ("?", Color::Yellow) }
                    else if d.is_some_and(|d| d.working) { ("◆", Color::Blue) }
                    else if app.finished.contains(key) { ("✓", Color::Green) }
                    else { ("◇", Color::DarkGray) };
                // the worktree's name cut, never where it runs
                let (place, at) = target.rsplit_once('@').unwrap_or((target, ""));
                let mut line = vec![Span::styled(format!("  {mark} "), Style::new().fg(c).bold())];
                let (label, detail) = if name.is_empty() || name == agent {
                    (place, format!("@{at} {agent}"))
                } else {
                    line.extend(logo(agent));
                    (name.as_str(), format!(" @{at}"))
                };
                let room = (w as usize).saturating_sub(line.iter().map(Span::width).sum::<usize>() + shown(&detail));
                line.extend([Span::raw(middle(label, room)), Span::styled(detail, HOME_META)]);
                line
            }
            crate::LeftRow::Away(name, at) => {
                let said = format!(" away · {}", seen(*at));
                vec![Span::styled("  ○ ", grey()), Span::raw(sidebar_field(name, (w as usize).saturating_sub(4 + said.chars().count()))), Span::styled(said, HOME_META)]
            }
        };
        let current = matches!(row, crate::LeftRow::Thread(id) if *id == now);
        let shade = |line: Line<'static>| if picked { line.bg(HOME_SELECTED) } else if current { line.bg(YOURS) } else { line };
        if !matches!(row, crate::LeftRow::Head(_)) {
            hit(app, origin, y, w + 3, 1, Hit::Left(k));
        }
        put(frame, x, y, w, shade(Line::from(l)));
        y += 1;
        if let Some(text) = subtitle.filter(|_| y <= bottom.saturating_sub(2)) {
            hit(app, origin, y, w + 3, 1, Hit::Left(k));
            put(frame, x, y, w, shade(Line::styled(text, HOME_META)));
            y += 1;
        }
    }
    *app.drawn_left.borrow_mut() = rows;
    let hide = app.keys.hint("prefix b", "hide");

    let keys = &app.keys.sidebar;
    let local = |c, title| keys.hint(&app.keys, ratatui::crossterm::event::KeyCode::Char(c), title);
    let back = keys.hint(&app.keys, ratatui::crossterm::event::KeyCode::Esc, "back");
    let close = local('q', "hide");
    let trees = local('w', "trees");
    let new = local('n', "new");
    let focus = local('f', "focus");
    let archive = local('a', "Archive");
    let focused = app.left_at.is_some();
    let projects = if focused { local('p', "projects") } else { app.keys.hint("ctrl-z p", "projects") };
    let worktrees = if focused { trees } else { app.keys.hint("ctrl-z w", if w >= 30 { "worktrees" } else { "trees" }) };
    let (projects, worktrees) = if shown(&projects) + shown(&worktrees) + 2 <= w as usize {
        (projects, worktrees)
    } else { ("Projects".into(), "Worktrees".into()) };
    let controls = |frame: &mut Frame, y, items: &[(&str, Hit)]| {
        let used = items.iter().map(|(s, _)| shown(s)).sum::<usize>();
        let gap = if used + 4 * items.len().saturating_sub(1) <= w as usize { 4 } else { 2 };
        let mut at = x;
        for &(text, action) in items {
            let n = shown(text) as u16;
            if at + n > x + w { continue; }
            let (key, label) = text.rsplit_once(' ').unwrap_or(("", text));
            let mut line = Line::from(" ");
            if !key.is_empty() { line.push_span(Span::styled(format!("{key} "), home_key().bold())); }
            line.push_span(Span::styled(label, HOME_TEXT.bold()));
            put(frame, at - 1, y, n + 2, line.bg(YOURS));
            hit(app, at - 1, y, n + 2, 1, action);
            at += n + gap;
        }
    };
    controls(frame, 0, &[(&projects, Hit::Leader('p')), (&worktrees, Hit::Leader('w'))]);
    let nav = app.keys.hint("prefix e", "focus");
    let buttons: &[(&str, Hit)] = if drawer {
        &[(&back, Hit::ToggleLeft), (&new, Hit::Leader('n')), (&focus, Hit::Leader('f'))]
    } else if app.left_at.is_some_and(|i| matches!(app.drawn_left.borrow().get(i), Some(crate::LeftRow::Thread(_)))) {
        &[(&archive, Hit::Archive), (&close, Hit::ToggleLeft)]
    } else if app.left_at.is_some() {
        &[(&new, Hit::Leader('n')), (&focus, Hit::Leader('f')), (&close, Hit::ToggleLeft)]
    } else {
        &[(&hide, Hit::ToggleLeft), (&nav, Hit::Leader('e'))]
    };
    controls(frame, bottom, buttons);
}

/// Whether an agent is at work, starting, or a recap being written: said at the bottom, not by the mallee up top.
fn loading(app: &App) -> bool {
    app.session.working() || app.session.recapping || app.session.recap_writing || app.session.starting.is_some()
}

/// What mallee still opens, while there is nothing of it to show: the agent's conversation found, then
/// read. None on the home, once a turn is in, once the agent asks or wants a sign-in, once anything is
/// said or started (a new conversation has nothing to find: what you said shows), and after 4s.
pub fn opening(app: &App) -> Option<String> {
    let s = &app.session;
    let said = s.sent.is_some() || s.pending.is_some() || s.first.is_some() || s.starting.is_some() || s.hand_started.is_some();
    let shown = said || s.home() || !s.live.is_empty() || !s.before.is_empty() || s.state.asks.is_some() || s.state.sign_in;
    if shown || app.opened.elapsed() > Duration::from_secs(4) {
        return None;
    }
    Some(if s.conv.is_some() { format!("reading {}'s conversation", s.agent) } else { format!("finding {}'s conversation", s.agent) })
}

/// The loading screen: the mallee in the middle, looking about, blinking and waving, and what it waits
/// for under it.
pub fn loading_screen(frame: &mut Frame, says: &str) {
    const FACES: [&str; 12] = ["ʕ•ᴥ•ʔ  ", "ʕ•ᴥ•ʔ  ", "ʕ•ᴥ• ʔ ", "ʕ•ᴥ• ʔ ", "ʕ•ᴥ•ʔ  ", "ʕ-ᴥ-ʔ  ", "ʕ•ᴥ•ʔ  ", "ʕ •ᴥ•ʔ ", "ʕ •ᴥ•ʔ ", "ʕ•ᴥ•ʔ┐ ", "ʕ•ᴥ•ʔ┘ ", "ʕ•ᴥ•ʔ┐ "];
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let face = FACES[(ms / 160) as usize % FACES.len()];
    let dots = ["   ", ".  ", ".. ", "..."][(ms / 400) as usize % 4];
    let area = frame.area();
    let top = area.height.saturating_sub(3) / 2;
    let lines = vec![
        Line::from(face_spans(face, Color::Gray)).centered(),
        Line::raw(""),
        Line::from(Span::styled(format!("{says}{dots}"), Style::new().fg(Color::DarkGray))).centered(),
    ];
    frame.render_widget(Paragraph::new(lines), Rect { y: area.y + top, height: area.height.saturating_sub(top).min(3), ..area });
}

/// What the mallee is doing, as design Y2 has it: its face, a word or two, their colour.
/// Its face moves: it blinks at rest, its eyes go to the tool, its mouth while it writes.
fn mallee(app: &App) -> (String, String, Color) {
    let (face, says, c) = mood(app);
    if app.petted.is_some_and(|p| p.elapsed().as_millis() < 1500) {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        return (["ʕ♥ᴥ♥ʔ♡", "ʕ♥ᴥ♥ʔ ♡"][(ms / 250 % 2) as usize].into(), says, c);
    }
    (face, says, c)
}

/// The hour where you are (from the offset `date +%z` gives, asked once).
fn local_hour() -> u64 {
    static OFFSET: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let off = *OFFSET.get_or_init(|| {
        let z = std::process::Command::new("date").arg("+%z").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let sign = if z.starts_with('-') { -1 } else { 1 };
        let n: i64 = z.trim_start_matches(['+', '-']).parse().unwrap_or(0);
        sign * ((n / 100) * 3600 + (n % 100) * 60)
    });
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    ((now + off).rem_euclid(86400) / 3600) as u64
}

/// A face in its colours: grey fur, white eyes, a rosy nose, and what is beside it in its state's colour
/// (a sparkle yellow, hearts pink), all of it as wide as the widest, so what it says stays put.
fn face_spans(face: &str, c: Color) -> Vec<Span<'static>> {
    let fur = Style::new().fg(Color::Indexed(248));
    let eyes = Style::new().fg(Color::White).bold();
    let nose = Style::new().fg(Color::Indexed(138)).bold();
    let end = face.rfind('ʔ').map_or(0, |i| i + 'ʔ'.len_utf8());
    let mut spans: Vec<Span<'static>> = face[..end]
        .chars()
        .map(|ch| {
            let style = match ch {
                'ʕ' | 'ʔ' => fur,
                'ᴥ' | 'ᴗ' => nose,
                ' ' => Style::new(),
                _ => eyes,
            };
            Span::styled(ch.to_string(), style)
        })
        .collect();
    let tail = &face[end..];
    let accent = if tail.contains(['♡', '♥']) {
        Color::LightMagenta
    } else if tail.contains(['✧', '✦']) {
        Color::Yellow
    } else if tail.contains('ᶻ') {
        Color::DarkGray
    } else {
        c
    };
    spans.push(Span::styled(tail.to_string(), Style::new().fg(accent).bold()));
    spans.push(Span::raw(" ".repeat(8usize.saturating_sub(face.chars().count()))));
    spans
}

fn mood(app: &App) -> (String, String, Color) {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let secs = app.session.since.or(app.session.sent).map_or(0, |s| s.elapsed().as_secs());
    let long = if secs > 0 { format!("  ·  {}", took(secs as i64)) } else { String::new() };
    let last_tool = app.session.live.values().map(|t| &**t).next_back().filter(|t| matches!(t.kind.as_str(), "tool" | "did"));
    let tool = last_tool.filter(|t| t.status.is_empty());
    if app.session.recapping {
        return (["ʕ•ᴥ•ʔ✎", "ʕ•ᴥ•ʔ ✎"][(ms / 500 % 2) as usize].into(), "writing the recap for the handoff".into(), Color::Gray);
    }
    if app.session.starting.is_some() || (app.session.hand_started.is_some() && !app.session.handed.is_empty() && app.session.working()) {
        let what = if app.session.starting.is_some() { format!("waking {}", app.session.agent) } else { format!("{} reads what it was handed", app.session.agent) };
        return (format!("ʕ-ᴥ-ʔ{}", ["ᶻ", "ᶻᶻ", "ᶻᶻᶻ"][(ms / 500 % 3) as usize]), what, Color::Gray);
    }
    if app.session.state.asks.as_ref().is_some_and(|a| !a.options.is_empty()) {
        // left waiting a minute, it bounces
        let waited = app.session.asked_at.map_or(0, |a| a.elapsed().as_secs());
        let face = if waited >= 60 { ["ʕ°ᴥ°ʔ?!", " ʕ°ᴥ°ʔ?"][(ms / 400 % 2) as usize] } else { "ʕ°ᴥ°ʔ?" };
        return (face.into(), format!("{} asks you", app.agent_name()), Color::Yellow);
    }
    if app.session.working() {
        let quiet = app.session.changed.max(app.session.screen_moved).elapsed().as_secs().min(secs);
        if quiet >= 60 {
            return ("ʕ•ᴥ•ʔ".into(), format!("No new output for {} · check Terminal", took(quiet as i64)), Color::Yellow);
        }
        if app.session.pending.is_some() && !app.session.state.working && app.session.hook != "busy" {
            return ("ʕ•ᴥ•ʔ".into(), format!("Waiting for {}{long}", app.agent_name()), Color::Blue);
        }
        if let Some(t) = tool.filter(|t| app.session.pending.is_none() || t.n > app.session.sent_after) {
            return ("ʕ•ᴥ•ʔ┐".into(), format!("{}{long}", running(&t.text).0), Color::Blue);
        }
        let live = &app.session.state.live;
        if crate::live::TOOL_VERBS.iter().any(|v| live.doing.starts_with(v)) {
            return ("ʕ•ᴥ•ʔ┐".into(), format!("{}{long}", live.doing), Color::Blue);
        }
        if !live.writing.is_empty() && app.session.screen_moved.elapsed().as_secs() < 5 {
            return ("ʕ•ᴗ•ʔ".into(), format!("Writing reply{long}"), Color::Green);
        }
        if let Some(t) = last_tool.filter(|t| matches!(t.status.as_str(), "rejected" | "interrupted" | "error") && app.session.pending.is_none()) {
            return ("!".into(), format!("Last tool {} · {} active{long}", t.status, app.session.agent), Color::Yellow);
        }
        // the agent's own word for it where its screen says one (Synthesizing…), as it says it
        let what = if live.doing.is_empty() { "Working".to_string() } else { format!("{}…", live.doing) };
        let long = if live.detail.is_empty() { long } else { format!("{long}  ·  {}", live.detail.replace(" · ", "  ·  ")) };
        return ("ʕ•ᴥ•ʔ".into(), format!("{what}{long}"), Color::Blue);
    }
    if app.session.recap_writing {
        return (["ʕ•ᴥ•ʔ✎", "ʕ•ᴥ•ʔ ✎"][(ms / 500 % 2) as usize].into(), "writing the recap".into(), Color::Gray);
    }
    if let Some((_, says)) = app.wave.as_ref().filter(|(at, _)| at.elapsed().as_millis() < 2500) {
        return (["ʕ•ᴥ•ʔ/", "ʕ•ᴥ•ʔ\\"][(ms / 300 % 2) as usize].into(), says.clone(), accent());
    }
    // a recap, said until something is said to the agent: after a long turn, or coming back
    let first = |t: &str| t.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string();
    match &app.session.recap {
        Some((crate::recap::Kind::Turn, t)) => {
            let secs = app.session.done.map_or(0, |(_, s)| s);
            return ("ʕ^ᴥ^ʔ".into(), format!("done in {} · {}", took(secs as i64), first(t)), Color::Green);
        }
        Some((crate::recap::Kind::Back, t)) => return ("ʕ•ᴥ•ʔ".into(), format!("welcome back · {}", first(t)), Color::White),
        Some((_, _)) if app.recap_open => return ("ʕ•ᴥ•ʔ".into(), "the recap".into(), Color::White),
        _ => {}
    }
    if app.session.stopped.is_some_and(|s| s.elapsed().as_secs() < 8) {
        return ("ʕ;ᴥ;ʔ".into(), "stopped".into(), Color::Red);
    }
    if app.session.failed.is_some_and(|f| f.elapsed().as_secs() < 10) && !app.session.working() {
        return ("ʕ×ᴥ×ʔ".into(), "it failed".into(), Color::Red);
    }
    if let Some((at, secs)) = app.session.done.filter(|(at, _)| at.elapsed().as_secs() < 6 && !app.session.done_quiet) {
        // a sparkle as it finishes, then just pleased
        let face = if at.elapsed().as_millis() < 1500 { ["ʕ^ᴥ^ʔ✧", "ʕ^ᴥ^ʔ✦"][(ms / 250 % 2) as usize] } else { "ʕ^ᴥ^ʔ" };
        return (face.into(), if secs > 0 { format!("done in {}", took(secs as i64)) } else { "done".into() }, Color::Green);
    }
    // late at night at rest it dozes, an eye open now and then
    let hour = local_hour();
    if !(6..23).contains(&hour) {
        let face = if ms % 9000 > 8200 { "ʕ•ᴥ-ʔ" } else { ["ʕ-ᴥ-ʔᶻ", "ʕ-ᴥ-ʔᶻᶻ"][(ms / 1200 % 2) as usize] };
        return (face.into(), "at rest".into(), Color::DarkGray);
    }
    // at rest: a blink now and then, and a look about less often
    let face = match ms % 18000 {
        t if t % 4500 > 4350 => "ʕ-ᴥ-ʔ",
        t if (9000..10200).contains(&t) => "ʕ •ᴥ•ʔ",
        t if (10200..11400).contains(&t) => "ʕ•ᴥ• ʔ",
        _ => "ʕ•ᴥ•ʔ",
    };
    (face.into(), "at rest".into(), Color::DarkGray)
}

/// The recap opened under the mallee's line, each line wrapped to `w`, and how to fold it.
fn recap_panel(app: &App, w: u16) -> Vec<Line<'static>> {
    let Some((_, text)) = app.session.recap.as_ref().filter(|_| app.recap_open) else { return vec![] };
    let mut out = vec![Line::default()];
    for para in text.lines() {
        let mut row = String::new();
        for word in para.split_whitespace() {
            if !row.is_empty() && row.chars().count() + 1 + word.chars().count() > w as usize {
                out.push(Line::styled(format!("  {row}"), grey()));
                row.clear();
            }
            if !row.is_empty() {
                row.push(' ');
            }
            row.push_str(word);
        }
        out.push(Line::styled(format!("  {row}"), grey()));
    }
    out.push(Line::styled(format!("  {}", app.keys.hint("esc", "close recap")), dim()));
    out.push(Line::default());
    out
}

/// What waits on you on every machine, as mallee's standing counts it: working, asks you, done unread.
fn mallee_counts(app: &App) -> Option<Vec<Span<'static>>> {
    let st = &app.world.as_ref()?.standing;
    let mut out: Vec<Span<'static>> = Vec::new();
    for (n, what, c) in [(st.working.len(), "working", Color::DarkGray), (st.waiting.len(), "asks you", Color::Yellow), (st.done_unread.len(), "done unread", Color::DarkGray)] {
        if n == 0 {
            continue;
        }
        if !out.is_empty() {
            out.push(Span::styled("  ·  ", branch()));
        }
        out.push(Span::styled(format!("{n} {what}"), Style::new().fg(c)));
    }
    (!out.is_empty()).then_some(out)
}

/// Machine results are a page under the checkout, independent of the draft and its menus.
fn places_menu(app: &App, frame: &mut Frame) {
    use crate::PlaceRow;
    let Some(m) = &app.world else { return };
    let area = frame.area();
    let (x, w) = workspace(app, area.width);
    let root = app.checkout();
    let mut title = home_path(root);
    if let Some(wt) = m.here(&root.to_string_lossy()).filter(|wt| !wt.branch.is_empty()) {
        title += &format!("  ⑂ {}", wt.branch);
    }
    let status = machine_status(&m.standing.machines, app.checking_machines)
        .unwrap_or_else(|| "No remote machines configured".into());
    for (y, text, label, action) in [
        (0, title, app.keys.hint("esc", "back"), Hit::Back),
        (1, status, app.keys.hint("r", "refresh"), Hit::RefreshMachines),
    ] {
        let len = (shown(&label) as u16).min(w);
        let space = w.saturating_sub(len + 2) as usize;
        let line = if y == 0 { Line::styled(middle(&text, space), HOME_TEXT.bold()) }
            else {
                let text = if shown(&text) > space {
                    text.replace("Remote machines", "Remotes").replace("remote machines", "remotes")
                } else { text };
                Line::styled(cut(&text, space), HOME_META)
            };
        put(frame, x, y, space as u16, line);
        put_right(frame, x, y, w, Line::styled(label, home_key()));
        hit(app, x + w - len, y, len, 1, action);
    }
    let top = 3;
    let room = area.height.saturating_sub(top + 2) as usize;
    app.place_height.set(room);
    let places = m.places();
    let nw = places.iter().flat_map(|(_, _, ws)| ws.iter().map(|wt| shown(wt.label.as_deref().unwrap_or(&wt.name))))
        .max().unwrap_or(0).clamp(14, 28).min(w as usize * 2 / 5);
    let bw = (w as usize).saturating_sub(nw + 7).min(22);
    let mut rows = Vec::new();
    let mut drawn = app.drawn_places.borrow_mut();
    drawn.clear();
    for (mach, up, wts) in places {
        let host = m.standing.machines.iter().find(|h| h.name == mach);
        let state = host.map_or(String::new(), |host| match (host.answers, host.last_seen) {
            (Some(false), Some(seen_at)) => format!("   Away · {}", seen(seen_at)),
            (None, _) => "   Not checked".into(), (Some(false), _) => "   Offline".into(), (Some(true), _) => "   Responding".into(),
        });
        let name = middle(&mach, (w as usize).saturating_sub(state.len() + 2));
        let mut head = Line::from(vec![
            Span::styled(if up { "● " } else { "○ " }, home_key()),
            Span::styled(name, HOME_TEXT.bold()),
            Span::styled(state, HOME_META),
        ]);
        let mut detail = Vec::new();
        if let Some(host) = host.filter(|h| !h.detail.is_empty()) {
            if head.width() + 3 + Span::raw(&host.detail).width() <= w as usize {
                head.push_span(Span::styled(format!(" · {}", host.detail), HOME_META));
            } else {
                detail = wrap_by(&host.detail, w.saturating_sub(2) as usize, |s| Span::raw(s).width());
            }
        }
        drawn.push(PlaceRow::Machine(mach.clone(), 0));
        rows.push(head);
        for (i, text) in detail.into_iter().enumerate() {
            drawn.push(PlaceRow::Machine(mach.clone(), i + 1));
            rows.push(Line::styled(format!("  {text}"), HOME_META));
        }
        let n = wts.len();
        for (i, wt) in wts.iter().enumerate() {
            let id = PlaceRow::Checkout(crate::place_target(&mach, wt));
            let on = id == app.place_pick;
            drawn.push(id);
            let agent = wt.windows.iter().find(|x| x.kind == "agent").map(crate::places::Window::label).unwrap_or_default();
            let (state, sc) = match m.state(&wt.name, &mach) {
                Some(("asks you", _)) => ("? asks you".to_string(), Color::Yellow),
                Some(("working", _)) => (format!("{} working", spin()), Color::Blue),
                Some(("done", _)) => ("✓ done".to_string(), Color::Green),
                // (a machine away: what it did when last seen, not what it does)
                _ if up && wt.windows.iter().any(|x| x.working) => (format!("{} working", spin()), Color::Blue),
                _ => (String::new(), Color::DarkGray),
            };
            let mut line = vec![
                Span::styled(if i + 1 == n { "└─ " } else { "├─ " }, HOME_META),
                Span::styled(if on { "› " } else { "  " }, home_key().bold()),
                Span::styled(sidebar_field(&middle(wt.label.as_deref().unwrap_or(&wt.name), nw), nw), if on { HOME_TEXT.bold() } else { HOME_TEXT }),
                Span::raw("  "),
                Span::styled(sidebar_field(&middle(&wt.branch, bw), bw), HOME_META),
                Span::raw("  "),
                Span::styled(sidebar_field(&middle(&agent, 11), 11), HOME_META),
                Span::styled(format!("{state:<14}"), Style::new().fg(sc)),
            ];
            if wt.added + wt.deleted > 0 {
                line.push(Span::styled(format!("+{}", wt.added), Style::new().fg(Color::Green)));
                line.push(Span::styled(format!(" −{}", wt.deleted), Style::new().fg(Color::Red)));
            }
            if wt.dirty {
                line.push(Span::styled("  uncommitted", Style::new().fg(Color::Yellow)));
            }
            rows.push(Line::from(line));
        }
    }
    let count = rows.len();
    let pick = app.place_pick.index(&drawn);
    let start = (pick + 1 + usize::from(room > 2)).saturating_sub(room).min(count.saturating_sub(room));
    let end = (start + room).min(count);
    let can_open = matches!(drawn.get(pick), Some(PlaceRow::Checkout(_)));
    for (i, line) in rows.into_iter().enumerate().take(end).skip(start) {
        let y = top + (i - start) as u16;
        if matches!(drawn[i], PlaceRow::Checkout(_)) { hit(app, x, y, w, 1, Hit::Choice(i)); }
        put(frame, x, y, w, if i == pick { line.bg(HOME_SELECTED) } else { line });
    }
    let y = top + (end - start) as u16 + 1;
    let count = if count > room { format!("{}–{end} of {count}", start + 1) } else { String::new() };
    let mut hints = format!("{}{} move", app.keys.shown("up"), app.keys.shown("down"));
    if can_open { hints += &format!("   {}", app.keys.hint("enter", "open")); }
    let left = w.saturating_sub(shown(&count) as u16 + 1);
    if !count.is_empty() && shown(&hints) + 18 <= left as usize { hints += "   PgUp/PgDn page"; }
    put(frame, x, y, left, Line::styled(hints, HOME_META));
    put_right(frame, x, y, w, Line::styled(count, HOME_META));
}

/// What mallee told the agent its subs came to, as a card of its own: each sub, how it came out
/// (replied, asks, ended, answered by you), and its words under it.
fn subs_news(style: Content<'_>, text: &str, width: usize, out: &mut Vec<Line<'static>>) {
    // "[s12] save codex replied:" carries a stable ID for the agent. Old transcripts say "s12 codex replied:".
    let head = |l: &str| -> Option<(String, String, String)> {
        let (id, rest) = l.split_once(' ')?;
        let (name, rest) = if let Some(raw) = id.strip_prefix("[s").and_then(|s| s.strip_suffix(']')) {
            let hc = raw.strip_prefix('t').is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()));
            if raw.is_empty() || !(raw.bytes().all(|b| b.is_ascii_digit()) || hc || raw.contains(':')) { return None; }
            rest.split_once(' ')?
        } else if id.starts_with('s') && id.len() > 1 && id[1..].chars().all(|c| c.is_ascii_digit()) {
            (id, rest)
        } else { return None };
        let (agent, how) = rest.split_once([' ', ':'])?;
        let how = how.trim_start_matches(':').trim();
        if !crate::mux::AGENTS.contains(&agent) || !["replied:", "asks:", "ended:", "the person answered"].iter().any(|s| how.starts_with(s)) { return None; }
        Some((name.to_string(), agent.to_string(), how.to_string()))
    };
    let mut blocks: Vec<((String, String, String), Vec<&str>)> = Vec::new();
    for l in text.lines().skip(1) {
        match head(l) {
            Some(h) => blocks.push((h, Vec::new())),
            None => {
                if let Some(b) = blocks.last_mut() {
                    b.1.push(l);
                }
            }
        }
    }
    out.push(Line::default());
    // mallee's own logo; ◆ is kept for "waits on you"
    let mallee = crate::review::mark("mallee").unwrap_or_else(|| Span::styled("◇", Style::new().fg(accent())));
    out.push(Line::from(vec![mallee, Span::raw(" "), Span::styled("mallee", Style::new().bold()), Span::styled(" told it what its subs came to", dim())]));
    for ((name, agent, how), body) in blocks {
        let (mark, c, label) = if how.starts_with("replied") {
            ("✓", Color::Green, "replied".to_string())
        } else if how.starts_with("asks") {
            ("◆", Color::Yellow, "asks".to_string())
        } else if how.starts_with("ended") {
            ("✕", Color::Red, how.clone())
        } else {
            ("·", Color::Gray, how.clone())
        };
        let mut row = vec![Span::raw("  ")];
        row.extend(logo(&agent));
        row.extend([Span::styled(name, Style::new().fg(color(&agent)).bold()), Span::styled(format!(" {agent}  "), dim()), Span::styled(format!("{mark} {label}"), Style::new().fg(c))]);
        out.push(Line::from(row));
        // The last instruction is addressed to the parent agent, not part of the question.
        let words = if how.starts_with("asks") {
            body.into_iter().take_while(|l| !(l.starts_with("answer it (") && l.contains("): mallee sub answer "))).collect::<Vec<_>>().join("\n")
        } else { body.join("\n") };
        if words.trim().is_empty() {
            continue;
        }
        let mut said = Vec::new();
        reply_lines(style, words.trim(), width.saturating_sub(4), &mut said);
        // wrapped here, each row under the gutter (a row wider than the card would wrap past it)
        for l in said {
            let mut rows = Vec::new();
            hang(Span::styled("  │ ", branch()), l.spans, width, &mut rows);
            for mut r in rows {
                r.spans[0] = Span::styled("  │ ", branch());
                out.push(r);
            }
        }
    }
}

/// The subs' panel: the main agent, then each sub, how it works now (its face, its task, what it does)
/// and its last words; ↑↓ and ⏎, or its number, goes into its chat.
/// ⌃S: the agents as a column at the right, each with its state, the one shown with its
/// subagents as a tree under it, each at work or done and its last step or first words; ↵ goes into
/// an agent's chat, or opens a subagent's thread in place.
fn subs_panel(app: &App, frame: &mut Frame) {
    use crate::SubRow;
    let full = frame.area();
    let cw = 42.min(full.width / 2);
    let (cx, h) = (full.width - cw, full.height.saturating_sub(2));
    frame.render_widget(ratatui::widgets::Clear, Rect { x: cx, y: 0, width: cw, height: h });
    for y in 0..h {
        put(frame, cx, y, 1, Line::styled("│", dim()));
    }
    let (x, w) = (cx + 2, cw.saturating_sub(3));
    let rows = app.session.sub_rows();
    put(frame, x, 0, w, Line::from(vec![Span::styled("agents  ", Style::new().bold()), Span::styled(rows.len().to_string(), dim())]));
    let subs: Vec<&Turn> = app.session.before.iter().chain(app.session.live.values().map(|t| &**t)).filter(|t| t.kind == "sub").collect();
    let mut y = 2u16;
    // no subs of mallee's: the agent shown heads its subagents
    if app.session.tabs.is_empty() {
        let mut l = logo(&app.session.agent);
        l.extend([Span::styled(app.agent_name().to_string(), Style::new().fg(color(&app.session.agent)).bold()), Span::styled(if app.session.working() { "   working" } else { "   at rest" }, dim())]);
        put(frame, x, y, w, Line::from(l));
        y += 1;
    }
    for (k, row) in rows.iter().enumerate() {
        if y + 1 >= h {
            break;
        }
        let on = k == app.sub_pick;
        let lit = |l: Line<'static>| if on { l.style(Style::new().bg(Color::Indexed(237))) } else { l };
        match row {
            SubRow::Tab(i) => {
                let t = &app.session.tabs[*i];
                let state = match t.state {
                    "" => "the main agent".to_string(),
                    "working" => format!("{} {}", spin(), if t.doing.is_empty() { "working".into() } else { t.doing.to_lowercase() }),
                    "asks" => "asks you".into(),
                    "done" => "✓ done".into(),
                    "ended" => "ended".into(),
                    _ => "at rest".into(),
                };
                if k > 0 {
                    y += 1;
                }
                let mut l = logo(&t.agent);
                let room = (w as usize).saturating_sub(l.iter().map(Span::width).sum());
                l.push(Span::styled(middle(&t.name, room), Style::new().fg(color(&t.agent)).bold()));
                let free = room.saturating_sub(t.name.len());
                if free >= 2 {
                    let short = match t.state { "asks" => "?", "working" => "◆", "done" => "✓", "ended" => "×", "" => "main", _ => "◇" };
                    let text = if shown(&state) + 2 <= free { format!("  {state}") } else if shown(short) < free { format!(" {short}") } else { String::new() };
                    l.push(Span::styled(text, if t.state == "asks" { Style::new().fg(Color::Yellow) } else { dim() }));
                }
                hit(app, x, y, w, 1, Hit::Tab(*i));
                put(frame, x, y, w, lit(Line::from(l)));
                y += 1;
            }
            SubRow::Sub(id) => {
                let Some(t) = subs.iter().find(|t| t.to == *id) else { continue };
                let (own, running) = crate::readers::sub_thread(t);
                let n = own.iter().filter(|x| x.kind == "tool").count();
                let last = rows.get(k + 1).is_none_or(|r| matches!(r, SubRow::Tab(_)));
                let (sign, c) = if running { (spin(), accent()) } else if t.status == "error" { ("×", Color::Red) } else { ("✓", Color::Green) };
                hit(app, x, y, w, 2, Hit::Sub(subs.iter().position(|s| s.to == *id).unwrap_or(0)));
                put(frame, x, y, w, lit(Line::from(vec![
                    Span::styled(if last { " └─ " } else { " ├─ " }, dim()),
                    Span::styled(format!("{sign} "), Style::new().fg(c)),
                    Span::styled(cut(&t.from, 16), Style::new().bold()),
                    Span::styled(format!("  {n} step{}", if n == 1 { "" } else { "s" }), dim()),
                ])));
                y += 1;
                // under it: what it does now, or the first words of what it found
                let under = if running { own.iter().rev().find(|x| x.kind == "tool").map(|x| x.text.clone()) } else { own.iter().rev().find(|x| x.kind == "said").map(|x| x.text.lines().find(|l| l.chars().any(char::is_alphanumeric)).unwrap_or("").trim_start_matches(['#', ' ']).replace("**", "")) };
                put(frame, x, y, w, Line::from(vec![Span::styled(if last { "    " } else { " │  " }, dim()), Span::styled(cut(&under.unwrap_or_else(|| t.text.clone()), (w as usize).saturating_sub(5)), dim())]));
                y += 1;
            }
        }
    }
    let hint = format!("{} move · {} · {}", app.keys.shown("up / down"), app.keys.hint("enter", "open"), app.keys.shown("esc"));
    put(frame, x, h.saturating_sub(1), w, Line::styled(hint, dim()));
}

/// The title line: the mallee at the left, saying what goes on; how full the
/// agent's memory is at the right; a rule under it.
fn title(app: &App, frame: &mut Frame, x: u16, w: u16, toolbar_y: u16) {
    let (_, says, c) = mallee(app);
    // while it works or starts, that is said at the bottom: up top only its face moves
    let says = if loading(app) && app.session.state.asks.is_none() { String::new() } else { says };
    // what the mallee says of a recap opens it, or folds it again
    if app.session.recap.is_some() {
        hit(app, x, 0, w.saturating_sub(16), 1, Hit::Recap);
    }
    let has_tabs = app.host_socket.is_some() && app.layout.tabs != Bar::Hidden;
    let mut left = Vec::new();
    if !has_tabs {
        hit(app, x, 0, 6, 1, Hit::Mallee);
        left.push(Span::styled("Mallee", HOME_TEXT.bold()));
    }
    let mut folders = None;
    // in a sub's chat: whose sub it is, and which, first (what it says after can run off the edge)
    let sub = app.current_sub();
    let mut keep = 0;
    if let Some(t) = sub {
        let parent = &app.session.tabs[0].name;
        let lead = if w as usize >= parent.len() + t.name.len() + 32 { format!(" {parent} › ") } else { "  ".into() };
        left.push(Span::styled(lead, dim()));
        let used = left.iter().map(Span::width).sum::<usize>();
        left.push(Span::styled(middle(&t.name, (w as usize).saturating_sub(used)), Style::new().bold()));
        keep = (used + t.name.len() + 3) as u16;
    } else if let Some(checkout) = &app.opened_in {
        // The coordinator runs in its own folder. The checkout is the target of project actions.
        if !has_tabs { left.push(Span::raw("  ")); }
        left.push(Span::styled(format!("{} in ", app.agent_name()), HOME_META));
        folders = Some((left.len(), checkout));
    }
    // When the strip already names the task, identify the agent beside its activity instead.
    if has_tabs {
        if left.is_empty() {
            let text = if app.canvas_on() { middle(&home_path(&app.session.root), (w / 2) as usize) } else { app.agent_name().to_string() };
            left.push(Span::styled(text, HOME_TEXT.bold()));
        }
    } else if sub.is_none() && let Some(t) = conversation_title(app) {
        let gap = if left.is_empty() { "" } else { " " };
        // the thread in hand lit as a block (as Agent View's title), cut with … where it runs out
        left.push(Span::raw(gap));
        left.push(Span::styled(format!(" {} ", cut(t, (w as usize / 2).max(20))), Style::new().bold().fg(Color::Black).bg(accent())));
    }
    // its mood only when it has something to say: a dot in its colour, then the words
    if sub.is_none() && !matches!(says.as_str(), "" | "at rest" | "hi") {
        left.push(Span::styled("   ● ", Style::new().fg(c)));
        left.push(Span::styled(says, Style::new().fg(c)));
    }
    // Short checkout names can leave more than half the header for the branch and machines.
    let mut edge = x + w;
    let mut room = w / 2;
    let branch = app.canvas_on() && !app.session.branch.is_empty();
    if branch && has_tabs {
        room = room.max(w.saturating_sub(3 + left.iter().map(Span::width).sum::<usize>() as u16));
    }
    room = room.min(w.saturating_sub(keep));
    let show_subs = !side_open(app, frame.area().width);
    let mut item = |text: String, style: Style, action: Hit| {
        if room < 6 { return; }
        let text = if matches!(action, Hit::Machines) && branch {
            let space = (room as usize).saturating_sub((shown(&app.session.branch) + 7).min(21));
            let summary = text.split_once(" · ").map_or(&*text, |(_, state)| state);
            if shown(&text) <= space { text }
            else if shown(summary) <= space { summary.to_owned() }
            else if space >= 7 { "Remotes".into() }
            else { return; }
        } else { cut(&text, room as usize) };
        let len = Span::raw(&text).width() as u16;
        edge -= len;
        put(frame, edge, 0, len, Line::styled(text, style));
        hit(app, edge, 0, len, 1, action);
        edge = edge.saturating_sub(3);
        room = room.saturating_sub(len + 3);
    };
    let subs = app.session.tabs.get(1..).unwrap_or_default();
    if !subs.is_empty() && show_subs {
        let asks = subs.iter().filter(|t| t.state == "asks").count();
        if asks > 0 {
            item(format!("{asks} waiting"), Style::new().fg(Color::Yellow).bold(), Hit::Subs);
        } else {
            let working = subs.iter().filter(|t| t.state == "working").count();
            item(format!("{working}/{} active", subs.len()), grey(), Hit::Subs);
        }
    }
    if (branch || w >= 72) && let Some(m) = &app.world
        && let Some(status) = machine_status(&m.standing.machines, app.checking_machines) {
        item(status, HOME_META, Hit::Machines);
    }
    if branch {
        item(format!("⑂ {} ▾", app.session.branch), home_key(), Hit::Leader('w'));
    } else if let Some(wt) = app.world.as_ref().and_then(|m| m.here(&app.session.root.to_string_lossy())) {
        let name = wt.label.as_deref().unwrap_or(&wt.name);
        let on = if !wt.machine.is_empty() && wt.machine != "local" { format!("@{}", wt.machine) } else { String::new() };
        item(format!("{name}{on} ▾"), grey(), Hit::Leader('w'));
    } else if !app.session.branch.is_empty() {
        item(format!("{} ▾", app.session.branch), grey(), Hit::Leader('w'));
    }
    let space = edge.saturating_sub(x);
    if let Some(t) = sub {
        let mut free = (space as usize).saturating_sub(left.iter().map(Span::width).sum());
        if t.place.starts_with('@') && free > shown(&t.place) {
            left.push(Span::styled(format!(" {}", t.place), home_key()));
            free -= shown(&t.place) + 1;
        }
        if free >= t.agent.len() + 3 && t.name.rsplit('-').next() != Some(&t.agent) {
            left.push(Span::styled(format!(" · {}", t.agent), dim()));
        }
    }
    if let Some((at, checkout)) = folders {
        // Fit the two paths after reserving the right-hand controls, before optional activity.
        let activity = left.split_off(at);
        let mut room = (space as usize).saturating_sub(left.iter().map(Span::width).sum());
        let folder = Span::styled(middle(&home_path(&app.session.root), room), HOME_TEXT.bold());
        room = room.saturating_sub(folder.width());
        left.push(folder);
        let label = "   Project ";
        if room >= label.len() + 6 {
            let path = middle(&home_path(checkout), room - label.len());
            let project = Span::styled(format!("{label}{path}"), HOME_META);
            room -= project.width();
            left.push(project);
        }
        if room >= 8 { left.extend(activity); }
    }
    put(frame, x, 0, space, one_row(left, space as usize));
    if bar(app, frame.area().height) == Bar::Top {
        toolbar_row(app, frame, x, toolbar_y, w);
    }
}

fn bar(app: &App, height: u16) -> Bar {
    if height < 9 || app.nav.is_some() || app.dash || matches!(app.overlay, Overlay::Palette | Overlay::Ribbon) { Bar::Hidden }
    else if matches!(app.overlay, Overlay::Modes | Overlay::Split(_)) { app.layout.toolbar }
    else if app.overlay != Overlay::None { Bar::Top }
    else { app.layout.toolbar }
}

fn toolbar_row(app: &App, frame: &mut Frame, x: u16, toolbar_y: u16, w: u16) {
    if app.overlay != Overlay::None {
        actions(app, frame, x, toolbar_y, w, &[(&app.keys.hint("esc", "back"), Hit::Back)]);
        return;
    }
    let more = (x + w).saturating_sub(6).max(x);
    let mut end = more;
    // Leave navigation in place when a draft appears or the agent starts.
    let mut context = Vec::new();
    let send;
    if app.session.disconnected() && app.session.starting.is_none() && app.session.conv.is_some() {
        context.push(("Reconnect", Hit::Leader('r')));
    } else if app.session.unconfirmed() && app.outgoing.is_some() {
        context.push(("Recover draft", Hit::Leader('d')));
    } else if app.koala_welcome() && !app.canvas_on() && asking(app).is_none() && !app.input.text.trim().is_empty() && app.menu().is_empty() {
        send = app.keys.button("Send", "enter");
        context.push((send.as_str(), Hit::Send));
    }
    for (label, action) in context {
        let len = Line::from(label).width() as u16;
        if x + len + 4 > end { break; }
        end -= len + 4;
        actions(app, frame, end, toolbar_y, len, &[(label, action)]);
    }
    let (count, needed) = toolbar(app).fold((0usize, 0), |(n, width), (label, _)| (n + 1, width + Span::raw(label).width()));
    let spare = (end.saturating_sub(x + 3) as usize).saturating_sub(needed);
    let gap = (spare / count.saturating_sub(1).max(1)).clamp(2, 5) as u16;
    let mut at = x;
    for (label, action) in toolbar(app) {
        let len = Line::from(label).width() as u16;
        if at + len + 3 > end { continue; }
        actions(app, frame, at, toolbar_y, len, &[(label, action)]);
        at += len + gap;
    }
    actions(app, frame, more, toolbar_y, w.min(6), &[("More ▾", Hit::More)]);
}

fn button(item: Button, app: &App) -> (&'static str, Hit) {
    use Button::*;
    match item {
        Worktrees => ("Worktrees", Hit::Leader('w')),
        New => ("+ New", Hit::Leader('n')),
        Terminal => ("Open Terminal", Hit::Terminal),
        Mode => (if app.layout.mode == crate::tui::Mode::Canvas { "Chat" } else { "Canvas" }, Hit::Control('n')),
        Review => ("Review", Hit::Control('r')),
        Servers => ("Servers", Hit::Leader('j')),
        Popups => ("Popups ▾", Hit::Popups),
        Inbox => ("Inbox", Hit::Control('l')),
        Sidebar => ("Sidebar", Hit::ToggleLeft),
        Projects => ("Projects", Hit::Leader('p')),
        Agents => ("Agents", Hit::Control('s')),
        Shell => ("Shell", Hit::Shell),
        Commands => ("Commands", Hit::Palette),
        Shortcuts => ("Shortcuts", Hit::Leader('?')),
        Layout => ("Layout", Hit::Leader(',')),
    }
}

fn toolbar(app: &App) -> impl Iterator<Item = (&str, Hit)> + '_ {
    let home = app.session.home();
    let list = if home { &app.layout.home_buttons } else { &app.layout.thread_buttons };
    let own = app.layout.buttons.iter().enumerate().filter(move |_| !home).map(|(i, b)| (b.label.as_str(), Hit::Custom(i)));
    list.iter().copied().filter(move |b| *b != Button::Terminal || !home).map(|b| button(b, app)).chain(own)
}

pub(super) fn layout_label<'a>(app: &App, row: &'a crate::tui::Row) -> &'a str {
    match row.button {
        Some(Button::Mode) => "Chat / Canvas",
        Some(b) => button(b, app).0,
        None => &row.label,
    }
}

pub(super) fn layout_editor(app: &App, edit: &crate::tui::Editor, frame: &mut Frame) {
    use ratatui::crossterm::event::KeyCode;
    use crate::tui::{Page, PAGES};
    app.hits.borrow_mut().clear();
    let area = frame.area();
    let (w, h) = (area.width.min(86), area.height.min(26));
    let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
    frame.render_widget(Clear, rect);
    if w < 18 || h < 7 {
        let label = app.keys.layout.hint(&app.keys, KeyCode::Esc, "cancel");
        actions(app, frame, 0, 0, w, &[(&label, Hit::LayoutKey(KeyCode::Esc))]);
        return;
    }
    let active = home_key().bold();
    let searching = edit.search.is_some();
    let keys = &app.keys.layout;
    let title = if app.layout == edit.saved { " Layout " } else { " Layout · preview " };
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(branch())
        .title(Span::styled(title, HOME_TEXT.bold())), rect);
    let (x, y, width) = (rect.x + 2, rect.y + 1, w - 4);
    if w >= 24 {
        put(frame, x + width - 3, rect.y, 3, Line::styled(" × ", HOME_META));
        hit(app, x + width - 3, rect.y, 3, 1, Hit::LayoutKey(KeyCode::Esc));
    }
    let pad = u16::from(h >= 17);
    let compact = width < 66;
    let mut at = x;
    if compact {
        actions(app, frame, x, y, 1, &[("‹", Hit::LayoutKey(KeyCode::BackTab))]);
        actions(app, frame, x + width - 1, y, 1, &[("›", Hit::LayoutKey(KeyCode::Tab))]);
        at += 2;
    }
    for &(page, name) in PAGES {
        if compact && edit.page != page { continue; }
        let title = format!(" {name} ");
        let len = (title.len() as u16).min(x + width - at);
        let on = !searching && page == edit.page;
        put(frame, at, y, len, Line::styled(title, if on { HOME_TEXT.bold().bg(HOME_SELECTED) } else { HOME_META }));
        hit(app, at, y, len, 1, Hit::LayoutPage(page));
        at += len + 1;
    }
    let search_y = y + 1 + pad;
    if h >= 8 || searching {
        if let Some(field) = &edit.search {
            put(frame, x, search_y, width, Line::styled("Find", active));
            field.draw_field(frame, Rect::new(x + 5, search_y, width - 5, 1));
            hit(app, x + 5, search_y, width - 5, 1, Hit::Search);
        } else {
            let label = keys.hint(&app.keys, KeyCode::Char('/'), "Search all settings");
            put(frame, x, search_y, width, Line::styled(label, home_key()));
            hit(app, x, search_y, width, 1, Hit::LayoutKey(KeyCode::Char('/')));
        }
    }
    let first = search_y + u16::from(h >= 8 || searching) + pad;
    let bottom = rect.bottom() - 2;
    let count = bottom.saturating_sub(first + 1 + pad) as usize;
    let start = edit.selected.saturating_sub(count / 2).min(edit.rows.len().saturating_sub(count));
    if edit.rows.is_empty() && count > 0 {
        put(frame, x, first, width, Line::styled("No matching settings", HOME_META));
    }
    for (i, row) in edit.rows.iter().enumerate().skip(start).take(count) {
        let y = first + (i - start) as u16;
        let label = layout_label(app, row);
        let value = match row.value.as_str() {
            "true" => "on", "false" => "off",
            "0" if matches!(row.label.as_str(), "Sidebar width" | "Maximum rows") => "auto",
            "0" if row.label == "Thread width" => "full",
            "" => "default", v => v,
        };
        let selected = edit.selected == i;
        let text = if selected { HOME_TEXT.bold() } else if value == "off" { HOME_META } else { HOME_TEXT };
        let value = if searching { String::new() }
            else if selected { format!("‹ {value} ›") } else { format!("  {value}  ") };
        let size = (shown(&value) as u16).min(width.saturating_sub(4));
        let line = Line::from(vec![
            Span::styled(if selected { "› " } else { "  " }, active),
            Span::styled(sidebar_field(label, (width - size - 2) as usize), text),
            Span::styled(value, if selected { active } else { HOME_META }),
        ]);
        put(frame, x, y, width, if selected { line.bg(HOME_SELECTED) } else { line });
        if searching {
            hit(app, x, y, width, 1, Hit::LayoutRow(i, KeyCode::Enter));
        } else {
            hit(app, x, y, width, 1, Hit::LayoutRow(i, KeyCode::Char(' ')));
            hit(app, x + width - size, y, 2, 1, Hit::LayoutRow(i, KeyCode::Left));
            hit(app, x + width - 2, y, 2, 1, Hit::LayoutRow(i, KeyCode::Right));
        }
    }
    if !searching && edit.page == Page::Questions {
        let top = first + edit.rows.len() as u16 + 1;
        let prefs = app.layout.questions;
        let room = bottom.saturating_sub(top + 2);
        if room >= 6 {
            let title = if prefs.notes == crate::tui::Notes::Focused { "Example · focused details require confirmation" }
                else if prefs.confirm { "Example · confirm before sending" } else { "Example · one-click answers" };
            put(frame, x, top, width, Line::styled(cut(title, width as usize), active));
            let sample = crate::types::Asks {
                text: "Which checks should I run?".into(),
                options: vec!["Unit tests".into(), "Full suite".into()],
                notes: vec!["Fast local checks".into(), "Include integration tests".into()],
                ..Default::default()
            };
            let pick = crate::Question { pick: Some(edit.example), ..Default::default() };
            let limit = if prefs.rows == 0 { room } else { room.min(prefs.rows - 1) };
            let rows = question_body(&pick, &sample, None, width, prefs.notes, limit as usize);
            for (i, (line, target)) in rows.into_iter().take(limit as usize).enumerate() {
                let y = top + i as u16 + 1;
                put(frame, x, y, width, line);
                if let Some(Hit::Answer(n)) = target { hit(app, x, y, width, 1, Hit::LayoutExample(n as usize - 1)); }
            }
        }
    }
    let hint = if let Some(error) = &edit.error {
        Line::styled(cut(error, width as usize), Style::new().fg(Color::Yellow))
    } else {
        let arrows = |a, b| format!("{}{}", keys.hint(&app.keys, a, ""), keys.hint(&app.keys, b, ""));
        let nav = arrows(KeyCode::Up, KeyCode::Down);
        let adjust = arrows(KeyCode::Left, KeyCode::Right);
        let tabs = keys.hint(&app.keys, KeyCode::Tab, "page");
        let bar = matches!(edit.page, Page::HomeBar | Page::ThreadBar);
        let help = if searching { format!("{nav} select   {tabs}") }
            else if bar { format!("{adjust} move   {}   {tabs}", keys.hint(&app.keys, KeyCode::Char(' '), "show/hide")) }
            else { format!("{nav} select   {adjust} adjust   {tabs}") };
        Line::styled(cut(&help, width as usize), HOME_META)
    };
    if bottom > first { put(frame, x, bottom - 1, width, hint); }
    let save = if searching { app.keys.hint("enter", "Go to setting") } else { keys.hint(&app.keys, KeyCode::Enter, "Save") };
    let cancel = if searching { app.keys.hint("esc", "Back") } else { keys.hint(&app.keys, KeyCode::Esc, "Cancel") };
    let undo = keys.hint(&app.keys, KeyCode::Char('u'), "Undo");
    let mut controls = vec![(save.as_str(), Hit::LayoutKey(KeyCode::Enter)), (cancel.as_str(), Hit::LayoutKey(KeyCode::Esc))];
    if !searching && edit.can_undo && edit.saved == app.layout { controls.push((&undo, Hit::LayoutKey(KeyCode::Char('u')))); }
    actions(app, frame, x, bottom, width, &controls);
    if width as usize >= controls.iter().map(|(s, _)| shown(s) + 2).sum::<usize>() + 7 {
        put_right(frame, x, bottom, width, Line::styled(format!("{} / {}", (edit.selected + 1).min(edit.rows.len()), edit.rows.len()), HOME_META));
    }
}

fn shortcut_rows(keys: &crate::keys::Keys, query: &str, w: u16) -> Vec<Line<'static>> {
    let mut rows = Vec::new();
    let mut group = |title: &str, entries: &[(&'static str, &str)], direct: bool| {
        let start = rows.len();
        for &(action, binding) in entries {
            if binding.is_empty() || binding.starts_with("prefix ") || binding.starts_with("ctrl-z ") { continue; }
            let key = if direct { keys.shown(binding) } else { binding.to_string() };
            if !format!("{title} {action} {key} {binding}").to_lowercase().contains(query) { continue; }
            if rows.len() == start { rows.push(Line::styled(title.to_string(), branch().bold())); }
            let key = if key.is_empty() { "off" } else { &key };
            let col = (w as usize / 4).clamp(7, 14).max(shown(key) + 1);
            if col + 10 > w as usize {
                rows.push(Line::styled(key.to_owned(), Style::new().fg(accent())));
                rows.extend(wrap(action, w as usize - 4).into_iter().map(Line::from));
                continue;
            }
            let room = w as usize - 4 - col;
            for (i, text) in wrap(action, room).into_iter().enumerate() {
                let label = if i == 0 { key } else { "" };
                rows.push(Line::from(vec![Span::styled(format!("{label:<col$}"), Style::new().fg(accent())), Span::raw(text)]));
            }
        }
    };
    group("Compose", &[
        ("Keyboard shortcuts", "f1"), ("Palette · empty draft", "ctrl-k"), ("Commands", "ctrl-p"),
        ("Send or steer", "enter"), ("New line", "shift-enter"), ("New line", "ctrl-j"),
        ("Queue message", "alt-enter"), ("Recover queued message", "alt-up"), ("Mention file", "@"),
        ("Stop agent · empty draft", "esc"), ("Clear, stop or quit twice", "ctrl-c"),
    ], true);
    group("Edit draft", &[("Clear draft", "ctrl-u"), ("Cut to line end", "ctrl-k"), ("Line start / end", "ctrl-a / ctrl-e"),
        ("Move by word", "alt-left / alt-right"), ("Normal mode", "esc"), ("Insert text", "i / a / o"),
        ("Visual selection", "v / V"), ("Undo / redo", "u / ctrl-r")], true);
    let mut chord_group = |title: &str, chords: &crate::keys::Chords, tabs: bool, local: bool| {
        let entries = chords.help(local.then_some(keys));
        let mut entries: Vec<_> = entries.iter().map(|(a, b)| (*a, b.as_str())).collect();
        if tabs { entries.push(("Select tab", "0–9")); }
        group(title, &entries, false);
    };
    let leader = keys.shown("ctrl-z");
    if !leader.is_empty() { chord_group(&format!("Workspace · {leader} then"), &keys.workspace, false, false); }
    if let Some(prefix) = keys.pane_prefix() {
        chord_group(&format!("Tabs and panes · {} then", crate::keys::label(prefix)), &keys.panes, true, false);
    }
    chord_group("Sidebar", &keys.sidebar, false, true);
    chord_group("Worktree picker", &keys.worktrees, false, true);
    chord_group("Layout", &keys.layout, false, true);
    chord_group("Question choices", &keys.questions, false, true);
    group("Branch stack", &[("Select branch", "up / down"), ("Switch checkout", "enter"), ("New layer on checked-out branch", "n"),
        ("Insert between checkout and children", "i"), ("Restack", "r"), ("Review against parent", "v"),
        ("Copy PR commands", "p"), ("Take out and keep branch", "x x"), ("Back", "esc")], true);
    group("Pane controls", &[("Split right / down", "ctrl-alt-| / ctrl-alt--"), ("Move up / down", "ctrl-alt-k / ctrl-alt-j"),
        ("Zoom pane", "ctrl-alt-z"), ("Show pane numbers", "ctrl-alt-q"), ("Switch subagent", "ctrl-left / ctrl-right")], true);
    group("Mallee commands", crate::COMMANDS, true);
    group("Threads", &[("Pin thread", "alt-p"), ("Archive thread", "alt-a"), ("Delete thread", "alt-x"), ("Archived threads", "alt-h")], true);
    group("Write an answer", &[("Reply to suggestion", "⌥1…9"), ("Send text", "enter"), ("New line", "ctrl-j"), ("Keep text and go back", "esc")], true);
    group("Read thread", &[("Start reading", "ctrl-g"), ("Scroll", "pageup / pagedown"), ("First / last", "gg / G"),
        ("Find", "/"), ("Next / previous match", "n / N"), ("Fold details", "tab"), ("Select / copy", "v / y"), ("Comment / remember", "c / m"), ("Return to draft", "esc")], true);
    group("Review", &[("Chat / review focus", "ctrl-alt-h / ctrl-alt-l"), ("Pick review or PR", "O"),
        ("First pass by an agent", "R"), ("Toggle side by side", "s"),
        ("Review home", "H"), ("Comment type", "ctrl-t"), ("Comment severity", "ctrl-g"),
        ("Comment", "c"), ("Resolve / reopen", "r / o"), ("Fix finding", "x"), ("Send findings", "/fix")], true);
    rows
}

fn hook_rows(status: &crate::hooks::Status, query: &str, width: usize) -> Vec<Line<'static>> {
    use crate::hooks::State;
    let mut rows = Vec::new();
    let auto = if status.auto_install { "on" } else { "off" };
    let ready = status.entries.iter().filter(|e| e.state == State::Current).count();
    let path_column = 12 + status.entries.iter().map(|e| shown(e.agent)).max().unwrap_or_default();
    rows.push(Line::styled(format!("Auto-install {auto} · {ready}/{} files current", status.entries.len()), grey()));
    rows.push(Line::default());
    for entry in &status.entries {
        let state = entry.state.label();
        let note = entry.issue.as_deref().unwrap_or("");
        if !format!("{} {state} {} {note}", entry.agent, entry.path).to_lowercase().contains(query) { continue; }
        let color = match entry.state {
            State::Current => Color::Green,
            State::Missing if !status.auto_install => Color::Gray,
            State::Blocked => Color::LightRed,
            _ => Color::Yellow,
        };
        let mut line = Line::from(vec![Span::styled(format!("{state:<10}"), Style::new().fg(color)), Span::raw(entry.agent).bold()]);
        if width >= path_column + shown(&entry.path) {
            line.push_span(Span::styled(format!("{:n$}{}", "", entry.path, n = path_column - line.width()), grey()));
            rows.push(line);
        } else {
            rows.push(line);
            rows.extend(wrap(&entry.path, width).into_iter().map(|p| Line::styled(p, grey())));
        }
        rows.extend(wrap(note, width).into_iter().filter(|s| !s.is_empty()).map(|s| Line::styled(s, Style::new().fg(color))));
    }
    if rows.len() == 2 {
        rows.push(Line::from(if query.is_empty() { "No agent configuration found" } else { "No matching hooks" }));
    }
    rows.push(Line::default());
    rows.extend(wrap("Local files only. Preview changes with mallee hooks on --dry-run", width).into_iter().map(|s| Line::styled(s, grey())));
    rows
}

pub(super) fn help(help: &mut crate::Help, keys: &crate::keys::Keys, frame: &mut Frame) {
    let area = frame.area();
    help.refresh = None;
    let (w, h) = (area.width.min(64), area.height.min(24));
    if w < 8 || h < 5 { return; }
    let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
    frame.render_widget(Clear, rect);
    let query = help.filter.to_lowercase();
    let (label, rows, hint) = match &help.hooks {
        Some(status) => ("Agent hooks", hook_rows(status, &query, w as usize - 4), keys.hint("enter", "refresh")),
        None => ("Shortcuts", shortcut_rows(keys, &query, w), keys.hint("up / down", "scroll")),
    };
    help.page = (h - 4) as usize;
    if help.hooks.is_some() {
        help.refresh = Some(Rect::new(rect.x + 1, rect.bottom() - 1, (shown(&hint) as u16 + 2).min(w - 2), 1));
    }
    help.offset = help.offset.min(rows.len().saturating_sub(help.page));
    let title = format!(" {label}  v{}  {}–{} / {} ", env!("CARGO_PKG_VERSION"), (help.offset + 1).min(rows.len()), (help.offset + help.page).min(rows.len()), rows.len());
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(branch()).title(title)
        .title_bottom(format!(" {hint}   {} ", keys.hint("esc", "close"))), rect);
    let (x, y, width) = (rect.x + 2, rect.y + 1, w - 4);
    let filter = if query.is_empty() { "Type to filter".into() } else { format!("Find  {}", help.filter) };
    let filter = Line::styled(filter, grey());
    let cursor = if query.is_empty() { 0 } else { filter.width().min(width as usize - 1) as u16 };
    frame.set_cursor_position((x + cursor, y));
    put(frame, x, y, width, filter);
    if rows.is_empty() { put(frame, x, y + 1, width, Line::from("No matching shortcuts")); }
    for (i, row) in rows.into_iter().skip(help.offset).take(help.page).enumerate() {
        put(frame, x, y + 2 + i as u16, width, row);
    }
}

pub(super) fn workspace_popup(app: &App, frame: &mut Frame) {
    let area = frame.area();
    if area.width < 8 || area.height < 4 { return; }
    let pane_title;
    let (title, width, height) = if app.prefix {
        pane_title = format!(" Tabs and panes · {} ", sidebar_prefix(app));
        (pane_title.as_str(), 46, 11)
    } else if let Some(menu) = &app.jobs {
        (" Jobs · this checkout ", 66, 8 + menu.rows.len().min(6) as u16)
    } else {
        pane_title = format!(" Projects & tools · {} ", app.keys.shown("ctrl-z"));
        (pane_title.as_str(), 32, 13)
    };
    let (w, h) = (width.min(area.width), height.min(area.height));
    let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
    frame.render_widget(Clear, rect);
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(branch()).title(title), rect);
    let (x, y, w) = (rect.x + 2, rect.y + 1, w - 4);
    if app.prefix {
        let toggle = if app.left_at.is_some() || left_open(app, app.cols) { "Hide sidebar" } else { "Show sidebar" };
        let pairs = [
            [('b', toggle), ('?', "All shortcuts")],
            [('e', "Enter sidebar"), ('|', "Split right")],
            [('f', "Focus / all"), ('-', "Split down")],
            [('c', "New tab"), ('o', "Next pane")],
            [('p', "Previous tab"), ('z', "Zoom pane")],
            [('n', "Next tab"), ('!', "Pane to tab")],
            [('l', "Last tab"), ('v', "Agent terminal")],
            [(',', "Rename tab"), ('[', "Read thread")],
            [(':', "Commands"), ('w', "Worktrees")],
        ];
        for (i, pair) in pairs.iter().take((h - 2) as usize).enumerate() {
            for (j, &(key, label)) in pair.iter().enumerate() {
                let col = w / 2;
                let at = x + j as u16 * col;
                let row = y + i as u16;
                let text = cut(label, col.saturating_sub(4) as usize);
                let suffix = app.keys.panes.shown(key);
                put(frame, at, row, col, Line::from(vec![Span::styled(format!("{suffix:1}  "), Style::new().fg(accent()).bold()), Span::raw(text)]));
                hit(app, at, row, col, 1, Hit::Shortcut(key));
            }
        }
    } else if let Some(menu) = &app.jobs {
        let count = menu.rows.len().min(h.saturating_sub(6).max(1) as usize);
        let start = (menu.selected + 1).saturating_sub(count);
        for (i, job) in menu.rows.iter().enumerate().skip(start).take(count) {
            let row = y + (i - start) as u16;
            let label = format!("{}  {}  ·  {}", job.status.label(), job.run.name, job.run.program);
            let style = if i == menu.selected { Style::new().fg(accent()).bold() } else { grey() };
            put(frame, x, row, w, Line::styled(cut(&label, w as usize), style));
            hit(app, x, row, w, 1, Hit::Job(i));
        }
        let bottom = rect.bottom() - 2;
        let lines = menu.preview.trim_end().lines().rev().take(h.saturating_sub(count as u16 + 4) as usize);
        for (i, text) in lines.enumerate() {
            put(frame, x, bottom - 1 - i as u16, w, Line::from(text));
        }
        let close = app.keys.hint("esc", "close");
        if menu.rows.is_empty() {
            put(frame, x, bottom, w, Line::styled(close, grey()));
        } else {
            let open = app.keys.hint("enter", "open terminal");
            let offset = shown(&open) as u16 + 2;
            actions(app, frame, x, bottom, w, &[(&open, Hit::Job(menu.selected))]);
            put(frame, x + offset, bottom, w.saturating_sub(offset), Line::styled(format!("{} select   {close}", app.keys.shown("up / down")), grey()));
        }
    } else {
        for (i, (key, label)) in [('p', "Projects"), ('w', "Switch worktree"), ('n', "New worktree"),
            ('s', "Branch stack"), ('b', if app.left_at.is_some() || left_open(app, app.cols) { "Hide sidebar" } else { "Show sidebar" }),
            ('e', "Focus sidebar"), ('v', "Review changes"), ('j', "Jobs and servers"), ('o', "Agent terminal"),
            (',', "Layout"), ('?', "Keyboard shortcuts")].into_iter().take((h - 2) as usize).enumerate() {
            let row = y + i as u16;
            let suffix = app.keys.workspace.shown(key);
            put(frame, x, row, w, Line::from(vec![Span::styled(format!("{suffix:1}   "), Style::new().fg(accent()).bold()), Span::raw(label)]));
            hit(app, x, row, w, 1, Hit::Shortcut(key));
        }
    }
}

pub(super) struct Tools {
    pub items: Vec<(String, Hit)>,
    pub selected: usize,
}

pub(super) fn tools(app: &App, y: u16) -> Tools {
    let hits = app.hits.borrow();
    let (x, width) = column(app, app.cols);
    let visible = |action| hits.iter().any(|(r, h)| r.y == y && r.x >= x && r.right() <= x + width && *h == action);
    let mut items = Vec::new();
    if !app.session.pane().is_empty() {
        items.push(("Full screen", Hit::Leader('o')));
        items.extend([Button::Worktrees, Button::New].map(|b| button(b, app)));
    }
    if !crate::slash::native(&app.session.agent).is_empty() {
        items.push(("Agent commands", Hit::Native));
    }
    items.extend(toolbar(app));
    items.push(button(Button::Layout, app));
    items.push((if app.layout.thread().turn_stats { "Hide turn stats" } else { "Show turn stats" }, Hit::TurnStats));
    if app.outgoing.is_some() && app.session.pending.is_some() && !visible(Hit::Leader('d')) {
        items.push(("Recover draft", Hit::Leader('d')));
    }
    items.extend([Button::Shell, Button::Agents, Button::Commands].map(|b| button(b, app)));
    items.extend(Button::ALL.iter().filter(|&&b| b != Button::Sidebar && (b != Button::Terminal || !app.session.home())).map(|&b| button(b, app)));
    items.push(("Toggle sidebar", Hit::ToggleLeft));
    let mut seen = Vec::new();
    items.retain(|&(_, action)| {
        if visible(action) || seen.contains(&action) { return false; }
        seen.push(action);
        true
    });
    Tools { items: items.into_iter().map(|(l, h)| (l.to_string(), h)).collect(), selected: 0 }
}

fn tools_menu(app: &App, frame: &mut Frame, menu: &Tools) {
    let Some((anchor, _)) = app.hits.borrow().iter().find(|(_, h)| *h == Hit::More).copied() else { return };
    let (items, selected) = (&menu.items, menu.selected);
    let area = frame.area();
    let width = 23.min(area.width);
    let x = anchor.right().saturating_sub(width);
    let above = anchor.y > area.height / 2;
    let room = if above { anchor.y } else { area.height.saturating_sub(anchor.bottom()) };
    let count = items.len().min(room.saturating_sub(2) as usize);
    if count == 0 || width < 4 { return; }
    let start = (selected + 1).saturating_sub(count);
    let y = if above { anchor.y - count as u16 - 2 } else { anchor.bottom() };
    let rect = Rect::new(x, y, width, count as u16 + 2);
    frame.render_widget(Clear, rect);
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(branch()), rect);
    for (i, (label, _)) in items.iter().enumerate().skip(start).take(count) {
        let y = rect.y + 1 + (i - start) as u16;
        let line = if i == selected {
            Line::styled(format!(" › {label}"), Style::new().fg(accent()).bold())
        } else { Line::styled(format!("   {label}"), grey()) };
        put(frame, x + 1, y, width - 2, line);
        hit(app, x + 1, y, width - 2, 1, Hit::Tool(i));
    }
}

/// A native thread title wins over the first request. Ignore handoff boilerplate.
pub(super) fn conversation_title(app: &App) -> Option<&str> {
    let named = app.session.named.trim();
    if !named.is_empty() { return Some(named); }
    if let Some(c) = &app.session.conv && !is_handoff(&c.asked) && let Some(words) = request_title(&c.asked) { return Some(words); }
    // a handed one is named by what was said with the handoff, as the threads list names it; the
    // conversation it carried on from only when nothing was
    app.session.live.values().map(|t| &**t).find_map(asked_words).or_else(|| app.session.before.iter().find_map(asked_words))
}

/// What a turn asked, in a line, for a title: a handoff's own words (none when it said nothing with it).
fn asked_words(t: &crate::types::Turn) -> Option<&str> {
    if t.kind != "asked" { return None; }
    let text = if is_handoff(&t.text) { t.text.split_once(crate::handoff::SAID)?.1 } else { &t.text };
    request_title(text)
}

fn request_title(text: &str) -> Option<&str> {
    let line = text.trim_start().trim_start_matches("/goal ").trim().lines().next()?;
    (!line.starts_with(['[', '/'])).then_some(line)
}

/// The subs' sidebar's columns, its rule included.
pub const SIDE: u16 = 36;

/// The agents' sidebar's width, as dragged, else SIDE; two fifths of the screen while it holds a plan.
pub fn side_w(app: &App) -> u16 {
    if plan_shown(app).is_some() || app.note_open.is_some() { return (app.cols * 2 / 5).clamp(SIDE, 90); }
    app.agents_width.unwrap_or(SIDE)
}

/// Claude's plan for review, while it is not started nor closed: its file, shown in the right sidebar.
pub fn plan_shown(app: &App) -> Option<String> {
    app.session.plan().filter(|(n, _)| app.plan_closed != Some(*n)).map(|(_, file)| file)
}

/// Whether the right sidebar can show: a conversation (not the home or the dash), room for it.
pub fn side_fits(app: &App, width: u16) -> bool {
    // on the home only a note opened there
    !app.dash && (!app.session.home() || app.note_open.is_some()) && width >= 100
}

/// Whether it shows: it can, and ⌃S has not closed it.
pub fn side_open(app: &App, width: u16) -> bool {
    side_fits(app, width) && (plan_shown(app).is_some() || app.note_open.is_some() || app.right.unwrap_or(app.session.tabs.len() >= 2))
}

/// Claude's plan for review beside the thread, as claude's own sidebar has it: the plan, Start under it.
/// A note beside the thread, as the plan is: its title, version and writer, its text.
fn note_side(app: &App, frame: &mut Frame, file: &std::path::Path) {
    let (title, said, body) = mallee::notes::shown(file).unwrap_or_else(|| (String::new(), String::new(), format!("{} is gone", file.display())));
    doc_side(app, frame, &title, &said, &body, None);
}

fn plan_side(app: &App, frame: &mut Frame, file: &str) {
    // ponytail: read and laid out at each draw (a plan is a page or two); kept if one grows long
    let text = std::fs::read_to_string(file).unwrap_or_else(|_| format!("{file} is gone"));
    doc_side(app, frame, "plan", "for review", &text, Some(("[ Start ]", Hit::PlanStart, "click a line to comment on it")));
}

/// A document in the right panel: a title, a word after it, its markdown, an action at its foot.
fn doc_side(app: &App, frame: &mut Frame, title: &str, said: &str, text: &str, act: Option<(&str, Hit, &str)>) {
    let full = frame.area();
    let side = side_w(app);
    let x0 = full.width - side;
    let (x, w) = (x0 + 2, side - 4);
    let bottom = full.height.saturating_sub(1);
    for y in 2..=bottom {
        put(frame, x0, y, 1, Line::styled("│", branch()));
    }
    put(frame, x, 2, w.saturating_sub(2), Line::from(vec![Span::styled(cut(title, (w as usize).saturating_sub(4)), Style::new().bold()), Span::styled(format!("  {said}"), dim())]));
    put(frame, x + w - 1, 2, 1, Line::styled("×", dim()));
    hit(app, x + w - 1, 2, 1, 1, Hit::PlanClose);
    let mut lines = Vec::new();
    said_lines(Content { chat: false, thread: app.layout.thread(), copy: "" }, text, w as usize, &mut lines);
    // the plan's lines, as said, for a click to comment on one; the one commented on lit
    let pick = act.is_some();
    let said: Vec<String> = if pick { lines.iter().map(|l| mallee::session::plan_quote(text, &l.spans.iter().map(|s| s.content.as_ref()).collect::<String>())).collect() } else { vec![] };
    let tall: Vec<usize> = if pick { lines.iter().map(|l| Paragraph::new(l.clone()).wrap(Wrap { trim: false }).line_count(w).max(1)).collect() } else { vec![] };
    if let Some(on) = app.plan_pick().filter(|_| pick) {
        for (l, t) in lines.iter_mut().zip(&said) {
            if t == on { *l = l.clone().bg(Color::Indexed(236)); }
        }
    }
    let body = Paragraph::new(lines).wrap(Wrap { trim: false });
    let (rows, all) = (bottom.saturating_sub(7), body.line_count(w));
    let top = app.plan_scroll.get().min(all.saturating_sub(rows as usize));
    app.plan_scroll.set(top);
    let below = all.saturating_sub(top + rows as usize);
    frame.render_widget(body.scroll((top as u16, 0)), Rect { x, y: 4, width: w, height: rows });
    hit(app, x0 + 1, 3, side - 1, rows + 1, Hit::PlanBody);
    let mut row = 0;
    for (i, h) in tall.iter().enumerate() {
        let (from, to) = (row.max(top), (row + h).min(top + rows as usize));
        if from < to && !said[i].is_empty() { hit(app, x, 4 + (from - top) as u16, w, (to - from) as u16, Hit::PlanLine(i)); }
        row += h;
    }
    if pick { *app.plan_lines.borrow_mut() = said; }
    if below > 0 {
        put(frame, x, 4 + rows, w, Line::styled(format!("↓ {below} more"), dim()));
    }
    if let Some((label, act, hint)) = act {
        let on = app.plan_pick().map(|l| format!("comment on “{l}” below · click it to clear"));
        actions(app, frame, x, bottom.saturating_sub(1), label.chars().count() as u16, &[(label, act)]);
        put(frame, x + label.chars().count() as u16 + 2, bottom.saturating_sub(1), w.saturating_sub(11), Line::styled(cut(on.as_deref().unwrap_or(hint), w.saturating_sub(11) as usize), dim()));
    }
}

/// Words cut to n columns, an ellipsis where they were cut.
pub fn cut(t: &str, n: usize) -> String {
    if n == 0 { return String::new(); }
    let text = Span::raw(t);
    if text.width() > n { format!("{}…", cell_prefix(&text, n - 1)) } else { t.to_string() }
}

/// The subs' sidebar, at the right under the title: what they come to, then the main agent
/// and its subs as a tree, each its state, name, agent and where it works, its task, and what it does
/// (its question, where it asks); the one shown lit. A click goes into one, as ⌃←→ does.
fn sidebar(app: &App, frame: &mut Frame) {
    if let Some(file) = &app.note_open {
        return note_side(app, frame, file);
    }
    if let Some(file) = plan_shown(app) {
        return plan_side(app, frame, &file);
    }
    let full = frame.area();
    let side = side_w(app);
    let x0 = full.width - side;
    let (x, w) = (x0 + 2, (side - 3) as usize);
    let bottom = full.height.saturating_sub(1);
    for y in 2..=bottom {
        put(frame, x0, y, 1, Line::styled("│", branch()));
    }
    hit(app, x0, 2, 1, bottom.saturating_sub(1), Hit::Edge(crate::Edge::Agents));
    let subs = app.session.tabs.get(1..).unwrap_or_default();
    let n = |s: &str| subs.iter().filter(|t| t.state == s).count();
    let mut head = vec![Span::styled("agents", Style::new().bold())];
    let said: Vec<String> = [("asks", n("asks")), ("working", n("working")), ("done", n("done"))].iter().filter(|(_, k)| *k > 0).map(|(s, k)| format!("{k} {s}")).collect();
    if !said.is_empty() {
        head.push(Span::styled(format!("  {}", said.join(" · ")), Style::new().fg(if n("asks") > 0 { Color::Yellow } else { Color::DarkGray })));
    }
    put(frame, x, 2, w as u16, Line::from(head));
    let board = &app.session.board;
    let mut y = 4u16;
    // the board, where there is one, keeps the rows it needs under the agents
    let board_rows = if board.is_empty() { 0 } else { 3 + board.len() as u16 + board.iter().filter(|b| b.done && !b.came_to.is_empty()).count() as u16 };
    // memory: its facts, those kept from this conversation's thread shown
    let thread: String = app.session.tabs.first().map(|t| t.thread.trim_start_matches("ses_").chars().take(8).collect()).unwrap_or_default();
    let facts: Vec<crate::memory::Fact> = crate::memory::listed().into_iter().map(|(_, f)| f).collect();
    let here: Vec<&crate::memory::Fact> = facts.iter().filter(|f| !thread.is_empty() && f.from == thread).collect();
    let memory_rows = if facts.is_empty() { 0 } else { 3 + here.len().min(2) as u16 + 1 };
    let last = bottom.saturating_sub(4 + (board_rows + memory_rows).min(bottom / 2));
    // no subs yet: the agent alone, and how it gets some
    if app.session.tabs.is_empty() {
        let mut row = vec![Span::styled("▌ ", Style::new().fg(accent()).bold())];
        row.extend(logo(&app.session.agent));
        row.extend([Span::styled(app.agent_name().to_string(), Style::new().bold()), Span::styled(format!(" {}", model_name(&app.session.model)), dim())]);
        put(frame, x, y, w as u16, Line::from(row));
        put(frame, x, y + 1, w as u16, Line::styled("  no subs: it starts them with mallee sub", dim()));
        y += 3;
    }
    for (i, t) in app.session.tabs.iter().enumerate() {
        if y > last {
            break;
        }
        let shown = t.pane == app.session.pane();
        let start = y;
        let lit = |on: bool| if on { Style::new().bold().add_modifier(Modifier::REVERSED) } else { Style::new().bold() };
        if i == 0 {
            let bar = Span::styled(if shown { "▌ " } else { "  " }, Style::new().fg(accent()).bold());
            let model = if shown { app.session.model.clone() } else { t.model.clone() };
            let mut row = vec![bar.clone()];
            row.extend(logo(&t.agent));
            row.push(Span::styled(t.name.clone(), lit(false)));
            if t.name != t.agent { row.push(Span::styled(format!(" {}", t.agent), dim())); }
            row.push(Span::styled(format!(" {}", model_name(&model)), dim()));
            put(frame, x, y, w as u16, Line::from(row));
            let now = if !shown { app.keys.hint("ctrl-left", "back to it") } else if app.session.working() { "working".into() } else { "at rest".into() };
            put(frame, x, y + 1, w as u16, Line::from(vec![bar.clone(), Span::styled(now, if shown && app.session.working() { Style::new().fg(Color::Blue) } else { dim() })]));
            y += 2;
            // its subagents, while it is the one shown: each at work or done, a click opens its thread
            let subagents: Vec<&Turn> = if shown { app.session.before.iter().chain(app.session.live.values().map(|t| &**t)).filter(|t| t.kind == "sub").collect() } else { vec![] };
            for (k, s) in subagents.iter().enumerate() {
                if y > last {
                    break;
                }
                let (own, running) = crate::readers::sub_thread(s);
                let n = own.iter().filter(|x| x.kind == "tool").count();
                let (sign, c) = if running { (spin(), accent()) } else if s.status == "error" { ("×", Color::Red) } else { ("✓", Color::Green) };
                hit(app, x, y, w as u16, 1, Hit::Sub(k));
                put(frame, x, y, w as u16, Line::from(vec![
                    bar.clone(),
                    Span::styled(if k + 1 == subagents.len() { "└ " } else { "├ " }, branch()),
                    Span::styled(format!("{sign} "), Style::new().fg(c)),
                    Span::styled(cut(&format!("{} · {}", s.from, s.text), w.saturating_sub(14)), grey()),
                    Span::styled(format!("  {n}"), dim()),
                ]));
                y += 1;
            }
            y += 1;
            // its thread, and how many facts were kept from it
            let title = shown.then(|| conversation_title(app)).flatten()
                .or_else(|| app.session.heads.iter().find(|h| h.id == t.thread && !h.asked.is_empty()).map(|h| h.asked.as_str()));
            if title.is_some() || !here.is_empty() {
                let kept = if here.is_empty() { String::new() } else { format!(" · {} fact{}", here.len(), if here.len() == 1 { "" } else { "s" }) };
                let title = cut(title.unwrap_or("thread"), w.saturating_sub(2 + kept.chars().count()));
                put(frame, x, y - 1, w as u16, Line::from(vec![bar, Span::styled(title, Style::new().fg(Color::Magenta)), Span::styled(kept, dim())]));
                y += 1;
            }
        } else {
            let end = i + 1 == app.session.tabs.len();
            let (fork, stem) = if end { ("└ ", "  ") } else { ("├ ", "│ ") };
            let (mark, c) = match t.state {
                "working" => ("◆", Color::Blue),
                "asks" => ("?", Color::Yellow),
                "done" => ("✓", Color::Green),
                "ended" => ("×", Color::Red),
                _ => ("◇", Color::DarkGray),
            };
            let mut head = vec![Span::styled(fork, branch()), Span::styled(format!("{mark} "), Style::new().fg(c).bold())];
            head.extend(logo(&t.agent));
            let free = w.saturating_sub(head.iter().map(Span::width).sum());
            head.push(Span::styled(middle(&t.name, free), lit(shown)));
            let mut spare = free.saturating_sub(t.name.len());
            if !t.place.is_empty() && spare > 2 {
                let label = middle(&t.place, spare - 1);
                spare = spare.saturating_sub(1 + Span::raw(&label).width());
                head.push(Span::styled(format!(" {label}"), home_key()));
            }
            let mut detail = |label: String, style| {
                let len = Span::raw(&label).width();
                if len <= spare { head.push(Span::styled(label, style)); spare -= len; }
            };
            if let Some(b) = board.iter().find(|b| !b.done && b.held_by(&t.pane, t.pid)) {
                detail(format!(" #{}", b.n), Style::new().fg(Color::Magenta));
            }
            if !t.from.is_empty() { detail(format!(" ← {}", t.from), Style::new().fg(Color::Magenta)); }
            if t.name.rsplit('-').next() != Some(&t.agent) { detail(format!(" {}", t.agent), dim()); }
            if t.thread.is_empty() {
                if !t.model.is_empty() { detail(format!(" {}", model_name(&t.model)), dim()); }
            } else if spare >= 5 {
                // Older panes recorded just the prefix. Never guess between two titles.
                let mut matches = app.session.heads.iter().filter(|h| h.id == t.thread || h.id.trim_start_matches("ses_").starts_with(&t.thread));
                let title = matches.next().filter(|h| !h.asked.is_empty() && matches.next().is_none()).map_or("fork", |h| h.asked.as_str());
                head.push(Span::styled(format!(" ⑂ {}", cut(title, spare - 3)), Style::new().fg(Color::Magenta)));
            }
            put(frame, x, y, w as u16, Line::from(head));
            let inner = w.saturating_sub(4);
            put(frame, x, y + 1, w as u16, Line::from(vec![Span::styled(stem, branch()), Span::from("  "), Span::from(cut(&t.task, inner))]));
            let mut rows: Vec<Line> = match t.state {
                "working" => vec![Line::styled(cut(if t.doing.is_empty() { "working" } else { &t.doing }, inner), Style::new().fg(Color::Blue))],
                // its question, in two lines at most, and how to answer it
                "asks" => {
                    let mut q: Vec<Line> = wrap(&format!("asks: {}", t.said.replace('\n', " ")), inner).into_iter().take(2).map(|l| Line::styled(l, Style::new().fg(Color::Yellow))).collect();
                    q.push(Line::styled("click to answer", dim()));
                    q
                }
                "done" => vec![Line::styled(cut(&format!("done · {}", t.said.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim()), inner), Style::new().fg(Color::Green))],
                "ended" => vec![Line::styled("ended", Style::new().fg(Color::Red))],
                _ => vec![Line::styled("at rest", dim())],
            };
            for child in &t.children {
                rows.push(Line::styled(format!("↳ {}", middle(child, inner.saturating_sub(2))), grey()));
            }
            rows.truncate((last + 1).saturating_sub(y + 2) as usize);
            let k = rows.len() as u16;
            for (j, r) in rows.into_iter().enumerate() {
                let mut spans = vec![Span::styled(stem, branch()), Span::from("  ")];
                spans.extend(r.spans);
                put(frame, x, y + 2 + j as u16, w as u16, Line::from(spans));
            }
            // its task, what it does, and a gap the tree runs on through
            y += 2 + k;
            if !end {
                put(frame, x, y, 2, Line::styled("│", branch()));
            }
            y += 1;
        }
        hit(app, x0, start, side, y.saturating_sub(start + 1).max(1), Hit::Tab(i));
    }
    // the board: each task, how it stands and whose it is; what a done one came to
    if !board.is_empty() {
        // straight under the agents, as EE10 has it
        let count = |f: &dyn Fn(&crate::board::Task) -> bool| board.iter().filter(|b| f(b)).count();
        let (todo, taken, done) = (count(&|b| b.by.is_empty() && !b.done), count(&|b| !b.by.is_empty() && !b.done), count(&|b| b.done));
        put(frame, x, y, w as u16, Line::from(vec![Span::styled("board", Style::new().bold()), Span::styled(format!("  {todo} to do · {taken} taken · {done} done"), dim())]));
        y += 2;
        for b in board {
            if y + 2 > bottom {
                break;
            }
            let (c, words) = if b.done { (Color::Green, dim()) } else if b.by.is_empty() { (Color::White, Style::new()) } else { (Color::Blue, Style::new()) };
            let who = if b.by.is_empty() { Span::styled("to do", Style::new().fg(Color::Yellow)) } else {
                Span::styled(middle(&b.name, w.saturating_sub(10)), dim())
            };
            let num = format!("{} {} ", crate::board::mark(b), b.n);
            let room = w.saturating_sub(num.chars().count() + who.width() + 1);
            put(frame, x, y, w as u16, Line::from(vec![Span::styled(num, Style::new().fg(c).bold()), Span::styled(format!("{:<room$} ", cut(&b.what, room)), words), who]));
            y += 1;
            if b.done && !b.came_to.is_empty() {
                put(frame, x, y, w as u16, Line::from(vec![Span::styled("│   ", branch()), Span::styled(cut(&b.came_to, w - 4), Style::new().fg(Color::Green))]));
                y += 1;
            }
        }
    }
    if !facts.is_empty() && y + 3 < bottom.saturating_sub(3) {
        put(frame, x, y, w as u16, Line::from(vec![Span::styled("memory", Style::new().bold()), Span::styled(format!("  {} fact{}{}", facts.len(), if facts.len() == 1 { "" } else { "s" }, if here.is_empty() { String::new() } else { format!(" · {} from here", here.len()) }), dim())]));
        y += 2;
        for f in here.iter().take(2) {
            put(frame, x, y, w as u16, Line::from(vec![Span::styled(format!("{} ", f.n), dim()), Span::raw(cut(&f.fact, w.saturating_sub(3)))]));
            y += 1;
        }
        let more = facts.len() - here.len().min(2);
        let lead = if more > 0 { format!("+ {more} more  ") } else { String::new() };
        put(frame, x, y, w as u16, Line::from(vec![Span::styled(lead, dim()), Span::styled("/memory", Style::new().fg(accent())), Span::styled(" shows all", dim())]));
    }
    if !thread.is_empty() {
        put(frame, x, bottom.saturating_sub(2), w as u16, Line::from(vec![Span::styled(app.keys.shown("ctrl-f"), Style::new().bold()), Span::styled(" forks this thread to a sub", dim())]));
    }
    if !subs.is_empty() {
        put(frame, x, bottom.saturating_sub(1), w as u16, Line::styled(format!("Click to open  {}", app.keys.shown("ctrl-left / ctrl-right")), dim()));
    }
    put(frame, x, bottom, w as u16, Line::styled(app.keys.hint("ctrl-s", "hides this"), dim()));
}

fn agent_place(r: &crate::DashRow, place: &str, cells: usize) -> String {
    if r.actor() == r.agent { return middle(place, cells); }
    let room = cells.saturating_sub(shown(r.actor()) + 3);
    if room < 2 { middle(r.actor(), cells) } else { format!("{} · {}", r.actor(), middle(place, room)) }
}

/// The dashboard: what waits on you said first, then a line for each worktree's agent (what needs you
/// first); the line in hand opens to what its agent says, does or asks, and what can be done with it.
fn dashboard(app: &App, frame: &mut Frame) {
    let full = frame.area();
    let card = app.dash_card || app.overlay != Overlay::None;
    let menu = if card { app.menu() } else { vec![] };
    let (x, w) = column(app, full.width);
    if card {
        title(app, frame, x, w, 1);
    } else {
        put(frame, x, 0, w, Line::from("Inbox").bold());
        let back = format!("Back {}", app.keys.shown("ctrl-l"));
        let buttons = [("Refresh", Hit::RefreshInbox), (back.trim(), Hit::Control('l'))];
        let width = Line::from(back.as_str()).width() as u16 + 9;
        if w >= width + 6 { actions(app, frame, x + w - width, 0, width, &buttons); }
    }
    let rows = app.dash_rows();
    let count = |s: &str| rows.iter().filter(|r| r.state == s).count();
    let checking = app.inbox_checking || app.checking_machines || rows.iter().any(|r| r.machine == "local" && !r.pane.is_empty() && !app.details.contains_key(&r.key));
    let mut issues = Vec::new();
    if let Some(m) = &app.world {
        for host in &m.standing.machines {
            if host.answers.is_none() { issues.push(format!("{} not checked · {}", host.name, host.detail)); }
            else if host.answers == Some(false) { issues.push(format!("{} offline", host.name)); }
            else if !host.detail.is_empty() { issues.push(format!("{} · {}", host.name, host.detail)); }
            else if !checking && host.worktrees.iter().flat_map(|w| &w.windows).any(|win| win.pane.is_empty()) {
                issues.push(format!("Update Mallee on {} to see questions", host.name));
            }
        }
    }
    if !card && !issues.is_empty() {
        put(frame, x, 1, w, Line::styled(cut(&issues.join("  ·  "), w as usize), Style::new().fg(Color::Yellow)));
    }
    let head = match count("asks") {
        0 if checking => "Checking for questions…".to_string(),
        0 if !issues.is_empty() => "No questions on reachable agents.".to_string(),
        0 => "Nothing waits on you.".to_string(),
        1 => "One thing waits on you.".to_string(),
        n => format!("{n} things wait on you."),
    };
    let scope = "Opened projects";
    put(frame, x, 3, w, Line::from(vec![Span::from(head).bold(), Span::styled(format!("   {scope}  ·  {} at work  ·  {} finished", count("working"), count("done")), dim())]));
    let n = if card { composer_rows(app, w, full.height) } else { 0 };
    let (gap, margin) = if card { footer_spacing(full.height) } else { (0, 0) };
    let py = full.height.saturating_sub(2 + n + gap + margin);
    let bottom = py.saturating_sub(2);
    let held = Style::new().bg(Color::Indexed(236));
    // the line in hand stays in sight
    app.inbox_choices.set(0);
    let preview = app.inbox_pick.as_ref().and_then(|(key, expected, n)| {
        let row = rows.get(app.dash_pick)?;
        let a = app.details.get(&row.key)?.asks.as_ref()?;
        (&row.key == key && crate::asks::same(a, expected)).then_some(*n)
    });
    let inline = rows.get(app.dash_pick).filter(|r| !card && r.state == "asks" && !app.sending_choice.contains(&r.key)).and_then(|r| app.details.get(&r.key)?.asks.as_ref())
        .filter(|a| a.tabs.is_empty() && a.ticked.is_empty() && (1..=9).contains(&a.options.len()))
        .map(|a| {
            let q = crate::Question { pick: preview.map(|n| n as usize - 1), ..Default::default() };
            let mut lines = question_body(&q, a, None, w.saturating_sub(6), crate::tui::Notes::All, full.height as usize);
            if let Some(n) = preview {
                let to = rows.get(app.dash_pick).filter(|r| r.machine != "local").map(|r| format!(" · on {}", r.machine)).unwrap_or_default();
                let label = app.keys.questions.hint(&app.keys, ratatui::crossterm::event::KeyCode::Enter, &format!("Confirm choice {n}{to}"));
                lines.push((Line::styled(label, Style::new().fg(accent()).bold()), Some(Hit::InboxConfirm)));
            }
            lines
        })
        .filter(|body| body.len() + 10 + usize::from(app.layout.questions.preview() && preview.is_none()) <= bottom as usize);
    let fit = (bottom.saturating_sub(5) as usize).saturating_sub(inline.as_ref().map_or(6, |body| body.len() + 4)).max(1);
    // the agents in one column, their times right-aligned in another, whatever each says
    let aw = rows.iter().map(|r| r.agent.chars().count()).max().unwrap_or(0);
    let name_width = rows.iter().map(|r| {
        let sub = if r.actor() != r.agent { shown(r.actor()) + 3 } else { 0 };
        sub + shown(&r.name) + if r.here { 7 } else { 0 }
    }).max().unwrap_or(8) + 2;
    let tw = rows.iter().map(|r| if r.since.is_empty() { 0 } else { ago(&r.since).chars().count() }).max().unwrap_or(0).max(4);
    let mut y = 5u16;
    for (i, r) in rows.iter().enumerate().skip((app.dash_pick + 1).saturating_sub(fit)) {
        let on = i == app.dash_pick && !card;
        let d = app.details.get(&r.key).filter(|_| r.up);
        let (mark, c) = match r.state {
            "asks" => ("?".to_string(), Color::Yellow),
            "working" => (spin().to_string(), Color::Blue),
            "done" => ("✓".to_string(), Color::Green),
            _ => ("·".to_string(), Color::DarkGray),
        };
        let mut right = logo(&r.agent);
        right.push(Span::styled(format!("{:<aw$}  ", r.agent), Style::new().fg(color(&r.agent))));
        if r.machine != "local" {
            right.push(Span::styled(format!("on {}  ", r.machine), if r.up { dim() } else { Style::new().fg(Color::Red) }));
        }
        if !r.since.is_empty() { right.push(Span::styled(format!("{:>tw$}", ago(&r.since)), dim())); }
        let rw: usize = right.iter().map(|s| s.width()).sum();
        let about = d.map(|d| d.about.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| if r.agent.is_empty() { "no agent here".into() } else { r.line.clone() });
        let nw = name_width.min((w as usize).saturating_sub(rw + 4));
        let place = if r.here { format!("{} (here)", r.name) } else { r.name.clone() };
        let name = agent_place(r, &place, nw);
        let line = Line::from(vec![
            Span::styled(format!("{mark}  "), Style::new().fg(c)),
            Span::styled(format!("{name}{}", " ".repeat(nw.saturating_sub(Span::raw(&name).width()))), if on { Style::new().bold() } else { Style::new() }),
            Span::styled(cut(&about, (w as usize).saturating_sub(nw + rw + 6)), dim()),
        ]);
        // what the line in hand opens to
        let mut body: Vec<Line<'static>> = Vec::new();
        if on {
            let inner = (w as usize).saturating_sub(6);
            body.push(Line::default());
            match d.filter(|_| r.state == "asks").and_then(|d| d.asks.as_ref()) {
                Some(_) if app.sending_choice.contains(&r.key) => body.push(Line::styled("Sending answer…", grey())),
                Some(a) => {
                    if let Some(lines) = &inline {
                        app.inbox_choices.set(a.options.len());
                        for (line, action) in lines {
                            if let Some(target) = match action {
                                Some(Hit::Answer(n)) => Some(Hit::InboxAnswer(*n)),
                                Some(Hit::InboxConfirm) => Some(Hit::InboxConfirm),
                                _ => None,
                            } {
                                hit(app, x + 3, y + 1 + body.len() as u16, inner as u16, 1, target);
                            }
                            body.push(line.clone());
                        }
                    } else {
                        body.push(Line::from(cut(a.text.lines().next().unwrap_or_default(), inner)).bold());
                        body.push(Line::styled(app.keys.hint("enter", "Open conversation to review and answer"), Style::new().fg(Color::Yellow)));
                        hit(app, x + 3, y + 3, inner as u16, 1, Hit::Inbox(i));
                    }
                }
                None if d.is_some_and(|d| d.sign_in) => body.push(Line::styled(format!("Sign in to {} · {}", r.agent, app.keys.hint("enter", "open")), Style::new().fg(Color::Yellow))),
                None => {
                    if let Some(said) = d.map(|d| d.said.clone()).filter(|s| !s.is_empty()) {
                        body.push(Line::from(cut(&said, inner)));
                    }
                    if let Some(doing) = d.map(|d| d.doing.clone()).filter(|s| !s.is_empty()) {
                        body.push(Line::styled(format!("{} {}", spin(), cut(&doing, inner.saturating_sub(2))), Style::new().fg(Color::Blue)));
                    }
                    if !r.up {
                        body.push(Line::styled(format!("{} does not answer: its agent may still run there", r.machine), Style::new().fg(Color::Red)));
                    }
                }
            }
            if let Some((_, words)) = app.queued.iter().find(|(t, _)| *t == r.target) {
                body.push(Line::styled(cut(&format!("next: {words}"), inner), dim()));
            }
            if !app.layout.questions.preview() && app.auto.contains(&r.target) {
                body.push(Line::styled("answered yes without you  (/auto stops it)", dim()));
            }
            // something said: set apart by a line over and under; nothing: the foot alone, right under the row
            if body.len() > 1 {
                body.push(Line::default());
            } else {
                body.clear();
            }
            let key = |k: &str| Span::from(format!("{} ", app.keys.shown(k))).bold();
            let word = |t: &str| Span::styled(t.to_string(), dim());
            let mut foot = vec![Span::styled(r.branch.clone(), dim())];
            if r.added + r.deleted > 0 {
                foot.push(Span::styled(format!("   +{}", r.added), Style::new().fg(Color::Green)));
                foot.push(Span::styled(format!(" −{}", r.deleted), Style::new().fg(Color::Red)));
            }
            if r.dirty {
                foot.push(Span::styled("   uncommitted", Style::new().fg(Color::Yellow)));
            }
            let mut verbs = vec![key("enter"), word(if r.here { "its conversation" } else { "open" })];
            if !r.here && !r.foreign {
                for (binding, label) in [("d", "diff"), ("t", "tell next"), ("x", "remove")] {
                    if !app.keys.shown(binding).is_empty() { verbs.extend([word("    "), key(binding), word(label)]); }
                }
            }
            let used: usize = foot.iter().map(|s| s.width()).sum::<usize>() + verbs.iter().map(|s| s.width()).sum::<usize>();
            // too narrow for both on a line: its branch over what can be done
            if used + 2 > inner {
                body.push(Line::from(foot));
                body.push(Line::from(verbs));
            } else {
                foot.push(Span::from(" ".repeat(inner - used)));
                foot.extend(verbs);
                body.push(Line::from(foot));
            }
        }
        if on { body.truncate(bottom.saturating_sub(y + 1) as usize); }
        let h = 1 + body.len() as u16;
        if y + h > bottom {
            break;
        }
        let at = |y: u16| Rect { x: x.saturating_sub(2), y, width: w + 4, height: 1 };
        let lead = |l: Line<'static>, pad: usize| -> Line<'static> {
            let mut s = vec![Span::from(" ".repeat(pad))];
            s.extend(l.spans);
            Line::from(s)
        };
        frame.render_widget(Paragraph::new(lead(line, 2)).style(if on { held } else { Style::new() }), at(y));
        hit(app, x, y, w, 1, Hit::Inbox(i));
        put_right(frame, x, y, w, Line::from(right).style(if on { held } else { Style::new() }));
        for (k, l) in body.into_iter().enumerate() {
            frame.render_widget(Paragraph::new(lead(l, 5)).style(held), at(y + 1 + k as u16));
        }
        y += h + if on && h > 2 { 1 } else { 0 };
    }
    let quiet = app.dash_every().len().saturating_sub(rows.len());
    if quiet > 0 && y + 1 < bottom {
        put(frame, x, y + 1, w, Line::styled(format!("{quiet} more worktree{} with no agent  ·  a shows them", if quiet == 1 { "" } else { "s" }), dim()));
    }
    if rows.is_empty() {
        let none = "no worktree of this repository has an agent yet: mallee sub start <agent> --worktree <branch> makes one";
        put(frame, x, 5, w, Line::styled(none, dim()));
    }
    if !card {
        let hint = match app.inbox_choices.get() {
            0 => String::new(),
            count if app.layout.questions.preview() => format!("1–{count} preview · "),
            1 => "1 answer · ".into(),
            count => format!("1–{count} answer · "),
        };
        let actions = [("enter", "open"), ("i", "main agent"), ("r", "refresh"), ("a", "all"), ("esc", "back")]
            .into_iter().filter(|(k, _)| preview.is_none() || *k != "enter")
            .map(|(k, label)| app.keys.hint(k, label)).collect::<Vec<_>>().join(" · ");
        put(frame, x, py, w, Line::styled(format!("{} select · {hint}{actions}", app.keys.shown("up / down")), dim()));
        return put(frame, x, full.height - 1, w, Line::styled(app.session.note.clone(), dim()));
    }
    let top = composer(app, frame, x, py, w, n);
    overlays(app, frame, x, top, w, &menu);
    status(app, frame, x, full.height - 1 - margin, w, &menu);
}

pub fn draw(app: &mut App, frame: &mut Frame) {
    app.logo_visible.set(false);
    app.hits.borrow_mut().clear();
    app.rows.borrow_mut().clear();
    if app.overlay == Overlay::Stack { return stack_page(app, frame); }
    if app.overlay == Overlay::NewWorktree { return new_wt_card(app, frame); }
    if let Some(says) = opening(app) {
        return loading_screen(frame, &says);
    }
    let Some(r) = &app.review else { return screen(app, frame) };
    // mallee (the thread and its card) at the left, drawn at its own width and put there; the review at the
    // right, sliding in from the screen's edge as it opens and out as it closes
    let full = frame.area();
    if full.width < SPLIT_MIN {
        r.x.set(0);
        if app.on_agent { return screen(app, frame); }
        return crate::review::draw(r, frame, full, true);
    }
    let side = split_side(app, full.width);
    let rw = full.width - side;
    let shown = (rw as f32 * slide(app)).round() as u16;
    let rx = full.width - shown;
    r.x.set(rx);
    let mut off = ratatui::Terminal::new(ratatui::backend::TestBackend::new(side, full.height)).expect("a buffer to draw on");
    let _ = off.draw(|f| screen(app, f));
    let cursor = off.get_cursor_position().ok();
    let mallee = off.backend().buffer().clone();
    let Some(r) = &app.review else { return };
    let mut off = ratatui::Terminal::new(ratatui::backend::TestBackend::new(rw, full.height)).expect("a buffer to draw on");
    let _ = off.draw(|f| crate::review::draw(r, f, f.area(), !app.on_agent));
    let review = off.backend().buffer().clone();
    // the rules: mallee's beside the review (a column either side of it, easier to take), the review's files
    if shown == rw {
        hit(app, rx.saturating_sub(1), 0, 2, full.height, Hit::Edge(crate::Edge::Review));
        if r.rule.get() > 0 { hit(app, rx + r.rule.get(), 0, 1, full.height, Hit::Edge(crate::Edge::Files)); }
    }
    let buf = frame.buffer_mut();
    for y in 0..full.height {
        for x in 0..side {
            if let (Some(to), Some(from)) = (buf.cell_mut((x, y)), mallee.cell((x, y))) {
                *to = from.clone();
            }
        }
        for x in 0..shown {
            if let (Some(to), Some(from)) = (buf.cell_mut((rx + x, y)), review.cell((x, y))) {
                *to = from.clone();
            }
        }
        // a rule at the review's edge
        if shown > 0
            && let Some(c) = buf.cell_mut((rx, y))
        {
            c.set_symbol("│").set_style(dim());
        }
    }
    if app.on_agent && let Some(p) = cursor {
        frame.set_cursor_position(p);
    }
}

fn screen(app: &mut App, frame: &mut Frame) {
    if app.left_at.is_some() && !left_open(app, frame.area().width) {
        return left_sidebar(app, frame);
    }
    screen_of(app, frame);
    let area = frame.area();
    if bar(app, area.height) == Bar::Bottom {
        let (x, w) = workspace(app, area.width);
        toolbar_row(app, frame, x, area.height - 1, w);
    }
    if let Some(menu) = &app.more { tools_menu(app, frame, menu); }
    if left_open(app, frame.area().width) {
        left_sidebar(app, frame);
    }
}

fn screen_of(app: &mut App, frame: &mut Frame) {
    if app.overlay == Overlay::Places {
        places_menu(app, frame);
        if side_open(app, frame.area().width) { sidebar(app, frame); }
        return;
    }
    if app.dash {
        return dashboard(app, frame);
    }
    let mut full = frame.area();
    let position = bar(app, full.height);
    if position == Bar::Bottom { full.height -= 2; }
    let menu = app.menu();
    let quiet = app.overlay == Overlay::None && menu.is_empty();
    let (gap, margin) = footer_spacing(full.height);
    let footer = full.height.saturating_sub(1 + margin);
    let (x, w) = column(app, full.width);
    if app.koala_welcome() {
        koala_home(app, frame, x, w, footer, gap, &menu);
        if side_open(app, full.width) { sidebar(app, frame); }
        return;
    }
    let (px, pw) = workspace(app, full.width);
    let side = side_open(app, full.width);
    let toolbar_y = u16::from(position == Bar::Top);
    if full.height >= 8 { title(app, frame, px, pw, toolbar_y); }
    // the recap, opened under the mallee's line
    let opened = recap_panel(app, w);
    for (i, l) in opened.iter().enumerate() {
        frame.render_widget(Paragraph::new(l.clone()), Rect { x: x.saturating_sub(2), y: toolbar_y + 1 + i as u16, width: w + 4, height: 1 });
    }
    let mut below = toolbar_y + u16::from(full.height >= 8) + if opened.is_empty() { u16::from(full.height >= 16) } else { opened.len() as u16 + 1 };
    // the sidebar closed (or no room for it), a sub that asks says so over the card, so it is not missed
    let asking_sub = (!side).then(|| app.session.tabs.iter().enumerate().skip(1).find(|(_, t)| t.state == "asks" && t.pane != app.session.pane())).flatten();
    let notice = u16::from(asking_sub.is_some());
    let editing = draft_visible(app) && asking(app).is_none();
    let inline = editing && app.canvas_on();
    let modes = app.overlay == Overlay::Modes;
    let chips = composer_chips(app);
    let bottom = footer.saturating_sub(gap);
    let field = editing.then(|| draft(app, w));
    let rows = field.as_ref().map_or(0, |d| d.lines.len().max(1));
    let turn = if app.short_window || app.layout.thread().compact { 3 } else if inline { TURN_ROWS } else { TURN_ROWS - 2 };
    if modes && opened.is_empty() && bottom.saturating_sub(below + notice) < turn + 6 { below = below.min(toolbar_y + 1); }
    let room = bottom.saturating_sub(below + notice + chips);
    // A short window trades picker descriptions for a row of choices, never the latest reply.
    let panel = crate::live::modes(&app.session.agent).len() as u16 + 3;
    let options = if !modes { 0 } else if room as usize >= panel as usize + rows + turn as usize + 3 { panel } else { 1 };
    let limit = if modes { room.saturating_sub(turn + options + 1).max(2) } else { room.max(1) };
    let limit = if inline { limit } else { limit.saturating_sub(1).clamp(2, COMPOSER_ROWS) } as usize;
    let skip = field.as_ref().map_or(0, |d| (d.cursor.0 + 1).saturating_sub(limit));
    let n = if editing { (rows - skip).min(limit) as u16 } else { composer_rows(app, w, full.height) };
    let py = bottom.saturating_sub(n + u16::from(!editing));
    let top = py.saturating_sub(if editing { gap + chips } else { 1 + chips });
    let mut end = if inline { bottom } else { top };
    let mut picker = end.saturating_sub(options + u16::from(options > 1));
    let suggestions = inline && (!menu.is_empty() || matches!(app.overlay, Overlay::Split(_)));
    if modes {
        end = picker;
    } else if suggestions {
        end = overlays(app, frame, px, bottom + 1, pw, &menu).unwrap_or(bottom);
    }
    let spaced = options > 1 || (suggestions && gap > 0) || (!inline && !modes && gap > 0);
    if spaced || app.scroll > 0 && (end >= footer || modes || suggestions || notice > 0 || !inline) {
        end = end.saturating_sub(1);
    }
    let mut body = Rect::new(x, below, w, end.saturating_sub(below + notice));
    if let Some((i, t)) = asking_sub {
        let y = body.y + body.height;
        let mut spans = vec![Span::styled("? ", Style::new().fg(Color::Yellow).bold()), Span::styled(t.name.clone(), Style::new().bold()), Span::styled(" asks: ", dim())];
        let hint = if side_fits(app, full.width) { format!("   click to answer · {}", app.keys.hint("ctrl-s", "open")) } else { "   click to answer".into() };
        let available = (w as usize).saturating_sub(spans.iter().map(Span::width).sum::<usize>());
        let hint = if available >= shown(&hint) + 20 { hint } else { String::new() };
        let room = available.saturating_sub(shown(&hint));
        spans.push(Span::styled(cut(&t.said.replace('\n', " "), room), Style::new().fg(Color::Yellow)));
        spans.push(Span::styled(hint, dim()));
        hit(app, x, y, w, 1, Hit::Tab(i));
        put(frame, x, y, w, Line::from(spans));
    }

    let mut input = Rect::new(x, py, w, n);
    let mut first = skip;
    let mut queue = Rect::new(x, top, w, chips);
    let mut first_chip = 0;
    let welcome = app.welcome();
    if welcome {
        app.recent.borrow_mut().clear();
        if quiet && body.height >= n + chips + 4 {
            let y = conversation_start(app, frame, body);
            if inline { body = Rect::new(x, y, w, body.bottom() - y); }
            if app.input.text.is_empty() {
                let at = if inline { y + chips + n + 2 } else { y };
                let used = needs_you(app, frame, x, at, w, body.bottom());
                if !left_open(app, full.width) { recent(app, frame, x, at + used, w, body.bottom()); }
            }
        }
    }
    // The page ends with the draft. Scrolling first clips its last rows, then reaches history.
    let separation = usize::from(!welcome && !app.shown.is_empty() && full.height >= 10);
    let tail = if inline { separation + chips as usize + if modes { n as usize } else { rows } } else { 0 };
    let after = field.as_ref().map_or(0, |d| if modes { 0 } else { rows.saturating_sub(d.cursor.0 + 1) });
    let rows = app.fit_page(body.height, tail, after);
    let visible = tail.saturating_sub(app.scroll);
    if inline {
        // A note starts at the top and only follows the bottom once it fills the viewport.
        body.height = rows;
        let lines = visible.saturating_sub(separation + chips as usize);
        input.height = lines.min(rows as usize) as u16;
        input.y = body.bottom() - input.height;
        first = lines - input.height as usize + if modes { skip } else { 0 };
        let queued = visible.saturating_sub(separation).min(chips as usize) as u16;
        queue.height = queued.min(input.y - body.y);
        queue.y = input.y - queue.height;
        first_chip = queued - queue.height;
        if modes && app.scroll == 0 { picker = body.bottom() + u16::from(options > 1); }
    }
    if !welcome {
        let mut transcript = body;
        transcript.height -= visible.min(transcript.height as usize) as u16;
        draw_lines(app, frame, transcript, &app.shown, app.scroll.saturating_sub(tail));
    }
    if let Some(field) = field {
        draw_chips(app, frame, queue, first_chip);
        field.draw(app, frame, input, first, gap, quiet);
    } else {
        composer(app, frame, px, py, pw, n);
    }
    if app.scroll > 0 {
        let more = Line::styled(format!("↓ {} lines below · pgdn", app.scroll), HOME_META);
        let mw = w.min(more.width() as u16);
        hit(app, x + w - mw, body.bottom(), mw, 1, Hit::Latest);
        put_right(frame, x, body.bottom(), w, more);
    }
    if modes {
        if options == 1 {
            modes_row(app, frame, Rect::new(x, picker, w, 1));
        } else {
            modes_menu(app, frame, x, picker + options - 2, w);
            card(frame, x, picker, w, options);
        }
    } else if !suggestions {
        let edge = if editing && !menu.is_empty() { top.saturating_sub(1) } else { top };
        overlays(app, frame, px, edge, pw, &menu);
    }
    let (cx, cw) = if editing { (x, w) } else { (px, pw) };
    status(app, frame, cx, footer, cw, &menu);
    // last: the card wipes its rows whole
    if side {
        sidebar(app, frame);
    }
}

/// The composer: a card holding the chips (what waits for the turn) and the
/// line you type on, `n` rows of it from py; its top edge's row.
fn composer_chips(app: &App) -> u16 {
    if app.overlay == Overlay::None { app.session.queue.len().min(2) as u16 } else { 0 }
}

fn draw_chips(app: &App, frame: &mut Frame, area: Rect, first: u16) {
    if area.is_empty() { return; }
    for (y, (i, chip)) in (area.y..area.bottom()).zip(chips(app).into_iter().enumerate().skip(first as usize)) {
        hit(app, area.x, y, (chip.width() as u16).min(area.width), 1, Hit::Chip(i));
        put(frame, area.x, y, area.width, chip);
    }
}

fn composer(app: &App, frame: &mut Frame, x: u16, py: u16, w: u16, n: u16) -> u16 {
    let top = py.saturating_sub(1 + composer_chips(app));
    let height = py + n + 1 - top;
    wipe(frame, top, py + n + 1);
    match asking(app) {
        // a question takes the card: its edge amber, who asks in it
        Some(_) => {
            edged(frame, x, top, w, height, Style::new().fg(Color::Yellow));
            put(frame, x, top, w, Line::styled(format!(" {} asks ", app.agent_name()), Style::new().fg(Color::Yellow).bold()));
        }
        // beside a review, the card's edge says who has the keys: lit on the agent, faint on the review
        None if app.review.is_some() => {
            let edge = if app.on_agent { Style::new().fg(accent()) } else { Style::new().fg(Color::Indexed(237)) };
            edged(frame, x, top, w, height, edge)
        }
        // the canvas has no edges: the prompt alone
        None if app.layout.mode == crate::tui::Mode::Canvas => {}
        None => card(frame, x, top, w, height),
    }
    draw_chips(app, frame, Rect::new(x, top + 1, w, composer_chips(app)), 0);
    // a column of room inside the card on each side, so the icon and Send don't touch its edges
    prompt(app, frame, x + 1, py, w.saturating_sub(2), n);
    top
}

/// The stock home buttons already have dedicated destinations. Keep More and any customized toolbar.
fn compact_toolbar(app: &App) -> bool {
    use Button::*;
    app.layout.toolbar == Bar::Top && matches!(app.layout.home_buttons.as_slice(), [Worktrees, New, Review, Servers] | [Worktrees, New, Review, Servers, Popups])
}

fn home_footer(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16) {
    let mut end = x + w;
    let mut start = x;
    let control = |name: &str, binding: &str| {
        let mut line = Line::styled(name.to_string(), HOME_META);
        if !binding.is_empty() {
            let key = app.keys.shortcut(binding);
            if !key.is_empty() { line.push_span(Span::styled(format!("  {key}"), home_key())); }
        }
        line
    };
    let mut left = |frame: &mut Frame, line: Line, action, reserve| {
        let n = line.width() as u16;
        if start + n + reserve <= end {
            put(frame, start, y, n, line);
            hit(app, start, y, n, 1, action);
            start += n + 3;
        }
    };
    // Keep room for Review and Canvas before repeating the agent kind beside its mark.
    let (picker, mode_w) = controls(app, w.saturating_sub(18));
    let model = Line::from(picker);
    let model_w = model.width() as u16;
    let wide = w >= model_w + 48;
    left(frame, control("Review", if wide { "ctrl-r" } else { "" }), Hit::Control('r'), 12);
    if wide { left(frame, control("Shortcuts", "f1"), Hit::Leader('?'), model_w + 14); }
    if compact_toolbar(app) {
        if app.layout.home_buttons.contains(&Button::Popups) {
            left(frame, control("Popups ▾", ""), Hit::Popups, model_w + 12);
        }
        left(frame, control("More ▾", ""), Hit::More, model_w + 3);
        if !app.canvas_on() && !app.input.text.trim().is_empty() { left(frame, control("Send", "enter"), Hit::Send, model_w + 3); }
    }
    let mut right = |frame: &mut Frame, line: Line, action| {
        let n = (line.width() as u16).min(end.saturating_sub(start));
        end -= n;
        put(frame, end, y, n, line);
        hit(app, end, y, n, 1, action);
        end = end.saturating_sub(3);
    };
    if w >= model_w + 65 && app.input.text.is_empty() {
        let key = app.keys.shortcut("tab");
        if !key.is_empty() { right(frame, Line::styled(key, home_key()), Hit::Picker); }
    }
    right(frame, model, Hit::Picker);
    if mode_w > 0 && mode_w <= w { hit(app, end + 3, y, mode_w - 3, 1, Hit::Mode); }
    let mode = if app.canvas_on() { "Canvas" } else { "Chat" };
    let line = control(mode, if wide { "ctrl-n" } else { "" });
    if line.width() <= end.saturating_sub(start) as usize {
        put_right(frame, start, y, end - start, line.clone());
        hit(app, end - line.width() as u16, y, line.width() as u16, 1, Hit::Control('n'));
    }
}

/// Keep the part of a long checkout or branch that distinguishes it from its siblings.
pub(super) fn middle(text: &str, cells: usize) -> String {
    let span = Span::raw(text);
    if span.width() <= cells { return text.into(); }
    if cells < 2 { return cut(text, cells); }
    let mut out = cell_prefix(&span, (cells - 1) / 3);
    out.push('…');
    let mut left = cells - Span::raw(&out).width();
    let parts: Vec<_> = span.styled_graphemes(Style::default()).collect();
    let mut start = parts.len();
    for g in parts.iter().rev() {
        let n = Span::raw(g.symbol).width();
        if n > left { break; }
        left -= n;
        start -= 1;
    }
    for g in &parts[start..] { out.push_str(g.symbol); }
    out
}

fn machine_status(machines: &[crate::places::Machine], checking: bool) -> Option<String> {
    if checking { return Some("Remote machines · Checking…".into()); }
    let total = machines.len();
    if total == 0 { return None; }
    let checked = machines.iter().filter(|m| m.answers.is_some()).count();
    let responding = machines.iter().filter(|m| m.answers == Some(true)).count();
    Some(if checked == 0 {
        format!("{total} remote machine{} · Not checked", if total == 1 { "" } else { "s" })
    } else if checked < total {
        format!("Remotes · {responding} of {checked} responding · {} not checked", total - checked)
    } else {
        format!("Remote machines · {responding} of {checked} responding")
    })
}

pub(super) fn home_path(root: &std::path::Path) -> String {
    match std::env::var_os("HOME").and_then(|h| root.strip_prefix(h).ok()) {
        Some(p) if p.as_os_str().is_empty() => "~".into(),
        Some(p) => format!("~/{}", p.display()),
        None => root.display().to_string(),
    }
}

fn home_context(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16) -> u16 {
    let root = app.checkout();
    let mut path = home_path(root);
    let world = app.world.as_ref();
    let branch = world.and_then(|m| m.here(&root.to_string_lossy())).map_or("", |wt| wt.branch.as_str());
    let hosts = world.map_or(&[][..], |m| m.standing.machines.as_slice());
    let status = machine_status(hosts, app.checking_machines);
    let tree_key = app.keys.shortcut("ctrl-z w");
    let machine_key = app.keys.shortcut("ctrl-w");
    let space = w as usize;
    let tree = Span::raw(&path).width() + if branch.is_empty() { 0 } else { 4 + Span::raw(branch).width() } + 2;
    let right = status.as_ref().map_or(0, |s| Span::raw(s).width() + Span::raw(&machine_key).width() + 4);
    let stacked = right > 0 && tree + right + 5 > space;
    let width = if stacked || right == 0 { space } else { space - right - 5 };
    let show_key = !tree_key.is_empty() && tree + tree_key.len() + 2 <= width;
    // Prefer a whole checkout name and branch over the parent directories.
    if tree > width && let Some((parent, name)) = path.rsplit_once('/') && parent.contains('/') {
        path = format!("{}/…/{name}", if path.starts_with("~/") { "~" } else { "" });
    }
    let room = width.saturating_sub(6);
    let bw = Span::raw(branch).width().min((room / 2).max(room.saturating_sub(Span::raw(&path).width())));
    let pw = if bw == 0 { width.saturating_sub(2) } else { room - bw };
    let mut left = vec![Span::styled(middle(&path, pw), HOME_TEXT.bold())];
    if bw > 0 { left.push(Span::styled(format!("  ⑂ {}", middle(branch, bw)), HOME_META)); }
    left.push(Span::styled(" ▾", HOME_META));
    if show_key { left.push(Span::styled(format!("  {tree_key}"), home_key())); }
    let line = Line::from(left);
    hit(app, x, y, line.width().min(width) as u16, 1, Hit::Leader('w'));
    put(frame, x, y, width as u16, line);
    let row = y + u16::from(stacked);
    if let Some(mut status) = status {
        if Span::raw(&status).width() + 2 > space {
            status = status.replace("remote machines", "remotes").replace("Remote machines", "Remotes").replace("responding", "replied");
        }
        let mut line = Line::styled(format!("{} ▾", cut(&status, space.saturating_sub(2))), HOME_META);
        if !machine_key.is_empty() && line.width() + machine_key.len() + 2 <= space {
            line.push_span(Span::styled(format!("  {machine_key}"), home_key()));
        }
        let n = w.min(line.width() as u16);
        let at = if stacked { x } else { x + w - n };
        put(frame, at, row, n, line);
        hit(app, at, row, n, 1, Hit::Machines);
    }
    row + 1
}

/// Pre-rendered from design/mallee-mark.mjs. Loading once keeps projection and particle
/// work out of the input loop. Index zero leaves the terminal background untouched.
#[derive(serde::Deserialize)]
struct Logo {
    interval: u64,
    palette: Vec<(char, u32)>,
    sizes: Vec<LogoSize>,
}

#[derive(serde::Deserialize)]
struct LogoSize {
    width: u16,
    height: u16,
    frames: Vec<Vec<u16>>,
}

static LOGO: std::sync::LazyLock<Logo> = std::sync::LazyLock::new(|| {
    let bytes = include_bytes!("icons/mallee.json.gz");
    serde_json::from_reader(flate2::read::GzDecoder::new(&bytes[..])).expect("bundled Mallee logo")
});

impl Logo {
    fn fitting(&self, width: u16, height: u16) -> Option<&LogoSize> {
        self.sizes.iter().find(|s| s.width <= width && s.height <= height)
    }

    fn draw(&self, size: &LogoSize, frame: &mut Frame, x: u16, y: u16, elapsed: Duration) {
        let tick = elapsed.as_millis() as u64 / self.interval;
        let cells = &size.frames[(tick % size.frames.len() as u64) as usize];
        let buf = frame.buffer_mut();
        for (row, line) in cells.chunks_exact(size.width as usize).enumerate() {
            for (col, &id) in line.iter().enumerate() {
                if id == 0 { continue; }
                let (ch, rgb) = self.palette[id as usize];
                buf[(x + col as u16, y + row as u16)].set_char(ch).set_fg(Color::from_u32(rgb));
            }
        }
    }
}

#[test]
fn logo_loops_inside_its_slot_and_gives_way_to_home_actions() {
    use ratatui::{Terminal, backend::TestBackend};
    assert!(LOGO.fitting(31, 40).is_none() && LOGO.fitting(80, 9).is_none());
    for size in &LOGO.sizes {
        let (w, h) = (size.width, size.height);
        assert_eq!(LOGO.fitting(w, h).unwrap().width, w);
        assert_eq!(size.frames.len() as u64 * LOGO.interval, 10_200);
        for pixels in &size.frames {
            assert_eq!(pixels.len(), usize::from(w) * usize::from(h));
            assert!(pixels.iter().all(|&i| usize::from(i) < LOGO.palette.len()));
            assert!(pixels.iter().any(|&i| i != 0));
        }
        let mut terminal = Terminal::new(TestBackend::new(w + 2, h + 2)).unwrap();
        let mut render = |ms| {
            terminal.draw(|f| LOGO.draw(size, f, 1, 1, Duration::from_millis(ms))).unwrap();
            let buf = terminal.backend().buffer();
            assert!((0..w + 2).all(|x| buf[(x, h + 1)].symbol() == " "));
            buf.clone()
        };
        let grove = render(0);
        assert_ne!(grove, render(4900));
        assert_ne!(grove, render(6200));
        assert_eq!(grove, render(10_200));
    }
}

/// The artwork and spacing give way before a launch action does.
fn welcome(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, room: u16) {
    use crate::HomeAction::*;
    let rows = app.dash_rows();
    let count = |state| rows.iter().filter(|r| r.needs_you() && r.state == state).count();
    let (asks, done) = (count("asks"), count("done"));
    let mut actions = vec![];
    let attention;
    if asks + done > 0 {
        let mut counts = Vec::new();
        if asks > 0 { counts.push(format!("{asks} question{}", if asks == 1 { "" } else { "s" })); }
        if done > 0 { counts.push(format!("{done} done")); }
        attention = format!("Needs you · {}", counts.join(" · "));
        actions.push((Inbox, attention.as_str(), "ctrl-l"));
    }
    actions.extend([
        (Resume, "Resume conversation", "ctrl-z l"),
        (NewWorktree, "New worktree", "ctrl-z n"),
        (Projects, "Switch project", "ctrl-z p"),
        (Commands, "Find commands", if app.input.text.is_empty() { "ctrl-k" } else { "prefix :" }),
    ]);
    let bottom = y + room;
    let n = actions.len() as u16;
    let step = if room >= n * 2 + 5 { 2 } else { 1 };
    let heading = if room >= n * step + 4 && w >= 44 { 3 } else if room >= n + 2 { 2 } else { 0 };
    let height = heading + 1 + (n - 1) * step;
    // The mark sits above the actions, only where it fits whole.
    let group = w.min(56);
    let art = LOGO.fitting(group, room.saturating_sub(height + 2));
    let total = height + art.map_or(0, |s| s.height + 2);
    let (x, w) = (x + (w - group) / 2, group);
    let mut y = y + (u32::from(room.saturating_sub(total)) * 2 / 5) as u16;
    if let Some(size) = art {
        LOGO.draw(size, frame, x + (w - size.width) / 2, y, app.opened.elapsed());
        app.logo_visible.set(true);
        y += size.height + 2;
    }
    if heading > 0 {
        put(frame, x + 2, y, w.saturating_sub(2), Line::from(vec![
            Span::styled("Mallee", HOME_TEXT.bold()), Span::styled(concat!("  ", env!("CARGO_PKG_VERSION")), HOME_META),
        ]));
        if heading == 3 {
            put(frame, x + 2, y + 1, w - 2, Line::styled("Run agents across your projects.", HOME_META));
        }
        y += heading;
    }
    for (action, title, binding) in actions {
        if y >= bottom { break; }
        let selected = app.home_pick == Some(action);
        let key = app.keys.shortcut(binding);
        let mut kw = Span::raw(&key).width() as u16;
        if kw + 10 > w { kw = 0; }
        let room = w.saturating_sub(kw + 3) as usize;
        let label = if action == Resume && room < title.len() { "Resume".into() } else { cut(title, room) };
        let ink = if action == Inbox { Style::new().fg(Color::Indexed(222)) } else { HOME_TEXT };
        let line = Line::from(vec![
            Span::styled(if selected { "› " } else { "  " }, home_key().bold()),
            Span::styled(label, ink.bold()),
        ]);
        put(frame, x, y, w, if selected { line.bg(HOME_SELECTED) } else { line });
        if kw > 0 { put(frame, x + w - kw, y, kw, Line::styled(key, home_key())); }
        hit(app, x, y, w, 1, Hit::Home(action));
        y += step;
    }
}

fn koala_home(app: &App, frame: &mut Frame, x: u16, w: u16, footer: u16, gap: u16, menu: &[Item]) {
    let gap = gap.max(u16::from(!app.session.note.is_empty()));
    let quiet = app.overlay == Overlay::None && menu.is_empty();
    let top = if app.canvas_on() {
        let field = draft(app, w);
        let n = composer_rows(app, field.width, frame.area().height);
        let py = footer.saturating_sub(gap + n);
        field.draw(app, frame, Rect::new(x, py, w, n), 0, gap, quiet);
        let top = py.saturating_sub(1 + composer_chips(app));
        draw_chips(app, frame, Rect::new(x, top + 1, w, composer_chips(app)), 0);
        top
    } else {
        let n = composer_rows(app, w, frame.area().height);
        composer(app, frame, x, footer.saturating_sub(1 + n + gap), w, n)
    };
    if quiet && asking(app).is_none() {
        let margin = u16::from(app.host_socket.is_none() && footer >= 17);
        let mut first = home_context(app, frame, x, margin, w);
        if bar(app, frame.area().height) == Bar::Top && !compact_toolbar(app) {
            toolbar_row(app, frame, x, first, w);
            first += 1;
        }
        let space = top.saturating_sub(first);
        let space = space - u16::from(space > 5);
        if space >= 4 { welcome(app, frame, x, first, w, space); }
    } else if bar(app, frame.area().height) == Bar::Top {
        toolbar_row(app, frame, x, 0, w);
    }
    overlays(app, frame, x, top, w, menu);
    status(app, frame, x, footer, w, menu);
}

/// A new conversation keeps the agent choice and nearby work together, above the focused draft.
fn conversation_start(app: &App, frame: &mut Frame, body: Rect) -> u16 {
    let (x, w) = (body.x, body.width);
    let y = if app.canvas_on() { body.y } else { body.y + body.height.saturating_sub(11) / 2 };
    put(frame, x, y, w, Line::styled("New conversation", HOME_TEXT.bold()));
    let mut room = w;
    let mut action = |binding, label, target| {
        let line = Line::styled(app.keys.hint(binding, label), home_key());
        let len = line.width() as u16;
        if len + 18 <= room {
            put_right(frame, x, y, room, line);
            hit(app, x + room - len, y, len, 1, target);
            room -= len + 3;
        }
    };
    if app.layout.hints && !left_open(app, app.cols) { action("prefix b", "sidebar", Hit::ToggleLeft); }
    if !app.session.heads.is_empty() { action("up", "Resume", Hit::Leader('l')); }
    let agent_y = y + if body.height >= 8 { 2 } else { 1 };
    dock(app, frame, x, agent_y, w);
    agent_y + 2
}

/// Home's list of the threads here, from row `y` to `last`: a heading, then a row each, clickable.
fn recent(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, last: u16) {
    let room = last.saturating_sub(y + 1).min(6) as usize;
    if room == 0 { return; }
    let mut hs: Vec<&crate::types::ConversationHead> = app.session.heads.iter().filter(|h| !app.archived.contains(&h.id)).collect();
    if hs.is_empty() { return; }
    hs.sort_by(|a, b| app.pinned.contains(&b.id).cmp(&app.pinned.contains(&a.id)).then(b.active.cmp(&a.active)));
    put(frame, x, y, w, Line::from(vec![Span::styled("Recent here", Style::new().bold()), Span::styled(format!("   {}", app.keys.hint("ctrl-z p", "every project")), HOME_META)]));
    for (i, h) in hs.into_iter().take(room).enumerate() {
        let words = if h.asked.is_empty() { h.said.clone() } else { h.asked.clone() };
        let status = if h.running { "run".to_string() } else { age(&h.active) };
        let n = (w as usize).saturating_sub(10);
        let row = y + 1 + i as u16;
        put(frame, x, row, w, Line::from(vec![agent_mark(&h.agent), Span::raw(" "), Span::styled(sidebar_field(&words, n), grey()), Span::styled(format!("  {status:>4}"), HOME_META)]));
        app.recent.borrow_mut().push(h.id.clone());
        hit(app, x, row, w, 1, Hit::RecentThread(i));
    }
}

/// Home's "needs you": the agents of every worktree mallee knows that ask, have finished unread or work,
/// in that order (the dashboard's), each a click away. The rows it took, a blank one after.
fn needs_you(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, last: u16) -> u16 {
    let room = last.saturating_sub(y + 1).min(8) as usize;
    let rows: Vec<(usize, crate::DashRow)> = app.dash_rows().into_iter().enumerate()
        .filter(|(_, r)| !r.here && !r.agent.is_empty() && matches!(r.state, "asks" | "done" | "working")).collect();
    if room == 0 { return 0; }
    if app.session.root != mallee::session::config_file("agent") {
        put(frame, x, y, w, Line::from(vec![Span::styled("Talk to koala", Style::new().bold()), Span::styled("   Run agents across projects", HOME_META)]));
        hit(app, x, y, w, 1, Hit::MalleeAgent);
    }
    let (mut y, mut room) = (y + 2, room.saturating_sub(2));
    let mut used = 2;
    if !app.notes_new.is_empty() && room > 1 {
        put(frame, x, y, w, Line::styled("Notes changed since you read them", Style::new().bold()));
        for (k, (said, _)) in app.notes_new.iter().take(room - 1).enumerate() {
            let row = y + 1 + k as u16;
            put(frame, x, row, w, Line::from(vec![Span::styled("✎ ", Style::new().fg(accent())), Span::raw(sidebar_field(said, (w as usize).saturating_sub(2)))]));
            hit(app, x, row, w, 1, Hit::NoteNew(k));
        }
        let n = app.notes_new.len().min(room - 1) as u16 + 2;
        (y, room, used) = (y + n, room.saturating_sub(n as usize), used + n);
    }
    if room == 0 || rows.is_empty() { return used; }
    let asks = rows.iter().filter(|(_, r)| r.state == "asks").count();
    let head = if asks > 0 { format!("Needs you · {asks} question{}", if asks == 1 { "" } else { "s" }) } else { "Your agents".into() };
    put(frame, x, y, w, Line::styled(head, Style::new().bold()));
    for (k, (i, r)) in rows.iter().take(room).enumerate() {
        let (mark, c) = match r.state { "asks" => ("? ", Color::Yellow), "done" => ("● ", Color::Green), _ => ("◌ ", accent()) };
        let place = agent_place(r, if r.machine == "local" { &r.name } else { &r.target }, (w as usize).saturating_sub(18));
        let row = y + 1 + k as u16;
        let n = (w as usize).saturating_sub(shown(&place) + 8);
        put(frame, x, row, w, Line::from(vec![Span::styled(mark, Style::new().fg(c)), agent_mark(&r.agent), Span::raw(" "),
            Span::styled(format!("{place}  "), Style::new().bold()), Span::styled(sidebar_field(&needs_words(app, r), n), grey())]));
        hit(app, x, row, w, 1, Hit::Needs(*i));
    }
    rows.len().min(room) as u16 + 2 + used
}

/// What a row of home's "needs you" says: its question, else what it does, said or is about.
fn needs_words(app: &App, r: &crate::DashRow) -> String {
    let Some(d) = app.details.get(r.key()) else { return r.line.clone() };
    let said = d.asks.as_ref().map(|a| a.text.clone()).into_iter().chain([d.doing.clone(), d.said.clone(), d.about.clone(), r.line.clone()]);
    said.map(|t| crate::readers::one_line(&t)).find(|t| !t.trim().is_empty()).unwrap_or_default()
}

fn dock(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16) {
    let agents = app.ribbon_agents();
    let picking = app.overlay == Overlay::Ribbon;
    let selected = if picking { app.input.text.is_empty().then_some(app.ribbon.0) } else { agents.iter().position(|a| *a == app.session.agent) };
    let hint = if picking && !app.input.text.is_empty() { "All agents".to_owned() } else if picking { app.keys.hint("tab", "agent") } else { format!("{}{} agent", app.keys.shown("left"), app.keys.shown("right")) };
    let mut room = w;
    if w >= 34 {
        let len = (shown(&hint) as u16).min(w / 3);
        put(frame, x + w - len, y, len, Line::styled(hint, HOME_META));
        room -= len + 1;
    }
    let tabs: Vec<_> = agents.iter().enumerate().map(|(i, agent)| {
        let mut spans = vec![Span::raw(" ")];
        spans.extend(logo(agent));
        spans.push(Span::styled(format!("{agent} "), if Some(i) == selected { HOME_TEXT.bold() } else { HOME_META }));
        let line = Line::from(spans);
        if Some(i) == selected { line.bg(HOME_SELECTED) } else { line }
    }).collect();
    // Slide the strip just enough to keep the active provider in view.
    let mut start = 0;
    let selected = selected.unwrap_or(0);
    let mut used = tabs.iter().take(selected + 1).map(Line::width).sum::<usize>();
    while start < selected && used > room as usize {
        used -= tabs[start].width();
        start += 1;
    }
    let mut at = x;
    for (i, tab) in tabs.into_iter().enumerate().skip(start) {
        let len = (tab.width() as u16).min(room);
        if at + len > x + room { break; }
        hit(app, at, y, len, 1, if picking { Hit::Agent(i) } else { Hit::Dock(i) });
        put(frame, at, y, len, tab);
        at += len;
    }
}

/// Open above the composer, leaving its top edge at y.
fn overlays(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, menu: &[Item]) -> Option<u16> {
    if y < 4 { return None; }
    let bottom = y - if app.overlay == Overlay::Palette || (!menu.is_empty() && !app.canvas_on()) { 1 } else { 3 };
    let top = match app.overlay {
        Overlay::Timeline => Some(timeline(app, frame, x, bottom, w)),
        Overlay::Ribbon => None, // the ribbon draws its own
        Overlay::Modes => Some(modes_menu(app, frame, x, bottom, w)),
        Overlay::Split(right) => Some(split_menu(app, frame, x, bottom, w, right)),
        Overlay::Subs => {
            subs_panel(app, frame);
            None
        }
        Overlay::Memory => Some(memory_card(app, frame, x, bottom, w)),
        Overlay::Palette => Some(palette_card(app, frame, x, bottom, w)),
        Overlay::None if menu.first().is_some_and(|i| i.group == "files") => Some(path(app, frame, x, bottom, w, menu)),
        Overlay::None if !menu.is_empty() => Some(tree(app, frame, x, bottom, w, menu)),
        _ => None,
    };
    if let Some(top) = top {
        card(frame, x, top.saturating_sub(1), w, bottom + 3 - top);
        return Some(top.saturating_sub(1));
    }
    match app.overlay {
        // a note of several lines, as /help is, stands over the prompt
        Overlay::None if app.session.note.lines().count() > 1 => {
            let lines: Vec<&str> = app.session.note.lines().collect();
            let top = (bottom + 1).saturating_sub(lines.len() as u16);
            wipe(frame, top.saturating_sub(1), bottom + 1);
            for (i, l) in lines.iter().enumerate() {
                put(frame, x, top + i as u16, w, Line::styled(l.to_string(), grey()));
            }
        }
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests {
    fn content() -> super::Content<'static> {
        static THREAD: std::sync::LazyLock<crate::tui::Thread> = std::sync::LazyLock::new(Default::default);
        super::Content { chat: false, thread: &THREAD, copy: "Y" }
    }
    #[test]
    fn home_counts_only_machines_that_were_checked() {
        use super::machine_status;
        let host = |answers| crate::places::Machine { answers, ..Default::default() };
        assert_eq!(machine_status(&[], false), None);
        assert_eq!(machine_status(&[], true).as_deref(), Some("Remote machines · Checking…"));
        assert_eq!(machine_status(&[host(None)], false).as_deref(), Some("1 remote machine · Not checked"));
        let offline = host(Some(false));
        assert_eq!(machine_status(std::slice::from_ref(&offline), false).as_deref(), Some("Remote machines · 0 of 1 responding"));
        let mixed = [host(Some(true)), offline, host(None)];
        assert_eq!(machine_status(&mixed, false).as_deref(), Some("Remotes · 1 of 2 responding · 1 not checked"));
    }

    #[test]
    fn home_paths_keep_the_distinguishing_suffix_without_splitting_a_cell() {
        for width in 0..35 {
            let path = super::middle("~/研究/long-project/koala.linked", width);
            assert!(super::Span::raw(&path).width() <= width);
            if width >= 12 { assert!(path.ends_with(".linked"), "{path}"); }
        }
    }

    #[test]
    fn home_text_clears_normal_text_contrast_on_the_captured_dark_background() {
        use super::{Color, HOME_TEXT, HOME_META, HOME_SELECTED, LINK};
        fn luminance(rgb: [u8; 3]) -> f64 {
            let [r, g, b] = rgb.map(|v| {
                let c = f64::from(v) / 255.0;
                if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        }
        let rgb = |color| match color {
            Color::Indexed(n @ 232..=255) => [8 + (n - 232) * 10; 3],
            Color::Indexed(n @ 16..=231) => [(n - 16) / 36, (n - 16) / 6 % 6, (n - 16) % 6]
                .map(|v| if v == 0 { 0 } else { 55 + 40 * v }),
            Color::Rgb(r, g, b) => [r, g, b],
            _ => panic!("Use a measurable foreground, got {color:?}"),
        };
        let dark = [0x30, 0x34, 0x38];
        for fg in [HOME_TEXT.fg.unwrap(), HOME_META.fg.unwrap(), LINK] {
            assert!((luminance(rgb(fg)) + 0.05) / (luminance(dark) + 0.05) >= 4.5);
            for bg in [HOME_SELECTED, super::YOURS, super::SOLID_BACKGROUND, super::MENU_BG] {
                assert!((luminance(rgb(fg)) + 0.05) / (luminance(rgb(bg)) + 0.05) >= 4.5, "{fg:?} on {bg:?}");
            }
        }
    }

    #[test]
    fn mouse_selection_uses_text_cells_in_either_direction() {
        use super::{Color, Rect, mouse_selection};
        use crate::{Selection, SelectionState};
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(14, 3)).unwrap();
        let rows = [(Rect::new(2, 2, 10, 1), false), (Rect::new(2, 1, 10, 1), false), (Rect::new(2, 0, 10, 1), true)];
        let mut sel = Selection { start: (0, 5), end: (2, 4), state: SelectionState::Released };
        for _ in 0..2 {
            term.draw(|f| {
                for (y, s) in ["| abc研究     |", "|   wrap      |", "| last        |"].iter().enumerate() {
                    f.buffer_mut().set_string(0, y as u16, s, super::Style::new().bg(Color::Black));
                }
                assert_eq!(mouse_selection(f, &rows, &sel), "研究 wrap\nlas");
                let buf = f.buffer_mut();
                assert_eq!(buf[(5, 0)].bg, Color::Indexed(31));
                for pos in [(4, 0), (1, 1), (12, 1), (5, 2)] { assert_eq!(buf[pos].bg, Color::Black); }
            }).unwrap();
            std::mem::swap(&mut sel.start, &mut sel.end);
        }
    }

    #[test]
    fn live_group_has_one_card_and_history_pairs_each_reply_by_id() {
        use super::{Turn, question_history};
        let q = |n, label: &str| Turn { n, kind: "question".into(), text: label.into(), ..Default::default() };
        let reply = |n, question| Turn { n, kind: "answer".into(), question, ..Default::default() };
        let group = [q(1, "Previous"), q(2, "Colour?"), q(3, "Style?"), reply(4, 2), reply(5, 3)];
        let mut turns: Vec<_> = group[..3].iter().collect();
        let mut a = crate::types::Asks { tabs: vec![("Colour".into(), true), ("Style".into(), false)], ..Default::default() };
        question_history(&mut turns, Some(&a));
        assert_eq!(turns.len(), 3);
        a.text = "Style?".into();
        question_history(&mut turns, Some(&a));
        assert_eq!(turns, [&group[0]]);
        let mut turns: Vec<_> = group.iter().collect();
        question_history(&mut turns, None);
        assert_eq!(turns.iter().map(|t| t.n).collect::<Vec<_>>(), [1, 2, 4, 3, 5]);
    }

    #[test]
    fn wrapped_question_keeps_notes_and_choices_clickable() {
        use super::Hit;
        let a = crate::types::Asks {
            text: "Allow a change?\nEdit 文件.txt".into(),
            options: vec!["允许".repeat(7), "Cancel".into()],
            notes: vec!["Only this file in the current worktree".into()],
            ticked: vec![false, false],
            tabs: vec![("Scope".into(), false)],
            ..Default::default()
        };
        let q = crate::Question { ticks: Some(vec![true, false]), ..Default::default() };
        let rows = super::question_body(&q, &a, None, 24, crate::tui::Notes::All, 16);
        assert!(rows.iter().all(|(line, _)| line.width() <= 24));
        let text = |hit| rows.iter().filter(|(_, h)| *h == hit).map(|(line, _)| line.to_string()).collect::<String>();
        assert!(text(None).contains("文件.txt"));
        let first = text(Some(Hit::Answer(1)));
        assert_eq!(first.matches("允").count(), 7);
        assert!(first.contains("[✔]") && first.contains("worktree"));
        assert!(text(Some(Hit::Answer(2))).contains("Cancel"));
        assert_eq!(super::selected_count(&q, &a, None), 1);
        let mut q = q;
        q.pick = Some(1);
        let rows = super::question_body(&q, &a, None, 24, crate::tui::Notes::Focused, 16);
        assert!(!rows.iter().any(|(line, _)| line.to_string().contains("worktree")));
        q.pick = Some(0);
        let first = super::question_body(&q, &a, None, 24, crate::tui::Notes::Focused, 16);
        assert_eq!(first.len(), rows.len());
        let cancel = |(_, hit): &(_, Option<Hit>)| *hit == Some(Hit::Answer(2));
        assert_eq!(first.iter().position(cancel), rows.iter().position(cancel));
        assert!(first.last().unwrap().0.to_string().contains("worktree"));
        let short = super::question_body(&q, &a, None, 24, crate::tui::Notes::Focused, 5);
        assert_eq!(short.last().unwrap().1, Some(Hit::Answer(2)));
    }

    #[test]
    fn a_write_in_counts_alongside_the_checked_options() {
        let a = crate::types::Asks {
            options: vec!["Core".into(), "Type something else".into()],
            ticked: vec![true, false],
            ..Default::default()
        };
        let mut q = crate::Question::default();
        q.type_words("4 more tests");
        let rows = super::question_body(&q, &a, crate::asks::own_key(&a, "claude"), 42, crate::tui::Notes::All, 16);
        let body = rows.iter().map(|(line, _)| line.to_string()).collect::<String>();
        assert_eq!(body.matches("[✔]").count(), 2);
        assert_eq!(super::selected_count(&q, &a, crate::asks::own_key(&a, "claude")), 2);
    }

    #[test]
    fn a_handed_thread_is_titled_by_what_was_said_with_it() {
        let asked = |t: &str| crate::types::Turn { kind: "asked".into(), text: t.into(), ..Default::default() };
        let handed = format!("Read /r/.git/mallee/handoffs/pi-1.md: it is our conversation so far.{}Add --csv too", crate::handoff::SAID);
        assert_eq!(super::asked_words(&asked(&handed)), Some("Add --csv too"));
        assert_eq!(super::asked_words(&asked("Read /r/.git/mallee/handoffs/pi-1.md")), None);
        assert_eq!(super::asked_words(&asked("  fix it\nmore")), Some("fix it"));
        assert_eq!(super::asked_words(&asked("/model opus")), None);
        assert_eq!(super::asked_words(&asked("/goal ")), None);
        assert_eq!(super::asked_words(&asked("/goal Fix search")), Some("Fix search"));
    }

    #[test]
    fn the_ball_goes_there_and_back_between_the_agents() {
        let at = |p: Option<f32>| -> usize {
            let t: String = baton(Some("claude"), "codex", p).iter().map(|s| s.content.as_ref()).collect();
            t.find('●').unwrap() - "claude".len()
        };
        assert!(at(Some(0.0)) < at(Some(0.25)) && at(Some(0.25)) < at(Some(0.5)));
        assert!(at(Some(0.75)) < at(Some(0.5)) && at(Some(0.0)) == at(Some(1.0 - f32::EPSILON)).min(at(Some(0.0))));
        // the line is as long wherever the ball is
        let len = |p| baton(Some("claude"), "codex", p).iter().map(|s| s.width()).sum::<usize>();
        assert_eq!(len(Some(0.0)), len(Some(0.5)));
        assert_eq!(len(Some(0.0)), len(None));
    }

    #[test]
    fn an_image_you_sent_is_drawn_in_what_you_said_not_its_path() {
        let dir = std::env::temp_dir().join(format!("mallee-sent-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a shot.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 30, 30, 255])).save(&png).unwrap();
        let mut out = Vec::new();
        yours(content(), &format!("'{}'\nwhat is it?", png.display()), 80, &mut out);
        let text: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
        assert!(!text.iter().any(|t| t.contains("a shot.png")), "{text:?}");
        assert!(text.iter().any(|t| t.contains("what is it?")));
        assert!(out.iter().flat_map(|l| l.spans.iter()).any(|s| s.style.bg == Some(Color::Rgb(200, 30, 30))), "the picture: {text:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tools_pictures_are_counted_in_its_fold() {
        let t = |kind: &str, text: &str| Turn { kind: kind.into(), text: text.into(), ..Default::default() };
        let steps = [t("tool", "Used computer of claude-in-chrome"), t("image", "/a.jpg"), t("tool", "Used computer of claude-in-chrome"), t("image", "/b.jpg")];
        let said: String = counted(&steps.iter().collect::<Vec<_>>()).iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(said, "◇ claude-in-chrome ×2  ▣ 2 shown");
    }

    #[test]
    fn files_here_and_reviews_kept_here_are_links() {
        let reviews = std::env::temp_dir().join(format!("mallee-links-{}", std::process::id()));
        std::fs::create_dir_all(&reviews).unwrap();
        std::fs::write(reviews.join("range_master..HEAD.json"), "{}").unwrap();
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let _ = LINK_ROOT.set((root.clone(), reviews.clone()));
        assert_eq!(link("src/view.rs:12"), Some(Link::File("src/view.rs".into(), 12)));
        assert_eq!(link(&format!("{}/src/view.rs", root.display())), Some(Link::File("src/view.rs".into(), 1)));
        assert_eq!(link("src/no_such.rs"), None);
        assert_eq!(link("Terminal::key"), None);
        assert_eq!(link("master..HEAD"), Some(Link::Review("range_master..HEAD".into())));
        // a cited block's head: its lines after the path
        assert_eq!(link_in("  src/view.rs  246–249      rust   Y copy"), Some(Link::File("src/view.rs".into(), 246)));
        assert_eq!(link_in("The branch review is open again: master..HEAD at b9a48ce."), Some(Link::Review("range_master..HEAD".into())));
        let _ = std::fs::remove_dir_all(&reviews);
    }

    #[test]
    fn prose_wrapped_is_copied_and_quoted_as_one_paragraph() {
        let para = "word ".repeat(60);
        let mut out = vec![];
        said_lines(content(), para.trim(), 200, &mut out);
        assert!(out.len() > 1, "wrapped at the column");
        let copied = crate::nav::clean(&plain(&out).join("\n"));
        assert_eq!(copied.trim(), para.trim());
        // a quote longer than the band wraps inside its bar
        let mut out = vec![];
        your_text(content(), &format!("> {}\nwhat is this about?", para.trim()), 80, &mut out);
        let text = |l: &Line| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>();
        let last = out.len() - 1;
        assert!(out[..last].iter().all(|l| text(l).contains('│')), "every row of the quote has its bar");
        assert!(text(&out[last]).contains("what is this about?"));
    }

    #[test]
    fn a_heading_stands_off_its_text_and_a_table_keeps_to_the_column() {
        let mut out = vec![];
        said_lines(content(), "## What the CRM has today\n**Filters.** Three layouts.\n\n| Layout | Pages |\n|---|---|\n| Search box | Action Items, Marketing |", 200, &mut out);
        let text = |l: &Line| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>();
        assert_eq!(text(&out[0]), "What the CRM has today");
        assert_eq!(text(&out[1]), "", "a row between the heading and its text");
        assert!(out.iter().all(|l| l.width() <= 200), "nothing past the column");
    }

    #[test]
    fn an_options_note_wraps_under_it_in_the_card() {
        let note = "The usage query in dailyUsage.ts: grouping by day/month, member, action type, and the totals under them";
        let rows = question_lines(note, 55);
        assert!(rows.len() >= 2 && rows.iter().all(|r| r.chars().count() <= 55), "{rows:?}");
        assert_eq!(rows.join(" "), note);
        assert!(question_lines("", 60).is_empty());
        assert_eq!(question_lines("Allow this action?\n  echo 'a  b'", 14), ["Allow this", "action?", "  echo 'a  b'"]);
        assert_eq!(question_lines("`文字`", 5), ["`文字", "`"]);
    }

    #[test]
    fn user_turns_follow_the_page_or_form_a_right_aligned_chat_block() {
        let mut page = Vec::new();
        yours(content(), "A short note\nsecond line", 80, &mut page);
        assert_eq!(page[1].to_string(), "A short note");
        assert!(page.iter().all(|line| line.alignment.is_none()));

        let mut chat = Vec::new();
        yours(Content { chat: true, ..content() }, "A short note\nsecond line", 80, &mut chat);
        assert_eq!(chat[1].width(), 14);
        assert_eq!(chat[2].width(), 14);
        assert!(chat[1..].iter().all(|l| l.alignment == Some(ratatui::layout::Alignment::Right)
            && l.spans.iter().all(|s| s.style.bg == Some(YOURS))));
        let mut narrow = Vec::new();
        yours(Content { chat: true, ..content() }, &"界".repeat(30), 32, &mut narrow);
        assert!(narrow.len() > 2 && narrow[1..].iter().all(|line| line.width() <= 24));
    }

    #[test]
    fn math_is_drawn_as_unicode_and_money_is_left_alone() {
        let said = |w: &str| math(w, Style::new()).iter().map(|s| s.content.to_string()).collect::<String>();
        assert_eq!(said("so $x^2 + \\alpha$ holds"), format!("so {} holds", mallee::tex::plain("x^2 + \\alpha")));
        assert_eq!(said("it costs $5 and $10 now"), "it costs $5 and $10 now");
    }

    #[test]
    fn a_reply_line_that_is_an_images_path_is_the_image() {
        let dir = std::env::temp_dir().join(format!("mallee-reply-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("shot.png");
        image::RgbImage::new(4, 4).save(&png).unwrap();
        let p = png.to_string_lossy().to_string();
        for line in [p.clone(), format!("  `{p}`"), format!("![shot]({p})"), format!("[shot]({p})")] {
            assert_eq!(super::reply_image(&line).as_deref(), Some(p.as_str()), "{line}");
        }
        for line in [format!("see {p}"), format!("{p} and more"), dir.join("missing.png").to_string_lossy().to_string()] {
            assert_eq!(super::reply_image(&line), None, "{line}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prose_fills_the_column() {
        let mut out = Vec::new();
        said_lines(content(), &"word ".repeat(60), 146, &mut out);
        let widths: Vec<usize> = out.iter().map(|l| l.width()).collect();
        assert!(widths.len() == 3 && widths.iter().all(|w| *w <= 146) && widths[0] > 130, "{widths:?}");
    }

    #[test]
    fn a_task_list_reads_as_checkboxes() {
        let mut out = Vec::new();
        said_lines(content(), "- [x] 1. Count calc.py\n- [ ] 2. Sleep\n- plain", 80, &mut out);
        let drawn: Vec<String> = out.iter().map(|l| l.to_string()).collect();
        assert_eq!(drawn, ["✔ 1. Count calc.py", "☐ 2. Sleep", "• plain"]);
    }

    #[test]
    fn a_cited_block_says_its_file_lines_and_language_and_numbers_its_lines() {
        let mut out = Vec::new();
        said_lines(content(), "```246:247:app/src/term/mod.rs\npub fn key() {\n}\n```", 80, &mut out);
        let drawn: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
        assert!(drawn[0].contains("app/src/term/mod.rs  246–247") && drawn[0].contains("rust   Y copy"), "{drawn:#?}");
        assert!(drawn[1].contains("246  pub fn key") && drawn[2].contains("247  }"), "{drawn:#?}");
        assert_eq!(cited("rust"), (String::new(), String::new(), "rust".to_string(), None));
    }

    #[test]
    fn custom_tool_output_is_bounded_and_literal_unless_formatted() {
        let mut t = Turn { text: "Used NewTool".into(), output: "-old\n+new".into(), ..Default::default() };
        let mut rows = vec![];
        expanded_step(content(), &t, Some(Output::Diff), 42, &mut rows);
        assert_eq!(rows[2].spans[1].style.fg, Some(Color::Red));
        assert_eq!(rows[3].spans[1].style.fg, Some(Color::Green));
        t.output = "**raw**\n```\n\x1b[31moutput\n4\n5\n6\n7\n8\nsecret".into();
        rows.clear();
        expanded_step(content(), &t, Some(Output::Text), 42, &mut rows);
        let panel = rows.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        assert!(panel.contains("**raw**") && panel.contains("```") && panel.contains('…'));
        assert!(!panel.contains('\x1b') && !panel.contains("secret"));
    }

    #[test]
    fn a_question_reads_as_its_sentences_not_the_screen_it_came_from() {
        assert_eq!(question_lines(" 5 +    \"\"\"Return the mean of xs. Raises if xs is empty.\"\"\"", 30), ["5 +    \"\"\"Return the mean of", "       xs. Raises if xs is", "       empty.\"\"\""]);
        assert_eq!(diff_row(" 6      return x"), Some((8, ' ')));
        assert_eq!(diff_row("2 files changed"), None);
        let codex = "Folder access\n  /tmp/polish\n\n  Trust this folder? Codex can read files here. Folder\n  settings can run code.\n    indented stays";
        assert_eq!(question_lines(codex, 200), ["Folder access", "/tmp/polish", "", "Trust this folder? Codex can read files here. Folder settings can run code.", "  indented stays"]);
        assert_eq!(question_lines("Edit file\n\n  9      x\n 10 +    y", 40), ["Edit file", "", " 9      x", "10 +    y"]);
        assert_eq!(question_lines("Accessing workspace:\n\n /tmp/p\n\n\n Files here\n can run code.", 200), ["Accessing workspace:", "", "/tmp/p", "", "Files here can run code."]);
        let text = "Accessing workspace:\n /tmp/polish\n Quick safety check: Is this one you trust? (Like your\nown code). Files here can run code. Security\nguide\n- a list\n- stays";
        assert_eq!(question_lines(text, 200), ["Accessing workspace:", "/tmp/polish", "Quick safety check: Is this one you trust? (Like your own code). Files here can run code. Security guide", "- a list", "- stays"]);
    }

    #[test]
    fn a_short_thought_reads_inline_and_a_long_one_stays_folded() {
        assert!(short_thought("Fixing `average` first, then median."));
        assert!(!short_thought(&"word ".repeat(60)) && !short_thought("a\nb\nc"));
        let mut out = vec![];
        thought_lines("Fixing `average` first, then the median's even-length case", "", 30, &mut out);
        let drawn: Vec<String> = out.iter().map(ToString::to_string).collect();
        assert!(drawn[0].starts_with("∴ Fixing average") && drawn[1].starts_with("  ") && !drawn.concat().contains('`'), "{drawn:?}");
    }

    #[test]
    fn an_edit_shows_its_hunks_numbered_as_claude_does() {
        let t = Turn { kind: "tool".into(), text: "Edited calc.py +1 −1".into(), patch: "@@ -1,3 +1,3 @@\n def average(xs):\n-    return a + 1\n+    return a\n \n@@ -9,1 +9,1 @@\n-x\n+y".into(), ..Default::default() };
        let mut rows = vec![];
        expanded_step(content(), &t, None, 60, &mut rows);
        let drawn: Vec<String> = rows.iter().skip(1).map(ToString::to_string).collect();
        assert_eq!(drawn, ["    1  def average(xs):", "    2 -    return a + 1", "    2 +    return a", "    3  ", "    ⋮", "    9 -x", "    9 +y"]);
        assert_eq!(rows[2].spans[1].style.fg, Some(Color::Red));
        let codex = Turn { kind: "tool".into(), text: "Edited 2 files +2 −1".into(), patch: "*** a.lua\n@@ fn\n keep\n-old\n+new\n*** b.lua\n+added".into(), ..Default::default() };
        rows.clear();
        expanded_step(content(), &codex, None, 60, &mut rows);
        let drawn: Vec<String> = rows.iter().skip(1).map(ToString::to_string).collect();
        assert_eq!(drawn, ["    a.lua", "     keep", "    -old", "    +new", "    b.lua", "    +added"]);
        let long = Turn { kind: "tool".into(), text: "Edited a.py +1".into(), patch: format!("@@ -1,1 +1,1 @@\n+{}", "x".repeat(70)), ..Default::default() };
        rows.clear();
        expanded_step(content(), &long, None, 40, &mut rows);
        assert!(rows.len() == 4 && rows[2].to_string().starts_with("       x") && !rows.iter().any(|r| r.to_string().contains('…')), "{rows:?}");
        let words = Turn { patch: "@@ -1,1 +1,1 @@\n+    averaging the two middle values when the count is even".into(), ..long.clone() };
        rows.clear();
        expanded_step(content(), &words, None, 40, &mut rows);
        assert!(rows[1].to_string().ends_with("middle") && rows[2].to_string().trim_start().starts_with("values"), "{rows:?}");
    }

    #[test]
    fn a_command_shows_what_it_printed_under_it() {
        let t = Turn { kind: "tool".into(), name: "Bash".into(), text: "Ran sed -i x \\".into(), note: "sed -i x \\\n  calc.py".into(), output: "a\nb\nc\nd\ne\nf".into(), ..Default::default() };
        let mut rows = vec![];
        expanded_step(content(), &t, None, 48, &mut rows);
        let drawn = rows.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        assert!(drawn.contains("calc.py") && drawn.contains("⎿ … +2 lines") && drawn.contains(" f") && !drawn.contains(" b\n"), "{drawn}");
    }

    #[test]
    fn edit_previews_from_provider_transcripts() {
        use serde_json::json;
        for (agent, entry) in [
            ("claude", json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"1","name":"Edit","input":{"file_path":"a.lua","old_string":"old","new_string":"local x = 42"}}]}})),
            ("codex", json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","call_id":"1","input":"*** Begin Patch\n*** Update File: a.lua\n@@\n-old\n+local x = 42\n*** End Patch"}})),
            ("agy", json!({"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","tool_calls":[{"name":"write_to_file","args":{"TargetFile":"a.lua","CodeContent":"local x = 42"}}]})),
            ("pi", json!({"type":"message","message":{"role":"assistant","content":[{"type":"toolCall","id":"1","name":"write","arguments":{"path":"a.lua","content":"local x = 42"}}]}})),
        ] {
            let file = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(file.path(), format!("{entry}\n")).unwrap();
            let turns = mallee_threads::read(&mallee_threads::Conversation { agent, file: file.path().into(), ..Default::default() });
            let mut out = vec![];
            for t in &turns { expanded_step(content(), t, None, 48, &mut out); }
            assert!(out.iter().any(|l| l.to_string().contains("+local x = 42")), "{agent}: {turns:?}");
        }
    }

    #[test]
    fn diff_markers_and_nested_streaming_fences() {
        let mut out = vec![];
        said_lines(content(), "~~~~DIFF\n-old\n+new\n~~~~\n````md\n```lua\n你好你好你好你好你好你好你好你好你好你好你好你好", 32, &mut out);
        assert_eq!(out[1].spans[1].style.fg, Some(Color::Red));
        assert_eq!(out[2].spans[1].style.fg, Some(Color::Green));
        assert!(out[2].spans.iter().all(|s| s.style.bg == Some(PANEL)));
        assert!(out[5].to_string().contains("```lua"));
        assert!(out.iter().all(|l| l.width() <= 32));
    }

    #[test]
    fn a_long_code_line_wraps_under_its_own_indent() {
        let mut out = Vec::new();
        said_lines(content(), &format!("```rust\n    let x = {};\n```", "a".repeat(200)), 60, &mut out);
        // as copying reads it (each row behind a gutter, as the thread has them)
        let rows = plain(&out.iter().map(|l| { let mut l = l.clone(); l.spans.insert(0, Span::raw("")); l }).collect::<Vec<_>>());
        assert!(rows[1].starts_with("    let x"), "{rows:?}");
        assert!(rows[2..rows.len() - 1].iter().all(|r| r.starts_with("        a")), "{rows:?}");
        assert!(out.iter().all(|l| l.width() <= 60), "panels are as wide as the block");
        // the head is no text to copy
        assert_eq!(rows[0], "");
    }

    #[test]
    fn a_code_block_is_copied_whole_and_bare() {
        let mut out = Vec::new();
        said_lines(content(), "```rust\nfn a() {}\n\n    b();\n```", 60, &mut out);
        let rows = plain(&out.iter().map(|l| { let mut l = l.clone(); l.spans.insert(0, Span::raw("")); l }).collect::<Vec<_>>());
        // the code's rows, its blank one too, are not blank to Y; the head and the foot are
        let code: Vec<&String> = rows.iter().filter(|r| !r.trim().is_empty()).collect();
        assert_eq!(code.len(), 3, "{rows:?}");
        let copied = crate::nav::clean(&code.iter().map(|r| r.as_str()).collect::<Vec<_>>().join("\n"));
        assert_eq!(copied, "fn a() {}\n\n    b();");
    }

    #[test]
    fn a_step_is_signed_by_what_it_did() {
        let t = |text: &str, status: &str| Turn { kind: "tool".into(), text: text.into(), status: status.into(), ..Default::default() };
        let row = |t: Turn| step_row(&t).spans.iter().map(|s| s.content.as_ref()).collect::<String>();
        assert_eq!(row(t("Ran cargo test", "")), "  $ cargo test");
        assert_eq!(row(t("Read src/a.rs", "")), "  ≡ src/a.rs");
        assert_eq!(row(t("Edited src/a.rs +3 −1", "")), "  ✎ src/a.rs +3 −1");
        assert_eq!(row(t("Used computer of claude-in-chrome", "")), "  ◎ Used computer of claude-in-chrome");
        assert_eq!(row(t("Ran false", "error")), "  ✗ false  failed");
        assert!(is_step(&step_row(&t("Ran x", "")).spans[0]));
    }

    #[test]
    fn the_thread_has_one_blank_line_between_things_never_two() {
        let blank = || Line::default();
        let out = guttered(vec![blank(), Line::from(format!("❯{MARKED}")), blank(), blank(), Line::from("hi"), blank(), blank(), blank(), Line::from("ok")], false);
        let text: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>().trim_end().to_string()).collect();
        assert_eq!(text, ["❯  hi", "", "   ok"]);
    }

    #[test]
    fn code_you_send_keeps_its_indent_and_drops_its_fences() {
        let mut out = Vec::new();
        yours(content(), "what does this do\n```rust\nfn a() {\n    b();\n}\n```\nthanks", 80, &mut out);
        let text: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
        assert!(text.iter().any(|t| t.contains("    b();")), "{text:?}");
        assert!(!text.iter().any(|t| t.contains("```")), "{text:?}");
        assert!(text.iter().any(|t| t.contains("what does this do")) && text.iter().any(|t| t.contains("thanks")));
    }

    use super::*;

    #[test]
    fn the_words_typed_are_lit_where_a_word_starts() {
        let spans = lit_words("the clipboard and the Board", "board", Style::new());
        let lit: Vec<String> = spans.iter().filter(|s| s.style.fg == Some(Color::Yellow)).map(|s| s.content.to_string()).collect();
        assert_eq!(lit, ["Board"]);
        assert_eq!(spans.iter().map(|s| s.content.as_ref()).collect::<String>(), "the clipboard and the Board");
        assert!(readers_line(&format!("{} the board", "x ".repeat(40)), "board").starts_with('…'));
    }

    #[test]
    fn a_face_is_coloured_by_its_parts_and_as_wide_as_any() {
        let spans = face_spans("ʕ^ᴥ^ʔ✧", Color::Green);
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text.chars().count(), 8);
        let style_of = |t: &str| spans.iter().find(|s| s.content == t).unwrap().style.fg;
        assert_eq!(style_of("ʕ"), Some(Color::Indexed(248)));
        assert_eq!(style_of("ᴥ"), Some(Color::Indexed(138)));
        assert_eq!(style_of("✧"), Some(Color::Yellow));
        assert_eq!(face_spans(" ʕ°ᴥ°ʔ?", Color::Yellow).iter().map(|s| s.content.as_ref()).collect::<String>(), " ʕ°ᴥ°ʔ? ");
    }

    #[test]
    fn a_list_item_wraps_under_its_text() {
        let mut out = Vec::new();
        said_lines(content(), "- one two three four five six\n12. alpha beta gamma delta", 16, &mut out);
        let text: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>().trim_end().to_string()).collect();
        assert_eq!(text, ["• one two three", "  four five six", "12. alpha beta", "    gamma delta"]);
    }

    #[test]
    fn a_long_code_line_wraps_whole() {
        let mut out = Vec::new();
        let long = format!("let x = \"{}\";", "a".repeat(150));
        said_lines(content(), &format!("```rust\n{long}\n```"), 100, &mut out);
        let text: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
        // its rest hangs 4 in (the line has no indent of its own): nothing lost
        let rows = plain(&out.iter().map(|l| { let mut l = l.clone(); l.spans.insert(0, Span::raw("")); l }).collect::<Vec<_>>());
        let code: String = rows[1..rows.len() - 1].iter().enumerate().map(|(k, r)| if k > 0 { r.strip_prefix("    ").unwrap().to_string() } else { r.clone() }).collect();
        assert_eq!(code, long);
        assert!(text.len() > 2);
        assert!(text[1..].iter().all(|r| r.chars().count() <= 100));
    }

    #[test]
    fn a_link_is_its_words() {
        let text: String = inline("v[0] see [README.md](file:///x/README.md) and `a[0](b)`", Style::new()).iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "v[0] see README.md and a[0](b)");
    }

    #[test]
    fn bold_runs_across_code_in_it() {
        let bold: Vec<(String, bool)> = inline("**`t4`, at `x`, is:** then", Style::new()).iter().filter(|s| !s.content.is_empty()).map(|s| (s.content.to_string(), s.style.add_modifier.contains(Modifier::BOLD))).collect();
        assert_eq!(bold, [("t4".into(), true), (", at ".into(), true), ("x".into(), true), (", is:".into(), true), (" then".into(), false)]);
    }

    #[test]
    fn sidebar_activity_stays_aligned() {
        for title in ["CRM settings", "東京の変更", "👩‍💻 work", "e\u{301}dit"] {
            for width in 0..18 {
                assert_eq!(Span::raw(sidebar_field(title, width)).width(), width);
            }
        }
        assert_eq!(sidebar_field("Open settings", 6), "Open …");
    }

    #[test]
    fn memory_fills_a_dial() {
        let words = |d: Vec<Span>| d.iter().map(|s| s.content.to_string()).collect::<String>();
        assert_eq!(words(dial(54_000, window("claude-sonnet-5-5"), 0.0)), "◔ 27% memory");
        assert_eq!(words(dial(360_000, 200_000, 1.5)), "360000 tokens · $1.50");
        let full = dial(176_000, 200_000, 1.5);
        assert_eq!(words(full.clone()), "● 88% memory · /compact · $1.50");
        assert_eq!(full[0].style.fg, Some(Color::Yellow));
        assert_eq!(window("gemini-4-neon-high"), 1_000_000);
    }

    #[test]
    fn what_was_said_echoed_is_not_the_reply() {
        let sent = words("Read /x/claude-1.md first: it is my conversation so far, written out by\nmallee because you cannot load claude's own.\n\nWhat I say now:\n\nimprove the small things");
        let screen = "mallee because you cannot load claude's own.\n\nWhat I say now:\n\nimprove the small things\nI'll start with the composer.";
        assert_eq!(not_echo(screen, &sent), "I'll start with the composer.");
        assert_eq!(not_echo("1. A fox.\n2. An owl.", &sent), "1. A fox.\n2. An owl.");
        assert_eq!(not_echo("What I say now:", &sent), "");
        assert_eq!(not_echo("now", &sent), "now");
    }

    #[test]
    fn a_table_is_drawn_with_rules_not_a_box() {
        let text = "| Page | What changed |\n|---|---|\n| Deals | Stretched the **table** to 100% |\n| Calls | Fixed the `No Show` box |";
        let mut out = Vec::new();
        said_lines(content(), text, 30, &mut out);
        let drawn: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.to_string()).collect()).collect();
        assert!(drawn[0].starts_with("Page") && drawn[1].contains('┼') && !drawn.iter().any(|l| l.contains('┌')), "{drawn:#?}");
        assert!(drawn.iter().all(|l| l.chars().count() == drawn[0].chars().count() && l.chars().count() <= 30), "{drawn:#?}");
        let all = drawn.join(" ");
        assert!(all.contains("Stretched") && all.contains("table") && !all.contains("**") && !all.contains('`'), "{drawn:#?}");
    }

    #[test]
    fn a_table_wraps_between_words_before_it_breaks_one() {
        let text = "| Function | Was | Now | Output |\n|---|---|---|---|\n| median | sorted(xs)[len//2] (wrong for even-length lists) | statistics.median(xs) | 3 → 2.5 |";
        let mut out = Vec::new();
        said_lines(content(), text, 70, &mut out);
        let drawn = out.iter().map(|l| l.to_string()).collect::<Vec<_>>().join("\n");
        assert!(drawn.contains("statistics.median(xs)") && drawn.contains("sorted(xs)[len//2]"), "{drawn}");
        assert!(drawn.contains("3 → 2.5"), "a short cell stays whole: {drawn}");
        let head = table(&[vec!["A".into()], vec!["wide cell".into()]], 40);
        assert_eq!((head[0].to_string().as_str(), head[1].to_string().as_str()), ("A        ", "─────────"), "the header from the left, a rule under it");
    }

    #[test]
    fn steps_are_counted_by_kind() {
        let t = |kind: &str, text: &str, status: &str| Turn { kind: kind.into(), text: text.into(), status: status.into(), ..Default::default() };
        let steps = [t("thought", "hm", ""), t("tool", "Read a.go", "ok"), t("tool", "Edited a.go +6 −2", "ok"), t("tool", "Edited b.go +1 −1", "ok"),
            t("tool", "Ran go test", "error"), t("tool", "Used navigate of claude-in-chrome", "ok"), t("tool", "Used computer of claude-in-chrome", "ok")];
        let refs: Vec<&Turn> = steps.iter().collect();
        let said: String = counted(&refs).iter().map(|s| s.content.to_string()).collect();
        assert_eq!(said, "1 failed  ∴ thought  ≡ 1 read  ✎ 2 edited +7 −3  $ 1 ran  ◇ claude-in-chrome ×2");
        let wrote = Turn { kind: "tool".into(), text: "Wrote notes.md +5".into(), ..Default::default() };
        assert_eq!(counted(&[&wrote]).iter().map(|s| s.content.to_string()).collect::<String>(), "✎ 1 wrote +5");
        assert_eq!(one_row(counted(&refs), 9).to_string(), "1 failed…");
        assert_eq!(one_row(vec![Span::raw("测试"), Span::raw("A")], 4).to_string(), "测…");
        let (rejected, interrupted) = (t("tool", "Edited foo +7 −3", "rejected"), t("tool", "Ran wait", "interrupted"));
        assert_eq!(Line::from(counted(&[&rejected, &interrupted])).to_string(), "1 rejected  1 interrupted");
        assert_eq!(counted(&[&rejected])[0].style.fg, Some(Color::Yellow));
        assert!(step_row(&rejected).to_string().ends_with("rejected"));
        // a tool of no kind mallee knows is said by its name, not as "things"
        let other = [t("tool", "GetDynamicTools", "ok"), t("tool", "GetDynamicTools", "ok")];
        let said: String = counted(&other.iter().collect::<Vec<_>>()).iter().map(|s| s.content.to_string()).collect();
        assert_eq!(said, "◇ GetDynamicTools ×2");
        assert_eq!(running("Ran go test ./..."), ("Running a shell command…".to_string(), Some("go test ./...".to_string())));
        assert_eq!(running("Read retry.go").0, "Reading retry.go…");
    }

    #[test]
    fn colours_code() {
        let spans = highlight(r#"for i := 0; i < 5; i++ { fmt.Println("hi") } // done"#, "go");
        let of = |w: &str| spans.iter().find(|s| s.content == w).map(|s| s.style.fg);
        assert_eq!(of("for"), Some(Some(Color::Magenta)));
        assert_eq!(of("0"), Some(Some(Color::Yellow)));
        assert_eq!(of("Println"), Some(Some(Color::Blue)));
        assert_eq!(of("\"hi\""), Some(Some(Color::Green)));
        assert_eq!(of("// done"), Some(Some(Color::DarkGray)));
        // all of the line is kept, in order
        assert_eq!(spans.iter().map(|s| s.content.as_ref()).collect::<String>(), r#"for i := 0; i < 5; i++ { fmt.Println("hi") } // done"#);
        assert_eq!(highlight("print('a') # b", "python").last().unwrap().content, "# b");
        // an address is no comment
        let url: String = highlight("! curl -fsSL https://x.dev/install.sh | bash", "").iter().filter(|s| s.style.add_modifier.contains(Modifier::ITALIC)).map(|s| s.content.to_string()).collect();
        assert_eq!(url, "");
    }

    #[test]
    fn says_amounts_and_times_short() {
        assert_eq!(short(812), "812");
        assert_eq!(short(1234), "1.2k");
        assert_eq!(short(15300), "15k");
        assert_eq!(took(192), "3m 12s");
        assert!(ago("1970-01-01T00:00:00Z").ends_with('d'));
        assert_eq!(ago("not a time"), "");
    }

    #[test]
    fn every_agent_has_its_own_fallback_mark_and_none_is_the_waiting_one() {
        let marks: Vec<String> = crate::mux::AGENTS.iter().map(|a| agent_mark(a).content.into_owned()).collect();
        let distinct: std::collections::HashSet<_> = marks.iter().collect();
        assert_eq!(distinct.len(), marks.len(), "{marks:?}");
        assert!(!marks.iter().any(|m| m == "◆"), "{marks:?}");
    }

    #[test]
    fn what_subs_came_to_is_a_card() {
        let text = "[mallee] what your subs came to, while you were at rest:\n\ns312 grok replied:\nNo bugs in hooks.rs.\n\nOne nit: a comment.\n\ns313 agy: the person answered its question in its chat; it goes on";
        let mut out = Vec::new();
        subs_news(content(), text, 80, &mut out);
        let rows: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
        assert_eq!(rows[1], "◇ mallee told it what its subs came to");
        assert_eq!(rows[2], "  ✦ s312 grok  ✓ replied");
        assert!(rows.iter().any(|r| r == "  │ One nit: a comment."), "a reply's lines, blank ones and all, stay its own: {rows:?}");
        assert_eq!(rows.last().unwrap(), "  ▲ s313 agy  · the person answered its question in its chat; it goes on");
        let mut out = Vec::new();
        subs_news(content(), "[mallee] x\n\n[s12] save grok asks:\nShould codex review it?\nanswer it (about its task): mallee sub answer s12 <number>", 80, &mut out);
        assert_eq!(out[2].to_string(), "  ✦ save grok  ◆ asks");
        assert_eq!(out[3].to_string(), "  │ Should codex review it?");
        assert_eq!(out.len(), 4);
        let mut out = Vec::new();
        subs_news(content(), "[mallee] x\n\n[st5f] logs grok replied:\n[stderr] running claude failed\n[skip] check codex: ok", 80, &mut out);
        assert!(out.iter().any(|l| l.to_string().contains("[stderr] running claude failed")));
        assert!(out.iter().any(|l| l.to_string().contains("[skip] check codex: ok")));
        // a long line wraps under the gutter
        let mut out = Vec::new();
        subs_news(content(), &format!("[mallee] x\ns1 grok replied:\n{}", "word ".repeat(40)), 40, &mut out);
        let rows: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
        assert!(rows.len() > 4 && rows[3..].iter().all(|r| r.starts_with("  │ ") && r.chars().count() <= 40), "{rows:?}");
    }
}

#[cfg(test)]
mod families_tests {
    #[test]
    fn current_model_distinguishes_family_effort_and_default() {
        let models = ["", "haiku", "arc", "arc-high", "arc-high-v2"].map(String::from);
        for (reported, index) in [("", Some(0)), ("claude-haiku-5-5", Some(1)), ("arc-high", Some(3)),
            ("provider/arc-high-v2", Some(4)), ("unlisted", None)] {
            assert_eq!(super::current_model(&models, reported), index);
        }
    }

    #[test]
    fn models_fall_in_families_by_their_effort() {
        let m: Vec<String> = ["", "gemini-4-neon-high", "gemini-4-neon-xhigh", "gemini-4-carbon-low", "opus", "gpt-5.5"].iter().map(|s| s.to_string()).collect();
        let f = super::families(&m);
        let names: Vec<&str> = f.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["", "gemini-4-neon", "gemini-4-carbon", "opus", "gpt-5.5"]);
        assert_eq!(f[1].1, [("high".to_string(), 1), ("xhigh".to_string(), 2)]);
        assert_eq!(f[3].1, [(String::new(), 4)]);
    }
}


#[cfg(test)]
mod laid_kept {
    use super::*;

    #[test]
    fn a_text_laid_out_is_kept_while_layouts_use_it_and_let_go_once_one_does_not() {
        clear_lines();
        let lays = std::cell::Cell::new(0);
        let lay = |text: &str| { let mut out = Vec::new(); laid("said", text, 80, &mut out, |o| { lays.set(lays.get() + 1); o.push(Line::raw(text.to_string())); }); out };
        assert_eq!(lay("a"), vec![Line::raw("a")]);
        assert_eq!(lay("a").len(), 1, "used twice in one layout, laid out once");
        laid_done();
        lay("a");
        assert_eq!(lays.get(), 1, "the next layout finds it");
        laid_done();
        laid_done();
        lay("a");
        assert_eq!(lays.get(), 2, "a layout without it let it go");
    }

    #[test]
    fn background_black_by_default_and_transparent_leaves_the_terminal() {
        assert_eq!(super::background(crate::tui::Background::Black).map(|c| c.to_string()).as_deref(), Some("#000000"));
        assert_eq!(super::background(crate::tui::Background::Transparent), None);
    }

    #[test]
    fn a_table_of_long_cells_fits_its_width() {
        let long = "word ".repeat(150);
        let rows = vec![vec!["a".to_string(), "b".to_string()], vec!["x".to_string(), long]];
        assert!(table(&rows, 80).iter().all(|l| l.width() <= 80));
    }
}

#[test]
fn a_thread_line_turns_its_spinner_and_counts_its_running_time_as_it_is_drawn() {
    let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() - 75;
    let line = Line::from(vec![Span::raw(format!("{SPINNING} Bash")), Span::raw(format!("{SINCE}{at}"))]);
    let drawn = live(&line);
    assert!(SPIN.contains(&&drawn.spans[0].content[..3]), "{:?}", drawn.spans[0].content);
    assert_eq!(drawn.spans[1].content, format!("  {}", took(75)));
    let plain = Line::raw("nothing running");
    assert!(matches!(live(&plain), std::borrow::Cow::Borrowed(_)));
}

#[test]
fn a_long_thread_is_laid_out_from_a_question_asked_near_its_end() {
    let t = |kind: &str| Turn { kind: kind.into(), ..Default::default() };
    let turns = [t("asked"), t("said"), t("tool"), t("asked"), t("tool"), t("said"), t("tool")];
    let refs: Vec<&Turn> = turns.iter().collect();
    assert_eq!(unlaid(&refs, 10), 0, "short enough: all of it");
    assert_eq!(unlaid(&refs, 5), 3, "from the question at or after the cut");
    assert_eq!(unlaid(&refs, 2), 5, "no question that late: where the count says");
}
