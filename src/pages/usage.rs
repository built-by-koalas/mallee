//! The Usage page: plan limits on top, total at the makers' public API rates, and a grouped table below.
//! Counting always runs on a background thread so opening or redrawing never blocks the terminal.
use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use super::{Did, Page};
use crate::readers::{offset, usage};
use crate::usage_cmd::{
    NO_PRICE, by_account, cache_pair, days_label, fmt_tokens, fmt_usd, limit_is_amber, limit_time, limit_value,
    not_counted_lines, ordered_agents, own_cost_line, plan_line, plan_of, rates_note, totals, used_label,
    window_label,
};
use crate::view::{HOME_META, HOME_SELECTED, HOME_TEXT, color, cut, dim, hit, home_key, put};
use crate::{App, Hit};

const BY_ALL: [By; 5] = [By::Agent, By::Project, By::Model, By::Day, By::Thread];
const DAY_CHOICES: [u32; 3] = [1, 7, 30];
const AMBER: Style = Style::new().fg(Color::Yellow);
/// How many rows of the table there are in the smallest window.
const TABLE_ROWS: usize = 3;
const BAR_EMPTY: Style = Style::new().fg(Color::Indexed(238));
const REFRESH_WHILE_COUNTING: Duration = Duration::from_secs(2);
/// While the page is seen, what is new is read this often.
const READ_AGAIN: Duration = Duration::from_secs(15);

const HIT_DAY_1: u32 = 1;
const HIT_DAY_7: u32 = 2;
const HIT_DAY_30: u32 = 3;
const HIT_ASK: u32 = 4;
const HIT_BY_BASE: u32 = 10;
const HIT_ROW_BASE: u32 = 100;

use usage::{Agent, Answer, By, Limit, Used};

enum Msg {
    Decisions(Vec<String>),
    Loaded { seq: u64, days: u32, by: By, checked_count: bool, started_count: bool, answer: Result<Answer, String> },
    Children { seq: u64, days: u32, by: By, answer: Result<Answer, String> },
    Counted(Result<(), String>),
}

/// Key of a top-level grouped row, stable across refreshes.
fn row_key(u: &Used, by: By) -> String {
    match by {
        By::Agent => u.agent.clone().unwrap_or_default(),
        By::Project => u.project.clone().unwrap_or_default(),
        By::Model => u.model.clone().unwrap_or_else(|| "\0none".into()),
        By::Day => u.day.clone().unwrap_or_default(),
        By::Thread => u.thread.clone().unwrap_or_default(),
    }
}

fn by_name(by: By) -> &'static str {
    match by {
        By::Agent => "Agent",
        By::Project => "Project",
        By::Model => "Model",
        By::Day => "Day",
        By::Thread => "Thread",
    }
}

fn by_next_hint(by: By) -> &'static str {
    let i = BY_ALL.iter().position(|b| *b == by).unwrap_or(0);
    match BY_ALL[(i + 1) % BY_ALL.len()] {
        By::Agent => "agent",
        By::Project => "project",
        By::Model => "model",
        By::Day => "day",
        By::Thread => "thread",
    }
}

/// One row shown in the table list, either a grouped parent row or an unfolded thread child.
enum DisplayRow<'a> {
    Parent { key: String, used: &'a Used, expanded: bool },
    Child { thread: &'a Used },
    Loading,
}

fn row_id(row: &DisplayRow) -> Option<(bool, String)> {
    match row {
        DisplayRow::Parent { key, .. } => Some((false, key.clone())),
        DisplayRow::Child { thread } => Some((true, thread.thread.clone().unwrap_or_default())),
        DisplayRow::Loading => None,
    }
}

struct UsagePage {
    decisions: Option<(Vec<String>, usize)>,
    days: u32,
    by: By,
    picked_days: bool,
    answer: Option<Answer>,
    children: Option<(u32, By, Vec<Used>)>,
    expanded: HashSet<String>,
    selected: usize,
    scroll: usize,
    last_rows: usize,
    seq: u64,
    child_seq: u64,
    count_running: bool,
    asking: bool,
    claude_hint: Option<&'static str>,
    progress: Option<(u32, u32)>,
    last_poll: Instant,
    /// When what is new was last read; None: not since the page was opened.
    last_read: Option<Instant>,
    /// A reading of its own runs: nothing on the page says so.
    quiet: bool,
    /// The words of how old the numbers are, as last drawn.
    age: String,
    error: Option<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    now: i64,
}

pub fn open(_app: &mut App) -> Option<Box<dyn Page>> {
    let (tx, rx) = mpsc::channel();
    let now = now_secs();
    let mut page = UsagePage {
        decisions: None,
        days: 30,
        by: By::Agent,
        picked_days: false,
        answer: None,
        children: None,
        expanded: HashSet::new(),
        selected: 0,
        scroll: 0,
        last_rows: 8,
        seq: 0,
        child_seq: 0,
        count_running: usage::counting().is_some(),
        asking: usage::asking(),
        claude_hint: mallee::status_line::hint(),
        progress: usage::counting(),
        last_poll: Instant::now(),
        last_read: None,
        quiet: false,
        age: String::new(),
        error: None,
        tx,
        rx,
        now,
    };
    page.load(true);
    Some(Box::new(page))
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// How old the numbers are, in the browser page's words.
fn updated(as_of: i64, now: i64) -> String {
    match (now - as_of).max(0) {
        s if s < 10 => "updated just now".into(),
        s if s < 60 => format!("updated {s} s ago"),
        s if s < 3600 => format!("updated {} min ago", s / 60),
        s if s < 48 * 3600 => format!("updated {} h ago", s / 3600),
        s => format!("updated {} d ago", s / 86400),
    }
}

impl UsagePage {
    /// The row under the mark, by what it is of and not by where it stands: a helper's thread, or a group.
    fn marked(&self) -> Option<(bool, String)> {
        self.visible_rows().get(self.selected).and_then(row_id)
    }

    /// New numbers may sort the rows anew: the mark stays on its row, and that row where it was on the screen.
    fn keeping_mark(&mut self, change: impl FnOnce(&mut Self)) {
        let was = self.marked();
        change(self);
        let now_at = was.and_then(|was| self.visible_rows().iter().position(|r| row_id(r).as_ref() == Some(&was)));
        if let Some(at) = now_at {
            self.scroll = (self.scroll + at).saturating_sub(self.selected);
            self.selected = at;
        }
        self.clamp_selected();
    }

    fn read_again(&mut self) {
        self.quiet = true;
        self.last_read = Some(Instant::now());
        self.count_aside();
    }

    fn count_aside(&self) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let done = usage::answer(30, &[By::Agent], &usage::Own::default()).map(|_| ()).map_err(|e| e.to_string());
            let _ = tx.send(Msg::Counted(done));
        });
    }

    fn load(&mut self, check_start_count: bool) {
        self.seq += 1;
        let (seq, days, by, tx) = (self.seq, self.days, self.by, self.tx.clone());
        let needs_count = check_start_count && !self.count_running && usage::counting().is_none();
        thread::spawn(move || {
            let res = mallee::used::so_far(days, &[by]).map_err(|e| e.to_string());
            let start = needs_count && res.as_ref().is_ok_and(|a| a.counted.is_some());
            let _ = tx.send(Msg::Loaded { seq, days, by, checked_count: needs_count, started_count: start, answer: res });
            if start {
                let done = usage::answer(30, &[By::Agent], &usage::Own::default()).map(|_| ()).map_err(|e| e.to_string());
                let _ = tx.send(Msg::Counted(done));
            }
        });
        if needs_count {
            self.count_running = true;
        }
    }

    fn load_children(&mut self) {
        if self.by == By::Thread || self.expanded.is_empty() {
            return;
        }
        self.child_seq += 1;
        let (seq, days, by, tx) = (self.child_seq, self.days, self.by, self.tx.clone());
        thread::spawn(move || {
            let res = mallee::used::so_far(days, &[by, By::Project, By::Thread]).map_err(|e| e.to_string());
            let _ = tx.send(Msg::Children { seq, days, by, answer: res });
        });
    }

    fn ask_all(&mut self) {
        if self.asking || usage::asking() {
            self.asking = true;
            return;
        }
        usage::ask_all_aside();
        self.asking = usage::asking();
    }

    fn count_again(&mut self) {
        // (one that reads quietly is shown from now on: its end clears the words)
        if self.quiet || self.count_running || usage::counting().is_some() {
            self.quiet = false;
            self.count_running = true;
            return;
        }
        self.count_running = true;
        self.count_aside();
    }

    /// What of the answer may stand under the choice as it is now: its sum is of its own days, its rows of its own days and grouping.
    fn fits(&self) -> (bool, bool) {
        let sum = self.answer.as_ref().is_some_and(|a| a.days == self.days);
        (sum, sum && self.answer.as_ref().is_some_and(|a| a.by == [self.by]))
    }

    fn set_days(&mut self, days: u32) {
        if self.days == days && self.picked_days { return; }
        // (30 days that are not all counted can't be picked, as in the browser)
        if days == 30 && self.thirty_incomplete() { return; }
        self.error = None;
        self.days = days;
        self.picked_days = true;
        self.selected = 0;
        self.scroll = 0;
        self.children = None;
        self.load(false);
        self.load_children();
        // (after midnight today is not counted yet: the next tick reads, not one 15 s on)
        self.last_read = None;
    }

    fn set_by(&mut self, by: By) {
        if self.by == by { return; }
        self.error = None;
        self.by = by;
        self.selected = 0;
        self.scroll = 0;
        self.expanded.clear();
        self.children = None;
        self.load(false);
    }

    fn thirty_incomplete(&self) -> bool {
        self.count_running
            || self.progress.is_some()
            || self.answer.as_ref().is_some_and(|a| a.days == 30 && a.counted.is_some())
    }

    fn visible_rows(&self) -> Vec<DisplayRow<'_>> {
        let Some(ans) = self.answer.as_ref().filter(|_| self.fits().1) else { return Vec::new() };
        let mut out = Vec::new();
        for u in &ans.used {
            let key = row_key(u, self.by);
            let expanded = self.by != By::Thread && self.expanded.contains(&key);
            out.push(DisplayRow::Parent { key: key.clone(), used: u, expanded });
            if expanded {
                match &self.children {
                    Some((d, b, list)) if *d == self.days && *b == self.by => {
                        for child in list.iter().filter(|c| row_key(c, self.by) == key) {
                            out.push(DisplayRow::Child { thread: child });
                        }
                    }
                    // (one that failed is said under the sum)
                    _ if self.error.is_some() => {}
                    _ => out.push(DisplayRow::Loading),
                }
            }
        }
        out
    }

    fn clamp_selected(&mut self) {
        let len = self.visible_rows().len();
        self.scroll = self.scroll.min(len.saturating_sub(self.last_rows));
        if len == 0 {
            self.selected = 0;
            self.scroll = 0;
        } else {
            self.selected = self.selected.min(len - 1);
            if self.selected < self.scroll {
                self.scroll = self.selected;
            } else if self.last_rows > 0 && self.selected >= self.scroll + self.last_rows {
                self.scroll = self.selected + 1 - self.last_rows;
            }
        }
    }

    fn activate_selected(&mut self, app: &mut App) -> Did {
        let action = {
            let rows = self.visible_rows();
            match rows.get(self.selected) {
                Some(DisplayRow::Parent { used, .. }) if self.by == By::Thread => {
                    Some((true, used.thread.clone().unwrap_or_default()))
                }
                Some(DisplayRow::Parent { key, .. }) => Some((false, key.clone())),
                Some(DisplayRow::Child { thread }) => Some((true, thread.thread.clone().unwrap_or_default())),
                Some(DisplayRow::Loading) | None => None,
            }
        };
        let Some((open, key)) = action else { return Did::Kept };
        if open {
            return open_thread(app, &key);
        }
        if !self.expanded.remove(&key) {
            self.expanded.insert(key);
            if self.children.as_ref().is_none_or(|(d, b, _)| *d != self.days || *b != self.by) {
                self.load_children();
            }
        }
        self.clamp_selected();
        Did::Kept
    }
}

fn open_thread(app: &mut App, thread_id: &str) -> Did {
    if thread_id.is_empty() {
        app.session.note = "That thread isn't open here".into();
        return Did::Kept;
    }
    if let Some(p) = app.sidebar.panes.iter().find(|p| p.agent_session == thread_id || p.conv == thread_id) {
        return Did::Thread { pane: p.id.clone(), conversation: thread_id.to_string(), folder: p.cwd.clone() };
    }
    if app.session.heads.iter().any(|h| h.id == thread_id) {
        return Did::Thread { pane: String::new(), conversation: thread_id.to_string(), folder: app.session.root.to_string_lossy().into_owned() };
    }
    app.session.note = "That thread isn't open here".into();
    Did::Kept
}

fn right(frame: &mut Frame, x: u16, y: u16, w: u16, line: Line) {
    let lw = (line.width() as u16).min(w);
    put(frame, x + w - lw, y, lw, line);
}

fn can_offer_ask(agents: &[Agent]) -> bool {
    agents.iter().any(|a| {
        matches!(a.name.as_str(), "agy" | "grok" | "opencode")
            && a.limits_why.as_deref().is_some_and(|w| w == "not asked yet" || w.contains("out of date"))
    })
}

fn draw_ask_hint(app: &App, frame: &mut Frame, x: u16, y: u16, w: u16, asking: bool) -> u16 {
    let label = if asking {
        Line::styled("asking…", home_key())
    } else {
        Line::from(vec![Span::styled("a", home_key().bold()), Span::styled(" ask all", HOME_META)])
    };
    let lw = label.width() as u16;
    if lw + 2 > w { return 0; }
    let ax = x + w - lw;
    put(frame, ax, y, lw, label);
    if !asking {
        hit(app, ax, y, lw, 1, Hit::Page(HIT_ASK));
    }
    lw + 2
}

/// The width of a limit's bar, whether its plan's name is shown, and the width of its window's. Its time stays whole: the bar
/// gives way first, then the plan's name, then the window's. `lead`: the widest name of an agent, with its plan's and without.
fn limit_room(w: usize, bar: usize, lead: (usize, usize), window: usize, value: usize, time: usize) -> (usize, bool, usize) {
    let rest = |lead: usize| lead + 2 + 2 + value + 2 + time;
    let left = w.saturating_sub(rest(lead.0) + window + 2);
    if left >= 4 { return (bar.min(left), true, window); }
    if w >= rest(lead.0) + window { return (0, true, window); }
    (0, false, window.min(w.saturating_sub(rest(lead.1)).max(4)))
}

fn bar_spans(l: &Limit, width: usize) -> Vec<Span<'static>> {
    if l.used_percent.is_none() && !l.reached {
        return vec![Span::raw(" ".repeat(width))];
    }
    let filled = if l.reached {
        width
    } else {
        let pct = l.used_percent.unwrap_or(0.0).clamp(0.0, 100.0);
        ((pct / 100.0) * width as f64).round() as usize
    };
    let filled = filled.min(width);
    let fill_style = if limit_is_amber(l) { AMBER } else { home_key() };
    vec![
        Span::styled("█".repeat(filled), fill_style),
        Span::styled("░".repeat(width - filled), BAR_EMPTY),
    ]
}

/// The rows of the limits, and which of them has "ask all" at its end.
fn limit_rows(page: &UsagePage, w: u16, agents: &[Agent], offset_fn: &impl Fn(i64) -> i64) -> Vec<(Line<'static>, bool)> {
    let mut out: Vec<(Line<'static>, bool)> = Vec::new();
    let narrow = w < 92;
    let bar_w: usize = if narrow { 14 } else { 16 };
    let ordered = ordered_agents(agents);
    let offer_ask = can_offer_ask(agents);
    let mut drew_ask = false;

    // Group agents with no limits on narrow (80-column) screens.
    let mut empty_groups: Vec<(String, Option<String>, Vec<&Agent>)> = Vec::new();
    let mut with_limits: Vec<&Agent> = Vec::new();
    for a in &ordered {
        if a.limits.is_empty() && narrow && !(a.name == "claude" && page.claude_hint.is_some()) {
            let why = a.limits_why.clone().unwrap_or_else(|| "not known yet".into());
            let failed = a.ask_failed.clone();
            if let Some(g) = empty_groups.iter_mut().find(|(gw, gf, _)| *gw == why && *gf == failed) {
                g.2.push(a);
            } else {
                empty_groups.push((why, failed, vec![a]));
            }
        } else {
            with_limits.push(a);
        }
    }

    let win_w: usize = with_limits.iter()
        .flat_map(|a| a.limits.iter())
        .map(|l| window_label(l).chars().count())
        .max()
        .unwrap_or(7)
        .clamp(if narrow { 7 } else { 8 }, 20);
    let shown = || with_limits.iter().flat_map(|a| a.limits.iter());
    let time_w = shown().map(|l| limit_time(l, page.now, offset_fn).chars().count()).max().unwrap_or(0);
    let val_w = if shown().any(|l| l.used_percent.is_none() && !l.reached) { 9 } else { 7 };
    let lead = |plans: bool| with_limits.iter().flat_map(|a| by_account(&a.limits).into_iter().map(move |(account, _)| (a, account))).map(|(a, account)| {
        let extra = if account.is_empty() { plan_of(a, account).filter(|_| plans).unwrap_or_default() } else { account.to_string() };
        a.name.chars().count() + if extra.is_empty() { 0 } else { 1 + extra.chars().count() }
    }).max().unwrap_or(0).max(if narrow { 8 } else { 12 });
    let (bar_w, plans, win_w) = limit_room(w as usize, bar_w, (lead(true), lead(false)), win_w, val_w, time_w);
    let agent_w = lead(plans);

    for agent in with_limits {
        if agent.limits.is_empty() {
            let why = agent.limits_why.as_deref().unwrap_or("not known yet");
            let mut spans = vec![Span::styled(format!("{:<agent_w$}", agent.name), Style::new().fg(color(&agent.name)).bold())];
            spans.push(Span::raw("  "));
            spans.push(Span::styled(why.to_string(), HOME_META));
            if let Some(failed) = &agent.ask_failed {
                spans.push(Span::styled(format!(" · {failed}"), AMBER));
            }
            let ask = (offer_ask || page.asking) && !drew_ask && matches!(agent.name.as_str(), "agy" | "grok" | "opencode") && (why == "not asked yet" || why.contains("out of date") || page.asking);
            drew_ask |= ask;
            out.push((Line::from(spans), ask));
            if agent.name == "claude" && let Some(hint) = page.claude_hint {
                out.push((Line::styled(cut(&format!("{:<agent_w$}  {hint}", ""), w as usize), HOME_META), false));
            }
            continue;
        }
        for (account, limits) in by_account(&agent.limits) {
            for (i, l) in limits.iter().enumerate() {
                let mut head = Vec::new();
                if i == 0 {
                    head.push(Span::styled(agent.name.clone(), Style::new().fg(color(&agent.name)).bold()));
                    let extra = if !account.is_empty() {
                        Some(account.to_string())
                    } else {
                        plan_of(agent, account).filter(|_| plans)
                    };
                    if let Some(extra) = extra {
                        head.push(Span::styled(format!(" {extra}"), HOME_META));
                    }
                }
                let head_w: usize = head.iter().map(Span::width).sum();
                if head_w < agent_w {
                    head.push(Span::raw(" ".repeat(agent_w - head_w)));
                }
                head.push(Span::raw("  "));
                let time = limit_time(l, page.now, offset_fn);
                let val = limit_value(l);
                let label = window_label(l);
                // Without bars, reclaim unused value and timestamp space for long model names.
                let (win_w, val_w) = if bar_w == 0 && label.chars().count() > win_w {
                    let room = (w as usize).saturating_sub(agent_w + 6 + time.chars().count() + val.len());
                    (room.min(label.chars().count()), val.len())
                } else { (win_w, val_w) };
                let wlabel = cut(&label, win_w);
                head.push(Span::styled(format!("{wlabel:<win_w$}"), HOME_META));
                if bar_w > 0 { head.push(Span::raw("  ")); }
                head.extend(bar_spans(l, bar_w));
                head.push(Span::raw("  "));
                let val_style = if limit_is_amber(l) {
                    AMBER.bold()
                } else if l.used_percent.is_none() {
                    HOME_META
                } else {
                    HOME_TEXT
                };
                head.push(Span::styled(format!("{val:<val_w$}"), val_style));
                head.push(Span::raw("  "));
                if !time.is_empty() {
                    head.push(Span::styled(time, if limit_is_amber(l) { AMBER } else { HOME_META }));
                }
                if i == 0 && let Some(failed) = &agent.ask_failed {
                    head.push(Span::styled(format!("  {failed}"), AMBER));
                }
                out.push((Line::from(head), false));
            }
        }
        if agent.name == "claude" && let Some(hint) = page.claude_hint {
            out.push((Line::styled(cut(&format!("{:<agent_w$}  {hint}", ""), w as usize), HOME_META), false));
        }
    }

    for (why, failed, group) in empty_groups {
        let mut spans = Vec::new();
        for (i, a) in group.iter().enumerate() {
            if i > 0 { spans.push(Span::styled(", ", HOME_META)); }
            spans.push(Span::styled(a.name.clone(), Style::new().fg(color(&a.name)).bold()));
        }
        let used_w: usize = spans.iter().map(Span::width).sum();
        if used_w < agent_w {
            spans.push(Span::raw(" ".repeat(agent_w - used_w)));
        }
        spans.push(Span::raw("  "));
        let shown_why = if group.len() > 1 && why == "doesn't say" { "don't say" } else { why.as_str() };
        spans.push(Span::styled(shown_why.to_string(), HOME_META));
        if let Some(failed) = failed {
            spans.push(Span::styled(format!(" · {failed}"), AMBER));
        }
        let ask = (offer_ask || page.asking) && !drew_ask && (why == "not asked yet" || why.contains("out of date") || page.asking) && group.iter().any(|a| matches!(a.name.as_str(), "agy" | "grok" | "opencode"));
        drew_ask |= ask;
        out.push((Line::from(spans), ask));
    }

    out
}

fn render(page: &mut UsagePage, app: &App, frame: &mut Frame, area: Rect, offset_fn: &impl Fn(i64) -> i64) {
    let x = area.x;
    let w = area.width;
    let bottom = area.bottom();
    if w < 20 || area.height < 6 { return; }
    let mut y = area.y;
    let narrow = w < 92;

    // Header row: Usage                                        updated 3 min ago
    let title = Span::styled("Usage", HOME_TEXT.bold());
    put(frame, x, y, w, Line::from(title));
    let status = if let Some((done, of)) = page.progress {
        Line::styled(format!("Counting, {done} of {of} days"), home_key())
    } else if page.count_running {
        Line::styled("counting…", home_key())
    } else if let Some(ans) = &page.answer {
        // (not all of its days are counted: no age alone, which would pass the zeros off as read)
        match ans.counted {
            Some(n) => Line::styled(format!("Counting, {n} of 30 days"), home_key()),
            None => Line::styled(updated(ans.as_of, page.now), HOME_META),
        }
    } else {
        Line::styled("counting…", home_key())
    };
    let title_room = (w as usize).saturating_sub(status.width() + 9);
    if 7 + (status.width() as u16) <= w {
        right(frame, x, y, w, status);
    }
    y += 1;

    let Some(ans) = page.answer.clone() else {
        if area.height >= 16 { y += 1; }
        if let Some(err) = &page.error {
            put(frame, x, y, w, Line::styled(cut(err, w as usize), AMBER));
        } else {
            put(frame, x, y, w, Line::styled(cut("Counting the last 30 days. Numbers appear as each day is ready.", w as usize), HOME_META));
        }
        return;
    };

    // Limits
    let (sum_fits, rows_fit) = page.fits();
    let mut cache = sum_fits.then(|| ans.cache_summary());
    if cache.as_ref().is_some_and(|s| s.chars().count() <= title_room) {
        put(frame, x + 7, area.y, title_room as u16, Line::styled(cache.take().unwrap(), HOME_META));
    }
    let limits = limit_rows(page, w, &ans.agents, offset_fn);
    let under: Vec<(String, Style)> = [(page.error.clone(), AMBER)].into_iter()
        .chain([(cache, HOME_META), (plan_line(&ans.plan_times), HOME_META), (ans.own_prices.clone(), HOME_META), (ans.without.clone(), AMBER), (ans.own_wrong.clone(), AMBER)].into_iter().filter(|_| sum_fits))
        .filter_map(|(says, style)| Some((says?, style))).collect();
    let mut own_cost = own_cost_line(&ans.own_cost).filter(|_| sum_fits);
    let not_counted = not_counted_lines(&ans.not_counted);
    // The table has three rows whatever else there is: first the blank rows go (under the title, the limits and the sum, and over
    // the last lines), then what the agents say it cost, and last the limits, which say so.
    let rows = if rows_fit { page.visible_rows().len().min(TABLE_ROWS) } else { TABLE_ROWS };
    let mut gaps = [area.height >= 16, true, true, area.height > 22 && (own_cost.is_some() || !not_counted.is_empty())];
    let mut limits_h = limits.len();
    loop {
        // (the title, "Used" with the sum, the table's head, and "all")
        let taken = 4 + under.len() + limits_h + rows + gaps.iter().filter(|g| **g).count() + usize::from(own_cost.is_some()) + not_counted.len();
        if taken <= area.height as usize { break; }
        if let Some(gap) = gaps.iter_mut().rev().find(|g| **g) { *gap = false; }
        else if own_cost.is_some() { own_cost = None; }
        else if limits_h > 1 { limits_h -= 1; }
        else { break; }
    }
    if gaps[0] {
        put(frame, x, y, w, Line::styled("Limits", HOME_TEXT.bold()));
        y += 1;
    }
    let shown = if limits_h < limits.len() { limits_h - 1 } else { limits_h };
    let more = limits.len() - shown;
    for (line, ask) in limits.into_iter().take(shown) {
        if y >= bottom { break; }
        let reserve = if ask { draw_ask_hint(app, frame, x, y, w, page.asking) } else { 0 };
        put(frame, x, y, w.saturating_sub(reserve), line);
        y += 1;
    }
    if more > 0 && y < bottom {
        let says = if shown == 0 { "limits: in a larger window".into() } else { format!("and {more} more in a larger window") };
        put(frame, x, y, w, Line::styled(says, HOME_META));
        y += 1;
    }
    if gaps[1] { y += 1; }

    // Used  Today  7 days  [30 days]   $217.44 at API rates ...   (one row for both: limits above lose none)
    if y >= bottom { return; }
    put(frame, x, y, w, Line::styled("Used", HOME_TEXT.bold()));
    let mut hx = x + 4 + 2;
    let incomplete_30 = page.thirty_incomplete();
    for (idx, &d) in DAY_CHOICES.iter().enumerate() {
        let label = if d == 1 { " Today ".to_string() } else { format!(" {} ", days_label(d)) };
        let lw = label.len() as u16;
        if hx + lw > x + w { break; }
        let style = if page.days == d {
            HOME_TEXT.bold().bg(HOME_SELECTED)
        } else if d == 30 && incomplete_30 {
            dim()
        } else {
            HOME_META
        };
        put(frame, hx, y, lw, Line::styled(label, style));
        let hit_id = match idx { 0 => HIT_DAY_1, 1 => HIT_DAY_7, _ => HIT_DAY_30 };
        hit(app, hx, y, lw, 1, Hit::Page(hit_id));
        hx += lw + 1;
    }

    // Total at API rates, after the days
    let sx = (hx + 1).min(x + w);
    let room = x + w - sx;
    // (where the whole note has no room it says the part that matters)
    let note = |sum: usize| {
        let whole = rates_note(ans.prices_of.as_deref(), false);
        Span::styled(if sum + whole.chars().count() <= room as usize { whole } else { "not a bill".into() }, HOME_META)
    };
    let total_line = if !sum_fits {
        vec![Span::styled(if page.error.is_some() { "" } else { "counting…" }, HOME_META)]
    } else if let Some(usd) = ans.at_api_rates {
        let sum = fmt_usd(usd);
        let after = note(sum.len() + " at API rates   ".len());
        vec![
            Span::styled(sum, HOME_TEXT.bold()),
            Span::styled(" at API rates   ", HOME_TEXT),
            after,
        ]
    } else if ans.used.is_empty() && page.count_running {
        vec![Span::styled("counting…", HOME_META)]
    } else {
        vec![
            Span::styled("No price known", HOME_TEXT.bold()),
            Span::styled("   ", HOME_META),
            note("No price known   ".len()),
        ]
    };
    if y < bottom {
        put(frame, sx, y, room, Line::from(total_line));
        y += 1;
    }
    for (says, style) in &under {
        if y >= bottom { break; }
        put(frame, x, y, w, Line::styled(cut(says, w as usize), *style));
        y += 1;
    }
    if gaps[2] { y += 1; }

    let notes: Vec<String> = own_cost.into_iter().chain(not_counted).collect();
    let notes_h = notes.len() as u16;
    let notes_gap = u16::from(gaps[3]);

    // Table header: Agent Project Model Day Thread     [tokens ]in  read/write  out  at API rates
    if y >= bottom { return; }
    let in_hdr = if narrow { "In" } else { "Tokens in" };
    let in_w: u16 = if narrow { 6 } else { 9 };
    let cache_w: u16 = 11;
    let out_w: u16 = 6;
    let rate_w: u16 = 14;
    let cols_w = in_w + 2 + cache_w + 2 + out_w + 2 + rate_w;
    let label_w = w.saturating_sub(cols_w + 2);

    let mut tx = x;
    for (idx, &by) in BY_ALL.iter().enumerate() {
        let name = by_name(by);
        let nw = name.len() as u16;
        if tx + nw > x + label_w { break; }
        let style = if page.by == by { HOME_TEXT.underlined() } else { HOME_META };
        put(frame, tx, y, nw, Line::styled(name, style));
        hit(app, tx, y, nw, 1, Hit::Page(HIT_BY_BASE + idx as u32));
        tx += nw + 2;
    }
    if cols_w <= w {
        let hdr = format!(
            "{:>in_w$}  {:>cache_w$}  {:>out_w$}  {:>rate_w$}",
            in_hdr, "Read/write", "Out", "At API rates",
            in_w = in_w as usize,
            cache_w = cache_w as usize,
            out_w = out_w as usize,
            rate_w = rate_w as usize,
        );
        right(frame, x, y, w, Line::styled(hdr, HOME_META));
    }
    y += 1;

    // Reserve 1 row for `all` and footnotes.
    let body_room = bottom.saturating_sub(y + 1 + notes_h + notes_gap) as usize;
    page.last_rows = body_room.max(1);
    page.clamp_selected();

    let (tin, tcache, tout) = totals(&ans.used);
    let all_rate = ans.at_api_rates.map_or_else(|| NO_PRICE.to_string(), fmt_usd);

    let by = page.by;
    let selected = page.selected;
    let scroll = page.scroll;
    let num_spans = |u: &Used, base: Style| -> Vec<Span<'static>> {
        let rate = u.at_api_rates.map_or_else(|| NO_PRICE.to_string(), fmt_usd);
        let rate_style = if u.at_api_rates.is_some() { base } else { HOME_META.patch(base) };
        vec![
            Span::styled(format!("{:>in_w$}", fmt_tokens(u.input), in_w = in_w as usize), base),
            Span::styled("  ", base),
            Span::styled(format!("{:>cache_w$}", cache_pair(u.cache_read, u.cache_write), cache_w = cache_w as usize), base),
            Span::styled("  ", base),
            Span::styled(format!("{:>out_w$}", fmt_tokens(u.output), out_w = out_w as usize), base),
            Span::styled("  ", base),
            Span::styled(format!("{:>rate_w$}", rate, rate_w = rate_w as usize), rate_style),
        ]
    };

    {
        let rows = page.visible_rows();
        for (i, row) in rows.iter().enumerate().skip(scroll).take(body_room) {
            let is_sel = i == selected;
            let row_bg = if is_sel { Style::new().bg(HOME_SELECTED) } else { Style::new() };
            if is_sel {
                put(frame, x, y, w, Line::styled(" ".repeat(w as usize), row_bg));
            }
            let bar = if is_sel { Span::styled("│ ", home_key().patch(row_bg)) } else { Span::raw("  ") };
            let mut spans = vec![bar];
            let used_opt: Option<&Used> = match row {
                DisplayRow::Parent { used, expanded, .. } => {
                    let arrow = if by == By::Thread { "  " } else if *expanded { "▾ " } else { "▸ " };
                    spans.push(Span::styled(arrow, HOME_META.patch(row_bg)));
                    let label = cut(&used_label(used, &[by]), label_w.saturating_sub(4) as usize);
                    let lstyle = if by == By::Agent {
                        Style::new().fg(color(used.agent.as_deref().unwrap_or(""))).bold().patch(row_bg)
                    } else if by == By::Model && used.model.is_none() {
                        HOME_META.italic().patch(row_bg)
                    } else {
                        HOME_TEXT.patch(row_bg)
                    };
                    spans.push(Span::styled(label, lstyle));
                    Some(used)
                }
                DisplayRow::Child { thread } => {
                    spans.push(Span::styled("    ", row_bg));
                    let project = thread.project.as_deref().unwrap_or("");
                    let subs = thread.subs.filter(|n| *n > 0).map(|n| {
                        if n == 1 { "  with 1 helper".to_string() } else { format!("  with {n} helpers") }
                    }).unwrap_or_default();
                    let extra_w = if project.is_empty() { 0 } else { 2 + project.len() } + subs.len();
                    let title_room = (label_w.saturating_sub(6) as usize).saturating_sub(extra_w.min((label_w / 2) as usize));
                    let title = cut(&used_label(thread, &[By::Thread]), title_room.max(8));
                    spans.push(Span::styled(title, HOME_TEXT.patch(row_bg)));
                    if !project.is_empty() {
                        spans.push(Span::styled(format!("  {project}"), HOME_META.patch(row_bg)));
                    }
                    if !subs.is_empty() {
                        spans.push(Span::styled(subs, HOME_META.patch(row_bg)));
                    }
                    Some(thread)
                }
                DisplayRow::Loading => {
                    spans.push(Span::styled("    counting…", HOME_META.patch(row_bg)));
                    None
                }
            };
            let left_w: usize = spans.iter().map(Span::width).sum();
            let max_left = x + label_w;
            if left_w as u16 > label_w {
                let text = cut(&Line::from(spans.clone()).to_string(), label_w as usize);
                put(frame, x, y, label_w, Line::styled(text, HOME_TEXT.patch(row_bg)));
            } else {
                put(frame, x, y, max_left.saturating_sub(x), Line::from(spans));
            }
            if let Some(u) = used_opt && cols_w <= w {
                let ns = num_spans(u, HOME_TEXT.patch(row_bg));
                right(frame, x, y, w, Line::from(ns));
            }
            hit(app, x, y, w, 1, Hit::Page(HIT_ROW_BASE + i as u32));
            y += 1;
        }
    }

    if sum_fits && !rows_fit && page.error.is_none() && body_room > 0 {
        put(frame, x, y, w, Line::styled("    counting…", HOME_META));
        y += 1;
    }

    // `all` summary row, and how many rows stand out of sight
    if sum_fits && y < bottom {
        let len = page.visible_rows().len();
        let (long, short) = match (scroll, len.saturating_sub(scroll + body_room)) {
            (0, 0) => Default::default(),
            (0, below) => (format!(" · {below} more below"), format!(" ↓{below}")),
            (above, 0) => (format!(" · {above} more above"), format!(" ↑{above}")),
            (above, below) => (format!(" · {above} more above, {below} below"), format!(" ↑{above} ↓{below}")),
        };
        let says = [long, short].into_iter().find(|s| 7 + s.chars().count() <= label_w as usize).unwrap_or_default();
        put(frame, x, y, w, Line::styled(format!("    All{says}"), HOME_META));
        if cols_w <= w {
            let all_spans = vec![
                Span::styled(format!("{:>in_w$}", fmt_tokens(tin), in_w = in_w as usize), HOME_TEXT.bold()),
                Span::raw("  "),
                Span::styled(format!("{:>cache_w$}", tcache, cache_w = cache_w as usize), HOME_TEXT.bold()),
                Span::raw("  "),
                Span::styled(format!("{:>out_w$}", fmt_tokens(tout), out_w = out_w as usize), HOME_TEXT.bold()),
                Span::raw("  "),
                Span::styled(
                    format!("{:>rate_w$}", all_rate, rate_w = rate_w as usize),
                    if ans.at_api_rates.is_some() { HOME_TEXT.bold() } else { HOME_META },
                ),
            ];
            right(frame, x, y, w, Line::from(all_spans));
        }
        y += 1;
    }

    if notes_gap > 0 && y < bottom { y += 1; }
    for note in notes {
        if y >= bottom { break; }
        put(frame, x, y, w, Line::styled(cut(&note, w as usize), HOME_META));
        y += 1;
    }
}

impl Page for UsagePage {
    fn draw(&mut self, app: &App, frame: &mut Frame, area: Rect) {
        if let Some((lines, top)) = &mut self.decisions {
            let rows: Vec<_> = lines.iter().flat_map(|l| crate::view::wrap(l, usize::from(area.width.max(1)))).collect();
            *top = (*top).min(rows.len().saturating_sub(usize::from(area.height)));
            for (y, line) in (area.y..area.bottom()).zip(rows.into_iter().skip(*top)) {
                put(frame, area.x, y, area.width, Line::styled(line, HOME_TEXT));
            }
            return;
        }
        self.now = now_secs();
        render(self, app, frame, area, &offset);
    }

    fn hints(&self, _app: &App) -> (Line<'static>, Line<'static>) {
        let mut line = Line::default();
        if self.decisions.is_some() { return (Line::from("↑ ↓  scroll    Esc  back to Usage"), Line::default()); }
        let by_hint = format!("by {}", by_next_hint(self.by));
        let pairs = [
            ("Enter", "open"),
            ("Tab", by_hint.as_str()),
            ("↔", "days"),
            ("a", "ask all"),
            ("r", "count again"),
            ("e", "decisions"),
            ("Esc", "back"),
        ];
        for (i, (k, does)) in pairs.iter().enumerate() {
            if i > 0 { line.push_span("  "); }
            line.push_span(Span::styled((*k).to_string(), home_key().bold()));
            line.push_span(Span::styled(format!(" {does}"), HOME_META));
        }
        let right = if self.asking { Line::styled("asking…", home_key()) } else { Line::default() };
        (line, right)
    }

    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl { return Did::Passed; }
        if self.decisions.is_some() {
            if matches!(key.code, KeyCode::Up | KeyCode::Down) { self.scroll(app, key.code == KeyCode::Down); }
            if matches!(key.code, KeyCode::Esc | KeyCode::Char('e' | 'q')) { self.decisions = None; }
            return Did::Kept;
        }
        match key.code {
            KeyCode::Char('e') => {
                let root = app.session.root.clone();
                let tx = self.tx.clone();
                self.decisions = Some((vec!["Reading decisions…".into()], 0));
                thread::spawn(move || { let _ = tx.send(Msg::Decisions(mallee::factory::decisions(Some(&root)))); });
                Did::Kept
            }
            KeyCode::Esc | KeyCode::Char('q') => Did::Closed,
            KeyCode::Tab => {
                let i = BY_ALL.iter().position(|b| *b == self.by).unwrap_or(0);
                self.set_by(BY_ALL[(i + 1) % BY_ALL.len()]);
                Did::Kept
            }
            KeyCode::BackTab => {
                let i = BY_ALL.iter().position(|b| *b == self.by).unwrap_or(0);
                self.set_by(BY_ALL[(i + BY_ALL.len() - 1) % BY_ALL.len()]);
                Did::Kept
            }
            KeyCode::Left => {
                let i = DAY_CHOICES.iter().position(|d| *d == self.days).unwrap_or(2);
                self.set_days(DAY_CHOICES[i.saturating_sub(1)]);
                Did::Kept
            }
            KeyCode::Right => {
                let i = DAY_CHOICES.iter().position(|d| *d == self.days).unwrap_or(2);
                self.set_days(DAY_CHOICES[(i + 1).min(DAY_CHOICES.len() - 1)]);
                Did::Kept
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
                self.clamp_selected();
                Did::Kept
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected = self.selected.saturating_add(1);
                self.clamp_selected();
                Did::Kept
            }
            KeyCode::Home => {
                self.selected = 0;
                self.clamp_selected();
                Did::Kept
            }
            KeyCode::End => {
                self.selected = self.visible_rows().len().saturating_sub(1);
                self.clamp_selected();
                Did::Kept
            }
            KeyCode::PageUp => {
                self.selected = self.selected.saturating_sub(self.last_rows.max(1));
                self.clamp_selected();
                Did::Kept
            }
            KeyCode::PageDown => {
                self.selected = self.selected.saturating_add(self.last_rows.max(1));
                self.clamp_selected();
                Did::Kept
            }
            KeyCode::Enter => self.activate_selected(app),
            KeyCode::Char('a') => {
                self.ask_all();
                Did::Kept
            }
            KeyCode::Char('r') => {
                self.claude_hint = mallee::status_line::hint();
                self.count_again();
                self.load(false);
                self.load_children();
                Did::Kept
            }
            _ => Did::Passed,
        }
    }

    fn click(&mut self, app: &mut App, n: u32) -> Did {
        match n {
            HIT_DAY_1 => { self.set_days(1); Did::Kept }
            HIT_DAY_7 => { self.set_days(7); Did::Kept }
            HIT_DAY_30 => { self.set_days(30); Did::Kept }
            HIT_ASK => { self.ask_all(); Did::Kept }
            n if (HIT_BY_BASE..HIT_BY_BASE + BY_ALL.len() as u32).contains(&n) => {
                self.set_by(BY_ALL[(n - HIT_BY_BASE) as usize]);
                Did::Kept
            }
            n if n >= HIT_ROW_BASE => {
                let row = (n - HIT_ROW_BASE) as usize;
                let len = self.visible_rows().len();
                if row < len {
                    let was = self.selected;
                    self.selected = row;
                    self.clamp_selected();
                    if was == row { return self.activate_selected(app); }
                }
                Did::Kept
            }
            _ => Did::Kept,
        }
    }

    fn scroll(&mut self, _app: &mut App, down: bool) {
        if let Some((_, top)) = &mut self.decisions {
            *top = if down { top.saturating_add(1) } else { top.saturating_sub(1) };
            return;
        }
        if down {
            self.selected = self.selected.saturating_add(1);
        } else {
            self.selected = self.selected.saturating_sub(1);
        }
        self.clamp_selected();
    }

    fn tick(&mut self, _app: &mut App) -> (bool, Did) {
        let mut dirty = false;
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Decisions(lines) if self.decisions.is_some() => {
                    self.decisions = Some((lines, 0));
                    dirty = true;
                }
                Msg::Loaded { seq, days, by, checked_count, started_count, answer } if seq == self.seq && days == self.days && by == self.by => {
                    if checked_count && !started_count {
                        self.count_running = usage::counting().is_some();
                    }
                    match answer {
                        Ok(ans) => {
                            // Default to 7 days on initial open while 30 days is still counting. Only then: later the page stays put.
                            let seven = self.answer.is_none() && !self.picked_days && ans.days == 30 && ans.counted.is_some();
                            self.keeping_mark(|page| page.answer = Some(ans));
                            if seven {
                                self.days = 7;
                                self.load(false);
                            }
                            self.error = None;
                        }
                        Err(e) => self.error = Some(e),
                    }
                    dirty = true;
                }
                Msg::Children { seq, days, by, answer } if seq == self.child_seq && days == self.days && by == self.by => {
                    match answer {
                        Ok(ans) => self.keeping_mark(|page| page.children = Some((days, by, ans.used))),
                        Err(e) => self.error = Some(e),
                    }
                    dirty = true;
                }
                Msg::Counted(res) => {
                    self.quiet = false;
                    self.last_read = Some(Instant::now());
                    self.count_running = false;
                    self.progress = None;
                    if let Err(e) = res { self.error = Some(e); }
                    self.load(false);
                    self.load_children();
                    dirty = true;
                }
                _ => {}
            }
        }
        let now_asking = usage::asking();
        if now_asking != self.asking {
            let finished = self.asking && !now_asking;
            self.asking = now_asking;
            if finished {
                self.load(false);
                self.load_children();
            }
            dirty = true;
        }
        let now_progress = if self.quiet { None } else { usage::counting() };
        if now_progress != self.progress {
            self.progress = now_progress;
            if now_progress.is_some() { self.count_running = true; }
            dirty = true;
        }
        if (self.count_running || self.progress.is_some()) && self.last_poll.elapsed() >= REFRESH_WHILE_COUNTING {
            self.last_poll = Instant::now();
            self.load(false);
            self.load_children();
        }
        // (a page that is shut has no tick: it costs nothing)
        if !self.quiet && !self.count_running && usage::counting().is_none() && self.last_read.is_none_or(|at| at.elapsed() >= READ_AGAIN) {
            self.read_again();
        }
        let age = self.answer.as_ref().map_or_else(String::new, |a| updated(a.as_of, now_secs()));
        if age != self.age {
            self.age = age;
            dirty = true;
        }
        (dirty, Did::Kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use usage::{Cost, NotCounted, Plan};

    const NOW: i64 = 1_798_000_000;

    fn utc(_: i64) -> i64 { 0 }

    fn sample_answer(days: u32, counted: Option<u32>, near: bool, reached: bool, asked: bool) -> Answer {
        let codex_limit = Limit {
            name: "week".into(),
            used_percent: Some(if reached { 100.0 } else if near { 92.0 } else { 41.0 }),
            resets_at: Some(NOW + 172_800),
            reached,
            models: vec![],
            account: String::new(),
            from: "codex's session files",
            as_of: NOW,
        };
        let agy = if asked {
            Agent {
                name: "agy".into(),
                plans: vec![],
                limits: vec![Limit { name: "week".into(), used_percent: Some(23.0), resets_at: Some(NOW + 259_200), reached: false, models: vec![], account: String::new(), from: "agy's own answer", as_of: NOW - 60 }],
                limits_why: None,
                ask_failed: None,
            }
        } else {
            Agent { name: "agy".into(), plans: vec![], limits: vec![], limits_why: Some("not asked yet".into()), ask_failed: None }
        };
        let grok = if asked {
            Agent {
                name: "grok".into(),
                plans: vec![],
                limits: vec![Limit { name: "week".into(), used_percent: Some(40.0), resets_at: None, reached: false, models: vec![], account: String::new(), from: "grok's own answer", as_of: NOW - 60 }],
                limits_why: None,
                ask_failed: None,
            }
        } else {
            Agent { name: "grok".into(), plans: vec![], limits: vec![], limits_why: Some("not asked yet".into()), ask_failed: None }
        };
        Answer {
            as_of: NOW,
            days,
            by: vec![By::Agent],
            counted,
            agents: vec![
                Agent {
                    name: "claude".into(),
                    plans: vec![],
                    limits: vec![
                        Limit { name: "5 hours".into(), used_percent: Some(34.0), resets_at: Some(NOW + 3600), reached: false, models: vec![], account: String::new(), from: "claude's session files", as_of: NOW },
                        Limit { name: "week".into(), used_percent: Some(58.0), resets_at: Some(NOW + 86_400), reached: false, models: vec![], account: String::new(), from: "claude's session files", as_of: NOW },
                        Limit { name: "week".into(), used_percent: Some(12.0), resets_at: Some(NOW + 200_000), reached: false, models: vec![], account: "work".into(), from: "claude's session files", as_of: NOW },
                    ],
                    limits_why: None,
                    ask_failed: None,
                },
                Agent {
                    name: "codex".into(),
                    plans: vec![Plan { account: String::new(), name: "plus".into() }],
                    limits: vec![codex_limit],
                    limits_why: None,
                    ask_failed: None,
                },
                agy,
                grok,
                Agent { name: "opencode".into(), plans: vec![], limits: vec![], limits_why: Some("doesn't say".into()), ask_failed: None },
                Agent { name: "pi".into(), plans: vec![], limits: vec![], limits_why: Some("doesn't say".into()), ask_failed: None },
            ],
            at_api_rates: Some(217.44),
            no_price_for: vec!["glm-6".into()],
            no_model: 0,
            without: Some("Without glm-6: no price known.".into()),
            prices_of: Some("2026-12-23".into()),
            own_prices: None,
            own_wrong: None,
            plan_times: vec![],
            own_cost: vec![Cost { usd: 6.62, from: "opencode".into(), replies: 3 }, Cost { usd: 2.10, from: "pi".into(), replies: 2 }],
            used: vec![
                Used { agent: Some("claude".into()), input: 5_900_000, cache_read: 68_000_000, output: 1_400_000, at_api_rates: Some(150.48), ..Default::default() },
                Used { agent: Some("codex".into()), input: 3_300_000, cache_read: 26_300_000, output: 760_000, at_api_rates: Some(51.12), ..Default::default() },
                Used { agent: Some("opencode".into()), input: 346_000, cache_read: 1_800_000, output: 112_000, at_api_rates: None, ..Default::default() },
            ],
            not_counted: vec![NotCounted { machine: "box".into(), why: "its mallee is older".into() }],
        }
    }

    fn blank_page(ans: Answer) -> UsagePage {
        let (tx, rx) = mpsc::channel();
        UsagePage {
            decisions: None,
            days: ans.days,
            by: By::Agent,
            picked_days: true,
            answer: Some(ans),
            children: None,
            expanded: HashSet::new(),
            selected: 0,
            scroll: 0,
            last_rows: 10,
            seq: 1,
            child_seq: 0,
            count_running: false,
            asking: false,
            claude_hint: None,
            progress: None,
            last_poll: Instant::now(),
            last_read: Some(Instant::now()),
            quiet: false,
            age: String::new(),
            error: None,
            tx,
            rx,
            now: NOW,
        }
    }

    fn draw_text(page: &mut UsagePage, w: u16, h: u16) -> String {
        let (app, _tx) = crate::plan_comments::app();
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| render(page, &app, f, Rect::new(0, 0, w, h), &utc)).unwrap();
        t.backend().buffer().content.chunks(w as usize)
            .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn wide_view_matches_words_and_shows_unfolded_threads() {
        crate::plan_comments::alone("pages::usage::tests::wide_view_matches_words_and_shows_unfolded_threads", || {
            let mut page = blank_page(sample_answer(30, None, false, false, false));
            page.expanded.insert("claude".into());
            page.children = Some((30, By::Agent, vec![Used {
                agent: Some("claude".into()),
                project: Some("shop".into()),
                thread: Some("t1".into()),
                title: Some("Checkout in one step".into()),
                subs: Some(3),
                input: 4_000_000,
                cache_read: 44_600_000,
                output: 868_000,
                at_api_rates: Some(100.20),
                ..Default::default()
            }]));
            let screen = draw_text(&mut page, 120, 30);
            assert!(screen.contains("claude work") && screen.contains("codex Plus"));
            assert!(screen.contains("Tokens in") && screen.contains("At API rates"));
            assert!(screen.contains("Without glm-6: no price known."));
            assert!(screen.contains("the makers' public prices of 23 Dec, not a bill"));
            assert!(screen.contains("Checkout in one step") && screen.contains("shop") && screen.contains("with 3 helpers"));
            assert!(screen.contains("Cost the agents give themselves: opencode $6.62, pi $2.10"));
            assert!(screen.contains("Not counted: box, its mallee is older."));
            assert!(!screen.contains("context") && !screen.contains("0%"));
        });
    }

    #[test]
    fn narrow_view_groups_empty_limits_and_uses_in_header() {
        crate::plan_comments::alone("pages::usage::tests::narrow_view_groups_empty_limits_and_uses_in_header", || {
            let mut page = blank_page(sample_answer(30, None, true, false, false));
            let screen = draw_text(&mut page, 80, 24);
            assert!(screen.contains("agy, grok") && screen.contains("not asked yet"));
            assert!(screen.contains("opencode, pi") && screen.contains("don't say"));
            assert!(screen.contains("92%"));
            assert!(!screen.contains("Tokens in"));
            assert!(screen.contains("Thread") && screen.contains(" In "));
        });
    }

    #[test]
    fn counting_reached_and_asked_states_render_properly() {
        crate::plan_comments::alone("pages::usage::tests::counting_reached_and_asked_states_render_properly", || {
            let mut counting = blank_page(sample_answer(7, Some(12), false, false, false));
            counting.progress = Some((12, 30));
            counting.count_running = true;
            assert!(draw_text(&mut counting, 80, 24).contains("Counting, 12 of 30 days"));

            let mut reached = blank_page(sample_answer(30, None, true, true, false));
            let s = draw_text(&mut reached, 80, 24);
            assert!(s.contains("reached") && s.contains("goes on"));

            let mut asked = blank_page(sample_answer(30, None, false, false, true));
            let s = draw_text(&mut asked, 80, 24);
            assert!(s.contains("23%") && s.contains("40%") && s.contains("as of"));
            assert!(!s.contains("a ask all"));

            let mut asking = blank_page(sample_answer(30, None, false, false, false));
            asking.asking = true;
            let s = draw_text(&mut asking, 80, 24);
            assert!(s.contains("asking…") && !s.contains("a ask all"));

            let hint = "claude's limits before they're reached: mallee status-line on";
            let mut hinted = blank_page(sample_answer(30, None, false, false, false));
            hinted.claude_hint = Some(hint);
            let s = draw_text(&mut hinted, 120, 30);
            let lines: Vec<&str> = s.lines().collect();
            let claude_work = lines.iter().position(|l| l.contains("claude work")).unwrap();
            assert!(lines[claude_work + 1].contains(hint));
            assert!(!draw_text(&mut blank_page(sample_answer(30, None, false, false, false)), 120, 30).contains(hint));

            let times = |agent: &str, times: &str| usage::PlanTimes { agent: agent.into(), times: times.into() };
            let mut plans = blank_page(Answer { plan_times: vec![times("claude", "about 1.5"), times("codex", "about 2.6")], ..sample_answer(30, None, false, false, false) });
            assert!(draw_text(&mut plans, 120, 30).contains("claude about 1.5× its plan, codex about 2.6×"));
            plans.days = 7;
            assert!(!draw_text(&mut plans, 120, 30).contains("its plan"), "a plan's price is a month's");

            let mut no_model = blank_page(Answer {
                by: vec![By::Model],
                used: vec![Used { model: None, input: 1000, output: 500, at_api_rates: None, ..Default::default() }],
                without: Some("Without requests that name no model: no price known.".into()),
                ..sample_answer(30, None, false, false, false)
            });
            no_model.by = By::Model;
            let s = draw_text(&mut no_model, 120, 30);
            // (the line under the sum has both words too: this is its row)
            assert!(s.lines().any(|l| l.contains(usage::NO_MODEL) && l.contains(NO_PRICE) && !l.contains("Without")), "{s}");
        });
    }

    #[test]
    fn a_limits_time_is_whole_at_80_columns() {
        crate::plan_comments::alone("pages::usage::tests::a_limits_time_is_whole_at_80_columns", || {
            let mut answer = sample_answer(30, None, false, false, true);
            let agy = answer.agents.iter_mut().find(|a| a.name == "agy").unwrap();
            let of = |models: &str, reached| Limit { name: "5 hours".into(), used_percent: Some(if reached { 100.0 } else { 23.0 }), resets_at: Some(NOW + 4 * 86_400), reached, models: models.split(' ').map(String::from).collect(), account: String::new(), from: "agy's own answer", as_of: NOW - 86_400 };
            agy.limits = vec![of("gemini", true), of("claude gpt", false)];
            let times: Vec<String> = agy.limits.iter().map(|l| limit_time(l, NOW, &utc)).collect();
            let mut page = blank_page(answer);
            for w in [80, 100, 140] {
                let s = draw_text(&mut page, w, 40);
                for time in &times { assert!(s.contains(time.as_str()), "{w}: {time}\n{s}"); }
                assert!(s.contains("5 hours (") && s.contains("reached") && s.contains("23%"), "{w}: {s}");
            }
        });
    }

    /// Every limit known: ten of them, and a line for the two that don't say.
    fn all_known() -> Answer {
        let mut answer = sample_answer(30, None, false, false, true);
        for a in answer.agents.iter_mut().filter(|a| matches!(a.name.as_str(), "codex" | "agy")) {
            let mut one = a.limits[0].clone();
            one.name = "5 hours".into();
            a.limits.push(one);
            if a.name == "agy" { a.limits.extend(a.limits.clone()); }
        }
        answer
    }

    #[test]
    fn three_agents_stand_in_the_table_at_80_by_24_with_every_limit_known() {
        crate::plan_comments::alone("pages::usage::tests::three_agents_stand_in_the_table_at_80_by_24_with_every_limit_known", || {
            // (the page has less than the window's 24 rows: its keys stand under it)
            for h in [24, 22, 20] {
                let s = draw_text(&mut blank_page(all_known()), 80, h);
                for usd in ["$150.48", "$51.12", "$217.44"] { assert!(s.contains(usd), "{h}: {usd}\n{s}"); }
                assert!(s.lines().any(|l| l.contains("▸ opencode")) && s.contains("Without glm-6") && s.contains("Not counted: box"), "{h}\n{s}");
                assert!(!s.contains("more in a larger window") && s.contains("40%"), "{h}: every limit is there\n{s}");
            }
            assert!(!draw_text(&mut blank_page(all_known()), 80, 20).contains("Cost the agents give"));
            // smaller still, the limits give way, and say so
            let s = draw_text(&mut blank_page(all_known()), 80, 16);
            assert!(s.lines().any(|l| l.contains("▸ opencode")) && s.contains("and 5 more in a larger window"), "{s}");
            assert!(draw_text(&mut blank_page(all_known()), 80, 40).contains("Cost the agents give"));
            assert!(draw_text(&mut blank_page(all_known()), 80, 10).contains("limits: in a larger window"));
        });
    }

    #[test]
    fn the_marked_row_is_in_sight_and_the_others_are_told_of() {
        crate::plan_comments::alone("pages::usage::tests::the_marked_row_is_in_sight_and_the_others_are_told_of", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let mut answer = all_known();
            for name in ["agy", "grok", "pi"] { answer.used.push(Used { agent: Some(name.into()), input: 1000, output: 500, at_api_rates: Some(0.5), ..Default::default() }); }
            let mut page = blank_page(answer);
            let marked = |s: &str| s.lines().find(|l| l.contains("│ ▸ ")).map(str::to_string).unwrap_or_else(|| panic!("no mark\n{s}"));
            let s = draw_text(&mut page, 80, 20);
            assert!(marked(&s).contains("claude") && s.contains("All · 3 more below"), "{s}");
            for name in ["codex", "opencode", "agy", "grok", "pi"] {
                page.key(&mut app, KeyCode::Down.into());
                let s = draw_text(&mut page, 80, 20);
                assert!(marked(&s).contains(name), "{name}\n{s}");
                if name == "agy" { assert!(s.contains("All · 1 more above, 2 below"), "{s}"); }
            }
            assert!(draw_text(&mut page, 80, 20).contains("All · 3 more above"));
            for (w, says) in [(60, "    All ↑3"), (36, "    All")] { let s = draw_text(&mut page, w, 20); assert!(s.contains(says), "{w}\n{s}"); }
            // a larger window has them all again
            let s = draw_text(&mut page, 80, 50);
            assert!(marked(&s).contains("pi") && s.contains("▸ claude") && !s.contains("more above"), "{s}");
        });
    }

    #[test]
    fn a_broken_prices_toml_stops_no_agent_and_no_rule() {
        crate::plan_comments::alone("pages::usage::tests::a_broken_prices_toml_stops_no_agent_and_no_rule", || {
            let dir = std::path::PathBuf::from(std::env::var("XDG_CONFIG_HOME").unwrap()).join("mallee");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("models.toml"), "\"claude:*fable*\" = \"never\"\n").unwrap();
            for broken in ["[prices\n", "[prices.glm-5.1]\n\"claude:*opus*\" = \"never\"\n"] {
                std::fs::write(dir.join("prices.toml"), broken).unwrap();
                let rules = mallee::models::load().unwrap();
                assert!(mallee::models::allow_with(&rules, "claude", "opus").is_ok() && mallee::models::allow_with(&rules, "claude", "fable").is_err(), "{broken}");
                assert!(mallee::models::may_start("codex", "", false).is_ok(), "{broken}");
                let says = mallee::used::so_far(30, &[By::Agent]).unwrap().own_wrong.unwrap();
                assert!(says.starts_with("prices.toml") && says.contains("(line 1)"), "{says}");
            }
        });
    }

    #[test]
    fn numbers_stand_under_no_choice_they_are_not_of() {
        crate::plan_comments::alone("pages::usage::tests::numbers_stand_under_no_choice_they_are_not_of", || {
            let mut page = blank_page(sample_answer(30, None, false, false, false));
            page.by = By::Project;
            let s = draw_text(&mut page, 120, 30);
            assert!(s.contains("$217.44") && s.contains("counting…") && !s.contains("$150.48") && !s.contains("Other folders"), "{s}");
            page.days = 7;
            let s = draw_text(&mut page, 120, 30);
            assert!(s.contains("counting…") && !s.contains("$217.44") && !s.contains("Without glm-6") && !s.contains("$6.62") && s.contains("34%"), "{s}");
            page.error = Some("no such file".into());
            let s = draw_text(&mut page, 120, 30);
            assert!(s.contains("no such file") && !s.contains("counting…") && !s.contains("$217.44"), "{s}");
            // an agent's threads that couldn't be read
            let mut page = blank_page(sample_answer(30, None, false, false, false));
            page.expanded.insert("claude".into());
            assert!(draw_text(&mut page, 120, 30).contains("counting…"));
            page.error = Some("no such file".into());
            let s = draw_text(&mut page, 120, 30);
            assert!(s.contains("no such file") && !s.contains("counting…") && s.contains("$150.48"), "{s}");
        });
    }

    #[test]
    fn keys_switch_groupings_and_days() {
        crate::plan_comments::alone("pages::usage::tests::keys_switch_groupings_and_days", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let mut page = blank_page(sample_answer(30, None, false, false, false));
            page.key(&mut app, KeyCode::Tab.into());
            assert_eq!(page.by, By::Project);
            page.key(&mut app, KeyCode::BackTab.into());
            assert_eq!(page.by, By::Agent);
            page.key(&mut app, KeyCode::Left.into());
            assert_eq!(page.days, 7);
            page.key(&mut app, KeyCode::Left.into());
            assert_eq!(page.days, 1);
            assert_eq!(page.key(&mut app, KeyCode::Esc.into()), Did::Closed);
        });
    }

    #[test]
    fn new_numbers_keep_the_marked_row_and_say_how_old_they_are() {
        crate::plan_comments::alone("pages::usage::tests::new_numbers_keep_the_marked_row_and_say_how_old_they_are", || {
            let (mut app, _tx) = crate::plan_comments::app();
            let mut page = blank_page(sample_answer(30, None, false, false, false));
            page.selected = 1;
            let marked = page.marked();
            let mut newer = sample_answer(30, None, false, false, false);
            newer.used.reverse();
            page.tx.send(Msg::Loaded { seq: page.seq, days: 30, by: By::Agent, checked_count: false, started_count: false, answer: Ok(newer) }).unwrap();
            page.tick(&mut app);
            assert!(marked.is_some() && page.marked() == marked, "{marked:?} {:?}", page.marked());
            for (old, says) in [(9, "updated just now"), (40, "updated 40 s ago"), (200, "updated 3 min ago"), (7300, "updated 2 h ago"), (200_000, "updated 2 d ago")] {
                page.now = NOW + old;
                let s = draw_text(&mut page, 80, 24);
                assert!(s.lines().next().unwrap().contains(says), "{s}");
            }
        });
    }


    #[test]
    fn today_after_midnight_is_counted_at_once_and_says_so() {
        crate::plan_comments::alone("pages::usage::tests::today_after_midnight_is_counted_at_once_and_says_so", || {
            let (mut app, _tx) = crate::plan_comments::app();
            // opened the next morning: the first tick reads what is new
            let mut opened = blank_page(sample_answer(30, None, false, false, false));
            opened.last_read = None;
            opened.tick(&mut app);
            assert!(opened.quiet);
            // and so does picking other days, not 15 s later
            let mut page = blank_page(sample_answer(30, None, false, false, false));
            page.set_days(1);
            assert!(page.last_read.is_none());
            page.answer = Some(sample_answer(1, Some(0), false, false, false));
            let s = draw_text(&mut page, 80, 24);
            let top = s.lines().next().unwrap();
            assert!(top.contains("Counting, 0 of 30 days") && !top.contains("updated"), "{s}");
        });
    }

}
