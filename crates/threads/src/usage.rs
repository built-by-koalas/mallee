//! The limits of the agents' plans, from what the agents themselves write on this computer: never a sign-in file, never a
//! provider. What isn't known is left out, not 0.

mod ask;
mod asked;
mod count;
mod line;
mod told;
mod prices;
mod printed;
pub use ask::{ASKED, ask_one, ask_all, ask_all_aside, asking};
pub use asked::{Failed, keep_asked, size_asked};
pub use count::{Agent, Answer, By, Cost, DAYS, NO_MODEL, NotCounted, PlanTimes, Speed, ThreadUsage, Used, answer, counting, so_far, thread_usage, visit_replies};
pub use prices::{Own, OwnPrice};
pub use printed::{menu_stands, on_screen, printed};
pub use line::{holds, keep_line};
pub use told::keep_told;

use crate::{Value, homes, rfc3339, seconds};
use serde::{Deserialize, Serialize, Serializer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

const DAY: i64 = 86400;
/// The longest window of a plan: what was written before it says nothing of now.
const WEEK: i64 = 7 * DAY;
/// How much of a file's end is read. What says a limit is written with every reply, or is the last there is.
// ponytail: claude at the limit of one model, gone on in the same file with another for longer than this, is not seen
const END: u64 = 256 << 10;
/// codex gives one reset time a few seconds apart from entry to entry (1 to 3 s seen).
const SAME: i64 = 60;
/// Counts of threads side by side come in out of order (98, 99, 98): the highest of this long before the newest.
const SIDE_BY_SIDE: i64 = 600;

/// A window told below this much, in percent, is not the one a refusal just after ran into.
const NEARLY: f64 = 80.0;

/// One window of an agent's plan.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Limit {
    /// "5 hours", "week"
    pub name: String,
    /// None: the agent didn't say how much
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_percent: Option<f64>,
    /// seconds since 1970; None: it didn't say
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "time_known")]
    pub resets_at: Option<i64>,
    pub reached: bool,
    /// the models it holds for, "opencode-go/" all of that maker's; none: all of the agent's
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// "" the agent's usual one
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account: String,
    pub from: &'static str,
    #[serde(serialize_with = "time")]
    pub as_of: i64,
}

fn time<S: Serializer>(at: &i64, s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&rfc3339(*at)) }

fn time_known<S: Serializer>(at: &Option<i64>, s: S) -> Result<S::Ok, S::Error> { time(&at.unwrap_or_default(), s) }

/// Whether an agent is at its limit now, and until when: the question of whoever would start or send something. `account` ""
/// the usual one; `model` "" not chosen yet: only a limit of all its models counts. None: not known to be, or not until
/// when; one like that is shown (`limits`) and refuses nothing, for only a reply could end it.
pub fn at_limit(agent: &str, account: &str, model: &str) -> Option<Limit> {
    pick(limits(agent), account, model)
}

impl Limit {
    /// Whether it holds for this model of its agent, by any name it is asked for. "": for all of the agent's.
    pub fn holds_for(&self, model: &str) -> bool {
        // ("opus" is claude's own short name for claude-opus-5-6, "[1m]" its longer window)
        let model = model.split('[').next().unwrap_or("");
        // (one that ends with "/" is a maker's: all its models. pi's have their maker before them: gpt-5.4 is not gpt-5.4-mini, nor the same one of another maker, on another bill)
        let holds = |m: &String| match m.rsplit_once('/') { Some((_, "")) => model.starts_with(m.as_str()), Some((_, name)) => m == model || name == model, None => m.contains(model) };
        self.models.is_empty() || (!model.is_empty() && self.models.iter().any(holds))
    }
}

fn pick(limits: Vec<Limit>, account: &str, model: &str) -> Option<Limit> {
    limits.into_iter()
        .filter(|l| l.reached && l.resets_at.is_some() && l.account == account)
        .filter(|l| l.holds_for(model))
        .max_by_key(|l| l.resets_at)
}

/// Reading a conversation must never cause a usage refresh.
pub fn cached_highest(agent: &str, account: &str, model: &str) -> Option<Limit> {
    folder(agent)?;
    let file = count::kept().join(format!("limits-{agent}.json"));
    let (_, limits) = kept_limits(&file, agent, &homes(agent))?;
    let now = now();
    limits.into_iter().filter(|l| l.account == account && l.holds_for(model)
        && l.resets_at.is_none_or(|at| now < at) && l.used_percent.is_some_and(f64::is_finite))
        .max_by(|a,b| a.used_percent.partial_cmp(&b.used_percent).unwrap())
}

/// Every limit known now, reached or not, of each account; one whose time has come is gone. None at all: not known.
pub fn limits(agent: &str) -> Vec<Limit> {
    let mut all = known(agent, 0, 5);
    all.retain(|l| l.resets_at.is_none_or(|at| now() < at));
    all
}

fn now() -> i64 { std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }

/// The limits read `age` seconds ago at most, and after `since`; one whose time has just come is among them still.
fn known(agent: &str, since: i64, age: i64) -> Vec<Limit> {
    type Read = Vec<(String, i64, Vec<Limit>)>;
    static READ: Mutex<Read> = Mutex::new(Vec::new());
    // (locked while reading, so that those who ask at once wait for one reading)
    let mut read = READ.lock().unwrap();
    let now = now();
    if let Some((_, _, l)) = read.iter().find(|(a, at, _)| a == agent && fresh(*at, now, since, age)) { return l.clone(); }
    if folder(agent).is_none() { return vec![]; }
    let homes = homes(agent);
    // (what another mallee found: a command is a new one each time)
    let file = count::kept().join(format!("limits-{agent}.json"));
    let (at, found) = kept_or_looked(&file, agent, &homes, now, since, age);
    read.retain(|(a, ..)| a != agent);
    read.push((agent.to_string(), at, found.clone()));
    found
}

/// Whether a look at `at` still does: `age` seconds old at most, and after `since`.
fn fresh(at: i64, now: i64, since: i64, age: i64) -> bool { (0..age).contains(&(now - at)) && at > since }

fn kept_or_looked(file: &Path, agent: &str, homes: &[(String, PathBuf)], now: i64, since: i64, age: i64) -> (i64, Vec<Limit>) {
    kept_limits(file, agent, homes).filter(|k| fresh(k.0, now, since, age)).unwrap_or_else(|| {
        let found = limits_in(agent, homes, now);
        // can't be kept: looked for again the next time
        let _ = keep_limits(file, now, &found, homes);
        (now, found)
    })
}

/// A limit as it is kept for the next mallee: its account hashed, its window, percent, end, whether reached, models, and when
/// it was told. No path, and nothing that was said.
type KeptLimit = (u64, String, Option<f64>, Option<i64>, bool, Vec<String>, i64);

/// Of other folders than those looked into now it says nothing.
fn of(homes: &[(String, PathBuf)]) -> u64 { count::hash(&format!("{homes:?}")) }

fn keep_limits(file: &Path, now: i64, found: &[Limit], homes: &[(String, PathBuf)]) -> std::io::Result<()> {
    let kept: Vec<KeptLimit> = found.iter().map(|l| (count::hash(&l.account), l.name.clone(), l.used_percent, l.resets_at, l.reached, l.models.clone(), l.as_of)).collect();
    if let Some(dir) = file.parent() { count::folder(dir)?; }
    crate::save_cache(file, &(now, of(homes), kept))
}

fn kept_limits(file: &Path, agent: &str, homes: &[(String, PathBuf)]) -> Option<(i64, Vec<Limit>)> {
    #[derive(Deserialize)]
    struct Kept(i64, u64, Vec<KeptLimit>);
    let Kept(at, whose, kept) = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    if whose != of(homes) { return None; }
    let limits = kept.into_iter().filter_map(|(account, name, used_percent, resets_at, reached, models, as_of)| {
        let account = homes.iter().find(|h| count::hash(&h.0) == account)?.0.clone();
        // (a refusal tells claude's files no percent)
        let from = if agent == "claude" && !reached { LINE } else { from(agent) };
        Some(Limit { name, used_percent, resets_at, reached, models, account, from, as_of })
    }).collect();
    Some((at, limits))
}

/// The plan of one account, by the name its agent gives it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Plan {
    /// "" the agent's usual one
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account: String,
    pub name: String,
}

/// The plans an agent names in its files: codex alone does. Read when asked, never kept.
fn plans(agent: &str) -> Vec<Plan> {
    if agent != "codex" { return vec![]; }
    homes(agent).into_iter().filter_map(|(account, home)| Some(Plan { account, name: plan_in(&files(&home.join("sessions"), now()))? })).collect()
}

/// By the newest of these files that names one.
// ponytail: the twenty newest are looked into, for an older one may name a plan that is no more
fn plan_in(files: &[(PathBuf, i64)]) -> Option<String> { files.iter().take(20).find_map(|f| read("codex", &f.0).plan.clone()) }

const LINE: &str = "claude's status line";

fn from(agent: &str) -> &'static str { match agent { "codex" => "codex's session files", "pi" => "pi's session files", _ => "claude's session files" } }

fn folder(agent: &str) -> Option<&'static str> {
    match agent { "codex" | "pi" => Some("sessions"), "claude" => Some("projects"), _ => None }
}

fn limits_in(agent: &str, homes: &[(String, PathBuf)], now: i64) -> Vec<Limit> {
    let Some(folder) = folder(agent) else { return vec![] };
    homes.iter().flat_map(|(account, home)| {
        let files = files(&home.join(folder), now);
        let mut all = if agent == "codex" { codex(&files, now, told::windows(home)) } else { refusals(agent, &files, now) };
        all.retain(|l| l.resets_at.is_none_or(|at| now < at + SAME));
        if agent == "claude" { line::beside(&mut all, account, now); }
        for l in &mut all { l.account.clone_from(account); }
        all
    }).collect()
}

/// When this conversation's last turn was refused at a limit, as its file says; None once another began.
pub fn turn_refused(agent: &str, conversation: &str) -> Option<i64> {
    let (_, path) = file_of(agent, conversation)?;
    // (an agent at work writes all the time: its entries are looked into only where one can say it)
    if says_limit(&path) { read(agent, &path).ended } else { None }
}

/// The account whose files have this conversation; "" the usual one, also where it isn't found.
pub fn account_of(agent: &str, conversation: &str) -> String { file_of(agent, conversation).map_or(String::new(), |(account, _)| account) }

/// What became of a turn that was refused at a limit.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused { Until(Limit), Over }

/// Whether this conversation's last turn was refused at a limit, as its file says, and whether that still holds (a minute
/// longer than the time given, to be sure). None: it wasn't, or its file isn't found. The account's other threads, which say
/// that too, are looked through again after `age` seconds: that is a look at every file of the week. A file written to since
/// that look has them looked through at once.
pub fn refused(agent: &str, conversation: &str, age: i64) -> Option<Refused> {
    let (account, path) = file_of(agent, conversation)?;
    let last = read(agent, &path).refused.last()?.clone();
    let since = last.at.max((crate::mtime_ms(&path) / 1000) as i64);
    Some(still(&last, known(agent, since, age).into_iter().filter(|l| l.account == account && l.resets_at.is_none_or(|at| now() < at + SAME))))
}

fn still(last: &Refusal, known: impl Iterator<Item = Limit>) -> Refused {
    known.filter(|l| l.reached && (l.models.is_empty() || l.models == last.models)).max_by_key(|l| l.resets_at).map_or(Refused::Over, Refused::Until)
}

/// A conversation's file and the account it is of. Looked for in all folders once; not found, again after a while.
fn file_of(agent: &str, conversation: &str) -> Option<(String, PathBuf)> {
    type Found = HashMap<(String, String), (Instant, Option<(String, PathBuf)>)>;
    static FOUND: Mutex<Option<Found>> = Mutex::new(None);
    let folder = folder(agent)?;
    if conversation.is_empty() { return None; }
    let key = (agent.to_string(), conversation.to_string());
    if let Some((at, found)) = FOUND.lock().unwrap().get_or_insert_default().get(&key)
        && (found.as_ref().is_some_and(|f| f.1.exists()) || (found.is_none() && at.elapsed() < Duration::from_secs(10))) { return found.clone(); }
    // (one look through the folders for all who ask in that time)
    type Listed = HashMap<String, (Instant, Vec<(String, PathBuf)>)>;
    static LISTED: Mutex<Option<Listed>> = Mutex::new(None);
    let found = {
        let mut listed = LISTED.lock().unwrap();
        let listed = listed.get_or_insert_default();
        if listed.get(agent).is_none_or(|l| l.0.elapsed() >= Duration::from_secs(10)) {
            let all = homes(agent).into_iter().flat_map(|(account, home)| files(&home.join(folder), 0).into_iter().map(move |f| (account.clone(), f.0))).collect();
            listed.insert(agent.to_string(), (Instant::now(), all));
        }
        listed[agent].1.iter().find(|(_, p)| p.file_stem().is_some_and(|s| s.to_string_lossy().ends_with(conversation))).cloned()
    };
    FOUND.lock().unwrap().get_or_insert_default().insert(key, (Instant::now(), found.clone()));
    found
}

/// The transcripts below `dir` written to in the week before `now`, the newest first.
fn files(dir: &Path, now: i64) -> Vec<(PathBuf, i64)> {
    let (mut dirs, mut out) = (vec![dir.to_path_buf()], vec![]);
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let (Ok(kind), path) = (e.file_type(), e.path()) else { continue };
            if kind.is_dir() { dirs.push(path); continue; }
            if !kind.is_file() || path.extension().is_none_or(|x| x != "jsonl") { continue; }
            let at = (crate::mtime_ms(&path) / 1000) as i64;
            if at > now - WEEK { out.push((path, at)); }
        }
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.1));
    out
}

#[derive(Clone, Debug, PartialEq)]
struct Window { minutes: i64, used: Option<f64>, resets_at: Option<i64> }

impl Window {
    /// Of this window and not of the one before or after it.
    fn same(&self, other: &Window) -> bool {
        self.minutes == other.minutes && self.resets_at.zip(other.resets_at).is_none_or(|(a, b)| (a - b).abs() <= SAME)
    }

    fn limit(self, as_of: i64, reached: bool, models: Vec<String>, from: &'static str) -> Limit {
        let name = match self.minutes {
            10080 => "week".into(),
            0 => "plan".into(),
            m if m % 1440 == 0 => format!("{} days", m / 1440),
            m if m % 60 == 0 => format!("{} hours", m / 60),
            m => format!("{m} minutes"),
        };
        Limit { name, used_percent: self.used, resets_at: self.resets_at, reached, models, account: String::new(), from, as_of }
    }
}

#[derive(Clone, Debug)]
struct Refusal { at: i64, window: Window, models: Vec<String> }

impl Refusal {
    /// Without a time given it ends with its window, counted from the refusal; it never stands for good.
    fn over(&self, now: i64) -> bool {
        let long = if self.window.minutes > 0 { self.window.minutes * 60 } else { WEEK };
        now >= self.window.resets_at.map_or(self.at + long, |at| at + SAME)
    }
}

/// What the end of one file says, in its order.
#[derive(Default)]
struct Seen {
    windows: Vec<(i64, Window)>,
    /// what was refused, with no reply after it in this file
    refused: Vec<Refusal>,
    /// each model, and when the last thing it replied to was asked: a long answer begun before the limit can end after it
    replied: Vec<(String, i64)>,
    asked: i64,
    /// when the last turn was refused, with none begun since
    ended: Option<i64>,
    /// the model that replied last
    model: String,
    /// the plan's own name, as told last: "plus"
    plan: Option<String>,
}

impl Seen {
    fn reply(&mut self, model: &str) {
        let at = self.asked;
        self.refused.retain(|r| !r.models.is_empty() && !r.models.iter().any(|m| m == model));
        match self.replied.iter_mut().find(|r| r.0 == model) {
            Some(r) => r.1 = r.1.max(at),
            None => self.replied.push((model.into(), at)),
        }
    }
}

/// What a file is by: written to again, it is read again.
type Stamp = (u128, u64);

fn stamp(path: &Path) -> Stamp { (crate::mtime_ms(path), std::fs::metadata(path).map_or(0, |m| m.len())) }

fn read(agent: &str, path: &Path) -> Arc<Seen> {
    type Read = HashMap<PathBuf, (Stamp, Arc<Seen>)>;
    static READ: Mutex<Option<Read>> = Mutex::new(None);
    let stamp = stamp(path);
    if let Some((_, seen)) = READ.lock().unwrap().get_or_insert_default().get(path).filter(|r| r.0 == stamp) { return seen.clone(); }
    let mut seen = Seen::default();
    for e in end_of(path) {
        let Some(at) = e["timestamp"].as_str().and_then(seconds) else { continue };
        match agent { "codex" => codex_entry(&e, at, &mut seen), "pi" => pi_entry(&e, at, &mut seen), _ => claude_entry(&e, at, &mut seen) }
    }
    let seen = Arc::new(seen);
    READ.lock().unwrap().get_or_insert_default().insert(path.to_path_buf(), (stamp, seen.clone()));
    seen
}

/// The whole entries in a file's end. One still being written is not one yet.
fn end_of(path: &Path) -> Vec<Value> {
    use std::io::{Read, Seek, SeekFrom};
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = std::fs::File::open(path)?;
        let from = f.metadata()?.len().saturating_sub(END);
        f.seek(SeekFrom::Start(from))?;
        let mut b = Vec::new();
        f.take(END).read_to_end(&mut b)?;
        if from > 0 { b.drain(..b.iter().position(|b| *b == b'\n').map_or(b.len(), |i| i + 1)); }
        b.truncate(b.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1));
        Ok(b)
    };
    let Ok(bytes) = read() else { return vec![] };
    bytes.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice(l).ok()).collect()
}

/// Whether codex says with this entry that it was refused at its limit.
pub(crate) fn codex_refused(e: &Value) -> bool {
    let p = &e["payload"];
    e["type"] == "event_msg" && p["type"] == "task_complete" && p["error"]["codex_error_info"] == "usage_limit_exceeded"
}

fn codex_entry(e: &Value, at: i64, seen: &mut Seen) {
    let p = &e["payload"];
    if e["type"] == "event_msg" && matches!(p["type"].as_str(), Some("task_complete" | "task_started")) { seen.ended = codex_refused(e).then_some(at); }
    if codex_refused(e) {
        seen.refused = vec![Refusal { at, window: fullest(&seen.windows, at), models: vec![] }];
    } else if e["type"] == "event_msg" && p["type"] == "token_count" {
        let r = &p["rate_limits"];
        // another plan's or one model's says nothing of codex's own; after a refusal one with no windows comes ("premium")
        if r["limit_id"].as_str().is_some_and(|id| id != "codex") { return; }
        if let Some(plan) = r["plan_type"].as_str() { seen.plan = Some(plan.into()); }
        for w in [&r["primary"], &r["secondary"]] {
            let Some(used) = w["used_percent"].as_f64() else { continue };
            seen.windows.push((at, Window { minutes: w["window_minutes"].as_i64().unwrap_or(0), used: Some(used), resets_at: w["resets_at"].as_i64() }));
        }
    } else if e["type"] == "response_item" {
        if p["role"] == "assistant" || matches!(p["type"].as_str(), Some("reasoning" | "function_call" | "custom_tool_call")) { seen.reply(""); } else { seen.asked = at; }
    }
}

/// The window that was reached by a refusal at `at`: the fullest of those told last before it. One far from full wasn't:
/// then it isn't known which.
fn fullest(windows: &[(i64, Window)], at: i64) -> Window {
    let before = || windows.iter().filter(|(told, w)| *told <= at && w.resets_at.is_none_or(|end| end > at));
    let last = before().map(|w| w.0).max().unwrap_or(0);
    before().filter(|w| w.0 >= last - SIDE_BY_SIDE && w.1.used.is_some_and(|used| used >= NEARLY)).max_by(|a, b| a.1.used.unwrap_or(0.0).total_cmp(&b.1.used.unwrap_or(0.0)))
        .map_or(Window { minutes: 0, used: None, resets_at: None }, |w| w.1.clone())
}

fn codex(files: &[(PathBuf, i64)], now: i64, told: Vec<(i64, Window)>) -> Vec<Limit> {
    let mut all = Seen::default();
    for (path, written) in files {
        // the limits are the account's: once a file says them, an older one has nothing newer
        if all.windows.iter().map(|w| w.0).max().is_some_and(|newest| *written < newest - SIDE_BY_SIDE) { break; }
        let seen = read("codex", path);
        all.windows.extend(seen.windows.iter().cloned());
        all.refused.extend(seen.refused.iter().cloned());
        all.replied.extend(seen.replied.iter().cloned());
    }
    // what its app server said over the protocol, beside what its files say: the newest stands
    all.windows.extend(told);
    let replied = all.replied.iter().map(|r| r.1).max().unwrap_or(0);
    let refused = all.refused.into_iter().max_by_key(|r| r.at).map(|mut r| {
        // by what every thread was told: a new one is refused before it is told of any window, one left alone for a day
        // knows only what was so then
        r.window = fullest(&all.windows, r.at);
        r
    }).filter(|r| !r.over(now) && replied <= r.at);
    let mut minutes: Vec<i64> = all.windows.iter().map(|w| w.1.minutes).collect();
    minutes.sort();
    minutes.dedup();
    let mut out = vec![];
    let mut said = false;
    for m in minutes {
        let of: Vec<&(i64, Window)> = all.windows.iter().filter(|w| w.1.minutes == m).collect();
        let Some((as_of, newest)) = of.iter().max_by_key(|w| w.0) else { continue };
        let used = of.iter().filter(|(at, w)| *at >= as_of - SIDE_BY_SIDE && w.same(newest)).filter_map(|w| w.1.used).max_by(f64::total_cmp);
        let hit = refused.as_ref().filter(|r| r.window.same(newest));
        said |= hit.is_some();
        // (begun anew since, without waiting for its time: what was refused before is over)
        said |= refused.as_ref().is_some_and(|r| r.window.minutes == m && *as_of > r.at);
        out.push(Window { used, ..newest.clone() }.limit(hit.map_or(*as_of, |r| r.at.max(*as_of)), hit.is_some(), vec![], from("codex")));
    }
    if let Some(r) = refused && !said { out.push(r.window.limit(r.at, true, vec![], from("codex"))); }
    out
}

/// Whether claude says with this entry that it was refused at its plan's limit: not a passing overload, nor a model that
/// needs paying for.
pub(crate) fn claude_refused(e: &Value) -> bool {
    e["type"] == "assistant" && e["isApiErrorMessage"] == true && e["apiError"] == "usage_limit_reached"
}

/// When claude's last turn was refused, after this entry; `was` before it. Only a message or a reply ends that: /model, which
/// a person is likely to type then, and what claude writes by itself is neither.
pub(crate) fn claude_ended(e: &Value, at: i64, was: Option<i64>) -> Option<i64> {
    if claude_refused(e) { return Some(at); }
    if matches!(e["type"].as_str(), Some("user" | "assistant")) && !crate::claudes_own(e) { None } else { was }
}

fn claude_entry(e: &Value, at: i64, seen: &mut Seen) {
    if e["isSidechain"] != true { seen.ended = claude_ended(e, at, seen.ended); }
    if claude_refused(e) {
        let i = &e["apiErrorParams"]["rate_limit_info"];
        let kind = i["rateLimitType"].as_str().unwrap_or("");
        let minutes = if kind.starts_with("five_hour") { 300 } else if kind.starts_with("seven_day") { 10080 } else { 0 };
        // one that isn't of the plan as a whole holds for the model that ran into it: with that not known, it isn't one
        let models = if matches!(kind, "five_hour" | "seven_day" | "") { vec![] } else { vec![seen.model.clone()] };
        if models.iter().any(String::is_empty) { return; }
        let r = Refusal { at, window: Window { minutes, used: None, resets_at: i["resetsAt"].as_i64() }, models };
        seen.refused.retain(|o| o.models != r.models || o.window.minutes != r.window.minutes);
        seen.refused.push(r);
    } else if e["type"] == "assistant" && e["isApiErrorMessage"] != true && let Some(m) = e["message"]["model"].as_str().filter(|m| *m != "<synthetic>") {
        // (a side task kept in the same file can run on another)
        if e["isSidechain"] != true || seen.model.is_empty() { seen.model = m.into(); }
        seen.reply(m);
    } else if e["type"] == "user" {
        seen.asked = at;
    }
}

/// When the ChatGPT plan pi was refused at goes on, by pi's words, to the minute: "You have hit your ChatGPT usage limit (plus
/// plan). Try again in ~42 min." Without the minutes it says the same of any request that came too fast; its other makers give no
/// time: none of those is a limit here, the thread shows pi's own words.
fn pi_goes_on(m: &Value, at: i64) -> Option<i64> {
    let (_, said) = m["errorMessage"].as_str().filter(|_| m["stopReason"] == "error")?.split_once("You have hit your ChatGPT usage limit")?;
    let minutes: i64 = said.split_once("Try again in ~")?.1.split_once(" min")?.0.parse().ok()?;
    Some(at + minutes.checked_mul(60).filter(|s| (0..=WEEK + DAY).contains(s))?)
}

/// When pi's last turn was refused, after this entry; `was` before it. A message, a reply or another failure ends that.
pub(crate) fn pi_ended(e: &Value, at: i64, was: Option<i64>) -> Option<i64> {
    match e["message"]["role"].as_str() { Some("user") => None, Some("assistant") => pi_goes_on(&e["message"], at).map(|_| at), _ => was }
}

/// pi goes on at once with another model, of another maker too: a limit holds for the one that was refused.
fn pi_entry(e: &Value, at: i64, seen: &mut Seen) {
    seen.ended = pi_ended(e, at, seen.ended);
    let m = &e["message"];
    match m["role"].as_str() {
        Some("user") => seen.asked = at,
        Some("assistant") => {
            let (Some(provider), Some(model)) = (m["provider"].as_str(), m["model"].as_str()) else { return };
            let model = if model.contains('/') { model.into() } else { format!("{provider}/{model}") };
            if let Some(end) = pi_goes_on(m, at) {
                seen.refused.retain(|r| r.models != [model.clone()]);
                seen.refused.push(Refusal { at, window: Window { minutes: 0, used: None, resets_at: Some(end) }, models: vec![model] });
            } else if !matches!(m["stopReason"].as_str(), Some("error" | "aborted")) { seen.reply(&model); }
        }
        _ => {}
    }
}

/// claude's and pi's files say only that a limit was reached; how much is left claude tells its status line alone, pi nobody.
fn refusals(agent: &str, files: &[(PathBuf, i64)], now: i64) -> Vec<Limit> {
    let mut refused: Vec<Refusal> = vec![];
    for (path, _) in files {
        // (looked for as bytes first: a week of claude's files is a thousand and more, and hardly one has it)
        if says_limit(path) { refused.extend(read(agent, path).refused.iter().filter(|r| !r.over(now)).cloned()); }
    }
    let Some(first) = refused.iter().map(|r| r.at).min() else { return vec![] };
    let mut replied: Vec<(String, i64)> = vec![];
    for (path, _) in files.iter().take_while(|(_, written)| *written > first) { replied.extend(read(agent, path).replied.iter().cloned()); }
    refused.retain(|r| !replied.iter().any(|(m, at)| *at > r.at && (r.models.is_empty() || r.models.contains(m))));
    refused.sort_by_key(|r| std::cmp::Reverse(r.at));
    let mut out: Vec<Limit> = vec![];
    for r in refused {
        let l = r.window.limit(r.at, true, r.models, from(agent));
        if !out.iter().any(|o| o.name == l.name && o.models == l.models) { out.push(l); }
    }
    out
}

fn says_limit(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    const WORDS: [&[u8]; 3] = [b"\"usage_limit_reached\"", b"\"usage_limit_exceeded\"", b"You have hit your ChatGPT usage limit"]; // claude's, codex's, pi's
    static SAYS: Mutex<Option<HashMap<PathBuf, (Stamp, bool)>>> = Mutex::new(None);
    let stamp = stamp(path);
    if let Some((_, says)) = SAYS.lock().unwrap().get_or_insert_default().get(path).filter(|r| r.0 == stamp) { return *says; }
    let look = || {
        let mut f = std::fs::File::open(path).ok()?;
        f.seek(SeekFrom::Start(stamp.1.saturating_sub(END))).ok()?;
        let mut b = Vec::new();
        f.take(END).read_to_end(&mut b).ok()?;
        Some(WORDS.iter().any(|word| b.windows(word.len()).any(|w| w == *word)))
    };
    let says = look().unwrap_or(false);
    SAYS.lock().unwrap().get_or_insert_default().insert(path.to_path_buf(), (stamp, says));
    says
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_798_000_000;
    const RESET: i64 = NOW + 300_000;

    fn t(at: i64) -> String { rfc3339(at) }
    fn counted(at: i64, week: f64, resets_at: i64) -> Value {
        json!({"timestamp": t(at), "type": "event_msg", "payload": {"type": "token_count", "rate_limits": {"limit_id": "codex",
            "primary": {"used_percent": week, "window_minutes": 10080, "resets_at": resets_at}, "secondary": null}}})
    }
    fn refused(at: i64) -> [Value; 2] {
        [json!({"timestamp": t(at), "type": "event_msg", "payload": {"type": "token_count", "rate_limits": {"limit_id": "premium", "primary": null, "secondary": null}}}),
         json!({"timestamp": t(at), "type": "event_msg", "payload": {"type": "task_complete", "error": {"message": "shop", "codex_error_info": "usage_limit_exceeded"}}})]
    }
    fn said_by(at: i64, role: &str) -> Value { json!({"timestamp": t(at), "type": "response_item", "payload": {"type": "message", "role": role, "content": []}}) }
    fn answer(asked: i64, at: i64) -> [Value; 2] { [said_by(asked, "user"), said_by(at, "assistant")] }
    fn claude_answer(asked: i64, at: i64, model: &str) -> [Value; 2] { [json!({"timestamp": t(asked), "type": "user", "message": {"content": "Trim the API"}}), claudes(at, model)] }
    fn claudes(at: i64, model: &str) -> Value { json!({"timestamp": t(at), "type": "assistant", "message": {"model": model, "content": []}}) }
    fn claude_no(at: i64, kind: &str, error: &str) -> Value {
        json!({"timestamp": t(at), "type": "assistant", "isApiErrorMessage": true, "error": "rate_limit", "apiError": error, "message": {"model": "<synthetic>", "content": []},
            "apiErrorParams": {"rate_limit_info": {"status": "rejected", "resetsAt": RESET, "rateLimitType": kind}}})
    }

    /// The limits these files say, each written when its last entry was, its next one half written.
    fn said(agent: &str, files: &[&[Value]], now: i64) -> Vec<Limit> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("mallee-limits-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let mut paths: Vec<(PathBuf, i64)> = files.iter().enumerate().map(|(i, lines)| {
            let path = dir.join(format!("{i}.jsonl"));
            std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>() + "{\"half\":").unwrap();
            (path, lines.iter().filter_map(|l| seconds(l["timestamp"].as_str()?)).max().unwrap())
        }).collect();
        paths.sort_by_key(|f| std::cmp::Reverse(f.1));
        let mut l = if agent == "codex" { codex(&paths, now, vec![]) } else { refusals(agent, &paths, now) };
        l.retain(|l| l.resets_at.is_none_or(|at| now < at));
        std::fs::remove_dir_all(dir).unwrap();
        l
    }

    #[test]
    fn codex_says_its_week_beforehand_and_no_empty_or_older_entry_wipes_it() {
        let [empty, _] = refused(NOW - 5);
        let l = said("codex", &[&[counted(NOW - 400, 99.0, RESET + 2)], &[counted(NOW - 20, 98.0, RESET), empty], &[counted(NOW - 90_000, 12.0, RESET)]], NOW);
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].name.as_str(), l[0].used_percent, l[0].resets_at, l[0].reached, l[0].as_of), ("week", Some(99.0), Some(RESET), false, NOW - 20));
        // its time has come: gone, not 0
        assert_eq!(said("codex", &[&[counted(NOW - 20, 98.0, NOW)]], NOW), vec![]);
        // both windows, each its own; the words of an entry inside a message say nothing
        let two = json!({"timestamp": t(NOW - 9), "type": "event_msg", "payload": {"type": "token_count", "rate_limits": {"primary": {"used_percent": 7.0, "window_minutes": 300, "resets_at": NOW + 60}, "secondary": {"used_percent": 40.0, "window_minutes": 10080, "resets_at": RESET}}}});
        let words = json!({"timestamp": t(NOW - 8), "type": "response_item", "payload": {"type": "function_call_output", "output": refused(NOW - 8)[1].to_string()}});
        let l = said("codex", &[&[two, words]], NOW);
        assert_eq!(l.iter().map(|l| (l.name.as_str(), l.reached)).collect::<Vec<_>>(), [("5 hours", false), ("week", false)]);
    }

    #[test]
    fn a_plan_is_named_by_the_newest_file_that_names_one() {
        let dir = std::env::temp_dir().join(format!("mallee-plan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let told = |id: &str, plan: Value| json!({"timestamp": t(NOW - 9), "type": "event_msg", "payload": {"type": "token_count", "rate_limits": {"limit_id": id, "plan_type": plan}}}).to_string() + "\n";
        // the newest names none, and another limit's plan isn't codex's own
        let files: Vec<_> = [told("codex", Value::Null) + &told("premium", json!("other")), told("codex", json!("plus")) + &told("codex", json!("pro")), told("codex", json!("free"))]
            .into_iter().enumerate().map(|(i, text)| { let p = dir.join(format!("{i}.jsonl")); std::fs::write(&p, text).unwrap(); (p, NOW - i as i64) }).collect();
        assert_eq!((plan_in(&files).as_deref(), plan_in(&files[..1])), (Some("pro"), None));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_reached_limit_of_codex_stands_until_its_time_or_a_later_reply() {
        let [empty, no] = refused(NOW - 500);
        let file = [counted(NOW - 501, 100.0, RESET), empty, no];
        let reached = |files: &[&[Value]], now| pick(said("codex", files, now), "", "").and_then(|l| l.resets_at);
        assert_eq!(reached(&[&file], NOW), Some(RESET));
        assert_eq!(reached(&[&file], RESET), None, "at its time it is over");
        // more was bought: a reply after it, in this thread or another, with the same reset time
        assert_eq!(reached(&[&[&file[..], &answer(NOW - 400, NOW - 390)].concat()], NOW), None);
        assert_eq!(reached(&[&file, &[&answer(NOW - 499, NOW - 498)[..], &[counted(NOW - 498, 100.0, RESET)]].concat()], NOW), None);
        // a long one asked for before it and ended minutes after, elsewhere, says nothing
        assert_eq!(reached(&[&file, &answer(NOW - 510, NOW - 90)], NOW), Some(RESET));
        // the week began anew before its time
        assert_eq!(reached(&[&file, &[counted(NOW - 10, 1.0, RESET + 90_000)]], NOW), None);
        // a thread new at the limit is told no window: the one others were told holds, and its time
        let new = [said_by(NOW - 101, "user"), refused(NOW - 100)[1].clone()];
        assert_eq!(reached(&[&file, &new], NOW), Some(RESET));
        assert_eq!(said("codex", &[&file, &new], RESET), vec![], "and at that time it is over");
        assert_eq!(reached(&[&file, &new, &answer(NOW - 50, NOW - 40)], NOW), None);
        // left alone since its 5 hours were 30 % full, refused when others had used them up: not its week's 40 %
        let both = |at: i64, short: f64, ends: i64| json!({"timestamp": t(at), "type": "event_msg", "payload": {"type": "token_count", "rate_limits": {"limit_id": "codex",
            "primary": {"used_percent": short, "window_minutes": 300, "resets_at": ends}, "secondary": {"used_percent": 40.0, "window_minutes": 10080, "resets_at": RESET}}}});
        let alone = [both(NOW - 86_000, 30.0, NOW - 70_000), refused(NOW - 100)[1].clone()];
        let l = pick(said("codex", &[&alone, &[both(NOW - 200, 100.0, NOW + 7000)]], NOW), "", "").unwrap();
        assert_eq!((l.name.as_str(), l.resets_at), ("5 hours", Some(NOW + 7000)));
        let l = said("codex", &[&alone], NOW);
        assert!(l.iter().any(|l| l.reached), "it is said");
        assert_eq!(pick(l, "", ""), None);
        // no window told anywhere: it is said, refuses nothing, and is not for good
        let [_, no] = refused(NOW - 500);
        let l = said("codex", &[std::slice::from_ref(&no)], NOW);
        assert_eq!((l.len(), l[0].reached, l[0].resets_at, l[0].used_percent), (1, true, None, None));
        assert_eq!(pick(l, "", ""), None);
        assert_eq!(said("codex", &[std::slice::from_ref(&no), &answer(NOW - 50, NOW - 40)], NOW), vec![]);
        assert_eq!(said("codex", &[&[no]], NOW + 8 * DAY), vec![]);
    }

    #[test]
    fn claude_at_the_limit_of_one_model_goes_on_with_another() {
        const NO: &str = "usage_limit_reached";
        let l = said("claude", &[&[claudes(NOW - 600, "claude-fable-5-2"), claude_no(NOW - 500, "seven_day_overage_included", NO)], &claude_answer(NOW - 20, NOW - 10, "claude-opus-5-6")], NOW);
        assert_eq!(l.iter().map(|l| (l.name.as_str(), l.resets_at, l.models.join(" "))).collect::<Vec<_>>(), [("week", Some(RESET), "claude-fable-5-2".to_string())]);
        assert!(pick(l.clone(), "", "").is_none() && pick(l.clone(), "", "opus").is_none() && pick(l.clone(), "work", "fable").is_none());
        assert!(pick(l, "", "fable").is_some());
        // the whole plan's: every model, till one replies
        let all = [claudes(NOW - 600, "claude-opus-5-6"), claude_no(NOW - 500, "five_hour", NO)];
        assert_eq!(pick(said("claude", &[&all], NOW), "", "opus").map(|l| l.name), Some("5 hours".into()));
        assert_eq!(said("claude", &[&all, &claude_answer(NOW - 20, NOW - 10, "claude-opus-5-6")], NOW), vec![]);
        assert_eq!(said("claude", &[&all, &claude_answer(NOW - 900, NOW - 10, "claude-opus-5-6")], NOW).len(), 1, "asked for before it");
        // a side task's model in the same file is not the one that was refused
        let mut side = claudes(NOW - 550, "claude-haiku-5-5");
        side["isSidechain"] = true.into();
        let l = said("claude", &[&[claudes(NOW - 600, "claude-fable-5-2"), side, claude_no(NOW - 500, "seven_day_overage_included", NO)]], NOW);
        assert_eq!(l[0].models, ["claude-fable-5-2"]);
        // a passing overload, or a model to be paid for
        assert_eq!(said("claude", &[&[claude_no(NOW - 5, "seven_day", "model_requires_usage_credits")]], NOW), vec![]);
    }

    #[test]
    fn a_limit_of_a_makers_plan_holds_for_all_its_models_and_no_others() {
        let go = Limit { models: vec!["opencode-go/".into()], ..Window { minutes: 300, used: Some(100.0), resets_at: Some(NOW + 60) }.limit(NOW, true, vec![], from("codex")) };
        let held = ["opencode-go/sol", "opencode-go/luna", "openai/sol", "opencode/sol", "sol", ""].map(|asks| pick(vec![go.clone()], "", asks).is_some());
        assert_eq!(held, [true, true, false, false, false, false]);
    }

    #[test]
    fn pi_is_at_a_limit_only_where_it_says_until_when_and_for_that_model() {
        let entry = |at: i64, message: Value| json!({"type": "message", "id": "a", "timestamp": t(at), "message": message});
        let asked = |at: i64| entry(at, json!({"role": "user", "content": "Trim the API"}));
        let by = |at: i64, model: &str, stop: &str, why: &str| entry(at, json!({"role": "assistant", "provider": "openai-codex", "model": model, "content": [], "stopReason": stop, "errorMessage": why}));
        const NO: &str = "You have hit your ChatGPT usage limit (plus plan). Try again in ~42 min.";
        let file = [asked(NOW - 70), by(NOW - 60, "sol", "error", NO)];
        let l = said("pi", &[&file], NOW);
        assert_eq!(l.iter().map(|l| (l.name.as_str(), l.reached, l.resets_at, l.models.join(" "), l.from)).collect::<Vec<_>>(), [("plan", true, Some(NOW - 60 + 42 * 60), "openai-codex/sol".to_string(), "pi's session files")]);
        assert!(pick(l.clone(), "", "sol").is_some() && pick(l.clone(), "", "").is_none() && pick(l, "", "luna").is_none());
        let mini = said("pi", &[&[asked(NOW - 70), by(NOW - 60, "gpt-5.4-mini", "error", NO)]], NOW);
        let held = ["openai-codex/gpt-5.4-mini", "gpt-5.4-mini", "openai-codex/gpt-5.4", "gpt-5.4", "openai/gpt-5.4-mini"].map(|asks| pick(mini.clone(), "", asks).is_some());
        assert_eq!(held, [true, true, false, false, false]);
        assert_eq!(said("pi", &[&file], NOW + 42 * 60), vec![], "its time has come");
        // the same model replied, in another thread too; another one's reply says nothing of it
        let reply = |model: &str| [asked(NOW - 30), by(NOW - 20, model, "stop", "")];
        assert_eq!((said("pi", &[&file, &reply("sol")], NOW).len(), said("pi", &[&file, &reply("luna")], NOW).len()), (0, 1));
        // no time, money, a time that can't be one, stopped by the person: no limit
        for (stop, why) in [("error", "You have hit your ChatGPT usage limit."), ("error", "GoUsageLimitError: Monthly usage limit reached"), ("error", "insufficient_quota"),
            ("error", "You have hit your ChatGPT usage limit. Try again in ~99999999999999999 min."), ("aborted", NO)] {
            assert_eq!(said("pi", &[&[asked(NOW - 70), by(NOW - 60, "sol", stop, why)]], NOW), vec![], "{why}");
        }
        // (as whoever has it open is told)
        let mut ctx = crate::Ctx::default();
        let told = [&file[1], &asked(NOW)].map(|e| { crate::pi::line(e, &mut ctx); ctx.refused });
        assert_eq!(told, [Some(NOW - 60), None]);
        // the last turn: refused, till another message, another reply or another failure
        let ended = |lines: &[Value]| { let mut seen = Seen::default(); for e in lines { pi_entry(e, NOW, &mut seen); } seen.ended };
        assert_eq!(ended(&file), Some(NOW));
        for next in [asked(NOW), by(NOW, "luna", "stop", ""), by(NOW, "sol", "error", "terminated")] { assert_eq!(ended(&[&file[..], &[next.clone()]].concat()), None, "{next}"); }
    }

    #[test]
    fn a_follower_says_that_the_last_turn_was_refused_until_the_next_begins() {
        use std::io::Write;
        for (agent, no, next) in [
            ("codex", refused(NOW)[1].clone(), json!({"type": "event_msg", "payload": {"type": "task_started"}})),
            ("claude", claude_no(NOW, "seven_day", "usage_limit_reached"), json!({"type": "user", "message": {"content": "Trim the API"}})),
        ] {
            let file = std::env::temp_dir().join(format!("mallee-refused-{agent}-{}.jsonl", std::process::id()));
            let mut out = std::fs::File::create(&file).unwrap();
            let mut f = crate::Follower::new(crate::Conversation { agent, file: file.clone(), ..Default::default() });
            let said = [&next, &no, &next].map(|l| { writeln!(out, "{l}").unwrap(); f.changes(); f.refused() });
            std::fs::remove_file(file).unwrap();
            assert_eq!(said, [None, Some(NOW), None], "{agent}");
        }
    }

    #[test]
    fn a_kept_limit_comes_back_whole_and_names_no_account_and_no_folder() {
        let dir = std::env::temp_dir().join(format!("mallee-kept-limits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, homes) = (dir.join("limits-codex.json"), [(String::new(), PathBuf::from("/src/usual")), ("bakery".to_string(), PathBuf::from("/src/second"))]);
        let mut l = Window { minutes: 10080, used: Some(92.5), resets_at: Some(NOW + 9) }.limit(NOW, true, vec!["luna".into()], from("codex"));
        l.account = "bakery".into();
        keep_limits(&file, NOW, std::slice::from_ref(&l), &homes).unwrap();
        let (text, back, other) = (std::fs::read_to_string(&file).unwrap(), kept_limits(&file, "codex", &homes), kept_limits(&file, "codex", &homes[..1]));
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!((back, other), (Some((NOW, vec![l])), None));
        assert!(!text.contains("bakery") && !text.contains("src"), "{text}");
    }

    #[test]
    fn only_a_message_or_a_reply_ends_a_claudes_limit() {
        let refused = json!({"type": "assistant", "isApiErrorMessage": true, "apiError": "usage_limit_reached", "message": {"model": "<synthetic>", "content": []}});
        let user = |text: &str| json!({"type": "user", "message": {"role": "user", "content": text}});
        let at = claude_ended(&refused, 7, None);
        assert_eq!(at, Some(7));
        for own in [json!({"type": "user", "isMeta": true, "message": {"content": "<local-command-caveat>The command below was run</local-command-caveat>"}}),
            user("<command-name>/model</command-name>\n<command-message>model</command-message>\n<command-args>opus</command-args>"),
            user("<local-command-stdout>Set model to Opus</local-command-stdout>"),
            json!({"type": "assistant", "message": {"model": "<synthetic>", "content": [{"type": "text", "text": "No response requested."}]}}),
            json!({"type": "system", "subtype": "turn_duration"})] { assert_eq!(claude_ended(&own, 9, at), at, "{own}"); }
        for work in [user("Go on"), json!({"type": "assistant", "message": {"model": "claude-opus-5-6", "content": []}})] { assert_eq!(claude_ended(&work, 9, at), None, "{work}"); }
    }

    #[test]
    fn a_refused_conversation_waits_for_the_limit_of_its_own_account() {
        let home = std::env::temp_dir().join(format!("mallee-accounts-{}", std::process::id()));
        let homes = [("", "usual"), ("work", "work")].map(|(a, d)| (a.to_string(), home.join(d)));
        let write = |i: usize, lines: &[Value]| {
            let dir = homes[i].1.join("sessions/2026/12/23");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("rollout-2026-12-23T03-04-05-c1.jsonl"), lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        };
        let now = now();
        write(0, &[counted(now - 50, 20.0, now + 9000)]);
        write(1, &[counted(now - 50, 100.0, now + 9000), refused(now - 49)[1].clone()]);
        let all = limits_in("codex", &homes, now);
        let later = limits_in("codex", &homes, now + 9000 + SAME);
        std::fs::remove_dir_all(home).unwrap();
        assert_eq!(all.iter().map(|l| (l.account.as_str(), l.reached)).collect::<Vec<_>>(), [("", false), ("work", true)]);
        assert!(pick(all.clone(), "", "").is_none() && pick(all.clone(), "work", "").is_some());
        let last = Refusal { at: now - 49, window: Window { minutes: 0, used: None, resets_at: None }, models: vec![] };
        assert_eq!(still(&last, all.iter().filter(|l| l.account == "work").cloned()), Refused::Until(all[1].clone()));
        assert_eq!(still(&last, later.into_iter()), Refused::Over);
    }

    #[test]
    fn a_look_from_before_a_refusal_is_not_used_after_it() {
        let dir = std::env::temp_dir().join(format!("mallee-look-{}", std::process::id()));
        let (file, homes, now) = (dir.join("limits-codex.json"), [(String::new(), dir.join("usual"))], now());
        std::fs::create_dir_all(homes[0].1.join("sessions")).unwrap();
        // looked a minute ago: nothing was reached. Then a thread was refused
        keep_limits(&file, now - 60, &[], &homes).unwrap();
        let said: String = [counted(now - 50, 100.0, now + 9000), refused(now - 49)[1].clone()].iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(homes[0].1.join("sessions/rollout-c1.jsonl"), said).unwrap();
        let look = |since| kept_or_looked(&file, "codex", &homes, now, since, 300);
        let before = look(0);
        let after = look(now - 49);
        let again = look(now - 49);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(before, (now - 60, vec![]), "whoever knows of no refusal takes the kept look");
        assert!(after.0 == now && after.1.iter().any(|l| l.reached), "{after:?}");
        assert_eq!(again, after, "and that one is kept in its place");
    }

    #[test]
    fn a_limit_says_what_is_known_and_leaves_out_the_rest() {
        let l = Window { minutes: 10080, used: None, resets_at: None }.limit(0, true, vec![], "codex's session files");
        assert_eq!(serde_json::to_value(l).unwrap(), json!({"name": "week", "reached": true, "from": "codex's session files", "as_of": "1970-01-01T00:00:00Z"}));
    }
}
