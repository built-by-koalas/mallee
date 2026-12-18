//! The commands: list, search, show and of, in words or as JSON (--json) for what is not Rust.

use crate::thread::{all, begun, find, id_of, of, search_limited};
use crate::{self as readers, Conversation, Turn};
use serde_json::json;

/// println!, but a closed pipe (… list | head) ends quietly instead of panicking.
macro_rules! say {
    ($($a:tt)*) => {{
        use std::io::Write;
        if writeln!(std::io::stdout(), $($a)*).is_err() {
            std::process::exit(0);
        }
    }};
}

/// The commands' help, under the name they are run by.
pub fn help(name: &str) -> String {
    format!("\
{name} list [--agent a] [--json]        this repository's threads, every agent's, newest first
{name} search <words…> [--json]         the turns that say them, in every thread
{name} show <id> [--last n] [--after n] [--agent a] [--follow] [--json]
                                        a thread whole, its last n turns, or those after turn n;
                                        --follow: then each turn new or changed as it is written
                                        (with --json, a turn's JSON a line)
{name} of <pid> <agent> [--json]        the thread an agent running here (its process) has open

--in <folder> (any number): those folders' threads instead of this repository's worktrees'.
--under <root>: those of root, and of each folder named root.<name> or within it, removed ones too.
A thread's id is the start of its agent's session id (any unique start of it works).
--json: JSON on stdout, what went wrong on stderr.")
}

pub fn ago(at: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let s = (now - at).max(0);
    match s {
        ..60 => "now".into(),
        60..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

pub fn head_json(c: &Conversation) -> serde_json::Value {
    let mut j = json!({"id": id_of(c), "session": c.id, "agent": c.agent, "model": c.model, "cwd": c.cwd, "started": begun(c), "active": c.active, "turns": c.turns, "asked": c.asked, "said": c.said, "file": c.file});
    // as mallee gives it: left out for the agent's usual account
    if !c.account.is_empty() {
        j["account"] = json!(c.account);
    }
    j
}

/// A turn as JSON: n, kind, at and text, and of the rest what it has.
pub fn turn_json(t: &Turn) -> serde_json::Value {
    let mut j = serde_json::to_value(t).unwrap_or_default();
    if let Some(m) = j.as_object_mut() {
        let empty = |v: &serde_json::Value| v.is_null() || v == "" || v == 0 || v.as_array().is_some_and(Vec::is_empty);
        m.retain(|k, v| matches!(k.as_str(), "n" | "kind" | "at" | "text") || !empty(v));
    }
    j
}

// Serialize one projected turn at a time. A transcript can be hundreds of megabytes.
struct Rows<'a>(&'a [Turn]);

impl serde::Serialize for Rows<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(turn_json))
    }
}

#[derive(serde::Serialize)]
struct Shown<'a> {
    #[serde(flatten)]
    head: serde_json::Value,
    turns: Rows<'a>,
}

#[derive(serde::Serialize)]
struct Found<'a> {
    #[serde(flatten)]
    head: serde_json::Value,
    matches: Rows<'a>,
}

fn print(value: impl serde::Serialize) {
    use std::io::Write;
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    if serde_json::to_writer_pretty(&mut out, &value).is_err() || writeln!(out).and_then(|_| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn selected(turns: &[Turn], after: u64, last: Option<usize>) -> &[Turn] {
    let start = turns.partition_point(|t| t.n <= after);
    &turns[start.max(turns.len().saturating_sub(last.unwrap_or(usize::MAX)))..]
}

/// A turn as `show` and `search` print it: who, then the words.
pub fn said(t: &Turn) -> String {
    let who = match t.kind.as_str() {
        "asked" => "❯",
        "said" => "●",
        "tool" => "▸",
        "thought" => "∴",
        k => k,
    };
    format!("{who} {}", t.text.trim())
}

/// The commands, as `mallee-threads` runs them and others (mallee thread) take them up: `name` is what
/// their messages call the command.
pub fn run(name: &str, rest: &[String]) -> Result<(), String> {
    let as_json = rest.iter().any(|a| a == "--json");
    let mut args: Vec<String> = rest.iter().filter(|a| *a != "--json").cloned().collect();
    let flag = |args: &mut Vec<String>, name: &str| -> Option<String> {
        let i = args.iter().position(|a| a == name)?;
        let v = args.get(i + 1).cloned();
        args.drain(i..(i + 2).min(args.len()));
        v
    };
    // --in <folder>, as often as wanted: these folders' threads, not this repository's worktrees'
    let mut folders = Vec::new();
    while let Some(f) = flag(&mut args, "--in") {
        folders.push(f);
    }
    // --under <root>: its folders and those named <root>.<name> (mallee's worktrees, removed ones too)
    if let Some(root) = flag(&mut args, "--under") {
        folders = crate::thread::under(&root, &folders);
    }
    let all = || if folders.is_empty() { all() } else { readers::list_all(&folders) };
    let Some(cmd) = args.first().cloned() else { return Err(help(name)) };
    args.remove(0);
    match cmd.as_str() {
        "list" => {
            let agent = flag(&mut args, "--agent");
            let threads: Vec<Conversation> = all().into_iter().filter(|c| agent.as_deref().is_none_or(|a| a == c.agent)).collect();
            if as_json {
                print(threads.iter().map(head_json).collect::<Vec<_>>());
            } else if threads.is_empty() {
                say!("no threads here yet");
            } else {
                for c in &threads {
                    say!("{:<9} {:<8} {:>4}  {:<60}  {}", id_of(c), c.agent, ago(c.active), readers::one_line(&c.asked).chars().take(60).collect::<String>(), readers::one_line(&c.said).chars().take(50).collect::<String>());
                }
            }
        }
        "search" => {
            if args.is_empty() {
                return Err(format!("{name} search <words…>"));
            }
            let threads = all();
            let found = search_limited(&threads, &args, usize::MAX);
            if as_json {
                print(found.iter().map(|(c, m)| Found { head: head_json(c), matches: Rows(m) }).collect::<Vec<_>>());
            } else if found.is_empty() {
                say!("no thread says that");
            } else {
                for (c, m) in &found {
                    say!("{} {} {}  {}", id_of(c), c.agent, ago(c.active), readers::one_line(&c.asked).chars().take(70).collect::<String>());
                    for t in m.iter().take(3) {
                        say!("    {}", readers::one_line(&said(t)).chars().take(110).collect::<String>());
                    }
                    if m.len() > 3 {
                        say!("    … {} more: {name} show {}", m.len() - 3, id_of(c));
                    }
                }
            }
        }
        "show" => {
            let last = flag(&mut args, "--last").and_then(|n| n.parse::<usize>().ok());
            // only the turns after turn n: what a reader that has those asks for next
            let after = flag(&mut args, "--after").and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
            let agent = flag(&mut args, "--agent");
            let follow = args.iter().position(|a| a == "--follow").map(|i| args.remove(i)).is_some();
            let id = args.first().ok_or(format!("{name} show <id>"))?;
            // of one agent's, only its are listed to find it
            let threads = match &agent {
                Some(a) => readers::list(a, &if folders.is_empty() { crate::thread::folders() } else { folders.clone() }),
                None => all(),
            };
            let c = find(&threads, id)?;
            let mut reader = readers::Follower::new(c.clone());
            if follow {
                return follow_on(reader, after, last, as_json, c.agent == "opencode");
            }
            let turns = reader.changes();
            drop(reader);
            // how full its context is (the last reply's tokens, in and out) and what it has cost,
            // where its agent says
            let used = turns.iter().rev().find_map(|t| t.usage.as_ref()).map_or(0, |u| u.input + u.cache_read + u.cache_write + u.out);
            let cost: f64 = turns.iter().filter_map(|t| t.usage.as_ref()).map(|u| u.cost).sum();
            let turns = selected(&turns, after, last);
            if as_json {
                let mut head = head_json(c);
                head.as_object_mut().unwrap().shift_remove("turns");
                head["context"] = json!(used);
                head["cost"] = json!(cost);
                print(Shown { head, turns: Rows(turns) });
            } else {
                say!("{} {} {}, in {}\n", id_of(c), c.agent, c.model, c.cwd);
                for t in turns.iter().filter(|t| !t.text.is_empty()) {
                    say!("{}\n", said(t));
                }
            }
        }
        "of" => {
            let (Some(pid), Some(agent)) = (args.first(), args.get(1)) else { return Err(format!("{name} of <pid> <agent>")) };
            let here = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            let threads = all();
            let c = of(&threads, pid, agent, &here).ok_or_else(|| format!("{name}: no thread of {agent} here yet"))?;
            if as_json {
                print(head_json(c));
            } else {
                say!("{}", id_of(c));
            }
        }
        _ => return Err(help(name)),
    }
    Ok(())
}

/// Apply --after and --last to the initial view. Later edits can refer to any earlier turn.
fn follow_on(mut reader: readers::Follower, after: u64, last: Option<usize>, as_json: bool, database: bool) -> Result<(), String> {
    use std::hash::{BuildHasher, RandomState};
    let hasher = RandomState::new();
    let mut printed = std::collections::HashMap::new();
    let mut first = true;
    loop {
        let changes = reader.changes();
        let skip = if first { changes.len() - selected(&changes, after, last).len() } else { 0 };
        first = false;
        for (i, t) in changes.iter().enumerate() {
            if as_json {
                if i >= skip {
                    say!("{}", turn_json(t));
                }
            } else if !t.text.is_empty() {
                // A tool result or a token count can change without changing its printed line.
                let key = hasher.hash_one((&t.kind, t.text.trim()));
                if printed.insert(t.n, key) != Some(key) && i >= skip {
                    say!("{}", said(t));
                }
            }
        }
        drop(changes);
        std::thread::sleep(std::time::Duration::from_millis(if database { 2000 } else { 300 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_turns_keep_their_projection_and_range() {
        let turns: Vec<_> = (1..=4).map(|n| Turn { n, kind: "said".into(), text: format!("reply {n}"), ..Default::default() }).collect();
        let head = json!({"id":"one","context":123});
        let last = selected(&turns, 1, Some(2));
        let value = serde_json::to_value(Shown { head: head.clone(), turns: Rows(last) }).unwrap();
        assert_eq!(value, json!({"id":"one","context":123,"turns":[turn_json(&turns[2]),turn_json(&turns[3])]}));
        let hits = Found { head, matches: Rows(selected(&turns, 3, None)) };
        assert_eq!(serde_json::to_value(hits).unwrap()["matches"], json!([turn_json(&turns[3])]));
        assert!(selected(&turns, 0, Some(0)).is_empty());
        assert!(selected(&turns, 9, None).is_empty());
    }
}
