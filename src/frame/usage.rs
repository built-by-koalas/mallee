//! Read the same usage report as the web client. A limit check is always an explicit action.
use super::*;
use crate::{
    readers::usage::By,
    usage_cmd::{cache_pair, fmt_tokens, fmt_usd},
};
use serde::Deserialize;
use std::time::Instant;
const BY: [By; 5] = [By::Agent, By::Project, By::Model, By::Day, By::Thread];
const DAYS: [u32; 3] = [1, 7, 30];

#[derive(Deserialize)]
struct Report {
    agents: Vec<Agent>,
    askable: Vec<String>,
    used: Vec<Row>,
    at_api_rates: Option<f64>,
    without: Option<String>,
}
#[derive(Deserialize)]
struct Agent {
    name: String,
    #[serde(default)]
    plans: Vec<Plan>,
    limits: Vec<Limit>,
    limits_why: Option<String>,
    ask_failed: Option<String>,
}
#[derive(Deserialize)]
struct Plan {
    name: String,
}
#[derive(Deserialize)]
struct Limit {
    name: String,
    used_percent: Option<f64>,
    reached: bool,
    as_of: String,
}
#[derive(Deserialize)]
struct Row {
    agent: Option<String>,
    project: Option<String>,
    model: Option<String>,
    day: Option<String>,
    thread: Option<String>,
    title: Option<String>,
    input: u64,
    output: u64,
    #[serde(default)]
    cache_read: u64,
    #[serde(default)]
    cache_write: u64,
    at_api_rates: Option<f64>,
}
#[derive(Default)]
pub(super) struct Local {
    days: usize,
    by: usize,
    cursor: usize,
    scroll: usize,
    pending: Option<mpsc::Receiver<Result<Reply, String>>>,
    report: Option<Report>,
    error: String,
    next: Option<Instant>,
}
impl App {
    pub(crate) fn show_usage(&mut self) {
        self.frame_choose(Target::Tool(Page::Usage))
    }
    fn usage_request(&mut self, command: Command) {
        let (tx, rx) = mpsc::channel();
        self.frame.usage.pending = Some(rx);
        self.request_frame(Request::Execute(Box::new(command), tx));
    }
    pub(super) fn usage_tick(&mut self) {
        let Some(d) = &self.frame.data else { return };
        let l = &mut self.frame.usage;
        if !d.panes.right_open
            || !d
                .panes
                .right
                .panes
                .iter()
                .any(|p| matches!(p.tabs.get(p.current as usize), Some(Tab::Page { page: Page::Usage })))
        {
            l.next = None;
            return;
        }
        if let Some(rx) = &l.pending {
            let reply = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("Lost connection".into()),
            };
            l.pending = None;
            self.session.dirty = true;
            l.next = Some(Instant::now() + Duration::from_secs(3));
            match reply.and_then(|reply| match reply {
                Reply::Usage(data) => serde_json::from_value::<Report>(data).map(Some).map_err(|e| e.to_string()),
                Reply::Limits(_) => Ok(None),
                _ => unreachable!(),
            }) {
                Ok(Some(mut report)) => {
                    report.askable.sort_by_key(|name| report.agents.iter().position(|a| &a.name == name));
                    l.report = Some(report);
                    l.error.clear();
                }
                Ok(None) => l.next = None,
                Err(e) => l.error = e,
            }
        }
        if l.next.is_none_or(|t| Instant::now() >= t) {
            let cmd = Command::Usage { days: DAYS[l.days], by: vec![BY[l.by]] };
            self.usage_request(cmd);
        }
    }
    pub(super) fn usage_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if !self.frame.right
            || self.keys.starts_panes(key)
            || self.keys.starts_workspace(key)
            || matches!(key.code, Esc | Char('q'))
        {
            return false;
        }
        if !matches!(self.frame.data.as_ref().and_then(|d| current(&d.panes.right)), Some(super::Tab::Page { page: Page::Usage }))
        {
            return false;
        }
        let l = &mut self.frame.usage;
        let Some(r) = &l.report else { return true };
        let n = r.askable.len();
        self.session.dirty = true;
        match key.code {
            Up | Char('k') => {
                if l.scroll > 0 {
                    l.scroll -= 1
                } else {
                    l.cursor = l.cursor.saturating_sub(1)
                }
            }
            Down | Char('j') => {
                if l.cursor < n + 1 {
                    l.cursor += 1
                } else {
                    l.scroll = (l.scroll + 1).min(r.used.len())
                }
            }
            Enter | Char('a') if l.cursor < n && l.pending.is_none() => {
                let agent = r.askable[l.cursor].clone();
                self.usage_request(Command::Limits { agent, ask: true });
            }
            Left | Right | Enter if l.cursor >= n => {
                let (value, len) = if l.cursor == n { (&mut l.by, BY.len()) } else { (&mut l.days, DAYS.len()) };
                *value = (*value + if key.code == Left { len - 1 } else { 1 }) % len;
                l.pending = None;
                l.report = None;
                l.next = None;
                l.scroll = 0;
            }
            _ => {}
        }
        true
    }
}

fn rate(value: Option<f64>) -> String {
    value.map(fmt_usd).unwrap_or_else(|| "No price known".into())
}

pub(super) fn draw(app: &mut App, f: &mut Frame, r: Rect, front: bool) {
    if r.width < 10 || r.height < 8 {
        return;
    }
    let l = &app.frame.usage;
    let w = r.width - 4;
    let x = r.x + 2;
    let mut y = r.y + 3;
    let end = r.bottom() - 1;
    let footer = if !l.error.is_empty() { &l.error } else { "↑↓ choose   ← → change   Enter select" };
    line(f, x, end, w, footer, view::HOME_META);
    let Some(report) = &l.report else { return line(f, x, y, w, "Reading usage…", view::HOME_META) };
    let style = |i| if front && app.frame.right && l.cursor == i { view::HOME_TEXT.reversed() } else { view::HOME_TEXT };
    let mut put = |text: &str, s| {
        if y < end {
            line(f, x, y, w, text, s);
            y += 1;
        }
    };
    put("Limits", view::HOME_META);
    for agent in &report.agents {
        let ask = report.askable.iter().position(|s| s == &agent.name);
        let plan = agent.plans.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
        let reason = agent.ask_failed.as_ref().or(agent.limits_why.as_ref()).map_or("", String::as_str);
        put(
            &format!("{} {}  {plan}{reason}", agent.name, if ask.is_some() { "Ask" } else { "" }),
            ask.map_or(view::HOME_TEXT, style),
        );
        for limit in &agent.limits {
            let count = usize::from(w.saturating_sub(32).clamp(8, 28));
            let bar = if let Some(p) = limit.used_percent {
                let filled = (p.clamp(0., 100.) * count as f64 / 100.).round() as usize;
                format!("{}{} {p:.0}%", "━".repeat(filled), "─".repeat(count - filled))
            } else {
                "Unknown".into()
            };
            put(
                &format!(
                    " {} {} {} as of {}",
                    limit.name,
                    if limit.reached { "Reached" } else { "" },
                    bar,
                    limit.as_of.get(11..16).unwrap_or(&limit.as_of)
                ),
                view::HOME_META,
            );
        }
    }
    let n = report.askable.len();
    put("Used here", view::HOME_META);
    put(&format!("By    ‹ {:?} ›", BY[l.by]), style(n));
    put(&format!("Days  ‹ {} ›", ["Today", "7 days", "30 days"][l.days]), style(n + 1));
    let wide = w >= 68;
    put(
        if wide { "Tokens in      Out     At API rates     Read/write" } else { "Tokens in    Out    At API rates" },
        view::HOME_META,
    );
    for u in report.used.iter().skip(l.scroll) {
        let name = [&u.agent, &u.project, &u.model, &u.day, &u.title, &u.thread]
            .into_iter()
            .find_map(Option::as_deref)
            .unwrap_or("Unknown");
        let cache = if wide { cache_pair(u.cache_read, u.cache_write) } else { String::new() };
        put(name, view::HOME_TEXT);
        put(
            &format!("{:10} {:8} {:15} {}", fmt_tokens(u.input), fmt_tokens(u.output), rate(u.at_api_rates), cache),
            view::HOME_TEXT,
        );
    }
    put(&format!("Total  {}", rate(report.at_api_rates)), view::HOME_TEXT);
    if let Some(text) = &report.without {
        put(text, view::HOME_META)
    }
    for part in ["At API rates is what the tokens would", "cost at the makers’ public prices.", "It is no bill."] {
        put(part, view::HOME_META)
    }
}
