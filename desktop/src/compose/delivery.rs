//! Opening a document only observes. Each explicit action owns its target and message channel.
use mallee::{
    asks::Reply,
    mux::{self, Pane},
    session::{Msg, Session, Target, resume_recipient},
    sub::{self, Question, State},
    types::{ConversationHead, WindowState},
};
use std::sync::{Arc, Mutex, mpsc};

#[derive(Clone)]
pub(crate) struct Open {
    pub pane: Arc<Pane>,
    pub question: Question,
}

impl Open {
    pub fn same(&self, other: &Self) -> bool {
        self.pane.same_recipient(&other.pane) && self.question.same(&other.question)
    }

    pub fn name(&self) -> &str {
        if self.pane.name.is_empty() { &self.pane.agent } else { &self.pane.name }
    }

    pub fn machine(&self) -> &str {
        if self.pane.machine.is_empty() { "this Mac" } else { &self.pane.machine }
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

// A live question or stop must never take up an ended agent. Keep the exact foreground job.
fn session(head: &ConversationHead, pane: Option<&Pane>) -> Session {
    let target = pane
        .map(|p| Target {
            pane: p.id.clone(),
            terminal: p.terminal.clone(),
            recipient: Some(Arc::new(p.clone())),
            conversation: head.id.clone(),
            agent: p.agent.clone(),
            ..Default::default()
        })
        .unwrap_or_default();
    let (tx, rx) = mpsc::channel();
    Session::new(head.cwd.clone().into(), head.agent.clone(), Arc::new(Mutex::new(target)), tx, rx)
}

fn finish(s: Session) -> Result<(), String> {
    // Only outstanding deliveries still hold a sender. Wait for those, with no timer guessing success.
    drop(s.tx);
    for event in s.rx {
        match event {
            Msg::Answered(_, _, Err(e)) | Msg::SendFailed(_, e) | Msg::Failed(e) => return Err(e),
            Msg::InterruptFailed(_, _, why) => return Err(format!("Couldn’t stop {} · {why}", s.agent)),
            _ => {}
        }
    }
    Ok(())
}

fn resume(head: ConversationHead, pane: &mut Option<Arc<Pane>>, words: String) -> Result<(), String> {
    if head.conv.file.as_os_str().is_empty() || head.conv.id.is_empty() || head.agent.is_empty() {
        return Err("No conversation to resume.".into());
    }
    let mut s = session(&head, None);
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
        return Err(s.note);
    }
    let id = s.pane();
    let result = (|| {
        let p = mux::all_panes()
            .into_iter()
            .find(|p| p.id == id && resume_recipient(p, &head.conv, launched))
            .ok_or("The conversation changed while resuming. Nothing was sent.")?;
        // Keep following this exact pane even if the first delivery needs a retry.
        let p = pane.insert(Arc::new(p));
        if sub::observe(p).0 == State::Waiting {
            return Err("Answer the startup question first. Your message is still in the composer.".into());
        }
        s.target.lock().unwrap().recipient = Some(p.clone());
        s.say(&words);
        finish(s)
    })();
    mux::release(&id);
    result
}

pub(super) fn deliver(head: ConversationHead, pane: &mut Option<Arc<Pane>>, action: Action) -> Result<(), String> {
    let Some(pane) = pane.as_deref() else {
        return match action {
            Action::Say(words) => resume(head, pane, words),
            _ => Err("The agent is offline. Nothing was sent.".into()),
        };
    };
    let panes = mux::all_panes();
    let p = pane.current(&panes)?;
    let mut s = session(&head, Some(pane));
    match action {
        Action::Answer(open, reply, ticks) => {
            let owner = open.pane.current(&panes)?;
            let expected = &open.question;
            let Some(mut q) = sub::observe(owner).1.filter(|q| expected.same(q)) else {
                return Err("The question changed or closed. Nothing was sent.".into());
            };
            if owner.id != pane.id && owner.parent != pane.id {
                return Err("The sub no longer belongs to this thread.".into());
            }
            if !owner.parent.is_empty() || q.request.is_some() {
                // Stream requests compare the complete original question, including defaults.
                if q.request.is_none() {
                    q.asks.ticked = ticks;
                }
                sub::answer_to(owner, &q.asks, q.request.as_deref(), reply)?;
            } else {
                s.state.asks = Some(q.asks);
                s.answer(reply, Some(ticks));
            }
        }
        Action::Say(words) => {
            if sub::observe(p).0 == State::Waiting {
                return Err("The agent is waiting for an answer. Your message was not sent.".into());
            }
            if !p.parent.is_empty() {
                sub::tell(p, &words)?;
            } else {
                s.say(&words);
            }
        }
        Action::Stop => {
            if sub::observe(p).0 != State::Working {
                return Err(format!("{} is no longer working.", p.agent));
            }
            if !p.stream.is_empty() {
                sub::interrupt(p)?;
            } else {
                s.take(Msg::State(s.target().epoch, WindowState { working: true, ..Default::default() }));
                s.interrupt();
                if !s.note.is_empty() {
                    return Err(s.note);
                }
            }
        }
    }
    finish(s)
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
