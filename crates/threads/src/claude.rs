//! claude: ~/.claude/projects/<folder, each character not a letter or digit as ->/<id>.jsonl,
//! one entry a line. A user entry is what you typed, or tool results; an
//! assistant entry is one block of a reply (text, thinking, a tool call),
//! each carrying the reply's usage so far under its message id.

use std::path::PathBuf;

use serde_json::Value;

use super::{Conversation, Ctx, Turn, Usage, jsonl, one_line, summary, tool_turn, turn::{Todo, TodoStatus}};

/// Only the tool result confirms a choice, keyed by the question as asked.
pub fn questions(input: &Value) -> impl Iterator<Item = (usize, &str, Option<&str>)> {
    input["questions"].as_array().into_iter().flatten().enumerate().filter_map(|(i, q)| {
        let text = q["question"].as_str()?;
        Some((i, text, input["answers"][text].as_str()))
    })
}

/// Claude assigns task numbers in the result, independently of tool call ids.
/// The list belongs to this conversation, across turns, in creation order.
#[derive(Default, Clone)]
pub struct Tasks(Vec<(String, Todo)>);

impl Tasks {
    pub fn changed(&mut self, name: &str, result: &Value) -> Option<Vec<Todo>> {
        match name {
            "TaskCreate" => {
                let task = &result["task"];
                let id = task["id"].as_str()?;
                let text = task["subject"].as_str()?.trim();
                if id.is_empty() || text.is_empty() || self.0.iter().any(|(n, _)| n == id) { return None; }
                self.0.push((id.into(), Todo { text: text.into(), status: TodoStatus::Pending }));
            }
            "TaskUpdate" if result["success"] == true => {
                let id = result["taskId"].as_str()?;
                let i = self.0.iter().position(|(n, _)| n == id)?;
                let status = &result["statusChange"]["to"];
                if status == "deleted" {
                    self.0.remove(i);
                } else {
                    self.0[i].1.status = serde::Deserialize::deserialize(status).ok()?;
                }
            }
            _ => return None,
        }
        Some(self.0.iter().map(|(_, task)| task.clone()).collect())
    }
}

/// claude's projects folders: its usual one's and each account's (crate::homes).
fn projects() -> Vec<PathBuf> {
    crate::homes("claude").into_iter().map(|(_, h)| h.join("projects")).collect()
}

/// A call as claude's transcript has it: its tool, and all it was given.
#[derive(Clone, Debug)]
pub struct Call { pub id: String, pub name: String, pub input: Value }

/// The calls of conversation `session` and of all its helpers that have no result yet. None where not all of them can be
/// known: a transcript that isn't read whole, a line still being written, or a team, whose others write elsewhere.
// ponytail: over 64 MiB nobody is told; reading on from where the last look ended would do it
pub fn open_calls(session: &str) -> Option<Vec<Call>> {
    use std::{collections::HashMap, sync::Mutex, time::SystemTime};
    type Read = HashMap<PathBuf, (u64, SystemTime, Option<Vec<Call>>)>;
    static READ: Mutex<Option<Read>> = Mutex::new(None);
    if session.is_empty() { return None; }
    let name = format!("{session}.jsonl");
    let mut mains = projects().iter().flat_map(|p| std::fs::read_dir(p).into_iter().flatten().flatten()).map(|d| d.path().join(&name)).filter(|p| p.exists()).collect::<Vec<_>>();
    // (one home can be reached by two names)
    mains.iter_mut().for_each(|p| if let Ok(real) = p.canonicalize() { *p = real; });
    mains.sort();
    mains.dedup();
    let [main] = &mains[..] else { return None };
    let (mut files, mut dirs) = (vec![main.clone()], vec![main.with_extension("").join("subagents")]);
    while let Some(dir) = dirs.pop() {
        if !dir.exists() { continue; }
        for d in std::fs::read_dir(&dir).ok()? {
            let d = d.ok()?;
            if d.file_type().ok()?.is_dir() { dirs.push(d.path()); }
            else if d.path().extension().is_some_and(|x| x == "jsonl") { files.push(d.path()); }
        }
    }
    let mut known = READ.lock().unwrap_or_else(|e| e.into_inner());
    // (what was read stays known, also where the answer is None: a box can stand for long, and each look asks)
    let known = known.get_or_insert_default();
    known.retain(|file, _| files.contains(file));
    let (mut all, mut size) = (vec![], 0);
    for file in files {
        let meta = file.metadata().ok()?;
        let (len, at) = (meta.len(), meta.modified().ok()?);
        size += len;
        if size > 64 << 20 { return None; }
        if known.get(&file).is_none_or(|(l, t, _)| (*l, *t) != (len, at)) {
            let mut said = std::fs::read(&file).ok()?;
            // (its last line is just being written)
            if said.last().is_some_and(|b| *b != b'\n') {
                std::thread::sleep(std::time::Duration::from_millis(50));
                said = std::fs::read(&file).ok()?;
            }
            known.insert(file.clone(), (len, at, unanswered(&said)));
        }
        all.extend(known[&file].2.as_ref()?.iter().cloned());
    }
    Some(all)
}

fn unanswered(transcript: &[u8]) -> Option<Vec<Call>> {
    let text = std::str::from_utf8(transcript).ok()?;
    if !text.is_empty() && !text.ends_with('\n') { return None; }
    let mut open: Vec<Call> = vec![];
    for l in text.lines() {
        // (inside of words the quotes are escaped)
        if l.contains("\"teamName\":\"") || l.contains("\"team_name\":\"") { return None; }
        if !l.contains("\"tool_use\"") && !l.contains("\"tool_result\"") { continue; }
        let e: Value = serde_json::from_str(l).ok()?;
        for b in e["message"]["content"].as_array().into_iter().flatten() {
            if b["type"] == "tool_use" {
                let id = b["id"].as_str()?;
                if open.iter().all(|c| c.id != id) { open.push(Call { id: id.into(), name: b["name"].as_str()?.into(), input: b["input"].clone() }); }
            }
            if b["type"] == "tool_result" { open.retain(|c| b["tool_use_id"] != *c.id); }
        }
    }
    Some(open)
}

#[test]
fn the_calls_without_a_result_are_known_only_from_a_whole_transcript() {
    let call = |id: &str| serde_json::json!({"message": {"content": [{"type": "tool_use", "id": id, "name": "Edit", "input": {"file_path": id}}]}}).to_string() + "\n";
    let done = |id: &str| serde_json::json!({"message": {"content": [{"type": "tool_result", "tool_use_id": id}]}}).to_string() + "\n";
    let open = |t: String| unanswered(t.as_bytes()).map(|c| c.into_iter().map(|c| c.id).collect::<Vec<_>>());
    assert_eq!(open(call("a") + &call("b") + &done("a") + &call("b")), Some(vec!["b".to_string()]));
    assert_eq!(open(call("a") + call("b").trim_end()), None, "still being written");
    assert_eq!(open(call("a") + "{\"tool_use\"\n"), None);
    assert_eq!(open(call("a") + "{\"teamName\":\"shop\"}\n"), None, "others write elsewhere");
    assert_eq!(open(String::new()), Some(vec![]));
}

/// The questions claude's AskUserQuestion still waits on in conversation `session` (its hooks put
/// the id on its pane): its last such call with no result after it, read from the transcript's end.
pub fn open_questions(session: &str) -> Vec<Value> {
    use std::io::{Read, Seek, SeekFrom};
    if session.is_empty() {
        return Vec::new();
    }
    let name = format!("{session}.jsonl");
    let Some(file) = projects().iter().flat_map(|p| std::fs::read_dir(p).into_iter().flatten().flatten()).map(|d| d.path().join(&name)).find(|p| p.exists()) else { return Vec::new() };
    let Ok(mut f) = std::fs::File::open(&file) else { return Vec::new() };
    // shortcut: the last 512 KiB; a question asked before that much more was written is not open
    let len = f.metadata().map_or(0, |m| m.len());
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(512 * 1024)));
    let mut bytes = Vec::new();
    let _ = f.read_to_end(&mut bytes);
    let (mut id, mut questions) = (String::new(), Vec::new());
    for l in String::from_utf8_lossy(&bytes).lines() {
        let Ok(e) = serde_json::from_str::<Value>(l) else { continue };
        for b in e["message"]["content"].as_array().into_iter().flatten() {
            if b["type"] == "tool_use" && b["name"] == "AskUserQuestion" {
                id = b["id"].as_str().unwrap_or("").to_string();
                questions = b["input"]["questions"].as_array().cloned().unwrap_or_default();
            } else if b["type"] == "tool_result" && b["tool_use_id"].as_str() == Some(id.as_str()) {
                questions.clear();
            }
        }
    }
    questions
}

/// The working folders claude has conversations of, each with when its newest was written (ms): read
/// from that transcript's lines, as a folder's name in claude's projects loses which `-` was a `/`.
pub fn folders() -> Vec<(String, u128)> {
    use std::io::BufRead;
    let mut out = Vec::new();
    for dir in projects().iter().flat_map(|p| std::fs::read_dir(p).into_iter().flatten().flatten()) {
        let newest = std::fs::read_dir(dir.path()).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "jsonl")).map(|f| (crate::mtime_ms(&f), f)).max();
        let Some((at, file)) = newest else { continue };
        let Ok(f) = std::fs::File::open(&file) else { continue };
        let cwd = std::io::BufReader::new(f).lines().take(50).map_while(Result::ok).find_map(|l| serde_json::from_str::<Value>(&l).ok()?["cwd"].as_str().map(String::from));
        out.extend(cwd.map(|c| (c, at)));
    }
    out
}

/// The folder claude keeps a working folder's conversations in.
/// The name claude gives a folder's place in its projects: each character but a letter or digit a -.
pub(crate) fn name_of(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// The folders claude keeps conversations of whose names start as `cwd`'s: each of its own folders and
/// of those beside it named alike (a removed worktree, <cwd>.<name>), and more.
pub fn alike(cwd: &str) -> Vec<PathBuf> {
    let name = name_of(cwd);
    projects().iter().flat_map(|p| crate::entries(p).iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&name))).cloned().collect::<Vec<_>>()).collect()
}

/// Where claude keeps a folder's conversations, in its usual folder and each account's.
pub fn dirs_of(cwd: &str) -> Vec<PathBuf> {
    projects().into_iter().map(|p| p.join(name_of(cwd))).collect()
}

/// What you typed in a user entry: "" for tool results, claude's own
/// messages (<command-…>, caveats, the note that you stopped it) and the summary a compacted
/// session opens with.
fn typed(e: &Value) -> String {
    if e["isMeta"].as_bool() == Some(true) {
        return String::new();
    }
    let content = &e["message"]["content"];
    let text = match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => {
            if blocks.iter().any(|b| b["type"] == "tool_result") {
                return String::new();
            }
            blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("")
        }
        _ => String::new(),
    };
    let t = text.trim();
    // what herdr's hc typed in for you: <hc from="t5">words</hc>
    let t = match t.strip_prefix("<hc ").and_then(|r| r.split_once('>')).and_then(|(_, r)| r.strip_suffix("</hc>")) {
        Some(words) => words.trim(),
        None => t,
    };
    if (t.starts_with('<') && !t.starts_with("<pasted_content ")) || t.starts_with("This session is being continued") || t.starts_with("[Request interrupted") {
        return String::new();
    }
    // what was pasted is between <pasted_content id=…> tags: the words, without them
    if t.contains("<pasted_content ") {
        let lines: Vec<&str> = t.lines().filter(|l| !l.trim_start().starts_with("<pasted_content ") && !l.trim_start().starts_with("</pasted_content")).collect();
        return lines.join("\n").trim().to_string();
    }
    t.to_string()
}

/// The pictures in a user entry (pasted, dropped), each kept once as a file in mallee's cache:
/// their paths, for an `image` turn.
fn pictures(e: &Value) -> Vec<String> {
    let Some(blocks) = e["message"]["content"].as_array() else { return Vec::new() };
    saved(blocks, e["uuid"].as_str().unwrap_or("x"))
}

/// The base64 images among these blocks, each kept once as `<id>-<n>.<ext>` in mallee's cache: their paths.
fn saved(blocks: &[Value], id: &str) -> Vec<String> {
    let dir = PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache/mallee/images");
    let mut out = Vec::new();
    for (n, b) in blocks.iter().filter(|b| b["type"] == "image" && b["source"]["type"] == "base64").enumerate() {
        let ext = match b["source"]["media_type"].as_str() {
            Some("image/jpeg") => "jpg",
            Some("image/gif") => "gif",
            Some("image/webp") => "webp",
            _ => "png",
        };
        let path = dir.join(format!("{id}-{n}.{ext}"));
        if !path.exists() {
            let Some(bytes) = b["source"]["data"].as_str().and_then(unbase64) else { continue };
            if std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, bytes)).is_err() {
                continue;
            }
        }
        out.push(path.display().to_string());
    }
    out
}

/// Standard base64, padded or not; None when it is not.
// ponytail: a dozen lines over a crate for the one place mallee reads base64
fn unbase64(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        acc = (acc << 6) | val(c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// What is between `<tag>` and `</tag>` in `text`.
fn between<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let from = text.find(&format!("<{tag}>"))? + tag.len() + 2;
    let to = text[from..].find(&format!("</{tag}>"))? + from;
    Some(text[from..to].trim())
}

/// Whether a line says nothing of a transcript's head (what is asked, said, its title, its model),
/// told from its first 4 KB, where claude writes its kind and a tool result's start: a kind `entry`
/// reads nothing of, or a user's line that gives tools back (never what was asked, `typed`). Checked
/// against every line of a repository's 1.7 GB: 79% of it skipped, nothing needed among it.
pub(crate) fn needless(line: &[u8]) -> bool {
    let head = &line[..line.len().min(4096)];
    let find = |what: &[u8], from: usize| head[from.min(head.len())..].windows(what.len()).position(|w| w == what).map(|i| i + from);
    let Some(at) = find(b"\"type\":\"", 0).map(|i| i + 8) else { return false };
    let kind = &head[at..at + head[at..].iter().position(|b| *b == b'"').unwrap_or(0)];
    // ponytail: kinds seen in claude's transcripts; one new is parsed, as before
    const NEEDLESS: [&[u8]; 21] = [b"api-request-blob", b"data-flow-records", b"data-flow-incomplete", b"api-request", b"api-request-shape",
        b"api-request-route", b"file-history-snapshot", b"file-history-delta", b"bridge-session", b"progress", b"queue-operation",
        b"last-prompt", b"permission-mode", b"cost-state", b"atis-latch", b"mode", b"call-started", b"session-owner", b"derived-from",
        b"tools-used", b"pr-link"];
    if NEEDLESS.contains(&kind) {
        return true;
    }
    // its content's first block a tool's result, its id written before its type or not
    kind == b"user" && find(b"\"content\":[{", at).is_some_and(|c| {
        let block = &head[c..head.len().min(c + 200)];
        let close = block.iter().position(|b| *b == b'}').unwrap_or(block.len());
        block[..close].windows(22).any(|w| w == b"\"type\":\"tool_result\"")
    })
}

/// What claude adds to the refusal of a call that was stopped while it ran, and to no other.
const CORRECTION: &str = "this call was stopped while running, not refused before it ran.";

/// Whether the claude that wrote this line is one that does so: 2.1.351 or later, by the line's own word.
fn corrects(e: &Value) -> bool {
    let mut parts = e["version"].as_str().unwrap_or("").split('.').map(|n| n.parse::<u32>().ok());
    matches!((parts.next().flatten(), parts.next().flatten(), parts.next().flatten()), (Some(a), Some(b), Some(c)) if (a, b, c) >= (2, 1, 351))
}

pub(crate) fn line(e: &Value, ctx: &mut Ctx) {
    // a side task's (a subagent's, read from its own transcript), or a headless run another
    // program made (a title for its chat): not yours
    if e["isSidechain"].as_bool() == Some(true) || e["entrypoint"].as_str().is_some_and(|p| p.starts_with("sdk")) {
        return;
    }
    entry(e, ctx);
}

/// A line of a subagent's own transcript (subagents/agent-<id>.jsonl): all of it its side task's.
fn side_line(e: &Value, ctx: &mut Ctx) {
    entry(e, ctx);
}

fn entry(e: &Value, ctx: &mut Ctx) {
    if ctx.cwd.is_empty()
        && let Some(c) = e["cwd"].as_str() {
            ctx.cwd = c.to_string();
        }
    let at = e["timestamp"].as_str().unwrap_or("").to_string();
    ctx.refused = crate::usage::claude_ended(e, crate::seconds(&at).unwrap_or(0), ctx.refused);
    match e["type"].as_str() {
        // its name: the one you gave it (/rename) over the one claude gave it
        Some("custom-title") => {
            if let Some(t) = e["customTitle"].as_str().filter(|t| !t.trim().is_empty()) {
                (ctx.title, ctx.renamed) = (one_line(t), true);
            }
        }
        Some("ai-title") if !ctx.renamed => {
            if let Some(t) = e["aiTitle"].as_str().filter(|t| !t.trim().is_empty()) {
                ctx.title = one_line(t);
            }
        }
        // how long the answer took, under it
        Some("system") if e["subtype"] == "turn_duration" => {
            if let Some(ms) = e["durationMs"].as_u64() {
                ctx.push(Turn { kind: "took".into(), at, text: ms.to_string(), ..Default::default() });
            }
        }
        // compacted: what it holds from here on is what is left, until its next reply says again
        Some("system") if e["subtype"] == "compact_boundary" => {
            let left = e["compactMetadata"]["postTokens"].as_u64().unwrap_or(0);
            let was = e["compactMetadata"]["preTokens"].as_u64().unwrap_or(0);
            ctx.push(Turn { kind: "compacted".into(), at, text: was.to_string(), usage: Some(Box::new(Usage { input: left, ..Default::default() })), ..Default::default() });
        }
        Some("user") if e["message"]["content"].as_str().is_some_and(|t| t.contains("<command-name>") || t.contains("<local-command-stdout>")) => {
            let t = e["message"]["content"].as_str().unwrap_or("");
            // a command you ran in claude itself (/model opus), and what it answered, on it
            if let Some(name) = between(t, "command-name") {
                let args = between(t, "command-args").unwrap_or("");
                let text = if args.is_empty() { name.to_string() } else { format!("{name} {args}") };
                ctx.push(Turn { kind: "command".into(), at, text, ..Default::default() });
            } else if let (Some(out), Some(last)) = (between(t, "local-command-stdout"), ctx.last_mut())
                && last.kind == "command" && !out.is_empty() {
                    last.note = out.to_string();
                }
        }
        // what you said while it was at work, taken into the turn it was in (claude's queue, absorbed mid
        // turn): your turn where it took it, not one waiting at the end
        Some("attachment") if e["attachment"]["type"] == "queued_command" && e["attachment"]["commandMode"] != "bash" => {
            // (a <task-notification> claude queued for itself is not yours)
            if let Some(said) = e["attachment"]["prompt"].as_str().filter(|s| !s.trim().is_empty() && !s.trim_start().starts_with('<')) {
                ctx.push(Turn { kind: "asked".into(), at, text: said.to_string(), ..Default::default() });
            }
        }
        Some("user") => {
            // stopped mid tool: claude says it was rejected, as when you decline one; it was interrupted
            if !corrects(e) && e["message"]["content"].as_array().into_iter().flatten().any(|b| b["text"].as_str().is_some_and(|t| t.starts_with("[Request interrupted by user for tool use]")))
                && let Some(t) = ctx.turns.iter_mut().rev().find(|t| t.kind == "tool").filter(|t| t.status == "rejected") {
                    t.status = "interrupted".into();
                    t.refused_by_user = false;
                }
            let said = typed(e);
            let shown = pictures(e);
            if !said.is_empty() || !shown.is_empty() {
                if !said.is_empty() {
                    ctx.push(Turn { kind: "asked".into(), at: at.clone(), text: said, ..Default::default() });
                }
                for path in shown {
                    ctx.push(Turn { kind: "image".into(), at: at.clone(), text: path, ..Default::default() });
                }
            }
            // A protocol refusal can carry the person's own words. The decision belongs to
            // the message, so it identifies the call only when there is one result.
            let content = e["message"]["content"].as_array().map(Vec::as_slice).unwrap_or_default();
            let decision = &e["permissionDecision"];
            let single = content.iter().filter(|b| b["type"] == "tool_result").count() == 1;
            let refused = decision["decision"] == "reject" && single;
            // what tools gave back, a picture pasted beside it or not
            for b in content {
                if b["type"] == "tool_result" {
                    let id = b["tool_use_id"].as_str().unwrap_or("");
                    let out = match &b["content"] {
                        Value::String(s) => s.clone(),
                        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
                        _ => String::new(),
                    };
                    let failed = b["is_error"] == true;
                    if failed && (refused || e["toolUseResult"] == "User rejected tool use" || out.starts_with("The user doesn't want to proceed with this tool use.")) {
                        if let Some(t) = ctx.result_turn(id) {
                            let stopped = corrects(e) && out.contains(CORRECTION);
                            t.status = if stopped { "interrupted" } else { "rejected" }.into();
                            t.refused_by_user = !stopped && refused && decision["source"] == "user_reject";
                        }
                    } else {
                        ctx.result(id, failed);
                    }
                    ctx.output(id, out.trim_end(), &at);
                    // what the person said at its plan instead of a yes stands in that result alone
                    if let Some((_, said)) = out.split_once("To tell you how to proceed, the user said:\n").filter(|(_, s)| failed && !s.trim().is_empty())
                        && ctx.calls.get(id).is_some_and(|&i| ctx.turns[i].name == "ExitPlanMode") {
                        ctx.push(Turn { kind: "asked".into(), at: at.clone(), text: said.trim().into(), ..Default::default() });
                    }
                    let r = &e["toolUseResult"];
                    if single && !failed && let Some(&i) = ctx.calls.get(id)
                        && let Some(list) = ctx.tasks.changed(&ctx.turns[i].name, r) {
                        // Calls stay in request order. Parallel results can arrive in reverse.
                        if let Some(j) = (i + 1..ctx.turns.len()).rfind(|&j|
                            ctx.turns[j].todos.is_some() && matches!(ctx.turns[j].name.as_str(), "TaskCreate" | "TaskUpdate")) {
                            ctx.edit(j).todos = Some(list.clone());
                        }
                        let t = ctx.edit(i);
                        t.text = "Updated its to-do list".into();
                        t.todos = Some(list);
                    }
                    // an edit's own hunks, line numbers and all
                    if let Some(hunks) = r["structuredPatch"].as_array().filter(|h| !h.is_empty()) {
                        ctx.patch(id, hunks);
                    } else if r["type"] == "create" && let Some(body) = r["content"].as_str() {
                        // a file made whole: every line of it put in
                        let lines: Vec<String> = body.lines().map(|l| format!("+{l}")).collect();
                        ctx.patch(id, &[serde_json::json!({"oldStart": 0, "oldLines": 0, "newStart": 1, "newLines": lines.len(), "lines": lines})]);
                    }
                    // what the person chose, of the questions asked (AskUserQuestion's result says)
                    for (i, _, answer) in questions(r) {
                        if let Some(answer) = answer {
                            ctx.answer(&format!("{id}#{i}"), answer, &at);
                        }
                    }
                    // the commits it made, as git commit printed them
                    for c in crate::commits(&out, &at) {
                        ctx.push(c);
                    }
                    // what a tool showed as a picture (a screenshot, an image it read): drawn after it
                    if let Value::Array(parts) = &b["content"] {
                        for path in saved(parts, &format!("{}-{id}", e["uuid"].as_str().unwrap_or("x"))) {
                            ctx.push(Turn { kind: "image".into(), at: at.clone(), text: path, ..Default::default() });
                        }
                    }
                }
            }
        }
        Some("assistant") => {
            let m = &e["message"];
            let before = ctx.turns.len();
            for b in m["content"].as_array().into_iter().flatten() {
                match b["type"].as_str() {
                    Some("text") => {
                        let t = b["text"].as_str().unwrap_or("");
                        // what claude puts in itself on resuming a turn left open: no reply
                        if m["model"] == "<synthetic>" && t.trim() == "No response requested." { continue; }
                        if !t.trim().is_empty() {
                            ctx.push(Turn { kind: "said".into(), at: at.clone(), text: t.to_string(), ..Default::default() });
                        }
                    }
                    Some("thinking") => {
                        let t = b["thinking"].as_str().unwrap_or("");
                        if !t.trim().is_empty() {
                            ctx.push(Turn { kind: "thought".into(), at: at.clone(), text: t.to_string(), ..Default::default() });
                        }
                    }
                    Some("tool_use") => {
                        let input = &b["input"];
                        if let Some(qs) = input["questions"].as_array() {
                            let id = b["id"].as_str().unwrap_or("");
                            for i in 0..qs.len() { ctx.ask(id, i, qs, "multiSelect", &at); }
                            continue;
                        }
                        // files sent to the person: its caption said, each image drawn, as the chat shows them
                        if b["name"] == "SendUserFile" {
                            let caption = input["caption"].as_str().unwrap_or("").trim();
                            if !caption.is_empty() {
                                ctx.push(Turn { kind: "said".into(), at: at.clone(), text: caption.to_string(), ..Default::default() });
                            }
                            for f in input["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str()) {
                                let kind = if crate::is_image(f) { "image" } else { "said" };
                                let text = if kind == "image" { f.to_string() } else { format!("sent {f}") };
                                ctx.push(Turn { kind: kind.into(), at: at.clone(), text, ..Default::default() });
                            }
                            continue;
                        }
                        // a subagent handing its report back: what it found, said (marked as its handing back)
                        if b["name"] == "SubagentHandback" {
                            ctx.push(Turn { kind: "said".into(), at: at.clone(), text: input["message"].as_str().unwrap_or("").into(), note: "handback".into(), ..Default::default() });
                            continue;
                        }
                        // a subagent sent: its own turn, by the call's id, so its transcript is found
                        if matches!(b["name"].as_str(), Some("Agent" | "Task")) {
                            let kind = input["subagent_type"].as_str().filter(|k| !k.is_empty()).unwrap_or("agent");
                            let id = b["id"].as_str().unwrap_or("");
                            ctx.call(id, Turn { kind: "sub".into(), at: at.clone(), text: input["description"].as_str().unwrap_or("").into(), from: kind.into(), to: id.into(), ..Default::default() });
                            continue;
                        }
                        let mut t = tool_turn(b["name"].as_str().unwrap_or(""), input, &at);
                        // its plan mode's plan, for approval, and the file it keeps it in
                        if t.name == "ExitPlanMode" && let Some(plan) = input["plan"].as_str().filter(|p| !p.trim().is_empty()) {
                            t.plan = Some(plan.into());
                            t.file = input["planFilePath"].as_str().unwrap_or("").into();
                        }
                        ctx.call(b["id"].as_str().unwrap_or(""), t);
                    }
                    _ => {}
                }
            }
            // the reply's usage, on the last turn this entry made
            if ctx.turns.len() > before {
                let u = &m["usage"];
                if u.is_object() {
                    let n = |k: &str| u[k].as_u64().unwrap_or(0);
                    let last = ctx.turns.last_mut().unwrap();
                    last.usage = Some(Box::new(Usage {
                        message: m["id"].as_str().unwrap_or("").into(),
                        model: m["model"].as_str().unwrap_or("").into(),
                        input: n("input_tokens"),
                        out: n("output_tokens"),
                        cache_read: n("cache_read_input_tokens"),
                        cache_write: n("cache_creation_input_tokens"),
                        ..Default::default()
                    }));
                }
            }
        }
        _ => {}
    }
}

fn fresh_head(path: &std::path::Path, at: i64, len: u64) -> Option<super::Head> {
    let key = path.to_string_lossy().into_owned();
    let before = super::kept_before(&key).and_then(|(read, h)| Some((read, h?))).filter(|(read, _)| *read < len);
    let (head, read) = summary(path, line, before);
    super::keep(key, if read == len { at } else { 0 }, read, head.clone());
    head
}

/// Refresh just the selected transcript's title and last reply, including a recent /rename.
pub fn refresh(c: &mut Conversation) {
    let Ok(meta) = c.file.metadata() else { return };
    let len = meta.len();
    if let Some(head) = super::kept(&c.file.to_string_lossy(), c.active, len)
        .unwrap_or_else(|| fresh_head(&c.file, c.active, len)) {
        (c.asked, c.said, c.turns, c.model, c.model_at) = head;
    }
}

/// The folder it works in now, as its last line says: a cd in a command moves it.
pub fn folder_now(c: &Conversation) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(&c.file).ok()?;
    let from = f.metadata().ok()?.len().saturating_sub(256 * 1024);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut end = vec![];
    f.read_to_end(&mut end).ok()?;
    let end = String::from_utf8_lossy(&end);
    end.lines().rev().find_map(|l| serde_json::from_str::<Value>(l).ok()?["cwd"].as_str().filter(|c| !c.is_empty()).map(String::from))
}

pub fn list(cwds: &[String]) -> Vec<Conversation> {
    // each transcript: as it was read while unchanged (this run or one before), else read again, those side by side
    let mut todo = Vec::new();
    let mut out = Vec::new();
    let conv = |path: &std::path::Path, name: String, cwd: String, at: i64, (asked, said, turns, model, model_at): super::Head| Conversation { agent: "claude", id: name, active: at, file: path.to_path_buf(), cwd, asked, said, turns, model, model_at, ..Default::default() };
    for cwd in cwds {
        for f in dirs_of(cwd).iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()) {
            let path = f.path();
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if path.extension().is_none_or(|e| e != "jsonl") || name.starts_with("agent-") {
                continue;
            }
            let Ok(meta) = path.metadata() else { continue };
            let at = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
            let len = meta.len();
            match super::kept(&path.to_string_lossy(), at, len) {
                Some(h) => out.extend(h.map(|h| conv(&path, name, cwd.clone(), at, h))),
                None => todo.push((path, name, cwd.clone(), at, len)),
            }
        }
    }
    std::thread::scope(|s| {
        // One worker per file can exhaust the process on a large, uncached project.
        let each = todo.len().div_ceil(8).max(1);
        let reads: Vec<_> = todo.chunks(each).map(|files| s.spawn(move || {
            files.iter().filter_map(|(path, name, cwd, at, len)| {
                fresh_head(path, *at, *len).map(|h| conv(path, name.clone(), cwd.clone(), *at, h))
            }).collect::<Vec<_>>()
        })).collect();
        out.extend(reads.into_iter().flat_map(|r| r.join().unwrap_or_default()));
    });
    super::save_kept();
    out
}

pub fn read(c: &Conversation) -> Vec<Turn> {
    let mut ctx = jsonl(&c.file, line);
    link(c, &mut ctx);
    ctx.turns.into_vec()
}

pub(crate) fn link(c: &Conversation, ctx: &mut Ctx) {
    for pos in 0..ctx.subs.len() {
        let i = ctx.subs[pos];
        let t = &ctx.turns[i];
        if t.note.is_empty() && let Some(p) = sub_file(&c.file, &t.to) {
            ctx.edit(i).note = p.display().to_string();
        }
    }
}

/// The transcript of the subagent the call `call` (its tool_use id) sent, from the conversation in
/// `file`: claude keeps it beside it, subagents/agent-<id>.jsonl, named by the .meta.json beside that.
fn sub_file(file: &std::path::Path, call: &str) -> Option<PathBuf> {
    static FOUND: std::sync::Mutex<Option<std::collections::HashMap<String, PathBuf>>> = std::sync::Mutex::new(None);
    if let Some(p) = FOUND.lock().unwrap().get_or_insert_with(Default::default).get(call) {
        return Some(p.clone());
    }
    let dir = file.with_extension("").join("subagents");
    let found = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|d| d.path()).find(|p| {
        p.to_string_lossy().ends_with(".meta.json")
            && std::fs::read_to_string(p).ok().and_then(|m| serde_json::from_str::<Value>(&m).ok()).is_some_and(|m| m["toolUseId"] == call)
    })?;
    let path = PathBuf::from(found.to_string_lossy().replace(".meta.json", ".jsonl"));
    FOUND.lock().unwrap().get_or_insert_with(Default::default).insert(call.to_string(), path.clone());
    Some(path)
}

/// A subagent's own thread, from its transcript: what it was asked, what it did, what it said.
pub fn sub_turns(path: &std::path::Path) -> Vec<Turn> {
    jsonl(path, side_line).turns.into_vec()
}

pub fn resume(c: &Conversation) -> Vec<String> {
    vec!["claude".into(), "--resume".into(), c.id.clone()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_tasks_follow_confirmed_numbers_across_turns() {
        let mut ctx = Ctx::default();
        let call = |id: &str, name: &str| json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":name,"id":id,"input":{}}]}});
        let result = |id: &str, data: Value, failed: bool| json!({"type":"user","toolUseResult":data,
            "message":{"content":[{"type":"tool_result","tool_use_id":id,"is_error":failed}]}});
        let create = |n: &str, subject: &str| json!({"task":{"id":n,"subject":subject}});
        let update = |n: &str, status: &str| json!({"success":true,"taskId":n,"updatedFields":["status"],"statusChange":{"from":"pending","to":status}});
        line(&call("a", "TaskCreate"), &mut ctx);
        assert!(ctx.changes(1)[0].todos.is_none());
        line(&result("a", create("7", "Cart"), false), &mut ctx);
        let changes = ctx.changes(1);
        assert_eq!(changes[0].todos.as_ref().unwrap()[0].status, TodoStatus::Pending);
        line(&call("b", "TaskCreate"), &mut ctx);
        line(&result("b", create("9", "Tax"), false), &mut ctx);
        line(&json!({"type":"user","message":{"content":"Continue"}}), &mut ctx);
        for (id, n, failed) in [("unknown", "1", false), ("failed", "9", true), ("done", "7", false)] {
            line(&call(id, "TaskUpdate"), &mut ctx);
            line(&result(id, update(n, "completed"), failed), &mut ctx);
        }
        let lists: Vec<_> = ctx.turns.iter().filter_map(|t| t.todos.as_ref()).collect();
        assert_eq!(lists.len(), 3);
        assert_eq!(lists[1][0].status, TodoStatus::Pending);
        assert_eq!(*lists[2], [Todo { text: "Cart".into(), status: TodoStatus::Completed }, Todo { text: "Tax".into(), status: TodoStatus::Pending }]);
        line(&call("remove", "TaskUpdate"), &mut ctx);
        line(&call("again", "TaskUpdate"), &mut ctx);
        line(&result("again", update("7", "in_progress"), false), &mut ctx);
        line(&result("remove", json!({"success":true,"taskId":"9","updatedFields":["deleted"],"statusChange":{"from":"pending","to":"deleted"}}), false), &mut ctx);
        assert_eq!(*ctx.turns.iter().next_back().unwrap().todos.as_ref().unwrap(), [Todo { text: "Cart".into(), status: TodoStatus::InProgress }]);
    }

    #[test]
    fn files_sent_to_the_person_are_their_caption_and_their_images() {
        let lines = [json!({"type": "assistant", "timestamp": "t1", "message": {"id": "m1", "content": [{"type": "tool_use", "id": "c1", "name": "SendUserFile", "input": {"files": ["/d/a.png", "/d/r.pdf"], "caption": "the screens"}}]}})];
        let path = std::env::temp_dir().join(format!("mallee-sent-{}.jsonl", std::process::id()));
        std::fs::write(&path, lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
        let got: Vec<(String, String)> = jsonl(&path, line).turns.iter().map(|t| (t.kind.clone(), t.text.clone())).collect();
        let _ = std::fs::remove_file(&path);
        assert_eq!(got, [("said".into(), "the screens".into()), ("image".into(), "/d/a.png".into()), ("said".into(), "sent /d/r.pdf".into())]);
    }

    #[test]
    fn a_picture_a_tool_showed_is_an_image_turn_after_it() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let uuid = format!("mallee-test-{}", std::process::id());
        let lines = [
            json!({"type": "assistant", "timestamp": "t1", "message": {"id": "m1", "content": [{"type": "tool_use", "id": "c1", "name": "Read", "input": {"file_path": "/w/shot.png"}}]}}),
            json!({"type": "user", "uuid": uuid, "timestamp": "t2", "message": {"content": [{"type": "tool_result", "tool_use_id": "c1", "content": [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": png}}]}]}}),
        ];
        let path = std::env::temp_dir().join(format!("mallee-picture-{}.jsonl", std::process::id()));
        std::fs::write(&path, lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
        let turns = jsonl(&path, line).turns.into_vec();
        let shown: Vec<&Turn> = turns.iter().filter(|t| t.kind == "image").collect();
        assert_eq!(shown.len(), 1, "{turns:#?}");
        assert!(shown[0].text.ends_with(&format!("{uuid}-c1-0.png")) && std::path::Path::new(&shown[0].text).is_file());
        let _ = std::fs::remove_file(&shown[0].text);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_thread_is_named_by_its_title_and_yours_wins() {
        let path = std::env::temp_dir().join(format!("mallee-title-{}.jsonl", std::process::id()));
        let user = json!({"type": "user", "cwd": "/w", "timestamp": "t1", "message": {"content": "run ls and wc -l on README.md"}});
        let ai = |t: &str| json!({"type": "ai-title", "aiTitle": t, "sessionId": "s"});
        let write = |ls: &[serde_json::Value]| std::fs::write(&path, ls.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
        write(&[user.clone()]);
        assert_eq!(summary(&path, line, None).0.unwrap().0, "run ls and wc -l on README.md");
        write(&[user.clone(), ai("Count README lines")]);
        assert_eq!(summary(&path, line, None).0.unwrap().0, "Count README lines");
        write(&[user.clone(), json!({"type": "custom-title", "customTitle": "readme"}), ai("Count README lines")]);
        assert_eq!(summary(&path, line, None).0.unwrap().0, "readme");
        // A title generated after Home has cached the rename must not undo it.
        let (h, read) = summary(&path, line, None);
        use std::io::Write;
        writeln!(std::fs::OpenOptions::new().append(true).open(&path).unwrap(), "{}", ai("Overwrite")).unwrap();
        assert_eq!(summary(&path, line, Some((read, h.unwrap()))).0.unwrap().0, "readme");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn summary_skips_long_rows_only_when_complete() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("mallee-large-{}.jsonl", std::process::id()));
        let msg = |s: &str| json!({"type":"user","message":{"content":s}});
        let first = format!("{}\n", msg("start"));
        let mut f = std::fs::File::create(&path).unwrap();
        write!(f, "{first}{}", msg(&"x".repeat(600_000))).unwrap();
        let (h, read) = summary(&path, line, None);
        assert_eq!(read as usize, first.len());
        writeln!(f, "\n{}", msg("next")).unwrap();
        let (h, read) = summary(&path, line, Some((read, h.unwrap())));
        assert_eq!(read, f.metadata().unwrap().len());
        assert_eq!(h.unwrap().2, 2);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn its_summary_is_what_a_whole_read_says() {
        let lines = [
            json!({"type": "user", "cwd": "/w", "timestamp": "t1", "message": {"content": "fix   the retry"}}),
            json!({"type": "assistant", "timestamp": "t2", "message": {"id": "m1", "content": [{"type": "tool_use", "id": "c1", "name": "Read", "input": {"file_path": "/w/a.go"}}]}}),
            json!({"type": "user", "timestamp": "t3", "message": {"content": [{"type": "tool_result", "tool_use_id": "c1", "content": "x"}]}}),
            json!({"type": "assistant", "timestamp": "1970-01-01T00:04:00Z", "message": {"id": "m2", "model": "claude-opus-5-6", "usage": {"output_tokens": 1}, "content": [{"type": "text", "text": "Done."}]}}),
            json!({"type": "user", "timestamp": "t5", "message": {"content": "and test it"}}),
            json!({"type": "assistant", "timestamp": "1970-01-01T00:06:00Z", "message": {"id": "m3", "model": "claude-haiku-5-5", "usage": {"output_tokens": 1}, "content": [{"type": "text", "text": "Tested."}]}}),
        ];
        let path = std::env::temp_dir().join(format!("mallee-summary-{}.jsonl", std::process::id()));
        std::fs::write(&path, lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
        let whole = crate::head_of(&jsonl(&path, line).turns.into_vec());
        let (a, s, n, model, at) = summary(&path, line, None).0.unwrap();
        assert_eq!(((a, s, n), model.as_str(), at), (whole.clone(), "claude-haiku-5-5", 360));
        assert_eq!(whole, ("fix the retry".to_string(), "Tested.".to_string(), 2));
        // read as it is had: its first lines, then on from there, a line still being written last
        let text = |ls: &[serde_json::Value]| ls.iter().map(|l| l.to_string() + "\n").collect::<String>();
        std::fs::write(&path, text(&lines[..4]) + "{\"type\":\"user\",\"mess").unwrap();
        let (h, read) = summary(&path, line, None);
        assert_eq!(read as usize, text(&lines[..4]).len(), "to the last whole line");
        assert_eq!(h.as_ref().map(|h| (h.3.as_str(), h.4)), Some(("claude-opus-5-6", 240)));
        std::fs::write(&path, text(&lines)).unwrap();
        let (h, read) = summary(&path, line, Some((read, h.unwrap())));
        assert_eq!((h.map(|(a, s, n, model, at)| ((a, s, n), model, at)), read as usize), (Some((whole, "claude-haiku-5-5".into(), 360)), text(&lines).len()), "as a whole read says");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn what_you_said_while_it_worked_is_your_turn_where_it_was_taken() {
        let dir = std::env::temp_dir().join(format!("mallee-queued-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lines = [
            json!({"type": "user", "timestamp": "t1", "message": {"content": "build the tip page"}}),
            json!({"type": "assistant", "timestamp": "t2", "message": {"id": "m1", "content": [{"type": "tool_use", "id": "c1", "name": "Bash", "input": {"command": "ls"}}]}}),
            json!({"type": "queue-operation", "operation": "enqueue", "timestamp": "t3", "content": "the filters can be made even better !"}),
            json!({"type": "attachment", "timestamp": "t4", "attachment": {"type": "queued_command", "prompt": "the filters can be made even better !", "commandMode": "prompt"}}),
            json!({"type": "assistant", "timestamp": "t5", "message": {"id": "m2", "content": [{"type": "text", "text": "Filters: I agree they can go further."}]}}),
        ];
        let file = dir.join("q1.jsonl");
        std::fs::write(&file, lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
        let c = Conversation { agent: "claude", id: "q1".into(), file: file.clone(), ..Default::default() };
        let turns: Vec<(String, String)> = read(&c).into_iter().filter(|t| matches!(t.kind.as_str(), "asked" | "said")).map(|t| (t.kind, t.text)).collect();
        assert_eq!(turns, [("asked".to_string(), "build the tip page".to_string()), ("asked".into(), "the filters can be made even better !".into()), ("said".into(), "Filters: I agree they can go further.".into())]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_subagent_is_its_own_turn_and_its_transcript_its_thread() {
        let dir = std::env::temp_dir().join(format!("mallee-sub-{}", std::process::id()));
        let subs = dir.join("s1").join("subagents");
        std::fs::create_dir_all(&subs).unwrap();
        let parent = [
            json!({"type": "user", "timestamp": "t1", "message": {"content": "look into it"}}),
            json!({"type": "assistant", "timestamp": "t2", "message": {"id": "m1", "content": [{"type": "tool_use", "id": "call1", "name": "Agent", "input": {"description": "why it drops its place", "subagent_type": "Explore", "prompt": "find why"}}]}}),
            json!({"type": "user", "timestamp": "t3", "message": {"content": [{"type": "tool_result", "tool_use_id": "call1", "content": "the cause is unpark"}]}}),
        ];
        let own = [
            json!({"type": "user", "isSidechain": true, "timestamp": "t2", "message": {"content": "find why"}}),
            json!({"type": "assistant", "isSidechain": true, "timestamp": "t2", "message": {"id": "s1", "content": [{"type": "tool_use", "id": "r1", "name": "Read", "input": {"file_path": "/w/review.rs"}}]}}),
            json!({"type": "assistant", "isSidechain": true, "timestamp": "t3", "message": {"id": "s2", "content": [{"type": "tool_use", "id": "h1", "name": "SubagentHandback", "input": {"message": "The cause is unpark."}}]}}),
        ];
        let write = |p: &std::path::Path, ls: &[Value]| std::fs::write(p, ls.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
        let file = dir.join("s1.jsonl");
        write(&file, &parent);
        write(&subs.join("agent-a1.jsonl"), &own);
        std::fs::write(subs.join("agent-a1.meta.json"), json!({"agentType": "Explore", "toolUseId": "call1"}).to_string()).unwrap();
        let c = Conversation { agent: "claude", id: "s1".into(), file: file.clone(), ..Default::default() };
        let turns = read(&c);
        let sub = turns.iter().find(|t| t.kind == "sub").expect("the Agent call is a sub turn");
        assert_eq!((sub.from.as_str(), sub.text.as_str(), sub.status.as_str()), ("Explore", "why it drops its place", "ok"));
        assert!(sub.note.ends_with("agent-a1.jsonl"), "{}", sub.note);
        // its own thread: what it was asked, what it did, what it found; answered, so not at work
        let (thread, running) = crate::sub_thread(sub);
        let kinds: Vec<&str> = thread.iter().map(|t| t.kind.as_str()).collect();
        assert_eq!(kinds, ["asked", "tool", "said"]);
        assert_eq!(thread[2].text, "The cause is unpark.");
        assert!(!running);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_question_is_answered_and_a_commit_made_is_said() {
        let mut ctx = Ctx::default();
        for e in [
            json!({"type": "assistant", "timestamp": "t1", "message": {"id": "m1", "content": [{"type": "tool_use", "id": "q1", "name": "AskUserQuestion", "input": {"questions": [{"question": "Which?", "options": [{"label": "A"}, {"label": "B"}]}]}}]}}),
            json!({"type": "user", "timestamp": "t2", "toolUseResult": {"questions": [{"question": "Which?"}], "answers": {"Which?": "B"}}, "message": {"content": [{"type": "tool_result", "tool_use_id": "q1", "content": "B"}]}}),
            json!({"type": "assistant", "timestamp": "t3", "message": {"id": "m2", "content": [{"type": "tool_use", "id": "c1", "name": "Bash", "input": {"command": "git commit -m fix"}}]}}),
            json!({"type": "user", "timestamp": "t4", "message": {"content": [{"type": "tool_result", "tool_use_id": "c1", "content": "[main 1a2b3c4] fix\n 1 file changed"}]}}),
            json!({"type": "attachment", "timestamp": "t5", "attachment": {"type": "queued_command", "prompt": "<task-notification> done", "commandMode": "prompt"}}),
            // an answer given with a picture pasted beside it
            json!({"type": "assistant", "timestamp": "t6", "message": {"id": "m3", "content": [{"type": "tool_use", "id": "q2", "name": "AskUserQuestion", "input": {"questions": [{"question": "Next?"}]}}]}}),
            json!({"type": "user", "timestamp": "t7", "toolUseResult": {"questions": [{"question": "Next?"}], "answers": {"Next?": "this"}}, "message": {"content": [
                {"type": "tool_result", "tool_use_id": "q2", "content": "this"}, {"type": "image", "source": {"type": "url"}}]}}),
        ] {
            line(&e, &mut ctx);
        }
        let kinds: Vec<&str> = ctx.turns.iter().map(|t| t.kind.as_str()).collect();
        assert_eq!(kinds, ["question", "answer", "tool", "commit", "question", "answer"], "a task notification is not yours");
        assert_eq!((ctx.turns[0].answer.as_str(), ctx.turns[1].text.as_str(), ctx.turns[1].question), ("B", "B", 1));
        assert_eq!((ctx.turns[2].name.as_str(), ctx.turns[3].hash.as_str(), ctx.turns[3].subject.as_str()), ("Bash", "1a2b3c4", "fix"));
    }

    #[test]
    fn questions_asked_together_keep_their_order_their_choices_and_whose_words_an_answer_is() {
        let questions = json!([
            {"question": "Which database?", "options": [{"label": "SQLite (Recommended)", "description": "One file"}, {"label": "Postgres", "description": ""}]},
            {"question": "Which checks?", "multiSelect": true, "options": [{"label": "Unit, fast"}, {"label": "Lint"}, {"label": "Types"}]},
            {"question": "Which first?", "options": [{"label": "The app"}, {"label": "The host"}]},
            {"question": "Anything else?", "multiSelect": true, "options": [{"label": "Docs"}, {"label": "Shots"}]},
            {"question": "When?", "options": [{"label": "Now"}, {"label": "Later"}]}]);
        let ask = json!({"type": "assistant", "timestamp": "t1", "message": {"id": "m1", "content": [{"type": "tool_use", "id": "q1", "name": "AskUserQuestion", "input": {"questions": questions}}]}});
        let result = |result: Value, error: bool| json!({"type": "user", "timestamp": "t2", "toolUseResult": result, "message": {"content": [{"type": "tool_result", "tool_use_id": "q1", "is_error": error, "content": "x"}]}});
        let read = |events: &[&Value]| {
            let mut ctx = Ctx::default();
            for e in events { line(e, &mut ctx); }
            ctx.turns.into_vec()
        };
        let t = read(&[&ask, &result(json!({"questions": questions, "answers": {"Which first?": "The app, then the host", "Which database?": "SQLite (Recommended)",
            "Which checks?": "Unit, fast, Types", "Anything else?": "Docs, and a word on keys", "When?": ""}}), false)]);
        let asked: Vec<_> = t.iter().filter(|t| t.kind == "question").map(|t| (t, t.asking.as_deref().unwrap())).collect();
        assert!(asked.iter().enumerate().all(|(i, (_, a))| (a.call.as_str(), a.place, a.of) == ("q1", i + 1, 5)), "{asked:?}");
        assert_eq!((asked[0].0.options[0].as_str(), &asked[0].1.notes[..]), ("SQLite (Recommended)", &["One file".to_string(), String::new()][..]));
        assert!(asked[1].1.notes.is_empty() && asked[1].1.many && !asked[2].1.many);
        let answers: Vec<_> = asked.iter().map(|(t, a)| (t.answer.as_str(), &a.picked[..], a.own.as_str())).collect();
        assert_eq!(answers, [
            ("SQLite (Recommended)", &[1][..], ""),
            ("Unit, fast, Types", &[1, 3][..], ""),
            ("The app, then the host", &[][..], "The app, then the host"),
            ("Docs, and a word on keys", &[][..], ""),
            ("", &[][..], "")]);
        assert_eq!(t.iter().filter(|t| t.kind == "answer").map(|t| t.question).collect::<Vec<_>>(), [1, 2, 3, 4], "each to its own, none for the one left out");
        // not answered yet, refused, or stopped at: no answer
        for events in [vec![&ask], vec![&ask, &result(json!("User rejected tool use"), true)], vec![&ask, &result(json!("Error: [Request interrupted by user]"), true)]] {
            let t = read(&events);
            assert!(t.iter().all(|t| t.kind != "answer" && t.answer.is_empty() && t.asking.as_ref().is_none_or(|a| a.picked.is_empty() && a.own.is_empty())), "{t:?}");
        }
    }

    #[test]
    fn base64_reads_back() {
        assert_eq!(unbase64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(unbase64("aGk").unwrap(), b"hi");
        assert!(unbase64("a$b").is_none());
    }

    #[test]
    fn claudes_own_notes_are_not_yours() {
        let said = |c: Value| typed(&json!({"type": "user", "message": {"content": c}}));
        assert_eq!(said(json!([{"type": "text", "text": "[Request interrupted by user for tool use]"}])), "");
        assert_eq!(said(json!("This session is being continued from a previous conversation...")), "");
        assert_eq!(said(json!("fix it")), "fix it");
    }

    #[test]
    fn a_resumed_turns_placeholder_is_no_reply() {
        let mut ctx = Ctx::default();
        line(&json!({"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"No response requested."}]}}), &mut ctx);
        assert!(ctx.turns.is_empty());
    }

    #[test]
    fn an_edit_keeps_its_hunks() {
        let mut ctx = Ctx::default();
        ctx.call("e", Turn::default());
        line(&json!({"type":"user","toolUseResult":{"structuredPatch":[{"oldStart":1,"oldLines":2,"newStart":1,"newLines":2,"lines":[" a","-b","+c"]}]},
            "message":{"content":[{"type":"tool_result","tool_use_id":"e","content":"ok"}]}}), &mut ctx);
        assert_eq!(ctx.turns[0].patch, "@@ -1,2 +1,2 @@\n a\n-b\n+c");
        ctx.call("w", Turn::default());
        line(&json!({"type":"user","toolUseResult":{"type":"create","content":"# notes\n- a\n","structuredPatch":[]},
            "message":{"content":[{"type":"tool_result","tool_use_id":"w","content":"ok"}]}}), &mut ctx);
        assert_eq!(ctx.turns[1].patch, "@@ -0,0 +1,2 @@\n+# notes\n+- a");
    }

    #[test]
    fn structured_patch_counts_survive_clipping() {
        let mut ctx = Ctx::default();
        ctx.call("e", Turn::default());
        ctx.patch("e", &[json!({"lines":vec!["+added"; crate::PATCH_LINES - 1]})]);
        assert!(ctx.turns[0].truncated_patch_totals.is_none());
        ctx.patch("e", &[json!({"lines":["-was",format!("+{}", "a".repeat(400)), "+more"]})]);
        assert_eq!(ctx.turns[0].truncated_patch_totals.as_deref(), Some(&(2, 1)));
    }

    #[test]
    fn stopping_a_tool_is_an_interruption_not_a_rejection() {
        let mut ctx = Ctx::default();
        ctx.call("c", Turn { kind: "tool".into(), ..Default::default() });
        line(&json!({"type":"user","toolUseResult":"User rejected tool use","message":{"content":[{"type":"tool_result","tool_use_id":"c","is_error":true,
            "content":"The user doesn't want to proceed with this tool use. The tool use was rejected."}]}}), &mut ctx);
        line(&json!({"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}), &mut ctx);
        assert_eq!(ctx.turns[0].status, "interrupted");
    }

    #[test]
    fn a_claude_that_tells_a_stopped_call_from_a_refused_one_is_believed() {
        let status = |version: Value, correction: &str| {
            let mut ctx = Ctx::default();
            ctx.call("c", Turn { kind: "tool".into(), ..Default::default() });
            line(&json!({"type":"user","version":version,"toolUseResult":"User rejected tool use","message":{"content":[{"type":"tool_result","tool_use_id":"c","is_error":true,
                "content":format!("The user doesn't want to proceed with this tool use. The tool use was rejected.{correction}")}]}}), &mut ctx);
            line(&json!({"type":"user","version":version,"message":{"content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}), &mut ctx);
            ctx.turns[0].status.clone()
        };
        let stopped = " Correction to the text above: this call was stopped while running, not refused before it ran.";
        for new in ["2.1.351", "2.1.355", "2.2.0", "3.0.1"] {
            assert_eq!((status(json!(new), ""), status(json!(new), stopped)), ("rejected".into(), "interrupted".into()), "{new}");
        }
        for old in [json!("2.1.350"), json!("2.1.99"), json!("2.0.400"), json!("2.1"), json!("new"), Value::Null] {
            assert_eq!((status(old.clone(), ""), status(old.clone(), stopped)), ("interrupted".into(), "interrupted".into()), "{old}");
        }
    }

    #[test]
    fn a_protocol_refusal_is_a_decision_not_an_error_message() {
        let result = |id: &str| json!({"type":"tool_result","tool_use_id":id,"is_error":true,"content":"Please leave it alone."});
        let mut ctx = Ctx::default();
        for id in ["no", "failed", "other", "accepted", "rule"] {
            ctx.call(id, Turn { kind: "tool".into(), ..Default::default() });
        }
        let mut row = json!({"type":"user","permissionDecision":{"decision":"reject","source":"user_reject"},
            "message":{"content":[result("no")]}});
        line(&row, &mut ctx);
        // A decision on a whole message cannot identify one of several calls.
        row["message"]["content"] = json!([result("failed"), result("other")]);
        line(&row, &mut ctx);
        row["permissionDecision"] = json!({"decision":"accept","source":"user_temporary"});
        row["message"]["content"] = json!([result("accepted")]);
        line(&row, &mut ctx);
        row["permissionDecision"] = json!({"decision":"reject","source":"config"});
        row["message"]["content"] = json!([result("rule")]);
        line(&row, &mut ctx);
        let outcomes = ctx.turns.iter().map(|t| (t.status.as_str(), t.refused_by_user)).collect::<Vec<_>>();
        assert_eq!(outcomes, [("rejected", true), ("error", false), ("error", false), ("error", false), ("rejected", false)]);
    }

    #[test]
    fn declining_a_permission_is_not_a_failed_command() {
        let mut ctx = Ctx::default();
        ctx.call("c", Turn::default());
        line(&json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"c","is_error":true,
            "content":"The user doesn't want to proceed with this tool use. The tool use was rejected."}]}}), &mut ctx);
        assert_eq!(ctx.turns[0].status, "rejected");
        assert!(!ctx.turns[0].refused_by_user);
    }

    #[test]
    fn what_was_said_at_its_plan_is_a_message() {
        let refused = |name: &str, said: &str| {
            let mut ctx = Ctx::default();
            line(&json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"p","name":name,"input":{"plan":"# Beds"}}]}}), &mut ctx);
            line(&json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"p","is_error":true,
                "content":format!("The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it was a file edit, the new_string was NOT written to the file).{said}")}]}}), &mut ctx);
            ctx.turns.iter().map(|t| (t.kind.clone(), t.status.clone(), if t.kind == "asked" { t.text.clone() } else { String::new() })).collect::<Vec<_>>()
        };
        let row = |kind: &str, status: &str, text: &str| (kind.to_string(), status.to_string(), text.to_string());
        let words = " To tell you how to proceed, the user said:\nWhich tap?\nThe north one?";
        assert_eq!(refused("ExitPlanMode", words), [row("tool", "rejected", ""), row("asked", "", "Which tap?\nThe north one?")]);
        assert_eq!(refused("ExitPlanMode", " STOP what you are doing and wait for the user to tell you how to proceed."), [row("tool", "rejected", "")]);
        assert_eq!(refused("Bash", words).len(), 1);
    }

    #[test]
    fn reads_a_turn() {
        let mut ctx = Ctx::default();
        for e in [
            json!({"type": "user", "cwd": "/w", "timestamp": "t1", "message": {"content": "fix it"}}),
            json!({"type": "assistant", "timestamp": "2026-12-06T17:28:05.938Z", "message": {"id": "m1", "model": "claude-haiku-5-5", "content": [
                {"type": "thinking", "thinking": "look first"},
                {"type": "tool_use", "id": "c1", "name": "Read", "input": {"file_path": "/w/a.txt"}}],
                "usage": {"input_tokens": 3, "output_tokens": 9, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 5}}}),
            json!({"type": "user", "timestamp": "2026-12-06T17:28:06.565Z", "message": {"content": [{"type": "tool_result", "tool_use_id": "c1", "is_error": false, "content": "one\ntwo"}]}}),
            json!({"type": "assistant", "message": {"id": "m2", "content": [{"type": "text", "text": "done"}]}}),
            json!({"type": "system", "subtype": "turn_duration", "durationMs": 2112}),
            json!({"type": "system", "subtype": "compact_boundary", "compactMetadata": {"preTokens": 367018, "postTokens": 49413}}),
            json!({"type": "user", "isMeta": true, "message": {"content": "<local-command-caveat>The command below was run</local-command-caveat>"}}),
            json!({"type": "user", "message": {"content": "<command-name>/model</command-name>\n<command-message>model</command-message>\n<command-args>opus</command-args>"}}),
            json!({"type": "user", "message": {"content": "<local-command-stdout>Set model to Opus</local-command-stdout>"}}),
            json!({"type": "user", "message": {"content": "<pasted_content id=\"ab\">\nRead it\n</pasted_content id=\"ab\">"}}),
            json!({"type": "user", "message": {"content": "<hc from=\"t5\">/model opus</hc>"}}),
            json!({"type": "user", "entrypoint": "sdk-cli", "message": {"content": "Name this chat"}}),
        ] {
            line(&e, &mut ctx);
        }
        let kinds: Vec<&str> = ctx.turns.iter().map(|t| t.kind.as_str()).collect();
        assert_eq!(kinds, ["asked", "thought", "tool", "said", "took", "compacted", "command", "asked", "asked"]);
        assert_eq!((ctx.turns[4].text.as_str(), ctx.turns[6].text.as_str(), ctx.turns[6].note.as_str()), ("2112", "/model opus", "Set model to Opus"));
        // compacted, it holds what is left: the last usage says so
        assert_eq!((ctx.turns[5].text.as_str(), ctx.turns[5].usage.as_ref().map(|u| u.input)), ("367018", Some(49413)));
        assert_eq!(ctx.turns[7].text, "Read it");
        assert_eq!(ctx.turns[8].text, "/model opus");
        assert_eq!(ctx.turns[2].text, "Read a.txt");
        assert_eq!(ctx.turns[2].status, "ok");
        assert_eq!((ctx.turns[2].output.as_str(), ctx.turns[2].lines, ctx.turns[2].took), ("one\ntwo", 2, 627));
        assert_eq!(ctx.turns[2].usage.as_ref().unwrap().cache_read, 100);
        assert_eq!(ctx.cwd, "/w");
        assert_eq!(name_of("/Users/x/src/a.b"), "-Users-x-src-a-b");
    }
}
