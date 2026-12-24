//! claude's stream-json (headless.rs) behind the verbs.

use std::path::Path;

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
            whole: None,
            id: p.id,
            asks,
        })
    }

    fn answer(&self, dir: &Path, id: &str, expected: &Asks, said: &str) -> Result<String, String> {
        headless::answer(dir, id, expected, said)
    }

    fn state(&self, _: &Path) -> Option<State> {
        None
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
        super::in_mode(dir, "claude", vec!["claude".into(), "--resume".into(), id.into()])
    }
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
