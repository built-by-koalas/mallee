//! mallee-branches: git worktrees the way mallee keeps them, for Mallee and anything else that makes
//! them. A worktree of a repository at `/src/shop` is `/src/shop.<name>`, named from mallee's pool of
//! places; its records of them are kept in mallee's own files.
//!
//!   records  `<git common dir>/mallee/worktrees.json`: each worktree's path and name
//!   names    `<mallee config>/names.json`: every name handed out, and the pool they come from
//!   stack    `<git common dir>/mallee/stack.json`: a branch on a branch
//!
//! Sessions and windows are mallee-mux's, agents mallee-agent-drive's, conversations mallee-threads'.

pub mod at;
mod kept;
pub mod names;
mod prepare;
pub mod records;
pub mod stack;

pub use kept::{changed, looked, try_changed};
pub use records::Record;

use names::Names;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A repository, as mallee opens it: its main checkout, git's common folder, and mallee's config.
#[derive(Debug, Clone)]
pub struct Repo {
    /// the main checkout, whose worktrees are `<root>.<name>`
    pub root: PathBuf,
    /// git's common folder; mallee keeps the repository's records in its `mallee`
    pub common: PathBuf,
    /// mallee's config folder (`$XDG_CONFIG_HOME/mallee`, else `~/.config/mallee`): config.toml, names.json
    pub home: PathBuf,
    pub config: Config,
}

/// What of mallee's config a worktree is made by (`base`, `prefix`, `names`, `clone`, `commit_times`,
/// `setup`), read from
/// `<home>/config.toml`, the main checkout's `.mallee.toml` and `<common>/mallee/config.toml`, each over
/// the one before.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Config {
    /// what a new branch starts from, else where the main checkout is
    pub base: Option<String>,
    /// put before a new branch's name
    pub prefix: Option<String>,
    /// the repository's own worktree names, handed out before the pool's
    pub names: Vec<String>,
    /// paths (globs) copied from the main checkout into a new worktree
    pub clone: Vec<String>,
    /// a new worktree's tracked files given their last commit's time
    pub commit_times: bool,
    /// the command mallee runs in a new worktree, in a window of its session (mallee-mux's): read here
    /// for what makes worktrees to know there is one, never run
    pub setup: Vec<String>,
}

/// A worktree of the repository, as git lists it, with mallee's record of it.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Worktree {
    /// mallee's name for it; its folder's name where mallee has no record of it
    pub name: String,
    pub path: PathBuf,
    /// None when detached
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub head: String,
    /// the main checkout
    pub main: bool,
    /// mallee keeps a record of it (mallee's word)
    pub adopted: bool,
    /// what its branch is on: the layer under it in a stack, else the repository's base
    pub base: String,
    /// its own folder of git's, where its HEAD and index are: the common folder for the main
    /// checkout
    pub git_dir: PathBuf,
}

/// mallee's config folder.
pub fn mallee_home() -> PathBuf {
    if !at::At::now().is_here() {
        return at::there_home().unwrap_or_default();
    }
    match std::env::var_os("XDG_CONFIG_HOME").filter(|x| !x.is_empty()) {
        Some(x) => PathBuf::from(x).join("mallee"),
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/mallee"),
    }
}

/// git in a folder: what it printed, trimmed, or what it said went wrong.
/// Whether git takes this as a new branch's name. One that starts with - would be read as a flag, and
/// @{-1} as the branch before this one.
pub fn check_branch(name: &str) -> Result<(), String> {
    if name.starts_with('-') || git(Path::new("."), &["check-ref-format", &format!("refs/heads/{name}")]).is_err() {
        return Err(format!("{name:?} is not a valid branch name — no - first, no spaces, no .., no ~ ^ : ? * [ or \\"));
    }
    Ok(())
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    #[cfg(test)]
    kept::RUN.with_borrow_mut(|r| r.push(args.join(" ")));
    let out = at::command(Command::new("git").arg("-C").arg(dir).args(args)).stdin(Stdio::null()).output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// A path with its links followed, as mallee keeps paths (git.Resolve); as given when it is not there.
// ponytail: on another machine, as given (git's paths there are whole already); realpath there when a link matters
pub fn resolved(path: &Path) -> PathBuf {
    if !at::At::now().is_here() {
        return path.to_path_buf();
    }
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The git folder a folder's repository keeps in common, None outside git.
pub fn common_dir(dir: &Path) -> Option<PathBuf> {
    kept::git(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"], || kept::placed(dir)).ok().filter(|d| !d.is_empty()).map(PathBuf::from)
}

/// The top of the worktree a folder is in.
fn toplevel(dir: &Path) -> Result<PathBuf, String> {
    git(dir, &["rev-parse", "--show-toplevel"]).map(|t| resolved(Path::new(&t)))
}

/// Refuses a folder in a worktree whose own .git is gone: git sees the one around it, `top`, and that is never to be
/// removed or written to in its place.
fn whole(all: &[Worktree], top: &Path, dir: &Path) -> Result<(), String> {
    let dir = resolved(dir);
    match all.iter().find(|w| w.path != top && w.path.starts_with(top) && dir.starts_with(&w.path)) {
        Some(w) => Err(format!("{} has lost its .git: what is there belongs to {} now", w.path.display(), top.display())),
        None => Ok(()),
    }
}

/// Uncommitted work in a worktree: changed, added or untracked files (only read: no index written).
pub fn dirty(path: &Path) -> Result<bool, String> {
    git(path, &["--no-optional-locks", "status", "--porcelain"]).map(|s| !s.is_empty())
}

/// Lines added and deleted on a branch since it left its base (`git diff --numstat base...head`,
/// as mallee's listing counts them); a binary file counts none.
pub fn lines_changed(path: &Path, base: &str, head: &str) -> Result<(u64, u64), String> {
    Ok(changed_files(path, base, head)?.iter().fold((0, 0), |(a, d), f| (a + f.added, d + f.deleted)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change { Added, Modified, Deleted }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub kind: Change,
    pub added: u64,
    pub deleted: u64,
}

/// The files a branch changed since it left its base.
pub fn changed_files(path: &Path, base: &str, head: &str) -> Result<Vec<ChangedFile>, String> {
    diffed_files(path, &format!("{base}...{head}"))
}

/// The files `git diff <revs>` names (one commit is against the working tree, staged or not).
/// Git emits the status records first, then the counts in the same order. Keep rename
/// detection on so moving a file doesn't count its contents as removed and re-added.
pub fn diffed_files(path: &Path, revs: &str) -> Result<Vec<ChangedFile>, String> {
    let out = git(path, &["--no-optional-locks", "diff", "--raw", "--numstat", "-z", revs, "--"])?;
    Ok(file_stats(&out)?.into_iter().map(|f| f.file).collect())
}

/// What the raw record adds to the counts: both objects, whether they are
/// ordinary files, and the source name of a move. Object ids can be abbreviated.
pub struct FileStat<'a> {
    pub file: ChangedFile,
    pub old: &'a str,
    pub new: &'a str,
    pub regular: bool,
    pub from: Option<&'a str>,
}

/// Read `git diff --raw --numstat -z`, including paths with tabs or newlines.
pub fn file_stats(out: &str) -> Result<Vec<FileStat<'_>>, String> {
    let mut fields = out.split_terminator('\0').peekable();
    let mut files = Vec::new();
    let invalid = "Incomplete git diff statistics";
    while let Some(header) = fields.next_if(|s| s.starts_with(':')) {
        let mut record = header[1..].split_ascii_whitespace();
        let mut next = || record.next().ok_or(invalid);
        let regular = [next()?, next()?].iter().all(|m| matches!(*m, "000000" | "100644" | "100755"));
        let (old, new, status) = (next()?, next()?, next()?);
        let mut path = fields.next().ok_or(invalid)?;
        let mut from = None;
        let kind = match status.chars().next() {
            Some('A') => Change::Added,
            Some('D') => Change::Deleted,
            Some('R' | 'C') => {
                from = Some(path);
                path = fields.next().ok_or(invalid)?;
                Change::Modified
            }
            _ => Change::Modified,
        };
        let file = ChangedFile { path: path.into(), kind, added: 0, deleted: 0 };
        files.push(FileStat { file, old, new, regular, from });
    }
    for FileStat { file, .. } in &mut files {
        let mut row = fields.next().ok_or(invalid)?.splitn(3, '\t');
        file.added = row.next().ok_or(invalid)?.parse().unwrap_or(0);
        file.deleted = row.next().ok_or(invalid)?.parse().unwrap_or(0);
        if row.next().ok_or(invalid)?.is_empty() {
            fields.nth(1).ok_or(invalid)?;
        }
    }
    Ok(files)
}

impl Config {
    fn load(home: &Path, common: &Path) -> Result<Config, String> {
        #[derive(Deserialize, Default)]
        struct Part {
            base: Option<String>,
            prefix: Option<String>,
            names: Option<Vec<String>>,
            clone: Option<Vec<String>>,
            commit_times: Option<bool>,
            setup: Option<Vec<String>>,
        }
        let mut files = vec![home.join("config.toml")];
        if common.file_name().is_some_and(|n| n == ".git") {
            files.push(common.with_file_name(".mallee.toml"));
        }
        files.push(common.join("mallee/config.toml"));
        let mut c = Config::default();
        for f in files {
            let Ok(text) = at::read(&f).map(|b| String::from_utf8_lossy(&b).into_owned()) else { continue };
            let p: Part = toml::from_str(&text).map_err(|e| format!("{}: {e}", f.display()))?;
            c.base = p.base.or(c.base);
            c.prefix = p.prefix.or(c.prefix);
            c.names = p.names.unwrap_or(c.names);
            c.clone = p.clone.unwrap_or(c.clone);
            c.commit_times = p.commit_times.unwrap_or(c.commit_times);
            c.setup = p.setup.unwrap_or(c.setup);
        }
        c.base = c.base.filter(|b| !b.is_empty());
        c.prefix = c.prefix.filter(|p| !p.is_empty());
        Ok(c)
    }
}

/// A new branch at a verified commit, or an existing local branch still at its verified commit.
#[derive(Clone, Copy)]
pub enum AtTip<'a> { New(&'a str), Existing(&'a str) }

/// Proof of a new checkout, never an adopted one.
pub struct Fresh {
    home: PathBuf,
    root: PathBuf,
    path: PathBuf,
    branch: Option<String>,
    head: String,
    made_branch: bool,
}

impl Fresh {
    pub fn path(&self) -> &Path { &self.path }

    pub fn undo(self) -> Result<(), String> {
        let repo = Repo::at(&self.root, self.home)?;
        let path = self.path.to_str().ok_or("The new folder's name changed.")?;
        let w = repo.resolve(path)?;
        if w.path != self.path || w.main || w.branch != self.branch || w.head != self.head
            || !git(&self.path, &["status", "--porcelain", "--untracked-files=all", "--ignored"])?.is_empty() {
            return Err(format!("Kept {path} because it changed."));
        }
        repo.remove(path, false)?;
        if !self.made_branch { return Ok(()); }
        let Some(branch) = self.branch else { return Ok(()) };
        if repo.worktrees()?.iter().any(|w| w.branch.as_ref() == Some(&branch)) {
            return Err(format!("Kept {branch} because it is checked out."));
        }
        git(&self.root, &["update-ref", "-d", &format!("refs/heads/{branch}"), &self.head]).map(drop)
    }
}

impl Repo {
    /// The repository a folder is in, with mallee's config folder where mallee keeps it.
    pub fn open(dir: &Path) -> Result<Repo, String> {
        Repo::at(dir, mallee_home())
    }

    /// The repository a folder is in, with mallee's config folder at `home`.
    pub fn at(dir: &Path, home: PathBuf) -> Result<Repo, String> {
        let said = kept::git(dir, &["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-common-dir"], || kept::placed(dir))// git's own words when it is not that the folder is no repository's (the prefix failing, as ssh's)
            .map_err(|e| match ["not a git repository", "cannot change to"].iter().any(|n| e.contains(n)) {
                true => format!("{} is not inside a git repository", dir.display()),
                false => e,
            })?;
        let (top, common) = said.split_once('\n').ok_or("git rev-parse said too little")?;
        let common = resolved(Path::new(common.trim()));
        let root = match common.file_name() {
            Some(n) if n == ".git" => common.parent().map(Path::to_path_buf).unwrap_or_default(),
            _ => resolved(Path::new(top)),
        };
        let config = Config::load(&home, &common)?;
        Ok(Repo { root, common, home, config })
    }

    fn mallee_dir(&self) -> PathBuf {
        self.common.join("mallee")
    }

    fn names_path(&self) -> PathBuf {
        self.home.join("names.json")
    }

    fn names<'a>(&'a self, path: &'a Path) -> Names<'a> {
        Names { path, own: &self.config.names }
    }

    /// mallee's records of the repository's worktrees.
    pub fn records(&self) -> Result<Vec<Record>, String> {
        records::load(&self.mallee_dir())
    }

    /// What a new branch starts from and a worktree's work is measured against: the config's base,
    /// else origin's default branch (origin/main), else main or master (BaseBranch).
    pub fn base(&self) -> String {
        if let Some(b) = &self.config.base {
            return b.clone();
        }
        if let Some(b) = self.said(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]).ok().filter(|b| !b.is_empty()) {
            return b;
        }
        ["main", "master"].into_iter().find(|b| self.commit(b).is_some()).unwrap_or_default().to_string()
    }

    /// git asked of the repository's branches and worktrees, again only once one of them has moved.
    fn said(&self, args: &[&str]) -> Result<String, String> {
        kept::git(&self.root, args, || kept::refs(&self.common))
    }

    /// The commit a branch or ref names, None where there is none.
    pub fn commit(&self, name: &str) -> Option<String> {
        self.said(&["rev-parse", "--verify", "--quiet", name]).ok()
    }

    /// The repository's worktrees, the main checkout first, as git lists them (those whose folder
    /// is gone left out), each with mallee's name for it.
    pub fn worktrees(&self) -> Result<Vec<Worktree>, String> {
        let mut trees = self.listed()?;
        let base = self.base();
        let stack = self.mallee_dir().join("stack.json");
        for tree in &mut trees {
            tree.base = tree.branch.as_deref().and_then(|b| stack::parent_of(&stack, b)).unwrap_or_else(|| base.clone());
        }
        Ok(trees)
    }

    /// A sidebar needs paths and labels, never a merge base or stack.
    pub fn checkout_names(&self) -> Result<Vec<(PathBuf, String)>, String> {
        Ok(self.listed()?.into_iter().map(|w| (w.path, w.branch.unwrap_or(w.name))).collect())
    }

    /// The checkout, attached branch and HEAD in one listing. Does not resolve bases.
    pub fn listed(&self) -> Result<Vec<Worktree>, String> {
        let records = self.records()?;
        let mut list: Vec<Worktree> = vec![];
        let porcelain = self.said(&["worktree", "list", "--porcelain"])?;
        for block in porcelain.split("\n\n") {
            let mut w = Worktree { name: String::new(), path: PathBuf::new(), branch: None, head: String::new(), main: list.is_empty(), adopted: false, base: String::new(), git_dir: PathBuf::new() };
            for line in block.lines() {
                if let Some(p) = line.strip_prefix("worktree ") {
                    w.path = resolved(Path::new(p));
                } else if let Some(h) = line.strip_prefix("HEAD ") {
                    w.head = h.to_string();
                } else if let Some(b) = line.strip_prefix("branch ") {
                    w.branch = Some(b.trim_start_matches("refs/heads/").to_string());
                }
            }
            if w.path.as_os_str().is_empty() || (!w.main && !at::exists(&w.path)) {
                continue;
            }
            w.git_dir = match w.main {
                true => self.common.clone(),
                false => at::read(&w.path.join(".git")).ok().map(|d| String::from_utf8_lossy(&d).into_owned()).and_then(|d| d.trim().strip_prefix("gitdir: ").map(|g| resolved(Path::new(g)))).unwrap_or_default(),
            };
            match records.iter().find(|r| r.path == w.path) {
                Some(r) => (w.name, w.adopted) = (r.name.clone(), true),
                None => w.name = w.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            }
            list.push(w);
        }
        Ok(list)
    }

    /// The worktree a folder is in.
    pub fn here(&self, dir: &Path) -> Result<Worktree, String> {
        let top = toplevel(dir).map_err(|_| format!("{} is not inside a worktree of this repository", dir.display()))?;
        let all = self.worktrees()?;
        whole(&all, &top, dir)?;
        all.into_iter().find(|w| w.path == top).ok_or(format!("{} is not a worktree of this repository", top.display()))
    }

    /// The worktree a word names, as mallee finds one: a path (with a /, or .), then mallee's name for
    /// it (case aside), then its branch, then its folder's name.
    pub fn resolve(&self, query: &str) -> Result<Worktree, String> {
        let all = self.worktrees()?;
        let path = if query.contains('/') || query == "." { toplevel(Path::new(query)).ok() } else { None };
        if let Some(top) = &path { whole(&all, top, Path::new(query))?; }
        let found = path
            .and_then(|p| all.iter().find(|w| w.path == p))
            .or_else(|| all.iter().find(|w| w.adopted && w.name.eq_ignore_ascii_case(query)))
            .or_else(|| all.iter().find(|w| !query.is_empty() && w.branch.as_deref() == Some(query)))
            .or_else(|| all.iter().find(|w| !query.is_empty() && w.path.file_name().is_some_and(|n| n == query)));
        found.cloned().ok_or(format!("no worktree called {query:?}"))
    }

    /// A worktree for a branch, as `mallee new` makes one (newWorktree): with the config's prefix put
    /// before a new branch's name, at `<root>.<name>`, `name` or the next free one from mallee's pool,
    /// and recorded. A new branch starts at `from`, else origin's branch of its name, else the
    /// config's base, else where the main checkout is; then readied as mallee readies one (the config's
/// `clone` and `commit_times`; its `setup` is not run). A branch already in a worktree is that one.
    pub fn create(&self, branch: &str, from: Option<&str>, name: Option<&str>) -> Result<Record, String> {
        self.make(branch, from, name, None, None)
    }

    pub fn fresh(&self, branch: &str, name: &str, made: &mut Option<Fresh>) -> Result<Record, String> {
        let base = self.config.base.as_ref().and_then(|b| git(&self.root, &["rev-parse", "--verify", &format!("{b}^{{commit}}")]).ok());
        let head = match base { Some(id) => id, None => git(&self.root, &["rev-parse", "HEAD"])? };
        self.make(branch, Some(&head), Some(name), Some(made), None)
    }

    /// An unambiguous local branch, even when the repository silences ambiguity warnings.
    pub fn at_tip(&self, branch: &str, tip: &str) -> bool {
        git(&self.root, &["-c", "core.warnAmbiguousRefs=true", "for-each-ref", "--format=%(refname:short) %(objectname)", &format!("refs/heads/{branch}")])
            .is_ok_and(|s| s == format!("{branch} {tip}"))
    }

    pub fn checked(&self, branch: &str, at: AtTip<'_>, name: &str, made: &mut Option<Fresh>) -> Result<Record, String> {
        let (AtTip::New(tip) | AtTip::Existing(tip)) = at;
        if !matches!(tip.len(), 40 | 64) || !tip.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("Choose a branch with a known commit.".into());
        }
        check_branch(branch)?;
        let from = matches!(at, AtTip::New(_)).then_some(tip);
        self.make(branch, from, Some(name), Some(made), Some(at))
    }

    fn make(&self, branch: &str, from: Option<&str>, name: Option<&str>, fresh: Option<&mut Option<Fresh>>, checked: Option<AtTip<'_>>) -> Result<Record, String> {
        at::here_only("new")?;
        if branch.is_empty() {
            return Err("a worktree needs a branch name".into());
        }
        if let Some(f) = from
            && git(&self.root, &["rev-parse", &format!("{f}^{{commit}}")]).is_err()
        {
            return Err(format!("{f} is not a commit, branch or tag here"));
        }
        let has = |b: &str| git(&self.root, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{b}")]).is_ok();
        let on_origin = |b: &str| git(&self.root, &["rev-parse", "--verify", "--quiet", &format!("refs/remotes/origin/{b}")]).is_ok();
        let mut branch = branch.to_string();
        if !matches!(checked, Some(AtTip::Existing(_))) && let Some(p) = &self.config.prefix
            && !branch.starts_with(p.as_str())
            && !has(&branch)
            && !on_origin(&branch)
        {
            branch = format!("{p}{branch}");
        }
        check_branch(&branch)?;
        // a branch checked out already: its worktree, recorded when mallee had no record of it
        if let Some(w) = self.worktrees()?.into_iter().find(|w| w.branch.as_deref() == Some(branch.as_str())) {
            if fresh.is_some() { return Err(format!("{branch} is already checked out")); }
            let record = match self.records()?.into_iter().find(|r| r.path == w.path) {
                Some(r) => r,
                None => self.adopt(&w.path)?,
            };
            if let Some(n) = name.filter(|n| *n != record.name) {
                return Err(format!("{branch} is already checked out as {}; the name {n} was not used", record.name));
            }
            return Ok(record);
        }
        if let Some(AtTip::Existing(tip)) = checked && !self.at_tip(&branch, tip) {
            return Err(format!("{branch} changed. Choose the layer again."));
        }
        if matches!(checked, Some(AtTip::New(_))) && (has(&branch) || git(&self.root, &["show-ref", "--verify", "--quiet", &format!("refs/tags/{branch}")]).is_ok()) {
            return Err(format!("{branch} already exists — a new start needs a new branch"));
        }
        let names_path = self.names_path();
        let names = self.names(&names_path);
        let at = |n: &str| PathBuf::from(format!("{}.{n}", self.root.display()));
        let name = match name {
            Some(n) => {
                records::check_name(n)?;
                if at(n).exists() {
                    return Err(format!("{n} is taken: {} already exists", at(n).display()));
                }
                names.claim(n, &at(n))?;
                n.to_string()
            }
            None => names.allocate_for(|n| Some(at(n)).filter(|p| !p.exists()))?,
        };
        let path = at(&name);
        let create = !matches!(checked, Some(AtTip::Existing(_))) && !has(&branch);
        if from.is_some() && !create {
            let _ = names.release(&path);
            return Err(format!("{branch} already exists — a new start needs a new branch"));
        }
        let start = from
            .map(str::to_string)
            .or_else(|| (create && on_origin(&branch)).then(|| format!("origin/{branch}")))
            .or_else(|| self.config.base.clone().filter(|b| create && git(&self.root, &["rev-parse", b]).is_ok()));
        if checked.is_none() { let _ = git(&self.root, &["worktree", "prune"]); }
        let p = path.to_string_lossy();
        let mut args = vec!["worktree", "add"];
        // An explicit but missing branch passed to worktree add can be created
        // from a remote. Attach only with switch --no-guess, never by that name here.
        match (checked, create, &start) {
            (Some(AtTip::Existing(tip)), _, _) => args.extend(["--detach", &p, tip]),
            (_, true, Some(s)) => args.extend(["-b", &branch, &p, s]),
            (_, true, None) => args.extend(["-b", &branch, &p]),
            (_, false, _) => args.extend([&*p, &branch]),
        }
        if let Err(e) = git(&self.root, &args) {
            let _ = names.release(&path);
            return Err(e);
        }
        let record = Record::new(resolved(&path), &name);
        let head = match checked { Some(AtTip::Existing(tip)) => Some(tip), _ => from };
        let receipt = fresh.zip(head).map(|(slot, head)| slot.insert(Fresh {
            home: self.home.clone(), root: self.root.clone(), path: record.path.clone(),
            branch: create.then(|| branch.clone()), head: head.into(), made_branch: create,
        }));
        records::put(&self.mallee_dir(), record.clone())?;
        if let (Some(guard), Some(made)) = (checked, receipt) {
            if matches!(guard, AtTip::Existing(_)) {
                stack::switch(&record.path, &branch)?;
                made.branch = Some(branch.clone());
            }
            if git(&record.path, &["symbolic-ref", "--quiet", "HEAD"])? != format!("refs/heads/{branch}")
                || git(&record.path, &["rev-parse", "--verify", "HEAD"])? != made.head || !self.at_tip(&branch, &made.head) {
                return Err(format!("{branch} changed. Choose the branch again."));
            }
        }
        prepare::prepare(&self.root, &record.path, &self.config.clone, self.config.commit_times).map_err(|e| format!("{name} created, but preparing it failed: {e}"))?;
        Ok(record)
    }

    /// A worktree mallee had no record of, recorded (adopt): the main checkout by its folder's name
    /// where it can have it, else by the name it has or the next free one.
    fn adopt(&self, path: &Path) -> Result<Record, String> {
        let names_path = self.names_path();
        let names = self.names(&names_path);
        let own = self.root.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let name = match path == self.root && records::check_name(&own).is_ok() && names.claim(&own, path).is_ok() {
            true => own,
            false => names.allocate(path)?,
        };
        let record = Record::new(resolved(path), &name);
        records::put(&self.mallee_dir(), record.clone())?;
        Ok(record)
    }

    /// A worktree taken away (`mallee rm`): refused while it has uncommitted work unless `force`;
    /// git's worktree removed, its record forgotten and its name given back. Its branch stays.
    /// Only one mallee keeps a record of.
    pub fn remove(&self, query: &str, force: bool) -> Result<Record, String> {
        at::here_only("rm")?;
        let w = self.resolve(query)?;
        let record = self.records()?.into_iter().find(|r| r.path == w.path).ok_or(format!("{} is a worktree of this repository but mallee has no record of it", w.path.display()))?;
        if w.main {
            return Err(format!("{} is the main checkout", record.name));
        }
        if !force && dirty(&w.path)? {
            return Err(format!("{} has uncommitted changes — commit them, or remove it with force to discard them", record.name));
        }
        let p = w.path.to_string_lossy();
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.push(&p);
        git(&self.root, &args)?;
        records::remove(&self.mallee_dir(), &record.path)?;
        self.names(&self.names_path()).release(&record.path)?;
        Ok(record)
    }

    /// A new branch on the one a worktree is on, a layer of its stack (`mallee new --stack`): checked
    /// out there, or, with `own`, in a worktree of its own, which is said. Beside the layers already
    /// on that branch (a fork), or, with `insert`, under them.
    pub fn layer(&self, on: &Worktree, name: &str, own: bool, insert: bool) -> Result<(String, Option<Record>), String> {
        at::here_only("a layer")?;
        let parent = on.branch.clone().ok_or(format!("{} is detached — a layer sits on a branch", on.name))?;
        let branch = match &self.config.prefix {
            Some(p) if !name.starts_with(p.as_str()) => format!("{p}{name}"),
            _ => name.to_string(),
        };
        check_branch(&branch)?;
        if git(&on.path, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok() {
            return Err(format!("{branch} already exists"));
        }
        let current = || git(&on.path, &["branch", "--show-current"]);
        if current()? != parent || git(&on.path, &["rev-parse", "--verify", "HEAD"])? != on.head {
            return Err(format!("{} changed. Check its branch and try again.", on.name));
        }
        // A checkout hook can fail after switching, or add a commit of its own.
        git(&on.path, &["branch", &branch, &on.head])?;
        let record = || {
            if !own { stack::switch(&on.path, &branch)?; }
            stack::record(&self.mallee_dir().join("stack.json"), &branch, &parent, insert)
        };
        if let Err(save) = record() {
            let undo = || {
                if !own && current()? == branch {
                    stack::switch(&on.path, &parent)?;
                }
                if current()? != parent {
                    return Err("The checkout changed.".into());
                }
                if let Some((_, at)) = self.held(&on.path)?.into_iter().find(|(b, _)| b == &branch) {
                    return Err(format!("{branch} is in use in {}.", at.display()));
                }
                git(&on.path, &["update-ref", "--no-deref", "-d", &format!("refs/heads/{branch}"), &on.head]).map(drop)
            };
            if let Err(reason) = undo() {
                let state = match current() {
                    Ok(b) if b.is_empty() => "HEAD is detached.".into(),
                    Ok(b) => format!("{} is on {b}.", on.name),
                    Err(_) => format!("Couldn't check the branch in {}.", on.name),
                };
                return Err(format!("Couldn't save the stack: {save}\n{state} Couldn't undo {branch}: {reason}\nSave any edits, return to {parent} and check {branch} for commits before removing it."));
            }
            return Err(format!("Couldn't save the stack: {save}\n{} is on {parent}. Removed the empty branch {branch}.", on.name));
        }
        let made = if own { Some(self.create(&branch, None, None)?) } else { None };
        Ok((branch, made))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository of its own, with one commit, and a mallee config folder beside it.
    fn temp_repo(tag: &str) -> (PathBuf, PathBuf) {
        let top = resolved(&std::env::temp_dir()).join(format!("mallee-branches-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let repo = top.join("shop");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [&["init", "-q", "-b", "main"][..], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "one"]] {
            git(&repo, args).unwrap();
        }
        (repo, top.join("mallee"))
    }

    fn unsavable_stack(tag: &str) -> (Repo, Worktree) {
        let (dir, home) = temp_repo(tag);
        let repo = Repo::at(&dir, home).unwrap();
        let on = repo.here(&dir).unwrap();
        let path = repo.mallee_dir();
        stack::record(&path.join("stack.json"), "above", "main", false).unwrap();
        // Block the temporary write even as root. The old stack must still be readable.
        std::fs::create_dir(path.join(format!(".stack.json-{}", std::process::id()))).unwrap();
        (repo, on)
    }

    #[test]
    fn failed_layer_record_undoes_only_the_new_branch() {
        let (repo, on) = unsavable_stack("layer");
        let file = on.path.join("cart");
        std::fs::write(&file, "staged").unwrap();
        git(&on.path, &["add", "cart"]).unwrap();
        std::fs::write(&file, "edited").unwrap();
        let refs = git(&on.path, &["for-each-ref"]).unwrap();
        for own in [false, true] {
            let err = repo.layer(&on, "price", own, true).unwrap_err();
            assert!(err.contains("stack.json"), "{err}");
            assert_eq!(git(&on.path, &["symbolic-ref", "HEAD"]).unwrap(), "refs/heads/main");
            assert_eq!(git(&on.path, &["for-each-ref"]).unwrap(), refs);
            assert_eq!(git(&on.path, &["show", ":cart"]).unwrap(), "staged");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "edited");
            assert_eq!(repo.parent_of("above").as_deref(), Some("main"));
            assert_eq!(repo.parent_of("price"), None);
        }
        let _ = std::fs::remove_dir_all(on.path.parent().unwrap());
    }

    #[test]
    fn failed_layer_record_keeps_a_commit_and_reports_a_blocked_return() {
        use std::os::unix::fs::PermissionsExt;
        let (repo, on) = unsavable_stack("layer-commit");
        let hooks = repo.common.join("test-hooks");
        std::fs::create_dir(&hooks).unwrap();
        git(&on.path, &["config", "core.hooksPath", hooks.to_str().unwrap()]).unwrap();
        let hook = hooks.join("post-checkout");
        std::fs::write(&hook, r#"#!/bin/sh
set -e
branch=$(git branch --show-current)
if [ "$branch" = blocked ]; then exit 1; fi
if [ "$branch" != main ]; then
    echo saved > cart
    git add cart
    git -c user.name=t -c user.email=t@t commit -qm saved
    if [ "$branch" = busy ]; then echo edited > cart; fi
fi
"#).unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        let refs = git(&on.path, &["for-each-ref"]).unwrap();
        repo.layer(&on, "blocked", false, false).unwrap_err();
        assert_eq!(git(&on.path, &["branch", "--show-current"]).unwrap(), "main");
        assert_eq!(git(&on.path, &["for-each-ref"]).unwrap(), refs);
        for (branch, checkout) in [("price", "main"), ("busy", "busy")] {
            let err = repo.layer(&on, branch, false, false).unwrap_err();
            assert!(err.contains("stack.json") && err.contains(branch) && err.contains(checkout), "{err}");
            assert_eq!(git(&on.path, &["branch", "--show-current"]).unwrap(), checkout);
            assert_eq!(git(&on.path, &["show", &format!("{branch}:cart")]).unwrap(), "saved");
            assert_eq!(repo.parent_of(branch), None);
        }
        assert_eq!(std::fs::read_to_string(on.path.join("cart")).unwrap(), "edited\n");
        let _ = std::fs::remove_dir_all(on.path.parent().unwrap());
    }

    #[test]
    fn a_branchs_lines_changed_since_its_base() {
        let (dir, home) = temp_repo("lines");
        let w = Repo::at(&dir, home).unwrap().create("fix", None, None).unwrap();
        assert_eq!(lines_changed(&w.path, "main", "fix").unwrap(), (0, 0));
        std::fs::write(w.path.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(w.path.join("b.bin"), [0u8, 1, 2]).unwrap();
        assert!(dirty(&w.path).unwrap());
        for args in [&["add", "."][..], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "two"]] {
            git(&w.path, args).unwrap();
        }
        std::fs::write(w.path.join("a.txt"), "one\n").unwrap();
        git(&w.path, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "three"]).unwrap();
        assert_eq!(lines_changed(&w.path, "main", "fix").unwrap(), (1, 0), "against the base, not the last commit; a binary file counts none");
        let from = git(&w.path, &["rev-parse", "HEAD"]).unwrap();
        let renamed = "moved\tname.txt";
        git(&w.path, &["mv", "a.txt", renamed]).unwrap();
        git(&w.path, &["rm", "-q", "b.bin"]).unwrap();
        std::fs::write(w.path.join("c.txt"), "new\n").unwrap();
        git(&w.path, &["add", "."]).unwrap();
        git(&w.path, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "move"]).unwrap();
        let files = changed_files(&w.path, &from, "HEAD").unwrap();
        assert_eq!(files.len(), 3);
        assert!(files.contains(&ChangedFile { path: renamed.into(), kind: Change::Modified, added: 0, deleted: 0 }));
        assert!(files.contains(&ChangedFile { path: "b.bin".into(), kind: Change::Deleted, added: 0, deleted: 0 }));
        assert_eq!(lines_changed(&w.path, &from, "HEAD").unwrap(), (1, 0));
        assert!(!dirty(&w.path).unwrap());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn made_listed_found_and_taken_away_as_mallee_does() {
        let (dir, home) = temp_repo("lifecycle");
        let repo = Repo::at(&dir, home.clone()).unwrap();
        assert_eq!(repo.root, dir);
        assert_eq!(repo.base(), "main");

        let a = repo.create("fix-retry", None, None).unwrap();
        assert_eq!((a.name.as_str(), a.path.clone()), ("bondi", PathBuf::from(format!("{}.bondi", dir.display()))));
        assert_eq!(repo.create("fix-retry", None, None).unwrap(), a, "a branch in a worktree is that worktree");
        assert!(repo.create("fix-retry", None, Some("other")).unwrap_err().contains("already checked out as bondi"));
        let b = repo.create("menu", Some("main"), Some("menu")).unwrap();
        assert_eq!(b.name, "menu");
        assert!(repo.create("x", None, Some("a.b")).is_err());
        assert!(repo.create("bad name", None, None).unwrap_err().contains("not a valid branch name"));

        let all = repo.worktrees().unwrap();
        let said: Vec<_> = all.iter().map(|w| (w.name.as_str(), w.branch.as_deref(), w.main, w.adopted)).collect();
        assert_eq!(said, [("shop", Some("main"), true, false), ("bondi", Some("fix-retry"), false, true), ("menu", Some("menu"), false, true)]);
        assert_eq!((all[0].git_dir.clone(), all[1].git_dir.clone()), (dir.join(".git"), dir.join(".git/worktrees/shop.bondi")));

        // found by name, branch, folder and path; and the one a folder is in
        assert_eq!(repo.resolve("Bondi").unwrap().path, a.path);
        assert_eq!(repo.resolve("menu").unwrap().path, b.path);
        assert_eq!(repo.resolve(&a.path.display().to_string()).unwrap().path, a.path);
        assert_eq!(repo.resolve("shop").unwrap().path, dir);
        std::fs::create_dir_all(a.path.join("deep/er")).unwrap();
        assert_eq!(repo.here(&a.path.join("deep/er")).unwrap().name, "bondi");
        assert!(repo.resolve("nowhere").is_err());

        // mallee's files, as mallee writes them
        let written = std::fs::read_to_string(dir.join(".git/mallee/worktrees.json")).unwrap();
        assert_eq!(written, format!("[\n  {{\n    \"path\": \"{}\",\n    \"name\": \"bondi\"\n  }},\n  {{\n    \"path\": \"{}\",\n    \"name\": \"menu\"\n  }}\n]\n", a.path.display(), b.path.display()));
        assert!(std::fs::read_to_string(home.join("names.json")).unwrap().contains("\"bondi\": "));

        // uncommitted work keeps it, unless forced; its name goes back to the pool, its branch stays
        std::fs::write(a.path.join("wip"), "x").unwrap();
        assert!(repo.remove("bondi", false).unwrap_err().contains("uncommitted"));
        assert_eq!(repo.remove("fix-retry", true).unwrap().name, "bondi");
        assert!(!a.path.exists());
        assert!(repo.remove("shop", true).is_err(), "the main checkout is not taken away");
        assert_eq!(repo.records().unwrap().len(), 1);
        assert_eq!(repo.create("again", None, None).unwrap().name, "bondi");
        assert!(git(&dir, &["rev-parse", "--verify", "refs/heads/fix-retry"]).is_ok());

        // a layer on menu, in a worktree of its own; what is on menu now says so
        let menu = repo.resolve("menu").unwrap();
        let (branch, made) = repo.layer(&menu, "menu-icons", true, false).unwrap();
        assert_eq!((branch.as_str(), made.map(|r| r.name)), ("menu-icons", Some("manly".to_string())));
        assert_eq!(repo.resolve("menu-icons").unwrap().base, "menu");
        assert_eq!(repo.resolve("menu").unwrap().base, "main");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn a_worktree_that_lost_its_git_is_never_taken_for_the_one_around_it() {
        let (dir, home) = temp_repo("inner");
        let repo = Repo::at(&dir, home).unwrap();
        let outer = repo.create("outer", None, None).unwrap().path;
        let inner = outer.join("inner");
        let path = inner.display().to_string();
        git(&dir, &["worktree", "add", "-q", "-b", "inner", &path]).unwrap();
        assert_eq!(repo.resolve(&path).unwrap().path, inner);
        std::fs::create_dir(inner.join("src")).unwrap();
        std::fs::remove_file(inner.join(".git")).unwrap();
        // git still lists it, and there is nothing uncommitted around it to stop a removal
        assert!(repo.worktrees().unwrap().iter().any(|w| w.path == inner) && !dirty(&outer).unwrap());
        assert!(repo.resolve(&path).unwrap_err().contains("lost its .git"));
        for asked in [path.clone(), format!("{path}/src")] {
            assert!(repo.remove(&asked, true).unwrap_err().contains("lost its .git") && outer.exists(), "{asked}");
        }
        for dir in [inner.clone(), inner.join("src")] {
            assert!(repo.here(&dir).unwrap_err().contains("lost its .git"), "{}", dir.display());
        }
        // a folder of the outer one still finds that one
        std::fs::create_dir(outer.join("src")).unwrap();
        assert_eq!(repo.resolve(&outer.join("src").display().to_string()).unwrap().path, outer);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn config_read_as_mallee_reads_it() {
        let (dir, home) = temp_repo("config");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("config.toml"), "prefix = \"me/\"\nnames = [\"a\"]\n[dotfiles]\nsetup = [\"x\"]\n").unwrap();
        std::fs::write(dir.join(".mallee.toml"), "names = [\"Own\"]\n").unwrap();
        std::fs::create_dir_all(dir.join(".git/mallee")).unwrap();
        std::fs::write(dir.join(".git/mallee/config.toml"), "base = \"main\"\nsetup = [\"npm\", \"ci\"]\n").unwrap();
        let repo = Repo::at(&dir, home).unwrap();
        assert_eq!(repo.config, Config { base: Some("main".into()), prefix: Some("me/".into()), names: vec!["Own".into()], setup: vec!["npm".into(), "ci".into()], ..Config::default() });
        let r = repo.create("thing", None, None).unwrap();
        assert_eq!(r.name, "own");
        assert_eq!(repo.resolve("own").unwrap().branch.as_deref(), Some("me/thing"));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn readied_as_mallee_readies_a_new_worktree() {
        let (dir, home) = temp_repo("prepare");
        let write = |p: &str, s: &str| {
            std::fs::create_dir_all(dir.join(p).parent().unwrap()).unwrap();
            std::fs::write(dir.join(p), s).unwrap();
        };
        let commit = |m: &str, when: &str| {
            git(&dir, &["add", "-A"]).unwrap();
            let out = Command::new("git").current_dir(&dir).env("GIT_COMMITTER_DATE", when).args(["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", m]).output().unwrap();
            assert!(out.status.success());
        };
        write("old.txt", "a\n");
        write(".gitignore", "node_modules/\n");
        write("README.md", "fixture\n");
        commit("old", "2024-03-01T12:00:00Z");
        write("new.txt", "b\n");
        commit("newer", "2025-06-01T12:00:00Z");
        write("node_modules/left-pad/index.js", "module.exports = 1\n");
        write("app/.env.local", "SECRET=1\n");
        write("README.md", "changed in the main checkout, not committed\n");
        let mut repo = Repo::at(&dir, home).unwrap();
        repo.config.clone = ["node_modules", "app/.env*", "README.md", "not-there"].map(String::from).to_vec();
        repo.config.commit_times = true;

        let r = repo.create("due-dates", None, None).unwrap();
        let read = |p: &Path| std::fs::read_to_string(p).unwrap();
        assert_eq!(read(&r.path.join("node_modules/left-pad/index.js")), "module.exports = 1\n");
        assert_eq!(read(&r.path.join("app/.env.local")), "SECRET=1\n");
        assert_eq!(read(&r.path.join("README.md")), "fixture\n", "what the worktree has is not copied over");
        // a copy, not a link: the worktree's changes stay its own
        std::fs::write(r.path.join("node_modules/left-pad/index.js"), "mine").unwrap();
        assert_eq!(read(&dir.join("node_modules/left-pad/index.js")), "module.exports = 1\n");
        let dated = |f: &str| std::fs::metadata(r.path.join(f)).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        assert_eq!((dated("old.txt"), dated("new.txt")), (1709294400, 1748779200));

        repo.config.clone = vec!["../elsewhere".into()];
        assert!(repo.create("outside", None, None).unwrap_err().contains("inside the repository"));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
