//! pi: <$PI_CODING_AGENT_DIR, ~/.pi/agent>/sessions/-<the folder, / as ->--/<time>_<id>.jsonl,
//! one entry a line: a session line with the folder, then messages of role
//! user, assistant (text, thinking, tool calls, usage with cost) and toolResult.
//!
//! pi writes a message only once it is done, and nothing of a session until
//! its first reply is: mallee's pi extension (mallee-signal.ts) writes what is not
//! yet written next to it, as <file>.live: a first line {"size": <the
//! session file's length then, -1 while it is not there>}, then the lines pi
//! will write, the reply being written as {"type":"message","live":true,…}.
//! It is read after the session file while that size still holds.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Conversation, Ctx, Turn, Usage, jsonl, mtime, tool_turn};

const LIVE: &str = ".live";

/// The folder pi keeps a working folder's sessions in.
/// The name pi gives a folder's place in its sessions.
pub(crate) fn name_of(cwd: &str) -> String {
    format!("-{}--", cwd.replace('/', "-"))
}

/// The folders pi keeps conversations of whose names start as `cwd`'s (see claude::alike).
pub fn alike(cwd: &str) -> Vec<PathBuf> {
    let name = name_of(cwd);
    let name = name.trim_end_matches("--");
    crate::homes("pi").into_iter().flat_map(|(_, h)| crate::entries(&h.join("sessions")).iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(name))).cloned().collect::<Vec<_>>()).collect()
}

/// Where pi keeps a folder's conversations, in its usual folder and each account's.
fn dirs_of(cwd: &str) -> Vec<PathBuf> {
    crate::homes("pi").into_iter().map(|(_, h)| h.join("sessions").join(name_of(cwd))).collect()
}

/// What follows <time>_ in the name.
fn id_of(path: &Path) -> String {
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    name.split_once('_').map_or(name.clone(), |(_, id)| id.to_string())
}

pub(crate) fn live_of(file: &Path) -> PathBuf {
    PathBuf::from(format!("{}{LIVE}", file.display()))
}

/// A message as it was typed: /<name> and the words after it, where pi wrote
/// a skill's whole file into it as <skill name="x">…</skill>.
fn skill(text: &str) -> String {
    let Some(rest) = text.strip_prefix("<skill name=\"") else { return text.to_string() };
    let Some((name, rest)) = rest.split_once('"') else { return text.to_string() };
    let (Some(_), Some(end)) = (rest.find('>'), rest.rfind("</skill>")) else { return text.to_string() };
    if name.is_empty() {
        return text.to_string();
    }
    format!("/{name} {}", rest[end + "</skill>".len()..].trim_start()).trim().to_string()
}

pub(crate) fn line(e: &Value, ctx: &mut Ctx) {
    let at = e["timestamp"].as_str().unwrap_or("").to_string();
    match e["type"].as_str() {
        Some("session") => {
            if ctx.cwd.is_empty() {
                ctx.cwd = e["cwd"].as_str().unwrap_or("").to_string();
            }
        }
        Some("session_info") => {
            ctx.title = super::one_line(e["name"].as_str().unwrap_or_default());
            ctx.renamed = true;
        }
        Some("message") => {
            ctx.refused = crate::usage::pi_ended(e, crate::seconds(&at).unwrap_or(0), ctx.refused);
            message(&e["message"], e["live"].as_bool() == Some(true), at, ctx);
        }
        _ => {}
    }
}

fn message(m: &Value, live: bool, at: String, ctx: &mut Ctx) {
    let blocks = match &m["content"] {
        Value::String(s) => vec![json!({"type": "text", "text": s})],
        Value::Array(a) => a.clone(),
        _ => vec![],
    };
    let said: String = blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<String>().trim().to_string();
    match m["role"].as_str() {
        Some("user") if !said.is_empty() => {
            ctx.push(Turn { kind: "asked".into(), at, text: skill(&said), ..Default::default() });
        }
        Some("assistant") => {
            let before = ctx.turns.len();
            let mut saying = false; // what it said is one turn, where it began to say it
            for b in &blocks {
                match b["type"].as_str() {
                    Some("text") if !saying && !said.is_empty() && !b["text"].as_str().unwrap_or("").trim().is_empty() => {
                        saying = true;
                        ctx.push(Turn { kind: "said".into(), at: at.clone(), text: said.clone(), ..Default::default() });
                    }
                    Some("thinking") => {
                        let t = b["thinking"].as_str().unwrap_or("");
                        if b["redacted"].as_bool() != Some(true) && !t.trim().is_empty() {
                            ctx.push(Turn { kind: "thought".into(), at: at.clone(), text: t.to_string(), ..Default::default() });
                        }
                    }
                    Some("toolCall") => {
                        let name = b["name"].as_str().unwrap_or("");
                        let args = &b["arguments"];
                        let begun = args.is_null() || args.as_object().is_some_and(|o| o.is_empty());
                        // begun, nothing it is handed written yet
                        let t = tool_turn(name, args, &at);
                        let t = if live && begun { Turn { text: format!("Using {name}"), ..t } } else { t };
                        ctx.call(b["id"].as_str().unwrap_or(""), t);
                    }
                    _ => {}
                }
            }
            // a turn that failed says why here, and mostly nothing else
            if m["stopReason"] == "error" && !live && let Some(why) = m["errorMessage"].as_str().map(str::trim).filter(|w| !w.is_empty()) {
                ctx.push(Turn { kind: "said".into(), at: at.clone(), text: why.into(), ..Default::default() });
            }
            let u = &m["usage"];
            if ctx.turns.len() > before && u.is_object() && !live {
                let n = |k: &str| u[k].as_u64().unwrap_or(0);
                ctx.turns.last_mut().unwrap().usage = Some(Box::new(Usage {
                    // who serves it with it, as pi takes a model (provider/model), where it says so apart
                    model: match (m["provider"].as_str().filter(|p| !p.is_empty()), m["model"].as_str().unwrap_or("")) {
                        (Some(p), id) if !id.is_empty() && !id.contains('/') => format!("{p}/{id}"),
                        (_, id) => id.into(),
                    },
                    input: n("input"),
                    out: n("output"),
                    cache_read: n("cacheRead"),
                    cache_write: n("cacheWrite"),
                    cost: u["cost"]["total"].as_f64().unwrap_or(0.0),
                    ..Default::default()
                }));
            }
        }
        Some("toolResult") => {
            let id = m["toolCallId"].as_str().unwrap_or("");
            ctx.command_output(id, &said, &at);
            if let Some(failed) = m["isError"].as_bool() {
                ctx.result(id, failed);
            } else {
                ctx.returned(id);
            }
            for c in crate::commits(&said, &at) {
                ctx.push(c);
            }
        }
        _ => {}
    }
}

/// A pending reply belongs to just one version of the saved transcript.
fn pending(file: &Path) -> Option<(String, i64)> {
    let live = live_of(file);
    let text = std::fs::read_to_string(&live).ok()?;
    let head: Value = serde_json::from_str(text.lines().next()?).ok()?;
    let size = std::fs::metadata(file).map_or(-1, |m| m.len() as i64);
    (head["size"].as_i64() == Some(size)).then(|| (text, mtime(&live)))
}

fn append(text: &str, ctx: &mut Ctx) {
    for l in text.lines().skip(1) {
        if let Ok(v) = serde_json::from_str::<Value>(l) {
            line(&v, ctx);
        }
    }
}

pub(crate) fn add_live(file: &Path, ctx: &mut Ctx) -> i64 {
    let active = mtime(file);
    let Some((text, at)) = pending(file) else { return active };
    append(&text, ctx);
    active.max(at)
}

pub(crate) fn changes(file: &Path, ctx: &mut Ctx) -> Vec<Turn> {
    let saved = ctx.turns.len();
    let Some((text, _)) = pending(file) else { return ctx.changes(saved) };

    // Show the pending turns and tool results, then restore the saved parser. Keep just
    // what the overlay changed for comparison when Pi replaces it or writes it to disk.
    let calls = ctx.calls.clone();
    let sent = std::mem::replace(&mut ctx.sent, saved);
    let previous = std::mem::take(&mut ctx.edits);
    append(&text, ctx);
    let originals = std::mem::replace(&mut ctx.edits, previous);
    ctx.sent = sent;
    for (&i, t) in &originals {
        if i < sent {
            ctx.edits.entry(i).or_insert_with(|| t.clone());
        }
    }
    let changes = ctx.changes(saved);
    ctx.calls = calls;
    for (i, original) in originals {
        ctx.edits.insert(i, std::mem::replace(&mut ctx.turns[i], original));
    }
    ctx.edits.extend((saved..).zip(ctx.turns.drain_from(saved)));
    changes
}

fn head(file: &Path) -> Option<(super::Head, i64)> {
    let saved = super::file_head(file, line);
    let mut live = Ctx::default();
    let active = add_live(file, &mut live);
    if live.turns.is_empty() {
        return saved.map(|h| (h, active));
    }
    let mut h = saved.unwrap_or_default();
    for turn in live.turns.into_vec() {
        super::include(&mut h, turn);
    }
    h.1 = crate::one_line(&h.1);
    Some((h, active))
}

pub fn list(cwds: &[String]) -> Vec<Conversation> {
    let mut out = Vec::new();
    for cwd in cwds {
        let mut files: Vec<PathBuf> = Vec::new();
        for f in dirs_of(cwd).iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()) {
            let path = f.path();
            let name = path.to_string_lossy().into_owned();
            // one begun whose first reply is not yet done is its live file alone
            let file = name.strip_suffix(LIVE).map_or(path.clone(), PathBuf::from);
            if file.extension().is_some_and(|e| e == "jsonl") && !files.contains(&file) {
                files.push(file);
            }
        }
        for file in files {
            let Some(((asked, said, turns, model, model_at), active)) = head(&file) else { continue };
            out.push(Conversation { agent: "pi", id: id_of(&file), active, file, cwd: cwd.clone(), asked, said, turns, model, model_at, ..Default::default() });
        }
    }
    super::save_kept();
    out
}

pub fn read(c: &Conversation) -> Vec<Turn> {
    let mut ctx = jsonl(&c.file, line);
    add_live(&c.file, &mut ctx);
    ctx.turns.into_vec()
}

pub fn resume(c: &Conversation) -> Vec<String> {
    vec!["pi".into(), "--session".into(), c.file.to_string_lossy().into_owned()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_turn_says_why() {
        let said = |message: Value| {
            let mut ctx = Ctx::default();
            line(&json!({"type": "message", "timestamp": "2026-12-21T10:00:00Z", "message": message}), &mut ctx);
            ctx.turns.into_vec().into_iter().map(|t| (t.kind.to_string(), t.text.to_string())).collect::<Vec<_>>()
        };
        let why = "OAuth refresh failed for example. Run /login";
        let one = |text: &str| ("said".to_string(), text.to_string());
        assert_eq!(said(json!({"role": "assistant", "content": [], "stopReason": "error", "errorMessage": why})), [one(why)]);
        assert_eq!(said(json!({"role": "assistant", "content": [{"type": "text", "text": "I looked"}], "stopReason": "error", "errorMessage": why})), [one("I looked"), one(why)]);
        // stopped by the person: no failure
        assert_eq!(said(json!({"role": "assistant", "content": [], "stopReason": "aborted", "errorMessage": "Request was aborted."})), []);
    }

    #[test]
    fn a_live_reply_is_listed_only_while_it_is_current() {
        let path = std::env::temp_dir().join(format!("mallee-pi-head-{}.jsonl", std::process::id()));
        let live = live_of(&path);
        let ask = json!({"type":"message","message":{"role":"user","content":"fix it"}});
        let reply = |text: &str| json!({"type":"message","timestamp":"1970-01-01T00:02:00Z","message":{"role":"assistant","content":text,"model":"fast","provider":"local","usage":{"output":1}}});
        std::fs::write(&live, format!("{}\n{ask}\n", json!({"size": -1}))).unwrap();
        assert_eq!(head(&path).unwrap().0.0, "fix it");
        let body = format!("{ask}\n");
        std::fs::write(&path, &body).unwrap();
        std::fs::write(&live, format!("{}\n{}\n", json!({"size":body.len()}), reply("working"))).unwrap();
        assert_eq!(head(&path).unwrap().0.1, "working");
        let c = Conversation { agent: "pi", file: path.clone(), ..Default::default() };
        let find = |word: &str| crate::thread::search(std::slice::from_ref(&c), &[word.into()]);
        assert_eq!(find("working")[0].1[0].n, 2);
        std::fs::write(&path, format!("{body}{}\n", reply("done"))).unwrap();
        assert_eq!(head(&path).unwrap().0, ("fix it".into(), "done".into(), 1, "local/fast".into(), 120));
        assert!(find("working").is_empty());
        assert_eq!(find("done")[0].1[0].n, 2);
        std::fs::remove_file(live).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn command_results_keep_the_last_lines_and_the_total() {
        let mut ctx = Ctx::default();
        line(&json!({"type":"message","message":{"role":"assistant","content":[{"type":"toolCall","name":"bash","id":"b","arguments":{"command":"cargo test"}}]}}), &mut ctx);
        line(&json!({"type":"message","message":{"role":"toolResult","toolCallId":"b","content":"1\n2\n3\n4\n5\n6\n7\n8\n9","isError":false}}), &mut ctx);
        assert_eq!((ctx.turns[0].lines, ctx.turns[0].output.as_str()), (9, "2\n3\n4\n5\n6\n7\n8\n9"));
    }

    #[test]
    fn following_pi_tracks_only_changes_to_pending_text_and_tool_results() {
        let file = std::env::temp_dir().join(format!("mallee-pi-follow-{}.jsonl", std::process::id()));
        let live = live_of(&file);
        let c = Conversation { agent: "pi", file: file.clone(), ..Default::default() };
        let mut follower = crate::Follower::new(c);
        let ask = json!({"type":"message","message":{"role":"user","content":"hello"}});
        let tool = json!({"type":"message","message":{"role":"assistant","content":[{"type":"toolCall","name":"read","id":"r","arguments":{"path":"f"}}]}});
        let result = json!({"type":"message","message":{"role":"toolResult","toolCallId":"r","isError":false}});
        let reply = |s: &str| json!({"type":"message","message":{"role":"assistant","content":s}});
        std::fs::write(&live, format!("{}\n{ask}\n", json!({"size":-1}))).unwrap();
        assert_eq!(follower.changes()[0].text, "hello");
        let body = format!("{ask}\n{tool}\n");
        std::fs::write(&file, &body).unwrap();
        let show = |s: &str| std::fs::write(&live, format!("{}\n{result}\n{}\n", json!({"size":body.len()}), reply(s))).unwrap();
        show("one");
        let changes = follower.changes();
        assert_eq!(changes.iter().map(|t| t.n).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(changes[0].status, "ok");
        assert!(follower.changes().is_empty());
        show("two");
        let changes = follower.changes();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].text, "two");
        std::fs::remove_file(&live).unwrap();
        let (changes, keep) = follower.changes_with_truncation();
        assert!(changes[0].status.is_empty());
        assert_eq!(keep, Some(2));
        show("two");
        assert_eq!(follower.changes().len(), 2);
        std::fs::write(&file, format!("{body}{result}\n{}\n", reply("done"))).unwrap();
        let changes = follower.changes();
        assert_eq!(changes.len(), 1);
        assert_eq!((changes[0].n, changes[0].text.as_str()), (3, "done"));
        assert!(follower.changes().is_empty());
        std::fs::remove_file(live).unwrap();
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn reads_a_session() {
        let mut ctx = Ctx::default();
        for e in [
            json!({"type": "session", "cwd": "/w", "timestamp": "t0"}),
            json!({"type": "message", "message": {"role": "system", "content": "you are pi"}}),
            json!({"type": "message", "timestamp": "t1", "message": {"role": "user", "content": [{"type": "text", "text": "<skill name=\"craft\" location=\"x\">\nlong file\n</skill>\n\nfix it"}]}}),
            json!({"type": "message", "message": {"role": "assistant", "model": "anthropic/claude-opus-5", "content": [
                {"type": "thinking", "thinking": "look first"},
                {"type": "text", "text": "Reading."},
                {"type": "toolCall", "id": "c1", "name": "read", "arguments": {"path": "/w/a.txt"}}],
                "usage": {"input": 3, "output": 9, "cacheRead": 100, "cacheWrite": 5, "cost": {"total": 0.25}}}}),
            json!({"type": "message", "message": {"role": "toolResult", "toolCallId": "c1", "isError": true, "content": [{"type": "text", "text": "no such file"}]}}),
            json!({"type": "message", "live": true, "message": {"role": "assistant", "content": [
                {"type": "text", "text": "Sorry"}, {"type": "toolCall", "id": "c2", "name": "bash", "arguments": {}}], "usage": {"input": 1}}}),
        ] {
            line(&e, &mut ctx);
        }
        let kinds: Vec<&str> = ctx.turns.iter().map(|t| t.kind.as_str()).collect();
        assert_eq!(kinds, ["asked", "thought", "said", "tool", "said", "tool"]);
        let mut c = Ctx::default();
        line(&json!({"type": "message", "message": {"role": "assistant", "provider": "google-ai-ultra", "model": "gemini-4-neon", "content": [{"type": "text", "text": "hi"}], "usage": {"output": 2}}}), &mut c);
        assert_eq!(c.turns[0].usage.as_ref().unwrap().model, "google-ai-ultra/gemini-4-neon");
        assert_eq!(ctx.turns[0].text, "/craft fix it");
        let mut failed = Ctx::default();
        line(&json!({"type": "message", "message": {"role": "assistant", "content": [], "stopReason": "error", "errorMessage": "Run /login to sign in again."}}), &mut failed);
        assert_eq!((failed.turns[0].kind.as_str(), failed.turns[0].text.as_str()), ("said", "Run /login to sign in again."));
        assert_eq!((ctx.turns[3].text.as_str(), ctx.turns[3].status.as_str()), ("Read a.txt", "error"));
        let u = ctx.turns[3].usage.as_ref().unwrap();
        assert_eq!((u.model.as_str(), u.cache_read, u.cost), ("anthropic/claude-opus-5", 100, 0.25));
        assert_eq!(ctx.turns[5].text, "Using bash");
        assert!(ctx.turns[5].usage.is_none());
        assert_eq!(ctx.cwd, "/w");
        assert_eq!(name_of("/Users/x/a.b"), "--Users-x-a.b--");
        assert_eq!(id_of(Path::new("/s/2026-12-01T00-33-55-290Z_01a2.jsonl")), "01a2");
    }
}
