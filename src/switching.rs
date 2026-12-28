//! A switch of model or effort that waits till its agent rests, or is being carried out: one for each agent, as a label on
//! its pane, where every mallee sees it. Whoever changes it has `lock` first and then the pane's input lock, never the other
//! way round, or two wait for each other. It is read under the input lock, right before anything is typed.
//! No mallee is special: each one that shows threads looks (`watch`), and who gets the lock carries it out. All others, a
//! terminal that has the thread in hand too, learn of it by what stands on the panes then.
use crate::session::{Msg, NotSwitched, Session, Target};
use crate::{mux, readers, sub};
use mallee_driver::agents;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

const LABEL: &str = "switch";
/// Refused for what passes by itself soon (`acts::passes`).
pub(crate) const GOING: &str = "The agent is being switched.";
pub(crate) const FIRST: &str = "The agent is switched first.";
const ANOTHER: &str = "Another switch was chosen since.";
const DONE: &str = "It was switched already.";
pub(crate) const SETTLED: &str = "These are not the same two agents any more. Nothing was closed.";
/// Refused until a person chose.
// (true as well after a hand-over whose new agent was told nothing yet: that one doesn't have the conversation)
pub const CUT: &str = "A switch was cut off and left two agents. Choose which one to keep.";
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
            Self::Elsewhere => "it is in another thread now",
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
    /// chosen in the browser. Then model and effort are both typed, whatever `was` says: a window there hears of a switch typed
    /// elsewhere a moment late, and what was left out by that would be said to run
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub browser: bool,
    /// Send only a short handoff when the replacement starts, including after a busy turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
    /// The agent starting a new conversation. Empty for a switch that keeps the thread.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
}

impl Switch {
    /// Whether it is typed into the agent that runs, else that one makes room for another.
    fn types(&self, agent: &str) -> bool { self.agent.is_empty() && agents::typed_switch(agent, &self.model, &self.effort).is_some() }

    /// Only the effort was chosen, as far as can be told: an agent that is started again for it is named its model as well.
    fn effort_only(&self) -> bool { self.model == self.was.0 && !self.effort.is_empty() }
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

enum Request { Message, Model, Retry }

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
    fn begin(self, s: Switch, request: Request) -> Result<Option<Job>, NotSwitched> {
        let agent = mux::tagged(&self.pane, "agent");
        if s.model.is_empty() && s.agent.is_empty() || !plain(&s.model) || !plain(&s.effort) { return Err(NotSwitched::Unsupported("Not switched: that is no model's name.".into())); }
        let typed = s.types(&agent);
        if !typed && s.agent.is_empty() && s.conv.is_empty() { return Err(NotSwitched::Unsupported(format!("Say something first: {agent} takes a model as it starts."))); }
        // (`Failed` is no end of one that waits: the next mallee carries it out)
        let run = Run::begins().ok_or_else(|| NotSwitched::Failed("Not switched: mallee is being stopped.".into()))?;
        let _input = mux::queued_input(&self.pane).map_err(NotSwitched::Failed)?;
        let next = match look(&self.pane, &agent, &s) {
            Ok(()) => Switch { at: At::Going, why: None, ..s },
            Err(no) => match passes(&no).filter(|why| match request { Request::Message => false, Request::Model => why.is_none() && (s.agent.is_empty() || !s.model.is_empty()), Request::Retry => true }) { Some(why) => Switch { at: At::Waits, why, ..s }, None => return Err(no) },
        };
        if read(&self.pane).map_err(NotSwitched::Failed)?.as_ref() != Some(&next) { write(&self.pane, Some(&next)).map_err(NotSwitched::Failed)?; }
        drop(_input);
        Ok((next.at == At::Going).then_some(Job { held: self, switch: next, agent, typed, _run: run }))
    }

    /// Nobody carries it out any more. It is never done a second time, and no living agent is closed here: either of two can
    /// have had a turn since that the other doesn't know. Both are held (`stands`) until a person chooses (`keep`).
    fn settle(&self, s: Switch) -> Result<(), String> {
        let failed = |why| self.put(Some(&Switch { at: At::Failed, why: Some(why), ..s.clone() }));
        let old = &self.pane;
        if s.types(&mux::tagged(old, "agent")) { return failed(Why::Maybe); }
        let Some(new) = started_for(&s.id)? else {
            // (a Stop, or what ran under the new one, is the old one's again)
            sub::not_replaced(old, &mux::tagged(old, "replaced_by"))?;
            return failed(Why::NotStarted);
        };
        // both of a helper's are in the list, for a Stop to find them. The old one's `replaced_by` stays: a Stop there holds
        // the new one too
        if mux::starting(&new) { return Ok(()); }
        sub::both_listed(old, &new);
        // (its program ended, and only the pane is there: the new one has its place, and there is nothing to choose.
        // ponytail: where the old pane is gone too, a new helper that never had the place stays unlisted: the record went with it)
        // (handed over, that one was told nothing yet: what waits is held, or it would be all it hears)
        if !mux::alive(old) && comes_up(&new) { takes_place(old, &new, &s, !s.agent.is_empty())?; }
        Ok(())
    }
}

/// Whether its box is there to be read, for one whose mallee ended while it came up: nobody else says so of it.
fn comes_up(new: &str) -> bool {
    let agent = mux::tagged(new, "agent");
    mux::tagged(new, "starting").is_empty() || crate::tmux::editor(&agent, &mux::capture(new).lines().collect::<Vec<_>>()).is_some()
}

/// The new one has the old one's place, with all that its own mallee had still to do. (that again which is done already)
fn takes_place(old: &str, new: &str, s: &Switch, held: bool) -> Result<(), String> {
    sub::both_listed(old, new);
    if held { crate::acts::hold(new); }
    for k in ["koala_project", "mode"] {
        let of = mux::tagged(old, k);
        if !of.is_empty() { mux::tag(new, k, &of); }
    }
    // (handed over, it has a conversation of its own, and says what it runs on before anyone goes along)
    if !s.agent.is_empty() { names(new, &s.model, &s.effort, Some(s.browser)); }
    sub::replace(&mux::cwd(old), old, new, &s.model, Some(s.conv.as_str()).filter(|_| s.agent.is_empty()), 0)?;
    if s.agent.is_empty() { chosen(new, &mux::tagged(new, "agent"), &s.conv, &s.model, &s.effort, s.effort_only()); }
    // (or every message to it would be refused as to one that is starting)
    mux::untag(new, "starting");
    mux::untag(new, MADE_FOR);
    Ok(())
}

/// What an agent runs on, on its pane; and, where it takes another's place, whether the browser did that.
pub(crate) fn names(new: &str, model: &str, effort: &str, browser: Option<bool>) {
    for (k, v) in [("model", model), ("effort", effort)] { if !v.is_empty() { mux::tag(new, k, v); } }
    if !model.is_empty() { mux::tag(new, "model_at", &crate::session::now().to_string()); }
    if let Some(browser) = browser { mux::tag(new, "handed", if browser { "browser" } else { "1" }); }
}

/// What the person chose for a thread through mallee, kept with the thread (`kept::values`), so also once its pane is gone: an ended
/// agent is started again on it. What the pane says it runs on isn't enough: an agent that starts a helper names that too. The model
/// was typed `at`, the effort `effort_at`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Chosen { agent: String, conv: String, model: String, effort: String, at: i64, effort_at: i64 }

const CHOSEN: &str = "chosen";

/// `alone`: only the effort was typed, for an agent thought to be on this model.
pub(crate) fn chosen(pane: &str, agent: &str, conv: &str, model: &str, effort: &str, alone: bool) {
    let new = chosen_now(agent, conv, model, effort);
    // (kept where the agent runs, and one on another machine has its conversation there)
    if !mux::tagged(pane, "ssh").is_empty() { return; }
    // (what it was begun on waits for its conversation still: this is chosen later)
    if (conv.is_empty() || alone) && let Some((_, note)) = noted(pane) { note_on(pane, &later(note, &new, alone)); }
    if conv.is_empty() { return; }
    let new = if alone { effort_alone(new, last_chosen(agent, conv)) } else { Some(new) };
    keep_chosen(conv, new.filter(|c| !c.model.is_empty()).and_then(|c| serde_json::to_string(&c).ok()));
    // (0.4.8's, which would speak again once this one is gone)
    mux::untag(pane, CHOSEN);
}

fn chosen_now(agent: &str, conv: &str, model: &str, effort: &str) -> Chosen {
    let at = crate::session::now();
    // (agy's is in its model's name, and opencode takes none: named beside it, it would be refused at the next start)
    let effort = if matches!(agent, "agy" | "opencode") { "" } else { effort };
    Chosen { agent: agent.into(), conv: conv.into(), model: model.into(), effort: effort.into(), at, effort_at: at }
}

/// What a new thread was begun on, on its agent's pane till its conversation is known: then `begun` keeps it with that. `pid`: the
/// agent it was chosen for, `up` as it came up. Its `conv` is "".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Note { pid: u32, up: i64, chosen: Chosen }

const BEGUN_ON: &str = "begun_on";

/// A new thread's agent is up, on the model and effort the person chose for it.
pub(crate) fn begins(pane: &str, agent: &str, model: &str, effort: &str) {
    let Some(pid) = mux::pid(pane) else { return };
    let chosen = chosen_now(agent, "", model, effort);
    note_on(pane, &Note { pid, up: chosen.at, chosen });
}

fn note_on(pane: &str, note: &Note) { if let Ok(said) = serde_json::to_string(note) { mux::tag(pane, BEGUN_ON, &said); } }

/// The note on this pane, as it is written and as it is read.
fn noted(pane: &str) -> Option<(String, Note)> {
    let said = mux::tagged(pane, BEGUN_ON);
    serde_json::from_str(&said).ok().map(|note| (said, note))
}

/// The note after another choice. `alone`: of the effort only, for the model it is thought to be on.
fn later(had: Note, new: &Chosen, alone: bool) -> Note {
    let new = Chosen { conv: String::new(), ..new.clone() };
    let chosen = if !alone { new } else if sub::same_model(&new.agent, &had.chosen.model, &new.model) {
        Chosen { effort: new.effort, effort_at: new.effort_at, ..had.chosen }
    } else { had.chosen };
    Note { chosen, ..had }
}

/// Each new thread whose conversation is known and written by now keeps what it was begun on, and its pane's note goes. Reads that
/// transcript, once for each note, and again only while it has no turns: off the screen's thread.
pub(crate) fn begun(panes: &[mux::Pane], conversations: &[readers::Conversation]) {
    // the conversations that had no turns yet as they were read, and when they were written to last: read again once that changed
    type Bare = std::collections::HashMap<(String, u32), (String, i64)>;
    static BARE: std::sync::Mutex<Option<Bare>> = std::sync::Mutex::new(None);
    let Ok(notes) = mux::by_label(BEGUN_ON) else { return };
    for (pane, said) in notes {
        let Some(p) = panes.iter().find(|p| p.id == pane) else { continue };
        let note = serde_json::from_str::<Note>(&said).ok().filter(|n| n.pid == p.pid && n.chosen.agent == p.agent);
        // (another agent in that pane, or nothing that can be read)
        let Some(note) = note else { mux::untag(&pane, BEGUN_ON); continue };
        let Some(c) = conversations.iter().find(|c| c.agent == p.agent && c.id == p.conversation()) else { continue };
        let (key, seen) = ((pane.clone(), p.pid), (c.id.clone(), c.active));
        if BARE.lock().unwrap().get_or_insert_default().get(&key) == Some(&seen) { continue; }
        let turns = readers::read(c);
        // (listed before its first message is in, or it can't be read: neither says whose the note is, so it waits)
        if turns.is_empty() { BARE.lock().unwrap().get_or_insert_default().insert(key, seen); continue; }
        if began_since(note.up, &turns) {
            let chosen = Chosen { conv: c.id.clone(), ..note.chosen };
            let kept = crate::kept::settle_value(CHOSEN, &c.id, |had| {
                // (looked at again: another mallee can have been here, or something else was chosen, since the note was read)
                if mux::tagged(&pane, BEGUN_ON) != said { return None; }
                let newer = had.and_then(|had| serde_json::from_str::<Chosen>(had).ok()).is_some_and(|had| had.at.max(had.effort_at) >= chosen.at.max(chosen.effort_at));
                if newer { None } else { serde_json::to_string(&chosen).ok() }
            });
            if let Err(e) = kept { crate::session::log(format!("the model it was begun on isn't kept: {e}")); continue; }
        }
        // ponytail: a choice that comes between these two calls is lost with the note; under the list's lock if that shows
        if mux::tagged(&pane, BEGUN_ON) == said { mux::untag(&pane, BEGUN_ON); }
    }
}

/// Whether this conversation began after the agent was `up`: no reply in it is older, or says no time. (/resume typed into the agent's own
/// window opens an older one in the same pane.)
fn began_since(up: i64, turns: &[readers::Turn]) -> bool {
    let reply = |t: &&readers::Turn| matches!(t.kind.as_str(), "said" | "tool" | "thought");
    turns.iter().filter(reply).all(|t| crate::types::seconds(&t.at).is_some_and(|at| at >= up))
}

fn keep_chosen(conv: &str, said: Option<String>) {
    if let Err(e) = crate::kept::set_value(CHOSEN, conv, said.as_deref()) { crate::session::log(format!("the chosen model isn't kept: {e}")); }
}

/// The model stays the one chosen before, from when it was. Where none was, or another one, nothing is known to be chosen.
fn effort_alone(new: Chosen, had: Option<Chosen>) -> Option<Chosen> {
    let had = had.filter(|had| had.agent == new.agent && had.conv == new.conv && sub::same_model(&new.agent, &had.model, &new.model))?;
    Some(Chosen { model: had.model, at: had.at, ..new })
}

/// Started with it, the agent didn't come up: the next try names nothing.
pub(crate) fn unchosen(conv: &str) { keep_chosen(conv, None); }

/// An ended agent's conversation, and the model and effort to start it on again; or why what was chosen isn't sent. None: nothing was
/// chosen for it, or it isn't sure that this still holds.
pub(crate) fn again_on(conv: &readers::Conversation) -> Option<(String, Result<(String, String), String>)> {
    let c = last_chosen(conv.agent, &conv.id)?;
    let (model, effort) = holds(&c, &readers::read_end(conv, 256 * 1024))?;
    // (as one newly chosen, by the lists mallee has: no agent is run for them)
    let agents = agents::known();
    let started = crate::models::may_start_session(&agents, conv.agent, &model, &effort, None, None);
    Some((conv.id.clone(), offered(&agents, conv.agent, &model, &effort, started)))
}

/// What the person chose for this very conversation last. One forked from it, or handed over, has an id of its own, and nothing here.
fn last_chosen(agent: &str, conv: &str) -> Option<Chosen> {
    of(&crate::kept::values(CHOSEN), agent, conv).or_else(|| {
        // 0.4.8 noted it on the pane: taken over once
        let pane = noted_on(&mux::all_panes(), agent, conv)?;
        let said = mux::tagged(&pane, CHOSEN);
        let c = of(&[(conv.into(), said.clone())], agent, conv)?;
        if crate::kept::set_value(CHOSEN, conv, Some(&said)).is_ok() { mux::untag(&pane, CHOSEN); }
        Some(c)
    })
}

/// The pane that had this conversation last.
fn noted_on(panes: &[mux::Pane], agent: &str, conv: &str) -> Option<String> {
    let of_it = panes.iter().filter(|p| p.agent == agent && p.ssh.is_empty() && p.conversation() == conv);
    of_it.max_by_key(|p| p.id.trim_start_matches('%').parse::<u64>().ok()).map(|p| p.id.clone())
}

fn of(kept: &[(String, String)], agent: &str, conv: &str) -> Option<Chosen> {
    let (_, said) = kept.iter().find(|(id, _)| id == conv)?;
    serde_json::from_str(said).ok().filter(|c: &Chosen| c.agent == agent && c.conv == conv)
}

/// What of it holds, by what the conversation says since: another model's reply takes all of it back, and so does another name typed
/// into claude itself, which writes that down. A line that says just what was chosen doesn't, whoever typed it and whenever it came.
/// An effort stands in no reply: it holds only until the next one, then the model alone does.
fn holds(c: &Chosen, turns: &[readers::Turn]) -> Option<(String, String)> {
    let at = |t: &readers::Turn| crate::types::seconds(&t.at);
    let last = turns.iter().rev().find_map(|t| t.usage.as_ref().filter(|u| !u.model.is_empty() && !u.model.starts_with('<')).map(|u| (t, &u.model)));
    let same = |t: &readers::Turn| t.text == format!("/model {}", c.model) || t.text == format!("/effort {}", c.effort);
    let typed = turns.iter().any(|t| t.kind == "command" && ["/model", "/effort", "/config"].iter().any(|c| t.text.starts_with(c)) && at(t).is_none_or(|at| at > c.at) && !same(t));
    // an older grok thread names no model, or not when: nothing says the choice was taken back, and it isn't dropped unsaid
    let Some((replied, model)) = last.and_then(|(t, model)| Some((at(t)?, model))) else {
        return (c.agent == "grok" && !typed).then(|| (c.model.clone(), c.effort.clone()));
    };
    if typed || replied > c.at && !sub::same_model(&c.agent, &c.model, model) { return None; }
    Some((c.model.clone(), if replied <= c.effort_at { c.effort.clone() } else { String::new() }))
}

fn offered(agents: &[agents::AgentInfo], agent: &str, model: &str, effort: &str, started: Result<crate::models::Started, crate::models::No>) -> Result<(String, String), String> {
    let on = if effort.is_empty() { model.to_string() } else { format!("{model} · {effort}") };
    let not = |why: String| format!("{agent} started again without {on}: {why}");
    let started = started.map_err(|no| not(no.to_string()))?;
    let info = agents.iter().find(|a| a.name == agent);
    let listed = info.and_then(|a| a.models.iter().find(|m| m.id == started.model));
    if !started.checked { return Err(not("it isn't in the list of models now.".into())); }
    let efforts = listed.and_then(|m| m.efforts.as_ref()).or(info.map(|a| &a.efforts));
    if !effort.is_empty() && !efforts.is_some_and(|all| all.iter().any(|e| e == effort)) { return Err(not("that effort isn't offered now.".into())); }
    Ok((started.model, effort.to_string()))
}

/// The living agent that was started for this switch.
fn started_for(id: &str) -> Result<Option<String>, String> {
    Ok(mux::by_label(MADE_FOR)?.into_iter().find(|(pane, of)| of == id && mux::alive(pane)).map(|(pane, _)| pane))
}

/// The living agent that this one was started to replace, with its switch.
pub(crate) fn made_for(pane: &str) -> Result<Option<(String, Switch)>, String> {
    let id = mux::try_tagged(pane, MADE_FOR)?;
    if id.is_empty() { return Ok(None); }
    for (old, _) in mux::by_label(LABEL)? {
        if old != pane && mux::alive(&old) && let Some(s) = read(&old)?.filter(|s| s.at == At::Going && s.id == id) { return Ok(Some((old, s))); }
    }
    Ok(None)
}

/// How a switch stands that has begun, asked of either of its two agents. Worked out each time and written nowhere, so it is
/// over as soon as one of them is gone.
enum Stands { No, Going, Cut { old: String, new: String, switch: Switch } }

fn stands(pane: &str) -> Result<Stands, String> {
    let (old, new, switch) = match read(pane)? {
        Some(s) if s.at == At::Going => match started_for(&s.id)? { Some(new) => (pane.to_string(), new, s), None => return Ok(Stands::Going) },
        _ => match made_for(pane)? { Some((old, s)) => (old, pane.to_string(), s), None => return Ok(Stands::No) },
    };
    // (whoever is at it has the lock. One that was coming up as its mallee ended gets its half minute)
    if mux::starting(&new) || mux::pane_lock(&old, LABEL)?.is_none() { return Ok(Stands::Going); }
    Ok(Stands::Cut { old, new, switch })
}

/// Whether a switch that has begun leads to this agent still: it has its place by that, and is nobody's to find.
pub(crate) fn tied(pane: &str) -> bool { !matches!(stands(pane), Ok(Stands::No)) }

/// One of the two agents a switch that was cut off left on one conversation.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Side {
    pub pane: String,
    pub pid: u32,
    pub agent: String,
    /// "" where it isn't known
    pub model: String,
    pub effort: String,
    pub works: bool,
    /// the conversation was to be handed over to it, and it was told nothing of it yet
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub untold: bool,
    /// when it last did something, in milliseconds: what was typed into its own window counts too. None: not known
    pub acted: Option<u64>,
}

/// What a person has to choose: the switch's id, the agent that was there and the one that was to follow it. None: nothing.
pub fn choice(pane: &str) -> Result<Option<(String, [Side; 2])>, String> {
    let Stands::Cut { old, new, switch: s } = stands(pane)? else { return Ok(None) };
    let panes = mux::all_panes();
    let over = !s.agent.is_empty();
    let side = |pane: String, model: String, effort: String, untold: bool| Side {
        untold,
        pid: mux::pid(&pane).unwrap_or_default(), agent: mux::tagged(&pane, "agent"), works: panes.iter().find(|p| p.id == pane).is_some_and(crate::acts::works), acted: crate::acts::acted_at(&pane), pane, model, effort,
    };
    Ok(Some((s.id, [side(old, s.was.0, s.was.1, false), side(new.clone(), s.model, s.effort, over && mux::tagged(&new, TOLD).is_empty())])))
}

/// A person chose the agent in this pane: the other one is closed, after a last look, and this one has the name, the place, the
/// helpers and the tasks. Nothing is sent by that: what waited waits until a person sends something. Refused, both stay.
/// `seen`: pane and process of the two that were shown (`choice`).
pub fn keep(pane: &str, id: &str, seen: [(&str, u32); 2]) -> Result<(), String> {
    let began = std::time::Instant::now();
    let (old, new, held) = loop {
        match stands(pane)? {
            Stands::Cut { old, new, .. } => if let Some(held) = Held::take(&old)? { break (old, new, held); },
            Stands::Going => {}
            Stands::No => return Err(SETTLED.into()),
        }
        // (another mallee has the lock for a look, each second)
        if began.elapsed() >= std::time::Duration::from_secs(1) { return Err(GOING.into()); }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let s = read(&old)?.filter(|s| s.at == At::Going && s.id == id && [&old, &new].iter().zip(seen).all(|(now, (then, pid))| *now == then && mux::pid(now) == Some(pid))).ok_or(SETTLED)?;
    if pane == new {
        if !comes_up(&new) { return Err("The new agent isn't up yet. Look in its terminal, or keep the other one.".into()); }
        return takes_place(&old, &new, &s, true);
    }
    {
        // (hidden, it would count as gone, and be closed without that look)
        sub::both_listed(&old, &new);
        if !mux::try_all_panes()?.iter().any(|p| p.id == new) { return Err("The other agent can't be looked at now. Nothing was closed.".into()); }
        let _input = mux::input(&new)?;
        match sub::closable_now(&new, None) {
            // (it never came up, and has no box yet: no words. Else a page of its own may stand over them)
            Err(NotSwitched::Draft(_)) if !comes_up(&new) => {}
            said => said.map_err(|no| no.to_string())?,
        }
        sub::not_replaced(&old, &new)?;
        // (whoever has the other one in hand goes along to this one, as after any switch: `follows`)
        // (on the same conversation, also where this one once had another's handed to it)
        mux::untag(&old, "handed");
        // (one that only pages had open may have no label of it, and nobody would follow. Only where it says so itself now: a /new
        // in its own window meanwhile makes it another)
        if mux::pid(&old).is_some_and(|pid| !s.conv.is_empty() && crate::koala::identity(&old, &mux::tagged(&old, "agent"), pid) == s.conv) { mux::tag(&old, "conv", &s.conv); }
        if let Some(pid) = mux::pid(&new) { mux::tag(&old, "replaced", &format!("{new} {pid} {}", s.conv)); }
        mux::close(&new);
    }
    // (it is closed, whatever tmux says to this: `settle` writes the same at the next look)
    if let Err(e) = held.put(Some(&Switch { at: At::Failed, why: Some(Why::NotStarted), ..s })) { crate::session::log(format!("switch: {e}")); }
    Ok(())
}

/// Whether the agent can be switched now. No lock is needed to ask.
fn look(pane: &str, agent: &str, s: &Switch) -> Result<(), NotSwitched> {
    if s.fresh && !mux::try_tagged(pane, "pending").map_err(NotSwitched::Failed)?.is_empty() {
        return Err(NotSwitched::Unsupported("Not switched: the helper has an undelivered task.".into()));
    }
    // A handoff starts another agent. It leaves the source stream's model alone.
    if (s.agent.is_empty() || !crate::wired::is(pane)) && !mux::tagged(pane, "stream").is_empty() {
        return Err(NotSwitched::Unsupported(format!("Not switched: this {agent} takes its model only as it starts.")));
    }
    // the list and the person's rules as they are now, at work too: they can have changed since it was chosen
    let (to, own) = if s.agent.is_empty() { (agent, Some(s.was.0.as_str())) } else { (s.agent.as_str(), None) };
    // (what a terminal hands over was looked at there the moment before, with the models it knows)
    if !s.model.is_empty() && (s.browser || s.agent.is_empty()) { crate::models::may_switch(to, &s.model, &s.effort, own).map_err(NotSwitched::NotOffered)?; }
    let typed = s.types(agent);
    if agent == "codex" && !s.agent.is_empty() && crate::session::background_jobs(&mux::capture(pane)) > 0 {
        return Err(NotSwitched::Unsupported("Switch individually to confirm ending background programs.".into()));
    }
    if !typed && !mux::tagged(pane, "machine").is_empty() {
        return Err(NotSwitched::Unsupported(format!("Not switched: this {agent} runs on another machine, and can't be started again from here.")));
    }
    let there = if typed { sub::takes_switch(pane, Some(&s.conv)) } else { sub::closable_now(pane, Some(&s.conv)) };
    if !matches!(there, Ok(()) | Err(NotSwitched::Draft(_))) { return there; }
    // right behind a message, this process's own too: nobody has seen that turn begin yet, let alone end, and the words in its
    // box can be that message
    // ponytail: as long as a message is news (3 s). An agent that shows no work by then counts as at rest
    if crate::acts::just_sent(pane) { return Err(NotSwitched::Busy(format!("Not switched: {}", crate::acts::JUST))); }
    there
}

/// On the pane of an agent started for a switch, that one's id.
// ponytail: written right after the pane is opened. Ended in those milliseconds, mallee leaves an agent nobody ties to the switch
pub(crate) const MADE_FOR: &str = "made_for";

/// On the pane of an agent a conversation is handed over to: its message may be there, or on its way.
const TOLD: &str = "told";

/// How long the new agent has to show that it has its message, before a person is asked: as long as one has to come up.
const TAKEN: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 30 });

/// The new agents this process is telling their first message, in the middle of a switch: nobody else may type there.
static TELLS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

struct Tells(String);

impl Tells {
    fn begins(pane: &str) -> Self {
        TELLS.lock().unwrap_or_else(|e| e.into_inner()).push(pane.into());
        Self(pane.into())
    }
}

impl Drop for Tells {
    fn drop(&mut self) { TELLS.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| *p != self.0); }
}

/// Whether the new agent has the message, by what it says itself: its hook that a turn began (`before`: what it said till
/// then), or a turn in a conversation there, asked since `began`, with all these words. Typed and gone from its box is not enough.
/// `stops`: sees meanwhile to a Stop a person presses.
fn taken(pane: &str, over: &Over, stream: bool, words: &str, before: &str, began: i64, mut stops: impl FnMut()) -> bool {
    let flat = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    // (a short message can stand in another's conversation too: by its time, or with what came before, it is this one)
    let (all, from, since) = (flat(words), readers::rfc3339(began), Instant::now());
    let this = |at: &str| if at.is_empty() { words.contains(crate::handoff::SAID) } else { at >= from.as_str() };
    let folders = [over.folder.clone(), mux::cwd(pane)];
    let mut offset = 0;
    loop {
        if stream && crate::wired::is(pane) {
            // A locally submitted command is not an acknowledgement from the new agent.
            let dir = crate::wired::dir(pane);
            let (events, next) = mallee_driver::wire::at(&dir).events(&dir, offset);
            offset = next;
            if events.iter().any(|e| matches!(e, mallee_driver::wire::Event::You(t) if flat(t) == all)) { return true; }
        } else {
            let says = mux::tagged(pane, "state");
            if says != before && ["busy", "asks", "failed"].contains(&says.as_str()) { return true; }
            let has = |c: readers::Conversation| readers::Follower::new(c).changes().iter().any(|t| t.kind == "asked" && this(&t.at) && flat(&t.text).contains(&all));
            if readers::list(&over.agent, &folders).into_iter().filter(|c| c.active >= began).any(has) { return true; }
        }
        if since.elapsed() >= TAKEN || !mux::alive(pane) { return false; }
        stops();
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Whether that is over by itself some time, and what to say of it meanwhile; else it isn't switched at all.
fn passes(no: &NotSwitched) -> Option<Option<Why>> {
    match no {
        NotSwitched::Busy(_) => Some(None),
        NotSwitched::Asks(_) => Some(Some(Why::Asks)),
        NotSwitched::Draft(_) => Some(Some(Why::Draft)),
        NotSwitched::OwnScreen(_) => Some(Some(Why::OwnScreen)),
        NotSwitched::Unsupported(_) | NotSwitched::Gone(_) | NotSwitched::Maybe(_) | NotSwitched::NotOffered(_) | NotSwitched::Failed(_) => None,
    }
}

/// The new agent is about to have the old one's place: that it goes on with the switch stands on it before the old one is
/// closed, and the record there with it. (without its locks: nobody has heard of that pane yet)
pub(crate) fn passes_on(old: &str, new: &str) -> Result<(), String> {
    let Some(s) = read(old)?.filter(|s| s.at == At::Going && s.id == mux::tagged(new, MADE_FOR)) else { return Ok(()) };
    let pid = mux::pid(new).ok_or("The new agent ended.")?;
    // (whoever opens the thread from now on reads it off the pane: the last reply there is of the model before.
    // Handed over, it was named already)
    if s.agent.is_empty() { names(new, &s.model, &s.effort, None); }
    write(new, Some(&Switch { pid, at: At::Done, why: None, ..s }))?;
    // whoever has the thread in hand follows it there as the old one is gone: free before that
    mux::release(new);
    Ok(())
}

/// Whether it can be a model's or an effort's name: it is typed, or stands on a command line.
pub(crate) fn plain(w: &str) -> bool { !w.starts_with('-') && !w.contains(|c: char| c.is_whitespace() || c.is_control()) }

/// How many are being carried out in this process, and whether it is ending: then no other begins.
static RUNS: (AtomicUsize, AtomicBool) = (AtomicUsize::new(0), AtomicBool::new(false));

struct Run;

impl Run {
    /// Counted before it is looked whether it ends, so `finish` either sees it or it doesn't begin.
    fn begins() -> Option<Self> {
        RUNS.0.fetch_add(1, SeqCst);
        let run = Self;
        (!RUNS.1.load(SeqCst)).then_some(run)
    }
}

impl Drop for Run {
    fn drop(&mut self) { RUNS.0.fetch_sub(1, SeqCst); }
}

/// Before this process ends: those on their way have until then, and no other begins. Cut off, one would leave two agents.
pub(crate) fn finish(late: std::time::Instant) {
    RUNS.1.store(true, SeqCst);
    while RUNS.0.load(SeqCst) > 0 && std::time::Instant::now() < late { std::thread::sleep(std::time::Duration::from_millis(50)); }
}

/// A switch that is `Going` already, for a thread of its own: up to half a minute. Dropped instead, the next look settles it.
pub struct Job { held: Held, switch: Switch, agent: String, typed: bool, _run: Run }

type Find = fn(&str, &str, &str) -> Option<readers::Conversation>;

pub(crate) fn thread(agent: &str, folder: &str, id: &str) -> Option<readers::Conversation> {
    readers::find(Some(agent), &[folder.to_string()], id).or_else(|| if agent == "agy" { readers::agy::pending(id) } else { None })
}

impl Job {
    pub fn run(self) { let _ = self.run_with(thread); }

    /// `run`, with how it ended: the new pane, or None where it was typed or waits (the record says which).
    pub(crate) fn run_said(self) -> Result<Option<String>, String> { self.run_with(thread) }

    /// For the terminal it was chosen in, which has the conversation. The new pane; None where it waits.
    pub(crate) fn run_on(self, conv: readers::Conversation) -> Result<Option<String>, String> { self.run_with(move |_: &str, _: &str, _: &str| Some(conv.clone())) }

    fn run_with(self, find: impl Fn(&str, &str, &str) -> Option<readers::Conversation>) -> Result<Option<String>, String> {
        if !self.switch.agent.is_empty() {
            let s = &self.switch;
            let pane = &self.held.pane;
            let folder = mux::tagged(pane, "worktree");
            let over = Over {
                pane: pane.clone(), pid: s.pid, conv: s.conv.clone(), from: self.agent.clone(), was: s.was.clone(),
                folder: if folder.is_empty() { mux::cwd(pane) } else { folder }, project: mux::tagged(pane, "koala_project"),
                agent: s.agent.clone(), model: s.model.clone(), effort: s.effort.clone(),
            };
            let conv = find(&over.from, &over.folder, &over.conv);
            let said = hands(Some(s), &over, conv, None, "Continue the assigned task from the handoff. If it is complete, wait for instructions.", crate::acts::now());
            return finish_hand(&self, said).map_err(|e| e.to_string()).and_then(|h| {
                if let Some((_, why, _)) = h.unsaid { return Err(why); }
                if !mux::tagged(&h.pane, MADE_FOR).is_empty() { return Err(CUT.into()); }
                Ok(Some(h.pane))
            });
        }
        let ended = if self.typed {
            let t = Target { pane: self.held.pane.clone(), agent: self.agent.clone(), conversation: self.switch.conv.clone(), ..Default::default() };
            let Switch { model, effort, was, .. } = &self.switch;
            crate::session::type_switch(&t, model, effort, (&was.0, &was.1), Some(&self.held)).map(|()| None)
        } else { self.start(find).map(Some) };
        // (another agent is being started at this moment)
        let ended = ended.map_err(|no| match no { NotSwitched::Failed(e) if e.contains(mux::ANOTHER_STARTS) => NotSwitched::Busy(e), no => no });
        let said = match &ended {
            Ok(new) => Ok(new.clone()),
            Err(no) if passes(no).is_some() => Ok(None),
            Err(no) => Err(no.to_string()),
        };
        let s = self.switch;
        let written = match ended {
            Ok(None) => self.held.put(Some(&Switch { at: At::Done, ..s })),
            // (`passes_on`; the old one is gone)
            Ok(Some(new)) => {
                mux::untag(&new, MADE_FOR);
                if s.agent.is_empty() { chosen(&new, &self.agent, &s.conv, &s.model, &s.effort, s.effort_only()); }
                Ok(())
            }
            Err(no) => self.held.put(Some(&match (passes(&no), &no) {
                (Some(why), _) => Switch { at: At::Waits, why, ..s },
                (None, NotSwitched::Maybe(_)) => Switch { at: At::Failed, why: Some(Why::Maybe), ..s },
                (None, NotSwitched::Gone(_)) => Switch { at: At::Failed, why: Some(Why::Elsewhere), ..s },
                (None, NotSwitched::Unsupported(_)) => Switch { at: At::Failed, why: Some(Why::Never), ..s },
                (None, NotSwitched::NotOffered(_)) => Switch { at: At::Failed, why: Some(Why::NotOffered), ..s },
                (None, _) => Switch { at: At::Failed, why: Some(if self.typed { Why::NotTyped } else { Why::NotStarted }), ..s },
            })),
        };
        if let Err(e) = written { crate::session::log(format!("switch: {e}")); }
        said
    }

    /// The agent started again on its conversation, by a session of its own that nobody sees. The new pane.
    fn start(&self, find: impl Fn(&str, &str, &str) -> Option<readers::Conversation>) -> Result<String, NotSwitched> {
        let (old, s) = (&self.held.pane, &self.switch);
        let folder = Some(mux::tagged(old, "worktree")).filter(|w| !w.is_empty()).unwrap_or_else(|| mux::cwd(old));
        let conv = find(&self.agent, &folder, &s.conv).ok_or_else(|| NotSwitched::Gone("Not switched: its thread isn't found.".into()))?;
        let root = if conv.cwd.is_empty() { folder } else { conv.cwd.clone() };
        let (tx, rx) = std::sync::mpsc::channel();
        let target = Target { pane: old.clone(), agent: self.agent.clone(), conversation: s.conv.clone(), ..Default::default() };
        let mut session = Session::new(root.into(), self.agent.clone(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
        // (its own model passes, also where no list has it: only the effort changes)
        (session.conv, session.made_for, session.model) = (Some(conv), s.id.clone(), s.was.0.clone());
        session.koala_project = Some(mux::tagged(old, "koala_project")).filter(|p| !p.is_empty()).map(Into::into);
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
            return Ok(new);
        }
        // refused at the last look, by what passes: it waits on
        sub::closable_now(old, Some(&s.conv))?;
        Err(NotSwitched::Failed(session.note))
    }
}

/// A conversation another agent is to go on with, as a window's child found it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Over {
    /// where its agent runs, "" at rest
    pub pane: String,
    pub pid: u32,
    pub conv: String,
    pub folder: String,
    pub project: String,
    pub from: String,
    pub was: (String, String),
    pub agent: String,
    pub model: String,
    pub effort: String,
}

/// The handoff file is used for forks too. Only a successful move leaves this on the new agent
/// until it names its conversation. Don't bind a later /resume in that pane to this move.
#[derive(Serialize, Deserialize)]
struct Moving { pid: u32, agent: String, from: String, first: String }

fn keep_move(to: &str, from: &str) -> Result<(), String> {
    if to == from || [to, from].iter().any(|id| id.chars().any(char::is_whitespace)) { return Ok(()); }
    // Two different sources for one destination leave it ambiguous, even if one is reported again.
    crate::kept::settle_value("moves", to, |had| {
        Some(if had.is_some_and(|old| old != from) { "-".into() } else { from.into() })
    })
}

pub(crate) fn named_move(p: &mux::Pane, conv: &readers::Conversation) {
    let Ok(note) = serde_json::from_str::<Moving>(&p.moving) else { return };
    if note.pid != p.pid || note.agent != p.agent || !crate::session::matches_conversation(p, conv) { return; }
    let turns = readers::read(conv);
    let Some(first) = turns.iter().find(|t| t.kind == "asked") else { return };
    if note.first == crate::notes::hash(first.text.trim().as_bytes())
        && let Err(e) = keep_move(&format!("{}:{}", conv.agent, conv.id), &note.from) {
        crate::session::log(format!("The move wasn't kept: {e}"));
        return;
    }
    if mux::tagged(&p.id, "moving") == p.moving { mux::untag(&p.id, "moving"); }
}

/// The new agent has the conversation, as this thread. `unsaid`: all it was to be told, why nobody can say that it has it, and
/// whether surely none of it went. In place of a living agent it is never sure: both are there then, and a person chooses.
#[derive(Debug, PartialEq)]
pub(crate) struct HandedOver { pub pane: String, pub thread: String, pub words: String, pub unsaid: Option<(String, String, bool)> }

/// Hands it over with a person's message: the old agent is closed only once the new one says itself that it has it (`taken`).
/// An error: nobody was told anything, and the old one is there. `id`: the message's key. `pressed`: when they sent it (`acts::now`).
pub(crate) fn hand_over(id: &str, over: &Over, text: &str, pressed: u128) -> Result<HandedOver, NotSwitched> { over_to(id, over, text, None, thread, pressed) }

#[cfg(test)]
pub(crate) fn hand_over_with(id: &str, over: &Over, text: &str, find: Find) -> Result<HandedOver, NotSwitched> { over_to(id, over, text, None, find, crate::acts::now()) }

/// `hand_over`, chosen in a terminal: with the turns that are shown there, those of agents before the last one too.
pub(crate) fn hand_on(id: &str, over: &Over, text: &str, hand: crate::session::Hand, pressed: u128) -> Result<HandedOver, NotSwitched> { over_to(id, over, text, Some(hand), thread, pressed) }

fn over_to(id: &str, over: &Over, text: &str, shown: Option<crate::session::Hand>, find: Find, pressed: u128) -> Result<HandedOver, NotSwitched> {
    if over.pane.is_empty() {
        let _run = Run::begins().ok_or_else(|| NotSwitched::Failed("Nothing was sent: mallee is being stopped.".into()))?;
        // (a message that wakes the old one takes the same)
        let _held = crate::open::held(&crate::config_file("phone-resumes"), &format!("{}:{}", over.from, over.conv)).map_err(NotSwitched::Busy)?;
        let conv = saved(find, over)?;
        mux::try_all_panes().and_then(|panes| mux::can_resume(&conv, &panes)).map_err(NotSwitched::Gone)?;
        return hands(None, over, Some(conv), None, text, pressed);
    }
    may_type(&over.pane, None).map_err(|e| if e == CUT { NotSwitched::Unsupported(e) } else { NotSwitched::Busy(e) })?;
    let going = || NotSwitched::Busy(GOING.into());
    let held = Held::take(&over.pane).map_err(NotSwitched::Failed)?.ok_or_else(going)?;
    if read(&over.pane).map_err(NotSwitched::Failed)?.is_some_and(|s| s.at == At::Going) { return Err(going()); }
    if mux::pid(&over.pane) != Some(over.pid) { return Err(NotSwitched::Gone("The agent is gone. Nothing was sent.".into())); }
    let switch = Switch { id: id.into(), pid: over.pid, conv: over.conv.clone(), model: over.model.clone(), effort: over.effort.clone(),
        was: over.was.clone(), at: At::Waits, why: None, put_away: false, fresh: false, browser: shown.is_none(), agent: over.agent.clone() };
    let job = held.begin(switch, Request::Message)?.ok_or_else(going)?;
    let said = match shown {
        Some(hand) => hands(Some(&job.switch), over, find(&over.from, &over.folder, &over.conv), Some(hand), text, pressed),
        None => found(find, over).and_then(|source| match source {
            Source::Saved(conv) => hands(Some(&job.switch), over, Some(conv), None, text, pressed),
            Source::Stream(told) => {
                // The private handoff file already contains the words. Do not send them to a recap agent.
                let hand = crate::session::Hand { from: over.from.clone(), id: over.conv.clone(), turns: vec![],
                    was: (over.from.clone(), over.was.0.clone(), over.was.1.clone()), fork: false };
                hands(Some(&job.switch), over, None, Some(hand), &format!("{told}{}{text}", crate::handoff::SAID), pressed)
            }
        }),
    };
    finish_hand(&job, said)
}

fn finish_hand(job: &Job, said: Result<HandedOver, NotSwitched>) -> Result<HandedOver, NotSwitched> {
    let id = &job.switch.id;
    // (one that came up after all, and isn't closed: both stand, and a person chooses. Stopped by a person, nothing failed)
    let failed = Switch { at: At::Failed, why: Some(Why::NotStarted), ..job.switch.clone() };
    let stopped = matches!(&said, Err(NotSwitched::Failed(why)) if why.contains(crate::acts::STOPPED_FIRST));
    if said.is_err() && matches!(started_for(id), Ok(None)) && let Err(e) = job.held.put(Some(&failed).filter(|_| !stopped)) {
        crate::session::log(format!("switch: {e}"));
    }
    said
}

enum Source { Saved(readers::Conversation), Stream(String) }

fn found(find: Find, over: &Over) -> Result<Source, NotSwitched> {
    if over.from != "agy" || over.agent != "codex" || !crate::wired::is(&over.pane) {
        return saved(find, over).map(Source::Saved);
    }
    let turns = crate::wired::handover(over)?;
    let folder = crate::handoff::dir(&over.folder);
    let (_, told) = crate::handoff::write(&folder, &over.from, &over.pane, &over.folder, &turns).map_err(NotSwitched::Failed)?;
    Ok(Source::Stream(format!("{told}\n\nMallee handed over live text only. Codex did not get attachments, tool results or history before this stream. The opening task and long messages may be shortened.")))
}

fn saved(find: Find, over: &Over) -> Result<readers::Conversation, NotSwitched> {
    find(&over.from, &over.folder, &over.conv).ok_or_else(|| NotSwitched::Gone("Its thread isn't found. Nothing was sent.".into()))
}

/// By a session of its own that nobody sees. It keeps the new agent claimed till the message is typed: a terminal that goes
/// along would else send first what waits there, to an agent that knows nothing yet.
fn hands(switch: Option<&Switch>, over: &Over, conv: Option<readers::Conversation>, shown: Option<crate::session::Hand>, text: &str, pressed: u128) -> Result<HandedOver, NotSwitched> {
    let failed = NotSwitched::Failed;
    if !std::path::Path::new(&over.folder).is_dir() { return Err(failed("Its folder is gone. Nothing was sent.".into())); }
    let _ = crate::hooks::ensure();
    let (tx, rx) = std::sync::mpsc::channel();
    let target = Target { pane: over.pane.clone(), agent: over.from.clone(), conversation: over.conv.clone(), ..Default::default() };
    let mut s = Session::new(over.folder.clone().into(), over.from.clone(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
    (s.made_for, s.pressed) = (switch.map_or(String::new(), |s| s.id.clone()), Some(pressed));
    s.koala_project = Some(over.project.clone()).filter(|p| !p.is_empty()).map(Into::into);
    let stream = switch.is_some_and(|s| s.browser) && conv.is_none() && shown.is_some();
    let mut hand = match shown {
        Some(hand) => hand,
        None => {
            let turns = conv.clone().map_or(vec![], |c| readers::Follower::new(c).changes());
            // (told nothing, the new one would go on as if there had been nothing)
            if !turns.iter().any(|t| t.kind == "asked" || t.kind == "said") { return Err(failed("Its thread can't be read. Nothing was sent.".into())); }
            crate::session::Hand { from: over.from.clone(), id: over.conv.clone(), turns, was: (over.from.clone(), over.was.0.clone(), over.was.1.clone()), fork: false }
        }
    };
    let brief;
    let text = if switch.is_some_and(|s| s.fresh) {
        let context = crate::handoff::brief(&hand.turns).ok_or_else(|| failed("No readable task to hand over. Nothing was sent.".into()))?;
        // Empty turns bypass the transcript file and recap in Session::hand_now.
        hand.turns.clear();
        let context = crate::context::prepared(&over.folder, &over.agent, &context);
        brief = format!("{context}{}{text}", crate::handoff::SAID);
        &brief
    } else { text };
    s.conv = conv;
    let moves = !hand.fork && !over.conv.is_empty() && !switch.is_some_and(|s| s.fresh);
    s.pass_to(hand, &over.agent, &over.model, &over.effort);
    s.say(text);
    // the recap as well: from the moment the new one has the place, whoever has the thread in hand waits for these words
    let mut up = None;
    while up.is_none() || s.recapping {
        match s.rx.recv_timeout(std::time::Duration::from_secs(120)).map_err(|e| failed(e.to_string())) {
            Ok(Msg::Started(started)) => up = Some(started),
            Ok(Msg::SendFailed(_, why)) => return Err(failed(why)),
            Ok(msg) => { s.take(msg); }
            Err(e) => { if let Some(Ok(new)) = &up { mux::close(new); } return Err(e); }
        }
    }
    let new = up.unwrap_or_else(|| Err("The agent did not start.".into())).map_err(failed)?;
    let ready = || {
        // (a helper's is hidden from every other list till it has its place)
        let pane = mux::listed(None, Some(&new)).map_err(failed)?.into_iter().find(|p| p.id == new).ok_or_else(|| failed("The agent closed as it started. Nothing was sent.".into()))?;
        // (a recap takes up to a minute: it can have ended since it was up. At its limit a person's own message still goes)
        if !pane.alive.unwrap_or_else(|| mux::alive(&new)) { return Err(failed(format!("{} ended as it started. Nothing was sent.", over.agent))); }
        match sub::observe(&pane).0 {
            sub::State::Waiting => return Err(failed(format!("{} asks something first. Start it once in a terminal and answer that. Nothing was sent.", over.agent))),
            _ if crate::session::no_models(&over.agent, &mux::capture(&new)) => return Err(failed(format!("{} has no models yet. Sign in to it in a terminal. Nothing was sent.", over.agent))),
            _ => {}
        }
        // (half a minute went by: it can have been spoken to, or be in another conversation)
        if !over.pane.is_empty() { sub::closable_now(&over.pane, Some(&over.conv))?; }
        if stream { crate::wired::may_hand_over(over)?; }
        Ok((pane.pid, pane.conversation().to_owned()))
    };
    let (pid, started) = ready().inspect_err(|_| mux::close(&new))?;
    // before anyone can follow to it
    names(&new, &over.model, &over.effort, switch.map(|s| s.browser));
    let (old, since) = (Some(over.pane.as_str()).filter(|p| !p.is_empty()), s.hand_began.unwrap_or(0));
    if let Some(old) = old {
        // both can be found, and a Stop on the old one holds the new one too, from here till one of them is closed
        sub::both_listed(old, &new);
        mux::tag(old, "replaced_by", &new);
        crate::acts::carry_hold(old, &new, since);
    }
    // the old one stays as it was, and nobody was told anything
    let back = |why: String| {
        if let Some(old) = old && let Err(e) = sub::not_replaced(old, &new) { crate::session::log(format!("switch: {e}")); }
        mux::close(&new);
        Err(failed(why))
    };
    s.take(Msg::Started(Ok(new.clone())));
    if s.pane() != new { return back(s.note.clone()); }
    // (as it is now: its hook can have named its conversation since)
    s.target.lock().unwrap().recipient = mux::all_panes().into_iter().find(|p| p.id == new).map(std::sync::Arc::new);
    let words = s.first.clone().unwrap_or_default();
    let all = words.clone();
    let (before, began) = (mux::tagged(&new, "state"), crate::session::now() - 1);
    let told = {
        let _tells = old.map(|_| Tells::begins(&new));
        if old.is_some() { mux::tag(&new, TOLD, "1"); }
        s.says_first();
        crate::delivery::finish(&mut s)
    };
    // a Stop pressed from here on is for the new one's turn, at whatever moment. (one that wasn't at work yet is asked again)
    let mut seen = since;
    let mut stops = || {
        if old.is_none() || !crate::acts::stopped_since(&new, seen) { return; }
        if mux::all_panes().iter().find(|p| p.id == new).is_some_and(|p| sub::stop_turn(p).is_ok()) { seen = crate::acts::held_at(&new) + 1; }
    };
    let mut replaced = false;
    let unsaid = match (old, told) {
        (None, told) => told.err().map(|why| { let sure = why.contains(crate::acts::STOPPED_FIRST); (words, why, sure) }),
        (Some(_), Err(why)) if why.contains("Nothing was sent") && !sub::maybe_sent(&why) => return back(why),
        (Some(old), told) => {
            stops();
            let has = taken(&new, over, stream, &all, &before, began, &mut stops);
            // (spoken to meanwhile, the old one isn't closed: both stand, and a person chooses)
            replaced = has && match sub::replace(&over.folder, old, &new, &over.model, None, since) {
                Ok(()) => { for k in [MADE_FOR, TOLD] { mux::untag(&new, k); } true }
                Err(why) => { crate::session::log(format!("switch: {why}")); sub::both_listed(old, &new); false }
            };
            // told, and it ended: only the old one is left, and nothing is to be chosen. (no answer from tmux is no end)
            let ended = |panes: Vec<mux::Pane>| panes.iter().find(|p| p.id == new).is_none_or(|p| p.alive == Some(false));
            if !replaced && mux::try_all_panes().is_ok_and(ended) {
                if let Err(e) = sub::not_replaced(old, &new) { crate::session::log(format!("switch: {e}")); }
                mux::close(&new);
                return Err(NotSwitched::Maybe(format!("{} ended, and your message may already be in its thread. {} is still here.", over.agent, over.from)));
            }
            if has { None } else {
                let why = told.err().map_or(String::new(), |why| format!(" {why}"));
                Some((words, format!("Nobody can say whether {} has your message, so {} stays too. Choose which one to keep.{why}", over.agent, over.from), false))
            }
        }
    };
    let pane = mux::all_panes().into_iter().find(|p| p.id == new);
    let thread = pane.as_ref().map_or_else(|| format!("pane:{}:{new}", mux::pid(&new).unwrap_or_default()), crate::home::named);
    if moves && unsaid.is_none() && (old.is_none() || replaced)
        && let Some(p) = pane.filter(|p| pid != 0 && p.pid == pid && p.agent == over.agent && (started.is_empty() || started == p.conversation())) {
        let from = format!("{}:{}", over.from, over.conv);
        if replaced && !p.conversation().is_empty() {
            if let Err(e) = keep_move(&thread, &from) { crate::session::log(format!("The move wasn't kept: {e}")); }
        } else {
            // From rest we also wait for the agent's own record: typing alone doesn't confirm a move.
            let note = Moving { pid, agent: p.agent, from, first: crate::notes::hash(all.trim().as_bytes()) };
            if let Ok(note) = serde_json::to_string(&note) { mux::tag(&new, "moving", &note); }
        }
    }
    mux::release(&new);
    stops();
    Ok(HandedOver { pane: new, thread, words: all, unsaid })
}

/// A person chose it for the agent in this pane. In place of one that waits. At rest it is `Going` when this returns, so that
/// nothing sent from now on reaches the old model: the job is the caller's to run. None: it waits, and is carried out by
/// whoever looks first. Refused: nothing was written, and one that failed before stands as it was.
/// Of `s` the process, `at` and `why` are found here.
pub fn choose(pane: &str, s: Switch) -> Result<Option<Job>, NotSwitched> {
    let going = || NotSwitched::Busy(GOING.into());
    // over a protocol nothing is typed or started again: set there, it holds from the next turn
    if crate::wired::is(pane) {
        if !s.agent.is_empty() { return Err(NotSwitched::Unsupported("Not switched: this thread can't be handed to another agent yet.".into())); }
        let agent = crate::wired::labelled(pane, "mallee_agent");
        let live = crate::wired::live_codex(&agent, pane);
        crate::models::may_start_session(live.as_slice(), &agent, &s.model, &s.effort, Some(&s.was.0), None).map_err(NotSwitched::NotOffered)?;
        crate::wired::set_model(pane, &s.model, &s.effort).map_err(|e| match e {
            crate::wired::SetError::Unchanged(why) => NotSwitched::Unsupported(format!("Not switched: {why}")),
            crate::wired::SetError::ModelOnly { why, .. } => NotSwitched::Failed(why),
        })?;
        return Ok(None);
    }
    may_type(pane, None).map_err(|e| if e == CUT { NotSwitched::Unsupported(e) } else { NotSwitched::Busy(e) })?;
    let held = Held::take(pane).map_err(NotSwitched::Failed)?.ok_or_else(going)?;
    if read(pane).map_err(NotSwitched::Failed)?.is_some_and(|s| s.at == At::Going) { return Err(going()); }
    let pid = mux::pid(pane).ok_or_else(|| NotSwitched::Gone("Not switched: the agent is gone.".into()))?;
    if s.pid != 0 && s.pid != pid { return Err(NotSwitched::Gone("The agent changed.".into())); }
    held.begin(Switch { pid, at: At::Waits, why: None, put_away: false, ..s }, Request::Model)
}

/// × on it. One that waits is gone; of one that failed only the word is, what waited is held by it still.
pub fn take_back(pane: &str, id: &str) -> Result<(), String> {
    may_type(pane, None)?;
    let held = Held::take(pane)?.ok_or(GOING)?;
    match read(pane)? {
        Some(s) if s.id != id => Err(ANOTHER.into()),
        Some(s) if s.at == At::Waits => held.put(None),
        Some(s) if s.at == At::Failed => held.put(Some(&Switch { put_away: true, ..s })),
        Some(s) if s.at == At::Going => Err(GOING.into()),
        _ => Err(DONE.into()),
    }
}

/// Carries out what waits there, if that can be now and nobody else is at it.
fn carry(pane: &str, find: Find) -> Result<(), String> {
    // looked at before any lock is taken: a Stop, and × on the switch, only try theirs and would be refused
    let Some(s) = read(pane)? else { return Ok(()) };
    // (all agents are stopped: another one would begin)
    if s.at == At::Waits && crate::halt::of(pane).is_some() { return Ok(()); }
    if s.at == At::Waits && let Err(no) = look(pane, &mux::tagged(pane, "agent"), &s) && passes(&no) == Some(s.why) { return Ok(()); }
    let Some(held) = Held::take(pane)? else { return Ok(()) };
    let Some(s) = read(pane)? else { return Ok(()) };
    match s.at {
        At::Going => held.settle(s),
        At::Failed | At::Done => Ok(()),
        At::Waits => match held.begin(s.clone(), Request::Retry) {
            Ok(Some(job)) => { let _ = job.run_with(find); Ok(()) }
            // (tmux didn't answer: the next look)
            Ok(None) | Err(NotSwitched::Failed(_)) => Ok(()),
            Err(no) => {
                let why = match no { NotSwitched::Gone(_) => Why::Elsewhere, NotSwitched::NotOffered(_) => Why::NotOffered, _ => Why::Never };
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
    if by.is_some_and(|held| held.pane == pane) || TELLS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|p| p == pane) { return Ok(()); }
    match stands(pane)? {
        Stands::No => Ok(()),
        Stands::Going => Err(GOING.into()),
        Stands::Cut { .. } => Err(CUT.into()),
    }
}

/// The code for the page of why `take_back` or `keep` did nothing.
pub(crate) fn code(why: &str) -> &'static str {
    match why {
        SETTLED | ANOTHER | DONE => "changed",
        GOING => "busy",
        CUT => "cut",
        _ => "failed",
    }
}

/// Whether the agent in `now` was started again in the place of this one, on its conversation: what waited for this one is
/// for that. `conv` is "" where it had no name yet as that was written.
// ponytail: one step. Replaced twice before the words went, they are held and the person looks
pub(crate) fn took_over(now: (&str, u64), was: (&str, u64), conv: &str) -> bool {
    let said = mux::tagged(now.0, "replaced");
    let mut said = said.split(' ');
    said.next() == Some(was.0) && said.next() == Some(was.1.to_string().as_str()) && said.next().is_some_and(|c| !c.is_empty() && (conv.is_empty() || c == conv))
        && mux::pid(now.0).map(u64::from) == Some(now.1)
}

/// Before one of two agents is replaced by a third: the other one would be left with the conversation, and nobody chose.
pub(crate) fn not_cut(pane: &str) -> Result<(), String> {
    if matches!(stands(pane)?, Stands::Cut { .. }) { Err(CUT.into()) } else { Ok(()) }
}

/// The agent in this pane had the conversation handed over to it, and has one of its own. (`handed`: "browser" where a window
/// there did that, else "1")
pub(crate) fn handed(new: &str, conv: &str) -> bool { !mux::tagged(new, "handed").is_empty() && mux::tagged(new, "conv") != conv }

/// The agent that has this one's place now: started again by any mallee, for another model, or handed the conversation.
pub(crate) fn follows(old: &str, conv: &str) -> Option<String> {
    if conv.is_empty() { return None; }
    mux::by_label("replaced").ok()?.into_iter()
        .find(|(new, said)| { let mut said = said.split(' '); said.next() == Some(old) && said.nth(1) == Some(conv) && (mux::tagged(new, "conv") == conv || handed(new, conv)) && mux::alive(new) })
        .map(|(new, _)| new)
}

/// Before what goes by itself: a switch that waits goes first. (after one that failed: `acts::why_held`)
pub(crate) fn may_go(pane: &str) -> Result<(), String> {
    if read(pane)?.is_some_and(|s| s.at == At::Waits) { return Err(FIRST.into()); }
    may_type(pane, None)
}

/// The switch that failed, if a person sent nothing since.
pub(crate) fn failed(pane: &str) -> Option<Switch> { read(pane).ok().flatten().filter(|s| s.at == At::Failed) }

/// A person's message went after it failed. (one chosen since stays)
pub(crate) fn seen(pane: &str) {
    if failed(pane).is_some() && let Ok(Some(_held)) = Held::take(pane) && failed(pane).is_some() { let _ = write(pane, None); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{may_start_effort_in, parse_rules};

    #[test]
    fn a_live_helium_handoff_needs_only_its_own_stream() {
        use crate::wired;
        use std::fs;
        let (pane, dir) = wired::fresh().unwrap();
        let held = fs::File::create(dir.join("held")).unwrap();
        held.lock().unwrap();
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().to_str().unwrap();
        wired::open(&pane, &[("mallee_agent", "agy"), ("mallee_cwd", folder), ("mallee_mode", "ask"), ("mallee_task", "Count fruit")]).unwrap();
        for (file, text) in [("agent", "agy"), ("wire", "acp"), ("mode", "ask"), ("mode.id", "default"),
            ("session", "shop"), ("pid", "42"), ("session.json", r#"{"modes":{"currentModeId":"default","availableModes":[{"id":"default","name":"Ask"}]}}"#)] {
            fs::write(dir.join(file), text).unwrap();
        }
        fs::write(dir.join("in.jsonl"), "{\"method\":\"session/prompt\",\"id\":1}\n").unwrap();
        fs::write(dir.join("out.jsonl"), concat!(
            "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"other\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"text\":\"foreign\"}}}}\n",
            "{\"method\":\"session/update\",\"params\":{\"sessionId\":\"shop\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"text\":\"Five pears\"}}}}\n",
            "{\"id\":1,\"result\":{\"stopReason\":\"end_turn\"}}\n"
        )).unwrap();
        let over = Over { pane, pid: 42, conv: "shop".into(), folder: folder.into(), project: String::new(), from: "agy".into(),
            was: ("gemini-helium".into(), "low".into()), agent: "codex".into(), model: String::new(), effort: String::new() };
        let Source::Stream(told) = found(|_, _, _| panic!("looked in the provider home"), &over).unwrap() else { panic!() };
        let file = crate::handoff::dir(folder).join(format!("agy-{}.md", over.pane));
        let body = fs::read_to_string(file).unwrap();
        assert!(body.contains("Count fruit") && body.contains("Five pears") && !body.contains("foreign"), "{body}");
        assert!(told.contains("attachments"));
        let missing = |o: Over| found(|_, _, _| None, &o).is_err();
        assert!(missing(Over { conv: "other".into(), ..over.clone() }));
        assert!(missing(Over { pid: 43, ..over.clone() }));
        assert!(missing(Over { folder: "/other".into(), ..over.clone() }));
        wired::unlabel(&over.pane, "mallee_task").unwrap();
        assert!(missing(over.clone()), "no readable request");
        wired::label(&over.pane, "mallee_task", "Count fruit");
        fs::write(dir.join("mode"), "plan").unwrap();
        assert!(missing(over));
        fs::remove_dir_all(dir).unwrap();
    }

    fn opus(effort: &str) -> Chosen { Chosen { agent: "claude".into(), conv: "c1".into(), model: "opus".into(), effort: effort.into(), at: 100, effort_at: 100 } }

    #[test]
    fn an_ended_agent_is_started_again_only_on_what_was_chosen_for_it() {
        let on = |c: &Chosen| of(&[("c0".into(), "{}".into()), ("c1".into(), serde_json::to_string(c).unwrap())], "claude", "c1");
        assert_eq!(on(&opus("high")), Some(opus("high")));
        // another conversation's, or another agent's; nothing, and what can't be read
        for other in [Chosen { conv: "c2".into(), ..opus("high") }, Chosen { agent: "codex".into(), ..opus("high") }] { assert_eq!(on(&other), None); }
        assert_eq!(of(&[], "claude", "c1"), None);
        assert_eq!(of(&[("c1".into(), "{}".into())], "claude", "c1"), None);
        let pane = |id: &str, agent: &str, conv: &str, ssh: &str| mux::Pane { id: id.into(), agent: agent.into(), conv: conv.into(), ssh: ssh.into(), ..Default::default() };
        let panes = [pane("%9", "claude", "c1", ""), pane("%10", "claude", "c1", ""), pane("%11", "codex", "c1", ""), pane("%12", "claude", "c2", ""), pane("%13", "claude", "c1", "box")];
        assert_eq!(noted_on(&panes, "claude", "c1").as_deref(), Some("%10"), "0.4.8's note counts where that thread was last");
    }

    #[test]
    fn what_was_chosen_holds_until_something_else_is_seen() {
        let at = |s: u32| format!("1970-01-01T00:{:02}:{:02}.000Z", s / 60, s % 60);
        let reply = |s: u32, model: &str| readers::Turn { kind: "said".into(), at: at(s), usage: Some(Box::new(readers::Usage { model: model.into(), ..Default::default() })), ..Default::default() };
        let typed = |s: u32, text: &str| readers::Turn { kind: "command".into(), at: at(s), text: text.into(), ..Default::default() };
        let on = |effort: &str| Some(("opus".to_string(), effort.to_string()));
        let before = || reply(90, "claude-sonnet-5-6");
        assert_eq!(holds(&opus("high"), &[before()]), on("high"));
        // mallee's own lines; and after a reply of the model chosen, by its whole name, the effort can't be told any more
        let own = || vec![before(), typed(99, "/model opus"), typed(100, "/effort high")];
        assert_eq!(holds(&opus("high"), &own()), on("high"));
        assert_eq!(holds(&opus("high"), &[own(), vec![reply(120, "claude-opus-5-6")]].concat()), on(""));
        // the same names, written down 5 s after they were chosen
        assert_eq!(holds(&opus("high"), &[before(), typed(105, "/model opus"), typed(105, "/effort high")]), on("high"));
        // changed in claude itself: seen by a reply, or by what was typed there
        assert_eq!(holds(&opus("high"), &[before(), reply(120, "claude-sonnet-5-6")]), None);
        for line in ["/model", "/model sonnet", "/effort", "/effort low", "/config"] {
            assert_eq!(holds(&opus("high"), &[before(), typed(110, line)]), None, "{line}");
            assert_eq!(holds(&opus("high"), &[before(), typed(110, line), reply(120, "claude-opus-5-6")]), None, "{line}");
        }
        // an older grok thread names no model, or not when: the choice holds, unless one was typed since
        let grok = Chosen { agent: "grok".into(), model: "grok-4.7".into(), ..opus("high") };
        let kept = Some(("grok-4.7".to_string(), "high".to_string()));
        let undated = readers::Turn { at: String::new(), ..reply(0, "grok-4.6") };
        for turns in [vec![], vec![undated.clone()]] {
            assert_eq!(holds(&grok, &turns), kept);
            assert_eq!(holds(&opus("high"), &turns), None, "claude says when");
        }
        assert_eq!(holds(&grok, &[undated, typed(110, "/model grok-4.6")]), None);
        let codex = Chosen { agent: "codex".into(), model: "gpt-6-luna".into(), ..opus("high") };
        assert_eq!(holds(&codex, &[reply(90, "gpt-6-luna"), reply(120, "gpt-6-luna")]), Some(("gpt-6-luna".into(), String::new())));
        // the effort chosen later, alone: the model counts from its own time, and mallee's own line takes nothing back
        let later = Chosen { effort_at: 130, ..opus("high") };
        assert_eq!(holds(&later, &[before(), reply(120, "claude-opus-5-6"), typed(130, "/effort high")]), on("high"));
        assert_eq!(holds(&later, &[before(), typed(130, "/effort high"), reply(140, "claude-opus-5-6")]), on(""));
        for line in ["/model sonnet", "/effort low"] { assert_eq!(holds(&later, &[before(), typed(110, line), typed(130, "/effort high")]), None, "{line}"); }
        // no reply says a model, or not when
        assert_eq!(holds(&opus("high"), &[typed(99, "/model opus")]), None);
        assert_eq!(holds(&opus("high"), &[readers::Turn { at: String::new(), ..reply(120, "claude-opus-5-6") }]), None);
    }

    #[test]
    fn a_note_goes_to_no_older_conversation() {
        let turn = |kind: &str, at: &str| readers::Turn { kind: kind.into(), at: at.into(), ..Default::default() };
        let (old, new) = ("1970-01-01T00:01:39Z", "1970-01-01T00:01:40Z");
        let begins = |turns: &[readers::Turn]| began_since(100, turns);
        assert!(begins(&[turn("asked", new)]) && begins(&[turn("asked", new), turn("said", new), turn("tool", new)]));
        // an older reply, and one without a time
        for turns in [vec![turn("said", old), turn("said", new)], vec![turn("said", new), turn("tool", "")]] { assert!(!begins(&turns), "{turns:?}"); }
    }

    #[test]
    fn a_later_choice_changes_the_note() {
        let note = || Note { pid: 7, up: 100, chosen: Chosen { conv: String::new(), ..opus("high") } };
        let new = |model: &str| Chosen { model: model.into(), at: 130, effort_at: 130, ..opus("low") };
        assert_eq!(later(note(), &new("sonnet"), false), Note { pid: 7, up: 100, chosen: Chosen { conv: String::new(), ..new("sonnet") } });
        // the effort alone: the model stays, from its own time. For another model it says nothing of this one
        assert_eq!(later(note(), &new("opus"), true).chosen, Chosen { conv: String::new(), effort_at: 130, ..opus("low") });
        assert_eq!(later(note(), &new("sonnet"), true), note());
    }

    #[test]
    fn an_effort_chosen_alone_chooses_no_model() {
        let new = |model: &str| Chosen { model: model.into(), at: 130, effort_at: 130, ..opus("low") };
        assert_eq!(effort_alone(new("opus"), None), None);
        // the model chosen before keeps its name and its time, also where the window has its whole name from a reply
        for model in ["opus", "claude-opus-5-6"] { assert_eq!(effort_alone(new(model), Some(opus("high"))), Some(Chosen { effort_at: 130, ..opus("low") })); }
        assert_eq!(effort_alone(new("sonnet"), Some(opus("high"))), None);
        assert_eq!(effort_alone(new("opus"), Some(Chosen { conv: "c2".into(), ..opus("high") })), None);
        assert_eq!(effort_alone(new("opus"), Some(Chosen { agent: "pi".into(), ..opus("high") })), None);
    }

    #[test]
    fn a_choice_no_longer_allowed_or_offered_is_said_and_not_sent() {
        let model = |id: &str| agents::Model { id: id.into(), label: id.into(), ..Default::default() };
        let shop = |models: Vec<agents::Model>| [agents::AgentInfo { name: "claude".into(), models, efforts: vec!["low".into(), "high".into()], model: String::new(), installed: true }];
        let asks = |rules: &str, agents: &[agents::AgentInfo], effort: &str|
            offered(agents, "claude", "opus", effort, may_start_effort_in(&parse_rules(rules).unwrap(), "claude", "opus", effort, &agents[0].models, false));
        let all = shop(vec![model("opus"), model("sonnet")]);
        assert_eq!(asks("", &all, "high"), Ok(("opus".into(), "high".into())));
        assert_eq!(asks("", &all, ""), Ok(("opus".into(), String::new())));
        for (agents, effort) in [(&shop(vec![model("sonnet")]), "high"), (&shop(vec![]), "high"), (&all, "max")] {
            let why = asks("", agents, effort).unwrap_err();
            assert!(why.starts_with(&format!("claude started again without opus · {effort}: ")), "{why}");
        }
        assert!(asks(r#""claude:*opus*" = "never""#, &all, "high").is_err());
    }
}
