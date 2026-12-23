//! Local projects and their checkouts. Only inspect the selected repository.
use super::{alone, compose::Composer, config_file, places, DefaultTerminal, Path, PathBuf};
use crate::view::{HOME_META, HOME_SELECTED, HOME_TEXT, home_key, home_path, middle, sidebar_field};
use mallee::{alone::project, removal};
use mallee::branch::{self, Names};
use ratatui::{
    crossterm::event::{self, Event, KeyCode as K, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind},
    layout::{Position, Rect}, style::{Style, Stylize}, text::{Line, Span}, widgets::Paragraph,
};

pub enum Start {
    Projects,
    Folder,
    Trees(Option<String>),
    Remove(String),
}

enum Prompt {
    Browse,
    Filter,
    Folder,
    Prefix(String),
    Branch(String, Names),
    Remove(Box<mallee::impact::Preview>),
    Forget(String),
}

pub fn destination(root: &str, branch: &str, place: Option<&str>, width: u16) -> String {
    let path = mallee::branch::destination_path(root, branch, place);
    if Line::from(path.as_str()).width() <= width as usize { return path; }
    format!("…/{}", path.rsplit('/').next().unwrap_or(&path))
}

/// Before the command that deletes a checkout with its ignored files.
const IN_TERMINAL: &str = ". In a terminal: ";

/// A note on one row: a command is there whole or not at all.
fn on_a_row(note: &str, width: usize) -> &str {
    if !note.contains(IN_TERMINAL) || Line::from(note).width() <= width { return note; }
    ["Has ignored files: mallee worktree preview …", "Has ignored files"].into_iter().find(|s| Line::from(*s).width() <= width).unwrap_or_default()
}

/// What is in a checkout that may be deleted, else why it stays. The Worktrees page asks here too.
pub(super) fn removable(root: &str, tree: &places::Worktree, here: &Path) -> Result<mallee::impact::Preview, String> {
    if tree.main || here.starts_with(&tree.path) {
        return Err("The main and current checkouts must stay".into());
    }
    let p = removal::preview(root, &tree.path)?;
    // (Repo::resolve refuses that already: here it is held once more, whatever finds the worktree)
    if !Path::new(&tree.path).canonicalize().is_ok_and(|asked| asked == Path::new(&p.path)) { return Err(format!("What is there is another worktree, {}", p.path)); }
    if p.blocked() { return Err(format!("Removal blocked · {}", p.problems().join(" · "))); }
    // (only the command line takes those with it, once they were looked at there)
    if p.ignored > 0 {
        // both in full: a short name in another project's folder can be another worktree
        let which = format!("{} {}", mallee::remote::quote(root), mallee::remote::quote(&p.path));
        return Err(format!("Removal blocked · {}{IN_TERMINAL}mallee worktree preview {which}, then mallee worktree remove {which} --confirm <stamp> --include-ignored", p.ignored_note()));
    }
    Ok(p)
}

/// A thread on the page: its row in the right column.
enum Row {
    Thread(String),
    /// the archived ones, folded or open, and how many
    Archived(bool, usize),
}

/// The threads shown for a project: pinned first, then by when they were last written to; then the archived
/// row, and the archived under it where it is open.
fn thread_rows(heads: &[mallee::types::ConversationHead], pinned: &[String], archived: &[String], open: bool) -> Vec<Row> {
    let mut live: Vec<&mallee::types::ConversationHead> = heads.iter().filter(|h| !archived.contains(&h.id)).collect();
    live.sort_by(|a, b| pinned.contains(&b.id).cmp(&pinned.contains(&a.id)).then(b.active.cmp(&a.active)));
    let mut rows: Vec<Row> = live.into_iter().map(|h| Row::Thread(h.id.clone())).collect();
    let gone: Vec<&mallee::types::ConversationHead> = heads.iter().filter(|h| archived.contains(&h.id)).collect();
    if !gone.is_empty() {
        rows.push(Row::Archived(open, gone.len()));
        if open { rows.extend(gone.into_iter().map(|h| Row::Thread(h.id.clone()))); }
    }
    rows
}

/// A project in a few words: what needs you, what runs, else how many threads and when it was last at work.
fn summary(heads: Option<&Vec<mallee::types::ConversationHead>>, archived: &[String]) -> String {
    let Some(heads) = heads else { return "…".into() };
    let live: Vec<_> = heads.iter().filter(|h| !archived.contains(&h.id)).collect();
    let running = live.iter().filter(|h| h.running).count();
    let last = live.iter().map(|h| h.active.as_str()).max().map(crate::view::age).unwrap_or_default();
    match (live.len(), running) {
        (0, _) => "no threads".into(),
        (n, 0) => format!("{n} thread{} · {last}", if n == 1 { "" } else { "s" }),
        (n, r) => format!("● {r} running · {n} thread{}", if n == 1 { "" } else { "s" }),
    }
}

/// Each project's threads, read off the keys: sent back as they come.
pub(super) fn load_heads(folders: Vec<String>, tx: std::sync::mpsc::Sender<(String, Vec<mallee::types::ConversationHead>)>) {
    std::thread::spawn(move || for f in folders {
        let heads = mallee::session::project_heads(&f);
        if tx.send((f, heads)).is_err() { return; }
    });
}

pub fn browse(terminal: &mut DefaultTerminal, here: &Path, start: Start, keys: &crate::keys::Keys, fill: Option<ratatui::style::Color>, gives_way: &mut dyn FnMut()) -> Result<Option<(PathBuf, Option<String>)>, String> {
    let file = config_file("projects");
    let current = project(here);
    let selected = if let Start::Trees(Some(path)) = &start { Path::new(path) } else { here };
    let mut root = if selected == here { current.clone() } else { project(selected) };
    let mut trees = !matches!(start, Start::Projects | Start::Folder);
    let mut folders = Vec::new();
    let mut list = Vec::new();
    let mut plain_folder = false;
    let mut focus = selected.to_string_lossy().into_owned();
    let mut refresh = true;
    let mut prompt = if matches!(start, Start::Folder) { Prompt::Folder } else { Prompt::Browse };
    let mut remove = if let Start::Remove(name) = start { Some(name) } else { None };
    let mut at = 0usize;
    let mut input = Composer::default();
    let mut filter = String::new();
    let mut note = String::new();
    // the page (Projects): each project's threads at the right, the keys there or on the projects
    let (heads_tx, heads_rx) = std::sync::mpsc::channel();
    let mut heads: std::collections::HashMap<String, Vec<mallee::types::ConversationHead>> = Default::default();
    let mut asked_heads = false;
    let (mut on_threads, mut tat, mut open_archived, mut wide) = (false, 0usize, false, false);
    let mut pinned = mallee::kept::ids("pinned");
    let mut archived = mallee::kept::ids("archived");
    let mut thread_hits: Vec<(Rect, usize)> = Vec::new();
    loop {
        if refresh {
            if trees {
                list = alone::worktrees(&root);
                plain_folder = list.is_empty();
                if plain_folder {
                    list.push(places::Worktree { name: "Folder".into(), path: root.clone(), main: true, ..Default::default() });
                }
                at = list.iter().position(|w| w.path == focus).unwrap_or(0);
                if let Some(name) = remove.take() {
                    at = list.iter().position(|w| w.name == name).ok_or_else(|| format!("No checkout called {name}"))?;
                    match removable(&root, &list[at], here) {
                        Ok(p) => prompt = Prompt::Remove(Box::new(p)),
                        Err(e) => note = e,
                    }
                }
            } else {
                folders = alone::projects(&file);
                if !folders.contains(&current) { folders.insert(0, current.clone()); }
                if !asked_heads {
                    asked_heads = true;
                    load_heads(folders.clone(), heads_tx.clone());
                }
                at = folders.iter().position(|p| p == &root).unwrap_or(0);
            }
            filter.clear();
            refresh = false;
        }
        let title = if trees { format!("Worktrees   /   {}", home_path(Path::new(&root))) } else { "Projects".into() };
        let mut rows = Vec::new();
        if trees {
            for w in &list {
                let status = if w.dirty { format!("{} changed", w.changed) } else { "clean".into() };
                let main = if w.main { "  main checkout" } else { "" };
                let agents = if w.windows.is_empty() { String::new() } else { format!("  ·  {}", w.windows.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")) };
                let label = w.label.as_ref().unwrap_or(&w.name).clone();
                let mut detail = String::new();
                if !plain_folder {
                    detail = format!("{status}{main}{agents}");
                    if w.ahead > 0 { detail += &format!("  ↑{}", w.ahead); }
                    if w.added + w.deleted > 0 { detail += &format!("  +{} -{}", w.added, w.deleted); }
                }
                rows.push((&w.path, label, w.branch.as_str(), detail));
            }
        } else {
            for p in &folders {
                let name = Path::new(p).file_name().unwrap_or_default().to_string_lossy();
                rows.push((p, name.into_owned(), "", summary(heads.get(p), &archived)));
            }
        }
        let q = filter.to_lowercase();
        let visible: Vec<_> = rows.iter().enumerate().filter(|(_, (path, label, branch, detail))|
            q.is_empty() || [label.as_str(), path.as_str(), branch, detail].iter().any(|s| s.to_lowercase().contains(&q))).collect();
        at = at.min(visible.len().saturating_sub(1));
        let selected = visible.get(at).map(|&(i, (path, ..))| (i, (*path).clone()));
        let editing = !matches!(prompt, Prompt::Browse);
        let mut buttons = Vec::new();
        let mut field = Rect::default();
        let mut first = 0;
        let mut count = 0;
        let mut choices = Rect::default();
        thread_hits.clear();
        terminal.draw(|f| {
            let area = f.area();
            let h = area.height;
            wide = !trees && area.width >= 90;
            if !wide { on_threads = false; }
            if let Some(bg) = fill { f.buffer_mut().set_style(area, Style::new().bg(bg)); }
            if h < 7 || area.width < 34 {
                f.render_widget(format!("Enlarge terminal · {}", keys.hint("ctrl-c", "close")), area);
                return;
            }
            let line = |y| Rect::new(2, y, area.width - 4, 1);
            let top = if h >= 11 { 3 } else { 1 };
            count = (h - top - 4) as usize;
            first = at.saturating_sub(count.saturating_sub(1));
            let left = if wide { (area.width * 2 / 5).clamp(36, 56) } else { area.width };
            let title = if trees && Line::raw(&title).width() + 12 > left as usize {
                format!("Worktrees / {}", Path::new(&root).file_name().unwrap_or_default().to_string_lossy())
            } else { title };
            let mut head = Line::styled(title, if on_threads { HOME_META } else { HOME_TEXT.bold() });
            head.push_span(Span::styled(format!("   ·  {}", visible.len()), HOME_META));
            f.render_widget(head, Rect::new(2, 0, left - 4, 1));
            if top > 1 {
                let search = Rect::new(2, 1, left - 4, 1);
                if matches!(prompt, Prompt::Filter) {
                    f.render_widget(Line::styled("Find", home_key()), search);
                    field = Rect::new(7, 1, left - 9, 1);
                    input.draw_field(f, field);
                } else if !editing {
                    let find = keys.worktrees.hint(keys, K::Char('/'), "find");
                    let label = if filter.is_empty() { find } else { format!("{find}   {filter}") };
                    f.render_widget(Line::styled(label, home_key()), search);
                    buttons.push((search, K::Char('/')));
                }
            }
            choices = Rect::new(1, top, left - 2, count as u16);
            let available = choices.width as usize - 6;
            let col = rows.iter().map(|(_, name, ..)| Line::raw(name).width()).max().unwrap_or(0)
                .min(if trees { available / 3 } else { available / 2 });
            let branch_w = rows.iter().map(|(_, _, branch, _)| Line::raw(*branch).width()).max().unwrap_or(0)
                .min(available.saturating_sub(col + 12));
            for (j, (_, (path, label, branch, detail))) in visible.iter().enumerate().skip(first).take(count) {
                let active = if trees { Path::new(path) == here } else { *path == &current };
                let focused = j == at && !on_threads;
                let mut row = Line::from(vec![
                    Span::styled(if j == at { "› " } else { "  " }, home_key().bold()),
                    Span::styled(if active { "● " } else { "  " }, home_key()),
                    Span::styled(sidebar_field(&middle(label, col), col), if j == at { HOME_TEXT.bold() } else { HOME_TEXT }),
                ]);
                if branch_w > 0 {
                    let branch = sidebar_field(&middle(branch, branch_w), branch_w);
                    row.push_span(Span::styled(format!("   {branch}"), HOME_META));
                }
                let room = (choices.width as usize).saturating_sub(row.width() + 2);
                let info = if !trees && !wide { middle(&home_path(Path::new(path)), room) }
                    else if trees && area.width < 66 { detail.split("  ").next().unwrap_or_default().into() }
                    else { middle(detail, room) };
                row.push_span(Span::styled(format!("  {info}"), HOME_META));
                let rect = Rect::new(choices.x, top + (j - first) as u16, choices.width, 1);
                f.render_widget(if focused { row.bg(HOME_SELECTED) } else { row }, rect);
            }
            if visible.is_empty() {
                f.render_widget(Line::styled(" No matches", HOME_META), choices);
            }
            // The right column has its own cursor and mouse targets.
            if wide && let Some((_, p)) = &selected {
                let x = left + 1;
                let w = area.width.saturating_sub(x + 1);
                for y in 0..h - 4 { f.render_widget(Line::from("│").dark_gray(), Rect::new(left, y, 1, 1)); }
                let name = Path::new(p).file_name().unwrap_or_default().to_string_lossy().into_owned();
                let hs = heads.get(p);
                let trows = hs.map(|hs| thread_rows(hs, &pinned, &archived, open_archived)).unwrap_or_default();
                let head = match hs {
                    None => format!("  Threads · {name}   loading…"),
                    Some(_) => format!("  Threads · {name}   {}", trows.iter().filter(|r| matches!(r, Row::Thread(_))).count()),
                };
                f.render_widget(Line::styled(head, if on_threads { HOME_TEXT.bold() } else { HOME_META }), Rect::new(x, 0, w, 1));
                if top > 1 && !editing {
                    let dest = if on_threads { "projects" } else { "threads" };
                    let hint = Line::styled(keys.hint("tab", dest), home_key());
                    let rect = Rect::new(x + 2, 1, hint.width() as u16, 1);
                    f.render_widget(hint, rect);
                    buttons.push((rect, K::Tab));
                }
                let room = count;
                let tfirst = tat.saturating_sub(room.saturating_sub(1));
                for (k, r) in trows.iter().enumerate().skip(tfirst).take(room) {
                    let y = top + (k - tfirst) as u16;
                    let on = on_threads && k == tat;
                    let line = match r {
                        Row::Thread(id) => {
                            let Some(h) = hs.and_then(|hs| hs.iter().find(|h| h.id == *id)) else { continue };
                            let status = if h.running { "run".to_string() } else { crate::view::age(&h.active) };
                            let pin = if pinned.contains(id) { "▴ " } else { "  " };
                            let n = (w as usize).saturating_sub(12);
                            Line::from(vec![
                                Span::styled(if on { "› " } else { pin }, home_key()),
                                crate::view::agent_mark(&h.agent),
                                Span::raw(" "),
                                Span::styled(sidebar_field(h.title(), n), if archived.contains(id) { HOME_META } else { HOME_TEXT }),
                                Span::styled(format!(" {status:>4}"), if h.running { home_key() } else { HOME_META }),
                            ])
                        }
                        Row::Archived(open, n) => Line::styled(format!("{} Archived ({n})", if *open { "▾" } else { "▸" }), HOME_META),
                    };
                    let rect = Rect::new(x + 1, y, w.saturating_sub(1), 1);
                    f.render_widget(if on { line.bg(HOME_SELECTED) } else { line }, rect);
                    thread_hits.push((rect, k));
                }
                if hs.is_some_and(|_| trows.is_empty()) {
                    f.render_widget(Line::styled("  No threads yet", HOME_META), Rect::new(x, top, w, 1));
                }
            }
            if let Prompt::Branch(_, names) = &prompt {
                let dest = destination(&root, &input.text, names.place.as_deref(), area.width.saturating_sub(7));
                f.render_widget(Paragraph::new(format!("Folder {dest}")), line(h - 4));
                if note.is_empty() && !names.prefix.is_empty() {
                    let name = names.worktree(input.text.trim());
                    f.render_widget(Paragraph::new(format!("Branch {name}")).cyan(), line(h - 3));
                }
            } else if let Prompt::Prefix(dir) = &prompt {
                let project = dir.rsplit('/').next().unwrap_or(dir);
                let example = branch::new_name(input.text.trim(), "fix/login");
                f.render_widget(Paragraph::new(format!("{project} · {example}")).cyan(), line(h - 4));
            } else if let Some((_, path)) = &selected {
                let row = line(h - 4);
                f.render_widget(Line::styled(middle(&home_path(Path::new(path)), row.width as usize), HOME_META), row);
            }
            if !note.is_empty() {
                let row = line(h - 3);
                f.render_widget(Paragraph::new(on_a_row(&note, row.width as usize)).yellow(), row);
            }
            let mut x = 2;
            let mut y = h - 2;
            let mut button = |key, action: &str| {
                let label = if editing {
                    match key {
                        K::Enter => keys.hint("enter", action),
                        K::Esc => keys.hint("esc", action),
                        _ => action.to_string(),
                    }
                } else if on_threads {
                    match key {
                        K::Enter => keys.hint("enter", action),
                        K::Tab => keys.hint("tab", action),
                        K::Esc => keys.hint("esc", action),
                        K::Char(c) => keys.hint(&c.to_string(), action),
                        _ => action.into(),
                    }
                } else if key == K::Tab { keys.hint("tab", action) } else { keys.worktrees.hint(keys, key, action) };
                let width = Line::from(label.as_str()).width() as u16;
                if x + width > area.width && !editing { y += 1; x = 2; }
                if y >= h || x + width > area.width { return; }
                let rect = Rect::new(x, y, width, 1);
                let key_label = label.strip_suffix(action).unwrap_or_default().to_owned();
                f.render_widget(Line::from(vec![Span::styled(key_label, home_key().bold()), Span::styled(action, HOME_META)]), rect);
                buttons.push((rect, key));
                x += width + 2;
            };
            if editing {
                let (heading, enter) = match &prompt {
                    Prompt::Filter => ("Find".into(), "accept"),
                    Prompt::Folder => ("Open folder".into(), "open"),
                    Prompt::Prefix(_) => ("Branch prefix · empty clears".into(), "save"),
                    Prompt::Branch(base, _) => (format!("New branch from {base}"), "create"),
                    Prompt::Remove(p) => (format!("type remove · {} · {}", p.name, if p.branch.is_some() { "branch stays" } else { "detached HEAD" }), "remove"),
                    Prompt::Forget(_) => ("type forget · recent projects only".into(), "forget"),
                    Prompt::Browse => unreachable!(),
                };
                button(K::Enter, enter);
                button(K::Esc, "cancel");
                if matches!(prompt, Prompt::Prefix(_)) { button(K::Null, "Clear"); }
                if matches!(prompt, Prompt::Filter) && top > 1 { return; }
                f.render_widget(Paragraph::new(heading).bold(), Rect::new(x, y, area.width.saturating_sub(x), 1));
                field = line(h - 1);
                input.draw_field(f, field);
            } else {
                let narrow = area.width < 76;
                if on_threads {
                    button(K::Enter, "open");
                    button(K::Char('a'), "archive");
                    button(K::Char('p'), "pin");
                    if top == 1 { button(K::Tab, "projects"); }
                    button(K::Esc, "back");
                    return;
                }
                button(K::Enter, if trees { "open" } else if narrow { "trees" } else { "worktrees" });
                if wide && top == 1 { button(K::Tab, "threads"); }
                if !trees { button(K::Char('a'), "add"); }
                if trees && !plain_folder { button(K::Char('n'), if narrow { "new" } else { "new worktree" }); }
                if !trees || !plain_folder { button(K::Char('p'), "prefix"); }
                if !trees { button(K::Char('f'), "forget"); }
                if trees && !plain_folder { button(K::Char('d'), "remove"); }
                if top == 1 { button(K::Char('/'), "find"); }
                button(K::Char('r'), "refresh");
                button(K::Esc, if !filter.is_empty() { "clear" } else if trees { "back" } else { "close" });
                if top == 1 && !filter.is_empty() && y == h - 2 { f.render_widget(Paragraph::new(format!("Filter: {filter}")), line(h - 1)); }
            }
            crate::view::lit(f.buffer_mut());
        }).map_err(|e| e.to_string())?;
        // threads arriving redraw the page; keys and the mouse are waited for meanwhile
        let mut came = false;
        while let Ok((f, hs)) = heads_rx.try_recv() { heads.insert(f, hs); came = true; }
        // ends mallee where no one is left to see the page, which else stays as it is
        if !(editing && !input.text.trim().is_empty()) { gives_way(); }
        if !event::poll(if came { crate::NOW } else { std::time::Duration::from_millis(150) }).map_err(|e| e.to_string())? { continue; }
        let key = match event::read().map_err(|e| e.to_string())? {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                let Some(k) = keys.map(k) else { continue };
                if k.modifiers.contains(KeyModifiers::CONTROL) {
                    match k.code {
                        K::Char('c') => return Ok(None),
                        K::Char('u') if editing => input.clear(),
                        K::Char('w') if editing => input.kill_word(),
                        _ => continue,
                    }
                    K::Null
                } else if editing || wide && !trees && (k.code == K::Tab || (on_threads && matches!(k.code, K::Left | K::Up | K::Down | K::Enter | K::Esc | K::Home | K::End | K::Char('a' | 'p'))) || (!on_threads && k.code == K::Right)) {
                    k.code
                } else if (k.modifiers - KeyModifiers::SHIFT).is_empty() {
                    let Some(action) = keys.worktrees.action(k.code) else { continue };
                    action
                } else {
                    continue;
                }
            }
            Event::FocusLost => { mallee::attention::looked(false); continue; }
            Event::FocusGained => { mallee::attention::looked(true); continue; }
            Event::Paste(s) if editing => {
                let s = s.trim_end_matches(['\n', '\r']);
                if s.chars().any(char::is_control) { note = "Paste a single line".into(); continue; }
                if matches!(prompt, Prompt::Branch(..)) { input.insert(&s.replace(' ', "-")); }
                else { input.insert(s); }
                K::Null
            }
            // a thread clicked: picked, and opened by a second click
            Event::Mouse(m) if !editing && m.kind == MouseEventKind::Down(MouseButton::Left)
                && let Some(&(_, k)) = thread_hits.iter().find(|(r, _)| r.contains(ratatui::layout::Position::new(m.column, m.row))) =>
            {
                if on_threads && k == tat { K::Enter } else { on_threads = true; tat = k; continue; }
            }
            Event::Mouse(m) => match m.kind {
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if !editing => {
                    if wide {
                        let pos = Position::new(m.column, m.row);
                        if choices.contains(pos) { on_threads = false; }
                        else if thread_hits.iter().any(|(rect, _)| rect.contains(pos)) { on_threads = true; }
                        else { continue; }
                    }
                    if m.kind == MouseEventKind::ScrollDown { K::Down } else { K::Up }
                }
                MouseEventKind::Down(MouseButton::Left) if !editing && choices.contains(Position::new(m.column, m.row)) => {
                    let index = first + (m.row - choices.y) as usize;
                    if index >= visible.len() { continue; }
                    if on_threads || index != at { on_threads = false; at = index; tat = 0; continue; }
                    K::Enter
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    let pos = ratatui::layout::Position::new(m.column, m.row);
                    if field.contains(pos) {
                        input.field_click(field.width, m.column - field.x, true);
                        continue;
                    }
                    let Some((_, key)) = buttons.iter().find(|(area, _)| area.contains(pos)) else { continue };
                    if *key == K::Null { input.clear(); }
                    *key
                }
                _ => continue,
            },
            _ => continue,
        };
        if count == 0 { continue; }
        note.clear();
        if editing {
            match key {
                K::Down | K::Up if matches!(prompt, Prompt::Filter) => {
                    at = if key == K::Down { at + 1 } else { at.saturating_sub(1) };
                    continue;
                }
                K::Esc => if matches!(prompt, Prompt::Filter) { filter.clear(); at = selected.map_or(0, |(i, _)| i); },
                K::Enter => {
                    let text = input.text.trim();
                    let action = match &prompt {
                        Prompt::Folder if !text.is_empty() => {
                            match here.join(alone::home_dir(text)).canonicalize() {
                                Ok(path) if path.is_dir() && path.to_str().is_some() => return Ok(Some((path, None))),
                                _ => Err("Enter an existing folder".to_string()),
                            }
                        }
                        Prompt::Prefix(dir) => branch::set_prefix(Path::new(dir), text).map(|_| {
                            if text.is_empty() { "Branch prefix cleared".into() } else { format!("New branches use {text}") }
                        }),
                        Prompt::Branch(base, names) if !text.is_empty() => {
                            alone::run(&["new".into(), root.clone(), text.into(), base.clone()]).map(|path| {
                                focus = path;
                                refresh = true;
                                format!("Created {} · {}", names.worktree(text), keys.worktrees.hint(keys, K::Enter, "to open"))
                            })
                        }
                        Prompt::Remove(p) if text == "remove" => {
                            refresh = true;
                            removal::remove(&root, &p.path, Some(&p.stamp), false)
                        }
                        Prompt::Forget(path) if text == "forget" => {
                            refresh = true;
                            std::fs::read_to_string(&file).and_then(|all| {
                                let keep: String = all.lines().filter(|p| p != path).map(|p| format!("{p}\n")).collect();
                                std::fs::write(&file, keep)
                            }).map(|_| "Folder kept on disk".into()).map_err(|e| e.to_string())
                        }
                        Prompt::Filter => Ok(String::new()),
                        _ => Err(format!("Complete the prompt · {}", keys.hint("esc", "cancel"))),
                    };
                    match action {
                        Ok(msg) => note = msg,
                        Err(e) => { note = e; if !refresh { continue; } }
                    }
                }
                _ => {
                    input.field_key(if matches!(prompt, Prompt::Branch(..)) && key == K::Char(' ') { K::Char('-') } else { key });
                    if matches!(prompt, Prompt::Filter) { filter.clone_from(&input.text); at = 0; }
                    continue;
                }
            }
            prompt = Prompt::Browse;
            input.clear();
            continue;
        }
        if key == K::Char('/') { on_threads = false; }
        // the page's threads have the keys
        if wide && !trees && (on_threads || matches!(key, K::Tab | K::Right)) {
            let Some((_, p)) = selected.clone() else { continue };
            let trows = heads.get(&p).map(|hs| thread_rows(hs, &pinned, &archived, open_archived)).unwrap_or_default();
            match key {
                K::Tab | K::Right if !on_threads => { if !trows.is_empty() { on_threads = true; tat = 0; } else { note = "No threads here yet".into(); } }
                K::Tab | K::Left | K::Esc => on_threads = false,
                K::Up => tat = tat.saturating_sub(1),
                K::Down => tat = (tat + 1).min(trows.len().saturating_sub(1)),
                K::PageUp => tat = tat.saturating_sub(count),
                K::PageDown => tat = (tat + count).min(trows.len().saturating_sub(1)),
                K::Home => tat = 0,
                K::End => tat = trows.len().saturating_sub(1),
                _ => match trows.get(tat) {
                    Some(Row::Archived(..)) if matches!(key, K::Enter) => open_archived = !open_archived,
                    Some(Row::Thread(id)) => {
                        let id = id.clone();
                        let h = heads.get(&p).and_then(|hs| hs.iter().find(|h| h.id == id)).cloned();
                        match key {
                            K::Enter => match h {
                                Some(h) if h.gone || !Path::new(&h.cwd).is_dir() => note = "Its folder is gone".into(),
                                Some(h) => return Ok(Some((PathBuf::from(h.cwd), Some(id)))),
                                None => {}
                            },
                            K::Char(c @ ('a' | 'p')) => {
                                let (list, name) = if c == 'a' { (&mut archived, "archived") } else { (&mut pinned, "pinned") };
                                let was = list.contains(&id);
                                note = match mallee::kept::set(name, &id, !was).map(|kept| *list = kept) {
                                    Ok(()) => match (c, was) { ('a', false) => "Archived · Enter on Archived shows it", ('a', true) => "Back from the archive", (_, false) => "Pinned", _ => "Unpinned" }.into(),
                                    Err(e) => e,
                                };
                                let n = thread_rows(heads.get(&p).map_or(&[][..], |v| v.as_slice()), &pinned, &archived, open_archived).len();
                                tat = tat.min(n.saturating_sub(1));
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                },
            }
            continue;
        }
        match key {
            K::Home => at = 0,
            K::End => at = visible.len().saturating_sub(1),
            K::PageUp => at = at.saturating_sub(count),
            K::PageDown => at += count,
            K::Down => { at += 1; tat = 0; }
            K::Up => { at = at.saturating_sub(1); tat = 0; }
            K::Esc if !filter.is_empty() => { filter.clear(); at = selected.map_or(0, |(i, _)| i); }
            K::Esc if trees => { trees = false; refresh = true; }
            K::Esc | K::Char('q') => return Ok(None),
            K::Char('/') => { prompt = Prompt::Filter; input.set(&filter); }
            K::Char('a') if !trees => prompt = Prompt::Folder,
            K::Char('r') => {
                if let Some((_, path)) = selected { if trees { focus = path; } else { root = path; } }
                refresh = true;
            }
            _ => {
                let Some((i, path)) = selected else { continue };
                match key {
                    K::Enter if trees => return Ok(Some((path.into(), None))),
                    K::Enter => { root = path; trees = true; refresh = true; }
                    K::Char('f') if !trees && path != current => prompt = Prompt::Forget(path),
                    K::Char('f') if !trees => note = "Switch away before forgetting this project".into(),
                    K::Char('p') => match mallee_branches::Repo::open(Path::new(&path)) {
                        Ok(repo) => {
                            input.set(repo.config.prefix.as_deref().unwrap_or_default());
                            prompt = Prompt::Prefix(repo.root.to_string_lossy().into_owned());
                        }
                        Err(e) => note = e,
                    },
                    K::Char('n') if trees && !plain_folder => {
                        if list[i].branch.is_empty() { note = "Select a named branch as the base".into(); }
                        else {
                            match mallee_branches::Repo::open(Path::new(&root)).and_then(|r| Names::load(&r)) {
                                Ok(names) => prompt = Prompt::Branch(list[i].branch.clone(), names),
                                Err(e) => note = e,
                            }
                        }
                    }
                    K::Char('d') if trees && !plain_folder => match removable(&root, &list[i], here) {
                        Ok(p) => prompt = Prompt::Remove(Box::new(p)),
                        Err(e) => note = e,
                    },
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn the_page_lists_pinned_threads_first_then_the_latest_and_the_archived_folded_under_them() {
    let h = |id: &str, active: &str| mallee::types::ConversationHead { id: id.into(), active: active.into(), ..Default::default() };
    let heads = [h("old", "2026-12-01T00:00:00Z"), h("new", "2026-12-17T00:00:00Z"), h("pin", "2026-11-01T00:00:00Z"), h("gone", "2026-12-16T00:00:00Z")];
    let ids = |rows: Vec<Row>| rows.into_iter().map(|r| match r { Row::Thread(id) => id, Row::Archived(open, n) => format!("archived {open} {n}") }).collect::<Vec<_>>();
    let (pinned, archived) = (vec!["pin".to_string()], vec!["gone".to_string()]);
    assert_eq!(ids(thread_rows(&heads, &pinned, &archived, false)), ["pin", "new", "old", "archived false 1"]);
    assert_eq!(ids(thread_rows(&heads, &pinned, &archived, true)), ["pin", "new", "old", "archived true 1", "gone"]);
}

#[test]
fn a_command_stands_whole_in_a_row_or_not_at_all() {
    let note = format!("Removal blocked · .env{IN_TERMINAL}mallee worktree preview '/a' '/a.b', then the rest");
    assert_eq!(on_a_row(&note, 200), note);
    assert_eq!(on_a_row(&note, 60), "Has ignored files: mallee worktree preview …");
    assert_eq!(on_a_row(&note, 30), "Has ignored files");
    // any other note is cut as before
    assert_eq!(on_a_row("Removal blocked · 1 untracked file", 10), "Removal blocked · 1 untracked file");
}
