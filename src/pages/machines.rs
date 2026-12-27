//! Machines uses the same observation as the sidebar, including the last readable remote rows.
use super::{Did, Frame, KeyCode, KeyEvent, Line, Page, Rect};
use crate::{App, Hit, view};
use mallee::api::ThreadKey;

pub fn open(app: &mut App) -> Option<Box<dyn Page>> {
    app.layout
        .new_layout
        .then(|| Box::new(Machines::default()) as Box<dyn Page>)
}

#[derive(Default)]
struct Machines {
    cursor: usize,
    expanded: Option<String>,
    rows: Vec<(String, Open)>,
}
enum Open {
    Machine(String),
    Project(String),
    RemoteNew(String),
    Thread(ThreadKey),
    Add,
    Offline,
}
fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl Machines {
    fn choose(&mut self, app: &mut App) -> Did {
        let Some((_, what)) = self.rows.get(self.cursor) else {
            return Did::Kept;
        };
        match what {
            Open::Machine(id) => {
                self.expanded = (self.expanded.as_ref() != Some(id)).then(|| id.clone())
            }
            Open::RemoteNew(project) => return Did::RemoteNew(project.clone()),
            Open::Thread(t) => app.machine_thread(t.clone()),
            Open::Project(path) => app.go_there(&format!("project:{path}")),
            Open::Add => app.pending_projects = Some(crate::projects::Start::Folder),
            Open::Offline => app.session.note = "No answer. Your words are kept.".into(),
        }
        Did::Kept
    }
}
impl Page for Machines {
    fn draw(&mut self, app: &App, f: &mut Frame, area: Rect) {
        let Some((machines, side)) = app.machine_data() else {
            return;
        };
        self.rows.clear();
        for (i, m) in machines.iter().enumerate() {
            let here = i == 0;
            let title = if here { "This Mac" } else { &m.name };
            let sign = if m.answers { "●" } else { "○" };
            let count = m.threads.len();
            let state = if !m.answers {
                match m.since {
                    Some(at) => format!("No answer since {}", view::clock(at as i64)),
                    None => "Connecting…".to_owned(),
                }
            } else if count == 1 {
                "1 thread".into()
            } else {
                format!("{count} threads")
            };
            let projects = m
                .projects
                .iter()
                .map(|p| name(p))
                .collect::<Vec<_>>()
                .join(", ");
            let state_width = Line::from(state.as_str()).width();
            let left = view::cut(
                &format!("{sign} {title}   {projects}"),
                (area.width as usize).saturating_sub(state_width + 5),
            );
            let gap = (area.width as usize)
                .saturating_sub(Line::from(left.as_str()).width() + state_width + 3);
            self.rows.push((
                format!("{left}{}{state}", " ".repeat(gap)),
                Open::Machine(m.name.clone()),
            ));
            if self.expanded.as_ref() != Some(&m.name) {
                continue;
            }
            for path in &m.projects {
                self.rows.push((
                    if here { format!("   {}", name(path)) } else { format!("   + New thread · {path}") },
                    if here {
                        Open::Project(path.clone())
                    } else if m.answers {
                        Open::RemoteNew(format!("@{}/{path}", m.name))
                    } else {
                        Open::Offline
                    },
                ));
            }
            let mut threads = m.threads.iter().collect::<Vec<_>>();
            threads.sort_by_key(|t| &t.cwd);
            let mut previous = None;
            for t in threads {
                if previous != Some(&t.cwd) {
                    self.rows.push((format!("   {}", t.cwd.strip_prefix(&format!("@{}/", m.name)).unwrap_or(&t.cwd)), Open::Machine(m.name.clone())));
                    previous = Some(&t.cwd);
                }
                let label = side
                    .iter()
                    .find(|r| r.thread.as_ref() == Some(t))
                    .map_or(t.id.as_str(), |r| r.name.as_str());
                self.rows.push((
                    format!("     {} · {label}", t.agent),
                    if m.answers {
                        Open::Thread(t.clone())
                    } else {
                        Open::Offline
                    },
                ));
            }
            if here {
                self.rows.push(("   + Add a project".into(), Open::Add))
            }
        }
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
        let n = area.height.saturating_sub(2) as usize;
        if area.height >= 2 {
            for (dy, text) in ["Add · mallee machine add NAME USER@HOST", "Check · mallee machine check NAME · requires trusted SSH"].iter().enumerate() {
                view::put(f, area.x, area.y + n as u16 + dy as u16, area.width, Line::styled(*text, view::HOME_META));
            }
        }
        let start = (self.cursor + 1).saturating_sub(n);
        for (i, (label, _)) in self.rows.iter().enumerate().skip(start).take(n) {
            let y = area.y + (i - start) as u16;
            let selected = i == self.cursor;
            let style = if selected {
                view::HOME_TEXT.bg(view::HOME_SELECTED)
            } else {
                view::HOME_TEXT
            };
            let prefix = if selected { "▌ " } else { "  " };
            view::put(
                f,
                area.x,
                y,
                area.width,
                Line::styled(format!("{prefix}{label}"), style),
            );
            view::hit(app, area.x, y, area.width, 1, Hit::Page(i as u32));
        }
    }
    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did {
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                self.cursor = (self.cursor + 1).min(self.rows.len().saturating_sub(1))
            }
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Enter => return self.choose(app),
            _ => return Did::Passed,
        }
        Did::Kept
    }
    fn click(&mut self, app: &mut App, n: u32) -> Did {
        self.cursor = n as usize;
        self.choose(app)
    }
}
