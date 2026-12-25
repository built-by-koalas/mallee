//! Focus changes only what this window draws. Tabs stay in their own panes.
use super::*;
use mallee::api::actions::FocusChoice;

#[derive(Default)]
pub(super) struct State {
    pub menu: Option<usize>,
    pub mode: Option<Focus>,
    requested: Option<String>,
    loading: Option<mpsc::Receiver<Result<Vec<Offer>, String>>>,
    files: Vec<Offer>,
    index: usize,
    reviews: std::collections::HashMap<String, String>,
    opening: Option<String>,
    note: String,
}

impl State {
    pub fn code(&self) -> bool {
        matches!(self.mode, Some(Focus::Code | Focus::Review))
    }
}

fn choices(window: &Window) -> &[FocusChoice] {
    window.data.as_ref().and_then(|d| d.actions.iter().find(|a| a.id == "pane.focus")).map_or(&[], |a| &a.choices)
}

impl App {
    pub(crate) fn focus_about(&self) -> Option<mallee::api::story::About> {
        if !self.uses_frame() || !self.frame.focus.code() || self.frame.right {
            return None;
        }
        let data = self.frame.data.as_ref()?;
        let Tab::Terminal { tab } = current(&data.panes.right)? else { return None };
        let e = data.editors.get(tab)?;
        Some(mallee::api::story::About::Line { file: e.file.clone(), line: e.line })
    }

    pub(super) fn toggle_focus(&mut self) {
        self.session.dirty = true;
        if self.frame.focus.mode.take().is_some() || self.frame.focus.menu.take().is_some() {
            self.frame.focus.loading = None;
            self.frame.focus.note.clear();
        } else if !choices(&self.frame).is_empty() {
            self.frame.focus.menu = Some(0);
            self.tabs.typing = None;
        }
    }

    pub(super) fn set_frame_focus(&mut self, mode: Focus) {
        self.session.dirty = true;
        if self.frame.focus.loading.is_some() {
            return;
        }
        if mode == Focus::Everything {
            return self.toggle_focus();
        }
        if !self.leave_page() {
            return;
        }
        self.frame.zoom = false;
        self.frame.picker = None;
        self.frame.cursor = None;
        match mode {
            Focus::Review => {
                let (tx, rx) = mpsc::channel();
                self.frame.focus.loading = Some(rx);
                self.frame.focus.note = "Loading changed files…".into();
                self.request_frame(Request::List(OfferSide::Review, tx));
                return;
            }
            Focus::Code => {
                let Some(data) = &self.frame.data else { return };
                let right = &data.panes.right;
                if data.panes.right_open && matches!(current(right), Some(Tab::Terminal { .. })) {
                    self.focus_strip(false);
                } else if let Some(t) =
                    right.panes.iter().flat_map(|p| &p.tabs).rev().find(|t| matches!(t, Tab::Terminal { .. }))
                {
                    self.frame_choose(Target::Open(t.clone()));
                } else {
                    self.new_shell();
                }
            }
            Focus::Prompt => self.frame.right = false,
            Focus::Everything => unreachable!(),
        }
        self.frame.focus.menu = None;
        self.frame.focus.mode = Some(mode);
        self.frame.focus.note.clear();
    }

    pub(super) fn edit_change(&mut self, path: String) {
        self.set_frame_focus(Focus::Review);
        if self.frame.focus.loading.is_some() { self.frame.focus.requested = Some(path); }
    }

    pub(super) fn poll_review(&mut self) {
        let focus = &mut self.frame.focus;
        if let Some(file) = &focus.opening
            && !self.frame.pending_shell
        {
            if focus.mode == Some(Focus::Review)
                && let Some(Tab::Terminal { tab }) = self.frame.data.as_ref().and_then(|d| current(&d.panes.right))
            {
                focus.reviews.insert(file.clone(), tab.clone());
            }
            focus.opening = None;
        }
        let Some(reply) = focus.loading.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.session.dirty = true;
        focus.loading = None;
        let requested = focus.requested.take();
        match reply {
            Err(e) => focus.note = e,
            Ok(rows) if rows.is_empty() => focus.note = "Nothing has changed yet.".into(),
            Ok(rows) => {
                focus.files = rows;
                let i = if let Some(path) = requested {
                    let Some(i) = focus.files.iter().position(|file| file.name == path) else {
                        self.session.note = "That file is no longer available to edit.".into();
                        return;
                    };
                    i
                } else { 0 };
                self.review_file(i);
            }
        }
    }

    pub(super) fn review_file(&mut self, i: usize) {
        if self.frame.pending_shell {
            return;
        }
        let focus = &mut self.frame.focus;
        let Some(file) = focus.files.get(i) else {
            return;
        };
        let Some(data) = &self.frame.data else { return };
        self.session.dirty = true;
        if focus.mode == Some(Focus::Review)
            && let Some(Tab::Terminal { tab }) = current(&data.panes.right)
            && let Some(editor) = data.editors.get(tab)
            && editor.unsaved
            && editor.file != file.name
        {
            focus.note = format!("{} isn’t saved. :w saves it.", editor.file);
            return;
        }
        focus.index = i;
        focus.mode = Some(Focus::Review);
        focus.note.clear();
        focus.menu = None;
        self.frame.right = true;
        self.tabs.typing = None;
        if let Some(tab) = focus.reviews.get(&file.name)
            && data.editors.get(tab).is_some_and(|e| e.file == file.name)
        {
            let tab = Tab::Terminal { tab: tab.clone() };
            self.request_frame(Request::Change(Action::Open { tab }));
        } else {
            let opens = file.opens.clone();
            focus.opening = Some(file.name.clone());
            self.frame.pending_shell = true;
            self.request_frame(Request::Launch(opens));
        }
    }

    pub(super) fn focus_strip(&mut self, strip: bool) {
        self.frame.right = !strip;
        self.tabs.typing = None;
        self.session.dirty = true;
        self.request_frame(Request::Refresh);
    }

    pub(super) fn focus_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if let Some(index) = self.frame.focus.menu {
            let rows = choices(&self.frame);
            let count = rows.len().max(1);
            self.session.dirty = true;
            match key.code {
                Esc => self.toggle_focus(),
                _ if self.frame.focus.loading.is_some() => {}
                Up | BackTab | Char('k') => self.frame.focus.menu = Some((index + count - 1) % count),
                Down | Tab | Char('j') => self.frame.focus.menu = Some((index + 1) % count),
                Enter => {
                    if let Some(row) = rows.get(index) {
                        self.set_frame_focus(row.mode);
                    }
                }
                _ => {}
            }
            return true;
        }
        if self.decision_key(key) {
            return true;
        }
        if self.frame.focus.mode == Some(Focus::Review) && !self.frame.right && self.input.text.is_empty() {
            let i = self.frame.focus.index;
            match key.code {
                Up => self.review_file(i.saturating_sub(1)),
                Down => self.review_file(i + 1),
                _ => return false,
            }
            return true;
        }
        false
    }
}

pub(super) fn menu(window: &mut Window, f: &mut Frame) {
    let w = f.area().width.min(70);
    let x = (f.area().width - w) / 2;
    let y = f.area().height / 2 - 4;
    line(f, x, y, w, "Focus on", view::HOME_TEXT.bold());
    for i in 0..choices(window).len() {
        let row = &choices(window)[i];
        let py = y + 2 + i as u16;
        let style = if window.focus.menu == Some(i) { view::home_key().bold() } else { view::HOME_TEXT };
        line(f, x, py, 12, &row.name, style);
        line(f, x + 13, py, w - 13, &row.note, view::HOME_META);
        window.targets.push((Rect::new(x, py, w, 1), Target::ChooseFocus(row.mode)));
    }
    line(f, x, y + 7, w, &window.focus.note, view::HOME_META);
}

pub(super) fn draw(app: &mut App, f: &mut Frame) {
    let area = f.area();
    let (w, h) = (area.width, area.height);
    let Some(data) = &app.frame.data else { return };
    let left = current(&data.panes.left).cloned();
    if app.frame.focus.mode == Some(Focus::Prompt) {
        left_pane(app, f, area, left.as_ref(), true);
        for y in 0..2 {
            line(f, 0, y, w, &" ".repeat(w as usize), Style::new());
        }
        line(f, 2, 0, w - 16, "Prompt", view::home_key());
        line(f, 0, 1, w, &"─".repeat(w as usize), RULE);
    } else {
        let right = current(&data.panes.right).cloned();
        let status = left.as_ref().map(|t| label(t, &data.rows)).unwrap_or_default();
        let place = match &right {
            Some(Tab::Terminal { tab }) => data.editors.get(tab).map(|e| format!("About {}, line {}", e.file, e.line)),
            _ => None,
        };
        let focus = &app.frame.focus;
        let review = focus.mode == Some(Focus::Review);
        let x = if review && w >= 100 { 30 } else { 0 };
        if x > 0 {
            let start = (focus.index + 1).saturating_sub((h - 7) as usize);
            for (i, file) in focus.files.iter().enumerate().skip(start).take((h - 7) as usize) {
                let y = 2 + (i - start) as u16;
                let style = if i == focus.index { view::home_key() } else { view::HOME_META };
                line(f, 1, y, x - 2, &file.name, style);
                app.frame.targets.push((Rect::new(0, y, x, 1), Target::File(i)));
            }
        }
        line(f, 2, 0, w - 16, if review { "Review" } else { "Code" }, view::home_key());
        line(f, 0, 1, w, &"─".repeat(w as usize), RULE);
        tools(app, f, Rect::new(x, 0, w - x, h - 4), right.as_ref(), true);
        app.frame.targets.push((Rect::new(0, h - 4, w, 4), Target::Strip(true)));
        if app.decision().is_some() {
            decision::draw(app, f);
        } else {
            line(f, 2, h - 4, w - 4, &status, view::HOME_TEXT);
            let note = &app.frame.focus.note;
            line(
                f,
                2,
                h - 3,
                w - 4,
                if !note.is_empty() { note } else { place.as_deref().unwrap_or("") },
                view::HOME_META,
            );
            if !app.frame.right {
                app.input.draw_field(f, Rect::new(2, h - 2, w - 4, 1));
            } else {
                let hint = if app.input.text.is_empty() {
                    format!("❯ Ask {}", app.session.agent)
                } else {
                    format!("❯ {}", app.input.text)
                };
                line(f, 2, h - 2, w - 4, &hint, view::HOME_META);
            }
            line(
                f,
                2,
                h - 1,
                w - 4,
                if app.frame.right { "⌃Q J  Write to the agent" } else { "⌃Q K  Back to the terminal" },
                view::HOME_META,
            );
        }
    }
    line(f, w - 13, 0, 12, "Everything", view::HOME_META);
    app.frame.targets.push((Rect::new(w - 13, 0, 12, 1), Target::Focus));
}
