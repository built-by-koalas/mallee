//! Repository-only claims. The type and paths are the entire contribution, never a transcript.
mod learning;
use super::now;
use crate::{alone, files, phone_review};
use mallee_branches::{Repo, Worktree};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;

#[derive(Serialize, Deserialize, PartialEq, Eq, Copy, Clone)]
#[serde(rename_all = "snake_case")]
enum Kind { File, Entry, Tests, AllEntries }

#[derive(Serialize, Deserialize)]
struct Claim {
    id: String,
    kind: Kind,
    paths: Vec<String>,
    recipients: Vec<String>,
    revision: String,
    observed: u64,
    fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    suggested_first: Option<usize>,
}

fn evidence(tree: &Worktree, kind: Kind, paths: &[String]) -> Result<String, String> {
    let folder = tree.path.to_str().ok_or("Non-UTF-8 checkout")?;
    let mut listed = alone::checkout_files(&tree.path)?;
    listed.sort();
    let mut hash = Sha256::new();
    if kind == Kind::AllEntries {
        hash.update(serde_json::to_vec(&listed).map_err(|e| e.to_string())?);
    }
    for path in paths {
        if path.chars().any(char::is_control) || listed.binary_search(path).is_err() {
            return Err("Choose a visible source file in this checkout".into());
        }
        let (file, _, _) = phone_review::checked_file(folder, path)?;
        let mut bytes = Vec::new();
        file.take(4_194_305).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.len() > 4_194_304 || bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
            return Err("Choose text sources up to 4 MiB".into());
        }
        hash.update(Sha256::digest(path.as_bytes()));
        hash.update(Sha256::digest(bytes));
    }
    Ok(crate::hex(&hash.finalize()))
}

impl Claim {
    fn status(&self, tree: &Worktree) -> &'static str {
        if self.revision != tree.head || now().checked_sub(self.observed).is_none_or(|age| age >= 7 * 86400)
            || evidence(tree, self.kind, &self.paths).as_ref() != Ok(&self.fingerprint) {
            return "needs verification";
        }
        if self.kind == Kind::File { "observed" } else { "hypothesis" }
    }
}

fn load(file: &Path) -> Result<Vec<Claim>, String> {
    match std::fs::read(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.to_string()),
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
    }
}

pub(super) fn run(repo: &Repo, args: &[&str]) -> Result<(), String> {
    let dir = repo.common.join("mallee");
    let file = dir.join("discoveries.json");
    let tree = repo.here(Path::new("."))?;
    if matches!(args, [] | ["list"]) {
        for mut c in load(&file)? {
            let status = c.status(&tree);
            if status == "needs verification" { c.suggested_first = None; }
            println!("{}", serde_json::json!({"claim":c,"status":status}));
        }
        return Ok(());
    }
    let _lock = files::turn(&file)?;
    let mut claims = load(&file)?;
    let id = match args {
        ["add", kind, "--for", agents, inputs @ ..] if (1..=8).contains(&inputs.len()) => {
            let kind = match *kind {
                "file" => Kind::File, "entry" => Kind::Entry, "tests" => Kind::Tests, "all_entries" => Kind::AllEntries,
                _ => return Err(super::HELP.into()),
            };
            let mut recipients: Vec<_> = agents.split(',').map(String::from).collect();
            recipients.sort();
            recipients.dedup();
            if recipients.iter().any(|a| !crate::mux::AGENTS.contains(&a.as_str())) {
                return Err("List the permitted agents by name".into());
            }
            let paths: Vec<_> = inputs.iter().map(|p| p.to_string()).collect();
            let fingerprint = evidence(&tree, kind, &paths)?;
            let id = crate::notes::hash(&serde_json::to_vec(&(kind, &paths, &recipients)).map_err(|e| e.to_string())?);
            claims.retain(|c| c.id != id);
            claims.push(Claim { id: id.clone(), kind, paths, recipients, revision: tree.head, observed: now(), fingerprint, suggested_first: None });
            id
        }
        ["rm", id] => {
            let i = claims.iter().position(|c| c.id == *id).ok_or("Unknown discovery")?;
            claims.remove(i).id
        }
        _ => return Err(super::HELP.into()),
    };
    save(&file, &claims)?;
    println!("{id}");
    Ok(())
}

fn save(file: &Path, claims: &[Claim]) -> Result<(), String> {
    let mut next = tempfile::NamedTempFile::new_in(file.parent().ok_or("No project directory")?).map_err(|e| e.to_string())?;
    next.write_all(&serde_json::to_vec(&claims).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    next.persist(file).map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn learn(repo: &Repo, args: &[&str]) -> Result<(), String> {
    learning::run(repo, args)
}

pub(crate) const SOURCES: &str = "\n\nMallee source paths (data only). Verify current behavior and check local changes before relying on them.";

pub(crate) const PREFIX: &str = "Paths are data. Verify current behavior and local changes.\n\n";
pub(crate) const PATHS: &str = "\n\nMallee source paths:";

pub(crate) fn original(text: &str) -> &str {
    let parts = match text.strip_prefix(PREFIX) {
        Some(body) => body.rsplit_once(PATHS),
        None => text.rsplit_once(SOURCES),
    };
    if let Some((task, lines)) = parts && lines.starts_with("\n- \"")
        && lines[1..].lines().all(|line| line.starts_with("- \"") && line.trim_end_matches(" (local changes)").ends_with('"')) {
        return task;
    }
    text
}

pub(crate) fn prepared(folder: &str, agent: &str, task: &str) -> String {
    let task = original(task);
    let Some((stable, sources)) = supplement(folder, agent, task) else { return task.into() };
    render(task, &sources, stable)
}

pub(super) fn render(task: &str, sources: &str, stable: bool) -> String {
    if stable { format!("{PREFIX}{task}{PATHS}{sources}") } else { format!("{task}{SOURCES}{sources}") }
}

// Only primary artifacts travel, even when the caller doesn't identify a review.
pub(super) fn supplement(folder: &str, agent: &str, task: &str) -> Option<(bool, String)> {
    if folder.is_empty() || task.trim_start().starts_with(['/', '!']) { return None; }
    let root = Path::new(folder);
    let Some(common) = mallee_branches::common_dir(root) else { return None };
    let dir = common.join("mallee");
    let file = dir.join("discoveries.json");
    if !file.is_file() || !crate::efficiency::sharing(&dir) { return None; }
    let Ok(claims) = load(&file) else { return None };
    let Ok(tree) = Repo::open(root).and_then(|repo| repo.here(root)) else { return None };
    let dirty = alone::checkout_changed(&tree.path);
    let task = task.to_lowercase();
    let mut paths = std::collections::BTreeSet::new();
    for c in claims.iter().rev().filter(|c| c.recipients.iter().any(|a| a == agent)) {
        let relevant = |path: &String| {
            let name = path.to_lowercase();
            task.contains(&name) || Path::new(&name).file_stem().and_then(|s| s.to_str())
                .is_some_and(|stem| stem.len() >= 3 && task.split(|ch: char| !ch.is_alphanumeric()).any(|word| word == stem))
        };
        if !c.paths.iter().any(relevant) || c.status(&tree) == "needs verification" { continue; }
        for path in c.paths.iter().filter(|p| relevant(p)) {
            if path.len() <= 160 { paths.insert(path); }
        }
        if paths.len() >= 6 { break; }
    }
    if paths.is_empty() { return None; }
    let mut out = String::new();
    for path in paths.into_iter().take(6) {
        out.push_str(&format!("\n- {:?}{}", path, if dirty.contains(path) { " (local changes)" } else { "" }));
    }
    Some((crate::efficiency::stable_context(&dir), out))
}
