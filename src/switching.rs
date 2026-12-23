//! A switch of model or effort that waits till its agent rests, or is being carried out: one for each agent, as a label on
//! its pane, where every mallee sees it. Whoever changes it has `lock` first and then the pane's input lock, never the other
//! way round, or two wait for each other. It is read under the input lock, right before anything is typed.
use crate::mux;
use serde::{Deserialize, Serialize};

const LABEL: &str = "switch";
/// Refused for what passes by itself soon (`acts::passes`).
pub(crate) const GOING: &str = "The agent is being switched.";
pub(crate) const FIRST: &str = "The agent is switched first.";
const UNKNOWN: &str = "A switch waits there that this mallee can't read.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum At { Waits, Going, Failed }

/// Why it waits longer than the turn, or failed. A code, for a label is no place for words.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Asks, Draft, OwnScreen,
    /// refused by the list or the person's rules by now
    NotOffered,
    /// the new one didn't come up, or not in the old one's place
    NotStarted,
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

/// Held by whoever changes it, from `Going` to the end: `Going` with nobody holding this died in the middle.
pub(crate) fn lock(pane: &str) -> Result<Option<std::fs::File>, String> { mux::pane_lock(pane, LABEL) }

/// With both locks held. Read back: tmux says nothing where it didn't take a label, and nothing is done on one that isn't there.
pub(crate) fn write(pane: &str, s: Option<&Switch>) -> Result<(), String> {
    let text = s.map(|s| serde_json::to_string(s).map_err(|e| e.to_string())).transpose()?.unwrap_or_default();
    if text.is_empty() { mux::untag(pane, LABEL); } else { mux::tag(pane, LABEL, &text); }
    if mux::try_tagged(pane, LABEL)? == text { Ok(()) } else { Err("The switch couldn't be written down.".into()) }
}

/// Before anything is typed there, by whomever: not into one that is about to be closed.
pub(crate) fn may_type(pane: &str) -> Result<(), String> {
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
    if failed(pane).is_some() && let Ok(Some(_lock)) = lock(pane) && failed(pane).is_some() { let _ = write(pane, None); }
}
