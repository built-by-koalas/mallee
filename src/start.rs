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
enum Place { Koala, Folder(String), New { root: String, branch: Option<String> } }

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
            let mut trees: Vec<_> = self.checkouts(root).map(|path| (checkout_name(root, path), self.sources.branches.get(path))).collect();
            trees.sort();
            let trees: Vec<Value> = trees.into_iter().map(|(name, branch)| json!({"name": name, "branch": branch.map_or("", |b| b)})).collect();
            json!({"id": root, "name": name, "worktrees": trees})
        }).collect();
        let listed = if self.peer_models { serve::catalog_agents(agents, &self.host, &[]) } else { serve::told_agents(agents, &self.host) };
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
        let words = words(p)?;
        let koalas = (place == Place::Koala && p["agent"] == "").then(|| koalas(p, crate::session::last_chosen(), &s.agents));
        let (agent, model, effort) = serve::choice(&s.agents, koalas.as_ref().unwrap_or(p))?;
        if agent == "opencode" { s.retry_opencode(); }
        let key = p["key"].as_str().filter(|k| (8..=64).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
            .ok_or("Send a key of its own with each new thread.")?.to_owned();
        let (tx, id, project, pressed) = (s.tx.clone(), id.clone(), self.project.clone(), crate::acts::now());
        let begin = p["begin"] == true && crate::api::side::enabled();
        self.phone.work.go(move || {
            let mut unsaid = None;
            let made = |new: &mut sub::StartedTree| match &place {
                Place::New { root, branch: None } if begin => sub::make_tree(root, None, &words, Some(new)),
                Place::Koala => Ok(String::new()),
                Place::Folder(path) => Ok(path.clone()),
                Place::New { root, branch } => sub::new_worktree(root, branch.as_deref(), &words),
            };
            let thread = start_once(&crate::config_file("phone-starts"), &key, made, |cwd| {
                let koala = (place == Place::Koala).then_some(project);
                let typed = std::cell::Cell::new(false);
                let (pane, said) = delivery::start(delivery::Start { cwd: PathBuf::from(cwd), koala, agent, model, effort, words: words.clone(), pressed, call: Default::default() }, &typed);
                // A verified startup question is a live thread. Keep the unsent words for explicit retry.
                let trust = begin && !typed.get() && said.is_err() && pane.as_ref().is_some_and(|id| {
                    mux::all_panes().into_iter().find(|p| &p.id == id && p.managed && p.agent == "claude"
                        && p.machine.is_empty() && p.stream.is_empty() && p.terminal.is_none())
                        .and_then(|p| sub::observe(&p).1)
                        .is_some_and(|q| crate::asks::claude_folder(&q.asks, &mux::cwd(id)))
                });
                if begin && !trust && let Err(e) = &said {
                    if typed.get() {
                        return Err(after_attempt(cwd, e, pane.as_deref()));
                    }
                    if let Some(id) = pane {
                        mux::close(&id);
                        if mux::alive(&id) {
                            return Err(Refusal::Maybe(format!("Could not confirm the agent stopped. Kept {cwd}. {e}")));
                        }
                    }
                    return Err(format!("Could not start the conversation. {e}").into());
                }
                let Some(pane) = pane else { return Err(said.err().unwrap_or_else(|| "The agent did not start.".into()).into()) };
                unsaid = said.err().map(|e| (if trust {
                    "Review Claude’s folder question below, then retry your message.".into()
                } else { e }, typed.get()));
                // gone again already: its words say why
                let p = mux::all_panes().into_iter().find(|p| p.id == pane).ok_or_else(|| {
                    if begin && typed.get() {Refusal::Maybe(format!("The agent closed after the message. Kept {cwd}."))}
                    else { "The agent closed as it started.".into() }
                })?;
                Ok(crate::home::named(&p))
            });
            let _ = tx.send(Msg::Home(News::Began(id, thread, unsaid)));
        });
        Ok(())
    }

    fn place(&self, p: &Value) -> Result<Place, Refusal> {
        if p["project"].is_null() { return Ok(Place::Koala); }
        let root = p["project"].as_str().and_then(|id| self.sources.roots.iter().find(|r| *r == id)).ok_or("Choose a listed project.")?;
        if p["worktree"].is_null() {
            let branch = match &p["branch"] {
                Value::Null => None,
                Value::String(b) => Some(b.trim().to_owned()).filter(|b| !b.is_empty()),
                _ => return Err("Invalid branch name.".into()),
            };
            return Ok(Place::New { root: root.clone(), branch });
        }
        let mut found = self.checkouts(root).filter(|path| p["worktree"] == json!(checkout_name(root, path)));
        match (found.next(), found.next()) {
            (Some(path), None) => Ok(Place::Folder(path.clone())),
            (None, _) => Err("That worktree is not there now. Choose another.".into()),
            _ => Err("Two worktrees have that name. Start this one on the computer.".into()),
        }
    }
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
    start_once(dir, key, |_| place(), begin)
}

fn start_once(dir: &Path, key: &str, place: impl FnOnce(&mut sub::StartedTree) -> Result<String, String>, begin: impl FnOnce(&str) -> Result<String, Refusal>) -> Result<String, Refusal> {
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
            let failed = start_once(&keys, name, make, |path| {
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
                assert!(matches!(start_once(&keys, name, |_| unreachable!(), |_| unreachable!()), Err(Refusal::Maybe(_))));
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
    fn a_thread_starts_only_in_a_place_the_host_listed() {
        let mut home = crate::home::sample();
        let root = home.sources.roots[0].clone();
        let at = |p: Value| home.place(&p).ok();
        assert_eq!(at(json!({"project": null})), Some(Place::Koala));
        assert_eq!(at(json!({"project": root, "worktree": ""})), Some(Place::Folder(root.clone())));
        assert_eq!(at(json!({"project": root, "worktree": "factory"})), Some(Place::Folder(format!("{root}.factory"))));
        assert_eq!(at(json!({"project": root, "worktree": null, "branch": " fix/it "})), Some(Place::New { root: root.clone(), branch: Some("fix/it".into()) }));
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
        assert_eq!(home.place(&json!({"project": shop, "worktree": null})).ok(), Some(Place::New { root: shop.clone(), branch: None }));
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
