//! Repository-only claims. The type and paths are the entire contribution, never a transcript.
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
        for c in load(&file)? {
            println!("{}", serde_json::json!({"claim":c,"status":c.status(&tree)}));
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
            claims.push(Claim { id: id.clone(), kind, paths, recipients, revision: tree.head, observed: now(), fingerprint });
            id
        }
        ["rm", id] => {
            let i = claims.iter().position(|c| c.id == *id).ok_or("Unknown discovery")?;
            claims.remove(i).id
        }
        _ => return Err(super::HELP.into()),
    };
    let mut next = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    next.write_all(&serde_json::to_vec(&claims).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    next.persist(file).map_err(|e| e.to_string())?;
    println!("{id}");
    Ok(())
}
