//! A popup borrows the terminal renderer. Detaching its client leaves the backend program alive.
use super::*;
use mallee::popup::{Entry, Open, Origin};
use ratatui::widgets::{Block, BorderType, Borders, Clear};
use std::time::Instant;

// Shared strip numbers start at one.
const PROGRAM: u32 = 0;
#[derive(Default)]
pub(super) struct Local {
    pub show: bool,
    pub id: Option<String>,
    name: String,
    list: Vec<Entry>,
    index: usize,
    first: usize,
    confirm: Option<(String, String)>,
    error: String,
    pending: Option<mpsc::Receiver<Result<Reply, String>>>,
    check: Option<Instant>,
    area: Rect,
}

impl App {
    pub(crate) fn program_paste(&mut self, text: &str) -> bool {
        if !self.frame.program.show {
            return false;
        }
        self.shell_paste(text);
        true
    }
    fn program_request(&mut self, cmd: Command) {
        let (tx, rx) = mpsc::channel();
        self.frame.program.pending = Some(rx);
        self.request_frame(Request::Execute(Box::new(cmd), tx));
    }
    pub(crate) fn frame_popup(&mut self, name: &str) {
        self.tabs.typing = None;
        self.frame.program = Local { show: true, name: name.into(), ..Local::default() };
        self.request_frame(Request::Cover(true));
        self.launch_program(name.into(), None);
    }
    fn launch_program(&mut self, name: String, trust: Option<String>) {
        let checkout = self.checkout().to_string_lossy().into_owned();
        self.frame.program.name = name.clone();
        self.program_request(if name.is_empty() {
            Command::Popups { checkout }
        } else {
            Command::Popup { checkout, name, agent: self.session.agent.clone(), trust }
        });
    }
    pub(super) fn hide_program(&mut self) {
        if self.frame.program.id.is_some() {
            self.close_shell(PROGRAM);
        }
        self.tabs.typing = None;
        self.frame.program = Local::default();
        self.request_frame(Request::Cover(false));
        self.session.dirty = true;
    }
    pub(super) fn program_tick(&mut self) {
        let p = &mut self.frame.program;
        if !p.show {
            return;
        }
        let Some(rx) = &p.pending else {
            if p.check.is_some_and(|time| Instant::now() >= time) {
                self.program_request(Command::Popups { checkout: self.checkout().to_string_lossy().into_owned() });
            }
            return;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Lost connection to Mallee".into()),
        };
        p.pending = None;
        self.session.dirty = true;
        match result {
            Ok(Reply::Popups(rows)) => {
                if let Some(id) = &p.id {
                    if !rows.iter().any(|r| r.open.as_ref() == Some(id)) {
                        return self.hide_program();
                    }
                    p.check = Some(Instant::now() + Duration::from_secs(2));
                } else {
                    p.list = rows
                }
            }
            Ok(Reply::Popup(Open::Confirm { question, sha256 })) => p.confirm = Some((question, sha256)),
            Ok(Reply::Popup(Open::Terminal { tab })) => {
                p.id = Some(tab.id.clone());
                p.check = Some(Instant::now() + Duration::from_secs(1));
                self.tabs.strip.shared.insert(PROGRAM, tab);
                match self.ensure_shell(PROGRAM) {
                    Ok(session) => self.type_in_shell(session),
                    Err(e) => {
                        self.close_shell(PROGRAM);
                        self.frame.program.id = None;
                        self.frame.program.check = None;
                        self.frame.program.error = e;
                    }
                }
            }
            Ok(Reply::Terminals(_)) => self.hide_program(),
            Ok(_) => unreachable!(),
            Err(e) => {
                p.error = e;
                p.check = None;
            }
        }
    }
    pub(super) fn program_key(&mut self, key: KeyEvent) -> bool {
        if self.keys.starts_panes(key) {
            return false;
        }
        use KeyCode::*;
        let p = &mut self.frame.program;
        if key.code == Esc {
            self.hide_program();
            return true;
        }
        if p.pending.is_some() || p.id.is_some() {
            return true;
        }
        if p.confirm.is_some() {
            match key.code {
                Char('y') | Char('r') => {
                    let name = p.name.clone();
                    let (_, hash) = p.confirm.take().unwrap();
                    self.launch_program(name, Some(hash))
                }
                Char('n') => self.hide_program(),
                _ => {}
            }
        } else {
            match key.code {
                Up | Char('k') => p.index = p.index.saturating_sub(1),
                Down | Char('j') => p.index = (p.index + 1).min(p.list.len().saturating_sub(1)),
                Enter => {
                    if let Some(row) = p.list.get(p.index) {
                        let name = row.name.clone();
                        p.error.clear();
                        self.launch_program(name, None)
                    }
                }
                _ => {}
            }
        }
        self.session.dirty = true;
        true
    }
    pub(super) fn program_mouse(&mut self, event: MouseEvent) {
        let p = &mut self.frame.program;
        let a = p.area;
        let point = (event.column, event.row).into();
        if matches!(event.kind, MouseEventKind::Down(MouseButton::Left)) {
            if !a.contains(point) {
                return self.hide_program();
            }
            if event.row == a.y && event.column >= a.right() - 4 {
                if let Some(tab) = p.id.clone() {
                    self.program_request(Command::Terminal { action: Terminal::Close { tab, sure: false } });
                    return;
                }
                return self.hide_program();
            }
            if p.id.is_none() && p.pending.is_none() {
                let key = if p.confirm.is_some() && event.row == a.y + 4 {
                    if event.column < a.x + 10 { 'r' } else { 'n' }
                } else if p.confirm.is_none() && event.row >= a.y + 2 && event.row < a.bottom() - 2 {
                    p.index = p.first + usize::from(event.row - a.y - 2);
                    if p.index >= p.list.len() {
                        p.index = 0;
                        return;
                    }
                    self.program_key(KeyCode::Enter.into());
                    return;
                } else {
                    return;
                };
                self.program_key(KeyCode::Char(key).into());
                return;
            }
        }
        if p.id.is_some()
            && let Some((body, true)) = self.frame.input_area
            && body.contains(point)
        {
            self.send_mouse(event, body);
        }
    }
}

pub(super) fn draw(app: &mut App, f: &mut Frame) {
    let screen = f.area();
    let w = (u32::from(screen.width) * 90 / 100) as u16;
    let h = (u32::from(screen.height) * 85 / 100) as u16;
    let a = Rect::new((screen.width - w) / 2, (screen.height - h) / 2, w, h);
    app.frame.program.area = a;
    f.render_widget(Clear, a);
    app.frame.input_area = None;
    if app.frame.program.id.is_some() {
        app.draw_terminal(f, Rect::new(a.x + 1, a.y, w - 2, h - 1), &crate::tabs::Tab::Terminal(PROGRAM));
        f.render_widget(Clear, Rect::new(a.x, a.y, w, 1));
    }
    let p = &mut app.frame.program;
    let name = if p.name.is_empty() { "Popups" } else { &p.name };
    f.render_widget(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(RULE)
            .title(format!("─ {} ", view::cut(name, usize::from(w - 10)))),
        a,
    );
    line(f, a.right() - 4, a.y, 3, " × ", view::HOME_TEXT);
    let row = |f: &mut Frame, n, text: &str, style| line(f, a.x + 2, a.y + n, w - 4, text, style);
    if !p.error.is_empty() {
        row(f, h - 2, &p.error, Style::new().fg(Color::Yellow))
    }
    if p.id.is_some() {
        if let Some(q) = app.frame.data.as_ref().and_then(|d| d.around.waiting.first()) {
            row(
                f,
                h - 1,
                &format!(" ◆ {} asks you something  ⌃Q A open ", view::cut(&q.from, usize::from(w - 40))),
                view::HOME_TEXT,
            );
        }
    } else if p.pending.is_some() {
        row(f, 2, "Opening…", view::HOME_META)
    } else if let Some((question, _)) = &p.confirm {
        row(f, 2, question, view::HOME_TEXT);
        row(f, 4, "R Run    N Not now", view::HOME_TEXT);
    } else {
        let count = usize::from(h - 4);
        p.first = p.first.min(p.index).max((p.index + 1).saturating_sub(count));
        for (i, r) in p.list.iter().enumerate().skip(p.first).take(count) {
            let from = match r.from {
                Origin::BuiltIn => "Built in",
                Origin::Project => "This project",
                Origin::Yours => "Yours",
            };
            let open = if r.open.is_some() { " · open" } else { "" };
            row(
                f,
                2 + (i - p.first) as u16,
                &format!("{}  {from}{open}", view::cut(&r.name, usize::from(w - 26))),
                if i == p.index { view::HOME_TEXT.reversed() } else { view::HOME_TEXT },
            );
        }
    }
}
