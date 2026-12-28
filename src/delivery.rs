//! An agent started, or its conversation taken up again, and told the person's words: for a client that is not
//! mallee's own screen (the browser, a phone).
use crate::{
    mux::{self, Pane},
    session::{CALLED_OFF, Msg, Session, Target, resume_recipient},
    sub::{self, State},
    types::ConversationHead,
};
use std::sync::{Arc, Mutex, mpsc};

/// A message on its way, which can wait half a minute for its agent to come up. Until the first of it is typed it can
/// be called off, from the page's thread: the session that says it is with the delivery until then, and a sub's words
/// go through none, so neither can be asked (`Session::call_off`).
#[derive(Clone, Default)]
pub struct Call(Arc<Mutex<Way>>);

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
    pub fn goes(&self, pane: &str) -> Result<(), String> {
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
pub fn session(head: &ConversationHead, pane: Option<&Arc<Pane>>) -> Box<Session> {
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

pub fn finish(s: &mut Session) -> Result<(), String> {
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

pub(crate) const STARTUP: &str = "The agent wasn’t ready. Nothing was sent. Answer any startup question, then send again.";

/// `tell` says the person's words, once the agent that took the conversation up is ready for them.
pub fn resume<T>(s: &mut Session, head: &ConversationHead, pane: &mut Option<Arc<Pane>>, tell: impl FnOnce(&mut Session, &Pane) -> Result<T, String>) -> Result<T, String> {
    if head.conv.file.as_os_str().is_empty() || head.conv.id.is_empty() || head.agent.is_empty() {
        return Err("No thread to resume.".into());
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
            found.ok_or("The thread changed while resuming. Nothing was sent.")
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
        if sub::observe(p).0 == State::Waiting || (!crate::wired::is(&id) && !mux::tagged(&id, mux::BOXLESS).is_empty()) {
            return Err(STARTUP.into());
        }
        tell(s, p)
    })();
    mux::release(&id);
    result
}

/// What a new thread starts with: its agent on a model and effort ("" the agent's own), in a checkout,
/// or in koala's home on a project ("" for none).
pub struct Start {
    pub cwd: std::path::PathBuf,
    pub koala: Option<std::path::PathBuf>,
    pub agent: String,
    pub model: String,
    pub effort: String,
    pub words: String,
    /// when the person sent them (`acts::now`): a stop pressed while the agent comes up holds them
    pub pressed: u128,
    pub call: Call,
}

/// Starts the agent, as the TUI's first message does, and says the words once it is ready: the new
/// pane, and how saying them went; `typed` where any of them may have been. Only ever called when the person sends a new thread's first message.
pub fn start(new: Start, typed: &std::cell::Cell<bool>, before: impl FnOnce(&Pane) -> Result<(), String>) -> (Option<Pane>, Result<(), String>) {
    let root = match &new.koala {
        Some(_) => match crate::session::koala_home() {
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
    let _ = crate::hooks::ensure();
    let (tx, rx) = mpsc::channel();
    let mut s = Session::new(root, new.agent, Arc::new(Mutex::new(Target::default())), tx, rx);
    s.pressed = Some(new.pressed);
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
    mux::tag(&id, "since", &crate::now().to_string());
    let Some(p) = mux::all_panes().into_iter().find(|p| p.id == id) else {
        return (None, Err("The agent closed as it started.".into()));
    };
    let result = (|| {
        new.call.goes(&id)?;
        if !mux::tagged(&id, mux::BOXLESS).is_empty() {
            return Err(mux::NO_BOX.into());
        }
        if let (State::Waiting, question) = sub::observe(&p) {
            let prompt = question.map(|q| q.asks.text).filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Startup question".into());
            return Err(format!("{}: {prompt} · Nothing was sent. Open {} in Terminal in {} to review the question before retrying.", p.agent, p.agent, p.cwd));
        }
        before(&p)?;
        s.target.lock().unwrap().recipient = Some(Arc::new(p.clone()));
        typed.set(true);
        s.say(&new.words);
        finish(&mut s)
    })();
    // A protocol thread may never get a local transcript. Only a confirmed new start names it.
    if result.is_ok() && crate::wired::is(&id) {
        let title = crate::readers::title(&new.words);
        mux::tag(&id, "first_title", crate::compose::title(crate::plan::title(&title)));
    }
    mux::release(&id);
    (Some(p), result)
}
