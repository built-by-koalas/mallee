//! Review in mallee: its files at the left by folder, a file's diff at the right with the findings
//! under their lines, all moved about as vim does and said through the review's verbs (add, reply,
//! resolve, reopen, read), the same ones `mallee review` takes.
//! O picks what to review, R picks an agent for a first pass.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use crate::grid::{MARGIN, RULE};

use mallee::filetree::{self, Entry};
pub use mallee_review::{File, Row, folds, pairs};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Finding {
    pub id: String,
    pub file: String,
    pub line: u64,
    /// open, addressed, resolved or wontfix: how it stands, its line there or not
    pub state: String,
    /// its line has changed since, and reads so no more: what it was
    pub outdated: Option<String>,
    pub kind: String,
    pub first: String,
    /// who said it first
    pub by: String,
    /// what was said after it: (who, words)
    pub replies: Vec<(String, String)>,
    /// the lines it suggests in place of its own
    pub suggest: String,
    pub severity: String,
    /// who it is for, as the review keeps it ("" everyone, "me", an agent): what a new one is filed with
    pub for_who: String,
    /// on GitHub too (the review keeps where): posted, or pulled from it
    pub remote: bool,
    /// who it is from and for as you say it, and where it sits for you: the review's sender, to and tray
    pub sender: String,
    pub to: String,
    pub tray: String,
    /// a claimed fix whose diff the review kept
    pub has_evidence: bool,
}

impl From<&mallee_review::Thread> for Finding {
    fn from(t: &mallee_review::Thread) -> Finding {
        Finding {
            id: t.id.clone(),
            file: t.file.clone(),
            line: t.line,
            state: t.standing.clone(),
            outdated: (t.state == "detached").then(|| t.anchor_text.clone()),
            kind: t.kind.clone(),
            first: t.first.clone(),
            by: t.posts.first().map(|p| p.author.clone()).unwrap_or_default(),
            replies: t.posts.iter().skip(1).map(|p| (p.author.clone(), p.body.clone())).collect(),
            suggest: t.suggest.clone(),
            severity: t.severity.clone(),
            for_who: t.for_.clone(),
            remote: t.on_github(),
            sender: t.sender.clone(),
            to: t.to.clone(),
            tray: t.tray.clone(),
            has_evidence: t.has_evidence,
        }
    }
}

impl Finding {
    /// Its tray's place in the issues panel: waiting for you, going out, just you, done.
    pub fn tray_at(&self) -> usize {
        ["for_you", "going_out", "just_you", "done"].iter().position(|t| *t == self.tray).unwrap_or(if self.state == "open" { 1 } else { 3 })
    }
}


/// What a line of the diff side is: a row of the file, or a finding under one.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Row(usize),
    Finding(String),
    /// unchanged rows folded away: [from, to)
    Fold(usize, usize),
}

/// The row `i` faces, in pairs as `pairs` gives them (none for a row past them, so none in one stream).
fn facing(pairs: &[Option<usize>], i: usize) -> Option<usize> {
    pairs.get(i).copied().flatten()
}

/// Words a comment can start from: 1 to 5 on an empty one.
pub const QUICK: [&str; 5] = ["nit: ", "question: why is this needed?", "issue: this needs a test", "suggestion: could this be simpler?", "praise: looks good"];

/// Something to review: a review kept here (its slug), or what the review opens (its words: a pull
/// request, the last commit, this branch).
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub slug: String,
    /// not reviewed yet: what the review opens for it
    pub open: Option<mallee_review::Open>,
    pub pr: Option<u64>,
    pub label: String,
    pub kind: String,
}

#[derive(Debug)]
enum Choices {
    Reviews(Vec<Target>),
    Agents(Vec<String>),
}

impl Choices {
    fn len(&self) -> usize {
        match self {
            Self::Reviews(all) => all.len(),
            Self::Agents(all) => all.len(),
        }
    }
}

/// The review's overview, read top down as Settings' grouped lists: its title and verdict, what
/// it is about, then each group's lines on a shade, the one in hand lit, where each points at the right.
fn draw_home(r: &Review, frame: &mut Frame, area: Rect, focused: bool) {
    let w = area.width as usize;
    let at = |y: u16| Rect { x: area.x, y: area.y + y, width: area.width, height: 1 };
    let verdict = if r.verdict.is_empty() {
        if w < 36 { String::new() } else { "   no verdict yet".into() }
    } else { format!("   {}", r.verdict) };
    frame.render_widget(Paragraph::new(Line::from(vec![Span::styled(format!("  {}", r.label), Style::new().bold()), Span::styled(verdict, crate::view::HOME_META), Span::styled(if r.busy > 0 { "   ⋯" } else { "" }, Style::new().fg(Color::Yellow))])), at(1));
    let read = r.files.iter().filter(|f| f.read).count();
    let open = r.findings.iter().filter(|f| f.state == "open").count();
    frame.render_widget(Paragraph::new(Line::styled(format!("  {} · {read} read · {open} open{}", files(r.files.len()), if r.path.is_empty() || w < 46 { String::new() } else { format!(" · a tour of {}", r.path.len()) }), dim())), at(2));
    let pad = 1;
    let card = w.saturating_sub(pad);
    let mut y = 4;
    // what it is about: the summary written for whoever reads it, and a pull request's own words (their first lines)
    let mut about: Vec<Line> = vec![];
    for l in wrapped(&r.summary, card.saturating_sub(2)).into_iter().filter(|l| !l.is_empty()).take(4) {
        about.push(Line::raw(format!("  {l}")));
    }
    if let Some(d) = &r.description {
        about.push(Line::from(vec![Span::styled(format!("  #{} {}", d.number, d.title), Style::new().bold()), Span::styled(format!("  by {}", d.author), dim())]));
        let body: String = d.body.lines().filter(|l| !l.trim_start().starts_with("<!--") && !l.trim().is_empty()).take(3).collect::<Vec<_>>().join(" ");
        for l in wrapped(&body, card.saturating_sub(2)).into_iter().take(3) {
            about.push(Line::styled(format!("  {l}"), dim()));
        }
        about.push(Line::styled("  P reads its GitHub threads in", dim()));
    }
    for l in about.into_iter().take(area.height.saturating_sub(11) as usize) {
        frame.render_widget(Paragraph::new(l), at(y));
        y += 1;
    }
    if y > 4 {
        y += 1;
    }
    let mut hits = r.hits.borrow_mut();
    hits.clear();
    let page = area.height.saturating_sub(y + 2) as usize;
    let rows = crate::right::review_rows(r.home_lines(), r.home_at, card, focused);
    if rows.is_empty() {
        frame.render_widget(Paragraph::new(Line::styled("  nothing in this review yet", dim())), at(y));
    }
    let start = crate::right::review_page(&rows, r.home_at, page);
    for (i, line) in rows.into_iter().skip(start).take(page) {
        let rect = Rect::new(area.x + pad as u16, area.y + y, card as u16, 1);
        let style = line.style;
        frame.render_widget(Paragraph::new(line).style(style), rect);
        if let Some(i) = i { hits.push((rect, Hit::Home(i))); }
        y += 1;
    }
    let hint = match (&r.mode, &r.writing) {
        // a gate being judged: what is written, on the hint's line
        (Mode::Gate(name), Some(wr)) => Line::from(vec![
            Span::styled(format!("  judge {name}: "), Style::new().bold()),
            Span::raw(wr.clone()),
            Span::styled("▍", Style::new().fg(Color::Cyan)),
            Span::styled(if wr.is_empty() { "  pass, warn or fail, then why · Enter · Esc" } else { "  Enter · Esc" }, dim()),
        ]),
        _ if w < 44 => Line::styled("  t files · Enter open · Esc", dim()),
        _ if w < 60 => Line::styled("  ↑↓ choose · Enter open · t files · Esc back", dim()),
        _ => Line::from(vec![Span::styled("  ↑↓ ", Style::new().bold()), Span::styled("choose   ", dim()), Span::styled("Enter ", Style::new().bold()), Span::styled("open   ", dim()), Span::styled("t ", Style::new().bold()), Span::styled("files   ", dim()), Span::styled("R ", Style::new().bold()), Span::styled("first pass   ", dim()), Span::styled("esc", Style::new().bold())]),
    };
    frame.render_widget(Paragraph::new(hint), at(area.height.saturating_sub(1)));
    if !r.foot().is_empty() {
        frame.render_widget(Paragraph::new(Line::styled(format!("  {}", r.foot()), Style::new().fg(Color::Yellow))), at(area.height.saturating_sub(2)));
    }
}

/// A checklist an agent judged the change by: a head with how many hold, then each item,
/// its mark, why and where it says so, the one in hand lit.
fn draw_checklist(r: &Review, frame: &mut Frame, area: Rect, focused: bool) {
    let w = area.width as usize;
    let at = |y: u16| Rect { x: area.x, y: area.y + y, width: area.width, height: 1 };
    let hold = r.checks.iter().filter(|c| c.mark == '✓').count();
    let head = Style::new().bg(Color::Indexed(236));
    frame.render_widget(Paragraph::new(Line::from(vec![
        Span::styled(format!("  {} ", r.label), head.bold()),
        Span::styled(format!(" {} asked · {hold} hold · {} to look at", r.checks.len(), r.checks.len() - hold), head),
        Span::styled(" ".repeat(w), head),
    ])), at(0));
    let what_w = r.checks.iter().map(|c| c.what.chars().count()).max().unwrap_or(0).clamp(12, 30);
    let mut y = 2;
    for (i, c) in r.checks.iter().enumerate() {
        if y + 2 >= area.height {
            break;
        }
        let colour = match c.mark { '✓' => Color::Green, '!' => Color::Yellow, _ => Color::Red };
        let look = c.mark != '✓';
        let room = w.saturating_sub(what_w + 10 + c.at.chars().count());
        let why: String = if c.why.chars().count() > room { c.why.chars().take(room.saturating_sub(1)).collect::<String>() + "…" } else { c.why.clone() };
        let line = Line::from(vec![
            Span::styled(format!("  {}  ", c.mark), Style::new().fg(colour).bold()),
            Span::styled(format!("{:<what_w$}  ", c.what), if look { Style::new().bold() } else { Style::new() }),
            Span::styled(format!("{why:<room$}  "), if look { Style::new() } else { Style::new().fg(Color::DarkGray) }),
            Span::styled(c.at.clone(), Style::new().fg(Color::Indexed(117))),
        ]);
        let line = if i == r.at { line.style(Style::new().bg(Color::Indexed(if focused { 238 } else { 236 }))) } else { line };
        frame.render_widget(Paragraph::new(line), at(y));
        y += 1;
    }
    let hint = Line::from(vec![Span::styled("  ↑↓ ", Style::new().bold()), Span::styled("an item   ", Style::new().fg(Color::DarkGray)), Span::styled("Enter ", Style::new().bold()), Span::styled("where it says so   ", Style::new().fg(Color::DarkGray)), Span::styled("esc", Style::new().bold())]);
    frame.render_widget(Paragraph::new(hint), at(area.height.saturating_sub(1)));
    if !r.foot().is_empty() {
        frame.render_widget(Paragraph::new(Line::styled(format!("  {}", r.foot()), Style::new().fg(Color::Yellow))), at(area.height.saturating_sub(2)));
    }
}

/// One line of the parts table, strictly clamped to `w` columns.
fn part_row_line(pi: usize, p: &mallee::review_parts::Part, w: usize, on: bool) -> Line<'static> {
    let fg = Color::Indexed(255);
    let num = format!("{} ", pi + 1);
    let nfiles = files(p.files.len());
    let mut tail_spans = vec![Span::styled(nfiles, if on { Style::new().fg(fg) } else { dim() })];
    if p.added > 0 {
        tail_spans.push(Span::styled(format!("  +{}", p.added), Style::new().fg(Color::Green)));
    }
    if p.removed > 0 {
        tail_spans.push(Span::styled(format!(" \u{2212}{}", p.removed), Style::new().fg(Color::Red)));
    }
    if p.open_findings > 0 {
        tail_spans.push(Span::styled(format!("  ◆{}", p.open_findings), Style::new().fg(Color::Yellow)));
    } else if on && p.read > 0 {
        tail_spans.push(Span::styled(format!("  {} of {} read", p.read, p.files.len()), dim()));
    }
    let tail_w: usize = tail_spans.iter().map(Span::width).sum();
    let keep_tail = w > tail_w + 16;
    let left_w = if keep_tail { w - tail_w - 2 } else { w };
    let name_w = left_w.saturating_sub(num.len()).min(24);
    let name = cut(&p.name, name_w);
    let folder_w = left_w.saturating_sub(num.len() + name_w + 2);
    let mut spans = vec![
        Span::styled(num, if on { Style::new().fg(Color::Cyan).bold() } else { dim() }),
        Span::styled(format!("{name:<name_w$}"), if on { Style::new().fg(fg).bold() } else { Style::new().fg(fg) }),
    ];
    if folder_w >= 6 {
        let f = cut(&p.folder, folder_w);
        spans.push(Span::raw("  "));
        spans.push(Span::styled(format!("{f:<folder_w$}"), dim()));
    }
    if keep_tail {
        let used: usize = spans.iter().map(Span::width).sum();
        spans.push(Span::raw(" ".repeat(w.saturating_sub(used + tail_w))));
        spans.extend(tail_spans);
    }
    Line::from(spans)
}

/// Draws named reading parts (compact 1-2 lines when narrow/low, full list from 88x30,
/// plus the active part's files beside it from 170 cols). Returns rows consumed.
#[allow(clippy::too_many_arguments)]
fn draw_parts(
    r: &Review,
    frame: &mut Frame,
    parts: &[mallee::review_parts::Part],
    under: u16,
    reviews: u16,
    h: u16,
    parts_room: bool,
    focused: bool,
    hits: &mut Vec<(Rect, Hit)>,
) -> u16 {
    let inner = reviews.saturating_sub(MARGIN * 2) as usize;
    let pi = parts.iter().position(|p| p.files.contains(&r.file)).unwrap_or(0);
    let active = &parts[pi];
    let fi = active.files.iter().position(|&i| i == r.file).unwrap_or(0);
    let key = |k: &'static str| Span::styled(k, Style::new().fg(Color::Cyan).bold());
    if !parts_room || r.parts_hidden {
        let right = format!("file {} of {}", fi + 1, active.files.len());
        let rw = right.len();
        let lead = format!("Part {} of {}  ", pi + 1, parts.len());
        let name = cut(&active.name, inner.saturating_sub(lead.len() + if inner > rw + lead.len() + 6 { rw + 2 } else { 0 }));
        let mut l = vec![key("Part "), Span::styled(format!("{} of {}  ", pi + 1, parts.len()), dim()), Span::styled(name, Style::new().bold())];
        let used: usize = l.iter().map(Span::width).sum();
        if used + 2 + rw <= inner {
            l.push(Span::raw(" ".repeat(inner - used - rw)));
            l.push(Span::styled(right, dim()));
        }
        put(frame, MARGIN, under, inner as u16, Line::from(l));
        if h >= 18 && inner >= 20 {
            let tail = "W all parts";
            let mut l = Vec::new();
            if let Some(next) = r.next_read(parts, true) {
                let label = match next {
                    NextRead::Stop(j) => format!("line {}", r.path[j].line),
                    NextRead::File(idx) => r.files[idx].path.rsplit('/').next().unwrap_or(&r.files[idx].path).to_string(),
                };
                let shown = cut(&label, inner.saturating_sub(3 + 2 + tail.len()));
                l.extend([key("]p"), Span::styled(format!(" {shown}  "), dim())]);
            }
            l.extend([key("W"), Span::styled(" all parts", dim())]);
            put(frame, MARGIN, under + 1, inner as u16, Line::from(l));
            return 2;
        }
        return 1;
    }
    // Full panel: cap height so the diff keeps at least 10 rows.
    let max_body = h.saturating_sub(16) as usize;
    let body_rows = parts.len().min(max_body).max(1);
    let head = Line::from(vec![
        Span::styled("Reading order  ", Style::new().bold()),
        Span::styled(format!("{} parts   ", parts.len()), dim()),
        key("]p"), Span::styled(" next file  ", dim()),
        key("[p"), Span::styled(" back  ", dim()),
        key("W"), Span::styled(" hide", dim()),
    ]);
    put(frame, MARGIN, under, inner as u16, head);
    let wide = reviews >= 170;
    let lw = if wide { (inner / 2).clamp(58, 86) } else { inner };
    let lit = Style::new().bg(if focused { TREE_SELECTED } else { Color::Indexed(236) });
    let start = pi.saturating_sub(body_rows / 2).min(parts.len().saturating_sub(body_rows));
    for (row_i, (k, p)) in parts.iter().enumerate().skip(start).take(body_rows).enumerate() {
        let y = under + 1 + row_i as u16;
        let on = k == pi;
        let line = part_row_line(k, p, lw, on);
        let line = if on { line.style(lit) } else { line };
        if on && focused {
            put(frame, MARGIN - 1, y, 1, Line::styled("▌", Style::new().fg(crate::view::accent()).bg(TREE_SELECTED)));
        }
        put(frame, MARGIN, y, lw as u16, line);
        hits.push((Rect { x: 0, y, width: MARGIN + lw as u16, height: 1 }, Hit::Part(k)));
    }
    if wide {
        let rx = MARGIN + lw as u16 + 2;
        let rw = inner.saturating_sub(lw + 2);
        let right_head = format!("{}  file {} of {}", cut(&active.name, rw.saturating_sub(18)), fi + 1, active.files.len());
        put(frame, rx, under, rw as u16, Line::styled(right_head, Style::new().bold()));
        let fstart = fi.saturating_sub(body_rows / 2).min(active.files.len().saturating_sub(body_rows));
        for (row_i, (idx, &file_i)) in active.files.iter().enumerate().skip(fstart).take(body_rows).enumerate() {
            let y = under + 1 + row_i as u16;
            let f = &r.files[file_i];
            let on = file_i == r.file;
            let name = f.path.rsplit('/').next().unwrap_or(&f.path);
            let why = r.path.iter().find(|s| s.file == f.path).map(|s| s.why.as_str()).unwrap_or("");
            let mark = if f.read { "✓" } else { " " };
            let name_style = if on {
                Style::new().bold()
            } else if f.read {
                dim()
            } else {
                Style::new()
            };
            let mut spans = vec![
                Span::styled(format!("{mark} {:>2} ", idx + 1), dim()),
                Span::styled(cut(name, rw.saturating_sub(18).min(24)), name_style),
            ];
            if f.added > 0 { spans.push(Span::styled(format!(" +{}", f.added), Style::new().fg(Color::Green))); }
            if f.removed > 0 { spans.push(Span::styled(format!(" \u{2212}{}", f.removed), Style::new().fg(Color::Red))); }
            let used: usize = spans.iter().map(Span::width).sum();
            if !why.is_empty() && used + 4 < rw {
                spans.push(Span::styled(format!("  {}", cut(why, rw - used - 2)), dim()));
            }
            let line = if on { Line::from(spans).style(lit) } else { Line::from(spans) };
            put(frame, rx, y, rw as u16, line);
        }
    }
    1 + body_rows as u16 + 1
}

/// The tour's head while the walk is on a stop: which stop of how many and its part, a dot
/// for each, then the stops around it (those passed ticked, it lit), each with why it is one.
fn tour_lines(path: &[Stop], k: usize, w: usize) -> Vec<Line<'static>> {
    let amber = Style::new().fg(Color::Yellow);
    let n = path.len();
    // which stop of how many, and its part, are in the breadcrumb and the line of how far through above
    let mut out = vec![];
    let shown = n.min(5);
    let start = k.saturating_sub(2).min(n - shown);
    for (i, st) in path.iter().enumerate().skip(start).take(shown) {
        let on = i == k;
        let at = format!("   {}", st.where_());
        let room = w.saturating_sub(10 + at.chars().count());
        let why: String = if st.why.chars().count() > room { st.why.chars().take(room.saturating_sub(1)).collect::<String>() + "…" } else { st.why.clone() };
        let line = Line::from(vec![
            Span::styled(if on { " › " } else { "   " }, amber),
            Span::styled(if i < k { "✓ " } else { "  " }, Style::new().fg(Color::Green)),
            Span::styled(format!("{:<3}", i + 1), Style::new().fg(Color::DarkGray)),
            Span::styled(why, if on { Style::new().bold() } else { Style::new().fg(Color::Gray) }),
            Span::styled(at, Style::new().fg(Color::DarkGray)),
        ]);
        out.push(if on { line.style(Style::new().bg(Color::Indexed(237))) } else { line });
    }
    out.push(Line::from(vec![Span::styled("   ]p ", Style::new().bold()), Span::styled("next stop   ", Style::new().fg(Color::DarkGray)), Span::styled("[p ", Style::new().bold()), Span::styled("back", Style::new().fg(Color::DarkGray))]));
    out
}

/// A stop on the reading path: where, why, and which part of the change it is in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stop {
    pub file: String,
    pub line: u64,
    pub old: bool,
    pub part: String,
    pub why: String,
}

impl Stop {
    fn where_(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }
}

fn stops(path: &[mallee_review::Stop]) -> Vec<Stop> {
    path.iter().map(|p| Stop { file: p.file.clone(), line: p.line, old: p.side == "old", part: p.part.clone(), why: p.why.clone() }).collect()
}

/// Where the cursor goes once a file's rows are here.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Land {
    First,
    Last,
    /// the file's last line (come to from the next file going up)
    End,
    /// a line of the file, on its old side (true) or its new
    Line(u64, bool),
    /// the opened finding, where its line was
    Opened,
}

/// What the words being written become.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    /// a finding on the lines in hand, or a reply to the finding in hand
    Comment,
    /// a change asked of the agent
    Ask,
    /// a reply to a finding (its id)
    Reply(String),
    /// why the finding (its id) will not be fixed
    WontFix(String),
    /// a gate (its name) judged: pass, warn or fail, then why
    Gate(String),
    /// a claimed fix (its id) sent back: why it does not hold
    SendBack(String),
}

/// A comment's type and severity, cycled in the composer (⌃T, ⌃G); the first is none said.
pub const TYPES: [&str; 6] = ["", "issue", "suggestion", "question", "note", "praise"];
pub const SEVERITIES: [&str; 5] = ["", "blocker", "major", "minor", "nit"];

/// What a click on the review lands on.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Stop(usize),
    Part(usize),
    Tree(usize),
    Item(usize),
    Preview(usize, Item),
    Pick(usize),
    Picker,
    /// a line of the overview
    Home(usize),
}

/// What mallee asks of the review, one after another on the review's own thread (writes keep their order).
#[derive(Debug)]
enum Job {
    /// the review's files, findings and verdict
    State(String),
    /// a verb (add, reply, resolve, verdict…) on a review, then the state it leaves
    Say(String, Vec<String>),
    /// the review opens something to review (the worktree, a commit, a pull request); it is then its current one
    Open(mallee_review::Open),
    /// The checkout's current review if kept, otherwise open the worktree review.
    Current,
    /// what there is to review
    Pick,
    /// the review looks at the worktree again (an agent is changing it), then its state
    Refresh(String, bool),
    /// a reading path drafted from the change, kept nowhere (the review's slug, is its map to open once here)
    Propose(String, bool),
    /// the repository's rules, and the pull request's description when it is one (the review's slug, is it a pr)
    Extras(String, bool),
    /// the diff behind a claimed fix (the review, the finding)
    Evidence(String, String),
}

/// What the review answered, for `Review::poll`.
#[derive(Debug)]
enum Done {
    Unchanged,
    State(String, Result<mallee_review::State, String>),
    Said(Result<String, String>),
    Pass(String, String),
    Opened(Result<mallee_review::State, String>),
    Picked(Vec<Target>),
    /// a file's rows (review, path), fetched on a thread of its own
    File(String, String, Result<Vec<Row>, String>),
    /// a reading path drafted from the change (not kept: the review's own is drawn when there is one)
    Path(String, Vec<Stop>, bool),
    Extras(String, Vec<mallee_review::Rule>, Option<mallee_review::Description>),
    Evidence(String, String),
    /// an image the review changes (review, path), read and made small enough to draw
    Image(String, String, Option<image::RgbaImage>),
}

/// An image as the review has it (`rev:path` in git, or the file in the checkout when `rev` is empty),
/// made no bigger than 96×64 pixels: half blocks draw two a cell, so 96 columns and 32 rows at most.
fn read_image(checkout: &std::path::Path, rev: &str, path: &str) -> Option<(image::RgbaImage, String)> {
    let bytes = if rev.is_empty() {
        std::fs::read(checkout.join(path)).ok()?
    } else {
        let o = Command::new("git").current_dir(checkout).args(["show", &format!("{rev}:{path}")]).stdin(Stdio::null()).output().ok()?;
        o.status.success().then_some(o.stdout)?
    };
    let img = image::load_from_memory(&bytes).ok()?;
    let size = format!("{}×{}", img.width(), img.height());
    // fine enough for kitty's graphics to draw it exactly; for blocks, small
    let most = if kitty() { 1600 } else { 192 };
    let img = if img.width() > most || img.height() > most { img.thumbnail(most, most) } else { img };
    Some((img.to_rgba8(), size))
}

/// An image file in half blocks, no wider than `w` cells and no taller than `rows`; none when it cannot be
/// read. Each is decoded once and kept, made small, for mallee's run.
// ponytail: kept for mallee's run, never let go; a cap if threads with hundreds of pictures come
pub fn picture(path: &str, w: usize, rows: usize) -> Option<Vec<Line<'static>>> {
    use std::sync::{Arc, Mutex, OnceLock};
    static KEPT: OnceLock<Mutex<HashMap<String, Option<Arc<image::RgbaImage>>>>> = OnceLock::new();
    let kept = KEPT.get_or_init(Default::default);
    let img = kept.lock().unwrap().get(path).cloned();
    let img = match img {
        Some(img) => img?,
        None => {
            // only ever made smaller: a small picture stays its own size
            // kept fine enough for the terminal to draw it exactly (kitty's graphics), made smaller only past that
            let img = image::open(path).ok().map(|i| if i.width() > 1600 || i.height() > 1600 { i.thumbnail(1600, 1600) } else { i }).map(|i| Arc::new(i.to_rgba8()));
            let mut kept = kept.lock().unwrap();
            // up to 10 MB each, decoded: a thread of a thousand pictures held 300 MB of them, where the thread keeps
            // each one's lines laid out already. What could not be opened stays known; only so many pictures do.
            // ponytail: the lot let go past 4 (40 MB at most), an LRU if a thread's pictures are decoded again too often
            if img.is_some() && kept.values().filter(|i| i.is_some()).count() >= 4 { kept.retain(|_, i| i.is_none()); }
            kept.insert(path.to_string(), img.clone());
            img?
        }
    };
    Some(if kitty() { placeholders(path, &img, w, rows) } else { blocks(&img, w, rows) })
}

/// An image in quadrant blocks, no wider than `w` cells and no taller than `rows`.
fn blocks(img: &image::RgbaImage, w: usize, rows: usize) -> Vec<Line<'static>> {
    // no taller than `rows`: as wide as that allows, at most `w`
    let cols = (img.width() as usize).div_ceil(2).min(w.saturating_sub(6)).max(1);
    let tall = (img.height() as usize * cols).div_ceil(2 * img.width().max(1) as usize).max(1);
    let wide = if tall > rows { (cols * rows / tall).max(1) } else { cols };
    let mut lines = image_lines(img, wide);
    for l in &mut lines {
        l.spans.remove(0); // the stream's indent: the thread has its own gutter
    }
    lines
}

/// Whether the terminal draws kitty's graphics placed by Unicode placeholders (Herdr's ghostty, kitty,
/// WezTerm), so a picture is shown exactly; MALLEE_IMAGES=blocks draws them in blocks anyway, as tmux needs.
/// Whether kitty's pictures are drawn here: in kitty, Ghostty, WezTerm, Herdr and Rex, which draw them, and
/// through tmux in front of one of them (`through_tmux`).
fn kitty() -> bool {
    // tests read the same in any terminal (kitty's own are tested by placeholders() itself)
    if cfg!(test) {
        return false;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let v = |k| std::env::var(k).unwrap_or_default();
        v("MALLEE_IMAGES") != "blocks" && v("TMUX").is_empty() && (matches!(v("TERM_PROGRAM").as_str(), "ghostty" | "kitty" | "WezTerm") || !v("KITTY_WINDOW_ID").is_empty() || v("TERM").contains("kitty") || !v("REX_BLOCK").is_empty())
    }) || through_tmux()
}

/// Inside tmux, in front of a terminal that draws kitty's pictures (kitty, Ghostty), with tmux letting
/// them pass (allow-passthrough): the placeholders are text tmux keeps, and what places the pictures goes
/// through it wrapped (`for_tmux`). Asked again every few seconds: the terminal in front can come later (a
/// session begun detached, attached from kitty after) or change, and what tmux passed on while none was
/// there was lost, so a new one in front is sent every picture again.
fn through_tmux() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ON: AtomicBool = AtomicBool::new(false);
    static WATCH: std::sync::Once = std::sync::Once::new();
    if std::env::var_os("TMUX").is_none() || std::env::var("MALLEE_IMAGES").is_ok_and(|v| v == "blocks") {
        return false;
    }
    // asked off the frame (tmux answers slowly on a busy machine): a frame never waits for it
    WATCH.call_once(|| {
        std::thread::spawn(|| {
            let ask = |what: &[&str]| Command::new("tmux").args(what).stdin(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
            let pane = std::env::var("TMUX_PANE").unwrap_or_default();
            let mut was = String::new();
            let (first, mut there, mut left) = (Instant::now(), false, None::<Instant>);
            loop {
                let passes = matches!(ask(&["show", "-gv", "allow-passthrough"]).as_str(), "on" | "all");
                // tmux 3.2a can exit when display evaluates client_created on a detached session.
                let front = if passes {
                    ask(&["list-clients", "-t", &pane, "-F", "#{client_termname} #{client_tty} #{client_created}"])
                } else {
                    String::new()
                };
                let on = front.contains("kitty") || front.contains("ghostty");
                if on && front != was {
                    send_again();
                }
                ON.store(on, Ordering::Relaxed);
                if there && front.is_empty() { left = Some(Instant::now()); }
                there = !front.is_empty();
                was = front;
                // with nothing passed on, no terminal would show them
                let (looked, away) = next_look(there || !passes, left.map(|t| t.elapsed()), first.elapsed());
                mallee::attention::wait(looked, away);
            }
        });
    });
    ON.load(Ordering::Relaxed)
}

/// How long until the terminal in front is asked for again: looked at, and with no one looking. `gone`: how
/// long one has been seen to be gone, None before the first; `asked`: how long ago the first look was. A
/// terminal come in front says so by its focus or its size, but not where tmux has no focus-events and the
/// size is the same: soon, while one is likely to come.
fn next_look(there: bool, gone: Option<Duration>, asked: Duration) -> (Duration, Duration) {
    let likely = gone.map_or(asked < Duration::from_secs(600), |t| t < Duration::from_secs(60));
    if !there && likely { return (Duration::from_secs(5), Duration::from_secs(5)); }
    (Duration::from_secs(60), Duration::from_secs(600))
}

#[cfg(test)]
#[test]
fn a_terminal_is_looked_for_often_only_while_one_is_likely_to_come() {
    let s = Duration::from_secs;
    let (soon, calm) = ((s(5), s(5)), (s(60), s(600)));
    assert_eq!(next_look(false, None, s(0)), soon);
    assert_eq!(next_look(false, None, s(599)), soon);
    assert_eq!(next_look(false, None, s(600)), calm, "none ever came");
    assert_eq!(next_look(true, None, s(0)), calm);
    assert_eq!(next_look(false, Some(s(59)), s(9999)), soon);
    assert_eq!(next_look(false, Some(s(60)), s(61)), calm, "left behind");
    assert_eq!(next_look(true, Some(s(3)), s(9999)), calm, "back");
}

/// kitty's graphics escape as tmux passes it on: in its passthrough, each ESC doubled.
fn for_tmux(escape: &str) -> String {
    format!("\x1bPtmux;{}\x1b\\", escape.replace('\x1b', "\x1b\x1b"))
}

/// Whether pictures are drawn now (inside tmux this can change: a kitty attached, or gone).
pub fn pictures() -> bool {
    kitty()
}

/// A cell's height over its width, as the terminal says (2 where it says nothing).
fn cell_shape() -> f32 {
    ratatui::crossterm::terminal::window_size().ok().filter(|s| s.width > 0 && s.height > 0 && s.columns > 0 && s.rows > 0).map_or(2.0, |s| (s.height as f32 / s.rows as f32) / (s.width as f32 / s.columns as f32))
}

/// kitty's marks for a placeholder's row and column (rowcolumn-diacritics.txt): the nth mark is n.
const MARKS: &str = "\u{305}\u{30D}\u{30E}\u{310}\u{312}\u{33D}\u{33E}\u{33F}\u{346}\u{34A}\u{34B}\u{34C}\u{350}\u{351}\u{352}\u{357}\u{35B}\u{363}\u{364}\u{365}\u{366}\u{367}\u{368}\u{369}\u{36A}\u{36B}\u{36C}\u{36D}\u{36E}\u{36F}\u{483}\u{484}\u{485}\u{486}\u{487}\u{592}\u{593}\u{594}\u{595}\u{597}\u{598}\u{599}\u{59C}\u{59D}\u{59E}\u{59F}\u{5A0}\u{5A1}\u{5A8}\u{5A9}\u{5AB}\u{5AC}\u{5AF}\u{5C4}\u{610}\u{611}\u{612}\u{613}\u{614}\u{615}\u{616}\u{617}\u{657}\u{658}\u{659}\u{65A}\u{65B}\u{65D}\u{65E}\u{6D6}\u{6D7}\u{6D8}\u{6D9}\u{6DA}\u{6DB}\u{6DC}\u{6DF}\u{6E0}\u{6E1}\u{6E2}\u{6E4}\u{6E7}\u{6E8}\u{6EB}\u{6EC}\u{730}\u{732}\u{733}\u{735}\u{736}\u{73A}\u{73D}\u{73F}\u{740}\u{741}\u{743}\u{745}\u{747}\u{749}\u{74A}\u{7EB}\u{7EC}\u{7ED}\u{7EE}\u{7EF}\u{7F0}\u{7F1}\u{7F3}\u{816}\u{817}\u{818}\u{819}\u{81B}\u{81C}\u{81D}\u{81E}\u{81F}\u{820}\u{821}\u{822}\u{823}\u{825}\u{826}\u{827}\u{829}\u{82A}\u{82B}\u{82C}\u{82D}\u{951}\u{953}\u{954}\u{F82}\u{F83}\u{F86}\u{F87}\u{135D}\u{135E}\u{135F}\u{17DD}\u{193A}\u{1A17}\u{1A75}\u{1A76}\u{1A77}\u{1A78}\u{1A79}\u{1A7A}\u{1A7B}\u{1A7C}\u{1B6B}\u{1B6D}\u{1B6E}\u{1B6F}\u{1B70}\u{1B71}\u{1B72}\u{1B73}\u{1CD0}\u{1CD1}\u{1CD2}\u{1CDA}\u{1CDB}\u{1CE0}\u{1DC0}\u{1DC1}\u{1DC3}\u{1DC4}\u{1DC5}\u{1DC6}\u{1DC7}\u{1DC8}\u{1DC9}\u{1DCB}\u{1DCC}\u{1DD1}\u{1DD2}\u{1DD3}\u{1DD4}\u{1DD5}\u{1DD6}\u{1DD7}\u{1DD8}\u{1DD9}\u{1DDA}\u{1DDB}\u{1DDC}\u{1DDD}\u{1DDE}\u{1DDF}\u{1DE0}\u{1DE1}\u{1DE2}\u{1DE3}\u{1DE4}\u{1DE5}\u{1DE6}\u{1DFE}\u{20D0}\u{20D1}\u{20D4}\u{20D5}\u{20D6}\u{20D7}\u{20DB}\u{20DC}\u{20E1}\u{20E7}\u{20E9}\u{20F0}\u{2CEF}\u{2CF0}\u{2CF1}\u{2DE0}\u{2DE1}\u{2DE2}\u{2DE3}\u{2DE4}\u{2DE5}\u{2DE6}\u{2DE7}\u{2DE8}\u{2DE9}\u{2DEA}\u{2DEB}\u{2DEC}\u{2DED}\u{2DEE}\u{2DEF}\u{2DF0}\u{2DF1}\u{2DF2}\u{2DF3}\u{2DF4}\u{2DF5}\u{2DF6}\u{2DF7}\u{2DF8}\u{2DF9}\u{2DFA}\u{2DFB}\u{2DFC}\u{2DFD}\u{2DFE}\u{2DFF}\u{A66F}\u{A67C}\u{A67D}\u{A6F0}\u{A6F1}\u{A8E0}\u{A8E1}\u{A8E2}\u{A8E3}\u{A8E4}\u{A8E5}\u{A8E6}\u{A8E7}\u{A8E8}\u{A8E9}\u{A8EA}\u{A8EB}\u{A8EC}\u{A8ED}\u{A8EE}\u{A8EF}\u{A8F0}\u{A8F1}\u{AAB0}\u{AAB2}\u{AAB3}\u{AAB7}\u{AAB8}\u{AABE}\u{AABF}\u{AAC1}\u{FE20}\u{FE21}\u{FE22}\u{FE23}\u{FE24}\u{FE25}\u{FE26}\u{10A0F}\u{10A38}\u{1D185}\u{1D186}\u{1D187}\u{1D188}\u{1D189}\u{1D1AA}\u{1D1AB}\u{1D1AC}\u{1D1AD}\u{1D242}\u{1D243}\u{1D244}";

/// What is still to be sent to the terminal: images to place, each once, by kitty's graphics protocol.
static SENDING: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// The images placed so far, as (path, columns, rows): the id each was placed under, what was sent for it
/// (made once: a screenshot's PNG takes a while), and whether the terminal has it now.
type Placed = HashMap<(String, usize, usize), (u32, std::sync::Arc<String>, bool)>;
fn sent() -> &'static std::sync::Mutex<Placed> {
    static SENT: std::sync::OnceLock<std::sync::Mutex<Placed>> = std::sync::OnceLock::new();
    SENT.get_or_init(Default::default)
}

/// Takes what is to be sent to the terminal before its next frame (mallee writes it as it is).
/// The terminal may have let go of what was sent (a pane hidden, a resize): every picture is sent again
/// the next time it is drawn.
pub fn send_again() {
    for p in sent().lock().unwrap().values_mut() {
        p.2 = false;
    }
}

pub fn kitty_sending() -> String {
    std::mem::take(&mut *SENDING.lock().unwrap())
}

/// Changes' diffs, read without a review: the branch since its base with edits on top, or the edits alone.
pub(super) const CHANGES: &str = "changes";
pub(super) const UNCOMMITTED: &str = "uncommitted";

/// "1 file", "3 files".
pub(super) fn files(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

/// A review's name with each whole commit id cut to its first 9 characters, as git shows them.
fn short_commits(label: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    for c in label.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_hexdigit() {
            run.push(c);
            continue;
        }
        out += if run.len() == 40 { &run[..9] } else { &run };
        run.clear();
        out.push(c);
    }
    out.pop();
    out
}

/// An image placed for kitty's graphics in `cols` × `rows` cells: sent once (as PNG, in 4096-byte pieces,
/// a virtual placement the placeholders show), then its id.
/// A picture's id at the terminal, from what it shows: the terminal keeps one set of ids for every program
/// drawing in it, so two mallees counting from the same start drew each other's pictures (your avatar as
/// codex's logo). The same picture always has the same id; in the foreground's 24 bits, never 0.
// ponytail: two different pictures sharing 24 hashed bits is possible but rare; a terminal-wide registry if it shows
fn picture_id(img: &image::RgbaImage, cols: usize, rows: usize) -> u32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (img.dimensions(), img.as_raw(), cols, rows).hash(&mut h);
    (h.finish() as u32 & 0xff_ffff).max(1)
}

fn place(path: &str, img: &image::RgbaImage, cols: usize, rows: usize) -> u32 {
    let mut sent = sent().lock().unwrap();
    let key = (path.to_string(), cols, rows);
    // each picture keeps its id; sent again (after send_again) as it was made
    let encode = |id: u32| {
        let mut png = Vec::new();
        let mut text = String::new();
        if img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).is_ok() {
            let pieces: Vec<&[u8]> = png.chunks(3072).collect();
            for (i, piece) in pieces.iter().enumerate() {
                let head = if i == 0 { format!("i={id},a=T,U=1,f=100,t=d,c={cols},r={rows},") } else { String::new() };
                let escape = format!("\x1b_Gq=2,{head}m={};{}\x1b\\", u8::from(i + 1 < pieces.len()), crate::nav::base64(piece));
                text.push_str(&if through_tmux() { for_tmux(&escape) } else { escape });
            }
        }
        std::sync::Arc::new(text)
    };
    let (id, escapes) = match sent.get(&key) {
        Some((id, _, true)) => return *id,
        Some((id, escapes, false)) if !escapes.is_empty() => (*id, escapes.clone()),
        Some((id, _, false)) => (*id, encode(*id)),
        None => { let id = picture_id(img, cols, rows); (id, encode(id)) }
    };
    // a picture's PNG kept to send again is MBs: only the latest few are, the rest made again if needed
    // ponytail: the lot let go past 16, an LRU if pictures are sent again often enough to be slow
    if sent.values().filter(|p| !p.1.is_empty()).count() >= 16 {
        for p in sent.values_mut() { p.1 = Default::default(); }
    }
    SENDING.lock().unwrap().push_str(&escapes);
    sent.insert(key, (id, escapes, true));
    id
}

/// An image as kitty's Unicode placeholders, as large as it is (in the terminal's cells), at most `w`
/// across and `rows` down: each cell U+10EEEE marked with its row and column, its colour the image's id.
fn placeholders(path: &str, img: &image::RgbaImage, w: usize, rows: usize) -> Vec<Line<'static>> {
    let (iw, ih) = (img.width().max(1) as f32, img.height().max(1) as f32);
    let shape = cell_shape();
    let cell_w = ratatui::crossterm::terminal::window_size().ok().filter(|s| s.width > 0 && s.columns > 0).map_or(10.0, |s| s.width as f32 / s.columns as f32);
    let most = MARKS.chars().count();
    let mut cols = ((iw / cell_w).ceil() as usize).clamp(1, w.max(1)).min(most);
    let mut down = ((ih * cols as f32 / (iw * shape)).round() as usize).max(1);
    if down > rows.min(most) {
        cols = ((cols * rows.min(most)) / down).max(1);
        down = rows.min(most);
    }
    let id = place(path, img, cols, down);
    let colour = Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8);
    let mark = |n: usize| MARKS.chars().nth(n).unwrap_or('\u{305}');
    (0..down)
        .map(|y| {
            let mut row = String::new();
            for x in 0..cols {
                row.push('\u{10EEEE}');
                row.push(mark(y));
                row.push(mark(x));
            }
            Line::from(Span::styled(row, Style::new().fg(colour)))
        })
        .collect()
}

/// An image in the review's stream, under its row, indented as its code is: exactly where the terminal
/// draws kitty's graphics (`rows` at most), else in blocks.
fn in_stream(path: &str, img: &image::RgbaImage, w: usize, rows: usize) -> Vec<Line<'static>> {
    if !kitty() {
        return image_lines(img, w);
    }
    // the same path changed (a review read again) is another picture: a few of its pixels tell them apart
    let mark: u64 = img.as_raw().iter().step_by(97).map(|b| *b as u64).sum();
    let key = format!("{path}#{}x{}#{mark}", img.width(), img.height());
    let mut lines = placeholders(&key, img, w, rows);
    for l in &mut lines {
        l.spans.insert(0, Span::raw("      "));
    }
    lines
}

/// Who said a turn, as a picture two cells wide in the thread's gutter (as Delta shows them): "you" your
/// GitHub picture, round; an agent its logo. None where the terminal cannot draw it, or
/// it is not had yet.
pub fn mark(who: &str) -> Option<Span<'static>> {
    use std::sync::{Mutex, OnceLock};
    if !kitty() {
        return None;
    }
    static KEPT: OnceLock<Mutex<HashMap<String, Option<image::RgbaImage>>>> = OnceLock::new();
    let kept = KEPT.get_or_init(Default::default);
    let img = kept.lock().unwrap().get(who).cloned();
    let img = match img {
        Some(img) => img?,
        None => {
            let img = if who == "you" { avatar() } else { logo(who) };
            // the avatar may come later (it is fetched): not had yet is asked again
            if img.is_some() || who != "you" {
                kept.lock().unwrap().insert(who.to_string(), img.clone());
            }
            img?
        }
    };
    let id = place(&format!("mark:{who}"), &img, 2, 1);
    let mark = |n: usize| MARKS.chars().nth(n).unwrap_or('\u{305}');
    let cells: String = (0..2).flat_map(|x| ['\u{10EEEE}', mark(0), mark(x)]).collect();
    Some(Span::styled(cells, Style::new().fg(Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8))))
}

/// mallee's cache: ~/.cache/mallee/<name>.
fn cache(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache/mallee").join(name)
}

/// Your GitHub picture, cut round; fetched once (by gh, as you) in the background, None until it is.
fn avatar() -> Option<image::RgbaImage> {
    let local = std::env::var_os("MALLEE_AVATAR").map(std::path::PathBuf::from);
    let file = local.clone().unwrap_or_else(|| cache("avatar.png"));
    if local.is_none() && !file.is_file() {
        static ASKED: std::sync::Once = std::sync::Once::new();
        ASKED.call_once(|| {
            std::thread::spawn(move || {
                let url = Command::new("gh").args(["api", "user", "--jq", ".avatar_url"]).stdin(Stdio::null()).output().ok().filter(|o| o.status.success());
                let Some(url) = url.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|u| u.starts_with("https://")) else { return };
                let sep = if url.contains('?') { '&' } else { '?' };
                let Ok(out) = Command::new("curl").args(["-fsSL", "--max-time", "10", "--max-filesize", "4194304"])
                    .arg(format!("{url}{sep}s=64")).stdin(Stdio::null()).output() else { return };
                if !out.status.success() { return; }
                let Ok(image) = image::load_from_memory(&out.stdout) else { return };
                let _ = std::fs::create_dir_all(cache(""));
                let Ok(mut tmp) = tempfile::NamedTempFile::new_in(cache("")) else { return };
                if image.thumbnail(64, 64).write_to(&mut tmp, image::ImageFormat::Png).is_ok() {
                    let _ = tmp.persist_noclobber(file);
                }
            });
        });
        return None;
    }
    let mut img = image::ImageReader::open(&file).ok()?.with_guessed_format().ok()?.decode().ok()?.thumbnail(64, 64).to_rgba8();
    let (w, h) = img.dimensions();
    let (cx, cy, r) = (w as f32 / 2.0, h as f32 / 2.0, w.min(h) as f32 / 2.0);
    for (x, y, p) in img.enumerate_pixels_mut() {
        if (x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2) > r * r {
            p[3] = 0;
        }
    }
    Some(img)
}

/// Icons ship with the binary, including on clean installations. Each gets a clear edge, a pixel or two on
/// screen: a tile drawn to its cells' very ends touches the state mark beside it and the logo under it.
fn logo(agent: &str) -> Option<image::RgbaImage> {
    let icon = image::load_from_memory(mallee::icons::of(agent).png?).ok()?.to_rgba8();
    let edge = icon.width() / 10;
    let mut img = image::RgbaImage::new(icon.width() + 2 * edge, icon.height() + 2 * edge);
    image::imageops::replace(&mut img, &icon, edge.into(), edge.into());
    Some(img)
}

#[test]
fn all_agent_icons_ship_with_the_terminal() {
    for name in crate::mux::AGENTS {
        let img = logo(name).unwrap();
        assert_eq!(img.dimensions(), (76, 76));
        assert!(img.pixels().any(|pixel| pixel[3] != 0));
        assert!(img.enumerate_pixels().all(|(x, y, pixel)| (6..70).contains(&x) && (6..70).contains(&y) || pixel[3] == 0), "{name} touches what is beside it");
    }
}

/// The quadrant block for four pixels lit (bit 0 top left, 1 top right, 2 bottom left, 3 bottom right):
/// blocks every terminal font has.
fn quadrant(bits: u8) -> char {
    [' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█'][bits as usize & 15]
}

/// An image in quadrant blocks: each cell four pixels (two across, two down) in two colours, those brighter
/// than the cell's middle drawn, the rest its ground, so it is twice as fine as half blocks. At most `w`
/// cells wide; what is see-through shows the terminal's own ground.
pub fn image_lines(img: &image::RgbaImage, w: usize) -> Vec<Line<'static>> {
    let (iw, ih) = img.dimensions();
    let cols = ((iw as usize).div_ceil(2)).min(w.max(1));
    let scale = iw as f32 / (cols * 2) as f32;
    // a cell is about twice as tall as wide: its two pixels down each stand for twice the image its two across do
    let down = scale * 2.0;
    let px_rows = ((ih as f32 / down) as usize).max(1);
    let px = |x: usize, y: usize| -> Option<[u8; 3]> {
        if y >= px_rows {
            return None;
        }
        let p = img.get_pixel(((x as f32 * scale) as u32).min(iw - 1), ((y as f32 * down) as u32).min(ih - 1));
        (p[3] >= 128).then_some([p[0], p[1], p[2]])
    };
    let light = |c: [u8; 3]| c[0] as u32 * 299 + c[1] as u32 * 587 + c[2] as u32 * 114;
    let mean = |cs: &[[u8; 3]]| -> Option<Color> {
        (!cs.is_empty()).then(|| {
            let n = cs.len() as u32;
            let sum = cs.iter().fold([0u32; 3], |a, c| [a[0] + c[0] as u32, a[1] + c[1] as u32, a[2] + c[2] as u32]);
            Color::Rgb((sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8)
        })
    };
    (0..px_rows.div_ceil(2))
        .map(|cy| {
            let mut line = vec![Span::raw("      ")];
            for cx in 0..cols {
                let cell: Vec<Option<[u8; 3]>> = (0..4).map(|i| px(cx * 2 + i % 2, cy * 2 + i / 2)).collect();
                let seen: Vec<[u8; 3]> = cell.iter().flatten().copied().collect();
                // the drawn pixels: the see-through left as ground; else those brighter than the cell's middle
                let cut = if seen.len() < 4 { None } else { Some(seen.iter().map(|c| light(*c)).sum::<u32>() / 4) };
                let on = |c: &Option<[u8; 3]>| match (c, cut) {
                    (None, _) => false,
                    (Some(_), None) => true,
                    (Some(c), Some(m)) => light(*c) > m,
                };
                let bits = cell.iter().enumerate().filter(|(_, c)| on(c)).fold(0u8, |b, (i, _)| b | 1 << i);
                let fore: Vec<[u8; 3]> = cell.iter().filter(|c| on(c)).flatten().copied().collect();
                let back: Vec<[u8; 3]> = cell.iter().filter(|c| !on(c)).flatten().copied().collect();
                let mut st = Style::new().underline_color(crate::view::PICTURE);
                if let Some(c) = mean(&fore) {
                    st = st.fg(c);
                }
                st = st.bg(mean(&back).unwrap_or(Color::Reset));
                line.push(Span::styled(quadrant(bits).to_string(), st));
            }
            Line::from(line)
        })
        .collect()
}

// Porcelain alone stays "M" across successive saves. Include the changed files' times and
// sizes, and enumerate untracked files inside new folders. Do this off the draw thread.
fn worktree_stamp(root: &std::path::Path) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    use std::os::unix::ffi::OsStrExt;
    let git = |args: &[&str]| Command::new("git").arg("--no-optional-locks").args(args)
        .current_dir(root).output().ok().filter(|o| o.status.success()).map(|o| o.stdout);
    let mut stamp = std::hash::DefaultHasher::new();
    git(&["rev-parse", "HEAD"])?.hash(&mut stamp);
    let status = git(&["status", "--porcelain", "-z", "--no-renames", "-uall"])?;
    status.hash(&mut stamp);
    for path in status.split(|&b| b == 0).filter_map(|entry| entry.get(3..)) {
        if let Ok(m) = root.join(std::ffi::OsStr::from_bytes(path)).symlink_metadata() {
            (m.len(), m.modified().ok()).hash(&mut stamp);
        }
    }
    Some(stamp.finish())
}

fn work(root: PathBuf, jobs: Receiver<Job>, done: Sender<Done>) {
    let reviews = mallee_review::Reviews::at(&root);
    let state = |slug: &str| reviews.on(slug).state().map_err(|e| e.to_string());
    let mut checked = None;
    for job in jobs {
        let out = match job {
            Job::State(slug) => vec![Done::State(slug.clone(), state(&slug))],
            Job::Say(slug, args) => {
                // the keys' verbs said as `mallee review` would take them, in process
                let mut words = args;
                if !slug.is_empty() { words.extend(["-t".into(), slug.clone()]); }
                let said = mallee_review::cli::run(&root, &words, false, String::new)
                    .map(|out| out.trim().lines().last().unwrap_or("done").to_owned()).map_err(|e| e.to_string());
                vec![Done::Said(said), Done::State(slug.clone(), state(&slug))]
            }
            Job::Open(what) => vec![Done::Opened(reviews.open(&what).map_err(|e| e.to_string()))],
            Job::Current => {
                let opened = match mallee_review::engine::Repo::open(&root) {
                    Ok(repo) => match repo.slug_for(None) {
                        Ok(slug) => {
                            if slug.starts_with("worktree") {
                                let _ = repo.refresh_worktree(&slug);
                            }
                            state(&slug)
                        }
                        Err(_) => reviews.open(&mallee_review::Open::Worktree).map_err(|e| e.to_string()),
                    },
                    Err(_) => reviews.open(&mallee_review::Open::Worktree).map_err(|e| e.to_string()),
                };
                vec![Done::Opened(opened)]
            }
            Job::Pick => vec![Done::Picked(targets(&reviews))],
            Job::Propose(slug, map) => vec![Done::Path(slug.clone(), reviews.on(&slug).propose_path().map(|p| stops(&p)).unwrap_or_default(), map)],
            Job::Refresh(slug, force) => {
                let stamp = worktree_stamp(&root).map(|s| (slug.clone(), s));
                if !force && stamp.is_some() && checked == stamp {
                    vec![Done::Unchanged]
                } else {
                    let result = mallee_review::engine::Repo::open(&root).and_then(|repo| repo.refresh_worktree(&slug))
                        .map_err(|e| e.to_string()).and_then(|_| state(&slug));
                    if result.is_ok() { checked = stamp; }
                    vec![Done::State(slug, result)]
                }
            }
            Job::Extras(slug, pr) => {
                let on = reviews.on(&slug);
                vec![Done::Extras(slug, on.rules().unwrap_or_default(), if pr { on.description().ok() } else { None })]
            }
            Job::Evidence(slug, id) => vec![Done::Evidence(id.clone(), reviews.on(&slug).evidence(&id).unwrap_or_else(|e| e.to_string()))],
        };
        for d in out {
            if done.send(d).is_err() {
                return;
            }
        }
    }
}

/// What there is to review: the reviews kept here, the last commit and this branch, then the pull requests not among them.
fn targets(reviews: &mallee_review::Reviews) -> Vec<Target> {
    let root = reviews.root();
    let mut all: Vec<Target> = reviews.list().unwrap_or_default().into_iter().map(|r| Target { slug: r.slug, open: None, pr: r.target.number, label: r.label, kind: r.kind }).collect();
    // the last commit, and this branch against its base, by their commits (a review of HEAD would move with it)
    let git = |args: &[&str]| Command::new("git").current_dir(root).args(args).stdin(Stdio::null()).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let head = git(&["rev-parse", "--short", "HEAD"]);
    if !head.is_empty() {
        let range = format!("{head}~1..{head}");
        if !all.iter().any(|t| t.label == range) {
            all.push(Target { slug: String::new(), open: Some(mallee_review::Open::Range(range.clone())), pr: None, label: format!("{head} {}", git(&["log", "-1", "--format=%s"])), kind: "commit".into() });
        }
        let base = reviews.base().unwrap_or_default();
        let ahead = git(&["rev-list", "--count", &format!("{base}..HEAD")]);
        if !base.is_empty() && ahead != "0" && !ahead.is_empty() {
            let range = format!("{base}..{head}");
            // reviewed already: the kept review is the one listed
            if !all.iter().any(|t| t.label == range) {
                let commits = if ahead == "1" { "1 commit".to_string() } else { format!("{ahead} commits") };
                all.push(Target { slug: String::new(), open: Some(mallee_review::Open::Range(range.clone())), pr: None, label: format!("{range}  ({commits} on this branch)"), kind: "branch".into() });
            }
        }
    }
    for pr in reviews.prs().unwrap_or_default() {
        if !all.iter().any(|t| t.pr == Some(pr.number)) {
            all.push(Target { slug: String::new(), open: Some(mallee_review::Open::Pr(pr.number)), pr: Some(pr.number), label: format!("#{} {}", pr.number, pr.title), kind: "pr".into() });
        }
    }
    all
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Files,
    Diff,
}

/// Where a line of the review's overview goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Home {
    Stop(usize),
    Finding(String),
    Folder(String),
    /// a gate, judged with ↵
    Gate(String),
    /// a rule of the repository's (its place in the list)
    Rule(usize),
}

/// What a key comes to, for mallee.
#[derive(Debug, PartialEq)]
pub enum Out {
    Stay,
    Leave,
    /// choose an agent for a first pass
    Pass,
    /// remember the diff layout
    Split,
    /// the open findings to the agent, to fix
    Fix,
    /// the keys to the agent beside it (i or a, as vim goes to insert)
    Agent,
    /// words to the agent: a change asked of it at the lines in hand
    Ask(String, String),
    /// one finding to the agent, to fix (its id)
    FixOne(String),
    /// lines of a file browsed, for the draft: where they are and their code
    Attach(String),
    /// what a checklist's item points at, to show (a finding, a file's line)
    Show(String),
    /// what an agent showed before (-1) or after (1) the one in hand
    Shown(isize),
    /// a file of the repository, at a line, in the person's editor
    Edit(String, u64),
}

enum NextRead {
    Stop(usize),
    File(usize),
}

/// What an agent asked to be shown, waiting on the review's answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Want {
    File(String),
    Finding(String),
    Stop(usize),
    Path,
}

#[derive(Debug)]
pub struct Review {
    pub(super) root: PathBuf,
    pub slug: String,
    /// opened by its name, before an approval perhaps: no newer one takes its place
    pub(super) named: bool,
    pub label: String,
    /// what was judged of it, as the review says (no verdict, approved…)
    pub verdict: String,
    /// what the review is about, as written for the person about to read it
    pub summary: String,
    /// what must hold before merging, and what was judged
    pub gates: Vec<mallee_review::Gate>,
    /// the repository's rules, and a pull request's description, read once a review is opened (the review they are of)
    pub rules: Vec<mallee_review::Rule>,
    pub description: Option<mallee_review::Description>,
    extras_of: String,
    /// the diffs behind claimed fixes, fetched when their finding is opened
    evidence: HashMap<String, String>,
    pub files: Vec<File>,
    pub findings: Vec<Finding>,
    pub file: usize,
    pub rows: Vec<Row>,
    pub at: usize,
    pub side: Side,
    /// words being written: a finding on the line in hand, or a reply to the finding in hand
    pub writing: Option<String>,
    /// a comment put aside, and the place it was on: `c` on a line goes on with it
    held_comment: String,
    /// the number whose quick words stand in the comment, till the next key: text makes it the first of yours, any other
    /// keeps the quick words, to type on behind them
    quick: Option<char>,
    held_at: String,
    /// replies and judgements put aside, each for its own finding or gate
    aside: Vec<(Mode, String)>,
    /// words on their way to the review, back here where it does not take them: `said` until `act` has them
    said: Option<(Mode, String)>,
    saying: Vec<Option<(Mode, String)>>,
    picking: Option<(Choices, usize)>,
    /// the finding being filed is for the agent: its note says how it is handed over
    pub for_agent: bool,
    pub note: String,
    pending: Option<char>,
    /// the folder the tree's cursor is on (none: it is on the file in hand)
    pub dir: Option<String>,
    /// folders folded shut in the tree
    pub folded: std::collections::HashSet<String>,
    /// the tree shows only the files whose path has these words (case aside), typed after / while `filtering`
    pub filter: String,
    pub filtering: bool,
    /// rows the diff had on screen last, for ⌃D ⌃U
    page: std::cell::Cell<usize>,
    /// where the last drawing put what can be clicked
    pub hits: std::cell::RefCell<Vec<(Rect, Hit)>>,
    /// the screen's column the review starts at, as last drawn
    pub x: std::cell::Cell<u16>,
    /// the review's work, off the keys: jobs to the review's thread, answers back (files fetched beside it)
    jobs: Sender<Job>,
    done: Receiver<Done>,
    done_tx: Sender<Done>,
    /// each file's rows as last fetched, and whether that was since the review last changed
    cache: HashMap<String, (Vec<Row>, bool)>,
    fetching: HashSet<String>,
    /// jobs asked and not answered yet
    pub busy: usize,
    /// a file reached by n or N: its first finding (true) or last, once its rows are here
    land: Option<Land>,
    /// folds opened in the file in hand (by the row each starts at), or all of them
    pub unfolded: HashSet<usize>,
    pub all_open: bool,
    pub shown_path: String,
    /// the other end of a range of lines chosen with v (an item of the diff)
    pub anchor: Option<usize>,
    /// what the words being written become
    pub mode: Mode,
    /// the comment's type and severity, as cycled in the composer (indexes of TYPES, SEVERITIES)
    pub kind: usize,
    pub severity: usize,
    /// findings folded to a chip at the end of their line, so the code reads unbroken
    pub chips: bool,
    /// the old and the new side by side, in place of one stream
    pub split: bool,
    /// the reading path (the review's, else drafted), the stop the walk is at, and its map while open
    pub path: Vec<Stop>,
    /// whether `path` came from the review store (treated as written by an agent) rather than drafted
    pub path_by_agent: bool,
    pub stop: Option<usize>,
    pub map: Option<usize>,
    /// whether the review is tall and wide enough for the full parts panel (>= 88 cols and >= 30 rows)
    parts_room: std::cell::Cell<bool>,
    /// whether the person hid the parts panel with `W` where there is room for it
    pub parts_hidden: bool,
    /// the review a path was drafted for once it opened, so a refresh does not draft again
    drafted: String,
    /// what an agent asked to be shown before the review had answered (mallee show): shown once it has
    pub want: Option<Want>,
    /// a checklist an agent judged the change by (mallee show checklist)
    pub checks: Vec<crate::show::Check>,
    /// the overview the review opens on, and the line of it in hand
    pub home: bool,
    home_at: usize,
    /// the finding opened in place, its whole conversation under its line
    pub opened: Option<String>,
    /// whether the files are drawn at the right (there is room and they are not hidden)
    pub tree_shown: std::cell::Cell<bool>,
    /// whether the review is wide enough for the files beside the diff (>= 88 columns)
    tree_room: std::cell::Cell<bool>,
    /// whether the person hid the side file panel with `t` when there is room for it
    pub tree_hidden: bool,
    /// whether `t` laid the file list over the diff when under 88 columns
    pub tree_over: bool,
    /// the files' width, as dragged; and the column of the rule before them, as last drawn (0: none)
    pub tree_width: Option<u16>,
    pub rule: std::cell::Cell<u16>,
    /// where the review's files are, and the commits it is between (head empty: the working tree)
    checkout: PathBuf,
    head: String,
    base: String,
    /// the images it changes, read (none if they could not be)
    images: HashMap<String, Option<image::RgbaImage>>,
    /// not a review: the repository's files to look through, each read whole, c attaching lines to the draft
    pub browse: bool,
    /// the panel at the right lists the issues (every finding) in place of the files (I switches), and the one in hand there
    pub issues: bool,
    pub issue_at: usize,
    /// the agent beside the review: a new comment is for it unless said otherwise
    pub agent: String,
    /// who the comment being written is for: of targets(), Tab steps
    pub to: usize,
    /// a pull request's review: what is for everyone goes to GitHub with it
    pub on_forge: bool,
}

impl Review {
    fn new(root: PathBuf, slug: &str) -> Self {
        let (jobs, rx) = channel();
        let (done_tx, done) = channel();
        let (r, d) = (root.clone(), done_tx.clone());
        std::thread::spawn(move || work(r, rx, d));
        Review { root, slug: slug.into(), label: String::new(), verdict: String::new(), summary: String::new(), gates: vec![], rules: vec![], description: None, extras_of: String::new(), evidence: HashMap::new(), files: vec![], findings: vec![], file: 0, rows: vec![], at: 0, side: Side::Files, writing: None, held_comment: String::new(), quick: None, held_at: String::new(), aside: vec![], said: None, saying: vec![], picking: None, for_agent: false, note: String::new(), pending: None, dir: None, folded: Default::default(), filter: String::new(), filtering: false, page: std::cell::Cell::new(20), hits: Default::default(), x: Default::default(), jobs, done, done_tx, cache: HashMap::new(), fetching: HashSet::new(), busy: 0, land: None, unfolded: HashSet::new(), all_open: false, shown_path: String::new(), anchor: None, mode: Mode::Comment, kind: 0, severity: 0, chips: true, split: false, path: vec![], stop: None, map: None, drafted: String::new(), want: None, checks: vec![], home: false, home_at: 0, opened: None, tree_shown: std::cell::Cell::new(true), tree_room: std::cell::Cell::new(true), tree_hidden: false, tree_over: false, tree_width: None, rule: Default::default(), checkout: PathBuf::new(), head: String::new(), base: String::new(), images: HashMap::new(), browse: false, issues: false, issue_at: 0, agent: String::new(), to: 0, on_forge: false, named: false, path_by_agent: false, parts_room: std::cell::Cell::new(false), parts_hidden: false }
    }

    fn ask(&mut self, job: Job) {
        if self.jobs.send(job).is_ok() {
            self.busy += 1;
        }
    }

    /// A review kept here, as it stands (one an agent opened).
    pub fn kept(root: PathBuf, slug: &str) -> Self {
        if matches!(slug, CHANGES | UNCOMMITTED) {
            let files = crate::right::changes(&root).map(|(edits, branch)| if slug == UNCOMMITTED { edits } else { branch });
            return Self::changes(root, slug, files);
        }
        let mut r = Review::new(root, slug);
        r.load_target();
        r
    }

    fn load_target(&mut self) {
        if self.slug.starts_with("worktree") {
            self.ask(Job::Refresh(self.slug.clone(), true));
        } else {
            self.load();
        }
    }

    /// The repository's files to look through as nvim does (no review): every file git
    /// has or would take, in the tree; the file in hand read whole.
    pub fn files(root: PathBuf) -> Self {
        let mut r = Review::new(root.clone(), "files");
        r.browse = true;
        r.all_open = true;
        r.label = "files".into();
        (r.files, r.note) = match checkout_files(&root) {
            Ok(files) => (files, String::new()),
            Err(e) => (vec![], e),
        };
        r.checkout = root;
        r.open_file();
        r
    }

    /// One of the right sidebar's Changes groups to read as diffs, from mallee's core and not a
    /// review opened: the checkout's current review stays as it is.
    pub(super) fn changes(root: PathBuf, slug: &str, files: Result<Vec<crate::alone::ChangedFile>, String>) -> Self {
        let mut r = Review::new(root.clone(), slug);
        r.label = slug.into();
        match files {
            Ok(files) => {
                r.files = files.into_iter().map(|f| File {
                    path: f.path.to_string_lossy().into_owned(),
                    status: crate::right::letter(f.kind).into(),
                    added: f.added,
                    removed: f.deleted,
                    ..Default::default()
                }).collect();
                r.files.sort_by_cached_key(|f| filetree::order(&f.path));
            }
            Err(e) => r.note = e,
        }
        r.checkout = root;
        r.open_file();
        r
    }

    /// A picture an agent drew (mallee show graph): it alone, as the files browser shows an image.
    pub fn picture(root: PathBuf, path: &str, title: &str) -> Self {
        let mut r = Review::new(root.clone(), "picture");
        r.browse = true;
        r.all_open = true;
        r.label = title.into();
        r.checkout = root;
        r.files = vec![File { path: path.into(), read: true, ..Default::default() }];
        r.open_file();
        r
    }

    /// The overview's lines, by group: the stops to read next, the findings that need you, and
    /// the change's folders: what each is, what it points at, and where ↵ goes.
    pub fn home_lines(&self) -> Vec<(&'static str, Home, String, String)> {
        let mut out = vec![];
        let from = self.stop.map_or(0, |k| k + 1);
        for (k, st) in self.path.iter().enumerate().skip(from).take(3) {
            out.push(("READ NEXT", Home::Stop(k), format!("{}  {}", k + 1, st.why), st.where_()));
        }
        // a fix claimed waits on a person first; then what is open
        let mut needs: Vec<&Finding> = self.findings.iter().filter(|f| f.state == "addressed").collect();
        needs.extend(self.findings.iter().filter(|f| f.state == "open"));
        for f in needs.into_iter().take(4) {
            let mark = match f.kind.as_str() { _ if f.state == "addressed" => "✓?", "issue" => "!", "question" => "?", "suggestion" => "~", _ => "·" };
            out.push(("NEEDS YOU", Home::Finding(f.id.clone()), format!("{mark} {}", f.first.lines().next().unwrap_or("")), format!("{}:{}", f.file.rsplit('/').next().unwrap_or(""), f.line)));
        }
        let mut dirs: Vec<(String, usize, u64)> = vec![];
        for f in &self.files {
            let top = f.path.split_once('/').map_or(".".to_string(), |(d, _)| d.to_string());
            match dirs.iter_mut().find(|d| d.0 == top) {
                Some(d) => {
                    d.1 += 1;
                    d.2 += f.added;
                }
                None => dirs.push((top, 1, f.added)),
            }
        }
        for (d, n, added) in dirs {
            out.push(("FILES", Home::Folder(d.clone()), d, format!("{n} file{}  +{added}", if n == 1 { "" } else { "s" })));
        }
        for g in &self.gates {
            let judged = g.gate.as_ref().map_or("not judged · Enter".to_string(), |j| if j.note.is_empty() { j.state.clone() } else { format!("{} · {}", j.state, j.note) });
            out.push(("GATES", Home::Gate(g.name.clone()), format!("{}  {}", g.name, g.text), judged));
        }
        for (i, r) in self.rules.iter().enumerate() {
            out.push(("RULES", Home::Rule(i), r.text.clone(), r.scope.join(" ")));
        }
        out
    }

    /// ↵ on a line of the overview: its stop, its finding, or its folder's first file.
    fn home_go(&mut self) {
        let Some((_, to, _, _)) = self.home_lines().into_iter().nth(self.home_at) else { return };
        self.home = false;
        match to {
            Home::Stop(k) => self.go(k),
            Home::Finding(id) => self.note = self.show_finding(&id).err().unwrap_or_default(),
            // judged here, on the overview
            Home::Gate(name) => {
                self.home = true;
                self.write(Mode::Gate(name));
            }
            Home::Rule(i) => {
                self.home = true;
                self.note = self.rules.get(i).map(|r| r.text.clone()).unwrap_or_default();
            }
            Home::Folder(d) => {
                if let Some(f) = self.files.iter().position(|f| f.path.starts_with(&format!("{d}/")) || (d == "." && !f.path.contains('/'))) {
                    self.file = f;
                    self.at = 0;
                    self.open_file();
                    self.side = Side::Diff;
                }
            }
        }
    }

    /// A checklist an agent judged the change by: its items, ↵ on one shows where it says so.
    pub fn checklist(root: PathBuf, checks: Vec<crate::show::Check>, title: &str) -> Self {
        let mut r = Review::new(root.clone(), "checklist");
        r.browse = true;
        r.label = title.into();
        r.checkout = root;
        r.at = checks.iter().position(|c| c.mark != '✓').unwrap_or(0);
        r.checks = checks;
        r
    }

    /// This worktree's review, brought up to date (mallee review open), else what there is to pick from.
    pub fn open(root: PathBuf) -> Self {
        Review::opening(root, mallee_review::Open::Worktree)
    }

    /// What the review opens (a pull request: its checkout beside the repository), as the review shown.
    pub fn opening(root: PathBuf, what: mallee_review::Open) -> Self {
        Self::opening_job(root, Job::Open(what))
    }

    /// The review of this name, read off the screen's thread. Where it is gone it stays empty and its note says so.
    pub fn named(root: PathBuf, slug: &str) -> Self {
        let mut r = Review::new(root, slug);
        r.named = true;
        r.load();
        r
    }

    pub(super) fn current(root: PathBuf) -> Self {
        Self::opening_job(root, Job::Current)
    }

    fn opening_job(root: PathBuf, job: Job) -> Self {
        let mut r = Review::new(root, "");
        r.ask(job);
        r
    }

    /// The review's files and findings asked for again (they come in `poll`).
    pub fn load(&mut self) {
        let slug = self.slug.clone();
        self.ask(Job::State(slug));
    }

    /// Something the review is still to answer (mallee draws more often meanwhile).
    pub fn waiting(&self) -> bool {
        self.busy > 0 || !self.fetching.is_empty()
    }

    /// What the review answered since the last look, taken in; true when anything was.
    pub fn poll(&mut self) -> bool {
        if self.writing.is_some() { return false; }
        let mut any = false;
        while let Ok(d) = self.done.try_recv() {
            any = true;
            match d {
                Done::Unchanged => self.busy = self.busy.saturating_sub(1),
                Done::Pass(slug, note) => {
                    self.note = if slug == self.slug { note } else { format!("{slug} · {note}") };
                }
                Done::State(slug, r) => {
                    self.busy = self.busy.saturating_sub(1);
                    match r {
                        // (a name that is gone can match another review's label: that one isn't shown for it)
                        Ok(v) if slug == self.slug && !slug.is_empty() && v.slug != slug => self.note = format!("The review {slug} is not here any more"),
                        Ok(v) if slug == self.slug => {
                            self.state(&v);
                            self.wanted();
                        }
                        Ok(_) => {}
                        Err(e) => self.note = e,
                    }
                }
                Done::Said(r) => {
                    let words = if self.saying.is_empty() { None } else { self.saying.remove(0) };
                    if r.is_err() && let Some((mode, words)) = words { self.put_aside(mode, &words); }
                    self.note = r.unwrap_or_else(|e| e);
                    // a finding for the agent: how it gets there
                    if std::mem::take(&mut self.for_agent) {
                        self.note = format!("{} · F hands the open ones to {}", self.note, self.targets()[0]);
                    }
                }
                Done::Opened(r) => {
                    self.busy = self.busy.saturating_sub(1);
                    match r {
                        Ok(v) => {
                            if v.slug != self.slug {
                                (self.path, self.path_by_agent, self.stop) = (vec![], false, None);
                                self.picking = None;
                            }
                            // one put aside is the other review's, kept under it
                            if v.slug != self.slug && !self.slug.is_empty() {
                                self.held_comment.clear();
                                self.aside.clear();
                                self.saying.fill(None);
                            }
                            self.slug = v.slug.clone();
                            self.note.clear();
                            self.file = 0;
                            self.at = 0;
                            self.side = Side::Files;
                            // opened to read: its overview first, unless an agent asked to show something in it
                            self.home = self.want.is_none() && self.stop.is_none();
                            self.home_at = 0;
                            self.cache.clear();
                            self.state(&v);
                            self.wanted();
                        }
                        // what the review said stays in sight, not under the picker
                        Err(e) => {
                            self.note = e;
                            continue;
                        }
                    }
                    if self.files.is_empty() {
                        self.pick();
                    }
                }
                Done::Image(slug, path, img) => {
                    if slug == self.slug {
                        self.images.insert(path, img);
                    }
                }
                Done::Extras(slug, rules, description) => {
                    self.busy = self.busy.saturating_sub(1);
                    if slug == self.slug {
                        self.rules = rules;
                        self.description = description;
                    }
                }
                Done::Evidence(id, diff) => {
                    self.busy = self.busy.saturating_sub(1);
                    self.evidence.insert(id, diff);
                }
                Done::Path(slug, path, map) => {
                    self.busy = self.busy.saturating_sub(1);
                    if slug == self.slug {
                        // a stop in a file the change does not touch (one history says moves with it) cannot be gone to
                        let path: Vec<Stop> = path.into_iter().filter(|s| self.files.iter().any(|f| f.path == s.file)).collect();
                        if self.path.is_empty() && !path.is_empty() {
                            self.path = path;
                            self.path_by_agent = false;
                            self.lay_out();
                            self.home_at = 0;
                        }
                        // W asked for the map: open it, even if a draft not asked for came in first
                        if map && self.path.is_empty() {
                            self.note = "no path found through this change".into();
                        } else if map {
                            self.map = Some(self.stop.unwrap_or(0));
                        }
                        self.wanted();
                    }
                }
                Done::Picked(all) => {
                    self.busy = self.busy.saturating_sub(1);
                    if self.picking.is_some() { continue; }
                    let at = all.iter().position(|t| t.slug == self.slug).unwrap_or(0);
                    self.picking = Some((Choices::Reviews(all), at));
                    self.note.clear();
                }
                Done::File(slug, path, r) => {
                    self.fetching.remove(&path);
                    if slug != self.slug {
                        continue;
                    }
                    match r {
                        Ok(rows) => {
                            if self.files.get(self.file).is_some_and(|f| f.path == path) {
                                self.rows = self.with_outdated(&path, rows.clone());
                                self.landing();
                                self.at = self.at.min(self.items().len().saturating_sub(1));
                            }
                            self.cache.insert(path, (rows, true));
                        }
                        Err(e) => self.note = e,
                    }
                }
            }
        }
        any
    }

    /// the review's state of the review taken in, the file in hand kept; what was fetched before is shown until fetched again.
    fn state(&mut self, state: &mallee_review::State) {
        let held = self.files.get(self.file).map(|f| f.path.clone());
        self.label = short_commits(&state.label);
        self.checkout = if state.checkout.is_empty() { self.root.clone() } else { PathBuf::from(&state.checkout) };
        self.head = state.head.clone();
        self.base = state.base.clone();
        self.files = state.files.clone();
        self.on_forge = state.target.kind == "pr";
        self.findings = state.threads.iter().map(Finding::from).collect();
        self.verdict = state.verdict.label.clone();
        self.summary = state.summary.trim().to_string();
        self.gates = state.gates.clone();
        if self.extras_of != self.slug && !self.slug.is_empty() {
            self.split = std::fs::read_to_string(crate::config_file("review-diff")).is_ok_and(|s| s.trim() == "split");
            self.extras_of = self.slug.clone();
            self.ask(Job::Extras(self.slug.clone(), self.on_forge));
        }
        // an opened finding's claimed fix: its diff, fetched once
        let wanted: Vec<String> = self.findings.iter().filter(|f| f.has_evidence && f.state == "addressed" && !self.evidence.contains_key(&f.id)).map(|f| f.id.clone()).collect();
        for id in wanted {
            self.evidence.insert(id.clone(), String::new());
            self.ask(Job::Evidence(self.slug.clone(), id));
        }
        let kept = stops(&state.path);
        if !kept.is_empty() {
            self.path = kept;
            self.path_by_agent = true;
        }
        self.files.sort_by_cached_key(|f| (first_stop(&self.path, &f.path), filetree::order(&f.path)));
        // a change with no path of its own is drafted one, to be read in its order
        if self.path.is_empty() && !self.files.is_empty() && !self.slug.is_empty() && self.drafted != self.slug {
            self.drafted = self.slug.clone();
            self.ask(Job::Propose(self.slug.clone(), false));
        }
        self.file = held.and_then(|p| self.files.iter().position(|f| f.path == p)).unwrap_or(0).min(self.files.len().saturating_sub(1));
        for c in self.cache.values_mut() {
            c.1 = false;
        }
        let dir = self.dir.take();
        self.open_file();
        self.dir = dir;
    }

    /// A file's rows asked on a thread of their own, unless they are here and current or on their way.
    fn fetch(&mut self, path: &str) {
        if self.fetching.contains(path) || self.cache.get(path).is_some_and(|c| c.1) {
            return;
        }
        self.fetching.insert(path.to_string());
        let (root, slug, path, tx) = (self.root.clone(), self.slug.clone(), path.to_string(), self.done_tx.clone());
        // an image: read and drawn, not its bytes as lines (a removed one as it was)
        if crate::readers::is_image(&path) {
            let removed = self.files.iter().any(|f| f.path == path && f.status == "D");
            let (checkout, rev) = (self.checkout.clone(), if removed { self.base.clone() } else { self.head.clone() });
            std::thread::spawn(move || {
                let (img, note) = match read_image(&checkout, &rev, &path) {
                    Some((img, size)) => (Some(img), size),
                    None => (None, "an image mallee could not read".to_string()),
                };
                let _ = tx.send(Done::Image(slug.clone(), path.clone(), img));
                let _ = tx.send(Done::File(slug, path, Ok(vec![Row { kind: "image".into(), new: Some(1), text: note, ..Default::default() }])));
            });
            return;
        }
        if matches!(slug.as_str(), CHANGES | UNCOMMITTED) {
            std::thread::spawn(move || {
                let rows = if slug == CHANGES { crate::alone::checkout_diff(&root, &path) } else { crate::alone::uncommitted_diff(&root, &path) };
                let _ = tx.send(Done::File(slug, path, rows));
            });
            return;
        }
        if self.browse {
            // the file as it is, each line numbered: nothing changed in it
            std::thread::spawn(move || {
                let rows = crate::alone::checkout_file(&root, &path);
                let _ = tx.send(Done::File(slug, path, rows));
            });
            return;
        }
        std::thread::spawn(move || {
            let rows = mallee_review::Reviews::at(&root).on(&slug).file(&path).map_err(|e| e.to_string());
            let _ = tx.send(Done::File(slug, path, rows));
        });
    }

    /// The file in hand shown from what was fetched (at once), fetched again if need be, and the two either side ahead.
    fn open_file(&mut self) {
        self.dir = None;
        let Some(path) = self.files.get(self.file).map(|f| f.path.clone()) else {
            self.rows.clear();
            return;
        };
        self.folded.retain(|d| !path.starts_with(&format!("{d}/")));
        if path != self.shown_path {
            self.unfolded.clear();
            self.anchor = None;
            self.shown_path = path.clone();
        }
        self.rows = self.with_outdated(&path, self.cache.get(&path).map(|c| c.0.clone()).unwrap_or_default());
        self.landing();
        self.fetch(&path);
        for k in [1, -1, 2, -2] {
            if let Some(p) = self.file.checked_add_signed(k).and_then(|i| self.files.get(i)).map(|f| f.path.clone()) {
                self.fetch(&p);
            }
        }
        self.at = self.at.min(self.items().len().saturating_sub(1));
    }

    /// A file's rows with the findings whose line is gone put where it was: the review names none of them on a
    /// row. One settled before that is left out, unless it is the one opened.
    fn with_outdated(&self, path: &str, mut rows: Vec<Row>) -> Vec<Row> {
        for f in self.findings.iter().filter(|f| f.outdated.is_some() && f.file == path) {
            if !matches!(f.state.as_str(), "open" | "addressed") && self.opened.as_ref() != Some(&f.id) { continue; }
            let at = rows.iter().rposition(|r| r.new.is_some_and(|n| n <= f.line)).unwrap_or(0);
            if let Some(row) = rows.get_mut(at) { row.threads.push(f.id.clone()); }
        }
        rows
    }

    /// A file reached by n or N: its first (or last) finding in hand, once there are rows to find it in.
    fn landing(&mut self) {
        if self.rows.is_empty() {
            return;
        }
        let Some(land) = self.land.take() else { return };
        if let Land::Line(line, old) = land {
            let Some(r) = self.rows.iter().position(|x| if old { x.old == Some(line) } else { x.new == Some(line) }) else {
                // rows from before the file changed: the line is landed on when its rows come
                if self.cache.get(&self.shown_path).is_some_and(|c| !c.1) {
                    self.land = Some(land);
                }
                return;
            };
            // a stop inside a fold opens it
            if let Some(&(a, _)) = folds(&self.rows, &self.unfolded, self.all_open).iter().find(|(a, b)| (*a..*b).contains(&r)) {
                self.unfolded.insert(a);
            }
            self.at = self.item_of(r).unwrap_or(0);
            return;
        }
        let items = self.items();
        if land == Land::Opened {
            self.at = items.iter().position(|i| matches!(i, Item::Finding(id) if self.opened.as_ref() == Some(id))).unwrap_or(0);
            return;
        }
        if land == Land::End {
            self.at = items.len().saturating_sub(1);
            return;
        }
        let pairs = self.pairs();
        let is = |i: &Item| self.holds_finding(i, &pairs);
        let found = if land == Land::First { items.iter().position(is) } else { items.iter().rposition(is) };
        self.at = found.unwrap_or(0);
    }

    /// The file in hand, as far as its rows are here: "fetching" while they are not.
    pub fn loading(&self) -> bool {
        self.rows.is_empty() && self.files.get(self.file).is_some_and(|f| self.fetching.contains(&f.path))
    }

    /// The diff side's lines: each row, and under it the findings on it.
    pub fn items(&self) -> Vec<Item> {
        let folds = folds(&self.rows, &self.unfolded, self.all_open);
        let pairs = self.pairs();
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.rows.len() {
            if let Some(&(a, b)) = folds.iter().find(|(a, _)| *a == i) {
                out.push(Item::Fold(a, b));
                i = b;
                continue;
            }
            // side by side, an added line is drawn beside the line it replaced, on that one's line
            if self.rows[i].kind == "add" && facing(&pairs, i).is_some() {
                i += 1;
                continue;
            }
            out.push(Item::Row(i));
            if !self.chips {
                out.extend(self.threads_at(i, &pairs).map(|t| Item::Finding(t.clone())));
            }
            i += 1;
        }
        out
    }

    /// The rows that face each other while side by side; none in one stream.
    fn pairs(&self) -> Vec<Option<usize>> {
        if self.split { pairs(&self.rows) } else { vec![] }
    }

    /// The findings on a line of the diff: its row's, and side by side the row's it faces.
    fn threads_at<'a>(&'a self, r: usize, pairs: &[Option<usize>]) -> impl Iterator<Item = &'a String> {
        self.rows[r].threads.iter().chain(facing(pairs, r).into_iter().flat_map(|b| self.rows[b].threads.iter()))
    }

    /// Which of the diff's lines row `r` is on: its own, or side by side the removed line it faces.
    fn item_of(&self, r: usize) -> Option<usize> {
        let r = facing(&self.pairs(), r).filter(|_| self.rows[r].kind == "add").unwrap_or(r);
        self.items().iter().position(|i| *i == Item::Row(r))
    }

    /// Text pasted into the words being written (on one line, as the composer is); false if none are.
    pub fn paste(&mut self, text: &str) -> bool {
        let Some(w) = self.writing.as_mut() else { return false };
        if let Some(c) = self.quick.take() { *w = c.into(); }
        // as written, lines and all: the composer takes many
        w.push_str(&text.replace("\r\n", "\n").replace('\r', "\n"));
        true
    }

    /// Whether a line of the diff is a finding: its own line, or (folded to chips) a line with one.
    fn holds_finding(&self, i: &Item, pairs: &[Option<usize>]) -> bool {
        match i {
            Item::Finding(_) => true,
            Item::Row(r) => self.chips && self.threads_at(*r, pairs).next().is_some(),
            Item::Fold(..) => false,
        }
    }

    /// The finding in hand: the line it is on, or (folded to chips) the first on the line in hand.
    fn finding_here(&self) -> Option<String> {
        let pairs = self.pairs();
        match self.items().get(self.at)? {
            Item::Finding(id) => Some(id.clone()),
            Item::Row(r) if self.chips => self.threads_at(*r, &pairs).next().cloned(),
            // the line a finding was opened on, as the overview lands there
            Item::Row(r) => self.opened.clone().filter(|o| self.threads_at(*r, &pairs).any(|t| t == o)),
            _ => None,
        }
    }

    /// The walk to a stop: its file, its line in hand (a fold opened for it), the diff given the keys.
    fn go(&mut self, k: usize) {
        let Some(stop) = self.path.get(k).cloned() else { return };
        let Some(f) = self.files.iter().position(|f| f.path == stop.file) else { return self.note = format!("{} is not in this review", stop.file) };
        self.stop = Some(k);
        self.map = None;
        self.file = f;
        self.at = 0;
        self.land = Some(Land::Line(stop.line, stop.old));
        self.open_file();
        self.side = Side::Diff;
    }

    /// The files in the order to read them, by the path, then by folder: the file in hand held, unless
    /// the overview is up (nothing read yet), when the first to read is.
    fn lay_out(&mut self) {
        let held = self.files.get(self.file).map(|f| f.path.clone()).filter(|_| !self.home);
        self.files.sort_by_cached_key(|f| (first_stop(&self.path, &f.path), filetree::order(&f.path)));
        self.file = held.and_then(|p| self.files.iter().position(|f| f.path == p)).unwrap_or(0);
        self.dir = None;
        if self.files.get(self.file).is_some_and(|f| f.path != self.shown_path) {
            self.at = 0;
            self.open_file();
        }
    }

    /// Named reading parts for this review (empty when fewer than 8 files or only one part).
    pub(super) fn parts(&self) -> Vec<mallee::review_parts::Part> {
        if self.browse || self.slug == "picture" || self.files.len() < 8 {
            return vec![];
        }
        let open_by_file: HashMap<&str, u64> = self
            .findings
            .iter()
            .filter(|f| f.state == "open")
            .fold(HashMap::new(), |mut m, f| {
                *m.entry(f.file.as_str()).or_default() += 1;
                m
            });
        let files: Vec<mallee::review_parts::File> = self
            .files
            .iter()
            .map(|f| mallee::review_parts::File {
                path: f.path.clone(),
                status: f.status.clone(),
                added: f.added,
                removed: f.removed,
                read: f.read,
                open_findings: open_by_file.get(f.path.as_str()).copied().unwrap_or(0),
            })
            .collect();
        let stops: Vec<mallee::review_parts::Stop> = self
            .path
            .iter()
            .map(|s| mallee::review_parts::Stop { file: s.file.clone(), part: s.part.clone(), why: s.why.clone() })
            .collect();
        let desc = self.description.as_ref().map(|d| format!("{}\n{}", d.title, d.body)).unwrap_or_default();
        let parts = mallee::review_parts::parts(&files, &stops, self.path_by_agent, &format!("{}\n{desc}", self.summary));
        if parts.len() <= 1 { vec![] } else { parts }
    }

    fn go_file(&mut self, idx: usize) {
        let Some(path) = self.files.get(idx).map(|f| f.path.clone()) else { return };
        self.file = idx;
        self.dir = None;
        self.at = 0;
        self.tree_over = false;
        self.side = Side::Diff;
        if let Some(si) = self.path.iter().position(|s| s.file == path) {
            self.stop = Some(si);
            let st = &self.path[si];
            self.land = Some(Land::Line(st.line, st.old));
        } else {
            self.stop = None;
        }
        self.open_file();
    }

    /// Goes to the first unread file in part `pi`, or its first file when all are read.
    fn go_part(&mut self, pi: usize) {
        let parts = self.parts();
        let Some(part) = parts.get(pi) else { return };
        let target = part
            .files
            .iter()
            .copied()
            .find(|&i| self.files.get(i).is_some_and(|f| !f.read))
            .or_else(|| part.files.first().copied());
        if let Some(i) = target {
            self.map = None;
            self.go_file(i);
        }
    }

    /// What `]p` (or `[p` when `!forward`) moves to next in the reading order.
    fn next_read(&self, parts: &[mallee::review_parts::Part], forward: bool) -> Option<NextRead> {
        if let (Some(k), Some(cur)) = (self.stop, self.files.get(self.file))
            && self.path.get(k).is_some_and(|s| s.file == cur.path)
        {
            let next_stop = if forward {
                (k + 1..self.path.len()).find(|&j| self.path[j].file == cur.path)
            } else {
                (0..k).rev().find(|&j| self.path[j].file == cur.path)
            };
            if let Some(j) = next_stop {
                return Some(NextRead::Stop(j));
            }
        }
        let order: Vec<usize> = parts.iter().flat_map(|p| p.files.iter().copied()).collect();
        let pos = order.iter().position(|&i| i == self.file);
        if forward {
            order.get(pos.map_or(0, |p| p + 1)).copied().map(NextRead::File)
        } else if let Some(p) = pos && p > 0 {
            Some(NextRead::File(order[p - 1]))
        } else {
            None
        }
    }

    /// `]p` / `[p`: steps through stops inside the file in hand first, then the next/previous file
    /// of the reading order across part boundaries.
    fn step_reading(&mut self, forward: bool) {
        let parts = self.parts();
        if parts.is_empty() {
            if forward {
                match self.stop {
                    _ if self.path.is_empty() => self.walk(),
                    Some(k) if k + 1 < self.path.len() => self.go(k + 1),
                    Some(_) => self.note = "the walk's last stop".into(),
                    None => self.go(0),
                }
            } else {
                match self.stop {
                    Some(k) if k > 0 => self.go(k - 1),
                    _ => self.note = "the walk's first stop".into(),
                }
            }
            return;
        }
        match self.next_read(&parts, forward) {
            Some(NextRead::Stop(j)) => self.go(j),
            Some(NextRead::File(idx)) => {
                self.go_file(idx);
                if !forward
                    && let Some(path) = self.files.get(idx).map(|f| f.path.clone())
                    && let Some(last_s) = self.path.iter().rposition(|s| s.file == path)
                {
                    self.go(last_s);
                }
            }
            None => {
                self.note = if forward { "the last file in reading order" } else { "the first file in reading order" }.into();
            }
        }
    }

    /// The walk's map: the review's path when it has one, else one drafted from the change (asked).
    fn walk(&mut self) {
        let parts = self.parts();
        if !parts.is_empty() {
            if self.parts_room.get() {
                self.parts_hidden = !self.parts_hidden;
                self.map = None;
            } else if self.map.is_some() {
                self.map = None;
            } else {
                let pi = parts.iter().position(|p| p.files.contains(&self.file)).unwrap_or(0);
                self.map = Some(pi);
            }
            return;
        }
        if self.path.is_empty() {
            self.note = "drafting a path through the change…".into();
            let slug = self.slug.clone();
            return self.ask(Job::Propose(slug, true));
        }
        self.map = Some(self.stop.unwrap_or(0));
    }

    /// The file in hand marked read, and on to the next file not read yet.
    fn read_next(&mut self) {
        let Some(f) = self.files.get(self.file).map(|f| f.path.clone()) else { return };
        self.act(vec!["read".into(), f]);
        if let Some(i) = (self.file + 1..self.files.len()).chain(0..self.file).find(|i| !self.files[*i].read) {
            self.file = i;
            self.at = 0;
            self.open_file();
        } else {
            self.note = "every file is read".into();
        }
    }

    /// Opens the fold in hand; true if there was one.
    fn unfold(&mut self) -> bool {
        let Some(Item::Fold(a, _)) = self.items().get(self.at).cloned() else { return false };
        self.unfolded.insert(a);
        true
    }

    /// Folds again the unchanged run the line in hand is in.
    fn refold(&mut self) {
        let Some(Item::Row(i)) = self.items().get(self.at).cloned() else { return };
        if let Some(&(a, _)) = folds(&self.rows, &HashSet::new(), false).iter().find(|(a, b)| (*a..*b).contains(&i)) {
            self.unfolded.remove(&a);
            self.at = self.items().iter().position(|it| *it == Item::Fold(a, folds(&self.rows, &self.unfolded, false).iter().find(|f| f.0 == a).map_or(a, |f| f.1))).unwrap_or(self.at);
        }
    }

    /// The rows chosen: from the v anchor to the line in hand, or the line in hand.
    fn chosen(&self) -> Vec<usize> {
        let items = self.items();
        let pairs = self.pairs();
        let (a, b) = match self.anchor {
            Some(x) => (x.min(self.at), x.max(self.at)),
            None => (self.at, self.at),
        };
        let mut rows = Vec::new();
        for it in items.iter().take(b + 1).skip(a) {
            match it {
                // side by side, a line removed and the one it faces
                Item::Row(i) => rows.extend(std::iter::once(*i).chain(facing(&pairs, *i))),
                Item::Fold(x, y) => rows.extend(*x..*y),
                Item::Finding(_) => {}
            }
        }
        rows
    }

    /// The passage chosen, as the agent is shown it: where, and its lines.
    fn passage(&self) -> Option<String> {
        let f = self.files.get(self.file)?;
        let rows = self.chosen();
        let (lo, hi) = self.passage_lines()?;
        let at = if lo == hi { format!("{}:{lo}", f.path) } else { format!("{}:{lo}-{hi}", f.path) };
        let code: Vec<String> = rows.iter().take(40).map(|i| {
            let r = &self.rows[*i];
            format!("{}{}", match r.kind.as_str() { "add" => "+", "del" => "-", _ => " " }, r.text)
        }).collect();
        Some(format!("In {at} (of the change under review):\n```\n{}\n```", code.join("\n")))
    }

    /// The lines in hand (or chosen with v) of a file browsed, for the draft: where they are, then their
    /// code fenced in its language, whole.
    fn attached(&self) -> Option<String> {
        let f = self.files.get(self.file)?;
        let rows = self.chosen();
        let (lo, hi) = self.passage_lines()?;
        let at = if lo == hi { format!("{}:{lo}", f.path) } else { format!("{}:{lo}-{hi}", f.path) };
        let code: Vec<&str> = rows.iter().map(|i| self.rows[*i].text.as_str()).collect();
        Some(format!("{at}\n```{}\n{}\n```", lang_of(&f.path), code.join("\n")))
    }

    /// What is written here and not said: a comment as where it is and its words, replies each with what they are for.
    pub fn unsent(&self) -> crate::compose::Composer {
        let written = self.writing.iter().map(|w| (&self.mode, w)).filter(|(_, w)| !w.trim().is_empty());
        let (mut comments, mut replies) = (Vec::new(), self.aside.clone());
        for (mode, words) in written {
            if *mode == Mode::Comment { comments.push(words.clone()); } else { replies.push((mode.clone(), words.clone())); }
        }
        let of_lines = |mode: &Mode| matches!(mode, Mode::Comment | Mode::Ask);
        let at = if self.writing.as_ref().is_some_and(|w| !w.trim().is_empty()) && of_lines(&self.mode) { self.place() } else { self.held_at.clone() };
        if !self.held_comment.is_empty() { comments.push(self.held_comment.clone()); }
        if !comments.is_empty() || replies.iter().any(|(m, _)| of_lines(m)) { comments.insert(0, at); }
        let mut kept = crate::compose::Composer { images: comments, ..Default::default() };
        if !replies.is_empty() { kept.text = serde_json::to_string(&replies).unwrap_or_default(); }
        kept
    }

    fn place(&self) -> String {
        self.files.get(self.file).zip(self.passage_lines()).map_or(String::new(), |(f, (line, _))| format!("{}:{line}", f.path))
    }

    /// Begins to write, with what was put aside for the same: a comment's on any line, a reply's on its finding alone.
    fn write(&mut self, mode: Mode) {
        // its finding is gone: its words are a comment's now
        if mode == Mode::Comment {
            let (gone, aside) = std::mem::take(&mut self.aside).into_iter().partition(|(m, _)| self.gone(m));
            self.aside = aside;
            for (_, words) in gone { self.put_aside(Mode::Comment, &words); }
        }
        self.quick = None;
        self.writing = Some(match &mode {
            Mode::Comment => std::mem::take(&mut self.held_comment),
            _ => self.aside.iter().position(|(m, _)| *m == mode).map_or(String::new(), |i| self.aside.remove(i).1),
        });
        self.mode = mode;
    }

    /// Words not said, kept with any put aside for the same.
    pub fn put_aside(&mut self, mode: Mode, words: &str) {
        let words = words.trim();
        if words.is_empty() { return; }
        if matches!(mode, Mode::Comment | Mode::Ask) { self.held_at = self.place(); }
        let to = if mode == Mode::Comment { &mut self.held_comment } else {
            let i = self.aside.iter().position(|(m, _)| *m == mode).unwrap_or_else(|| { self.aside.push((mode, String::new())); self.aside.len() - 1 });
            &mut self.aside[i].1
        };
        if !to.is_empty() { to.push_str("\n\n"); }
        to.push_str(words);
    }

    /// Whether what a reply is for can't be replied to any more.
    fn gone(&self, mode: &Mode) -> bool {
        !self.files.is_empty() && match mode {
            Mode::Comment | Mode::Ask => false,
            Mode::Reply(id) | Mode::WontFix(id) => self.finding(id).is_none_or(|f| f.state == "detached"),
            Mode::SendBack(id) => self.finding(id).is_none_or(|f| f.state != "addressed"),
            Mode::Gate(name) => !self.gates.iter().any(|g| g.name == *name),
        }
    }

    /// What the foot says: what was done, else what is put aside.
    fn foot(&self) -> String {
        if !self.note.is_empty() || self.writing.is_some() { return self.note.clone(); }
        let (gone, replies): (Vec<_>, Vec<_>) = self.aside.iter().map(|(m, _)| m).partition(|m| self.gone(m));
        let comment = !self.held_comment.is_empty() || !gone.is_empty();
        let on = |at: &str| if at.is_empty() { String::new() } else { format!(" on {at}") };
        let reply = |id: &str, key: char| format!("Unsent reply{} · press {key} on the finding to go on", on(&self.finding(id).map_or(String::new(), |f| format!("{}:{}", f.file, f.line))));
        let first = match replies.first() {
            _ if comment => format!("Unsent comment{} · select the line and press c to go on", on(&self.held_at)),
            Some(Mode::Reply(id)) => reply(id, 'p'),
            Some(Mode::WontFix(id)) => reply(id, 'w'),
            Some(Mode::SendBack(id)) => reply(id, 'o'),
            Some(Mode::Ask) => format!("Unsent change to ask for{} · select the line and press e to go on", on(&self.held_at)),
            Some(Mode::Gate(name)) => format!("Unsent judgement of {name} · press Enter on it to go on"),
            _ => return String::new(),
        };
        match replies.len() + usize::from(comment) - 1 { 0 => first, more => format!("{first} · {more} more") }
    }

    /// The files these words were taken from as they became one, a name a line before the replies.
    pub fn made_of(kept: &crate::compose::Composer) -> impl Iterator<Item = &str> {
        kept.text.lines().filter(|l| !l.starts_with('['))
    }

    /// Words kept from before, offered.
    pub fn offer(&mut self, kept: &crate::compose::Composer) {
        if let Some((place, words)) = kept.images.split_first() {
            for words in words { self.put_aside(Mode::Comment, words); }
            self.held_at = place.clone();
        }
        let replies: Vec<(Mode, String)> = serde_json::from_str(kept.text.lines().last().unwrap_or_default()).unwrap_or_default();
        for (mode, words) in replies { self.put_aside(mode, &words); }
    }

    /// The lines in hand (or chosen with v), first and last, as numbered in the file.
    /// (in the new file's numbers when any line chosen is in it, as a comment on them is said of it)
    fn passage_lines(&self) -> Option<(u64, u64)> {
        let rows = self.chosen();
        let new: Vec<u64> = rows.iter().filter_map(|i| self.rows[*i].new).collect();
        let nums = if new.is_empty() { rows.iter().filter_map(|i| self.rows[*i].old).collect() } else { new };
        Some((*nums.iter().min()?, *nums.iter().max()?))
    }

    /// Every finding as the issues panel lists them: the open ones first, then by file as the tree has
    /// them, and line.
    pub fn issue_list(&self) -> Vec<&Finding> {
        let mut all: Vec<&Finding> = self.findings.iter().collect();
        let file_at = |p: &str| self.files.iter().position(|f| f.path == p).unwrap_or(usize::MAX);
        all.sort_by_key(|f| (f.tray_at(), file_at(&f.file), f.line));
        all
    }

    /// To a file and a line of it (a link in the thread), when it is one of these files.
    pub fn go_to(&mut self, path: &str, line: usize) -> bool {
        let Some(i) = self.files.iter().position(|f| f.path == path) else { return false };
        self.file = i;
        self.at = 0;
        self.land = Some(Land::Line(line as u64, false));
        self.open_file();
        self.side = Side::Diff;
        true
    }

    /// To the issue in hand in the panel: its file, its line, it opened under it; the keys to the stream.
    fn to_issue(&mut self) {
        if let Err(e) = self.show_finding(&(self.issue_at + 1).to_string()) { self.note = e; }
    }

    /// A finding shown as an agent asks (t3, or 1 for the first open one): its file at its line, it opened.
    pub fn show_finding(&mut self, which: &str) -> Result<(), String> {
        self.home = false;
        if self.files.is_empty() && self.busy > 0 {
            self.want = Some(Want::Finding(which.to_string()));
            return Ok(());
        }
        let id = match which.parse::<usize>() {
            Ok(n) => self.issue_list().get(n.saturating_sub(1)).map(|f| f.id.clone()),
            Err(_) => Some(which.to_string()),
        };
        let Some(f) = id.and_then(|id| self.finding(&id)) else { return Err(format!("no finding {which} in this review")) };
        let (id, file, land) = (f.id.clone(), f.file.clone(), if f.outdated.is_some() { Land::Opened } else { Land::Line(f.line, false) });
        let Some(i) = self.files.iter().position(|f| f.path == file) else { return Err(format!("{file} is not in this review")) };
        self.file = i;
        self.at = 0;
        self.chips = false;
        self.land = Some(land);
        self.opened = Some(id);
        self.open_file();
        self.side = Side::Diff;
        Ok(())
    }

    /// What an agent asked to be shown before the review had answered, now that it has.
    fn wanted(&mut self) {
        match self.want.take() {
            Some(Want::File(path)) => self.tab_file(path),
            Some(Want::Finding(id)) => self.note = self.show_finding(&id).err().unwrap_or_default(),
            Some(Want::Stop(k)) => self.note = self.show_stop(k).err().unwrap_or_default(),
            Some(Want::Path) => self.show_path(),
            None => {}
        }
    }

    /// A stop of the reading path, from 0, shown as an agent asks.
    pub fn show_stop(&mut self, k: usize) -> Result<(), String> {
        self.home = false;
        if self.path.is_empty() && self.busy > 0 {
            self.want = Some(Want::Stop(k));
            return Ok(());
        }
        if self.path.is_empty() {
            return Err("this review has no reading path yet: mallee review path set writes one".into());
        }
        if k >= self.path.len() {
            return Err(format!("the path has {} stops", self.path.len()));
        }
        self.go(k);
        Ok(())
    }

    /// The reading path's stops, as a list, shown as an agent asks.
    pub fn show_path(&mut self) {
        self.home = false;
        if self.path.is_empty() && self.busy > 0 {
            return self.want = Some(Want::Path);
        }
        self.walk();
    }

    fn finding(&self, id: &str) -> Option<&Finding> {
        self.findings.iter().find(|f| f.id == id)
    }

    /// A working tree's review looked at again (its agent is changing it), unless the review is busy with it already.
    pub fn refresh(&mut self) {
        if self.slug.starts_with("worktree") && !self.waiting() && self.writing.is_none() {
            let slug = self.slug.clone();
            self.ask(Job::Refresh(slug, false));
        }
    }

    /// What there is to review, asked: the picker opens when it answers.
    fn pick(&mut self) {
        self.note = "finding what there is to review…".into();
        self.ask(Job::Pick);
    }

    pub fn pick_reviewer(&mut self, agents: &[crate::agents::AgentInfo]) {
        let names: Vec<_> = agents.iter().filter(|a| a.installed).map(|a| a.name.clone()).collect();
        if names.is_empty() {
            self.note = "no agents installed".into();
        } else {
            self.picking = Some((Choices::Agents(names), 0));
        }
    }

    fn choose(&mut self, k: usize) {
        let Some((choices, _)) = self.picking.take() else { return };
        match choices {
            Choices::Reviews(all) => {
                if let Some(t) = all.into_iter().nth(k) { self.take(t); }
            }
            Choices::Agents(all) => {
                let Some(agent) = all.into_iter().nth(k) else { return };
                self.note = format!("starting {agent} for a first pass…");
                // Starting a sub can wait for its prompt. Keep the review's own worker free.
                let (root, slug, tx) = (self.root.clone(), self.slug.clone(), self.done_tx.clone());
                std::thread::spawn(move || {
                    let result = mallee::executable().and_then(|exe| Command::new(exe).current_dir(root)
                        .args(["review", "-t", &slug, "pass", &agent]).output());
                    let note = match result {
                        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or_default().into(),
                        Ok(out) if out.stderr.is_empty() => format!("could not start {agent} ({})", out.status),
                        Ok(out) => String::from_utf8_lossy(&out.stderr).trim().into(),
                        Err(e) => format!("could not start {agent}: {e}"),
                    };
                    let _ = tx.send(Done::Pass(slug, note));
                });
            }
        }
    }

    fn take(&mut self, t: Target) {
        self.file = 0;
        self.at = 0;
        self.side = Side::Files;
        if t.slug.is_empty() {
            // not reviewed yet: the review opens it (a pull request's checkout beside the repository), and it is the review's current review
            self.note = format!("opening {}…", t.label);
            return self.ask(Job::Open(t.open.unwrap_or(mallee_review::Open::Worktree)));
        }
        if t.slug != self.slug {
            // another review's path is not this one's
            (self.path, self.stop) = (vec![], None);
        }
        self.slug = t.slug;
        self.cache.clear();
        self.files.clear();
        self.rows.clear();
        self.load_target();
    }

    /// A verb of the review's, said off the keys; the review follows when it is done.
    fn act(&mut self, args: Vec<String>) {
        let slug = self.slug.clone();
        self.saying.push(self.said.take());
        self.ask(Job::Say(slug, args));
    }

    /// Who a new comment can be for, as --for takes it: the agent beside, you alone, everyone (GitHub).
    pub fn targets(&self) -> [&str; 3] {
        [if self.agent.is_empty() { "claude" } else { &self.agent }, "me", "everyone"]
    }

    /// The type a new comment is filed as: the one chosen, else a suggestion when it is for the agent (the review gives an
    /// agent only issues and suggestions to fix; a note it would never be handed), else the review's own (a note, or what
    /// its words start with: "issue: …").
    fn kind_said(&self) -> usize {
        match self.kind {
            0 if self.to.is_multiple_of(3) => 2,
            k => k,
        }
    }

    /// A finding on the line in hand (the new side; a removed line's on the old), or a reply to the finding in hand.
    fn say(&mut self, words: &str) {
        let to = self.targets()[self.to % 3].to_string();
        let items = self.items();
        let Some(f) = self.files.get(self.file).map(|f| f.path.clone()) else { return };
        let chosen = self.chosen();
        // A saved file can change under the composer while diff refreshes are paused.
        if self.slug.starts_with("worktree") && chosen.iter().any(|&i| self.rows[i].new.is_some()) {
            let current = std::fs::read_to_string(self.checkout.join(&f)).is_ok_and(|body| {
                let lines: Vec<_> = body.lines().collect();
                chosen.iter().map(|&i| &self.rows[i]).all(|r| r.new.is_none_or(|n| {
                    n.checked_sub(1).and_then(|i| lines.get(i as usize)).copied() == Some(r.text.trim_end_matches('\r'))
                }))
            });
            if !current {
                self.anchor = None;
                self.note = "File changed · select the line and press c to resume your comment".into();
                return self.load_target();
            }
        }
        let w = words.to_string();
        let marks = |mut a: Vec<String>, k: usize, sv: usize| {
            a.extend(["--for".into(), to.clone()]);
            if k > 0 {
                a.extend(["--type".into(), TYPES[k].into()]);
            }
            if sv > 0 {
                a.extend(["--severity".into(), SEVERITIES[sv].into()]);
            }
            a
        };
        let k = self.kind_said();
        self.kind = 0;
        self.for_agent = self.to.is_multiple_of(3);
        let sv = std::mem::take(&mut self.severity);
        // a range chosen with v: from its first line to its last, on the new side (the old, if it is all removed)
        if self.anchor.take().is_some() {
            let rows: Vec<&Row> = chosen.iter().map(|i| &self.rows[*i]).collect();
            let new: Vec<u64> = rows.iter().filter_map(|r| r.new).collect();
            let old: Vec<u64> = rows.iter().filter_map(|r| r.old).collect();
            let (side, nums) = if new.is_empty() { ("old", old) } else { ("new", new) };
            let (Some(lo), Some(hi)) = (nums.iter().min(), nums.iter().max()) else { return self.note = "no lines there to say it of".into() };
            let mut args = vec!["add".into(), "-f".into(), f, "-l".into(), lo.to_string(), "-e".into(), hi.to_string()];
            if side == "old" {
                args.extend(["--side".into(), "old".into()]);
            }
            args.push(w);
            return self.act(marks(args, k, sv));
        }
        let args: Vec<String> = match items.get(self.at) {
            Some(Item::Fold(..)) => return self.note = "open the fold first (zo)".into(),
            Some(Item::Finding(id)) => vec!["reply".into(), id.clone(), "-m".into(), w],
            Some(Item::Row(i)) => {
                // side by side, a line removed beside one added is said of the new line
                let r = &self.rows[facing(&self.pairs(), *i).unwrap_or(*i)];
                match (r.kind.as_str(), r.new, r.old) {
                    ("del", _, Some(old)) => marks(vec!["add".into(), "-f".into(), f, "-l".into(), old.to_string(), "--side".into(), "old".into(), w], k, sv),
                    (_, Some(new), _) => marks(vec!["add".into(), "-f".into(), f, "-l".into(), new.to_string(), w], k, sv),
                    _ => return self.note = "no line here to say it of".into(),
                }
            }
            None => return self.note = "nothing in hand".into(),
        };
        self.act(args);
    }

    fn verb(&mut self, verb: &str) {
        let Some(id) = self.finding_here() else { return self.note = format!("{verb}: on a finding (]t goes to the next)") };
        self.act(vec![verb.into(), id]);
    }

    fn step_file(&mut self, by: isize) {
        if self.files.is_empty() {
            return;
        }
        self.file = (self.file as isize + by).clamp(0, self.files.len() as isize - 1) as usize;
        self.dir = None;
        self.at = 0;
        self.open_file();
    }

    /// The next finding after the line in hand (or before it), in this file, else the next file that has one.
    fn next_finding(&mut self, down: bool) {
        let items = self.items();
        let pairs = self.pairs();
        let is = |i: &usize| self.holds_finding(&items[*i], &pairs);
        let hit = if down { (self.at + 1..items.len()).find(is) } else { (0..self.at).rev().find(is) };
        if let Some(i) = hit {
            self.at = i;
            self.side = Side::Diff;
            return;
        }
        let order: Vec<usize> = if down { (self.file + 1..self.files.len()).collect() } else { (0..self.file).rev().collect() };
        if let Some(f) = order.into_iter().find(|f| self.files[*f].threads > 0) {
            self.file = f;
            self.at = 0;
            self.land = Some(if down { Land::First } else { Land::Last });
            self.open_file();
            self.side = Side::Diff;
        } else {
            self.note = "no more findings".into();
        }
    }

    pub fn key(&mut self, mut key: KeyEvent) -> Out {
        // a terminal that reports keys as kitty does may say shift and i, not I: the letter as typed
        if key.modifiers.contains(KeyModifiers::SHIFT) && let KeyCode::Char(c) = key.code && c.is_ascii_lowercase() {
            key.code = KeyCode::Char(c.to_ascii_uppercase());
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // the overview: ↑↓ a line, ↵ goes to it, esc leaves; H from anywhere in the review comes back to it
        // [s ]s: what an agent showed before, or after, the one in hand, wherever the review is
        if self.writing.is_none() && !self.filtering && self.picking.is_none() {
            match (self.pending, key.code) {
                (None, KeyCode::Char('R')) if !ctrl && !self.browse && self.map.is_none() && !self.files.is_empty() => return Out::Pass,
                (Some(c @ ('[' | ']')), KeyCode::Char('s')) => {
                    self.pending = None;
                    return Out::Shown(if c == ']' { 1 } else { -1 });
                }
                (None, KeyCode::Char(c @ ('[' | ']'))) => {
                    self.pending = Some(c);
                    return Out::Stay;
                }
                // the overview, a checklist and a picture have no other [ ] chord
                (Some('[' | ']'), _) if self.home || self.slug == "checklist" || self.slug == "picture" => self.pending = None,
                _ => {}
            }
        }
        if self.home && !self.browse && self.picking.is_none() && self.writing.is_none() {
            let n = self.home_lines().len();
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => self.home_at = self.home_at.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => self.home_at = (self.home_at + 1).min(n.saturating_sub(1)),
                KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => self.home_go(),
                KeyCode::Esc | KeyCode::Char('q') => return Out::Leave,
                // another review, as in the files
                KeyCode::Char('O') => self.pick(),
                // a pull request's review threads read in from GitHub
                KeyCode::Char('P') if self.on_forge => {
                    self.note = "reading the pull request's threads…".into();
                    self.act(vec!["pull".into()]);
                }
                KeyCode::Tab => {
                    self.home = false;
                    self.side = Side::Files;
                }
                KeyCode::Char('t') if !ctrl && self.slug != "picture" => {
                    self.home = false;
                    self.tree_hidden = false;
                    self.issues = false;
                    self.side = Side::Files;
                    self.tree_over = !self.tree_room.get();
                }
                _ => {}
            }
            return Out::Stay;
        }
        if key.code == KeyCode::Char('H') && !self.browse && self.writing.is_none() && !self.filtering && self.slug != "picture" {
            // back on the overview at its top: the next stop to read
            self.home = true;
            self.home_at = 0;
            return Out::Stay;
        }
        // a checklist: ↑↓ an item, ↵ where it says so
        if self.slug == "checklist" {
            let n = self.checks.len();
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => self.at = self.at.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => self.at = (self.at + 1).min(n.saturating_sub(1)),
                KeyCode::Enter => match self.checks.get(self.at).map(|c| c.at.clone()).filter(|a| !a.is_empty()) {
                    Some(at) => return Out::Show(at),
                    None => self.note = "this one points at nothing".into(),
                },
                KeyCode::Esc | KeyCode::Char('q') => return Out::Leave,
                _ => {}
            }
            return Out::Stay;
        }
        // words being written: arrows pick, enter opens the chosen file, esc lets them go
        if self.filtering {
            match key.code {
                KeyCode::Esc => {
                    self.filtering = false;
                    self.filter.clear();
                }
                KeyCode::Up => {
                    self.tree_move(-1);
                    return Out::Stay;
                }
                KeyCode::Down => {
                    self.tree_move(1);
                    return Out::Stay;
                }
                KeyCode::Enter => {
                    self.filtering = false;
                    let shown = self.tree().rows;
                    match self.dir.clone() {
                        Some(d) => {
                            if !self.folded.remove(&d) { self.folded.insert(d); }
                        }
                        None if !shown.is_empty() => {
                            self.tree_over = false;
                            self.side = Side::Diff;
                        }
                        None => {}
                    }
                    return Out::Stay;
                }
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => self.filter.push(c),
                _ => {}
            }
            // the cursor kept on what is still shown: else the first file that is
            let shown = self.tree().rows;
            let kept = match &self.dir {
                Some(d) => shown.iter().any(|e| e.file.is_none() && &e.path == d),
                None => shown.iter().any(|e| e.file == Some(self.file)),
            };
            if !kept && let Some(i) = shown.iter().find_map(|e| e.file) {
                self.file = i;
                self.dir = None;
                self.at = 0;
                self.open_file();
            }
            return Out::Stay;
        }
        if let Some(w) = self.writing.as_mut() {
            let quick = self.quick.take();
            match key.code {
                // ⌃C as Esc: never lost
                _ if key.code == KeyCode::Esc || ctrl && key.code == KeyCode::Char('c') => {
                    let words = self.writing.take().unwrap_or_default();
                    let mode = std::mem::replace(&mut self.mode, Mode::Comment);
                    self.put_aside(mode, &words);
                }
                // in the composer: ⌃T the type, ⌃G the severity, ⌃S (or enter) sends
                KeyCode::Char('t') if ctrl && self.mode == Mode::Comment => self.kind = (self.kind + 1) % TYPES.len(),
                KeyCode::Char('g') if ctrl && self.mode == Mode::Comment => self.severity = (self.severity + 1) % SEVERITIES.len(),
                // tab: who it is for (the agent, you alone, everyone on GitHub)
                KeyCode::Tab if self.mode == Mode::Comment => self.to = (self.to + 1) % 3,
                // 1 to 5 on an empty comment: its quick words, unless text follows at once: then it was the first of yours
                KeyCode::Char(c @ '1'..='5') if w.is_empty() && self.mode == Mode::Comment && (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                    *w = QUICK[c as usize - '1' as usize].to_string();
                    self.quick = Some(c);
                }
                // shift or alt with enter: a new line in the words
                KeyCode::Enter if key.modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT) => w.push('\n'),
                // ⌃E: a finding becomes a change asked of the agent, and back
                KeyCode::Char('e') if ctrl && matches!(self.mode, Mode::Comment | Mode::Ask) => {
                    self.mode = if self.mode == Mode::Ask { Mode::Comment } else { Mode::Ask };
                }
                // enter or ⌃S sends
                KeyCode::Enter | KeyCode::Char('s') if key.code == KeyCode::Enter || ctrl => {
                    let words = self.writing.take().unwrap_or_default();
                    let words = words.trim();
                    self.said = Some((self.mode.clone(), words.to_string()));
                    match std::mem::replace(&mut self.mode, Mode::Comment) {
                        Mode::WontFix(id) if !words.is_empty() => self.act(vec!["wontfix".into(), id, "-m".into(), words.to_string()]),
                        // a finding is not let go without why: the composer stays
                        Mode::WontFix(id) => {
                            self.mode = Mode::WontFix(id);
                            self.writing = Some(String::new());
                            self.note = "say why it will not be fixed".into();
                        }
                        Mode::Reply(id) if !words.is_empty() => self.act(vec!["reply".into(), id, "-m".into(), words.to_string()]),
                        Mode::SendBack(id) if !words.is_empty() => self.act(vec!["reopen".into(), id, "-m".into(), words.to_string()]),
                        Mode::SendBack(id) => {
                            self.mode = Mode::SendBack(id);
                            self.writing = Some(String::new());
                            self.note = "say why the fix does not hold".into();
                        }
                        // pass, warn or fail, then why
                        Mode::Gate(name) => match words.split_once(char::is_whitespace).map_or((words, ""), |(a, b)| (a, b.trim())) {
                            (state @ ("pass" | "warn" | "fail"), why) => {
                                let mut args = vec!["gate".into(), name, state.into()];
                                if !why.is_empty() {
                                    args.extend(["-m".into(), why.to_string()]);
                                }
                                self.act(args);
                            }
                            _ => {
                                self.mode = Mode::Gate(name);
                                self.writing = Some(words.to_string());
                                self.note = "pass, warn or fail first, then why".into();
                            }
                        },
                        Mode::Ask if !words.is_empty() => {
                            if let Some(at) = self.passage() {
                                (self.said, self.anchor) = (None, None);
                                return Out::Ask(words.to_string(), at);
                            }
                        }
                        Mode::Comment if !words.is_empty() => self.say(words),
                        _ => {}
                    }
                    // they did not go
                    if let Some((mode, words)) = self.said.take() && self.writing.is_none() { self.put_aside(mode, &words); }
                }
                KeyCode::Backspace => {
                    w.pop();
                }
                // as in the message box
                KeyCode::Char('u') if ctrl => w.clear(),
                KeyCode::Char('w') if ctrl => w.truncate(w.trim_end().char_indices().rfind(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8())),
                KeyCode::Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                    if let Some(first) = quick { *w = first.into(); }
                    w.push(c);
                }
                _ => {}
            }
            return Out::Stay;
        }
        if let Some((all, at)) = self.picking.as_mut() {
            match key.code {
                KeyCode::Char('j') | KeyCode::Down => *at = (*at + 1).min(all.len().saturating_sub(1)),
                KeyCode::Char('k') | KeyCode::Up => *at = at.saturating_sub(1),
                KeyCode::Enter | KeyCode::Char('l') => {
                    let k = *at;
                    self.choose(k);
                }
                KeyCode::Esc | KeyCode::Char('q') if !self.files.is_empty() => self.picking = None,
                KeyCode::Esc | KeyCode::Char('q') => return Out::Leave,
                _ => {}
            }
            return Out::Stay;
        }
        // the walk's map (or parts overlay): j k, enter opens the part/stop, esc (or W) puts it away
        if let Some(at) = self.map {
            let parts = self.parts();
            let max = if parts.is_empty() { self.path.len() } else { parts.len() };
            match key.code {
                KeyCode::Char('j') | KeyCode::Down => self.map = Some((at + 1).min(max.saturating_sub(1))),
                KeyCode::Char('k') | KeyCode::Up => self.map = Some(at.saturating_sub(1)),
                KeyCode::Enter | KeyCode::Char('l') => {
                    if parts.is_empty() { self.go(at); } else { self.go_part(at); }
                }
                KeyCode::Esc | KeyCode::Char('q' | 'W') => self.map = None,
                _ => {}
            }
            return Out::Stay;
        }
        let pending = self.pending.take();
        let items_n = self.items().len();
        self.note.clear();
        match (self.side, pending, key.code) {
            (_, _, KeyCode::Char('/')) if self.slug != "picture" => {
                self.filtering = true;
                self.filter.clear();
                self.issues = false;
                self.tree_hidden = false;
                self.side = Side::Files;
                self.tree_over = !self.tree_room.get();
            }
            (_, _, KeyCode::Esc) if !self.filter.is_empty() => self.filter.clear(),
            (_, _, KeyCode::Esc) if self.tree_over && self.side == Side::Files => {
                self.tree_over = false;
                self.side = Side::Diff;
            }
            (_, _, KeyCode::Esc) if self.opened.is_some() => self.opened = None,
            (_, _, KeyCode::Esc) if self.anchor.is_some() => self.anchor = None,
            (_, _, KeyCode::Char('q')) | (_, _, KeyCode::Esc) => return Out::Leave,
            (_, _, KeyCode::Char('O')) => self.pick(),
            // ]h [h a change, ]f [f a file, ]t [t a finding, ]p [p a stop of the walk
            (_, Some(']'), KeyCode::Char('h')) => {
                self.side = Side::Diff;
                self.at = self.hunk(true);
            }
            (_, Some('['), KeyCode::Char('h')) => {
                self.side = Side::Diff;
                self.at = self.hunk(false);
            }
            (_, Some(']'), KeyCode::Char('f')) => self.step_file(1),
            (_, Some('['), KeyCode::Char('f')) => self.step_file(-1),
            (_, Some(']'), KeyCode::Char('t')) => self.next_finding(true),
            (_, Some('['), KeyCode::Char('t')) => self.next_finding(false),
            (_, Some(']'), KeyCode::Char('p')) => self.step_reading(true),
            (_, Some('['), KeyCode::Char('p')) => self.step_reading(false),
            (_, _, KeyCode::Char(c @ (']' | '['))) => {
                self.pending = Some(c);
                return Out::Stay;
            }
            (_, _, KeyCode::Char('W')) => self.walk(),
            (_, _, KeyCode::Char('d')) if !ctrl => self.read_next(),
            // findings folded to chips at the end of their lines, and back
            (_, _, KeyCode::Char('f')) => {
                self.chips = !self.chips;
                self.at = self.at.min(self.items().len().saturating_sub(1));
            }
            // s: the old and the new side by side, and back to one stream, on the same line
            // (a file browsed, or a picture, has no old side)
            (_, _, KeyCode::Char('s')) if !self.browse && self.slug != "picture" => {
                // what is in hand stays in hand (a pair, as its new line); a choice made in one is not the other's
                let here = match self.items().get(self.at).cloned() {
                    Some(Item::Row(i)) => Some(Item::Row(facing(&self.pairs(), i).unwrap_or(i))),
                    other => other,
                };
                self.split = !self.split;
                self.anchor = None;
                let items = self.items();
                let at = match here {
                    Some(Item::Row(r)) => self.item_of(r),
                    Some(other) => items.iter().position(|i| *i == other),
                    None => None,
                };
                self.at = at.unwrap_or(self.at).min(items.len().saturating_sub(1));
                return Out::Split;
            }
            // V then a, c or m: the verdict (approve, changes, comment)
            (_, Some('V'), KeyCode::Char(c @ ('a' | 'c' | 'm'))) => {
                let v = match c { 'a' => "approve", 'c' => "changes", _ => "comment" };
                self.act(vec!["verdict".into(), v.into()]);
            }
            (_, _, KeyCode::Char('V')) => {
                self.pending = Some('V');
                self.note = "verdict: a approve · c changes · m comment".into();
                return Out::Stay;
            }
            // S twice: the verdict and the open findings to GitHub, as one review of the pull request
            (_, Some('S'), KeyCode::Char('S')) => {
                self.note = "sending it to GitHub…".into();
                self.act(vec!["submit".into()]);
            }
            (_, _, KeyCode::Char('S')) => {
                self.pending = Some('S');
                self.note = "S again sends the verdict and the open findings to GitHub, as one review".into();
                return Out::Stay;
            }
            (_, _, KeyCode::Char('F')) => return Out::Fix,
            (_, _, KeyCode::Char('i' | 'a')) => return Out::Agent,
            // ⌃R puts the review away (it is kept as it is), as esc and q do
            (_, _, KeyCode::Char('r')) if ctrl => return Out::Leave,
            (_, _, KeyCode::Char('J')) => self.step_file(1),
            (_, _, KeyCode::Char('K')) => self.step_file(-1),
            (_, _, KeyCode::Char('j')) if ctrl => self.step_file(1),
            (_, _, KeyCode::Char('n')) => self.next_finding(true),
            (_, _, KeyCode::Char('N')) => self.next_finding(false),

            (_, _, KeyCode::Tab) => {
                self.tree_over = false;
                self.side = if self.side == Side::Files { Side::Diff } else { Side::Files };
            }
            // t: hide or show the file list where it stands beside (>= 88); lay it over the diff where narrow
            (_, None, KeyCode::Char('t')) if !ctrl && self.slug != "picture" => {
                if self.tree_room.get() {
                    self.tree_hidden = !self.tree_hidden;
                    self.tree_over = false;
                    self.side = if self.tree_hidden { Side::Diff } else { Side::Files };
                } else if self.tree_over && self.side == Side::Files {
                    self.tree_over = false;
                    self.side = Side::Diff;
                } else {
                    self.issues = false;
                    self.tree_over = true;
                    self.side = Side::Files;
                }
            }
            // the panel at the right: the files, or every issue to go straight to one
            (_, _, KeyCode::Char('I')) if !self.browse => {
                self.issues = !self.issues;
                self.tree_over = false;
                // with no room beside the diff the list takes its place, and gives it back
                self.side = if self.issues || self.tree_shown.get() { Side::Files } else { Side::Diff };
                self.issue_at = self.issue_at.min(self.findings.len().saturating_sub(1));
            }
            (Side::Files, _, KeyCode::Char('j') | KeyCode::Down) if self.issues => self.issue_at = (self.issue_at + 1).min(self.findings.len().saturating_sub(1)),
            (Side::Files, _, KeyCode::Char('k') | KeyCode::Up) if self.issues => self.issue_at = self.issue_at.saturating_sub(1),
            (Side::Files, _, KeyCode::Enter | KeyCode::Char('l' | ' ') | KeyCode::Right) if self.issues => self.to_issue(),
            // the files: j k, enter (or l) reads one
            // the tree: j k, l (or enter) opens a folder or reads a file, h shuts a folder or goes up to it
            (Side::Files, _, KeyCode::Char('j') | KeyCode::Down) => self.tree_move(1),
            (Side::Files, _, KeyCode::Char('k') | KeyCode::Up) => self.tree_move(-1),
            (Side::Files, Some('g'), KeyCode::Char('g')) => self.tree_move(isize::MIN / 2),
            (Side::Files, _, KeyCode::Char('g')) => self.pending = Some('g'),
            (Side::Files, _, KeyCode::Char('G')) => self.tree_move(isize::MAX / 2),
            (Side::Files, _, KeyCode::Enter | KeyCode::Char('l' | ' ') | KeyCode::Right) => match self.dir.clone() {
                Some(d) if key.code == KeyCode::Enter && !self.folded.contains(&d) => {
                    self.folded.insert(d);
                }
                Some(d) => {
                    self.folded.remove(&d);
                }
                None => {
                    self.tree_over = false;
                    self.side = Side::Diff;
                }
            },
            (Side::Files, _, KeyCode::Char('z')) if !self.issues => {
                if !self.folded.is_empty() {
                    self.folded.clear();
                } else {
                    let items = self.tree_items();
                    self.folded = filetree::folders(&items).into_iter().collect();
                    let path = self.dir.clone().or_else(|| self.files.get(self.file).map(|f| f.path.clone()));
                    if let Some(path) = path {
                        let shown = self.tree().rows;
                        let visible = shown.iter().any(|e| match &self.dir {
                            Some(d) => e.file.is_none() && &e.path == d,
                            None => e.file == Some(self.file),
                        });
                        if !visible
                            && let Some(up) = shown.iter().filter(|e| e.file.is_none() && path.starts_with(&format!("{}/", e.path))).max_by_key(|e| e.path.len())
                        {
                            self.dir = Some(up.path.clone());
                        }
                    }
                }
            }
            (Side::Files, _, KeyCode::Char('h') | KeyCode::Left) => match self.dir.clone() {
                Some(d) if !self.folded.contains(&d) => {
                    self.folded.insert(d);
                }
                Some(d) => {
                    let shown = self.tree().rows;
                    let up = shown.iter().filter(|e| e.file.is_none() && d.starts_with(&format!("{}/", e.path))).max_by_key(|e| e.path.len());
                    if let Some(up) = up {
                        self.dir = Some(up.path.clone());
                    }
                }
                None => {
                    let shown = self.tree().rows;
                    let path = self.files.get(self.file).map(|f| f.path.clone()).unwrap_or_default();
                    if let Some(up) = shown.iter().filter(|e| e.file.is_none() && path.starts_with(&format!("{}/", e.path))).max_by_key(|e| e.path.len()) {
                        self.dir = Some(up.path.clone());
                    }
                }
            },
            // the diff: as vim reads, and what is said of it
            (Side::Diff, _, KeyCode::Char('h') | KeyCode::Left) => self.side = Side::Files,
            // the stream goes on into the next file, and back up into the one before
            (Side::Diff, _, KeyCode::Char('j') | KeyCode::Down) if self.at + 1 >= items_n && self.file + 1 < self.files.len() && !self.loading() => self.step_file(1),
            (Side::Diff, _, KeyCode::Char('k') | KeyCode::Up) if self.at == 0 && self.file > 0 && !self.loading() => {
                self.step_file(-1);
                self.land = Some(Land::End);
                self.landing();
            }
            (Side::Diff, _, KeyCode::Char('j') | KeyCode::Down) => self.at = (self.at + 1).min(items_n.saturating_sub(1)),
            (Side::Diff, _, KeyCode::Char('k') | KeyCode::Up) => self.at = self.at.saturating_sub(1),
            (Side::Diff, _, KeyCode::Char('d')) if ctrl => self.at = (self.at + self.page.get() / 2).min(items_n.saturating_sub(1)),
            (Side::Diff, _, KeyCode::Char('u')) if ctrl => self.at = self.at.saturating_sub(self.page.get() / 2),
            (Side::Diff, Some('g'), KeyCode::Char('g')) => self.at = 0,
            (Side::Diff, _, KeyCode::Char('g')) => self.pending = Some('g'),
            (Side::Diff, _, KeyCode::Char('G')) => self.at = items_n.saturating_sub(1),
            (Side::Diff, _, KeyCode::Char('}')) => self.at = self.hunk(true),
            (Side::Diff, _, KeyCode::Char('{')) => self.at = self.hunk(false),
            // folds: zo (or l, space, enter) opens the one in hand, zc folds again, zR opens all, zM folds all
            (Side::Diff, Some('z'), KeyCode::Char('o')) => {
                self.unfold();
            }
            (Side::Diff, Some('z'), KeyCode::Char('c')) => self.refold(),
            (Side::Diff, Some('z'), KeyCode::Char('R')) => self.all_open = true,
            (Side::Diff, Some('z'), KeyCode::Char('M')) => {
                self.all_open = false;
                self.unfolded.clear();
            }
            (Side::Diff, _, KeyCode::Char('z')) => self.pending = Some('z'),
            (Side::Diff, _, KeyCode::Char('l' | ' ') | KeyCode::Enter) if self.unfold() => {}
            // v chooses lines from here: c comments on them, e asks the agent to change them
            (Side::Diff, _, KeyCode::Char('v')) => self.anchor = if self.anchor.is_some() { None } else { Some(self.at) },
            // on a line's bubble: enter unfolds the findings and opens that one
            (Side::Diff, _, KeyCode::Enter) if self.chips && !self.browse && let Some(id) = self.finding_here() => {
                self.chips = false;
                self.at = self.items().iter().position(|i| *i == Item::Finding(id.clone())).unwrap_or(self.at);
                self.opened = Some(id);
            }
            // on a finding: enter opens it in place (and shuts it), c replies there
            (Side::Diff, _, KeyCode::Enter) if self.finding_here().is_some() && !self.chips => {
                let id = self.finding_here();
                self.opened = if self.opened == id { None } else { id };
            }
            // browsing: c (or enter) takes the lines in hand, or those chosen, to the draft
            (Side::Diff, _, KeyCode::Char('c') | KeyCode::Enter) if self.browse => {
                let Some(text) = self.attached() else { return Out::Stay };
                self.anchor = None;
                return Out::Attach(text);
            }
            (Side::Diff, _, KeyCode::Char('c')) if let Some(id) = self.finding_here().filter(|_| !self.chips) => {
                self.opened = Some(id.clone());
                self.write(Mode::Reply(id));
            }
            (Side::Diff, _, KeyCode::Char('c') | KeyCode::Enter) => self.write(Mode::Comment),
            (Side::Diff, _, KeyCode::Char('e')) => self.write(Mode::Ask),
            // E: the file in hand in the person's editor, at the line in hand
            (Side::Diff, _, KeyCode::Char('E')) => {
                if let (Some(f), Some((lo, _))) = (self.files.get(self.file), self.passage_lines()) {
                    return Out::Edit(f.path.clone(), lo);
                }
            }
            // on a finding: x the agent fixes it, p replies, r resolves, o reopens, w will not fix it (says why)
            (Side::Diff, _, KeyCode::Char('x' | 'p' | 'w')) => match (self.finding_here(), key.code) {
                (Some(id), KeyCode::Char('x')) => return Out::FixOne(id),
                // folded to chips, the finding is not drawn: unfolded first, so the reply is written where it shows
                (Some(id), KeyCode::Char('p' | 'w')) if self.chips => {
                    self.chips = false;
                    self.opened = Some(id.clone());
                    self.write(if key.code == KeyCode::Char('p') { Mode::Reply(id) } else { Mode::WontFix(id) });
                }
                (Some(id), KeyCode::Char('p')) => {
                    self.opened = Some(id.clone());
                    self.write(Mode::Reply(id));
                }
                (Some(id), _) => {
                    self.opened = Some(id.clone());
                    self.write(Mode::WontFix(id));
                }
                (None, _) => self.note = "on a finding (]t goes to the next)".into(),
            },
            (Side::Diff, _, KeyCode::Char('r')) => self.verb("resolve"),
            // a claimed fix goes back to the agent with why; anything else just opens again
            (Side::Diff, _, KeyCode::Char('o')) => match self.finding_here().filter(|id| self.finding(id).is_some_and(|f| f.state == "addressed")) {
                Some(id) => self.write(Mode::SendBack(id)),
                None => self.verb("reopen"),
            },
            (Side::Diff, _, KeyCode::Char('A')) => self.verb("apply"),
            _ => {}
        }
        Out::Stay
    }

    /// The tree's cursor moved by rows shown: onto a folder, or onto a file, which is then read at the right.
    fn tree_move(&mut self, by: isize) {
        let shown = self.tree().rows;
        let at = here(&shown, self);
        let to = (at as isize).saturating_add(by).clamp(0, shown.len().saturating_sub(1) as isize) as usize;
        match shown.get(to) {
            Some(Entry { file: Some(i), .. }) => {
                if *i != self.file || self.dir.is_some() {
                    self.file = *i;
                    self.dir = None;
                    self.at = 0;
                    self.open_file();
                }
            }
            Some(e) => self.dir = Some(e.path.clone()),
            None => {}
        }
    }

    /// A click at (x, y) of the review's own area: what it lands on, done as its key would.
    pub fn click(&mut self, x: u16, y: u16) -> Out {
        if self.writing.is_some() { return Out::Stay; }
        let at = ratatui::layout::Position { x, y };
        let hit = self.hits.borrow().iter().rev().find(|(r, _)| r.contains(at)).map(|(_, h)| h.clone());
        match hit {
            Some(Hit::Stop(k)) => {
                self.go(k);
                self.tree_over = false;
            }
            Some(Hit::Part(pi)) => self.go_part(pi),
            Some(Hit::Home(k)) => {
                self.home_at = k;
                self.home_go();
            }
            Some(Hit::Picker) => self.pick(),
            Some(Hit::Pick(k)) => self.choose(k),
            Some(Hit::Tree(k)) => {
                self.side = Side::Files;
                match self.tree().rows.get(k) {
                    Some(Entry { file: Some(i), .. }) => {
                        self.file = *i;
                        self.dir = None;
                        self.at = 0;
                        self.open_file();
                        if self.tree_over {
                            self.tree_over = false;
                            self.side = Side::Diff;
                        }
                    }
                    Some(e) => {
                        let d = e.path.clone();
                        if !self.folded.remove(&d) {
                            self.folded.insert(d.clone());
                        }
                        self.dir = Some(d);
                    }
                    None => {}
                }
            }
            Some(Hit::Preview(file, item)) => {
                self.file = file;
                self.side = Side::Diff;
                self.open_file();
                if let Item::Finding(id) = &item {
                    self.chips = false;
                    self.opened = Some(id.clone());
                }
                self.at = self.items().iter().position(|it| *it == item).unwrap_or(0);
                self.unfold();
            }
            // a line clicked once is in hand; clicked again, said something of
            Some(Hit::Item(k)) if matches!(self.items().get(k), Some(Item::Fold(..))) => {
                self.side = Side::Diff;
                self.at = k;
                self.unfold();
            }
            Some(Hit::Item(k)) if self.side == Side::Diff && self.at == k => match self.finding_here() {
                Some(id) => self.opened = if self.opened.as_ref() == Some(&id) { None } else { Some(id) },
                None => self.write(Mode::Comment),
            },
            Some(Hit::Item(k)) => {
                self.side = Side::Diff;
                self.at = k;
            }
            None => {}
        }
        Out::Stay
    }

    /// The wheel over the review: the diff's lines, three at a time.
    pub fn wheel(&mut self, down: bool) {
        if self.writing.is_some() { return; }
        let n = self.items().len().saturating_sub(1);
        if down && self.at == n && self.file + 1 < self.files.len() && !self.loading() {
            self.step_file(1);
        } else if !down && self.at == 0 && self.file > 0 && !self.loading() {
            self.land = Some(Land::End);
            self.step_file(-1);
        } else {
            self.at = if down { (self.at + 3).min(n) } else { self.at.saturating_sub(3) };
        }
    }

    /// The next change's first row after the line in hand (or the one before it).
    fn hunk(&self, down: bool) -> usize {
        let items = self.items();
        let changed = |i: usize| matches!(items.get(i), Some(Item::Row(r)) if self.rows[*r].kind != "context");
        // (a finding under a line of a change does not break it)
        let before = |i: usize| (0..i).rev().find(|j| !matches!(items[*j], Item::Finding(_)));
        let starts = |i: usize| changed(i) && !before(i).is_some_and(changed);
        let found = if down { (self.at + 1..items.len()).find(|i| starts(*i)) } else { (0..self.at).rev().find(|i| starts(*i)) };
        found.unwrap_or(self.at)
    }

    /// The findings still open, for mallee's note when the review is put away.
    pub fn open_count(&self) -> usize {
        self.findings.iter().filter(|f| f.state == "open").count()
    }
}

fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}

/// The bottom hint line of the diff view. `t files` / `t hide files` stays at every width,
/// placed before the hints dropped first when space is tight.
fn diff_hint(w: usize, browse: bool, tree_shown: bool) -> Line<'static> {
    let key = |k: &'static str| Span::styled(k, Style::new().fg(Color::Cyan).bold());
    let word = |s: &'static str| Span::styled(s, dim());
    let (t_key, t_word) = if tree_shown { ("t", " hide files") } else { ("t", " files") };
    let tiers: &[&[(&'static str, &'static str)]] = if browse {
        &[
            &[("J/K", " file"), (t_key, t_word), ("c", " attach"), ("/", " find"), ("Esc", " back")],
            &[("J/K", " file"), (t_key, t_word), ("Esc", " back")],
            &[(t_key, t_word), ("Esc", " back")],
            &[(t_key, t_word)],
        ]
    } else {
        &[
            &[("J/K", " file"), ("n", " finding"), (t_key, t_word), ("c", " comment"), ("Esc", " back")],
            &[("J/K", " file"), ("n", " finding"), (t_key, t_word), ("Esc", " back")],
            &[("J/K", " file"), (t_key, t_word), ("Esc", " back")],
            &[(t_key, t_word), ("Esc", " back")],
            &[(t_key, t_word)],
        ]
    };
    let chosen = tiers
        .iter()
        .find(|items| {
            let need: usize = items.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>() + items.len().saturating_sub(1) * 2;
            need <= w
        })
        .unwrap_or(&tiers[tiers.len() - 1]);
    let mut spans = Vec::new();
    for (i, (k, v)) in chosen.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(key(k));
        spans.push(word(v));
    }
    Line::from(spans)
}

fn put(frame: &mut Frame, x: u16, y: u16, w: u16, line: Line) {
    frame.render_widget(Paragraph::new(line), Rect { x, y, width: w, height: 1 });
}

fn cut(t: &str, w: usize) -> String {
    crate::view::cut(t, w)
}

const TREE_SELECTED: Color = Color::Rgb(18, 49, 46);

/// Splits `text` into spans highlighting every whitespace-separated word of `query` (case-insensitive).
fn highlight_match(text: &str, query: &str, base: Style, hit: Style) -> Vec<Span<'static>> {
    let needles: Vec<Vec<char>> = query
        .split_whitespace()
        .map(|w| w.chars().flat_map(char::to_lowercase).collect())
        .filter(|w: &Vec<char>| !w.is_empty())
        .collect();
    if needles.is_empty() {
        return vec![Span::styled(text.to_string(), base)];
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lit = vec![false; chars.len()];
    // Lowercase char-by-char so Unicode expansions never break indexing.
    let lower: Vec<Vec<char>> = chars.iter().map(|c| c.to_lowercase().collect()).collect();
    for i in 0..chars.len() {
        for needle in &needles {
            let mut ci = i;
            let mut matched = true;
            let mut ni = 0;
            while ni < needle.len() {
                let Some(lc) = lower.get(ci) else { matched = false; break; };
                if ni + lc.len() > needle.len() || lc.iter().zip(&needle[ni..]).any(|(a, b)| a != b) {
                    matched = false;
                    break;
                }
                ni += lc.len();
                ci += 1;
            }
            if matched {
                for m in &mut lit[i..ci] { *m = true; }
            }
        }
    }
    let mut spans = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let on = lit[i];
        let mut j = i + 1;
        while j < chars.len() && lit[j] == on { j += 1; }
        let chunk: String = chars[i..j].iter().collect();
        spans.push(Span::styled(chunk, if on { hit } else { base }));
        i = j;
    }
    spans
}

/// Cuts styled spans in the middle to at most `max_w` columns, keeping 1/3 at the front, `…`,
/// and 2/3 at the end while preserving each span's style (such as filter highlights).
fn middle_spans(spans: Vec<Span<'static>>, max_w: usize, ellipsis_style: Style) -> Vec<Span<'static>> {
    if max_w == 0 {
        return vec![];
    }
    let total: usize = spans.iter().map(Span::width).sum();
    if total <= max_w {
        return spans;
    }
    if max_w == 1 {
        return vec![Span::styled("…", ellipsis_style)];
    }
    let mut chars: Vec<(char, usize, Style)> = Vec::new();
    for s in spans {
        for ch in s.content.chars() {
            let mut buf = [0u8; 4];
            let cw = Span::raw(&*ch.encode_utf8(&mut buf)).width();
            chars.push((ch, cw, s.style));
        }
    }
    let head_budget = (max_w - 1) / 3;
    let mut head_end = 0;
    let mut head_w = 0;
    while head_end < chars.len() && head_w + chars[head_end].1 <= head_budget {
        head_w += chars[head_end].1;
        head_end += 1;
    }
    let tail_budget = max_w - 1 - head_w;
    let mut tail_start = chars.len();
    let mut tail_w = 0;
    while tail_start > head_end && tail_w + chars[tail_start - 1].1 <= tail_budget {
        tail_w += chars[tail_start - 1].1;
        tail_start -= 1;
    }
    let mut out = Vec::new();
    let push_slice = |out: &mut Vec<Span<'static>>, slice: &[(char, usize, Style)]| {
        let mut i = 0;
        while i < slice.len() {
            let style = slice[i].2;
            let mut text = String::new();
            while i < slice.len() && slice[i].2 == style {
                text.push(slice[i].0);
                i += 1;
            }
            out.push(Span::styled(text, style));
        }
    };
    push_slice(&mut out, &chars[..head_end]);
    out.push(Span::styled("…", ellipsis_style));
    push_slice(&mut out, &chars[tail_start..]);
    out
}

/// Column widths and display options shared by every row in one tree drawing.
pub(super) struct TreeLayout<'a> {
    pub width: usize,
    pub add_w: usize,
    pub del_w: usize,
    pub filter: &'a str,
    pub browse: bool,
}

impl<'a> TreeLayout<'a> {
    pub(super) fn new(rows: &[Entry], width: usize, filter: &'a str, browse: bool) -> Self {
        // Count characters, not bytes: Unicode minus `−` is 3 bytes but 1 column wide.
        let add_w = rows.iter().filter(|e| e.added > 0).map(|e| format!("+{}", e.added).chars().count()).max().unwrap_or(0);
        let del_w = rows.iter().filter(|e| e.removed > 0).map(|e| format!("\u{2212}{}", e.removed).chars().count()).max().unwrap_or(0);
        Self { width, add_w, del_w, filter, browse }
    }
}

/// Wraps a filename across lines of at most `width` columns without cutting characters.
fn wrap_name(name: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    let mut rest = name;
    while !rest.is_empty() {
        let count = crate::compose::chars_at(rest, width as u16).max(1);
        let at = rest.char_indices().nth(count).map_or(rest.len(), |(i, _)| i);
        out.push(rest[..at].to_string());
        rest = &rest[at..];
    }
    if out.is_empty() { out.push(String::new()); }
    out
}

/// Renders one row of the file tree. Returns `(line, name_cut)`.
pub(super) fn tree_row(
    e: &Entry,
    kind: filetree::Kind,
    read: bool,
    layout: &TreeLayout<'_>,
    selected: bool,
    focused: bool,
) -> (Line<'static>, bool) {
    let TreeLayout { width, add_w, del_w, filter, browse } = *layout;
    let bg = if selected {
        Some(if focused { TREE_SELECTED } else { Color::Indexed(236) })
    } else {
        None
    };
    let patch = |s: Style| match bg { Some(c) => s.bg(c), None => s };
    let step = if width < 40 { 1 } else { 2 };
    let indent = " ".repeat(step * e.depth);
    let is_folder = e.file.is_none();
    let read_dim = !browse && !is_folder && read && !selected;
    let fg_text = Color::Indexed(255);
    let name_style = if selected || is_folder {
        Style::new().fg(fg_text).add_modifier(Modifier::BOLD)
    } else if read_dim {
        dim()
    } else {
        Style::new().fg(fg_text)
    };
    let hit_style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
    let meta_style = if selected { Style::new().fg(Color::Indexed(252)) } else { dim() };

    let mut spans = Vec::new();
    // Column 0: A / M / D on file rows, blank on folder rows or browse mode.
    if !is_folder && !browse {
        let letter = kind.letter();
        let style = if read_dim {
            dim()
        } else {
            let color = match letter {
                "A" => Color::Green,
                "D" => Color::Red,
                _ => Color::Yellow,
            };
            Style::new().fg(color).add_modifier(Modifier::BOLD)
        };
        spans.push(Span::styled(format!("{letter} "), patch(style)));
    } else {
        spans.push(Span::styled("  ", patch(Style::new())));
    }
    spans.push(Span::styled(indent, patch(Style::new())));
    // Files have no arrow slot: their name sits under their parent folder's name when wide,
    // and one column before it when narrow.
    if is_folder {
        let arrow = if e.folded { "▸ " } else { "▾ " };
        let arrow_style = if selected { Style::new().fg(fg_text) } else { dim() };
        spans.push(Span::styled(arrow, patch(arrow_style)));
    }
    let lead_w: usize = spans.iter().map(Span::width).sum();

    let name_spans = if filter.trim().is_empty() {
        vec![Span::styled(e.name.clone(), patch(name_style))]
    } else {
        highlight_match(&e.name, filter, patch(name_style), patch(hit_style))
    };
    let raw_name_w: usize = name_spans.iter().map(Span::width).sum();

    let folder_suffix = if is_folder && e.folded {
        format!(" {} file{}", e.files, if e.files == 1 { "" } else { "s" })
    } else {
        String::new()
    };
    let suffix_w = Span::raw(&folder_suffix).width();

    let mark = if !browse && e.comments > 0 && (!is_folder || e.folded) {
        Some((format!("◆{}", e.comments), Color::Yellow))
    } else if !browse && !is_folder && read {
        Some(("✓".into(), if selected { fg_text } else { Color::DarkGray }))
    } else {
        None
    };
    let mark_w = mark.as_ref().map_or(0, |(s, _)| Span::raw(s.as_str()).width());

    let counts_w = if browse {
        0
    } else {
        add_w + usize::from(add_w > 0 && del_w > 0) + del_w
    };
    let counts_part = if !browse && counts_w > 0 { 1 + counts_w } else { 0 };
    let mark_part = if mark_w > 0 { 1 + mark_w } else { 0 };
    let right_full = counts_part + mark_part;
    // Keep +/− and ◆/✓ as long as at least 8 columns remain for the name (or the whole name fits).
    let show_counts = !browse && counts_w > 0 && (lead_w + right_full + raw_name_w <= width || lead_w + right_full + 8 <= width);
    let after_counts = if show_counts { counts_part } else { 0 };
    let show_mark = mark.is_some() && (lead_w + after_counts + mark_part + raw_name_w <= width || lead_w + after_counts + mark_part + 8 <= width);

    let right_used = after_counts + if show_mark { mark_part } else { 0 };
    let avail_name = width.saturating_sub(lead_w + right_used);
    let name_cut = raw_name_w > avail_name;
    let shown_name = middle_spans(name_spans, avail_name, patch(meta_style));
    let shown_name_w: usize = shown_name.iter().map(Span::width).sum();
    spans.extend(shown_name);

    if !name_cut && !folder_suffix.is_empty() && shown_name_w + suffix_w <= avail_name {
        spans.push(Span::styled(folder_suffix, patch(meta_style)));
    }

    let left_used: usize = spans.iter().map(Span::width).sum();
    let pad = width.saturating_sub(left_used + right_used);
    if pad > 0 {
        spans.push(Span::styled(" ".repeat(pad), patch(Style::new())));
    } else if selected && right_used == 0 {
        spans.push(Span::styled(" ".repeat(width.saturating_sub(left_used)), patch(Style::new())));
    }

    if show_mark && let Some((s, c)) = mark {
        spans.push(Span::styled(format!(" {s}"), patch(Style::new().fg(c))));
    }
    if show_counts {
        spans.push(Span::styled(" ", patch(Style::new())));
        let dim_counts = read_dim || (is_folder && !e.folded);
        let add_fg = if dim_counts {
            if selected { Color::Indexed(252) } else { Color::DarkGray }
        } else {
            Color::Green
        };
        let del_fg = if dim_counts {
            if selected { Color::Indexed(252) } else { Color::DarkGray }
        } else {
            Color::Red
        };
        if add_w > 0 {
            let s = if e.added > 0 { format!("+{}", e.added) } else { String::new() };
            spans.push(Span::styled(format!("{s:>add_w$}"), patch(Style::new().fg(add_fg))));
        }
        if add_w > 0 && del_w > 0 {
            spans.push(Span::styled(" ", patch(Style::new())));
        }
        if del_w > 0 {
            let s = if e.removed > 0 { format!("\u{2212}{}", e.removed) } else { String::new() };
            spans.push(Span::styled(format!("{s:>del_w$}"), patch(Style::new().fg(del_fg))));
        }
    }

    (Line::from(spans), name_cut)
}

pub(super) fn checkout_files(root: &std::path::Path) -> Result<Vec<File>, String> {
    let mut files: Vec<_> = crate::alone::checkout_files(root)?.into_iter()
        .map(|path| File { path, read: true, ..Default::default() }).collect();
    files.sort_by_cached_key(|f| filetree::order(&f.path));
    files.dedup_by(|a, b| a.path == b.path);
    Ok(files)
}

/// The first stop of the path in a file: where it comes in reading order (a file off the path, after all).
fn first_stop(path: &[Stop], file: &str) -> usize {
    path.iter().position(|s| s.file == file).unwrap_or(usize::MAX)
}

impl Review {
    fn tree_items(&self) -> Vec<filetree::Item> {
        self.files.iter().map(|f| filetree::Item {
            path: f.path.clone(),
            kind: filetree::Kind::from_letter(&f.status),
            added: f.added,
            removed: f.removed,
            comments: f.threads,
            read: f.read,
        }).collect()
    }

    pub(super) fn tree(&self) -> filetree::Tree {
        filetree::build(&self.tree_items(), &self.folded, &self.filter)
    }
}

/// Where the tree's cursor is among the lines shown: on the selected folder, the file in view, or the
/// deepest visible folded folder holding it.
fn here(shown: &[Entry], r: &Review) -> usize {
    match &r.dir {
        Some(d) => shown.iter().position(|e| e.file.is_none() && &e.path == d),
        None => shown.iter().position(|e| e.file == Some(r.file)).or_else(|| {
            let path = &r.files.get(r.file)?.path;
            shown
                .iter()
                .enumerate()
                .filter(|(_, e)| e.file.is_none() && path.starts_with(&format!("{}/", e.path)))
                .max_by_key(|(_, e)| e.path.len())
                .map(|(k, _)| k)
        }),
    }
    .unwrap_or(0)
}

/// A finding's colour, by its type.
fn kind_colour(kind: &str) -> Color {
    match kind {
        "issue" => Color::Red,
        "question" => Color::Cyan,
        "note" => Color::Blue,
        "praise" => Color::Green,
        _ => Color::Yellow,
    }
}

/// Whose words: the person, or the agent that wrote them.
fn who_colour(who: &str) -> Color {
    match who {
        w if w.contains("claude") => Color::Magenta,
        w if w.contains("codex") => Color::Blue,
        "github" | "everyone" | "me" => Color::Gray,
        _ => Color::Cyan,
    }
}

/// A sign for who a comment is from or for: you, yourself alone, GitHub, an agent.
pub fn sign(who: &str) -> &'static str {
    match who {
        "you" => "●",
        "me" => "◇",
        "github" | "everyone" => "⊙",
        _ => "✻",
    }
}

/// "claude → you": who a finding is from and for, each in its colour.
fn from_to(f: &Finding) -> Vec<Span<'static>> {
    let one = |w: &str, bold: bool| {
        let st = Style::new().fg(who_colour(w));
        Span::styled(format!("{} {w}", sign(w)), if bold { st.bold() } else { st })
    };
    vec![one(f.sender.as_str(), true), Span::styled(" → ", dim()), one(f.to.as_str(), false)]
}

/// Words wrapped at `w`, each paragraph on its own lines.
fn wrapped(text: &str, w: usize) -> Vec<String> {
    let w = w.max(8);
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > w {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        out.push(line);
    }
    out
}

const ADDED: Color = Color::Rgb(29, 43, 33);
const REMOVED: Color = Color::Rgb(46, 31, 31);
const SHADE: Color = Color::Rgb(38, 38, 38);

/// One line of the stream: the item it belongs to (none for a file's head, or a file further on), whether
/// it is that item's first (where the cursor is drawn), the line, and the background it is painted on.
struct Drawn {
    item: Option<usize>,
    lead: bool,
    line: Line<'static>,
    bg: Option<Color>,
}

fn push(d: &mut Vec<Drawn>, item: Option<usize>, lead: bool, line: Line<'static>, bg: Option<Color>) {
    d.push(Drawn { item, lead, line, bg });
}

/// A file's head in the stream, as Zed heads one in a multibuffer: a bar, where it is (dim) and its name,
/// what changed in it. Drawn on SHADE.
fn file_head(f: &File) -> Line<'static> {
    file_head_of(f, None)
}

/// A file's head; browsing, how many lines it has in place of what changed.
fn file_head_of(f: &File, lines: Option<usize>) -> Line<'static> {
    let (dir, name) = f.path.rsplit_once('/').map_or(("", f.path.as_str()), |(d, n)| (d, n));
    let mut spans = vec![
        Span::styled("▌ ", Style::new().fg(if lines.is_some() { Color::Cyan } else if f.read { Color::Green } else { Color::Blue })),
        Span::styled(if dir.is_empty() { String::new() } else { format!("{dir}/") }, if lines.is_none() { crate::view::HOME_META } else { dim() }),
        Span::styled(name.to_string(), Style::new().bold()),
    ];
    match lines {
        Some(n) => spans.push(Span::styled(format!("  {n} lines"), dim())),
        None => spans.extend([
            Span::styled(format!("  +{}", f.added), Style::new().fg(Color::Green)),
            Span::styled(format!(" −{}", f.removed), Style::new().fg(Color::Red)),
            Span::styled(if f.read { "  ✓" } else { "" }, Style::new().fg(Color::Green)),
        ]),
    }
    Line::from(spans)
}

/// The language a path is written in, as mallee's highlighter names it: its extension.
fn lang_of(path: &str) -> String {
    path.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// A row of code: its number (the new side's, else the old's), a bar in the gutter in its change's colour,
/// its text highlighted; washed in that colour too unless the whole file is new (all of it would be).
fn code_line(row: &Row, w: usize, lang: &str, wash: bool) -> (Line<'static>, Option<Color>) {
    let n = row.new.or(row.old).map_or("    ".to_string(), |n| format!("{n:>4}"));
    let (bar, bg) = match row.kind.as_str() {
        "add" => (Span::styled("▎", Style::new().fg(Color::Green)), Some(ADDED)),
        "del" => (Span::styled("▎", Style::new().fg(Color::Red)), Some(REMOVED)),
        _ => (Span::raw(" "), None),
    };
    // the change a bar at the edge, as Xcode's ribbon: an added line not washed, a removed one still is
    // (the first cell is under mallee's line between the thread and the review)
    let mut spans = vec![Span::raw(" "), bar, Span::raw(" "), Span::styled(format!("{n}  "), Style::new().fg(Color::Indexed(240)))];
    spans.extend(crate::view::highlight(&cut(&row.text.replace('\t', "    "), w.saturating_sub(9)), lang));
    (Line::from(spans), bg.filter(|_| wash && row.kind == "del"))
}

/// Whether a file's rows are all new: then only the gutter's bar marks them.
fn all_new(rows: &[Row]) -> bool {
    rows.iter().all(|r| !matches!(r.kind.as_str(), "context" | "del"))
}

/// How many cells a row's text takes, its tabs drawn as four blanks.
fn code_width(text: &str) -> usize {
    Span::raw(text.replace('\t', "    ")).width()
}

/// The least of a line's code a finding's mark beside it leaves; a shorter line stays whole.
const CODE_KEPT: usize = 24;

/// Whether the new side of row `i` keeps that much with `chip` cells of the line kept for a finding.
fn split_fits(rows: &[Row], i: usize, pairs: &[Option<usize>], w: usize, chip: usize) -> bool {
    let new = if rows[i].kind == "del" { facing(pairs, i).map(|b| &rows[b]) } else { Some(&rows[i]) };
    (w.saturating_sub(2) / 2).saturating_sub(6 + chip) >= new.map_or(0, |row| code_width(&row.text).min(CODE_KEPT))
}

/// Row `i` side by side: the old side at the left, the new at the right, each numbered as it is on that side,
/// a change's removed line facing the line added in its place, blank where there is none. The sides split `w`
/// in two; the new one ends `room` in, to leave the rest for a finding's chip.
fn split_line(rows: &[Row], i: usize, pairs: &[Option<usize>], w: usize, room: usize, lang: &str) -> Line<'static> {
    let row = &rows[i];
    let other = facing(pairs, i).map(|b| &rows[b]);
    let (old, new) = match row.kind.as_str() {
        "del" => (Some(row), other),
        "add" => (other, Some(row)),
        _ => (Some(row), Some(row)),
    };
    let hw = w.saturating_sub(2) / 2;
    let mut spans = vec![Span::raw(" ")];
    spans.extend(half(old, true, hw, lang));
    spans.push(Span::styled("│", Style::new().fg(Color::Indexed(238))));
    spans.extend(half(new, false, hw.saturating_sub(w.saturating_sub(room)), lang));
    Line::from(spans)
}

/// One side of a row, `w` cells wide: the bar of its change, its number on that side, its text highlighted; a
/// line removed washed, as the stream has it.
fn half(row: Option<&Row>, old: bool, w: usize, lang: &str) -> Vec<Span<'static>> {
    let Some(row) = row else { return vec![Span::raw(" ".repeat(w))] };
    let n = if old { row.old } else { row.new }.map_or("    ".to_string(), |n| format!("{n:>4}"));
    let bar = match row.kind.as_str() {
        "add" => Span::styled("▎", Style::new().fg(Color::Green)),
        "del" => Span::styled("▎", Style::new().fg(Color::Red)),
        _ => Span::raw(" "),
    };
    let mut spans = vec![bar, Span::styled(format!("{n} "), Style::new().fg(Color::Indexed(240)))];
    let room = w.saturating_sub(n.len() + 2);
    spans.extend(crate::view::highlight(&crate::view::cut(&row.text.replace('\t', "    "), room), lang));
    let used: usize = spans.iter().map(Span::width).sum();
    spans.push(Span::raw(" ".repeat(w.saturating_sub(used))));
    if row.kind == "del" {
        for s in &mut spans {
            s.style = s.style.bg(REMOVED);
        }
    }
    spans
}

/// A finding folded to one line under its own: its type, its first words, how many answered it.
fn finding_line(f: &Finding, w: usize) -> Line<'static> {
    let c = kind_colour(&f.kind);
    let kind = if f.kind.is_empty() { "note".to_string() } else { f.kind.clone() };
    let n = f.replies.len();
    let mut tail = if n > 0 { format!("  {n} ↩") } else { String::new() };
    if f.state != "open" {
        tail.push_str(&format!("  ✓ {}", f.state));
    }
    let gone = if f.outdated.is_some() { "  outdated" } else { "" };
    let room = w.saturating_sub(9 + kind.chars().count() + tail.chars().count() + gone.len());
    // its writer's sign in the gutter (you, yourself alone, an agent, GitHub), bright when it waits for you
    let who = if f.to.as_str() == "me" { "me" } else { f.sender.as_str() };
    let st = Style::new().fg(who_colour(who));
    Line::from(vec![
        Span::styled(format!("    {} ", sign(who)), if (f.tray == "for_you") && f.state == "open" { st.bold() } else { st }),
        Span::styled("▎", Style::new().fg(c)),
        Span::styled(format!("{kind}  "), Style::new().fg(c)),
        Span::styled(cut(&f.first.replace('\n', " "), room), dim()),
        Span::styled(tail, Style::new().fg(if f.state == "open" { Color::DarkGray } else { Color::Green })),
        Span::styled(gone, Style::new().fg(Color::Yellow)),
    ])
}

/// The review in `area`: every file's changes as one stream, each finding a line under its own and opened in
/// place, the files at the right where there is room (as Delta has them); its cursor lit only while it has the keys.
pub fn draw(r: &Review, frame: &mut Frame, area: Rect, focused: bool) {
    r.rule.set(0);
    if area.width < 2 || area.height == 0 {
        return;
    }
    if r.slug == "checklist" {
        return draw_checklist(r, frame, area, focused);
    }
    // the overview, unless what to review is being picked (drawn over the review's own view)
    if r.home && !r.browse && r.picking.is_none() {
        r.tree_room.set(area.width >= 88 && r.slug != "picture");
        r.tree_shown.set(false);
        return draw_home(r, frame, area, focused);
    }
    let (w, h) = (area.width, area.height);
    // the line you are on: a shaded row (fainter while the keys are elsewhere), never an underline
    let lit = Style::new().bg(Color::Indexed(if focused { 238 } else { 236 }));
    let mut hits = r.hits.borrow_mut();
    hits.clear();
    // a picture an agent showed has no files to list
    let room = w >= 88 && r.slug != "picture";
    r.tree_room.set(room);
    let tw = if room && !r.tree_hidden {
        r.tree_width.map_or((w * 3 / 10).clamp(28, 42).min(w.saturating_sub(51)), |t| t.clamp(20, w.saturating_sub(51).max(20)))
    } else {
        0
    };
    r.tree_shown.set(tw > 0);
    let reviews = if tw > 0 { w - tw - 1 } else { w };
    r.rule.set(if tw > 0 { reviews } else { 0 });
    // the head: what is reviewed (a click picks another), what changed, how far through
    let open = r.open_count();
    let read = r.files.iter().filter(|f| f.read).count();
    // browsing: the repository's files, how many, and the keys that matter, not a change's counts
    let picture = r.slug == "picture";
    let head = if picture {
        // a picture an agent showed: what it is of
        Line::from(vec![Span::styled("  ◇ ", Style::new().fg(Color::Yellow)), Span::styled(r.label.clone(), Style::new().bold()), Span::styled("   drawn by the agent", dim())])
    } else if r.browse {
        Line::from(vec![
            Span::styled("  files", Style::new().bold()),
            Span::styled(format!("   {} in {}", r.files.len(), r.root.file_name().map_or(String::new(), |f| f.to_string_lossy().into_owned())), dim()),
        ])
    } else {
        // a breadcrumb: the review, then the part of the tour it is on; the file heads the code
        let part = r.stop.and_then(|k| r.path.get(k)).map(|s| s.part.clone()).filter(|p| !p.is_empty());
        let mut l = vec![Span::styled(format!("  {}", r.label), Style::new().bold()), Span::styled(" ⌄", dim())];
        if let Some(p) = part {
            l.extend([Span::styled("  ›  ", Style::new().fg(Color::Indexed(240))), Span::raw(p)]);
        }
        l.push(Span::styled(if r.verdict.is_empty() { String::new() } else { format!("   {}", r.verdict) }, crate::view::HOME_META));
        l.push(Span::styled(if r.busy > 0 { "   ⋯" } else { "" }, Style::new().fg(Color::Yellow)));
        Line::from(l)
    };
    hits.push((Rect { x: 0, y: 0, width: Span::raw(&r.label).width() as u16 + 4, height: 1 }, Hit::Picker));
    // how far through: a bar of the files read, then the count, and what is open (yellow while any is)
    let counts = if picture {
        Line::styled("Esc back", dim())
    } else if r.browse {
        Line::styled("v choose · c attach · E edit · / find a file · Esc", dim())
    } else {
        let walk = r.stop.filter(|k| *k < r.path.len()).map_or(String::new(), |k| format!("stop {} of {}   ", k + 1, r.path.len()));
        Line::from(vec![
            Span::styled(walk, dim()),
            Span::styled(format!("{read} of {} read", r.files.len()), dim()),
            Span::styled(format!("   {open} open"), if open > 0 { Style::new().fg(Color::Yellow) } else { dim() }),
        ])
    };
    let cw = counts.width() as u16;
    // where the head and its rule end: a column short of the files' rule
    let inner = reviews - u16::from(tw > 0);
    let counted = inner > cw + 30;
    put(frame, 0, 0, if counted { inner - cw - 2 } else { reviews }, head);
    if counted { put(frame, inner - cw, 0, cw, counts); }
    // under it, a thin line of how far through: the stops passed while walking, else the files read
    let bar = u16::from(!picture && !r.browse);
    if bar == 1 && reviews > 2 {
        let (k, of) = match r.stop.filter(|k| *k < r.path.len()) {
            Some(k) => (k + 1, r.path.len()),
            None => (read, r.files.len().max(1)),
        };
        let span = inner.saturating_sub(MARGIN) as usize;
        let lit = span * k / of.max(1);
        put(frame, MARGIN, RULE, span as u16, Line::from(vec![Span::styled("━".repeat(lit), Style::new().fg(Color::Blue)), Span::styled("━".repeat(span - lit), Style::new().fg(Color::Indexed(239)))]));
    }
    // a file's own view has a blank row there
    let under = 1 + u16::from(!picture);
    // under it: the tree's filter when the list's own filter row isn't shown, else parts or the walk's stop
    let list_filter_shown = tw > 0 && !r.issues && h > 5;
    let walking = r.stop.filter(|k| *k < r.path.len());
    let filtering = r.filtering || !r.filter.is_empty();
    let diff_filter = filtering && !list_filter_shown;
    let parts = if picture || r.browse { vec![] } else { r.parts() };
    let parts_room = !parts.is_empty() && reviews >= 88 && h >= 30;
    r.parts_room.set(parts_room);
    let mut used = 0u16;
    if diff_filter {
        let cursor = if r.filtering { "▍" } else { "" };
        put(frame, MARGIN, under, reviews.saturating_sub(MARGIN), Line::from(vec![Span::styled("/ ", Style::new().fg(Color::Yellow)), Span::raw(format!("{}{cursor}", r.filter))]));
        used = 1;
    } else if !parts.is_empty() {
        used = draw_parts(r, frame, &parts, under, reviews, h, parts_room, focused, &mut hits);
    } else if let Some(k) = walking {
        let tour = tour_lines(&r.path, k, reviews as usize);
        for (i, l) in tour.iter().enumerate() {
            frame.render_widget(Paragraph::new(l.clone()), Rect { x: 0, y: under + i as u16, width: reviews, height: 1 });
        }
        used = tour.len() as u16;
    }
    // the file in hand heads the stream and stays there as it scrolls, as Zed's multibuffer does
    let head_y = under + used;
    if let Some(f) = r.files.get(r.file) {
        let head = if picture {
            Line::default()
        } else if r.browse {
            file_head_of(f, Some(r.rows.len()))
        } else {
            file_head(f)
        };
        frame.render_widget(Paragraph::new(head).style(Style::new().bg(SHADE)), Rect { x: 0, y: head_y, width: reviews, height: 1 });
    }
    let top_y = head_y + 1;
    let body = h.saturating_sub(top_y + 1);
    r.page.set(body as usize);
    // a cell kept at the right for the file's strip
    let dw = reviews.saturating_sub(if r.browse { 0 } else { 2 }) as usize;
    // a file all new: every line is a change, the strip says nothing
    let wash_all = all_new(&r.rows);
    let items = r.items();
    let bar = |c: Color| Span::styled("      ▎", Style::new().fg(c));
    let mut drawn: Vec<Drawn> = Vec::new();
    let wash = !all_new(&r.rows);
    let pairs = r.pairs();
    if r.loading() {
        push(&mut drawn, None, false, Line::styled("        fetching…", dim()), None);
    }
    // what is being written, in place: a new finding, or a change asked of the agent, under the lines in hand
    let writing_here = r.writing.as_ref().filter(|_| matches!(r.mode, Mode::Comment | Mode::Ask) && !matches!(items.get(r.at), Some(Item::Finding(_))));
    for (k, item) in items.iter().enumerate() {
        match item {
            Item::Fold(a, b) => push(&mut drawn, Some(k), true, Line::styled(format!("        ⋯ {} lines", b - a), dim()), None),
            Item::Row(i) if r.rows[*i].kind == "image" => {
                push(&mut drawn, Some(k), true, Line::styled(format!("        {}", r.rows[*i].text), dim()), None);
                if let Some(Some(img)) = r.images.get(&r.shown_path) {
                    // a picture shown on its own fills the pane; one in a change, 24 rows
                    let rows = if r.slug == "picture" { (body as usize).saturating_sub(2) } else { 24 };
                    for l in in_stream(&r.shown_path, img, dw.saturating_sub(8), rows) {
                        push(&mut drawn, Some(k), false, l, None);
                    }
                }
            }
            Item::Row(i) => {
                let row = &r.rows[*i];
                // folded to chips: the finding at the line's end, as Xcode's issue bubble (↵ opens it); where
                // that would leave the code too little to read, the bubble stands under it
                let on: Vec<&String> = r.threads_at(*i, &pairs).collect();
                let bubble = on.first().and_then(|t| r.finding(t)).filter(|_| r.chips).map(|f| {
                    let more = if on.len() > 1 { format!(" +{}", on.len() - 1) } else { String::new() };
                    (format!("◉ {}{}{more}", if f.outdated.is_some() { "outdated · " } else { "" }, cut(&f.first.replace('\n', " "), (dw / if r.split { 6 } else { 3 }).clamp(8, 48))), kind_colour(&f.kind))
                });
                let chip = bubble.as_ref().map_or(0, |b| Span::raw(b.0.as_str()).width() + 2);
                let beside = if r.split { split_fits(&r.rows, *i, &pairs, dw, chip) } else { dw.saturating_sub(9 + chip) >= code_width(&row.text).min(CODE_KEPT) };
                let room = if beside { dw.saturating_sub(chip) } else { dw };
                let (mut line, bg) = if r.split { (split_line(&r.rows, *i, &pairs, dw, room, &lang_of(&r.shown_path)), None) } else { code_line(row, room, &lang_of(&r.shown_path), wash) };
                let mut under = None;
                if let Some((b, c)) = bubble {
                    if beside {
                        line.spans.push(Span::raw(" ".repeat(room.saturating_sub(line.width()) + 2)));
                        line.spans.push(Span::styled(b, Style::new().fg(c)));
                    } else {
                        under = Some(Line::from(vec![Span::raw(" ".repeat(9.min(dw.saturating_sub(chip - 2)))), Span::styled(b, Style::new().fg(c))]));
                    }
                }
                push(&mut drawn, Some(k), true, line, bg);
                if let Some(under) = under {
                    push(&mut drawn, Some(k), false, under, None);
                }
            }
            Item::Finding(id) => {
                let Some(f) = r.finding(id) else { continue };
                if r.opened.as_deref() != Some(id.as_str()) {
                    push(&mut drawn, Some(k), true, finding_line(f, dw), None);
                    continue;
                }
                // opened: the whole conversation, what it suggests, a reply, on a shade under its line
                let c = kind_colour(&f.kind);
                let tw_ = dw.saturating_sub(10);
                let sev = if f.severity.is_empty() { String::new() } else { format!(" · {}", f.severity) };
                let kind = if f.outdated.is_some() { "outdated" } else if f.kind.is_empty() { "note" } else { f.kind.as_str() };
                let mut head = vec![bar(c)];
                head.extend(from_to(f));
                head.extend([Span::raw("   "), Span::styled(kind.to_string(), Style::new().fg(c).bold())]);
                let more = format!("{sev} · {} · {id}", f.state);
                let used: usize = head.iter().map(Span::width).sum();
                head.push(Span::styled(crate::view::parts(&more, dw.saturating_sub(used)).to_owned(), dim()));
                push(&mut drawn, Some(k), true, Line::from(head), Some(SHADE));
                if let Some(was) = f.outdated.as_ref().filter(|was| !was.is_empty()) {
                    push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled(cut(&format!("its line was  {}", was.trim()), tw_), dim())]), Some(SHADE));
                }
                let mut said = vec![(f.by.clone(), f.first.clone())];
                said.extend(f.replies.iter().cloned());
                for (who, words) in said {
                    push(&mut drawn, Some(k), false, Line::from(bar(c)), Some(SHADE));
                    push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled(who.clone(), Style::new().fg(who_colour(&who)).bold())]), Some(SHADE));
                    for l in wrapped(&words, tw_) {
                        push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::raw(l)]), Some(SHADE));
                    }
                }
                if !f.suggest.is_empty() {
                    push(&mut drawn, Some(k), false, Line::from(bar(c)), Some(SHADE));
                    for l in f.suggest.lines() {
                        push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled(format!("+  {}", cut(l, tw_)), Style::new().fg(Color::Green))]), Some(SHADE));
                    }
                }
                // a claimed fix: the diff the review kept behind it, to read before confirming it
                if let Some(diff) = r.evidence.get(id).filter(|_| f.state == "addressed") {
                    push(&mut drawn, Some(k), false, Line::from(bar(c)), Some(SHADE));
                    push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled("the fix", Style::new().bold())]), Some(SHADE));
                    if diff.is_empty() {
                        push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled("⋯", dim())]), Some(SHADE));
                    }
                    for l in diff.lines().take(40) {
                        let st = if l.starts_with('+') && !l.starts_with("+++") { Style::new().fg(Color::Green) } else if l.starts_with('-') && !l.starts_with("---") { Style::new().fg(Color::Red) } else { dim() };
                        push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled(cut(&l.replace('\t', "    "), tw_), st)]), Some(SHADE));
                    }
                }
                push(&mut drawn, Some(k), false, Line::from(bar(c)), Some(SHADE));
                let answering = match (&r.writing, &r.mode) {
                    (Some(wr), Mode::Reply(x)) if x == id => Some(("", wr)),
                    (Some(wr), Mode::WontFix(x)) if x == id => Some(("why not: ", wr)),
                    (Some(wr), Mode::SendBack(x)) if x == id => Some(("not fixed: ", wr)),
                    _ => None,
                };
                match answering {
                    Some((lead, wr)) => {
                        for (n, l) in wrapped(&format!("{lead}{wr}"), tw_).into_iter().enumerate() {
                            push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled(if n == 0 { "❯ " } else { "  " }, Style::new().fg(Color::Cyan)), Span::raw(l)]), Some(SHADE));
                        }
                        if let Some(last) = drawn.last_mut() {
                            last.line.spans.push(Span::styled("▍", Style::new().fg(Color::Cyan)));
                        }
                    }
                    None => push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled("❯ ", Style::new().fg(Color::Cyan)), Span::styled("p replies", dim())]), Some(SHADE)),
                }
                push(&mut drawn, Some(k), false, Line::from(bar(c)), Some(SHADE));
                let send = if answering.is_some() { "Enter send" } else { "p reply" };
                let keys = match f.state.as_str() {
                    // a fix claimed: a person confirms it, or sends it back
                    "addressed" => format!("{send}   r confirm   o send back   Esc"),
                    "resolved" | "wontfix" => format!("{send}   o reopen   Esc"),
                    _ => format!("{send}   w won't fix   x fix it{}   Esc", if f.suggest.is_empty() { "" } else { "   A apply" }),
                };
                push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled(keys, dim())]), Some(SHADE));
            }
        }
        if k == r.at && let Some(wr) = writing_here {
            let ask = r.mode == Mode::Ask;
            let c = Color::Cyan;
            let lines = r.passage_lines().map_or(String::new(), |(lo, hi)| if lo == hi { format!("on {lo}") } else { format!("on {lo}–{hi}") });
            push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled(if ask { "ask the agent to change it" } else { "new finding" }, Style::new().bold()), Span::styled(format!("  {lines}"), dim())]), Some(SHADE));
            push(&mut drawn, Some(k), false, Line::from(bar(c)), Some(SHADE));
            if wr.is_empty() {
                push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::styled("▍", Style::new().fg(c)), Span::styled(if ask { "what should change" } else { "what you see" }, dim())]), Some(SHADE));
            } else {
                for l in wrapped(wr, dw.saturating_sub(10)) {
                    push(&mut drawn, Some(k), false, Line::from(vec![bar(c), Span::raw(l)]), Some(SHADE));
                }
                if let Some(last) = drawn.last_mut() {
                    last.line.spans.push(Span::styled("▍", Style::new().fg(c)));
                }
            }
            push(&mut drawn, Some(k), false, Line::from(bar(c)), Some(SHADE));
            let meta = if ask {
                Line::from(vec![bar(c), Span::styled("Enter asks the agent   ⇧Enter new line   ⌃E a finding instead   Esc", dim())])
            } else {
                let kind = match TYPES[r.kind_said()] { "" => "note", k => k };
                let sev = if SEVERITIES[r.severity].is_empty() { "—" } else { SEVERITIES[r.severity] };
                let mut spans = vec![bar(c), Span::styled("for ", dim())];
                for (i, t) in r.targets().iter().enumerate() {
                    let name = if *t == "everyone" && r.on_forge { "github" } else { t };
                    let held = i == r.to % 3;
                    spans.push(Span::styled(format!(" {} {name} ", sign(name)), if held { Style::new().fg(who_colour(name)).bg(Color::Indexed(238)).bold() } else { dim() }));
                    spans.push(Span::raw(" "));
                }
                spans.extend([Span::styled("  ", dim()), Span::styled(kind.to_string(), Style::new().fg(kind_colour(kind))), Span::styled(format!(" · {sev}"), dim())]);
                // (in place of the keys, which 80 columns cut)
                spans.push(Span::styled(if r.quick.is_some() { "  → then type on" } else { "     tab who for  ⌃T type  ⌃G severity  Enter file it" }, dim()));
                if wr.is_empty() {
                    spans.push(Span::styled("   1–5 quick words", dim()));
                }
                Line::from(spans)
            };
            push(&mut drawn, Some(k), false, meta, Some(SHADE));
        }
    }
    // the files after this one, as far as there is room and their rows are here: the stream goes on
    let room_after = |d: &Vec<Drawn>| d.len() < (body as usize) * 2 + items.len();
    // (browsing, one file at a time, as nvim shows them)
    let mut previews = HashMap::new();
    for (file, f) in r.files.iter().enumerate().skip(r.file + 1).filter(|_| !r.browse) {
        if !room_after(&drawn) {
            break;
        }
        let Some((rows, _)) = r.cache.get(&f.path) else { break };
        let placed;
        let rows = if r.findings.iter().any(|g| g.outdated.is_some() && g.file == f.path) { placed = r.with_outdated(&f.path, rows.clone()); &placed } else { rows };
        drawn.push(Drawn { item: None, lead: false, line: Line::raw(""), bg: None });
        previews.insert(drawn.len(), Hit::Preview(file, Item::Row(0)));
        drawn.push(Drawn { item: None, lead: false, line: file_head(f), bg: Some(SHADE) });
        let wash = !all_new(rows);
        let folded = folds(rows, &HashSet::new(), r.all_open);
        let pairs = if r.split { self::pairs(rows) } else { vec![] };
        let mut i = 0;
        while i < rows.len() && drawn.len() < (body as usize) * 3 + items.len() {
            if let Some(&(_, b)) = folded.iter().find(|(a, _)| *a == i) {
                previews.insert(drawn.len(), Hit::Preview(file, Item::Fold(i, b)));
                drawn.push(Drawn { item: None, lead: false, line: Line::styled(format!("        ⋯ {} lines", b - i), dim()), bg: None });
                i = b;
                continue;
            }
            // side by side, an added line is drawn on the line it faces
            let paired = facing(&pairs, i);
            if paired.is_some() && rows[i].kind == "add" {
                i += 1;
                continue;
            }
            previews.insert(drawn.len(), Hit::Preview(file, Item::Row(i)));
            if rows[i].kind == "image" {
                drawn.push(Drawn { item: None, lead: false, line: Line::styled(format!("        {}", rows[i].text), dim()), bg: None });
                if let Some(Some(img)) = r.images.get(&f.path) {
                    drawn.extend(in_stream(&f.path, img, dw.saturating_sub(8), 24).into_iter().map(|line| Drawn { item: None, lead: false, line, bg: None }));
                }
                i += 1;
                continue;
            }
            let (line, bg) = if r.split { (split_line(rows, i, &pairs, dw, dw, &lang_of(&f.path)), None) } else { code_line(&rows[i], dw, &lang_of(&f.path), wash) };
            drawn.push(Drawn { item: None, lead: false, line, bg });
            for t in rows[i].threads.iter().chain(paired.into_iter().flat_map(|b| rows[b].threads.iter())) {
                if let Some(f) = r.finding(t) {
                    previews.insert(drawn.len(), Hit::Preview(file, Item::Finding(t.clone())));
                    drawn.push(Drawn { item: None, lead: false, line: finding_line(f, dw), bg: None });
                }
            }
            i += 1;
        }
    }
    let first = drawn.iter().position(|d| d.item == Some(r.at) && d.lead).unwrap_or(0);
    // the item in hand and what opens under it kept in sight
    let last = drawn.iter().rposition(|d| d.item == Some(r.at)).unwrap_or(first);
    let span = last - first + 1;
    let top = if span >= body as usize { first } else { first.saturating_sub((body as usize).saturating_sub(span) / 2) };
    let top = top.min(drawn.len().saturating_sub(body as usize));
    for (n, d) in drawn.into_iter().enumerate().skip(top).take(body as usize) {
        let y = top_y + (n - top) as u16;
        let chosen = d.item.is_some_and(|k| r.anchor.is_some_and(|x| (x.min(r.at)..=x.max(r.at)).contains(&k)));
        let mut style = d.bg.map_or(Style::new(), |c| Style::new().bg(c));
        if d.item == Some(r.at) && d.lead && r.side == Side::Diff {
            style = lit;
        } else if chosen && d.lead {
            style = Style::new().bg(Color::Indexed(236));
        }
        frame.render_widget(Paragraph::new(d.line).style(style), Rect { x: 0, y, width: reviews, height: 1 });
        if let Some(k) = d.item {
            hits.push((Rect { x: 0, y, width: reviews, height: 1 }, Hit::Item(k)));
        } else if let Some(hit) = previews.remove(&n) {
            hits.push((Rect { x: 0, y, width: reviews, height: 1 }, hit));
        }
    }
    // the file's whole length down the right edge, as Xcode's: where its changes (and findings) are
    if !r.browse && r.rows.len() > body as usize {
        let n = r.rows.len();
        for y in 0..body as usize {
            let part = &r.rows[y * n / body as usize..((y + 1) * n / body as usize).max(y * n / body as usize + 1).min(n)];
            let colour = if part.iter().any(|x| !x.threads.is_empty()) {
                Some(Color::Yellow)
            } else if part.iter().any(|x| x.kind == "del") {
                Some(Color::Red)
            } else if part.iter().any(|x| x.kind == "add") && !wash_all {
                Some(Color::Green)
            } else {
                None
            };
            if let Some(c) = colour {
                frame.render_widget(Paragraph::new(Span::styled("▐", Style::new().fg(c))), Rect { x: reviews.saturating_sub(1), y: top_y + y as u16, width: 1, height: 1 });
            }
        }
    }
    // the files, at the right; with no room for them there, the list or issues laid over the diff
    let alone = tw == 0 && (r.issues || r.tree_over) && r.side == Side::Files && !picture;
    if tw > 0 || alone {
        let (tx, tw, h) = if alone { (0, w, h.saturating_sub(1)) } else { (reviews + 1, tw, h) };
        if alone {
            frame.render_widget(ratatui::widgets::Clear, area);
            hits.clear();
        } else {
            for y in 0..h { put(frame, reviews, y, 1, Line::styled("│", dim())); }
        }
        let built = if r.issues { filetree::Tree::default() } else { r.tree() };
        let filtering = r.filtering || !r.filter.is_empty();
        // Panel header row 0: file count (+ / -) at left; read count & open comments at right.
        let head = if r.issues {
            let (on, off) = (Style::new().bold(), dim());
            Line::from(vec![
                Span::styled(files(r.files.len()), off),
                Span::styled(" · ", dim()),
                Span::styled(format!("{} issues", r.findings.len()), on),
                Span::styled("  I", dim()),
            ])
        } else if r.browse {
            Line::from(vec![Span::styled(files(built.total), Style::new().bold())])
        } else {
            let mut spans = vec![Span::styled(
                if filtering { format!("{} of {} files", built.matched, built.total) } else { files(built.total) },
                Style::new().bold(),
            )];
            if built.added > 0 {
                spans.push(Span::styled(format!("  +{}", built.added), Style::new().fg(Color::Green)));
            }
            if built.removed > 0 {
                spans.push(Span::styled(format!(" \u{2212}{}", built.removed), Style::new().fg(Color::Red)));
            }
            Line::from(spans)
        };
        let right_head = if !r.issues && !r.browse && !filtering {
            let mut rs = vec![Span::styled(format!("{} read", built.read), dim())];
            if built.comments > 0 {
                rs.push(Span::styled(format!("  ◆{}", built.comments), Style::new().fg(Color::Yellow)));
            }
            Line::from(rs)
        } else {
            Line::default()
        };
        let hw = tw.saturating_sub(1);
        let rw = right_head.width() as u16;
        let show_rh = rw > 0 && head.width() as u16 + 2 + rw <= hw;
        put(frame, tx + 1, 0, if show_rh { hw.saturating_sub(rw + 1) } else { hw }, head);
        if show_rh {
            put(frame, tx + tw - rw, 0, rw, right_head);
        }

        // Panel header row 1: filter line (and "all in <prefix>" at right when there is one).
        let show_meta_row = !r.issues && h > 5;
        let list_y = if show_meta_row {
            let filter_spans = if filtering {
                let cursor = if r.filtering { "▍" } else { "" };
                let style = if r.filtering { Style::new().fg(Color::Yellow) } else { Style::new() };
                vec![Span::styled("⌕ ", style), Span::styled(format!("{}{cursor}", r.filter), style)]
            } else {
                vec![Span::styled("⌕ filter", dim())]
            };
            let right_meta = if filtering {
                Line::from(vec![Span::styled("Esc", Style::new().fg(Color::Cyan).bold()), Span::styled(" clear", dim())])
            } else if !built.prefix.is_empty() {
                Line::styled(format!("all in {}", built.prefix), dim())
            } else {
                Line::default()
            };
            let rmw = right_meta.width() as u16;
            let f_line = Line::from(filter_spans);
            let show_rm = rmw > 0 && f_line.width() as u16 + 2 + rmw <= hw;
            put(frame, tx + 1, 1, if show_rm { hw.saturating_sub(rmw + 1) } else { hw }, f_line);
            if show_rm {
                put(frame, tx + tw - rmw, 1, rmw, right_meta);
            }
            RULE + 2
        } else {
            RULE + 1
        };
        if r.issues {
            let list = r.issue_list();
            let tb = h.saturating_sub(3) as usize;
            let top = r.issue_at.saturating_sub(tb / 4).min(list.len().saturating_sub(tb / 2));
            let inner = tw.saturating_sub(2) as usize;
            let mut y = list_y;
            if list.is_empty() {
                put(frame, tx + 1, y, tw - 1, Line::styled("no issues", dim()));
            }
            // in trays (waiting for you, going out, just you, done), each a head, then each issue two rows:
            // who it is from or for, its type and where, then its first words
            let mut tray = usize::MAX;
            for (k, f) in list.iter().enumerate().skip(top) {
                if f.tray_at() != tray {
                    tray = f.tray_at();
                    if y + 3 >= h {
                        break;
                    }
                    let n = list.iter().filter(|g| g.tray_at() == tray).count();
                    let name = ["waiting for you", "going out", "just you", "done"][tray];
                    if y > list_y {
                        y += 1;
                    }
                    put(frame, tx + 1, y, tw - 1, Line::from(vec![Span::styled(name, Style::new().bold()), Span::styled(format!("  {n}"), Style::new().fg(if tray == 0 { Color::Yellow } else { Color::DarkGray }))]));
                    y += 1;
                }
                if y + 1 >= h {
                    break;
                }
                let c = kind_colour(&f.kind);
                let open = f.state == "open";
                let kind = if f.outdated.is_some() { "outdated" } else if f.kind.is_empty() { "note" } else { f.kind.as_str() };
                let name = f.file.rsplit('/').next().unwrap_or(&f.file);
                // waiting for you: who from; going out: who for (posted or not, for GitHub); else the type's dot
                let who = match f.tray_at() {
                    0 => f.sender.as_str(),
                    1 => f.to.as_str(),
                    _ => "",
                };
                let lead = if f.outdated.is_some() { Span::styled("? ", dim()) }
                    else if who.is_empty() { Span::styled(if open { "● " } else { "✓ " }, Style::new().fg(if open { c } else { Color::Green })) } else { Span::styled(format!("{}{} {who}  ", if f.tray_at() == 1 { "→ " } else { "" }, sign(who)), Style::new().fg(who_colour(who))) };
                let lw = lead.width();
                let mut spans = vec![lead, Span::styled(kind.to_string(), if open { Style::new().fg(c) } else { dim() })];
                let posted = f.tray_at() == 1 && f.to.as_str() == "github" && !f.remote;
                let tail = if posted { "  not posted" } else { "" };
                spans.push(Span::styled(format!("  {}", cut(&format!("{name}:{}", f.line), inner.saturating_sub(4 + lw + kind.len() + tail.len()))), dim()));
                spans.push(Span::styled(tail, Style::new().fg(Color::Yellow)));
                let mut first = Line::from(spans);
                let mut second = Line::styled(format!("  {}", cut(&f.first.replace('\n', " "), inner.saturating_sub(2))), if open { Style::new() } else { dim() });
                if k == r.issue_at {
                    let lit = if r.side == Side::Files { Style::new().bg(Color::Indexed(238)) } else { Style::new().bg(Color::Indexed(236)) };
                    first = first.style(lit);
                    second = second.style(lit);
                }
                put(frame, tx + 1, y, tw - 1, first);
                put(frame, tx + 1, y + 1, tw - 1, second);
                y += 2;
            }
        }
        let rows = if r.issues { vec![] } else { built.rows };
        let held = here(&rows, r);
        let inner = tw.saturating_sub(1) as usize;
        let layout = TreeLayout::new(&rows, inner, &r.filter, r.browse);
        // Reserve a foot for the selected row when its name was cut; wrap long names whole.
        let held_entry = rows.get(held);
        let held_cut = held_entry.is_some_and(|e| {
            let f = e.file.and_then(|i| r.files.get(i));
            let kind = f.map_or(filetree::Kind::Modified, |f| filetree::Kind::from_letter(&f.status));
            tree_row(e, kind, f.is_some_and(|f| f.read), &layout, true, r.side == Side::Files).1
        });
        let foot_name_lines = if !r.issues && held_cut {
            held_entry.map(|e| wrap_name(&e.name, inner)).unwrap_or_default()
        } else {
            vec![]
        };
        let hint_rows = u16::from(!r.issues && h > list_y + 1);
        let foot_rows = if !foot_name_lines.is_empty() && h > list_y + hint_rows + 3 {
            (2 + foot_name_lines.len() as u16).min(h.saturating_sub(list_y + hint_rows + 1))
        } else {
            0
        };
        let tb = h.saturating_sub(list_y + foot_rows + hint_rows) as usize;
        // under each file, its stops on the reading path with their why
        let mut list: Vec<(usize, Option<usize>)> = Vec::new();
        for (k, e) in rows.iter().enumerate() {
            list.push((k, None));
            if e.file.is_some() && !r.browse {
                list.extend(r.path.iter().enumerate().filter(|(_, s)| s.file == e.path).map(|(i, _)| (k, Some(i))));
            }
        }
        // the stop's row is kept in sight only while the keys are elsewhere: in the list it is the file under them
        let held_line = list.iter().position(|&(k, s)| k == held && s.is_some() && s == r.stop && r.side != Side::Files)
            .unwrap_or_else(|| list.iter().position(|&(k, _)| k == held).unwrap_or(0));
        let ttop = held_line.saturating_sub(tb / 2).min(list.len().saturating_sub(tb));
        for (n, &(k, stop)) in list.iter().enumerate().skip(ttop).take(tb) {
            let e = &rows[k];
            let y = list_y + (n - ttop) as u16;
            if let Some((i, st)) = stop.and_then(|i| Some((i, r.path.get(i)?))) {
                let on = r.stop == Some(i);
                let pad = 2 + if inner < 40 { 1 } else { 2 } * e.depth;
                let why = if st.why.trim().is_empty() { format!("line {}", st.line) } else { st.why.replace('\n', " ") };
                let why = cut(&why, inner.saturating_sub(pad + 2));
                put(frame, tx + 1, y, tw.saturating_sub(1), Line::from(vec![
                    Span::styled(format!("{:pad$}{}", "", if on { "› " } else { "  " }), Style::new().fg(Color::Yellow)),
                    Span::styled(why, if on { Style::new().bold() } else { dim() }),
                ]));
                hits.push((Rect { x: tx, y, width: tw, height: 1 }, Hit::Stop(i)));
                continue;
            }
            let f = e.file.and_then(|i| r.files.get(i));
            let kind = f.map_or(filetree::Kind::Modified, |f| filetree::Kind::from_letter(&f.status));
            let selected = k == held;
            let (line, _) = tree_row(e, kind, f.is_some_and(|f| f.read), &layout, selected, r.side == Side::Files);
            if selected && r.side == Side::Files {
                put(frame, tx, y, 1, Line::styled("▌", Style::new().fg(crate::view::accent()).bg(TREE_SELECTED)));
            }
            put(frame, tx + 1, y, tw.saturating_sub(1), line);
            hits.push((Rect { x: tx, y, width: tw, height: 1 }, Hit::Tree(k)));
        }
        if foot_rows >= 3 && let Some(e) = held_entry {
            let fy = h.saturating_sub(hint_rows + foot_rows);
            put(frame, tx + 1, fy, tw.saturating_sub(1), Line::styled("─".repeat(inner), dim()));
            let max_name_rows = (foot_rows as usize).saturating_sub(2);
            for (ni, nl) in foot_name_lines.iter().take(max_name_rows).enumerate() {
                put(frame, tx + 1, fy + 1 + ni as u16, tw.saturating_sub(1), Line::styled(nl.clone(), Style::new().fg(Color::Indexed(255)).bold()));
            }
            let mut detail = Vec::new();
            if e.added > 0 { detail.push(Span::styled(format!("+{}", e.added), Style::new().fg(Color::Green))); }
            if e.removed > 0 {
                if !detail.is_empty() { detail.push(Span::raw(" ")); }
                detail.push(Span::styled(format!("\u{2212}{}", e.removed), Style::new().fg(Color::Red)));
            }
            let rel = e.path.strip_prefix(&built.prefix).unwrap_or(&e.path);
            let parent = rel.rsplit_once('/').map_or("", |(p, _)| p);
            if !parent.is_empty() {
                if !detail.is_empty() { detail.push(Span::raw("  ")); }
                detail.push(Span::styled(cut(parent, inner.saturating_sub(Line::from(detail.clone()).width())), dim()));
            }
            put(frame, tx + 1, fy + foot_rows - 1, tw.saturating_sub(1), Line::from(detail));
        }
        if hint_rows == 1 {
            let hy = h.saturating_sub(1);
            let hint = if r.filtering {
                Line::from(vec![
                    Span::styled("↑↓", Style::new().fg(Color::Cyan).bold()), Span::styled(" select  ", dim()),
                    Span::styled("Enter", Style::new().fg(Color::Cyan).bold()), Span::styled(" open  ", dim()),
                    Span::styled("Esc", Style::new().fg(Color::Cyan).bold()), Span::styled(" clear", dim()),
                ])
            } else {
                Line::from(vec![
                    Span::styled("←→", Style::new().fg(Color::Cyan).bold()), Span::styled(" fold  ", dim()),
                    Span::styled("z", Style::new().fg(Color::Cyan).bold()), Span::styled(" all  ", dim()),
                    Span::styled("/", Style::new().fg(Color::Cyan).bold()), Span::styled(" filter", dim()),
                ])
            };
            let below = list.len().saturating_sub(ttop + tb);
            let more = if below > 0 { Line::styled(format!("{below} more ↓"), dim()) } else { Line::default() };
            let mw = more.width() as u16;
            let show_more = mw > 0 && hint.width() as u16 + 2 + mw <= tw.saturating_sub(1);
            put(frame, tx + 1, hy, if show_more { tw.saturating_sub(1 + mw + 1) } else { tw.saturating_sub(1) }, hint);
            if show_more {
                put(frame, tx + tw - mw, hy, mw, more);
            }
        }
    }
    // the foot: what was done, else the hints (`t files` / `t hide files` kept at every width)
    let foot = r.foot();
    let hint_w = if alone { w } else { reviews };
    let foot_avail = hint_w.saturating_sub(MARGIN * 2);
    if !foot.is_empty() {
        put(frame, MARGIN, h.saturating_sub(1), foot_avail, Line::styled(foot, dim()));
    } else if !picture && h > 1 {
        put(frame, MARGIN, h.saturating_sub(1), foot_avail, diff_hint(foot_avail as usize, r.browse, tw > 0 || (alone && r.tree_over)));
    }
    // the walk's map: named reading parts (with the active part's stops and their why), else flat stops
    if let Some(at) = r.map {
        let pw = (w * 3 / 4).max(40).min(w);
        let px = (w - pw) / 2;
        let inner = pw.saturating_sub(4) as usize;
        let mut lines: Vec<(Option<Hit>, bool, Line)> = Vec::new();
        let title = if parts.is_empty() {
            let mut part = String::new();
            for (k, st) in r.path.iter().enumerate() {
                if st.part != part {
                    part = st.part.clone();
                    lines.push((None, false, Line::styled(cut(&format!(" {part}"), inner), Style::new().fg(Color::Blue).bold())));
                }
                let read = r.files.iter().any(|f| f.path == st.file && f.read);
                lines.push((Some(Hit::Stop(k)), k == at, Line::from(vec![Span::styled(if read { "   ✓ " } else { "   • " }, Style::new().fg(if read { Color::Green } else { Color::DarkGray })), Span::raw(cut(&st.why, inner.saturating_sub(28))), Span::styled(cut(&format!("  {}", st.where_()), 24), dim())])));
            }
            format!(" the walk · {} stops · enter goes ", r.path.len())
        } else {
            for (pi, p) in parts.iter().enumerate() {
                let on = pi == at;
                lines.push((Some(Hit::Part(pi)), on, part_row_line(pi, p, inner, on)));
                if on {
                    for (k, st) in r.path.iter().enumerate().filter(|(_, s)| p.files.iter().any(|&i| r.files[i].path == s.file)) {
                        let read = r.files.iter().any(|f| f.path == st.file && f.read);
                        let tail = format!("  {}", st.where_());
                        let room = inner.saturating_sub(6 + tail.chars().count());
                        lines.push((Some(Hit::Stop(k)), false, Line::from(vec![
                            Span::styled(if read { "   ✓ " } else { "   • " }, Style::new().fg(if read { Color::Green } else { Color::DarkGray })),
                            Span::raw(cut(&st.why, room)),
                            Span::styled(cut(&tail, inner.saturating_sub(5)), dim()),
                        ])));
                    }
                }
            }
            format!(" Reading order · {} parts · enter opens ", parts.len())
        };
        let ph = (lines.len() as u16 + 3).min(h.saturating_sub(4)).max(3);
        let py = h.saturating_sub(ph) / 2;
        frame.render_widget(ratatui::widgets::Clear, Rect { x: px, y: py, width: pw, height: ph });
        frame.render_widget(ratatui::widgets::Block::bordered().title(cut(&title, pw.saturating_sub(2) as usize)), Rect { x: px, y: py, width: pw, height: ph });
        let held = lines.iter().position(|(_, on, _)| *on).unwrap_or(0);
        let room = ph.saturating_sub(2) as usize;
        let top = held.saturating_sub(room / 2).min(lines.len().saturating_sub(room));
        for (n, (hit, on, l)) in lines.into_iter().enumerate().skip(top).take(room) {
            let y = py + 1 + (n - top) as u16;
            let l = if on { l.style(lit) } else { l };
            if let Some(h) = hit {
                hits.push((Rect { x: px + 1, y, width: pw.saturating_sub(2), height: 1 }, h));
            }
            put(frame, px + 2, y, pw.saturating_sub(4), l);
        }
    }
    // what to review, or who should give it a first pass
    if let Some((all, at)) = &r.picking {
        let pw = (w * 2 / 3).max(40).min(w);
        let px = (w - pw) / 2;
        let ph = (all.len() as u16 + 3).min(h.saturating_sub(4));
        let py = (h.saturating_sub(ph)) / 2;
        frame.render_widget(ratatui::widgets::Clear, Rect { x: px, y: py, width: pw, height: ph });
        let block = ratatui::widgets::Block::bordered();
        let block = match all {
            Choices::Reviews(_) => block.title(" review what "),
            Choices::Agents(_) => block.title(" first pass · choose agent ").title_bottom(" ↑↓ choose · Enter start · Esc cancel "),
        };
        frame.render_widget(block, Rect { x: px, y: py, width: pw, height: ph });
        hits.clear();
        let room = ph.saturating_sub(2) as usize;
        let top = at.saturating_sub(room / 2).min(all.len().saturating_sub(room));
        for k in top..all.len().min(top + room) {
            let y = py + 1 + (k - top) as u16;
            hits.push((Rect { x: px + 1, y, width: pw - 2, height: 1 }, Hit::Pick(k)));
            let mut l = match all {
                Choices::Reviews(reviews) => {
                    let t = &reviews[k];
                    let kind = if t.slug.is_empty() && t.pr.is_some() { "pr · new" } else { t.kind.as_str() };
                    Line::from(vec![Span::styled(format!("{kind:<9}"), dim()), Span::raw(cut(&t.label, pw as usize - 14))])
                }
                Choices::Agents(agents) => Line::from(vec![crate::view::agent_mark(&agents[k]), Span::raw(format!("  {}", agents[k]))]),
            };
            if k == *at {
                l = l.style(lit);
            }
            put(frame, px + 2, y, pw - 4, l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_id_comes_from_the_picture_so_two_mallees_agree() {
        let you = image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]));
        let codex = image::RgbaImage::from_pixel(4, 4, image::Rgba([90, 80, 200, 255]));
        assert_eq!(picture_id(&you, 2, 1), picture_id(&you.clone(), 2, 1));
        assert_ne!(picture_id(&you, 2, 1), picture_id(&codex, 2, 1));
        assert!((1..=0xff_ffff).contains(&picture_id(&you, 2, 1)));
    }

    #[test]
    fn mallee_badge_has_a_transparent_ground_and_leaves_on_stems() {
        let img = logo("mallee").unwrap();
        assert_eq!(img.dimensions(), (76, 76));
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert!(img.rows().take(25).flatten().any(|p| p[3] > 0 && p[1] > p[0]));
        assert!(img.rows().skip(48).flatten().any(|p| p[3] > 0 && p[0] > p[1]));
    }

    #[test]
    fn kittys_escape_goes_through_tmux_wrapped_each_esc_doubled() {
        assert_eq!(for_tmux("\x1b_Gi=1;AAAA\x1b\\"), "\x1bPtmux;\x1b\x1b_Gi=1;AAAA\x1b\x1b\\\x1b\\");
    }

    #[test]
    fn checkout_files_keeps_git_paths_literal() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(Command::new("git").args(["init", "-q"]).current_dir(root).status().unwrap().success());
        std::fs::write(root.join("old.rs"), "").unwrap();
        assert!(Command::new("git").args(["add", "old.rs"]).current_dir(root).status().unwrap().success());
        std::fs::rename(root.join("old.rs"), root.join("茶.rs")).unwrap();
        std::fs::write(root.join("two\nlines"), "").unwrap();
        let paths: Vec<_> = checkout_files(root).unwrap().into_iter().map(|f| f.path).collect();
        assert_eq!(paths, ["two\nlines", "茶.rs"]);
    }

    #[test]
    fn draw_handles_a_one_column_area_outside_the_overview() {
        let mut r = Review::new(PathBuf::from("."), "worktree");
        r.label = "working tree".into();
        r.files = vec![File { path: "src/main.rs".into(), ..Default::default() }];
        for (cols, rows) in [(1, 10), (2, 10), (1, 1)] {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows)).unwrap();
            term.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        }
    }

    #[test]
    fn files_are_a_tree_folders_first_and_fold() {
        let f = |p: &str| filetree::Item { path: p.into(), ..Default::default() };
        let files = vec![f("README.md"), f("src/a.rs"), f("src/ui/b.rs"), f("tests/c.rs")];
        let line = |e: &Entry| format!("{}{}", "  ".repeat(e.depth), e.name);
        let t: Vec<String> = filetree::build(&files, &Default::default(), "").rows.iter().map(line).collect();
        assert_eq!(t, ["src", "  ui", "    b.rs", "  a.rs", "tests", "  c.rs", "README.md"]);
        let shut: std::collections::HashSet<String> = ["src".to_string()].into();
        let t: Vec<String> = filetree::build(&files, &shut, "").rows.iter().map(line).collect();
        assert_eq!(t, ["src", "tests", "  c.rs", "README.md"]);
        // a folder holding one folder is one line; the filter keeps the files with its words
        let t: Vec<String> = filetree::build(&files, &Default::default(), "B.RS").rows.iter().map(line).collect();
        assert_eq!(t, ["src/ui", "  b.rs"]);
        let deep = [f("testdata/mallee/a.go"), f("testdata/mallee/b.go")];
        let built = filetree::build(&deep, &Default::default(), "");
        assert_eq!(built.prefix, "testdata/mallee/");
        let t: Vec<String> = built.rows.iter().map(line).collect();
        assert_eq!(t, ["a.go", "b.go"]);
    }

    #[test]
    fn a_path_lays_the_files_out_in_its_order() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = ["README.md", "src/a.rs", "src/ui/b.rs", "tests/c.rs"].map(|p| File { path: p.into(), ..Default::default() }).to_vec();
        r.file = 0;
        let stop = |f: &str| Stop { file: f.into(), ..Default::default() };
        r.path = vec![stop("tests/c.rs"), stop("src/a.rs"), stop("tests/c.rs")];
        r.lay_out();
        // the path's files by their first stop, then the rest by folder; the file in hand held
        let names: Vec<&str> = r.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, ["tests/c.rs", "src/a.rs", "src/ui/b.rs", "README.md"]);
        assert_eq!(r.files[r.file].path, "README.md");
        // the tree is always grouped by folder, while r.files keeps reading order and indices point to it
        let shut: std::collections::HashSet<String> = ["src".to_string()].into();
        r.folded = shut;
        let rows = r.tree().rows;
        assert_eq!(rows.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["src", "tests", "c.rs", "README.md"]);
        assert_eq!(rows[2].file, Some(0));
        assert_eq!(rows[3].file, Some(3));
        // opened on the overview, nothing read: the first file to read is in hand
        r.home = true;
        r.lay_out();
        assert_eq!(r.files[r.file].path, "tests/c.rs");
    }

    #[test]
    fn j_k_keep_reading_order_and_folded_folder_lights_instead() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = ["README.md", "src/a.rs", "src/ui/b.rs", "tests/c.rs"].map(|p| File { path: p.into(), ..Default::default() }).to_vec();
        r.path = [Stop { file: "tests/c.rs".into(), ..Default::default() }, Stop { file: "src/a.rs".into(), ..Default::default() }].to_vec();
        r.home = true;
        r.lay_out();
        r.home = false;
        r.side = Side::Diff;
        let expected = ["tests/c.rs", "src/a.rs", "src/ui/b.rs", "README.md"];
        assert_eq!(r.files[r.file].path, expected[0]);
        for want in &expected[1..] {
            r.key(KeyCode::Char('J').into());
            assert_eq!(r.files[r.file].path, *want);
        }
        r.key(KeyCode::Char('K').into());
        assert_eq!(r.files[r.file].path, expected[2]);
        // Folding src keeps the file in view, lights the folded folder row, and never unfolds by itself.
        r.folded.insert("src".into());
        let rows = r.tree().rows;
        let lit = here(&rows, &r);
        assert_eq!(rows[lit].path, "src");
        assert!(rows[lit].folded);
        assert!(r.folded.contains("src"));
    }

    #[test]
    fn tree_at_80_and_36_columns_never_cuts_left_or_overflows() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = (0..103).map(|i| {
            let folder = if i < 52 { "packages/alpha" } else { "packages/beta" };
            File {
                path: format!("{folder}/VeryLongComponentNameForWrappingCheck_{i:03}.tsx"),
                status: ["A", "M", "D"][i % 3].into(),
                added: (i as u64 + 1) * 3,
                removed: i as u64,
                threads: if i % 20 == 0 { 1 } else { 0 },
                read: i % 7 == 0,
                ..Default::default()
            }
        }).collect();
        let built = r.tree();
        assert_eq!(built.prefix, "packages/");
        assert_eq!(built.total, 103);
        for width in [80usize, 36usize] {
            let layout = TreeLayout::new(&built.rows, width, "", false);
            for (k, e) in built.rows.iter().enumerate() {
                let f = e.file.and_then(|i| r.files.get(i));
                let kind = f.map_or(filetree::Kind::Modified, |f| filetree::Kind::from_letter(&f.status));
                let (line, _) = tree_row(e, kind, f.is_some_and(|f| f.read), &layout, k == 3, true);
                assert!(line.width() <= width, "row width {} > {width}: {}", line.width(), line);
                let text = line.to_string();
                let body = text.trim_start();
                assert!(!body.starts_with('…'), "name cut from the left at {width}: {text:?}");
                if let Some(i) = e.file && text.contains('…') {
                    // beside a finding's mark at 36 columns five letters stay before the …, and the name's end after it
                    let start = r.files[i].path.rsplit('/').next().unwrap().chars().take(5).collect::<String>();
                    assert!(text.contains(&start), "expected prefix {start:?} in {text:?}");
                }
            }
        }
    }

    #[test]
    fn file_name_lines_up_with_folder_name_and_counts_end_together() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = vec![
            File { path: "src/alpha.rs".into(), status: "M".into(), added: 12, removed: 3, read: false, ..Default::default() },
            File { path: "src/beta.rs".into(), status: "A".into(), added: 5, removed: 100, read: true, ..Default::default() },
            File { path: "src/sub/gamma.rs".into(), status: "D".into(), added: 1000, removed: 9, read: false, ..Default::default() },
            File { path: "README.md".into(), status: "M".into(), added: 1, removed: 20, read: false, ..Default::default() },
        ];
        let rows = r.tree().rows;
        let wide = TreeLayout::new(&rows, 60, "", false);
        assert_eq!(wide.del_w, 4, "−100 is 4 columns, not 6 bytes");
        assert_eq!(wide.add_w, 5, "+1017 is 5 columns");
        let draw_one = |name: &str, layout: &TreeLayout<'_>, selected: bool| {
            let e = rows.iter().find(|e| e.name == name).unwrap();
            let f = e.file.and_then(|i| r.files.get(i));
            let kind = f.map_or(filetree::Kind::Modified, |f| filetree::Kind::from_letter(&f.status));
            tree_row(e, kind, f.is_some_and(|f| f.read), layout, selected, true).0
        };
        let col_of = |line: &Line<'_>, needle: &str| {
            let s = line.to_string();
            let byte = s.find(needle).unwrap();
            Span::raw(&s[..byte]).width()
        };
        let end_of = |line: &Line<'_>, needle: &str| {
            let s = line.to_string();
            let byte = s.rfind(needle).unwrap();
            Span::raw(&s[..byte + needle.len()]).width()
        };
        // Wide: a file's name begins under its parent folder's name.
        assert_eq!(col_of(&draw_one("alpha.rs", &wide, false), "alpha.rs"), col_of(&draw_one("src", &wide, false), "src"));
        assert_eq!(col_of(&draw_one("gamma.rs", &wide, false), "gamma.rs"), col_of(&draw_one("sub", &wide, false), "sub"));
        // Narrow: a file's name begins one column before its parent folder's name.
        let narrow = TreeLayout::new(&rows, 36, "", false);
        assert_eq!(col_of(&draw_one("alpha.rs", &narrow, false), "alpha.rs") + 1, col_of(&draw_one("src", &narrow, false), "src"));
        // + and − columns end at the exact same column on every row.
        let add_ends: Vec<usize> = rows.iter().filter(|e| e.added > 0).map(|e| {
            let f = e.file.and_then(|i| r.files.get(i));
            let kind = f.map_or(filetree::Kind::Modified, |f| filetree::Kind::from_letter(&f.status));
            let line = tree_row(e, kind, f.is_some_and(|f| f.read), &wide, false, true).0;
            end_of(&line, &format!("+{}", e.added))
        }).collect();
        let del_ends: Vec<usize> = rows.iter().filter(|e| e.removed > 0).map(|e| {
            let f = e.file.and_then(|i| r.files.get(i));
            let kind = f.map_or(filetree::Kind::Modified, |f| filetree::Kind::from_letter(&f.status));
            let line = tree_row(e, kind, f.is_some_and(|f| f.read), &wide, false, true).0;
            end_of(&line, &format!("\u{2212}{}", e.removed))
        }).collect();
        assert!(add_ends.windows(2).all(|w| w[0] == w[1]), "{add_ends:?}");
        assert!(del_ends.windows(2).all(|w| w[0] == w[1]), "{del_ends:?}");
        // Read file is dim as a whole (letter, name, counts) unless selected.
        let beta_dim = draw_one("beta.rs", &wide, false);
        assert_eq!(beta_dim.spans[0].style.fg, Some(Color::DarkGray));
        assert!(beta_dim.spans.iter().filter(|s| s.content.contains("+5") || s.content.contains("−100")).all(|s| s.style.fg == Some(Color::DarkGray)));
        let beta_sel = draw_one("beta.rs", &wide, true);
        assert_eq!(beta_sel.spans[0].style.fg, Some(Color::Green));
        assert!(beta_sel.spans.iter().filter(|s| s.content.contains("+5")).all(|s| s.style.fg == Some(Color::Green)));
        assert!(beta_sel.spans.iter().filter(|s| s.content.contains("−100")).all(|s| s.style.fg == Some(Color::Red)));
    }

    #[test]
    fn z_folds_and_unfolds_all_folders_in_files_pane() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = ["src/a.rs", "src/ui/b.rs", "tests/c.rs"].map(|p| File { path: p.into(), ..Default::default() }).to_vec();
        r.home = false;
        r.side = Side::Files;
        r.key(KeyCode::Char('z').into());
        assert!(!r.folded.is_empty());
        assert!(r.tree().rows.iter().filter(|e| e.file.is_none()).all(|e| e.folded));
        r.key(KeyCode::Char('z').into());
        assert!(r.folded.is_empty());
    }

    #[test]
    fn a_comment_for_the_agent_is_one_it_can_be_handed() {
        let mut r = Review::new(PathBuf::new(), "w");
        assert_eq!(TYPES[r.kind_said()], "suggestion");
        // for you: its own type, from its words
        r.to = 1;
        assert_eq!(TYPES[r.kind_said()], "");
        // chosen: as chosen
        r.kind = 1;
        assert_eq!(TYPES[r.kind_said()], "issue");
    }

    #[test]
    fn what_to_review_is_shown_over_an_empty_overview() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.home = true;
        r.note = "finding what there is to review…".into();
        r.done_tx.send(Done::Picked(vec![Target { slug: String::new(), open: None, pr: None, label: "main..abc".into(), kind: "branch".into() }])).unwrap();
        r.poll();
        assert!(r.note.is_empty());
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 20)).unwrap();
        t.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        let shown: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(shown.contains("main..abc"), "{shown}");
    }

    #[test]
    fn changed_code_keeps_the_unposted_comment_for_retargeting() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.rs"), "new line\nnormalize()\n").unwrap();
        let mut r = Review::new(dir.path().into(), "worktree");
        r.checkout = dir.path().into();
        r.files = vec![File { path: "a.rs".into(), ..Default::default() }];
        r.rows = vec![Row { new: Some(1), text: "normalize()".into(), kind: "add".into(), ..Default::default() }];
        r.side = Side::Diff;
        r.writing = Some("Check normalization".into());
        r.key(KeyCode::Enter.into());
        assert!(r.note.contains("File changed") && r.writing.is_none());
        r.key(KeyCode::Char('c').into());
        assert_eq!(r.writing.as_deref(), Some("Check normalization"));
    }

    #[test]
    fn a_finding_whose_line_is_gone_stays_open_where_it_was() {
        let mut r = Review::new(PathBuf::new(), "w");
        let thread = |id: &str, standing: &str, line| mallee_review::Thread { id: id.into(), file: "a.rs".into(), line, state: "detached".into(), standing: standing.into(),
            first: format!("words of {id}"), anchor_text: "  corn();".into(), kind: "issue".into(), ..Default::default() };
        r.findings = [thread("t1", "open", 2), thread("t2", "resolved", 1), thread("t3", "open", 90)].iter().map(Finding::from).collect();
        r.files = vec![File { path: "a.rs".into(), threads: 2, ..Default::default() }];
        r.home = false;
        r.chips = false;
        r.side = Side::Diff;
        let row = |n, text: &str| Row { new: Some(n), kind: "add".into(), text: text.into(), ..Default::default() };
        r.done_tx.send(Done::File("w".into(), "a.rs".into(), Ok(vec![row(1, "one"), row(2, "maize"), row(3, "three")]))).unwrap();
        r.poll();
        // under the row its line had, or the last where the file is shorter now; one settled before is not back
        assert_eq!(r.items(), [Item::Row(0), Item::Row(1), Item::Finding("t1".into()), Item::Row(2), Item::Finding("t3".into())]);
        assert_eq!(r.open_count(), 2);
        r.next_finding(true);
        assert_eq!(r.at, 2);
        r.show_finding("t3").unwrap();
        assert_eq!(r.finding_here().as_deref(), Some("t3"));
        let shown = |r: &Review, w| {
            let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, 24)).unwrap();
            t.draw(|f| draw(r, f, f.area(), true)).unwrap();
            t.backend().to_string()
        };
        let screen = shown(&r, 80);
        assert!(screen.contains("2 open") && screen.contains("words of t1  ") && screen.contains("outdated") && screen.contains("its line was  corn();"), "{screen}");
        // folded to chips where the line has no room for the mark: the code stays whole, the mark under it
        r.chips = true;
        let narrow = shown(&r, 36);
        assert!(narrow.contains("maize") && narrow.contains("◉ outdated · words of t1"), "{narrow}");
        r.chips = false;
        r.show_finding("t2").unwrap();
        assert_eq!(r.finding_here().as_deref(), Some("t2"), "one settled opens from the list");
        // the list, with room beside the diff or none
        for w in [80, 120] {
            shown(&r, w);
            r.key(KeyCode::Char('I').into());
            let screen = shown(&r, w);
            assert!(["going out  2", "done  1", "words of t1", "words of t3"].iter().all(|s| screen.contains(s)), "{screen}");
            assert_eq!(screen.contains("maize"), w == 120, "{screen}");
            r.issue_at = 0;
            r.key(KeyCode::Enter.into());
            assert_eq!((r.side, r.finding_here().as_deref()), (Side::Diff, Some("t1")));
            assert!(shown(&r, w).contains("maize"));
            if w == 80 {
                r.key(KeyCode::Char('I').into());
                assert!(r.side == Side::Diff && !r.issues, "the list put away gives the diff its keys");
            }
        }
    }

    #[test]
    fn a_number_begins_a_comment_and_alone_is_its_quick_words() {
        let mut r = Review::new(PathBuf::new(), "worktree");
        r.files = vec![File { path: "a.rs".into(), ..Default::default() }];
        r.rows = vec![Row { new: Some(1), text: "x".into(), kind: "add".into(), ..Default::default() }];
        r.side = Side::Diff;
        let types = |r: &mut Review, words: &str| for c in words.chars() { r.key(KeyCode::Char(c).into()); };
        types(&mut r, "c3 times is wrong here");
        assert_eq!(r.writing.as_deref(), Some("3 times is wrong here"));
        r.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        types(&mut r, "2");
        assert!(r.paste("0 rows"));
        assert_eq!(r.writing.as_deref(), Some("20 rows"));
        r.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        // alone: its quick words, also once it is said who it is for, and kept they are words as any
        types(&mut r, "3");
        r.key(KeyCode::Tab.into());
        assert_eq!(r.writing.as_deref(), Some(QUICK[2]));
        r.key(KeyCode::Esc.into());
        types(&mut r, "c too");
        assert_eq!(r.writing, Some(format!("{} too", QUICK[2])));
        // a key that is no text keeps them, to type on behind; the hint says so, whole at 80 columns
        for key in [KeyCode::Right, KeyCode::End] {
            r.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
            types(&mut r, "1");
            let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 30)).unwrap();
            t.draw(|f| draw(&r, f, f.area(), true)).unwrap();
            assert!(format!("{}", t.backend()).contains("→ then type on"), "{}", t.backend());
            r.key(key.into());
            types(&mut r, "a typo");
            assert_eq!(r.writing.as_deref(), Some("nit: a typo"));
        }
    }

    #[test]
    fn a_key_with_ctrl_writes_no_letter_in_a_comment() {
        let mut r = Review::new(PathBuf::new(), "worktree");
        r.files = vec![File { path: "a.rs".into(), ..Default::default() }];
        r.rows = vec![Row { new: Some(1), text: "x".into(), kind: "add".into(), ..Default::default() }];
        r.side = Side::Diff;
        r.key(KeyCode::Char('c').into());
        for c in "too much 米 here".chars() { r.key(KeyCode::Char(c).into()); }
        for c in "ralk".chars() { r.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)); }
        r.key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::ALT));
        assert_eq!(r.writing.as_deref(), Some("too much 米 here"));
        let ctrl = |r: &mut Review, c: char| { r.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)); };
        ctrl(&mut r, 'w');
        assert_eq!(r.writing.as_deref(), Some("too much 米 "));
        // a letter typed large is one with Shift
        r.key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT));
        ctrl(&mut r, 'c');
        assert_eq!((r.writing.as_deref(), r.held_comment.as_str()), (None, "too much 米 A"));
        r.key(KeyCode::Char('c').into());
        ctrl(&mut r, 'u');
        assert_eq!(r.writing.as_deref(), Some(""));
    }

    #[test]
    fn a_comment_put_aside_is_offered_until_it_is_gone_on_with_and_is_never_a_reply() {
        let mut r = Review::new(PathBuf::new(), "worktree");
        r.files = vec![File { path: "a.rs".into(), threads: 1, ..Default::default() }];
        r.rows = [1, 2].map(|n| Row { new: Some(n), text: "x".into(), kind: "add".into(), ..Default::default() }).into();
        r.side = Side::Diff;
        r.key(KeyCode::Char('c').into());
        for c in "why".chars() { r.key(KeyCode::Char(c).into()); }
        r.key(KeyCode::Esc.into());
        assert!(r.writing.is_none() && r.foot().contains("Unsent comment on a.rs:1"), "{}", r.foot());
        r.key(KeyCode::Char('j').into());
        assert_eq!(r.unsent().images, ["a.rs:1", "why"]);
        assert!(r.foot().contains("Unsent comment on a.rs:1"), "{}", r.foot());
        r.findings = vec![Finding { id: "t1".into(), file: "a.rs".into(), line: 2, state: "open".into(), ..Default::default() }];
        r.rows[1].threads = vec!["t1".into()];
        r.chips = false;
        r.at = r.items().iter().position(|i| *i == Item::Finding("t1".into())).unwrap();
        r.key(KeyCode::Char('c').into());
        assert_eq!((&r.mode, r.writing.as_deref()), (&Mode::Reply("t1".into()), Some("")));
        // a reply put aside is that finding's, also for a mallee opened later
        for c in "so".chars() { r.key(KeyCode::Char(c).into()); }
        r.key(KeyCode::Esc.into());
        assert!(r.foot().ends_with("1 more"), "{}", r.foot());
        let kept = r.unsent();
        (r.held_comment, r.aside) = (String::new(), vec![]);
        r.offer(&kept);
        assert_eq!(r.unsent(), kept);
        r.key(KeyCode::Char('w').into());
        assert_eq!(r.writing.as_deref(), Some(""));
        r.key(KeyCode::Esc.into());
        r.key(KeyCode::Char('p').into());
        assert_eq!((&r.mode, r.writing.as_deref()), (&Mode::Reply("t1".into()), Some("so")));
        r.key(KeyCode::Esc.into());
        r.at = 0;
        r.key(KeyCode::Char('c').into());
        assert_eq!(r.writing.as_deref(), Some("why"));
        // a change to ask for is not the comment, also for a mallee opened later
        r.key(KeyCode::Esc.into());
        r.key(KeyCode::Char('e').into());
        assert_eq!((&r.mode, r.writing.as_deref()), (&Mode::Ask, Some("")));
        for c in "rename it".chars() { r.key(KeyCode::Char(c).into()); }
        r.key(KeyCode::Esc.into());
        let kept = r.unsent();
        (r.held_comment, r.aside) = (String::new(), vec![]);
        r.offer(&kept);
        assert_eq!(r.unsent(), kept);
        r.key(KeyCode::Char('e').into());
        assert_eq!((&r.mode, r.writing.as_deref()), (&Mode::Ask, Some("rename it")));
        for _ in 0..9 { r.key(KeyCode::Backspace.into()); }
        r.key(KeyCode::Esc.into());
        r.key(KeyCode::Char('c').into());
        assert_eq!((&r.mode, r.writing.as_deref()), (&Mode::Comment, Some("why")));
        // the same words again are not the same comment
        r.put_aside(Mode::Comment, "a\n\nfix");
        r.put_aside(Mode::Comment, "fix");
        assert_eq!(std::mem::take(&mut r.held_comment), "a\n\nfix\n\nfix");
        // no longer wanted: emptied, then Esc
        for _ in 0..3 { r.key(KeyCode::Backspace.into()); }
        r.key(KeyCode::Esc.into());
        assert!(r.foot().contains("Unsent reply on a.rs:2 · press p"), "{}", r.foot());
        // its finding went away: the words are a comment's
        r.findings.clear();
        assert!(r.foot().contains("Unsent comment"), "{}", r.foot());
        r.key(KeyCode::Char('c').into());
        assert_eq!(r.writing.as_deref(), Some("so"));
        // the review does not take it: it is put aside again
        r.slug = "w".into();
        r.key(KeyCode::Enter.into());
        assert!(r.writing.is_none() && r.unsent().images.is_empty());
        r.done_tx.send(Done::Said(Err("locked".into()))).unwrap();
        while r.unsent().images.is_empty() { r.poll(); }
        assert_eq!(r.unsent().images[1], "so");
    }

    #[test]
    fn fetched_rows_show_at_once_and_a_finding_is_landed_on() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = vec![File { path: "a.rs".into(), threads: 1, ..Default::default() }, File { path: "b.rs".into(), threads: 1, ..Default::default() }];
        let row = |th: &[&str]| Row { kind: "add".into(), threads: th.iter().map(|t| t.to_string()).collect(), ..Default::default() };
        // b.rs comes back while a.rs is in hand: kept, not shown
        r.done_tx.send(Done::File("w".into(), "b.rs".into(), Ok(vec![row(&[]), row(&["t2"])]))).unwrap();
        assert!(r.poll());
        assert!(r.rows.is_empty());
        // n to it: shown at once from what was fetched, the line with its finding in hand
        r.next_finding(true);
        assert_eq!((r.file, r.rows.len(), r.at), (1, 2, 1));
        // an answer for another review is not this one's
        r.done_tx.send(Done::File("other".into(), "b.rs".into(), Ok(vec![]))).unwrap();
        r.poll();
        assert_eq!(r.rows.len(), 2);
    }

    #[test]
    fn unchanged_runs_fold_beyond_their_context() {
        let ctx = || Row { kind: "context".into(), ..Default::default() };
        let add = || Row { kind: "add".into(), ..Default::default() };
        // 10 unchanged, a change, 12 unchanged (one with a finding), a change, 2 unchanged
        let mut rows: Vec<Row> = (0..10).map(|_| ctx()).collect();
        rows.push(add());
        rows.extend((0..12).map(|_| ctx()));
        rows[16].threads = vec!["t1".into()];
        rows.push(add());
        rows.extend((0..2).map(|_| ctx()));
        // the top run keeps 3 by the change; in the middle, a finding's row is never folded, and too short a run is kept
        assert_eq!(folds(&rows, &HashSet::new(), false), vec![(0, 7)]);
        let open: HashSet<usize> = [0].into();
        assert_eq!(folds(&rows, &open, false), vec![]);
        assert_eq!(folds(&rows, &HashSet::new(), true), vec![]);
        let mut r = Review::new(PathBuf::new(), "w");
        r.rows = rows;
        let items = r.items();
        assert_eq!(items[0], Item::Fold(0, 7));
        assert_eq!(items[1], Item::Row(7));
        // the fold opened, then folded again from a row in it
        assert!(r.unfold());
        assert_eq!(r.items()[0], Item::Row(0));
        r.at = 2;
        r.refold();
        assert_eq!((r.items()[0].clone(), r.at), (Item::Fold(0, 7), 0));
    }

    #[test]
    fn the_side_list_says_each_stops_why_under_its_file_and_a_click_goes_there() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = vec![File { path: "src/a.rs".into(), ..Default::default() }, File { path: "src/b.rs".into(), ..Default::default() }];
        let st = |file: &str, why: &str| Stop { file: file.into(), line: 1, why: why.into(), ..Default::default() };
        r.path = vec![st("src/a.rs", "the till opens"), st("src/b.rs", "and it closes"), st("src/a.rs", "counted twice")];
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        term.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        let buf = term.backend().buffer().clone();
        let tx = r.rule.get();
        let side: Vec<String> = (0..30).map(|y| (tx..120).map(|x| buf[(x, y)].symbol()).collect()).collect();
        let at = |s: &str| side.iter().position(|l| l.contains(s)).unwrap_or_else(|| panic!("no {s:?} in {side:#?}"));
        assert!(at("a.rs") < at("the till opens") && at("the till opens") < at("counted twice"));
        assert!(at("counted twice") < at("b.rs") && at("b.rs") < at("and it closes"));
        r.tree_over = true;
        r.click(tx + 8, at("counted twice") as u16);
        assert_eq!((r.stop, r.tree_over), (Some(2), false));
    }

    #[test]
    fn the_file_under_the_keys_stays_in_sight_at_a_late_stop() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = vec![File { path: "till.rs".into(), ..Default::default() }];
        r.path = (1..=40).map(|i| Stop { file: "till.rs".into(), line: i, why: format!("why {i}"), ..Default::default() }).collect();
        (r.stop, r.side) = (Some(38), Side::Files);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        term.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        let buf = term.backend().buffer().clone();
        let tx = r.rule.get();
        let side: Vec<String> = (0..30).map(|y| (tx..120).map(|x| buf[(x, y)].symbol()).collect()).collect();
        assert!(side.iter().any(|l| l.contains('▌') && l.contains("till.rs")), "{side:#?}");
    }

    #[test]
    fn the_tour_says_where_it_is_and_ticks_the_stops_passed() {
        let st = |f: &str, why: &str| Stop { file: f.into(), line: 10, old: false, part: "the search".into(), why: why.into() };
        let path: Vec<Stop> = (1..=7).map(|i| st(&format!("src/f{i}.rs"), &format!("why {i}"))).collect();
        let text = |l: &Line| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>();
        let lines = tour_lines(&path, 3, 90);
        let listed: Vec<String> = lines[0..5].iter().map(text).collect();
        assert!(listed[0].contains("✓") && listed[0].contains("why 2"), "{listed:?}");
        assert!(listed[2].contains("›") && listed[2].contains("why 4"), "{listed:?}");
        assert!(!listed[3].contains("✓"));
        assert!(lines.iter().all(|l| l.width() <= 90));
    }

    #[test]
    fn a_stop_waits_for_its_line_while_the_rows_are_from_before() {
        let ctx = |n: u64| Row { kind: "add".into(), new: Some(n), ..Default::default() };
        let mut r = Review::new(PathBuf::new(), "w");
        r.shown_path = "a.rs".into();
        // the rows on hand are an old copy (3 lines): line 18 is not in them yet
        r.rows = (1..=3).map(ctx).collect();
        r.cache.insert("a.rs".into(), (r.rows.clone(), false));
        r.land = Some(Land::Line(18, false));
        r.landing();
        assert_eq!(r.at, 0);
        // the file's rows come: the stop lands on its line
        r.rows = (1..=30).map(ctx).collect();
        r.landing();
        assert_eq!(r.items()[r.at], Item::Row(17));
    }

    #[test]
    fn a_stop_lands_on_its_line_and_chips_fold_findings_away() {
        let ctx = |n: u64| Row { kind: "context".into(), new: Some(n), old: Some(n), ..Default::default() };
        let mut rows: Vec<Row> = (1..=12).map(ctx).collect();
        rows.push(Row { kind: "add".into(), new: Some(13), ..Default::default() });
        rows[1].threads = vec!["t1".into()];
        let mut r = Review::new(PathBuf::new(), "w");
        r.chips = false;
        r.rows = rows;
        // line 5 is folded away (only line 2, with its finding, and 10-12 by the change are kept): the stop opens it
        r.land = Some(Land::Line(5, false));
        r.landing();
        assert_eq!(r.items()[r.at], Item::Row(4));
        // chips: the finding leaves its own line and is held by the line it is on
        assert!(r.items().contains(&Item::Finding("t1".into())));
        r.chips = true;
        assert!(!r.items().contains(&Item::Finding("t1".into())));
        r.at = r.items().iter().position(|i| *i == Item::Row(1)).unwrap();
        assert_eq!(r.finding_here(), Some("t1".into()));
        // p on a chip: the chips unfold, so the reply is written under the finding it answers
        r.side = Side::Diff;
        r.key(KeyEvent::from(KeyCode::Char('p')));
        assert!(!r.chips && r.opened.as_deref() == Some("t1") && r.mode == Mode::Reply("t1".into()));
        // a paste keeps its lines
        assert!(r.paste("one\r\ntwo"));
        assert_eq!(r.writing.as_deref(), Some("one\ntwo"));
        // w then enter with nothing said: not let go, the composer stays and asks why
        r.writing = None;
        r.mode = Mode::Comment;
        r.at = r.items().iter().position(|i| *i == Item::Finding("t1".into())).unwrap();
        r.key(KeyEvent::from(KeyCode::Char('w')));
        r.key(KeyEvent::from(KeyCode::Enter));
        assert!(r.mode == Mode::WontFix("t1".into()) && r.writing.as_deref() == Some(""));
    }

    #[test]
    fn issues_list_open_ones_first_and_enter_goes_to_one() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = vec![File { path: "a.rs".into(), ..Default::default() }, File { path: "b.rs".into(), ..Default::default() }];
        let f = |id: &str, file: &str, line: u64, state: &str| Finding { id: id.into(), file: file.into(), line, state: state.into(), ..Default::default() };
        r.findings = vec![f("t1", "b.rs", 3, "resolved"), f("t2", "b.rs", 9, "open"), f("t3", "a.rs", 5, "open")];
        let ids: Vec<&str> = r.issue_list().iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["t3", "t2", "t1"]);
        // I shows them, j to the second, enter: its file, it opened, the keys to the stream
        r.key(KeyEvent::from(KeyCode::Char('I')));
        assert!(r.issues && r.side == Side::Files);
        r.key(KeyEvent::from(KeyCode::Char('j')));
        r.key(KeyEvent::from(KeyCode::Enter));
        assert_eq!((r.file, r.opened.as_deref(), r.side), (1, Some("t2"), Side::Diff));
        assert_eq!(r.land, Some(Land::Line(9, false)));
    }

    #[test]
    fn comments_fall_in_trays_by_who_they_are_from_and_for() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = vec![File { path: "a.rs".into(), ..Default::default() }];
        // as the review reports them: who from, who for, which tray; mallee sorts by tray and says them
        let f = |id: &str, sender: &str, to: &str, tray: &str| Finding { id: id.into(), file: "a.rs".into(), sender: sender.into(), to: to.into(), tray: tray.into(), state: if tray == "done" { "resolved" } else { "open" }.into(), ..Default::default() };
        r.findings = vec![f("t1", "you", "claude", "going_out"), f("t2", "claude", "you", "for_you"), f("t3", "you", "me", "just_you"), f("t5", "you", "everyone", "done"), f("t4", "github", "you", "for_you")];
        let got: Vec<(&str, usize)> = r.issue_list().iter().map(|f| (f.id.as_str(), f.tray_at())).collect();
        assert_eq!(got, [("t2", 0), ("t4", 0), ("t1", 1), ("t3", 2), ("t5", 3)]);
        // tab in the composer steps who a new one is for, from the agent beside
        r.agent = "codex".into();
        r.writing = Some(String::new());
        assert_eq!(r.targets()[r.to], "codex");
        r.key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(r.targets()[r.to], "me");
    }

    #[test]
    fn an_image_is_placed_for_kitty_once_and_shown_by_placeholders() {
        let img = image::RgbaImage::from_pixel(40, 40, image::Rgba([9, 9, 9, 255]));
        let lines = placeholders("/kitty-test.png", &img, 80, 50);
        let sending = kitty_sending();
        assert!(sending.starts_with("\x1b_Gq=2,i=") && sending.contains("a=T,U=1,f=100") && sending.ends_with("\x1b\\"), "{sending:.60}");
        // each cell the placeholder, its row's mark and its column's
        let first: Vec<char> = lines[0].spans[0].content.chars().take(6).collect();
        assert_eq!(first, ['\u{10EEEE}', '\u{305}', '\u{305}', '\u{10EEEE}', '\u{305}', '\u{30D}']);
        assert!(lines.len() > 1 && lines[1].spans[0].content.chars().nth(1) == Some('\u{30D}'));
        // the same again is not sent again
        placeholders("/kitty-test.png", &img, 80, 50);
        assert!(kitty_sending().is_empty());
    }

    #[test]
    fn an_image_is_drawn_in_quadrants_four_pixels_a_cell() {
        // 2×4, one cell (twice as tall as wide): a dark red top over a bright green bottom; the green is
        // drawn, the red its ground
        let mut img = image::RgbaImage::new(2, 4);
        for x in 0..2 {
            for y in 0..4 {
                img.put_pixel(x, y, if y < 2 { image::Rgba([200, 0, 0, 255]) } else { image::Rgba([0, 255, 0, 255]) });
            }
        }
        let lines = image_lines(&img, 80);
        assert_eq!((lines.len(), lines[0].spans.len()), (1, 2));
        let cell = lines[0].spans[1].clone();
        assert_eq!(cell.content.as_ref(), "▄");
        assert_eq!((cell.style.fg, cell.style.bg), (Some(Color::Rgb(0, 255, 0)), Some(Color::Rgb(200, 0, 0))));
        assert_eq!((quadrant(0), quadrant(15), quadrant(6)), (' ', '█', '▞'));
    }

    #[test]
    fn side_by_side_pairs_a_removed_line_with_the_one_added_in_its_place() {
        let row = |kind: &str, old: Option<u64>, new: Option<u64>, text: &str| Row { kind: kind.into(), old, new, text: text.into(), ..Default::default() };
        // 1 kept, 2 and 3 removed, a and b added (b beside 3), then c added after a kept line with nothing to face
        let mut r = Review::new(PathBuf::new(), "w");
        r.rows = vec![
            row("context", Some(1), Some(1), "keep"),
            row("del", Some(2), None, "old two"),
            row("del", Some(3), None, "old three"),
            row("add", None, Some(2), "new a"),
            row("add", None, Some(3), "new b"),
            row("context", Some(4), Some(4), "keep"),
            row("add", None, Some(5), "new c"),
        ];
        r.rows[4].threads = vec!["t1".into()];
        assert_eq!(pairs(&r.rows), [None, Some(3), Some(4), Some(1), Some(2), None, None]);
        // the stream: every row its own line
        r.at = 4;
        r.key(KeyEvent::from(KeyCode::Char('s')));
        // side by side: the added rows fold into the lines they face, the cursor kept on b's (now 3's) line
        assert!(r.split);
        assert_eq!(r.items(), [Item::Row(0), Item::Row(1), Item::Row(2), Item::Row(5), Item::Row(6)]);
        assert_eq!(r.at, 2);
        // b's finding is on 3's line, and a comment there is said of b, the new line
        assert_eq!(r.finding_here(), Some("t1".into()));
        assert_eq!(r.chosen(), [2, 4]);
        let p = pairs(&r.rows);
        let text = |l: Line| l.spans.iter().map(|s| s.content.to_string()).collect::<String>();
        let l = text(split_line(&r.rows, 2, &p, 62, 62, ""));
        assert!(l.contains("old three") && l.contains("new b") && l.find("old three") < l.find("new b"), "{l}");
        assert!(text(split_line(&r.rows, 6, &p, 62, 62, "")).trim_start().starts_with('│'));
        // the divider holds its column when a chip takes room, and wide letters are cut by the cells they take
        let at = |l: Line| { let t = text(l); Span::raw(t[..t.find('│').unwrap()].to_string()).width() };
        assert_eq!(at(split_line(&r.rows, 2, &p, 62, 40, "")), at(split_line(&r.rows, 2, &p, 62, 62, "")));
        r.rows[2].text = "界".repeat(40);
        assert_eq!(split_line(&r.rows, 2, &p, 62, 62, "").width(), 62);
        // and back: the stream again, on b's line, the new side the pair's comment went to
        r.key(KeyEvent::from(KeyCode::Char('s')));
        assert_eq!((r.items().len(), r.at), (7, 4));
        // what is in hand stays in hand across the toggle, a finding too; a choice made with v does not carry over
        r.chips = false;
        r.at = r.items().iter().position(|i| *i == Item::Finding("t1".into())).unwrap();
        r.anchor = Some(0);
        r.key(KeyEvent::from(KeyCode::Char('s')));
        assert_eq!((r.items()[r.at].clone(), r.anchor), (Item::Finding("t1".into()), None));
    }

    #[test]
    fn code_in_the_stream_is_highlighted_by_its_files_language() {
        let row = Row { kind: "add".into(), new: Some(3), text: "def f(): # why".into(), ..Default::default() };
        let (line, bg) = code_line(&row, 80, &lang_of("src/a.py"), true);
        // an added line is marked by its bar alone; a removed one is still washed
        assert_eq!(bg, None);
        assert_eq!(code_line(&Row { kind: "del".into(), ..row.clone() }, 80, "", true).1, Some(REMOVED));
        let style_of = |t: &str| line.spans.iter().find(|s| s.content == t).map(|s| s.style.fg);
        assert_eq!(style_of("def"), Some(Some(Color::Magenta)));
        assert!(line.spans.iter().any(|s| s.content == "# why" && s.style.add_modifier.contains(Modifier::ITALIC)));
    }

    #[test]
    fn a_picture_is_fitted_to_the_rows_it_may_take() {
        // 40×80 is 20 cells across and 20 rows down (a cell twice as tall as wide): kept to 10 rows, and as
        // wide as that allows (10 of 20)
        let lines = blocks(&image::RgbaImage::from_pixel(40, 80, image::Rgba([9, 9, 9, 255])), 100, 40);
        assert_eq!((lines.len(), lines[0].spans.len()), (20, 20));
        let lines = blocks(&image::RgbaImage::from_pixel(40, 80, image::Rgba([9, 9, 9, 255])), 100, 10);
        assert_eq!((lines.len(), lines[0].spans.len()), (10, 10));
        assert!(picture("/nowhere.png", 100, 10).is_none());
    }

    #[test]
    fn a_finding_sits_at_its_lines_end_and_enter_opens_it() {
        let mut r = Review::new(PathBuf::new(), "");
        r.side = Side::Diff;
        let row = |th: &[&str]| Row { kind: "add".into(), threads: th.iter().map(|t| t.to_string()).collect(), ..Default::default() };
        r.rows = vec![row(&[]), row(&["t1"]), row(&[])];
        r.findings = vec![Finding { id: "t1".into(), state: "open".into(), first: "the comment is above the wrong arm".into(), ..Default::default() }];
        // at its line's end, not a line of its own
        assert_eq!(r.items(), [Item::Row(0), Item::Row(1), Item::Row(2)]);
        r.at = 1;
        r.key(KeyEvent::from(KeyCode::Enter));
        assert_eq!((r.chips, r.opened.as_deref(), r.items()[r.at].clone()), (false, Some("t1"), Item::Finding("t1".into())));
    }

    #[test]
    fn brackets_and_s_step_through_what_was_shown_and_the_tour_still_walks() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = vec![File { path: "src/a.rs".into(), ..Default::default() }];
        r.path = (1..=3).map(|i| Stop { file: "src/a.rs".into(), line: i, old: false, part: String::new(), why: String::new() }).collect();
        let press = |r: &mut Review, c: char| r.key(KeyEvent::from(KeyCode::Char(c)));
        assert_eq!(press(&mut r, ']'), Out::Stay);
        assert_eq!(press(&mut r, 's'), Out::Shown(1));
        press(&mut r, '[');
        assert_eq!(press(&mut r, 's'), Out::Shown(-1));
        // ]p is still the next stop
        press(&mut r, ']');
        press(&mut r, 'p');
        assert_eq!(r.stop, Some(0));
        // on the overview too, where [ ] are nothing else
        r.home = true;
        press(&mut r, ']');
        assert_eq!(press(&mut r, 's'), Out::Shown(1));
    }

    #[test]
    fn one_file_is_a_file_and_prose_is_not_coloured_as_code() {
        assert_eq!((files(1), files(3)), ("1 file".to_string(), "3 files".to_string()));
        assert_eq!(crate::view::highlight("hi from mallee", "txt").len(), 1);
        assert!(crate::view::highlight("from a import b", "py").len() > 1);
    }

    #[test]
    fn a_reviews_name_shows_commits_short() {
        assert_eq!(short_commits("1d5832fccfe7494b6aa1bfd07d51ed40cbdcddee..HEAD"), "1d5832fcc..HEAD");
        assert_eq!(short_commits("master..HEAD"), "master..HEAD");
        assert_eq!(short_commits("#3802 add cafe"), "#3802 add cafe");
    }

    #[test]
    fn the_overview_lists_what_to_read_what_needs_you_and_the_folders() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.home = true;
        r.path = (1..=5).map(|i| Stop { file: "src/a.rs".into(), line: i, old: false, part: String::new(), why: format!("why {i}") }).collect();
        r.findings = vec![Finding { id: "t1".into(), state: "open".into(), kind: "issue".into(), first: "wrong arm".into(), file: "src/a.rs".into(), line: 22, ..Default::default() }, Finding { id: "t2".into(), state: "resolved".into(), ..Default::default() }];
        r.files = vec![File { path: "src/a.rs".into(), added: 10, ..Default::default() }, File { path: "src/b.rs".into(), added: 5, ..Default::default() }, File { path: "Cargo.toml".into(), ..Default::default() }];
        let lines = r.home_lines();
        let groups: Vec<&str> = lines.iter().map(|l| l.0).collect();
        assert_eq!(groups, ["READ NEXT", "READ NEXT", "READ NEXT", "NEEDS YOU", "FILES", "FILES"]);
        assert_eq!((lines[3].2.as_str(), lines[3].3.as_str()), ("! wrong arm", "a.rs:22"));
        assert_eq!((lines[4].2.as_str(), lines[4].3.as_str()), ("src", "2 files  +15"));
        // ↵ on the second stop: the overview gives way to it
        r.key(KeyEvent::from(KeyCode::Down));
        r.key(KeyEvent::from(KeyCode::Enter));
        assert_eq!((r.home, r.stop), (false, Some(1)));
        // H comes back, and the next to read starts after the stop in hand
        r.key(KeyEvent::from(KeyCode::Char('H')));
        assert_eq!((r.home, r.home_at), (true, 0));
        assert_eq!(r.home_lines()[0].2, "3  why 3");

        // an agent showing a stop leaves the overview for it
        r.show_stop(0).unwrap();
        assert_eq!((r.home, r.stop), (false, Some(0)));
        // a click on a line of the overview, as drawn, goes there: under its head and caption, the next stop (2)
        r.home = true;
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 30)).unwrap();
        t.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        r.click(10, 5);
        assert_eq!((r.home, r.stop), (false, Some(1)));
    }

    #[test]
    fn gates_and_rules_are_on_the_overview_and_a_gate_is_judged_there() {
        let mut r = Review::new(PathBuf::new(), "");
        r.home = true;
        r.gates = vec![mallee_review::Gate { name: "tests".into(), text: "they pass".into(), gate: None }];
        r.rules = vec![mallee_review::Rule { text: "No unwrap.".into(), scope: vec!["src/**".into()] }];
        let lines = r.home_lines();
        assert_eq!(lines.iter().map(|l| (l.0, l.2.as_str(), l.3.as_str())).collect::<Vec<_>>(), [("GATES", "tests  they pass", "not judged · Enter"), ("RULES", "No unwrap.", "src/**")]);
        // ↵ on the gate writes its verdict; a word that is not one is refused, the words kept
        r.key(KeyEvent::from(KeyCode::Enter));
        assert_eq!((&r.mode, r.writing.as_deref()), (&Mode::Gate("tests".into()), Some("")));
        for c in "maybe".chars() {
            r.key(KeyEvent::from(KeyCode::Char(c)));
        }
        r.key(KeyEvent::from(KeyCode::Enter));
        assert_eq!((r.writing.as_deref(), r.note.as_str()), (Some("maybe"), "pass, warn or fail first, then why"));
        // the summary, and a pull request's own words under it, its comments left out
        r.summary = "Adds a flag.".into();
        r.description = Some(mallee_review::Description { number: 7, title: "Add --csv".into(), author: "ana".into(), body: "<!-- stack 2 -->\nIt writes CSV.".into() });
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 20)).unwrap();
        t.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        let shown: Vec<String> = (4..8).map(|y| (0..80).map(|x| t.backend().buffer()[(x, y)].symbol().to_string()).collect::<String>().trim().to_string()).collect();
        assert_eq!(shown, ["Adds a flag.", "#7 Add --csv  by ana", "It writes CSV.", "P reads its GitHub threads in"]);
    }

    #[test]
    fn findings_sit_under_their_rows() {
        let mut r = Review::new(PathBuf::new(), "");
        r.side = Side::Diff;
        r.chips = false;
        let row = |kind: &str, th: &[&str]| Row { kind: kind.into(), threads: th.iter().map(|t| t.to_string()).collect(), ..Default::default() };
        r.rows = vec![row("context", &[]), row("del", &[]), row("add", &["t1"]), row("context", &[]), row("add", &[])];
        assert_eq!(r.items(), [Item::Row(0), Item::Row(1), Item::Row(2), Item::Finding("t1".into()), Item::Row(3), Item::Row(4)]);
        assert_eq!(r.hunk(true), 1, "the change after the line in hand");
        r.at = 4;
        assert_eq!(r.hunk(true), 5);
        assert_eq!(r.hunk(false), 1);
    }

    #[test]
    fn long_names_keep_numbers_and_cut_in_the_middle_at_narrow_widths() {
        let file = Entry {
            path: "src/ProductDetailsPanelThatWraps.tsx".into(),
            name: "ProductDetailsPanelThatWraps.tsx".into(),
            depth: 1,
            file: Some(0),
            added: 195,
            removed: 528,
            comments: 2,
            ..Default::default()
        };
        let folder = Entry {
            path: "packages/VeryLongFeatureComponentsDirectory".into(),
            name: "VeryLongFeatureComponentsDirectory".into(),
            depth: 0,
            file: None,
            folded: true,
            files: 4,
            added: 195,
            removed: 528,
            ..Default::default()
        };
        for width in [28usize, 34, 44] {
            let layout = TreeLayout::new(&[file.clone()], width, "Wraps", false);
            let (line, name_cut) = tree_row(&file, filetree::Kind::Modified, false, &layout, false, true);
            let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            assert!(line.width() <= width, "file row wider than {width}: {text:?}");
            assert!(name_cut, "expected name_cut at width {width}");
            assert!(text.contains("+195") && text.contains("\u{2212}528"), "counts lost at width {width}: {text:?}");
            let tail = if width == 28 { "raps.tsx" } else { "Wraps.tsx" };
            let hit = if width == 28 { "raps" } else { "Wraps" };
            assert!(text.contains('…') && text.contains(tail), "ending unreadable at width {width}: {text:?}");
            assert!(
                line.spans.iter().any(|s| s.content.contains(hit) && s.style.fg == Some(Color::Yellow)),
                "filter highlight lost in middle cut at width {width}: {line:?}"
            );
            if width >= 34 {
                assert!(text.contains("◆2"), "mark lost at width {width}: {text:?}");
            }

            let flayout = TreeLayout::new(&[folder.clone()], width, "Dir", false);
            let (fline, fcut) = tree_row(&folder, filetree::Kind::Modified, false, &flayout, false, true);
            let ftext: String = fline.spans.iter().map(|s| s.content.as_ref()).collect();
            assert!(fline.width() <= width, "folder row wider than {width}: {ftext:?}");
            assert!(fcut, "expected folder name_cut at width {width}");
            assert!(ftext.contains("+195") && ftext.contains("\u{2212}528"), "folder counts lost at width {width}: {ftext:?}");
            assert!(ftext.contains('…') && ftext.contains("ectory"), "folder ending unreadable at width {width}: {ftext:?}");
        }
        // When fewer than 8 columns would remain for the name, counts drop so the name stays readable.
        let deep = Entry { depth: 8, ..file };
        let layout = TreeLayout::new(&[deep.clone()], 24, "", false);
        let (line, name_cut) = tree_row(&deep, filetree::Kind::Modified, false, &layout, false, true);
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(line.width() <= 24, "deep row wider than 24: {text:?}");
        assert!(name_cut && !text.contains("+195") && text.contains("tsx"), "expected counts dropped: {text:?}");
    }

    #[test]
    fn tree_shows_at_88_columns_and_hides_at_87_with_hint() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.label = "PR #1".into();
        r.files = vec![File { path: "src/main.rs".into(), status: "M".into(), added: 3, removed: 1, ..Default::default() }];
        r.rows = vec![Row { kind: "add".into(), new: Some(1), text: "fn main() {}".into(), ..Default::default() }];
        let row_text = |t: &ratatui::Terminal<ratatui::backend::TestBackend>, y: u16, w: u16| -> String {
            (0..w).map(|x| t.backend().buffer()[(x, y)].symbol().to_string()).collect()
        };

        let mut t88 = ratatui::Terminal::new(ratatui::backend::TestBackend::new(88, 24)).unwrap();
        t88.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        assert!(r.tree_shown.get() && r.rule.get() == 59, "tree should stand beside diff at 88 cols (rule={})", r.rule.get());
        assert!(row_text(&t88, 23, 88).contains("t hide files"), "88 cols diff hint missing t hide files: {:?}", row_text(&t88, 23, 88));
        assert!(row_text(&t88, 23, 88).contains("←→ fold  z all  / filter"), "88 cols panel hint missing: {:?}", row_text(&t88, 23, 88));

        // User tree_width clamps so diff keeps at least 50 columns.
        r.tree_width = Some(50);
        t88.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        assert!(r.rule.get() >= 50, "diff shrank below 50 cols: rule={}", r.rule.get());

        r.tree_width = None;
        let mut t87 = ratatui::Terminal::new(ratatui::backend::TestBackend::new(87, 24)).unwrap();
        t87.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        assert!(!r.tree_shown.get() && r.rule.get() == 0, "tree should not stand beside diff at 87 cols");
        let foot87 = row_text(&t87, 23, 87);
        assert!(foot87.contains("t files") && !foot87.contains("t hide files"), "87 cols hint wrong: {foot87:?}");
    }

    #[test]
    fn t_toggles_overlay_at_80_and_esc_closes_it_without_leaving_review() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.label = "PR #1".into();
        r.files = vec![
            File { path: "src/a.rs".into(), status: "M".into(), added: 2, ..Default::default() },
            File { path: "src/b.rs".into(), status: "A".into(), added: 4, ..Default::default() },
        ];
        r.rows = vec![Row { kind: "add".into(), new: Some(1), text: "let x = 1;".into(), ..Default::default() }];
        let mut t80 = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        t80.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        assert!(!r.tree_shown.get() && !r.tree_over);

        // First t opens the list over the diff.
        assert_eq!(r.key(KeyEvent::from(KeyCode::Char('t'))), Out::Stay);
        assert!(r.tree_over && r.side == Side::Files);
        t80.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        let over_hint: String = (0..80).map(|x| t80.backend().buffer()[(x, 22)].symbol().to_string()).collect();
        assert!(over_hint.contains("←→ fold  z all  / filter"), "overlay missing tree hint: {over_hint:?}");

        // Second t puts it away.
        assert_eq!(r.key(KeyEvent::from(KeyCode::Char('t'))), Out::Stay);
        assert!(!r.tree_over && r.side == Side::Diff);

        // Re-open, then Esc puts it away without leaving the review; a second Esc leaves.
        assert_eq!(r.key(KeyEvent::from(KeyCode::Char('t'))), Out::Stay);
        assert!(r.tree_over);
        assert_eq!(r.key(KeyEvent::from(KeyCode::Esc)), Out::Stay);
        assert!(!r.tree_over && r.side == Side::Diff);
        assert_eq!(r.key(KeyEvent::from(KeyCode::Esc)), Out::Leave);

        // Enter on a file opens it and puts the overlay away.
        assert_eq!(r.key(KeyEvent::from(KeyCode::Char('t'))), Out::Stay);
        r.dir = None;
        assert_eq!(r.key(KeyEvent::from(KeyCode::Enter)), Out::Stay);
        assert!(!r.tree_over && r.side == Side::Diff);

        // From the overview at 80, t goes to the diff with the list laid over it.
        r.home = true;
        t80.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        assert_eq!(r.key(KeyEvent::from(KeyCode::Char('t'))), Out::Stay);
        assert!(!r.home && r.tree_over && r.side == Side::Files);
    }

    #[test]
    fn t_is_a_letter_while_typing_in_filter_or_comment() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.files = vec![File { path: "src/test.rs".into(), status: "M".into(), ..Default::default() }];
        r.side = Side::Files;
        r.tree_room.set(false);
        r.filtering = true;
        assert_eq!(r.key(KeyEvent::from(KeyCode::Char('t'))), Out::Stay);
        r.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
        assert_eq!(r.filter, "t");
        assert!(!r.tree_over && !r.tree_hidden);

        r.filtering = false;
        r.side = Side::Diff;
        r.mode = Mode::Comment;
        r.writing = Some(String::new());
        assert_eq!(r.key(KeyEvent::from(KeyCode::Char('t'))), Out::Stay);
        assert_eq!(r.writing.as_deref(), Some("t"));
        assert!(!r.tree_over && !r.tree_hidden);
    }

    #[test]
    fn clicking_a_file_in_overlay_opens_it_and_closes_overlay() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.label = "PR #1".into();
        r.verdict = "no verdict".into();
        r.files = vec![
            File { path: "src/a.rs".into(), status: "M".into(), added: 2, ..Default::default() },
            File { path: "src/b.rs".into(), status: "A".into(), added: 4, ..Default::default() },
        ];
        r.rows = vec![Row { kind: "add".into(), new: Some(1), text: "let x = 1;".into(), ..Default::default() }];

        let mut t80 = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        // "no verdict" uses HOME_META in both the overview and the diff head.
        r.home = true;
        t80.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        assert_eq!(t80.backend().buffer()[(10, 1)].fg, crate::view::HOME_META.fg.unwrap());
        r.home = false;
        t80.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        assert_eq!(t80.backend().buffer()[(12, 0)].fg, crate::view::HOME_META.fg.unwrap());

        // Open overlay at 80 cols; common prefix is "src/", filter row is y=1, rows start at y=3.
        assert_eq!(r.key(KeyEvent::from(KeyCode::Char('t'))), Out::Stay);
        assert!(r.tree_over && r.side == Side::Files);
        t80.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        assert_eq!(r.click(4, 4), Out::Stay);
        assert_eq!((r.file, r.tree_over, r.side), (1, false, Side::Diff));
    }

    #[test]
    fn reading_order_steps_across_parts_and_keeps_ten_diff_rows() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.label = "Shop changes".into();
        for i in 0..4 {
            r.files.push(File { path: format!("src/cart/c{i}.ts"), status: "M".into(), added: 5, removed: 1, read: i == 0, ..Default::default() });
        }
        for i in 0..4 {
            r.files.push(File { path: format!("src/catalog/p{i}.ts"), status: "A".into(), added: 3, ..Default::default() });
        }
        r.rows = vec![Row { kind: "add".into(), new: Some(1), text: "export const ok = true;".into(), ..Default::default() }];
        let parts = r.parts();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].name, "cart");
        assert_eq!(parts[1].name, "catalog");

        // ]p from the last file of part 1 goes to the first file of part 2, and [p back.
        r.file = *parts[0].files.last().unwrap();
        let mut t80 = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        t80.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        let line1: String = (0..80).map(|x| t80.backend().buffer()[(x, 3)].symbol().to_string()).collect();
        assert!(line1.contains("]p p0.ts") && line1.contains("W all parts"), "narrow next-file hint wrong: {line1:?}");
        r.key(KeyEvent::from(KeyCode::Char(']')));
        r.key(KeyEvent::from(KeyCode::Char('p')));
        assert_eq!(r.file, parts[1].files[0]);
        assert_eq!(r.files[r.file].path.rsplit('/').next(), Some("p0.ts"));
        r.key(KeyEvent::from(KeyCode::Char('[')));
        r.key(KeyEvent::from(KeyCode::Char('p')));
        assert_eq!(r.file, *parts[0].files.last().unwrap());

        // At the very last file there is no ]p hint.
        r.file = *parts[1].files.last().unwrap();
        t80.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        let last_hint: String = (0..80).map(|x| t80.backend().buffer()[(x, 3)].symbol().to_string()).collect();
        assert!(!last_hint.contains("]p") && last_hint.contains("W all parts"), "last file should omit ]p: {last_hint:?}");

        // Next stop inside the same file is shown before stepping to the next file.
        r.file = parts[0].files[0];
        r.path = vec![
            Stop { file: r.files[r.file].path.clone(), line: 10, why: "first".into(), ..Default::default() },
            Stop { file: r.files[r.file].path.clone(), line: 25, why: "second".into(), ..Default::default() },
        ];
        r.stop = Some(0);
        t80.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        let stop_hint: String = (0..80).map(|x| t80.backend().buffer()[(x, 3)].symbol().to_string()).collect();
        assert!(stop_hint.contains("]p line 25"), "expected next stop hint: {stop_hint:?}");
        r.path.clear();
        r.stop = None;

        // Enter on a part in the overlay goes to its first unread file.
        r.map = Some(0);
        r.key(KeyEvent::from(KeyCode::Enter));
        assert_eq!((r.map, r.file), (None, parts[0].files[1]));

        // At 80x24, 100x30, 160x48 and 240x50 the diff keeps at least 10 rows and no part row overflows.
        for w in [40usize, 58, 76, 86, 121] {
            assert!(part_row_line(0, &parts[0], w, true).width() <= w, "part row wider than {w}");
            assert!(part_row_line(1, &parts[1], w, false).width() <= w, "part row wider than {w}");
        }
        for (cols, rows) in [(80, 24), (100, 30), (160, 48), (240, 50)] {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows)).unwrap();
            term.draw(|f| draw(&r, f, f.area(), true)).unwrap();
            assert!(r.page.get() >= 10, "diff kept only {} rows at {cols}x{rows}", r.page.get());
            if cols == 240 {
                // Read file c0.ts in the wide right column is dimmed.
                let read_cell = (0..205u16)
                    .find(|&x| term.backend().buffer()[(x, 3)].symbol() == "c" && term.backend().buffer()[(x + 1, 3)].symbol() == "0")
                    .expect("c0.ts should be drawn in wide parts list");
                assert_eq!(term.backend().buffer()[(read_cell, 3)].fg, Color::DarkGray);
            }
        }

        // Typed W and p in a comment or filter remain letters.
        r.filtering = true;
        r.filter.clear();
        r.key(KeyEvent::from(KeyCode::Char('W')));
        r.key(KeyEvent::from(KeyCode::Char('p')));
        assert_eq!(r.filter, "Wp");
        r.filtering = false;
        r.mode = Mode::Comment;
        r.writing = Some(String::new());
        r.key(KeyEvent::from(KeyCode::Char('W')));
        r.key(KeyEvent::from(KeyCode::Char('p')));
        assert_eq!(r.writing.as_deref(), Some("Wp"));
    }

    #[test]
    fn wide_letters_keep_the_finding_bubble_in_sight() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.label = "Wide".into();
        r.side = Side::Diff;
        r.tree_hidden = true;
        r.chips = true;
        r.shown_path = "a.rs".into();
        r.files = vec![File { path: "a.rs".into(), status: "M".into(), added: 2, ..Default::default() }];
        r.rows = vec![
            Row { kind: "add".into(), new: Some(1), text: "漢".repeat(40), threads: vec!["t1".into()], ..Default::default() },
            Row { kind: "add".into(), new: Some(2), text: "字".repeat(40), threads: vec!["t2".into()], ..Default::default() },
        ];
        r.findings = vec![
            Finding { id: "t1".into(), file: "a.rs".into(), line: 1, state: "open".into(), kind: "bug".into(), first: "check this".into(), ..Default::default() },
            Finding { id: "t2".into(), file: "a.rs".into(), line: 2, state: "open".into(), kind: "bug".into(), first: "問題あり".into(), ..Default::default() },
        ];
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        term.draw(|f| draw(&r, f, f.area(), true)).unwrap();
        let row_text = |y: u16| -> String {
            let mut out = String::new();
            let mut x = 0u16;
            while x < 80 {
                let sym = term.backend().buffer()[(x, y)].symbol();
                out.push_str(sym);
                x += Span::raw(sym).width().max(1) as u16;
            }
            out
        };
        let all: Vec<String> = (0..24).map(row_text).collect();
        let line1 = all.iter().find(|s| s.contains('漢')).expect("line 1 drawn");
        assert!(line1.contains('…'), "expected ellipsis on wide line 1: {line1:?}");
        assert!(line1.contains("◉ check this"), "expected finding bubble on line 1: {line1:?}");
        let line2 = all.iter().find(|s| s.contains('字')).expect("line 2 drawn");
        assert!(line2.contains('…'), "expected ellipsis on wide line 2: {line2:?}");
        assert!(line2.contains("◉ 問題あり"), "expected wide finding bubble on line 2: {line2:?}");
    }

    #[test]
    fn ctrl_e_switches_only_a_new_comment_and_leaves_replies_alone() {
        let mut r = Review::new(PathBuf::new(), "w");
        let ctrl_e = KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL);
        r.mode = Mode::Comment;
        r.writing = Some("change this".into());
        r.key(ctrl_e);
        assert_eq!(r.mode, Mode::Ask);
        r.key(ctrl_e);
        assert_eq!(r.mode, Mode::Comment);

        for mode in [
            Mode::Reply("t1".into()),
            Mode::WontFix("t1".into()),
            Mode::SendBack("t1".into()),
            Mode::Gate("tests".into()),
        ] {
            r.mode = mode.clone();
            r.writing = Some("because so".into());
            r.key(ctrl_e);
            assert_eq!((&r.mode, r.writing.as_deref()), (&mode, Some("because so")));
        }
    }

    #[test]
    fn filtering_files_moves_with_arrows_opens_with_enter_and_starts_from_diff() {
        let mut r = Review::new(PathBuf::new(), "w");
        r.browse = true;
        r.side = Side::Diff;
        r.tree_room.set(false);
        r.files = ["src/alpha.rs", "src/beta.rs", "README.md"]
            .map(|p| File { path: p.into(), ..Default::default() })
            .to_vec();

        // `/` from a file opens the filter and shows the file list
        r.key(KeyEvent::from(KeyCode::Char('/')));
        assert!(r.filtering && r.side == Side::Files && r.tree_over);

        // Ctrl keys do not type letters into the filter
        r.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
        assert!(r.filter.is_empty());

        for c in "rs".chars() {
            r.key(KeyEvent::from(KeyCode::Char(c)));
        }
        assert_eq!(r.files[r.file].path, "src/alpha.rs");

        // Down and Up move among the matching files while filtering
        r.key(KeyEvent::from(KeyCode::Down));
        assert_eq!(r.files[r.file].path, "src/beta.rs");
        r.key(KeyEvent::from(KeyCode::Up));
        assert_eq!(r.files[r.file].path, "src/alpha.rs");
        r.key(KeyEvent::from(KeyCode::Down));
        assert_eq!(r.files[r.file].path, "src/beta.rs");

        // Enter ends the filter, dismisses the narrow overlay, and opens the chosen file
        r.key(KeyEvent::from(KeyCode::Enter));
        assert!(!r.filtering && !r.tree_over && r.side == Side::Diff);
        assert_eq!(r.files[r.file].path, "src/beta.rs");
    }
}
