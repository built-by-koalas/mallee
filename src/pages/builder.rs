use super::{App, Did, Frame, KeyCode, KeyEvent, Kind, Line, Page, Rect, keys};
use mallee::apps::{Draft, Edit, GUIDE, Manifest, Registry};
use mallee::factory::app::{Action as Step, Factory, Task};
use ratatui::{
    layout::{Constraint, Layout},
    style::Stylize,
    widgets::{Paragraph, Wrap},
};
use std::time::{Duration, Instant};

pub(crate) const AGENTS: [Step;4] = [Step::Claude, Step::Codex, Step::Pi, Step::Worker];

struct Builder {
    draft: Draft,
    preview: super::apps::Apps,
    last: Instant,
    chat: bool,
    message: String,
    confirm: bool,
    assignment: Option<usize>,
    failure: bool,
}
pub fn open(app: &mut App) -> Option<Box<dyn Page>> {
    match Registry::open()
        .and_then(|mut reg| reg.draft(None))
        .and_then(|d| Builder::new(d, false))
    {
        Ok(b) => Some(Box::new(b)),
        Err(e) => {
            app.session.note = e;
            None
        }
    }
}

impl Builder {
    fn new(draft: Draft, failure: bool) -> Result<Self, String> {
        let m = draft.preview()?;
        let mut preview = super::apps::Apps::new(vec![m], &Default::default());
        preview.view = draft.simulate(failure)?;
        preview.seek(0);
        preview.detail = true;
        Ok(Self {
            draft,
            preview,
            last: Instant::now(),
            chat: false,
            message: String::new(),
            confirm: false,
            assignment: None,
            failure,
        })
    }
    fn workers(&self) -> impl Iterator<Item = (&Factory, &Task)> {
        self.preview.apps[0].factories.iter().flat_map(|flow| {
            flow.steps
                .iter()
                .filter(|s| s.action.assignable())
                .map(move |s| (flow, s))
        })
    }
    fn update(&mut self, app: &mut App, edit: Option<Edit>) -> bool {
        self.last = Instant::now();
        let result = Registry::open()
            .and_then(|mut reg| reg.draft(edit.map(|op| (self.draft.revision, op))));
        match result {
            Ok(d) if d.revision == self.draft.revision => false,
            Ok(d) => match Self::new(d, self.failure) {
                Ok(mut next) => {
                    next.chat = self.chat;
                    next.message = std::mem::take(&mut self.message);
                    *self = next;
                    true
                }
                Err(e) => {
                    app.session.note = e;
                    true
                }
            },
            Err(e) => {
                app.session.note = e;
                true
            }
        }
    }
}
impl Page for Builder {
    fn draw(&mut self, app: &App, f: &mut Frame, area: Rect) {
        if let Some(at) = self.assignment {
            let mut lines = vec![
                Line::from("Assign agents · draft only").bold(),
                Line::from("↑↓ Step   Esc Back").dark_gray(),
                Line::from("1 Claude   2 Codex   3 Pi   4 External").cyan(),
                Line::default(),
            ];
            let room = usize::from(area.height.saturating_sub(5)).max(1);
            for (i, (flow, step)) in self
                .workers()
                .enumerate()
                .skip((at + 1).saturating_sub(room))
                .take(room)
            {
                let text = Line::from(format!(
                    "{} {:<10} {} · {} · {}",
                    if at == i { "▸" } else { " " },
                    step.action.provider().unwrap_or("external"),
                    step.owner,
                    step.title,
                    flow.title
                ));
                lines.push(if at == i { text.yellow().bold() } else { text });
            }
            f.render_widget(Paragraph::new(lines), area);
            return;
        }
        let narrow = area.width < 80;
        let [left, right] = Layout::horizontal([
            Constraint::Percentage(if narrow {
                if self.chat { 100 } else { 0 }
            } else {
                36
            }),
            Constraint::Fill(1),
        ])
        .areas(area);
        let (left, right) = if narrow {
            (left, right)
        } else {
            let edge = ratatui::widgets::Block::new()
                .borders(ratatui::widgets::Borders::RIGHT)
                .border_style(ratatui::style::Color::Indexed(238));
            f.render_widget(edge, left);
            let gutter = ratatui::layout::Margin::new(1, 0);
            (left.inner(gutter), right.inner(gutter))
        };
        let mut chat = vec![
            Line::from(format!("Build with {}   F2", app.session.agent))
                .cyan()
                .bold(),
            Line::default(),
        ];
        if self.message.is_empty() {
            chat.push(Line::from("Describe the change you want.").dark_gray());
            chat.push(Line::default());
        }
        if app.session.live.is_empty() {
            for factory in &self.preview.apps[0].factories {
                chat.push(Line::from(factory.title.clone()).bold());
                for (i, step) in factory.steps.iter().enumerate() {
                    chat.push(Line::from(format!(
                        "{}  {} · {}",
                        i + 1,
                        step.owner,
                        step.title
                    )));
                }
                chat.push(Line::default());
            }
        }
        for turn in app
            .session
            .live
            .values()
            .rev()
            .filter(|t| matches!(t.kind.as_str(), "asked" | "said"))
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            chat.push(Line::from(format!(
                "{}  {}",
                turn.kind,
                turn.text.chars().take(220).collect::<String>()
            )));
        }
        let [history, input] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(5)]).areas(left);
        f.render_widget(Paragraph::new(chat).wrap(Wrap { trim: false }), history);
        let words = self
            .message
            .chars()
            .rev()
            .take(usize::from(input.width.saturating_sub(4)) * 4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<String>();
        f.render_widget(
            Paragraph::new(format!("› {words}{}", if self.chat { "▏" } else { "" }))
                .wrap(Wrap { trim: false }),
            input,
        );
        if narrow && self.chat {
            return;
        }
        let [header, body] = Layout::vertical([
            Constraint::Length(if right.width < 60 { 7 } else { 5 }),
            Constraint::Fill(1),
        ])
        .areas(right);
        let state = if let Err(e) = Manifest::parse(&self.draft.source) {
            format!("Last valid preview · {e}")
        } else if self.confirm {
            format!(
                "Install {} and grant {:?}? Enter confirms. No commands run.",
                self.preview.apps[0].id, self.preview.apps[0].permissions
            )
        } else {
            format!(
                "Preview   ·   revision {}   ·   {}   ·   F2 Chat\n1 Blank   2 Starter   e Edit current   u Undo\na Agents   f Failure   p Success   w Web   I Install",
                self.draft.revision,
                if self.failure {
                    "Simulated failure"
                } else {
                    "Simulated success"
                }
            )
        };
        f.render_widget(
            Paragraph::new(state).wrap(Wrap { trim: false }).block(
                ratatui::widgets::Block::new()
                    .borders(ratatui::widgets::Borders::BOTTOM)
                    .border_style(ratatui::style::Color::Indexed(238)),
            ),
            header,
        );
        self.preview.render(f, body, true);
    }
    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did {
        if let Some(at) = self.assignment {
            let count = self.workers().count();
            match key.code {
                KeyCode::Esc => self.assignment = None,
                KeyCode::Up => self.assignment = Some(at.saturating_sub(1)),
                KeyCode::Down => self.assignment = Some((at + 1).min(count.saturating_sub(1))),
                KeyCode::Char(c @ '1'..='4') => {
                    let agent = AGENTS[c as usize - '1' as usize];
                    let edit = self.workers().nth(at).map(|(f, s)| Edit::Assign {
                        factory: f.id.clone(),
                        step: s.id.clone(),
                        agent,
                    });
                    if self.update(app, edit) {
                        self.assignment = Some(at);
                    }
                }
                _ => {}
            }
            return Did::Kept;
        }
        if key.code == KeyCode::F(2) {
            self.chat = !self.chat;
            self.confirm = false;
            return Did::Kept;
        }
        if self.chat {
            match key.code {
                KeyCode::Esc => self.chat = false,
                KeyCode::Char('u') if key.modifiers.contains(super::KeyModifiers::CONTROL) => {
                    self.message.clear()
                }
                KeyCode::Char(c) if (key.modifiers - super::KeyModifiers::SHIFT).is_empty() => {
                    self.message.push(c)
                }
                KeyCode::Backspace => {
                    self.message.pop();
                }
                KeyCode::Enter if !self.message.trim().is_empty() => {
                    if !app.input.text.is_empty() || !app.input.images.is_empty() {
                        app.session.note =
                            "Your thread has a draft. Save it before sending from the builder."
                                .into();
                        return Did::Kept;
                    }
                    let text = std::mem::take(&mut self.message);
                    app.input.set(format!(
                        "{GUIDE}\nDraft revision {}. {text}",
                        self.draft.revision
                    ));
                    app.submit();
                }
                _ => {}
            }
            return Did::Kept;
        }
        if self.confirm {
            self.confirm = false;
            let before = self.draft.revision;
            if key.code == KeyCode::Enter
                && !self.unsaved()
                && self.update(app, Some(Edit::Install))
                && self.draft.revision > before
                && self.draft.original == self.draft.source
            {
                return Did::Open(Kind::Apps);
            }
            return Did::Kept;
        }
        match key.code {
            KeyCode::Char('a') => {
                if self.workers().next().is_some() && self.draft.source == self.draft.good {
                    self.assignment = Some(0);
                } else {
                    app.session.note = "Open a valid draft with worker steps first.".into();
                }
            }
            KeyCode::Char('1') => {
                self.update(app, Some(Edit::Blank));
            }
            KeyCode::Char('2') => {
                self.update(app, Some(Edit::Starter));
            }
            KeyCode::Char('e') => {
                self.update(
                    app,
                    Some(Edit::Open {
                        id: app.app_location.0.clone(),
                    }),
                );
            }
            KeyCode::Char('u') => {
                self.update(app, Some(Edit::Undo));
            }
            KeyCode::Char('I') if self.draft.source == self.draft.good => self.confirm = true,
            KeyCode::Char('w') => app.open_app_builder(),
            KeyCode::Char('f' | 'p') => {
                match Self::new(self.draft.clone(), key.code == KeyCode::Char('f')) {
                    Ok(mut next) => {
                        next.message = std::mem::take(&mut self.message);
                        *self = next;
                    }
                    Err(e) => app.session.note = e,
                }
            }
            KeyCode::Tab
            | KeyCode::Up
            | KeyCode::Down
            | KeyCode::Enter
            | KeyCode::Esc
            | KeyCode::Char('v' | '[' | ']') => {
                return self.preview.handle(key.code);
            }
            _ => return Did::Passed,
        }
        Did::Kept
    }
    fn tick(&mut self, app: &mut App) -> (bool, Did) {
        (
            self.last.elapsed() >= Duration::from_secs(2) && self.update(app, None),
            Did::Kept,
        )
    }
    fn paste(&mut self, _app: &mut App, text: &str) {
        if self.chat {
            self.message.push_str(text);
        }
    }
    fn unsaved(&self) -> bool {
        !self.message.is_empty()
    }
    fn leave(&mut self, app: &mut App) -> bool {
        if self.unsaved() {
            app.session.note = "Send or clear the builder message first (F2)".into();
            return false;
        }
        true
    }
    fn hints(&self, app: &App) -> (Line<'static>, Line<'static>) {
        (
            keys(
                app,
                &[
                    ("F2", "chat / preview"),
                    ("tab", "page"),
                    ("enter", "open"),
                    ("esc", "back"),
                ],
            ),
            Line::default(),
        )
    }
}

#[test]
fn shared_preview_preserves_both_messages() {
    crate::plan_comments::alone("shared_preview_preserves_both_messages", || {
        let (mut app, _) = crate::plan_comments::app();
        app.input.set("thread draft");
        let mut b = Builder::new(Draft::default(), false).unwrap();
        b.key(&mut app, KeyCode::F(2).into());
        b.paste(&mut app, "builder draft");
        b.key(&mut app, KeyCode::Enter.into());
        assert_eq!(app.input.text, "thread draft");
        Registry::open()
            .unwrap()
            .draft(Some((0, Edit::Starter)))
            .unwrap();
        assert!(b.update(&mut app, None));
        assert_eq!(b.message, "builder draft");
        assert_eq!(b.preview.apps[0].id, "brief");
        assert!(b.unsaved());
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 24)).unwrap();
        terminal.draw(|f| b.draw(&app, f, f.area())).unwrap();
        let page = terminal.backend().to_string();
        assert!(page.contains("Briefs") && page.contains("builder draft"));
        for (width, chat) in [(48, false), (48, true), (160, false)] {
            b.chat = chat;
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 36)).unwrap();
            terminal.draw(|f| b.draw(&app, f, f.area())).unwrap();
            let screen = terminal.backend().to_string();
            assert!(
                screen.contains(if chat {
                    "builder draft"
                } else {
                    "Latest output"
                }),
                "{screen}"
            );
        }
    });
}
