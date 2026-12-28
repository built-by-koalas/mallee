//! Where mallee's agents run: the panes it opens them in, lists, labels, reads, types into and
//! closes, all through mallee-mux's `Mux` (crates/mux), so nothing here knows one multiplexer from
//! another. mallee's own screen moving between tmux's windows (switch-client, a popup) is tmux as the
//! terminal mallee is shown in, not this. Its agents run in tmux, wherever mallee itself runs;
//! MALLEE_MUX picks another: hc, herdr-core's terminals; kitty; rex.

use crate::halt::Who;
use crate::wired;
use crate::{readers::Conversation, tmux};
pub use mallee_mux::Mux;

/// The agents mallee knows, as a window is named for one (claude, claude-2).
pub const AGENTS: &[&str] = &["claude", "codex", "pi", "opencode", "agy", "grok"];

/// One of mallee's agent panes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pane {
    pub id: String,
    /// the session mallee keeps its worktree's agents in
    pub session: String,
    pub window: u64,
    pub pid: u32,
    pub title: String,
    pub agent: String,
    pub managed: bool,
    pub model: String,
    pub effort: String,
    pub conv: String,
    pub moving: String,
    pub state: String,
    /// someone is looking at it now
    pub watched: bool,
    /// the pane of the agent that started it as its sub, "" for one of yours
    pub parent: String,
    /// Live sub metadata. The pane id remains the target for all operations.
    pub name: String,
    pub task: String,
    /// A longer first line for display only. A task's identity still uses `task`.
    pub task_title: String,
    pub from: String,
    pub branch: String,
    /// the mallee following it (its process id), "" for none
    pub follower: String,
    /// the session its agent's hooks say it is in: its conversation's id, "" where it has no hooks
    pub agent_session: String,
    pub terminal: Option<crate::terminal_link::Shell>,
    /// the worktree a sub was given as its own, "" for one in its parent's
    pub worktree: String,
    pub machine: String,
    /// the ssh target it was opened on: its machine's name may be another host's since
    pub ssh: String,
    pub since: Option<u64>,
    /// when `model` was set, in seconds since 1970, where that was after its start
    pub model_at: i64,
    pub cwd: String,
    pub alive: Option<bool>,
    pub stream: String,
    /// the session a sub on another machine was started as, and what is noted there of it goes by: "" for none
    pub own: String,
    /// the factory run it belongs to, "" for none
    pub factory: String,
    /// its last turn, as whoever follows the list saw it (`acts::turns`)
    pub turn: String,
    /// that it is at its limit and until when, in words, where `acts::limits` looked; "" for one that isn't
    pub limit: String,
}

impl Pane {
    /// Whether another agent started it, and reads what it did. "-" is one started from a shell (`mallee sub ask`): nobody's.
    // ponytail: also once that agent has ended, for it can't be told here from one that is only not listed
    pub fn helper(&self) -> bool { !matches!(self.parent.as_str(), "" | "-") }

    /// Done, and nobody has looked at it since. (one without hooks says no state)
    pub fn unread(&self) -> bool { self.turn == crate::acts::UNREAD && matches!(crate::sub::State::word(&self.state), None | Some(crate::sub::State::Done)) }

    /// Whether its machine can take a message now, else why not: never waits, as `machine::can_send`.
    pub fn can_send(&self) -> Result<(), crate::remote::machine::Offline> {
        if self.machine.is_empty() { return Ok(()); }
        crate::remote::machine::known(&self.machine, &self.ssh)
    }

    pub(crate) fn actor(&self) -> &str {
        if !self.name.is_empty() { &self.name }
        else if self.session == tmux::session(&crate::config_file("agent").to_string_lossy()) { "koala" }
        else { &self.agent }
    }

    /// A resume hook sees the new conversation before the follower updates its cached id.
    pub fn conversation(&self) -> &str {
        if self.agent_session.is_empty() { &self.conv } else { &self.agent_session }
    }

    /// A sub's assigned checkout takes precedence over its terminal's current folder.
    pub fn folder(&self) -> &str {
        if self.worktree.is_empty() { &self.cwd } else { &self.worktree }
    }

    /// Local transcripts never identify remote agents. A sub can live in its parent's tmux session.
    pub fn in_directory(&self, cwd: &str) -> bool {
        use std::path::Path;
        if cwd.is_empty() || !self.machine.is_empty() { return false; }
        let canonical = |s: &str| std::fs::canonicalize(s).unwrap_or_else(|_| s.into());
        let dir = canonical(cwd);
        if !self.worktree.is_empty() && !dir.starts_with(canonical(&self.worktree)) { return false; }
        if self.cwd.is_empty() && self.worktree.is_empty() {
            return self.parent.is_empty() && self.session == tmux::session(cwd);
        }
        if canonical(if self.cwd.is_empty() { &self.worktree } else { &self.cwd }) != dir { return false; }
        !self.parent.is_empty() || !self.session.starts_with("mallee-")
            || Path::new(cwd).ancestors().chain(dir.ancestors()).any(|d| self.session == tmux::session(&d.to_string_lossy()))
    }

    pub fn same_recipient(&self, b: &Self) -> bool {
        self.conversation() == b.conversation() && self.same_process(b)
    }

    pub(crate) fn same_process(&self, b: &Self) -> bool {
        self.id == b.id
            && self.pid == b.pid
            && self.agent == b.agent
            && self.session == b.session
            && self.parent == b.parent
            && self.machine == b.machine
            && self.stream == b.stream
            && self.worktree == b.worktree
            && self.cwd == b.cwd
            && self.since == b.since
            && match (&self.terminal, &b.terminal) {
                (Some(old), Some(now)) => old.same_process(now) && (!old.session.is_empty() || old.title == now.title),
                (None, None) => true,
                _ => false,
            }
    }

    pub fn current<'a>(&self, panes: &'a [Self]) -> Result<&'a Self, String> {
        let Some(p) = panes.iter().find(|p| p.id == self.id && p.alive.unwrap_or_else(|| alive(&p.id))) else {
            return Err(format!("{} is offline. Nothing was sent.", self.agent));
        };
        if !self.same_recipient(p) {
            return Err("The agent or thread changed. Nothing was sent.".into());
        }
        Ok(p)
    }

    /// Found after a switch that was cut off: the agent it was to replace, or that was to replace it, may run too.
    pub fn left_over(&self) -> bool { self.parent.is_empty() && self.task.ends_with(LEFT_OVER) }

    /// What its row says of that, short enough to fit. (`task` says it in full)
    pub fn left_over_row(&self) -> Option<String> { self.left_over().then(|| format!("{}, cut-off switch", self.agent)) }

    /// Another mallee, still running, follows it: it is that mallee's, not joined by itself.
    pub fn followed_elsewhere(&self) -> bool {
        followed_elsewhere(&self.follower)
    }
}

/// Another mallee, or the window of an opencode, by its process id, still runs.
pub fn followed_elsewhere(pid: &str) -> bool {
    !pid.is_empty() && pid != std::process::id().to_string() && std::process::Command::new("kill").args(["-0", pid]).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Another mallee, still running, has the agent in this pane.
pub fn held_elsewhere(pane: &str) -> bool {
    has(pane, &tagged(pane, "follower"))
}

/// `mallee serve`, a phone's: it follows agents beside the terminals here, and none of them asks it to let go.
static BESIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// On an agent's pane: the follower that is such a one.
const PHONE: &str = "phone";

pub(crate) fn go_beside() { BESIDE.store(true, std::sync::atomic::Ordering::Relaxed); }

pub(crate) fn beside() -> bool { BESIDE.load(std::sync::atomic::Ordering::Relaxed) }

/// A mallee on this computer has the agent in this pane, where this one, a phone's, is beside it.
pub(crate) fn in_a_terminal(pane: &str) -> bool {
    if pane.is_empty() { return false; }
    let owner = tagged(pane, "follower");
    followed_elsewhere(&owner) && tagged(pane, PHONE) != owner
}

/// Whether this follower keeps the agent from this mallee: a phone's keeps it from another phone alone.
fn has(pane: &str, owner: &str) -> bool {
    followed_elsewhere(owner) && (beside() || tagged(pane, PHONE) != owner)
}

/// On an agent's pane: that a mallee would have it from the one that follows it, or that one's no.
const WANTED: &str = "wanted";
const PLEASE: &str = "please";

/// Asks the mallee that follows this agent to let go of it. One left without a terminal keeps what was written
/// there and ends itself, or where another thread is in hand there gives up this one alone; one with a terminal, or with something it can't keep, says no, and why.
pub fn ask_free(pane: &str) -> Result<(), String> {
    // (tmux takes no name for the pane it is asked from: another agent's, and its mallee would let go of that one)
    if pane.is_empty() { return Ok(()); }
    let owner = tagged(pane, "follower");
    if !has(pane, &owner) { return Ok(()); }
    // (a thread with no terminal keeps its labels in its folder, whatever the multiplexer)
    if under() != Mux::Tmux && !wired::is(pane) { return Err("This agent already has a chat open.".into()); }
    tag(pane, WANTED, PLEASE);
    let asked = std::time::Instant::now();
    let said = loop {
        std::thread::sleep(std::time::Duration::from_millis(150));
        let said = tagged(pane, WANTED);
        if !matches!(said.as_str(), "" | PLEASE) { break Err(said); }
        // it ended, or let go of this one alone
        if !followed_elsewhere(&owner) || tagged(pane, "follower") != owner { break Ok(()); }
        if asked.elapsed().as_secs() >= 6 { break Err("Another Mallee still has this thread · try again in a moment".into()); }
    };
    untag(pane, WANTED);
    said
}

/// The agents of this mallee's that another asks for.
pub fn asked_for() -> Vec<String> {
    let me = std::process::id().to_string();
    let form = format!("#{{@{}}}\t#{{pane_id}}\t#{{@{}}}", key("follower"), key(WANTED));
    let all = crate::tmux::run(&["list-panes", "-a", "-F", &form]).unwrap_or_default();
    all.lines().filter_map(|l| {
        let [owner, pane, wanted] = l.split('\t').collect::<Vec<_>>()[..] else { return None };
        (owner == me && wanted == PLEASE).then(|| pane.to_string())
    }).chain(wired::all().into_iter().filter(|w| tagged(w, "follower") == me && tagged(w, WANTED) == PLEASE)).collect()
}

/// Says no to who asked for this agent.
pub fn refuse(pane: &str, why: &str) {
    // (one let go of since is not this mallee's to refuse)
    if tagged(pane, "follower") == std::process::id().to_string() && tagged(pane, WANTED) == PLEASE { tag(pane, WANTED, why); }
}

// Serialize the read and write of the follower tag across processes, including SSH clients.
fn follower_lock() -> std::io::Result<std::fs::File> {
    let path = crate::config_file("followers.lock");
    std::fs::create_dir_all(path.parent().unwrap())?;
    let file = std::fs::File::options().write(true).create(true).truncate(false).open(path)?;
    file.lock()?;
    Ok(file)
}

// Keep a complete input sequence (including its draft check and delayed Enter) indivisible.
// The independent phone lease never replaces a desktop follower. Both die with their process.
fn pane_file(pane: &str, purpose: &str) -> Result<std::fs::File, String> {
    let dir = crate::config_file("locks");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::File::options().write(true).create(true).truncate(false)
        .open(dir.join(format!("{purpose}-{}", crate::hex(pane.as_bytes())))).map_err(|e| e.to_string())
}

/// The person themself ends the agent that runs there now: whoever started it hears that. In a file, for the pane goes.
pub(crate) fn person_ends(p: &Pane) {
    use std::io::Write;
    if let Ok(mut file) = pane_file(&p.id, "ended-by-person") { let _ = file.set_len(0).and_then(|()| write!(file, "{}", p.pid)); }
}

/// Just now: in a shell of the person's own the next agent has the same pane and the same process, and can fail by itself.
pub(crate) fn person_ended(p: &Pane) -> bool {
    let file = crate::config_file("locks").join(format!("ended-by-person-{}", crate::hex(p.id.as_bytes())));
    let just_now = || std::fs::metadata(&file).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().map_or(true, |ago| ago < std::time::Duration::from_secs(60)));
    p.pid != 0 && just_now() && std::fs::read_to_string(&file).is_ok_and(|pid| pid == p.pid.to_string())
}

pub(crate) fn pane_lock(pane: &str, purpose: &str) -> Result<Option<std::fs::File>, String> {
    let file = pane_file(pane, purpose)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Whether the machine a pane's agent runs on is there to take what is typed, asked now: into a dead
/// ssh it would be lost without a word. Every way in goes through here; an agent here is not asked of.
pub(crate) fn reach(pane: &str) -> Result<(), String> {
    let machine = tagged(pane, "machine");
    if machine.is_empty() { return Ok(()); }
    Ok(crate::remote::machine::ask_now(&machine, &tagged(pane, "ssh"))?)
}

pub(crate) fn input(pane: &str) -> Result<std::fs::File, String> {
    reach(pane)?;
    free_input(pane)
}

/// As `input`, for a key pressed on a screen's thread: by what is known of its machine, without waiting on ssh.
pub(crate) fn input_known(pane: &str) -> Result<std::fs::File, String> {
    let machine = tagged(pane, "machine");
    if !machine.is_empty() { crate::remote::machine::known(&machine, &tagged(pane, "ssh"))?; }
    free_input(pane)
}

fn free_input(pane: &str) -> Result<std::fs::File, String> {
    pane_lock(pane, "input")?.ok_or_else(|| "Another input is being delivered. Check the thread and try again.".into())
}

pub(crate) fn queued_input(pane: &str) -> Result<std::fs::File, String> {
    reach(pane)?;
    let file = pane_file(pane, "input")?;
    file.lock().map_err(|e| e.to_string())?;
    Ok(file)
}

/// Every pane with this label, hidden ones too (a helper in the middle of its switch), and what it says.
pub(crate) fn by_label(k: &str) -> Result<Vec<(String, String)>, String> {
    let (mux, k) = (under(), key(k));
    let mut all = mux.try_panes((mux != Mux::Tmux).then_some(("mallee", "1")), &[k.as_str()])?;
    all.extend(wired_panes(&[k.as_str()]));
    Ok(all.into_iter().filter_map(|p| p.labels.get(&k).filter(|v| !v.is_empty()).map(|v| (p.id.clone(), v.clone()))).collect())
}

/// Has this agent follow this mallee, or finds that it does. False where another, still running, has it.
pub fn claim(pane: &str, project: Option<&std::path::Path>) -> Result<bool, String> {
    claim_locked(pane, project, false)
}

/// A temporary attachment may release only a follower it installed itself.
pub(crate) fn claim_available(pane: &str) -> Result<bool, String> {
    claim_locked(pane, None, true)
}

fn claim_locked(pane: &str, project: Option<&std::path::Path>, require_free: bool) -> Result<bool, String> {
    if project.is_none() && matches!(under(), Mux::Rex | Mux::Ghostty) { return Ok(true); }
    let _lock = follower_lock().map_err(|e| format!("Claim agent: {e}"))?;
    let owner = tagged(pane, "follower");
    let me = std::process::id().to_string();
    if has(pane, &owner) || (require_free && owner == me) { return Ok(false); }
    if let Some(dir) = project {
        let old = tagged(pane, "koala_project");
        if !old.is_empty() && std::path::Path::new(&old) != dir { return Ok(false); }
        if old.is_empty() {
            tag(pane, "koala_project", &dir.to_string_lossy());
            if std::path::Path::new(&tagged(pane, "koala_project")) != dir { return Err("Could not identify the agent's project.".into()); }
        }
    }
    if beside() { tag(pane, PHONE, &me); }
    tag(pane, "follower", &me);
    if tagged(pane, "follower") != me { return Err("Could not claim the agent's pane.".into()); }
    Ok(true)
}

pub fn release(pane: &str) {
    if !pane.is_empty() && let Ok(_lock) = follower_lock() && tagged(pane, "follower") == std::process::id().to_string() {
        untag(pane, "follower");
    }
}

/// The multiplexer under mallee: tmux, wherever mallee runs (in Herdr, in a plain terminal),
/// unless MALLEE_MUX names another (hc, kitty…: each a backend of mallee-mux's `Mux`).
pub fn under() -> Mux {
    pick(std::env::var("MALLEE_MUX").ok().and_then(|m| m.parse().ok()))
}

fn pick(said: Option<Mux>) -> Mux {
    said.unwrap_or(Mux::Tmux)
}

/// Why mallee's agents cannot run here: tmux under them and no tmux installed. Said before anything
/// starts, not as the first message is lost.
pub fn missing() -> Result<(), String> {
    let on_path = |p: &str| std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(p).is_file()));
    if under() == Mux::Tmux && !on_path("tmux") {
        return Err("mallee runs its agents in tmux, and tmux is not installed: brew install tmux (macOS), apt install tmux (Debian, Ubuntu), or MALLEE_MUX=hc for Herdr's terminals".into());
    }
    Ok(())
}

pub fn through_hc() -> bool {
    under() == Mux::Hc
}

/// mallee's label `k` on a pane: mallee_<k>.
fn key(k: &str) -> String {
    format!("mallee_{k}")
}

/// The id of a thread that has no terminal, told to what runs in it.
pub const PANE: &str = "MALLEE_PANE";

/// The terminal this runs in (an agent's shell runs in its), "" in none of mallee's.
pub fn here() -> String {
    let pane = under().this_pane();
    // one driven over its protocol has no terminal, and is told its own id
    if pane.is_empty() { std::env::var(PANE).unwrap_or_default() } else { pane }
}

/// The terminal a sub's id names: s23 is tmux's pane %23, st5f hc's terminal t5f, smallee:claude-k1
/// mallee's window claude-k1 of the worktree mallee.
pub fn pane_of(id: &str) -> String {
    let id = id.strip_prefix('s').unwrap_or(id).trim_start_matches('%');
    if id.chars().all(|c| c.is_ascii_digit()) { format!("%{id}") } else { id.to_string() }
}

// Let hooks and agents use the launching Mallee without putting its entire build directory on PATH.
fn cli_dir() -> Option<std::path::PathBuf> {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::{DirBuilderExt, symlink};
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    let exe = crate::CLI.get()?;
    if !home.is_absolute() { return None; }
    let id = Sha256::digest(exe.as_os_str().as_encoded_bytes());
    let dir = home.join(".cache/mallee/cli").join(crate::hex(&id));
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).ok()?;
    let link = dir.join("mallee");
    (symlink(exe, &link).is_ok() || link.read_link().ok()? == *exe).then_some(dir)
}

/// Starts an agent in a new terminal of the worktree's, in `cwd`: which terminal it is in.
pub fn open(root: &str, cwd: &str, agent: &str, argv: &[String], who: Who) -> Result<String, String> {
    open_with_parent(root, cwd, agent, argv, None, "", who)
}

/// Starts an agent in a new terminal, in `cwd`, counted among the agents of `root`'s worktree.
pub use open as open_in;

/// Names the factory run a process works for. What it starts, and what that starts, carries it too.
pub(crate) const FACTORY: &str = "MALLEE_FACTORY_RUN";

pub(crate) fn factory_run() -> Option<String> { std::env::var(FACTORY).ok().filter(|r| !r.is_empty()) }

/// `argv` with its pane marked as the run's before it starts, whatever becomes of the process that opened it.
pub(crate) fn of_factory(run: &str, argv: Vec<String>) -> Vec<String> {
    let line = format!(r#"tmux set-option -p -t "$TMUX_PANE" @{} "$0" 2>/dev/null; export {FACTORY}="$0"; exec "$@""#, key("factory"));
    ["sh".to_string(), "-c".into(), line, run.into()].into_iter().chain(argv).collect()
}

/// Every pane marked as the run's, its agents' and its jobs': its id and process.
pub(crate) fn factory_panes(run: &str) -> Result<Vec<(Mux, String, u32)>, String> {
    let factory = key("factory");
    let mut all = vec![];
    // Jobs are in tmux whatever its agents run in.
    for mux in [under(), Mux::Tmux] {
        if all.iter().any(|(m, _, _)| *m == mux) { continue; }
        match mux.try_panes(Some((&factory, run)), &[&factory]) {
            Ok(panes) => all.extend(panes.into_iter().map(|p| (mux, p.id, p.pid))),
            Err(e) if e.contains("no server running") || e.contains("error connecting") => {}
            Err(e) => return Err(e),
        }
    }
    Ok(all)
}

/// A helper being replaced is neither addressable nor a top-level koala.
pub(crate) const SWITCHING: &str = ":switching:";

/// Why nothing starts in a folder that is gone: tmux would open the pane in the home folder, without a word.
pub fn folder(dir: &str) -> Result<(), String> {
    // agy's, ended before it wrote down its folder (readers::agy::pending)
    if dir.is_empty() { return Err("mallee doesn't know which folder this thread ran in. Nothing was started.".into()); }
    if std::path::Path::new(dir).is_dir() { Ok(()) } else { Err(format!("The folder {dir} is gone. Nothing was started.")) }
}

pub(crate) fn open_with_parent(root: &str, cwd: &str, agent: &str, argv: &[String], sub: Option<(&str, &str)>, made_for: &str, who: Who) -> Result<String, String> {
    if agent == "codex" { return Err("Start Codex through app-server.".into()); }
    folder(cwd)?;
    let _checkout = crate::stack::opening(cwd)?;
    crate::halt::may_start(cwd, who)?;
    let mux = under();
    can_look(mux)?;
    let space = tmux::session(root);
    let (place, name) = (space.clone(), agent.to_string());
    let mut env = vec!["env".to_string()];
    // Claude's private terminal needs dim text to distinguish hints from real drafts.
    // Mallee still honors NO_COLOR in the user's own terminal.
    if agent == "claude" { env.extend(["-u".into(), "NO_COLOR".into()]); }
    env.push(format!("MALLEE_MUX={}", mux.name()));
    let argv = crate::status_line::given(argv.to_vec(), cwd);
    if AGENTS.contains(&agent) {
        env.extend(["MALLEE_REVIEW_AGENT=1".into(), format!("MALLEE_REVIEW_AUTHOR={agent}")]);
        if let Some(path) = std::env::var_os("PATH")
            && let Ok(paths) = std::env::join_paths(cli_dir().into_iter().chain(std::env::split_paths(&path)))
            && let Some(paths) = paths.to_str() {
            env.push(format!("PATH={paths}"));
        }
    }
    env.extend(argv);
    let (factory_key, factory) = (key("factory"), factory_run());
    if mux == Mux::Tmux && let Some(run) = &factory { env = of_factory(run, env); }
    let (started, space_key, agent_key) = (key("started"), key("space"), key("agent"));
    // the agent's own mallee (mallee sub, its hooks) works under the same multiplexer
    let (parent_key, name_key) = (key("parent"), key("name"));
    let mut labels: Vec<(&str, &str)> = vec![("mallee", "1"), (&started, "1"), (&space_key, &space)];
    if let Some(run) = &factory { labels.push((&factory_key, run)); }
    // Never publish a sub as a top-level agent, even between tmux label writes.
    if let Some((parent, name)) = sub {
        if !name.is_empty() { labels.push((&name_key, name)); }
        labels.push((&parent_key, parent));
    }
    labels.push((&agent_key, agent));
    let made_key = key(crate::switching::MADE_FOR);
    // A switch's new one says itself what it is, before it becomes the agent: a mallee that ends right after it opened the
    // pane has not said it yet, and nothing would tie that agent to the switch: two on one conversation, and nobody told.
    if mux == Mux::Tmux && !made_for.is_empty() {
        let mine = labels.iter().copied().chain([(made_key.as_str(), made_for)]).collect::<Vec<_>>();
        let said = r#"n=$1; shift; while [ "$n" -gt 0 ]; do [ -n "$TMUX" ] && tmux set-option -p -t "$TMUX_PANE" "@$1" "$2" 2>/dev/null; shift 2; n=$((n-1)); done; exec "$@""#;
        let first = ["/bin/sh", "-c", said, "sh"].map(String::from).into_iter().chain([mine.len().to_string()]);
        env = first.chain(mine.iter().flat_map(|(k, v)| [k.to_string(), v.to_string()])).chain(env).collect();
    }
    mux.open(&place, &name, cwd, &labels, &env)
}

/// An agent started to be driven over its protocol, in no terminal: its pane's id (wired). `start` carries what it is
/// started with; its folder, its place in mallee and the words its process is told are put in here.
pub(crate) fn open_wired(root: &str, parent: &str, name: &str, mut start: mallee_driver::wire::Start, who: Who) -> Result<String, String> {
    let cwd = start.cwd.to_string_lossy().into_owned();
    folder(&cwd)?;
    let _checkout = crate::stack::opening(&cwd)?;
    crate::halt::may_start(&cwd, who)?;
    let wire = mallee_driver::wire::of(&start.agent).ok_or_else(|| format!("mallee drives {} by its screen", start.agent))?;
    let (id, dir) = wired::fresh()?;
    let (space, factory) = (tmux::session(root), factory_run().unwrap_or_default());
    let labels: Vec<(String, String)> = [("mallee", "1"), ("started", "1"), ("space", &space), ("cwd", &cwd), ("agent", &start.agent), ("name", name), ("parent", parent), ("factory", &factory), ("stream", &dir.to_string_lossy())]
        .into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (if k == "mallee" { k.into() } else { key(k) }, v.into())).collect();
    // (before it starts, or what its hooks say first would be lost)
    wired::open(&id, &labels.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>())?;
    let path = std::env::var_os("PATH").and_then(|path| std::env::join_paths(cli_dir().into_iter().chain(std::env::split_paths(&path))).ok()).and_then(|p| p.into_string().ok());
    start.env = [(PANE, id.as_str()), ("TMUX_PANE", ""), ("MALLEE_MUX", under().name()), ("MALLEE_REVIEW_AGENT", "1"), ("MALLEE_REVIEW_AUTHOR", &start.agent)]
        .into_iter().map(|(k, v)| (k.to_string(), v.to_string())).chain(path.map(|p| ("PATH".into(), p))).chain(start.env.clone()).collect();
    start.dir = dir;
    start.images = wired::pictures(&start.task);
    if let Err(e) = wire.start(&start) {
        // (nothing of one that never started is to be taken up: the record before it stays the thread's)
        wired::close(&id);
        wired::forget(&id);
        return Err(e);
    }
    Ok(id)
}

/// An agent started by hand in a terminal (not by mallee): its pane is labelled as mallee labels its
/// own, counted among the agents of `root`'s worktree. `off` takes back only what this put on.
pub fn adopt(agent: &str, root: &str, off: bool) {
    let pane = here();
    if pane.is_empty() {
        return;
    }
    let adopted = !tagged(&pane, "adopted").is_empty();
    if adopted {
        // A new SessionStart in the same shell supersedes the old adoption,
        // even when the previous agent never emitted SessionEnd.
        let_go(&pane);
    }
    if off {
        return;
    }
    // Leave Mallee's own agents alone.
    if !tagged(&pane, "agent").is_empty() && !tagged(&pane, "space").is_empty() {
        return;
    }
    let mux = under();
    untag(&pane, "ended");
    mux.label(&pane, "mallee", "1");
    let identity = (mux == Mux::Tmux).then(|| pid(&pane).and_then(crate::terminal_link::foreground)).flatten()
        .map_or_else(|| "1".to_string(), |group| format!("group:{group}"));
    for (k, v) in [("adopted", identity.as_str()), ("space", &tmux::session(root)), ("agent", agent)] {
        tag(&pane, k, v);
    }
}

/// What `adopt` put on a pane, off again.
fn let_go(pane: &str) {
    for k in ["adopted", "agent", "space", "state", "session", "conv", "follower"] { untag(pane, k); }
    under().unlabel(pane, "mallee");
}

/// Its agent has ended and the person's shell is what is left: no thread's any more, and what waits for the agent isn't
/// typed there. Until another one is taken in.
// ponytail: one without hooks, started again in that same shell of a session of the person's, stays out of the list
pub(crate) fn left(pane: &str) {
    tag(pane, "ended", "1");
    let_go(pane);
    // (a mark of Stop goes by the pane's process, which the next agent there has too)
    untag(pane, "held");
}

/// The agents' terminals of this worktree.
pub fn panes(root: &str) -> Vec<Pane> {
    listed(Some(&tmux::session(root)), None).unwrap_or_default()
}

/// The agents' terminals of every worktree.
pub fn all_panes() -> Vec<Pane> {
    try_all_panes().unwrap_or_default()
}

/// A failed listing cannot establish that a name is free.
pub fn try_all_panes() -> Result<Vec<Pane>, String> {
    listed(None, None)
}

/// Hidden while one of two agents makes room for the other, and the mallee that saw to it has ended: nobody else would ever
/// show it. It is a thread of its own then.
// ponytail: whose helper it was to be isn't known any more. One left in the moment before it is claimed stays hidden
fn left_alone(pane: &str, follower: &str) -> bool {
    // (its record stands: `switching::settle` shows both, each in its place)
    if crate::switching::tied(pane) { return false; }
    if follower.is_empty() { return !tagged(pane, "starting").is_empty() && !starting(pane); }
    follower != std::process::id().to_string() && !followed_elsewhere(follower)
}

const LEFT_OVER: &str = ", from a switch that was cut off";

/// One `left_alone` becomes a thread of its own for good, whoever opens it next: its labels say so from now on. False where
/// it isn't left alone after all, or just now one agent takes another's place (`sub::replace` hides one for that moment).
fn found(pane: &str) -> bool {
    let Some(_names) = crate::sub::names::try_lock() else { return false };
    let Ok(_follower) = follower_lock() else { return false };
    let parent = tagged(pane, "parent");
    // (another mallee found it since this list was read)
    if parent.is_empty() { return true; }
    if parent != SWITCHING || !left_alone(pane, &tagged(pane, "follower")) { return false; }
    left_from_switch(pane);
    true
}

pub(crate) fn left_from_switch(pane: &str) {
    // (one at rest that nobody ever sent anything is left out of the threads, but for this)
    if tagged(pane, "since").is_empty() { tag(pane, "since", "0"); }
    // what its row says it is
    tag(pane, "task", &format!("{}{LEFT_OVER}", tagged(pane, "agent")));
    // nothing goes to it by itself
    crate::acts::mark_held(pane, crate::acts::now());
    // the other one has the name, and works in that worktree: it isn't put away as this one is stopped
    for k in ["name", "worktree"] { untag(pane, k); }
    untag(pane, "parent");
}

/// The threads that are no multiplexer's (wired), as its listing has a pane.
fn wired_panes(keys: &[&str]) -> Vec<mallee_mux::Pane> {
    wired::all().into_iter().filter_map(|id| {
        let labels = wired::labels(&id)?;
        if let Some(pane) = labels.get("mallee_client") && server_of(pane).as_ref() == Some(&id) { return None; }
        Some(mallee_mux::Pane {
            place: labels.get(&key("space")).cloned().unwrap_or_default(),
            pid: wired::pid(&id).unwrap_or_default(),
            cwd: labels.get(&key("cwd")).cloned().unwrap_or_default(),
            alive: Some(wired::alive(&id)),
            title: labels.get(&key("task")).cloned().unwrap_or_default(),
            labels: keys.iter().map(|k| (k.to_string(), wired::shown(&id, k, &labels))).collect(),
            id,
            ..Default::default()
        })
    }).collect()
}

pub(crate) fn listed(session: Option<&str>, replacement: Option<&str>) -> Result<Vec<Pane>, String> {
    let mux = under();
    // Keep task last: a headline may itself contain a tab.
    let names = ["agent", "conv", "state", "parent", "follower", "session", "space", "worktree", "started", "machine", "since", "model", "effort", "name", "branch", "from", "stream", "ssh", "factory", "own", "turn", "model_at", "moving", "task_title", "task"].map(key);
    let keys: Vec<&str> = names.iter().map(String::as_str).collect();
    // mallee's are labelled mallee=1; tmux's are every pane (its panes from before, and mallee's
    // agents' windows, carry no such label), and cheap to list
    let only = (mux != Mux::Tmux).then_some(("mallee", "1"));
    let mut all = mux.try_panes(only, &keys)?;
    all.extend(wired_panes(&keys));
    Ok(all.into_iter()
        // A native screen links the original windows, never a second set of agents. tmux 3.8 gives no pid once a program ended.
        .filter(|p| wired::is(&p.id) || mux != Mux::Tmux || ((p.pid != 0 || p.alive == Some(false)) && !p.place.starts_with("mallee-native-")))
        .filter_map(|p| {
            let l = |i: usize| p.labels.get(keys[i]).cloned().unwrap_or_default();
            // Don't probe a shell in every unrelated project when opening one session.
            let space = l(6);
            let space = if space.is_empty() { p.place.clone() } else { space };
            if session.is_some_and(|s| s != space) { return None; }
            let mut parent = l(3);
            let lost = parent == SWITCHING && replacement != Some(&p.id);
            if lost {
                if !left_alone(&p.id, &l(4)) || !found(&p.id) { return None; }
                parent.clear();
            }
            let terminal = if mux == Mux::Tmux && !wired::is(&p.id) && p.place.starts_with("mallee-") && l(8).is_empty() {
                if crate::terminal_link::not_a_thread(&p.place) { return None; }
                let sh = tmux::terminal(&p.id)?;
                // (another one, begun there since)
                if !tagged(&p.id, "ended").is_empty() { untag(&p.id, "ended"); }
                Some(sh)
            } else { None };
            let mut agent = terminal.as_ref().map_or_else(|| l(0), |sh| sh.agent.clone());
            // a window named for an agent runs that agent, labelled or not (mallee opens its windows
            // again on another machine without mallee's labels): it is labelled now
            if agent.is_empty() {
                let base = p.name.rsplit_once('-').filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit())).map_or(p.name.as_str(), |(b, _)| b);
                agent = AGENTS.iter().find(|a| **a == base)?.to_string();
                if !tagged(&p.id, "ended").is_empty() { return None; }
            }
            let mut pane = Pane {
                session: space,
                managed: l(8) == "1" && !l(0).is_empty(),
                model: l(11),
                effort: l(12),
                window: p.window,
                pid: p.pid,
                title: p.title.clone(),
                conv: if terminal.is_some() || says_itself(&agent) { String::new() } else { l(1) },
                agent,
                state: terminal.as_ref().map_or_else(|| l(2), |sh| sh.state.clone()),
                watched: p.watched,
                parent,
                name: if lost { String::new() } else { l(13) },
                branch: l(14),
                from: l(15),
                stream: l(16),
                ssh: l(17),
                factory: l(18),
                own: l(19),
                turn: l(20),
                limit: String::new(),
                model_at: l(21).parse().unwrap_or(0),
                moving: l(22),
                task_title: if lost { String::new() } else { l(23) },
                task: if lost { tagged(&p.id, "task") } else { l(24) },
                follower: l(4),
                agent_session: terminal.as_ref().map_or_else(|| l(5), |sh| sh.session.clone()),
                terminal,
                worktree: if lost { String::new() } else { l(7) },
                machine: l(9),
                since: l(10).parse().ok().or(lost.then_some(0)),
                cwd: p.cwd,
                alive: p.alive,
                id: p.id,
            };
            if !pane.parent.is_empty() && pane.name.is_empty() {
                pane.name = crate::sub::names::legacy(&pane);
            }
            Some(pane)
        })
        .collect())
}

impl Pane {
    /// Started by hand in a shell of the person's: its pane is never closed for it.
    pub fn own_shell(&self) -> bool { !self.managed && self.alive != Some(false) }

    /// When its mark of the model was set: with a switch, else as it started.
    pub(crate) fn marked_at(&self) -> i64 { self.model_at.max(self.since.map_or(0, |at| at as i64)) }

    /// Whether its mark of the model is newer than the last reply, of this time: what was seen last is true. Of a reply
    /// whose time isn't known (0) nothing is said.
    pub(crate) fn marks_after(&self, replied: i64) -> bool { !self.model.is_empty() && replied != 0 && replied <= self.marked_at() }
}

/// Labels a terminal: its `key` is `value`.
pub fn tag(pane: &str, k: &str, value: &str) {
    if wired::is(pane) { return wired::label(pane, &key(k), value); }
    if k == "task_title" && under() == Mux::Tmux {
        // Keep the extra words out of the process list.
        if tmux::label_words(pane, &key(k), value).is_err() { untag(pane, k); }
        return;
    }
    under().label(pane, &key(k), value)
}

/// A terminal's label, "" when it has none.
pub fn tagged(pane: &str, k: &str) -> String {
    if wired::is(pane) { return wired::labelled(pane, &key(k)); }
    under().labelled(pane, &key(k))
}

/// `tagged`, where tmux not answering is no empty label.
pub(crate) fn try_tagged(pane: &str, k: &str) -> Result<String, String> {
    if wired::is(pane) || under() != Mux::Tmux { return Ok(tagged(pane, k)); }
    mallee_mux::tmux::try_labelled(pane, &key(k))
}

/// Whether this pane's agent is a sub of the one in `main`, or a sub of its sub.
pub fn is_sub_of(pane: &str, main: &str) -> bool {
    // (tmux takes no name for the pane it is asked from)
    let parent = |p: &String| Some(p).filter(|p| !p.is_empty()).map(|p| tagged(p, "parent"));
    std::iter::successors(Some(pane.to_string()), parent).skip(1).take(8).any(|p| p == main)
}

/// The conversation its agent is in, as its terminal's labels say, "" while they do not. An opencode's hooks alone say it:
/// one remembered from before may be another by now. A sub on another machine has its hooks there and says none here: it
/// goes by its terminal and when it was started, which no other agent has and one started again after a lost connection keeps.
// ponytail: a /clear or /new typed in its terminal is not seen; its machine would have to be asked as the words are written
pub fn in_conversation(pane: &str, agent: &str) -> String {
    let said = tagged(pane, "session");
    let known = if said.is_empty() { last_conv(pane, agent) } else { said };
    // (a stream's terminal takes no words)
    if !known.is_empty() || tagged(pane, "machine").is_empty() || !tagged(pane, "stream").is_empty() { return known; }
    let since = tagged(pane, "since");
    if since.is_empty() { since } else { format!("{pane} since {since}") }
}

/// Whether an agent's conversation is only the one its window says (`session`, by mallee's plugin in opencode). The
/// one mallee last saw there (`conv`) says nothing of it, for /new leaves that; where none is said, none is known.
pub(crate) fn says_itself(agent: &str) -> bool { agent == "opencode" }

/// The turn to start an agent, until dropped: held till its pane is there and says its conversation, whoever asks next
/// sees it.
/// Not waited for long: threads are opened on the screen's thread.
pub(crate) const ANOTHER_STARTS: &str = "Another Mallee is starting an agent";

pub(crate) fn start_turn() -> Result<std::fs::File, String> {
    // (the lock files::turn takes for that folder, as a mallee before this does)
    let lock = crate::config_file("locks").join(".mallee.lock");
    let failed = |e: std::io::Error| format!("{}: {e}", lock.display());
    std::fs::create_dir_all(crate::config_file("locks")).map_err(failed)?;
    let file = std::fs::File::options().write(true).create(true).truncate(false).open(&lock).map_err(failed)?;
    let began = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::Error(e)) => return Err(failed(e)),
            Err(std::fs::TryLockError::WouldBlock) if began.elapsed().as_secs() >= 3 => return Err(format!("{ANOTHER_STARTS} · try again")),
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
}

/// The turn for a new conversation: only where the agent alone will say which it is.
pub(crate) fn starts(agent: &str) -> Result<Option<std::fs::File>, String> {
    says_itself(agent).then(start_turn).transpose()
}

/// `can_resume` of the panes there are now, but for those that are closed for it, and the turn to start it: to be
/// held until `open` has returned and its pane is tagged with it (`conv`), so that of two who ask at once one starts it.
pub fn resuming(c: &Conversation, closed: impl Fn(&Pane) -> bool) -> Result<std::fs::File, String> {
    let turn = start_turn()?;
    unopened(c, closed)?;
    Ok(turn)
}

/// The look of `resuming`, for one that has the turn.
pub(crate) fn unopened(c: &Conversation, closed: impl Fn(&Pane) -> bool) -> Result<(), String> {
    let mut now = try_all_panes()?;
    now.retain(|p| p.agent == c.agent && !closed(p) && p.alive.unwrap_or_else(|| alive(&p.id)));
    can_resume(c, &now)
}

/// The conversation mallee last saw a terminal's agent in, "" for one that says its own.
pub fn last_conv(pane: &str, agent: &str) -> String {
    if says_itself(agent) { String::new() } else { tagged(pane, "conv") }
}

/// Whether an agent can be started again on a conversation, else why not: asked right before it is, with the panes as
/// they are then. One that has it open, by its terminal's labels or its own process, or may have it, is not joined by a
/// second: two would write to it. One that says nothing may have it only if it was written to since that agent began, so a
/// thread at rest from before goes on beside it; one that mallee started has no label only if it was started new (codex's
/// hook is silent until it is spoken to), so only if it was begun since. An opencode that doesn't say what it shows may
/// always show this one.
// ponytail: an older one taken up by hand (/resume) in an agent without mallee's hooks is not seen: where mallee started that
// agent, never; else until something is written there
pub fn can_resume(c: &Conversation, panes: &[Pane]) -> Result<(), String> {
    let agent = c.agent;
    for p in panes.iter().filter(|p| p.agent == agent && p.alive != Some(false) && p.in_directory(&c.cwd)) {
        let has = crate::koala::Target::of(p).conv;
        if has == c.id {
            // labelled now, if only its process said so: whoever sends again finds it by that
            if p.conversation() != c.id && p.terminal.is_none() { tag(&p.id, "conv", &c.id); }
            return Err(format!("Another {agent} has this thread open. Nothing was sent. Send again."));
        }
        if !has.is_empty() { continue; }
        if says_itself(agent) {
            // on its start page, as its window says while it runs: it shows none
            if followed_elsewhere(&tagged(&p.id, "start")) { continue; }
            return Err(format!("An {agent} in this folder doesn't say which thread it shows. Nothing was sent. Close or restart that {agent}, then send again."));
        }
        let pid = p.terminal.as_ref().map_or(p.pid, |sh| sh.group);
        // (one started ahead of any message has none)
        if crate::threads::may_have(c, &pid.to_string(), p.managed) && tagged(&p.id, "ahead").is_empty() {
            return Err(format!("Another {agent} in this folder doesn't say which thread it shows, and it may be this one. Nothing was sent. Close that {agent}, then send again."));
        }
    }
    Ok(())
}

/// Takes a terminal's label off.
pub fn untag(pane: &str, k: &str) {
    if wired::is(pane) { let _ = wired::unlabel(pane, &key(k)); return; }
    under().unlabel(pane, &key(k))
}

/// What the terminal shows, as text.
pub fn capture(pane: &str) -> String {
    // nothing is read off a screen it doesn't have: an agent's words would be taken for its prompts
    if wired::is(pane) { return String::new(); }
    under().capture(pane)
}

/// What an ended terminal's program said last, "" for nothing. tmux writes under it that the pane is dead, and moves the screen up
/// a row for that: the only line of a program that ended at once stands above what is shown.
pub(crate) fn last_said(pane: &str) -> String {
    last_line(&final_screen(pane)).to_owned()
}

pub(crate) fn final_screen(pane: &str) -> String {
    if wired::is(pane) { return wired::screen(pane); }
    if under() == Mux::Tmux { tmux::run(&["capture-pane", "-p", "-J", "-S", "-1", "-t", pane]).unwrap_or_default() } else { capture(pane) }
}

pub(crate) fn last_line(screen: &str) -> &str {
    screen.lines().rev().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("Pane is dead")).unwrap_or("")
}

/// Whether a key of mallee's may go to this agent: none into agy's menu at its limit, where Enter buys.
// ponytail: a menu drawn between this look and the key, some ms, still gets it
pub(crate) fn may_key(pane: &str, agent: &str) -> Result<(), String> {
    if agent == "agy" && mallee_threads::usage::menu_stands(agent, &capture(pane)) { return Err(format!("{agent} is {}. No key was pressed.", crate::sub::AT_LIMIT)); }
    Ok(())
}

/// Presses keys, by tmux's names: Enter, Escape, C-c, Down.
pub fn keys(pane: &str, keys: &[&str]) -> Result<(), String> {
    if wired::is(pane) { return Err("This thread has no screen to press keys on.".into()); }
    may_key(pane, &tagged(pane, "agent"))?;
    under().keys(pane, keys)
}

/// Stops the agent's turn by its own keys. opencode takes two Escapes, and two that come together as one.
pub(crate) fn stop(pane: &str, agent: &str) -> Result<(), String> {
    let works = |screen: &str| crate::detail_of(agent, screen).working && !crate::asks::may_ask(agent, screen) && !crate::live::sign_in(screen);
    stop_by(crate::slash::stop_keys(agent), |key| keys(pane, &[key]), || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        // (a screen caught half drawn is looked at again)
        works(&crate::session::settled(|| capture(pane), works))
    })
}

/// The first key, and each after it only while `works` says there is a turn to stop still: at rest or at a
/// question it would do something else.
fn stop_by(stop: &[&str], key: impl Fn(&str) -> Result<(), String>, works: impl Fn() -> bool) -> Result<(), String> {
    for (n, k) in stop.iter().enumerate() {
        if n > 0 && !works() { break; }
        key(k)?;
    }
    Ok(())
}

/// The agent's next mode, by shift+tab: the mode its screen says once it has changed. A second press before
/// a slow screen catches up would go past it. `NO_MODE`: no key went.
// ponytail: a question drawn between this look and the key, some ms, still gets it
pub(crate) fn next_mode(pane: &str, agent: &str) -> Result<Option<String>, String> {
    let mode = || mode_now(agent, &capture(pane));
    let was = Some(mode_said(agent, &capture(pane)).ok_or(NO_MODE)?);
    keys(pane, &["BTab"])?;
    let now = moved(&was, mode, || std::thread::sleep(std::time::Duration::from_millis(100)));
    Ok(if now.as_deref() == Some("manual") { mode_there(pane, agent) } else { now })
}

/// The mode an agent is in, looked at twice where that is claude's normal one: a screen half drawn shows no mode's name either.
pub(crate) fn mode_there(pane: &str, agent: &str) -> Option<String> {
    let mode = || mode_now(agent, &capture(pane));
    let now = mode();
    if now.as_deref() != Some("manual") { return now; }
    std::thread::sleep(std::time::Duration::from_millis(300));
    mode()
}

pub(crate) const NO_MODE: &str = "The agent asks something, or its screen shows no mode. No key was pressed.";

/// The mode a screen says. claude's normal one often has no name there, and two more are never chosen here, only gone on from.
pub(crate) fn mode_now(agent: &str, screen: &str) -> Option<String> {
    crate::live::mode(agent, screen).or_else(|| {
        if agent != "claude" { return None; }
        let foot: Vec<&str> = screen.lines().filter(|l| !l.trim().is_empty()).rev().take(4).collect();
        let named = [("bypass permissions on", "bypass permissions"), ("don't ask on", "don't ask")].into_iter()
            .find(|(says, _)| foot.iter().any(|l| l.contains(says))).map(|(_, mode)| mode);
        named.or_else(|| tmux::claude_normal(screen).then_some("manual")).map(String::from)
    })
}

/// The mode a screen says, where shift+tab only changes that: on claude's question about an edit, and on its plan, it says yes to
/// all edits. A question stands in place of the mode, so one that mallee doesn't know gets no key either.
pub(crate) fn mode_said(agent: &str, screen: &str) -> Option<String> {
    mode_now(agent, screen).filter(|_| !crate::asks::may_ask(agent, screen) && !(agent == "claude" && tmux::claude_offers_tab(screen)))
}

#[test]
fn shift_tab_goes_only_where_the_screen_says_a_mode_and_asks_nothing() {
    let rule = "─".repeat(80);
    let rests = |foot: &str| format!("⏺ Done.\n{rule}\n❯ \n{rule}\n  {foot}\n");
    assert_eq!(mode_said("claude", &rests("⏸ plan mode on (shift+tab to cycle)")).as_deref(), Some("plan"));
    let asks = format!("{rule}\n Edit file\n\n   till.ts\n\n Do you want to make this edit to till.ts?\n ❯ 1. Yes\n   2. Yes, allow all edits during this session (shift+tab)\n   3. No\n\n Esc to cancel\n");
    assert_eq!(mode_said("claude", &rests("-- INSERT -- ⏵⏵ bypass permissions on (shift+tab to cycle)")).as_deref(), Some("bypass permissions"));
    assert_eq!(mode_said("claude", &rests("⏵⏵ don't ask on (shift+tab to cycle)")).as_deref(), Some("don't ask"));
    assert_eq!(mode_said("claude", &rests("‼ bypass permissions on")).as_deref(), Some("bypass permissions"), "another sign");
    // its normal mode, by the feet it was seen with and by the person's own status lines
    for foot in ["? for shortcuts", "-- INSERT --", "-- INSERT -- ? for shortcuts", "esc to interrupt", "⏸ manual mode on", "-- INSERT -- ⏸ manual mode on",
        "", "garden main", "❯ garden main", "plan: 3 left? · opus", "garden main · 12%\n  plan? 2 of 5", "garden main\n  -- INSERT --", "❯ garden main\n  -- INSERT --"] {
        assert_eq!(mode_said("claude", &rests(foot)).as_deref(), Some("manual"), "{foot}");
        // (a foot without the box over it says nothing)
        if !foot.contains("mode") { assert_eq!(mode_said("claude", &format!("{asks}\n  {foot}\n")), None, "{foot}"); }
    }
    let hint = rests("? for shortcuts").replace("❯ ", "❯\u{a0}Try \"fix it\"");
    assert_eq!(mode_said("claude", &hint).as_deref(), Some("manual"));
    // the words of that foot in a reply, or the whole box higher up, are none
    let unknown = " Some new question of claude's\n   Yes, to everything (shift+tab)\n";
    for question in [asks.as_str(), unknown] {
        for above in ["⏺ Press ? for shortcuts\n".to_string(), "⏺ It says\n  ? for shortcuts\n".into(), rests("? for shortcuts")] {
            assert_eq!(mode_said("claude", &format!("{above}{question}")), None, "{above}{question}");
        }
    }
    let whole = rests("garden main");
    // a box half drawn, a list or a question's keys under it, a mode cut off or not known
    for screen in [whole.replacen(&format!("{rule}\n"), "", 1), whole.replace(&format!("{rule}\n  garden"), "  garden"), whole.replace("❯ \n", "\n"),
        rests("Go on?\n  ❯ Yes\n    No"), rests("1. Yes\n  2. No"), rests("Go on? · Esc to cancel"), rests("garden main\n  ⏵⏵ au"), rests("⏵⏵ some new mode on"), rests("Press Ctrl-C again to exit"),
        rests("❯ Yes\n    No\n  -- INSERT --"),
        // the person's own line, refused on purpose: like a list, with a mode's sign, or a rule that could be the box's edge
        rests("❯ garden main\n  12%"), rests("⏸ Some song"), rests("⏵ Some song"), rests(&format!("garden main\n{rule}"))] {
        assert_eq!(mode_said("claude", &screen), None, "{screen}");
    }
    // offered over a whole box: claude's notice, and something new. Its own row, cut off, is no offer
    let plan = rests("⏸ plan mode on (shift+tab to cy…");
    assert_eq!(mode_said("claude", &plan).as_deref(), Some("plan"));
    for over in ["enter to stay in auto mode · shift+tab to leave for accept edits mode and stop · esc to cancel", "Something new (shift+tab)"] {
        for screen in [&whole, &plan] { assert_eq!(mode_said("claude", &format!("{over}\n{screen}")), None, "{over}\n{screen}"); }
    }
    assert_eq!(mode_said("claude", &whole.replace("❯ \n", "  ❯ \n")), None, "a field of something else");
    for screen in ["", &asks, unknown, &rests("-- INSERT -- ⏵⏵ au"), &rests("? for shortcuts").replace("❯ ", "❯ And the f"), "? for shortcuts\n❯ \n"] {
        assert_eq!(mode_said("claude", screen), None, "{screen}");
    }
}

/// What `now` says once it is something else than `was`; what it says after 3 s if it never is.
fn moved(was: &Option<String>, mut now: impl FnMut() -> Option<String>, wait: impl Fn()) -> Option<String> {
    for _ in 0..30 {
        wait();
        let is = now();
        if is.is_some() && is != *was { return is; }
    }
    now()
}

/// Types a message into the agent and sends it.
pub fn say(pane: &str, agent: &str, text: &str, who: Who) -> Result<(), String> {
    let was = stamp(pane, self::pid(pane));
    let input = input_lock(pane, agent);
    if let Some(new) = moved_to(pane, was.as_deref()) { drop(input); return say(&new.id, agent, text, who); }
    let _input = input?;
    say_locked(pane, agent, text, None, who)
}

/// As `say_to` (`say` where there is no owner), if it `may` still go once the lock is had: another mallee can have typed
/// meanwhile, and the agent be at work on that.
pub(crate) fn say_if(pane: &str, agent: &str, owner: Option<&Pane>, text: &str, who: Who, may: impl Fn(&Pane) -> Result<(), String>) -> Result<(), String> {
    let was = stamp(pane, owner.map(|o| o.pid).or_else(|| self::pid(pane)));
    let input = input_lock(pane, agent);
    if let Some(new) = moved_to(pane, was.as_deref()) { drop(input); return say_if(&new.id, agent, owner.map(|_| &new), text, who, may); }
    let _input = input?;
    let panes = all_panes();
    let p = match owner {
        Some(owner) => owner.current(&panes)?,
        None => panes.iter().find(|p| p.id == pane && p.agent == agent).ok_or("The agent changed or exited. Check Terminal.")?,
    };
    may(p)?;
    say_to_locked(owner.unwrap_or(p), text, None, who)
}

/// Words to an agent without a screen: a line of what it reads.
pub(crate) fn say_stream(p: &Pane, words: &str, who: Who) -> Result<(), String> {
    crate::halt::may(&p.id, who)?;
    let dir = std::path::Path::new(&p.stream);
    let wire = mallee_driver::wire::at(dir);
    let pictures = if wire.can(dir).images { wired::pictures(words) } else { Vec::new() };
    wire.tell(dir, words, &pictures).map_err(untold)?;
    wired::note_said(dir, words);
    Ok(())
}

/// A wire's state as every sender here reads it (`sub::maybe_sent`), across machines too.
fn untold(u: mallee_driver::wire::Untold) -> String {
    use mallee_driver::wire::Untold;
    match u {
        Untold::NotSent(why) => why,
        Untold::NotKnown(why) => format!("What you sent {} there: {why}", crate::remote::machine::MAYBE_SENT),
    }
}

/// Why words are not typed to an agent that left the conversation they were written for.
pub const ANOTHER: &str = "is in another conversation now";

/// Types a message into the agent and sends it, if it is in this conversation: asked under the lock it is typed under,
/// and by what is typed again before its Enter.
/// `waited`: it goes by itself, as the agent came to rest.
pub fn say_in(pane: &str, agent: &str, conversation: &str, text: &str, waited: bool) -> Result<(), String> {
    let sent_at = crate::acts::now();
    let was = stamp(pane, self::pid(pane));
    let input = input_lock(pane, agent);
    if let Some(new) = moved_to(pane, was.as_deref()) { drop(input); return say_in(&new.id, agent, conversation, text, waited); }
    let _input = input?;
    let owner = try_all_panes()?.into_iter().find(|p| p.id == pane && p.agent == agent)
        .ok_or("The agent changed or exited. Check Terminal.")?;
    // here as it is listed: a shell's agent says its conversation by its process, not by a label
    let now = if owner.machine.is_empty() { owner.conversation().to_string() } else { in_conversation(pane, agent) };
    if now != conversation { return Err(format!("The agent {ANOTHER}. Nothing was sent.")); }
    // a sub's first task goes first (`sub::give_held` types it, by `say_to`)
    if !tagged(pane, "pending").is_empty() { return Err("The agent doesn't have its first task yet. Nothing was sent.".into()); }
    if waited { crate::acts::may_go_unseen(&owner)?; }
    say_to_locked(&owner, text, None, if waited { Who::Itself } else { Who::Person(sent_at) })?;
    if !waited { crate::acts::goes_on(pane, sent_at); }
    Ok(())
}

/// How many seconds an agent has to come up (`session::ready`), and some over: who waits for it hears how that ended.
const STARTING: i64 = 35;

/// On the pane of an agent that didn't show its message box in the time it had. Taken off once a box is seen there.
pub(crate) const BOXLESS: &str = "boxless";
pub(crate) const NO_BOX: &str = "The agent hasn't shown its message box. Nothing was sent.";

/// Says that whoever opened this pane still waits for its agent to take words. Taken off (`untag`) once it does.
pub(crate) fn starts_up(pane: &str) { tag(pane, "starting", &crate::session::now().to_string()) }

/// Whether its agent is still starting: what is typed now it may drop, or take for something else. One left behind by a
/// mallee that was killed counts for no longer than an agent has.
pub fn starting(pane: &str) -> bool {
    tagged(pane, "starting").parse::<i64>().is_ok_and(|at| (0..STARTING).contains(&(crate::session::now() - at)))
}

/// Before words are typed, never on a screen's thread: waits while the agent starts, or until they are called `off`.
/// Refused where it never said it was up.
pub(crate) fn wait_started(pane: &str, off: impl Fn() -> bool) -> Result<(), String> {
    if !starting(pane) { return Ok(()); }
    while !off() && starting(pane) { std::thread::sleep(std::time::Duration::from_millis(100)); }
    if tagged(pane, "starting").is_empty() { Ok(()) } else { Err(STILL_STARTING.into()) }
}

pub(crate) const STILL_STARTING: &str = "The agent is still starting. Nothing was sent. Send again.";

/// Desktop input already runs off the UI thread. Wait through a phone paste
/// instead of dropping a queued message or sub report on lock contention.
fn input_lock(pane: &str, agent: &str) -> Result<std::fs::File, String> {
    reach(pane)?;
    wait_started(pane, || false)?;
    let file = pane_file(pane, "input")?;
    if let Err(e) = file.try_lock() {
        if let std::fs::TryLockError::Error(e) = e { return Err(e.to_string()); }
        file.lock().map_err(|e| e.to_string())?;
        let screen = capture(pane);
        if crate::asks::on_pane(pane, agent, &screen).is_some() || crate::live::sign_in(&screen) {
            return Err("Check the agent's question before sending.".into());
        }
    }
    Ok(file)
}

/// Whether what the new one says it took over (`took`) is the thread these words were for.
fn took(said: &str, pane: &str, was: Option<&str>) -> bool {
    said.split_once(' ').is_some_and(|(old, stamp)| old == pane && was == Some(stamp))
}

/// What the one that takes over says it took (`took`): the pane, and its stamp. On one row: tmux's labels are read a line each.
pub(crate) fn taking(pane: &str, pid: u32) -> String { format!("{pane} {}", stamp(pane, Some(pid)).unwrap_or_default()) }

/// What tells a pane from a later one with the same number: its program, and the multiplexer's server. A thread with no
/// terminal has a name of its own. None where nothing is known of it.
pub(crate) fn stamp(pane: &str, pid: Option<u32>) -> Option<String> {
    if wired::is(pane) { return Some("w".into()); }
    let server = if under() == Mux::Tmux { tmux::run(&["display-message", "-p", "#{pid} #{start_time}"]).ok()? } else { String::new() };
    pid.map(|pid| format!("{pid} {}", server.trim()))
}

/// The one that took the place of a thread gone to another terminal or back (`sub::to_terminal`), said on it before
/// the old one closed: words that waited for the move are for it.
fn moved_to(pane: &str, was: Option<&str>) -> Option<Pane> {
    // (not `there`: a closed thread with no terminal has its labels a moment after its process is gone)
    if alive(pane) { return None; }
    let new = by_label("took").ok()?.into_iter().find(|(new, said)| took(said, pane, was) && alive(new))?.0;
    all_panes().into_iter().find(|p| p.id == new)
}

/// The same, as an id: what a screen goes along to.
pub(crate) fn successor(pane: &str, was: Option<&str>) -> Option<String> { moved_to(pane, was).map(|p| p.id) }

/// For an opencode pane held in ask or plan, re-checks its configuration before sending a message.
pub(crate) fn check_opencode_mode(pane: &str, agent: &str) -> Result<(), String> {
    if agent != "opencode" { return Ok(()); }
    let mode = tagged(pane, "mode");
    if !matches!(mode.as_str(), "ask" | "plan") { return Ok(()); }
    if !tagged(pane, "machine").is_empty() {
        return Err("opencode in ask or plan mode is not supported on another machine".into());
    }
    let dir = cwd(pane);
    if dir.is_empty() {
        return Err("opencode working folder could not be checked".into());
    }
    crate::agents::opencode_ask_allowed(std::path::Path::new(&dir), &[])
}

pub(crate) fn say_locked(pane: &str, agent: &str, text: &str, by: Option<&crate::switching::Held>, who: Who) -> Result<(), String> {
    if !wired::is(pane) && under() != Mux::Tmux {
        check_opencode_mode(pane, agent)?;
        return say_elsewhere(pane, agent, None, text, by, who);
    }
    let owner = all_panes().into_iter().find(|p| p.id == pane && p.agent == agent)
        .ok_or("The agent changed or exited. Check Terminal.")?;
    say_to_locked(&owner, text, by, who)
}

pub(crate) fn say_to(owner: &Pane, text: &str, who: Who) -> Result<(), String> {
    let was = stamp(&owner.id, Some(owner.pid));
    let input = input_lock(&owner.id, &owner.agent);
    if let Some(new) = moved_to(&owner.id, was.as_deref()) { drop(input); return say_to(&new, text, who); }
    let _input = input?;
    say_to_locked(owner, text, None, who)
}

/// Sends words that were typed into the agent's box before, by the Enter they still wait for. False, and nothing pressed,
/// where they don't stand there alone: someone sent or changed them, or the box can't be read.
pub(crate) fn send_typed(owner: &Pane, words: &str, who: Who) -> Result<bool, String> {
    let (pane, agent) = (&owner.id, &owner.agent);
    let _input = input_lock(pane, agent)?;
    check_opencode_mode(pane, agent)?;
    crate::switching::may_type(pane, None)?;
    let asked = try_asked(pane)?;
    let screen = tmux::screen(pane, agent);
    if !takes_words(Some(owner.current(&try_all_panes()?)?), agent, &screen) { return Err(format!("{} Nothing was sent.", no_prompt(agent, &screen))); }
    if tmux::pasted_alone(agent, &screen, words) != Some(true) { return Ok(false); }
    crate::halt::may(pane, who)?;
    crate::acts::mark(pane, crate::acts::Act::Began);
    match enter_unless_asked(pane, &asked) {
        Ok(true) => Ok(true),
        Ok(false) => Err("The agent asks something now. Nothing was sent.".into()),
        Err(e) => Err(format!("The task {} there. {e}", crate::remote::machine::MAYBE_SENT)),
    }
}

pub(crate) fn say_to_locked(owner: &Pane, text: &str, by: Option<&crate::switching::Held>, who: Who) -> Result<(), String> {
    let (pane, agent) = (&owner.id, &owner.agent);
    if by.is_none() { crate::models::check_slash_model(agent, text)?; }
    if wired::is(pane) {
        owner.current(&try_all_panes()?)?;
        return say_stream(owner, text, who);
    }
    check_opencode_mode(pane, agent)?;
    if !tagged(pane, BOXLESS).is_empty() {
        if !crate::session::box_there(agent, &tmux::screen(pane, agent)) { return Err(NO_BOX.into()); }
        untag(pane, BOXLESS);
    }
    if under() != Mux::Tmux { return say_elsewhere(pane, agent, Some(owner), text, by, who); }
    crate::switching::may_type(pane, by)?;
    crate::halt::may(pane, who)?;
    let asked = asked(pane);
    // refused, and whether that is only that tmux didn't answer, or its list came without the pane: no word on the agent
    let seen = || -> Result<(), (bool, String)> {
        let unread = |e| (true, e);
        let panes = try_all_panes().map_err(unread)?;
        let p = owner.current(&panes).map_err(|e| (panes.iter().all(|p| p.id != *pane), e))?;
        let screen = mallee_mux::one_pane(tmux::run(&["capture-pane", "-p", "-J", "-t", pane]).map_err(unread)?);
        let now = try_asked(pane).map_err(unread)?;
        if !takes_words(Some(p), agent, &screen) || newer(&now, &asked) { return Err((false, no_prompt(agent, &screen))); }
        crate::halt::may(pane, who).map_err(|e| (false, e))
    };
    // How often it may still be looked at again, 5 seconds in all; None before anything is pasted, when a refusal loses
    // nothing. With several mallees sending at once one look failed between the paste and the Enter, and the words of an
    // agent that was there all the while were left in its box, in everybody's way.
    const AGAIN: u32 = 50;
    let again = std::cell::Cell::new(None);
    let ready = || loop {
        match (seen(), again.get()) {
            (Err((true, _)), Some(left @ 1..)) => again.set(Some(left - 1)),
            (said, _) => return said.map_err(|(_, e)| e),
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let waited = || again.get().is_some_and(|left| left < AGAIN);
    if asked.1 { ready()?; std::thread::sleep(undrawn(&asked.0)); }
    crate::sub::at_prompt(owner)?;
    let act = crate::acts::said_to(owner.current(&all_panes())?);
    // The last thing before the paste, and after that wait: a person can have begun to type there meanwhile. Looked at for half
    // a second, for an agent draws in pieces. A terminal that takes whole lines (`lines`) echoes them, and has no box to look in.
    let look = || {
        let lines = tmux::line_input(pane)?;
        if lines { tmux::check_draft(pane, agent)?; } else { tmux::check_box(agent, &tmux::box_screen(pane, agent)?, true)?; }
        Ok::<_, String>(lines)
    };
    let mut looks = 0;
    let lines = loop {
        match look() {
            Ok(lines) => break lines,
            Err(_) if crate::acts::just_sent(pane) => {}
            Err(e) if looks == 5 => return Err(e),
            Err(_) => looks += 1,
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    crate::acts::mark(pane, act);
    let said = mallee_mux::tmux::say_checked(pane, agent, text, &not_asked_since(&asked), |typed| {
        // Someone can type there while it is waited for: the box is read after the last wait, and where it can't be read
        // nothing goes after one.
        let Some(typed) = typed.filter(|_| !lines) else {
            ready()?;
            if again.get().is_none() { again.set(Some(AGAIN)); }
            return if waited() { Err("Its message box can't be read.".into()) } else { Ok(()) };
        };
        // a slow agent draws the words late: Enter before that would be part of them
        let look = || ready().map(|()| tmux::screen(pane, agent));
        let whole = |screen: &str| !screen.trim().is_empty() && stands(pane, agent, screen, typed) && (!waited() || tmux::pasted_alone(agent, screen, typed) == Some(true));
        loop {
            if !tmux::arrived(agent, typed, look, whole)? { return Err("The prompt changed after paste.".into()); }
            let left = again.get();
            ready()?;
            if again.get() == left { return Ok(()); }
        }
    });
    // (a long paste takes longer than the mark is news)
    if said.is_ok() { crate::acts::mark(pane, act); crate::acts::went(pane, text); }
    said
}

/// Whether the words typed stand in the agent's message box, as far as that can be read. Seen there, a question answered
/// before them is gone, however short a while ago: its key was read before they were, and where a message is written none
/// stands. Its hold goes now, under the lock and before the Enter: the next question can be in the same words.
/// Not to be read is no hindrance here, for the box was read before anything was typed, and was empty: a command or a word that
/// opens a menu, words without a letter, a paste that the agent folds its own way, one taller than the box, a box in a form not known here.
fn stands(pane: &str, agent: &str, screen: &str, words: &str) -> bool {
    let seen = tmux::pasted(agent, screen, words);
    if seen == Some(true) { untag(pane, "tried"); }
    seen != Some(false)
}

const NO_PROMPT: &str = "The agent is no longer at a chat prompt. Check Terminal.";

/// Why its screen takes no words now.
fn no_prompt(agent: &str, screen: &str) -> String {
    if mallee_threads::usage::menu_stands(agent, screen) { format!("{agent} is {}. Look at its screen in the terminal.", crate::sub::AT_LIMIT) } else { NO_PROMPT.into() }
}

/// Whether words typed on this screen are a message: at a question, the Enter after them would take its marked choice.
fn takes_words(p: Option<&Pane>, agent: &str, screen: &str) -> bool {
    !(screen.trim().is_empty() || p.is_some_and(|p| p.state == "asks" && !crate::session::stopped_short(agent, screen) || crate::sub::background_question(p, screen))
        || crate::asks::on_screen(agent, screen).is_some() || crate::live::sign_in(screen)
        || (agent == "codex" && crate::session::codex_locked(screen))
        // (agy's menu at its limit stands under its box: Enter there buys)
        || mallee_threads::usage::menu_stands(agent, screen))
}

/// What the agent asked leave for last, and whether its hooks still say it asks.
fn asked(pane: &str) -> (String, bool) { (tagged(pane, "permission"), tagged(pane, "state") == "asks") }

/// `asked`, where tmux not answering is no "nothing".
pub(crate) fn try_asked(pane: &str) -> Result<(String, bool), String> { Ok((try_tagged(pane, "permission")?, try_tagged(pane, "state")? == "asks")) }

/// Presses Enter unless the agent asked leave since `before` was read, in one step of tmux's: whether it was pressed.
// ponytail: elsewhere than in tmux there is no such step
pub(crate) fn enter_unless_asked(pane: &str, before: &(String, bool)) -> Result<bool, String> {
    if under() != Mux::Tmux { return keys(pane, &["Enter"]).map(|()| true); }
    may_key(pane, &tagged(pane, "agent"))?;
    mallee_mux::tmux::enter_if(pane, &not_asked_since(before))
}

/// Whether the agent asked leave for something new since `before` was read: its hook notes that, then says "asks", so a
/// fresh request isn't taken for the one an "Interrupted" on its screen was about, before its box is drawn.
fn asked_since(pane: &str, before: &(String, bool)) -> bool { newer(&asked(pane), before) }

fn newer(now: &(String, bool), before: &(String, bool)) -> bool {
    now.0 != before.0 || (now.1 && !before.1)
}

/// The opposite of `asked_since`, as a tmux format.
fn not_asked_since(before: &(String, bool)) -> String {
    let mut request = String::new();
    for c in before.0.chars() {
        if matches!(c, '#' | ',' | '}') { request.push('#'); }
        request.push(c);
    }
    let rests = if before.1 { "1".into() } else { format!("#{{!=:#{{@{}}},asks}}", key("state")) };
    format!("#{{&&:#{{==:#{{@{}}},{request}}},{rests}}}", key("permission"))
}

/// How long to wait before a second look where the hooks say it asks and its screen that it rests: no hook tells a request
/// that was refused from one whose box isn't drawn yet. claude's and codex's say when it was made (`pid-seconds`): a new
/// one is given two seconds from then (both times are whole seconds, so up to three).
// ponytail: a box that takes longer than that to be drawn can still get the words, not the Enter
pub(crate) fn undrawn(request: &str) -> std::time::Duration {
    let age = request.rsplit('-').next().and_then(|at| at.parse::<i64>().ok()).map(|at| crate::session::now() - at);
    std::time::Duration::from_millis(match age { Some(0 | 1) => 2000, Some(2) => 1000, _ => 400 })
}

/// Ghostty gives no screen out: whether the agent asks something there can't be seen, so nothing is typed.
fn can_look(mux: Mux) -> Result<(), String> {
    if mux != Mux::Ghostty { return Ok(()); }
    Err("Mallee can't run agents in Ghostty's own terminals: it can't see there whether one asks something. Nothing was sent. Start mallee without MALLEE_MUX=ghostty: its agents then run in tmux.".into())
}

const HC_ASKS: &str = "The agent may still ask for something, and hc presses Enter at once. Nothing was sent. Send this in its terminal.";

/// A message typed and sent outside tmux, looked at before the paste and before Enter as there.
// ponytail: hc pastes and presses Enter in one go (`hc send`; it has no paste alone), so there is no look between the two:
// a question that comes up just then can still get it, and where the agent may be asking already nothing is sent
fn say_elsewhere(pane: &str, agent: &str, owner: Option<&Pane>, text: &str, by: Option<&crate::switching::Held>, who: Who) -> Result<(), String> {
    if by.is_none() { crate::models::check_slash_model(agent, text)?; }
    let mux = under();
    can_look(mux)?;
    crate::switching::may_type(pane, by)?;
    let asked = asked(pane);
    let ready = || {
        let panes = all_panes();
        let p = match owner {
            Some(owner) => Some(owner.current(&panes)?),
            None => panes.iter().find(|p| p.id == pane && p.agent == agent),
        };
        let screen = capture(pane);
        if !takes_words(p, agent, &screen) || asked_since(pane, &asked) { return Err(no_prompt(agent, &screen)); }
        crate::halt::may(pane, who)
    };
    ready()?;
    if mux == Mux::Hc && asked.1 { return Err(HC_ASKS.into()); }
    if asked.1 { std::thread::sleep(undrawn(&asked.0)); ready()?; }
    let panes = all_panes();
    match owner.or_else(|| panes.iter().find(|p| p.id == pane && p.agent == agent)) {
        Some(p) => crate::sub::at_prompt(p)?,
        // (not listed just now)
        None if !tagged(pane, "machine").is_empty() => return Err(NO_PROMPT.into()),
        None => {}
    }
    // (no colours here)
    tmux::check_box(agent, &crate::session::settled(|| capture(pane), |screen| tmux::check_box(agent, screen, false).is_ok()), false)?;
    // what fails from here on can have done its work first
    let partial = |why: String| format!("Text may already be in Terminal. Check it before retrying. {why}");
    if mux == Mux::Hc { return mux.say(pane, agent, text).map_err(partial); }
    mux.paste(pane, text).map_err(partial)?;
    // a moment for the paste to land before Enter submits it
    std::thread::sleep(std::time::Duration::from_millis(if agent == "codex" { 400 } else { 80 }));
    // only these words may stand in its editor: behind a draft left there, Enter would send both
    // ponytail: a draft is seen only once they are pasted, for how kitty and rex say a dim suggestion was not tried; and
    // with a picture's path among them, which an agent can draw as it likes, they are not looked for
    let look = || ready().map(|()| capture(pane));
    if !tmux::names_image(text, true) && !tmux::arrived(agent, text, look, |screen| stands(pane, agent, screen, text)).map_err(partial)? {
        return Err(partial("The prompt changed after paste.".into()));
    }
    ready().map_err(partial)?;
    keys(pane, &["Enter"]).map_err(partial)
}

/// Only a matching pair may hide or close an app server.
pub(crate) fn server_of(pane: &str) -> Option<String> {
    if wired::is(pane) { return None; }
    let server = tagged(pane, "server");
    (wired::is(&server) && tagged(&server, "client") == pane).then_some(server)
}

/// Ends the terminal and its program.
/// Only a pane that mallee opened, by the mark it got then: any other is the person's shell, with all that runs in it.
pub fn close(pane: &str) {
    if let Err(e) = try_close(pane) { crate::session::log(format!("not closed: {e}")); }
}

pub(crate) fn try_close(pane: &str) -> Result<(), String> {
    if wired::is(pane) { return wired::try_close(pane); }
    if try_tagged(pane, "started")? == "1" {
        if let Some(server) = server_of(pane) { wired::try_close(&server)?; }
        under().close(pane);
        if alive(pane) { return Err("The agent is still running".into()); }
    }
    Ok(())
}

/// Whether the terminal's program still runs.
pub fn alive(pane: &str) -> bool {
    if wired::is(pane) {
        // A screen follows the attached terminal even though the app server stays alive.
        let client = tagged(pane, "client");
        return (client.is_empty() || server_of(&client).as_deref() != Some(pane)) && wired::alive(pane);
    }
    under().alive(pane)
}

/// Whether the terminal is still there (closed, it is gone; its program ended, it stays).
pub fn there(pane: &str) -> bool {
    if wired::is(pane) { return wired::there(pane); }
    under().there(pane)
}

/// The process the terminal runs (its shell, or the agent it was opened with).
pub fn pid(pane: &str) -> Option<u32> {
    if wired::is(pane) { return wired::pid(pane); }
    under().pid(pane)
}

/// When the server the panes are in began: a later one counts its panes from the start again. "" where only tmux
/// would say, None when it cannot.
pub fn server_began() -> Option<String> {
    if under() != Mux::Tmux { return Some(String::new()); }
    tmux::run(&["display-message", "-p", "#{start_time}"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The folder the terminal is in now, "" when it cannot say.
pub fn cwd(pane: &str) -> String {
    if wired::is(pane) { return wired::labelled(pane, &key("cwd")); }
    under().cwd(pane)
}

/// What the agent's hooks last said it does, and its title: None when the terminal is gone.
pub fn state_and_title(pane: &str) -> Option<(String, String)> {
    if wired::is(pane) { return wired::there(pane).then(|| (tagged(pane, "state"), tagged(pane, "task"))); }
    let title = under().title(pane)?;
    // its hooks label only a terminal mallee started (or tmux's): else what Herdr says of it, at work
    // or not (an agent writing its answer shows no spinner, and would read as idle)
    let state = Some(tagged(pane, "state")).filter(|s| !s.is_empty()).unwrap_or_else(|| if under().working(pane) == Some(true) { "busy".into() } else { String::new() });
    Some((state, title))
}

/// Why the multiplexer cannot be reached from here, when a sandbox shuts it out.
pub fn shut_out() -> Option<String> {
    under().shut_out()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_known_unsent_are_given_again() {
        use mallee_driver::wire::Untold;
        assert!(crate::sub::maybe_sent(&untold(Untold::NotKnown("codex has not said that it took this".into()))));
        assert!(!crate::sub::maybe_sent(&untold(Untold::NotSent("codex has ended".into()))));
    }

    #[test]
    fn a_second_stop_key_goes_only_while_the_turn_goes_on() {
        let sent = |works: bool| {
            let sent = std::cell::RefCell::new(vec![]);
            stop_by(crate::slash::stop_keys("opencode"), |k| { sent.borrow_mut().push(k.to_string()); Ok(()) }, || works).unwrap();
            sent.into_inner()
        };
        assert_eq!((sent(true).len(), sent(false).len()), (2, 1));
    }

    #[test]
    fn nothing_is_said_where_no_screen_can_be_seen() {
        assert!(can_look(Mux::Ghostty).is_err_and(|e| e.contains("Nothing was sent")));
        for mux in [Mux::Tmux, Mux::Hc, Mux::Kitty, Mux::Rex] { assert!(can_look(mux).is_ok()); }
    }

    #[test]
    fn words_are_a_message_only_where_the_agent_does_not_ask() {
        let approval = "  Would you like to run the following command?\n\n  $ rm -rf build\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n";
        let rest = format!("• Done.\n{0}\n› \n{0}\n  GPT-6.3-Astra · ~/src/shop\n", "─".repeat(120));
        assert!(!takes_words(None, "codex", approval) && !takes_words(None, "codex", " \n") && takes_words(None, "codex", &rest));
        let asks = Pane { agent: "codex".into(), state: "asks".into(), ..Default::default() };
        assert!(!takes_words(Some(&asks), "codex", &rest) && takes_words(Some(&Pane { state: "done".into(), ..asks.clone() }), "codex", &rest));
        // claude after a no: no hook says that it rests, its screen does (seen with 2.x, 2026-12-22)
        let rule = "─".repeat(40);
        let no = format!("❯ make it\n  Did not run 1 call\n  ⎿  $ touch made-by-test\n  ⎿  Interrupted · What should Claude do instead?\n{rule}\n❯ \n{rule}\n  -- INSERT -- ⏸ manual mode on\n");
        assert!(takes_words(Some(&asks), "claude", &no));
        assert!(!takes_words(Some(&asks), "claude", &no.replace("Interrupted · What should Claude do instead?", "done")));
        // agy at its limit: the menu comes as words are pasted, and its box above it can't be read then
        let limit = format!("  Quota limit reached, it said.\n{rule}\n>\n{rule}\n");
        let menu = "Quota limit reached  (Google AI Pro)\n\n> Upgrade your plan\n  Not now\n\nKeyboard: ↑/↓ Navigate  enter Select  esc Close\n\n  auto · Gemini 4 Neon · high\n";
        // (its day long past, or a month ago: the menu stands there still)
        for day in ["Jan 2 at 6:40 AM", "Jun 30 at 6:40 AM", "Nov 23 at 6:40 AM"] { assert!(!takes_words(None, "agy", &format!("{limit}{}", menu.replace("  Not now", &format!("  Not now\n  Wait until quota resets {day}")))), "{day}"); }
        assert_eq!(no_prompt("agy", &format!("{limit}{menu}")), "agy is at its limit. Look at its screen in the terminal.");
        assert!(!takes_words(None, "agy", &format!("{limit}{menu}")) && takes_words(None, "agy", &format!("{limit}? for shortcuts        auto · Gemini 4 Neon · high\n")));
    }

    /// Words said to a claude that was refused something, by a stand-in in a tmux of its own: what came of them, and
    /// what was typed. It asked leave `ago` seconds before them. `then`: what the stand-in does after it drew its prompt, `typed` holding what it is sent.
    fn said_after_a_no(ago: i64, then: &str) -> (Result<(), String>, String) {
        let dir = std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap());
        let rule = "─".repeat(40);
        let rest = |words: &str| format!("\x1b[2J\x1b[H❯ make it\r\n  ⎿  Interrupted · What should Claude do instead?\r\n{rule}\r\n❯ {words}\r\n{rule}\r\n  ⏸ manual mode on\r\n");
        std::fs::write(dir.join("rest"), rest("")).unwrap();
        std::fs::write(dir.join("words"), rest("go on")).unwrap();
        std::fs::write(dir.join("box"), "\x1b[2J\x1b[H Bash command\r\n\r\n   rm -rf build\r\n\r\n Do you want to proceed?\r\n ❯ 1. Yes\r\n   2. No\r\n\r\n Esc to cancel\r\n").unwrap();
        let agent = format!("cd \"$MALLEE_NO\"; stty raw -echo; exec 3<&0; cat <&3 >typed & cat rest; {then}; wait");
        let pane = tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", "own", &agent]).unwrap().trim().to_string();
        for (k, v) in [("agent", "claude"), ("state", "asks")] { tag(&pane, k, v); }
        for _ in 0..250 {
            if capture(&pane).contains("manual mode on") { break; }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let owner = all_panes().into_iter().find(|p| p.id == pane).unwrap();
        tag(&pane, "permission", &format!("7-{}", crate::session::now() - ago));
        std::fs::write(dir.join("go"), "").unwrap();
        let said = say_to(&owner, "go on", Who::now());
        std::thread::sleep(std::time::Duration::from_millis(300));
        let typed = std::fs::read_to_string(dir.join("typed")).unwrap();
        let _ = tmux::run(&["kill-server"]);
        (said, typed)
    }

    /// Runs the test in a process of its own, with a home and a tmux of its own.
    fn apart(name: &str, test: impl FnOnce()) {
        if std::env::var_os("MALLEE_NO").is_some() { return test(); }
        let home = tempfile::tempdir().unwrap();
        let mut run = std::process::Command::new(std::env::current_exe().unwrap());
        run.args(["--exact", &format!("mux::tests::{name}"), "--nocapture"]);
        // (run by an agent, it is still a person that these play)
        run.env_remove("MALLEE_REVIEW_AGENT");
        for var in ["MALLEE_NO", "HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "TMUX_TMPDIR"] { run.env(var, home.path()); }
        for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX", "MALLEE_MUX_TMUX_SOCKET"] { run.env_remove(var); }
        // (programs a test puts there stand in for the real ones)
        run.env("PATH", format!("{}:{}", home.path().join("bin").display(), std::env::var("PATH").unwrap()));
        let out = run.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn offline_delivery_resumes_agys_saved_session_and_sends_once() {
        apart("offline_delivery_resumes_agys_saved_session_and_sends_once", || resume_saved(None));
    }

    #[test]
    fn a_switched_protocol_source_resumes_at_top_level() {
        apart("a_switched_protocol_source_resumes_at_top_level", || resume_saved(Some("-")));
    }

    #[test]
    fn a_switched_protocol_helper_resumes_without_the_successors_place() {
        apart("a_switched_protocol_helper_resumes_without_the_successors_place", || resume_saved(Some("%42")));
    }

    #[test]
    fn a_switching_protocol_agent_blocks_a_second_start_while_hidden() {
        apart("a_switching_protocol_agent_blocks_a_second_start_while_hidden", || resume_saved(Some(SWITCHING)));
    }

    fn resume_saved(switched: Option<&str>) {
        use crate::delivery;
        use std::{fs, os::unix::fs::PermissionsExt, path::Path};
        let here = std::env::var("HOME").unwrap();
        let home = Path::new(&here);
        assert_eq!(std::env::var("MALLEE_NO").unwrap(), here);
        fs::create_dir(home.join("bin")).unwrap();
        fs::write(home.join("stand.py"), include_str!("../tests/acp_stand.py")).unwrap();
        let program = home.join("bin/agy");
        fs::write(&program, "#!/bin/sh\nexec python3 \"$HOME/stand.py\" --play agy --home \"$HOME/stand\" \"$@\"\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();

        let start = mallee_driver::wire::Start { agent: "agy".into(), cwd: home.into(), mode: "ask".into(), ..Default::default() };
        let old = open_wired(&here, switched.unwrap_or("-"), "shop", start, Who::now()).unwrap();
        let id = tagged(&old, "session");
        if switched == Some(SWITCHING) {
            let hidden = !try_all_panes().unwrap().iter().any(|p| p.id == old);
            let source = wired::last_of("agy", &id);
            let blocked = crate::sub::go_on_wired(&old, None, Who::now()).is_err();
            wired::try_close(&old).unwrap();
            assert!(hidden && blocked);
            assert_eq!(source.as_deref(), Some(old.as_str()), "never fall through to a terminal");
            return;
        }
        if let Some(parent) = switched {
            for (key, value) in [("parent_was", parent), ("parent", SWITCHING), ("replaced_by", "%43"),
                ("worktree", &here), ("task", "the cart"), ("boards", "[\"/shop\"]"), ("branch", "cart")] {
                tag(&old, key, value);
            }
        }
        wired::try_close(&old).unwrap();
        let file = home.join("transcript_full.jsonl");
        fs::write(&file, "").unwrap();
        let head = crate::session::head(Conversation { agent: "agy", cwd: here, id: id.clone(), file, ..Default::default() }, &[]);
        let mut s = delivery::session(&head, None);
        let mut pane = None;
        let sent = delivery::resume(&mut s, &head, &mut pane, |s, _| {
            s.say("And the plums?");
            delivery::finish(s)
        });
        let new = s.pane();
        let labels = wired::labels(&new).unwrap_or_default();
        if wired::is(&new) { wired::try_close(&new).unwrap(); }
        sent.unwrap();
        if switched.is_some() {
            for k in ["parent", "name", "worktree", "task", "branch", "boards"] {
                assert!(!labels.contains_key(&key(k)), "inherited {k}");
            }
        } else {
            assert_eq!(labels[&key("name")], "shop");
        }
        assert_ne!(new, old);
        assert_eq!(pane.unwrap().agent_session, id);
        let input = fs::read_to_string(wired::dir(&new).join("in.jsonl")).unwrap();
        let calls: Vec<serde_json::Value> = input.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(calls.iter().filter(|c| c["method"] == "session/resume" && c["params"]["sessionId"] == id).count(), 1);
        let prompts: Vec<_> = calls.iter().filter(|c| c["method"] == "session/prompt").collect();
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0]["params"]["sessionId"], id);
        assert_eq!(prompts[0]["params"]["prompt"][0]["text"], "And the plums?");
    }

    #[test]
    fn a_pane_of_tmux_says_whom_it_took() {
        apart("a_pane_of_tmux_says_whom_it_took", || {
            let here = std::env::var("HOME").unwrap();
            let new = tmux::run(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "till", "-c", &here, "exec sleep 60"]).unwrap().trim().to_string();
            for (k, v) in [("agent", "claude"), ("started", "1")] { tag(&new, k, v); }
            tag(&new, "took", &super::taking("%999999", 7));
            let was = super::stamp("%999999", Some(7));
            assert_eq!(super::moved_to("%999999", was.as_deref()).map(|p| p.id), Some(new));
        });
    }

    /// What is read of a pane is its conversation alone, however it is read; and one started again takes a long line too.
    #[test]
    fn groks_sidebar_is_cut_from_what_a_pane_shows() {
        apart("groks_sidebar_is_cut_from_what_a_pane_shows", || {
            let here = std::env::var("HOME").unwrap();
            let shown = format!("{here}/screen");
            // (grok draws every row of its pane: this one fills it, and is printed once the pane has its size)
            let mut said = vec!["  Hello from the shop"];
            said.resize(25, "");
            std::fs::write(&shown, crate::tmux::tests::grok_screen(120, true, &said, "", "Shift+Tab:mode").trim_end_matches('\n')).unwrap();
            let argv = ["sh", "-c", "sleep 1; cat \"$0\"; exec sleep 30", &shown].map(String::from);
            let pane = super::open(&here, &here, "grok", &argv, Who::now()).unwrap();
            let _ = tmux::run(&["resize-window", "-t", &pane, "-x", "120", "-y", "30"]);
            let began = std::time::Instant::now();
            while !super::capture(&pane).contains("Hello") && began.elapsed() < std::time::Duration::from_secs(10) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let seen = super::capture(&pane);
            let box_read = crate::tmux::check_box("grok", &seen, false);
            let long = ["sh", "-c", "echo \"began ${#1}\"; exec sleep 30", "sh", &"plum ".repeat(8000)].map(String::from);
            let again = mallee_mux::tmux::restart_pane(&pane, &here, None, &long);
            while !super::capture(&pane).contains("began 40000") && began.elapsed() < std::time::Duration::from_secs(20) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let after = super::capture(&pane);
            let _ = tmux::run(&["kill-server"]);
            assert!(seen.contains("Hello from the shop") && !seen.contains("New Agent") && box_read.is_ok(), "{box_read:?}\n{seen}");
            assert!(again.is_ok() && after.contains("began 40000"), "{again:?}\n{after}");
        });
    }

    #[test]
    fn every_agent_starts_with_a_long_memory() {
        apart("every_agent_starts_with_a_long_memory", || {
            let here = std::env::var("HOME").unwrap();
            let bin = std::path::Path::new(&here).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            // 40 KB of it, with what a shell would read otherwise
            let file = crate::memory::global_file();
            for n in 0..40 { crate::memory::add(&file, &format!("shop {n}: the person's $HOME, `run` and 'quotes' {}", "plum ".repeat(200)), "").unwrap(); }
            for agent in super::AGENTS {
                use std::os::unix::fs::PermissionsExt;
                let program = bin.join(agent);
                std::fs::write(&program, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/began-${0##*/}\"\nexec sleep 30\n").unwrap();
                std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            for agent in super::AGENTS {
                let argv = crate::agents::argv(agent, "", "", &[]);
                let opened = super::open(&here, &here, agent, &argv, Who::now());
                if *agent == "codex" {
                    assert_eq!(opened.unwrap_err(), "Start Codex through app-server.");
                    continue;
                }
                opened.unwrap();
            }
            let began = std::time::Instant::now();
            let got = |agent: &str| std::fs::read_to_string(format!("{here}/began-{agent}")).unwrap_or_default();
            // Codex memory travels as developerInstructions (sub::tests::wired_start_keeps_memory_for_codex_and_hookless_agents).
            let terminal = || super::AGENTS.iter().copied().filter(|a| *a != "codex");
            while (terminal().any(|a| !std::path::Path::new(&format!("{here}/began-{a}")).exists()) || !got("grok").contains("shop 39")) && began.elapsed() < std::time::Duration::from_secs(10) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let missing: Vec<_> = terminal().filter(|a| !std::path::Path::new(&format!("{here}/began-{a}")).exists()).collect();
            let grok = got("grok");
            let _ = tmux::run(&["kill-server"]);
            assert!(missing.is_empty(), "{missing:?}");
            assert!(grok.len() > 40_000 && (0..40).all(|n| grok.contains(&format!("shop {n}: the person's $HOME, `run` and 'quotes'"))), "{}", grok.len());
        });
    }

    #[test]
    fn worktrees_started_at_once_each_get_a_folder() {
        apart("worktrees_started_at_once_each_get_a_folder", || {
            let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
            let places = crate::session::config_file("places.toml");
            std::fs::create_dir_all(places.parent().unwrap()).unwrap();
            std::fs::write(places, "names = [\"shop\", \"till\"]\n").unwrap();
            let root = home.join("work");
            std::fs::create_dir_all(&root).unwrap();
            let git = |args: &[&str]| assert!(std::process::Command::new("git").current_dir(&root).args(args).status().unwrap().success());
            git(&["init", "-q", "-b", "main"]);
            git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "one"]);
            let root = root.to_string_lossy().into_owned();
            let made: Vec<_> = std::thread::scope(|s| {
                let all: Vec<_> = (0..6).map(|n| { let root = &root; s.spawn(move || crate::sub::new_worktree(root, Some(&format!("b{n}")), "")) }).collect();
                all.into_iter().map(|h| h.join().unwrap()).collect()
            });
            let paths: std::collections::BTreeSet<_> = made.iter().filter_map(|m| m.as_ref().ok()).collect();
            assert_eq!(paths.len(), 6, "{made:?}");
        });
    }

    #[test]
    fn a_new_one_started_for_a_switch_says_itself_what_it_is() {
        apart("a_new_one_started_for_a_switch_says_itself_what_it_is", || {
            let here = std::env::var("HOME").unwrap();
            // nothing after the opening is run here, as when mallee ends right then: only the pane itself can say it
            let pane = super::open_with_parent(&here, &here, "shell", &["sleep".into(), "60".into()], None, "s1", Who::now()).unwrap();
            let began = std::time::Instant::now();
            while tagged(&pane, crate::switching::MADE_FOR) != "s1" && began.elapsed() < std::time::Duration::from_secs(5) { std::thread::sleep(std::time::Duration::from_millis(20)); }
            let said = tagged(&pane, crate::switching::MADE_FOR);
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(said, "s1");
        });
    }

    #[test]
    fn a_request_made_while_words_are_typed_gets_no_enter() {
        apart("a_request_made_while_words_are_typed_gets_no_enter", || {
            // it asks anew before it draws the words, and its box isn't there yet
            let (said, typed) = said_after_a_no(60, "until [ -s typed ]; do sleep .02; done; tmux set-option -p -t \"$TMUX_PANE\" @mallee_permission 8-2000; cat words");
            // they are in its editor, once, and whoever sent them hears that
            assert!(said.as_ref().is_err_and(|e| crate::sub::maybe_sent(e)), "{said:?}");
            assert_eq!(typed, "go on");
        });
    }

    #[test]
    fn a_closed_helper_comes_back_under_its_lead_and_once() {
        apart("a_closed_helper_comes_back_under_its_lead_and_once", || {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap()).canonicalize().unwrap();
            let shop = dir.join("shop");
            let bin = dir.join("bin");
            for d in [&shop, &bin] { std::fs::create_dir_all(d).unwrap(); }
            let here = shop.to_string_lossy().into_owned();
            let rule = "─".repeat(40);
            // in place of claude: its message box at rest, and what it was started with and sent
            std::fs::write(bin.join("claude"), format!("#!/bin/sh\necho \"$*\" > '{0}/args'\nprintf '{rule}\\n❯ \\n{rule}\\n  ⏸ manual mode on\\n'\nexec cat > '{0}/typed'\n", dir.display())).unwrap();
            std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
            let (conv, lead_conv) = ("01a291a1-72c3-47f2-afca-e0f880ee42d8", "01a291a1-72c3-47f2-afca-e0f880ee42d9");
            let (_, home) = crate::readers::homes("claude").remove(0);
            assert!(home.starts_with(&dir) || home.starts_with(std::env::var("MALLEE_NO").unwrap()), "not a person's own: {}", home.display());
            let slug: String = here.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
            std::fs::create_dir_all(home.join("projects").join(&slug)).unwrap();
            std::fs::write(home.join("projects").join(&slug).join(format!("{conv}.jsonl")), format!("{}\n", serde_json::json!({"type": "user", "uuid": "u1", "sessionId": conv, "cwd": here, "timestamp": "2026-12-01T10:00:00.000Z", "message": {"role": "user", "content": "Paint the shelf"}}))).unwrap();
            let start = |name: &str| tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", name, "-c", &here, "claude"]).unwrap().trim().to_string();
            let (lead, helper) = (start("lead"), start("helper"));
            for (k, v) in [("agent", "claude"), ("conv", lead_conv)] { tag(&lead, k, v); }
            for (k, v) in [("agent", "claude"), ("started", "1"), ("conv", conv), ("parent", &lead), ("name", "painter"), ("state", "done"), ("task", "Paint the shelf")] { tag(&helper, k, v); }
            for _ in 0..250 {
                if capture(&helper).contains("manual mode on") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let listed = || all_panes();
            let p = listed().into_iter().find(|p| p.id == helper).unwrap();
            // at work: left alone
            tag(&helper, "pending", "Paint the door");
            assert!(crate::sub::close::close(&here, &p).is_err() && there(&helper));
            untag(&helper, "pending");
            crate::sub::close::close(&here, &p).unwrap();
            assert!(!there(&helper));
            // a stop after the press: refused, and said so in the words the start page shows
            let pressed = crate::halt::Who::now();
            std::thread::sleep(std::time::Duration::from_millis(20));
            crate::halt::begin(crate::halt::EVERYWHERE).unwrap();
            let refused = crate::sub::close::start(&crate::sub::close::closed()[0], pressed).unwrap_err();
            assert!(refused.starts_with("painter not resumed: "), "{refused}");
            crate::halt::lift(crate::halt::EVERYWHERE).unwrap();
            assert!(crate::sub::close::resume(None, None, false).unwrap().starts_with("painter "));
            // an agent has its own helpers alone
            assert_eq!(crate::sub::close::resume(None, Some(conv), false).unwrap(), "no closed helpers");
            assert!(crate::sub::close::resume(Some("painter"), Some(conv), false).is_err() && crate::sub::close::resume(Some("painter"), Some(""), false).is_err());
            assert!(crate::sub::close::resume(None, Some(lead_conv), false).unwrap().starts_with("painter "));
            std::fs::remove_file(dir.join("typed")).unwrap();
            let said = crate::sub::close::resume(Some("painter"), Some(lead_conv), false).unwrap();
            let back: Vec<_> = listed().into_iter().filter(|p| p.name == "painter").collect();
            assert_eq!((back.len(), back[0].parent.as_str(), back[0].conv.as_str()), (1, lead.as_str(), conv), "{said}");
            let args = std::fs::read_to_string(dir.join("args")).unwrap();
            assert!(args.contains(&format!("--resume {conv}")), "{args}");
            assert_eq!(std::fs::read_to_string(dir.join("typed")).unwrap(), "", "nothing is sent to it");
            // no second agent on the conversation
            assert!(crate::sub::close::resume(Some("painter"), None, false).is_err());
            std::fs::write(home.join("projects").join(&slug).join(format!("{lead_conv}.jsonl")), format!("{}\n", serde_json::json!({"type": "user", "uuid": "u2", "sessionId": lead_conv, "cwd": here, "timestamp": "2026-12-01T10:00:00.000Z", "message": {"role": "user", "content": "Mind the shop"}}))).unwrap();
            // a lead with its helpers: named first, then both closed and both back, the helper under its lead
            let drawn = |pane: &str| for _ in 0..250 {
                if capture(pane).contains("manual mode on") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            let of = |conv: &str| listed().into_iter().find(|p| p.conv == conv).unwrap();
            tag(&of(conv).id, "state", "done");
            tag(&lead, "state", "done");
            tag(&lead, "started", "1");
            drawn(&lead);
            let why = crate::sub::close::close_with(&here, &of(lead_conv), false).unwrap_err();
            assert!(why.contains("painter") && why.contains("--with-helpers") && there(&lead), "{why}");
            crate::sub::close::close_with(&here, &of(lead_conv), true).unwrap();
            assert!(listed().iter().all(|p| p.conv != conv && p.conv != lead_conv));
            crate::sub::close::resume(Some(lead_conv), None, true).unwrap();
            assert_eq!(of(conv).parent, of(lead_conv).id);
            // at work when the tmux server went: offered once, leads first, and only a yes starts them
            for pane in [of(lead_conv).id, of(conv).id] { tag(&pane, "state", "busy"); }
            crate::sub::back::note(&listed());
            assert!(crate::sub::back::offer().is_none(), "they still run");
            let _ = tmux::run(&["kill-server"]);
            // (a server on its way out answers neither way for a moment)
            std::thread::sleep(std::time::Duration::from_millis(500));
            let offer = crate::sub::back::offer().unwrap();
            assert_eq!(offer.stamp, format!("{lead_conv},{conv}"));
            assert_eq!(crate::sub::back::offer().unwrap().stamp, offer.stamp, "it waits for an answer");
            assert!(all_panes().is_empty(), "nothing by itself");
            assert!(crate::sub::back::answer("another", true, crate::halt::Who::now()).is_err() && all_panes().is_empty());
            let said = crate::sub::back::answer(&offer.stamp, true, crate::halt::Who::now()).unwrap();
            assert!(crate::sub::back::offer().is_none(), "answered once");
            assert!(crate::sub::back::answer(&offer.stamp, true, crate::halt::Who::now()).is_err());
            assert_eq!(of(conv).parent, of(lead_conv).id, "{said:?}");
            assert_eq!(std::fs::read_to_string(dir.join("typed")).unwrap(), "", "nothing is sent");
            // one that comes back at a screen of its own (an update, a sign-in) waits there: it is not "not resumed"
            tag(&of(conv).id, "state", "done");
            drawn(&of(conv).id);
            crate::sub::close::close(&here, &of(conv)).unwrap();
            std::fs::write(bin.join("claude"), format!("#!/bin/sh\necho 'A new version is out.'\nexec cat > '{}/typed'\n", dir.display())).unwrap();
            let said = crate::sub::close::resume(Some("painter"), Some(lead_conv), false).unwrap();
            assert!(said.starts_with("painter waits at its first screen, under ") && said.contains(" again: answer it in its terminal.") && listed().iter().any(|p| p.conv == conv), "{said}");
            let _ = tmux::run(&["kill-server"]);
        });
    }

    #[test]
    fn a_fork_for_the_browser_is_started_once_and_found_again() {
        apart("a_fork_for_the_browser_is_started_once_and_found_again", || {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap());
            let (lead, new) = (resting("lead", ""), resting("new", ""));
            tag(&new.id, "session", "t2");
            // in place of the program: it keeps what it is told, and marks the one that is there already as started by it
            let mallee = dir.join("stand-in");
            std::fs::write(&mallee, format!("#!/bin/sh\ncat >>told; echo >>told; echo \"$TMUX_PANE $*\" >>args\n[ -e fails ] && {{ echo 'mallee: no such model' >&2; exit 1; }}\n[ -e dies ] && kill -9 $$\n\
                tmux set-option -p -t '{}' @mallee_parent '{}'; tmux set-option -p -t '{}' @mallee_press \"$7\"\n", new.id, lead.id, new.id)).unwrap();
            std::fs::set_permissions(&mallee, std::fs::Permissions::from_mode(0o755)).unwrap();
            let fork = crate::threads::Fork { lead: lead.id.clone(), conv: "t1".into(), folder: dir.to_string_lossy().into_owned(), agent: "claude".into(), model: "opus".into(), effort: String::new(), mode: "ask".into() };
            let keys = dir.join("keys");
            let words = "--new\nsay \"no\"";
            let press = &|key: &str| crate::threads::fork_with(&mallee, &keys, key, &fork, words);
            std::fs::write(dir.join("fails"), "").unwrap();
            let failed = press("first-key");
            std::fs::remove_file(dir.join("fails")).unwrap();
            let forks = [press("first-key"), press("first-key")];
            // killed alone, before it could mark one: that can be there
            std::fs::write(dir.join("dies"), "").unwrap();
            let killed = [press("third-key"), press("third-key")];
            // another `mallee web` ended in the middle of it: never a second, and the first is found once it is there
            std::fs::write(keys.join("other-key"), r#"{"begun":true}"#).unwrap();
            let unsure = press("other-key");
            tag(&new.id, "press", "other-key");
            let found = press("other-key");
            let (told, args) = (std::fs::read_to_string(dir.join("told")).unwrap(), std::fs::read_to_string(dir.join("args")).unwrap());
            // pressed in two windows at the same moment, each with a key of its own: one is started, and is the answer to both
            std::fs::remove_file(dir.join("dies")).unwrap();
            let runs = || std::fs::read_to_string(dir.join("args")).unwrap().lines().count();
            let before = runs();
            tag(&new.id, "starting", &crate::session::now().to_string());
            let both = std::thread::scope(|t| ["window-one", "window-two"].map(|key| t.spawn(move || press(key))).map(|w| w.join().unwrap()));
            let one = runs() - before;
            // once it is up, the same again is another; a press that had its answer keeps that
            untag(&new.id, "starting");
            let again = (press("window-two"), press("window-one"), runs() - before, press("window-three"), runs() - before);
            // the same words to another model, while that one starts: a person compares them
            tag(&new.id, "starting", &crate::session::now().to_string());
            let other = crate::threads::Fork { lead: lead.id.clone(), conv: "t1".into(), folder: dir.to_string_lossy().into_owned(), agent: "claude".into(), model: "sonnet".into(), effort: String::new(), mode: "ask".into() };
            let compared = (crate::threads::fork_with(&mallee, &keys, "window-four", &other, words).is_ok(), runs() - before);
            assert!(by_label("moving").unwrap().is_empty() && crate::kept::values("moves").is_empty());
            let _ = tmux::run(&["kill-server"]);
            let same = || Ok("claude:t2".to_string());
            assert_eq!((both, one), ([same(), same()], 1));
            assert_eq!(again, (same(), same(), 1, same(), 2));
            assert_eq!(compared, (true, 3));
            assert_eq!(failed, Err("no such model".into()));
            assert_eq!(forks, [Ok("claude:t2".into()), Ok("claude:t2".into())]);
            assert!(matches!(unsure, Err(crate::serve::Refusal::Maybe(_))), "{unsure:?}");
            assert_eq!(found, Ok("claude:t2".into()));
            assert!(killed.iter().all(|k| matches!(k, Err(crate::serve::Refusal::Maybe(_)))), "{killed:?}");
            assert_eq!(told, format!("{}\n", serde_json::json!(words)).repeat(3), "the one that failed, the one that began, the killed one");
            assert_eq!(args.lines().nth(1), Some(format!("{} thread fork t1 --agent claude --for-press first-key --model opus --mode ask", lead.id).as_str()));
        });
    }

    /// A claude at rest at its prompt, a stand-in in a tmux of its own, `draft` in its box. What it is sent is in the file typed-`name`.
    fn resting(name: &str, draft: &str) -> Pane {
        let dir = std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap());
        let rule = "─".repeat(40);
        // (its shell can be late to make it, and nothing typed is an empty file)
        std::fs::write(dir.join(format!("typed-{name}")), "").unwrap();
        std::fs::write(dir.join(name), format!("\x1b[2J\x1b[H⏺ Done.\r\n{rule}\r\n❯ {draft}\r\n{rule}\r\n  ⏸ manual mode on\r\n")).unwrap();
        let agent = format!("cd \"$MALLEE_NO\"; stty raw -echo; exec 3<&0; cat <&3 >typed-{name} & cat {name}; wait");
        let pane = tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", name, &agent]).unwrap().trim().to_string();
        for (k, v) in [("agent", "claude"), ("state", "done"), ("started", "1"), ("session", "t1")] { tag(&pane, k, v); }
        for _ in 0..250 {
            if capture(&pane).contains("manual mode on") { break; }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        all_panes().into_iter().find(|p| p.id == pane).unwrap()
    }

    fn typed(name: &str) -> String { std::fs::read_to_string(std::path::Path::new(&std::env::var("MALLEE_NO").unwrap()).join(format!("typed-{name}"))).unwrap() }

    #[test]
    fn nothing_is_typed_where_the_box_is_not_surely_empty() {
        apart("nothing_is_typed_where_the_box_is_not_surely_empty", || {
            let rule = "─".repeat(40);
            let mut said = vec![];
            for agent in AGENTS {
                let known = |typed: &str| match *agent {
                    "opencode" => format!("  ┃  {typed}\r\n  ┃\r\n  ┃  Build · Kimi\r\n  ╹▀▀▀▀▀▀▀▀\r\n"),
                    "grok" => format!("  ╭{rule}╮\r\n  │ ❯ {typed}  │\r\n  ╰{rule} Grok 4.7 ─╯\r\n"),
                    _ => format!("{rule}\r\n{} {typed}\r\n{rule}\r\n", match *agent { "claude" => "❯", "codex" => "›", "agy" => ">", _ => "" }),
                };
                for (what, screen) in [("unknown", "┏━━━┓\r\n  And the f\r\n┗━━━┛\r\n".into()), ("draft", known("And the f")), ("empty", known(""))] {
                    let name = format!("{agent}-{what}");
                    let p = resting(&name, "");
                    tag(&p.id, "agent", agent);
                    let tty = tmux::run(&["display-message", "-p", "-t", &p.id, "#{pane_tty}"]).unwrap();
                    std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H{screen}drawn")).unwrap();
                    for _ in 0..100 {
                        if capture(&p.id).contains("drawn") { break; }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    let p = all_panes().into_iter().find(|q| q.id == p.id).unwrap();
                    // (nobody draws the words here, so no Enter follows them)
                    let told = say_to(&p, "WORDS", Who::now());
                    said.push((name.clone(), typed(&name).contains("WORDS"), what == "empty", told));
                }
            }
            let _ = tmux::run(&["kill-server"]);
            for (name, went, may, told) in said { assert_eq!(went, may, "{name}: {told:?}"); }
        });
    }

    /// A program that takes whole lines: words go on an empty line, and never behind a line somebody has begun.
    #[test]
    fn nothing_is_typed_behind_a_half_written_line() {
        apart("nothing_is_typed_behind_a_half_written_line", || {
            let dir = std::env::var("MALLEE_NO").unwrap();
            let said = ["", "And the f"].map(|half| {
                let name = if half.is_empty() { "bare" } else { "half" };
                let run = format!("cd '{dir}'; printf 'Welcome\\n❯ \\n'; exec cat >typed-{name}");
                let pane = tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", name, &run]).unwrap().trim().to_string();
                for (k, v) in [("agent", "pi"), ("state", "done"), ("started", "1")] { tag(&pane, k, v); }
                let shows = |what: &str| (0..100).any(|_| capture(&pane).contains(what) || { std::thread::sleep(std::time::Duration::from_millis(20)); false });
                assert!(shows("❯"));
                if !half.is_empty() { tmux::run(&["send-keys", "-l", "-t", &pane, half]).unwrap(); assert!(shows(half)); }
                let owner = all_panes().into_iter().find(|p| p.id == pane).unwrap();
                let told = say_to(&owner, "WORDS", Who::now());
                (told, shows("WORDS"))
            });
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(said[0], (Ok(()), true));
            assert!(said[1].0.is_err() && !said[1].1, "{said:?}");
        });
    }

    /// As another process marks it that sent a message this moment.
    fn anothers_message() -> String {
        format!("{} 1 began", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis())
    }

    #[test]
    fn what_waits_looks_again_once_it_has_the_lock() {
        apart("what_waits_looks_again_once_it_has_the_lock", || {
            let p = resting("own", "");
            let said = ["held", "acted"].map(|what| {
                let lock = pane_lock(&p.id, "input").unwrap().unwrap();
                let id = p.id.clone();
                let sends = std::thread::spawn(move || say_if(&id, "claude", None, "WORDS", Who::Itself, crate::acts::may_go));
                std::thread::sleep(std::time::Duration::from_millis(500));
                let waits = !sends.is_finished();
                // done in the browser meanwhile
                if what == "held" { crate::acts::hold(&p.id); } else { tag(&p.id, what, &anothers_message()); }
                drop(lock);
                let said = (waits, sends.join().unwrap());
                untag(&p.id, what);
                said
            });
            let typed = typed("own");
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(said, [(true, Err(crate::acts::HELD.to_string())), (true, Err(crate::acts::JUST.to_string()))]);
            assert_eq!(typed, "");
        });
    }

    /// A codex refused at its limit, whose hooks aren't trusted: no word of its state on its pane. Its limit is over `at`.
    fn at_its_limit(name: &str, at: &str) -> Pane {
        let p = resting(name, "");
        let rule = "─".repeat(40);
        let tty = tmux::run(&["display-message", "-p", "-t", &p.id, "#{pane_tty}"]).unwrap();
        std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H› Trim the API\r\n\r\n■ You've hit your usage limit. {at}\r\n\r\n{rule}\r\n› \r\n{rule}\r\n  GPT-6.3-Astra\r\n")).unwrap();
        tag(&p.id, "agent", "codex");
        untag(&p.id, "state");
        for _ in 0..100 {
            if capture(&p.id).contains("GPT-6.3") { break; }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        all_panes().into_iter().find(|q| q.id == p.id).unwrap()
    }

    /// Draws WORDS in the stand-in's box, on this line of its screen, once they were typed there: no Enter goes before that.
    fn draws_words(p: &Pane, name: &'static str, line: u8) {
        let tty = tmux::run(&["display-message", "-p", "-t", &p.id, "#{pane_tty}"]).unwrap();
        std::thread::spawn(move || for _ in 0..500 {
            if typed(name).contains("WORDS") { return std::fs::write(tty.trim(), format!("\x1b[{line};3HWORDS")).unwrap(); }
            std::thread::sleep(std::time::Duration::from_millis(20));
        });
    }

    #[test]
    fn nothing_that_waits_is_spent_on_a_codex_at_its_limit_without_hooks() {
        apart("nothing_that_waits_is_spent_on_a_codex_at_its_limit_without_hooks", || {
            let p = at_its_limit("own", "Try again at 4:59 PM.");
            let said = say_if(&p.id, "codex", None, "WORDS", Who::Itself, crate::acts::may_go);
            let typed = typed("own");
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(typed, "");
            assert!(said.as_ref().is_err_and(|e| e.contains("limit") && e.contains("waits until you send something") && e.contains("4:59 PM")), "{said:?}");
        });
    }

    #[test]
    fn a_helpers_report_waits_for_a_limit_to_be_over_and_not_for_a_person() {
        apart("a_helpers_report_waits_for_a_limit_to_be_over_and_not_for_a_person", || {
            let report = |p: &Pane| say_if(&p.id, "codex", None, "WORDS", Who::Itself, crate::acts::may_report);
            let early = (report(&at_its_limit("own", "Try again at Dec 26th, 2099 4:59 PM.")), typed("own"));
            // refused two days ago and looked at only now: "4:59 PM" was that day's
            let p = at_its_limit("past", "Try again at 4:59 PM.");
            let refused = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() - 2 * 86_400_000;
            tag(&p.id, "acted", &format!("{refused} 1 began"));
            draws_words(&p, "past", 6);
            let (late, once) = (report(&p), typed("past"));
            // refused again in other words with nothing sent from here between: from now on, not from the turn before
            let p = at_its_limit("again", "Try again at 4:59 PM.");
            tag(&p.id, "acted", &format!("{refused} 1 began"));
            tag(&p.id, "limit_seen", &format!("{0} {0} Another limit", refused / 1000));
            let again = (report(&p).is_err(), typed("again"));
            // another failure holds what a person wrote, not a report
            let other = resting("other", "");
            tag(&other.id, "state", "failed");
            draws_words(&other, "other", 3);
            let said = [crate::acts::may_go, crate::acts::may_report].map(|may| say_if(&other.id, "claude", None, "WORDS", Who::Itself, may).is_ok());
            let _ = tmux::run(&["kill-server"]);
            assert!(early.0.is_err_and(|e| e.contains("At its limit")) && early.1.is_empty(), "{:?}", early.1);
            assert!(late.is_ok() && once.contains("WORDS"), "{late:?} {once}");
            assert_eq!(again, (true, String::new()));
            assert_eq!(said, [false, true]);
        });
    }

    #[test]
    fn agy_at_its_limit_says_so_and_gets_no_key_of_ours() {
        apart("agy_at_its_limit_says_so_and_gets_no_key_of_ours", || {
            let p = resting("agy", "");
            tag(&p.id, "agent", "agy");
            untag(&p.id, "state");
            let (rule, tty) = ("─".repeat(40), tmux::run(&["display-message", "-p", "-t", &p.id, "#{pane_tty}"]).unwrap());
            let draws = |waits: &str, mark: &str| {
                std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H{rule}\r\n>\r\n{rule}\r\nQuota limit reached  (Google AI Pro)\r\n\r\n> Upgrade your plan\r\n  {waits}\r\n\r\nKeyboard: ↑/↓ Navigate  enter Select  esc Close\r\n\r\n  auto · Gemini 4 Neon · {mark}\r\n")).unwrap();
                for _ in 0..100 {
                    if capture(&p.id).contains(mark) { break; }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            };
            let listed = || all_panes().into_iter().find(|q| q.id == p.id).unwrap();
            let says = || { let mut all = vec![listed()]; crate::acts::limits(&mut all); (all[0].state.clone(), all[0].limit.clone()) };
            // (its menu names a day by this machine's clock)
            let at = crate::session::now() + 3 * 86400;
            let day = crate::types::rfc3339(at + crate::readers::offset(at));
            let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][day[5..7].parse::<usize>().unwrap() - 1];
            draws(&format!("Wait until quota resets {month} {} at 6:40 PM", day[8..10].trim_start_matches('0')), "high");
            let known = says();
            let state = crate::sub::state(&listed());
            // sent a moment ago, as when a lead stops it: the menu came instead of a turn
            crate::acts::mark(&p.id, crate::acts::Act::Began);
            let told = crate::sub::tell(&listed(), "WORDS");
            let keys = [crate::sub::interrupt(&listed()), crate::acts::stop(&p.id, "agy"), super::keys(&p.id, &["Escape"]), super::keys(&p.id, &["C-c"]),
                enter_unless_asked(&p.id, &(String::new(), false)).map(|_| ())];
            let held = crate::acts::why_held(&p.id);
            draws("Wait until quota resets soon", "low");
            let unknown = says();
            let typed = typed("agy");
            let _ = tmux::run(&["kill-server"]);
            assert!(known.0 == "failed" && known.1.starts_with("at its limit until ") && known.1.ends_with(" 18:40"), "{known:?}");
            assert_eq!((state, unknown.1.as_str()), (crate::sub::State::Failed, "at its limit, end not known"));
            assert!(told.as_ref().is_err_and(|e| e.contains("is at its limit until ") && e.ends_with("18:40. Nothing was sent.")), "{told:?}");
            assert!(keys.iter().all(|k| k.as_ref().is_err_and(|e| e == "agy is at its limit. No key was pressed.")), "{keys:?}");
            assert!(held.as_ref().is_some_and(|h| h.starts_with("At its limit: ") && h.contains("18:40")), "{held:?}");
            assert_eq!(typed, "");
        });
    }

    #[test]
    fn a_report_is_not_spent_on_a_lead_that_only_its_file_says_is_at_its_limit() {
        apart("a_report_is_not_spent_on_a_lead_that_only_its_file_says_is_at_its_limit", || {
            let now = crate::session::now();
            let (_, home) = crate::readers::homes("codex").remove(0);
            assert!(home.starts_with(std::env::var("MALLEE_NO").unwrap()), "not a person's own: {}", home.display());
            let dir = home.join("sessions/2026/12/23");
            std::fs::create_dir_all(&dir).unwrap();
            let entry = |ago: i64, kind: &str, more: serde_json::Value| {
                let mut e = serde_json::json!({"timestamp": crate::types::rfc3339(now - ago), "type": "event_msg", "payload": more});
                e["payload"]["type"] = kind.into();
                format!("{e}\n")
            };
            let ended = |ago| entry(ago, "task_complete", serde_json::json!({"error": {"codex_error_info": "usage_limit_exceeded"}}));
            let told = |ago, resets_at: i64| entry(ago, "token_count", serde_json::json!({"rate_limits": {"limit_id": "codex", "primary": {"used_percent": 100.0, "window_minutes": 10080, "resets_at": resets_at}}}));
            let file = |name: &str, said: String| std::fs::write(dir.join(format!("rollout-2026-12-23T03-04-05-{name}.jsonl")), said).unwrap();
            // its last turn failed, on the screen in words nobody knows; the thread is new at the limit another was told of
            let lead = |name: &'static str| {
                let p = resting(name, "");
                for (k, v) in [("agent", "codex"), ("state", "failed"), ("conv", name), ("session", name)] { tag(&p.id, k, v); }
                p
            };
            file("other", told(60, now + 9000) + &ended(59));
            file("own", ended(30));
            // at work by its hooks and its screen, its thread open nowhere
            let at_work = lead("own");
            tag(&at_work.id, "state", "busy");
            let looks = || {
                let mut p = vec![Pane { agent: "codex".into(), state: "busy".into(), agent_session: "own".into(), alive: Some(true), ..at_work.clone() }];
                let state = crate::sub::state(&p[0]);
                crate::acts::limits(&mut p);
                (state, p.remove(0).limit)
            };
            let refused = looks();
            // every way in for what no person sends this moment: the queue in front, the browser's and any other, a report, `mallee sub ask`
            let listed = || all_panes().into_iter().find(|p| p.id == at_work.id).unwrap();
            let ways: [fn(&Pane) -> Result<(), String>; 3] = [crate::acts::may_go, crate::acts::may_go_unseen, crate::acts::may_report];
            let mut refusals = ways.map(|may| say_if(&at_work.id, "codex", None, "WORDS", Who::Itself, may)).to_vec();
            refusals.push(crate::sub::tell(&listed(), "WORDS"));
            let nothing = typed("own");
            // told to its lead at the second look, once, also after a Stop
            tag(&at_work.id, "acted", &format!("{}000 1 stopped", now + 1));
            let mut watch = crate::sub::Watch::default();
            let told = [(); 3].map(|()| watch.step("/shop", &listed(), "own").map(|(key, _)| key));
            tag(&at_work.id, "state", "busy");
            tag(&at_work.id, "sent", &now.to_string());
            let sent_since = looks();
            let _ = tmux::run(&["kill-pane", "-t", &at_work.id]);
            let p = lead("own");
            let report = say_if(&p.id, "codex", None, "WORDS", Who::Itself, crate::acts::may_report);
            let (own, waits) = (typed("own"), crate::acts::why_held(&p.id));
            // words with no more than a weekday: its file says that it is over
            let (_, home) = crate::readers::homes("claude").remove(0);
            assert!(home.starts_with(std::env::var("MALLEE_NO").unwrap()), "not a person's own: {}", home.display());
            std::fs::create_dir_all(home.join("projects/-shop")).unwrap();
            std::fs::write(home.join("projects/-shop/late.jsonl"), format!("{}\n", serde_json::json!({"timestamp": crate::types::rfc3339(now - 200), "type": "assistant",
                "isApiErrorMessage": true, "apiError": "usage_limit_reached", "message": {"model": "<synthetic>", "content": []},
                "apiErrorParams": {"rate_limit_info": {"rateLimitType": "seven_day", "resetsAt": now - 90}}}))).unwrap();
            let p = resting("late", "");
            let (rule, tty) = ("─".repeat(40), tmux::run(&["display-message", "-p", "-t", &p.id, "#{pane_tty}"]).unwrap());
            std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H⏺ You've hit your limit · resets Mon 3pm\r\n{rule}\r\n❯ \r\n{rule}\r\n  ⏸ manual mode on\r\n")).unwrap();
            for _ in 0..100 {
                if capture(&p.id).contains("resets Mon") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            for (k, v) in [("state", "failed"), ("conv", "late"), ("session", "late")] { tag(&p.id, k, v); }
            let held = crate::acts::why_held(&p.id);
            let past = crate::acts::limited(&Pane { agent_session: "late".into(), ..p.clone() });
            draws_words(&p, "late", 3);
            let late = say_if(&p.id, "claude", None, "WORDS", Who::Itself, crate::acts::may_report);
            let _ = tmux::run(&["kill-server"]);
            assert!(refused.0 == crate::sub::State::Failed && refused.1.starts_with("at its limit until "), "{refused:?}");
            assert!(refusals.iter().all(|r| r.as_ref().is_err_and(|e| (e.contains("At its limit") || e.contains("at its limit until ")))), "{refusals:?}");
            assert_eq!(nothing, "");
            assert!(told[0].is_none() && told[1].as_ref().is_some_and(|k| k.ends_with(":limit")) && told[2] == told[1], "{told:?}");
            assert_eq!(past.as_deref(), Some(crate::acts::OVER));
            assert_eq!(sent_since, (crate::sub::State::Working, String::new()));
            assert!(held.is_some_and(|w| w.contains("resets Mon 3pm")));
            assert!(late.is_ok(), "{late:?}");
            assert!(report.as_ref().is_err_and(|e| e.contains("At its limit. It goes on ")), "{report:?}");
            assert_eq!(own, "");
            assert!(waits.is_some_and(|w| w.contains("At its limit: ")));
        });
    }

    /// A claude refused at its limit by its own file, for two hours and more; its hooks say `state`.
    fn refused_claude(name: &str, state: &str) -> Pane {
        let now = crate::session::now();
        let (_, home) = crate::readers::homes("claude").remove(0);
        assert!(home.starts_with(std::env::var("MALLEE_NO").unwrap()), "not a person's own: {}", home.display());
        std::fs::create_dir_all(home.join("projects/-shop")).unwrap();
        std::fs::write(home.join(format!("projects/-shop/{name}.jsonl")), format!("{}\n", serde_json::json!({"timestamp": crate::types::rfc3339(now - 20), "type": "assistant",
            "isApiErrorMessage": true, "apiError": "usage_limit_reached", "message": {"model": "<synthetic>", "content": []},
            "apiErrorParams": {"rate_limit_info": {"rateLimitType": "five_hour", "resetsAt": now + 9000}}}))).unwrap();
        let p = resting(name, "");
        for (k, v) in [("state", state), ("session", name)] { tag(&p.id, k, v); }
        all_panes().into_iter().find(|q| q.id == p.id).unwrap()
    }

    #[test]
    fn what_an_agent_sends_waits_for_a_limit_whose_end_is_not_known_and_new_work_ends_it() {
        apart("what_an_agent_sends_waits_for_a_limit_whose_end_is_not_known_and_new_work_ends_it", || {
            let p = refused_claude("gate", "failed");
            // one model's limit, in a thread that no model has replied in: nothing says which
            let file = crate::readers::homes("claude").remove(0).1.join("projects/-shop/gate.jsonl");
            let entry = std::fs::read_to_string(&file).unwrap().replace("five_hour", "seven_day_opus");
            std::fs::write(&file, &entry).unwrap();
            // a command begins no turn: as claude writes it into its file, and as mallee marks one it typed
            let own = |more: serde_json::Value, text: &str| {
                let mut e = serde_json::json!({"timestamp": crate::types::rfc3339(crate::session::now()), "type": "user", "message": {"role": "user", "content": text}});
                e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
                format!("{e}\n")
            };
            let entry = entry + &own(serde_json::json!({"isMeta": true}), "<local-command-caveat>The command below was run</local-command-caveat>")
                + &own(serde_json::json!({}), "<command-name>/model</command-name>\n<command-message>model</command-message>\n<command-args>opus</command-args>")
                + &own(serde_json::json!({}), "<local-command-stdout>Set model to Opus</local-command-stdout>");
            std::fs::write(&file, &entry).unwrap();
            tag(&p.id, "acted", &format!("{}000 1 began", crate::session::now()));
            let asked = crate::sub::tell(&p, "WORDS");
            let report = say_if(&p.id, "claude", None, "WORDS", Who::Itself, crate::acts::may_report);
            let nothing = typed("gate");
            let asks = serde_json::json!({"timestamp": crate::types::rfc3339(crate::session::now()), "type": "user", "message": {"role": "user", "content": "Go on"}});
            std::fs::write(&file, format!("{entry}{asks}\n")).unwrap();
            let works = crate::acts::may_ask(&p);
            // the report that waited goes, once that turn is over
            tag(&p.id, "state", "done");
            untag(&p.id, "acted");
            draws_words(&p, "gate", 3);
            let after = say_if(&p.id, "claude", None, "WORDS", Who::Itself, crate::acts::may_report);
            let once = typed("gate").matches("WORDS").count();
            let _ = tmux::run(&["kill-server"]);
            assert!(asked.as_ref().is_err_and(|e| e.contains("at its limit, end not known")), "{asked:?}");
            assert!(report.as_ref().is_err_and(|e| e.contains("At its limit")), "{report:?}");
            assert_eq!((nothing.as_str(), works), ("", Ok(())));
            assert_eq!((after, once), (Ok(()), 1));
        });
    }

    #[test]
    fn a_persons_message_from_the_browser_goes_at_a_limit_over_a_dead_working() {
        apart("a_persons_message_from_the_browser_goes_at_a_limit_over_a_dead_working", || {
            let there = refused_claude("gate", "busy");
            let rule = "─".repeat(40);
            let tty = tmux::run(&["display-message", "-p", "-t", &there.id, "#{pane_tty}"]).unwrap();
            let draw = |screen: &str, shows: &str| {
                std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H{screen}")).unwrap();
                for _ in 0..100 {
                    if capture(&there.id).contains(shows) { return; }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                panic!("never drawn: {shows}");
            };
            let agent = pid(&there.id).unwrap();
            let sends = |waited: bool| {
                let (tx, rx) = std::sync::mpsc::channel();
                let mut s = crate::session::Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
                *s.target.lock().unwrap() = crate::session::Target {
                    pane: there.id.clone(), agent: "claude".into(), conversation: "gate".into(), observing: Some((agent, "gate".into())), ..Default::default()
                };
                s.phone_prompt("WORDS", false, waited).map_err(|e| e.reply(serde_json::Value::Null).to_string())
            };
            let working = |words: &str| format!("⏺ Sleeping\r\n✻ Coalescing… (3s)\r\n{rule}\r\n❯ {words}\r\n{rule}\r\n  esc to interrupt\r\n");
            draw(&working("half a thought"), "half a thought");
            let draft = sends(false);
            draw(" Bash command\r\n\r\n   rm -rf build\r\n\r\n Do you want to proceed?\r\n ❯ 1. Yes\r\n   2. No\r\n\r\n Esc to cancel\r\n", "Do you want");
            let question = sends(false);
            draw(&working(""), "Coalescing");
            let waits = sends(true);
            let nothing = typed("gate");
            let dead = crate::session::detail_of("claude", &capture(&there.id)).working;
            let own = std::thread::scope(|s| {
                let sent = s.spawn(|| sends(false));
                for _ in 0..500 {
                    if typed("gate").contains("WORDS") { break; }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                draw(&working("WORDS"), "❯ WORDS");
                sent.join().unwrap()
            });
            // (the stand-in writes what it gets when it can: the Enter of that send, come late, is not the next one's words)
            for _ in 0..500 {
                if typed("gate").ends_with('\r') { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let began = tagged(&there.id, "acted");
            // again at its limit, and a turn begins in its own window while the next words are typed: no Enter into that
            let file = crate::readers::homes("claude").remove(0).1.join("projects/-shop/gate.jsonl");
            let refused = std::fs::read_to_string(&file).unwrap();
            untag(&there.id, "acted");
            tag(&there.id, "state", "busy");
            draw(&working(""), "Coalescing");
            let before = typed("gate").len();
            let into = std::thread::scope(|s| {
                let sent = s.spawn(|| sends(false));
                for _ in 0..500 {
                    if typed("gate").len() > before { break; }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let asks = serde_json::json!({"timestamp": crate::types::rfc3339(crate::session::now()), "type": "user", "message": {"role": "user", "content": "Go on"}});
                std::fs::write(&file, format!("{refused}{asks}\n")).unwrap();
                draw(&working("WORDS"), "❯ WORDS");
                sent.join().unwrap()
            });
            let grew = typed("gate").len() > before;
            let _ = tmux::run(&["kill-server"]);
            assert!(began.ends_with(" began"), "{began}");
            assert!(grew && into.as_ref().is_err_and(|e| e.contains("didn't press Enter")), "{grew} {into:?}");
            assert!(dead, "the stand-in's screen says that it works");
            assert!(draft.is_err() && question.is_err() && waits.is_err(), "{draft:?} {question:?} {waits:?}");
            assert_eq!(nothing, "");
            assert!(own.is_ok(), "{own:?}");
        });
    }

    #[test]
    fn a_factory_helper_uses_the_same_slot_as_other_helpers() {
        apart("a_factory_helper_uses_the_same_slot_as_other_helpers", || {
            let root = std::env::var("MALLEE_NO").unwrap();
            let mut pane = resting("owner", "");
            pane.session = tmux::session(&root);
            pane.parent = "-".into();
            pane.factory = "example".into();
            crate::kept::set_value("sub-limit", &pane.session, Some("1")).unwrap();
            let room = || crate::sub::factory_room(&root, std::slice::from_ref(&pane)).unwrap();
            tag(&pane.id, "pending", "task");
            let full = !room();
            untag(&pane.id, "pending");
            let ready = room();
            let _ = tmux::run(&["kill-server"]);
            assert!(full && ready);
        });
    }

    #[test]
    fn a_task_goes_to_a_helper_that_is_not_at_its_limit() {
        apart("a_task_goes_to_a_helper_that_is_not_at_its_limit", || {
            let shop = std::path::Path::new(&std::env::var("MALLEE_NO").unwrap()).join("shop");
            std::fs::create_dir_all(&shop).unwrap();
            std::env::set_current_dir(&shop).unwrap();
            let root = crate::sub::root().unwrap();
            let helpers = [refused_claude("gate", "failed"), resting("fence", "")];
            let space = tmux::session(&root);
            for (p, name) in helpers.iter().zip(["gate", "fence"]) {
                for (k, v) in [("name", name), ("space", space.as_str()), ("parent", "-")] { tag(&p.id, k, v); }
            }
            let board = |words: &[&str]| crate::sub::run(&[&["board"][..], words].concat().iter().map(|w| w.to_string()).collect::<Vec<_>>());
            let added = board(&["add", "Paint the gate"]);
            let given = board(&["give", "1", "gate"]);
            let tasks = crate::board::read(&crate::board::file(&root));
            let takes = || crate::sub::free(&root, "claude", "").unwrap().next().map(|(p, _)| p.id);
            let first = takes();
            let _ = tmux::run(&["kill-pane", "-t", &helpers[1].id]);
            let (alone, nothing) = (takes(), typed("gate"));
            let _ = tmux::run(&["kill-server"]);
            assert!(added.is_ok(), "{added:?}");
            assert!(given.as_ref().is_err_and(|e| e.contains("at its limit until ")), "{given:?}");
            assert!(tasks.len() == 1 && tasks[0].by.is_empty() && !tasks[0].done, "the task waits still, for another");
            assert_eq!((first, alone), (Some(helpers[1].id.clone()), None), "a start takes the other, or none");
            assert_eq!(nothing, "");
        });
    }

    /// Whatever starts tmux by itself finds no way to a person's: it is gone from a test's environment before the test runs.
    #[test]
    fn a_test_is_never_left_with_a_persons_tmux() {
        if std::env::var_os("MALLEE_TEST_PERSONS_TMUX").is_some() {
            for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX_TMUX_SOCKET"] { assert!(std::env::var_os(var).is_none(), "{var} is left"); }
            // (nowhere a server can be: whoever names no socket of its own fails, and shares none with another test)
            assert_eq!(std::env::var("TMUX_TMPDIR").unwrap(), "/dev/null");
            return;
        }
        let mut run = std::process::Command::new(std::env::current_exe().unwrap());
        run.args(["--exact", "mux::tests::a_test_is_never_left_with_a_persons_tmux", "--nocapture"]).env("MALLEE_TEST_PERSONS_TMUX", "1");
        run.env("TMUX", "/tmp/tmux-1/default,1,0").env("TMUX_PANE", "%1").env("MALLEE_MUX_TMUX_SOCKET", "/tmp/tmux-1/mallee").env("TMUX_TMPDIR", "/tmp");
        let out = run.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
    }

    /// Who starts tmux by itself, and not through mallee-mux, is named here: a new one is looked at once, that no test reaches
    /// a person's tmux by it. And every test binary takes in what keeps it so.
    #[test]
    fn nobody_new_starts_tmux_by_itself() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let ways = [concat!("new(\"tm", "ux\")"), concat!("(\"tm", "ux\", &"), concat!("![\"tm", "ux\"")];
        let mut found = std::collections::BTreeMap::new();
        let mut folders = vec![root.join("src"), root.join("crates")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
                let path = entry.path();
                if path.is_dir() { if entry.file_name() != "tests" { folders.push(path); } continue; }
                if path.extension().is_none_or(|e| e != "rs") { continue; }
                let text = std::fs::read_to_string(&path).unwrap();
                let n: usize = ways.iter().map(|w| text.matches(w).count()).sum();
                if n > 0 { found.insert(path.strip_prefix(root).unwrap().to_string_lossy().into_owned(), n); }
            }
        }
        let known: std::collections::BTreeMap<String, usize> = [
            ("crates/branches/src/at.rs", 1),
            ("crates/driver/src/at.rs", 1),
            ("crates/mux/src/at.rs", 1),
            ("crates/mux/src/tmux.rs", 2),
            ("src/alone.rs", 1),
            ("src/asks.rs", 1),
            ("src/browser.rs", 1),
            ("src/compose.rs", 1),
            ("src/frame/around.rs", 1), // read the surrounding terminal's notification setting
            ("src/hosted.rs", 4),
            ("src/in_hand.rs", 3),
            ("src/jobs.rs", 1),
            ("src/killed.rs", 4),
            ("src/koala.rs", 1),
            ("src/main.rs", 12),
            ("src/models.rs", 1),
            ("src/mux.rs", 1),
            ("src/plan_comments.rs", 1),
            ("src/popups.rs", 4), // includes attaching to the private popup socket
            ("src/review.rs", 1),
            ("src/serve.rs", 2),
            ("src/sidebar.rs", 2),
            ("src/sidebar/worktrees.rs", 1),
            ("src/sub/back.rs", 1),
            ("src/subs.rs", 1),
            // Workspace server and PTY client both pass an explicit private socket.
            ("src/terminal.rs", 3),
            ("src/terminal_link.rs", 1),
            ("src/tmux.rs", 2),
        ].map(|(path, n)| (path.to_string(), n)).into();
        assert_eq!(found, known, "start tmux through mallee-mux; a direct start that must be is added here");
        for entry in std::fs::read_dir(root.join("tests")).unwrap().map(Result::unwrap).filter(|e| e.path().extension().is_some_and(|x| x == "rs")) {
            assert!(std::fs::read_to_string(entry.path()).unwrap().contains("mod no_tmux;"), "{:?} doesn't take in src/no_tmux.rs", entry.path());
        }
    }

    /// No test reaches a person's tmux: with no socket of its own, the one place that starts tmux panics.
    #[test]
    fn a_test_with_no_socket_of_its_own_never_starts_tmux() {
        if std::env::var_os("MALLEE_TEST_NO_SOCKET").is_some() {
            let _ = mallee_mux::tmux::run(&["ls"]);
            return;
        }
        let mut run = std::process::Command::new(std::env::current_exe().unwrap());
        run.args(["--exact", "mux::tests::a_test_with_no_socket_of_its_own_never_starts_tmux", "--nocapture"]).env("MALLEE_TEST_NO_SOCKET", "1");
        // (nor is there a tmux to start, should the guard be gone)
        run.env("PATH", "/nonexistent");
        for var in ["TMUX", "TMUX_PANE", "TMUX_TMPDIR", "MALLEE_MUX_TMUX_SOCKET"] { run.env_remove(var); }
        let out = run.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains("a person's tmux"), "{said}");
    }

    /// A lead's second task comes while the first is being given: its words are sent, and are looked for in the box still.
    #[test]
    fn a_second_task_comes_after_the_one_being_given_and_neither_is_lost() {
        apart("a_second_task_comes_after_the_one_being_given_and_neither_is_lost", || {
            use crate::sub::{give_held, tell_or_hold};
            let p = resting("own", "");
            let tty = tmux::run(&["display-message", "-p", "-t", &p.id, "#{pane_tty}"]).unwrap();
            let draw = |words: &str| std::fs::write(tty.trim(), format!("\x1b[3;3H{words}\x1b[K")).unwrap();
            let until = |what: &str, is: &dyn Fn() -> bool| {
                for _ in 0..500 {
                    if is() { return; }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                panic!("{what}: {:?}", typed("own"));
            };
            let enters = || typed("own").matches('\r').count();
            tag(&p.id, "pending", "Paint the gate");
            let (first, second) = std::thread::scope(|s| {
                let first = s.spawn(|| give_held(&p, "Paint the gate"));
                until("the first typed", &|| typed("own").contains("Paint the gate"));
                draw("Paint the gate");
                until("its Enter", &|| enters() == 1);
                // it takes nothing for a moment, so the second can't be sent yet
                tag(&p.id, "state", "asks");
                let second = s.spawn(|| tell_or_hold(&p, "Mend the fence"));
                std::thread::sleep(std::time::Duration::from_secs(2));
                tag(&p.id, "state", "done");
                draw("");
                let first = first.join().unwrap();
                // (without waiting it is over by now, and nobody has it)
                until("the second typed", &|| second.is_finished() || typed("own").contains("Mend the fence"));
                if !second.is_finished() { draw("Mend the fence"); }
                (first, second.join().unwrap())
            });
            // (the stand-in writes down what reached it a moment after that was sent: the second's Enter too)
            if second == Ok(None) { until("the second's Enter", &|| enters() == 2); }
            let (went, kept) = (typed("own"), tagged(&p.id, "pending"));
            // a mallee killed at the first: whether that arrived nobody knows, so nothing is joined to it, and that is said
            for (k, v) in [("pending", "Paint the gate"), ("giving", "7")] { tag(&p.id, k, v); }
            let refused = tell_or_hold(&p, "Mend the fence");
            let left = tagged(&p.id, "pending");
            // the first only waits: the second waits behind it
            untag(&p.id, "giving");
            let waits = tell_or_hold(&p, "Mend the fence");
            let both = tagged(&p.id, "pending");
            let nothing_more = typed("own") == went;
            let _ = tmux::run(&["kill-server"]);
            assert_eq!((&first, &second), (&Ok(()), &Ok(None)), "{went:?}, kept: {kept:?}");
            let at = ["Paint the gate", "Mend the fence"].map(|w| went.match_indices(w).map(|(i, _)| i).collect::<Vec<_>>());
            assert!(at.iter().all(|a| a.len() == 1) && at[0] < at[1] && kept.is_empty(), "{went:?}, kept: {kept:?}");
            assert!(refused.as_ref().is_err_and(|e| e.starts_with("Not sent and not kept: ")) && left == "Paint the gate", "{refused:?} {left}");
            assert!(waits.as_ref().is_ok_and(|w| w.as_ref().is_some_and(|w| w.starts_with("Kept, not sent yet: "))) && both == "Paint the gate\n\nMend the fence" && nothing_more, "{waits:?} {both}");
        });
    }

    #[test]
    fn a_task_of_the_board_that_was_neither_sent_nor_kept_is_free_again() {
        apart("a_task_of_the_board_that_was_neither_sent_nor_kept_is_free_again", || {
            let shop = std::path::Path::new(&std::env::var("MALLEE_NO").unwrap()).join("shop");
            std::fs::create_dir_all(&shop).unwrap();
            std::env::set_current_dir(&shop).unwrap();
            let root = crate::sub::root().unwrap();
            let space = tmux::session(&root);
            let [unclear, asks, silent] = ["unclear", "asks", "silent"].map(|name| {
                let p = resting(name, "");
                for (k, v) in [("name", name), ("space", space.as_str()), ("parent", "-")] { tag(&p.id, k, v); }
                p
            });
            // whether it has the task before this one isn't clear: it gets no other. The second is kept for one that asks
            for (k, v) in [("pending", "Mend the fence"), ("typed", "1")] { tag(&unclear.id, k, v); }
            tag(&asks.id, "state", "asks");
            let board = |words: &[&str]| crate::sub::run(&[&["board"][..], words].concat().iter().map(|w| w.to_string()).collect::<Vec<_>>());
            let all = || crate::board::read(&crate::board::file(&root));
            let task = || all().remove(0);
            for what in ["Paint the gate", "Count the pears"] { board(&["add", what]).unwrap(); }
            let before = task();
            let refused = board(&["give", "1", "unclear"]);
            let free = task();
            let given = board(&["give", "1", "asks"]);
            let (taken, kept) = (task(), tagged(&asks.id, "pending"));
            // given once more to the one that has it, and refused: it was its before
            tag(&asks.id, "typed", "1");
            let again = (board(&["give", "1", "asks"]), task());
            // typed there and never seen in its box: nobody knows, so nobody else gets it
            let unsure = (board(&["give", "2", "silent"]), all().remove(1), typed("silent"));
            let _ = tmux::run(&["kill-server"]);
            assert!(again.0.is_err() && again.1 == taken, "{again:?}");
            assert!(unsure.0.as_ref().is_err_and(|e| crate::sub::maybe_sent(e)) && unsure.1.name == "silent" && unsure.2.contains("Count the pears"), "{unsure:?}");
            assert!(refused.as_ref().is_err_and(|e| e.contains("Not sent and not kept")), "{refused:?}");
            assert_eq!(free, before);
            assert!(given.is_ok() && taken.name == "asks" && kept.contains("Paint the gate"), "{given:?} {taken:?} {kept}");
        });
    }

    /// A start that fails takes the task kept for its helper away (`sub::start`), mostly with the pane.
    #[test]
    fn a_second_task_is_not_lost_with_a_helper_that_does_not_come_up() {
        apart("a_second_task_is_not_lost_with_a_helper_that_does_not_come_up", || {
            let [stays, gone] = ["stays", "gone"].map(|name| {
                let p = resting(name, "");
                tag(&p.id, "pending", "Paint the gate");
                starts_up(&p.id);
                draws_words(&p, name, 3);
                let second = std::thread::scope(|s| {
                    let second = s.spawn(|| crate::sub::tell_or_hold(&p, "WORDS"));
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    if name == "gone" { close(&p.id); } else { for k in ["pending", "starting"] { untag(&p.id, k); } }
                    second.join().unwrap()
                });
                (second, typed(name), tagged(&p.id, "pending"))
            });
            let _ = tmux::run(&["kill-server"]);
            assert!(stays.0 == Ok(None) && stays.1.matches("WORDS").count() == 1 && !stays.1.contains("gate") && stays.2.is_empty(), "{stays:?}");
            assert!(gone.0.is_err() && gone.1.is_empty(), "nobody is told that it is kept: {gone:?}");
        });
    }

    /// Each is told by its own screen. What a key does there is played: only those at work and willing rest after one.
    #[test]
    fn the_keys_of_a_stop_go_only_to_agents_at_work_and_who_goes_on_is_named() {
        apart("the_keys_of_a_stop_go_only_to_agents_at_work_and_who_goes_on_is_named", || {
            use crate::halt::How;
            // stands in for tmux from the start: a bare has-session fails, so no client is kept and each look is a program
            let home = std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap());
            let real = std::process::Command::new("sh").args(["-c", "command -v tmux"]).output().unwrap().stdout;
            std::fs::create_dir_all(home.join("bin")).unwrap();
            std::fs::write(home.join("bin/tmux"), format!("#!/bin/sh\n[ \"$*\" = '-u has-session' ] && exit 1\ncase \" $* \" in *\" list-panes \"*) if rm '{0}/fails' 2>/dev/null; then echo busy >&2; exit 1; fi;; esac\nexec {1} \"$@\"\n",
                home.display(), String::from_utf8(real).unwrap().trim())).unwrap();
            std::fs::set_permissions(home.join("bin/tmux"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            let rule = "─".repeat(40);
            let working = format!("⏺ Sleeping\r\n✻ Coalescing… (3s)\r\n{rule}\r\n❯ \r\n{rule}\r\n  esc to interrupt\r\n");
            let resting_now = format!("⏺ Done.\r\n{rule}\r\n❯ \r\n{rule}\r\n  ⏸ manual mode on\r\n");
            let question = " Bash command\r\n\r\n   rm -rf build\r\n\r\n Do you want to proceed?\r\n ❯ 1. Yes\r\n   2. No\r\n\r\n Esc to cancel\r\n".to_string();
            let menu = format!("{rule}\r\n>\r\n{rule}\r\nQuota limit reached  (Google AI Pro)\r\n\r\n> Upgrade your plan\r\n  Wait until quota resets soon\r\n\r\nKeyboard: ↑/↓ Navigate\r\n");
            // what agy asks, while the last word of its hooks is that it works
            let unsaid = "Allow access to this file?\r\n\r\n> 1. Yes, allow access\r\n  2. No, deny access\r\n\r\n  ↑/↓ Navigate\r\nesc to cancel          auto · Gemini Neon · high\r\n";
            const NAMES: [&str; 9] = ["works", "rests", "asks", "deaf", "late", "own", "run", "menu", "unsaid"];
            let all = NAMES.map(|name| { let p = resting(name, ""); tag(&p.id, "name", name); p });
            let [works, _, asks, deaf, late, own, run, menu_there, asks_unsaid] = &all;
            let draw = |p: &Pane, state: &str, screen: &str| {
                let tty = tmux::run(&["display-message", "-p", "-t", &p.id, "#{pane_tty}"]).unwrap();
                std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H{screen}")).unwrap();
                tag(&p.id, "state", state);
            };
            for p in [works, deaf, own, run] { draw(p, "busy", &working); }
            draw(asks, "asks", &question);
            tag(&run.id, "factory", "r1");
            tag(&menu_there.id, "agent", "agy");
            draw(menu_there, "busy", &menu);
            tag(&asks_unsaid.id, "agent", "agy");
            draw(asks_unsaid, "busy", unsaid);
            std::thread::sleep(std::time::Duration::from_millis(300));
            let halt = crate::halt::begin(crate::halt::EVERYWHERE).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
            // the person writes to this one after the stop
            crate::acts::goes_on(&own.id, crate::acts::now());
            let over = std::sync::atomic::AtomicBool::new(false);
            let stood = std::thread::scope(|s| {
                // one whose turn begins a second after the stop
                s.spawn(|| { std::thread::sleep(std::time::Duration::from_secs(1)); draw(late, "busy", &working); });
                for (p, name) in [(works, "works"), (late, "late")] {
                    let (draw, over, resting_now) = (&draw, &over, &resting_now);
                    s.spawn(move || while !over.load(std::sync::atomic::Ordering::Relaxed) {
                        if !typed(name).is_empty() { return draw(p, "done", resting_now); }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    });
                }
                std::fs::write(home.join("fails"), "").unwrap();
                let stood = crate::halt::stop_work(&halt);
                over.store(true, std::sync::atomic::Ordering::Relaxed);
                stood
            });
            let how = |name: &str| stood.as_ref().unwrap().iter().find(|s| s.name == name).map(|s| s.how.clone());
            let says = NAMES.map(how);
            let failed = !home.join("fails").exists();
            let keys = NAMES.map(|name| typed(name).len());
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(says, [Some(How::Rests), None, Some(How::Asks), Some(How::Works(String::new())), Some(How::Rests), None, Some(How::Step), Some(How::Asks), Some(How::Asks)]);
            assert!(failed, "a look failed, or this shows nothing of that");
            // (works, rests, asks, deaf, late, own, run, menu, unsaid)
            assert_eq!((keys[0], keys[4], [keys[1], keys[2], keys[5], keys[6], keys[7], keys[8]]), (1, 1, [0; 6]), "{keys:?}");
            assert!((1..=4).contains(&keys[3]), "told more than once, and not at every look: {keys:?}");
        });
    }

    /// What the question before a stop says, "Go on" after it only for those it broke off, and all closed but only as they were seen.
    #[test]
    fn a_stop_counts_whom_it_meets_and_lifted_tells_only_those_it_broke_off() {
        apart("a_stop_counts_whom_it_meets_and_lifted_tells_only_those_it_broke_off", || {
            use crate::halt::EVERYWHERE;
            let rule = "─".repeat(40);
            let working = format!("⏺ Sleeping\r\n✻ Coalescing… (3s)\r\n{rule}\r\n❯ \r\n{rule}\r\n  esc to interrupt\r\n");
            let rests = format!("⏺ Done.\r\n{rule}\r\n❯ \r\n{rule}\r\n  ⏸ manual mode on\r\n");
            const NAMES: [&str; 4] = ["works", "rests", "asks", "run"];
            let all = NAMES.map(|name| { let p = resting(name, ""); tag(&p.id, "name", name); p });
            let [works, helper, asks, run] = &all;
            let draw = |p: &Pane, state: &str, screen: &str| {
                let tty = tmux::run(&["display-message", "-p", "-t", &p.id, "#{pane_tty}"]).unwrap();
                std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H{screen}")).unwrap();
                tag(&p.id, "state", state);
            };
            draw(works, "busy", &working);
            draw(asks, "asks", "Which test suite?\r\n❯ 1. Unit\r\n  2. Integration\r\nEnter to select · ↑/↓ to navigate · Esc to cancel\r\n");
            tag(&run.id, "factory", "r1");
            draw(run, "busy", &working);
            tag(&helper.id, "pending", "Paint the gate");
            tag(&helper.id, "parent", &works.id);
            std::thread::sleep(std::time::Duration::from_millis(300));
            let met = || crate::halt::look().unwrap().into_iter().find(|m| m.place == EVERYWHERE).unwrap();
            let before = met();
            let halt = crate::halt::begin(EVERYWHERE).unwrap();
            std::thread::scope(|s| {
                s.spawn(|| for _ in 0..1000 {
                    if !typed("works").is_empty() { return draw(works, "done", &rests); }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                });
                crate::halt::stop_work(&halt).unwrap();
            });
            let (stopped, keys) = (met(), typed("works").len());
            untag(&helper.id, "pending");
            // the project stopped too, then lifted with "Go on": everything's stop holds them still. And only once
            let project = crate::halt::place(&cwd(&works.id)).unwrap();
            let second = crate::halt::begin(&project).unwrap();
            let held = [(); 2].map(|()| crate::halt::lift_and_go_on(&project, second.at, crate::halt::Who::now()));
            let told = {
                let tty = tmux::run(&["display-message", "-p", "-t", &works.id, "#{pane_tty}"]).unwrap();
                std::thread::spawn(move || for (wanted, shows) in [("Go on", "Go on"), ("\r", "     ")] {
                    for _ in 0..1000 { if typed("works").contains(wanted) { break; } std::thread::sleep(std::time::Duration::from_millis(10)); }
                    std::fs::write(tty.trim(), format!("\x1b[3;3H{shows}")).unwrap();
                });
                crate::halt::lift_and_go_on(EVERYWHERE, halt.at, crate::halt::Who::now())
            };
            let others = ["rests", "asks", "run"].map(|name| typed(name).len());
            // all closed: not where others are there by now, and then nothing is stopped either
            let seen = met().stamp();
            let late = resting("late", "");
            let refused = (crate::halt::close_all(EVERYWHERE, &seen), crate::halt::all().len(), there(&late.id));
            let closed = crate::halt::close_all(EVERYWHERE, &met().stamp());
            let none = all_panes().into_iter().filter(|p| !p.agent.is_empty()).count();
            let _ = tmux::run(&["kill-server"]);
            assert_eq!((before.agents.len(), before.works, before.steps, before.runs, before.tasks, before.broken_off, before.stopped), (4, 1, 1, 1, 1, 0, None), "{before:?}");
            assert_eq!(before.asks.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["asks"]);
            assert_eq!((stopped.works, stopped.broken_off, stopped.stopped, keys), (0, 1, Some(halt.at), 1), "{stopped:?}");
            assert!(matches!(&held[0], Ok((0, not)) if not.len() == 1) && held[1] == Err(crate::halt::ANOTHER.into()), "{held:?}");
            assert_eq!((told, others), (Ok((1, vec![])), [0; 3]));
            assert_eq!(refused, (Err(crate::halt::CHANGED.into()), 0, true));
            assert_eq!((closed, none), (Ok((5, vec![])), 0));
        });
    }

    /// The stop looks for ten seconds who works. What a person allows in that time is theirs: no key breaks it off.
    #[test]
    fn an_agent_answered_while_all_are_being_stopped_goes_on() {
        apart("an_agent_answered_while_all_are_being_stopped_goes_on", || {
            let rule = "─".repeat(40);
            let working = format!("⏺ Sleeping\r\n✻ Coalescing… (3s)\r\n{rule}\r\n❯ \r\n{rule}\r\n  esc to interrupt\r\n");
            const NAMES: [&str; 3] = ["thread", "board", "deaf"];
            let all = NAMES.map(|name| { let p = resting(name, ""); tag(&p.id, "name", name); p });
            let draw = |p: &Pane, state: &str, screen: &str| {
                let tty = tmux::run(&["display-message", "-p", "-t", &p.id, "#{pane_tty}"]).unwrap();
                std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H{screen}")).unwrap();
                tag(&p.id, "state", state);
            };
            let [thread, board, deaf] = &all;
            for p in [thread, board] { draw(p, "asks", "Which test suite?\r\n❯ 1. Unit\r\n  2. Integration\r\nEnter to select · ↑/↓ to navigate · Esc to cancel\r\n"); }
            // (at work all the time, so that the stop goes on looking)
            draw(deaf, "busy", &working);
            std::thread::sleep(std::time::Duration::from_millis(300));
            let halt = crate::halt::begin(crate::halt::EVERYWHERE).unwrap();
            let (answered, stood) = std::thread::scope(|s| {
                let stops = s.spawn(|| crate::halt::stop_work(&halt));
                for (p, name) in [(thread, "thread"), (board, "board")] {
                    let (draw, working) = (&draw, &working);
                    s.spawn(move || for _ in 0..1000 {
                        if !typed(name).is_empty() { return draw(p, "busy", working); }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    });
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
                let one = || crate::asks::Reply::Choices(vec![1]);
                let asks = |p: &Pane| crate::asks::on_pane(&p.id, "claude", &capture(&p.id)).unwrap();
                // its thread, in the terminal; the dashboard and the Inbox send theirs as the second does
                let (tx, rx) = std::sync::mpsc::channel();
                let mut session = crate::session::Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
                *session.target.lock().unwrap() = crate::session::Target {
                    pane: thread.id.clone(), agent: "claude".into(), conversation: "t1".into(), observing: Some((thread.pid, "t1".into())), ..Default::default()
                };
                session.state.asks = Some(asks(thread));
                session.answer(one(), None);
                let second = crate::asks::reply(&board.id, "claude", &asks(board), &one());
                let first = session.rx.iter().find_map(|m| if let crate::session::Msg::Answered(_, _, said) = m { Some(said) } else { None });
                ((first, second), stops.join().unwrap())
            });
            let free = [thread, board, deaf].map(|p| !crate::acts::held(&p.id));
            let keys = NAMES.map(typed);
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(answered, (Some(Ok(Some(1))), Ok(())));
            assert_eq!((keys[0].as_str(), keys[1].as_str(), keys[2].is_empty()), ("1", "1", false), "the answer alone, and the stop did go on: {keys:?}");
            assert_eq!(free, [true, true, false], "{stood:?}");
        });
    }

    /// Its box: it shows the words typed there until their Enter.
    fn takes_them(p: &Pane, name: &'static str) {
        let tty = tmux::run(&["display-message", "-p", "-t", &p.id, "#{pane_tty}"]).unwrap();
        std::thread::spawn(move || for (wanted, draw) in [("WORDS", "WORDS"), ("\r", "     ")] {
            for _ in 0..1000 {
                if typed(name).contains(wanted) { break; }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            std::fs::write(tty.trim(), format!("\x1b[3;3H{draw}")).unwrap();
        });
    }

    #[test]
    fn a_stop_between_a_tasks_words_and_their_enter_keeps_it_and_it_goes_once_after() {
        apart("a_stop_between_a_tasks_words_and_their_enter_keeps_it_and_it_goes_once_after", || {
            let p = resting("helper", "");
            tag(&p.id, "name", "helper");
            tag(&p.id, "pending", "WORDS");
            let named = || all_panes().into_iter().find(|q| q.id == p.id).unwrap();
            takes_them(&p, "helper");
            let held = std::thread::scope(|s| {
                let given = s.spawn(|| crate::sub::give_held(&named(), "WORDS"));
                for _ in 0..1000 { if typed("helper").contains("WORDS") { break; } std::thread::sleep(std::time::Duration::from_millis(5)); }
                crate::halt::begin(crate::halt::EVERYWHERE).unwrap();
                given.join().unwrap()
            });
            let kept = (tagged(&p.id, "pending"), tagged(&p.id, "typed"), typed("helper").contains('\r'));
            crate::halt::lift(crate::halt::EVERYWHERE).unwrap();
            let after = crate::sub::give_held(&named(), "WORDS");
            // (two mallees may lift it, and both look what waits)
            let twice = crate::sub::give_held(&named(), "WORDS");
            let went = typed("helper");
            let _ = tmux::run(&["kill-server"]);
            assert!(held.as_ref().is_err_and(|e| e.contains("not sent yet")), "{held:?}");
            assert_eq!(kept, ("WORDS".into(), "1".into(), false));
            assert_eq!((after, twice), (Ok(()), Ok(())));
            assert_eq!((went.matches("WORDS").count(), went.matches('\r').count()), (1, 1), "{went:?}");
        });
    }

    /// Every way in for what no person sends this moment, by the stop alone: no agent here was stopped for itself.
    #[test]
    fn while_all_agents_are_stopped_nothing_begins_by_itself_and_a_persons_words_free_one() {
        apart("while_all_agents_are_stopped_nothing_begins_by_itself_and_a_persons_words_free_one", || {
            let [lead, helper, run] = ["lead", "helper", "run"].map(|name| resting(name, ""));
            tag(&run.id, "factory", "r1");
            for (p, name) in [(&lead, "lead"), (&helper, "helper"), (&run, "run")] { tag(&p.id, "name", name); }
            let named = |p: &Pane| all_panes().into_iter().find(|q| q.id == p.id).unwrap();
            let before = crate::acts::now() - 1;
            crate::halt::begin(crate::halt::EVERYWHERE).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
            let ways: [fn(&Pane) -> Result<(), String>; 3] = [crate::acts::may_go, crate::acts::may_go_unseen, crate::acts::may_report];
            let refused = ways.map(|may| say_if(&lead.id, "claude", None, "WORDS", Who::Itself, may));
            let told = crate::sub::tell(&named(&helper), "WORDS");
            let kept = (crate::sub::tell_or_hold(&named(&helper), "WORDS"), tagged(&helper.id, "pending"));
            let given = crate::sub::give_held(&named(&helper), "WORDS");
            // pressed before the stop, and only typed since: an agent can take half a minute to come up
            let late = say_to(&lead, "WORDS", Who::Person(before));
            let started = [Who::Itself, Who::Person(before)].map(|who| open("/", "/", "claude", &["true".into()], who));
            // the same from the browser and a phone, whose session is made once the agent is up
            let by_page = [false, true].map(|phone| {
                let (tx, rx) = std::sync::mpsc::channel();
                let mut s = crate::session::Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
                *s.target.lock().unwrap() = crate::session::Target {
                    pane: lead.id.clone(), agent: "claude".into(), conversation: "t1".into(), observing: Some((lead.pid, "t1".into())), ..Default::default()
                };
                s.pressed = Some(before);
                if phone { return s.phone_prompt("WORDS", false, false).map_err(|e| e.reply(serde_json::Value::Null).to_string()); }
                s.say("WORDS");
                crate::delivery::finish(&mut s)
            });
            // what a mallee from before this one goes by, and not on the run's
            let marks = [&lead, &helper, &run].map(|p| !tagged(&p.id, "held").is_empty());
            let nothing = (typed("lead"), typed("helper"));
            // sent before the stop, and typed since: it frees nothing
            crate::acts::goes_on(&lead.id, before);
            let still = crate::acts::held(&lead.id);
            // a person's words that didn't go free nobody either: it asks something first
            tag(&helper.id, "state", "asks");
            let unsent = (crate::sub::tell_unless_stopped(&named(&helper), "WORDS").is_err(), crate::acts::held(&helper.id), typed("helper"));
            tag(&helper.id, "state", "done");
            // an agent answers no question, in either way its command takes one
            // (a command answers only somebody's helper)
            tag(&helper.id, "parent", &lead.id);
            unsafe { std::env::set_var("MALLEE_REVIEW_AGENT", "1"); }
            let answers = [None, Some(serde_json::json!({"question": {}}))].map(|params| crate::sub::answer(&["helper".into()], params.as_ref()));
            unsafe { std::env::remove_var("MALLEE_REVIEW_AGENT"); }
            untag(&helper.id, "parent");
            // a person writes to one, and only that one goes on
            draws_words(&lead, "lead", 3);
            let own = say_in(&lead.id, "claude", "t1", "WORDS", false);
            let free = [&lead, &helper, &run].map(|p| crate::acts::held(&p.id));
            // stopped once more, it is held again
            crate::halt::begin(crate::halt::EVERYWHERE).unwrap();
            let again = crate::acts::held(&lead.id);
            crate::halt::lift(crate::halt::EVERYWHERE).unwrap();
            let unmarked = [&lead, &helper].map(|p| tagged(&p.id, "held").is_empty());
            takes_them(&helper, "helper");
            let after = (crate::sub::give_held(&named(&helper), "WORDS"), typed("helper").matches("WORDS").count(), tagged(&helper.id, "pending"));
            let _ = tmux::run(&["kill-server"]);
            assert!(refused.iter().all(|r| r.as_ref().is_err_and(|e| e == crate::halt::HELD && e.ends_with(crate::acts::WAITS))), "{refused:?}");
            assert_eq!(told, Err(crate::halt::REFUSED.into()));
            assert!(matches!(&kept.0, Ok(Some(said)) if said.contains("Don't give it again")) && kept.1 == "WORDS", "{kept:?}");
            assert!(given.is_err() && nothing == Default::default(), "{given:?} {nothing:?}");
            // (they don't wait anywhere, and whoever sent them hears that)
            assert_eq!(late, Err(crate::acts::STOPPED_FIRST.into()));
            assert!(by_page.iter().all(|r| r.as_ref().is_err_and(|e| e.contains(crate::acts::STOPPED_FIRST))), "{by_page:?}");
            assert_eq!(started, [Err(crate::halt::HELD.into()), Err(crate::acts::STOPPED_FIRST.into())]);
            assert_eq!(unsent, (true, true, String::new()), "it is held on, and its queue with it");
            assert_eq!(answers, [Err(crate::halt::REFUSED.into()), Err(crate::halt::REFUSED.into())]);
            assert_eq!((marks, unmarked), ([true, true, false], [true, true]));
            assert!(still && own.is_ok() && again, "{still} {own:?} {again}");
            assert_eq!(free, [false, true, false], "the one written to, and the run's own");
            assert_eq!(after, (Ok(()), 1, String::new()));
        });
    }

    /// Kept is only what can still be given, and then nobody is told to send it again.
    #[test]
    fn a_task_is_kept_for_a_helper_that_asks_and_not_for_one_that_ended() {
        apart("a_task_is_kept_for_a_helper_that_asks_and_not_for_one_that_ended", || {
            let (asks, ended) = (resting("asks", ""), resting("ended", ""));
            for (p, name) in [(&asks, "asks"), (&ended, "ended")] { tag(&p.id, "name", name); }
            let named = |p: &Pane| all_panes().into_iter().find(|q| q.id == p.id).unwrap();
            let (asks, ended) = (named(&asks), named(&ended));
            tag(&asks.id, "state", "asks");
            let kept = (crate::sub::tell_or_hold(&asks, "WORDS"), tagged(&asks.id, "pending"), typed("asks"));
            tmux::run(&["set-option", "-p", "-t", &ended.id, "remain-on-exit", "on"]).unwrap();
            std::process::Command::new("kill").args(["-KILL", &ended.pid.to_string()]).status().unwrap();
            for _ in 0..250 { if !alive(&ended.id) { break; } std::thread::sleep(std::time::Duration::from_millis(20)); }
            let stands = !alive(&ended.id) && there(&ended.id);
            let lost = (crate::sub::tell_or_hold(&ended, "WORDS"), tagged(&ended.id, "pending"));
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(kept, (Ok(Some("Kept, not sent yet: asks is given it once it can be. Don't give it again.".into())), "WORDS".into(), String::new()));
            assert!(stands, "its pane is there still, or this shows nothing");
            assert_eq!(lost, (Err("Not sent and not kept: ended isn't running any more.".into()), String::new()));
        });
    }

    #[test]
    fn a_persons_own_message_goes_to_an_agent_at_its_limit_and_nothing_else_does() {
        apart("a_persons_own_message_goes_to_an_agent_at_its_limit_and_nothing_else_does", || {
            let mut said = vec![];
            // (both files there before one is looked for: the folders are looked through once in a while)
            for (name, state, p) in [("queue", "failed"), ("ask", "busy")].map(|(name, state)| (name, state, refused_claude(name, state))) {
                // one of the person's that waits, and what another agent sends
                let waits = say_in(&p.id, "claude", name, "WORDS", true);
                let asked = crate::sub::tell(&p, "WORDS");
                let nothing = typed(name);
                draws_words(&p, name, 3);
                // and what they send now
                let own = if state == "failed" { say_in(&p.id, "claude", name, "WORDS", false) } else { say_to(&p, "WORDS", Who::now()) };
                said.push((waits, asked, nothing, own, typed(name)));
            }
            let _ = tmux::run(&["kill-server"]);
            for (waits, asked, nothing, own, went) in said {
                assert!(waits.as_ref().is_err_and(|e| e.contains("At its limit: ")), "{waits:?}");
                assert!(asked.as_ref().is_err_and(|e| e.contains("at its limit until ")), "{asked:?}");
                assert_eq!(nothing, "");
                assert!(own.is_ok() && went.contains("WORDS"), "{own:?} {went}");
            }
        });
    }

    #[test]
    fn a_message_not_drawn_away_yet_is_no_draft_of_a_person() {
        apart("a_message_not_drawn_away_yet_is_no_draft_of_a_person", || {
            let rule = "─".repeat(40);
            let there = resting("own", "from the browser");
            tag(&there.id, "acted", &anothers_message());
            let id = there.id.clone();
            let sends = std::thread::spawn(move || say(&id, "claude", "WORDS", Who::now()));
            std::thread::sleep(std::time::Duration::from_millis(700));
            let waits = !sends.is_finished() && typed("own").is_empty();
            // it draws them away
            let tty = tmux::run(&["display-message", "-p", "-t", &there.id, "#{pane_tty}"]).unwrap();
            std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H⏺ Done.\r\n{rule}\r\n❯ \r\n{rule}\r\n  ⏸ manual mode on\r\n")).unwrap();
            for _ in 0..100 {
                if typed("own").contains("WORDS") { break; }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let went = typed("own").contains("WORDS");
            // a person's own words there, with nothing sent just now
            let other = resting("other", "half a thought");
            let kept = (say(&other.id, "claude", "WORDS", Who::now()).is_err(), typed("other"));
            let _ = tmux::run(&["kill-server"]);
            assert!(waits && went, "{waits} {went}");
            assert_eq!(kept, (true, String::new()));
        });
    }

    #[test]
    fn words_seen_in_the_message_box_end_the_hold_of_the_question_before_them() {
        apart("words_seen_in_the_message_box_end_the_hold_of_the_question_before_them", || {
            let rule = "─".repeat(40);
            let there = resting("own", "");
            let tty = tmux::run(&["display-message", "-p", "-t", &there.id, "#{pane_tty}"]).unwrap();
            let draw = |screen: &str, shows: &str| {
                std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H{screen}")).unwrap();
                for _ in 0..100 {
                    if capture(&there.id).contains(shows) { return; }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                panic!("never drawn: {shows}");
            };
            let rest = |words: &str| format!("⏺ Done.\r\n{rule}\r\n❯ {words}\r\n{rule}\r\n  ⏸ manual mode on\r\n");
            let agent = pid(&there.id).unwrap();
            let sends = |id: &str, browser: bool| {
                if !browser { return say(id, "claude", "WORDS", Who::now()).is_ok(); }
                let (tx, rx) = std::sync::mpsc::channel();
                let mut s = crate::session::Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
                *s.target.lock().unwrap() = crate::session::Target {
                    pane: id.into(), agent: "claude".into(), conversation: "t1".into(), observing: Some((agent, "t1".into())), ..Default::default()
                };
                s.phone_prompt("WORDS", false, false).is_ok()
            };
            // from a page or a phone, then from the terminal
            let came = [true, false].map(|browser| {
                // (the Enter of the one before is written down too)
                std::thread::sleep(std::time::Duration::from_millis(300));
                let before = typed("own");
                tag(&there.id, "tried", "a w d me.1");
                // the box answered still stands: nothing is typed, and it stays held
                draw(" Bash command\r\n\r\n   rm -rf build\r\n\r\n Do you want to proceed?\r\n ❯ 1. Yes\r\n   2. No\r\n\r\n Esc to cancel\r\n", "Do you want");
                let refused = !sends(&there.id, browser) && typed("own") == before;
                let held = tagged(&there.id, "tried");
                // gone: held till the words are seen
                draw(&rest(""), "manual mode on");
                std::thread::scope(|s| {
                    let sent = s.spawn(|| sends(&there.id, browser));
                    for _ in 0..100 {
                        if typed("own").len() > before.len() { break; }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    let unseen = tagged(&there.id, "tried");
                    draw(&rest("WORDS"), "❯ WORDS");
                    (refused, held, unseen, sent.join().unwrap(), tagged(&there.id, "tried"))
                })
            });
            let _ = tmux::run(&["kill-server"]);
            let hold = "a w d me.1".to_string();
            assert_eq!(came, [(); 2].map(|()| (true, hold.clone(), hold.clone(), true, String::new())));
        });
    }

    /// It stops that turn, and nothing that waited goes after it. One from before the message is over with it.
    #[test]
    fn a_stop_pressed_while_a_message_is_typed_holds_on() {
        apart("a_stop_pressed_while_a_message_is_typed_holds_on", || {
            let rule = "─".repeat(40);
            let there = resting("own", "");
            let tty = tmux::run(&["display-message", "-p", "-t", &there.id, "#{pane_tty}"]).unwrap();
            let draw = |words: &str| std::fs::write(tty.trim(), format!("\x1b[2J\x1b[H⏺ Done.\r\n{rule}\r\n❯ {words}\r\n{rule}\r\n  ⏸ manual mode on\r\n")).unwrap();
            let agent = pid(&there.id).unwrap();
            let sends = |browser: bool| {
                let (tx, rx) = std::sync::mpsc::channel();
                let mut s = crate::session::Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
                *s.target.lock().unwrap() = crate::session::Target {
                    pane: there.id.clone(), agent: "claude".into(), conversation: "t1".into(), observing: browser.then(|| (agent, "t1".into())), ..Default::default()
                };
                if browser { return s.phone_prompt("WORDS", false, false).is_ok(); }
                s.send("WORDS");
                matches!(s.rx.recv_timeout(std::time::Duration::from_secs(20)), Ok(crate::session::Msg::Delivered(_)))
            };
            let came = [(true, false), (true, true), (false, false), (false, true)].map(|(browser, stop)| {
                draw("");
                std::thread::sleep(std::time::Duration::from_millis(300));
                let before = typed("own").len();
                // an older one, which the person goes on from by this message
                crate::acts::hold(&there.id);
                std::thread::sleep(std::time::Duration::from_millis(20));
                std::thread::scope(|scope| {
                    let sent = scope.spawn(|| sends(browser));
                    for _ in 0..100 {
                        if typed("own").len() > before { break; }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    if stop { crate::acts::hold(&there.id); }
                    draw("WORDS");
                    (sent.join().unwrap(), crate::acts::held(&there.id))
                })
            });
            let times = typed("own").matches("WORDS").count();
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(times, 4, "each is typed once");
            assert_eq!(came, [(true, false), (true, true), (true, false), (true, true)]);
        });
    }

    #[test]
    fn a_browsers_message_that_is_refused_says_why_and_nothing_is_typed() {
        apart("a_browsers_message_that_is_refused_says_why_and_nothing_is_typed", || {
            let (own, other) = (resting("own", ""), resting("other", "half a thought"));
            let code = |p: &Pane, pid: u32, words: &str, waited: bool| {
                let (tx, rx) = std::sync::mpsc::channel();
                let mut s = crate::session::Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
                *s.target.lock().unwrap() = crate::session::Target {
                    pane: p.id.clone(), agent: "claude".into(), conversation: "t1".into(), observing: Some((pid, "t1".into())), ..Default::default()
                };
                s.phone_prompt(words, false, waited).err().map(|e| e.reply(serde_json::Value::Null)["code"].as_str().unwrap_or("none").to_owned())
            };
            let (here, there) = (pid(&own.id).unwrap(), pid(&other.id).unwrap());
            let mut told = vec![("a sign", code(&own, here, "a\u{7}b", false)), ("another agent", code(&own, here + 1, "WORDS", false)), ("a draft", code(&other, there, "WORDS", false))];
            tag(&own.id, "state", "busy");
            told.push(("at work", code(&own, here, "WORDS", false)));
            tag(&own.id, "state", "done");
            tag(&own.id, "acted", &anothers_message());
            told.push(("another's message", code(&own, here, "WORDS", false)));
            untag(&own.id, "acted");
            crate::acts::hold(&own.id);
            told.push(("stopped, and it waited", code(&own, here, "WORDS", true)));
            let lock = pane_lock(&own.id, "input").unwrap();
            told.push(("typed into", code(&own, here, "WORDS", false)));
            drop(lock);
            // a pi without hooks, stopped before it replied: it is there, and nothing says whose conversation it has
            let labels = |agent: &str, session: &str, state: &str| for (k, v) in [("agent", agent), ("session", session), ("state", state), ("conv", "t1")] { if v.is_empty() { untag(&own.id, k) } else { tag(&own.id, k, v) } };
            labels("pi", "", "");
            for (what, pid) in [("a stopped pi", here), ("another pi", here + 1)] {
                let target = crate::session::Target { pane: own.id.clone(), agent: "pi".into(), conversation: "t1".into(), observing: Some((pid, "t1".into())), ..Default::default() };
                told.push((what, target.check_phone().err().map(|e| e.reply(serde_json::Value::Null)["code"].as_str().unwrap_or("none").to_owned())));
            }
            labels("claude", "t1", "done");
            // (one that draws nothing counts as one that looks)
            let mut looks = std::process::Command::new("tmux").args(["-C", "attach", "-t", "own"])
                .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
            for _ in 0..250 {
                if tmux::check_unattached(&own.id).is_err() { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            told.push(("its own screen open", code(&own, here, "WORDS", false)));
            let typed = (typed("own"), typed("other"));
            let _ = looks.kill();
            let _ = looks.wait();
            let _ = tmux::run(&["kill-server"]);
            let told: Vec<_> = told.iter().map(|(what, code)| (*what, code.as_deref())).collect();
            assert_eq!(told, [("a sign", Some("unsupported")), ("another agent", Some("gone")), ("a draft", Some("draft")), ("at work", Some("busy")),
                ("another's message", Some("busy")), ("stopped, and it waited", Some("held")), ("typed into", Some("busy")), ("a stopped pi", Some("unsupported")), ("another pi", Some("gone")), ("its own screen open", Some("own_screen"))]);
            assert_eq!(typed, (String::new(), String::new()));
        });
    }

    #[test]
    fn tmux_is_asked_the_same_of_a_new_request_as_the_last_look() {
        apart("tmux_is_asked_the_same_of_a_new_request_as_the_last_look", || {
            let pane = tmux::run(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "own", "sleep 60"]).unwrap().trim().to_string();
            for was in ["", "7-2000", "a,b}"] {
                for asks in [false, true] {
                    let state = |asks: bool| tag(&pane, "state", if asks { "asks" } else { "done" });
                    tag(&pane, "permission", was);
                    state(asks);
                    let before = asked(&pane);
                    for (now, asks_now) in [(was, false), (was, true), ("8-2000", asks), ("8-2000", true)] {
                        tag(&pane, "permission", now);
                        state(asks_now);
                        let said = tmux::run(&["display-message", "-p", "-t", &pane, &format!("#{{?{},goes,}}", not_asked_since(&before))]).unwrap();
                        assert_eq!(said.trim() == "goes", !asked_since(&pane, &before), "{was} {asks} then {now} {asks_now}");
                    }
                }
            }
            let _ = tmux::run(&["kill-server"]);
        });
    }

    #[test]
    fn mallee_joins_an_agent_that_only_a_phone_follows() {
        apart("mallee_joins_an_agent_that_only_a_phone_follows", || {
            std::env::set_current_dir(std::env::var("MALLEE_NO").unwrap()).unwrap();
            let root = std::env::current_dir().unwrap().to_string_lossy().into_owned();
            let pane = tmux::run(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "own", "sleep 60"]).unwrap().trim().to_string();
            let mut other = std::process::Command::new("sleep").arg("60").spawn().unwrap();
            let (owner, space) = (other.id().to_string(), tmux::session(&root));
            for (k, v) in [("agent", "claude"), ("space", space.as_str()), ("follower", owner.as_str())] { tag(&pane, k, v); }
            let joined = |agent: Option<&str>| {
                let open = crate::session::Open { agent: agent.map(Into::into), model: None, effort: None, new: false };
                crate::session::Session::open_with_pickers(open, false, None).unwrap().pane()
            };
            // another mallee's stays that one's
            assert_eq!((joined(Some("claude")), joined(None)), (String::new(), String::new()));
            for agent in [Some("claude"), None] {
                tag(&pane, "follower", &owner);
                tag(&pane, PHONE, &owner);
                assert_eq!(joined(agent), pane, "{agent:?}");
            }
            let _ = other.kill();
            let _ = other.wait();
            let _ = tmux::run(&["kill-server"]);
        });
    }

    #[test]
    fn nothing_is_typed_where_a_new_requests_box_is_still_to_come() {
        apart("nothing_is_typed_where_a_new_requests_box_is_still_to_come", || {
            let (said, typed) = said_after_a_no(0, "until [ -e go ]; do sleep .02; done; sleep .4; cat box");
            assert!(said.as_ref().is_err_and(|e| !crate::sub::maybe_sent(e)), "{said:?}");
            assert_eq!(typed, "");
        });
    }

    #[test]
    fn words_go_on_after_a_no_that_was_the_last_request() {
        apart("words_go_on_after_a_no_that_was_the_last_request", || {
            let (said, typed) = said_after_a_no(60, "until [ -s typed ]; do sleep .02; done; cat words");
            assert_eq!((said, typed.as_str()), (Ok(()), "go on\r"));
        });
    }

    /// hc's own commands, and no server, with a claude at its prompt in terminal t1: its folder, whose files `agent`, `state`
    /// and `machine` are its labels, `screen` what it shows and `sent` what it was sent. For a process that runs only this test.
    fn hc_stands_in() -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap());
        let rule = "─".repeat(40);
        std::fs::write(dir.join("screen"), format!("❯ make it\n  ⎿  Interrupted · What should Claude do instead?\n{rule}\n❯ \n{rule}\n  ⏸ manual mode on\n")).unwrap();
        for (label, says) in [("agent", "claude"), ("state", "done"), ("machine", ""), ("sent", "")] { std::fs::write(dir.join(label), says).unwrap(); }
        std::fs::write(dir.join("hc"), "#!/bin/sh\ncd \"$MALLEE_NO\"\ncase $1 in\nget) printf '{\"address\":\"t1\",\"state\":\"live\",\"labels\":{\"mallee\":\"1\",\"mallee_agent\":\"%s\",\"mallee_state\":\"%s\",\"mallee_machine\":\"%s\"}}' \"$(cat agent)\" \"$(cat state)\" \"$(cat machine)\" ;;\nls) echo '{\"terminals\":[{\"address\":\"t1\"}]}' ;;\nread) cat screen ;;\nsend) echo \"$3\" >> sent ;;\n*) exit 1 ;;\nesac\n").unwrap();
        std::fs::set_permissions(dir.join("hc"), std::fs::Permissions::from_mode(0o700)).unwrap();
        // SAFETY: this process runs only this test
        unsafe {
            std::env::set_var("PATH", format!("{}:/usr/bin:/bin", dir.display()));
            std::env::set_var("MALLEE_MUX", "hc");
            std::env::remove_var("HC_TERMINAL_SOCKET");
        }
        dir
    }

    #[test]
    fn outside_tmux_too_a_login_shell_on_another_machine_gets_no_words() {
        apart("outside_tmux_too_a_login_shell_on_another_machine_gets_no_words", || {
            let dir = hc_stands_in();
            let sent = || std::fs::read_to_string(dir.join("sent")).unwrap();
            std::fs::write(dir.join("machine"), "lab").unwrap();
            let claude = std::fs::read_to_string(dir.join("screen")).unwrap();
            // a login shell's greeting, one that updates itself, and a shell whose own prompt is framed
            let shells = ["Welcome to Ubuntu\nkoala@lab:~$ \n", "⠙ Updating oh-my-zsh…\n", "╭─ ~ ────────╮\n│ ❯ │\n╰────────────╯\n"];
            for (agent, prompt) in [
                ("claude", claude.as_str()),
                ("agy", "────────\n> \n────────\n? for shortcuts        Gemini 4 Neon · low\n"),
                ("grok", "  ╭────────╮\n  │ ❯      │\n  ╰── Grok 4.7 (high) ─╯\n  Shift+Tab:mode\n"),
                ("opencode", "  ┃\n  ┃\n  ┃  Build · Kimi\n  ╹▀▀▀▀▀▀▀▀\n  ~/shop:main\n"),
            ] {
                std::fs::write(dir.join("agent"), agent).unwrap();
                std::fs::write(dir.join("sent"), "").unwrap();
                // (not by `say`, which asks first whether the machine is there)
                let owner = all_panes().remove(0);
                for (screen, owner) in shells.iter().flat_map(|s| [(s, None), (s, Some(&owner))]) {
                    std::fs::write(dir.join("screen"), screen).unwrap();
                    let said = say_elsewhere("t1", agent, owner, "go on", None, Who::now());
                    assert!(said.as_ref().is_err_and(|e| e.contains("not at its prompt on lab") && !crate::sub::maybe_sent(e)), "{agent}: {said:?}\n{screen}");
                }
                assert_eq!(sent(), "");
                std::fs::write(dir.join("screen"), prompt).unwrap();
                assert_eq!((say_elsewhere("t1", agent, None, "go on", None, Who::now()), sent().as_str()), (Ok(()), "go on\n"), "{agent}");
            }
        });
    }

    #[test]
    fn in_kitty_words_are_sent_alone_or_not_at_all() {
        apart("in_kitty_words_are_sent_alone_or_not_at_all", || {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap());
            let rule = "─".repeat(40);
            let screen = |words: &str| format!("● Done.\n{rule}\n❯ {words}\n{rule}\n  ⏸ manual mode on\n");
            // kitty's own commands, and no kitty: what is pasted shows as `after` says
            std::fs::write(dir.join("kitten"), r#"#!/bin/sh
cd "$MALLEE_NO"
case $2 in
ls) echo '[{"tabs":[{"title":"t","windows":[{"id":7,"pid":1,"title":"","cwd":"/","user_vars":{"mallee":"1","mallee_agent":"claude","mallee_state":"done"}}]}]}]' ;;
get-text) cat screen ;;
send-text) for words; do :; done; printf '%s' "$words" >> sent; cp after screen ;;
send-key) echo " $5" >> sent ;;
esac
"#).unwrap();
            std::fs::set_permissions(dir.join("kitten"), std::fs::Permissions::from_mode(0o700)).unwrap();
            // SAFETY: this process runs only this test
            unsafe {
                std::env::set_var("PATH", format!("{}:/usr/bin:/bin", dir.display()));
                std::env::set_var("MALLEE_MUX", "kitty");
            }
            let owner = all_panes().remove(0);
            let sent = |after: &str| {
                for (file, text) in [("screen", screen("")), ("after", screen(after)), ("sent", String::new())] { std::fs::write(dir.join(file), text).unwrap(); }
                let said = say_to(&owner, "go on", Who::now());
                (said, std::fs::read_to_string(dir.join("sent")).unwrap())
            };
            assert_eq!(sent("go on"), (Ok(()), "go on enter\n".into()));
            let (said, typed) = sent("rm the old one go on");
            assert!(said.as_ref().is_err_and(|e| crate::sub::maybe_sent(e)), "{said:?}");
            assert_eq!(typed, "go on");
        });
    }

    #[test]
    fn hc_sends_nothing_to_an_agent_that_may_still_ask() {
        apart("hc_sends_nothing_to_an_agent_that_may_still_ask", || {
            let dir = hc_stands_in();
            let sent = || std::fs::read_to_string(dir.join("sent")).unwrap();
            std::fs::write(dir.join("state"), "asks").unwrap();
            let said = say("t1", "claude", "go on", Who::now());
            assert!(said.as_ref().is_err_and(|e| e.contains("Nothing was sent") && !crate::sub::maybe_sent(e)), "{said:?}");
            assert_eq!(sent(), "");
            std::fs::write(dir.join("state"), "done").unwrap();
            assert_eq!((say("t1", "claude", "go on", Who::now()), sent().as_str()), (Ok(()), "go on\n"));
        });
    }

    #[test]
    fn an_opencode_is_not_started_beside_one_that_may_show_its_conversation() {
        let pane = |agent: &str, says: &str, cwd: &str| Pane { id: "%1".into(), agent: agent.into(), agent_session: says.into(), session: tmux::session(cwd), cwd: cwd.into(), ..Default::default() };
        let conv = Conversation { agent: "opencode", id: "ses_1".into(), cwd: "/shop".into(), ..Default::default() };
        let can = |p: Pane| can_resume(&conv, &[p]).is_ok();
        assert!(!can(pane("opencode", "", "/shop")) && !can(pane("opencode", "ses_1", "/shop")));
        assert!(!can(Pane { parent: "%2".into(), ..pane("opencode", "", "/shop") }), "a sub");
        assert!(can(pane("opencode", "ses_2", "/shop")) && can(pane("opencode", "", "/other")) && can(pane("pi", "", "/shop")));
        assert!(can(Pane { alive: Some(false), ..pane("opencode", "", "/shop") }));
        assert!(can(Pane { machine: "box".into(), ..pane("opencode", "", "/shop") }), "on another machine");
    }

    /// No label says what these have open: their processes do, or nobody. A thread at rest from before one that says
    /// nothing goes on beside it.
    #[test]
    fn no_agent_is_started_on_a_conversation_that_a_live_one_has_or_may_have() {
        apart("no_agent_is_started_on_a_conversation_that_a_live_one_has_or_may_have", || {
            let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
            let locks = home.join(".gemini/antigravity-cli/presence");
            let leases = home.join(".grok/agent-host/session-leases");
            for dir in [&locks, &leases] { std::fs::create_dir_all(dir).unwrap(); }
            let runs = |holds: Option<&str>| {
                let held = holds.map_or_else(std::process::Stdio::null, |id| std::fs::File::create(locks.join(format!("{id}.lock"))).unwrap().into());
                std::process::Command::new("sleep").arg("60").stdin(held).spawn().unwrap()
            };
            let mut agents = [runs(Some("a1")), runs(Some("a2")), runs(None)];
            // Linux ps can report 441077234 days elapsed in the child's first clock tick.
            #[cfg(target_os = "linux")]
            std::thread::sleep(std::time::Duration::from_millis(20));
            let [one, two, silent] = [&agents[0], &agents[1], &agents[2]].map(|a| a.id());
            std::fs::write(leases.join("g1.lock"), format!("{one}\n")).unwrap();
            let pane = |agent: &str, pid: u32| Pane { id: "%1".into(), pid, agent: agent.into(), session: tmux::session("/shop"), cwd: "/shop".into(), ..Default::default() };
            let now = crate::session::now();
            let can = |agent: &'static str, id: &str, active: i64, panes: &[Pane]| can_resume(&Conversation { agent, id: id.into(), cwd: "/shop".into(), active, ..Default::default() }, panes);
            // begun long ago, and written to just now
            let old = home.join("prompt_history.jsonl");
            std::fs::write(&old, "{\"session_id\":\"x1\",\"timestamp\":\"2020-01-01T00:00:00Z\"}\n").unwrap();
            let old = Conversation { agent: "grok", id: "x1".into(), cwd: "/shop".into(), file: old, active: now, ..Default::default() };
            let result = std::panic::catch_unwind(|| {
                let by_mallee = Pane { managed: true, ..pane("grok", silent) };
                assert!(can_resume(&old, std::slice::from_ref(&by_mallee)).is_ok(), "one started new can't have it");
                assert!(can("grok", "x2", now, &[by_mallee]).is_err(), "one begun since it may have");
                assert!(can_resume(&old, &[pane("grok", silent)]).is_err(), "one started by hand may have been given it");
                let agys = [pane("agy", one), pane("agy", two)];
                // however long nothing was written, and each only its own
                assert!(can("agy", "a1", 0, &agys).unwrap_err().contains("has this thread open"));
                assert!(can("agy", "a2", 0, &agys).is_err() && can("agy", "a1", now, &agys[1..]).is_ok() && can("agy", "a3", now, &agys).is_ok());
                assert!(can("grok", "g1", 0, &[pane("grok", one)]).is_err() && can("grok", "g2", now, &[pane("grok", one)]).is_ok());
                for agent in ["claude", "codex", "pi", "agy", "grok"] {
                    let labelled = Pane { conv: "x1".into(), ..pane(agent, silent) };
                    assert!(can(agent, "x1", 0, std::slice::from_ref(&labelled)).is_err() && can(agent, "x2", now, &[labelled]).is_ok(), "{agent}");
                    let says_nothing = [pane(agent, silent)];
                    assert!(can(agent, "x1", now, &says_nothing).unwrap_err().contains("may be this one"), "{agent}");
                    assert!(can(agent, "x1", now - 3600, &says_nothing).is_ok(), "{agent}: at rest since before it");
                    assert!(can(agent, "x1", now, &[Pane { cwd: "/other".into(), session: tmux::session("/other"), ..pane(agent, silent) }]).is_ok());
                }
            });
            for a in &mut agents { let _ = a.kill(); let _ = a.wait(); }
            if let Err(e) = result { std::panic::resume_unwind(e); }
        });
    }

    /// Two claudes without hooks, begun in one folder from a phone and never opened: each is one row, by its thread's name and
    /// with its own pane, once that thread is written.
    #[test]
    fn an_agent_begun_from_a_phone_is_listed_once_by_its_thread() {
        apart("an_agent_begun_from_a_phone_is_listed_once_by_its_thread", || {
            let here = std::env::var("HOME").unwrap();
            let says = std::path::Path::new(&here).join(".claude/sessions");
            std::fs::create_dir_all(&says).unwrap();
            let panes = ["c1", "c2"].map(|id| {
                let pane = tmux::run(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", id, "-c", &here, "exec sleep 60"]).unwrap().trim().to_string();
                for (k, v) in [("agent", "claude"), ("started", "1"), ("since", "100")] { tag(&pane, k, v); }
                std::fs::write(says.join(format!("{}.json", pid(&pane).unwrap())), serde_json::json!({"sessionId": id}).to_string()).unwrap();
                pane
            });
            let saved = ["c1", "c2"].map(|id| Conversation { agent: "claude", id: id.into(), cwd: here.clone(), asked: id.into(), active: 200, ..Default::default() });
            let mut sources = crate::catalog::Sources::default();
            sources.look();
            sources.name_begun(&saved[..1]);
            let first = panes.each_ref().map(|p| tagged(p, "conv"));
            sources.look();
            sources.name_begun(&saved);
            let mut rows: Vec<_> = sources.heads(saved.to_vec(), 0).into_iter().map(|h| (h.id, h.pane)).collect();
            rows.sort();
            // /clear in the first one's own terminal, and another thing asked there: first said, then written
            std::fs::write(says.join(format!("{}.json", pid(&panes[0]).unwrap())), r#"{"sessionId":"c3"}"#).unwrap();
            sources.look();
            sources.name_begun(&saved);
            let unwritten = tagged(&panes[0], "conv");
            let after = [saved.to_vec(), vec![Conversation { id: "c3".into(), asked: "c3".into(), ..saved[0].clone() }]].concat();
            sources.look();
            sources.name_begun(&after);
            let mut then: Vec<_> = sources.heads(after, 0).into_iter().map(|h| (h.id, h.pane)).collect();
            then.sort();
            let old = can_resume(&saved[0], &all_panes());
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(first, ["c1", ""], "c2 is not written yet");
            let [one, two] = panes;
            assert_eq!(rows, [("c1".into(), one.clone()), ("c2".into(), two.clone())]);
            assert_eq!(unwritten, "c1", "c3 is not written yet");
            assert_eq!(then, [("c1".into(), String::new()), ("c2".into(), two), ("c3".into(), one)]);
            assert!(old.is_ok(), "the thread before is at rest: {old:?}");
        });
    }

    /// While a model switch puts one agent in another's place, nobody else gets the turn to start one on that conversation.
    #[test]
    fn a_switched_agent_leaves_no_moment_for_another_on_its_conversation() {
        apart("a_switched_agent_leaves_no_moment_for_another_on_its_conversation", || {
            let here = std::env::var("HOME").unwrap();
            let [old, new, third] = ["old", "new", "third"].map(|name| shown(name, "codex", "────────\n› \n────────"));
            tag(&old, "conv", "x1");
            let conv = Conversation { agent: "codex", id: "x1".into(), cwd: here.clone(), ..Default::default() };
            let (tx, rx) = std::sync::mpsc::channel();
            let target = crate::session::Target { pane: old.clone(), agent: "codex".into(), ..Default::default() };
            let mut s = crate::session::Session::new(here.into(), "codex".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
            s.starting = Some(crate::session::Starting { agent: "codex".into(), model: String::new(), effort: String::new(), words: None, replaces: Some((old.clone(), String::new())), conv: Some(conv.clone()) });
            // the switch waits in the middle, for the names
            let names = crate::sub::names::lock().unwrap();
            let other = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let turn = start_turn().map(drop);
                drop(names);
                turn
            });
            s.started(Ok(new.clone()));
            let turn = other.join().unwrap();
            let after = (alive(&old), tagged(&new, "conv"), unopened(&conv, |_| false).is_err());
            // another keeps the turn all the while: the old one stays, and it says why
            let held = start_turn().unwrap();
            s.starting = Some(crate::session::Starting { agent: "codex".into(), model: String::new(), effort: String::new(), words: Some("And the plums".into()), replaces: Some((new.clone(), String::new())), conv: Some(conv) });
            s.started(Ok(third.clone()));
            drop(held);
            let kept = (alive(&new), alive(&third), s.pane() == new, s.first.clone());
            let _ = tmux::run(&["kill-server"]);
            assert!(turn.as_ref().is_err_and(|e| e.contains("is starting an agent")), "{turn:?}");
            assert_eq!(after, (false, "x1".into(), true), "{}", s.note);
            assert_eq!(kept, (true, false, true, None), "{}", s.note);
            assert!(s.note.starts_with("Not switched: ") && s.note.contains("is starting an agent"), "{}", s.note);
        });
    }

    const AGY: &str = "Done.\n────────\n>\n────────\n? for shortcuts";

    /// An agent mallee started at home, with this on its screen, in a session of its own.
    fn shown(name: &str, agent: &str, screen: &str) -> String {
        let here = std::env::var("HOME").unwrap();
        let file = std::path::Path::new(&here).join(name);
        std::fs::write(&file, screen).unwrap();
        let pane = tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", name, "-c", &here, &format!("cat '{}'; exec sleep 60", file.display())]).unwrap().trim().to_string();
        for (k, v) in [("agent", agent), ("started", "1")] { tag(&pane, k, v); }
        let last = screen.lines().last().unwrap();
        for _ in 0..250 {
            if capture(&pane).contains(last) { break; }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        pane
    }

    /// A pi without hooks says that it works by its spinner alone, also under a notice whose rules are as wide as its box's.
    /// A switch waits for it; a person's own words go into its turn, as pi takes them.
    #[test]
    fn a_pi_at_work_under_a_notice_is_at_work_and_takes_a_persons_words() {
        apart("a_pi_at_work_under_a_notice_is_at_work_and_takes_a_persons_words", || {
            let rule = "─".repeat(40);
            let notice = format!("\x1b[33m{rule}\x1b[39m\n Update Available\n\x1b[33m{rule}\x1b[39m");
            let screen = |over: &str| format!("{notice}\n\n{over}\n\x1b[34m{rule}\x1b[39m\n \n\x1b[34m{rule}\x1b[39m\n0.0%/1.0M (auto)   a model");
            let (works, rests) = (shown("works", "pi", &screen("⠹ Working ~s")), shown("rests", "pi", &screen("Done.")));
            let of = |id: &str| {
                let p = all_panes().into_iter().find(|p| p.id == id).unwrap();
                (crate::acts::draws_work(&p), crate::acts::at_rest(&p).is_err(), crate::acts::takes_a_persons(&p))
            };
            let (works, rests) = (of(&works), of(&rests));
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(works, (true, true, Ok(false)));
            assert_eq!(rests, (false, false, Ok(false)));
        });
    }

    /// Closed for another in its place, an agent takes with it what is written in its own box and seen by nobody here.
    #[test]
    fn an_agent_is_closed_for_another_only_with_nothing_to_lose() {
        apart("an_agent_is_closed_for_another_only_with_nothing_to_lose", || {
            let look = |pane: &str| crate::sub::closable_now(pane, None);
            let rule = "─".repeat(40);
            let claude = |said: &str, words: &str| format!("⏺ {said}\n\n{rule}\n❯ {words}\n{rule}\n  ? for shortcuts");
            let grok = |words: &str| format!("Done.\n╭──────╮\n│ ❯ {words} │\n╰── Grok 4.7 ─╯\nShift+Tab:mode");
            let opencode = |words: &str| format!("Done.\n  ┃ {words}\n  ┃\n  ┃  Build · model\n  ╹▀▀▀▀");
            let boxes: Vec<_> = [
                ("claude", claude("Done.", ""), claude("Done.", "And the plums")),
                ("codex", claude("Done.", "").replace('❯', "›"), claude("Done.", "And the plums").replace('❯', "›")),
                ("agy", AGY.to_string(), AGY.replace('>', "> And the plums")),
                ("grok", grok(""), grok("And the plums")),
                ("opencode", opencode(""), opencode("And the plums")),
            ].into_iter().map(|(agent, empty, written)| (agent, look(&shown(&format!("{agent}-empty"), agent, &empty)), look(&shown(&format!("{agent}-written"), agent, &written)))).collect();
            // codex's box filled with a colour, without edges
            let filled = |words: &str| format!("• Done.\n\n\x1b[48;5;236m\x1b[K\n\x1b[1m›\x1b[0m\x1b[48;5;236m {words}\x1b[K\n\x1b[K\x1b[0m\n  ? for shortcuts");
            let filled = [("filled-empty", "\x1b[2mAsk Codex to do anything\x1b[0m\x1b[48;5;236m"), ("filled-written", "And the plums")].map(|(name, words)| look(&shown(name, "codex", &filled(words))));
            // claude at its limit: its words alone, and the menu it shows under them. The same menu for anything else is a question
            let unread = look(&shown("unread", "claude", "Done."));
            let menu = "❯ 1. Stop and wait for limit to reset\n  2. Upgrade your plan\n\nEnter to confirm · Esc to cancel";
            let words = "You've hit your limit · resets 4:59pm";
            let box_of = |said: &str| claude(said, "");
            let looks = [
                // its hook says the turn failed
                ("said", box_of(words), "failed", ""),
                ("menu", format!("⏺ {words}\n\n{menu}"), "asks", ""),
                // everything below can lose something
                ("other", format!("⏺ Two ways to go on\n\n{menu}"), "asks", ""),
                ("writes", format!("⏺ {words}\n\nDo you want to make this edit to plums.js?\n❯ 1. Yes\n  2. No\n\nEsc to cancel · Tab to amend"), "asks", ""),
                ("permission", format!("⏺ {words}\n\n{menu}"), "asks", "one"),
                ("tool", format!("⏺ Bash(curl shop)\n  ⎿  Error: rate limit reached\n\n✻ Working… (3s · esc to interrupt)\n\n{rule}\n❯ \n{rule}\n  ? for shortcuts"), "busy", ""),
                ("busy", format!("⏺ {words}\n\n{menu}"), "busy", ""),
            ].map(|(name, screen, state, permission)| {
                let pane = shown(name, "claude", &screen);
                tag(&pane, "state", state);
                if !permission.is_empty() { tag(&pane, "permission", permission); }
                (name, look(&pane))
            });
            // another process has just sent something there, its words not drawn yet
            let pane = shown("sent", "claude", &format!("⏺ {words}\n\n{menu}"));
            tag(&pane, "state", "asks");
            tag(&pane, "acted", &anothers_message());
            let sent = look(&pane);
            // in the person's own tmux: a window beside mallee's, which is in front; then that agent's in front
            tmux::run(&["new-session", "-d", "-s", "mine", "-x", "100", "-y", "20", "sleep 60"]).unwrap();
            let agent = shown("moved", "agy", AGY);
            tmux::run(&["move-window", "-d", "-s", "moved:", "-t", "mine:"]).unwrap();
            tmux::run(&["new-session", "-d", "-s", "outside", "-x", "100", "-y", "24", "env -u TMUX tmux attach -t mine"]).unwrap();
            for _ in 0..250 {
                if tmux::run(&["list-clients", "-t", "mine"]).is_ok_and(|c| !c.trim().is_empty()) { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let behind = look(&agent);
            tmux::run(&["select-window", "-t", &agent]).unwrap();
            let in_front = look(&agent);
            // words in its box right behind a message of mallee's can be that message: a new model waits, till they are a draft
            let own = shown("on-its-way", "opencode", &opencode("And the plums"));
            let choose = || crate::switching::choose(&own, crate::switching::Switch {
                id: "s1".into(), pid: 0, conv: "t1".into(), model: "one".into(), effort: "high".into(), was: ("one".into(), "low".into()),
                at: crate::switching::At::Waits, why: None, put_away: false, fresh: false, browser: false, agent: String::new(),
            }).map(|job| job.is_none());
            crate::acts::mark(&own, crate::acts::Act::Began);
            let on_its_way = (choose(), crate::switching::read(&own).unwrap().map(|s| (s.at, s.why)));
            untag(&own, "acted");
            let draft = choose();
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(on_its_way, (Ok(true), Some((crate::switching::At::Waits, None))));
            assert!(matches!(draft, Err(crate::session::NotSwitched::Draft(_))), "{draft:?}");
            assert!(filled[0].is_ok() && filled[1].is_err(), "{filled:?}");
            for (agent, empty, written) in boxes {
                assert_eq!(empty, Ok(()), "{agent}");
                assert_eq!(written.map_err(|e| e.to_string()), Err(format!("Not switched: words may stand in {agent}'s own box. Finish or clear them there first.")));
            }
            assert!(unread.is_err(), "a box that can't be read counts as full");
            for (name, look) in looks {
                assert_eq!(look.is_ok(), matches!(name, "said" | "menu"), "at a limit, {name}: {look:?}");
            }
            assert_eq!(sent.map_err(|e| e.to_string()), Err(format!("Not switched: {}", crate::acts::JUST)));
            assert_eq!(behind, Ok(()));
            assert_eq!(in_front.map_err(|e| e.to_string()), Err(format!("Not switched: {}", tmux::OWN_SCREEN)));
        });
    }

    /// What waited stays behind a switch; a person's own words go till it is carried out; and what can't be read lets nothing by.
    #[test]
    fn nothing_goes_past_a_switch_that_waits() {
        use crate::switching::{self, At, Switch, Why};
        apart("nothing_goes_past_a_switch_that_waits", || {
            let there = resting("own", "");
            let pane = there.id.as_str();
            let now = pid(pane).unwrap();
            let put = |at, pid, why| {
                let s = Switch { id: "s1".into(), pid, conv: "t1".into(), model: "opus $5".into(), effort: "high".into(), was: Default::default(), at, why, put_away: false, fresh: false, browser: false, agent: String::new() };
                switching::write(pane, Some(&s)).unwrap();
                (switching::read(pane) == Ok(Some(s))).to_string()
            };
            let browser = |waited: bool| {
                let (tx, rx) = std::sync::mpsc::channel();
                let mut s = crate::session::Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
                *s.target.lock().unwrap() = crate::session::Target {
                    pane: pane.into(), agent: "claude".into(), conversation: "t1".into(), observing: Some((now, "t1".into())), ..Default::default()
                };
                s.phone_prompt("WORDS", false, waited).err().map(|e| e.reply(serde_json::Value::Null)["code"].as_str().unwrap_or("none").to_owned())
            };
            let why = |said: Result<(), String>| said.err().unwrap_or_default();
            let all = || [crate::acts::may_go, crate::acts::may_go_unseen, crate::acts::may_report].map(|may| why(may(&there)));
            let waits = (put(At::Waits, now, Some(Why::Draft)), all(), why(switching::may_type(pane, None)), browser(true));
            let going = (put(At::Going, now, None), all(), why(say(pane, "claude", "WORDS", Who::now())), why(send_typed(&there, "WORDS", Who::Itself).map(|_| ())), browser(true), browser(false));
            let failed = (put(At::Failed, now, Some(Why::NotStarted)), all(), why(switching::may_type(pane, None)), browser(true));
            // closed by a person, it still holds what waited
            let away = switching::failed(pane).map(|s| switching::write(pane, Some(&Switch { put_away: true, ..s })));
            let away = (away, all());
            crate::acts::goes_on(pane, crate::acts::now());
            let after = (switching::read(pane), all());
            // at its limit as well: a report would be lost there
            let limited = shown("limited", "claude", &format!("⏺ You've hit your limit · resets 4:59pm\n\n{0}\n❯ \n{0}\n  ? for shortcuts", "─".repeat(40)));
            tag(&limited, "state", "failed");
            let s = Switch { id: "s2".into(), pid: pid(&limited).unwrap(), conv: String::new(), model: "opus".into(), effort: String::new(), was: Default::default(), at: At::Failed, why: None, put_away: false, fresh: false, browser: false, agent: String::new() };
            switching::write(&limited, Some(&s)).unwrap();
            let report = crate::acts::why_no_report(&limited).unwrap_or_default();
            // chosen for the agent that ran there before
            let other = (put(At::Going, now + 1, None), switching::read(pane), all());
            // from a later mallee
            tag(pane, "switch", r#"{"id":"s1","at":"paused"}"#);
            let unread = (all(), why(say(pane, "claude", "WORDS", Who::now())));
            let words = typed("own");
            let _ = tmux::run(&["kill-server"]);
            let three = |s: &str| [(); 3].map(|()| s.to_string());
            let some = |s: &str| Some(s.to_string());
            assert_eq!(waits, ("true".into(), three(switching::FIRST), String::new(), some("busy")));
            assert_eq!(going, ("true".into(), three(switching::GOING), switching::GOING.into(), switching::GOING.into(), some("busy"), some("busy")));
            let held = "The switch to opus $5 didn't happen, it couldn't be started with it: it waits until you send something.";
            let held = [held.to_string(), held.to_string(), String::new()];
            assert_eq!(failed, ("true".into(), held.clone(), String::new(), some("held")), "a helper's report goes");
            assert_eq!(away, (Some(Ok(())), held));
            assert!(report.contains("limit"), "{report}");
            assert_eq!(after, (Ok(None), three("")));
            assert_eq!(other, ("false".into(), Ok(None), three("")));
            assert_eq!(unread.0, [(); 3].map(|()| unread.1.clone()));
            assert!(unread.1.contains("can't read"), "{}", unread.1);
            assert_eq!(words, "");
        });
    }

    /// `mallee sub model` on claude: its "Switch model?" gets the yes and nothing else does; one at work waits.
    #[test]
    fn sub_model_says_yes_to_claudes_own_question() {
        apart("sub_model_says_yes_to_claudes_own_question", || {
            let dir = std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap());
            std::fs::write(dir.join("claude.py"), concat!(include_str!("../tests/claude_picker.py"), r#"
import os, sys, tty
tty.setraw(0)
box, works, stuck = b"", False, False
def draw():
    rule = "─" * 40
    os.write(1, ("\x1b[2J\x1b[H⏺ Done.\r\n%s\r\n❯ %s\r\n%s\r\n  ⏸ manual mode on" % (rule, box.decode(errors="ignore"), rule)).encode())
    if works: os.write(1, "\x1b[H✻ Working… (12s · esc to interrupt)".encode())
draw()
while True:
    got = os.read(0, 4096)
    if not got: break
    if works and got == b"\x03":
        works, got = stuck, b""
        with open("lines", "ab") as f: f.write(b"esc\n")
    box += got.replace(b"\x1b[200~", b"").replace(b"\x1b[201~", b"")
    while b"\r" in box:
        line, box = box.split(b"\r", 1)
        if line == b"/model": line = pick_model(confirm=True).encode()
        works, stuck = line in (b"work", b"stuck"), line == b"stuck"
        with open("lines", "ab") as f: f.write(line + b"\n")
    draw()
"#)).unwrap();
            let pane = tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", "own", "cd \"$MALLEE_NO\"; exec python3 claude.py"]).unwrap().trim().to_string();
            for (k, v) in [("agent", "claude"), ("state", "done"), ("started", "1"), ("session", "t1")] { tag(&pane, k, v); }
            for _ in 0..250 {
                if capture(&pane).contains("manual mode on") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let it = || all_panes().into_iter().find(|p| p.id == pane).unwrap();
            let other = crate::sub::switch_model(&it(), "codex", "shop-one", false).0;
            let changed = (crate::sub::switch_model(&it(), "claude", "haiku", false).0, tagged(&pane, "model"));
            // --now: the turn is cut off, the switch goes, and it is told to go on
            tmux::run(&["send-keys", "-t", &pane, "-l", "work"]).unwrap();
            tmux::run(&["send-keys", "-t", &pane, "Enter"]).unwrap();
            for _ in 0..250 {
                if capture(&pane).contains("esc to interrupt") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            tag(&pane, "state", "busy");
            let at_once = crate::sub::switch_now(&it(), "claude", "sonnet", false);
            std::thread::sleep(std::time::Duration::from_secs(4));
            // one whose screen still draws work after the key isn't left stopped: it is told to go on, and switches after
            tmux::run(&["send-keys", "-t", &pane, "-l", "stuck"]).unwrap();
            tmux::run(&["send-keys", "-t", &pane, "Enter"]).unwrap();
            for _ in 0..250 {
                if capture(&pane).contains("esc to interrupt") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            tag(&pane, "state", "busy");
            let stood = crate::sub::switch_now(&it(), "claude", "haiku", false);
            std::thread::sleep(std::time::Duration::from_secs(4));
            // words typed there and not sent: no key, and nothing changes
            tmux::run(&["send-keys", "-t", &pane, "-l", "work"]).unwrap();
            tmux::run(&["send-keys", "-t", &pane, "Enter"]).unwrap();
            for _ in 0..250 {
                if capture(&pane).contains("esc to interrupt") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            tmux::run(&["send-keys", "-t", &pane, "-l", "half a thought"]).unwrap();
            for _ in 0..250 {
                if capture(&pane).contains("half a thought") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            tag(&pane, "state", "busy");
            let drafted = crate::sub::switch_now(&it(), "claude", "haiku", false);
            let kept = capture(&pane).contains("half a thought");
            tag(&pane, "state", "busy");
            let waits = crate::sub::switch_model(&it(), "claude", "opus", false).0;
            let lines = std::fs::read_to_string(dir.join("lines")).unwrap();
            let _ = tmux::run(&["kill-server"]);
            assert!(other.starts_with("not changed:") && !other.contains("keeps the kind"), "{other}");
            assert_eq!(changed, ("changed".to_string(), "haiku".to_string()));
            assert_eq!(at_once, "changed, and was told to go on");
            assert_eq!(stood, "after this turn, and was told to go on");
            assert!(drafted.starts_with("not changed: ") && kept, "{drafted}");
            assert_eq!(waits, "after this turn");
            assert_eq!(lines.lines().collect::<Vec<_>>(), ["/model haiku", "work", "esc", "/model sonnet", "Your turn was cut off to switch your model. Go on with what you were doing.", "stuck", "esc", "Your turn was cut off to switch your model. Go on with what you were doing.", "work"]);
        });
    }

    #[test]
    fn a_switched_claude_is_listed_on_the_model_it_replies_with() {
        apart("a_switched_claude_is_listed_on_the_model_it_replies_with", || {
            let here = std::env::var("MALLEE_NO").unwrap();
            let pane = tmux::run(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "own", "-c", &here, "exec sleep 60"]).unwrap().trim().to_string();
            for (k, v) in [("agent", "claude"), ("started", "1"), ("session", "t1"), ("model", "claude-opus-5-6"), ("model_at", "1")] { tag(&pane, k, v); }
            let it = || all_panes().into_iter().find(|p| p.id == pane).unwrap();
            let before = crate::sub::model_now(&it());
            let home = crate::readers::claude::dirs_of(&it().cwd).remove(0);
            std::fs::create_dir_all(&home).unwrap();
            let at = crate::readers::rfc3339(crate::session::now() + 5);
            let line = |kind: &str| serde_json::json!({"type": kind, "sessionId": "t1", "uuid": kind, "timestamp": at, "cwd": it().cwd,
                "message": {"role": kind, "id": "m1", "model": "claude-sonnet-5-6", "content": [{"type": "text", "text": "Count the plums"}], "usage": {"input_tokens": 1, "output_tokens": 1}}}).to_string();
            std::fs::write(home.join("t1.jsonl"), format!("{}\n{}\n", line("user"), line("assistant"))).unwrap();
            let after = crate::sub::model_now(&it());
            let _ = tmux::run(&["kill-server"]);
            assert_eq!((before.as_str(), after.as_str()), ("claude-opus-5-6", "claude-sonnet-5-6"));
        });
    }

    #[test]
    fn helpers_started_after_and_new_get_that_model_and_no_other() {
        apart("helpers_started_after_and_new_get_that_model_and_no_other", || {
            let root = format!("/shop-{}", std::process::id());
            assert_eq!(crate::sub::held_model(&root, "lead", "claude", "opus").unwrap(), "opus");
            crate::sub::hold_new(&root, "lead", "claude", Some("sonnet")).unwrap();
            assert_eq!(crate::sub::held_model(&root, "lead", "claude", "").unwrap(), "sonnet");
            assert_eq!(crate::sub::held_model(&root, "lead", "claude", "sonnet").unwrap(), "sonnet");
            assert!(crate::sub::held_model(&root, "lead", "claude", "opus").unwrap_err().contains("held to sonnet"));
            // another kind, and another lead's, are not held; the person's holds every lead
            assert_eq!((crate::sub::held_model(&root, "lead", "codex", "").unwrap(), crate::sub::held_model(&root, "other", "claude", "opus").unwrap()), (String::new(), "opus".to_string()));
            crate::sub::hold_new(&root, "", "claude", Some("haiku")).unwrap();
            assert_eq!(crate::sub::held_model(&root, "lead", "claude", "").unwrap(), "haiku");
            crate::sub::hold_new(&root, "", "claude", None).unwrap();
            crate::sub::hold_new(&root, "lead", "claude", None).unwrap();
            assert_eq!(crate::sub::held_model(&root, "lead", "claude", "opus").unwrap(), "opus");
            assert_eq!(crate::sub::as_json("shop1", "s1", "not changed: it asks"), serde_json::json!({"name": "shop1", "id": "s1", "result": "not changed", "why": "it asks"}));
        });
    }

    /// Chosen at rest it is on its way before the call returns: words sent in that moment wait for it, and never reach the old model.
    #[test]
    fn words_sent_as_a_switch_is_typed_come_after_it() {
        use crate::switching::{self, At, Switch};
        apart("words_sent_as_a_switch_is_typed_come_after_it", || {
            let dir = std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap());
            // claude's box: what is typed stands in it till Enter, and each line is written down
            std::fs::write(dir.join("claude.py"), concat!(include_str!("../tests/claude_picker.py"), r#"
import os, sys, tty
tty.setraw(0)
box, asks = b"", False
def draw():
    rule = "─" * 40
    if asks: return os.write(1, ("\x1b[2J\x1b[H%s\r\n Switch the model?\r\n\r\n ❯ 1. Yes\r\n   2. No\r\n\r\n Enter to confirm · Esc to cancel" % rule).encode())
    os.write(1, ("\x1b[2J\x1b[H⏺ Done.\r\n%s\r\n❯ %s\r\n%s\r\n  ⏸ manual mode on" % (rule, box.decode(errors="ignore"), rule)).encode())
draw()
while True:
    got = os.read(0, 4096)
    if not got: break
    if asks: asks, got = False, b""
    box += got.replace(b"\x1b[200~", b"").replace(b"\x1b[201~", b"")
    while b"\r" in box:
        line, box = box.split(b"\r", 1)
        if line == b"/model": line = pick_model().encode()
        asks = b"shop-asks" in line
        with open("lines", "ab") as f: f.write(line + b"\n")
    draw()
"#)).unwrap();
            let pane = tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", "own", "cd \"$MALLEE_NO\"; exec python3 claude.py"]).unwrap().trim().to_string();
            // (its effort stands there from its start)
            for (k, v) in [("agent", "claude"), ("state", "done"), ("started", "1"), ("session", "t1"), ("effort", "high")] { tag(&pane, k, v); }
            for _ in 0..250 {
                if capture(&pane).contains("manual mode on") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let chosen = |id: String, model: &str, effort: &str, was: (&str, &str)| Switch {
                id, pid: 0, conv: "t1".into(), model: model.into(), effort: effort.into(), was: (was.0.into(), was.1.into()), at: At::Waits, why: None, put_away: false, fresh: false, browser: false, agent: String::new(),
            };
            let mut refused = 0;
            // (as if the three seconds were over in which what was typed last counts as a turn: by then its box has emptied too,
            // which on a loaded machine comes some time after the Enter)
            let later = || {
                for _ in 0..250 {
                    if capture(&pane).lines().any(|l| l.trim_end() == "❯") { break; }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                untag(&pane, "acted");
            };
            for n in 0..5 {
                later();
                let job = switching::choose(&pane, chosen(format!("s{n}"), &format!("claude-shop-{n}"), "high", ("opus", "high"))).unwrap().expect("it rests");
                refused += u32::from(say(&pane, "claude", &format!("words{n}"), Who::now()).is_err_and(|e| crate::acts::passes(&e)));
                let runs = std::thread::spawn(move || job.run());
                for _ in 0..200 {
                    if say(&pane, "claude", &format!("words{n}"), Who::now()).is_ok() { break; }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                runs.join().unwrap();
                // sent is not yet read, under load: the next choice comes once the box is empty again (in real use the three
                // seconds that `later` skips cover that)
                for _ in 0..500 {
                    if std::fs::read_to_string(dir.join("lines")).is_ok_and(|l| l.contains(&format!("words{n}\n"))) && !capture(&pane).contains("❯ words") { break; }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
            let last = switching::read(&pane).unwrap().map(|s| (s.id, s.at));
            // the pane says what it runs on once that was typed, not while it waits, nor where the agent asks about it
            let marks = || (tagged(&pane, "model"), tagged(&pane, "effort"));
            let held = marks();
            // right behind a message of this very process, before the agent shows any work: a model waits, however often it is
            // looked at, and another agent is refused, for that one never waits
            crate::acts::mark(&pane, crate::acts::Act::Began);
            let behind = switching::choose(&pane, chosen("m".into(), "haiku", "", ("opus", "high"))).unwrap().is_none();
            for _ in 0..3 { switching::carry_with(&pane, |_, _, _| None).unwrap(); }
            let behind = (behind, switching::read(&pane).unwrap().map(|s| (s.id, s.at)));
            let waiting = marks();
            switching::take_back(&pane, "m").unwrap();
            let handed = switching::choose(&pane, Switch { agent: "codex".into(), ..chosen("a".into(), "", "", ("opus", "high")) }).err();
            later();
            // the effort alone; a switch at work waits, one from before it is given up for it; and one with words in the box isn't begun
            switching::choose(&pane, chosen("e".into(), "opus", "low", ("opus", "high"))).unwrap().unwrap().run();
            later();
            // by a window that has another thread's effort still: that one is neither typed nor marked
            switching::choose(&pane, chosen("w".into(), "haiku", "high", ("opus", "high"))).unwrap().unwrap().run();
            let stale = marks();
            later();
            // from the browser too only what changed is typed
            switching::choose(&pane, Switch { browser: true, ..chosen("b".into(), "opus", "low", ("haiku", "low")) }).unwrap().unwrap().run();
            let both = marks();
            // (what a person chose, for this conversation: kept with the thread, not with its pane as the marks are)
            let kept = || crate::kept::values("chosen").into_iter().find(|(id, _)| id == "t1").map(|(_, said)| said).unwrap_or_default();
            let chose = || serde_json::from_str::<serde_json::Value>(&kept()).map(|c| [&c["agent"], &c["conv"], &c["model"], &c["effort"]].map(|v| v.as_str().unwrap_or("").to_string())).unwrap_or_default();
            assert_eq!(chose(), ["claude", "t1", "opus", ""], "the effort was the one it had, and not typed");
            later();
            switching::choose(&pane, chosen("q".into(), "claude-shop-asks", "", ("opus", "low"))).unwrap().unwrap().run();
            let asked = (capture(&pane).contains("Switch the model?"), marks());
            assert_eq!(chose(), ["claude", "t1", "opus", ""], "asked about, it isn't switched yet");
            // only 0.4.8's note is there, on the pane: taken over, and gone from it
            let note = kept();
            crate::kept::set_value("chosen", "t1", None).unwrap();
            tag(&pane, "chosen", &note);
            let _ = switching::again_on(&crate::readers::Conversation { agent: "claude", id: "t1".into(), ..Default::default() });
            assert_eq!((kept(), tagged(&pane, "chosen")), (note, String::new()));
            tmux::run(&["send-keys", "-t", &pane, "Escape"]).unwrap();
            for _ in 0..250 {
                if capture(&pane).contains("manual mode on") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            later();
            tag(&pane, "state", "busy");
            let waits = ["w1", "w2"].map(|id| switching::choose(&pane, chosen(id.into(), "haiku", "", ("opus", "low"))).unwrap().is_none());
            let other = switching::take_back(&pane, "w1").is_err();
            let back = switching::take_back(&pane, "w2").is_ok() && switching::read(&pane) == Ok(None);
            // one the list doesn't have is refused at once, at work too; one that waits is given up when a rule comes meanwhile
            let unknown = switching::choose(&pane, chosen("n".into(), "shop-nope", "", ("opus", "low"))).err();
            let own = switching::choose(&pane, chosen("o".into(), "shop-nope", "high", ("shop-nope", "low"))).unwrap().is_none();
            switching::choose(&pane, chosen("r".into(), "haiku", "", ("opus", "low"))).unwrap();
            let rules = crate::config_file("models.toml");
            std::fs::create_dir_all(rules.parent().unwrap()).unwrap();
            std::fs::write(&rules, "\"claude:haiku\" = \"never\"\n").unwrap();
            switching::carry_with(&pane, |_, _, _| None).unwrap();
            let ruled = switching::read(&pane).unwrap().map(|s| (s.id, s.at, s.why));
            std::fs::remove_file(&rules).unwrap();
            switching::write(&pane, None).unwrap();
            // so does one chosen in the terminal wait
            let (tx, rx) = std::sync::mpsc::channel();
            let target = crate::session::Target { pane: pane.clone(), agent: "claude".into(), conversation: "t1".into(), ..Default::default() };
            let mut window = crate::session::Session::new(dir.clone(), "claude".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
            (window.model, window.effort) = ("opus".into(), "low".into());
            // (at work, or with a message on its way that no turn is seen of yet)
            let from_terminal = [(true, None), (false, Some("words".to_string()))].map(|(busy, pending)| {
                (window.busy, window.pending) = (busy, pending);
                window.switch_model("haiku", None);
                (0..100).find_map(|_| { std::thread::sleep(std::time::Duration::from_millis(50)); switching::read(&pane).unwrap() })
                    .map(|s| { let _ = switching::take_back(&pane, &s.id); (s.at, s.model, s.effort, s.was) })
            });
            tag(&pane, "state", "done");
            tmux::run(&["send-keys", "-t", &pane, "-l", "half a thought"]).unwrap();
            for _ in 0..100 {
                if capture(&pane).contains("half a thought") { break; }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            std::thread::sleep(std::time::Duration::from_secs(4));
            let draft = switching::choose(&pane, chosen("d".into(), "haiku", "", ("opus", "low"))).err();
            let kept = switching::read(&pane);
            let lines = std::fs::read_to_string(dir.join("lines")).unwrap();
            let _ = tmux::run(&["kill-server"]);
            let mut said: Vec<String> = (0..5).flat_map(|n| [format!("/model claude-shop-{n}"), format!("words{n}")]).collect();
            said.push("/effort low".into());
            said.extend(["/model haiku".into(), "/model opus".into(), "/model claude-shop-asks".into()]);
            let mark = |model: &str, effort: &str| (model.to_string(), effort.to_string());
            assert_eq!((held, waiting), (mark("claude-shop-4", "high"), mark("claude-shop-4", "high")));
            assert_eq!(stale, mark("haiku", "low"));
            assert_eq!((both, asked), (mark("opus", "low"), (true, mark("opus", "low"))));
            assert_eq!(lines.lines().collect::<Vec<_>>(), said);
            assert_eq!((refused, last), (5, Some(("s4".into(), At::Done))));
            assert_eq!((waits, other, back), ([true; 2], true, true));
            assert!(matches!(unknown, Some(crate::session::NotSwitched::NotOffered(crate::models::No::NotOffered(_)))), "{unknown:?}");
            assert!(own, "only its effort changes");
            assert_eq!(ruled, Some(("r".into(), At::Failed, Some(switching::Why::NotOffered))));
            assert_eq!(behind, (true, Some(("m".into(), At::Waits))));
            assert!(matches!(handed, Some(crate::session::NotSwitched::Busy(_))), "{handed:?}");
            for waits in from_terminal { assert_eq!(waits, Some((At::Waits, "haiku".into(), "low".into(), ("opus".into(), "low".into())))); }
            assert!(matches!(draft, Some(crate::session::NotSwitched::Draft(_))), "{draft:?}");
            assert_eq!(kept, Ok(None));
        });
    }

    /// An agent that takes its model only as it starts: once by whoever comes first, and left in the middle never a second time.
    #[test]
    fn a_waiting_switch_is_carried_out_once() {
        use crate::switching::{self, At, Switch, Why};
        apart("a_waiting_switch_is_carried_out_once", || {
            let here = std::env::var("HOME").unwrap();
            let bin = std::path::Path::new(&here).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let program = bin.join("opencode");
            let screen = "Done.\n  ┃\n  ┃\n  ┃  Build · model\n  ╹▀▀▀▀";
            // (opencode is told its model by that variable, not on its line: `agents::opencode_as`)
            std::fs::write(&program, format!("#!/bin/sh\ncase \"$1\" in session|api) exit 1;; esac\necho \"$OPENCODE_CONFIG_CONTENT $*\" >> '{here}/argv'\necho \"x$MALLEE_KOALA_PROJECT\" >> '{here}/started'\nprintf '{}'\nexec sleep 60\n", screen.replace('\n', "\\n"))).unwrap();
            std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            let find: fn(&str, &str, &str) -> Option<Conversation> = |_, folder, id| Some(Conversation { agent: "opencode", id: id.into(), cwd: folder.into(), ..Default::default() });
            let put = |pane: &str, id: &str, at| switching::write(pane, Some(&Switch {
                id: id.into(), pid: pid(pane).unwrap(), conv: "ses_1".into(), model: "two".into(), effort: String::new(), was: Default::default(), at, why: None, put_away: false, fresh: false, browser: false, agent: String::new(),
            })).unwrap();
            let is = |pane: &str| switching::read(pane).unwrap().map(|s| (s.at, s.why));
            let shows = |pane: &str| {
                let (tx, rx) = std::sync::mpsc::channel();
                let target = crate::session::Target { pane: pane.into(), agent: "opencode".into(), conversation: "ses_1".into(), ..Default::default() };
                let mut s = crate::session::Session::new(here.clone().into(), "opencode".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
                s.conv = Some(Conversation { agent: "opencode", id: "ses_1".into(), cwd: here.clone(), ..Default::default() });
                s
            };
            let made = |id: &str| by_label(switching::MADE_FOR).unwrap().into_iter().filter(|(_, of)| of == id).map(|(p, _)| p).collect::<Vec<_>>();
            let starts = || std::fs::read_to_string(std::path::Path::new(&here).join("started")).unwrap_or_default().lines().count();
            let old = shown("old", "opencode", screen);
            tag(&old, "koala_project", "/shop");
            // one whose thread is streamed has no screen, and isn't switched
            tag(&old, "stream", "/tmp/none");
            let streamed = switching::choose(&old, switching::read(&{ put(&old, "s0", At::Waits); old.clone() }).unwrap().unwrap()).err();
            untag(&old, "stream");
            // nor one on another machine, which can't be started again from here: said as it is chosen
            tag(&old, "machine", "box");
            let far = switching::choose(&old, switching::read(&old).unwrap().unwrap()).err();
            untag(&old, "machine");
            put(&old, "s1", At::Waits);
            // in the middle of its turn, then with a question: it waits on, and says for what
            tag(&old, "state", "busy");
            switching::carry_with(&old, find).unwrap();
            let busy = is(&old);
            // looked at again and again, it never has the lock a Stop needs, nor that of the switch itself
            let free = std::thread::scope(|s| {
                let looks = s.spawn(|| for _ in 0..10 { switching::carry_with(&old, find).unwrap(); });
                let mut free = 0;
                for _ in 0..50 {
                    free += u32::from(input(&old).is_ok() && pane_lock(&old, "switch").unwrap().is_some());
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                looks.join().unwrap();
                free
            });
            tag(&old, "state", "asks");
            switching::carry_with(&old, find).unwrap();
            let asks = (is(&old), starts());
            tag(&old, "state", "done");
            // a terminal has the thread in hand, with a message that waits
            let was_pid = u64::from(pid(&old).unwrap());
            let mut window = shows(&old);
            window.queue.push("later".to_string().into());
            // (it waited before this window opened: nobody knows where it was chosen)
            window.take(crate::session::Msg::Switch(window.target().epoch, switching::read(&old).unwrap(), None));
            // claude is picked there to take over, and nothing is said yet
            window.hand("claude", Some("sonnet"), None);
            window.watch(false);
            // and a window of the browser has it open
            // (as mallee's plugin in opencode does: a page knows an opencode's conversation by that alone)
            tag(&old, "session", "ses_1");
            let mut tab = shows(&old);
            tab.sessions = true;
            let conv = Conversation { agent: "opencode", id: "ses_1".into(), cwd: here.clone(), file: std::path::Path::new(&here).join("ses_1"), ..Default::default() };
            crate::open::sample_in(&mut tab, all_panes().into_iter().find(|p| p.id == old).unwrap(), crate::session::head(conv, &[]));
            tab.watch(false);
            // stopped, and two mallees see in the same moment that it rests
            crate::acts::hold(&old);
            std::thread::scope(|s| for _ in 0..2 { s.spawn(|| switching::carry_with(&old, find).unwrap()); });
            // (carried out, nothing says any more for which switch it was made)
            let new: Vec<_> = by_label("replaced").unwrap().into_iter().filter(|(_, by)| by.split(' ').next() == Some(old.as_str())).map(|(p, _)| p).collect();
            let after = (made("s1").len(), alive(&old), starts(), new.iter().map(|p| is(p)).collect::<Vec<_>>());
            let goes = (tagged(&new[0], "conv"), crate::acts::held(&new[0]), tagged(&new[0], "follower"));
            let project = (tagged(&new[0], "koala_project"), std::fs::read_to_string(std::path::Path::new(&here).join("started")).unwrap(), tagged(&new[0], switching::MADE_FOR));
            // and so do messages that wait in the browser for just that one
            let its = |conv: &str, was: &str| switching::took_over((&new[0], u64::from(pid(&new[0]).unwrap())), (was, was_pid), conv);
            let queued = [its("ses_1", &old), its("", &old), its("ses_2", &old), its("ses_1", &new[0]), switching::took_over((&new[0], 1), (&old, was_pid), "ses_1")];
            // that terminal goes along, and never says that the agent ended
            let mut ended = false;
            for _ in 0..100 {
                if window.pane() == new[0] { break; }
                if let Ok(msg) = window.rx.recv_timeout(std::time::Duration::from_millis(200)) { ended |= matches!(msg, crate::session::Msg::Ended(..)); window.take(msg); }
            }
            let names = [window.target().agent, window.agent.clone(), window.model.clone(), window.hand_next.as_ref().map(|h| h.was.1.clone()).unwrap_or_default()];
            let window = (window.pane() == new[0], ended, window.queue.len(), window.note.clone());
            let mut lost = false;
            for _ in 0..100 {
                if tab.pane() == new[0] { break; }
                if let Ok(msg) = tab.rx.recv_timeout(std::time::Duration::from_millis(200)) { lost |= matches!(msg, crate::session::Msg::Ended(..)); tab.take(msg); }
                lost |= crate::serve::state(&tab)["target"].is_null();
            }
            let new_one = (new[0].clone(), pid(&new[0]).unwrap());
            let state = crate::serve::state(&tab);
            let tab = (lost, state["target"]["pane"].clone(), state["target"]["pid"].clone(), state["model"].clone());
            // another mallee keeps it in hand: heard as an end is, so that words on their way are settled, and said as it is
            tag(&new[0], "follower", &std::os::unix::process::parent_id().to_string());
            let mut late = shows(&old);
            // (also after a Stop at rest, when an end says nothing)
            late.stopped = Some(std::time::Instant::now());
            late.switch = switching::read(&new[0]).unwrap().map(|s| Switch { at: At::Going, ..s });
            assert!(late.switch.is_some());
            late.replaced = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(10));
            late.goes_on_in(new[0].clone());
            let told = late.rx.try_recv().unwrap();
            let by_channel = matches!(told, crate::session::Msg::Ended(..));
            late.take(told);
            let late = (by_channel, late.switch.is_none(), late.pane(), late.note.clone());
            tag(&new[0], "follower", &std::process::id().to_string());
            // (up by now, it says its conversation as the one before it did)
            tag(&new[0], "session", "ses_1");
            // a thread at rest is woken on the model chosen with the words, but an agent that runs isn't told them for that
            let chosen = |id: &str| {
                let mut s = shows("");
                let conv = Conversation { agent: "opencode", id: id.into(), cwd: here.clone(), file: std::path::Path::new(&here).join(id), ..Default::default() };
                s.wakes_on = Some(("three".into(), String::new(), false));
                s.take_up(crate::session::head(conv, &[]), false);
                s
            };
            let runs_there = { let s = chosen("ses_1"); (s.starting.is_none() && s.wakes_on.is_none(), s.note) };
            let (had, there) = (starts(), all_panes().into_iter().map(|p| p.id).collect::<Vec<_>>());
            let woken = chosen("ses_9");
            let _ = woken.rx.recv_timeout(std::time::Duration::from_secs(10));
            for _ in 0..250 { if starts() > had { break; } std::thread::sleep(std::time::Duration::from_millis(20)); }
            for p in all_panes().iter().filter(|p| !there.contains(&p.id)) { close(&p.id); }
            eprintln!("started: {}", std::fs::read_to_string(std::path::Path::new(&here).join("argv")).unwrap());
            let woken = (woken.note.clone(), std::fs::read_to_string(std::path::Path::new(&here).join("argv")).unwrap().lines().last().is_some_and(|l| l.contains("three") && l.contains("ses_9")));
            // whoever carried it out ended in the middle: both live, and nothing is closed however often it is looked at
            let cut = |n: u32| {
                let (left, half) = (shown(&format!("left{n}"), "opencode", screen), shown(&format!("half{n}"), "opencode", screen));
                put(&left, &format!("c{n}"), At::Going);
                tag(&half, switching::MADE_FOR, &format!("c{n}"));
                (left, half)
            };
            let refuses = |pane: &str| switching::may_type(pane, None).err().unwrap_or_default();
            let keep = |pane: &str, id: &str, two: [&str; 2]| switching::keep(pane, id, two.map(|p| (p, pid(p).unwrap_or_default())));
            let (left, half) = cut(1);
            // the new one comes up still: that has its time
            starts_up(&half);
            switching::carry_with(&left, find).unwrap();
            let comes = (refuses(&left), refuses(&half), switching::choice(&left).unwrap().is_none());
            tag(&half, "starting", &(crate::session::now() - 60).to_string());
            for _ in 0..3 { switching::carry_with(&left, find).unwrap(); }
            let both = (alive(&left), alive(&half), is(&left).map(|s| s.0));
            let held = [&left, &half].map(|p| (say(p, "opencode", "more", Who::now()) == Err(switching::CUT.into()), switching::choose(p, switching::read(&left).unwrap().unwrap()).is_err(), crate::acts::may_report(&all_panes().into_iter().find(|q| q.id == **p).unwrap()).is_err()));
            let (id, sides) = switching::choice(&half).unwrap().unwrap();
            // a terminal hears of it whichever of the two it has in hand
            let heard = [&left, &half].map(|p| {
                let window = shows(p);
                window.watch(false);
                let heard = (0..50).any(|_| matches!(window.rx.recv_timeout(std::time::Duration::from_millis(200)), Ok(crate::session::Msg::Switch(_, _, Some((of, _)))) if of == id));
                window.target.lock().unwrap().pane.clear();
                heard
            });
            let sides = (id, sides.map(|s| (s.pane, s.model, s.works, s.acted.is_some_and(|at| crate::acts::now().abs_diff(at.into()) < 60_000))));
            // Stop finds each of them
            let stops = [&left, &half].map(|p| { tag(p, "state", "busy"); let said = crate::acts::stop(p, "opencode"); tag(p, "state", "done"); untag(p, "held"); said });
            // a third agent doesn't take over from one of them: the other one would be left, and nobody chose
            let third = shown("third", "claude", screen);
            let replaced = crate::sub::replace(&here, &left, &third, "", None, 0);
            let mut hands = shows(&left);
            hands.hand("claude", None, None);
            hands.say("go on");
            let handed = (hands.starting.is_none(), hands.hand_next.is_some(), hands.rx.try_iter().any(|m| matches!(m, crate::session::Msg::SendFailed(_, why) if why == switching::CUT)));
            let third = (replaced, handed, alive(&left) && alive(&half));
            // chosen: not while the other one works, nor for another switch
            tag(&half, "state", "busy");
            let at_work = keep(&left, "c1", [&left, &half]).is_err() && keep(&left, "c0", [&left, &half]).is_err() && alive(&half);
            tag(&half, "state", "done");
            let others = keep(&left, "c1", [&left, &old]).is_err() && alive(&half);
            // a terminal has the new one in hand as the old one is kept
            let mut kept_by = shows(&half);
            (kept_by.model, kept_by.effort) = ("two".into(), "high".into());
            kept_by.queue.push("later".to_string().into());
            kept_by.watch(false);
            // (it says its conversation itself; no window ever wrote that on it)
            tag(&left, "session", "ses_1");
            keep(&left, "c1", [&left, &half]).unwrap();
            let mut ended = false;
            for _ in 0..100 {
                if kept_by.pane() == left { break; }
                if let Ok(msg) = kept_by.rx.recv_timeout(std::time::Duration::from_millis(200)) { ended |= matches!(msg, crate::session::Msg::Ended(..)); kept_by.take(msg); }
            }
            // (nobody knows here what the old one runs on: not the new one's name)
            let goes_back = (kept_by.pane() == left, ended, kept_by.model.clone() + &kept_by.effort, kept_by.queue.len());
            kept_by.target.lock().unwrap().pane.clear();
            let kept_old = (alive(&left), alive(&half), is(&left), switching::choice(&left).unwrap().is_none(), refuses(&left));
            // the new one, a helper whose lead and own helper go with it, left right before the old one was closed
            let (left, half) = cut(2);
            let (lead, own) = (shown("lead", "opencode", screen), shown("own", "opencode", screen));
            for (pane, key, value) in [(&left, "parent", SWITCHING), (&left, "parent_was", lead.as_str()), (&left, "name", "tests"), (&left, "replaced_by", half.as_str()), (&half, "parent", lead.as_str()), (&half, "name", "tests"), (&own, "parent", half.as_str())] { tag(pane, key, value); }
            switching::carry_with(&left, find).unwrap();
            let listed = all_panes().into_iter().filter(|p| p.id == left || p.id == half).count();
            // (its mallee ended before it said that it was up)
            tag(&half, "starting", &(crate::session::now() - 60).to_string());
            keep(&half, "c2", [&left, &half]).unwrap();
            let up = wait_started(&half, || false);
            let kept_new = (alive(&left), alive(&half), is(&half).map(|s| s.0), [tagged(&half, "parent") == lead, tagged(&half, "name") == "tests", tagged(&own, "parent") == half], crate::acts::held(&half));
            // the old one of a helper's, still hidden, for nobody looked before the press: it has back what had gone to the new one
            let (left, half) = cut(5);
            let own = shown("own5", "opencode", screen);
            let left_id = left.trim_start_matches('%');
            let half_id = half.trim_start_matches('%');
            let board = crate::board::file(&here);
            std::fs::write(&board, serde_json::json!([{"n": 1, "what": "pears", "by": format!("s{half_id}"), "name": "tests", "pid": pid(&half).unwrap(), "agent": "opencode", "done": false, "came_to": ""}]).to_string()).unwrap();
            for (pane, key, value) in [(&left, "parent", SWITCHING), (&left, "parent_was", lead.as_str()), (&left, "name", "tests"), (&left, "replaced_by", half.as_str()), (&half, "parent", SWITCHING), (&half, "name", "tests"), (&own, "parent", half.as_str())] { tag(pane, key, value); }
            tag(&own, "from", &format!("s{half_id}"));
            tag(&half, "state", "busy");
            let looked = keep(&left, "c5", [&left, &half]).is_err() && alive(&half);
            tag(&half, "state", "done");
            // (a /new in its own window meanwhile: it isn't followed as the one with the switch's conversation)
            tag(&left, "session", "ses_2");
            keep(&left, "c5", [&left, &half]).unwrap();
            let another = tagged(&left, "conv");
            let back = (looked, alive(&left), alive(&half), tagged(&left, "parent") == lead, tagged(&own, "parent") == left, tagged(&own, "from") == format!("s{left_id}"), crate::board::read(&board)[0].by == format!("s{left_id}"));
            // one that never came up can't be the one kept, and has no words to lose; a page of its own can stand over some
            let blank = |n: u32| { let (left, half) = cut(n); tmux::run(&["respawn-pane", "-k", "-t", &half, "printf page; exec sleep 60"]).unwrap(); std::thread::sleep(std::time::Duration::from_millis(300)); (left, half) };
            let (left, half) = blank(6);
            let page = keep(&left, "c6", [&left, &half]).is_err() && alive(&half);
            tag(&half, "starting", &(crate::session::now() - 60).to_string());
            let never = keep(&half, "c6", [&left, &half]).is_err() && alive(&left);
            keep(&left, "c6", [&left, &half]).unwrap();
            let blank = (page, never, alive(&left), alive(&half));
            // one of them ended by itself: the other goes on, and nobody is asked
            let (left, half) = cut(3);
            close(&half);
            switching::carry_with(&left, find).unwrap();
            let alone = (is(&left), alive(&left));
            let (left, half) = cut(4);
            close(&left);
            let alone = (alone, refuses(&half));
            let ends = starts();
            // typed, nobody knows whether it arrived
            let typed = resting("typed", "").id;
            put(&typed, "s4", At::Going);
            switching::carry_with(&typed, find).unwrap();
            let typed = is(&typed);
            let _ = tmux::run(&["kill-server"]);
            // (all that differs is said at once, for a play takes its time)
            let mut wrong: Vec<String> = Vec::new();
            macro_rules! same { ($got:expr, $wants:expr) => { match (&$got, &$wants) { (got, wants) => if *got != *wants { wrong.push(format!("{}: got {got:?}, wants {wants:?}", stringify!($got))); } } } }
            same!(busy, Some((At::Waits, None)));
            same!(asks, (Some((At::Waits, Some(Why::Asks))), 0));
            same!(after, (0, false, 1, vec![Some((At::Done, None))]));
            same!(goes, ("ses_1".into(), true, String::new()));
            same!(project, ("/shop".into(), "x/shop\n".into(), String::new()));
            same!(comes, (switching::GOING.into(), switching::GOING.into(), true));
            same!((both, held), ((true, true, Some(At::Going)), [(true, true, true); 2]));
            same!((sides.0.as_str(), sides.1.map(|s| (s.1, s.2, s.3))), ("c1", [(String::new(), false, true), ("two".into(), false, true)]));
            same!(stops, [Ok(()), Ok(())]);
            same!((at_work, others), (true, true));
            same!(heard, [true, true]);
            same!(third, (Err(switching::CUT.into()), (true, true, true), true));
            same!(window, (true, false, 1, "opencode is on two".into()));
            same!(queued, [true, true, false, false, false]);
            same!(tab, (false, serde_json::json!(new_one.0), serde_json::json!(new_one.1), serde_json::json!("two")));
            same!(runs_there, (true, "Its agent runs by now. Look at its model, then send this again.".to_string()));
            same!(woken, ("taking it up with opencode…".to_string(), true));
            same!(names, ["opencode", "claude", "sonnet", "two"]);
            same!(late, (true, true, String::new(), "It goes on in another window of mallee.".to_string()));
            same!(kept_old, (true, false, Some((At::Failed, Some(Why::NotStarted))), true, String::new()));
            same!((listed, up), (2, Ok(())));
            same!(back, (true, true, false, true, true, true, true));
            same!(another, "");
            same!(blank, (true, true, true, false));
            same!(kept_new, (false, true, Some(At::Done), [true; 3], true));
            same!(alone, ((Some((At::Failed, Some(Why::NotStarted))), true), String::new()));
            // (the thread that was woken, and nothing for any of the rest)
            same!(ends, 2);
            same!(free, 50);
            same!(goes_back, (true, false, String::new(), 1));
            if !matches!(far, Some(crate::session::NotSwitched::Unsupported(_))) { wrong.push(format!("far: {far:?}")); }
            if !matches!(streamed, Some(crate::session::NotSwitched::Unsupported(_))) { wrong.push(format!("streamed: {streamed:?}")); }
            same!(typed, Some((At::Failed, Some(Why::Maybe))));
            assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
        });
    }

    /// Opened after a switch that started the agent again, a thread shows the model that runs, not the one of its last reply.
    #[test]
    fn a_thread_opened_after_a_switch_shows_the_new_model() {
        use crate::switching::{self, At, Switch};
        apart("a_thread_opened_after_a_switch_shows_the_new_model", || {
            let [old, new] = ["old", "new"].map(|name| shown(name, "opencode", "Done."));
            switching::write(&old, Some(&Switch {
                id: "s1".into(), pid: pid(&old).unwrap(), conv: "ses_1".into(), model: "two".into(), effort: "high".into(), was: ("one".into(), "low".into()),
                at: At::Going, why: None, put_away: false, fresh: false, browser: true, agent: String::new(),
            })).unwrap();
            tag(&new, switching::MADE_FOR, "s1");
            tag(&new, "session", "ses_1");
            switching::passes_on(&old, &new).unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            let mut tab = crate::session::Session::new(std::env::var("HOME").unwrap().into(), "opencode".into(), Default::default(), tx, rx);
            tab.sessions = true;
            let conv = Conversation { agent: "opencode", id: "ses_1".into(), file: "ses_1".into(), model: "one".into(), model_at: 5, ..Default::default() };
            crate::open::sample_in(&mut tab, all_panes().into_iter().find(|p| p.id == new).unwrap(), crate::session::head(conv, &[]));
            let state = crate::serve::state(&tab);
            let _ = tmux::run(&["kill-server"]);
            assert_eq!((&state["model"], &state["effort"]), (&serde_json::json!("two"), &serde_json::json!("high")));
        });
    }

    /// A helper started again on its conversation doesn't report once more what the one before it had reported.
    #[test]
    fn a_helper_started_again_reports_nothing_twice() {
        apart("a_helper_started_again_reports_nothing_twice", || {
            let here = std::env::var("HOME").unwrap();
            let screen = "Done.\n  ┃\n  ┃\n  ┃  Build · model\n  ╹▀▀▀▀";
            let [lead, old, new] = ["lead", "old", "new"].map(|n| shown(n, "opencode", screen));
            for (k, v) in [("parent", lead.as_str()), ("name", "tests"), ("session", "x1"), ("sent", "100"), ("reported", "100:replied:t7")] { tag(&old, k, v); }
            for (k, v) in [("parent", SWITCHING), ("name", "tests")] { tag(&new, k, v); }
            // while a switch that was cut off stands, the new one's last words are the old one's; the label alone says nothing
            use crate::switching::{self, At, Switch};
            tag(&new, switching::MADE_FOR, "s1");
            let label = switching::made_for(&new).unwrap().is_none();
            switching::write(&old, Some(&Switch { id: "s1".into(), pid: pid(&old).unwrap(), conv: "x1".into(), model: "two".into(), effort: String::new(), was: Default::default(), at: At::Going, why: None, put_away: false, fresh: false, browser: false, agent: String::new() })).unwrap();
            let stands = switching::made_for(&new).unwrap().is_some();
            switching::write(&old, None).unwrap();
            untag(&new, switching::MADE_FOR);
            let done = crate::sub::replace(&here, &old, &new, "two", Some("x1"), 0);
            let has = ["parent", "sent", "reported"].map(|k| tagged(&new, k));
            let _ = tmux::run(&["kill-server"]);
            assert_eq!((label, stands), (true, true));
            assert_eq!((done, has), (Ok(()), [lead, "100".into(), "100:replied:t7".into()]));
        });
    }

    /// Nothing is marked from a screen that can't be read.
    #[test]
    fn an_unread_screen_marks_no_model() {
        apart("an_unread_screen_marks_no_model", || {
            let pane = shown("blank", "claude", " ");
            let t = crate::session::Target { pane: pane.clone(), agent: "claude".into(), ..Default::default() };
            crate::session::mark_switched(&t, "opus", "", false);
            let blank = tagged(&pane, "model");
            tmux::run(&["respawn-pane", "-k", "-t", &pane, "echo Done.; exec sleep 60"]).unwrap();
            for _ in 0..250 { if capture(&pane).contains("Done.") { break; } std::thread::sleep(std::time::Duration::from_millis(20)); }
            crate::session::mark_switched(&t, "opus", "", false);
            let read = tagged(&pane, "model");
            let _ = tmux::run(&["kill-server"]);
            assert_eq!((blank.as_str(), read.as_str()), ("", "opus"));
        });
    }

    /// Why an agent ended as it started is what it said last itself, not the line tmux puts under that.
    #[test]
    fn an_agent_that_ends_as_it_starts_gives_its_own_reason() {
        apart("an_agent_that_ends_as_it_starts_gives_its_own_reason", || {
            let ends = |name: &str, does: &str| {
                let pane = tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", name, "sleep 60"]).unwrap().trim().to_string();
                tmux::run(&["set-option", "-p", "-t", &pane, "remain-on-exit", "on"]).unwrap();
                // (only one that mallee started is closed)
                tag(&pane, "started", "1");
                tmux::run(&["respawn-pane", "-k", "-t", &pane, does]).unwrap();
                for _ in 0..250 { if !alive(&pane) { break; } std::thread::sleep(std::time::Duration::from_millis(20)); }
                (crate::session::check_started(&pane, "codex"), there(&pane))
            };
            let _keep = shown("keep", "codex", "here");
            // (tmux itself loses the line of a program that is gone in the same moment, on a busy computer: it never stands in its history)
            let (says, silent) = (ends("says", "echo 'Error: that model is not to be had'; sleep .3; exit 1"), ends("silent", "exit 1"));
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(says, (Err("codex ended as it started: Error: that model is not to be had".into()), false));
            assert_eq!(silent, (Err("codex ended as it started: it gave no reason".into()), false));
        });
    }

    /// Typed into an agent that takes its model so, a switch is looked at under the input lock as well: whoever asked for it
    /// may not know yet that it works.
    #[test]
    fn a_model_is_typed_only_into_an_agent_at_rest() {
        apart("a_model_is_typed_only_into_an_agent_at_rest", || {
            use crate::session::{Msg, NotSwitched, Session, Switch, Target};
            let switch = |p: &Pane| {
                let (tx, rx) = std::sync::mpsc::channel();
                let target = Target { pane: p.id.clone(), agent: "claude".into(), ..Default::default() };
                let mut s = Session::new("/x".into(), "claude".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
                assert_eq!(s.try_switch("opus", None), Ok(Switch::Typing));
                s.rx.recv_timeout(std::time::Duration::from_secs(40)).unwrap()
            };
            let works = resting("works", "");
            tag(&works.id, "state", "busy");
            let busy = switch(&works);
            let half = switch(&resting("half", "half a thought"));
            switch(&resting("rests", ""));
            // the effort alone: no model is typed with it, for the person can have set another in claude itself
            let own = resting("own", "");
            let (tx, rx) = std::sync::mpsc::channel();
            let target = Target { pane: own.id.clone(), agent: "claude".into(), ..Default::default() };
            let mut s = Session::new("/x".into(), "claude".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
            s.model = "opus".into();
            s.switch_effort("opus", "high");
            s.rx.recv_timeout(std::time::Duration::from_secs(40)).unwrap();
            let _ = tmux::run(&["kill-server"]);
            assert!(matches!(&busy, Msg::NotSwitched(_, _, _, NotSwitched::Busy(e)) if e.contains("at work")));
            assert!(matches!(&half, Msg::NotSwitched(_, _, _, NotSwitched::Draft(_))));
            assert_eq!((typed("works"), typed("half")), (String::new(), String::new()));
            assert!(typed("rests").contains("/model") && !typed("rests").contains("opus"), "{}", typed("rests"));
            assert!(typed("own").contains("/effort high") && !typed("own").contains("/model"), "{} {}", typed("own"), s.note);
        });
    }

    /// The whole way: an agent in auto, handed over to opencode, that one started again for another model by the next mallee.
    #[test]
    fn opencode_after_an_agent_in_auto_asks_and_still_does_on_another_model() {
        apart("opencode_after_an_agent_in_auto_asks_and_still_does_on_another_model", || {
            use crate::session::{Msg, Session, Target};
            let here = std::env::var("HOME").unwrap();
            let bin = std::path::Path::new(&here).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            // (mallee's own looks into its conversations are no start)
            let program = bin.join("opencode");
            std::fs::write(&program, format!("#!/bin/sh\ncase \"$1\" in session|api) exit 1;; esac\necho \"$OPENCODE_CONFIG_CONTENT $*\" >> '{here}/started'\nprintf 'Done.\\n  ┃\\n  ┃\\n  ┃  Build · model\\n  ╹▀▀▀▀'\nexec sleep 60\n")).unwrap();
            std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            let rule = "─".repeat(40);
            let claude = shown("claude", "claude", &format!("⏺ Done.\n{rule}\n❯ \n{rule}\n  ⏵⏵ auto mode on"));
            let session = |pane: &str, agent: &str| {
                let (tx, rx) = std::sync::mpsc::channel();
                let target = Target { pane: pane.into(), agent: agent.into(), ..Default::default() };
                Session::new(here.clone().into(), agent.into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx)
            };
            let comes_up = |s: &mut Session| {
                let was = s.pane();
                while let Ok(msg) = s.rx.recv_timeout(std::time::Duration::from_secs(40)) {
                    let up = matches!(msg, Msg::Started(_) | Msg::HandedOn(..));
                    s.take(msg);
                    if up { break; }
                }
                assert_ne!(s.pane(), was, "{}", s.note);
                (s.pane(), tagged(&s.pane(), "mode"))
            };
            let mut s = session(&claude, "claude");
            s.hand("opencode", Some("one"), None);
            // (as `switching::hands` does: this opencode takes no words)
            s.made_for = "h1".into();
            s.say("go on");
            let (pane, label) = comes_up(&mut s);
            let mut s = session(&pane, "opencode");
            s.conv = Some(Conversation { agent: "opencode", id: "ses_1".into(), cwd: here.clone(), ..Default::default() });
            s.effort = "high".into();
            s.switch_model("two", None);
            let (_, then) = comes_up(&mut s);
            // kept with the thread, for its next start; without an effort, which opencode doesn't take
            let kept = crate::kept::values("chosen").into_iter().find(|(id, _)| id == "ses_1").map(|(_, said)| said).unwrap_or_default();
            assert!(kept.contains(r#""model":"two""#) && kept.contains(r#""effort":"""#), "{kept}");
            let _ = tmux::run(&["kill-server"]);
            let started = std::fs::read_to_string(std::path::Path::new(&here).join("started")).unwrap();
            let lines: Vec<_> = started.lines().collect();
            assert_eq!((lines.len(), label.as_str(), then.as_str()), (2, "ask", "ask"), "{started}");
            for (line, model) in lines.iter().zip(["one", "two"]) {
                assert!(line.contains(model) && line.contains(r#""resource":"shell:*""#) && !line.contains("--auto"), "{line}");
            }
        });
    }

    /// What a new thread was begun on is noted on its pane, and goes to its conversation once that is written: to no older one, for
    /// no other agent in that pane, and not over what was chosen later.
    #[test]
    fn a_new_thread_keeps_the_model_it_was_begun_on() {
        apart("a_new_thread_keeps_the_model_it_was_begun_on", || {
            use crate::switching::{begins, chosen};
            let here = std::env::var("HOME").unwrap();
            let home = std::path::Path::new(&here);
            let says = home.join(".claude/sessions");
            std::fs::create_dir_all(&says).unwrap();
            let ids = ["new", "old", "bare", "later", "other", "switched"];
            let (year, soon) = ("2020-01-01T10:00:00.000Z", "2099-01-01T10:00:00.000Z");
            let mut threads = vec![];
            for id in ids {
                let pane = tmux::run(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", id, "-c", &here, "exec sleep 60"]).unwrap().trim().to_string();
                for (k, v) in [("agent", "claude"), ("started", "1")] { tag(&pane, k, v); }
                begins(&pane, "claude", "opus", "high");
                if id == "other" { tmux::run(&["respawn-pane", "-k", "-t", &pane, "exec sleep 60"]).unwrap(); }
                // (chosen before anyone knows the conversation; and with it known, while the note is still there)
                if id == "switched" { chosen(&pane, "claude", "", "sonnet", "", false); }
                if id == "later" { chosen(&pane, "claude", id, "haiku", "", false); }
                std::fs::write(says.join(format!("{}.json", pid(&pane).unwrap())), serde_json::json!({"sessionId": id}).to_string()).unwrap();
                let file = home.join(format!("{id}.jsonl"));
                let line = |kind: &str, at: &str| serde_json::json!({"type": kind, "sessionId": id, "uuid": format!("{kind}{at}"), "timestamp": at, "cwd": here,
                    "message": {"role": kind, "id": format!("m{at}"), "model": "claude-opus-5-6", "content": [{"type": "text", "text": "Count the plums"}], "usage": {"input_tokens": 1, "output_tokens": 1}}}).to_string();
                let first = if id == "old" { year } else { soon };
                // (one is listed before its first message is in)
                std::fs::write(&file, if id == "bare" { String::new() } else { [line("user", first), line("assistant", first), line("user", soon)].map(|l| l + "\n").concat() }).unwrap();
                threads.push((pane, Conversation { agent: "claude", id: id.into(), file, cwd: here.clone(), asked: id.into(), active: 200, ..Default::default() }));
            }
            let (panes, mut all): (Vec<_>, Vec<_>) = threads.into_iter().unzip();
            let notes = || panes.iter().filter(|p| !tagged(p, "begun_on").is_empty()).count();
            let mut sources = crate::catalog::Sources::default();
            sources.look();
            sources.name_begun(&[]);
            // (all but the one with another agent in its pane wait for their conversation)
            let waits = notes();
            sources.name_begun(&all);
            let left = (notes(), crate::kept::values("chosen").iter().any(|(id, _)| id == "bare"));
            // its first message comes
            std::fs::copy(&all[0].file, &all[2].file).unwrap();
            all[2].active += 1;
            sources.name_begun(&all);
            let then = notes();
            let kept = crate::kept::values("chosen");
            let _ = tmux::run(&["kill-server"]);
            let on = |id: &str| kept.iter().find(|(of, _)| of == id).map(|(_, said)| {
                let v: serde_json::Value = serde_json::from_str(said).unwrap();
                ["model", "effort"].map(|k| v[k].as_str().unwrap().to_string())
            });
            let to = |model: &str, effort: &str| Some([model.to_string(), effort.to_string()]);
            assert_eq!((waits, left, then), (5, (1, false), 0));
            assert_eq!(ids.map(on), [to("opus", "high"), None, to("opus", "high"), to("haiku", ""), None, to("sonnet", "")]);
        });
    }

    /// Only a model that was named as the thread was begun is noted.
    #[test]
    fn a_new_thread_without_a_model_gets_no_note() {
        apart("a_new_thread_without_a_model_gets_no_note", || {
            use crate::session::Session;
            let here = std::env::var("HOME").unwrap();
            let bin = std::path::Path::new(&here).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let program = bin.join("opencode");
            std::fs::write(&program, "#!/bin/sh\ncase \"$1\" in session|api) exit 1;; esac\nprintf 'Done.\\n  ┃\\n  ┃\\n  ┃  Build · model\\n  ╹▀▀▀▀'\nexec sleep 60\n").unwrap();
            std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            let note_of = |model: &str| {
                let (tx, rx) = std::sync::mpsc::channel();
                let mut s = Session::new(here.clone().into(), "opencode".into(), Default::default(), tx, rx);
                s.model = model.into();
                s.start(None);
                let msg = s.rx.recv_timeout(std::time::Duration::from_secs(40)).unwrap();
                s.take(msg);
                assert!(!s.home(), "{model}: {}", s.note);
                tagged(&s.pane(), "begun_on")
            };
            let (named, none) = (note_of("shop/one"), note_of(""));
            let _ = tmux::run(&["kill-server"]);
            assert!(named.contains(r#""model":"shop/one""#), "{named}");
            assert_eq!(none, "");
        });
    }

    /// grok is started again for an effort, and named the model it is on: that one is kept only where the person chose it.
    #[test]
    fn an_effort_chosen_alone_for_grok_keeps_no_model() {
        apart("an_effort_chosen_alone_for_grok_keeps_no_model", || {
            use crate::session::{Msg, Session, Target};
            let here = std::env::var("HOME").unwrap();
            let bin = std::path::Path::new(&here).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let box_ = "Done.\n  ╭────────╮\n  │ ❯      │\n  ╰── Grok 4.7 ─╯\n  Shift+Tab:mode";
            std::fs::write(std::path::Path::new(&here).join("screen"), box_).unwrap();
            let program = bin.join("grok");
            std::fs::write(&program, format!("#!/bin/sh\ncase \"$*\" in *--reasoning-effort*) ;; *) exit 1;; esac\ncat '{here}/screen'\nexec sleep 60\n")).unwrap();
            std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            // the effort alone, for an agent that runs or for one that ended; what is kept of it then. `wakes`: chosen with the
            // words that wake it, and whether the effort alone was
            let kept_after = |id: &str, pane: String, wakes: Option<bool>| {
                let (tx, rx) = std::sync::mpsc::channel();
                let target = Target { pane, agent: "grok".into(), ..Default::default() };
                let mut s = Session::new(here.clone().into(), "grok".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
                let conv = Conversation { agent: "grok", id: id.into(), cwd: here.clone(), ..Default::default() };
                if let Some(alone) = wakes {
                    s.wakes_on = Some(("grok-4.7".into(), "high".into(), alone));
                    s.take_up(crate::session::head(conv, &[]), false);
                } else {
                    (s.conv, s.model) = (Some(conv), "grok-4.7".into());
                    s.switch_effort("grok-4.7", "high");
                }
                while let Ok(msg) = s.rx.recv_timeout(std::time::Duration::from_secs(40)) {
                    let up = matches!(msg, Msg::Started(_) | Msg::HandedOn(..));
                    s.take(msg);
                    if up { break; }
                }
                // (it came up, or nothing kept would prove nothing)
                assert_eq!((alive(&s.pane()), s.effort.as_str()), (true, "high"), "{id}: {}", s.note);
                crate::kept::values("chosen").into_iter().find(|(of, _)| of == id).map(|(_, said)| said)
            };
            let runs = |name: &str| shown(name, "grok", box_);
            let nobodys = [kept_after("g1", runs("one"), None), kept_after("g2", String::new(), None), kept_after("g5", String::new(), Some(true))];
            for id in ["g3", "g4", "g6"] { crate::switching::chosen(&runs(id), "grok", id, "grok-4.7", "low", false); }
            let chosen = [kept_after("g3", runs("three"), None), kept_after("g4", String::new(), None), kept_after("g6", String::new(), Some(true)), kept_after("g7", String::new(), Some(false))];
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(nobodys, [None, None, None]);
            for said in chosen {
                let said = said.unwrap_or_default();
                assert!(said.contains(r#""model":"grok-4.7""#) && said.contains(r#""effort":"high""#), "{said}");
            }
        });
    }

    /// A hand-over goes on with a person's message. A Stop pressed since they sent it holds that too, from wherever it came.
    #[test]
    fn a_stop_during_a_hand_over_holds_its_message() {
        use crate::session::{Msg, Session, Starting, Target};
        apart("a_stop_during_a_hand_over_holds_its_message", || {
            let here = std::env::var("HOME").unwrap();
            let told = format!("What came before.{}", crate::handoff::SAID);
            let hand_over = |name: &str, stop: &str| {
                let (old, new) = (shown(&format!("{name}-old"), "agy", AGY), resting(name, "").id);
                let (tx, rx) = std::sync::mpsc::channel();
                let target = Target { pane: old.clone(), agent: "agy".into(), ..Default::default() };
                let mut s = Session::new(here.clone().into(), "claude".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
                if stop == "before" { crate::acts::hold(&old); }
                std::thread::sleep(std::time::Duration::from_millis(20));
                s.hand_began = Some(crate::acts::now());
                s.handed = format!("{told}WORDS");
                s.starting = Some(Starting { agent: "claude".into(), model: String::new(), effort: String::new(), words: Some(s.handed.clone()), replaces: Some((old.clone(), String::new())), conv: None });
                if stop == "during" { crate::acts::hold(&old); }
                // (as `switching::hands` does, before anything is typed)
                tag(&old, "replaced_by", &new);
                crate::acts::carry_hold(&old, &new, s.hand_began.unwrap());
                s.started(Ok(new.clone()));
                let replaced = (alive(&old), s.pane() == new);
                if stop == "after" { crate::acts::hold(&old); }
                s.see(Default::default());
                if stop == "before" {
                    for _ in 0..100 {
                        if typed(name).contains("WORDS") { break; }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    return (replaced, typed(name).contains("WORDS"), false, String::new());
                }
                let msg = s.rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
                let back = matches!(&msg, Msg::SendFailed(_, why) if why == crate::acts::STOPPED_FIRST);
                s.take(msg);
                let held = crate::acts::held(&new) && back && s.first.is_none();
                // sent again by the person, it goes, with what came before
                s.say("AGAIN");
                (replaced, typed(name).contains("WORDS"), held, s.first.clone().unwrap_or_default())
            };
            let came = [("a", "before"), ("b", "during"), ("c", "after")].map(|(name, stop)| hand_over(name, stop));
            let _ = tmux::run(&["kill-server"]);
            // (nobody has said yet that the new one has it: the old one is there)
            let kept = ((true, true), false, true, format!("{told}AGAIN"));
            assert_eq!(came, [((true, true), true, false, String::new()), kept.clone(), kept]);
        });
    }

    /// From the browser: the new agent has the old one's place and is told once, or the old one is there as it was.
    #[test]
    fn a_hand_over_from_the_browser_tells_the_new_agent_once_or_leaves_the_old_one() {
        use crate::session::NotSwitched;
        use crate::switching::{self, At, HandedOver, Over};
        apart("a_hand_over_from_the_browser_tells_the_new_agent_once_or_leaves_the_old_one", || {
            let here = std::env::var("HOME").unwrap();
            let dir = std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap());
            let bin = std::path::Path::new(&here).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            // claude's box: a paste stands in it till Enter, and each message is written down as one line
            std::fs::write(dir.join("new.py"), r#"
import os, signal, tty
tty.setraw(0)
got, box, paste = b"", b"", False
def draw():
    rule = "─" * 40
    text = box.decode(errors="ignore").replace("\n", "\r\n  ")
    os.write(1, ("\x1b[2J\x1b[H⏺ Done.\r\n%s\r\n❯ %s\r\n%s\r\n  ⏸ manual mode on" % (rule, text, rule)).encode())
# (without this tmux doesn't say what is pasted, and each line of it is sent by itself)
os.write(1, b"\x1b[?2004h")
draw()
if os.path.exists("dies"): signal.alarm(2)
while True:
    more = os.read(0, 65536)
    if not more: break
    got += more
    while got:
        if got.startswith(b"\x1b[200~"): paste, got = True, got[6:]; continue
        if got.startswith(b"\x1b[201~"): paste, got = False, got[6:]; continue
        if got.startswith(b"\x03"):
            open("stops", "a").write("stop\n"); got = got[1:]; continue
        if got.startswith(b"\x1b") and len(got) < 6: break
        c, got = got[:1], got[1:]
        if c in b"\r\n" and paste: box += b"\n"
        elif c == b"\r":
            with open("told", "ab") as f: f.write(box.replace(b"\n", b" ") + b"\n")
            if os.path.exists("goes"): os._exit(1)
            if os.path.exists("late"): os.system("sleep 2")
            if not os.path.exists("mute"): os.system('tmux set-option -p -t "$TMUX_PANE" @mallee_state busy')
            box = b""
        else: box += c
    draw()
"#).unwrap();
            // (no recap is written here)
            let program = bin.join("claude");
            std::fs::write(&program, "#!/bin/sh\ncase \"$1\" in -p) [ -f \"$MALLEE_NO/slow\" ] && sleep 3; exit 1;; esac\necho \"$*\" >> \"$MALLEE_NO/argv\"\ncd \"$MALLEE_NO\"; [ -f dies ] && tmux set-option -p -t \"$TMUX_PANE\" remain-on-exit on; exec python3 new.py\n").unwrap();
            std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            let file = dir.join("x1.jsonl");
            std::fs::write(&file, format!("{}\n", serde_json::json!({"type": "user", "uuid": "u1", "sessionId": "x1", "cwd": here, "timestamp": "2026-12-23T08:00:00.000Z",
                "message": {"role": "user", "content": "Fix the cart"}}))).unwrap();
            let find: fn(&str, &str, &str) -> Option<Conversation> = |_, folder, id| Some(Conversation { agent: "claude", id: id.into(), cwd: folder.into(),
                file: std::path::PathBuf::from(std::env::var("MALLEE_NO").unwrap()).join("x1.jsonl"), ..Default::default() });
            let old = resting("old", "").id;
            tag(&old, "session", "x1");
            let over = Over { pane: old.clone(), pid: pid(&old).unwrap(), conv: "x1".into(), folder: here.clone(), project: String::new(), from: "claude".into(),
                was: ("one".into(), String::new()), agent: "claude".into(), model: "sonnet".into(), effort: String::new() };
            let read_all = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
            // at work it is refused, and nothing waits for that
            tag(&old, "state", "busy");
            let busy = (matches!(switching::hand_over_with("h1", &over, "Go on", find), Err(NotSwitched::Busy(_))), switching::read(&old).unwrap().is_none());
            tag(&old, "state", "done");
            // begun, and it can't be
            let lost = (matches!(switching::hand_over_with("h2", &over, "Go on", |_, _, _| None), Err(NotSwitched::Gone(_))), switching::read(&old).unwrap().map(|s| (s.at, s.id)));
            let untouched = (alive(&old), read_all("argv"), read_all("told"));
            // up, and it ends while the recap is written
            for name in ["slow", "dies"] { std::fs::write(dir.join(name), "").unwrap(); }
            let ended = switching::hand_over_with("h5", &over, "Go on", find);
            let ended = (matches!(&ended, Err(NotSwitched::Failed(why)) if why == "claude ended as it started. Nothing was sent."), alive(&old), read_all("argv").lines().count(), read_all("told"), by_label(switching::MADE_FOR).unwrap().iter().any(|(p, _)| alive(p)));
            for name in ["dies", "argv"] { std::fs::remove_file(dir.join(name)).unwrap(); }
            // stopped while the recap is written: the words come back, the old one is there and the new one closed
            let other = resting("other", "").id;
            tag(&other, "session", "x1");
            let stopped = std::thread::scope(|t| {
                let goes = t.spawn(|| switching::hand_over_with("h6", &Over { pane: other.clone(), pid: pid(&other).unwrap(), ..over.clone() }, "Go on", find));
                for _ in 0..200 { if !read_all("argv").is_empty() { break; } std::thread::sleep(std::time::Duration::from_millis(50)); }
                crate::acts::hold(&other);
                goes.join().unwrap()
            });
            let stopped = (matches!(&stopped, Err(NotSwitched::Failed(why)) if why.contains(crate::acts::STOPPED_FIRST)), read_all("told"),
                alive(&other), switching::read(&other).unwrap().is_none(), by_label(switching::MADE_FOR).unwrap().iter().any(|(p, _)| alive(p)));
            for name in ["slow", "argv"] { std::fs::remove_file(dir.join(name)).unwrap(); }
            // told, and it never says so: no clock closes the old one, both stand, and a person chooses
            let quiet = resting("quiet", "").id;
            tag(&quiet, "session", "x1");
            std::fs::write(dir.join("mute"), "").unwrap();
            let unsure = switching::hand_over_with("h10", &Over { pane: quiet.clone(), pid: pid(&quiet).unwrap(), ..over.clone() }, "Go on", find);
            let both = switching::choice(&quiet).unwrap().map(|(_, sides)| sides.map(|s| (alive(&s.pane), s.untold)));
            assert!(by_label("moving").unwrap().is_empty() && crate::kept::values("moves").is_empty());
            let unsure = (matches!(&unsure, Ok(HandedOver { unsaid: Some((_, why, false)), .. }) if why.contains("claude stays too")), both, read_all("told").lines().count());
            for name in ["mute", "argv", "told"] { std::fs::remove_file(dir.join(name)).unwrap(); }
            // told, and it ends: the old one is alone again, and whoever sent the words hears that they may have gone
            let alone = resting("alone", "").id;
            tag(&alone, "session", "x1");
            std::fs::write(dir.join("goes"), "").unwrap();
            let gone = switching::hand_over_with("h11", &Over { pane: alone.clone(), pid: pid(&alone).unwrap(), ..over.clone() }, "Go on", find);
            let gone = (matches!(&gone, Err(NotSwitched::Maybe(why)) if crate::sub::maybe_sent(why)), read_all("told").lines().count(), alive(&alone),
                tagged(&alone, "replaced_by"), switching::choice(&alone).unwrap().is_none(), switching::read(&alone).unwrap().map(|s| s.at));
            for name in ["goes", "argv", "told"] { std::fs::remove_file(dir.join(name)).unwrap(); }
            // stopped after the words went and before it says anything: its turn ends as it begins
            let late = resting("late-old", "").id;
            tag(&late, "session", "x1");
            std::fs::write(dir.join("late"), "").unwrap();
            let cut_short = std::thread::scope(|t| {
                let goes = t.spawn(|| switching::hand_over_with("h12", &Over { pane: late.clone(), pid: pid(&late).unwrap(), ..over.clone() }, "Go on", find));
                for _ in 0..200 { if !read_all("told").is_empty() { break; } std::thread::sleep(std::time::Duration::from_millis(50)); }
                std::thread::sleep(std::time::Duration::from_millis(500));
                crate::acts::hold(&late);
                goes.join().unwrap()
            });
            let cut_short = (cut_short.map(|new| tagged(&new.pane, "state")), read_all("told").lines().count(), read_all("stops"));
            for name in ["late", "argv", "told", "stops"] { let _ = std::fs::remove_file(dir.join(name)); }
            // a helper: the new one is hidden until it has the old one's name and lead
            let helper = resting("helper", "").id;
            for (k, v) in [("session", "x1"), ("name", "tests"), ("parent", other.as_str())] { tag(&helper, k, v); }
            let helped = switching::hand_over_with("h13", &Over { pane: helper.clone(), pid: pid(&helper).unwrap(), ..over.clone() }, "Go on", find);
            let helped = (helped.map(|new| (new.unsaid.is_none(), tagged(&new.pane, "name"), tagged(&new.pane, "parent") == other)), alive(&helper), read_all("told").lines().count());
            for name in ["argv", "told"] { let _ = std::fs::remove_file(dir.join(name)); }
            // A bulk handoff waits for the helper to rest and sends the context exactly once.
            let busy_helper = shown("bulk", "agy", AGY);
            for (k, v) in [("conv", "x1"), ("name", "bulk"), ("parent", other.as_str()), ("state", "busy")] { tag(&busy_helper, k, v); }
            let p = all_panes().into_iter().find(|p| p.id == busy_helper).unwrap();
            assert_eq!(crate::sub::switch_model(&p, "claude", "sonnet", false).0, "after this turn");
            tag(&busy_helper, "state", "done");
            switching::carry_with(&busy_helper, find).unwrap();
            assert!(!alive(&busy_helper), "{:?}", switching::read(&busy_helper));
            assert_eq!(read_all("told").lines().count(), 1);
            assert!(read_all("told").contains("Continue the assigned task"));
            for name in ["argv", "told"] { let _ = std::fs::remove_file(dir.join(name)); }
            // mallee ended in the middle, then the old agent does: the new one has the place, and what waits is held
            let (left, half) = (shown("left", "agy", AGY), resting("half", "").id);
            tag(&left, "conv", "x1");
            switching::write(&left, Some(&switching::Switch { id: "h7".into(), pid: pid(&left).unwrap(), conv: "x1".into(), model: "sonnet".into(), effort: String::new(), was: Default::default(),
                at: At::Going, why: None, put_away: false, fresh: false, browser: true, agent: "claude".into() })).unwrap();
            tag(&half, switching::MADE_FOR, "h7");
            let untold = switching::choice(&left).unwrap().map(|(_, sides)| sides.map(|s| s.untold));
            tmux::run(&["set-option", "-p", "-t", &left, "remain-on-exit", "on"]).unwrap();
            let _ = std::process::Command::new("kill").args(["-9", &pid(&left).unwrap().to_string()]).status();
            for _ in 0..100 { if !alive(&left) { break; } std::thread::sleep(std::time::Duration::from_millis(50)); }
            switching::carry_with(&left, find).unwrap();
            let cut = (untold, crate::acts::held(&half), tagged(&half, "handed"), tagged(&half, "model"), tagged(&half, "conv"));
            untag(&half, "handed");
            for p in by_label("handed").unwrap() { untag(&p.0, "handed"); }
            let said = switching::hand_over_with("h3", &over, "Go on with the search", find);
            for _ in 0..100 { if !read_all("told").is_empty() { break; } std::thread::sleep(std::time::Duration::from_millis(50)); }
            let new = by_label("handed").unwrap();
            let (argv, told) = (read_all("argv"), read_all("told"));
            let labels = new.first().map(|(p, by)| (by.clone(), tagged(p, "model"), tagged(p, switching::MADE_FOR), tagged(p, "follower"), alive(p)));
            // Its first turn is saved after the old agent ended. A different conversation can't claim the move.
            let handed = said.as_ref().unwrap();
            let mut p = all_panes().into_iter().find(|p| p.id == handed.pane).unwrap();
            assert!(!p.moving.is_empty());
            let file = dir.join("x2.jsonl");
            std::fs::write(&file, format!("{}\n", serde_json::json!({"type": "user", "uuid": "u2", "sessionId": "x2", "cwd": here,
                "message": {"role": "user", "content": handed.words}}))).unwrap();
            let next = Conversation { agent: "claude", id: "x2".into(), file, cwd: here.clone(), ..Default::default() };
            p.conv = "elsewhere".into();
            switching::named_move(&p, &next);
            p.conv = next.id.clone();
            p.pid += 1;
            switching::named_move(&p, &next);
            assert!(crate::kept::values("moves").is_empty());
            p.pid -= 1;
            switching::named_move(&p, &next);
            assert_eq!(crate::kept::values("moves"), [("claude:x2".into(), "claude:x1".into())]);
            assert!(tagged(&p.id, "moving").is_empty());
            let again = matches!(switching::hand_over_with("h4", &over, "Go on", find), Err(NotSwitched::Gone(_)));
            let closed = !alive(&old);
            // at rest: nobody is replaced, and never beside one who wakes it in that moment
            shown("stays", "agy", AGY);
            for p in all_panes().iter().filter(|p| p.agent == "claude") { close(&p.id); }
            for name in ["argv", "told"] { std::fs::remove_file(dir.join(name)).unwrap(); }
            let rests = Over { pane: String::new(), pid: 0, ..over.clone() };
            let wakes = crate::open::held(&crate::config_file("phone-resumes"), "claude:x1").unwrap();
            let beside = (matches!(switching::hand_over_with("h8", &rests, "Go on", find), Err(NotSwitched::Busy(_))), read_all("argv"));
            drop(wakes);
            let rested = switching::hand_over_with("h9", &rests, "Go on from rest", find);
            for _ in 0..100 { if !read_all("told").is_empty() { break; } std::thread::sleep(std::time::Duration::from_millis(50)); }
            let there: Vec<_> = all_panes().into_iter().filter(|p| p.agent == "claude" && p.alive != Some(false)).map(|p| (tagged(&p.id, "model"), tagged(&p.id, "handed"), tagged(&p.id, "follower"))).collect();
            let rest = (read_all("argv").lines().count(), read_all("told").trim_end().ends_with("Go on from rest"));
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(beside, (true, String::new()));
            assert!(matches!(&rested, Ok(HandedOver { unsaid: None, .. })), "why: {:?}\n{rested:?}", rested.as_ref().ok().and_then(|r| r.unsaid.as_ref()).map(|(_, why, sure)| (why, sure)));
            assert_eq!((there, rest), (vec![("sonnet".to_string(), String::new(), String::new())], (1, true)));
            assert_eq!(busy, (true, true));
            assert_eq!(lost, (true, Some((At::Failed, "h2".to_string()))));
            assert_eq!(untouched, (true, String::new(), String::new()));
            assert_eq!(ended, (true, true, 1, String::new(), false), "it ended meanwhile");
            assert_eq!(stopped, (true, String::new(), true, true, false));
            assert_eq!(unsure, (true, Some([(true, false), (true, false)]), 1));
            assert_eq!(gone, (true, 1, true, String::new(), true, Some(At::Failed)));
            assert!(matches!(&cut_short, (Ok(state), 1, keys) if state == "done" && keys == "stop\n"), "{cut_short:?}");
            assert!(matches!(&helped, (Ok((true, name, true)), false, 1) if name == "tests"), "{helped:?}");
            assert_eq!(cut, (Some([false, true]), true, "browser".to_string(), "sonnet".to_string(), String::new()));
            assert!(matches!(&said, Ok(HandedOver { thread, unsaid: None, .. }) if thread.starts_with("pane:")), "{said:?}");
            assert_eq!((argv.lines().count(), told.lines().count()), (1, 1), "{argv} {told}");
            assert!(argv.contains("--model sonnet") && told.contains("/handoffs/") && told.trim_end().ends_with("Go on with the search"), "{argv} {told}");
            assert_eq!(labels, Some(("browser".into(), "sonnet".into(), String::new(), String::new(), true)));
            assert!(closed && again);
        });
    }

    #[test]
    fn one_that_the_person_just_ended_did_not_fail() {
        // (in a home of its own: it writes)
        apart("one_that_the_person_just_ended_did_not_fail", || {
            let gone = Pane { id: "%99999993".into(), pid: 99_999_993, agent: "claude".into(), alive: Some(false), ..Default::default() };
            assert_eq!(crate::sub::state(&gone), crate::sub::State::Failed);
            person_ends(&gone);
            assert_eq!(crate::sub::state(&gone), crate::sub::State::Idle);
            // another process there, and one much later in the same shell
            assert_eq!(crate::sub::state(&Pane { pid: 99_999_994, ..gone.clone() }), crate::sub::State::Failed);
            let file = crate::config_file("locks").join(format!("ended-by-person-{}", crate::hex(gone.id.as_bytes())));
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(61)).unwrap();
            assert_eq!(crate::sub::state(&gone), crate::sub::State::Failed);
            std::fs::remove_file(file).unwrap();
        });
    }

    /// In a shell of the person's the agent ends alone: what runs beside it goes on, and nothing is typed there any more.
    #[test]
    fn an_agent_of_a_persons_own_shell_ends_alone() {
        apart("an_agent_of_a_persons_own_shell_ends_alone", || {
            let here = std::env::var("HOME").unwrap();
            let wait = |what: &str, is: &dyn Fn() -> bool| {
                for _ in 0..250 { if is() { return; } std::thread::sleep(std::time::Duration::from_millis(20)); }
                panic!("{what}");
            };
            let begins = |name: &str, agent: &str| {
                let pane = tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-s", name, "-c", &here, "bash", "--norc", "-i"]).unwrap().trim().to_string();
                let types = |line: &str| { tmux::run(&["send-keys", "-t", &pane, "-l", line]).unwrap(); tmux::run(&["send-keys", "-t", &pane, "Enter"]).unwrap(); };
                let shell = pid(&pane).unwrap();
                types(&format!("sleep 601 & echo $! > {name}.beside"));
                types(agent);
                let group = || crate::terminal_link::foreground(shell).filter(|g| *g != shell);
                let runs = |g: u32| std::process::Command::new("ps").args(["-o", "args=", "-p", &g.to_string()]).output().is_ok_and(|o| o.stdout.starts_with(b"claude "));
                wait("the agent never began", &|| group().is_some_and(runs));
                for (k, v) in [("adopted", format!("group:{}", group().unwrap())), ("agent", "claude".into()), ("space", "s".into())] { tag(&pane, k, &v); }
                pane
            };
            let is = |pane: &str| all_panes().into_iter().find(|p| p.id == pane);
            let lives = |pid: &str| std::process::Command::new("kill").args(["-0", pid]).status().unwrap().success();
            let work = begins("work", "(exec -a claude sleep 602)");
            let p = is(&work).unwrap();
            assert!(p.own_shell() && matches!(crate::sub::closable_now(&work, None), Err(crate::session::NotSwitched::Unsupported(_))));
            close(&work);
            assert!(there(&work), "a pane mallee didn't open was closed");
            crate::sub::end_agent(&p).unwrap();
            let beside = std::fs::read_to_string(std::path::Path::new(&here).join("work.beside")).unwrap();
            assert!(there(&work) && pid(&work) == Some(p.pid) && lives(beside.trim()), "the shell or what ran beside the agent is gone");
            assert!(is(&work).is_none() && tagged(&work, "agent").is_empty() && !alive(&work), "it still counts as an agent's");
            // one that doesn't end when it is asked to stays as it was, and that is said
            let hard = begins("hard", "(trap '' TERM; exec -a claude sleep 603)");
            assert!(crate::sub::end_agent(&is(&hard).unwrap()).unwrap_err().contains("still runs"));
            assert!(is(&hard).is_some() && alive(&hard));
            // another one is in front than the one that was taken in: neither ends
            tag(&hard, "adopted", &format!("group:{}", beside.trim()));
            assert!(crate::sub::end_agent(&is(&hard).unwrap()).unwrap_err().contains("your own shell"));
            // what was taken in is gone (codex never says so): only the labels go
            tag(&hard, "adopted", "group:999999999");
            tag(&hard, "agent", "codex");
            crate::sub::end_agent(&is(&hard).unwrap()).unwrap();
            assert!(there(&hard) && is(&hard).is_none());
        });
    }

    /// The browser hands a thread over that a terminal has in hand: that one goes along, and never wakes the old agent beside it.
    #[test]
    fn a_terminal_goes_along_with_a_hand_over_made_elsewhere() {
        use crate::session::{Msg, Session, Target};
        apart("a_terminal_goes_along_with_a_hand_over_made_elsewhere", || {
            let here = std::env::var("HOME").unwrap();
            let (old, new) = (shown("old", "agy", AGY), resting("new", "").id);
            tag(&old, "conv", "x1");
            let conv = || Conversation { agent: "agy", id: "x1".into(), cwd: here.clone(), ..Default::default() };
            let shows = || {
                let (tx, rx) = std::sync::mpsc::channel();
                let target = Target { pane: old.clone(), agent: "agy".into(), conversation: "x1".into(), ..Default::default() };
                let mut s = Session::new(here.clone().into(), "agy".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
                s.conv = Some(conv());
                s.live.insert(1, Box::new(crate::types::Turn { n: 1, kind: "asked".into(), text: "Fix the cart".into(), ..Default::default() }));
                s
            };
            let (mut window, mut late) = (shows(), shows());
            window.queue.push("later".to_string().into());
            window.hand("codex", None, None);
            window.watch(false);
            let before = crate::switching::follows(&old, "x1");
            tag(&new, "handed", "browser");
            crate::sub::replace(&here, &old, &new, "", None, 0).unwrap();
            let after = [crate::switching::follows(&old, "x1"), crate::switching::follows(&old, "x2")];
            let mut ended = false;
            window.live_from = Some(crate::session::now());
            for _ in 0..100 {
                if window.pane() == new { break; }
                if let Ok(msg) = window.rx.recv_timeout(std::time::Duration::from_millis(200)) { ended |= matches!(msg, Msg::Ended(..)); window.take(msg); }
            }
            let goes = (window.pane() == new, ended, window.agent.clone(), window.target().agent, window.hand_next.is_none(), window.queue.len(), window.live_from, window.note.clone());
            let marks: Vec<_> = window.before.iter().map(|t| (t.kind.clone(), t.from.clone(), t.to.clone())).collect();
            // another one has it in hand: said as it is, and the next message starts nobody
            tag(&new, "follower", &std::os::unix::process::parent_id().to_string());
            late.replaced = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(10));
            late.goes_on_in(new.clone());
            let told = late.rx.try_recv().unwrap();
            late.take(told);
            late.say("And the search");
            let refused = matches!(late.rx.try_recv(), Ok(Msg::SendFailed(_, why)) if why.contains("Nothing was sent"));
            let mut late = (refused, late.home(), late.starting.is_none());
            // one started again on the same conversation is no such case: it is found as ever, whoever has it
            let said = tagged(&new, "replaced");
            untag(&new, "replaced");
            let one = shown("one", "agy", AGY);
            for (k, v) in [("conv", "x1"), ("replaced", said.as_str()), ("follower", tagged(&new, "follower").as_str())] { tag(&one, k, v); }
            let mut again = shows();
            again.replaced = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(10));
            again.goes_on_in(one);
            let told = again.rx.try_recv().unwrap();
            again.take(told);
            again.say("And the search");
            late.0 &= matches!(again.rx.try_recv(), Ok(Msg::SendFailed(_, why)) if why.contains("already has a chat open"));
            late.2 &= again.starting.is_none();
            let _ = tmux::run(&["kill-server"]);
            assert_eq!((before, after), (None, [Some(new), None]));
            assert_eq!(goes, (true, false, "claude".into(), "claude".into(), true, 1, None, "claude took over from agy, in the browser · codex is no longer picked".into()), "and nothing of the new thread is hidden as old");
            let turn = |kind: &str, from: &str, to: &str| (kind.to_string(), from.to_string(), to.to_string());
            assert_eq!(marks, [turn("asked", "", ""), turn("switch", "agy", "claude")]);
            assert_eq!(late, (true, true, true));
        });
    }

    /// Its program ended, its pane still says that a switch goes on: the new agent may stand hidden, and only this leads to it.
    #[test]
    fn an_ended_agent_is_not_handed_over_in_the_middle_of_its_switch() {
        use crate::session::{Msg, Session, Target};
        use crate::switching::{self, At, Switch};
        apart("an_ended_agent_is_not_handed_over_in_the_middle_of_its_switch", || {
            let here = std::env::var("HOME").unwrap();
            let old = shown("old", "agy", AGY);
            tag(&old, "conv", "x1");
            tmux::run(&["set-option", "-p", "-t", &old, "remain-on-exit", "on"]).unwrap();
            let gone = pid(&old).unwrap();
            switching::write(&old, Some(&Switch { id: "s1".into(), pid: gone, conv: "x1".into(), model: "two".into(), effort: String::new(), was: Default::default(),
                at: At::Going, why: None, put_away: false, fresh: false, browser: false, agent: String::new() })).unwrap();
            std::process::Command::new("kill").args(["-KILL", &gone.to_string()]).status().unwrap();
            for _ in 0..250 { if !alive(&old) { break; } std::thread::sleep(std::time::Duration::from_millis(20)); }
            let ended = (alive(&old), there(&old));
            let (tx, rx) = std::sync::mpsc::channel();
            let target = Target { pane: old.clone(), agent: "agy".into(), conversation: "x1".into(), ..Default::default() };
            let mut s = Session::new(here.clone().into(), "agy".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
            s.conv = Some(Conversation { agent: "agy", id: "x1".into(), cwd: here.clone(), ..Default::default() });
            s.live.insert(1, Box::new(crate::types::Turn { n: 1, kind: "asked".into(), text: "Fix the cart".into(), ..Default::default() }));
            s.hand("codex", None, None);
            s.say("Go on");
            let said: Vec<_> = s.rx.try_iter().filter_map(|m| if let Msg::SendFailed(_, why) = m { Some(why) } else { None }).collect();
            let after = (s.starting.is_none(), s.hand_next.is_some(), there(&old), switching::read(&old).unwrap().map(|s| (s.id, s.at)));
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(ended, (false, true));
            assert_eq!(said, [switching::GOING]);
            assert_eq!(after, (true, true, true, Some(("s1".into(), At::Going))));
        });
    }

    /// The mallee that switched a helper was killed meanwhile: the new agent is in the list, though in nobody's place.
    #[test]
    fn an_agent_left_in_the_middle_of_a_switch_is_listed() {
        apart("an_agent_left_in_the_middle_of_a_switch_is_listed", || {
            let mut dead = std::process::Command::new("true").spawn().unwrap();
            let gone = dead.id().to_string();
            dead.wait().unwrap();
            let new = shown("new", "agy", AGY);
            let listed = || all_panes().into_iter().find(|p| p.id == new);
            let is = |follower: &str, starting: i64| {
                for (k, v) in [("parent", SWITCHING), ("name", "tests"), ("worktree", "/shop.tests")] { tag(&new, k, v); }
                untag(&new, "since");
                tag(&new, "follower", follower);
                if starting == 0 { untag(&new, "starting"); } else { tag(&new, "starting", &(crate::session::now() - starting).to_string()); }
                listed().map(|p| (p.parent, p.name, p.since))
            };
            let (me, other) = (std::process::id().to_string(), std::os::unix::process::parent_id().to_string());
            // (up only by its box, however long it takes: one that shows none is marked, and typed nothing)
            let up = |pane: &str| crate::session::comes_up(pane, "agy", std::time::Duration::from_secs(3)).is_ok();
            let stuck = shown("stuck", "agy", "Loading");
            let ups = [up(&new), up(&stuck)];
            let marked = [&new, &stuck].map(|pane| tagged(pane, BOXLESS));
            let hidden = [is(&me, 60), is(&other, 60), is("", 1), is("", 0)];
            // (one takes another's place just now)
            let names = crate::sub::names::lock().unwrap();
            let replacing = is(&gone, 0);
            drop(names);
            let found = [is(&gone, 1), is(&gone, 0), is("", 60)];
            // and it stays, whoever has it from then on
            let claimed = claim(&new, None);
            let stays = listed().map(|p| (p.left_over(), p.name.clone(), p.since, p.follower == me));
            let says = (listed().map(|p| (p.task, p.worktree)), crate::acts::held(&new));
            let target = crate::session::Target { pane: new.clone(), agent: "agy".into(), observing: Some((pid(&new).unwrap(), String::new())), opened: listed().map(std::sync::Arc::new), ..Default::default() };
            let takes = target.check_input();
            let _ = tmux::run(&["kill-server"]);
            assert_eq!((ups, marked), ([true, false], [String::new(), "1".to_string()]));
            assert_eq!((hidden, replacing), ([None, None, None, None], None));
            assert_eq!((claimed, stays, takes), (Ok(true), Some((true, String::new(), Some(0), true)), Ok(())));
            assert_eq!(says, (Some(("agy, from a switch that was cut off".into(), String::new())), true));
            assert_eq!(found, [(); 3].map(|()| Some((String::new(), String::new(), Some(0)))));
        });
    }

    /// The new agent takes up to 30 s to come up, and the old one can be spoken to meanwhile.
    #[test]
    fn an_agent_that_went_to_work_during_its_switch_is_kept() {
        apart("an_agent_that_went_to_work_during_its_switch_is_kept", || {
            let here = std::env::var("HOME").unwrap();
            let pane = |name: &str| shown(name, "agy", AGY);
            let old = pane("old");
            tag(&old, "conv", "x1");
            let conv = Conversation { agent: "agy", id: "x1".into(), cwd: here.clone(), ..Default::default() };
            let (tx, rx) = std::sync::mpsc::channel();
            let target = crate::session::Target { pane: old.clone(), agent: "agy".into(), ..Default::default() };
            let mut s = crate::session::Session::new(here.clone().into(), "agy".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, rx);
            s.model = "one".into();
            let mut switch = |name: &str| {
                let new = pane(name);
                s.starting = Some(crate::session::Starting { agent: "agy".into(), model: "two".into(), effort: String::new(), words: None, replaces: Some((old.clone(), String::new())), conv: Some(conv.clone()) });
                s.started(Ok(new.clone()));
                (alive(&old), alive(&new), s.model.clone(), s.note.clone(), crate::acts::held(&new))
            };
            tag(&old, "state", "busy");
            let working = switch("first");
            tag(&old, "state", "done");
            tag(&old, "conv", "x2");
            let elsewhere = switch("second");
            tag(&old, "conv", "x1");
            crate::acts::hold(&old);
            let stopped = switch("third");
            // pressed as the old one was closed, or right before, after it was looked for: it holds for the new one
            let new = all_panes().into_iter().find(|p| tagged(&p.id, "replaced").starts_with(&format!("{old} "))).unwrap().id;
            let late = [false, true].map(|there| {
                // (a message of the very millisecond of a Stop is held by it, and tmux answers that fast)
                std::thread::sleep(std::time::Duration::from_millis(5));
                crate::acts::goes_on(&new, crate::acts::now());
                let pressed = if there { let pane = pane("late"); tag(&pane, "replaced_by", &new); pane } else { old.clone() };
                let before = crate::acts::why_held(&new);
                crate::acts::hold(&pressed);
                (before, crate::acts::held(&new))
            });
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(working, (true, false, "one".into(), "Not switched: The agent is at work.".into(), false));
            assert_eq!(elsewhere, (true, false, "one".into(), "Not switched: the agent is in another thread now.".into(), false));
            assert_eq!(stopped, (false, true, "two".into(), "agy is on two".into(), true), "a Stop holds for the new one too");
            assert_eq!(late, [(None, true), (None, true)]);
        });
    }

    /// Two begun in one folder from a browser, a phone or the desktop: whoever follows one labels it with what its own
    /// process has open, so that the list and every door know it.
    #[test]
    fn an_agent_that_is_only_watched_is_labelled_with_its_own_conversation() {
        apart("an_agent_that_is_only_watched_is_labelled_with_its_own_conversation", || {
            let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
            let agy = home.join(".gemini/antigravity-cli");
            std::fs::create_dir_all(agy.join("presence")).unwrap();
            let panes = ["a1", "a2"].map(|id| {
                let logs = agy.join("brain").join(id).join(".system_generated/logs");
                std::fs::create_dir_all(&logs).unwrap();
                std::fs::write(logs.join("transcript_full.jsonl"), "").unwrap();
                let lock = agy.join("presence").join(format!("{id}.lock"));
                std::fs::write(&lock, "").unwrap();
                let pane = tmux::run(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", id, &format!("exec sleep 60 < '{}'", lock.display())]).unwrap().trim().to_string();
                tag(&pane, "agent", "agy");
                pane
            });
            // (the shell of each becomes its program)
            std::thread::sleep(std::time::Duration::from_millis(500));
            let labels = panes.each_ref().map(|pane| {
                let t = crate::session::Target { pane: pane.clone(), agent: "agy".into(), observing: Some((pid(pane).unwrap(), String::new())), ..Default::default() };
                crate::session::look(&t, "/shop", &mut Default::default(), &std::sync::mpsc::channel().0);
                tagged(pane, "conv")
            });
            // the first goes on to another by /clear, watched all the while
            let script = home.join("moves.sh");
            let lock = |id: &str| agy.join("presence").join(format!("{id}.lock")).display().to_string();
            std::fs::write(lock("a3"), "").unwrap();
            std::fs::write(&script, format!("exec 3< '{}'\nuntil [ -e '{}/go' ]; do sleep .05; done\nexec 3< '{}'\nsleep 60\n", lock("a1"), home.display(), lock("a3"))).unwrap();
            let moves = tmux::run(&["new-session", "-d", "-P", "-F", "#{pane_id}", "-s", "moves", &format!("exec sh '{}'", script.display())]).unwrap().trim().to_string();
            for (k, v) in [("agent", "agy"), ("conv", "a1")] { tag(&moves, k, v); }
            std::thread::sleep(std::time::Duration::from_millis(500));
            let watched = crate::session::Target { pane: moves.clone(), agent: "agy".into(), observing: Some((pid(&moves).unwrap(), "a1".into())), conversation: "a1".into(), ..Default::default() };
            let (tx, _rx) = std::sync::mpsc::channel();
            // (it ends with this process, which runs this test alone)
            std::thread::spawn(move || crate::session::poll(std::sync::Arc::new(std::sync::Mutex::new(watched)), "/shop".into(), tx));
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let before = tagged(&moves, "conv");
            std::fs::write(home.join("go"), "").unwrap();
            let moved = (0..100).any(|_| { std::thread::sleep(std::time::Duration::from_millis(100)); tagged(&moves, "conv") == "a3" });
            let _ = tmux::run(&["kill-server"]);
            assert_eq!(labels, ["a1", "a2"]);
            assert!(before == "a1" && moved, "{before} {moved}");
        });
    }

    #[test]
    fn a_mode_is_read_once_a_slow_screen_has_changed() {
        let some = |m: &str| Some(m.to_string());
        let mut screen = vec![some("plan"), None, some("auto"), some("auto")];
        assert_eq!(moved(&some("auto"), || screen.pop().unwrap(), || ()), some("plan"));
        assert_eq!(moved(&some("auto"), || some("auto"), || ()), some("auto"), "it never changed");
    }

    #[test]
    fn agents_run_in_tmux_unless_another_is_said() {
        assert_eq!(pick(None), Mux::Tmux);
        assert_eq!(pick(Some(Mux::Hc)), Mux::Hc);
    }

    #[test]
    fn a_subs_id_names_its_terminal() {
        assert_eq!([pane_of("s23"), pane_of("%23"), pane_of("st5f"), pane_of("t5f"), pane_of("sshop:claude-k1")], ["%23", "%23", "t5f", "t5f", "shop:claude-k1"]);
    }

    #[test]
    fn codex_cannot_start_in_a_mux_pane() {
        assert!(open(".", ".", "codex", &["codex".into()], Who::now()).unwrap_err().contains("app-server"));
    }

    #[test]
    fn say_to_locked_and_say_elsewhere_refuse_slash_model_never() {
        if std::env::var_os("MALLEE_MUX_SLASH_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let cfg = home.path().join("mallee");
            std::fs::create_dir_all(&cfg).unwrap();
            std::fs::write(cfg.join("models.toml"), "\"*:*fable*\" = \"never\"\n").unwrap();
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "mux::tests::say_to_locked_and_say_elsewhere_refuse_slash_model_never", "--nocapture"])
                .env("MALLEE_MUX_SLASH_TEST", "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path())
                .output()
                .unwrap();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        let pane = Pane { id: "%999".into(), agent: "claude".into(), ..Default::default() };
        assert!(matches!(say_to_locked(&pane, "/model fable", None, Who::now()), Err(e) if e.contains("never")));
        assert!(matches!(say_elsewhere(&pane.id, &pane.agent, Some(&pane), "/model fable", None, Who::now()), Err(e) if e.contains("never")));
    }
}

#[cfg(test)]
mod wired_asked_for {
    use super::*;

    #[test]
    fn a_thread_with_no_terminal_that_another_wants_is_heard_of() {
        let (id, dir) = wired::fresh().unwrap();
        wired::open(&id, &[]).unwrap();
        tag(&id, "follower", &std::process::id().to_string());
        assert!(!asked_for().contains(&id));
        tag(&id, WANTED, PLEASE);
        assert!(asked_for().contains(&id));
        wired::close(&id);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod moved {
    use super::*;

    #[test]
    fn a_reused_number_is_not_the_thread_that_moved() {
        let said = "%5 100 7 1000";
        // the same number, the same program, the same server
        assert!(took(said, "%5", Some("100 7 1000")));
        // the number used again: by another program, by a server that started since, or one nothing is known of
        assert!([Some("200 7 1000"), Some("100 8 2000"), None].iter().all(|was| !took(said, "%5", *was)));
        assert!(!took(said, "%6", Some("100 7 1000")) && !took("%5", "%5", Some("100 7 1000")));
        // said on one row, or a pane of tmux's never gives it back whole
        assert!(!taking("w-abc123", 1).contains('\n') && took(&taking("w-abc123", 1), "w-abc123", Some("w")));
    }

    #[test]
    fn words_for_a_thread_that_moved_reach_the_one_that_took_its_place() {
        let (old, gone) = wired::fresh().unwrap();
        let (new, dir) = wired::fresh().unwrap();
        std::fs::write(dir.join("out.jsonl"), "").unwrap();
        std::fs::write(dir.join("in.jsonl"), "").unwrap();
        let held = std::fs::File::create(dir.join("held")).unwrap();
        held.lock().unwrap();
        wired::open(&new, &[("mallee_agent", "claude"), ("mallee_name", "till"), ("mallee_stream", &dir.to_string_lossy()), ("mallee_took", &taking(&old, 1))]).unwrap();
        let owner = Pane { id: old.clone(), agent: "claude".into(), name: "till".into(), ..Default::default() };
        say_to(&owner, "count the apples", Who::Person(crate::acts::now())).unwrap();
        assert!(std::fs::read_to_string(dir.join("in.jsonl")).unwrap().contains("count the apples"));
        // closing it ends its process first, and takes its labels a moment later: already the other has its place
        wired::open(&old, &[("mallee_agent", "claude")]).unwrap();
        assert_eq!(successor(&old, Some("w")).as_deref(), Some(new.as_str()));
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(gone).unwrap();
    }
}
