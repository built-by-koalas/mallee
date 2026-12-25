//! Only the unsent field and selection belong to this window.
use super::*;
use crate::compose::Composer;
use mallee::api::inbox::{Edit, Group, Task};

#[derive(Default)]
pub(super) struct Local {
    selected: Option<u32>,
    add: Option<Composer>,
    saving: Option<mpsc::Receiver<Result<Reply, String>>>,
    note: String,
}
impl Local {
    fn index(&self, rows: &[Task]) -> usize {
        rows.iter().position(|r| Some(r.task.n) == self.selected).unwrap_or(0)
    }
}

pub(super) fn read(backend: &mut Backend, root: &str, panes: &Panes) -> Result<Vec<Task>, String> {
    if !panes.right_open
        || !panes.right.panes.iter().any(|p| matches!(p.tabs.get(p.current as usize), Some(Tab::Page { page: Page::Tasks })))
    {
        return Ok(vec![]);
    }
    let Reply::Tasks(rows) = backend.execute(Command::Tasks { checkout: root.into() })? else { unreachable!() };
    Ok(rows)
}

impl App {
    fn on_tasks(&self) -> bool {
        self.frame.right
            && self
                .frame
                .data
                .as_ref()
                .is_some_and(|d| d.panes.right_open && matches!(current(&d.panes.right), Some(Tab::Page { page: Page::Tasks })))
    }
    pub(crate) fn task_paste(&mut self, text: &str) -> bool {
        if !self.uses_frame() || !self.on_tasks() || self.frame.picker.is_some() {
            return false;
        }
        if self.frame.tasks.saving.is_none()
            && let Some(field) = &mut self.frame.tasks.add
        {
            field.insert(&text.replace(['\r', '\n'], " "));
        }
        true
    }
    pub(super) fn task_tick(&mut self) {
        let l = &mut self.frame.tasks;
        let Some(rx) = &l.saving else { return };
        match rx.try_recv() {
            Ok(Ok(Reply::Accepted)) => {
                l.add = None;
                l.note.clear()
            }
            Ok(Err(e)) => l.note = e,
            Err(mpsc::TryRecvError::Empty) => return,
            _ => l.note = "Check the task before trying again.".into(),
        }
        l.saving = None;
        self.session.dirty = true;
    }
    fn edit_task(&mut self, action: Edit) {
        let (tx, rx) = mpsc::channel();
        self.frame.tasks.saving = Some(rx);
        let checkout = self.checkout().to_string_lossy().into_owned();
        self.request_frame(Request::Execute(Box::new(Command::Task { checkout, action }), tx));
    }
    pub(super) fn tasks_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if !self.on_tasks() || self.keys.starts_panes(key) || self.keys.starts_workspace(key) {
            return false;
        }
        let l = &mut self.frame.tasks;
        if l.saving.is_some() {
            return true;
        }
        self.session.dirty = true;
        l.note.clear();
        if let Err(error) = &self.frame.data.as_ref().unwrap().tasks {
            match key.code {
                Esc | Char('q') if l.add.is_none() => return false,
                Esc => l.add = None,
                Enter => self.request_frame(Request::Refresh),
                Char('c') if l.add.is_none() => {
                    l.note = crate::compose::copy(error).map_or_else(|err| err, |_| "Copied.".into());
                }
                _ => {}
            }
            return true;
        }
        if let Some(field) = &mut l.add {
            match key.code {
                Esc => l.add = None,
                Enter => {
                    let what = field.text.trim().to_owned();
                    if !what.is_empty() {
                        self.edit_task(Edit::AddTask { what });
                    }
                }
                code => field.field_key(code),
            }
            return true;
        }
        if matches!(key.code, Esc | Char('q')) {
            return false;
        }
        let d = self.frame.data.as_ref().unwrap();
        let Ok(rows) = &d.tasks else { return true };
        if key.code == Char('a') {
            l.add = Some(Composer::default());
            return true;
        }
        let i = l.index(rows);
        let Some(r) = rows.get(i) else { return true };
        let n = r.task.n;
        match key.code {
            Up | Char('k') => l.selected = Some(rows[i.saturating_sub(1)].task.n),
            Down | Char('j') => l.selected = Some(rows[(i + 1).min(rows.len() - 1)].task.n),
            Enter => {
                if let Some(run) = &r.run {
                    self.frame_choose(Target::Open(super::Tab::Run { run: run.clone() }))
                } else if let Some(t) = &r.thread {
                    self.frame_choose(Target::Open(super::Tab::Thread(t.clone())))
                } else {
                    l.note = r.task.what.clone()
                }
            }
            Char('x') => {
                self.edit_task(if r.task.done { Edit::ReopenTask { n } } else { Edit::Done { n, result: String::new() } })
            }
            Char('g' | 'R') => {
                if !self.input.text.is_empty() || !self.input.images.is_empty() {
                    l.note = "Finish your draft first.".into();
                    return true;
                }
                if !matches!(current(&d.panes.left),Some(super::Tab::Thread(t)) if Some(t)==self.frame.observed_thread.as_ref()) {
                    l.note = "Open a thread first.".into();
                    return true;
                }
                let run = key.code == Char('R');
                let text = if run { format!("/repair {}", r.task.what) } else { r.task.what.clone() };
                self.frame_choose(Target::Back);
                self.input.set(text);
                if run {
                    self.preview_run();
                }
            }
            _ => {}
        }
        true
    }
}

pub(super) fn draw(app: &mut App, f: &mut Frame, r: Rect, front: bool) {
    if r.width < 8 || r.height < 8 {
        return;
    }
    let front = front && app.frame.right;
    let l = &app.frame.tasks;
    let x = r.x + 2;
    let w = r.width - 4;
    let y = r.y + 3;
    let end = r.bottom() - 3;
    let rows = match &app.frame.data.as_ref().unwrap().tasks {
        Ok(rows) => rows,
        Err(e) => {
            f.render_widget(ratatui::widgets::Paragraph::new(e.as_str()).style(view::HOME_TEXT)
                .wrap(ratatui::widgets::Wrap { trim: true }), Rect::new(x, y, w, end.saturating_sub(y)));
            if front {
                line(f, x, end, w, &l.note, view::HOME_META);
                if let Some(field) = &l.add {
                    line(f, x, end + 1, w, "Enter Try again   Esc cancel", view::HOME_META);
                    field.draw_field(f, Rect::new(x, end + 2, w, 1));
                } else {
                    line(f, x, end + 1, w, "Enter Try again   c Copy details", view::HOME_META);
                }
            }
            return;
        }
    };
    let i = l.index(rows);
    if rows.is_empty() {
        line(f, x, y, w, "No tasks yet", view::HOME_TEXT);
        line(f, x, y + 1, w, "Write one down, or ask an agent to plan.", view::HOME_META);
    }
    let mut group = None;
    let mut top = y;
    for (j, row) in rows.iter().enumerate().skip((i + 1).saturating_sub(usize::from(end.saturating_sub(y) / 2))) {
        if top >= end {
            break;
        }
        if group != Some(row.group) {
            let name = match row.group {
                Group::Todo => "To do",
                Group::Waiting => "Waiting on you",
                Group::Working => "Working",
                Group::Done => "Done",
            };
            line(f, x, top, w, name, view::HOME_META);
            group = Some(row.group);
            top += 1;
        }
        let t = &row.task;
        let mut text = format!("{} {}", if t.done { "✓" } else { "·" }, t.what);
        if !t.came_to.is_empty() {
            text += &format!("  {}", t.came_to)
        }
        line(f, x, top, w, &text, if front && j == i { view::HOME_TEXT.reversed() } else { view::HOME_TEXT });
        top += 1;
    }
    if !front {
        return;
    }
    line(f, x, end, w, &l.note, view::HOME_META);
    if let Some(field) = &l.add {
        line(f, x, end + 1, w, "Add a task   Enter save   Esc cancel", view::HOME_META);
        field.draw_field(f, Rect::new(x, end + 2, w, 1));
    } else {
        line(f, x, end + 1, w, "a Add a task   Enter open", view::HOME_META);
        if let Some(row) = rows.get(i) {
            let action = if row.task.done { "Not done" } else { "Done" };
            line(f, x, end + 2, w, &format!("g Give to {}  R Run Repair  x {action}", app.session.agent), view::HOME_META)
        }
    }
}
