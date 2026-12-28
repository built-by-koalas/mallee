//! The Agent Client Protocol, v1: JSON-RPC, one line each, to grok, opencode and agy
//! (agentclientprotocol.com; what each offers is what its `initialize` says). We declare no file and
//! no terminal ability of ours: the agent does its own work under its own permission rules.
//!
//! The folder also has `session` (its id), `hello` and `session.json` (what initialize and the
//! session's start answered) and `skip` (where a loaded session's replay ends).
//!
//! Its requests are numbered as they come (`Request::id`), and an answer names the number it is for
//! (`_meta`), so that an id it uses again is a new question. One is open until it is answered, its
//! turn ends, the turn is stopped, the id comes again, or the agent is gone.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Can, Choice, Event, Image, Kind, Request, Setting, Start, State, Status, Untold, Wire, alive, clean, hold, lock, read, write};
use crate::Asks;

pub struct Acp;

const PERMISSION: &str = "session/request_permission";
const WORDS: usize = 1 << 20;

/// What the two files have said so far; read on from where it was left.
#[derive(Default, Clone)]
struct Seen {
    told: u64,
    heard: u64,
    session: Option<String>,
    /// ids of the requests we made that have no answer yet, with their method and the mode asked for
    open: Vec<(u64, String, Option<String>)>,
    /// the config options and the mode, as it last said them
    config: Option<Value>,
    mode: Option<String>,
    /// the numbers of its requests that in.jsonl answers
    answered: Vec<u64>,
    /// its requests of this turn, by number
    asked: Vec<(u64, Value)>,
    /// how many it has asked
    count: u64,
    /// the ids of our prompts
    prompts: Vec<u64>,
    /// the turn was told to stop
    cancelled: bool,
    /// each tool call as last told, for a permission that names only its id
    tools: HashMap<String, Value>,
    saying: String,
    said: String,
    /// why the last turn ended badly
    failed: Option<String>,
}

impl Seen {
    fn update_config(&mut self, options: &Value) {
        fn mode(options: &Value) -> Option<&str> {
            options.as_array()?.iter().find(|o| o["category"] == "mode")?["currentValue"].as_str()
        }
        // A model or effort change can repeat all the options, including the opening mode.
        if let Some(now) = mode(options) && self.mode.as_deref().or_else(|| self.config.as_ref().and_then(mode)) != Some(now) {
            self.mode = Some(now.into());
        }
        self.config = Some(options.clone());
    }

    fn for_this_session(&self, line: &Value) -> bool {
        match line["params"].get("sessionId") {
            Some(id) => self.session.as_deref().is_some_and(|s| id == s),
            None => !matches!(line["method"].as_str(), Some(PERMISSION | "session/update")),
        }
    }
}

static SEEN: LazyLock<Mutex<HashMap<PathBuf, Seen>>> = LazyLock::new(Default::default);

/// Reads on in both files. Under `lock` what it says of requests holds.
fn seen(dir: &Path) -> Seen {
    let mut all = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let s = all.entry(dir.to_owned()).or_default();
    if s.session.is_none() { s.session = session_id(dir).ok().filter(|id| !id.is_empty()); }
    // out.jsonl is read first: what it answers was asked before, and so is in the look at in.jsonl
    let (heard, heard_to) = read(&dir.join("out.jsonl"), s.heard);
    let (told, at) = read(&dir.join("in.jsonl"), s.told);
    s.told = at;
    for l in told {
        match (l["method"].as_str(), l.get("id")) {
            (Some(method), Some(id)) => {
                if method == "session/prompt" {
                    (s.cancelled, s.failed) = (false, None);
                    s.prompts.extend(id.as_u64());
                }
                if let Some(id) = id.as_u64() { s.open.push((id, method.into(), l["params"]["modeId"].as_str().map(String::from))); }
            }
            (Some("session/cancel"), None) => s.cancelled = true,
            (None, Some(_)) => s.answered.extend(l["result"]["_meta"]["mallee"].as_u64().or(l["error"]["data"]["mallee"].as_u64())),
            _ => {}
        }
    }
    s.heard = heard_to;
    for l in heard {
        match (l["method"].as_str(), l.get("id")) {
            // Even a foreign request reusing an RPC id closes the old card and keeps its place in the log.
            (Some(_), Some(id)) => {
                s.asked.retain(|(_, a)| a["id"] != *id);
                s.count += 1;
                if s.for_this_session(&l) { s.asked.push((s.count, l)); }
            }
            (Some("session/update"), None) if s.for_this_session(&l) => {
                let u = &l["params"]["update"];
                match u["sessionUpdate"].as_str() {
                    Some("agent_message_chunk") if s.saying.len() < WORDS => s.saying += u["content"]["text"].as_str().unwrap_or(""),
                    Some("config_option_update") => s.update_config(&u["configOptions"]),
                    Some("current_mode_update") => if let Some(mode) = u["currentModeId"].as_str() { s.mode = Some(mode.into()); },
                    Some("tool_call" | "tool_call_update") => {
                        let kept = s.tools.entry(u["toolCallId"].as_str().unwrap_or("").into()).or_insert_with(|| json!({}));
                        merge(kept, u);
                    }
                    _ => {}
                }
            }
            (None, Some(id)) => {
                let Some(i) = s.open.iter().position(|(ours, ..)| Some(*ours) == id.as_u64()) else { continue };
                let (_, method, mode) = s.open.remove(i);
                if let Some(o) = l["result"].get("configOptions") {
                    if method == "session/set_config_option" { s.update_config(o); } else { s.config = Some(o.clone()); }
                }
                if method == MODES && l.get("error").is_none() { s.mode = mode; }
                if method == "session/prompt" {
                    s.said = std::mem::take(&mut s.saying);
                    s.asked.clear();
                    s.tools.clear();
                    s.failed = ended(&l);
                }
            }
            _ => {}
        }
    }
    s.clone()
}

/// What an update names stands over what was kept.
fn merge(kept: &mut Value, new: &Value) {
    for (k, v) in new.as_object().into_iter().flatten() {
        // (what a tool gave back is never asked about, and can be large)
        if !v.is_null() && k != "rawOutput" { kept[k] = v.clone(); }
    }
}

/// Why a prompt's answer is no good end.
fn ended(answer: &Value) -> Option<String> {
    if let Some(e) = answer.get("error") {
        return Some(clean(e["message"].as_str().unwrap_or("the turn failed"), 500));
    }
    match answer["result"]["stopReason"].as_str() {
        Some("end_turn" | "cancelled") => None,
        Some("max_tokens") => Some("it reached its limit of output".into()),
        Some("max_turn_requests") => Some("it reached its limit of steps in one turn".into()),
        Some("refusal") => Some("it refused".into()),
        _ => Some("the turn ended without saying why".into()),
    }
}

fn busy(s: &Seen) -> bool {
    s.open.iter().any(|(_, m, _)| m == "session/prompt")
}

/// Its open requests; what can't be answered by the person is answered here: an unknown kind
/// refused, one of a stopped turn cancelled. Called with the lock held.
fn open_requests(dir: &Path, f: &mut std::fs::File) -> Vec<(u64, Value)> {
    let s = seen(dir);
    let mut open = Vec::new();
    for (n, r) in s.asked.iter().filter(|(n, _)| !s.answered.contains(n)) {
        let reply = if r["method"] != PERMISSION {
            json!({"jsonrpc": "2.0", "id": r["id"], "error": {"code": -32601, "message": "mallee does not do this", "data": {"mallee": n}}})
        } else if s.cancelled || !busy(&s) || request(*n, r, &s.tools, dir).asks.options.is_empty() {
            outcome(*n, r, json!({"outcome": "cancelled"}))
        } else {
            open.push((*n, r.clone()));
            continue;
        };
        let _ = write(f, &reply);
    }
    open
}

fn outcome(n: u64, r: &Value, outcome: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": r["id"], "result": {"outcome": outcome, "_meta": {"mallee": n}}})
}

const MAX_OPTIONS: usize = 12;
const MAX_NAME: usize = 500;

/// The options a person may be shown: (label, optionId, kind). One of an unknown kind is not offered.
fn options(r: &Value) -> Vec<(String, String, &'static str)> {
    let mut out: Vec<(String, String, &str)> = Vec::new();
    let Some(all) = r["params"]["options"].as_array() else { return out };
    // The reply carries only the id, so even an option we won't show must not share it.
    let mut ids = HashSet::new();
    if all.iter().filter_map(|o| o["optionId"].as_str()).any(|id| !ids.insert(id)) { return out; }
    let has_once = all.iter().any(|o| o["kind"] == "reject_once");
    for o in all.iter().take(MAX_OPTIONS) {
        let (kind, action) = match o["kind"].as_str() {
            Some("allow_once") => ("allow_once", "Allow once"),
            Some("allow_always") => ("allow_always", "Allow always"),
            Some("reject_once") => ("reject_once", "Reject once"),
            // never for good where it can be refused once: the agent keeps that
            Some("reject_always") if !has_once => ("reject_always", "Reject always"),
            _ => continue,
        };
        let Some(id) = o["optionId"].as_str() else { continue };
        // Screens and commands read the action first. Only the kind can make it a refusal.
        let name = o["name"].as_str().unwrap_or(action);
        let mut label = match (kind, name) {
            ("allow_once", "Yes" | "Yes, proceed") | ("allow_always", "Always allow")
            | ("reject_once", "No" | "Reject" | "No, keep planning") => name.to_owned(),
            _ if name == action => action.to_owned(),
            _ => format!("{action} (agent label “{}”)", clean(name, MAX_NAME).replace('\n', "\\n")),
        };
        while out.iter().any(|(l, ..)| *l == label) {
            label += " (again)";
        }
        out.push((label, id.to_string(), kind));
    }
    out
}

/// The most of a request that is shown: past it, it can only be refused.
const SHOWN: usize = 20_000;

/// What a command's input says of running it: the command, and where and how long.
const RUNS: &[&str] = &["command", "cwd", "workdir", "description", "timeout", "is_background"];

/// How much a mode asks before it acts; None for one mallee can't place. ("" is the agent's own default: asking.)
fn asking(mode: &str) -> Option<u8> {
    match mode {
        "plan" => Some(3),
        "" | "ask" | "default" | "build" => Some(2),
        "edits" | "accept-edits" | "acceptEdits" => Some(1),
        "auto" | "auto-accept" | "bypassPermissions" | "always-approve" => Some(0),
        _ => None,
    }
}

/// The least a mode may ask that a yes leads to: what the person set (the last `set`, else what it started in), and
/// no more than plain asking, so that a plan can be approved.
fn floor(dir: &Path) -> u8 {
    let set = std::fs::read_to_string(dir.join("mode.set")).or_else(|_| super::started_in(dir)).unwrap_or_default();
    asking(set.trim()).unwrap_or(2).min(2)
}

/// Whether a yes by this option of a change of mode goes on asking as much: the mode it leads to is told by the
/// option's id or by the call's input, and where both name one, both must. (An id such as "allow" names none.)
fn keeps_asking(option: &str, input: &Value, floor: u8) -> bool {
    let told = ["mode", "modeId", "mode_id"].iter().find_map(|k| input[*k].as_str())
        .map(|m| asking(m).filter(|_| !m.is_empty()));
    let by_option = asking(option).filter(|_| !option.is_empty());
    match (by_option, told) {
        (_, Some(None)) | (None, None) => false,
        (a, b) => a.into_iter().chain(b.flatten()).all(|r| r >= floor),
    }
}

/// A permission as a question. The command and paths come from the request itself, not its title. A
/// yes is offered only where all it would allow is shown.
fn request(n: u64, r: &Value, tools: &HashMap<String, Value>, dir: &Path) -> Request {
    let call = &r["params"]["toolCall"];
    let mut whole = call["toolCallId"].as_str().and_then(|id| tools.get(id)).cloned().unwrap_or_else(|| json!({}));
    merge(&mut whole, call);
    // agy spells the command CommandLine. A conflicting pair cannot be approved.
    if whole["kind"] == "execute" && let Some(args) = whole.get_mut("rawInput").and_then(Value::as_object_mut)
        && !args.contains_key("command") && let Some(line) = args.remove("CommandLine")
    {
        args.insert("command".into(), line);
    }
    let input = &whole["rawInput"];
    let title = &super::one_line(whole["title"].as_str().unwrap_or("this"));
    let kind = whole["kind"].as_str().unwrap_or("");
    let has_input = input.as_object().is_some_and(|o| !o.is_empty());
    // a command, and nothing said to it: anything more (words typed into it, say) is no plain "run X"
    let command = input["command"].as_str().filter(|c| kind == "execute" && !c.is_empty()
        && input.as_object().is_some_and(|o| o.keys().all(|k| RUNS.contains(&k.as_str()))));
    let mut what = if has_input {
        // a value's further lines set in, but a command that is drawn as one is left as it is
        let said: serde_json::Map<String, Value> = input.as_object().into_iter().flatten().map(|(k, v)| {
            let value = v.as_str().filter(|_| !(command.is_some() && k == "command"))
                .map_or_else(|| v.clone(), |v| json!(super::set_in(v)));
            (super::one_line(k), value)
        }).collect();
        crate::headless::tool(if kind == "execute" { "bash" } else { title }, &Value::Object(said))
    } else {
        title.to_string()
    };
    // nor is anything else said as one, whatever its title is
    if command.is_none() && what.starts_with("Ran ") {
        what = format!("{}: {what}", super::one_line(if kind.is_empty() { "other" } else { kind }));
    }
    let unknown = matches!(kind, "" | "other");
    if unknown {
        what = format!("Allow {title}?\nmallee doesn't know what kind of call this is.");
        for (k, v) in input.as_object().into_iter().flatten() {
            what += &format!("\n{}: {}", super::one_line(k), super::set_in(&v.as_str().map_or_else(|| v.to_string(), String::from)));
        }
    }
    // A literal backslash must not spell the escape for a different target.
    let target = |path: &str| super::one_line(&path.replace('\\', "\\\\"));
    let (mut paths, mut unshown) = (false, false);
    for place in whole["locations"].as_array().into_iter().flatten() {
        if let Some(path) = place["path"].as_str().filter(|p| !p.is_empty()) {
            paths = true;
            what += &format!("\npath: {}", target(path));
        } else {
            unshown = true;
        }
    }
    // A bar keeps even the last empty line and separates the margin from the file's spaces.
    let block = |text: &str| format!("\n  │{}", crate::asks::visible(text).replace('\n', "\n  │"));
    let mut diffs = false;
    for c in whole["content"].as_array().into_iter().flatten() {
        match (c["type"].as_str(), c["content"]["text"].as_str()) {
            (Some("diff"), _) => {
                diffs = true;
                let text = |k: &str| block(c[k].as_str().unwrap_or(""));
                what += &format!("\npath: {}\nold:{}\nnew:{}", target(c["path"].as_str().unwrap_or("")), text("oldText"), text("newText"));
            }
            (Some("content"), Some(text)) => what += &format!("\nThe agent adds:{}", block(text)),
            _ => unshown = true,
        }
    }
    // The scope of a lasting grant may be in the very last words of its name.
    let choices = r["params"]["options"].as_array().is_some_and(|all| all.len() <= MAX_OPTIONS
        && all.iter().all(|o| o["name"].as_str().is_some_and(|s| !s.is_empty() && s.chars().count() <= MAX_NAME)));
    let shown = match kind {
        "execute" => input["command"].as_str().is_some_and(|s| !s.trim().is_empty()) && input.get("CommandLine").is_none(),
        "read" | "search" | "delete" => has_input || paths,
        // a change is seen in its diff, or in an input that says more than where
        "edit" => diffs || input.as_object().is_some_and(|o| o.keys().any(|k| !matches!(k.as_str(), "path" | "file_path" | "filePath" | "filepath"))),
        "move" | "think" | "fetch" | "switch_mode" => has_input || diffs,
        // of no known kind: only its input, all of it, says what a yes would allow
        "" | "other" => has_input,
        // of a kind the protocol doesn't have, nobody knows
        _ => false,
    } && choices && !unshown && what.chars().count() <= SHOWN;
    let mut opts = options(r);
    // such a one is never allowed for good
    if unknown { opts.retain(|o| o.2 != "allow_always"); }
    // a change of mode: never for good, and once only to one that asks no less than the person set
    let mut looser = false;
    if kind == "switch_mode" {
        let had = opts.iter().any(|o| o.2.starts_with("allow"));
        opts.retain(|o| o.2.starts_with("reject") || o.2 == "allow_once" && keeps_asking(&o.1, input, floor(dir)));
        looser = had && !opts.iter().any(|o| o.2.starts_with("allow"));
    }
    let mut rest = None;
    if looser && shown {
        what += "\nWhat it would change to asks you less than the mode you set, or mallee can't place it, so it can only be refused.";
    }
    if !shown {
        opts.retain(|o| o.2.starts_with("reject"));
        if what.chars().count() > SHOWN { rest = Some(what.clone()); }
        what = what.chars().take(SHOWN).collect();
        what += "\nNot all of it is shown here, so it can only be refused.";
    }
    let at = |k: &str| opts.iter().position(|o| o.2 == k);
    // where the command names its own folder, the text says it with the rest of its input
    let its = input["cwd"].as_str().or_else(|| input["workdir"].as_str()).filter(|c| kind == "execute" && !c.is_empty());
    Request {
        id: n.to_string(),
        folder_said: its.is_some() && rest.is_none(),
        whole: rest,
        once: at("allow_once"),
        deny: at("reject_once").or_else(|| at("reject_always")),
        always: at("allow_always"),
        grants: opts.iter().enumerate().filter_map(|(i, o)| o.2.starts_with("allow").then_some(i)).collect(),
        asks: Asks { text: if unknown { what } else { format!("Allow it? {what}") }, options: opts.into_iter().map(|o| o.0).collect(), numbered: true, ..Default::default() },
        permission: true,
        custom: false,
        // its own input's, never the title: a title says what a call does
        command: command.map(crate::asks::visible),
        // the session's folder, or the one the command itself names; ACP's request has no reason
        folder: its.map(str::to_owned)
            .or_else(|| std::fs::read_to_string(dir.join("cwd")).ok()).map(|f| super::one_line(&f)),
        reason: None,
        call: r["params"]["toolCall"]["toolCallId"].as_str().map(|id| clean(id, usize::MAX)),
        plan: kind == "switch_mode",
    }
}

fn keep(dir: &Path, file: &str, value: &str) -> Result<(), String> {
    std::fs::write(dir.join(file), value).map_err(|e| e.to_string())
}

fn kept(dir: &Path, file: &str) -> Value {
    std::fs::read(dir.join(file)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

fn session_id(dir: &Path) -> Result<String, String> {
    std::fs::read_to_string(dir.join("session")).map_err(|_| "it has no session".into())
}

fn err_tail(dir: &Path) -> String {
    let text = std::fs::read_to_string(dir.join("err.log")).unwrap_or_default();
    clean(text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("it ended"), 300)
}

/// Sends a request, under the lock already held; its id.
fn ask(dir: &Path, f: &mut std::fs::File, method: &str, params: Value) -> Result<u64, String> {
    let (lines, _) = read(&dir.join("in.jsonl"), 0);
    let id = lines.iter().filter(|l| l["method"].is_string()).filter_map(|l| l["id"].as_u64()).max().map_or(0, |i| i + 1);
    write(f, &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
    Ok(id)
}

/// A request and its answer, waited for.
fn call(dir: &Path, method: &str, params: Value) -> Result<Value, String> {
    let id = ask(dir, &mut lock(dir)?, method, params)?;
    let (began, mut from, mut looked) = (Instant::now(), 0, Instant::now());
    loop {
        let (lines, at) = read(&dir.join("out.jsonl"), from);
        from = at;
        if let Some(a) = lines.into_iter().find(|l| l["method"].is_null() && l["id"].as_u64() == Some(id)) {
            return match a.get("error") {
                Some(e) if e["code"] == -32000 => Err("it is not signed in: open it in its own terminal and sign in".into()),
                Some(e) => Err(format!("{method}: {}", clean(e["message"].as_str().unwrap_or("refused"), 500))),
                None => Ok(a["result"].clone()),
            };
        }
        if began.elapsed() > Duration::from_secs(60) {
            return Err(format!("no answer to {method} in a minute"));
        }
        // it may have died: looked for twice a second
        if looked.elapsed() > Duration::from_millis(500) {
            looked = Instant::now();
            if !alive(dir) { return Err(format!("it ended: {}", err_tail(dir))); }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The agent's line: no flag that allows anything unless the person's mode is that.
fn argv(s: &Start) -> Result<Vec<String>, String> {
    let words = |w: &[&str]| w.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    Ok(match s.agent.as_str() {
        "grok" => {
            let mut a = vec!["grok".to_string()];
            if !s.mode.is_empty() {
                a.extend(crate::agents::mode_flags("grok", &s.mode)?);
            }
            a.push("agent".into());
            a.push("--no-leader".into());
            if !s.model.is_empty() && s.model != "default" { a.extend(["-m".into(), s.model.clone()]); }
            if !s.effort.is_empty() { a.extend(["--reasoning-effort".into(), s.effort.clone()]); }
            a.push("stdio".into());
            a
        }
        "opencode" => words(&["opencode", "acp"]),
        "agy" => words(&["agy", "acp"]),
        other => return Err(format!("{other} does not speak this protocol")),
    })
}

/// The session's choices: its config options, else its modes.
fn settings_of(v: &Value) -> Vec<Setting> {
    let text = |v: &Value| clean(v.as_str().unwrap_or(""), 500);
    let mut out: Vec<Setting> = v["configOptions"].as_array().into_iter().flatten().filter_map(|o| {
        let id = o["id"].as_str()?.to_string();
        // options may come in groups
        let flat = o["options"].as_array()?.iter().flat_map(|c| match c["options"].as_array() {
            Some(group) => group.clone(),
            None => vec![c.clone()],
        });
        let choices: Vec<Choice> = flat.filter_map(|c| Some(Choice { value: c["value"].as_str()?.to_string(), name: text(&c["name"]), about: text(&c["description"]) })).collect();
        let kind = match o["category"].as_str() {
            Some("model") => Kind::Model,
            Some("thought_level") => Kind::Effort,
            Some("mode") => Kind::Mode,
            _ => Kind::Other,
        };
        Some(Setting { id, kind, name: text(&o["name"]), current: text(&o["currentValue"]), choices })
    }).collect();
    if !out.iter().any(|s| s.kind == Kind::Mode)
        && let Some(modes) = v["modes"]["availableModes"].as_array()
    {
        let choices = modes.iter().filter_map(|m| Some(Choice { value: m["id"].as_str()?.to_string(), name: text(&m["name"]), about: text(&m["description"]) })).collect();
        out.push(Setting { id: MODES.into(), kind: Kind::Mode, name: "Mode".into(), current: text(&v["modes"]["currentModeId"]), choices });
    }
    out
}

/// The setting that is the older `modes`, changed by its own call.
const MODES: &str = "session/set_mode";

/// Split a policy-approved model into the settings sent at startup and on a live switch.
pub fn model_and_effort<'a>(agent: &str, mut model: &'a str, mut effort: &'a str) -> [(Kind, &'a str); 2] {
    // Agy combines these for the CLI and policy, but ACP sets thought_level separately.
    if agent == "agy" && let Some((base, level)) = crate::agents::split_agy_effort(model) {
        model = base;
        if effort.is_empty() { effort = level; }
    }
    [(Kind::Model, model), (Kind::Effort, effort)]
}

/// What is asked for at the start and is not on the command line: chosen in the session, or refused.
fn choose(dir: &Path, wire: &Acp, kind: Kind, value: &str) -> Result<(), String> {
    let all = wire.settings(dir);
    let found = all.iter().filter(|s| s.kind == kind).find_map(|s| {
        // Only the mode id can hold a launch to its permission policy.
        s.choices.iter().find(|c| c.value == value || (kind != Kind::Mode && c.name.eq_ignore_ascii_case(value)))
            .map(|c| (s.id.clone(), c.value.clone()))
    });
    match found {
        Some((id, value)) => set_raw(dir, &id, &value),
        None => Err(format!("it offers no {} \"{value}\"", match kind { Kind::Model => "model", Kind::Effort => "effort", _ => "mode" })),
    }
}

fn set_raw(dir: &Path, setting: &str, value: &str) -> Result<(), String> {
    let session = session_id(dir)?;
    if setting == MODES {
        return call(dir, MODES, json!({"sessionId": session, "modeId": value})).map(drop);
    }
    let reply = call(dir, "session/set_config_option", json!({"sessionId": session, "configId": setting, "value": value}))?;
    if let Some(now) = reply["configOptions"].as_array().into_iter().flatten()
        .find(|c| c["id"] == setting).and_then(|c| c["currentValue"].as_str())
        && now != value
    {
        return Err(format!("{setting} is still {} after requesting {value}", clean(now, 100)));
    }
    Ok(())
}

/// `experimental.tool.auto` was added in opencode 2.4.4; older versions silently ignore it.
fn opencode_policy_supported(version: &str) -> bool {
    let core = version.trim().trim_start_matches('v').split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.');
    let (Some(maj), Some(min), Some(pat)) = (
        parts.next().and_then(|p| p.parse::<u64>().ok()),
        parts.next().and_then(|p| p.parse::<u64>().ok()),
        parts.next().and_then(|p| p.parse::<u64>().ok()),
    ) else {
        return false;
    };
    (maj, min, pat) >= (2, 4, 4)
}

/// Child environment for `hold`. For opencode in `ask` or `plan`, merges any existing
/// `OPENCODE_CONFIG_CONTENT` (from `Start.env`, or else the process environment so existing deny
/// rules are preserved) and appends `experimental.tool.auto` denies for `shell:*` and `edit:*`
/// for this process only.
fn env_for(s: &Start) -> Result<Vec<(String, String)>, String> {
    let inherited = std::env::var("OPENCODE_CONFIG_CONTENT").ok();
    env_for_with(s, inherited.as_deref())
}

fn env_for_with(s: &Start, inherited: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let mut env = s.env.clone();
    if s.agent != "opencode" || !matches!(s.mode.as_str(), "ask" | "plan") {
        return Ok(env);
    }
    const KEY: &str = "OPENCODE_CONFIG_CONTENT";
    let mut from_start: Option<String> = None;
    env.retain(|(k, v)| {
        if k == KEY {
            from_start = Some(v.clone());
            false
        } else {
            true
        }
    });
    let existing = match from_start.as_deref() {
        Some(v) => Some(v),
        None => inherited,
    };
    let mut config = match existing.map(str::trim).filter(|v| !v.is_empty()) {
        None => serde_json::Map::new(),
        Some(raw) => crate::commands::parse_jsonc(raw, &s.env)
            .and_then(|v| v.as_object().cloned())
            .ok_or_else(|| "opencode config OPENCODE_CONFIG_CONTENT could not be verified".to_string())?,
    };
    let policies = config.entry("policies").or_insert_with(|| json!([]));
    let list = policies.as_array_mut().ok_or_else(|| "opencode config OPENCODE_CONFIG_CONTENT policies must be an array".to_string())?;
    for what in ["shell:*", "edit:*"] {
        list.push(json!({"action": "experimental.tool.auto", "resource": what, "effect": "deny"}));
    }
    env.push((KEY.into(), Value::Object(config).to_string()));
    Ok(env)
}

fn begin(acp: &Acp, s: &Start) -> Result<(), String> {
    let dir = &s.dir;
    let hello = call(dir, "initialize", json!({
        "protocolVersion": 1,
        "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
        "clientInfo": {"name": "mallee", "title": "mallee", "version": env!("CARGO_PKG_VERSION")},
    }))?;
    if hello["protocolVersion"] != 1 {
        return Err("it speaks a version of the protocol this mallee doesn't".into());
    }
    if s.agent == "opencode" && matches!(s.mode.as_str(), "ask" | "plan") {
        let ver = hello["agentInfo"]["version"].as_str().unwrap_or("");
        if !opencode_policy_supported(ver) {
            return Err(format!(
                "opencode {} is too old to hold {} over its protocol (needs 2.4.4 or newer)",
                if ver.is_empty() { "unknown" } else { ver },
                s.mode
            ));
        }
    }
    keep(dir, "hello", &hello.to_string())?;
    let caps = &hello["agentCapabilities"];
    let cwd = std::path::absolute(&s.cwd).map_err(|e| e.to_string())?;
    let mut params = json!({"cwd": cwd, "mcpServers": []});
    if s.agent == "grok" && !s.rules.is_empty() {
        params["_meta"] = json!({"rules": s.rules});
    }
    let offers = |what: &str| caps["sessionCapabilities"].get(what).is_some_and(|v| !v.is_null());
    let (session, result) = match &s.resume {
        None => {
            let r = call(dir, "session/new", params)?;
            (r["sessionId"].as_str().ok_or("it began no session")?.to_string(), r)
        }
        Some(id) => {
            params["sessionId"] = json!(id);
            let method = if s.fork {
                if !offers("fork") { return Err("it can't fork a session".into()); }
                "session/fork"
            } else if offers("resume") {
                "session/resume"
            } else if caps["loadSession"] == true {
                "session/load"
            } else {
                return Err("it can't take a session up again".into());
            };
            let r = call(dir, method, params)?;
            // what load replayed is not this process's
            if method == "session/load" {
                let len = std::fs::metadata(dir.join("out.jsonl")).map_or(0, |m| m.len());
                keep(dir, "skip", &len.to_string())?;
            }
            (r["sessionId"].as_str().unwrap_or(id).to_string(), r)
        }
    };
    keep(dir, "session", &session)?;
    keep(dir, "session.json", &result.to_string())?;
    hold_to(acp, s)?;
    keep(dir, "agent", &s.agent)?;
    keep(dir, "cwd", &cwd.to_string_lossy())?;
    keep(dir, "mode", &s.mode)?;
    keep(dir, "mode.id", &seen(dir).mode_now(dir))?;
    // grok takes these on its line
    if s.agent != "grok" {
        for (kind, value) in model_and_effort(&s.agent, &s.model, &s.effort) {
            if !value.is_empty() { choose(dir, acp, kind, value)?; }
        }
    }
    if !s.task.is_empty() {
        // no other way to give them: at the top of the first task
        let task = if s.agent != "grok" && !s.rules.is_empty() { format!("{}\n{}", s.rules, s.task) } else { s.task.clone() };
        acp.tell(dir, &task, &s.images).map_err(Untold::why)?;
    }
    Ok(())
}

/// Holds the session to the mode asked for, or refuses: never looser than said. Nothing shows that
/// a flag on its line holds over the protocol (and opencode's and agy's `acp` take none), so it is
/// what the session says of itself that counts.
fn hold_to(acp: &Acp, s: &Start) -> Result<(), String> {
    let no = || format!("{} can't be held to {} over its protocol yet: start it in its own terminal", s.agent, s.mode);
    match s.mode.as_str() {
        "" => Ok(()),
        "plan" => choose(&s.dir, acp, Kind::Mode, "plan").map_err(|_| no()),
        // Grok's default Agent mode can write without asking. agy calls its review mode default.
        "ask" if matches!(s.agent.as_str(), "grok" | "agy") => {
            let want = if s.agent == "agy" { "default" } else { "ask" };
            if seen(&s.dir).mode_now(&s.dir) == want { return Ok(()); }
            choose(&s.dir, acp, Kind::Mode, want).map_err(|_| no())?;
            if seen(&s.dir).mode_now(&s.dir) == want { Ok(()) } else { Err(no()) }
        }
        // opencode's ask is held by OPENCODE_CONFIG_CONTENT (experimental.tool.auto denies shell and
        // edit; version >= 2.4.4 and config check ran before starting)
        "ask" if s.agent == "opencode" => Ok(()),
        // looser than the default, and grok's line has it
        "auto" if s.agent == "grok" => Ok(()),
        _ => Err(no()),
    }
}

pub(super) fn can_switch(dir: &Path, value: &str) -> bool {
    !matches!(value.to_ascii_lowercase().as_str(), "plan" | "ask")
        || !std::fs::read_to_string(dir.join("agent")).is_ok_and(|a| a.trim() == "opencode")
        || super::started_in(dir).is_ok_and(|m| matches!(m.trim(), "ask" | "plan"))
}

impl Seen {
    fn settings(self, dir: &Path) -> Vec<Setting> {
        let mut now = kept(dir, "session.json");
        if let Some(config) = self.config { now["configOptions"] = config; }
        let mut settings = settings_of(&now);
        if let Some(mode) = self.mode && let Some(s) = settings.iter_mut().find(|s| s.kind == Kind::Mode) {
            s.current = clean(&mode, 500);
        }
        settings
    }

    /// The id of the mode the session says it is in, "" where it says none.
    fn mode_now(self, dir: &Path) -> String {
        if let Some(mode) = self.mode { return mode; }
        self.settings(dir).into_iter().find(|s| s.kind == Kind::Mode).map(|s| s.current).unwrap_or_default()
    }
}

impl Wire for Acp {
    fn name(&self) -> &'static str {
        "acp"
    }

    fn can(&self, dir: &Path) -> Can {
        let caps = &kept(dir, "hello")["agentCapabilities"];
        let offers = |what: &str| caps["sessionCapabilities"].get(what).is_some_and(|v| !v.is_null());
        Can {
            resume: caps["loadSession"] == true || offers("resume"),
            fork: offers("fork"),
            images: caps["promptCapabilities"]["image"] == true,
            settings: !self.settings(dir).is_empty(),
            both: false,
        }
    }

    fn start(&self, s: &Start) -> Result<u32, String> {
        super::check_mode(s)?;
        if s.agent == "opencode" && matches!(s.mode.as_str(), "ask" | "plan") {
            crate::commands::opencode_ask_allowed(&s.cwd, &s.env)?;
        }
        std::fs::create_dir_all(&s.dir).map_err(|e| format!("{}: {e}", s.dir.display()))?;
        if s.dir.join("in.jsonl").exists() {
            return Err("this stream folder has had its process".into());
        }
        keep(&s.dir, "wire", "acp")?;
        let env = env_for(s)?;
        let pid = hold(&s.dir, &argv(s)?, &s.cwd, &env)?;
        begin(self, s).inspect_err(|_| {
            let _ = crate::headless::stop(&s.dir);
        })?;
        Ok(pid)
    }

    fn tell(&self, dir: &Path, words: &str, images: &[Image]) -> Result<(), Untold> {
        let session = session_id(dir)?;
        if std::fs::read_to_string(dir.join("agent")).is_ok_and(|a| a.trim() == "opencode")
            && matches!(super::started_in(dir).as_deref(), Ok("ask" | "plan"))
        {
            let cwd = std::fs::read_to_string(dir.join("cwd")).map_err(|_| "opencode working folder could not be checked".to_string())?;
            crate::commands::opencode_ask_allowed(Path::new(cwd.trim()), &[])?;
        }
        if !images.is_empty() && !self.can(dir).images {
            return Err("it takes no pictures".into());
        }
        let mut prompt: Vec<Value> = images.iter().map(|i| json!({"type": "image", "mimeType": i.mime, "data": i.data})).collect();
        prompt.push(json!({"type": "text", "text": words}));
        if !alive(dir) {
            return Err(format!("it ended: {}", err_tail(dir)).into());
        }
        let mut f = lock(dir)?;
        if busy(&seen(dir)) {
            return Err("it is at work: stop its turn, or wait for it to end".into());
        }
        ask(dir, &mut f, "session/prompt", json!({"sessionId": session, "prompt": prompt}))?;
        Ok(())
    }

    fn stop_turn(&self, dir: &Path) -> Result<(), String> {
        let session = session_id(dir)?;
        let mut f = lock(dir)?;
        if !busy(&seen(dir)) {
            return Err("The turn has ended".into());
        }
        write(&mut f, &json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}}))?;
        // every open permission is now cancelled
        open_requests(dir, &mut f);
        Ok(())
    }

    fn pending(&self, dir: &Path) -> Option<Request> {
        if seen(dir).asked.is_empty() { return None; }
        let mut f = lock(dir).ok()?;
        let open = open_requests(dir, &mut f);
        // nothing is asked by one that has ended
        open.first().filter(|_| alive(dir)).map(|(n, r)| request(*n, r, &seen(dir).tools, dir))
    }

    fn answer(&self, dir: &Path, id: &str, expected: &Asks, said: &str) -> Result<String, super::Unanswered> {
        let mut f = lock(dir)?;
        let open = open_requests(dir, &mut f);
        let at = open.iter().position(|(n, _)| n.to_string() == id).filter(|_| alive(dir)).ok_or(super::Unanswered::Gone)?;
        let (n, r) = &open[at];
        let now = request(*n, r, &seen(dir).tools, dir);
        if at != 0 || now.asks != *expected {
            return Err(super::Unanswered::Changed);
        }
        if !now.asks.options.iter().any(|o| o == said) { return Err("This takes one of its choices".into()); }
        let (label, option, _) = options(r).into_iter().find(|o| o.0 == said).ok_or("This takes one of its choices")?;
        write(&mut f, &outcome(*n, r, json!({"outcome": "selected", "optionId": option})))?;
        Ok(label)
    }

    fn state(&self, dir: &Path) -> Option<State> {
        if self.pending(dir).is_some() { return Some(State::Waiting); }
        let s = seen(dir);
        Some(if busy(&s) {
            // only now is a look at the process worth one
            if alive(dir) { State::Working } else { State::Failed(err_tail(dir)) }
        } else {
            s.failed.map_or(State::Resting, State::Failed)
        })
    }

    fn session(&self, dir: &Path) -> Option<String> {
        session_id(dir).ok()
    }

    fn settings(&self, dir: &Path) -> Vec<Setting> {
        seen(dir).settings(dir)
    }

    fn screen(&self, dir: &Path) -> (Vec<Setting>, Option<String>) {
        let seen = seen(dir);
        let latest = seen.mode.as_deref().map(|id| clean(id, 500));
        let settings = seen.settings(dir);
        // Use the session's own id, not the more restrictive mode used to open another session.
        let mut modes = settings.iter().filter(|s| s.kind == Kind::Mode);
        let mode = match (modes.next(), modes.next()) {
            (Some(s), None) => s.current.clone(),
            (None, _) => latest.unwrap_or_default(),
            _ => String::new(),
        };
        (settings, Some(mode))
    }

    fn set(&self, dir: &Path, setting: &str, value: &str) -> Result<(), String> {
        let all = self.settings(dir);
        let s = all.iter().find(|s| s.id == setting).ok_or("it has no such setting")?;
        if !s.choices.iter().any(|c| c.value == value) {
            return Err(format!("{} has no such choice", s.name));
        }
        if s.kind == Kind::Mode && !can_switch(dir, value) {
            return Err(format!("opencode was started without asking policies and cannot be switched to {value}; start it in {value} mode"));
        }
        set_raw(dir, setting, value)?;
        if s.kind == Kind::Mode { keep(dir, "mode.set", value)?; }
        Ok(())
    }

    fn events(&self, dir: &Path, from: u64) -> (Vec<Event>, u64) {
        let skip = std::fs::read_to_string(dir.join("skip")).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
        let (lines, at) = read(&dir.join("out.jsonl"), from.max(skip));
        let s = seen(dir);
        // an update that says no status leaves a step as it was: as told earlier in this look, else as last heard
        let mut told = HashMap::new();
        let events = lines.iter().filter(|l| s.for_this_session(l)).filter_map(|l| {
            let update = &l["params"]["update"];
            let mut event = event(l, &s.prompts)?;
            if let Event::Step { id, status, .. } = &mut event {
                if update["status"].is_string() {
                    told.insert(id.clone(), *status);
                } else if update["sessionUpdate"] == "tool_call_update" {
                    let heard = || s.tools.get(id.as_str()).and_then(|t| step_status(&t["status"]));
                    *status = told.get(id).copied().or_else(heard).unwrap_or(*status);
                }
            }
            Some(event)
        }).collect();
        (events, at)
    }

    fn last_said(&self, dir: &Path) -> String {
        let s = seen(dir);
        clean(if s.saying.is_empty() && !busy(&s) { &s.said } else { &s.saying }, WORDS)
    }

    fn terminal(&self, dir: &Path, agent: &str, id: &str) -> Result<Vec<String>, String> {
        let flag = match agent {
            "grok" => "--resume",
            "opencode" => "--session",
            "agy" => "--conversation",
            other => return Err(format!("{other} has no session to open")),
        };
        let mode = self.mode(dir)?;
        let base = vec![agent.into(), flag.into(), id.into()];
        if agent == "opencode" && mode == "plan" {
            return Ok(crate::commands::in_shown_mode("opencode", "plan", "ask", "", base));
        }
        super::mode_argv(agent, &mode, base)
    }

    fn mode(&self, dir: &Path) -> Result<String, String> {
        let started = super::started_in(dir)?;
        let s = seen(dir);
        let reported = s.mode.is_some();
        let now = s.mode_now(dir);
        // A peer update can return to the opening id without restoring the launch flags.
        let opening = std::fs::read_to_string(dir.join("mode.id")).is_ok_and(|then| then == now);
        if opening && (!reported && !dir.join("mode.set").try_exists().map_err(|e| e.to_string())? || now == "build" && started == "ask") {
            return Ok(started);
        }
        match now.as_str() {
            "plan" | "ask" | "default" => {
                let agent = std::fs::read_to_string(dir.join("agent")).map_err(|e| e.to_string())?;
                Ok(crate::commands::may(&agent, &now, &started).into())
            }
            _ => Err("Its mode has changed to one mallee can't start it in, so it isn't opened elsewhere".into()),
        }
    }
}

fn step_status(s: &Value) -> Option<Status> {
    match s.as_str()? {
        "in_progress" => Some(Status::Running),
        "completed" => Some(Status::Done),
        "failed" => Some(Status::Failed),
        _ => Some(Status::Pending),
    }
}

fn event(l: &Value, prompts: &[u64]) -> Option<Event> {
    let text = |v: &Value| clean(v.as_str().unwrap_or(""), WORDS);
    // of the answers to us, a prompt's ends a turn
    if l["method"].is_null() {
        return l["id"].as_u64().filter(|id| prompts.contains(id)).map(|_| Event::Ended { failed: ended(l) });
    }
    if l["method"] != "session/update" { return None; }
    let u = &l["params"]["update"];
    let status = |s: &Value| step_status(s).unwrap_or(Status::Pending);
    Some(match u["sessionUpdate"].as_str()? {
        "user_message_chunk" => Event::You(text(&u["content"]["text"])),
        "agent_message_chunk" => Event::Words(text(&u["content"]["text"])),
        "agent_thought_chunk" => Event::Thought(text(&u["content"]["text"])),
        "tool_call" | "tool_call_update" => Event::Step {
            id: text(&u["toolCallId"]),
            title: clean(u["title"].as_str().unwrap_or(""), 500),
            detail: u.get("rawInput").filter(|v| !v.is_null()).map_or_else(String::new, |v| clean(&v.to_string(), 4000)),
            files: None,
            status: status(&u["status"]),
        },
        "plan" => Event::Plan(u["entries"].as_array()?.iter().take(100).map(|e| (clean(e["content"].as_str().unwrap_or(""), 500), status(&e["status"]))).collect()),
        "usage_update" => Event::Usage { used: u["used"].as_u64()?, size: u["size"].as_u64()?, cost_usd: u["cost"]["amount"].as_f64().filter(|_| u["cost"]["currency"] == "USD") },
        "config_option_update" => Event::Settings(settings_of(u)),
        "notice" => Event::Notice(clean(&format!("{}{}{}", u["title"].as_str().unwrap_or(""), if u["description"].is_string() { ": " } else { "" }, u["description"].as_str().unwrap_or("")), 500)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[test]
fn the_folder_is_said_by_the_text_only_where_the_input_names_it() {
    let asked = |input: Value| {
        let r = json!({"params": {"toolCall": {"toolCallId": "t", "kind": "execute", "title": "run", "rawInput": input}, "options": []}});
        let r = request(1, &r, &HashMap::new(), Path::new("/nowhere"));
        (r.folder_said, r.asks.text)
    };
    for key in ["cwd", "workdir"] {
        let (said, text) = asked(json!({"command": "ls", key: "/shop"}));
        assert!(said && text.contains("/shop"), "{text}");
    }
    assert!(!asked(json!({"command": "ls"})).0);
    assert!(!asked(json!({"command": "ls ".repeat(SHOWN), "cwd": "/shop"})).0, "cut short");
}
