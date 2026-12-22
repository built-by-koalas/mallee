//! The Inbox (⌃L, or the sidebar's Inbox): every agent that waits on you and every finished thread not
//! read yet, in one list. A question is answered in the list, read again first and sent through
//! `sub::answer_shown`, as a thread's question and `mallee sub answer` are.
use crate::{
    Shell, Theme,
    catalog::{State, Thread, ThreadKey},
    compose::{refused::{Refused, refused}, stage::Stage},
    icons::{agent_icon, state_glyph},
    machines::{Away, Unread},
};
use gpui::{
    Context, Div, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, MouseButton, Role, ScrollHandle, Stateful, Task, Window,
    div, prelude::*, px,
};
use mallee::{
    asks::{Reply, pane_prompt, unread, visible},
    mux::Pane,
    sub::{self, Question},
};
use std::{collections::HashMap, sync::Arc};

/// One line: a thread whose agent waits on you, or one that finished and is not read yet.
#[derive(Clone)]
pub(crate) struct Item {
    pub key: ThreadKey,
    /// The root of the project whose list holds the thread; None for koala's.
    pub list: Option<String>,
    pub pane: Option<Arc<Pane>>,
    /// An agent another machine's mallee runs: its question came with it, and is answered there.
    pub there: Option<Away>,
    /// Whose logo it shows: the agent's, or the koala on koala's own row.
    pub logo: String,
    pub agent: String,
    pub state: State,
    /// Which thread: its title, or `koala › relay-tests` for a sub.
    pub place: String,
    pub host: String,
    /// What a finished thread said last.
    pub said: String,
    pub at: i64,
}

impl Item {
    fn pane_id(&self) -> Option<&str> {
        let there = self.there.as_ref().map(|a| a.id.as_str());
        there.or(self.pane.as_ref().map(|p| p.id.as_str())).filter(|_| self.state == State::Waiting)
    }

    /// Why its question takes no answer in the list, and the command that leads to where it does. Whether one on
    /// another machine is shown whole, its own mallee says once it is answered.
    fn refused(&self, q: &Question) -> Option<Refused> {
        match (&self.there, &self.pane) {
            (Some(there), _) => (!q.verified()).then(|| Refused {
                says: format!("This one can only be answered on {}. Copy the command and run it in a terminal.", self.host),
                command: there.command(),
            }),
            // (without an id only because the list is not read often enough for it: its thread, read all the time, takes the answer)
            (None, Some(pane)) => refused(pane, q).map(|r| if q.verified() || unread(&pane.agent, &q.asks) { r } else {
                Refused { says: "Answer this one in its thread: this list can't tell it from another in the same words.".into(), ..r }
            }),
            (None, None) => None,
        }
    }
}

pub(crate) enum Event {
    Open(Option<String>, ThreadKey),
    Dismiss,
}

pub(crate) struct Inbox {
    items: Vec<Item>,
    /// Machines whose agents cannot be read now: who waits there is not in the list.
    unread: Vec<Unread>,
    /// By pane: what each waiting agent asks, as last read. None: it waits on something the list cannot
    /// show (a sign-in, a question in parts), which its thread or terminal has.
    asked: HashMap<String, Option<Question>>,
    picked: usize,
    /// The picked line left the list: the one in its place is not one you picked, and takes no digit or
    /// Enter until you pick it.
    lost: bool,
    /// The waiting line opened to answer, by its pane, with the choices staged on it.
    open: Option<(String, Stage)>,
    sending: Option<String>,
    /// The question last answered, by its pane, until the agent moves on from it.
    sent: Option<(String, Question)>,
    /// Why the last answer on a pane was not sent.
    note: Option<(String, String)>,
    pub(crate) focus: FocusHandle,
    scroll: ScrollHandle,
    /// What had focus when it opened, focused again when it closes.
    pub(crate) back: Option<FocusHandle>,
    reading: Option<Task<()>>,
    /// Told as its window goes behind another.
    front: Option<gpui::Subscription>,
}

impl EventEmitter<Event> for Inbox {}

impl Inbox {
    pub(crate) fn new(items: Vec<Item>, back: Option<FocusHandle>, cx: &mut Context<Self>) -> Self {
        let mut inbox = Self {
            items: vec![],
            unread: vec![],
            asked: HashMap::new(),
            picked: 0,
            lost: false,
            open: None,
            sending: None,
            sent: None,
            note: None,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            back,
            reading: None,
            front: None,
        };
        inbox.set_items(items, cx);
        inbox
    }

    /// The lines as the catalog has them now; the pick stays on its thread, and every question is read again.
    pub(crate) fn set_items(&mut self, items: Vec<Item>, cx: &mut Context<Self>) {
        let picked = self.items.get(self.picked).map(|i| i.key.clone());
        self.items = items;
        if let Some(key) = picked {
            let same = self.items.iter().position(|i| i.key == key);
            self.lost |= same.is_none();
            self.picked = same.unwrap_or(self.picked.min(self.items.len().saturating_sub(1)));
        }
        let live = |id: &str| self.items.iter().any(|i| i.pane_id() == Some(id));
        if self.open.as_ref().is_some_and(|(id, _)| !live(id)) {
            self.open = None;
        }
        self.sent = self.sent.take().filter(|(id, _)| live(id));
        self.note = self.note.take().filter(|(id, _)| live(id));
        self.asked.retain(|id, _| live(id));
        self.read(cx);
        cx.notify();
    }

    /// Reads each waiting agent's question off the main thread, without pressing a key.
    fn read(&mut self, cx: &mut Context<Self>) {
        let panes: Vec<_> = self.items.iter().filter(|i| i.pane_id().is_some()).filter_map(|i| i.pane.clone()).collect();
        let task = cx.background_spawn(async move {
            panes.iter().map(|p| {
                let mut q = sub::observe(p).1;
                // The list can be 10 s old: one that another in the same words can't be told from is answered in its thread.
                if let Some(q) = q.as_mut().filter(|q| q.request.is_none()) {
                    q.asks.prompt = pane_prompt(&p.id, &p.agent, &q.asks);
                }
                (p.id.clone(), q)
            }).collect::<Vec<_>>()
        });
        let there = self.items.iter().filter_map(|i| i.there.as_ref()).map(|a| (a.id.clone(), a.question.clone())).collect();
        self.asked_now(there, cx);
        self.reading = Some(cx.spawn(async move |this, cx| {
            let read = task.await;
            this.update(cx, |inbox, cx| inbox.asked_now(read, cx)).ok();
        }));
    }

    fn asked_now(&mut self, read: Vec<(String, Option<Question>)>, cx: &mut Context<Self>) {
        for (id, q) in read {
            // One of several asked together is answered in its thread, which shows them all.
            let q = q.filter(|q| q.asks.tabs.is_empty());
            if self.sent.as_ref().is_some_and(|(sent, was)| *sent == id && !q.as_ref().is_some_and(|q| was.same(q))) {
                self.sent = None;
            }
            if let Some((open, _)) = &self.open
                && *open == id
                && !matches!((self.asked.get(&id), &q), (Some(Some(old)), Some(new))
                    if old.request == new.request && mallee::asks::same(&old.asks, &new.asks))
            {
                self.open = None;
            }
            self.asked.insert(id, q);
        }
        cx.notify();
    }

    fn question(&self, id: &str) -> Option<&Question> {
        self.asked.get(id)?.as_ref()
    }

    fn pick(&mut self, by: isize, cx: &mut Context<Self>) {
        let n = self.items.len() as isize;
        if n > 0 {
            // The first press after the picked line left takes the one in its place.
            let by = if std::mem::take(&mut self.lost) { 0 } else { by };
            self.picked = (self.picked as isize + by).rem_euclid(n) as usize;
            self.scroll.scroll_to_item(self.picked);
            cx.notify();
        }
    }

    /// The picked line is the one open to answer.
    fn picked_open(&self) -> bool {
        let picked = self.items.get(self.picked).and_then(Item::pane_id);
        picked.is_some() && self.open.as_ref().map(|(id, _)| id.as_str()) == picked
    }

    fn collapse(&mut self, cx: &mut Context<Self>) {
        (self.open, self.note) = (None, None);
        cx.notify();
    }

    /// A waiting line opens to its choices; a finished one, or one the list cannot answer, opens its thread.
    fn activate(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(at) else { return };
        (self.picked, self.lost) = (at, false);
        match item.pane_id().filter(|id| self.question(id).is_some()) {
            Some(id) if self.open.as_ref().is_some_and(|(open, _)| open == id) => self.collapse(cx),
            Some(id) => {
                let q = self.question(id).unwrap();
                self.open = Some((id.to_owned(), Stage::new(&q.asks, &item.agent, q.custom)));
                self.note = None;
                // Its command and choices can be below the edge.
                self.scroll.scroll_to_item(at);
            }
            None if item.pane_id().is_some_and(|id| !self.asked.contains_key(id)) => {}
            None => cx.emit(Event::Open(item.list.clone(), item.key.clone())),
        }
        cx.notify();
    }

    fn choose(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some((id, stage)) = &mut self.open else { return };
        let Some(Some(q)) = self.asked.get(id.as_str()) else { return };
        let refused = self.items.iter().find(|i| i.pane_id() == Some(id.as_str())).is_none_or(|i| i.refused(q).is_some());
        if self.sending.is_some() || refused || stage.own == Some(n) {
            return;
        }
        if let Err(why) = stage.sight.read(cx) {
            return self.refuse(why, cx);
        }
        stage.choose(&q.asks, n);
        self.note = None;
        cx.notify();
    }

    /// An answer to a question that was not on the screen, or not long enough, does nothing but say so. One
    /// taller than the list moves on by a page.
    fn refuse(&mut self, why: &str, cx: &mut Context<Self>) {
        let Some((id, stage)) = &self.open else { return };
        if stage.sight.cut() {
            let mut to = self.scroll.offset();
            to.y -= (self.scroll.bounds().size.height - px(40.)).max(px(40.));
            self.scroll.set_offset(to);
        }
        self.note = Some((id.clone(), why.to_owned()));
        cx.notify();
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let Some((id, stage)) = &self.open else { return };
        let (Some(item), Some(Some(q))) =
            (self.items.iter().find(|i| i.pane_id() == Some(id)), self.asked.get(id.as_str()))
        else {
            return;
        };
        if self.sending.is_some() || item.refused(q).is_some() {
            return;
        }
        if let Err(why) = stage.sight.read(cx) {
            return self.refuse(why, cx);
        }
        let Some(reply) = stage.reply(&q.asks, "") else {
            self.note = Some((id.clone(), "Choose an option first.".into()));
            return cx.notify();
        };
        let (id, pane, there, q, ticks) = (id.clone(), item.pane.clone(), item.there.clone(), q.clone(), stage.ticks.clone());
        self.sending = Some(id.clone());
        self.note = None;
        let shown = q.clone();
        let task = cx.background_spawn(async move {
            match (there, pane, reply) {
                (Some(there), _, Reply::Choices(n)) if n.len() == 1 => there.answer(n[0]),
                (Some(_), ..) => Err("Answer this one in a terminal.".into()),
                (None, Some(pane), reply) => sub::answer_shown(&pane, &shown, ticks, reply),
                (None, None, _) => Err("The agent is gone. Nothing was sent.".into()),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |inbox, cx| {
                inbox.sending = None;
                match result {
                    Ok(()) => {
                        // Another line may have been opened meanwhile.
                        if inbox.open.as_ref().is_some_and(|(open, _)| *open == id) {
                            inbox.open = None;
                        }
                        inbox.sent = Some((id, q));
                    }
                    Err(why) => {
                        // Its key may have gone all the same, and be read late: Enter alone sends no second one.
                        if let Some((_, stage)) = inbox.open.as_mut().filter(|(open, _)| *open == id) {
                            stage.pick = None;
                        }
                        inbox.note = Some((id, why));
                    }
                }
                inbox.read(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The command that opens the agent on its machine, for the person to run.
    fn copy(&mut self, command: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.into()));
        self.note = self.open.as_ref().map(|(id, _)| (id.clone(), format!("Copied: {command}")));
        cx.notify();
    }

    fn key_down(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        if m.modified() {
            return;
        }
        let key = e.keystroke.key.as_str();
        match key {
            "escape" | "left" if self.open.is_some() => self.collapse(cx),
            "escape" => cx.emit(Event::Dismiss),
            "up" => self.pick(-1, cx),
            "down" => self.pick(1, cx),
            "right" if !self.picked_open() => self.activate(self.picked, cx),
            "enter" if e.is_held || self.lost => {}
            "enter" if self.picked_open() => self.send(cx),
            "enter" => self.activate(self.picked, cx),
            _ => match key.parse::<usize>() {
                Ok(n) if n > 0 && self.lost => {}
                Ok(n) if n > 0 => {
                    // Only ever a choice on the picked line, never on another one left open.
                    let id = self.items.get(self.picked).and_then(Item::pane_id);
                    if id.is_some_and(|id| self.question(id).is_some()) {
                        // One not open yet is opened, to be read first.
                        if self.picked_open() {
                            self.choose(n, cx);
                        } else {
                            self.activate(self.picked, cx);
                        }
                    }
                }
                _ => return,
            },
        }
        cx.stop_propagation();
    }

    fn row(&self, at: usize, item: &Item, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let id = item.pane_id();
        let open = id.is_some() && self.open.as_ref().map(|(o, _)| Some(o.as_str())) == Some(id);
        let q = id.and_then(|id| self.question(id));
        let text = match (item.state, q, id.and_then(|id| self.asked.get(id))) {
            (State::Waiting, Some(q), _) if open => visible(first_line(&q.asks.text)),
            (State::Waiting, Some(q), _) => in_short(&q.asks.text),
            (State::Waiting, None, _) if id.is_none() => first_line(&item.said).to_owned(),
            (State::Waiting, None, Some(_)) => "Waiting on you in its thread".into(),
            (State::Waiting, None, None) => "Reading the question…".into(),
            _ => Some(first_line(&item.said)).filter(|s| !s.is_empty()).unwrap_or(&item.place).to_owned(),
        };
        // A factory run's line says it all itself.
        let place = if item.agent.is_empty() { item.place.clone() } else { format!("{} · {} on {}", item.place, item.agent, item.host) };
        let hover = t.hov;
        let picked = at == self.picked && !self.lost;
        let key = item.key.clone();
        let badge = div()
            .flex()
            .flex_none()
            .w(px(28.))
            .items_center()
            .gap(px(2.))
            .child(agent_icon(&item.logo, 14., t))
            .children(state_glyph(item.state, t));
        let detail = div()
            .flex()
            .mt(px(3.))
            .gap(px(8.))
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(t.t2)
            .child(div().min_w_0().flex_1().truncate().child(place))
            .child(div().flex_none().child(ago(item.at)));
        let chevron = if open { icon!("down", t.t2) } else { icon!("chev", t.t2) };
        let line = div()
            .flex()
            .items_center()
            .gap(px(9.))
            .px(px(10.))
            .pt(px(9.))
            .pb(px(10.))
            .child(badge)
            .child(div().min_w_0().flex_1().child(div().child(text)).child(detail))
            .child(div().flex().flex_none().w(px(14.)).justify_center().child(chevron.size(px(13.))))
            .on_mouse_down(MouseButton::Left, cx.listener(move |inbox, _, _, cx| {
                cx.stop_propagation();
                // The line clicked, wherever a refresh has put it since it was drawn.
                if let Some(at) = inbox.items.iter().position(|i| i.key == key) {
                    inbox.activate(at, cx);
                }
            }));
        div()
            .id(("inbox-row", at))
            .debug_selector(move || format!("inbox-row-{at}"))
            .role(Role::ListBoxOption)
            .aria_label(format!("{} · {}", item.place, item.agent))
            .aria_selected(picked)
            .aria_expanded(open)
            .flex_none()
            .rounded(px(7.))
            .cursor_pointer()
            .text_size(px(14.))
            .line_height(px(20.))
            .when(picked, |r| r.bg(hover))
            .when(!picked, |r| r.hover(move |s| s.bg(hover)))
            .child(match q.filter(|_| open) {
                Some(q) => self.answer(line, item, q, cx),
                None => line,
            })
            .when_some(id.filter(|_| !open), |r, id| r.children(self.after(id, &item.agent, t)))
    }

    /// Under a line it was answered from: that the answer went, or why it did not.
    fn after(&self, id: &str, agent: &str, t: &Theme) -> Option<Div> {
        let words = match (&self.sent, &self.note) {
            (Some((sent, _)), _) if sent == id => format!("Sent · Waiting for {agent}…"),
            (_, Some((pane, why))) if pane == id => why.clone(),
            _ => return None,
        };
        Some(div().pl(px(47.)).pr(px(10.)).pb(px(10.)).text_size(px(12.5)).line_height(px(17.)).text_color(t.t2).child(words))
    }

    /// An open line: the rest of its question (a permission's command or edit), its choices, then Send and its thread.
    fn answer(&self, line: Div, item: &Item, q: &Question, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let Some((id, stage)) = &self.open else { return line };
        let a = &q.asks;
        let part = || {
            let part = div().pl(px(47.)).pr(px(10.)).flex().flex_col().gap(px(2.));
            part.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let mut body = part();
        let rest = after_first_line(&a.text);
        if !rest.is_empty() {
            body = body.child(
                div()
                    .debug_selector(|| "inbox-question-rest".into())
                    .px(px(8.))
                    .pb(px(6.))
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(t.t2)
                    .child(visible(rest)),
            );
        }
        let refused = item.refused(q);
        if let Some(r) = &refused {
            let says = div().debug_selector(|| "inbox-refused".into()).px(px(8.)).pt(px(4.)).text_size(px(12.5));
            body = body.child(says.line_height(px(18.)).text_color(t.t2).child(r.says.clone()));
        }
        let hover = t.hov;
        // A write-in can come after the listed options (codex's, a stream's).
        let rows = if refused.is_none() { stage.own.unwrap_or(0).max(a.options.len()) } else { 0 };
        for n in 1..=rows {
            let own = stage.own == Some(n);
            let selected = !own && stage.selected(n);
            let label = match own {
                true if item.there.is_some() => format!("Write your own on {} · copy the command", item.host),
                true => "Write your own in the thread ›".to_owned(),
                false => visible(&a.options[n - 1]),
            };
            let (list, key, command) = (item.list.clone(), item.key.clone(), item.there.as_ref().map(Away::command));
            body = body.child(
                div()
                    .id(("inbox-answer", n))
                    .debug_selector(move || format!("inbox-answer-{n}"))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .aria_selected(selected)
                    .cursor_pointer()
                    .min_h(px(30.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .text_size(px(13.5))
                    .line_height(px(19.))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .when(selected, |r| r.border_color(t.tint).bg(t.tint_s))
                    .when(!selected, |r| r.hover(move |s| s.bg(hover)))
                    .child(
                        div()
                            .min_w(px(10.))
                            .text_size(px(12.))
                            .text_color(if selected { t.tint_t } else { t.t3 })
                            .child(if own { String::new() } else { n.to_string() }),
                    )
                    .child(div().flex_1().min_w_0().when(own, |d| d.text_color(t.t2)).child(label))
                    .when_some(a.notes.get(n - 1).filter(|s| !s.is_empty()), |r, note| {
                        r.child(
                            div()
                                .max_w(gpui::relative(0.55))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(t.t3)
                                .child(visible(note)),
                        )
                    })
                    .on_click(cx.listener(move |inbox, _, _, cx| {
                        if let Some(command) = command.as_ref().filter(|_| own) {
                            inbox.copy(command, cx);
                        } else if own {
                            cx.emit(Event::Open(list.clone(), key.clone()));
                        } else {
                            inbox.choose(n, cx);
                        }
                    })),
            );
        }
        // The question with its choices, apart from what is said under it, which changes size.
        let asked = div().relative().child(line).child(body).child(stage.sight.mark());
        let mut body = part().pt(px(2.)).pb(px(10.));
        if let Some((pane, why)) = &self.note
            && pane == id
        {
            body = body.child(div().px(px(8.)).pt(px(4.)).text_size(px(12.5)).text_color(t.t2).child(why.clone()));
        }
        let sending = self.sending.as_deref() == Some(id);
        let label = if sending { format!("Sending to {}…", item.agent) } else { format!("Send to {} on {}", item.agent, item.host) };
        let (list, key, command) = (item.list.clone(), item.key.clone(), item.there.as_ref().map(Away::command));
        let send = body.child(
            div()
                .mt(px(8.))
                .mb(px(2.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(14.))
                .children(refused.is_none().then(|| {
                    div()
                        .id("inbox-send")
                        .debug_selector(|| "inbox-send".into())
                        .role(Role::Button)
                        .aria_label(label.clone())
                        .rounded(px(6.))
                        .h(px(26.))
                        .px(px(11.))
                        .bg(t.pri)
                        .text_color(t.on_pri)
                        .flex()
                        .items_center()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .when(sending, |b| b.opacity(0.6))
                        .cursor_pointer()
                        .child(label)
                        .on_click(cx.listener(|inbox, _, _, cx| inbox.send(cx)))
                }))
                .children(refused.filter(|_| item.there.is_none()).map(|r| {
                    div()
                        .id("inbox-copy-command")
                        .debug_selector(|| "inbox-copy-command".into())
                        .role(Role::Button)
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .text_color(t.t2)
                        .hover(|s| s.underline())
                        .child("Copy command")
                        .on_click(cx.listener(move |inbox, _, _, cx| inbox.copy(&r.command, cx)))
                }))
                .child(
                    div()
                        .id("inbox-open-thread")
                        .debug_selector(|| "inbox-open-thread".into())
                        .role(Role::Button)
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .text_color(t.t2)
                        .hover(|s| s.underline())
                        .child(if command.is_some() { "Copy terminal command" } else { "Open thread" })
                        .on_click(cx.listener(move |inbox, _, _, cx| match &command {
                            Some(command) => inbox.copy(command, cx),
                            None => cx.emit(Event::Open(list.clone(), key.clone())),
                        })),
                ),
        );
        div().child(asked).child(send)
    }
}

fn first_line(text: &str) -> &str {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
}

/// A question on one line, which says when there is more to read.
pub(crate) fn in_short(text: &str) -> String {
    visible(first_line(text)) + if after_first_line(text).is_empty() { "" } else { " …" }
}

/// What follows `first_line`, as the agent laid it out.
fn after_first_line(text: &str) -> &str {
    text.trim_start().split_once('\n').map_or("", |(_, rest)| rest.trim_matches('\n').trim_end())
}

/// `6 min ago`, as the frame says it.
fn ago(at: i64) -> String {
    crate::thread::elapsed(Some(at)).map_or("now".into(), |a| format!("{a} ago"))
}

impl Render for Inbox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Drawn after what is behind it, which may have taken the keyboard: a thread that opened by itself does.
        // It gets it back at the end: what had it before can be gone.
        if !self.focus.contains_focused(window, cx) {
            self.back = window.focused(cx).or(self.back.take());
            window.focus(&self.focus, cx);
        }
        if self.front.is_none() {
            self.front = Some(cx.observe_window_activation(window, |inbox, window, cx| {
                if let Some((_, stage)) = &inbox.open {
                    stage.sight.window(window, cx);
                }
            }));
        }
        let t = cx.global::<Theme>();
        let mut list = div()
            .id("inbox-rows")
            .debug_selector(|| "inbox-rows".into())
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .max_h(window.viewport_size().height - px(134. + 40. + 24.))
            .flex()
            .flex_col();
        for (at, item) in self.items.iter().enumerate() {
            list = list.child(self.row(at, item, cx));
        }
        for u in &self.unread {
            let line = div().flex().gap(px(9.)).px(px(11.)).pt(px(4.)).pb(px(9.)).text_size(px(12.5)).line_height(px(18.)).text_color(t.t2);
            let icon = div().flex().flex_none().w(px(28.)).pt(px(2.)).child(icon!("server", t.t2).size(px(14.)));
            list = list.child(line.debug_selector(|| "inbox-unread".into()).child(icon).child(div().min_w_0().flex_1().child(u.words())));
        }
        if self.items.is_empty() && self.unread.is_empty() {
            list = list.child(div().px(px(11.)).pb(px(8.)).text_color(t.t3).child("Nothing waits on you."));
        }
        let caption = div()
            .flex()
            .items_center()
            .px(px(11.))
            .pt(px(7.))
            .pb(px(9.))
            .text_size(px(13.))
            .text_color(t.t2)
            .child("Waiting on you")
            .child(div().flex_1())
            .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(window.keystroke_text_for(&crate::ToggleInbox, cx)));
        div()
            .absolute()
            .inset_0()
            .occlude()
            .key_context("Inbox")
            .on_action(cx.listener(|i, _: &crate::Next, _, cx| i.pick(1, cx)))
            .on_action(cx.listener(|i, _: &crate::Previous, _, cx| i.pick(-1, cx)))
            .on_action(cx.listener(|_, _: &crate::Close, _, cx| cx.emit(Event::Dismiss)))
            // Behind the Inbox a shell would take its keys.
            .on_action(|_: &crate::TogglePanel, _, _| {})
            .on_action(|_: &crate::ToggleShell, _, _| {})
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(Event::Dismiss)))
            .child(
                div()
                    .id("inbox")
                    .debug_selector(|| "inbox".into())
                    .role(Role::Dialog)
                    .aria_label("Inbox")
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::key_down))
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .absolute()
                    .left(px(10.))
                    .top(px(134.))
                    .w(px(430.))
                    .p(px(6.))
                    .bg(t.pop)
                    .border_1()
                    .border_color(t.line)
                    .rounded(px(12.))
                    .shadow_lg()
                    .text_color(t.t1)
                    .child(caption)
                    .child(list),
            )
    }
}

/// ⌃L from anywhere in the window but a shell.
pub(crate) fn open(_: &crate::ToggleInbox, cx: &mut gpui::App) {
    if let Some(window) = crate::shell_window(cx) {
        cx.defer(move |cx| {
            window.update(cx, |shell, window, cx| shell.toggle_inbox(window, cx)).ok();
        });
    }
}

impl Shell {
    /// Whether the mark beside Inbox shows: only and always when a line of its list waits, whatever the sidebar
    /// folds, mutes, hides or filters.
    pub(crate) fn inbox_waits(&self) -> bool {
        self.inbox_items().iter().any(|i| i.state == State::Waiting)
    }

    /// Every thread waiting on you (subs and koala's too), newest first, then each finished one not read yet.
    pub(crate) fn inbox_items(&self) -> Vec<Item> {
        let Some(data) = &self.data else { return vec![] };
        let mut items = vec![];
        let mut add = |t: &Thread, list: Option<usize>, place: String, logo: &str| {
            let key = t.key();
            let run = self.run_line(t);
            let state = match t.state {
                State::Waiting if t.pane.is_some() || run.is_some() => State::Waiting,
                State::Done if self.unread(t, &key) => State::Done,
                _ => return,
            };
            items.push(Item {
                list: list.map(|i| data.projects[i].root.clone()),
                pane: t.pane.clone(),
                there: None,
                logo: logo.to_owned(),
                agent: if run.is_some() { String::new() } else { t.head.agent.clone() },
                state,
                place: run.unwrap_or(place),
                host: t.remote.as_ref().map_or(mallee::places::this_host(), |r| r.host()).to_owned(),
                said: t.head.said.clone(),
                at: t.head.conv.active,
                key,
            });
        };
        fn walk(marks: &crate::sidebar::Marks, t: &Thread, list: Option<usize>, place: &str, add: &mut impl FnMut(&Thread, Option<usize>, String, &str)) {
            for sub in &t.subs {
                let place = format!("{place} › {}", marks.name(sub));
                add(sub, list, place.clone(), &sub.head.agent);
                walk(marks, sub, list, &place, add);
            }
        }
        add(&data.koala, None, "koala".into(), "koala");
        walk(&self.marks, &data.koala, None, "koala", &mut add);
        for (i, project) in data.projects.iter().enumerate() {
            for t in &project.threads {
                let name = self.marks.name(t);
                add(t, Some(i), name.to_owned(), &t.head.agent);
                walk(&self.marks, t, Some(i), name, &mut add);
            }
        }
        items.extend(self.there.agents().into_iter().filter(|a| a.state == State::Waiting).map(|a| Item {
            key: ThreadKey::Pane(a.id.clone()),
            list: None,
            pane: None,
            logo: a.agent.clone(),
            agent: a.agent.clone(),
            state: a.state,
            place: a.tree.clone(),
            host: a.at.machine.clone(),
            said: String::new(),
            at: a.since,
            there: Some(a),
        }));
        items.sort_by_key(|i| (i.state != State::Waiting, std::cmp::Reverse(i.at)));
        items
    }

    pub(crate) fn toggle_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inbox.is_some() {
            return self.close_inbox(window, cx);
        }
        if self.palette.is_some() {
            self.toggle_palette(window, cx);
        }
        self.there.again();
        let (items, unread) = (self.inbox_items(), self.there.unread());
        self.leave_menus(window, cx);
        let back = self.close_worktrees(window, cx);
        let inbox = cx.new(|cx| Inbox { unread, ..Inbox::new(items, back, cx) });
        cx.subscribe_in(&inbox, window, |shell, _, event: &Event, window, cx| match event {
            Event::Dismiss => shell.close_inbox(window, cx),
            Event::Open(list, key) => {
                let (list, key) = (list.clone(), key.clone());
                shell.close_inbox(window, cx);
                shell.go_thread(list, key, cx);
                // The question is in the thread itself, not in a file or shell tab left open over it.
                shell.activate_tab(0, cx);
            }
        })
        .detach();
        window.focus(&inbox.read(cx).focus.clone(), cx);
        self.inbox = Some(inbox);
        cx.notify();
    }

    fn close_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(inbox) = self.inbox.take() else { return };
        let back = inbox.read(cx).back.clone();
        self.focus_back(back, window, cx);
    }

    /// The open Inbox follows each new read of the catalog.
    pub(crate) fn sync_inbox(&mut self, cx: &mut Context<Self>) {
        if let Some(inbox) = self.inbox.clone() {
            let (items, unread) = (self.inbox_items(), self.there.unread());
            inbox.update(cx, |i, cx| {
                i.unread = unread;
                i.set_items(items, cx);
            });
        }
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl Shell {
    /// `MALLEE_DESKTOP_INBOX=1`: opens the Inbox once its questions are read and saves `MALLEE_DESKTOP_SHOT`.
    /// With `MALLEE_DESKTOP_FRAMES=<dir>` it saves a frame every 100 ms while it opens the first line, picks
    /// its second choice and sends it.
    pub(crate) fn proof_inbox(&mut self, cx: &mut Context<Self>) -> bool {
        if std::env::var_os("MALLEE_DESKTOP_INBOX").is_none() {
            return false;
        }
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        let shot = std::env::var_os("MALLEE_DESKTOP_SHOT").unwrap();
        let frames = std::env::var_os("MALLEE_DESKTOP_FRAMES").map(std::path::PathBuf::from);
        cx.spawn(async move |_, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(std::time::Duration::from_millis(ms));
            let window = cx.update(|cx| cx.windows()[0]);
            let mut n = 0;
            let mut save = |cx: &mut gpui::AsyncApp, path: Option<std::path::PathBuf>| {
                let path = path.or_else(|| frames.as_ref().map(|dir| dir.join(format!("frame-{n:04}.png"))));
                n += 1;
                window
                    .update(cx, |_, w, cx| {
                        w.draw(cx).clear(cx);
                        if let Some(path) = path {
                            w.render_to_image().expect("render").save(path).expect("save");
                        }
                    })
                    .ok();
            };
            let key = |cx: &mut gpui::AsyncApp, key: &str| {
                let stroke = gpui::Keystroke::parse_with_os(key, cx.update(|cx| cx.platform_info().os));
                window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke.expect("key"), cx)).ok();
            };
            wait(2500).await;
            let mut steps = vec![];
            if frames.is_some() {
                steps.extend([("down", 8), ("up", 8), ("enter", 8), ("2", 8), ("enter", 38)]);
            }
            for _ in 0..5 {
                wait(100).await;
                save(cx, None);
            }
            // As ⌃L does; the key itself needs the window active, which a shot's window may not be.
            if let Some(shell) = window.downcast::<Shell>() {
                shell.update(cx, |s, window, cx| s.toggle_inbox(window, cx)).ok();
            }
            for _ in 0..15 {
                wait(100).await;
                save(cx, None);
            }
            for (k, hold) in steps {
                key(cx, k);
                for _ in 0..hold {
                    wait(100).await;
                    save(cx, None);
                }
            }
            save(cx, Some(std::path::PathBuf::from(shot)));
            cx.update(|cx| cx.quit());
        })
        .detach();
        true
    }
}

#[cfg(test)]
pub(crate) mod tests;
