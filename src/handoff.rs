//! Handing a conversation to another agent, as mallee's own: no
//! agent loads another's conversation, so it is written out as markdown
//! (what was said, and each thing done in a line) in the repository's git
//! folder, and the other agent is told to read it and go on.
//!
//! What a handoff loses: what the agent thought, and what its tools gave
//! back; the other agent reads the files and runs things again for that.

use std::borrow::Cow;
use std::io::{BufWriter, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::types::Turn;

/// How much of a conversation goes over whole; past it, the first thing
/// asked and the latest turns, as many as fit, and a full copy beside it.
const BUDGET: usize = 60_000;
/// A message longer than this is cut, saying by how much.
const MESSAGE: usize = 6_000;

/// A fresh thread gets this message alone. Never copy tool output or link a transcript.
pub(crate) fn brief(turns: &[Turn]) -> Option<String> {
    use crate::readers::{one_line, title};
    let mut requests = turns.iter().filter(|t| t.kind == "asked" && !t.text.trim().is_empty());
    use crate::context::original;
    let first = requests.next()?;
    let goal = original(&first.text);
    let goal = goal.strip_prefix("Goal: ").and_then(|s| s.split_once("\nProgress: ")).map_or(goal, |(goal, _)| goal);
    let latest = requests.next_back();
    let reply = turns.iter().rev().find(|t| t.kind == "said" && !t.text.trim().is_empty());
    let progress = reply.map_or("No progress reported.".into(), |t| one_line(&t.text));
    let mut commits = Vec::new();
    for t in turns.iter().rev().filter(|t| t.kind == "commit" && !t.hash.is_empty()) {
        if !commits.contains(&t.hash) { commits.push(t.hash.clone()); }
        if commits.len() == 8 { break; }
    }
    commits.reverse();
    let hashes = if commits.is_empty() { "None recorded".into() } else { commits.join(" ") };
    let pending = reply.and_then(|t| t.text.lines().rev().find(|line| {
        let line = line.to_ascii_lowercase();
        ["next", "remaining", "todo", "blocked", "failed", "outstanding", "still need"].iter().any(|s| line.contains(s))
    }));
    let mut text = format!("Goal: {}\nProgress: {progress}\nRecent commits: {hashes}", title(goal));
    if let Some(t) = latest { text.push_str(&format!("\nLatest request: {}", title(original(&t.text)))); }
    text.push_str("\nOutstanding: ");
    text.push_str(&pending.map(one_line).unwrap_or_else(|| "Verify what remains against the request and current files.".into()));
    Some(text)
}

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
        "tool" | "did" if t.status == "rejected" => format!("- {}\n", crate::transcript::rejected_tool(t)),
        "tool" | "did" => format!("- {}{}\n", t.text, if t.status == "error" { " (it failed)" } else { "" }),
        "question" => format!("\n{agent} asked: {} ({})\n", t.text, t.options.join(" / ")),
        "answer" => format!("You chose: {}\n", t.text),
        "commit" => format!("- committed {}\n", t.text),
        _ => String::new(),
    }
}

/// A file for this person alone, put in place whole: it holds the conversation.
fn keep(file: &Path, write: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut out = BufWriter::with_capacity(BUDGET, tempfile::NamedTempFile::new_in(file.parent().ok_or(std::io::ErrorKind::NotFound)?)?);
    write(&mut out)?;
    out.into_inner().map_err(|e| e.into_error())?.persist(file).map_err(|e| e.error).map(drop)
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
        keep(full_file, |full| {
            write!(full, "{head}{text}")?;
            said[i + 1..].iter().try_for_each(|turn| full.write_all(written(from, turn).as_bytes()))
        })?;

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
    // (made by an earlier mallee, others can read it, and what is in it)
    std::fs::create_dir_all(dir).and_then(|()| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = format!("{from}-{}", if id.is_empty() { "new" } else { id });
    let file = dir.join(format!("{name}.md"));
    let full_file = dir.join(format!("{name}-full.md"));
    let head = format!(
        "# A conversation with {from}, handed over\n\nHad in {cwd}, written out by mallee because you cannot load {from}'s own. \
         What it thought and what its tools gave back are not in it: read the files and run things again for that.\n"
    );
    let body = body(from, turns, &head, &full_file).map_err(|e| format!("{}: {e}", full_file.display()))?;
    keep(&file, |out| write!(out, "{head}{body}")).map_err(|e| format!("{}: {e}", file.display()))?;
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
    keep(file, |out| write!(out, "{head}\n## Recap\n\n{recap}\n\n## The conversation\n{rest}")).map_err(|e| format!("{}: {e}", file.display()))
}

pub use mallee_threads::{SAID, said};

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

    fn claude_protocol_tools() -> Vec<Turn> {
        use serde_json::json;
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let call = |id: &str, command: &str| json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","name":"Bash","id":id,"input":{"command":command}}
        ]}});
        for row in [
            call("a", "printf stock"),
            json!({"type":"user","entrypoint":"mallee","toolDenialKind":"permission-rule","holdsPersonsWords":true,
                "permissionDecision":{"decision":"reject","source":"user_reject","reasonCode":"bashMiss:no-rule-match"},
                "toolUseResult":"Error: The user said no.",
                "message":{"content":[{"type":"tool_result","tool_use_id":"a","is_error":true,"content":"The user said no."}]}}),
            call("b", "false"),
            json!({"type":"user","permissionDecision":{"decision":"accept","source":"user_temporary"},
                "message":{"content":[{"type":"tool_result","tool_use_id":"b","is_error":true,"content":"Exit code 1"}]}}),
        ] {
            writeln!(file, "{row}").unwrap();
        }
        crate::readers::read(&crate::readers::Conversation { agent: "claude", file: file.path().into(), ..Default::default() })
    }

    #[test]
    fn a_protocol_refusal_and_a_failed_command_in_the_handoff() {
        let turns = claude_protocol_tools();
        let dir = tempfile::tempdir().unwrap();
        let (file, _) = write(dir.path(), "claude", "c", "/shop", &turns).unwrap();
        let text = std::fs::read_to_string(file).unwrap();
        assert!(text.ends_with("- Not run, the person refused it: printf stock\n- Ran false (it failed)\n"), "{text}");
        assert_eq!((turns[0].status.as_str(), turns[1].status.as_str()), ("rejected", "error"));
    }

    #[test]
    fn a_protocol_refusal_and_a_failed_command_in_the_recap() {
        assert_eq!(crate::recap::transcript("claude", &claude_protocol_tools()), "claude: Not run, the person refused it: printf stock\nclaude ran false (failed)\n");
    }

    #[test]
    fn a_rejected_edit_keeps_the_file_without_claiming_changes() {
        let t = Turn { kind: "tool".into(), text: "Edited cart.rs +1 −1".into(), file: "src/cart.rs".into(),
            status: "rejected".into(), refused_by_user: true, ..Turn::default() };
        assert_eq!(written("claude", &t), "- Edit refused by the person: cart.rs\n");
        assert_eq!(crate::recap::transcript("claude", &[t]), "claude: Edit refused by the person: cart.rs\n");
    }

    #[test]
    fn a_rejection_with_no_actor_names_no_person() {
        let mut t = Turn { kind: "tool".into(), text: "Ran pwd".into(), status: "rejected".into(), ..Turn::default() };
        assert_eq!(written("codex", &t), "- Not run: pwd\n");
        t.text = "You refused pwd".into();
        assert_eq!(crate::recap::transcript("codex", std::slice::from_ref(&t)), "codex: Not run: pwd\n");
        t.text = "Edited cart.rs +1 −1".into();
        t.file = "src/cart.rs".into();
        assert_eq!(written("claude", &t), "- Rejected edit: cart.rs\n");
        assert_eq!(crate::recap::transcript("claude", &[t]), "claude: Rejected edit: cart.rs\n");
    }

    #[test]
    fn fresh_brief_keeps_the_task_without_replaying_the_thread() {
        let turn = |kind: &str, text: &str| Turn { kind: kind.into(), text: text.into(), ..Default::default() };
        let turns = [
            turn("asked", &format!("Fix the till{}\n- \"old.rs\"", crate::context::SOURCES)), turn("said", "obsolete"), turn("tool", "internal output"),
            Turn { hash: "123abcd".into(), ..turn("commit", "") }, turn("asked", "Check receipts too"),
            turn("said", &format!("Tax fixed. {}\nNext: test cash payments", "x".repeat(5000))),
        ];
        let text = brief(&turns).unwrap();
        for kept in ["Fix the till", "Tax fixed", "123abcd", "Check receipts too", "Next: test cash payments"] {
            assert!(text.contains(kept), "{text}");
        }
        assert!(!text.contains("old.rs"));
        assert!(text.len() < 600 && !text.contains("obsolete") && !text.contains("internal output"));
        assert!(brief(&turns[1..3]).is_none());
    }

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
    fn a_handoff_is_for_this_person_alone_also_where_an_earlier_one_was_not() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("handoffs");
        std::fs::create_dir(&dir).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        for name in ["claude-c1.md", "claude-c1-full.md"] {
            std::fs::write(dir.join(name), "before").unwrap();
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let turns = vec![Turn { kind: "tool".into(), text: "x".repeat(BUDGET), ..Default::default() }];
        let (file, _) = write(&dir, "claude", "c1", "/w", &turns).unwrap();
        let written = mode(&file);
        add_recap(&file, "Goal: fix it.").unwrap();
        assert_eq!((mode(&dir), written, mode(&file), mode(&dir.join("claude-c1-full.md"))), (0o700, 0o600, 0o600, 0o600));
        assert!(std::fs::read_to_string(&file).unwrap().contains("Goal: fix it."));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "nothing is left beside them");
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
