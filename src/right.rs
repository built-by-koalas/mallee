//! Files, changes, the current review and project notes beside the thread.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use mallee_review::engine;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::{App, Edge, Hit, Overlay, mux, review, view};
use view::{accent, branch, cut, dim, hit, put};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section { Files, Changes, Review, Notes }

const SECTIONS: [Section; 4] = [Section::Files, Section::Changes, Section::Review, Section::Notes];

impl Section {
    fn label(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Changes => "Changes",
            Self::Review => "Review",
            Self::Notes => "Notes",
        }
    }

    fn heading(self, checkout: &str, host: &str, width: usize) -> Line<'static> {
        let name = self.label();
        let host = mallee::places::host_label(host);
        let room = width.saturating_sub(name.len() + 5 + Span::raw(host.as_str()).width());
        Line::from(vec![Span::raw(name).bold(), Span::styled(format!("  {} · {host}", cut(checkout, room)), dim())])
    }
}

fn section_key(key: KeyEvent) -> Option<Section> {
    match key.code {
        KeyCode::Char(c @ '1'..='4') if key.modifiers.is_empty() => Some(SECTIONS[c as usize - '1' as usize]),
        _ => None,
    }
}

enum Row {
    File(review::Entry),
    Change(String, engine::model::File),
    Note { slug: String, title: String, file: PathBuf },
}

impl Row {
    fn name(&self) -> &str {
        match self {
            Self::File(e) => &e.path,
            Self::Change(path, _) => path,
            Self::Note { slug, .. } => slug,
        }
    }
}

fn load(root: &Path, section: Section) -> Result<Vec<Row>, String> {
    match section {
        Section::Files => {
            let files = review::checkout_files(root)?;
            Ok(review::tree(&files, &HashSet::new(), "", false).into_iter().map(Row::File).collect())
        }
        Section::Changes => {
            // Opening a review would change the current target and wake the review watcher.
            let repo = engine::Repo::open(root).map_err(|e| e.to_string())?;
            let tree = engine::Review { base: "HEAD".into(), checkout: repo.root.clone(), ..Default::default() };
            let changes = tree.scan(&repo).map_err(|e| e.to_string())?;
            let mut rows: Vec<_> = changes.into_iter().map(|(path, file)| Row::Change(path, file)).collect();
            rows.sort_by(|a, b| a.name().cmp(b.name()));
            Ok(rows)
        }
        Section::Notes => {
            let Some(dir) = mallee::notes::repo_dir_in(root).filter(|p| p.is_dir()) else { return Ok(vec![]) };
            let notes = mallee::notes::Notes::open(&dir)?.list()?;
            Ok(notes.into_iter().map(|n| Row::Note {
                file: dir.join(format!("{}.md", n.slug)), slug: n.slug, title: n.title,
            }).collect())
        }
        Section::Review => unreachable!("the review has its own worker"),
    }
}

pub(super) struct Sidebar {
    root: PathBuf,
    section: Section,
    rows: Vec<Row>,
    visible: Vec<usize>,
    at: usize,
    folded: HashSet<String>,
    filter: String,
    filtering: bool,
    loading: Option<JoinHandle<Result<Vec<Row>, String>>>,
    error: Option<String>,
}

impl Sidebar {
    fn new(root: PathBuf, section: Section) -> Self {
        let mut panel = Self { root, section, rows: vec![], visible: vec![], at: 0, folded: HashSet::new(),
            filter: String::new(), filtering: false, loading: None, error: None };
        if section != Section::Review { panel.reload(); }
        panel
    }

    fn reload(&mut self) {
        let (root, section) = (self.root.clone(), self.section);
        self.loading = Some(std::thread::spawn(move || load(&root, section)));
    }

    fn selected(&self) -> Option<&Row> {
        self.visible.get(self.at).map(|&i| &self.rows[i])
    }

    fn fold_or_parent(&mut self) {
        let Some(Row::File(e)) = self.selected() else { return };
        let path = e.path.clone();
        if e.file.is_none() && !self.folded.contains(&path) {
            self.folded.insert(path);
            self.filter();
            return;
        }
        for ancestor in Path::new(&path).ancestors().skip(1) {
            let Some(parent) = ancestor.to_str().filter(|p| !p.is_empty()) else { continue };
            if let Some(i) = self.visible.iter().position(|&idx| self.rows[idx].name() == parent) {
                self.at = i;
                return;
            }
        }
    }

    fn filter(&mut self) {
        let query = self.filter.to_lowercase();
        self.visible = self.rows.iter().enumerate().filter_map(|(i, row)| {
            let path = row.name();
            if !query.is_empty() {
                if !path.to_lowercase().contains(&query)
                    && !matches!(row, Row::Note { title, .. } if title.to_lowercase().contains(&query)) { return None; }
            }
            if !self.folded.is_empty() && Path::new(path).ancestors().skip(1)
                .any(|p| p.to_str().is_some_and(|p| self.folded.contains(p))) { return None; }
            Some(i)
        }).collect();
        self.at = self.at.min(self.visible.len().saturating_sub(1));
    }

    fn poll(&mut self) {
        if !self.loading.as_ref().is_some_and(JoinHandle::is_finished) { return; }
        let job = self.loading.take().unwrap();
        match job.join().unwrap_or_else(|_| Err("Could not read this checkout".into())) {
            Ok(rows) => {
                let held = self.selected().map(|row| row.name().to_owned());
                self.rows = rows;
                self.error = None;
                self.filter();
                if let Some(name) = held && let Some(i) = self.visible.iter().position(|&i| self.rows[i].name() == name) {
                    self.at = i;
                }
            }
            Err(e) => {
                self.rows.clear();
                self.visible.clear();
                self.error = Some(e);
            }
        }
    }
}

fn counts(added: i64, removed: i64) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    if added > 0 { out.push(Span::raw(format!("+{added}")).green()); }
    if removed > 0 {
        let prefix = if out.is_empty() { "" } else { " " };
        out.push(Span::raw(format!("{prefix}\u{2212}{removed}")).red());
    }
    out
}

fn summary(rows: &[Row]) -> Line<'static> {
    let (mut added, mut removed) = (0, 0);
    for row in rows {
        if let Row::Change(_, f) = row { added += f.added; removed += f.removed; }
    }
    let tally = counts(added, removed);
    if tally.is_empty() {
        return Line::styled(review::files(rows.len()), dim());
    }
    let mut line = Line::styled(format!("{} · ", review::files(rows.len())), dim());
    line.spans.extend(tally);
    line
}

fn change(path: &str, file: &engine::model::File, width: usize) -> Line<'static> {
    let (status, colour) = match file.status.as_str() {
        "A" => ("A", Color::Green),
        "D" => ("D", Color::Red),
        _ => ("M", Color::Yellow),
    };
    let tally = counts(file.added, file.removed);
    let tally_w: usize = tally.iter().map(Span::width).sum();
    let room = width.saturating_sub(if tally.is_empty() { 3 } else { tally_w + 5 });
    let (name, folder) = path.rsplit_once('/').map_or((path, None), |(dir, name)| (name, Some(dir)));
    let mut line = Line::raw(cut(name, room));
    if let Some(folder) = folder && room > line.width() + 1 {
        line.spans.push(Span::styled(format!(" {}", cut(folder, room - line.width() - 1)), dim()));
    }
    if !tally.is_empty() {
        line.spans.push(Span::raw("  "));
        line.spans.extend(tally);
    }
    line.spans.push(Span::styled(format!("  {status}"), Style::new().fg(colour).bold()));
    line
}

// In a narrow card, put each stop or finding over its location. Both rows open the same thing.
pub(super) fn review_rows(
    lines: Vec<(&'static str, review::Home, String, String)>, at: usize, width: usize, focused: bool,
) -> Vec<(Option<usize>, Line<'static>)> {
    let compact = width < 58;
    let mut rows = vec![];
    let mut group = None;
    for (i, (label, to, left, right)) in lines.into_iter().enumerate() {
        if group != Some(label) {
            if group.is_some() { rows.push((None, Line::default())); }
            group = Some(label);
            rows.push((None, Line::styled(format!(" {label}"), dim())));
        }
        let held = i == at;
        let bg = match (held, focused, compact) {
            (true, true, true) => SELECTED,
            (true, true, _) => Color::Indexed(24),
            (true, _, _) => Color::Indexed(239),
            (_, _, true) => Color::Reset,
            _ => Color::Indexed(235),
        };
        let text = if held { Style::new().bold() } else { Style::new() };
        let meta = if held && focused { Style::new().fg(Color::Gray) } else { dim() };
        if compact && !matches!(to, review::Home::Folder(_)) {
            rows.push((Some(i), Line::styled(format!(" {}", cut(&left, width.saturating_sub(2))), text.bg(bg))));
            rows.push((Some(i), Line::styled(format!("   {}", cut(&right, width.saturating_sub(4))), meta.bg(bg))));
        } else {
            let room = width.saturating_sub(Span::raw(&right).width() + 6);
            let name = cut(&left, room);
            let gap = " ".repeat(room.saturating_sub(Span::raw(&name).width()));
            rows.push((Some(i), Line::from(vec![
                Span::styled(format!("  {name}{gap}"), text),
                Span::styled(format!("  {right} ›"), meta),
            ]).bg(bg)));
        }
    }
    rows
}

const SELECTED: Color = Color::Rgb(18, 49, 46);
const DOCKED: u16 = 120;

pub(super) fn width(cols: u16) -> u16 {
    if cols <= 80 { cols } else { (cols / 3).max(32) }
}

pub(super) fn main_width(app: &App, cols: u16) -> u16 {
    if app.right.is_some() {
        if cols < DOCKED { cols } else { cols - width(cols) }
    } else if app.split_review() && cols >= view::SPLIT_MIN {
        view::split_side(app, cols)
    } else {
        cols
    }
}

const REVIEW_TOP: u16 = 3;

impl App {
    pub(super) fn toggle_right(&mut self) {
        if self.right.is_some() { return self.close_right(); }
        let root = if let Some(sub) = self.current_sub() {
            if let Some(host) = sub.place.strip_prefix('@') {
                self.session.note = format!("Open {} on {host} to browse its checkout", sub.name);
                return;
            }
            let path = mux::tagged(&sub.pane, "worktree");
            let path = if path.is_empty() { mux::cwd(&sub.pane) } else { path };
            if path.is_empty() {
                self.session.note = format!("Could not find {}’s checkout", sub.name);
                return;
            }
            PathBuf::from(path)
        } else {
            self.checkout().to_path_buf()
        };
        self.left_at = None;
        self.on_agent = false;
        // A file viewer can still be sliding out when the sidebar is requested.
        if matches!(self.review_slide, Some((_, false))) || self.review.as_ref().is_some_and(|r| r.browse || r.root != root) {
            self.parked = self.review.take();
            self.reviews_rebase = true;
        }
        self.review_slide = None;
        let section = if self.review.is_some() { Section::Review } else { Section::Changes };
        self.right = Some(Sidebar::new(root, section));
    }

    pub(super) fn close_right(&mut self) {
        if let Some(panel) = self.right.take() {
            if panel.section == Section::Notes { self.note_open = None; }
            if let Some(r) = self.review.take() { self.parked = Some(r); }
            self.on_agent = false;
        }
    }

    fn select_right(&mut self, section: Section) {
        let Some(panel) = &self.right else { return };
        self.on_agent = false;
        if panel.section == section { return; }
        let root = panel.root.clone();
        self.close_right();
        if section == Section::Review {
            let mut r = if let Some(mut review) = self.parked.take_if(|r| !r.browse && r.root == root) {
                review.refresh();
                review
            } else if let Ok(slug) = engine::Repo::open(&root).and_then(|repo| repo.slug_for(None)) {
                review::Review::kept(root.clone(), &slug)
            } else {
                review::Review::open(root.clone())
            };
            if r.writing.is_none() && !r.filtering { r.home = true; }
            r.agent = self.session.agent.clone();
            self.review = Some(r);
        }
        self.right = Some(Sidebar::new(root, section));
    }

    fn open_right_row(&mut self) {
        let Some(panel) = &mut self.right else { return };
        match panel.selected() {
            Some(Row::File(e)) if e.file.is_none() => {
                let path = e.path.clone();
                if !panel.folded.remove(&path) { panel.folded.insert(path); }
                panel.filter();
            }
            Some(Row::File(e)) => {
                let mut files = review::Review::files(panel.root.clone());
                if files.go_to(&e.path, 1) {
                    self.show_review(files, true);
                } else {
                    panel.error = Some(format!("{} is no longer here", e.path));
                }
            }
            Some(Row::Change(path, _)) => {
                let r = review::Review::changed(panel.root.clone(), path.clone());
                self.show_review(r, true);
            }
            Some(Row::Note { file, .. }) => {
                let file = file.clone();
                self.open_note(file);
            }
            None => {}
        }
    }

    pub(super) fn poll_right(&mut self) {
        let Some(panel) = &mut self.right else { return };
        panel.poll();
        if panel.section == Section::Changes && panel.loading.is_none() && self.refreshed_at.elapsed() >= Duration::from_secs(3) {
            self.refreshed_at = std::time::Instant::now();
            panel.reload();
        }
    }

    pub(super) fn paste_right(&mut self, text: &str) -> bool {
        let Some(panel) = &mut self.right else { return false };
        if self.overlay != Overlay::None || self.on_agent { return false; }
        if let Some(r) = &mut self.review {
            if r.filtering { r.filter.push_str(text.lines().next().unwrap_or_default()); }
            else { r.paste(text); }
        }
        if panel.filtering {
            panel.filter.push_str(text.lines().next().unwrap_or_default());
            panel.at = 0;
            panel.filter();
        }
        true
    }

    pub(super) fn right_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        let Some(panel) = &mut self.right else { return false };
        if self.overlay != Overlay::None || self.on_agent { return false; }
        if self.review.as_ref().is_some_and(|r| r.writing.is_some() || r.filtering) { return false; }
        if panel.filtering {
            match key.code {
                Enter => panel.filtering = false,
                Esc => { panel.filtering = false; panel.filter.clear(); }
                Backspace => { panel.filter.pop(); }
                Char(c) if (key.modifiers - KeyModifiers::SHIFT).is_empty() => panel.filter.push(c),
                _ => return true,
            }
            panel.at = 0;
            panel.filter();
        } else if let Some(section) = section_key(key) {
            self.select_right(section);
        } else if key.code == Char('r') && key.modifiers == KeyModifiers::CONTROL {
            self.select_right(Section::Review);
            self.right = None;
        } else if self.review.is_some() {
            return false;
        } else if !(key.modifiers - KeyModifiers::SHIFT).is_empty() {
            self.close_right();
            return false;
        } else if panel.section == Section::Notes && self.note_open.is_some() {
            let at = self.plan_scroll.get();
            match key.code {
                Esc | Char('q') | Left => self.note_open = None,
                Up | Char('k') => self.plan_scroll.set(at.saturating_sub(1)),
                Down | Char('j') => self.plan_scroll.set(at + 1),
                PageDown => self.plan_scroll.set(at + 10),
                PageUp => self.plan_scroll.set(at.saturating_sub(10)),
                _ => {}
            }
        } else {
            let last = panel.visible.len().saturating_sub(1);
            match key.code {
                Up | Char('k') => panel.at = panel.at.saturating_sub(1),
                Down | Char('j') => panel.at = (panel.at + 1).min(last),
                Home | Char('g') => panel.at = 0,
                End | Char('G') => panel.at = last,
                PageUp => panel.at = panel.at.saturating_sub(10),
                PageDown => panel.at = (panel.at + 10).min(last),
                Enter => self.open_right_row(),
                Right | Char('l') => match panel.selected() {
                    Some(Row::File(e)) if e.file.is_none() && !panel.folded.contains(&e.path) => {
                        panel.at = (panel.at + 1).min(last);
                    }
                    _ => self.open_right_row(),
                },
                Left | Char('h') if panel.section == Section::Files => panel.fold_or_parent(),
                Char(' ') if matches!(panel.selected(), Some(Row::File(e)) if e.file.is_none()) => self.open_right_row(),
                Char('/') => { panel.filtering = true; panel.folded.clear(); panel.filter(); }
                Esc if !panel.filter.is_empty() => { panel.filter.clear(); panel.filter(); }
                Esc | Char('q') => self.close_right(),
                _ => {}
            }
        }
        true
    }

    pub(super) fn right_mouse(&mut self, m: MouseEvent, target: Option<Hit>) -> bool {
        if self.right.is_none() || self.overlay != Overlay::None { return false; }
        if m.kind == MouseEventKind::Down(MouseButton::Left) {
            match target {
                Some(Hit::RightSection(_)) if self.review.as_ref().is_some_and(|r| r.writing.is_some()) => return true,
                Some(Hit::RightSection(s)) => { self.select_right(s); return true; }
                Some(Hit::RightRow(i)) => {
                    self.on_agent = false;
                    if let Some(panel) = &mut self.right { panel.at = i; }
                    self.open_right_row();
                    return true;
                }
                Some(Hit::RightBody) => { self.on_agent = false; return true; }
                _ if self.review.is_none() && !matches!(target, Some(Hit::PlanClose | Hit::PlanBody)) => self.close_right(),
                _ => {}
            }
        }
        if matches!(target, Some(Hit::RightRow(_) | Hit::RightBody)) {
            if let MouseEventKind::ScrollUp | MouseEventKind::ScrollDown = m.kind {
                self.on_agent = false;
                self.right_key(if m.kind == MouseEventKind::ScrollUp { KeyCode::Up } else { KeyCode::Down }.into());
            }
            return true;
        }
        false
    }
}

/// The review's first row beside the thread: under the right sidebar's tabs when it is open.
pub(super) fn review_top(panel: Option<&Sidebar>) -> u16 {
    if panel.is_some() { REVIEW_TOP } else { 0 }
}

// Both existing renderers lay out at (0, 0). Copy only the visible columns while sliding or overlaid.
fn pane(frame: &mut Frame, area: Rect, cols: u16, cursor: bool, draw: impl FnOnce(&mut Frame)) {
    if area.is_empty() { return; }
    let mut off = ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, area.height)).expect("a buffer to draw on");
    let _ = off.draw(draw);
    if cursor && let Ok(p) = off.get_cursor_position() { frame.set_cursor_position(p); }
    let buf = frame.buffer_mut();
    for (y, row) in off.backend().buffer().content.chunks_exact(cols as usize).enumerate() {
        let start = buf.index_of(area.x, area.y + y as u16);
        buf.content[start..start + area.width as usize].clone_from_slice(&row[..area.width as usize]);
    }
}

pub(super) fn draw(app: &mut App, frame: &mut Frame) {
    let full = frame.area();
    if app.right.is_some() && app.on_agent && full.width < DOCKED {
        if let Some(r) = &app.review { r.x.set(full.width); }
        return view::screen(app, frame);
    }
    if app.right.is_none() {
        let Some(r) = app.review.as_ref().filter(|_| app.split_review()) else { return view::screen(app, frame) };
        if full.width < view::SPLIT_MIN {
            r.x.set(0);
            if app.on_agent { return view::screen(app, frame); }
            return review::draw(r, frame, full, true);
        }
    }
    let main = main_width(app, full.width);
    let cols = if app.right.is_some() { width(full.width) } else { full.width - main };
    let shown = (cols as f32 * view::slide(app)).round() as u16;
    let x = full.width - shown;
    pane(frame, Rect { width: main.min(x), ..full }, main, app.on_agent, |f| view::screen(app, f));
    let top = if let Some(panel) = &app.right {
        panel.draw(app, frame, Rect::new(x, 0, shown, full.height));
        REVIEW_TOP
    } else {
        if shown == cols { hit(app, x.saturating_sub(1), 0, 2, full.height, Hit::Edge(Edge::Review)); }
        0
    };
    if let Some(r) = app.review.as_ref().filter(|_| app.split_review()) {
        r.x.set(x);
        let area = Rect::new(x, top, shown, full.height.saturating_sub(top));
        pane(frame, area, cols, false, |f| review::draw(r, f, f.area(), !app.on_agent));
        if shown == cols && r.rule.get() > 0 { hit(app, x + r.rule.get(), top, 1, area.height, Hit::Edge(Edge::Files)); }
    }
    if x > 0 && shown > 0 {
        for y in 0..full.height { put(frame, x, y, 1, Line::styled("│", branch())); }
    }
}

impl Sidebar {
    fn draw(&self, app: &App, frame: &mut Frame, area: Rect) {
        let (x, w) = (area.x + 2, area.width.saturating_sub(3));
        let h = if self.section == Section::Review { REVIEW_TOP } else { area.height };
        hit(app, area.x, 0, area.width, h, Hit::RightBody);
        if w < 5 || area.height < 5 { return put(frame, area.x, 0, area.width, Line::raw("Esc back")); }
        let right = area.x + area.width;
        let mut col = x;
        put(frame, x - 1, 1, w + 2, Line::styled("─".repeat((w + 2) as usize), branch()));
        for section in SECTIONS {
            if col >= right { break; }
            let label = section.label();
            let len = (label.len() as u16 + 2).min(right - (col - 1));
            let active = self.section == section;
            if active {
                put(frame, col - 1, 1, len, Line::styled("━".repeat(len as usize), Style::new().fg(accent())));
            }
            put(frame, col, 0, len.min(right - col), Line::styled(label, if active { Style::new().bold() } else { dim() }));
            hit(app, col - 1, 0, len, 2, Hit::RightSection(section));
            col += len;
        }
        if self.section == Section::Notes && let Some(file) = &app.note_open {
            put(frame, x, area.height - 1, w, Line::styled(format!("↑↓ scroll · {}", app.keys.hint("esc", "back")), dim()));
            return view::note_side(app, frame, file);
        }
        let tree = app.world.as_ref().and_then(|world| world.here(&self.root.to_string_lossy()));
        let fallback = self.root.file_name().unwrap_or_default().to_string_lossy();
        let checkout = tree.map_or(fallback.as_ref(), |wt| wt.label.as_deref().unwrap_or(&wt.name));
        let host = tree.map_or(mallee_machines::LOCAL, |wt| wt.machine.as_str());
        put(frame, x, 2, w, self.section.heading(checkout, host, w as usize));
        if self.section == Section::Review { return; }
        let bottom = area.height - 1;
        let hint = if w >= 36 {
            format!("1–4 section · {} · {}", app.keys.hint("enter", "open"), app.keys.hint("esc", "back"))
        } else {
            format!("1–4 section · {}", app.keys.hint("esc", "back"))
        };
        put(frame, x, bottom, w, Line::styled(hint, dim()));
        let filter = if self.filtering || !self.filter.is_empty() {
            format!("/ {}{}", self.filter, if self.filtering { "▍" } else { "" })
        } else { "/ filter".into() };
        put(frame, x, 3, w, Line::styled(filter, if self.filtering { Style::new().fg(accent()) } else { dim() }));
        let mut y = 5;
        if let Some(error) = &self.error { return put(frame, x, y, w, Line::styled(error.as_str(), Style::new().yellow())); }
        if self.rows.is_empty() && self.loading.is_some() { return put(frame, x, y, w, Line::styled("Loading…", dim())); }
        if self.section == Section::Changes {
            put(frame, x, y, w, summary(&self.rows));
            y += 2;
        }
        if self.visible.is_empty() {
            let empty = match self.section {
                _ if !self.filter.is_empty() => "No matches",
                Section::Notes => "No project notes",
                Section::Changes => "No changes",
                _ => "No files",
            };
            return put(frame, x, y, w, Line::styled(empty, dim()));
        }
        let n = bottom.saturating_sub(y) as usize;
        let start = self.at.saturating_sub(n / 2).min(self.visible.len().saturating_sub(n));
        for (i, &index) in self.visible.iter().enumerate().skip(start).take(n) {
            let line = match &self.rows[index] {
                Row::File(e) => {
                    let indent = "  ".repeat(e.depth);
                    let arrow = if e.file.is_some() { "  " } else if self.folded.contains(&e.path) { "▸ " } else { "▾ " };
                    let label = cut(&e.name, (w as usize).saturating_sub(indent.len() + 2));
                    Line::styled(format!("{indent}{arrow}{label}"), if e.file.is_none() && i != self.at { dim() } else { Style::new() })
                }
                Row::Change(path, file) => change(path, file, w as usize),
                Row::Note { slug, title, .. } => Line::from(vec![Span::raw(slug.as_str()), Span::styled(format!("  {title}"), dim())]),
            };
            let rect = Rect::new(x - 1, y, w + 1, 1);
            if i == self.at {
                frame.buffer_mut().set_style(rect, Style::new().bg(if app.on_agent { Color::Indexed(236) } else { SELECTED }));
            }
            put(frame, x, y, w, line);
            hit(app, rect.x, y, rect.width, 1, Hit::RightRow(i));
            y += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sidebar_docks_at_full_size_and_covers_a_small_terminal() {
        assert_eq!((width(160), width(100), width(81), width(80)), (53, 33, 32, 80));
    }

    #[test]
    fn numbers_choose_sections_in_header_order() {
        for (key, expected) in [('1', Section::Files), ('2', Section::Changes), ('3', Section::Review), ('4', Section::Notes)] {
            assert_eq!(section_key(KeyCode::Char(key).into()), Some(expected));
        }
        assert_eq!(section_key(KeyCode::Char('5').into()), None);
        assert_eq!(section_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::ALT)), None);
    }

    #[test]
    fn changes_show_the_checkout_totals_and_file_status() {
        let file = |status: &str, added, removed| engine::model::File { status: status.into(), added, removed, ..Default::default() };
        let rows = [
            Row::Change("src/store.rs".into(), file("M", 38, 9)),
            Row::Change("tests/store_atomic.rs".into(), file("A", 52, 0)),
            Row::Change("src/notes.rs".into(), file("M", 6, 3)),
        ];
        let local = if cfg!(target_os = "macos") { "this Mac" } else { "this computer" };
        assert_eq!(Section::Changes.heading("atomic-save", "box", 30).to_string(), "Changes  atomic-save · box");
        assert_eq!(Section::Changes.heading("sydney", "local", 30).to_string(), format!("Changes  sydney · {local}"));
        assert_eq!(Section::Files.heading("sydney", "", 30).to_string(), format!("Files  sydney · {local}"));
        assert_eq!(Section::Review.heading("sydney", "local", 30).to_string(), format!("Review  sydney · {local}"));
        let all = summary(&rows).to_string();
        assert_eq!(all, "3 files · +96 \u{2212}12");
        assert!(!all.contains('-'));
        assert_eq!(change("src/store.rs", &file("M", 38, 9), 30).to_string(), "store.rs src  +38 \u{2212}9  M");
        assert_eq!(change("tests/store_atomic.rs", &file("A", 52, 0), 40).to_string(), "store_atomic.rs tests  +52  A");
        assert_eq!(change("src/cart.js", &file("D", 0, 7), 30).to_string(), "cart.js src  \u{2212}7  D");
        assert_eq!(change("empty", &file("A", 0, 0), 30).to_string(), "empty  A");
        assert_eq!(summary(&[]).to_string(), "0 files");
        assert_eq!(summary(&rows[..1]).to_string(), "1 file · +38 \u{2212}9");
        assert_eq!(summary(&rows[1..2]).to_string(), "1 file · +52");
        assert_eq!(summary(&[Row::Change("src/cart.js".into(), file("D", 0, 7))]).to_string(), "1 file · \u{2212}7");
    }

    #[test]
    fn a_narrow_review_keeps_the_location_under_the_finding() {
        let items = vec![
            ("NEEDS YOU", review::Home::Finding("t1".into()), "! Test an empty query".into(), "src/search.js:5".into()),
            ("FILES", review::Home::Folder("src".into()), "src".into(), "2 files  +12".into()),
        ];
        let rows = review_rows(items, 0, 30, true);
        assert_eq!(rows[1].1.to_string().trim(), "! Test an empty query");
        assert_eq!(rows[2].1.to_string().trim(), "src/search.js:5");
        assert_eq!(rows.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [None, Some(0), Some(0), None, None, Some(1)]);
    }

    #[test]
    fn left_folds_an_open_folder_and_steps_up_to_its_parent() {
        let files = vec![
            review::File { path: "src/sub/deep/a.rs".into(), ..Default::default() },
            review::File { path: "src/other.rs".into(), ..Default::default() },
            review::File { path: "README.md".into(), ..Default::default() },
        ];
        let rows: Vec<_> = review::tree(&files, &HashSet::new(), "", false).into_iter().map(Row::File).collect();
        let mut panel = Sidebar {
            root: PathBuf::new(), section: Section::Files, visible: (0..rows.len()).collect(), rows, at: 2,
            folded: HashSet::new(), filter: String::new(), filtering: false, loading: None, error: None,
        };
        assert_eq!(panel.selected().map(Row::name), Some("src/sub/deep/a.rs"));
        panel.fold_or_parent();
        assert_eq!(panel.selected().map(Row::name), Some("src/sub/deep"));
        panel.fold_or_parent();
        assert!(panel.folded.contains("src/sub/deep"));
        assert_eq!(panel.visible.len(), 4);
        panel.fold_or_parent();
        assert_eq!(panel.selected().map(Row::name), Some("src"));
    }
}
