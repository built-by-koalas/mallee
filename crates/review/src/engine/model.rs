//! A review as kept in `.git/mallee-review/reviews/<slug>.json`, field for field
//! writes it. Every struct keeps the fields it does not know (`extra`), so a review read here and written
//! back loses nothing a newer Mallee put in it. Times stay the strings written.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// null read as empty: a list, a map or a string
fn null<'de, D: serde::Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

fn zero(n: &i64) -> bool {
    *n == 0
}
fn empty(s: &str) -> bool {
    s.is_empty()
}
fn no(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Review {
    pub version: i64,
    pub revision: i64,
    #[serde(deserialize_with = "null")]
    pub slug: String,
    pub target: Target,
    #[serde(deserialize_with = "null")]
    pub base: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub head: String,
    #[serde(deserialize_with = "null")]
    pub checkout: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub hosted: String,
    #[serde(deserialize_with = "null")]
    pub files: BTreeMap<String, File>,
    #[serde(deserialize_with = "null")]
    pub threads: Vec<Thread>,
    #[serde(deserialize_with = "null")]
    pub path: Vec<Stop>,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub summary: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub verdict: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub verdict_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checks: Option<PrChecks>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "null")]
    pub gates: BTreeMap<String, Gate>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "null")]
    pub snapshots: BTreeMap<String, String>,
    /// created_at, updated_at, nvim, accepted, next_thread… and whatever a newer Mallee adds
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// What a review is of.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Target {
    #[serde(deserialize_with = "null")]
    pub kind: String,
    #[serde(skip_serializing_if = "empty", deserialize_with = "null")]
    pub revset: String,
    #[serde(skip_serializing_if = "empty", deserialize_with = "null")]
    pub owner: String,
    #[serde(skip_serializing_if = "empty", deserialize_with = "null")]
    pub repo: String,
    #[serde(skip_serializing_if = "zero")]
    pub number: i64,
    #[serde(skip_serializing_if = "empty", deserialize_with = "null")]
    pub title: String,
    #[serde(skip_serializing_if = "empty", deserialize_with = "null")]
    pub body: String,
    #[serde(skip_serializing_if = "empty", deserialize_with = "null")]
    pub worktree: String,
    #[serde(skip_serializing_if = "empty", deserialize_with = "null")]
    pub scope: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    #[serde(deserialize_with = "null")]
    pub status: String,
    pub added: i64,
    pub removed: i64,
    pub read: bool,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub read_at: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub read_hash: String,
    pub stale: bool,
    #[serde(skip_serializing_if = "zero")]
    pub since_added: i64,
    #[serde(skip_serializing_if = "zero")]
    pub since_removed: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Thread {
    #[serde(deserialize_with = "null")]
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub severity: String,
    #[serde(rename = "for", skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub for_: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub file: String,
    #[serde(skip_serializing_if = "zero")]
    pub line: i64,
    #[serde(skip_serializing_if = "zero")]
    pub end_line: i64,
    #[serde(deserialize_with = "null")]
    pub side: String,
    #[serde(rename = "type", deserialize_with = "null")]
    pub kind: String,
    #[serde(deserialize_with = "null")]
    pub state: String,
    pub anchor: Anchor,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub detached_from: String,
    #[serde(skip_serializing_if = "no")]
    pub touched: bool,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub claim: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub check: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub suggest: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub suggest_from: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_at: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "null")]
    pub checks: Vec<Check>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub addressed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<Remote>,
    #[serde(skip_serializing_if = "no")]
    pub pulled: bool,
    #[serde(deserialize_with = "null")]
    pub posts: Vec<Post>,
    /// uid, file_snapshot, pushed_body… and whatever a newer Mallee adds
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Anchor {
    #[serde(deserialize_with = "null")]
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "null")]
    pub before: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "null")]
    pub after: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Post {
    #[serde(deserialize_with = "null")]
    pub author: String,
    #[serde(deserialize_with = "null")]
    pub at: String,
    #[serde(deserialize_with = "null")]
    pub body: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub remote_id: String,
    #[serde(skip_serializing_if = "no")]
    pub agent: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Check {
    #[serde(deserialize_with = "null")]
    pub at: String,
    #[serde(deserialize_with = "null")]
    pub by: String,
    pub passed: bool,
    pub code: i64,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub output: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Remote {
    #[serde(deserialize_with = "null")]
    pub forge: String,
    #[serde(deserialize_with = "null")]
    pub thread_id: String,
    pub resolved: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stop {
    #[serde(deserialize_with = "null")]
    pub id: String,
    #[serde(deserialize_with = "null")]
    pub file: String,
    pub line: i64,
    #[serde(skip_serializing_if = "zero")]
    pub end_line: i64,
    #[serde(deserialize_with = "null")]
    pub side: String,
    pub anchor: Anchor,
    #[serde(deserialize_with = "null")]
    pub why: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub part: String,
    #[serde(skip_serializing_if = "zero")]
    pub lines: i64,
    pub read: bool,
    pub detached: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    #[serde(deserialize_with = "null")]
    pub state: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub note: String,
    #[serde(skip_serializing_if = "String::is_empty", deserialize_with = "null")]
    pub by: String,
    #[serde(deserialize_with = "null")]
    pub at: String,
}

/// A pull request's CI, as `gh` counted it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PrChecks {
    pub passing: i64,
    pub failing: i64,
    pub pending: i64,
    pub skipped: i64,
}

impl Thread {
    /// "github" (pulled from the forge), "agent" or "person"
    pub fn from(&self) -> &'static str {
        const AGENTS: &[&str] = &["claude", "codex", "pi", "opencode", "agy", "grok"];
        match self.posts.first() {
            _ if self.pulled => "github",
            Some(p) if p.agent || AGENTS.contains(&p.author.as_str()) => "agent",
            _ => "person",
        }
    }

    pub fn author(&self) -> &str {
        self.posts.first().map_or("", |p| p.author.as_str())
    }

    pub fn sender(&self) -> String {
        match self.from() {
            "github" => "github".into(),
            "agent" => self.author().into(),
            _ => "you".into(),
        }
    }

    pub fn to(&self, on_forge: bool) -> String {
        let person = self.from() == "person";
        match self.for_.as_str() {
            "me" if !person => self.author().into(),
            "me" => "me".into(),
            f if !f.is_empty() && f != "author" => f.into(),
            _ if !person => "you".into(),
            _ if on_forge => "github".into(),
            _ => "everyone".into(),
        }
    }

    pub fn tray(&self) -> &'static str {
        let from = self.from();
        if self.standing() != "open" {
            "done"
        } else if from == "person" && self.for_ == "me" {
            "just_you"
        } else if from != "person" && self.for_ != "me" && self.for_ != self.author() {
            "for_you"
        } else {
            "going_out"
        }
    }

    pub fn actions(&self, agent: bool) -> Vec<&'static str> {
        match (self.standing(), agent) {
            ("open", true) => vec!["open", "reply", "address"],
            ("open", false) => vec!["open", "reply", "address", "wontfix"],
            ("addressed", true) => vec!["open", "reply", "evidence"],
            ("addressed", false) => vec!["open", "reply", "confirm", "send_back", "evidence"],
            ("resolved" | "wontfix", _) => vec!["open", "reply", "reopen"],
            _ => vec!["open", "reply"],
        }
    }

    pub fn first(&self) -> &str {
        self.posts.first().map_or("", |p| p.body.as_str())
    }

    /// Its state; for one whose line is gone (detached), the state it had with it.
    pub fn standing(&self) -> &str {
        match self.state.as_str() {
            "detached" if self.detached_from.is_empty() => "open",
            "detached" => &self.detached_from,
            state => state,
        }
    }

    /// What was done about it. One whose line is gone stays detached, as only finding the line again ends that.
    pub fn stands(&mut self, as_: &str) {
        let state = if self.state == "detached" { &mut self.detached_from } else { &mut self.state };
        *state = as_.into();
    }

    /// open, or addressed and waiting to be confirmed
    pub fn live(&self) -> bool {
        matches!(self.standing(), "open" | "addressed")
    }
}

impl Stop {
    pub fn covers(&self, file: &str, line: i64) -> bool {
        let end = if self.end_line == 0 { self.line } else { self.end_line };
        self.file == file && line >= self.line && line <= end
    }
}

impl Target {
    pub fn label(&self, root: &str) -> String {
        match self.kind.as_str() {
            "pr" => format!("#{} {}", self.number, self.title).trim().to_string(),
            "range" => short_revset(&self.revset),
            _ if !self.worktree.is_empty() && !same_path(&self.worktree, root) => {
                format!("working tree · {}", self.worktree.trim_end_matches('/').rsplit('/').next().unwrap_or_default())
            }
            _ => "working tree".into(),
        }
    }
}

pub fn same_path(a: &str, b: &str) -> bool {
    let real = |p: &str| std::fs::canonicalize(p).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string());
    real(a) == real(b)
}

/// `main..HEAD` as it is; `feat/a..feat/b` as `a..b` (their shared leading folders dropped)
pub fn short_revset(revset: &str) -> String {
    let sep = if revset.contains("...") { "..." } else { ".." };
    let Some((mut base, mut head)) = revset.split_once(sep) else { return revset.to_string() };
    while let (Some((bf, br)), Some((hf, hr))) = (base.split_once('/'), head.split_once('/')) {
        if bf != hf {
            break;
        }
        (base, head) = (br, hr);
    }
    format!("{base}{sep}{head}")
}

impl Review {
    pub fn here(&self, root: &str) -> bool {
        self.target.kind == "pr" || self.checkout.is_empty() || same_path(&self.checkout, root)
    }

    pub fn open(&self) -> usize {
        self.threads.iter().filter(|t| t.standing() == "open").count()
    }

    pub fn blockers(&self) -> usize {
        self.threads.iter().filter(|t| t.severity == "blocker" && t.standing() == "open").count()
    }

    pub fn to_confirm(&self) -> usize {
        self.threads.iter().filter(|t| t.standing() == "addressed").count()
    }

    pub fn moved(&self) -> usize {
        self.files.values().filter(|f| f.stale).count()
    }

    pub fn read_count(&self) -> (usize, usize) {
        (self.files.values().filter(|f| f.read && !f.stale).count(), self.files.len())
    }

    pub fn stop_progress(&self) -> (usize, usize) {
        (self.path.iter().filter(|s| s.read).count(), self.path.len())
    }

    pub fn threads_on_stop(&self, stop: &Stop) -> usize {
        self.threads.iter().filter(|t| t.live() && stop.covers(&t.file, t.line)).count()
    }

    /// base, head and (for the working tree) its checkout, hashed: what the review is a review of
    pub fn snapshot(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut parts = format!("{}\0{}", self.base, self.head);
        if self.head.is_empty() {
            parts.push('\0');
            parts.push_str(&self.checkout);
        }
        Sha256::digest(parts.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
    }
}

pub fn verdict_label(v: &str) -> &'static str {
    match v {
        "approve" => "approved",
        "changes" => "changes requested",
        "comment" => "commented",
        _ => "no verdict",
    }
}

/// Why a changed file is not one to read line by line, or "" when it is.
pub fn quiet(file: &str, added: i64, removed: i64) -> &'static str {
    const VENDORED: &[&str] = &["node_modules", "vendor", "third_party", "bower_components", ".yarn", ".pnpm-store"];
    const BUILT: &[&str] = &["dist", "target", ".next", ".nuxt", "coverage", "__pycache__", ".venv"];
    const LOCKS: &[&str] = &["package-lock.json", "yarn.lock", "pnpm-lock.yaml", "bun.lockb", "go.sum", "Cargo.lock", "poetry.lock", "uv.lock", "Gemfile.lock", "composer.lock", "Pipfile.lock", "flake.lock"];
    const GENERATED: &[&str] = &[".min.js", ".min.css", ".js.map", ".css.map", ".pb.go", "_pb2.py", ".gen.go", "_generated.go", ".generated.ts", ".snap"];
    let parts: Vec<&str> = file.split('/').collect();
    for dir in &parts[..parts.len() - 1] {
        if VENDORED.contains(dir) {
            return "vendored";
        }
        if BUILT.contains(dir) {
            return "built";
        }
    }
    let base = parts[parts.len() - 1];
    if LOCKS.contains(&base) {
        return "lockfile";
    }
    if GENERATED.iter().any(|s| base.ends_with(s)) || base.starts_with("zz_generated") {
        return "generated";
    }
    if added + removed > 5000 {
        return "too large";
    }
    ""
}
