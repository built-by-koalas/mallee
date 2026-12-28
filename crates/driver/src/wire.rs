//! An agent driven as data, not by its screen: the verbs and types every dialect stands behind, and
//! the holder that owns its process. One **stream folder is one process life** (resume takes a fresh
//! one): `wire` names the dialect, `in.jsonl` is what it is told (followed from its first line),
//! `out.jsonl` what it says, `err.log`, `pid`. A process group of its own outlives mallee.
//!
//!   wire/claude.rs  claude's stream-json (headless.rs)
//!   wire/acp.rs     Agent Client Protocol v1: grok, opencode, agy
//!   wire/codex.rs   codex's app server
//!
//! All an agent sends is another's text: it is `clean`ed and bounded here or in its dialect. Nothing
//! is allowed without the person: an answer goes to one open request, once; what is unknown is refused.

mod acp;
pub use acp::model_and_effort;
mod claude;
pub mod codex;

use std::io::{BufRead, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::{Asks, quote};

/// What an agent is started with.
#[derive(Debug, Clone, Default)]
pub struct Start {
    pub dir: PathBuf,
    pub cwd: PathBuf,
    pub agent: String,
    /// "" where not named
    pub model: String,
    pub effort: String,
    /// Codex's session-specific speed. None keeps the profile default.
    pub fast: Option<bool>,
    /// SSH destination and worktree for a Codex server held over stdio.
    pub remote: Option<(String, String)>,
    /// mallee's mode word (ask, edits, auto, plan); "" the agent's own
    pub mode: String,
    /// its first turn; "" none
    pub task: String,
    pub images: Vec<Image>,
    /// a session of its own to take up, by the agent's id
    pub resume: Option<String>,
    /// with `resume`: a new session from it
    pub fork: bool,
    /// standing words beside the task (memory)
    pub rules: String,
    pub env: Vec<(String, String)>,
    /// claude: its line as `agents::argv` made it; the others make their own
    pub argv: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub mime: String,
    /// base64
    pub data: String,
}

/// What its dialect and this agent can do; a verb it can't do is an `Err` that says so.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Can {
    pub resume: bool,
    pub fork: bool,
    pub images: bool,
    /// model, effort or mode changed while it runs
    pub settings: bool,
    /// its own terminal beside this one on the same session (else: closed first)
    pub both: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Working,
    /// for the person
    Waiting,
    Resting,
    /// why, in words
    Failed(String),
}

/// A request open for the person: `asks` as every screen shows one, `id` for `answer`.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub id: String,
    pub asks: Asks,
    /// takes words of one's own
    pub custom: bool,
    /// a plan to approve: only the person says yes
    pub plan: bool,
    /// a permission, not a question
    pub permission: bool,
    /// the command a permission would run, all of it, as the agent sent it for THIS request (what a screen hides spelled
    /// out, as in `asks.text`). Only to be drawn: `asks` is what is judged and answered. None where it asks for no command.
    pub command: Option<String>,
    /// the folder it would run in and why it is asked, filled by a wire's own code and only to be drawn beside
    /// `command`: `asks` says what it says as before. None where the protocol tells neither.
    pub folder: Option<String>,
    pub reason: Option<String>,
    /// `asks.text` already says `folder`, from the request's own field: a card need not say it a second time
    pub folder_said: bool,
    /// the id of the tool call asked about, as its `Event::Step` carries it
    pub call: Option<String>,
    /// all of it, where `asks.text` has only the start: to be opened and read
    pub whole: Option<String>,
    /// Every option that grants permission. There may be several of the same kind.
    pub grants: Vec<usize>,
    /// among `asks.options`: once, never, and for good (only where the agent offers it)
    pub once: Option<usize>,
    pub deny: Option<usize>,
    pub always: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Model,
    Effort,
    Mode,
    Other,
}

/// Something of the session to choose (`set`).
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub current: String,
    pub choices: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub value: String,
    pub name: String,
    pub about: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Status {
    #[default]
    Pending,
    Running,
    Done,
    Failed,
    Declined,
}

/// One thing it said or did, in order (`events`). Its thread as kept is still read from its
/// transcript; this is what is live.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// what it was told: a turn began
    You(String),
    /// added to the reply being written
    Words(String),
    /// one message ended, but another can follow in the same turn
    MessageEnd,
    Thought(String),
    /// a tool: the latest with an `id` stands; an empty title or list of edit targets keeps the earlier one
    Step { id: String, title: String, detail: String, files: Option<Vec<String>>, status: Status },
    /// new targets for a file call already in progress, never a call on its own
    Patch { id: String, files: Vec<String> },
    /// the whole plan, replacing the last
    Plan(Vec<(String, Status)>),
    /// the context's fill, and the session's cost where told
    Usage { used: u64, size: u64, cost_usd: Option<f64> },
    /// a plan limit (codex): how much is used, and when it starts again (unix seconds)
    Limit { name: String, used_pct: f64, resets_at: Option<i64> },
    Settings(Vec<Setting>),
    /// The agent reported a mode in its stream. An unknown one clears the display.
    Mode(String),
    Notice(String),
    /// the turn ended; `failed` says why when it did not end well
    Ended { failed: Option<String> },
}

/// Why an answer didn't go.
#[derive(Debug, PartialEq)]
pub enum Unanswered {
    /// the request is closed: its turn ended or was stopped, its agent died, or it was answered
    Gone,
    /// what it asks reads differently from what was shown
    Changed,
    Refused(String),
}

impl std::fmt::Display for Unanswered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Unanswered::Gone => "It no longer waits",
            Unanswered::Changed => "The question changed. Check the new choices before answering.",
            Unanswered::Refused(why) => why,
        })
    }
}

impl From<String> for Unanswered {
    fn from(why: String) -> Self { Unanswered::Refused(why) }
}

impl From<&str> for Unanswered {
    fn from(why: &str) -> Self { Unanswered::Refused(why.into()) }
}

/// What became of words `tell` did not see taken (seen taken: `Ok`). Given again by itself only after `NotSent`.
#[derive(Debug)]
pub enum Untold {
    NotSent(String),
    /// they went, and whether the agent has them is not known
    NotKnown(String),
}

impl Untold {
    pub fn why(self) -> String {
        match self { Untold::NotSent(why) | Untold::NotKnown(why) => why }
    }
}

impl From<String> for Untold {
    fn from(why: String) -> Self { Untold::NotSent(why) }
}

impl From<&str> for Untold {
    fn from(why: &str) -> Self { Untold::NotSent(why.into()) }
}

/// A zero-based pick or the person's words, even when they read like a displayed option.
pub enum Answer<'a> {
    Choice(usize),
    Words(&'a str),
}

impl<'a> Answer<'a> {
    fn text(&self, expected: &'a Asks) -> Result<&'a str, Unanswered> {
        match self {
            Self::Choice(i) => expected.options.get(*i).map(String::as_str).ok_or(Unanswered::Changed),
            Self::Words(text) => Ok(text),
        }
    }
}

/// A dialect. Every verb reads and writes the stream folder only, so any mallee can call it.
pub trait Wire: Sync {
    fn name(&self) -> &'static str;
    fn can(&self, dir: &Path) -> Can;
    /// Starts it (`hold`), its session begun or taken up, its task given. Its process group's id.
    fn start(&self, s: &Start) -> Result<u32, String>;
    /// Words as its next turn (while it works: as the dialect takes them, else `Err`).
    fn tell(&self, dir: &Path, words: &str, images: &[Image]) -> Result<(), Untold>;
    /// Stops the turn, and it stays; open requests of the turn are cancelled.
    fn stop_turn(&self, dir: &Path) -> Result<(), String>;
    /// The first request open.
    fn pending(&self, dir: &Path) -> Option<Request>;
    /// Answers request `id` if it is still open and reads as `expected`; `said` is an option's words
    /// (several joined by ", ") or the person's own. What went, to say.
    fn answer(&self, dir: &Path, id: &str, expected: &Asks, said: &str) -> Result<String, Unanswered>;
    /// Keep a pick separate from typed text for dialects whose labels need escaping.
    fn answer_as(&self, dir: &Path, id: &str, expected: &Asks, answer: Answer<'_>) -> Result<String, Unanswered> {
        self.answer(dir, id, expected, answer.text(expected)?)
    }
    /// `None`: the dialect can't tell, its hooks do (claude).
    fn state(&self, dir: &Path) -> Option<State>;
    /// The agent's id of the session: how it is taken up again, here or in its own terminal.
    fn session(&self, dir: &Path) -> Option<String>;
    fn settings(&self, dir: &Path) -> Vec<Setting>;
    /// Settings and the mode for display only. None where the stream reports it as an event.
    fn screen(&self, dir: &Path) -> (Vec<Setting>, Option<String>) {
        (self.settings(dir), None)
    }
    /// Holds from the next turn.
    fn set(&self, dir: &Path, setting: &str, value: &str) -> Result<(), String>;
    /// What came after `from` (a byte of out.jsonl, 0 at first), and where to read on. Cheap to
    /// call again and again: only the new bytes are read.
    fn events(&self, dir: &Path, from: u64) -> (Vec<Event>, u64);
    /// What it said in its last turn.
    fn last_said(&self, dir: &Path) -> String;
    /// The mode it is in **now**, in mallee's words ("" none named): what its own terminal, a resume,
    /// a fork or a new holder is started with. `Err` where that isn't known or has no such word: then
    /// nothing is started, never in another.
    fn mode(&self, dir: &Path) -> Result<String, String> {
        started_in(dir)
    }
    /// Its own terminal on session `id` of this stream folder, as a command line, held to `mode`.
    fn terminal(&self, dir: &Path, agent: &str, id: &str) -> Result<Vec<String>, String>;
}

/// The dialect an agent speaks; None: it is driven by its screen only.
pub fn of(agent: &str) -> Option<&'static dyn Wire> {
    match agent {
        "claude" => Some(&claude::Claude),
        "grok" | "opencode" | "agy" => Some(&acp::Acp),
        "codex" => Some(&codex::Codex),
        _ => None,
    }
}

/// The dialect of a stream folder; one without a `wire` file is claude's.
pub fn at(dir: &Path) -> &'static dyn Wire {
    let name = std::fs::read_to_string(dir.join("wire")).unwrap_or_default();
    match name.trim() {
        "acp" => &acp::Acp,
        "codex" => &codex::Codex,
        _ => &claude::Claude,
    }
}

/// The protocol's mode ids that can be offered as single lines and selected on this thread.
pub fn modes(dir: &Path) -> Option<Setting> {
    let wire = at(dir);
    let mut mode = wire.settings(dir).into_iter().find(|s| s.kind == Kind::Mode)?;
    mode.choices.retain(|c| !c.value.is_empty() && c.value.trim() == c.value
        && !c.value.contains(['\n', '\t']) && clean(&c.value, 500) == c.value
        && (wire.name() != "acp" || acp::can_switch(dir, &c.value)));
    Some(mode)
}

/// The folder's `mode`: what it was started in.
fn started_in(dir: &Path) -> Result<String, String> {
    std::fs::read_to_string(dir.join("mode")).map_err(|_| "The mode it works in isn't known, so it isn't opened elsewhere".to_string())
}

/// An agent's words kept to their line: what a screen hides spelled out, and no line begun by them.
pub(crate) fn one_line(text: &str) -> String {
    crate::asks::visible(text).replace('\n', "\\n")
}

/// An agent's words of several lines, each further one set in: in a question none of them reads as a field, or as
/// mallee's own words.
pub(crate) fn set_in(text: &str) -> String {
    crate::asks::visible(text).replace('\n', "\n  ")
}

/// `argv` of a terminal held to `mode`, for a program's own default may go ahead without asking.
pub(crate) fn mode_argv(agent: &str, mode: &str, argv: Vec<String>) -> Result<Vec<String>, String> {
    Ok(match (agent, mode) {
        ("opencode", "plan") => crate::agents::opencode_as(argv, "", "plan"),
        _ => crate::agents::with_mode(agent, mode, argv)?,
    })
}

/// Only launch in modes whose review policy the driver can enforce.
pub(crate) fn check_mode(s: &Start) -> Result<(), String> {
    if matches!(s.mode.as_str(), "ask" | "plan") || s.env.iter().any(|(k, _)| k == "MALLEE_ACP_TRY") {
        return Ok(());
    }
    Err(format!("{} cannot keep this mode over its protocol. Use its own terminal.", s.agent))
}

// The holder, shared by the dialects.

/// Starts `argv` (where programs run, `at`) on a stream folder: in.jsonl followed into it, out.jsonl
/// and err.log written, in a process group that outlives the caller; kept in `pid`.
pub fn hold(dir: &Path, argv: &[String], cwd: &Path, env: &[(String, String)]) -> Result<u32, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    lock(dir)?; // in.jsonl is there to follow
    let (program, args) = argv.split_first().ok_or("no command to start")?;
    let agent = crate::at::command(Command::new(program).args(args).current_dir(cwd).envs(env.iter().map(|(k, v)| (k, v))));
    let env = agent.get_envs().filter_map(|(k, v)| Some(format!("{}={} ", k.to_string_lossy(), quote(&v?.to_string_lossy()))));
    let run = env.collect::<String>() + &std::iter::once(agent.get_program()).chain(agent.get_args()).map(|w| quote(&w.to_string_lossy())).collect::<Vec<_>>().join(" ");
    // Two processes beside the agent, in a group of their own, joined to each other and to nothing of mallee's:
    // `tail`, and a shell that waits for the agent. `tail -f` outlives it: its end is told by `exit`, then the group
    // is ended.
    let q = |f: &str| quote(&dir.join(f).to_string_lossy());
    // (`held` is on the shell's 9, not the agent's: what it leaves behind must not keep it)
    let run = format!("exec 9>&2 > {} 2> {}; {run} 9>&-; echo $? > {}; kill 0", q("out.jsonl"), q("err.log"), q("exit"));
    use std::os::unix::process::CommandExt;
    // held by `tail` and the shell for as long as they are there
    let held = std::fs::File::create(dir.join("held")).and_then(|f| f.lock().map(|()| f)).map_err(|e| e.to_string())?;
    let shells = |line: String| {
        let mut sh = Command::new("sh");
        sh.arg("-c").arg(line);
        if let Some(d) = agent.get_current_dir() {
            sh.current_dir(d);
        }
        sh
    };
    let mut tail = shells(format!("exec {}", crate::headless::follow(dir)))
        .stdin(held.try_clone().map_err(|e| e.to_string())?).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0).spawn().map_err(|e| e.to_string())?;
    let id = tail.id();
    // Save the leader's identity before letting the agent start. Only our own unreaped child exists so far.
    let mut child = (|| {
        let leader = crate::headless::members(id, true)?.pop().ok_or("the holder didn't start")?;
        std::fs::write(dir.join("held"), leader).and_then(|()| std::fs::write(dir.join("pid"), id.to_string())).map_err(|e| e.to_string())?;
        let lines = tail.stdout.take().ok_or("no pipe from tail")?;
        shells(run).stdin(lines).stdout(Stdio::null()).stderr(held).process_group(id as i32).spawn().map_err(|e| e.to_string())
    })().inspect_err(|_| {
        let _ = tail.kill();
        let _ = tail.wait();
    })?;
    // reaped when they end, or the group would seem to be there for as long as this mallee
    std::thread::spawn(move || tail.wait());
    std::thread::spawn(move || child.wait());
    Ok(id)
}

/// Whether what `hold` started is there.
pub fn alive(dir: &Path) -> bool {
    if ended(dir) { return false; }
    // its lock is held: no process need be started to ask
    if dir.join("held").exists() { return true; }
    std::fs::read_to_string(dir.join("pid")).is_ok_and(|pid| {
        Command::new("kill").args(["-0", "--", &format!("-{}", pid.trim())]).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    })
}

/// Whether what was started there is surely over: it said so, or nothing holds its `held` (killed, or the computer
/// restarted: its process id may be another's by now). A folder `hold` didn't make has no `held`.
pub(crate) fn ended(dir: &Path) -> bool {
    dir.join("exit").exists() || std::fs::File::open(dir.join("held")).is_ok_and(|f| f.try_lock_shared().is_ok())
}

/// Ended with no word of it: its holder was killed, or the computer restarted. Its conversation is all that is left.
pub fn lost(dir: &Path) -> bool {
    !dir.join("exit").exists() && ended(dir)
}

/// in.jsonl, locked against every other mallee while this is held: what is checked under it
/// (a request still open) holds for what is written under it.
pub fn lock(dir: &Path) -> Result<std::fs::File, String> {
    let f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("in.jsonl")).map_err(|e| e.to_string())?;
    f.lock().map_err(|e| e.to_string())?;
    Ok(f)
}

/// A line of in.jsonl, in one write: a mallee killed meanwhile leaves no half of it. One that could
/// not be read back (`LINE`) is not sent.
pub fn write(f: &mut std::fs::File, line: &Value) -> Result<(), String> {
    let line = format!("{line}\n");
    if line.len() > LINE {
        return Err(format!("It is too large to send (more than {} MB)", LINE >> 20));
    }
    f.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

/// No line of an agent's is read past this.
pub const LINE: usize = 8 << 20;

/// The JSON lines of `file` from byte `from`, and where the next one starts. A line not yet ended is
/// left for later; one that is not JSON, or longer than `LINE`, is passed over.
pub fn read(file: &Path, from: u64) -> (Vec<Value>, u64) {
    read_lines(file, from, false)
}

/// A strict reader must not advance past a line that could be an unread reply.
fn read_lines(file: &Path, from: u64, strict: bool) -> (Vec<Value>, u64) {
    let (mut out, mut at) = (Vec::new(), from);
    let Ok(mut f) = std::fs::File::open(file) else { return (out, at) };
    if f.seek(std::io::SeekFrom::Start(from)).is_err() { return (out, at); }
    let mut r = std::io::BufReader::new(f);
    let mut line = Vec::new();
    loop {
        line.clear();
        let Ok(n) = (&mut r).take(LINE as u64).read_until(b'\n', &mut line) else { break };
        if n == 0 { break; }
        let mut long = 0;
        if line.last() != Some(&b'\n') {
            if n < LINE { break; }
            // the rest of one too long, without keeping it
            loop {
                let Ok(buf) = r.fill_buf() else { return (out, at) };
                if buf.is_empty() { return (out, at); }
                let end = buf.iter().position(|b| *b == b'\n');
                let used = end.map_or(buf.len(), |i| i + 1);
                r.consume(used);
                long += used;
                if end.is_some() { break; }
            }
        }
        if long == 0 && let Ok(v) = serde_json::from_slice(&line) { out.push(v); }
        else if strict { break; }
        at += (n + long) as u64;
    }
    (out, at)
}

/// Another's text as it may be shown: no control characters or hidden ones, and at most `max` characters.
pub fn clean(text: &str, max: usize) -> String {
    let cut: String = text.chars().take(max).collect();
    let more = if cut.len() < text.len() { "…" } else { "" };
    crate::asks::visible(&cut) + more
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_line_waits_bad_and_endless_ones_are_passed_over() {
        let dir = std::env::temp_dir().join(format!("mallee-driver-wire-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.jsonl");
        std::fs::write(&file, format!("{{\"a\":1}}\nnot json\n\"{}\"\n{{\"a\":2}}\n{{\"a\"", "x".repeat(LINE * 2))).unwrap();
        let (lines, at) = read(&file, 0);
        assert_eq!(lines.iter().map(|v| v["a"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2]);
        std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b":3}\n").unwrap();
        assert_eq!(read(&file, at).0[0]["a"], 3);
        assert_eq!(clean("a\u{1b}[2Jb\u{202e}", 100), "a\\u{1b}[2Jb\\u{202e}");
        assert_eq!(clean("abcdef", 3), "abc…");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
