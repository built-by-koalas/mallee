//! Keep one session for the open thread. Only an explicit chat message may resume it.
use mallee::{
    asks::Reply,
    delivery::{finish, resume, session},
    mux::{self, Pane},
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
    Answer(Box<Open>, Reply, Vec<bool>),
    Stop,
}

pub(super) fn deliver(
    head: &ConversationHead,
    pane: &mut Option<Arc<Pane>>,
    saved: &mut Option<Box<Session>>,
    action: Action,
) -> Result<(), String> {
    let Some(bound) = pane.as_ref() else {
        let Action::Say(words) = action else { return Err("The agent is offline. Nothing was sent.".into()) };
        let mut s = session(head, None);
        let result = resume(&mut s, head, pane, words);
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
                return sub::answer_to(owner, &q.asks, q.request.as_deref(), reply).map(|_| ());
            }
            saved.get_or_insert_with(create).reply(&q.asks, &reply, None)
        }
        Action::Say(words) => {
            if sub::observe(p).0 == State::Waiting {
                return Err("The agent is waiting for an answer. Your message was not sent.".into());
            }
            if !p.parent.is_empty() || !p.stream.is_empty() {
                return sub::tell(p, &words);
            }
            let s = saved.get_or_insert_with(create);
            s.say(&words);
            finish(s)
        }
        Action::Stop => {
            let state = sub::observe(p).0;
            if state != State::Working {
                return Err(format!("{} is no longer working.", p.agent));
            }
            let s = saved.get_or_insert_with(create);
            s.observe_turn(state);
            if s.stopping.is_some() {
                return Ok(());
            }
            s.interrupt();
            if !s.note.is_empty() {
                return Err(s.note.clone());
            }
            finish(s)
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
