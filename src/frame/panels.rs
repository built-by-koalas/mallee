//! Search and Settings share the same modal surface and backend worker.
use super::*;
use crate::compose::Composer;
use mallee::{
    api::find,
    tui::settings::{Setting, SettingsPage},
};
use ratatui::{
    crossterm::event::KeyModifiers as Mods,
    widgets::{Block, Clear},
};
use std::time::Instant;

#[derive(Default)]
pub(super) struct Panel {
    settings: bool,
    input: Composer,
    editing: Option<(String, Composer)>,
    page: usize,
    index: usize,
    pages: Vec<SettingsPage>,
    results: Vec<find::Row>,
    reading: Option<(Vec<String>, usize)>,
    undo: bool,
    error: Option<String>,
    save_error: Option<String>,
    reply: Option<mpsc::Receiver<Result<Reply, String>>>,
    writing: bool,
    retry: Option<(String, String)>,
    refresh: Option<Instant>,
    area: Rect,
    hits: Vec<(u16, usize)>,
    tabs: Vec<Rect>,
    buttons: Vec<(Rect, KeyCode)>,
}

fn save_failure(error: &str) -> String {
    use mallee::api::failure::{Kind, describe};
    match describe(error) {
        (Kind::Full, Some(outcome)) => format!("The disk is full. {outcome}"),
        (Kind::Full, None) => "The disk is full.".into(),
        _ => format!("Couldn't save: {error}"),
    }
}

#[test]
fn full_disk_only_promises_confirmed_recovery() {
    assert_eq!(save_failure("No space left on device"), "The disk is full.");
    assert_eq!(
        save_failure("No space left on device. Nothing was lost so far."),
        "The disk is full. Nothing was lost so far."
    );
}

impl Panel {
    fn rows(&self) -> impl Iterator<Item = (&str, &Setting)> {
        self.pages
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.input.text.trim().is_empty() || *i == self.page)
            .flat_map(|(_, p)| p.rows.iter().map(|r| (p.name.as_str(), r)))
    }
    fn count(&self) -> usize {
        if self.settings {
            self.rows().count() + usize::from(self.undo)
        } else {
            self.results.len()
        }
    }
    fn changed(&mut self) {
        self.index = 0;
        self.page = 0;
        self.results.clear();
        self.pages.clear();
        self.undo = false;
        self.refresh = Some(Instant::now());
    }
    fn field(&mut self) -> &mut Composer {
        if let Some((_, value)) = &mut self.editing {
            value
        } else {
            &mut self.input
        }
    }
}

impl App {
    pub(crate) fn open_panel(&mut self, settings: bool) {
        self.frame.panel = Some(Panel {
            settings,
            refresh: Some(Instant::now()),
            ..Panel::default()
        });
        self.session.dirty = true;
        self.panel_tick();
    }
    fn panel_request(&mut self, cmd: Command) {
        let Some(p) = &mut self.frame.panel else {
            return;
        };
        if matches!(cmd, Command::Set { .. } | Command::UndoSetting) {
            p.retry = match &cmd {
                Command::Set { id, value } if p.editing.is_none() => Some((id.clone(), value.clone())),
                _ => None,
            };
        }
        p.writing = matches!(cmd, Command::Set { .. } | Command::UndoSetting);
        let (tx, rx) = mpsc::channel();
        p.reply = Some(rx);
        p.refresh = None;
        self.request_frame(Request::Execute(Box::new(cmd), tx));
    }
    pub(crate) fn settings_changed(&mut self) {
        if let Some(p) = &mut self.frame.panel
            && p.settings
            && !p.writing
        {
            p.refresh = Some(Instant::now());
        }
    }
    pub(super) fn panel_tick(&mut self) {
        let Some(p) = &mut self.frame.panel else {
            return;
        };
        let now = Instant::now();
        if let Some(rx) = &p.reply {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("The workspace disconnected.".into()),
            };
            p.reply = None;
            let wrote = std::mem::take(&mut p.writing);
            self.session.dirty = true;
            if wrote || p.refresh.is_none() {
                match result {
                    Ok(Reply::Settings {
                        pages,
                        problem,
                        can_undo,
                    }) => {
                        p.error = problem;
                        if wrote {
                            p.retry = None;
                            p.save_error = None;
                            p.editing = None;
                        }
                        if wrote && !p.input.text.is_empty() {
                            p.refresh = Some(now)
                        } else {
                            p.pages = pages;
                            p.undo = can_undo && p.input.text.is_empty();
                        }
                    }
                    Ok(Reply::Story { items, .. }) => {
                        let mut lines = Vec::new();
                        for item in items {
                            match item.body {
                                Body::You { text, .. } => lines.push(format!("You · {text}")),
                                Body::Agent { by, parts, .. } => for part in parts {
                                    if let Part::Text(text) = part { lines.push(format!("{by} · {text}")); }
                                },
                                _ => {}
                            }
                        }
                        if lines.is_empty() { lines.push("No messages yet.".into()); }
                        p.reading = Some((lines, 0));
                    }
                    Ok(Reply::Found { rows, pending }) => {
                        p.results = rows;
                        p.error = None;
                        if pending {
                            p.refresh = Some(now + Duration::from_millis(70))
                        }
                    }
                    Err(e) if wrote => {
                        p.save_error = Some(save_failure(&e));
                    }
                    Err(e) => p.error = Some(e),
                    _ => p.error = Some("Unexpected workspace reply.".into()),
                }
                p.index = p.index.min(p.count().saturating_sub(1));
            }
        }
        if !p.refresh.is_some_and(|t| t <= now) {
            return;
        }
        let words = p.input.text.clone();
        let command = if p.settings {
            Command::Settings { words: Some(words) }
        } else {
            let Some(data) = &self.frame.data else { return };
            let (_, width, height) = self.frame.place;
            let panes = &data.panes;
            let place = Where {
                checkout: self.checkout().to_string_lossy().into_owned(),
                thread: match current(&panes.left) {
                    Some(Tab::Thread(t)) => Some(t.clone()),
                    _ => None,
                },
                tab: current(if self.frame.right && panes.right_open {
                    &panes.right
                } else {
                    &panes.left
                })
                .cloned(),
                sides: if width >= 89 { 2 } else { 1 },
                room: Some(Room::Cells { width, height }),
            };
            Command::Find {
                words,
                place,
                limit: 100,
            }
        };
        self.panel_request(command);
    }
    pub(crate) fn panel_paste(&mut self, text: &str) -> bool {
        if self.frame.missing_link.is_some() { return true; }
        let Some(p) = &mut self.frame.panel else {
            return false;
        };
        if p.reading.is_some() { return true; }
        if !p.writing || p.editing.is_none() {
            p.field().insert(&text.replace(['\r', '\n'], " "));
            if p.editing.is_none() {
                p.changed()
            }
            self.session.dirty = true;
        }
        true
    }
    pub(crate) fn panel_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if self.frame.missing_link.is_some() {
            if matches!(key.code, Esc | Enter) {
                self.frame.missing_link = None;
                self.session.dirty = true;
            }
            return true;
        }
        let Some(p) = &mut self.frame.panel else {
            return false;
        };
        self.session.dirty = true;
        if let Some((_, offset)) = &mut p.reading {
            match key.code {
                Esc => { p.reading = None; p.reply = None; p.error = None; p.refresh = Some(Instant::now()); }
                Up => *offset = offset.saturating_add(1),
                Down => *offset = offset.saturating_sub(1),
                _ => {}
            }
            return true;
        }
        if key.modifiers == Mods::CONTROL && key.code == Char('r') && !p.settings
            && let Some(find::Opens::Tab { tab: super::Tab::Thread(t) }) = p.results.get(p.index).map(|r| &r.opens)
        {
            let of = Of::Thread(t.clone());
            p.error = None;
            p.reading = Some((Vec::new(), 0));
            self.panel_request(Command::Story { of, before: None, limit: 100 });
            return true;
        }
        // Keep filter input responsive during a save, without starting a second write.
        if p.writing && (p.editing.is_some() || !matches!(key.code, Char(_) | Backspace | Delete | Home | End)) {
            return true;
        }
        if key.code == Esc {
            if p.editing.take().is_none() {
                self.frame.panel = None
            }
            return true;
        }
        if key.modifiers == Mods::CONTROL && key.code == Char('u') {
            p.field().clear();
            if p.editing.is_none() {
                p.changed()
            }
            return true;
        }
        if !(key.modifiers - Mods::SHIFT).is_empty() {
            return true;
        }
        if let Some((id, value)) = &mut p.editing {
            if key.code == Enter {
                let command = Command::Set {
                    id: id.clone(),
                    value: value.text.clone(),
                };
                self.panel_request(command)
            } else {
                value.field_key(key.code)
            }
            return true;
        }
        match key.code {
            Up => p.index = p.index.saturating_sub(1),
            Down => p.index = (p.index + 1).min(p.count().saturating_sub(1)),
            Tab | BackTab if !p.pages.is_empty() && p.input.text.is_empty() => {
                let n = p.pages.len();
                p.page = (p.page + if key.code == Tab { 1 } else { n - 1 }) % n;
                p.index = 0
            }
            Enter | Left | Right if p.settings => {
                let row = p.rows().nth(p.index);
                if let Some((_, r)) = row {
                    let id = r.id.clone();
                    if key.code == Enter
                        && let Some((_, value)) =
                            p.retry.as_ref().filter(|(failed, _)| failed == &id)
                    {
                        let value = value.clone();
                        self.panel_request(Command::Set { id, value });
                        return true;
                    }
                    let n = r.choices.len();
                    if n == 0 {
                        let mut value = Composer::default();
                        value.insert(&r.value);
                        p.editing = Some((id, value));
                    } else {
                        let i = r
                            .choices
                            .iter()
                            .position(|(v, _)| v == &r.value)
                            .unwrap_or(0);
                        let value = r.choices[(i + if key.code == Left { n - 1 } else { 1 }) % n]
                            .0
                            .clone();
                        self.panel_request(Command::Set { id, value })
                    }
                } else if p.undo && key.code == Enter {
                    self.panel_request(Command::UndoSetting)
                }
            }
            Enter => {
                if let Some(row) = p.results.get(p.index)
                    && row.blocked.is_none()
                {
                    let opens = row.opens.clone();
                    self.frame.panel = None;
                    match opens {
                        find::Opens::Tab { tab } => self.frame_choose(Target::Open(tab)),
                        find::Opens::Action { id } => {
                            if let Some(i) = self
                                .frame
                                .data
                                .as_ref()
                                .and_then(|d| d.actions.iter().position(|a| a.id == id))
                            {
                                self.run_shortcut(i, None)
                            }
                        }
                    }
                }
            }
            k => {
                let old = p.input.text.clone();
                p.input.field_key(k);
                if old != p.input.text {
                    p.changed()
                }
            }
        }
        true
    }
    pub(super) fn panel_mouse(&mut self, event: MouseEvent) -> bool {
        if let Some(back) = self.frame.missing_link {
            if event.kind == MouseEventKind::Down(MouseButton::Left) && back.contains((event.column,event.row).into()) {
                return self.panel_key(KeyEvent::from(KeyCode::Esc));
            }
            return true;
        }
        let Some(p) = &mut self.frame.panel else {
            return false;
        };
        let code = match event.kind {
            MouseEventKind::ScrollUp => KeyCode::Up,
            MouseEventKind::ScrollDown => KeyCode::Down,
            MouseEventKind::Down(MouseButton::Left) => {
                let point = (event.column, event.row).into();
                if !p.area.contains(point) {
                    KeyCode::Esc
                } else if let Some((_, code)) = p.buttons.iter().find(|(rect, _)| rect.contains(point)) {
                    *code
                } else if let Some(i) = p
                    .tabs
                    .iter()
                    .position(|r| r.contains((event.column, event.row).into()))
                    && p.editing.is_none()
                    && !p.writing
                {
                    p.page = i;
                    p.index = 0;
                    self.session.dirty = true;
                    return true;
                } else if let Some(&(_, i)) = p.hits.iter().find(|(y, _)| *y == event.row)
                    && p.editing.is_none()
                {
                    p.index = i;
                    KeyCode::Enter
                } else {
                    return true;
                }
            }
            _ => return true,
        };
        self.panel_key(KeyEvent::new(code, if code == KeyCode::Char('r') { Mods::CONTROL } else { Mods::NONE }))
    }
}

pub(super) fn draw(window: &mut Window, f: &mut Frame) {
    if let Some(back) = &mut window.missing_link {
        let area = f.area();
        let w = area.width.min(33);
        let x = (area.width-w)/2;
        let y = area.height.saturating_sub(5)/2;
        let rect = Rect::new(x,y,w,5).intersection(area);
        f.render_widget(Clear,rect);
        f.render_widget(Block::bordered(),rect);
        if w >= 12 && rect.height == 5 {
            line(f,x+2,y+1,w-4,mallee::api::panes::GONE,view::HOME_TEXT);
            line(f,x+2,y+3,8,"Esc Back",view::home_key());
            *back = Rect::new(x+2,y+3,8,1);
        }
        return;
    }
    let Some(p) = &mut window.panel else { return };
    p.buttons.clear();
    let area = f.area();
    let w = 76.min(area.width.saturating_sub(2));
    let h = area
        .height
        .saturating_sub(4)
        .min(if p.settings { 18 } else { 24 });
    if w < 14 || h < 9 {
        return;
    }
    let x = (area.width - w) / 2;
    let y = (area.height - h) / 2;
    p.area = Rect::new(x, y, w, h);
    p.buttons.push((Rect::new(x + w - 6, y, 5, 1), KeyCode::Esc));
    f.render_widget(Clear, p.area);
    f.render_widget(
        Block::bordered()
            .border_type(ratatui::widgets::BorderType::Rounded)
            .title(if p.settings { " Settings " } else { " Search " })
            .title_top(Line::from(" Esc ").right_aligned()),
        p.area,
    );
    let field = Rect::new(x + 3, y + 1, w - 6, 1);
    if let Some((_, value)) = &p.editing {
        value.draw_field(f, field)
    } else if p.input.text.is_empty() {
        line(
            f,
            field.x,
            field.y,
            field.width,
            if p.settings {
                "Search settings"
            } else {
                "Search anything"
            },
            view::HOME_META,
        );
        f.set_cursor_position((field.x, field.y));
    } else {
        p.input.draw_field(f, field)
    }
    let mut y0 = y + 3;
    if let Some((text, offset)) = &mut p.reading {
        p.hits.clear();
        let lines: Vec<_> = text.iter().flat_map(|s| view::wrap(s, (w - 5) as usize)).collect();
        let room = (h - 6) as usize;
        *offset = (*offset).min(lines.len().saturating_sub(room));
        let start = lines.len().saturating_sub(room + *offset);
        if lines.is_empty() {
            line(f,x+2,y0,w-4,p.error.as_deref().unwrap_or("Loading transcript…"),view::HOME_META);
        }
        for (i, s) in lines.iter().skip(start).take(room).enumerate() {
            line(f,x+2,y0+i as u16,w-4,s,view::HOME_TEXT);
        }
        line(f,x+2,y+h-2,w-4,"Read only · recent messages   ↑↓ scroll   Esc results",view::HOME_META);
        return;
    }
    p.tabs.clear();
    if let Some(message) = p.save_error.as_ref().or(p.error.as_ref()) {
        line(f, x + 2, y0, w - 4, message, view::HOME_TEXT.bold());
        y0 += 1;
    }
    if p.settings && p.input.text.is_empty() {
        let mut at = x + 2;
        for (i, page) in p.pages.iter().enumerate() {
            let label = if i == p.page {
                format!("[{}]", page.name)
            } else {
                format!(" {} ", page.name)
            };
            let size = Line::from(label.as_str()).width() as u16;
            if at + size >= x + w {
                break;
            }
            line(
                f,
                at,
                y0,
                size,
                &label,
                if i == p.page {
                    view::home_key()
                } else {
                    view::HOME_META
                },
            );
            p.tabs.push(Rect::new(at, y0, size, 1));
            at += size + 1;
        }
        y0 += 2;
    }
    let bottom = y + h - 3;
    let start = (p.index + 1).saturating_sub(bottom.saturating_sub(y0) as usize);
    let mut hits = vec![];
    let mut render = |i: usize, name: &str, value: &str, disabled: bool| {
        let at = y0 + (i - start) as u16;
        if at >= bottom {
            return;
        }
        hits.push((at, i));
        let mut style = if disabled {
            view::HOME_META
        } else {
            view::HOME_TEXT
        };
        if i == p.index {
            style = style.bg(view::HOME_SELECTED);
            line(
                f,
                x + 1,
                at,
                w - 2,
                &format!("▌{}", " ".repeat((w - 3) as usize)),
                style,
            )
        }
        let width = Line::from(value).width().min((w / 2) as usize) as u16;
        line(f, x + 3, at, w - 6 - width, name, style);
        line(f, x + w - 2 - width, at, width, value, style);
    };
    if p.settings {
        for (i, (page, r)) in p.rows().enumerate().skip(start) {
            let v = r
                .choices
                .iter()
                .find(|(key, _)| key == &r.value)
                .map_or(r.value.as_str(), |(_, label)| label.as_str());
            let name = if p.input.text.is_empty() {
                r.name.clone()
            } else {
                format!("{page} · {}", r.name)
            };
            let value = if i == p.index {
                format!("‹ {v} ›")
            } else {
                v.to_owned()
            };
            render(i, &name, &value, false)
        }
        if p.undo {
            render(p.count() - 1, "Undo last change", "", false)
        }
    } else {
        for (i, r) in p.results.iter().enumerate().skip(start) {
            render(
                i,
                &format!("{}  {}", r.icon, r.name),
                &format!("{}  {}", r.key, r.group),
                r.blocked.is_some(),
            );
        }
    }
    p.hits = hits;
    if !p.settings && p.results.is_empty() && (p.reply.is_some() || p.refresh.is_some()) && p.error.is_none() {
        line(f, x+3, y0, w-6, "Searching…", view::HOME_META)
    } else if p.settings && p.pages.is_empty() && p.reply.is_some() && p.error.is_none() {
        line(f, x + 3, y0, w - 6, "Loading settings…", view::HOME_META)
    } else if p.count() == 0
        && p.reply.is_none()
        && (p.settings || p.refresh.is_none())
        && p.error.is_none() && p.save_error.is_none()
    {
        line(f, x + 3, y0, w - 6, "Nothing matches.", view::HOME_META)
    }
    let hint = if !p.writing
        && p.retry
            .as_ref()
            .is_some_and(|(id, _)| p.rows().nth(p.index).is_some_and(|(_, row)| &row.id == id))
    {
        "Enter Try again  Esc close"
    } else if p.editing.is_some() {
        "Enter change  Esc cancel"
    } else if p.settings {
        "↑↓ choose  ←→ change  Tab page  Esc close"
    } else if let Some(find::Opens::Tab { tab: Tab::Thread(t) }) = p.results.get(p.index).map(|r| &r.opens) {
        line(f,x+2,bottom,w-4,&format!("{} · {}", t.agent, t.cwd),view::HOME_META);
        "Enter open  Ctrl+R read only  Esc close"
    } else {
        "↑↓ choose  Enter open  Esc close"
    };
    let reason = p.results.get(p.index).and_then(|r| r.blocked.as_deref());
    if reason.is_none() {
        let mut at = x + 2;
        for label in hint.split("  ") {
            let width = Line::from(label).width() as u16;
            if at + width > x + w - 2 { break; }
            if label.starts_with("Ctrl+R ") {
                p.buttons.push((Rect::new(at, bottom+1, width, 1), KeyCode::Char('r')));
            } else if label.starts_with("Esc ") || label.starts_with("Enter ") {
                let key = if label.starts_with("Esc ") { KeyCode::Esc } else { KeyCode::Enter };
                p.buttons.push((Rect::new(at, bottom + 1, width, 1), key));
            }
            at += width + 2;
        }
    }
    line(
        f,
        x + 2,
        bottom + 1,
        w - 4,
        reason.unwrap_or(hint),
        view::HOME_META,
    );
}
