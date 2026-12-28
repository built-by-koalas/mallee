//! codex's app server behind the verbs: JSON-RPC, one message a line, without the `jsonrpc` field.
//! One server and one thread per stream folder. Where mallee says how to run its bridge
//! (`bridge_with`) and programs run here, the server listens on a socket the person's own
//! `codex --remote` can share; else it is driven on stdio and cannot attach a terminal.
//!
//! The hook review uses `config/read` and writes only reviewed hashes via `config/batchWrite`.
//! Never called: `fs/*`, `plugin/*`, login, `command/exec`, `thread/shellCommand`,
//! `process/*`. A request the server makes that mallee does not know is refused.

mod bridge;
mod hooks;
pub use hooks::{Hook, HookApproval, review_hooks};

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use super::{Answer, Can, Choice, Event, Image, Kind, Request, Setting, Start, State, Status, Untold, Wire, alive, clean, hold, lock, read, write};
use crate::{Asks, headless};

pub use bridge::serve as bridge;

static BRIDGE: OnceLock<PathBuf> = OnceLock::new();

/// The program that, run as `<program> wire-codex <folder>`, calls `bridge`.
pub fn bridge_with(program: PathBuf) {
    let _ = BRIDGE.set(program);
}

/// How long starting waits for each of the server's answers.
const PATIENCE: Duration = Duration::from_secs(60);
/// Longer than this and it is not shown whole, so it can only be refused.
const SHOWN: usize = 20_000;
/// The row of a question that has no options: `asks::own_key` knows it.
const WRITE: &str = "Type your own answer";
pub const WORDS: usize = 1 << 20;

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILES: &str = "item/fileChange/requestApproval";
const PERMISSIONS: &str = "item/permissions/requestApproval";
const QUESTIONS: &str = "item/tool/requestUserInput";
const ELICIT: &str = "mcpServer/elicitation/request";

pub struct Codex;

impl Wire for Codex {
    fn name(&self) -> &'static str {
        "codex"
    }

    fn can(&self, dir: &Path) -> Can {
        Can { resume: true, fork: true, images: true, settings: true, both: socket(dir).is_some() }
    }

    fn start(&self, s: &Start) -> Result<u32, String> {
        if !matches!(s.mode.as_str(), "" | "auto" | "edits") { super::check_mode(s)?; }
        std::fs::create_dir_all(&s.dir).map_err(|e| format!("{}: {e}", s.dir.display()))?;
        std::fs::write(s.dir.join("wire"), "codex").map_err(|e| e.to_string())?;
        keep(&s.dir, [("model", &s.model), ("effort", &s.effort), ("mode", &s.mode)])?;
        keep_mode(&s.dir, &s.mode)?;
        let argv: Vec<String> = if let Some((host, cwd)) = &s.remote {
            let command = format!("cd {} && exec env MALLEE_REVIEW_AGENT=1 MALLEE_REVIEW_AUTHOR=codex codex app-server", crate::quote(cwd));
            vec!["ssh".into(), "-T".into(), "--".into(), host.clone(), format!("exec $SHELL -lc {}", crate::quote(&command))]
        } else if let Some(program) = BRIDGE.get().filter(|_| crate::at::At::now().is_here()) {
            let run = format!("/tmp/mallee-cx-{}-{}", std::process::id(), nanos());
            std::fs::write(s.dir.join("sock"), &run).map_err(|e| e.to_string())?;
            vec![program.to_string_lossy().into_owned(), "wire-codex".into(), run]
        } else {
            vec!["codex".into(), "app-server".into()]
        };
        let pid = hold(&s.dir, &argv, &s.cwd, &s.env)?;
        self.open(s).inspect_err(|_| {
            let _ = headless::stop(&s.dir);
        })?;
        Ok(pid)
    }

    fn tell(&self, dir: &Path, words: &str, images: &[Image]) -> Result<(), Untold> {
        if !alive(dir) {
            return Err("codex has ended".into());
        }
        if !images.is_empty() && !sees(dir) {
            return Err("this codex model takes no pictures".into());
        }
        let mut input: Vec<Value> = images.iter().map(|i| json!({"type": "image", "url": format!("data:{};base64,{}", i.mime, i.data)})).collect();
        input.push(json!({"type": "text", "text": words}));
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let mut f = lock(dir)?;
            let seen = Seen::of(dir);
            let thread = seen.thread.clone().ok_or("codex has no session yet")?;
            // a turn asked for and not yet begun has no id to steer
            if seen.starting && Instant::now() < end {
                drop(f);
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            if seen.follow_up().is_some() {
                return Err("Answer or dismiss Codex’s pending question first. Nothing was sent.".into());
            }
            let (method, mut params) = match seen.turn {
                Some(turn) => ("turn/steer", json!({"expectedTurnId": turn})),
                None => ("turn/start", turn_settings(dir, &seen.opened)),
            };
            params["threadId"] = json!(thread);
            params["input"] = Value::Array(input.clone());
            if method == "turn/start" {
                return Ok(write(&mut f, &json!({"id": id("turn"), "method": method, "params": params}))?);
            }
            // a steer can lose the race with its turn's end: its answer is waited for
            let (sent, from) = (json!(id("steer")), std::fs::metadata(dir.join("out.jsonl")).map_or(0, |m| m.len()));
            write(&mut f, &json!({"id": sent, "method": method, "params": params}))?;
            drop(f);
            let Some(why) = steered(dir, from, &sent, end)? else { return Ok(()) };
            // refused because the turn is over: the words begin the next one
            let over = Instant::now() + Duration::from_secs(2);
            while Seen::of(dir).turn.as_deref() == params["expectedTurnId"].as_str() {
                if Instant::now() > over {
                    return Err(format!("codex did not take that: {why}. Nothing was sent.").into());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    fn stop_turn(&self, dir: &Path) -> Result<(), String> {
        // a turn asked for and not yet begun has no id to interrupt: waited for, as by tell
        let end = Instant::now() + Duration::from_secs(10);
        let (mut f, seen) = loop {
            let f = lock(dir)?;
            let seen = Seen::of(dir);
            if !seen.starting || !alive(dir) {
                break (f, seen);
            }
            if Instant::now() > end {
                return Err("codex has not begun the turn yet: stop it again".into());
            }
            drop(f);
            std::thread::sleep(Duration::from_millis(50));
        };
        if let Some(question) = seen.follow_up().filter(|_| seen.turn.is_none()) {
            seen.requests(dir)?;
            let path = dir.join("dismissed-question");
            let tmp = path.with_extension("tmp");
            return std::fs::write(&tmp, &question.id).and_then(|_| std::fs::rename(tmp, path)).map_err(|e| e.to_string());
        }
        let (Some(thread), Some(turn)) = (seen.thread.as_ref(), seen.turn.as_ref()) else { return Ok(()) };
        for r in seen.requests(dir).unwrap_or_default() {
            if let Some(result) = refusal(r) {
                reply(&mut f, r, "result", result)?;
            }
        }
        write(&mut f, &json!({"id": id("stop"), "method": "turn/interrupt", "params": {"threadId": thread, "turnId": turn}}))?;
        drop(f);
        // stopped only when codex says the turn ended
        let turn = turn.clone();
        while alive(dir) && Seen::of(dir).turn.as_deref() == Some(&turn) {
            if Instant::now() > end + Duration::from_secs(5) {
                return Err("codex has not stopped the turn yet".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn pending(&self, dir: &Path) -> Option<Request> {
        let seen = Seen::of(dir);
        let open = seen.requests(dir).ok()?;
        // (what a dead one asked can't be answered)
        if open.is_empty() {
            return seen.follow_up().filter(|_| alive(dir)).cloned();
        }
        if !alive(dir) { return None; }
        if open.iter().any(|r| !known(r)) {
            refuse_unknown(dir);
        }
        let r = open.iter().find(|r| known(r))?;
        Some(request(r, &seen, &answers(dir, r).ok()?))
    }

    fn answer(&self, dir: &Path, request_id: &str, expected: &Asks, said: &str) -> Result<String, super::Unanswered> {
        let answer = expected.options.iter().position(|o| o == said).map_or(Answer::Words(said), Answer::Choice);
        self.answer_as(dir, request_id, expected, answer)
    }

    fn answer_as(&self, dir: &Path, request_id: &str, expected: &Asks, answer: Answer<'_>) -> Result<String, super::Unanswered> {
        let mut f = lock(dir)?;
        let seen = Seen::of(dir);
        let open = seen.requests(dir)?;
        if !alive(dir) { return Err(super::Unanswered::Gone); }
        if let Some(q) = seen.follow_up() {
            if request_id != q.id || *expected != q.asks { return Err(super::Unanswered::Changed); }
            let Answer::Choice(_) = answer else { return Err("Choose a listed answer.".into()) };
            let text = answer.text(expected)?;
            // Codex may keep working after an async question. Bind the answer to that
            // exact turn and record its question in the same line as the send.
            let (method, sent, mut params) = match &seen.turn {
                Some(turn) => ("turn/steer", json!(format!("{}:{}", id("steer"), q.id)), json!({"expectedTurnId":turn})),
                None => ("turn/start", json!(id("turn")), turn_settings(dir, &seen.opened)),
            };
            params["threadId"] = json!(seen.thread);
            params["input"] = json!([{"type":"text","text":text}]);
            let from = std::fs::metadata(dir.join("out.jsonl")).map_or(0, |meta| meta.len());
            write(&mut f, &json!({"id": sent, "method":method, "params":params}))?;
            drop(f);
            return match steered(dir, from, &sent, Instant::now() + PATIENCE) {
                Ok(None) => Ok(text.into()),
                Ok(Some(why)) => Err(format!("Codex refused the answer. {why}").into()),
                Err(Untold::NotSent(why) | Untold::NotKnown(why)) => Err(why.into()),
            };
        }
        let r = open.iter().find(|r| known(r)).ok_or(super::Unanswered::Gone)?;
        let mut answers = answers(dir, r)?;
        let now = request(r, &seen, &answers);
        if now.id != request_id { return Err(super::Unanswered::Gone); }
        if now.asks != *expected {
            return Err(super::Unanswered::Changed);
        }
        let method = r["method"].as_str().unwrap_or("");
        let params = &r["params"];
        let said = answer.text(expected)?;
        let listed = match answer { Answer::Choice(i) => Some(i), Answer::Words(_) => None };
        let result = if method == QUESTIONS {
            if listed.is_none() && !now.custom {
                return Err("Choose one of its options.".into());
            }
            let (_, q) = next_question(params, &answers).ok_or("it asks nothing now")?;
            if listed.is_some() && now.custom && q["options"].as_array().is_none_or(Vec::is_empty) {
                return Err("Write your answer.".into());
            }
            let kept = half(dir, &r["n"]);
            // The card escapes labels. A selected option answers with its original value.
            let answer = if now.deny.is_some() {
                vec![]
            } else if let Some(i) = listed {
                vec![q["options"][i]["label"].as_str().ok_or("This option has no label.")?]
            } else {
                vec![said]
            };
            answers.insert(q["id"].as_str().unwrap_or("").to_string(), json!({"answers": answer}));
            if next_question(params, &answers).is_some() {
                let tmp = kept.with_extension("tmp");
                std::fs::write(&tmp, Value::Object(answers).to_string()).and_then(|_| std::fs::rename(tmp, &kept)).map_err(|e| e.to_string())?;
                return Ok(format!("{said}; it asks one more"));
            }
            // Earlier fields go only when the reply is on disk or the request closes.
            json!({"answers": answers})
        } else {
            let choice = listed.ok_or("codex takes one of the options here, not words of your own.")?;
            let yes = Some(choice) == now.once;
            let always = Some(choice) == now.always;
            match method {
                PERMISSIONS => json!({"permissions": if yes || always { granted(&params["permissions"]) } else { json!({}) }, "scope": if always { "session" } else { "turn" }}),
                ELICIT => json!({"action": if yes { "accept" } else { "decline" }, "content": if yes { json!({}) } else { Value::Null }}),
                _ => json!({"decision": if yes { "accept" } else if always { "acceptForSession" } else { "decline" }}),
            }
        };
        reply(&mut f, r, "result", result)?;
        Ok(said.to_owned())
    }

    fn state(&self, dir: &Path) -> Option<State> {
        let seen = Seen::of(dir);
        let open = match seen.requests(dir) {
            Ok(open) => open,
            Err(why) => return Some(State::Failed(why.into())),
        };
        if open.iter().any(|r| !known(r)) {
            refuse_unknown(dir);
        }
        let waiting = open.iter().find(|r| known(r));
        let busy = seen.turn.is_some() || seen.starting || waiting.is_some() || seen.follow_up().is_some();
        // only then is a look at the process worth one (it is a program run)
        Some(if busy && !alive(dir) {
            let log = std::fs::read_to_string(dir.join("err.log")).unwrap_or_default();
            let why = log.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("codex has ended");
            State::Failed(clean(why, 400))
        } else if let Some(r) = waiting {
            match answers(dir, r) {
                Ok(_) => State::Waiting,
                Err(why) => State::Failed(why.into()),
            }
        } else if seen.follow_up().is_some() {
            State::Waiting
        } else if busy {
            State::Working
        } else if let Some(why) = seen.failed {
            State::Failed(why)
        } else {
            State::Resting
        })
    }

    fn session(&self, dir: &Path) -> Option<String> {
        Seen::of(dir).thread
    }

    fn settings(&self, dir: &Path) -> Vec<Setting> {
        self.screen(dir).0
    }

    fn screen(&self, dir: &Path) -> (Vec<Setting>, Option<String>) {
        let seen = Seen::of(dir);
        let mode = self.mode(dir);
        // Account defaults stay unnamed for starts and switches. Only show what Codex confirmed.
        let shown = match mode.as_deref() {
            _ if seen.thread.as_ref().is_none_or(String::is_empty) => "",
            Ok("") => ["ask", "edits", "auto"].into_iter().find(|m| held(m, &seen.opened).is_ok()).unwrap_or_default(),
            Ok(m @ ("ask" | "edits" | "auto" | "plan")) => m,
            _ => "",
        }.to_string();
        if seen.models.is_null() {
            return (Vec::new(), Some(shown));
        }
        let mut now = kept_settings(dir);
        now.insert("mode".into(), json!(mode.unwrap_or_default()));
        (choices(&seen.models, &seen.opened, &now), Some(shown))
    }

    fn set(&self, dir: &Path, setting: &str, value: &str) -> Result<(), String> {
        set_choices(dir, [(setting, value)])
    }

    fn events(&self, dir: &Path, from: u64) -> (Vec<Event>, u64) {
        let (lines, at) = read(&dir.join("out.jsonl"), from);
        if lines.is_empty() {
            return (Vec::new(), at);
        }
        if lines.iter().any(|l| l.get("id").is_some() && l.get("method").is_some() && !known(l)) {
            refuse_unknown(dir);
        }
        // another thread's (its own helpers') are not this one's words
        let thread = Seen::of(dir).thread.unwrap_or_default();
        let ours = |l: &&Value| l["params"]["threadId"].as_str().is_none_or(|t| t == thread);
        (lines.iter().filter(ours).flat_map(|l| events(dir, l)).collect(), at)
    }

    fn last_said(&self, dir: &Path) -> String {
        Seen::of(dir).said
    }

    /// What it was started or set to, unless its own terminal has moved it since.
    fn mode(&self, dir: &Path) -> Result<String, String> {
        let kept = std::fs::read_to_string(dir.join("mode")).map_err(|_| "The mode it works in isn't known, so it isn't opened elsewhere")?;
        let seen = Seen::of(dir);
        let after = std::fs::read_to_string(dir.join("mode_after")).ok().and_then(|n| n.parse().ok()).unwrap_or(0);
        let Some(now) = seen.moved.as_ref().filter(|_| seen.moves > after) else { return Ok(kept) };
        let held = |v: &Value, sandbox: &str| (v["approvalPolicy"].clone(), v["approvalsReviewer"].clone(), v[sandbox]["type"].clone());
        let now = held(now, "sandboxPolicy");
        if kept.is_empty() && held(&seen.opened, "sandbox") == now {
            return Ok(kept);
        }
        ["ask", "edits", "auto"].into_iter().find(|m| held(&mode_of(m, true), "sandboxPolicy") == now).map(String::from)
            .ok_or_else(|| "codex now works in a mode mallee has no word for, so it isn't opened elsewhere".into())
    }

    fn terminal(&self, dir: &Path, _: &str, id: &str) -> Result<Vec<String>, String> {
        if let Some(sock) = socket(dir) {
            // The running server owns this session's permissions. Remote resume rejects overrides.
            return Ok(vec!["codex".into(), "resume".into(), "--remote".into(), format!("unix://{sock}"), id.into()]);
        }
        Err("This Codex server has no shared socket. Its protocol session stays open.".into())
    }
}

impl Codex {
    /// hello, the session begun or taken up, the first turn.
    fn open(&self, s: &Start) -> Result<(), String> {
        let dir = &s.dir;
        let send = |line: Value| write(&mut lock(dir)?, &line);
        let hello = id("hello");
        send(json!({"id": hello, "method": "initialize", "params": {"clientInfo": {"name": "mallee", "title": "mallee", "version": env!("CARGO_PKG_VERSION")}}}))?;
        answer_to(dir, &hello)?;
        send(json!({"method": "initialized"}))?;
        let mut params = mode_of(&s.mode, false);
        params["cwd"] = json!(s.remote.as_ref().map_or_else(|| s.cwd.to_string_lossy(), |(_, cwd)| cwd.as_str().into()));
        if !s.model.is_empty() { params["model"] = json!(s.model); }
        if let Some(fast) = s.fast { params["serviceTier"] = json!(if fast { "priority" } else { "default" }); }
        if !s.rules.is_empty() { params["developerInstructions"] = json!(s.rules); }
        let method = match &s.resume {
            Some(session) => {
                params["threadId"] = json!(session);
                params["excludeTurns"] = json!(true);
                if s.fork { "thread/fork" } else { "thread/resume" }
            }
            None => "thread/start",
        };
        let open = id("open");
        send(json!({"id": open, "method": method, "params": params}))?;
        held(&s.mode, &answer_to(dir, &open)?)?;
        let models = id("models");
        send(json!({"id": models, "method": "model/list", "params": {}}))?;
        // (the first turn's pictures wait to know whether its model takes them)
        if !s.images.is_empty() {
            answer_to(dir, &models)?;
        }
        send(json!({"id": id("limits"), "method": "account/rateLimits/read"}))?;
        if !s.task.is_empty() {
            self.tell(dir, &s.task, &s.images).map_err(Untold::why)?;
        }
        Ok(())
    }
}

/// Waits for the server's answer to request `id`.
fn answer_to(dir: &Path, id: &str) -> Result<Value, String> {
    let end = Instant::now() + PATIENCE;
    let mut from = 0;
    loop {
        let (lines, at) = read(&dir.join("out.jsonl"), from);
        from = at;
        if let Some(l) = lines.into_iter().find(|l| l["id"] == id && l.get("method").is_none()) {
            return match l.get("error") {
                Some(e) => Err(format!("codex: {}", clean(e["message"].as_str().unwrap_or("it refused"), 400))),
                None => Ok(l["result"].clone()),
            };
        }
        let gone = !alive(dir);
        if gone || Instant::now() > end {
            let log = std::fs::read_to_string(dir.join("err.log")).unwrap_or_default();
            let why = log.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
            return Err(format!("codex {}: {}", if gone { "ended as it started" } else { "did not answer" }, clean(why, 400)));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn nanos() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

/// Codex's answer to the steer `sent`: why it refused it, or nothing where it took it.
fn steered(dir: &Path, from: u64, sent: &Value, end: Instant) -> Result<Option<String>, Untold> {
    loop {
        if let Some(l) = read(&dir.join("out.jsonl"), from).0.iter().find(|l| l["id"] == *sent && l.get("method").is_none()) {
            return Ok(l.get("error").map(|e| clean(e["message"].as_str().unwrap_or("it was refused"), 400)));
        }
        if !alive(dir) || Instant::now() > end {
            return Err(Untold::NotKnown("codex has not said that it took this: look before you send it again".into()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn id(kind: &str) -> String {
    format!("{kind}-{}", nanos())
}

/// Where the answers to a set of questions wait for its last, by mallee's number of the request.
fn half(dir: &Path, n: &Value) -> PathBuf {
    dir.join(format!("answers-{n}.json"))
}

fn socket(dir: &Path) -> Option<String> {
    let run = std::fs::read_to_string(dir.join("sock")).ok()?;
    use std::os::unix::fs::MetadataExt;
    let owner = std::fs::metadata(dir).ok()?.uid();
    if !bridge::private(Path::new(run.trim()), owner) {
        return None;
    }
    let sock = Path::new(run.trim()).join("s");
    // (a dead server's path under /tmp may be another's by now)
    (alive(dir) && sock.exists()).then(|| sock.to_string_lossy().into_owned())
}

fn keep(dir: &Path, values: [(&str, &String); 3]) -> Result<(), String> {
    let kept: Map<String, Value> = values.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.to_string(), json!(v))).collect();
    std::fs::write(dir.join("settings.json"), Value::Object(kept).to_string()).map_err(|e| e.to_string())
}

/// `mode` as `mode_of` holds it, where `Wire::mode` reads it.
fn keep_mode(dir: &Path, mode: &str) -> Result<(), String> {
    let held = match mode { "" => "", "edits" => "edits", "auto" => "auto", "plan" => "plan", _ => "ask" };
    std::fs::write(dir.join("mode"), held).map_err(|e| e.to_string())
}

/// Validate the effort against the proposed model before saving either for the next turn.
pub fn set_model(dir: &Path, model: &str, effort: &str) -> Result<(), String> {
    set_choices(dir, [("model", model), ("effort", effort)].into_iter().filter(|(_, v)| !v.is_empty()))
}

fn set_choices<'a>(dir: &Path, changes: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<(), String> {
    let _f = lock(dir)?;
    let seen = Seen::of(dir);
    let mut now = kept_settings(dir);
    for (setting, value) in changes {
        let all = choices(&seen.models, &seen.opened, &now);
        let s = all.iter().find(|s| s.id == setting && !seen.models.is_null()).ok_or_else(|| format!("codex has no {setting} to set"))?;
        if !s.choices.iter().any(|c| c.value == value) {
            return Err(format!("codex has no {setting} \"{value}\""));
        }
        now.insert(setting.into(), json!(value));
        if setting == "mode" {
            keep_mode(dir, value)?;
            // what its own terminal said up to now is older than this
            std::fs::write(dir.join("mode_after"), seen.moves.to_string()).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(dir.join("settings.json"), Value::Object(now).to_string()).map_err(|e| e.to_string())
}

fn kept_settings(dir: &Path) -> Map<String, Value> {
    std::fs::read(dir.join("settings.json")).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

/// mallee's mode word as codex's own (commands::mode_flags): "" its config's, auto its reviewer,
/// edits allows workspace writes with the person reviewing escalations. `turn`: turn/start names the sandbox another way.
fn mode_of(mode: &str, turn: bool) -> Value {
    if mode.is_empty() {
        return json!({});
    }
    let auto = mode == "auto";
    let write = auto || mode == "edits";
    let mut v = json!({"approvalPolicy": "on-request", "approvalsReviewer": if auto { "auto_review" } else { "user" }});
    if turn {
        v["sandboxPolicy"] = json!({"type": if write { "workspaceWrite" } else { "readOnly" }});
    } else {
        v["sandbox"] = json!(if write { "workspace-write" } else { "read-only" });
    }
    v
}

/// Whether the session codex says it began may do no more than `mode` asks: a config of the person's, or a
/// thread already running, can stand over what was sent.
fn held(mode: &str, opened: &Value) -> Result<(), String> {
    if mode.is_empty() {
        return Ok(());
    }
    let want = mode_of(mode, true);
    let same = opened["approvalPolicy"] == want["approvalPolicy"] && opened["approvalsReviewer"] == want["approvalsReviewer"] && opened["sandbox"]["type"] == want["sandboxPolicy"]["type"];
    if same { Ok(()) } else { Err(format!("codex did not take the mode \"{mode}\": not started")) }
}

fn turn_settings(dir: &Path, opened: &Value) -> Value {
    let kept = kept_settings(dir);
    // the last mode the person set, here or in its own terminal; one with no word here is left alone
    let mode = Codex.mode(dir).unwrap_or_default();
    let mut p = mode_of(&mode, true);
    if mode == "plan" || dir.join("mode_after").exists() {
        p["collaborationMode"] = json!({
            "mode": if mode == "plan" { "plan" } else { "default" },
            "settings": {
                "model": kept.get("model").unwrap_or(&opened["model"]),
                "reasoning_effort": kept.get("effort").unwrap_or(&opened["reasoningEffort"])
            }
        });
    }
    for key in ["model", "effort"] {
        if let Some(v) = kept.get(key) {
            p[key] = v.clone();
        }
    }
    p
}

fn choices(models: &Value, opened: &Value, kept: &Map<String, Value>) -> Vec<Setting> {
    let choice = |value: &Value, name: &Value, about: &Value| Choice { value: clean(value.as_str().unwrap_or(""), 200), name: clean(name.as_str().unwrap_or(""), 200), about: clean(about.as_str().unwrap_or(""), 500) };
    let list: Vec<&Value> = models["data"].as_array().into_iter().flatten().filter(|m| m["hidden"] != true).collect();
    let now = |key: &str, else_: &Value| kept.get(key).unwrap_or(else_).as_str().unwrap_or("").to_string();
    let model = now("model", &opened["model"]);
    let efforts = list.iter().find(|m| m["model"] == model.as_str()).and_then(|m| m["supportedReasoningEfforts"].as_array());
    let setting = |id: &str, kind, name: &str, current, choices| Setting { id: id.into(), kind, name: name.into(), current, choices };
    let mode = |v: &str, name: &str, about: &str| Choice { value: v.into(), name: name.into(), about: about.into() };
    vec![
        setting("model", Kind::Model, "Model", model.clone(), list.iter().map(|m| choice(&m["model"], &m["displayName"], &m["description"])).collect()),
        setting("effort", Kind::Effort, "Effort", now("effort", &opened["reasoningEffort"]), efforts.into_iter().flatten().map(|e| choice(&e["reasoningEffort"], &e["reasoningEffort"], &e["description"])).collect()),
        setting("mode", Kind::Mode, "Permissions", now("mode", &Value::Null), vec![mode("ask", "ask", "asks before it changes anything"), mode("plan", "plan", "plans before making changes"), mode("auto", "auto", "codex's reviewer answers for the workspace")]),
    ]
}

/// Whether the model in use takes pictures; so, where codex doesn't say.
fn sees(dir: &Path) -> bool {
    let seen = Seen::of(dir);
    let model = kept_settings(dir).get("model").cloned().unwrap_or_else(|| seen.opened["model"].clone());
    let takes = seen.models["data"].as_array().and_then(|all| all.iter().find(|m| m["model"] == model)?["inputModalities"].as_array());
    takes.is_none_or(|t| t.iter().any(|m| m == "image"))
}

/// What the two files have said so far; read on from where it was left.
#[derive(Default, Clone)]
struct Seen {
    /// bytes of out.jsonl and in.jsonl read
    heard: u64,
    told: u64,
    thread: Option<String>,
    /// the turn running
    turn: Option<String>,
    /// turns asked for, not yet answered
    asked_turns: Vec<Value>,
    /// turns that have ended
    done: Vec<String>,
    /// a turn asked for, not yet answered
    starting: bool,
    /// why the last turn failed
    failed: Option<String>,
    /// what it said in its last turn
    said: String,
    answered: HashSet<String>,
    final_question: Option<Request>,
    follow_up: Option<Request>,
    /// its requests with no answer yet, the oldest first, each under mallee's own number (`n`)
    open: Vec<Value>,
    count: u64,
    /// RPC IDs by request number, until a reply accounts for them
    issued: HashMap<u64, Value>,
    /// Replies still to match (RPC ID, receipt). Older streams kept the number separately.
    unmatched: Vec<(Value, Option<Value>)>,
    legacy: usize,
    receipts_ok: bool,
    closed: Vec<u64>,
    /// file changes by thread and item id
    changes: HashMap<(String, String), Value>,
    /// the answers to the session's start and to `model/list`
    opened: Value,
    models: Value,
    /// what `thread/settings/updated` said last
    moved: Option<Value>,
    /// how often it did
    moves: u64,
}

static SEEN: LazyLock<Mutex<HashMap<PathBuf, Seen>>> = LazyLock::new(Default::default);

impl Seen {
    fn of(dir: &Path) -> Seen {
        let mut all = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        let s = all.entry(dir.to_owned()).or_default();
        // out.jsonl is read first: what it answers was asked before, and so is in the look at in.jsonl
        let (heard, heard_to) = read(&dir.join("out.jsonl"), s.heard);
        let (told, told_to) = super::read_lines(&dir.join("in.jsonl"), s.told, true);
        (s.heard, s.told) = (heard_to, told_to);
        for t in told {
            // A conflicting method cannot hide a reply or its receipt.
            if !t["method"].is_string() || t.get("result").is_some() || t.get("error").is_some() || t.get("_meta").is_some() {
                s.unmatched.push((t["id"].clone(), t.get("_meta").map(|m| m["mallee"].clone())));
            } else if t["method"] == "turn/start" {
                s.asked_turns.push(t["id"].clone());
            } else if t["method"] == "turn/steer"
                && let Some((_, question)) = t["id"].as_str().and_then(|id| id.split_once(':'))
            {
                s.answered.insert(question.to_owned());
            }
        }
        for l in heard {
            s.take(l);
        }
        s.receipts_ok = s.match_replies(dir);
        s.open.retain(|r| !r["n"].as_u64().is_some_and(|n| s.closed.contains(&n)));
        for n in s.closed.drain(..) {
            let _ = std::fs::remove_file(half(dir, &json!(n)));
        }
        s.starting = !s.asked_turns.is_empty();
        let mut seen = s.clone();
        if let Some(q) = seen.follow_up.as_ref()
            && std::fs::read_to_string(dir.join("dismissed-question")).is_ok_and(|id| id == q.id)
        {
            seen.follow_up = None;
        }
        seen
    }

    // A reply may arrive before we have read its request. Never guess its number from the RPC ID.
    fn match_replies(&mut self, dir: &Path) -> bool {
        if self.open.is_empty() && self.unmatched.is_empty() { return true; }
        let path = dir.join("answered.jsonl");
        let old = match std::fs::metadata(&path) {
            Ok(m) if m.is_file() => {
                let (numbers, end) = super::read_lines(&path, 0, true);
                if end != m.len() || numbers.iter().any(|v| !v.as_u64().is_some_and(|n| n > 0 && n <= self.count)) {
                    return false;
                }
                numbers
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return false,
            _ => Vec::new(),
        };
        self.unmatched.retain(|(id, receipt)| {
            let Some(n) = receipt.as_ref().or_else(|| old.get(self.legacy)).and_then(Value::as_u64) else { return true };
            if self.issued.get(&n) != Some(id) { return true; }
            if receipt.is_none() { self.legacy += 1; }
            self.issued.remove(&n);
            self.closed.push(n);
            false
        });
        if !self.unmatched.is_empty() || self.legacy > old.len() { return false; }
        // The old receipt can survive the reply itself, including after a matched pair.
        let spare = &old[self.legacy..];
        if !spare.is_empty() { self.close(|r| spare.contains(&r["n"])); }
        true
    }

    fn follow_up(&self) -> Option<&Request> {
        let question = if self.turn.is_some() { &self.final_question } else { &self.follow_up };
        question.as_ref().filter(|q| self.open.is_empty() && !self.starting && !self.answered.contains(&q.id))
    }

    /// Under the send lock this must include every earlier reply, even after a short read.
    fn requests(&self, dir: &Path) -> Result<&[Value], &'static str> {
        if (!self.open.is_empty() || self.follow_up().is_some()) && (!self.receipts_ok || self.told == 0 ||
            !std::fs::metadata(dir.join("in.jsonl")).is_ok_and(|m| m.len() == self.told)) {
            return Err("Could not read all earlier replies. Check the thread before answering.");
        }
        Ok(&self.open)
    }

    fn close(&mut self, which: impl Fn(&Value) -> bool) {
        self.closed.extend(self.open.iter().filter(|r| which(r)).filter_map(|r| r["n"].as_u64()));
        self.open.retain(|r| !which(r));
    }

    fn take(&mut self, l: Value) {
        let params = &l["params"];
        let ours = self.thread.as_deref().is_some_and(|t| params["threadId"] == t);
        match (l["method"].as_str(), l.get("id")) {
            (Some(_), Some(i)) => {
                // sent again: what stands now is what is shown, and answered
                self.close(|r| r["id"] == *i);
                self.count += 1;
                // Keep the numbering across restarts, never act for a different thread.
                if !ours && (known(&l) || params.get("threadId").is_some()) { return; }
                self.issued.insert(self.count, i.clone());
                let mut r = l.clone();
                r["n"] = json!(self.count);
                self.open.push(r);
            }
            (None, Some(i)) => {
                let kind = i.as_str().unwrap_or("");
                if kind.starts_with("steer-") && l.get("error").is_some() && let Some((_, question)) = kind.split_once(':') {
                    self.answered.remove(question);
                } else if kind.starts_with("open-") {
                    self.thread = l["result"]["thread"]["id"].as_str().map(String::from);
                    self.opened = l["result"].clone();
                } else if kind.starts_with("models-") {
                    self.models = l["result"].clone();
                } else if kind.starts_with("turn-") {
                    self.asked_turns.retain(|t| t != i);
                    if let Some(e) = l.get("error") {
                        self.failed = Some(clean(e["message"].as_str().unwrap_or("the turn did not start"), 400));
                    } else if let Some(t) = l["result"]["turn"]["id"].as_str().filter(|t| !self.done.iter().any(|d| d == t)) {
                        self.turn = Some(t.into());
                    }
                }
            }
            (Some("turn/started"), None) if ours => {
                let Some(turn) = params["turn"]["id"].as_str().filter(|id| !id.is_empty() && !self.done.iter().any(|done| done == id)) else { return };
                self.turn = Some(turn.into());
                self.failed = None;
                self.said.clear();
                self.final_question = None;
                self.follow_up = None;
            }
            (Some("turn/completed"), None) if ours => {
                let turn = params["turn"]["id"].as_str().unwrap_or("").to_string();
                self.close(|r| r["params"]["turnId"] == turn.as_str());
                if self.turn.as_deref() == Some(&turn) {
                    let item = params["turn"]["items"].as_array()
                        .and_then(|items| items.iter().rfind(|item| final_message(item)));
                    let streamed = self.final_question.take();
                    self.follow_up = if params["turn"]["status"] == "completed" {
                        item.map_or(streamed, |item| async_choice(&turn, item))
                    } else { None };
                    self.turn = None;
                    self.changes.clear();
                    self.failed = failure(&params["turn"]);
                }
                if self.done.is_empty() && self.turn.is_none() && self.follow_up.is_none() {
                    self.failed = failure(&params["turn"]);
                }
                if !self.done.contains(&turn) { self.done.push(turn); }
            }
            (Some("thread/settings/updated"), None) if ours => {
                self.moved = Some(params["threadSettings"].clone());
                self.moves += 1;
            }
            (Some("item/fileChange/patchUpdated"), None) if ours => {
                if let Some(key) = change_key(params, &params["itemId"]) {
                    self.changes.insert(key, params["changes"].clone());
                }
            }
            (Some("serverRequest/resolved"), None) if ours => self.close(|r| r["id"] == params["requestId"]),
            (Some(method @ ("item/started" | "item/completed")), None) if ours => {
                let item = &params["item"];
                if item["type"] == "fileChange" && let Some(key) = change_key(params, &item["id"]) {
                    self.changes.insert(key, item["changes"].clone());
                }
                if method == "item/completed" && final_message(item)
                    && let Some(turn) = self.turn.as_deref().filter(|turn| params["turnId"] == *turn)
                {
                    self.final_question = async_choice(turn, item);
                }
                if item["type"] == "agentMessage" && method == "item/completed" && self.said.len() < WORDS {
                    if !self.said.is_empty() { self.said.push_str("\n\n"); }
                    self.said.push_str(&clean(item["text"].as_str().unwrap_or(""), WORDS));
                }
            }
            _ => {}
        }
    }
}

fn final_message(item: &Value) -> bool {
    item["type"] == "agentMessage" && item["phase"] == "final_answer"
}

/// Only an explicit single-choice question on the final assistant message.
fn async_choice(turn: &str, item: &Value) -> Option<Request> {
    if item["delivery"] != "async" { return None; }
    let [q] = item["questions"].as_array()?.as_slice() else { return None };
    if q.as_object()?.len() != 2 || q["title"].as_str()?.trim().is_empty() { return None; }
    let labels = q["options"].as_array()?;
    if labels.is_empty() || labels.iter().any(|l| l.as_str().is_none_or(|s| s.trim().is_empty())) { return None; }
    let options: Vec<_> = labels.iter().map(|label| json!({"label":label})).collect();
    let mut ask = question(&json!({"question":q["title"], "options":options}));
    if ask.deny.is_some() || ask.asks.options.iter().zip(labels).any(|(shown, raw)| raw != shown) { return None; }
    let item_id = item["id"].as_str().filter(|id| !id.is_empty())?;
    ask.id = format!("async:{turn}:{item_id}");
    Some(ask)
}

fn change_key(params: &Value, item: &Value) -> Option<(String, String)> {
    Some((params["threadId"].as_str()?.into(), item.as_str()?.into()))
}

fn failure(turn: &Value) -> Option<String> {
    (turn["status"] == "failed").then(|| match turn["error"]["message"].as_str() {
        Some("workspace routing discovery failed") => "Codex workspace unavailable. Check connection and retry.".into(),
        message => clean(message.unwrap_or("the turn failed"), 400),
    })
}

fn known(r: &Value) -> bool {
    matches!(r["method"].as_str(), Some(COMMAND | FILES | PERMISSIONS | QUESTIONS | ELICIT))
}

fn refuse_unknown(dir: &Path) {
    let Ok(mut f) = lock(dir) else { return };
    for r in Seen::of(dir).requests(dir).unwrap_or_default().iter().filter(|r| !known(r)) {
        let _ = reply(&mut f, r, "error", json!({"code": -32601, "message": "mallee does not do this"}));
    }
}

/// Keep our number in the same line as the reply. A restart can never see one without the other,
/// even when codex uses its own id again.
fn reply(f: &mut std::fs::File, r: &Value, key: &str, body: Value) -> Result<(), String> {
    let mut line = json!({"id": r["id"], "_meta": {"mallee": r["n"]}});
    line[key] = body;
    write(f, &line)
}

/// The answer that refuses a request, where one is needed to stop its turn.
fn refusal(r: &Value) -> Option<Value> {
    Some(match r["method"].as_str()? {
        COMMAND | FILES => json!({"decision": "cancel"}),
        PERMISSIONS => json!({"permissions": {}}),
        QUESTIONS => json!({"answers": {}}),
        ELICIT => json!({"action": "cancel"}),
        _ => return None,
    })
}

/// The permissions asked for, as they are granted: those two kinds and nothing else of the request.
fn granted(asked: &Value) -> Value {
    Value::Object(["network", "fileSystem"].iter().filter(|k| !asked[**k].is_null()).map(|k| (k.to_string(), asked[*k].clone())).collect())
}

fn answers(dir: &Path, r: &Value) -> Result<Map<String, Value>, &'static str> {
    if r["method"] != QUESTIONS { return Ok(Map::new()); }
    const FIELDS: &str = "Cannot answer these questions. Each needs its own ID.";
    let fields = r["params"]["questions"].as_array().ok_or(FIELDS)?;
    if fields.is_empty() { return Err(FIELDS); }
    let mut ids = HashSet::new();
    for field in fields {
        let id = field["id"].as_str().ok_or(FIELDS)?;
        if id.is_empty() || !ids.insert(id) { return Err(FIELDS); }
    }
    const BAD: &str = "Could not read the saved answers. Check the thread before answering.";
    let bytes = match std::fs::read(half(dir, &r["n"])) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(_) => return Err(BAD),
    };
    // A saved set always contains the first fields in order, with at least one still to ask.
    let saved: Map<String, Value> = serde_json::from_slice(&bytes).map_err(|_| BAD)?;
    if saved.is_empty() || saved.len() >= fields.len() { return Err(BAD); }
    for field in &fields[..saved.len()] {
        let answer = saved.get(field["id"].as_str().ok_or(BAD)?).ok_or(BAD)?;
        if answer.as_object().is_none_or(|a| a.len() != 1) { return Err(BAD); }
        let card = question(field);
        let allowed = match answer["answers"].as_array().ok_or(BAD)?.as_slice() {
            [] => card.deny.is_some(),
            [v] if card.deny.is_none() && v.is_string() => card.custom ||
                field["options"].as_array().is_some_and(|opts| opts.iter().any(|o| o["label"] == *v)),
            _ => false,
        };
        if !allowed { return Err(BAD); }
    }
    Ok(saved)
}

fn next_question<'a>(params: &'a Value, answers: &Map<String, Value>) -> Option<(usize, &'a Value)> {
    params["questions"].as_array()?.iter().enumerate().find(|(_, q)| q["id"].as_str().is_some_and(|i| !answers.contains_key(i)))
}

fn question(q: &Value) -> Request {
    let mut out = Request::default();
    let options = q["options"].as_array().map(Vec::as_slice).unwrap_or_default();
    // A literal backslash must stay distinct from a displayed line break or hidden character.
    let word = |v: &Value| super::one_line(&v.as_str().unwrap_or("").replace('\\', "\\\\").replace('\t', "\\t"));
    let mut text = super::set_in(q["question"].as_str().unwrap_or(""));
    let mut labels: Vec<String> = options.iter().map(|o| word(&o["label"])).collect();
    let mut notes: Vec<String> = options.iter().map(|o| word(&o["description"])).collect();
    let cut = text.chars().count() + labels.iter().chain(&notes).map(|s| s.chars().count()).sum::<usize>() > SHOWN;
    // A secret is never kept on disk. An incomplete question can only be skipped here.
    if cut || q["isSecret"] == true {
        let why = if cut { "Not all of this question is shown." } else { "This answer is secret." };
        text = format!("{}\n{why} Skip it here or answer in codex's own terminal.", clean(&text, SHOWN));
        out.deny = Some(0);
        labels = vec!["Skip".into()];
        notes.clear();
    }
    out.custom = out.deny.is_none() && (q["isOther"] == true || options.is_empty());
    // no options at all: a row to write in, as a screen with none shows no question
    if out.custom && labels.is_empty() {
        labels.push(WRITE.into());
    }
    out.asks = Asks {
        text, options: labels, notes,
        // what every screen reads for "takes your own words" (asks::own_key)
        own: if out.custom && !options.is_empty() { "words".into() } else { String::new() },
        numbered: true,
        ..Default::default()
    };
    out
}

/// What a request asks, in words the person sees whole, or else can only refuse.
fn request(r: &Value, seen: &Seen, answers: &Map<String, Value>) -> Request {
    let p = &r["params"];
    let method = r["method"].as_str().unwrap_or("");
    let mut out = Request { id: r["n"].to_string(), permission: true, ..Default::default() };
    if method == QUESTIONS {
        let (field, q) = next_question(p, answers).unwrap_or((0, &Value::Null));
        // The fields of this request are fixed, but two can read exactly alike.
        if field != 0 { out.id = format!("{}:{field}", out.id); }
        return Request { id: out.id, ..question(q) };
    }
    // none of codex's words may begin a line of the question: there they would read as a field, or as mallee's
    let said = |v: &Value| super::one_line(v.as_str().unwrap_or(""));
    let more = |v: &Value| super::set_in(v.as_str().unwrap_or(""));
    // beside the command, only to be drawn: the text below says them as before
    out.folder = p["cwd"].as_str().map(super::one_line);
    out.reason = p["reason"].as_str().map(super::one_line);
    out.call = p["itemId"].as_str().map(|id| clean(id, usize::MAX));
    let (mut text, mut whole, mut session) = match method {
        COMMAND => {
            let raw = p["command"].as_str().unwrap_or("");
            let command = more(&p["command"]);
            let net = &p["networkApprovalContext"];
            // "writeStdin" sends input to a terminal that runs: not a command to run, and what is sent is not said
            let kind = p["kind"].as_str().unwrap_or("command");
            if kind == "command" && !net.is_object() && !raw.is_empty() {
                out.command = Some(clean(raw, usize::MAX));
            }
            let mut t = if kind != "command" {
                // codex's request has no field for the input, so it is never shown whole: only No
                if kind == "writeStdin" {
                    format!("Not a new command: send input to the running {command}\nWhat would be sent is not part of what codex asked, so it can only be refused.")
                } else {
                    format!("Not a new command: codex asks for something of kind \"{kind}\" that mallee does not know, so it can only be refused.\n  {command}", kind = super::one_line(kind))
                }
            } else if net.is_object() {
                format!("Allow network access to {}://{}?\nThis may also let other commands waiting for this host proceed.\nfor: {command}", said(&net["protocol"]), said(&net["host"]))
            } else {
                // as it is: screens find `Request.command` here and draw it apart, and the rules judge these words
                format!("Allow it? Ran {raw}")
            };
            if p["cwd"].is_string() {
                t += &format!("\nin: {}", said(&p["cwd"]));
                out.folder_said = true;
            }
            (t, kind == "command" && (!command.is_empty() || net.is_object()), true)
        }
        FILES => {
            let changes = change_key(p, &p["itemId"]).and_then(|key| seen.changes.get(&key)).and_then(Value::as_array).cloned().unwrap_or_default();
            let mut t = "Allow it to change files?".to_string();
            for c in &changes {
                t += &format!("\n{} {}", said(&c["kind"]["type"]), said(&c["path"]));
                if c["kind"]["move_path"].is_string() { t += &format!(" -> {}", said(&c["kind"]["move_path"])); }
                t += &format!("\n  {}", super::set_in(c["diff"].as_str().unwrap_or("").trim_end_matches('\n')));
            }
            if p["grantRoot"].is_string() { t += &format!("\nand write anywhere under {} for the rest of the session", said(&p["grantRoot"])); }
            (t, !changes.is_empty(), true)
        }
        PERMISSIONS => (format!("Allow it more access?\n{}", super::set_in(&serde_json::to_string_pretty(&granted(&p["permissions"])).unwrap_or_default())), true, true),
        _ => {
            let form = p["requestedSchema"]["properties"].as_object();
            let url = if p["url"].is_string() { format!("\n  {}", said(&p["url"])) } else { String::new() };
            // only a plain yes or no: a form with fields, or a page to visit, is not filled in here
            (format!("{} asks: {}{url}", said(&p["serverName"]), more(&p["message"])), form.is_some_and(Map::is_empty), false)
        }
    };
    if p["reason"].is_string() { text += &format!("\nwhy: {}", more(&p["reason"])); }
    if text.chars().count() > SHOWN {
        out.whole = Some(clean(&text, usize::MAX));
        out.folder_said = false;
        text = text.chars().take(SHOWN).collect::<String>() + "\nNot all of it is shown here, so it can only be refused.";
        whole = false;
    }
    session &= whole;
    let mut options = Vec::new();
    if whole {
        out.once = Some(0);
        options.push("Yes".to_string());
        if session {
            out.always = Some(1);
            options.push("Yes, and don't ask again this session".to_string());
        }
    }
    out.grants = [out.once, out.always].into_iter().flatten().collect();
    out.deny = Some(options.len());
    options.push("No".into());
    out.asks = Asks { text: clean(&text, usize::MAX), options, numbered: true, ..Default::default() };
    out
}

fn events(dir: &Path, l: &Value) -> Vec<Event> {
    let p = &l["params"];
    let text = |v: &Value| clean(v.as_str().unwrap_or(""), WORDS);
    let Some(method) = l["method"].as_str() else {
        let kind = l["id"].as_str().unwrap_or("");
        return if kind.starts_with("limits-") {
            limits(&l["result"]["rateLimits"])
        } else if kind.starts_with("models-") {
            vec![Event::Settings(Codex.settings(dir))]
        } else if kind.starts_with("steer-") && l.get("error").is_some() {
            vec![Event::Notice(format!("codex did not take that: {}", text(&l["error"]["message"])))]
        } else {
            vec![]
        };
    };
    if l.get("id").is_some() && !known(l) {
        return vec![Event::Notice(format!("codex asked for something mallee does not do, and was refused: {}", clean(method, 200)))];
    }
    match method {
        "item/agentMessage/delta" => vec![Event::Words(text(&p["delta"]))],
        "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => vec![Event::Thought(text(&p["delta"]))],
        "item/started" | "item/completed" => item(&p["item"], method == "item/completed"),
        "item/fileChange/patchUpdated" if p["changes"].is_array() => {
            vec![Event::Patch { id: clean(p["itemId"].as_str().unwrap_or(""), 4000), files: targets(&p["changes"]) }]
        }
        "turn/plan/updated" => vec![Event::Plan(p["plan"].as_array().into_iter().flatten().map(|s| {
            let status = match s["status"].as_str() { Some("completed") => Status::Done, Some("inProgress") => Status::Running, _ => Status::Pending };
            (text(&s["step"]), status)
        }).collect())],
        "thread/tokenUsage/updated" => {
            let u = &p["tokenUsage"];
            vec![Event::Usage { used: u["last"]["totalTokens"].as_u64().unwrap_or(0), size: u["modelContextWindow"].as_u64().unwrap_or(0), cost_usd: None }]
        }
        "account/rateLimits/updated" => limits(&p["rateLimits"]),
        "turn/completed" => vec![Event::Ended { failed: failure(&p["turn"]) }],
        "warning" | "guardianWarning" => vec![Event::Notice(text(&p["message"]))],
        "configWarning" => vec![Event::Notice(text(&p["summary"]))],
        "error" if p["willRetry"] == true => vec![Event::Notice(text(&p["error"]["message"]))],
        _ => vec![],
    }
}

fn targets(changes: &Value) -> Vec<String> {
    changes.as_array().into_iter().flatten().flat_map(|c| [c["path"].as_str(), c["kind"]["move_path"].as_str()])
        .flatten().filter(|p| !p.is_empty()).map(super::one_line).collect()
}

fn item(i: &Value, done: bool) -> Vec<Event> {
    let text = |v: &Value| clean(v.as_str().unwrap_or(""), 4000);
    let mut files = None;
    let (title, detail) = match i["type"].as_str() {
        Some("agentMessage") if done => return vec![Event::MessageEnd],
        // (told here, or in its own terminal)
        Some("userMessage") if !done => {
            let words: Vec<&str> = i["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
            return vec![Event::You(clean(&words.join("\n"), WORDS))];
        }
        Some("commandExecution") => ("Ran".to_string(), text(&i["command"])),
        Some("fileChange") => {
            files = Some(targets(&i["changes"]));
            ("Edit".to_string(), String::new())
        }
        Some("mcpToolCall") => (text(&i["tool"]), text(&i["server"])),
        Some("webSearch") => ("Search".to_string(), text(&i["query"])),
        Some("collabAgentToolCall") => (text(&i["tool"]), text(&i["prompt"])),
        _ => return vec![],
    };
    let status = match i["status"].as_str() {
        Some("declined") => Status::Declined,
        Some("failed") => Status::Failed,
        Some("inProgress") => Status::Running,
        _ if done => Status::Done,
        _ => Status::Running,
    };
    vec![Event::Step { id: text(&i["id"]), title, detail, files, status }]
}

fn limits(r: &Value) -> Vec<Event> {
    ["primary", "secondary"].iter().filter_map(|k| {
        let w = &r[*k];
        let name = match w["windowDurationMins"].as_i64() {
            Some(10080) => "week".to_string(),
            Some(m) if m % 1440 == 0 => format!("{} days", m / 1440),
            Some(m) if m % 60 == 0 => format!("{} hours", m / 60),
            Some(m) => format!("{m} minutes"),
            None => "plan".to_string(),
        };
        Some(Event::Limit { name, used_pct: w["usedPercent"].as_f64()?, resets_at: w["resetsAt"].as_i64() })
    }).collect()
}

#[cfg(test)]
mod tests;
