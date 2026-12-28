//! opencode keeps its sessions in a database of its own whose tables are its
//! own to change, so its own program is asked for them, as JSON:
//!
//!   opencode api GET /api/session?order=desc&limit=N[&cursor=…]   every session: id, folder, times
//!   opencode session export <id>                                  one, whole: what it is and each message
//!
//! The list is asked again only once its database has been written to, and
//! never more than once every few seconds (`pace`); every program here that
//! wants it shares the one answer, through a file. A session is exported again only
//! once its times have moved or while it is at work.

use std::collections::VecDeque;
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Conversation, Ctx, Turn, Usage, head_of, home, kept_file, save_cache, tool_turn};
use super::usage::Limit;

/// What the list says of a session; times are milliseconds since 1970.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Session {
    id: String,
    cwd: String,
    times: [i64; 4], // created, updated, busy, idle
    /// the session that began it, for a subagent's (opencode's task); its title says what it does
    parent: String,
    title: String,
    /// the model it runs on, provider/model as opencode takes one
    model: String,
}

impl Session {
    fn of(v: &Value) -> Option<Session> {
        let t = |k: &str| v["time"][k].as_i64().unwrap_or(0);
        let id = v["id"].as_str().filter(|id| !id.is_empty())?;
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Some(Session { id: id.into(), cwd: v["location"]["directory"].as_str().unwrap_or("").into(), times: [t("created"), t("updated"), t("busy"), t("idle")], parent: text("parentID"), title: text("title"), model: [&v["model"]["providerID"], &v["model"]["id"]].map(|p| p.as_str().unwrap_or("")).join("/") }.with_model())
    }
    /// Its model, none where opencode gives one half.
    fn with_model(mut self) -> Session {
        if self.model.starts_with('/') || self.model.ends_with('/') {
            self.model.clear();
        }
        self
    }
    fn active(&self) -> i64 {
        self.times.iter().max().copied().unwrap_or(0) / 1000
    }
    /// Nothing more is being written of it: it came to rest since it last set to work.
    fn at_rest(&self) -> bool {
        self.times[2] <= self.times[3]
    }
}

/// A session as the count of what was used takes it; times in seconds since 1970.
pub(crate) struct Counted { pub id: String, pub cwd: String, pub parent: String, pub created: i64, pub active: i64 }

/// Every session it has, one still at work left out: its own program gives each whole.
pub(crate) fn counted() -> Vec<Counted> {
    sessions().into_iter().filter(Session::at_rest).map(|s| Counted { active: s.active(), created: s.times[0] / 1000, id: s.id, cwd: s.cwd, parent: s.parent }).collect()
}

/// What each request in one used, for the count, and when (seconds since 1970). None: opencode didn't give it.
pub(crate) fn given(id: &str) -> Option<Vec<(i64, Usage)>> { Some(requests(&messages(&sessions().into_iter().find(|s| s.id == id)?)?)) }

/// Its replies, also one that failed or said nothing, and each time it summed up what was said. What it takes to name a
/// session stands with no message, only in the session's sum, without a day or a model: that isn't counted.
fn requests(messages: &[Value]) -> Vec<(i64, Usage)> {
    messages.iter().filter(|m| matches!(m["type"].as_str(), Some("assistant" | "compaction"))).filter_map(|m| {
        let (at, u, t) = (m["time"]["created"].as_i64()?, used(m)?, &m["tokens"]);
        // a fork has the messages of the one before it under new ids, all else as it was
        let same = format!("{at} {} {} {} {} {} {}", u.model, u.input, t["output"], t["reasoning"], u.cache_read, u.cache_write);
        Some((at.div_euclid(1000), Usage { message: same, ..u }))
    }).collect()
}

/// The tokens and the cost told with a message. opencode tells apart what it wrote and what it thought; both are its output.
fn used(m: &Value) -> Option<Usage> {
    let (tokens, model) = (m["tokens"].as_object()?, &m["model"]);
    let n = |v: Option<&Value>| v.and_then(Value::as_u64).unwrap_or(0);
    let cache = |k: &str| n(tokens.get("cache").and_then(|c| c.get(k)));
    Some(Usage {
        message: m["id"].as_str().unwrap_or("").into(),
        model: match (model["providerID"].as_str(), model["id"].as_str()) {
            (Some(p), Some(id)) => format!("{p}/{id}"),
            _ => String::new(),
        },
        input: n(tokens.get("input")),
        out: n(tokens.get("output")) + n(tokens.get("reasoning")),
        cache_read: cache("read"),
        cache_write: cache("write"),
        cost: m["cost"].as_f64().unwrap_or(0.0),
        ..Default::default()
    })
}

/// The folder opencode keeps its data in.
fn data() -> PathBuf {
    std::env::var("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".local").join("share")).join("opencode")
}

/// What its database was as last written: each opencode*.db and its log, and when (ms).
fn written() -> Vec<(String, u64, u64)> {
    let mut out = Vec::new();
    for f in std::fs::read_dir(data()).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.starts_with("opencode") && (name.ends_with(".db") || name.ends_with(".db-wal")) {
            out.push((name, super::mtime_ms(&f.path()) as u64, f.metadata().map_or(0, |m| m.len())));
        }
    }
    out.sort();
    out
}

const WITHIN: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(3);
/// No answer is taken for longer, even while the database looks as it was.
const AT_MOST: Duration = Duration::from_secs(300);
/// A database written this close to the question may be written again with its time and size the same.
const SETTLED: u64 = 2000;
/// While opencode goes on writing: how old an answer may be, and the time one must not be from before
/// (ms, and ms since 1970).
static PACE: (AtomicU64, AtomicU64) = (AtomicU64::new(EVERY.as_millis() as u64), AtomicU64::new(0));

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// An answer `every` old will do from now on, for a program that shows no opencode thread just now or
/// that no one looks at. It is every few seconds in one that never says.
pub fn pace(every: Duration) {
    PACE.0.store(every.max(EVERY).as_millis() as u64, Relaxed);
}

/// What was asked before now will not do: someone looks again.
pub fn ask_again() {
    PACE.1.store(now_ms(), Relaxed);
}
const PAGE: usize = 1000;

/// What opencode prints to args, or None where it failed or took too long.
fn ask(args: &[&str]) -> Option<String> {
    let mut child = Command::new("opencode").args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reading = std::thread::spawn(move || {
        let mut out = String::new();
        stdout.read_to_string(&mut out).map(|_| out).ok()
    });
    let begun = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return reading.join().ok().flatten().filter(|_| status.success()),
            Ok(None) if begun.elapsed() < WITHIN => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Asked {
    /// ms since 1970
    at: u64,
    /// the machine, its home and opencode's folder: a home can be shared by several machines
    of: (String, PathBuf, PathBuf),
    /// the database as it was; none where it was still being written
    written: Vec<(String, u64, u64)>,
    all: Vec<Session>,
}

/// This machine's name, asked once.
fn machine() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok()
        .or_else(|| Command::new("uname").arg("-n").stdin(Stdio::null()).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()))
        .unwrap_or_default().trim().into())
}

/// The database as last written where that tells it apart from any later: not written just now, nor by
/// a clock ahead of this one.
fn settled(written: Vec<(String, u64, u64)>, at: u64) -> Vec<(String, u64, u64)> {
    if written.iter().all(|(_, t, _)| t + SETTLED < at) { written } else { vec![] }
}

impl Asked {
    /// Whether it says what opencode would, its database being as `written` now, or was asked lately enough.
    fn will_do(&self, of: &(String, PathBuf, PathBuf), written: &[(String, u64, u64)]) -> bool {
        // (one from later than now is from a clock that has since gone back)
        let Some(age) = now_ms().checked_sub(self.at).map(Duration::from_millis) else { return false };
        self.of == *of && age < AT_MOST && (!written.is_empty() && self.written == written || age < EVERY
            || age < Duration::from_millis(PACE.0.load(Relaxed)) && self.at >= PACE.1.load(Relaxed))
    }
}

static ASKED: Mutex<Option<Asked>> = Mutex::new(None);

/// Where the last answer is kept for the other programs here, written whole.
fn shared() -> PathBuf {
    kept_file().with_file_name("opencode-1.json")
}

/// Whether `at` was a moment ago (ms); not when it is later than `now`, from before the clock went back.
fn just(at: u64, now: u64) -> bool {
    now.checked_sub(at).is_some_and(|age| age < 60_000)
}

/// Both `models` and `api` can start the same server. Keep the last failure inside
/// the existing lock so a second window sees it without replacing a good answer.
pub struct Discovery(std::fs::File);

impl Discovery {
    fn open(create: bool) -> Option<Self> {
        let path = shared().with_extension("lock");
        if create { std::fs::create_dir_all(path.parent()?).ok()?; }
        let file = std::fs::File::options().read(true).write(true).create(create).truncate(false).open(path).ok()?;
        Some(Self(file))
    }

    /// A model worker needs the answer another window is fetching. A session
    /// poll must instead return the last full answer immediately.
    pub fn models() -> Option<Self> {
        let lock = Self::open(true)?;
        lock.0.lock().ok()?;
        lock.ready()
    }

    fn ready(self) -> Option<Self> {
        let mut at = [0; 8];
        if self.0.read_exact_at(&mut at, 0).is_ok() {
            if just(u64::from_le_bytes(at), now_ms()) { return None; }
            self.0.set_len(0).ok()?;
        }
        Some(self)
    }

    pub fn list_models(&self) -> Option<String> {
        ask(&["models"])
    }

    pub fn failed(&self) {
        let _ = self.0.write_all_at(&now_ms().to_le_bytes(), 0);
    }

    /// A person asked again. Leave an in-flight lookup and successful caches alone.
    pub fn retry() -> Option<Self> {
        let lock = Self::open(false)?;
        lock.0.try_lock().ok()?;
        if lock.0.metadata().ok()?.len() != 8 { return None; }
        lock.0.set_len(0).ok()?;
        Some(lock) // a session poll must not take the model request's turn
    }
}

/// Every session opencode has, subagents' left out.
fn sessions() -> Vec<Session> {
    sessions_for(false)
}

fn sessions_for(polling: bool) -> Vec<Session> {
    let data = data();
    if !data.is_dir() {
        return vec![]; // opencode has kept nothing here: it is not started to say so
    }
    let of = (machine().to_string(), home(), data);
    let shared_answer = || std::fs::read(shared()).ok()
        .and_then(|b| serde_json::from_slice::<Asked>(&b).ok())
        .filter(|a| a.of == of);
    let Ok(mut asked) = ASKED.try_lock() else {
        return shared_answer().map_or_else(Vec::new, |a| a.all);
    };
    let now = written();
    if let Some(a) = asked.as_ref().filter(|a| a.will_do(&of, &now)) {
        return a.all.clone();
    }
    // the last whole answer stands in for one that fails, which is asked again soon but not at once
    let last = |asked: &Option<Asked>| asked.as_ref().filter(|a| a.of == of).map(|a| a.all.clone());
    let theirs = shared_answer();
    if let Some(a) = theirs.as_ref().filter(|a| a.will_do(&of, &now)) {
        return asked.insert(a.clone()).all.clone();
    }
    // Do not make another window wait for a slow provider. Use its last complete answer.
    let Some(lock) = Discovery::open(true).filter(|lock| lock.0.try_lock().is_ok()).and_then(Discovery::ready) else {
        return last(&asked).or_else(|| theirs.map(|a| a.all)).unwrap_or_default();
    };
    if let Some(a) = shared_answer().filter(|a| a.will_do(&of, &now)) {
        return asked.insert(a).all.clone();
    }
    let previous = last(&asked).or_else(|| theirs.map(|a| a.all));
    let refresh = move || {
        let at = now_ms();
        let (all, whole) = ask_all();
        if !whole {
            lock.failed();
            return Err(all);
        }
        let answer = Asked { at, of, written: settled(now, at), all };
        let _ = save_cache(&shared(), &answer);
        Ok(answer)
    };
    if polling {
        // Keep the cross-process lock until the complete answer is ready for the next frame.
        std::thread::spawn(move || {
            if let Ok(answer) = refresh() && let Ok(mut slot) = ASKED.lock() {
                *slot = Some(answer);
            }
        });
        return previous.unwrap_or_default();
    }
    match refresh() {
        Ok(answer) => asked.insert(answer).all.clone(),
        Err(partial) => previous.unwrap_or(partial),
    }
}

/// The list as opencode gives it, a page at a time, and whether it gave all of it.
fn ask_all() -> (Vec<Session>, bool) {
    let mut all = Vec::new();
    let mut cursor = String::new();
    loop {
        let mut path = format!("/api/session?order=desc&limit={PAGE}");
        if !cursor.is_empty() {
            path += &format!("&cursor={}", escape(&cursor));
        }
        let Some(page) = ask(&["api", "GET", &path]).and_then(|o| serde_json::from_str::<Value>(&o).ok()) else { return (all, false) };
        let Some(data) = page["data"].as_array() else { return (all, false) };
        all.extend(data.iter().filter_map(Session::of));
        let next = page["cursor"]["next"].as_str().unwrap_or("");
        if data.len() < PAGE || next.is_empty() || next == cursor {
            return (all, true);
        }
        cursor = next.to_string();
    }
}

/// A query value, each byte not plainly safe as %XX.
fn escape(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Only opened, idle sessions benefit from reusing a full export.
static KEPT: Mutex<VecDeque<(Session, Vec<Turn>)>> = Mutex::new(VecDeque::new());

fn turns_of(s: &Session) -> Vec<Turn> {
    if s.at_rest() && let Some((_, turns)) = KEPT.lock().unwrap().iter().find(|(was, _)| was == s) {
        return turns.clone();
    }
    let Some(turns) = export(s) else { return vec![] };
    if s.at_rest() {
        let mut kept = KEPT.lock().unwrap();
        kept.retain(|(old, _)| old.id != s.id);
        kept.push_front((s.clone(), turns.clone()));
        kept.truncate(super::RECENT);
    }
    turns
}

fn export(s: &Session) -> Option<Vec<Turn>> { messages(s).map(|m| turns(&m)) }

fn messages(s: &Session) -> Option<Vec<Value>> {
    let mut whole: Value = serde_json::from_str(&ask(&["session", "export", &s.id])?).ok()?;
    if whole["info"]["id"].as_str() != Some(s.id.as_str()) {
        return None;
    }
    match whole["messages"].take() { Value::Array(all) => Some(all), _ => None }
}

/// A conversation's messages as turns: what you typed, and of the agent's,
/// what it thought, said and did. The others (synthetic, shell, compaction,
/// idle, a switch of agent or model) are opencode's own.
fn turns(messages: &[Value]) -> Vec<Turn> {
    let mut ctx = Ctx::default();
    for m in messages {
        let at = m["time"]["created"].as_i64().map(at_ms).unwrap_or_default();
        match m["type"].as_str() {
            Some("user") => {
                let text = m["text"].as_str().unwrap_or("");
                if !text.trim().is_empty() {
                    ctx.push(Turn { kind: "asked".into(), at, text: text.into(), ..Default::default() });
                }
            }
            Some("assistant") => {
                let before = ctx.turns.len();
                for part in m["content"].as_array().into_iter().flatten() {
                    let text = part["text"].as_str().unwrap_or("");
                    match part["type"].as_str() {
                        Some("text") if !text.trim().is_empty() => {
                            ctx.push(Turn { kind: "said".into(), at: at.clone(), text: text.into(), ..Default::default() });
                        }
                        Some("reasoning") if !text.trim().is_empty() => {
                            // how long it thought, to the nearest second, where opencode says
                            let (begun, done) = (part["time"]["created"].as_u64().unwrap_or(0), part["time"]["completed"].as_u64().unwrap_or(0));
                            let seconds = if begun > 0 && done > begun { (done - begun + 500) / 1000 } else { 0 };
                            ctx.push(Turn { kind: "thought".into(), at: at.clone(), text: text.into(), seconds, ..Default::default() });
                        }
                        Some("tool") => part_tool(part, &at, &mut ctx),
                        _ => {}
                    }
                }
                if let Some(message) = m["error"]["message"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    ctx.push(Turn { kind: "said".into(), at: at.clone(), status: "failed".into(),
                        text: format!("OpenCode failed · {message}"), ..Default::default() });
                }
                if ctx.turns.len() > before && let Some(u) = used(m) {
                    ctx.turns.last_mut().unwrap().usage = Some(Box::new(u));
                }
            }
            _ => {}
        }
    }
    ctx.turns.into_vec()
}

/// An RFC 3339 time, to the millisecond, of opencode's milliseconds since 1970.
fn at_ms(ms: i64) -> String {
    let secs = crate::turn::rfc3339(ms.div_euclid(1000));
    format!("{}.{:03}Z", secs.trim_end_matches('Z'), ms.rem_euclid(1000))
}

/// A tool part in a line; a question asked is a turn of its own, with what
/// was chosen as its answer.
fn part_tool(part: &Value, at: &str, ctx: &mut Ctx) {
    let name = part["name"].as_str().unwrap_or("");
    let said = if name.eq_ignore_ascii_case("subagent") { "task" } else { name }; // as mallee names it
    let mut input = part["state"]["input"].clone();
    if let Some(written) = input.as_str() {
        if written.trim().is_empty() {
            // begun, nothing it is handed written yet
            ctx.push(Turn { kind: "tool".into(), at: at.into(), text: format!("Using {said}"), name: name.into(), ..Default::default() });
            return;
        }
        input = serde_json::from_str(written).unwrap_or_default();
    }
    if let Some(qs) = input["questions"].as_array().filter(|q| !q.is_empty()) {
        let answers = &part["state"]["metadata"]["answers"];
        let id = part["id"].as_str().unwrap_or("");
        for i in 0..qs.len() {
            let chosen: Vec<String> = answers[i].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)).collect();
            ctx.ask(id, i, qs, "multiple", at);
            ctx.chosen(&format!("{id}#{i}"), chosen, at);
        }
        return;
    }
    let s = |k: &str| input[k].as_str().unwrap_or("");
    let first = |a: &str, b: &str| if s(a).is_empty() { s(b).to_string() } else { s(a).to_string() };
    let t = if said.eq_ignore_ascii_case("todowrite") || said.eq_ignore_ascii_case("todo") {
        tool_turn(said, &input, at)
    } else if !s("patchText").is_empty() {
        super::codex::patch(s("patchText"), at)
    } else {
        Turn { name: name.into(), ..tool_turn(said, &json!({ "path": first("path", "filePath"), "command": s("command"), "description": s("description"),
            "pattern": s("pattern"), "query": s("query"), "url": s("url"), "skill": first("id", "name"),
            "old_string": s("oldString"), "new_string": s("newString"), "content": s("content") }), at) }
    };
    let status = match part["state"]["status"].as_str() {
        Some("completed") => "ok",
        Some("error") => "error",
        _ => "",
    };
    let mut t = Turn { status: status.into(), ..t };
    let output: String = part["state"]["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
    if t.shell_command().is_some() {
        super::preview(&mut t, part["state"]["output"].as_str().filter(|s| !s.is_empty()).unwrap_or(&output));
    }
    ctx.push(t);
    // the commits it made, as git commit printed them
    for c in crate::commits(&output, at) {
        ctx.push(c);
    }
}

fn summary(turns: &[Turn]) -> Option<super::Head> {
    if turns.is_empty() {
        return None;
    }
    let (asked, said, n) = head_of(turns);
    let model = turns.iter().rev().find_map(|t| t.usage.as_ref()).map(|u| u.model.clone()).unwrap_or_default();
    Some((asked, said, n, model, 0))
}

/// When a session was begun, as last listed: it has no file of its own to tell.
pub(crate) fn begun(id: &str) -> Option<i64> {
    ASKED.lock().unwrap().as_ref()?.all.iter().find(|s| s.id == id).map(|s| s.times[0] / 1000).filter(|at| *at > 0)
}

pub fn list(cwds: &[String]) -> Vec<Conversation> {
    list_for(cwds, false)
}

pub(super) fn list_for(cwds: &[String], polling: bool) -> Vec<Conversation> {
    // a subagent's session is its parent's, not a conversation of its own
    let mine: Vec<Session> = sessions_for(polling).into_iter().filter(|s| s.parent.is_empty() && cwds.contains(&s.cwd)).collect();
    // Keep the millisecond stamp: multiple replies can land in the same second.
    let key = |s: &Session| format!("opencode:{}", s.id);
    let stamp = |s: &Session| s.times.into_iter().max().unwrap_or_default();
    let mut heads = Vec::new();
    let mut todo = Vec::new();
    for s in mine {
        if let Some(h) = super::kept(&key(&s), stamp(&s), 0) {
            heads.push((s, h));
        } else {
            todo.push(s);
        }
    }
    // Discard each full export before loading another. A failed export can be retried.
    let load = |s: &Session| {
        let turns = export(s)?;
        let head = summary(&turns);
        super::keep(key(s), stamp(s), 0, head.clone());
        head
    };
    let batch = todo.len().div_ceil(4).max(1);
    std::thread::scope(|scope| {
        let reads: Vec<_> = todo.chunks(batch).map(|some| scope.spawn(move || {
            some.iter().map(|s| (s.clone(), load(s))).collect::<Vec<_>>()
        })).collect();
        heads.extend(reads.into_iter().flat_map(|h| h.join().unwrap_or_default()));
    });
    super::save_kept();
    heads
        .into_iter()
        .filter_map(|(s, h)| h.map(|(asked, said, turns, model, _)| Conversation { agent: "opencode", file: PathBuf::from(&s.id), active: s.active(), id: s.id, cwd: s.cwd, asked: super::named(&s.title, asked), said, turns, model: if s.model.is_empty() { model } else { s.model }, ..Default::default() }))
        .collect()
}

pub fn read(c: &Conversation) -> Vec<Turn> {
    let all = sessions();
    let s = all.iter().find(|s| s.id == c.id).cloned().unwrap_or(Session { id: c.id.clone(), cwd: c.cwd.clone(), times: [0, 0, 1, 0], ..Default::default() });
    with_subs(turns_of(&s), &all, &c.id)
}

/// The sessions `id` began (its subagents), each a sub turn where it began, its thread its session.
fn with_subs(mut turns: Vec<Turn>, all: &[Session], id: &str) -> Vec<Turn> {
    for child in all.iter().filter(|x| x.parent == id) {
        let at = at_ms(child.times[0]);
        let sub = Turn { kind: "sub".into(), at: at.clone(), text: child.title.clone(), from: "task".into(), to: child.id.clone(), note: format!("opencode:{}", child.id), status: if child.at_rest() { "ok".into() } else { String::new() }, ..Default::default() };
        let i = turns.iter().position(|t| t.at > at).unwrap_or(turns.len());
        turns.insert(i, sub);
    }
    for (i, t) in turns.iter_mut().enumerate() {
        t.n = i as u64 + 1;
    }
    turns
}

/// A subagent's own thread: the session it is.
pub fn sub_turns(id: &str) -> Vec<Turn> {
    let s = sessions().into_iter().find(|s| s.id == id).unwrap_or(Session { id: id.into(), cwd: String::new(), times: [0, 0, 1, 0], ..Default::default() });
    turns_of(&s)
}

/// opencode's answers to `opencode api GET /api/experimental/usage/limits` and `… GET /api/model`, asked at `now` (seconds since
/// 1970): the limits of its Go plan, and how many tokens each model it has loaded holds, by "maker/model" as in `Usage`. The
/// first asks opencode's own server with the person's sign-in: only on their key press. Without Go, or not signed in, no limits;
/// what can't be read is left out. Null for an answer that didn't come: None, as for one that isn't of this shape.
// ponytail: a workspace's monthly budgets in dollars are passed over; they hold for some models or people only
pub fn told(limits: &Value, models: &Value, now: i64) -> (Option<Vec<Limit>>, Option<Vec<(String, u64)>>) {
    let has_go = limits["data"]["go"].is_object();
    let limits: Option<Vec<Limit>> = limits.get("data").map(|data| [("rolling", "5 hours"), ("weekly", "week"), ("monthly", "month")].into_iter().filter_map(|(key, name)| {
        let of = &data["go"][key];
        let reached = of["limited"].as_bool()?;
        let used_percent = of["percent"].as_f64().filter(|p| (0.0..=100.0).contains(p));
        // (reached is told without its number too)
        if used_percent.is_none() && !reached { return None; }
        Some(Limit {
            name: name.into(),
            used_percent,
            // (to the whole second after it: before, it isn't over)
            resets_at: of["resetsAt"].as_f64().filter(|at| *at > 0.0).map(|at| (at / 1000.0).ceil() as i64),
            reached,
            // opencode goes on with every other maker's models
            models: vec!["opencode-go/".into()],
            account: String::new(),
            from: "opencode's own answer",
            as_of: now,
        })
    }).collect());
    // a Go plan with no window that can be read isn't one without limits
    let limits = limits.filter(|all| !all.is_empty() || !has_go);
    let sizes = models["data"].as_array().map(|all| all.iter().filter_map(|m| {
        let size = m["limit"]["context"].as_u64().filter(|n| *n > 0)?;
        Some((format!("{}/{}", m["providerID"].as_str()?, m["id"].as_str()?), size))
    }).collect());
    (limits, sizes)
}

pub fn resume(c: &Conversation) -> Vec<String> {
    vec!["opencode".into(), "--session".into(), c.id.clone()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_does_while_opencode_is_as_it_was_or_it_is_young_enough() {
        let of = |m: &str, home: &str| (m.to_string(), PathBuf::from(home), PathBuf::from("/o"));
        let (here, was, now) = (of("mac", "/h"), vec![("opencode.db".to_string(), 1, 1)], vec![("opencode.db".to_string(), 2, 1)]);
        let old = Asked { at: now_ms() - 20_000, of: here.clone(), written: was.clone(), all: vec![] };
        assert!(old.will_do(&here, &was) && !old.will_do(&here, &now));
        assert!(!old.will_do(&of("box", "/h"), &was), "another machine's, of the same home");
        assert!(!old.will_do(&of("mac", "/h2"), &was), "another home's");
        pace(Duration::from_secs(60));
        assert!(old.will_do(&here, &now));
        ask_again();
        assert!(!old.will_do(&here, &now) && old.will_do(&here, &was));
        assert!(Asked { at: now_ms() - 1000, ..old.clone() }.will_do(&here, &now), "never asked twice in a few seconds");
        pace(Duration::ZERO);
        assert!(!Asked { at: now_ms() - AT_MOST.as_millis() as u64 - 1, ..old.clone() }.will_do(&here, &was), "past its limit");
        assert!(!Asked { at: now_ms() + 60_000, ..old.clone() }.will_do(&here, &was), "from a clock since gone back");
        assert!(!Asked { written: vec![], ..old }.will_do(&here, &[]), "asked while it was being written");
    }

    #[test]
    fn a_failure_is_waited_on_a_moment_and_not_until_a_clock_catches_up() {
        assert!(just(10_000, 10_000) && just(10_000, 69_999));
        assert!(!just(10_000, 70_000) && !just(10_000, 9_999));
    }

    #[test]
    fn a_database_just_written_or_from_a_clock_ahead_tells_nothing_apart() {
        let db = |at: u64| vec![("opencode.db".to_string(), at, 1)];
        assert_eq!(settled(db(1000), 10_000), db(1000));
        assert!(settled(db(9000), 10_000).is_empty() && settled(db(70_000), 10_000).is_empty());
    }

    #[test]
    fn questions_asked_together_keep_whose_words_each_answer_is() {
        let read = |state: Value| {
            let mut ctx = Ctx::default();
            part_tool(&json!({"type": "tool", "id": "p1", "name": "question", "state": state}), "t", &mut ctx);
            ctx.turns.into_vec()
        };
        let input = json!({"questions": [
            {"question": "Which?", "options": [{"label": "Red, ripe", "description": "Sweet"}, {"label": "Blue", "description": "Tart"}]},
            {"question": "Which more?", "multiple": true, "options": [{"label": "Pears"}, {"label": "Figs"}]},
            {"question": "When?", "options": [{"label": "Now"}]}]});
        let t = read(json!({"status": "completed", "input": input, "metadata": {"answers": [["Red, ripe"], ["Figs", "Pears, but ripe"], []]}}));
        let asked: Vec<_> = t.iter().filter(|t| t.kind == "question").map(|t| (t.answer.as_str(), t.asking.as_deref().unwrap())).collect();
        assert!(asked.iter().enumerate().all(|(i, (_, a))| (a.call.as_str(), a.place, a.of) == ("p1", i + 1, 3)), "{asked:?}");
        assert_eq!((&asked[0].1.notes[..], asked[1].1.many, asked[0].1.many), (&["Sweet".to_string(), "Tart".into()][..], true, false));
        assert_eq!(asked.iter().map(|(said, a)| (*said, &a.picked[..], a.own.as_str())).collect::<Vec<_>>(),
            [("Red, ripe", &[1][..], ""), ("Figs, Pears, but ripe", &[2][..], "Pears, but ripe"), ("", &[][..], "")]);
        // still asked, or put aside
        for state in [json!({"status": "running", "input": input}), json!({"status": "error", "input": input, "error": "dismissed"})] {
            assert!(read(state).iter().all(|t| t.kind == "question" && t.answer.is_empty()));
        }
    }

    #[test]
    fn shows_one_provider_failure_even_without_assistant_text() {
        let error = serde_json::json!({"type":"provider.quota","message":"Allowance reached"});
        let out = turns(&[
            serde_json::json!({"type":"user","text":"Hello"}),
            serde_json::json!({"type":"assistant","content":[],"error":error}),
            serde_json::json!({"type":"idle","error":error}),
        ]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].status, "failed");
        assert!(out[1].text.contains("Allowance reached"));
    }

    #[test]
    fn reads_an_export() {
        let messages = json!([
            {"type": "user", "time": {"created": 1000}, "text": "fix it"},
            {"type": "synthetic", "text": "<shell …>"},
            {"type": "assistant", "id": "m1", "model": {"id": "kimi-k3.1-pro", "providerID": "opencode-go"}, "cost": 0.5,
             "tokens": {"input": 3, "output": 9, "cache": {"read": 100, "write": 5}}, "content": [
                {"type": "reasoning", "text": "look first", "time": {"created": 1000, "completed": 3600}},
                {"type": "tool", "name": "read", "state": {"status": "completed", "input": {"filePath": "/w/a.txt"}}},
                {"type": "tool", "name": "bash", "state": {"status": "error", "input": {"command": "go test"}, "output": "failed"}},
                {"type": "tool", "id": "p1", "name": "question", "state": {"status": "completed", "input": {"questions": [{"question": "Which?", "options": [{"label": "A"}]}]}, "metadata": {"answers": [["A"]]}}},
                {"type": "tool", "name": "bash", "state": {"status": "completed", "input": {"command": "git commit -m x"}, "content": [{"text": "[main 0abc1234] x"}]}},
                {"type": "tool", "name": "apply_patch", "state": {"status": "completed", "input": {"patchText": "*** Update File: x.go\n+a"}}},
                {"type": "tool", "name": "subagent", "state": {"status": "streaming", "input": ""}},
                {"type": "text", "text": "done"}]}
        ]);
        let t = turns(messages.as_array().unwrap());
        assert_eq!(summary(&t), Some(("fix it".into(), "done".into(), 1, "opencode-go/kimi-k3.1-pro".into(), 0)), "it gives no time with its model");
        let kinds: Vec<&str> = t.iter().map(|t| t.kind.as_str()).collect();
        assert_eq!(kinds, ["asked", "thought", "tool", "tool", "question", "answer", "tool", "commit", "tool", "tool", "said"]);
        assert_eq!(t.iter().map(|t| t.n).collect::<Vec<_>>(), (1..=11).collect::<Vec<_>>());
        assert_eq!(t[1].seconds, 3, "it thought 2.6s");
        assert_eq!((t[4].answer.as_str(), t[5].question, t[7].hash.as_str()), ("A", 5, "0abc123"));
        assert_eq!(t[6].output, "[main 0abc1234] x");
        assert_eq!(t[3].output, "failed");
        assert_eq!((t[2].name.as_str(), t[2].file.as_str()), ("read", "/w/a.txt"));
        assert_eq!((t[0].at.as_str(), at_ms(1_796_000_000_042)), ("1970-01-01T00:00:01.000Z", "2026-11-30T00:53:20.042Z".to_string()));
        assert_eq!((t[2].text.as_str(), t[2].status.as_str()), ("Read a.txt", "ok"));
        assert_eq!((t[3].text.as_str(), t[3].status.as_str()), ("Ran go test", "error"));
        assert_eq!(t[8].text, "Edited x.go +1 −0");
        assert_eq!(t[9].text, "Using task");
        let u = t[10].usage.as_ref().unwrap();
        assert_eq!((u.model.as_str(), u.cache_read, u.cost), ("opencode-go/kimi-k3.1-pro", 100, 0.5));
        assert_eq!(escape("a b/c"), "a%20b%2Fc");
    }

    #[test]
    fn each_request_counts_with_what_it_thought_and_a_fork_brings_none_twice() {
        let said = |id: &str, kind: &str, model: Value, output: u64| json!({"id": id, "type": kind, "time": {"created": 1_796_000_000_042_i64}, "model": model, "cost": 0,
            "tokens": {"input": 3, "output": output, "reasoning": 40, "cache": {"read": 100, "write": 5}}, "content": []});
        let sol = json!({"providerID": "opencode-go", "id": "sol"});
        // (one that failed says nothing, but was asked; one at work has no tokens yet)
        let session = |fork: &str| requests(&[json!({"type": "user", "time": {"created": 1}, "text": "fix it"}), said(&format!("{fork}1"), "assistant", sol.clone(), 9),
            said(&format!("{fork}2"), "compaction", Value::Null, 7), json!({"type": "compaction", "time": {"created": 2}, "status": "running"}), json!({"type": "assistant", "time": {"created": 3}})]);
        let first = session("a");
        assert_eq!(first.iter().map(|(at, u)| (*at, u.model.as_str(), u.input, u.cache_read, u.cache_write, u.out)).collect::<Vec<_>>(),
            [(1_796_000_000, "opencode-go/sol", 3, 100, 5, 49), (1_796_000_000, "", 3, 100, 5, 47)]);
        let ids = |s: &[(i64, Usage)]| s.iter().map(|(_, u)| u.message.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&first), ids(&session("b")));
        assert_ne!(first[0].1.message, first[1].1.message);
    }

    #[test]
    fn its_answers_tell_the_go_plans_limits_and_each_models_size() {
        const NOW: i64 = 1_796_000_000;
        let place = json!({"directory": "/w/shop", "project": {"id": "p", "directory": "/w/shop", "canonical": "/w/shop"}});
        let of = |percent: f64, limited: bool, seconds: i64| json!({"percent": percent, "limited": limited, "resetsAt": (NOW + seconds) * 1000 - 1});
        let answer = |data: Value| json!({"location": place, "data": data});
        let go = |rolling: Value| answer(json!({"workspace": {"id": "wrk_shop", "usageURL": "https://example.com"}, "budgets": [], "go": {"rolling": rolling, "weekly": of(18.5, false, 90), "monthly": of(100.0, true, 900)}}));
        let model = |maker: &str, id: &str, size: i64| json!({"id": id, "modelID": format!("{id}-as-sent"), "providerID": maker, "name": id, "limit": {"context": size, "output": 9}});
        let models = answer(json!([model("opencode-go", "sol", 400_000), model("openai", "sol", 272_000), model("local", "unsaid", 0), {"id": "half"}]));

        let (limits, sizes) = told(&go(of(42.0, false, 60)), &models, NOW);
        let (limits, sizes) = (limits.unwrap(), sizes.unwrap());
        assert_eq!(limits.iter().map(|l| (l.name.as_str(), l.used_percent, l.resets_at, l.reached, l.as_of)).collect::<Vec<_>>(),
            [("5 hours", Some(42.0), Some(NOW + 60), false, NOW), ("week", Some(18.5), Some(NOW + 90), false, NOW), ("month", Some(100.0), Some(NOW + 900), true, NOW)]);
        assert!(limits.iter().all(|l| l.models == ["opencode-go/"]), "never one of all its makers");
        assert_eq!(sizes, [("opencode-go/sol".to_string(), 400_000), ("openai/sol".to_string(), 272_000)]);
        // one window that can't be read takes no other with it
        assert_eq!(told(&go(json!({"percent": "42"})), &models, NOW).0.unwrap().len(), 2);
        // reached is shown also without a number that can be one
        let l = told(&go(json!({"percent": 104, "limited": true, "resetsAt": NOW * 1000})), &models, NOW).0.unwrap();
        assert_eq!((l.len(), l[0].reached, l[0].used_percent), (3, true, None));
        // not signed in; signed in without Go: it answered, and has no limits. The sizes all the same
        for none in [answer(Value::Null), answer(json!({"workspace": {"id": "wrk_shop"}, "budgets": []}))] {
            assert_eq!(told(&none, &models, NOW), (Some(vec![]), Some(sizes.clone())), "{none}");
        }
        // no answer, or one of another shape, is not "no limits"; each by itself
        assert_eq!(told(&go(of(42.0, false, 60)), &Value::Null, NOW), (Some(limits), None));
        for not in [Value::Null, json!({"error": "shop"}), answer(json!({"go": {"rolling": {"percent": "42"}}}))] { assert_eq!(told(&not, &models, NOW), (None, Some(sizes.clone())), "{not}"); }
    }

    #[test]
    fn a_session_it_began_is_a_subagent_where_it_began() {
        let s = |id: &str, parent: &str, created: i64, rest: bool| Session { id: id.into(), cwd: "/w".into(), times: [created, created, if rest { 0 } else { 9 }, if rest { 1 } else { 0 }], parent: parent.into(), title: format!("{id} work"), ..Default::default() };
        let all = [s("p", "", 1_000, true), s("c1", "p", 5_000, true), s("c2", "p", 9_000, false), s("x", "other", 5_000, true)];
        let turn = |at: i64, kind: &str| Turn { kind: kind.into(), at: crate::turn::rfc3339(at), ..Default::default() };
        let got = with_subs(vec![turn(1, "asked"), turn(7, "said")], &all, "p");
        let kinds: Vec<(&str, &str, &str)> = got.iter().map(|t| (t.kind.as_str(), t.to.as_str(), t.status.as_str())).collect();
        assert_eq!(kinds, [("asked", "", ""), ("sub", "c1", "ok"), ("said", "", ""), ("sub", "c2", "")]);
        assert_eq!(got.iter().map(|t| t.n).collect::<Vec<_>>(), [1, 2, 3, 4]);
    }
}
