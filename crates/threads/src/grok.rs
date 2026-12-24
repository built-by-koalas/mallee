//! grok (xAI's Grok Build CLI): ~/.grok/sessions/<the folder, URL-encoded>/<id>/updates.jsonl
//! ($GROK_HOME in place of ~/.grok), a line for each update of the session
//! as ACP has them, wrapped with when it was written:
//!
//! {"timestamp":<secs>,"method":"session/update","params":{"sessionId":…,"update":{…}}}
//!
//! An update is a piece of what you said (user_message_chunk), of what it
//! said (agent_message_chunk) or thought (agent_thought_chunk), each a chunk
//! of a message that the next chunks go on; a tool it calls (tool_call, with
//! an id, a title and what it was given); or how a call went
//! (tool_call_update). summary.json beside it names the model.
//!
//! A grok that runs through its agent host (the [unified] build) keeps its
//! sessions in the host's own database instead. The folder then has only
//! prompt_history.jsonl, a line for each thing you said with its session
//! and when. The host writes each session's transcript as JSONL, a message a line
//! as claude's are ({"role":"user"|"assistant","message":{"content":[text, tool_use…]}}),
//! at ~/.grok/agent-host/projects/<the folder, each other character a ->/agent-transcripts/
//! <id>/<id>.jsonl; when it began and its model are in agent-host/sessions/<id>/. Where a
//! session has no transcript there, it is read as `grok export <id>` prints it: markdown,
//! ## User, ## Assistant and ## Tools (- Read: a.txt) by turns.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Conversation, Ctx, Turn, Usage, head_of, home, jsonl, mtime};

fn grok_home() -> PathBuf {
    std::env::var_os("GROK_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".grok"))
}

fn base() -> PathBuf {
    grok_home().join("sessions")
}

/// Where the agent host keeps a folder's transcripts: the folder with each character
/// that is not a letter or digit a -, the leading one dropped.
fn transcripts(cwd: &str) -> PathBuf {
    let name: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    grok_home().join("agent-host").join("projects").join(name.trim_start_matches('-')).join("agent-transcripts")
}

/// A line of an agent host transcript: what you said (inside its <user_query>), what it
/// said, and each tool it called (done once anything comes after it: the transcript keeps no results).
pub(crate) fn host_line(v: &Value, ctx: &mut Ctx) {
    let role = v["role"].as_str().unwrap_or("");
    for part in v["message"]["content"].as_array().into_iter().flatten() {
        match (role, part["type"].as_str().unwrap_or("")) {
            ("user", "text") => {
                let t = part["text"].as_str().unwrap_or("");
                let asked = t.split_once("<user_query>").and_then(|(_, rest)| rest.rsplit_once("</user_query>")).map_or(t, |(q, _)| q).trim();
                if !asked.is_empty() && !asked.starts_with('<') {
                    ctx.push(Turn { kind: "asked".into(), text: asked.into(), ..Default::default() });
                }
            }
            ("assistant", "text") => {
                let t = part["text"].as_str().unwrap_or("").trim();
                if !t.is_empty() {
                    ctx.push(Turn { kind: "said".into(), text: t.into(), ..Default::default() });
                }
            }
            // a subagent it sends (Cursor's Task, reached through CallDynamicTool): its own turn, its
            // prompt kept in output until read() finds the transcript that begins with it
            ("assistant", "tool_use") if part["name"] == "CallDynamicTool" && part["input"]["toolName"] == "Task" => {
                let a = &part["input"]["arguments"];
                let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
                let from = if s("subagent_type").is_empty() { "agent".into() } else { s("subagent_type") };
                ctx.call(part["id"].as_str().unwrap_or(""), Turn { kind: "sub".into(), text: s("description"), from, output: s("prompt"), ..Default::default() });
            }
            ("assistant", "tool_use") => {
                let id = part["id"].as_str().unwrap_or("");
                let (name, input) = (part["name"].as_str().unwrap_or("tool"), &part["input"]);
                let plan = input["plan"].as_str().filter(|p| name == "CreatePlan" && !p.trim().is_empty()).map(Into::into);
                ctx.call(id, Turn { kind: "tool".into(), text: super::tool(name, input), name: name.into(), file: input["path"].as_str().unwrap_or("").into(), plan, ..Default::default() });
            }
            _ => {}
        }
    }
}

/// An agent host session's own folder: its meta.json (when it began) and its model.
fn host_session(id: &str) -> PathBuf {
    grok_home().join("agent-host").join("sessions").join(id)
}

fn metadata(id: &str) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(host_session(id).join("meta.json")).ok()?).ok()
}

fn usage(id: &str) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(host_session(id).join("usage.json")).ok()?).ok()
}

/// Every session's usage.json.
pub(crate) fn counts() -> Vec<PathBuf> {
    let dir = grok_home().join("agent-host").join("sessions");
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|d| d.path().join("usage.json")).filter(|p| p.exists()).collect()
}

/// The session a usage.json is of, its folder, and what each of its turns took.
/// None: it can't be read now.
pub(crate) fn counted(file: &Path) -> Option<(String, String, Vec<Value>)> {
    let id = file.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let turns = usage(&id)?["turns"].as_array().cloned().unwrap_or_default();
    let cwd = metadata(&id).and_then(|m| m["workspacePaths"][0].as_str().map(String::from)).unwrap_or_default();
    Some((id, cwd, turns))
}

/// What a turn was given that didn't come from the cache: grok's input is all of it, the cached and what went into the cache
/// with it, unless its total says that they stand beside it.
pub(crate) fn fresh(turn: &Value) -> u64 {
    let n = |k: &str| turn[k].as_u64().unwrap_or(0);
    let (input, cached) = (n("inputTokens"), n("cachedReadTokens") + n("cacheCreationTokens"));
    if turn["totalTokens"].as_u64().is_some_and(|t| t == input + cached + n("outputTokens")) && cached > 0 { input } else { input.saturating_sub(cached) }
}

/// A folder as grok names its sessions' folder: URL-encoded.
fn encoded(cwd: &str) -> String {
    cwd.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A chunk goes on the turn before it when that is a chunk of the same kind, else begins one.
fn chunk(ctx: &mut Ctx, kind: &str, text: &str, at: &str) {
    if text.is_empty() {
        return;
    }
    match ctx.turns.last_mut() {
        Some(last) if last.kind == kind => last.text.push_str(text),
        _ => {
            ctx.push(Turn { kind: kind.into(), text: text.into(), at: at.into(), ..Default::default() });
        }
    }
}

fn line(v: &Value, ctx: &mut Ctx) {
    let update = &v["params"]["update"];
    let at = v["timestamp"].as_i64().map(crate::turn::rfc3339).unwrap_or_default();
    let text = update["content"]["text"].as_str().unwrap_or("");
    match update["sessionUpdate"].as_str().unwrap_or("") {
        "user_message_chunk" => chunk(ctx, "asked", text, &at),
        "agent_message_chunk" => chunk(ctx, "said", text, &at),
        "agent_thought_chunk" => chunk(ctx, "thought", text, &at),
        "tool_call" => {
            // what it did, as it titles it; its kind when it gives no title
            let title = update["title"].as_str().filter(|t| !t.is_empty()).or(update["kind"].as_str()).unwrap_or("tool");
            let mut c = title.chars();
            let said: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
            let id = update["toolCallId"].as_str().unwrap_or("");
            ctx.call(id, Turn { kind: "tool".into(), text: said, at, ..Default::default() });
            if let Some(status) = update["status"].as_str().filter(|s| matches!(*s, "completed" | "failed")) {
                ctx.result(id, status == "failed");
            }
        }
        "tool_call_update" => {
            if let Some(status) = update["status"].as_str().filter(|s| matches!(*s, "completed" | "failed")) {
                ctx.result(update["toolCallId"].as_str().unwrap_or(""), status == "failed");
            }
        }
        _ => {}
    }
}

/// Each reply's usage from the host's usage.json: its n-th turn's (turnNumber n) on the last turn of the n-th
/// reply, the model it ran on with it.
/// ponytail: turns matched by count; a turn usage.json keeps that the transcript has no words for (an
/// interrupted one) shifts the rest by one. Matched by time (endedAt) if that shows.
fn by_turn(turns: &mut [Turn], usage: &Value) {
    let asks: Vec<usize> = turns.iter().enumerate().filter(|(_, t)| t.kind == "asked").map(|(i, _)| i).collect();
    for u in usage["turns"].as_array().into_iter().flatten() {
        let Some(k) = u["turnNumber"].as_u64().and_then(|n| (n as usize).checked_sub(1)) else { continue };
        let Some(&a) = asks.get(k) else { continue };
        let end = asks.get(k + 1).copied().unwrap_or(turns.len());
        let Some(last) = (a + 1..end).rev().find(|&i| turns[i].kind == "said") else { continue };
        let n = |key: &str| u[key].as_u64().unwrap_or(0);
        // the transcript line has no time; resume keeps a chosen model only where the reply that names it says when
        if turns[last].at.is_empty()
            && let Some(at) = u["endedAt"].as_str().filter(|at| crate::seconds(at).is_some())
        {
            turns[last].at = at.to_string();
        }
        turns[last].usage = Some(Box::new(Usage {
            model: u["primaryModelId"].as_str().unwrap_or("").to_string(),
            input: fresh(u),
            out: n("outputTokens"),
            cache_read: n("cachedReadTokens"),
            cache_write: n("cacheCreationTokens"),
            ..Default::default()
        }));
    }
}

/// The model a session's summary names.
fn model_of(dir: &std::path::Path) -> String {
    let v: Value = std::fs::read_to_string(dir.join("summary.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    ["model_id", "modelId", "model"].iter().find_map(|k| v[k].as_str()).unwrap_or("").to_string()
}

/// A session as `grok export` prints it, as turns: what a tool did is said as its line is
/// (Read: /x/a.txt is Read a.txt, Execute: ls (why) is Ran ls).
fn exported(markdown: &str) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    let mut kind = "";
    let push = |kind: &str, text: String, turns: &mut Vec<Turn>| {
        let n = turns.len() as u64 + 1;
        turns.push(Turn { n, kind: kind.into(), text, ..Default::default() });
    };
    for l in markdown.lines() {
        match l {
            "## User" => kind = "asked",
            "## Assistant" => kind = "said",
            "## Tools" => kind = "tool",
            _ if kind == "tool" => {
                let Some((what, on)) = l.strip_prefix("- ").and_then(|t| t.split_once(": ")) else { continue };
                let text = match what {
                    "Execute" => format!("Ran {}", on.rsplit_once(" (").filter(|(_, why)| why.ends_with(')')).map_or(on, |(cmd, _)| cmd)),
                    "Read" | "Edit" | "Write" | "Delete" => format!("{} {}", if what == "Edit" { "Edited" } else if what == "Write" { "Wrote" } else if what == "Delete" { "Deleted" } else { "Read" }, on.rsplit('/').next().unwrap_or(on)),
                    _ => format!("{what} {on}"),
                };
                push("tool", text, &mut turns);
                if let Some(t) = turns.last_mut() {
                    t.status = "ok".into();
                }
            }
            _ if kind.is_empty() => {}
            _ => match turns.last_mut() {
                Some(last) if last.kind == kind && !(last.text.is_empty() && l.is_empty()) => {
                    last.text.push('\n');
                    last.text.push_str(l);
                }
                Some(last) if last.kind == kind => {}
                _ if !l.trim().is_empty() => push(kind, l.to_string(), &mut turns),
                _ => {}
            },
        }
        // a heading begins a turn of its own, even after one of its kind
        if matches!(l, "## User" | "## Assistant") {
            push(kind, String::new(), &mut turns);
        }
    }
    turns.retain(|t| !t.text.trim().is_empty());
    for (i, t) in turns.iter_mut().enumerate() {
        t.n = i as u64 + 1;
        t.text = t.text.trim().to_string();
    }
    turns
}

/// What `grok export` last printed of each session, and when it was asked: an export takes
/// over a second, and a conversation followed is read every second.
static EXPORTS: std::sync::Mutex<Option<std::collections::HashMap<String, (std::time::Instant, Vec<Turn>)>>> = std::sync::Mutex::new(None);

fn export(id: &str) -> Vec<Turn> {
    if let Some((at, turns)) = EXPORTS.lock().unwrap().get_or_insert_with(Default::default).get(id)
        && at.elapsed() < std::time::Duration::from_secs(3) {
            return turns.clone();
        }
    let out = std::process::Command::new("grok").args(["export", id]).current_dir(std::env::temp_dir()).stdin(std::process::Stdio::null()).output();
    let turns = out.ok().filter(|o| o.status.success()).map(|o| exported(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default();
    let mut exports = EXPORTS.lock().unwrap();
    let exports = exports.get_or_insert_with(Default::default);
    exports.retain(|_, (at, _)| at.elapsed() < std::time::Duration::from_secs(3));
    exports.insert(id.to_string(), (std::time::Instant::now(), turns.clone()));
    turns
}

/// The sessions a folder's prompt_history.jsonl names: each with what was first said in it,
/// how many things were, and when the last was.
fn prompted(cwd: &str) -> Vec<Conversation> {
    let file = base().join(encoded(cwd)).join("prompt_history.jsonl");
    let mut by_id: Vec<Conversation> = Vec::new();
    for l in std::fs::read_to_string(&file).unwrap_or_default().lines() {
        let v: Value = serde_json::from_str(l).unwrap_or_default();
        let (Some(id), Some(prompt)) = (v["session_id"].as_str(), v["prompt"].as_str()) else { continue };
        let at = v["timestamp"].as_str().and_then(crate::turn::seconds).unwrap_or(0);
        match by_id.iter_mut().find(|c| c.id == id) {
            Some(c) => {
                c.turns += 1;
                c.active = c.active.max(at);
            }
            None => by_id.push(Conversation { agent: "grok", id: id.into(), file: file.clone(), cwd: cwd.into(), active: at, asked: super::one_line(prompt), said: String::new(), turns: 1, model: String::new(), ..Default::default() }),
        }
    }
    by_id
}

/// When a session began, where its file is the folder's prompt history (shared by every
/// session there, so its own dates say nothing): its first prompt's time.
pub fn begun(c: &Conversation) -> Option<i64> {
    if c.file.file_name().is_some_and(|n| n != "prompt_history.jsonl") {
        // an agent host transcript: its session's meta says when it began
        return metadata(&c.id)?["createdAtMs"].as_i64().map(|ms| ms / 1000);
    }
    std::fs::read_to_string(&c.file).ok()?.lines().find_map(|l| {
        let v: Value = serde_json::from_str(l).ok()?;
        (v["session_id"].as_str() == Some(c.id.as_str())).then(|| v["timestamp"].as_str().and_then(crate::turn::seconds)).flatten()
    })
}

pub fn list(cwds: &[String]) -> Vec<Conversation> {
    let mut out: Vec<Conversation> = Vec::new();
    for cwd in cwds {
        // the agent host's transcripts, read as files; a session with none, by its prompts
        for d in std::fs::read_dir(transcripts(cwd)).into_iter().flatten().flatten() {
            let id = d.file_name().to_string_lossy().into_owned();
            let file = d.path().join(format!("{id}.jsonl"));
            let Some((asked, said, turns, ..)) = super::file_head(&file, host_line) else { continue };
            let meta = metadata(&id).unwrap_or_default();
            let asked = super::named(meta["title"].as_str().unwrap_or_default(), asked);
            let mut model = std::fs::read_to_string(host_session(&id).join("grok-session-model")).unwrap_or_default().trim().to_string();
            if model.is_empty() && let Some(u) = usage(&id) {
                model = u["turns"].as_array().into_iter().flatten()
                    .filter(|v| v["turnNumber"].as_u64().is_some_and(|n| n > 0 && n <= turns))
                    .max_by_key(|v| v["turnNumber"].as_u64())
                    .and_then(|v| v["primaryModelId"].as_str()).unwrap_or_default().into();
            }
            out.push(Conversation { agent: "grok", id, active: mtime(&file), file, cwd: cwd.clone(), asked, said, turns, model, ..Default::default() });
        }
        let have: Vec<String> = out.iter().map(|c| c.id.clone()).collect();
        out.extend(prompted(cwd).into_iter().filter(|c| !have.contains(&c.id)));
        let Ok(dir) = std::fs::read_dir(base().join(encoded(cwd))) else { continue };
        for d in dir.flatten() {
            let file = d.path().join("updates.jsonl");
            if !file.exists() {
                continue;
            }
            let ctx = jsonl(&file, line);
            if ctx.turns.is_empty() {
                continue;
            }
            let (asked, said, turns) = head_of(ctx.turns.iter().as_slice());
            out.push(Conversation { agent: "grok", id: d.file_name().to_string_lossy().into_owned(), active: mtime(&file), file, cwd: cwd.clone(), asked, said, turns, model: model_of(&d.path()), ..Default::default() });
        }
    }
    super::save_kept();
    out
}

pub fn read(c: &Conversation) -> Vec<Turn> {
    if c.file.file_name().is_some_and(|n| n == "prompt_history.jsonl") {
        // its transcript, where the host has written one since it was listed; else its export
        let file = transcripts(&c.cwd).join(&c.id).join(format!("{}.jsonl", c.id));
        let mut turns = if file.exists() { host(&file) } else { export(&c.id) };
        said_at(&mut turns, &file_of_prompts(&c.cwd), &c.id);
        return turns;
    }
    if c.file.parent().and_then(|p| p.parent()).is_some_and(|p| p.ends_with("agent-transcripts")) {
        let mut turns = host(&c.file);
        said_at(&mut turns, &file_of_prompts(&c.cwd), &c.id);
        return turns;
    }
    jsonl(&c.file, line).turns.into_vec()
}

fn file_of_prompts(cwd: &str) -> PathBuf {
    base().join(encoded(cwd)).join("prompt_history.jsonl")
}

/// A host's transcript has no time on a line, but the folder's prompt history says when each thing was said: in order,
/// and only where the words are the same (a command of its own is in the one and not the other).
fn said_at(turns: &mut [Turn], history: &Path, id: &str) {
    let history = std::fs::read_to_string(history).unwrap_or_default();
    let mut lines = history.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|v| v["session_id"] == id);
    for t in turns.iter_mut().filter(|t| t.kind == "asked" && t.at.is_empty()) {
        if let Some(v) = lines.by_ref().find(|v| v["prompt"].as_str().is_some_and(|p| p.trim() == t.text)) {
            t.at = v["timestamp"].as_str().unwrap_or_default().into();
        } else {
            return;
        }
    }
}

/// An agent host transcript's turns: a call it made is done once something follows it; the last, with
/// nothing after it yet, still runs.
fn host(file: &Path) -> Vec<Turn> {
    let mut turns = jsonl(file, host_line).turns.into_vec();
    // each turn's model and what it took, as the host's usage.json keeps them by turn
    let id = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(u) = usage(&id) {
        by_turn(&mut turns, &u);
    }
    let n = turns.len();
    for t in turns.iter_mut().take(n.saturating_sub(1)).filter(|t| t.kind == "tool" && t.status.is_empty()) {
        t.status = "ok".into();
    }
    // each subagent's transcript, beside it in subagents/: the one that begins with what it was sent
    if turns.iter().any(|t| t.kind == "sub") {
        let dir = file.parent().map(|d| d.join("subagents")).unwrap_or_default();
        let children: Vec<(PathBuf, String)> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).map(|p| {
            let asked = jsonl(&p, host_line).turns.into_vec().into_iter().find(|t| t.kind == "asked").map(|t| t.text).unwrap_or_default();
            (p, asked)
        }).collect();
        for t in turns.iter_mut().filter(|t| t.kind == "sub") {
            if let Some((p, _)) = children.iter().find(|(_, asked)| !asked.is_empty() && *asked == t.output.trim()) {
                t.to = p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                t.note = format!("grok:{}", p.display());
                t.output.clear();
            }
        }
    }
    turns
}

/// A subagent's own thread, from its transcript, and whether it is done (the host writes turn_ended).
pub fn sub_turns(file: &Path) -> (Vec<Turn>, bool) {
    let done = std::fs::read_to_string(file).is_ok_and(|f| f.contains("\"turn_ended\""));
    (jsonl(file, host_line).turns.into_vec(), done)
}

pub fn resume(c: &Conversation) -> Vec<String> {
    vec!["grok".into(), "--resume".into(), c.id.clone()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reply_says_the_model_its_turn_ran_on() {
        let t = |kind: &str| Turn { kind: kind.into(), ..Default::default() };
        let mut turns = vec![t("asked"), t("tool"), t("said"), t("asked"), t("said")];
        let u = serde_json::json!({"turns": [
            {"turnNumber": 1, "primaryModelId": "grok-5", "outputTokens": 40},
            {"turnNumber": 2, "primaryModelId": "grok-5-fast", "outputTokens": 9}]});
        by_turn(&mut turns, &u);
        let m = |i: usize| turns[i].usage.as_ref().map(|u| (u.model.clone(), u.out));
        assert_eq!((m(2), m(4), m(1)), (Some(("grok-5".into(), 40)), Some(("grok-5-fast".into(), 9)), None));
    }

    #[test]
    fn what_was_said_to_it_says_when() {
        let file = std::env::temp_dir().join(format!("mallee-grok-said-{}.jsonl", std::process::id()));
        let line = |id: &str, at: &str, words: &str| serde_json::json!({"session_id": id, "timestamp": at, "prompt": words}).to_string();
        std::fs::write(&file, [line("s", "2026-12-24T05:00:00Z", "count the jars"), line("other", "2026-12-24T05:01:00Z", "count the tins"),
            line("s", "2026-12-24T05:02:00Z", "/compact"), line("s", "2026-12-24T05:03:00Z", "count the tins ")].join("\n")).unwrap();
        let asked = |text: &str| Turn { kind: "asked".into(), text: text.into(), ..Default::default() };
        let mut turns = vec![asked("count the jars"), Turn { kind: "said".into(), ..Default::default() }, asked("count the tins")];
        said_at(&mut turns, &file, "s");
        std::fs::remove_file(&file).unwrap();
        assert_eq!(turns.iter().map(|t| t.at.as_str()).collect::<Vec<_>>(), ["2026-12-24T05:00:00Z", "", "2026-12-24T05:03:00Z"]);
    }

    #[test]
    fn each_reply_says_when_it_ended() {
        // the host's transcript has no time on a line; usage.json keeps when the turn ended, and resume needs that
        let t = |kind: &str| Turn { kind: kind.into(), ..Default::default() };
        let mut turns = vec![t("asked"), t("said")];
        let u = serde_json::json!({"turns": [
            {"turnNumber": 1, "primaryModelId": "grok-4.7", "endedAt": "2026-12-24T05:00:00Z", "outputTokens": 4}]});
        by_turn(&mut turns, &u);
        assert_eq!((turns[1].at.as_str(), turns[1].usage.as_ref().map(|u| u.model.as_str())), ("2026-12-24T05:00:00Z", Some("grok-4.7")));
        assert!(turns[0].at.is_empty());
    }

    #[test]
    fn reads_an_agent_host_transcript() {
        let lines = [
            r#"{"role":"user","message":{"content":[{"type":"text","text":"<timestamp>Friday</timestamp>\n<user_query>\nrun date\n</user_query>"}]}}"#,
            r#"{"role":"assistant","message":{"content":[{"type":"text","text":"I'll run it."},{"type":"tool_use","id":"c1","name":"Shell","input":{"command":"date > when.txt"}}]}}"#,
            r#"{"role":"assistant","message":{"content":[{"type":"text","text":"written"}]}}"#,
        ];
        let file = std::env::temp_dir().join(format!("mallee-grok-host-{}.jsonl", std::process::id()));
        let read = |n: usize| {
            std::fs::write(&file, lines[..n].join("\n") + "\n").unwrap();
            host(&file).into_iter().map(|t| (t.kind, t.text, t.status)).collect::<Vec<_>>()
        };
        let s = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        std::fs::write(&file, lines.join("\n") + "\n").unwrap();
        assert_eq!(super::super::file_head(&file, host_line).unwrap(), ("run date".into(), "written".into(), 1, String::new(), 0));
        assert_eq!(read(3), [s("asked", "run date", ""), s("said", "I'll run it.", ""), s("tool", "Ran date > when.txt", "ok"), s("said", "written", "")]);
        // the call last, nothing after it yet: it still runs
        assert_eq!(read(2).last().unwrap(), &s("tool", "Ran date > when.txt", ""));
        let _ = std::fs::remove_file(&file);
        assert_eq!(transcripts("/Users/x/src/new_idea").file_name().unwrap(), "agent-transcripts");
        assert!(transcripts("/Users/x/src/new_idea").to_string_lossy().contains("/projects/Users-x-src-new-idea/"));
    }

    #[test]
    fn a_task_it_sends_is_a_sub_turn_and_the_transcript_beginning_with_its_prompt_its_thread() {
        let dir = std::env::temp_dir().join(format!("mallee-grok-sub-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("subagents")).unwrap();
        let parent = dir.join("p.jsonl");
        std::fs::write(&parent, concat!(
            r#"{"role":"assistant","message":{"content":[{"type":"tool_use","id":"c0","name":"GetDynamicTools","input":{"namespace":"cursor","toolName":"Task"}}]}}"#, "\n",
            r#"{"role":"assistant","message":{"content":[{"type":"tool_use","id":"c1","name":"CallDynamicTool","input":{"namespace":"cursor","toolName":"Task","arguments":{"description":"Find it","subagent_type":"generalPurpose","prompt":"find x"}}}]}}"#, "\n",
            r#"{"role":"assistant","message":{"content":[{"type":"text","text":"in a.rs"}]}}"#, "\n")).unwrap();
        let child = dir.join("subagents").join("k1.jsonl");
        std::fs::write(&child, concat!(
            r#"{"role":"user","message":{"content":[{"type":"text","text":"<timestamp>x</timestamp>\n<user_query>\nfind x\n</user_query>"}]}}"#, "\n",
            r#"{"role":"assistant","message":{"content":[{"type":"text","text":"a.rs"}]}}"#, "\n",
            r#"{"type":"turn_ended","status":"success"}"#, "\n")).unwrap();
        let turns = host(&parent);
        // its looking the tool up is a tool, not a subagent
        assert_eq!(turns.iter().filter(|t| t.kind == "sub").count(), 1);
        let t = &turns[1];
        assert_eq!((t.kind.as_str(), t.text.as_str(), t.from.as_str(), t.to.as_str()), ("sub", "Find it", "generalPurpose", "k1"));
        let (own, done) = sub_turns(&child);
        assert_eq!(own.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["find x", "a.rs"]);
        assert!(done);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_session_in_the_shared_history_began_with_its_first_prompt() {
        let dir = std::env::temp_dir().join(format!("mallee-grok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("prompt_history.jsonl");
        std::fs::write(&file, "{\"timestamp\":\"2026-12-04T20:30:19Z\",\"session_id\":\"old\",\"prompt\":\"a\"}\n{\"timestamp\":\"2026-12-04T21:19:54Z\",\"session_id\":\"new\",\"prompt\":\"b\"}\n{\"timestamp\":\"2026-12-04T21:25:00Z\",\"session_id\":\"new\",\"prompt\":\"c\"}\n").unwrap();
        let c = |id: &str| Conversation { agent: "grok", id: id.into(), file: file.clone(), cwd: String::new(), active: 0, asked: String::new(), said: String::new(), turns: 0, model: String::new(), ..Default::default() };
        let (old, new) = (begun(&c("old")).unwrap(), begun(&c("new")).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(new - old, 49 * 60 + 35);
    }
    use serde_json::json;

    #[test]
    fn reads_a_session_of_updates() {
        let up = |u: Value| json!({"timestamp": 1796000000, "method": "session/update", "params": {"sessionId": "s", "update": u}});
        let mut ctx = Ctx::default();
        for e in [
            up(json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "fix "}})),
            up(json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "it"}})),
            up(json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "look first"}})),
            up(json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "title": "read retry.go", "kind": "read", "status": "pending"})),
            up(json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed"})),
            up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Fixed"}})),
            up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": " it."}})),
            json!({"timestamp": 1, "method": "_x.ai/session/update", "params": {"update": {"sessionUpdate": "something_else"}}}),
        ] {
            line(&e, &mut ctx);
        }
        let said: Vec<(&str, &str, &str)> = ctx.turns.iter().map(|t| (t.kind.as_str(), t.text.as_str(), t.status.as_str())).collect();
        assert_eq!(said, [("asked", "fix it", ""), ("thought", "look first", ""), ("tool", "Read retry.go", "ok"), ("said", "Fixed it.", "")]);
        assert_eq!(encoded("/Users/u/src/my shop"), "%2FUsers%2Fu%2Fsrc%2Fmy%20shop");
    }

    #[test]
    fn reads_an_export() {
        let md = "## User\n\nread a.txt, run ls\n\n## Assistant\n\nI'll read `a.txt`.\n\nThen list.\n\n## Tools\n\n- Read: /tmp/k/a.txt\n- Execute: ls (List files in workspace)\n\n## Assistant\n\nDone.\n";
        let said: Vec<(String, String)> = exported(md).into_iter().map(|t| (t.kind, t.text)).collect();
        let want = [("asked", "read a.txt, run ls"), ("said", "I'll read `a.txt`.\n\nThen list."), ("tool", "Read a.txt"), ("tool", "Ran ls"), ("said", "Done.")];
        assert_eq!(said, want.map(|(k, t)| (k.to_string(), t.to_string())));
    }
}
