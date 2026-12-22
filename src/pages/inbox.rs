//! The Inbox: every question that waits, on every machine, and what ended since you looked. The one in hand is drawn
//! whole, or says how much of it is not; the others are a row each. A factory run that asks is a row that opens the run.
use std::collections::HashMap;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mallee::asks;
use mallee::mux::Pane;
use mallee::sub::{self, State};
use mallee::types::Asks;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use super::{Did, Kind, Page, factory, keys};
use crate::view::{HOME_META, HOME_TEXT, accent, agent_mark, branch, cut, filled, hit, more_lines, put, question_body, question_text};
use crate::{App, Hit};

const HERE: &str = "this computer";
/// The ground of a command and of what sends the answer.
const CARD: Color = Color::from_u32(0x1c1c1f);
const AMBER: Style = Style::new().fg(Color::Yellow);
/// What another in the list takes: a blank row, a rule and its two rows.
const ENTRY: u16 = 4;

pub fn open(app: &mut App) -> Option<Box<dyn Page>> {
    app.refresh_inbox();
    Some(Box::new(Inbox { items: list(app), ..Default::default() }))
}

/// Where an agent is.
#[derive(Clone, Debug, PartialEq)]
enum At {
    /// in a pane of this computer's (it may work on another)
    Here(Box<Pane>),
    /// on another machine, by its worktree's name there, with what was read of its question
    There { target: String, pane: String, asks: Option<Asks> },
    /// a factory run, and what it asks
    Run(String, String),
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    key: String,
    title: String,
    agent: String,
    state: State,
    /// its project and worktree: "mallee / phone-app"
    place: String,
    host: String,
    since: Option<i64>,
    conversation: String,
    folder: String,
    at: At,
}

impl Item {
    fn waits(&self) -> bool { self.state == State::Waiting }

    /// Its logo and its state, four columns with the space after them.
    fn marks(&self) -> Vec<Span<'static>> {
        let logo = if matches!(self.at, At::Run(..)) { Span::styled("⚙", HOME_META) } else { agent_mark(&self.agent) };
        let pad = " ".repeat(2usize.saturating_sub(logo.width()));
        vec![logo, Span::raw(pad), crate::sidebar::state_mark(self.state), Span::raw(" ")]
    }

    fn whose(&self) -> String {
        if matches!(self.at, At::Run(..)) { "factory run".into() } else { format!("{} on {}", self.agent, self.host) }
    }

    fn age(&self) -> String {
        let Some(at) = self.since else { return String::new() };
        match crate::view::ago_secs(at) {
            now if now == "now" => "just now".into(),
            day if day == "yesterday" => day,
            a => match a.strip_suffix('m') { Some(n) => format!("{n} min ago"), None => format!("{a} ago") },
        }
    }

    fn opens(&self) -> Did {
        match &self.at {
            At::Here(p) => Did::Thread { pane: p.id.clone(), conversation: self.conversation.clone(), folder: self.folder.clone() },
            At::There { target, pane, .. } => Did::Terminal { at: Some(target.clone()), pane: pane.clone() },
            At::Run(id, _) => Did::Open(Kind::Run(id.clone())),
        }
    }
}

/// Waiting first, the newest at the top, then what ended since you looked.
fn list(app: &App) -> Vec<Item> {
    use crate::sidebar::Item as Row;
    let name = |path: &str| path.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string();
    let mut all: Vec<Item> = app.inbox_threads().into_iter().filter_map(|t| {
        let far = !t.at.machine.is_empty() && t.at.machine != "local";
        let host = if far { t.at.machine.clone() } else { HERE.into() };
        let pane = app.sidebar.panes.iter().find(|p| p.id == t.pane);
        let (at, title) = match &t.row.item {
            Row::Remote { target, pane } => {
                let (from, to) = (format!("{}:", t.at.machine), format!("#{pane}"));
                let asks = app.details.iter().find(|(k, _)| k.starts_with(&from) && k.ends_with(&to))
                    .and_then(|(_, d)| Some(Asks { prompt: d.prompt.clone(), ..d.asks.clone()? }));
                let title = t.row.label.strip_suffix(&format!(" @{}", t.at.machine)).unwrap_or(&t.row.label).to_string();
                (At::There { target: target.clone(), pane: pane.clone(), asks }, title)
            }
            _ => (At::Here(Box::new(pane?.clone())), t.row.label.clone()),
        };
        let folder = if t.at.path.is_empty() { pane.map_or(String::new(), |p| p.cwd.clone()) } else { t.at.path.clone() };
        let (project, tree) = (if t.project.is_empty() { "koala".into() } else { name(&t.project) }, name(&folder));
        let tree = tree.strip_prefix(&format!("{project}.")).unwrap_or(&tree);
        let place = if tree.is_empty() || tree == project || t.project.is_empty() { project } else { format!("{project} / {tree}") };
        let conversation = match &t.row.item {
            Row::Thread { id, .. } => id.clone(),
            _ => pane.map_or(String::new(), |p| if p.agent_session.is_empty() { p.conv.clone() } else { p.agent_session.clone() }),
        };
        let key = match &at { At::There { target, pane, .. } => format!("{target}#{pane}"), _ => t.pane.clone() };
        Some(Item {
            key, place, host, conversation, folder, at,
            title: if t.under.is_empty() { title } else { format!("{} › {title}", t.under) },
            agent: t.row.agent.clone().unwrap_or_default(),
            state: t.row.glyph.unwrap_or(State::Done),
            since: t.active.or_else(|| pane?.since.map(|s| s as i64)),
        })
    }).collect();
    all.extend(factory::asks(app).into_iter().map(|a| Item {
        key: format!("run {}", a.run), title: a.title, agent: String::new(), state: State::Waiting, place: "Factory".into(), host: HERE.into(),
        since: None, conversation: String::new(), folder: String::new(), at: At::Run(a.run, a.words),
    }));
    all.sort_by_key(|i| (!i.waits(), std::cmp::Reverse(i.since)));
    all
}

/// What is known of a question that waits.
enum Ask {
    Reading,
    Asked(Box<sub::Question>),
    /// it waits for something no list can show: a sign-in, several questions at once
    Unseen,
    MovedOn,
}

/// Where a question is answered.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Way { #[default] Here, Thread, Terminal }

fn way(item: &Item, q: &sub::Question) -> Way {
    let unread = q.request.is_none() && asks::unread(&item.agent, &q.asks);
    match &item.at {
        At::There { .. } if unread || !q.verified() || !q.asks.tabs.is_empty() || !q.asks.ticked.is_empty() => Way::Terminal,
        _ if !q.asks.tabs.is_empty() => Way::Thread,
        _ if unread => Way::Terminal,
        // this list can't tell it from another in the same words
        _ if !q.verified() => Way::Thread,
        _ => Way::Here,
    }
}

/// What a click lands on, by its number.
enum Click { Item(String), Choice(usize), Terminal, Open }

type Read = HashMap<String, (State, Option<sub::Question>)>;

#[derive(Default)]
struct Inbox {
    items: Vec<Item>,
    listed: Option<Instant>,
    /// the one in hand, by its key; none for the first that waits
    open: Option<String>,
    read: Read,
    reading: Option<JoinHandle<Read>>,
    polled: Option<Instant>,
    /// the question drawn last, whose, and how far it was shown (its cells)
    shown: Option<(String, sub::Question)>,
    pick: Option<usize>,
    q: crate::Question,
    clicks: Vec<Click>,
    /// the question in hand is cut, and where it is answered: for the hint line
    more: bool,
    way: Way,
}

impl Inbox {
    fn waiting(&self) -> Vec<&Item> { self.items.iter().filter(|i| i.waits()).collect() }

    /// The one in hand: the one opened while it waits, else the first that does.
    fn in_hand(&self) -> Option<&Item> {
        let waiting = self.waiting();
        waiting.iter().find(|i| Some(&i.key) == self.open.as_ref()).or(waiting.first()).copied()
    }

    fn ask(&self, item: &Item) -> Ask {
        match &item.at {
            At::Here(p) => match self.read.get(&p.id) {
                None => Ask::Reading,
                Some((_, Some(q))) => Ask::Asked(Box::new(q.clone())),
                Some((State::Waiting, None)) => Ask::Unseen,
                Some(_) => Ask::MovedOn,
            },
            At::There { asks: Some(a), .. } =>
                Ask::Asked(Box::new(sub::Question { custom: asks::own_key(a, &item.agent).is_some(), asks: a.clone(), request: None })),
            _ => Ask::Unseen,
        }
    }

    fn next(&mut self, app: &mut App) {
        let waiting = self.waiting();
        let at = self.in_hand().and_then(|i| waiting.iter().position(|w| w.key == i.key));
        match at {
            Some(at) if waiting.len() > 1 => self.open = Some(waiting[(at + 1) % waiting.len()].key.clone()),
            Some(_) => app.session.note = "Nothing else waits on you".into(),
            None => app.session.note = "Nothing waits on you".into(),
        }
    }

    fn opens(&self) -> Did { self.in_hand().or(self.items.first()).map_or(Did::Passed, Item::opens) }

    fn terminal(&self) -> Did {
        match self.in_hand().map(|i| &i.at) {
            Some(At::Here(p)) => Did::Terminal { at: None, pane: p.id.clone() },
            Some(At::There { target, pane, .. }) => Did::Terminal { at: Some(target.clone()), pane: pane.clone() },
            _ => Did::Passed,
        }
    }

    fn page_by(&self, down: bool) {
        let (at, by) = (self.q.offset.get(), self.q.page.get().max(1));
        self.q.offset.set(if down { (at + by).min(self.q.overflow.get()) } else { at.saturating_sub(by) });
    }

    fn click_at(&mut self, app: &App, at: Rect, what: Click) {
        hit(app, at.x, at.y, at.width, at.height, Hit::Page(self.clicks.len() as u32));
        self.clicks.push(what);
    }

    /// Another in the list, in two rows, a rule over it.
    fn entry(&mut self, app: &App, frame: &mut Frame, at: Rect, item: &Item, next: bool) {
        let Rect { x, y, width: w, .. } = at;
        put(frame, x, y + 1, w, Line::styled("─".repeat(w as usize), branch()));
        let right = if next { keys(app, &[("ctrl-l", "next")]) } else { Line::styled(item.age(), HOME_META) };
        let rw = right.width() as u16;
        let room = w.saturating_sub(rw + 2) as usize;
        let mut line = item.marks();
        line.push(Span::styled(cut(&item.title, room.saturating_sub(4)), HOME_TEXT.bold()));
        put(frame, x, y + 2, w, Line::from(line));
        put(frame, x + w.saturating_sub(rw), y + 2, rw.min(w), right);
        let about = match &item.at { At::Run(_, words) => sub::on_one_row(words), _ => format!("{} · {}", item.place, item.whose()) };
        put(frame, x + 4, y + 3, w.saturating_sub(4), Line::styled(cut(&about, w.saturating_sub(4) as usize), HOME_META));
        self.click_at(app, Rect { x, y: y + 2, width: w, height: 2 }, Click::Item(item.key.clone()));
    }

    /// The question in hand, from `at` down, `foot` rows of it wanted for what follows. The row after it.
    fn question(&mut self, app: &App, frame: &mut Frame, at: Rect, foot: u16, item: &Item, wide: bool) -> u16 {
        let Rect { x, mut y, width: w, .. } = at;
        let end = at.bottom();
        let ask = self.ask(item);
        self.q.air.set(if wide { 2 } else { 0 });
        let (mut heading, mut text, mut tail, mut choices) = (None, vec![], None, vec![]);
        let mut approval = false;
        if let Ask::Asked(q) = &ask {
            let same = self.shown.as_ref().is_some_and(|(key, was)| *key == item.key && was.request == q.request && was.asks.prompt == q.asks.prompt && asks::same_content(&was.asks, &q.asks));
            approval = sub::leave(&q.asks);
            if !same {
                self.q = crate::Question { air: std::cell::Cell::new(self.q.air.get()), ..Default::default() };
                let own = asks::own_key(&q.asks, &item.agent);
                // nothing is chosen for you where a yes lets it go ahead
                self.pick = (q.asks.selected as usize).checked_sub(1)
                    .filter(|&i| !approval && i < q.asks.options.len() && q.asks.ticked.is_empty() && own != Some((i + 1).to_string()));
            } else if self.q.read.get().0 != w || self.shown.as_ref().is_some_and(|(_, was)| was.asks.text != q.asks.text) {
                // laid out anew: as many rows are not the same rows
                self.q.read.set((w, 0));
                if !self.q.whole.get() { self.q.offset.set(0); }
            }
            self.shown = Some((item.key.clone(), (**q).clone()));
            self.way = way(item, q);
            self.q.pick = Some(self.pick.unwrap_or(usize::MAX));
            let mut a = q.asks.clone();
            if self.way != Way::Here { (a.options, a.notes, a.ticked) = Default::default(); }
            if let Some(own) = asks::own_key(&a, &item.agent).and_then(|k| k.parse::<usize>().ok()).and_then(|n| a.options.get_mut(n.wrapping_sub(1))) {
                *own = format!("Tell {} something else…", item.agent);
            }
            // its words two columns in, the choices from the edge: their mark stands there
            let lay = |w: u16| question_body(&self.q, &a, None, w, crate::tui::Notes::All, usize::MAX);
            let blank = |l: &Line| l.to_string().trim().is_empty();
            choices = lay(w);
            let n = question_text(&choices);
            choices.drain(..(n + 1).min(choices.len()));
            while choices.last().is_some_and(|(l, _)| blank(l)) { choices.pop(); }
            text = lay(w - 2);
            let n = question_text(&text);
            text.truncate(n);
            while text.last().is_some_and(|(l, _)| blank(l)) { text.pop(); }
            let said = sub::drawn(&q.asks.text);
            let mut lines = said.lines().map(str::trim).filter(|l| !l.is_empty());
            let (first, last) = (lines.next(), lines.next_back());
            let is = |row: Option<&(Line, Option<Hit>)>, line: Option<&str>| row.is_some_and(|(l, _)| Some(l.to_string().trim()) == line);
            // its first line stands over it where one row holds it all, and the line that asks right over the choices
            if is(text.first(), first) { heading = Some(text.remove(0).0); }
            if approval && last.is_some_and(|l| l.ends_with('?')) && is(text.last(), last) { tail = text.pop(); }
            while text.last().is_some_and(|(l, _)| blank(l)) { text.pop(); }
            while text.first().is_some_and(|(l, _)| blank(l)) { text.remove(0); }
        } else {
            (self.shown, self.way, self.pick) = (None, Way::Here, None);
            self.q = Default::default();
        }

        let whose = |mut line: Vec<Span<'static>>| {
            line.extend([Span::styled(item.agent.clone(), HOME_TEXT.bold()), Span::styled(format!(" · {}   ·   {}", item.host, item.place), HOME_META)]);
            Line::from(line)
        };
        let heading = heading.unwrap_or_else(|| Line::styled(cut(&item.title, w.saturating_sub(2) as usize), HOME_TEXT.bold()));
        if wide {
            let age = Line::styled(item.age(), HOME_META);
            let aw = age.width() as u16;
            let mut line = item.marks();
            line.push(Span::styled(cut(&item.title, (w / 2) as usize), HOME_TEXT.bold()));
            line.push(Span::styled(format!("    {}", item.whose()), HOME_META));
            put(frame, x, y, w.saturating_sub(aw + 2), Line::from(line));
            put(frame, x + w - aw.min(w), y, aw, age);
            put(frame, x + 4, y + 1, w.saturating_sub(4), Line::styled(item.place.clone(), HOME_META));
            if matches!(ask, Ask::Asked(_)) { put(frame, x + 2, y + 3, w - 2, heading); y += 5; } else { y += 3; }
        } else {
            put(frame, x, y, 2, Line::from(crate::sidebar::state_mark(item.state)));
            put(frame, x + 2, y, w - 2, heading);
            put(frame, x + 2, y + 1, w - 2, if matches!(item.at, At::Run(..)) { Line::styled(item.whose(), HOME_META) } else { whose(item.marks()) });
            y += 3;
        }

        let Ask::Asked(q) = &ask else {
            let says = match (&item.at, &ask) {
                (At::Run(_, words), _) => sub::on_one_row(words),
                (_, Ask::Reading) => "Reading the question…".into(),
                (_, Ask::MovedOn) => format!("{} has gone on: it asks nothing now.", item.agent),
                (At::There { .. }, _) => format!("{} waits for you in its own terminal.", item.agent),
                _ => format!("{} waits for you in its thread.", item.agent),
            };
            if y >= end { return end; }
            put(frame, x + 2, y, w - 2, Line::styled(cut(&says, w as usize - 2), HOME_META));
            if matches!(ask, Ask::Unseen) && y + 2 < end {
                let what = if matches!(item.at, At::Run(..)) { "Open the run" } else { "Open it" };
                self.button(app, frame, Rect { x: x + 2, y: y + 2, width: w - 2, height: 1 }, &app.keys.button(what, "o"), Click::Open);
                return y + 3;
            }
            return y + 1;
        };

        // the text, a blank row, the line that asks, the choices, and what sends the answer
        for (line, _) in &mut text {
            if approval {
                // a command in plain letters on a ground of its own
                let plain = |s: Style| if s == Style::new().bold() { HOME_TEXT } else { s };
                line.style = plain(line.style);
                for s in &mut line.spans { s.style = plain(s.style); }
            }
            *line = set_in(std::mem::take(line), w, approval);
        }
        let mut under: Vec<(Line<'static>, Option<Hit>)> = vec![];
        if !text.is_empty() { under.push((Line::default(), None)); }
        if let Some((line, _)) = tail {
            under.push((set_in(line, w, false), None));
            if wide { under.push((Line::default(), None)); }
        }
        under.append(&mut choices);
        let mut card = if self.way != Way::Here { 2 } else if self.pick.is_some() { 5 } else { 0 };
        let mut avail = end.saturating_sub(y + foot) as usize;
        let need = |card: u16, text: usize| under.len() + card as usize + text;
        if card == 5 && need(5, text.len()) > avail { card = 2; }
        if need(card, text.len().min(4)) > avail { avail = end.saturating_sub(y) as usize; }
        let mut room = avail.saturating_sub(need(card, 0));
        // where the choices leave the text no two rows, all of it goes by together
        if need(card, 0) > avail || text.len() > room && room < 3 {
            text.append(&mut under);
            room = avail.saturating_sub(card as usize);
        }
        let total = text.len();
        let win = if total <= room { total } else { room.saturating_sub(1) };
        let max = total - win;
        let skip = self.q.offset.get().min(max);
        self.q.offset.set(skip);
        self.q.overflow.set(max);
        self.q.page.set(win.saturating_sub(1));
        if !crate::view::covered(app, frame.area().width) {
            let read = self.q.read.get().1;
            let read = if skip <= read { read.max(skip + win) } else { read };
            self.q.read.set((w, read));
            if read >= total { self.q.whole.set(true); }
        }
        let whole = self.q.whole.get();
        self.more = max > 0;
        let mut rows: Vec<_> = text.into_iter().skip(skip).take(win).collect();
        if max > 0 {
            let left = total - skip - win;
            let says = if left > 0 { Line::styled(format!("{} · {}", more_lines(left), app.keys.hint("pgdn", "shows all")), AMBER) }
                else { Line::styled(format!("All {total} lines shown · {}", app.keys.hint("pgup", "goes back")), HOME_META) };
            rows.push((set_in(says, w, approval), None));
        }
        rows.append(&mut under);
        for (mut line, target) in rows {
            if y >= end { return end; }
            if let Some(Hit::Answer(n)) = target {
                // a yes is only to what was shown whole
                if !whole && sub::grants(&q.asks, n) { for s in &mut line.spans { s.style = s.style.fg(Color::DarkGray); } }
                if let Some(mark) = line.spans.first_mut().filter(|s| s.content.starts_with('❯')) { mark.content = mark.content.replacen('❯', "▌", 1).into(); }
                self.click_at(app, Rect { x, y, width: w, height: 1 }, Click::Choice(n as usize - 1));
            }
            put(frame, x, y, w, line);
            y += 1;
        }
        if card == 0 || y + card > end { return y; }
        y += 1;
        if self.way != Way::Here {
            let (says, what) = if self.way == Way::Terminal { (app.keys.button("Answer in Terminal", "ctrl-\\"), Click::Terminal) }
                else { (app.keys.button("Answer in its thread", "o"), Click::Open) };
            self.button(app, frame, Rect { x: x + 2, y, width: w - 2, height: 1 }, &says, what);
            return y + 1;
        }
        let Some(option) = self.pick.and_then(|i| q.asks.options.get(i)) else { return y };
        let big = card == 5;
        for row in 0..card - 1 { put(frame, x, y + row, w, filled(Line::default(), w as usize, CARD)); }
        let ready = whole || !sub::grants(&q.asks, self.pick.map_or(0, |i| i as u64 + 1));
        let mut right = if ready { Line::from(vec![Span::styled("↑↓ change  ", HOME_META), button("↵ Send answer")]) }
            else { Line::styled(app.keys.hint("pgdn", "shows the rest first"), AMBER) };
        right.spans.iter_mut().for_each(|s| if s.style.bg.is_none() { s.style = right.style.patch(s.style).bg(CARD); });
        let rw = (right.width() as u16).min(w - 4);
        let (title, sends) = if big { (y + 1, y + 2) } else { (y, y) };
        let (before, after) = ("Send “", format!("” to {} on {}?", item.agent, item.host));
        let room = (w as usize).saturating_sub(4 + if big { 0 } else { rw as usize + 2 });
        let words = sub::on_one_row(mallee::transcript::recommended(option).0);
        let words = cut(&words, room.saturating_sub(Span::raw(before).width() + Span::raw(&after).width()).max(8));
        put(frame, x + 2, title, room as u16, Line::styled(format!("{before}{words}{after}"), HOME_TEXT.bg(CARD).bold()));
        if big { put(frame, x + 2, sends, w - 4 - rw, Line::styled(if wide { "Only the selected answer will be sent." } else { "Only this answer." }, HOME_META.bg(CARD))); }
        put(frame, x + w - 2 - rw, sends, rw, right);
        y + card - 1
    }

    fn button(&mut self, app: &App, frame: &mut Frame, at: Rect, says: &str, what: Click) {
        let line = Line::from(button(says));
        let at = Rect { width: at.width.min(line.width() as u16), ..at };
        put(frame, at.x, at.y, at.width, line);
        self.click_at(app, at, what);
    }

    fn paint(&mut self, app: &App, frame: &mut Frame, area: Rect, items: &[Item], open: Option<usize>) {
        let Rect { x, y, width: w, .. } = area;
        let wide = w >= 90 && area.height >= 24;
        let end = area.bottom();
        let waiting = items.iter().filter(|i| i.waits()).count();
        let bold = |s: &'static str| Span::styled(s, HOME_TEXT.bold());
        let Some(at) = open else {
            put(frame, x, y, w, Line::from(bold("Nothing waits on you")));
            return self.rest(app, frame, Rect { y: y + 1, height: area.height - 1, ..area }, items.iter().map(|i| (i, false)).collect());
        };
        let item = &items[at];
        let count = if !wide { format!("   {} of {waiting}", at + 1) } else if waiting == 1 { "   1 item".into() } else { format!("   {waiting} items") };
        put(frame, x, y, w, Line::from(vec![bold("Waiting on you"), Span::styled(count, HOME_META)]));
        let right = if !wide { Line::styled(item.age(), HOME_META) } else if waiting > 1 { keys(app, &[("ctrl-l", "next waiting")]) } else { Line::default() };
        let rw = right.width() as u16;
        if w > rw + 30 { put(frame, x + w - rw, y, rw, right); }
        let mut top = y + 2;
        if wide {
            put(frame, x, top, w, Line::styled("─".repeat(w as usize), branch()));
            top += 2;
        }
        // those after it first, as the key goes through them
        let others: Vec<_> = items[at + 1..waiting].iter().chain(&items[..at]).enumerate().map(|(n, i)| (i, n == 0))
            .chain(items[waiting..].iter().map(|i| (i, false))).collect();
        let foot = if others.is_empty() { 0 } else { ENTRY };
        let y = if top + 4 <= end { self.question(app, frame, Rect { x, y: top, width: w, height: end - top }, foot, item, wide) } else { end };
        self.rest(app, frame, Rect { y, height: end.saturating_sub(y), ..area }, others);
    }

    /// The others, as many as there is room for, and the machines whose agents can't be asked now.
    // ponytail: no scrolling; ⌃L goes through all that wait, and one that ended goes from the list once it is opened
    fn rest(&mut self, app: &App, frame: &mut Frame, area: Rect, others: Vec<(&Item, bool)>) {
        let (mut y, end) = (area.y, area.bottom());
        for (n, (item, next)) in others.iter().enumerate() {
            if y + ENTRY > end {
                if y + 1 < end { put(frame, area.x, y + 1, area.width, Line::styled(format!("{} more", others.len() - n), HOME_META)); }
                return;
            }
            self.entry(app, frame, Rect { y, ..area }, item, *next);
            y += ENTRY;
        }
        for m in app.world.iter().flat_map(|w| &w.standing.machines).filter(|m| m.name != "local" && m.answers == Some(false)) {
            if y + 1 >= end { return; }
            let says = format!("○ {0} offline   ·   You can read its threads, not answer, until {0} reconnects.", m.name);
            put(frame, area.x, y + 1, area.width, Line::styled(cut(&says, area.width as usize), HOME_META));
            y += 2;
        }
    }
}

fn button(says: &str) -> Span<'static> { Span::styled(format!(" {says} "), Style::new().fg(Color::Black).bg(accent()).bold()) }

/// Two columns in, on the ground of a command where it is one.
fn set_in(mut line: Line<'static>, w: u16, command: bool) -> Line<'static> {
    line.spans.insert(0, Span::raw("  "));
    if command { filled(line, w as usize, CARD) } else { line }
}

/// The questions of the agents of this computer, off the screen's thread. Nothing is pressed.
fn read(panes: Vec<Pane>) -> Read {
    panes.into_iter().map(|p| {
        let (state, mut q) = sub::observe(&p);
        if let Some(q) = q.as_mut().filter(|q| q.request.is_none()) { q.asks.prompt = asks::pane_prompt(&p.id, &p.agent, &q.asks); }
        (p.id, (state, q))
    }).collect()
}

impl Page for Inbox {
    fn draw(&mut self, app: &App, frame: &mut Frame, area: Rect) {
        self.clicks.clear();
        self.more = false;
        if area.width < 20 || area.height == 0 { return; }
        let open = self.in_hand().and_then(|i| self.items.iter().position(|o| o.key == i.key));
        let items = std::mem::take(&mut self.items);
        self.paint(app, frame, area, &items, open);
        self.items = items;
    }

    fn hints(&self, app: &App) -> (Line<'static>, Line<'static>) {
        let mut all = vec![];
        if self.more { all.push(("pgdn", "shows all")); }
        let item = self.in_hand();
        if item.is_some() && self.way == Way::Terminal { all.push(("ctrl-\\", "Terminal")); }
        if let Some(i) = item.or(self.items.first()) { all.push(("o", match i.at { At::Run(..) => "open run", At::There { .. } => "open its terminal", At::Here(_) => "open thread" })); }
        let mut left = keys(app, &all);
        let waiting = self.waiting().len();
        if waiting > 1 {
            if !left.spans.is_empty() { left.push_span("  "); }
            left.spans.extend(keys(app, &[("ctrl-l", "")]).spans);
            left.push_span(Span::styled(format!("◆{waiting}"), AMBER));
        }
        if !left.spans.is_empty() { left.push_span("  "); }
        left.spans.extend(keys(app, &[("esc", "back")]).spans);
        let right = item.filter(|i| !matches!(i.at, At::Run(..))).map_or(Line::default(), |i| {
            let mut line = i.marks();
            line.extend([Span::styled(i.agent.clone(), HOME_TEXT.bold()), Span::styled(format!(" · {}", i.host), HOME_META)]);
            Line::from(line)
        });
        (left, right)
    }

    fn key(&mut self, app: &mut App, key: KeyEvent) -> Did {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('l') if ctrl => self.next(app),
            KeyCode::Char('\\' | '4') if ctrl => return self.terminal(),
            KeyCode::Char('o') if key.modifiers.is_empty() => return self.opens(),
            KeyCode::PageDown | KeyCode::PageUp => self.page_by(key.code == KeyCode::PageDown),
            _ => return Did::Passed,
        }
        Did::Kept
    }

    fn click(&mut self, _app: &mut App, n: u32) -> Did {
        match self.clicks.get(n as usize) {
            Some(Click::Item(key)) => match self.items.iter().find(|i| i.key == *key) {
                Some(i) if i.waits() => self.open = Some(key.clone()),
                Some(i) => return i.opens(),
                None => {}
            },
            Some(Click::Choice(i)) => self.pick = Some(*i),
            Some(Click::Terminal) => return self.terminal(),
            Some(Click::Open) => return self.opens(),
            None => {}
        }
        Did::Kept
    }

    fn scroll(&mut self, _app: &mut App, down: bool) { self.page_by(down); }

    fn tick(&mut self, app: &mut App) -> (bool, Did) {
        let mut news = false;
        if app.session.dirty || self.listed.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.listed = Some(Instant::now());
            let now = list(app);
            if now != self.items { (self.items, news) = (now, true); }
        }
        if self.reading.as_ref().is_some_and(|j| j.is_finished()) && let Some(job) = self.reading.take()
            && let Ok(now) = job.join() && now != self.read { (self.read, news) = (now, true); }
        if self.reading.is_none() && self.polled.is_none_or(|t| t.elapsed() >= Duration::from_millis(1500)) {
            let panes: Vec<Pane> = self.items.iter().filter(|i| i.waits())
                .filter_map(|i| match &i.at { At::Here(p) => Some((**p).clone()), _ => None }).collect();
            if !panes.is_empty() {
                self.polled = Some(Instant::now());
                self.reading = Some(std::thread::spawn(move || read(panes)));
            }
        }
        (news, Did::Kept)
    }
}
