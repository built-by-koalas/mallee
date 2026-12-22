//! The notes page (read-only): list, filter, read a note with its open comments, and compare its versions.
//! Reads run on a background thread and arrive in `tick`, so keys and drawing never wait on disk or git.
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mallee::notes::{self, Comment, Note, Notes, PassageChange};
use mallee::transcript::{self, Inline};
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
const ADDED_BG: Color = Color::Rgb(29, 43, 33);
const REMOVED_BG: Color = Color::Rgb(46, 31, 31);
const ADDED_FG: Color = Color::Rgb(152, 195, 121);
const REMOVED_FG: Color = Color::Rgb(224, 108, 117);
const CARD_BG: Color = Color::Rgb(24, 26, 29);
const CODE_BG: Color = Color::Rgb(20, 22, 26);

const HIT_FILTER: u32 = 1;
const HIT_SORT: u32 = 2;
const HIT_VERSIONS: u32 = 3;
const HIT_EARLIER: u32 = 4;
const HIT_ROW_BASE: u32 = 1000;
const HIT_VER_BASE: u32 = 2000;

/// The list, or one note by its slug and maybe its version.
pub fn open(app: &mut App, note: Option<(&str, Option<u64>)>) -> Option<Box<dyn Page>> {
    let checkout = app.checkout().to_path_buf();
    let place = checkout
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "notes".into());
    let (view, asked_version) = match note {
        None => (View::List, None),
        Some((slug, version)) => (View::Note(slug.to_owned()), version),
    };
    let mut page = NotesPage {
        checkout,
        place,
        dir: None,
        view,
        asked_version,
        shelf: None,
        has_db: false,
        query: String::new(),
        filtering: false,
        by_title: false,
        picked: 0,
        picked_slug: None,
        list_scroll: 0,
        list_rows: 10,
        scroll: 0,
        body_rows: 10,
        body_total: 0,
        comment_ys: Vec::new(),
        all_versions: false,
        note_was_present: false,
        missing_notice: None,
        stamp: [None; 4],
        turn: 0,
        rx: None,
        last_check: Instant::now(),
        offset: 0,
        now_secs: now_secs(),
    };
    page.spawn_load(false);
    Some(Box::new(page))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum View {
    List,
    Note(String),
    /// A note's versions, one older version compared against current.
    Versions(String, Option<i64>),
}

impl View {
    fn slug(&self) -> Option<&str> {
        match self {
            Self::List => None,
            Self::Note(slug) | Self::Versions(slug, _) => Some(slug),
        }
    }
}

type Stamp = [Option<(SystemTime, u64)>; 4];

struct Shelf {
    notes: Vec<Note>,
    comments: Vec<Comment>,
    /// Each version, its writer and time, newest first.
    history: Vec<(i64, String, i64)>,
    /// The older version picked and the passages changed since.
    old: Option<(i64, Vec<PassageChange>)>,
    /// Present when an entry requested an explicit version that could not be shown.
    version_missing: Option<u64>,
    /// Present when an entry requested an explicit older version that exists.
    open_version: Option<i64>,
}

enum Loaded {
    Unchanged { turn: u64, now_secs: i64, offset: i64 },
    Fresh {
        turn: u64,
        dir: Option<PathBuf>,
        place: Option<String>,
        stamp: Stamp,
        has_db: bool,
        now_secs: i64,
        offset: i64,
        result: Result<Shelf, String>,
    },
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
    note_was_present: bool,
    missing_notice: Option<String>,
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
        let turn = self.turn;
        let checkout = self.checkout.clone();
        let known_dir = self.dir.clone();
        let view = self.view.clone();
        let asked_version = self.asked_version;
        let prev_stamp = self.stamp;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.last_check = Instant::now();
        thread::spawn(move || {
            let now = now_secs();
            let offset = local_offset_secs();
            let dir = match known_dir {
                Some(d) => Some(d),
                None => notes::repo_dir_in(&checkout),
            };
            let place = dir.as_deref().and_then(repo_name);
            let Some(dir) = dir else {
                let _ = tx.send(Loaded::Fresh {
                    turn,
                    dir: None,
                    place: None,
                    stamp: [None; 4],
                    has_db: false,
                    now_secs: now,
                    offset,
                    result: Err("Not a git repository, so it keeps no notes.".into()),
                });
                return;
            };
            let stamp = read_stamp(&dir, view.slug());
            if check_only && stamp == prev_stamp {
                let _ = tx.send(Loaded::Unchanged { turn, now_secs: now, offset });
                return;
            }
            let has_db = dir.join("notes.db").exists();
            let result = read_shelf(&dir, &view, asked_version, has_db);
            let _ = tx.send(Loaded::Fresh {
                turn,
                dir: Some(dir),
                place,
                stamp,
                has_db,
                now_secs: now,
                offset,
                result,
            });
        });
    }

    fn note(&self) -> Option<&Note> {
        let slug = self.view.slug()?;
        self.shelf.as_ref()?.as_ref().ok()?.notes.iter().find(|n| n.slug == slug)
    }

    fn listed(&self) -> Vec<&Note> {
        let Some(Ok(shelf)) = &self.shelf else { return Vec::new() };
        filter_notes(shelf, &self.query, self.by_title)
    }

    /// Keeps the cursor anchored on the same note after filtering, sorting or refreshing.
    fn sync_picked(&mut self) {
        let (len, found, fallback) = {
            let list = self.listed();
            let len = list.len();
            if len == 0 {
                (0, None, None)
            } else {
                let found = self.picked_slug.as_deref().and_then(|s| list.iter().position(|n| n.slug == s));
                let idx = found.unwrap_or_else(|| self.picked.min(len - 1));
                (len, found, Some((idx, list[idx].slug.clone())))
            }
        };
        if len == 0 {
            self.picked = 0;
            self.picked_slug = None;
            self.list_scroll = 0;
            return;
        }
        if let Some(idx) = found {
            self.picked = idx;
        } else if let Some((idx, slug)) = fallback {
            self.picked = idx;
            self.picked_slug = Some(slug);
        }
        self.keep_list_visible(len);
    }

    fn move_picked(&mut self, to: usize) {
        let (len, next) = {
            let list = self.listed();
            let len = list.len();
            if len == 0 {
                (0, None)
            } else {
                let idx = to.min(len - 1);
                (len, Some((idx, list[idx].slug.clone())))
            }
        };
        if let Some((idx, slug)) = next {
            self.picked = idx;
            self.picked_slug = Some(slug);
            self.keep_list_visible(len);
        } else {
            self.picked = 0;
            self.picked_slug = None;
        }
    }

    fn keep_list_visible(&mut self, len: usize) {
        let rows = self.list_rows.max(1);
        if self.picked < self.list_scroll {
            self.list_scroll = self.picked;
        } else if self.picked >= self.list_scroll + rows {
            self.list_scroll = self.picked + 1 - rows;
        }
        self.list_scroll = self.list_scroll.min(len.saturating_sub(rows));
    }

    fn open_picked(&mut self) {
        let Some(slug) = self.listed().get(self.picked).map(|n| n.slug.clone()) else { return };
        self.open_note(slug, None);
    }

    fn open_note(&mut self, slug: String, version: Option<i64>) {
        self.filtering = false;
        self.asked_version = None;
        self.missing_notice = None;
        self.note_was_present = false;
        self.scroll = 0;
        self.all_versions = false;
        self.view = match version {
            Some(v) => View::Versions(slug, Some(v)),
            None => View::Note(slug),
        };
        self.spawn_load(false);
    }

    fn open_list(&mut self) {
        self.asked_version = None;
        self.missing_notice = None;
        self.note_was_present = false;
        self.scroll = 0;
        self.all_versions = false;
        self.view = View::List;
        self.sync_picked();
        self.spawn_load(false);
    }

    fn open_versions(&mut self, slug: String, version: Option<i64>) {
        if !self.has_db {
            return;
        }
        self.asked_version = None;
        self.scroll = 0;
        self.view = View::Versions(slug, version);
        self.spawn_load(false);
    }

    fn step_version(&mut self, by: isize) {
        let (Some(note), Some(Ok(shelf))) = (self.note(), &self.shelf) else { return };
        let old: Vec<i64> = shelf.history.iter().map(|h| h.0).filter(|&v| v != note.version).collect();
        if old.is_empty() {
            return;
        }
        let at = shelf.old.as_ref().and_then(|(v, _)| old.iter().position(|o| o == v)).unwrap_or(0);
        let Some(next_idx) = at.checked_add_signed(by).filter(|&i| i < old.len()) else { return };
        if next_idx + 1 >= VERSIONS_SHOWN {
            self.all_versions = true;
        }
        let next = old[next_idx];
        let slug = note.slug.clone();
        self.open_versions(slug, Some(next));
    }

    fn next_comment(&mut self) {
        if self.comment_ys.is_empty() {
            return;
        }
        let target = self
            .comment_ys
            .iter()
            .copied()
            .find(|&y| y > self.scroll)
            .unwrap_or(self.comment_ys[0]);
        let max_scroll = self.body_total.saturating_sub(self.body_rows);
        self.scroll = target.min(max_scroll);
    }

    fn scroll_by(&mut self, by: isize) {
        let max_scroll = self.body_total.saturating_sub(self.body_rows) as isize;
        let next = (self.scroll as isize).saturating_add(by).clamp(0, max_scroll);
        self.scroll = next as usize;
    }

    fn draw_list(&mut self, app: &App, frame: &mut Frame, area: Rect) {
        let w = area.width as usize;
        let x = area.x;
        let mut y = area.y;
        if area.height == 0 || area.width == 0 {
            return;
        }

        // Row 0: header with project, sort/count, and filter.
        let sort_name = if self.by_title { "Title" } else { "Last edited" };
        let listed_count = self.listed().len();
        let count_text = format!("{listed_count} note{}", if listed_count == 1 { "" } else { "s" });

        let filter_max = w.saturating_sub(10).max(8);
        let filter_line = if self.filtering || !self.query.is_empty() {
            let cursor = if self.filtering { "▍" } else { "" };
            let style = if self.filtering { Style::new().fg(accent()) } else { HOME_TEXT };
            let prefix = "/ ";
            let room = filter_max.saturating_sub(prefix.len() + usize::from(self.filtering));
            let shown_q = tail_cut(&self.query, room);
            vec![Span::styled(prefix, style), Span::styled(format!("{shown_q}{cursor}"), style)]
        } else {
            vec![Span::styled("⌕ filter", dim())]
        };
        let filter_w = Line::from(filter_line.clone()).width();
        let filter_x = area.x + area.width.saturating_sub(filter_w as u16);

        let left_room = w.saturating_sub(filter_w + 2);
        let mut head = vec![Span::styled("Notes", HOME_TEXT.bold())];
        let place_word = format!("{} · this computer", self.place);
        let mut used = 5;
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
        let mut sort_w = 0u16;
        if self.shelf.as_ref().is_some_and(Result::is_ok) && used + 3 + Span::raw(&sort_label).width() <= left_room {
            head.push(Span::raw("   "));
            head.push(Span::styled(sort_name, HOME_TEXT.bold()));
            head.push(Span::styled(format!(" · {count_text}"), dim()));
            sort_w = Span::raw(&sort_label).width() as u16;
        }
        put(frame, x, y, left_room as u16, Line::from(head));
        if sort_w > 0 {
            hit(app, sort_x, y, sort_w, 1, Hit::Page(HIT_SORT));
        }
        put(frame, filter_x, y, filter_w as u16, Line::from(filter_line));
        hit(app, filter_x, y, filter_w as u16, 1, Hit::Page(HIT_FILTER));

        y += 2; // one blank row between header and list
        if y >= area.y + area.height {
            return;
        }
        let rows_avail = (area.y + area.height - y) as usize;
        self.list_rows = rows_avail;

        let shelf = match &self.shelf {
            None => return put(frame, x, y, area.width, Line::styled("Reading notes…", dim())),
            Some(Err(err)) => return put(frame, x, y, area.width, Line::styled(cut(err, w), Style::new().fg(AMBER))),
            Some(Ok(shelf)) => shelf,
        };

        let listed = filter_notes(shelf, &self.query, self.by_title);
        if listed.is_empty() {
            let msg = if self.query.trim().is_empty() { "No notes yet." } else { "No matches." };
            return put(frame, x, y, area.width, Line::styled(msg, dim()));
        }

        // Compute aligned column widths across visible notes.
        let counts: Vec<usize> = listed
            .iter()
            .map(|n| shelf.comments.iter().filter(|c| c.slug == n.slug).count())
            .collect();
        let any_comments = counts.iter().any(|&c| c > 0);
        let times: Vec<String> = listed.iter().map(|n| when(n.at, self.now_secs, self.offset, false)).collect();
        let time_w = times.iter().map(|t| Span::raw(t.as_str()).width()).max().unwrap_or(0).min(12);
        let any_by = listed.iter().any(|n| !n.by.is_empty());
        let agent_w = if any_by {
            listed
                .iter()
                .map(|n| {
                    let name = who(&n.by);
                    3 + Span::raw(name).width()
                })
                .max()
                .unwrap_or(0)
                .min(14)
        } else {
            0
        };
        let comment_w = if any_comments && w >= 60 { 15 } else if any_comments && w >= 46 { 7 } else { 0 };

        let right_cols = usize::from(comment_w > 0) * (comment_w + 2)
            + usize::from(agent_w > 0) * (agent_w + 2)
            + usize::from(time_w > 0) * (time_w + 2);
        let title_w = w.saturating_sub(right_cols).max(8);

        self.list_scroll = self.list_scroll.min(listed.len().saturating_sub(rows_avail));
        for (offset_i, note) in listed.iter().enumerate().skip(self.list_scroll).take(rows_avail) {
            let row_y = y + (offset_i - self.list_scroll) as u16;
            let on = offset_i == self.picked;
            let title_style = if on { HOME_TEXT.bold() } else { HOME_TEXT };
            let meta_style = if on { HOME_TEXT } else { HOME_META };
            let mut spans = Vec::new();
            let t = cut(note_title(note), title_w);
            let t_used = Span::raw(&t).width();
            spans.push(Span::styled(t, title_style));
            spans.push(Span::raw(" ".repeat(title_w.saturating_sub(t_used))));

            if comment_w > 0 {
                spans.push(Span::raw("  "));
                let c = counts[offset_i];
                let c_str = if c == 0 {
                    String::new()
                } else if comment_w >= 14 {
                    format!("{c} open comment{}", if c == 1 { "" } else { "s" })
                } else {
                    format!("{c} open")
                };
                let c_cut = cut(&c_str, comment_w);
                let c_used = Span::raw(&c_cut).width();
                spans.push(Span::raw(" ".repeat(comment_w.saturating_sub(c_used))));
                spans.push(Span::styled(c_cut, Style::new().fg(AMBER)));
            }

            if agent_w > 0 {
                spans.push(Span::raw("  "));
                let mut credit = credit_spans(&note.by, meta_style, true);
                let c_used = Line::from(credit.clone()).width();
                if c_used > agent_w {
                    let short = cut(who(&note.by), agent_w.saturating_sub(3));
                    credit = credit_spans_named(&note.by, &short, meta_style, true);
                }
                let c_used = Line::from(credit.clone()).width();
                spans.extend(credit);
                spans.push(Span::raw(" ".repeat(agent_w.saturating_sub(c_used))));
            }

            if time_w > 0 {
                spans.push(Span::raw("  "));
                let ts = cut(&times[offset_i], time_w);
                let ts_used = Span::raw(&ts).width();
                spans.push(Span::raw(" ".repeat(time_w.saturating_sub(ts_used))));
                spans.push(Span::styled(ts, if on { HOME_META } else { dim() }));
            }

            let line = Line::from(spans);
            let line = if on { view::filled(line, w, HOME_SELECTED) } else { line };
            put(frame, x, row_y, area.width, line);
            hit(app, x, row_y, area.width, 1, Hit::Page(HIT_ROW_BASE + offset_i as u32));
        }
    }

    fn draw_note(&mut self, app: &App, frame: &mut Frame, area: Rect, slug: &str) {
        let w = area.width as usize;
        let x = area.x;
        let y = area.y;
        if area.height == 0 || area.width == 0 {
            return;
        }

        let shelf = match &self.shelf {
            None => {
                put(frame, x, y, area.width, Line::styled(slug.to_owned(), HOME_TEXT.bold()));
                if area.height > 2 {
                    put(frame, x, y + 2, area.width, Line::styled("Reading the note…", dim()));
                }
                return;
            }
            Some(Err(err)) => {
                put(frame, x, y, area.width, Line::styled(cut(err, w), Style::new().fg(AMBER)));
                return;
            }
            Some(Ok(shelf)) => shelf,
        };

        let Some(note) = shelf.notes.iter().find(|n| n.slug == slug) else {
            put(frame, x, y, area.width, Line::styled(cut(slug, w), HOME_TEXT.bold()));
            if area.height > 2 {
                let msg = self.missing_notice.as_deref().unwrap_or("This note is no longer here.");
                put(frame, x, y + 2, area.width, Line::styled(cut(msg, w), Style::new().fg(AMBER)));
            }
            return;
        };

        // Header line 1: title + optional `v versions`.
        let show_versions = self.has_db && note.version > 0;
        let ver_btn = if show_versions {
            let spans = vec![Span::styled("v", home_key().bold()), Span::styled(" versions", HOME_META)];
            let bw = Line::from(spans.clone()).width() as u16;
            Some((spans, bw))
        } else {
            None
        };
        let title_room = ver_btn.as_ref().map_or(w, |(_, bw)| w.saturating_sub(*bw as usize + 2));
        put(frame, x, y, title_room as u16, Line::styled(cut(note_title(note), title_room), HOME_TEXT.bold()));
        if let Some((spans, bw)) = ver_btn {
            let bx = x + area.width.saturating_sub(bw);
            put(frame, bx, y, bw, Line::from(spans));
            hit(app, bx, y, bw, 1, Hit::Page(HIT_VERSIONS));
        }

        // Header line 2: slug · [logo] agent · vN
        if area.height > 1 {
            let mut meta = vec![Span::styled(note.slug.clone(), dim())];
            if !note.by.is_empty() {
                meta.push(Span::styled("  ·  ", dim()));
                meta.extend(credit_spans(&note.by, HOME_META, false));
            }
            if note.version > 0 {
                meta.push(Span::styled("  ·  ", dim()));
                meta.push(Span::styled(format!("v{}", note.version), HOME_META));
            }
            put(frame, x, y + 1, area.width, Line::from(meta));
        }

        let body_y = y + 3;
        if body_y >= y + area.height {
            return;
        }
        let show_bar = area.height >= 8;
        let body_h = if show_bar { (y + area.height).saturating_sub(body_y + 1) } else { (y + area.height).saturating_sub(body_y) };
        let body_rows = body_h as usize;

        let own_comments: Vec<Comment> = shelf.comments.iter().filter(|c| c.slug == note.slug).cloned().collect();
        let blocks = parse_blocks(notes::body_without_title(&note.body, &note.title));
        let talks = match_talks(&blocks, own_comments);
        let (lines, comment_ys) = render_note_lines(&blocks, &talks, w, self.now_secs, self.offset);
        self.body_rows = body_rows;
        self.body_total = lines.len();
        self.comment_ys = comment_ys;
        let max_scroll = lines.len().saturating_sub(body_rows);
        if self.scroll > max_scroll {
            self.scroll = max_scroll;
        }
        let scroll = self.scroll;

        for (i, line) in lines.into_iter().skip(scroll).take(body_rows).enumerate() {
            put(frame, x, body_y + i as u16, area.width, line);
        }

        if show_bar {
            let bar_y = y + area.height - 1;
            let open_count = shelf.comments.iter().filter(|c| c.slug == note.slug).count();
            let mut left = Vec::new();
            if open_count > 0 {
                left.push(Span::styled(
                    format!("{open_count} open comment{}", if open_count == 1 { "" } else { "s" }),
                    HOME_META,
                ));
                left.push(Span::raw("   "));
                left.push(Span::styled("n", home_key().bold()));
                left.push(Span::styled(" next", HOME_META));
            }
            let right_text = "Saved on this computer";
            let right_w = Span::raw(right_text).width();
            let left_w = Line::from(left.clone()).width();
            put(frame, x, bar_y, area.width.saturating_sub(right_w as u16 + 2), Line::from(left));
            if left_w + 2 + right_w <= w {
                put(frame, x + area.width - right_w as u16, bar_y, right_w as u16, Line::styled(right_text, dim()));
            }
        }
    }

    fn draw_versions(&mut self, app: &App, frame: &mut Frame, area: Rect, slug: &str) {
        let w = area.width as usize;
        let x = area.x;
        let y = area.y;
        if area.height == 0 || area.width == 0 {
            return;
        }

        let shelf = match &self.shelf {
            None => {
                put(frame, x, y, area.width, Line::styled(format!("{slug}  ›  Versions"), HOME_TEXT.bold()));
                if area.height > 2 {
                    put(frame, x, y + 2, area.width, Line::styled("Reading versions…", dim()));
                }
                return;
            }
            Some(Err(err)) => {
                put(frame, x, y, area.width, Line::styled(cut(err, w), Style::new().fg(AMBER)));
                return;
            }
            Some(Ok(shelf)) => shelf,
        };

        let Some(note) = shelf.notes.iter().find(|n| n.slug == slug) else {
            put(frame, x, y, area.width, Line::styled(cut(slug, w), HOME_TEXT.bold()));
            if area.height > 2 {
                let msg = self.missing_notice.as_deref().unwrap_or("This note is no longer here.");
                put(frame, x, y + 2, area.width, Line::styled(cut(msg, w), Style::new().fg(AMBER)));
            }
            return;
        };

        let old_ver = shelf.old.as_ref().map(|(v, _)| *v);
        let changed = shelf.old.as_ref().map(|(_, c)| c.as_slice()).unwrap_or(&[]);

        // Row 0: <Title> › Versions          N passages changed
        let count_label = if shelf.history.len() <= 1 {
            String::new()
        } else {
            match changed.len() {
                0 => "No changes".into(),
                1 => "1 passage changed".into(),
                n => format!("{n} passages changed"),
            }
        };
        let count_w = Span::raw(&count_label).width();
        let left_room = w.saturating_sub(if count_w > 0 { count_w + 2 } else { 0 });
        let mut head = vec![
            Span::styled(cut(note_title(note), left_room.saturating_sub(14)), HOME_TEXT.bold()),
            Span::styled("  ›  Versions", HOME_META),
        ];
        if Line::from(head.clone()).width() > left_room {
            head = vec![Span::styled(cut(&format!("{} › Versions", note_title(note)), left_room), HOME_TEXT.bold())];
        }
        put(frame, x, y, left_room as u16, Line::from(head));
        if count_w > 0 && w > count_w + 2 {
            put(frame, x + area.width - count_w as u16, y, count_w as u16, Line::styled(count_label, HOME_META));
        }

        // Row 1: current ← compared version
        let mut body_y = y + 2;
        if area.height > 1 {
            if let Some(old_v) = old_ver {
                let cur_by = &note.by;
                let old_entry = shelf.history.iter().find(|(v, _, _)| *v == old_v);
                let mut cmp = Vec::new();
                if !cur_by.is_empty() {
                    cmp.extend(credit_spans(cur_by, HOME_META, false));
                    cmp.push(Span::raw("  "));
                }
                cmp.push(Span::styled(format!("v{} current", note.version), HOME_TEXT.bold()));
                cmp.push(Span::styled("   ←   ", dim()));
                if let Some((_, ob, oat)) = old_entry {
                    if !ob.is_empty() {
                        cmp.extend(credit_spans(ob, HOME_META, false));
                        cmp.push(Span::raw("  "));
                    }
                    cmp.push(Span::styled(format!("v{old_v}"), Style::new().fg(accent()).bold()));
                    let time_str = when(*oat, self.now_secs, self.offset, true);
                    if !time_str.is_empty() {
                        cmp.push(Span::styled(format!("  ·  {time_str}"), dim()));
                    }
                } else {
                    cmp.push(Span::styled(format!("v{old_v}"), Style::new().fg(accent()).bold()));
                }
                put(frame, x, y + 1, area.width, Line::from(cmp));
                body_y = y + 3;
            } else {
                put(frame, x, y + 1, area.width, Line::styled("This is its only version.", dim()));
            }
        }

        // Row 2: Earlier  v7 Yesterday  v6 Friday  ...
        let limit = if self.all_versions { shelf.history.len() } else { VERSIONS_SHOWN };
        let others: Vec<(usize, &(i64, String, i64))> = shelf
            .history
            .iter()
            .enumerate()
            .take(limit)
            .filter(|(_, (v, _, _))| *v != note.version && Some(*v) != old_ver)
            .collect();
        let has_more = shelf.history.len() > limit;
        if area.height > 3 && (!others.is_empty() || has_more) {
            let mut col = x;
            let max_x = x + area.width;
            let earlier_label = if has_more { "Earlier" } else { "Older" };
            let ew = earlier_label.len() as u16;
            if col + ew <= max_x {
                put(frame, col, y + 2, ew, Line::styled(earlier_label, dim()));
                if has_more {
                    hit(app, col, y + 2, ew, 1, Hit::Page(HIT_EARLIER));
                }
                col += ew + 3;
            }
            for (hist_idx, (v, _, at)) in others {
                let ts = when(*at, self.now_secs, self.offset, false);
                let label = if ts.is_empty() { format!("v{v}") } else { format!("v{v} {ts}") };
                let lw = Span::raw(&label).width() as u16;
                if col + lw > max_x {
                    break;
                }
                put(frame, col, y + 2, lw, Line::styled(label, dim()));
                hit(app, col, y + 2, lw, 1, Hit::Page(HIT_VER_BASE + hist_idx as u32));
                col += lw + 3;
            }
            body_y = y + 4;
        }

        if body_y >= y + area.height {
            return;
        }
        let body_rows = (y + area.height - body_y) as usize;
        let lines = match old_ver {
            None => Vec::new(),
            Some(old_v) => render_diff_lines(changed, old_v, note.version, w),
        };
        self.body_rows = body_rows;
        self.body_total = lines.len();
        let max_scroll = lines.len().saturating_sub(body_rows);
        if self.scroll > max_scroll {
            self.scroll = max_scroll;
        }
        let scroll = self.scroll;
        for (i, line) in lines.into_iter().skip(scroll).take(body_rows).enumerate() {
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
            View::List if self.filtering => (
                keys(app, &[("enter", "open note"), ("esc", "done")]),
                Line::styled(format!("{} · this computer", self.place), dim()),
            ),
            View::List => {
                let sort = if self.by_title { "by title" } else { "by date" };
                (
                    keys(app, &[("↑↓", "select"), ("enter", "open note"), ("/", "filter"), ("s", sort), ("esc", "back")]),
                    Line::styled(format!("{} · this computer", self.place), dim()),
                )
            }
            View::Note(slug) => {
                let ver = self.note().map(|n| n.version).unwrap_or(0);
                let left = if self.has_db && ver > 0 {
                    keys(app, &[("↑↓", "read"), ("tab", "note list"), ("v", "versions"), ("esc", "back")])
                } else {
                    keys(app, &[("↑↓", "read"), ("tab", "note list"), ("esc", "back")])
                };
                let right = if ver > 0 { format!("{slug} · v{ver}") } else { slug.clone() };
                (left, Line::styled(right, dim()))
            }
            View::Versions(slug, _) => (
                keys(app, &[("↑↓", "version"), ("esc", "note")]),
                Line::styled(format!("{slug} · this computer"), dim()),
            ),
        }
    }

    fn title(&self) -> Option<String> {
        match &self.view {
            View::List => Some("Notes".into()),
            View::Note(slug) | View::Versions(slug, _) => Some(slug.clone()),
        }
    }

    fn key(&mut self, _app: &mut App, key: KeyEvent) -> Did {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if ctrl || alt {
            return Did::Passed;
        }
        match self.view.clone() {
            View::List if self.filtering => match key.code {
                KeyCode::Esc => {
                    self.filtering = false;
                    Did::Kept
                }
                KeyCode::Enter => {
                    self.open_picked();
                    Did::Kept
                }
                KeyCode::Backspace => {
                    self.query.pop();
                    self.sync_picked();
                    Did::Kept
                }
                KeyCode::Up => {
                    self.move_picked(self.picked.saturating_sub(1));
                    Did::Kept
                }
                KeyCode::Down => {
                    self.move_picked(self.picked + 1);
                    Did::Kept
                }
                KeyCode::Char(c) => {
                    self.query.push(c);
                    self.sync_picked();
                    Did::Kept
                }
                _ => Did::Passed,
            },
            View::List => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.move_picked(self.picked.saturating_sub(1));
                    Did::Kept
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.move_picked(self.picked + 1);
                    Did::Kept
                }
                KeyCode::Home | KeyCode::Char('g') => {
                    self.move_picked(0);
                    Did::Kept
                }
                KeyCode::End | KeyCode::Char('G') => {
                    self.move_picked(usize::MAX);
                    Did::Kept
                }
                KeyCode::PageUp => {
                    self.move_picked(self.picked.saturating_sub(self.list_rows.max(1)));
                    Did::Kept
                }
                KeyCode::PageDown => {
                    self.move_picked(self.picked.saturating_add(self.list_rows.max(1)));
                    Did::Kept
                }
                KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                    self.open_picked();
                    Did::Kept
                }
                KeyCode::Char('/') => {
                    self.filtering = true;
                    Did::Kept
                }
                KeyCode::Char('s') => {
                    self.by_title = !self.by_title;
                    self.sync_picked();
                    Did::Kept
                }
                KeyCode::Esc => Did::Closed,
                _ => Did::Passed,
            },
            View::Note(slug) => match key.code {
                KeyCode::Tab => {
                    self.open_list();
                    Did::Kept
                }
                KeyCode::Char('v') if self.has_db && self.note().is_some_and(|n| n.version > 0) => {
                    self.open_versions(slug, None);
                    Did::Kept
                }
                KeyCode::Char('n') if !self.comment_ys.is_empty() => {
                    self.next_comment();
                    Did::Kept
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    self.scroll_by(-1);
                    Did::Kept
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.scroll_by(1);
                    Did::Kept
                }
                KeyCode::PageUp => {
                    self.scroll_by(-(self.body_rows.saturating_sub(2).max(1) as isize));
                    Did::Kept
                }
                KeyCode::PageDown => {
                    self.scroll_by(self.body_rows.saturating_sub(2).max(1) as isize);
                    Did::Kept
                }
                KeyCode::Home | KeyCode::Char('g') => {
                    self.scroll = 0;
                    Did::Kept
                }
                KeyCode::End | KeyCode::Char('G') => {
                    self.scroll = self.body_total.saturating_sub(self.body_rows);
                    Did::Kept
                }
                KeyCode::Esc => Did::Closed,
                _ => Did::Passed,
            },
            View::Versions(slug, _) => match key.code {
                KeyCode::Esc | KeyCode::Char('v') => {
                    self.open_note(slug, None);
                    Did::Kept
                }
                KeyCode::Tab => {
                    self.open_list();
                    Did::Kept
                }
                KeyCode::Up | KeyCode::Left | KeyCode::Char('k') | KeyCode::Char('h') => {
                    self.step_version(-1);
                    Did::Kept
                }
                KeyCode::Down | KeyCode::Right | KeyCode::Char('j') | KeyCode::Char('l') => {
                    self.step_version(1);
                    Did::Kept
                }
                KeyCode::PageUp => {
                    self.scroll_by(-(self.body_rows.saturating_sub(2).max(1) as isize));
                    Did::Kept
                }
                KeyCode::PageDown => {
                    self.scroll_by(self.body_rows.saturating_sub(2).max(1) as isize);
                    Did::Kept
                }
                KeyCode::Home => {
                    self.scroll = 0;
                    Did::Kept
                }
                KeyCode::End => {
                    self.scroll = self.body_total.saturating_sub(self.body_rows);
                    Did::Kept
                }
                _ => Did::Passed,
            },
        }
    }

    fn click(&mut self, _app: &mut App, n: u32) -> Did {
        match n {
            HIT_FILTER if matches!(self.view, View::List) => {
                self.filtering = true;
                Did::Kept
            }
            HIT_SORT if matches!(self.view, View::List) => {
                self.by_title = !self.by_title;
                self.sync_picked();
                Did::Kept
            }
            HIT_VERSIONS => {
                if let View::Note(slug) = self.view.clone() {
                    self.open_versions(slug, None);
                }
                Did::Kept
            }
            HIT_EARLIER => {
                self.all_versions = true;
                Did::Kept
            }
            idx if idx >= HIT_VER_BASE => {
                let hist_idx = (idx - HIT_VER_BASE) as usize;
                let picked = self
                    .shelf
                    .as_ref()
                    .and_then(|r| r.as_ref().ok())
                    .and_then(|s| s.history.get(hist_idx))
                    .map(|(v, _, _)| *v);
                if let (View::Versions(slug, _), Some(v)) = (self.view.clone(), picked) {
                    self.open_versions(slug, Some(v));
                }
                Did::Kept
            }
            idx if idx >= HIT_ROW_BASE => {
                let row = (idx - HIT_ROW_BASE) as usize;
                if matches!(self.view, View::List) {
                    self.move_picked(row);
                    self.open_picked();
                }
                Did::Kept
            }
            _ => Did::Kept,
        }
    }

    fn scroll(&mut self, _app: &mut App, down: bool) {
        let step: isize = if down { 3 } else { -3 };
        match self.view {
            View::List => {
                let len = self.listed().len();
                let next = (self.list_scroll as isize).saturating_add(step).clamp(0, len.saturating_sub(self.list_rows) as isize);
                self.list_scroll = next as usize;
            }
            View::Note(_) | View::Versions(_, _) => self.scroll_by(step),
        }
    }

    fn tick(&mut self, app: &mut App) -> (bool, Did) {
        let mut dirty = false;
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(Loaded::Unchanged { turn, now_secs, offset }) => {
                    self.rx = None;
                    if turn == self.turn {
                        self.now_secs = now_secs;
                        self.offset = offset;
                    }
                }
                Ok(Loaded::Fresh { turn, dir, place, stamp, has_db, now_secs, offset, result }) => {
                    self.rx = None;
                    if turn == self.turn {
                        self.dir = dir;
                        if let Some(name) = place {
                            self.place = name;
                        }
                        self.stamp = stamp;
                        self.has_db = has_db;
                        self.now_secs = now_secs;
                        self.offset = offset;

                        if let Ok(shelf) = &result {
                            if let Some(missing_v) = shelf.version_missing {
                                self.asked_version = None;
                                app.session.note = format!("No v{missing_v}; showing the newest version");
                            } else if let Some(open_v) = shelf.open_version {
                                self.asked_version = None;
                                if let View::Note(slug) = self.view.clone() {
                                    self.view = View::Versions(slug, Some(open_v));
                                }
                            } else {
                                self.asked_version = None;
                            }

                            if let Some(slug) = self.view.slug() {
                                let present = shelf.notes.iter().any(|n| n.slug == slug);
                                if !present && self.note_was_present {
                                    let msg = "This note is no longer here";
                                    self.missing_notice = Some(format!("{msg}."));
                                    app.session.note = msg.into();
                                } else if present {
                                    self.note_was_present = true;
                                    self.missing_notice = None;
                                }
                            }
                        }

                        self.shelf = Some(result);
                        self.sync_picked();
                        dirty = true;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.rx.is_none() && self.last_check.elapsed() >= RECHECK {
            self.spawn_load(true);
        }
        (dirty, Did::Kept)
    }
}

fn read_shelf(dir: &Path, view: &View, asked_version: Option<u64>, has_db: bool) -> Result<Shelf, String> {
    if !has_db {
        return Ok(Shelf {
            notes: notes::read_files(dir)?,
            comments: Vec::new(),
            history: Vec::new(),
            old: None,
            version_missing: asked_version,
            open_version: None,
        });
    }
    let store = Notes::open(dir)?;
    let notes = store.list()?;
    let comments = store.comments(None)?;
    let mut shelf = Shelf {
        notes,
        comments,
        history: Vec::new(),
        old: None,
        version_missing: None,
        open_version: None,
    };
    let Some(slug) = view.slug() else { return Ok(shelf) };
    let Some(note) = shelf.notes.iter().find(|n| n.slug == slug) else {
        return Ok(shelf);
    };

    if let Some(asked) = asked_version {
        match i64::try_from(asked) {
            Ok(v) if v == note.version => {}
            Ok(v) if v > 0 => {
                if let Some((title, summary, body, _, _)) = store.version(slug, v)? {
                    shelf.history = store.history(slug)?.into_iter().map(|(ver, by, at, _)| (ver, by, at)).collect();
                    shelf.old = Some((v, changes(&title, &summary, &body, note)));
                    shelf.open_version = Some(v);
                } else {
                    shelf.version_missing = Some(asked);
                }
            }
            _ => shelf.version_missing = Some(asked),
        }
        return Ok(shelf);
    }

    if let View::Versions(_, picked) = view {
        shelf.history = store.history(slug)?.into_iter().map(|(ver, by, at, _)| (ver, by, at)).collect();
        let target = (*picked)
            .filter(|&v| v != note.version)
            .or_else(|| shelf.history.iter().map(|h| h.0).find(|&v| v != note.version));
        if let Some(v) = target {
            if let Some((title, summary, body, _, _)) = store.version(slug, v)? {
                shelf.old = Some((v, changes(&title, &summary, &body, note)));
            }
        }
    }
    Ok(shelf)
}

fn read_stamp(dir: &Path, slug: Option<&str>) -> Stamp {
    let file = slug.map_or_else(PathBuf::new, |s| dir.join(format!("{s}.md")));
    [dir.to_owned(), dir.join("notes.db"), dir.join("notes.db-wal"), file]
        .map(|path| std::fs::metadata(path).and_then(|m| Ok((m.modified()?, m.len()))).ok())
}

fn repo_name(notes_dir: &Path) -> Option<String> {
    let common = notes_dir.parent()?;
    let leaf = common.file_name()?.to_string_lossy();
    let name = if leaf == ".git" {
        common.parent()?.file_name()?.to_string_lossy().into_owned()
    } else if let Some(bare) = leaf.strip_suffix(".git") {
        bare.to_owned()
    } else {
        leaf.into_owned()
    };
    (!name.is_empty()).then_some(name)
}

fn filter_notes<'a>(shelf: &'a Shelf, query: &str, by_title: bool) -> Vec<&'a Note> {
    let mut notes: Vec<&'a Note> = shelf
        .notes
        .iter()
        .filter(|n| mallee::fits(query, &format!("{} {} {} {}", n.title, n.summary, n.slug, n.body)))
        .collect();
    if by_title {
        notes.sort_by_key(|n| note_title(n).to_lowercase());
    }
    notes
}

fn tail_cut(text: &str, max_w: usize) -> String {
    if max_w == 0 {
        return String::new();
    }
    if Span::raw(text).width() <= max_w {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 1usize; // for leading '…'
    for ch in text.chars().rev() {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let cw = Span::raw(s).width();
        if used + cw > max_w {
            break;
        }
        out.insert(0, ch);
        used += cw;
    }
    format!("…{out}")
}

fn changes(title: &str, summary: &str, body: &str, now: &Note) -> Vec<PassageChange> {
    let mut out = Vec::new();
    let said = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    for (heading, old, new) in [("Title", title, &now.title), ("Summary", summary, &now.summary)] {
        if old != new {
            out.push(PassageChange { heading: heading.into(), old: said(old), new: said(new) });
        }
    }
    out.extend(notes::diff_passages(
        notes::body_without_title(body, title),
        notes::body_without_title(&now.body, &now.title),
    ));
    out
}

fn note_title(note: &Note) -> &str {
    if note.title.is_empty() { &note.slug } else { &note.title }
}

fn who(by: &str) -> &str {
    if by == "you" { "You" } else { by }
}

fn credit_spans(by: &str, text_style: Style, align: bool) -> Vec<Span<'static>> {
    credit_spans_named(by, who(by), text_style, align)
}

fn credit_spans_named(by: &str, shown: &str, text_style: Style, align: bool) -> Vec<Span<'static>> {
    if by.is_empty() {
        return Vec::new();
    }
    let agent = by.split('@').next().filter(|a| crate::mux::AGENTS.contains(a));
    let mut spans = Vec::new();
    if let Some(a) = agent {
        let mark = view::agent_mark(a);
        let pad = if align { 2usize.saturating_sub(mark.width()) } else { 0 };
        spans.push(mark);
        if pad > 0 {
            spans.push(Span::raw(" ".repeat(pad)));
        }
        spans.push(Span::raw(view::CLEAR));
    } else if align {
        spans.push(Span::raw("   "));
    }
    spans.push(Span::styled(shown.to_owned(), text_style));
    spans
}

// ------------------------------------------------------------ markdown blocks & comments

#[derive(Debug, PartialEq)]
enum BlockKind {
    Heading,
    Text,
    Quote,
    Item(String, usize),
    Code(String),
    Table,
    Rule,
}

#[derive(Debug, PartialEq)]
struct Block {
    kind: BlockKind,
    text: String,
}

fn parse_blocks(body: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut fence = String::new();
    let mut open = false;
    for line in body.replace('\u{a0}', " ").lines() {
        if let Some(lang) = transcript::fence_info(line, &mut fence) {
            if !fence.is_empty() {
                out.push(Block { kind: BlockKind::Code(lang.to_owned()), text: String::new() });
            }
            open = false;
            continue;
        }
        if !fence.is_empty() {
            if let Some(code) = out.last_mut() {
                code.text.push_str(line);
                code.text.push('\n');
            }
            continue;
        }
        let t = line.trim();
        let last_open = open && !out.is_empty();
        open = !t.is_empty();
        if t.is_empty() {
            continue;
        }
        let hashes = t.len() - t.trim_start_matches('#').len();
        let item = ["- ", "* ", "+ ", "• "]
            .iter()
            .find_map(|m| t.strip_prefix(m))
            .map(|item| match item.get(..4) {
                Some("[ ] ") => ("☐", &item[4..]),
                Some("[x] " | "[X] ") => ("☑", &item[4..]),
                _ => ("•", item),
            })
            .or_else(|| transcript::numbered(t));
        let (kind, text) = if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            open = false;
            (BlockKind::Heading, t[hashes..].trim())
        } else if t.len() >= 3 && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '*')) {
            open = false;
            (BlockKind::Rule, "")
        } else if let Some((mark, item)) = item {
            let indent = (line.len() - line.trim_start().len()).min(12);
            (BlockKind::Item(mark.to_owned(), indent), item)
        } else if let Some(quoted) = t.strip_prefix('>') {
            (BlockKind::Quote, quoted.trim_start())
        } else if t.starts_with('|') {
            (BlockKind::Table, t)
        } else {
            (BlockKind::Text, t)
        };
        if last_open {
            let last = out.last_mut().unwrap();
            match (&mut last.kind, &kind) {
                (BlockKind::Text | BlockKind::Item(..), BlockKind::Text) => {
                    last.text.push(' ');
                    last.text.push_str(text);
                    continue;
                }
                (BlockKind::Quote, BlockKind::Quote) | (BlockKind::Table, BlockKind::Table) => {
                    last.text.push('\n');
                    last.text.push_str(text);
                    continue;
                }
                _ => {}
            }
        }
        out.push(Block { kind, text: text.to_owned() });
    }
    out
}

fn plain_inline(text: &str) -> String {
    let mut out = String::new();
    transcript::inline(text, |part, _, _| out.push_str(part));
    out
}

fn same_ws(s: &str) -> String {
    s.replace(['\u{a0}', '\n'], " ")
}

struct Talk {
    at: Option<usize>,
    comments: Vec<Comment>,
}

fn match_talks(blocks: &[Block], comments: Vec<Comment>) -> Vec<Talk> {
    let texts: Vec<String> = blocks.iter().map(|b| same_ws(&plain_inline(&b.text))).collect();
    let find = |quote: &str, occ: usize| -> Option<usize> {
        if quote.is_empty() {
            return None;
        }
        let mut matches = Vec::new();
        for (i, text) in texts.iter().enumerate() {
            for (at, _) in text.char_indices() {
                if text[at..].starts_with(quote) {
                    matches.push(i);
                }
            }
        }
        matches.get(occ).or(matches.first()).copied()
    };
    let mut out: Vec<Talk> = Vec::new();
    for c in comments {
        if let Some(talk) = out
            .iter_mut()
            .find(|t| t.comments[0].occurrence == c.occurrence && same_ws(&t.comments[0].quote) == same_ws(&c.quote))
        {
            talk.comments.push(c);
            continue;
        }
        let first = c.quote.lines().map(|l| l.trim_start_matches(['#', '>', '-', '*', ' '])).find(|l| !l.is_empty());
        let occ = c.occurrence as usize;
        let at = find(same_ws(&c.quote).trim(), occ)
            .or_else(|| find(same_ws(&plain_inline(&c.quote)).trim(), occ))
            .or_else(|| first.and_then(|f| find(same_ws(&plain_inline(f)).trim(), 0)));
        out.push(Talk { at, comments: vec![c] });
    }
    out
}

fn inline_spans(text: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    transcript::inline(text, |part, kind, bold| {
        let style = if bold { base.bold() } else { base };
        match kind {
            Inline::Text => spans.push(Span::styled(part.to_owned(), style)),
            Inline::Link => spans.push(Span::styled(part.to_owned(), style.underlined())),
            Inline::Code => spans.push(Span::styled(part.to_owned(), style.fg(Color::Magenta))),
        }
    });
    spans
}

fn wrap_spans(spans: Vec<Span<'static>>, width: usize) -> Vec<Vec<Span<'static>>> {
    let width = width.max(1);
    let mut rows: Vec<Vec<Span<'static>>> = vec![Vec::new()];
    let mut used = 0usize;
    let push_chunk = |rows: &mut Vec<Vec<Span<'static>>>, used: &mut usize, chunk: &str, style: Style| {
        let mut rest = chunk;
        while !rest.is_empty() {
            let cw = Span::raw(rest).width();
            if *used + cw <= width {
                rows.last_mut().unwrap().push(Span::styled(rest.to_owned(), style));
                *used += cw;
                return;
            }
            if *used > 0 && cw <= width {
                rows.push(Vec::new());
                *used = 0;
                continue;
            }
            let avail = width.saturating_sub(*used).max(1);
            let count = crate::compose::chars_at(rest, avail as u16).max(1);
            let cut_at = rest.char_indices().nth(count).map_or(rest.len(), |(i, _)| i);
            let piece = &rest[..cut_at];
            rows.last_mut().unwrap().push(Span::styled(piece.to_owned(), style));
            *used += Span::raw(piece).width();
            rest = &rest[cut_at..];
            if !rest.is_empty() {
                rows.push(Vec::new());
                *used = 0;
            }
        }
    };
    for span in spans {
        let style = span.style;
        let text = span.content.as_ref();
        let mut idx = 0usize;
        while idx < text.len() {
            let rest = &text[idx..];
            let ws_len = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
            if ws_len > 0 {
                let ws = &rest[..ws_len];
                if used > 0 {
                    let ww = Span::raw(ws).width();
                    if used + ww <= width {
                        rows.last_mut().unwrap().push(Span::styled(ws.to_owned(), style));
                        used += ww;
                    } else {
                        rows.push(Vec::new());
                        used = 0;
                    }
                }
                idx += ws_len;
                continue;
            }
            let word_len = rest.find(char::is_whitespace).unwrap_or(rest.len());
            push_chunk(&mut rows, &mut used, &rest[..word_len], style);
            idx += word_len;
        }
    }
    rows
}

fn table_cells(table: &str) -> Vec<Vec<&str>> {
    table
        .lines()
        .map(|row| row.trim_matches('|').split('|').map(str::trim).collect::<Vec<_>>())
        .filter(|row| !row.iter().all(|c| !c.is_empty() && c.chars().all(|c| matches!(c, '-' | ':'))))
        .collect()
}

fn render_note_lines(blocks: &[Block], talks: &[Talk], width: usize, now: i64, offset: i64) -> (Vec<Line<'static>>, Vec<usize>) {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut comment_ys: Vec<usize> = Vec::new();
    let mut talk_nums: Vec<(usize, &Talk)> = Vec::new();
    let mut num = 1usize;
    for talk in talks {
        if talk.at.is_some() {
            talk_nums.push((num, talk));
            num += 1;
        }
    }
    let loose: Vec<(usize, &Talk)> = talks
        .iter()
        .filter(|t| t.at.is_none())
        .map(|t| {
            let n = num;
            num += 1;
            (n, t)
        })
        .collect();

    for (bi, block) in blocks.iter().enumerate() {
        let on_block: Vec<(usize, &Talk)> = talk_nums.iter().copied().filter(|(_, t)| t.at == Some(bi)).collect();
        if !lines.is_empty() && !matches!(block.kind, BlockKind::Item(..)) {
            lines.push(Line::default());
        }
        let mut badge = if on_block.is_empty() {
            String::new()
        } else {
            format!(" {}", on_block.iter().map(|(n, _)| format!("[{n}]")).collect::<Vec<_>>().join(" "))
        };
        match &block.kind {
            BlockKind::Heading => {
                let mut rows = wrap_spans(inline_spans(&block.text, HOME_TEXT.bold()), width);
                if !badge.is_empty() {
                    rows.last_mut().unwrap().push(Span::styled(std::mem::take(&mut badge), Style::new().fg(AMBER).bold()));
                }
                for row in rows {
                    lines.push(Line::from(row));
                }
            }
            BlockKind::Text => {
                let mut spans = inline_spans(&block.text, HOME_TEXT);
                if !badge.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut badge), Style::new().fg(AMBER)));
                }
                for row in wrap_spans(spans, width) {
                    lines.push(Line::from(row));
                }
            }
            BlockKind::Quote => {
                let inner = width.saturating_sub(2).max(1);
                let qlines: Vec<&str> = block.text.lines().collect();
                let qcount = qlines.len();
                for (qi, qline) in qlines.into_iter().enumerate() {
                    let mut spans = inline_spans(qline, HOME_META.italic());
                    if !badge.is_empty() && qi + 1 == qcount {
                        spans.push(Span::styled(std::mem::take(&mut badge), Style::new().fg(AMBER)));
                    }
                    for row in wrap_spans(spans, inner) {
                        let mut out = vec![Span::styled("│ ", branch())];
                        out.extend(row);
                        lines.push(Line::from(out));
                    }
                }
            }
            BlockKind::Item(mark, indent) => {
                let prefix = format!("{}{} ", " ".repeat(*indent), mark);
                let pw = Span::raw(&prefix).width();
                let inner = width.saturating_sub(pw).max(1);
                let mut spans = inline_spans(&block.text, HOME_TEXT);
                if !badge.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut badge), Style::new().fg(AMBER)));
                }
                for (ri, row) in wrap_spans(spans, inner).into_iter().enumerate() {
                    let lead = if ri == 0 {
                        Span::styled(prefix.clone(), dim())
                    } else {
                        Span::raw(" ".repeat(pw))
                    };
                    let mut out = vec![lead];
                    out.extend(row);
                    lines.push(Line::from(out));
                }
            }
            BlockKind::Code(lang) => {
                for cline in block.text.lines() {
                    let mut row = vec![Span::raw(" ")];
                    row.extend(view::highlight(cline, lang));
                    lines.push(view::filled(Line::from(row), width, CODE_BG));
                }
            }
            BlockKind::Table => {
                let rows = table_cells(&block.text);
                let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                let mut widths = vec![0usize; cols];
                for row in &rows {
                    for (ci, cell) in row.iter().enumerate() {
                        widths[ci] = widths[ci].max(Span::raw(*cell).width());
                    }
                }
                for (ri, row) in rows.iter().enumerate() {
                    let style = if ri == 0 { HOME_TEXT.bold() } else { HOME_TEXT };
                    let mut spans = Vec::new();
                    for (ci, cell) in row.iter().enumerate() {
                        if ci > 0 {
                            spans.push(Span::raw("  "));
                        }
                        let cw = Span::raw(*cell).width();
                        spans.push(Span::styled((*cell).to_owned(), style));
                        if ci + 1 < cols {
                            spans.push(Span::raw(" ".repeat(widths[ci].saturating_sub(cw))));
                        }
                    }
                    lines.push(Line::from(spans));
                }
            }
            BlockKind::Rule => {
                lines.push(Line::styled("─".repeat(width), branch()));
            }
        }
        for (n, talk) in on_block {
            comment_ys.push(lines.len());
            render_comment_card(n, talk, width, now, offset, false, &mut lines);
        }
    }

    for (n, talk) in loose {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        comment_ys.push(lines.len());
        render_comment_card(n, talk, width, now, offset, true, &mut lines);
    }

    (lines, comment_ys)
}

fn render_comment_card(num: usize, talk: &Talk, width: usize, now: i64, offset: i64, orphaned: bool, out: &mut Vec<Line<'static>>) {
    let bar = || Span::styled("│ ", Style::new().fg(AMBER));
    let inner = width.saturating_sub(2).max(1);
    if orphaned && let Some(first) = talk.comments.first() && !first.quote.is_empty() {
        let label = format!("On words no longer here: “{}”", first.quote);
        for row in view::wrap(&label, inner) {
            out.push(view::filled(Line::from(vec![bar(), Span::styled(row, dim())]), width, CARD_BG));
        }
    }
    for (ci, c) in talk.comments.iter().enumerate() {
        if ci > 0 {
            out.push(view::filled(Line::from(vec![bar()]), width, CARD_BG));
        }
        let mut head = vec![bar()];
        if ci == 0 {
            head.push(Span::styled(format!("{num}  "), Style::new().fg(AMBER).bold()));
        }
        head.extend(credit_spans(&c.by, HOME_TEXT.bold(), false));
        let ts = when(c.at, now, offset, false);
        if !ts.is_empty() {
            head.push(Span::styled(format!("  {ts}"), dim()));
        }
        out.push(view::filled(Line::from(head), width, CARD_BG));
        for row in view::wrap(&c.text, inner) {
            out.push(view::filled(Line::from(vec![bar(), Span::styled(row, HOME_TEXT)]), width, CARD_BG));
        }
    }
}

fn render_diff_lines(changes: &[PassageChange], old_v: i64, new_v: i64, width: usize) -> Vec<Line<'static>> {
    if changes.is_empty() {
        return vec![Line::styled(format!("No changes in its text between v{old_v} and v{new_v}."), dim())];
    }
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut last_heading: Option<&str> = None;
    let old_tag = format!("- v{old_v}  ");
    let new_tag = format!("+ v{new_v}  ");
    let tag_w = old_tag.len().max(new_tag.len());
    let text_w = width.saturating_sub(tag_w).max(1);

    for change in changes {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        if !change.heading.is_empty() && last_heading != Some(change.heading.as_str()) {
            lines.push(Line::styled(cut(&change.heading, width), HOME_TEXT.bold()));
            last_heading = Some(change.heading.as_str());
        }
        for (text, tag, fg, bg) in [
            (&change.old, &old_tag, REMOVED_FG, REMOVED_BG),
            (&change.new, &new_tag, ADDED_FG, ADDED_BG),
        ] {
            let Some(text) = text else { continue };
            let mut first = true;
            for raw in text.lines() {
                for row in view::wrap(raw, text_w) {
                    let lead = if first {
                        first = false;
                        Span::styled(format!("{tag:<tag_w$}"), Style::new().fg(fg))
                    } else {
                        Span::raw(" ".repeat(tag_w))
                    };
                    let line = Line::from(vec![lead, Span::styled(row, HOME_TEXT)]);
                    lines.push(view::filled(line, width, bg));
                }
            }
        }
    }
    lines
}

// ------------------------------------------------------------ time formatting (no jiff dependency)

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn local_offset_secs() -> i64 {
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        let out = std::process::Command::new("date")
            .arg("+%z")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let sign = if out.starts_with('-') { -1 } else { 1 };
        let digits: i64 = out.trim_start_matches(['+', '-']).parse().unwrap_or(0);
        sign * ((digits / 100) * 3600 + (digits % 100) * 60)
    })
}

/// Gregorian (year, month 1..=12, day 1..=31) from days since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

fn when(at: i64, now: i64, offset: i64, clock: bool) -> String {
    if at <= 0 {
        return String::new();
    }
    let local_at = at + offset;
    let local_now = now + offset;
    let day = local_at.div_euclid(86_400);
    let today = local_now.div_euclid(86_400);
    if day >= today {
        if clock {
            let tod = local_at.rem_euclid(86_400);
            return format!("Today, {}:{:02}", tod / 3600, (tod % 3600) / 60);
        }
        let minutes = (now - at).max(0) / 60;
        return match minutes {
            0 => "just now".into(),
            1..60 => format!("{minutes} min ago"),
            _ => format!("{} hr ago", minutes / 60),
        };
    }
    let diff = today - day;
    if diff == 1 {
        return "Yesterday".into();
    }
    if diff <= 6 {
        const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
        return WEEKDAYS[(day + 3).rem_euclid(7) as usize].into();
    }
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (y, m, d) = civil_from_days(day);
    let (ty, _, _) = civil_from_days(today);
    let mon = MONTHS[(m.saturating_sub(1) as usize).min(11)];
    if y == ty {
        format!("{d} {mon}")
    } else {
        format!("{d} {mon} {y}")
    }
}
