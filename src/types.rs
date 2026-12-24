//! The shapes mallee keeps a conversation in: its turns, what an agent asks,
//! and a conversation as the timeline lists it.

use serde::Deserialize;

// a conversation's turns, and the times in them, are mallee-threads'
pub use mallee_threads::{Turn, Usage, rfc3339, seconds};
// what an agent asks, and the agents with their models, are mallee-driver's
pub use mallee_driver::{AgentInfo, Asks};

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default)]
pub struct WinRef {
    pub index: u64,
}

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
pub struct WindowState {
    pub working: bool,
    /// The current prompt is preceded by the agent's interruption banner.
    #[serde(skip)]
    pub interrupted: bool,
    /// Over a protocol: the turn ended with its last call unfinished.
    #[serde(skip)]
    pub cut: bool,
    /// Native background terminals can outlive the interrupted turn.
    #[serde(skip)]
    pub background: usize,
    pub asks: Option<Asks>,
    /// what its screen shows of the reply being written, and what it does now
    #[serde(skip)]
    pub live: crate::live::Live,
    /// the mode its screen says it is in (plan, auto, …), empty when it says none
    #[serde(skip)]
    pub mode: String,
    /// its screen asks you to sign in
    #[serde(skip)]
    pub sign_in: bool,
    /// what its hooks said last it asked was allowed: session::asks_but_works
    #[serde(skip)]
    pub works_on: bool,
    /// pi draws that it is at work: `working` never says so of it, for its hooks are what the lists go by
    #[serde(skip)]
    pub draws_work: bool,
    /// that it is at its limit and until when, where its screen alone says so: acts::menu_says
    #[serde(skip)]
    pub limit: Option<String>,
    /// whose key moved a question of this pane on last: asks::mark
    #[serde(skip)]
    pub moved_on: String,
    /// why a question of a thread on its protocol closed with nobody's answer: its agent failed or ended
    #[serde(skip)]
    pub closed: String,
    /// all of a request whose question holds only its start: it can be read, and only refused
    #[serde(skip)]
    pub whole: Option<String>,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default)]
pub struct ConversationHead {
    pub id: String,
    pub agent: String,
    pub cwd: String,
    pub running: bool,
    #[serde(skip)]
    pub activity: &'static str,
    pub window: Option<WinRef>,
    pub model: String,
    pub effort: String,
    /// the first thing asked and the last thing said, each on one line
    pub asked: String,
    pub said: String,
    /// when it was last written to (RFC 3339)
    pub active: String,
    /// the worktree it was had in, and whether that folder is gone
    pub worktree: String,
    pub gone: bool,
    pub turns: u64,
    /// the conversation as mallee's readers found it, and the pane of mallee's
    /// that has it open, if one has
    #[serde(skip)]
    pub conv: crate::readers::Conversation,
    #[serde(skip)]
    pub pane: String,
}

impl ConversationHead {
    pub fn title(&self) -> &str {
        if self.asked.is_empty() { &self.said } else { &self.asked }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_mallees_times() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2026-11-30T10:00:04.123Z"), Some(1796032804));
        assert_eq!(seconds("2026-11-30T05:00:04-05:00"), Some(1796032804));
        assert_eq!(seconds("x"), None);
        assert_eq!(rfc3339(1796032804), "2026-11-30T10:00:04Z");
        assert_eq!(seconds(&rfc3339(123456789)), Some(123456789));
    }
}
