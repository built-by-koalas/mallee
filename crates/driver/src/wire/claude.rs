//! claude's stream-json (headless.rs) behind the verbs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use serde_json::{Value, json};

use super::{Can, Event, Image, Request, Setting, Start, State, Status, Untold, Wire, clean, lock, read, write};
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
            if s.fork {
                argv.push("--fork-session".into());
            } else {
                // Claude otherwise reports no session until it gets the first words. This hook only emits its start event.
                let hook = json!({"matcher":"resume","hooks":[{"type":"command","command":"true"}]});
                argv.extend(["--settings".into(), json!({"hooks":{"SessionStart":[hook]}}).to_string()]);
            }
        }
        if !s.rules.is_empty() { argv.extend(["--append-system-prompt".into(), s.rules.clone()]); }
        argv.extend(headless::FLAGS.map(String::from));
        let pid = super::hold(&s.dir, &argv, &s.cwd, &s.env)?;
        std::fs::write(s.dir.join("mode"), &s.mode).map_err(|e| e.to_string())?;
        // the folder it runs in, for its requests to say (claude's own words about it are not asked)
        std::fs::write(s.dir.join("cwd"), s.cwd.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        if let Some(id) = s.resume.as_deref().filter(|_| !s.fork) {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                let (lines, _) = read(&s.dir.join("out.jsonl"), 0);
                if let Some(start) = lines.iter().find(|e| e["type"] == "system" && e["subtype"] == "hook_started" && e["hook_name"] == "SessionStart:resume") {
                    if !id.is_empty() && start["session_id"] == id && self.session(&s.dir).as_deref() == Some(id) { break; }
                    return Err("Claude opened a different session".into());
                }
                if !super::alive(&s.dir) || std::time::Instant::now() >= until {
                    return Err("Claude did not confirm the resumed session".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
        }
        if !s.task.is_empty() { self.tell(&s.dir, &s.task, &s.images).map_err(Untold::why)?; }
        Ok(pid)
    }

    fn tell(&self, dir: &Path, words: &str, images: &[Image]) -> Result<(), Untold> {
        if images.is_empty() { return Ok(headless::say(dir, words)?); }
        let mut content: Vec<Value> = images.iter().map(|i| json!({"type": "image", "source": {"type": "base64", "media_type": i.mime, "data": i.data}})).collect();
        content.push(json!({"type": "text", "text": words}));
        Ok(headless::tell(dir, Value::Array(content))?)
    }

    fn stop_turn(&self, dir: &Path) -> Result<(), String> {
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        headless::interrupt(dir, &format!("mallee-{id}"))
    }

    fn pending(&self, dir: &Path) -> Option<Request> {
        refuse_unknown(dir);
        let p = headless::pending(dir)?;
        let asks = headless::asks(&p);
        let question = headless::question(&p).is_some();
        let once = (!question && asks.options.len() > 1).then_some(0);
        let folder = std::fs::read_to_string(dir.join("cwd")).ok().filter(|_| !question).map(|at| super::one_line(&at));
        Some(Request {
            custom: question,
            plan: p.tool == "ExitPlanMode",
            permission: !question,
            // (its request to leave plan mode offers the No alone)
            once,
            grants: once.into_iter().collect(),
            deny: (!question).then(|| asks.options.len() - 1),
            always: None,
            command: p.input["command"].as_str().filter(|_| p.tool == "Bash").map(String::from),
            folder,
            reason: None,
            folder_said: false,
            call: p.call,
            whole: None,
            id: p.id,
            asks,
        })
    }

    fn answer(&self, dir: &Path, id: &str, expected: &Asks, said: &str) -> Result<String, super::Unanswered> {
        headless::answer(dir, id, expected, said)
    }

    /// Its stream's own word, hooks or not: at rest from a turn's result (or the answer to a stop, which may bring
    /// none), until it says more or is told more. A result that is an error, and no stop's, failed.
    fn state(&self, dir: &Path) -> Option<State> {
        // (a caller that asks `pending` only where hooks say it asks would leave it waiting)
        refuse_unknown(dir);
        /// Since which telling, read to where, how it is over, asked, stopped.
        type Turn = (String, u64, Option<State>, bool, bool);
        static TURNS: LazyLock<Mutex<HashMap<PathBuf, Turn>>> = LazyLock::new(Default::default);
        let (at, id) = headless::told(dir)?;
        let (over, asked) = {
            let mut turns = TURNS.lock().unwrap_or_else(|e| e.into_inner());
            let turn = turns.entry(dir.to_owned()).or_default();
            // (a request open from before it was told is still its question)
            if turn.0 != id { *turn = (id.clone(), at, None, headless::pending(dir).is_some(), false); }
            let (said, to) = read(&dir.join("out.jsonl"), turn.1);
            turn.1 = to;
            for e in &said {
                match e["type"].as_str() {
                    // (the only thing mallee asks of it is to stop)
                    Some("control_response") => (turn.2, turn.4) = (Some(State::Resting), true),
                    // (the result of a turn that didn't take this message leaves it under way)
                    // (a stopped turn's may name none, and lines still on their way can follow the stop's answer)
                    Some("result") if headless::answers(e, &id) || turn.4 => {
                        turn.2 = Some(if (e["is_error"] == true || e["subtype"].as_str().is_some_and(|s| s.starts_with("error"))) && !turn.4 {
                            let why = e["result"].as_str().filter(|why| !why.is_empty()).or_else(|| e["subtype"].as_str());
                            State::Failed(clean(why.unwrap_or("its turn failed"), 400))
                        } else {
                            State::Resting
                        });
                        turn.4 = false;
                    }
                    Some("assistant" | "stream_event") => turn.2 = None,
                    Some("control_request") => (turn.2, turn.3) = (None, true),
                    _ => {}
                }
            }
            (turn.2.clone(), turn.3)
        };
        if over.is_some() {
            over
        } else if asked && headless::pending(dir).is_some() {
            Some(State::Waiting)
        } else {
            super::alive(dir).then_some(State::Working)
        }
    }

    fn mode(&self, dir: &Path) -> Result<String, String> {
        // what its stream said last of it (it leaves plan by itself), else what it was started in
        let said = read(&dir.join("out.jsonl"), 0).0.iter().rev().find_map(|e| e["permissionMode"].as_str().map(String::from));
        said.as_deref().map_or_else(|| super::started_in(dir), permission_mode)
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
        let mut heard: Vec<_> = lines.iter().flat_map(events).collect();
        if let Some(mode) = lines.iter().rev().filter(|e| e["parent_tool_use_id"].is_null()).find_map(|e| e.get("permissionMode")) {
            heard.push(Event::Mode(permission_mode(mode.as_str().unwrap_or_default()).unwrap_or_default()));
        }
        (heard, at)
    }

    fn last_said(&self, dir: &Path) -> String {
        headless::last_said(dir)
    }

    fn terminal(&self, dir: &Path, _: &str, id: &str) -> Result<Vec<String>, String> {
        super::mode_argv("claude", &self.mode(dir)?, vec!["claude".into(), "--resume".into(), id.into()])
    }
}

fn permission_mode(mode: &str) -> Result<String, String> {
    match mode {
        "plan" => Ok("plan".into()),
        "acceptEdits" => Ok("edits".into()),
        "auto" => Ok("auto".into()),
        "default" | "manual" => Ok("ask".into()),
        _ => Err("Its mode has changed to one mallee can't start it in, so it isn't opened elsewhere".into()),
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

// Keep structured data whole until decoded, including question keys that must match the answers.
fn step_data(value: Value) -> String {
    let raw = value.to_string();
    if raw.len() <= WORDS { raw } else { String::new() }
}

fn question_data(value: &Value) -> String {
    step_data(json!({"questions":value["questions"], "answers":value["answers"]}))
}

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
            detail: if b["name"] == "AskUserQuestion" { question_data(&b["input"]) } else { clean(&b["input"].to_string(), 4000) },
            files: match (b["name"].as_str(), b["input"]["file_path"].as_str()) {
                (Some("Write" | "Edit"), Some(path)) if !path.is_empty() => Some(vec![super::one_line(path)]),
                _ => None,
            },
            status: Status::Running,
        }).collect(),
        "user" => {
            let content = blocks(&e["message"]["content"]);
            let result = &e["tool_use_result"];
            // A message-level result cannot safely be attributed to one of several calls.
            let single = content.iter().filter(|b| b["type"] == "tool_result").count() == 1;
            content.iter().filter(|b| b["type"] == "tool_result").map(|b| {
                let status = if b["is_error"] != true { Status::Done }
                    else if single && result == "User rejected tool use" { Status::Declined }
                    else { Status::Failed };
                let detail = if !single || status != Status::Done {
                    String::new()
                } else if result["answers"].is_object() {
                    question_data(result)
                } else if !e["parent_tool_use_id"].is_null() {
                    String::new() // A helper has its own task list.
                } else if result["task"]["id"].is_string() {
                    let task = &result["task"];
                    step_data(json!({"task":{"id":task["id"],"subject":task["subject"]}}))
                } else if result["taskId"].is_string() {
                    step_data(json!({"taskId":result["taskId"],"success":result["success"],"statusChange":result["statusChange"]}))
                } else { String::new() };
                Event::Step { id: text(&b["tool_use_id"]), title: String::new(), detail, files: None, status }
            }).collect()
        }
        "result" => vec![Event::Ended { failed: (e["is_error"] == true).then(|| text(&e["result"])) }],
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_resume_waits_for_its_own_session_before_sending() {
        let root = std::env::temp_dir().join(format!("mallee-claude-resume-{}", std::process::id()));
        for (reported, ok) in [("old", true), ("other", false), ("", false)] {
            let dir = root.join(format!("stream-{reported}"));
            let line = json!({"type":"system","subtype":"hook_started","hook_name":"SessionStart:resume","session_id":reported});
            let script = format!(r#"case "$*" in *SessionStart*) echo '{line}';; esac; cat >/dev/null"#);
            let start = Start { dir: dir.clone(), cwd: root.clone(), argv: vec!["sh".into(), "-c".into(), script, "x".into()],
                resume: Some("old".into()), task: "the pears".into(), ..Default::default() };
            let result = Claude.start(&start);
            headless::stop(&dir).unwrap();
            assert_eq!(result.is_ok(), ok, "{result:?}");
            let sent = std::fs::read_to_string(dir.join("in.jsonl")).unwrap();
            assert_eq!(sent.matches("the pears").count(), usize::from(ok));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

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

    #[test]
    fn its_request_has_the_call_and_the_folder_it_was_started_in_and_no_words_of_a_turn_before() {
        let tmp = std::env::temp_dir().join(format!("mallee-driver-call-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let dir = tmp.join("stream");
        let start = Start { dir: dir.clone(), cwd: tmp.clone(), argv: ["sh", "-c", ":", "x"].map(String::from).into(), ..Default::default() };
        Claude.start(&start).unwrap();
        while !dir.join("exit").exists() { std::thread::sleep(std::time::Duration::from_millis(20)); }
        let out = |line: Value| {
            use std::io::Write;
            writeln!(std::fs::OpenOptions::new().append(true).create(true).open(dir.join("out.jsonl")).unwrap(), "{line}").unwrap();
        };
        out(json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "toolu_1", "input": {"command": "ls", "cwd": "/forged"}}}));
        let q = Claude.pending(&dir).unwrap();
        assert_eq!((q.call.as_deref(), q.folder), (Some("toolu_1"), Some(tmp.display().to_string())));
        out(json!({"type": "result", "result": "one"}));
        assert_eq!(Claude.last_said(&dir), "one");
        // told more, and stopped before it said anything of that
        Claude.tell(&dir, "again", &[]).unwrap();
        assert_eq!(Claude.last_said(&dir), "");
        out(json!({"type": "result", "subtype": "error_during_execution"}));
        assert_eq!(Claude.last_said(&dir), "");
        Claude.tell(&dir, "with a picture", &[Image { mime: "image/png".into(), data: "AA==".into() }]).unwrap();
        out(json!({"type": "result", "result": "two"}));
        assert_eq!(Claude.last_said(&dir), "two");
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn its_stream_says_itself_when_a_turn_is_over_or_waits() {
        let dir = std::env::temp_dir().join(format!("mallee-driver-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // held, as a running one is
        let held = std::fs::File::create(dir.join("held")).unwrap();
        held.lock().unwrap();
        let out = |line: Value| {
            use std::io::Write;
            writeln!(std::fs::OpenOptions::new().append(true).create(true).open(dir.join("out.jsonl")).unwrap(), "{line}").unwrap();
        };
        let result = json!({"type": "result", "result": "done"});
        Claude.tell(&dir, "one", &[]).unwrap();
        assert_eq!(Claude.state(&dir), Some(State::Working));
        out(json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": "Write", "input": {"file_path": "a"}}}));
        assert_eq!(Claude.state(&dir), Some(State::Waiting));
        let asked = Claude.pending(&dir).unwrap();
        Claude.answer(&dir, "r1", &asked.asks, "No").unwrap();
        assert_eq!(Claude.state(&dir), Some(State::Working));
        out(result.clone());
        out(json!({"type": "system", "subtype": "hook_response"}));
        assert_eq!(Claude.state(&dir), Some(State::Resting));
        // it goes on by itself (a job of its own ended), then ends again
        out(json!({"type": "stream_event", "event": {"type": "message_start"}}));
        assert_eq!(Claude.state(&dir), Some(State::Working));
        out(result.clone());
        assert_eq!(Claude.state(&dir), Some(State::Resting));
        // told more: the result before is not this turn's
        Claude.tell(&dir, "two", &[]).unwrap();
        assert_eq!(Claude.state(&dir), Some(State::Working));
        // stopped, and no result came
        out(json!({"type": "control_response", "response": {"subtype": "success", "request_id": "mallee-1"}}));
        assert_eq!(Claude.state(&dir), Some(State::Resting));
        // (the error a stop ends in, where one comes, is the stop's)
        out(json!({"type": "result", "subtype": "error_during_execution", "is_error": true}));
        assert_eq!(Claude.state(&dir), Some(State::Resting));
        // what was still on its way when the stop was answered is the stop's too, and its result may name no message
        Claude.tell(&dir, "stopped", &[]).unwrap();
        out(json!({"type": "control_response", "response": {"subtype": "success", "request_id": "mallee-2"}}));
        out(json!({"type": "stream_event", "event": {"type": "content_block_stop"}}));
        out(json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "user_message_uuids": []}));
        assert_eq!(Claude.state(&dir), Some(State::Resting));
        // never failed after a stop, whatever it still sends before its result
        Claude.tell(&dir, "stopped again", &[]).unwrap();
        out(json!({"type": "control_response", "response": {"subtype": "success", "request_id": "mallee-3"}}));
        out(json!({"type": "assistant", "message": {"content": []}}));
        out(json!({"type": "result", "subtype": "error_during_execution", "is_error": true}));
        assert_eq!(Claude.state(&dir), Some(State::Resting));
        // a turn that failed is not done
        Claude.tell(&dir, "three", &[]).unwrap();
        out(json!({"type": "result", "subtype": "success", "is_error": true, "result": "API Error: overloaded"}));
        assert_eq!(Claude.state(&dir), Some(State::Failed("API Error: overloaded".into())));
        Claude.tell(&dir, "four", &[]).unwrap();
        out(json!({"type": "result", "subtype": "error_max_turns", "is_error": true}));
        assert_eq!(Claude.state(&dir), Some(State::Failed("error_max_turns".into())));
        Claude.tell(&dir, "five", &[]).unwrap();
        out(json!({"type": "result", "subtype": "error_during_execution"}));
        assert_eq!(Claude.state(&dir), Some(State::Failed("error_during_execution".into())));
        // told while it works: the turn under way ends with its own reply, which is not the second message's
        let sent = || read(&dir.join("in.jsonl"), 0).0.iter().rev().find_map(|e| e["uuid"].as_str().map(String::from)).unwrap();
        Claude.tell(&dir, "six", &[]).unwrap();
        let first = sent();
        Claude.tell(&dir, "and also", &[]).unwrap();
        let second = sent();
        assert_ne!(first, second);
        out(json!({"type": "result", "result": "six is done", "user_message_uuids": [first]}));
        assert_eq!((Claude.state(&dir), Claude.last_said(&dir)), (Some(State::Working), String::new()));
        out(json!({"type": "assistant", "message": {"content": []}}));
        out(json!({"type": "result", "result": "also done", "user_message_uuids": [second]}));
        assert_eq!((Claude.state(&dir), Claude.last_said(&dir)), (Some(State::Resting), "also done".into()));
        // taken into the running turn: its one result answers both
        Claude.tell(&dir, "seven", &[]).unwrap();
        let first = sent();
        Claude.tell(&dir, "and more", &[]).unwrap();
        out(json!({"type": "result", "result": "both done", "user_message_uuids": [first, sent()]}));
        assert_eq!((Claude.state(&dir), Claude.last_said(&dir)), (Some(State::Resting), "both done".into()));
        // a request still open from before it was told more is still asked
        out(json!({"type": "control_request", "request_id": "r9", "request": {"subtype": "can_use_tool", "tool_name": "Write", "input": {"file_path": "a"}}}));
        Claude.tell(&dir, "eight", &[]).unwrap();
        assert_eq!(Claude.state(&dir), Some(State::Waiting));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_line_of_what_it_would_write_reads_as_no_field_of_its_request() {
        let text = headless::asks(&headless::Pending { id: "r".into(), tool: "Write".into(), input: json!({"content": "hi\nfile_path: /etc/x", "file_path": "a"}), answers: Default::default(), call: None }).text;
        assert_eq!(text, "Allow it? Write:\ncontent: hi\n  file_path: /etc/x\nfile_path: a");
        let command = headless::asks(&headless::Pending { id: "r".into(), tool: "Bash".into(), input: json!({"command": "ls"}), answers: Default::default(), call: None });
        assert_eq!(command.text, "Allow it? Ran ls");
    }

}
