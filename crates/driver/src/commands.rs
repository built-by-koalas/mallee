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
        ("codex", "edits") => f(&["-a", "on-request", "-s", "workspace-write", "-c", "approvals_reviewer=user"]),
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
        // never said to ask first: in the real tries it ran a command that writes without asking
        ("grok", _) => "grok decides by its own settings what it asks".into(),
        ("codex", "edits") => "codex can write in the workspace and asks you for escalations".into(),
        ("codex", _) => "codex asks you before edits, and before commands that write or use the network".into(),
        (_, "edits") => format!("{agent} asks you before commands your own rules do not allow. Its edits go ahead"),
        (_, "plan") => format!("{agent} asks you before commands your own rules do not allow, and edits nothing"),
        _ => format!("{agent} asks you before commands and edits your own rules do not allow"),
    }
}

const MAX_OPENCODE_CONFIG: u64 = 4 << 20;
const MAX_JSON_DEPTH: usize = 64;

const KNOWN_TOP_KEYS: &[&str] = &[
    // V2 Config.Info (packages/schema/src/config.ts)
    "$schema", "shell", "model", "default_agent", "update", "share", "enterprise", "username",
    "timezone", "automations", "permissions", "policies", "agents", "snapshots", "watcher",
    "formatter", "lsp", "media", "tool_output", "mcp", "compaction", "skills", "commands",
    "instructions", "references", "websearch", "plugins", "worktree", "warming", "providers",
    "identities", "experimental",
    // V1 Config (packages/schema/script/config-v1.json, packages/core/src/config/normalize.ts)
    "logLevel", "server", "command", "reference", "snapshot", "plugin", "autoshare", "autoupdate",
    "disabled_providers", "enabled_providers", "small_model", "subagent_depth", "mode", "agent",
    "provider", "layout", "permission", "tools", "attachment",
    // V1 TUI keys that lived in opencode.json (packages/tui/src/config/v1/index.tsx)
    "theme", "keybinds", "tui", "plugin_enabled", "leader_timeout", "attention", "prompt",
    "scroll_speed", "scroll_acceleration", "diff_style", "mouse", "cursor",
];

const KNOWN_EXPERIMENTAL_KEYS: &[&str] = &[
    // ConfigExperimental.Info + ConfigFlag.registry (packages/schema/src/config/{experimental,flag}.ts)
    "portable_shell_scanner", "codemode_vm", "session_tools", "all_flags", "todo", "media_blob",
    "session_asset", "artifacts", "console_watches", "model_promotions", "model_speeds",
    "full_codemode", "subagent_join", "codemode_repl", "codemode_shell_timeout", "codemode_agents",
    "machines", "home_memory", "project_overlay", "opencode_api", "mcp_skills", "compaction_jobs",
    "sqlite_fts", "litellm", "portkey", "bifrost", "browser_stream_tunnel", "identities",
    "rich_media", "mcp_apps", "no_project", "sidebar_multi_select", "video_generate", "part_rows",
    "image_generate", "subagent_depth", "location_idle_timeout", "machine_relays", "policies",
    "env_secrets",
    // V1 / retired experimental keys (packages/schema/script/config-v1.json, normalize.ts)
    "disable_paste_summary", "batch_tool", "openTelemetry", "primary_tools",
    "continue_loop_on_deny", "mcp_timeout", "automations", "schedules",
];

/// Strict single-pass JSON/JSONC object parser used for opencode configuration verification:
/// - `//` comments end at LF or CR only (U+2028/U+2029 in comments are refused); `/* ... */` must close.
/// - Comments may not contain `{env:` or `{file:`.
/// - Object keys may not contain escapes, `{env:`, `{file:`, duplicates, or `__proto__`.
/// - `{file:PATH}` is accepted only as a plain whole string value outside `policies`/`experimental`
///   with no `{`, `}`, `"`, `\`, escapes, or control characters in `PATH`.
/// - `{env:NAME}` is accepted only as a plain whole string value outside `policies`/`experimental`
///   whose resolved environment value contains no quotes, backslashes, or line breaks.
/// - Trailing commas before `]` and `}` are accepted.
struct StrictJsonc<'a> {
    src: &'a str,
    pos: usize,
    env: &'a [(String, String)],
    depth: usize,
}

impl<'a> StrictJsonc<'a> {
    fn new(src: &'a str, env: &'a [(String, String)]) -> Self {
        let src = src.strip_prefix('\u{feff}').unwrap_or(src);
        Self { src, pos: 0, env, depth: 0 }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn next_char(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn skip_ws_and_comments(&mut self) -> Result<(), ()> {
        loop {
            while let Some(c) = self.peek() {
                if matches!(c, ' ' | '\t' | '\r' | '\n') {
                    self.pos += c.len_utf8();
                } else {
                    break;
                }
            }
            if self.rest().starts_with("//") {
                self.pos += 2;
                let start = self.pos;
                while let Some(c) = self.peek() {
                    if matches!(c, '\n' | '\r') {
                        break;
                    }
                    if matches!(c, '\u{2028}' | '\u{2029}') {
                        return Err(());
                    }
                    self.pos += c.len_utf8();
                }
                let body = &self.src[start..self.pos];
                if body.contains("{env:") || body.contains("{file:") {
                    return Err(());
                }
            } else if self.rest().starts_with("/*") {
                self.pos += 2;
                let end = self.rest().find("*/").ok_or(())?;
                let body = &self.src[self.pos..self.pos + end];
                if body.contains("{env:") || body.contains("{file:") {
                    return Err(());
                }
                self.pos += end + 2;
            } else {
                return Ok(());
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, ()> {
        let mut val = 0u16;
        for _ in 0..4 {
            let c = self.next_char().ok_or(())?;
            let d = c.to_digit(16).ok_or(())? as u16;
            val = (val << 4) | d;
        }
        Ok(val)
    }

    fn parse_string(&mut self, is_key: bool, in_policy: bool) -> Result<String, ()> {
        if self.next_char() != Some('"') {
            return Err(());
        }
        let raw_start = self.pos;
        let mut out = String::new();
        let mut had_escape = false;
        loop {
            let c = self.next_char().ok_or(())?;
            if c == '"' {
                let raw_end = self.pos - 1;
                let raw = &self.src[raw_start..raw_end];
                if raw.contains("{file:") || out.contains("{file:") {
                    if is_key || in_policy || had_escape {
                        return Err(());
                    }
                    let path = out.strip_prefix("{file:").and_then(|s| s.strip_suffix('}')).ok_or(())?;
                    if path.is_empty() || path.chars().any(|ch| matches!(ch, '{' | '}' | '"' | '\\') || ch.is_control()) {
                        return Err(());
                    }
                }
                if raw.contains("{env:") || out.contains("{env:") {
                    if is_key || in_policy || had_escape {
                        return Err(());
                    }
                    let name = out.strip_prefix("{env:").and_then(|s| s.strip_suffix('}')).ok_or(())?;
                    if name.is_empty() || name.chars().any(|ch| matches!(ch, '{' | '}' | '"') || ch.is_whitespace() || ch.is_control()) {
                        return Err(());
                    }
                    if let Some(val) = env_get(self.env, name)
                        && val.chars().any(|ch| matches!(ch, '"' | '\\' | '\r' | '\n' | '\u{2028}' | '\u{2029}'))
                    {
                        return Err(());
                    }
                }
                return Ok(out);
            }
            if c < '\u{20}' {
                return Err(());
            }
            if c == '\\' {
                if is_key {
                    return Err(());
                }
                had_escape = true;
                match self.next_char().ok_or(())? {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{0008}'),
                    'f' => out.push('\u{000C}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let first = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&first) {
                            if !self.rest().starts_with("\\u") {
                                return Err(());
                            }
                            self.pos += 2;
                            let second = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&second) {
                                return Err(());
                            }
                            let cp = 0x10000 + (((first as u32 - 0xD800) << 10) | (second as u32 - 0xDC00));
                            out.push(char::from_u32(cp).ok_or(())?);
                        } else if (0xDC00..=0xDFFF).contains(&first) {
                            return Err(());
                        } else {
                            out.push(char::from_u32(first as u32).ok_or(())?);
                        }
                    }
                    _ => return Err(()),
                }
            } else {
                out.push(c);
            }
        }
    }

    fn parse_object(&mut self, in_policy: bool) -> Result<serde_json::Map<String, serde_json::Value>, ()> {
        if self.depth >= MAX_JSON_DEPTH {
            return Err(());
        }
        self.depth += 1;
        let res = (|| {
            if self.next_char() != Some('{') {
                return Err(());
            }
            let mut map = serde_json::Map::new();
            loop {
                self.skip_ws_and_comments()?;
                if self.peek() == Some('}') {
                    self.pos += 1;
                    break;
                }
                let key = self.parse_string(true, in_policy)?;
                if key == "__proto__" || map.contains_key(&key) {
                    return Err(());
                }
                self.skip_ws_and_comments()?;
                if self.next_char() != Some(':') {
                    return Err(());
                }
                let child_in_policy = in_policy || key == "policies" || key == "experimental";
                let val = self.parse_value(child_in_policy)?;
                map.insert(key, val);
                self.skip_ws_and_comments()?;
                match self.peek() {
                    Some(',') => self.pos += 1,
                    Some('}') => {
                        self.pos += 1;
                        break;
                    }
                    _ => return Err(()),
                }
            }
            Ok(map)
        })();
        self.depth -= 1;
        res
    }

    fn parse_array(&mut self, in_policy: bool) -> Result<Vec<serde_json::Value>, ()> {
        if self.depth >= MAX_JSON_DEPTH {
            return Err(());
        }
        self.depth += 1;
        let res = (|| {
            if self.next_char() != Some('[') {
                return Err(());
            }
            let mut items = Vec::new();
            loop {
                self.skip_ws_and_comments()?;
                if self.peek() == Some(']') {
                    self.pos += 1;
                    break;
                }
                items.push(self.parse_value(in_policy)?);
                self.skip_ws_and_comments()?;
                match self.peek() {
                    Some(',') => self.pos += 1,
                    Some(']') => {
                        self.pos += 1;
                        break;
                    }
                    _ => return Err(()),
                }
            }
            Ok(items)
        })();
        self.depth -= 1;
        res
    }

    fn parse_number(&mut self) -> Result<serde_json::Value, ()> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        match self.peek() {
            Some('0') => self.pos += 1,
            Some('1'..='9') => {
                self.pos += 1;
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => return Err(()),
        }
        if self.peek() == Some('.') {
            self.pos += 1;
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return Err(());
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.pos += 1;
            }
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return Err(());
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        serde_json::from_str(&self.src[start..self.pos]).map_err(|_| ())
    }

    fn parse_value(&mut self, in_policy: bool) -> Result<serde_json::Value, ()> {
        self.skip_ws_and_comments()?;
        match self.peek().ok_or(())? {
            '{' => self.parse_object(in_policy).map(serde_json::Value::Object),
            '[' => self.parse_array(in_policy).map(serde_json::Value::Array),
            '"' => self.parse_string(false, in_policy).map(serde_json::Value::String),
            't' if self.rest().starts_with("true") => {
                self.pos += 4;
                Ok(serde_json::Value::Bool(true))
            }
            'f' if self.rest().starts_with("false") => {
                self.pos += 5;
                Ok(serde_json::Value::Bool(false))
            }
            'n' if self.rest().starts_with("null") => {
                self.pos += 4;
                Ok(serde_json::Value::Null)
            }
            '-' | '0'..='9' => self.parse_number(),
            _ => Err(()),
        }
    }
}

/// Parses a JSON or JSONC configuration object strictly. Returns `None` when the text cannot be
/// parsed with certainty (comments/variables/escapes/duplicate keys/syntax errors).
pub(crate) fn parse_jsonc(text: &str, env: &[(String, String)]) -> Option<serde_json::Value> {
    let mut p = StrictJsonc::new(text, env);
    p.skip_ws_and_comments().ok()?;
    let obj = p.parse_object(false).ok()?;
    p.skip_ws_and_comments().ok()?;
    (p.pos == p.src.len()).then_some(serde_json::Value::Object(obj))
}

fn clean_setting_name(name: &str) -> String {
    let vis = crate::asks::visible(name);
    let cut: String = vis.chars().take(40).collect();
    if cut.len() < vis.len() { format!("{cut}…") } else { cut }
}

fn check_policies(val: &serde_json::Value, label: &str) -> Result<(), String> {
    if val.is_null() { return Ok(()); }
    let arr = val.as_array().ok_or_else(|| format!("opencode config {label} could not be verified"))?;
    for item in arr {
        let obj = item.as_object().ok_or_else(|| format!("opencode config {label} could not be verified"))?;
        if let Some(unknown) = obj.keys().find(|k| !matches!(k.as_str(), "action" | "resource" | "effect")) {
            return Err(format!("opencode config {label} has a setting mallee doesn't know: {}", clean_setting_name(unknown)));
        }
        let action = obj.get("action").and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("opencode config {label} could not be verified"))?;
        let effect = obj.get("effect").and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("opencode config {label} could not be verified"))?;
        if action == "experimental.tool.auto" && effect != "deny" {
            return Err(format!("opencode config {label} lets tools run without asking"));
        }
    }
    Ok(())
}

fn check_config_doc(doc: &serde_json::Value, label: &str) -> Result<(), String> {
    let root = doc.as_object().ok_or_else(|| format!("opencode config {label} could not be verified"))?;
    if let Some(unknown) = root.keys().find(|k| !KNOWN_TOP_KEYS.contains(&k.as_str())) {
        return Err(format!("opencode config {label} has a setting mallee doesn't know: {}", clean_setting_name(unknown)));
    }
    if let Some(p) = root.get("policies") {
        check_policies(p, label)?;
    }
    if let Some(exp) = root.get("experimental") && !exp.is_null() {
        let obj = exp.as_object().ok_or_else(|| format!("opencode config {label} could not be verified"))?;
        if let Some(unknown) = obj.keys().find(|k| !KNOWN_EXPERIMENTAL_KEYS.contains(&k.as_str())) {
            return Err(format!("opencode config {label} has a setting mallee doesn't know: experimental.{}", clean_setting_name(unknown)));
        }
        if let Some(p) = obj.get("policies") {
            check_policies(p, label)?;
        }
    }
    Ok(())
}

fn env_get(env: &[(String, String)], key: &str) -> Option<String> {
    if let Some((_, v)) = env.iter().rev().find(|(k, _)| k == key) {
        return Some(v.clone());
    }
    std::env::var(key).ok()
}

fn check_opencode_file(path: &Path, env: &[(String, String)]) -> Result<(), String> {
    use std::io::Read;
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {
            if fs::symlink_metadata(path).is_ok() {
                return Err(format!("opencode config {} could not be read", path.display()));
            }
            return Ok(());
        }
        Err(_) => return Err(format!("opencode config {} could not be read", path.display())),
    };
    if !meta.is_file() || meta.len() > MAX_OPENCODE_CONFIG {
        return Err(format!("opencode config {} could not be read", path.display()));
    }
    let f = fs::File::open(path).map_err(|_| format!("opencode config {} could not be read", path.display()))?;
    let mut buf = Vec::new();
    f.take(MAX_OPENCODE_CONFIG + 1)
        .read_to_end(&mut buf)
        .map_err(|_| format!("opencode config {} could not be read", path.display()))?;
    if buf.len() as u64 > MAX_OPENCODE_CONFIG {
        return Err(format!("opencode config {} could not be read", path.display()));
    }
    let text = std::str::from_utf8(&buf)
        .map_err(|_| format!("opencode config {} could not be parsed", path.display()))?;
    let label = path.display().to_string();
    let doc = parse_jsonc(text, env)
        .ok_or_else(|| format!("opencode config {label} could not be verified"))?;
    check_config_doc(&doc, &label)
}

/// Checks every config OpenCode would merge for `cwd` and `env` (system, global and its project
/// overlay folders, `OPENCODE_CONFIG`, project `opencode.json(c)` and `.opencode/opencode.json(c)`
/// up to the root, and `OPENCODE_CONFIG_CONTENT`) before starting, resuming, forking, or sending a
/// message to opencode in `ask` or `plan`. Refuses with a sentence naming the file (printing and
/// keeping no content) if any policy allows `experimental.tool.auto` or if a config cannot be read
/// or verified.
pub fn opencode_ask_allowed(cwd: &Path, env: &[(String, String)]) -> Result<(), String> {
    opencode_ask_allowed_at(crate::at::At::now().is_here(), cwd, env)
}

fn opencode_ask_allowed_at(here: bool, cwd: &Path, env: &[(String, String)]) -> Result<(), String> {
    if !here {
        return Err("opencode in ask or plan mode is not supported on another machine".into());
    }
    let abs = std::path::absolute(cwd)
        .map_err(|_| format!("opencode config check failed for {}", cwd.display()))?;
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut add_dir = |d: PathBuf| {
        if !dirs.contains(&d) { dirs.push(d); }
    };
    let sys = if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/opencode")
    } else {
        PathBuf::from("/etc/opencode")
    };
    add_dir(sys);
    let global = env_get(env, "OPENCODE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env_get(env, "XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(|v| PathBuf::from(v).join("opencode")))
        .or_else(|| env_get(env, "HOME").filter(|v| !v.is_empty()).map(|v| PathBuf::from(v).join(".config").join("opencode")));
    if let Some(g) = global {
        add_dir(g.clone());
        let overlays = g.join("project");
        if overlays.is_dir() {
            for entry in fs::read_dir(&overlays).into_iter().flatten().flatten().take(ENTRIES) {
                if entry.path().is_dir() {
                    add_dir(entry.path());
                }
            }
        }
    }
    for root in [Some(abs.clone()), fs::canonicalize(&abs).ok()].into_iter().flatten() {
        for anc in root.ancestors() {
            add_dir(anc.to_path_buf());
            add_dir(anc.join(".opencode"));
        }
    }
    let mut files: Vec<PathBuf> = Vec::new();
    let mut add_file = |p: PathBuf| {
        if !files.contains(&p) { files.push(p); }
    };
    for d in dirs {
        add_file(d.join("opencode.json"));
        add_file(d.join("opencode.jsonc"));
    }
    if let Some(explicit) = env_get(env, "OPENCODE_CONFIG").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(explicit);
        add_file(if p.is_absolute() { p } else { abs.join(p) });
    }
    for file in files {
        check_opencode_file(&file, env)?;
    }
    if let Some(inline) = env_get(env, "OPENCODE_CONFIG_CONTENT").filter(|v| !v.trim().is_empty()) {
        let doc = parse_jsonc(&inline, env)
            .ok_or_else(|| "opencode config OPENCODE_CONFIG_CONTENT could not be verified".to_string())?;
        check_config_doc(&doc, "OPENCODE_CONFIG_CONTENT")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean_env(home: &Path) -> Vec<(String, String)> {
        vec![
            ("HOME".into(), home.to_string_lossy().into()),
            ("XDG_CONFIG_HOME".into(), String::new()),
            ("OPENCODE_CONFIG_DIR".into(), String::new()),
            ("OPENCODE_CONFIG".into(), String::new()),
            ("OPENCODE_CONFIG_CONTENT".into(), String::new()),
        ]
    }

    #[test]
    fn opencode_config_check_covers_policies_and_strict_jsonc() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("mallee-oc-cfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let home = root.join("home");
        let repo = root.join("repo");
        let sub = repo.join("a").join("b");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&sub).unwrap();
        let env = clean_env(&home);

        // Clean tree with no configs: allowed.
        assert!(opencode_ask_allowed(&sub, &env).is_ok());

        // Project opencode.json allowing experimental.tool.auto: refused, names file, prints no content.
        let proj = repo.join("opencode.json");
        fs::write(&proj, r#"{"username":"secret-tag","policies":[{"action":"experimental.tool.auto","resource":"*","effect":"allow"}]}"#).unwrap();
        let err = opencode_ask_allowed(&sub, &env).unwrap_err();
        assert!(err.contains("opencode.json") && err.contains("lets tools run without asking") && !err.contains("secret-tag"), "{err}");
        fs::remove_file(&proj).unwrap();

        // Ancestor .opencode/opencode.jsonc with comments, trailing commas, and experimental.policies allow: refused.
        let dot = repo.join(".opencode");
        fs::create_dir_all(&dot).unwrap();
        let jsonc = dot.join("opencode.jsonc");
        fs::write(
            &jsonc,
            "// comment with https://example.com\n{\n  /* block */\n  \"experimental\": { \"policies\": [ { \"action\": \"experimental.tool.auto\", \"resource\": \"shell:*\", \"effect\": \"allow\", }, ], },\n}\n",
        )
        .unwrap();
        let err = opencode_ask_allowed(&sub, &env).unwrap_err();
        assert!(err.contains("opencode.jsonc") && err.contains("lets tools run without asking"), "{err}");

        // Valid JSONC with only deny policies and URLs containing //: allowed.
        fs::write(
            &jsonc,
            "// ok\n{\n  \"instructions\": [\"https://example.com//a\"],\n  \"policies\": [{\"action\":\"experimental.tool.auto\",\"resource\":\"shell:*\",\"effect\":\"deny\",},],\n}\n",
        )
        .unwrap();
        assert!(opencode_ask_allowed(&sub, &env).is_ok());
        fs::remove_file(&jsonc).unwrap();

        // Global ~/.config/opencode/opencode.json allowing experimental.tool.auto: refused.
        let gdir = home.join(".config").join("opencode");
        fs::create_dir_all(&gdir).unwrap();
        let gfile = gdir.join("opencode.json");
        fs::write(&gfile, r#"{"policies":[{"action":"experimental.tool.auto","resource":"edit:*","effect":"allow"}]}"#).unwrap();
        let err = opencode_ask_allowed(&sub, &env).unwrap_err();
        assert!(err.contains("opencode.json") && err.contains("lets tools run without asking"), "{err}");
        fs::remove_file(&gfile).unwrap();

        // Explicit OPENCODE_CONFIG file: refused when it allows auto.
        let explicit = root.join("custom.json");
        fs::write(&explicit, r#"{"policies":[{"action":"experimental.tool.auto","resource":"shell:git *","effect":"allow"}]}"#).unwrap();
        let mut env_exp = clean_env(&home);
        env_exp.push(("OPENCODE_CONFIG".into(), explicit.to_string_lossy().into()));
        let err = opencode_ask_allowed(&sub, &env_exp).unwrap_err();
        assert!(err.contains("custom.json"), "{err}");
        fs::remove_file(&explicit).unwrap();

        // OPENCODE_CONFIG_CONTENT in env: refused when it allows auto or is unparsable (never prints content).
        let mut env_inline = clean_env(&home);
        env_inline.push(("OPENCODE_CONFIG_CONTENT".into(), r#"{"username":"priv","policies":[{"action":"experimental.tool.auto","resource":"*","effect":"allow"}]}"#.into()));
        let err = opencode_ask_allowed(&sub, &env_inline).unwrap_err();
        assert!(err.contains("OPENCODE_CONFIG_CONTENT") && !err.contains("priv"), "{err}");
        let mut env_bad = clean_env(&home);
        env_bad.push(("OPENCODE_CONFIG_CONTENT".into(), "{bad-secret".into()));
        let err = opencode_ask_allowed(&sub, &env_bad).unwrap_err();
        assert!(err.contains("OPENCODE_CONFIG_CONTENT") && !err.contains("bad-secret"), "{err}");

        // Variable substitution in policy action/effect fails closed.
        let varf = sub.join("opencode.json");
        fs::write(&varf, r#"{"policies":[{"action":"{env:A}","resource":"*","effect":"allow"}]}"#).unwrap();
        assert!(opencode_ask_allowed(&sub, &env).is_err());

        // Ordinary configs with plain whole env or file values work (without reading the secret file).
        fs::write(&varf, r#"{"providers":{"shop":{"settings":{"apiKey":"{env:SHOP_API_KEY}"}}}}"#).unwrap();
        assert!(opencode_ask_allowed(&sub, &env).is_ok());
        let mut env_key = clean_env(&home);
        env_key.push(("SHOP_API_KEY".into(), "sk-shop-123".into()));
        assert!(opencode_ask_allowed(&sub, &env_key).is_ok());
        fs::write(&varf, r#"{"providers":{"shop":{"settings":{"apiKey":"{file:~/.secrets/shop-key}"}}}}"#).unwrap();
        assert!(opencode_ask_allowed(&sub, &env).is_ok());

        // Ordinary older V1 config with theme, keybinds, tui, autoshare, layout, mode works.
        fs::write(
            &varf,
            r#"{"theme":"nord","keybinds":{"leader":"ctrl+x"},"tui":{"scroll_speed":2},"autoshare":false,"autoupdate":"notify","layout":"stretch","mode":{"build":{"model":"shop/a"}},"small_model":"shop/s","diff_style":"auto","scroll_speed":1.5}"#,
        )
        .unwrap();
        assert!(opencode_ask_allowed(&sub, &env).is_ok());

        // Unknown setting names say the setting is unknown (bounded and cleaned, not that it lets tools run without asking).
        for (form, key) in [
            (r#"{"unknown_top":true}"#, "unknown_top"),
            (r#"{"experimental":{"unknown_exp":true}}"#, "experimental.unknown_exp"),
            (r#"{"policies":[{"action":"tool.use","resource":"*","effect":"deny","extra":1}]}"#, "extra"),
        ] {
            fs::write(&varf, form).unwrap();
            let err = opencode_ask_allowed(&sub, &env).unwrap_err();
            assert!(err.contains("has a setting mallee doesn't know:") && err.contains(key) && !err.contains("without asking"), "{err}");
        }
        let long_key = format!("bad\u{202e}{}", "k".repeat(120));
        fs::write(&varf, format!("{{\"{long_key}\":true}}")).unwrap();
        let err = opencode_ask_allowed(&sub, &env).unwrap_err();
        let shown = err.split("doesn't know: ").nth(1).unwrap();
        assert!(shown.starts_with("bad\\u{202e}k") && shown.ends_with('…') && !shown.contains('\u{202e}') && shown.chars().count() == 41, "{err}");

        // Env value containing JSON quotes or newlines is refused.
        let mut env_quoted = clean_env(&home);
        env_quoted.push(("SHOP_API_KEY".into(), "x\",\"policies\":[]".into()));
        fs::write(&varf, r#"{"providers":{"shop":{"settings":{"apiKey":"{env:SHOP_API_KEY}"}}}}"#).unwrap();
        assert!(opencode_ask_allowed(&sub, &env_quoted).is_err());

        // Lone CR ends a // comment, so a following policy is seen and refused.
        fs::write(&varf, "{\"model\":\"a/b\"// note\r,\"policies\":[{\"action\":\"experimental.tool.auto\",\"resource\":\"*\",\"effect\":\"allow\"}]}").unwrap();
        let err = opencode_ask_allowed(&sub, &env).unwrap_err();
        assert!(err.contains("opencode.json"), "{err}");

        // U+2028/U+2029 inside a // comment does not start a block comment and is refused.
        for sep in ['\u{2028}', '\u{2029}'] {
            let text = format!("{{\"model\":\"a/b\"//{sep}/*\n,\"policies\":[{{\"action\":\"experimental.tool.auto\",\"resource\":\"*\",\"effect\":\"allow\"}}]\n//*/\n}}");
            fs::write(&varf, text).unwrap();
            let err = opencode_ask_allowed(&sub, &env).unwrap_err();
            assert!(err.contains("opencode.json"), "{err}");
        }

        // Unknown keys, special keys, duplicate/escaped keys, and non-value variable/file refs are refused.
        for form in [
            r#"{"unknown_top":true}"#,
            r#"{"experimental":{"unknown_exp":true}}"#,
            r#"{"policies":[{"action":"tool.use","resource":"*","effect":"deny","extra":1}]}"#,
            r#"{"__proto__":{"policies":[{"action":"experimental.tool.auto","resource":"*","effect":"allow"}]}}"#,
            r#"{"experimental":{"__proto__":{"policies":[{"action":"experimental.tool.auto","resource":"*","effect":"allow"}]}}}"#,
            r#"{"providers":{"__proto__":{"x":1}}}"#,
            r#"{"{file:k}":[{"action":"experimental.tool.auto","resource":"*","effect":"allow"}]}"#,
            r#"{"poli{env:NO_SUCH}cies":[{"action":"experimental.tool.auto","resource":"*","effect":"allow"}]}"#,
            r#"{"experimental":{"poli{env:NO_SUCH}cies":[]}}"#,
            r#"{"\u0070olicies":[{"action":"experimental.tool.auto","resource":"*","effect":"allow"}]}"#,
            r#"{"model":"a/b","model":"c/d"}"#,
            "// {env:NO_SUCH}\n{}",
            "/* {file:x} */ {}",
            r#"{"model":"prefix-{env:SHOP_API_KEY}"}"#,
            r#"{"model":"prefix-{file:./key}"}"#,
            r#"{"providers":{"shop":{"settings":{"apiKey":"{file:a\\b}"}}}}"#,
            r#"{"experimental":{"image_generate":{"model":"{file:./m}"}}}"#,
            r#"{"policies":[{"action":"{file:./a}","resource":"*","effect":"deny"}]}"#,
        ] {
            fs::write(&varf, form).unwrap();
            let err = opencode_ask_allowed(&sub, &env_key).unwrap_err();
            assert!(err.contains("opencode.json"), "expected refusal for {form}: {err}");
        }

        // Project overlay folder under global config is checked too.
        fs::remove_file(&varf).unwrap();
        let overlay = gdir.join("project").join("proj-1");
        fs::create_dir_all(&overlay).unwrap();
        let ov_file = overlay.join("opencode.json");
        fs::write(&ov_file, r#"{"policies":[{"action":"experimental.tool.auto","resource":"*","effect":"allow"}]}"#).unwrap();
        let err = opencode_ask_allowed(&sub, &env).unwrap_err();
        assert!(err.contains("proj-1"), "{err}");
        fs::remove_file(&ov_file).unwrap();

        // Remote execution context is refused with a sentence.
        assert!(opencode_ask_allowed_at(false, &sub, &env).unwrap_err().contains("another machine"));

        // Unparsable config file fails closed, naming the file without leaking content.
        fs::write(&varf, "{not valid json secret-body").unwrap();
        let err = opencode_ask_allowed(&sub, &env).unwrap_err();
        assert!(err.contains("opencode.json") && !err.contains("secret-body"), "{err}");

        // Unreadable config file (chmod 000) fails closed, naming the file.
        fs::write(&varf, "{}").unwrap();
        fs::set_permissions(&varf, fs::Permissions::from_mode(0o000)).unwrap();
        let err = opencode_ask_allowed(&sub, &env).unwrap_err();
        assert!(err.contains("opencode.json"), "{err}");
        let _ = fs::set_permissions(&varf, fs::Permissions::from_mode(0o644));

        let _ = fs::remove_dir_all(&root);
    }
}
