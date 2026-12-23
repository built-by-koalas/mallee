//! mallee-driver: starts and drives coding agents (claude, codex, pi, opencode, agy, grok), for
//! mallee, mallee, and anything else that runs them. Nothing here knows where an agent's screen is
//! (tmux, Herdr, a pane of its own): what runs it gives this the screen and types what this says.
//!
//!   agents    each agent's command line: model, effort, a conversation taken up, its models
//!   commands  its own / commands and skills, and its flags for what it may do without asking
//!   live      its screen read: the reply being written, what it does, its mode, at work or not
//!   asks      what its screen asks, and the keys that answer it
//!   headless  claude driven over stream-json: started, told, interrupted, its questions answered
//!   setups    the models and efforts agents were started with, the usual first
//!   accounts  an agent's several sign-ins, each its own folder, and which one to start with
//!   declared  agents declared as data (a plugin's): started, switched, their accounts
//!
//! It depends on no other brick; what an agent has said is read from its transcript by mallee-threads.

pub mod accounts;
pub mod agents;
pub mod at;
pub mod asks;
pub mod commands;
pub mod declared;
pub mod headless;
pub mod live;
pub mod setups;
pub use agents::{AgentInfo, Model};

use serde::Deserialize;

/// What an agent asks: the question, its options, and how it takes an answer.
#[derive(Deserialize, Default, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Asks {
    /// Opaque identity of the observed prompt, supplied by the terminal adapter.
    #[serde(skip)]
    pub prompt: Option<String>,
    /// The conversation it was shown in, "" where nobody could say or its id has it: its id may be the next one's too.
    #[serde(skip)]
    pub conv: String,
    pub text: String,
    /// all its box draws above the options, line by line without its edges: two approvals can ask in the same words, each
    /// for a command of its own. Empty where the box has no edge or heading to begin at
    #[serde(skip)]
    pub drawn: String,
    pub options: Vec<String>,
    pub selected: u64,
    /// the options have numbers to press; without, the cursor is moved to one
    #[serde(skip)]
    pub numbered: bool,
    /// the line under each option that says what it means, where the agent draws one
    #[serde(skip)]
    pub notes: Vec<String>,
    /// its options side by side, ← → between them (opencode's), the first in hand at first
    #[serde(skip)]
    pub across: bool,
    /// the key each option is taken with, where the agent says one (grok's y and n)
    #[serde(skip)]
    pub keys: Vec<String>,
    /// the key that opens the agent's field for an answer of your own (grok's z)
    #[serde(skip)]
    pub own: String,
    /// each option's tick, where several are taken together (claude's multi-select: a number ticks
    /// one, Submit sends them); empty where one option is the answer
    #[serde(skip)]
    pub ticked: Vec<bool>,
    /// the questions asked together, as claude's tab bar names them (☒ Approach  ☐ Won't-fix), each
    /// with whether it has its answer; empty for a question asked alone
    #[serde(skip)]
    pub tabs: Vec<(String, bool)>,
    /// which of them is open
    #[serde(skip)]
    pub tab: usize,
    /// The screen and transcript cannot distinguish multiple unfinished tabs.
    #[serde(skip)]
    pub ambiguous_tab: bool,
}

/// A word as a shell takes it: as it is where nothing in it is special, else in single quotes.
pub fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c)) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}
