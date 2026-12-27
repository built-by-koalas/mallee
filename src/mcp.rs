//! mallee mcp: an MCP server on stdio, for an agent to look through the conversations had with
//! agents before, its own and every other's, in every repository and on every machine, and read one.
//! Read-only unless explicitly started with --manage. An agent is told of it by its own means:
//! `claude mcp add mallee -- mallee mcp`, and the like.

use serde_json::{Value, json};
use std::io::{BufRead, Write};

mod manage;
mod integrate;

fn tools() -> Value {
    json!([
        {"name": "recall", "description": "Search the past conversations the person had with coding agents (claude, codex, pi, opencode, agy, grok), in every repository and on every machine, for some words. Use it before starting work that may have been tried before, or when the person refers to something done earlier. Each result is a conversation: its folder, agent, date, the line that matched, and the id, cwd, machine and turn to read it with.",
         "inputSchema": {"type": "object", "required": ["text"], "properties": {
            "text": {"type": "string", "description": "The words to look for, as they would have been said: a name, an error message, a few words. Not a question. A conversation matches when it says every word."},
            "limit": {"type": "integer", "description": "How many conversations at most (default 10)."}}}},
        {"name": "conversation", "description": "Read what was asked and said in one past conversation that recall found: the person's words and the agent's, without tool output. Give the id and cwd from recall (and its machine, where it gave one), and its turn to read around the place that matched; with no turn, the end of it.",
         "inputSchema": {"type": "object", "required": ["id"], "properties": {
            "id": {"type": "string", "description": "The conversation's id, as recall gave it."},
            "cwd": {"type": "string", "description": "The folder it was had in, as recall gave it."},
            "machine": {"type": "string", "description": "The machine it is on, where recall gave one."},
            "turn": {"type": "integer", "description": "The turn to read around, as recall gave it."}}}},
        {"name": "notes", "description": "The notes kept next to the work in this repository (specs, decisions, checklists, written by the person and by agents), or with mine, the person's everywhere: each its name, title, summary and version. With words, only those that say them. Read one with note; write one with the mallee notes command (`mallee notes write <name> --base <version>`).",
         "inputSchema": {"type": "object", "properties": {
            "words": {"type": "string", "description": "Words a note should say; none lists them all."},
            "mine": {"type": "boolean", "description": "The person's notes everywhere, not this repository's."}}}},
        {"name": "note", "description": "Read one note that notes listed: its text, its version (to write it with --base), what it is about, and its open comments.",
         "inputSchema": {"type": "object", "required": ["name"], "properties": {
            "name": {"type": "string", "description": "Its name, as notes gave it."},
            "mine": {"type": "boolean", "description": "One of the person's notes everywhere."}}}},
        {"name": "models", "description": "List the coding agents installed here and their models, with descriptions and the person's rules from models.toml (at most 6 models per agent unless agent or words narrows it). Use this before starting a sub with mallee sub start. Rules in models.toml are the person's; do not edit them.",
         "inputSchema": {"type": "object", "properties": {
            "agent": {"type": "string", "description": "One agent's name (claude, codex, pi, opencode, agy, grok) to list all of its models."},
            "words": {"type": "string", "description": "Words a model id, label, description or rule should say."}}}}
    ])
}

/// A tool done: what it says, or what went wrong.
fn call(name: &str, args: &Value) -> Result<String, String> {
    let s = |k: &str| args[k].as_str().unwrap_or("").trim().to_string();
    match name {
        "recall" => {
            let words: Vec<String> = s("text").split_whitespace().map(str::to_string).collect();
            if words.is_empty() {
                return Err("say the words to look for, in text".into());
            }
            let limit = args["limit"].as_u64().filter(|n| *n > 0).unwrap_or(10) as usize;
            let found = crate::threads::found_limited(&words, false, 1)?;
            if found.is_empty() {
                return Ok("no conversation says that".into());
            }
            Ok(found.iter().take(limit).map(recalled).collect())
        }
        "conversation" => {
            let turns = turns_of(&s("id"), &s("cwd"), &s("machine"))?;
            Ok(around(&turns, args["turn"].as_u64().unwrap_or(0)))
        }
        "notes" | "note" => {
            let dir = if args["mine"].as_bool() == Some(true) { crate::notes::global_dir() } else { crate::notes::repo_dir().ok_or("not in a git repository: mine for the person's notes")? };
            let notes = crate::notes::Notes::open(&dir)?;
            if name == "note" {
                let n = notes.read(&s("name"))?.ok_or_else(|| format!("no note {}", s("name")))?;
                let comments: String = notes.comments(Some(&n.slug))?.iter().map(|c| format!("\n[comment {}] {} on {:?}: {}", c.id, c.by, c.quote, c.text)).collect();
                return Ok(format!("{} (version {}, by {})\n{}\nabout: {}\n\n{}{comments}", n.title, n.version, n.by, n.summary, n.links.join(", "), n.body));
            }
            let words: Vec<String> = s("words").split_whitespace().map(str::to_string).collect();
            let all = if words.is_empty() { notes.list()? } else { notes.search(&words)? };
            if all.is_empty() { return Ok("no notes".into()); }
            Ok(all.iter().map(|n| format!("{}  v{}  {}{}\n", n.slug, n.version, n.title, if n.summary.is_empty() { String::new() } else { format!(": {}", n.summary) })).collect())
        }
        "models" => {
            let agent = s("agent");
            let only = (!agent.is_empty()).then_some(agent.as_str());
            if let Some(name) = only && !crate::agents::AGENTS.contains(&name) {
                return Err(format!("no agent {name} (one of {})", crate::agents::AGENTS.join(", ")));
            }
            let all = crate::agents::all();
            let rules = crate::models::load()?;
            let mut entries = crate::models::catalog(&all, &rules, &[]);
            crate::models::mark_limits(&mut entries);
            let text = crate::models::format_catalog(&entries, only, &s("words"), crate::models::SHORT_LIMIT);
            Ok(if text.is_empty() { "no matching models".into() } else { text })
        }
        _ => Err(format!("no tool called {name}")),
    }
}

/// One conversation recall found, as it is told.
fn recalled(f: &Value) -> String {
    let s = |k: &str| f[k].as_str().unwrap_or("").to_string();
    let at = mallee_threads::cli::ago(f["active"].as_i64().unwrap_or(0));
    let on = if f["machine"].is_string() { format!(", on the machine {}", s("machine")) } else { String::new() };
    let m = &f["matches"][0];
    let who = if m["kind"] == "asked" { "the person".to_string() } else { s("agent") };
    let line: String = crate::readers::one_line(m["text"].as_str().unwrap_or("")).chars().take(300).collect();
    format!("{} ago  {}  with {}{on}\n  {who} said: {line}\n  id {}  cwd {}  turn {}{}\n\n", at, s("cwd"), s("agent"), s("session"), s("cwd"), m["n"], if on.is_empty() { String::new() } else { format!("  machine {}", s("machine")) })
}

/// A conversation's turns: read here, or with mallee on its machine.
pub(crate) fn turns_of(id: &str, cwd: &str, machine: &str) -> Result<Vec<crate::types::Turn>, String> {
    if id.is_empty() {
        return Err("say the conversation's id, as recall gave it".into());
    }
    if machine.is_empty() {
        let threads = if cwd.is_empty() { crate::threads::all() } else { crate::readers::list_all(&[cwd.to_string()]) };
        let c = crate::threads::find(&threads, id)?;
        return Ok(crate::readers::Follower::new(c.clone()).changes());
    }
    let mut show = vec!["thread".to_string(), "show".into(), id.into(), "--json".into()];
    if !cwd.is_empty() {
        show.extend(["--in".into(), cwd.into()]);
    }
    let ssh = crate::threads::machines().into_iter().find(|(n, _)| n == machine).map(|(_, ssh)| ssh).ok_or(format!("mallee reaches no machine {machine}"))?;
    let out = std::process::Command::new("ssh")
        .args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=3", &ssh, &format!("mallee {}", mallee_machines::run::shell_join(&show))])
        .output().map_err(|e| e.to_string())?;
    #[derive(serde::Deserialize)]
    struct Shown {
        turns: Vec<crate::types::Turn>,
    }
    serde_json::from_slice::<Shown>(&out.stdout).map(|s| s.turns).map_err(|e| {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.trim().is_empty() { e.to_string() } else { err.trim().to_string() }
    })
}

/// What was asked and said, forty turns of it: around turn `at`, or the end.
fn around(turns: &[crate::types::Turn], at: u64) -> String {
    let said: Vec<_> = turns.iter().filter(|t| (t.kind == "asked" || t.kind == "said") && !t.text.is_empty()).collect();
    let from = match said.iter().position(|t| at > 0 && t.n >= at) {
        Some(i) => i.saturating_sub(15).min(said.len().saturating_sub(40)),
        None => said.len().saturating_sub(40),
    };
    let out: String = said[from..(from + 40).min(said.len())]
        .iter()
        .map(|t| {
            let words: String = t.text.chars().take(1500).collect();
            let cut = if t.text.chars().count() > 1500 { "…" } else { "" };
            format!("[{}] {}: {words}{cut}\n\n", t.n, if t.kind == "asked" { "person" } else { "agent" })
        })
        .collect();
    if out.is_empty() { "nothing is said in it yet".into() } else { out }
}

/// The answer to one request, a line of JSON; None for a notification, which is answered nothing.
fn respond(line: &str, manage: bool, machines: bool) -> Option<Value> {
    let req: Value = serde_json::from_str(line).ok()?;
    let id = req.get("id").filter(|i| !i.is_null())?.clone();
    let p = &req["params"];
    let mut a = json!({"jsonrpc": "2.0", "id": id});
    match req["method"].as_str().unwrap_or("") {
        "initialize" => {
            let speaks = p["protocolVersion"].as_str().filter(|v| !v.is_empty()).unwrap_or("2024-11-05");
            a["result"] = json!({"protocolVersion": speaks, "capabilities": {"tools": {}}, "serverInfo": {"name": "mallee", "version": env!("CARGO_PKG_VERSION")}});
        }
        "ping" => a["result"] = json!({}),
        "tools/list" => {
            let mut list = tools();
            if manage { list.as_array_mut().unwrap().extend(manage::tools(machines)); }
            a["result"] = json!({"tools": list});
        }
        "tools/call" => {
            let name = p["name"].as_str().unwrap_or("");
            let result = if manage && ((machines && name.starts_with("machine_")) || manage::known(name)) {
                manage::call(name, p.get("arguments").unwrap_or(&json!({})), machines)
            } else { call(name, &p["arguments"]) };
            let (text, failed) = match result {
                Ok(t) => (t, false),
                Err(e) => (e, true),
            };
            let mut content = vec![json!({"type":"text","text":text})];
            if machines && !failed && manage::known(name)
                && let (Some(host), Some(path)) = (p["arguments"]["machine"].as_str(), p["arguments"]["checkout"].as_str())
            {
                let route = format!("Remote Mallee on {host} in {path} returned this result. ‘local’ and ‘this computer’ in it mean {host}. Repeat machine and checkout on every call.");
                content.push(json!({"type":"text","text":route}));
            }
            a["result"] = json!({"content":content,"isError":failed});
        }
        m => a["error"] = json!({"code": -32601, "message": format!("mallee has no {m}")}),
    }
    Some(a)
}

fn manage_usage(tool: &Value) -> String {
    let schema = &tool["inputSchema"];
    let required = schema["required"].as_array().unwrap();
    let mut usage = tool["name"].as_str().unwrap().to_owned();
    for key in required {
        usage.push(' ');
        usage.push_str(key.as_str().unwrap());
    }
    for key in schema["properties"].as_object().unwrap().keys() {
        if !required.iter().any(|k| k == key.as_str())
            && !matches!(key.as_str(), "machine" | "checkout" | "in_tree")
        {
            usage.push_str(&format!(" [{key}]"));
        }
    }
    usage
}

/// One management action from the CLI. Same scope, validation and receipts as MCP.
pub fn cli(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args == ["--help"] {
        println!("mallee manage <action> [JSON or - for stdin]");
        println!("JSON keys are required unless shown in [brackets]. Values are strings.");
        println!("Shared options for actions other than machine_*");
        println!("  Pass machine and checkout together on every remote call. Omit both locally.");
        println!("  Use in_tree to select a worktree by path, branch or name on either host.");
        println!(r#"  mallee manage git_status '{{"machine":"dev","checkout":"~/src/shop","in_tree":"feature"}}'"#);
        println!();
        for tool in manage::tools(true) {
            println!("{}  {}", manage_usage(&tool), tool["description"].as_str().unwrap());
        }
        return Ok(());
    }
    let input = match args {
        [_] => json!({}),
        [_, s] if s == "-" => serde_json::from_reader(std::io::stdin().lock()).map_err(|e| e.to_string())?,
        [_, s] => serde_json::from_str(s).map_err(|e| e.to_string())?,
        _ => return Err("Usage: mallee manage <action> [JSON or - for stdin]".into()),
    };
    println!("{}", manage::call(&args[0], &input, true)?);
    Ok(())
}

/// mallee mcp: the server, on stdin and stdout, until stdin ends.
pub fn run() -> Result<(), String> {
    let (manage, machines) = match std::env::args().skip(2).collect::<Vec<_>>().as_slice() {
        [] => (false, false),
        [flag] if flag == "--manage" => (true, false),
        [a, b] if a == "--manage" && b == "--machines" => (true, true),
        _ => return Err("Usage: mallee mcp [--manage [--machines]]".into()),
    };
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let Some(a) = respond(&line.map_err(|e| e.to_string())?, manage, machines) else { continue };
        writeln!(out, "{a}").and_then(|_| out.flush()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manage_help_shows_action_keys() {
        let usage = |name: &str| manage_usage(&manage::tools(true).find(|t| t["name"] == name).unwrap());
        assert_eq!(usage("worktree_new"), "worktree_new branch [from]");
        assert_eq!(usage("machine_list"), "machine_list");
        assert_eq!(usage("machine_projects"), "machine_projects machine");
        let sub_start = usage("sub_start");
        assert!(sub_start.contains("[mode]") && sub_start.contains("[worktree]"), "{sub_start}");
        assert_eq!(usage("machine_pass"), "machine_pass from_machine from_checkout helper to_machine to_checkout destination [note]");
    }

    #[test]
    fn management_requires_explicit_opt_in() {
        let request = r#"{"id":3,"method":"tools/call","params":{"name":"sub_start","arguments":{"agent":"codex","name":"demo","task":"--terminal"}}}"#;
        assert!(respond(request, false, false).unwrap()["result"]["content"][0]["text"].as_str().unwrap().contains("no tool"));
        assert!(respond(request, true, false).unwrap()["result"]["isError"] == true);
        let list = respond(r#"{"id":1,"method":"tools/list"}"#, true, false).unwrap();
        assert!(list["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "factory_start"));
    }

    #[test]
    fn it_lists_its_tools_and_answers_a_call() {
        let answer = |line: &str| respond(line, false, false);
        let a = answer(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#).unwrap();
        assert_eq!(a["result"]["protocolVersion"], "2025-06-18");
        assert!(answer(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none(), "a notification is answered nothing");
        let names: Vec<_> = answer(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).unwrap()["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].clone()).collect();
        assert_eq!(names, ["recall", "conversation", "notes", "note", "models"]);
        let bad_agent = answer(r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"models","arguments":{"agent":"shop"}}}"#).unwrap();
        assert_eq!(bad_agent["result"]["isError"], true);
        assert!(bad_agent["result"]["content"][0]["text"].as_str().unwrap().contains("no agent shop"));
        let a = answer(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"recall","arguments":{"text":"  "}}}"#).unwrap();
        assert_eq!(a["result"]["isError"], true);
        assert_eq!(answer(r#"{"jsonrpc":"2.0","id":4,"method":"nope"}"#).unwrap()["error"]["code"], -32601);
        let t = |n: u64, kind: &str| crate::types::Turn { n, kind: kind.into(), text: format!("words {n}"), ..Default::default() };
        let turns: Vec<_> = (1..=100).map(|n| t(n, if n % 2 == 0 { "said" } else { "tool" })).collect();
        let read = around(&turns, 50);
        assert!(read.starts_with("[20] agent: words 20") && read.contains("[50] agent") && !read.contains("tool"));
    }
}
