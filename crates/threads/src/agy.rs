//! agy (the Antigravity CLI): ~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/
//! transcript_full.jsonl, a step a line, written as it goes; an agy before
//! that file has only transcript.jsonl, which cuts long fields short and has
//! each argument of a tool as JSON in a string. Neither says the folder it
//! was had in: folders() does, from agy's own history and caches.
//!
//! A step is what you sent (USER_INPUT from USER_EXPLICIT), a reply with its
//! thinking, the tools it calls and what it took (PLANNER_RESPONSE), or what
//! a tool gave back (any other step from MODEL), which is told from the
//! others by its place alone: the call that is the i-th of the reply at step
//! s is answered at step s+1+i.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

use super::{Conversation, Ctx, Turn, Usage, file_head, home, jsonl, mtime, tool_turn};

fn base() -> PathBuf {
    home().join(".gemini").join("antigravity-cli")
}

/// The conversation an agy process says it has open, by the files it holds: see held(). None before
/// its first message. Old lock files survive exit, and even a whole exchange can be identical across
/// two panes, so neither says whose a conversation is.
pub(crate) fn session(pid: &str) -> Option<String> {
    let mut ids = open_in(pid)?;
    if ids.len() == 1 { ids.pop() } else { None }
}

/// Every conversation an agy process has open, by the same files; None where they can't be read.
pub(crate) fn open_in(pid: &str) -> Option<Vec<String>> {
    let pid = pid.parse::<u32>().ok()?;
    if pid == 0 { return None; }
    #[cfg(target_os = "macos")]
    let files = {
        use std::os::unix::ffi::OsStrExt;
        let out = std::process::Command::new("/usr/sbin/lsof")
            .args(["-nP", "-a", "-p", &pid.to_string(), "-Fn0"]).output().ok()?;
        // (its own program at least is open)
        if out.stdout.is_empty() { return None; }
        out.stdout.split(|b| *b == 0).filter_map(|f| f.strip_prefix(b"n"))
            .map(|name| PathBuf::from(std::ffi::OsStr::from_bytes(name))).collect::<Vec<_>>()
    };
    #[cfg(not(target_os = "macos"))]
    let files = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?.flatten()
        .filter_map(|e| std::fs::read_link(e.path()).ok());
    // the files are said by their real paths; a home can be a link
    let base = base();
    Some(held(&base.canonicalize().unwrap_or(base), files))
}

/// The conversations these open files are of, one but for a moment: its presence lock, which agy moves to the new one at
/// /clear; with no lock (one resumed takes it only once it is spoken to; macOS) the one whose folder
/// is watched.
fn held(base: &Path, files: impl IntoIterator<Item = PathBuf>) -> Vec<String> {
    let (presence, brain) = (base.join("presence"), base.join("brain"));
    let (mut locks, mut watched) = (Vec::new(), Vec::new());
    for p in files {
        let into = if p.parent() == Some(&presence) && p.extension().is_some_and(|x| x == "lock") { &mut locks }
            else if p.parent() == Some(&brain) { &mut watched }
            else { continue };
        into.extend(p.file_stem().and_then(|s| s.to_str()).map(str::to_string));
    }
    let mut ids = if locks.is_empty() { watched } else { locks };
    ids.sort();
    ids.dedup();
    ids
}

/// A conversation's transcript, the full one where there is one.
fn transcript(id: &str) -> Option<PathBuf> {
    let logs = base().join("brain").join(id).join(".system_generated").join("logs");
    ["transcript_full.jsonl", "transcript.jsonl"].into_iter().map(|n| logs.join(n)).find(|p| p.exists())
}

/// Every conversation's transcript.
pub(crate) fn transcripts() -> Vec<PathBuf> {
    std::fs::read_dir(base().join("brain")).into_iter().flatten().flatten().filter_map(|d| transcript(&d.file_name().to_string_lossy())).collect()
}

/// The conversation a transcript is of, and its folder.
pub(crate) fn whose(transcript: &Path) -> (String, String) {
    let id = transcript.ancestors().nth(3).and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let cwd = folders().remove(&id).unwrap_or_default().cwd;
    (id, cwd)
}

const FOLDERS_READ: [&str; 3] = ["history.jsonl", "cache/last_conversations.json", "cache/conversation_metadata.json"];

#[derive(Clone, Default)]
struct Session {
    cwd: String,
    title: String,
}

static FOLDERS: Mutex<Option<(Vec<i64>, HashMap<String, Session>)>> = Mutex::new(None);

/// The folder each conversation was made in, by its id; read again only once
/// one of the files it is read from has been written since.
fn folders() -> HashMap<String, Session> {
    let home = base();
    let stamp: Vec<i64> = FOLDERS_READ.iter().flat_map(|n| {
        let p = home.join(n);
        [mtime(&p), std::fs::metadata(&p).map_or(-1, |m| m.len() as i64)]
    }).collect();
    let mut kept = FOLDERS.lock().unwrap();
    if let Some((was, folders)) = kept.as_ref()
        && *was == stamp {
            return folders.clone();
        }
    let folders = folders_in(&home);
    *kept = Some((stamp, folders.clone()));
    folders
}

/// As agy keeps them: history.jsonl, a line for each thing typed with the
/// folder and, since it has, the conversation; cache/last_conversations.json,
/// the one last begun in each folder; cache/conversation_metadata.json, each
/// it listed when it last started, with its folders as file URIs, the first
/// its own.
fn folders_in(home: &Path) -> HashMap<String, Session> {
    let mut folders = HashMap::new();
    let read = |n: &str| std::fs::read_to_string(home.join(n)).unwrap_or_default();
    for l in read(FOLDERS_READ[0]).lines() {
        let typed: Value = serde_json::from_str(l).unwrap_or_default();
        if let (Some(id), Some(ws)) = (typed["conversationId"].as_str(), typed["workspace"].as_str())
            && !id.is_empty() && !ws.is_empty() {
                folders.insert(id.to_string(), Session { cwd: ws.into(), ..Default::default() });
            }
    }
    let last: Value = serde_json::from_str(&read(FOLDERS_READ[1])).unwrap_or_default();
    for (folder, id) in last.as_object().into_iter().flatten() {
        if let Some(id) = id.as_str() {
            folders.insert(id.to_string(), Session { cwd: folder.clone(), ..Default::default() });
        }
    }
    let listed: Value = serde_json::from_str(&read(FOLDERS_READ[2])).unwrap_or_default();
    for (id, one) in listed["conversations"].as_object().into_iter().flatten() {
        let uri = one["summary"]["WorkspaceURIs"][0].as_str().unwrap_or("");
        if let Some(path) = uri.strip_prefix("file://").map(unescape).filter(|p| !p.is_empty()) {
            folders.entry(id.clone()).or_default().cwd = path;
        }
        if let Some(entry) = folders.get_mut(id) {
            entry.title = one["summary"]["Title"].as_str().unwrap_or_default().into();
        }
    }
    folders
}

/// A URI's path as it is: each %XX the byte it stands for.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What you sent: agy puts it between <USER_REQUEST> and </USER_REQUEST>,
/// and what it adds (the time, a setting changed) after them.
fn request(content: &str) -> String {
    let r = content.strip_prefix("<USER_REQUEST>\n").unwrap_or(content);
    let r = r.rfind("\n</USER_REQUEST>").map_or(r, |end| &r[..end]);
    r.trim().to_string()
}

/// Whether a command failed, as agy says before its output, after when it
/// was begun and done; None of any other tool's, which says nothing of it.
fn status(content: &str) -> Option<bool> {
    for l in content.split('\n') {
        let said = ["Created At", "Completed At", "The tool's output was truncated"].iter().any(|p| l.starts_with(p));
        if said || l.trim_matches([' ', '\t']).is_empty() {
            continue;
        }
        let l = l.trim_start_matches([' ', '\t']);
        if l.starts_with("The command completed successfully") {
            return Some(false);
        }
        let code = l.strip_prefix("Command exited with code ")?;
        let n: String = code.chars().enumerate().take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && *c == '-')).map(|(_, c)| c).collect();
        return n.parse::<i64>().ok().map(|n| n != 0);
    }
    None
}

/// An argument as it was handed: one transcript.jsonl wrote as JSON in a
/// string is read as the value it holds, where that is a quoted string.
fn arg(args: &Value, key: &str) -> Value {
    let v = args.as_object().and_then(|o| o.iter().find(|(k, _)| k.eq_ignore_ascii_case(key))).map(|(_, v)| v.clone()).unwrap_or_default();
    match v.as_str() {
        Some(held) if held.starts_with('"') => serde_json::from_str(held).unwrap_or(v),
        _ => v,
    }
}

/// A call in a line, by the name mallee says the same thing under.
fn call(c: &Value, at: &str) -> Turn {
    let args = &c["args"];
    let s = |k: &str| arg(args, k).as_str().unwrap_or("").to_string();
    let or = |a: String, b: String| if a.is_empty() { b } else { a };
    let file = or(or(s("AbsolutePath"), s("Path")), s("TargetFile"));
    match c["name"].as_str().unwrap_or("") {
        "run_command" => tool_turn("bash", &json!({ "command": s("CommandLine"), "workdir": s("Cwd") }), at),
        "view_file" | "read_file" => tool_turn("read", &json!({ "path": file }), at),
        "write_to_file" | "write_file" => {
            let content = or(s("CodeContent"), s("Content"));
            let mut t = tool_turn("write", &json!({ "path": file, "content": content }), at);
            // one it asks the person's word on is its plan; its to-do list and its account of what it did are not
            let mut about = arg(args, "ArtifactMetadata");
            if let Some(text) = about.as_str() { about = serde_json::from_str(text).unwrap_or_default(); }
            let asks = arg(&about, "RequestFeedback");
            let listed = matches!(t.file.rsplit('/').next(), Some("task.md" | "walkthrough.md"));
            if (asks == true || asks == "true") && !listed && !content.trim().is_empty() {
                t.plan = Some(content.into());
            }
            t
        }
        "replace_file_content" | "multi_replace_file_content" | "edit_file" => {
            let mut chunks = arg(args, "ReplacementChunks");
            if let Some(list) = chunks.as_str() {
                chunks = serde_json::from_str(list).unwrap_or_default();
            }
            let edits: Vec<Value> = chunks.as_array().into_iter().flatten().map(|ch| {
                json!({ "old_string": arg(ch, "TargetContent"), "new_string": arg(ch, "ReplacementContent") })
            }).collect();
            tool_turn("edit", &json!({ "path": file, "old_string": or(s("TargetContent"), s("Target")), "new_string": or(s("ReplacementContent"), s("Replacement")), "edits": edits }), at)
        }
        "grep_search" => tool_turn("grep", &json!({ "pattern": s("Query") }), at),
        "find_by_name" => tool_turn("find", &json!({ "pattern": s("Pattern") }), at),
        "list_dir" => tool_turn("ls", &json!({ "path": s("DirectoryPath") }), at),
        "search_web" => tool_turn("websearch", &json!({ "query": s("Query") }), at),
        "ask_question" => tool_turn("ask_question", args, at),
        name => tool_turn(name, &json!({}), at),
    }
}

pub(crate) fn line(s: &Value, ctx: &mut Ctx) {
    let at = s["created_at"].as_str().unwrap_or("").to_string();
    let step = s["step_index"].as_u64().unwrap_or(0);
    let content = s["content"].as_str().unwrap_or("");
    match (s["type"].as_str().unwrap_or(""), s["source"].as_str().unwrap_or("")) {
        ("USER_INPUT", "USER_EXPLICIT") => {
            let asked = request(content);
            if !asked.is_empty() {
                ctx.push(Turn { kind: "asked".into(), at, text: asked, ..Default::default() });
            }
        }
        ("PLANNER_RESPONSE", _) => {
            let before = ctx.turns.len();
            let thinking = s["thinking"].as_str().unwrap_or("");
            if !thinking.trim().is_empty() {
                ctx.push(Turn { kind: "thought".into(), at: at.clone(), text: thinking.to_string(), ..Default::default() });
            }
            if !content.trim().is_empty() {
                ctx.push(Turn { kind: "said".into(), at: at.clone(), text: content.to_string(), ..Default::default() });
            }
            for (i, c) in s["tool_calls"].as_array().into_iter().flatten().enumerate() {
                let id = if step > 0 { (step + 1 + i as u64).to_string() } else { String::new() };
                // a subagent it sends: its own turn, by its role and type; what answers the call names its conversation
                if c["name"] == "invoke_subagent" {
                    let a = |k: &str| arg(&c["args"], k).as_str().unwrap_or("").to_string();
                    ctx.call(&id, Turn { kind: "sub".into(), at: at.clone(), text: a("Role"), from: if a("TypeName").is_empty() { "agent".into() } else { a("TypeName") }, to: id.clone(), ..Default::default() });
                    continue;
                }
                ctx.call(&id, call(c, &at));
            }
            if ctx.turns.len() > before && s["output_tokens"].is_u64() {
                let n = |k: &str| s[k].as_u64().unwrap_or(0);
                ctx.turns.last_mut().unwrap().usage = Some(Box::new(Usage {
                    model: s["model"].as_str().unwrap_or("").into(),
                    input: n("input_tokens"),
                    out: n("output_tokens"),
                    cache_read: n("cache_read_tokens"),
                    ..Default::default()
                }));
            }
        }
        (_, "MODEL") if step > 0 => {
            if let Some(failed) = status(content) {
                ctx.result(&step.to_string(), failed);
            }
            // what it gave back: a command's output, else what it said past its times
            let body = content.split_once("Command output:\n").map_or_else(
                || content.lines().filter(|l| !["Created At", "Completed At", "Duration"].iter().any(|p| l.starts_with(p))).collect::<Vec<_>>().join("\n"),
                |(_, out)| out.to_string(),
            );
            ctx.output(&step.to_string(), body.trim(), &at);
            for c in crate::commits(content, &at) {
                ctx.push(c);
            }
        }
        _ => {}
    }
}

pub fn list(cwds: &[String]) -> Vec<Conversation> {
    let mut out = Vec::new();
    for (id, Session { cwd, title }) in folders() {
        if !cwds.contains(&cwd) {
            continue;
        }
        let Some(file) = transcript(&id) else { continue };
        let Some((asked, said, turns, model)) = file_head(&file, line) else { continue };
        let asked = super::named(&title, asked);
        out.push(Conversation { agent: "agy", id, active: mtime(&file), file, cwd, asked, said, turns, model, ..Default::default() });
    }
    super::save_kept();
    out
}

/// Only the agent's own ID can identify a transcript before its folder is known.
pub fn pending(id: &str) -> Option<Conversation> {
    if id.is_empty() || id.contains(['/', '.']) || folders().contains_key(id) { return None; }
    let file = transcript(id)?;
    let (asked, said, turns, model) = file_head(&file, line).unwrap_or_default();
    Some(Conversation { agent: "agy", id: id.into(), active: mtime(&file), file, asked, said, turns, model, ..Default::default() })
}

/// The call a conversation waits on, and its place in it: the only one of the last step written, with no word
/// of what became of it. Its calls are never given an end, so only what comes after one tells that it is over;
/// of several in one step nothing tells which is asked about, and two can be the same command. With it what it is about
/// besides a command: the paths it names, or its questions. None for one that ever sent a subagent: that one's box can be
/// about the very same, and nothing on it says whose it is.
// ponytail: the whole file at each look while it asks, and over 64 MiB nobody is told; reading on from the last look would do it
pub fn waiting(id: &str) -> Option<(String, Turn, Vec<String>)> {
    let file = transcript(id)?;
    if file.metadata().ok()?.len() > 64 << 20 { return None; }
    alone_waiting(&std::fs::read_to_string(file).ok()?).map(|(at, turn, about)| (format!("{id}:{at}"), turn, about))
}

fn alone_waiting(all: &str) -> Option<(String, Turn, Vec<String>)> {
    // (the end first: mostly it says already that nothing waits)
    last_call(all).filter(|_| !sent_a_subagent(all))
}

/// By the name of a call, not the word in some text. A line that can't be read may be one.
fn sent_a_subagent(all: &str) -> bool {
    all.lines().filter(|l| !l.trim().is_empty()).any(|l| {
        if !l.contains("subagent") { return serde_json::from_str::<serde::de::IgnoredAny>(l).is_err(); }
        let Ok(s) = serde_json::from_str::<Value>(l) else { return true };
        s["tool_calls"].as_array().into_iter().flatten().any(|c| c["name"].as_str().is_none_or(|n| n.contains("subagent")))
    })
}

fn last_call(end: &str) -> Option<(String, Turn, Vec<String>)> {
    for l in end.lines().rev().filter(|l| !l.trim().is_empty()) {
        // half written, or cut by where the reading began: nothing is known of it
        let s: Value = serde_json::from_str(l).ok()?;
        match (s["type"].as_str(), s["source"].as_str()) {
            (Some("PLANNER_RESPONSE"), _) => {
                let step = s["step_index"].as_u64().filter(|n| *n > 0)?;
                let [one] = s["tool_calls"].as_array()?.as_slice() else { return None };
                return Some((step.to_string(), call(one, s["created_at"].as_str().unwrap_or("")), about(&one["args"])));
            }
            (_, Some("MODEL" | "USER_EXPLICIT")) => return None,
            // its own notes, no turn of the conversation (see line)
            _ => {}
        }
    }
    None
}

fn about(args: &Value) -> Vec<String> {
    let paths = ["AbsolutePath", "Path", "TargetFile", "DirectoryPath", "SearchDirectory", "SearchPath"].into_iter().map(|k| arg(args, k));
    let mut asked = arg(args, "questions");
    if let Some(list) = asked.as_str() { asked = serde_json::from_str(list).unwrap_or_default(); }
    let asked: Vec<Value> = asked.as_array().into_iter().flatten().map(|q| q["question"].clone()).collect();
    paths.chain(asked).filter_map(|v| v.as_str().filter(|s| !s.trim().is_empty()).map(String::from)).collect()
}

#[test]
fn a_call_waits_only_while_nothing_came_after_it() {
    let asks = |step: u64| json!({"step_index": step, "source": "MODEL", "type": "PLANNER_RESPONSE", "tool_calls": [{"name": "run_command", "args": {"CommandLine": "ls"}}]}).to_string();
    let ran = |step: u64| json!({"step_index": step, "source": "MODEL", "type": "RUN_COMMAND", "content": "Created At: now"}).to_string();
    let note = json!({"step_index": 9, "source": "SYSTEM", "type": "NOTE"}).to_string();
    let at = |lines: &[&str]| last_call(&lines.join("\n")).map(|(at, t, _)| (at, t.note));
    let one = |step: u64| Some((step.to_string(), "ls".to_string()));
    assert_eq!(at(&[&asks(4)]), one(4));
    assert_eq!(at(&[&asks(4), &note]), one(4));
    // over, though nothing says how it went; and the same command again is another call
    assert_eq!(at(&[&asks(4), &ran(5)]), None);
    assert_eq!(at(&[&asks(4), &ran(5), &asks(6)]), one(6));
    // the same command twice in one step: the first answered, a tap still on its way must not approve the second
    let mut twice: Value = serde_json::from_str(&asks(4)).unwrap();
    twice["tool_calls"] = json!([twice["tool_calls"][0], twice["tool_calls"][0]]);
    assert_eq!(at(&[&twice.to_string()]), None);
    assert_eq!(at(&[&asks(4), "{\"step_index\": 5, \"sour"]), None);
    // one that sent a subagent, however long ago: a box about the same can be that one's
    let filler = vec![ran(3); (2 << 20) / ran(3).len()].join("\n");
    let after = |first: Value| alone_waiting(&[&first.to_string(), &filler, &asks(4)].map(|l| l.to_string()).join("\n")).map(|(at, t, _)| (at, t.note));
    let first = |name: &str| json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "content": "Shall I invoke_subagent?", "tool_calls": [{"name": name, "args": {}}]});
    assert_eq!(after(first("view_file")), one(4), "the word alone is none");
    assert_eq!(after(first("invoke_subagent")), None);
    assert!(alone_waiting(&["{\"step_index\": 1, \"sour", &asks(4)].join("\n")).is_none(), "nor where a line can't be read");
    assert_eq!(about(&json!({"Path": "/srv/a", "StartLine": 3})), ["/srv/a"]);
    let questions = json!([{"question": "Which?", "options": ["A"]}]);
    assert_eq!(about(&json!({"questions": questions})), ["Which?"]);
    assert_eq!(about(&json!({"questions": questions.to_string()})), ["Which?"], "written as text");
}

pub fn read(c: &Conversation) -> Vec<Turn> {
    let mut ctx = jsonl(&c.file, line);
    link(c, &mut ctx);
    ctx.turns.into_vec()
}

pub(crate) fn link(c: &Conversation, ctx: &mut Ctx) {
    // each subagent: the conversation the call's answer names; done once it has written back
    // (a message from it, or the notice that it failed)
    if !ctx.subs.is_empty() {
        let whole = std::fs::read_to_string(&c.file).unwrap_or_default();
        for pos in 0..ctx.subs.len() {
            let t = ctx.edit(ctx.subs[pos]);
            let Some(id) = sub_id(&t.output) else { continue };
            t.note = format!("agy:{id}");
            t.to = id.clone();
            t.status = if whole.contains(&format!("sender={id} ")) { "ok".into() } else if whole.contains(&format!("with id \\\"{id}\\\" encountered an error")) { "error".into() } else { String::new() };
        }
    }
}

/// The conversation a subagent was given, from what answered the call that sent it.
fn sub_id(output: &str) -> Option<String> {
    let at = output.find("\"conversationId\"")?;
    let rest = &output[at + 16..];
    let id: String = rest.trim_start_matches([':', ' ', '"']).chars().take_while(|c| c.is_ascii_hexdigit() || *c == '-').collect();
    (!id.is_empty()).then_some(id)
}

/// A subagent's own thread: what it was sent (the message its transcript begins with), then its work.
pub fn sub_turns(id: &str) -> Vec<Turn> {
    let Some(file) = transcript(id) else { return vec![] };
    let mut turns = jsonl(&file, line).turns.into_vec();
    let whole = std::fs::read_to_string(&file).unwrap_or_default();
    let first: Value = whole.lines().next().and_then(|l| serde_json::from_str(l).ok()).unwrap_or_default();
    // its report goes back by send_message: what it said, last
    let report = whole.lines().filter(|l| l.contains("\"send_message\"")).filter_map(|l| serde_json::from_str::<Value>(l).ok()).flat_map(|s| {
        let at = s["created_at"].as_str().unwrap_or("").to_string();
        s["tool_calls"].as_array().cloned().unwrap_or_default().into_iter().filter(|c| c["name"] == "send_message").map(move |c| (at.clone(), arg(&c["args"], "Message").as_str().unwrap_or("").to_string()))
    }).last();
    if let Some((at, said)) = report.filter(|(_, m)| !m.trim().is_empty()) {
        turns.push(Turn { kind: "said".into(), at, text: said, note: "handback".into(), ..Default::default() });
    }
    if let Some((_, task)) = first["content"].as_str().unwrap_or("").split_once(" content=") {
        let task = task.rsplit_once("\n</SYSTEM_MESSAGE>").map_or(task, |(t, _)| t);
        turns.insert(0, Turn { kind: "asked".into(), at: first["created_at"].as_str().unwrap_or("").into(), text: task.trim().into(), ..Default::default() });
    }
    turns
}

pub fn resume(c: &Conversation) -> Vec<String> {
    vec!["agy".into(), "--conversation".into(), c.id.clone()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_uses_the_latest_model_without_keeping_the_transcript() {
        let file = std::env::temp_dir().join(format!("mallee-agy-{}.jsonl", std::process::id()));
        let ask = json!({"type":"USER_INPUT","source":"USER_EXPLICIT","content":"fix it"});
        let reply = json!({"type":"PLANNER_RESPONSE","model":"fast","output_tokens":2,"content":"done"});
        std::fs::write(&file, format!("{ask}\n{reply}\n")).unwrap();
        assert_eq!(file_head(&file, line), Some(("fix it".into(), "done".into(), 1, "fast".into())));
        assert!(!crate::TAILS.lock().unwrap().as_ref().is_some_and(|tails| tails.contains_key(&file)));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn an_agys_conversation_is_the_one_its_own_files_name() {
        let base = Path::new("/h/.gemini/antigravity-cli");
        let open = |files: &[&str]| held(base, files.iter().map(|f| base.join(f)));
        assert_eq!(open(&["history.jsonl", "brain", "presence"]), [""; 0], "nothing said to it yet");
        assert_eq!(open(&["brain/a", "brain/a/scratch", "presence/a.lock"]), ["a"]);
        assert_eq!(open(&["brain/a", "brain/b", "presence/b.lock"]), ["b"], "after /clear");
        assert_eq!(open(&["brain/a", "brain/a/scratch"]), ["a"], "resumed, not spoken to yet");
        assert_eq!(open(&["brain/a", "brain/b"]), ["a", "b"]);
        assert_eq!(open(&["presence/a.lock", "presence/b.lock"]), ["a", "b"]);
    }

    #[test]
    fn reads_a_transcript() {
        let mut ctx = Ctx::default();
        for s in [
            json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "t0",
                "content": "<USER_REQUEST>\nfix it\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nthe time\n</ADDITIONAL_METADATA>"}),
            json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "model": "gemini-4-neon-high",
                "input_tokens": 3, "cache_read_tokens": 100, "output_tokens": 9, "thinking": "look first",
                "tool_calls": [{"name": "run_command", "args": {"CommandLine": "go test ./..."}},
                               {"name": "view_file", "args": {"AbsolutePath": "\"/w/a.txt\""}}]}),
            json!({"step_index": 2, "source": "MODEL", "type": "GENERIC", "content": "Created At: x\nCompleted At: y\nCommand exited with code 1.\n\nCommand output:\nFAIL"}),
            json!({"step_index": 3, "source": "MODEL", "type": "GENERIC", "content": "File Path: a.txt"}),
            json!({"step_index": 4, "source": "MODEL", "type": "PLANNER_RESPONSE", "content": "done"}),
        ] {
            line(&s, &mut ctx);
        }
        let kinds: Vec<&str> = ctx.turns.iter().map(|t| t.kind.as_str()).collect();
        assert_eq!(kinds, ["asked", "thought", "tool", "tool", "said"]);
        assert_eq!(ctx.turns[0].text, "fix it");
        assert_eq!((ctx.turns[2].text.as_str(), ctx.turns[2].status.as_str()), ("Ran go test ./...", "error"));
        assert_eq!((ctx.turns[3].text.as_str(), ctx.turns[3].status.as_str()), ("Read a.txt", ""));
        assert_eq!(ctx.turns[2].output, "FAIL");
        let u = ctx.turns[3].usage.as_ref().unwrap();
        assert_eq!((u.model.as_str(), u.cache_read, u.out), ("gemini-4-neon-high", 100, 9));
        assert_eq!(unescape("/Users/x/my%20repo"), "/Users/x/my repo");
    }

    #[test]
    fn a_subagent_it_invokes_is_a_sub_turn_named_by_its_role() {
        let mut ctx = Ctx::default();
        for s in [
            json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE",
                "tool_calls": [{"name": "invoke_subagent", "args": {"Prompt": "look", "Role": "Docs Researcher", "TypeName": "research"}}]}),
            json!({"step_index": 2, "source": "MODEL", "type": "GENERIC", "content": "Created At: x\nCreated the following subagent:\n{\n  \"conversationId\": \"6353-68aa\",\n  \"logAbsoluteUri\": \"file:///x\"\n}"}),
        ] {
            line(&s, &mut ctx);
        }
        let t = &ctx.turns[0];
        assert_eq!((t.kind.as_str(), t.text.as_str(), t.from.as_str()), ("sub", "Docs Researcher", "research"));
        assert_eq!(sub_id(&t.output).as_deref(), Some("6353-68aa"));
    }
}
