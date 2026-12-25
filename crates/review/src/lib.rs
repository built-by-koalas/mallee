//! Mallee's code review: a review's state, files, findings and reading path as types, and each verb as a call.
//!
//! The calls run the review engine in process (`engine`): they read and write the review files under one
//! lock, so the terminal app, `mallee review` and an agent work side by side.
//! It knows nothing of who uses it: an editor, a terminal app, a window.
//!
//! The calls act as the person, never as an agent: a verb refused to agents (resolve, verdict, apply)
//! works from a person's interface run inside an agent's shell.

pub mod cli;
pub mod engine;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

/// What the review said when it refused or failed: its message, and how to fix it when it says.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    /// the review's code for it (`not_found`, `refused`…); empty when it could not run at all
    pub code: String,
    pub message: String,
    pub fix: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)?;
        if !self.fix.is_empty() {
            write!(f, " ({})", self.fix)?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn fail(message: impl Into<String>) -> Error {
    Error { code: String::new(), message: message.into(), fix: String::new() }
}

/// null read as the type's empty value: the review file has null for an empty list or an absent string
fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> std::result::Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// A review's state: what it is of, its files, its findings, its reading path, its verdict and gates.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(deserialize_with = "nullable")]
    pub slug: String,
    #[serde(deserialize_with = "nullable")]
    pub label: String,
    #[serde(deserialize_with = "nullable")]
    pub root: String,
    /// where its files are read (a pull request's own checkout), else the repository's
    #[serde(deserialize_with = "nullable")]
    pub checkout: String,
    #[serde(deserialize_with = "nullable")]
    pub head: String,
    #[serde(deserialize_with = "nullable")]
    pub base: String,
    /// what it is about, written for the person about to read it (`mallee review summary -m`)
    #[serde(deserialize_with = "nullable")]
    pub summary: String,
    #[serde(deserialize_with = "nullable")]
    pub target: Target,
    #[serde(deserialize_with = "nullable")]
    pub files: Vec<File>,
    #[serde(deserialize_with = "nullable")]
    pub threads: Vec<Thread>,
    #[serde(deserialize_with = "nullable")]
    pub path: Vec<Stop>,
    #[serde(deserialize_with = "nullable")]
    pub verdict: Verdict,
    #[serde(deserialize_with = "nullable")]
    pub gates: Vec<Gate>,
}

/// What a review is of: the working tree, a range of commits, or a pull request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Target {
    /// worktree, range or pr
    #[serde(deserialize_with = "nullable")]
    pub kind: String,
    pub number: Option<u64>,
    #[serde(deserialize_with = "nullable")]
    pub revset: String,
    #[serde(deserialize_with = "nullable")]
    pub worktree: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    pub path: String,
    /// git's letter: M, A, D, R
    #[serde(deserialize_with = "nullable")]
    pub status: String,
    pub added: u64,
    pub removed: u64,
    /// its findings
    pub threads: u64,
    pub read: bool,
    /// changed since it was read
    pub stale: bool,
}

/// A finding and what was said on it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thread {
    pub id: String,
    pub file: String,
    #[serde(deserialize_with = "nullable")]
    pub line: u64,
    pub end_line: Option<u64>,
    /// old or new
    #[serde(deserialize_with = "nullable")]
    pub side: String,
    /// open, addressed, resolved, wontfix or detached
    pub state: String,
    /// its state, or for a detached one the state it had with its line
    #[serde(deserialize_with = "nullable")]
    pub standing: String,
    /// the line it was written on, as it was
    #[serde(deserialize_with = "nullable")]
    pub anchor_text: String,
    /// issue, suggestion, note, praise or question
    #[serde(rename = "type", deserialize_with = "nullable")]
    pub kind: String,
    #[serde(deserialize_with = "nullable")]
    pub severity: String,
    /// its first words
    #[serde(deserialize_with = "nullable")]
    pub first: String,
    #[serde(deserialize_with = "nullable")]
    pub posts: Vec<Post>,
    /// the lines it suggests in place of its own
    #[serde(deserialize_with = "nullable")]
    pub suggest: String,
    /// who it is for as kept ("" everyone, "author", "me", an agent's name)
    #[serde(rename = "for", deserialize_with = "nullable")]
    pub for_: String,
    /// who it is from and for as the person reading says it ("you", an agent's name, "github"…)
    #[serde(deserialize_with = "nullable")]
    pub sender: String,
    #[serde(deserialize_with = "nullable")]
    pub to: String,
    /// where it sits for the person: for_you, going_out, just_you, done
    #[serde(deserialize_with = "nullable")]
    pub tray: String,
    /// what can be done with it now, by whom is asking (): open, reply, address, wontfix,
    /// confirm (`resolve`), send_back (`reopen`, saying why), evidence, reopen
    #[serde(deserialize_with = "nullable")]
    pub actions: Vec<String>,
    /// an agent can be handed it (an issue or a suggestion, open)
    pub fixable: bool,
    /// a claimed fix with its diff kept (`evidence`)
    pub has_evidence: bool,
    /// the command it carries (`check`), and whether it passed when last run
    #[serde(deserialize_with = "nullable")]
    pub check: String,
    pub check_passed: Option<bool>,
    /// where it is on GitHub, when it is (posted there, or pulled from it); its shape is GitHub's
    pub remote: Option<serde_json::Value>,
}

#[test]
fn a_checkouts_review_is_its_own_through_links_and_stale_pointers() {
    let top = std::env::temp_dir().join(format!("mallee-review-checkout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&top);
    std::fs::create_dir_all(&top).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(&top).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-qb", "main", "r"]);
    for n in ["one", "two"] {
        std::fs::write(top.join("r/a.txt"), n).unwrap();
        git(&["-C", "r", "add", "."]);
        git(&["-C", "r", "commit", "-qm", n]);
    }
    git(&["-C", "r", "worktree", "add", "-qb", "fix", "../w"]);
    Reviews::at(top.join("r")).open(&Open::Range("HEAD~1..HEAD".into())).unwrap();
    assert!(Reviews::at(top.join("w")).checkout_state().unwrap().is_none(), "the main checkout's review is not this one's");
    std::fs::write(top.join("w/a.txt"), "three").unwrap();
    git(&["-C", "w", "commit", "-qam", "three"]);
    #[cfg(unix)]
    std::os::unix::fs::symlink(top.join("w"), top.join("link")).unwrap();
    let opened = if cfg!(unix) { top.join("link") } else { top.join("w") };
    let slug = Reviews::at(&opened).open(&Open::Range("main..HEAD".into())).unwrap().slug;
    let gitdir = String::from_utf8(std::process::Command::new("git").args(["rev-parse", "--absolute-git-dir"]).current_dir(top.join("w")).output().unwrap().stdout).unwrap();
    std::fs::write(Path::new(gitdir.trim()).join("mallee-review/current"), "gone").unwrap();
    assert_eq!(Reviews::at(top.join("w")).checkout_state().unwrap().map(|s| s.slug), Some(slug));
    let _ = std::fs::remove_dir_all(top);
}

#[test]
fn a_finding_whose_line_changed_stands_as_it_did_and_can_be_fixed() {
    let top = std::env::temp_dir().join(format!("mallee-review-outdated-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&top);
    std::fs::create_dir_all(&top).unwrap();
    let write = |line: &str| std::fs::write(top.join("a.txt"), format!("one\n{line}\nthree\n")).unwrap();
    write("two");
    for args in [&["init", "-qb", "main"][..], &["add", "."], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "a"]] {
        assert!(std::process::Command::new("git").args(args).current_dir(&top).status().unwrap().success());
    }
    write("corn");
    let on = Reviews::at(&top);
    on.open(&Open::Worktree).unwrap();
    for words in ["first", "second"] {
        on.add(&Add { file: "a.txt".into(), line: 2, kind: Some("issue".into()), body: words.into(), ..Default::default() }).unwrap();
    }
    on.resolve("t2").unwrap();
    write("maize");
    let state = on.open(&Open::Worktree).unwrap();
    let is = |t: &Thread| (t.state.clone(), t.standing.clone(), t.tray == "done", t.fixable);
    assert_eq!(is(&state.threads[0]), ("detached".into(), "open".into(), false, true));
    assert_eq!(is(&state.threads[1]), ("detached".into(), "resolved".into(), true, false));
    assert_eq!((state.verdict.open, state.files[0].threads), (1, 1), "one settled is not open again");
    let task = on.fix(&[]).unwrap();
    assert!(task.contains("t1 (a.txt:2)") && !task.contains("t2 (") && task.ends_with("a.txt:2 as it was (> its line):\n```\n  one\n> corn\n  three\n```"), "{task}");
    // Settled or opened again its line is still gone, and is said to be.
    on.reopen("t2").unwrap();
    on.resolve("t1").unwrap();
    let state = on.state().unwrap();
    assert_eq!((is(&state.threads[0]).0, is(&state.threads[0]).1), ("detached".into(), "resolved".into()));
    assert_eq!((is(&state.threads[1]).0, is(&state.threads[1]).1), ("detached".into(), "open".into()));
    on.reopen("t1").unwrap();
    on.resolve("t2").unwrap();
    on.address("t1", "it is maize now").unwrap();
    let state = on.open(&Open::Worktree).unwrap();
    assert_eq!((state.threads[0].standing.as_str(), state.verdict.open, state.verdict.confirm), ("addressed", 0, 1));
    // sent back and claimed again, it is still about the line it was written on, not the one that has its number
    on.send_back("t1", "maize is corn").unwrap();
    on.address("t1", "said so").unwrap();
    on.send_back("t1", "where?").unwrap();
    let state = on.open(&Open::Worktree).unwrap();
    let t = &state.threads[0];
    assert_eq!((t.state.as_str(), t.standing.as_str(), t.anchor_text.as_str()), ("detached", "open", "corn"));
    // and on it again once it is back, wherever that is
    std::fs::write(top.join("a.txt"), "zero\none\ncorn\nthree\n").unwrap();
    let state = on.open(&Open::Worktree).unwrap();
    assert_eq!((state.threads[0].state.as_str(), state.threads[0].line), ("open", 3));
    let _ = std::fs::remove_dir_all(top);
}

#[test]
fn a_general_finding_does_not_hide_the_reviews_line_findings() {
    let state: State = serde_json::from_str(r#"{"threads":[{"line":null},{"line":23}]}"#).unwrap();
    assert_eq!((state.threads[0].line, state.threads[1].line), (0, 23));
}

impl Thread {
    pub fn on_github(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| !r.is_null())
    }

    pub fn can(&self, verb: &str) -> bool {
        self.actions.iter().any(|a| a == verb)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Post {
    pub author: String,
    pub body: String,
    /// written by an agent
    pub agent: bool,
    #[serde(deserialize_with = "nullable")]
    pub at: String,
}

/// A stop on the reading path.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stop {
    #[serde(deserialize_with = "nullable")]
    pub id: String,
    pub file: String,
    pub line: u64,
    #[serde(deserialize_with = "nullable")]
    pub side: String,
    #[serde(deserialize_with = "nullable")]
    pub why: String,
    /// the part of the change's story it is in; none continues the one before
    #[serde(deserialize_with = "nullable")]
    pub part: String,
    pub read: bool,
    pub detached: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Verdict {
    /// approve, changes, comment, or empty
    #[serde(deserialize_with = "nullable")]
    pub verdict: String,
    /// as said ("no verdict", "approved"…)
    #[serde(deserialize_with = "nullable")]
    pub label: String,
    #[serde(deserialize_with = "nullable")]
    pub by: String,
    pub open: u64,
    pub blockers: u64,
    /// fixes claimed, waiting on a person
    pub confirm: u64,
}

/// What must hold before merging (.mallee/gates.md), and what was judged of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    pub name: String,
    pub text: String,
    pub gate: Option<Judged>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Judged {
    /// pass, warn or fail
    pub state: String,
    #[serde(deserialize_with = "nullable")]
    pub note: String,
    #[serde(deserialize_with = "nullable")]
    pub by: String,
}

/// A rule of the repository (.mallee/rules.md): one line a reviewer checks a change against, and the paths it reaches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub text: String,
    #[serde(deserialize_with = "nullable")]
    pub scope: Vec<String>,
}

/// A pull request's title, body and who wrote it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Description {
    pub number: u64,
    #[serde(deserialize_with = "nullable")]
    pub title: String,
    #[serde(deserialize_with = "nullable")]
    pub author: String,
    #[serde(deserialize_with = "nullable")]
    pub body: String,
}

/// A line of a file in the review, old and new numbers as it is on each side.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    /// context, add or del
    pub kind: String,
    pub old: Option<u64>,
    pub new: Option<u64>,
    #[serde(deserialize_with = "nullable")]
    pub text: String,
    /// the findings on it
    #[serde(deserialize_with = "nullable")]
    pub threads: Vec<String>,
}

impl Row {
    /// One unnumbered row saying why a file's lines are not shown.
    pub fn notice(text: &str) -> Self {
        Row { kind: "context".into(), text: text.into(), ..Default::default() }
    }
}

/// A line that is not text: a control character, or bytes that were not UTF-8.
pub fn binary(line: &str) -> bool {
    line.chars().any(|c| c == '\u{FFFD}' || (c.is_control() && c != '\t'))
}

/// Unchanged rows kept beside a change; a longer run of them is folded.
const CONTEXT: usize = 3;
/// The fewest rows worth folding.
const FOLD_MIN: usize = 4;

/// The runs of a file's rows that fold: unchanged rows with nothing said of them, beyond the CONTEXT
/// rows next to a change, unless opened (by the row they start at) or all are.
pub fn folds(rows: &[Row], open: &std::collections::HashSet<usize>, all: bool) -> Vec<(usize, usize)> {
    if all {
        return vec![];
    }
    let quiet = |r: &Row| r.kind == "context" && r.threads.is_empty();
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        if !quiet(&rows[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < rows.len() && quiet(&rows[i]) {
            i += 1;
        }
        let a = if start == 0 { 0 } else { start + CONTEXT };
        let b = if i == rows.len() { i } else { i.saturating_sub(CONTEXT) };
        if b >= a + FOLD_MIN && !open.contains(&a) {
            out.push((a, b));
        }
    }
    out
}

/// Side by side, the row each row faces: a change's k-th removed line and its k-th added one, both ways.
pub fn pairs(rows: &[Row]) -> Vec<Option<usize>> {
    let mut out = vec![None; rows.len()];
    let mut i = 0;
    while i < rows.len() {
        let d = i;
        while i < rows.len() && rows[i].kind == "del" {
            i += 1;
        }
        let a = i;
        while i < rows.len() && rows[i].kind == "add" {
            i += 1;
        }
        for k in 0..(a - d).min(i - a) {
            (out[d + k], out[a + k]) = (Some(a + k), Some(d + k));
        }
        if i == d {
            i += 1;
        }
    }
    out
}

/// A review kept in this repository, as `mallee review list` gives it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Listed {
    pub slug: String,
    pub label: String,
    pub kind: String,
    pub files: u64,
    pub open: u64,
    pub read: u64,
    pub confirm: u64,
    #[serde(deserialize_with = "nullable")]
    pub target: Target,
}

/// An open pull request of the repository's forge.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Pr {
    pub number: u64,
    pub title: String,
}

/// What to open a review of.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Open {
    /// the working tree, against the review's base
    #[default]
    Worktree,
    /// a range of commits (`main..HEAD`)
    Range(String),
    /// a pull request, by number
    Pr(u64),
}

/// A finding to file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Add {
    pub file: String,
    pub line: u64,
    /// the last line, for a range
    pub end: Option<u64>,
    /// on the old side (a deleted line)
    #[serde(default)]
    pub old: bool,
    pub body: String,
    /// issue, suggestion, note, praise, question; none lets the body's first word say it
    pub kind: Option<String>,
    pub severity: Option<String>,
    /// who it is for: everyone, author, me, or an agent's name
    #[serde(rename = "for")]
    pub for_: Option<String>,
    /// a command that passes once it is fixed
    pub check: Option<String>,
    /// the lines that replace the ones it covers
    pub suggest: Option<String>,
}

/// A stop to put on the reading path: where, and why it is read there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NewStop {
    pub file: String,
    pub line: u64,
    #[serde(default)]
    pub end_line: Option<u64>,
    pub why: String,
    /// the part of the change's story it opens; none continues the one before
    #[serde(default)]
    pub part: String,
}

/// The reviews of a repository, on one review (`-t`) or on its current one.
#[derive(Debug, Clone)]
pub struct Reviews {
    root: PathBuf,
    review: Option<String>,
    /// writes as an agent (MALLEE_REVIEW_AGENT set): what `mallee review` does in an agent's shell
    agent: bool,
}

impl Reviews {
    /// The reviews of the repository (or worktree) at `root`, on its current review.
    pub fn at(root: impl Into<PathBuf>) -> Reviews {
        Reviews { root: root.into(), review: None, agent: false }
    }

    /// The same, on the review named `slug` (as `mallee review list` names it).
    pub fn on(&self, slug: &str) -> Reviews {
        Reviews { root: self.root.clone(), review: Some(slug.to_string()).filter(|s| !s.is_empty()), agent: self.agent }
    }

    /// The same, writing as an agent when `agent` (it may not resolve, apply or give a verdict).
    pub fn as_agent(mut self, agent: bool) -> Reviews {
        self.agent = agent;
        self
    }

    /// The review named, when one is.
    pub fn slug(&self) -> Option<&str> {
        self.review.as_deref()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The review read in process (the review engine), as `mallee review state` says it.
    pub fn state(&self) -> Result<State> {
        let v = engine::state(&self.root, self.review.as_deref())?;
        State::deserialize(&v).map_err(|e| fail(format!("state: {e}")))
    }

    /// The review of this checkout for a reader beside it, None when it has none: its current one, else the first
    /// opened in it. Unlike `state`, never `MALLEE_REVIEW`'s and never one opened in another checkout.
    pub fn checkout_state(&self) -> Result<Option<State>> {
        engine::checkout_state(&self.root)?.map(|v| State::deserialize(&v).map_err(|e| fail(format!("state: {e}")))).transpose()
    }

    /// The engine on this review: the repository, and who writes (a person unless `as_agent`).
    fn engine(&self) -> Result<(engine::Repo, engine::write::Author)> {
        let repo = engine::Repo::open(&self.root)?;
        let mut who = engine::write::Author::from_env(&repo);
        who.agent = self.agent;
        Ok((repo, who))
    }

    /// One change to the review, read fresh and written under the review lock.
    fn change<T>(&self, f: impl FnOnce(&mut engine::Review, &engine::Repo, &engine::write::Author) -> Result<T>) -> Result<T> {
        let (repo, who) = self.engine()?;
        repo.update(self.review.as_deref(), |r| f(r, &repo, &who))
    }

    fn verb(&self, id: &str, verb: &str, note: &str) -> Result<String> {
        self.change(|r, _, who| {
            if verb == "resolve" && let Some(t) = r.threads.iter().find(|t| t.id == id) && !t.check.is_empty() && let Some(last) = t.checks.last().filter(|c| !c.passed) {
                return Err(Error { code: "refused".into(), message: format!("`{id}` carries a check and it last failed (exit {})", last.code), fix: format!("`mallee review check {id}` to run it again") });
            }
            let t = r.verb(id, who, verb, note)?;
            Ok(format!("{}  {}", t.id, t.standing()))
        })
    }

    /// A file's rows; one that is not text (a control character, or bytes that were not UTF-8) is one row saying so.
    pub fn file(&self, path: &str) -> Result<Vec<Row>> {
        let (repo, _) = self.engine()?;
        let review = repo.read(&repo.slug_for(self.review.as_deref())?)?;
        Self::rows(&repo, &review, path)
    }

    /// Compare the working file with the branch point, without opening or changing a saved review.
    pub fn checkout_diff(&self, base: &str, path: &str) -> Result<Vec<Row>> {
        let repo = engine::Repo::open(&self.root)?;
        let (_, base, _) = repo.resolve(Some(&format!("{base}...HEAD")))?;
        let review = engine::Review { checkout: repo.root.clone(), base, ..Default::default() };
        Self::rows(&repo, &review, path)
    }

    fn rows(repo: &engine::Repo, review: &engine::Review, path: &str) -> Result<Vec<Row>> {
        #[derive(Deserialize)]
        struct Rows {
            #[serde(default, deserialize_with = "nullable")]
            rows: Vec<Row>,
        }
        let rows = Rows::deserialize(&review.file_rows(repo, path)?).map_err(|e| fail(format!("file: {e}")))?.rows;
        if rows.iter().any(|r| binary(&r.text)) {
            return Ok(vec![Row::notice("binary: not shown")]);
        }
        Ok(rows)
    }

    /// The reviews kept here.
    pub fn list(&self) -> Result<Vec<Listed>> {
        let repo = engine::Repo::open(&self.root)?;
        Vec::<Listed>::deserialize(&repo.list(false)).map_err(|e| fail(format!("list: {e}")))
    }

    /// The open pull requests, as `mallee review prs` lists them.
    pub fn prs(&self) -> Result<Vec<Pr>> {
        let repo = engine::Repo::open(&self.root)?;
        let v = repo.prs()?;
        Ok(v.as_array().into_iter().flatten().filter_map(|p| Some(Pr { number: p["number"].as_u64()?, title: p["title"].as_str().unwrap_or_default().to_string() })).collect())
    }

    /// The branch reviews here compare against.
    pub fn base(&self) -> Result<String> {
        Ok(engine::Repo::open(&self.root)?.base_branch())
    }

    /// A review opened (or refreshed: the working tree read again); Mallee's current one from then on.
    pub fn open(&self, what: &Open) -> Result<State> {
        if !matches!(what, Open::Pr(_)) {
            let repo = engine::Repo::open(&self.root)?;
            let revset = match what {
                Open::Range(r) => Some(r.clone()),
                _ => repo.default_revset(),
            };
            repo.open_review(revset.as_deref())?;
            return Reviews::at(&self.root).state();
        }
        if let Open::Pr(n) = what {
            engine::Repo::open(&self.root)?.open_pr(*n as i64, false)?;
        }
        // the review just opened, not one named before
        Reviews::at(&self.root).state()
    }

    /// A pass of its own over the change as it is now, with nothing in it: `name` tells it from others of the same
    /// change. A pull request's is of the commits fetched for it.
    pub fn open_fresh(&self, what: &Open, name: &str) -> Result<State> {
        let repo = engine::Repo::open(&self.root)?;
        let revset = match what {
            Open::Range(r) => Some(r.clone()),
            Open::Worktree => repo.default_revset(),
            Open::Pr(_) => { let pr = self.open(what)?; Some(format!("{}..{}", pr.base, pr.head)) }
        };
        let slug = repo.open_fresh(revset.as_deref(), name)?;
        Reviews::at(&self.root).on(&slug).state()
    }

    /// A reading path drafted from the change, kept nowhere.
    pub fn propose_path(&self) -> Result<Vec<Stop>> {
        let (repo, _) = self.engine()?;
        let drafted = repo.read(&repo.slug_for(self.review.as_deref())?)?.propose(&repo)?;
        let v = serde_json::to_value(drafted).map_err(|e| fail(format!("path: {e}")))?;
        Vec::<Stop>::deserialize(&v).map_err(|e| fail(format!("path: {e}")))
    }

    /// The reading path written: these stops, in this order, in place of the ones before.
    pub fn set_path(&self, stops: &[NewStop]) -> Result<String> {
        self.change(|r, repo, _| {
            let mut path = Vec::new();
            for (i, s) in stops.iter().enumerate() {
                if s.file.is_empty() || s.why.trim().is_empty() {
                    return Err(Error { code: "refused".into(), message: format!("stop {} needs a file and a why", i + 1), fix: String::new() });
                }
                let body = engine::write::lines(&r.content(repo, &s.file, "new")?);
                let line = s.line.max(1) as i64;
                if line > body.len() as i64 {
                    return Err(Error { code: "refused".into(), message: format!("`{}` has {} lines; no line {line}", s.file, body.len()), fix: String::new() });
                }
                let end = s.end_line.map_or(0, |e| e as i64).max(0);
                path.push(engine::model::Stop {
                    id: format!("s{}", i + 1), file: s.file.clone(), line, end_line: if end > line { end } else { 0 }, side: "new".into(),
                    anchor: engine::write::anchor_at(&body, line), why: s.why.trim().into(), part: s.part.trim().into(),
                    lines: if end > line { end - line + 1 } else { 0 }, ..Default::default()
                });
            }
            r.path = path;
            Ok(format!("{} stops on the reading path", r.path.len()))
        })
    }

    /// A finding filed; the last line about it ("t3 filed …").
    pub fn add(&self, a: &Add) -> Result<String> {
        let new = engine::write::New {
            file: a.file.clone(), line: a.line as i64, end_line: a.end.unwrap_or(0) as i64, side: if a.old { "old".into() } else { "new".into() },
            kind: a.kind.clone().unwrap_or_default(), severity: a.severity.clone().unwrap_or_default(), for_: a.for_.clone().unwrap_or_default(),
            check: a.check.clone().unwrap_or_default(), suggest: a.suggest.clone().unwrap_or_default(), ..Default::default()
        };
        self.change(|r, repo, who| {
            let t = r.add(repo, new, who, &a.body)?;
            Ok(format!("{}  {}", t.id, t.first().split('\n').next().unwrap_or_default()))
        })
    }

    pub fn reply(&self, id: &str, words: &str) -> Result<String> {
        self.change(|r, _, who| r.reply(id, who, words).map(|t| format!("{}  replied", t.id)))
    }

    /// A finding closed without a fix, saying why.
    pub fn wontfix(&self, id: &str, why: &str) -> Result<String> {
        self.verb(id, "wontfix", why)
    }

    /// A claimed fix confirmed (people only).
    pub fn resolve(&self, id: &str) -> Result<String> {
        self.verb(id, "resolve", "")
    }

    pub fn reopen(&self, id: &str) -> Result<String> {
        self.verb(id, "reopen", "")
    }

    /// A claimed fix sent back: it did not hold, and why.
    pub fn send_back(&self, id: &str, why: &str) -> Result<String> {
        self.verb(id, "reopen", why)
    }

    /// The edit a finding suggests, made (people only).
    pub fn apply(&self, id: &str) -> Result<String> {
        self.change(|r, _, _| {
            r.apply(id)?;
            let t = r.threads.iter().find(|t| t.id == id).cloned().unwrap_or_default();
            Ok(format!("{}  applied to {}:{}", t.id, t.file, t.line))
        })
    }

    /// A fix claimed, saying what changed (what an agent does; a person's interface rarely).
    pub fn address(&self, id: &str, what: &str) -> Result<String> {
        self.change(|r, repo, who| {
            let t = r.address(repo, id, who, what)?;
            let mut said = if t.claim.is_empty() { "no text changes captured".to_string() } else { format!("{} lines of evidence captured", t.claim.matches('\n').count()) };
            if !t.check.is_empty() {
                let run = r.run_check(repo, id, who)?;
                said += &if run.passed { " · check passed".to_string() } else { format!(" · CHECK FAILED (exit {})", run.code) };
            }
            Ok(format!("{id}  addressed · {said}"))
        })
    }

    /// A finding filed as another type.
    pub fn retype(&self, id: &str, kind: &str) -> Result<String> {
        self.change(|r, _, _| r.retype(id, kind).map(|t| format!("{}  {}", t.id, t.kind)))
    }

    /// A file marked read.
    pub fn read(&self, path: &str) -> Result<String> {
        self.change(|r, repo, _| {
            r.mark_read(repo, path, true)?;
            let (read, total) = r.read_count();
            Ok(format!("{read}/{total} read"))
        })
    }

    /// approve, changes or comment (people only).
    pub fn verdict(&self, verdict: &str) -> Result<String> {
        self.change(|r, _, who| {
            r.set_verdict(verdict, &who.name)?;
            Ok(engine::model::verdict_label(&r.verdict).to_string())
        })
    }

    /// The verdict and the open findings sent to GitHub as one review.
    pub fn submit(&self) -> Result<String> {
        self.change(|r, repo, _| {
            let gh = engine::forge::GhCli { dir: repo.root.clone() };
            let client = r.client(&gh)?;
            let (_, n) = r.submit(&client).map_err(|e| Error { code: "refused".into(), message: format!("GitHub did not take it: {}", e.message), fix: "is `gh` here and signed in?".into() })?;
            // the threads just made become ours, not news
            let _ = r.pull(repo, &client);
            Ok(format!("{} on GitHub · {n} comment(s)", engine::model::verdict_label(&r.verdict)))
        })
    }

    /// What an agent is told to fix these findings (every open one when none is named), to hand it.
    pub fn fix(&self, ids: &[&str]) -> Result<String> {
        let (repo, _) = self.engine()?;
        repo.read(&repo.slug_for(self.review.as_deref())?)?.fix_prompt(ids)
    }

    /// What an agent is told to give the change a first pass with, to hand it.
    pub fn pass(&self) -> Result<String> {
        let (repo, _) = self.engine()?;
        repo.read(&repo.slug_for(self.review.as_deref())?)?.pass_prompt()
    }

    /// The diff behind a claimed fix, as printed.
    pub fn evidence(&self, id: &str) -> Result<String> {
        let (repo, _) = self.engine()?;
        let r = repo.read(&repo.slug_for(self.review.as_deref())?)?;
        let t = r.threads.iter().find(|t| t.id == id).ok_or_else(|| Error { code: "not_found".into(), message: format!("no finding called `{id}`"), fix: String::new() })?;
        match (t.claim.is_empty(), t.standing()) {
            (false, _) => Ok(t.claim.clone()),
            (true, "addressed") => Err(fail(format!("no evidence was captured for {id}; it was filed before its file was recorded, and today's code is not evidence"))),
            _ => Err(fail(format!("{id} has no claimed fix to show"))),
        }
    }

    /// The command a finding carries, run: whether it passed, and its words on it.
    pub fn check(&self, id: &str) -> Result<String> {
        self.change(|r, repo, who| {
            let run = r.run_check(repo, id, who)?;
            let check = r.threads.iter().find(|t| t.id == id).map(|t| t.check.clone()).unwrap_or_default();
            Ok(if run.passed { format!("{id}  {check}\n\npassed") } else if run.output.is_empty() { format!("{id}  {check}\n\nfailed (exit {})", run.code) } else { format!("{id}  {check}\n\nfailed (exit {})\n\n{}", run.code, run.output) })
        })
    }

    /// The review's summary written.
    pub fn set_summary(&self, words: &str) -> Result<String> {
        self.change(|r, _, _| {
            r.summary = words.to_string();
            r.touch();
            Ok(r.summary.clone())
        })
    }

    /// A gate judged: pass, warn or fail, and why.
    pub fn gate(&self, name: &str, state: &str, why: &str) -> Result<String> {
        self.change(|r, repo, who| {
            r.set_gate(repo, name, state, why, &who.name)?;
            Ok(format!("{name}  {state}"))
        })
    }

    /// The repository's rules (.mallee/rules.md).
    pub fn rules(&self) -> Result<Vec<Rule>> {
        let repo = engine::Repo::open(&self.root)?;
        Vec::<Rule>::deserialize(&engine::verbs::rules_json(&repo)).map_err(|e| fail(format!("rules: {e}")))
    }

    /// A rule learned: what a reviewer checks, and the paths it reaches (none: every path).
    pub fn learn(&self, text: &str, path: Option<&str>) -> Result<String> {
        let repo = engine::Repo::open(&self.root)?;
        engine::verbs::learn(&repo, text, &path.map(|p| vec![p.to_string()]).unwrap_or_default())?;
        Ok(format!("learned: {}", text.trim()))
    }

    /// The pull request's title, body and who wrote it.
    pub fn description(&self) -> Result<Description> {
        let (repo, _) = self.engine()?;
        let r = repo.read(&repo.slug_for(self.review.as_deref())?)?;
        if r.target.kind != "pr" {
            return Err(Error { code: "refused".into(), message: "this review has no pull request".into(), fix: "a description belongs to a `pr` target".into() });
        }
        Description::deserialize(&repo.description(r.target.number)?).map_err(|e| fail(format!("description: {e}")))
    }

    /// The pull request's review threads read in.
    pub fn pull(&self) -> Result<String> {
        self.change(|r, repo, _| {
            let gh = engine::forge::GhCli { dir: repo.root.clone() };
            let client = r.client(&gh)?;
            let (added, updated, _) = r.pull(repo, &client)?;
            Ok(format!("{added} new · {updated} updated · {} open", r.open()))
        })
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changes_removed_lines_face_its_added_ones_in_order() {
        let row = |kind: &str| Row { kind: kind.into(), ..Default::default() };
        // context, two removed for three added, context, one removed alone
        let rows: Vec<Row> = ["context", "del", "del", "add", "add", "add", "context", "del"].map(row).to_vec();
        assert_eq!(pairs(&rows), [None, Some(3), Some(4), Some(1), Some(2), None, None, None]);
    }
}
