//! A switch of model or effort that waits till its agent rests, or is being carried out: one for each agent, as a label on
//! its pane, where every mallee sees it. Whoever changes it has `lock` first and then the pane's input lock, never the other
//! way round, or two wait for each other. It is read under the input lock, right before anything is typed.
//! No mallee is special: each one that shows threads looks (`watch`), and who gets the lock carries it out. All others, a
//! terminal that has the thread in hand too, learn of it by what stands on the panes then.
use crate::session::{Msg, NotSwitched, Session, Target};
use crate::{mux, readers, sub};
use mallee_driver::agents;
use serde::{Deserialize, Serialize};

const LABEL: &str = "switch";
/// Refused for what passes by itself soon (`acts::passes`).
pub(crate) const GOING: &str = "The agent is being switched.";
pub(crate) const FIRST: &str = "The agent is switched first.";
const UNKNOWN: &str = "A switch waits there that this mallee can't read.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum At {
    Waits, Going, Failed,
    /// on the agent that goes on with it: who follows that takes the name from here
    Done,
}

/// Why it waits longer than the turn, or failed. A code, for a label is no place for words.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Asks, Draft, OwnScreen,
    /// refused by the list or the person's rules by now
    NotOffered,
    /// the new one didn't come up, or not in the old one's place
    NotStarted,
    /// its terminal didn't take the words
    NotTyped,
    /// the agent went on with another conversation, or is gone
    Elsewhere,
    /// not for this agent, as it was started
    Never,
    /// typed, and nobody knows whether it arrived
    Maybe,
}

impl Why {
    pub fn said(self) -> &'static str {
        match self {
            Self::Asks => "it asks something",
            Self::Draft => "words stand in its own box",
            Self::OwnScreen => "its own screen is open",
            Self::NotOffered => "that model can't be used now",
            Self::NotStarted => "it couldn't be started with it",
            Self::NotTyped => "its terminal didn't take it",
            Self::Elsewhere => "it is in another conversation now",
            Self::Never => "it can't be switched from here",
            Self::Maybe => "it may have been switched, look in its terminal",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switch {
    pub id: String,
    /// the process it was chosen for: another one in this pane is not switched
    pub pid: u32,
    pub conv: String,
    pub model: String,
    pub effort: String,
    /// what ran as it was chosen, as read from the agent, "" where that isn't known: only what differs is typed
    #[serde(default)]
    pub was: (String, String),
    pub at: At,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    /// failed, and a person closed the word of it: no longer shown, while what waited is held by it still
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub put_away: bool,
}

/// The one of the agent that runs in this pane now. No answer, or one that can't be read, is not "none".
pub fn read(pane: &str) -> Result<Option<Switch>, String> {
    let said = mux::try_tagged(pane, LABEL)?;
    if said.is_empty() { return Ok(None); }
    let s: Switch = serde_json::from_str(&said).map_err(|_| UNKNOWN.to_string())?;
    Ok(Some(s).filter(|s| mux::pid(pane).is_none_or(|pid| pid == s.pid)))
}

/// The record's lock, held by whoever changes it, from `Going` to the end: `Going` with nobody holding this died in the
/// middle. Who has it may type while all others are refused.
pub struct Held { pane: String, _lock: std::fs::File }

impl Held {
    fn take(pane: &str) -> Result<Option<Self>, String> {
        Ok(mux::pane_lock(pane, LABEL)?.map(|lock| Self { pane: pane.into(), _lock: lock }))
    }

    fn put(&self, s: Option<&Switch>) -> Result<(), String> {
        let _input = mux::queued_input(&self.pane)?;
        write(&self.pane, s)
    }

    /// Looked at and written down in one go, under the input lock: nothing is typed there between the two.
    /// At work, it waits, and a question, words in its box or its own screen don't end that: they are said beside it.
    /// What doesn't pass by itself is refused, and nothing is written; as it is `pressed`, those three as well.
    fn begin(self, s: Switch, pressed: bool) -> Result<Option<Job>, NotSwitched> {
        let agent = mux::tagged(&self.pane, "agent");
        let plain = |w: &str| !w.starts_with('-') && !w.contains(|c: char| c.is_whitespace() || c.is_control());
        if s.model.is_empty() || !plain(&s.model) || !plain(&s.effort) { return Err(NotSwitched::Unsupported("Not switched: that is no model's name.".into())); }
        let typed = agents::typed_switch(&agent, &s.model, &s.effort).is_some();
        if !typed && s.conv.is_empty() { return Err(NotSwitched::Unsupported(format!("Say something first: {agent} takes a model as it starts."))); }
        let _input = mux::queued_input(&self.pane).map_err(NotSwitched::Failed)?;
        let looked = if typed { sub::takes_switch(&self.pane, Some(&s.conv)) } else { sub::closable_now(&self.pane, Some(&s.conv)) };
        let next = match looked {
            Ok(()) => Switch { at: At::Going, why: None, ..s },
            Err(no) => match passes(&no).filter(|why| !pressed || why.is_none()) { Some(why) => Switch { at: At::Waits, why, ..s }, None => return Err(no) },
        };
        if read(&self.pane).map_err(NotSwitched::Failed)?.as_ref() != Some(&next) { write(&self.pane, Some(&next)).map_err(NotSwitched::Failed)?; }
        drop(_input);
        Ok((next.at == At::Going).then_some(Job { held: self, switch: next, agent, typed }))
    }

    /// Nobody carries it out any more. It is never done a second time: what is there says how far it came.
    fn settle(&self, s: Switch) -> Result<(), String> {
        let failed = |why| self.put(Some(&Switch { at: At::Failed, why: Some(why), ..s.clone() }));
        let old = &self.pane;
        if agents::typed_switch(&mux::tagged(old, "agent"), &s.model, &s.effort).is_some() { return failed(Why::Maybe); }
        // (by its own id alone: any other agent here is somebody's)
        let Some(new) = mux::by_label(MADE_FOR)?.into_iter().find(|(_, id)| *id == s.id).map(|(pane, _)| pane) else { return failed(Why::NotStarted) };
        if mux::tagged(old, "replaced_by") == new {
            mux::tag(&new, "conv", &s.conv);
            crate::acts::carry_hold(old, &new, 0);
            done(&new, s)?;
            mux::close(old);
            return Ok(());
        }
        sub::not_replaced(old, &new);
        mux::close(&new);
        failed(Why::NotStarted)
    }
}

/// On the pane of an agent started for a switch, that one's id.
pub(crate) const MADE_FOR: &str = "made_for";

/// Whether that is over by itself some time, and what to say of it meanwhile; else it isn't switched at all.
fn passes(no: &NotSwitched) -> Option<Option<Why>> {
    match no {
        NotSwitched::Busy(_) => Some(None),
        NotSwitched::Asks(_) => Some(Some(Why::Asks)),
        NotSwitched::Draft(_) => Some(Some(Why::Draft)),
        NotSwitched::OwnScreen(_) => Some(Some(Why::OwnScreen)),
        NotSwitched::Unsupported(_) | NotSwitched::Gone(_) | NotSwitched::Maybe(_) | NotSwitched::Failed(_) => None,
    }
}

/// The agent goes on with it: written where that one is now.
fn done(pane: &str, s: Switch) -> Result<(), String> {
    let pid = mux::pid(pane).ok_or("The agent ended.")?;
    let held = Held::take(pane)?.ok_or(GOING)?;
    held.put(Some(&Switch { pid, at: At::Done, why: None, ..s }))
}

/// A switch that is `Going` already, for a thread of its own: up to half a minute. Dropped instead, the next look settles it.
pub struct Job { held: Held, switch: Switch, agent: String, typed: bool }

type Find = fn(&str, &str, &str) -> Option<readers::Conversation>;

fn thread(agent: &str, folder: &str, id: &str) -> Option<readers::Conversation> {
    readers::find(Some(agent), &[folder.to_string()], id).or_else(|| if agent == "agy" { readers::agy::pending(id) } else { None })
}

impl Job {
    pub fn run(self) { self.run_with(thread) }

    fn run_with(self, find: Find) {
        let ended = if self.typed {
            let t = Target { pane: self.held.pane.clone(), agent: self.agent.clone(), conversation: self.switch.conv.clone(), ..Default::default() };
            let Switch { model, effort, was, .. } = &self.switch;
            let effort = if *effort == was.1 { "" } else { effort };
            crate::session::type_switch(&t, model, effort, *model == was.0, Some(&self.held)).map(|()| None)
        } else { self.start(find).map(Some) };
        let s = self.switch;
        let written = match ended {
            Ok(None) => self.held.put(Some(&Switch { at: At::Done, ..s })),
            Ok(Some(new)) => done(&new, s),
            Err(no) => self.held.put(Some(&match (passes(&no), &no) {
                (Some(why), _) => Switch { at: At::Waits, why, ..s },
                (None, NotSwitched::Maybe(_)) => Switch { at: At::Failed, why: Some(Why::Maybe), ..s },
                (None, NotSwitched::Gone(_)) => Switch { at: At::Failed, why: Some(Why::Elsewhere), ..s },
                (None, NotSwitched::Unsupported(_)) => Switch { at: At::Failed, why: Some(Why::Never), ..s },
                (None, _) => Switch { at: At::Failed, why: Some(if self.typed { Why::NotTyped } else { Why::NotStarted }), ..s },
            })),
        };
        if let Err(e) = written { crate::session::log(format!("switch: {e}")); }
    }

    /// The agent started again on its conversation, by a session of its own that nobody sees. The new pane.
    fn start(&self, find: Find) -> Result<String, NotSwitched> {
        let (old, s) = (&self.held.pane, &self.switch);
        let folder = Some(mux::tagged(old, "worktree")).filter(|w| !w.is_empty()).unwrap_or_else(|| mux::cwd(old));
        let conv = find(&self.agent, &folder, &s.conv).ok_or_else(|| NotSwitched::Gone("Not switched: its conversation isn't found.".into()))?;
        let root = if conv.cwd.is_empty() { folder } else { conv.cwd.clone() };
        let (tx, rx) = std::sync::mpsc::channel();
        let target = Target { pane: old.clone(), agent: self.agent.clone(), conversation: s.conv.clone(), ..Default::default() };
        let mut session = Session::new(root.into(), self.agent.clone(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
        (session.conv, session.made_for) = (Some(conv), s.id.clone());
        session.try_switch(&s.model, Some(s.effort.as_str()).filter(|e| !e.is_empty()))?;
        loop {
            // (an agent has half a minute to come up)
            let msg = session.rx.recv_timeout(std::time::Duration::from_secs(120)).map_err(|e| NotSwitched::Failed(e.to_string()))?;
            let started = matches!(msg, Msg::Started(_));
            session.take(msg);
            if started { break; }
        }
        let new = session.pane();
        if new != *old {
            // whoever has the thread in hand follows it there
            mux::release(&new);
            return Ok(new);
        }
        // refused at the last look, by what passes: it waits on
        sub::closable_now(old, Some(&s.conv))?;
        Err(NotSwitched::Failed(session.note))
    }
}

/// A person chose it for the agent in this pane. In place of one that waits. At rest it is `Going` when this returns, so that
/// nothing sent from now on reaches the old model: the job is the caller's to run. None: it waits, and is carried out by
/// whoever looks first. Refused: nothing was written, and one that failed before stands as it was.
/// Of `s` the process, `at` and `why` are found here.
pub fn choose(pane: &str, s: Switch) -> Result<Option<Job>, NotSwitched> {
    let going = || NotSwitched::Busy(GOING.into());
    let held = Held::take(pane).map_err(NotSwitched::Failed)?.ok_or_else(going)?;
    if read(pane).map_err(NotSwitched::Failed)?.is_some_and(|s| s.at == At::Going) { return Err(going()); }
    let pid = mux::pid(pane).ok_or_else(|| NotSwitched::Gone("Not switched: the agent is gone.".into()))?;
    held.begin(Switch { pid, at: At::Waits, why: None, put_away: false, ..s }, true)
}

/// × on it. One that waits is gone; of one that failed only the word is, what waited is held by it still.
pub fn take_back(pane: &str, id: &str) -> Result<(), String> {
    let held = Held::take(pane)?.ok_or(GOING)?;
    match read(pane)? {
        Some(s) if s.id != id => Err("Another switch was chosen since.".into()),
        Some(s) if s.at == At::Waits => held.put(None),
        Some(s) if s.at == At::Failed => held.put(Some(&Switch { put_away: true, ..s })),
        Some(s) if s.at == At::Going => Err(GOING.into()),
        _ => Err("It was switched already.".into()),
    }
}

/// Carries out what waits there, if that can be now and nobody else is at it.
fn carry(pane: &str, find: Find) -> Result<(), String> {
    let Some(held) = Held::take(pane)? else { return Ok(()) };
    let Some(s) = read(pane)? else { return Ok(()) };
    match s.at {
        At::Going => held.settle(s),
        At::Failed | At::Done => Ok(()),
        At::Waits => match held.begin(s.clone(), false) {
            Ok(Some(job)) => { job.run_with(find); Ok(()) }
            // (tmux didn't answer: the next look)
            Ok(None) | Err(NotSwitched::Failed(_)) => Ok(()),
            Err(no) => {
                let why = if matches!(no, NotSwitched::Gone(_)) { Why::Elsewhere } else { Why::Never };
                Held::take(pane)?.ok_or(GOING)?.put(Some(&Switch { at: At::Failed, why: Some(why), ..s }))
            }
        },
    }
}

/// Looks each second for what waits, on a thread of its own as long as this mallee runs. Not for a phone's child: that one
/// reads the record and never carries it out.
// ponytail: one list of all panes a second for each mallee that is open
pub fn watch() {
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        for (pane, said) in mux::by_label(LABEL).unwrap_or_default() {
            if !serde_json::from_str::<Switch>(&said).is_ok_and(|s| matches!(s.at, At::Waits | At::Going)) { continue; }
            // (one that starts takes its time, and the others don't wait for it)
            std::thread::spawn(move || if let Err(e) = carry(&pane, thread) { crate::session::log(format!("switch: {e}")); });
        }
    });
}

#[cfg(test)]
pub(crate) fn carry_with(pane: &str, find: Find) -> Result<(), String> { carry(pane, find) }

/// With both locks held. Read back: tmux says nothing where it didn't take a label, and nothing is done on one that isn't there.
pub(crate) fn write(pane: &str, s: Option<&Switch>) -> Result<(), String> {
    let text = s.map(|s| serde_json::to_string(s).map_err(|e| e.to_string())).transpose()?.unwrap_or_default();
    if text.is_empty() { mux::untag(pane, LABEL); } else { mux::tag(pane, LABEL, &text); }
    if mux::try_tagged(pane, LABEL)? == text { Ok(()) } else { Err("The switch couldn't be written down.".into()) }
}

/// Before anything is typed there, by whomever: not into one that is about to be closed, or told its model. But for who does that.
pub(crate) fn may_type(pane: &str, by: Option<&Held>) -> Result<(), String> {
    if by.is_some_and(|held| held.pane == pane) { return Ok(()); }
    match read(pane)? {
        Some(Switch { at: At::Going, .. }) => Err(GOING.into()),
        _ => Ok(()),
    }
}

/// Before what goes by itself: a switch that waits goes first. (after one that failed: `acts::why_held`)
pub(crate) fn may_go(pane: &str) -> Result<(), String> {
    match read(pane)? {
        Some(Switch { at: At::Waits, .. }) => Err(FIRST.into()),
        Some(Switch { at: At::Going, .. }) => Err(GOING.into()),
        _ => Ok(()),
    }
}

/// The switch that failed, if a person sent nothing since.
pub(crate) fn failed(pane: &str) -> Option<Switch> { read(pane).ok().flatten().filter(|s| s.at == At::Failed) }

/// A person's message went after it failed. (one chosen since stays)
pub(crate) fn seen(pane: &str) {
    if failed(pane).is_some() && let Ok(Some(_held)) = Held::take(pane) && failed(pane).is_some() { let _ = write(pane, None); }
}
