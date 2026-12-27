//! A run: its saved state, readable by any process, and the calls that start, answer and stop it.
//!
//! One process of Mallee's own carries a run (`carry`), started as `mallee run` starts a job, so closing an
//! app stops nothing. It holds the run's owner lock for as long as it lives. Every change to the state, its
//! own and an answer's, is one read, change and rename under the state lock.
use super::{Choice, Preview, list, preview};
use crate::session::now;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};

/// How long a process just launched has to take the owner lock before it counts as gone.
const LAUNCH_S: i64 = 15;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    /// The run's own thread: `factory:<id>`. Its steps' subs are nested under it.
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_thread: Option<crate::api::ThreadKey>,
    /// Grows with every change
    pub revision: u64,
    /// What was started, frozen: the workflow, input, base, host and branch.
    pub setup: Preview,
    /// The project's review rules at the base commit
    pub rules: String,
    /// The Mallee version that started it
    pub mallee: String,
    /// The project's main checkout
    pub root: String,
    /// Where it works, once made. For a review, the checkout it was started in.
    pub worktree: Option<String>,
    /// The commit its evidence is about
    pub head: Option<String>,
    pub state: RunState,
    pub active_seconds: u64,
    pub limit_seconds: u64,
    pub returns_used: u32,
    pub returns_allowed: u32,
    /// The current step's id. None while the worktree is readied and once it is over.
    pub at: Option<String>,
    pub steps: Vec<RunStep>,
    /// The worktree's setup, when the project has one
    pub prepared: Vec<Evidence>,
    /// What it asks the person now
    pub ask: Option<Ask>,
    pub answered: Vec<Answered>,
    /// Blockers earlier reviews found, for the person to confirm fixed at the last approval
    pub fixed: Vec<Finding>,
    /// The reviewer's reading path
    pub path: Vec<ReadingStop>,
    /// The pull request's text, to copy, once it is ready
    pub pr_draft: Option<String>,
    pub started: i64,
    pub changed: i64,
    /// Why the current step runs again, told to the one who does it
    pub(super) returned: Option<String>,
    /// How the change edits what checks it, and whether the person let it
    pub(super) own_checks: Option<OwnChecks>,
    pub(super) stop: bool,
    pub(super) launched: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunState {
    /// making the worktree and running its setup
    Preparing,
    Working,
    /// an ask of its own (`Run::ask`), or one of a sub's (its attempt is `Asking`)
    NeedsYou,
    /// It cannot be seen whether its work goes on. Nothing new starts until it can.
    Unknown { why: String },
    Stopping,
    Stopped { why: String },
    /// `Ready for PR`, `Reviewed` or `Reviewed with findings`
    Finished { ends: String },
}

impl RunState {
    pub fn over(&self) -> bool { matches!(self, Self::Stopped { .. } | Self::Finished { .. }) }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunStep {
    pub id: String,
    /// why it does not run
    pub skipped: Option<String>,
    /// its last attempt passed, and nothing it rests on has changed since
    pub passed: bool,
    pub attempts: Vec<Attempt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    /// from 1
    pub number: u32,
    pub sub: Option<Sub>,
    pub state: AttemptState,
    /// its result in one line
    pub line: String,
    pub started: i64,
    pub ended: Option<i64>,
    /// lines it changed
    pub added: u64,
    pub removed: u64,
    pub evidence: Vec<Evidence>,
    /// the branch's commit as it began
    pub(super) from: Option<String>,
    /// the review it files findings in
    pub(super) review: Option<String>,
    /// for a review of a checkout or a range, what that was as it began
    pub(super) seen: Option<String>,
    /// for a step that only reads, the checkout as it began
    pub(super) before: Option<Checkout>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Checkout {
    pub branch: String,
    pub head: String,
    /// a hash of each file that is not as the commit has it
    pub files: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptState {
    /// saved before its sub is started
    Launching,
    Working,
    /// the sub asks something: answer it there, as any sub's
    Asking,
    /// the agent is done, and its gate is being judged
    Checking,
    /// waits on `Run::ask`
    Waiting,
    Passed,
    Failed,
    /// no verdict: proof is missing, or something other than the work broke
    Inconclusive,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sub {
    pub name: String,
    /// None until it is known to have started
    pub pane: Option<String>,
    /// The agent's own session id, once known: opens its thread when its pane is gone
    pub conversation: Option<String>,
    pub choice: Choice,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Evidence {
    /// a command Mallee ran
    Command {
        /// its name under [checks], or `setup`
        name: String,
        argv: Vec<String>,
        host: String,
        folder: String,
        commit: String,
        /// None when it was ended by a signal or its time limit
        exit: Option<i32>,
        /// how many tests its output says ran. None when it gives no count.
        tests: Option<u64>,
        /// what this command should have done: a regression should fail on the base
        expected: bool,
        seconds: u64,
        /// the end of its output, redacted
        excerpt: String,
        /// all of its output, redacted
        log: String,
    },
    Note { slug: String, version: i64 },
    /// a pass of its own over `commit`, and any uncommitted changes when a checkout is reviewed
    Review { slug: String, commit: String, findings: usize, blockers: usize, warnings: usize },
    /// a transcript, screenshot or recording the agent left in the run's own folder
    File { path: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OwnChecks { pub files: Vec<String>, pub hash: String, pub allowed: bool }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding { pub review: String, pub file: String, pub line: u64, pub what: String }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadingStop { pub file: String, pub line: u64, pub why: String }

/// What a question is bound to. An answer to any other is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskKey {
    pub run: String,
    pub step: String,
    pub attempt: u32,
    /// a hash of what was shown: the question, the commit, the plan's version, the findings
    pub inputs: String,
}

impl std::fmt::Display for AskKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}/{}/{}", self.run, self.step, self.attempt, self.inputs)
    }
}

impl std::str::FromStr for AskKey {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("{s:?} is no question's key: <run>/<step>/<attempt>/<inputs>");
        let [run, step, attempt, inputs] = s.split('/').collect::<Vec<_>>()[..] else { return Err(bad()) };
        Ok(AskKey { run: run.into(), step: step.into(), attempt: attempt.parse().map_err(|_| bad())?, inputs: inputs.into() })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub key: AskKey,
    pub kind: AskKind,
    pub title: String,
    pub question: String,
    /// None when only the person can say
    pub recommend: Option<Pick>,
    pub why: String,
    /// `Plan v2`, `head 3f9e1c2`
    pub bound: Vec<String>,
    /// the change to look at, for `Checks`
    pub diff: Option<String>,
    /// `diff` is not the whole of it: no yes is offered
    #[serde(default)]
    pub cut: bool,
    /// what the answer is about, in the words of those who wrote it
    #[serde(default)]
    pub pieces: Vec<Piece>,
    pub options: Vec<Choose>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece { pub what: PieceKind, pub text: String }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceKind { Plan, Fixed, Warnings, Artifact }

impl PieceKind {
    /// Mallee's own line over it: whose words these are.
    pub fn title(self) -> &'static str {
        match self {
            Self::Artifact => "Artifact supplied by the app",
            Self::Plan => "The plan, in the agent's words",
            Self::Fixed => "What a review found and a yes calls fixed, the first line of each, in the reviewer's words",
            Self::Warnings => "What the review left open, in the reviewer's words",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskKind {
    /// a person's gate
    Approve,
    /// a judgment its agent could not settle
    Judge,
    /// the automatic returns are used
    Returns,
    /// the active time is used
    Time,
    /// the change edits what checks it
    Checks,
    /// proof is missing, or something other than the work broke
    Paused,
    /// a launch was cut off, and may or may not have happened
    Launch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choose {
    pub pick: Pick,
    pub label: String,
    pub consequence: String,
    pub needs_reason: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick { Approve, SendBack, Yes, No, Allow, Again, Stop }

impl std::str::FromStr for Pick {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        serde_json::from_value(s.into()).map_err(|_| format!("no option {s:?}: one of approve, send_back, yes, no, allow, again, stop"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub key: AskKey,
    pub title: String,
    pub pick: Pick,
    pub reason: String,
    pub at: i64,
    /// where mallee was told so: a note, not a proof of who it was. None in runs from before 0.6.0
    #[serde(default)]
    pub from: Option<Screen>,
    /// what the question was about: its `Ask::bound`
    #[serde(default)]
    pub bound: Vec<String>,
}

/// The person's own screen an answer was given on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Screen { Terminal, Browser, Api }

/// Why an answer was not taken. Nothing changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerError {
    /// it answers a question no longer asked: what is asked now
    Stale { now: Option<Box<Ask>> },
    /// the run's host cannot carry it on
    Offline(String),
    Other(String),
}

impl std::fmt::Display for AnswerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stale { now: None } => write!(f, "This was already answered, or is no longer asked. Nothing was sent"),
            Self::Stale { now: Some(a) } => write!(f, "What you saw has changed. Nothing was sent. Asked now: {} ({})", a.question, a.bound.join(", ")),
            Self::Offline(why) => write!(f, "{why}. Nothing was sent"),
            Self::Other(why) => f.write_str(why),
        }
    }
}

impl Run {
    pub(super) fn index(&self) -> Option<usize> { self.steps.iter().position(|s| Some(&s.id) == self.at.as_ref()) }

    /// The attempt under way, or the last one of the current step.
    pub fn attempt(&self) -> Option<&Attempt> { self.steps[self.index()?].attempts.last() }

    pub(super) fn attempt_mut(&mut self) -> Option<&mut Attempt> {
        let i = self.index()?;
        self.steps[i].attempts.last_mut()
    }
}

/// A run's folder: run.json, its locks and its logs. In the repository's git folder, so nothing shows in git status.
#[derive(Clone)]
pub(super) struct Store { pub dir: PathBuf }

/// A file written whole or not at all, and on disk before anything it speaks of is launched.
pub(super) fn whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut next = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(path)).map_err(fail)?;
    std::io::Write::write_all(&mut next, bytes).map_err(fail)?;
    next.as_file().sync_all().map_err(fail)?;
    next.persist(path).map_err(|e| fail(e.error)).map(|_| ())
}

/// Secrets out of every word a person, an agent or a command put in. What was started from the project's own
/// file stays as it is committed there.
fn scrub(run: &mut Run) {
    let clean = |s: &mut String| *s = super::proof::redact(s);
    clean(&mut run.setup.input.goal);
    if let RunState::Unknown { why } | RunState::Stopped { why } = &mut run.state { clean(why); }
    run.returned.iter_mut().chain(&mut run.pr_draft).for_each(clean);
    for a in run.steps.iter_mut().flat_map(|s| &mut s.attempts) { clean(&mut a.line); }
    for e in run.prepared.iter_mut().chain(run.steps.iter_mut().flat_map(|s| &mut s.attempts).flat_map(|a| &mut a.evidence)) {
        if let Evidence::Command { excerpt, .. } = e { clean(excerpt); }
    }
    for p in &mut run.path { clean(&mut p.why); clean(&mut p.file); }
    for f in &mut run.fixed { clean(&mut f.what); clean(&mut f.file); }
    for a in &mut run.answered { std::iter::once(&mut a.reason).chain(&mut a.bound).for_each(clean); }
    if let Some(a) = &mut run.ask {
        for s in [&mut a.title, &mut a.question, &mut a.why].into_iter().chain(&mut a.diff).chain(&mut a.bound).chain(a.pieces.iter_mut().map(|p| &mut p.text)) { clean(s); }
    }
}

/// Git's common folder, found by reading files alone.
fn common(dir: &Path) -> Result<PathBuf, String> {
    let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
    let git = dir.ancestors().map(|d| d.join(".git")).find(|g| g.exists()).ok_or_else(|| format!("{} is not inside a git repository", dir.display()))?;
    if git.is_dir() { return Ok(git); }
    let read = |f: &Path| std::fs::read_to_string(f).map(|t| t.trim().to_owned()).map_err(|e| format!("{}: {e}", f.display()));
    let own = git.with_file_name(read(&git)?.strip_prefix("gitdir: ").ok_or_else(|| format!("{} names no git folder", git.display()))?);
    // a submodule's git folder has no commondir: it is its own
    Ok(match read(&own.join("commondir")) { Ok(up) => own.join(up), Err(_) => own })
}

pub(super) fn home(dir: &Path) -> Result<PathBuf, String> { Ok(common(dir)?.join("mallee/factory")) }

impl Store {
    pub fn at(dir: &Path, id: &str) -> Result<Self, String> {
        if id.len() != 8 || !id.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(format!("{id:?} is no run's id")); }
        let store = Store { dir: home(dir)?.join(id) };
        if store.dir.join("run.json").exists() { Ok(store) } else { Err(format!("No run {id} here")) }
    }

    pub fn read(&self) -> Result<Run, String> {
        let file = self.dir.join("run.json");
        let text = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))
    }

    fn write(&self, run: &Run) -> Result<(), String> { whole(&self.dir.join("run.json"), &serde_json::to_vec(run).map_err(|e| e.to_string())?) }

    fn lock(&self, name: &str) -> Result<File, String> {
        File::options().create(true).truncate(false).write(true).open(self.dir.join(name)).map_err(|e| format!("{name}: {e}"))
    }

    /// One change, on the state as it is now. An Err leaves it as it was.
    pub fn update<E: From<String>>(&self, change: impl FnOnce(&mut Run) -> Result<(), E>) -> Result<Run, E> {
        let lock = self.lock("state.lock")?;
        lock.lock().map_err(|e| format!("state.lock: {e}"))?;
        let was = self.read()?;
        let mut run = was.clone();
        change(&mut run)?;
        scrub(&mut run);
        if run != was {
            run.revision += 1;
            run.changed = now();
            self.write(&run)?;
        }
        Ok(run)
    }

    /// The right to carry the run, for one process at a time. None when another has it.
    pub fn own(&self) -> Result<Option<File>, String> {
        let lock = self.lock("owner.lock")?;
        for _ in 0..20 {
            if lock.try_lock().is_ok() { return Ok(Some(lock)); }
            // `carried` looks with a shared lock, for a moment
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Ok(None)
    }

    /// Whether a process carries it now.
    fn carried(&self) -> bool {
        self.lock("owner.lock").is_ok_and(|l| matches!(l.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)))
    }

    /// Start the process that carries it, unless one does.
    fn ensure(&self, run: &Run) -> Result<(), String> {
        if run.state.over() { return Ok(()); }
        // Two windows opening it at once start it once: the second finds the first's.
        let launching = self.lock("launch.lock")?;
        launching.lock().map_err(|e| format!("launch.lock: {e}"))?;
        if self.carried() { return Ok(()); }
        crate::mux::missing()?;
        let exe = crate::executable().map_err(|e| e.to_string())?;
        // The tmux server's own environment may name another socket, or none.
        let socket = std::env::var("MALLEE_MUX_TMUX_SOCKET").ok().filter(|s| !s.is_empty()).map(|s| format!("export MALLEE_MUX_TMUX_SOCKET={}; ", crate::tmux::quote(&s)));
        // Its mark is in place before it starts anything.
        let line = format!("{}export {}={}; exec {} factory carry {}", socket.unwrap_or_default(), crate::mux::FACTORY, run.id, crate::tmux::quote(&exe.to_string_lossy()), run.id);
        let name = format!("factory-{}", run.id);
        self.update(|r| { r.launched = now(); Ok::<_, String>(()) })?;
        // tmux shows a process that just died as alive for a moment, and `start` leaves a live job be. Only the
        // owner's lock says that one has it. A launch can fail, and tmux's server go with all it ran: tried again.
        let began = std::time::Instant::now();
        loop {
            let launched = crate::jobs::start(&run.root, &name, &line);
            std::thread::sleep(std::time::Duration::from_millis(100));
            if self.carried() || self.read()?.state.over() { return Ok(()); }
            if began.elapsed().as_secs() < 2 { continue; }
            let why = match launched.and_then(|_| crate::jobs::list()) {
                Err(e) => e,
                Ok(all) => match all.into_iter().find(|j| j.run.name == name && j.run.wt == run.root) {
                    // slow to start is not dead
                    Some(j) if j.status.live() => return Ok(()),
                    Some(j) => format!("Its process ended as it started ({}). {}", j.status.label(), crate::jobs::output(&j, "-").unwrap_or_default().trim()),
                    None => "Its terminal went as it started".into(),
                },
            };
            if began.elapsed().as_secs() >= 5 { return Err(why); }
        }
    }

    /// The state with what only a look at its process can say.
    fn seen(&self, mut run: Run) -> Run {
        // an ask of its own waits well without a process, a sub's does not
        let carried = matches!(run.state, RunState::Preparing | RunState::Working | RunState::Stopping) || run.state == RunState::NeedsYou && run.ask.is_none();
        if carried && now() - run.launched > LAUNCH_S && !self.carried() {
            run.state = RunState::Unknown { why: "The process carrying this run has ended. Open the run to carry it on".into() };
        }
        run
    }
}

impl Preview {
    /// Names exactly what this preview shows, for a caller that cannot hold on to it until Start.
    pub fn stamp(&self) -> String { crate::notes::hash(serde_json::to_string(self).unwrap_or_default().as_bytes())[..12].to_owned() }
}

/// Start what the person saw. Refused when a fresh preview differs from it or has gaps.
pub fn start(dir: &Path, seen: &Preview) -> Result<Run, String> {
    start_from(dir, seen, None)
}

pub(crate) fn start_from(dir: &Path, seen: &Preview, origin_thread: Option<crate::api::ThreadKey>) -> Result<Run, String> {
    let workflow = list(dir)?.workflows.into_iter().find(|w| w.id == seen.workflow.id && w.origin == seen.workflow.origin);
    let fresh = workflow.map(|w| preview(dir, &w, &seen.input)).transpose()?;
    if fresh.as_ref() != Some(seen) { return Err("The setup changed since you previewed it. Preview it again. Nothing was started".into()); }
    if let Some(gap) = seen.gaps.first() { return Err(format!("{}: {}", gap.what, gap.why)); }
    let repo = mallee_branches::Repo::open(dir)?;
    let here = repo.here(dir)?.path;
    let home = home(dir)?;
    std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    // Two windows can start the same branch at once. The second finds the first's.
    let starting = File::create(home.join("start.lock")).map_err(|e| e.to_string())?;
    starting.lock().map_err(|e| e.to_string())?;
    if let Some(b) = &seen.branch && let Some(other) = runs(dir)?.iter().find(|r| !r.state.over() && r.setup.branch.as_ref() == Some(b)) {
        return Err(format!("Run {} already works on {b}. Open it, or choose another branch name", other.id));
    }
    let id = format!("{:016x}", getrandom::u64().map_err(|e| e.to_string())?)[..8].to_owned();
    let store = Store { dir: home.join(&id) };
    std::fs::create_dir(&store.dir).and_then(|()| std::fs::create_dir(store.dir.join("logs"))).map_err(|e| format!("{}: {e}", store.dir.display()))?;
    let isolated = seen.branch.is_some();
    let limits = seen.workflow.limits;
    let steps: Vec<RunStep> = seen.steps.iter().map(|s| RunStep { id: s.step.id.clone(), skipped: s.skipped.clone(), passed: false, attempts: vec![] }).collect();
    let mut run = Run {
        origin_thread,
        thread: format!("factory:{id}"),
        id,
        revision: 1,
        rules: super::git(&repo.root, &["show", &format!("{}:.mallee/rules.md", seen.base.commit)]),
        mallee: crate::VERSION.into(),
        root: repo.root.to_string_lossy().into_owned(),
        worktree: (!isolated).then(|| here.to_string_lossy().into_owned()),
        head: isolated.then(|| seen.base.commit.clone()),
        state: if isolated { RunState::Preparing } else { RunState::Working },
        active_seconds: 0,
        limit_seconds: u64::from(limits.active_minutes) * 60,
        returns_used: 0,
        returns_allowed: limits.automatic_returns,
        at: if isolated { None } else { steps.iter().find(|s| s.skipped.is_none()).map(|s| s.id.clone()) },
        steps,
        prepared: vec![], ask: None, answered: vec![], fixed: vec![], path: vec![], pr_draft: None,
        started: now(), changed: now(), returned: None, own_checks: None, stop: false, launched: now(),
        setup: seen.clone(),
    };
    scrub(&mut run);
    store.write(&run)?;
    if let Err(e) = store.ensure(&run) {
        // nothing has read it yet, and it did nothing
        let _ = std::fs::remove_dir_all(&store.dir);
        return Err(format!("The run did not start: {e}"));
    }
    store.read()
}

/// The runs here, the latest first. Reads files only. One that cannot be read is left out: `show` says why.
pub fn runs(dir: &Path) -> Result<Vec<Run>, String> {
    let entries = match std::fs::read_dir(home(dir)?) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        entries => entries.map_err(|e| e.to_string())?,
    };
    let mut all = vec![];
    for entry in entries {
        let store = Store { dir: entry.map_err(|e| e.to_string())?.path() };
        if let Ok(run) = store.read() { all.push(store.seen(run)); }
    }
    all.sort_by_key(|r| std::cmp::Reverse((r.started, r.id.clone())));
    Ok(all)
}

/// Whether the run's own record has this pane as one of its agents', whatever the pane says of itself.
pub fn names(run: &Run, pane: &str) -> bool {
    !run.state.over() && run.steps.iter().flat_map(|s| &s.attempts).any(|a| a.sub.as_ref().is_some_and(|s| s.pane.as_deref() == Some(pane)))
}

/// Whether a run of this folder's names that pane. Err where a run is there and can't be read: then it isn't known.
pub fn has_agent(dir: &Path, pane: &str) -> Result<bool, String> {
    let Ok(home) = home(dir) else { return Ok(false) };
    let entries = match std::fs::read_dir(home) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        entries => entries.map_err(|e| e.to_string())?,
    };
    for entry in entries {
        let store = Store { dir: entry.map_err(|e| e.to_string())?.path() };
        // (one that is being made has no record yet, and no agent)
        if !store.dir.join("run.json").exists() { continue; }
        let run = store.read().map_err(|e| format!("run {}: {e}", store.dir.file_name().unwrap_or_default().to_string_lossy()))?;
        if names(&run, pane) { return Ok(true); }
    }
    Ok(false)
}

/// A run as it is now. Reads files only.
pub fn show(dir: &Path, id: &str) -> Result<Run, String> {
    if id.starts_with("app-") && let Some(app) = dir.to_str().and_then(|s|s.strip_prefix("app:")) {
        return crate::apps::Registry::open()?.show(app,id);
    }
    let store = Store::at(dir, id)?;
    Ok(store.seen(store.read()?))
}

/// A run opened: its process is started again if it died. One that is over closes what it left at rest.
pub fn open(dir: &Path, id: &str) -> Result<Run, String> {
    let store = Store::at(dir, id)?;
    let run = store.read()?;
    if run.state.over() && !store.carried() { super::carry::close_resting(id)?; }
    store.ensure(&run)?;
    show(dir, id)
}

/// Answer the question `key` names, if it is still the one asked. For a screen of the person's own: no command calls it.
pub fn answer(dir: &Path, key: &AskKey, pick: Pick, reason: &str, from: Screen) -> Result<Run, AnswerError> {
    if crate::mux::factory_run().is_some() { return Err(AnswerError::Other("An agent of a run cannot answer for the person. Nothing was sent".into())); }
    if key.run.starts_with("app-") && let Some(app) = dir.to_str().and_then(|s|s.strip_prefix("app:")) {
        return crate::apps::Registry::open().and_then(|mut r|r.answer(app,key,pick,reason,from)).map_err(AnswerError::Other);
    }
    let store = Store::at(dir, &key.run).map_err(AnswerError::Other)?;
    let run = store.read().map_err(AnswerError::Other)?;
    if run.ask.as_ref().is_none_or(|a| a.key != *key) { return Err(AnswerError::Stale { now: run.ask.map(Box::new) }); }
    reachable(&store, &run).map_err(AnswerError::Offline)?;
    // The commit, the plan or the findings may have moved since the question was last drawn.
    let run = super::carry::refresh(&store).map_err(AnswerError::Other)?;
    if run.ask.as_ref().is_none_or(|a| a.key != *key) { return Err(AnswerError::Stale { now: run.ask.map(Box::new) }); }
    store.update(|r| {
        let ask = r.ask.clone().filter(|a| a.key == *key).ok_or_else(|| AnswerError::Stale { now: r.ask.clone().map(Box::new) })?;
        let option = ask.options.iter().find(|o| o.pick == pick).ok_or_else(|| AnswerError::Other("This question has no such option. Nothing was sent".into()))?;
        let reason = super::proof::redact(reason.trim());
        if option.needs_reason && reason.is_empty() { return Err(AnswerError::Other(format!("Say why, to {}. Nothing was sent", option.label.to_lowercase()))); }
        super::carry::answered(r, &ask, pick, reason, from);
        Ok(())
    })
}

/// Whether the run's host can take an answer. Runs are on this computer for now: when they can be elsewhere,
/// `remote::machine::can_send` is asked here.
fn reachable(store: &Store, run: &Run) -> Result<(), String> { store.ensure(run) }

/// Stop a run at any time. Its process halts what is running and keeps the work: `Stopping` until it has.
pub fn stop(dir: &Path, id: &str) -> Result<Run, String> {
    stop_at(dir, id, None)
}

pub(crate) fn stop_at(dir: &Path, id: &str, expected: Option<u64>) -> Result<Run, String> {
    let store = Store::at(dir, id)?;
    let (mut before, mut over) = (false, false);
    let run = store.update(|r| {
        if expected.is_some_and(|n| n != r.revision) { return Err("The run changed. Look again.".into()); }
        if r.state.over() { over = true; return Ok::<_, String>(()); }
        before = r.stop;
        (r.stop, r.state) = (true, RunState::Stopping);
        Ok(())
    })?;
    if over {
        return Err(match super::carry::close_resting(id) {
            Ok((0, _)) => "This run is already over".into(),
            Ok((n, _)) => format!("This run is already over. Closed {n} agent{} it had left open", if n == 1 { "" } else { "s" }),
            Err(e) => format!("This run is already over. {e}"),
        });
    }
    // Asked again, with nothing having come to do it: the process that would cannot live.
    let dead = before && now() - run.launched > LAUNCH_S && !store.carried();
    let failed = if dead { Err("its process ends as it starts".into()) } else { store.ensure(&run) };
    if let Err(e) = failed {
        store.update(|r| {
            if !r.state.over() { super::carry::stopped(r, vec![format!("Mallee could not look for what it left running: {e}")]); }
            Ok::<_, String>(())
        })?;
    }
    show(dir, id)
}

impl From<String> for AnswerError {
    fn from(e: String) -> Self { Self::Other(e) }
}
