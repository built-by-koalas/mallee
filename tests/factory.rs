//! A factory run end to end, with a scripted agent in place of claude: the plan's list of paths to prove.
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

/// Plays each step by its name: `$HOME/play/<step>` is run in the worktree, and what it prints is the reply.
const AGENT: &str = r#"#!/usr/bin/env python3
import datetime, json, os, re, subprocess, sys, termios, tty, uuid
home, cwd = os.environ["HOME"], os.getcwd()
folder = os.path.join(home, ".claude/projects", re.sub(r"[^A-Za-z0-9]", "-", cwd))
os.makedirs(folder, exist_ok=True)
ident = sys.argv[sys.argv.index("--session-id") + 1] if "--session-id" in sys.argv else str(uuid.uuid4())
log = os.path.join(folder, ident + ".jsonl")
def keep(kind, content):
    at = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3] + "Z"
    with open(log, "a") as f:
        f.write(json.dumps({"type": kind, "uuid": str(uuid.uuid4()), "sessionId": ident, "cwd": cwd, "timestamp": at, "message": {"role": kind, "content": content}}) + "\n")
def state(value):
    subprocess.run(["tmux", "-S", os.environ["MALLEE_MUX_TMUX_SOCKET"], "set", "-pt", os.environ["TMUX_PANE"], "@mallee_state", value], check=True)
def play(task):
    state("busy")
    step = re.search(r"You do one step, (\w+)", task).group(1).lower()
    with open(os.path.join(home, "launched"), "a") as f: f.write(step + "\n")
    with open(os.path.join(home, "told-" + step), "w") as f: f.write(task)
    keep("user", task)
    if os.path.exists(os.path.join(home, "play", step + "-asks")):
        subprocess.run(["tmux", "-S", os.environ["MALLEE_MUX_TMUX_SOCKET"], "set", "-pt", os.environ["TMUX_PANE"], "@mallee_permission", "sample"], check=True)
        state("asks")
        os.write(1, "\033[2J\033[HRun rm?\r\n❯ 1. Yes\r\n  2. No\r\nEnter to select · ↑/↓ to navigate · Esc to cancel".encode())
        pressed = os.read(0, 1)
        with open(os.path.join(home, "permission"), "wb") as f: f.write(pressed)
        os.write(1, b"\033[2J\033[H")
        state("busy")
    env = dict(os.environ, SLUG=(re.search(r"-t ([^\s`]+)", task) or [None, ""])[1])
    done = subprocess.run(["sh", os.path.join(home, "play", step)], capture_output=True, text=True, env=env)
    keep("assistant", [{"type": "text", "text": done.stdout or done.stderr}])
    state("idle")
    print("\n? for shortcuts\n❯ ", end="", flush=True)
tty.setraw(0, termios.TCSANOW)
os.write(1, b"\033[?2004h? for shortcuts\r\n")
play(sys.argv[sys.argv.index("--") + 1])
held = b""
while True:
    got = os.read(0, 65536)
    if not got: break
    held += got
    if held == b"\x1b": held = b""
    if held.endswith(b"\r") and (b"\x1b[200~" not in held or b"\x1b[201~" in held):
        text = re.sub(rb"\x1b\[20[01]~", b"", held).decode().replace("\r", "\n").strip()
        held = b""
        if text: play(text)
"#;

struct Lab { dir: PathBuf, repo: PathBuf, _temp: tempfile::TempDir }

impl Drop for Lab {
    fn drop(&mut self) { let _ = Command::new("tmux").arg("-S").arg(self.dir.join("mux")).arg("kill-server").output(); }
}

fn script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?} {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

const PASS: &str = "echo 'Result: pass'; echo 'Summary: Done.'\n";
/// The test alone, then a fix. Told again, it only adds to the fix.
const FIX: &str = "if [ ! -e test.sh ]; then echo 'grep -q right value' > test.sh; git add -A; git commit -qm test; fi\necho right > value; echo x >> tries; git add -A; git commit -qm fix\necho 'Result: pass'; echo 'Summary: Fixed.'\n";

impl Lab {
    fn new(setup: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let repo = dir.join("garden");
        for d in ["bin", "play", ".claude", "config", "garden/.mallee"] { std::fs::create_dir_all(dir.join(d)).unwrap(); }
        script(&dir.join("bin/claude"), AGENT);
        std::fs::write(dir.join(".gitconfig"), "[user]\nname=Lab\nemail=test@example.invalid\n[init]\ndefaultBranch=main\n[maintenance]\nauto=false\n").unwrap();
        let lab = Lab { dir, repo, _temp: temp };
        for (step, text) in [("reproduce", PASS), ("fix", FIX), ("test", PASS), ("review", PASS)] { lab.play(step, text); }
        lab.play("plan", &format!("echo 'Change value to right.'\n{PASS}"));
        lab.play("try", &format!("echo seen > \"$HOME/proof.txt\"\n{PASS}echo \"Evidence: $HOME/proof.txt\"\n"));
        git(&lab.repo, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.name", "Lab"), ("user.email", "test@example.invalid"), ("maintenance.auto", "false")] { git(&lab.repo, &["config", k, v]); }
        std::fs::write(lab.repo.join("value"), "wrong\n").unwrap();
        std::fs::write(lab.repo.join("suite.sh"), "test -s value\n").unwrap();
        let file = include_str!("../src/factory/bug_fix.toml").replace("regression = { argv = []", "regression = { argv = [\"sh\", \"test.sh\"]").replace("suite = { argv = []", "suite = { argv = [\"sh\", \"suite.sh\"]");
        std::fs::write(lab.repo.join(".mallee/factory.toml"), file).unwrap();
        if !setup.is_empty() { 
            std::fs::create_dir_all(lab.repo.join(".git/mallee")).unwrap();
            std::fs::write(lab.repo.join(".git/mallee/config.toml"), setup).unwrap();
        }
        git(&lab.repo, &["add", "-A"]);
        git(&lab.repo, &["commit", "-qm", "first"]);
        lab
    }

    fn play(&self, step: &str, text: &str) { std::fs::write(self.dir.join("play").join(step), text).unwrap(); }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_mallee"));
        c.args(args).current_dir(&self.repo)
            .env("HOME", &self.dir).env("XDG_CONFIG_HOME", self.dir.join("config")).env("XDG_DATA_HOME", self.dir.join("data")).env("XDG_CACHE_HOME", self.dir.join("cache"))
            .env("SHELL", "/bin/sh").env("MALLEE_MUX_TMUX_SOCKET", self.dir.join("mux")).env("TMUX_TMPDIR", &self.dir)
            .env_remove("TMUX").env_remove("TMUX_PANE")
            .env("PATH", format!("{}:{}:{}", self.dir.join("bin").display(), Path::new(env!("CARGO_BIN_EXE_mallee")).parent().unwrap().display(), std::env::var("PATH").unwrap()));
        c
    }

    fn try_mallee(&self, args: &[&str]) -> Output { self.command(args).output().unwrap() }

    fn json(&self, args: &[&str]) -> Value {
        let out = self.try_mallee(&[args, &["--json"]].concat());
        assert!(out.status.success(), "{args:?} {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn refused(&self, args: &[&str]) -> String {
        let out = self.try_mallee(args);
        assert!(!out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stderr).unwrap()
    }

    const BUG: [&str; 8] = ["bug_fix", "--goal", "value is wrong", "--provided", "--branch", "right-value", "--agent", "claude"];

    fn start(&self) -> String {
        let seen = self.json(&[&["factory", "preview"], &Self::BUG[..]].concat());
        assert_eq!(seen["preview"]["gaps"], serde_json::json!([]));
        let run = self.json(&[&["factory", "start"], &Self::BUG[..], &["--confirm", seen["stamp"].as_str().unwrap()]].concat());
        run["id"].as_str().unwrap().into()
    }

    fn show(&self, id: &str) -> Value { self.json(&["factory", "show", id]) }

    fn until(&self, id: &str, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        let began = Instant::now();
        loop {
            let run = self.show(id);
            if is(&run) { return run; }
            assert!(began.elapsed() < Duration::from_secs(90), "no {what}: {run:#}");
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    /// Waits for a question of this kind at this step.
    fn asked(&self, id: &str, step: &str, kind: &str) -> Value {
        self.until(id, &format!("{kind} at {step}"), |r| {
            let ask = &r["ask"];
            assert!(ask.is_null() || ask["kind"] == kind && ask["key"]["step"] == step || r["answered"].as_array().is_some_and(|a| a.iter().any(|a| a["key"] == ask["key"])), "asked something else: {ask:#}");
            !ask.is_null()
        })
    }

    fn answer(&self, run: &Value, pick: &str, reason: &str) -> Value { self.json(&["factory", "answer", &key(run), pick, "--reason", reason]) }

    /// The process carrying the run dies, with no chance to say so.
    fn kill(&self, id: &str) {
        let panes = Command::new("tmux").arg("-S").arg(self.dir.join("mux")).args(["list-panes", "-a", "-F", "#{session_name} #{pane_pid}"]).output().unwrap();
        let panes = String::from_utf8(panes.stdout).unwrap();
        let pid = panes.lines().find_map(|l| l.split_once(&format!("factory-{id} "))).unwrap().1;
        assert!(Command::new("kill").args(["-9", pid]).status().unwrap().success());
    }

    /// Changes the saved state. Only while the run waits or its process is dead: nothing else writes it then.
    fn edit(&self, id: &str, change: impl FnOnce(&mut Value)) {
        let file = self.repo.join(".git/mallee/factory").join(id).join("run.json");
        let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        change(&mut saved);
        std::fs::write(&file, saved.to_string()).unwrap();
    }

    fn launched(&self, step: &str) -> usize { std::fs::read_to_string(self.dir.join("launched")).unwrap_or_default().lines().filter(|l| *l == step).count() }
    fn told(&self, step: &str) -> String { std::fs::read_to_string(self.dir.join(format!("told-{step}"))).unwrap() }
}

fn key(run: &Value) -> String {
    let k = &run["ask"]["key"];
    format!("{}/{}/{}/{}", k["run"].as_str().unwrap(), k["step"].as_str().unwrap(), k["attempt"], k["inputs"].as_str().unwrap())
}

fn step<'a>(run: &'a Value, id: &str) -> &'a Value { run["steps"].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap() }
fn last<'a>(run: &'a Value, id: &str) -> &'a Value { step(run, id)["attempts"].as_array().unwrap().last().unwrap() }

#[test]
fn a_preview_leaves_a_fresh_clone_as_it_was() {
    let lab = Lab::new("");
    let clone = lab.dir.join("clone");
    git(&lab.dir, &["clone", "-q", lab.repo.to_str().unwrap(), clone.to_str().unwrap()]);
    let files = || {
        let out = Command::new("find").arg(&clone).args(["-type", "f", "-exec", "cksum", "{}", "+"]).output().unwrap();
        let mut all: Vec<String> = String::from_utf8(out.stdout).unwrap().lines().map(str::to_owned).collect();
        all.sort();
        all
    };
    let before = files();
    let out = lab.command(&[&["factory", "preview"], &Lab::BUG[..]].concat()).current_dir(&clone).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8(out.stdout).unwrap().contains("--confirm"));
    assert_eq!(files(), before);
    assert!(!lab.dir.join("mux").exists() && !lab.dir.join("launched").exists(), "nothing was started");
}

#[test]
fn a_failed_setup_starts_no_sub() {
    let lab = Lab::new("setup = [\"sh\", \"-c\", \"echo API_TOKEN=abcdef123456; exit 3\"]\n");
    let id = lab.start();
    let run = lab.asked(&id, "setup", "paused");
    assert_eq!((&run["prepared"][0]["exit"], &run["at"]), (&3.into(), &Value::Null));
    assert_eq!(run["prepared"][0]["excerpt"], "API_TOKEN=[redacted]", "what is kept has no secret");
    let log = std::fs::read_to_string(run["prepared"][0]["log"].as_str().unwrap()).unwrap();
    assert!(!log.contains("abcdef123456"));
    assert_eq!(lab.launched("reproduce"), 0);
    let run = lab.answer(&run, "stop", "");
    assert_eq!(run["state"]["kind"], "stopping");
    let run = lab.until(&id, "stop", |r| r["state"]["kind"] == "stopped");
    assert!(Path::new(run["worktree"].as_str().unwrap()).exists(), "its worktree is kept");
}

#[test]
fn a_fix_ends_in_a_local_change_and_stale_answers_are_refused() {
    let lab = Lab::new("");
    let main = git(&lab.repo, &["rev-parse", "main"]);
    let id = lab.start();
    // yesterday's click: the plan changes after it is shown
    let first = lab.asked(&id, "plan", "approve");
    assert_eq!(first["ask"]["bound"], serde_json::json!(["Plan v1"]));
    assert!(step(&first, "gather")["skipped"].is_string());
    let note = last(&first, "plan")["evidence"][0]["slug"].as_str().unwrap().to_owned();
    let said = std::process::Command::new("sh").args(["-c", "printf 'Change value to right, and nothing else.' | \"$0\" notes write \"$1\"", env!("CARGO_BIN_EXE_mallee"), &note])
        .current_dir(&lab.repo).env("HOME", &lab.dir).env("XDG_CONFIG_HOME", lab.dir.join("config")).env("XDG_DATA_HOME", lab.dir.join("data")).output().unwrap();
    assert!(said.status.success(), "{said:?}");
    let refused = lab.refused(&["factory", "answer", &key(&first), "approve"]);
    assert!(refused.contains("has changed") && refused.contains("Plan v2"), "{refused}");
    assert_eq!(lab.launched("fix"), 0);
    let second = lab.asked(&id, "plan", "approve");
    assert_eq!(second["ask"]["bound"], serde_json::json!(["Plan v2"]));
    assert!(lab.refused(&["factory", "answer", &key(&second), "send_back"]).contains("Say why"));
    lab.answer(&second, "approve", "");
    assert!(lab.refused(&["factory", "answer", &key(&second), "approve"]).contains("Nothing was sent"), "a second click");

    let run = lab.asked(&id, "accept", "approve");
    assert!(lab.told("fix").contains("and nothing else."), "the approved words, not the first ones");
    let tests = last(&run, "test")["evidence"].as_array().unwrap();
    let shown: Vec<_> = tests.iter().map(|e| (e["name"].as_str().unwrap(), e["exit"].as_i64().unwrap(), e["expected"].as_bool().unwrap())).collect();
    assert_eq!(shown, [("regression", 1, true), ("regression", 0, true), ("suite", 0, true)]);
    assert_ne!(tests[0]["commit"], tests[1]["commit"]);

    // the branch moves: that approval, and every check before it, no longer counts
    let wt = PathBuf::from(run["worktree"].as_str().unwrap());
    std::fs::write(wt.join("more"), "x").unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-qm", "outside"]);
    let head = git(&wt, &["rev-parse", "HEAD"]);
    assert!(lab.refused(&["factory", "answer", &key(&run), "approve"]).contains("Nothing was sent"));
    let run = lab.asked(&id, "accept", "approve");
    assert_eq!(run["head"], head.as_str());
    assert_eq!((lab.launched("fix"), lab.launched("test"), lab.launched("review")), (1, 2, 2), "checked again, not fixed again");
    assert_eq!(last(&run, "test")["evidence"][2]["commit"], head.as_str());
    lab.answer(&run, "approve", "");
    let run = lab.until(&id, "end", |r| r["state"]["kind"] == "finished");
    assert_eq!(run["state"]["ends"], "Ready for PR");
    assert!(run["pr_draft"].as_str().unwrap().contains("value is wrong"));
    assert_eq!(git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]), run["setup"]["branch"].as_str().unwrap());
    assert_eq!(git(&lab.repo, &["rev-parse", "main"]), main, "the base is where it was");
}

#[test]
fn a_failing_regression_returns_twice_and_then_asks() {
    let lab = Lab::new("");
    lab.play("fix", &FIX.replace("echo right > value", "echo still-wrong > value"));
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    lab.answer(&run, "approve", "");
    let run = lab.asked(&id, "test", "returns");
    assert_eq!((run["returns_used"].as_u64(), lab.launched("fix"), lab.launched("test")), (Some(2), 3, 3));
    assert!(lab.told("fix").contains("regression failed (exit 1)"), "the failure goes back with it");
    let subs: std::collections::HashSet<&str> = step(&run, "test")["attempts"].as_array().unwrap().iter().map(|a| a["sub"]["name"].as_str().unwrap()).collect();
    assert_eq!(subs.len(), 3, "a new tester each time");
    // one more, and it holds
    lab.play("fix", FIX);
    lab.answer(&run, "allow", "");
    let run = lab.asked(&id, "accept", "approve");
    assert_eq!((run["returns_used"].as_u64(), run["returns_allowed"].as_u64(), lab.launched("fix")), (Some(3), Some(3), 4));
}

#[test]
fn a_blocker_sends_it_back_and_a_wontfix_does_not_clear_it() {
    let lab = Lab::new("");
    let mallee = env!("CARGO_BIN_EXE_mallee");
    lab.play("review", &format!("if [ ! -e \"$HOME/once\" ]; then touch \"$HOME/once\"\n{mallee} review -t \"$SLUG\" add -f value -l 1 --severity blocker 'Not checked' >\"$HOME/filed\" 2>&1\n{mallee} review -t \"$SLUG\" wontfix 1 'I say so' >>\"$HOME/filed\" 2>&1\nfi\n{PASS}"));
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    lab.answer(&run, "approve", "");
    let run = lab.asked(&id, "accept", "approve");
    let filed = std::fs::read_to_string(lab.dir.join("filed")).unwrap();
    assert_eq!((step(&run, "review")["attempts"][0]["evidence"][0]["blockers"].as_u64(), lab.launched("fix")), (Some(1), 2), "{filed}");
    assert_eq!(last(&run, "review")["evidence"][0]["findings"], 0, "a review of the new commit starts with nothing in it");
    assert!(run["ask"]["question"].as_str().unwrap().contains("Not checked"), "the person confirms it is fixed");
}

#[test]
fn a_dead_process_is_replaced_once_and_nothing_is_launched_twice() {
    let lab = Lab::new("");
    lab.play("reproduce", &format!("while [ ! -e \"$HOME/go\" ]; do sleep 0.1; done\n{PASS}"));
    let id = lab.start();
    lab.until(&id, "sub at work", |r| step(r, "reproduce")["attempts"][0]["state"] == "working");
    assert!(lab.refused(&[&["factory", "start"], &Lab::BUG[..], &["--confirm", "000000000000"]].concat()).contains("changed since"));
    // its process dies, and two windows open it at once
    lab.kill(&id);
    let windows: Vec<_> = (0..2).map(|_| lab.command(&["factory", "open", &id]).spawn().unwrap()).collect();
    for mut w in windows { assert!(w.wait().unwrap().success()); }
    std::fs::write(lab.dir.join("go"), "").unwrap();
    let run = lab.asked(&id, "plan", "approve");
    assert_eq!((lab.launched("reproduce"), step(&run, "reproduce")["attempts"].as_array().unwrap().len()), (1, 1));
    // and stopping it leaves its work
    lab.json(&["factory", "stop", &id]);
    lab.until(&id, "stop", |r| r["state"]["kind"] == "stopped");
    assert!(lab.refused(&["factory", "stop", &id]).contains("already over"));
}

#[test]
fn a_tool_permission_waits_for_the_person() {
    let lab = Lab::new("");
    lab.play("reproduce-asks", "");
    let id = lab.start();
    let run = lab.until(&id, "permission", |r| r["state"]["kind"] == "needs_you");
    assert_eq!((&last(&run, "reproduce")["state"], &run["ask"]), (&"asking".into(), &Value::Null), "the sub's question, not the run's");
    std::thread::sleep(Duration::from_secs(4));
    assert!(!lab.dir.join("permission").exists(), "nobody answered for them");
    let pane = last(&run, "reproduce")["sub"]["pane"].as_str().unwrap();
    assert!(Command::new("tmux").arg("-S").arg(lab.dir.join("mux")).args(["send-keys", "-t", pane, "1"]).status().unwrap().success());
    lab.asked(&id, "plan", "approve");
}

/// Waits for a question after `before`'s.
fn next(lab: &Lab, id: &str, before: &Value) -> Value { lab.until(id, "next question", |r| !r["ask"].is_null() && r["ask"]["key"] != before["ask"]["key"]) }
fn asks(run: &Value) -> (&str, &str) { (run["ask"]["key"]["step"].as_str().unwrap(), run["ask"]["kind"].as_str().unwrap()) }

#[test]
fn what_proves_nothing_asks_and_uses_no_return() {
    let lab = Lab::new("");
    lab.play("try", PASS);
    lab.play("fix", &FIX.replace("git add -A; git commit -qm fix", "echo 'exit 127' > suite.sh; git add -A; git commit -qm fix"));
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    lab.answer(&run, "approve", "");
    // a suite that could not run is neither green nor red
    let run = next(&lab, &id, &run);
    assert_eq!((asks(&run), run["returns_used"].as_u64(), last(&run, "test")["state"].as_str()), (("test", "paused"), Some(0), Some("inconclusive")));
    lab.play("fix", &FIX.replace("git add -A; git commit -qm fix", "echo 'test -s value' > suite.sh; git add -A; git commit -qm fix"));
    lab.answer(&run, "send_back", "Put the suite back");
    // a yes that links nothing is not one
    let run = next(&lab, &id, &run);
    assert!(lab.told("fix").contains("Put the suite back"));
    assert_eq!(asks(&run), ("try", "judge"));
    assert!(lab.refused(&["factory", "answer", &key(&run), "yes"]).contains("Say why"));
    assert!(lab.refused(&["factory", "answer", &key(&run), "approve"]).contains("no such option"));
    lab.answer(&run, "yes", "I looked");
    assert_eq!(asks(&next(&lab, &id, &run)), ("accept", "approve"));
}

#[test]
fn a_regression_without_its_own_commit_goes_back() {
    let lab = Lab::new("");
    lab.play("fix", &format!("if [ ! -e \"$HOME/once\" ]; then touch \"$HOME/once\"; echo 'grep -q right value' > test.sh; echo right > value; git add -A; git commit -qm both\necho 'Result: pass'; exit; fi\ngit reset -q --hard main\n{FIX}"));
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    lab.answer(&run, "approve", "");
    let run = lab.asked(&id, "accept", "approve");
    assert_eq!((run["returns_used"].as_u64(), step(&run, "test")["attempts"][0]["evidence"].as_array().unwrap().len()), (Some(1), 0));
    assert!(lab.told("fix").contains("not in a commit of its own"));
}

#[test]
fn the_time_limit_halts_the_agent_and_asks() {
    let lab = Lab::new("");
    lab.play("fix", "sleep 60\n");
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    // almost all of it is used
    lab.edit(&id, |r| r["limit_seconds"] = (r["active_seconds"].as_u64().unwrap() + 6).into());
    lab.answer(&run, "approve", "");
    let run = next(&lab, &id, &run);
    assert_eq!((asks(&run), last(&run, "fix")["state"].as_str()), (("fix", "time"), Some("stopped")));
    lab.play("fix", FIX);
    lab.answer(&run, "allow", "");
    assert_eq!(asks(&next(&lab, &id, &run)), ("accept", "approve"));
}

#[test]
fn a_review_alone_ends_with_what_it_found() {
    let lab = Lab::new("");
    std::fs::write(lab.repo.join("value"), "other\n").unwrap();
    lab.play("review", &format!("{} review -t \"$SLUG\" add -f value -l 1 --severity blocker 'Not checked' >\"$HOME/filed\" 2>&1\n{PASS}", env!("CARGO_BIN_EXE_mallee")));
    let what = ["review_only", "--goal", "Look at it", "--agent", "claude"];
    let seen = lab.json(&[&["factory", "preview"], &what[..]].concat());
    let run = lab.json(&[&["factory", "start"], &what[..], &["--confirm", seen["stamp"].as_str().unwrap()]].concat());
    let run = lab.until(run["id"].as_str().unwrap(), "end", |r| r["state"]["kind"] == "finished");
    assert_eq!(run["state"]["ends"], "Reviewed with findings", "{:?}", std::fs::read_to_string(lab.dir.join("filed")));
    assert!(run["pr_draft"].is_null() && !run["path"].as_array().unwrap().is_empty());
    assert_eq!(git(&lab.repo, &["status", "--porcelain"]), "M value", "the checkout is as it was");
}

#[test]
fn a_launch_cut_off_is_asked_about_and_never_repeated_unasked() {
    let lab = Lab::new("");
    let id = lab.start();
    lab.asked(&id, "plan", "approve");
    lab.kill(&id);
    // as saved just before a launch that nobody saw the end of
    lab.edit(&id, |r| {
        (r["ask"], r["state"], r["launched"]) = (Value::Null, serde_json::json!({ "kind": "working" }), 0.into());
        let plan = r["steps"].as_array_mut().unwrap().iter_mut().find(|s| s["id"] == "plan").unwrap();
        (plan["attempts"][0]["state"], plan["attempts"][0]["sub"]["name"], plan["attempts"][0]["sub"]["pane"]) = ("launching".into(), "ghost-plan".into(), Value::Null);
    });
    assert_eq!(lab.show(&id)["state"]["kind"], "unknown", "said, not guessed");
    lab.json(&["factory", "open", &id]);
    let run = lab.asked(&id, "plan", "launch");
    assert_eq!(lab.launched("plan"), 1);
    lab.answer(&run, "again", "");
    assert_eq!(asks(&next(&lab, &id, &run)), ("plan", "approve"));
    assert_eq!(lab.launched("plan"), 2);
}
