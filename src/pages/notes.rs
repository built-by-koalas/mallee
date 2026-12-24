//! The notes page (read-only): list, filter, read a note with its open comments, and compare its versions.
//! Reads run on a background thread and arrive in `tick`, so keys and drawing never wait on disk, git or `date`.
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mallee::notes::{self, Block, Comment, Kind, Note, Notes, PassageChange, Stamp, Talk};
use mallee::transcript::Inline;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};

use super::{Did, Page, keys};
use crate::view::{self, HOME_META, HOME_SELECTED, HOME_TEXT, accent, branch, cut, dim, hit, home_key, put};
use crate::{App, Hit};

const RECHECK: Duration = Duration::from_secs(3);
const VERSIONS_SHOWN: usize = 5;
const AMBER: Color = Color::Yellow;
// Matches src/review.rs ADDED/REMOVED until thread-look opens them.
const ADDED_BG: Color = Color::Rgb(29, 43, 33);
const REMOVED_BG: Color = Color::Rgb(46, 31, 31);
const CARD_BG: Color = Color::Rgb(24, 26, 29);
const CODE_BG: Color = Color::Rgb(20, 22, 26);

const HIT_FILTER: u32 = 1;
const HIT_SORT: u32 = 2;
const HIT_VERSIONS: u32 = 3;
const HIT_EARLIER: u32 = 4;
const HIT_ROW: u32 = 1 << 29;
const HIT_VER: u32 = 1 << 30;

/// The list, or one note by its slug and maybe its version.
pub fn open(app: &mut App, note: Option<(&str, Option<u64>)>) -> Option<Box<dyn Page>> {
    let checkout = app.checkout().to_path_buf();
    let place = checkout.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "notes".into());
    let (view, picked_slug, asked_version) = match note {
        None => (View::List, None, None),
        Some((slug, version)) => (View::Note(slug.to_owned()), Some(slug.to_owned()), version),
    };
    let mut page = NotesPage {
        checkout, place, dir: None, view, asked_version, shelf: None, has_db: false,
        query: String::new(), filtering: false, by_title: false, picked: 0, picked_slug,
        list_scroll: 0, list_rows: 10, scroll: 0, body_rows: 10, body_total: 0, comment_ys: Vec::new(),
        all_versions: false, pending_version: None, seen_slug: None, cached: None,
        stamp: Stamp::default(), turn: 0, rx: None, last_check: Instant::now(), offset: 0, now_secs: now_secs(),
    };
    page.spawn_load(false);
    Some(Box::new(page))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum View { List, Note(String), Versions(String, Option<i64>) }

impl View {
    fn slug(&self) -> Option<&str> {
        match self { Self::List => None, Self::Note(s) | Self::Versions(s, _) => Some(s) }
    }
}

struct Shelf {
    notes: Vec<Note>,
    comments: Vec<Comment>,
    history: Vec<(i64, String, i64)>,
    old: Option<(i64, Vec<PassageChange>)>,
    /// Notice for an explicitly requested version: `Err(v)` if missing, `Ok(v)` if opened.
    asked_result: Option<Result<i64, u64>>,
}

enum Loaded {
    Unchanged { turn: u64, now_secs: i64, offset: i64 },
    Fresh {
        turn: u64, dir: Option<PathBuf>, place: Option<String>, stamp: Stamp,
        has_db: bool, now_secs: i64, offset: i64, result: Result<Shelf, String>,
    },
}

struct CachedNote {
    key: (String, i64, usize, usize, i64),
    lines: Vec<Line<'static>>,
    comment_ys: Vec<usize>,
}

struct NotesPage {
    checkout: PathBuf,
    place: String,
    dir: Option<PathBuf>,
    view: View,
    asked_version: Option<u64>,
    shelf: Option<Result<Shelf, String>>,
    has_db: bool,
    query: String,
    filtering: bool,
    by_title: bool,
    picked: usize,
    picked_slug: Option<String>,
    list_scroll: usize,
    list_rows: usize,
    scroll: usize,
    body_rows: usize,
    body_total: usize,
    comment_ys: Vec<usize>,
    all_versions: bool,
    pending_version: Option<i64>,
    /// The note slug known to exist on the last load, so disappearance is announced once.
    seen_slug: Option<String>,
    cached: Option<CachedNote>,
    stamp: Stamp,
    turn: u64,
    rx: Option<mpsc::Receiver<Loaded>>,
    last_check: Instant,
    offset: i64,
    now_secs: i64,
}

impl NotesPage {
    fn spawn_load(&mut self, check_only: bool) {
        self.turn += 1;
        let (turn, checkout, known_dir) = (self.turn, self.checkout.clone(), self.dir.clone());
        let (view, asked_version, prev_stamp) = (self.view.clone(), self.asked_version, self.stamp.clone());
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.last_check = Instant::now();
        thread::spawn(move || {
            let (now, offset) = (now_secs(), local_offset_secs());
            let Some(dir) = known_dir.or_else(|| notes::repo_dir_in(&checkout)) else {
                let _ = tx.send(Loaded::Fresh {
                    turn, dir: None, place: None, stamp: Stamp::default(), has_db: false,
                    now_secs: now, offset, result: Err("Not a git repository, so it keeps no notes.".into()),
                });
                return;
            };
            // Take the stamp while Notes is closed so SQLite's -wal/-shm touches never trigger rereads.
            let stamp = notes::stamp(&dir, view.slug());
            if check_only && stamp == prev_stamp {
                let _ = tx.send(Loaded::Unchanged { turn, now_secs: now, offset });
                return;
            }
            let has_db = dir.join("notes.db").exists();
            let place = repo_name(&dir);
            let result = read_shelf(&dir, &view, asked_version, has_db);
            let _ = tx.send(Loaded::Fresh { turn, dir: Some(dir), place, stamp, has_db, now_secs: now, offset, result });
        });
    }

    fn note(&self) -> Option<&Note> {
        let slug = self.view.slug()?;
        self.shelf.as_ref()?.as_ref().ok()?.notes.iter().find(|n| n.slug == slug)
    }

    fn listed(&self) -> Vec<&Note> {
        self.shelf.as_ref().and_then(|r| r.as_ref().ok()).map(|s| filter_notes(s, &self.query, self.by_title)).unwrap_or_default()
    }

    /// Keeps the cursor anchored on the same note across filter, sort and refresh; preserves
    /// `picked_slug` when a filter fits nothing so backspacing lands back on it.
    fn sync_picked(&mut self) {
        let (len, found) = {
            let list = self.listed();
            let found = self.picked_slug.as_deref().and_then(|s| list.iter().position(|n| n.slug == s));
            (list.len(), found)
        };
        if len == 0 { (self.picked, self.list_scroll) = (0, 0); return; }
        self.picked = found.unwrap_or_else(|| self.picked.min(len - 1));
        if found.is_none() && self.query.is_empty() {
            self.picked_slug = self.listed().get(self.picked).map(|n| n.slug.clone());
        }
        self.keep_list_visible(len);
    }

    fn move_picked(&mut self, to: usize) {
        let (len, next) = {
            let list = self.listed();
            if list.is_empty() { (0, None) } else {
                let idx = to.min(list.len() - 1);
                (list.len(), Some((idx, list[idx].slug.clone())))
            }
        };
        if let Some((idx, slug)) = next {
            (self.picked, self.picked_slug) = (idx, Some(slug));
            self.keep_list_visible(len);
        } else { self.picked = 0; }
    }

    fn keep_list_visible(&mut self, len: usize) {
        let rows = self.list_rows.max(1);
        if self.picked < self.list_scroll { self.list_scroll = self.picked; }
        else if self.picked >= self.list_scroll + rows { self.list_scroll = self.picked + 1 - rows; }
        self.list_scroll = self.list_scroll.min(len.saturating_sub(rows));
    }

    fn open_picked(&mut self) {
        if let Some(slug) = self.listed().get(self.picked).map(|n| n.slug.clone()) {
            self.open_note(slug);
        }
    }

    fn open_note(&mut self, slug: String) {
        self.filtering = false;
        self.asked_version = None;
        self.pending_version = None;
        self.seen_slug = Some(slug.clone());
        self.picked_slug = Some(slug.clone());
        self.scroll = 0;
        self.all_versions = false;
        self.cached = None;
        self.view = View::Note(slug);
        self.spawn_load(false);
    }

    fn open_list(&mut self) {
        self.asked_version = None;
        self.pending_version = None;
        self.seen_slug = None;
        self.scroll = 0;
        self.all_versions = false;
        self.cached = None;
        self.view = View::List;
        self.sync_picked();
        self.spawn_load(false);
    }

    fn open_versions(&mut self, slug: String, version: Option<i64>) {
        if !self.has_db { return; }
        self.asked_version = None;
        self.pending_version = version;
        self.scroll = 0;
        self.view = View::Versions(slug, version);
        self.spawn_load(false);
    }

    fn step_version(&mut self, by: isize) {
        let (slug, next, expand) = {
            let (Some(note), Some(Ok(shelf))) = (self.note(), &self.shelf) else { return };
            let old: Vec<i64> = shelf.history.iter().map(|h| h.0).filter(|&v| v != note.version).collect();
            let base = self.pending_version.or_else(|| shelf.old.as_ref().map(|(v, _)| *v));
            let at = base.and_then(|v| old.iter().position(|&o| o == v)).unwrap_or(0);
            let Some(i) = at.checked_add_signed(by).filter(|&i| i < old.len()) else { return };
            (note.slug.clone(), old[i], i + 1 >= VERSIONS_SHOWN)
        };
        if expand { self.all_versions = true; }
        self.open_versions(slug, Some(next));
    }

    fn next_comment(&mut self) {
        if self.comment_ys.is_empty() { return; }
        let target = self.comment_ys.iter().copied().find(|&y| y > self.scroll).unwrap_or(self.comment_ys[0]);
        self.scroll = target.min(self.body_total.saturating_sub(self.body_rows));
    }

    fn scroll_by(&mut self, by: isize) {
        let max = self.body_total.saturating_sub(self.body_rows) as isize;
        self.scroll = (self.scroll as isize).saturating_add(by).clamp(0, max) as usize;
    }

    fn draw_list(&mut self, app: &App, frame: &mut Frame, area: Rect) {
        let (x, mut y, w) = (area.x, area.y, area.width as usize);
        if area.height == 0 || area.width == 0 { return; }

        let sort_name = if self.by_title { "Title" } else { "Last edited" };
        let count_text = { let n = self.listed().len(); format!("{n} note{}", if n == 1 { "" } else { "s" }) };
        let filter_max = w.saturating_sub(10).max(8);
        let filter_line = if self.filtering || !self.query.is_empty() {
            let cursor = if self.filtering { "▍" } else { "" };
            let st = if self.filtering { Style::new().fg(accent()) } else { HOME_TEXT };
            let shown_q = tail_cut(&self.query, filter_max.saturating_sub(2 + usize::from(self.filtering)));
            vec![Span::styled("/ ", st), Span::styled(format!("{shown_q}{cursor}"), st)]
        } else { vec![Span::styled("⌕ filter", dim())] };
        let filter_w = Line::from(filter_line.clone()).width();
        let filter_x = x + area.width.saturating_sub(filter_w as u16);
        let left_room = w.saturating_sub(filter_w + 2);

        let mut head = vec![Span::styled("Notes", HOME_TEXT.bold())];
        let mut used = 5;
        let place_word = format!("{} · this computer", self.place);
        if used + 2 + Span::raw(&place_word).width() <= left_room {
            head.push(Span::styled(format!("  {place_word}"), dim()));
            used += 2 + Span::raw(&place_word).width();
        } else if left_room > used + 4 {
            let short = cut(&self.place, left_room - used - 2);
            head.push(Span::styled(format!("  {short}"), dim()));
            used += 2 + Span::raw(&short).width();
        }
        let sort_x = (x + used as u16 + 3).min(filter_x);
        let sort_label = format!("{sort_name} · {count_text}");
        let sort_w = if self.shelf.as_ref().is_some_and(Result::is_ok) && used + 3 + Span::raw(&sort_label).width() <= left_room {
            head.extend([Span::raw("   "), Span::styled(sort_name, HOME_TEXT.bold()), Span::styled(format!(" · {count_text}"), dim())]);
            Span::raw(&sort_label).width() as u16
        } else { 0 };
        put(frame, x, y, left_room as u16, Line::from(head));
        if sort_w > 0 { hit(app, sort_x, y, sort_w, 1, Hit::Page(HIT_SORT)); }
        put(frame, filter_x, y, filter_w as u16, Line::from(filter_line));
        hit(app, filter_x, y, filter_w as u16, 1, Hit::Page(HIT_FILTER));

        y += 2;
        if y >= area.y + area.height { return; }
        let rows_avail = (area.y + area.height - y) as usize;
        self.list_rows = rows_avail;

        let shelf = match &self.shelf {
            None => return put(frame, x, y, area.width, Line::styled("Reading notes…", dim())),
            Some(Err(err)) => return put(frame, x, y, area.width, Line::styled(cut(err, w), Style::new().fg(AMBER))),
            Some(Ok(shelf)) => shelf,
        };
        let listed = filter_notes(shelf, &self.query, self.by_title);
        if listed.is_empty() {
            return put(frame, x, y, area.width, Line::styled(if self.query.trim().is_empty() { "No notes yet." } else { "No matches." }, dim()));
        }

        let counts: Vec<usize> = listed.iter().map(|n| shelf.comments.iter().filter(|c| c.slug == n.slug).count()).collect();
        let times: Vec<String> = listed.iter().map(|n| when(n.at, self.now_secs, self.offset, false)).collect();
        let time_w = times.iter().map(|t| Span::raw(t.as_str()).width()).max().unwrap_or(0).min(12);
        let agent_w = if listed.iter().any(|n| !n.by.is_empty()) {
            listed.iter().map(|n| 3 + Span::raw(who(&n.by)).width()).max().unwrap_or(0).min(14)
        } else { 0 };
        let comment_w = if !counts.iter().any(|&c| c > 0) { 0 } else if w >= 60 { 15 } else if w >= 46 { 7 } else { 0 };
        let right_cols = usize::from(comment_w > 0) * (comment_w + 2) + usize::from(agent_w > 0) * (agent_w + 2) + usize::from(time_w > 0) * (time_w + 2);
        // Reserve 2 leading columns on every row: ▌ for the chosen row, spaces on siblings.
        let title_w = w.saturating_sub(2 + right_cols).max(8);

        self.list_scroll = self.list_scroll.min(listed.len().saturating_sub(rows_avail));
        for (i, note) in listed.iter().enumerate().skip(self.list_scroll).take(rows_avail) {
            let row_y = y + (i - self.list_scroll) as u16;
            let on = i == self.picked;
            let mut spans = vec![if on { Span::styled("▌ ", Style::new().fg(accent())) } else { Span::raw("  ") }];
            let t = cut(note_title(note), title_w);
            let t_used = Span::raw(&t).width();
            spans.push(Span::styled(t, if on { HOME_TEXT.bold() } else { HOME_TEXT }));
            spans.push(Span::raw(" ".repeat(title_w.saturating_sub(t_used))));
            if comment_w > 0 {
                let c = counts[i];
                let cs = if c == 0 { String::new() } else if comment_w >= 14 { format!("{c} open comment{}", if c == 1 { "" } else { "s" }) } else { format!("{c} open") };
                let cs = cut(&cs, comment_w);
                spans.push(Span::raw(format!("  {}", " ".repeat(comment_w.saturating_sub(Span::raw(&cs).width())))));
                spans.push(Span::styled(cs, Style::new().fg(AMBER)));
            }
            if agent_w > 0 {
                spans.push(Span::raw("  "));
                let ms = if on { HOME_TEXT } else { HOME_META };
                let mut cr = credit_spans(&note.by, ms, true);
                if Line::from(cr.clone()).width() > agent_w {
                    cr = credit_spans_named(&note.by, &cut(who(&note.by), agent_w.saturating_sub(3)), ms, true);
                }
                let cu = Line::from(cr.clone()).width();
                spans.extend(cr);
                spans.push(Span::raw(" ".repeat(agent_w.saturating_sub(cu))));
            }
            if time_w > 0 {
                let ts = cut(&times[i], time_w);
                spans.push(Span::raw(format!("  {}", " ".repeat(time_w.saturating_sub(Span::raw(&ts).width())))));
                spans.push(Span::styled(ts, if on { HOME_META } else { dim() }));
            }
            let line = Line::from(spans);
            put(frame, x, row_y, area.width, if on { view::filled(line, w, HOME_SELECTED) } else { line });
            hit(app, x, row_y, area.width, 1, Hit::Page(HIT_ROW | i as u32));
        }
    }

    fn draw_note(&mut self, app: &App, frame: &mut Frame, area: Rect, slug: &str) {
        let (x, y, w) = (area.x, area.y, area.width as usize);
        let Some(note) = draw_state(frame, area, &self.shelf, slug, "Reading the note…") else { return };

        let ver_btn = (self.has_db && note.version > 0).then(|| {
            let s = vec![Span::styled("v", home_key().bold()), Span::styled(" versions", HOME_META)];
            let bw = Line::from(s.clone()).width() as u16;
            (s, bw)
        });
        let title_room = ver_btn.as_ref().map_or(w, |(_, bw)| w.saturating_sub(*bw as usize + 2));
        put(frame, x, y, title_room as u16, Line::styled(cut(note_title(note), title_room), HOME_TEXT.bold()));
        if let Some((spans, bw)) = ver_btn {
            let bx = x + area.width.saturating_sub(bw);
            put(frame, bx, y, bw, Line::from(spans));
            hit(app, bx, y, bw, 1, Hit::Page(HIT_VERSIONS));
        }
        if area.height > 1 {
            let mut meta = vec![Span::styled(note.slug.clone(), dim())];
            if !note.by.is_empty() { meta.push(Span::styled("  ·  ", dim())); meta.extend(credit_spans(&note.by, HOME_META, false)); }
            if note.version > 0 { meta.push(Span::styled(format!("  ·  v{}", note.version), HOME_META)); }
            put(frame, x, y + 1, area.width, Line::from(meta));
        }
        let body_y = y + 3;
        if body_y >= y + area.height { return; }
        // Bottom bar has a thin rule directly over it when there is room.
        let show_bar = area.height >= 9;
        let body_rows = (y + area.height).saturating_sub(body_y + if show_bar { 2 } else { 0 }) as usize;

        let shelf = self.shelf.as_ref().unwrap().as_ref().unwrap();
        let own_comments: Vec<Comment> = shelf.comments.iter().filter(|c| c.slug == note.slug).cloned().collect();
        let comment_sig: usize = own_comments.iter().map(|c| c.id as usize ^ c.text.len()).fold(own_comments.len(), |a, b| a.wrapping_mul(31).wrapping_add(b));
        let key = (note.slug.clone(), note.version, w, comment_sig, self.now_secs / 60);
        if self.cached.as_ref().is_none_or(|c| c.key != key) {
            let blks = notes::blocks(notes::body_without_title(&note.body, &note.title));
            let talks = notes::talks(&blks, own_comments);
            let (lines, comment_ys) = render_note_lines(&blks, &talks, w, self.now_secs, self.offset);
            self.cached = Some(CachedNote { key, lines, comment_ys });
        }
        let cached = self.cached.as_ref().unwrap();
        self.body_rows = body_rows;
        self.body_total = cached.lines.len();
        self.comment_ys = cached.comment_ys.clone();
        self.scroll = self.scroll.min(self.body_total.saturating_sub(body_rows));
        for (i, line) in cached.lines.iter().skip(self.scroll).take(body_rows).enumerate() {
            put(frame, x, body_y + i as u16, area.width, line.clone());
        }
        if show_bar {
            let bar_y = y + area.height - 1;
            put(frame, x, bar_y - 1, area.width, Line::styled("─".repeat(w), branch()));
            let open_count = shelf.comments.iter().filter(|c| c.slug == note.slug).count();
            let mut left = Vec::new();
            if open_count > 0 {
                left.extend([
                    Span::styled(format!("{open_count} open comment{}", if open_count == 1 { "" } else { "s" }), HOME_META),
                    Span::raw("   "), Span::styled("n", home_key().bold()), Span::styled(" next", HOME_META),
                ]);
            }
            let right = "Saved on this computer";
            let rw = Span::raw(right).width();
            put(frame, x, bar_y, area.width.saturating_sub(rw as u16 + 2), Line::from(left.clone()));
            if Line::from(left).width() + 2 + rw <= w {
                put(frame, x + area.width - rw as u16, bar_y, rw as u16, Line::styled(right, dim()));
            }
        }
    }

    fn draw_versions(&mut self, app: &App, frame: &mut Frame, area: Rect, slug: &str) {
        let (x, y, w) = (area.x, area.y, area.width as usize);
        let Some(note) = draw_state(frame, area, &self.shelf, slug, "Reading versions…") else { return };
        let shelf = self.shelf.as_ref().unwrap().as_ref().unwrap();
        let old_ver = shelf.old.as_ref().map(|(v, _)| *v);
        let changed = shelf.old.as_ref().map(|(_, c)| c.as_slice()).unwrap_or(&[]);

        let count_label = if old_ver.is_none() { String::new() } else {
            match changed.len() { 0 => "No changes".into(), 1 => "1 passage changed".into(), n => format!("{n} passages changed") }
        };
        let cw = Span::raw(&count_label).width();
        let left_room = w.saturating_sub(if cw > 0 { cw + 2 } else { 0 });
        let mut head = vec![Span::styled(cut(note_title(note), left_room.saturating_sub(14)), HOME_TEXT.bold()), Span::styled("  ›  Versions", HOME_META)];
        if Line::from(head.clone()).width() > left_room {
            head = vec![Span::styled(cut(&format!("{} › Versions", note_title(note)), left_room), HOME_TEXT.bold())];
        }
        put(frame, x, y, left_room as u16, Line::from(head));
        if cw > 0 && w > cw + 2 { put(frame, x + area.width - cw as u16, y, cw as u16, Line::styled(count_label, HOME_META)); }

        let mut body_y = y + 2;
        if area.height > 1 {
            if let Some(old_v) = old_ver {
                let mut cmp = Vec::new();
                if !note.by.is_empty() { cmp.extend(credit_spans(&note.by, HOME_META, false)); cmp.push(Span::raw("  ")); }
                cmp.push(Span::styled(format!("v{} current", note.version), HOME_TEXT.bold()));
                cmp.push(Span::styled("   ←   ", dim()));
                if let Some((_, ob, oat)) = shelf.history.iter().find(|(v, _, _)| *v == old_v) {
                    if !ob.is_empty() { cmp.extend(credit_spans(ob, HOME_META, false)); cmp.push(Span::raw("  ")); }
                    cmp.push(Span::styled(format!("v{old_v}"), Style::new().fg(accent()).bold()));
                    let ts = when(*oat, self.now_secs, self.offset, true);
                    if !ts.is_empty() { cmp.push(Span::styled(format!("  ·  {ts}"), dim())); }
                } else { cmp.push(Span::styled(format!("v{old_v}"), Style::new().fg(accent()).bold())); }
                put(frame, x, y + 1, area.width, Line::from(cmp));
                body_y = y + 3;
            } else {
                // Only say "only version" once history is actually loaded with exactly one version.
                let msg = match shelf.history.len() { 0 => "Reading versions…", 1 => "This is its only version.", _ => "Version not found." };
                put(frame, x, y + 1, area.width, Line::styled(msg, dim()));
            }
        }

        let limit = if self.all_versions { shelf.history.len() } else { VERSIONS_SHOWN };
        let others: Vec<(usize, &(i64, String, i64))> = shelf.history.iter().enumerate().take(limit).filter(|(_, (v, _, _))| *v != note.version && Some(*v) != old_ver).collect();
        let has_more = shelf.history.len() > limit;
        if area.height > 4 && (!others.is_empty() || has_more) {
            let (mut col, max_x) = (x, x + area.width);
            let ew = "Earlier".len() as u16;
            if col + ew <= max_x {
                put(frame, col, y + 2, ew, Line::styled("Earlier", dim()));
                if has_more { hit(app, col, y + 2, ew, 1, Hit::Page(HIT_EARLIER)); }
                col += ew + 3;
            }
            for (idx, (v, _, at)) in others {
                let ts = when(*at, self.now_secs, self.offset, false);
                let label = if ts.is_empty() { format!("v{v}") } else { format!("v{v} {ts}") };
                let lw = Span::raw(&label).width() as u16;
                if col + lw > max_x { break; }
                put(frame, col, y + 2, lw, Line::styled(label, dim()));
                hit(app, col, y + 2, lw, 1, Hit::Page(HIT_VER | idx as u32));
                col += lw + 3;
            }
            put(frame, x, y + 3, area.width, Line::styled("─".repeat(w), branch()));
            body_y = y + 5;
        }
        if body_y >= y + area.height { return; }
        let body_rows = (y + area.height - body_y) as usize;
        let lines = old_ver.map(|ov| render_diff_lines(changed, ov, note.version, w)).unwrap_or_default();
        self.body_rows = body_rows;
        self.body_total = lines.len();
        self.scroll = self.scroll.min(self.body_total.saturating_sub(body_rows));
        for (i, line) in lines.into_iter().skip(self.scroll).take(body_rows).enumerate() {
            put(frame, x, body_y + i as u16, area.width, line);
        }
    }
}

impl Page for NotesPage {
    fn draw(&mut self, app: &App, frame: &mut Frame, area: Rect) {
        match self.view.clone() {
            View::List => self.draw_list(app, frame, area),
            View::Note(slug) => self.draw_note(app, frame, area, &slug),
            View::Versions(slug, _) => self.draw_versions(app, frame, area, &slug),
        }
    }

    fn hints(&self, app: &App) -> (Line<'static>, Line<'static>) {
        match &self.view {
            View::List if self.filtering => (keys(app, &[("enter", "open note"), ("esc", "done")]), Line::styled(format!("{} · this computer", self.place), dim())),
            View::List => (
                keys(app, &[("↑↓", "select"), ("enter", "open note"), ("/", "filter"), ("s", if self.by_title { "by title" } else { "by date" }), ("esc", "back")]),
                Line::styled(format!("{} · this computer", self.place), dim()),
            ),
            View::Note(slug) => {
                let ver = self.note().map(|n| n.version).unwrap_or(0);
                let left = if self.has_db && ver > 0 { keys(app, &[("↑↓", "read"), ("tab", "note list"), ("v", "versions"), ("esc", "back")]) } else { keys(app, &[("↑↓", "read"), ("tab", "note list"), ("esc", "back")]) };
                (left, Line::styled(if ver > 0 { format!("{slug} · v{ver}") } else { slug.clone() }, dim()))
            }
            View::Versions(slug, _) => (keys(app, &[("↑↓", "version"), ("esc", "note")]), Line::styled(format!("{slug} · this computer"), dim())),
        }
    }

    fn title(&self) -> Option<String> {
        match &self.view { View::List => Some("Notes".into()), View::Note(s) | View::Versions(s, _) => Some(s.clone()) }
    }

    fn key(&mut self, _app: &mut App, key: KeyEvent) -> Did {
        if key.modifiers.contains(KeyModifiers::CONTROL) || key.modifiers.contains(KeyModifiers::ALT) { return Did::Passed; }
        let page_step = self.body_rows.saturating_sub(2).max(1) as isize;
        match self.view.clone() {
            View::List if self.filtering => match key.code {
                KeyCode::Esc => self.filtering = false,
                KeyCode::Enter => self.open_picked(),
                KeyCode::Backspace => { self.query.pop(); self.sync_picked(); }
                KeyCode::Up => self.move_picked(self.picked.saturating_sub(1)),
                KeyCode::Down => self.move_picked(self.picked + 1),
                KeyCode::Char(c) => { self.query.push(c); self.sync_picked(); }
                _ => return Did::Passed,
            },
            View::List => match key.code {
                KeyCode::Up => self.move_picked(self.picked.saturating_sub(1)),
                KeyCode::Down => self.move_picked(self.picked + 1),
                KeyCode::Home => self.move_picked(0),
                KeyCode::End => self.move_picked(usize::MAX),
                KeyCode::PageUp => self.move_picked(self.picked.saturating_sub(self.list_rows.max(1))),
                KeyCode::PageDown => self.move_picked(self.picked.saturating_add(self.list_rows.max(1))),
                KeyCode::Enter => self.open_picked(),
                KeyCode::Char('/') => self.filtering = true,
                KeyCode::Char('s') => { self.by_title = !self.by_title; self.sync_picked(); }
                KeyCode::Esc => return Did::Closed,
                _ => return Did::Passed,
            },
            View::Note(slug) => match key.code {
                KeyCode::Tab => self.open_list(),
                KeyCode::Char('v') if self.has_db && self.note().is_some_and(|n| n.version > 0) => self.open_versions(slug, None),
                KeyCode::Char('n') if !self.comment_ys.is_empty() => self.next_comment(),
                KeyCode::Up => self.scroll_by(-1),
                KeyCode::Down => self.scroll_by(1),
                KeyCode::PageUp => self.scroll_by(-page_step),
                KeyCode::PageDown => self.scroll_by(page_step),
                KeyCode::Home => self.scroll = 0,
                KeyCode::End => self.scroll = self.body_total.saturating_sub(self.body_rows),
                KeyCode::Esc => return Did::Closed,
                _ => return Did::Passed,
            },
            View::Versions(slug, _) => match key.code {
                KeyCode::Esc => self.open_note(slug),
                KeyCode::Tab => self.open_list(),
                KeyCode::Up | KeyCode::Left => self.step_version(-1),
                KeyCode::Down | KeyCode::Right => self.step_version(1),
                KeyCode::PageUp => self.scroll_by(-page_step),
                KeyCode::PageDown => self.scroll_by(page_step),
                KeyCode::Home => self.scroll = 0,
                KeyCode::End => self.scroll = self.body_total.saturating_sub(self.body_rows),
                _ => return Did::Passed,
            },
        }
        Did::Kept
    }

    fn click(&mut self, _app: &mut App, n: u32) -> Did {
        match n {
            HIT_FILTER if matches!(self.view, View::List) => self.filtering = true,
            HIT_SORT if matches!(self.view, View::List) => { self.by_title = !self.by_title; self.sync_picked(); }
            HIT_VERSIONS => if let View::Note(slug) = self.view.clone() { self.open_versions(slug, None); },
            HIT_EARLIER => self.all_versions = true,
            x if x & HIT_VER != 0 => {
                let idx = (x & !HIT_VER) as usize;
                let v = self.shelf.as_ref().and_then(|r| r.as_ref().ok()).and_then(|s| s.history.get(idx)).map(|(v, _, _)| *v);
                if let (View::Versions(slug, _), Some(v)) = (self.view.clone(), v) { self.open_versions(slug, Some(v)); }
            }
            x if x & HIT_ROW != 0 => if matches!(self.view, View::List) { self.move_picked((x & !HIT_ROW) as usize); self.open_picked(); },
            _ => {}
        }
        Did::Kept
    }

    fn scroll(&mut self, _app: &mut App, down: bool) {
        let step = if down { 3 } else { -3 };
        match self.view {
            View::List => {
                let max = self.listed().len().saturating_sub(self.list_rows) as isize;
                self.list_scroll = (self.list_scroll as isize).saturating_add(step).clamp(0, max) as usize;
            }
            View::Note(_) | View::Versions(_, _) => self.scroll_by(step),
        }
    }

    fn paste(&mut self, app: &mut App, text: &str) {
        if matches!(self.view, View::List) && self.filtering {
            self.query.push_str(text.lines().next().unwrap_or_default());
            self.sync_picked();
        } else {
            app.session.note = "Nothing here takes a paste".into();
        }
    }

    fn tick(&mut self, app: &mut App) -> (bool, Did) {
        let mut dirty = false;
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(Loaded::Unchanged { turn, now_secs, offset }) => {
                    self.rx = None;
                    if turn == self.turn {
                        dirty = self.now_secs / 60 != now_secs / 60;
                        (self.now_secs, self.offset) = (now_secs, offset);
                    }
                }
                Ok(Loaded::Fresh { turn, dir, place, stamp, has_db, now_secs, offset, result }) => {
                    self.rx = None;
                    if turn == self.turn {
                        self.dir = dir;
                        if let Some(name) = place { self.place = name; }
                        (self.stamp, self.has_db, self.now_secs, self.offset) = (stamp, has_db, now_secs, offset);
                        self.cached = None;
                        if let Ok(shelf) = &result {
                            match shelf.asked_result {
                                Some(Err(v)) => { self.asked_version = None; app.session.note = format!("No v{v}; showing the newest version"); }
                                Some(Ok(v)) => { self.asked_version = None; if let View::Note(s) = self.view.clone() { self.view = View::Versions(s, Some(v)); } }
                                None => self.asked_version = None,
                            }
                            if let Some(slug) = self.view.slug() {
                                if shelf.notes.iter().any(|n| n.slug == slug) { self.seen_slug = Some(slug.to_owned()); }
                                else if self.seen_slug.as_deref() == Some(slug) { app.session.note = "This note is no longer here".into(); }
                            }
                            if self.pending_version.is_some() && shelf.old.as_ref().map(|(v, _)| *v) == self.pending_version {
                                self.pending_version = None;
                            }
                        }
                        self.shelf = Some(result);
                        self.sync_picked();
                        dirty = true;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.rx = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.rx.is_none() && self.last_check.elapsed() >= RECHECK { self.spawn_load(true); }
        (dirty, Did::Kept)
    }
}

fn draw_state<'a>(frame: &mut Frame, area: Rect, shelf: &'a Option<Result<Shelf, String>>, slug: &str, loading: &str) -> Option<&'a Note> {
    if area.height == 0 || area.width == 0 { return None; }
    let (x, y, w) = (area.x, area.y, area.width as usize);
    let note = match shelf {
        None => {
            put(frame, x, y, area.width, Line::styled(cut(slug, w), HOME_TEXT.bold()));
            if area.height > 2 { put(frame, x, y + 2, area.width, Line::styled(loading, dim())); }
            return None;
        }
        Some(Err(err)) => { put(frame, x, y, area.width, Line::styled(cut(err, w), Style::new().fg(AMBER))); return None; }
        Some(Ok(shelf)) => shelf.notes.iter().find(|n| n.slug == slug),
    };
    if note.is_none() {
        put(frame, x, y, area.width, Line::styled(cut(slug, w), HOME_TEXT.bold()));
        if area.height > 2 { put(frame, x, y + 2, area.width, Line::styled("This note is no longer here.", Style::new().fg(AMBER))); }
    }
    note
}

fn read_shelf(dir: &Path, view: &View, asked_version: Option<u64>, has_db: bool) -> Result<Shelf, String> {
    if !has_db {
        return Ok(Shelf {
            notes: notes::read_files(dir)?, comments: Vec::new(), history: Vec::new(),
            old: None, asked_result: asked_version.map(Err),
        });
    }
    let store = Notes::open(dir)?;
    let mut shelf = Shelf { notes: store.list()?, comments: store.comments(None)?, history: Vec::new(), old: None, asked_result: None };
    let Some(slug) = view.slug() else { return Ok(shelf) };
    let Some(note) = shelf.notes.iter().find(|n| n.slug == slug) else { return Ok(shelf) };
    if let Some(asked) = asked_version {
        match i64::try_from(asked) {
            Ok(v) if v == note.version => {}
            Ok(v) if v > 0 => match store.version(slug, v)? {
                Some((t, s, b, _, _)) => {
                    shelf.history = store.history(slug)?.into_iter().map(|(ver, by, at, _)| (ver, by, at)).collect();
                    shelf.old = Some((v, notes::changes(&t, &s, &b, note)));
                    shelf.asked_result = Some(Ok(v));
                }
                None => shelf.asked_result = Some(Err(asked)),
            },
            _ => shelf.asked_result = Some(Err(asked)),
        }
        return Ok(shelf);
    }
    if let View::Versions(_, picked) = view {
        shelf.history = store.history(slug)?.into_iter().map(|(ver, by, at, _)| (ver, by, at)).collect();
        let target = (*picked).filter(|&v| v != note.version).or_else(|| shelf.history.iter().map(|h| h.0).find(|&v| v != note.version));
        if let Some(v) = target && let Some((t, s, b, _, _)) = store.version(slug, v)? {
            shelf.old = Some((v, notes::changes(&t, &s, &b, note)));
        }
    }
    Ok(shelf)
}

fn repo_name(notes_dir: &Path) -> Option<String> {
    let common = notes_dir.parent()?;
    let leaf = common.file_name()?.to_string_lossy();
    let name = if leaf == ".git" { common.parent()?.file_name()?.to_string_lossy().into_owned() }
        else if let Some(bare) = leaf.strip_suffix(".git") { bare.to_owned() } else { leaf.into_owned() };
    (!name.is_empty()).then_some(name)
}

fn filter_notes<'a>(shelf: &'a Shelf, query: &str, by_title: bool) -> Vec<&'a Note> {
    let mut out: Vec<&'a Note> = shelf.notes.iter().filter(|n| mallee::fits(query, &format!("{} {} {} {}", n.title, n.summary, n.slug, n.body))).collect();
    if by_title { out.sort_by_key(|n| note_title(n).to_lowercase()); }
    out
}

fn tail_cut(text: &str, max_w: usize) -> String {
    if max_w == 0 { return String::new(); }
    if Span::raw(text).width() <= max_w { return text.to_owned(); }
    let (mut out, mut used) = (String::new(), 1usize);
    for ch in text.chars().rev() {
        let mut buf = [0u8; 4];
        let cw = Span::raw(&*ch.encode_utf8(&mut buf)).width();
        if used + cw > max_w { break; }
        out.insert(0, ch);
        used += cw;
    }
    format!("…{out}")
}

fn note_title(note: &Note) -> &str { if note.title.is_empty() { &note.slug } else { &note.title } }
fn who(by: &str) -> &str { if by == "you" { "You" } else { by } }

fn credit_spans(by: &str, st: Style, align: bool) -> Vec<Span<'static>> { credit_spans_named(by, who(by), st, align) }

fn credit_spans_named(by: &str, shown: &str, st: Style, align: bool) -> Vec<Span<'static>> {
    if by.is_empty() { return Vec::new(); }
    let mut spans = Vec::new();
    if let Some(a) = by.split('@').next().filter(|a| crate::mux::AGENTS.contains(a)) {
        let mark = view::agent_mark(a);
        let pad = if align { 2usize.saturating_sub(mark.width()) } else { 0 };
        spans.push(mark);
        if pad > 0 { spans.push(Span::raw(" ".repeat(pad))); }
        spans.push(Span::raw(view::CLEAR));
    } else if align { spans.push(Span::raw("   ")); }
    spans.push(Span::styled(shown.to_owned(), st));
    spans
}

fn inline_spans(text: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    mallee::transcript::inline(text, |part, kind, bold| {
        let st = if bold { base.bold() } else { base };
        match kind {
            Inline::Text => spans.push(Span::styled(part.to_owned(), st)),
            Inline::Italic => spans.push(Span::styled(part.to_owned(), st.italic())),
            Inline::Link => spans.push(Span::styled(part.to_owned(), st.underlined())),
            Inline::Code => spans.push(Span::styled(part.to_owned(), st.fg(Color::Magenta))),
        }
    });
    spans
}

fn plain_cell(text: &str) -> String {
    let mut out = String::new();
    mallee::transcript::inline(text, |part, _, _| out.push_str(part));
    out
}

/// Pushes `[n]` comment markers right-aligned on the last row of a block.
fn attach_badge(rows: &mut Vec<Line<'static>>, badge: &str, width: usize) {
    if badge.is_empty() { return; }
    let bw = Span::raw(badge).width();
    if let Some(last) = rows.last_mut() && last.width() + 2 + bw <= width {
        let gap = width.saturating_sub(last.width() + bw);
        last.spans.push(Span::raw(" ".repeat(gap)));
        last.spans.push(Span::styled(badge.to_owned(), Style::new().fg(AMBER)));
    } else {
        let gap = width.saturating_sub(bw);
        rows.push(Line::from(vec![Span::raw(" ".repeat(gap)), Span::styled(badge.to_owned(), Style::new().fg(AMBER))]));
    }
}

fn render_table(raw: &str, width: usize) -> Vec<Line<'static>> {
    let rows: Vec<Vec<String>> = notes::cells(raw).into_iter().map(|r| r.into_iter().map(plain_cell).collect()).collect();
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 { return Vec::new(); }
    let room = width.saturating_sub(3 * cols.saturating_sub(1)).max(cols);
    let mut widths: Vec<usize> = (0..cols).map(|i| rows.iter().map(|r| r.get(i).map_or(0, |c| Span::raw(c.as_str()).width())).max().unwrap_or(1).clamp(1, room)).collect();
    while widths.iter().sum::<usize>() > room {
        let Some((at, _)) = widths.iter().enumerate().filter(|(_, w)| **w > 2).max_by_key(|(_, w)| **w) else { break };
        widths[at] -= 1;
    }
    let mut out = Vec::new();
    for (ri, row) in rows.iter().enumerate() {
        let wrapped: Vec<Vec<String>> = (0..cols).map(|i| {
            let cell = row.get(i).map(String::as_str).unwrap_or("");
            view::rows_of(vec![Span::raw(cell.to_owned())], widths[i]).into_iter().map(|s| s.into_iter().map(|p| p.content.into_owned()).collect::<String>()).collect()
        }).collect();
        let tall = wrapped.iter().map(Vec::len).max().unwrap_or(1);
        let st = if ri == 0 { HOME_TEXT.bold() } else { HOME_TEXT };
        for li in 0..tall {
            let mut spans = Vec::new();
            for (ci, col) in wrapped.iter().enumerate() {
                if ci > 0 { spans.push(Span::styled(" │ ", branch())); }
                let s = col.get(li).map(String::as_str).unwrap_or("");
                let pad = widths[ci].saturating_sub(Span::raw(s).width());
                spans.push(Span::styled(format!("{s}{}", " ".repeat(pad)), st));
            }
            out.push(Line::from(spans));
        }
        if ri == 0 && rows.len() > 1 {
            out.push(Line::styled(widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().join("─┼─"), branch()));
        }
    }
    out
}

fn render_note_lines(blocks: &[Block], talks: &[Talk], width: usize, now: i64, offset: i64) -> (Vec<Line<'static>>, Vec<usize>) {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut comment_ys: Vec<usize> = Vec::new();
    let mut num = 1usize;
    let mut placed: Vec<(usize, &Talk)> = Vec::new();
    let mut loose: Vec<(usize, &Talk)> = Vec::new();
    for t in talks {
        if t.at.is_some() { placed.push((num, t)); } else { loose.push((num, t)); }
        num += 1;
    }

    let mut prev: Option<&Kind> = None;
    for (bi, block) in blocks.iter().enumerate() {
        let on_block: Vec<(usize, &Talk)> = placed.iter().copied().filter(|(_, t)| t.at.as_ref().is_some_and(|(at, _)| *at == bi)).collect();
        let badge = on_block.iter().map(|(n, _)| format!("[{n}]")).collect::<Vec<_>>().join(" ");
        // Keep text directly beneath its heading and quotes directly beneath their paragraph.
        let need_gap = !lines.is_empty() && !matches!(
            (prev, &block.kind),
            (Some(Kind::Heading), _) | (Some(Kind::Text), Kind::Quote) | (Some(Kind::Item(..)), Kind::Item(..))
        );
        if need_gap { lines.push(Line::default()); }
        let mut blines = Vec::new();
        match &block.kind {
            Kind::Heading => view::hang(Span::raw(""), inline_spans(&block.text, HOME_TEXT.bold()), width, &mut blines),
            Kind::Text => view::hang(Span::raw(""), inline_spans(&block.text, HOME_TEXT), width, &mut blines),
            Kind::Quote => {
                let mark = Span::styled(" │ ", Style::new().fg(accent()));
                for qline in block.text.lines() {
                    view::hang(mark.clone(), inline_spans(qline, HOME_TEXT), width, &mut blines);
                }
            }
            Kind::Item(mark, indent) => {
                let lead = Span::styled(format!("{}{} ", " ".repeat((*indent).min(12)), mark), dim());
                view::hang(lead, inline_spans(&block.text, HOME_TEXT), width, &mut blines);
            }
            Kind::Code(lang) => {
                let cw = width.saturating_sub(1).max(1); // the space before each row
                for cline in block.text.lines() {
                    for row in view::rows_of(view::highlight(&cline.replace('\t', "    "), lang), cw) {
                        let mut spans = vec![Span::raw(" ")];
                        spans.extend(row);
                        blines.push(view::filled(Line::from(spans), width, CODE_BG));
                    }
                }
            }
            Kind::Table => blines.extend(render_table(&block.text, width)),
            Kind::Rule => blines.push(Line::styled("─".repeat(width), branch())),
        }
        attach_badge(&mut blines, &badge, width);
        lines.extend(blines);
        for (n, talk) in on_block {
            comment_ys.push(lines.len());
            render_comment_card(n, talk, width, now, offset, false, &mut lines);
        }
        prev = Some(&block.kind);
    }
    for (n, talk) in loose {
        if !lines.is_empty() { lines.push(Line::default()); }
        comment_ys.push(lines.len());
        render_comment_card(n, talk, width, now, offset, true, &mut lines);
    }
    (lines, comment_ys)
}

fn render_comment_card(num: usize, talk: &Talk, width: usize, now: i64, offset: i64, orphaned: bool, out: &mut Vec<Line<'static>>) {
    let bar = || Span::styled("▌ ", Style::new().fg(AMBER));
    let inner = width.saturating_sub(2).max(1);
    if orphaned && let Some(first) = talk.comments.first() && !first.quote.is_empty() {
        for row in view::wrap(&format!("On words no longer here: “{}”", first.quote), inner) {
            out.push(view::filled(Line::from(vec![bar(), Span::styled(row, dim())]), width, CARD_BG));
        }
    }
    for (ci, c) in talk.comments.iter().enumerate() {
        if ci > 0 { out.push(view::filled(Line::from(vec![bar()]), width, CARD_BG)); }
        let mut head = vec![bar()];
        if ci == 0 { head.push(Span::styled(format!("{num}  "), Style::new().fg(AMBER).bold())); }
        head.extend(credit_spans(&c.by, HOME_TEXT.bold(), false));
        let ts = when(c.at, now, offset, false);
        if !ts.is_empty() { head.push(Span::styled(format!("  {ts}"), dim())); }
        out.push(view::filled(Line::from(head), width, CARD_BG));
        // Preserve explicit line breaks inside comments.
        for para in c.text.lines() {
            let rows = if para.is_empty() { vec![String::new()] } else { view::wrap(para, inner) };
            for row in rows {
                out.push(view::filled(Line::from(vec![bar(), Span::styled(row, HOME_TEXT)]), width, CARD_BG));
            }
        }
    }
}

fn render_diff_lines(changes: &[PassageChange], old_v: i64, new_v: i64, width: usize) -> Vec<Line<'static>> {
    if changes.is_empty() { return vec![Line::styled(format!("No changes in its text between v{old_v} and v{new_v}."), dim())]; }
    let (old_tag, new_tag) = (format!("\u{2212} v{old_v}  "), format!("+ v{new_v}  "));
    let tag_w = old_tag.chars().count().max(new_tag.chars().count());
    let text_w = width.saturating_sub(tag_w).max(1);
    let mut lines = Vec::new();
    let mut last_heading: Option<&str> = None;
    for change in changes {
        if !lines.is_empty() { lines.push(Line::default()); }
        if !change.heading.is_empty() && last_heading != Some(change.heading.as_str()) {
            lines.push(Line::styled(cut(&change.heading, width), HOME_TEXT.bold()));
            last_heading = Some(change.heading.as_str());
        }
        for (text, tag, fg, bg) in [(&change.old, &old_tag, Color::Red, REMOVED_BG), (&change.new, &new_tag, Color::Green, ADDED_BG)] {
            let Some(text) = text else { continue };
            let mut first = true;
            for raw in text.lines() {
                // Keep leading indentation intact instead of collapsing it with prose wrap.
                let rows = view::rows_of(vec![Span::raw(raw.to_owned())], text_w);
                for row in rows {
                    let lead = if first { first = false; Span::styled(format!("{tag}{}", " ".repeat(tag_w.saturating_sub(tag.chars().count()))), Style::new().fg(fg)) }
                        else { Span::raw(" ".repeat(tag_w)) };
                    let mut spans = vec![lead];
                    spans.extend(row.into_iter().map(|s| Span::styled(s.content, HOME_TEXT)));
                    lines.push(view::filled(Line::from(spans), width, bg));
                }
            }
        }
    }
    lines
}

fn now_secs() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }

fn local_offset_secs() -> i64 {
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        let out = std::process::Command::new("date").arg("+%z").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let sign = if out.starts_with('-') { -1 } else { 1 };
        let d: i64 = out.trim_start_matches(['+', '-']).parse().unwrap_or(0);
        sign * ((d / 100) * 3600 + (d % 100) * 60)
    })
}

fn ymd(secs: i64) -> (i64, usize, u32) {
    let s = crate::types::rfc3339(secs);
    (s[0..4].parse().unwrap_or(1970), s[5..7].parse().unwrap_or(1), s[8..10].parse().unwrap_or(1))
}

fn when(at: i64, now: i64, offset: i64, clock: bool) -> String {
    if at <= 0 { return String::new(); }
    let (local_at, local_now) = (at + offset, now + offset);
    let (day, today) = (local_at.div_euclid(86_400), local_now.div_euclid(86_400));
    if day >= today {
        if clock {
            let tod = local_at.rem_euclid(86_400);
            return format!("Today, {}:{:02}", tod / 3600, (tod % 3600) / 60);
        }
        return match (now - at).max(0) / 60 { 0 => "just now".into(), 1..60 => format!("{} min ago", (now - at).max(0) / 60), m => format!("{} hr ago", m / 60) };
    }
    let diff = today - day;
    if diff == 1 { return "Yesterday".into(); }
    if diff <= 6 { return ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][(day + 3).rem_euclid(7) as usize].into(); }
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let ((y, m, d), (ty, _, _)) = (ymd(local_at), ymd(local_now));
    let mon = MONTHS[m.saturating_sub(1).min(11)];
    if y == ty { format!("{d} {mon}") } else { format!("{d} {mon} {y}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_code_and_table_wrap_every_word_at_width_40() {
        let code = format!("let x = \"{}\";", "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi".repeat(3));
        let body = format!("```rs\n{code}\n```\n\n| **HeaderOne** | `HeaderTwo` |\n|---|---|\n| superlongwordone | anotherlongwordtwo |\n");
        let blks = notes::blocks(&body);
        let (lines, _) = render_note_lines(&blks, &[], 40, 0, 0);
        let joined: String = lines.iter().map(|l| l.to_string()).collect::<Vec<_>>().join(" ");
        for word in ["alpha", "xi", "HeaderOne", "HeaderTwo", "superlongwordone", "anotherlongwordtwo"] {
            assert!(joined.contains(word), "missing {word:?} in:\n{joined}");
        }
        assert!(!joined.contains("**") && !joined.contains('`'), "table marks leaked: {joined}");
    }

    #[test]
    fn code_with_a_comment_on_it_keeps_every_letter() {
        let code = "\tabcdefghijklmnopqrstuvwxyz".repeat(5);
        let blks = notes::blocks(&format!("```\n{code}\n```\n"));
        let talk = Talk { at: Some((0, 0..3)), comments: vec![] };
        let (lines, _) = render_note_lines(&blks, &[talk], 40, 0, 0);
        assert!(lines.iter().all(|l| l.width() <= 40), "{lines:?}");
        let letters: String = lines.iter().map(|l| l.to_string()).collect::<String>().chars().filter(char::is_ascii_lowercase).collect();
        assert!(letters.contains(&code.replace('\t', "")), "{letters}");
    }

    #[test]
    fn versions_with_empty_history_says_reading_not_only_version() {
        crate::plan_comments::alone("pages::notes::tests::versions_with_empty_history_says_reading_not_only_version", || {
            let (app, _tx) = crate::plan_comments::app();
            let note = Note { slug: "a".into(), title: "A".into(), version: 3, ..Default::default() };
            let mut page = NotesPage {
                checkout: PathBuf::new(), place: "shop".into(), dir: None, view: View::Versions("a".into(), None),
                asked_version: None, shelf: Some(Ok(Shelf { notes: vec![note], comments: vec![], history: vec![], old: None, asked_result: None })),
                has_db: true, query: String::new(), filtering: false, by_title: false, picked: 0, picked_slug: Some("a".into()),
                list_scroll: 0, list_rows: 10, scroll: 0, body_rows: 10, body_total: 0, comment_ys: vec![],
                all_versions: false, pending_version: None, seen_slug: Some("a".into()), cached: None,
                stamp: Stamp::default(), turn: 0, rx: None, last_check: Instant::now(), offset: 0, now_secs: 0,
            };
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 20)).unwrap();
            term.draw(|f| page.draw(&app, f, f.area())).unwrap();
            let text: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
            assert!(text.contains("Reading versions…") && !text.contains("only version"), "{text}");
        });
    }

    #[test]
    fn filter_keeps_selected_note_even_after_empty_match() {
        let note = |slug: &str, title: &str| Note { slug: slug.into(), title: title.into(), ..Default::default() };
        let shelf = Shelf { notes: vec![note("a", "Alpha"), note("b", "Beta"), note("c", "Gamma")], comments: vec![], history: vec![], old: None, asked_result: None };
        let mut page = NotesPage {
            checkout: PathBuf::new(), place: "shop".into(), dir: None, view: View::List,
            asked_version: None, shelf: Some(Ok(shelf)), has_db: true, query: String::new(), filtering: true,
            by_title: false, picked: 1, picked_slug: Some("b".into()), list_scroll: 0, list_rows: 10,
            scroll: 0, body_rows: 10, body_total: 0, comment_ys: vec![], all_versions: false, pending_version: None,
            seen_slug: None, cached: None, stamp: Stamp::default(), turn: 0, rx: None, last_check: Instant::now(), offset: 0, now_secs: 0,
        };
        page.query = "zzz".into();
        page.sync_picked();
        assert!(page.listed().is_empty());
        assert_eq!(page.picked_slug.as_deref(), Some("b"));
        page.query = "et".into();
        page.sync_picked();
        assert_eq!(page.listed()[page.picked].slug, "b");
    }

    #[test]
    fn version_diff_uses_true_minus_and_shows_only_changed_passages() {
        let changes = vec![PassageChange { heading: "Drafts".into(), old: Some("old text".into()), new: Some("new text".into()) }];
        let lines = render_diff_lines(&changes, 8, 9, 40);
        let text: String = lines.iter().map(|l| l.to_string()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("\u{2212} v8") && text.contains("+ v9"), "{text}");
        assert!(!text.contains("- v8"), "{text}");
    }
}
