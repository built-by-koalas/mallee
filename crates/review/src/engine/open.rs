//! A review opened, or opened again, in process: what it is of
//! resolved, its files scanned (those read and changed since marked moved), and every finding and stop moved
//! to where its line is now. A pull request is opened through gh.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use super::model::{File, Review, Target};
use super::store::{Repo, VERSION};
use super::write::{find, intact, lines, now};
use crate::{Error, Result};

fn refuse(message: impl Into<String>) -> Error {
    Error { code: "refused".into(), message: message.into(), fix: String::new() }
}

fn git(dir: &str, args: &[&str]) -> Result<String> {
    let out = Command::new("git").current_dir(dir).args(args).output().map_err(|e| refuse(format!("git: {e}")))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(refuse(String::from_utf8_lossy(&out.stderr).trim().to_string()))
}

/// git's -z output, split on NUL
fn zero(dir: &str, args: &[&str]) -> Result<Vec<String>> {
    Ok(git(dir, args)?.split('\0').filter(|s| !s.is_empty()).map(String::from).collect())
}

fn rev(dir: &str, name: &str) -> Result<String> {
    Ok(git(dir, &["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")])?.trim().to_string())
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || "._-".contains(c) {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

impl Target {
    pub fn slug(&self) -> String {
        let scoped = |base: String| if self.scope.is_empty() { base } else { format!("{base}_{}", self.scope) };
        match self.kind.as_str() {
            "pr" => format!("pr_{}_{}_{}", slugify(&self.owner), slugify(&self.repo), self.number),
            "range" => scoped(format!("range_{}", slugify(&self.revset))),
            _ => scoped("worktree".into()),
        }
    }
}

impl Repo {
    /// A linked worktree's own name and hash, so each worktree's working-tree review is its own.
    fn scope(&self) -> String {
        if super::model::same_path(&self.git_dir, &self.common) {
            return String::new();
        }
        use sha2::Digest;
        let name = Path::new(&self.git_dir).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let sum: String = sha2::Sha256::digest(name.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect();
        format!("{}-{sum}", slugify(&name))
    }

    /// What a revset (or nothing: the working tree) is of: the target, its base and head.
    pub(crate) fn resolve(&self, revset: Option<&str>) -> Result<(Target, String, String)> {
        let Some(revset) = revset.filter(|r| !r.is_empty()) else {
            let head = rev(&self.root, "HEAD")?;
            return Ok((Target { kind: "worktree".into(), worktree: self.root.clone(), scope: self.scope(), ..Target::default() }, head, String::new()));
        };
        let sep = if revset.contains("...") { "..." } else { ".." };
        let (left, right) = revset.split_once(sep).unwrap_or((revset, "HEAD"));
        let or_head = |s: &str| if s.is_empty() { "HEAD".to_string() } else { s.to_string() };
        let (left, right) = (or_head(left), or_head(right));
        let reach = |r: &str| rev(&self.root, r).map_err(|_| refuse(format!("`{r}` could not be reached here — fetch it, or make a worktree for it")));
        let head = reach(&right)?;
        let mut base = reach(&left)?;
        if sep == "..." && let Ok(m) = git(&self.root, &["merge-base", &base, &head]) {
            base = m.trim().to_string();
        }
        let mut target = Target { kind: "range".into(), revset: revset.into(), ..Target::default() };
        // a range of HEAD (or relative to it) is of this worktree
        let scoped = revset.split(sep).any(|p| p.is_empty() || p == "HEAD" || p == "@" || p.starts_with("HEAD~") || p.starts_with("HEAD^") || p.starts_with("HEAD@") || p.starts_with("@~") || p.starts_with("@^") || p.starts_with("@{"));
        if scoped {
            target.worktree = self.root.clone();
            target.scope = self.scope();
        }
        Ok((target, base, head))
    }

    /// The branch reviews compare against: mallee.review-base, else origin's HEAD, else main, master, trunk or develop.
    pub fn base_branch(&self) -> String {
        let cfg = |k: &str| git(&self.root, &["config", "--get", k]).map(|o| o.trim().to_string()).unwrap_or_default();
        let set = cfg("mallee.review-base");
        if !set.is_empty() {
            return set;
        }
        if let Ok(o) = git(&self.root, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]) && !o.trim().is_empty() {
            return o.trim().to_string();
        }
        ["main", "master", "trunk", "develop"].into_iter().find(|n| rev(&self.root, n).is_ok()).unwrap_or_default().to_string()
    }

    /// What `mallee review open` with no range reviews: the working tree, or `<base>..HEAD` when mallee.review-default is "branch".
    pub fn default_revset(&self) -> Option<String> {
        let wants = git(&self.root, &["config", "--get", "mallee.review-default"]).is_ok_and(|o| o.trim() == "branch");
        let branch = git(&self.root, &["rev-parse", "--abbrev-ref", "HEAD"]).map(|o| o.trim().to_string()).unwrap_or_default();
        let base = self.base_branch();
        (wants && !base.is_empty() && base != branch).then(|| format!("{base}..HEAD"))
    }

    /// Refresh an existing working-tree review without changing the person's current review.
    pub fn refresh_worktree(&self, slug: &str) -> Result<()> {
        let (target, base, _) = self.resolve(None)?;
        if target.slug() != slug { return Err(refuse("This review belongs to a different checkout")); }
        self.update(Some(slug), |r| {
            r.base = base;
            r.checkout = self.root.clone();
            r.refresh(self)?;
            r.reanchor(self);
            Ok(())
        })
    }

    /// `mallee review open` (a range, or the working tree): read or made, refreshed, re-anchored, written; this worktree's current.
    pub fn open_review(&self, revset: Option<&str>) -> Result<String> {
        let (target, base, head) = self.resolve(revset)?;
        let slug = self.opened(target, base, head)?;
        let dir = Path::new(&self.git_dir).join("mallee-review");
        std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join("current"), format!("{slug}\n"))).map_err(|e| refuse(e.to_string()))?;
        Ok(slug)
    }

    /// A review of its own by `name`, with nothing in it, whatever else reviews the same commits. This worktree's
    /// current review stays.
    pub fn open_fresh(&self, revset: Option<&str>, name: &str) -> Result<String> {
        let (mut target, base, head) = self.resolve(revset)?;
        target.scope = if target.scope.is_empty() { slugify(name) } else { format!("{}_{}", target.scope, slugify(name)) };
        if self.read(&target.slug()).is_ok() { return Err(refuse(format!("there is already a review {}", target.slug()))); }
        self.opened(target, base, head)
    }

    fn opened(&self, target: Target, base: String, head: String) -> Result<String> {
        let slug = target.slug();
        self.locked(|| {
            let mut r = match self.read(&slug) {
                Ok(mut r) => {
                    r.extra.remove("archived_at");
                    r
                }
                Err(_) => {
                    let mut r = Review { version: VERSION, ..Review::default() };
                    let at = now();
                    r.extra.insert("created_at".into(), at.into());
                    r.extra.insert("next_thread".into(), 0.into());
                    r.extra.insert("next_stop".into(), 0.into());
                    r
                }
            };
            (r.target, r.base, r.head, r.checkout, r.slug) = (target, base, head, self.root.clone(), slug.clone());
            r.refresh(self)?;
            r.reanchor(self);
            r.touch();
            self.write(&slug, &r)
        })?;
        Ok(slug)
    }
}

impl Review {
    fn rev_args(&self) -> Vec<&str> {
        if self.head.is_empty() { vec![&self.base] } else { vec![&self.base, &self.head] }
    }

    /// The changed files as git says them now (with untracked ones, on a working tree).
    pub fn scan(&self, repo: &Repo) -> Result<HashMap<String, File>> {
        let mut found = HashMap::new();
        let with = |pre: &[&'static str]| pre.iter().copied().chain(self.rev_args()).collect::<Vec<_>>();
        let status = zero(&repo.root, &with(&["diff", "--name-status", "-z", "--no-renames"]))?;
        for pair in status.chunks(2) {
            if let [s, path] = pair {
                found.insert(path.clone(), File { status: s[..1].to_string(), ..File::default() });
            }
        }
        for row in zero(&repo.root, &with(&["diff", "--numstat", "-z", "--no-renames"]))? {
            let parts: Vec<&str> = row.splitn(3, '\t').collect();
            if let [a, d, path] = parts[..] && let Some(f) = found.get_mut(path) {
                (f.added, f.removed) = (a.parse().unwrap_or(0), d.parse().unwrap_or(0));
            }
        }
        if self.head.is_empty() {
            for path in zero(&repo.root, &["ls-files", "-z", "--others", "--exclude-standard"])? {
                if let Ok(body) = std::fs::read_to_string(Path::new(&self.checkout).join(&path)) {
                    found.insert(path, File { status: "A".into(), added: lines(&body).len() as i64, ..File::default() });
                }
            }
        }
        Ok(found)
    }

    /// Refresh: files as scanned; one read whose text changed since is marked moved, with how much.
    pub fn refresh(&mut self, repo: &Repo) -> Result<()> {
        let found = self.scan(repo)?;
        self.files.retain(|p, _| found.contains_key(p));
        for (path, scanned) in found {
            let digest = self.digest(repo, &path);
            let since = |at: &str| self.since(repo, at, &path);
            let entry = self.files.get(&path).cloned().unwrap_or_default();
            let mut e = File { status: scanned.status, added: scanned.added, removed: scanned.removed, stale: false, since_added: 0, since_removed: 0, ..entry };
            if e.read && !e.read_hash.is_empty() && e.read_hash != digest {
                e.stale = true;
                (e.since_added, e.since_removed) = since(&e.read_at);
            }
            self.files.insert(path, e);
        }
        Ok(())
    }

    fn digest(&self, repo: &Repo, path: &str) -> String {
        use sha2::Digest;
        match self.content_bytes(repo, path, "new") {
            Ok(body) => sha2::Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect(),
            Err(_) => String::new(),
        }
    }

    fn since(&self, repo: &Repo, at: &str, path: &str) -> (i64, i64) {
        if at.is_empty() || self.head.is_empty() {
            return (0, 0);
        }
        let rows = zero(&repo.root, &["diff", "--numstat", "-z", "--no-renames", at, &self.head, "--", path]).unwrap_or_default();
        rows.iter().find_map(|row| match row.splitn(3, '\t').collect::<Vec<_>>()[..] {
            [a, d, _] => Some((a.parse().unwrap_or(0), d.parse().unwrap_or(0))),
            _ => None,
        }).unwrap_or((0, 0))
    }

    /// A file marked read (as of the head and its text now), or not.
    pub fn mark_read(&mut self, repo: &Repo, path: &str, read: bool) -> Result<()> {
        let (head, digest) = (self.head.clone(), if read { self.digest(repo, path) } else { String::new() });
        let e = self.files.get_mut(path).ok_or_else(|| refuse(format!("`{path}` is not one of the changed files — `mallee review files` lists them")))?;
        (e.read, e.stale, e.since_added, e.since_removed) = (read, false, 0, 0);
        (e.read_at, e.read_hash) = if read { (head, digest) } else { (String::new(), String::new()) };
        self.touch();
        Ok(())
    }

    /// Reanchor: each finding and stop moved to where its line is now (each file read once); one whose
    /// line is gone is detached, and comes back when it is found again.
    pub fn reanchor(&mut self, repo: &Repo) {
        let mut cache: HashMap<(String, String), Option<Vec<String>>> = HashMap::new();
        let mut text = |r: &Review, file: &str, side: &str| -> Option<Vec<String>> {
            cache.entry((file.into(), side.into())).or_insert_with(|| r.content(repo, file, side).ok().map(|t| if t.is_empty() { vec![] } else { lines(&t) })).clone()
        };
        for i in 0..self.threads.len() {
            let (file, side, line) = (self.threads[i].file.clone(), self.threads[i].side.clone(), self.threads[i].line);
            if file.is_empty() || line == 0 {
                continue;
            }
            let Some(body) = text(self, &file, &side) else { continue };
            let t = &mut self.threads[i];
            let at = if body.is_empty() { 0 } else { find(&body, &t.anchor, t.line) };
            if at == 0 {
                if t.state != "detached" {
                    t.detached_from = std::mem::replace(&mut t.state, "detached".into());
                }
                continue;
            }
            if t.end_line >= t.line { t.end_line += at - t.line; }
            t.line = at;
            t.touched = !(t.anchor.before.is_empty() && t.anchor.after.is_empty()) && !intact(&body, at, &t.anchor);
            if t.state == "detached" {
                t.state = std::mem::take(&mut t.detached_from);
                if t.state.is_empty() {
                    t.state = "open".into();
                }
            }
        }
        for i in 0..self.path.len() {
            let (file, side) = (self.path[i].file.clone(), self.path[i].side.clone());
            let body = text(self, &file, &side).filter(|b| !b.is_empty());
            let s = &mut self.path[i];
            match body.map(|b| find(&b, &s.anchor, s.line)) {
                Some(at) if at > 0 => (s.line, s.detached) = (at, false),
                _ => s.detached = true,
            }
        }
    }
}
