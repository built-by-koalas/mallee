//! "Stop all agents": from here on mallee starts and sends nothing by itself in a project, or on this computer, until a person lifts it.
//! One file that every mallee reads each time, so that it holds for those that are open, those opened later, and after a
//! restart. Written before anything is interrupted. What begins something asks `of` (an agent) or `over` (a folder); the
//! queues and reports ask by `acts::why_held`.
use crate::{acts, alone, mux, remote::machine as hosts, sub};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The end of what is said of what waits: `acts::WAITS`, for a person's own words let that one agent go on.
pub const HELD: &str = "All agents are stopped. Until the stop is lifted, it waits until you send something.";
pub const REFUSED: &str = "All agents are stopped, by the person. Nothing was sent or started. Only they lift the stop: end your turn, and don't try again.";

/// Everything on this computer, as a place.
pub const EVERYWHERE: &str = "";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Halt {
    /// the project, as `place`, or `EVERYWHERE`
    pub place: String,
    /// when, in ms since 1970
    pub at: u64,
}

/// Who has an agent begin something. Asked for wherever words are typed or an agent is started, with nothing taken for granted.
#[derive(Clone, Copy, Debug)]
pub enum Who {
    /// a person, by what they pressed at this time (`acts::now`): a stop that came after that holds it
    Person(u128),
    /// mallee by itself, or an agent
    Itself,
}

impl Who {
    pub fn now() -> Self { Self::Person(acts::now()) }
    /// Of a command: an agent's, or a person's.
    pub(crate) fn of_command() -> Self { if by_agent() { Self::Itself } else { Self::now() } }

    fn may(self, halt: Option<Halt>) -> Result<(), String> {
        match (halt, self) {
            (None, _) => Ok(()),
            (Some(halt), Self::Person(at)) if at > u128::from(halt.at) => Ok(()),
            (_, Self::Person(_)) => Err(acts::STOPPED_FIRST.into()),
            (_, Self::Itself) => Err(HELD.into()),
        }
    }

    /// What they sent this agent went: it alone goes on. Not before that, or its queue would go though they sent nothing.
    pub(crate) fn went(self, pane: &str) { if let Self::Person(at) = self { let_go(pane, at); } }
}

/// Asked right before words are typed to this agent, and once more before their Enter.
pub(crate) fn may(pane: &str, who: Who) -> Result<(), String> { who.may(of(pane)) }

/// Asked right before an agent is started in this folder.
pub(crate) fn may_start(dir: &str, who: Who) -> Result<(), String> { who.may(over(dir)) }

fn file() -> PathBuf { crate::config_file("stopped.json") }

fn now() -> u64 { u64::try_from(acts::now()).unwrap_or(u64::MAX) }

/// What is stopped now. A file that can't be read stops everything: in doubt nothing begins, and lifting that is one press.
pub fn all() -> Vec<Halt> {
    // (as of its last change: an agent let go of in an earlier stop isn't free of this one)
    let since = || std::fs::metadata(file()).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let doubt = || vec![Halt { place: EVERYWHERE.into(), at: since().and_then(|t| u64::try_from(t.as_millis()).ok()).unwrap_or(0) }];
    match std::fs::read(file()) {
        Ok(text) => serde_json::from_slice(&text).unwrap_or_else(|_| doubt()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(_) => doubt(),
    }
}

/// The project a folder is in: the same for all its worktrees. None where nobody can say: a folder that is gone or not known,
/// or a repository that git doesn't read.
pub fn place(dir: &str) -> Option<String> {
    // (a folder stays in its project; the screen's thread asks too)
    static KNOWN: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    // (git would answer for the folder mallee runs in)
    if dir.is_empty() { return None; }
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(place) = known().get(dir).filter(|_| Path::new(dir).is_dir()) { return Some(place.clone()); }
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(["rev-parse", "--path-format=absolute", "--git-common-dir"]).output().ok()?;
    let git = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let found = |path: &str| Path::new(path).canonicalize().ok().map(|p| p.to_string_lossy().into_owned());
    if !out.status.success() || git.is_empty() {
        // (its .git leads nowhere, or is another user's)
        if Path::new(dir).ancestors().any(|d| d.join(".git").symlink_metadata().is_ok()) { return None; }
        // (no repository yet: it can become one. Each such folder is a place of its own, those in it too)
        return found(dir);
    }
    let place = found(&git)?;
    known().insert(dir.to_string(), place.clone());
    Some(place)
}

/// The stop that is over this folder.
pub fn over(dir: &str) -> Option<Halt> {
    let all = all();
    // (the later one: words sent to an agent between the two don't free it of the second)
    let mut over: Vec<_> = all.iter().filter(|h| h.place == EVERYWHERE).collect();
    if over.len() < all.len() {
        let place = place(dir);
        // (gone since: nobody can say that it is another project's)
        over.extend(all.iter().filter(|h| h.place != EVERYWHERE && place.as_ref().is_none_or(|p| *p == h.place)));
    }
    over.into_iter().max_by_key(|h| h.at).cloned()
}

/// Where an agent is. (a helper on another machine is of the project its pane is in here)
fn folder(pane: &str) -> String {
    let own = Some(mux::tagged(pane, "worktree")).filter(|w| !w.is_empty() && mux::tagged(pane, "machine").is_empty());
    own.unwrap_or_else(|| mux::cwd(pane))
}

/// The stop that holds this agent. Not one a person wrote to since. Nor a factory run's: it finishes its step, and the run
/// waits before the next.
pub fn of(pane: &str) -> Option<Halt> {
    if pane.is_empty() || all().is_empty() || !mux::tagged(pane, "factory").is_empty() { return None; }
    let halt = over(&folder(pane))?;
    let let_go = mux::tagged(pane, "let_go").parse::<u64>().is_ok_and(|at| at > halt.at && at <= now());
    (!let_go).then_some(halt)
}

/// For what one agent sends another, or mallee for it.
pub(crate) fn may_begin(pane: &str) -> Result<(), String> { if of(pane).is_some() { Err(REFUSED.into()) } else { Ok(()) } }

/// A person sent this agent something at `since` (`acts::now`): it alone goes on. One sent before the stop, and typed since,
/// frees nothing.
pub(crate) fn let_go(pane: &str, since: u128) {
    let all = all();
    if all.is_empty() { return; }
    mux::tag(pane, "let_go", &since.to_string());
    mux::untag(pane, "broken_off");
    if all.iter().all(|h| u128::from(h.at) < since) { unmark(pane, &all); }
}

/// The agents a stop is over, those of a factory run too.
fn members(halt: &Halt, panes: Vec<mux::Pane>) -> Vec<mux::Pane> {
    let there = |p: &mux::Pane| halt.place == EVERYWHERE || place(&folder(&p.id)).is_none_or(|of| of == halt.place);
    panes.into_iter().filter(|p| !p.agent.is_empty() && there(p)).collect()
}

/// The mark of a Stop on each agent there: a mallee from before this one, still open, holds its queues by that alone.
/// One that a person stopped for itself keeps its own, for it stays stopped once this is lifted.
// ponytail: an agent such a mallee starts later has none
fn mark(halt: &Halt, before: &[Halt]) {
    for p in members(halt, mux::all_panes()).iter().filter(|p| p.factory.is_empty()) {
        if of(&p.id).is_some() && (!acts::stopped(&p.id) || ours(&p.id, before)) { acts::mark_held(&p.id, halt.at.into()); }
    }
}

fn ours(pane: &str, halts: &[Halt]) -> bool { halts.iter().any(|h| h.at > 0 && acts::held_at(pane) == u128::from(h.at)) }

fn unmark(pane: &str, halts: &[Halt]) { if ours(pane, halts) { mux::untag(pane, "held"); } }

/// Whether an agent runs this command, and not a person.
// ponytail: by what mallee gave it. One that hides that is not kept out: it may run any command as it is
pub fn by_agent() -> bool {
    std::env::var_os("MALLEE_REVIEW_AGENT").is_some_and(|v| !v.is_empty()) || Some(mux::here()).is_some_and(|p| !p.is_empty() && !mux::tagged(&p, "agent").is_empty())
}

/// Before a command has an agent begin something: an agent's is refused, a person's may, and lets that one go on once it `went`.
pub(crate) fn asked(pane: &str) -> Result<Who, String> {
    let who = Who::of_command();
    if matches!(who, Who::Itself) { may_begin(pane)?; }
    Ok(who)
}

/// Read, changed and written with nobody between, and never seen half written. What it was before.
fn change(with: impl FnOnce(&mut Vec<Halt>)) -> Result<Vec<Halt>, String> {
    use std::io::Write;
    let (file, wrong) = (file(), |e: std::io::Error| format!("The stop couldn't be written down: {e}"));
    let dir = file.parent().ok_or("No folder for it")?;
    std::fs::create_dir_all(dir).map_err(wrong)?;
    let lock = std::fs::File::options().write(true).create(true).truncate(false).open(dir.join("stopped.lock")).map_err(wrong)?;
    lock.lock().map_err(wrong)?;
    let before = all();
    let mut all = before.clone();
    with(&mut all);
    if all.is_empty() {
        return match std::fs::remove_file(&file) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(wrong(e)), _ => Ok(before) };
    }
    let mut new = tempfile::NamedTempFile::new_in(dir).map_err(wrong)?;
    new.write_all(&serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(wrong)?;
    new.as_file().sync_all().map_err(wrong)?;
    new.persist(&file).map(|_| before).map_err(|e| wrong(e.error))
}

/// mallee begins nothing by itself there from the moment this returns.
pub fn begin(place: &str) -> Result<Halt, String> {
    let halt = Halt { place: place.into(), at: now() };
    let before = change(|all| { all.retain(|h| h.place != place); all.push(halt.clone()); })?;
    mark(&halt, &before);
    Ok(halt)
}

/// What waited may go. A stop of everything and one of a project are two: each is lifted for itself.
pub fn lift(place: &str) -> Result<(), String> { lift_where(place, None) }

/// Only the one that was shown: one begun anew meanwhile stands.
pub fn lift_shown(place: &str, at: u64) -> Result<(), String> { lift_where(place, Some(at)) }

fn lift_where(place: &str, at: Option<u64>) -> Result<(), String> {
    let it = |h: &Halt| h.place == place && at.is_none_or(|at| h.at == at);
    let mut lifted = change(|all| all.retain(|h| !it(h)))?;
    lifted.retain(it);
    if at.is_some() && lifted.is_empty() { return Err(ANOTHER.into()); }
    // (killed before this, an agent stays stopped as by its own Stop: a person's words end that)
    if !lifted.is_empty() {
        for p in mux::all_panes() {
            unmark(&p.id, &lifted);
            if of(&p.id).is_none() { mux::untag(&p.id, "broken_off"); }
        }
    }
    // (those that another stop is over still)
    for h in all() { mark(&h, &[]); }
    Ok(())
}

/// How an agent that was at work, or asked, stands after the stop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Rests,
    /// a question stands there, which no key of ours may answer: it stays open
    Asks,
    /// a factory run's agent, at work on its step: the run waits before the next
    Step,
    /// it didn't stop, and why where that is known, else ""
    Works(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stood {
    pub pane: String,
    pub name: String,
    pub agent: String,
    /// its thread as the browser names it, "" where that isn't known
    #[serde(default)]
    pub thread: String,
    pub how: How,
}

impl Stood {
    fn of(p: &mux::Pane, how: How) -> Self {
        let thread = if p.conversation().is_empty() { String::new() } else { format!("{}:{}", p.agent, p.conversation()) };
        Self { pane: p.id.clone(), name: p.actor().into(), agent: p.agent.clone(), thread, how }
    }
}

/// What a stop of this place would meet now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Met {
    pub place: String,
    /// every agent there, by its pane, process and thread
    pub agents: Vec<(String, u32, String)>,
    /// at work, those of a factory run aside
    pub works: usize,
    /// agents of factory runs at work on a step, and of how many runs
    pub steps: usize,
    pub runs: usize,
    pub asks: Vec<Stood>,
    /// tasks kept for helpers, and each agent's in its words
    pub tasks: usize,
    pub kept: Vec<String>,
    /// broken off by the stop that is over them, and not written to since
    pub broken_off: usize,
    /// of those, to how many "Go on" would go once this stop is lifted
    pub goes_on: usize,
    /// servers and tests: they go on
    pub jobs: Vec<String>,
    /// since when it is stopped
    pub stopped: Option<u64>,
}

impl Met {
    /// These very agents, as many at work and with as much kept: who closes them has seen no others.
    pub fn stamp(&self) -> String {
        let mut all: Vec<String> = self.agents.iter().map(|(id, pid, thread)| format!("{id}.{pid}.{thread}")).collect();
        all.sort();
        let mut kept = self.kept.clone();
        kept.sort();
        format!("{} {} {} {}", all.join(" "), self.works, self.steps, kept.join(" "))
    }
}

/// One for everything on this computer, then one for each project with an agent, or with a stop over it. Looks only.
pub fn look() -> Result<Vec<Met>, String> {
    let panes: Vec<_> = mux::try_all_panes()?.into_iter().filter(|p| !p.agent.is_empty()).collect();
    let seen: Vec<(Option<String>, Option<How>)> = std::thread::scope(|s| {
        let looks: Vec<_> = panes.iter().map(|p| s.spawn(move || (place(&folder(&p.id)), how(p)))).collect();
        looks.into_iter().map(|l| l.join().unwrap_or_default()).collect()
    });
    let (halts, jobs) = (all(), crate::jobs::list().unwrap_or_default());
    let mut places: Vec<String> = seen.iter().filter_map(|(place, _)| place.clone()).chain(halts.iter().map(|h| h.place.clone())).filter(|p| p != EVERYWHERE).collect();
    places.sort();
    places.dedup();
    places.insert(0, EVERYWHERE.into());
    Ok(places.into_iter().map(|at| {
        // (one whose project nobody knows is stopped with each: `members`)
        let there = |of: &Option<String>| at == EVERYWHERE || of.as_ref().is_none_or(|of| *of == at);
        let mut met = Met { stopped: halts.iter().find(|h| h.place == at).map(|h| h.at), ..Default::default() };
        let mut runs = std::collections::BTreeSet::new();
        for (p, (seen_in, how)) in panes.iter().zip(&seen).filter(|(_, (of, _))| there(of)) {
            let kept = mux::tagged(&p.id, "pending");
            met.agents.push((p.id.clone(), p.pid, Stood::of(p, How::Rests).thread));
            met.kept.push(format!("{} {kept}", p.id));
            match how {
                Some(How::Works(_)) => met.works += 1,
                Some(How::Step) => { met.steps += 1; runs.insert(p.factory.clone()); }
                Some(How::Asks) => met.asks.push(Stood::of(p, How::Asks)),
                Some(How::Rests) | None => {}
            }
            met.tasks += usize::from(!kept.is_empty());
            if broken_off(p) {
                met.broken_off += 1;
                // (not one that another stop holds too, nor one at work or asking)
                let other = halts.iter().any(|h| h.place != at && (h.place == EVERYWHERE || Some(&h.place) == seen_in.as_ref()));
                met.goes_on += usize::from(how.is_none() && !other);
            }
        }
        met.runs = runs.len();
        met.jobs = jobs.iter().filter(|j| j.status.live() && there(&place(&j.run.wt))).map(|j| j.run.name.clone()).collect();
        met.place = at;
        met
    }).collect())
}

/// The very agent that this stop broke off, and nobody has written to since.
fn broken_off(p: &mux::Pane) -> bool { mux::tagged(&p.id, "broken_off") == broke(p) && of(&p.id).is_some() }

fn broke(p: &mux::Pane) -> String { format!("{}:{}", p.pid, p.conversation()) }

pub const CHANGED: &str = "Other agents work here by now. Nothing was closed.";

/// Ends every agent there, helpers before who started them, if they are still those of this `stamp`. The stop is written down
/// first, so that nobody starts another meanwhile, and stays. How many ended, and who runs on.
pub fn close_all(place: &str, stamp: &str) -> Result<(usize, Vec<Stood>), String> {
    let same = || Ok::<_, String>(look()?.iter().find(|m| m.place == place).is_some_and(|m| m.stamp() == stamp));
    if !same()? { return Err(CHANGED.into()); }
    let before = all().into_iter().any(|h| h.place == place);
    let halt = begin(place)?;
    let ends = || {
        if !same()? { return Err(CHANGED.into()); }
        Ok::<_, String>(members(&halt, mux::try_all_panes()?))
    };
    let mut panes = match ends() {
        Ok(panes) => panes,
        Err(e) => { if !before { lift(place)?; } return Err(e); }
    };
    let listed = panes.clone();
    panes.sort_by_key(|p| sub::under(&listed, &p.id).len());
    let (mut closed, mut left) = (0, Vec::<Stood>::new());
    for p in &panes {
        // (its helper runs on, and would have nobody)
        let done = if sub::under(&listed, &p.id).iter().any(|h| left.iter().any(|l| l.pane == h.id)) { Err("A helper of its still runs.".into()) }
            else { sub::may_end(p).and_then(|()| { mux::person_ends(p); sub::end_agent(p) }) };
        match done { Ok(()) => closed += 1, Err(why) => left.push(Stood::of(p, How::Works(why))) }
    }
    Ok((closed, left))
}

pub const ANOTHER: &str = "That stop isn't the one that stands now. Nothing was lifted.";

/// Lifts the stop that was shown (`at`), and tells those that it broke off to go on, by the word of the person who pressed it.
/// How many were told, and why another wasn't.
pub fn lift_and_go_on(place: &str, at: u64, who: Who) -> Result<(usize, Vec<String>), String> {
    let halt = all().into_iter().find(|h| h.place == place && h.at == at).ok_or(ANOTHER)?;
    let theirs: Vec<_> = members(&halt, mux::try_all_panes()?).into_iter().filter(broken_off).collect();
    // (only who took the stop away tells anybody)
    lift_shown(place, at)?;
    let (theirs, others): (Vec<_>, Vec<_>) = theirs.into_iter().partition(|p| of(&p.id).is_none() && how(p).is_none());
    let told: Vec<Result<(), String>> = std::thread::scope(|s| {
        let tells: Vec<_> = theirs.iter().map(|p| s.spawn(move || sub::tell_by(p, "Go on", who).map_err(|e| format!("{}: {e}", p.actor())))).collect();
        tells.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("One of them couldn't be told.".into()))).collect()
    });
    let mut missed: Vec<String> = told.into_iter().filter_map(Result::err).collect();
    let reached = theirs.len() - missed.len();
    missed.extend(others.iter().map(|p| format!("{}: not told. It is stopped still, or it works or asks by now.", p.actor())));
    Ok((reached, missed))
}

/// How long agents are told to stop, one that starts meanwhile too. Who works on after that is named.
const WITHIN: Duration = Duration::from_secs(10);
/// For how long nobody may be at work before it counts as done: one can go on at once with words it was given before.
const QUIET: Duration = Duration::from_secs(2);

/// Stops the turns of all agents that a stop is over, once it is written down (`begin`). Off the screen's thread.
// ponytail: an agent that goes on by itself after this, as claude does when a command it left running ends, isn't stopped again:
// nobody can tell that from words a person typed into its own window. The lists show it at work
pub fn stop_work(halt: &Halt) -> Result<Vec<Stood>, String> {
    let began = Instant::now();
    let (mut worked, mut stood) = (began, BTreeMap::<String, Stood>::new());
    loop {
        let over = began.elapsed() >= WITHIN;
        let panes = match mux::try_all_panes() {
            Ok(panes) => members(halt, panes),
            // (with several mallees open one look fails now and then: looked again, a moment longer than the keys go)
            Err(_) if began.elapsed() < WITHIN + QUIET => { std::thread::sleep(Duration::from_millis(300)); continue; }
            Err(e) => {
                let last: Vec<String> = stood.values().map(Stood::said).collect();
                return Err(format!("Nobody can say how the agents stand now. {e} When they were last seen: {}", if last.is_empty() { "never".into() } else { last.join("; ") }));
            }
        };
        // (side by side, for one that starts this second is to be seen at once)
        let looks: Vec<Option<How>> = std::thread::scope(|s| {
            let looks: Vec<_> = panes.iter().map(|p| s.spawn(move || stands(p, !over))).collect();
            looks.into_iter().map(|l| l.join().unwrap_or_else(|_| Some(How::Works(String::new())))).collect()
        });
        for s in stood.values_mut() { s.how = How::Rests; }
        for (p, how) in panes.iter().zip(looks) {
            let Some(how) = how else { continue };
            if matches!(how, How::Works(_)) { worked = Instant::now(); }
            stood.insert(p.id.clone(), Stood::of(p, how));
        }
        if over || worked.elapsed() >= QUIET { return Ok(stood.into_values().collect()); }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// How it stands now, None at rest.
fn how(p: &mux::Pane) -> Option<How> {
    // (its hook can say that it works while its screen shows a question)
    let state = match sub::state(p) { sub::State::Working => sub::observe(p).0, state => state };
    if state == sub::State::Waiting { return Some(How::Asks); }
    let works = state == sub::State::Working || acts::works(p);
    if !p.factory.is_empty() { return works.then_some(How::Step); }
    if !(works || acts::just_sent(&p.id)) { return None; }
    // agy's menu at its limit
    if p.stream.is_empty() && mux::may_key(&p.id, &p.agent).is_err() { return Some(How::Asks); }
    Some(How::Works(String::new()))
}

/// The same after a stop: at work it is told to, if keys may still go (`press`), and looked at again.
fn stands(p: &mux::Pane, press: bool) -> Option<How> {
    let how = how(p);
    if !matches!(how, Some(How::Works(_))) { return how; }
    // (a person wrote to it since: it goes on)
    if of(&p.id).is_none() { return None; }
    if let Err(why) = mux::reach(&p.id) { return Some(How::Works(why)); }
    let refused = if press { tell_to_stop(p).err() } else { None };
    // (refused for what passes, or for a turn that has ended: the next look says)
    Some(How::Works(refused.filter(|why| why == UNREAD).unwrap_or_default()))
}

const UNREAD: &str = "Its screen can't be read.";

/// What another machine's mallee did when asked, or its exit code and why not.
type Did<T> = Result<T, (i32, String)>;
const OLDER: &str = "Its mallee is older and doesn't know the stop.";

/// Why another machine didn't do it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Undone {
    Not(String),
    /// the call was cut off: it may have done it
    Unsure(String),
}

impl Undone {
    pub fn stopping(&self, machine: &str) -> String {
        match self {
            Self::Not(why) => format!("{machine} was not stopped: {why}"),
            Self::Unsure(why) => format!("Nobody can say whether {machine} is stopped: {why}"),
        }
    }

    pub fn lifting(&self, machine: &str) -> String {
        match self {
            Self::Not(why) => format!("If {machine} is stopped, it still is: {why}"),
            Self::Unsure(why) => format!("Nobody can say whether {machine} is still stopped: {why}"),
        }
    }
}

/// What each other machine did, by its name.
type There<T> = Result<Vec<(String, Result<T, Undone>)>, String>;

/// The same asked of every other machine at once: of its whole mallee, or of the project whose folder here is `root`. Left out
/// is only one where the project just isn't. The word is one that an older mallee refuses: its `stop` would end every agent.
fn elsewhere<T: Send>(root: Option<&str>, ask: impl Fn(&dyn Fn(&[&str]) -> Did<String>) -> Did<T> + Sync) -> There<T> {
    let machines: Vec<_> = hosts::list()?.into_iter().filter(|m| m.name != mallee_machines::LOCAL).collect();
    if machines.is_empty() { return Ok(vec![]); }
    let project = root.map(|root| hosts::project_guard(root).map(|guard| (root, guard))).transpose()?;
    let one = &|m: &mallee_machines::machines::Machine| {
        let there = match &project {
            None => Ok((String::new(), false)),
            Some((root, guard)) => hosts::folder_known(root, &m.name).and_then(|(dir, said)| Ok((format!("{}; {}; {guard}; ", hosts::PATH, hosts::cd(&dir)?), said))),
        };
        let (there, said) = match there { Ok(there) => there, Err(e) => return Some(Err(Undone::Not(e))) };
        // (a look takes as long as the stop goes on)
        let within = |words: &[&str]| if words.contains(&"look") { hosts::WITHIN * 2 } else { hosts::WITHIN };
        match ask(&|words| alone::line_on(m, &format!("{there}{}", alone::mallee_line(words)), within(words))) {
            Ok(did) => Some(Ok(did)),
            // the project isn't where it would be (`hosts::cd`), or no mallee is that could have it
            Err((2, _)) if project.is_some() && !said => None,
            Err((127, _)) if project.is_some() => None,
            Err((127, _)) => Some(Err(Undone::Not("mallee isn't found there.".into()))),
            Err((_, why)) if why.contains("unknown argument") => Some(Err(Undone::Not(OLDER.into()))),
            Err((_, why)) => Some(Err(match why.split_once(" What was sent ") {
                Some((why, rest)) if rest.starts_with(hosts::MAYBE_SENT) => Undone::Unsure(why.into()),
                _ => Undone::Not(why),
            })),
        }
    };
    Ok(std::thread::scope(|s| {
        let asked: Vec<_> = machines.iter().map(|m| (m, s.spawn(move || one(m)))).collect();
        asked.into_iter().filter_map(|(m, did)| Some((m.name.clone(), did.join().unwrap_or_else(|_| Some(Err(Undone::Unsure("It didn't answer.".into()))))?))).collect()
    }))
}

/// How the agents stand on one other machine that is stopped, or why nobody knows.
pub type Looked = Result<Vec<Stood>, String>;

/// Stops the other machines too. Written down there first, in a call of its own that doesn't take long.
pub fn stop_elsewhere(root: Option<&str>) -> There<Looked> {
    elsewhere(root, |mallee| {
        let halt = mallee(if root.is_some() { &["halt", "begin"] } else { &["halt", "begin", "--everywhere"] })?;
        let looked = mallee(&["halt", "look", halt.trim()]).map_err(|(_, why)| why);
        Ok(looked.and_then(|said| serde_json::from_str(said.trim()).map_err(|_| "Its answer can't be read.".into())))
    })
}

/// Lifts the stop on the other machines: whether there was one. One whose mallee is older had none.
pub fn lift_elsewhere(root: Option<&str>) -> There<bool> {
    let mut did = elsewhere(root, |mallee| mallee(if root.is_some() { &["halt", "lift"] } else { &["halt", "lift", "--everywhere"] }).map(|said| said.trim() == "true"))?;
    did.retain(|(_, did)| !matches!(did, Err(Undone::Not(why)) if why == OLDER));
    Ok(did)
}

/// `mallee halt <begin|look|lift>`, mallee to mallee: what the two above ask for on this machine.
pub fn there_command(args: &[String]) -> Result<(), String> {
    const USE: &str = "Stop all agents with mallee stop --work, and lift that with mallee lift. Nothing was changed.";
    let say = |what: Result<String, serde_json::Error>| what.map(|what| println!("{what}")).map_err(|e| e.to_string());
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["begin", ref which @ ..] => say(serde_json::to_string(&begin(&meant(which, USE)?)?)),
        ["look", halt] => say(serde_json::to_string(&stop_work(&serde_json::from_str(halt).map_err(|_| USE)?)?)),
        ["lift", ref which @ ..] => {
            by_a_person()?;
            let place = meant(which, USE)?;
            let was = all().iter().any(|h| h.place == place);
            if was { lift(&place)?; }
            say(serde_json::to_string(&was))
        }
        _ => Err(USE.into()),
    }
}

/// An agent lifts no stop.
fn by_a_person() -> Result<(), String> {
    // (a terminal that doesn't answer is no person)
    let here = mux::here();
    if !here.is_empty() { mux::try_tagged(&here, "agent")?; }
    if by_agent() { Err("Only the person lifts the stop. Nothing was changed.".into()) } else { Ok(()) }
}

/// The project's folder a command goes by on other machines, none for everything.
fn root_of(place: &str) -> Result<Option<String>, String> { if place == EVERYWHERE { Ok(None) } else { sub::root().map(Some) } }

/// The folder of a place's project, for who isn't in it. None: everything.
pub(crate) fn root_dir(place: &str) -> Option<String> {
    let path = Path::new(place);
    let dir = if path.file_name().is_some_and(|n| n == ".git") { path.parent().unwrap_or(path) } else { path };
    (place != EVERYWHERE).then(|| dir.to_string_lossy().into_owned())
}

/// A project as a person knows it: its main checkout's folder.
pub fn named(place: &str) -> String {
    let path = Path::new(place);
    let dir = if path.file_name().is_some_and(|n| n == ".git") { path.parent().unwrap_or(path) } else { path };
    dir.file_name().map_or_else(|| place.to_string(), |n| n.to_string_lossy().into_owned())
}

/// Which place a command means: the project it is run in, or everything.
fn meant(args: &[&str], usage: &str) -> Result<String, String> {
    match args {
        [] => place(&sub::root()?).ok_or("This folder is gone, or git can't read it.".into()),
        ["--everywhere"] => Ok(EVERYWHERE.into()),
        _ => Err(usage.into()),
    }
}

/// `mallee stop --work`: every agent rests, and stays.
pub fn stop_command(args: &[String]) -> Result<(), String> {
    const USE: &str = "mallee stop ends every agent mallee runs here. mallee stop --work [--everywhere] stops their work and leaves them open. Nothing was stopped.";
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let place = match args.iter().position(|a| *a == "--work") {
        Some(at) => meant(&[&args[..at], &args[at + 1..]].concat(), USE)?,
        None => return Err(USE.into()),
    };
    let halt = begin(&place)?;
    let (what, lift) = if place == EVERYWHERE { ("Everything on this computer".into(), "mallee lift --everywhere") } else { (named(&place), "mallee lift") };
    println!("{what} is stopped. mallee starts and sends nothing there by itself until you run: {lift}");
    let root = root_of(&place)?;
    let (stood, there) = std::thread::scope(|s| {
        let there = s.spawn(|| stop_elsewhere(root.as_deref()));
        (stop_work(&halt), there.join().unwrap_or_else(|_| Err("They didn't answer.".into())))
    });
    if let Ok(stood) = &stood { for s in stood { println!("  {}", s.said()); } }
    match there {
        Err(why) => println!("Other machines were not stopped: {why}"),
        Ok(there) => for (machine, did) in there {
            match did {
                Err(no @ Undone::Not(_)) => println!("{}", no.stopping(&machine)),
                Err(no) => println!("{} Run this again, or {lift} to lift it.", no.stopping(&machine)),
                Ok(Err(why)) => println!("{machine} is stopped too. Nobody can say who still works there: {why}"),
                Ok(Ok(stood)) => {
                    println!("{machine} is stopped too.");
                    for s in stood { println!("  {}", s.said()); }
                }
            }
        },
    }
    stood.map(|_| ())
}

/// `mallee lift`, a person's alone.
pub fn lift_command(args: &[String]) -> Result<(), String> {
    by_a_person()?;
    let place = meant(&args.iter().map(String::as_str).collect::<Vec<_>>(), "mallee lift [--everywhere]")?;
    let all = all();
    let everything = "Everything on this computer is stopped. To lift that: mallee lift --everywhere";
    let (here, under) = (all.iter().any(|h| h.place == place), place != EVERYWHERE && all.iter().any(|h| h.place == EVERYWHERE));
    if here {
        lift(&place)?;
        if under { println!("{} was lifted. {everything}", named(&place)); } else {
            println!("Lifted. What waited goes now. The agents that were stopped rest until you write to them.");
            for h in all.iter().filter(|h| h.place != place) { println!("{} is still stopped.", named(&h.place)); }
        }
    }
    // (one that wasn't reached then is lifted by the same words again, with nothing stopped here any more)
    let mut there = false;
    match lift_elsewhere(root_of(&place)?.as_deref()) {
        Err(why) => println!("Other machines were not asked: {why}"),
        Ok(asked) => for (machine, did) in asked {
            match did {
                Ok(was) => if was { there = true; println!("{machine} was lifted too."); },
                Err(no) => println!("{} Run this again to lift it.", no.lifting(&machine)),
            }
        },
    }
    if here || there { Ok(()) } else { Err(if under { everything } else { "Nothing is stopped here." }.into()) }
}

impl Stood {
    /// In a list, to a person.
    pub fn said(&self) -> String {
        let who = if self.name == self.agent { self.name.clone() } else { format!("{} ({})", self.name, self.agent) };
        match &self.how {
            How::Rests => format!("{who} stopped"),
            How::Asks => format!("{who} asks something: its question stays open"),
            How::Step => format!("{who} finishes its step, then the factory run waits"),
            How::Works(why) => format!("{who} still works. {why}").trim_end().into(),
        }
    }
}

/// Under the lock that words are typed under, and looked at again there: it can ask by now, or a person have written to it.
fn tell_to_stop(p: &mux::Pane) -> Result<(), String> {
    let input = mux::queued_input(&p.id)?;
    let panes = mux::try_all_panes()?;
    let live = p.current(&panes)?;
    if sub::observe(live).0 == sub::State::Waiting || of(&live.id).is_none() { return Ok(()); }
    let stopped = || mux::tag(&live.id, "broken_off", &broke(live));
    if !live.stream.is_empty() { return sub::interrupt(live).map(|()| stopped()); }
    if mux::capture(&live.id).trim().is_empty() { return Err(UNREAD.into()); }
    acts::stop(&live.id, &live.agent)?;
    stopped();
    drop(input);
    if live.agent == "claude" { let live = live.clone(); std::thread::spawn(move || acts::rests_after_stop(&live)); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In a process of its own, for its settings are another folder.
    #[test]
    fn a_stop_is_of_a_project_with_all_its_worktrees_and_of_nothing_else() {
        const NAME: &str = "halt::tests::a_stop_is_of_a_project_with_all_its_worktrees_and_of_nothing_else";
        if std::env::var_os("MALLEE_HALT_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", NAME, "--nocapture"])
                .env("MALLEE_HALT_TEST", home.path()).env("HOME", home.path()).env("XDG_CONFIG_HOME", home.path())
                // (a stop marks the agents there are: never those of whoever runs this)
                .env("XDG_DATA_HOME", home.path()).env("TMUX_TMPDIR", home.path()).env("MALLEE_MUX_TMUX_SOCKET", home.path().join("mux"))
                .env_remove("TMUX").env_remove("TMUX_PANE").env_remove("MALLEE_MUX").output().unwrap();
            assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        let home = PathBuf::from(std::env::var("MALLEE_HALT_TEST").unwrap());
        let git = |dir: &str, args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(home.join(dir))
            .args(["-c", "user.name=a", "-c", "user.email=a@example.invalid"]).args(args).output().unwrap().status.success(), "{args:?}");
        for dir in ["shop/src", "garden"] { std::fs::create_dir_all(home.join(dir)).unwrap(); }
        for dir in ["shop", "garden"] { git(dir, &["init", "-q"]); git(dir, &["commit", "-q", "--allow-empty", "-m", "a"]); }
        git("shop", &["worktree", "add", "-q", "../shop.hold"]);
        let at = |dir: &str| home.join(dir).to_string_lossy().into_owned();
        let stopped = || ["shop", "shop/src", "shop.hold", "garden", "gone"].map(|d| over(&at(d)).is_some());
        assert_eq!(stopped(), [false; 5]);
        let shop = place(&at("shop.hold")).unwrap();
        begin(&shop).unwrap();
        assert_eq!(stopped(), [true, true, true, false, true], "a folder that is gone can have been of it");
        // nor does anybody know whose these are: no folder at all, and a worktree whose repository is gone
        std::fs::create_dir_all(home.join("lost/src")).unwrap();
        std::fs::write(home.join("lost/.git"), "gitdir: /nowhere/.git/worktrees/lost").unwrap();
        std::fs::create_dir(home.join("notes")).unwrap();
        assert_eq!([String::new(), at("lost"), at("lost/src"), at("notes")].map(|d| over(&d).is_some()), [true, true, true, false]);
        begin(EVERYWHERE).unwrap();
        assert_eq!(stopped(), [true; 5]);
        lift(&shop).unwrap();
        assert_eq!(stopped(), [true; 5]);
        lift(EVERYWHERE).unwrap();
        assert_eq!((stopped(), file().exists()), ([false; 5], false));
        // cut off in the middle, or of a later mallee
        std::fs::write(file(), "[{").unwrap();
        assert_eq!(stopped(), [true; 5]);
        assert!(all()[0].at > 0, "an agent let go of before that isn't free of it");
        lift(EVERYWHERE).unwrap();
        assert_eq!(stopped(), [false; 5]);
    }

    /// `Who::now` says that a person pressed something this moment. The compiler can't see one that says so of what comes by itself:
    /// whoever adds a caller looks here, and says whose press it is.
    #[test]
    fn who_says_that_a_person_pressed_something_now_is_known() {
        let mut says = BTreeMap::new();
        let mut folders = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = folders.pop() {
            for file in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()) {
                if file.is_dir() { folders.push(file); continue; }
                let name = file.file_name().unwrap().to_string_lossy().into_owned();
                if !name.ends_with(".rs") || name == "plan_comments.rs" { continue; }
                let text = std::fs::read_to_string(&file).unwrap();
                let n = text.split("\nmod tests {").next().unwrap().matches("Who::now()").count();
                if n > 0 { says.insert(name, n); }
            }
        }
        // a start from the screen, a stopped protocol thread taken up from it (the person's pick or words), and a model
        // typed; `mallee sub start`; a lift, in the terminal or on the page; the offer
        // after a restart, answered by a key in the person's terminal (back.rs) or by a press on the page (web.rs' second)
        assert_eq!(says, BTreeMap::from([("back.rs".into(), 1), ("session.rs".into(), 3), ("stop_all.rs".into(), 1), ("sub.rs".into(), 1), ("web.rs".into(), 2)]));
    }
}
