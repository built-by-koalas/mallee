//! mallee-threads: every coding agent's conversations, read from where each agent keeps them, as one
//! shape of turns: for Mallee and anything else that wants to read them.
//!
//! Reading each agent's own transcript, with no agent running and no mallee. Each agent
//! keeps its conversations its own way; each module here reads one and gives
//! back the same turns. A module has three things:
//!
//!   list(cwds)   the conversations had in these folders, newest first
//!   read(conv)   its turns, numbered from 1 in order; a reply the agent is
//!                still writing is in them where the agent writes it as it goes
//!   resume(conv) the command line that takes it up again in its folder
//!
//! JSONL transcripts are read from where they were last read to, so a long
//! conversation costs nothing once read.

pub mod turn;
pub mod thread;
pub mod cli;
pub mod usage;
pub use turn::{Asking, Turn, Usage, clock, offset, rfc3339, seconds};
use turn::clock_day;

pub mod claude;
pub mod agy;
pub mod grok;
pub mod codex;
pub mod opencode;
pub mod pi;

use std::collections::{BTreeMap, HashMap};

/// Whether a path is a picture an agent was shown (a turn of kind image).
pub fn is_image(path: &str) -> bool {
    let ext = path.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp")
}

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use serde_json::Value;


/// One conversation of an agent's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conversation {
    pub agent: &'static str,
    pub id: String,
    /// where the agent keeps it (a file, or for opencode its session id again)
    pub file: PathBuf,
    /// the folder it was had in
    pub cwd: String,
    /// when it was last written to, seconds since 1970
    pub active: i64,
    /// its name (the one the agent or you gave it, else the first thing asked) and the last thing said, each on one line
    pub asked: String,
    pub said: String,
    /// how many things were asked
    pub turns: u64,
    /// The model reported by the session or its latest reply, where available.
    pub model: String,
    /// when that reply was made, in seconds since 1970; 0 where that isn't known (opencode, grok)
    pub model_at: i64,
    /// the account of the agent's it was had on, as mallee keeps them; "" its usual one
    pub account: String,
}

/// The folders an agent keeps its things in, each with its account ("" the usual one): the one its
/// variable says (CLAUDE_CONFIG_DIR, CODEX_HOME, PI_CODING_AGENT_DIR), else its own, and each account
/// mallee keeps of it, <mallee's config>/accounts/<agent>/<name>. Only claude, codex and pi have accounts.
pub fn homes(agent: &str) -> Vec<(String, PathBuf)> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
    let var = match agent {
        "claude" => "CLAUDE_CONFIG_DIR",
        "codex" => "CODEX_HOME",
        "pi" => "PI_CODING_AGENT_DIR",
        _ => return vec![],
    };
    homes_in(agent, &config, std::env::var_os(var).map(PathBuf::from))
}

/// homes, with mallee's config folder and the agent's variable given.
fn homes_in(agent: &str, config: &Path, set: Option<PathBuf>) -> Vec<(String, PathBuf)> {
    let own = match agent {
        "claude" => ".claude",
        "codex" => ".codex",
        "pi" => ".pi/agent",
        _ => return vec![],
    };
    let accounts = config.join("mallee").join("accounts").join(agent);
    // as mallee has it: the variable names the usual folder unless it names one of its accounts
    let usual = set.filter(|p| !p.as_os_str().is_empty() && !p.starts_with(&accounts)).unwrap_or_else(|| home().join(own));
    let mut all = vec![(String::new(), usual)];
    let mut kept: Vec<(String, PathBuf)> = std::fs::read_dir(&accounts).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    kept.sort();
    all.extend(kept);
    all
}

pub const AGENTS: &[&str] = &["claude", "codex", "pi", "opencode", "agy", "grok"];

pub fn list(agent: &str, cwds: &[String]) -> Vec<Conversation> {
    list_for(agent, cwds, false)
}

fn list_for(agent: &str, cwds: &[String], polling: bool) -> Vec<Conversation> {
    let mut all = match agent {
        "claude" => claude::list(cwds),
        "codex" => codex::list(cwds),
        "pi" => pi::list(cwds),
        "opencode" => opencode::list_for(cwds, polling),
        "agy" => agy::list(cwds),
        "grok" => grok::list(cwds),
        _ => vec![],
    };
    let homes = homes(agent);
    for c in &mut all {
        c.account = homes.iter().find(|(_, h)| c.file.starts_with(h)).map(|(a, _)| a.clone()).unwrap_or_default();
    }
    all.sort_by(|a, b| b.active.cmp(&a.active));
    all
}

/// The conversation with this id in these folders (of `agent`, or any), found without reading what
/// every one of them holds where its file is named for its id (claude's): what it holds is as it was
/// last read, or nothing yet. Opening one of a repository's gigabytes of transcripts read them all.
pub fn find(agent: Option<&str>, cwds: &[String], id: &str) -> Option<Conversation> {
    if agent.is_none_or(|a| a == "claude") && !id.is_empty() && !id.contains(['/', '.']) {
        for cwd in cwds {
            for path in claude::dirs_of(cwd).into_iter().map(|d| d.join(format!("{id}.jsonl"))) {
                let Ok(meta) = path.metadata() else { continue };
                let at = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
                let (_, head) = kept_before(&path.to_string_lossy()).unwrap_or_default();
                let (asked, said, turns, model, model_at) = head.unwrap_or_default();
                let account = homes("claude").into_iter().find(|(_, h)| path.starts_with(h)).map(|(a, _)| a).unwrap_or_default();
                return Some(Conversation { agent: "claude", id: id.into(), file: path, cwd: cwd.clone(), active: at, asked, said, turns, model, model_at, account });
            }
        }
    }
    let all = match agent { Some(a) => list(a, cwds), None => list_all(cwds) };
    all.into_iter().find(|c| c.id == id)
}

/// Every agent's conversations in these folders, newest first.
pub fn list_all(cwds: &[String]) -> Vec<Conversation> {
    list_for_window(cwds, false)
}

/// Polling windows can show the last complete OpenCode index while it refreshes.
pub fn list_for_window(cwds: &[String], polling: bool) -> Vec<Conversation> {
    // each agent's side by side: each reads its own folders
    let mut all: Vec<Conversation> = std::thread::scope(|s| {
        let asked: Vec<_> = AGENTS.iter().map(|a| s.spawn(move || list_for(a, cwds, polling))).collect();
        asked.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    all.sort_by(|a, b| b.active.cmp(&a.active));
    all
}

/// A conversation's last turns, from the last `bytes` of its transcript (at least one whole record): to show a long
/// one at once while the whole of it is read. The first turns of what is read may lack what came
/// before them (a tool's result whose call is further back); nothing is kept for the next read.
/// Read whole where the agent keeps no transcript file (opencode's database).
pub fn read_end(c: &Conversation, bytes: u64) -> Vec<Turn> {
    END.with(|e| e.set(Some(bytes)));
    let turns = read(c);
    END.with(|e| e.set(None));
    turns
}

thread_local! {
    /// Set while `read_end` reads: how much of a transcript's end `jsonl` reads, apart from what it keeps.
    static END: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// A live writer can replace the last complete JSONL record in place. Verify
/// that record before using the append cursor. Never hold TAILS during I/O.
pub fn read_checked(c: &Conversation) -> Vec<Turn> {
    let cursor = || TAILS.lock().unwrap().as_ref()?.get(&c.file).and_then(|(_, tail)| Some((tail.offset, tail.last_record?)));
    if let Some((end, (start, digest))) = cursor() {
        let check = || -> std::io::Result<bool> {
            let mut f = std::fs::File::open(&c.file)?;
            f.seek(SeekFrom::Start(start))?;
            Ok(record_hash(f.take(end - start))? == digest)
        };
        if !matches!(check(), Ok(true)) {
            let mut guard = TAILS.lock().unwrap();
            if let Some(tails) = guard.as_mut() && tails.get(&c.file).is_some_and(|(_, t)| t.offset == end && t.last_record == Some((start, digest))) {
                tails.remove(&c.file);
            }
        }
    }
    read(c)
}

fn record_hash(mut bytes: impl Read) -> std::io::Result<u64> {
    use std::hash::{DefaultHasher, Hasher};
    let mut hasher = DefaultHasher::new();
    let mut buf = [0; 8192];
    loop {
        let n = bytes.read(&mut buf)?;
        if n == 0 { return Ok(hasher.finish()); }
        hasher.write(&buf[..n]);
    }
}

pub fn read(c: &Conversation) -> Vec<Turn> {
    match c.agent {
        "claude" => claude::read(c),
        "codex" => codex::read(c),
        "pi" => pi::read(c),
        "opencode" => opencode::read(c),
        "agy" => agy::read(c),
        "grok" => grok::read(c),
        _ => vec![],
    }
}

/// A cheap change check for a linked child, including a file that has not appeared yet.
/// Freshness changes even without a write when a working child goes quiet.
#[derive(Default, PartialEq, Eq)]
pub struct SubFile {
    written: Option<std::time::SystemTime>,
    len: u64,
    fresh: bool,
}

impl SubFile {
    fn at(path: &Path) -> Self {
        let Ok(meta) = path.metadata() else { return Self::default() };
        let written = meta.modified().ok();
        let fresh = written.and_then(|t| t.elapsed().ok()).is_some_and(|e| e.as_secs() < 120);
        Self { written, len: meta.len(), fresh }
    }

    pub fn watch(sub: &Turn) -> Option<Self> {
        let note = sub.note.as_str();
        if note.is_empty() || note.starts_with("opencode:") || note.starts_with("agy:") { return None; }
        let path = note.strip_prefix("codex:").or_else(|| note.strip_prefix("grok:")).unwrap_or(note);
        Some(Self::at(Path::new(path)))
    }
}

/// A subagent's own thread (its transcript at `path`, as its `sub` turn's note says), and whether it
/// is at work still: not handed back, its call not answered (one sent to run on its own is answered at
/// once), and its transcript written in the last two minutes.
pub fn sub_thread(sub: &Turn) -> (Vec<Turn>, bool) {
    if sub.note.is_empty() {
        return (Vec::new(), sub.status.is_empty());
    }
    // opencode's: a session of its own, at work until it comes to rest
    if let Some(id) = sub.note.strip_prefix("opencode:") {
        return (opencode::sub_turns(id), sub.status.is_empty());
    }
    // grok's: its transcript beside its parent's, at work until the host ends its turn
    if let Some(file) = sub.note.strip_prefix("grok:") {
        let (turns, done) = grok::sub_turns(Path::new(file));
        return (turns, !done);
    }
    // agy's: a conversation of its own, at work until it writes back
    if let Some(id) = sub.note.strip_prefix("agy:") {
        return (agy::sub_turns(id), sub.status.is_empty());
    }
    // codex's: its own rollout, at work until it gives its final answer
    if let Some(file) = sub.note.strip_prefix("codex:") {
        let (turns, done) = codex::sub_turns(Path::new(file));
        return (turns, !done && SubFile::at(Path::new(file)).fresh);
    }
    let path = Path::new(&sub.note);
    let turns = claude::sub_turns(path);
    let handed = turns.iter().any(|t| t.note == "handback");
    let answered = !sub.status.is_empty() && !sub.output.starts_with("Async agent launched");
    (turns, !handed && !answered && SubFile::at(path).fresh)
}

pub fn resume(c: &Conversation) -> Vec<String> {
    match c.agent {
        "claude" => claude::resume(c),
        "codex" => codex::resume(c),
        "pi" => pi::resume(c),
        "opencode" => opencode::resume(c),
        "agy" => agy::resume(c),
        "grok" => grok::resume(c),
        _ => vec![],
    }
}

/// A conversation had on another machine, its transcript's text and the folder it was had in there, placed
/// where this machine's agent keeps the conversations of `to` (its usual account), the folder rewritten: the
/// agent resumes it here. Claude and Pi use project folders. Codex uses a dated rollout.
pub fn placed(agent: &str, file: &str, from: &str, to: &str, text: &str) -> Result<PathBuf, String> {
    let Some((all, name)) = kept_in(agent, file, to)? else { return codex::place(&home_of(agent)?, file, from, to, text) };
    let path = all.join(name).join(file);
    put(&path, &moved(text, from, to))?;
    Ok(path)
}

/// A transcript with its folder rewritten, as JSON writes it: a " or \ in a folder's name is escaped there.
fn moved(text: &str, from: &str, to: &str) -> String {
    text.replace(&Value::from(from).to_string(), &Value::from(to).to_string())
}

/// Whether `placed` would write over nothing: asked before anything else of the thread is moved. `to` is None while its
/// folder isn't made yet: then no copy of it here, wherever it is, may have gone on.
pub fn placeable(agent: &str, file: &str, from: &str, to: Option<&str>, text: &str) -> Result<(), String> {
    let Some((all, name)) = kept_in(agent, file, to.unwrap_or_default())? else { return codex::placeable(&home_of(agent)?, file, from, to, text) };
    match to {
        Some(_) => lacks_nothing(&all.join(name).join(file), text),
        None => entries(&all).iter().try_for_each(|dir| lacks_nothing(&dir.join(file), text)),
    }
}

fn home_of(agent: &str) -> Result<PathBuf, String> {
    homes(agent).into_iter().next().map(|(_, h)| h).ok_or(format!("{agent} keeps no folder here"))
}

/// The folder an agent keeps its folders of conversations in, and its name for that of `to`. None for codex, which has
/// them by date.
fn kept_in(agent: &str, file: &str, to: &str) -> Result<Option<(PathBuf, String)>, String> {
    let home = home_of(agent)?;
    let there = match agent {
        "codex" => return Ok(None),
        "claude" => (home.join("projects"), claude::name_of(to)),
        "pi" => (home.join("sessions"), pi::name_of(to)),
        _ => return Err(format!("{agent}'s conversations are not kept by folder: it cannot be moved")),
    };
    if file.is_empty() || file.contains('/') || file.starts_with('.') {
        return Err(format!("{file}: not a transcript's name"));
    }
    Ok(Some(there))
}

/// In what is said where a conversation isn't written over.
pub const WENT_ON: &str = "has turns there that this one lacks";

/// Refuses where the conversation at `path` has turns that `text` lacks: written over, they would be gone.
fn lacks_nothing(path: &Path, text: &str) -> Result<(), String> {
    let there = match std::fs::read(path) {
        Ok(there) => there,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let there = String::from_utf8_lossy(&there);
    let has: std::collections::HashSet<_> = turn_ids(text).collect();
    // (a line cut off in the middle is none of its own where this one has it whole)
    if turn_ids(&there).all(|t| has.contains(&t) || text.lines().any(|l| l.starts_with(&t))) { return Ok(()); }
    Err(format!("The thread went on in {}: it {WENT_ON}. Nothing was overwritten.", path.parent().unwrap_or(path).display()))
}

/// What claude writes by itself: its notes and hooks' words, a reply it made without its model, a command of its own screen.
fn claudes_own(row: &Value) -> bool {
    row["isMeta"] == true || row["promptSource"] == "system" || row["message"]["model"] == "<synthetic>"
        || row["message"]["content"].as_str().is_some_and(|t| ["<command-name>", "<command-message>", "<local-command-"].iter().any(|own| t.starts_with(own)))
}

/// What tells each turn of a transcript from the others: the id its agent gave it, else its whole line. Only what a person
/// or the agent said or did: what claude writes by itself, as when it is opened again, is none (its notes and hooks'
/// words, a reply it made without its model, a command of its own screen).
fn turn_ids(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines().filter(|l| !l.trim().is_empty()).filter_map(|line| match serde_json::from_str::<Value>(line) {
        Ok(row) if claudes_own(&row) => None,
        Ok(row) if matches!(row["type"].as_str(), Some("user" | "assistant" | "message" | "response_item")) => {
            Some(row["uuid"].as_str().or(row["id"].as_str()).unwrap_or(line).to_string())
        }
        Ok(_) => None,
        Err(_) => Some(line.to_string()),
    })
}

/// Writes a conversation where its agent keeps it, never over turns that this one lacks.
// ponytail: an agent that writes there between the look and the write loses that; a lock would need the agents to know it
fn put(path: &Path, text: &str) -> Result<(), String> {
    lacks_nothing(path, text)?;
    replaced(path, |out| std::io::Write::write_all(out, text.as_bytes())).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn copied(c: &Conversation, to: &str) -> Result<Conversation, String> {
    let name = match c.agent {
        "claude" => claude::name_of(to),
        "pi" => pi::name_of(to),
        _ => return Ok(Conversation { cwd: to.to_string(), ..c.clone() }),
    };
    if c.cwd == to {
        return Ok(c.clone());
    }
    let (Some(dir), Some(file)) = (c.file.parent().and_then(Path::parent), c.file.file_name()) else { return Err(format!("{}: not a file", c.file.display())) };
    let text = std::fs::read_to_string(&c.file).map_err(|e| format!("{}: {e}", c.file.display()))?;
    let file = dir.join(name).join(file);
    put(&file, &moved(&text, &c.cwd, to))?;
    Ok(Conversation { cwd: to.to_string(), file, ..c.clone() })
}

// ---- shared pieces ---------------------------------------------------------------

/// A file's modification time, seconds since 1970; 0 when it cannot be said.
pub(crate) fn mtime(path: &Path) -> i64 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

/// Every folder claude or codex has worked in, the latest first, once each.
pub fn folders() -> Vec<String> {
    let mut all: Vec<_> = claude::folders().into_iter().chain(codex::folders()).collect();
    all.sort_by(|a, b| b.1.cmp(&a.1));
    let mut seen = std::collections::HashSet::new();
    all.into_iter().map(|(c, _)| c).filter(|c| seen.insert(c.clone())).collect()
}

/// A file's modification time in ms, 0 when it cannot be said: what show --follow looks for.
pub fn mtime_ms(path: &Path) -> u128 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis())
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

/// The lines of a tool's output kept: what a thread shows of it, opened.
pub(crate) const OUTPUT_LINES: usize = 8;

/// Keep the end of the output where a command reports its result.
fn preview(t: &mut Turn, text: &str) {
    t.lines = text.lines().count() as u64;
    let skip = (t.lines as usize).saturating_sub(OUTPUT_LINES);
    t.output = text.lines().skip(skip).map(|l| l.chars().take(160).collect::<String>()).collect::<Vec<_>>().join("\n");
}

/// The ms into its day of an RFC 3339 time ("…T17:28:05.938Z"): enough for how long a tool took.
fn day_ms(at: &str) -> Option<u64> {
    let t = at.split_once('T')?.1;
    let (h, rest) = t.split_once(':')?;
    let (m, s) = rest.split_once(':')?;
    let s: f64 = s.trim_end_matches('Z').split(['+', '-']).next()?.parse().ok()?;
    Some((h.parse::<u64>().ok()? * 3600 + m.parse::<u64>().ok()? * 60) * 1000 + (s * 1000.0) as u64)
}

/// Text on one line, cut to what a list shows.
pub fn one_line(text: &str) -> String {
    let mut chars = text.split_whitespace().flat_map(|word| std::iter::once(' ').chain(word.chars())).skip(1);
    let mut line: String = chars.by_ref().take(200).collect();
    if chars.next().is_some() {
        line.push('…');
    }
    line
}

fn lines_of(text: &str) -> usize {
    if text.is_empty() { 0 } else { text.trim_end_matches('\n').split('\n').count() }
}

/// Lines added and removed going from one text to another, as a diff counts
/// them closely enough for a line: what is not in common at either end.
pub(crate) fn changed(old: &str, new: &str) -> (usize, usize) {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    (b.len() - head - tail, a.len() - head - tail)
}

/// What a tool call did, in a line: Read a.txt, Edited x.go +6 −2, Ran go test.
/// Ported from mallee's toolTurn; input is the call's arguments.
pub fn tool(name: &str, input: &Value) -> String {
    let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("");
    let first = |keys: &[&str]| keys.iter().find_map(|k| input.get(*k).and_then(Value::as_str).filter(|v| !v.is_empty())).unwrap_or("");
    let file = first(&["file_path", "path", "notebook_path", "target_notebook"]);
    let base = Path::new(file).file_name().map_or(file.to_string(), |f| f.to_string_lossy().into_owned());
    let short = |t: &str| {
        let line = t.trim().lines().next().unwrap_or("");
        if line.chars().count() > 120 { line.chars().take(120).collect::<String>() + "…" } else { line.to_string() }
    };
    match name.to_lowercase().as_str() {
        "bash" | "shell" | "exec_command" | "shell_command" | "run_terminal_command" | "run_terminal_cmd" => {
            format!("Ran {}", short(&value_text(input.get("command"))))
        }
        "edit" | "multiedit" | "notebookedit" | "strreplace" | "search_replace" | "hashline_edit" | "editnotebook" | "edit_file" => {
            let old = first(&["old_string", "oldString", "oldText"]);
            let new = first(&["new_string", "newString", "newText"]);
            let (mut a, mut r) = changed(old, new);
            for e in input.get("edits").and_then(Value::as_array).into_iter().flatten() {
                let ef = |keys: &[&str]| keys.iter().find_map(|k| e.get(*k).and_then(Value::as_str).filter(|v| !v.is_empty())).unwrap_or("");
                let (x, y) = changed(ef(&["old_string", "oldString", "oldText"]), ef(&["new_string", "newString", "newText"]));
                a += x;
                r += y;
            }
            format!("Edited {base} +{a} −{r}")
        }
        "write" | "write_file" => format!("Wrote {base} +{}", lines_of(first(&["content", "contents"]))),
        "delete" | "delete_file" => format!("Deleted {base}"),
        "read" | "read_file" | "hashline_read" => format!("Read {base}"),
        "grep" | "hashline_grep" => format!("Searched for {}", short(s("pattern"))),
        "glob" | "find" => format!("Looked for {}", short(first(&["pattern", "glob_pattern"]))),
        "ls" | "list_dir" | "list" => {
            let dir = first(&["file_path", "path", "target_directory", "directory", "dir"]);
            format!("Listed {}", if dir.is_empty() { "." } else { dir })
        }
        "agent" | "task" | "spawn_subagent" => format!("Asked an agent: {}", short(s("description"))),
        "webfetch" | "web_fetch" | "fetch" => format!("Fetched {}", s("url")),
        "websearch" | "web_search" => format!("Searched the web for {}", short(s("query"))),
        "todowrite" | "todo" | "update_plan" => "Updated its to-do list".into(),
        "skill" => format!("Used the skill {}", s("skill")),
        // a question put to you (claude's, agy's, grok's): its words; your answer is its output
        "askuserquestion" | "ask_question" | "askquestion" => {
            let qs: Vec<String> = input.get("questions").and_then(Value::as_array).into_iter().flatten().filter_map(|q| q.get("question").and_then(Value::as_str)).map(short).collect();
            if qs.is_empty() { "Asked you".into() } else { format!("Asked: {}", qs.join(" · ")) }
        }
        other => {
            let parts: Vec<&str> = other.split("__").collect();
            if parts.len() == 3 && parts[0] == "mcp" { format!("Used {} of {}", parts[2], parts[1]) } else { format!("Used {name}") }
        }
    }
}

const PATCH_LINES: usize = 400;

#[derive(Default)]
pub(crate) struct Patch {
    lines: Vec<String>,
    pub(crate) added: u64,
    pub(crate) removed: u64,
    truncated: bool,
}

impl Patch {
    pub(crate) fn push(&mut self, line: &str) {
        self.added += u64::from(line.starts_with('+'));
        self.removed += u64::from(line.starts_with('-'));
        if self.lines.len() == PATCH_LINES {
            self.truncated = true;
            return;
        }
        let kept: String = line.chars().take(400).collect();
        self.truncated |= kept.len() < line.len();
        self.lines.push(kept);
    }

    pub(crate) fn store(self, t: &mut Turn) {
        t.patch = self.lines.join("\n");
        t.truncated_patch_totals = self.truncated.then(|| Box::new((self.added, self.removed)));
    }
}

/// Accept a whole snapshot only. A partial list could falsely look complete.
pub fn todos(name: &str, input: &Value) -> Option<Vec<turn::Todo>> {
    let key = match name.to_lowercase().as_str() {
        "todowrite" | "todo" => "todos",
        "update_plan" => "plan",
        _ => return None,
    };
    let rows: Vec<turn::Todo> = serde::Deserialize::deserialize(&input[key]).ok()?;
    rows.iter().all(|r| !r.text.trim().is_empty()).then_some(rows)
}

/// A tool call's turn: what it did in a line (tool), its name, the file it read, wrote or edited, and
/// of a command run, the whole of it (note).
pub(crate) fn tool_turn(name: &str, input: &Value, at: &str) -> Turn {
    let (mut file, mut note, mut described, mut folder) = (String::new(), String::new(), None, None);
    match name.to_lowercase().as_str() {
        "edit" | "multiedit" | "notebookedit" | "strreplace" | "search_replace" | "hashline_edit" | "editnotebook" | "edit_file"
        | "write" | "write_file" | "delete" | "delete_file" | "read" | "read_file" | "hashline_read" => {
            let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("");
            file = [s("file_path"), s("path"), s("notebook_path"), s("target_notebook")].into_iter().find(|f| !f.is_empty()).unwrap_or("").to_string();
        }
        "bash" | "shell" | "exec_command" | "shell_command" | "run_terminal_command" | "run_terminal_cmd" => {
            note = value_text(input.get("command"));
            described = input["description"].as_str().filter(|d| !d.is_empty()).map(Into::into);
            folder = ["workdir", "working_directory", "cwd"].iter().find_map(|k| input[k].as_str()).filter(|d| !d.is_empty()).map(Into::into);
        }
        _ => {}
    }
    Turn { kind: "tool".into(), at: at.into(), text: tool(name, input), name: name.into(), file, note, described, folder, wrote: wrote(name, input), todos: todos(name, input), ..Default::default() }
}

/// The lines an edit or a write put in: of each edit, its new text's lines the old text did not have.
fn wrote(name: &str, input: &Value) -> Vec<String> {
    let first = |v: &Value, keys: &[&str]| keys.iter().find_map(|k| v.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty())).unwrap_or("").to_string();
    let mut pairs: Vec<(String, String)> = match name.to_lowercase().as_str() {
        "edit" | "multiedit" | "notebookedit" | "strreplace" | "search_replace" | "hashline_edit" | "editnotebook" | "edit_file" => {
            vec![(first(input, &["old_string", "oldString", "oldText"]), first(input, &["new_string", "newString", "newText"]))]
        }
        "write" | "write_file" => vec![(String::new(), first(input, &["content", "contents"]))],
        _ => return vec![],
    };
    for e in input.get("edits").and_then(Value::as_array).into_iter().flatten() {
        pairs.push((first(e, &["old_string", "oldString", "oldText"]), first(e, &["new_string", "newString", "newText"])));
    }
    let mut out: Vec<String> = vec![];
    for (old, new) in pairs {
        let had: std::collections::HashSet<&str> = old.lines().map(str::trim).collect();
        out.extend(new.lines().map(str::trim).filter(|l| !l.is_empty() && !had.contains(l)).map(str::to_string));
    }
    out
}

/// The commits a tool's output shows were made, as git commit prints each ("[main 1a2b3c4] fix
/// it"; a first one "(root-commit)" too): a commit turn each, its hash cut to 7.
pub(crate) fn commits(output: &str, at: &str) -> Vec<Turn> {
    let mut found = Vec::new();
    for (i, _) in output.match_indices('[') {
        let rest = &output[i + 1..];
        let branch = rest.find(char::is_whitespace).unwrap_or(0);
        let Some(rest) = rest.get(branch..).filter(|_| branch > 0).and_then(|r| r.strip_prefix(' ')) else { continue };
        let rest = rest.strip_prefix("(root-commit) ").unwrap_or(rest);
        let hex = rest.bytes().take_while(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b)).count();
        let Some(subject) = rest[hex..].strip_prefix("] ").filter(|_| (7..=40).contains(&hex)) else { continue };
        let subject = subject.split('\n').next().unwrap_or("").trim();
        found.push(Turn { kind: "commit".into(), at: at.into(), hash: rest[..7].into(), subject: subject.into(), ..Default::default() });
    }
    found
}

/// A command given as a string or as an argv list.
fn value_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    }
}

/// What a JSONL reader keeps between lines: the turns so far, and where each
/// tool call is among them by the id the agent gave it, so its result can
/// say how it went.
#[derive(Default, Clone)]
pub(crate) struct Ctx {
    pub turns: Turns,
    pub calls: HashMap<String, usize>,
    tasks: claude::Tasks,
    // Unnumbered results await an older page. Numbered edits await a result in the live tail.
    unmatched: Option<HashMap<String, Turn>>,
    subs: Vec<usize>,
    /// each question asked, by the id the agent gave its asking, where it is among the turns
    pub asks: HashMap<String, usize>,
    pub cwd: String,
    /// the name the agent gave the conversation (claude's ai-title), or you did (/rename): what names it
    pub title: String,
    pub renamed: bool,
    /// the model the agent says its next replies run on, where it says so per turn (codex's turn_context), and when it said that
    pub model: String,
    pub model_at: i64,
    /// when its last turn was refused at the limit of the agent's plan
    pub refused: Option<i64>,
    // Only a live follower needs to report revisions to turns it has already delivered.
    sent: usize,
    edits: BTreeMap<usize, Turn>,
    /// up to where finished tool calls were let go of, delivered and well behind the last turn
    released: usize,
    /// what turns are numbered on from: a transcript read from its end numbers them high, earlier
    /// parts read later beneath (`Follower::from_end`, `read_before`)
    first: u64,
}

/// How many of the last turns a follower keeps whole, tool calls and all, for what still comes to them.
const KEPT_WHOLE: usize = 256;

/// A reader's turns, by their index. A follower lets go of those long delivered: the ones it emptied are
/// gone (a long thread's 28,000 empty turns held 15 MB), the few it kept whole are `held` by index.
#[derive(Default, Clone)]
pub(crate) struct Turns {
    base: usize,
    kept: Vec<Turn>,
    held: BTreeMap<usize, Turn>,
    /// what a turn let go of reads and writes as: nothing
    void: Turn,
}

impl Turns {
    pub fn len(&self) -> usize {
        self.base + self.kept.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn push(&mut self, t: Turn) {
        self.kept.push(t);
    }
    pub fn get(&self, i: usize) -> Option<&Turn> {
        if i < self.base { self.held.get(&i) } else { self.kept.get(i - self.base) }
    }
    pub fn last_mut(&mut self) -> Option<&mut Turn> {
        self.kept.last_mut()
    }
    /// the turns not let go of yet, in order
    pub fn iter(&self) -> std::slice::Iter<'_, Turn> {
        self.kept.iter()
    }
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, Turn> {
        self.kept.iter_mut()
    }
    pub fn capacity(&self) -> usize {
        self.kept.capacity()
    }
    /// the turns from `i` on, taken out
    pub fn drain_from(&mut self, i: usize) -> std::vec::Drain<'_, Turn> {
        self.kept.drain(i.max(self.base) - self.base..)
    }
    /// all of them: only a reader that let go of none has them all
    pub fn into_vec(self) -> Vec<Turn> {
        debug_assert_eq!(self.base, 0, "a follower's turns, some let go of");
        self.kept
    }
    /// what a turn let go of is written to, and nothing reads
    fn nothing(&mut self) -> &mut Turn {
        self.void = Turn::default();
        &mut self.void
    }
    /// Lets go of the turns before `end` that were emptied, keeping those with something in them.
    fn forget(&mut self, end: usize) {
        if end <= self.base {
            return;
        }
        for (i, t) in (self.base..).zip(self.kept.drain(..end - self.base)) {
            if !t.kind.is_empty() {
                self.held.insert(i, t);
            }
        }
        self.base = end;
        self.kept.shrink_to(self.kept.len() * 2);
    }
}

impl std::ops::Index<usize> for Turns {
    type Output = Turn;
    fn index(&self, i: usize) -> &Turn {
        if i < self.base { self.held.get(&i).unwrap_or(&self.void) } else { &self.kept[i - self.base] }
    }
}

impl std::ops::IndexMut<usize> for Turns {
    fn index_mut(&mut self, i: usize) -> &mut Turn {
        if i >= self.base {
            return &mut self.kept[i - self.base];
        }
        if self.held.contains_key(&i) { self.held.get_mut(&i).unwrap() } else { self.nothing() }
    }
}

/// `text` taken apart into the choices it is joined of by ", ", which a label can hold itself; or whole, as the person's
/// own words, where no label stands in it. None where it does not say: it can be read in two ways, or something was typed
/// beside a choice.
fn split<'a>(options: &[String], text: &'a str) -> Option<Vec<&'a str>> {
    // where the next part begins if this label is all of the one at `at`
    let next = |at: usize, label: &str| {
        let rest = text[at..].strip_prefix(label).filter(|_| !label.is_empty())?;
        if rest.is_empty() { return Some(text.len()); }
        (rest.len() > 2 && rest.starts_with(", ")).then_some(at + label.len() + 2)
    };
    // how far the labels reach, nearest first: by which, and whether by others too
    let mut reached = BTreeMap::from([(0, (Vec::<&str>::new(), false))]);
    while let Some((at, (said, twice))) = reached.pop_first() {
        if at == text.len() { return (!twice).then_some(said); }
        for label in options {
            let Some(to) = next(at, label) else { continue };
            reached.entry(to).and_modify(|(_, twice)| *twice = true)
                .or_insert_with(|| (said.iter().copied().chain([&text[at..at + label.len()]]).collect(), twice));
        }
    }
    let mut parts = std::iter::once(0).chain(text.match_indices(", ").map(|(i, _)| i + 2));
    (!parts.any(|at| options.iter().any(|label| next(at, label).is_some()))).then(|| vec![text])
}

impl Ctx {
    fn changes(&mut self, saved: usize) -> Vec<Turn> {
        let mut changed = Vec::with_capacity(self.edits.len() + self.turns.len().saturating_sub(self.sent));
        for (i, was) in std::mem::take(&mut self.edits) {
            if let Some(t) = self.turns.get(i) && was != *t {
                changed.push(t.clone());
            }
        }
        // Only the last message can still receive usage. Keep earlier calls and questions
        // for their results, but hand the bulk of the transcript to the caller once.
        let end = self.turns.len();
        for i in self.sent.saturating_sub(1)..end {
            let t = &mut self.turns[i];
            if i + 1 < saved && matches!(t.kind.as_str(), "asked" | "said" | "thought") {
                let message = std::mem::take(t);
                if i >= self.sent {
                    changed.push(message);
                }
            } else if i >= self.sent && i + KEPT_WHOLE < end && t.kind == "tool" && !t.status.is_empty() {
                // a call long finished, handed over whole and let go of here at once: cloned, a whole transcript's
                // calls were held twice as it was read
                let n = t.n;
                changed.push(std::mem::replace(t, Turn { n, ..Default::default() }));
            } else if i >= self.sent {
                changed.push(t.clone());
            }
        }
        self.sent = end;
        // a tool call long finished, well behind the last turn: the caller has it, kept here it was a long
        // thread's second copy of every call (10s of MB). Only its number stays.
        for i in self.released..end.saturating_sub(KEPT_WHOLE) {
            let t = &mut self.turns[i];
            if t.kind == "tool" && !t.status.is_empty() {
                *t = Turn { n: t.n, ..Default::default() };
            }
        }
        self.released = self.released.max(end.saturating_sub(KEPT_WHOLE));
        // and what was let go of is gone, but a long way back at once: each time, the rest are moved down
        if self.released >= self.turns.base + KEPT_WHOLE * 4 {
            self.turns.forget(self.released);
        }
        changed
    }

    pub(crate) fn edit(&mut self, i: usize) -> &mut Turn {
        // let go of once delivered: what would change it is dropped, not sent as a turn with nothing in it
        if i < self.sent && self.turns[i].kind.is_empty() {
            return self.turns.nothing();
        }
        if i < self.sent {
            self.edits.entry(i).or_insert_with(|| self.turns[i].clone());
        }
        &mut self.turns[i]
    }

    fn last_mut(&mut self) -> Option<&mut Turn> {
        let i = self.turns.len().checked_sub(1)?;
        Some(self.edit(i))
    }

    /// Adds a turn, numbered on; its index.
    pub fn push(&mut self, mut t: Turn) -> usize {
        t.n = self.first + self.turns.len() as u64 + 1;
        if t.kind == "sub" {
            self.subs.push(self.turns.len());
        }
        self.turns.push(t);
        self.turns.len() - 1
    }
    /// A tool call: its turn, kept under its id for its result.
    pub fn call(&mut self, id: &str, mut t: Turn) {
        if let Some(result) = self.unmatched.as_mut().and_then(|m| m.remove(id)) {
            if result.status != "returned" || t.shell_command().is_some() || t.is_edit() {
                t.status = result.status;
                t.refused_by_user = result.refused_by_user;
            }
            if !result.patch.is_empty() {
                t.patch = result.patch;
                t.truncated_patch_totals = result.truncated_patch_totals;
            }
        }
        let i = self.push(t);
        if !id.is_empty() {
            self.calls.insert(id.to_string(), i);
        }
    }
    /// Question `i` of the `qs` that `call` put to the person at once, kept as "<call>#<i>" for its answer. `many` is
    /// what the agent calls one that takes several choices.
    pub fn ask(&mut self, call: &str, i: usize, qs: &[Value], many: &str, at: &str) {
        let q = &qs[i];
        let (options, notes): (Vec<String>, Vec<String>) = q["options"].as_array().into_iter().flatten()
            .filter_map(|o| Some((o["label"].as_str()?.to_owned(), o["description"].as_str().unwrap_or("").to_owned()))).unzip();
        let asking = Asking {
            call: call.into(), place: i + 1, of: qs.len(), many: q[many] == true,
            notes: if notes.iter().all(String::is_empty) { vec![] } else { notes }, ..Default::default()
        };
        let turn = self.push(Turn {
            kind: "question".into(), at: at.into(), text: q["question"].as_str().unwrap_or("").into(), options,
            asking: Some(Box::new(asking)), ..Default::default()
        });
        self.asks.insert(format!("{call}#{i}"), turn);
    }

    /// An answer kept as one text, several choices joined by ", " (claude's), to the question asked under `id`.
    pub fn answer(&mut self, id: &str, text: &str, at: &str) {
        let said = match self.asks.get(id).and_then(|&i| self.turns.get(i)) {
            Some(q) if q.asking.as_ref().is_some_and(|a| a.many) => split(&q.options, text),
            _ => Some(vec![text]),
        };
        let said = said.map(|s| s.into_iter().map(String::from).collect());
        self.answered(id, text.into(), said, at);
    }

    /// An answer kept as a list, each choice or words of the person's own apart (opencode's).
    pub fn chosen(&mut self, id: &str, said: Vec<String>, at: &str) {
        self.answered(id, said.join(", "), Some(said), at);
    }

    /// An answer turn, saying which question (0 where it was not read), and the question saying it too. `said` is its
    /// parts, where the record tells them.
    fn answered(&mut self, id: &str, text: String, said: Option<Vec<String>>, at: &str) {
        if text.trim().is_empty() { return; }
        // two choices in the same words, or one given twice: which is meant is not told
        let once = |all: &[String], s: &String| all.iter().filter(|o| *o == s).count() < 2;
        let mut question = 0;
        if let Some(i) = self.asks.remove(id) {
            let q = self.edit(i);
            if let Some(asking) = &mut q.asking
                && let Some(said) = said.filter(|all| all.iter().all(|s| once(all, s) && once(&q.options, s))) {
                let (picked, own): (Vec<_>, Vec<_>) = said.into_iter().partition(|s| q.options.contains(s));
                asking.picked = picked.iter().filter_map(|s| Some(q.options.iter().position(|o| o == s)? + 1)).collect();
                asking.own = own.join(", ");
            }
            q.answer.clone_from(&text);
            question = self.turns[i].n;
        }
        self.push(Turn { kind: "answer".into(), at: at.into(), text, question, ..Default::default() });
    }

    pub fn command_output(&mut self, id: &str, text: &str, at: &str) {
        if let Some(&i) = self.calls.get(id) && self.turns[i].shell_command().is_some() {
            self.output(id, text, at);
        }
    }

    /// What a tool call gave back, when it came back: its last lines and how long it took.
    pub fn output(&mut self, id: &str, text: &str, at: &str) {
        let Some(&i) = self.calls.get(id) else { return };
        let t = self.edit(i);
        preview(t, text);
        if let (Some(a), Some(b)) = (day_ms(&t.at), day_ms(at)) {
            t.took = (b + 86_400_000 - a) % 86_400_000;
        }
    }

    /// An edit's hunks, as its result says them: kept on its turn, at most PATCH_LINES lines.
    pub fn patch(&mut self, id: &str, hunks: &[Value]) {
        let Some(t) = self.result_turn(id) else { return };
        let mut patch = Patch::default();
        for h in hunks {
            let n = |k: &str| h[k].as_u64().unwrap_or(0);
            patch.push(&format!("@@ -{},{} +{},{} @@", n("oldStart"), n("oldLines"), n("newStart"), n("newLines")));
            for line in h["lines"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                patch.push(line);
            }
        }
        patch.store(t);
    }

    /// A tool call's result: ok, or error.
    pub fn result(&mut self, id: &str, failed: bool) {
        self.outcome(id, if failed { "error" } else { "ok" });
    }

    /// A result arrived, even though it says nothing about success or failure.
    fn returned(&mut self, id: &str) {
        if let Some(t) = self.result_turn(id)
            && t.status.is_empty() && (t.kind.is_empty() || t.shell_command().is_some() || t.is_edit())
        {
            t.status = "returned".into();
        }
    }

    fn outcome(&mut self, id: &str, status: &str) {
        if let Some(t) = self.result_turn(id) {
            t.status = status.into();
            t.refused_by_user = false;
        }
    }

    fn result_turn(&mut self, id: &str) -> Option<&mut Turn> {
        if id.is_empty() { return None; }
        if let Some(&i) = self.calls.get(id) { return Some(self.edit(i)); }
        Some(self.unmatched.as_mut()?.entry(id.into()).or_default())
    }
}

#[derive(Default)]
struct Tail {
    offset: u64,
    scanned: u64,
    last_record: Option<(u64, u64)>,
    ctx: Ctx,
}

// One-shot reads and subagents share recent cursors. Keep a large active transcript on
// its own so frequent subagent polls still parse only the append.
const RECENT: usize = 8;
const RECENT_BYTES: u64 = 16 << 20;
type Tails = HashMap<PathBuf, (std::time::Instant, Tail)>;
static TAILS: Mutex<Option<Tails>> = Mutex::new(None);

impl Tail {
    // Source bytes estimate the strings, the vector also reserves space for the Turn fields.
    fn weight(&self) -> u64 {
        self.offset.saturating_add((self.ctx.turns.capacity() * std::mem::size_of::<Turn>()) as u64)
    }
}

/// A folder's entries, listed once and kept 2s: an agent's folder of every project's folders (claude's
/// runs to thousands) is looked through once a repository.
pub(crate) fn entries(dir: &Path) -> std::sync::Arc<Vec<PathBuf>> {
    type Listed = HashMap<PathBuf, (std::time::Instant, std::sync::Arc<Vec<PathBuf>>)>;
    static LISTED: Mutex<Option<Listed>> = Mutex::new(None);
    // locked while listing, so repositories looked through side by side wait for one listing
    let mut listed = LISTED.lock().unwrap();
    let listed = listed.get_or_insert_with(HashMap::new);
    if let Some((at, all)) = listed.get(dir)
        && at.elapsed() < std::time::Duration::from_secs(2)
    {
        return all.clone();
    }
    let all = std::sync::Arc::new(std::fs::read_dir(dir).into_iter().flatten().flatten().map(|d| d.path()).collect::<Vec<_>>());
    listed.insert(dir.to_path_buf(), (std::time::Instant::now(), all.clone()));
    all
}

/// How much of a transcript is read and parsed at once: 4 MB reads a 777 MB one as fast as 16 MB (1 s)
/// at half the memory the parsing leaves behind (90 MB, not 180); 1 MB is half as slow again.
const CHUNK: usize = 4 << 20;

/// Each line of whole lines parsed, in order (one not JSON is None), split across the machine's cores
/// when there is much of it.
fn parse_lines(bytes: &[u8]) -> Vec<Option<Value>> {
    let lines: Vec<&[u8]> = bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()).collect();
    // a line not UTF-8 throughout read as near as it can be, as before
    let parse = |l: &&[u8]| serde_json::from_slice::<Value>(l).ok().or_else(|| serde_json::from_str(&String::from_utf8_lossy(l)).ok());
    let cores = if bytes.len() < (1 << 20) || lines.len() < 2 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()) };
    if cores < 2 {
        return lines.iter().map(parse).collect();
    }
    let per = lines.len().div_ceil(cores).max(1);
    std::thread::scope(|sc| {
        let parts: Vec<_> = lines.chunks(per).map(|part| sc.spawn(move || part.iter().map(parse).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// The turns of a JSONL transcript, each line handed to `line` once: what is
/// new since the last call is read and parsed, nothing else. A file that
/// shrank is read again from its start.
pub(crate) fn jsonl(path: &Path, line: fn(&Value, &mut Ctx)) -> Ctx {
    if let Some(bytes) = END.with(|e| e.get()) {
        return jsonl_end(path, line, bytes);
    }
    // Parse outside the lock so other transcripts can be read in parallel.
    let taken = TAILS.lock().unwrap().as_mut().and_then(|tails| tails.remove(path));
    let mut tail = taken.map(|(_, t)| t).unwrap_or_default();
    extend(path, line, &mut tail);
    let ctx = tail.ctx.clone();
    let mut guard = TAILS.lock().unwrap();
    let tails = guard.get_or_insert_with(HashMap::new);
    let mut size = tails.values().fold(tail.weight(), |n, (_, t)| n.saturating_add(t.weight()));
    while tails.len() >= RECENT || size > RECENT_BYTES {
        let Some((key, _)) = tails.iter().min_by_key(|(_, (time, _))| time) else { break };
        if let Some((_, old)) = tails.remove(&key.clone()) {
            size = size.saturating_sub(old.weight());
        }
    }
    tails.insert(path.to_path_buf(), (std::time::Instant::now(), tail));
    ctx
}

fn extend(path: &Path, line: fn(&Value, &mut Ctx), tail: &mut Tail) {
    let len = std::fs::metadata(path).map_or(0, |m| m.len());
    if len < tail.offset {
        *tail = Tail::default();
    } else if len < tail.scanned {
        tail.scanned = tail.offset;
    }
    if len <= tail.scanned { return; }
    let Ok(mut file) = std::fs::File::open(path) else { return };
    let chunk = (len - tail.scanned).min(CHUNK as u64);
    let mut buf = vec![0; chunk as usize];
    while tail.scanned < len {
        let n = (len - tail.scanned).min(chunk) as usize;
        if file.seek(SeekFrom::Start(tail.scanned)).is_err() || file.read_exact(&mut buf[..n]).is_err() { return; }
        // A split record can be megabytes. Scan only new bytes until the newline arrives.
        let Some(last) = buf[..n].iter().rposition(|b| *b == b'\n') else {
            tail.scanned += n as u64;
            continue;
        };
        let end = tail.scanned + last as u64 + 1;
        let Ok(size) = usize::try_from(end - tail.offset) else { return };
        if tail.scanned > tail.offset {
            if size > buf.len() {
                buf = vec![0; size];
            }
            if file.seek(SeekFrom::Start(tail.offset)).is_err() || file.read_exact(&mut buf[..size]).is_err() { return; }
        }
        for v in parse_lines(&buf[..size]).into_iter().flatten() {
            line(&v, &mut tail.ctx);
        }
        let start = buf[..size-1].iter().rposition(|b| *b == b'\n').map_or(0, |i| i+1);
        tail.last_record = record_hash(&buf[start..size]).ok().map(|h| (tail.offset + start as u64, h));
        tail.offset = end;
        tail.scanned = if tail.scanned + n as u64 == len { len } else { end };
    }
}

/// Follow one conversation. For plain append-only transcripts keep a single parser, owned by
/// this follower, so closing the conversation releases it and an idle poll costs one stat.
pub struct Follower {
    conv: Conversation,
    line: Option<fn(&Value, &mut Ctx)>,
    tail: Tail,
}

fn parser(agent: &str) -> Option<fn(&Value, &mut Ctx)> {
    match agent {
        "claude" => Some(claude::line),
        "codex" => Some(codex::line),
        "agy" => Some(agy::line),
        "pi" => Some(pi::line),
        _ => None,
    }
}

impl Follower {
    pub fn new(conv: Conversation) -> Self {
        Self { line: parser(conv.agent), conv, tail: Tail::default() }
    }

    /// Follows from the last `bytes` of a long transcript, not all of it: its turns numbered from
    /// `FROM_END` on, and where in the transcript they begin, for `read_before` (None: from its start).
    /// Agents whose transcript is not one turn a line (pi's tree, opencode's database) are read whole.
    pub fn from_end(conv: Conversation, bytes: u64) -> (Self, Option<u64>) {
        let mut f = Self::new(conv);
        let len = std::fs::metadata(&f.conv.file).map_or(0, |m| m.len());
        if f.line.is_none() || f.conv.agent == "pi" || len <= bytes {
            return (f, None);
        }
        let Some(start) = page_start(&f.conv.file, len, bytes).filter(|&s| s > 0) else { return (f, None) };
        f.tail.offset = start;
        f.tail.scanned = start;
        f.tail.ctx.first = FROM_END;
        f.tail.ctx.unmatched = Some(HashMap::new());
        (f, Some(start))
    }

    /// Read the preceding page with the outcomes already seen in newer pages.
    pub fn read_before(&mut self, end: u64, bytes: u64, below: u64) -> (Vec<Turn>, Option<u64>) {
        read_page(&self.conv, end, bytes, below, &mut self.tail.ctx.unmatched)
    }

    /// The name the agent gave the conversation (claude's ai-title), or you did: "" while it has none.
    pub fn title(&self) -> &str {
        &self.tail.ctx.title
    }

    /// When its last turn was refused at the limit of the agent's plan, as its file says.
    pub fn refused(&self) -> Option<i64> { self.tail.ctx.refused }

    /// New turns and edits to earlier ones, in their original order.
    pub fn changes(&mut self) -> Vec<Turn> {
        self.changes_with_truncation().0
    }

    /// If a transcript shrank or lost a pending reply, also return the last turn number
    /// to keep before applying the changes. Zero means to discard all previous turns.
    pub fn changes_with_truncation(&mut self) -> (Vec<Turn>, Option<u64>) {
        if let Some(line) = self.line {
            let offset = self.tail.offset;
            let sent = self.tail.ctx.sent;
            extend(&self.conv.file, line, &mut self.tail);
            let ctx = &mut self.tail.ctx;
            // Claude and Codex can create a subagent file without touching the parent.
            if !ctx.subs.is_empty() {
                match self.conv.agent {
                    "claude" => claude::link(&self.conv, ctx),
                    "codex" => codex::link(&self.conv, ctx),
                    "agy" if offset != self.tail.offset => agy::link(&self.conv, ctx),
                    _ => {}
                }
            }
            let mut changes = if self.conv.agent == "pi" {
                pi::changes(&self.conv.file, ctx)
            } else {
                ctx.changes(ctx.turns.len())
            };
            if offset != self.tail.offset && let Some(pages) = &mut ctx.unmatched {
                let completed = pages.extract_if(|_, t| t.n != 0 && !t.status.is_empty());
                let count = changes.len();
                changes.extend(completed.map(|(_, t)| t));
                if changes.len() != count { changes.sort_by_key(|t| t.n); }
            }
            let keep = if self.tail.offset < offset {
                Some(0)
            } else {
                (ctx.sent < sent).then_some(ctx.first + ctx.sent as u64)
            };
            return (changes, keep);
        }
        let turns = read(&self.conv);
        let keep = (turns.len() < self.tail.ctx.turns.len()).then_some(turns.len() as u64);
        let changed = turns.iter().enumerate().filter(|(i, t)| self.tail.ctx.turns.get(*i) != Some(*t)).map(|(_, t)| t.clone()).collect();
        self.tail.ctx = Ctx { turns: Turns { kept: turns, ..Turns::default() }, ..Ctx::default() };
        (changed, keep)
    }
}

/// What a transcript followed from its end numbers its turns from: earlier parts go beneath it.
pub const FROM_END: u64 = 1 << 40;

/// Start on a record boundary. If the last record fills the page, widen the search until
/// we include its start. Never use the newline at `end` as the next page's own cursor.
fn page_start(path: &Path, end: u64, bytes: u64) -> Option<u64> {
    use std::io::BufRead;
    let mut width = bytes.max(1);
    if width >= end { return Some(0); }
    let mut f = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    while width < end {
        let at = end - width - 1;
        f.seek(SeekFrom::Start(at)).ok()?;
        let skipped = (&mut f).take(width).skip_until(b'\n').ok()? as u64;
        if skipped > 0 && skipped < width { return Some(at + skipped); }
        width = width.saturating_mul(2);
    }
    Some(0)
}

/// The turns of a page before `end`, numbered on to just beneath `below`; and where they begin
/// (None: at its start). A tool call's result past `end` is not found: the call shows unfinished.
pub fn read_before(c: &Conversation, end: u64, bytes: u64, below: u64) -> (Vec<Turn>, Option<u64>) {
    read_page(c, end, bytes, below, &mut None)
}

fn read_page(c: &Conversation, end: u64, bytes: u64, below: u64, unmatched: &mut Option<HashMap<String, Turn>>) -> (Vec<Turn>, Option<u64>) {
    let Some(line) = parser(c.agent) else { return (vec![], None) };
    let Some(start) = page_start(&c.file, end, bytes) else { return (vec![], None) };
    // a chunk at a time, of whole lines: a search's gigabyte read at once held three
    let Ok(mut f) = std::fs::File::open(&c.file) else { return (vec![], Some(start)) };
    let mut ctx = Ctx { unmatched: unmatched.take(), ..Ctx::default() };
    let (mut at, mut size, mut buf) = (start, CHUNK as u64, Vec::new());
    while at < end {
        buf.resize((end - at).min(size) as usize, 0);
        if f.seek(SeekFrom::Start(at)).and_then(|_| f.read_exact(&mut buf)).is_err() { break; }
        let whole = if at + buf.len() as u64 == end { buf.len() } else if let Some(i) = buf.iter().rposition(|b| *b == b'\n') { i + 1 } else {
            size *= 2; // a line longer than a chunk: read whole
            continue;
        };
        for v in parse_lines(&buf[..whole]).into_iter().flatten() {
            line(&v, &mut ctx);
        }
        (at, size) = (at + whole as u64, CHUNK as u64);
    }
    match c.agent {
        "claude" => claude::link(c, &mut ctx),
        "codex" => codex::link(c, &mut ctx),
        "agy" => agy::link(c, &mut ctx),
        _ => {}
    }
    let mut turns = ctx.turns.into_vec();
    let from = below.saturating_sub(turns.len() as u64);
    for (i, t) in turns.iter_mut().enumerate() {
        t.n = from + i as u64;
    }
    if let Some(mut pages) = ctx.unmatched {
        if start == 0 { pages.retain(|_, t| t.n != 0); }
        for (id, i) in ctx.calls {
            let t = &turns[i];
            if t.status.is_empty() && t.is_edit() { pages.insert(id, t.clone()); }
        }
        if start > 0 || !pages.is_empty() { *unmatched = Some(pages); }
    }
    (turns, (start > 0).then_some(start))
}

/// Where the last line before `end` that holds `words` (in any case) begins: for a search to read a
/// transcript from there (`read_before`), not all of it. Looked for in its bytes, nothing parsed: words
/// written escaped there (a quote, a line's end) are not found.
pub fn find_before(c: &Conversation, end: u64, words: &str) -> Option<u64> {
    let q = words.to_ascii_lowercase();
    if q.is_empty() || parser(c.agent).is_none() { return None; }
    let mut f = std::fs::File::open(&c.file).ok()?;
    let (mut at, mut found) = (0, None);
    let mut buf = vec![0; CHUNK];
    while at < end {
        let n = (end - at).min(CHUNK as u64) as usize;
        f.seek(SeekFrom::Start(at)).ok()?;
        f.read_exact(&mut buf[..n]).ok()?;
        // ponytail: whole lines a chunk; one longer than a chunk is cut, a match in it found from the cut
        let whole = if at + n as u64 == end { n } else { buf[..n].iter().rposition(|b| *b == b'\n').map_or(n, |i| i + 1) };
        buf[..whole].make_ascii_lowercase();
        let text = String::from_utf8_lossy(&buf[..whole]);
        if let Some(i) = text.rfind(&q) {
            found = Some(at + text[..i].rfind('\n').map_or(0, |l| l + 1) as u64);
        }
        at += whole as u64;
    }
    found
}

/// The turns of a transcript's last `bytes`, from the first whole line in them; nothing kept.
fn jsonl_end(path: &Path, line: fn(&Value, &mut Ctx), bytes: u64) -> Ctx {
    let mut ctx = Ctx::default();
    let Ok(mut f) = std::fs::File::open(path) else { return ctx };
    let len = f.metadata().map_or(0, |m| m.len());
    let Some(from) = page_start(path, len, bytes) else { return ctx };
    if f.seek(SeekFrom::Start(from)).is_err() { return ctx; }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return ctx;
    }
    let upto = buf.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    for v in parse_lines(&buf[..upto]).into_iter().flatten() {
        line(&v, &mut ctx);
    }
    ctx
}

/// What a conversation is said to hold: the first thing asked, the last said, its turns, its model and when that replied.
pub(crate) type Head = (String, String, u64, String, i64);

/// Heads already read, by the file (or session) they were read from and its age and size: kept on
/// disk between runs, so mallee started again reads only what changed (a repository's transcripts
/// run to gigabytes). A head is None for what had nothing in it.
static KEPT: Mutex<Option<HashMap<String, (i64, u64, Option<Head>)>>> = Mutex::new(None);
static KEPT_NEW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn kept_file() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"));
    // named for how heads are read: a reader that reads differently starts a new one
    base.join("mallee-threads").join("heads-16.json")
}

/// The head kept for `key` while it is still `at` old and `len` long.
pub(crate) fn kept(key: &str, at: i64, len: u64) -> Option<Option<Head>> {
    let mut k = KEPT.lock().unwrap();
    let k = k.get_or_insert_with(|| std::fs::read(kept_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    k.get(key).filter(|(a, l, _)| *a == at && *l == len).map(|(_, _, h)| h.clone())
}

/// What was kept for `key` however it has changed since: how much of it was read, and its head then.
pub(crate) fn kept_before(key: &str) -> Option<(u64, Option<Head>)> {
    let mut k = KEPT.lock().unwrap();
    let k = k.get_or_insert_with(|| std::fs::read(kept_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    k.get(key).map(|(_, l, h)| (*l, h.clone()))
}

pub(crate) fn keep(key: String, at: i64, len: u64, head: Option<Head>) {
    KEPT.lock().unwrap().get_or_insert_with(Default::default).insert(key, (at, len, head));
    KEPT_NEW.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Cache files contain private conversation text.
fn save_cache(path: &Path, data: &impl serde::Serialize) -> std::io::Result<()> {
    replaced(path, |out| serde_json::to_writer(out, data).map_err(std::io::Error::other))
}

/// Streams to a private sibling, then replaces the file at once: a full disk leaves what was there.
fn replaced(path: &Path, write: impl FnOnce(&mut std::io::BufWriter<std::fs::File>) -> std::io::Result<()>) -> std::io::Result<()> {
    use std::io::{BufWriter, Write};
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = BufWriter::new(options.open(&tmp)?);
    let result = write(&mut out)
        .and_then(|_| out.flush()).and_then(|_| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

pub(crate) fn save_kept() {
    if KEPT_NEW.swap(false, std::sync::atomic::Ordering::Relaxed)
        && let Some(heads) = KEPT.lock().unwrap().as_mut()
    {
        // other programs keep heads in the same file (every mallee open, each CLI run): what they kept
        // since this one read it is taken in, not written over, else each reads again what another read
        let file = kept_file();
        let disk: HashMap<String, (i64, u64, Option<Head>)> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        merge_kept(heads, disk);
        let _ = save_cache(&file, heads);
    }
}

/// Heads kept elsewhere taken into these: of two for a file, the one read further into it.
fn merge_kept(heads: &mut HashMap<String, (i64, u64, Option<Head>)>, other: HashMap<String, (i64, u64, Option<Head>)>) {
    for (key, theirs) in other {
        match heads.get(&key) {
            Some(mine) if mine.1 >= theirs.1 => {}
            _ => { heads.insert(key, theirs); }
        }
    }
}

/// Listing a JSONL file needs only its head. A full read also keeps every turn for the next read.
fn file_head(path: &Path, line: fn(&Value, &mut Ctx)) -> Option<Head> {
    let meta = path.metadata().ok()?;
    let len = meta.len();
    let at = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i64);
    let key = path.to_string_lossy();
    if let Some(h) = kept(&key, at, len) {
        return h;
    }
    let before = kept_before(&key).and_then(|(read, h)| Some((read, h?))).filter(|(read, _)| *read < len);
    let (head, read) = scan_head(path, line, before, usize::MAX, |_| false);
    keep(key.into_owned(), if read == len { at } else { 0 }, read, head.clone());
    head
}

fn include((asked, said, n, model, model_at): &mut Head, turn: Turn) {
    if let Some(u) = turn.usage.filter(|u| !u.model.is_empty() && !u.model.starts_with('<')) {
        *model = u.model;
        *model_at = turn::seconds(&turn.at).unwrap_or(0);
    }
    match turn.kind.as_str() {
        "asked" => {
            *n += 1;
            take_title(asked, &turn.text);
        }
        "said" => *said = turn.text,
        _ => {}
    }
}

fn summary(path: &Path, line: fn(&Value, &mut Ctx), from: Option<(u64, Head)>) -> (Option<Head>, u64) {
    // Claude's large image and tool output records are skipped when listing, and what says nothing of
    // its head is not parsed (a first listing of a repository's 1.7 GB took 4 s of CPU)
    scan_head(path, line, from, 256 * 1024, claude::needless)
}

/// A transcript's head, carried on from the end of its last whole line.
fn scan_head(path: &Path, line: fn(&Value, &mut Ctx), from: Option<(u64, Head)>, max_line: usize, skip: fn(&[u8]) -> bool) -> (Option<Head>, u64) {
    let (start, before) = from.unzip();
    let mut had = before.is_some();
    let mut head = before.unwrap_or_default();
    let Ok((ctx, read)) = scan_lines(path, line, start.unwrap_or(0), max_line, skip, |turn| {
        had = true;
        include(&mut head, turn);
    }) else { return (None, 0) };
    // The cached name hides the first request and any previous explicit rename.
    let cleared = ctx.renamed && ctx.title.is_empty();
    let generated = !ctx.renamed && !ctx.title.is_empty();
    if start.is_some() && (cleared || generated) {
        return scan_head(path, line, None, max_line, skip);
    }
    if !ctx.title.is_empty() {
        head.0 = ctx.title;
    }
    head.1 = one_line(&head.1);
    if !ctx.model.is_empty() {
        head.3 = ctx.model;
        head.4 = head.4.max(ctx.model_at);
    }
    (had.then_some(head), read)
}

/// For titles, words and commits. These need no later edits to earlier turns.
/// A line `skip` says nothing of is not parsed.
fn scan_lines(path: &Path, line: fn(&Value, &mut Ctx), start: u64, max_line: usize, skip: fn(&[u8]) -> bool, mut take: impl FnMut(Turn)) -> std::io::Result<(Ctx, u64)> {
    use std::io::BufRead;
    let mut file = std::fs::File::open(path)?;
    if start != 0 {
        file.seek(SeekFrom::Start(start))?;
    }
    // a large buffer: 8 KB at a time a first listing made 200,000 reads of a repository's 1.7 GB
    let mut f = std::io::BufReader::with_capacity(1 << 20, file);
    let (mut ctx, mut read) = (Ctx::default(), start);
    let mut consumed = start;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        // Discard oversized attachments a piece at a time. Only advance the cursor at a newline.
        let got = (&mut f).take(max_line as u64).read_until(b'\n', &mut bytes)?;
        if got == 0 { break }
        consumed += got as u64;
        if bytes.last() != Some(&b'\n') {
            continue;
        }
        let size = consumed - read;
        read = consumed;
        if size > max_line as u64 || skip(&bytes) {
            continue;
        }
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes).or_else(|_| serde_json::from_str(&String::from_utf8_lossy(&bytes))) {
            line(&v, &mut ctx);
        }
        // Later tool results and answers can change earlier turns, but never their titles or counts.
        for turn in ctx.turns.drain_from(0) {
            take(turn);
        }
        ctx.subs.clear();
        ctx.calls.clear();
        ctx.asks.clear();
    }
    Ok((ctx, read))
}

/// Between a handoff's words and what the person says with them.
pub const SAID: &str = "\n\nWhat I say now:\n\n";

/// What the person said with a handoff, whatever line breaks the agent's file has: pasted ones can be kept there as carriage returns.
pub fn said(text: &str) -> Option<&str> {
    ["\n", "\r\n", "\r"].iter().find_map(|br| text.split_once(&SAID.replace('\n', br))).map(|(_, said)| said)
}

/// What names a thread from what was asked: one line of it; of a thread carried on from another
/// (mallee sub start --from), its task, not what was carried; of one given mallee's memory first
/// (agy), its task, not the memory.
pub fn title(text: &str) -> String {
    let text = text.rsplit_once("\n\nYour task now: ").map_or(text, |x| x.1);
    // of one handed over by mallee ("Read …/mallee/handoffs/… first", then "What I say now:"), what was said with it
    let text = if text.starts_with("Read ") && text.contains("/mallee/handoffs/") { said(text).unwrap_or(text) } else { text };
    let mut rest = text;
    if text.starts_with("Memory koala keeps:") {
        for part in text.split("\n\n") {
            if !(part.starts_with("Memory koala keeps:") || part.starts_with("Everywhere:\n") || part.starts_with("In this repository:\n")) {
                rest = &text[part.as_ptr() as usize - text.as_ptr() as usize..];
                break;
            }
        }
    }
    // what was added in the browser names no thread: the words before it, or with none the first one's name
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if let Some(name) = added(line) {
            rest = if rest[..at].trim().is_empty() { name } else { &rest[..at] };
            break;
        }
        at += line.len();
    }
    // nor the sign an agent puts for a pasted picture before the words, unless it is all there is
    let words = unsigned(rest);
    one_line(if words.is_empty() { rest } else { words }.trim_start_matches("/goal "))
}

/// Past the `[Image #n]` signs at its start.
fn unsigned(text: &str) -> &str {
    let mut text = text.trim();
    while let Some((_, rest)) = text.strip_prefix("[Image #").and_then(|t| t.split_once(']')) { text = rest.trim_start(); }
    text
}

/// The name in a line that `mallee web` wrote for a file added to a message (`src/web/added.rs`): `name (id): path`, a
/// picture's path taken out again as it was typed.
fn added(line: &str) -> Option<&str> {
    let line = unsigned(line);
    line.match_indices("):").find_map(|(at, _)| {
        let (name, id) = line[..at].rsplit_once(" (")?;
        let path = line[at + 2..].trim();
        (id.len() == 12 && id.bytes().all(|b| b.is_ascii_hexdigit()) && (path.is_empty() || path.starts_with("[Image") || path.contains(&format!("web-files/{id}")))).then_some(name)
    })
}

#[cfg(test)]
#[test]
fn an_added_file_names_no_thread_by_its_path() {
    let file = "beds.csv (e4ad7c153307): /tmp/x/web-files/e4ad7c153307.csv";
    assert_eq!(title(file), "beds.csv");
    assert_eq!(title(&format!("Count these\n\n{file}\nb.txt (0123456789ab): /tmp/x/web-files/0123456789ab.txt")), "Count these");
    assert_eq!(title("[Image #1] mug.png (3f0c9a41b27e):"), "mug.png");
    // as claude keeps words with a picture: its sign before them, the file's line after
    assert_eq!(title("[Image #1] What is in the box? One word.\n\nmug.png (3f0c9a41b27e):"), "What is in the box? One word.");
    assert_eq!(title("[Image #1]"), "[Image #1]");
    assert_eq!(title("mug.png (3f0c9a41b27e): [Image #1]"), "mug.png");
    assert_eq!(title("Look at beds (e4ad7c153307): all of it"), "Look at beds (e4ad7c153307): all of it");
}

fn named(title: &str, request: String) -> String {
    if title.trim().is_empty() { request } else { one_line(title) }
}

// A command names a thread only until the first real request.
fn take_title(asked: &mut String, text: &str) {
    if !asked.is_empty() && !asked.starts_with('/') { return; }
    let next = title(text);
    if !next.is_empty() && (asked.is_empty() || !next.starts_with('/')) { *asked = next; }
}

pub(crate) fn head_of(turns: &[Turn]) -> (String, String, u64) {
    let (mut asked, mut n) = (String::new(), 0);
    for t in turns.iter().filter(|t| t.kind == "asked") {
        take_title(&mut asked, &t.text);
        n += 1;
    }
    let said = turns.iter().rev().find(|t| t.kind == "said").map(|t| one_line(&t.text)).unwrap_or_default();
    (asked, said, n)
}

#[cfg(test)]
mod tests {
    #[test]
    fn heads_kept_by_another_program_are_taken_in_not_written_over() {
        let h = |s: &str| Some((s.to_string(), String::new(), 1, String::new(), 0));
        let mut mine = std::collections::HashMap::from([("a".to_string(), (1, 100, h("mine a"))), ("b".to_string(), (1, 50, h("mine b")))]);
        let theirs = std::collections::HashMap::from([("b".to_string(), (2, 80, h("their b"))), ("c".to_string(), (1, 10, h("their c"))), ("a".to_string(), (0, 40, h("old a")))]);
        super::merge_kept(&mut mine, theirs);
        assert_eq!(mine["a"].2, h("mine a"), "mine read further");
        assert_eq!(mine["b"].2, h("their b"), "theirs read further");
        assert_eq!(mine["c"].2, h("their c"), "only theirs");
    }


    #[test]
    fn one_line_collapses_spaces_before_cutting_at_character_200() {
        assert_eq!(one_line("   \n "), "");
        assert_eq!(one_line("  two\t words \n"), "two words");
        let title = "🦀".repeat(200);
        assert_eq!(one_line(&format!("{title} \n")), title);
        assert_eq!(one_line(&format!("{title}next")), format!("{title}…"));
    }

    #[test]
    fn reading_many_transcripts_releases_older_cursors_and_keeps_copies_distinct() {
        let root = std::env::temp_dir().join(format!("mallee-reads-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let read = |i: usize| {
            let file = root.join(format!("{i}.jsonl"));
            std::fs::write(&file, format!("{}\n", json!({"type":"user","message":{"content":format!("question {i}")}}))).unwrap();
            let c = Conversation { agent: "claude", id: "copied".into(), file, ..Default::default() };
            assert_eq!(crate::read(&c)[0].text, format!("question {i}"));
        };
        for i in 0..=RECENT {
            read(i);
        }
        let guard = TAILS.lock().unwrap();
        let tails = guard.as_ref().unwrap();
        assert!(tails.len() <= RECENT);
        assert!(!tails.contains_key(&root.join("0.jsonl")));
        drop(guard);
        read(0);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// held by a test while it names CLAUDE_CONFIG_DIR's value
    static CLAUDE_HOME: Mutex<()> = Mutex::new(());

    #[test]
    fn a_claude_thread_is_found_by_its_id_without_reading_it() {
        let home = std::env::temp_dir().join(format!("mallee-find-{}", std::process::id()));
        let cwd = "/work/find-me";
        let dir = home.join(".claude/projects").join(claude::name_of(cwd));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("abc.jsonl"), "not read\n").unwrap();
        let _held = CLAUDE_HOME.lock().unwrap_or_else(|e| e.into_inner());
        let was = std::env::var_os("CLAUDE_CONFIG_DIR");
        // SAFETY: the tests that name CLAUDE_CONFIG_DIR's value take turns (CLAUDE_HOME)
        unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", home.join(".claude")) };
        let found = find(Some("claude"), &[cwd.to_string()], "abc");
        let missing = find(Some("claude"), &[cwd.to_string()], "nope");
        match was { Some(v) => unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", v) }, None => unsafe { std::env::remove_var("CLAUDE_CONFIG_DIR") } }
        let found = found.expect("found by its file's name");
        assert_eq!((found.file, found.cwd.as_str()), (dir.join("abc.jsonl"), cwd));
        assert!(missing.is_none());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_transcript_followed_from_its_end_and_read_back_page_by_page_is_the_whole_of_it() {
        let file = std::env::temp_dir().join(format!("mallee-from-end-{}.jsonl", std::process::id()));
        let lines: String = (0..200).map(|i| format!("{}\n", json!({"type":"user","message":{"content":format!("question {i}")}}))).collect();
        std::fs::write(&file, &lines).unwrap();
        let c = Conversation { agent: "claude", id: "from-end".into(), file: file.clone(), ..Default::default() };
        let whole: Vec<String> = crate::read(&c).into_iter().map(|t| t.text).collect();
        let (mut f, mut start) = Follower::from_end(c.clone(), 1000);
        let mut got = f.changes();
        assert!(start.is_some() && got.len() < 200, "only the end read");
        assert_eq!(got[0].n, FROM_END + 1);
        while let Some(end) = start {
            let below = got[0].n;
            let (page, from) = read_before(&c, end, 1000, below);
            assert_eq!(page.last().map(|t| t.n + 1), Some(below), "numbered on to just beneath");
            got.splice(0..0, page);
            start = from;
        }
        assert_eq!(got.iter().map(|t| t.text.clone()).collect::<Vec<_>>(), whole);
        assert!(got.windows(2).all(|w| w[0].n < w[1].n));
        // a search reads from the line it is found on
        let end = std::fs::metadata(&file).unwrap().len();
        let at = find_before(&c, end - 10, "QUESTION 7\"").unwrap();
        let (found, _) = read_before(&c, end - 10, end - 10 - at, 1);
        assert_eq!(found[0].text, "question 7");
        assert!(find_before(&c, end, "not there").is_none());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_linked_child_can_appear_go_quiet_and_resume() {
        let file = std::env::temp_dir().join(format!("mallee-child-watch-{}.jsonl", std::process::id()));
        let sub = Turn { note: format!("codex:{}", file.display()), ..Default::default() };
        let missing = SubFile::watch(&sub).unwrap();
        let f = std::fs::File::create_new(&file).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(121)).unwrap();
        let quiet = SubFile::watch(&sub).unwrap();
        assert!(quiet != missing && !quiet.fresh);
        std::fs::write(&file, "{}\n").unwrap();
        let resumed = SubFile::watch(&sub).unwrap();
        assert!(resumed != quiet && resumed.fresh);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn paged_edits_keep_their_rejection_or_recorded_hunks() {
        use std::io::Write;
        let file = std::env::temp_dir().join(format!("mallee-paged-edits-{}.jsonl", std::process::id()));
        let call = |id: &str| json!({"type":"tool_use","name":"Edit","id":id,"input":{"file_path":id,"old_string":"a","new_string":"b"}});
        let calls = json!({"type":"assistant","message":{"content":[call("declined"),call("applied"),call("late"),call("pending")]}});
        let ok = |id: &str| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":"ok"}]},
            "toolUseResult":{"structuredPatch":[{"oldStart":1,"oldLines":1,"newStart":1,"newLines":1,"lines":["-a","+b"]}]}});
        let no = |id: &str| json!({"type":"user","toolUseResult":"User rejected tool use","message":{"content":[
            {"type":"tool_result","tool_use_id":id,"is_error":true,"content":"declined"}]}});
        let mut declined = no("declined");
        declined["permissionDecision"] = json!({"decision":"reject","source":"user_reject"});
        let tail = format!("{}\n{declined}\n", ok("applied"));
        std::fs::write(&file, format!("{calls}\n{tail}")).unwrap();
        let c = Conversation { agent: "claude", file, ..Default::default() };
        let (mut f, start) = Follower::from_end(c.clone(), tail.len() as u64);
        assert!(f.changes().is_empty());
        let (older, _) = f.read_before(start.unwrap(), CHUNK as u64, FROM_END + 1);
        assert_eq!(older[0].status, "rejected");
        assert!(older[0].refused_by_user);
        assert_eq!(older[1].status, "ok");
        assert_eq!(older[1].patch, "@@ -1,1 +1,1 @@\n-a\n+b");
        assert!(older[2..].iter().all(|t| t.status.is_empty()));
        // A call can be paged into view before its result is appended to the live tail.
        let mut log = std::fs::OpenOptions::new().append(true).open(&c.file).unwrap();
        writeln!(log, "{}\n{}", no("pending"), ok("late")).unwrap();
        let updated = f.changes();
        assert_eq!(updated.len(), 2);
        assert_eq!(updated[0].n, older[2].n);
        assert_eq!(updated[0].status, "ok");
        assert_eq!(updated[0].patch, older[1].patch);
        assert_eq!(updated[1].n, older[3].n);
        assert_eq!(updated[1].status, "rejected");
        assert!(!updated[1].refused_by_user);
        assert!(f.changes().is_empty());
        std::fs::remove_file(c.file).unwrap();
    }

    #[test]
    fn oversized_records_survive_tail_and_backward_reads() {
        let file = std::env::temp_dir().join(format!("mallee-long-record-{}.jsonl", std::process::id()));
        let ask = |word: &str| format!("{}\n", json!({"type":"user","message":{"content":word},"pad":"x".repeat(CHUNK)}));
        std::fs::write(&file, format!("{}{}{}", ask("one"), ask("two"), ask("three"))).unwrap();
        let c = Conversation { agent: "claude", file, ..Default::default() };
        let bytes = CHUNK as u64;
        let (mut f, mut before) = Follower::from_end(c.clone(), bytes);
        let mut turns = f.changes();
        assert_eq!(turns.last().unwrap().text, "three");
        assert_eq!(read_end(&c, bytes).last().unwrap().text, "three");
        assert!(before.is_some());
        while let Some(end) = before {
            let (older, next) = read_before(&c, end, bytes, turns[0].n);
            assert!(next.is_none_or(|n| n < end));
            turns.splice(..0, older);
            before = next;
        }
        assert_eq!(turns.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["one", "two", "three"]);
        std::fs::remove_file(c.file).unwrap();
    }

    #[test]
    fn follow_scans_a_split_record_once_and_parses_it_when_complete() {
        use std::io::Write;
        let file = std::env::temp_dir().join(format!("mallee-partial-{}.jsonl", std::process::id()));
        let mut f = std::fs::File::create(&file).unwrap();
        let mut reader = Follower::new(Conversation { agent: "claude", file: file.clone(), ..Default::default() });
        let text = "x".repeat(CHUNK + 1) + "🍎";
        let message = json!({"type":"user","message":{"content":text}}).to_string();
        let cut = message.find('🍎').unwrap() + 1;
        for bytes in message.as_bytes()[..cut].chunks(CHUNK / 2) {
            f.write_all(bytes).unwrap();
            assert!(reader.changes().is_empty());
            assert_eq!(reader.tail.scanned, f.metadata().unwrap().len());
            assert_eq!(reader.tail.offset, 0);
        }
        f.write_all(&message.as_bytes()[cut..]).unwrap();
        let next = json!({"type":"user","message":{"content":"next"}});
        writeln!(f, "\n{next}").unwrap();
        let turns = reader.changes();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].text, text);
        assert_eq!(turns[1].text, "next");
        assert!(reader.changes().is_empty());
        // Truncating just the pending bytes keeps earlier turns and numbering.
        write!(f, "{message}").unwrap();
        assert!(reader.changes().is_empty());
        f.set_len(reader.tail.offset).unwrap();
        f.seek(SeekFrom::End(0)).unwrap();
        writeln!(f, "{next}").unwrap();
        assert_eq!(reader.changes()[0].n, 3);
        std::fs::write(&file, format!("{next}\n")).unwrap();
        let (turns, keep) = reader.changes_with_truncation();
        assert_eq!(keep, Some(0));
        assert_eq!((turns.len(), turns[0].n), (1, 1));
        assert_eq!(reader.changes_with_truncation(), (vec![], None));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_follower_reports_delayed_results_and_only_complete_appends() {
        use std::io::Write;
        let file = std::env::temp_dir().join(format!("mallee-follow-{}.jsonl", std::process::id()));
        let mut f = std::fs::File::create(&file).unwrap();
        let mut reader = Follower::new(Conversation { agent: "claude", file: file.clone(), ..Default::default() });
        let message = |part: Value| json!({"type":"assistant","message":{"content":[part]}});
        let tool = message(json!({"type":"tool_use","name":"Bash","id":"a","input":{"command":"ls"}}));
        let text = message(json!({"type":"text","text":"waiting"}));
        writeln!(f, "{tool}\n{text}").unwrap();
        assert_eq!(reader.changes().len(), 2);
        assert!(reader.changes().is_empty());
        let result = json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"a","content":"file.txt"}]}});
        write!(f, "{result}").unwrap();
        assert!(reader.changes().is_empty());
        writeln!(f, "\n{text}").unwrap();
        let changed = reader.changes();
        assert_eq!(changed.iter().map(|t| t.n).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(changed[0].output, "file.txt");
        assert!(reader.tail.ctx.turns[1].text.is_empty(), "released after delivery");
        assert_eq!(changed[0].status, "ok");
        assert!(reader.changes().is_empty());
        assert!(!TAILS.lock().unwrap().as_ref().is_some_and(|tails| tails.contains_key(&file)));
        std::fs::write(&file, format!("{text}\n")).unwrap();
        assert_eq!(reader.changes()[0].n, 1);
        assert_eq!(reader.tail.ctx.turns.len(), 1);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_subagent_can_get_its_file_after_the_parent_is_idle() {
        let file = std::env::temp_dir().join(format!("mallee-subfile-{}.jsonl", std::process::id()));
        let call = format!("late-{}", std::process::id());
        let task = json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Agent","id":call,"input":{"description":"test"}}]}});
        std::fs::write(&file, format!("{task}\n")).unwrap();
        let mut reader = Follower::new(Conversation { agent: "claude", file: file.clone(), ..Default::default() });
        assert!(reader.changes()[0].note.is_empty());
        let sub = file.with_extension("").join("subagents");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("test.meta.json"), json!({"toolUseId":call}).to_string()).unwrap();
        assert!(reader.changes()[0].note.ends_with("test.jsonl"));
        assert!(reader.changes().is_empty());
        std::fs::remove_dir_all(file.with_extension("")).unwrap();
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_follower_reports_late_usage_even_as_a_subagent_starts() {
        use std::io::Write;
        let file = std::env::temp_dir().join(format!("mallee-follow-sub-{}.jsonl", std::process::id()));
        let mut f = std::fs::File::create(&file).unwrap();
        let c = Conversation { agent: "codex", file: file.clone(), ..Default::default() };
        let mut reader = Follower::new(c.clone());
        let answer = json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"text":"starting"}]}});
        writeln!(f, "{answer}").unwrap();
        assert_eq!(reader.changes().len(), 1);
        let usage = json!({"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"output_tokens":7}}}});
        let sub = json!({"type":"response_item","payload":{"type":"function_call","name":"spawn_agent","arguments":"{}"}});
        writeln!(f, "{usage}\n{sub}").unwrap();
        let changed = reader.changes();
        assert_eq!(changed, read(&c));
        assert_eq!(changed[0].usage.as_ref().unwrap().out, 7);
        assert_eq!(changed[1].kind, "sub");
        assert!(reader.changes().is_empty());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_long_transcripts_end_is_read_apart_from_its_whole() {
        let dir = std::env::temp_dir().join(format!("mallee-threads-end-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("c.jsonl");
        let ask = |t: &str| format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"{t}\"}}}}\n");
        let body: String = (0..2000).map(|i| ask(&format!("question {i}"))).collect();
        std::fs::write(&file, &body).unwrap();
        let c = Conversation { agent: "claude", file: file.clone(), ..Default::default() };
        let end = read_end(&c, 2000);
        assert!(!end.is_empty() && end.len() < 100, "only the end: {}", end.len());
        assert_eq!(end.last().map(|t| t.text.as_str()), Some("question 1999"));
        assert_eq!(read(&c).len(), 2000, "the whole read is not the end's");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lines_parsed_side_by_side_keep_their_order() {
        let body: String = (0..40_000).map(|i| format!("{{\"n\":{i},\"pad\":\"{}\"}}\n", "x".repeat(20))).collect::<String>() + "not json\n";
        assert!(body.len() > 1 << 20, "enough to be split across cores");
        let got = parse_lines(body.as_bytes());
        assert_eq!(got.len(), 40_001);
        assert!(got[..40_000].iter().enumerate().all(|(i, v)| v.as_ref().is_some_and(|v| v["n"] == i)));
        assert!(got[40_000].is_none());
    }

    use super::*;

    #[test]
    fn a_helpers_line_names_no_model_of_the_thread() {
        let file = std::env::temp_dir().join(format!("mallee-model-at-{}.jsonl", std::process::id()));
        let reply = |at: &str, model: &str, side: bool| serde_json::json!({"type": "assistant", "isSidechain": side, "timestamp": at,
            "message": {"id": at, "model": model, "content": [{"type": "text", "text": "x"}], "usage": {"output_tokens": 1}}}).to_string();
        std::fs::write(&file, [reply("1970-01-01T00:01:00Z", "claude-opus-5-6", false), reply("1970-01-01T00:02:00Z", "claude-haiku-5-5", true)].join("\n") + "\n").unwrap();
        let (head, _) = summary(&file, claude::line, None);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(head.map(|h| (h.3, h.4)), Some(("claude-opus-5-6".into(), 60)));
    }

    #[test]
    fn a_reply_claude_made_itself_names_no_model() {
        let mut head: Head = Default::default();
        let said = |model: &str, at: &str| Turn { kind: "said".into(), text: "x".into(), at: at.into(), usage: Some(Box::new(Usage { model: model.into(), ..Default::default() })), ..Default::default() };
        include(&mut head, said("claude-opus-5-5", "1970-01-01T00:01:00Z"));
        include(&mut head, said("<synthetic>", "1970-01-01T00:02:00Z"));
        assert_eq!((head.3.as_str(), head.4), ("claude-opus-5-5", 60));
    }

    #[test]
    fn a_conversation_from_another_machine_is_placed_where_its_agent_keeps_it() {
        let home = std::env::temp_dir().join(format!("mallee-threads-placed-{}", std::process::id()));
        let _held = CLAUDE_HOME.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the tests that name CLAUDE_CONFIG_DIR's value take turns (CLAUDE_HOME)
        unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", &home) };
        let text = "{\"cwd\":\"/home/k/shop\",\"text\":\"/home/k/shop/x.rs\"}\n";
        let path = placed("claude", "s1.jsonl", "/home/k/shop", "/Users/me/shop", text).unwrap();
        unsafe { std::env::remove_var("CLAUDE_CONFIG_DIR") };
        assert_eq!(path, home.join("projects").join(claude::name_of("/Users/me/shop")).join("s1.jsonl"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"cwd\":\"/Users/me/shop\",\"text\":\"/home/k/shop/x.rs\"}\n", "the folder, not paths under it");
        assert!(placed("claude", "../x.jsonl", "/a", "/b", "").is_err());
        assert!(placed("codex", "s1.jsonl", "/a", "/b", "").is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_conversation_copied_to_another_folder_is_had_there() {
        let home = std::env::temp_dir().join(format!("mallee-threads-copied-{}", std::process::id()));
        let dir = home.join(claude::name_of("/w/a"));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("s1.jsonl");
        std::fs::write(&file, "{\"cwd\":\"/w/a\",\"text\":\"/w/a/x.rs\"}\n").unwrap();
        let c = Conversation { agent: "claude", id: "s1".into(), file, cwd: "/w/a".into(), ..Default::default() };
        let to = copied(&c, "/w/b").unwrap();
        assert_eq!(to.file, home.join(claude::name_of("/w/b")).join("s1.jsonl"));
        assert_eq!(std::fs::read_to_string(&to.file).unwrap(), "{\"cwd\":\"/w/b\",\"text\":\"/w/a/x.rs\"}\n", "only the folder it was had in");
        assert_eq!(copied(&Conversation { agent: "codex", ..c.clone() }, "/w/b").unwrap().file, c.file, "codex resumes by id");
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_conversation_that_went_on_is_never_written_over() {
        let home = std::env::temp_dir().join(format!("mallee-threads-went-on-{}", std::process::id()));
        let turn = |id: &str, cwd: &str| format!("{{\"type\":\"user\",\"uuid\":\"{id}\",\"cwd\":\"{cwd}\"}}\n");
        let (a, b) = (home.join(claude::name_of("/w/a")).join("s1.jsonl"), home.join(claude::name_of("/w/b")).join("s1.jsonl"));
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        std::fs::write(&a, turn("1", "/w/a")).unwrap();
        let c = Conversation { agent: "claude", id: "s1".into(), file: a.clone(), cwd: "/w/a".into(), ..Default::default() };
        copied(&c, "/w/b").unwrap();
        // more said here only: it goes there. claude was opened there and nothing said: its own lines are no turns
        let own = [
            serde_json::json!({"type": "mode", "mode": "default"}), serde_json::json!({"type": "last-prompt", "leafUuid": "1"}),
            serde_json::json!({"type": "attachment", "uuid": "o1", "attachment": {"type": "hook_success", "hookEvent": "SessionStart"}}),
            serde_json::json!({"type": "system", "uuid": "o2", "subtype": "informational", "isMeta": false}),
            serde_json::json!({"type": "user", "uuid": "o3", "isMeta": true, "message": {"role": "user", "content": "Go on."}}),
            serde_json::json!({"type": "assistant", "uuid": "o4", "message": {"role": "assistant", "model": "<synthetic>", "content": [{"type": "text", "text": "No response."}]}}),
            serde_json::json!({"type": "user", "uuid": "o5", "message": {"role": "user", "content": "<command-name>/status</command-name>"}}),
            serde_json::json!({"type": "user", "uuid": "o6", "promptSource": "system", "message": {"role": "user", "content": "<task-notification>done</task-notification>"}}),
        ].map(|line| format!("{line}\n")).concat();
        std::fs::write(&b, turn("1", "/w/b") + &own).unwrap();
        std::fs::write(&a, turn("1", "/w/a") + &turn("2", "/w/a")).unwrap();
        copied(&c, "/w/b").unwrap();
        let there = turn("1", "/w/b") + &turn("2", "/w/b");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), there);
        // and there too: neither is lost
        let there = there + &turn("3", "/w/b");
        std::fs::write(&b, &there).unwrap();
        std::fs::write(&a, turn("1", "/w/a") + &turn("2", "/w/a") + &turn("4", "/w/a")).unwrap();
        let said = copied(&c, "/w/b").err().unwrap_or_default();
        assert_eq!(std::fs::read_to_string(&b).unwrap(), there);
        assert!(said.contains("went on in"), "{said}");
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_conversation_is_replaced_whole_or_not_at_all() {
        use std::io::Read;
        let home = std::env::temp_dir().join(format!("mallee-threads-whole-{}", std::process::id()));
        let path = home.join("s1.jsonl");
        put(&path, "{\"n\":1}\n").unwrap();
        let mut before = std::fs::File::open(&path).unwrap();
        put(&path, "{\"n\":2}\n").unwrap();
        let mut was = String::new();
        before.read_to_string(&mut was).unwrap();
        assert_eq!((was.as_str(), std::fs::read_to_string(&path).unwrap().as_str()), ("{\"n\":1}\n", "{\"n\":2}\n"), "written beside it, not into it");
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 1, "nothing left beside it");
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_folder_with_a_quote_in_its_name_is_rewritten_as_json() {
        let (from, to) = (r#"/w/the "old" shop"#, r#"/w/a\b "new""#);
        let home = std::env::temp_dir().join(format!("mallee-threads-quoted-{}", std::process::id()));
        let file = home.join("from/s1.jsonl");
        std::fs::create_dir_all(home.join("from")).unwrap();
        std::fs::write(&file, serde_json::json!({"type": "user", "cwd": from}).to_string()).unwrap();
        let there = copied(&Conversation { agent: "claude", id: "s1".into(), file, cwd: from.into(), ..Default::default() }, to).unwrap();
        let line = std::fs::read_to_string(there.file).unwrap();
        let _ = std::fs::remove_dir_all(home);
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["cwd"], to, "{line}");
    }

    #[test]
    fn a_carried_thread_is_named_by_its_task() {
        assert_eq!(title("This is a conversation claude had.\n\nPERSON: hi\n\nYour task now: next part"), "next part");
        assert_eq!(title("fix it"), "fix it");
        assert_eq!(title("/goal Fix the save test"), "Fix the save test");
        let asks = ["/model opus", "/goal ", "/goal Fix search", "More tests"].map(|text| Turn { kind: "asked".into(), text: text.into(), ..Default::default() });
        assert_eq!(head_of(&asks), ("Fix search".into(), String::new(), 4));
        let mut scanned = Head::default();
        for ask in asks { include(&mut scanned, ask); }
        assert_eq!(scanned.0, "Fix search");
        assert_eq!(title("Memory koala keeps: facts.\n\nIn this repository:\n- a\n- b\n\nbuild it\n\nthen test"), "build it then test");
    }

    #[test]
    fn keeps_a_head_while_its_file_is_unchanged() {
        let h: Head = ("fix it".into(), "done".into(), 2, "opus".into(), 7);
        keep("test:/a.jsonl".into(), 10, 99, Some(h.clone()));
        assert_eq!(kept("test:/a.jsonl", 10, 99), Some(Some(h)));
        assert_eq!(kept("test:/a.jsonl", 11, 99), None, "written to since: read again");
        assert_eq!(kept("test:/a.jsonl", 10, 100), None);
        keep("test:/empty.jsonl".into(), 1, 0, None);
        assert_eq!(kept("test:/empty.jsonl", 1, 0), Some(None), "nothing in it, and known so");
    }
    use serde_json::json;

    #[test]
    fn a_command_can_return_without_an_exit_status() {
        use crate::{Ctx, agy, codex, pi};
        use serde_json::json;

        let mut c = Ctx::default();
        codex::line(&json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"c","arguments":r#"{"cmd":"pwd"}"#}}), &mut c);
        codex::line(&json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c","output":""}}), &mut c);
        let mut a = Ctx::default();
        agy::line(&json!({"step_index":1,"type":"PLANNER_RESPONSE","source":"MODEL","tool_calls":[{"name":"run_command","args":{"CommandLine":"pwd"}}]}), &mut a);
        agy::line(&json!({"step_index":2,"type":"GENERIC","source":"MODEL","content":"Command output:\n/shop"}), &mut a);
        let mut p = Ctx::default();
        pi::line(&json!({"type":"message","message":{"role":"assistant","content":[{"type":"toolCall","name":"bash","id":"p","arguments":{"command":"pwd"}}]}}), &mut p);
        pi::line(&json!({"type":"message","message":{"role":"toolResult","toolCallId":"p","content":""}}), &mut p);
        for (agent, ctx) in [("codex", c), ("agy", a), ("pi", p)] {
            let t = &ctx.turns[0];
            assert_eq!((t.text.as_str(), t.status.as_str()), ("Ran pwd", "returned"), "{agent}");
        }
    }

    #[test]
    fn an_unreadable_result_can_precede_the_page_with_its_command() {
        let mut ctx = crate::Ctx { unmatched: Some(Default::default()), ..Default::default() };
        ctx.returned("earlier");
        ctx.call("earlier", crate::Turn { kind: "tool".into(), text: "Ran pwd".into(), ..Default::default() });
        assert_eq!(ctx.turns[0].status, "returned");
    }

    #[test]
    fn tools_say_what_they_did() {
        assert_eq!(tool("Read", &json!({"file_path": "/x/a.txt"})), "Read a.txt");
        assert_eq!(tool("ask_question", &json!({"questions": [{"question": "hi or hello?", "options": ["hi", "hello"]}]})), "Asked: hi or hello?");
        assert_eq!(tool("Edit", &json!({"file_path": "/x/r.go", "old_string": "a\nb\nc", "new_string": "a\nB\nB2\nc"})), "Edited r.go +2 −1");
        assert_eq!(tool("Bash", &json!({"command": "go test ./...\nmore"})), "Ran go test ./...");
        assert_eq!(tool("exec_command", &json!({"command": ["git", "status"]})), "Ran git status");
        assert_eq!(tool("mcp__charts__shot", &json!({})), "Used shot of charts");
        assert_eq!(tool("StrReplace", &json!({"path": "/x/a.rs", "old_string": "a", "new_string": "b\nc"})), "Edited a.rs +2 −1");
        assert_eq!(tool("Write", &json!({"path": "/x/b.rs", "contents": "a\nb\n"})), "Wrote b.rs +2");
        assert_eq!(tool("Delete", &json!({"path": "/x/c.rs"})), "Deleted c.rs");
        assert_eq!(tool("run_terminal_command", &json!({"command": "cargo test"})), "Ran cargo test");
        assert_eq!(tool("read_file", &json!({"path": "/x/d.rs"})), "Read d.rs");
        assert_eq!(tool("AskQuestion", &json!({"questions": [{"question": "ok?"}]})), "Asked: ok?");
    }

    #[test]
    fn commits_are_what_git_commit_printed() {
        let out = "[mallee 1a2b3c4d] fix the retry\n 2 files changed\n[main (root-commit) 0f0f0f0] first\n[x] [y zz] [b 123456] short";
        let got: Vec<(String, String)> = commits(out, "t").into_iter().map(|t| (t.hash, t.subject)).collect();
        assert_eq!(got, [("1a2b3c4".to_string(), "fix the retry".to_string()), ("0f0f0f0".into(), "first".into())]);
    }

    #[test]
    fn a_tool_says_its_name_and_its_file() {
        let t = tool_turn("Edit", &json!({"file_path": "/x/r.go", "old_string": "a", "new_string": "b"}), "t");
        assert_eq!((t.kind.as_str(), t.name.as_str(), t.file.as_str(), t.text.as_str()), ("tool", "Edit", "/x/r.go", "Edited r.go +1 −1"));
        assert_eq!(t.wrote, vec!["b".to_string()]);
        // only the lines an edit put in, not those it kept
        let kept = tool_turn("Edit", &json!({"file_path": "/x/r.go", "old_string": "a\n  c", "new_string": "a\n  return max(0, c)\n  c"}), "t");
        assert_eq!(kept.wrote, vec!["return max(0, c)".to_string()]);
        let ran = tool_turn("shell", &json!({"command": "mallee new x\n", "description": "Makes x"}), "t");
        assert_eq!(ran.described.as_deref(), Some("Makes x"));
        assert_eq!((ran.folder.as_deref(), tool_turn("bash", &json!({"command": "ls", "workdir": "/w/api"}), "t").folder.as_deref()), (None, Some("/w/api")));
        assert_eq!((ran.file.as_str(), ran.note.as_str()), ("", "mallee new x\n"), "a command whole, and a file only of what reads, writes or edits one");
        let p = crate::codex::patch("*** Begin Patch\n*** Update File: a.rs\n+x\n*** Add File: b.rs\n+y\n*** End Patch", "t");
        assert_eq!((p.name.as_str(), p.files.as_slice(), p.text.as_str()), ("apply_patch", &["a.rs".to_string(), "b.rs".to_string()][..], "Edited 2 files +2 −0"));
    }

    #[test]
    fn an_answer_says_its_question() {
        let mut ctx = Ctx::default();
        ctx.push(Turn { kind: "asked".into(), ..Default::default() });
        ctx.ask("c1", 0, &[json!({"question": "which?"})], "multiSelect", "t");
        ctx.answer("c1#0", "this one", "t");
        ctx.answer("gone#0", "unasked", "t");
        assert_eq!((ctx.turns[1].answer.as_str(), ctx.turns[2].question, ctx.turns[3].question), ("this one", 2, 0));
    }

    #[test]
    fn an_answer_of_several_choices_is_taken_apart_only_where_it_says_them() {
        let said = |labels: &[&str], text| split(&labels.iter().map(|l| l.to_string()).collect::<Vec<_>>(), text).map(|s| s.join("|"));
        let is = |said: &str| Some(said.to_string());
        assert_eq!(said(&["Unit", "Lint", "Types"], "Unit, Types"), is("Unit|Types"));
        assert_eq!(said(&["Red, ripe", "Blue"], "Red, ripe, Blue"), is("Red, ripe|Blue"), "a label with a comma of its own");
        assert_eq!(said(&["A", "A, B", "B, C"], "A, B, C"), is("A|B, C"), "the longest first label is not always the one");
        assert_eq!(said(&["é", "ß"], "é, ß"), is("é|ß"));
        // the person's own words, whole
        assert_eq!(said(&["Unit"], "Units, all of them"), is("Units, all of them"), "a label is whole");
        assert_eq!(said(&["", "A"], "none, of them"), is("none, of them"));
        // it does not say
        assert_eq!(said(&["A", "B", "A, B"], "A, B"), None, "two choices, or one");
        assert_eq!(said(&["A", "A, B", "B, C", "C"], "A, B, C"), None);
        assert_eq!(said(&["Unit", "Lint"], "Lint, and the slow ones"), None, "typed beside a choice, or typed whole");
        assert_eq!(said(&["Unit", "Lint"], "the slow ones, Lint"), None);
        assert_eq!(said(&["Docs", "Tests"], "Docs, Tests, but only the slow ones"), None);
    }

    #[test]
    fn a_choice_that_stands_there_twice_is_not_told_by_its_number() {
        let asked = |labels: Value, said: &[&str]| {
            let mut ctx = Ctx::default();
            ctx.ask("c", 0, &[json!({"question": "Which?", "multiple": true, "options": labels})], "multiple", "t");
            ctx.chosen("c#0", said.iter().map(|s| s.to_string()).collect(), "t");
            let q = ctx.turns[0].clone();
            let asking = q.asking.unwrap();
            (q.answer, asking.picked, asking.own)
        };
        let labels = json!([{"label": "Here"}, {"label": "Here"}, {"label": "There"}]);
        assert_eq!(asked(labels.clone(), &["Here"]), ("Here".into(), vec![], String::new()));
        assert_eq!(asked(labels.clone(), &["There", "There"]), ("There, There".into(), vec![], String::new()));
        assert_eq!(asked(labels, &["There"]), ("There".into(), vec![3], String::new()));
    }

    #[test]
    fn a_turns_json_leaves_out_what_it_has_not() {
        let t = Turn { n: 3, kind: "commit".into(), at: "t".into(), hash: "1a2b3c4".into(), subject: "fix".into(), ..Default::default() };
        let j = serde_json::to_value(&t).unwrap();
        assert!(j.get("name").is_none() && j.get("question").is_none() && j.get("asking").is_none(), "new fields skipped when empty: {j}");
        let back: Turn = serde_json::from_value(json!({"n": 1, "kind": "said", "text": "old json"})).unwrap();
        assert_eq!((back.text.as_str(), back.hash.as_str()), ("old json", ""), "and old JSON still reads");
    }

    #[test]
    fn a_character_cut_in_two_by_a_write_is_read_whole() {
        static SEEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        fn line(v: &Value, _: &mut Ctx) {
            SEEN.lock().unwrap().push(v["t"].as_str().unwrap_or("").to_string());
        }
        let path = std::env::temp_dir().join(format!("mallee-utf8-{}.jsonl", std::process::id()));
        let whole = "{\"t\":\"caf\u{e9}\"}\n".as_bytes().to_vec();
        let cut = whole.iter().position(|b| *b == 0xc3).unwrap() + 1;
        std::fs::write(&path, &whole[..cut]).unwrap();
        jsonl(&path, line);
        std::fs::write(&path, &whole).unwrap();
        jsonl(&path, line);
        let _ = std::fs::remove_file(&path);
        assert_eq!(*SEEN.lock().unwrap(), ["caf\u{e9}"]);
    }
}

#[cfg(test)]
mod homes_tests {
    #[test]
    fn a_handed_thread_is_named_by_what_was_said_with_it() {
        for br in ["\n", "\r\n", "\r"] {
            let handed = format!("Read /r/.git/mallee/handoffs/pi-1.md first: it is my conversation so far.{}Add a --csv flag", crate::SAID).replace('\n', br);
            assert_eq!((crate::said(&handed), crate::title(&handed).as_str()), (Some("Add a --csv flag"), "Add a --csv flag"), "{br:?}");
        }
        assert_eq!(crate::said("Read /r/.git/mallee/handoffs/pi-1.md first"), None);
    }

    #[test]
    fn an_agents_homes_are_its_own_and_each_account_mallee_keeps() {
        let config = std::env::temp_dir().join(format!("mallee-threads-homes-{}", std::process::id()));
        let accounts = config.join("mallee/accounts/claude");
        for a in ["work", "personal"] {
            std::fs::create_dir_all(accounts.join(a)).unwrap();
        }
        std::fs::write(accounts.join("chosen.json"), "{}").unwrap();
        let names = |set| super::homes_in("claude", &config, set).into_iter().map(|(a, _)| a).collect::<Vec<_>>();
        assert_eq!(names(None), ["", "personal", "work"], "a file there is no account");
        let usual = |set| super::homes_in("claude", &config, set)[0].1.clone();
        assert_eq!(usual(Some("/x/claude".into())), std::path::PathBuf::from("/x/claude"), "the variable names the usual one");
        assert_eq!(usual(Some(accounts.join("work"))), super::home().join(".claude"), "unless it names an account");
        assert!(super::homes_in("grok", &config, None).is_empty());
        std::fs::remove_dir_all(&config).unwrap();
    }

    #[test]
    fn a_follower_lets_go_of_long_finished_calls_and_drops_what_comes_to_them_late() {
        let mut ctx = crate::Ctx::default();
        for k in 0..300 {
            ctx.call(&format!("c{k}"), crate::Turn { kind: "tool".into(), text: format!("Read {k}"), ..Default::default() });
            ctx.result(&format!("c{k}"), false);
        }
        assert_eq!(ctx.changes(ctx.turns.len()).len(), 300);
        assert!(ctx.turns[0].text.is_empty() && ctx.turns[0].n == 1, "far behind and finished: let go, its number kept");
        assert_eq!(ctx.turns[299].text, "Read 299", "the last ones kept whole");
        ctx.output("c0", "late", "");
        ctx.output("c299", "on time", "");
        let changed = ctx.changes(ctx.turns.len());
        assert_eq!(changed.iter().map(|t| (t.n, t.output.as_str())).collect::<Vec<_>>(), [(300, "on time")]);
        // far more: the emptied ones are gone, numbering and what is kept whole go on
        ctx.push(crate::Turn { kind: "image".into(), text: "kept".into(), ..Default::default() });
        for k in 300..2000 {
            ctx.call(&format!("c{k}"), crate::Turn { kind: "tool".into(), text: format!("Read {k}"), ..Default::default() });
            ctx.result(&format!("c{k}"), false);
        }
        assert_eq!(ctx.changes(ctx.turns.len()).len(), 1701);
        assert!(ctx.turns.iter().len() < 1000, "the emptied ones gone");
        assert_eq!((ctx.turns.len(), ctx.turns[300].text.as_str(), ctx.turns[2000].n), (2001, "kept", 2001));
        ctx.output("c10", "late", "");
        ctx.output("c1999", "on time", "");
        let changed = ctx.changes(ctx.turns.len());
        assert_eq!(changed.iter().map(|t| (t.n, t.output.as_str())).collect::<Vec<_>>(), [(2001, "on time")]);
    }

    #[test]
    fn todos_keep_the_item_status_but_never_request_approval() {
        use crate::{Ctx, claude, codex, turn::TodoStatus};
        use serde_json::json;
        let mut ctx = Ctx::default();
        let rows = json!({"todos":[{"content":"Count the cart","status":"completed","activeForm":"Counting"},{"content":"Check the price","status":"in_progress"}]});
        claude::line(&json!({"type":"assistant","timestamp":"t","message":{"id":"m","content":[{"type":"tool_use","id":"c","name":"TodoWrite","input":rows}]}}), &mut ctx);
        let t = &ctx.turns[0];
        assert!(t.plan.is_none());
        let todos = t.todos.as_ref().unwrap();
        assert_eq!(todos[0].text, "Count the cart");
        assert_eq!(todos[0].status, TodoStatus::Completed);
        assert_eq!(todos[1].status, TodoStatus::InProgress);
        let mut ctx = Ctx::default();
        let args = json!({"plan":[{"step":"Test","status":"pending"}]});
        codex::line(&json!({"type":"response_item","payload":{"type":"function_call","name":"update_plan","call_id":"p","arguments":args.to_string()}}), &mut ctx);
        codex::line(&json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"p","output":"Plan updated"}}), &mut ctx);
        assert_eq!(ctx.turns[0].status, "ok");
        assert_eq!(ctx.turns[0].todos.as_ref().unwrap()[0].status, TodoStatus::Pending);
        assert!(crate::todos("Bash", &rows).is_none());
        assert!(crate::todos("TodoWrite", &json!({"todos":[rows["todos"][0],{"content":"unknown"}]})).is_none());
    }

    #[test]
    fn a_plan_for_approval_is_read_of_each_agent_and_a_to_do_list_is_not() {
        use crate::{Ctx, agy, claude, codex, grok};
        use serde_json::{Value, json};
        fn plans(line: fn(&Value, &mut Ctx), entries: &[Value]) -> Vec<(String, String)> {
            let mut ctx = Ctx::default();
            for e in entries { line(e, &mut ctx); }
            ctx.turns.into_vec().into_iter().filter_map(|t| Some((t.file, t.plan?.to_string()))).collect()
        }
        let one = |f: &str, p: &str| vec![(f.to_string(), p.to_string())];
        let claude = |name: &str, input: Value| json!({"type": "assistant", "timestamp": "t", "message": {"id": "m", "content": [{"type": "tool_use", "id": "c", "name": name, "input": input}]}});
        assert_eq!(plans(claude::line, &[claude("TodoWrite", json!({"todos": [{"content": "a"}]})), claude("ExitPlanMode", json!({"plan": "# P", "planFilePath": "/c/p.md"}))]), one("/c/p.md", "# P"));
        let codex = |text: &str| json!({"type": "response_item", "timestamp": "t", "payload": {"type": "message", "role": "assistant", "content": [{"text": text}]}});
        let list = json!({"type": "response_item", "payload": {"type": "function_call", "name": "update_plan", "call_id": "c", "arguments": "{\"plan\":[{\"step\":\"a\",\"status\":\"pending\"}]}"}});
        assert_eq!(plans(codex::line, &[list, codex("I would write <proposed_plan> here"), codex("Here:\n<proposed_plan>\n# P\n</proposed_plan>\nGood?")]), one("", "# P"));
        let mut ctx = Ctx::default();
        codex::line(&codex("Here:\n<proposed_plan>\n# P\n</proposed_plan>\nGood?"), &mut ctx);
        assert_eq!(ctx.turns[0].text, "Here:\n# P\nGood?", "the tags are not said");
        let grok = |name: &str, input: Value| json!({"role": "assistant", "message": {"content": [{"type": "tool_use", "id": "c", "name": name, "input": input}]}});
        assert_eq!(plans(grok::host_line, &[grok("TodoWrite", json!({"todos": []})), grok("CreatePlan", json!({"name": "n", "plan": "# P"}))]), one("", "# P"));
        let agy = |file: &str, asks: Value| json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "tool_calls": [{"name": "write_file", "args": {"TargetFile": file, "Content": "# P", "ArtifactMetadata": {"RequestFeedback": asks}}}]});
        assert_eq!(plans(agy::line, &[agy("/b/task.md", json!(true)), agy("/b/walkthrough.md", json!(true)), agy("/b/notes.md", json!(false)), agy("/b/implementation_plan.md", json!(true))]), one("/b/implementation_plan.md", "# P"));
        // as words of JSON, and its to-do list named without a folder; a plan of nothing is none
        assert_eq!(plans(agy::line, &[agy("task.md", json!(true)), agy("/b/p.md", json!(true)).to_string().replace("{\"RequestFeedback\":true}", "\"{\\\"RequestFeedback\\\":true}\"").parse().unwrap()]), one("/b/p.md", "# P"));
        assert_eq!(plans(claude::line, &[claude("ExitPlanMode", json!({"plan": " "}))]), []);
        assert_eq!(plans(grok::host_line, &[grok("CreatePlan", json!({"name": "n", "plan": ""}))]), []);
    }
}
