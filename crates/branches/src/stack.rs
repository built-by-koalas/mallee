//! Stacks: a branch on a branch. `<git common dir>/mallee/stack.json` says each layer's parent
//! (`{"parents": {branch: parent}, "names": {stack: bottom}}`, or the older flat `{branch: parent}`),
//! as mallee's stack package keeps it.

use crate::records::write;
use crate::{Repo, git};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod atomic;

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    parents: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    names: BTreeMap<String, String>,
}

fn read(path: &Path) -> Result<File, String> {
    let data = match crate::at::read(path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(File::default()),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    let v: serde_json::Value = serde_json::from_slice(&data).map_err(|e| format!("read {}: {e}", path.display()))?;
    if v.get("parents").is_some_and(|p| p.is_object()) {
        return serde_json::from_value(v).map_err(|e| format!("read {}: {e}", path.display()));
    }
    Ok(File { parents: serde_json::from_value(v).map_err(|e| format!("read {}: {e}", path.display()))?, names: BTreeMap::new() })
}

/// The layer under a branch, None where it is in no stack.
pub fn parent_of(path: &Path, branch: &str) -> Option<String> {
    read(path).ok()?.parents.remove(branch).filter(|p| !p.is_empty())
}

fn detach(f: &mut File, branch: &str) -> bool {
    let under = f.parents.remove(branch);
    let above: Vec<String> = f.parents.iter().filter(|(_, on)| *on == branch).map(|(b, _)| b.clone()).collect();
    for b in &above {
        match &under {
            Some(u) if u != b => { f.parents.insert(b.clone(), u.clone()); }
            _ => { f.parents.remove(b); }
        }
    }
    let next = above.first().filter(|_| under.is_some()).cloned();
    f.names.retain(|_, bottom| bottom != branch || next.is_some());
    for bottom in f.names.values_mut().filter(|b| *b == branch) {
        bottom.clone_from(next.as_ref().expect("kept only with a next layer"));
    }
    under.is_some()
}

/// A branch put on a parent: beside the layers already on it (a fork), or, with `insert`, between
/// the parent and them, which are on the branch after (mallee's Record).
pub fn record(path: &Path, branch: &str, parent: &str, insert: bool) -> Result<(), String> {
    if branch == parent {
        return Err(format!("{branch} cannot be stacked on itself"));
    }
    let mut f = read(path)?;
    detach(&mut f, branch);
    for (above, on) in f.parents.iter_mut().filter(|_| insert) {
        if on == parent && above != branch {
            *on = branch.to_string();
        }
    }
    f.parents.insert(branch.to_string(), parent.to_string());
    write(path, &f)
}

/// A branch taken out of its stack (landed, or no longer wanted), the branch itself kept: what was on
/// it goes on what it was on, and a stack named from it is named from the layer that takes its place.
pub fn forget(path: &Path, branch: &str) -> Result<(), String> {
    let mut f = read(path)?;
    if !detach(&mut f, branch) {
        return Err(format!("{branch} is in no stack"));
    }
    write(path, &f)
}

/// A layer of a stack, bottom first, as mallee's stack package says one.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Layer {
    pub branch: String,
    /// the layer under it; the base for the bottom one
    pub parent: String,
    /// merged into the base
    pub landed: bool,
    /// its commits its parent has not
    pub ahead: u32,
    /// the layer under it has commits it lacks: a restack is due
    pub needs_restack: bool,
    /// the bottom layer is behind the base, which moved on: a restack takes it, but nothing in the
    /// stack is out of step
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub base_moved: bool,
    /// the branch asked about
    pub current: bool,
    /// the worktree it is checked out in, by mallee's name for it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
}

/// A branch's stack, bottom first, as git has its branches now (Store.Of): from the bottom under
/// the branch up, the first child by name where a layer has several. A branch in no stack is a
/// stack of one, on the base.
pub fn layers(path: &Path, dir: &Path, branch: &str, base: &str) -> Result<Vec<Layer>, String> {
    let ask = |args: &[&str]| Ok(git(dir, args).unwrap_or_default());
    let parents = read(path)?.parents;
    walk(&parents, branch, base, &tips(None, ask)?.local, base, ask)
}

#[derive(Default)]
struct Tips {
    local: BTreeMap<String, String>,
    base: String,
}

// One snapshot for the guards and their comparisons. A remote-tracking base is
// a parent only, never a substitute for a missing local layer.
fn tips(guard_base: Option<&str>, ask: impl Fn(&[&str]) -> Result<String, String>) -> Result<Tips, String> {
    let mut args = vec!["for-each-ref", "--format=%(refname) %(refname:short) %(objectname)", "refs/heads"];
    let base = guard_base.unwrap_or_default();
    let suffix = base.strip_prefix("refs/remotes/").or_else(|| base.strip_prefix("remotes/")).unwrap_or(base);
    let remote = format!("refs/remotes/{suffix}");
    if !base.is_empty() { args.push(&remote); }
    let mut tips = Tips::default();
    for line in ask(&args)?.lines() {
        let Some((full, rest)) = line.split_once(' ') else { continue };
        let Some((short, tip)) = rest.split_once(' ') else { continue };
        if guard_base.is_none() {
            tips.local.insert(short.to_owned(), tip.to_owned());
            continue;
        }
        let local = full.strip_prefix("refs/heads/");
        if let Some(branch) = local {
            // A tag can share the name. Keep the layer, but don't offer a guard for an ambiguous spelling.
            tips.local.insert(branch.to_owned(), if branch == short { tip.to_owned() } else { String::new() });
        }
        if full == base || short == base && (full == remote || local == Some(short)) {
            tips.base = tip.to_owned();
        }
    }
    Ok(tips)
}

fn walk(parents: &BTreeMap<String, String>, branch: &str, base: &str, heads: &BTreeMap<String, String>, base_rev: &str,
        ask: impl Fn(&[&str]) -> Result<String, String>) -> Result<Vec<Layer>, String> {
    let mut bottom = branch.to_string();
    let mut walked = BTreeSet::from([bottom.clone()]);
    while let Some(p) = parents.get(&bottom).filter(|p| *p != base && !p.is_empty()) {
        if !walked.insert(p.clone()) {
            break;
        }
        bottom = p.clone();
    }
    // the whole tree on the bottom layer, each layer before those on it (a fork's branches in name
    // order, each with all that is on it before the next): a stack is the tree with no forks
    let mut ordered = vec![];
    let mut seen = BTreeSet::new();
    let mut todo = vec![bottom];
    while let Some(b) = todo.pop() {
        if !seen.insert(b.clone()) {
            continue;
        }
        // BTreeMap: in name order; pushed last first, so the first is taken next
        todo.extend(parents.iter().filter(|(above, on)| **on == b && !seen.contains(*above)).map(|(above, _)| above.clone()).rev());
        ordered.push(b);
    }
    let merged: BTreeSet<String> = match base_rev {
        "" => BTreeSet::new(),
        b => ask(&["branch", "--format=%(refname:short)", "--merged", b])?.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect(),
    };
    let mut out = vec![];
    for name in ordered.into_iter().filter(|n| heads.contains_key(n)) {
        let parent = parents.get(&name).filter(|p| !p.is_empty()).cloned().unwrap_or_else(|| base.to_string());
        let under = if parent == base { base_rev } else { heads.get(&parent).map_or("", String::as_str) };
        let (behind, ahead) = match (under, heads[&name].as_str()) {
            ("", _) | (_, "") => (0, 0),
            (p, tip) => behind_ahead(&ask(&["rev-list", "--left-right", "--count", &format!("{p}...{tip}")])?),
        };
        let landed = !base.is_empty() && merged.contains(&name);
        out.push(Layer {
            needs_restack: !landed && parent != base && heads.get(&parent).is_some_and(|s| !s.is_empty()) && behind > 0,
            base_moved: !landed && parent == base && behind > 0,
            current: name == branch,
            branch: name,
            parent,
            landed,
            ahead,
            worktree: None,
        });
    }
    Ok(out)
}

/// The commits `head` lacks of `base`, and those it has that `base` has not; none when git cannot say.
fn behind_ahead(out: &str) -> (u32, u32) {
    let mut n = out.split_whitespace().map(|w| w.parse().unwrap_or(0));
    (n.next().unwrap_or(0), n.next().unwrap_or(0))
}

#[derive(Debug, Serialize)]
pub struct SidebarLayer {
    pub position: usize,
    pub branch: String,
    pub parent: String,
    pub tip: String,
    pub parent_tip: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub open_elsewhere: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub behind: Option<bool>,
}

/// A project's recorded stacks, including layers without a checkout. Don't wake git for an ordinary project.
pub fn stacks(dir: &Path) -> Result<Vec<Vec<SidebarLayer>>, String> {
    let git = dir.join(".git");
    if !git.is_file() && !git.join("mallee/stack.json").is_file() { return Ok(vec![]); }
    let repo = Repo::open(dir)?;
    let parents = read(&repo.mallee_dir().join("stack.json"))?.parents;
    if parents.is_empty() { return Ok(vec![]); }
    let base = repo.base();
    let trees = repo.listed()?;
    let ask = |args: &[&str]| -> Result<String, String> {
        let out = std::process::Command::new("git").current_dir(dir).args(["-c", "core.warnAmbiguousRefs=true"]).args(args)
            .env("GIT_NO_LAZY_FETCH", "1").env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
        if !out.status.success() { return Err("Couldn't read the local branches.".into()); }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let Tips { local: heads, base: base_tip } = tips(Some(&base), ask)?;
    let mut stacks = vec![];
    let mut seen = BTreeSet::new();
    for branch in parents.keys() {
        if seen.contains(branch) || branch == &base { continue; }
        let layers = walk(&parents, branch, &base, &heads, &base_tip, ask)?;
        // A stale record of a deleted tip may still lead to the same surviving stack.
        if layers.is_empty() || seen.contains(&layers[0].branch) { continue; }
        let names: BTreeSet<_> = layers.iter().map(|l| l.branch.clone()).collect();
        stacks.push(layers.into_iter().enumerate().map(|(i, layer)| {
            seen.insert(layer.branch.clone());
            let worktree = trees.iter().find(|t| t.branch.as_ref() == Some(&layer.branch)).map(|t| t.path.clone());
            let tip = heads[&layer.branch].clone();
            let parent_tip = if layer.parent == base { base_tip.clone() } else { heads.get(&layer.parent).cloned().unwrap_or_default() };
            let known = !tip.is_empty() && !parent_tip.is_empty() && (layer.parent == base || names.contains(&layer.parent));
            let behind = known.then_some(layer.needs_restack || layer.base_moved);
            SidebarLayer { position: i + 1, branch: layer.branch, parent: layer.parent, tip, parent_tip, worktree, open_elsewhere: false, behind }
        }).collect());
    }
    Ok(stacks)
}

#[test]
fn sidebar_tips_follow_the_exact_parent_including_a_remote_base() {
    let dir = std::env::temp_dir().join(format!("mallee-sidebar-tips-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let g = |args: &[&str]| git(&dir, args).unwrap();
    let commit = |name: &str| {
        g(&["-c", "user.name=test", "-c", "user.email=test@example.org", "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-qm", name]);
        g(&["rev-parse", "HEAD"])
    };
    g(&["init", "-q", "-b", "main"]);
    let remote = commit("upstream");
    g(&["update-ref", "refs/remotes/origin/main", &remote]);
    commit("local");
    std::fs::write(dir.join(".mallee.toml"), "base = 'origin/main'\n").unwrap();
    let file = dir.join(".git/mallee/stack.json");
    let add = |branch: &str, parent: &str| {
        g(&["checkout", "-qb", branch]);
        record(&file, branch, parent, false).unwrap();
        commit(branch)
    };
    let one = add("one", "origin/main");
    let two = add("two", "one");
    let rows = stacks(&dir).unwrap().pop().unwrap();
    assert_eq!((&rows[0].tip, &rows[0].parent_tip), (&one, &remote));
    assert_eq!((&rows[1].tip, &rows[1].parent_tip), (&two, &one));
    g(&["update-ref", "-d", "refs/remotes/origin/main"]);
    let rows = stacks(&dir).unwrap().pop().unwrap();
    assert!(rows[0].parent_tip.is_empty() && rows[0].behind.is_none());
    assert_eq!(rows[1].parent_tip, one);
    g(&["update-ref", "refs/tags/one", &remote]);
    let rows = stacks(&dir).unwrap().pop().unwrap();
    assert!(rows[0].tip.is_empty() && rows[1].parent_tip.is_empty() && rows[1].behind.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

fn is_ancestor(dir: &Path, ancestor: &str, descendant: &str) -> bool {
    git(dir, &["merge-base", "--is-ancestor", ancestor, descendant]).is_ok()
}

/// The first line of what failed: git's own words, after the command `git` said.
fn first_line(e: &str) -> &str {
    let e = e.split_once(": ").map_or(e, |(_, said)| said);
    e.lines().next().unwrap_or("")
}

fn checkout(dir: &Path, branch: &str) -> Result<(), String> {
    git(dir, &["checkout", branch]).map(|_| ()).map_err(|e| format!("move to {branch}: {}", first_line(&e)))
}

pub(crate) fn switch(dir: &Path, branch: &str) -> Result<(), String> {
    git(dir, &["switch", "--no-guess", "--no-overwrite-ignore", "--no-recurse-submodules", "--", branch]).map(drop)
}

/// What a rebase stopped by a conflict says.
pub const REBASE_STOPPED: &str = "Resolve it, `git add` it, `git rebase --continue`, then restack again";

/// The folder git keeps a rebase in while it is under way in the worktree at `dir`.
fn rebasing(dir: &Path) -> Option<PathBuf> {
    ["rebase-merge", "rebase-apply"].iter().find_map(|p| git(dir, &["rev-parse", "--git-path", p]).ok().map(|at| dir.join(at)).filter(|at| crate::at::exists(at)))
}

/// The branch whose rebase stopped halfway in the worktree at `dir`: git has none checked out until it goes on.
pub fn stopped(dir: &Path) -> Option<String> {
    let head = crate::at::read(&rebasing(dir)?.join("head-name")).ok()?;
    String::from_utf8_lossy(&head).trim().strip_prefix("refs/heads/").map(String::from)
}

/// Kept in git's own folder of the rebase, so it goes with it: the branch the worktree was on before.
const FROM: &str = "mallee-restack-from";

impl Repo {
    /// The stack of `branch`, as checked out at `dir`, each layer with the worktree it is in: on
    /// `base`, the repository's base when None.
    pub fn layers(&self, dir: &Path, branch: &str, base: Option<&str>) -> Result<Vec<Layer>, String> {
        let base = base.map_or_else(|| self.base(), String::from);
        let mut all = layers(&self.mallee_dir().join("stack.json"), dir, branch, &base)?;
        let trees = self.worktrees()?;
        for l in &mut all {
            l.worktree = trees.iter().find(|w| w.branch.as_deref() == Some(l.branch.as_str())).map(|w| w.name.clone());
        }
        Ok(all)
    }

    /// The layer under a branch in its stack, None where it is in none.
    pub fn parent_of(&self, branch: &str) -> Option<String> {
        parent_of(&self.mallee_dir().join("stack.json"), branch)
    }

    /// Each layer of `branch`'s stack, checked out at `dir`, rebased onto its parent where it no
    /// longer sits on it (Restack): those rebased, bottom first; the worktree back on `branch`
    /// after. Refused with uncommitted work, which a rebase rewrites history under, and before the first
    /// step where one of them is checked out in another worktree: git leaves such a branch alone.
    pub fn restack(&self, dir: &Path, branch: &str, base: Option<&str>) -> Result<Vec<Layer>, String> {
        self.restack_inner(dir, branch, base, None)
    }

    fn restack_inner(&self, dir: &Path, branch: &str, base: Option<&str>, mut undo: Option<&mut atomic::Undo>) -> Result<Vec<Layer>, String> {
        let base = base.map_or_else(|| self.base(), String::from);
        let layers = layers(&self.mallee_dir().join("stack.json"), dir, branch, &base)?;
        match crate::dirty(dir) {
            Err(e) => return Err(format!("cannot tell whether {} is clean, so nothing is restacked: {e}", dir.display())),
            Ok(true) => return Err("there are uncommitted changes — a restack rewrites history under them".into()),
            Ok(false) => {}
        }
        let mut moves = BTreeSet::new();
        for l in &layers {
            if !l.landed && (moves.contains(l.parent.as_str()) || !is_ancestor(dir, &l.parent, &l.branch)) { moves.insert(l.branch.as_str()); }
        }
        if let Some((held, at)) = self.held(dir)?.into_iter().find(|(b, _)| b != branch && moves.contains(b.as_str())) {
            let copy = at.file_name().unwrap_or(at.as_os_str()).to_string_lossy();
            return Err(format!("{held} is open in another copy, {copy}. Switch that copy to another branch first."));
        }
        let before: BTreeMap<&str, String> = layers.iter().map(|l| (l.branch.as_str(), git(dir, &["rev-parse", &l.branch]).unwrap_or_default())).collect();
        if undo.is_some() {
            atomic::check(dir, &layers, &moves, &base)?;
        }
        let mut moved = vec![];
        for l in &layers {
            if l.landed || is_ancestor(dir, &l.parent, &l.branch) {
                continue;
            }
            let old = match before.get(l.parent.as_str()).filter(|o| !o.is_empty() && is_ancestor(dir, o, &l.branch)) {
                Some(o) => o.clone(),
                None => git(dir, &["merge-base", "--fork-point", &l.parent, &l.branch]).or_else(|_| git(dir, &["merge-base", &l.parent, &l.branch])).unwrap_or_default(),
            };
            let rebased = if let Some(log) = undo.as_deref_mut() {
                log.rebase(self, dir, l, &old, &before[l.branch.as_str()])
            } else {
                checkout(dir, &l.branch)?;
                git(dir, &["rebase", "--onto", &l.parent, &old, &l.branch]).map(|_| ())
            };
            if let Err(e) = rebased {
                let Some(at) = rebasing(dir) else { return Err(format!("restack {} onto {}: {}", l.branch, l.parent, first_line(&e))) };
                let files = git(dir, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default().lines().collect::<Vec<_>>().join(", ");
                let files = if files.is_empty() { String::new() } else { format!(" in {files}") };
                let stopped = format!("Stopped at {}, on its way onto {}: a conflict{files}.", l.branch, l.parent);
                if undo.is_some() { return Err(stopped); }
                // ponytail: only here; undone on another machine through a prefix, it stays on the layer it stopped at
                if crate::at::At::now().is_here() { let _ = std::fs::write(at.join(FROM), branch); }
                return Err(format!("{stopped} {REBASE_STOPPED}; or undo it with `mallee stack restack --abort`"));
            }
            moved.push(l.clone());
        }
        if undo.is_some() {
            if !moved.is_empty() { switch(dir, branch)?; }
        } else {
            checkout(dir, branch)?;
        }
        Ok(moved)
    }

    /// The branches git holds for a worktree, and where: checked out there (its folder may be gone), or in a rebase that stopped there.
    pub(crate) fn held(&self, dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
        let said = git(dir, &["for-each-ref", "--format=%(refname:lstrip=2)%09%(worktreepath)", "refs/heads"])?;
        let mut all: Vec<_> = said.lines().filter_map(|l| l.split_once('\t')).filter(|(_, at)| !at.is_empty()).map(|(b, at)| (b.to_string(), PathBuf::from(at))).collect();
        all.extend(self.worktrees()?.into_iter().filter_map(|w| Some((stopped(&w.path)?, w.path))));
        Ok(all)
    }

    /// A restack stopped by a conflict in the worktree at `dir` undone: the layer it stopped at as it was, and the
    /// worktree back on the branch it was on. What was resolved so far is lost; layers restacked before it stay so.
    pub fn undo_restack(&self, dir: &Path) -> Result<String, String> {
        let layer = stopped(dir).ok_or("no restack is stopped here")?;
        let from = rebasing(dir).and_then(|at| crate::at::read(&at.join(FROM)).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
        git(dir, &["rebase", "--abort"]).map_err(|e| format!("undo the restack of {layer}: {}", first_line(&e)))?;
        if let Some(from) = from.filter(|b| *b != layer) { checkout(dir, &from)?; }
        Ok(layer)
    }

    /// The worktree at `dir` moved, in place, to the layer above its branch (`up`) or below it: the
    /// branch it is on now; None at the top or the bottom. Refused with uncommitted changes to
    /// tracked files, which would go with it.
    pub fn step(&self, dir: &Path, up: bool, base: Option<&str>) -> Result<Option<String>, String> {
        let branch = git(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"]).map_err(|_| format!("{} is detached, and a stack is made of branches", dir.display()))?;
        let base = base.map_or_else(|| self.base(), String::from);
        let layers = layers(&self.mallee_dir().join("stack.json"), dir, &branch, &base)?;
        let here = layers.iter().find(|l| l.current).ok_or(format!("{branch} is not in a stack"))?;
        // up: the first layer on this one (of a fork, in name order); down: the one under it
        let Some(next) = (if up { layers.iter().find(|l| l.parent == branch && l.branch != branch) } else { layers.iter().find(|l| l.branch == here.parent && l.branch != branch) }) else { return Ok(None) };
        match git(dir, &["--no-optional-locks", "status", "--porcelain", "-uno"]) {
            Err(e) => return Err(format!("cannot tell whether {} is clean, so it stays on {branch}: {e}", dir.display())),
            Ok(s) if !s.is_empty() => return Err(format!("{branch} has uncommitted changes — commit or stash them first, or they go with you to {}", next.branch)),
            Ok(_) => {}
        }
        checkout(dir, &next.branch)?;
        Ok(Some(next.branch.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_goes_between_a_parent_and_what_was_on_it() {
        let dir = std::env::temp_dir().join(format!("mallee-branches-stack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stack.json");
        std::fs::write(&path, r#"{"top": "bottom"}"#).unwrap();
        assert_eq!(parent_of(&path, "top").as_deref(), Some("bottom"));
        record(&path, "middle", "bottom", true).unwrap();
        assert_eq!(parent_of(&path, "top").as_deref(), Some("middle"));
        assert_eq!(parent_of(&path, "bottom"), None);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\n  \"parents\": {\n    \"middle\": \"bottom\",\n    \"top\": \"middle\"\n  }\n}\n");
        // without insert: beside what is on it, a fork
        record(&path, "side", "bottom", false).unwrap();
        assert_eq!(parent_of(&path, "middle").as_deref(), Some("bottom"));
        assert_eq!(parent_of(&path, "side").as_deref(), Some("bottom"));
        // taken out: what was on it goes on what it was on
        forget(&path, "middle").unwrap();
        assert_eq!(parent_of(&path, "middle"), None);
        assert_eq!(parent_of(&path, "top").as_deref(), Some("bottom"));
        assert!(forget(&path, "middle").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reusing_a_branch_name_never_loops_and_existing_loops_still_show() {
        let dir = std::env::temp_dir().join(format!("mallee-branches-stack-loop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| {
            let out = std::process::Command::new("git").current_dir(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.org"]).args(args).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        g(&["init", "-q", "-b", "main"]);
        g(&["commit", "-q", "--allow-empty", "-m", "start"]);
        g(&["branch", "a"]);
        g(&["branch", "b"]);

        let path = dir.join("stack.json");
        record(&path, "a", "main", false).unwrap();
        record(&path, "b", "a", false).unwrap();
        record(&path, "a", "b", false).unwrap();
        assert_eq!(parent_of(&path, "b").as_deref(), Some("main"));
        assert_eq!(parent_of(&path, "a").as_deref(), Some("b"));
        assert!(record(&path, "a", "a", false).is_err());

        // an unrecorded root reused above its child detaches the stale link too
        std::fs::write(&path, r#"{"parents":{"b":"a"}}"#).unwrap();
        record(&path, "a", "b", false).unwrap();
        assert_eq!(parent_of(&path, "b"), None);
        assert_eq!(parent_of(&path, "a").as_deref(), Some("b"));

        // a loop already on disk still terminates and shows its branches
        std::fs::write(&path, r#"{"parents":{"a":"b","b":"a"}}"#).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let (p2, d2) = (path.clone(), dir.clone());
        std::thread::spawn(move || { let _ = tx.send(layers(&p2, &d2, "a", "main")); });
        let got = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("layers hung on a loop").unwrap();
        let names: Vec<&str> = got.iter().map(|l| l.branch.as_str()).collect();
        assert!(names.contains(&"a") && names.contains(&"b"), "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// git moves no branch that another worktree has: found out at the second layer, the first would be moved already, and this worktree on it.
    #[test]
    fn a_restack_with_a_layer_in_another_worktree_moves_nothing() {
        let top = std::env::temp_dir().join(format!("mallee-branches-restack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let (dir, other) = (top.join("shop"), top.join("shop.mail"));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |at: &Path, args: &[&str]| std::process::Command::new("git").current_dir(at).args(args).output().unwrap();
        let g = |at: &Path, args: &[&str]| {
            let out = run(at, args);
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let commit = |at: &Path, name: &str| {
            std::fs::write(at.join(name), name).unwrap();
            g(at, &["add", name]);
            g(at, &["commit", "-q", "-m", name]);
        };
        g(&dir, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.name", "t"), ("user.email", "t@example.org"), ("commit.gpgsign", "false")] { g(&dir, &["config", k, v]); }
        commit(&dir, "start");
        let repo = Repo::open(&dir).unwrap();
        let file = repo.mallee_dir().join("stack.json");
        for (name, on) in [("one", "main"), ("two", "one"), ("three", "two")] {
            g(&dir, &["checkout", "-q", "-b", name]);
            commit(&dir, name);
            record(&file, name, on, false).unwrap();
        }
        let refs = || g(&dir, &["for-each-ref", "refs/heads"]);
        let here = || g(&dir, &["symbolic-ref", "--short", "HEAD"]);
        let at = other.to_str().unwrap();
        // main moves on, so all three would move
        g(&dir, &["checkout", "-q", "main"]);
        commit(&dir, "later");
        g(&dir, &["checkout", "-q", "three"]);
        g(&dir, &["worktree", "add", "-q", at, "two"]);
        let before = refs();
        let refused = |why: &str| {
            let said = repo.restack(&dir, "three", Some("main")).unwrap_err();
            assert_eq!(said, "two is open in another copy, shop.mail. Switch that copy to another branch first.", "{why}");
            assert_eq!((refs(), here()), (before.clone(), "three".into()), "{why}");
        };
        refused("checked out there");
        // a rebase that stopped there has none checked out, and git holds its branch all the same
        assert!(!run(&other, &["rebase", "--force-rebase", "--exec", "false", "HEAD~1"]).status.success());
        assert_eq!(stopped(&other).as_deref(), Some("two"));
        refused("in a rebase there");
        g(&other, &["rebase", "--abort"]);
        // its folder taken away by hand
        std::fs::rename(&other, top.join("aside")).unwrap();
        refused("gone, and git doesn't know yet");
        std::fs::rename(top.join("aside"), &other).unwrap();
        // one that need not move is in nobody's way: work goes on in it, and those on it follow
        g(&other, &["checkout", "-q", "--detach"]);
        assert_eq!(repo.restack(&dir, "three", Some("main")).unwrap().len(), 3);
        g(&other, &["checkout", "-q", "one"]);
        commit(&other, "more");
        let moved: Vec<_> = repo.restack(&dir, "three", Some("main")).unwrap().into_iter().map(|l| l.branch).collect();
        assert_eq!((moved, here()), (vec!["two".to_string(), "three".into()], "three".into()));
        let _ = std::fs::remove_dir_all(&top);
    }
}
