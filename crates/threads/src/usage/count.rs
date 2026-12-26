//! What was used: every reply once, from what each agent writes itself. Kept beside the threads, a month of it, so that only
//! what is new is read: of a reply its number, time, thread, model and tokens, and no word of what was said.

use super::prices::{Own, prices};
use super::{Limit, limits, time};
use crate::{Value, clock_day, mtime_ms, offset, rfc3339, seconds};
use memchr::{memchr, memmem, memrchr};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};

const DAY: i64 = 86400;
/// How many days are kept and can be asked for.
pub const DAYS: u32 = 31;
const CHUNK: usize = 4 << 20;
/// A reply's lines are written within this of each other: a day is summed up when so much of the next has been looked into.
const REPLY: i64 = 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By { Agent, Project, Model, Day, Thread }

/// What a row or a line calls the requests whose model is "".
pub const NO_MODEL: &str = "requests that name no model";

fn without(no_price_for: &[String], no_model: u64) -> Option<String> {
    let all: Vec<&str> = no_price_for.iter().map(String::as_str).chain((no_model > 0).then_some(NO_MODEL)).collect();
    (!all.is_empty()).then(|| format!("Without {}: no price known.", all.join(", ")))
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Answer {
    #[serde(serialize_with = "time")]
    pub as_of: i64,
    pub days: u32,
    pub by: Vec<By>,
    /// how many of these days are whole, today the first of them, while a count still runs; None: all
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counted: Option<u32>,
    pub agents: Vec<Agent>,
    /// what all of it would cost by the makers' public API prices, in dollars; never what was spent. None: no price known
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_api_rates: Option<f64>,
    /// the models that sum is without, by their ids
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub no_price_for: Vec<String>,
    /// how many requests it is without because they name no model (pi and opencode, summing up what was said)
    #[serde(skip_serializing_if = "is_zero")]
    pub no_model: u64,
    /// those two as the line under the sum, the same on every page; None: it is without nothing
    #[serde(skip_serializing_if = "Option::is_none")]
    pub without: Option<String>,
    /// the day those prices were read
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prices_of: Option<String>,
    /// that a price of the person's own is in the sum, and for which models, ready to show
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own_prices: Option<String>,
    /// what of their own prices and plans can't be read, ready to show
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own_wrong: Option<String>,
    /// the sum of 30 whole days beside what the person says a month of the agent's plan costs them
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plan_times: Vec<PlanTimes>,
    /// what agents say it cost themselves, one for each that does
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub own_cost: Vec<Cost>,
    pub used: Vec<Used>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_counted: Vec<NotCounted>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Agent {
    pub name: String,
    /// its plan's name, by account; none: it gives none
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plans: Vec<super::Plan>,
    pub limits: Vec<Limit>,
    /// why none is known, where none is, ready to show; that is never 0
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits_why: Option<String>,
    /// that it was asked last and didn't tell, and when, ready to show: beside its limits, which are from before then
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_failed: Option<String>,
}

/// Replies with a usable measurement for each field. Compare with Used::replies.
/// A reported zero counts. Providers whose presence is not tracked contribute no coverage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Coverage {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
}

/// What was used by one agent, project, model, day or thread: only what the rows are by is named.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Used {
    pub coverage: Coverage,
    pub covered_input: u64,
    pub covered_reads: u64,
    pub covered_replies: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// the day here, not in UTC
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// how many threads it started are counted in it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subs: Option<u64>,
    pub input: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub cache_read: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub cache_write: u64,
    pub output: u64,
    pub replies: u64,
    /// as in `Answer`; None: no price known for any of it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_api_rates: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub no_price_for: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub no_model: u64,
    /// None: the agent gives none
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<Cost>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

fn is_zero(n: &u64) -> bool { *n == 0 }

/// `times`: "about 1.5", before an "x".
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlanTimes { pub agent: String, pub times: String }

/// None of an agent whose plan has no price from the person, or that has no sum.
fn plan_times(own: &Own, rates: &BTreeMap<String, f64>) -> Vec<PlanTimes> {
    crate::AGENTS.iter().filter_map(|a| {
        let times = rates.get(*a)? / own.plans.get(*a).filter(|usd| **usd > 0.0)?;
        let times = if times < 0.1 { "less than 0.1".into() } else if times >= 9.95 { format!("about {times:.0}") } else { format!("about {}", format!("{times:.1}").trim_end_matches(".0")) };
        Some(PlanTimes { agent: a.to_string(), times })
    }).collect()
}

/// `replies`: how many of the row's said what they cost.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cost { pub usd: f64, pub from: String, pub replies: u64 }

#[derive(Clone, Debug, PartialEq, Serialize)]
/// `machine`: another computer, or the agent whose files here couldn't be read.
pub struct NotCounted { pub machine: String, pub why: String }

/// A reply, kept one by one: what it would cost goes by how long each request was, and is worked out when it is shown.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Line", into = "Line")]
pub(crate) struct Reply {
    /// its id, hashed: the same in every file it stands in
    pub id: u64,
    pub at: i64,
    /// hashed too
    pub thread: u64,
    pub model: String,
    /// not from the cache
    pub input: u64,
    pub cache_read: u64,
    /// into the cache, all of it where the agent tells no kinds apart
    pub write_short: u64,
    /// into the cache for longer (claude: an hour)
    pub write_long: u64,
    /// with what it thought
    pub output: u64,
    /// what the agent itself says it cost
    pub usd: Option<f64>,
    /// asked for at a higher speed, which costs more
    pub fast: bool,
    /// how many requests this is the sum of, where the agent tells only that; 0: one
    pub calls: u64,
    pub(super) coverage: Coverage,
}

/// `Reply` as it is written, a line each.
type Line = (u64, i64, u64, String, u64, u64, u64, u64, u64, Option<f64>, bool, u64, Coverage);

impl From<Line> for Reply {
    fn from((id, at, thread, model, input, cache_read, write_short, write_long, output, usd, fast, calls, coverage): Line) -> Self {
        Self { id, at, thread, model, input, cache_read, write_short, write_long, output, usd, fast, calls, coverage }
    }
}

impl From<Reply> for Line {
    fn from(r: Reply) -> Self { (r.id, r.at, r.thread, r.model, r.input, r.cache_read, r.write_short, r.write_long, r.output, r.usd, r.fast, r.calls, r.coverage) }
}

impl Answer {
    pub fn cache_summary(&self) -> String {
        let (mut reads, mut input, mut covered, mut replies) = (0u64, 0u64, 0u64, 0u64);
        for row in &self.used {
            reads += row.covered_reads;
            input += row.covered_input;
            covered += row.covered_replies;
            replies += row.replies;
        }
        let share = if input == 0 { "—".into() } else { format!("{:.1}%", 100.0 * reads as f64 / input as f64) };
        format!("{share} input tokens served from cache · {covered}/{replies} replies")
    }
}

impl Reply {
    /// All it was given.
    pub fn given(&self) -> u64 { self.input + self.cache_read + self.write_short + self.write_long }

    /// The same one, read again or in another file: its largest count, its first time, and the thread that began first.
    fn merge(&mut self, r: Reply, began: impl Fn(u64) -> (i64, i64, String)) {
        let at = self.at.min(r.at);
        let thread = if r.thread != self.thread && began(r.thread) < began(self.thread) { r.thread } else { self.thread };
        if (r.output, r.given()) > (self.output, self.given()) { *self = r; }
        (self.at, self.thread) = (at, thread);
    }
}

/// A reply still being written can appear several times with increasing counts.
fn keep_largest(replies: &mut HashMap<u64, Reply>, r: Reply) {
    match replies.entry(r.id) {
        std::collections::hash_map::Entry::Vacant(v) => { v.insert(r); }
        std::collections::hash_map::Entry::Occupied(mut o) => o.get_mut().merge(r, |_| Default::default()),
    }
}

/// How far a file was read, and whose it is.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct File {
    agent: String,
    read: u64,
    /// when it was last written to, as it was read
    written: i64,
    thread: String,
    /// the thread that started it
    parent: String,
    cwd: String,
    /// when its first entry was written, and the file made: a fork begins with the entries of the one before it
    began: (i64, i64),
    /// what codex said of its thread by then: the model, all its tokens, and whether it names its replies
    model: String,
    total: u64,
    names: bool,
    #[serde(skip)]
    speed: Option<Speed>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed { Fast, Standard }

#[derive(Default, Debug, PartialEq)]
pub struct ThreadUsage {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub tokens: Option<u64>,
    pub since: Option<u64>,
    pub speed: Option<Speed>,
}

/// Count this transcript alone, without folding helpers into their parent or scanning unrelated projects.
pub fn thread_usage(c: &crate::Conversation, since: i64) -> ThreadUsage {
    let path = if c.agent == "grok" { crate::grok::host_session(&c.id).join("usage.json") } else { c.file.clone() };
    let source = Source { agent: c.agent, written: c.active, path };
    let mut file = File { agent: c.agent.into(), ..Default::default() };
    let mut replies = HashMap::<u64, Reply>::new();
    if read_on(&source, &mut file, &mut |batch, _| {
        for r in batch { keep_largest(&mut replies, r); }
        Ok(())
    }).is_err() { return ThreadUsage::default(); }
    let mut usage = ThreadUsage { speed: file.speed, ..Default::default() };
    for r in replies.into_values() {
        let tokens = r.given() + r.output;
        *usage.input.get_or_insert(0) += r.given();
        *usage.output.get_or_insert(0) += r.output;
        *usage.tokens.get_or_insert(0) += tokens;
        *usage.since.get_or_insert(0) += if r.at >= since { tokens } else { 0 };
    }
    usage
}

type Files = BTreeMap<String, File>;

/// FNV-1a: the same in every version of mallee, which std's isn't.
pub(super) fn hash(s: &str) -> u64 { s.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3)) }

/// Where the count is kept: a cache, it can be made again.
pub(super) fn kept() -> PathBuf { crate::kept_file().with_file_name("usage-3") }

/// Its folder is nobody else's to look into.
pub(super) fn folder(dir: &Path) -> std::io::Result<()> {
    let mut make = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.recursive(true).create(dir)
}

type Job = Box<dyn FnOnce() + Send>;

thread_local! { static ASKS: std::cell::RefCell<Option<Sender<Job>>> = const { std::cell::RefCell::new(None) }; }

/// Does this on a thread of its own that gives way to all others, for one that did can't take that back. Whoever waits for it
/// here does what must not give way (`ordinarily`).
fn aside<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    let (asks, asked) = channel::<Job>();
    std::thread::scope(|s| {
        let works = s.spawn(move || { ASKS.set(Some(asks)); gives_way(); work() });
        for job in asked { job(); }
        works.join()
    }).unwrap_or_else(|e| std::panic::resume_unwind(e))
}

/// Starts a program for a thread that gave way: opencode leaves a server running, which would stay slow for good, and the
/// person's own opencode talks to it.
fn ordinarily<T: Send + 'static>(ask: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    let Some(asks) = ASKS.with_borrow(Clone::clone) else { return ask() };
    let (gives, given) = channel();
    asks.send(Box::new(move || { let _ = gives.send(ask()); })).ok()?;
    given.recv().ok()?
}

/// How far a count that runs in this process is: (days counted, of how many).
pub fn counting() -> Option<(u32, u32)> {
    let n = PROGRESS.load(Relaxed);
    (n > 0).then_some(((n >> 32) as u32, n as u32))
}
static PROGRESS: AtomicU64 = AtomicU64::new(0);

/// What was used in the last `days` days, today among them, a row for each of `by`; what is new is read first, the newest
/// days before the others, one file at a time. The first time takes a while: `counting` says how far it is, and `so_far` gives
/// what there is of it.
pub fn answer(days: u32, by: &[By], own: &Own) -> std::io::Result<Answer> {
    let now = super::now();
    let days = days.clamp(1, DAYS);
    let offset = offsets(now - i64::from(DAYS + 1) * DAY, now, offset);
    // (asked before it gives way: opencode is started for its list, and a window that wants that too waits for it)
    let sources = sources(now);
    aside(|| count(&kept(), sources, days, now, &offset))?;
    told(days, by, own, now, now, &offset, None)
}

/// What is kept already, without counting: today and the last days are whole long before 30 are. `counted` says how many are, by
/// the last count that ended and the one that runs in this process; 0: none. `as_of` is when they were counted.
pub fn so_far(days: u32, by: &[By], own: &Own) -> std::io::Result<Answer> {
    let now = super::now();
    let days = days.clamp(1, DAYS);
    let offset = offsets(now - i64::from(DAYS + 1) * DAY, now, offset);
    // (asked before what is kept is read: more may be in by then, never less)
    let (counted, as_of) = whole(ended(&kept()).as_ref(), counting().map_or(0, |c| c.0), days, now, &offset);
    told(days, by, own, now, as_of, &offset, counted)
}

/// From when on everything is kept, and as of when: what the last count that ended left. And how many files of each agent it
/// couldn't read.
type Ended = (i64, i64, BTreeMap<String, u32>);

fn ended(dir: &Path) -> Option<Ended> { serde_json::from_slice(&std::fs::read(dir.join("counted.json")).ok()?).ok() }

/// How many of these days are whole (None: all), and as of when. `done`: by the count that runs.
fn whole(ended: Option<&Ended>, done: u32, days: u32, now: i64, offset: &impl Fn(i64) -> i64) -> (Option<u32>, i64) {
    // (one that ended before these days began has nothing of them, and still says when anything was last counted)
    let last = ended.map_or(now, |e| e.1);
    let (before, at) = ended.filter(|e| e.1 >= starts(days, now, offset)).map_or((0, last), |(since, at, _)| ((clock_day(now, offset) - clock_day(*since, offset) + 1).clamp(0, i64::from(days)) as u32, *at));
    let counted = done.max(before);
    ((counted < days).then_some(counted), if done > before { now } else { at })
}

/// Give interactive work priority over the counter.
fn gives_way() {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" { fn setpriority(which: std::ffi::c_int, who: std::ffi::c_uint, to: std::ffi::c_int) -> std::ffi::c_int; }
        // SAFETY: only the calling thread. A refusal leaves its priority unchanged.
        unsafe { setpriority(0, 0, 19); }
    }
    #[cfg(target_os = "macos")]
    {
        // PRIO_DARWIN_BG can stall even a tiny cache write while a window is polling.
        // Utility keeps the counter below interactive work. read_on also paces each chunk.
        const QOS_CLASS_UTILITY: std::ffi::c_uint = 0x11;
        unsafe extern "C" { fn pthread_set_qos_class_self_np(class: std::ffi::c_uint, relative: std::ffi::c_int) -> std::ffi::c_int; }
        // SAFETY: the SDK's utility class and a valid relative priority for this worker only.
        unsafe { pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0); }
    }
}

fn told(days: u32, by: &[By], own: &Own, now: i64, as_of: i64, offset: &impl Fn(i64) -> i64, counted: Option<u32>) -> std::io::Result<Answer> {
    let Sum { files, used, own_cost, rates, own_priced } = sum(&kept(), days, by, own, now, offset)?;
    let there: HashSet<&str> = files.values().map(|f| f.agent.as_str()).collect();
    let agents = crate::AGENTS.iter().filter_map(|a| {
        let mut limits = limits(a);
        // (what was asked is only shown: `limits` is what refuses)
        let asked = super::asked::shown(a, offset);
        if limits.is_empty() && !asked.as_ref().is_some_and(|s| s.asked) && !there.contains(a) { return None; }
        let (why, ask_failed) = match asked {
            Some(s) => { limits.extend(s.limits); (s.why, s.failed) }
            // (they say it with a reply, or when one is reached; pi says none)
            None => (limits.is_empty().then(|| if *a == "pi" { "doesn't say" } else { "not known yet" }.into()), None),
        };
        Some(Agent { name: a.to_string(), plans: super::plans(a), limits_why: why, ask_failed, limits })
    }).collect();
    let not_counted = ended(&kept()).into_iter().flat_map(|e| e.2).map(|(machine, n)| {
        NotCounted { machine, why: if n == 1 { "one of its files can't be read".into() } else { format!("{n} of its files can't be read") } }
    }).collect();
    let ids: BTreeSet<&String> = used.iter().flat_map(|u| &u.no_price_for).collect();
    let no_price_for: Vec<String> = ids.into_iter().cloned().collect();
    let at_api_rates = used.iter().filter_map(|u| u.at_api_rates).reduce(|a, b| a + b);
    let no_model = used.iter().map(|u| u.no_model).sum();
    let without = without(&no_price_for, no_model);
    let own_prices = (!own_priced.is_empty()).then(|| format!("Your own price for {}.", own_priced.into_iter().collect::<Vec<_>>().join(", ")));
    // (a plan's price is a month's)
    let plan_times = if days == 30 && counted.is_none() { plan_times(own, &rates) } else { vec![] };
    Ok(Answer { own_prices, own_wrong: own.wrong.clone(), plan_times, as_of, days, by: by.to_vec(), counted, agents, at_api_rates, no_price_for, no_model, without, prices_of: prices().read_on().map(Into::into), own_cost, used, not_counted })
}

/// The offset of each time from `from` to `to`, asked for as few times as can be: clocks change once in a month at most.
fn offsets(from: i64, to: i64, ask: impl Fn(i64) -> i64) -> impl Fn(i64) -> i64 {
    let (first, last) = (ask(from), ask(to));
    let (mut a, mut b) = (from, to);
    while first != last && b - a > 1 {
        let mid = a + (b - a) / 2;
        if ask(mid) == first { a = mid } else { b = mid }
    }
    move |at| if at < b { first } else { last }
}

/// When the first of the last `days` days began here.
fn starts(days: u32, now: i64, offset: &impl Fn(i64) -> i64) -> i64 {
    let midnight = (clock_day(now, offset) - i64::from(days) + 1) * DAY;
    midnight - offset(midnight - offset(now))
}

/// A file to count, when it was last written, and how it is read.
struct Source { agent: &'static str, path: PathBuf, written: i64 }

/// Everything written in the time that is kept.
fn sources(now: i64) -> Vec<Source> {
    let since = now - i64::from(DAYS) * DAY;
    let mut out = vec![];
    let mut add = |agent: &'static str, files: Vec<(PathBuf, i64)>| out.extend(files.into_iter().map(|(path, written)| Source { agent, path, written }));
    for (agent, folder) in [("claude", "projects"), ("codex", "sessions"), ("pi", "sessions")] {
        for (_, home) in crate::homes(agent) { add(agent, super::files(&home.join(folder), since)); }
    }
    add("agy", crate::agy::transcripts().into_iter().map(|p| (p.clone(), written(&p))).filter(|f| f.1 > since).collect());
    add("grok", crate::grok::counts().into_iter().map(|p| (p.clone(), written(&p))).filter(|f| f.1 > since).collect());
    // (no file: its own program is asked for each session)
    add("opencode", crate::opencode::counted().into_iter().map(|s| (PathBuf::from(s.id), s.active)).filter(|f| f.1 > since).collect());
    out
}

fn written(path: &Path) -> i64 { (mtime_ms(path) / 1000) as i64 }

/// Reads what is new of those written to in these days, the last written first, and keeps it. One mallee at a time: another
/// that wants the same waits, and finds it done.
fn count(dir: &Path, mut sources: Vec<Source>, days: u32, now: i64, offset: &impl Fn(i64) -> i64) -> std::io::Result<()> {
    struct Done;
    impl Drop for Done { fn drop(&mut self) { PROGRESS.store(0, Relaxed); } }
    folder(dir)?;
    // (waiting for another that counts is counting too)
    let _ = PROGRESS.compare_exchange(0, u64::from(days), Relaxed, Relaxed);
    let _done = Done;
    let lock = private(std::fs::OpenOptions::new().create(true).write(true).truncate(false)).open(dir.join("lock"))?;
    lock.lock()?;
    let mut files = files_kept(dir);
    let start = starts(days, now, offset);
    // what an earlier count left holds on where this one joins it
    // (one of the page's longest time begins anew: it has looked at everything itself)
    let (since, before) = ended(dir).filter(|e| days < 30 && e.1 >= start && e.0 < start).map_or((start, BTreeMap::new()), |e| (e.0, e.2));
    let mut unread: BTreeMap<String, u32> = BTreeMap::new();
    sources.retain(|s| s.written >= start);
    sources.sort_by_key(|s| std::cmp::Reverse(s.written));
    let today = clock_day(now, offset);
    let mut saved = std::time::Instant::now();
    for s in sources {
        let passed = (today - clock_day(s.written, offset)).clamp(0, i64::from(days)) as u64;
        PROGRESS.store(passed << 32 | u64::from(days), Relaxed);
        let key = s.path.to_string_lossy().into_owned();
        let mut file = files.remove(&key).unwrap_or_default();
        file.agent = s.agent.into();
        let mut kept = true;
        let read = read_on(&s, &mut file, &mut |new, file| {
            kept = false;
            keep(dir, s.agent, new, now)?;
            files.insert(key.clone(), file.clone());
            if saved.elapsed().as_secs() >= 2 {
                save(dir, &files)?;
                saved = std::time::Instant::now();
            }
            kept = true;
            Ok(())
        });
        // one that can't be read is tried again the next time, what was kept of it stays; but nothing kept is no count
        if let Err(e) = read {
            if !kept { return Err(e); }
            // (gone since it was listed: nothing to say)
            if e.kind() != std::io::ErrorKind::NotFound { *unread.entry(s.agent.into()).or_default() += 1; }
        }
        files.insert(key, file);
    }
    // what is older than a month is let go of
    files.retain(|_, f| f.written > now - i64::from(DAYS + 1) * DAY);
    for e in std::fs::read_dir(dir)?.flatten() {
        if day_kept(&e.path()).is_some_and(|(_, day)| day < now.div_euclid(DAY) - i64::from(DAYS) - 1) { let _ = std::fs::remove_file(e.path()); }
    }
    save(dir, &files)?;
    // (this one didn't look at all that an earlier one couldn't read)
    for (agent, n) in before { let now = unread.entry(agent).or_default(); *now = n.max(*now); }
    crate::save_cache(&dir.join("counted.json"), &(since, now, unread))
}

fn private(o: &mut std::fs::OpenOptions) -> &mut std::fs::OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(o, 0o600);
    o
}

fn save(dir: &Path, files: &Files) -> std::io::Result<()> { crate::save_cache(&dir.join("files.json"), files) }

fn files_kept(dir: &Path) -> Files {
    std::fs::read(dir.join("files.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// "claude-20444.jsonl": the replies of one agent in one day, in UTC, counted from 1970.
fn day_kept(path: &Path) -> Option<(String, i64)> {
    let (agent, day) = path.file_name()?.to_str()?.strip_suffix(".jsonl")?.rsplit_once('-')?;
    Some((agent.into(), day.parse().ok()?))
}

/// Adds these at the end of their days. They are kept before the place they were read up to is: ended in between, mallee
/// reads them again, and the same reply twice is one.
fn keep(dir: &Path, agent: &str, new: Vec<Reply>, now: i64) -> std::io::Result<()> {
    let mut days: BTreeMap<i64, Vec<u8>> = BTreeMap::new();
    // (by its own time: an old one that comes again in a fork is not new)
    for r in new.into_iter().filter(|r| (r.given() + r.output > 0 || r.coverage != Coverage::default()) && r.at > now - i64::from(DAYS + 1) * DAY) {
        let lines = days.entry(r.at.div_euclid(DAY)).or_default();
        serde_json::to_writer(&mut *lines, &r)?;
        lines.push(b'\n');
    }
    for (day, mut lines) in days {
        let mut f = private(std::fs::OpenOptions::new().create(true).read(true).append(true)).open(dir.join(format!("{agent}-{day}.jsonl")))?;
        // half a line, left by one that was ended while it wrote
        let mut last = *b"\n";
        if f.metadata()?.len() > 0 { f.seek(SeekFrom::End(-1))?; f.read_exact(&mut last)?; }
        if last != *b"\n" { lines.insert(0, b'\n'); }
        f.write_all(&lines)?;
    }
    Ok(())
}

/// Gives each reply kept since the day before `start` once, by its agent and id. One day is held at a time: a month of them
/// would be hundreds of thousands.
// ponytail: of a reply found again in a later day (a copy that gave it a new time) only the first counts, though it be the
// smaller; and asked for that later day alone, it counts there
fn each(dir: &Path, files: &Files, start: i64, mut give: impl FnMut(&str, Reply)) -> std::io::Result<()> {
    let began: HashMap<u64, (i64, i64, String)> = files.values().map(|f| (hash(&f.thread), (f.began.0, f.began.1, f.thread.clone()))).collect();
    let began = |t: u64| began.get(&t).cloned().unwrap_or((i64::MAX, 0, String::new()));
    let mut agents: BTreeMap<String, Vec<(i64, PathBuf)>> = BTreeMap::new();
    for e in std::fs::read_dir(dir)?.flatten() {
        if let Some((agent, day)) = day_kept(&e.path()).filter(|(_, day)| *day >= start.div_euclid(DAY) - 1) { agents.entry(agent).or_default().push((day, e.path())); }
    }
    for (agent, mut days) in agents {
        days.sort();
        let (mut held, mut given): (HashMap<u64, Reply>, HashSet<u64>) = Default::default();
        for (day, path) in days {
            for r in std::fs::read(&path)?.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice::<Reply>(l).ok()) {
                if given.contains(&r.id) { continue; }
                match held.entry(r.id) {
                    std::collections::hash_map::Entry::Vacant(v) => { v.insert(r); }
                    std::collections::hash_map::Entry::Occupied(mut o) => o.get_mut().merge(r, began),
                }
            }
            for (id, r) in held.extract_if(|_, r| r.at < (day + 1) * DAY - REPLY) {
                given.insert(id);
                give(&agent, r);
            }
        }
        for r in held.into_values() { give(&agent, r); }
    }
    Ok(())
}

/// `rates`: what each agent's would cost by the prices known. `own_priced`: the person's own names of the models they gave a price for.
#[derive(Default)]
struct Sum { files: Files, used: Vec<Used>, own_cost: Vec<Cost>, rates: BTreeMap<String, f64>, own_priced: BTreeSet<String> }

/// Visit counted replies before folding child threads into their parent.
pub fn visit_replies(days: u32, now: i64, mut visit: impl FnMut(&str, &str, i64, u64)) -> std::io::Result<()> {
    let dir = kept();
    if !dir.exists() { return Ok(()); }
    let files = files_kept(&dir);
    let threads: HashMap<_, _> = files.values().map(|f| ((f.agent.as_str(), hash(&f.thread)), f.thread.as_str())).collect();
    let offset = offsets(now - i64::from(DAYS + 1) * DAY, now, offset);
    let start = starts(days.clamp(1, DAYS), now, &offset);
    each(&dir, &files, start, |agent, r| {
        if r.at >= start {
            let thread = threads.get(&(agent, r.thread)).copied().unwrap_or_default();
            visit(agent, thread, r.at, r.given() + r.output);
        }
    })
}

/// The files, and what was used, by what is kept. Nothing kept yet: none.
fn sum(dir: &Path, days: u32, by: &[By], prices_own: &Own, now: i64, offset: &impl Fn(i64) -> i64) -> std::io::Result<Sum> {
    if !dir.exists() { return Ok(Default::default()); }
    let files = files_kept(dir);
    let threads: HashMap<u64, (&String, &File)> = files.iter().map(|(path, f)| (hash(&f.thread), (path, f))).collect();
    // the thread that started the one that started it: a thread's own tokens are its subs' too
    let top = |thread: u64| {
        let (mut top, mut name) = (thread, threads.get(&thread).map_or("", |t| t.1.thread.as_str()));
        for _ in 0..32 {
            match threads.get(&top) { Some((_, f)) if !f.parent.is_empty() => (top, name) = (hash(&f.parent), f.parent.as_str()), _ => break }
        }
        (top, name)
    };
    let has = |b: By| by.contains(&b);
    let mut projects: HashMap<&str, Option<String>> = HashMap::new();
    // what a row is by; the row, the threads started from its own, and its agents
    type Rows = HashMap<Vec<Option<String>>, (Used, HashSet<u64>, BTreeSet<String>)>;
    let mut rows: Rows = HashMap::new();
    let mut own: BTreeMap<String, Cost> = BTreeMap::new();
    let mut rates: BTreeMap<String, f64> = BTreeMap::new();
    let mut own_priced: BTreeSet<String> = BTreeSet::new();
    let first = clock_day(now, offset) - i64::from(days) + 1;
    each(dir, &files, starts(days, now, offset), |agent, r| {
        let day = clock_day(r.at, offset);
        if day < first { return; }
        let (top, name) = top(r.thread);
        // (the one that started it may not have been written to in all this time)
        let of = threads.get(&top).or_else(|| threads.get(&r.thread));
        let project = of.filter(|_| has(By::Project)).and_then(|(_, f)| projects.entry(&f.cwd).or_insert_with(|| project(&f.cwd)).clone());
        let key = vec![
            has(By::Agent).then(|| agent.to_string()), project, has(By::Model).then(|| r.model.clone()).filter(|m| !m.is_empty()),
            has(By::Day).then(|| rfc3339(day * DAY)[..10].to_string()), has(By::Thread).then(|| name.to_string()).filter(|n| !n.is_empty()),
        ];
        let (row, subs, agents) = rows.entry(key).or_insert_with_key(|k| {
            let title = of.filter(|_| has(By::Thread)).and_then(|(path, _)| crate::kept_before(path)).and_then(|(_, h)| h).map(|h| h.0).filter(|t| !t.is_empty());
            (Used { agent: k[0].clone(), project: k[1].clone(), model: k[2].clone(), day: k[3].clone(), thread: k[4].clone(), title, ..Default::default() }, HashSet::new(), BTreeSet::new())
        });
        (row.input, row.cache_read, row.cache_write, row.output, row.replies) = (row.input + r.input, row.cache_read + r.cache_read, row.cache_write + r.write_short + r.write_long, row.output + r.output, row.replies + 1);
        row.coverage.input += r.coverage.input;
        row.coverage.cache_read += r.coverage.cache_read;
        row.coverage.cache_write += r.coverage.cache_write;
        row.coverage.output += r.coverage.output;
        // Codex reports total input including reads. Claude reports three disjoint counters.
        if r.coverage.input == 1 && r.coverage.cache_read == 1 && (agent == "codex" || r.coverage.cache_write == 1) {
            row.covered_input += r.given();
            row.covered_reads += r.cache_read;
            row.covered_replies += 1;
        }
        let theirs = prices_own.usd(&r);
        if let Some((_, model)) = theirs && !own_priced.contains(model) { own_priced.insert(model.to_string()); }
        match theirs.map(|t| t.0).or_else(|| prices().usd(&r)) {
            Some(usd) => {
                *row.at_api_rates.get_or_insert_default() += usd;
                *rates.entry(agent.to_string()).or_default() += usd;
            }
            None if r.model.is_empty() => row.no_model += r.calls.max(1),
            None => if !row.no_price_for.contains(&r.model) { row.no_price_for.push(r.model.clone()) },
        }
        if let Some(usd) = r.usd {
            let c = own.entry(agent.to_string()).or_insert_with(|| Cost { usd: 0.0, from: agent.to_string(), replies: 0 });
            (c.usd, c.replies) = (c.usd + usd, c.replies + 1);
            let c = row.cost.get_or_insert_with(|| Cost { usd: 0.0, from: agent.to_string(), replies: 0 });
            (c.usd, c.replies) = (c.usd + usd, c.replies + 1);
            if !c.from.split(", ").any(|a| a == agent) { c.from = format!("{}, {agent}", c.from); }
        }
        if top != r.thread { subs.insert(r.thread); }
        if !agents.contains(agent) { agents.insert(agent.to_string()); }
    })?;
    let mut out: Vec<Used> = rows.into_values().map(|(mut row, subs, agents)| {
        if has(By::Thread) && !subs.is_empty() { row.subs = Some(subs.len() as u64); }
        if let (1, Some(agent)) = (agents.len(), agents.first()) {
            row.from = Some(match agent.as_str() { "agy" => "agy's transcripts", "grok" => "grok's usage files", "opencode" => "opencode's own export", "codex" => "codex's session files", "pi" => "pi's session files", _ => "claude's session files" }.into());
        }
        row
    }).collect();
    let most = |u: &Used| u.input + u.cache_read + u.cache_write + u.output;
    out.sort_by(|a, b| b.day.cmp(&a.day).then(most(b).cmp(&most(a))).then_with(|| (&a.agent, &a.project, &a.model, &a.thread).cmp(&(&b.agent, &b.project, &b.model, &b.thread))));
    drop(threads);
    Ok(Sum { files, used: out, own_cost: own.into_values().collect(), rates, own_priced })
}

/// A folder's project: its repository, for a worktree the one it is of; without one the folder itself.
fn project(cwd: &str) -> Option<String> {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    let dir = Path::new(cwd);
    for d in dir.ancestors() {
        let git = d.join(".git");
        if git.is_dir() { return name(d); }
        if let Ok(link) = std::fs::read_to_string(&git) {
            // "gitdir: /src/shop/.git/worktrees/till"
            let of = link.trim().strip_prefix("gitdir: ").and_then(|g| g.split_once("/.git/")).map(|(main, _)| PathBuf::from(main));
            return name(of.as_deref().unwrap_or(d));
        }
    }
    name(dir)
}

/// Keeps these, and the file as it is with them. Only then has it been read that far.
type Keep<'a> = &'a mut dyn FnMut(Vec<Reply>, &File) -> std::io::Result<()>;

/// Reads on in one from where it was read up to, and gives what is new of it, a part at a time.
fn read_on(s: &Source, file: &mut File, keep: Keep) -> std::io::Result<()> {
    match s.agent {
        "grok" => {
            if file.written == s.written && file.read > 0 { return Ok(()); }
            let Some((thread, cwd, turns)) = crate::grok::counted(&s.path) else { return Err(std::io::ErrorKind::InvalidData.into()) };
            let turns: Vec<(&str, i64, &Value)> = turns.iter().filter_map(|t| Some((t["turnId"].as_str()?, seconds(t["endedAt"].as_str()?)?, t))).collect();
            let began = turns.iter().map(|t| t.1).min().unwrap_or(s.written);
            let last = turns.iter().map(|t| t.1).max().unwrap_or(0) as u64;
            let next = File { agent: s.agent.into(), read: 1, written: s.written, thread, cwd, began: (began, 0), total: last, ..Default::default() };
            let of = hash(&next.thread);
            let new = turns.iter().filter(|t| t.1 as u64 >= file.total).map(|(id, at, t)| {
                let n = |k: &str| t[k].as_u64().unwrap_or(0);
                Reply { id: hash(id), at: *at, thread: of, model: t["primaryModelId"].as_str().unwrap_or("").into(), input: crate::grok::fresh(t), cache_read: n("cachedReadTokens"), write_short: n("cacheCreationTokens"), output: n("outputTokens"), calls: n("modelCalls"), ..Default::default() }
            }).collect();
            keep(new, &next)?;
            *file = next;
        }
        "opencode" => {
            if file.written == s.written { return Ok(()); }
            let id = s.path.to_string_lossy().into_owned();
            let Some(session) = ordinarily(move || crate::opencode::counted().into_iter().find(|c| c.id == id)) else { return Ok(()) };
            let id = session.id.clone();
            let Some(requests) = ordinarily(move || crate::opencode::given(&id)) else { return Err(std::io::ErrorKind::InvalidData.into()) };
            let of = hash(&session.id);
            let new = requests.into_iter().map(|(at, u)| {
                Reply { id: hash(&u.message), at, thread: of, model: u.model, input: u.input, cache_read: u.cache_read, write_short: u.cache_write, output: u.out, usd: (u.cost > 0.0).then_some(u.cost), ..Default::default() }
            }).collect();
            let next = File { agent: s.agent.into(), written: s.written, thread: session.id, parent: session.parent, cwd: session.cwd, began: (session.created, 0), ..Default::default() };
            keep(new, &next)?;
            *file = next;
        }
        _ => lines(s, file, keep)?,
    }
    Ok(())
}

/// A file that only grows, an entry a line: read on in parts, and only the lines that count are looked into.
fn lines(s: &Source, file: &mut File, keep: Keep) -> std::io::Result<()> {
    let mut f = std::fs::File::open(&s.path)?;
    let meta = f.metadata()?;
    let mut before = *b"\n";
    if file.read > 0 && file.read <= meta.len() {
        f.seek(SeekFrom::Start(file.read - 1))?;
        f.read_exact(&mut before)?;
    }
    // shorter than it was, or another in its place: from its start. What it says again is counted once
    if file.read > meta.len() || before != *b"\n" { *file = File { agent: s.agent.into(), ..Default::default() }; }
    file.written = s.written;
    // (its folder can come after its first entries)
    if file.thread.is_empty() || (file.cwd.is_empty() && file.read < meta.len()) { whose(s, &mut f, &meta, file)?; }
    f.seek(SeekFrom::Start(file.read))?;
    let of = hash(&file.thread);
    let (mut buf, mut held) = (vec![0; CHUNK.min((meta.len() - file.read) as usize + 1)], 0);
    loop {
        let began = std::time::Instant::now();
        if held == buf.len() { buf.resize(buf.len() * 2, 0); } // a line longer than all of it
        let n = f.read(&mut buf[held..])?;
        if n == 0 { return Ok(()); } // half a line at the end is left for the next time
        let Some(end) = memrchr(b'\n', &buf[held..held + n]).map(|i| held + i + 1) else { held += n; continue };
        let mut new: HashMap<u64, Reply> = HashMap::new();
        let mut one = |r: Reply| keep_largest(&mut new, r);
        let mut next = file.clone();
        match s.agent {
            "codex" => codex(&buf[..end], &mut next, of, &mut one),
            "agy" => marked(&buf[..end], b"\"output_tokens\":", |l| if let Some(r) = agy(l, of) { one(r) }),
            "pi" => marked(&buf[..end], b"\"usage\":{", |l| if let Some(r) = pi(l, of) { one(r) }),
            _ => marked(&buf[..end], b"\"usage\":{", |l| if let Some(r) = claude(l, of, &mut next.speed) { one(r) }),
        }
        next.read += end as u64;
        keep(new.into_values().collect(), &next)?;
        *file = next;
        buf.copy_within(end..held + n, 0);
        held = held + n - end;
        // as long a rest as it took, so that half the disk and half a core are left to others
        std::thread::sleep(began.elapsed().min(std::time::Duration::from_millis(100)));
    }
}

/// Whose file it is, by its name, its place and its first entries.
fn whose(s: &Source, f: &mut std::fs::File, meta: &std::fs::Metadata, file: &mut File) -> std::io::Result<()> {
    file.thread = s.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let made = meta.created().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
    file.began = (i64::MAX, made);
    if s.agent == "claude" {
        // <the thread>/subagents/agent-<id>.jsonl, a workflow's one folder deeper
        let dirs: Vec<&Path> = s.path.ancestors().skip(1).take(4).collect();
        if let Some(d) = dirs.windows(2).find(|d| d[0].ends_with("subagents")) { file.parent = d[1].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(); }
    } else if s.agent == "agy" {
        let (thread, cwd) = crate::agy::whose(&s.path);
        (file.thread, file.cwd) = (thread, cwd);
    }
    f.seek(SeekFrom::Start(0))?;
    let mut head = Vec::new();
    std::io::BufReader::new(&mut *f).take(1 << 20).read_to_end(&mut head)?;
    for l in head.split(|b| *b == b'\n').take(50) {
        let Ok(e) = serde_json::from_slice::<Value>(l) else { continue };
        if let Some(at) = e["timestamp"].as_str().or(e["created_at"].as_str()).and_then(seconds) { file.began.0 = file.began.0.min(at); }
        let p = if s.agent == "codex" { &e["payload"] } else { &e };
        if (s.agent == "codex" && e["type"] == "session_meta") || (s.agent == "pi" && e["type"] == "session") {
            if let Some(id) = p["id"].as_str() { file.thread = id.into(); }
            if let Some(id) = p["parent_thread_id"].as_str() { file.parent = id.into(); }
        }
        if file.cwd.is_empty() && let Some(cwd) = p["cwd"].as_str() { file.cwd = cwd.into(); }
        if !file.cwd.is_empty() && file.began.0 < i64::MAX { break; }
    }
    if file.began.0 == i64::MAX { file.began.0 = made; }
    Ok(())
}

/// Each line with this in it. In what was said a quote is escaped, so only an entry's own fields are found.
fn marked(buf: &[u8], mark: &[u8], mut each: impl FnMut(&[u8])) {
    let find = memmem::Finder::new(mark);
    let mut from = 0;
    while let Some(at) = find.find(&buf[from..]) {
        let at = from + at;
        let start = memrchr(b'\n', &buf[..at]).map_or(0, |i| i + 1);
        let end = memchr(b'\n', &buf[at..]).map_or(buf.len(), |i| at + i);
        each(&buf[start..end]);
        from = end;
    }
}

fn claude(line: &[u8], of: u64, speed: &mut Option<Speed>) -> Option<Reply> {
    #[derive(Deserialize)]
    struct Entry { r#type: String, timestamp: String, message: Message }
    #[derive(Deserialize)]
    struct Message { id: String, model: String, usage: Usage }
    #[derive(Deserialize)]
    struct Usage {
        input_tokens: Option<u64>,
        cache_read_input_tokens: Option<u64>,
        cache_creation_input_tokens: Option<u64>,
        output_tokens: Option<u64>,
        cache_creation: Option<Written>,
        speed: Option<String>,
    }
    #[derive(Deserialize)]
    struct Written { #[serde(default)] ephemeral_1h_input_tokens: u64 }
    let Entry { r#type, timestamp, message: Message { id, model, usage: u } } = serde_json::from_slice(line).ok()?;
    if r#type != "assistant" || model == "<synthetic>" { return None; }
    *speed = match u.speed.as_deref() { Some("fast") => Some(Speed::Fast), Some("standard") => Some(Speed::Standard), _ => None };
    let writes = u.cache_creation_input_tokens.unwrap_or_default();
    let write_long = u.cache_creation.map_or(0, |w| w.ephemeral_1h_input_tokens).min(writes);
    Some(Reply {
        id: hash(&id), at: seconds(&timestamp)?, thread: of, model, input: u.input_tokens.unwrap_or_default(), cache_read: u.cache_read_input_tokens.unwrap_or_default(),
        coverage: Coverage {
            input: u.input_tokens.is_some().into(), cache_read: u.cache_read_input_tokens.is_some().into(),
            cache_write: u.cache_creation_input_tokens.is_some().into(), output: u.output_tokens.is_some().into(),
        },
        write_short: writes - write_long, write_long, output: u.output_tokens.unwrap_or_default(), usd: None, fast: u.speed.as_deref() == Some("fast"), calls: 0,
    })
}

fn pi(line: &[u8], of: u64) -> Option<Reply> {
    let e: Value = serde_json::from_slice(line).ok()?;
    // (summing up, or keeping a cache warm, is no message: its tokens stand in the entry itself)
    let (m, at) = (if e["message"].is_object() { &e["message"] } else { &e }, e["timestamp"].as_str()?);
    let u = &m["usage"];
    let n = |k: &str| u[k].as_u64().unwrap_or(0);
    let asked = m["model"].as_str().unwrap_or("");
    // the one that answered, where a router chose it; the same one with its day behind it is the one asked for
    let dated = |r: &str| r.strip_prefix(asked).is_some_and(|d| d.is_empty() || (d.starts_with("-20") && d.bytes().all(|b| b == b'-' || b.is_ascii_digit())));
    let model = m["responseModel"].as_str().filter(|r| !r.is_empty() && !dated(r)).unwrap_or(asked);
    let model = match m["provider"].as_str() { Some(p) if !p.is_empty() && !model.is_empty() && !model.contains('/') => format!("{p}/{model}"), _ => model.into() };
    // cacheWrite is all that went into the cache, for an hour too
    let write_long = n("cacheWrite1h").min(n("cacheWrite"));
    // a cost of 0 is one it doesn't know
    Some(Reply {
        id: hash(&format!("{} {at}", e["id"].as_str()?)), at: seconds(at)?, thread: of, model, input: n("input"), cache_read: n("cacheRead"), write_short: n("cacheWrite") - write_long, write_long, output: n("output"),
        usd: u["cost"]["total"].as_f64().filter(|c| *c > 0.0), ..Default::default()
    })
}

fn agy(line: &[u8], of: u64) -> Option<Reply> {
    let e: Value = serde_json::from_slice(line).ok()?;
    let (at, model) = (e["created_at"].as_str()?, e["model"].as_str().unwrap_or(""));
    let [input, cached, out] = ["input_tokens", "cache_read_tokens", "output_tokens"].map(|k| e[k].as_u64().unwrap_or(0));
    Some(Reply { id: hash(&format!("{at} {model} {input} {cached} {out}")), at: seconds(at)?, thread: of, model: model.into(), input, cache_read: cached, output: out, ..Default::default() })
}

/// codex names each reply since it writes token_usage_record; before that only a count says that one came, and only where
/// the thread's total moved. What a fork brings along is in its first total.
fn codex(buf: &[u8], file: &mut File, of: u64, one: &mut impl FnMut(Reply)) {
    let mut from = 0;
    while let Some(end) = memchr(b'\n', &buf[from..]).map(|i| from + i) {
        let line = &buf[from..end];
        from = end + 1;
        // (its kind stands first in the line)
        let head = &line[..line.len().min(200)];
        if !["\"token_usage_record\"", "\"token_count\"", "\"turn_context\"", "\"thread_settings_applied\""].iter().any(|k| memmem::find(head, k.as_bytes()).is_some()) { continue; }
        let Ok(e) = serde_json::from_slice::<Value>(line) else { continue };
        let (p, Some(at)) = (&e["payload"], e["timestamp"].as_str()) else { continue };
        let reply = |id: &str, model: &str, u: &Value| {
            let n = |k: &str| u[k].as_u64().unwrap_or(0);
            let input = u["input_tokens"].as_u64();
            let read = u["cached_input_tokens"].as_u64();
            let write = u["cache_write_input_tokens"].as_u64();
            let output = u["output_tokens"].as_u64();
            // Codex includes reads in input. Positive writes require a total to place them.
            let fresh = input.zip(read).is_some_and(|(i, c)| {
                let w = write.unwrap_or_default();
                c <= i && (w == 0 || output.zip(u["total_tokens"].as_u64()).is_some_and(|(o, total)| {
                    let given = total.checked_sub(o);
                    (given == Some(i) && w <= i - c) || given.is_some_and(|g| g.checked_sub(w) == Some(i))
                }))
            });
            Some(Reply {
                coverage: Coverage {
                    input: fresh.into(), cache_read: read.is_some().into(),
                    cache_write: write.is_some().into(), output: output.is_some().into(),
                },
                id: hash(id), at: seconds(at)?, thread: of, model: model.into(), input: crate::codex::fresh(u), cache_read: n("cached_input_tokens"),
                write_short: n("cache_write_input_tokens"), output: n("output_tokens"), ..Default::default()
            })
        };
        if e["type"] == "event_msg" && p["type"] == "thread_settings_applied" {
            file.speed = match p["thread_settings"]["service_tier"].as_str() {
                Some("priority") => Some(Speed::Fast), Some("default") => Some(Speed::Standard), _ => None,
            };
        } else if e["type"] == "turn_context" {
            if let Some(m) = p["model"].as_str() { file.model = m.into(); }
        } else if e["type"] == "token_usage_record" && let Some(id) = p["response_id"].as_str() {
            file.names = true;
            if let Some(r) = reply(id, p["model"].as_str().unwrap_or(&file.model), &p["usage"]) { one(r); }
        } else if p["type"] == "token_count" && !file.names {
            let (all, last) = (&p["info"]["total_token_usage"], &p["info"]["last_token_usage"]);
            let (Some(total), Some(new)) = (all["total_tokens"].as_u64(), last["total_tokens"].as_u64()) else { continue };
            let brought = file.total == 0 && total > new;
            if total != file.total && !brought && let Some(r) = reply(&format!("{at} {total} {new}"), &file.model, last) { one(r); }
            file.total = total;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_798_000_000;

    /// A home of made-up files, its count beside it.
    struct Home(PathBuf);
    impl Home {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("mallee-count-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn add(&self, file: &str, lines: &[Value]) {
            let path = self.0.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
            for l in lines { writeln!(f, "{l}").unwrap(); }
        }
        /// Counted in the order given, as if the last were the oldest; `at`: how far the clock here is from UTC.
        fn used(&self, files: &[(&'static str, &str)], days: u32, by: &[By], at: i64) -> Vec<Used> {
            let sources = files.iter().enumerate().map(|(i, (agent, f))| Source { agent, path: self.0.join(f), written: NOW - i as i64 }).collect();
            let dir = self.0.join("kept");
            count(&dir, sources, days, NOW, &|_| at).unwrap();
            sum(&dir, days, by, &Own::default(), NOW, &|_| at).unwrap().used
        }
    }
    impl Drop for Home { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn claude(id: &str, ago: i64, out: u64) -> Value {
        json!({"type": "assistant", "timestamp": rfc3339(NOW - ago), "cwd": "/src/shop/till", "message": {"id": id, "model": "claude-opus-5-6", "content": [{"type": "text", "text": "\"usage\":{"}],
            "usage": {"input_tokens": 3, "cache_read_input_tokens": 50, "cache_creation_input_tokens": 7, "output_tokens": out}}})
    }
    fn numbers(u: &[Used]) -> Vec<(u64, u64, u64, u64, u64)> { u.iter().map(|u| (u.input, u.cache_read, u.cache_write, u.output, u.replies)).collect() }

    #[test]
    fn a_reply_counts_once_by_its_largest_number_to_the_thread_that_began_first() {
        let (a, b, sub) = (("claude", "p/a.jsonl"), ("claude", "p/b.jsonl"), ("claude", "p/a/subagents/agent-1.jsonl"));
        for order in [[a, b, sub], [sub, b, a]] {
            let h = Home::new("once");
            // written as it came, said twice; then a fork that has it too, with less
            h.add(a.1, &[claude("m0", 9000, 1), claude("m1", 900, 5), claude("m1", 899, 20)]);
            h.add(b.1, &[claude("m1", 899, 9), claude("m2", 50, 2)]);
            h.add(sub.1, &[claude("m3", 60, 4)]);
            let threads = h.used(&order, 1, &[By::Thread], 0);
            assert_eq!(threads.iter().map(|u| (u.thread.as_deref().unwrap(), u.output, u.replies, u.subs)).collect::<Vec<_>>(), [("a", 25, 3, Some(1)), ("b", 2, 1, None)]);
            for by in [By::Agent, By::Project, By::Model, By::Day] { assert_eq!(numbers(&h.used(&order, 1, &[by], 0)), [(12, 200, 28, 27, 4)], "{by:?}"); }
            // half an entry is left, and counts when it is whole; a larger number of a reply kept before replaces that
            let more = claude("m4", 5, 100).to_string() + "\n";
            let write = |s: &str| std::fs::OpenOptions::new().append(true).open(h.0.join(b.1)).unwrap().write_all(s.as_bytes()).unwrap();
            write(&more[..40]);
            assert_eq!(h.used(&order, 1, &[By::Agent], 0)[0].output, 27);
            write(&more[40..]);
            h.add(b.1, &[claude("m2", 4, 12)]);
            assert_eq!((h.used(&order, 1, &[By::Agent], 0)[0].output, h.used(&order, 1, &[By::Agent], 0)[0].replies), (137, 5));
            // written anew and shorter: what it says again isn't new
            std::fs::remove_file(h.0.join(a.1)).unwrap();
            h.add(a.1, &[claude("m0", 9000, 1), claude("m5", 3, 1000)]);
            assert_eq!(h.used(&order, 1, &[By::Agent], 0)[0].output, 1137);
        }
    }

    #[test]
    fn a_reply_is_one_over_midnight_and_in_a_copy_of_another_day() {
        let h = Home::new("midnight");
        let night = NOW.rem_euclid(DAY); // so long ago it was 0:00 in UTC
        let f = [("claude", "p/a.jsonl"), ("claude", "p/b.jsonl")];
        h.add(f[0].1, &[claude("m1", night + 5, 4), claude("m1", night - 5, 9), claude("m0", night + 3 * 3600, 1)]);
        h.add(f[1].1, &[claude("m0", 60, 1)]);
        assert_eq!(numbers(&h.used(&f, 2, &[By::Agent], 0)), [(6, 100, 14, 10, 2)]);
        // on the day it began
        assert_eq!(h.used(&f, 2, &[By::Day], 0).iter().map(|u| (u.day.as_deref().unwrap(), u.output)).collect::<Vec<_>>(), [("2026-12-22", 10)]);
    }

    #[test]
    fn a_part_of_the_days_is_never_said_to_be_all_of_them() {
        let h = Home::new("part");
        let dir = h.0.join("kept");
        let utc = |_: i64| 0;
        let so_far = |done, days| whole(ended(&dir).as_ref(), done, days, NOW, &utc);
        assert_eq!((so_far(0, 30), so_far(7, 30)), ((Some(0), NOW), (Some(7), NOW)));
        // one day counted, thirty asked for; then a week ago's count of 30, and one of today that joins it, and one that doesn't
        count(&dir, vec![], 1, NOW, &utc).unwrap();
        assert_eq!((so_far(0, 30), so_far(0, 1), so_far(12, 30)), ((Some(1), NOW), (None, NOW), (Some(12), NOW)));
        count(&dir, vec![], 30, NOW - 3600, &utc).unwrap();
        count(&dir, vec![], 1, NOW, &utc).unwrap();
        assert_eq!(so_far(0, 30), (None, NOW));
        // tomorrow nothing of that day is counted yet, and what there is was last counted today
        assert_eq!(whole(ended(&dir).as_ref(), 0, 1, NOW + DAY, &utc), (Some(0), NOW));
        count(&dir, vec![], 1, NOW + 3 * DAY, &utc).unwrap();
        assert_eq!(whole(ended(&dir).as_ref(), 0, 30, NOW + 3 * DAY, &utc).0, Some(1));
    }

    #[test]
    fn what_the_sum_is_without_is_said_and_requests_with_no_model_last() {
        let said = |ids: &[&str], n| without(&ids.iter().map(|i| i.to_string()).collect::<Vec<_>>(), n);
        assert_eq!(said(&[], 0), None);
        assert_eq!(said(&["GLM 6"], 0).unwrap(), "Without GLM 6: no price known.");
        assert_eq!(said(&[], 3).unwrap(), "Without requests that name no model: no price known.");
        assert_eq!(said(&["GLM 6", "local/fast"], 1).unwrap(), "Without GLM 6, local/fast, requests that name no model: no price known.");
    }

    #[test]
    fn a_program_is_started_by_the_one_that_waits_and_not_by_the_one_that_gave_way() {
        let me = || std::thread::current().id();
        let here = me();
        let (works, first, second) = aside(move || (me(), ordinarily(move || Some(me())), ordinarily(|| None::<u8>)));
        assert!(works != here && first == Some(here) && second.is_none());
        // with nobody waiting it is done at once
        assert_eq!(ordinarily(move || Some(me())), Some(here));
    }

    #[test]
    fn what_could_not_be_kept_or_read_is_counted_the_next_time() {
        let h = Home::new("again");
        let f = [("claude", "p/a.jsonl")];
        h.add(f[0].1, &[claude("m1", 50, 5)]);
        // its day can't be written
        let (dir, day) = (h.0.join("kept"), h.0.join("kept").join(format!("claude-{}.jsonl", NOW.div_euclid(DAY))));
        std::fs::create_dir_all(&day).unwrap();
        let source = || vec![Source { agent: "claude", path: h.0.join(f[0].1), written: NOW }];
        assert!(count(&dir, source(), 1, NOW, &|_| 0).is_err());
        assert_eq!(ended(&dir), None);
        std::fs::remove_dir(&day).unwrap();
        assert_eq!(h.used(&f, 1, &[By::Agent], 0)[0].output, 5);
        // one that can't be read is told, one that is gone isn't
        let two = vec![Source { agent: "codex", path: h.0.join("p"), written: NOW }, Source { agent: "pi", path: h.0.join("none.jsonl"), written: NOW }];
        count(&dir, two, 7, NOW, &|_| 0).unwrap();
        count(&dir, vec![], 1, NOW, &|_| 0).unwrap();
        assert_eq!(ended(&dir).unwrap().2, BTreeMap::from([("codex".to_string(), 1)]));
        // a count of 30 days, the page's longest, looks at everything itself: a day later, all of it read, nothing is told any more
        let bad = vec![Source { agent: "codex", path: h.0.join("p"), written: NOW }];
        count(&dir, bad, 30, NOW, &|_| 0).unwrap();
        assert_eq!(ended(&dir).unwrap().2.len(), 1);
        count(&dir, vec![], 30, NOW + DAY, &|_| 0).unwrap();
        assert_eq!(ended(&dir).unwrap().2, BTreeMap::new());
        // no usage.json there: as if never looked at
        let (gone, mut file) = (Source { agent: "grok", path: h.0.join("gone/usage.json"), written: NOW }, File::default());
        assert!(read_on(&gone, &mut file, &mut |_, _| panic!("nothing to keep")).is_err());
        assert_eq!((file.written, file.read), (0, 0));
    }

    #[test]
    fn groks_input_is_counted_without_what_came_from_the_cache() {
        let turn = |total: u64| json!({"inputTokens": 1000, "cachedReadTokens": 700, "cacheCreationTokens": 100, "outputTokens": 50, "totalTokens": total});
        // the total says whether the cached is in the input or beside it
        assert_eq!((crate::grok::fresh(&turn(1050)), crate::grok::fresh(&turn(1850))), (200, 1000));
        let mut none = turn(0);
        none.as_object_mut().unwrap().remove("totalTokens");
        assert_eq!(crate::grok::fresh(&none), 200);
    }

    #[test]
    fn how_long_it_is_kept_and_how_fast_it_came_stay_with_each_reply() {
        let mut e = claude("m1", 50, 5);
        e["message"]["usage"]["cache_creation"] = json!({"ephemeral_5m_input_tokens": 3, "ephemeral_1h_input_tokens": 4});
        e["message"]["usage"]["speed"] = "fast".into();
        let r = super::claude(e.to_string().as_bytes(), 1, &mut None).unwrap();
        assert_eq!((r.write_short, r.write_long, r.given(), r.fast), (3, 4, 60, true));
        assert_eq!(serde_json::from_str::<Reply>(&serde_json::to_string(&r).unwrap()).unwrap(), r);
        // codex's input holds the cached, and what went into the cache unless its total says that it doesn't
        let u = |total: u64| json!({"input_tokens": 1000, "cached_input_tokens": 700, "cache_write_input_tokens": 100, "output_tokens": 50, "total_tokens": total});
        assert_eq!((crate::codex::fresh(&u(1050)), crate::codex::fresh(&u(1150))), (200, 300));
        let r = super::claude(claude("m1", 50, 5).to_string().as_bytes(), 1, &mut None).unwrap();
        assert_eq!((r.write_short, r.write_long, r.fast), (7, 0, false));
    }

    #[test]
    fn what_is_older_than_the_time_asked_for_does_not_count() {
        let h = Home::new("old");
        let f = [("claude", "p/a.jsonl")];
        // 2026-12-23T04:26:40Z
        h.add(f[0].1, &[claude("m0", 40 * DAY, 1), claude("m1", 5 * 3600, 2), claude("m2", 3600, 4)]);
        assert_eq!(h.used(&f, 1, &[By::Agent], 0)[0].output, 4);
        // half past five and a half here: both today; with an hour less than UTC m1 is yesterday's
        assert_eq!(h.used(&f, 1, &[By::Agent], 19_800)[0].output, 6);
        let days = h.used(&f, 31, &[By::Day], -4 * 3600);
        assert_eq!(days.iter().map(|u| (u.day.as_deref().unwrap(), u.output)).collect::<Vec<_>>(), [("2026-12-23", 0), ("2026-12-22", 6)][1..]);
        assert!(std::fs::read_dir(h.0.join("kept")).unwrap().flatten().all(|e| day_kept(&e.path()).is_none_or(|(_, d)| d >= NOW.div_euclid(DAY) - 1)));
    }

    #[test]
    fn helper_counts_keep_unknown_separate_from_zero_and_use_the_last_speed() {
        let h = Home::new("helper");
        let c = crate::Conversation { agent: "codex", file: h.0.join("helper.jsonl"), ..Default::default() };
        let speed = |tier| json!({"type":"event_msg","timestamp":rfc3339(NOW),"payload":{"type":"thread_settings_applied","thread_settings":{"service_tier":tier}}});
        h.add("helper.jsonl", &[speed("priority")]);
        assert_eq!(thread_usage(&c, NOW), ThreadUsage { speed: Some(Speed::Fast), ..Default::default() });
        let reply = |id, at, n| json!({"type":"token_usage_record","timestamp":rfc3339(at),"payload":{"response_id":id,"usage":{"input_tokens":n,"cached_input_tokens":2,"output_tokens":3}}});
        h.add("helper.jsonl", &[reply("old", NOW-1, 7), reply("new", NOW, 17), reply("new", NOW, 17), speed("default")]);
        assert_eq!(thread_usage(&c, NOW), ThreadUsage { input: Some(24), output: Some(6), tokens: Some(30), since: Some(20), speed: Some(Speed::Standard) });
        assert_eq!(thread_usage(&c, NOW + 1).since, Some(0));
        let mut entry = claude("a", 5, 10);
        entry["message"]["usage"]["speed"] = "fast".into();
        h.add("helper2.jsonl", &[entry]);
        let claude = crate::Conversation { agent: "claude", file: h.0.join("helper2.jsonl"), ..Default::default() };
        assert_eq!(thread_usage(&claude, NOW - 10), ThreadUsage { input: Some(60), output: Some(10), tokens: Some(70), since: Some(70), speed: Some(Speed::Fast) });
    }

    #[test]
    fn codex_counts_by_the_name_of_a_reply_or_where_its_total_moved() {
        let count = |ago: i64, total: u64, last: u64| json!({"timestamp": rfc3339(NOW - ago), "type": "event_msg", "payload": {"type": "token_count", "info": {
            "total_token_usage": {"total_tokens": total}, "last_token_usage": {"input_tokens": last - 10, "cached_input_tokens": 60, "output_tokens": 10, "total_tokens": last}}}});
        let head = |id: &str, parent: Option<&str>| json!({"timestamp": rfc3339(NOW - 900), "type": "session_meta", "payload": {"id": id, "cwd": "/src/shop", "parent_thread_id": parent}});
        let model = |m: &str| json!({"timestamp": rfc3339(NOW - 800), "type": "turn_context", "payload": {"model": m}});
        let h = Home::new("codex");
        let f = [("codex", "s/rollout-a.jsonl"), ("codex", "s/rollout-b.jsonl")];
        // as it was: a count said twice, a model changed midway; a fork's first total brings 500 along
        h.add(f[0].1, &[head("a", None), model("luna"), count(700, 100, 100), count(699, 100, 100), model("astra"), count(600, 300, 200)]);
        h.add(f[1].1, &[head("b", Some("a")), model("luna"), count(500, 600, 100),
            json!({"timestamp": rfc3339(NOW - 400), "type": "token_usage_record", "payload": {"response_id": "r1", "model": "luna", "usage": {"input_tokens": 90, "cached_input_tokens": 60, "output_tokens": 10, "total_tokens": 100}}}),
            count(399, 700, 100)]);
        assert_eq!(numbers(&h.used(&f, 1, &[By::Thread], 0)), [(190, 180, 0, 30, 3)]);
        assert_eq!(h.used(&f, 1, &[By::Model], 0).iter().map(|u| (u.model.clone().unwrap(), u.replies)).collect::<Vec<_>>(), [("astra".into(), 1), ("luna".into(), 2)]);
    }

    #[test]
    fn coverage_counts_reported_zeroes_once_and_keeps_missing_fields_unknown() {
        let h = Home::new("coverage");
        let mut partial = claude("b", 20, 0);
        partial["message"]["usage"] = json!({"cache_read_input_tokens":0});
        let first = claude("a", 50, 5);
        h.add("p/a.jsonl", &[first.clone(), first, partial]);
        let rows = h.used(&[("claude", "p/a.jsonl")], 1, &[By::Agent], 0);
        assert_eq!(numbers(&rows), [(3, 50, 7, 5, 2)]);
        assert_eq!(rows[0].coverage, Coverage { input: 1, cache_read: 2, cache_write: 1, output: 1 });
        let record = |id, usage: Value| json!({"type":"token_usage_record","timestamp":rfc3339(NOW - 30),
            "payload":{"response_id":id,"model":"luna","usage":usage}});
        let a = record("a", json!({"input_tokens":100,"cached_input_tokens":60,"output_tokens":5,"cache_write_input_tokens":10,"total_tokens":105}));
        let b = record("b", json!({"input_tokens":100,"cached_input_tokens":60,"output_tokens":5,"cache_write_input_tokens":10,"total_tokens":115}));
        let c = record("c", json!({"input_tokens":0,"output_tokens":0}));
        let h = Home::new("resumed");
        h.add("s/rollout-a.jsonl", &[a.clone(),b]);
        h.add("s/rollout-b.jsonl", &[a,c]);
        let rows = h.used(&[("codex","s/rollout-a.jsonl"),("codex","s/rollout-b.jsonl")], 1, &[By::Agent], 0);
        assert_eq!(numbers(&rows), [(70, 120, 20, 10, 3)]);
        assert_eq!((rows[0].covered_reads, rows[0].covered_input, rows[0].covered_replies), (120, 210, 2));
        assert_eq!(rows[0].coverage, Coverage { input: 2, cache_read: 2, cache_write: 2, output: 3 });
        assert_eq!(serde_json::to_value(&rows[0]).unwrap()["cache_read"], 120);
    }

    #[test]
    fn a_cost_is_only_what_its_agent_gave() {
        let h = Home::new("cost");
        let pi = |id: &str, cost: f64| json!({"type": "message", "id": id, "timestamp": rfc3339(NOW - 50), "message": {"provider": "local", "model": "fast", "usage": {"input": 10, "output": 2, "cost": {"total": cost}}}});
        h.add("s/1_x.jsonl", &[json!({"type": "session", "id": "x", "timestamp": rfc3339(NOW - 60), "cwd": "/src/shop"}), pi("a", 0.25), pi("b", 0.0), pi("a", 0.25)]);
        let u = h.used(&[("pi", "s/1_x.jsonl")], 1, &[By::Agent, By::Model], 0);
        assert_eq!((u[0].at_api_rates, u[0].no_price_for.clone()), (None, vec!["local/fast".to_string()]));
        assert_eq!((u[0].model.as_deref(), u[0].replies, u[0].cost.clone()), (Some("local/fast"), 2, Some(Cost { usd: 0.25, from: "pi".into(), replies: 1 })));
    }

    #[test]
    fn pi_counts_what_is_no_message_too_by_the_model_that_answered() {
        let h = Home::new("pi");
        let used = |out: u64| json!({"input": 10, "cacheRead": 4, "cacheWrite": 7, "cacheWrite1h": 5, "output": out, "reasoning": 1});
        let entry = |id: &str, kind: &str, more: Value| {
            let mut e = json!({"type": kind, "id": id, "timestamp": rfc3339(NOW - 50)});
            e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            e
        };
        let reply = |id: &str, answered: &str| entry(id, "message", json!({"message": {"role": "assistant", "provider": "shop", "model": "sol", "responseModel": answered, "usage": used(2)}}));
        let all = [reply("a", "sol-2026-08-07"), reply("b", "garden/luna"), entry("c", "message", json!({"message": {"role": "toolResult", "usage": used(3)}})), entry("d", "compaction", json!({"usage": used(4)})),
            entry("e", "branch_summary", json!({"usage": used(5)})), entry("f", "usage", json!({"kind": "cache_warm", "provider": "shop", "model": "sol", "usage": used(6)})), entry("g", "compaction", json!({}))];
        let head = |id: &str| json!({"type": "session", "id": id, "timestamp": rfc3339(NOW - 60), "cwd": "/src/shop"});
        h.add("s/1_x.jsonl", &[&[head("x")], &all[..]].concat());
        // a fork has the same entries
        h.add("s/2_y.jsonl", &[&[head("y")], &all[..]].concat());
        let mut u = h.used(&[("pi", "s/1_x.jsonl"), ("pi", "s/2_y.jsonl")], 1, &[By::Model], 0);
        u.sort_by(|a, b| a.model.cmp(&b.model));
        assert_eq!(u.iter().map(|u| (u.model.as_deref(), u.replies, u.input, u.cache_write, u.output)).collect::<Vec<_>>(),
            [(None, 3, 30, 21, 12), (Some("garden/luna"), 1, 10, 7, 2), (Some("shop/sol"), 2, 20, 14, 8)]);
        // told apart: models without a price by their names, and how many requests name none
        assert_eq!(u.iter().map(|u| (u.no_price_for.join(", "), u.no_model)).collect::<Vec<_>>(), [(String::new(), 3), ("garden/luna".into(), 0), ("shop/sol".into(), 0)]);
        let one = super::pi(all[0].to_string().as_bytes(), 1).unwrap();
        assert_eq!((one.write_short, one.write_long), (2, 5));
    }

    #[test]
    fn two_that_count_at_once_and_one_ended_halfway_count_nothing_twice() {
        let h = Home::new("two");
        let lines: Vec<Value> = (0..3000).map(|i| claude(&format!("m{i}"), 3000 - i, 1)).collect();
        h.add("p/a.jsonl", &lines);
        std::thread::scope(|s| for _ in 0..4 { s.spawn(|| assert_eq!(h.used(&[("claude", "p/a.jsonl")], 1, &[By::Agent], 0)[0].replies, 3000)); });
        // ended after the replies were kept, before their place was, in the middle of a line
        let day = std::fs::read_dir(h.0.join("kept")).unwrap().flatten().map(|e| e.path()).find(|p| day_kept(p).is_some()).unwrap();
        std::fs::remove_file(h.0.join("kept/files.json")).unwrap();
        std::fs::OpenOptions::new().append(true).open(&day).unwrap().write_all(b"[12,1798").unwrap();
        assert_eq!(h.used(&[("claude", "p/a.jsonl")], 1, &[By::Agent], 0)[0].replies, 3000);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&day).unwrap().permissions()) & 0o777, 0o600);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(h.0.join("kept")).unwrap().permissions()) & 0o777, 0o700);
        assert!(!std::fs::read_to_string(day).unwrap().contains("usage"));
    }

    #[test]
    fn a_change_of_the_clock_is_found_and_a_worktree_is_its_repositorys() {
        let ask = std::cell::Cell::new(0);
        let at = offsets(0, 32 * DAY, |t| { ask.set(ask.get() + 1); if t < 1_000_000 { 3600 } else { 7200 } });
        assert_eq!((at(999_999), at(1_000_000)), (3600, 7200));
        assert!(ask.get() < 30);
        let h = Home::new("tree");
        std::fs::create_dir_all(h.0.join("shop/.git/worktrees/till")).unwrap();
        std::fs::create_dir_all(h.0.join("shop.till/src")).unwrap();
        std::fs::write(h.0.join("shop.till/.git"), format!("gitdir: {}/shop/.git/worktrees/till\n", h.0.display())).unwrap();
        for (dir, name) in [("shop.till/src", "shop"), ("shop", "shop"), ("gone/bakery", "bakery")] { assert_eq!(project(&h.0.join(dir).to_string_lossy()).as_deref(), Some(name)); }
    }

    #[test]
    fn a_plan_is_compared_only_by_the_price_the_person_gave() {
        let rates = BTreeMap::from([("claude", 150.48), ("codex", 51.12), ("agy", 6.84), ("pi", 0.2), ("grok", 900.0)].map(|(a, n)| (a.to_string(), n)));
        let plans = BTreeMap::from([("claude", 100.0), ("codex", 20.0), ("pi", 20.0), ("grok", 30.0), ("opencode", 10.0)].map(|(a, n)| (a.to_string(), n)));
        let mut said: Vec<_> = plan_times(&Own { plans, ..Default::default() }, &rates).into_iter().map(|p| format!("{} {}", p.agent, p.times)).collect();
        said.sort();
        assert_eq!(said, ["claude about 1.5", "codex about 2.6", "grok about 30", "pi less than 0.1"]);
        assert!(plan_times(&Own::default(), &rates).is_empty());
        let three = Own { plans: BTreeMap::from([("claude".to_string(), 50.16)]), ..Default::default() };
        assert_eq!(plan_times(&three, &rates)[0].times, "about 3");
    }

    /// The agents' home variables are process-wide: give the end-to-end count a process of its own.
    #[cfg(unix)]
    #[test]
    fn made_up_logs_of_every_agent_match_hand_sums() {
        let shop = Home::new("six-agents");
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "usage::count::tests::made_up_logs_in_an_isolated_home", "--test-threads=1"])
            .env("MALLEE_USAGE_SHOP", &shop.0)
            .env("HOME", shop.0.join("home"))
            .env("XDG_CONFIG_HOME", shop.0.join("config"))
            .env("XDG_CACHE_HOME", shop.0.join("cache"))
            .env("XDG_DATA_HOME", shop.0.join("data"))
            .env("CLAUDE_CONFIG_DIR", shop.0.join("claude"))
            .env("CODEX_HOME", shop.0.join("codex"))
            .env("PI_CODING_AGENT_DIR", shop.0.join("pi"))
            .env("GROK_HOME", shop.0.join("grok"))
            .env("PATH", shop.0.join("bin"))
            .output().unwrap();
        assert!(out.status.success(), "stdout:\n{}\nstderr:\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        // (a renamed inner test would run nothing and still succeed)
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"), "stdout:\n{}", String::from_utf8_lossy(&out.stdout));
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "run in its own environment by made_up_logs_of_every_agent_match_hand_sums"]
    fn made_up_logs_in_an_isolated_home() {
        use crate::usage::OwnPrice;
        use std::os::unix::fs::PermissionsExt;

        let root = PathBuf::from(std::env::var_os("MALLEE_USAGE_SHOP").unwrap());
        let (shop, bakery) = (root.join("shop"), root.join("bakery"));
        for project in [&shop, &bakery] { std::fs::create_dir_all(project.join(".git")).unwrap(); }
        let (shop, bakery) = (shop.to_string_lossy().into_owned(), bakery.to_string_lossy().into_owned());
        let write = |path: &Path, text: String| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let lines = |entries: &[Value]| entries.iter().map(|e| format!("{e}\n")).collect::<String>();
        let at = |ago: i64| rfc3339(NOW - ago);
        let claude = |id: &str, at: String, input, read, written, long, output| json!({"type": "assistant", "timestamp": at, "cwd": shop,
            "message": {"id": id, "model": "claude-opus-5-6", "usage": {"input_tokens": input, "cache_read_input_tokens": read,
            "cache_creation_input_tokens": written, "cache_creation": {"ephemeral_1h_input_tokens": long}, "output_tokens": output}}});
        let utc_midnight = NOW.div_euclid(DAY) * DAY;
        // At +05:30 these are 23:50 on 22 December and 00:20 on 23 December.
        let first = claude("c1", rfc3339(utc_midnight - 20_400), 1000, 2000, 300, 100, 50);
        let second = claude("c2", rfc3339(utc_midnight - 18_600), 2000, 1000, 100, 0, 25);
        let third = claude("c3", at(60), 500, 0, 0, 0, 10).to_string();
        let split = third.len() - 20;
        let claude_file = root.join("claude/projects/shop/claude-thread.jsonl");
        write(&claude_file, lines(&[first, second]) + &third[..split]);

        let codex = [
            json!({"type": "session_meta", "timestamp": at(900), "payload": {"id": "codex-thread", "cwd": shop}}),
            json!({"type": "turn_context", "timestamp": at(800), "payload": {"model": "gpt-6.2-sol"}}),
            json!({"type": "token_usage_record", "timestamp": at(300), "payload": {"response_id": "cx1", "model": "gpt-6.2-sol",
                "usage": {"input_tokens": 1300, "cached_input_tokens": 200, "cache_write_input_tokens": 100, "output_tokens": 40, "total_tokens": 1340}}}),
        ];
        write(&root.join("codex/sessions/2026/12/23/rollout-codex-thread.jsonl"), lines(&codex));

        let pi = |id: &str, ago, model: &str, input, read, output, usd| json!({"type": "message", "id": id, "timestamp": at(ago),
            "message": {"role": "assistant", "provider": if model == "gpt-5.4-mini" { "openai-codex" } else { "shop" }, "model": model,
            "usage": {"input": input, "cacheRead": read, "cacheWrite": 0, "output": output, "cost": {"total": usd}}}});
        let pi_head = json!({"type": "session", "id": "pi-thread", "timestamp": at(900), "cwd": shop});
        write(&root.join("pi/sessions/pi-thread.jsonl"), lines(&[pi_head, pi("p1", 400, "gpt-5.4-mini", 500, 100, 20, 0.012), pi("p2", 350, "no-price", 300, 0, 30, 0.003)]));

        let agy = json!({"created_at": at(500), "model": "shop/brand-new", "input_tokens": 1000, "cache_read_tokens": 200, "output_tokens": 100});
        write(&root.join("home/.gemini/antigravity-cli/brain/agy-thread/.system_generated/logs/transcript_full.jsonl"), lines(&[agy]));
        write(&root.join("home/.gemini/antigravity-cli/history.jsonl"), format!("{}\n", json!({"conversationId": "agy-thread", "workspace": bakery})));

        let grok = json!({"turns": [{"turnId": "g1", "endedAt": at(550), "primaryModelId": "grok-4.7", "inputTokens": 1200,
            "cachedReadTokens": 200, "cacheCreationTokens": 0, "outputTokens": 50, "totalTokens": 1250, "modelCalls": 1}]});
        write(&root.join("grok/agent-host/sessions/grok-thread/usage.json"), grok.to_string());
        write(&root.join("grok/agent-host/sessions/grok-thread/meta.json"), json!({"workspacePaths": [bakery]}).to_string());

        let session = json!({"data": [{"id": "oc-thread", "location": {"directory": shop}, "time": {"created": (NOW - 1000) * 1000,
            "updated": (NOW - 450) * 1000, "busy": (NOW - 500) * 1000, "idle": (NOW - 450) * 1000},
            "model": {"providerID": "openai", "id": "gpt-6-luna"}}], "cursor": {"next": ""}});
        let export = json!({"info": {"id": "oc-thread"}, "messages": [{"id": "o1", "type": "assistant", "time": {"created": (NOW - 450) * 1000},
            "model": {"providerID": "openai", "id": "gpt-6-luna"}, "cost": 0.09,
            "tokens": {"input": 800, "output": 30, "reasoning": 10, "cache": {"read": 100, "write": 20}}}]});
        write(&root.join("bin/opencode"), format!("#!/bin/sh\ncase \"$1 $2\" in\n  'api GET') /bin/cat <<'EOF'\n{session}\nEOF\n;;\n  'session export') /bin/cat <<'EOF'\n{export}\nEOF\n;;\n  *) exit 2;;\nesac\n"));
        std::fs::set_permissions(root.join("bin/opencode"), std::fs::Permissions::from_mode(0o755)).unwrap();
        write(&root.join("data/opencode/opencode.db"), String::new());

        let own = Own { prices: vec![OwnPrice { model: "shop/brand-new".into(), input: 2.0, cached: 0.25, cache_write: 4.0, output: 12.0 }], ..Default::default() };
        let zone = |_: i64| 5 * 3600 + 1800;
        let discover = || {
            let mut all = sources(NOW);
            assert_eq!(all.iter().map(|s| s.agent).collect::<BTreeSet<_>>(), crate::AGENTS.iter().copied().collect());
            for (i, source) in all.iter_mut().enumerate() { source.written = NOW - i as i64; }
            all
        };
        // told() reads kept(): count there, in this isolated cache, so the answer is of these logs.
        let kept = kept();
        count(&kept, discover(), 2, NOW, &zone).unwrap();
        let sum_by = |by: &[By]| sum(&kept, 2, by, &own, NOW, &zone).unwrap().used;
        let n = |u: &Used| (u.input, u.cache_read, u.cache_write, u.output, u.replies);
        let dollars = |actual: Option<f64>, expected: f64| {
            let actual = actual.unwrap();
            assert!((actual - expected).abs() < 1e-10, "{actual} != {expected}");
        };

        // Hand sums: claude .0072 + .0092; codex .002 + .00002 + .00025 + .0004;
        // pi .000375 + .0000075 + .00009; opencode .00008 + .000001 + .0000025 + .00002;
        // agy's own price .002 + .00005 + .0012; grok .002 + .0001 + .0003.
        let agents = sum_by(&[By::Agent]);
        let expected = [
            ("claude", (3000, 3000, 400, 75, 2), 0.0164),
            ("codex", (1000, 200, 100, 40, 1), 0.00267),
            ("pi", (800, 100, 0, 50, 2), 0.0004725),
            ("opencode", (800, 100, 20, 40, 1), 0.0001035),
            ("agy", (1000, 200, 0, 100, 1), 0.00325),
            ("grok", (1000, 200, 0, 50, 1), 0.0024),
        ];
        assert_eq!(agents.len(), expected.len());
        for (agent, numbers, usd) in expected {
            let row = agents.iter().find(|u| u.agent.as_deref() == Some(agent)).unwrap();
            assert_eq!(n(row), numbers, "{agent}");
            assert!(row.at_api_rates.is_some(), "{agent}: {row:?}");
            dollars(row.at_api_rates, usd);
        }

        let models = sum_by(&[By::Model]);
        let expected_models = [
            ("claude-opus-5-6", (3000, 3000, 400, 75, 2), Some(0.0164)),
            ("gpt-6.2-sol", (1000, 200, 100, 40, 1), Some(0.00267)),
            ("openai-codex/gpt-5.4-mini", (500, 100, 0, 20, 1), Some(0.0004725)),
            ("shop/no-price", (300, 0, 0, 30, 1), None),
            ("openai/gpt-6-luna", (800, 100, 20, 40, 1), Some(0.0001035)),
            ("shop/brand-new", (1000, 200, 0, 100, 1), Some(0.00325)),
            ("grok-4.7", (1000, 200, 0, 50, 1), Some(0.0024)),
        ];
        assert_eq!(models.len(), expected_models.len());
        for (model, numbers, usd) in expected_models {
            let row = models.iter().find(|u| u.model.as_deref() == Some(model)).unwrap();
            assert_eq!(n(row), numbers, "{model}");
            if let Some(usd) = usd { dollars(row.at_api_rates, usd); } else { assert_eq!(row.at_api_rates, None); }
        }
        let unknown = models.iter().find(|u| u.model.as_deref() == Some("shop/no-price")).unwrap();
        assert_eq!(unknown.no_price_for, ["shop/no-price"]);

        // shop = claude + codex + pi + opencode; bakery = agy + grok.
        let projects = sum_by(&[By::Project]);
        for (project, numbers, usd) in [("shop", (5600, 3400, 520, 205, 6), 0.019646), ("bakery", (2000, 400, 0, 150, 2), 0.00565)] {
            let row = projects.iter().find(|u| u.project.as_deref() == Some(project)).unwrap();
            assert_eq!(n(row), numbers, "{project}");
            dollars(row.at_api_rates, usd);
        }
        assert_eq!(projects.len(), 2);

        // 22 December has only claude's first reply; every other complete reply is on 23 December here.
        let days = sum_by(&[By::Day]);
        for (day, numbers, usd) in [("2026-12-22", (1000, 2000, 300, 50, 1), 0.0072), ("2026-12-23", (6600, 1800, 220, 305, 7), 0.018096)] {
            let row = days.iter().find(|u| u.day.as_deref() == Some(day)).unwrap();
            assert_eq!(n(row), numbers, "{day}");
            dollars(row.at_api_rates, usd);
        }
        assert_eq!(days.len(), 2);

        let answer = told(2, &[By::Agent], &own, NOW, NOW, &zone, None).unwrap();
        dollars(answer.at_api_rates, 0.025296);
        assert_eq!(answer.no_price_for, ["shop/no-price"]);
        assert_eq!(answer.without.as_deref(), Some("Without shop/no-price: no price known."));
        assert_eq!(answer.own_prices.as_deref(), Some("Your own price for shop/brand-new."));
        for (agent, usd, replies) in [("opencode", 0.09, 1), ("pi", 0.015, 2)] {
            let cost = answer.own_cost.iter().find(|c| c.from == agent).unwrap();
            dollars(Some(cost.usd), usd);
            assert_eq!(cost.replies, replies);
        }

        // Finish the line still being written: only that reply is added; none already kept moves or repeats.
        std::fs::OpenOptions::new().append(true).open(&claude_file).unwrap().write_all(format!("{}\n", &third[split..]).as_bytes()).unwrap();
        count(&kept, discover(), 2, NOW, &zone).unwrap();
        let after = sum_by(&[By::Agent]);
        let changed = after.iter().find(|u| u.agent.as_deref() == Some("claude")).unwrap();
        assert_eq!(n(changed), (3500, 3000, 400, 85, 3));
        dollars(changed.at_api_rates, 0.0186);
        for before in agents.iter().filter(|u| u.agent.as_deref() != Some("claude")) {
            assert_eq!(after.iter().find(|u| u.agent == before.agent), Some(before));
        }
        let answer = told(2, &[By::Agent], &own, NOW, NOW, &zone, None).unwrap();
        dollars(answer.at_api_rates, 0.027496);
        let days = sum_by(&[By::Day]);
        dollars(days.iter().find(|u| u.day.as_deref() == Some("2026-12-23")).unwrap().at_api_rates, 0.020296);
    }
}
