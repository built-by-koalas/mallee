//! `mallee stack`: the stack the worktree here is in, on mallee-branches.

use std::{collections::HashMap, path::Path, sync::Arc};

pub use mallee_branches::stack::{Layer, REBASE_STOPPED, stopped};
pub(crate) use action::diff;
mod action;
mod idle;
pub(crate) use action::{action, locked};
pub(crate) use idle::opening;

pub const HELP: &str = "mallee stack [show]                 list branches and their parents, base first
mallee stack [show] --json          the current stack's layers in command order
mallee stack new <name> [--insert] [--worktree]
                                    a layer on the branch here, checked out here: beside those
                                    on it already (a fork), or under them with --insert; with
                                    --worktree in a worktree of its own (another agent works there)
mallee stack go <branch>             this worktree on another layer of its stack
mallee stack restack                 each layer rebased onto the one under it, where it moved on
mallee stack restack --abort         one a conflict stopped undone: that layer as it was before
mallee stack forget <branch>         a layer taken out of the stack, its branch kept: what was on it goes on its parent
mallee stack pr                      the gh pr create line for each layer, base first (printed, never run)

In Mallee, press Ctrl+Z then S or use /stack. The dot marks the checked-out branch.
  n new layer on the checked-out branch    i insert between it and its children
  ↑/↓ select    Enter switch    v review against parent    x twice remove from stack
  r restack     p copy PR commands    Esc back";

pub fn run(args: &[String]) -> Result<String, String> {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") { return Ok(HELP.into()); }
    run_in(&std::env::current_dir().map_err(|e| e.to_string())?, args)
}

/// Each stacked branch's parent, as `<repo>/.git/mallee/stack.json` keeps them (read from the main checkout's
/// folder when the worktrees refresh).
pub fn parents(main: &Path) -> std::collections::HashMap<String, String> {
    let v: serde_json::Value = std::fs::read(main.join(".git/mallee/stack.json")).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    let map = if v["parents"].is_object() { &v["parents"] } else { &v };
    map.as_object().map(|m| m.iter().filter_map(|(b, p)| Some((b.clone(), p.as_str()?.to_string()))).filter(|(_, p)| !p.is_empty()).collect()).unwrap_or_default()
}

/// Branches, in the order given, as their stacks make them a tree: each (its index, how deep); a layer
/// under the branch it is on, right after it, forks side by side in the order given.
pub fn tree(branches: &[String], parents: &std::collections::HashMap<String, String>) -> Vec<(usize, usize)> {
    let on = |i: usize| parents.get(&branches[i]).filter(|p| **p != branches[i] && branches.contains(p));
    let mut out: Vec<(usize, usize)> = vec![];
    let mut todo: Vec<(usize, usize)> = (0..branches.len()).filter(|&i| on(i).is_none()).rev().map(|i| (i, 0)).collect();
    while let Some((i, d)) = todo.pop() {
        if out.iter().any(|o| o.0 == i) {
            continue;
        }
        out.push((i, d));
        todo.extend((0..branches.len()).filter(|&j| j != i && on(j) == Some(&branches[i])).rev().map(|j| (j, d + 1)));
    }
    // a loop with no root: listed last, flat
    out.extend((0..branches.len()).filter(|i| !out.iter().any(|o| o.0 == *i)).map(|i| (i, 0)).collect::<Vec<_>>());
    out
}

/// Group recorded layers once per worktree refresh, including layers without checkouts.
pub fn groups(parents: &HashMap<String, String>) -> HashMap<String, Arc<[String]>> {
    let mut branches: Vec<_> = parents.keys().chain(parents.values()).cloned().collect();
    branches.sort();
    branches.dedup();
    let order = tree(&branches, parents);
    let mut groups = HashMap::new();
    for group in order.chunk_by(|_, (_, depth)| *depth > 0) {
        if group.len() < 2 { continue; }
        let names: Arc<[String]> = group.iter().map(|(i, _)| branches[*i].clone()).collect();
        for name in names.iter() { groups.insert(name.clone(), names.clone()); }
    }
    groups
}

/// The sidebar includes the local base and its forks. Read that same tree for display only.
fn listed(repo: &mallee_branches::Repo, dir: &Path, branch: &str) -> Result<Vec<mallee_branches::stack::Layer>, String> {
    let stacks = groups(&parents(&repo.root));
    let root = stacks.get(branch).and_then(|s| s.first()).map_or(branch, String::as_str);
    let mut layers = repo.layers(dir, root, None)?;
    for l in &mut layers { l.current = l.branch == branch; }
    Ok(layers)
}

/// The stack of the branch checked out at `here`, base first.
pub fn layers(here: &Path) -> Result<Vec<mallee_branches::stack::Layer>, String> {
    let repo = mallee_branches::Repo::open(here)?;
    let on = repo.here(here)?;
    let branch = on.branch.clone().or_else(|| stopped(&on.path)).ok_or(format!("{} is detached, and a stack is made of branches", on.name))?;
    listed(&repo, &on.path, &branch)
}

/// `mallee stack …` as run in the worktree at `here`: what it did, said.
pub fn run_in(here: &Path, args: &[String]) -> Result<String, String> {
    let here = here.to_path_buf();
    let repo = mallee_branches::Repo::open(&here)?;
    let on = repo.here(&here)?;
    let halfway = if on.branch.is_none() { stopped(&on.path) } else { None };
    let branch = || on.branch.clone().or(halfway.clone()).ok_or(format!("{} is detached, and a stack is made of branches", on.name));
    let words: Vec<&str> = args.iter().map(String::as_str).filter(|a| !matches!(*a, "--json" | "--insert" | "--worktree")).collect();
    let json = args.iter().any(|a| a == "--json");
    let insert = args.iter().any(|a| a == "--insert");
    let own = args.iter().any(|a| a == "--worktree");
    if let (Some(layer), ["new", ..] | ["go", _] | ["restack"]) = (&halfway, words.as_slice()) {
        return Err(format!("The restack stopped at {layer} for a conflict. {REBASE_STOPPED}; or undo it with `mallee stack restack --abort`"));
    }
    match words.as_slice() {
        [] | ["show"] => {
            if json {
                let layers = repo.layers(&on.path, &branch()?, None)?;
                return serde_json::to_string_pretty(&layers).map_err(|e| e.to_string());
            }
            let layers = listed(&repo, &on.path, &branch()?)?;
            Ok(layers.iter().enumerate().map(|(i, l)| {
                let mut line = format!("{} {} {}", if l.current { "●" } else { " " }, i + 1, l.branch);
                if l.parent == l.branch || l.parent.is_empty() { line.push_str(" · base"); }
                else { line.push_str(&format!(" on {}", l.parent)); }
                if l.current { line.push_str(" · checked out"); }
                if l.needs_restack { line.push_str(" · needs restack"); }
                line
            }).collect::<Vec<_>>().join("\n"))
        }
        ["new", name] => {
            if own {
                let parent = branch()?;
                let made = crate::branch::new_name(repo.config.prefix.as_deref().unwrap_or_default(), name);
                let place = crate::branch::next_place(&repo)?.unwrap_or_else(|| crate::alone::worktree_name(name));
                if repo.worktrees()?.iter().any(|w| w.branch.as_ref() == Some(&made)) {
                    return Err(format!("{made} already checked out"));
                }
                let wt = repo.create(&made, Some(&parent), Some(&place))?;
                mallee_branches::stack::record(&repo.common.join("mallee/stack.json"), &made, &parent, insert)
                    .map_err(|e| format!("Created {}, but could not record its stack: {e}", wt.path.display()))?;
                return Ok(format!("{made} on {parent}, in {}", wt.path.display()));
            }
            let (made, _) = repo.layer(&on, name, false, insert)?;
            Ok(format!("{made} on {}, checked out here", branch()?))
        }
        // a name typed into either app that is one of the flags, or none
        ["new"] => Err("Name the new layer, with no - first".into()),
        ["go", to] => {
            go(&on.path, &branch().unwrap_or_default(), to, false)
        }
        ["forget", b] => {
            mallee_branches::stack::forget(&repo.common.join("mallee/stack.json"), b)?;
            Ok(format!("{b} taken out of the stack, its branch kept"))
        }
        ["pr"] => Ok(pr_lines(&repo.layers(&on.path, &branch()?, None)?, &on.path).join("\n")),
        ["restack", "--abort"] => {
            let layer = repo.undo_restack(&on.path)?;
            Ok(format!("The restack of {layer} is undone: it is as it was before"))
        }
        ["restack"] => {
            let moved = repo.restack(&on.path, &branch()?, None)?;
            Ok(restacked(&moved))
        }
        _ => Err(HELP.into()),
    }
}

fn restacked(moved: &[Layer]) -> String {
    if moved.is_empty() { "nothing to restack".into() } else { moved.iter().map(|l| format!("restacked {} onto {}", l.branch, l.parent)).collect::<Vec<_>>().join("\n") }
}

fn go(dir: &Path, branch: &str, to: &str, exact: bool) -> Result<String, String> {
    if !git(dir, &["--no-optional-locks", "status", "--porcelain", "-uno"])?.is_empty() {
        return Err(format!("{branch} has uncommitted changes — commit or stash them first, or they go with you to {to}"));
    }
    if exact {
        git(dir, &["switch", "--quiet", "--no-guess", "--no-recurse-submodules", "--no-overwrite-ignore", "--", to])?;
    } else {
        git(dir, &["checkout", "--quiet", to])?;
    }
    Ok(format!("on {to}"))
}

/// A `gh pr create` line for each layer not landed, bottom first: based on the layer under it, titled by
/// its first commit; for a person to run, after pushing.
pub fn pr_lines(layers: &[mallee_branches::stack::Layer], dir: &Path) -> Vec<String> {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    layers.iter().filter(|l| l.parent != l.branch && !l.landed).map(|l| {
        let title = git(dir, &["log", "--reverse", "--format=%s", &format!("{}..{}", l.parent, l.branch)])
            .ok().and_then(|o| o.lines().next().map(str::to_string)).unwrap_or_else(|| l.branch.clone());
        format!("gh pr create --base {} --head {} --title {}", quote(&l.parent), quote(&l.branch), quote(&title))
    }).collect()
}

/// How many layers are under this one in its stack (a fork's branches each as deep as the other).
pub fn depth(layers: &[mallee_branches::stack::Layer], l: &mallee_branches::stack::Layer) -> usize {
    // a lone branch is on itself (main on main): never walked round; never deeper than the stack
    std::iter::successors(Some(l), |l| layers.iter().find(|p| p.branch == l.parent && p.branch != l.branch)).take(layers.len()).count() - 1
}

#[cfg(test)]
mod tests {
    #[test]
    fn branches_read_as_their_stacks_tree() {
        let b: Vec<String> = ["main", "ui", "feature", "api", "polish"].iter().map(|s| s.to_string()).collect();
        let p = [("ui", "feature"), ("api", "feature"), ("polish", "ui"), ("feature", "main"), ("main", "main")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let t: Vec<(&str, usize)> = tree(&b, &p).into_iter().map(|(i, d)| (b[i].as_str(), d)).collect();
        // main is on itself (a lone branch): a root, never its own child
        assert_eq!(t, vec![("main", 0), ("feature", 1), ("ui", 2), ("polish", 3), ("api", 2)]);
    }

    use super::*;

    #[test]
    fn a_layer_is_as_deep_as_the_layers_under_it_and_a_lone_branch_is_not_walked_round() {
        let l = |b: &str, p: &str| mallee_branches::stack::Layer { branch: b.into(), parent: p.into(), landed: false, ahead: 0, needs_restack: false, base_moved: false, current: false, worktree: None };
        let lone = [l("main", "main")];
        assert_eq!(depth(&lone, &lone[0]), 0);
        let fork = [l("one", "main"), l("alt", "one"), l("two", "one"), l("top", "two")];
        assert_eq!([0, 1, 1, 2], [depth(&fork, &fork[0]), depth(&fork, &fork[1]), depth(&fork, &fork[2]), depth(&fork, &fork[3])]);
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let o = std::process::Command::new("git").args(args).current_dir(dir).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

#[test]
fn each_layer_gets_a_pr_line_on_the_one_under_it_titled_by_its_first_commit() {
    let dir = std::env::temp_dir().join(format!("mallee-stack-pr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let g = |args: &[&str]| assert!(std::process::Command::new("git").current_dir(&dir).args(["-c", "user.name=k", "-c", "user.email=k@k"]).args(args).status().unwrap().success());
    g(&["init", "-q", "-b", "main"]);
    g(&["commit", "-q", "--allow-empty", "-m", "root"]);
    g(&["checkout", "-q", "-b", "api"]);
    g(&["commit", "-q", "--allow-empty", "-m", "Serve it's API"]);
    g(&["commit", "-q", "--allow-empty", "-m", "later"]);
    let layer = |branch: &str, parent: &str, landed| mallee_branches::stack::Layer { branch: branch.into(), parent: parent.into(), landed, ahead: 1, needs_restack: false, base_moved: false, current: false, worktree: None };
    let lines = pr_lines(&[layer("main", "main", false), layer("api", "main", false), layer("old", "main", true)], &dir);
    assert_eq!(lines, ["gh pr create --base 'main' --head 'api' --title 'Serve it'\\''s API'"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_restack_stopped_by_a_conflict_says_where_keeps_the_layers_names_and_is_undone() {
    let dir = std::env::temp_dir().join(format!("mallee-stack-stopped-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let g = |args: &[&str]| {
        let o = std::process::Command::new("git").current_dir(&dir).args(["-c", "user.name=k", "-c", "user.email=k@k"]).args(args).output().unwrap();
        assert!(o.status.success(), "{args:?} {o:?}");
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    let commit = |text: &str| {
        std::fs::write(dir.join("cart.rs"), text).unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", text]);
    };
    let run = |words: &[&str]| run_in(&dir, &words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
    g(&["init", "-q", "-b", "main"]);
    // a rebase commits as someone, in a home without a name too
    g(&["config", "user.name", "k"]);
    g(&["config", "user.email", "k@k"]);
    commit("start");
    for layer in ["base", "total", "top"] {
        run(&["new", layer]).unwrap();
        if layer != "top" { commit(layer); }
    }
    g(&["checkout", "-q", "base"]);
    commit("base again");
    g(&["checkout", "-q", "top"]);
    let was = g(&["rev-parse", "total", "top"]);

    let said = run(&["restack"]).unwrap_err();
    assert!(said.starts_with("Stopped at total, on its way onto base: a conflict in cart.rs. ") && said.contains("git rebase --continue") && !said.contains("Rebasing ("), "{said}");
    // the layers keep their names, the one it stopped at in hand; nothing else is begun over it
    let current = || layers(&dir).unwrap().iter().filter(|l| l.current).map(|l| l.branch.clone()).collect::<Vec<_>>();
    assert_eq!((layers(&dir).unwrap().len(), current()), (4, vec!["total".to_string()]));
    for words in [&["go", "main"][..], &["new", "more"], &["restack"]] {
        assert!(run(words).unwrap_err().starts_with("The restack stopped at total for a conflict. "), "{words:?}");
    }
    assert_eq!(run(&["restack", "--abort"]).unwrap(), "The restack of total is undone: it is as it was before");
    assert_eq!((current(), g(&["rev-parse", "total", "top"]), stopped(&dir)), (vec!["top".to_string()], was, None));
    assert!(run(&["restack", "--abort"]).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Keep an occupied branch visible without exposing a checkout the project cannot list.
pub fn project_stacks(root: &str) -> Result<Vec<Vec<mallee_branches::stack::SidebarLayer>>, String> {
    let mut stacks = mallee_branches::stack::stacks(Path::new(root))?;
    if !stacks.is_empty() {
        let checkouts = crate::session::project_checkouts(root);
        for layer in stacks.iter_mut().flatten().filter(|l| l.worktree.is_some()) {
            layer.worktree = checkouts.iter().find(|(_, branch)| branch == &layer.branch).map(|(path, _)| path.into());
            layer.open_elsewhere = layer.worktree.is_none();
        }
    }
    Ok(stacks)
}

#[test]
fn sidebar_stacks_follow_the_command_without_changing_a_checkout() {
    use mallee_branches::stack::{record, stacks};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let g = |args: &[&str]| {
        let out = std::process::Command::new("git").current_dir(&dir).args(["-c", "user.name=t", "-c", "user.email=t@example.org", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        out.stdout
    };
    g(&["init", "-q", "-b", "main"]);
    g(&["commit", "--allow-empty", "-m", "start"]);
    let file = dir.join(".git/mallee/stack.json");
    assert!(stacks(&dir).unwrap().is_empty());
    assert!(!file.exists());
    for (branch, parent) in [("price", "main"), ("totals", "price")] {
        g(&["checkout", "-qb", branch]);
        g(&["commit", "--allow-empty", "-m", branch]);
        record(&file, branch, parent, false).unwrap();
    }
    let first = stacks(&dir).unwrap();
    assert_eq!(first.len(), 1);
    let rows = &first[0];
    assert_eq!(rows.iter().map(|l| (l.position, l.branch.as_str(), l.parent.as_str())).collect::<Vec<_>>(), [(1, "price", "main"), (2, "totals", "price")]);
    assert_eq!(rows[0].worktree, None);
    assert_eq!(rows[1].worktree.as_ref(), Some(&dir));
    assert_eq!(rows[1].behind, Some(false));
    let other = dir.join("elsewhere");
    g(&["worktree", "add", "elsewhere", "price"]);
    g(&["-C", "elsewhere", "commit", "--allow-empty", "-m", "later"]);
    g(&["branch", "mail", "main"]);
    record(&file, "mail", "main", false).unwrap();
    let refs = g(&["show-ref", "--head"]);
    let before = std::fs::read(&file).unwrap();
    let both = stacks(&dir).unwrap();
    assert_eq!(both.len(), 2);
    let price = both.iter().find(|rows| rows[0].branch == "price").unwrap();
    assert_eq!(price[0].worktree.as_ref(), Some(&other));
    assert_eq!(price[1].behind, Some(true));
    assert_eq!(refs, g(&["show-ref", "--head"]));
    assert_eq!(before, std::fs::read(&file).unwrap());
    assert!(!dir.join(".git/index.lock").exists());
    std::fs::remove_dir_all(other).unwrap();
    assert!(stacks(&dir).unwrap().iter().flatten().find(|l| l.branch == "price").unwrap().worktree.is_none());
    g(&["checkout", "-q", "main"]);
    g(&["branch", "-D", "totals"]);
    assert_eq!(stacks(&dir).unwrap().len(), 2);
    g(&["worktree", "add", ".claude/worktrees/agent", "mail"]);
    let visible = project_stacks(dir.to_str().unwrap()).unwrap();
    assert_eq!(visible.len(), 2);
    let private = visible.iter().flatten().find(|l| l.branch == "mail").unwrap();
    let told = serde_json::to_value(private).unwrap();
    assert_eq!(told["open_elsewhere"], true);
    assert!(told.get("worktree").is_none());
    let price = visible.iter().flatten().find(|l| l.branch == "price").unwrap();
    assert_ne!(serde_json::to_value(price).unwrap()["open_elsewhere"], true);
}
