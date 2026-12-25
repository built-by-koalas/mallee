use super::{App, Did, Frame, KeyCode, KeyEvent, Line, Page, Rect, keys};
use mallee::apps::{Manifest, Registry};
use ratatui::{style::Stylize, widgets::Paragraph};

struct Apps {
    apps: Vec<Manifest>,
    at: usize,
    page: usize,
}

pub fn open(app: &mut App) -> Option<Box<dyn Page>> {
    let apps = Registry::open().and_then(|r| r.list()).unwrap_or_else(|e| {
        app.session.note = e;
        vec![]
    });
    let at = apps
        .iter()
        .position(|m| m.id == app.app_location.0)
        .unwrap_or(0);
    let mut view = Apps { apps, at, page: 0 };
    view.select(&app.app_location.1);
    Some(Box::new(view))
}

impl Apps {
    fn select(&mut self, id: &str) {
        if let Some(m) = self.apps.get(self.at) {
            self.page = m
                .pages
                .iter()
                .position(|p| p.id == id)
                .or_else(|| m.pages.iter().position(|p| p.id == m.entry))
                .unwrap_or(0);
        }
    }
}

impl Page for Apps {
    fn draw(&mut self, _: &App, f: &mut Frame, area: Rect) {
        let Some(m) = self.apps.get(self.at) else {
            f.render_widget(Paragraph::new("No apps installed. Use mallee apps inspect <folder> and mallee apps install <folder>."),area);
            return;
        };
        let mut lines = vec![
            Line::from(format!("{}   {}/{}", m.name, self.at + 1, self.apps.len())).bold(),
            Line::default(),
        ];
        lines.extend(m.pages.iter().enumerate().map(|(i, p)| {
            if i == self.page {
                Line::from(format!("› {}", p.title)).cyan()
            } else {
                Line::from(format!("  {}", p.title))
            }
        }));
        f.render_widget(Paragraph::new(lines), area);
    }
    fn key(&mut self, _: &mut App, key: KeyEvent) -> Did {
        let Some(m) = self.apps.get(self.at) else {
            return Did::Passed;
        };
        match key.code {
            KeyCode::Left | KeyCode::Right => {
                self.at = if key.code == KeyCode::Left {
                    (self.at + self.apps.len() - 1) % self.apps.len()
                } else {
                    (self.at + 1) % self.apps.len()
                };
                self.select("");
            }
            KeyCode::Up => self.page = self.page.saturating_sub(1),
            KeyCode::Down => self.page = (self.page + 1).min(m.pages.len() - 1),
            _ => return Did::Passed,
        }
        Did::Kept
    }
    fn hints(&self, app: &App) -> (Line<'static>, Line<'static>) {
        (
            keys(app, &[("←→", "app"), ("↑↓", "page"), ("esc", "back")]),
            Line::default(),
        )
    }
    fn leave(&mut self, app: &mut App) -> bool {
        if let Some(m) = self.apps.get(self.at) {
            app.app_location = (m.id.clone(), m.pages[self.page].id.clone());
        }
        true
    }
}
