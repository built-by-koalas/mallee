//! Pull-only project context over the SSH connections Mallee Machines already uses.
use crate::{memory, remote::machine, session, threads};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

mod discoveries;
pub(crate) mod trials;
pub(crate) use discoveries::{SOURCES, PATHS, original, prepared};
mod local;

const HELP: &str = "mallee context outcome ID RESULT…             report each attempt of a grouped task
mallee context learn [ID]                     index sources or prioritize one approved discovery
mallee context brief AGENT TASK…              preview permitted evidence
mallee context discoveries add file|entry|tests|all_entries --for AGENT,… PATH…
mallee context discoveries [list | rm ID]      inspect or remove a project discovery
mallee context read [--since STAMP] PATH       read a checkout file
mallee context grep [--since STAMP] TEXT PATH…  literal search in up to 16 checkout files
mallee context connect [MACHINE]     trust and pull this project's context (default: all configured machines)
mallee context refresh                refresh linked machines
mallee context search WORDS...        search local threads (including archived) and cached machines
mallee context list [WORDS...]        search cached conversations, including offline machines
mallee context show MACHINE KEY       read cached messages
mallee context open MACHINE KEY       open the original thread over SSH
mallee context pull MACHINE KEY --with-files   copy branch, working changes and native conversation here
mallee context disconnect [MACHINE]   forget cached context and stop refreshing";

#[derive(Serialize, Deserialize)]
pub struct Thread {
    pub key: String,
    pub title: String,
    pub recent: String,
    pub active: String,
    pub live: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct Snapshot {
    threads: Vec<Thread>,
    facts: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Peer {
    ssh: String,
    folder: String,
    updated: u64,
    offline: bool,
    data: Snapshot,
}

type Cache = BTreeMap<String, Peer>;

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn key(c: &crate::readers::Conversation) -> String {
    let identity = format!("{}\0{}\0{}\0{}", c.agent, c.cwd, c.account, c.id);
    format!("{}-{}", c.agent, crate::hex(&Sha256::digest(identity)[..8]))
}

// Never export imported memory, tool output or private reasoning.
fn export(root: &str) -> Snapshot {
    let mut heads = session::project_heads(root);
    heads.sort_by(|a, b| (b.running, &b.active).cmp(&(a.running, &a.active)));
    let threads = heads
        .into_iter()
        .take(100)
        .enumerate()
        .map(|(i, h)| {
            let mut recent = String::new();
            if i < 24 || h.running {
                for turn in crate::readers::read_end(&h.conv, 131072) {
                    if matches!(turn.kind.as_str(), "asked" | "said") {
                        recent.push_str(&format!("{}: {}\n", turn.kind, turn.text));
                    }
                }
            }
            if recent.is_empty() {
                recent = h.said;
            }
            let cut = recent.char_indices().rev().nth(4095).map_or(0, |(i, _)| i);
            Thread {
                key: key(&h.conv),
                active: h.active,
                live: h.running,
                title: format!("{} · {} · {}", h.agent, h.worktree, h.asked.chars().take(180).collect::<String>()),
                recent: recent[cut..].to_string(),
            }
        })
        .collect();
    let facts = memory::listed().into_iter().map(|(_, f)| f.fact).collect();
    Snapshot { threads, facts }
}

fn file(repo: &mallee_branches::Repo) -> PathBuf {
    use std::os::unix::fs::MetadataExt;
    let mut hash = Sha256::new();
    hash.update(repo.common.as_os_str().as_encoded_bytes());
    // A fresh clone at the same path should not inherit a previous project's trust.
    if let Ok(meta) = fs::metadata(&repo.common) {
        hash.update(meta.dev().to_le_bytes());
        hash.update(meta.ino().to_le_bytes());
    }
    session::config_file("context").join(crate::hex(&hash.finalize()))
}

fn read(repo: &mallee_branches::Repo) -> Result<Cache, String> {
    let mut peers: Cache = match fs::read(file(repo)) {
        Ok(data) => serde_json::from_slice(&data).map_err(|e| format!("Unreadable machine context: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Cache::new()),
        Err(e) => return Err(e.to_string()),
    };
    let root = repo.root.to_string_lossy();
    peers.retain(|name, p| {
        machine::target(name).is_ok_and(|m| m.ssh == p.ssh) && machine::folder(&root, name).is_ok_and(|f| f == p.folder)
    });
    Ok(peers)
}

fn save(path: &Path, peers: &Cache) -> Result<(), String> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut tmp, peers).map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

fn update(repo: &mallee_branches::Repo, action: &str, which: Option<&str>) -> Result<(), String> {
    let path = file(repo);
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let lock =
        fs::File::options().write(true).create(true).truncate(false).open(path.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "Machine context is refreshing. Try again shortly")?;
    let mut peers = read(repo)?;
    if action == "disconnect" {
        peers.retain(|name, _| which.is_some_and(|n| n != name));
        return save(&path, &peers);
    }
    let root = repo.root.to_string_lossy();
    let guard = machine::project_guard(&root)?;
    let mut failures = vec![];
    let targets: Vec<_> = threads::machines()
        .into_iter()
        .filter(|(n, _)| which.is_none_or(|w| w == n) && (action == "connect" || peers.contains_key(n)))
        .collect();
    if targets.is_empty() {
        return Err("No matching machines. Check mallee machine list and mallee context connect".into());
    }
    std::thread::scope(|scope| {
        let requests: Vec<_> = targets
            .into_iter()
            .map(|(name, ssh)| {
                let command = format!("{guard}; mallee context export");
                let folder = machine::folder(&root, &name);
                scope.spawn(move || {
                    let result = folder.and_then(|path| {
                        let text = machine::in_repo(&name, &path, &command)?;
                        let mut data: Snapshot =
                            serde_json::from_str(&text).map_err(|_| "Update Mallee on the other machine".to_string())?;
                        for thread in &mut data.threads {
                            thread.title.retain(|c| !c.is_control());
                            thread.recent.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
                            if !thread.key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
                                return Err("Invalid machine thread key".into());
                            }
                        }
                        Ok::<_, String>(Peer { ssh, folder: path, data, offline: false, updated: now() })
                    });
                    (name, result)
                })
            })
            .collect();
        for task in requests {
            match task.join() {
                Ok((name, Ok(peer))) => {
                    peers.insert(name, peer);
                }
                Ok((name, Err(e))) => {
                    if let Some(peer) = peers.get_mut(&name) {
                        peer.offline = true;
                    }
                    failures.push(format!("{name}: {e}"));
                }
                Err(_) => failures.push("Machine refresh failed".into()),
            }
        }
    });
    save(&path, &peers)?;
    if failures.is_empty() { Ok(()) } else { Err(failures.join("\n")) }
}

pub fn connect(root: &Path, name: &str) -> Result<(), String> {
    update(&mallee_branches::Repo::open(root)?, "connect", Some(name))
}

pub fn refresh(root: &Path) {
    if !session::config_file("context").exists() {
        return;
    }
    if let Ok(repo) = mallee_branches::Repo::open(root)
        && read(&repo).is_ok_and(|p| !p.is_empty() && p.values().any(|p| p.offline || now().saturating_sub(p.updated) >= 25))
    {
        let _ = update(&repo, "refresh", None);
    }
}

fn cached() -> Cache {
    if !session::config_file("context").exists() {
        return Cache::new();
    }
    mallee_branches::Repo::open(Path::new(".")).and_then(|repo| read(&repo)).unwrap_or_default()
}

pub fn memory_context(local: &[memory::Fact]) -> String {
    let mut seen: std::collections::HashSet<String> = local.iter().map(|f| f.fact.clone()).collect();
    let mut out = String::new();
    for (name, peer) in cached() {
        for fact in peer.data.facts {
            if out.len() + fact.len() <= 12000 && !fact.is_empty() && seen.insert(fact.clone()) {
                out.push_str(&format!("\n- [cached from {name}] {fact}"));
            }
        }
    }
    if out.is_empty() {
        return out;
    }
    format!("\nShared project memory (background from linked machines, may be stale):{out}\n")
}

pub struct Remote {
    pub name: String,
    pub thread: Thread,
    pub offline: bool,
    pub search: String,
}

impl Remote {
    pub fn label(&self) -> String {
        let state = if self.offline {
            "cached"
        } else if self.thread.live {
            "live"
        } else {
            "remote"
        };
        format!("@{} · {state} · {}", self.name, self.thread.title)
    }
}

fn rows(peers: Cache) -> Vec<Remote> {
    let mut rows = vec![];
    for (name, p) in peers {
        let offline = p.offline || now().saturating_sub(p.updated) > 90;
        for thread in p.data.threads {
            let search = format!("{} {}", thread.key, thread.recent).to_lowercase();
            rows.push(Remote { name: name.clone(), thread, offline, search });
        }
    }
    rows.sort_by(|a, b| b.thread.active.cmp(&a.thread.active));
    rows
}

pub fn palette() -> Vec<Remote> {
    rows(cached())
}

#[derive(Serialize, Deserialize)]
struct Source {
    agent: String,
    cwd: String,
    account: String,
    id: String,
    file: PathBuf,
    branch: String,
}

fn pull(repo: &mallee_branches::Repo, name: &str, token: &str, folder: &str) -> Result<(), String> {
    use crate::carry::{Spot, carry};
    let guard = machine::project_guard(&repo.root.to_string_lossy())?;
    let cmd = format!("{guard}; mallee context source {}", crate::remote::quote(token));
    let src: Source = serde_json::from_str(&machine::in_repo(name, folder, &cmd)?).map_err(|e| e.to_string())?;
    let agent = crate::readers::AGENTS.iter().copied().find(|a| *a == src.agent).ok_or("Unknown agent")?;
    let c =
        crate::readers::Conversation { agent, cwd: src.cwd, id: src.id, account: src.account, file: src.file, ..Default::default() };
    if key(&c) != token || !Path::new(&c.cwd).is_absolute() || !c.file.is_absolute() {
        return Err("Invalid source for this conversation".into());
    }
    let from = crate::remote::place(name, &c.cwd);
    let mut spots: Vec<_> = repo
        .worktrees()?
        .into_iter()
        .map(|w| Spot { path: w.path.to_string_lossy().into_owned(), branch: w.branch.unwrap_or_default(), main: w.main })
        .collect();
    spots.push(Spot { path: from.clone(), branch: src.branch, main: false });
    let (cwd, _) = carry(&spots, &repo.root.to_string_lossy(), &c, &from, None)?;
    println!("Copied thread {} to {cwd}", c.id);
    Ok(())
}

fn open(repo: &mallee_branches::Repo, name: &str, token: &str, folder: &str) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let mut argv = machine::target(name)?.at().prefix();
    if argv.is_empty() {
        return Err("Expected an SSH machine".into());
    }
    let guard = machine::project_guard(&repo.root.to_string_lossy())?;
    let cd = machine::cd(folder)?;
    argv.insert(1, "-t".into());
    argv.push(format!("{}; {cd}; {guard}; exec mallee context resume {}", machine::PATH, crate::remote::quote(token)));
    Err(Command::new(&argv[0]).args(&argv[1..]).exec().to_string())
}

pub fn run(args: &[String]) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    if matches!(args.first().map(String::as_str), Some("--help" | "-h")) {
        println!("{HELP}");
        return Ok(());
    }
    let repo = mallee_branches::Repo::open(Path::new("."))?;
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["brief", agent, task @ ..] if !task.is_empty() && crate::mux::AGENTS.contains(agent) => {
            let task = task.join(" ");
            let message = prepared(".", agent, &task);
            if message != original(&task) { println!("{message}"); }
        }
        ["outcome", id, attempts @ ..] => return trials::record(&repo.common.join("mallee"), id, attempts),
        ["learn", args @ ..] => return discoveries::learn(&repo, args),
        ["discoveries", args @ ..] => return discoveries::run(&repo, args),
        [op @ ("read" | "grep"), args @ ..] => return local::run(&repo, op, args),
        ["export"] => println!("{}", serde_json::to_string(&export(&repo.root.to_string_lossy())).map_err(|e| e.to_string())?),
        [action @ ("source" | "resume"), token] => {
            let (agent, _) = token.split_once('-').ok_or("Invalid thread key")?;
            let all = crate::readers::list(agent, &mallee_threads::thread::folders());
            let c = all.iter().find(|c| key(c) == *token).ok_or("Thread no longer in this project")?;
            if *action == "source" {
                let c = c.clone();
                let branch = repo.here(Path::new(&c.cwd))?.branch.ok_or("Detached worktree")?;
                let source = Source { agent: c.agent.into(), cwd: c.cwd, account: c.account, file: c.file, id: c.id, branch };
                println!("{}", serde_json::to_string(&source).map_err(|e| e.to_string())?);
                return Ok(());
            }
            if all.iter().filter(|other| other.cwd == c.cwd && other.id == c.id).count() != 1 {
                return Err("Ambiguous or missing conversation in this checkout".into());
            }
            return Err(Command::new(crate::executable().map_err(|e| e.to_string())?)
                .current_dir(&c.cwd)
                .args([c.agent, "--thread", &c.id])
                .exec()
                .to_string());
        }
        ["open", name, token] | ["pull", name, token, "--with-files"] => {
            let peers = read(&repo)?;
            let peer = peers.get(*name).ok_or("Machine not connected")?;
            if !peer.data.threads.iter().any(|t| t.key == *token) {
                return Err("Refresh machine context".into());
            }
            return if words[0] == "open" { open(&repo, name, token, &peer.folder) } else { pull(&repo, name, token, &peer.folder) };
        }
        ["show", name, token] => {
            let row =
                rows(read(&repo)?).into_iter().find(|r| r.name == *name && r.thread.key == *token).ok_or("Unknown machine thread")?;
            println!("{}\n{}", row.label(), row.thread.recent);
        }
        [act @ ("connect" | "disconnect" | "refresh"), rest @ ..] if rest.len() <= 1 => {
            let result = update(&repo, act, rest.first().copied());
            for (name, peer) in read(&repo)? {
                println!(
                    "{name} · {} threads · {} memories · {}",
                    peer.data.threads.len(),
                    peer.data.facts.len(),
                    if peer.offline { "offline" } else { "linked" }
                );
            }
            return result;
        }
        ["search"] => return Err("mallee context search <words…>".into()),
        [] | ["list" | "search", ..] => {
            if words.first() == Some(&"search") {
                let archived = crate::kept::ids("archived");
                let local = threads::all();
                for (c, _) in mallee_threads::thread::search_limited(&local, &args[1..], 1) {
                    let tag = if archived.contains(&c.id) { " · archived" } else { "" };
                    println!("{} @local · {}{tag} · {}", c.id, c.agent, c.asked);
                }
            }
            for row in rows(read(&repo)?) {
                let text = format!("{} {}", row.label().to_lowercase(), row.search);
                if words.iter().skip(1).all(|w| text.contains(&w.to_lowercase())) {
                    println!("{} {}", row.thread.key, row.label());
                }
            }
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}
