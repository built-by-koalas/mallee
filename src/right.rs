//! Files, changes, the current review and project notes beside the thread.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

use mallee::alone::{self, Change, ChangedFile};
use mallee::filetree;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::{App, Edge, Hit, Overlay, mux, review, tabs, view};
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
        let room = width.saturating_sub(name.len() + 2);
        let both = format!("{checkout} · {host}");
        // no room for both: the checkout, without the machine
        let place = if Span::raw(&both).width() <= room { both } else { cut(checkout, room) };
        Line::from(vec![Span::raw(name).bold(), Span::styled(format!("  {place}"), dim())])
    }
}

fn section_key(key: KeyEvent) -> Option<Section> {
    match key.code {
        KeyCode::Char(c @ '1'..='4') if key.modifiers.is_empty() => Some(SECTIONS[c as usize - '1' as usize]),
        _ => None,
    }
}

/// Changes' two groups: what is not committed yet, then the branch's
/// commits since its base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group { Uncommitted, Branch }

impl Group {
    /// The diffs a row of the group opens.
    fn slug(self) -> &'static str {
        match self {
            Self::Uncommitted => review::UNCOMMITTED,
            Self::Branch => review::CHANGES,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Uncommitted => "Not committed",
            Self::Branch => "Committed",
        }
    }
}

enum Row {
    File(filetree::Entry),
    Change(ChangedFile, Group),
    Note { slug: String, title: String, file: PathBuf },
}

impl Row {
    fn name(&self) -> &str {
        match self {
            Self::File(e) => &e.path,
            Self::Change(f, _) => f.path.to_str().unwrap_or_default(),
            Self::Note { slug, .. } => slug,
        }
    }
}

/// The checkout's uncommitted edits, then its branch's files since its base, as mallee's core
/// lists them for the status bar's totals.
pub(super) fn changes(root: &Path) -> Result<(Vec<ChangedFile>, Vec<ChangedFile>), String> {
    let here = root.to_string_lossy();
    let branch = match alone::checkout_status(&here, &here) {
        Some(tree) => alone::checkout_changes(&tree)?,
        None => vec![],
    };
    Ok((alone::checkout_edits(root)?, branch))
}

pub(super) fn letter(kind: Change) -> &'static str {
    match kind {
        Change::Added => "A",
        Change::Modified => "M",
        Change::Deleted => "D",
    }
}

fn load(root: &Path, section: Section) -> Result<Vec<Row>, String> {
    match section {
        Section::Files => {
            let files: Vec<_> = review::checkout_files(root)?.into_iter().map(|f| filetree::Item { path: f.path, read: true, ..Default::default() }).collect();
            Ok(filetree::build(&files, &HashSet::new(), "").rows.into_iter().map(Row::File).collect())
        }
        Section::Changes => {
            let (edits, branch) = changes(root)?;
            let edits = edits.into_iter().map(|f| Row::Change(f, Group::Uncommitted));
            Ok(edits.chain(branch.into_iter().map(|f| Row::Change(f, Group::Branch))).collect())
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

fn change_kind(kind: Change) -> filetree::Kind {
    match kind {
        Change::Added => filetree::Kind::Added,
        Change::Modified => filetree::Kind::Modified,
        Change::Deleted => filetree::Kind::Deleted,
    }
}

fn group_items(rows: &[Row], group: Group) -> Vec<filetree::Item> {
    rows.iter()
        .filter_map(|r| match r {
            Row::Change(f, g) if *g == group => Some(filetree::Item {
                path: f.path.to_string_lossy().into_owned(),
                kind: change_kind(f.kind),
                added: f.added,
                removed: f.deleted,
                ..Default::default()
            }),
            _ => None,
        })
        .collect()
}

fn fold_key(group: Group, path: &str) -> String {
    format!("{}::{path}", group.slug())
}

fn group_folded(folded: &HashSet<String>, group: Group) -> HashSet<String> {
    let prefix = format!("{}::", group.slug());
    folded.iter().filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned)).collect()
}

/// The shared folder stripped from a `Files` tree, if every file sits inside one.
fn rows_prefix(rows: &[Row]) -> String {
    rows.iter()
        .find_map(|r| {
            let Row::File(e) = r else { return None };
            (e.depth == 0)
                .then(|| e.path.strip_suffix(&e.name).filter(|p| !p.is_empty()).map(str::to_owned))
                .flatten()
        })
        .unwrap_or_default()
}

pub(super) struct Sidebar {
    root: PathBuf,
    section: Section,
    rows: Vec<Row>,
    visible: Vec<usize>,
    /// Changes rows built as two folder trees (Not committed, then Committed), with each file's kind.
    change_rows: Vec<(Group, filetree::Entry, filetree::Kind)>,
    change_prefixes: Vec<(Group, String)>,
    at: usize,
    folded: HashSet<String>,
    filter: String,
    filtering: bool,
    loading: Option<JoinHandle<Result<Vec<Row>, String>>>,
    error: Option<String>,
    /// Drawn beside the thread, not over it: a click in the thread gives it the keys.
    docked: std::cell::Cell<bool>,
    /// A file or a diff in a tab beside it kept the keys, until a row here is clicked.
    lent: bool,
}

impl Sidebar {
    fn new(root: PathBuf, section: Section) -> Self {
        let mut panel = Self { root, section, rows: vec![], visible: vec![], change_rows: vec![], change_prefixes: vec![], at: 0, folded: HashSet::new(),
            filter: String::new(), filtering: false, loading: None, error: None, docked: Default::default(), lent: false };
        if section != Section::Review { panel.reload(); }
        panel
    }

    fn reload(&mut self) {
        let (root, section) = (self.root.clone(), self.section);
        self.loading = Some(std::thread::spawn(move || load(&root, section)));
    }

    #[cfg(test)]
    pub(super) fn reading(&self) -> bool { self.loading.is_some() }

    fn selected(&self) -> Option<&Row> {
        self.visible.get(self.at).map(|&i| &self.rows[i])
    }

    fn selected_change(&self) -> Option<&(Group, filetree::Entry, filetree::Kind)> {
        self.change_rows.get(self.at)
    }

    fn item_count(&self) -> usize {
        if self.section == Section::Changes { self.change_rows.len() } else { self.visible.len() }
    }

    fn selected_key(&self) -> Option<String> {
        if self.section == Section::Changes {
            let (g, e, _) = self.selected_change()?;
            Some(fold_key(*g, &e.path))
        } else {
            self.selected().map(|r| r.name().to_owned())
        }
    }

    fn fold_or_parent(&mut self) {
        if self.section == Section::Changes {
            let Some((g, e, _)) = self.selected_change() else { return };
            let (g, path, is_dir) = (*g, e.path.clone(), e.file.is_none());
            let key = fold_key(g, &path);
            if is_dir && !self.folded.contains(&key) {
                self.folded.insert(key);
                self.filter();
                return;
            }
            for ancestor in Path::new(&path).ancestors().skip(1) {
                let Some(parent) = ancestor.to_str().filter(|p| !p.is_empty()) else { continue };
                if let Some(i) = self.change_rows.iter().position(|(cg, ce, _)| *cg == g && ce.file.is_none() && ce.path == parent) {
                    self.at = i;
                    return;
                }
            }
            return;
        }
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

    fn toggle_fold_all(&mut self) {
        if !self.folded.is_empty() {
            self.folded.clear();
            self.filter();
            return;
        }
        match self.section {
            Section::Files => {
                for row in &self.rows {
                    if let Row::File(e) = row && e.file.is_none() {
                        self.folded.insert(e.path.clone());
                    }
                }
            }
            Section::Changes => {
                for group in [Group::Uncommitted, Group::Branch] {
                    let items = group_items(&self.rows, group);
                    for folder in filetree::folders(&items) {
                        self.folded.insert(fold_key(group, &folder));
                    }
                }
            }
            _ => return,
        }
        self.filter();
    }

    fn filter(&mut self) {
        if self.section == Section::Changes {
            self.change_rows.clear();
            self.change_prefixes.clear();
            for group in [Group::Uncommitted, Group::Branch] {
                let items = group_items(&self.rows, group);
                if items.is_empty() {
                    continue;
                }
                let shut = group_folded(&self.folded, group);
                let built = filetree::build(&items, &shut, &self.filter);
                if built.rows.is_empty() {
                    continue;
                }
                self.change_prefixes.push((group, built.prefix));
                for entry in built.rows {
                    let kind = entry.file.and_then(|i| items.get(i)).map_or(filetree::Kind::Modified, |f| f.kind);
                    self.change_rows.push((group, entry, kind));
                }
            }
            self.at = self.at.min(self.change_rows.len().saturating_sub(1));
            return;
        }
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

    fn paste(&mut self, text: &str) -> bool {
        if !self.filtering || text.is_empty() { return false; }
        self.filter.push_str(text.lines().next().unwrap_or_default());
        self.at = 0;
        self.filter();
        true
    }

    fn poll(&mut self) {
        if !self.loading.as_ref().is_some_and(JoinHandle::is_finished) { return; }
        let job = self.loading.take().unwrap();
        match job.join().unwrap_or_else(|_| Err("Could not read this checkout".into())) {
            Ok(rows) => {
                let held = self.selected_key();
                self.rows = rows;
                self.error = None;
                self.filter();
                if let Some(key) = held {
                    let pos = if self.section == Section::Changes {
                        self.change_rows.iter().position(|(g, e, _)| fold_key(*g, &e.path) == key)
                    } else {
                        self.visible.iter().position(|&i| self.rows[i].name() == key)
                    };
                    if let Some(i) = pos {
                        self.at = i;
                    }
                }
            }
            Err(e) => {
                self.rows.clear();
                self.visible.clear();
                self.change_rows.clear();
                self.change_prefixes.clear();
                self.error = Some(e);
            }
        }
    }
}

fn counts(added: u64, removed: u64) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    if added > 0 { out.push(Span::raw(format!("+{added}")).green()); }
    if removed > 0 {
        let prefix = if out.is_empty() { "" } else { " " };
        out.push(Span::raw(format!("{prefix}\u{2212}{removed}")).red());
    }
    out
}

/// A Changes group's count line from its own rows, a zero count left out. The first group is the
/// frame's one count line when it is the branch's; with edits above it, each says which it is.
fn count(rows: &[Row], group: Group, first: bool) -> Line<'static> {
    let (mut files, mut added, mut removed) = (0, 0, 0);
    for row in rows {
        if let Row::Change(f, g) = row && *g == group { (files, added, removed) = (files + 1, added + f.added, removed + f.deleted); }
    }
    let label = if first && group == Group::Branch { String::new() } else { format!("{} · ", group.label()) };
    let tally = counts(added, removed);
    let dot = if tally.is_empty() { "" } else { " · " };
    let mut line = Line::styled(format!("{label}{}{dot}", review::files(files)), dim());
    line.spans.extend(tally);
    line
}

/// A changed file's row, as the frame draws it: its letter, name and folder, then its counts at the right edge.
fn change(file: &ChangedFile, width: usize) -> Line<'static> {
    let colour = match file.kind {
        Change::Added => Color::Green,
        Change::Deleted => Color::Red,
        Change::Modified => Color::Yellow,
    };
    let tally = counts(file.added, file.deleted);
    let tail = tally.iter().map(Span::width).sum::<usize>();
    let room = width.saturating_sub(tail + 2 + if tally.is_empty() { 0 } else { 2 });
    let path = file.path.to_string_lossy();
    let (name, folder) = path.rsplit_once('/').map_or((path.as_ref(), None), |(dir, name)| (name, Some(dir)));
    let name = cut(name, room);
    let mut line = Line::from(vec![Span::styled(format!("{} ", letter(file.kind)), Style::new().fg(colour).bold()), Span::raw(name.clone())]);
    let used = Span::raw(&name).width();
    if let Some(folder) = folder && room > used + 1 {
        line.spans.push(Span::styled(format!(" {}", cut(folder, room - used - 1)), dim()));
    }
    line.spans.push(Span::raw(" ".repeat(width.saturating_sub(line.width() + tail))));
    line.spans.extend(tally);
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
        let bg = match (held, focused) {
            (true, true) => SELECTED,
            (true, _) => Color::Indexed(239),
            _ => Color::Reset,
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
                Span::styled(format!(" {name}{gap} "), text),
                Span::styled(format!("  {right} ›"), meta),
            ]).bg(bg)));
        }
    }
    rows
}

pub(super) fn review_page(rows: &[(Option<usize>, Line<'static>)], at: usize, page: usize) -> usize {
    let first = rows.iter().position(|(i, _)| *i == Some(at)).unwrap_or(0);
    let last = rows.iter().rposition(|(i, _)| *i == Some(at)).unwrap_or(first);
    if last + 1 <= page { return 0; }
    let mut start = (last + 1).saturating_sub(page).min(first);
    while start < first && rows[start].0.is_some() && start > 0 && rows[start - 1].0 == rows[start].0 {
        start += 1;
    }
    while start < first && rows[start].0.is_none() && rows[start].1.spans.is_empty() {
        start += 1;
    }
    start
}

fn park_review(parked: &mut Option<review::Review>, current: Option<review::Review>) {
    // (a comment half written is in no file yet: it never gives way to a review without one)
    let written = parked.as_ref().is_some_and(|p| p.writing.is_some());
    if let Some(r) = current && (r.writing.is_some() || !written && (!r.browse || parked.is_none())) {
        *parked = Some(r);
    }
}

const SELECTED: Color = Color::Rgb(18, 49, 46);
/// From here the thread keeps a readable width beside it (the left sidebar gives its room first).
const DOCKED: u16 = 100;

pub(super) fn width(cols: u16) -> u16 {
    if cols < DOCKED { cols } else { (cols / 3).max(SIDEBAR) }
}

/// Whether the right sidebar lies over the thread, as last drawn.
pub(super) fn over(app: &App) -> bool {
    !app.on_agent && app.right.as_ref().is_some_and(|p| !p.docked.get())
}

pub(super) fn main_width(app: &App, cols: u16) -> u16 {
    if app.right.is_some() {
        if cols < DOCKED { cols } else { cols - width(cols) }
    } else if app.split_review() && cols >= view::REVIEW_SPLIT {
        view::split_side(app, cols)
    } else {
        cols
    }
}

use crate::grid::{MARGIN, RULE, SIDEBAR};

const REVIEW_TOP: u16 = 3;

impl App {
    pub(super) fn toggle_right(&mut self) {
        if self.right.is_some() { return self.close_right(); }
        let of_page = self.page.as_ref().and_then(|(_, p)| p.checkout(self));
        let root = match of_page.map_or_else(|| self.thread_folder(), Ok) {
            Ok(root) => root,
            Err(why) => return self.session.note = why,
        };
        self.left_at = None;
        self.on_agent = false;
        // A file viewer can still be sliding out when the sidebar is requested.
        if matches!(self.review_slide, Some((_, false))) || self.split_review() && self.review.as_ref().is_some_and(|r| r.browse || r.root != root) {
            park_review(&mut self.parked, self.review.take());
            self.reviews_rebase = true;
        }
        self.review_slide = None;
        // A review in a document tab stays there: its sidebar section would be empty.
        let section = if self.split_review() { Section::Review } else { Section::Changes };
        self.right = Some(Sidebar::new(root, section));
    }

    /// The checkout of the thread in hand, a sub's where that is shown; or why it can't be browsed from here.
    fn thread_folder(&self) -> Result<PathBuf, String> {
        let Some(sub) = self.current_sub() else { return Ok(self.checkout().to_path_buf()) };
        if let Some(host) = sub.place.strip_prefix('@') {
            return Err(format!("Open {} on {host} to browse its checkout", sub.name));
        }
        let path = mux::tagged(&sub.pane, "worktree");
        let path = if path.is_empty() { mux::cwd(&sub.pane) } else { path };
        if path.is_empty() { return Err(format!("Could not find {}’s checkout", sub.name)); }
        Ok(PathBuf::from(path))
    }

    /// A page has gone: what stood beside it goes too, unless it is the thread's own folder. A review of another
    /// one beside the thread would send its findings to the thread's agent.
    pub(super) fn close_right_of_page(&mut self) {
        if self.right.as_ref().is_some_and(|p| self.thread_folder().ok().as_ref() != Some(&p.root)) { self.close_right(); }
    }

    /// ◨ clicked: opened beside the thread, or beside a shell, what you type next still goes where it went.
    pub(super) fn click_right(&mut self) {
        let written = self.on_agent;
        self.toggle_right();
        let beside = self.cols >= DOCKED;
        self.on_agent = self.right.is_some() && beside && (written || self.review.is_none());
        self.lend(beside);
        if self.right.is_some() && !beside { self.tabs.typing = None; }
    }

    fn lend(&mut self, beside: bool) {
        let tab = self.review.is_some() && !self.split_review();
        if let Some(panel) = &mut self.right { panel.lent = beside && tab; }
    }

    pub(super) fn close_right(&mut self) {
        if let Some(panel) = self.right.take() {
            if panel.section == Section::Notes { self.note_open = None; }
            if self.split_review() { park_review(&mut self.parked, self.review.take()); }
            self.on_agent = false;
        }
    }

    pub(super) fn select_right(&mut self, section: Section) {
        let Some(panel) = &self.right else { return };
        self.on_agent = false;
        if panel.section == section { return; }
        let root = panel.root.clone();
        // The review section is the review beside the thread, not one in a document tab.
        if section == Section::Review && self.tabs.strip.active != 0 {
            // (beside a page it stays there: the page's checkout is not the thread's, whose agent would be sent its findings)
            if self.page.is_some() { self.put_away_review(); self.tabs.strip.active = 0; } else { self.show_tab(tabs::Tab::Thread); }
        }
        self.close_right();
        if section == Section::Review {
            let mut r = if let Some(mut review) = self.parked.take_if(|r| !r.browse && r.root == root) {
                review.refresh();
                review
            } else {
                review::Review::current(root.clone())
            };
            if r.writing.is_none() && !r.filtering { r.home = true; }
            r.agent = self.session.agent.clone();
            self.review = Some(r);
        }
        self.right = Some(Sidebar::new(root, section));
    }

    fn open_right_row(&mut self) {
        let Some(panel) = &mut self.right else { return };
        // a tab reads this thread's checkout, and a page's can be another
        let tab = if panel.section == Section::Changes { panel.selected_change().is_some_and(|(_, e, _)| e.file.is_some()) }
            else { matches!(panel.selected(), Some(Row::File(e)) if e.file.is_some()) };
        if tab && self.page.is_some() && panel.root != self.opened_in.as_deref().unwrap_or(&self.session.root) {
            return self.session.note = "Open this checkout's own thread to read its files".into();
        }
        if panel.section == Section::Changes {
            match panel.selected_change() {
                Some((g, e, _)) if e.file.is_none() => {
                    let key = fold_key(*g, &e.path);
                    if !panel.folded.remove(&key) { panel.folded.insert(key); }
                    panel.filter();
                }
                Some((g, e, _)) => {
                    let tab = tabs::Tab::Diff { path: e.path.clone(), slug: g.slug().into() };
                    self.show_tab(tab);
                }
                None => {}
            }
            return;
        }
        match panel.selected() {
            Some(Row::File(e)) if e.file.is_none() => {
                let path = e.path.clone();
                if !panel.folded.remove(&path) { panel.folded.insert(path); }
                panel.filter();
            }
            Some(Row::File(e)) => {
                let path = e.path.clone();
                self.show_tab(tabs::Tab::File(path));
            }
            Some(Row::Change(f, group)) => {
                // The file's diff in a tab, read from mallee's core: the checkout's current review is left alone.
                let tab = tabs::Tab::Diff { path: f.path.to_string_lossy().into_owned(), slug: group.slug().into() };
                self.show_tab(tab);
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
        if matches!(panel.section, Section::Files | Section::Changes) && panel.loading.is_none() && self.refreshed_at.elapsed() >= mallee::attention::every(crate::REFRESH.0, crate::REFRESH.1) {
            self.refreshed_at = std::time::Instant::now();
            panel.reload();
        }
    }

    pub(super) fn paste_right(&mut self, text: &str) -> bool {
        let Some(panel) = &mut self.right else { return false };
        if self.overlay != Overlay::None || self.on_agent || text.is_empty() || panel.lent && self.review.is_some() { return false; }
        if panel.section == Section::Review && let Some(r) = &mut self.review {
            if r.filtering {
                r.filter.push_str(text.lines().next().unwrap_or_default());
                return true;
            }
            return r.paste(text);
        }
        // The sidebar has the keys: a paste never lands in the composer it hides.
        panel.paste(text);
        true
    }

    pub(super) fn right_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        let Some(panel) = &mut self.right else { return false };
        if self.overlay != Overlay::None { return false; }
        // Docked beside the thread, ⌃H and ⌃L move the keys between the two, as they do beside a review.
        let docked = panel.docked.get() && self.review.is_none();
        if docked && key.modifiers == KeyModifiers::CONTROL && key.code == Char(if self.on_agent { 'l' } else { 'h' }) {
            self.on_agent = !self.on_agent;
            return true;
        }
        if self.on_agent || panel.lent && self.review.is_some() { return false; }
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
            // (beside a page it has no place without its sidebar)
            if self.page.is_none() { self.right = None; }
        } else if panel.section == Section::Review && self.review.is_some() {
            return false;
        } else if !(key.modifiers - KeyModifiers::SHIFT).is_empty() {
            // Over the thread a chord means the thread; beside it, the sidebar can stay.
            if !docked { self.close_right(); }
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
            let last = panel.item_count().saturating_sub(1);
            match key.code {
                Up | Char('k') => panel.at = panel.at.saturating_sub(1),
                Down | Char('j') => panel.at = (panel.at + 1).min(last),
                Home | Char('g') => panel.at = 0,
                End | Char('G') => panel.at = last,
                PageUp => panel.at = panel.at.saturating_sub(10),
                PageDown => panel.at = (panel.at + 10).min(last),
                Enter => self.open_right_row(),
                Right | Char('l') => match panel.section {
                    Section::Changes => match panel.selected_change() {
                        Some((g, e, _)) if e.file.is_none() && !panel.folded.contains(&fold_key(*g, &e.path)) => {
                            panel.at = (panel.at + 1).min(last);
                        }
                        _ => self.open_right_row(),
                    },
                    _ => match panel.selected() {
                        Some(Row::File(e)) if e.file.is_none() && !panel.folded.contains(&e.path) => {
                            panel.at = (panel.at + 1).min(last);
                        }
                        _ => self.open_right_row(),
                    },
                },
                Left | Char('h') if matches!(panel.section, Section::Files | Section::Changes) => panel.fold_or_parent(),
                Char('z') if matches!(panel.section, Section::Files | Section::Changes) => panel.toggle_fold_all(),
                Char(' ') if panel.section == Section::Changes && panel.selected_change().is_some_and(|(_, e, _)| e.file.is_none()) => self.open_right_row(),
                Char(' ') if matches!(panel.selected(), Some(Row::File(e)) if e.file.is_none()) => self.open_right_row(),
                Char('/') => {
                    panel.filtering = true;
                    if panel.section == Section::Files { panel.folded.clear(); }
                    panel.filter();
                }
                Esc if !panel.filter.is_empty() => { panel.filter.clear(); panel.filter(); }
                Esc | Char('q') => self.close_right(),
                _ => {}
            }
        }
        true
    }

    pub(super) fn right_mouse(&mut self, m: MouseEvent, target: Option<Hit>) -> bool {
        let Some(panel) = self.right.as_mut().filter(|_| self.overlay == Overlay::None) else { return false };
        if matches!(m.kind, MouseEventKind::Down(MouseButton::Left) | MouseEventKind::ScrollUp | MouseEventKind::ScrollDown)
            && matches!(target, Some(Hit::RightSection(_) | Hit::RightRow(_) | Hit::RightBody)) { panel.lent = false; }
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
                _ if self.review.is_none() && self.right.as_ref().is_some_and(|p| p.docked.get()) => self.on_agent = true,
                _ if self.review.is_none() && !matches!(target, Some(Hit::PlanClose | Hit::PlanBody)) => self.close_right(),
                _ => self.lend(self.right.as_ref().is_some_and(|p| p.docked.get())),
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
    if let Some(panel) = &app.right { panel.docked.set(full.width >= DOCKED); }
    if app.right.is_some() && app.on_agent && full.width < DOCKED {
        if let Some(r) = &app.review { r.x.set(full.width); }
        return view::screen(app, frame);
    }
    if app.right.is_none() {
        let Some(r) = app.review.as_ref().filter(|_| app.split_review()) else { return view::screen(app, frame) };
        if full.width < view::REVIEW_SPLIT {
            r.x.set(0);
            if app.on_agent { return view::screen(app, frame); }
            return review::draw(r, frame, Rect { width: full.width.saturating_sub(MARGIN), ..full }, true);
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
        // beside the thread it starts after the rule; under the right sidebar's tabs, at the sidebar's edge
        let off = u16::from(app.right.is_none());
        r.x.set(x + off);
        if app.right.is_none() || (shown >= 8 && full.height >= 5) {
            let area = Rect::new(x + off, top, shown.saturating_sub(off), full.height.saturating_sub(top));
            pane(frame, area, cols - off, false, |f| {
                let margin = if app.right.is_some() { 1 } else { MARGIN };
                review::draw(r, f, Rect { width: (cols - off).saturating_sub(margin), ..f.area() }, !app.on_agent)
            });
            if shown == cols && r.rule.get() > 0 { hit(app, area.x + r.rule.get(), top, 1, area.height, Hit::Edge(Edge::Files)); }
        }
    }
    if x > 0 && shown > 0 {
        for y in 0..full.height { put(frame, x, y, 1, Line::styled("│", branch().bg(Color::Reset))); }
    }
}

impl Sidebar {
    fn draw(&self, app: &App, frame: &mut Frame, area: Rect) {
        let (x, w) = (area.x + MARGIN, area.width.saturating_sub(MARGIN + 1));
        let h = if self.section == Section::Review { REVIEW_TOP } else { area.height };
        hit(app, area.x, 0, area.width, h, Hit::RightBody);
        if w < 5 || area.height < 5 { return put(frame, area.x, 0, area.width, Line::raw("Esc back")); }
        let right = area.x + area.width;
        let mut col = x;
        put(frame, x - 1, RULE, w + 2, Line::styled("─".repeat((w + 2) as usize), branch()));
        for section in SECTIONS {
            if col >= right { break; }
            let label = section.label();
            let len = (label.len() as u16 + 2).min(right - (col - 1));
            let active = self.section == section;
            if active {
                put(frame, col - 1, RULE, len, Line::styled("━".repeat(len as usize), Style::new().fg(accent())));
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
        put(frame, x, RULE + 1, w, self.section.heading(checkout, host, w as usize));
        if self.section == Section::Review { return; }
        let bottom = area.height - 1;
        let hint = if matches!(self.section, Section::Files | Section::Changes) {
            if self.filtering {
                Line::from(vec![
                    Span::styled("↑↓", Style::new().fg(accent()).bold()), Span::styled(" select  ", dim()),
                    Span::styled("Enter", Style::new().fg(accent()).bold()), Span::styled(" open  ", dim()),
                    Span::styled("Esc", Style::new().fg(accent()).bold()), Span::styled(" clear", dim()),
                ])
            } else {
                Line::from(vec![
                    Span::styled("←→", Style::new().fg(accent()).bold()), Span::styled(" fold  ", dim()),
                    Span::styled("z", Style::new().fg(accent()).bold()), Span::styled(" all  ", dim()),
                    Span::styled("/", Style::new().fg(accent()).bold()), Span::styled(" filter", dim()),
                ])
            }
        } else {
            let key = |k: String| Span::styled(k, Style::new().fg(accent()).bold());
            let bound = |binding| key(app.keys.hint(binding, "").trim_end().to_owned());
            let mut spans = vec![key("1–4".into()), Span::styled(" section  ", dim())];
            if w >= 36 { spans.extend([bound("enter"), Span::styled(" open  ", dim())]); }
            spans.extend([bound("esc"), Span::styled(" back", dim())]);
            if w >= 48 && self.docked.get() { spans.extend([Span::raw("  "), key("⌃H".into()), Span::styled(" thread", dim())]); }
            Line::from(spans)
        };
        put(frame, x, bottom, w, hint);
        let filter = if self.filtering || !self.filter.is_empty() {
            format!("/ {}{}", self.filter, if self.filtering { "▍" } else { "" })
        } else { "/ filter".into() };
        let files_prefix = if self.section == Section::Files { rows_prefix(&self.rows) } else { String::new() };
        let filter_line = Line::styled(filter, if self.filtering { Style::new().fg(accent()) } else { dim() });
        if !files_prefix.is_empty() {
            let note = Line::styled(format!("all in {files_prefix}"), dim());
            let nw = note.width() as u16;
            let show = nw > 0 && filter_line.width() as u16 + 2 + nw <= w;
            put(frame, x, 3, if show { w.saturating_sub(nw + 2) } else { w }, filter_line);
            if show {
                put(frame, x + w - nw, 3, nw, note);
            }
        } else {
            put(frame, x, 3, w, filter_line);
        }
        let mut y = 5;
        if let Some(error) = &self.error { return put(frame, x, y, w, Line::styled(cut(error, w as usize), Style::new().yellow())); }
        if self.rows.is_empty() && self.loading.is_some() { return put(frame, x, y, w, Line::styled("Loading…", dim())); }
        let empty_now = if self.section == Section::Changes { self.change_rows.is_empty() } else { self.visible.is_empty() };
        if empty_now {
            let empty = match self.section {
                _ if !self.filter.is_empty() => "No matches",
                Section::Notes => "No project notes",
                Section::Changes => "No changes",
                _ => "No files",
            };
            return put(frame, x, y, w, Line::styled(empty, dim()));
        }
        // Each row, with Changes' count line over each of its groups.
        let mut lines = vec![];
        if self.section == Section::Changes {
            let entries: Vec<filetree::Entry> = self.change_rows.iter().map(|(_, e, _)| e.clone()).collect();
            let layout = review::TreeLayout::new(&entries, w as usize, &self.filter, false);
            let mut group = None;
            for (i, (g, entry, kind)) in self.change_rows.iter().enumerate() {
                if group != Some(*g) {
                    if group.is_some() { lines.push((None, Line::default())); }
                    let mut head = count(&self.rows, *g, group.is_none());
                    let prefix_note = self.change_prefixes.iter().find(|(pg, _)| *pg == *g).map(|(_, p)| p.as_str()).filter(|p| !p.is_empty());
                    if let Some(prefix) = prefix_note {
                        let tail = format!("all in {prefix}");
                        let tw = Span::raw(&tail).width();
                        if head.width() + 2 + tw <= w as usize {
                            head.spans.push(Span::styled(format!("  {tail}"), dim()));
                            lines.push((None, head));
                        } else {
                            lines.push((None, head));
                            lines.push((None, Line::styled(cut(&tail, w as usize), dim())));
                        }
                    } else {
                        lines.push((None, head));
                    }
                    group = Some(*g);
                }
                let (line, _) = review::tree_row(entry, *kind, false, &layout, i == self.at, !app.on_agent);
                lines.push((Some(i), line));
            }
        } else {
            for (i, &index) in self.visible.iter().enumerate() {
                let line = match &self.rows[index] {
                    Row::File(e) => {
                        let indent = "  ".repeat(e.depth);
                        let arrow = if e.file.is_some() { "  " } else if self.folded.contains(&e.path) { "▸ " } else { "▾ " };
                        let label = cut(&e.name, (w as usize).saturating_sub(indent.len() + 2));
                        Line::styled(format!("{indent}{arrow}{label}"), if e.file.is_none() && i != self.at { dim() } else { Style::new() })
                    }
                    Row::Change(file, _) => change(file, w as usize),
                    Row::Note { slug, title, .. } => {
                        let slug = cut(slug, w as usize);
                        let room = (w as usize).saturating_sub(Span::raw(&slug).width() + 2);
                        let title = if room > 1 { cut(title, room) } else { String::new() };
                        Line::from(vec![Span::raw(slug), Span::styled(format!("  {title}"), dim())])
                    }
                };
                lines.push((Some(i), line));
            }
        }
        let n = bottom.saturating_sub(y) as usize;
        let held = lines.iter().position(|(i, _)| *i == Some(self.at)).unwrap_or(0);
        let start = held.saturating_sub(n / 2).min(lines.len().saturating_sub(n));
        for (i, line) in lines.into_iter().skip(start).take(n) {
            let Some(i) = i else {
                put(frame, x, y, w, line);
                y += 1;
                continue;
            };
            let rect = Rect::new(x - 1, y, w + 1, 1);
            if i == self.at {
                let bg = if app.on_agent { Color::Indexed(236) } else { SELECTED };
                frame.buffer_mut().set_style(rect, Style::new().bg(bg));
                if !app.on_agent {
                    put(frame, rect.x, y, 1, Line::styled("▌", Style::new().fg(accent()).bg(bg)));
                }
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
    use std::time::Duration;

    #[test]
    fn the_button_and_ctrl_k_leave_what_is_typed_where_it_is() {
        crate::plan_comments::alone("right::tests::the_button_and_ctrl_k_leave_what_is_typed_where_it_is", || {
            use crate::{sizes, terminals::Typing, review::{Review, Side}};
            let find = KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL);
            let click = |app: &mut App| {
                app.hits.borrow_mut().push((Rect::new(5, 0, 1, 1), Hit::Leader('i')));
                app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 5, row: 0, modifiers: KeyModifiers::NONE });
            };
            let review = || Review::kept(std::env::current_dir().unwrap(), "worktree");
            // over the thread the panel closes for ⌃K, and the draft is whole
            let mut app = sizes::app("thread");
            app.cols = 80;
            app.input.set("a draft");
            app.input.at = 2;
            app.toggle_right();
            app.right.as_ref().unwrap().docked.set(false);
            app.key(find);
            assert!(app.overlay == Overlay::Ribbon && app.right.is_none());
            app.key(KeyCode::Esc.into());
            assert_eq!((app.input.text.as_str(), app.overlay == Overlay::None), ("a draft", true));
            // the review's search keeps its keys
            let mut app = sizes::app("thread");
            app.cols = 160;
            let mut r = review();
            (r.filtering, r.side) = (true, Side::Files);
            app.review = Some(r);
            app.key(find);
            assert!(app.overlay == Overlay::None && app.review.as_ref().unwrap().filtering);
            // the agent's card beside a review
            app.review = Some(review());
            app.review.as_ref().unwrap().x.set(80);
            app.on_agent = true;
            click(&mut app);
            assert!(app.right.is_some() && app.on_agent);
            // a file or a diff keeps its keys, till a row of the panel is clicked
            let mut app = sizes::app("thread");
            app.cols = 160;
            app.tabs.strip.open.push(crate::tabs::Tab::File("a.rs".into()));
            app.tabs.strip.active = app.tabs.strip.open.len() - 1;
            let mut r = review();
            r.side = Side::Files;
            app.review = Some(r);
            click(&mut app);
            app.key(KeyCode::Char('/').into());
            assert!(app.right.as_ref().is_some_and(|p| !p.filtering) && app.review.as_ref().unwrap().filtering);
            // its search has them with the panel open too
            app.key(find);
            assert!(app.overlay == Overlay::None && app.review.as_ref().unwrap().filtering);
            app.key(KeyCode::Esc.into());
            app.right_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 0, row: 0, modifiers: KeyModifiers::NONE }, Some(Hit::RightBody));
            app.key(KeyCode::Char('/').into());
            assert!(app.right.as_ref().is_some_and(|p| p.filtering));
            // a shell
            for (cols, kept) in [(160, true), (80, false)] {
                let mut app = sizes::app("thread");
                app.cols = cols;
                app.tabs.typing = Some(Typing { session: "sh".into(), at: std::time::Instant::now(), size: Default::default(), cursor: None });
                click(&mut app);
                assert_eq!((app.right.is_some(), app.tabs.typing.is_some()), (true, kept), "{cols}");
            }
        });
    }

    #[test]
    fn files_are_read_again_only_while_one_is_named() {
        crate::plan_comments::alone("right::tests::files_are_read_again_only_while_one_is_named", || {
            let app = &mut crate::sizes::app("thread");
            for (text, reads) in [("mail a@b.com", false), ("read @compost.md ", false), ("read @compost.md and water", false), ("read @comp", true), ("@", true)] {
                let before = std::time::Instant::now() - std::time::Duration::from_secs(3);
                while std::sync::Arc::strong_count(&app.files) > 1 { std::thread::sleep(std::time::Duration::from_millis(5)); }
                app.files_read.set(before);
                app.input.set(text);
                app.menu();
                assert_eq!(app.files_read.get() != before, reads, "{text}");
            }
        });
    }

    #[test]
    fn a_sidebar_docks_at_full_size_and_covers_a_small_terminal() {
        assert_eq!((width(160), width(100), width(99), width(81), width(80)), (53, 33, 99, 81, 80));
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
    fn changes_show_each_groups_totals_and_right_aligned_rows() {
        let file = |path: &str, kind, added, deleted| ChangedFile { path: path.into(), kind, added, deleted };
        let branch = [
            Row::Change(file("src/store.rs", Change::Modified, 38, 9), Group::Branch),
            Row::Change(file("tests/store_atomic.rs", Change::Added, 52, 0), Group::Branch),
            Row::Change(file("src/notes.rs", Change::Modified, 6, 3), Group::Branch),
        ];
        assert_eq!(Section::Changes.heading("atomic-save", "box", 30).to_string(), "Changes  atomic-save · box");
        assert_eq!(Section::Changes.heading("sydney", "local", 40).to_string(), "Changes  sydney · this computer");
        assert_eq!(Section::Files.heading("sydney", "", 40).to_string(), "Files  sydney · this computer");
        assert_eq!(Section::Review.heading("sydney", "local", 40).to_string(), "Review  sydney · this computer");
        let all = count(&branch, Group::Branch, true).to_string();
        assert_eq!(all, "3 files · +96 \u{2212}12");
        assert!(!all.contains('-'));
        assert_eq!(count(&branch[1..2], Group::Branch, true).to_string(), "1 file · +52");
        // With edits above it, each group says which it is.
        let edits = [Row::Change(file("src/cart.js", Change::Deleted, 0, 7), Group::Uncommitted)];
        assert_eq!(count(&edits, Group::Uncommitted, true).to_string(), "Not committed · 1 file · \u{2212}7");
        assert_eq!(count(&branch, Group::Branch, false).to_string(), "Committed · 3 files · +96 \u{2212}12");
        let row = |f: ChangedFile, w| change(&f, w).to_string();
        let pad = |n| " ".repeat(n);
        assert_eq!(row(file("src/store.rs", Change::Modified, 38, 9), 30), format!("M store.rs src{}+38 \u{2212}9", pad(10)));
        assert_eq!(row(file("tests/store_atomic.rs", Change::Added, 52, 0), 30), format!("A store_atomic.rs tests{}+52", pad(4)));
        assert_eq!(row(file("src/cart.js", Change::Deleted, 0, 7), 30), format!("D cart.js src{}\u{2212}7", pad(15)));
        assert_eq!(row(file("empty", Change::Added, 0, 0), 30), format!("A empty{}", pad(23)));
        for w in [30, 12] { assert_eq!(change(&file("src/store.rs", Change::Modified, 38, 9), w).width(), w); }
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
            filetree::Item { path: "src/sub/deep/a.rs".into(), ..Default::default() },
            filetree::Item { path: "src/other.rs".into(), ..Default::default() },
            filetree::Item { path: "README.md".into(), ..Default::default() },
        ];
        let rows: Vec<_> = filetree::build(&files, &HashSet::new(), "").rows.into_iter().map(Row::File).collect();
        let mut panel = Sidebar {
            root: PathBuf::new(), section: Section::Files, visible: (0..rows.len()).collect(), rows, change_rows: vec![], change_prefixes: vec![], at: 2,
            folded: HashSet::new(), filter: String::new(), filtering: false, loading: None, error: None, docked: Default::default(), lent: false,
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

    #[test]
    fn changes_list_staged_and_untracked_files_with_an_unborn_head() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(root).status().unwrap().success());
        std::fs::write(root.join("staged.rs"), "fn a() {}\n").unwrap();
        assert!(std::process::Command::new("git").args(["add", "staged.rs"]).current_dir(root).status().unwrap().success());
        std::fs::write(root.join("fresh.rs"), "fn b() {}\nfn c() {}\n").unwrap();
        let rows = load(root, Section::Changes).unwrap();
        assert_eq!(count(&rows, Group::Uncommitted, true).to_string(), "Not committed · 2 files · +3");
        let names: Vec<_> = rows.iter().map(Row::name).collect();
        assert_eq!(names, ["staged.rs", "fresh.rs"]);
        // Opening one lists its group from the core without opening a review: no current review is written.
        let r = review::Review::kept(root.to_path_buf(), review::UNCOMMITTED);
        assert_eq!(r.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["fresh.rs", "staged.rs"]);
        assert!(!root.join(".git/mallee-review").exists());
    }

    #[test]
    fn changes_set_uncommitted_edits_apart_from_the_branch_and_add_up_to_the_checkouts_totals() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(&top).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-qb", "main", "repo"]);
        let (repo, save) = (top.join("repo"), top.join("save"));
        std::fs::write(repo.join("store.rs"), "old\n").unwrap();
        std::fs::write(repo.join("notes.rs"), "a\nb\n").unwrap();
        git(&["-C", "repo", "add", "."]);
        git(&["-C", "repo", "commit", "-qm", "first"]);
        git(&["-C", "repo", "worktree", "add", "-qb", "save", "../save"]);
        std::fs::write(save.join("store.rs"), "one\ntwo\n").unwrap();
        git(&["-C", "save", "commit", "-qam", "save"]);
        std::fs::write(save.join("notes.rs"), "a\nB\nc\n").unwrap();
        let rows = load(&save, Section::Changes).unwrap();
        let shown: Vec<_> = rows.iter().map(|r| match r {
            Row::Change(f, g) => format!("{g:?} {} +{} -{}", f.path.display(), f.added, f.deleted),
            _ => unreachable!(),
        }).collect();
        assert_eq!(shown, ["Uncommitted notes.rs +2 -1", "Branch store.rs +2 -1"]);
        assert_eq!(count(&rows, Group::Uncommitted, true).to_string(), "Not committed · 1 file · +2 \u{2212}1");
        assert_eq!(count(&rows, Group::Branch, false).to_string(), "Committed · 1 file · +2 \u{2212}1");
        // The branch's group is what the checkout's totals count, from the same core function.
        let here = save.to_string_lossy();
        let tree = alone::checkout_status(&here, &here).unwrap();
        assert_eq!((tree.added, tree.deleted), (2, 1));
        assert!(tree.dirty);
        // An uncommitted row opens the edit alone, against HEAD, read from the core.
        let mut r = review::Review::kept(save.clone(), review::UNCOMMITTED);
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while r.rows.is_empty() && std::time::Instant::now() < until { r.poll(); std::thread::sleep(Duration::from_millis(20)); }
        let edited: Vec<_> = r.rows.iter().filter(|row| row.kind != "context").map(|row| (row.kind.as_str(), row.text.as_str())).collect();
        assert_eq!(edited, [("del", "b"), ("add", "B"), ("add", "c")], "{}", r.note);
        assert!(!top.join("repo/.git/mallee-review/current").exists());
    }

    #[test]
    fn opening_over_a_file_browser_keeps_the_parked_review() {
        let mut kept = review::Review::kept(PathBuf::from("."), "worktree");
        kept.writing = Some("keep this draft".into());
        let mut parked = Some(kept);
        let browser = review::Review::picture(PathBuf::from("."), "a.png", "a picture");
        park_review(&mut parked, Some(browser));
        assert_eq!(parked.as_ref().map(|r| (r.browse, r.writing.as_deref())), Some((false, Some("keep this draft"))));
        park_review(&mut parked, Some(review::Review::kept(PathBuf::from("."), "another")));
        assert_eq!(parked.as_ref().and_then(|r| r.writing.as_deref()), Some("keep this draft"), "nor for a review with nothing written");
    }

    #[test]
    fn paste_only_claims_text_while_filtering() {
        let mut panel = Sidebar {
            root: PathBuf::new(), section: Section::Files, rows: vec![], visible: vec![], change_rows: vec![], change_prefixes: vec![], at: 0,
            folded: HashSet::new(), filter: String::new(), filtering: false, loading: None, error: None, docked: Default::default(), lent: false,
        };
        assert!(!panel.paste("hello"));
        assert!(!panel.paste(""));
        panel.filtering = true;
        assert!(!panel.paste(""));
        assert!(panel.paste("store.rs\nsecond line"));
        assert_eq!(panel.filter, "store.rs");
    }

    #[test]
    fn compact_review_paging_never_starts_on_a_location_row_or_hides_the_selected_text() {
        let items = vec![
            ("READ NEXT", review::Home::Stop(0), "1  first stop".into(), "src/a.rs:1".into()),
            ("READ NEXT", review::Home::Stop(1), "2  second stop".into(), "src/b.rs:2".into()),
            ("READ NEXT", review::Home::Stop(2), "3  third stop".into(), "src/c.rs:3".into()),
        ];
        let rows = review_rows(items, 2, 30, true);
        let start = review_page(&rows, 2, 5);
        assert_eq!(rows[start].1.to_string().trim(), "2  second stop");
        let tight = review_page(&rows, 2, 1);
        assert_eq!(rows[tight].1.to_string().trim(), "3  third stop");
    }

    #[test]
    fn a_click_on_a_review_row_under_the_sidebars_tabs_lands_on_that_row() {
        let panel = Sidebar {
            root: PathBuf::new(), section: Section::Review, rows: vec![], visible: vec![], change_rows: vec![], change_prefixes: vec![], at: 0,
            folded: HashSet::new(), filter: String::new(), filtering: false, loading: None, error: None, docked: Default::default(), lent: false,
        };
        let top = review_top(Some(&panel));
        assert_eq!(top, REVIEW_TOP);
        let click = |row| MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 110, row, modifiers: KeyModifiers::NONE };
        let tabs = crate::tabs::Tabs::default();
        assert_eq!(tabs.review_point(click(REVIEW_TOP + 4), 107, top), Some((3, 4)));
        assert_eq!(tabs.review_point(click(1), 107, top), None, "a click on the sidebar's tabs is not the review's");
        assert_eq!(tabs.review_point(click(4), 107, review_top(None)), Some((3, 4)));
    }

    #[test]
    fn changes_groups_render_as_separate_folder_trees_and_fold() {
        let file = |path: &str, kind, added, deleted| ChangedFile { path: path.into(), kind, added, deleted };
        let rows = vec![
            Row::Change(file("src/a.rs", Change::Added, 10, 0), Group::Uncommitted),
            Row::Change(file("src/b.rs", Change::Modified, 2, 1), Group::Uncommitted),
            Row::Change(file("src/c.rs", Change::Modified, 5, 3), Group::Branch),
            Row::Change(file("tests/c.rs", Change::Deleted, 0, 7), Group::Branch),
        ];
        let mut panel = Sidebar {
            root: PathBuf::new(), section: Section::Changes, rows, visible: vec![], change_rows: vec![], change_prefixes: vec![], at: 0,
            folded: HashSet::new(), filter: String::new(), filtering: false, loading: None, error: None, docked: Default::default(), lent: false,
        };
        panel.filter();
        assert_eq!(panel.change_prefixes, [(Group::Uncommitted, "src/".into()), (Group::Branch, String::new())]);
        assert_eq!(panel.change_rows.len(), 6);
        // Folding src in Committed leaves Not committed's files untouched.
        panel.folded.insert(fold_key(Group::Branch, "src"));
        panel.filter();
        assert_eq!(panel.change_rows.iter().filter(|(g, e, _)| *g == Group::Uncommitted && e.file.is_some()).count(), 2);
        assert_eq!(panel.change_rows.iter().filter(|(g, e, _)| *g == Group::Branch && e.file.is_none() && e.name == "src" && e.folded).count(), 1);
        // z unfolds all, then folds all.
        panel.toggle_fold_all();
        assert!(panel.folded.is_empty());
        panel.toggle_fold_all();
        assert!(panel.change_rows.iter().filter(|(_, e, _)| e.file.is_none()).all(|(_, e, _)| e.folded));
    }
}
