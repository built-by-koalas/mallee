//! Where reviews are kept and how one is read: `<git common dir>/mallee-review/reviews/<slug>.json`, shared by every
//! worktree of the repository, and `<git dir>/mallee-review/current` naming this worktree's current one.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::model::{Review, same_path};
use crate::{Error, Result};

/// The review file format this engine reads and writes; a newer one is refused.
pub const VERSION: i64 = 1;

fn refuse(message: impl Into<String>, fix: &str) -> Error {
    Error { code: "refused".into(), message: message.into(), fix: fix.into() }
}

// A revset used as a label can itself contain @.
fn pinned(name: &str) -> Option<(&str, &str)> {
    name.split_once('@').filter(|(_, at)| at.len() == 64 && at.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A repository as the review sees it: its worktree's top, the git dir shared by all its worktrees, its own git dir.
#[derive(Debug, Clone)]
pub struct Repo {
    pub root: String,
    pub common: String,
    pub git_dir: String,
}

impl Repo {
    pub fn open(dir: &Path) -> Result<Repo> {
        let out = Command::new("git")
            .current_dir(dir)
            .args(["rev-parse", "--show-toplevel", "--path-format=absolute", "--git-common-dir", "--git-dir"])
            .output()
            .map_err(|e| refuse(format!("git: {e}"), ""))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut lines = text.lines();
        match (out.status.success(), lines.next(), lines.next(), lines.next()) {
            (true, Some(root), Some(common), Some(git_dir)) => Ok(Repo { root: root.into(), common: common.into(), git_dir: git_dir.into() }),
            _ => Err(refuse("not a git repository", "run this inside one")),
        }
    }

    /// The main checkout (where `.mallee/` is read from): the folder holding the shared `.git`, else this one.
    pub fn main_checkout(&self) -> String {
        let common = Path::new(&self.common);
        if common.file_name().is_some_and(|n| n == ".git") {
            return common.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        }
        self.root.clone()
    }

    pub fn reviews(&self) -> PathBuf {
        Path::new(&self.common).join("mallee-review").join("reviews")
    }

    pub fn path(&self, slug: &str) -> PathBuf {
        self.reviews().join(format!("{slug}.json"))
    }

    /// Every review's slug, sorted.
    pub fn slugs(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(self.reviews()).into_iter().flatten().flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(String::from))
            .collect();
        out.sort();
        out
    }

    pub fn read(&self, name: &str) -> Result<Review> {
        let pin = pinned(name);
        let slug = pin.map_or(name, |(slug, _)| slug);
        let body = match std::fs::read(self.path(slug)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error { code: "not_found".into(), message: format!("no review called `{slug}` — run `mallee review open` first"), fix: String::new() })
            }
            Err(e) => return Err(refuse(e.to_string(), "")),
        };
        let probe: serde_json::Value = serde_json::from_slice(&body).map_err(|e| refuse(e.to_string(), ""))?;
        let version = probe["version"].as_i64().unwrap_or(0);
        if version > VERSION {
            return Err(refuse(format!("`{slug}` was written by a newer Mallee (version {version}); upgrade"), ""));
        }
        if version < 1 {
            return Err(refuse(format!("`{slug}` is not a review Mallee wrote"), ""));
        }
        let mut r: Review = serde_json::from_value(probe).map_err(|e| refuse(e.to_string(), ""))?;
        r.slug = slug.to_string();
        if let Some((_, at)) = pin && r.snapshot() != at {
            return Err(refuse("review changed since this task started", "stop and request a fresh pass or fix"));
        }
        Ok(r)
    }

    /// The review a verb means: the one named (a slug, or the label `mallee review list` prints), else `MALLEE_REVIEW`, else
    /// this worktree's current one, else the first kept for this worktree.
    pub fn slug_for(&self, named: Option<&str>) -> Result<String> {
        if let Some(name) = named {
            return Ok(self.by_name(name));
        }
        if let Ok(slug) = std::env::var("MALLEE_REVIEW") && !slug.is_empty() {
            return Ok(slug);
        }
        let current = std::fs::read_to_string(Path::new(&self.git_dir).join("mallee-review").join("current")).unwrap_or_default();
        if !current.trim().is_empty() {
            return Ok(current.trim().to_string());
        }
        self.slugs().into_iter().find(|s| self.read(s).is_ok_and(|r| r.here(&self.root))).ok_or_else(|| refuse("no review open here", "`mallee review open` starts one"))
    }

    /// This worktree's own review for a reader beside it: its current one, else the first opened in it. Never
    /// `MALLEE_REVIEW`'s, nor one opened in another checkout. None when it has none.
    pub fn checkout_review(&self) -> Result<Option<Review>> {
        let current = std::fs::read_to_string(Path::new(&self.git_dir).join("mallee-review").join("current")).unwrap_or_default();
        if !current.trim().is_empty() {
            match self.read(current.trim()) {
                Err(e) if e.code == "not_found" => {}
                read => return read.map(Some),
            }
        }
        Ok(self.slugs().into_iter().filter_map(|s| self.read(&s).ok()).find(|r| same_path(&r.checkout, &self.root)))
    }

    fn by_name(&self, name: &str) -> String {
        if pinned(name).is_some() || self.read(name).is_ok() {
            return name.to_string();
        }
        let mut found = None;
        for slug in self.slugs() {
            let Ok(r) = self.read(&slug) else { continue };
            if r.target.label(&self.root) != name && r.target.revset != name {
                continue;
            }
            if r.here(&self.root) {
                return slug;
            }
            found.get_or_insert(slug);
        }
        found.unwrap_or_else(|| name.to_string())
    }

    /// `.mallee/gates.md`'s checks: `- name: what must hold`, one a line.
    pub fn gate_checks(&self) -> Vec<(String, String)> {
        let body = std::fs::read_to_string(Path::new(&self.main_checkout()).join(".mallee/gates.md")).unwrap_or_default();
        body.split('\n').filter_map(gate_line).collect()
    }
}

/// One `- name: what` line (also `* **name**: what`).
fn gate_line(line: &str) -> Option<(String, String)> {
    let rest = line.trim_start().strip_prefix(['-', '*'])?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("**").unwrap_or(rest);
    let (name, text) = rest.split_once(':')?;
    let name = name.trim_end().strip_suffix("**").unwrap_or(name.trim_end()).trim();
    let text = text.trim();
    (!name.is_empty() && !name.contains('*') && !text.is_empty()).then(|| (name.to_string(), text.to_string()))
}

#[cfg(test)]
mod tests {
    use super::gate_line;

    #[test]
    fn gate_lines_are_read_as_go_reads_them() {
        assert_eq!(gate_line("- tests: every verb has one"), Some(("tests".into(), "every verb has one".into())));
        assert_eq!(gate_line("  * **docs** : README says it  "), Some(("docs".into(), "README says it".into())));
        assert_eq!(gate_line("-tests: no space"), None);
        assert_eq!(gate_line("# Gates"), None);
        assert_eq!(gate_line("- no colon here"), None);
    }
}
