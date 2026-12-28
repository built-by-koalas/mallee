//! A phone's new thread: where one can start, on this machine and those it reaches, and starting it once.
//! What the phone names is matched against what the host itself listed; only the host's own paths are used.
use crate::{
    Msg, agents::AgentInfo, delivery, home::{Home, News, Reach, checkout_name}, mux, serve::{self, Refusal}, session::Session, sub,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// This host's own `places` asked of another machine.
pub(crate) const PLACES: &str = "places";

/// Threads being started or taken up: they outlive the phone's connection, which ends this process.
#[derive(Default)]
pub(crate) struct Work(Vec<thread::JoinHandle<()>>);

impl Work {
    pub fn go(&mut self, work: impl FnOnce() + Send + 'static) {
        self.0.retain(|w| !w.is_finished());
        self.0.push(thread::spawn(work));
    }
}

impl Drop for Work {
    fn drop(&mut self) { for w in self.0.drain(..) { let _ = w.join(); } }
}

/// The words a phone says, as they can be typed.
pub(crate) fn words(p: &Value) -> Result<String, Refusal> {
    let words = p["text"].as_str().filter(|t| !t.trim().is_empty()).ok_or("say: no text")?;
    if words.chars().any(|c| c.is_control() && c != '\n' && c != '\t') { return Err("Remove control characters from the message.".into()); }
    Ok(words.to_owned())
}

/// Where a thread starts: the host's own path, or a new worktree of the project there.
#[derive(Debug, PartialEq)]
enum Place { Koala, Folder(String), New { root: String, branch: Option<String>, guard: Option<Guard> } }

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Seen { branch: String, tip: String }

#[derive(Debug, PartialEq)]
pub(crate) enum Guard { Base(Seen), Existing(Seen) }

impl Guard {
    /// Only an attached branch in the project's visible checkouts, or a base
    /// reported by the stack itself. Never resolve revision syntax from a client.
    pub(crate) fn check(&self, root: &str, repo: &mallee_branches::Repo) -> Result<mallee_branches::AtTip<'_>, String> {
        use mallee_branches::AtTip;
        let (Self::Base(seen) | Self::Existing(seen)) = self;
        let Seen { branch, tip } = seen;
        if tip.is_empty() || branch.is_empty() { return Err("Choose a branch with a known commit.".into()); }
        match self {
            Self::Base(_) => {
                let listed = crate::session::checkout_heads(root, Some(repo)).iter().any(|(_, name, head)| name == branch && head == tip);
                let matches = if listed { repo.at_tip(branch, tip) } else {
                    crate::stack::project_stacks(root)?.iter().filter_map(|s| s.first()).any(|l| l.parent == *branch && l.parent_tip == *tip)
                };
                if matches { return Ok(AtTip::New(tip)); }
            }
            Self::Existing(_) => {
                if let Some(layer) = crate::stack::project_stacks(root)?.iter().flatten().find(|l| l.branch == *branch && l.tip == *tip) {
                    if layer.open_elsewhere || layer.worktree.is_some() { return Err(format!("{branch} is already open in another worktree.")); }
                    return Ok(AtTip::Existing(tip));
                }
            }
        }
        Err("The branch changed. Choose it again before starting.".into())
    }
}

impl Home {
    pub(crate) fn ask_places(&mut self, id: &Value, models: bool) -> Result<(), Refusal> {
        if !self.watched { return Err("Ask for the list of threads first.".into()); }
        let up: Vec<String> = self.links.iter().filter(|l| l.state == Reach::Ok).map(|l| l.name.clone()).collect();
        for name in up { let _ = self.pass(&name, "places", json!({"models":models}), &json!(PLACES)); }
        // another machine's host waits less than the one that asks it
        let wait = Duration::from_secs(if self.only_here { 3 } else { 4 });
        self.phone.places.push((id.clone(), Instant::now() + wait));
        Ok(())
    }

    /// The answers to `places` that can be given: each machine said its own, or is not waited for longer.
    pub(crate) fn places_told(&mut self, agents: &[AgentInfo]) {
        if self.phone.places.is_empty() { return; }
        let ready = self.read && !agents.is_empty() && !self.phone.asks(PLACES);
        let now = Instant::now();
        let (told, kept) = std::mem::take(&mut self.phone.places).into_iter().partition(|(_, until)| ready || *until <= now);
        self.phone.places = kept;
        if !told.is_empty() { self.just_added(&crate::config_file("projects")); }
        for (id, _) in told { let line = json!({"id": id, "result": self.places(agents)}); self.phone.out.push(line); }
    }

    pub(crate) fn places(&self, agents: &[AgentInfo]) -> Value {
        let projects: Vec<Value> = self.sources.roots.iter().map(|root| {
            let name = Path::new(root).file_name().map_or_else(|| root.clone(), |n| n.to_string_lossy().into_owned());
            let mut trees: Vec<_> = self.checkouts(root).map(|path| (checkout_name(root, path), self.sources.branches.get(path), self.sources.tips.get(path))).collect();
            trees.sort();
            let trees: Vec<Value> = trees.into_iter().map(|(name, branch, tip)| {
                let mut tree = json!({"name": name, "branch": branch.map_or("", |b| b)});
                if self.web && let Some(tip) = tip { tree["tip"] = json!(tip); }
                tree
            }).collect();
            json!({"id": root, "name": name, "worktrees": trees})
        }).collect();
        let mut listed = if self.peer_models { serve::catalog_agents(agents, &self.host, &[]) } else { serve::told_agents(agents, &self.host) };
        if self.web && let Ok(rules) = crate::models::load() { serve::say_defaults(&mut listed, agents, &rules); }
        let mut machines = vec![json!({"name": self.host, "state": Reach::Ok, "projects": projects, "agents": listed})];
        machines.extend(self.links.iter().map(|l| {
            let mut m = l.places.clone().unwrap_or_else(|| json!({"projects": [], "agents": []}));
            (m["name"], m["state"]) = (json!(l.name), json!(l.state));
            if let Some(at) = l.offline_since && crate::api::side::enabled() { m["offline_since"] = json!(at); }
            serve::say_missing(&mut m["agents"], &l.name);
            m
        }));
        json!({"machines": machines})
    }

    /// The projects in the file that lists them which weren't there at the last reading, each by its own folder: one that was
    /// just added is told and started in at once. As in Sources::read, neither / nor koala's own folder is one.
    fn just_added(&mut self, file: &Path) {
        for root in crate::alone::projects(file) {
            if root == "/" || Path::new(&root) == Path::new(&self.sources.home) || self.sources.roots.contains(&root) { continue; }
            self.sources.folders.insert(root.clone(), self.sources.roots.len());
            self.sources.roots.push(root);
        }
    }

    fn checkouts<'a>(&'a self, root: &'a str) -> impl Iterator<Item = &'a String> {
        let at = self.sources.roots.iter().position(|r| r == root);
        self.sources.folders.iter().filter(move |(_, i)| Some(**i) == at).map(|(path, _)| path)
    }

    /// Answered later, by `News::Began`, or by the machine it is passed on to.
    pub(crate) fn start(&mut self, s: &Session, p: &Value, id: &Value) -> Result<(), Refusal> {
        if !self.watched || !self.read { return Err("Ask for the list of threads first.".into()); }
        let machine = p["machine"].as_str().ok_or("Choose a machine.")?;
        let checked = p.get("base").is_some() || p.get("existing").is_some();
        if (checked || p.get("task").is_some()) && (!self.web || machine != self.host || !crate::api::side::enabled()) {
            return Err("Choose a local project with New layout on.".into());
        }
        if machine != self.host {
            if let (Some(a), Some(m)) = (p["agent"].as_str(), p["model"].as_str()) && !m.is_empty() {
                let effort = p["effort"].as_str().unwrap_or("");
                let rules = crate::models::load()?;
                let target = crate::models::agy_with_effort(a, m, effort);
                crate::models::allow_own_model(&rules, a, &target)?;
                if a == "agy" && !effort.is_empty() && crate::agents::split_agy_effort(&target).is_none() {
                    crate::models::allow_own_model(&rules, a, &format!("{target}-{effort}"))?;
                }
            }
            let link = self.links.iter().find(|l| l.name == machine).ok_or("Choose a listed machine.")?;
            if link.state == Reach::Old { return Err(Refusal::Unsupported(format!("Mallee on {machine} is older. Update it to start threads there."))); }
            let mut there = p.clone();
            there["machine"] = json!(link.calls);
            return self.pass(machine, "start", there, id);
        }
        self.just_added(&crate::config_file("projects"));
        let place = self.place(p)?;
        let task = task_number(p, &place)?;
        let words = words(p)?;
        let koalas = (place == Place::Koala && p["agent"] == "").then(|| koalas(p, crate::session::last_chosen(), &s.agents));
        let (agent, model, effort) = serve::choice(&s.agents, koalas.as_ref().unwrap_or(p))?;
        if agent == "opencode" { s.retry_opencode(); }
        let key = p["key"].as_str().filter(|k| (8..=64).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
            .ok_or("Send a key of its own with each new thread.")?.to_owned();
        let (tx, id, project, pressed) = (s.tx.clone(), id.clone(), self.project.clone(), crate::acts::now());
        let begin = checked || task.is_some() || p["begin"] == true && crate::api::side::enabled();
        self.phone.work.go(move || {
            let mut unsaid = None;
            let made = |new: &mut sub::StartedTree| match &place {
                Place::New { root, branch, guard } if checked || begin && branch.is_none() => sub::make_tree(root, branch.as_deref(), &words, Some(new), guard.as_ref()),
                Place::Koala => Ok(String::new()),
                Place::Folder(path) => Ok(path.clone()),
                Place::New { root, branch, .. } => sub::new_worktree(root, branch.as_deref(), &words),
            };
            let thread = start_once(&crate::config_file("phone-starts"), &key, checked, made, |cwd| {
                if let Some(n) = task {
                    if !matches!(&place, Place::Folder(root) if root == cwd) { return Err("The project changed.".into()); }
                    crate::board::available(&crate::board::file(cwd), n, &words)?;
                }
                let mut board = None;
                let koala = (place == Place::Koala).then_some(project);
                let typed = std::cell::Cell::new(false);
                let (original, said) = delivery::start(delivery::Start { cwd: PathBuf::from(cwd), koala, agent, model, effort, words: words.clone(), pressed, call: Default::default() }, &typed, |p| {
                    if let Some(n) = task {
                        if p.folder() != cwd || !p.machine.is_empty() || !p.parent.is_empty() { return Err("The agent changed.".into()); }
                        board = Some(crate::board::starting(cwd, n, &words)?);
                    }
                    Ok(())
                });
                // Keep the original process for its startup screen. This grants no permission to answer it.
                let started = original.as_ref().and_then(|old| mux::all_panes().into_iter().find(|p| p.id == old.id &&
                    (task.is_none() || same_start(old, p))));
                let pane = started.as_ref().map(|p| p.id.clone());
                let waiting = begin && !typed.get() && said.is_err() && started.as_ref().is_some_and(|p|
                    p.managed && p.machine.is_empty() && p.stream.is_empty() && p.terminal.is_none()
                        && (sub::observe(p).0 == sub::State::Waiting || !mux::tagged(&p.id, mux::BOXLESS).is_empty()));
                if begin && (!waiting || task.is_some()) && let Err(e) = &said {
                    if typed.get() {
                        return Err(after_attempt(cwd, e, pane.as_deref()));
                    }
                    if let Some(id) = pane {
                        mux::close(&id);
                        if mux::alive(&id) {
                            return Err(Refusal::Maybe(format!("Could not confirm the agent stopped. Kept {cwd}. {e}")));
                        }
                    }
                    if waiting { return Err("Start a thread in this folder and answer the startup question first. The task is still open.".into()); }
                    return Err(format!("Could not start the conversation. {e}").into());
                }
                if original.is_none() { return Err(said.err().unwrap_or_else(|| "The agent did not start.".into()).into()) }
                // gone again already: its words say why
                let p = started.ok_or_else(|| {
                    if begin && typed.get() {Refusal::Maybe(format!("The agent closed after the message. Kept {cwd}."))}
                    else { "The agent closed as it started.".into() }
                })?;
                if let Some(board) = board {
                    board.assign(&p).map_err(|e| Refusal::Maybe(format!("The thread started but could not take the task. Check it before retrying. {e}")))?;
                }
                unsaid = said.err().map(|e| (if waiting { delivery::STARTUP.into() } else { e },
                    typed.get(), waiting.then(|| crate::koala::Target::of(&p))));
                Ok(crate::home::named(&p))
            });
            let _ = tx.send(Msg::Home(News::Began(id, thread, unsaid)));
        });
        Ok(())
    }

    fn place(&self, p: &Value) -> Result<Place, Refusal> {
        let seen = |v: &Value| serde_json::from_value::<Seen>(v.clone()).map_err(|_| "Choose a branch and its commit.");
        let guard = match (p.get("base"), p.get("existing")) {
            (None, None) => None,
            (Some(base), None) => Some(Guard::Base(seen(base)?)),
            (None, Some(layer)) if p["branch"].is_null() => Some(Guard::Existing(seen(layer)?)),
            _ => return Err("Choose a starting branch or an existing layer.".into()),
        };
        if guard.is_some() && (p["project"].is_null() || !p["worktree"].is_null()) {
            return Err("Choose a new worktree in a listed project.".into());
        }
        if p["project"].is_null() { return Ok(Place::Koala); }
        let root = p["project"].as_str().and_then(|id| self.sources.roots.iter().find(|r| *r == id)).ok_or("Choose a listed project.")?;
        if p["worktree"].is_null() {
            let branch = match &p["branch"] {
                Value::Null => None,
                Value::String(b) => Some(b.trim().to_owned()).filter(|b| !b.is_empty()),
                _ => return Err("Invalid branch name.".into()),
            };
            let branch = if let Some(Guard::Existing(layer)) = &guard { Some(layer.branch.clone()) } else { branch };
            return Ok(Place::New { root: root.clone(), branch, guard });
        }
        let mut found = self.checkouts(root).filter(|path| p["worktree"] == json!(checkout_name(root, path)));
        match (found.next(), found.next()) {
            (Some(path), None) => Ok(Place::Folder(path.clone())),
            (None, _) => Err("That worktree is not there now. Choose another.".into()),
            _ => Err("Two worktrees have that name. Start this one on the computer.".into()),
        }
    }
}

fn same_start(old: &mux::Pane, new: &mux::Pane) -> bool {
    old.same_process(new) && (old.conversation().is_empty() || old.conversation() == new.conversation())
}

// Tasks lists the board of the project checkout. A worktree has its own
// board, where the same number can be a different task.
fn task_number(p: &Value, place: &Place) -> Result<Option<u32>, Refusal> {
    let Some(n) = p.get("task") else { return Ok(None) };
    if !matches!(place, Place::Folder(path) if p["project"] == *path)
        || p["worktree"] != "" || !p["branch"].is_null() {
        return Err("Start a task in its own project checkout.".into());
    }
    let n = n.as_u64().and_then(|i| u32::try_from(i).ok()).filter(|&i| i > 0).ok_or("Choose one open task.")?;
    Ok(Some(n))
}

fn after_attempt(cwd: &str, why: &str, pane: Option<&str>) -> Refusal {
    // The terminal checks for a box before it pastes. The agent still started, so keep its checkout and start key.
    if why == mux::NO_BOX && pane.is_some_and(|id| !id.is_empty() && !crate::wired::is(id)) {
        return Refusal::Maybe(format!("{why} Kept {cwd}."));
    }
    Refusal::Maybe(format!("The message may have reached the agent. Kept {cwd}. {why}"))
}

/// A koala asked for with no agent named: the one last chosen here, on its model, else claude, as koala opens itself.
fn koalas(p: &Value, last: Option<(String, String)>, agents: &[AgentInfo]) -> Value {
    let (agent, model) = last.unwrap_or_else(|| ("claude".into(), String::new()));
    let mut p = p.clone();
    if p["model"] == "" && agents.iter().any(|a| a.name == agent && a.models.iter().any(|m| m.id == model)) { p["model"] = json!(model); }
    p["agent"] = json!(agent);
    p
}

/// What came of a phone's `start`, kept on disk: a retry comes on another connection, to another process.
#[derive(Default, Serialize, Deserialize)]
struct Kept { cwd: Option<String>, begun: bool, thread: Option<String> }

/// Whether an agent began under this key, or may have: `once` types nothing for it any more.
pub(crate) fn began(dir: &Path, key: &str) -> bool {
    std::fs::read(dir.join(key)).ok().and_then(|text| serde_json::from_slice::<Kept>(&text).ok()).is_some_and(|k| k.begun || k.thread.is_some())
}

/// Starts under `key` once: again with it gives the thread it gave. A second one waits for the first. After a
/// start that failed it is tried again, in the folder made then; never after one that may have begun.
pub(crate) fn once(dir: &Path, key: &str, place: impl FnOnce() -> Result<String, String>, begin: impl FnOnce(&str) -> Result<String, Refusal>) -> Result<String, Refusal> {
    start_once(dir, key, false, |_| place(), begin)
}

fn start_once(dir: &Path, key: &str, checked: bool, place: impl FnOnce(&mut sub::StartedTree) -> Result<String, String>, begin: impl FnOnce(&str) -> Result<String, Refusal>) -> Result<String, Refusal> {
    let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(failed)?;
    let path = dir.join(key);
    for old in std::fs::read_dir(dir).map_err(failed)?.flatten().filter(|f| f.path() != path) {
        let age = old.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok());
        if age.is_some_and(|a| a > Duration::from_secs(86_400)) { let _ = std::fs::remove_file(old.path()); }
    }
    let file = File::options().read(true).write(true).create(true).truncate(false).open(&path).map_err(failed)?;
    file.lock().map_err(failed)?;
    let mut kept: Kept = match std::io::read_to_string(&file).map_err(failed)? {
        text if text.is_empty() => Kept::default(),
        text => serde_json::from_str(&text).map_err(|e| e.to_string())?,
    };
    if let Some(thread) = kept.thread { return Ok(thread); }
    let maybe = || Refusal::Maybe("This may have started already. Look for it in the list before you send it again.".into());
    if kept.begun { return Err(maybe()); }
    if checked && kept.cwd.is_some() { return Err("An earlier start kept a worktree. Choose it again before starting.".into()); }
    let keep = |kept: &Kept| -> Result<(), String> {
        use std::io::{Seek, Write};
        let mut f = &file;
        f.rewind().and_then(|()| file.set_len(0)).and_then(|()| f.write_all(json!(kept).to_string().as_bytes())).map_err(failed)
    };
    // Roll back before releasing the key lock, so a retry cannot enter a disappearing checkout.
    let mut new = sub::StartedTree::default();
    let mut began = (|| -> Result<String, Refusal> {
        let cwd = match kept.cwd.take().filter(|c| Path::new(c).is_dir()) { Some(cwd) => cwd, None => place(&mut new)? };
        kept.cwd = Some(cwd.clone());
        kept.begun = true;
        keep(&kept)?;
        begin(&cwd)
    })();
    if matches!(&began, Err(reason) if !matches!(reason, Refusal::Maybe(_))) && let Some(tree) = new.tree {
        let reason = began.unwrap_err();
        let path = tree.path().display().to_string();
        let undo = || {
            if let Some(id) = new.setup {
                mux::under().close(&id);
                if mux::under().alive(&id) {return Err("Setup is still running.".to_string())}
            }
            tree.undo()
        };
        began = match undo() {
            Ok(()) => { kept.cwd = None; Err(reason) }
            Err(e) => Err(Refusal::Maybe(format!("{} Check {path} before retrying. {e}", reason.said()))),
        };
    }
    kept.begun = matches!(began, Ok(_) | Err(Refusal::Maybe(_)));
    kept.thread = began.as_ref().ok().cloned();
    let written = keep(&kept);
    let thread = began?;
    // (it runs, and its key doesn't say so)
    written.map_err(|_| maybe())?;
    Ok(thread)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    #[test]
    fn a_missing_box_prevents_delivery_but_the_start_is_not_repeated() {
        let keys = tempfile::tempdir().unwrap();
        let first = once(keys.path(), "first-key", || Ok("shop".into()), |cwd| Err(after_attempt(cwd, mux::NO_BOX, Some("%1"))));
        assert_eq!(first, Err(Refusal::Maybe(format!("{} Kept shop.", mux::NO_BOX))));
        assert!(began(keys.path(), "first-key"));
        assert!(matches!(once(keys.path(), "first-key", || unreachable!(), |_| unreachable!()), Err(Refusal::Maybe(_))));
    }

    #[test]
    fn an_uncertain_send_stays_uncertain_even_if_it_quotes_the_box_error() {
        let unknown = format!("What you sent {} there: {}", crate::remote::machine::MAYBE_SENT, mux::NO_BOX);
        for (why, pane) in [(unknown.as_str(), Some("%1")), (mux::NO_BOX, Some("w-abc123")), (mux::NO_BOX, None), (mux::NO_BOX, Some(""))] {
            assert_eq!(after_attempt("shop", why, pane),
                Refusal::Maybe(format!("The message may have reached the agent. Kept shop. {why}")));
        }
    }

    #[test]
    fn begin_undo_is_limited_to_an_unchanged_new_checkout_before_delivery() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("shop");
        std::fs::create_dir(&root).unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").current_dir(&root).args(args).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap()
        };
        git(&["init", "-b", "main"]);
        git(&["-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "--allow-empty", "-m", "base"]);
        let repo = mallee_branches::Repo::at(&root, dir.path().join("settings")).unwrap();
        let keys = dir.path().join("keys");
        for name in ["clean", "changed", "uncertain", "committed", "ignored"] {
            let make = |new: &mut sub::StartedTree| {
                repo.fresh(name, name, &mut new.tree).map(|r| r.path.to_string_lossy().into_owned())
            };
            let failed = start_once(&keys, name, false, make, |path| {
                let edit = Path::new(path).join("edit");
                match name {
                    "changed" => std::fs::write(edit, "keep").unwrap(),
                    "ignored" => {
                        std::fs::write(repo.common.join("info/exclude"), "edit\n").unwrap();
                        std::fs::write(edit, "keep").unwrap();
                    }
                    "committed" => { git(&["-C", path, "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "--allow-empty", "-m", "keep"]); }
                    "uncertain" => return Err(Refusal::Maybe("delivery unknown".into())),
                    _ => {}
                }
                Err("no agent".into())
            });
            let kept = name != "clean";
            assert!(failed.is_err());
            assert_eq!(matches!(failed, Err(Refusal::Maybe(_))), kept, "{name}");
            assert_eq!(root.with_extension(name).is_dir(), kept, "{name}");
            assert_eq!(!git(&["branch", "--list", name]).is_empty(), kept, "{name}");
            if kept {
                assert!(matches!(start_once(&keys, name, false, |_| unreachable!(), |_| unreachable!()), Err(Refusal::Maybe(_))));
            }
        }
        let mut receipt = None;
        assert!(repo.fresh("main", "new", &mut receipt).is_err() && receipt.is_none());
    }

    #[test]
    fn a_start_with_the_same_key_starts_once() {
        let dir = tempfile::tempdir().unwrap();
        let (made, begun) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let folder = dir.path().to_string_lossy().into_owned();
        let place = || { made.fetch_add(1, SeqCst); Ok(folder.clone()) };
        // it failed before an agent was there: tried again, in the same new worktree
        let keys = dir.path().join("keys");
        assert_eq!(once(&keys, "first-key", place, |_| Err("no agent".into())), Err("no agent".into()));
        assert!(!began(&keys, "first-key") && !began(&keys, "no-key"));
        // two at the same time, then one more
        thread::scope(|t| for _ in 0..2 {
            t.spawn(|| assert_eq!(once(&keys, "first-key", place, |cwd| {
                assert_eq!(cwd, folder);
                begun.fetch_add(1, SeqCst);
                thread::sleep(Duration::from_millis(50));
                Ok("claude:a".into())
            }), Ok("claude:a".into())));
        });
        assert_eq!(once(&keys, "first-key", || unreachable!(), |_| unreachable!()), Ok("claude:a".into()));
        assert_eq!((made.load(SeqCst), begun.load(SeqCst)), (1, 1));
        assert_eq!(once(&keys, "other-key", place, |_| Ok("claude:b".into())), Ok("claude:b".into()));
        // ended in the middle of it: nobody knows, so not again
        let _ = thread::scope(|t| t.spawn(|| once(&keys, "third-key", place, |_| panic!("killed"))).join());
        assert!(once(&keys, "third-key", || unreachable!(), |_| unreachable!()).is_err_and(|e| matches!(e, Refusal::Maybe(_))));
        assert!(began(&keys, "first-key") && began(&keys, "third-key"));
    }

    #[test]
    fn checked_task_names_one_listed_project_board() {
        let home = crate::home::sample();
        let root = &home.sources.roots[0];
        let request = |p: Value| task_number(&p, &home.place(&p)?);
        let mut p = json!({"project":root,"worktree":"","branch":null});
        assert_eq!(request(p.clone()), Ok(None));
        p["task"] = json!(1);
        assert_eq!(request(p.clone()), Ok(Some(1)));
        for n in [json!(0), json!(-1), json!("1"), json!([1,2]), json!(null), json!(1u64<<32)] {
            p["task"] = n;
            assert!(request(p.clone()).is_err());
        }
        for bad in [json!({"task":1}), json!({"task":1,"project":root}), json!({"task":1,"project":root,"worktree":"factory"}),
            json!({"task":1,"project":"other","worktree":""}), json!({"task":1,"project":root,"worktree":"","branch":"different"})] {
            assert!(request(bad).is_err());
        }
    }

    #[test]
    fn checked_task_assigns_only_after_a_confirmed_start() {
        use crate::board;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let file = board::file(root);
        let n = board::add(&file, "check").unwrap();
        let keys = dir.path().join("keys");
        let before = board::checked(&file).unwrap();
        let result = start_once(&keys, "failed-key", false, |_| Ok(root.into()), |cwd| {
            let _claim = board::starting(cwd, n, "check")?;
            Err("no agent".into())
        });
        assert!(result.is_err());
        assert_eq!(board::checked(&file).unwrap(), before);
        let p = mux::Pane { id: "%5".into(), pid: 33, cwd: root.into(), agent: "claude".into(), agent_session: "cart".into(), ..Default::default() };
        assert!(board::starting(root, n, "edited").is_err());
        assert!(board::starting(root, n, "check").unwrap().assign(&mux::Pane {cwd: "other".into(), ..p.clone()}).is_err());
        assert_eq!(board::checked(&file).unwrap(), before);
        assert!(same_start(&mux::Pane { agent_session: String::new(), ..p.clone() }, &p));
        assert!(!same_start(&p, &mux::Pane { pid: 44, ..p.clone() }));
        assert!(!same_start(&p, &mux::Pane { agent_session: "other".into(), ..p.clone() }));
        let thread = start_once(&keys, "failed-key", false, |_| unreachable!(), |cwd| {
            board::starting(cwd, n, "check")?.assign(&p)?;
            Ok(crate::home::named(&p))
        });
        assert_eq!(thread, Ok("claude:cart".into()));
        assert_eq!(start_once(&keys, "failed-key", false, |_| unreachable!(), |_| unreachable!()), thread);
        let task = board::checked(&file).unwrap().pop().unwrap();
        assert!(task.held_by(&p.id, p.pid));
        assert_eq!(task.attempts.len(), 1);
        assert_eq!(task.attempts[0].thread.as_deref(), Some("cart"));
        assert!(board::starting(root, n, "check").is_err());
        let after = board::add_after(&file, "next", Some(n)).unwrap();
        assert!(board::starting(root, after, "next").is_err());
        board::done(&file, n, "done").unwrap();
        assert!(board::starting(root, n, "check").is_err());
        assert!(board::starting(root, after, "next").is_ok());
    }

    #[test]
    fn checked_start_never_falls_back_to_an_unchecked_place() {
        let home = crate::home::sample();
        let root = &home.sources.roots[0];
        let seen = json!({"branch":"main","tip":"1".repeat(40)});
        for p in [
            json!({"base": seen}),
            json!({"project": root, "worktree": "", "base": seen}),
            json!({"project": root, "base": seen, "existing": seen}),
            json!({"project": root, "existing": seen, "branch": "other"}),
            json!({"project": root, "base": null}),
            json!({"project": root, "existing": {"branch":"main"}}),
            json!({"project": root, "base": {"branch":"main","tip":"1".repeat(40),"more":true}}),
        ] {
            assert!(home.place(&p).is_err(), "{p}");
        }
        let dir = tempfile::tempdir().unwrap();
        let keys = dir.path().join("keys");
        let cwd = dir.path().to_string_lossy().into_owned();
        assert!(once(&keys, "old-key", || Ok(cwd), |_| Err("no agent".into())).is_err());
        assert!(start_once(&keys, "old-key", true, |_| unreachable!(), |_| unreachable!()).is_err());
    }

    #[test]
    fn checked_start_uses_the_seen_commit_and_never_recreates_a_layer() {
        let tmp = tempfile::tempdir().unwrap();
        if std::env::var_os("MALLEE_TEST_CHECKED_START").is_none() {
            let mut run = std::process::Command::new(std::env::current_exe().unwrap());
            run.args(["--exact", std::thread::current().name().unwrap(), "--nocapture"]).env("MALLEE_TEST_CHECKED_START", "1");
            for key in ["HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME"] { run.env(key, tmp.path()); }
            let out = run.output().unwrap();
            assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"), "{out:?}");
            return;
        }
        let path = tmp.path().canonicalize().unwrap().join("shop");
        std::fs::create_dir(&path).unwrap();
        let root = path.to_str().unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").current_dir(root)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.org", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
            assert!(out.status.success(), "{args:?} {out:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "--allow-empty", "-qm", "base"]);
        let base = json!({"branch":"main","tip":git(&["rev-parse","main"])});
        git(&["switch", "-qc", "cart"]);
        git(&["commit", "--allow-empty", "-qm", "cart"]);
        let cart = json!({"branch":"cart","tip":git(&["rev-parse","cart"])});
        mallee_branches::stack::record(&path.join(".git/mallee/stack.json"), "cart", "main", false).unwrap();
        std::fs::write(path.join(".mallee.toml"), "prefix = 'team/'\n").unwrap();
        let mut home = crate::home::sample();
        home.sources.roots = vec![root.to_owned()];
        let make = |mut p: Value, new: &mut sub::StartedTree| {
            p["project"] = json!(root);
            let Place::New { branch, guard: Some(guard), .. } = home.place(&p).unwrap() else { panic!() };
            sub::make_tree(root, branch.as_deref(), "order", Some(new), Some(&guard))
        };
        let failed_launch = |key: &str, p: Value, branch: &str, tip: &Value| {
            let result = start_once(&tmp.path().join("keys"), key, true, |new| make(p, new), |cwd| {
                assert_eq!(git(&["-C", cwd, "branch", "--show-current"]), branch);
                assert_eq!(git(&["-C", cwd, "rev-parse", "HEAD"]), tip.as_str().unwrap());
                assert!(File::open(cwd).unwrap().try_lock().is_err());
                Err("no agent".into())
            });
            assert_eq!(result, Err("no agent".into()));
            assert_eq!(git(&["worktree", "list", "--porcelain"]).matches("worktree ").count(), 1);
        };
        failed_launch("base-key", json!({"base":base,"branch":"orders"}), "team/orders", &base["tip"]);
        assert!(git(&["branch", "--list", "team/orders"]).is_empty());
        assert!(make(json!({"existing":cart}), &mut sub::StartedTree::default()).is_err());
        git(&["switch", "-q", "main"]);
        let hidden = path.join(".claude/worktrees/agent");
        let hidden = hidden.to_str().unwrap();
        git(&["worktree", "add", "-q", hidden, "cart"]);
        let reason = make(json!({"existing":cart}), &mut sub::StartedTree::default()).unwrap_err();
        assert!(reason.contains("already open") && !reason.contains(hidden), "{reason}");
        assert!(make(json!({"base":cart}), &mut sub::StartedTree::default()).is_err());
        git(&["worktree", "remove", hidden]);
        git(&["update-ref", "refs/tags/cart", "main"]);
        git(&["update-ref", "refs/tags/main", "HEAD"]);
        git(&["update-ref", "refs/tags/team/orders", "HEAD"]);
        for p in [json!({"base":base}), json!({"existing":cart})] {
            assert!(make(p, &mut sub::StartedTree::default()).is_err());
        }
        git(&["update-ref", "-d", "refs/tags/main"]);
        git(&["update-ref", "-d", "refs/tags/cart"]);
        assert!(make(json!({"base":base,"branch":"orders"}), &mut sub::StartedTree::default()).is_err());
        git(&["update-ref", "-d", "refs/tags/team/orders"]);
        failed_launch("layer-key", json!({"existing":cart}), "cart", &cart["tip"]);
        assert_eq!(git(&["rev-parse", "cart"]), cart["tip"].as_str().unwrap());
        git(&["commit", "--allow-empty", "-qm", "moved"]);
        git(&["update-ref", "refs/heads/cart", "main"]);
        for p in [json!({"base":base}), json!({"existing":cart})] {
            assert!(make(p, &mut sub::StartedTree::default()).is_err());
        }
        git(&["update-ref", "refs/remotes/origin/cart", "cart"]);
        git(&["update-ref", "-d", "refs/heads/cart"]);
        let before = git(&["show-ref"]);
        assert!(make(json!({"existing":{"branch":"cart","tip":git(&["rev-parse","origin/cart"])}}), &mut sub::StartedTree::default()).is_err());
        assert_eq!(git(&["show-ref"]), before);
        assert_eq!(git(&["worktree", "list", "--porcelain"]).matches("worktree ").count(), 1);
    }

    #[test]
    fn a_thread_starts_only_in_a_place_the_host_listed() {
        let mut home = crate::home::sample();
        let root = home.sources.roots[0].clone();
        let at = |p: Value| home.place(&p).ok();
        assert_eq!(at(json!({"project": null})), Some(Place::Koala));
        assert_eq!(at(json!({"project": root, "worktree": ""})), Some(Place::Folder(root.clone())));
        assert_eq!(at(json!({"project": root, "worktree": "factory"})), Some(Place::Folder(format!("{root}.factory"))));
        assert_eq!(at(json!({"project": root, "worktree": null, "branch": " fix/it "})), Some(Place::New { root: root.clone(), branch: Some("fix/it".into()), guard: None }));
        for p in [json!({"project": "/etc", "worktree": ""}), json!({"project": 1}), json!({"project": format!("{root}/"), "worktree": ""}),
            json!({"project": root, "worktree": "../factory"}), json!({"project": root, "worktree": format!("{root}.factory")}),
            json!({"project": root, "worktree": 0}), json!({"project": root, "worktree": null, "branch": ["x"]})] {
            assert_eq!(at(p.clone()), None, "{p}");
        }
        // two folders that go by one name
        home.sources.folders.insert("/elsewhere/factory".into(), 0);
        assert!(home.place(&json!({"project": root, "worktree": "factory"})).is_err());
    }

    #[test]
    fn a_project_just_added_is_told_and_started_in_before_the_next_reading() {
        let dir = tempfile::tempdir().unwrap();
        let (shop, other) = (dir.path().join("shop"), dir.path().join("other"));
        for d in [&shop, &other] { std::fs::create_dir(d).unwrap(); }
        let (file, shop, other) = (dir.path().join("projects"), shop.to_string_lossy().into_owned(), other.to_string_lossy().into_owned());
        let mut home = crate::home::sample();
        let was = home.sources.roots.clone();
        let koalas = dir.path().join("agent");
        std::fs::create_dir(&koalas).unwrap();
        home.sources.home = koalas.to_string_lossy().into_owned();
        std::fs::write(&file, format!("/\n{}\n{shop}\n{}\n", koalas.display(), dir.path().join("gone").display())).unwrap();
        let at = |p: Value| json!({"project": p, "worktree": ""});
        assert!(home.place(&at(json!(shop))).is_err());
        for _ in 0..2 { home.just_added(&file); }
        assert_eq!(home.sources.roots, [was, vec![shop.clone()]].concat(), "once, not the whole disk, nor koala's folder, nor one that is gone");
        assert_eq!(home.place(&at(json!(shop))).ok(), Some(Place::Folder(shop.clone())));
        assert_eq!(home.place(&json!({"project": shop, "worktree": null})).ok(), Some(Place::New { root: shop.clone(), branch: None, guard: None }));
        assert!(home.place(&at(json!(other))).is_err(), "only what the file lists");
        let told = home.places(&[]);
        assert_eq!(told["machines"][0]["projects"].as_array().unwrap().last().unwrap(), &json!({"id": shop, "name": "shop", "worktrees": [{"name": "", "branch": ""}]}));
    }

    #[test]
    fn koala_picks_the_agent_it_would_open_as() {
        let agent = |name: &str, model: &str| AgentInfo { name: name.into(), installed: true, models: vec![crate::agents::Model { id: model.into(), label: String::new(), ..Default::default() }], ..Default::default() };
        let agents = [agent("claude", "opus"), agent("codex", "astra")];
        let p = json!({"agent": "", "model": "", "effort": ""});
        let picks = |last: Option<(&str, &str)>| serve::choice(&agents, &koalas(&p, last.map(|(a, m)| (a.into(), m.into())), &agents)).ok().map(|c| (c.0, c.1));
        assert_eq!(picks(None), Some(("claude".into(), String::new())));
        assert_eq!(picks(Some(("codex", "astra"))), Some(("codex".into(), "astra".into())));
        assert_eq!(picks(Some(("codex", "one of its own"))), Some(("codex".into(), String::new())));
        assert_eq!(picks(Some(("pi", ""))), None, "not installed here");
    }
}
