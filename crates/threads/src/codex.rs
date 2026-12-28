//! codex: <$CODEX_HOME, ~/.codex>/sessions/<y>/<m>/<d>/rollout-<time>-<id>.jsonl,
//! every folder's together: the folder is in the session_meta line each file
//! starts with. A response_item line is a message, a reasoning, a tool call or
//! what a tool gave back; an event_msg mostly says again what an item did,
//! but for token_count, what a reply took.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

use super::{Conversation, Ctx, Turn, Usage, jsonl, mtime, tool_turn};

/// The folder a Codex rollout is imported to, by its original session ID and date, and its text for `to`. Keep message
/// bodies and historical tool output verbatim, even when they mention the old path.
fn imported(home: &Path, file: &str, from: &str, to: &str, text: &str) -> Result<(PathBuf, String), String> {
    let bad = "Expected a Codex rollout with matching session metadata";
    let name = file.strip_prefix("rollout-").and_then(|s| s.strip_suffix(".jsonl")).ok_or(bad)?;
    let stamp = name.get(..19).ok_or(bad)?;
    if !stamp.bytes().zip(b"0000-00-00T00-00-00").all(|(b, &pattern)| {
        if pattern == b'0' { b.is_ascii_digit() } else { b == pattern }
    }) { return Err(bad.into()); }
    let id = name[19..].strip_prefix('-').ok_or(bad)?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') { return Err(bad.into()); }
    let mut body = String::with_capacity(text.len());
    if text.is_empty() { return Err(bad.into()); }
    for (i, line) in text.lines().enumerate() {
        let mut row: Value = serde_json::from_str(line).map_err(|_| "Incomplete Codex rollout")?;
        if i == 0 && (row["type"] != "session_meta" || row["payload"]["id"] != id || row["payload"]["cwd"] != from) {
            return Err(bad.into());
        }
        if matches!(row["type"].as_str(), Some("session_meta" | "turn_context")) && row["payload"]["cwd"] == from {
            row["payload"]["cwd"] = Value::String(to.into());
            body.push_str(&row.to_string());
        } else {
            body.push_str(line);
        }
        body.push('\n');
    }
    Ok((home.join("sessions").join(&stamp[..4]).join(&stamp[5..7]).join(&stamp[8..10]), body))
}

/// Whether `place` would take it, asked before anything else of the thread is moved.
pub(super) fn placeable(home: &Path, file: &str, from: &str, to: Option<&str>, text: &str) -> Result<(), String> {
    let (dir, body) = imported(home, file, from, to.unwrap_or(from), text)?;
    let path = dir.join(file);
    if !path.exists() || to.is_some() && std::fs::read_to_string(&path).is_ok_and(|existing| existing == body) { return Ok(()); }
    super::lacks_nothing(&path, text)?;
    Err("This codex thread is there already, and codex's sessions are never replaced: go on with it there".into())
}

pub(super) fn place(home: &Path, file: &str, from: &str, to: &str, text: &str) -> Result<PathBuf, String> {
    let (dir, body) = imported(home, file, from, to, text)?;
    let path = dir.join(file);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Never replace an existing or still-active session on the receiving machine.
    if std::fs::read_to_string(&path).is_ok_and(|existing| existing == body) { return Ok(path); }
    let tmp = dir.join(format!(".{file}.{}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.write(true).create_new(true).open(&tmp).map_err(|e| e.to_string())?;
    let result = std::io::Write::write_all(&mut f, body.as_bytes()).and_then(|_| std::fs::hard_link(&tmp, &path));
    let _ = std::fs::remove_file(&tmp);
    result.map_err(|e| format!("Cannot import Codex session {file}: {e}"))?;
    Ok(path)
}

#[test]
fn placed_rollout_keeps_history_and_never_overwrites_a_diverged_session() {
    let home = std::env::temp_dir().join(format!("codex-import-{}", std::process::id()));
    let name = "rollout-2026-11-12T09-08-07-abcd.jsonl";
    let text = "{\"type\":\"session_meta\",\"payload\":{\"id\":\"abcd\",\"cwd\":\"/a\"}}\n{\"type\":\"turn_context\",\"payload\":{\"cwd\":\"/a\"}}\n{\"type\":\"response_item\",\"payload\":{\"text\":\"/a\"}}\n";
    let path = place(&home, name, "/a", "/b", text).unwrap();
    assert_eq!(path, home.join("sessions/2026/11/12").join(name));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text.replace("\"cwd\":\"/a\"", "\"cwd\":\"/b\""));
    assert_eq!(path, place(&home, name, "/a", "/b", text).unwrap());
    assert!(place(&home, name, "/a", "/c", text).is_err());
    // asked first, it is the same answer
    assert!(placeable(&home, name, "/a", Some("/b"), text).is_ok() && placeable(&home, name, "/a", Some("/c"), text).is_err());
    assert!(place(&home, name, "/wrong", "/b", text).is_err());
    assert!(place(&home, &name.replace("abcd", "../outside"), "/a", "/b", text).is_err());
    std::fs::remove_dir_all(home).unwrap();
}

/// codex's sessions folders: its usual one's and each account's (crate::homes).
fn sessions() -> Vec<PathBuf> {
    crate::homes("codex").into_iter().map(|(_, h)| h.join("sessions")).collect()
}

/// Every rollout file, of every folder.
fn files() -> Vec<PathBuf> {
    let dirs = |p: &Path| -> Vec<PathBuf> { std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect() };
    let mut out = Vec::new();
    for y in sessions().iter().flat_map(|s| dirs(s)) {
        for m in dirs(&y) {
            for d in dirs(&m) {
                out.extend(dirs(&d).into_iter().filter(|f| {
                    let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    name.starts_with("rollout-") && name.ends_with(".jsonl")
                }));
            }
        }
    }
    out
}

/// The working folders codex has conversations of, each with when one was last written (ms).
pub fn folders() -> Vec<(String, u128)> {
    files().iter().map(|f| (meta_of(f).cwd, crate::mtime_ms(f))).filter(|(c, _)| !c.is_empty()).collect()
}

/// What follows rollout-<2026-01-02T03-04-05>- in the name.
fn id_of(path: &Path) -> String {
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    name.get(28..).map_or(name.clone(), String::from)
}

/// What a rollout's first line says of it: its folder, and for a subagent's, the session that
/// sent it, its path among the agents (/root/<task>) and its nickname.
#[derive(Clone, Default)]
struct Meta {
    cwd: String,
    parent: String,
    path: String,
    nickname: String,
    task_at: u64,
}

static METAS: Mutex<Option<HashMap<PathBuf, Meta>>> = Mutex::new(None);

/// The first line never changes: read once a file, so a list does not parse gigabytes of other folders'.
fn meta_of(path: &Path) -> Meta {
    let mut guard = METAS.lock().unwrap();
    let metas = guard.get_or_insert_with(HashMap::new);
    if let Some(m) = metas.get(path) {
        return m.clone();
    }
    let mut first = String::new();
    let Ok(f) = std::fs::File::open(path) else { return Meta::default() };
    if BufReader::new(f).read_line(&mut first).is_err() || !first.ends_with('\n') {
        return Meta::default(); // not yet whole: asked again
    }
    let e: Value = serde_json::from_str(&first).unwrap_or_default();
    let p = &e["payload"];
    let s = |k: &str| p[k].as_str().unwrap_or("").to_string();
    let meta = if e["type"] == "session_meta" { Meta { cwd: s("cwd"), parent: s("parent_thread_id"), path: s("agent_path"), nickname: s("agent_nickname"), task_at: 0 } } else { Meta::default() };
    metas.insert(path.to_path_buf(), meta.clone());
    meta
}

fn texts(v: &Value) -> Vec<&str> {
    v.as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect()
}

pub(crate) fn line(e: &Value, ctx: &mut Ctx) {
    let p = &e["payload"];
    let at = e["timestamp"].as_str().unwrap_or("").to_string();
    match e["type"].as_str() {
        Some("session_meta") => {
            if ctx.cwd.is_empty() {
                ctx.cwd = p["cwd"].as_str().unwrap_or("").to_string();
            }
        }
        Some("turn_context") => (ctx.model, ctx.model_at) = (p["model"].as_str().unwrap_or("").to_string(), crate::turn::seconds(&at).unwrap_or(0)),
        Some("event_msg") if p["type"] == "token_count" => usage(&p["info"], ctx),
        Some("event_msg") if p["type"] == "task_complete" => ctx.refused = crate::usage::codex_refused(e).then(|| crate::seconds(&at).unwrap_or(0)),
        Some("event_msg") if p["type"] == "task_started" => ctx.refused = None,
        Some("response_item") => item(p, at, ctx),
        _ => {}
    }
}

/// A reply with a plan for approval in it, as codex's Plan mode gives one (<proposed_plan> and
/// </proposed_plan>, each on a line of its own): the reply without the tags, and the plan.
fn proposed(said: String) -> (String, Option<Box<str>>) {
    let lines: Vec<&str> = said.lines().collect();
    let Some(end) = lines.iter().rposition(|l| l.trim_end() == "</proposed_plan>") else { return (said, None) };
    let Some(start) = lines[..end].iter().rposition(|l| l.trim_end() == "<proposed_plan>") else { return (said, None) };
    let plan = lines[start + 1..end].join("\n").trim().to_string();
    if plan.is_empty() { return (said, None); }
    let text = [&lines[..start], &lines[start + 1..end], &lines[end + 1..]].concat().join("\n").trim().to_string();
    (text, Some(plan.into()))
}

fn item(p: &Value, at: String, ctx: &mut Ctx) {
    match p["type"].as_str().unwrap_or("") {
        "message" => {
            let said = texts(&p["content"]).concat().trim().to_string();
            if said.is_empty() {
                return;
            }
            match p["role"].as_str() {
                Some("assistant") => {
                    let (text, plan) = proposed(said);
                    ctx.push(Turn { kind: "said".into(), at, text, plan, ..Default::default() });
                }
                Some("user") if !said.starts_with('<') && !said.starts_with("# AGENTS.md instructions") => {
                    ctx.push(Turn { kind: "asked".into(), at, text: said, ..Default::default() });
                }
                _ => {}
            }
        }
        "reasoning" => {
            // its summary, as codex shows it; else the reasoning, which some models write out
            let mut parts = texts(&p["summary"]);
            if parts.is_empty() {
                parts = texts(&p["content"]);
            }
            let thought = parts.join("\n\n").trim().to_string();
            if !thought.is_empty() {
                ctx.push(Turn { kind: "thought".into(), at, text: thought, ..Default::default() });
            }
        }
        // a subagent sent: its own turn, named by its task (what it is asked is kept encrypted)
        "function_call" if p["name"] == "spawn_agent" => {
            let args: Value = p["arguments"].as_str().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
            let task = args["task_name"].as_str().unwrap_or("").to_string();
            ctx.call(p["call_id"].as_str().unwrap_or(""), Turn { kind: "sub".into(), at, text: task.replace('_', " "), from: "agent".into(), to: task, ..Default::default() });
        }
        "function_call" | "local_shell_call" | "custom_tool_call" => {
            ctx.call(p["call_id"].as_str().unwrap_or(""), call(p, &at));
        }
        "function_call_output" | "custom_tool_call_output" => {
            let (output, exit) = output(&p["output"]);
            let id = p["call_id"].as_str().unwrap_or("");
            let body = output.strip_prefix("Script completed\nWall time ")
                .and_then(|s| s.split_once("\nOutput:\n")).map(|(_, body)| body);
            // exec can print multiple command results back to back, each with its own chunk metadata.
            let results = body.filter(|s| s.starts_with('{')).and_then(|s| {
                let mut text = String::new();
                for value in serde_json::Deserializer::from_str(s).into_iter::<Value>() {
                    let chunk = value.ok()?;
                    chunk["chunk_id"].as_str()?;
                    if !text.is_empty() && !text.ends_with('\n') { text.push('\n'); }
                    text.push_str(chunk["output"].as_str()?);
                }
                Some(text)
            });
            ctx.command_output(id, results.as_deref().or(body).unwrap_or(&output), &at);
            if output.starts_with("aborted by user") {
                ctx.outcome(id, "interrupted");
            } else if output.starts_with("Script failed\n") && output.ends_with("\nScript error:\npatch rejected by user")
                && ctx.calls.get(id).is_some_and(|&i| ctx.turns[i].name == "apply_patch")
            {
                ctx.outcome(id, "rejected");
            } else if let Some(failed) = status(&output, exit) {
                ctx.result(id, failed);
            } else if output.trim() == "Plan updated" && ctx.calls.get(id).is_some_and(|&i| ctx.turns[i].name == "update_plan") {
                ctx.result(id, false);
            } else if ctx.calls.get(id).is_some_and(|&i| ctx.turns[i].name == "request_user_input") {
                // answered: a question that has no end yet is one it still asks
                ctx.result(id, false);
            } else {
                ctx.returned(id);
            }
            for c in crate::commits(&output, &at) {
                ctx.push(c);
            }
        }
        _ => {}
    }
}

/// What a reply was given that didn't come from the cache: codex's input holds the cached (claude's doesn't), and what went into
/// the cache with it, unless its total says that this stands beside.
pub(crate) fn fresh(u: &Value) -> u64 {
    let n = |k: &str| u[k].as_u64().unwrap_or(0);
    let (input, wrote) = (n("input_tokens"), n("cache_write_input_tokens"));
    let beside = wrote > 0 && u["total_tokens"].as_u64() == Some(input + wrote + n("output_tokens"));
    input.saturating_sub(n("cached_input_tokens") + if beside { 0 } else { wrote })
}

/// What a reply took, on the last turn so far where that is one of its own.
fn usage(info: &Value, ctx: &mut Ctx) {
    let u = &info["last_token_usage"];
    let model = ctx.model.clone();
    let Some(last) = ctx.last_mut() else { return };
    if !u.is_object() || last.kind == "asked" {
        return;
    }
    let n = |k: &str| u[k].as_u64().unwrap_or(0);
    last.usage = Some(Box::new(Usage {
        input: fresh(u),
        out: n("output_tokens"),
        cache_read: n("cached_input_tokens"),
        cache_write: n("cache_write_input_tokens"),
        window: info["model_context_window"].as_u64().unwrap_or(0),
        // each reply's own model: a thread switched mid-way says which ran which
        model,
        ..Default::default()
    }));
}

/// A tool call in a line: a patch as the files it edits, a command as itself.
fn call(p: &Value, at: &str) -> Turn {
    let name = p["name"].as_str().unwrap_or("");
    let input = p["input"].as_str().unwrap_or("");
    if p["type"] == "custom_tool_call" {
        if name == "apply_patch" {
            return patch(input, at);
        }
        if name == "exec"
            && let Some(t) = script(input, at) {
                return t;
            }
        return tool_turn(name, &json!({}), at);
    }
    let args: Value = serde_json::from_str(p["arguments"].as_str().unwrap_or("")).unwrap_or_default();
    if name == "update_plan" { return tool_turn(name, &args, at); }
    let mut command = args["cmd"].as_str().unwrap_or("").to_string();
    let argv: Vec<&str> = args["command"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if !argv.is_empty() {
        command = argv.join(" ");
        if argv.len() == 3 && argv[1].starts_with('-') {
            command = argv[2].to_string(); // bash -lc '…'
        }
        if argv[0] == "apply_patch" && argv.len() > 1 {
            return patch(argv[1], at);
        }
    } else if command.is_empty() {
        command = args["command"].as_str().unwrap_or("").to_string();
    }
    if name == "apply_patch" {
        return patch(args["input"].as_str().unwrap_or(""), at);
    }
    if !command.is_empty() {
        return tool_turn("shell", &json!({ "command": command, "description": args["justification"], "workdir": args["workdir"] }), at);
    }
    tool_turn(name, &json!({}), at)
}

/// A codex exec, a script of calls of its tools, in a line: the files its
/// patches change, else the commands it runs, else the first tool it uses.
fn script(s: &str, at: &str) -> Option<Turn> {
    let mut patches: Vec<String> = Vec::new();
    let mut commands: Vec<String> = Vec::new();
    // "*** Begin Patch…" in double quotes, then in backticks
    for (i, _) in s.match_indices("\"*** Begin Patch") {
        if let Some(end) = closing(s, i + 1, b'"') {
            patches.extend(js_string(&s[i..=end]));
        }
    }
    for (i, _) in s.match_indices("`*** Begin Patch") {
        if let Some(end) = closing(s, i + 1, b'`') {
            patches.push(s[i + 1..end].to_string());
        }
    }
    if !patches.is_empty() {
        return Some(patch(&patches.join("\n"), at));
    }
    // codex's own helpers: load("replace")({file: [[old, new], …]}), load("wr")({file: text}), load("cmd")(`…`)
    if let Some(t) = helpers(s, at) {
        return Some(t);
    }
    // tools.exec_command({cmd:"…"})
    for (i, m) in s.match_indices("tools.exec_command(") {
        let rest = s[i + m.len()..].trim_start();
        let Some(rest) = rest.strip_prefix('{') else { continue };
        let Some(rest) = rest.trim_start().strip_prefix("cmd") else { continue };
        let Some(rest) = rest.trim_start().strip_prefix(':') else { continue };
        let rest = rest.trim_start();
        if rest.starts_with('"') && let Some(end) = closing(rest, 1, b'"') {
            commands.extend(js_string(&rest[..=end]));
        } else if rest.starts_with(['\'', '`']) && let Some(Tok::Str(command)) = js_tokens(rest).next() {
            commands.push(command);
        }
    }
    if !commands.is_empty() {
        return Some(tool_turn("shell", &json!({ "command": commands.join("; ") }), at));
    }
    // tools.view_image(…), tools.write_stdin(…)
    for (i, m) in s.match_indices("tools.") {
        let rest = &s[i + m.len()..];
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if !name.is_empty() && rest[name.len()..].starts_with('(') {
            return Some(tool_turn(&name, &json!({}), at));
        }
    }
    None
}

/// A script's calls of codex's own helpers, as a turn: the files load("replace") and load("wr") change, with
/// the lines they put in; else the commands load("cmd") runs.
fn helpers(s: &str, at: &str) -> Option<Turn> {
    let called = |name: &str| [format!("load(\"{name}\"))("), format!("load('{name}'))(")].into_iter().flat_map(|m| s.match_indices(m.as_str()).map(|(i, m)| i + m.len()).collect::<Vec<_>>()).collect::<Vec<_>>();
    let (mut files, mut wrote, mut added, mut removed) = (Vec::<String>::new(), Vec::<String>::new(), 0, 0);
    for (name, from) in called("replace").into_iter().map(|i| ("replace", i)).chain(called("wr").into_iter().map(|i| ("wr", i))) {
        // { "file": [[old, new], …] } or { "file": text }: its strings, in order, and where each file's start
        let mut file: Option<String> = None;
        let mut pair: Vec<String> = vec![];
        let mut depth = 0;
        let mut toks = js_tokens(&s[from..]);
        while let Some(t) = toks.next() {
            match t {
                Tok::Str(text) if depth == 1 => {
                    // a key: the file, if a : follows
                    file = Some(text);
                    if !files.contains(file.as_ref().unwrap()) {
                        files.push(file.clone().unwrap());
                    }
                    if name == "wr" {
                        // its text: every line is put in
                        if let Some(Tok::Str(body)) = toks.find(|t| matches!(t, Tok::Str(_))) {
                            added += body.lines().count();
                            wrote.extend(body.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string));
                        }
                    }
                }
                Tok::Str(text) if file.is_some() => {
                    pair.push(text);
                    if let [old, new] = pair.as_slice() {
                        let had: std::collections::HashSet<&str> = old.lines().map(str::trim).collect();
                        wrote.extend(new.lines().map(str::trim).filter(|l| !l.is_empty() && !had.contains(l)).map(str::to_string));
                        let (a, r) = crate::changed(old, new);
                        added += a;
                        removed += r;
                        pair.clear();
                    }
                }
                Tok::Open => depth += 1,
                Tok::Close => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Tok::Str(_) => {}
            }
        }
    }
    if !files.is_empty() {
        let mut t = Turn { kind: "tool".into(), at: at.into(), name: "apply_patch".into(), wrote, ..Default::default() };
        if let [f] = files.as_slice() {
            t.text = format!("Edited {} +{added} −{removed}", Path::new(f).file_name().map_or(f.clone(), |n| n.to_string_lossy().into_owned()));
            t.file = f.clone();
        } else {
            t.text = format!("Edited {} files +{added} −{removed}", files.len());
            t.files = files;
        }
        return Some(t);
    }
    let commands: Vec<String> = called("cmd").into_iter().filter_map(|i| match js_tokens(&s[i..]).next() { Some(Tok::Str(c)) => Some(c), _ => None }).collect();
    (!commands.is_empty()).then(|| tool_turn("shell", &json!({ "command": commands.join("; ") }), at))
}

enum Tok {
    Str(String),
    Open,
    Close,
}

/// A JavaScript literal's strings ('…', "…" or `…`, their escapes read) and brackets, in order.
fn js_tokens(s: &str) -> impl Iterator<Item = Tok> + '_ {
    let b = s.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < b.len() {
            let c = b[i];
            match c {
                b'"' | b'\'' | b'`' => {
                    let end = closing(s, i + 1, c)?;
                    let raw = &s[i + 1..end];
                    i = end + 1;
                    return Some(Tok::Str(unescape(raw)));
                }
                b'[' | b'{' | b'(' => {
                    i += 1;
                    return Some(Tok::Open);
                }
                b']' | b'}' | b')' => {
                    i += 1;
                    return Some(Tok::Close);
                }
                _ => i += 1,
            }
        }
        None
    })
}

/// A JavaScript string's escapes read: \n, \t, \\, quotes.
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

/// Where a string begun before `from` ends: its closing quote, past escapes.
fn closing(s: &str, from: usize, quote: u8) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            c if c == quote => return Some(i),
            _ => i += 1,
        }
    }
    None
}

/// A JavaScript string in double quotes, which is JSON's but for \'.
fn js_string(quoted: &str) -> Option<String> {
    serde_json::from_str(&quoted.replace("\\'", "'")).ok()
}

/// What a tool gave back: a string, JSON in a string with the output and
/// the code it exited with, or a list of texts.
fn output(raw: &Value) -> (String, Option<i64>) {
    match raw {
        Value::String(text) => {
            let inner: Value = serde_json::from_str(text).unwrap_or_default();
            let out = inner["output"].as_str().unwrap_or(text);
            (out.to_string(), inner["metadata"]["exit_code"].as_i64())
        }
        Value::Array(_) => (texts(raw).concat(), None),
        other => (other.to_string(), None),
    }
}

/// Whether a tool failed, as what it gave back says; None where it says
/// nothing of it, or is still running.
fn status(output: &str, exit: Option<i64>) -> Option<bool> {
    if let Some(code) = exit {
        return Some(code != 0);
    }
    if output.starts_with("Script completed") {
        return Some(false);
    }
    if output.starts_with("Script failed") {
        return Some(true);
    }
    for l in output.split('\n').take(5) {
        for said in ["Process exited with code ", "Exit code: "] {
            if let Some(rest) = l.strip_prefix(said) {
                let n: String = rest.chars().enumerate().take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && *c == '-')).map(|(_, c)| c).collect();
                if let Ok(code) = n.parse::<i64>() {
                    return Some(code != 0);
                }
            }
        }
    }
    None
}

/// A codex patch in a line: the file it changes, or how many (opencode's
/// apply_patch writes the same).
pub(super) fn patch(p: &str, at: &str) -> Turn {
    let mut files: Vec<&str> = Vec::new();
    let mut wrote: Vec<String> = vec![];
    // its hunks as written (no line numbers in a codex patch): a *** line naming each file, @@ heads, and the lines
    let mut hunks = super::Patch::default();
    for l in p.split('\n') {
        if l.starts_with("*** ") {
            for verb in ["*** Update File: ", "*** Add File: ", "*** Delete File: "] {
                if let Some(f) = l.strip_prefix(verb).map(str::trim) {
                    hunks.push(&format!("*** {f}"));
                    if !files.contains(&f) {
                        files.push(f);
                    }
                }
            }
            continue;
        }
        if l.starts_with("@@") || l.starts_with([' ', '-', '+']) {
            hunks.push(l);
        }
        if let Some(put) = l.strip_prefix('+').map(str::trim).filter(|s| !s.is_empty()) {
            wrote.push(put.to_string());
        }
    }
    let (added, removed) = (hunks.added, hunks.removed);
    let mut t = Turn { kind: "tool".into(), at: at.into(), name: "apply_patch".into(), wrote, ..Default::default() };
    hunks.store(&mut t);
    match files.as_slice() {
        [] => t.text = "Edited files".into(),
        [f] => {
            t.text = format!("Edited {} +{added} −{removed}", Path::new(f).file_name().map_or(f.to_string(), |n| n.to_string_lossy().into_owned()));
            t.file = f.to_string();
        }
        many => {
            t.text = format!("Edited {} files +{added} −{removed}", many.len());
            t.files = many.iter().map(|f| f.to_string()).collect();
        }
    }
    t
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexRow<'a> {
    id: &'a str,
    thread_name: &'a str,
    #[serde(default, rename = "updated_at")]
    _updated_at: &'a str,
}

// Preserve escapes, last-key wins and full validation of unfamiliar fields.
fn add_name_from_value(out: &mut HashMap<String, String>, line: &str) {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return };
    if let (Some(id), Some(n)) = (v["id"].as_str(), v["thread_name"].as_str().filter(|n| !n.trim().is_empty())) {
        out.insert(id.to_string(), crate::one_line(n));
    }
}

fn add_name(out: &mut HashMap<String, String>, line: &str) {
    // Serde also accepts positional arrays for structs. The index only accepts objects.
    if !line.trim_start().starts_with('{') { return }
    let Ok(row) = serde_json::from_str::<IndexRow<'_>>(line) else {
        return add_name_from_value(out, line);
    };
    if !row.thread_name.trim().is_empty() {
        out.insert(row.id.to_owned(), crate::one_line(row.thread_name));
    }
}

/// The names codex gave its threads (session_index.jsonl, a line a naming, the last one holds), by id.
fn names() -> HashMap<String, String> {
    let mut out = HashMap::new();
    for (_, h) in crate::homes("codex") {
        for line in std::fs::read_to_string(h.join("session_index.jsonl")).unwrap_or_default().lines() {
            add_name(&mut out, line);
        }
    }
    out
}

pub fn list(cwds: &[String]) -> Vec<Conversation> {
    let out = list_files(cwds, files(), names);
    super::save_kept();
    out
}

fn list_files(cwds: &[String], paths: Vec<PathBuf>, load_names: impl FnOnce() -> HashMap<String, String>) -> Vec<Conversation> {
    let mut out = Vec::new();
    // Only read the account-wide indexes if this listing has a title to resolve.
    let names = std::cell::LazyCell::new(load_names);
    for path in paths {
        let meta = meta_of(&path);
        // a subagent's rollout is its parent's, not a conversation of its own
        if !cwds.contains(&meta.cwd) || !meta.parent.is_empty() {
            continue;
        }
        let cwd = meta.cwd;
        let Some((asked, said, turns, model, model_at)) = super::file_head(&path, line) else { continue };
        let id = id_of(&path);
        let asked = names.get(&id).cloned().unwrap_or(asked);
        out.push(Conversation { agent: "codex", id, active: mtime(&path), file: path, cwd, asked, said, turns, model, model_at, ..Default::default() });
    }
    out
}

pub fn read(c: &Conversation) -> Vec<Turn> {
    let mut ctx = jsonl(&c.file, line);
    link(c, &mut ctx);
    ctx.turns.into_vec()
}

pub(crate) fn link(c: &Conversation, ctx: &mut Ctx) {
    if ctx.subs.iter().all(|&i| ctx.turns[i].note.strip_prefix("codex:").is_some_and(|f| Path::new(f).is_file())) {
        return;
    }
    // Each subagent's rollout is the one this session sent by that task's name.
    let id = id_of(&c.file);
    let children: Vec<_> = files().into_iter().map(|f| (meta_of(&f), f)).filter(|(m, _)| m.parent == id).collect();
    for pos in 0..ctx.subs.len() {
        let i = ctx.subs[pos];
        let t = &ctx.turns[i];
        let child = children.iter().find(|(m, _)| m.path.rsplit('/').next() == Some(t.to.as_str()));
        let note = child.map(|(_, f)| format!("codex:{}", f.display())).unwrap_or_default();
        let name = child.map(|(m, _)| m.nickname.as_str()).filter(|s| !s.is_empty()).unwrap_or("agent");
        if t.note != note || t.from != name {
            let sub = ctx.edit(i);
            sub.note = note;
            sub.from = name.into();
        }
    }
}

/// A subagent's own thread, from its rollout: what follows the task sent to it (before that is
/// its parent's, copied), and whether it has given its final answer.
pub fn sub_turns(path: &Path) -> (Vec<Turn>, bool) {
    let Meta { path: own, mut task_at, .. } = meta_of(path);
    let Ok(file) = std::fs::File::open(path) else { return (vec![], false) };
    let mut reader = BufReader::new(file);
    if task_at != 0 && reader.seek(SeekFrom::Start(task_at)).is_err() {
        return (vec![], false);
    }
    let mut ctx = Ctx::default();
    let (mut began, mut done) = (false, false);
    let mut row = Vec::new();
    loop {
        row.clear();
        let Ok(n) = reader.read_until(b'\n', &mut row) else { break };
        let e = serde_json::from_slice::<Value>(&row).unwrap_or_default();
        let p = &e["payload"];
        let sent = p["type"] == "agent_message" && p["recipient"] == own.as_str();
        // Skip the copied parent on later polls, but check the marker in case the file was replaced.
        if !began && task_at != 0 && !sent {
            task_at = 0;
            if reader.rewind().is_err() { break }
            continue;
        }
        if n == 0 { break }
        if sent {
            if !began && task_at == 0 && let Ok(end) = reader.stream_position()
                && let Some(m) = METAS.lock().unwrap().as_mut().and_then(|all| all.get_mut(path))
            {
                m.task_at = end - n as u64;
            }
            began = true;
            let task = own.rsplit('/').next().unwrap_or("").replace('_', " ");
            ctx.push(Turn { kind: "asked".into(), at: e["timestamp"].as_str().unwrap_or("").into(), text: task, ..Default::default() });
            continue;
        }
        if began {
            done |= p["phase"] == "final_answer";
            line(&e, &mut ctx);
        }
    }
    (ctx.turns.into_vec(), done)
}

pub fn resume(c: &Conversation) -> Vec<String> {
    vec!["codex".into(), "resume".into(), c.id.clone()]
}

#[cfg(test)]
mod tests {
    #[test]
    fn last_valid_nonblank_title_across_indexes_wins() {
        let mut names = HashMap::new();
        for index in [r#"{"id":"a","thread_name":"old","updated_at":"today"}
            {"id":"d","thread_name":"plain"}
            {"id":"b","thread_name":"first","thread_name":"second"}
            {"id":"c","thread_name":"third","extra":[1]}"#,
            r#"{"id":"\u0061","thread_name":"New\n\"title\""}
            {"id":"a","thread_name":" \t"}
            {"id":"a","thread_name":42}
            ["a","wrong"]
            {"id":"a","thread_name":"wrong","extra":"\uD800"}
            {"id":"a","thread_name":"unfinished"#] {
            for line in index.lines() { add_name(&mut names, line); }
        }
        assert_eq!(names.len(), 4);
        assert_eq!(names["a"], "New \"title\"");
        assert_eq!(names["b"], "second");
        assert_eq!(names["c"], "third");
        assert_eq!(names["d"], "plain");
    }

    #[test]
    #[ignore = "manual release-mode comparison"]
    fn populated_codex_listing() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("codex-titles-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let index = dir.join("session_index.jsonl");
        let mut file = std::io::BufWriter::new(std::fs::File::create(&index).unwrap());
        let mut paths = Vec::new();
        for i in 0..30_000 {
            writeln!(file, r#"{{"id":"{i}","thread_name":"Title {i}","updated_at":"2026-01-01T00:00:00Z"}}"#).unwrap();
            if i < 500 {
                let path = dir.join(format!("rollout-2026-01-01T00-00-00-{i}.jsonl"));
                let meta = json!({"type":"session_meta","payload":{"cwd":format!("/p{}", i % 25)}});
                let msg = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"hello"}]}});
                std::fs::write(&path, format!("{meta}\n{msg}\n")).unwrap();
                paths.push(path);
            }
        }
        file.flush().unwrap();
        drop(file);
        let run = |add: fn(&mut HashMap<String, String>, &str)| {
            for i in 0..25 {
                let rows = list_files(&[format!("/p{i}")], paths.clone(), || {
                    let mut names = HashMap::new();
                    for line in std::fs::read_to_string(&index).unwrap().lines() { add(&mut names, line); }
                    names
                });
                assert_eq!(rows.len(), 20);
                for row in rows { assert_eq!(row.asked, format!("Title {}", row.id)); }
            }
        };
        run(add_name_from_value);
        run(add_name);
        for _ in 0..3 {
            let start = std::time::Instant::now();
            run(add_name_from_value);
            let before = start.elapsed();
            let start = std::time::Instant::now();
            run(add_name);
            eprintln!("25 listings before {before:?}, after {:?}", start.elapsed());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unrelated_and_child_rollouts_skip_the_name_indexes() {
        let dir = std::env::temp_dir().join(format!("codex-list-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let other = dir.join("rollout-other.jsonl");
        let child = dir.join("rollout-child.jsonl");
        std::fs::write(&other, "{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/other\"}}\n").unwrap();
        std::fs::write(&child, "{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/here\",\"parent_thread_id\":\"p\"}}\n").unwrap();
        let mut loaded = false;
        let rows = list_files(&["/here".into()], vec![other, child], || {
            loaded = true;
            HashMap::new()
        });
        std::fs::remove_dir_all(dir).unwrap();
        assert!(rows.is_empty());
        assert!(!loaded);
    }

    #[test]
    fn a_patch_keeps_its_hunks() {
        let t = super::patch("*** Begin Patch\n*** Update File: a.lua\n@@ fn\n keep\n-old\n+new\n*** End Patch", "t");
        assert_eq!(t.patch, "*** a.lua\n@@ fn\n keep\n-old\n+new");
    }

    #[test]
    fn patch_totals_cover_files_beyond_the_preview() {
        let patch = format!("*** Update File: a.rs\n{}*** Update File: b.rs\n-old\n+new", "+a\n".repeat(crate::PATCH_LINES - 1));
        let t = super::patch(&patch, "");
        assert_eq!(t.patch.lines().count(), crate::PATCH_LINES);
        assert_eq!(t.files, ["a.rs", "b.rs"]);
        assert!(!t.patch.contains("b.rs"));
        assert_eq!(t.truncated_patch_totals.as_deref(), Some(&(400, 1)));
    }

    #[test]
    fn codex_helpers_are_read_as_edits_and_commands() {
        let replace = "await eval(load(\"replace\"))({\"src/a.rs\":[[\"fn a() {}\",`fn a() {\n    b()\n}`],['x', 'y']]})";
        let t = super::script(replace, "t").unwrap();
        assert_eq!((t.text.as_str(), t.file.as_str()), ("Edited a.rs +4 −2", "src/a.rs"));
        assert_eq!(t.wrote, vec!["fn a() {", "b()", "}", "y"]);
        let wr = "await eval(load('wr'))({\"src/new.rs\": \"line one\\nline two\\n\", \"b.md\": `# b`})";
        let t = super::script(wr, "t").unwrap();
        assert_eq!(t.files, vec!["src/new.rs", "b.md"]);
        assert_eq!(t.wrote, vec!["line one", "line two", "# b"]);
        let cmd = "await eval(load(\"cmd\"))(`cargo test -q`)";
        assert_eq!(super::script(cmd, "t").unwrap().note, "cargo test -q");
    }

    use super::*;

    #[test]
    fn the_model_is_its_last_turns() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("mallee-codex-head-{}.jsonl", std::process::id()));
        let mut f = std::fs::File::create(&path).unwrap();
        let model = |m: &str| json!({"type":"turn_context","payload":{"model":m}});
        let msg = |role: &str, text: &str| json!({"type":"response_item","payload":{"type":"message","role":role,"content":[{"text":text}]}});
        writeln!(f, "{}\n{}", model("first"), msg("user", "hello")).unwrap();
        assert_eq!(crate::file_head(&path, line), Some(("hello".into(), String::new(), 1, "first".into(), 0)));
        writeln!(f, "{}", msg("assistant", "yes")).unwrap();
        write!(f, "{}", model("next")).unwrap();
        assert_eq!(crate::file_head(&path, line).unwrap().3, "first");
        writeln!(f).unwrap();
        assert_eq!(crate::file_head(&path, line), Some(("hello".into(), "yes".into(), 1, "next".into(), 0)));
        assert!(!crate::TAILS.lock().unwrap().as_ref().is_some_and(|tails| tails.contains_key(&path)));
        std::fs::write(&path, format!("{}\n", msg("user", "new"))).unwrap();
        assert_eq!(crate::file_head(&path, line), Some(("new".into(), String::new(), 1, String::new(), 0)));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_command_inside_exec_keeps_its_text_and_output() {
        let mut ctx = Ctx::default();
        let input = "text(await tools.exec_command({cmd:`cargo test\ngit diff --check`}))";
        let output = "Script completed\nWall time 1.2 seconds\nOutput:\n{\"chunk_id\":\"abc\",\"output\":\"passed\\nclean\"}";
        line(&json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","call_id":"a","input":input}}), &mut ctx);
        let next = r#"{"output":"finished","chunk_id":"def"}"#;
        line(&json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"a","output":[{"type":"text","text":output},{"type":"text","text":next}]}}), &mut ctx);
        let t = &ctx.turns[0];
        assert_eq!(t.shell_command(), Some("cargo test\ngit diff --check"));
        assert_eq!((t.output.as_str(), t.lines, t.status.as_str()), ("passed\nclean\nfinished", 3, "ok"));
        assert_eq!(script("tools.exec_command({cmd:'pwd'})", "").unwrap().text, "Ran pwd");
    }

    #[test]
    fn an_empty_command_result_does_not_print_its_envelope() {
        let mut ctx = Ctx::default();
        let args = json!({"cmd":"true"}).to_string();
        line(&json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"c","arguments":args}}), &mut ctx);
        let empty = json!({"output":"","metadata":{"exit_code":0}}).to_string();
        line(&json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c","output":empty}}), &mut ctx);
        let t = &ctx.turns[0];
        assert_eq!(t.shell_command(), Some("true"));
        assert_eq!((t.output.as_str(), t.lines, t.status.as_str()), ("", 0, "ok"));
        for text in [r#"{"other":true}"#, "not JSON"] {
            assert_eq!(output(&json!(text)), (text.to_string(), None));
        }
    }

    #[test]
    fn a_declined_patch_is_not_a_failed_write() {
        let mut ctx = Ctx::default();
        ctx.call("c", Turn { name:"apply_patch".into(), ..Default::default() });
        line(&json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"c","output":[
            {"type":"input_text","text":"Script failed\nWall time 2.3 seconds\nOutput:\n"},
            {"type":"input_text","text":"Script error:\npatch rejected by user"}
        ]}}), &mut ctx);
        assert_eq!(ctx.turns[0].status, "rejected");
    }

    #[test]
    fn an_interrupted_wait_does_not_mean_the_command_failed() {
        let mut ctx = Ctx::default();
        ctx.call("c", Turn::default());
        line(&json!({"type": "response_item", "payload": {"type": "custom_tool_call_output", "call_id": "c", "output": "aborted by user after 0.5s"}}), &mut ctx);
        assert_eq!(ctx.turns[0].status, "interrupted");
    }

    #[test]
    fn reads_a_rollout() {
        let mut ctx = Ctx::default();
        for e in [
            json!({"type": "session_meta", "payload": {"cwd": "/w"}}),
            json!({"type": "turn_context", "payload": {"model": "gpt-6.1-sol"}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "<environment_context>…"}]}}),
            json!({"type": "response_item", "timestamp": "t1", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "fix it"}]}}),
            json!({"type": "response_item", "payload": {"type": "reasoning", "summary": [{"text": "look first"}]}}),
            json!({"type": "response_item", "payload": {"type": "function_call", "name": "shell", "call_id": "c1", "arguments": "{\"command\":[\"bash\",\"-lc\",\"go test ./...\"]}"}}),
            json!({"type": "response_item", "payload": {"type": "function_call_output", "call_id": "c1", "output": "{\"output\":\"ok\",\"metadata\":{\"exit_code\":1}}"}}),
            json!({"type": "response_item", "payload": {"type": "custom_tool_call", "name": "apply_patch", "call_id": "c2", "input": "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-old\n+new\n+more\n*** End Patch"}}),
            json!({"type": "response_item", "payload": {"type": "custom_tool_call_output", "call_id": "c2", "output": "Exit code: 0\nWall time: 0s"}}),
            json!({"type": "response_item", "payload": {"type": "custom_tool_call", "name": "exec", "call_id": "c3", "input": "const r = await tools.exec_command({cmd:\"rg -n \\\"x\\\" a.go\"}); text(r.output)"}}),
            json!({"type": "response_item", "payload": {"type": "custom_tool_call_output", "call_id": "c3", "output": [{"type": "input_text", "text": "Script failed"}]}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "done"}]}}),
            json!({"type": "event_msg", "payload": {"type": "token_count", "info": {"model_context_window": 258400, "last_token_usage": {"input_tokens": 120, "cached_input_tokens": 100, "output_tokens": 9}}}}),
        ] {
            line(&e, &mut ctx);
        }
        let kinds: Vec<&str> = ctx.turns.iter().map(|t| t.kind.as_str()).collect();
        assert_eq!(kinds, ["asked", "thought", "tool", "tool", "tool", "said"]);
        assert_eq!(ctx.turns[0].text, "fix it");
        assert_eq!((ctx.turns[2].text.as_str(), ctx.turns[2].status.as_str()), ("Ran go test ./...", "error"));
        assert_eq!((ctx.turns[2].output.as_str(), ctx.turns[2].lines), ("ok", 1));
        assert!(ctx.turns[3].output.is_empty(), "a patch acknowledgement is not command output");
        assert_eq!((ctx.turns[3].text.as_str(), ctx.turns[3].status.as_str()), ("Edited a.rs +2 −1", "ok"));
        assert_eq!((ctx.turns[4].text.as_str(), ctx.turns[4].status.as_str()), ("Ran rg -n \"x\" a.go", "error"));
        let u = ctx.turns[5].usage.as_ref().unwrap();
        assert_eq!((u.input, u.cache_read, u.out, u.model.as_str()), (20, 100, 9, "gpt-6.1-sol"));
        assert_eq!(u.window, 258_400);
        assert_eq!(ctx.cwd, "/w");
        assert_eq!(id_of(Path::new("/s/rollout-2026-11-30T11-48-41-01a22d5b-d096.jsonl")), "01a22d5b-d096");
    }

    #[test]
    fn a_spawned_agent_is_a_sub_turn_and_its_rollout_after_its_task_its_thread() {
        let mut ctx = Ctx::default();
        line(&json!({"type": "response_item", "payload": {"type": "function_call", "name": "spawn_agent", "call_id": "s1", "arguments": "{\"task_name\":\"find_it\",\"message\":\"gAAA\"}"}}), &mut ctx);
        let t = &ctx.turns[0];
        assert_eq!((t.kind.as_str(), t.text.as_str(), t.to.as_str()), ("sub", "find it", "find_it"));
        // the child's rollout: its parent's history copied, then the task sent to it, its work, its answer
        let child = [
            json!({"type": "session_meta", "payload": {"cwd": "/w", "parent_thread_id": "p1", "agent_path": "/root/find_it", "agent_nickname": "Erdos"}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "the parent's"}]}}),
            json!({"type": "response_item", "payload": {"type": "agent_message", "author": "/root", "recipient": "/root/find_it", "content": []}}),
            json!({"type": "response_item", "payload": {"type": "function_call", "name": "shell", "call_id": "c1", "arguments": "{\"command\":[\"bash\",\"-lc\",\"rg x\"]}"}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "phase": "final_answer", "content": [{"type": "output_text", "text": "in a.rs"}]}}),
        ];
        let f = std::env::temp_dir().join(format!("mallee-codex-sub-{}.jsonl", std::process::id()));
        std::fs::write(&f, child.iter().map(|e| e.to_string() + "\n").collect::<String>()).unwrap();
        let (turns, done) = sub_turns(&f);
        let kinds: Vec<(&str, &str)> = turns.iter().map(|t| (t.kind.as_str(), t.text.as_str())).collect();
        assert_eq!(kinds, [("asked", "find it"), ("tool", "Ran rg x"), ("said", "in a.rs")]);
        assert!(done);
        assert!(meta_of(&f).task_at > 0);
        assert_eq!(sub_turns(&f), (turns, true));
        // Parent prefix now shorter and the final reply has not arrived.
        std::fs::write(&f, format!("{}\n{}\n{}\n", child[0], child[2], child[3])).unwrap();
        let (turns, done) = sub_turns(&f);
        assert!(!done);
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].text, "find it");
        std::fs::remove_file(f).unwrap();
    }
}
