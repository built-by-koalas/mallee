use super::*;
use crate::compose::Composer;
use mallee::{
    api::{
        ThreadKey,
        documents::{Design, Note, Summary},
        story::About,
    },
    design::sketch::{self, Sketch},
};
use std::time::Instant;

pub(super) fn handles(tab: &Tab) -> bool {
    matches!(tab, Tab::Design { .. } | Tab::Note { .. } | Tab::Page { page: Page::Docs | Page::Notes | Page::Designs })
}
pub(super) enum Body {
    List(Vec<Summary>),
    Text(String),
    Drawing(Vec<Sketch>),
}
pub(super) struct Document {
    name: String,
    latest: i64,
    version: i64,
    by: String,
    body: Body,
}
pub(super) type Pages = std::collections::HashMap<Tab, Result<Document, String>>;
pub(super) fn read(
    backend: &mut Backend,
    root: &str,
    panes: &Panes,
    thread: Option<&ThreadKey>,
    pin: Option<&(Tab, i64)>,
) -> Pages {
    if !panes.right_open {
        return Pages::new();
    }
    panes
        .right
        .panes
        .iter()
        .filter_map(|p| p.tabs.get(p.current as usize))
        .filter(|t| handles(t))
        .map(|tab| {
            let result = (|| {
                let (name, design) = match tab {
                    Tab::Page { page } => {
                        let Reply::Documents(mut items) =
                            backend.execute(Command::Documents { checkout: root.into(), thread: thread.cloned() })?
                        else {
                            return Err("Expected documents".into());
                        };
                        items.retain(|s| {
                            matches!((page, s.kind), (Page::Docs, _) | (Page::Notes, Kind::Note) | (Page::Designs, Kind::Design))
                        });
                        return Ok(Document {
                            name: root.rsplit('/').next().unwrap_or(root).into(),
                            latest: 0,
                            version: 0,
                            by: String::new(),
                            body: Body::List(items),
                        });
                    }
                    Tab::Design { name } => (name, true),
                    Tab::Note { name } => (name, false),
                    _ => unreachable!(),
                };
                let slug = name.clone();
                let command = if design {
                    Command::Design { action: Design::Read { slug } }
                } else {
                    Command::Note { mine: false, action: Note::Read { slug, peek: true } }
                };
                let Reply::Document(mut reply) = backend.execute(command)? else {
                    return Err("Expected document".into());
                };
                let mut data = reply[if design { "design" } else { "note" }].take();
                let latest = data["version"].as_i64().ok_or("Missing version")?;
                let version = pin.filter(|(t, _)| t == tab).map_or(latest, |(_, v)| *v);
                if version != latest {
                    let slug = name.clone();
                    let command = if design {
                        Command::Design { action: Design::Version { slug, version } }
                    } else {
                        Command::Note { mine: false, action: Note::Version { slug, version } }
                    };
                    let Reply::Document(old) = backend.execute(command)? else {
                        return Err("Expected revision".into());
                    };
                    data = old;
                }
                let body = if design {
                    Body::Drawing(sketch::read(data["html"].as_str().ok_or("Missing design")?)?)
                } else {
                    Body::Text(data["body"].as_str().ok_or("Missing note")?.into())
                };
                Ok(Document { name: name.clone(), body, latest, version, by: data["by"].as_str().unwrap_or_default().into() })
            })();
            (tab.clone(), result)
        })
        .collect()
}
#[derive(Default)]
pub(super) struct Local {
    tab: Option<Tab>,
    frame: usize,
    row: usize,
    pub(super) selected: bool,
    edit: Option<Edit>,
    writing: Option<mpsc::Receiver<Result<Reply, String>>>,
    error: String,
}
struct Edit {
    input: Composer,
    base: i64,
    original: String,
    changed: Option<Instant>,
    compare: bool,
    finish: bool,
    sent: String,
}
impl Local {
    pub(super) fn update(&mut self, data: &Snapshot) {
        let tab = current(&data.panes.right).filter(|t| data.panes.right_open && handles(t));
        if self.tab.as_ref() != tab && !self.editing() {
            *self = Self { tab: tab.cloned(), ..Default::default() };
        }
    }
    pub(super) fn editing(&self) -> bool {
        self.edit.is_some() || self.writing.is_some()
    }
    fn part<'a>(&self, drawings: &'a [Sketch]) -> Option<&'a sketch::Part> {
        drawings.get(self.frame)?.parts.get(self.row)
    }
    fn about(&self, d: &Document) -> Option<(About, String)> {
        let name = d.name.clone();
        Some(match &d.body {
            Body::List(_) => return None,
            Body::Text(body) => {
                let line = self.row + 1;
                if line > body.split('\n').count() {
                    return None;
                }
                (About::Note { name, line: line.try_into().ok()? }, format!("{}, line {line}", d.name))
            }
            Body::Drawing(frames) => {
                let p = self.part(frames)?;
                let frame = &frames[self.frame].frame.name;
                let label = format!("{}, {frame}", p.title);
                let mark = serde_json::json!({"frame":frame,"path":p.path,"tags":p.tags,"label":label}).to_string();
                (About::Design { name, version: d.version, mark }, label)
            }
        })
    }
    fn save(&mut self, d: &Document, keep: bool) -> Option<Command> {
        let e = self.edit.as_mut()?;
        if self.writing.is_some() || (!keep && d.latest != e.base) {
            return None;
        }
        let slug = d.name.clone();
        let base = if keep { d.latest } else { e.base };
        let command = match &d.body {
            Body::Text(body) => {
                let mut lines = if keep { &e.original } else { body }.split('\n').collect::<Vec<_>>();
                *lines.get_mut(self.row)? = &e.input.text;
                Command::Note {
                    mine: false,
                    action: Note::Write { slug, base, body: lines.join("\n"), title: None, links: None, summary: None },
                }
            }
            Body::Drawing(frames) => {
                let f = frames.get(self.frame)?;
                let p = f.parts.get(self.row)?;
                if !p.editable || e.input.text.trim().is_empty() {
                    self.error = "Choose a text element and enter words.".into();
                    return None;
                }
                Command::Design {
                    action: Design::Text {
                        slug,
                        base,
                        frame: f.frame.name.clone(),
                        path: p.path.clone(),
                        tags: p.tags.clone(),
                        seen: p.text.clone(),
                        text: e.input.text.clone(),
                    },
                }
            }
            _ => return None,
        };
        e.sent = e.input.text.clone();
        e.changed = None;
        self.error.clear();
        Some(command)
    }
}
fn active(data: &Snapshot) -> Option<&Document> {
    data.panes.right_open.then_some(())?;
    data.documents.get(current(&data.panes.right)?)?.as_ref().ok()
}
impl App {
    pub(crate) fn document_about(&self) -> Option<About> {
        if !self.uses_frame() || !self.frame.docs.selected || self.frame.docs.editing() {
            return None;
        }
        let data = self.frame.data.as_ref()?;
        if !matches!(current(&data.panes.left),Some(Tab::Thread(t)) if Some(t)==self.frame.observed_thread.as_ref()) {
            return None;
        }
        self.frame.docs.about(active(data)?).map(|a| a.0)
    }
    fn document_write(&mut self, command: Command) {
        let (tx, rx) = mpsc::channel();
        self.frame.docs.writing = Some(rx);
        self.request_frame(Request::Execute(Box::new(command), tx));
    }
    pub(super) fn document_tick(&mut self) {
        let Some(snapshot) = self.frame.data.as_ref() else {
            return;
        };
        let local = &mut self.frame.docs;
        if let Some(rx) = &local.writing {
            let reply = match rx.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("The workspace disconnected. Check the saved version.".into()),
            };
            local.writing = None;
            match reply {
                Ok(Reply::Document(saved)) => {
                    local.error.clear();
                    if let Some(e) = local.edit.as_mut() {
                        if e.finish && e.sent == e.input.text {
                            local.edit = None
                        } else if let Some(version) = saved["version"].as_i64() {
                            e.base = version;
                            if let Some(s) = saved["body"].as_str() {
                                e.original = s.into()
                            }
                        }
                    } else {
                        self.request_frame(Request::Revision(None))
                    }
                }
                Err(error) => local.error = error,
                _ => local.error = "Unexpected document reply".into(),
            }
            self.session.dirty = true;
            return;
        }
        let Some(d) = active(snapshot) else { return };
        if local.tab.as_ref() != current(&snapshot.panes.right) {
            return;
        }
        if matches!(d.body, Body::Text(_))
            && local.edit.as_ref().and_then(|e| e.changed).is_some_and(|t| t.elapsed() >= Duration::from_millis(500))
            && let Some(cmd) = local.save(d, false)
        {
            self.document_write(cmd)
        }
    }
    pub(crate) fn document_paste(&mut self, text: &str) -> bool {
        if !self.uses_frame() || !self.frame.right {
            return false;
        }
        let Some(e) = self.frame.docs.edit.as_mut() else {
            return false;
        };
        e.input.insert(text);
        e.changed = Some(Instant::now());
        self.session.dirty = true;
        true
    }
    pub(super) fn frame_doc_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        use ratatui::crossterm::event::KeyModifiers as Mods;
        if !self.frame.right || !(key.modifiers - Mods::SHIFT).is_empty() {
            return false;
        }
        let Some(data) = self.frame.data.as_ref() else {
            return false;
        };
        let Some(d) = active(data) else { return false };
        let l = &mut self.frame.docs;
        if l.tab.as_ref() != current(&data.panes.right) {
            return false;
        }
        self.session.dirty = true;
        if let Some(e) = l.edit.as_mut() {
            if l.writing.is_some() && e.finish {
                return true;
            }
            if e.base < d.latest && l.writing.is_none() {
                match key.code {
                    Char('s') => e.compare = !e.compare,
                    Char('t') => {
                        l.edit = None;
                        l.error.clear()
                    }
                    Char('k') if matches!(d.body, Body::Text(_)) => {
                        e.finish = true;
                        if let Some(cmd) = l.save(d, true) {
                            self.document_write(cmd)
                        }
                    }
                    _ => {}
                }
                return true;
            }
            match key.code {
                Esc if l.writing.is_none() => {
                    l.edit = None;
                    l.error.clear()
                }
                Enter => {
                    if e.changed.is_none() && l.error.is_empty() && l.writing.is_none() {
                        l.edit = None
                    } else {
                        e.finish = true;
                        if let Some(cmd) = l.save(d, false) {
                            self.document_write(cmd)
                        }
                    }
                }
                code => {
                    let before = e.input.text.clone();
                    e.input.field_key(code);
                    if e.input.text != before {
                        e.changed = Some(Instant::now());
                        e.finish = false
                    }
                }
            }
            return true;
        }
        if l.writing.is_some() {
            return true;
        }
        let slug = d.name.clone();
        let count = match &d.body {
            Body::List(items) => items.len(),
            Body::Text(text) => text.split('\n').count(),
            Body::Drawing(frames) => frames.get(l.frame).map_or(0, |f| f.parts.len()),
        };
        match key.code {
            Up | Down => {
                l.row = l.row.saturating_add_signed(if key.code == Up { -1 } else { 1 }).min(count.saturating_sub(1));
                l.selected = true;
            }
            Left | Right if matches!(d.body, Body::Drawing(_)) => {
                let Body::Drawing(frames) = &d.body else { unreachable!() };
                l.frame =
                    l.frame.saturating_add_signed(if key.code == Left { -1 } else { 1 }).min(frames.len().saturating_sub(1));
                l.row = 0;
                l.selected = true;
            }
            Enter => {
                if let Body::List(list) = &d.body {
                    if let Some(item) = list.get(l.row) {
                        let name = item.name.clone();
                        self.frame_choose(Target::Open(if item.kind == Kind::Note {
                            super::Tab::Note { name }
                        } else {
                            super::Tab::Design { name }
                        }))
                    }
                } else {
                    l.selected = true;
                    self.frame.right = false
                }
            }
            PageUp | PageDown if d.latest > 0 => {
                let next = (d.version + if key.code == PageUp { -1 } else { 1 }).clamp(1, d.latest);
                let pin = l.tab.clone().filter(|_| next < d.latest).map(|t| (t, next));
                self.request_frame(Request::Revision(pin));
            }
            Char('u') if d.version < d.latest => {
                let (base, version) = (d.latest, d.version);
                self.document_write(if matches!(d.body, Body::Text(_)) {
                    Command::Note { mine: false, action: Note::Revert { slug, base, version } }
                } else {
                    Command::Design { action: Design::Revert { slug, base, version } }
                });
            }
            Char('e') if d.version == d.latest => {
                let (text, original) = match &d.body {
                    Body::Text(s) => (s.split('\n').nth(l.row), s.clone()),
                    Body::Drawing(frames) => (l.part(frames).filter(|p| p.editable).map(|p| p.text.as_str()), String::new()),
                    _ => return true,
                };
                if let Some(text) = text {
                    l.error.clear();
                    let mut input = Composer::default();
                    input.set(text);
                    l.selected = true;
                    l.edit = Some(Edit {
                        input,
                        base: d.version,
                        original,
                        changed: None,
                        compare: false,
                        finish: false,
                        sent: String::new(),
                    });
                } else {
                    l.error = "Choose a text element to edit.".into()
                }
            }
            Char('b') if matches!(d.body, Body::Drawing(_)) => {
                let about = About::Design { name: slug, version: d.version, mark: String::new() };
                self.send_document(about);
            }
            Char('o') if matches!(d.body, Body::Drawing(_)) => self.open_design_browser(slug),
            Char('o') if d.latest > 0 => self.open_in_browser(),
            Esc => {
                l.selected = false;
                self.frame.right = false
            }
            Char(_) => return true,
            _ => return false,
        }
        true
    }
}
impl App {
    pub(super) fn frame_doc_click(&mut self, at: Option<(usize, usize)>, key: Option<KeyCode>) {
        self.frame.right = true;
        if let Some((frame, row)) = at {
            if self.frame.docs.edit.is_some() {
                return;
            }
            self.frame.docs.frame = frame;
            self.frame.docs.row = row;
            self.frame.docs.selected = true;
        }
        if let Some(code) = key {
            self.frame_doc_key(KeyEvent::from(code));
        }
    }
}
pub(super) fn compact(app: &mut App, f: &mut Frame, r: Rect) {
    let y = r.bottom() - 2;
    if app.frame.docs.selected {
        caption(app, f, Rect::new(r.x, r.y, r.width, r.height - 2));
    }
    if app.frame.right {
        let hint = if app.input.text.is_empty() { "Message the agent" } else { &app.input.text };
        line(f, r.x + 2, y, r.width - 4, &format!("❯  {hint}"), view::HOME_META);
        app.frame.targets.push((Rect::new(r.x, y, r.width, 1), Target::Document(None, Some(KeyCode::Enter))));
    } else {
        app.input.draw_field(f, Rect::new(r.x + 2, y, r.width - 4, 1));
        line(f, r.x + 2, y + 1, r.width - 4, "Enter send   Esc back to design or note", view::HOME_META);
    }
}
pub(super) fn caption(app: &mut App, f: &mut Frame, r: Rect) -> u16 {
    if app.frame.docs.selected
        && r.height > 6
        && let Some(doc) = app.frame.data.as_ref().and_then(active)
        && let Some((_, label)) = app.frame.docs.about(doc)
    {
        line(f, r.x + 2, r.bottom() - 1, r.width - 4, &format!("About {label}"), view::home_key());
        app.frame.targets.push((Rect::new(r.x, r.bottom() - 1, r.width, 1), Target::Open(app.frame.docs.tab.clone().unwrap())));
        return r.height - 1;
    }
    if r.height > 9
        && let Some(data) = app.frame.data.as_ref()
        && let Some(Tab::Thread(t)) = current(&data.panes.left)
        && let Some((_, items)) = data.conversations.iter().find(|(key, _)| key == t)
        && let Some((tab, version)) = items.iter().rev().find_map(|item| match &item.body {
            super::Body::Design { name, version } => Some((Tab::Design { name: name.clone() }, version)),
            super::Body::Doc { name, version } => Some((Tab::Note { name: name.clone() }, version)),
            _ => None,
        })
    {
        let (sign, name) = match &tab {
            Tab::Design { name } => ("⧉", name),
            Tab::Note { name } => ("≡", name),
            _ => unreachable!(),
        };
        line(f, r.x + 2, r.bottom() - 1, r.width - 4, &format!("{sign} {name} · version {version}   Open"), view::home_key());
        app.frame.targets.push((Rect::new(r.x, r.bottom() - 1, r.width, 1), Target::Open(tab)));
        return r.height - 1;
    }
    r.height
}
pub(super) fn draw(app: &mut App, f: &mut Frame, r: Rect, tab: &Tab, front: bool) {
    let Some(data) = app.frame.data.as_ref() else {
        return;
    };
    let Some(doc) = data.documents.get(tab) else {
        return;
    };
    let Rect { x, y, width: w, height: h } = r;
    let d = match doc {
        Ok(d) => d,
        Err(e) => return line(f, x + 2, y + 3, w - 4, e, view::HOME_META),
    };
    let blank = Local::default();
    let l = if front { &app.frame.docs } else { &blank };
    let targets = &mut app.frame.targets;
    let key = view::home_key();
    let mut bottom = r.bottom() - 1;
    let mut controls = vec![];
    if let Some(e) = &l.edit {
        if e.base < d.latest && l.writing.is_none() {
            controls.push(("s See both", 's'));
            if matches!(d.body, Body::Text(_)) {
                controls.push(("k Keep mine", 'k'))
            }
            controls.push(("t Take theirs", 't'));
            bottom -= 1;
            line(f, x + 1, bottom, w - 2, &format!("{} changed this meanwhile.", d.by), key);
            if e.compare && bottom > y + 7 {
                bottom -= 2;
                line(f, x + 1, bottom, w - 2, &format!("Mine   {}", e.input.text), view::HOME_TEXT);
                let theirs = match &d.body {
                    Body::Text(t) => t.split('\n').nth(l.row),
                    Body::Drawing(fs) => l.part(fs).map(|p| p.text.as_str()),
                    _ => None,
                };
                line(f, x + 1, bottom + 1, w - 2, &format!("Theirs {}", theirs.unwrap_or("Line removed")), view::HOME_TEXT);
            }
        } else {
            bottom -= 1;
            e.input.draw_field(f, Rect::new(x + 2, bottom, w - 4, 1));
            let enter = if l.error.is_empty() { "Enter save" } else { "Enter Try again" };
            let width = enter.len() as u16;
            if front && l.writing.is_none() {
                targets.push((Rect::new(x + 2, bottom + 1, width, 1), Target::Document(None, Some(KeyCode::Enter))));
                targets.push((Rect::new(x + 5 + width, bottom + 1, 9, 1), Target::Document(None, Some(KeyCode::Esc))));
            }
            let hint = format!("{enter}   Esc leave");
            line(
                f,
                x + 2,
                bottom + 1,
                w - 4,
                if l.writing.is_some() { "Saving…" } else { &hint },
                view::HOME_META,
            );
        }
    } else if d.latest > 0 {
        if matches!(d.body, Body::Drawing(_)) {
            controls.push(("b Build it", 'b'))
        }
        controls.push(if d.version == d.latest { ("e Edit text", 'e') } else { ("u Use this one", 'u') });
        controls.push(("o Browser", 'o'));
    }
    if !l.error.is_empty() {
        bottom -= 1;
        line(f, x + 1, bottom, w - 2, &l.error, key)
    }
    let mut col = x + 1;
    for (label, c) in controls {
        let size = label.len() as u16;
        if col + size > r.right() {
            break;
        }
        line(f, col, r.bottom() - 1, size, label, key);
        if front {
            targets.push((Rect::new(col, r.bottom() - 1, size, 1), Target::Document(None, Some(KeyCode::Char(c)))))
        }
        col += size + 2;
    }
    if let Body::List(list) = &d.body {
        if list.is_empty() {
            let (title, hint) = match tab {
                Tab::Page { page: Page::Notes } => ("No notes yet", "Ask an agent to write one."),
                Tab::Page { page: Page::Designs } => ("No designs yet", "Ask an agent to draw one."),
                _ => ("No notes or designs yet", "Ask an agent to write or draw one."),
            };
            line(f, x + 4, y + 3, w - 5, title, view::HOME_TEXT.bold());
            return line(f, x + 4, y + 4, w - 5, hint, view::HOME_META);
        }
        let start = l.row.saturating_sub((h - 7) as usize);
        let mut py = y + 3;
        let mut last = None;
        for (i, item) in list.iter().enumerate().skip(start) {
            if last != Some(item.here) {
                let title = if item.here { "From this thread".into() } else { format!("Elsewhere in {} · shared across worktrees", d.name) };
                line(f, x + 2, py, w - 4, &title, view::HOME_META);
                py += 1;
                last = Some(item.here);
            }
            if py >= bottom {
                break;
            }
            let desc = if item.kind == Kind::Note {
                format!("Note · {}", item.by)
            } else {
                format!("Design · version {}", item.version)
            };
            let title = if item.title.is_empty() { &item.name } else { &item.title };
            let chosen = i == l.row;
            line(
                f,
                x + 1,
                py,
                w - 2,
                &format!("{} {title}   {desc}, {}", if chosen { "▌" } else { " " }, view::clock(item.at)),
                if chosen { key } else { view::HOME_TEXT },
            );
            if front {
                targets.push((Rect::new(x, py, w, 1), Target::Document(Some((0, i)), Some(KeyCode::Enter))))
            }
            py += 1
        }
        return;
    }
    let more = if d.version < d.latest { format!(" · Version {} is newer", d.latest) } else { String::new() };
    line(
        f,
        x + 1,
        y + 2,
        w - 2,
        &format!("{}   version {} of {} · {}{more}", d.name, d.version, d.latest, d.by),
        view::HOME_META,
    );
    if front && l.edit.is_none() {
        for (dx, key) in [(1, KeyCode::PageUp), (4, KeyCode::PageDown)] {
            line(f, r.right() - 7 + dx, y + 2, 1, if dx == 1 { "‹" } else { "›" }, view::home_key());
            targets.push((Rect::new(r.right() - 8 + dx, y + 2, 3, 1), Target::Document(None, Some(key))));
        }
    }
    let top = y + 4;
    if bottom <= top + 2 {
        return;
    }
    match &d.body {
        Body::Text(text) => {
            let start = l.row.saturating_sub((bottom - top - 1) as usize);
            for (i, text) in text.split('\n').enumerate().skip(start).take((bottom - top) as usize) {
                let py = top + (i - start) as u16;
                let active = l.row == i;
                line(
                    f,
                    x + 2,
                    py,
                    w - 4,
                    &format!("{} {text}", if active { "▌" } else { " " }),
                    if active { key } else { view::HOME_TEXT },
                );
                if front {
                    targets.push((Rect::new(x, py, w, 1), Target::Document(Some((0, i)), None)))
                }
            }
        }
        Body::Drawing(frames) => {
            bottom -= 1;
            line(f, x + 1, bottom, w - 2, "A sketch in text. The browser shows it exactly.", view::HOME_META);
            if frames.is_empty() {
                return line(f, x + 2, top, w - 4, "This design has no frames yet.", view::HOME_META);
            }
            let across = if w >= 74 { (w / 36).min(frames.len().min(4) as u16) } else { 1 };
            let rows = if frames.len() > across as usize && bottom - top >= 10 { 2 } else { 1 };
            let count = (across * rows) as usize;
            let start = l.frame / count * count;
            let available = w - 2;
            let first = if across == 2 && frames.len() == 2 {
                let a = u64::from(frames[0].frame.width);
                let b = u64::from(frames[1].frame.width);
                ((u64::from(available) * a / (a + b).max(1)) as u16).clamp(25, available - 25)
            } else {
                available / across
            };
            let height = ((bottom - top) / rows).min(h / 2);
            for (i, s) in frames.iter().enumerate().skip(start).take(count) {
                let column = (i - start) as u16 % across;
                let dx = x + 1 + column * first;
                let width = if column == across - 1 { available - column * first } else { first };
                let dy = top + ((i - start) as u16 / across) * height;
                line(
                    f,
                    dx + 1,
                    dy,
                    width - 3,
                    &format!("{}  {} × {}", s.frame.name, s.frame.width, s.frame.height),
                    if l.frame == i { key } else { view::HOME_META },
                );
                if height < 4 {
                    continue;
                }
                f.render_widget(
                    ratatui::widgets::Block::bordered().border_type(ratatui::widgets::BorderType::Rounded).border_style(RULE),
                    Rect::new(dx, dy + 1, width - 1, height - 1),
                );
                let capacity = (height - 3) as usize;
                if s.parts.is_empty() {
                    line(f, dx + 2, dy + 2, width - 5, "No readable text", view::HOME_META);
                    continue;
                }
                let mut rows = vec![];
                for (j, p) in s.parts.iter().enumerate() {
                    if p.centered && j != 0 && rows.len() + s.parts.len() - j < capacity {
                        rows.push(None);
                    }
                    for text in view::wrap(&p.text, (width - 7) as usize) {
                        rows.push(Some((j, text, p.centered)));
                    }
                }
                let offset = if i == l.frame {
                    rows.iter()
                        .position(|row| row.as_ref().is_some_and(|(j, ..)| *j == l.row))
                        .unwrap_or(0)
                        .min(rows.len().saturating_sub(capacity))
                } else {
                    0
                };
                let middle = rows.iter().position(|row| matches!(row, Some((_, _, true))));
                let space = capacity.saturating_sub(rows.len());
                let mut py = dy + 2;
                for (index, row) in rows.iter().enumerate().skip(offset).take(capacity) {
                    if Some(index) == middle {
                        py += (space / 2) as u16
                    }
                    if let Some((j, text, centered)) = row {
                        let chosen = i == l.frame && l.row == *j;
                        let words = if chosen { format!("▌{text}▐") } else { format!(" {text} ") };
                        let indent = if *centered { (width - 1).saturating_sub(Line::raw(&words).width() as u16) / 2 } else { 1 };
                        line(f, dx + indent, py, width - indent - 2, &words, if chosen { key } else { view::HOME_TEXT });
                        if front {
                            targets.push((Rect::new(dx, py, width - 1, 1), Target::Document(Some((i, *j)), None)))
                        }
                    }
                    py += 1
                }
            }
        }
        _ => {}
    }
}
