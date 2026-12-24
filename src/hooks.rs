//! mallee's own hooks: each agent says on its own tmux
//! pane what it is doing, as the pane option @mallee_state (busy, asks, done,
//! failed), and mallee reads it there, with one tmux call.
//!
//! `mallee hooks on` puts them into each agent this machine has: claude's and
//! codex's hooks (the same JSON), an opencode plugin, a pi extension.
//! `mallee hooks off` takes out exactly what it wrote: hook commands marked
//! #mallee, and files whose first line says mallee wrote them.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

const MARK: &str = "#mallee";
const FILE_MARK: &str = "// mallee-state: written by `mallee hooks on`";

/// claude's hook events, and the state each says.
const CLAUDE: &[(&str, &str)] = &[
    ("UserPromptSubmit", "busy"),
    ("PostToolUse", "busy"),
    ("PermissionRequest", "asks"),
    ("Stop", "done"),
    ("StopFailure", "failed"),
    // /compact says no UserPromptSubmit and no Stop: at work from PreCompact, done at PostCompact
    ("PreCompact", "compacting"),
    ("PostCompact", "compacted"),
    ("SessionStart", "start:claude"),
    ("SessionEnd", "end:claude"),
];
/// codex's: claude's format, its own events (SubagentStop is not the end).
const CODEX: &[(&str, &str)] = &[
    ("UserPromptSubmit", "busy"),
    ("PreToolUse", "busy"),
    ("PostToolUse", "busy"),
    ("PermissionRequest", "asks"),
    ("Stop", "done"),
    // ponytail: codex says no SessionEnd, so a pane adopted for it stays labelled until another agent starts there
    ("SessionStart", "start:codex"),
];

const SKILL: &str = r#"---
name: mallee-sub
description: Start other coding agents (claude, codex, agy, grok, opencode, pi) as your subagents and work with them, through mallee's `mallee sub` command. Use it, and not a subagent or task tool of your own, whenever another agent or model is named ("have codex review this", "use a claude subagent", "ask grok", "agy on neon") — your own tool only runs your own models, without their tools. Also for a second opinion, or independent parts of a task run side by side.
---
<!-- mallee-sub: written by `mallee hooks on`; `mallee hooks off` takes it out. -->

# Subagents through mallee

When the person names an agent (claude, codex, agy, grok, opencode, pi) for a subagent, it is one of
these, started with `mallee sub`: a subagent or task tool of your own is not that agent.

You run inside mallee, which can start any installed agent as your **sub**: its own pane, its own
conversation, in your folder. The person sees each sub (⌃S in mallee), can open its chat, and can
answer what it asks. Drive subs from your shell:

```
mallee sub start <agent> [--name <name>] [--model m] [--effort e] [--new] [--worktree <branch>] "<task>"   # prints its name, e.g. save-tests
mallee sub wait [<name>…] [--timeout s]    # blocks until each replies, or one asks (back at once); prints what it said
mallee sub ask <name> "<more>"              # its next turn; it remembers the conversation
mallee sub answer <name> --ask <id> <n | words>   # answer what it asks (an option's number, or words; 1 3 ticks several); the id comes with the question
mallee sub start claude,codex --name save "<task>"   # compare save-claude and save-codex
mallee sub rename <name> <new-name>
mallee sub pass <from> <to> "<note>"      # one sub's last reply to another as its next turn
mallee sub board [add "<task>" | give <n> <name> | take [n] | done <n> "<what it came to>"]   # shared tasks
mallee thread search <words> | show <id> | fork <id> [--agent a] "<task>"   # past conversations, every agent's
mallee sub read <name>  ·  mallee sub list  ·  mallee sub stop <name>
```

For heavy builds, `mallee queue -- <command> [args…]` waits its turn across the repository’s worktrees.
Use `mallee queue list` to see running and waiting commands.
Use `mallee storage` to inspect disk usage and `mallee queue --build <profile> -- cargo build` for managed output.

Pick claude, codex, agy, grok, opencode or pi. Use the exact live name from any checkout.
`--name save-tests` starts fresh. Otherwise the branch or task supplies the name on a new sub.
Every command also accepts the pane ID (e.g. s124) from `mallee sub list --all --json`.
Use the ID for delayed commands because a rename or stop releases the name.
After a harness switch or model restart, the name stays. Check the list for the new pane ID.
`mallee sub` talks to mallee's tmux: where your shell is sandboxed, run it outside the sandbox (ask for
that if you must) from the first call.

## How to work with them

- **Several parts: use the board.** `mallee sub board add` each part, then `mallee sub board give <n> <name>`
  to a sub; it is told the task and to run `mallee sub board done <n> "<one line>"` when it ends. Given a
  board task yourself, as a sub, do mark it done that way. The person sees the board beside the chat.
- **When a sub asks.** mallee says whether it is about its task or a permission. About its task: answer it
  yourself (`mallee sub answer <name> --ask <id> …`, the id printed with the question) when what the person asked settles it, and say so; else ask them. A
  permission (run a command, trust a folder, an edit): the person's to give, unless they said to allow it.
  A yes to its plan, and anything an agent of a factory run asks: the person's alone, in mallee's Inbox. The command refuses it.
- **Threads are the memory of this repository:** every agent's past conversations here. Before redoing
  work or asking the person what was decided, `mallee thread search <words>` and `mallee thread show <id>
  --last 20`. To carry one on, in any agent, `mallee thread fork <id>` (it stays as it was).
- **Memory:** what mallee's memory holds you were given at your start. When the person settles something
  that should outlast this conversation (a convention, a decision, where a thing is), keep it:
  `mallee memory add "<one sentence>"`. Never keep secrets there.
- **A second opinion:** `mallee sub start claude,codex "<same task>"`, then compare. **A chain:**
  `mallee sub pass` hands one sub's result to the next (tests written, then reviewed).

- **Write the task whole.** A sub knows nothing of your conversation: say the goal, the files, what
  to change or not change, and what to report back (e.g. "file:line and a one-line fix; change nothing").
- **Subs share your folder.** Give two subs different files, or read-only work (reviews, research,
  plans), so they do not edit over each other or you. Only when the person asks for it, or the edits
  would clash: `--worktree <branch>` starts the sub in a worktree of its own, on a new branch from
  here; `mallee sub stop` takes the worktree away if it left nothing there, else says how to merge it.
- **Reuse.** `start` gives the task to an idle sub of that agent (its conversation goes on); `--new`
  starts a fresh one. Stop subs you are done with.
- **Waiting.** Short work: `mallee sub wait <name>` (it returns after 540 s at most; your shell tool
  may stop sooner, so pass `--timeout`). Long work: start it and end your turn: mallee tells you what
  each sub came to, in a message starting `[mallee]`, once you are at rest.
- **Questions.** When `wait` says a sub asks (a permission, a folder to trust, a choice), answer it
  with `mallee sub answer <name> --ask <id> …` if it is yours to answer; if it is the person's call, say so and end your turn.
- **Check what comes back** before you rely on it: a sub can be wrong. Say which sub did what.
"#;

const OPENCODE: &str = r#"// mallee-state: written by `mallee hooks on`; `mallee hooks off` takes it out.
// Says on opencode's own tmux pane what it does, as @mallee_state, for mallee to
// read: busy while it works, asks while it waits on you, done or failed after.
// Subagent sessions are left out, as they would say the root's state wrong.
import { execFile, execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";

const pane = process.env.TMUX_PANE;
const children = new Set();
// mallee's memory for the folder opencode works in (mallee memory context), read once
let memory;
const remembered = (cwd) => {
  if (memory === undefined) {
    try { memory = execFileSync("mallee", ["memory", "context"], { cwd, timeout: 3000, encoding: "utf8" }); } catch { memory = ""; }
  }
  return memory;
};
const hc = process.env.MALLEE_MUX === "hc" ? process.env.HC_TERMINAL_ID : undefined;
const say = (state) => {
  const prompt = state === "asks" ? randomUUID() : "";
  if (hc) { try { execFile("hc", ["label", hc, `mallee_state=${state}`, `mallee_permission=${prompt}`], { timeout: 3000 }, () => {}); } catch {} return; }
  if (!pane) return;
  const args = state ? ["set-option", "-p", "-t", pane, "@mallee_state", state] : ["set-option", "-p", "-u", "-t", pane, "@mallee_state"];
  if (prompt) args.unshift("set-option", "-p", "-t", pane, "@mallee_permission", prompt, ";");
  try { execFile("tmux", args, { timeout: 3000 }, () => {}); } catch {}
};
// the session it is in, so mallee knows the pane's conversation for certain
const session = (id) => {
  if (!id) return;
  try {
    if (hc) execFile("hc", ["label", hc, "mallee_session=" + id], { timeout: 3000 }, () => {});
    else if (pane) execFile("tmux", ["set-option", "-p", "-t", pane, "@mallee_session", id], { timeout: 3000 }, () => {});
  } catch {}
};

export const MalleeStatePlugin = async ({ directory } = {}) => {
  // the system prompt of each request has mallee's memory, in mallee's pane or not
  const remember = { "experimental.chat.system.transform": async (_input, output) => { const m = remembered(directory); if (m && Array.isArray(output?.system)) output.system.push(m); } };
  if (!pane && !hc) return remember;
  return {
    ...remember,
    "chat.message": async ({ sessionID }) => { if (!children.has(sessionID)) { session(sessionID); say("busy"); } },
    event: async ({ event }) => {
      const p = event?.properties ?? {};
      if (p.info?.id && p.info.parentID) children.add(p.info.id);
      const asking = event?.type === "permission.asked" || event?.type === "question.asked";
      if (children.has(p.sessionID) && !asking) return;
      switch (event?.type) {
        case "tui.session.select":
          session(p.sessionID);
          break;
        case "session.status": {
          const kind = typeof p.status === "string" ? p.status : p.status?.type;
          if (kind === "idle") say("done");
          else if (kind) say("busy");
          break;
        }
        case "tool.execute.before":
        case "permission.replied":
        case "question.replied":
          say("busy");
          break;
        case "permission.asked":
        case "question.asked":
          say("asks");
          break;
        case "session.idle":
          say("done");
          break;
        case "session.error":
          say("failed");
          break;
      }
    },
  };
};

// opencode 2 loads a plugin's default definition: mallee's memory goes in as an instruction of each
// session as its first prompt comes. (Its state, in 2, mallee reads from its screen.)
export default {
  id: "mallee-state",
  server: MalleeStatePlugin,
  setup: async (ctx) => {
    const noop = async () => {};
    if (typeof ctx?.session?.hook !== "function" || typeof ctx.session.instructions?.entry?.put !== "function") return noop;
    const given = new Set();
    const hooked = await ctx.session.hook("prompt", async ({ sessionID }) => {
      if (!sessionID || given.has(sessionID)) return;
      given.add(sessionID);
      const m = remembered(ctx.location?.directory);
      if (m) {
        try { await ctx.session.instructions.entry.put({ sessionID, key: "mallee-memory", value: m }); } catch {}
      }
    });
    return async () => { try { await hooked?.dispose?.(); } catch {} };
  },
};
"#;

/// opencode 2 loads a plugin folder's tui.js in each window, where its pane and what it shows are known: the server
/// its windows share knows neither. opencode 1 reads only the files beside it, and says its session by itself.
const OPENCODE_WINDOW: &str = r#"// mallee-state: written by `mallee hooks on`; `mallee hooks off` takes it out.
// Says on this opencode window's tmux pane which session it shows, as @mallee_session, and takes it off on its
// start page (/new): all mallee knows of the pane's conversation. A subagent's session looked at is its root's
// still. One this window has not read yet is not known: a wrong one is worse than none. That it is on its start
// page is said as @mallee_start, this process's id: it shows no session at all. One started with --session stands
// there for a moment on its way: not said before a session was shown.
import { execFile } from "node:child_process";

const pane = process.env.TMUX_PANE;
const hc = process.env.MALLEE_MUX === "hc" ? process.env.HC_TERMINAL_ID : undefined;
const label = (name, value) => ["set-option", "-p", ...(value ? ["-t", pane, name, value] : ["-u", "-t", pane, name])];
const say = (id, start) => new Promise((done, fail) => {
  const [cmd, ...args] = hc ? ["hc", "label", hc, "mallee_session=" + id, "mallee_start=" + start]
    : ["tmux", ...label("@mallee_session", id), ";", ...label("@mallee_start", start)];
  execFile(cmd, args, { timeout: 3000 }, (e) => e ? fail(e) : done());
});

export default {
  id: "mallee-window",
  setup: async (ctx) => {
    if ((!pane && !hc) || typeof ctx?.ui?.router?.current !== "function") return;
    let said, saying = false, opening = process.argv.some((a) => /^(-s|--session)/.test(a));
    const look = async () => {
      if (saying) return;
      saying = true;
      try {
        const at = ctx.ui.router.current();
        if (at?.type !== "session" && at?.type !== "home") return;
        const get = (id) => ctx.data?.session?.get?.(id);
        let shown = at.type === "session" ? get(at.sessionID) : undefined;
        while (shown?.parentID) shown = get(shown.parentID);
        const id = shown?.id ?? "";
        if (id) opening = false;
        const start = at.type === "home" && !opening ? String(process.pid) : "";
        // said once tmux has it: one that failed is said again at the next look
        if (id + " " + start !== said) { await say(id, start); said = id + " " + start; }
      } catch {} finally { saying = false; }
    };
    look();
    const every = setInterval(look, 250);
    every.unref?.();
    return () => clearInterval(every);
  },
};
"#;

const PI: &str = r#"// mallee-state: written by `mallee hooks on`; `mallee hooks off` takes it out.
// Says on pi's own tmux pane what it does, as @mallee_state, for mallee to read:
// busy from agent_start, asks while a dialog waits on you in a run, done once
// pi has settled (agent_settled, or agent_end on a pi without it).
// And how full its context is, as pi counts it, in @mallee_context: two numbers,
// the tokens in it and how many it can hold. Nothing else, and only on the pane.
import { execFile, execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";

interface Pi { on(event: string, handler: (event: any, ctx: any) => unknown): unknown }

// mallee's memory here (mallee memory context), read once, added to the system prompt of each run
let memory: string | undefined;
const remembered = (): string => {
  if (memory === undefined) {
    try { memory = execFileSync("mallee", ["memory", "context"], { timeout: 3000, encoding: "utf8" }); } catch { memory = ""; }
  }
  return memory;
};

const pane = process.env.TMUX_PANE;
const hc = process.env.MALLEE_MUX === "hc" ? process.env.HC_TERMINAL_ID : undefined;
const say = (state: string) => {
  const prompt = state === "asks" ? randomUUID() : "";
  if (hc) { try { execFile("hc", ["label", hc, `mallee_state=${state}`, `mallee_permission=${prompt}`], { timeout: 3000 }, () => {}); } catch {} return; }
  if (!pane) return;
  const args = state ? ["set-option", "-p", "-t", pane, "@mallee_state", state] : ["set-option", "-p", "-u", "-t", pane, "@mallee_state"];
  if (prompt) args.unshift("set-option", "-p", "-t", pane, "@mallee_permission", prompt, ";");
  try { execFile("tmux", args, { timeout: 3000 }, () => {}); } catch {}
};

export default function (pi: Pi): void {
  let full = "";
  const tell = (now: string) => {
    const [cmd, args] = hc ? ["hc", ["label", hc, "mallee_context=" + now]] : ["tmux", ["set-option", "-p", "-t", pane ?? "", "@mallee_context", now]];
    if (!hc && !pane) return;
    full = now;
    // (one that didn't arrive is said again at the next turn)
    try { execFile(cmd as string, args as string[], { timeout: 3000 }, (e) => { if (e) full = ""; }); } catch {}
  };
  const fill = (ctx: any) => {
    let now = "";
    // (0: pi doesn't know, as after it summed up what was said, until its next reply)
    try { const u = ctx?.getContextUsage?.(); if (u) now = `${Math.round(u.tokens ?? 0)} ${Math.round(u.contextWindow)}`; } catch {}
    if (now && now !== full) tell(now);
  };
  // (not turn_end: a pi with a handler for that one ends its turns another way)
  for (const event of ["session_start", "turn_start", "agent_end", "agent_settled", "session_compact", "session_tree", "model_select"]) pi.on(event, (_, ctx) => fill(ctx));
  let running = false;
  let settles = false;
  let ending: ReturnType<typeof setTimeout> | undefined;
  // pi fires this on startup, new, resume and fork, before the transcript exists.
  pi.on("session_start", (_, ctx: { sessionManager: { getSessionId(): string } }) => {
    const id = ctx.sessionManager.getSessionId();
    if (!id) return;
    try {
      if (hc) execFileSync("hc", ["label", hc, "mallee_session=" + id], { timeout: 3000 });
      else if (pane) execFileSync("tmux", ["set-option", "-p", "-t", pane, "@mallee_session", id], { timeout: 3000 });
    } catch {}
  });
  pi.on("agent_start", () => { clearTimeout(ending); running = true; say("busy"); });
  pi.on("agent_end", () => {
    if (settles) return;
    clearTimeout(ending);
    ending = setTimeout(() => { running = false; say("done"); }, 1500);
    (ending as any).unref?.();
  });
  pi.on("agent_settled", () => { settles = true; running = false; say("done"); });
  pi.on("ui_prompt_start", () => { if (running) say("asks"); });
  pi.on("ui_prompt_end", () => { if (running) say("busy"); });
  // (what the next program in this pane would be taken to hold goes with pi, not with a session it leaves for another)
  pi.on("session_shutdown", (event) => { say(""); if (event?.reason === "quit") tell(""); });
  pi.on("before_agent_start", (event) => {
    const m = remembered();
    if (m) return { systemPrompt: `${event.systemPrompt}\n\n${m}` };
  });
}
"#;

/// A hook's command: the state on its pane, and the session it is in (the hook's JSON says it, on
/// stdin), so mallee knows the pane's conversation for certain, beside others of the same agent.
fn command(state: &str) -> String {
    // k KEY VALUE labels the terminal the agent runs in, "" taking it off: tmux's pane, hc's
    // terminal, as mallee started it (MALLEE_MUX=hc)
    const K: &str = r#"k(){ if [ "$MALLEE_MUX" = hc ]; then hc label "$HC_TERMINAL_ID" "mallee_$1=$2"; elif [ -n "$2" ]; then tmux set-option -p -t "$TMUX_PANE" "@mallee_$1" "$2"; else tmux set-option -p -u -t "$TMUX_PANE" "@mallee_$1"; fi; }"#;
    const IN: &str = r#"{ [ -n "$TMUX_PANE" ] || [ "$MALLEE_MUX" = hc ]; }"#;
    let session = r#"s=$(tr -d '\n' | sed -n 's/.*"session_id" *: *"\([^"]*\)".*/\1/p'); [ -n "$s" ] && k session "$s""#;
    // only a compact you asked for ("trigger":"manual") is work of its own. One claude begins itself leaves the state as it
    // is: mid-turn it says busy already, and at rest no Stop would follow
    if let Some(st) = match state { "compacting" => Some("busy"), "compacted" => Some("done"), _ => None } {
        let set = format!(r#"case "$(tr -d '\n' | sed -n 's/.*"trigger" *: *"\([^"]*\)".*/\1/p')" in manual) k state {st};; esac"#);
        return format!("{K}; {IN} && {{ {set}; }} >/dev/null 2>&1; true {MARK}");
    }
    // started by hand in a tmux pane (not by mallee, which says MALLEE_MUX): mallee adopts it, as its own
    let adopt = |agent: &str, off: &str| format!(r#"{{ [ -z "$MALLEE_MUX" ] && [ -n "$TMUX_PANE" ] && command -v mallee >/dev/null && mallee adopt {agent}{off}; }} >/dev/null 2>&1"#);
    // at its start, besides: what mallee's memory holds here, which the agent takes in (claude, codex)
    if let Some(agent) = state.strip_prefix("start:") {
        // (a start after a compact is no new one: the state stays)
        let fresh = r#"j=$(tr -d '\n'); case "$(printf %s "$j" | sed -n 's/.*"source" *: *"\([^"]*\)".*/\1/p')" in compact) ;; *) k state "";; esac"#;
        return format!("{}; {K}; {IN} && {{ {fresh}; printf %s \"$j\" | {{ {session}; }}; }} >/dev/null 2>&1; command -v mallee >/dev/null 2>&1 && mallee memory context 2>/dev/null; true {MARK}", adopt(agent, ""));
    }
    if let Some(agent) = state.strip_prefix("end:") {
        return format!("{K}; {IN} && {{ k state \"\"; {session}; }} >/dev/null 2>&1; {}; true {MARK}", adopt(agent, " --off"));
    }
    let permission = if state == "asks" { r#"k permission "$$-$(date +%s)"; "# } else { "" };
    format!("{K}; {IN} && {{ {permission}k state \"{state}\"; {session}; }} >/dev/null 2>&1; true {MARK}")
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

fn ours(hook: &Value) -> bool {
    hook["type"] == "command" && hook["command"].as_str().is_some_and(|c| c.split_whitespace().next_back() == Some(MARK))
}

fn valid(settings: &Value, events: &[(&str, &str)]) -> Result<(), String> {
    if !settings.is_object() { return Err("expected a settings object".into()); }
    let Some(hooks) = settings.get("hooks") else { return Ok(()) };
    if !hooks.is_object() { return Err("expected a hooks object".into()); }
    for (event, _) in events {
        if hooks.get(event).is_some_and(|v| !v.is_array()) {
            return Err(format!("expected a list at hooks.{event}"));
        }
    }
    Ok(())
}

/// Only the marked command belongs to Mallee. A matcher may also contain a user's hooks.
pub fn apply(mut settings: Value, events: &[(&str, &str)], on: bool) -> Value {
    if valid(&settings, events).is_err() || (!on && settings.get("hooks").is_none()) {
        return settings;
    }
    let hooks = settings.as_object_mut().unwrap().entry("hooks").or_insert_with(|| json!({})).as_object_mut().unwrap();
    hooks.retain(|_, list| {
        let Some(entries) = list.as_array_mut() else { return true };
        if entries.is_empty() { return true; }
        entries.retain_mut(|entry| {
            let Some(commands) = entry.get_mut("hooks").and_then(Value::as_array_mut) else { return true };
            if commands.is_empty() { return true; }
            commands.retain(|h| !ours(h));
            !commands.is_empty()
        });
        !entries.is_empty()
    });
    if on {
        for (event, state) in events {
            let mut entry = json!({ "hooks": [{ "type": "command", "command": command(state) }] });
            if event.ends_with("ToolUse") { entry["matcher"] = json!("*"); }
            hooks.entry(event.to_string()).or_insert_with(|| json!([])).as_array_mut().unwrap().push(entry);
        }
    }
    settings
}

fn ours_in(settings: &Value) -> Vec<(&str, Option<&str>, &str)> {
    let mut out = Vec::new();
    for (event, list) in settings["hooks"].as_object().into_iter().flatten() {
        for entry in list.as_array().into_iter().flatten() {
            for hook in entry["hooks"].as_array().into_iter().flatten().filter(|h| ours(h)) {
                out.push((event.as_str(), entry["matcher"].as_str(), hook["command"].as_str().unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn current(settings: &Value, events: &[(&str, &str)]) -> bool {
    let mut want: Vec<_> = events.iter().map(|&(e, s)| (e, e.ends_with("ToolUse").then_some("*"), command(s))).collect();
    want.sort();
    ours_in(settings).into_iter().eq(want.iter().map(|(e, matcher, cmd)| (*e, *matcher, cmd.as_str())))
}

fn installed(settings: &Value) -> bool {
    !ours_in(settings).is_empty()
}

/// One agent's place for mallee's hooks.
enum Place {
    /// a JSON file of hooks, for these events
    Json(PathBuf, &'static [(&'static str, &'static str)]),
    /// a file mallee writes whole
    File(PathBuf, &'static str),
}

/// Each agent this machine has, and where its hooks go.
fn places() -> Vec<(&'static str, Place)> {
    places_in(&home(), true)
}

fn places_in(h: &Path, use_env: bool) -> Vec<(&'static str, Place)> {
    if !h.is_absolute() { return Vec::new(); }
    let dir = |var: &str, default: &str| {
        if use_env { std::env::var_os(var).map(PathBuf::from) } else { None }.unwrap_or_else(|| h.join(default))
    };
    let claude = dir("CLAUDE_CONFIG_DIR", ".claude");
    let codex = dir("CODEX_HOME", ".codex");
    let opencode = dir("XDG_CONFIG_HOME", ".config").join("opencode");
    let pi = dir("PI_CODING_AGENT_DIR", ".pi/agent");
    let mut out = Vec::new();
    if claude.is_dir() {
        out.push(("claude", Place::Json(claude.join("settings.json"), CLAUDE)));
    }
    if codex.is_dir() {
        out.push(("codex", Place::Json(codex.join("hooks.json"), CODEX)));
    }
    if opencode.is_dir() {
        out.push(("opencode", Place::File(opencode.join("plugins/mallee-state.js"), OPENCODE)));
        out.push(("opencode windows", Place::File(opencode.join("plugins/mallee-window/tui.js"), OPENCODE_WINDOW)));
    }
    if pi.is_dir() {
        out.push(("pi", Place::File(pi.join("extensions/mallee-state.ts"), PI)));
    }
    // the mallee-sub skill, where each agent reads its skills: claude's own, agy's (~/.gemini), grok's,
    // and ~/.agents/skills (codex, pi, opencode)
    for (who, dir) in [("claude's skill", claude.join("skills")), ("agy's skill", h.join(".gemini/skills")), ("grok's skill", h.join(".grok/skills")), ("the agents' skill", h.join(".agents/skills"))] {
        if dir.is_dir() {
            out.push((who, Place::File(dir.join("mallee-sub/SKILL.md"), SKILL)));
        }
    }
    out.retain(|(_, place)| place.path().is_absolute());
    out
}

pub(crate) fn has_memory_hook(agent: &str) -> bool {
    has_memory_hook_in(agent, &home(), true)
}

#[cfg(test)]
pub(crate) fn has_memory_hook_in_home(agent: &str, h: &Path) -> bool {
    has_memory_hook_in(agent, h, false)
}

fn has_memory_hook_in(agent: &str, h: &Path, use_env: bool) -> bool {
    if !matches!(agent, "claude" | "opencode") { return false; }
    places_in(h, use_env).into_iter().find(|(who, _)| *who == agent).is_some_and(|(_, place)| {
        matches!(read(place.path()).ok().flatten().as_deref().map(|t| place.inspect(Some(t))), Some(Ok(State::Current | State::Outdated)))
    })
}

fn read(path: &Path) -> Result<Option<String>, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
        Ok(m) if m.is_symlink() => return Err("linked file, edit its target directly".into()),
        Ok(m) if !m.is_file() => return Err("expected a regular file".into()),
        _ => {}
    }
    fs::read_to_string(path).map(Some).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State { Current, Outdated, Missing, Blocked }

impl State {
    pub fn label(self) -> &'static str {
        match self { Self::Current => "current", Self::Outdated => "outdated", Self::Missing => "missing", Self::Blocked => "blocked" }
    }
}

impl Place {
    fn path(&self) -> &Path {
        match self { Self::Json(path, _) | Self::File(path, _) => path }
    }

    fn display(&self) -> String {
        let path = self.path();
        path.strip_prefix(home()).map(|rest| Path::new("~").join(rest)).unwrap_or_else(|_| path.into()).display().to_string()
    }

    // Inspect the same bytes for status, dry runs and changes. Never infer "missing" from a read failure.
    fn inspect(&self, text: Option<&str>) -> Result<State, String> {
        let Some(text) = text else { return Ok(State::Missing) };
        match self {
            Self::Json(_, events) => {
                let json: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
                valid(&json, events)?;
                Ok(if current(&json, events) { State::Current } else if installed(&json) { State::Outdated } else { State::Missing })
            }
            Self::File(_, expected) => {
                if text == *expected { return Ok(State::Current); }
                let owned = if *expected == SKILL {
                    text.starts_with("---\nname: mallee-sub\n") && text.split_once("\n---\n")
                        .is_some_and(|(_, body)| body.starts_with("<!-- mallee-sub: written by `mallee hooks on`"))
                } else {
                    text.starts_with(FILE_MARK)
                };
                if owned { Ok(State::Outdated) } else { Err("existing file belongs to someone else".into()) }
            }
        }
    }

    fn set(&self, on: bool, dry: bool) -> Result<bool, String> {
        let path = self.path();
        let old = read(path)?;
        let state = self.inspect(old.as_deref())?;
        let wanted = if on { State::Current } else { State::Missing };
        if state == wanted { return Ok(false); }
        if dry { return Ok(true); }
        let new = match self {
            Self::Json(_, events) => {
                let settings = serde_json::from_str(old.as_deref().unwrap_or("{}")).map_err(|e| e.to_string())?;
                Some(serde_json::to_string_pretty(&apply(settings, events, on)).map_err(|e| e.to_string())? + "\n")
            }
            Self::File(_, expected) => on.then(|| expected.to_string()),
        };
        replace(path, old.as_deref(), new.as_deref())?;
        if new.is_none() && (path.ends_with("mallee-sub/SKILL.md") || path.ends_with("mallee-window/tui.js")) {
            let _ = path.parent().map(fs::remove_dir);
        }
        Ok(true)
    }
}

// Keep the first backup private and never truncate a live settings file.
fn replace(path: &Path, old: Option<&str>, new: Option<&str>) -> Result<(), String> {
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stage = |text: &str| -> std::io::Result<tempfile::NamedTempFile> {
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(text.as_bytes())?;
        Ok(tmp)
    };
    if let Some(old) = old && new.is_some() {
        let backup = PathBuf::from(format!("{}.mallee-backup", path.display()));
        if !backup.try_exists().map_err(|e| e.to_string())? {
            stage(old).and_then(|tmp| tmp.persist_noclobber(backup).map_err(|e| e.error))
                .map_err(|e| format!("could not back up settings: {e}"))?;
        }
    }
    let staged = new.map(stage).transpose().map_err(|e| e.to_string())?;
    if read(path)?.as_deref() != old { return Err("file changed during update, retry".into()); }
    if let Some(staged) = staged {
        if old.is_some() {
            staged.as_file().set_permissions(fs::metadata(path).map_err(|e| e.to_string())?.permissions()).map_err(|e| e.to_string())?;
            staged.persist(path).map_err(|e| e.error.to_string())?;
        } else {
            staged.persist_noclobber(path).map_err(|e| e.error.to_string())?;
        }
    } else {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(serde::Serialize)]
pub struct Entry {
    pub agent: &'static str,
    pub path: String,
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
}

#[derive(serde::Serialize)]
pub struct Status {
    pub auto_install: bool,
    pub entries: Vec<Entry>,
}

pub fn status() -> Status {
    let entries = places().into_iter().map(|(agent, place)| {
        let result = read(place.path()).and_then(|text| place.inspect(text.as_deref()));
        Entry { agent, path: place.display(), state: result.as_ref().copied().unwrap_or(State::Blocked), issue: result.err() }
    }).collect();
    Status { auto_install: auto_install(), entries }
}

fn auto_install() -> bool {
    fs::symlink_metadata(crate::config_file("hooks-off")).is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

fn lock() -> Result<fs::File, String> {
    let off = crate::config_file("hooks-off");
    if !off.is_absolute() { return Err("Set an absolute HOME or XDG_CONFIG_HOME for hooks".into()); }
    let dir = off.parent().unwrap();
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock = fs::File::open(dir).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "Mallee settings are being updated. Try again.".to_string())?;
    Ok(lock)
}

/// Keep a broken integration from preventing other agents from reporting state.
pub fn ensure() -> Result<Vec<&'static str>, String> {
    if !auto_install() { return Ok(Vec::new()); }
    let _lock = lock()?;
    if !auto_install() { return Ok(Vec::new()); }
    let mut put = Vec::new();
    let mut errors = Vec::new();
    for (agent, place) in places() {
        match place.set(true, false) {
            Ok(true) => put.push(agent),
            Err(e) => errors.push(format!("{}: {e}", place.display())),
            _ => {}
        }
    }
    if errors.is_empty() { Ok(put) } else { Err(errors.join("\n")) }
}

const HELP: &str = "mallee hooks [status] [--json]\nmallee hooks on|off [--dry-run]";

pub fn run(args: &[String]) -> Result<String, String> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let (on, dry) = match args.as_slice() {
        ["--help" | "-h"] => return Ok(HELP.into()),
        [] | ["status"] => {
            let status = status();
            let mut lines = vec![format!("Automatic hook installation is {}", if status.auto_install { "on" } else { "off" })];
            if status.entries.is_empty() { lines.push("No supported agent configuration found".into()); }
            for e in status.entries {
                let note = e.issue.map(|s| format!(" · {s}")).unwrap_or_default();
                lines.push(format!("  {:<17} {:<9} {}{note}", e.agent, e.state.label(), e.path));
            }
            return Ok(lines.join("\n"));
        }
        ["--json"] | ["status", "--json"] | ["--json", "status"] =>
            return serde_json::to_string(&status()).map_err(|e| e.to_string()),
        [verb @ ("on" | "off")] => (*verb == "on", false),
        [verb @ ("on" | "off"), "--dry-run"] | ["--dry-run", verb @ ("on" | "off")] => (*verb == "on", true),
        _ => return Err(HELP.into()),
    };
    let _lock = (!dry).then(lock).transpose()?;
    if !dry {
        let off = crate::config_file("hooks-off");
        if on {
            if !auto_install() { fs::remove_file(&off).map_err(|e| format!("{}: {e}", off.display()))?; }
        } else if auto_install() {
            fs::File::create_new(&off).and_then(|mut f| f.write_all(b"Run mallee hooks on to resume automatic installation.\n"))
                .map_err(|e| format!("{}: {e}", off.display()))?;
        }
    }
    let mut lines = Vec::new();
    let mut blocked = false;
    for (agent, place) in places() {
        let change = match place.set(on, dry) {
            Ok(false) => "unchanged".into(),
            Ok(true) if dry => if on { "would install".into() } else { "would remove".into() },
            Ok(true) => if on { "installed".into() } else { "removed".into() },
            Err(e) => { blocked = true; format!("blocked · {e}") }
        };
        lines.push(format!("  {agent:<17} {change}  {}", place.display()));
    }
    if !dry {
        lines.push(if on { "Automatic installation on. Restart affected agents to reload hooks." } else { "Automatic installation off. Run mallee hooks on to enable it." }.into());
    }
    let report = lines.join("\n");
    if blocked { Err(report) } else { Ok(report) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_skills_front_matter_is_yaml_agents_read() {
        // a plain YAML value cannot hold ": ": pi warns of the skill at every start, and may skip it
        let front = SKILL.split("---").nth(1).unwrap();
        for line in front.lines().filter(|l| !l.is_empty()) {
            let (_, value) = line.split_once(": ").unwrap();
            assert!(!value.contains(": ") && !value.ends_with(':'), "{line}");
        }
    }

    use super::*;

    #[test]
    fn on_adds_its_own_and_off_takes_out_only_its_own() {
        let theirs = json!({"model": "opus", "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "other-tool signal . done"}]}]}});
        let on = apply(theirs.clone(), CLAUDE, true);
        assert!(installed(&on));
        assert_eq!(on["hooks"]["Stop"].as_array().unwrap().len(), 2, "theirs kept beside ours");
        assert_eq!(on["model"], "opus");
        assert_eq!(apply(on.clone(), CLAUDE, true), on, "on twice is on once");
        let off = apply(on, CLAUDE, false);
        assert_eq!(off, theirs);
        assert!(!installed(&off));
    }

    #[test]
    fn preserves_other_commands_and_empty_groups_during_an_upgrade() {
        let theirs = json!({"hooks": {"Stop": [{"matcher":"build","hooks":[
            {"type":"command","command":"notify"}, {"type":"prompt","prompt":"done"}
        ]}], "Custom": [], "Other": [{"hooks":[]}]}});
        let mut mixed = theirs.clone();
        mixed["hooks"]["Stop"][0]["hooks"].as_array_mut().unwrap()
            .push(json!({"type":"command","command":"old signal #mallee"}));
        let updated = apply(mixed, CLAUDE, true);
        assert!(current(&updated, CLAUDE));
        assert_eq!(apply(updated, CLAUDE, false), theirs);
        for bad in [json!([]), json!({"hooks":null}), json!({"hooks":{"Stop":42}})] {
            assert_eq!(apply(bad.clone(), CLAUDE, true), bad);
        }
    }

    #[test]
    fn refuses_unreadable_settings_links_and_stale_edits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let place = Place::Json(file.clone(), CLAUDE);
        fs::write(&file, [0xff]).unwrap();
        assert!(place.set(true, false).is_err());
        assert_eq!(fs::read(&file).unwrap(), [0xff]);
        fs::write(&file, "{}").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(Place::Json(link, CLAUDE).set(true, false).is_err());
        assert!(replace(&file, Some("stale"), None).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{}");
        assert!(place.set(true, false).unwrap());
        assert_eq!(fs::read_to_string(dir.path().join("settings.json.mallee-backup")).unwrap(), "{}");
        assert!(!place.set(true, false).unwrap());
        assert!(place.set(false, false).unwrap());
    }

    #[test]
    fn each_hook_labels_the_terminal_its_agent_runs_in() {
        // the hook run by sh, with a tmux and an hc that write down what they were asked
        let dir = std::env::temp_dir().join(format!("mallee-hooks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for bin in ["tmux", "hc", "mallee"] {
            let f = dir.join(bin);
            std::fs::write(&f, format!("#!/bin/sh\necho {bin} \"$@\" >> {}/said\n", dir.display())).unwrap();
            std::process::Command::new("chmod").args(["+x", &f.to_string_lossy()]).status().unwrap();
        }
        // A hook outside a pane can exit without reading stdin.
        let input = dir.join("input");
        std::fs::write(&input, br#"{"session_id": "abc", "trigger": "manual"}"#).unwrap();
        let said = |state: &str, env: &[(&str, &str)]| {
            let _ = std::fs::remove_file(dir.join("said"));
            let mut sh = std::process::Command::new("sh");
            sh.args(["-c", &command(state)]).env_clear().env("PATH", format!("{}:/usr/bin:/bin", dir.display())).envs(env.iter().copied()).stdin(std::fs::File::open(&input).unwrap()).stdout(std::process::Stdio::null());
            assert!(sh.status().unwrap().success());
            std::fs::read_to_string(dir.join("said")).unwrap_or_default()
        };
        assert_eq!(said("busy", &[("TMUX_PANE", "%9")]), "tmux set-option -p -t %9 @mallee_state busy\ntmux set-option -p -t %9 @mallee_session abc\n");
        let permission = || said("asks", &[("TMUX_PANE", "%9")]);
        let first = permission();
        assert!(first.starts_with("tmux set-option -p -t %9 @mallee_permission "));
        assert_ne!(first, permission());
        assert_eq!(said("", &[("TMUX_PANE", "%9")]), "tmux set-option -p -u -t %9 @mallee_state\ntmux set-option -p -t %9 @mallee_session abc\n");
        assert_eq!(said("compacted", &[("TMUX_PANE", "%9")]), "tmux set-option -p -t %9 @mallee_state done\n");
        assert_eq!(said("busy", &[("MALLEE_MUX", "hc"), ("HC_TERMINAL_ID", "t5f"), ("TMUX_PANE", "%9")]), "hc label t5f mallee_state=busy\nhc label t5f mallee_session=abc\n");
        // started by hand in a tmux pane: mallee adopts it at its start and lets go at its end; mallee's own it leaves
        assert!(said("start:claude", &[("TMUX_PANE", "%9")]).starts_with("mallee adopt claude\n"));
        assert!(said("end:claude", &[("TMUX_PANE", "%9")]).ends_with("mallee adopt claude --off\n"));
        assert!(!said("start:claude", &[("TMUX_PANE", "%9"), ("MALLEE_MUX", "tmux")]).contains("adopt"));
        // an agent in no terminal of mallee's says nothing
        assert_eq!(said("busy", &[("HC_TERMINAL_ID", "t5f")]), "");
        // claude compacting by itself changes no state, at rest or at work; `/compact` is work, then done
        assert_eq!(said("compacting", &[("TMUX_PANE", "%9")]), "tmux set-option -p -t %9 @mallee_state busy\n");
        std::fs::write(&input, br#"{"session_id": "abc", "trigger": "auto", "source": "compact"}"#).unwrap();
        for state in ["compacting", "compacted"] { assert_eq!(said(state, &[("TMUX_PANE", "%9")]), "", "{state}"); }
        let after = said("start:claude", &[("TMUX_PANE", "%9"), ("MALLEE_MUX", "tmux")]);
        assert!(!after.contains("@mallee_state") && after.contains("@mallee_session abc"), "{after}");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(current(&apply(json!({}), CLAUDE, true), CLAUDE) && !current(&json!({}), CLAUDE));
        assert!(OPENCODE.starts_with(FILE_MARK) && OPENCODE_WINDOW.starts_with(FILE_MARK) && PI.starts_with(FILE_MARK));
        // the skill opens with its frontmatter, and says mallee wrote it, so mallee hooks off takes it out
        assert!(SKILL.starts_with("---\nname: mallee-sub\n") && SKILL.contains("written by `mallee hooks on`"));
    }
}
