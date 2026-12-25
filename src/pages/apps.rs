use super::{App, Did, Frame, KeyCode, KeyEvent, Kind, Line, Page, Rect, keys};
use mallee::apps::{Action, Layout, Manifest, Permission, Registry, Row, View};
use ratatui::{
    layout::{Constraint, Layout as Split},
    style::{Color, Stylize},
    text::Span,
    widgets::{Paragraph, Wrap},
};
use std::time::{Duration, Instant};

pub(super) struct Apps {
    pub(super) apps: Vec<Manifest>,
    at: usize,
    page: usize,
    pub(super) view: View,
    selected: String,
    query: String,
    searching: bool,
    pub(super) detail: bool,
    versions: bool,
    node: Option<(String, usize)>,
    scroll: u16,
    form: Option<Form>,
    pending: Option<Action>,
    error: String,
    last: Instant,
}

struct Form {
    id: String,
    version: Option<u64>,
    values: Vec<(String, String)>,
    cursor: usize,
}

pub fn open(app: &mut App) -> Option<Box<dyn Page>> {
    let apps = Registry::open().and_then(|r| r.list()).unwrap_or_else(|e| {
        app.session.note = e;
        vec![]
    });
    let mut view = Apps::new(apps, &app.app_location);
    view.selected = app.app_record.clone();
    view.detail = !view.selected.is_empty();
    view.refresh(None);
    Some(Box::new(view))
}

fn graph<'a>(
    lines: &mut Vec<Line<'a>>,
    h: &'a mallee::apps::History,
    focus: Option<usize>,
    compact: bool,
) {
    use mallee::factory::app::Action as Step;
    let steps = &h.stages;
    let edges: Vec<_> = steps
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(i, s)| {
            let label = match s.task.action {
                Step::Review => "Send back",
                Step::Require => "Fail",
                _ => return None,
            };
            let target = s.task.back.as_ref()?;
            let to = steps.iter().position(|t| &t.task.id == target)?;
            Some((i, to, label))
        })
        .collect();
    let passed = steps.iter().filter(|s| s.passed).count();
    lines.push(Line::from(format!("Workflow · {passed} of {}", steps.len())).dark_gray());
    for (i, s) in steps.iter().enumerate() {
        // Keep room for the text even with many returns. Each edge also names its target.
        let mut rails = String::new();
        let mut across = false;
        for &(from, to, _) in edges.iter().take(4) {
            let crossing = across && i > to && i < from;
            rails.push_str(if i == from {
                "╰─"
            } else if i == to {
                "╭─"
            } else if crossing {
                "┼─"
            } else if across {
                "──"
            } else if i > to && i < from {
                "│ "
            } else {
                "  "
            });
            across |= i == from || i == to;
        }
        rails.push_str(if edges.iter().take(4).any(|&(_, to, _)| to == i) {
            "▶ "
        } else if across {
            "─ "
        } else {
            "  "
        });
        let icon = if s.current && h.question.is_some() {
            "◆".yellow()
        } else if s.current {
            "▶".cyan()
        } else if s.passed {
            "✓".green()
        } else {
            "○".dark_gray()
        };
        let task = &s.task;
        let mut text = format!(" {}  {}", i + 1, task.title);
        if s.attempts > 1 {
            text.push_str(&format!(" ×{}", s.attempts));
        }
        let mut name = Span::raw(text);
        if s.current {
            name = name.bold().cyan()
        }
        if focus == Some(i) {
            name = name.reversed()
        }
        let mut row = vec![
            rails.fg(Color::Indexed(246)),
            icon,
            name,
            Span::raw(format!(" · {}", s.provider.unwrap_or(&task.owner))).fg(Color::Indexed(246)),
        ];
        if let Some((_, to, label)) = edges.iter().find(|(from, _, _)| *from == i) {
            row.push(format!("  {label} ↩ {}", to + 1).yellow());
        }
        lines.push(Line::from(row));
        if !compact && i + 1 < steps.len() {
            let mut link = String::new();
            for &(from, to, _) in edges.iter().take(4) {
                link.push_str(if i >= to && i < from { "│ " } else { "  " });
            }
            lines.push(Line::from(vec![
                link.dark_gray(),
                Span::raw("  "),
                if s.passed {
                    "↓".green()
                } else {
                    "↓".dark_gray()
                },
            ]));
        }
    }
    if let Some(s) = focus.and_then(|i| steps.get(i)) {
        lines.push(Line::from(format!("{} · {}   Esc close", s.task.owner, s.task.title)).bold());
        lines.extend(s.task.text.lines().map(Line::from));
    }
}

impl Apps {
    pub(super) fn new(apps: Vec<Manifest>, location: &(String, String)) -> Self {
        let at = apps.iter().position(|m| m.id == location.0).unwrap_or(0);
        let page = apps
            .get(at)
            .and_then(|m| {
                m.pages
                    .iter()
                    .position(|p| p.id == location.1)
                    .or_else(|| m.pages.iter().position(|p| p.id == m.entry))
            })
            .unwrap_or(0);
        Self {
            apps,
            at,
            page,
            view: View {
                revision: 0,
                rows: vec![],
            },
            selected: String::new(),
            query: String::new(),
            searching: false,
            detail: false,
            versions: false,
            node: None,
            scroll: 0,
            form: None,
            pending: None,
            error: String::new(),
            last: Instant::now(),
        }
    }
    fn refresh(&mut self, action: Option<Action>) -> bool {
        self.last = Instant::now();
        let Some(m) = self.apps.get(self.at) else {
            return false;
        };
        if !m.permissions.contains(&Permission::Records) {
            return false;
        }
        let acted = action.is_some();
        match Registry::open().and_then(|mut reg| reg.view(m, action)) {
            Ok(view) => {
                let changed = view.revision != self.view.revision
                    || view.rows.iter().zip(&self.view.rows).any(|(a, b)| {
                        a.work != b.work
                            || a.unavailable != b.unavailable
                            || a.history
                                .iter()
                                .zip(&b.history)
                                .any(|(x, y)| x.live != y.live)
                    });
                self.view = view;
                if acted {
                    self.pending = None;
                    self.form = None;
                    self.error.clear();
                }
                self.seek(0);
                changed
            }
            Err(e) => {
                self.error = e;
                true
            }
        }
    }
    fn filtered(&self) -> Vec<&Row> {
        let term = self.query.to_lowercase();
        self.view
            .rows
            .iter()
            .filter(|r| {
                r.title.to_lowercase().contains(&term)
                    || r.fields.values().any(|v| v.to_lowercase().contains(&term))
            })
            .collect()
    }
    pub(super) fn seek(&mut self, by: isize) {
        let rows = self.filtered();
        let old = rows.iter().position(|r| r.id == self.selected);
        let i = old
            .unwrap_or_default()
            .saturating_add_signed(by)
            .min(rows.len().saturating_sub(1));
        let next = rows.get(i).map(|r| r.id.clone()).unwrap_or_default();
        if next != self.selected {
            self.selected = next;
            self.versions = false;
            self.node = None;
            self.detail = false;
            self.pending = None;
            self.scroll = 0;
        }
    }
    fn row(&self) -> Option<&Row> {
        self.view.rows.iter().find(|r| r.id == self.selected)
    }
    fn text(&mut self) -> Option<&mut String> {
        if self.searching {
            return Some(&mut self.query);
        }
        self.form.as_mut().map(|f| &mut f.values[f.cursor].1)
    }
    pub(super) fn render(&mut self, f: &mut Frame, area: Rect, sample: bool) {
        let Some(m) = self.apps.get(self.at) else {
            f.render_widget(Paragraph::new("No apps installed. Press b to build one. Use mallee apps inspect <folder> and mallee apps install <folder>.").wrap(Wrap{trim:false}),area);
            return;
        };
        let p = &m.pages[self.page];
        let empty = if self.query.is_empty() {
            "No records · n to add one"
        } else {
            "No matches · Esc to clear"
        };
        let records = m.permissions.contains(&Permission::Records);
        let wide = area.width >= 88
            && area.height >= 12
            && self.form.is_none()
            && self.pending.is_none()
            && records;
        let mut area = area;
        if wide {
            let [list, body] =
                Split::horizontal([Constraint::Length(30), Constraint::Fill(1)]).areas(area);
            area = body;
            let rows = self.filtered();
            let mut queue = vec![
                Line::from(format!("{}  ·  {}", p.title, rows.len())).bold(),
                Line::from(format!(
                    "/ Search  {}{}",
                    self.query,
                    if self.searching { "▏" } else { "" }
                ))
                .dark_gray(),
                Line::default(),
            ];
            let room = (list.height as usize - 3) / 3;
            let start = rows
                .iter()
                .position(|r| r.id == self.selected)
                .map_or(0, |i| (i + 1).saturating_sub(room));
            if rows.is_empty() {
                queue.push(Line::from(empty));
            }
            for row in rows.into_iter().skip(start).take(room) {
                let active = self.selected == row.id;
                let text = Line::from(format!("{} {}", if active { "▸" } else { " " }, row.title));
                queue.push(if active { text.cyan().bold() } else { text });
                let status = Line::from(format!("  {}", row.status));
                queue.push(if row.status == "Needs you" {
                    status.yellow()
                } else {
                    status.fg(Color::Indexed(246))
                });
                queue.push(Line::default());
            }
            f.render_widget(
                Paragraph::new(queue).block(
                    ratatui::widgets::Block::new()
                        .borders(ratatui::widgets::Borders::RIGHT)
                        .border_style(Color::Indexed(238)),
                ),
                list,
            );
            area.x += 2;
            area.width -= 2;
        }
        let mut tabs = vec![Span::raw(format!("{}   ", m.name)).bold()];
        for page in &m.pages {
            let label = Span::raw(format!("{}   ", page.title));
            tabs.push(if page.id == p.id {
                label.cyan().underlined()
            } else {
                label.fg(Color::Indexed(246))
            });
        }
        let mut lines = vec![Line::from(tabs), Line::default()];
        if !self.error.is_empty() {
            lines.push(Line::from(self.error.clone()).red());
        }
        lines.extend(p.text.lines().map(Line::from));
        let wrap = Wrap { trim: false };
        let mut cursor = None;
        if !records {
            if p.text.is_empty() {
                lines.push(Line::from("This page is empty.").dark_gray());
            }
        } else if let Some(form) = &self.form {
            lines.push(
                Line::from(if form.version.is_some() {
                    "Edit record"
                } else {
                    "New record"
                })
                .bold(),
            );
            for (i, (k, v)) in form.values.iter().enumerate() {
                let line = Line::from(format!(
                    "{k}  {v}{}",
                    if i == form.cursor { "▏" } else { "" }
                ));
                lines.push(if i == form.cursor { line.cyan() } else { line });
                if i == form.cursor {
                    cursor = Some(
                        Paragraph::new(lines.clone())
                            .wrap(wrap)
                            .line_count(area.width),
                    );
                }
            }
        } else if let Some(r) = self.row().filter(|_| self.detail || wide) {
            lines.push(Line::from(vec![
                Span::raw(r.title.clone()).bold(),
                Span::raw(format!("  ·  {}", r.status)).fg(if r.status == "Needs you" {
                    Color::Yellow
                } else {
                    Color::Cyan
                }),
            ]));
            if let Some(Action::Start { factory, .. }) = &self.pending
                && let Some(flow) = m.factories.iter().find(|a| a.id == *factory)
            {
                lines.push(Line::from(format!(
                    "{} · {} retries",
                    flow.title, flow.retries
                )));
                if flow.steps.iter().any(|s| s.action.provider().is_some()) {
                    lines.push(
                        Line::from(
                            "Sends input and previous results to the listed agents · uses your accounts",
                        )
                        .yellow(),
                    );
                }
                lines.push(Line::from("Enter to start · Esc to cancel").yellow());
                for step in &flow.steps {
                    lines.push(Line::from(format!(
                        "{} · {} · {:?} · {}  {}",
                        step.title,
                        step.owner,
                        step.action,
                        step.text,
                        step.back.as_deref().unwrap_or("")
                    )));
                }
            } else {
                if !self.detail && wide {
                    lines.push(Line::from("Enter  Open record").dark_gray());
                }
                for (i, id) in p
                    .actions
                    .iter()
                    .enumerate()
                    .filter(|_| self.detail && !sample)
                {
                    if let Some(a) = m.factories.iter().find(|a| a.id == *id) {
                        lines.push(Line::from(format!("{}  Preview {}", i + 1, a.title)).yellow());
                    }
                }
                for (k, v) in &r.fields {
                    lines.push(Line::from(vec![
                        Span::raw(format!("{k:<12}")).fg(Color::Indexed(246)),
                        Span::raw(v.clone()),
                    ]));
                }
                for problem in &r.unavailable {
                    lines.push(Line::from(problem.clone()).red());
                }
                for work in &r.work {
                    lines.push(
                        Line::from(format!("{} · {} · {}", work.title, work.branch, work.state))
                            .bold(),
                    );
                    lines.push(Line::from(work.checkout.clone()));
                    lines.push(Line::from("a Agent   t Terminal   d Review").yellow());
                    for agent in &work.agents {
                        lines.push(Line::from(format!(
                            "{} · {}",
                            agent.name, agent.choice.agent
                        )));
                    }
                    if p.layout != Layout::Evidence {
                        lines.extend(work.steps.iter().cloned().map(Line::from));
                    }
                    if p.layout != Layout::Timeline {
                        lines.extend(work.evidence.iter().flat_map(|s| s.lines()).map(Line::from));
                    }
                    lines.extend(work.decisions.iter().cloned().map(Line::from));
                }
                for h in &r.history {
                    if h.question.is_none() {
                        lines.push(Line::default());
                        lines.push(Line::from(format!("{}  ·  {}", h.title, h.status)).bold());
                    }

                    let focus = self
                        .node
                        .as_ref()
                        .filter(|(id, _)| id == &h.id)
                        .map(|(_, i)| *i);
                    if p.layout != Layout::Evidence && (h.question.is_none() || focus.is_some()) {
                        graph(&mut lines, h, focus, area.height < 27 && h.live.is_none());
                    }
                    if let Some(text) = &h.live {
                        lines.push(Line::from(format!("● Live · {}", h.status)).cyan().bold());
                        lines.extend(text.lines().map(Line::from));
                        if text.is_empty() {
                            lines.push(Line::from("Waiting for first words…").dark_gray());
                        }
                    }
                    if p.layout != Layout::Timeline {
                        for (i, v) in h.artifacts.iter().enumerate().rev() {
                            let latest = i + 1 == h.artifacts.len();
                            if !latest && !self.versions && p.layout != Layout::Evidence {
                                break;
                            }
                            let who = h.producers.get(&i).map_or("", String::as_str);
                            lines.push(Line::default());
                            lines.push(
                                Line::from(format!(
                                    "{}  ·  v{}  {}",
                                    if latest {
                                        "Latest output"
                                    } else {
                                        "Earlier output"
                                    },
                                    i + 1,
                                    who
                                ))
                                .cyan()
                                .bold(),
                            );
                            lines.extend(v.lines().map(Line::from));
                        }
                        if h.artifacts.len() > 1 && p.layout != Layout::Evidence {
                            lines.push(
                                Line::from(if self.versions {
                                    "v  Hide previous versions"
                                } else {
                                    "v  Compare previous versions"
                                })
                                .cyan(),
                            );
                        }
                    }
                    if let Some(question) = &h.question {
                        lines.push(Line::default());
                        lines.push(
                            Line::from(if sample {
                                format!("◆  {}  ·  Simulated review", h.title)
                            } else {
                                format!("◆  {}  ·  Review in Inbox   i", h.title)
                            })
                            .yellow()
                            .bold(),
                        );
                        lines.push(Line::from(question.clone()));
                        if p.layout != Layout::Evidence && focus.is_none() {
                            lines.push(Line::default());
                            graph(&mut lines, h, focus, true);
                        }
                    }
                    lines.extend(
                        h.decisions
                            .iter()
                            .rev()
                            .cloned()
                            .map(|v| Line::from(v).yellow()),
                    );
                    if p.layout != Layout::Evidence {
                        if p.layout == Layout::Timeline || self.versions {
                            lines.push(Line::default());
                            lines.extend(h.events.iter().cloned().map(Line::from));
                        }
                    }
                }
            }
        } else {
            lines.push(Line::from(format!(
                "Search  {}{}",
                self.query,
                if self.searching { "▏" } else { "" }
            )));
            let rows = self.filtered();
            if rows.is_empty() {
                lines.push(Line::from(empty));
            }
            let room = (area.height as usize).saturating_sub(lines.len()).max(1);
            let start = rows
                .iter()
                .position(|r| r.id == self.selected)
                .map_or(0, |i| (i + 1).saturating_sub(room));
            for row in rows.into_iter().skip(start) {
                let line = Line::from(format!("{} · {}", row.title, row.status));
                lines.push(if row.id == self.selected {
                    line.cyan().bold()
                } else {
                    line
                });
            }
        }
        let block = Paragraph::new(lines);
        if !records || self.detail || wide || self.form.is_some() {
            let block = block.wrap(wrap);
            let height = usize::from(area.height);
            let offset = if let Some(end) = cursor {
                end.saturating_sub(height)
            } else {
                let limit = block.line_count(area.width).saturating_sub(height);
                usize::from(self.scroll).min(limit)
            };
            let scroll = u16::try_from(offset).unwrap_or(u16::MAX);
            f.render_widget(block.scroll((scroll, 0)), area);
            self.scroll = scroll;
        } else {
            f.render_widget(block, area);
        }
    }
    pub(super) fn handle(&mut self, key: KeyCode) -> Did {
        if key == KeyCode::Char('b')
            && !self.searching
            && self.form.is_none()
            && self.pending.is_none()
        {
            return Did::Open(Kind::Builder);
        }
        if self.apps.is_empty() {
            return Did::Passed;
        }
        if self.searching || self.form.is_some() {
            match key {
                KeyCode::Esc => {
                    if self.searching {
                        self.query.clear();
                        self.seek(0);
                    }
                    self.searching = false;
                    self.scroll = 0;
                    self.form = None;
                    self.error.clear();
                }
                KeyCode::BackTab if let Some(f) = &mut self.form => {
                    f.cursor = (f.cursor + f.values.len() - 1) % f.values.len()
                }
                KeyCode::Tab if let Some(f) = &mut self.form => {
                    f.cursor = (f.cursor + 1) % f.values.len()
                }
                KeyCode::Enter if self.searching => self.searching = false,
                KeyCode::Enter if let Some(f) = &self.form => {
                    let id = f.id.clone();
                    let title = f.values[0].1.clone();
                    let fields = f.values[1..].iter().cloned().collect();
                    let act = match f.version {
                        None => Action::Create {
                            id: id.clone(),
                            title,
                            fields,
                        },
                        Some(version) => Action::Update {
                            id: id.clone(),
                            version,
                            title,
                            fields,
                        },
                    };
                    self.refresh(Some(act));
                    if self.form.is_none() {
                        self.query.clear();
                        self.scroll = 0;
                        self.selected = id;
                        self.detail = true;
                    }
                }
                KeyCode::Backspace => {
                    if let Some(v) = self.text() {
                        v.pop();
                    }
                }
                KeyCode::Char(c) => {
                    if let Some(v) = self.text() {
                        v.push(c);
                    }
                }
                _ => {}
            }
            if self.searching {
                self.seek(0);
            }
            return Did::Kept;
        }
        if self.pending.is_some() {
            match key {
                KeyCode::Esc => {
                    self.pending = None;
                    self.scroll = 0;
                    self.error.clear();
                }
                KeyCode::Enter => {
                    let action = self.pending.take();
                    self.refresh(action);
                    self.scroll = 0;
                }
                KeyCode::Down => self.scroll = self.scroll.saturating_add(1),
                KeyCode::Up => self.scroll = self.scroll.saturating_sub(1),
                _ => {}
            }
            return Did::Kept;
        }
        let m = &self.apps[self.at];
        let records = m.permissions.contains(&Permission::Records);
        match key {
            KeyCode::Char('n' | 'e') if records => {
                if key == KeyCode::Char('e') && self.row().is_none() {
                    return Did::Kept;
                }
                let old = self.row().filter(|_| key == KeyCode::Char('e'));
                let mut values = vec![(
                    "Title".into(),
                    old.map_or(String::new(), |r| r.title.clone()),
                )];
                let mut fields = old.map(|r| r.fields.clone()).unwrap_or_default();
                for k in &m.pages[self.page].fields {
                    values.push((k.clone(), fields.remove(k).unwrap_or_default()));
                }
                values.extend(fields);
                let id = match old {
                    Some(r) => r.id.clone(),
                    None => match random() {
                        Ok(v) => v,
                        Err(e) => {
                            self.error = e;
                            return Did::Kept;
                        }
                    },
                };
                let version = old.map(|r| r.version);
                self.scroll = 0;
                self.form = Some(Form {
                    id,
                    version,
                    values,
                    cursor: 0,
                });
            }
            KeyCode::Esc if self.node.take().is_some() => {}
            KeyCode::Esc if self.detail => {
                self.detail = false;
                self.scroll = 0;
            }
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.seek(0);
            }
            KeyCode::Left | KeyCode::Right => {
                let i = if key == KeyCode::Left {
                    (self.at + self.apps.len() - 1) % self.apps.len()
                } else {
                    (self.at + 1) % self.apps.len()
                };
                let location = (self.apps[i].id.clone(), String::new());
                *self = Self::new(std::mem::take(&mut self.apps), &location);
                self.refresh(None);
            }
            KeyCode::Tab => {
                self.node = None;
                self.page = (self.page + 1) % m.pages.len();
                self.scroll = 0;
            }
            KeyCode::Down if self.detail || !records => self.scroll = self.scroll.saturating_add(1),
            KeyCode::Up if self.detail || !records => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::Down => self.seek(1),
            KeyCode::Up => self.seek(-1),
            KeyCode::Enter if self.row().is_some() => self.detail = true,
            KeyCode::Char('/') if records => {
                self.detail = false;
                self.searching = true;
            }
            KeyCode::Char('[' | ']')
                if self.detail && m.pages[self.page].layout != Layout::Evidence =>
            {
                if let Some(h) = self.row().and_then(|r| r.history.first())
                    && !h.stages.is_empty()
                {
                    let n = h.stages.len();
                    let i = self
                        .node
                        .as_ref()
                        .filter(|(id, _)| id == &h.id)
                        .map(|(_, i)| *i);
                    let at = match key {
                        KeyCode::Char('[') => (i.unwrap_or(0) + n - 1) % n,
                        _ => (i.map_or(0, |v| v + 1)) % n,
                    };
                    self.node = Some((h.id.clone(), at));
                    self.scroll = 0;
                }
            }
            KeyCode::Char('v') if self.detail => {
                self.versions = !self.versions;
                self.scroll = 0;
            }
            KeyCode::Char('i') => return Did::Open(Kind::Inbox),
            KeyCode::Char('s') if self.detail => {
                if let Some(r) = self.row()
                    && let Some(h) = r.history.iter().find(|h| h.active)
                {
                    self.refresh(Some(Action::Stop {
                        id: r.id.clone(),
                        run: h.id.clone(),
                    }));
                }
            }
            KeyCode::Char(c @ '1'..='9') if self.detail => {
                if let Some(r) = self.row()
                    && let Some(factory) = m.pages[self.page].actions.get(c as usize - '1' as usize)
                    && let Some(stamp) = r.previews.get(factory)
                {
                    match random() {
                        Ok(request) => {
                            self.pending = Some(Action::Start {
                                origin_thread: None,
                                id: r.id.clone(),
                                factory: factory.clone(),
                                stamp: stamp.clone(),
                                request,
                            });
                            self.scroll = 0;
                        }
                        Err(e) => self.error = e,
                    }
                }
            }
            _ => return Did::Passed,
        }
        Did::Kept
    }
}

fn random() -> Result<String, String> {
    getrandom::u64()
        .map(|v| format!("{v:016x}"))
        .map_err(|e| e.to_string())
}

impl Page for Apps {
    fn draw(&mut self, _: &App, f: &mut Frame, area: Rect) {
        self.render(f, area, false);
    }
    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did {
        if key
            .modifiers
            .intersects(super::KeyModifiers::CONTROL | super::KeyModifiers::ALT)
        {
            return Did::Passed;
        }
        if self.detail
            && self.form.is_none()
            && self.pending.is_none()
            && let Some(w) = self.row().and_then(|r| r.work.first())
        {
            if key.code == KeyCode::Char('d')
                && let Some(slug) = &w.review
            {
                return Did::Review {
                    checkout: w.checkout.clone().into(),
                    slug: slug.clone(),
                };
            }
            if let KeyCode::Char(c @ ('a' | 't')) = key.code {
                for a in w.agents.iter().rev() {
                    let pane = a.pane.as_ref().filter(|id| {
                        app.sidebar
                            .panes
                            .iter()
                            .any(|p| p.id == **id && p.factory == w.id)
                    });
                    if c == 't'
                        && let Some(pane) = pane
                    {
                        return Did::Terminal {
                            at: None,
                            pane: pane.clone(),
                        };
                    }
                    if c == 'a' && (pane.is_some() || a.conversation.is_some()) {
                        return Did::Thread {
                            pane: pane.cloned().unwrap_or_default(),
                            conversation: a.conversation.clone().unwrap_or_default(),
                            folder: w.checkout.clone(),
                        };
                    }
                }
                app.session.note = "No matching agent or terminal is available".into();
                return Did::Kept;
            }
        }
        self.handle(key.code)
    }
    fn paste(&mut self, _: &mut App, text: &str) {
        if let Some(v) = self.text() {
            v.push_str(text);
        }
        if self.searching {
            self.seek(0);
        }
    }
    fn streaming(&self) -> bool {
        self.view
            .rows
            .iter()
            .any(|r| r.history.iter().any(|h| h.live.is_some()))
    }
    fn tick(&mut self, _: &mut App) -> (bool, Did) {
        let interval = if self.streaming() {
            Duration::from_millis(60)
        } else {
            Duration::from_secs(2)
        };
        (
            self.last.elapsed() >= interval && self.refresh(None),
            Did::Kept,
        )
    }
    fn hints(&self, app: &App) -> (Line<'static>, Line<'static>) {
        let hints: &[(&str, &str)] = if self.apps.is_empty() {
            &[("b", "build")]
        } else if !self.apps[self.at]
            .permissions
            .contains(&Permission::Records)
        {
            &[
                ("b", "build"),
                ("←→", "app"),
                ("tab", "page"),
                ("↑↓", "scroll"),
            ]
        } else if self.searching {
            &[("enter", "filter"), ("esc", "clear")]
        } else if self.form.is_some() {
            &[("tab", "field"), ("enter", "save"), ("esc", "cancel")]
        } else if self.pending.is_some() {
            &[("enter", "start"), ("esc", "cancel"), ("↑↓", "scroll")]
        } else if self.detail {
            &[
                ("tab", "page"),
                ("[]", "step"),
                ("v", "versions"),
                ("e", "edit"),
                ("i", "Inbox"),
                ("s", "stop latest"),
                ("esc", "back"),
            ]
        } else {
            &[
                ("b", "build"),
                ("←→", "app"),
                ("tab", "page"),
                ("/", "search"),
                ("n", "new"),
                ("enter", "open"),
            ]
        };
        (keys(app, hints), Line::default())
    }
    fn leave(&mut self, app: &mut App) -> bool {
        if self.form.is_some() {
            app.session.note = "Save or cancel the record first".into();
            return false;
        }
        if let Some(m) = self.apps.get(self.at) {
            app.app_record = if self.detail {
                self.selected.clone()
            } else {
                String::new()
            };
            app.app_location = (m.id.clone(), m.pages[self.page].id.clone());
        }
        true
    }
}

#[test]
fn record_round_trip() {
    crate::plan_comments::alone("record_round_trip", || {
        mallee::apps::run(&[
            "apps".into(),
            "install".into(),
            concat!(env!("CARGO_MANIFEST_DIR"), "/examples/apps/brief").into(),
            "--grant".into(),
        ])
        .unwrap();
        let mut a = Apps::new(
            Registry::open().unwrap().list().unwrap(),
            &Default::default(),
        );
        for key in [
            KeyCode::Char('n'),
            KeyCode::Char('A'),
            KeyCode::Tab,
            KeyCode::Char('b'),
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Char('/'),
            KeyCode::Char('b'),
            KeyCode::Enter,
            KeyCode::Enter,
            KeyCode::Char('1'),
        ] {
            a.handle(key);
        }
        assert!(a.pending.is_some(), "{}", a.error);
        for w in [32, 120] {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, 22)).unwrap();
            terminal.draw(|f| a.render(f, f.area(), false)).unwrap();
            assert!(terminal.backend().to_string().contains("Write"));
        }
        a.handle(KeyCode::Enter);
        assert_eq!(a.row().unwrap().status, "Waiting for Writer");
        a.handle(KeyCode::Char('e'));
        a.text().unwrap().push('z');
        a.refresh(None);
        assert_eq!(a.text().unwrap(), "Az");
        a.handle(KeyCode::Esc);
        a.handle(KeyCode::Char('s'));
        assert_eq!(a.row().unwrap().status, "Stopped");
        let mut screen =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(38, 10)).unwrap();
        let mut draw = |a: &mut Apps| {
            screen.draw(|f| a.render(f, f.area(), false)).unwrap();
            screen.backend().to_string()
        };
        a.scroll = u16::MAX;
        assert!(draw(&mut a).contains("Stopped"));
        for key in [KeyCode::Esc, KeyCode::Char('/'), KeyCode::Char('z')] {
            a.handle(key);
        }
        assert!(draw(&mut a).contains("No matches"));
        a.handle(KeyCode::Esc);
        assert!(a.row().is_some());
        a.handle(KeyCode::Char('n'));
        a.text().unwrap().push_str(&("word ".repeat(120) + "Tail"));
        assert!(draw(&mut a).contains("Tail"));
        a.handle(KeyCode::Tab);
        assert!(draw(&mut a).contains("notes"));
        a.handle(KeyCode::BackTab);
        assert!(draw(&mut a).contains("Tail"));
    });
}
