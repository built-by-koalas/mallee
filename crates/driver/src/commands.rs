//! Each agent's own `/` commands (the ones built into it, and the skills and commands it finds
//! on disk) and its flags for what it may do without asking.

use std::fs;
use std::path::{Path, PathBuf};

/// Built-in commands each agent has, typed into it as they are.
// ponytail: a fixed list per agent; plugin and unknown commands still pass through when typed.
pub fn builtins(agent: &str) -> &'static [(&'static str, &'static str)] {
    match agent {
        "claude" => &[
            ("compact", "summarise the conversation to free context"),
            ("clear", "start a new conversation"),
            ("context", "what fills the context"),
            ("cost", "what this conversation cost"),
            ("usage", "plan usage"),
            ("review", "review a pull request"),
            ("init", "write a CLAUDE.md"),
            ("memory", "edit memory files"),
            ("mcp", "MCP servers"),
            ("agents", "subagents"),
            ("permissions", "tool permissions"),
            ("rewind", "go back to an earlier point"),
            ("todos", "the to-do list"),
            ("status", "version, model, account"),
            ("export", "export the conversation"),
            ("add-dir", "add a working folder"),
        ],
        "codex" => &[
            ("compact", "summarise the conversation to free context"),
            ("new", "start a new conversation"),
            ("diff", "show the git diff"),
            ("review", "review the changes"),
            ("status", "session, model, token use"),
            ("init", "write an AGENTS.md"),
            ("approvals", "what runs without asking"),
            ("mcp", "MCP tools"),
            ("mention", "mention a file"),
        ],
        "pi" => &[
            ("compact", "summarise the conversation to free context"),
            ("new", "start a new session"),
            ("tree", "the session tree"),
            ("fork", "fork the session"),
            ("session", "session info"),
            ("export", "export the session"),
            ("copy", "copy the last reply"),
            ("reload", "reload extensions, skills, prompts"),
        ],
        "opencode" => &[
            ("compact", "summarise the conversation to free context"),
            ("new", "start a new session"),
            ("undo", "undo the last message"),
            ("redo", "redo it"),
            ("share", "share the session"),
            ("export", "export the session"),
            ("details", "show tool details"),
        ],
        _ => &[],
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub name: String,
    pub about: String,
}

/// Where each agent finds skills (folders with a SKILL.md) and commands
/// (markdown files), user-wide then in the worktree.
fn places(agent: &str, root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let h = |p: &str| home.join(p);
    let r = |p: &str| root.join(p);
    match agent {
        "claude" => (
            vec![h(".claude/skills"), r(".claude/skills")],
            vec![h(".claude/commands"), r(".claude/commands")],
        ),
        "codex" => (
            vec![h(".codex/skills"), h(".agents/skills"), r(".codex/skills"), r(".agents/skills")],
            vec![h(".codex/prompts")],
        ),
        "pi" => (
            vec![h(".pi/agent/skills"), h(".agents/skills"), r(".pi/skills"), r(".agents/skills")],
            vec![h(".pi/agent/prompts"), r(".pi/prompts")],
        ),
        "opencode" => (
            vec![h(".config/opencode/skills"), h(".claude/skills"), h(".agents/skills"), r(".opencode/skills"), r(".agents/skills")],
            vec![h(".config/opencode/commands"), h(".config/opencode/command"), r(".opencode/commands")],
        ),
        _ => (vec![h(".agents/skills"), r(".agents/skills")], vec![]),
    }
}

/// Of a folder, and of a file: a project brings both, and can have a link in it that leads to a pipe or to one without end.
const ENTRIES: usize = 2000;
const START: u64 = 64 << 10;

/// The start of an ordinary file, wherever a link leads to it.
fn start_of(file: &Path) -> Option<String> {
    use std::io::Read;
    // (before too: to open a pipe waits for whoever writes into it)
    if !fs::metadata(file).ok()?.is_file() { return None; }
    let file = fs::File::open(file).ok()?;
    if !file.metadata().ok()?.is_file() { return None; }
    let mut start = Vec::new();
    file.take(START).read_to_end(&mut start).ok()?;
    Some(String::from_utf8_lossy(&start).into_owned())
}

/// The skills and commands an agent has here, by name, each once (this computer's files, also
/// when programs run on another machine).
pub fn skills(agent: &str, root: &Path) -> Vec<Skill> {
    let (skill_dirs, command_dirs) = places(agent, root);
    let mut out: Vec<Skill> = Vec::new();
    let mut add = |name: String, file: PathBuf| {
        if !name.starts_with('.') && !out.iter().any(|s| s.name == name) {
            let about = start_of(&file).map(|t| description(&t)).unwrap_or_default();
            out.push(Skill { name, about });
        }
    };
    for dir in skill_dirs {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten().take(ENTRIES) {
            let file = entry.path().join("SKILL.md");
            if file.is_file() {
                add(entry.file_name().to_string_lossy().into_owned(), file);
            }
        }
    }
    for dir in command_dirs {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten().take(ENTRIES) {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "md") {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                add(name, path);
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The `description:` of a markdown file's front matter, folded to one line.
pub fn description(text: &str) -> String {
    let Some(body) = text.strip_prefix("---\n") else { return String::new() };
    let front = body.split("\n---").next().unwrap_or("");
    let mut lines = front.lines();
    while let Some(line) = lines.next() {
        if let Some(rest) = line.strip_prefix("description:") {
            let rest = rest.trim();
            if !matches!(rest, ">" | ">-" | "|" | "|-" | "") {
                return rest.trim_matches(['"', '\'']).to_string();
            }
            let folded: Vec<&str> = lines.take_while(|l| l.starts_with(' ')).map(str::trim).collect();
            return folded.join(" ");
        }
    }
    String::new()
}

/// What an agent may do without asking, named the same for every agent, and each agent's own flags for it.
/// Nothing is the agent's default, which may be auto; `ask` is asking whatever that default is. A mode it has
/// no flag for is refused, not ignored.
pub const MODES: [&str; 4] = ["ask", "edits", "plan", "auto"];

pub fn modes(agent: &str) -> &'static [&'static str] {
    match agent {
        "claude" => &MODES,
        "codex" | "opencode" | "grok" => &["ask", "plan", "auto"],
        _ => &["ask", "plan"],
    }
}

pub fn mode_flags(agent: &str, mode: &str) -> Result<Vec<String>, String> {
    let f = |x: &[&str]| Ok(x.iter().map(|s| s.to_string()).collect());
    match (agent, mode) {
        (_, "") => Ok(Vec::new()),
        ("claude", "ask") => f(&["--permission-mode", "manual"]),
        ("grok", "ask") => f(&["--permission-mode", "default"]),
        // its config may leave approvals to a reviewer of its own, or its sandbox open
        ("codex", "ask") => f(&["-a", "on-request", "-s", "read-only", "-c", "approvals_reviewer=user"]),
        // auto is its own default
        ("agy", "ask") => f(&["--settings", r#"{"agentMode":"","toolPermission":"request-review"}"#]),
        // pi has no permissions: it never asks. opencode has no flag: see `with_mode`
        (_, "ask") => Ok(Vec::new()),
        ("claude", "edits") => f(&["--permission-mode", "acceptEdits"]),
        ("claude", "plan") => f(&["--permission-mode", "plan"]),
        ("claude", "auto") => f(&["--permission-mode", "auto"]),
        ("agy", "plan") => f(&["--mode", "plan"]),
        ("grok", "plan") => f(&["--permission-mode", "plan"]),
        // no flag for it: mallee starts opencode as its Plan agent, gives codex its task by /plan, asks pi for one
        ("opencode" | "codex" | "pi", "plan") => Ok(Vec::new()),
        ("codex", "auto") => f(&["--approve-for-me"]),
        ("opencode", "auto") => f(&["--auto"]),
        ("grok", "auto") => f(&["--always-approve"]),
        _ => Err(format!("{agent} has no {mode} mode (it has {})", modes(agent).join(", "))),
    }
}

/// opencode lets commands and edits go ahead unless told otherwise, and has no flag for it. This makes it ask
/// for what is allowed, also when it accepts on its own, and leaves what is denied so. Beside what its line has
/// set already (its model): it reads one config, and only on a server of its own.
fn opencode_asking(mut argv: Vec<String>) -> Vec<String> {
    const KEY: &str = "OPENCODE_CONFIG_CONTENT=";
    let at = argv.iter().position(|w| w.starts_with(KEY)).unwrap_or_else(|| { argv.splice(0..0, ["env".into(), format!("{KEY}{{}}")]); 1 });
    let mut config: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&argv[at][KEY.len()..]).unwrap_or_default();
    let deny = |what: &str| serde_json::json!({ "action": "experimental.tool.auto", "resource": what, "effect": "deny" });
    config.insert("policies".into(), serde_json::json!([deny("shell:*"), deny("edit:*")]));
    argv[at] = format!("{KEY}{}", serde_json::Value::Object(config));
    if !argv.iter().any(|w| w == "--standalone") { argv.push("--standalone".into()); }
    argv
}

/// An agent's command, in a mode.
pub fn with_mode(agent: &str, mode: &str, mut argv: Vec<String>) -> Result<Vec<String>, String> {
    argv.extend(mode_flags(agent, mode)?);
    Ok(if (agent, mode) == ("opencode", "ask") { opencode_asking(argv) } else { argv })
}

/// The command of an agent started again on its conversation, in the mode its screen showed (`live::modes`) and, for
/// opencode, whose screen doesn't say whether it asks, as it was `started`. One that asks where neither says.
pub fn in_shown_mode(agent: &str, shown: &str, started: &str, model: &str, mut argv: Vec<String>) -> Vec<String> {
    if agent == "opencode" {
        if shown == "plan" { argv = crate::agents::opencode_as(argv, model, "plan"); }
        if started == "ask" { return opencode_asking(argv); }
        if started == "auto" { argv.push("--auto".into()); }
        return argv;
    }
    let flags: &[&str] = match (agent, shown) {
        ("agy", "auto") => &["--mode", "auto"],
        ("agy", "accept edits") => &["--mode", "accept-edits"],
        ("grok", "auto-review") => &["--permission-mode", "auto"],
        ("grok", "always-approve") => &["--always-approve"],
        // its ask mode can't be started in: plan changes nothing either
        ("grok", "ask") => &["--permission-mode", "plan"],
        _ => {
            argv.extend(mode_flags(agent, if shown == "plan" { "plan" } else { "ask" }).unwrap_or_default());
            return argv;
        }
    };
    argv.extend(flags.iter().map(|f| f.to_string()));
    argv
}

/// What an agent may do, for another that takes its place or starts beside it: ask, plan, edits, auto (a check of its own
/// before the risky), "" where nothing holds it. By the mode its screen showed, and what it was `started` in where that
/// says nothing. Not known: ask.
pub fn may(agent: &str, shown: &str, started: &str) -> &'static str {
    match (agent, shown) {
        ("pi", _) | ("grok", "always-approve") => "",
        ("opencode", "build") if started != "ask" => "",
        (_, "plan") | ("grok", "ask") => "plan",
        (_, "auto") | ("grok", "auto-review") => "auto",
        (_, "accept edits") => "edits",
        ("codex", "") if started == "auto" => "auto",
        ("codex", "") if started == "plan" => "plan",
        _ => "ask",
    }
}

/// An agent's command where it may do no more than `may` says. One without that mode asks. pi can't be held: who starts it
/// so asks the person first. And what it was started in by that, for its pane: another start reads it there.
pub fn held_to(agent: &str, may: &'static str, model: &str, argv: Vec<String>) -> (Vec<String>, &'static str) {
    let shown = match (agent, may) {
        (_, "") | ("pi", _) => return (argv, ""),
        // it asks in Plan too, for Build is one key away
        ("opencode", "plan") => return (in_shown_mode(agent, "plan", "ask", model, argv), "ask"),
        ("grok", "auto") => "auto-review",
        ("agy", "auto") => "auto",
        ("agy", "edits") => "accept edits",
        _ => {
            let held = if agent == "claude" || (agent, may) == ("codex", "auto") || may == "plan" && matches!(agent, "agy" | "grok") { may } else { "ask" };
            return (with_mode(agent, held, argv.clone()).unwrap_or(argv), held);
        }
    };
    (in_shown_mode(agent, shown, "", model, argv), may)
}

/// The same for a helper of that agent, as `mallee sub start --mode` takes it; "" for none said.
pub fn helper_mode(agent: &str, may: &'static str) -> &'static str {
    match (agent, may) {
        // its own default, and no mode of `modes`
        (_, "") | ("agy", "auto") => "",
        // (grok's auto there approves all)
        ("grok", "auto") => "ask",
        _ if modes(agent).contains(&may) => may,
        _ => "ask",
    }
}

/// What an agent started in a mode asks the person, said to them before it starts.
pub fn asks(agent: &str, mode: &str) -> String {
    match (agent, mode) {
        ("pi", _) => "pi never asks: its commands and edits go ahead without you".into(),
        ("codex", _) => "codex asks you before edits, and before commands that write or use the network".into(),
        (_, "edits") => format!("{agent} asks you before commands your own rules do not allow. Its edits go ahead"),
        (_, "plan") => format!("{agent} asks you before commands your own rules do not allow, and edits nothing"),
        _ => format!("{agent} asks you before commands and edits your own rules do not allow"),
    }
}
