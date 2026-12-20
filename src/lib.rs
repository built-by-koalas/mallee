//! mallee's core: one chat for every coding agent, with no screen of its own.
//!
//! The agent itself (claude, codex, pi, opencode, agy, grok) runs in a pane of whatever multiplexer
//! mallee is in. mallee reads its conversation from the agent's own transcript, types what is said into
//! its pane, reads what it asks off its screen, and hands the conversation to another agent. A session
//! (`session`) tells all of it as messages; the terminal app (mallee's binary) is one thing that shows
//! them, and any other can.

pub use mallee_threads as readers;
// starting and driving each agent (its line, / commands, screen read, claude headless) is mallee-driver's
pub use mallee_driver::{commands, headless, live};

pub mod agents;
pub mod alone;
pub mod asks;
pub mod board;
pub mod branch;
pub mod carry;
pub mod compose;
pub mod env;
pub mod handoff;
pub mod hc;
pub mod herdr;
pub mod hooks;
pub mod mcp;
pub mod icons;
pub mod impact;
pub mod job;
pub mod jobs;
mod koala;
pub mod kept;
pub mod look;
pub mod memory;
pub mod notes;
pub mod notes_page;
pub mod serve;
pub mod places;
pub mod mux;
pub mod offered;
pub mod recap;
pub mod relay;
pub mod session;
pub mod removal;
pub mod remote;
pub mod context;
pub mod design;
pub mod show;
pub mod slash;
pub mod stack;
pub mod tex;
pub mod vim;
pub mod sub;
pub mod threads;
pub mod transcript;
pub mod terminal_link;
pub mod tmux;
pub mod types;

pub use session::*;

pub(crate) fn data_dir() -> std::path::PathBuf {
    use std::path::PathBuf;
    let data = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    data.join("mallee")
}

static CLI: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Only the CLI can put itself on an agent's PATH. Resolve it before an upgrade replaces it.
/// On Linux a later current_exe() would name an unlaunchable "… (deleted)".
pub fn init_cli() {
    if let Ok(path) = std::env::current_exe() { let _ = CLI.set(path); }
}

pub fn executable() -> std::io::Result<std::path::PathBuf> {
    CLI.get().cloned().map_or_else(std::env::current_exe, Ok)
}

/// Bytes as lowercase hex: names of files and sessions made from a hash.
pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
