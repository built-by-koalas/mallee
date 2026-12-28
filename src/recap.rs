//! Recaps of a conversation, written by a small model through claude's CLI
//! (claude -p on haiku, no tools, nothing kept): for a handoff, for coming
//! back to a conversation, after a long turn, and on /recap. Where claude is
//! not there or does not answer in time there is no recap, and what used it
//! goes on without.

use std::io::{Seek, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::types::Turn;

/// What a recap is for: each asks for its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// for the agent taking the conversation over
    Handoff,
    /// for you, coming back to it
    Back,
    /// what the last turn did, in a line
    Turn,
    /// the whole of it, asked for
    Whole,
    /// a note to keep beside the work
    Note,
}

fn ask(kind: Kind) -> &'static str {
    match kind {
        Kind::Handoff => "You are writing a handoff for another coding agent that takes over this conversation in the same repository. \
            Write short markdown with these sections: Goal, Done, Open, Decisions, Files. Be specific: file names, commands, numbers, \
            what passed and what failed. Leave out what does not matter for going on. No preamble.",
        Kind::Back => "Recap this coding conversation for the person coming back to it, in at most four short lines: what it is about, \
            what is done, where it stands, what is next. The first line is a headline of under 70 characters. Plain text, no headings, \
            no preamble.",
        Kind::Turn => "In one sentence of under 80 characters, say what the agent did in its last turn of this conversation: what it \
            changed, what it ran, how it came out. Plain text, no preamble.",
        Kind::Note => "Write a note to keep beside this work, from this coding conversation, in markdown: a first line `# <title>` \
            of under 60 characters, then sections as the content needs (Context, Decisions, How it works, Open questions, Next). \
            Keep what will still matter in a month: decisions and why, names of files and commands. Leave out the back and forth. \
            No preamble.",
        Kind::Whole => "Recap the whole of this coding conversation in a few short lines: what it is about, what is done, what is open, \
            what comes next. The first line is a headline of under 70 characters. Plain text, no headings, no preamble.",
    }
}

/// How much of a conversation a recap reads: its end, where it stands.
const READS: usize = 40_000;

/// A conversation as lines to recap: what you said, what the agent said, what it did in a line each.
pub fn transcript(agent: &str, turns: &[Turn]) -> String {
    excerpt(agent, turns.iter())
}

pub(crate) fn excerpt<'a>(agent: &str, turns: impl DoubleEndedIterator<Item = &'a Turn>) -> String {
    let mut lines = Vec::new();
    let mut left = READS;
    for t in turns.rev() {
        // Even a single pasted message can be much larger than the whole recap prompt.
        let text = &t.text[t.text.floor_char_boundary(t.text.len().saturating_sub(left + 4))..];
        let line = match t.kind.as_str() {
            "asked" => format!("you: {}\n", text),
            "said" => format!("{agent}: {}\n", text),
            "tool" | "did" if t.status == "rejected" => format!("{agent}: {}\n", crate::transcript::rejected_tool(t)),
            "tool" | "did" => {
                // its verb said in the line (Read a.go: read a.go), the rest as it is: paths keep their case
                let mut c = text.chars();
                let low: String = c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default();
                format!("{agent} {low}{}\n", if t.status == "error" { " (failed)" } else { "" })
            }
            "question" => format!("{agent} asked: {}\n", text),
            "answer" => format!("you answered: {}\n", text),
            _ => continue,
        };
        if line.len() > left {
            let at = line.ceil_char_boundary(line.len() - left);
            lines.push(format!("[… earlier turns left out]\n{}", &line[at..]));
            break;
        }
        left -= line.len();
        lines.push(line);
    }
    lines.into_iter().rev().collect()
}

/// Said of every recap: who is who in it.
const VOICE: &str = " Speak of the agent by its name in the third person (it read, it changed), never as I, and of the person as you.";

/// A recap of `turns`, or None (no claude, no answer within a minute, nothing to recap).
pub fn write(kind: Kind, agent: &str, turns: &[Turn]) -> Option<String> {
    write_text(kind, transcript(agent, turns))
}

pub(crate) fn write_text(kind: Kind, text: String) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    let model = crate::models::may_start("claude", "haiku", false).ok()?.model;
    claude_says(&text, &model, &["--", &format!("{}{VOICE}", ask(kind))], Duration::from_secs(60)).ok().filter(|said| !said.is_empty())
}

/// What claude says to `input`, with no tools, in time. A conversation goes there and never among its arguments, which every
/// program on this computer can read.
pub(crate) fn claude_says(input: &str, model: &str, more: &[&str], within: Duration) -> Result<String, String> {
    let failed = |e: std::io::Error| e.to_string();
    // (a file with no name, this person's alone. Not a pipe: nobody has to write while it is read)
    let mut file = tempfile::tempfile().map_err(failed)?;
    file.write_all(input.as_bytes()).and_then(|()| file.rewind()).map_err(failed)?;
    // mallee's hooks speak to the tmux pane they run in: this claude has none.
    // Run outside the repository, so it is not counted among its conversations.
    let mut child = Command::new("claude")
        .args(["-p", "--model", model, "--no-session-persistence", "--tools", ""])
        .args(more)
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .current_dir(std::env::temp_dir())
        .stdin(file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Err(e) => return Err(failed(e)),
            Ok(None) if began.elapsed() > within => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("no answer in {} s", within.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    let out = child.wait_with_output().map_err(failed)?;
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_string();
    if out.status.success() { Ok(said(&out.stdout)) } else { Err([said(&out.stderr), said(&out.stdout)].into_iter().find(|s| !s.is_empty()).unwrap_or_else(|| out.status.to_string())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recap_keeps_the_exact_utf8_suffix() {
        let turns = [
            Turn { kind: "asked".into(), text: "before".into(), ..Turn::default() },
            Turn { kind: "said".into(), text: "🐨".repeat(20_000), ..Turn::default() },
            Turn { kind: "thought".into(), text: "ignored".into(), ..Turn::default() },
            Turn { kind: "tool".into(), text: "Read MyFile".into(), status: "error".into(), ..Turn::default() },
        ];
        let full = format!("you: before\npi: {}\npi read MyFile (failed)\n", turns[1].text);
        let start = full.ceil_char_boundary(full.len() - READS);
        assert_eq!(transcript("pi", &turns), format!("[… earlier turns left out]\n{}", &full[start..]));
        let exact = Turn { kind: "asked".into(), text: "x".repeat(READS - 6), ..Turn::default() };
        assert_eq!(transcript("pi", &[exact]).len(), READS);
    }

    #[test]
    fn a_transcript_is_what_was_said_and_done() {
        let t = |kind: &str, text: &str| Turn { kind: kind.into(), text: text.into(), ..Default::default() };
        let turns = [t("asked", "fix it"), t("thought", "hm"), t("tool", "Edited Retry.go +1 −1"), t("said", "Fixed.")];
        assert_eq!(transcript("claude", &turns), "you: fix it\nclaude edited Retry.go +1 −1\nclaude: Fixed.\n");
    }
}
