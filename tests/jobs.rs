use std::process::{Command, Output};

struct Home(tempfile::TempDir);

impl Home {
    fn call(&self, folder: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mallee"))
            .args(args)
            .env("HOME", self.0.path())
            .env("XDG_CONFIG_HOME", self.0.path())
            .env("MALLEE_MUX_TMUX_SOCKET", self.0.path().join("tmux"))
            .env("MALLEE_LITERAL", if args.contains(&"--env") { "café $HOME;" } else { "server" })
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .current_dir(self.0.path().join(folder))
            .output()
            .unwrap()
    }

    fn ok(&self, folder: &str, args: &[&str]) -> String {
        let out = self.call(folder, args);
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = Command::new("tmux").arg("-S").arg(self.0.path().join("tmux")).arg("kill-server").output();
    }
}

#[test]
fn jobs_stay_in_their_checkout_keep_status_and_do_not_mix_runs() {
    let h = Home(tempfile::tempdir().unwrap());
    let sub = "checkout café";
    std::fs::create_dir(h.0.path().join(sub)).unwrap();
    assert!(h.ok("", &["jobs"]).is_empty());
    assert!(!h.call("", &["run", "bad:name", "--", "true"]).status.success());
    assert!(!h.call("", &["run", "bad", "--ready", "", "--", "true"]).status.success());
    h.ok(
        "",
        &[
            "run",
            "dev",
            "--ready",
            "booted",
            "--timeout",
            "6",
            "--",
            "sh",
            "-c",
            "echo booted; sleep 60",
        ],
    );
    assert!(!h.call("", &["run", "dev", "--", "false"]).status.success());
    assert!(!h.call("", &["wait", "dev", "--ready", "no", "--timeout", "0"]).status.success());
    assert!(!h.call("", &["jobs", "clear", "dev"]).status.success());
    let result = h.call(sub, &["run", "dev", "--wait", "--timeout", "5", "--", "sh", "-c", "echo old; exit 17"]);
    assert_eq!(result.status.code(), Some(17), "{result:?}");
    assert!(h.ok(sub, &["logs", "dev"]).contains("old"));
    h.ok(
        sub,
        &[
            "run",
            "dev",
            "--wait",
            "--timeout",
            "5",
            "--",
            "printf",
            "%s\\n",
            "first",
            "literal $HOME ; ' café",
        ],
    );
    assert_eq!(h.ok(sub, &["logs", "dev", "--since-task", "--lines", "1"]), "literal $HOME ; ' café\n");
    assert!(!h.ok(sub, &["logs", "dev"]).contains("old"));
    let history: Vec<mallee::job::Job> = serde_json::from_str(&h.ok(sub, &["jobs", "--json", "history", "dev"])).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].status, mallee::job::Status::Exited(17));
    assert_eq!(history[1].status, mallee::job::Status::Exited(0));
    let all: Vec<mallee::job::Job> = serde_json::from_str(&h.ok("", &["jobs", "--all", "--json"])).unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|j| j.status == mallee::job::Status::Ready));
    assert_eq!(h.ok("", &["logs", "dev"]), "booted\n");
    h.ok(sub, &["jobs", "clear", "dev"]);
    let mut agent = Command::new("tmux");
    let pane = agent
        .arg("-S")
        .arg(h.0.path().join("tmux"))
        .args([
            "new-session",
            "-d",
            "-s",
            "test-owner",
            "-P",
            "-F",
            "#{pane_id}",
            "sleep 30",
            ";",
            "set-option",
            "-p",
            "-t",
            "=test-owner:",
            "@mallee_agent",
            "codex",
            ";",
            "set-option",
            "-p",
            "-t",
            "=test-owner:",
            "@mallee_session",
            "thread-1",
        ])
        .output()
        .unwrap();
    assert!(pane.status.success(), "{pane:?}");
    let pane = String::from_utf8(pane.stdout).unwrap();
    let mut caller = Command::new(env!("CARGO_BIN_EXE_mallee"));
    let res = caller
        .current_dir(h.0.path())
        .env("MALLEE_MUX_TMUX_SOCKET", h.0.path().join("tmux"))
        .env("MALLEE_MUX", "tmux")
        .env("TMUX_PANE", pane.trim())
        .args(["run", "check", "--wait", "--", "true"])
        .output()
        .unwrap();
    assert!(res.status.success(), "{res:?}");
    let check: Vec<mallee::job::Job> = serde_json::from_str(&h.ok("", &["jobs", "history", "check", "--json"])).unwrap();
    assert_eq!(check[0].run.thread.as_deref(), Some("thread-1"));
    assert_eq!(check[0].run.owner, format!("codex {}", pane.trim()));
    h.ok("", &["jobs", "stop", "dev"]);
    assert!(!h.call("", &["wait", "dev", "--timeout", "5"]).status.success());
    h.ok("", &["jobs", "clear", "dev"]);
}

#[test]
fn recipe_directories_and_environment_are_scoped_and_literal() {
    let h = Home(tempfile::tempdir().unwrap());
    let cwd = "packages #1; echo";
    std::fs::create_dir(h.0.path().join(cwd)).unwrap();
    std::os::unix::fs::symlink("..", h.0.path().join("away")).unwrap();
    for bad in ["/", "away", "..", "missing"] {
        assert!(!h.call("", &["run", "bad", "--cwd", bad, "--", "true"]).status.success());
    }
    for key in ["9BAD", "BAD=1", "MALLEE_NOT_SET_FLOW"] {
        assert!(!h.call("", &["run", "bad", "--env", key, "--", "true"]).status.success());
    }
    h.ok("", &["run", "seed", "--wait", "--", "true"]);
    let args = ["run", "check", "--wait", "--timeout", "5", "--cwd", cwd, "--env", "MALLEE_LITERAL",
        "--", "sh", "-c", r#"pwd; printf '%s' "$MALLEE_LITERAL""#];
    for _ in 0..2 {
        h.ok("", &args);
        let log = h.ok("", &["logs", "check"]);
        assert!(log.contains(&format!("/{cwd}\ncafé $HOME;\n")), "{log:?}");
        assert!(!h.ok("", &["jobs", "--json"]).contains("$HOME"));
        h.ok("", &["run", "check", "--wait", "--", "printenv", "MALLEE_LITERAL"]);
        assert_eq!(h.ok("", &["logs", "check"]), "server\n");
    }
}

#[test]
fn a_stale_menu_cannot_stop_or_erase_a_replacement_and_history_keeps_the_branch() {
    let h = Home(tempfile::tempdir().unwrap());
    let git = |args: &[&str]| {
        let out = Command::new("git").current_dir(h.0.path()).args(["-c", "user.email=test@example.org", "-c", "user.name=Test"]).args(args).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "fixture"]);
    h.ok("", &["run", "check", "--wait", "--env", "MALLEE_LITERAL", "--", "printenv", "MALLEE_LITERAL"]);
    assert_eq!(h.ok("", &["logs", "check"]), "café $HOME;\n");
    let jobs = || serde_json::from_str::<Vec<mallee::job::Job>>(&h.ok("", &["jobs", "history", "check", "--json"])).unwrap();
    let first = jobs().remove(0).run;
    assert_eq!(first.branch.as_deref(), Some("main"));
    assert_eq!(first.head.len(), 40);
    // Test the same live server. Clearing the last job lets tmux exit.
    h.ok("", &["run", "other", "--wait", "--", "sh", "-c", r#"echo "$MALLEE_LITERAL-ok""#]);
    assert_eq!(h.ok("", &["logs", "other"]), "-ok\n");
    git(&["switch", "-qc", "feat/customer"]);
    h.ok("", &["run", "check", "--ready", "ready", "--", "sh", "-c", "echo ready; sleep 60"]);
    let current = jobs().pop().unwrap().run;
    assert_eq!(current.branch.as_deref(), Some("feat/customer"));
    assert_ne!(first.id, current.id);
    assert_eq!(jobs()[0].run, first);
    for action in ["history", "stop", "clear"] {
        let err = h.call("", &["jobs", action, "check", "--run-id", &first.id]);
        assert!(!err.status.success() && String::from_utf8_lossy(&err.stderr).contains("replaced"), "{err:?}");
    }
    assert!(jobs().last().unwrap().status.live());
    h.ok("", &["jobs", "stop", "check", "--run-id", &current.id]);
    assert!(!h.call("", &["wait", "check", "--timeout", "5"]).status.success());
    assert!(!h.call("", &["jobs", "clear", "check", "--run-id", &first.id]).status.success());
    h.ok("", &["jobs", "clear", "check", "--run-id", &current.id]);
}

#[test]
fn fast_reruns_keep_only_the_current_log_and_exit_code() {
    let h = Home(tempfile::tempdir().unwrap());
    for (command, code, log) in [
        ("seq 1 80; exit 17", 17, "80\n"),
        ("printf 'Pane is dead (user text)'", 0, "Pane is dead (user text)\n"),
        ("exit 23", 23, ""),
    ] {
        let out = h.call("", &["run", "fast", "--wait", "--timeout", "5", "--", "sh", "-c", command]);
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        assert_eq!(h.ok("", &["logs", "fast", "--lines", "1"]), log);
        if code == 0 { assert_eq!(h.ok("", &["logs", "fast"]), log); }
    }
}

#[test]
fn competing_starts_leave_one_inspectable_run_for_a_new_or_existing_name() {
    let h = Home(tempfile::tempdir().unwrap());
    for attempt in 1..=2 {
        let start = std::sync::Barrier::new(2);
        let launch = || {
            start.wait();
            h.call("", &["run", "serve", "--ready", "up", "--timeout", "8", "--", "sh", "-c", "echo up; sleep 60"])
        };
        let results = std::thread::scope(|scope| {
            let other = scope.spawn(launch);
            [launch(), other.join().unwrap()]
        });
        assert_eq!(results.iter().filter(|o| o.status.success()).count(), 1, "{results:?}");
        let refused = results.iter().find(|o| !o.status.success()).unwrap();
        assert!(String::from_utf8_lossy(&refused.stderr).contains("mallee logs serve"), "{refused:?}");
        let history: Vec<mallee::job::Job> = serde_json::from_str(&h.ok("", &["jobs", "history", "serve", "--json"])).unwrap();
        assert_eq!(history.len(), attempt);
        assert_eq!(history.last().unwrap().status, mallee::job::Status::Ready);
        assert_eq!(h.ok("", &["logs", "serve"]), "up\n");
        h.ok("", &["jobs", "stop", "serve"]);
        assert!(!h.call("", &["wait", "serve", "--timeout", "5"]).status.success());
    }
}
