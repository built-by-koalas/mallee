//! A factory run end to end, with a scripted agent in place of claude: the plan's list of paths to prove.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

/// Plays each step by its name: `$HOME/play/<step>` is run in the worktree, and what it prints is the reply.
const AGENT: &str = r#"#!/usr/bin/env python3
import datetime, json, os, re, subprocess, sys, termios, traceback, tty, uuid
home, cwd = os.environ["HOME"], os.getcwd()
def crashed(*e):
    with open(os.path.join(home, "crash"), "a") as f: traceback.print_exception(*e, file=f)
sys.excepthook = crashed
folder = os.path.join(home, ".claude/projects", re.sub(r"[^A-Za-z0-9]", "-", cwd))
os.makedirs(folder, exist_ok=True)
ident = sys.argv[sys.argv.index("--session-id") + 1] if "--session-id" in sys.argv else str(uuid.uuid4())
log = os.path.join(folder, ident + ".jsonl")
def keep(kind, content):
    at = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3] + "Z"
    message = {"role": kind, "content": content}
    if kind == "assistant":
        message.update(id=str(uuid.uuid4()), model="scripted", usage={"input_tokens": 10, "output_tokens": 2})
    with open(log, "a") as f:
        f.write(json.dumps({"type": kind, "uuid": str(uuid.uuid4()), "sessionId": ident, "cwd": cwd, "timestamp": at, "message": message}, separators=(",", ":")) + "\n")
def state(value):
    subprocess.run(["tmux", "-S", os.environ["MALLEE_MUX_TMUX_SOCKET"], "set", "-pt", os.environ["TMUX_PANE"], "@mallee_state", value], check=True)
def box(words=""):
    rule = "─" * 40
    mode = "\n  ⏵⏵ accept edits on" if "acceptEdits" in sys.argv else ""
    os.write(1, f"\033[2J\033[H? for shortcuts\n{rule}\n❯ {words}\n{rule}{mode}".replace("\n", "\r\n").encode())
def play(task):
    state("busy")
    step = re.search(r"You do one step, (\w+)", task).group(1).lower()
    with open(os.path.join(home, "launched"), "a") as f: f.write(step + "\n")
    with open(os.path.join(home, "told-" + step), "w") as f: f.write(task)
    with open(os.path.join(home, "modes"), "a") as f: f.write(step + " " + (sys.argv[sys.argv.index("--permission-mode") + 1] if "--permission-mode" in sys.argv else "the machine's own") + "\n")
    # as its hooks do, before there is a transcript; the other steps' agents have none, and are known by theirs
    late = step == "reproduce"
    if not late: keep("user", task)
    if late: subprocess.run(["tmux", "-S", os.environ["MALLEE_MUX_TMUX_SOCKET"], "set", "-pt", os.environ["TMUX_PANE"], "@mallee_session", ident], check=True)
    if os.path.exists(os.path.join(home, "play", step + "-asks")):
        subprocess.run(["tmux", "-S", os.environ["MALLEE_MUX_TMUX_SOCKET"], "set", "-pt", os.environ["TMUX_PANE"], "@mallee_permission", "sample"], check=True)
        state("asks")
        os.write(1, "\033[2J\033[HRun rm?\r\n❯ 1. Yes\r\n  2. No\r\nEnter to select · ↑/↓ to navigate · Esc to cancel".encode())
        pressed = os.read(0, 1)
        with open(os.path.join(home, "permission"), "wb") as f: f.write(pressed)
        box()
        state("busy")
    env = dict(os.environ, SLUG=(re.search(r"-t ([^\s`]+)", task) or [None, ""])[1],
               EVIDENCE=(re.search(r"Put evidence you make in (\S+)\.\n", task) or [None, ""])[1])
    done = subprocess.run(["sh", os.path.join(home, "play", step)], capture_output=True, text=True, env=env)
    if late: keep("user", task)
    keep("assistant", [{"type": "text", "text": "Looking around first."}])
    keep("assistant", [{"type": "text", "text": done.stdout or done.stderr}])
    state("idle")
tty.setraw(0, termios.TCSANOW)
os.write(1, b"\033[?2004h")
box()
held = b""
while True:
    got = os.read(0, 65536)
    if not got: break
    held += got
    if held == b"\x1b": held = b""
    box(re.sub(rb"\x1b\[20[01]~", b"", held).decode(errors="ignore").rstrip("\r").replace("\r", "\n"))
    if held.endswith(b"\r") and (b"\x1b[200~" not in held or b"\x1b[201~" in held):
        text = re.sub(rb"\x1b\[20[01]~", b"", held).decode().replace("\r", "\n").strip()
        held = b""
        # (gone from its box as it takes them)
        box()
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

/// A workflow that edits nothing, with a plan and a question at its end.
const LOOK: &str = r#"
[[workflows.look.steps]]
id = "plan"
owner = "planner"
done = "Say what to look at."
gate = { kind = "person", who = "starter" }

[[workflows.look.steps]]
id = "review"
owner = "reviewer"
done = "Record findings."
gate = { kind = "review" }

[[workflows.look.steps]]
id = "decide"
owner = "starter"
done = "Decide on it."
gate = { kind = "person", who = "starter" }
"#;

impl Lab {
    fn new(setup: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let repo = dir.join("garden");
        for d in ["bin", "play", ".claude", "config", "garden/.mallee"] { std::fs::create_dir_all(dir.join(d)).unwrap(); }
        script(&dir.join("bin/claude"), AGENT);
        std::fs::write(dir.join(".claude/settings.json"), r#"{"permissions":{"defaultMode":"auto"}}"#).unwrap();
        std::fs::write(dir.join(".gitconfig"), "[user]\nname=Lab\nemail=test@example.invalid\n[init]\ndefaultBranch=main\n[maintenance]\nauto=false\n").unwrap();
        let lab = Lab { dir, repo, _temp: temp };
        for (step, text) in [("reproduce", PASS), ("fix", FIX), ("test", PASS), ("review", PASS)] { lab.play(step, text); }
        lab.play("plan", &format!("echo 'Change value to right.'\n{PASS}"));
        lab.play("try", &format!("echo 'saw it, TOKEN=abcdef123456' > \"$EVIDENCE/proof.txt\"\n{PASS}echo \"Evidence: proof.txt\"\n"));
        git(&lab.repo, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.name", "Lab"), ("user.email", "test@example.invalid"), ("maintenance.auto", "false")] { git(&lab.repo, &["config", k, v]); }
        std::fs::write(lab.repo.join("value"), "wrong\n").unwrap();
        std::fs::write(lab.repo.join("suite.sh"), "test -s value || exit 1\n[ -e \"$HOME/suite\" ] && . \"$HOME/suite\"\nexit 0\n").unwrap();
        let file = include_str!("../src/factory/bug_fix.toml").replace("regression = { argv = []", "regression = { argv = [\"sh\", \"test.sh\"]").replace("suite = { argv = []", "suite = { argv = [\"mallee\", \"queue\", \"--\", \"sh\", \"suite.sh\"]");
        std::fs::write(lab.repo.join(".mallee/factory.toml"), file + LOOK).unwrap();
        if !setup.is_empty() { 
            std::fs::create_dir_all(lab.repo.join(".git/mallee")).unwrap();
            std::fs::write(lab.repo.join(".git/mallee/config.toml"), setup).unwrap();
        }
        git(&lab.repo, &["add", "-A"]);
        git(&lab.repo, &["commit", "-qm", "first"]);
        lab
    }

    fn play(&self, step: &str, text: &str) { std::fs::write(self.dir.join("play").join(step), text).unwrap(); }

    fn command(&self, args: &[&str]) -> Command { self.running(Path::new(env!("CARGO_BIN_EXE_mallee")), args) }

    fn running(&self, exe: &Path, args: &[&str]) -> Command {
        let mut c = Command::new(exe);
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

    fn start(&self) -> String { self.start_with(&Self::BUG) }

    fn start_with(&self, what: &[&str]) -> String {
        let seen = self.json(&[&["factory", "preview"], what].concat());
        assert_eq!(seen["preview"]["gaps"], serde_json::json!([]));
        let run = self.json(&[&["factory", "start"], what, &["--confirm", seen["stamp"].as_str().unwrap()]].concat());
        run["id"].as_str().unwrap().into()
    }

    /// The person writes this into a note.
    fn note(&self, slug: &str, text: &str) {
        let out = self.command(&["notes", "write", slug]).stdin(std::fs::File::open({ let f = self.dir.join("words"); std::fs::write(&f, text).unwrap(); f }).unwrap()).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    fn tag(&self, pane: &str, name: &str, value: &str) {
        assert!(Command::new("tmux").arg("-S").arg(self.dir.join("mux")).args(["set", "-pt", pane, name, value]).status().unwrap().success());
    }

    /// Every terminal, how it ended, and its last lines: what a run that got nowhere leaves to go by.
    fn terminals(&self) -> String {
        let tmux = |args: &[&str]| String::from_utf8_lossy(&Command::new("tmux").arg("-S").arg(self.dir.join("mux")).args(args).output().unwrap().stdout).into_owned();
        let all = tmux(&["list-panes", "-a", "-F", "#{pane_id} #{session_name} dead=#{pane_dead} exit=#{pane_dead_status} signal=#{pane_dead_signal}"]);
        all.lines().map(|l| format!("{l}\n{}\n", tmux(&["capture-pane", "-pt", l.split(' ').next().unwrap()]).trim())).collect()
    }

    fn event(&self, id: &str) -> Value {
        let out = self.try_mallee(&["factory", "events", id]);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn show(&self, id: &str) -> Value { self.json(&["factory", "show", id]) }

    fn until(&self, id: &str, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        let began = Instant::now();
        loop {
            let run = self.show(id);
            if is(&run) { return run; }
            assert!(began.elapsed() < Duration::from_secs(90), "no {what}: {run:#}\n{}\n{}", std::fs::read_to_string(self.dir.join("crash")).unwrap_or_default(), self.terminals());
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

    fn answer(&self, run: &Value, pick: &str, reason: &str) -> Value { self.person(run, pick, reason).unwrap() }
    fn not_taken(&self, run: &Value, pick: &str, reason: &str) -> String { self.person(run, pick, reason).unwrap_err() }

    /// As mallee's own page does it: in a process of its own (`the_person_answers`), as the lab's home is.
    fn person(&self, run: &Value, pick: &str, reason: &str) -> Result<Value, String> {
        let said = tempfile::NamedTempFile::new_in(&self.dir).unwrap();
        let out = self.running(&std::env::current_exe().unwrap(), &["--exact", "the_person_answers", "--nocapture"])
            .env("LAB_SAID", said.path()).env("LAB_KEY", key(run)).env("LAB_PICK", pick).env("LAB_REASON", reason).output().unwrap();
        let text = std::fs::read_to_string(said.path()).unwrap();
        assert!(out.status.success() && !text.is_empty(), "{out:?}");
        serde_json::from_str(&text).unwrap()
    }

    fn mux(&self, args: &[&str]) -> String {
        let out = Command::new("tmux").arg("-S").arg(self.dir.join("mux")).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
    }

    fn saved(&self, id: &str) -> Vec<u8> { std::fs::read(self.repo.join(".git/mallee/factory").join(id).join("run.json")).unwrap() }

    /// The process carrying the run dies, with no chance to say so.
    fn kill(&self, id: &str) {
        let panes = Command::new("tmux").arg("-S").arg(self.dir.join("mux")).args(["list-panes", "-a", "-F", "#{session_name} #{pane_pid}"]).output().unwrap();
        let panes = String::from_utf8(panes.stdout).unwrap();
        let pid = panes.lines().find_map(|l| l.split_once(&format!("factory-{id} "))).unwrap().1;
        assert!(Command::new("kill").args(["-9", pid]).status().unwrap().success());
        // told to die is not dead: until then the run is still its own
        let lock = std::fs::File::open(self.repo.join(".git/mallee/factory").join(id).join("owner.lock")).unwrap();
        for _ in 0..500 { if lock.try_lock().is_ok() { return; } std::thread::sleep(Duration::from_millis(20)); }
        panic!("the killed process still has the run");
    }

    /// Changes the saved state. Only while the run waits or its process is dead: nothing else writes it then.
    fn edit(&self, id: &str, change: impl FnOnce(&mut Value)) {
        let file = self.repo.join(".git/mallee/factory").join(id).join("run.json");
        let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        change(&mut saved);
        std::fs::write(&file, saved.to_string()).unwrap();
    }

    /// The panes that carry the run's mark, as tmux has them.
    fn alive(&self, id: &str) -> Vec<String> {
        let panes = Command::new("tmux").arg("-S").arg(self.dir.join("mux")).args(["list-panes", "-a", "-F", "#{@mallee_factory} #{pane_id} #{@mallee_name}"]).output().unwrap();
        String::from_utf8(panes.stdout).unwrap().lines().filter_map(|l| l.strip_prefix(&format!("{id} "))).map(str::to_owned).collect()
    }

    fn launched(&self, step: &str) -> usize { std::fs::read_to_string(self.dir.join("launched")).unwrap_or_default().lines().filter(|l| *l == step).count() }
    fn told(&self, step: &str) -> String { std::fs::read_to_string(self.dir.join(format!("told-{step}"))).unwrap() }
}

fn key(run: &Value) -> String {
    let k = &run["ask"]["key"];
    format!("{}/{}/{}/{}", k["run"].as_str().unwrap(), k["step"].as_str().unwrap(), k["attempt"], k["inputs"].as_str().unwrap())
}

fn running(pid: &str) -> bool {
    let out = Command::new("ps").args(["-o", "stat=", "-p", pid.trim()]).output().unwrap();
    let stat = String::from_utf8(out.stdout).unwrap();
    !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

fn step<'a>(run: &'a Value, id: &str) -> &'a Value { run["steps"].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap() }
fn last<'a>(run: &'a Value, id: &str) -> &'a Value { step(run, id)["attempts"].as_array().unwrap().last().unwrap() }

/// No test by itself: the process `Lab::person` starts.
#[test]
fn the_person_answers() {
    let Some(said) = std::env::var_os("LAB_SAID") else { return };
    let var = |name: &str| std::env::var(name).unwrap();
    let run = mallee::factory::answer(Path::new("."), &var("LAB_KEY").parse().unwrap(), var("LAB_PICK").parse().unwrap(), &var("LAB_REASON"), mallee::factory::Screen::Terminal);
    std::fs::write(said, serde_json::to_string(&run.map_err(|e| e.to_string())).unwrap()).unwrap();
}

/// Only built-in screens answer. Review every new caller here.
#[test]
fn factory_decisions_use_only_the_reviewed_entry_points() {
    fn calls(dir: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() { calls(&path, found); continue; }
            if path.extension().is_none_or(|e| e != "rs") { continue; }
            let text = std::fs::read_to_string(&path).unwrap();
            let name = path.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().display().to_string();
            for _ in text.matches("factory::answer(").chain(text.matches("run::answer(")) { found.push(name.clone()); }
            // (nor under another name)
            for list in text.split("factory::{").skip(1) {
                assert!(!list.split('}').next().unwrap().split(',').any(|w| w.trim().split(' ').next() == Some("answer")), "{name}");
            }
            assert!(!text.contains("factory::answer as") && !text.contains("factory::answer;") && !text.contains("factory::*"), "{name}");
        }
    }
    let mut found = vec![];
    for dir in ["src", "crates"] { calls(&Path::new(env!("CARGO_MANIFEST_DIR")).join(dir), &mut found); }
    found.sort();
    assert_eq!(found, ["src/api.rs", "src/api/graph.rs", "src/factory_cli.rs", "src/pages/factory.rs", "src/web.rs"]);
}

#[test]
fn chat_decision_is_bound_to_the_current_question_and_excludes_workers() {
    let lab = Lab::new("");
    let id = lab.start();
    let first = lab.asked(&id, "plan", "approve");
    let key = key(&first);
    let args = ["factory", "decide", &key, "stop", "--user-decision", "Stop this test"];
    let before = lab.saved(&id);
    let blocked = lab.command(&args).env("MALLEE_FACTORY_RUN", &id).output().unwrap();
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("cannot answer for the person"));
    assert!(lab.refused(&args[..4]).contains("--user-decision"));
    assert_eq!(lab.saved(&id), before);
    let result = lab.json(&args);
    assert_eq!(result["answered"][0]["reason"], "Relayed from chat: Stop this test");
    assert!(lab.refused(&args).contains("already answered"));
}

#[test]
fn mcp_runs_the_cli_in_the_managed_checkout_and_relays_only_current_decisions() {
    use std::io::Write;
    use std::process::Stdio;
    let lab = Lab::new("");
    let call = |name: &str, args: Value| {
        let mut child = lab.command(&["mcp", "--manage"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let request = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
        writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        let result = &reply["result"];
        let text = result["content"][0]["text"].as_str().unwrap();
        if result["isError"] == true { Err(text.to_owned()) } else { Ok(serde_json::from_str::<Value>(text).unwrap()) }
    };
    std::fs::write(lab.repo.join("value"), "changed").unwrap();
    let mut setup = serde_json::json!({"workflow":"look","goal":"Review value","agent":"claude"});
    let preview = call("factory_preview", setup.clone()).unwrap();
    setup["stamp"] = preview["stamp"].clone();
    let run = call("factory_start", setup).unwrap();
    let id = run["id"].as_str().unwrap();
    let plan = lab.asked(id, "plan", "approve");
    let event = call("factory_events", serde_json::json!({"run":id})).unwrap();
    assert_eq!(event["question"]["decision_key"], key(&plan));
    let args = serde_json::json!({"decision_key":key(&plan),"pick":"stop","user_decision":"Stop the test"});
    let stopped = call("factory_decide", args.clone()).unwrap();
    assert_eq!(stopped["answered"][0]["pick"], "stop");
    assert!(call("factory_decide", args).unwrap_err().contains("already answered"));
}

#[test]
fn bare_answer_is_refused_and_the_page_works() {
    let lab = Lab::new("");
    let id = lab.start();
    let first = lab.asked(&id, "plan", "approve");
    let before = lab.saved(&id);
    for words in [vec!["approve"], vec!["approve", "--reason", "I read it"], vec!["stop", "--json"]] {
        let out = lab.command(&[&["factory", "answer", &key(&first)], &words[..]].concat()).env_remove("MALLEE_FACTORY_RUN").output().unwrap();
        assert!(out.status.code() == Some(1) && String::from_utf8_lossy(&out.stderr).contains("Only you can answer this"), "{out:?}");
    }
    assert!(lab.saved(&id) == before, "a command changed the run");

    // the person, in a terminal of their own
    std::fs::create_dir_all(lab.dir.join("config/mallee")).unwrap();
    std::fs::write(lab.dir.join("config/mallee/hooks-off"), "").unwrap();
    let mut open = Command::new("tmux");
    open.arg("-S").arg(lab.dir.join("mux")).args(["new-session", "-d", "-s", "person", "-x", "120", "-y", "44", "-c"]).arg(&lab.repo).arg("env").args(["-u", "MALLEE_FACTORY_RUN", "MALLEE_START=here", "TERM=xterm-256color"]);
    for (k, v) in lab.command(&[]).get_envs() { if let Some(v) = v { open.arg(format!("{}={}", k.to_str().unwrap(), v.to_str().unwrap())); } }
    assert!(open.arg(env!("CARGO_BIN_EXE_mallee")).status().unwrap().success());
    let shows = |words: &str| {
        let began = Instant::now();
        loop {
            let screen = lab.mux(&["capture-pane", "-pt", "person"]);
            if screen.contains(words) { return screen; }
            assert!(began.elapsed() < Duration::from_secs(20), "never showed {words:?}:\n{screen}");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let press = |key: &str| { lab.mux(&["send-keys", "-t", "person", key]); };
    // longer than a question has to stand before a key counts for it
    let looks = || std::thread::sleep(Duration::from_secs(1));
    shows("◨");
    press("C-l");
    shows("Open the run");
    press("Enter");
    assert!(shows("What is asked").contains("Plan v1"));
    shows("The plan, in the agent's words");
    looks();
    press("Enter");
    shows("Choose an answer first");
    press("1");
    shows("Send answer");
    // the plan changes under the answer that was chosen
    let note = last(&first, "plan")["evidence"][0]["slug"].as_str().unwrap().to_owned();
    lab.note(&note, "Change value to right, and nothing else.");
    press("Enter");
    shows("Nothing was sent");
    shows("Plan v2");
    looks();
    press("1");
    press("Enter");
    looks();
    assert!(lab.show(&id)["answered"].as_array().unwrap().is_empty() && lab.launched("fix") == 0, "keys meant for the one before");
    press("C-l");
    looks();
    press("1");
    shows("Send answer");
    press("Enter");
    let run = lab.until(&id, "the person's yes", |r| r["answered"].as_array().is_some_and(|a| !a.is_empty()));
    assert_eq!((&run["answered"][0]["from"], &run["answered"][0]["pick"], &run["answered"][0]["bound"]), (&"terminal".into(), &"approve".into(), &serde_json::json!(["Plan v2"])));
    lab.asked(&id, "accept", "approve");
}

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
    std::fs::write(lab.dir.join("suite"), "echo 'running 50 tests'\nfor i in $(seq 1 50); do echo \"test case_$i ... ok\"; done\necho 'warning: keep this'\necho 'test result: ok. 50 passed; 0 failed'\n").unwrap();
    let main = git(&lab.repo, &["rev-parse", "main"]);
    let id = lab.start();
    // yesterday's click: the plan changes after it is shown
    let first = lab.asked(&id, "plan", "approve");
    assert_eq!(first["ask"]["bound"], serde_json::json!(["Plan v1"]));
    assert!(step(&first, "gather")["skipped"].is_string());
    let note = last(&first, "plan")["evidence"][0]["slug"].as_str().unwrap().to_owned();
    let written = lab.command(&["notes", "read", &note]).output().unwrap();
    let written = String::from_utf8_lossy(&written.stdout);
    assert!(written.contains("Change value to right.") && !written.contains("Looking around first."), "the plan, not the way there: {written}");
    assert!(lab.told("plan").contains("runs regression, `sh test.sh`"), "a plan names the test that is run");
    lab.note(&note, "Change value to right, and nothing else.");
    let refused = lab.not_taken(&first, "approve", "");
    assert!(refused.contains("has changed") && refused.contains("Plan v2"), "{refused}");
    assert_eq!(lab.launched("fix"), 0);
    let second = lab.asked(&id, "plan", "approve");
    assert_eq!(second["ask"]["bound"], serde_json::json!(["Plan v2"]));
    assert!(lab.not_taken(&second, "send_back", "").contains("Say why"));
    lab.answer(&second, "approve", "");
    assert!(lab.not_taken(&second, "approve", "").contains("Nothing was sent"), "a second click");

    let run = lab.asked(&id, "accept", "approve");
    // this machine starts claude in auto: no step may
    let modes = std::fs::read_to_string(lab.dir.join("modes")).unwrap();
    assert!(modes.contains("reproduce manual\n") && modes.contains("fix acceptEdits\n"), "{modes}");
    assert!(modes.lines().all(|l| ["manual", "acceptEdits", "plan"].contains(&l.split_once(' ').unwrap().1)), "{modes}");
    assert!(lab.told("fix").contains("and nothing else."), "the approved words, not the first ones");
    assert!(lab.told("fix").contains(&format!("of the note {note} as it is. Do not write to it")), "a builder that keeps notes current would undo the approval");
    assert!(lab.told("fix").contains("runs regression, `sh test.sh`") && lab.told("fix").contains("runs suite, `mallee queue -- sh suite.sh`"), "it knows which test it is asked for");
    let tests = last(&run, "test")["evidence"].as_array().unwrap();
    let shown: Vec<_> = tests.iter().map(|e| (e["name"].as_str().unwrap(), e["exit"].as_i64().unwrap(), e["expected"].as_bool().unwrap())).collect();
    assert_eq!(shown, [("regression", 1, true), ("regression", 0, true), ("suite", 0, true)]);
    assert_ne!(tests[0]["commit"], tests[1]["commit"]);
    let event = lab.event(&id);
    assert_eq!(event["commit"], tests[1]["commit"]);
    let proof = event["steps"].as_array().unwrap().iter().find(|s| s["step"] == "test").unwrap();
    assert_eq!(proof["evidence"][2]["exit"], 0);
    assert!(proof["evidence"][2].get("excerpt").is_none());
    let key = format!("{id}-test-1-3");
    let command = ["factory", "report", &id, &key];
    let short = lab.try_mallee(&command);
    assert!(short.status.success(), "{short:?}");
    let text = String::from_utf8_lossy(&short.stdout);
    assert!(text.contains("exit 0 · 50 passing lines omitted") && text.contains("warning: keep this"), "{text}");
    let full = lab.try_mallee(&["factory", "report", &id, &key, "--raw"]);
    assert!(full.status.success() && full.stdout.len() > short.stdout.len());
    assert_eq!(lab.command(&command).env("MALLEE_COMPACT_REPORTS", "0").output().unwrap().stdout, full.stdout);
    let receipts = std::fs::read_to_string(lab.repo.join(format!(".git/mallee/factory/{id}/reports.jsonl"))).unwrap();
    let sent: Vec<Value> = receipts.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0]["sent_bytes"], short.stdout.len());
    assert_eq!(sent[1]["sent_bytes"], full.stdout.len());
    assert_eq!(sent[1]["setting"], "explicit --raw");
    let config = lab.repo.join(".git/mallee/config.toml");
    std::fs::write(&config, "[efficiency]\ncompact_reports = false\n").unwrap();
    assert_eq!(lab.try_mallee(&command).stdout, full.stdout);
    std::fs::remove_file(&config).unwrap();
    let history = lab.try_mallee(&["factory", "decisions"]);
    let history = String::from_utf8_lossy(&history.stdout);
    assert!(history.contains("project setting") && history.contains("passing tests"), "{history}");
    assert!(!lab.try_mallee(&["factory", "report", &id, "../other"]).status.success());
    let report = lab.json(&["usage", "--tasks"]);
    let attempts = report["tasks"][format!("factory/{id}")].as_array().unwrap();
    let checked = attempts.iter().find(|a| a["step"] == "test").unwrap();
    assert_eq!(checked["checks"][1]["commit"], tests[1]["commit"]);
    assert_eq!(checked["checks"][1]["exit"], 0);
    assert_eq!(report["unattributed"], 0, "{report}");
    assert!(report["total"].as_u64().unwrap() > 0, "{report}");

    // the branch moves: that approval, and every check before it, no longer counts
    let wt = PathBuf::from(run["worktree"].as_str().unwrap());
    std::fs::write(wt.join("more"), "x").unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-qm", "outside"]);
    let head = git(&wt, &["rev-parse", "HEAD"]);
    assert!(lab.not_taken(&run, "approve", "").contains("Nothing was sent"));
    let run = lab.asked(&id, "accept", "approve");
    assert_eq!(run["head"], head.as_str());
    assert_eq!((lab.launched("fix"), lab.launched("test"), lab.launched("review")), (1, 2, 2), "checked again, not fixed again");
    assert_eq!(last(&run, "test")["evidence"][2]["commit"], head.as_str());
    // what was shown is altered: that question no longer stands, and the next names what is there now
    let shown = |r: &Value| r["ask"]["bound"].as_array().unwrap().iter().find_map(|b| b.as_str().unwrap().strip_prefix("proof.txt ").map(str::to_owned)).unwrap();
    std::fs::write(last(&run, "try")["evidence"][0]["path"].as_str().unwrap(), "saw something else").unwrap();
    assert!(lab.not_taken(&run, "approve", "").contains("Nothing was sent"));
    let altered = lab.asked(&id, "accept", "approve");
    assert_ne!(shown(&run), shown(&altered));
    assert_eq!(run["ask"]["title"], altered["ask"]["title"], "the same question again");
    // as the run ends one of its agents is at work, one asks, one's question is not on its screen yet, one has
    // words waiting, and one waits for a sign-in though its hooks say it is done
    let [first, second, third, fourth, fifth] = ["reproduce", "plan", "fix", "test", "review"].map(|s| last(&run, s)["sub"]["pane"].as_str().unwrap().to_owned());
    for (p, tag, value) in [(&first, "state", "busy"), (&third, "state", "asks"), (&fourth, "pending", "more"), (&fifth, "state", "done")] { lab.tag(p, &format!("@mallee_{tag}"), value); }
    let tty = Command::new("tmux").arg("-S").arg(lab.dir.join("mux")).args(["display-message", "-pt", &fifth, "#{pane_tty}"]).output().unwrap();
    let tty = String::from_utf8(tty.stdout).unwrap().trim().to_owned();
    std::fs::write(&tty, "\x1b[2J\x1b[HSign in with your account\r\n").unwrap();
    let press = |keys: &[&str]| assert!(Command::new("tmux").arg("-S").arg(lab.dir.join("mux")).args(["send-keys", "-t", &second]).args(keys).status().unwrap().success());
    lab.play("plan-asks", "");
    press(&["You do one step, Plan", "Enter"]);
    lab.until(&id, "a question on its screen", |_| lab.terminals().contains("Run rm?"));
    lab.answer(&altered, "approve", "");
    let run = lab.until(&id, "end", |r| r["state"]["kind"] == "finished");
    lab.until(&id, "its agents at rest closed", |_| lab.alive(&id).len() == 5);
    assert!(lab.refused(&["factory", "stop", &id]).ends_with("already over\n"));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(lab.alive(&id).len(), 5, "those at work, asking or waiting stay");
    lab.tag(&first, "@mallee_state", "idle");
    lab.until(&id, "it closed once at rest, with nobody pressing Stop", |_| lab.alive(&id).len() == 4);
    // with its process dead, opening it or stopping it again does that
    lab.kill(&id);
    press(&["1"]);
    lab.tag(&third, "@mallee_state", "idle");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(lab.alive(&id).len(), 4);
    assert_eq!(lab.json(&["factory", "open", &id])["state"]["kind"], "finished");
    assert_eq!(lab.alive(&id).len(), 2);
    lab.tag(&fourth, "@mallee_pending", "");
    assert!(lab.refused(&["factory", "stop", &id]).contains("already over. Closed 1 agent it had left open"));
    std::fs::write(&tty, "\x1b[2J\x1b[H? for shortcuts\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(lab.refused(&["factory", "stop", &id]).contains("already over. Closed 1 agent it had left open"));
    assert_eq!(lab.alive(&id), [""; 0]);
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
    let fixes = step(&run, "fix")["attempts"].as_array().unwrap();
    let editor = fixes[0]["sub"]["pane"].as_str().unwrap();
    assert!(fixes.iter().all(|a| a["sub"]["pane"] == editor), "the editor still in edits mode takes the returns");
    lab.play("fix", FIX);
    let original = fixes[2]["sub"]["conversation"].as_str().unwrap();
    let still_there = || lab.alive(&id).iter().any(|p| p.split_whitespace().next() == Some(editor));
    let held = || {
        let paused = lab.asked(&id, "fix", "paused");
        assert!(still_there() && lab.launched("fix") == 3);
        paused
    };
    lab.tag(editor, "@mallee_session", "another");
    lab.answer(&run, "allow", "");
    let paused = held();
    let tty = lab.mux(&["display-message", "-pt", editor, "#{pane_tty}"]);
    std::fs::write(tty, "\x1b[2J\x1b[H────────\r\n❯ \r\n────────\r\n  ⏵⏵ auto mode on\r\n").unwrap();
    lab.answer(&paused, "again", "");
    let paused = held();
    lab.tag(editor, "@mallee_session", original);
    // Fail the close itself, after the editor passed the checks for closing it.
    let real = String::from_utf8(Command::new("sh").args(["-c", "command -v tmux"]).output().unwrap().stdout).unwrap();
    let tmux = lab.dir.join("bin/tmux");
    script(&tmux, &format!(r#"#!/bin/sh
case "$*" in *"kill-pane -t {editor}") echo held > "$HOME/held"; exit 1;; esac
exec '{}' "$@"
"#, real.trim()));
    lab.answer(&paused, "again", "");
    let paused = held();
    assert!(lab.dir.join("held").exists());
    std::fs::remove_file(tmux).unwrap();
    lab.answer(&paused, "again", "");
    let run = lab.asked(&id, "accept", "approve");
    assert!(!still_there());
    assert_eq!((run["returns_used"].as_u64(), run["returns_allowed"].as_u64(), lab.launched("fix")), (Some(3), Some(3), 4));
    assert_ne!(last(&run, "fix")["sub"]["pane"], editor);
    let line = step(&run, "fix")["attempts"][2]["line"].as_str().unwrap();
    assert!(line.contains("edits") && line.contains("fresh editor"), "{line}");
    assert_eq!(std::fs::read_to_string(lab.dir.join("modes")).unwrap().matches("fix acceptEdits").count(), 4);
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
    assert!(run["ask"]["pieces"].to_string().contains("Not checked"), "the person confirms it is fixed");
}

#[test]
fn a_dead_process_is_replaced_once_and_nothing_is_launched_twice() {
    let lab = Lab::new("");
    lab.play("reproduce", &format!("while [ ! -e \"$HOME/go\" ]; do sleep 0.1; done\n{PASS}"));
    let id = lab.start_with(&[&Lab::BUG[..], &["--model", "sonnet"]].concat());
    lab.until(&id, "sub at work, its thread known", |r| step(r, "reproduce")["attempts"][0]["state"] == "working" && step(r, "reproduce")["attempts"][0]["sub"]["conversation"].is_string());
    assert!(lab.refused(&[&["factory", "start"], &Lab::BUG[..], &["--confirm", "000000000000"]].concat()).contains("changed since"));
    // its process dies, and two windows open it at once
    lab.kill(&id);
    // tmux still shows a live job in its place for a moment
    lab.until(&id, "its terminal free", |_| lab.try_mallee(&["run", &format!("factory-{id}"), "--", "sleep", "1"]).status.success());
    let windows: Vec<_> = (0..2).map(|_| lab.command(&["factory", "open", &id]).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap()).collect();
    for w in windows { let out = w.wait_with_output().unwrap(); assert!(out.status.success(), "{out:?}\n{}", lab.terminals()); }
    lab.until(&id, "a process that has it", |r| r["state"]["kind"] == "working");
    let all = Command::new("ps").args(["-A", "-o", "args="]).output().unwrap();
    assert_eq!(String::from_utf8(all.stdout).unwrap().lines().filter(|l| l.ends_with(&format!("factory carry {id}")) && !l.contains("sh -c")).count(), 1, "one process carries it");
    std::fs::write(lab.dir.join("go"), "").unwrap();
    let run = lab.asked(&id, "plan", "approve");
    assert_eq!((lab.launched("reproduce"), step(&run, "reproduce")["attempts"].as_array().unwrap().len()), (1, 1));
    assert_eq!(last(&run, "plan")["sub"]["choice"]["model"], "sonnet");
    let event = lab.event(&id);
    assert_eq!(event["question"]["key"], run["ask"]["key"]);
    assert_eq!(event, lab.event(&id));
    assert_eq!(lab.launched("plan"), 1);
    // and stopping it leaves its work
    assert!(!lab.alive(&id).is_empty(), "its idle subs are still there");
    lab.json(&["factory", "stop", &id]);
    let run = lab.until(&id, "stop", |r| r["state"]["kind"] == "stopped");
    assert_eq!(lab.alive(&id), [""; 0]);
    // their windows are closed, and their threads still open
    let threads = ["reproduce", "plan"].map(|s| last(&run, s)["sub"]["conversation"].as_str().unwrap_or_default().to_owned());
    assert_ne!(threads[0], threads[1]);
    for (t, goal) in threads.iter().zip(["one step, Reproduce", "one step, Plan"]) {
        let out = lab.command(&["thread", "show", t]).current_dir(run["worktree"].as_str().unwrap()).output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains(goal), "{t}: {out:?}");
    }
    assert!(lab.refused(&["factory", "stop", &id]).contains("already over"));
}

/// The step under way is finished, and nothing is asked of the person for it.
#[test]
fn while_all_agents_are_stopped_a_run_finishes_its_step_and_waits_before_the_next() {
    let lab = Lab::new("");
    lab.play("reproduce", &format!("while [ ! -e \"$HOME/go\" ]; do sleep 0.1; done\n{PASS}"));
    let id = lab.start();
    lab.until(&id, "sub at work", |r| step(r, "reproduce")["attempts"][0]["state"] == "working");
    // as `halt::begin` writes it, for everything
    let stop = lab.dir.join("config/mallee/stopped.json");
    std::fs::create_dir_all(stop.parent().unwrap()).unwrap();
    std::fs::write(&stop, r#"[{"place":"","at":1}]"#).unwrap();
    std::fs::write(lab.dir.join("go"), "").unwrap();
    lab.until(&id, "first step over", |r| step(r, "reproduce")["passed"] == true);
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(5) {
        let run = lab.show(&id);
        assert!(lab.launched("plan") == 0 && run["ask"].is_null() && step(&run, "plan")["attempts"].as_array().unwrap().is_empty(), "{run:#}");
        std::thread::sleep(Duration::from_millis(200));
    }
    std::fs::remove_file(&stop).unwrap();
    lab.asked(&id, "plan", "approve");
    assert_eq!((lab.launched("reproduce"), lab.launched("plan")), (1, 1));
}

#[test]
fn a_tool_permission_waits_for_the_person() {
    let lab = Lab::new("");
    lab.play("reproduce-asks", "");
    let id = lab.start();
    let run = lab.until(&id, "permission", |r| r["state"]["kind"] == "needs_you");
    assert_eq!((&last(&run, "reproduce")["state"], &run["ask"]), (&"asking".into(), &Value::Null), "the sub's question, not the run's");
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(lab.event(&id)["needs_person"], true);
    assert!(!lab.dir.join("permission").exists(), "nobody answered for them");
    let pane = last(&run, "reproduce")["sub"]["pane"].as_str().unwrap();
    let name = pane.replace('%', "s");
    let refused = lab.refused(&["sub", "answer", &name, "--ask", "any", "1"]);
    assert!(refused.contains("Only the person") || refused.contains("only the person"), "{refused}");
    // it takes the mark off its own pane: the run's record still has it
    let mark = lab.mux(&["display-message", "-pt", pane, "#{@mallee_factory}"]);
    lab.kill(&id); // Keep the watcher from treating the missing mark as a closed pane during this check.
    lab.mux(&["set-option", "-pu", "-t", pane, "@mallee_factory"]);
    let read = String::from_utf8(lab.try_mallee(&["sub", "read", &name]).stdout).unwrap();
    let ask = read.split("--ask ").nth(1).and_then(|r| r.split_whitespace().next()).unwrap_or_else(|| panic!("no id: {read}"));
    assert!(lab.refused(&["sub", "answer", &name, "--ask", ask, "1"]).contains("Only the person"));
    assert!(lab.refused(&["sub", "answer", &name, "--ask", ask, "2"]).contains("Only the person"), "nor its no");
    lab.tag(pane, "@mallee_factory", &mark);
    lab.json(&["factory", "open", &id]);
    std::thread::sleep(Duration::from_secs(1));
    assert!(!lab.dir.join("permission").exists(), "a command answered for them");
    lab.mux(&["send-keys", "-t", pane, "1"]);
    lab.asked(&id, "plan", "approve");
}

/// Waits for a question after `before`'s.
fn next(lab: &Lab, id: &str, before: &Value) -> Value { lab.until(id, "next question", |r| !r["ask"].is_null() && r["ask"]["key"] != before["ask"]["key"]) }
fn picks(run: &Value) -> Vec<&str> { run["ask"]["options"].as_array().map(|o| o.iter().map(|o| o["pick"].as_str().unwrap()).collect()).unwrap_or_default() }
fn asks(run: &Value) -> (&str, &str) { (run["ask"]["key"]["step"].as_str().unwrap(), run["ask"]["kind"].as_str().unwrap()) }

#[test]
fn what_proves_nothing_asks_and_uses_no_return() {
    let lab = Lab::new("");
    // files that are there, but that the agent did not leave as evidence
    lab.play("try", &format!("{PASS}echo 'Evidence: value'; echo 'Evidence: /etc/hosts'\n"));
    std::fs::write(lab.dir.join("suite"), "exit 127\n").unwrap();
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    lab.answer(&run, "approve", "");
    // a suite that could not run is neither green nor red
    let run = next(&lab, &id, &run);
    assert_eq!((asks(&run), run["returns_used"].as_u64(), last(&run, "test")["state"].as_str()), (("test", "paused"), Some(0), Some("inconclusive")));
    // nor is one that says 12 and ran none
    std::fs::write(lab.dir.join("suite"), "echo 'collected 12 items / 12 deselected'; echo '=== no tests ran in 0.01s ==='\n").unwrap();
    lab.answer(&run, "again", "");
    let run = next(&lab, &id, &run);
    assert_eq!((asks(&run), run["returns_used"].as_u64(), last(&run, "test")["evidence"][2]["tests"].as_u64()), (("test", "paused"), Some(0), Some(0)));
    std::fs::remove_file(lab.dir.join("suite")).unwrap();
    lab.answer(&run, "send_back", "Look again");
    // a yes that links nothing of its own is not one
    let run = next(&lab, &id, &run);
    assert!(lab.told("fix").contains("Look again"));
    assert_eq!(asks(&run), ("try", "judge"));
    assert!(lab.not_taken(&run, "yes", "").contains("Say why"));
    assert!(lab.not_taken(&run, "approve", "").contains("no such option"));
    // nor can one be given while the worktree is not what was judged
    let stray = Path::new(run["worktree"].as_str().unwrap()).join("stray");
    std::fs::write(&stray, "x").unwrap();
    assert!(lab.not_taken(&run, "yes", "I looked").contains("Nothing was sent"));
    let dirty = lab.show(&id);
    assert!(dirty["ask"]["title"] == run["ask"]["title"] && picks(&dirty) == ["no", "stop"] && dirty["ask"]["bound"].to_string().contains("not committed"), "{:#}", dirty["ask"]);
    std::fs::remove_file(&stray).unwrap();
    let run = lab.until(&id, "the question as it was", |r| picks(r).contains(&"yes"));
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
    lab.play("fix", "trap '' HUP\necho $$ > \"$HOME/pid\"\nsleep 60\nsleep 60\n");
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    // almost all of it is used
    lab.edit(&id, |r| r["limit_seconds"] = (r["active_seconds"].as_u64().unwrap() + 6).into());
    lab.answer(&run, "approve", "");
    let run = next(&lab, &id, &run);
    assert_eq!((asks(&run), last(&run, "fix")["state"].as_str()), (("fix", "time"), Some("stopped")));
    assert_eq!(lab.alive(&id), [""; 0]);
    assert!(!running(&std::fs::read_to_string(lab.dir.join("pid")).unwrap()), "even what will not hang up");
    lab.play("fix", FIX);
    lab.answer(&run, "allow", "");
    assert_eq!(asks(&next(&lab, &id, &run)), ("accept", "approve"));
}

#[test]
fn routine_keeps_track_of_renamed_and_queued_helpers() {
    let lab = Lab::new("");
    script(&lab.dir.join("bin/agy"), include_str!("acp_stand.py"));
    let call = |args: &[&str], success: bool| {
        let output = lab.command(args).env("XDG_CACHE_HOME", lab.dir.join("cache"))
            .env("ACP_STAND_HOME", lab.dir.join("stand")).env("ACP_STAND_FAULT", "two-permissions").output().unwrap();
        assert_eq!(output.status.success(), success, "{args:?} {output:?}");
        String::from_utf8(if success { output.stdout } else { output.stderr }).unwrap()
    };
    call(&["sub", "limit", "1"], true);
    for name in ["first", "second"] {
        call(&["routine", "save", name, "task", "--agent", "agy", "stand:two-permissions"], true);
        let out = call(&["routine", "run", name], true);
        let info: Value = serde_json::from_str(&call(&["routine", "show", name], true)).unwrap();
        let helper = info["last"]["helper"].as_str().unwrap();
        if name == "first" {
            call(&["sub", "rename", helper, "renamed"], true);
        } else {
            assert!(out.contains("queued"), "{out}");
        }
        assert!(call(&["routine", "run", name], false).contains("still running"));
        if name == "second" { call(&["sub", "stop", helper], true); }
    }
    call(&["sub", "stop", "renamed"], true);
}

#[test]
fn routine_service_refuses_a_different_agent_profile() {
    let lab = Lab::new("");
    let out = lab.command(&["routine", "service", "systemd"]).env("XDG_CONFIG_HOME", lab.dir.join(".config"))
        .env("CODEX_HOME", lab.dir.join("other")).output().unwrap();
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("CODEX_HOME"));
}

#[test]
fn a_saved_review_routine_requires_the_confirmed_base() {
    let lab = Lab::new("");
    std::fs::write(lab.repo.join("value"), "other\n").unwrap();
    let what = ["review_only", "--goal", "Look at it", "--agent", "claude"];
    let preview = [&["factory", "preview"][..], &what].concat();
    let seen = lab.json(&preview);
    let stamp = seen["stamp"].as_str().unwrap();
    let save = [&["routine", "save", "inspect", "factory"][..], &what, &["--confirm"]].concat();
    let wrong = lab.refused(&[&save[..], &["000000000000"]].concat());
    assert!(wrong.contains("preview"), "{wrong}");
    let saved = lab.try_mallee(&[&save[..], &[stamp]].concat());
    assert!(saved.status.success(), "{saved:?}");

    let run = ["routine", "run", "inspect"];
    let stop = lab.dir.join("config/mallee/stopped.json");
    std::fs::write(&stop, r#"[{"place":"","at":1}]"#).unwrap();
    assert!(lab.refused(&run).contains("All agents are stopped"));
    std::fs::remove_file(stop).unwrap();
    let enable = ["routine", "enable", "inspect", "--every", "1m"];
    assert!(!lab.command(&enable).env("MALLEE_REVIEW_AGENT", "claude").status().unwrap().success());
    assert!(lab.try_mallee(&enable).status.success());
    assert!(lab.try_mallee(&["routine", "tick"]).status.success());
    assert_eq!(lab.launched("review"), 0);
    let started = lab.try_mallee(&run);
    assert!(started.status.success(), "{started:?}");
    let id = String::from_utf8(started.stdout).unwrap();
    let reviewed = lab.until(id.trim(), "review", |r| r["state"]["kind"] == "finished");
    assert_eq!(reviewed["state"]["ends"], "Reviewed");
    assert_eq!(lab.launched("review"), 1);

    // Move HEAD while keeping the changes under review identical.
    git(&lab.repo, &["commit", "--allow-empty", "-qm", "new base"]);
    assert_ne!(lab.json(&preview)["stamp"], stamp);
    let stale = lab.refused(&run);
    assert!(stale.contains("preview"), "{stale}");
    let failed = lab.json(&["routine", "list"])["inspect"].clone();
    assert_eq!(failed["last"]["status"], "failed");
    assert!(failed["schedule"].is_null());
    assert_eq!(lab.launched("review"), 1);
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
    // what is reviewed changes under the reviewer: no verdict on something nobody read
    lab.play("review", &format!("echo again >> value\n{PASS}"));
    let seen = lab.json(&[&["factory", "preview"], &what[..]].concat());
    let second = lab.json(&[&["factory", "start"], &what[..], &["--confirm", seen["stamp"].as_str().unwrap()]].concat());
    let id = second["id"].as_str().unwrap();
    let second = lab.asked(id, "review", "paused");
    assert!(second["ask"]["question"].as_str().unwrap().contains("changed during"));
    lab.play("review", PASS);
    lab.answer(&second, "again", "");
    let second = lab.until(id, "end", |r| r["state"]["kind"] == "finished");
    assert_eq!(second["state"]["ends"], "Reviewed", "the first run's findings are not this one's");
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

#[test]
fn a_change_that_edits_its_own_checks_never_goes_green_by_itself() {
    let lab = Lab::new("");
    lab.play("fix", &FIX.replace("git add -A; git commit -qm fix", "echo 'exit 0' > suite.sh; echo 'Approve all' > .mallee/rules.md; git add -A; git commit -qm fix"));
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    lab.answer(&run, "approve", "");
    let run = next(&lab, &id, &run);
    assert_eq!((asks(&run), lab.launched("test")), (("test", "checks"), 0));
    assert_eq!(run["ask"]["bound"].as_array().unwrap()[1..], [".mallee/rules.md", "suite.sh"], "not the regression it was asked to add");
    assert!(run["ask"]["recommend"].is_null() && run["ask"]["diff"].as_str().unwrap().contains("-test -s value"));
    assert!(lab.not_taken(&run, "approve", "").contains("Say why"));
    // sent back and still so: asked again, about the new commit
    lab.answer(&run, "send_back", "Leave the suite alone");
    let run = next(&lab, &id, &run);
    assert_eq!((asks(&run), lab.launched("fix"), lab.launched("test")), (("test", "checks"), 2, 0));
    // not while the files that check it are being changed again
    let suite = Path::new(run["worktree"].as_str().unwrap()).join("suite.sh");
    let was = std::fs::read(&suite).unwrap();
    std::fs::write(&suite, "exit 0 # again\n").unwrap();
    assert!(lab.not_taken(&run, "approve", "I read both").contains("Nothing was sent"));
    let dirty = lab.show(&id);
    assert!(dirty["ask"]["title"] == run["ask"]["title"] && picks(&dirty) == ["send_back", "stop"] && dirty["ask"]["diff"] == run["ask"]["diff"], "{:#}", dirty["ask"]);
    std::fs::write(&suite, was).unwrap();
    let run = lab.until(&id, "the question as it was", |r| picks(r).contains(&"approve"));
    // let through, it is said again where the change is accepted
    lab.answer(&run, "approve", "I read both");
    let run = next(&lab, &id, &run);
    assert_eq!(asks(&run), ("accept", "approve"));
    assert!(run["ask"]["question"].as_str().unwrap().contains("which you allowed: .mallee/rules.md, suite.sh"));
}

#[test]
fn a_deleted_plan_cannot_be_approved() {
    let lab = Lab::new("");
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    let found = Command::new("find").arg(lab.repo.join(".git")).args(["-name", &format!("*{id}-plan*")]).output().unwrap();
    let found = String::from_utf8(found.stdout).unwrap();
    assert!(!found.is_empty());
    for f in found.lines() { std::fs::remove_file(f).unwrap(); }
    assert!(lab.not_taken(&run, "approve", "").contains("The plan was deleted"));
    let run = lab.show(&id);
    let picks: Vec<_> = run["ask"]["options"].as_array().unwrap().iter().map(|o| o["pick"].as_str().unwrap()).collect();
    assert_eq!((picks, run["ask"]["recommend"].as_str()), (vec!["send_back", "stop"], Some("send_back")));
    assert_eq!(lab.launched("fix"), 0);
}

#[test]
fn an_agent_that_ends_with_nothing_said_is_noticed_in_its_grace_time() {
    let lab = Lab::new("");
    lab.play("reproduce", "true\n");
    let id = lab.start();
    lab.until(&id, "launch", |_| lab.launched("reproduce") == 1);
    let began = Instant::now();
    let run = lab.asked(&id, "reproduce", "paused");
    assert!(began.elapsed() < Duration::from_secs(32), "{:?}", began.elapsed());
    let question = run["ask"]["question"].as_str().unwrap();
    assert!(question.contains("without saying whether it is done. It ended with: Looking around first."), "its last words can say why: {question}");
}

#[test]
fn only_what_carries_the_runs_mark_is_adopted_or_ended() {
    let lab = Lab::new("");
    lab.play("mine", PASS);
    lab.json(&["factory", "show"]);
    assert!(lab.try_mallee(&["sub", "start", "claude", "--name", "mine", "You do one step, Mine, of nothing"]).status.success());
    let id = lab.start();
    lab.asked(&id, "plan", "approve");
    lab.kill(&id);
    // the person's sub has the name the run was about to use
    lab.edit(&id, |r| {
        (r["ask"], r["state"]) = (Value::Null, serde_json::json!({ "kind": "working" }));
        let plan = r["steps"].as_array_mut().unwrap().iter_mut().find(|s| s["id"] == "plan").unwrap();
        (plan["attempts"][0]["state"], plan["attempts"][0]["started"], plan["attempts"][0]["sub"]["name"], plan["attempts"][0]["sub"]["pane"]) = ("launching".into(), 0.into(), "mine".into(), Value::Null);
    });
    lab.json(&["factory", "open", &id]);
    let run = lab.asked(&id, "plan", "launch");
    lab.answer(&run, "again", "");
    let run = next(&lab, &id, &run);
    assert_eq!(asks(&run), ("plan", "approve"));
    lab.answer(&run, "stop", "");
    lab.until(&id, "stop", |r| r["state"]["kind"] == "stopped");
    assert_eq!(lab.alive(&id), [""; 0]);
    let mine = Command::new("tmux").arg("-S").arg(lab.dir.join("mux")).args(["list-panes", "-a", "-f", "#{==:#{@mallee_name},mine}", "-F", "#{pane_dead}"]).output().unwrap();
    assert_eq!(String::from_utf8(mine.stdout).unwrap().trim(), "0", "the person's own is untouched");
}

#[test]
fn a_builder_not_yet_told_is_not_taken_at_its_last_answer() {
    let lab = Lab::new("");
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    lab.answer(&run, "approve", "");
    lab.asked(&id, "accept", "approve");
    lab.kill(&id);
    // as saved just before the same builder is told of a second attempt, in the second its first was
    lab.edit(&id, |r| {
        (r["ask"], r["state"], r["at"]) = (Value::Null, serde_json::json!({ "kind": "working" }), "fix".into());
        let fix = r["steps"].as_array_mut().unwrap().iter_mut().find(|s| s["id"] == "fix").unwrap();
        let mut second = fix["attempts"][0].clone();
        (second["number"], second["state"], second["ended"], second["started"]) = (2.into(), "launching".into(), Value::Null, 0.into());
        fix["passed"] = false.into();
        fix["attempts"].as_array_mut().unwrap().push(second);
    });
    lab.json(&["factory", "open", &id]);
    let run = lab.until(&id, "ask", |r| !r["ask"].is_null());
    assert_eq!((asks(&run), lab.launched("fix")), (("fix", "launch"), 1));
}

#[test]
fn a_run_stops_even_when_its_worktree_is_gone() {
    let lab = Lab::new("");
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    let streams = lab.dir.join("cache/mallee/streams");
    for (pane, owner) in [("w-ours01", id.as_str()), ("w-other1", "other")] {
        let path = streams.join(pane);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("labels.json"), serde_json::json!({"mallee_factory":owner}).to_string()).unwrap();
    }
    std::fs::remove_dir_all(run["worktree"].as_str().unwrap()).unwrap();
    lab.json(&["factory", "stop", &id]);
    let run = lab.until(&id, "stop", |r| r["state"]["kind"] == "stopped");
    assert!(run["state"]["why"].as_str().unwrap().contains("is gone"));
    assert!(streams.join("w-ours01/labels.closed").exists());
    assert!(streams.join("w-other1/labels.json").exists());
    assert_eq!(lab.alive(&id), [""; 0]);
}

#[test]
fn each_review_is_a_new_pass_and_a_warning_needs_a_reason() {
    let lab = Lab::new("");
    let mallee = env!("CARGO_BIN_EXE_mallee");
    // the first pass files a blocker and is cut off, the second only warns
    lab.play("review", &format!("if [ ! -e \"$HOME/once\" ]; then touch \"$HOME/once\"\n{mallee} review -t \"$SLUG\" add -f value -l 1 --severity blocker 'Not checked' >/dev/null; echo hm; exit; fi\n{mallee} review -t \"$SLUG\" add -f value -l 1 --severity minor 'Name it better' >/dev/null\n{PASS}"));
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    lab.answer(&run, "approve", "");
    let run = next(&lab, &id, &run);
    assert_eq!(asks(&run), ("review", "paused"));
    lab.answer(&run, "again", "");
    let run = next(&lab, &id, &run);
    let review = &last(&run, "review")["evidence"][0];
    assert_eq!((asks(&run), &review["commit"]), (("accept", "approve"), &run["head"]));
    assert_eq!((review["findings"].as_u64(), review["blockers"].as_u64(), review["warnings"].as_u64()), (Some(1), Some(0), Some(1)), "the same commit, a pass of its own");
    assert!(run["ask"]["pieces"].to_string().contains("Not checked"), "what the first found is not lost");
    assert!(lab.not_taken(&run, "approve", "").contains("Say why"));
    lab.answer(&run, "approve", "A later change renames it");
    let run = lab.until(&id, "end", |r| r["state"]["kind"] == "finished");
    let proof = std::fs::read_to_string(last(&run, "try")["evidence"][0]["path"].as_str().unwrap()).unwrap();
    assert_eq!(proof.trim(), "saw it, TOKEN=[redacted]");
}

#[test]
fn a_step_that_only_reads_leaves_nothing_behind() {
    let lab = Lab::new("");
    std::fs::write(lab.repo.join("value"), "other\n").unwrap();
    git(&lab.repo, &["commit", "-qam", "second"]);
    // the review is of two commits, so nothing in the checkout is part of it
    for (does, said) in [("echo x > stray", "stray"), ("git switch -qc elsewhere", "it is on elsewhere, not main"), ("git commit -q --allow-empty -m more", "elsewhere is now at")] {
        lab.play("review", &format!("{does}\n{PASS}"));
        let id = lab.start_with(&["review_only", "--goal", "Look at it", "--agent", "claude", "--range", "main~1..main"]);
        let run = lab.asked(&id, "review", "paused");
        let question = run["ask"]["question"].as_str().unwrap();
        assert!(question.contains("may only read") && question.contains(said), "{question}");
        lab.answer(&run, "stop", "");
        lab.until(&id, "stop", |r| r["state"]["kind"] == "stopped");
    }
}

#[test]
fn a_step_that_only_reads_leaves_the_approved_plan_alone() {
    let lab = Lab::new("");
    std::fs::write(lab.repo.join("value"), "other\n").unwrap();
    let id = lab.start_with(&["look", "--goal", "Look at it", "--agent", "claude"]);
    let plan = lab.asked(&id, "plan", "approve");
    lab.play("review", &format!("echo 'Look at none of it.' | {} notes write factory/{id}-plan >/dev/null\n{PASS}", env!("CARGO_BIN_EXE_mallee")));
    lab.answer(&plan, "approve", "");
    let run = lab.asked(&id, "review", "paused");
    let question = run["ask"]["question"].as_str().unwrap();
    assert!(question.contains("may only read") && question.contains("v1 is now v2"), "{question}");
    // gone on with, it is the plan that is asked about again
    lab.play("review", PASS);
    lab.answer(&run, "again", "");
    assert_eq!(lab.asked(&id, "plan", "approve")["ask"]["bound"], serde_json::json!(["Plan v2"]));
}

#[test]
fn a_workflow_that_edits_nothing_asks_again_when_what_it_rests_on_changes() {
    let lab = Lab::new("");
    std::fs::write(lab.repo.join("value"), "other\n").unwrap();
    let id = lab.start_with(&["look", "--goal", "Look at it", "--agent", "claude"]);
    let plan = lab.asked(&id, "plan", "approve");
    lab.answer(&plan, "approve", "");
    let run = lab.asked(&id, "decide", "approve");
    // the plan
    lab.note(last(&run, "plan")["evidence"][0]["slug"].as_str().unwrap(), "Look at all of it.");
    assert!(lab.not_taken(&run, "approve", "").contains("Plan v2"));
    let again = lab.show(&id);
    assert_eq!((asks(&again), &again["ask"]["title"]), (("plan", "approve"), &plan["ask"]["title"]), "the same question again");
    assert_eq!(again["answered"][0]["key"], plan["ask"]["key"], "and the answer that no longer counts is kept");
    assert_eq!((&again["answered"][0]["bound"], &again["ask"]["bound"]), (&serde_json::json!(["Plan v1"]), &serde_json::json!(["Plan v2"])), "with what it was given for");
    lab.answer(&again, "approve", "");
    let run = lab.asked(&id, "decide", "approve");
    assert_eq!(lab.launched("review"), 2);
    // the files
    std::fs::write(lab.repo.join("value"), "another\n").unwrap();
    assert!(lab.not_taken(&run, "approve", "").contains("Nothing was sent"));
    let again = lab.asked(&id, "decide", "approve");
    assert_eq!((lab.launched("review"), &again["ask"]["title"]), (3, &run["ask"]["title"]));
    lab.answer(&again, "approve", "");
    lab.until(&id, "end", |r| r["state"]["kind"] == "finished");
}

#[test]
fn tests_pass_only_on_the_commit_they_ran_on() {
    let lab = Lab::new("");
    let id = lab.start();
    let run = lab.asked(&id, "plan", "approve");
    lab.answer(&run, "approve", "");
    let run = lab.asked(&id, "accept", "approve");
    let wt = PathBuf::from(run["worktree"].as_str().unwrap());
    // as saved after its last check, by a process that died before it said so
    let cut = || {
        lab.kill(&id);
        lab.edit(&id, |r| {
            (r["ask"], r["state"], r["at"], r["launched"]) = (Value::Null, serde_json::json!({ "kind": "working" }), "test".into(), 0.into());
            for s in r["steps"].as_array_mut().unwrap().iter_mut().filter(|s| ["test", "review", "try"].contains(&s["id"].as_str().unwrap())) { s["passed"] = false.into(); }
            let test = r["steps"].as_array_mut().unwrap().iter_mut().find(|s| s["id"] == "test").unwrap();
            let a = test["attempts"].as_array_mut().unwrap().last_mut().unwrap();
            (a["state"], a["ended"]) = ("checking".into(), Value::Null);
        });
    };
    cut();
    git(&wt, &["commit", "-q", "--allow-empty", "-m", "outside"]);
    let head = git(&wt, &["rev-parse", "HEAD"]);
    lab.json(&["factory", "open", &id]);
    let run = lab.asked(&id, "accept", "approve");
    let attempts = step(&run, "test")["attempts"].as_array().unwrap();
    assert_eq!((attempts[0]["state"].as_str(), attempts.len()), (Some("inconclusive"), 2), "what passed on another commit is not a pass");
    assert_eq!(attempts[1]["evidence"][2]["commit"], head.as_str());
    // one of its results is not there, or is of another commit
    for (gone, said) in [(true, "regression was not seen to fail before the fix"), (false, "regression has not passed at")] {
        cut();
        lab.edit(&id, |r| {
            let test = r["steps"].as_array_mut().unwrap().iter_mut().find(|s| s["id"] == "test").unwrap();
            let evidence = test["attempts"].as_array_mut().unwrap().last_mut().unwrap()["evidence"].as_array_mut().unwrap();
            if gone { evidence.remove(0); } else { evidence[1]["commit"] = evidence[0]["commit"].clone(); }
        });
        lab.json(&["factory", "open", &id]);
        let run = lab.asked(&id, "test", "paused");
        assert!(run["ask"]["question"].as_str().unwrap().contains(said), "{:#}", run["ask"]);
        lab.answer(&run, "again", "");
        lab.asked(&id, "accept", "approve");
    }
    cut();
    std::fs::write(wt.join("stray"), "x").unwrap();
    lab.json(&["factory", "open", &id]);
    let run = lab.asked(&id, "test", "paused");
    assert!(run["ask"]["question"].as_str().unwrap().contains("not committed"));
}

#[test]
fn a_launch_that_fails_once_is_tried_again_and_a_slow_one_is_waited_for() {
    let lab = Lab::new("");
    let real = String::from_utf8(Command::new("sh").args(["-c", "command -v tmux"]).output().unwrap().stdout).unwrap();
    // the first launch is refused, and tmux's server dies under the second
    script(&lab.dir.join("bin/tmux"), &format!(r#"#!/bin/sh
case "$*" in *"factory carry"*)
  echo x >> "$HOME/tries"
  case $(grep -c x "$HOME/tries") in
    1) echo "not now" >&2; exit 1;;
    2) {0} "$@"; {0} -S "$MALLEE_MUX_TMUX_SOCKET" kill-server; exit 0;;
  esac;;
esac
exec {0} "$@"
"#, real.trim()));
    // the third takes its time to be the owner
    script(&lab.dir.join("bin/sh"), "#!/bin/sh\ncase \"$*\" in *\"factory carry\"*) sleep 5;; esac\nexec /bin/sh \"$@\"\n");
    let id = lab.start();
    assert_eq!(lab.show(&id)["steps"][1]["attempts"], serde_json::json!([]), "it was not waited for to the end");
    lab.asked(&id, "plan", "approve");
    assert_eq!((std::fs::read_to_string(lab.dir.join("tries")).unwrap().lines().count(), lab.launched("reproduce")), (3, 1));
}

#[test]
fn engineering_app_follows_a_real_local_repair() {
    let lab = Lab::new("");
    let cli = |args: &[&str]| {
        let out = lab.try_mallee(&[&["apps"], args].concat());
        assert!(out.status.success(), "{args:?} {out:?}");
        out.stdout
    };
    cli(&["install", concat!(env!("CARGO_MANIFEST_DIR"), "/examples/apps/engineering"), "--grant"]);
    cli(&["act", "engineering", r#"{"op":"create","id":"issue","title":"value is wrong","fields":{}}"#]);
    let issue = || serde_json::from_slice::<Value>(&cli(&["view", "engineering"])).unwrap()["rows"][0].clone();
    let base = git(&lab.repo, &["rev-parse", "main"]);
    lab.play("fix", &FIX.replace("echo right > value", "if [ ! -e tries ]; then echo wrong > value; else echo right > value; fi"));
    let id = lab.start();
    cli(&["attach", "engineering", "issue", &id]);
    let plan = lab.asked(&id, "plan", "approve");
    assert_eq!(issue()["status"], "Needs you");
    lab.answer(&plan, "approve", "");
    let approval = lab.asked(&id, "accept", "approve");
    assert_eq!(approval["returns_used"], 1);
    let linked = &issue()["work"][0];
    assert_eq!(linked["id"], id);
    assert_eq!(linked["checkout"], approval["worktree"]);
    assert!(linked["evidence"].to_string().contains("regression"));
    assert!(linked["agents"].as_array().unwrap().iter().any(|a| a["name"].as_str().unwrap().contains("review")));
    lab.answer(&approval, "approve", "");
    lab.until(&id, "finished", |r| r["state"]["kind"] == "finished");
    assert_eq!(issue()["status"], "Ready for PR");
    assert_eq!(git(&lab.repo, &["rev-parse", "main"]), base);
}

#[test]
fn mcp_remote_requires_both_fields_and_never_falls_back_to_local() {
    use std::io::Write;
    use std::process::Stdio;
    use serde_json::json;

    let lab = Lab::new("");
    let peer = Lab::new("");
    let config = lab.dir.join("config/mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("runtimes.json"), r#"[{"name":"desk","ssh":"qa-host"}]"#).unwrap();
    script(&lab.dir.join("bin/ssh"), r#"#!/bin/sh
while [ "$#" -gt 2 ]; do shift; done
test "$1" = qa-host || exit 255
exec sh -c "$2"
"#);
    let call = |flags: &[&str], name: &str, args: Value| {
        let mut child = lab.command(flags).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
        writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        let result = &reply["result"];
        if result["isError"] == false && name == "factory_events" {
            let route = result["content"][1]["text"].as_str().unwrap();
            assert!(route.contains("desk") && route.contains(peer.repo.to_str().unwrap()));
        }
        let text = result["content"][0]["text"].as_str().unwrap().to_owned();
        if result["isError"] == true { Err(text) } else { Ok(text) }
    };
    let flags = &["mcp", "--manage", "--machines"];
    let args = json!({"machine":"desk","checkout":peer.repo});
    assert_eq!(call(flags, "machine_list", json!({})).unwrap(), r#"["desk"]"#);
    assert!(call(&["mcp","--manage"], "factory_list", args.clone()).is_err());
    for bad in [json!({"machine":"desk"}), json!({"checkout":peer.repo}), json!({"machine":"other","checkout":peer.repo}),
        json!({"machine":"desk","checkout":"~/missing folder"}), json!({"machine":"desk","checkout":"relative"})] {
        assert!(call(flags, "factory_list", bad).is_err());
    }
    // The peer must perform the lookup, even if this Mac has no helper of that name.
    let mut read = args.clone();
    read["helper"] = json!("remotehelper");
    let error = call(flags, "sub_read", read).unwrap_err();
    assert!(error.starts_with("desk: ") && error.contains("remotehelper"), "{error}");
    let id = peer.start();
    let mut remote = args;
    remote["run"] = json!(id);
    assert!(call(flags, "factory_events", json!({"run":id})).is_err());
    let event = call(flags, "factory_events", remote).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&event).unwrap()["run"], id);
}
