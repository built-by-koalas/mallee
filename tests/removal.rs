#[path = "../src/no_tmux.rs"]
mod no_tmux;
mod lab;
use std::{path::Path, process::{Command, Output}};

struct Repo(lab::Lab);

impl Repo {
    fn make() -> Self {
        let h = Self(lab::Lab::new());
        std::fs::create_dir(h.path("shop")).unwrap();
        h.git("shop", &["init", "-q", "-b", "main"]);
        std::fs::write(h.path("shop/.gitignore"), ".env\ncache/\n").unwrap();
        std::fs::write(h.path("shop/one file"), "one").unwrap();
        h.git("shop", &["add", "."]);
        h.git("shop", &["commit", "-qm", "start"]);
        h.ok("shop", &["worktree", "new", ".", "feature"]);
        h
    }

    fn path(&self, suffix: &str) -> std::path::PathBuf {
        self.0.path().canonicalize().unwrap().join(suffix)
    }

    fn git(&self, dir: &str, args: &[&str]) {
        let o = Command::new("git").current_dir(self.path(dir)).args(["-c", "user.name=test", "-c", "user.email=test@example.org"]).args(args).output().unwrap();
        assert!(o.status.success(), "{args:?} {o:?}");
    }

    fn call(&self, dir: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mallee"))
            .args(args).current_dir(self.path(dir))
            .env("HOME", self.0.path()).env("XDG_CONFIG_HOME", self.0.path())
            .env("MALLEE_MUX", "tmux")
            .env("MALLEE_MUX_TMUX_SOCKET", self.path("socket"))
            .env_remove("TMUX").env_remove("TMUX_PANE")
            .output().unwrap()
    }

    fn ok(&self, dir: &str, args: &[&str]) -> String {
        let o = self.call(dir, args);
        assert!(o.status.success(), "{args:?} {o:?}");
        String::from_utf8(o.stdout).unwrap()
    }

    fn preview(&self) -> mallee::impact::Preview {
        serde_json::from_str(&self.ok("shop", &["worktree", "preview", ".", "feature", "--json"])).unwrap()
    }

    fn blocked(&self, more: &[&str]) -> String {
        let mut args = vec!["worktree", "remove", ".", "feature"];
        args.extend_from_slice(more);
        let o = self.call("shop", &args);
        assert!(!o.status.success(), "{o:?}");
        assert!(self.path("shop.feature").is_dir());
        String::from_utf8(o.stderr).unwrap()
    }

    fn tmux(&self, args: &[&str]) -> String {
        let o = Command::new("tmux").arg("-S").arg(self.path("socket")).args(args).output().unwrap();
        assert!(o.status.success(), "{o:?}");
        String::from_utf8(o.stdout).unwrap()
    }
}

#[test]
fn mallee_places_skip_occupied_names_and_reject_invalid_config_before_creation() {
    let h = Repo::make();
    std::fs::create_dir_all(h.path("mallee")).unwrap();
    let config = h.path("mallee/places.toml");
    std::fs::write(&config, "names = ['../escape']").unwrap();
    assert!(!h.call("shop", &["worktree", "new", "bug"]).status.success());
    std::fs::write(&config, "names = ['feature', 'bay', 'hill']").unwrap();
    std::fs::write(h.path("shop.bay"), "keep").unwrap();
    let path = h.ok("shop", &["worktree", "new", "bug", "--from", "main"]);
    assert_eq!(Path::new(path.trim()), h.path("shop.hill"));
    assert_eq!(std::fs::read_to_string(h.path("shop.bay")).unwrap(), "keep");
    assert!(h.path("shop.feature/.git").exists());
}

#[test]
fn creation_uses_the_base_or_selected_branch_and_leaves_existing_checkouts_alone() {
    let h = Repo::make();
    h.git("shop", &["switch", "-qc", "dev"]);
    std::fs::write(h.path("shop/dev"), "dev").unwrap();
    h.git("shop", &["add", "dev"]);
    h.git("shop", &["commit", "-qm", "dev only"]);
    let create = |args: &[&str], name: &str| {
        let path = h.ok("shop", args);
        assert_eq!(path.trim(), h.path(name).to_str().unwrap());
        assert!(h.path(name).join(".git").is_file());
    };
    create(&["worktree", "new", "fix/v1.2"], "shop.fix-v1-2");
    assert!(!h.path("shop.fix-v1-2/dev").exists());
    create(&["worktree", "new", "from-dev", "--from", "dev"], "shop.from-dev");
    assert!(h.path("shop.from-dev/dev").exists());
    h.git("shop", &["branch", "existing", "dev"]);
    create(&["worktree", "new", ".", "existing"], "shop.existing");
    assert!(h.path("shop.existing/dev").exists());
    for args in [
        &["worktree", "new", ".", "fix/v1.2"][..],
        &["worktree", "new", "fix-v1-2"],
        &["worktree", "new", "other", "--from", "missing"],
        &["worktree", "new", "other", "--with", "unknown"],
        &["worktree", "new", ".", "other", "main", "unexpected"],
        &["worktree", "new", ".", "other", "--say", "ignored"],
    ] {
        assert!(!h.call("shop", args).status.success(), "{args:?}");
    }
    assert!(!h.path("shop.other").exists());
    assert_eq!(std::fs::read_to_string(h.path("shop/dev")).unwrap(), "dev");
}

#[test]
fn branch_prefix_is_shared_by_worktrees_and_layers_but_only_for_new_branches() {
    let h = Repo::make();
    let file = h.path("shop/.git/mallee/config.toml");
    std::fs::write(&file, "# local\nprefix = 'old/' # keep\n[checks]\ntest = 'cargo test'\n").unwrap();
    assert_eq!(h.ok("shop.feature", &["worktree", "prefix"]).trim(), "old/");
    h.ok("shop.feature", &["worktree", "prefix", "team/"]);
    assert_eq!(h.ok("shop", &["worktree", "prefix"]).trim(), "team/");
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.starts_with("# local\nprefix = ") && saved.ends_with(" # keep\n[checks]\ntest = 'cargo test'\n"));
    for bad in ["bad name/", "a..b/", "-bad/", "team//", "bad\nline"] {
        assert!(!h.call("shop", &["worktree", "prefix", bad]).status.success());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
    }
    h.git("shop", &["branch", "peer", "main"]);
    h.git("shop", &["update-ref", "refs/remotes/origin/review", "main"]);
    for (typed, dir, branch) in [("fix/login", "shop.fix-login", "team/fix/login"), ("team/ui", "shop.team-ui", "team/ui"), ("peer", "shop.peer", "peer"), ("review", "shop.review", "review")] {
        h.ok("shop.feature", &["worktree", "new", typed]);
        let repo = mallee_branches::Repo::open(&h.path(dir)).unwrap();
        assert_eq!(repo.here(&h.path(dir)).unwrap().branch.as_deref(), Some(branch));
    }
    assert!(h.ok("shop.fix-login", &["stack", "new", "api"]).starts_with("team/api on team/fix/login"));
    assert!(h.ok("shop.fix-login", &["stack", "new", "team/ui-part", "--worktree"]).starts_with("team/ui-part on team/api"));
    std::fs::write(h.path("shop/.mallee.toml"), "prefix = 'company/'\n").unwrap();
    h.ok("shop", &["worktree", "prefix", "--clear"]);
    assert!(h.ok("shop.feature", &["worktree", "prefix"]).trim().is_empty());
    h.ok("shop.feature", &["worktree", "new", "plain"]);
    h.git("shop.plain", &["rev-parse", "--verify", "refs/heads/plain"]);
}

#[test]
fn remote_creation_uses_the_initiating_prefix_without_changing_project_config() {
    let h = Repo::make();
    h.ok("shop", &["worktree", "prefix", "local/"]);
    h.ok("shop", &["worktree", "new", ".", "review", "--prefix", "team/"]);
    h.git("shop.review", &["rev-parse", "--verify", "refs/heads/team/review"]);
    assert_eq!(h.ok("shop", &["worktree", "prefix"]).trim(), "local/");
    assert!(!h.call("shop", &["worktree", "new", "team/review"]).status.success());
    assert!(!h.path("shop.team-review").exists());
}

#[test]
fn a_preview_never_closes_agents_or_processes_even_if_window_numbers_match() {
    let h = Repo::make();
    let wt = h.path("shop.feature");
    let path = wt.to_str().unwrap();
    let other = h.path("shop");
    for (place, dir) in [("other", other.to_str().unwrap()), ("here", path)] {
        h.tmux(&["new-session", "-d", "-s", place, "-n", "codex", "-c", dir, "sleep 60", ";",
            "set-option", "-p", "-t", &format!("={place}:"), "@mallee_agent", "codex", ";",
            "set-option", "-p", "-t", &format!("={place}:"), "@mallee_worktree", dir]);
    }
    h.ok("shop.feature", &["run", "serve", "--", "sleep", "60"]);
    std::fs::write(wt.join("one file"), "changed").unwrap();
    std::fs::write(wt.join("new\nfile"), "new").unwrap();
    let p = h.preview();
    assert_eq!((p.tracked, p.untracked), (1, 1));
    assert_eq!(p.running.len(), 2, "{p:?}");
    assert!(p.running.iter().any(|r| r.contains("codex") && r.contains("here")));
    assert!(p.running.iter().any(|r| r.contains("job serve")));
    assert!(h.blocked(&["--confirm", &p.stamp]).contains("running"));
    h.tmux(&["has-session", "-t", "=here"]);
    h.tmux(&["has-session", "-t", "=other"]);
    assert!(h.ok("shop.feature", &["jobs"]).contains("running"));
    assert!(Path::new(path).join("new\nfile").is_file());
}

#[test]
fn ignored_files_need_an_explicit_matching_preview_and_the_branch_survives() {
    let h = Repo::make();
    let prior = h.preview();
    assert!(!prior.blocked(), "{prior:?}");
    std::fs::write(h.path("shop.feature/.env"), "fake").unwrap();
    let p = h.preview();
    assert_eq!(p.ignored, 1);
    assert!(h.blocked(&[]).contains("ignored"));
    assert!(h.blocked(&["--confirm", &p.stamp]).contains("ignored"));
    assert!(h.blocked(&["--confirm", &prior.stamp, "--include-ignored"]).contains("changed"));
    std::fs::write(h.path("shop.feature/.env"), "edited since preview").unwrap();
    assert!(h.blocked(&["--confirm", &p.stamp, "--include-ignored"]).contains("changed"));
    let stamp = h.preview().stamp;
    h.ok("shop", &["worktree", "remove", ".", "feature", "--confirm", &stamp, "--include-ignored"]);
    assert!(!h.path("shop.feature").exists());
    h.git("shop", &["rev-parse", "--verify", "refs/heads/feature"]);
    h.ok("shop", &["worktree", "new", ".", "feature"]);
    assert!(h.blocked(&["--confirm", &prior.stamp]).contains("changed"));
}

#[test]
fn only_the_worktree_that_was_meant_is_taken_away() {
    let h = Repo::make();
    h.ok("shop", &["worktree", "new", ".", "docs/api"]);
    std::fs::create_dir_all(h.path("shop.feature/docs/api")).unwrap();
    let refused = |dir: &str, target: &str| {
        let o = h.call(dir, &["worktree", "remove", ".", target]);
        assert!(!o.status.success() && h.path("shop.feature").is_dir() && h.path("shop.docs-api").is_dir(), "{target} {o:?}");
        String::from_utf8(o.stderr).unwrap()
    };
    // a folder in a worktree is not that worktree
    refused("shop.feature", "docs/nowhere");
    refused("shop.feature", "./docs/api");
    assert!(refused("shop.feature/docs", ".").contains("no worktree"));
    // one's name, the other's branch
    h.git("shop.feature", &["switch", "-qc", "cart"]);
    h.git("shop.docs-api", &["switch", "-q", "feature"]);
    assert!(refused("shop", "feature").contains("could be"));
    // a branch that is also a folder where you stand is the branch's worktree
    h.git("shop.docs-api", &["switch", "-q", "docs/api"]);
    h.ok("shop.feature", &["worktree", "remove", ".", "docs/api"]);
    assert!(h.path("shop.feature").is_dir() && !h.path("shop.docs-api").exists());
    // and its own folder means it
    h.ok("shop", &["worktree", "remove", ".", h.path("shop.feature").to_str().unwrap()]);
    assert!(!h.path("shop.feature").exists());
}

#[test]
fn detached_commits_locks_and_dirty_renames_block_removal() {
    let h = Repo::make();
    h.git("shop.feature", &["switch", "--detach", "-q"]);
    h.git("shop.feature", &["mv", "one file", "new file"]);
    assert_eq!(h.preview().tracked, 1);
    h.git("shop.feature", &["commit", "-qm", "rename"]);
    assert!(h.blocked(&[]).contains("Detached"));
    h.git("shop.feature", &["branch", "saved"]);
    h.git("shop", &["worktree", "lock", "../shop.feature"]);
    assert!(h.blocked(&[]).contains("locked"));
    h.git("shop", &["worktree", "unlock", "../shop.feature"]);
    assert!(!h.preview().blocked());
    h.ok("shop", &["worktree", "remove", ".", "feature"]);
    h.git("shop", &["rev-parse", "--verify", "refs/heads/saved"]);
}

#[test]
fn ignored_directories_are_checked_below_the_top_level_without_following_symlinks() {
    let h = Repo::make();
    let nested = h.path("shop.feature/cache/a/b");
    std::fs::create_dir_all(&nested).unwrap();
    let file = nested.join("settings");
    std::fs::write(&file, "before").unwrap();
    std::os::unix::fs::symlink(h.path("shop"), nested.join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(&nested, nested.join("loop")).unwrap();
    let p = h.preview();
    assert_eq!(p.ignored, 1);
    assert_eq!(p.ignored_samples, ["cache/"]);
    std::fs::write(h.path("shop/elsewhere"), "changed outside the checkout").unwrap();
    assert_eq!(p.stamp, h.preview().stamp);
    std::fs::write(&file, "edited").unwrap();
    assert!(h.blocked(&["--confirm", &p.stamp, "--include-ignored"]).contains("changed"));
    assert_eq!(std::fs::read(&file).unwrap(), b"edited");
}

#[test]
fn finished_jobs_of_a_removed_worktree_can_be_cleared_only_by_exact_id() {
    let h = Repo::make();
    for dir in ["shop", "shop.feature"] {
        h.ok(dir, &["run", "check", "--wait", "--", "printf", dir]);
    }
    let prior: Vec<mallee::job::Job> = serde_json::from_str(&h.ok("shop.feature", &["jobs", "--json"])).unwrap();
    let id = &prior[0].run.id;
    let stamp = h.preview().stamp;
    h.ok("shop", &["worktree", "remove", ".", "feature", "--confirm", &stamp]);
    assert!(!h.call("shop", &["jobs", "--all", "clear", "check"]).status.success());
    assert!(!h.call("shop", &["jobs", "--all", "clear", "other", "--run-id", id]).status.success());
    assert!(!h.call("shop", &["jobs", "clear", "check", "--run-id", id]).status.success());
    let kept: Vec<mallee::job::Job> = serde_json::from_str(&h.ok("shop", &["jobs", "--all", "history", "check", "--run-id", id, "--json"])).unwrap();
    assert_eq!(kept, prior);
    h.ok("shop", &["jobs", "--all", "clear", "check", "--run-id", id]);
    assert_eq!(h.ok("shop", &["jobs", "--all"]), h.ok("shop", &["jobs"]));
    assert_eq!(h.ok("shop", &["logs", "check"]), "shop\n");
}
