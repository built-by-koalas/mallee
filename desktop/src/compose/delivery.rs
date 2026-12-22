//! Keep one session for the open thread. Only an explicit chat message may resume it.
use mallee::{
    asks::Reply,
    delivery::{finish, resume, session},
    mux::{self, Pane},
    plan::{self, Plan},
    session::Session,
    sub::{self, Question, State},
    types::ConversationHead,
};
use std::sync::Arc;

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
}

/// The conversation taken up again, and told `action`.
fn take_up(s: &mut Session, head: &ConversationHead, pane: &mut Option<Arc<Pane>>, action: Action) -> Result<bool, String> {
    if let Action::Plan(plan, _) = &action
        && !plan.current()
    {
        return Err("The plan changed. Look at it again first. Nothing was sent.".into());
    }
    resume(s, head, pane, |s, p| match action {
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
    })
}

fn say(p: &Pane, saved: &mut Option<Box<Session>>, create: impl FnOnce() -> Box<Session>, words: &str) -> Result<(), String> {
    if !p.parent.is_empty() || !p.stream.is_empty() {
        return sub::tell(p, words);
    }
    let s = saved.get_or_insert_with(create);
    s.say(words);
    finish(s)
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
) -> Result<bool, String> {
    let Some(bound) = pane.as_ref() else {
        if !matches!(action, Action::Say(_) | Action::Plan(..)) {
            return Err("The agent is offline. Nothing was sent.".into());
        }
        let mut s = session(head, None);
        let result = take_up(&mut s, head, pane, action);
        if pane.is_some() {
            *saved = Some(s);
        }
        return result;
    };
    let panes = mux::all_panes();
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
