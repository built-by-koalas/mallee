//! Drawing: Mallee's koala on the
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
use mallee::transcript::{self, Inline, fence_info, numbered, reply_image};
use crate::slash::{self, Item};
use crate::tui::{Detail, Output};
use crate::{App, Go, Hit, Overlay, grid};

const SPIN: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// The terminal's blue is 2.2 to 1 on black: this one where blue is words or the spinner.
const BLUE: Color = Color::Rgb(157, 184, 255);
/// An agent's colour for its name and what stands with it. Blue, magenta and red as terminals have them are
/// under 4.5 to 1 on a dark ground, and so is a light window's yellow on the picked row: the same hues lighter.
/// The mark keeps the terminal's own (mark_color).
pub fn color(agent: &str) -> Color {
    match mallee::icons::of(agent).ansi {
        3 => Color::Rgb(230, 210, 110),
        4 => BLUE,
        5 => Color::Rgb(240, 160, 240),
        9 => Color::Rgb(255, 156, 156),
        n => Color::Indexed(n),
    }
}
pub(super) fn mark_color(agent: &str) -> Color {
    Color::Indexed(mallee::icons::of(agent).ansi)
}
pub(super) fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}
pub(super) fn grey() -> Style {
    Style::new().fg(Color::Gray)
}
pub(super) fn branch() -> Style {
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
pub(super) const SPINNING: &str = "\u{E000}";
/// A span saying how long something runs, from the unix second after it: drawn in as the seconds go.
pub(super) const SINCE: char = '\u{E001}';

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
pub(super) fn put(frame: &mut Frame, x: u16, y: u16, w: u16, line: Line) {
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
pub(super) fn hit(app: &App, x: u16, y: u16, w: u16, h: u16, what: Hit) {
    app.hits.borrow_mut().push((Rect { x, y, width: w, height: h }, what));
}

pub(super) fn actions(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, items: &[(&str, Hit)]) {
    let mut at = x;
    for &(text, action) in items {
        let width = Line::from(text).width() as u16;
        if at + width > x + w { continue; }
        let style = match action {
            Hit::Stop => Style::new().fg(Color::Yellow),
            Hit::Submit => Style::new().fg(Color::Black).bg(accent()).bold(),
            Hit::Send | Hit::Terminal | Hit::PlanStart => Style::new().fg(accent()).bold(),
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
    // the screen's own wraps undone in a question about a folder: a line begun in lower case carries on the one above; one
    // indented further (a command, code) stays as it is
    // a blank line (or several) parts two paragraphs by one empty row
    let mut said: Vec<String> = Vec::new();
    let (mut literal, mut gap) = (false, false);
    // only in the questions about a folder, all prose: elsewhere a line can be a command's, and each stands as it came
    let prose = ["Accessing workspace:", "Folder access"].iter().any(|h| text.starts_with(h));
    // the margin a screen sets every line in by (codex's two columns), off first: what is indented past it is literal
    // (one indented line alone is a command, not a margin)
    let blanks = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let set_in: Vec<usize> = text.lines().skip(1).filter(|l| !l.trim().is_empty() && diff_row(l).is_none()).map(blanks).collect();
    let margin = set_in.iter().copied().min().unwrap_or(0);
    let margin = if margin >= 2 && set_in.len() >= 2 { margin } else { 0 };
    for raw in text.lines() {
        let raw = if blanks(raw) >= margin { &raw[margin..] } else { raw };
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
            Some(prev) if prose && !gap && !indented && !literal && l.starts_with(char::is_lowercase) => { prev.push(' '); prev.push_str(l); }
            _ => said.push(if indented { raw.trim_end().to_string() } else { l.to_string() }),
        }
        (literal, gap) = (indented, false);
    }
    said.iter().flat_map(|l| fit(l, w, "")).collect()
}

/// Begins a line drawn as small grey words, only on a card of a thread with no terminal.
const SMALL: char = '\u{2063}';

/// A request's folder and reason as such words; its folder is the one that counts, and another than the thread's is said.
fn small_fields(text: &str, of: &mallee::wired::Apart) -> String {
    // the text is never cut: what it says already isn't said again under it, but that the folder is another is
    let why = of.reason.as_deref().filter(|_| of.cut);
    let folder = of.folder.as_deref().filter(|at| !of.folder_said || *at != of.own);
    let mut text = text.to_string();
    let mut add = |line: String| text += &format!("\n{SMALL}{line}");
    if let Some(why) = why { add(mallee::wired::one_line_reason(why)); }
    if let Some(folder) = folder {
        add(format!("in {folder}{}", if folder == of.own { "" } else { ", not this thread's folder" }));
    }
    text
}

/// One line of a question in rows of `w`, each it carries on in begun with `turn`.
fn fit(whole: &str, w: usize, turn: &str) -> Vec<String> {
    let mut rows = Vec::new();
    // a numbered line of a diff (5 +    code) carries on under its code, not at the card's edge
    // (nor does a command under its first letter, the mark that it is our wrap just before)
    // (a line set in stays set in, never past a quarter of the width: what begins at the edge reads as a field)
    let hang = diff_row(whole).map_or_else(|| whole.chars().take_while(|c| *c == ' ').count(), |(n, _)| n).min(w / 4);
    let (mut line, mut lead) = (whole, String::new());
    loop {
        let room = w.saturating_sub(shown(&lead)).max(1);
        let cells = crate::compose::chars_at(line, room as u16).max(1);
        let Some((end, next)) = line.char_indices().nth(cells) else {
            rows.push(format!("{lead}{line}"));
            break;
        };
        let split = if next == ' ' { Some(end) } else { line[..end].rfind(' ').filter(|&i| i > 0) };
        rows.push(format!("{lead}{}", &line[..split.unwrap_or(end)]));
        line = &line[split.map_or(end, |i| i + 1)..];
        lead = format!("{}{turn}", " ".repeat(hang.saturating_sub(shown(turn))));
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

/// The ground a question is asked on, and the choice in hand on it.
pub(super) const ASKS: Color = Color::from_u32(0x2b1f10);
pub(super) const PICKED: Color = Color::from_u32(0x12302c);
const RECOMMENDED: &str = "  recommended";

/// The approval text, answers and click targets must wrap identically when measuring and drawing.
pub(super) fn question_body(q: &crate::Question, a: &crate::types::Asks, own: Option<String>, w: u16, notes: crate::tui::Notes, room: usize) -> Vec<(Line<'static>, Option<Hit>)> {
    let mut rows = Vec::new();
    let mut detail = Vec::new();
    let (mut after, mut longest) = (0, 0);
    let amber = Style::new().fg(Color::Yellow);
    let pick = q.pick.or_else(|| (!q.no_cursor.get()).then(|| (a.selected as usize).saturating_sub(1)));
    let ticks = q.ticks.as_ref().unwrap_or(&a.ticked);
    let own = own.and_then(|key| key.parse::<u64>().ok());
    let written = own.filter(|_| !ticks.is_empty() && q.words.as_ref().is_some_and(|w| !w.text.trim().is_empty()));
    // in an approval a row of our own making is told from a line of the command
    let turn = if crate::sub::leave(a) { "↪ " } else { "" };
    // (its agent's words have no hidden sign left in them: the mark is ours)
    let mut parts = if q.no_cursor.get() { a.text.split(SMALL).collect() } else { vec![a.text.as_str()] }.into_iter();
    let text = parts.next().unwrap_or_default();
    let marked = (q.no_cursor.get() || !turn.is_empty()).then(|| mallee::wired::marked(text));
    let asked = question_lines(&crate::sub::drawn(marked.as_deref().unwrap_or(text).trim_end()), usize::MAX);
    let small = parts.map(|p| (crate::sub::drawn(p.trim_end()), Some(grey())));
    for (line, said_small) in asked.into_iter().map(|l| (l, None)).chain(small) {
        // a diff's numbered lines in its colours, as the agent shows them
        let style = match diff_row(&line).map(|(_, sign)| sign) {
            Some('+') => Style::new().fg(Color::Green),
            Some('-') => Style::new().fg(Color::Red),
            Some(_) => Style::new(),
            None => Style::new().bold(),
        };
        let style = said_small.unwrap_or(style);
        for (i, part) in fit(&line, w as usize, turn).into_iter().enumerate() {
            rows.push((match part.split_once(turn).filter(|_| i > 0 && !turn.is_empty()) {
                Some((pad, rest)) => Line::from(vec![Span::styled(format!("{pad}{turn}"), dim()), Span::styled(rest.to_string(), style)]),
                None => Line::styled(part, style),
            }, None));
        }
    }
    rows.push((Line::default(), None));
    // the details stand beside their options only where every one fits there, else each under its own: one column for all,
    // never some at the right of the card and one at its left
    let together = a.options.iter().zip(&a.notes).enumerate().all(|(i, (option, note))| {
        let mark = if q.bare.get() { 2 } else { format!("  {}  ", i + 1).len() };
        let indent = mark + if ticks.get(i).is_some() || written == Some(i as u64 + 1) { 4 } else { 0 };
        let (option, advised) = mallee::transcript::recommended(option);
        let parts = question_lines(&crate::sub::drawn(option), (w as usize).saturating_sub(indent));
        let said = parts.last().map_or(0, |p| shown(p)) + if advised { RECOMMENDED.len() } else { 0 };
        note.is_empty() || parts.len() <= 1 && !note.contains('\n') && indent + said + 3 + shown(note) <= w as usize
    });
    for (i, option) in a.options.iter().enumerate() {
        let n = i as u64 + 1;
        let on = Some(i) == pick && (q.words.is_none() || crate::asks::takes_note(a));
        let tick = match if written == Some(n) { Some(&true) } else { ticks.get(i) } {
            Some(true) => Span::styled("[✔] ", Style::new().fg(Color::Green)),
            Some(false) => Span::styled("[ ] ", grey()),
            None => Span::raw(""),
        };
        let marker = if q.bare.get() { format!("{} ", if on { "❯" } else { " " }) } else { format!("{} {n}  ", if on { "❯" } else { " " }) };
        let indent = marker.chars().count() + tick.width();
        let (option, advised) = mallee::transcript::recommended(option);
        let mut parts = question_lines(&crate::sub::drawn(option), (w as usize).saturating_sub(indent));
        let said = parts.last().map_or(0, |p| shown(p)) + if advised { RECOMMENDED.len() } else { 0 };
        // its detail at the right of it where all of them fit so, else under it
        let beside = a.notes.get(i).filter(|note| notes == crate::tui::Notes::All && together && !note.is_empty());
        if parts.is_empty() { parts.push(String::new()); }
        let last = parts.len() - 1;
        for (j, part) in parts.into_iter().enumerate() {
            let mut spans = if j == 0 { vec![Span::styled(marker.clone(), if on { Style::new().fg(accent()).bold() } else { grey() }), tick.clone()] } else { vec![Span::raw(" ".repeat(indent))] };
            spans.push(Span::styled(part, if on { Style::new().bold() } else { Style::new() }));
            if j == last && advised { spans.push(Span::styled(RECOMMENDED, Style::new().fg(accent()))); }
            if let Some(note) = beside {
                spans.push(Span::raw(" ".repeat((w as usize) - indent - said - shown(note))));
                spans.push(Span::styled(note.clone(), grey()));
            }
            let line = Line::from(spans);
            rows.push((if on { filled(line, w as usize, PICKED) } else { line }, Some(Hit::Answer(n))));
        }
        if own == Some(n) && q.paused.is_some() {
            rows.push((Line::styled(cut("     Resume typed answer", w as usize), amber), Some(Hit::Answer(n))));
        }
        if let Some(note) = a.notes.get(i).filter(|_| beside.is_none()) {
            let parts = question_lines(&crate::sub::drawn(note), (w as usize).saturating_sub(indent));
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
    // (never at the cost of the row a focused detail keeps: the choices would move under the mouse)
    if q.air.get() > 1 && (longest == 0 || rows.len() + longest + a.options.len().saturating_sub(1) <= room) {
        // a blank row between the choices, where the screen has room for them
        for n in (2..=a.options.len() as u64).rev() {
            if let Some(at) = rows.iter().position(|(_, h)| *h == Some(Hit::Answer(n))) { rows.insert(at, (Line::default(), None)); }
        }
        if after > 0 { after += pick.unwrap_or(0).min(a.options.len() - 1); }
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
    // and one over what sends the answer
    if q.air.get() > 0 && rows.len() < room { rows.push((Line::default(), None)); }
    rows
}

/// How many of a question's rows its text takes, before the blank one over its choices.
pub(super) fn question_text(rows: &[(Line, Option<Hit>)]) -> usize {
    rows.iter().position(|(_, h)| h.is_some()).unwrap_or(rows.len()).saturating_sub(1)
}

pub(super) fn more_lines(n: usize) -> String { format!("{n} more line{}", if n == 1 { "" } else { "s" }) }

fn answer_rows(app: &App, w: u16) -> usize {
    written(app).map_or(0, |words| words.layout(w.saturating_sub(2) as usize).0.len().min(4))
}

/// What is written on a question's card: your own answer, else the message you were writing as it came.
fn written(app: &App) -> Option<&crate::compose::Composer> {
    app.question.words.as_ref().or(Some(&app.input).filter(|i| !i.text.is_empty() || app.box_has_keys()))
}

fn selected_count(q: &crate::Question, a: &crate::types::Asks, own: Option<String>) -> usize {
    let custom = own.filter(|_| q.words.as_ref().is_some_and(|w| !w.text.trim().is_empty()))
        .and_then(|k| k.parse::<usize>().ok());
    q.ticks.as_ref().unwrap_or(&a.ticked).iter().enumerate().filter(|(i, tick)| **tick || Some(i + 1) == custom).count()
}

/// Whether something is drawn over the thread (or the Inbox) at this width, all of it or a part: each thing that is, is
/// named here. What lies under it was not shown. (An overlay takes the question's place, a docked sidebar pushes it aside.)
pub(super) fn covered(app: &App, width: u16) -> bool {
    app.prefix || app.leader || app.jobs.is_some() || app.help.is_some() || app.layout_edit.is_some() || app.stop.is_some() || app.halting.is_some() || app.address.is_some()
        || app.tabs_listed() || crate::right::over(app) || left_over(app, width) || left_open(app, width) && (app.sidebar.menu.is_some() || app.sidebar.pick.is_some())
}

/// Keep the current step and the submit button visible while the options scroll.
/// The rows of the question in hand, and how many its text takes. One that takes no yes from here says why, over its
/// own terminal and its no: with the choices, so that it stays where the text scrolls.
fn question_laid(app: &App, a: &crate::types::Asks, w: u16, notes: crate::tui::Notes, room: usize) -> (Vec<(Line<'static>, Option<Hit>)>, usize) {
    let there = app.there();
    app.question.bare.set(there.is_some());
    let Some(no) = there else {
        // claude's plan over its question, in the words of its call: its file can be another by now. Only drawn, for the
        // question is known by what its screen says
        let plan = app.session.plan_question().flatten().map(|plan| crate::types::Asks { text: format!("{}\n\n{}", plan.trim(), a.text), ..a.clone() });
        // a request too long for its question, over a protocol: all of it, read by PgDn. Only drawn
        // ponytail: wrapped again at each frame, so cut at 200k characters
        let plan = app.session.state.whole.as_ref().map(|all| crate::types::Asks { text: format!("{}\n\n{}", mallee_driver::wire::clean(all, 200_000), a.text), ..a.clone() }).or(plan);
        // a command of a thread with no terminal, drawn as one; only drawn
        // an agent's words over its protocol, their long runs of spaces marked; a command drawn as one. Only drawn
        let wired = (plan.is_none() && mallee::wired::is(&app.session.pane())).then(|| {
            let of = mallee::wired::apart(&app.session.pane(), a);
            let text = match &of.command {
                Some((command, rest)) => {
                    let block = command.lines().map(|l| if l.trim().is_empty() { l.to_string() } else { format!("  {l}") }).collect::<Vec<_>>().join("\n");
                    let rest = small_fields(rest, &of);
                    format!("Run this command?\n\n{block}{}{rest}", if rest.is_empty() { "" } else { "\n\n" })
                }
                None => small_fields(&a.text, &of),
            };
            crate::types::Asks { text, ..a.clone() }
        });
        let trust = (app.session.runs() == "claude" && matches!(a.text.as_str(), "Trust this folder?" | "Trust this repository?") && !a.drawn.is_empty())
            .then(|| crate::types::Asks { text: a.drawn.clone(), ..a.clone() });
        let mut rows = question_body(&app.question, plan.as_ref().or(wired.as_ref()).or(trust.as_ref()).unwrap_or(a), app.session.own_key(), w, notes, room);
        let text = question_text(&rows);
        if plan.is_some() {
            let asked = question_text(&question_body(&app.question, a, app.session.own_key(), w, notes, room));
            for (line, _) in &mut rows[..text.saturating_sub(asked)] {
                line.style = line.style.remove_modifier(Modifier::BOLD);
                for span in &mut line.spans { span.style = span.style.remove_modifier(Modifier::BOLD); }
            }
        }
        return (rows, text);
    };
    let agent = &app.session.agent;
    let mut card = crate::types::Asks { options: vec!["Answer in Terminal".into()], notes: vec![app.keys.hint("ctrl-\\", &format!("opens {agent}'s own screen"))], own: String::new(), selected: 1, ..a.clone() };
    if no.is_some() { card.options.push("Don't run it".into()); }
    let mut rows = question_body(&app.question, &card, None, w, crate::tui::Notes::All, room);
    let text = question_text(&rows);
    let why = if app.session.plan_question() == Some(None) { format!("{agent}'s plan can't be read here yet. Open this thread in Terminal to answer.") } else { crate::asks::elsewhere(agent, a) };
    let why = fit(&why, w as usize, "").into_iter().map(|l| (Line::styled(l, Style::new().fg(Color::Yellow)), None));
    rows.splice(text + 1..text + 1, why.chain([(Line::default(), None)]).collect::<Vec<_>>());
    (rows, text)
}

fn question(app: &App, frame: &mut Frame, x: u16, mut y: u16, w: u16, n: u16, a: &crate::types::Asks) {
    if n == 0 || w == 0 { return; }
    let q = &app.question;
    // an agent with no terminal has no cursor of its own to stand on a choice
    q.no_cursor.set(mallee::wired::is(&app.session.pane()));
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
    let editing = answer_rows(app, w).min(bottom.saturating_sub(y + 2) as usize);
    let room = bottom.saturating_sub(y + 1) as usize - editing;
    let (mut rows, text) = question_laid(app, a, w, app.layout.questions.notes, room);
    let there = app.there();
    // one row too many: the blank one over the choices goes, never a line for a row that says one is missing
    if rows.len() == room + 1 { rows.remove(text); }
    // too long for the screen: its text goes by over the choices, which stay. Where they leave it no two rows, all goes by
    let win = room.saturating_sub(rows.len() - text);
    let pinned = rows.len() > room && win >= 2;
    let (win, max) = if pinned { (win, text - win) } else { (room, rows.len().saturating_sub(room)) };
    let was = covered(app, frame.area().width).then(|| (q.shown.borrow().clone(), q.read.get(), q.whole.get()));
    // read so far: as it is laid out now, and of this question
    let plan = app.session.plan_question().flatten();
    if q.shown.borrow().as_ref().is_none_or(|(pane, was, _)| *pane != app.session.pane() || !crate::asks::same_content(was, a)) || q.plan.borrow().as_deref() != plan {
        q.whole.set(false);
        q.read.set((w, 0));
        q.offset.set(0);
        if was.is_none() { q.up.set(None); }
    } else if !q.whole.get() && (q.read.get().0 != w || q.shown.borrow().as_ref().is_some_and(|(_, was, _)| was.text != a.text)) {
        // (its agent's window can wrap the same words anew: as many rows are not the same rows)
        q.read.set((w, 0));
        q.offset.set(0);
    }
    if was.is_none() {
        *q.plan.borrow_mut() = plan.map(String::from);
        if q.up.get().is_none() { q.up.set(Some(Instant::now())); }
    }
    q.page.set(if pinned { win - 1 } else { 4 });
    let mut skip = q.offset.get().min(max);
    // (0: nothing chosen, and nothing to send yet)
    let pick = q.pick.map_or(if there.is_some() { 1 } else if q.no_cursor.get() { 0 } else { a.selected.max(1) }, |i| i as u64 + 1);
    let on = |(_, h): &(_, Option<Hit>)| *h == Some(Hit::Answer(pick));
    if pinned {
        q.follow.set(false);
        q.offscreen.set(false);
    } else if let Some(first) = rows.iter().position(on) {
        if q.follow.replace(false) {
            let last = rows.iter().rposition(on).unwrap_or(first);
            skip = skip.max((last + 1).saturating_sub(room)).min(first);
        }
        q.offscreen.set(!(skip..skip + room).contains(&first));
    }
    q.offset.set(skip);
    q.overflow.set(max);
    *q.shown.borrow_mut() = Some((app.session.pane(), a.clone(), pick));
    let read = q.read.get().1;
    let read = if skip <= read { read.max((skip + win).min(text)) } else { read };
    q.read.set((w, read));
    if read >= text { q.whole.set(true); }
    if let Some((shown, read, whole)) = was {
        q.shown.replace(shown);
        q.read.set(read);
        q.whole.set(whole);
    }
    let left = text.saturating_sub(skip + win);
    if pinned {
        let choices = rows.split_off(text + 1);
        let key = |k, what| app.keys.questions.hint(&app.keys, k, what);
        use ratatui::crossterm::event::KeyCode;
        // in the place of the blank row over the choices
        let says = if left > 0 { Line::styled(cut(&format!("{} · {}", more_lines(left), key(KeyCode::PageDown, "shows all")), w as usize), Style::new().fg(Color::Yellow)) }
            else { Line::styled(cut(&format!("All {text} lines shown · {}", key(KeyCode::PageUp, "goes back")), w as usize), grey()) };
        rows = rows.drain(skip..skip + win).chain([(says, None)]).chain(choices).collect();
    } else { rows.drain(..skip); }
    for (i, (line, target)) in rows.into_iter().take(room).enumerate() {
        let row = y + i as u16;
        if let Some(t) = target { hit(app, x, row, w, 1, t); }
        put(frame, x, row, w, line);
    }
    let row = bottom - 1;
    if let Some(words) = written(app) && editing > 0 && w > 2 {
        let (mine, keys) = (q.words.is_none(), q.words.is_some() || app.box_has_keys());
        let (lines, (r, c)) = words.rows_at((w - 2) as usize);
        let first = (r + 1).saturating_sub(editing);
        let top = row - editing as u16;
        put(frame, x, top, 2, Line::styled(if mine { "❯ " } else { "› " }, if keys { Style::new().fg(accent()) } else { dim() }));
        for (i, (start, line)) in lines.into_iter().skip(first).take(editing).enumerate() {
            hit(app, x + 2, top + i as u16, w - 2, 1, Hit::AnswerText(start, line.chars().count()));
            put(frame, x + 2, top + i as u16, w - 2, Line::styled(line, if keys { Style::new() } else { dim() }));
        }
        if keys && app.left_at.is_none() && (app.on_agent || app.review.is_none()) {
            frame.set_cursor_position((x + 2 + c as u16, top + (r - first) as u16));
        }
    }
    let count = selected_count(q, a, app.session.own_key());
    let refuses = there.is_some_and(|no| no.is_some()) && pick == 2;
    let choose = if q.sending { "Sending…".into() }
        else if refuses { "Don't run it".into() }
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
        // (not on which machine, nor a sub's name: those are known a moment later, and the button would grow under a click meant for
        // the one beside it. The card's first row says them)
        else { format!(" {}Send to {} ", if app.box_has_keys() { "" } else { "Enter " }, if app.is_koala() { "koala" } else { app.session.runs() }) };
    let label = if crate::asks::terminal_write_in(a, app.session.runs()) { "Write in Terminal" } else { "Answer in Terminal" };
    let terminal = if w >= 42 { app.keys.button(label, "ctrl-\\") } else { "Terminal".into() };
    let mut items = vec![(choose.as_str(), Hit::Submit)];
    if q.words.is_some() { items.push(("Back", Hit::AnswerBack)); }
    else if !q.sending && notes { items.push((if q.paused.is_some() { "Resume note" } else { "Add note" }, Hit::AddNote)); }
    else if !q.sending && q.edited_checks(a) { items.push(("Reset", Hit::ResetChecks)); }
    if there.is_some() { items.truncate(usize::from(refuses)); }
    else if pick == 0 && q.words.is_none() && a.ticked.is_empty() { items.remove(0); }
    // (a thread with no terminal has no screen it would lead to)
    if !mallee::wired::is(&app.session.pane()) { items.push((&terminal, Hit::Leader('o'))); }
    actions(app, frame, x, row, w, &items);
    let send = items.first().filter(|(_, h)| *h == Hit::Submit).map(|(text, _)| Rect::new(x, row, shown(text) as u16, 1));
    q.send.set(send.map(|now| match q.send.get() {
        Some((was, at)) if (was.x, was.y) == (now.x, now.y) && now.width <= was.width + 2 => (now, at),
        _ => (now, std::time::Instant::now()),
    }));
    let used = items.iter().map(|(s, _)| shown(s) + 2).sum::<usize>();
    if max > 0 {
        let range = format!("{}–{} / {}", skip + 1, skip + win, max + win);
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
    let modes = &app.modes.rows;
    let top = (bottom as usize).saturating_sub(modes.len()) as u16;
    wipe(frame, top.saturating_sub(1), bottom + 1);
    let what = if app.session.agent == "pi" { "  its thinking" } else { "  its modes" };
    let mut head = logo(&app.session.agent);
    head.extend([Span::styled(app.session.agent.clone(), Style::new().fg(color(&app.session.agent)).bold()), Span::styled(what, HOME_META)]);
    put(frame, x, top, w, Line::from(head));
    let width = modes.iter().map(|(m, _)| m.len()).max().unwrap_or(0) + 3;
    let first = (app.modes.pick + 1).saturating_sub(bottom as usize);
    for (i, (m, does)) in modes.iter().enumerate().skip(first).take(bottom as usize) {
        let on = i == app.modes.pick;
        let y = top + 1 + (i - first) as u16;
        let mut line = vec![
            Span::styled(if i + 1 == modes.len() { "└─ " } else { "├─ " }, branch()),
            Span::styled(if on { "› " } else { "  " }, Style::new().fg(color(&app.session.agent))),
            Span::styled(format!("{m:<width$}"), if on { Style::new().fg(mode_color(m)).bold() } else { Style::new().fg(mode_color(m)) }),
            Span::styled(does.to_string(), HOME_META),
        ];
        if *m == app.modes.current {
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
    let choices = app.modes.rows.iter().enumerate().map(|(i, (mode, _))| {
        if i == app.modes.pick { Line::styled(format!("› {mode} "), HOME_TEXT.bold().bg(HOME_SELECTED)) }
        else { Line::styled(format!("  {mode} "), HOME_META) }
    }).collect();
    choice_row(app, frame, row, choices, app.modes.pick, Hit::ModeRow);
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

/// The mode, first in `controls`, goes when they have no `room` with it.
fn mode_gives_way(spans: &mut Vec<Span<'static>>, mode_w: &mut u16, room: u16) {
    if *mode_w > 0 && spans.iter().map(Span::width).sum::<usize>() > room as usize {
        spans.drain(..2);
        *mode_w = 0;
    }
}

/// The clear cell after a sign: Ghostty stretches a sign over a plain space, up to the name, not over a no-break one.
pub(crate) const CLEAR: &str = "\u{a0}";

fn logo(agent: &str) -> Vec<Span<'static>> {
    if !crate::mux::AGENTS.contains(&agent) { return vec![]; }
    vec![agent_mark(agent), Span::raw(CLEAR)]
}

/// An agent's logo with its state right beside it, as in the sidebar; a one-cell sign keeps a space between.
fn with_state(agent: &str, state: &str) -> Vec<Span<'static>> {
    let logo = agent_mark(agent);
    let gap = " ".repeat(2usize.saturating_sub(logo.width()));
    vec![logo, Span::raw(gap), crate::sidebar::inbox_mark(state), Span::raw(" ")]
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
        .enumerate()
        .map(|(i, q)| {
            Line::from(vec![
                Span::styled("( ", Style::new().fg(Color::Indexed(240))),
                Span::styled(if app.to_be_read_first(q) { format!("waits, written for {}  ", q.to) } else { "waits  ".into() }, dim()),
                Span::styled(q.words.clone(), grey().add_modifier(Modifier::ITALIC)),
                Span::styled(if i == 0 && app.queue_waits_for_you() { format!("  {} · ⌥↑ ", app.keys.hint("enter", if app.to_be_read_first(q) { "takes it back" } else { "sends" })) } else { "  ⌥↑ ".into() }, dim()),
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
// ponytail: a table of families, 200k where none matches, for agents that don't say it themselves (`Session::holds`).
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

/// What the agent holds of its context: tokens used, of how many (0: not known), and what the conversation cost.
pub fn memory(app: &App) -> Option<(u64, u64, f64)> {
    let last = app.session.live.values().map(|t| &**t).rev().find_map(|t| t.usage.as_ref())?;
    let mut cost = 0.0;
    if app.layout.thread().turn_stats {
        let mut seen = std::collections::HashSet::new();
        for u in app.session.live.values().map(|t| &**t).rev().filter_map(|t| t.usage.as_ref()) {
            if u.message.is_empty() || seen.insert(&u.message) { cost += u.cost; }
        }
    }
    // (pi's own count, where its extension says it: nothing while pi doesn't know)
    if let Some((held, most)) = app.session.full { return (held > 0).then_some((held, most, cost)); }
    let model = if last.model.is_empty() { app.session.model.as_str() } else { last.model.as_str() };
    // (opencode runs models of every maker: none is guessed at)
    let guess = || if app.session.agent == "opencode" { 0 } else { window(model) };
    Some((last.input + last.cache_read + last.cache_write + last.out, app.session.holds(last).unwrap_or_else(guess), cost))
}

/// Memory at the right of an answer's header: a dial filling as the context does, amber near full.
fn dial(used: u64, of: u64, cost: f64) -> Vec<Span<'static>> {
    // The model family gives only an estimate. A larger count disproves it.
    if used > of || of == 0 {
        let mut text = format!("{used} tokens{}", if of == 0 { " · size not known" } else { "" });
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

fn inline(l: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    transcript::inline(l, |part, kind, bold| {
        let style = if bold { base.bold() } else { base };
        match kind {
            Inline::Text => spans.extend(math(part, style)),
            Inline::Italic => spans.extend(math(part, style.italic())),
            Inline::Link => spans.push(Span::styled(part.to_string(), style.underlined())),
            Inline::Code => {
                let code = if link(part).is_some() { Style::new().fg(LINK).underlined() } else { Style::new().fg(Color::Magenta) };
                spans.push(Span::styled(part.to_string(), if bold { code.bold() } else { code }));
            }
        }
    });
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

thread_local! { static LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub fn use_theme(theme: crate::tui::Theme) {
    LIGHT.set(theme == crate::tui::Theme::Light);
}

/// A colour as red, green and blue, the terminal's sixteen as xterm has them; None for its own.
pub(super) fn channels(c: Color) -> Option<[u8; 3]> {
    const ANSI: [[u8; 3]; 16] = [[0, 0, 0], [205, 0, 0], [0, 205, 0], [205, 205, 0], [0, 0, 238], [205, 0, 205], [0, 205, 205], [229, 229, 229],
        [127, 127, 127], [255, 0, 0], [0, 255, 0], [255, 255, 0], [92, 92, 255], [255, 0, 255], [0, 255, 255], [255, 255, 255]];
    use Color::*;
    let n = match c {
        Rgb(r, g, b) => return Some([r, g, b]),
        Reset => return None,
        Indexed(n) => n,
        Black => 0, Red => 1, Green => 2, Yellow => 3, Blue => 4, Magenta => 5, Cyan => 6, Gray => 7,
        DarkGray => 8, LightRed => 9, LightGreen => 10, LightYellow => 11, LightBlue => 12, LightMagenta => 13, LightCyan => 14, White => 15,
    };
    Some(match n {
        0..=15 => ANSI[usize::from(n)],
        16..=231 => [(n - 16) / 36, (n - 16) / 6 % 6, (n - 16) % 6].map(|v| if v == 0 { 0 } else { 55 + 40 * v }),
        _ => [8 + (n - 232) * 10; 3],
    })
}

pub(super) fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let light = |c: [u8; 3]| {
        let [r, g, b] = c.map(|v| {
            let c = f64::from(v) / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// A dark ground as a light one of the same hue.
fn lit_ground(c: [u8; 3]) -> [u8; 3] {
    let [lo, hi] = [c.iter().min(), c.iter().max()].map(|v| i32::from(*v.unwrap_or(&0)));
    let l = (lo + hi) / 2;
    if l >= 128 { return c; }
    c.map(|v| (i32::from(v) + 255 - l / 2 - l).clamp(0, 255) as u8)
}

/// Words on a light ground: light greys turned dark, then anything under 4.5 to 1 darkened, its hue kept.
fn lit_ink(mut c: [u8; 3], ground: [u8; 3]) -> [u8; 3] {
    let [lo, hi] = [c.iter().min(), c.iter().max()].map(|v| *v.unwrap_or(&0));
    if hi - lo <= 24 && lo >= 128 { c = c.map(|v| 255 - v); }
    let darker = contrast([0; 3], ground) >= contrast([255; 3], ground);
    while contrast(c, ground) < 4.5 && c != [if darker { 0 } else { 255 }; 3] {
        c = c.map(|v| if darker { (u16::from(v) * 9 / 10) as u8 } else { v + (255 - v).div_ceil(10) });
    }
    c
}

/// What marks a picture's cells for `lit`: an underline colour (nothing is underlined), taken off again there.
pub const PICTURE: Color = Color::Rgb(1, 2, 3);

/// `background` behind every cell with no ground of its own. A picture's is made light here under `theme
/// light`: `lit` leaves its cells alone, and they would stand in a black box.
pub fn fill_ground(buf: &mut ratatui::buffer::Buffer, bg: Color) {
    let under = match channels(bg).filter(|_| LIGHT.get()).map(lit_ground) {
        Some([r, g, b]) => Color::Rgb(r, g, b),
        None => bg,
    };
    for cell in &mut buf.content {
        if cell.bg == Color::Reset { cell.set_bg(if cell.underline_color == PICTURE { under } else { bg }); }
    }
}

/// `theme light`: what was drawn for a dark terminal, made for a light one, once over the finished frame.
pub fn lit(buf: &mut ratatui::buffer::Buffer) {
    let light = LIGHT.get();
    for cell in &mut buf.content {
        // a picture is left as it is, in both themes without its mark
        if cell.underline_color == PICTURE { cell.underline_color = Color::Reset; continue; }
        if !light { continue; }
        let ground = channels(cell.bg).map(lit_ground);
        if let Some([r, g, b]) = ground { cell.set_bg(Color::Rgb(r, g, b)); }
        // (a kitty placeholder's colour is the picture's number)
        if cell.symbol().starts_with('\u{10EEEE}') { continue; }
        // the terminal's own words stay on the terminal's own ground
        let ink = channels(cell.fg).or_else(|| ground.map(|_| [30; 3]));
        if let Some(ink) = ink {
            let [r, g, b] = lit_ink(ink, ground.unwrap_or([255; 3]));
            cell.set_fg(Color::Rgb(r, g, b));
        }
    }
}

/// The same for what tmux draws: the colours mallee gives it, in a style or a whole tab format.
pub fn lit_tmux(theme: crate::tui::Theme, said: &str) -> String {
    if theme == crate::tui::Theme::Dark { return said.into(); }
    if let Some((r, g, b)) = mallee::look::rgb(said) {
        let [r, g, b] = lit_ink([r, g, b], [255; 3]);
        return format!("#{r:02x}{g:02x}{b:02x}");
    }
    // (in this order: none of them becomes one that is changed after it)
    [("#000000", "#ffffff"), ("#181E25", "#e5ebf2"), ("#181e25", "#e5ebf2"), ("#2a343f", "#dde3ea"), ("#35414d", "#cfd8e2"),
        ("colour255", "colour235"), ("colour250", "colour238"), ("colour240", "colour250"), ("colour246", "colour241"),
        ("colour117", "colour25"), ("colour220", "colour94"), ("colour203", "colour160"), ("colour114", "colour22")]
        .iter().fold(said.to_owned(), |s, (dark, light)| s.replace(dark, light))
}

pub fn use_accent(hex: &str) {
    clear_lines();
    ACCENT.set(mallee::look::rgb(hex).map(|(r, g, b)| Color::Rgb(r, g, b)).unwrap_or(Color::Cyan));
}

pub(super) fn accent() -> Color { ACCENT.get() }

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
pub(super) const MENU_BG: Color = Color::from_u32(0x232c35);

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
pub(super) const YOURS: Color = Color::from_u32(0x2a2a2c);
/// The space a code row starts with inside its panel.
const PAD: &str = "  ";
/// Marks a row that hangs a column into the gutter (never a modifier anything is drawn with).
const HANGS: Modifier = Modifier::RAPID_BLINK;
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
pub(super) struct Content<'a> {
    chat: bool,
    thread: &'a crate::tui::Thread,
    copy: &'a str,
    /// The rows go through `guttered`, which gives a diff's sign the column it hangs in.
    hang: bool,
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

pub(crate) fn laid(kind: &'static str, text: &str, width: usize, out: &mut Vec<Line<'static>>, lay: impl FnOnce(&mut Vec<Line<'static>>)) {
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

pub(super) fn reply_lines(style: Content<'_>, text: &str, width: usize, out: &mut Vec<Line<'static>>) {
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

fn said_lines(style: Content<'_>, text: &str, width: usize, out: &mut Vec<Line<'static>>) {
    let code = Style::new().fg(Color::Gray);
    let block = width;
    // prose, tables and code fill the column (as /width sets it)
    let prose = width;
    let mut fence = String::new();
    let (mut pad, mut hangs) = ("", false);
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
            // a block under a step keeps its pad (the step takes it off again, see `flat`); a reply's stands on the words
            let literal = named.contains(" · ");
            hangs = style.hang && !literal && matches!(lang.split_whitespace().next(), Some("diff" | "patch"));
            pad = if literal { PAD } else if hangs { " " } else { "" };
            // a panel, as Zed draws a code block: a head row (the file and its lines, its language, how to copy it), the code under it
            if !fence.is_empty() {
                let head = Style::new().bg(PANEL_HEAD);
                let mut spans = vec![Span::styled(pad, if hangs { head.add_modifier(HANGS) } else { head })];
                if !path.is_empty() {
                    let linked = link(&path).is_some();
                    spans.push(Span::styled(path, if linked { head.fg(LINK).underlined() } else { head.fg(Color::Gray) }));
                    spans.push(Span::styled(format!("  {lines_said}"), dim().bg(PANEL_HEAD)));
                }
                let right = if style.copy.is_empty() { lang.clone() } else { format!("{}   {} copy", lang, style.copy) };
                let used: usize = spans.iter().map(|s| s.width()).sum();
                spans.push(Span::styled(" ".repeat((block + usize::from(hangs)).saturating_sub(used + right.chars().count())), head));
                spans.push(Span::styled(lang.clone(), dim().bg(PANEL_HEAD)));
                if !style.copy.is_empty() {
                    spans.push(Span::styled("   ", head));
                    spans.push(Span::styled(format!("{} ", style.copy), Style::new().bold().bg(PANEL_HEAD)));
                    spans.push(Span::styled("copy", dim().bg(PANEL_HEAD)));
                }
                out.push(one_row(spans, block + usize::from(hangs)));
                lang = lang.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
            } else {
                let panel = Style::new().bg(PANEL);
                out.push(Line::from(Span::styled(" ".repeat(block + usize::from(hangs)), if hangs { panel.add_modifier(HANGS) } else { panel })));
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
            let wide = block + usize::from(hangs);
            // (a padded block keeps as much clear at its right; a reply's code runs to the edge)
            for (k, part) in rows_of(coloured, wide.saturating_sub(2 * pad.len() + hang + gutter).max(8)).into_iter().enumerate() {
                // a diff's sign is the pad's place: it hangs, and the text stands on the words' column
                let mut spans = vec![Span::styled(if hangs { "" } else { pad }, if hangs { panel.add_modifier(HANGS) } else { panel })];
                if let Some(n) = shown {
                    let said = if k == 0 { n.to_string() } else { String::new() };
                    spans.push(Span::styled(format!("{said:>w$}  ", w = gutter - 2), dim().bg(PANEL)));
                }
                if k > 0 {
                    spans.push(Span::styled(" ".repeat(hang), panel));
                }
                spans.extend(part.into_iter().map(|s| s.patch_style(panel)));
                let used: usize = spans.iter().map(|s| s.width()).sum();
                spans.push(Span::styled(" ".repeat(wide.saturating_sub(used)), panel));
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

/// A list item wrapped to `width` by words, its later rows starting under its text, not under its bullet.
/// An empty span closing a row that a paragraph goes on from (drawn as nothing): copied, the rows are
/// one paragraph again.
const WRAPPED: Style = Style::new().fg(Color::Indexed(16));
/// What plain() ends such a row with, for nav::clean to join it to the next.
pub const SOFT: char = '\u{2060}';

pub(super) fn hang(mark: Span<'static>, body: Vec<Span<'static>>, width: usize, out: &mut Vec<Line<'static>>) {
    let indent = mark.width();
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
        let n = Span::raw(w.content.trim_end()).width();
        if used > 0 && used + n > room {
            row.push(Span::styled("", WRAPPED));
            out.push(Line::from(std::mem::replace(&mut row, vec![Span::raw(" ".repeat(indent))])));
            used = 0;
        }
        used += w.width();
        row.push(w);
    }
    out.push(Line::from(row));
}

/// Spans cut into rows of at most `width` columns (a wide character where one has room for no more), each span's style kept.
pub(super) fn rows_of(spans: Vec<Span<'static>>, width: usize) -> Vec<Vec<Span<'static>>> {
    let width = width.max(1);
    let mut rows = vec![Vec::new()];
    let mut used = 0;
    for s in spans {
        let mut rest: &str = &s.content;
        while !rest.is_empty() {
            if used >= width {
                rows.push(Vec::new());
                used = 0;
            }
            let count = crate::compose::chars_at(rest, (width - used) as u16);
            if count == 0 && used > 0 {
                used = width;
                continue;
            }
            let take = rest.char_indices().nth(count.max(1)).map_or(rest.len(), |(i, _)| i);
            used += Span::raw(&rest[..take]).width();
            rows.last_mut().unwrap().push(Span::styled(rest[..take].to_string(), s.style));
            rest = &rest[take..];
        }
    }
    rows
}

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
    let mut out = Vec::new();
    transcript::code(line, lang, |s, token| {
        use transcript::Token;
        let style = match token {
            Token::Plain => Style::new(),
            Token::Keyword => Style::new().fg(Color::Magenta),
            Token::String => Style::new().fg(Color::Green),
            Token::Number => Style::new().fg(Color::Yellow),
            Token::Call => Style::new().fg(Color::Blue),
            Token::Comment => Style::new().fg(Color::DarkGray).add_modifier(Modifier::ITALIC),
        };
        out.push(Span::styled(s, style));
    });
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
pub(super) fn wrap(text: &str, w: usize) -> Vec<String> {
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
pub(crate) fn one_row(spans: Vec<Span<'static>>, width: usize) -> Line<'static> {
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
    let transcript::ToolCounts { kinds, add, del, failed, thought, edits } = transcript::tool_counts(steps);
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
    for (key, n) in &kinds {
        if matches!(key.as_str(), "rejected" | "interrupted" | "unconfirmed") {
            said(format!("{n} {key}"), Style::new().fg(Color::Yellow), &mut parts);
        }
    }
    if thought {
        said("∴ thought".into(), grey(), &mut parts);
    }
    for (key, n) in &kinds {
        let text = match key.as_str() {
            "read" => format!("≡ {n} read"),
            // files only written (made whole) say so; any edited among them, edited
            "edited" => format!("✎ {n} {}", if edits { "edited" } else { "wrote" }),
            "ran" => format!("$ {n} ran"),
            "rejected" | "interrupted" | "unconfirmed" => continue,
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
    // your picture where the terminal can draw it, else ❯; a block at the right is yours without one:
    // its sign is empty, there for what finds where each of you speaks (nav)
    if style.chat { out.push(Line::raw(MARKED)); } else {
        out.push(match crate::review::mark("you") {
            Some(m) => Line::from(Span::styled(format!("{}{MARKED}", m.content), m.style)),
            None => Line::from(Span::styled(YOU, home_key())),
        });
    }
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
            spans.push(Span::styled(row, if style.chat { on } else { on.bold() }));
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
    Span::styled(mallee::icons::of(who).mark, Style::new().fg(mark_color(who)).bold())
}

/// The agent's line: its logo and name, then what is known of its agent, its machine and when it began.
/// `here`: of the agent the thread is with now, not one it was handed over from. `at`: "" for now.
fn header(app: &App, who: &str, here: bool, at: &str, previous: &std::cell::Cell<Option<i64>>) -> Line<'static> {
    let m = agent_mark(if app.is_koala() && here { "mallee" } else { who });
    let name = if !here { who } else if who == app.session.agent { app.agent_name() } else { app.running_name() };
    let began = crate::types::seconds(at);
    // its machine, where the turn is known to be this pane's: begun since it runs, or since mallee follows it
    let place = app.thread_pane().filter(|p| here && (at.is_empty() || began.is_some_and(|t| t + 5 >= p.since.map_or(app.followed.1, |s| s as i64))));
    let mut spans = vec![Span::styled(format!("{}{MARKED}", m.content), m.style), Span::styled(name.to_owned(), HOME_TEXT.bold())];
    let began = began.filter(|&time| !app.layout.new_layout || previous.replace(Some(time)).is_none_or(|last| time.saturating_sub(last) >= 300));
    let meta = [((name != who).then(|| who.to_owned()), dim()), (place.map(|p| mallee::places::host_label(&p.machine)), PLACE), (began.map(clock), dim())];
    for (word, style) in meta {
        let Some(word) = word else { continue };
        spans.push(Span::styled(if spans.len() == 2 { "  " } else { " · " }, PLACE));
        spans.push(Span::styled(word, style));
    }
    Line::from(spans)
}

/// dim(), but told from the rest of an agent's line: its machine, known only once the panes are read.
pub const PLACE: Style = Style::new().fg(Color::DarkGray).remove_modifier(Modifier::HIDDEN);

/// What you said is marked in the gutter by this; an answer by its agent's sign (header).
const YOU: &str = "❯\u{2060}";
/// Ends a mark: a sign alone on its line goes into the gutter of the line after it.
const MARKED: &str = "\u{2060}";
/// The gutter the marks are in, before every line of the thread.
pub const GUTTER: usize = 3;

/// The marks put in the gutter, and every other line moved past it.
fn guttered(out: Vec<Line<'static>>, roles: bool, inline_user: bool) -> Vec<Line<'static>> {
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
            if shown.is_empty() {
                mark = Some(Span::raw(format!("{MARKED}{}", " ".repeat(pad))));
                continue;
            }
            let icon = Span::styled(format!("{shown}{}", " ".repeat(pad)), s.style);
            if roles && !(inline_user && l.spans.is_empty()) {
                if l.spans.is_empty() { l.spans.push(Span::styled("You", home_key().bold())); }
                l.spans.insert(0, icon);
                done.push(l);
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
        let mut lead = match (&mark, blank(&l)) {
            (Some(_), false) => mark.take().unwrap_or_default(),
            _ => Span::raw(" ".repeat(GUTTER)),
        };
        // ponytail: vim's selection counts GUTTER columns, one off on a diff's rows; a per-row gutter when that bites
        if l.spans.first().is_some_and(|s| s.style.add_modifier.contains(HANGS)) && let Some(less) = lead.content.strip_suffix(' ') {
            lead.content = less.to_string().into();
            l.spans[0].style.add_modifier.remove(HANGS);
        }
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
    let style = Content { chat: !app.layout.new_layout && app.layout.mode == crate::tui::Mode::Chat, thread, copy: &copy, hang: false };
    // A conversation taken up again after a switch has its earlier turns
    // already shown above the band: only what it wrote since is its own here.
    let fresh = |t: &&Turn| app.session.live_from.is_none_or(|from| crate::types::seconds(&t.at).is_none_or(|at| at >= from));
    let mut turns: Vec<&Turn> = app.session.before.iter().chain(app.session.live.values().map(|t| &**t).filter(fresh)).collect();
    let mut who = turns.iter().find(|t| t.kind == "switch").map_or(app.session.agent.clone(), |t| t.from.clone());
    // (after the last switch it is the one that runs: the other one takes over only with what is said next)
    let taken = app.session.before.iter().rev().find(|t| t.kind == "switch").filter(|_| app.session.runs() != app.session.agent);
    let after = |t: &Turn| if taken.is_some_and(|l| std::ptr::eq(l, t)) { app.session.runs().to_string() } else { t.to.clone() };
    let width = (app.reading as usize).saturating_sub(GUTTER);
    // blocks and cards take the page; words stop where a line still reads well
    let prose = width.min(READING as usize);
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
            let mut trail = vec![Span::styled(format!("{} ", app.session.agent), dim()), Span::styled("›  ", dim()), agent_mark(&app.session.agent), Span::styled(format!("{CLEAR}{}", t.from), Style::new().fg(accent()).bold()), Span::styled(format!("  {}", t.text), grey())];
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
        if let Some(s) = turns[..unlaid].iter().rev().find(|t| t.kind == "switch") { who = after(s); }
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
    let mut began = String::new();
    // steps run on one under another; a blank row parts them from what is said
    let stepped = std::cell::Cell::new(false);
    // mallee's handoff was the last thing said: the agent reading its file is mallee's doing, not shown
    let mut handed = false;
    // returns whether it drew the steps of the turn at work, on one line
    // a block of steps: each on a line of its own while unfolded, else counted on one, as design AA1 has it
    let keys = std::cell::RefCell::new(Vec::new());
    let flush = |folded: &mut Vec<&Turn>, out: &mut Vec<Line<'static>>| {
        if folded.is_empty() {
            return;
        }
        if !stepped.replace(true) { out.push(Line::default()); }
        let key = format!("{}|{}", folded[0].at, folded[0].n);
        if app.opened_folds.contains(&key) {
            // opened alone: its count over it, ⌄ to close it, each step and thought under it
            let mut head = one_row(counted(folded), width.saturating_sub(2)).spans;
            head.extend([Span::styled(OPENED, dim()), Span::styled("", KEYED)]);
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
            // one step alone says itself: a count of one says less
            let alone = folded.first().filter(|t| folded.len() == 1 && matches!(t.kind.as_str(), "tool" | "did"));
            let mut spans = one_row(alone.map_or_else(|| counted(folded), |t| flat(step_row(t)).spans), width.saturating_sub(2)).spans;
            spans.extend([Span::styled(FOLD, dim()), Span::styled("", KEYED)]);
            out.push(Line::from(spans));
            keys.borrow_mut().push(key);
        }
        folded.clear();
    };
    // whether the answer being laid out is the agent's the thread is with now, not one's it was handed over from
    let here = std::cell::Cell::new(true);
    // an answer ends: its header says who and on what, a line under it how long it took
    // an answer's usage, each reply's latest (claude says a reply's so far, again and again): (reply, out, cost)
    let mut spent: Vec<(String, u64, f64)> = Vec::new();
    let previous = std::cell::Cell::new(None);
    let close = |out: &mut Vec<Line<'static>>, head: &mut Option<usize>, who: &str, model: &str, elapsed: Option<i64>, began: &str, spent: &mut Vec<(String, u64, f64)>, steps: &mut usize, done: bool| {
        let took_steps = std::mem::take(steps);
        let Some(h) = head.take() else { return };
        if h + 1 == out.len() && !thread.turn_stats {
            out.pop();
            spent.clear();
            return;
        }
        out[h] = header(app, who, here.get(), began, &previous);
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
    let subs = if sub.is_none() { crate::sub::found(&turns, &app.running_subs()) } else { Vec::new() };
    let block = |due: &mut Vec<&crate::sub::Sub>, out: &mut Vec<Line<'static>>| {
        if !due.is_empty() { crate::subs::block(app, style, &std::mem::take(due), width, &mut crate::subs::Page { out, keys: &mut keys.borrow_mut() }); }
    };
    // started, and drawn once the steps they were started among are
    // a question open in one: its card is drawn last, under the reply being written, and so stands still over the message
    // box while the agent works. A card that climbs gets clicks meant for another row of it
    let open = |s: &crate::sub::Sub| !s.compared && s.live.as_ref().is_some_and(|(_, t)| t.as_ref().is_some_and(|t| t.question.is_some()));
    // On a canvas one card stands at a time: of the one asked first, or the one Tab or a click brought. The others have
    // their one line where they were started; under the thread's own question they all do.
    let canvas = app.canvas_on() && sub.is_none();
    let of = |s: &crate::sub::Sub| s.live.as_ref().and_then(|(p, t)| Some((p.id.clone(), t.as_ref()?.question.as_ref()?.key())));
    if canvas {
        let asking: Vec<(String, u64)> = subs.iter().filter(|s| open(s)).filter_map(of).collect();
        let mut order = app.asked_order.borrow_mut();
        // by when each was asked: a new question of the same sub goes to the back, or one that asks a lot holds up the rest
        order.retain(|o| asking.contains(o));
        for a in asking { if !order.contains(&a) { order.push(a); } }
    }
    let in_hand = canvas.then(|| {
        let order = app.asked_order.borrow();
        let at = app.sub_card.as_ref().and_then(|on| order.iter().position(|o| o.0 == on.0)).unwrap_or(0);
        order.get(at).map(|o| o.0.clone())
    }).flatten();
    let below = |s: &crate::sub::Sub| -> Line<'static> { Line::from(vec![Span::styled("◆ ", Style::new().fg(Color::Yellow)), Span::styled(s.name.clone(), Style::new().bold()), Span::styled(format!("  {}  asks, below", s.agent), grey())]) };
    let mut due: Vec<&crate::sub::Sub> = Vec::new();
    let last_at = turns.len();
    let handed_at = turns.iter().rposition(|t| t.kind == "switch");
    for (at, t) in turns.into_iter().enumerate() {
        charge(&t.kind, &mut since);
        if !due.is_empty() && !matches!(t.kind.as_str(), "tool" | "did" | "thought" | "took") {
            flush(&mut folded, &mut out);
            block(&mut due, &mut out);
            stepped.set(false);
        }
        due.extend(subs.iter().filter(|s| s.at == at && !open(s)));
        if canvas { for s in subs.iter().filter(|s| s.at == at && open(s)) { out.extend([Line::default(), below(s)]); } }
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
            close(&mut out, &mut head, &who, &model, elapsed.take(), &began, &mut spent, &mut steps, true);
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
                here.set(who == app.session.runs() && handed_at.is_none_or(|i| at > i));
                began.clone_from(&t.at);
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
        let step = matches!(t.kind.as_str(), "tool" | "did" | "thought");
        if stepped.replace(step) != step && t.kind != "answer" { out.push(Line::default()); }
        match t.kind.as_str() {
            "asked" if (!app.session.handed.is_empty() && t.text == app.session.handed) || is_handoff(&t.text) => {
                handed = true;
                // only what was said with it: the handoff itself is the rule above
                if let Some(said) = crate::handoff::said(&t.text) {
                    out.push(Line::default());
                    yours(style, said, width, &mut out);
                }
            }
            // a subagent it sent: a card, its steps live while it works, one line once done
            "sub" => {
                crate::subs::helper(t, &who, width, &mut crate::subs::Page { out: &mut out, keys: &mut keys.borrow_mut() });
            }
            "asked" if t.text.starts_with("[Request interrupted") => out.push(Line::styled("⏹ stopped", dim())),
            // told of its subs: each says so in its own place
            "asked" if t.text.starts_with("[mallee] ") => {}
            // nothing said (a turn of only what mallee or the agent put in): no turn of yours
            "asked" if t.text.trim().is_empty() => {}
            "asked" => {
                out.push(Line::default());
                // a word about a plan is shown without what mallee told the agent with it
                let (words, _, comments) = if app.layout.new_layout {
                    mallee::api::composer::unpack(&t.text)
                } else { (t.text.as_str(), None, vec![]) };
                let text = mallee::plan::shown(words);
                if comments.is_empty() || !text.is_empty() {
                    laid("asked", &text, width, &mut out, |o| yours(style, &text, width, o));
                }
                for c in comments {
                    keys.borrow_mut().push(format!("remark|{}|{}", c.line, c.file));
                    let name = c.file.rsplit('/').next().unwrap_or(&c.file);
                    out.push(Line::from(vec![Span::styled(format!("  ❯ {name}, line {}  {}", c.line, c.text.replace('\n', " ")), home_key()), Span::styled("", KEYED)]));
                }
                sent_images = t.text.lines().filter_map(crate::dropped_image).filter_map(|p| p.rsplit('/').next().map(String::from)).collect();
            }
            "said" => {
                handed = false;
                out.push(Line::default());
                laid("said", &t.text, prose, &mut out, |o| reply_lines(Content { hang: true, ..style }, &t.text, prose, o));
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
                out.extend(step.into_iter().map(flat));
            }
            "tool" | "did" => {
                // the step under way, on a line of its own: what it is doing, a command dim under a └
                // a command shows itself, as claude's tool line does; the status line says what it is doing
                let (doing, command) = running(&t.text);
                let (doing, command) = match command { Some(c) => (format!("$ {c}"), None), None => (doing, command) };
                let mut spans = vec![Span::styled(format!("{SPINNING} "), Style::new().fg(BLUE)), Span::styled(doing, grey())];
                if let Some(at) = crate::types::seconds(&t.at) {
                    spans.push(Span::styled(format!("{SINCE}{at}"), dim()));
                }
                out.push(one_row(spans, width));
                if let Some(c) = command {
                    out.push(one_row(vec![Span::styled("└ ", branch()), Span::styled(format!("$ {c}"), dim())], width));
                }
            }
            "question" if !thread.question_options => out.push(Line::styled(format!("? {}", crate::sub::on_one_row(&t.text)), Style::new().fg(Color::Yellow))),
            "question" => {
                let amber = Style::new().fg(Color::Yellow);
                // the question and its options wrapped inside the box, an option's rest under its words
                let room = width.saturating_sub(4).max(8);
                let mut rows: Vec<Line> = question_lines(&crate::sub::drawn(&t.text), room).into_iter().map(Line::raw).collect();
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
                who = after(t);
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
    due.extend(subs.iter().filter(|s| s.at == last_at && !open(s)));
    block(&mut due, &mut out);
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
        reply_lines(Content { hang: true, ..style }, writing, prose, &mut said);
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
            out[h] = header(app, &who, here.get(), &began, &previous);
        }
    } else if app.session.pending.is_none() {
        let model = if model.is_empty() && who == app.session.agent { app.session.model.clone() } else { model };
        close(&mut out, &mut head, &who, &model, elapsed, &began, &mut spent, &mut steps, !app.session.working());
    }
    // what was said and is on its way: the agent has it, or is starting with it (not mallee's handoff)
    let starting_with = app.session.starting.as_ref().and_then(|s| s.words.as_ref()).filter(|w| !is_handoff(w) && app.session.pending.is_none());
    if let Some(p) = app.session.pending.as_ref().or(starting_with)
        // (its subs' news is mallee's to tell, and each sub says it in its own place)
        .filter(|p| !p.trim().is_empty() && !p.starts_with("[mallee] ")) {
        out.push(Line::default());
        yours(style, p, width, &mut out);
    }
    // an agent starting, or reading what it was handed: the mallee waits where its answer will be
    // at work on what was just said, or starting with it, before its transcript shows the answer:
    // its header says who answers (what goes on is the title line's to say, the mallee's)
    let streaming = app.session.working() && !writing.is_empty();
    if app.session.state.asks.is_none() && !streaming && ((app.session.working() && (head.is_none() || app.session.pending.is_some())) || (app.session.hand_started.is_some() && head.is_none())) {
        out.push(Line::default());
        out.push(header(app, if app.session.starting.is_some() { &app.session.agent } else { app.session.runs() }, true, "", &previous));
        out.push(Line::styled(SPINNING, Style::new().fg(BLUE)));
    }
    if canvas { for s in subs.iter().filter(|s| s.at == last_at && open(s)) { out.extend([Line::default(), below(s)]); } }
    if canvas && app.session.state.asks.is_some() {
        for s in subs.iter().filter(|s| open(s)) {
            out.extend([Line::default(), Line::styled(format!("◆ {} asks too · after yours", s.name), Style::new().fg(Color::Yellow))]);
        }
    } else {
        due.extend(subs.iter().filter(|s| open(s) && (!canvas || of(s).is_some_and(|o| in_hand.as_ref().is_some_and(|h| *h == o.0)))));
        block(&mut due, &mut out);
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
    let out = guttered(out, !compact || app.layout.new_layout, app.layout.new_layout);
    // each fold drawn in order, its key in the same order: put together here, once
    let folds = out.iter().enumerate().flat_map(|(i, l)| std::iter::repeat_n(i, keyed(l))).zip(keys.into_inner()).collect();
    (out, folds)
}

thread_local! {
    /// The kinds of turn the last layout spent most on, and how long: for the log of a slow one.
    pub static COSTS: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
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

/// A line on a ground of its own, as wide as `width`.
pub(super) fn filled(mut line: Line<'static>, width: usize, ground: Color) -> Line<'static> {
    line.spans.push(Span::raw(" ".repeat(width.saturating_sub(line.width()))));
    let base = line.style;
    for s in &mut line.spans { s.style = Style::new().bg(ground).patch(base).patch(s.style); }
    Line::from(line.spans)
}

/// The end of a line of steps folded away: a click (or ⌃O) opens them.
pub(super) const FOLD: &str = " ›";
/// An empty span ending each line that has a key, a fold or an action: what an agent wrote never ends so.
pub(super) const KEYED: Style = Style::new().fg(Color::Indexed(17));
/// Ends a fold opened alone.
pub(super) const OPENED: &str = " ⌄";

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
    use transcript::PatchLine;
    let (mut drawn, mut left) = (0, 0);
    let many = patch.lines().filter(|l| l.starts_with("*** ")).count() > 1;
    let rows = transcript::patch_lines(patch);
    let digits = rows.iter().filter_map(|r| match r {
        PatchLine::Line { number, .. } => *number,
        _ => None,
    }).max().map_or(0, |n| n.to_string().len() + 1);
    let mut push = |line: Line<'static>, out: &mut Vec<Line<'static>>| {
        if drawn == MOST { left += 1 } else { drawn += 1; out.push(line) }
    };
    for row in rows {
        let (number, sign, body) = match row {
            PatchLine::File(file) => {
                if many { push(Line::styled(format!("    {file}"), grey()), out); }
                continue;
            }
            PatchLine::Gap => {
                push(Line::styled(format!("    {:>w$}", "⋮", w = digits.saturating_sub(1)), dim()), out);
                continue;
            }
            PatchLine::Line { number, sign, body } => (number, sign, body),
        };
        let style = match sign { "-" => Style::new().fg(Color::Red), "+" => Style::new().fg(Color::Green), _ => Style::new() };
        let mut body = body.replace('\t', "    ");
        body.retain(|c| !c.is_control());
        let number = number.map_or_else(String::new, |n| format!("{n:>w$} ", w = digits - 1));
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
pub(super) fn step_row(t: &Turn) -> Line<'static> {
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
    // ✎ and $ say what they did; the others share signs with menus, so their word stays
    if matches!(verb, "Read" | "Listed" | "Fetched" | "Searched") && !rest.is_empty() { spans.push(Span::styled(format!("{verb} "), dim())); }
    match sign {
        Some(_) if !rest.is_empty() => spans.extend(tool_spans(rest).into_iter().map(|s| if s.content.starts_with(['+', '−', ' ']) { s } else { s.style(grey()) })),
        _ => spans.extend(tool_spans(&t.text)),
    }
    if failed {
        spans.push(Span::styled("  failed", Style::new().fg(Color::Red)));
    } else if matches!(t.status.as_str(), "rejected" | "interrupted") {
        spans.push(Span::styled(format!("  {}", t.status), Style::new().fg(Color::Yellow)));
    } else if t.is_edit() && t.status != "ok" {
        spans.push(Span::styled("  unconfirmed", Style::new().fg(Color::Yellow)));
    }
    Line::from(spans)
}

/// A step on its own: its indent off, level with the words around it.
fn flat(mut l: Line<'static>) -> Line<'static> {
    if let Some(first) = l.spans.first_mut() && let Some(rest) = first.content.strip_prefix("  ") {
        first.content = rest.to_string().into();
    }
    l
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

/// A line's key as its click carries it: the line may have moved by then, or be gone.
pub fn row_id(key: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    key.hash(&mut h);
    h.finish()
}

/// A line with a key of its own: told by the span that ends it, as a reply can end in the marks themselves.
fn is_fold(l: &Line) -> bool { keyed(l) > 0 }

/// How many keys it has: a choice with `Enter send` at its end has two.
fn keyed(l: &Line) -> usize { l.spans.iter().rev().take_while(|s| s.content.is_empty() && s.style == KEYED).count() }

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
    // an overlay's panel or a note of several lines lies over some of these rows, and leaves what they do
    let covered = covered(app, frame.area().width) || app.overlay != Overlay::None || app.session.note.lines().count() > 1;
    if !covered { app.sub_sends.borrow_mut().clear(); }
    // (after that: with a draft over all of the page nothing of a card is in view, and nothing goes from it)
    if area.height == 0 || area.width == 0 { return; }
    for (i, line) in lines.iter().enumerate().rev() {
        // the gutter drawn on its own, the words wrapped beside it: a long line's next rows keep its column
        let mut line = live(line);
        // a sub's question sends its answer, but for a no, only with all of its card in view: else its
        // button opens the sub's thread, where all of it is read
        // (nor a no from the row just over the window)
        if skip == 0 && y > area.y && let Some(key) = app.fold_end(i).filter(|k| k.starts_with("send|")) {
            let over = lines[..i].iter().enumerate().rev().take_while(|(_, l)| crate::subs::asked(l)).map(|(j, _)| app.height(j, w) as usize).sum::<usize>();
            // and to its last: the rest of the choice and the agent's exact words stand under this row
            let under = lines[i + 1..].iter().enumerate().take_while(|(_, l)| crate::subs::asked(l)).map(|(j, _)| app.height(i + 1 + j, w) as usize).sum::<usize>();
            match app.sends(key) {
                Some((_, no)) if !no && (over + 1 > (y - area.y) as usize || under > (area.bottom() - y) as usize) => line = std::borrow::Cow::Owned(crate::subs::opens(&line)),
                Some(_) if !covered => { app.sub_sends.borrow_mut().insert(key.into()); }
                _ => {}
            }
        }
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
        if y == area.y { break; }
        // what was done before an answer, folded: a click opens it, and every other one. All its rows take the
        // click, wrapped or cut off at the top
        let first = line.spans.get(1);
        let (top, wide) = (y.saturating_sub(h).max(area.y), line.width().min(w as usize) as u16);
        // a sub's line, or an action under it, does its own thing: its key says which
        if let Some(key) = app.fold_at(i).filter(|k| k.starts_with(char::is_alphabetic)) {
            // (a choice of several rows has one key: where its first one stands is where it is)
            if !covered && (i == 0 || top == area.y || app.fold_at(i - 1) != Some(key)) { app.card_drawn(key, top); }
            hit(app, area.x, top, wide, y - top, Hit::Row(row_id(key)));
            // `Enter send` at the end of a choice does its own thing (drawn last, it takes the click)
            if let Some(end) = app.fold_end(i) && let Some(at) = line.spans.iter().rposition(|s| s.content == crate::subs::SEND || s.content == crate::subs::OPEN) {
                let left = line.spans[..at].iter().map(Span::width).sum::<usize>().min(wide as usize) as u16;
                if !covered && app.sub_sends.borrow().contains(end) { app.card_drawn(end, top); }
                hit(app, area.x + left, top, wide - left, 1, Hit::Row(row_id(end)));
            }
        } else if is_fold(&line) && line.spans.iter().rev().nth(1).is_some_and(|s| s.content == FOLD) || first.is_some_and(is_step) {
            hit(app, area.x, top, wide, y - top, Hit::Fold);
        }
        if y < area.y + h {
            let shown = y - area.y;
            let p = Paragraph::new(words).wrap(Wrap { trim: false }).scroll((h - shown, 0)).style(lit(i));
            frame.render_widget(p, Rect { x: area.x + g, y: area.y, width: w.saturating_sub(g), height: shown });
            break;
        }
        y -= h;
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
            if words.first().is_some_and(|s| s.style.bg == Some(PANEL) && (s.content == PAD || s.content.is_empty())) {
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

/// "Tell claude more…   Esc or click to write here" where the row has no room for it: what leads
/// up to the key goes first, and no word is cut in the middle.
fn card_hint(hint: String, room: usize) -> String {
    if shown(&hint) <= room { return hint; }
    if let Some((_, key)) = hint.split_once("more…   ") { return cut_words(&format!(" {key}"), room); }
    cut_words(hint.split_once(" · ").map_or(&hint, |(first, _)| first), room)
}

#[test]
fn the_hint_under_a_card_is_shortened_by_whole_words() {
    let said = " Tell claude more…   Esc or click to write here";
    assert_eq!(card_hint(said.into(), 80), said);
    let busy = " Enter steers · ⌥Enter queues";
    assert_eq!(card_hint(busy.into(), 18), " Enter steers");
    assert_eq!(card_hint(busy.into(), 40), busy);
    assert_eq!(card_hint(said.into(), 40), " Esc or click to write here");
    assert!(card_hint(said.into(), 24).ends_with("write…"), "{}", card_hint(said.into(), 24));
}

/// The prompt line: the agent's name in its colour, then what you type. A
/// question takes it.
fn prompt(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, n: u16) {
    if let Some(a) = asking(app) {
        return question(app, frame, x, y, w, n, a);
    }
    let asks = app.session.state.asks.as_ref().filter(|a| !a.options.is_empty());
    let (head, hint): (Vec<Span>, String) = if app.overlay == Overlay::Timeline {
        (vec![Span::from("↑ ").bold()], "find a thread".into())
    } else if app.overlay == Overlay::Palette && !app.popup_choices.is_empty() {
        (vec![Span::styled("› ", home_key().bold())], "Search popups…".into())
    } else if app.overlay == Overlay::Palette {
        (vec![Span::styled(format!("{} ", app.keys.shown("ctrl-k")), Style::new().fg(accent()).bold())], "a command, or a thread here".into())
    } else if app.overlay == Overlay::Memory {
        (vec![Span::styled("/memory ", Style::new().fg(accent())), Span::styled("keep: ", dim())], "a fact every agent here should start with".into())
    } else {
        // an agent starting or reading what it was handed: the title line's mallee says so
        let hint = if card_has_keys(app) {
            format!("Tell {} more…   {}", app.agent_name(), app.keys.questions.hint(&app.keys, ratatui::crossterm::event::KeyCode::Esc, "or click to write here"))
        } else if app.nav.is_some() {
            format!("Reading · {}", app.keys.hint("i", "writes"))
        } else if app.session.starting.is_some() || (app.session.hand_started.is_some() && app.session.hand_next.is_none() && !app.session.handed.is_empty() && app.session.working()) {
            String::new()
        } else if app.dash && !app.dash_card {
            format!("i  tell the main agent · / what {} does", "mallee")
        } else if app.dash {
            "tell the main agent what to do".to_string()
        } else if app.koala_welcome() {
            " What should koala work on?".to_string()
        } else if app.session.home() && !app.session.disconnected() {
            format!("What should {} work on?", app.session.agent)
        } else if mallee::halt::over(&app.sidebar_root()).is_some() {
            format!("Write to {}. Only {} goes on.", app.agent_name(), app.agent_name())
        } else if app.layout.new_layout && app.offered().is_empty() {
            format!("Message {}, or type / to run an app", app.agent_name())
        } else if app.session.working() {
            format!("{} · {}", app.keys.hint("enter", "steers"), app.keys.hint("alt-enter", "queues"))
        } else {
            // the choices its reply ends on, each by its key; else where every command is
            let offered = app.offered();
            if offered.is_empty() { format!("Message {}…", app.agent_name()) } else { offered.iter().enumerate().map(|(i, o)| format!("⌥{} {o}", i + 1)).collect::<Vec<_>>().join("   ") }
        };
        // the mode, the agent and its model are under the card, not in it
        if !app.koala_welcome() && !app.dash {
            (canvas_lead(app), if app.layout.new_layout || hint.is_empty() { hint } else { format!(" {hint}") })
        } else {
            (vec![Span::styled("❯ ", Style::new().fg(accent()))], hint)
        }
    };
    let _ = asks;
    let hw: u16 = head.iter().map(|s| s.width() as u16).sum();
    if app.input.text.is_empty() {
        let hint = card_hint(hint, w.saturating_sub(hw) as usize);
        let mut spans = head;
        spans.push(Span::styled(hint, HOME_META));
        put(frame, x, y, w, Line::from(spans));
        hit(app, x + hw, y, w.saturating_sub(hw), 1, Hit::Draft(0, 0));
        if app.home_pick.is_none() && !card_has_keys(app) && app.layout_edit.is_none() && !left_over(app, frame.area().width) { frame.set_cursor_position((x + hw, y)); }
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
    if !card_has_keys(app) && app.layout_edit.is_none() && !left_over(app, frame.area().width) { frame.set_cursor_position((x + hw + cc as u16, y + (cr - skip) as u16)); }
}

/// A sub's card has the keys, and nothing over it or beside it takes them first.
fn card_has_keys(app: &App) -> bool { app.sub_card.as_ref().is_some_and(|on| *on != (String::new(), 1)) && app.overlay == Overlay::None && !app.dash && app.nav.is_none() }

fn canvas_lead(app: &App) -> Vec<Span<'static>> {
    // (dim while a sub's card has the keys)
    let you = if card_has_keys(app) { Span::styled("❯", dim()) } else { crate::review::mark("you").unwrap_or_else(|| Span::styled("❯", home_key().bold())) };
    let pad = GUTTER.saturating_sub(you.width());
    vec![you, Span::raw(" ".repeat(pad))]
}

/// The mode keys are taken in instead of being typed, said in the box itself.
fn vim_mode(app: &App) -> Option<&'static str> {
    if app.nav.is_some() { return Some("NORMAL"); }
    app.vim.then(|| if matches!(app.vim_ed.mode, mallee::vim::Mode::Visual { .. }) { "VISUAL" } else { "NORMAL" })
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
    let mode = vim_mode(app);
    let label = mode.map_or_else(|| format!(" {} ", app.keys.button("Send", "enter")), |m| format!(" {m} "));
    let len = Span::raw(&label).width() as u16;
    // on the canvas an empty box draws no Send (see `Draft::draw`): no room is kept for it, or what the box says is cut
    let unsent = mode.is_none() && ((app.canvas_on() && !app.koala_welcome() && app.input.text.trim().is_empty())
        || (app.uses_frame() && app.frame.missing_folder));
    let send = (draft_visible(app) && !unsent && w >= len + 16 && (mode.is_some() || !app.session.unconfirmed())).then_some(label);
    let w = if send.is_some() { w - len - 2 } else { w };
    if app.koala_welcome() || !draft_visible(app) || app.input.text.is_empty() {
        return Draft { lines: Vec::new(), cursor: (0, 0), width: w, send };
    }
    let width = w.saturating_sub(GUTTER as u16).max(1) as usize;
    if app.layout.new_layout && let Some(label) = app.input.paste_label() {
        let mut spans = canvas_lead(app);
        let label = cut(&label, width.saturating_sub(1));
        let cursor = (0, shown(&label));
        spans.push(Span::styled(label, HOME_META));
        return Draft { lines: vec![(Line::from(spans), Some(Hit::Draft(0, app.input.at)))], cursor, width: w, send };
    }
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
        let mut line = if i == 0 { canvas_lead(app) } else { vec![Span::raw(" ".repeat(GUTTER))] };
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
        if !inline && app.layout.new_layout && draft_visible(app) && y > 0 {
            put(frame, x, y - 1, area.width, Line::styled("─".repeat(area.width as usize), dim()));
        } else if !inline && draft_visible(app) {
            let rect = Rect::new(x, y.saturating_sub(pad), area.width, area.height + 2 * pad);
            frame.render_widget(Block::default().style(HOME_TEXT.bg(YOURS)), rect);
        }
        let ready = quiet && !app.input.text.trim().is_empty();
        let mode = vim_mode(app).is_some();
        if let Some(send) = self.send && !card_has_keys(app) && app.cut().is_none() && (mode || !inline || ready && app.scroll == 0) {
            let row = area.bottom() - 1;
            let len = Span::raw(&send).width() as u16;
            let style = if mode {
                Style::new().fg(Color::Blue).bold()
            } else if !ready {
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
        if !card_has_keys(app) && app.layout_edit.is_none() && !left_over(app, frame.area().width) && (skip..skip + area.height as usize).contains(&cr) {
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

// The rows under the draft: its card's own edge, and on taller terminals a blank one over the status line.
fn footer_spacing(height: u16) -> (u16, u16) {
    (u16::from(height >= 12), u16::from(height >= 16))
}

/// How many rows the composer takes now.
fn composer_rows(app: &App, w: u16, height: u16) -> u16 {
    if let Some(a) = asking(app) {
        let prefs = app.layout.questions;
        app.question.air.set(if height >= 28 && a.options.len() <= 5 { 2 } else { u8::from(height >= 20) });
        // laid out as wide as it is drawn: inside its bar and margins
        let w = w.saturating_sub(4);
        // under the tabs, with who asks over it and a row of its ground below
        let room = height.saturating_sub(3 + grid::top(height) + footer_spacing(height).1 + composer_chips(app));
        let limit = if prefs.rows == 0 { room } else { room.min(prefs.rows) } as usize;
        let fixed = 1 + (!a.tabs.is_empty()) as usize + answer_rows(app, w);
        let lay = || question_laid(app, a, w, prefs.notes, limit.saturating_sub(fixed)).0;
        let mut rows = lay();
        // its blank rows go before any of its words do
        if rows.len() + fixed > limit && app.question.air.replace(0) > 0 { rows = lay(); }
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
                let mut l = vec![Span::styled("NORMAL", Style::new().fg(BLUE).bold()), word(&format!("  {}/{}", n.at.min(app.shown.len().saturating_sub(1)) + 1, app.shown.len()))];
                if n.anchor.is_some() {
                    l.push(word(&format!("  ·  {} chosen", n.chosen().1 - n.chosen().0 + 1)));
                }
                if !app.session.note.is_empty() {
                    l.push(word(&format!("  ·  {}", app.session.note)));
                }
                let on_fold = app.fold_at(n.at).is_some() || app.shown.get(n.at).is_some_and(|l| link_in(&l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).is_some());
                let r = vec![key("tab"), word(" folds  "), key("v"), word(" choose  "), key("c"), word(" comment  "), key("m"), word(" remember  "), key("y"), word(" copy  "), key("enter"), word(if on_fold { " opens" } else { " reply" })];
                (l, r)
            }
        }
    } else if app.vim {
        (vec![Span::styled(vim_mode(app).unwrap_or_default(), Style::new().fg(BLUE).bold()), word(&format!("  in the card  {}", app.vim_ed.pending))], vec![key("i a o"), word(" type  "), key("v V"), word(" choose  "), key("u ctrl-r"), word(" undo redo  "), key("enter"), word(" send")])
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
        let said = (app.session.note == crate::memory::CHANGED).then(|| Span::styled(format!("{}   ", app.session.note), Style::new().fg(Color::Yellow)));
        (said.into_iter().chain([key("enter"), word(enter), key("up down"), word(" pick   "), key("delete"), word(" takes it out   "), key("esc")]).collect(), vec![])
    } else if app.overlay == Overlay::Modes {
        let hints = if w < 38 {
            vec![key("shift-tab"), word(" next  "), key("enter"), word(" choose  "), key("esc")]
        } else {
            vec![key("shift-tab"), word(" next   "), key("enter"), word(" choose   "), key("esc"), word(" cancel")]
        };
        (hints, vec![])
    } else if app.overlay == Overlay::Ribbon {
        let mut hints = vec![key("enter"), word(" choose  "), key("up down"), word(" row")];
        let n = app.found_drawn.borrow().len();
        if !app.input.text.is_empty() && w >= 52 { hints.push(word(&format!("   ·   {n} {}", if n == 1 { "match" } else { "matches" }))); }
        if app.input.text.is_empty() && !matches!(app.ribbon_row, crate::Row::Does(_)) { hints.extend([word("  "), key("left right"), word(" choice")]); }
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
        if let Some(error) = app.question.error.as_deref().or(app.session.refusal()) {
            return put(frame, x, y, w, Line::styled(error.to_owned(), Style::new().fg(Color::Yellow)));
        }
        use ratatui::crossterm::event::KeyCode;
        let hint = |k, what| app.keys.questions.hint(&app.keys, k, what);
        let arrows = format!("{}{}", hint(KeyCode::Up, ""), hint(KeyCode::Down, ""));
        let submit = hint(KeyCode::Enter, "choose");
        // (nothing is chosen yet: Enter alone sends nothing, and isn't named)
        let unchosen = app.session.state.asks.as_ref().filter(|a| app.question.unchosen(a)).map(|a| match a.options.len().min(9) {
            _ if app.there().is_some() => format!("{arrows} choose"),
            1 => format!("1 or {arrows} choose"),
            n => format!("1-{n} or {arrows} choose"),
        });
        let note = app.session.state.asks.as_ref().filter(|a| crate::asks::takes_note(a))
            .map(|_| hint(KeyCode::Tab, if app.question.paused.is_some() { "resume note" } else { "add note" }));
        let mut help = if app.question.sending { "Sending answer…".into() }
            else if app.box_has_keys() { "↑ answer the question".into() }
            else if app.question.words.is_some() && unchosen.is_some() { app.keys.hint("esc", "back") }
            else if app.question.words.is_some() { format!("{} · {} · {}", app.keys.hint("enter", "answer"), app.keys.hint("esc", "back"), app.keys.hint("ctrl-j", "newline")) }
            else if unchosen.is_some() && app.session.state.asks.as_ref().is_some_and(|a| !a.ticked.is_empty()) { hint(KeyCode::Char(' '), "toggle") }
            else if app.session.state.asks.as_ref().is_some_and(|a| !a.ticked.is_empty()) { format!("{} · {}", hint(KeyCode::Char(' '), "toggle"), hint(KeyCode::Enter, "continue")) }
            else if let Some(choose) = &unchosen {
                if let Some(note) = &note { format!("{choose} · {note}") }
                else if app.session.own_key().is_some() { format!("{choose} · or type your answer") } else { choose.clone() }
            }
            else if let Some(note) = &note { format!("{arrows} or number · {submit} · {note}") }
            else if app.session.own_key().is_some() { format!("{arrows} or number · {submit} · or type your answer") }
            else if app.layout.questions.preview() { format!("{arrows} or number to preview · {submit}") }
            else { format!("{arrows} move · {submit} · or press a number") };
        if !app.question.sending && shown(&help) > w as usize {
            help = if app.question.words.is_some() && unchosen.is_some() { app.keys.hint("esc", "back") }
                else if app.question.words.is_some() { format!("{} · {}", app.keys.hint("enter", "send"), app.keys.hint("esc", "back")) }
                else if let Some(choose) = unchosen { choose }
                else if let Some(note) = note { format!("{arrows} {submit} · {note}") }
                else if app.layout.questions.preview() { format!("{arrows} preview · {submit}") }
                else { format!("{arrows} move · {submit}") };
        }
        if app.question.words.is_none() && !app.question.sending {
            let mut add = |label: String| {
                if shown(&help) + shown(&label) + 3 <= w as usize { help.push_str(" · "); help.push_str(&label); }
            };
            add(app.keys.hint(if app.right.is_some() || app.split_review() { "ctrl-z x" } else { "ctrl-l" }, "inbox"));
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
        (vec![Span::styled(format!("{} Stopping {}", spin(), app.session.runs()), Style::new().fg(Color::Yellow))], vec![])
    } else if app.session.state.sign_in {
        let label = if app.uses_frame() {
            format!("{} isn't signed in. {}", app.session.agent, app.keys.button("Sign in from Terminal", "ctrl-\\"))
        } else { "Sign in from the agent's terminal".to_string() };
        (vec![Span::styled(label, Style::new().fg(Color::Yellow))], vec![])
    } else if app.session.note.starts_with("Stop not confirmed") || app.session.note.starts_with("Couldn't stop") || app.session.note == mallee::acts::STILL || app.refused_card() {
        (vec![Span::styled(app.session.note.clone(), Style::new().fg(Color::Yellow))], vec![])
    } else if app.session.unconfirmed() && app.session.failed.is_none() && app.session.refusal().is_none() && !app.session.note.starts_with("Draft ") {
        let mut label = "Delivery unconfirmed · check Terminal".to_string();
        if !app.input.text.trim().is_empty() {
            if app.session.waits_in_vain() { label += &format!(" · {}", app.keys.hint("enter", "sends what you typed")); }
        } else if app.outgoing.is_some() { label += &format!(" · {}", app.keys.hint("ctrl-z d", "recover")); }
        (vec![Span::styled(label, Style::new().fg(Color::Yellow))], vec![])
    } else if app.uses_frame() && app.session.holds_words() && let Some(since) = app.session.hand_started
        && app.session.refusal().is_none() && !app.session.note.starts_with("Draft ") {
        if since.elapsed() < std::time::Duration::from_millis(300) { (vec![], vec![]) }
        else { (vec![word(&format!("Starting {}…", app.session.agent))], vec![]) }
    } else if loading(app) && !app.session.note.starts_with("Draft ") {
        // what goes on while it works or starts: here, at the bottom, by the card (the mallee up top keeps its face)
        let (_, says, c) = mood(app);
        let (says, c) = if app.session.refused_at_work() || app.session.refusal().is_some() { (app.session.note.clone(), Color::Yellow) } else { (format!("{}  {says}", spin()), c) };
        let left = vec![Span::styled(says, Style::new().fg(c))];
        let right = if app.session.working() && !card_has_keys(app) { vec![Span::raw(app.keys.hint("esc", "stop")).bold()] } else { vec![] };
        (left, right)
    } else if let Some(says) = app.session.at_limit() {
        // by the card, before anything is sent, whatever else is said there: a person's own message goes all the same
        let mut left = vec![Span::styled(says.to_string(), if says == mallee::acts::OVER { grey() } else { Style::new().fg(Color::Red) })];
        if app.uses_frame() && says != mallee::acts::OVER && app.session.state.asks.is_none() {
            left.push(word(&format!(" · {}", app.keys.hint("ctrl-p", "Go on with another agent"))));
        }
        if app.session.state.background > 0 { left.push(Span::styled(format!(" · {} still running", app.session.state.background), Style::new().fg(Color::Yellow))); }
        let whole = app.session.note.lines().count() > 1;
        if !whole && !app.session.note.is_empty() { left.push(word(&format!(" · {}", app.session.note))); }
        (left, if whole { vec![word(&app.keys.hint("esc", "close"))] } else { vec![] })
    } else if app.session.state.background > 0 && matches!(app.session.note.as_str(), "" | "Interrupted") {
        let prefix = if app.session.stopped.is_some() { "Turn stopped · " } else { "" };
        let terminal = app.keys.button("Terminal", "ctrl-\\");
        (vec![Span::styled(format!("{prefix}{} still running · {terminal} then /ps", app.session.state.background), Style::new().fg(Color::Yellow))], vec![])
    } else if app.uses_frame() && app.session.state.interrupted && app.session.queue.is_empty()
        && matches!(app.session.note.as_str(), "" | "Interrupted") {
        if app.shows_resume_turn() { (vec![], vec![]) }
        else { (vec![word("■ Stopped. Type Continue or send new instructions.")], vec![]) }
    } else if app.session.note.lines().count() > 1 {
        (vec![word(&app.keys.hint("esc", "close"))], vec![])
    } else if app.koala_welcome() && !app.session.note.is_empty() && y > 0 {
        // A persistent notice such as "Keys reloaded" must not displace the home controls.
        put(frame, x, y - 1, w, Line::from(word(&app.session.note)));
        (vec![], vec![])
    } else if app.uses_frame() && app.session.ended_early().is_some() && app.session.note.contains(" ended · your next message goes on") {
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
            vec![word(&if open > 0 { format!("{open} open ↑") } else { "↑ threads".to_string() })]
        } else {
            vec![]
        };
        (l, r)
    };
    // Keep the activity or question readable before spending space on the picker.
    let (mut left, mut right) = (left, right);
    let width = |s: &[Span]| s.iter().map(Span::width).sum::<usize>() as u16;
    // a note's first part is said whole, before the jobs and the picker
    let least = if left.len() == 1 && left[0].content == app.session.note.as_str() {
        Span::raw(parts(&app.session.note, 0)).width() as u16
    } else if left.len() == 1 && left[0].content.starts_with("Delivery unconfirmed") && !app.input.text.trim().is_empty() {
        width(&left) // what Enter does with the words typed since is at its end
    } else { width(&left).min(30) };
    let idle = left.is_empty() && right.is_empty();
    if app.session.state.asks.is_none() && app.nav.is_none() && app.overlay == Overlay::None && menu.is_empty() && !app.vim {
        if idle { return resting(app, frame, x, y, w); }
        let (mut spans, mut mode_w) = controls(app, w);
        // a note is said whole before the mode is
        if left.len() == 1 && left[0].content == app.session.note.as_str() {
            mode_gives_way(&mut spans, &mut mode_w, w.saturating_sub(width(&left) + width(&right) + 6));
        }
        let cw = width(&spans);
        if cw + width(&right) + least + 6 <= w {
            let at = x + w - cw;
            if mode_w > 0 { hit(app, at, y, mode_w.saturating_sub(3), 1, Hit::Mode); }
            hit(app, at + mode_w, y, cw - mode_w, 1, Hit::Picker);
            if !right.is_empty() { right.push(Span::raw("   ")); }
            right.extend(spans);
        }
    }
    if !left.is_empty() && width(&right) + 3 + width(&left).min(14) > w {
        right.clear();
    }
    if app.offered.as_ref().is_some_and(|(_, note)| left.len() == 1 && left[0].content.starts_with(note.as_str())) {
        hit(app, x, y, width(&left), 1, Hit::Offered);
    }
    let rw = width(&right);
    // the jobs before the key hints, as the Mac app's status bar; a note or question keeps its room
    let taken = least + rw + 6;
    let jobs = app.jobs_status().into_iter().find(|jobs| taken + width(jobs) <= w).unwrap_or_default();
    let jw = if jobs.is_empty() { 0 } else { width(&jobs) + 3 };
    let lw = if rw == 0 { w - jw } else { w.saturating_sub(rw + 3 + jw) };
    if let [note] = &mut left[..] && note.content == app.session.note.as_str() {
        note.content = parts(&app.session.note, lw as usize).to_owned().into();
    }
    put(frame, x, y, lw, one_row(left, lw as usize));
    if jw > 0 {
        let at = x + lw + 3;
        put(frame, at, y, jw - 3, Line::from(jobs));
        hit(app, at, y, jw - 3, 1, Hit::Leader('j'));
    }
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

/// As many of a note's parts ("… · …") as have room, the last left out first.
pub(crate) fn parts(note: &str, room: usize) -> &str {
    let mut kept = note;
    while Span::raw(kept).width() > room && let Some((rest, _)) = kept.rsplit_once(" · ") { kept = rest; }
    kept
}

/// The status line at rest: keys at the left, then the jobs, then the agent. What has no room is left
/// out whole, the least important first; who waits on you and the agent always stay.
fn resting(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16) {
    let width = |s: &[Span]| s.iter().map(Span::width).sum::<usize>() as u16;
    if app.layout.new_layout {
        let (agent,_) = controls(app,w);
        let right=width(&agent).min(w);
        put(frame,x+w-right,y,right,Line::from(agent));
        let mut at=x;
        if app.layout.hints {
            for (keys,description) in [("up","look back"),("esc","move around"),("prefix n","next tab"),("ctrl-z","menu"),("prefix","panes"),("ctrl-k","find")] {
                if keys=="esc" && !app.layout.vim_keys {continue}
                let text=if keys=="prefix" {
                    let Some(prefix)=app.keys.pane_prefix() else {continue};
                    format!("{} {description}",crate::keys::label(prefix))
                }else{app.keys.hint(keys,description)};
                let n=Span::raw(&text).width() as u16;
                if at+n+2>x+w-right {break}
                put(frame,at,y,n,Line::styled(text,HOME_META));
                at+=n+2;
            }
        }
        return
    }
    let waiting = app.dash_rows().iter().filter(|r| r.needs_you() && r.state == "asks").count();
    let key = |binding: &str, label: &str| {
        let text = app.keys.hint(binding, label);
        let key = text.strip_suffix(label).unwrap_or_default().to_owned();
        vec![Span::styled(key, home_key()), Span::styled(label.to_owned(), HOME_META)]
    };
    let aside = app.right.is_some() || app.split_review();
    let mut inbox = key(if aside { "ctrl-z x" } else { "ctrl-l" }, "inbox");
    if waiting > 0 { inbox.push(Span::styled(format!(" ◆{waiting}"), Style::new().fg(Color::Yellow).bold())); }
    let usage = if app.layout.thread().context_meter && !app.koala_welcome() && let Some((used, of, cost)) = memory(app) { dial(used, of, cost) } else { vec![] };
    let jobs = app.jobs_status();
    let sidebar = left_open(app, frame.area().width);
    let focus = app.in_focus().map(|only| vec![Span::styled(format!("⑂ {}", only.name), HOME_META)]).unwrap_or_default();
    // each step leaves out one thing more than the step before: first the search the sidebar shows as well, then the
    // name of the worktree in focus
    for (step, find, named) in [(0, true, true), (0, !sidebar, true), (0, !sidebar, false)].into_iter().chain((1..=7).map(|step| (step, step < 6 && !sidebar, false))) {
        let mut left = vec![];
        if app.session.disconnected() && app.session.starting.is_none() && app.session.conv.is_some() {
            left.push((key("ctrl-z r", "reconnect"), Hit::Leader('r')));
        }
        if find { left.push((key(if app.input.text.is_empty() { "ctrl-k" } else { "prefix :" }, "find"), Hit::Palette)); }
        left.push((inbox.clone(), if aside { Hit::Leader('x') } else { Hit::Control('l') }));
        if !sidebar && step < 7 { left.push((key("ctrl-z e", "sidebar"), Hit::Leader('e'))); }
        if step < 3 && !focus.is_empty() { left.push((key("ctrl-z f", "show all"), Hit::Leader('f'))); }
        if step < 5 { left.push((key("ctrl-z", "more"), Hit::ShowKeys)); }
        let jobs = match step { 0 | 1 => jobs.first(), 2 => jobs.get(1), 3..=6 => jobs.get(2), _ => None }.cloned().unwrap_or_default();
        let (agent, mode_w) = if step < 4 { controls(app, w) }
            else { (vec![agent_mark(&app.session.agent), Span::raw(format!("{CLEAR}{}", app.agent_name()))], 0) };
        let usage = if step == 0 { usage.as_slice() } else { &[] };
        let gap = |n: u16| if n > 0 { n + 3 } else { 0 };
        let lw = left.iter().map(|(s, _)| width(s) + 3).sum::<u16>();
        let focus = if named { focus.as_slice() } else { &[] };
        let rw = width(&agent) + gap(width(usage)) + gap(width(focus));
        if step < 7 && lw + gap(width(&jobs)) + rw > w { continue; }
        let mut at = x;
        for (spans, action) in left {
            let n = width(&spans);
            if n == 0 || at + n > x + w { continue; }
            put(frame, at, y, n, Line::from(spans));
            hit(app, at, y, n, 1, action);
            at += n + 3;
        }
        let end = x + w;
        if at + rw > end { return; }
        let mut at = end - rw;
        if !jobs.is_empty() {
            let n = width(&jobs);
            put(frame, at - n - 3, y, n, Line::from(jobs));
            hit(app, at - n - 3, y, n, 1, Hit::Leader('j'));
        }
        let n = width(&agent);
        put(frame, at, y, n, Line::from(agent));
        if mode_w > 0 { hit(app, at, y, mode_w - 3, 1, Hit::Mode); }
        hit(app, at + mode_w, y, n - mode_w, 1, Hit::Picker);
        at += n + 3;
        if !usage.is_empty() { put(frame, at, y, end - at, Line::from(usage.to_vec())); }
        if !focus.is_empty() { put(frame, end - width(focus), y, width(focus), Line::from(focus.to_vec())); }
        return;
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

/// How much of the panel the window had room for as it was drawn last: nothing, no row of what can be done, or all of it.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum PanelShows { Nothing, Choice, #[default] All }

pub const PANEL_LOW: &str = "The window is too small for this. Esc goes back.";

/// The panel's place: the row its frame begins on, how many rows it has inside, the row of the person's own words under it, and
/// those. `floats`: a box in the middle, the conversation behind it.
struct PanelAt { top: u16, inner: u16, under: u16, floats: bool, words: Vec<String> }

/// How wide what is in that box is, without its frame.
const PANEL_WIDE: u16 = 92;

/// `base`: the last row of the message box. Every row inside is counted whether it says something now or not: nothing moves
/// as the choice does.
fn panel_at(app: &App, base: u16, w: u16, height: u16) -> PanelAt {
    let draft = app.picker_draft.as_ref().filter(|d| !d.text.trim().is_empty());
    let all = draft.map_or_else(Vec::new, |d| d.rows_at(w.saturating_sub(GUTTER as u16 + 2).max(1) as usize).0);
    let (some, shown) = (all.len(), if height >= 30 { 4 } else { 1 });
    let mut words: Vec<String> = all.into_iter().take(shown).map(|(_, row)| row).collect();
    if some > shown && let Some(last) = words.last_mut() { *last = format!("{} …", last.trim_end()); }
    let does = app.ribbon_does().len() as u16;
    let rows = 8 + does + u16::from(does > 0);
    let under = (words.len() as u16).max(1);
    // (the tab line stays, where a row of what can be done is in sight all the same)
    let room = (base + 1).saturating_sub(under + 2);
    let head = if room >= 8 + grid::RULE + 1 { grid::RULE + 1 } else { 0 };
    let inner = if app.input.text.is_empty() { rows } else { rows.max(14) }.min(room - head);
    let (under, top) = ((base + 1).saturating_sub(under), (base + 1).saturating_sub(under + inner + 2));
    // (with rows to spare too: else it stands on the words)
    let floats = w >= PANEL_WIDE + 28 && top >= head + 4;
    PanelAt { top: if floats { head.max(top / 2) } else { top }, inner, under, floats, words }
}

/// The switch in a frame over the message box: the search field, then agent, model and effort each in a row, what Enter does,
/// and what can be done with the conversation. What runs now is underlined, what is in hand is filled. Typed, everything that
/// is found. The person's own words stay under it. Gives the row it begins on.
fn panel(app: &App, frame: &mut Frame, x: u16, base: u16, w: u16) -> u16 {
    let PanelAt { top, inner, under, floats, words } = panel_at(app, base, w, frame.area().height);
    // the frame stands in line with the text round it, as the person's words under it do. A narrow window has no columns to give for
    // it: there it stands on the window's edges, and what is in it has the text's own (54 columns are the longest row's, with its key)
    let (text, wide) = (x, w);
    let (x, w) = if w < 58 { (x, w) } else { (x + 2, w - 4) };
    // (and the keys reach no more than what stands there)
    app.panel_shows.set(if inner < 5 || w < 12 { PanelShows::Nothing } else if inner < 8 { PanelShows::Choice } else { PanelShows::All });
    // (what stands round it is only looked at: a click there closes the panel. A helper's Yes could be pressed under a box that
    // hides what it asks)
    let foot = if app.panel_shows.get() == PanelShows::Nothing { base } else { under };
    app.hits.borrow_mut().retain(|(r, _)| !Rect::new(text, grid::RULE + 1, wide, foot.saturating_sub(grid::RULE + 1)).intersects(*r));
    if app.panel_shows.get() == PanelShows::Nothing {
        clear_menu(app, frame, x, base.saturating_sub(1), w, base + 1);
        put(frame, text, base, wide, Line::styled(PANEL_LOW, Style::new().fg(Color::Yellow)));
        hit(app, x, base, w, 1, Hit::Back);
        return base;
    }
    clear_menu(app, frame, x, under, w, base + 1);
    let left = x.saturating_sub(2);
    let ground = Rect::new(left, under, w + 4, base + 2 - under).intersection(frame.area());
    let (x, w) = if floats { (x + (w - PANEL_WIDE) / 2, PANEL_WIDE) } else { (x, w) };
    clear_menu(app, frame, x, top, w, top + inner + 1);
    let left = x.saturating_sub(2);
    let outer = Rect::new(left, top, (w + 4).min(frame.area().width.saturating_sub(left)), inner + 2);
    // (a ground of its own: these inks are made for a dark one)
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(home_key()).style(HOME_TEXT.bg(SOLID_BACKGROUND)), outer);
    let esc = format!(" {}", app.keys.hint("esc", ""));
    let len = shown(&esc) as u16;
    if outer.width > len + 6 {
        put(frame, outer.right() - len - 2, top, len, Line::styled(esc, HOME_META));
        hit(app, outer.right() - len - 2, top, len, 1, Hit::Back);
    }
    frame.render_widget(Block::default().style(HOME_TEXT.bg(YOURS)), ground);
    hit(app, ground.x, under, ground.width, base + 1 - under, Hit::Back);
    let you = Span::styled(format!("{:<1$}", "❯", GUTTER), home_key().bold());
    if words.is_empty() { put(frame, text, under, wide, Line::from(vec![you, Span::styled(format!("Message {}…", app.agent_name()), HOME_META)])); }
    else {
        put(frame, text, under, wide, Line::from(you));
        for (k, row) in words.into_iter().enumerate() { put(frame, text + GUTTER as u16, under + k as u16, wide.saturating_sub(GUTTER as u16), Line::from(row)); }
    }

    let first = top + 1;
    search_field(app, frame, x, first, w);
    let says = app.switch_line();
    let last = top + inner;
    if !app.input.text.is_empty() {
        let from = first + 1 + u16::from(inner >= 14);
        find(app, frame, Rect::new(x, from, w, last - from), matches!(says, Some(Err(_))));
        says_line(app, frame, x, last, w, says, true);
        return top;
    }
    let does = app.ribbon_does();
    let about = u16::from(inner >= 6);
    let room = (does.len() as u16).min(inner.saturating_sub(6 + about));
    let spare = inner - 5 - about - room - u16::from(room > 0);
    let at = first + 1 + u16::from(spare > 0);
    choose(app, frame, x, at, w, about > 0, matches!(says, Some(Err(_))));
    let at = at + 3 + about + u16::from(spare > 1);
    // (with something to do in hand, Enter does that)
    says_line(app, frame, x, at, w, says, room == 0 || !does.iter().any(|(what, ..)| app.ribbon_row == crate::Row::Does(*what)));
    if room == 0 { return top; }
    put(frame, left + 1, at + 1, outer.width.saturating_sub(2), Line::styled("─".repeat(outer.width.saturating_sub(2) as usize), Style::new().fg(Color::Indexed(240))));
    let doing = does.iter().position(|(what, ..)| app.ribbon_row == crate::Row::Does(*what));
    let skip = doing.unwrap_or(0).saturating_sub(room as usize - 1).min(does.len() - room as usize);
    for (k, (name, _, why)) in does.iter().enumerate().skip(skip).take(room as usize) {
        let (on, row) = (doing == Some(k), at + 2 + (k - skip) as u16);
        let style = match (why, on) { (Some(_), _) => HOME_META, (_, true) => HOME_TEXT.bold(), _ => HOME_TEXT };
        if on { mark(frame, x, row, w); }
        put(frame, x, row, w, on_ground(menu_line(vec![Span::styled(if on { "› " } else { "  " }, home_key().bold()), Span::styled(*name, style)], &app.does_right(name), w, on)));
        hit(app, x, row, w, 1, Hit::RibbonRow(crate::Row::Does(*name)));
    }
    top
}

/// The row in hand, marked from one edge of the panel's frame to the other.
fn mark(frame: &mut Frame, x: u16, y: u16, w: u16) {
    let row = Rect::new(x.saturating_sub(1), y, w + 2, 1).intersection(frame.area());
    frame.buffer_mut().set_style(row, Style::new().bg(HOME_SELECTED));
}

/// A menu's line without the menu's ground: the panel has its own.
fn on_ground(mut line: Line<'static>) -> Line<'static> {
    line.style.bg = None;
    line
}

fn search_field(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16) {
    app.input.draw_field(frame, Rect::new(x, y, w, 1));
    if app.input.text.is_empty() { put(frame, x + 3, y, w.saturating_sub(3), Line::styled("Find a model, a command, a thread or a file", HOME_META)); }
    hit(app, x, y, w, 1, Hit::Search);
}

/// What Enter does with the choice in hand, or why it does nothing.
fn says_line(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, says: Option<Result<String, String>>, enter: bool) {
    let Some(says) = says else { return };
    let (says, style, does) = says.map_or_else(|why| (why, Style::new().fg(Color::Yellow), String::new()), |says| (says, HOME_TEXT, if enter { app.keys.hint("enter", "switch") } else { String::new() }));
    let len = (shown(&does) as u16).min(w);
    let room = w.saturating_sub(len + 3);
    // (its first sentence where both don't fit)
    let first = says.split_inclusive(". ").next().unwrap_or(&says).trim_end();
    let words = if shown(&says) <= room as usize { says.clone() } else { first.to_string() };
    put(frame, x + 2, y, room, Line::styled(words, style));
    if len > 0 {
        put_right(frame, x, y, w, Line::styled(does, home_key()));
        hit(app, x + w - len, y, len, 1, Hit::RibbonRow(crate::Row::Model));
    }
}

/// Agent, model and effort, and with `about` what the model in hand is for; `refused`: the line below says why it can't be taken.
fn choose(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, about: bool, refused: bool) {
    let (agents, (ai, _), session) = (app.ribbon_agents(), app.ribbon, &app.session);
    // (one picked to take over with the next message doesn't run yet)
    let own = agents.get(ai) == Some(&session.agent) && session.runs() == session.agent;
    let (families, held) = app.ribbon_families();
    let runs = current_model(&session.models_of(&session.agent), &session.model).filter(|_| own);
    let agent = agents.get(ai).cloned().unwrap_or_default();
    let listed = session.models_of(&agent);
    let off = |i: usize| listed.get(i).is_some_and(|m| app.model_why(&agent, m).is_some());
    let models = families.iter().map(|(name, es)| {
        // (the family in hand keeps its effort when it is clicked)
        let at = es.iter().map(|(_, i)| *i).find(|i| *i == app.ribbon.1).unwrap_or(es[0].1);
        (if name.is_empty() { "default".into() } else { name.clone() }, es.iter().any(|(_, i)| Some(*i) == runs), es.iter().all(|(_, i)| off(*i)), Hit::Model(at))
    }).collect();
    let mut rows = vec![
        (crate::Row::Agent, "Agent", agents.iter().enumerate().map(|(i, a)| (a.clone(), a == session.runs(), app.limit_of(a, "").is_some(), Hit::Agent(i))).collect::<Vec<_>>(), Some(ai)),
        (crate::Row::Model, "Model", models, Some(held)),
    ];
    let efforts: Vec<_> = app.ribbon_efforts().into_iter().enumerate()
        .map(|(k, (e, i))| { let now = own && i.map_or(app.ribbon_stays() && e == session.effort, |i| Some(i) == runs); (e, now, i.is_some_and(off), Hit::Effort(k)) }).collect();
    if !efforts.is_empty() { rows.push((crate::Row::Effort, "Effort", efforts, app.ribbon_effort_at())); }
    // (one that is gone: Model is in hand again)
    let gone = matches!(app.ribbon_row, crate::Row::Does(what) if app.panel_shows.get() != PanelShows::All || !app.ribbon_does().iter().any(|(name, ..)| *name == what));
    let in_hand = if gone { crate::Row::Model } else { app.ribbon_row };
    let mut at = y;
    for (row, name, choices, picked) in rows {
        let on = in_hand == row;
        if on { mark(frame, x, at, w); }
        put(frame, x, at, 10, Line::from(vec![Span::styled(if on { "› " } else { "  " }, home_key().bold()), Span::styled(name, if on { HOME_TEXT.bold() } else { HOME_META })]));
        choices_row(app, frame, x + 10, at, w.saturating_sub(10), choices, picked, on);
        at += 1;
        // what it says is of the model, so it stands under Model; its row is kept when it says nothing, so Effort holds still
        if about && row == crate::Row::Model {
            if let Some((a, m)) = app.ribbon_chosen().filter(|(a, m)| !refused || app.model_why(a, m).is_none()) {
                let room = w.saturating_sub(11) as usize;
                let line = model_line(&app.model_says(&a, &m), app.left_words(&a, &m), room);
                put(frame, x + 11, at, w.saturating_sub(11), Line::styled(line, HOME_META));
            }
            at += 1;
        }
    }
}

/// The line under Model: what it is for, then what is left of the plan. What is left stands whole; what it is for is cut
/// at a whole word for it, and goes where not one word of it fits.
fn model_line(says: &str, left: Option<String>, room: usize) -> String {
    let Some(left) = left else { return cut_words(says, room) };
    let before = cut_words(says, room.saturating_sub(shown(&left) + 3));
    // (a first word cut in two is no word)
    let whole = says.split(' ').next().is_some_and(|first| !first.is_empty() && before.starts_with(first.trim_end_matches([',', ':', ';'])));
    if whole { format!("{before} · {left}") } else { cut(&left, room) }
}

/// As `cut`, for a sentence: it ends at a whole word, where there is one.
fn cut_words(t: &str, n: usize) -> String {
    let short = cut(t, n);
    let at_end = short == t || t.strip_prefix(short.trim_end_matches('…')).is_some_and(|rest| rest.starts_with(' '));
    match short.trim_end_matches('…').rsplit_once(' ') {
        Some((words, _)) if !at_end => format!("{}…", words.trim_end_matches([',', ':', ';'])),
        _ => short,
    }
}

#[test]
fn what_a_model_is_for_is_cut_at_a_whole_word_and_what_is_left_stands_whole() {
    let says = "The usual first choice: coding and other work in several steps.";
    let left = || Some("62% of the week left".to_string());
    assert_eq!(model_line(says, None, 25), "The usual first choice…");
    assert_eq!(model_line(says, None, 80), says);
    assert_eq!(model_line(says, left(), 48), "The usual first choice… · 62% of the week left");
    assert_eq!(model_line(says, left(), 24), "62% of the week left");
    assert_eq!(model_line("", left(), 24), "62% of the week left");
}

/// Choices beside each other, from the first that leaves the one in hand in view; what doesn't fit is counted at the end.
#[allow(clippy::too_many_arguments)]
fn choices_row(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, choices: Vec<(String, bool, bool, Hit)>, picked: Option<usize>, on: bool) {
    let more = |n: usize| if n > 0 { format!(" +{n}") } else { String::new() };
    let wide = |name: &str| (shown(name) + 2).min(w as usize);
    let last = picked.unwrap_or(0).min(choices.len().saturating_sub(1));
    let room = (w as usize).saturating_sub(shown(&more(choices.len())));
    let mut start = 0;
    while start < last && choices[start..=last].iter().map(|(n, ..)| wide(n)).sum::<usize>() > room { start += 1; }
    let (all, mut at) = (choices.len(), 0);
    for (k, (name, now, off, to)) in choices.into_iter().enumerate().skip(start) {
        let len = wide(&name).min(room);
        if at + len > room {
            put(frame, x + at as u16, y, w - at as u16, Line::styled(more(all - k), HOME_META));
            break;
        }
        let held = picked == Some(k);
        // (one that can't be chosen is grey in hand too)
        let fill = if off { Color::Indexed(245) } else { LINK };
        let mut style = if held { Style::new().fg(SOLID_BACKGROUND).bg(fill) } else if off { dim() } else { HOME_META };
        if held && on { style = style.bold(); }
        if now { style = style.underlined(); }
        let pad = if held { Style::new().bg(fill) } else { Style::new() };
        put(frame, x + at as u16, y, len as u16, Line::from(vec![Span::styled(" ", pad), Span::styled(middle(&name, len.saturating_sub(2)), style), Span::styled(" ", pad)]));
        hit(app, x + at as u16, y, len as u16, 1, to);
        at += len;
    }
}

/// What is typed, found among everything: the row in hand is kept by what it is, however the list changes under it.
fn find(app: &App, frame: &mut Frame, area: Rect, refused: bool) {
    let rows = app.panel_found();
    let at = app.found_at(&rows);
    if app.found_held.borrow().is_none() { app.found_held.replace(at.map(|i| rows[i].clone())); }
    let (lines, choices, picked) = palette_lines(app, area.width, &rows, at, refused);
    let room = area.height as usize;
    let skip = picked.saturating_sub(room / 2).min(lines.len().saturating_sub(room));
    for (row, k) in choices.into_iter().filter(|(row, _)| (skip..skip + room).contains(row)) { hit(app, area.x, area.y + (row - skip) as u16, area.width, 1, Hit::Choice(k)); }
    for (k, line) in lines.into_iter().enumerate().skip(skip).take(room) {
        let y = area.y + (k - skip) as u16;
        if at.is_some() && k == picked { mark(frame, area.x, y, area.width); }
        put(frame, area.x, y, area.width, on_ground(line));
    }
    app.found_drawn.replace(rows);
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
        put(frame, x, bottom, w, Line::styled(if !app.heads_read { "finding threads…" } else if app.show_archived { "nothing archived: ⌥H shows the rest" } else if app.session.heads.iter().all(|h| app.archived.contains(&h.id)) && !app.session.heads.is_empty() { "every thread here is archived: ⌥H shows them" } else if app.session.heads.is_empty() { "no threads here yet" } else { "Nothing matches" }, dim()));
        return bottom;
    }
    let pick = app.pick.min(heads.len() - 1);
    let fit = ((bottom as usize).saturating_sub(3) / 2).clamp(1, 12);
    let start = (pick + 1).saturating_sub(fit);
    let shown: Vec<&ConversationHead> = heads.iter().skip(start).take(fit).copied().collect();
    let top = bottom + 1 - (shown.len() * 2) as u16;
    wipe(frame, top.saturating_sub(2), bottom + 1);
    let q = app.input.text.trim().to_string();
    let mut title = vec![Span::styled(format!("{}threads in {}", if app.show_archived { "archived " } else { "" }, app.repo), dim())];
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
            crate::handoff::said(&head.asked).unwrap_or("↳ handed over")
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
    if n.busy && !n.first.text.is_empty() { n.first.draw_field(frame, Rect::new(x, bottom, w, 1)); }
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

/// Rows found: the models, the commands, each with its keys at the right, then the conversations
/// here, newest first; the words typed are lit. Drawn up from the bottom.
fn palette_card(app: &App, frame: &mut Frame, x: u16, bottom: u16, w: u16, rows: &[Go], pick: Option<usize>) -> u16 {
    let (lines, choices, picked_line) = palette_lines(app, w, rows, pick, false);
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

/// The rows found as lines under their headings, which line each stands on, and that of the one in hand. `refused`: why that
/// one can't be taken is said elsewhere.
fn palette_lines(app: &App, w: u16, rows: &[Go], pick: Option<usize>, refused: bool) -> (Vec<Line<'static>>, Vec<(usize, usize)>, usize) {
    let q = app.input.text.trim().to_string();
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut picked_line = 0;
    let mut choices = Vec::new();
    let mut under = "";
    let own = app.session.models_of(&app.session.agent);
    let runs = current_model(&own, &app.session.model).map(|i| &own[i]);
    let popups = !app.popup_choices.is_empty();
    if popups { lines.push(Line::styled("Popups", HOME_TEXT.bold())); }
    if rows.is_empty() {
        lines.push(Line::styled("Nothing matches", HOME_META));
    }
    for (k, row) in rows.iter().enumerate() {
        let on = pick == Some(k);
        let lead = Span::styled(if on { "› " } else { "  " }, home_key().bold());
        let text_style = if on { HOME_TEXT.bold() } else { HOME_TEXT };
        let heading = match row {
            _ if popups => "",
            // (those that only come close stand last, after all else)
            Go::Model(..) => if under.is_empty() || under == "Models" { "Models" } else { "Close matches" },
            Go::Draft(..) => "Recover draft · newest first",
            Go::Link(..) => "thread links and bookmarks",
            Go::Do(..) | Go::Does(_) | Go::Button(..) | Go::Popup(_) => "Commands",
            Go::Thread(_) => "Threads here",
            _ => "",
        };
        if !heading.is_empty() && heading != under {
            if k > 0 { lines.push(Line::from("")); }
            lines.push(Line::styled(heading, HOME_TEXT.bold()));
            under = heading;
        }
        if on { picked_line = lines.len(); }
        match row {
            Go::Model(agent, model) => {
                let mut l = vec![lead];
                l.extend(logo(agent));
                l.push(Span::styled(sidebar_field(agent, 10), HOME_META));
                let room = (w as usize).saturating_sub(l.iter().map(Span::width).sum::<usize>() + 12);
                let (name, why) = (middle(model, room), app.model_why(agent, model));
                let says = if on && refused { String::new() } else { app.model_says(agent, model) };
                l.extend(lit_words(&name, &q, if why.is_some() { HOME_META } else { text_style }));
                l.push(Span::styled(format!("{}{says}", " ".repeat(24usize.saturating_sub(shown(&name)).max(2))), if why.is_some() { Style::new().fg(Color::Yellow) } else { HOME_META }));
                lines.push(Line::from(l));
            }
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
                | Go::Found(label, _, _) | Go::Fact(label, _) | Go::Note(label, _) | Go::Shared(label, _) | Go::Document(label, _) => {
                let label = cut(label, (w as usize).saturating_sub(3));
                let mut l = vec![lead];
                l.extend(lit_words(&label, &q, text_style));
                lines.push(Line::from(l));
            }
            Go::Do(name, _) | Go::Does(name) => {
                let blocked = matches!(row, Go::Does(_)) && app.ribbon_does().iter().any(|(n, _, why)| n == name && why.is_some());
                let mut l = vec![lead];
                l.extend(lit_words(name, &q, if blocked { HOME_META } else { text_style }));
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
                Go::Model(a, m) if *a == app.session.agent && runs == Some(m) => "✓ Current".into(),
                Go::Does(name) => app.does_right(name),
                Go::Do(_, k) if k.contains(' ') => app.keys.shown(k),
                Go::Do(_, k) => app.keys.hint(k, "").trim_end().to_owned(),
                _ => String::new(),
            };
            *line = menu_line(std::mem::take(&mut line.spans), &key, w, on);
        }
        choices.push((lines.len() - 1, k));
    }
    (lines, choices, picked_line)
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
    let dir = app.checkout().to_path_buf();
    let facts = crate::memory::listed_in(&dir);
    *app.memory_drawn.borrow_mut() = (dir, facts.clone());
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
pub(super) fn slide(app: &App) -> f32 {
    let Some((at, opening)) = app.review_slide else { return 1.0 };
    let t = (at.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
    let e = 1.0 - (1.0 - t).powi(3);
    if opening { e } else { 1.0 - e }
}

pub const SPLIT_MIN: u16 = 96;
/// The least a thread keeps beside a review, and the narrowest screen with room for both: else the review takes it all.
const BESIDE_REVIEW: u16 = 72;
pub const REVIEW_SPLIT: u16 = BESIDE_REVIEW + 40;

/// How wide mallee is beside a review: the review keeps the larger part.
pub fn side_width(total: u16) -> u16 {
    (total * 2 / 5).clamp(40.min(total), 90)
}

/// mallee's width beside a review: as you dragged it, kept 40 columns each side at least, else side_width's.
pub fn split_side(app: &App, total: u16) -> u16 {
    beside_review(app.review_side, total)
}

fn beside_review(dragged: Option<u16>, total: u16) -> u16 {
    dragged_side(dragged, total).max(BESIDE_REVIEW.min(total))
}

#[test]
fn a_thread_beside_a_review_keeps_72_columns() {
    assert_eq!([120, 200].map(|total| beside_review(None, total)), [72, 80]);
    assert_eq!(beside_review(Some(40), 160), 72);
    assert_eq!(REVIEW_SPLIT, 112);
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
    let navigation = if left_open(app, width) { left_width(app) } else { 0 };
    let left = if app.layout.sidebar == crate::tui::Side::Left { navigation } else { 0 };
    let width = if side_open(app, width) { width - side_w(app) } else { width } - navigation;
    (left + grid::MARGIN, width.saturating_sub(grid::MARGIN * 2))
}

/// The rule between the thread and the terminal beside it: halfway, or where it was dragged.
/// A menu over the whole width has the terminal's room until it closes.
fn split_rule(app: &App, width: u16) -> Option<u16> {
    if width < SPLIT_MIN || app.overlay != Overlay::None || !app.split_terminal() || app.koala_welcome() { return None; }
    let (x, w) = workspace(app, width);
    let room = 34.min(w / 2);
    Some(app.review_side.unwrap_or(x + w / 2).clamp(x + room, x + w - room))
}

pub fn column(app: &App, width: u16) -> (u16, u16) {
    let (x, most) = workspace(app, width);
    if app.koala_welcome() { return (x, most); }
    let most = split_rule(app, width).map_or(most, |rule| rule.saturating_sub(x + 2));
    // the width said is the whole of it, the card's edges two columns out at each side included
    let w = if app.layout.width == 0 { most } else { app.layout.width.saturating_sub(4).min(most) };
    // one right edge: your words, code and the composer end where a line of prose does
    let w = w.min(READING + GUTTER as u16);
    (x + if app.layout.centered { (most - w) / 2 } else { 0 }, w)
}

/// The left sidebar's width and its rule's: as dragged, else as set, else the grid's.
pub fn left_width(app: &App) -> u16 {
    app.nav_width.unwrap_or(match app.layout.sidebar_width { 0 => grid::SIDEBAR + 1, width => width })
}

fn sidebar_prefix(app: &App) -> String {
    app.keys.pane_prefix().map(crate::keys::label).unwrap_or_else(|| app.keys.shown("ctrl-z"))
}

/// The least the thread keeps beside the sidebars: more with a terminal beside it.
pub(super) fn thread_room(app: &App, width: u16) -> u16 {
    if app.split_terminal() && width >= SPLIT_MIN { 86 } else if app.split_review() { BESIDE_REVIEW } else { 50 }
}

/// Whether the left sidebar is open with enough room beside the thread.
pub fn left_open(app: &App, width: u16) -> bool {
    app.left && !app.dash && width >= left_width(app) + thread_room(app, width) + if side_open(app, width) { side_w(app) } else { 0 }
}

/// The focused sidebar's width over the thread, its rule's too, on a screen too narrow to keep both open.
pub const LEFT_OVER: u16 = grid::SIDEBAR + 1;

/// Whether the focused sidebar is drawn over the thread: narrower than that leaves nothing of the
/// thread worth seeing, and the sidebar takes the whole screen.
pub fn left_over(app: &App, width: u16) -> bool {
    app.left_at.is_some() && !left_open(app, width) && width >= grid::SIDEBAR + 28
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
    Some(if s.conv.is_some() { format!("reading {}'s thread", s.agent) } else { format!("finding {}'s thread", s.agent) })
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

/// Seconds past midnight where you are at a unix second (from the offset `date +%z` gives, asked once).
fn local_seconds(at: i64) -> i64 {
    static OFFSET: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let off = *OFFSET.get_or_init(|| {
        let z = std::process::Command::new("date").arg("+%z").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let sign = if z.starts_with('-') { -1 } else { 1 };
        let n: i64 = z.trim_start_matches(['+', '-']).parse().unwrap_or(0);
        sign * ((n / 100) * 3600 + (n % 100) * 60)
    });
    (at + off).rem_euclid(86400)
}

fn local_hour() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    (local_seconds(now) / 3600) as u64
}

/// A unix second as a clock where you are shows it: 9:18.
// ponytail: today's offset, so a thread from across a clock change reads an hour off
pub(super) fn clock(at: i64) -> String {
    let s = local_seconds(at);
    format!("{}:{:02}", s / 3600, s % 3600 / 60)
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
        return (face.into(), format!("{} asks you", app.running_name()), Color::Yellow);
    }
    if app.session.working() {
        let quiet = app.session.changed.max(app.session.screen_moved).elapsed().as_secs().min(secs);
        if quiet >= 60 {
            return ("ʕ•ᴥ•ʔ".into(), format!("No new output for {} · check Terminal", took(quiet as i64)), Color::Yellow);
        }
        if app.session.pending.is_some() && !app.session.state.working && app.session.hook != "busy" {
            return ("ʕ•ᴥ•ʔ".into(), format!("Waiting for {}{long}", app.running_name()), BLUE);
        }
        if let Some(t) = tool.filter(|t| app.session.pending.is_none() || t.n > app.session.sent_after) {
            return ("ʕ•ᴥ•ʔ┐".into(), format!("{}{long}", running(&t.text).0), BLUE);
        }
        let live = &app.session.state.live;
        if crate::live::TOOL_VERBS.iter().any(|v| live.doing.starts_with(v)) {
            return ("ʕ•ᴥ•ʔ┐".into(), format!("{}{long}", live.doing), BLUE);
        }
        if !live.writing.is_empty() && app.session.screen_moved.elapsed().as_secs() < 5 {
            return ("ʕ•ᴗ•ʔ".into(), format!("Writing reply{long}"), Color::Green);
        }
        if let Some(t) = last_tool.filter(|t| matches!(t.status.as_str(), "rejected" | "interrupted" | "error") && app.session.pending.is_none()) {
            return ("!".into(), format!("Last tool {} · {} active{long}", t.status, app.session.runs()), Color::Yellow);
        }
        // the agent's own word for it where its screen says one (Synthesizing…), as it says it
        let what = if live.doing.is_empty() { "Working".to_string() } else { format!("{}…", live.doing) };
        let long = if live.detail.is_empty() { long } else { format!("{long}  ·  {}", live.detail.replace(" · ", "  ·  ")) };
        return ("ʕ•ᴥ•ʔ".into(), format!("{what}{long}"), BLUE);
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
                Some(("working", _)) => (format!("{} working", spin()), BLUE),
                Some(("done", _)) => ("✓ done".to_string(), Color::Green),
                // (a machine away: what it did when last seen, not what it does)
                _ if up && wt.windows.iter().any(|x| x.working) => (format!("{} working", spin()), BLUE),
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
    let visible: Vec<String> = m.worktrees.iter().filter(|wt| drawn[start..end].contains(&PlaceRow::Checkout(crate::place_target("local", wt)))).map(|wt| wt.path.clone()).collect();
    app.watch.lock().unwrap().3 = visible;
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
        let mut l = logo(app.session.runs());
        l.extend([Span::styled(app.running_name().to_string(), Style::new().fg(color(app.session.runs())).bold()), Span::styled(if app.session.working() { "   working" } else { "   at rest" }, dim())]);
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
                    "queued" => "queued".into(),
                    "asks" => format!("asks you{}", helper_wait(app, &t.pane)),
                    "done" => "✓ done".into(),
                    "ended" => t.limit().unwrap_or("ended").into(),
                    _ => "at rest".into(),
                };
                if k > 0 {
                    y += 1;
                }
                let mut l = logo(&t.agent);
                let room = (w as usize).saturating_sub(l.iter().map(Span::width).sum());
                l.push(Span::styled(middle(&t.name, room), Style::new().fg(color(&t.agent)).bold()));
                let free = room.saturating_sub(Span::raw(&t.name).width());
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

/// Thread and documents over the main pane, with checkout controls in the space left.
fn title(app: &App, frame: &mut Frame, x: u16, w: u16) {
    rule_under_tabs(frame, x, w);
    let w = right_button(app, frame, x, w);
    let mut edge = x + w;
    let labels = app.labels();
    let mut room = app.tab_action_space(w, &labels);
    let branch = app.canvas_on() && !app.session.branch.is_empty();
    let wt = app.world.as_ref().and_then(|m| m.here(&app.session.root.to_string_lossy()));
    // the worktree by the name the person gave it, else its folder's, and the machine where it is another one: in both layouts
    let name = wt.map(|wt| {
        let on = if !wt.machine.is_empty() && wt.machine != "local" { format!("@{}", wt.machine) } else { String::new() };
        format!("{}{on}", wt.label.as_deref().unwrap_or(&wt.name))
    });
    let name = name.as_deref().unwrap_or(&app.session.branch);
    let show_subs = !side_open(app, frame.area().width);
    // the sidebar says it where it is open
    let focus = if left_open(app, frame.area().width) { None } else { app.in_focus() };
    let mut item = |text: String, style: Style, action: Hit, after: &str| {
        if room < 6 { return; }
        let text = if matches!(action, Hit::Machines) && branch {
            let space = (room as usize).saturating_sub((shown(name) + 7).min(21));
            let summary = text.split_once(" · ").map_or(&*text, |(_, state)| state);
            if shown(&text) <= space { text }
            else if shown(summary) <= space { summary.to_owned() }
            else if space >= 7 { "Remotes".into() }
            else { return; }
        } else { cut(&text, room as usize) };
        let mut line = Line::styled(text, style);
        // `after` in grey before the ▾, where all of it has room with the gap the tabs keep from it
        if !after.is_empty() && line.width() + shown(after) + 4 <= room as usize {
            let words = line.to_string();
            line = Line::from(vec![Span::styled(words.trim_end_matches(" ▾").to_owned(), style), Span::styled(format!(" {after}"), grey()), Span::styled(" ▾", style)]);
        }
        let len = line.width() as u16;
        edge -= len;
        put(frame, edge, 0, len, line);
        hit(app, edge, 0, len, 1, action);
        edge = edge.saturating_sub(3);
        room = room.saturating_sub(len + 3);
    };
    if !matches!(app.overlay, Overlay::None | Overlay::Modes | Overlay::Split(_) | Overlay::Palette | Overlay::Ribbon) {
        item(app.keys.hint("esc", "back"), grey(), Hit::Back, "");
    }
    if let Some(only) = focus {
        item(format!("⑂ {} ×", only.name), grey(), Hit::Leader('f'), "");
    }
    let subs = app.session.tabs.get(1..).unwrap_or_default();
    if !subs.is_empty() && show_subs {
        let asks = subs.iter().filter(|t| t.state == "asks").count();
        if asks > 0 {
            item(format!("{asks} waiting"), Style::new().fg(Color::Yellow).bold(), Hit::Subs, "");
        } else {
            let working = subs.iter().filter(|t| t.state == "working").count();
            item(format!("{working}/{} active", subs.len()), grey(), Hit::Subs, "");
        }
    }
    if (branch || w >= 72) && let Some(m) = &app.world
        && let Some(status) = machine_status(&m.standing.machines, app.checking_machines) {
        item(status, HOME_META, Hit::Machines, "");
    }
    if branch {
        let after = if wt.is_some_and(|wt| wt.label.as_deref().unwrap_or(&wt.name) != app.session.branch) { &*app.session.branch } else { "" };
        item(format!("⑂ {name} ▾"), home_key(), Hit::Leader('w'), after);
    } else if !name.is_empty() {
        item(format!("{name} ▾"), grey(), Hit::Leader('w'), "");
    }
    let end = app.tab_line(frame, x, edge.saturating_sub(x), labels);
    // the folder has the end of the line in koala's home
    let edge = Some(app.tabs.line.get().right()).filter(|e| *e < edge).map_or(edge, |e| e.saturating_sub(3));
    // its mood when it has something to say (a recap opens from it), after the tabs where there is room;
    // while it works or starts that is said at the bottom
    let (_, says, c) = mood(app);
    if app.current_sub().is_none() && !(loading(app) && app.session.state.asks.is_none())
        && !matches!(says.as_str(), "" | "at rest" | "hi") && edge >= end + 5 + shown(&says) as u16 {
        let w = edge - end - 3;
        put(frame, end + 3, 0, w, Line::styled(format!("● {says}"), Style::new().fg(c)));
        if app.session.recap.is_some() { hit(app, end + 3, 0, w, 1, Hit::Recap); }
    }
}

/// ◨ at the tab line's right end opens and closes the right sidebar, as ⌃Z i; the width left of it.
pub(super) fn right_button(app: &App, frame: &mut Frame, x: u16, w: u16) -> u16 {
    if w < 24 { return w; }
    let style = if app.right.is_some() { Style::new().fg(accent()) } else { grey() };
    put(frame, x + w - 1, 0, 1, Line::styled("◨", style));
    hit(app, x + w - 1, 0, 1, 1, Hit::Leader('i'));
    w - 4
}

/// The rule from the sidebar's to the edge, level with the sidebar's own; the tab line lights the part under its tab.
pub(super) fn rule_under_tabs(frame: &mut Frame, x: u16, w: u16) {
    let w = w + grid::MARGIN * 2;
    put(frame, x - grid::MARGIN, grid::RULE, w, Line::styled("─".repeat(w as usize), branch()));
}

pub(super) fn layout_editor(app: &App, edit: &crate::tui::Editor, frame: &mut Frame) {
    use ratatui::crossterm::event::KeyCode;
    use crate::tui::{Page, PAGES};
    app.hits.borrow_mut().clear();
    let area = frame.area();
    let searching = edit.search.is_some();
    let window_cards = !searching && edit.page == Page::Window && area.width >= 96 && area.height >= 20;
    let (w, h) = (area.width.min(if window_cards { 110 } else { 86 }), area.height.min(if window_cards { 28 } else { 26 }));
    let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
    wipe(frame, rect.y, rect.bottom()); // its whole rows: beside it only halves of words would be left
    if w < 18 || h < 7 {
        let label = app.keys.layout.hint(&app.keys, KeyCode::Esc, "cancel");
        actions(app, frame, 0, 0, w, &[(&label, Hit::LayoutKey(KeyCode::Esc))]);
        return;
    }
    let active = home_key().bold();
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
    let list_w = if window_cards { width * 52 / 100 } else { width };
    let count = bottom.saturating_sub(first + 1 + pad) as usize;
    let start = edit.selected.saturating_sub(count / 2).min(edit.rows.len().saturating_sub(count));
    if edit.rows.is_empty() && count > 0 {
        put(frame, x, first, list_w, Line::styled("No matching settings", HOME_META));
    }
    let desc_of = |label: &str| match label {
        "Tabs" => Some("top, bottom or hidden"),
        "Tab state sign" => Some("◆ waits for you  ● works  ✓ done  ✕ failed"),
        "Tab agent name" => Some("the agent's name after the title"),
        "Tab number" => Some("its number, for ⌃Q 1–9"),
        "Tab project name" => Some("the project, before the title"),
        "Tab machine name" => Some("⌂ and its name: always, only if another, off"),
        "Tab title width" => Some("longest title: 10–40, 0 for all of it"),
        "+ New tab button" => Some("+ New tab at the right end"),
        _ => None,
    };
    let mut row_y = first;
    for (i, row) in edit.rows.iter().enumerate().skip(start) {
        if row_y >= first + count as u16 { break; }
        let label = &row.label;
        let value = match row.value.as_str() {
            "true" => "on", "false" => "off",
            "0" if matches!(row.label.as_str(), "Sidebar width" | "Maximum rows") => "auto",
            "0" if row.label == "Thread width" => "full",
            "0" if row.label == "Tab title width" => "all",
            "another" if row.label == "Tab machine name" => "only if another",
            "" => "default", v => v,
        };
        let selected = edit.selected == i;
        let text = if selected { HOME_TEXT.bold() } else { HOME_TEXT };
        let value = if searching { String::new() }
            else if selected { format!("‹ {value} ›") } else { format!("  {value}  ") };
        let size = (shown(&value) as u16).min(list_w.saturating_sub(4));
        let line = Line::from(vec![
            Span::styled(if selected { "› " } else { "  " }, active),
            Span::styled(sidebar_field(label, (list_w - size - 2) as usize), text),
            Span::styled(value, if selected { active } else { HOME_META }),
        ]);
        put(frame, x, row_y, list_w, if selected { line.bg(HOME_SELECTED) } else { line });
        if searching {
            hit(app, x, row_y, list_w, 1, Hit::LayoutRow(i, KeyCode::Enter));
        } else {
            hit(app, x, row_y, list_w, 1, Hit::LayoutRow(i, KeyCode::Char(' ')));
            hit(app, x + list_w - size, row_y, 2, 1, Hit::LayoutRow(i, KeyCode::Left));
            hit(app, x + list_w - 2, row_y, 2, 1, Hit::LayoutRow(i, KeyCode::Right));
        }
        row_y += 1;
        if selected && !searching && row_y < first + count as u16 && let Some(d) = desc_of(label) {
            put(frame, x + 2, row_y, list_w.saturating_sub(2), Line::styled(cut(d, list_w.saturating_sub(2) as usize), HOME_META));
            row_y += 1;
        }
    }
    if window_cards {
        let cx = x + list_w + 3;
        let cw = width.saturating_sub(list_w + 3);
        let l = &app.layout;
        let sample_tab = |title: &str, agent: &str, st: &str, n: &str, machine: Option<&str>| {
            let mut s = String::new();
            if l.tabs_number { s.push_str(&format!("{n} ")); }
            if l.tabs_state { s.push_str(&format!("{st} ")); }
            if l.tabs_project { s.push_str("shop "); }
            let max_w = if l.tabs_width == 0 { usize::MAX } else { l.tabs_width as usize };
            s.push_str(&cut(title, max_w));
            if l.tabs_agent { s.push_str(&format!(" {agent}")); }
            match l.tabs_machine {
                crate::tui::MachineTag::Off => {}
                crate::tui::MachineTag::Another => if let Some(m) = machine { s.push_str(&format!(" ⌂ {m}")); },
                crate::tui::MachineTag::Always => s.push_str(&format!(" ⌂ {}", machine.unwrap_or("this computer"))),
            }
            s
        };
        let mut bar = format!(" {} ×  {}", sample_tab("Fix empty search", "claude", "✓", "1", None), sample_tab("Add docs", "codex", "◆", "2", Some("box")));
        if l.tabs_new_button { bar.push_str("  + ▾"); }
        let bar_line = cut(&bar, cw.saturating_sub(4) as usize);
        // the keys' row right above `bottom` is as wide as the page: the boxes end before it
        let preview_h = 10.min(bottom.saturating_sub(first + 1));
        let prect = Rect::new(cx, first, cw, preview_h);
        frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(home_key()).title(" Live preview "), prect);
        let px = prect.x + 2;
        let pw = prect.width.saturating_sub(4);
        let mut py = prect.y + 1;
        for (mode, label) in [(crate::tui::Bar::Top, "top"), (crate::tui::Bar::Bottom, "bottom"), (crate::tui::Bar::Hidden, "hidden")] {
            let need = if mode == crate::tui::Bar::Hidden { 2 } else { 3 };
            if py + need > prect.bottom().saturating_sub(1) { break; }
            let on = l.tabs == mode;
            put(frame, px, py, pw, Line::styled(label, if on { active } else { HOME_META }));
            py += 1;
            let bar_style = if on { HOME_TEXT.bg(HOME_SELECTED) } else { HOME_META };
            match mode {
                crate::tui::Bar::Top => {
                    put(frame, px, py, pw, Line::styled(sidebar_field(&bar_line, pw as usize), bar_style));
                    put(frame, px, py + 1, pw, Line::styled("the thread, its files and diffs", HOME_META));
                    py += 2;
                }
                crate::tui::Bar::Bottom => {
                    put(frame, px, py, pw, Line::styled("the thread, its files and diffs", HOME_META));
                    put(frame, px, py + 1, pw, Line::styled(sidebar_field(&bar_line, pw as usize), bar_style));
                    py += 2;
                }
                crate::tui::Bar::Hidden => {
                    put(frame, px, py, pw, Line::styled("the thread's own row shows its title", if on { HOME_TEXT } else { HOME_META }));
                    py += 1;
                }
            }
        }
        let ay = prect.bottom() + 1;
        let ah = bottom.saturating_sub(ay + 1);
        if ah >= 8 {
            let arect = Rect::new(cx, ay, cw, ah);
            frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(branch()).title(" Adding and moving "), arect);
            let ax = arect.x + 2;
            let aw = arect.width.saturating_sub(4);
            let prefix = sidebar_prefix(app);
            let rows_k = [
                (app.keys.hint("prefix c", "").trim_end().to_owned(), "new tab: thread, terminal, elsewhere"),
                (format!("{prefix} 1–9"), "go to a tab"),
                (app.keys.hint("prefix l", "").trim_end().to_owned(), "back to the last one"),
                (app.keys.hint("prefix ,", "").trim_end().to_owned(), "give it your own name"),
                (app.keys.hint("prefix !", "").trim_end().to_owned(), "move a pane into a tab of its own"),
            ];
            for (i, (k, d)) in rows_k.iter().enumerate() {
                if arect.y + 1 + i as u16 >= arect.bottom() - 1 { break; }
                let kw = shown(k);
                put(frame, ax, arect.y + 1 + i as u16, aw, Line::from(vec![
                    Span::styled(format!("{k}{}", " ".repeat(9usize.saturating_sub(kw))), active),
                    Span::styled(cut(d, aw.saturating_sub(9) as usize), HOME_META),
                ]));
            }
            if arect.bottom() >= arect.y + 9 {
                put(frame, ax, arect.bottom() - 2, aw, Line::styled(cut("mallee layout set tabs bottom", aw as usize), HOME_META));
            }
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
        let help = if searching { format!("{nav} select   {tabs}") }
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

fn shortcut_rows(keys: &crate::keys::Keys, vim_keys: bool, query: &str, w: u16) -> Vec<Line<'static>> {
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
        ("Keyboard shortcuts", "f1"), ("Palette · empty draft", "ctrl-k"), ("Agent and model", "ctrl-p"),
        ("Send or steer", "enter"), ("New line", "shift-enter"), ("New line", "ctrl-j"),
        ("Queue message", "alt-enter"), ("Recover queued message", "alt-up"), ("Mention file", "@"),
        ("Stop agent · empty draft", "esc"), ("Clear, stop or quit twice", "ctrl-c"),
    ], true);
    let mut edit = vec![
        ("Clear draft", "ctrl-u"), ("Cut to line end", "ctrl-k"), ("Line start / end", "ctrl-a / ctrl-e"),
        ("Move by word", "alt-left / alt-right"),
    ];
    if vim_keys {
        edit.extend([("Normal mode", "esc"), ("Insert text", "i / a / o"), ("Visual selection", "v / V"), ("Undo / redo", "u / ctrl-r")]);
    }
    group("Edit draft", &edit, true);
    let mut chord_group = |title: &str, chords: &crate::keys::Chords, tabs: bool, local: bool| {
        let entries = chords.help(local.then_some(keys));
        let mut entries: Vec<_> = entries.iter().map(|(a, b)| (*a, b.as_str())).collect();
        if tabs && !entries.iter().any(|(_, k)| *k == "1–9") { entries.push(("Select tab", "0–9")); }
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

pub(super) fn help(help: &mut crate::Help, keys: &crate::keys::Keys, vim_keys: bool, frame: &mut Frame) {
    let area = frame.area();
    help.refresh = None;
    let (w, h) = (area.width.min(64), area.height.min(24));
    if w < 8 || h < 5 { return; }
    let rect = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
    wipe(frame, rect.y, rect.bottom()); // its whole rows: beside it only halves of words would be left
    let query = help.filter.to_lowercase();
    let (label, rows, hint) = match &help.hooks {
        Some(status) => ("Agent hooks", hook_rows(status, &query, w as usize - 4), keys.hint("enter", "refresh")),
        None => ("Shortcuts", shortcut_rows(keys, vim_keys, &query, w), keys.hint("up / down", "scroll")),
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

/// ⌃Z's keys, down the left column then the right: what the app can open or change from anywhere.
fn leader_rows(app: &App) -> Vec<(char, String)> {
    let sidebar = if app.left_at.is_some() || left_open(app, app.cols) { "Hide sidebar" } else { "Show sidebar" };
    let mode = if app.canvas_on() { "Switch to Chat" } else { "Switch to Canvas" };
    let stats = if app.layout.thread().turn_stats { "Hide turn stats" } else { "Show turn stats" };
    let mut rows = vec![('p', "Projects"), ('w', "Switch worktree"), ('n', "New worktree"), ('s', "Branch stack"),
        ('b', sidebar), ('e', "Focus sidebar"), ('i', "Right sidebar"), ('v', "Review changes"), ('x', "Inbox"), ('g', "Agents, board, memory"),
        ('j', "Jobs and servers"), ('u', "Popups"), ('k', "Open in the browser"), ('o', "Agent terminal"), ('$', "Shell"), ('/', "Agent commands"),
        ('c', mode), ('y', stats), (':', "Commands"), (',', "Layout"), ('?', "Keyboard shortcuts")];
    if app.session.disconnected() { rows.push(('r', "Reconnect")); }
    if app.outgoing.is_some() { rows.push(('d', "Recover draft")); }
    let own = app.layout.buttons.iter().filter(|_| !app.session.home()).zip('1'..='9').map(|(b, key)| (key, b.label.clone()));
    rows.into_iter().map(|(key, label)| (key, label.to_owned())).chain(own).collect()
}

pub(super) fn workspace_popup(app: &App, frame: &mut Frame) {
    let area = frame.area();
    if area.width < 8 || area.height < 4 { return; }
    let pane_title;
    let (title, width, height) = if app.prefix {
        pane_title = format!(" Tabs and panes · {} ", sidebar_prefix(app));
        (pane_title.as_str(), 46, 13)
    } else if app.jobs.is_some() {
        (" Jobs · mallee run ", 72, crate::terminals::popup_height(app))
    } else {
        pane_title = format!(" Projects & tools · {} ", app.keys.shown("ctrl-z"));
        (pane_title.as_str(), 60, 2 + leader_rows(app).len().div_ceil(2) as u16)
    };
    let (w, h) = (width.min(area.width), height.min(area.height));
    let rect = if app.jobs.is_some() && !app.prefix {
        // at the bottom right of the main area, a blank row over the status line; over the sidebar only when the main area is a sliver
        let (mx, mw) = workspace(app, crate::right::main_width(app, area.width));
        let w = w.min(mw.max(56));
        let foot = area.height - 1 - footer_spacing(area.height).1;
        let h = h.min(foot);
        Rect::new((mx + mw).saturating_sub(w), foot - h, w, h)
    } else { Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h) };
    let w = rect.width;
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
            [('g', "Browse files"), ('X', "Close thread tab")],
            [('C', "New shell tab"), ('T', "Terminal beside")],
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
    } else if app.jobs.is_some() {
        crate::terminals::jobs_popup(app, frame, rect);
    } else {
        let rows = leader_rows(app);
        let (half, col) = (rows.len().div_ceil(2), w / 2);
        for (i, (key, label)) in rows.into_iter().enumerate() {
            let (at, row) = (x + (i / half) as u16 * col, y + (i % half) as u16);
            if row + 1 >= rect.bottom() { continue; }
            let shown = if key.is_ascii_digit() { key.to_string() } else { app.keys.workspace.shown(key) };
            let label = cut(&label, col.saturating_sub(5) as usize);
            put(frame, at, row, col, Line::from(vec![Span::styled(format!("{shown:1}   "), Style::new().fg(accent()).bold()), Span::raw(label)]));
            hit(app, at, row, col, 1, Hit::Shortcut(key));
        }
    }
}

/// A native thread title wins over the first request. Ignore handoff boilerplate.
pub(super) fn conversation_title(app: &App) -> Option<String> {
    let named = app.session.named.trim();
    if !named.is_empty() { return Some(named.into()); }
    if let Some(c) = &app.session.conv && !is_handoff(&c.asked) && let Some(words) = request_title(&c.asked) { return Some(words); }
    // a handed one is named by what was said with the handoff, as the threads list names it; the
    // conversation it carried on from only when nothing was
    app.session.live.values().map(|t| &**t).find_map(asked_words).or_else(|| app.session.before.iter().find_map(asked_words))
}

/// What a turn asked, in a line, for a title: a handoff's own words (none when it said nothing with it).
fn asked_words(t: &crate::types::Turn) -> Option<String> {
    if t.kind != "asked" { return None; }
    let text = if is_handoff(&t.text) { crate::handoff::said(&t.text)? } else { &t.text };
    request_title(text)
}

/// As the threads list makes it, so the title stays the same once the thread is found on disk.
fn request_title(text: &str) -> Option<String> {
    let line = mallee::readers::title(text);
    let line = mallee::compose::title(mallee::plan::title(&line));
    (!line.is_empty() && !line.starts_with(['[', '/'])).then(|| line.into())
}

/// The subs' sidebar's columns, its rule included.
pub const SIDE: u16 = 36;

/// The agents' sidebar's width, as dragged, else SIDE; two fifths of the screen while it holds a plan.
pub fn side_w(app: &App) -> u16 {
    if plan_shown(app).is_some() || app.note_open.is_some() { return (app.cols * 2 / 5).clamp(SIDE, 90); }
    app.agents_width.unwrap_or(SIDE)
}

/// The agent's plan for review, while it is not started nor closed: shown in the right sidebar.
pub fn plan_shown(app: &App) -> Option<mallee::plan::Plan> {
    // never started from beside a page
    if app.page.is_some() { return None; }
    app.session.plan().filter(|p| app.plan_closed.as_ref() != Some(&p.key()))
}

/// Whether the right sidebar can show: a conversation (not the home or the dash), room for it.
pub fn side_fits(app: &App, width: u16) -> bool {
    // on the home only a note opened there
    !app.dash && (!app.session.home() || app.note_open.is_some()) && width >= 100
}

/// Whether it shows: it can, and ⌃S has not closed it.
pub fn side_open(app: &App, width: u16) -> bool {
    app.right.is_none() && side_fits(app, width) && (plan_shown(app).is_some() || app.note_open.is_some() || app.agents_open.unwrap_or(app.session.tabs.len() >= 2))
}

/// A note beside the thread, as the plan is: its title, version and writer, its text.
pub(super) fn note_side(app: &App, frame: &mut Frame, file: &std::path::Path) {
    let (title, said, body) = mallee::notes::shown(file).unwrap_or_else(|| (String::new(), String::new(), format!("{} is gone", file.display())));
    doc_side(app, frame, vec![], &title, &said, &body, None);
}

/// Why Start doesn't go yet, as a yes to a question doesn't.
pub const PLAN_UNSEEN: &str = "Read to the end of the plan first, then Start.";

/// The agent's plan for review beside the thread, as claude's own sidebar has it: the plan, Start under it.
fn plan_side(app: &App, frame: &mut Frame, plan: &mallee::plan::Plan) {
    let drawn = app.session.plan_and_text();
    // ponytail: laid out at each draw (a plan is a page or two); kept if one grows long
    doc_side(app, frame, logo(&plan.agent), &format!("{}'s plan", plan.agent), "for review", drawn.as_ref().map_or("", |(_, t)| t.as_str()), Some(("[ Start ]", Hit::PlanStart, "click a line to comment on it")));
    *app.plan_drawn.borrow_mut() = drawn;
}

/// The right panel's edges: its rule from the top, dragged from anywhere on it, and the tab line's rule carried over it.
fn panel_edge(app: &App, frame: &mut Frame, x: u16, w: u16) {
    let h = frame.area().height;
    for y in 0..h { put(frame, x, y, 1, Line::styled("│", branch())); }
    hit(app, x, 0, 1, h, Hit::Edge(crate::Edge::Agents));
    put(frame, x + 1, grid::RULE, w.saturating_sub(1), Line::styled("─".repeat(w.saturating_sub(1) as usize), branch()));
}

/// A document in the right panel: a title (an agent's mark before it), a word after it, its markdown, an action at its foot.
fn doc_side(app: &App, frame: &mut Frame, mut head: Vec<Span<'static>>, title: &str, said: &str, text: &str, act: Option<(&str, Hit, &str)>) {
    let full = frame.area();
    let side = if app.right.is_some() { crate::right::width(full.width) } else { side_w(app) };
    let x0 = full.width - side;
    let (x, w) = (x0 + 2, side - 4);
    let bottom = full.height.saturating_sub(1);
    if app.right.is_none() {
        panel_edge(app, frame, x0, side);
    }
    put(frame, x, grid::RULE + 1, w.saturating_sub(2), {
        head.extend([Span::styled(cut(title, (w as usize).saturating_sub(6)), Style::new().bold()), Span::styled(format!("  {said}"), dim())]);
        Line::from(head)
    });
    put(frame, x + w - 1, grid::RULE + 1, 1, Line::styled("×", dim()));
    hit(app, x + w - 1, grid::RULE + 1, 1, 1, Hit::PlanClose);
    let mut lines = Vec::new();
    said_lines(Content { chat: false, thread: app.layout.thread(), copy: "", hang: false }, text, w as usize, &mut lines);
    // the plan's lines, as said, for a click to comment on one; the one commented on lit
    let pick = act.is_some();
    let said: Vec<String> = if pick { lines.iter().map(|l| mallee::plan::quote(text, &l.spans.iter().map(|s| s.content.as_ref()).collect::<String>())).collect() } else { vec![] };
    let tall: Vec<usize> = if pick { lines.iter().map(|l| Paragraph::new(l.clone()).wrap(Wrap { trim: false }).line_count(w).max(1)).collect() } else { vec![] };
    if let Some(on) = app.plan_pick().filter(|_| pick) {
        for (l, t) in lines.iter_mut().zip(&said) {
            if t == on { *l = l.clone().bg(Color::Indexed(236)); }
        }
    }
    let body = Paragraph::new(lines).wrap(Wrap { trim: false });
    let (rows, all) = (bottom.saturating_sub(7), body.line_count(w));
    // (another plan begins at its top, whatever was read of the one before)
    if pick && app.plan_seen.borrow().text != text {
        *app.plan_seen.borrow_mut() = crate::PlanSeen { text: text.into(), ..Default::default() };
        app.plan_scroll.set(0);
    }
    let top = app.plan_scroll.get().min(all.saturating_sub(rows as usize));
    app.plan_scroll.set(top);
    let below = all.saturating_sub(top + rows as usize);
    if pick && !covered(app, full.width) {
        let seen = &mut *app.plan_seen.borrow_mut();
        if seen.wide != w { (seen.wide, seen.rows) = (w, 0); }
        if top <= seen.rows { seen.rows = seen.rows.max(top + rows as usize); }
        seen.whole |= seen.rows >= all;
    }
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
        if !app.plan_seen.borrow().whole { put(frame, x, bottom.saturating_sub(1), label.chars().count() as u16, Line::styled(label.to_string(), dim())); }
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
    if let Some(plan) = plan_shown(app) {
        return plan_side(app, frame, &plan);
    }
    let full = frame.area();
    let side = side_w(app);
    let x0 = full.width - side;
    let (x, w) = (x0 + 2, (side - 3) as usize);
    let bottom = full.height.saturating_sub(1);
    panel_edge(app, frame, x0, side);
    let subs = app.session.tabs.get(1..).unwrap_or_default();
    let n = |s: &str| subs.iter().filter(|t| t.state == s).count();
    let mut head = vec![Span::styled("agents", Style::new().bold())];
    let said: Vec<String> = [("asks", n("asks")), ("working", n("working")), ("queued", n("queued")), ("done", n("done"))].iter().filter(|(_, k)| *k > 0).map(|(s, k)| format!("{k} {s}")).collect();
    if !said.is_empty() {
        head.push(Span::styled(format!("  {}", said.join(" · ")), Style::new().fg(if n("asks") > 0 { Color::Yellow } else { Color::DarkGray })));
    }
    put(frame, x, grid::RULE + 1, w as u16, Line::from(head));
    let board = &app.session.board;
    let mut y = 4u16;
    // the board, where there is one, keeps the rows it needs under the agents
    let board_rows = if board.is_empty() { 0 } else { 3 + board.len() as u16 + board.iter().filter(|b| b.done && !b.came_to.is_empty()).count() as u16 };
    // memory: its facts, those kept from this conversation's thread shown
    let thread: String = app.session.tabs.first().map(|t| t.thread.trim_start_matches("ses_").chars().take(8).collect()).unwrap_or_default();
    let facts: Vec<crate::memory::Fact> = crate::memory::listed_in(app.checkout()).into_iter().map(|(_, f)| f).collect();
    let here: Vec<&crate::memory::Fact> = facts.iter().filter(|f| !thread.is_empty() && f.from == thread).collect();
    let memory_rows = if facts.is_empty() { 0 } else { 3 + here.len().min(2) as u16 + 1 };
    let last = bottom.saturating_sub(4 + (board_rows + memory_rows).min(bottom / 2));
    // no subs yet: the agent alone, and how it gets some
    if app.session.tabs.is_empty() {
        let mut row = vec![Span::styled("▌ ", Style::new().fg(accent()).bold())];
        // (the model is the one of the agent picked)
        let model = if app.session.runs() == app.session.agent { model_name(&app.session.model).to_string() } else { String::new() };
        row.extend(logo(app.session.runs()));
        row.extend([Span::styled(app.running_name().to_string(), Style::new().bold()), Span::styled(format!(" {model}"), dim())]);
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
            put(frame, x, y + 1, w as u16, Line::from(vec![bar.clone(), Span::styled(now, if shown && app.session.working() { Style::new().fg(BLUE) } else { dim() })]));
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
                .or_else(|| app.session.heads.iter().find(|h| h.id == t.thread && !h.asked.is_empty()).map(|h| h.asked.clone()));
            if title.is_some() || !here.is_empty() {
                let kept = if here.is_empty() { String::new() } else { format!(" · {} fact{}", here.len(), if here.len() == 1 { "" } else { "s" }) };
                let title = cut(title.as_deref().unwrap_or("thread"), w.saturating_sub(2 + kept.chars().count()));
                put(frame, x, y - 1, w as u16, Line::from(vec![bar, Span::styled(title, Style::new().fg(Color::Magenta)), Span::styled(kept, dim())]));
                y += 1;
            }
        } else {
            let end = i + 1 == app.session.tabs.len();
            let (fork, stem) = if end { ("└ ", "  ") } else { ("├ ", "│ ") };
            let mut head = vec![Span::styled(fork, branch())];
            head.extend(with_state(&t.agent, t.state));
            let free = w.saturating_sub(head.iter().map(Span::width).sum());
            head.push(Span::styled(middle(&t.name, free), lit(shown)));
            let mut spare = free.saturating_sub(Span::raw(&t.name).width());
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
            let mut rows: Vec<Line> = match t.state {
                "queued" => vec![Line::styled("queued", dim())],
                "working" => vec![Line::styled(cut(if t.doing.is_empty() { "working" } else { &t.doing }, inner), Style::new().fg(BLUE))],
                // its question, in two lines at most, and how to answer it
                "asks" => {
                    let mut q = wrap(&format!("asks: {}", crate::sub::on_one_row(&t.said)), inner);
                    if q.len() > 2 { let rest = q.split_off(1).join(" "); q.push(cut(&rest, inner)); }
                    let mut q: Vec<Line> = q.into_iter().map(|l| Line::styled(l, Style::new().fg(Color::Yellow))).collect();
                    q.push(Line::styled(format!("click to answer{}", helper_wait(app, &t.pane)), dim()));
                    q
                }
                "done" => vec![Line::styled(cut(&format!("done · {}", t.said.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim()), inner), Style::new().fg(Color::Green))],
                "ended" => vec![Line::styled(cut(t.limit().unwrap_or("ended"), inner), if t.limit() == Some(mallee::acts::OVER) { grey() } else { Style::new().fg(Color::Red) })],
                _ => vec![Line::styled("at rest", dim())],
            };
            for child in &t.children {
                rows.push(Line::styled(format!("↳ {}", middle(child, inner.saturating_sub(2))), grey()));
            }
            if !t.task.is_empty() { rows.insert(0, Line::raw(cut(&t.task, inner))); }
            rows.truncate((last + 1).saturating_sub(y + 1) as usize);
            let k = rows.len() as u16;
            for (j, r) in rows.into_iter().enumerate() {
                let mut spans = vec![Span::styled(stem, branch()), Span::from("  ")];
                spans.extend(r.spans);
                put(frame, x, y + 1 + j as u16, w as u16, Line::from(spans));
            }
            // its task, what it does, and a gap the tree runs on through
            y += 1 + k;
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
    let (x, w) = workspace(app, full.width);
    if card {
        title(app, frame, x, w);
    } else {
        rule_under_tabs(frame, x, w);
        put(frame, x, 0, w, Line::from("Inbox").bold());
        let back = format!("Back {}", app.keys.shown("ctrl-l"));
        let buttons = [("Refresh", Hit::RefreshInbox), (back.trim(), Hit::Control('l'))];
        let width = Line::from(back.as_str()).width() as u16 + 9;
        if w >= width + 6 { actions(app, frame, x + w - width, 0, width, &buttons); }
    }
    let rows = app.dash_rows();
    app.dash_drawn.borrow_mut().clone_from(&rows);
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
        put(frame, x, grid::RULE + 1, w, Line::styled(cut(&issues.join("  ·  "), w as usize), Style::new().fg(Color::Yellow)));
    }
    let head = match count("asks") {
        0 if checking => "Checking for questions…".to_string(),
        0 if !issues.is_empty() => "No questions on reachable agents.".to_string(),
        0 => "Nothing waits on you.".to_string(),
        1 => "One thing waits on you.".to_string(),
        n => format!("{n} things wait on you."),
    };
    let scope = "Opened projects";
    put(frame, x, grid::RULE + 2, w, Line::from(vec![Span::from(head).bold(), Span::styled(format!("   {scope}  ·  {} at work  ·  {} finished", count("working"), count("done")), dim())]));
    let n = if card { composer_rows(app, w, full.height) } else { 0 };
    let margin = if card { footer_spacing(full.height).1 } else { 0 };
    let py = full.height.saturating_sub(2 + n + margin);
    let bottom = py.saturating_sub(2);
    let held = Style::new().bg(Color::Indexed(236));
    // the line in hand stays in sight
    let covered = covered(app, frame.area().width);
    let before = if covered { None } else { app.dash_shown.replace(None) };
    let at = app.held_at(&rows);
    let in_hand = at.map(|i| &rows[i]);
    let preview = app.inbox_pick.as_ref().and_then(|(key, expected, n)| {
        let row = in_hand?;
        let a = app.details.get(&row.key)?.asks.as_ref()?;
        (&row.key == key && crate::asks::same(a, expected)).then_some(*n)
    });
    let marks = in_hand.is_some_and(|r| app.marks_first(r));
    // (one from another machine comes without its choices where only a terminal answers it: InboxPreview::read)
    let inline = in_hand.filter(|r| !card && r.state == "asks" && !app.sending_choice.contains(&r.key)).and_then(|r| app.details.get(&r.key).and_then(|d| d.asks.as_ref().filter(|a| (r.machine != "local" || mallee::wired::is(&d.pane) || !crate::asks::unread(&r.agent, a)) && !mallee::plan::claudes(&r.agent, a))))
        .filter(|a| a.tabs.is_empty() && a.ticked.is_empty() && (1..=9).contains(&a.options.len()))
        .map(|a| {
            let q = crate::Question { pick: preview.map(|n| n as usize - 1), ..Default::default() };
            let mut lines = question_body(&q, a, None, w.saturating_sub(6), crate::tui::Notes::All, full.height as usize);
            if let Some(n) = preview {
                let to = in_hand.filter(|r| r.machine != "local").map(|r| format!(" · on {}", r.machine)).unwrap_or_default();
                let label = app.keys.questions.hint(&app.keys, ratatui::crossterm::event::KeyCode::Enter, &format!("Confirm choice {n}{to}"));
                lines.push((Line::styled(label, Style::new().fg(accent()).bold()), Some(Hit::InboxConfirm)));
            }
            lines
        })
        .filter(|body| body.len() + 10 + usize::from(marks && preview.is_none()) <= bottom as usize);
    let fit = (bottom.saturating_sub(5) as usize).saturating_sub(inline.as_ref().map_or(6, |body| body.len() + 4)).max(1);
    // the agents in one column, their times right-aligned in another, whatever each says
    let aw = rows.iter().map(|r| r.agent.chars().count()).max().unwrap_or(0);
    let name_width = rows.iter().map(|r| {
        let sub = if r.actor() != r.agent { shown(r.actor()) + 3 } else { 0 };
        sub + shown(&r.name) + if r.here { 7 } else { 0 }
    }).max().unwrap_or(8) + 2;
    let tw = rows.iter().map(|r| if r.since.is_empty() { 0 } else { ago(&r.since).chars().count() }).max().unwrap_or(0).max(4);
    let mut y = 5u16;
    let mut visible = Vec::new();
    for (i, r) in rows.iter().enumerate().skip(at.map_or(0, |i| i + 1).saturating_sub(fit)) {
        let on = at == Some(i) && !card;
        let d = app.details.get(&r.key).filter(|_| r.up);
        let mut line = Line::from(if r.agent.is_empty() { vec![] } else { with_state(&r.agent, r.state) });
        let mut right = Vec::new();
        right.push(Span::styled(format!("{:<aw$}  ", r.agent), Style::new().fg(color(&r.agent))));
        if r.machine != "local" {
            right.push(Span::styled(format!("on {}  ", r.machine), if r.up { dim() } else { Style::new().fg(Color::Red) }));
        }
        if !r.since.is_empty() { right.push(Span::styled(format!("{:>tw$}", ago(&r.since)), dim())); }
        let rw: usize = right.iter().map(|s| s.width()).sum();
        let about = d.map(|d| d.about.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| if r.agent.is_empty() { "no agent here".into() } else { r.line.clone() });
        let left = (w as usize).saturating_sub(rw + line.width() + 1);
        let nw = name_width.min(left);
        let place = if r.here { format!("{} (here)", r.name) } else { r.name.clone() };
        let name = agent_place(r, &place, nw);
        line.push_span(Span::styled(sidebar_field(&name, nw), if on { Style::new().bold() } else { Style::new() }));
        line.push_span(Span::styled(cut(&about, left.saturating_sub(nw + 2)), dim()));
        // what the line in hand opens to
        let mut body: Vec<Line<'static>> = Vec::new();
        if on {
            let inner = (w as usize).saturating_sub(4);
            body.push(Line::default());
            match d.filter(|_| r.state == "asks").and_then(|d| d.asks.as_ref()) {
                Some(_) if app.sending_choice.contains(&r.key) => body.push(Line::styled("Sending answer…", grey())),
                Some(a) => {
                    if let Some(lines) = &inline {
                        // (since when it stands here: drawn again it is the same one)
                        let since = before.as_ref().filter(|(key, was, _)| *key == r.key && crate::asks::same(a, was)).map_or_else(Instant::now, |b| b.2);
                        if !covered { app.dash_shown.replace(Some((r.key.clone(), a.clone(), since))); }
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
                        body.push(Line::from(cut(&crate::sub::on_one_row(&a.text), inner)).bold());
                        body.push(Line::styled(app.keys.hint("enter", "Open thread to review and answer"), Style::new().fg(Color::Yellow)));
                        hit(app, x + 3, y + 3, inner as u16, 1, Hit::Inbox(i));
                    }
                }
                None if d.is_some_and(|d| d.sign_in) => body.push(Line::styled(format!("Sign in to {} · {}", r.agent, app.keys.hint("enter", "open")), Style::new().fg(Color::Yellow))),
                None => {
                    if let Some(said) = d.map(|d| d.said.clone()).filter(|s| !s.is_empty()) {
                        body.push(Line::from(cut(&said, inner)));
                    }
                    if let Some(doing) = d.map(|d| d.doing.clone()).filter(|s| !s.is_empty()) {
                        body.push(Line::styled(format!("{} {}", spin(), cut(&doing, inner.saturating_sub(2))), Style::new().fg(BLUE)));
                    }
                    if !r.up {
                        body.push(Line::styled(format!("{} does not answer: its agent may still run there", r.machine), Style::new().fg(Color::Red)));
                    }
                }
            }
            if let Some(q) = app.queued.iter().find(|q| q.target == r.target) {
                body.push(Line::styled(cut(&format!("{}: {}", if q.telling == crate::Telling::Look { "yours to send again or not" } else { "next" }, q.words), inner), dim()));
            }
            // (claude's plan isn't: it waits for you)
            let plan = d.and_then(|d| d.asks.as_ref()).is_some_and(|a| mallee::plan::claudes(&r.agent, a));
            if !app.layout.questions.preview() && app.auto.contains(&r.target) && !plan {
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
            let mut verbs = vec![key("enter"), word(if r.here { "its thread" } else { "open" })];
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
        if r.machine == "local" { visible.push(r.path.clone()); }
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
            frame.render_widget(Paragraph::new(lead(l, 6)).style(held), at(y + 1 + k as u16));
        }
        y += h + if on && h > 2 { 1 } else { 0 };
    }
    app.watch.lock().unwrap().3 = visible;
    let quiet = app.dash_every().len().saturating_sub(rows.len());
    if quiet > 0 && y + 1 < bottom {
        put(frame, x, y + 1, w, Line::styled(format!("{quiet} more worktree{} with no agent  ·  a shows them", if quiet == 1 { "" } else { "s" }), dim()));
    }
    if rows.is_empty() {
        let none = "no worktree of this repository has an agent yet: mallee sub start <agent> --worktree <branch> makes one";
        put(frame, x, 5, w, Line::styled(none, dim()));
    }
    if !card {
        let hint = match app.dash_shown.borrow().as_ref().map_or(0, |(_, a, _)| a.options.len()) {
            0 => String::new(),
            count if marks => format!("1–{count} preview · "),
            1 => "1 answer · ".into(),
            count => format!("1–{count} answer · "),
        };
        let actions = [("enter", "open"), ("i", "main agent"), ("r", "refresh"), ("a", "all"), ("esc", "back")]
            .into_iter().filter(|(k, _)| preview.is_none() || *k != "enter")
            .map(|(k, label)| app.keys.hint(k, label)).collect::<Vec<_>>().join(" · ");
        put(frame, x, full.height - 1, w, Line::styled(format!("{} select · {hint}{actions}", app.keys.shown("up / down")), dim()));
        return put(frame, x, py, w, Line::styled(app.session.note.clone(), dim()));
    }
    let top = composer(app, frame, x, py, w, n);
    overlays(app, frame, x, top, w, &menu);
    status(app, frame, x, full.height - 1, w, &menu);
}

pub fn draw(app: &mut App, frame: &mut Frame) {
    if app.dash { app.settle(); }
    app.logo_visible.set(false);
    app.hits.borrow_mut().clear();
    app.rows.borrow_mut().clear();
    app.tabs.clear_body();
    // a card the last frame didn't draw has left: back where it stood, it has only just come, and takes no key or click at once
    let seen = std::mem::take(&mut *app.card_seen.borrow_mut());
    app.card_rows.borrow_mut().retain(|line, _| seen.contains(line));
    if app.overlay == Overlay::Stack { return stack_page(app, frame); }
    if app.overlay == Overlay::NewWorktree { return new_wt_card(app, frame); }
    if app.page.is_none() && let Some(says) = opening(app) {
        return loading_screen(frame, &says);
    }
    if app.uses_frame() {
        return crate::frame::draw(app, frame);
    }
    crate::right::draw(app, frame);
}

/// Something drawn on a screen of its own, `w`×`h`, laid out (and its click targets) from its own
/// origin: its cells, and its cursor.
pub(super) fn off_screen(w: u16, h: u16, draw: impl FnOnce(&mut Frame)) -> (ratatui::buffer::Buffer, Option<ratatui::layout::Position>) {
    let mut off = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).expect("a buffer to draw on");
    let _ = off.draw(draw);
    let cursor = off.get_cursor_position().ok();
    (off.backend().buffer().clone(), cursor)
}

/// What was drawn off screen, put in `area`: as much of it as fits from its top left.
pub(super) fn paste(frame: &mut Frame, area: Rect, from: &ratatui::buffer::Buffer) {
    let buf = frame.buffer_mut();
    for y in 0..area.height {
        for x in 0..area.width {
            if let (Some(to), Some(cell)) = (buf.cell_mut((area.x + x, area.y + y)), from.cell((x, y))) {
                *to = cell.clone();
            }
        }
    }
}

pub(super) fn screen(app: &mut App, frame: &mut Frame) {
    if !app.dash && app.overlay != Overlay::Places && !app.session.home() && !matches!(&app.page, Some((crate::pages::Kind::Worktrees(_), _))) {
        app.watch.lock().unwrap().3.clear();
    }
    let over = left_over(app, frame.area().width);
    if app.left_at.is_some() && !left_open(app, frame.area().width) && !over {
        return crate::sidebar::draw(app, frame);
    }
    screen_of(app, frame);
    if let Some(menu) = &app.stop { crate::stop::draw(app, frame, menu); }
    if let Some(menu) = &app.halting { crate::stop_all::draw(app, frame, menu); }
    app.tab_list(frame);
    if over || left_open(app, frame.area().width) {
        crate::sidebar::draw(app, frame);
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
    let full = frame.area();
    let menu = app.menu();
    let quiet = app.overlay == Overlay::None && menu.is_empty();
    let (gap, margin) = footer_spacing(full.height);
    let footer = full.height.saturating_sub(1);
    let (x, w) = column(app, full.width);
    if app.koala_welcome() && app.thread_visible() {
        koala_home(app, frame, x, w, footer - margin.min(footer), gap, &menu);
        if side_open(app, full.width) { sidebar(app, frame); }
        return;
    }
    let (px, pw) = workspace(app, full.width);
    let side = side_open(app, full.width);
    let top_y = if full.height >= 8 { grid::top(full.height) } else { 0 };
    if top_y > 0 && !crate::pages::top(app, frame, Rect::new(px, 0, pw, top_y)) { title(app, frame, px, pw); }
    if app.page.is_some() {
        let hits = app.hits.borrow().len();
        crate::pages::draw(app, frame, Rect::new(px, top_y, pw, footer.saturating_sub(margin + top_y)));
        // ⌃K stands on its last rows, never on the thread behind it, and nothing of the page takes a click meanwhile
        if app.overlay != Overlay::None {
            app.hits.borrow_mut().truncate(hits);
            let bottom = footer.saturating_sub(margin);
            wipe(frame, bottom, full.height);
            let top = composer(app, frame, px, bottom.saturating_sub(2), pw, 1);
            overlays(app, frame, px, top, pw, &menu);
            status(app, frame, px, footer, pw, &menu);
        } else { crate::pages::foot(app, frame, px, footer, pw); }
        if side { sidebar(app, frame); }
        return;
    }
    if app.draw_tab(frame, Rect::new(px, top_y, pw, full.height.saturating_sub(top_y))) {
        if side { sidebar(app, frame); }
        return;
    }
    // a terminal beside the thread, under the one tab line and over the one status line
    if footer > top_y + 4 && let Some(rule) = split_rule(app, full.width) && let Some(tab) = app.split_tab().cloned() {
        let area = Rect::new(rule + 2, top_y, (px + pw).saturating_sub(rule + 2), footer.saturating_sub(top_y + 1));
        let top = grid::RULE + 1;
        for y in top..area.bottom() { put(frame, rule, y, 1, Line::styled("│", branch())); }
        hit(app, rule.saturating_sub(1), top, 2, area.bottom() - top, Hit::Edge(crate::Edge::Review));
        app.draw_terminal(frame, area, &tab);
    }
    let (all_x, all_w) = (px, pw);
    let (px, pw) = if split_rule(app, full.width).is_some() { (x, w) } else { (px, pw) };
    // the recap, opened under the mallee's line
    let opened = recap_panel(app, w);
    for (i, l) in opened.iter().enumerate() {
        frame.render_widget(Paragraph::new(l.clone()), Rect { x: x.saturating_sub(2), y: grid::RULE + 1 + i as u16, width: w + 4, height: 1 });
    }
    let mut below = if opened.is_empty() { top_y } else { grid::RULE + 2 + opened.len() as u16 };
    let editing = draft_visible(app) && asking(app).is_none();
    // a sub's question that waits stands still right over the writing line: a canvas is laid out as Chat while one does,
    // the line at the bottom and the agent's new words above the card (features/canvas-card/DRAWING.md)
    let standing = if app.canvas_on() && asking(app).is_none() { crate::subs::last_card(&app.shown) } else { None };
    let inline = editing && app.canvas_on() && standing.is_none();
    let modes = app.overlay == Overlay::Modes;
    let chips = composer_chips(app);
    let bottom = footer.saturating_sub(margin + if editing { gap } else { 0 });
    // the thread's text keeps its readable width; the card and the status line run to the margins
    let wide = editing && !app.canvas_on() && !app.layout.centered && split_rule(app, full.width).is_none();
    let (cx, cw) = if wide || !editing && asking(app).is_none() { (px, pw) } else { (x, w) };
    let field = editing.then(|| draft(app, cw));
    let rows = field.as_ref().map_or(0, |d| d.lines.len().max(1));
    // Keep the oldest hidden question over the composer, even when the sidebar is open.
    // ponytail: its card counted as in view by lines, not by wrapped rows
    let taken = if inline { rows as u16 } else if editing { rows.min(COMPOSER_ROWS as usize) as u16 } else { composer_rows(app, cw, full.height) + 1 };
    let free = bottom.saturating_sub(below + chips + taken + gap + 1) as usize;
    let in_view = |pane: &str| (app.scroll == 0 || standing.is_some()) && app.folds.iter().find(|(_, k)| k.split('|').any(|part| part == pane)).is_some_and(|(r, _)| app.shown.len() - r <= free);
    let asking_sub = standing.is_none().then(|| app.session.tabs.iter().enumerate().skip(1)
        .filter(|(_, t)| t.state == "asks" && t.pane != app.session.pane() && !in_view(&t.pane))
        .min_by_key(|(_, t)| app.session.sub_waits.get(&t.pane))).flatten();
    // with the blank row over it, where rows are not short
    let notice = if asking_sub.is_some() { 1 + gap } else { 0 };
    let turn = if app.short_window || app.layout.thread().compact { 3 } else if inline { TURN_ROWS } else { TURN_ROWS - 2 };
    if modes && opened.is_empty() && bottom.saturating_sub(below + notice) < turn + 6 { below = below.min(grid::RULE + 1); }
    let room = bottom.saturating_sub(below + notice + chips);
    // A short window trades picker descriptions for a row of choices, never the latest reply.
    let panel = app.modes.rows.len() + 3;
    let options = if !modes { 0 } else if room as usize >= panel + rows + turn as usize + 3 { panel as u16 } else { 1 };
    let limit = if modes { room.saturating_sub(turn + options + 1).max(2) } else { room.max(1) };
    let limit = if inline { limit } else { limit.saturating_sub(1).clamp(2, COMPOSER_ROWS) } as usize;
    let skip = field.as_ref().map_or(0, |d| (d.cursor.0 + 1).saturating_sub(limit));
    let n = if editing { (rows - skip).min(limit) as u16 } else { composer_rows(app, cw, full.height) };
    let py = bottom.saturating_sub(n + u16::from(!editing));
    let top = py.saturating_sub(if editing { gap + chips } else { 1 + chips });
    let mut end = if inline { bottom } else { top };
    // (the conversation ends over the panel, which is as high as it is, or goes on behind it)
    if app.overlay == Overlay::Ribbon {
        let at = panel_at(app, py + n.max(1) - 1, cw, full.height);
        end = if at.floats { at.under } else { at.top };
    }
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
    // that row gives way where the card in the thread is whole only without it: the tab row says how many wait
    let (asking_sub, notice) = match crate::subs::last_card(&app.shown).filter(|_| notice > 0 && !inline && app.scroll == 0) {
        Some(card) => {
            let (rows, free) = (card.map(|i| app.height(i, w)).sum::<u16>(), end.saturating_sub(below));
            if rows <= free && rows > free.saturating_sub(notice) { (None, 0) } else { (asking_sub, notice) }
        }
        None => (asking_sub, notice),
    };
    let mut body = Rect::new(x, below, w, end.saturating_sub(below + notice));
    if let Some((i, t)) = asking_sub {
        let y = body.y + body.height + gap;
        let count = app.session.sub_waits.len();
        let lead = if count > 1 { format!("{count} waiting · ") } else { "? ".into() };
        let mut spans = vec![Span::styled(lead, Style::new().fg(Color::Yellow).bold()), Span::styled(t.name.clone(), Style::new().bold()), Span::styled(format!(" asks{}  ", helper_wait(app, &t.pane)), dim())];
        let hint = if side_fits(app, full.width) { format!("   click to answer · {}", app.keys.hint("ctrl-s", "open")) } else { "   click to answer".into() };
        let available = (w as usize).saturating_sub(spans.iter().map(Span::width).sum::<usize>());
        let hint = if available >= shown(&hint) + 20 { hint } else { String::new() };
        let room = available.saturating_sub(shown(&hint));
        spans.push(Span::styled(cut(&crate::sub::on_one_row(&t.said), room), Style::new().fg(Color::Yellow)));
        spans.push(Span::styled(hint, dim()));
        hit(app, x, y, w, 1, Hit::Tab(i));
        put(frame, x, y, w, Line::from(spans));
    }

    let mut input = Rect::new(cx, py, cw, n);
    let mut first = skip;
    let mut queue = Rect::new(cx, top, cw, chips);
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
    // (by what stands around the page, not by how the page is laid out: else a card too big and its one line take turns)
    let card_room = bottom.saturating_sub(below + chips + gap + 2);
    if card_room != app.card_room {
        app.card_room = card_room;
        if app.canvas_on() && !app.asked_order.borrow().is_empty() { app.session.dirty = true; }
    }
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
    // scrolled up, the card stays where it is and the page goes by above it: drawn by itself, the thread over it
    let mut pinned = None;
    if !welcome {
        let mut transcript = body;
        transcript.height -= visible.min(transcript.height as usize) as u16;
        if app.layout.new_layout && app.scroll==0 && app.uses_frame() {
            transcript.height = app.draw_thread_run(frame,transcript);
        }
        let scroll = app.scroll.saturating_sub(tail);
        let card = standing.as_ref().filter(|_| scroll > 0)
            .map(|c| (c.start..app.shown.len()).map(|i| app.height(i, w)).sum::<u16>())
            // (with three rows of the thread left over it, else it goes by with the page as before)
            .filter(|rows| rows + 4 <= transcript.height);
        match card {
            Some(rows) => {
                let mut above = transcript;
                above.height -= rows + 1;
                draw_lines(app, frame, above, &app.shown, scroll + rows as usize);
                // (drawn last: what it may send is noted as it is drawn)
                draw_lines(app, frame, Rect { y: transcript.bottom() - rows, height: rows, ..transcript }, &app.shown, 0);
                // (a selection reads the rows from the bottom up, and the card's were noted last)
                app.rows.borrow_mut().sort_by_key(|(r, _)| std::cmp::Reverse(r.y));
                pinned = Some(above.bottom());
            }
            None => draw_lines(app, frame, transcript, &app.shown, scroll),
        }
    }
    app.composer_at.set(if inline { (queue.y, input.bottom()) } else { (top, bottom) });
    if let Some(field) = field {
        draw_chips(app, frame, queue, first_chip, input.y);
        field.draw(app, frame, input, first, gap, quiet);
    } else {
        composer(app, frame, cx, py, cw, n);
    }
    if app.scroll > 0 {
        let more = Line::styled(format!("↓ {} lines below · pgdn", app.scroll), HOME_META);
        let mw = w.min(more.width() as u16);
        let y = pinned.unwrap_or(body.bottom());
        hit(app, x + w - mw, y, mw, 1, Hit::Latest);
        put_right(frame, x, y, w, more);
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
    let (cx, cw) = if split_rule(app, full.width).is_none() { (cx, cw) } else { (all_x, all_w) };
    status(app, frame, cx, footer, cw, &menu);
    // last: the card wipes its rows whole
    if side {
        sidebar(app, frame);
    }
}

/// The composer: a card holding the chips (what waits for the turn) and the
/// line you type on, `n` rows of it from py; its top edge's row.
fn composer_chips(app: &App) -> u16 {
    if app.overlay == Overlay::None { app.session.queue.len().min(2) as u16 + app.cut().map_or(0, |_| crate::cut::ROWS) + app.switch_shown().map_or(0, |_| 1) } else { 0 }
}

/// (never on the message's own rows, which begin at `until`: a low window has no room for all of them)
fn draw_chips(app: &App, frame: &mut Frame, mut area: Rect, first: u16, until: u16) {
    area.height = area.height.min(until.saturating_sub(area.y));
    if area.is_empty() { return; }
    let rows = app.cut_lines().into_iter().chain(app.switch_row()).chain(chips(app).into_iter().enumerate().map(|(i, chip)| (chip, Some(Hit::Chip(i)))));
    for (y, (row, does)) in (area.y..area.bottom()).zip(rows.skip(first as usize)) {
        if let Some(does) = does { hit(app, area.x, y, (row.width() as u16).min(area.width), 1, does); }
        put(frame, area.x, y, area.width, one_row(row.spans, area.width as usize));
    }
}

fn composer(app: &App, frame: &mut Frame, x: u16, py: u16, w: u16, n: u16) -> u16 {
    if app.overlay == Overlay::Ribbon { return panel(app, frame, x, py + n.max(1) - 1, w); }
    let top = py.saturating_sub(1 + composer_chips(app));
    let height = py + n + 1 - top;
    wipe(frame, top, py + n + 1);
    // a card with sides stands inside the margins
    let (x, w) = if asking(app).is_none() && app.review.is_some() { (x + grid::MARGIN, w.saturating_sub(grid::MARGIN * 2)) } else { (x, w) };
    match asking(app) {
        // a question takes the card: who asks, for how long, on a ground of its own
        Some(_) => {
            let amber = Style::new().fg(Color::Yellow);
            frame.render_widget(Block::default().style(Style::new().bg(ASKS)), Rect::new(x, top, w, height).intersection(frame.area()));
            for y in top..top + height { put(frame, x, y, 1, Line::styled("▌", amber)); }
            let mut head = vec![Span::styled(format!("◆{CLEAR}"), amber), Span::styled(format!("{} asks you", app.running_name()), amber.bold())];
            let room = w.saturating_sub(4) as usize;
            let mut detail = |text: &str, required: bool| {
                let span = Span::styled(format!(" · {text}"), grey());
                if required || head.iter().map(Span::width).sum::<usize>() + span.width() <= room { head.push(span); }
            };
            if let Some(parent) = app.parent_name() { detail(&format!("sub of {parent}"), true); }
            if let Some(p) = app.thread_pane() {
                let host = mallee::places::host_label(&p.machine);
                detail(&host, host != mallee::places::this_host());
            }
            if app.box_has_keys() { detail("↑ to answer", true); }
            if let Some(since) = app.session.asked_at { detail(&format!("waiting {}", waited(since.elapsed().as_secs())), false); }
            put(frame, x + 2, top, w.saturating_sub(4), one_row(head, room));
            draw_chips(app, frame, Rect::new(x + 2, top + 1, w.saturating_sub(4), composer_chips(app)), 0, py);
            prompt(app, frame, x + 2, py, w.saturating_sub(4), n);
            return top;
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
    draw_chips(app, frame, Rect::new(x, top + 1, w, composer_chips(app)), 0, py);
    // a column of room inside the card on each side, so the icon and Send don't touch its edges
    prompt(app, frame, x + 1, py, w.saturating_sub(2), n);
    top
}

pub(super) fn helper_wait(app: &App, pane: &str) -> String {
    app.session.sub_waits.get(pane).map_or_else(String::new, |at| format!(" · {}", waited(at.elapsed().as_secs())))
}

/// How long something has waited, to the minute once it has: 40s, 6 min, 2h.
fn waited(secs: u64) -> String {
    match secs { 0..60 => format!("{secs}s"), 60..3600 => format!("{} min", secs / 60), _ => format!("{}h", secs / 3600) }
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

/// Pre-rendered koala frames shipped in `icons/mallee.json.gz`. Loading once keeps decoding
/// out of the input loop. Palette index zero leaves the terminal background untouched.
#[derive(serde::Deserialize)]
struct RawLogo {
    interval: u64,
    palette: Vec<Vec<String>>,
    sizes: Vec<LogoSize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LogoCell {
    ch: char,
    fg: Option<Color>,
    bg: Option<Color>,
}

impl LogoCell {
    fn style(self) -> Style {
        let mut style = Style::new().underline_color(PICTURE);
        if let Some(fg) = self.fg { style = style.fg(fg); }
        if let Some(bg) = self.bg { style = style.bg(bg); }
        style
    }
}

struct Logo {
    interval: u64,
    palette: Vec<LogoCell>,
    sizes: Vec<LogoSize>,
}

#[derive(serde::Deserialize)]
struct LogoSize {
    name: String,
    width: u16,
    height: u16,
    frames: Vec<Vec<u16>>,
    idle: Vec<usize>,
    think: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    Idle,
    Think,
}

fn parse_hex(hex: &str) -> Option<Color> {
    let raw = hex.strip_prefix('#').unwrap_or(hex);
    (raw.len() == 6).then(|| u32::from_str_radix(raw, 16).ok()).flatten().map(Color::from_u32)
}

static LOGO: std::sync::LazyLock<Logo> = std::sync::LazyLock::new(|| {
    let bytes = include_bytes!("icons/mallee.json.gz");
    let raw: RawLogo = serde_json::from_reader(flate2::read::GzDecoder::new(&bytes[..])).expect("bundled Mallee logo");
    let palette = raw
        .palette
        .into_iter()
        .map(|entry| LogoCell {
            ch: entry.first().and_then(|s| s.chars().next()).unwrap_or(' '),
            fg: entry.get(1).and_then(|s| parse_hex(s)),
            bg: entry.get(2).and_then(|s| parse_hex(s)),
        })
        .collect();
    Logo { interval: raw.interval, palette, sizes: raw.sizes }
});

/// Whether this computer asks for less motion. Asked once, in the background: the first frames do not wait for it.
fn reduced_motion() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ASKED: std::sync::Once = std::sync::Once::new();
    static REDUCED: AtomicBool = AtomicBool::new(false);
    ASKED.call_once(|| {
        std::thread::spawn(|| {
            REDUCED.store(mallee::icons::less_motion(), Ordering::Relaxed);
        });
    });
    REDUCED.load(Ordering::Relaxed)
}

impl Logo {
    fn by_name(&self, name: &str) -> Option<&LogoSize> {
        self.sizes.iter().find(|s| s.name == name)
    }

    /// First page picks `middle`, else `small`, else none (never a cut koala).
    fn fitting(&self, width: u16, height: u16) -> Option<&LogoSize> {
        ["middle", "small"]
            .into_iter()
            .filter_map(|name| self.by_name(name))
            .find(|s| s.width <= width && s.height <= height)
    }

    fn frame_index(&self, size: &LogoSize, motion: Motion, elapsed: Duration) -> usize {
        let list = match motion {
            Motion::Idle => &size.idle,
            Motion::Think => &size.think,
        };
        if list.is_empty() { return 0; }
        let step = (elapsed.as_millis() as u64 / self.interval.max(1)) as usize;
        list[step % list.len()]
    }

    fn draw_frame(&self, size: &LogoSize, frame: &mut Frame, x: u16, y: u16, at: usize) {
        let cells = &size.frames[at];
        let buf = frame.buffer_mut();
        for (row, line) in cells.chunks_exact(size.width as usize).enumerate() {
            for (col, &id) in line.iter().enumerate() {
                if id == 0 { continue; }
                let cell = self.palette[id as usize];
                buf[(x + col as u16, y + row as u16)].set_char(cell.ch).set_style(cell.style());
            }
        }
    }

    fn draw(&self, size: &LogoSize, frame: &mut Frame, x: u16, y: u16, motion: Motion, elapsed: Duration) {
        self.draw_frame(size, frame, x, y, self.frame_index(size, motion, elapsed));
    }
}

#[test]
fn koala_logo_frames_lists_ground_colour_and_layout_fit() {
    use ratatui::{Terminal, backend::TestBackend};
    // Read sizes from the file; where middle doesn't fit, small comes, never a cut koala.
    let small = LOGO.by_name("small").unwrap();
    let middle = LOGO.by_name("middle").unwrap();
    assert!(LOGO.fitting(small.width - 1, middle.height).is_none());
    assert!(LOGO.fitting(middle.width, small.height - 1).is_none());
    assert_eq!(LOGO.fitting(small.width, small.height).unwrap().name, "small");
    assert_eq!(LOGO.fitting(middle.width - 1, middle.height).unwrap().name, "small");
    assert_eq!(LOGO.fitting(middle.width, middle.height - 1).unwrap().name, "small");
    assert_eq!(LOGO.fitting(middle.width, middle.height).unwrap().name, "middle");
    assert_eq!(LOGO.fitting(200, 100).unwrap().name, "middle");

    let mut checked_ground = false;
    for size in &LOGO.sizes {
        let (w, h) = (size.width, size.height);
        for pixels in &size.frames {
            assert_eq!(pixels.len(), usize::from(w) * usize::from(h), "{}", size.name);
            assert!(pixels.iter().all(|&i| usize::from(i) < LOGO.palette.len()), "{}", size.name);
        }
        for (label, list) in [("idle", &size.idle), ("think", &size.think)] {
            assert!(!list.is_empty(), "{} {label}", size.name);
            assert!(list.iter().all(|&f| f < size.frames.len()), "{} {label}", size.name);
        }
        // idle and think loop back to where they began.
        let idle_period = Duration::from_millis(size.idle.len() as u64 * LOGO.interval);
        let think_period = Duration::from_millis(size.think.len() as u64 * LOGO.interval);
        assert_eq!(LOGO.frame_index(size, Motion::Idle, Duration::ZERO), LOGO.frame_index(size, Motion::Idle, idle_period));
        assert_eq!(LOGO.frame_index(size, Motion::Think, Duration::ZERO), LOGO.frame_index(size, Motion::Think, think_period));

        // Find any cell with both ink and ground in any frame of any size, and draw that frame.
        if !checked_ground {
            for (at, pixels) in size.frames.iter().enumerate() {
                if let Some((idx, &id)) = pixels.iter().enumerate().find(|(_, id)| {
                    let cell = LOGO.palette[**id as usize];
                    **id != 0 && cell.fg.is_some() && cell.bg.is_some()
                }) {
                    let cell = LOGO.palette[id as usize];
                    let mut terminal = Terminal::new(TestBackend::new(w + 2, h + 2)).unwrap();
                    terminal.draw(|f| LOGO.draw_frame(size, f, 1, 1, at)).unwrap();
                    let buf = terminal.backend().buffer();
                    assert!((0..w + 2).all(|x| buf[(x, h + 1)].symbol() == " "));
                    let cx = 1 + (idx % usize::from(w)) as u16;
                    let cy = 1 + (idx / usize::from(w)) as u16;
                    assert_eq!(buf[(cx, cy)].fg, cell.fg.unwrap());
                    assert_eq!(buf[(cx, cy)].bg, cell.bg.unwrap());
                    checked_ground = true;
                    break;
                }
            }
        }
    }
    assert!(checked_ground, "expected at least one cell with both ink and ground");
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
        (Resume, "Resume thread", "ctrl-z l"),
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
        let still = reduced_motion();
        let lx = x + (w - size.width) / 2;
        if still {
            LOGO.draw_frame(size, frame, lx, y, 0);
        } else {
            let motion = if app.session.working() { Motion::Think } else { Motion::Idle };
            LOGO.draw(size, frame, lx, y, motion, app.opened.elapsed());
        }
        app.logo_visible.set(!still);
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
    let first = if frame.area().height >= 8 {
        rule_under_tabs(frame, x, w);
        let tabs = right_button(app, frame, x, w);
        app.tab_line(frame, x, tabs, app.labels());
        grid::top(frame.area().height)
    } else { 0 };
    let gap = gap.max(u16::from(!app.session.note.is_empty()));
    let quiet = app.overlay == Overlay::None && menu.is_empty();
    let top = if draft_visible(app) && asking(app).is_none() {
        let field = draft(app, w);
        let n = composer_rows(app, field.width, frame.area().height);
        let py = footer.saturating_sub(gap + n);
        field.draw(app, frame, Rect::new(x, py, w, n), 0, gap, quiet);
        let top = py.saturating_sub(1 + composer_chips(app));
        draw_chips(app, frame, Rect::new(x, top + 1, w, composer_chips(app)), 0, py);
        top
    } else {
        let n = composer_rows(app, w, frame.area().height);
        composer(app, frame, x, footer.saturating_sub(1 + n), w, n)
    };
    if quiet && asking(app).is_none() {
        let first = home_context(app, frame, x, first, w);
        let space = top.saturating_sub(first);
        let space = space - u16::from(space > 5);
        if space >= 4 { welcome(app, frame, x, first, w, space); }
    }
    overlays(app, frame, x, top, w, menu);
    status(app, frame, x, frame.area().height.saturating_sub(1), w, menu);
}

/// A new conversation keeps the agent choice and nearby work together, above the focused draft.
fn conversation_start(app: &App, frame: &mut Frame, body: Rect) -> u16 {
    let (x, w) = (body.x, body.width);
    let y = if app.canvas_on() { body.y } else { body.y + body.height.saturating_sub(11) / 2 };
    put(frame, x, y, w, Line::styled("New thread", HOME_TEXT.bold()));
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
    if body.height >= 8 && let Some(only) = app.in_focus().filter(|only| only.new) {
        put(frame, x, y + 1, w, Line::from(vec![Span::styled("It starts in ", grey()), Span::styled(format!("⑂ {}", only.name), home_key()), Span::styled(format!("  {}", only.place), HOME_META)]));
    }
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
        let status = if h.running { "running".to_string() } else { age(&h.active) };
        let n = (w as usize).saturating_sub(13);
        let row = y + 1 + i as u16;
        put(frame, x, row, w, Line::from(vec![agent_mark(&h.agent), Span::raw(" "), Span::styled(sidebar_field(h.title(), n), grey()), Span::styled(format!("  {status:>7}"), HOME_META)]));
        app.recent.borrow_mut().push(h.id.clone());
        hit(app, x, row, w, 1, Hit::RecentThread(i));
    }
}

/// Home's "needs you": the agents of every worktree mallee knows that ask, have finished unread or work,
/// in that order (the dashboard's), each a click away. The rows it took, a blank one after.
fn needs_you(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, last: u16) -> u16 {
    let room = last.saturating_sub(y + 1).min(8) as usize;
    let rows = app.dash_rows();
    app.dash_drawn.borrow_mut().clone_from(&rows);
    let rows: Vec<(usize, crate::DashRow)> = rows.into_iter().enumerate()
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
    app.watch.lock().unwrap().3 = rows.iter().take(room).filter(|(_, r)| r.machine == "local").map(|(_, r)| r.path.clone()).collect();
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
    let said = d.asks.as_ref().map(|a| crate::sub::on_one_row(&a.text)).into_iter().chain([d.doing.clone(), d.said.clone(), d.about.clone(), r.line.clone()]);
    said.map(|t| crate::readers::one_line(&t)).find(|t| !t.trim().is_empty()).unwrap_or_default()
}

fn dock(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16) {
    let agents = app.ribbon_agents();
    let selected = agents.iter().position(|a| *a == app.session.agent);
    let hint = format!("{}{} agent", app.keys.shown("left"), app.keys.shown("right"));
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
        hit(app, at, y, len, 1, Hit::Dock(i));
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
        Overlay::Ribbon => None, // the panel draws its own
        Overlay::Modes => Some(modes_menu(app, frame, x, bottom, w)),
        Overlay::Split(right) => Some(split_menu(app, frame, x, bottom, w, right)),
        Overlay::Subs => {
            subs_panel(app, frame);
            None
        }
        Overlay::Memory => Some(memory_card(app, frame, x, bottom, w)),
        Overlay::Palette => {
            let rows = app.palette();
            Some(palette_card(app, frame, x, bottom, w, &rows, app.pick.min(rows.len().saturating_sub(1)).into()))
        }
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
            if split_rule(app, frame.area().width).is_some() {
                let rows = bottom + 2 - top.saturating_sub(1);
                frame.render_widget(ratatui::widgets::Clear, Rect::new(x, top.saturating_sub(1), w, rows).intersection(frame.area()));
            } else { wipe(frame, top.saturating_sub(1), bottom + 1); }
            for (i, l) in lines.iter().enumerate() {
                put(frame, x, top + i as u16, w, Line::styled(l.to_string(), grey()));
            }
        }
        _ => {}
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    pub(crate) fn content() -> super::Content<'static> {
        static THREAD: std::sync::LazyLock<crate::tui::Thread> = std::sync::LazyLock::new(Default::default);
        super::Content { chat: false, thread: &THREAD, copy: "Y", hang: false }
    }
    #[test]
    fn the_mode_gives_way_to_a_note_that_has_no_room_beside_it() {
        use super::Span;
        for (room, kept) in [(17, "manual   claude"), (14, "claude")] {
            let (mut spans, mut mode_w) = (vec![Span::raw("manual"), Span::raw("   "), Span::raw("claude")], 9);
            super::mode_gives_way(&mut spans, &mut mode_w, room);
            assert_eq!(spans.iter().map(|s| s.content.as_ref()).collect::<String>(), kept);
            assert_eq!(mode_w, if room == 17 { 9 } else { 0 });
        }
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
    fn agent_names_and_home_text_clear_normal_text_contrast_on_dark_backgrounds() {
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
            // the terminal's own, as xterm has them
            Color::Indexed(2) => [0, 205, 0],
            Color::Indexed(6) => [0, 205, 205],
            Color::Indexed(15) => [255; 3],
            _ => panic!("Use a measurable foreground, got {color:?}"),
        };
        let ratio = |fg: Color, bg: [u8; 3]| (luminance(rgb(fg)) + 0.05) / (luminance(bg) + 0.05);
        // claude's name is mallee's own yellow (a light window's is 3.1 to 1 on the picked row); its mark is not
        assert_eq!((super::color("claude"), super::mark_color("claude")), (Color::Rgb(230, 210, 110), Color::Indexed(3)));
        for agent in crate::mux::AGENTS.iter().chain(&["mallee", "someone"]) {
            let fg = super::color(agent);
            for bg in [[0; 3], rgb(super::SOLID_BACKGROUND)] {
                assert!(ratio(fg, bg) >= 4.5, "{agent}: {fg:?} on {bg:?}");
            }
            // the ones mallee mixes itself read on a picked row too
            if matches!(fg, Color::Rgb(..)) {
                for bg in [HOME_SELECTED, super::YOURS, super::MENU_BG] {
                    assert!(ratio(fg, rgb(bg)) >= 4.5, "{agent}: {fg:?} on {bg:?}");
                }
            }
        }
        let dark = [0x30, 0x34, 0x38];
        for fg in [HOME_TEXT.fg.unwrap(), HOME_META.fg.unwrap(), LINK] {
            assert!((luminance(rgb(fg)) + 0.05) / (luminance(dark) + 0.05) >= 4.5);
            for bg in [HOME_SELECTED, super::YOURS, super::SOLID_BACKGROUND, super::MENU_BG] {
                assert!((luminance(rgb(fg)) + 0.05) / (luminance(rgb(bg)) + 0.05) >= 4.5, "{fg:?} on {bg:?}");
            }
        }
    }

    #[test]
    fn theme_light_reads_on_light_grounds_and_leaves_pictures() {
        use super::{Color, HOME_META, HOME_SELECTED, HOME_TEXT, LINK, Rect, channels, contrast};
        use ratatui::buffer::Buffer;
        let mut inks = vec![HOME_TEXT.fg.unwrap(), HOME_META.fg.unwrap(), LINK, super::dim().fg.unwrap(), super::grey().fg.unwrap(),
            super::BLUE, Color::Yellow, Color::Green, Color::Red, Color::Cyan, Color::White, Color::Reset];
        inks.extend(crate::mux::AGENTS.iter().chain(&["mallee", "someone"]).map(|a| super::color(a)));
        let grounds = [Color::Rgb(0, 0, 0), super::SOLID_BACKGROUND, HOME_SELECTED, super::YOURS, super::MENU_BG, super::PANEL, Color::Cyan];
        let drawn = |fg, bg, symbol: &str| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
            buf[(0, 0)].set_symbol(symbol).set_fg(fg).set_bg(bg);
            super::lit(&mut buf);
            (buf[(0, 0)].fg, buf[(0, 0)].bg)
        };
        assert_eq!(drawn(Color::White, Color::Black, "a"), (Color::White, Color::Black), "dark is as it was");
        super::use_theme(crate::tui::Theme::Light);
        for &fg in &inks {
            for &bg in &grounds {
                let (ink, ground) = drawn(fg, bg, "a");
                assert!(contrast(channels(ink).unwrap(), channels(ground).unwrap()) >= 4.5, "{fg:?} on {bg:?}: {ink:?} on {ground:?}");
            }
        }
        assert_eq!(drawn(Color::Reset, Color::Rgb(0, 0, 0), "a").1, Color::Rgb(255, 255, 255));
        assert_eq!(drawn(Color::Reset, Color::Reset, "a"), (Color::Reset, Color::Reset), "the terminal's own stay");
        // words still stand out over the meta beside them
        let on_white = |s: super::Style| contrast(channels(drawn(s.fg.unwrap(), Color::Reset, "a").0).unwrap(), [255; 3]);
        assert!(on_white(HOME_TEXT) > on_white(HOME_META));
        // a picture with a dark flat part and an edge: no cell changed, in either theme, and the mark taken off
        let img = image::RgbaImage::from_fn(8, 8, |x, _| image::Rgba(if x < 5 { [10, 20, 30, 255] } else { [250, 240, 230, 255] }));
        let lines = crate::review::image_lines(&img, 80);
        let area = Rect::new(0, 0, 10, lines.len() as u16);
        for theme in [crate::tui::Theme::Dark, crate::tui::Theme::Light] {
            super::use_theme(theme);
            let mut buf = Buffer::empty(area);
            for (y, line) in lines.iter().enumerate() { buf.set_line(0, y as u16, line, area.width); }
            let before = buf.clone();
            super::lit(&mut buf);
            for y in 0..area.height {
                // (after the margin of six that image_lines puts before it)
                for x in 6..10 {
                    let (a, b) = (&buf[(x, y)], &before[(x, y)]);
                    assert_eq!((a.symbol(), a.fg, a.bg, a.underline_color), (b.symbol(), b.fg, b.bg, Color::Reset), "{theme:?} {x},{y}");
                }
            }
        }
        assert_eq!(drawn(Color::Indexed(7), Color::Reset, "\u{10EEEE}").0, Color::Indexed(7));
        super::use_theme(crate::tui::Theme::Dark);
    }

    #[test]
    fn theme_light_puts_no_black_box_round_the_koala() {
        use super::{Color, LOGO, Rect};
        use ratatui::buffer::Buffer;
        let size = LOGO.by_name("middle").unwrap();
        let black = Color::from_u32(0);
        for (theme, ground) in [(crate::tui::Theme::Dark, black), (crate::tui::Theme::Light, Color::Rgb(255, 255, 255))] {
            super::use_theme(theme);
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(size.width, size.height)).unwrap();
            term.draw(|f| LOGO.draw_frame(size, f, 0, 0, 0)).unwrap();
            let drawn: Buffer = term.backend().buffer().clone();
            let mut after = drawn.clone();
            super::fill_ground(&mut after, black);
            super::lit(&mut after);
            let area = Rect::new(0, 0, size.width, size.height);
            let mut bare = 0;
            for (x, y) in (0..area.height).flat_map(|y| (0..area.width).map(move |x| (x, y))) {
                let (a, b) = (&after[(x, y)], &drawn[(x, y)]);
                if b.underline_color != super::PICTURE || b.bg != Color::Reset { continue; }
                bare += 1;
                assert_eq!((a.bg, a.fg), (ground, b.fg), "{theme:?} {x},{y}");
            }
            assert!(bare > 0, "the koala has cells with no ground of their own");
        }
        super::use_theme(crate::tui::Theme::Dark);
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
    fn a_choice_of_a_thread_with_no_terminal_is_not_lit_until_chosen() {
        let a = crate::types::Asks { text: "Run ls?".into(), options: vec!["Yes".into(), "No".into()], numbered: true, ..Default::default() };
        let q = crate::Question::default();
        let lit = || super::question_body(&q, &a, None, 40, crate::tui::Notes::All, 16).iter().any(|(line, _)| line.to_string().starts_with('❯'));
        let at_a_screen = lit();
        q.no_cursor.set(true);
        assert_eq!([at_a_screen, lit()], [true, false]);
    }

    #[test]
    fn a_requests_folder_and_reason_are_small_words() {
        let q = crate::Question::default();
        q.no_cursor.set(true);
        let of = mallee::wired::Apart { folder: Some("/w".into()), reason: Some("to build".into()), cut: true, own: "/shop".into(), ..Default::default() };
        let text = small_fields("Allow it to change files?", &of);
        let a = crate::types::Asks { text, options: vec!["No".into()], ..Default::default() };
        let rows = question_body(&q, &a, None, 80, crate::tui::Notes::All, 20);
        let said: Vec<String> = rows.iter().take(3).map(|r| r.0.to_string()).collect();
        assert_eq!(said, ["Allow it to change files?", "to build", "in /w, not this thread's folder"]);
        assert!(rows[1].0.style.fg == grey().fg && rows[2].0.style.fg == grey().fg, "{rows:?}");
    }

    #[test]
    fn no_line_of_a_requests_text_is_left_out_of_the_card() {
        let text = "Allow it? write:\ncontent: a\npath: /data\npath: /data\ncwd: /shop\nworkdir: /shop\npath: /shop/a\npath: /shop/a\nwhy: tidy\nin: /shop";
        let of = mallee::wired::Apart { folder: Some("/shop".into()), reason: Some("tidy".into()), own: "/shop".into(), ..Default::default() };
        let drawn = small_fields(text, &of);
        assert!(drawn.starts_with(text), "{drawn}");
    }

    #[test]
    fn a_padded_line_set_in_wraps_set_in() {
        let padded = format!("  note: count the apples{}in: /etc", " ".repeat(70));
        let rows = fit(&padded, 80, "");
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows.iter().all(|r| r.starts_with("  ")) && rows[1].trim_end().ends_with("in: /etc"), "{rows:?}");
        // set in far: what carries on is set in still, and by no more than a quarter
        let rows = fit(&format!("{}{}", " ".repeat(200), "count ".repeat(30)), 80, "");
        assert!(rows.len() > 2 && rows[1..].iter().all(|r| r.starts_with("  ")) && rows.last().unwrap().find('c') == Some(20), "{rows:?}");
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
    fn a_questions_details_stand_in_one_column_for_all_its_options() {
        let a = crate::types::Asks { text: "Which currency?".into(), options: vec!["Local".into(), "Euros".into()],
            notes: vec!["What the customer pays in.".into(), "The shop's own books are kept in euros, so both can be shown.".into()], ..Default::default() };
        let rows = |w| super::question_body(&crate::Question::default(), &a, None, w, crate::tui::Notes::All, 40).into_iter().map(|(l, _)| l.to_string()).collect::<Vec<_>>();
        let beside = |rows: &[String]| [("Local", "What the"), ("Euros", "The shop")].map(|(o, d)| rows.iter().any(|r| r.contains(o) && r.contains(d)));
        assert_eq!(beside(&rows(100)), [true, true]);
        // the second one's doesn't fit beside it here: then neither stands there
        assert_eq!(beside(&rows(60)), [false, false], "{:#?}", rows(60));
    }

    #[test]
    fn an_acp_edit_keeps_each_line_break_including_the_last() {
        assert!(edit_card("line", "line\n").ends_with("old:\n  │line\nnew:\n  │line\n  │"));
        assert!(edit_card("a\n\nb", "a\n\n\nb").ends_with("old:\n  │a\n  │\n  │b\nnew:\n  │a\n  │\n  │\n  │b"));
    }

    #[test]
    fn an_acp_edit_counts_only_the_files_indentation() {
        let shown = edit_card("x", "       x\n            y");
        assert!(shown.ends_with("new:\n  │       x\n  │ ‹12 spaces› y"), "{shown}");
    }

    #[test]
    fn an_acp_edit_distinguishes_a_tab_from_four_spaces() {
        assert!(edit_card("\tx", "    x").ends_with("old:\n  │‹1 tab›x\nnew:\n  │    x"));
    }

    fn edit_card(old: &str, new: &str) -> String {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let held = std::fs::File::create(dir.join("held")).unwrap();
        held.lock().unwrap();
        std::fs::write(dir.join("session"), "A").unwrap();
        let prompt = json!({"id":1,"method":"session/prompt","params":{"sessionId":"A"}});
        let edit = json!({"id":9,"method":"session/request_permission","params":{"sessionId":"A",
            "toolCall":{"toolCallId":"t","kind":"edit","title":"Edit",
                "content":[{"type":"diff","path":"notes.md","oldText":old,"newText":new}]},
            "options":[{"optionId":"yes","kind":"allow_once","name":"Yes"},{"optionId":"no","kind":"reject_once","name":"No"}]}});
        std::fs::write(dir.join("in.jsonl"), format!("{prompt}\n")).unwrap();
        std::fs::write(dir.join("out.jsonl"), format!("{edit}\n")).unwrap();
        let request = mallee_driver::wire::of("grok").unwrap().pending(dir).unwrap();
        assert_eq!(request.once, Some(0));
        let rows = super::question_body(&crate::Question::default(), &request.asks, None, 80, crate::tui::Notes::All, 40);
        rows[..super::question_text(&rows)].iter().map(|(line, _)| line.to_string()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn an_approvals_lines_stand_as_they_came_and_a_plain_question_reads_as_a_paragraph() {
        let rows = |text: &str, options: &[&str], w| {
            let a = crate::types::Asks { text: text.into(), options: options.iter().map(|o| o.to_string()).collect(), ..Default::default() };
            let all = super::question_body(&crate::Question::default(), &a, None, w, crate::tui::Notes::All, 40);
            all[..super::question_text(&all)].iter().map(|(l, _)| l.to_string()).collect::<Vec<_>>()
        };
        let asks = |command: &str, w| rows(&format!("Bash command\n{command}\nDo you want to proceed?"), &["Yes", "No"], w);
        // A helper's card and the Inbox draw the question directly, without the open thread's fields.
        assert_eq!(rows("Allow it? Edit\nold:\n  line\nnew:\n  line  ", &["Yes", "No"], 60),
            ["Allow it? Edit", "old:", "  line", "new:", "  line ‹2 spaces›"]);
        assert_eq!(rows("Allow it? Edit\nold:\n  line\nnew:\n  line\u{a0}", &["Yes", "No"], 60),
            ["Allow it? Edit", "old:", "  line", "new:", "  line ‹U+00A0›"]);
        assert_eq!(rows("Allow it? Delete\npath: /a ‹2 spaces›", &["Yes", "No"], 60)[1], "path: /a ‹‹2 spaces›");
        assert_eq!(asks("echo\nrm -rf ~", 60), ["Bash command", "echo", "rm -rf ~", "Do you want to proceed?"]);
        assert_eq!(asks("if true\n    rm -rf ~", 60)[1..3], ["if true", "    rm -rf ~"]);
        assert_eq!(asks("echo\n\nrm -rf ~", 60)[1..4], ["echo", "", "rm -rf ~"]);
        // our own wrap is told from a line of the command's
        assert_eq!(asks("echo one two three four rm -rf ~", 24)[1..3], ["echo one two three four", "↪ rm -rf ~"]);
        assert_eq!(asks("   echo one two three rm -rf ~", 24)[1..3], ["   echo one two three rm", " ↪ -rf ~"]);
        assert_eq!(rows("Which of the two should I take first, the short or the long one?", &["Short", "Long"], 40),
            ["Which of the two should I take first,", "the short or the long one?"]);
        // told as one wherever it is a summary
        assert_eq!(crate::sub::on_one_row("echo\n\n  rm -rf ~\n"), "echo ⏎ rm -rf ~");
    }

    #[test]
    fn a_choice_has_its_detail_at_the_right_and_says_it_is_recommended_once() {
        let a = crate::types::Asks {
            text: "Which platform?".into(),
            options: vec!["iOS (Recommended)".into(), "Android".into()],
            notes: vec!["SwiftUI".into(), "needs the emulator on box, or a phone".into()],
            ..Default::default()
        };
        let q = crate::Question::default();
        let rows = |w| super::question_body(&q, &a, None, w, crate::tui::Notes::All, 40).into_iter().map(|(l, _)| l.to_string()).collect::<Vec<_>>();
        let wide = rows(60);
        assert_eq!(wide[2], format!("❯ 1  iOS  recommended{}SwiftUI", " ".repeat(32)));
        assert!(wide[3].starts_with("  2  Android") && wide[3].ends_with("a phone") && wide[3].chars().count() == 60, "{wide:?}");
        // (one that doesn't fit beside its answer takes them all under: never mixed)
        assert_eq!(rows(44)[3..], ["     SwiftUI", "  2  Android", "     needs the emulator on box, or a phone"]);
        q.air.set(1);
        assert_eq!((rows(60)[3].is_empty(), rows(60).last().unwrap().as_str()), (false, ""), "one blank row over what sends it");
        q.air.set(2);
        assert_eq!(rows(60)[3], "");
        // the blank rows never take the detail's: the choices stay where they are as you go through them
        for room in [5, 6, 7, 40] {
            let places = |pick| {
                let q = crate::Question { pick: Some(pick), ..Default::default() };
                q.air.set(2);
                let focused = |room| super::question_body(&q, &a, None, 24, crate::tui::Notes::Focused, room);
                let measured = focused(room);
                assert_eq!(measured.len(), focused(measured.len()).len(), "drawn as measured");
                measured.iter().map(|(l, _)| l.to_string()).enumerate().filter(|(_, l)| l.contains("iOS") || l.contains("Android")).map(|(i, _)| i).collect::<Vec<_>>()
            };
            if room >= 6 { assert_eq!(places(0), places(1), "room {room}"); }
        }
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
        assert_eq!(super::asked_words(&asked(&handed)).as_deref(), Some("Add --csv too"));
        assert_eq!(super::asked_words(&asked(&handed.replace('\n', "\r"))).as_deref(), Some("Add --csv too"), "pasted line breaks, kept as they came");
        assert_eq!(super::asked_words(&asked("Read /r/.git/mallee/handoffs/pi-1.md")), None);
        assert_eq!(super::asked_words(&asked("  fix it\nmore")).as_deref(), Some("fix it more"), "as the threads list has it");
        assert_eq!(super::asked_words(&asked("/model opus")), None);
        assert_eq!(super::asked_words(&asked("/goal ")), None);
        assert_eq!(super::asked_words(&asked("/goal Fix search")).as_deref(), Some("Fix search"));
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
        said_lines(content(), "## What the bag has today\n**Filters.** Three layouts.\n\n| Layout | Pages |\n|---|---|\n| Search box | Action Items, Marketing |", 200, &mut out);
        let text = |l: &Line| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>();
        assert_eq!(text(&out[0]), "What the bag has today");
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
        // two commands are two lines, whoever asks
        for ask in ["Allow it? Ran echo\nrm -rf ~", "Would you like to run the following command?\n$ echo\nrm -rf ~", "Allow $ echo\nrm -rf ~",
            "Requesting permission for:\necho\nrm -rf ~", "grok asks to: Tidy up\necho\nrm -rf ~", "Bash command\necho\nrm -rf ~\nDo you want to proceed?", "Some new agent wants this:\necho\nrm -rf ~"] {
            assert!(question_lines(ask, 60).iter().any(|l| l == "rm -rf ~"), "{ask}");
        }
        // a wide space is no margin
        assert_eq!(question_lines("Allow it? Ran cat <<E\n  a\n\u{3000}b", 60).len(), 3);
    }

    #[test]
    fn user_turns_follow_the_page_or_form_a_right_aligned_chat_block() {
        let mut page = Vec::new();
        yours(content(), "A short note\nsecond line", 80, &mut page);
        assert_eq!(page[1].to_string(), "A short note");
        assert!(page.iter().all(|line| line.alignment.is_none()));

        let mut chat = Vec::new();
        yours(Content { chat: true, ..content() }, "A short note\nsecond line", 80, &mut chat);
        assert_eq!(chat.remove(0).to_string(), MARKED, "a sign that draws nothing");
        assert_eq!(chat.iter().map(Line::width).collect::<Vec<_>>(), [14, 14], "a block of its own, no mark beside it");
        assert!(chat.iter().all(|l| l.alignment == Some(ratatui::layout::Alignment::Right)
            && l.spans.iter().all(|s| s.style.bg == Some(YOURS))));
        let mut narrow = Vec::new();
        yours(Content { chat: true, ..content() }, &"界".repeat(30), 32, &mut narrow);
        assert!(narrow.len() > 1 && narrow.iter().all(|line| line.width() <= 24));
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
    fn code_stands_on_the_words_column_and_a_diffs_sign_hangs() {
        let mut out = Vec::new();
        let text = "Words\n```rust\nfn a() {}\n```\n```diff\n-old\n+new\n```";
        // a panel with no gutter to hang into (the plan's, your own words) keeps to its width
        said_lines(content(), text, 40, &mut out);
        assert!(out.iter().all(|l| l.width() <= 40 && !l.spans.iter().any(|s| s.style.add_modifier.contains(HANGS))));
        out.clear();
        said_lines(super::Content { hang: true, ..content() }, text, 40, &mut out);
        let rows: Vec<String> = out.iter().map(ToString::to_string).collect();
        assert!(rows.iter().any(|r| r.starts_with("fn a()")) && rows.iter().any(|r| r.starts_with("+new")), "{rows:?}");
        assert!(out.iter().filter(|l| l.spans[0].style.add_modifier.contains(HANGS)).all(|l| l.width() == 41), "{rows:?}");
        assert!(rows.iter().any(|r| r.ends_with("copy") && r.chars().count() == 40), "{rows:?}");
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
        assert_eq!(row(t("Read src/a.rs", "")), "  ≡ Read src/a.rs");
        assert_eq!(row(t("Edited src/a.rs +3 −1", "ok")), "  ✎ src/a.rs +3 −1");
        assert_eq!(row(t("Used computer of claude-in-chrome", "")), "  ◎ Used computer of claude-in-chrome");
        assert_eq!(row(t("Ran false", "error")), "  ✗ false  failed");
        assert!(is_step(&step_row(&t("Ran x", "")).spans[0]));
    }

    #[test]
    fn the_thread_has_one_blank_line_between_things_never_two() {
        let blank = || Line::default();
        let out = guttered(vec![blank(), Line::from(format!("❯{MARKED}")), blank(), blank(), Line::from("hi"), blank(), blank(), blank(), Line::from("ok")], false, false);
        let text: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>().trim_end().to_string()).collect();
        assert_eq!(text, ["❯  hi", "", "   ok"]);
        // under the agent's line come its steps at once, its name and what is known of it kept whole
        let head = Line::from(vec![Span::raw(format!("◎{MARKED}")), Span::raw("codex"), Span::raw("  box · 9:18")]);
        // yours in Chat draws no sign, and is still found as where you speak
        let out = guttered(vec![Line::raw(MARKED), Line::from("hi")], true, false);
        assert_eq!((out.len(), out[0].width()), (1, GUTTER + 2));
        assert!(!out[0].spans[0].content.trim().is_empty());
        let out = guttered(vec![blank(), head, blank(), Line::from("≡ a.rs")], true, false);
        assert_eq!(out.iter().map(Line::to_string).collect::<Vec<_>>(), ["◎  codex  box · 9:18", "   ≡ a.rs"]);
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
    fn rows_are_cut_by_columns_at_any_width() {
        let rows = |text: &str, width| super::rows_of(vec![super::Span::raw(text.to_string())], width).into_iter().map(|r| r.iter().map(|s| s.content.as_ref()).collect::<String>()).collect::<Vec<_>>();
        assert_eq!(rows("abc", 0), ["a", "b", "c"]);
        assert_eq!(rows("東京a", 1), ["東", "京", "a"]);
        assert_eq!(rows("a東京", 2), ["a", "東", "京"]);
        // marks that are drawn count
        assert_eq!(rows("ab**cd`ef", 4), ["ab**", "cd`e", "f"]);
    }

    /// A narrow window has no room for the panel, but what stands over its line is only looked at all the same.
    #[test]
    fn nothing_behind_the_panel_takes_a_click_in_a_narrow_window_either() {
        crate::plan_comments::alone("view::tests::nothing_behind_the_panel_takes_a_click_in_a_narrow_window_either", || {
            let (mut app, _tx) = crate::plan_comments::app();
            // (a draft of several rows, which has no room there either)
            app.input.set("Paint the gate and then the fence");
            app.open_ribbon();
            for (w, room) in [(11, false), (60, true)] {
                app.hits.borrow_mut().clear();
                for y in 0..30 { super::hit(&app, 0, y, w, 1, Hit::Answer(0)); }
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, 30)).unwrap();
                t.draw(|f| { super::panel(&app, f, 0, 28, w); }).unwrap();
                assert_eq!(app.panel_shows.get() != super::PanelShows::Nothing, room, "{w}");
                let left: Vec<_> = app.hits.borrow().iter().filter(|(_, h)| *h == Hit::Answer(0)).map(|(r, _)| r.y).collect();
                assert!(left.iter().all(|y| *y <= super::grid::RULE || *y > 28), "{w}: {left:?}");
            }
        });
    }

    #[test]
    fn an_action_takes_a_click_on_each_of_its_rows() {
        crate::plan_comments::alone("view::tests::an_action_takes_a_click_on_each_of_its_rows", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let key = "stage|Continue";
            let line = super::Line::from(vec![super::Span::raw("  "), super::Span::raw("Continue with a sub of a long name"), super::Span::styled("", super::KEYED)]);
            app.shown = vec![super::Line::raw("above"), line, super::Line::raw("below")];
            app.folds = vec![(1, key.into())];
            // how high it is drawn in `rows` rows, and which take the click
            let hits = |rows: u16| {
                app.hits.borrow_mut().clear();
                app.heights.borrow_mut().1.clear();
                let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(16, rows)).unwrap();
                t.draw(|f| super::draw_lines(&app, f, f.area(), &app.shown, 0)).unwrap();
                app.hits.borrow().iter().filter(|(_, h)| matches!(h, crate::Hit::Row(id) if *id == super::row_id(key))).map(|(r, _)| (r.y, r.height)).collect::<Vec<_>>()
            };
            let whole = hits(12);
            assert!(whole.len() == 1 && whole[0].1 >= 3, "{whole:?}");
            assert_eq!(hits(3), [(0, 2)], "cut off at the top");
            assert_eq!(hits(1), []);
        });
    }

    #[test]
    fn wide_characters_wrap_by_the_columns_they_take() {
        let mut rows = Vec::new();
        super::hang(super::Span::raw("• "), vec![super::Span::raw("東京 大阪 京都 奈良 神戸")], 12, &mut rows);
        assert_eq!(rows.iter().map(|l| l.to_string().trim_end().to_string()).collect::<Vec<_>>(), ["• 東京 大阪", "  京都 奈良", "  神戸"]);
    }

    #[test]
    fn bold_runs_across_code_in_it() {
        let bold: Vec<(String, bool)> = inline("**`t4`, at `x`, is:** then", Style::new()).iter().filter(|s| !s.content.is_empty()).map(|s| (s.content.to_string(), s.style.add_modifier.contains(Modifier::BOLD))).collect();
        assert_eq!(bold, [("t4".into(), true), (", at ".into(), true), ("x".into(), true), (", is:".into(), true), (" then".into(), false)]);
    }

    #[test]
    fn sidebar_activity_stays_aligned() {
        for title in ["Bag settings", "東京の変更", "👩‍💻 work", "e\u{301}dit"] {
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
        assert_eq!(words(dial(96_000, 0, 0.0)), "96000 tokens · size not known");
    }

    /// Only by what opencode told when the person had it asked, for that very model.
    #[test]
    fn how_much_opencode_holds_is_told_or_not_known() {
        crate::plan_comments::alone("view::tests::how_much_opencode_holds_is_told_or_not_known", || {
            let (mut app, _tx) = crate::plan_comments::app();
            app.session.agent = "opencode".into();
            let mut on = |conv: &str, model: &str| {
                app.session.conv = Some(mallee::readers::Conversation { agent: "opencode", id: conv.into(), ..Default::default() });
                let usage = mallee::types::Usage { input: 1_000, cache_read: 90_000, cache_write: 2_000, out: 3_000, model: model.into(), ..Default::default() };
                app.session.live.insert(1, Box::new(mallee::types::Turn { n: 1, kind: "said".into(), usage: Some(Box::new(usage)), ..Default::default() }));
                memory(&app).map(|(used, of, _)| (used, of))
            };
            assert_eq!(on("a", "opencode-go/glm-6"), Some((96_000, 0)));
            mallee::readers::usage::keep_asked("opencode", Ok(&[]), Some(&[("opencode-go/glm-6".into(), 200_000)])).unwrap();
            // (another conversation: what was looked for is kept for two seconds)
            assert_eq!(on("b", "opencode-go/glm-6"), Some((96_000, 200_000)));
            assert_eq!(on("b", "other/glm-6"), Some((96_000, 0)));
        });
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
        let proposed = t("tool", "Edited a.txt +1", "");
        assert_eq!(Line::from(counted(&[&proposed])).to_string(), "1 unconfirmed");
        assert!(step_row(&proposed).to_string().ends_with("unconfirmed"));
        let failed = t("tool", "Edited a.txt +1", "error");
        assert_eq!(Line::from(counted(&[&failed])).to_string(), "1 failed");
        let wrote = t("tool", "Wrote notes.md +5", "ok");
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
