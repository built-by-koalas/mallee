use mallee_branches::{Repo, stack};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// All three layers need to move. Only layer two edits the price.
fn with_stack(changed_on_main: &str, check: impl FnOnce(&Repo, &Path)) {
    let top = std::env::temp_dir().join(format!("mallee-atomic-{}-{changed_on_main}", std::process::id()));
    fs::create_dir(&top).unwrap();
    let top = Temp(top);
    let dir = top.0.join("shop");
    fs::create_dir(&dir).unwrap();
    let g = |args: &[&str]| git(&dir, args);
    g(&["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "test"), ("user.email", "test@example.org"), ("commit.gpgsign", "false"),
        ("core.logAllRefUpdates", "true"), ("rebase.updateRefs", "true"), ("core.hooksPath", ".git/no-hooks"),
        ("core.excludesFile", ".git/excludes"),
    ] {
        g(&["config", key, value]);
    }
    let commit = |file: &str, text: &str| {
        fs::write(dir.join(file), text).unwrap();
        g(&["add", file]);
        g(&["commit", "-qm", text]);
    };
    commit("price", "start");
    let repo = Repo::at(&dir, top.0.join("home")).unwrap();
    for (branch, parent, file) in [("one", "main", "tax"), ("two", "one", "price"), ("three", "two", "cart")] {
        g(&["checkout", "-qb", branch]);
        if branch == "one" {
            // A plain rebase with updateRefs would move this unrelated branch, too.
            commit("line", "line");
            g(&["branch", "unrelated"]);
        }
        commit(file, branch);
        stack::record(&repo.common.join("mallee/stack.json"), branch, parent, false).unwrap();
    }
    g(&["checkout", "-q", "main"]);
    commit(changed_on_main, "later");
    g(&["checkout", "-q", "three"]);
    check(&repo, &dir);
}

fn refused(repo: &Repo, dir: &Path) -> String {
    let snapshot = || {
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() != ".git" {
                files.insert(entry.file_name(), fs::read(entry.path()).unwrap());
            }
        }
        (git(dir, &["symbolic-ref", "HEAD"]), git(dir, &["for-each-ref"]), git(dir, &["ls-files", "--stage"]), files)
    };
    let before = snapshot();
    let error = repo.restack_atomic(dir, "three", Some("main")).unwrap_err();
    assert_eq!(snapshot(), before, "{error}");
    for marker in ["rebase-apply", "rebase-merge", "REBASE_HEAD"] {
        assert!(!repo.common.join(marker).exists(), "left {marker}: {error}");
    }
    error
}

#[test]
fn a_conflict_in_two_rolls_back_one_and_returns_to_three() {
    with_stack("price", |repo, dir| {
        let error = refused(repo, dir);
        assert!(error.contains("two") && error.contains("price") && error.contains("Nothing changed"), "{error}");
        // The reflog proves one actually moved onto the new main before it was put back.
        git(dir, &["merge-base", "--is-ancestor", "main", "one@{1}"]);
    });
}

#[test]
fn only_the_three_layers_move_even_with_update_refs_enabled() {
    with_stack("shipping", |repo, dir| {
        let unrelated = git(dir, &["rev-parse", "unrelated"]);
        let moved = repo.restack_atomic(dir, "three", Some("main")).unwrap();
        assert_eq!(moved.iter().map(|l| l.branch.as_str()).collect::<Vec<_>>(), ["one", "two", "three"]);
        assert_eq!(git(dir, &["symbolic-ref", "HEAD"]), "refs/heads/three");
        assert_eq!(git(dir, &["rev-parse", "unrelated"]), unrelated);
        for (layer, parent) in [("one~2", "main"), ("two^", "one"), ("three^", "two")] {
            assert_eq!(git(dir, &["rev-parse", layer]), git(dir, &["rev-parse", parent]));
        }
        assert_eq!(fs::read_to_string(dir.join("shipping")).unwrap(), "later");
        assert!(git(dir, &["status", "--porcelain"]).is_empty());
    });
}

#[test]
fn staged_and_unstaged_changes_and_a_layer_held_elsewhere_are_refused() {
    with_stack("discount", |repo, dir| {
        git(dir, &["worktree", "add", "-q", "../other", "two"]);
        let error = refused(repo, dir);
        assert_eq!(error, "two is open in another copy, other. Switch that copy to another branch first.");
        git(dir, &["-C", "../other", "checkout", "-q", "--detach"]);
        fs::write(dir.join("price"), "staged").unwrap();
        git(dir, &["add", "price"]);
        fs::write(dir.join("price"), "working").unwrap();
        assert!(refused(repo, dir).contains("uncommitted changes"));
    });
}

#[test]
fn a_file_tracked_on_main_cannot_replace_an_ignored_local_file() {
    with_stack("local", |repo, dir| {
        fs::write(repo.common.join("excludes"), "/local\n").unwrap();
        fs::write(dir.join("local"), "keep this").unwrap();
        git(dir, &["check-ignore", "local"]);
        assert!(refused(repo, dir).contains("overwrite"));
    });
}

#[test]
fn another_writer_blocks_the_whole_rollback() {
    use std::os::unix::fs::PermissionsExt;
    with_stack("coupons", |repo, dir| {
        let hooks = repo.common.join("no-hooks");
        fs::create_dir(&hooks).unwrap();
        let hook = hooks.join("pre-rebase");
        fs::write(&hook, r#"#!/bin/sh
if [ "$(git rev-parse HEAD)" = "$(git rev-parse three)" ]; then
    git update-ref refs/heads/one "$(git rev-parse unrelated)"
    exit 1
fi
"#).unwrap();
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
        let two = git(dir, &["rev-parse", "two"]);
        let error = repo.restack_atomic(dir, "three", Some("main")).unwrap_err();
        assert_eq!(git(dir, &["rev-parse", "one"]), git(dir, &["rev-parse", "unrelated"]));
        let moved = git(dir, &["rev-parse", "two"]);
        assert_ne!(moved, two);
        assert!(error.contains(&two) && error.contains(&moved) && error.contains("detached") && !error.contains("Nothing changed"), "{error}");
    });
}

#[test]
fn a_checkout_claimed_during_rebase_keeps_its_tip() {
    use std::os::unix::fs::PermissionsExt;
    with_stack("rates", |repo, dir| {
        let hooks = repo.common.join("no-hooks");
        fs::create_dir(&hooks).unwrap();
        let hook = hooks.join("pre-rebase");
        fs::write(&hook, "#!/bin/sh\ngit worktree add --quiet ../other one\n").unwrap();
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(refused(repo, dir).contains("one is now checked out"));
        assert_eq!(git(dir, &["-C", "../other", "status", "--porcelain"]), "");
    });
}
