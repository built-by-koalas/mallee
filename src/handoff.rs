//! Handing a conversation to another agent, as mallee's own: no
//! agent loads another's conversation, so it is written out as markdown
//! (what was said, and each thing done in a line) in the repository's git
//! folder, and the other agent is told to read it and go on.
//!
//! What a handoff loses: what the agent thought, and what its tools gave
//! back; the other agent reads the files and runs things again for that.

use std::borrow::Cow;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use crate::types::Turn;

/// How much of a conversation goes over whole; past it, the first thing
/// asked and the latest turns, as many as fit, and a full copy beside it.
const BUDGET: usize = 60_000;
/// A message longer than this is cut, saying by how much.
const MESSAGE: usize = 6_000;

fn cut(text: &str) -> Cow<'_, str> {
    let n = text.chars().count();
    if n <= MESSAGE {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(format!("{}\n\n[… {} more characters left out]", text.chars().take(MESSAGE).collect::<String>(), n - MESSAGE))
    }
}

fn written(agent: &str, t: &Turn) -> String {
    match t.kind.as_str() {
        "asked" => format!("\n### You\n\n{}\n", cut(&t.text)),
        "said" => format!("\n### {agent}\n\n{}\n", cut(&t.text)),
        "tool" | "did" => format!("- {}{}\n", t.text, if t.status == "error" { " (it failed)" } else { "" }),
        "question" => format!("\n{agent} asked: {} ({})\n", t.text, t.options.join(" / ")),
        "answer" => format!("You chose: {}\n", t.text),
        "commit" => format!("- committed {}\n", t.text),
        _ => String::new(),
    }
}

/// Keep the short handoff in memory. On overflow, stream the full copy and count the tail once.
fn body(from: &str, turns: &[Turn], head: &str, full_file: &Path) -> std::io::Result<String> {
    let said: Vec<_> = turns.iter().filter(|t| t.kind != "thought" && t.kind != "switch").collect();
    let mut text = String::new();
    for (i, turn) in said.iter().enumerate() {
        text += &written(from, turn);
        if text.len() <= BUDGET {
            continue;
        }
        let mut full = BufWriter::with_capacity(BUDGET, std::fs::File::create(full_file)?);
        write!(full, "{head}{text}")?;
        for turn in &said[i + 1..] {
            full.write_all(written(from, turn).as_bytes())?;
        }
        full.flush()?;

        let first = said.iter().position(|t| t.kind == "asked").map_or(0, |i| i + 1);
        text.clear();
        text.extend(said[..first].iter().map(|t| written(from, t)));
        let mut tail = Vec::new();
        let mut used = text.len();
        for turn in said[first..].iter().rev() {
            let row = written(from, turn);
            used += row.len();
            if used >= BUDGET { break }
            tail.push(row);
        }
        let left = said.len() - first - tail.len();
        text += &format!("\n[… {left} turns left out here: every turn is in {}]\n", full_file.display());
        text.extend(tail.into_iter().rev());
        break;
    }
    Ok(text)
}

/// The handoff of a conversation, written into `dir`: the file, and the
/// message that tells the other agent to read it.
pub fn write(dir: &Path, from: &str, id: &str, cwd: &str, turns: &[Turn]) -> Result<(PathBuf, String), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = format!("{from}-{}", if id.is_empty() { "new" } else { id });
    let file = dir.join(format!("{name}.md"));
    let full_file = dir.join(format!("{name}-full.md"));
    let head = format!(
        "# A conversation with {from}, handed over\n\nHad in {cwd}, written out by mallee because you cannot load {from}'s own. \
         What it thought and what its tools gave back are not in it: read the files and run things again for that.\n"
    );
    let body = body(from, turns, &head, &full_file).map_err(|e| format!("{}: {e}", full_file.display()))?;
    std::fs::write(&file, format!("{head}{body}")).map_err(|e| format!("{}: {e}", file.display()))?;
    let told = format!(
        "Read {} first: it is my conversation so far with {from} in this folder, written out by mallee because you cannot load {from}'s own. \
         Go on from it as if it had been with you, and do not do again what it says is done.",
        file.display()
    );
    Ok((file, told))
}

/// A recap put at the top of a handoff, over the conversation it sums up.
pub fn add_recap(file: &Path, recap: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let at = text.find("run things again for that.\n").map_or(0, |i| i + "run things again for that.\n".len());
    let (head, rest) = text.split_at(at);
    std::fs::write(file, format!("{head}\n## Recap\n\n{recap}\n\n## The conversation\n{rest}")).map_err(|e| format!("{}: {e}", file.display()))
}

/// Between the handoff's words and what the person says with them.
pub const SAID: &str = "\n\nWhat I say now:\n\n";

/// Where a repository keeps mallee's handoffs: its git folder's mallee/handoffs;
/// a folder outside git, mallee's own config, under the folder's path.
pub fn dir(root: &str) -> PathBuf {
    let common = std::process::Command::new("git")
        .args(["-C", root, "rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());
    match common {
        Some(c) => PathBuf::from(c).join("mallee").join("handoffs"),
        None => crate::config_file("handoffs").join(root.trim_start_matches('/').replace('/', "%")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recap_goes_over_the_conversation() {
        let dir = std::env::temp_dir().join(format!("mallee-recap-{}", std::process::id()));
        let turns = vec![Turn { kind: "asked".into(), text: "fix it".into(), ..Default::default() }];
        let (file, _) = write(&dir, "claude", "c1", "/w", &turns).unwrap();
        add_recap(&file, "Goal: fix it.").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let (recap, convo, asked) = (text.find("## Recap").unwrap(), text.find("## The conversation").unwrap(), text.find("fix it\n").unwrap());
        assert!(text.find("handed over").unwrap() < recap && recap < convo && convo < asked);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn long_handoff_keeps_the_first_ask_and_recent_turns_and_writes_every_turn_once() {
        let dir = tempfile::tempdir().unwrap();
        let full = dir.path().join("full.md");
        let turn = |kind: &str, text: &str| Turn { kind: kind.into(), text: text.into(), ..Default::default() };
        let mut turns = vec![turn("asked", "start"), turn("thought", "private"), turn("tool", &"x".repeat(BUDGET - 19))];
        let exact = body("pi", &turns, "head", &full).unwrap();
        assert_eq!(exact.len(), BUDGET);
        assert!(!full.exists());
        turns.push(turn("said", "last 🦀"));
        let short = body("pi", &turns, "head", &full).unwrap();
        assert_eq!(short, format!("\n### You\n\nstart\n\n[… 1 turns left out here: every turn is in {}]\n\n### pi\n\nlast 🦀\n", full.display()));
        assert_eq!(std::fs::read_to_string(&full).unwrap(), format!("head{exact}\n### pi\n\nlast 🦀\n"));
        assert!(body("pi", &turns, "head", dir.path()).is_err());
    }

    #[test]
    fn written_out_and_told() {
        let t = |kind: &str, text: &str| Turn { kind: kind.into(), text: text.into(), ..Default::default() };
        let turns = vec![t("asked", "fix it"), t("thought", "hm"), t("tool", "Read a.txt"), t("said", "done")];
        let dir = std::env::temp_dir().join(format!("mallee-handoff-test-{}", std::process::id()));
        let (file, told) = write(&dir, "claude", "c1", "/w", &turns).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("### You\n\nfix it") && text.contains("- Read a.txt") && text.contains("### claude\n\ndone"));
        assert!(!text.contains("hm"), "thinking is not handed over");
        assert!(told.starts_with(&format!("Read {}", file.display())));
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The message mallee types into an agent a conversation was handed to.
pub fn is_handoff(text: &str) -> bool {
    text.starts_with("Read ") && text.contains("/mallee/handoffs/")
}
