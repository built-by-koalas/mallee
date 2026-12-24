//! claude's stream-json (headless.rs) behind the verbs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use serde_json::{Value, json};

use super::{Can, Event, Image, Request, Setting, Start, State, Status, Wire, clean, lock, read, write};
use crate::{Asks, headless};

pub struct Claude;

impl Wire for Claude {
    fn name(&self) -> &'static str {
        "claude"
    }

    fn can(&self, _: &Path) -> Can {
        Can { resume: true, fork: true, images: true, settings: false, both: false }
    }

    fn start(&self, s: &Start) -> Result<u32, String> {
        let mut argv = s.argv.clone();
        if let Some(id) = &s.resume {
            argv.extend(["--resume".into(), id.clone()]);
            if s.fork { argv.push("--fork-session".into()); }
        }
        if !s.rules.is_empty() { argv.extend(["--append-system-prompt".into(), s.rules.clone()]); }
        argv.extend(headless::FLAGS.map(String::from));
        let pid = super::hold(&s.dir, &argv, &s.cwd, &s.env)?;
        std::fs::write(s.dir.join("mode"), &s.mode).map_err(|e| e.to_string())?;
        if !s.task.is_empty() { self.tell(&s.dir, &s.task, &s.images)?; }
        Ok(pid)
    }

    fn tell(&self, dir: &Path, words: &str, images: &[Image]) -> Result<(), String> {
        if images.is_empty() { return headless::say(dir, words); }
        let mut content: Vec<Value> = images.iter().map(|i| json!({"type": "image", "source": {"type": "base64", "media_type": i.mime, "data": i.data}})).collect();
        content.push(json!({"type": "text", "text": words}));
        write(&mut lock(dir)?, &json!({"type": "user", "message": {"role": "user", "content": content}}))
    }

    fn stop_turn(&self, dir: &Path) -> Result<(), String> {
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        headless::interrupt(dir, &format!("mallee-{id}"))
    }

    fn pending(&self, dir: &Path) -> Option<Request> {
        refuse_unknown(dir);
        let p = headless::pending(dir)?;
        let asks = headless::asks(&p);
        let question = p.tool == "AskUserQuestion";
        Some(Request {
            custom: question,
            plan: p.tool == "ExitPlanMode",
            permission: !question,
            once: (!question).then_some(0),
            deny: (!question).then_some(1),
            always: None,
            command: None,
            folder: None,
            reason: None,
            folder_said: false,
            call: None,
            whole: None,
            id: p.id,
            asks,
        })
    }

    fn answer(&self, dir: &Path, id: &str, expected: &Asks, said: &str) -> Result<String, super::Unanswered> {
        headless::answer(dir, id, expected, said)
    }

    fn state(&self, dir: &Path) -> Option<State> {
        // (a caller that asks `pending` only where hooks say it asks would leave it waiting)
        refuse_unknown(dir);
        None
    }

    fn mode(&self, dir: &Path) -> Result<String, String> {
        // what its stream said last of it (it leaves plan by itself), else what it was started in
        let said = read(&dir.join("out.jsonl"), 0).0.iter().rev().find_map(|e| e["permissionMode"].as_str().map(String::from));
        match said.as_deref() {
            None => super::started_in(dir),
            Some("plan") => Ok("plan".into()),
            Some("acceptEdits") => Ok("edits".into()),
            Some("auto") => Ok("auto".into()),
            Some("default" | "manual") => Ok("ask".into()),
            Some(_) => Err("Its mode has changed to one mallee can't start it in, so it isn't opened elsewhere".into()),
        }
    }

    fn session(&self, dir: &Path) -> Option<String> {
        read(&dir.join("out.jsonl"), 0).0.iter().find_map(|e| e["session_id"].as_str().map(String::from))
    }

    fn settings(&self, _: &Path) -> Vec<Setting> {
        Vec::new()
    }

    fn set(&self, _: &Path, _: &str, _: &str) -> Result<(), String> {
        Err("claude takes this up at its next start".into())
    }

    fn events(&self, dir: &Path, from: u64) -> (Vec<Event>, u64) {
        let (lines, at) = read(&dir.join("out.jsonl"), from);
        (lines.iter().flat_map(events).collect(), at)
    }

    fn last_said(&self, dir: &Path) -> String {
        headless::last_said(dir)
    }

    fn terminal(&self, dir: &Path, _: &str, id: &str) -> Result<Vec<String>, String> {
        super::mode_argv("claude", &self.mode(dir)?, vec!["claude".into(), "--resume".into(), id.into()])
    }
}

/// A request of a kind that is not a question or a leave to use a tool: refused, once.
fn refuse_unknown(dir: &Path) {
    // only what is new since the last look (a new mallee looks from the start, and finds it answered)
    static LOOKED: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Default::default);
    let mut looked = LOOKED.lock().unwrap_or_else(|e| e.into_inner());
    let from = looked.entry(dir.to_owned()).or_default();
    let (asked, to) = read(&dir.join("out.jsonl"), *from);
    let unknown = |e: &&Value| e["type"] == "control_request" && e["request"]["subtype"] != "can_use_tool";
    if !asked.iter().any(|e| unknown(&e)) {
        *from = to;
        return;
    }
    let Ok(mut f) = lock(dir) else { return };
    let told = read(&dir.join("in.jsonl"), 0).0;
    for e in asked.iter().filter(unknown) {
        if told.iter().any(|t| t["type"] == "control_response" && t["response"]["request_id"] == e["request_id"]) { continue; }
        let refused = write(&mut f, &json!({"type": "control_response", "response": {"subtype": "error", "request_id": e["request_id"], "error": "mallee does not do this"}}));
        // looked at again, if it could not be said
        if refused.is_err() { return; }
    }
    *from = to;
}

const WORDS: usize = 1 << 20;

fn events(e: &Value) -> Vec<Event> {
    let text = |v: &Value| clean(v.as_str().unwrap_or(""), WORDS);
    let blocks = |v: &Value| v.as_array().cloned().unwrap_or_default();
    match e["type"].as_str().unwrap_or("") {
        "stream_event" => {
            let d = &e["event"]["delta"];
            match d["type"].as_str() {
                Some("text_delta") => vec![Event::Words(text(&d["text"]))],
                Some("thinking_delta") => vec![Event::Thought(text(&d["thinking"]))],
                _ => vec![],
            }
        }
        // (its words came as deltas)
        "assistant" => blocks(&e["message"]["content"]).iter().filter(|b| b["type"] == "tool_use").map(|b| Event::Step {
            id: text(&b["id"]),
            title: text(&b["name"]),
            detail: clean(&b["input"].to_string(), 4000),
            status: Status::Running,
        }).collect(),
        "user" => blocks(&e["message"]["content"]).iter().filter(|b| b["type"] == "tool_result").map(|b| Event::Step {
            id: text(&b["tool_use_id"]),
            title: String::new(),
            detail: String::new(),
            status: if b["is_error"] == true { Status::Failed } else { Status::Done },
        }).collect(),
        "result" => vec![Event::Ended { failed: (e["is_error"] == true).then(|| text(&e["result"])) }],
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_asks_unknown_is_refused_and_its_terminal_has_the_mode_it_is_in() {
        let dir = std::env::temp_dir().join(format!("mallee-driver-claude-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mode"), "").unwrap();
        std::fs::write(dir.join("in.jsonl"), "").unwrap();
        std::fs::write(dir.join("out.jsonl"), "{\"type\":\"system\",\"permissionMode\":\"plan\"}\n{\"type\":\"control_request\",\"request_id\":\"h1\",\"request\":{\"subtype\":\"hook_callback\"}}\n").unwrap();
        assert!(Claude.terminal(&dir, "claude", "x").unwrap().join(" ").contains("--permission-mode plan"));
        assert_eq!((Claude.state(&dir), Claude.state(&dir)), (None, None));
        let told = std::fs::read_to_string(dir.join("in.jsonl")).unwrap();
        assert_eq!(told.lines().count(), 1, "{told}");
        assert!(told.contains("\"error\"") && told.contains("h1") && !told.contains("allow"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
