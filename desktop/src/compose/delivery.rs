//! Keep one session for the open thread. Only an explicit chat message may resume it.
use mallee::{
    asks::Reply,
    mux::{self, Pane},
    plan::{self, Plan},
    session::{CALLED_OFF, Msg, Session, Target, resume_recipient},
    sub::{self, Question, State},
    types::ConversationHead,
};
use std::sync::{Arc, Mutex, mpsc};

#[derive(Clone)]
pub(crate) struct Open {
    pub pane: Arc<Pane>,
    pub question: Question,
}

impl Open {
    // A read-only terminal fallback should not take focus again on every poll.
    pub fn same_display(&self, other: &Self) -> bool {
        self.pane.same_recipient(&other.pane)
            && self.question.request == other.question.request
            && mallee::asks::same(&self.question.asks, &other.question.asks)
    }

    pub fn name(&self) -> &str {
        if self.pane.name.is_empty() { &self.pane.agent } else { &self.pane.name }
    }

    pub fn machine(&self) -> &str {
        if self.pane.machine.is_empty() { mallee::places::this_host() } else { &self.pane.machine }
    }
}

pub(crate) struct Live {
    pub state: State,
    pub open: Option<Open>,
}

/// The first question belongs to the agent, then its direct children in start order.
pub(crate) fn observe(pane: &Pane) -> Live {
    let mut panes = mux::all_panes();
    let Ok(p) = pane.current(&panes) else {
        return Live { state: State::Failed, open: None };
    };
    let (state, ask) = sub::observe(p);
    if let Some(question) = ask {
        return Live { state, open: Some(Open { pane: Arc::new(p.clone()), question }) };
    }
    panes.retain(|p| p.parent == pane.id);
    panes.sort_by_key(|p| (p.since.unwrap_or(u64::MAX), p.window));
    let open = panes.into_iter().find_map(|p| {
        let question = sub::observe(&p).1?;
        Some(Open { pane: Arc::new(p), question })
    });
    Live { state, open }
}

pub(super) enum Action {
    Say(String),
    /// A word about the agent's plan.
    Plan(Box<Plan>, plan::Reply),
    Answer(Box<Open>, Reply, Vec<bool>),
    Stop,
    /// The turn of the agent that asks this, which can't be answered here.
    StopAsking(Box<Open>),
}

/// A message on its way, which can wait half a minute for its agent to come up. Until the first of it is typed it can
/// be called off, from the page's thread: the session that says it is with the delivery until then, and a sub's words
/// go through none, so neither can be asked (`Session::call_off`).
#[derive(Clone, Default)]
pub(crate) struct Call(Arc<Mutex<Way>>);

#[derive(Clone, Copy, Default, PartialEq)]
enum Way {
    #[default]
    Waits,
    Goes,
    Off,
}

impl Call {
    fn at(&self) -> std::sync::MutexGuard<'_, Way> {
        self.0.lock().unwrap()
    }

    /// True where it still waited: from now on nothing of it is typed, and its words are the caller's to put back.
    pub fn off(&self) -> bool {
        let mut way = self.at();
        let waits = *way == Way::Waits;
        if waits {
            *way = Way::Off;
        }
        waits
    }

    pub fn waits(&self) -> bool {
        *self.at() == Way::Waits
    }

    pub fn is_off(&self) -> bool {
        *self.at() == Way::Off
    }

    /// Waits for the agent in this pane. Ok: its words are typed now, and can't be called off any more.
    fn goes(&self, pane: &str) -> Result<(), String> {
        let up = mux::wait_started(pane, || self.is_off());
        let mut way = self.at();
        if *way == Way::Off {
            return Err(CALLED_OFF.into());
        }
        up?;
        *way = Way::Goes;
        Ok(())
    }
}

// A live question or stop must never take up an ended agent. Keep the exact foreground job.
fn session(head: &ConversationHead, pane: Option<&Arc<Pane>>) -> Box<Session> {
    let target = pane
        .map(|p| Target {
            pane: p.id.clone(),
            terminal: p.terminal.clone(),
            recipient: Some(p.clone()),
            conversation: head.id.clone(),
            agent: p.agent.clone(),
            ..Default::default()
        })
        .unwrap_or_default();
    let (tx, rx) = mpsc::channel();
    Box::new(Session::new(head.cwd.clone().into(), head.agent.clone(), Arc::new(Mutex::new(target)), tx, rx))
}

fn finish(s: &mut Session) -> Result<(), String> {
    let epoch = s.target().epoch;
    loop {
        match s.rx.recv().map_err(|_| "The agent disconnected.")? {
            Msg::Delivered(at) if at == epoch => return Ok(()),
            msg @ (Msg::SendFailed(..) | Msg::InterruptFailed(..) | Msg::Failed(_)) => {
                s.take(msg);
                return Err(s.note.clone());
            }
            _ => {}
        }
    }
}

/// Whether a message can start the thread's agent again: one of yours here, with its conversation kept, or a sub
/// whose connection to its machine was lost.
pub(crate) fn resumable(head: &ConversationHead, pane: Option<&Pane>) -> bool {
    if pane.is_some_and(sub::can_go_on) {
        return true;
    }
    let kept = !head.conv.file.as_os_str().is_empty() && !head.conv.id.is_empty() && !head.agent.is_empty();
    kept && pane.is_none_or(|p| p.parent.is_empty() && p.machine.is_empty() && p.stream.is_empty())
}

fn resume(s: &mut Session, head: &ConversationHead, pane: &mut Option<Arc<Pane>>, action: Action, call: &Call) -> Result<bool, String> {
    if let Action::Plan(plan, _) = &action
        && !plan.current()
    {
        return Err("The plan changed. Look at it again first. Nothing was sent.".into());
    }
    let mut offline = head.clone();
    offline.pane.clear();
    s.take_up(offline, false);
    let launched = s.starting.is_some();
    if launched {
        let msg = s.rx.recv().map_err(|_| "The agent did not start.")?;
        s.take(msg);
    }
    s.unfollow(); // ThreadView already follows this file.
    if s.home() {
        return Err(s.note.clone());
    }
    let id = s.pane();
    let result = (|| {
        let look = || {
            let found = mux::all_panes().into_iter().find(|p| p.id == id && resume_recipient(p, &head.conv, launched));
            found.ok_or("The conversation changed while resuming. Nothing was sent.")
        };
        let mut p = look()?;
        // opencode's window says its conversation itself, a moment after it is up.
        for _ in 0..30 {
            if !p.conversation().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            p = look()?;
        }
        // Keep following this exact pane even if the first delivery needs a retry.
        let p = pane.insert(Arc::new(p));
        s.target.lock().unwrap().recipient = Some(p.clone());
        call.goes(&id)?;
        if sub::observe(p).0 == State::Waiting {
            return Err("Answer the startup question first. Your message is still in the composer.".into());
        }
        match action {
            Action::Say(words) => {
                s.say(&words);
                finish(s).map(|()| true)
            }
            // As to a running one: taken up again, opencode can still be in its Plan agent.
            Action::Plan(plan, reply) => plan_reply(p, &plan, &reply, |words| {
                s.say(words);
                finish(s)
            }),
            _ => Err("The agent is offline. Nothing was sent.".into()),
        }
    })();
    mux::release(&id);
    result
}

fn say(p: &Pane, saved: &mut Option<Box<Session>>, create: impl FnOnce() -> Box<Session>, words: &str) -> Result<(), String> {
    if !p.parent.is_empty() || !p.stream.is_empty() {
        return sub::tell(p, words);
    }
    let s = saved.get_or_insert_with(create);
    s.say(words);
    finish(s)
}

/// What a new thread starts with: its agent on a model and effort ("" the agent's own), in a checkout,
/// or in koala's home on a project ("" for none).
pub(crate) struct Start {
    pub cwd: std::path::PathBuf,
    pub koala: Option<std::path::PathBuf>,
    pub agent: String,
    pub model: String,
    pub effort: String,
    pub words: String,
    pub call: Call,
}

/// Starts the agent, as the TUI's first message does, and says the words once it is ready: the new
/// pane, and how saying them went. Only ever called when the person sends a new thread's first message.
pub(crate) fn start(new: Start) -> (Option<String>, Result<(), String>) {
    let root = match &new.koala {
        Some(_) => match mallee::session::koala_home() {
            Ok(dir) => dir,
            Err(e) => return (None, Err(e)),
        },
        // tmux would start it in the home folder instead.
        None if !new.cwd.is_dir() => {
            return (None, Err(format!("{} is gone. Pick another checkout, then send this.", new.cwd.display())));
        }
        None => new.cwd,
    };
    // The agent reports its state through mallee's hooks, as one the TUI starts does.
    let _ = mallee::hooks::ensure();
    let (tx, rx) = mpsc::channel();
    let mut s = Session::new(root, new.agent, Arc::new(Mutex::new(Target::default())), tx, rx);
    (s.model, s.effort, s.koala_project) = (new.model, new.effort, new.koala.filter(|p| !p.as_os_str().is_empty()));
    s.start(None);
    let Ok(msg) = s.rx.recv() else { return (None, Err("The agent did not start.".into())) };
    s.take(msg);
    if s.home() {
        return (None, Err(s.note.clone()));
    }
    let id = s.pane();
    // Told something at once: the sidebar lists it before it has a transcript, and koala's row takes the newest.
    // Before the pane is read, for its recipient is compared with this too.
    mux::tag(&id, "since", &mallee::now().to_string());
    let Some(p) = mux::all_panes().into_iter().find(|p| p.id == id) else {
        return (None, Err("The agent closed as it started.".into()));
    };
    let result = (|| {
        new.call.goes(&id)?;
        if sub::observe(&p).0 == State::Waiting {
            return Err(format!("{} asks something first. Answer it, then send your message.", p.agent));
        }
        s.target.lock().unwrap().recipient = Some(Arc::new(p));
        s.say(&new.words);
        finish(&mut s)
    })();
    mux::release(&id);
    (Some(id), result)
}

/// A word about the plan, sent: whether as a message (true), or by answering the agent's own approval.
fn plan_reply(p: &Pane, plan: &plan::Plan, reply: &plan::Reply, say: impl FnOnce(&str) -> Result<(), String>) -> Result<bool, String> {
    let mut typed = false;
    plan::deliver(p, plan, reply, |words| {
        typed = true;
        say(words)
    })?;
    Ok(typed)
}

/// Whether what was sent is a message of its own, one the thread will show.
pub(super) fn deliver(
    head: &ConversationHead,
    pane: &mut Option<Arc<Pane>>,
    saved: &mut Option<Box<Session>>,
    action: Action,
    call: &Call,
) -> Result<bool, String> {
    let panes = mux::all_panes();
    let message = matches!(action, Action::Say(_) | Action::Plan(..));
    // tmux keeps the pane of an agent that ended: a message takes the conversation up again, as where there is none.
    let bound = pane.as_ref().filter(|p| !message || panes.iter().any(|now| now.id == p.id && now.alive != Some(false)) || mux::alive(&p.id));
    let Some(bound) = bound else {
        if !message {
            return Err("The agent is offline. Nothing was sent.".into());
        }
        let ended = pane.as_ref().and_then(|p| panes.iter().find(|now| now.id == p.id && now.since == p.since && sub::can_go_on(now)));
        if let (Some(p), Action::Say(words)) = (ended, &action) {
            let result = sub::again(p, words, || call.goes(&p.id));
            // It can be up though it did not take the words.
            if let Some(now) = mux::all_panes().into_iter().find(|now| now.id == p.id) {
                *pane = Some(Arc::new(now));
            }
            return result.map(|()| true);
        }
        if !resumable(head, None) {
            return Err("No conversation to resume. Nothing was sent. Start a new thread with these words.".into());
        }
        if !resumable(head, pane.as_deref()) {
            return Err(format!("{} has ended and can't be taken up again from here. Nothing was sent. Start a new thread with these words.", head.agent));
        }
        let mut s = session(head, None);
        let mut taken = None;
        let result = resume(&mut s, head, &mut taken, action, call);
        // One that does not say what it shows is known to show this thread only now, as it starts: not kept for the next.
        if taken.as_ref().is_some_and(|p| p.conversation() == head.conv.id) {
            (*pane, *saved) = (taken, Some(s));
        }
        return result;
    };
    // Before anything is looked at for it: what the agent shows while it comes up is not what it is told at.
    let panes = if message {
        call.goes(&bound.id)?;
        mux::all_panes()
    } else {
        panes
    };
    let p = bound.current(&panes)?;
    let create = || session(head, Some(bound));
    match action {
        Action::Answer(open, reply, ticks) => {
            let owner = open.pane.current(&panes)?;
            let q = sub::still_asks(owner, &open.question, ticks)?;
            if owner.id != p.id && owner.parent != p.id {
                return Err("The sub no longer belongs to this thread.".into());
            }
            if !owner.parent.is_empty() || q.request.is_some() {
                return sub::answer_to(owner, &q.asks, q.request.as_deref(), reply).map(|_| false);
            }
            saved.get_or_insert_with(create).reply(&q.asks, &reply, None).map(|()| false)
        }
        Action::Plan(plan, reply) => plan_reply(p, &plan, &reply, |words| say(p, saved, create, words)),
        Action::Say(words) => {
            if sub::observe(p).0 == State::Waiting {
                return Err("The agent is waiting for an answer. Your message was not sent.".into());
            }
            say(p, saved, create, &words).map(|()| true)
        }
        Action::StopAsking(open) => {
            let owner = open.pane.current(&panes)?;
            if owner.id != p.id && owner.parent != p.id {
                return Err("The sub no longer belongs to this thread.".into());
            }
            sub::stop_asking(owner, &open.question).map(|()| false)
        }
        Action::Stop => {
            let state = sub::observe(p).0;
            if state != State::Working {
                return Err(format!("{} is no longer working.", p.agent));
            }
            let s = saved.get_or_insert_with(create);
            s.observe_turn(state);
            if s.stopping.is_some() {
                return Ok(false);
            }
            s.interrupt();
            if !s.note.is_empty() {
                return Err(s.note.clone());
            }
            finish(s).map(|()| false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reused_pane_or_new_session_is_not_the_original_recipient() {
        let p = Pane {
            id: "%4".into(),
            pid: 10,
            alive: Some(true),
            agent: "codex".into(),
            conv: "first".into(),
            ..Default::default()
        };
        assert!(p.current(std::slice::from_ref(&p)).is_ok());
        for other in [
            Pane { worktree: "/other".into(), ..p.clone() },
            Pane { machine: "other".into(), ..p.clone() },
            Pane { pid: 11, ..p.clone() },
            Pane { agent_session: "new".into(), ..p.clone() },
            Pane { parent: "%2".into(), ..p.clone() },
            Pane { alive: Some(false), ..p.clone() },
        ] {
            assert!(p.current(&[other]).is_err());
        }
        assert!(p.current(&[]).is_err());
    }
}
