//! The frame follows the same pending list and transient events as a browser window.
use super::*;
use mallee::api::{
    inbox::Waiting,
    news::{News, What},
};
use std::time::Instant;

#[derive(Default)]
pub(super) struct Local {
    selected: Option<String>,
    events: Vec<News>,
    expires: Option<Instant>,
}
pub(super) struct Around {
    pub waiting: Vec<Waiting>,
    pub news: Vec<News>,
}
#[derive(Default)]
pub(super) struct Watch {
    looking: Option<Option<String>>,
}
impl Watch {
    pub fn read(&mut self, backend: &mut Backend, tab: Option<&Tab>) -> Result<mallee::api::side::WindowState, String> {
        let looking = mallee::attention::on().then(|| match tab {
            Some(Tab::Thread(t)) => t.id.clone(),
            Some(Tab::Run { run } | Tab::Step { run, .. }) => run.clone(),
            _ => String::new(),
        });
        if self.looking.as_ref() != Some(&looking) {
            backend.execute(Command::Looks { thread: looking.clone() })?;
            self.looking = Some(looking);
        }
        let state = backend.window_state()?;
        if let Some(last) = state.news.last() && !mallee::attention::on() && mallee::api::news::Notices::read()?.out {
            outside(last);
        }
        Ok(state)
    }
}

fn headline(n: &News) -> String {
    let (sign, words) = match n.what {
        What::Asks => ("◆", "asks you something"),
        What::Failed => ("✕", "ended before it was done"),
        What::Done => ("✓", "is done"),
    };
    let who: String = n.who.chars().filter(|c| !c.is_control()).take(60).collect();
    format!("{sign} {who} {words}")
}

fn outside(n: &News) {
    use std::io::Write;
    let msg = format!("\x1b]9;{}\x07", headline(n));
    let text = if std::env::var_os("TMUX").is_none() {
        msg
    } else if std::process::Command::new("tmux")
        .args(["show", "-wv", "allow-passthrough"])
        .output()
        .is_ok_and(|o| o.status.success() && matches!(String::from_utf8_lossy(&o.stdout).trim(), "on" | "all"))
    {
        format!("\x1bPtmux;\x1b{msg}\x1b\\")
    } else {
        "\x07".into()
    };
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
}

fn destination(q: &Waiting) -> Option<Tab> {
    if let (Some(run), Some(step)) = (&q.run, &q.step) {
        return Some(Tab::Step { run: run.clone(), step: step.clone(), kept: false });
    }
    q.thread.clone().map(Tab::Thread)
}

impl Local {
    fn index(&self, items: &[Waiting]) -> usize {
        items.iter().position(|q| Some(&q.id) == self.selected.as_ref()).unwrap_or(0)
    }
    pub fn update(&mut self, data: &mut Around) {
        if !data.news.is_empty() {
            self.expires = Some(Instant::now() + Duration::from_secs(8));
            self.events.append(&mut data.news);
        }
        self.events.retain(|e| e.what != What::Asks || data.waiting.iter().any(|q| q.id == e.id));
    }
    pub fn expired(&mut self) -> bool {
        if self.expires.is_some_and(|until| Instant::now() >= until) {
            self.events.clear();
            self.expires = None;
            return true;
        }
        false
    }
}
impl App {
    pub(super) fn open_notice(&mut self) {
        let local = &mut self.frame.around;
        let target = match local.events.as_slice() {
            [one] => Target::Open(one.opens.clone()),
            _ => Target::Inbox,
        };
        local.events.clear();
        self.frame_choose(target);
    }
    pub(super) fn inbox_key(&mut self, k: KeyEvent) -> bool {
        if !self.frame.right || self.keys.starts_workspace(k) || self.keys.starts_panes(k) {
            return false;
        }
        let Some(d) = &self.frame.data else { return false };
        if !matches!(current(&d.panes.right), Some(super::Tab::Page { page: Page::Inbox })) {
            return false;
        }
        let list = &d.around.waiting;
        let i = self.frame.around.index(list);
        use KeyCode::*;
        let target = match k.code {
            Up | Char('k') => Some(i.saturating_sub(1)),
            Down | Char('j') => Some((i + 1).min(list.len().saturating_sub(1))),
            Enter => {
                if let Some(t) = list.get(i).and_then(destination) {
                    self.frame_choose(Target::Open(t))
                }
                return true;
            }
            Esc | Char('q') => return false,
            _ => None,
        };
        if let Some(n) = target.and_then(|n| list.get(n)) {
            self.frame.around.selected = Some(n.id.clone());
            self.session.dirty = true;
        }
        true
    }
}
pub(super) fn inbox(app: &mut App, f: &mut Frame, r: Rect, front: bool) {
    let Some(d) = &app.frame.data else { return };
    let list = &d.around.waiting;
    let x = r.x + 2;
    let width = r.width.saturating_sub(4);
    let y = r.y + 3;
    line(f, x, y, width, &format!("Waiting on you  {}", list.len()), view::HOME_TEXT.bold());
    let unchecked = d.machines.iter().filter(|m| !m.answers).map(|m| m.name.as_str()).collect::<Vec<_>>();
    if !unchecked.is_empty() {
        line(f, x, y + 1, width, &format!("Questions unavailable on {}. Check Machines.", unchecked.join(", ")), view::HOME_META);
    }
    if list.is_empty() {
        let empty = if unchecked.is_empty() { "Nothing waits on you" } else { "No questions from connected machines" };
        line(f, x, y + 3, width, empty, view::HOME_TEXT);
        line(f, x, y + 4, width, "Questions from your agents show up here.", view::HOME_META);
    }
    let i = app.frame.around.index(list);
    let room = r.height.saturating_sub(6) as usize / 3;
    let start = (i + 1).saturating_sub(room);
    for (j, q) in list.iter().enumerate().skip(start).take(room) {
        let top = y + 2 + 3 * (j - start) as u16;
        let style = if front && i == j { view::HOME_TEXT.bg(view::HOME_SELECTED) } else { view::HOME_TEXT };
        let time = if q.asked_at > 0 { view::clock(q.asked_at) } else { String::new() };
        line(f, x, top, width, &" ".repeat(width as usize), style);
        line(
            f,
            x,
            top,
            width.saturating_sub(7),
            &format!("◆ {}", q.title.split_whitespace().collect::<Vec<_>>().join(" ")),
            style,
        );
        line(f, x + width.saturating_sub(6), top, 6, &time, view::HOME_META);
        let place = q.thread.as_ref().and_then(|key| d.rows.iter().find(|r| r.thread.as_ref() == Some(key)));
        let mut from = q.from.clone();
        if !q.checkout.starts_with("app:") {
            from += &format!(" · {}", q.checkout.rsplit('/').next().unwrap_or(""))
        }
        if let Some(row) = place {
            if let Some(machine) = &row.machine {
                from += &format!(" · {machine}");
            }
            from += &format!(" · {}", row.name)
        }
        line(f, x + 2, top + 1, width.saturating_sub(2), &from, view::HOME_META);
        if !q.checkout.starts_with("app:") {
            let path = if q.checkout.starts_with('@') {
                q.checkout.split_once('/').map_or(q.checkout.as_str(), |(_, path)| path)
            } else {
                q.checkout.as_str()
            };
            let width = width.saturating_sub(2);
            line(f, x + 2, top + 2, width, &view::middle(path, width as usize), view::HOME_META);
        }
        if let Some(tab) = destination(q) {
            app.frame.targets.push((Rect::new(x, top, width, 3), Target::Open(tab)))
        }
    }
    line(f, x, r.bottom() - 1, width, "↑↓ choose  Enter open  Esc back to the agent  q close tab", view::HOME_META);
}

pub(super) fn notice(app: &mut App, f: &mut Frame) {
    let window = &mut app.frame;
    let Some(n) = window.around.events.last() else { return };
    let count = window.around.events.len();
    let detail =
        if count > 1 { format!("· {} more", count - 1) } else { n.title.split_whitespace().collect::<Vec<_>>().join(" ") };
    let key = "  ⌃Z Enter ";
    let area = f.area();
    let width = area.width.saturating_sub(2).min(78);
    if width < 20 || area.height < 5 {
        return;
    }
    let x = area.width - width - 1;
    let mut y = area.height - 4;
    let hits = app.hits.borrow();
    while hits
        .iter()
        .any(|(r, hit)| matches!(hit, crate::Hit::Draft(..) | crate::Hit::Send) && r.right() > x && r.y <= y && y < r.bottom())
    {
        if y <= 2 {
            return;
        }
        y -= 1;
    }
    let words = width - Span::raw(key).width() as u16;
    let style = view::HOME_TEXT.bg(view::HOME_SELECTED);
    line(f, x, y, width, &" ".repeat(width as usize), style);
    line(f, x, y, words, &format!(" {}  {detail}", headline(n)), style);
    line(f, x + words, y, width - words, key, style);
    window.targets.push((Rect::new(x, y, width, 1), Target::Notice));
}
