//! mallee's core: one chat for every coding agent, with no screen of its own.
//!
//! The agent itself (claude, codex, pi, opencode, agy, grok) runs in a pane of whatever multiplexer
//! mallee is in. mallee reads its conversation from the agent's own transcript, types what is said into
//! its pane, reads what it asks off its screen, and hands the conversation to another agent. A session
//! (`session`) tells all of it as messages; the terminal app (mallee's binary) is one thing that shows
//! them, and any other can.

pub use mallee_threads as readers;
pub use mallee_review as review;
// starting and driving each agent (its line, / commands, screen read, claude headless) is mallee-driver's
pub use mallee_driver::{accounts, commands, headless, live};

#[cfg(test)]
mod no_tmux;
pub mod acts;
pub mod api;
pub mod apps;
pub mod artifacts;
pub mod agents;
pub mod alone;
pub mod asks;
pub mod attention;
pub mod board;
pub mod branch;
pub mod carry;
pub mod catalog;
pub mod compose;
pub mod drafts;
pub mod env;
pub mod factory;
pub mod files;
pub mod filetree;
pub mod halt;
pub mod handoff;
pub mod hc;
pub mod herdr;
pub mod hooks;
pub mod mcp;
pub mod icons;
pub mod impact;
pub mod job;
pub mod jobs;
pub mod keys;
pub mod key_cli;
pub mod tui;
mod koala;
mod ends;
mod find;
mod home;
pub use home::unnamed as pane_thread;
mod open;
mod phone_review;
mod names;
mod shut;
mod start;
pub mod kept;
pub mod look;
pub mod memory;
pub mod models;
pub mod used;
mod efficiency;
pub mod notes;
mod local_http;
pub mod notes_page;
pub mod notes_view;
pub mod serve;
pub mod wired;
pub mod web;
pub mod places;
pub mod plan;
pub mod popup;
pub mod mux;
pub mod offered;
pub mod patch;
pub mod queue;
pub mod storage;
pub mod recap;
pub mod relay;
pub mod review_parts;
pub mod session;
pub mod removal;
pub mod remote;
pub mod context;
pub mod delivery;
pub mod design;
pub mod show;
pub mod slash;
pub mod stack;
pub mod tab;
pub mod tex;
pub mod vim;
pub mod status_line;
pub mod sub;
pub mod switching;
pub mod threads;
pub mod transcript;
pub mod terminal;
pub mod terminal_link;
pub mod tmux;
pub mod types;
pub mod worktrees;

pub use session::*;

/// Whether `text` has every word of what is typed, in any case: how ⌃K, the palette and filters match.
pub fn fits(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

/// mallee's release version, shared by every app built on this crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The private root that holds notes and the relay store: `$XDG_DATA_HOME/mallee`, or under `~/.local/share`.
pub fn data_dir() -> std::path::PathBuf {
    use std::path::PathBuf;
    let data = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    data.join("mallee")
}

static CLI: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Only the CLI can put itself on an agent's PATH. Resolve it before an upgrade replaces it.
/// On Linux a later current_exe() would name an unlaunchable "… (deleted)".
pub fn init_cli() {
    // `mallee --version | head -1`: the reader is gone, and println! would panic. End quietly instead, as other
    // tools do. Not SIGPIPE's default: a child that closes its stdin early must not end mallee. Not on a
    // terminal, where the screen must be put back first.
    if !std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        let panic = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if info.payload_as_str().is_some_and(|s| s.starts_with("failed printing to stdout: Broken pipe")) { std::process::exit(141); }
            panic(info);
        }));
    }
    if let Ok(path) = std::env::current_exe() { let _ = CLI.set(path); }
}

/// Executable installations in PATH order, with aliases resolved once.
pub fn cli_paths() -> Vec<std::path::PathBuf> {
    use rustix::fs::{Access, access};
    let mut found = vec![];
    let Some(path) = std::env::var_os("PATH").filter(|p| !p.is_empty()) else { return found };
    for dir in std::env::split_paths(&path) {
        if let Ok(file) = dir.join("mallee").canonicalize()
            && file.is_file() && access(&file, Access::EXEC_OK).is_ok()
            && !found.contains(&file)
        {
            found.push(file);
        }
    }
    found
}

/// An embedded client must never launch itself to handle a CLI command.
pub fn executable() -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::MetadataExt;
    if let Some(exe) = CLI.get() { return Ok(exe.clone()); }
    let host = std::env::current_exe().and_then(std::fs::metadata)
        .map_err(|e| std::io::Error::new(e.kind(), format!("Cannot verify the mallee CLI against the running app: {e}")))?;
    cli_paths().into_iter().find(|p| {
        p.metadata().is_ok_and(|m| m.dev() != host.dev() || m.ino() != host.ino())
    }).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "Cannot find the mallee CLI on PATH"))
}

#[test]
fn every_typed_word_fits_in_any_case_and_order() {
    assert!(fits("ATOMIC sav", "Make saving atomic"));
    assert!(fits("  ", "anything"));
    assert!(!fits("save box", "Make saving atomic"));
}

#[test]
fn embedded_clients_resolve_the_cli_without_relaunching_themselves() {
    use std::{env, fs, os::unix::fs::{PermissionsExt, symlink}, path::Path, process::Command};
    let host = env::current_exe().unwrap();
    if let Some(expected) = env::var_os("MALLEE_TEST_EXPECT_CLI") {
        if expected.is_empty() {
            let error = executable().unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
            assert!(error.to_string().contains("mallee"));
        } else {
            assert_eq!(executable().unwrap(), Path::new(&expected));
        }
        init_cli();
        assert_eq!(executable().unwrap(), host);
        return;
    }
    // Isolate both PATH and the one-time CLI registration from the other tests.
    let temp = tempfile::tempdir().unwrap();
    let bin = temp.path().join("bin");
    fs::create_dir(&bin).unwrap();
    symlink(&host, temp.path().join("mallee")).unwrap();
    let cli = bin.join("mallee");
    fs::write(&cli, "#!/bin/sh\nexit 0\n").unwrap();
    let check = |expected: &Path| {
        let output = Command::new(&host)
            .args(["--exact", std::thread::current().name().unwrap()])
            .env("PATH", env::join_paths([temp.path(), &bin]).unwrap())
            .env("MALLEE_TEST_EXPECT_CLI", expected).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    };
    check(Path::new(""));
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    check(&cli.canonicalize().unwrap());
}

/// Bytes as lowercase hex: names of files and sessions made from a hash.
pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
