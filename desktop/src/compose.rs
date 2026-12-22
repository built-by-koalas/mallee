//! The last row of a thread, including the staged answer to a live question.
pub(crate) mod attach;
pub(crate) mod delivery;
pub(crate) mod input;
mod quotes;
pub(crate) mod refused;
pub(crate) mod sight;
pub(crate) mod stage;

use crate::{Theme, Thread, ThreadView, relay::form::{self, Look}};
use attach::{Attach, Attaching};
use delivery::{Action, Live, Open};
use gpui::{Context, Div, EventEmitter, FocusHandle, FollowMode, FontWeight, Role, Task, Window, div, prelude::*, px};
use input::Input;
use refused::{Refused, refused, waits};
use mallee::{asks::visible, delivery::Call, drafts::Unsent, mux::Pane, sub::State, types::ConversationHead};
use sight::Sight;
use stage::Stage;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) struct StatusChanged;
impl EventEmitter<StatusChanged> for ThreadView {}

pub(crate) struct Compose {
    pub head: ConversationHead,
    pub pane: Option<Arc<Pane>>,
    pub state: State,
    pub(crate) focus: FocusHandle,
    pub(crate) focus_on_open: bool,
    pub(crate) keyboard_ready: bool,
    pub(crate) draft: Input,
    words: Input,
    open: Option<Open>,
    /// The words are a comment on a line of the plan, never an answer of their own.
    on_plan: bool,
    pub(crate) stage: Stage,
    revision: u64,
    pub(crate) sending: bool,
    session: Option<Box<mallee::session::Session>>,
    pub(crate) replaced: bool,
    pub(crate) awaiting_advance: Option<Task<()>>,
    pending: Vec<Sent>,
    /// The message `sending` is about, if it is one.
    going: Option<Going>,
    /// The stop to do once a message called off is out of the way.
    then: Option<Action>,
    /// Without a transcript nothing retires a delivered message: the latest stays in view, and on another machine,
    /// whose transcript is not read here, all of them.
    said: Vec<gpui::SharedString>,
    /// Why its machine can't be reached now.
    pub(crate) offline: Option<String>,
    /// When this view first saw the current question or state, for agents without a transcript time.
    pub(crate) since: Option<i64>,
    pub(crate) notice: Option<(String, Task<()>)>,
    pub(crate) attach: Attach,
    /// What waits for the agent's turn to end (⌥⏎), sent one at a time as each turn ends.
    pub(crate) queue: Vec<String>,
    hold: Hold,
    /// The conversation its unsent words are kept for, and those last written down.
    kept: (String, Unsent),
    /// The plan line the draft comments on, as last kept; and whether it is from before a restart, not yet found.
    pub(crate) line: Option<((u64, String), usize, String)>,
    pub(crate) line_restored: bool,
    /// The team posts quoted here, never written down.
    quotes: Vec<quotes::Quote>,
    /// The words of messages a quote was left out of: none goes by itself.
    short: Vec<String>,
}

/// A message on its way, until its turn shows in the thread.
#[derive(Clone, Debug)]
struct Sent {
    words: gpui::SharedString,
    /// When, in ms.
    at: i64,
    /// Sent before the app was last ended: whether it arrived is not known.
    restored: bool,
    /// Its agent ended with no turn for it: it had it at most in its prompt.
    unread: bool,
}

/// The message being delivered: what calls it off, and what its words go back by.
#[derive(Clone)]
struct Going {
    call: Call,
    words: gpui::SharedString,
    /// The plan line they comment on, and the comment.
    commented: Option<(String, String)>,
    /// Who sent them from elsewhere, and keeps them.
    tell: Option<async_channel::Sender<Result<(), String>>>,
}

/// What keeps the queue back between turns.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Hold {
    #[default]
    No,
    /// Something was just sent: its turn is seen working first, or was too short to be by this time.
    Until(Instant),
    /// A send failed, and may yet have arrived: only the next turn, or something sent, lets the rest go.
    Turn,
}

/// What a button on the row of an unsent message does, by the row's place.
type OnRow = fn(&mut ThreadView, usize, &mut Context<ThreadView>);

fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// Whether a turn of this time came after a message was sent (ms): where its transcript has whole seconds only, in
/// that second or later. None for a turn with no time.
fn since(turn: &str, sent: i64) -> Option<bool> {
    let at = turn.parse::<jiff::Timestamp>().ok()?.as_millisecond();
    Some(at >= if at % 1000 == 0 { sent - sent % 1000 } else { sent })
}

/// How long a sent message may take to show as a turn.
const TURN_GRACE: Duration = Duration::from_secs(5);

/// How many of the messages a thread on another machine was sent are kept here.
const SAID: usize = 50;

/// Not in tests, but for those with a home of their own.
pub(crate) fn keeps_words() -> bool {
    !cfg!(test) || std::env::var_os("MALLEE_DESKTOP_FIXTURE").is_some()
}

impl Drop for Compose {
    fn drop(&mut self) {
        self.leave();
        self.keep().ok();
    }
}

impl Compose {
    pub fn new(head: ConversationHead, cx: &Context<ThreadView>) -> Self {
        Self {
            head,
            pane: None,
            state: State::Idle,
            focus: cx.focus_handle(),
            focus_on_open: true,
            keyboard_ready: true,
            draft: Input::default(),
            words: Input::default(),
            open: None,
            on_plan: false,
            stage: Stage::default(),
            revision: 0,
            sending: false,
            session: None,
            replaced: false,
            awaiting_advance: None,
            pending: vec![],
            going: None,
            then: None,
            said: vec![],
            offline: None,
            since: None,
            notice: None,
            attach: Attach::default(),
            queue: vec![],
            hold: Hold::No,
            kept: Default::default(),
            line: None,
            line_restored: false,
            quotes: vec![],
            short: vec![],
        }
        .restored()
    }

    /// With what was unsent when the app last had this conversation open. The queue waits for a turn, or the person.
    fn restored(mut self) -> Self {
        let key = self.key();
        if key.is_empty() || !keeps_words() {
            return self;
        }
        let conv = &self.head.conv;
        // Kept before it had a transcript, or by an app that knew it by its id alone.
        Unsent::adopt(conv.agent, &[&format!("{}\0{}", conv.id, conv.cwd), &conv.id], &key);
        let was = Unsent::read(conv.agent, &key);
        self.draft.prepend(&was.text);
        self.draft.buf.attached.clone_from(&was.attached);
        self.line.clone_from(&was.line);
        self.line_restored = was.line.is_some();
        self.queue.clone_from(&was.queue);
        if !self.queue.is_empty() {
            self.hold = Hold::Turn;
        }
        let sent = |(words, at): &(String, i64)| Sent { words: words.clone().into(), at: *at, unread: false, restored: true };
        self.pending = was.pending.iter().map(sent).collect();
        self.said = was.said.iter().map(|words| words.clone().into()).collect();
        self.short.clone_from(&was.short);
        if was.quoted {
            self.notice = Some((quotes::NOT_KEPT.into(), Task::ready(())));
        }
        self.kept = (key, was);
        self
    }

    /// What its unsent words are kept by. Taken up in a second worktree a conversation keeps its id and has another
    /// transcript, or none yet: those are two threads, each with an agent of its own. One on another machine is known
    /// by its terminal here.
    pub(super) fn key(&self) -> String {
        let conv = &self.head.conv;
        match (&self.pane, conv.file.to_string_lossy()) {
            (Some(p), _) if self.elsewhere() => Unsent::elsewhere(p),
            _ if conv.id.is_empty() => String::new(),
            (_, file) if file.is_empty() => format!("{}\0{}", conv.id, conv.cwd),
            (_, file) => format!("{}\0{file}", conv.id),
        }
    }

    /// Its conversation is on another machine, and not read here.
    fn elsewhere(&self) -> bool {
        self.head.conv.id.is_empty() && self.pane.as_ref().is_some_and(|p| !p.machine.is_empty())
    }

    /// Writes down what is unsent, where that changed: often, for the app may be ended at any time.
    pub(crate) fn keep(&mut self) -> Result<(), String> {
        let (key, agent) = (self.key(), self.head.conv.agent);
        if key.is_empty() || !keeps_words() {
            return Ok(());
        }
        // A comment at the plan's own approval has a field of its own.
        let comment = if self.on_plan { self.words.buf.text.trim() } else { "" };
        let text = [comment, &self.draft.buf.text].into_iter().filter(|words| !words.is_empty()).collect::<Vec<_>>().join("\n");
        let mut now = self.unquoted(Unsent {
            line: self.line.clone(),
            text,
            attached: self.draft.buf.attached.clone(),
            queue: self.queue.clone(),
            pending: self.pending.iter().map(|sent| (sent.words.to_string(), sent.at)).collect(),
            said: if self.elsewhere() { self.said.iter().map(|words| words.to_string()).collect() } else { vec![] },
            ..Default::default()
        });
        now.line.take_if(|_| now.text.is_empty() && now.attached.is_empty());
        if self.kept.0 == key && self.kept.1 == now || self.kept.0.is_empty() && now == Unsent::default() {
            return Ok(());
        }
        let elsewhere = self.elsewhere();
        let was = std::mem::replace(&mut self.kept, (key.clone(), now)).0;
        let written = if elsewhere {
            self.kept.1.write_over(agent, &key).map(|ended| {
                // What it was sent is not kept any longer.
                if ended {
                    self.said.clear();
                }
            })
        } else {
            self.kept.1.write(agent, &key)
        };
        // The agent went on in another conversation, and the words with it.
        if written.is_ok() && !was.is_empty() && was != key {
            Unsent::default().write(agent, &was).ok();
        }
        written.map_err(|e| format!("Your unsent words can't be kept for a restart: {e}"))
    }

    /// Who a message from here reaches, as "claude on fedora".
    pub fn recipient(&self) -> String {
        let machine = self.pane.as_ref().map_or("", |p| p.machine.as_str());
        let machine = if machine.is_empty() { mallee::places::this_host() } else { machine };
        format!("{} on {machine}", self.head.agent)
    }

    pub fn asking(&self) -> bool {
        self.open.is_some()
    }

    pub fn working(&self) -> bool {
        self.state == State::Working
    }

    /// Whether a message waits for its agent, and can be called off.
    pub(crate) fn waits(&self) -> bool {
        self.going.as_ref().is_some_and(|g| g.call.waits())
    }

    /// The page goes for good: what waits is not typed with nobody there to see it. Kept as sent and not read, it is
    /// offered again when the thread is next opened.
    pub(crate) fn leave(&self) {
        if let Some(going) = &self.going {
            going.call.off();
        }
    }

    fn editable(&self) -> bool {
        if self.replaced || !self.keyboard_ready {
            return false;
        }
        if self.asking() {
            self.stage.writing && !self.sending && self.awaiting_advance.is_none()
        } else {
            self.state != State::Waiting
        }
    }

    /// Why the queue does not go by itself, where it doesn't.
    pub(super) fn held(&self) -> Option<String> {
        let agent = &self.head.agent;
        if self.offline.is_some() {
            Some(format!("Waits for {}", self.pane.as_ref().map_or("", |p| &p.machine)))
        } else if self.state == State::Failed {
            Some(format!("Waits: {agent} stopped"))
        } else if self.session.as_ref().is_some_and(|s| s.stopped.is_some()) {
            Some(format!("Waits: you stopped {agent}"))
        } else {
            (self.hold == Hold::Turn && !self.working()).then(|| "Waits for your next message".into())
        }
    }

    /// The agent ended: what it was sent and shows no turn for, it never read. So with one from before a restart,
    /// where no agent runs or it rests. Asked once the thread is read. True when that is new.
    pub(crate) fn mark_unread(&mut self) -> bool {
        if self.sending {
            return false;
        }
        let ended = self.state == State::Failed;
        let (none, rests) = (self.pane.is_none(), matches!(self.state, State::Idle | State::Done));
        let late = now_ms() - TURN_GRACE.as_millis() as i64;
        let new = self.pending.iter_mut().filter(|sent| {
            !sent.unread && (ended || sent.restored && (none || rests && sent.at <= late))
        });
        let new = new.map(|sent| sent.unread = true).count() > 0;
        self.sweep();
        new
    }

    pub(crate) fn unfinished(&self) -> bool {
        self.sending
            || self.awaiting_advance.is_some()
            || !self.pending.is_empty()
            || !self.queue.is_empty()
            || !self.draft.buf.text.is_empty()
            || !self.draft.buf.attached.is_empty()
            || !self.words.buf.text.is_empty()
            || self.session.as_ref().is_some_and(|s| s.stopping.is_some())
    }

    pub(crate) fn refocus(&mut self) {
        self.focus_on_open = true;
        self.replaced = false;
    }

    /// Whether a word about the agent's plan can go now: nothing asked, or the plan's own approval.
    pub(crate) fn takes_plan(&self, agent: &str) -> bool {
        let approval = self.open.as_ref().map(|q| q.pane.parent.is_empty() && mallee::plan::approval(agent, &q.question.asks));
        !self.replaced && !self.sending && self.awaiting_advance.is_none() && approval.unwrap_or(self.state != State::Waiting)
    }

    /// Words that could not go where they were written, before what the draft holds.
    fn keep_words(&mut self, mut text: String) {
        if text.trim().is_empty() {
            return;
        }
        if !self.draft.buf.text.is_empty() {
            text.push('\n');
        }
        self.draft.prepend(&text);
        if self.asking() {
            self.keyboard_ready = false;
        }
    }

    /// Takes the last of these words from what is on its way.
    fn not_pending(&mut self, words: &str) -> Option<String> {
        let i = self.pending.iter().rposition(|sent| sent.words == words)?;
        Some(self.pending.remove(i).words.to_string())
    }

    /// At the plan's own approval, a line picked opens the words for a comment on it.
    pub(crate) fn comment_on_plan(&mut self, on: bool) {
        let agent = self.head.agent.clone();
        if self.asking() && self.takes_plan(&agent) {
            self.stage.writing = on;
            self.on_plan = on;
        }
    }

    /// The question was behind something else: it counts as read once it was on the screen again.
    pub(crate) fn read_again(&mut self) {
        self.stage.sight = Sight::default();
    }

    fn reset_stage(&mut self) {
        self.on_plan = false;
        let sight = std::mem::take(&mut self.stage.sight);
        self.stage = self
            .open
            .as_ref()
            .map(|q| Stage::new(&q.question.asks, &q.pane.agent, q.question.custom))
            .unwrap_or_default();
        self.stage.sight = sight;
    }

    fn input(&self) -> &Input {
        if self.stage.writing { &self.words } else { &self.draft }
    }

    fn input_mut(&mut self) -> &mut Input {
        if self.stage.writing { &mut self.words } else { &mut self.draft }
    }

    /// The composer shows this question: same owner (the thread's agent, or the named sub) and text.
    pub fn shows_question(&self, sub: Option<&str>, text: &str) -> bool {
        self.open.as_ref().is_some_and(|q| {
            let owner = match sub {
                None => q.pane.parent.is_empty(),
                Some(name) => {
                    !q.pane.parent.is_empty()
                        && (q.pane.id == mallee::mux::pane_of(name) || (!q.pane.name.is_empty() && q.pane.name == name))
                }
            };
            owner && q.question.asks.text.trim() == text.trim()
        })
    }

    pub fn received<'a>(&mut self, turns: impl Iterator<Item = &'a mallee::readers::Turn>) {
        if self.pending.is_empty() {
            return;
        }
        // A thread opened again is read from its start: the same words said earlier are another message.
        let here = self.pane.as_ref().is_none_or(|p| p.machine.is_empty());
        let short = &self.short;
        let same = |turn: &str, sent: &str| turn.trim() == sent.trim() || short.iter().any(|w| w == sent) && quotes::around(turn, sent);
        let new = |t: &mallee::readers::Turn, sent: &Sent| match since(&t.at, sent.at) {
            Some(since) if here || sent.restored => since,
            _ => !sent.restored,
        };
        for t in turns.filter(|t| t.kind == "asked") {
            if let Some(i) = self.pending.iter().position(|sent| same(&t.text, &sent.words) && new(t, sent)) {
                self.pending.remove(i);
            }
        }
    }
}

impl ThreadView {
    pub(crate) fn bind(&mut self, thread: &Thread, cx: &mut Context<Self>) {
        if self.compose.replaced {
            self.compose.refocus();
        }
        self.compose.head = thread.head.clone();
        let pane = thread.running_pane();
        let same = match (&self.compose.pane, pane) {
            (Some(a), Some(b)) => a.same_recipient(b),
            // The catalog can predate a freshly resumed pane. Its live observer detects exit.
            (Some(_), None) => self.compose.state != State::Failed || self.compose.unfinished(),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.compose.pane = pane.cloned();
            self.compose.session = None;
            // Only its terminal says whose words were kept.
            if self.compose.elsewhere() && self.compose.kept.0.is_empty() && !self.compose.unfinished() {
                let bound = std::mem::replace(&mut self.compose, Compose::new(thread.head.clone(), cx));
                self.compose = bound.restored();
            }
            self.refresh_live(Live { state: thread.state, open: None }, cx);
        }
    }

    pub(crate) fn refresh_live(&mut self, live: Live, cx: &mut Context<Self>) {
        let c = &mut self.compose;
        if live.state == State::Working {
            c.hold = Hold::No;
            if let Some(s) = c.session.as_mut().filter(|s| s.stopping.is_some())
                && s.stop_failed()
            {
                let note = std::mem::take(&mut s.note);
                self.notice(note, cx);
            }
        }
        let c = &mut self.compose;
        let changed = match (&c.open, &live.open) {
            (Some(a), Some(b)) => !a.same_display(b),
            (None, None) => false,
            _ => true,
        };
        if !changed && live.state == c.state {
            return self.send_queued(cx);
        }
        c.state = live.state;
        c.since = Some(mallee::now());
        if let Some(s) = c.session.as_mut() {
            s.observe_turn(live.state);
        }
        if changed {
            let focus_changed = !c.keyboard_ready
                || (c.asking() && c.awaiting_advance.is_none())
                || (live.open.is_some() && !c.draft.buf.text.is_empty());
            c.keyboard_ready = !focus_changed;
            let stale = c.asking()
                && !c.sending
                && c.awaiting_advance.is_none()
                && (c.stage.pick.is_some() || !c.stage.ticks.is_empty() || c.stage.writing);
            c.revision += 1;
            let words = std::mem::take(&mut c.words);
            // A comment being written at the agent's own approval outlives it.
            if c.on_plan && !c.sending && c.awaiting_advance.is_none() {
                c.keep_words(words.buf.text.clone());
            }
            c.open = live.open;
            c.reset_stage();
            c.read_again();
            c.awaiting_advance = None;
            if stale {
                self.notice(
                    if live.state == State::Failed {
                        "The agent is offline. Nothing was sent."
                    } else {
                        "The question changed or closed. Nothing was sent."
                    }
                    .into(),
                    cx,
                );
            } else if focus_changed {
                self.notice("The input target changed. Click it or press Tab to continue.".into(), cx);
            }
        }
        cx.emit(StatusChanged);
        self.update_tail(false, cx);
        self.send_queued(cx);
    }

    /// On every look at the agent: the next queued message, once it rests. Not after you stopped it, as
    /// in the TUI, nor to one that ended: the queue waits for its next turn then.
    fn send_queued(&mut self, cx: &mut Context<Self>) {
        let c = &mut self.compose;
        let stopped = c.session.as_ref().is_some_and(|s| s.stopped.is_some() || s.stopping.is_some());
        let held = match c.hold {
            Hold::No => false,
            Hold::Until(at) => cx.background_executor().now() < at,
            Hold::Turn => true,
        };
        // One short of its quote is the person's to send, and those after it wait their turn.
        let short = c.queue.first().is_some_and(|words| c.short.contains(words));
        let busy = !matches!(c.state, State::Idle | State::Done) || stopped || held || short || c.sending || c.replaced || c.offline.is_some();
        let asking = c.asking();
        if let Some(next) = mallee::session::next_queued(&mut c.queue, busy, asking) {
            self.dispatch(Action::Say(next), None, cx);
        }
    }

    /// ⌥⏎: while the agent works the draft waits for its turn to end; else it goes now.
    pub(crate) fn queue_draft(&mut self, cx: &mut Context<Self>) {
        let c = &mut self.compose;
        if !c.working() || c.asking() || !c.editable() || c.draft.marked.is_some() {
            return self.submit(cx);
        }
        if c.draft.buf.text.trim().is_empty() && c.draft.buf.attached.is_empty() {
            return;
        }
        let (words, comment) = self.take_draft();
        // The same words as a message long gone are not short of its quote.
        let c = &mut self.compose;
        c.short.retain(|w| c.queue.contains(w) || c.pending.iter().any(|sent| *w == *sent.words));
        self.compose.queue.push(comment.map_or(words, |(plan, reply)| plan.words(&reply)));
        self.update_tail(true, cx);
    }

    /// The draft as its message, what is attached with it, and the comment it is while a plan line is picked.
    fn take_draft(&mut self) -> (String, Option<(mallee::plan::Plan, mallee::plan::Reply)>) {
        let draft = std::mem::take(&mut std::mem::take(&mut self.compose.draft).buf);
        let command = draft.text.trim_start().starts_with('/');
        let words = draft.sent();
        let comment = if command { None } else { self.plan.comment(&words) };
        if comment.is_some() {
            self.plan.picked = None;
        }
        (words, comment)
    }

    /// What is unsent, written down with the plan line it comments on.
    pub(crate) fn keep(&mut self, cx: &mut Context<Self>) {
        self.compose.line.clone_from(&self.plan.picked);
        if let Err(why) = self.compose.keep() {
            self.notice(why, cx);
        }
    }

    /// Once the thread is read after a restart: the line commented on is found in the plan as it is now, else the
    /// words name it.
    pub(crate) fn find_line(&mut self) {
        if !std::mem::take(&mut self.compose.line_restored) || self.plan.picked_line().is_some() {
            return;
        }
        let Some((_, _, line)) = self.plan.picked.take() else { return };
        self.plan.repick(&line);
        if self.plan.picked_line().is_none() {
            self.compose.draft.prepend(&format!("On “{line}”: "));
        }
    }

    /// Queued, and sent by the person now: one the queue would hold until a next turn that may never come.
    fn send_now(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.compose.queue.len() && self.takes_message(cx) {
            let words = self.compose.queue.remove(i);
            self.compose.short.retain(|w| *w != words);
            self.dispatch(Action::Say(words), None, cx);
        }
    }

    fn send_again(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.compose.pending.get(i).is_some_and(|sent| sent.unread) && self.takes_message(cx) {
            let words = self.compose.pending.remove(i).words;
            self.dispatch(Action::Say(words.to_string()), None, cx);
        }
    }

    /// Only a transcript read here says that something was not read.
    fn unread_says(&self) -> String {
        let how = if self.file.as_os_str().is_empty() { "May not have been read" } else { "Not read" };
        format!("{how} by {}", self.compose.head.agent)
    }

    fn let_go(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.compose.pending.get(i).is_some_and(|sent| sent.unread) {
            self.compose.pending.remove(i);
        }
        self.update_tail(false, cx);
    }

    /// Whether a message can go now; the page says why not.
    fn takes_message(&mut self, cx: &mut Context<Self>) -> bool {
        let c = &self.compose;
        let why = if c.asking() || c.state == State::Waiting {
            "Answer the question first. Nothing was sent."
        } else if c.replaced || c.sending || c.awaiting_advance.is_some() {
            "Another message is on its way. Nothing was sent."
        } else {
            return true;
        };
        self.notice(why.into(), cx);
        false
    }

    pub(crate) fn unqueue(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.compose.queue.len() {
            self.compose.queue.remove(i);
        }
        self.update_tail(false, cx);
    }

    pub(crate) fn update_tail(&self, follow: bool, cx: &mut Context<Self>) {
        let n = self.list.item_count();
        self.list.remeasure_items(n.saturating_sub(1)..n);
        if follow {
            self.list.set_follow_mode(FollowMode::Tail);
        }
        cx.notify();
    }

    pub(crate) fn notice(&mut self, text: String, cx: &mut Context<Self>) {
        let timeout = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            this.update(cx, |this, cx| {
                this.compose.notice = None;
                cx.notify();
            })
            .ok();
        });
        // The core's terminal toggle shortcut belongs to the TUI.
        let text = text.replace(" · ⌃\\ to finish or clear it", ". Finish or clear it there before sending.");
        self.compose.notice = Some((text, timeout));
        cx.notify();
    }

    pub(crate) fn floating_notice(&self, t: &Theme) -> Option<Div> {
        let (message, _) = self.compose.notice.as_ref()?;
        Some(
            div()
                .debug_selector(|| "thread-notice".into())
                .absolute()
                .top(px(14.))
                .right(px(16.))
                .max_w(px(345.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(9.))
                .bg(t.pop)
                .shadow_md()
                .border_1()
                .border_color(t.line2)
                .text_size(px(13.))
                .line_height(px(18.))
                .child(message.clone()),
        )
    }

    fn stage(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let c = &mut self.compose;
        let Some(q) = &c.open else { return };
        if c.replaced || c.sending || c.awaiting_advance.is_some() || refused(&q.pane, &q.question).is_some() {
            return;
        }
        if let Err(why) = c.stage.sight.read(cx) {
            return self.refuse(why, cx);
        }
        c.stage.choose(&q.question.asks, n);
        c.on_plan = false;
        c.keyboard_ready = true;
        c.notice = None;
        window.focus(&c.focus, cx);
        self.update_tail(true, cx);
    }

    /// An answer to a question that was not on the screen, or not long enough, does nothing but say so. One
    /// taller than the page moves towards its top.
    fn refuse(&mut self, why: &str, cx: &mut Context<Self>) {
        if self.compose.stage.sight.cut() {
            // Less than a page: the notice takes its row from the page, and what was seen must join on.
            self.list.scroll_by(-(self.list.viewport_bounds().size.height - px(140.)).max(px(40.)));
        }
        self.notice(why.into(), cx);
    }

    pub(crate) fn escape(&mut self, cx: &mut Context<Self>) {
        if self.compose.waits() {
            self.stop(cx);
        } else if self.compose.asking() {
            self.compose.reset_stage();
            self.update_tail(false, cx);
        } else if self.plan.picked_line().is_some() {
            self.plan.picked = None;
            self.update_tail(false, cx);
        } else {
            self.stop(cx);
        }
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        let off = self.call_off(cx);
        if self.compose.working() {
            self.stop_by(Action::Stop, off, cx);
        }
    }

    /// Now, or once the message called off is out of the way.
    fn stop_by(&mut self, stop: Action, off: bool, cx: &mut Context<Self>) {
        if off {
            self.compose.then = Some(stop);
        } else {
            self.dispatch(stop, None, cx);
        }
    }

    /// Calls off the message that still waits for its agent: true where there was one. Its words are back at once, not
    /// when the agent is up.
    fn call_off(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(going) = self.compose.going.clone().filter(|g| g.call.off()) else { return false };
        if let Some(tell) = &going.tell {
            tell.try_send(Err(mallee::session::CALLED_OFF.into())).ok();
            self.compose.hold = Hold::Turn;
            self.compose.not_pending(&going.words);
        } else {
            self.put_back(Some(&going.words), going.commented, false, mallee::session::CALLED_OFF.into(), cx);
        }
        self.keep(cx);
        self.update_tail(false, cx);
        true
    }

    /// What did not go is back where it was written, and the page says why. `approving`: said at the plan's own approval.
    fn put_back(&mut self, sent: Option<&str>, commented: Option<(String, String)>, approving: bool, why: String, cx: &mut Context<Self>) {
        let c = &mut self.compose;
        let raw = sent.and_then(|words| c.not_pending(words));
        if raw.is_some() || approving {
            c.hold = Hold::Turn;
        }
        // One that was queued says its line in its words.
        let queued = raw.as_deref().and_then(mallee::plan::said).and_then(|said| match said {
            mallee::plan::Said::Comment { line, words } => Some((line, words.to_owned())),
            _ => None,
        });
        if let Some((line, words)) = commented.or(queued) {
            self.plan.repick(&line);
            // Refused by the question it was typed at: still in that field.
            if !(approving && c.asking() && c.words.buf.text == words) {
                // Another line is picked by now, or the plan went: the words name theirs.
                let same = self.plan.picked_line() == Some(line.as_str());
                c.keep_words(if same { words } else { format!("On “{line}”: {words}") });
            }
        } else if let Some(raw) = raw {
            // Not a comment: a line picked with nothing written yet must not make it one.
            if c.draft.buf.text.is_empty() && c.draft.buf.attached.is_empty() {
                self.plan.picked = None;
            }
            c.keep_words(raw);
        }
        // A quote it came back with may be gone by now.
        let why = self.compose.sweep().map_or(why.clone(), |gone| format!("{why} {gone}"));
        self.notice(why, cx);
    }

    /// Stops the turn of the agent whose question can't be answered here.
    fn stop_asking(&mut self, cx: &mut Context<Self>) {
        if let Some(q) = self.compose.open.clone().filter(|q| refused(&q.pane, &q.question).is_some()) {
            let off = self.call_off(cx);
            self.stop_by(Action::StopAsking(Box::new(q)), off, cx);
        }
    }

    /// A no to the request that can't be answered here: `n` is the choice that says it.
    fn refuse_asking(&mut self, n: u64, cx: &mut Context<Self>) {
        if let Some(q) = self.compose.open.clone().filter(|q| refused(&q.pane, &q.question).is_some()) {
            self.dispatch(Action::Answer(Box::new(q), mallee::asks::Reply::Choices(vec![n]), vec![]), None, cx);
        }
    }

    pub(crate) fn submit(&mut self, cx: &mut Context<Self>) {
        let c = &self.compose;
        if c.going.as_ref().is_some_and(|g| g.call.is_off()) {
            return self.notice(format!("{} is still starting. Nothing was sent. Send again in a moment.", c.head.agent), cx);
        }
        if c.sending || c.awaiting_advance.is_some() || (c.editable() && c.input().marked.is_some()) {
            return;
        }
        if c.editable() && c.input().buf.text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t')) {
            return self.notice("Remove control characters before sending.".into(), cx);
        }
        let action = if c.asking() && c.on_plan && !c.words.buf.text.trim().is_empty() {
            let Some((plan, reply)) = self.plan.comment(&c.words.buf.text).filter(|_| c.takes_plan(&c.head.agent)) else {
                return self.notice("The plan changed. Pick its line again. Nothing was sent.".into(), cx);
            };
            self.plan.picked = None;
            Action::Plan(Box::new(plan), reply)
        } else if let Some(q) = &c.open {
            if let Some(r) = refused(&q.pane, &q.question) {
                return self.notice(r.says, cx);
            }
            if let Err(why) = c.stage.sight.read(cx) {
                return self.refuse(why, cx);
            }
            let Some(reply) = c.stage.reply(&q.question.asks, &c.words.buf.text) else {
                let reason = if c.stage.writing { "Type an answer first." } else { "Choose an option first." };
                return self.notice(reason.into(), cx);
            };
            Action::Answer(Box::new(q.clone()), reply, c.stage.ticks.clone())
        } else {
            let draft = &c.draft.buf;
            if !c.editable() || (draft.text.trim().is_empty() && draft.attached.is_empty()) {
                return;
            }
            match self.take_draft() {
                (_, Some((plan, reply))) => Action::Plan(Box::new(plan), reply),
                (words, None) => Action::Say(words),
            }
        };
        self.dispatch(action, None, cx);
    }

    /// Words written elsewhere (a review's reply) sent to this thread's agent, as the composer sends its own.
    /// The delivery's outcome arrives on the channel; a failure stays with the sender, never in this draft.
    /// None while it can take none: it is sending, asking, waiting or replaced.
    pub(crate) fn say(&mut self, text: String, cx: &mut Context<Self>) -> Option<async_channel::Receiver<Result<(), String>>> {
        let c = &self.compose;
        if c.replaced || c.sending || c.awaiting_advance.is_some() || c.asking() || c.state == State::Waiting {
            return None;
        }
        let (tell, outcome) = async_channel::bounded(1);
        self.dispatch(Action::Say(text), Some(tell), cx);
        Some(outcome)
    }

    /// A word about the agent's plan, sent through its own approval where that is what it asks.
    /// The outcome arrives as `say`'s does; None while it can take none.
    pub(crate) fn reply_plan(
        &mut self,
        plan: mallee::plan::Plan,
        reply: mallee::plan::Reply,
        cx: &mut Context<Self>,
    ) -> Option<async_channel::Receiver<Result<(), String>>> {
        if !self.compose.takes_plan(&plan.agent) {
            return None;
        }
        let (tell, outcome) = async_channel::bounded(1);
        self.dispatch(Action::Plan(Box::new(plan), reply), Some(tell), cx);
        Some(outcome)
    }

    /// `tell`, when given, hears how the delivery ended, and a failed message is its sender's to keep.
    fn dispatch(&mut self, action: Action, tell: Option<async_channel::Sender<Result<(), String>>>, cx: &mut Context<Self>) {
        if self.compose.replaced || self.compose.sending {
            return;
        }
        let head = self.compose.head.clone();
        let mut pane = self.compose.pane.clone();
        let revision = self.compose.revision;
        let answering = matches!(action, Action::Answer(..));
        // Words about the plan, through the agent's own approval.
        let planning = matches!(action, Action::Plan(..));
        let approving = planning && self.compose.asking();
        let stopping = matches!(action, Action::Stop | Action::StopAsking(_));
        let stops = matches!(action, Action::Stop);
        // What is queued for this agent waits for the person, as after any stop.
        let holds = matches!(&action, Action::StopAsking(q) if pane.as_ref().is_some_and(|p| p.id == q.pane.id));
        let call = Call::default();
        let mut sent = None;
        let mut commented = None;
        let said = match &action {
            Action::Say(text) => Some(text.clone()),
            Action::Plan(plan, reply) => {
                if let mallee::plan::Reply::Comment { line, words } = reply {
                    commented = Some((line.clone(), words.clone()));
                }
                // An approval answered is no message in the thread.
                (!self.compose.asking()).then(|| plan.words(reply))
            }
            _ => None,
        };
        if let Some(text) = said {
            let words = gpui::SharedString::from(text);
            self.compose.pending.push(Sent { words: words.clone(), at: now_ms(), restored: false, unread: false });
            self.keep(cx);
            sent = Some(words.clone());
            self.compose.going = Some(Going { call: call.clone(), words, commented: commented.clone(), tell: tell.clone() });
            if pane.is_none() || self.compose.state == State::Failed && delivery::resumable(&head, pane.as_deref()) {
                self.notice(format!("Taking it up with {}…", head.agent), cx);
            }
        }
        self.compose.sending = true;
        self.update_tail(true, cx);
        let mut session = self.compose.session.take();
        let was = pane.clone();
        let its = call.clone();
        let task = cx.background_spawn(async move {
            let result = delivery::deliver(&head, &mut pane, &mut session, action, &its);
            (pane, session, result)
        });
        cx.spawn(async move |this, cx| {
            let (pane, session, result) = task.await;
            let off = call.is_off();
            if let Some(tell) = tell.as_ref().filter(|_| !off) {
                tell.try_send(result.clone().map(|_| ())).ok();
            }
            this.update(cx, |this, cx| {
                let c = &mut this.compose;
                c.sending = false;
                c.going = None;
                let then = c.then.take();
                c.session = session;
                if let Some(s) = c.session.as_mut() {
                    s.observe_turn(c.state);
                }
                // Taken up again in a new pane, unless the thread got another meanwhile.
                let same = |a: &Option<Arc<Pane>>, b: &Option<Arc<Pane>>| a.as_ref().map(|p| (&p.id, p.pid)) == b.as_ref().map(|p| (&p.id, p.pid));
                if !same(&pane, &was) && (c.pane.is_none() || same(&c.pane, &was)) {
                    // Its own state is seen at the next look.
                    (c.pane, c.state) = (pane, State::Idle);
                }
                match result {
                    Ok(typed) => {
                        if holds {
                            c.hold = Hold::Turn;
                        }
                        if !stopping {
                            c.hold = Hold::Until(cx.background_executor().now() + TURN_GRACE);
                        }
                        if let Some(words) = sent
                            && (!typed || this.file.as_os_str().is_empty())
                            && let Some(i) = c.pending.iter().rposition(|sent| sent.words == words)
                        {
                            c.pending.remove(i);
                            // Answered at the agent's own approval, it is no message in the thread.
                            if !c.elsewhere() {
                                c.said.clear();
                            }
                            c.said.extend(typed.then_some(words));
                            c.said.drain(..c.said.len().saturating_sub(SAID));
                        }
                        if (answering || approving) && c.revision == revision {
                            if approving {
                                c.words = Input::default();
                                c.stage.writing = false;
                                c.on_plan = false;
                            }
                            // Sending keys is not an acknowledgment. A new prompt cancels this timer.
                            c.awaiting_advance = Some(cx.spawn(async |this, cx| {
                                cx.background_executor().timer(Duration::from_secs(4)).await;
                                this.update(cx, |this, cx| {
                                    this.compose.awaiting_advance = None;
                                    this.compose.reset_stage();
                                    this.notice(
                                        "Still waiting for an answer. Choose again or finish in Terminal.".into(),
                                        cx,
                                    );
                                    this.update_tail(false, cx);
                                })
                                .ok();
                            }));
                        }
                    }
                    // Its words are back since it was called off; why its agent did not come up is still news.
                    Err(why) if off => {
                        if why != mallee::session::CALLED_OFF {
                            this.notice(why, cx);
                        }
                    }
                    Err(_) if tell.is_some() => {
                        if planning {
                            c.hold = Hold::Turn;
                        }
                        if let Some(sent) = sent {
                            c.not_pending(&sent);
                        }
                    }
                    // Whether it has them can't be seen from here: the person looks, and sends them again or lets them go.
                    Err(why) if c.elsewhere() && sent.is_some() && mallee::sub::maybe_sent(&why) => {
                        c.hold = Hold::Turn;
                        if let Some(sent) = c.pending.iter_mut().rfind(|p| Some(&p.words) == sent.as_ref()) {
                            sent.unread = true;
                        }
                        this.notice(why, cx);
                    }
                    Err(why) => {
                        // Refused too: the person pressed Stop, and nothing is to go by itself after that.
                        if holds || stops {
                            c.hold = Hold::Turn;
                        }
                        // Its key may have gone all the same, and be read late: Enter alone sends no second one.
                        if answering && c.revision == revision {
                            c.stage.pick = None;
                        }
                        this.put_back(sent.as_deref(), commented, approving, why, cx);
                    }
                }
                this.update_tail(false, cx);
                match then {
                    // The turn ended by itself meanwhile: what is queued still waits for the person, as after any stop.
                    Some(Action::Stop) if !this.compose.working() => this.compose.hold = Hold::Turn,
                    Some(stop) => this.dispatch(stop, None, cx),
                    None => {}
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn footer(&self, t: &Theme, cx: &Context<Self>) -> Div {
        let c = &self.compose;
        let mut footer = div().w_full();
        if c.replaced {
            return footer
                .text_color(t.t2)
                .child("The agent changed. Select a thread to continue. Your draft stays with the original agent.");
        }
        if !c.keyboard_ready {
            footer = footer.child(
                div().text_color(t.t3).text_size(px(13.)).pb(px(8.)).child("Click or press Tab to continue here."),
            );
        }
        let line = |id: &'static str, says: String| {
            div().debug_selector(move || id.into()).pb(px(18.)).text_size(px(14.)).text_color(t.t2).child(says)
        };
        let machine = c.pane.as_ref().map_or("", |p| p.machine.as_str());
        if c.elsewhere() {
            footer = footer.child(line("elsewhere", format!("This conversation is on {machine} and isn't shown here yet, only what you send.")));
        }
        for (i, text) in c.said.iter().chain(c.pending.iter().filter(|sent| !sent.unread).map(|sent| &sent.words)).enumerate() {
            let words = self.person().debug_selector(move || format!("said-{i}"));
            footer = footer.child(words.pb(px(24.)).text_color(t.t2).child(self.plan_person_body(text, &[], t)));
        }
        for (i, sent) in c.pending.iter().enumerate().filter(|(_, sent)| sent.unread) {
            let says = self.unread_says();
            let ids = ["unread", "unread-send", "unread-drop"];
            footer = footer.child(self.unsent(ids, i, &sent.words, says, Some(("Send again", Self::send_again)), ("Let it go", Self::let_go), t, cx));
        }
        let resumable = delivery::resumable(&c.head, c.pane.as_deref());
        if let Some(offline) = &c.offline {
            let then = if c.state == State::Failed && resumable { format!(" Then your next message starts {} again.", c.head.agent) } else { String::new() };
            footer = footer.child(line("machine-offline", format!("{offline} What you write stays here until {machine} is back.{then}")));
        }
        let queue = || c.queue.iter().enumerate().map(|(i, words)| self.queued(i, words, t, cx));
        if let Some(q) = &c.open {
            // The question has the message box's place: words that came back unsent, or wait there, are not lost.
            let kept = Some(c.draft.buf.text.trim()).filter(|words| !words.is_empty());
            let kept = kept.map(|words| line("kept-words", format!("Kept in the message box until this is answered: “{words}”")).line_clamp(2));
            return footer.children(queue()).children(kept).child(self.ask(q, t, cx));
        }
        // What it does on a machine that doesn't answer is not known.
        if c.working() && c.offline.is_none() {
            let agent = &c.head.agent;
            footer = footer.child(
                div()
                    .debug_selector(|| "working".into())
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mt(px(4.))
                    .mb(px(18.))
                    .text_size(px(14.))
                    .text_color(t.t2)
                    .child(crate::icons::agent_icon(agent, 18., t))
                    .child("Working")
                    .when_some(crate::thread::elapsed(self.live_since()), |d, age| {
                        d.child(div().text_color(t.t3).child(format!("· {age}")))
                    }),
            );
        }
        // Being stopped, what it last said can still be that it asks.
        if c.state == State::Waiting && !c.sending {
            let says = c.pane.as_ref().map_or_else(|| "Check the pending question in the agent’s terminal.".into(), |p| waits(p));
            return footer.children(queue()).child(div().text_color(t.t2).text_size(px(14.)).child(says));
        }
        let working = c.working();
        if c.state == State::Failed && c.offline.is_none() && !c.sending {
            let agent = &c.head.agent;
            let says = if resumable && c.elsewhere() {
                format!("{agent} ended, or the connection to {machine} was lost. Your next message starts it again there, in the same conversation. If it still runs there, that ends it first, even in the middle of a turn.")
            } else if resumable {
                format!("{agent} stopped. Your next message starts it again.")
            } else if agent == "codex" && c.elsewhere() {
                format!("{agent} ended, or the connection to {machine} was lost. {} Start a new thread to go on.", mallee::sub::CODEX_ENDED)
            } else {
                format!("{agent} has ended and can't be taken up again from here. Start a new thread to go on.")
            };
            footer = footer.child(line("agent-stopped", says));
        }
        footer.children(queue()).children(self.plan_comment_bar(t, cx)).child(
            self.person()
                .children(self.attached(t, cx))
                .child(self.editor(&c.head.agent, t, cx))
                .when(working, |d| {
                    d.child(div().pt(px(6.)).text_size(px(12.)).text_color(t.t3).child("⏎ steers · ⌥⏎ queues for when it is done"))
                })
                .children(self.attach_menu(t, cx)),
        )
    }

    /// A message queued for the end of the turn, with its ×, and why it waits where nothing will let it go.
    fn queued(&self, i: usize, words: &str, t: &Theme, cx: &Context<Self>) -> Div {
        let short = self.compose.queue.iter().take(i + 1).position(|w| self.compose.short.contains(w));
        let short = short.map(|at| if at == i { "Waits: its quoted post is gone" } else { "Waits for the one before it" }.to_owned());
        let held = short.or_else(|| self.compose.held());
        let send = held.is_some().then_some(("Send now", Self::send_now as OnRow));
        let drop = ("Remove from the queue", Self::unqueue as OnRow);
        self.unsent(["queued", "queued-send", "unqueue"], i, words, held.unwrap_or_else(|| "Queued".into()), send, drop, t, cx)
    }

    /// Words the agent does not have, with what can be done about them. `ids` are the row's, its send's and its ×'s.
    #[allow(clippy::too_many_arguments)]
    fn unsent(
        &self,
        ids: [&'static str; 3],
        i: usize,
        words: &str,
        says: String,
        send: Option<(&'static str, OnRow)>,
        (dropped, drop): (&'static str, OnRow),
        t: &Theme,
        cx: &Context<Self>,
    ) -> Div {
        let hover = t.hov;
        let button = |id: &'static str, label: &'static str| {
            div()
                .id((id, i))
                .debug_selector(move || format!("{id}-{i}"))
                .role(Role::Button)
                .aria_label(label)
                .flex_none()
                .h(px(18.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
        };
        self.person().pb(px(18.)).child(
            div()
                .debug_selector(move || format!("{}-{i}", ids[0]))
                .flex()
                .items_start()
                .gap(px(10.))
                .text_color(t.t2)
                .child(div().flex_1().min_w_0().child(self.plan_person_body(words, &[], t)))
                .child(div().flex_none().pt(px(2.)).text_size(px(12.)).text_color(t.t3).child(says))
                .children(send.map(|(label, send)| {
                    button(ids[1], label)
                        .mt(px(2.))
                        .px(px(5.))
                        .text_size(px(12.))
                        .text_color(t.t1)
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| send(this, i, cx)))
                }))
                .child(
                    button(ids[2], dropped)
                        .mt(px(3.))
                        .w(px(18.))
                        .child(icon!("x", t.t3).size(px(10.)))
                        .on_click(cx.listener(move |this, _, _, cx| drop(this, i, cx))),
                ),
        )
    }

    fn ask(&self, q: &Open, t: &Theme, cx: &Context<Self>) -> Div {
        let c = &self.compose;
        let rev = c.revision;
        let a = &q.question.asks;
        let name = q.name();
        let machine = q.machine();
        let status = if q.pane.id != c.head.pane && !q.pane.parent.is_empty() {
            let parent = if c.head.asked == "koala" { "koala" } else { &c.head.agent };
            format!("sub of {parent} · {machine}")
        } else {
            crate::thread::elapsed(self.live_since()).map_or("waiting".into(), |age| format!("waiting {age}"))
        };
        // As it is, not as Markdown, which leaves out backticks and where a link goes: it can be a command to approve.
        let text = div().debug_selector(|| "asks-text".into()).child(visible(&a.text));
        let mut body = self.question_heading(text, format!("{name} asks"), "◆", t.wait, &status, t);
        if let Some(Refused { says, command }) = refused(&q.pane, &q.question) {
            let stopping = c.sending && !c.waits();
            // the one answer that goes from here (mallee::asks::no)
            let no = mallee::asks::no(&q.pane.agent, a).filter(|_| q.question.request.is_none() && q.question.verified());
            return body.child(div().debug_selector(|| "refused".into()).text_color(t.t2).child(says)).child(
                div()
                    .mt(px(12.))
                    .flex()
                    .gap(px(8.))
                    .child(form::button("copy-command", "Copy command", Look::Plain, true, t).on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.clone()));
                        this.notice(format!("Copied: {command}"), cx);
                    })))
                    .children(no.map(|n| {
                        form::button("refuse-asking", "Don’t run it", Look::Plain, !c.sending, t).on_click(cx.listener(move |this, _, _, cx| {
                            if this.compose.revision == rev {
                                this.refuse_asking(n, cx);
                            }
                        }))
                    }))
                    .child(form::button("stop-asking", if stopping { "Stopping…" } else { "Stop turn" }, Look::Plain, !stopping, t).on_click(cx.listener(move |this, _, _, cx| {
                        if this.compose.revision == rev {
                            this.stop_asking(cx);
                        }
                    }))),
            );
        }
        let rows = c.stage.own.unwrap_or(0).max(a.options.len());
        for n in 1..=rows {
            let own = c.stage.own == Some(n);
            let selected = c.stage.selected(n);
            let label = if own { "Something else…".to_owned() } else { visible(&a.options[n - 1]) };
            let hover = t.hov;
            body = body.child(
                div()
                    .id(("answer", n))
                    .debug_selector(move || format!("answer-{n}"))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .aria_selected(selected)
                    .cursor_pointer()
                    .min_h(px(38.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(11.))
                    .py(px(5.))
                    .rounded(px(8.))
                    .text_size(px(15.))
                    .line_height(px(21.))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .when(selected, |r| r.border_color(t.tint).bg(t.tint_s))
                    .when(!selected, |r| r.hover(move |s| s.bg(hover)))
                    .child(
                        div()
                            .min_w(px(10.))
                            .text_size(px(12.))
                            .text_color(if selected { t.tint_t } else { t.t3 })
                            .child(n.to_string()),
                    )
                    .child(div().flex_1().min_w_0().when(own, |d| d.text_color(t.t3)).child(label))
                    .when_some(a.notes.get(n - 1).filter(|s| !s.is_empty()), |r, note| {
                        r.child(
                            div()
                                .max_w(gpui::relative(0.55))
                                .text_size(px(12.5))
                                .line_height(px(17.))
                                .text_color(t.t3)
                                .child(visible(note)),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.compose.revision == rev {
                            this.stage(n, window, cx);
                        }
                    })),
            );
        }
        // The question with its choices, apart from what is written and sent under it, which changes size.
        let asked = body.mt_0().mb_0().pb_0().relative().child(c.stage.sight.mark());
        let mut body = div().mt(px(6.)).mb(px(16.)).pb(px(4.)).child(asked);
        if c.stage.writing {
            body = body.child(self.person().child(self.editor(name, t, cx)));
        }
        let label = if c.awaiting_advance.is_some() {
            format!("Sent · Waiting for {name}…")
        } else {
            format!("Send to {name} on {machine}")
        };
        body.child(
            div().mt(px(12.)).flex().child(
                div()
                    .id("send-answer")
                    .debug_selector(|| "send-answer".into())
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
                    .when(c.sending || c.awaiting_advance.is_some(), |b| b.opacity(0.6))
                    .cursor_pointer()
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.compose.focus, cx);
                        if this.compose.revision == rev {
                            this.submit(cx);
                        }
                    })),
            ),
        )
    }
}

impl Attaching for ThreadView {
    fn attach(&self) -> &Attach {
        &self.compose.attach
    }
    fn attach_mut(&mut self) -> &mut Attach {
        &mut self.compose.attach
    }
    fn checkout(&self) -> std::path::PathBuf {
        // The transcript names no folder until there is one.
        let cwd = &self.compose.head.cwd;
        if cwd.is_empty() { self.cwd.clone() } else { cwd.into() }
    }
}

#[cfg(test)]
mod life;
#[cfg(test)]
mod tests;
