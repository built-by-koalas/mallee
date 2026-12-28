use super::{go, idle, project_stacks, restacked};
use mallee_branches::{Repo, check_branch, stack::SidebarLayer};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct Seen {
    branch: String,
    parent: String,
    tip: String,
    parent_tip: String,
}

#[derive(Deserialize)]
struct Request {
    checkout: PathBuf,
    branch: String,
    layers: Vec<Seen>,
    action: Action,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Switch { target: String },
    Restack,
    New { name: String, insert: bool },
}

const CHANGED: &str = "The stack changed. Look at it again before trying that.";

impl Seen {
    fn matches(&self, layer: &SidebarLayer) -> bool {
        !self.tip.is_empty() && !self.parent_tip.is_empty() && layer.branch == self.branch && layer.parent == self.parent
            && layer.tip == self.tip && layer.parent_tip == self.parent_tip
    }
}

fn matches(rows: &[SidebarLayer], seen: &[Seen]) -> bool {
    rows.len() == seen.len() && rows.iter().zip(seen).all(|(l, s)| s.matches(l))
}

/// Keep checked starts, switches and restacks on the same repository turn.
pub(crate) fn locked(root: &str) -> Result<(Repo, std::fs::File), String> {
    let root_path = Path::new(root);
    // Shared with sub::worktree. Read even the repository settings under the lock.
    let common = mallee_branches::common_dir(root_path).ok_or(CHANGED)?;
    let turn = crate::files::turn(&common.join("mallee/places/turn"))?;
    let repo = Repo::open(root_path)?;
    if repo.common != mallee_branches::resolved(&common) { return Err(CHANGED.into()); }
    // Missing objects in partial clones can trigger a network fetch during checkout.
    if partial(root_path)? {
        return Err("Use a full local checkout for stack changes. Nothing changed.".into());
    }
    Ok((repo, turn))
}

pub(crate) fn action(root: &str, params: &serde_json::Value) -> Result<String, String> {
    let request: Request = serde_json::from_value(params.clone()).map_err(|_| "Choose a layer in this project.")?;
    let Request { checkout, branch, layers, action } = request;
    let (repo, _turn) = locked(root)?;
    let checkouts = crate::session::project_checkouts(root);
    if !checkouts.iter().any(|(path, b)| Path::new(path) == checkout && b == &branch) {
        return Err(CHANGED.into());
    }
    let on = repo.here(&checkout)?;
    if on.path != mallee_branches::resolved(&checkout) || on.branch.as_ref() != Some(&branch) {
        return Err(CHANGED.into());
    }
    let _inputs = idle::hold(&repo, &on.path)?;
    let stacks = project_stacks(root)?;
    let stack = stacks.iter().find(|s| matches(s, &layers)).ok_or(CHANGED)?;
    let here = stack.iter().find(|l| l.branch == branch && l.worktree.as_ref() == Some(&checkout));
    let base = &stack[0];
    if let Some(here) = here {
        if here.tip != on.head { return Err(CHANGED.into()); }
    } else if !matches!(action, Action::New { insert: true, .. }) || branch != base.parent || on.head != base.parent_tip {
        return Err(CHANGED.into());
    }
    match action {
        Action::Switch { target } => {
            check_branch(&target)?;
            let layer = stack.iter().find(|l| l.branch == target && l.branch != branch).ok_or(CHANGED)?;
            if layer.open_elsewhere || layer.worktree.is_some() { return Err(format!("{target} is already open in another worktree.")); }
            go(&on.path, &branch, &target, true)
        }
        Action::Restack => {
            let moved = repo.restack_atomic(&on.path, &branch, None).map_err(|e| {
                if stack.iter().any(|l| l.open_elsewhere && e.starts_with(&format!("{} is open in another copy,", l.branch))) {
                    "A layer that needs to move is open elsewhere. Switch that copy to another branch first.".into()
                } else { e }
            })?;
            Ok(restacked(&moved))
        }
        Action::New { name, insert } => {
            // --insert puts *all* children on the new branch. Do not reparent another stack.
            if insert && stacks.iter().flatten().filter(|l| l.parent == branch).count() != 1 { return Err(CHANGED.into()); }
            check_branch(&name)?;
            let (made, _) = repo.layer(&on, &name, false, insert)?;
            Ok(format!("{made} on {branch}, checked out here"))
        }
    }
}

fn partial(dir: &Path) -> Result<bool, String> {
    let config = super::git(dir, &["config", "--name-only", "--list"])?;
    Ok(config.lines().any(|k| k == "extensions.partialclone" || k.starts_with("remote.") && (k.ends_with(".promisor") || k.ends_with(".partialclonefilter"))))
}

/// Compare immutable commits only. The client may select a layer, never supply a revision to Git.
pub(crate) fn diff(root: &str, params: &serde_json::Value) -> Result<crate::api::remarks::CheckoutDiff, String> {
    let seen: Seen = serde_json::from_value(params["layer"].clone()).map_err(|_| CHANGED)?;
    let summary = params.get("summary").map(|v| v.as_bool().ok_or("Choose a summary or the full diff.")).transpose()?.unwrap_or(false);
    let dir = Path::new(root);
    if partial(dir)? {
        return Err("Use a full local checkout to compare layers.".into());
    }
    let layers = mallee_branches::stack::stacks(dir)?;
    let layer = layers.iter().flatten().find(|l| seen.matches(l)).ok_or(CHANGED)?;
    crate::phone_review::layer_diff(dir, &layer.parent_tip, &layer.tip, summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn with_shop(test: impl FnOnce(&str, &dyn Fn() -> Value)) {
        let tmp = tempfile::tempdir().unwrap();
        if std::env::var_os("MALLEE_TEST_STACK_TURN").is_none() {
            let mut run = std::process::Command::new(std::env::current_exe().unwrap());
            run.args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env("MALLEE_TEST_STACK_TURN", "1").env("MALLEE_MUX_TMUX_SOCKET", tmp.path().join("mux"))
                .env_remove("TMUX").env_remove("TMUX_PANE");
            for k in ["HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "TMUX_TMPDIR"] { run.env(k, tmp.path()); }
            let out = run.output().unwrap();
            assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"), "{out:?}");
            return;
        }
        let path = tmp.path().canonicalize().unwrap();
        let root = path.to_str().unwrap();
        let g = |args: &[&str]| super::super::git(&path, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "t"]);
        g(&["config", "user.email", "t@example.org"]);
        g(&["commit", "-qm", "shop", "--allow-empty"]);
        for name in ["one", "two"] {
            super::super::run_in(&path, &["new".into(), name.into()]).unwrap();
            g(&["commit", "-qm", name, "--allow-empty"]);
        }
        test(root, &|| json!({"branch":"two","checkout":root,"layers":project_stacks(root).unwrap()[0],"action":{"op":"switch","target":"one"}}));
    }

    #[test]
    fn diff_only_for_a_listed_layer_at_both_seen_tips() {
        with_shop(|root, request| {
            let dir = Path::new(root);
            let g = |args: &[&str]| super::super::git(dir, args).unwrap();
            let old = request();
            let layer = &old["layers"][0];
            assert!(layer.get("worktree").is_none());
            let p = json!({"layer":layer});
            assert!(diff(root, &p).unwrap().files.is_empty());
            for key in ["branch", "tip", "parent", "parent_tip"] {
                let mut changed = p.clone();
                changed["layer"][key] = "HEAD".into();
                assert_eq!(diff(root, &changed).unwrap_err(), CHANGED);
            }
            g(&["update-ref", "refs/heads/main", "two"]);
            assert_eq!(diff(root, &p).unwrap_err(), CHANGED);
            assert_eq!(g(&["branch", "--show-current"]), "two");
        });
    }

    #[test]
    fn only_what_was_seen_and_only_inside_the_stack() {
        with_shop(|root, request| {
            let dir = Path::new(root);
            let g = |args: &[&str]| super::super::git(dir, args).unwrap();
            let stale = request();
            g(&["branch", "outside"]);
            g(&["commit", "-qm", "other", "--allow-empty"]);
            assert_eq!(action(root, &stale).unwrap_err(), CHANGED);
            let old_parent = request();
            g(&["update-ref", "refs/heads/main", "one"]);
            assert_eq!(action(root, &old_parent).unwrap_err(), CHANGED);
            let mut changed = request();
            changed["layers"][1]["parent"] = "main".into();
            assert_eq!(action(root, &changed).unwrap_err(), CHANGED);
            let mut outside = request();
            outside["action"]["target"] = "outside".into();
            assert_eq!(action(root, &outside).unwrap_err(), CHANGED);
            outside["checkout"] = json!(dir.parent());
            assert_eq!(action(root, &outside).unwrap_err(), CHANGED);
            assert_eq!(g(&["branch", "--show-current"]), "two");
            let mut insert = request();
            insert["action"] = json!({"op":"new","name":"three","insert":false});
            action(root, &insert).unwrap();
            assert_eq!(g(&["branch", "--show-current"]), "three");
            assert_eq!(action(root, &insert).unwrap_err(), CHANGED);
        });
    }

    #[test]
    fn a_start_excludes_a_switch_and_a_switch_excludes_a_start() {
        with_shop(|root, request| {
            let path = Path::new(root);
            let sub = path.join("code");
            std::fs::create_dir(&sub).unwrap();
            let first = idle::opening(sub.to_str().unwrap()).unwrap().unwrap();
            let second = idle::opening(root).unwrap().unwrap();
            let r = request();
            drop(first);
            assert!(action(root, &r).unwrap_err().contains("agent"));
            drop(second);
            let hold = idle::hold(&Repo::open(path).unwrap(), path).unwrap();
            assert!(idle::opening(sub.to_str().unwrap()).is_err());
            drop(hold);
            action(root, &r).unwrap();
        });
    }

    #[test]
    fn the_same_repository_turn_is_held_through_every_rebase() {
        use std::os::unix::fs::PermissionsExt;
        with_shop(|root, request| {
            let dir = Path::new(root);
            let g = |args: &[&str]| super::super::git(dir, args).unwrap();
            g(&["switch", "main"]);
            g(&["commit", "-qm", "later", "--allow-empty"]);
            g(&["switch", "two"]);
            let hooks = dir.join(".git/check-lock");
            std::fs::create_dir(&hooks).unwrap();
            g(&["config", "core.hooksPath", hooks.to_str().unwrap()]);
            let hook = hooks.join("pre-rebase");
            std::fs::write(&hook, r#"#!/usr/bin/env python3
import fcntl
with open(".git/mallee/places/.mallee.lock", "r") as f:
    try:
        fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        with open(".git/checked", "a") as record:
            record.write("held\n")
    else:
        raise RuntimeError("repository was unlocked")
"#).unwrap();
            std::fs::set_permissions(hook, std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut r = request();
            r["action"] = json!({"op":"restack"});
            action(root, &r).unwrap();
            assert_eq!(std::fs::read_to_string(dir.join(".git/checked")).unwrap(), "held\nheld\n");
            assert_eq!(g(&["branch", "--show-current"]), "two");
            assert_eq!(action(root, &r).unwrap_err(), CHANGED);
        });
    }

    #[test]
    fn two_windows_cannot_both_move_the_same_checkout() {
        with_shop(|root, request| {
            let r = request();
            std::thread::scope(|scope| {
                let first = scope.spawn(|| action(root, &r));
                let second = action(root, &r);
                let mut results = [first.join().unwrap(), second];
                results.sort();
                assert_eq!(results, [Ok("on one".into()), Err(CHANGED.into())]);
            });
        });
    }
}
