//! All worktrees of one project across machines: grouped by state, searchable, with a detail pane below.
//! Uses only what is already in memory (`worktrees::entries`, `groups`, `shown`, `App::places_of`, `App::tree`).
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use mallee::alone;
use mallee::places::Worktree;
use mallee::sub::State;
use mallee::worktrees::{self, Entry, Key, Why};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};

use super::{Did, Page, keys};
use crate::sidebar::{Item, Thread, state_mark, worktrees as sb_wt};
use crate::view::{HOME_META, HOME_SELECTED, HOME_TEXT, accent, agent_mark, branch, cut, dim, hit, home_key, middle, put};
use crate::{App, Hit};

mod delete;

const HIT_FIND: u32 = 1;
const HIT_NEW: u32 = 2;
const HIT_ROW: u32 = 1 << 28;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Busy,
    Rest,
    Empty,
}

impl Part {
    const ALL: [Self; 3] = [Self::Busy, Self::Rest, Self::Empty];

    fn label(self) -> &'static str {
        match self {
            Self::Busy => "Waiting or working",
            Self::Rest => "At rest",
            Self::Empty => "No threads",
        }
    }
}

#[derive(Clone, Debug)]
struct RowData {
    part: Part,
    entry: Entry,
    name: String,
    added: u64,
    deleted: u64,
    ahead: u64,
    active: Option<i64>,
    stacked_on: String,
    threads: Vec<DetailRow>,
}

#[derive(Clone, Debug)]
struct DetailRow {
    title: String,
    agent: String,
    state: State,
    depth: usize,
    place: String,
    said: String,
    active: Option<i64>,
}

struct Snapshot {
    total: usize,
    rows: Vec<RowData>,
}

pub fn open(app: &mut App, project: &str) -> Option<Box<dyn Page>> {
    app.read_trees(project);
    // The new sidebar does not display stack ancestry. Pay for it only on this page.
    if app.layout.new_layout && project == app.sidebar_root() && app.stack.is_empty() {
        let _ = app.read_stack();
    }
    let _ = app.refresh_machines.try_send(());
    Some(Box::new(WorktreesPage {
        project: project.to_owned(),
        picked: None,
        picked_at: 0,
        list_rows: 8,
        query: String::new(),
        finding: false,
        renaming: None,
        deleting: None,
        there: true,
        range: (0, 0, 0),
        shown_keys: Vec::new(),
    }))
}

struct WorktreesPage {
    project: String,
    picked: Option<Key>,
    picked_at: usize,
    list_rows: usize,
    query: String,
    finding: bool,
    renaming: Option<(Key, String)>,
    /// the one asked to be deleted, wherever the cursor is; `there` while the list has it
    deleting: Option<delete::Delete>,
    there: bool,
    range: (usize, usize, usize),
    shown_keys: Vec<Key>,
}

fn short_name(name: &str, project: &str, main: bool, has_label: bool) -> String {
    if main && !has_label {
        return "main checkout".into();
    }
    let repo = project.rsplit('/').next().unwrap_or(project);
    name.strip_prefix(repo).and_then(|n| n.strip_prefix('.')).unwrap_or(name).to_owned()
}

fn age(at: i64, now: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    match (now - at).max(0) {
        0..120 => "now".into(),
        s @ 120..3600 => format!("{} min", s / 60),
        s @ 3600..86400 => format!("{} h", s / 3600),
        86400..172800 => "1 day".into(),
        s => format!("{} days", s / 86400),
    }
}

fn collect_meta(threads: &[Thread], out: &mut HashMap<String, (String, String)>) {
    fn walk(t: &Thread, idx: &mut usize, out: &mut HashMap<String, (String, String)>) {
        let raw = sb_wt::id(&t.row.item);
        let id = if raw.is_empty() { format!("\0{}", *idx) } else { raw };
        *idx += 1;
        out.insert(id, (t.row.label.clone(), t.row.subtitle.clone().unwrap_or_default()));
        for c in &t.children {
            walk(c, idx, out);
        }
    }
    let mut idx = 0;
    for t in threads {
        walk(t, &mut idx, out);
    }
}

fn build_snapshot(
    project: &str,
    places: &[mallee::places::Machine],
    threads: &[Thread],
    stack: &[mallee_branches::stack::Layer],
    folds: &worktrees::Folds,
) -> Snapshot {
    let agents = sb_wt::agents(threads);
    let mut meta = HashMap::new();
    collect_meta(threads, &mut meta);
    let entries = worktrees::entries(places, &agents);
    let groups = worktrees::groups(places, &agents, None, folds);
    let wt_by_branch: HashMap<String, String> = entries
        .iter()
        .filter(|e| !e.branch.is_empty())
        .map(|e| {
            let wt = App::tree(places, &e.key);
            let label = short_name(&e.name, project, e.main, wt.as_ref().is_some_and(|w| w.label.is_some()));
            (e.branch.clone(), label)
        })
        .collect();
    let stack_branches: std::collections::HashSet<&str> = stack.iter().map(|l| l.branch.as_str()).collect();

    let mut rows = Vec::with_capacity(entries.len());
    for entry in entries {
        let wt: Option<Worktree> = App::tree(places, &entry.key);
        let has_label = wt.as_ref().is_some_and(|w| w.label.is_some());
        let name = short_name(&entry.name, project, entry.main, has_label);
        let (added, deleted, ahead) = match &wt {
            Some(w) if !entry.unreachable => (w.added, w.deleted, w.ahead),
            _ => (0, 0, 0),
        };
        let group = groups.trees.iter().find(|g| g.key.as_ref() == Some(&entry.key));
        let has_threads = group.is_some_and(|g| !g.threads.is_empty() || !g.earlier.is_empty());
        let part = if entry.waiting > 0 || entry.running > 0 {
            Part::Busy
        } else if has_threads {
            Part::Rest
        } else {
            Part::Empty
        };
        let active = group.and_then(|g| g.threads.iter().chain(&g.earlier).filter_map(|r| r.agent.active).max());
        let stacked_on = if !entry.key.machine.is_empty() {
            String::new()
        } else {
            stack
                .iter()
                .find(|l| !entry.branch.is_empty() && l.branch == entry.branch && !l.parent.is_empty())
                .and_then(|l| {
                    wt_by_branch.get(l.parent.as_str()).cloned()
                        .or_else(|| stack_branches.contains(l.parent.as_str()).then(|| l.parent.clone()))
                })
                .unwrap_or_default()
        };

        let shown = worktrees::shown(&entry.key, &agents);
        let mut detail = Vec::new();
        for (a, why) in shown.agents {
            let (title, said) = meta.get(&a.id).cloned().unwrap_or_else(|| (a.agent.clone(), String::new()));
            let place = if why == Why::WithParent {
                a.at.as_ref()
                    .and_then(|k| App::tree(places, k).map(|w| short_name(&w.name, project, w.main, w.label.is_some())))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let depth = usize::from(a.parent.is_some());
            detail.push(DetailRow { title, agent: a.agent.clone(), state: a.state, depth, place, said, active: a.active });
        }
        rows.push(RowData { part, entry, name, added, deleted, ahead, active, stacked_on, threads: detail });
    }
    let total = rows.len();
    Snapshot { total, rows }
}

fn filter_rows<'a>(snap: &'a Snapshot, query: &str) -> Vec<&'a RowData> {
    if query.trim().is_empty() {
        return snap.rows.iter().collect();
    }
    snap.rows
        .iter()
        .filter(|r| worktrees::matches(&r.entry, query) || r.threads.iter().any(|t| mallee::fits(query, &t.title)))
        .collect()
}

fn ordered_rows<'a>(rows: Vec<&'a RowData>) -> Vec<&'a RowData> {
    let mut out = Vec::with_capacity(rows.len());
    for part in Part::ALL {
        for r in &rows {
            if r.part == part {
                out.push(*r);
            }
        }
    }
    out
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[derive(Clone, Copy)]
struct Cols {
    wide: bool,
    name: usize,
    branch: usize,
    agents: usize,
    add: usize,
    del: usize,
    commits: usize,
    pr: usize,
    active: usize,
    stacked: usize,
}

impl Cols {
    fn fit(width: usize, rows: &[&RowData]) -> Self {
        let wide = width >= 100;
        let add = rows.iter().filter(|r| r.added > 0).map(|r| 1 + r.added.to_string().len()).max().unwrap_or(0).max(3);
        let del = rows.iter().filter(|r| r.deleted > 0).map(|r| 1 + r.deleted.to_string().len()).max().unwrap_or(0).max(3);
        let agents = if wide { 18 } else { 11 };
        let commits = if wide { 8 } else { 0 };
        let pr = if wide { 7 } else { 0 };
        let active = 6;
        let stacked = if wide { 12 } else { 0 };
        let fixed = 2 + agents + 1 + add + 1 + del + 1 + active
            + if wide { commits + 1 + pr + 1 + stacked + 1 } else { 0 }
            + 2; // gaps after name & branch
        let flex = width.saturating_sub(fixed).max(16);
        let name = (flex * 45 / 100).max(12).min(flex.saturating_sub(8));
        let branch = flex.saturating_sub(name);
        Self { wide, name, branch, agents, add, del, commits, pr, active, stacked }
    }
}

fn highlight_spans(text: &str, query: &str, base: Style) -> Vec<Span<'static>> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![Span::styled(text.to_owned(), base)];
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let lower = text.to_lowercase();
    if lower.len() != text.len() || text.char_indices().zip(lower.char_indices()).any(|((a, _), (b, _))| a != b) {
        return vec![Span::styled(text.to_owned(), base)];
    }
    let mut hits = vec![false; text.len()];
    for w in words {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(w) {
            let start = from + pos;
            let end = (start + w.len()).min(hits.len());
            for h in &mut hits[start..end] { *h = true; }
            from = start + w.len().max(1);
        }
    }
    if hits.len() != text.len() || !hits.iter().any(|&h| h) {
        return vec![Span::styled(text.to_owned(), base)];
    }
    let (mut spans, mut i) = (Vec::new(), 0);
    while i < text.len() {
        let on = hits[i];
        let mut j = i + 1;
        while j < text.len() && hits[j] == on { j += 1; }
        if text.is_char_boundary(i) && text.is_char_boundary(j) {
            spans.push(Span::styled(text[i..j].to_owned(), if on { base.fg(Color::Yellow).bold() } else { base }));
        }
        i = j;
    }
    spans
}

fn agent_spans(entry: &Entry, max_w: usize, max_agents: usize, bg: Option<Color>) -> Vec<Span<'static>> {
    let patch = |s: Style| match bg { Some(c) => s.bg(c), None => s };
    if entry.unreachable {
        return vec![Span::styled(cut("no answer", max_w), patch(dim()))];
    }
    let mut spans = Vec::new();
    let mut used = 0usize;
    let mut drawn = 0usize;
    let shown = entry.agents.len().min(max_agents);
    for (i, (agent, state)) in entry.agents[..shown].iter().enumerate() {
        let mark = agent_mark(agent);
        let gap = 2usize.saturating_sub(mark.width());
        let st = state_mark(*state);
        let need = mark.width() + gap + st.width() + usize::from(i + 1 < shown);
        if used + need > max_w { break; }
        spans.push(Span::styled(mark.content, patch(mark.style)));
        if gap > 0 { spans.push(Span::styled(" ".repeat(gap), patch(Style::new()))); }
        spans.push(Span::styled(st.content, patch(st.style)));
        if i + 1 < shown { spans.push(Span::styled(" ", patch(Style::new()))); }
        used += need;
        drawn += 1;
    }
    let rest = entry.agents.len().saturating_sub(drawn);
    if rest > 0 {
        let tag = format!(" +{rest}");
        if used + tag.len() <= max_w {
            used += tag.len();
            spans.push(Span::styled(tag, patch(dim())));
        }
    }
    if used < max_w {
        spans.push(Span::styled(" ".repeat(max_w - used), patch(Style::new())));
    }
    spans
}

fn draw_row(r: &RowData, cols: Cols, width: usize, query: &str, selected: bool, now: i64) -> Line<'static> {
    let bg = selected.then_some(HOME_SELECTED);
    let patch = |s: Style| match bg { Some(c) => s.bg(c), None => s };
    let text = if selected { HOME_TEXT.bold() } else if r.entry.unreachable { dim() } else { HOME_TEXT };
    let meta = if selected { Style::new().fg(Color::Indexed(252)) } else { dim() };
    let mut spans = vec![if selected { Span::styled("▌ ", patch(Style::new().fg(accent()))) } else { Span::styled("  ", patch(Style::new())) }];

    let machine = if r.entry.key.machine.is_empty() { String::new() } else { format!(" · {}", r.entry.key.machine) };
    let mw = Span::raw(&machine).width();
    // Cut the name before dropping " · <machine>" so remote hosts stay readable.
    let shown_name = if mw > 0 && cols.name > mw {
        format!("{}{machine}", cut(&r.name, cols.name - mw))
    } else {
        cut(&format!("{}{machine}", r.name), cols.name)
    };
    let nw = Span::raw(&shown_name).width();
    spans.extend(highlight_spans(&shown_name, query, patch(if r.entry.unreachable && !selected { dim() } else { text.bold() })));
    spans.push(Span::styled(" ".repeat(cols.name.saturating_sub(nw) + 1), patch(Style::new())));

    let br = cut(&r.entry.branch, cols.branch);
    let bw = Span::raw(&br).width();
    spans.extend(highlight_spans(&br, query, patch(meta)));
    spans.push(Span::styled(" ".repeat(cols.branch.saturating_sub(bw) + 1), patch(Style::new())));

    spans.extend(agent_spans(&r.entry, cols.agents, if cols.wide { 3 } else { 2 }, bg));
    spans.push(Span::styled(" ", patch(Style::new())));

    let add_s = if r.added > 0 { format!("+{}", r.added) } else { String::new() };
    let del_s = if r.deleted > 0 { format!("\u{2212}{}", r.deleted) } else { String::new() };
    spans.push(Span::styled(format!("{add_s:>w$}", w = cols.add), patch(Style::new().fg(if r.entry.unreachable && !selected { Color::DarkGray } else { Color::Green }))));
    spans.push(Span::styled(" ", patch(Style::new())));
    spans.push(Span::styled(format!("{del_s:>w$}", w = cols.del), patch(Style::new().fg(if r.entry.unreachable && !selected { Color::DarkGray } else { Color::Red }))));

    if cols.wide {
        let up = if r.ahead > 0 { format!("↑{}", r.ahead) } else { String::new() };
        spans.push(Span::styled(format!(" {:>w$}", up, w = cols.commits), patch(meta)));
        spans.push(Span::styled(format!(" {:>w$}", "", w = cols.pr), patch(meta)));
    }
    let act = r.active.map(|t| age(t, now)).unwrap_or_default();
    spans.push(Span::styled(format!(" {:>w$}", act, w = cols.active), patch(meta)));
    if cols.wide {
        let st = cut(&r.stacked_on, cols.stacked);
        let sw = Span::raw(&st).width();
        spans.push(Span::styled(format!(" {st}{}", " ".repeat(cols.stacked.saturating_sub(sw))), patch(meta)));
    }
    let used: usize = spans.iter().map(Span::width).sum();
    if used < width {
        spans.push(Span::styled(" ".repeat(width - used), patch(Style::new())));
    }
    Line::from(spans)
}

fn draw_header(cols: Cols) -> Line<'static> {
    let mut s = format!("  {:<nw$} {:<bw$} {:<aw$} {:>cw$}", "Worktree", "Branch", "Agents", "Changes", nw = cols.name, bw = cols.branch, aw = cols.agents, cw = cols.add + 1 + cols.del);
    if cols.wide {
        s.push_str(&format!(" {:>cm$} {:<pw$}", "Commits", "PR", cm = cols.commits, pw = cols.pr));
    }
    s.push_str(&format!(" {:>ac$}", "Active", ac = cols.active));
    if cols.wide {
        s.push_str(&format!(" {:<sw$}", "Stacked on", sw = cols.stacked));
    }
    Line::styled(s, dim())
}

fn resolve_picked(picked: Option<&Key>, picked_at: usize, shown: &[Key], filtering: bool) -> (Option<Key>, usize) {
    if shown.is_empty() { return (None, 0); }
    if let Some(k) = picked && let Some(i) = shown.iter().position(|x| x == k) {
        return (Some(k.clone()), i);
    }
    let i = if filtering { 0 } else { picked_at.min(shown.len() - 1) };
    (Some(shown[i].clone()), i)
}

fn detail_lines(threads: &[DetailRow], max_t: usize) -> (usize, usize) {
    let more = threads.len().saturating_sub(max_t);
    let shown = if more > 0 && max_t > 0 { max_t - 1 } else { threads.len().min(max_t) };
    (shown, threads.len().saturating_sub(shown))
}

impl WorktreesPage {
    fn move_by(&mut self, delta: isize) {
        if self.shown_keys.is_empty() { return; }
        let at = self.picked.as_ref().and_then(|k| self.shown_keys.iter().position(|x| x == k)).unwrap_or(self.picked_at) as isize;
        let next = (at + delta).clamp(0, self.shown_keys.len() as isize - 1) as usize;
        self.picked = Some(self.shown_keys[next].clone());
        self.picked_at = next;
    }

    fn selected_wt(&self, app: &App) -> Option<(Key, Worktree)> {
        let key = self.picked.clone()?;
        let (_, projects) = app.left_tree();
        let wt = App::tree(&app.places_of(&projects, &self.project), &key)?;
        Some((key, wt))
    }

    fn focus_selected(&self, app: &mut App) -> Did {
        let Some((key, _)) = self.selected_wt(app) else { app.session.note = "it is gone".into(); return Did::Kept };
        let project = self.project.clone();
        app.later = Some(Box::new(move |app| app.focus_on(project, key)));
        Did::Closed
    }

    fn open_selected(&self, app: &mut App) -> Did {
        let Some((key, wt)) = self.selected_wt(app) else { app.session.note = "it is gone".into(); return Did::Kept };
        app.later = Some(Box::new(move |app| {
            app.left_at = None;
            if key.machine.is_empty() { app.switch_checkout(key.path.into()); }
            else { app.go_there(&format!("{}@{}", wt.name, key.machine)); }
        }));
        Did::Closed
    }

    fn new_wt(&self, app: &mut App) -> Did {
        let project = self.project.clone();
        app.later = Some(Box::new(move |app| {
            app.left_at = Some(Item::Project(project));
            app.open_new_wt();
        }));
        Did::Closed
    }

    fn handle_find_key(&mut self, key: KeyEvent) -> Did {
        match key.code {
            KeyCode::Esc => { self.finding = false; self.query.clear(); }
            KeyCode::Up => self.move_by(-1),
            KeyCode::Down => self.move_by(1),
            KeyCode::Backspace => { self.query.pop(); }
            KeyCode::Char(c) => self.query.push(c),
            _ => return Did::Passed,
        }
        Did::Kept
    }
}

impl Page for WorktreesPage {
    fn draw(&mut self, app: &App, frame: &mut Frame, area: Rect) {
        if area.width == 0 || area.height == 0 { return; }
        let (x, mut y, w) = (area.x, area.y, area.width as usize);
        let (_, projects) = app.left_tree();
        let places = app.places_of(&projects, &self.project);
        let proj = projects.iter().find(|p| p.path == self.project);
        let empty_folds = worktrees::Folds::new();
        let (threads, folds) = proj.map_or((&[][..], &empty_folds), |p| (p.threads.as_slice(), &p.wt_folds));
        // app.stack belongs only to the checkout in hand's project.
        let stack: &[_] = if self.project == app.sidebar_root() { &app.stack } else { &[] };
        let snap = build_snapshot(&self.project, &places, threads, stack, folds);
        self.there = self.deleting.as_ref().is_none_or(|d| snap.rows.iter().any(|r| r.entry.key == *d.key_of()));
        let filtered = ordered_rows(filter_rows(&snap, &self.query));
        let total = snap.total;
        let matched = filtered.len();

        // Top row: title + count + actions, or find bar when active.
        if self.finding || !self.query.is_empty() {
            let cursor = if self.finding { "▍" } else { "" };
            let right = format!("{matched} of {total}");
            let rw = right.len() as u16;
            put(frame, x, y, area.width.saturating_sub(rw + 2), Line::from(vec![Span::styled("⌕ ", Style::new().fg(accent())), Span::styled(format!("{}{cursor}", self.query), HOME_TEXT)]));
            put(frame, x + area.width.saturating_sub(rw), y, rw, Line::styled(right, dim()));
        } else {
            let pname = self.project.rsplit('/').next().unwrap_or(&self.project);
            let left = Line::from(vec![Span::styled("Worktrees", HOME_TEXT.bold()), Span::styled(format!("  {pname} · {total}"), dim())]);
            let right = Line::from(vec![Span::styled("⌕ ", dim()), Span::styled("find", dim()), Span::raw("   "), Span::styled("n", home_key().bold()), Span::styled(" new worktree", HOME_META)]);
            let rw = right.width() as u16;
            let show_right = left.width() as u16 + 2 + rw <= area.width;
            put(frame, x, y, if show_right { area.width.saturating_sub(rw + 2) } else { area.width }, left);
            if show_right {
                put(frame, x + area.width - rw, y, rw, right);
                hit(app, x + area.width - rw, y, 6, 1, Hit::Page(HIT_FIND));
                hit(app, x + area.width - 14, y, 14, 1, Hit::Page(HIT_NEW));
            }
        }
        y += if area.height >= 16 { 2 } else { 1 };
        if y >= area.y + area.height { return; }

        let cols = Cols::fit(w, &filtered);
        put(frame, x, y, area.width, draw_header(cols));
        y += 1;
        if y >= area.y + area.height { return; }

        self.shown_keys = filtered.iter().map(|r| r.entry.key.clone()).collect();
        let (next_picked, selected_idx) = resolve_picked(self.picked.as_ref(), self.picked_at, &self.shown_keys, !self.query.trim().is_empty());
        self.picked = next_picked;
        self.picked_at = selected_idx;

        let avail = (area.y + area.height).saturating_sub(y) as usize;
        // Keep at least 8 rows for the list; give the detail pane up to 6 thread rows when height allows.
        let detail_h = if avail >= 16 { 8.min(avail - 8) } else if avail >= 12 { (avail - 8).min(4) } else { 0 };
        let detail_h = self.deleting.as_ref().map_or(detail_h, |d| (d.height(area.width) as usize).min(avail));
        let list_h = avail.saturating_sub(detail_h);
        self.list_rows = list_h.max(1);

        let now = now_secs();
        let mut drawn_lines: Vec<(Option<usize>, Line<'static>)> = Vec::new();
        let mut last_part: Option<Part> = None;
        for (i, r) in filtered.iter().enumerate() {
            if last_part != Some(r.part) {
                if last_part.is_some() { drawn_lines.push((None, Line::default())); }
                drawn_lines.push((None, Line::styled(format!("  {}", r.part.label()), HOME_META.bold())));
                last_part = Some(r.part);
            }
            drawn_lines.push((Some(i), draw_row(r, cols, w, &self.query, i == selected_idx, now)));
        }
        let mut visible = Vec::new();
        if filtered.is_empty() {
            let msg = if !self.query.trim().is_empty() { "No matching worktrees." } else { "No worktrees." };
            put(frame, x, y + 1, area.width, Line::styled(format!("  {msg}"), dim()));
        } else {
            let sel_line = drawn_lines.iter().position(|(i, _)| *i == Some(selected_idx)).unwrap_or(0);
            let start = sel_line.saturating_sub(list_h / 2).min(drawn_lines.len().saturating_sub(list_h));
            let mut first_idx = None;
            let mut last_idx = 0;
            for (li, (idx, line)) in drawn_lines.into_iter().skip(start).take(list_h).enumerate() {
                let ry = y + li as u16;
                put(frame, x, ry, area.width, line);
                if let Some(i) = idx {
                    let key = &filtered[i].entry.key;
                    if key.machine.is_empty() { visible.push(key.path.clone()); }
                    if first_idx.is_none() { first_idx = Some(i + 1); }
                    last_idx = i + 1;
                    hit(app, x, ry, area.width, 1, Hit::Page(HIT_ROW | i as u32));
                }
            }
            self.range = (first_idx.unwrap_or(0), last_idx, matched);
        }

        app.watch.lock().unwrap().3 = visible;
        if let Some(d) = self.deleting.as_mut() {
            d.draw(app, frame, Rect { y: area.bottom() - detail_h as u16, height: detail_h as u16, ..area });
        } else if detail_h > 0 && let Some(r) = filtered.get(selected_idx) {
            let dy = area.bottom() - detail_h as u16;
            put(frame, x, dy, area.width, Line::styled("─".repeat(w), branch()));
            let path = alone::home_dir(&r.entry.key.path);
            let mut dleft = vec![Span::styled(r.name.clone(), HOME_TEXT.bold()), Span::styled(format!("  {}", r.entry.branch), dim())];
            if r.ahead > 0 { dleft.push(Span::styled(format!("  ↑{}", r.ahead), dim())); }
            if !r.stacked_on.is_empty() { dleft.push(Span::styled(format!("  on {}", r.stacked_on), dim())); }
            if r.entry.unreachable { dleft.push(Span::styled("  no answer", dim())); }
            let pw = Span::raw(&path).width().min(w / 2);
            let short_path = middle(&path, pw);
            put(frame, x, dy + 1, area.width.saturating_sub(pw as u16 + 2), Line::from(dleft));
            put(frame, x + area.width - Span::raw(&short_path).width() as u16, dy + 1, pw as u16, Line::styled(short_path, dim()));
            let max_t = detail_h.saturating_sub(2);
            let (show_t, hidden_t) = detail_lines(&r.threads, max_t);
            let title_col = (w / 3).clamp(18, 34);
            let age_col = 7usize;
            let said_w = w.saturating_sub(title_col + 2 + age_col + 1);
            for (ti, t) in r.threads.iter().take(show_t).enumerate() {
                let ty = dy + 2 + ti as u16;
                let mut tspans = vec![Span::raw("  ".repeat(t.depth))];
                let m = agent_mark(&t.agent);
                let gap = 2usize.saturating_sub(m.width());
                tspans.extend([m, Span::raw(" ".repeat(gap)), state_mark(t.state), Span::raw(" ")]);
                let lead: usize = tspans.iter().map(Span::width).sum();
                tspans.push(Span::styled(cut(&t.title, title_col.saturating_sub(lead)), if t.depth == 0 { HOME_TEXT } else { HOME_META }));
                put(frame, x, ty, title_col.min(w) as u16, Line::from(tspans));
                if said_w > 0 {
                    let note = match (t.place.is_empty(), t.said.is_empty()) {
                        (false, false) => format!("in {} · {}", t.place, t.said),
                        (false, true) => format!("in {}", t.place),
                        (true, false) => t.said.clone(),
                        (true, true) => String::new(),
                    };
                    if !note.is_empty() {
                        put(frame, x + title_col as u16 + 2, ty, said_w as u16, Line::styled(cut(&note, said_w), dim()));
                    }
                }
                let ts = t.active.map(|a| age(a, now)).unwrap_or_default();
                if !ts.is_empty() {
                    put(frame, x + area.width - ts.len() as u16, ty, ts.len() as u16, Line::styled(ts, dim()));
                }
            }
            if hidden_t > 0 && max_t > 0 {
                put(frame, x, dy + 2 + show_t as u16, area.width, Line::styled(format!("  +{hidden_t} more"), dim()));
            }
        }
    }

    fn hints(&self, app: &App) -> (Line<'static>, Line<'static>) {
        if let Some((_, buf)) = &self.renaming {
            return (Line::from(vec![Span::styled("Name: ", dim()), Span::styled(format!("{buf}▍"), HOME_TEXT)]), keys(app, &[("enter", "keep"), ("esc", "cancel")]));
        }
        if let Some(d) = &self.deleting { return (d.hints(app), Line::default()); }
        if self.finding {
            return (keys(app, &[("enter", "focus"), ("↑↓", "move"), ("esc", "clear")]), Line::styled("name, branch, machine or thread", dim()));
        }
        let range = if self.range.2 > 0 { format!("{}–{} of {}", self.range.0, self.range.1, self.range.2) } else { String::new() };
        (keys(app, &[("enter", "focus"), ("o", "open"), ("t", "new thread"), ("r", "rename"), ("s", "stack"), ("d", "delete"), ("/", "find"), ("esc", "back")]), Line::styled(range, dim()))
    }

    fn unsaved(&self) -> bool {
        self.renaming.is_some() || self.deleting.as_ref().is_some_and(delete::Delete::unsaved)
    }

    fn tick(&mut self, app: &mut App) -> (bool, Did) { (delete::Delete::tick(&mut self.deleting, app, self.there), Did::Kept) }

    fn leave(&mut self, app: &mut App) -> bool {
        delete::Delete::leave(&mut self.deleting, app);
        true
    }

    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did {
        if key.modifiers.contains(KeyModifiers::CONTROL) || key.modifiers.contains(KeyModifiers::ALT) { return Did::Passed; }
        if self.deleting.is_some() { return delete::Delete::key(&mut self.deleting, app, key.code); }
        if let Some((target, mut buf)) = self.renaming.take() {
            match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => {
                    let project = self.project.clone();
                    let name = buf.trim().to_owned();
                    app.later = Some(Box::new(move |app| app.rename_tree(&project, &target.path, &name)));
                }
                KeyCode::Backspace => { buf.pop(); self.renaming = Some((target, buf)); }
                KeyCode::Char(c) => { buf.push(c); self.renaming = Some((target, buf)); }
                _ => { self.renaming = Some((target, buf)); }
            }
            return Did::Kept;
        }
        if self.finding {
            if key.code == KeyCode::Enter { return self.focus_selected(app); }
            return self.handle_find_key(key);
        }
        match key.code {
            KeyCode::Up => self.move_by(-1),
            KeyCode::Down => self.move_by(1),
            KeyCode::PageUp => self.move_by(-(self.list_rows as isize)),
            KeyCode::PageDown => self.move_by(self.list_rows as isize),
            KeyCode::Home => self.move_by(isize::MIN / 2),
            KeyCode::End => self.move_by(isize::MAX / 2),
            KeyCode::Enter => return self.focus_selected(app),
            KeyCode::Char('o') => return self.open_selected(app),
            KeyCode::Char('t') => {
                let Some((key, _)) = self.selected_wt(app) else { app.session.note = "it is gone".into(); return Did::Kept };
                if !key.machine.is_empty() {
                    app.session.note = "New thread here is for this computer only".into();
                    return Did::Kept;
                }
                app.later = Some(Box::new(move |app| { app.left_at = None; app.new_thread(key.path); }));
                return Did::Closed;
            }
            KeyCode::Char('r') => {
                if let Some((key, wt)) = self.selected_wt(app) && key.machine.is_empty() {
                    self.renaming = Some((key, wt.label.unwrap_or(wt.name)));
                } else {
                    app.session.note = "Rename is for this computer only".into();
                }
            }
            KeyCode::Char('s') => {
                if let Some((key, _)) = self.selected_wt(app) && key.machine.is_empty() && app.checkout() == std::path::Path::new(&key.path) {
                    app.later = Some(Box::new(|app| app.open_stack()));
                    return Did::Closed;
                }
                app.session.note = "Open this worktree first to see its stack".into();
            }
            KeyCode::Char('n') => return self.new_wt(app),
            KeyCode::Char('d') => {
                let Some((key, wt)) = self.selected_wt(app) else { return Did::Kept };
                let name = short_name(&wt.name, &self.project, wt.main, false);
                match delete::Delete::ask(app, &self.project, &key, &wt, &name, delete::WAYS) {
                    Ok(d) => (self.deleting, self.there) = (Some(d), true),
                    Err(why) => app.session.note = why,
                }
            }
            KeyCode::Char('/') => self.finding = true,
            KeyCode::Esc if !self.query.is_empty() => self.query.clear(),
            KeyCode::Esc => return Did::Closed,
            _ => return Did::Passed,
        }
        Did::Kept
    }

    fn click(&mut self, app: &mut App, n: u32) -> Did {
        if self.renaming.is_some() || self.deleting.is_some() { return Did::Kept; }
        match n {
            HIT_FIND => self.finding = true,
            HIT_NEW => return self.new_wt(app),
            x if x & HIT_ROW != 0 => {
                self.finding = false;
                if let Some(key) = self.shown_keys.get((x & !HIT_ROW) as usize).cloned() {
                    if self.picked.as_ref() == Some(&key) { return self.focus_selected(app); }
                    self.picked_at = (x & !HIT_ROW) as usize;
                    self.picked = Some(key);
                }
            }
            _ => {}
        }
        Did::Kept
    }

    fn scroll(&mut self, _app: &mut App, down: bool) {
        if self.deleting.is_some() { return; }
        self.move_by(if down { 3 } else { -3 });
    }

    fn paste(&mut self, app: &mut App, text: &str) {
        if let Some(d) = &self.deleting { return d.paste(app); }
        let first = text.lines().next().unwrap_or_default();
        if let Some((_, buf)) = self.renaming.as_mut() { buf.push_str(first); }
        else if self.finding { self.query.push_str(first); }
        else { app.session.note = "Nothing here takes a paste".into(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mallee::places::Machine;

    fn wt(name: &str, path: &str, branch: &str, main: bool, added: u64, deleted: u64, ahead: u64) -> Worktree {
        Worktree { name: name.into(), path: path.into(), branch: branch.into(), main, added, deleted, ahead, ..Default::default() }
    }

    fn thread(id: &str, title: &str, path: &str, state: State, active: Option<i64>) -> Thread {
        let mut t = Thread::new(crate::sidebar::Row::new(Item::Thread { id: id.into(), path: path.into() }, title));
        t.row.agent = Some("claude".into());
        t.row.glyph = Some(state);
        t.running = matches!(state, State::Waiting | State::Working);
        t.active = active;
        t.at = Key { path: path.into(), ..Default::default() };
        t
    }

    fn sample_places(count: usize) -> Vec<Machine> {
        let local: Vec<Worktree> = (0..count).map(|i| {
            let name = if i == 0 { "app".into() } else { format!("wt-{i:02}") };
            wt(&name, &format!("/work/{name}"), &format!("branch-{i:02}"), i == 0, (i as u64) * 5, (i as u64) * 2, i as u64)
        }).collect();
        vec![Machine { worktrees: local, ..Default::default() }]
    }

    #[test]
    fn each_worktree_stands_in_exactly_one_part() {
        let places = sample_places(4);
        let threads = vec![
            thread("t1", "Busy work", "/work/wt-01", State::Working, Some(100)),
            thread("t2", "Done work", "/work/wt-02", State::Done, Some(90)),
        ];
        let snap = build_snapshot("/work/app", &places, &threads, &[], &worktrees::Folds::new());
        let parts: Vec<Part> = ["app", "wt-01", "wt-02", "wt-03"].iter()
            .map(|n| snap.rows.iter().filter(|r| r.entry.name == *n).map(|r| r.part).collect::<Vec<_>>())
            .inspect(|ps| assert_eq!(ps.len(), 1))
            .map(|ps| ps[0]).collect();
        assert_eq!(parts, [Part::Empty, Part::Busy, Part::Rest, Part::Empty]);
    }

    #[test]
    fn unknown_values_render_empty_not_zero() {
        let places = vec![Machine { worktrees: vec![wt("idle", "/work/idle", "feat", false, 0, 0, 0)], ..Default::default() }];
        let snap = build_snapshot("/work/app", &places, &[], &[], &worktrees::Folds::new());
        let row = &snap.rows[0];
        let cols = Cols::fit(140, &[row]);
        let text = draw_row(row, cols, 140, "", false, 1000).to_string();
        assert!(!text.contains("+0") && !text.contains("−0") && !text.contains("↑0") && !text.contains('↓'), "{text:?}");
        assert!(row.active.is_none());
    }

    #[test]
    fn find_narrows_by_name_branch_machine_and_reports_count() {
        let mut places = sample_places(11);
        places.push(Machine { name: "box".into(), answers: Some(true), worktrees: vec![wt("cart-ui", "/r/cart-ui", "cart_branch", false, 1, 1, 0)], ..Default::default() });
        let snap = build_snapshot("/work/app", &places, &[], &[], &worktrees::Folds::new());
        assert_eq!(snap.total, 12);
        assert_eq!(filter_rows(&snap, "wt-0").len(), 9);
        assert_eq!(filter_rows(&snap, "branch-10").len(), 1);
        assert_eq!(filter_rows(&snap, "box").len(), 1);
        let q = "cart";
        assert_eq!(format!("{} of {}", filter_rows(&snap, q).len(), snap.total), "1 of 12");
    }

    #[test]
    fn cursor_stays_on_same_worktree_when_it_moves_to_busy() {
        let places = sample_places(3);
        let rest_threads = vec![
            thread("t0", "Other", "/work/wt-01", State::Working, Some(15)),
            thread("t1", "Work", "/work/wt-02", State::Done, Some(10)),
        ];
        let s1 = build_snapshot("/work/app", &places, &rest_threads, &[], &worktrees::Folds::new());
        let o1 = ordered_rows(filter_rows(&s1, ""));
        let picked = Key { machine: String::new(), path: "/work/wt-02".into() };
        let idx1 = o1.iter().position(|r| r.entry.key == picked).unwrap();
        let busy_threads = vec![
            thread("t0", "Other", "/work/wt-01", State::Working, Some(15)),
            thread("t1", "Work", "/work/wt-02", State::Waiting, Some(20)),
        ];
        let s2 = build_snapshot("/work/app", &places, &busy_threads, &[], &worktrees::Folds::new());
        let o2 = ordered_rows(filter_rows(&s2, ""));
        let idx2 = o2.iter().position(|r| r.entry.key == picked).unwrap();
        assert!(idx2 < idx1 && o2[idx2].part == Part::Busy, "expected wt-02 to move ahead ({idx1} -> {idx2})");
    }

    #[test]
    fn rows_fit_at_80_100_and_160_without_left_cuts_or_overflow() {
        let places = vec![Machine { worktrees: vec![wt("very-long-worktree-name-for-checking", "/work/very-long-worktree-name-for-checking", "feature/very-long-branch-name-here", false, 8961, 16336, 31)], ..Default::default() }];
        let snap = build_snapshot("/work/app", &places, &[], &[], &worktrees::Folds::new());
        let rows: Vec<_> = snap.rows.iter().collect();
        for width in [80usize, 100, 160] {
            let cols = Cols::fit(width, &rows);
            let line = draw_row(rows[0], cols, width, "", true, 1000);
            assert!(line.width() <= width, "width {} > {width}: {line}", line.width());
            let s = line.to_string();
            assert!(!s.trim_start().strip_prefix('▌').unwrap_or(s.trim_start()).trim_start().starts_with('…'), "{s:?}");
            assert!(s.contains("very-long"), "expected prefix kept at {width}: {s:?}");
        }
    }

    #[test]
    fn esc_clears_find_before_closing_page() {
        let mut page = WorktreesPage {
            project: "/work/app".into(), picked: None, picked_at: 0, list_rows: 8,
            query: "cart".into(), finding: true, renaming: None, deleting: None, there: true, range: (0, 0, 0), shown_keys: vec![],
        };
        assert_eq!(page.handle_find_key(KeyCode::Esc.into()), Did::Kept);
        assert!(!page.finding && page.query.is_empty());
    }

    #[test]
    fn cursor_keeps_neighbour_when_worktree_goes_and_find_picks_first_match() {
        let k = |p: &str| Key { machine: String::new(), path: p.into() };
        let all = [k("/a"), k("/b"), k("/c"), k("/d")];
        // Disappearing while not filtering lands on the neighbour, not the top.
        let (p, i) = resolve_picked(Some(&all[2]), 2, &[k("/a"), k("/b"), k("/d")], false);
        assert_eq!((p, i), (Some(k("/d")), 2));
        let (p, i) = resolve_picked(Some(&k("/d")), 2, &[k("/a"), k("/b")], false);
        assert_eq!((p, i), (Some(k("/b")), 1));
        // Find leaving the picked one out picks the first match.
        let (p, i) = resolve_picked(Some(&all[2]), 2, &[k("/a"), k("/b")], true);
        assert_eq!((p, i), (Some(k("/a")), 0));
    }

    #[test]
    fn key_before_redraw_does_nothing_when_picked_is_gone() {
        let mut app = crate::sizes::app("sidebar");
        let root = app.checkout().to_string_lossy().into_owned();
        app.world = Some(crate::PlaceState { worktrees: vec![wt("main", &root, "main", true, 0, 0, 0)], ..Default::default() });
        let gone = Key { machine: String::new(), path: format!("{root}.gone") };
        let mut page = WorktreesPage {
            project: root, picked: Some(gone), picked_at: 1, list_rows: 8,
            query: String::new(), finding: false, renaming: None, deleting: None, there: true, range: (0, 0, 0), shown_keys: vec![],
        };
        assert_eq!(page.key(&mut app, KeyCode::Enter.into()), Did::Kept);
        assert!(app.later.is_none());
        assert_eq!(page.key(&mut app, KeyCode::Char('d').into()), Did::Kept);
        assert!(app.later.is_none());
    }

    #[test]
    fn deleting_is_about_the_worktree_it_was_asked_for_wherever_the_rows_go() {
        let mut app = crate::sizes::app("sidebar");
        let root = app.checkout().to_string_lossy().into_owned();
        let tree = |name: &str| wt(name, &format!("{root}.{name}"), name, false, 0, 0, 0);
        let list = |app: &mut App, names: &[&str]| {
            let worktrees = std::iter::once(wt("main", &root, "main", true, 0, 0, 0)).chain(names.iter().map(|n| tree(n))).collect();
            app.world = Some(crate::PlaceState { worktrees, ..Default::default() });
        };
        let draw = |page: &mut WorktreesPage, app: &App| {
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
            terminal.draw(|f| page.draw(app, f, f.area())).unwrap();
            terminal.backend().to_string()
        };
        let two = Key { path: format!("{root}.two"), ..Default::default() };
        let mut page = WorktreesPage {
            project: root.clone(), picked: Some(two.clone()), picked_at: 2, list_rows: 8,
            query: String::new(), finding: false, renaming: None, deleting: None, there: true, range: (0, 0, 0), shown_keys: vec![],
        };
        list(&mut app, &["one", "two", "three"]);
        draw(&mut page, &app);
        assert!(app.watch.lock().unwrap().3.contains(&two.path));
        app.sync_watch();
        assert!(app.watch.lock().unwrap().3.contains(&two.path), "a refresh keeps the visible rows");
        page.key(&mut app, KeyCode::Char('d').into());
        list(&mut app, &["two", "three"]);
        for k in [KeyCode::Up, KeyCode::Down, KeyCode::Char('o'), KeyCode::Char('n'), KeyCode::Enter] { page.key(&mut app, k.into()); }
        page.click(&mut app, HIT_ROW);
        let screen = draw(&mut page, &app);
        assert!(screen.contains("Delete two?") && app.later.is_none(), "{screen}");
        assert_eq!(page.deleting.as_ref().map(delete::Delete::key_of), Some(&two));
        // it goes: so does the question, and never to the neighbour
        list(&mut app, &["three"]);
        assert!(!draw(&mut page, &app).contains("Delete three"));
        assert!(page.tick(&mut app).0 && page.deleting.is_none());
        assert!(app.session.note.contains("two is no longer in the list"), "{}", app.session.note);
    }

    #[test]
    fn remote_worktree_never_gets_local_stack_and_keeps_machine_suffix() {
        let local = wt("feat", "/work/app.feat", "feat", false, 1, 1, 1);
        let remote = wt("very-long-remote-name", "/r/feat", "feat", false, 1, 1, 1);
        let places = vec![
            Machine { worktrees: vec![local], ..Default::default() },
            Machine { name: "box".into(), answers: Some(true), worktrees: vec![remote], ..Default::default() },
        ];
        let layer = mallee_branches::stack::Layer {
            branch: "feat".into(), parent: "main".into(),
            landed: false, ahead: 1, needs_restack: false, base_moved: false, current: false, worktree: None,
        };
        let snap = build_snapshot("/work/app", &places, &[], &[layer], &worktrees::Folds::new());
        let r = snap.rows.iter().find(|r| r.entry.key.machine == "box").unwrap();
        assert!(r.stacked_on.is_empty());
        let cols = Cols { name: 14, ..Cols::fit(80, &[r]) };
        let text = draw_row(r, cols, 80, "", false, 1000).to_string();
        assert!(text.contains(" · box"), "{text:?}");
    }

    #[test]
    fn detail_pane_says_n_more_when_threads_are_cut() {
        let rows: Vec<_> = (0..8).map(|i| DetailRow {
            title: format!("t{i}"), agent: "claude".into(), state: State::Done, depth: 0, place: String::new(), said: String::new(), active: None,
        }).collect();
        assert_eq!(detail_lines(&rows, 6), (5, 3));
        assert_eq!(detail_lines(&rows[..6], 6), (6, 0));
    }

    #[test]
    fn click_ends_find_typing_and_rename_keeps_keys_and_unsaved() {
        let mut app = crate::sizes::app("sidebar");
        let k = Key { machine: String::new(), path: "/work/a".into() };
        let mut page = WorktreesPage {
            project: "/work/app".into(), picked: None, picked_at: 0, list_rows: 8,
            query: "alpha".into(), finding: true, renaming: None, deleting: None, there: true, range: (0, 0, 0), shown_keys: vec![k.clone()],
        };
        assert_eq!(page.click(&mut app, HIT_ROW), Did::Kept);
        assert!(!page.finding && page.query == "alpha" && page.picked == Some(k.clone()));
        page.renaming = Some((k, "new".into()));
        assert!(page.unsaved());
        assert_eq!(page.key(&mut app, KeyCode::Up.into()), Did::Kept);
        assert_eq!(page.key(&mut app, KeyCode::Down.into()), Did::Kept);
    }

    #[test]
    fn highlight_spans_never_panics_or_drops_letters_when_case_changes_length() {
        let joined = |text, query| -> String {
            highlight_spans(text, query, Style::default()).into_iter().map(|s| s.content.into_owned()).collect()
        };
        assert_eq!(joined("DENİZ-İZİN", "n"), "DENİZ-İZİN");
        assert_eq!(joined("DENİZ-İZİN", "i"), "DENİZ-İZİN");
        assert_eq!(joined("İa", "i"), "İa");
        let spans = highlight_spans("alpha-beta", "beta", Style::default());
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[1].content.as_ref(), "beta");
    }
}
