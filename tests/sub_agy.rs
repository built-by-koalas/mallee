//! Which conversation each agy sub is in, and that its reply is told once: agy is a stand-in (bash under
//! its name) that holds a conversation's presence lock open, as agy does, each in a pane of a private tmux.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use serde_json::{Value, json};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const AGY: &str = r#"
base="$HOME/.gemini/antigravity-cli"
printf '> hi\n  on its screen\n────────────\n>\n────────────\n? for shortcuts\n'
if [ -n "$2" ]; then "$HOME/bin/agy" "$0" "$2" & fi
while :; do
  id=$(cat "$HOME/holds.$1" 2>/dev/null)
  if [ "$id" != "$held" ]; then exec 8<"$base/presence/$id.lock"; held=$id; fi
  sleep .1
done
"#;

struct Lab { home: PathBuf, folder: PathBuf, _temp: tempfile::TempDir }

impl Drop for Lab {
    fn drop(&mut self) { let _ = self.command("tmux").arg("-S").arg(self.home.join("mux")).arg("kill-server").output(); }
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() }

fn soon(what: &str, mut ok: impl FnMut() -> bool) {
    for _ in 0..50 {
        if ok() { return; }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("{what}");
}

impl Lab {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        // reached through a link, as a home or its dotfiles can be; the files it holds are said by their real paths
        let real = temp.path().canonicalize().unwrap().join("real");
        std::fs::create_dir(&real).unwrap();
        let home = real.with_file_name("home");
        symlink(&real, &home).unwrap();
        let folder = real.join("repo");
        for d in [&folder, &home.join("bin"), &home.join(".gemini/antigravity-cli/presence")] { std::fs::create_dir_all(d).unwrap(); }
        let bash = String::from_utf8(Command::new("sh").args(["-c", "command -v bash"]).output().unwrap().stdout).unwrap();
        symlink(bash.trim(), home.join("bin/agy")).unwrap();
        std::fs::write(home.join("agy.sh"), AGY).unwrap();
        let lab = Self { home, folder, _temp: temp };
        assert!(lab.command("git").args(["init", "-q"]).status().unwrap().success());
        lab
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut c = Command::new(program);
        c.current_dir(&self.folder).env("HOME", &self.home).env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("XDG_CACHE_HOME", self.home.join(".cache")).env("SHELL", "/bin/sh").env("TMUX_TMPDIR", &self.home)
            .env("MALLEE_MUX_TMUX_SOCKET", self.home.join("mux")).env_remove("TMUX").env_remove("TMUX_PANE");
        c
    }

    fn tmux(&self, args: &[&str]) -> String {
        let out = self.command("tmux").args(["-f", "/dev/null", "-S"]).arg(self.home.join("mux")).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().into()
    }

    fn mallee(&self, args: &[&str]) -> String {
        let out = self.command(env!("CARGO_BIN_EXE_mallee")).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// An agy sub in a pane of its own, given its task a while ago; `starts`: another agy it starts itself.
    fn sub(&self, name: &str, starts: &str) -> String {
        let run = format!("exec {0}/bin/agy {0}/agy.sh {name} {starts}", self.home.display());
        let new: &[&str] = if self.home.join("mux").exists() { &["new-window", "-d"] } else { &["new-session", "-d", "-s", "lab"] };
        let at = self.folder.to_str().unwrap();
        let pane = self.tmux(&[new, &["-P", "-F", "#{pane_id}", "-c", at, &run]].concat());
        let since = (now() - 20).to_string();
        for (k, v) in [("agent", "agy"), ("parent", "%99"), ("name", name), ("task", "look"), ("since", &since), ("sent", &since)] { self.tag(&pane, k, v); }
        pane
    }

    fn tag(&self, pane: &str, k: &str, v: &str) { self.tmux(&["set-option", "-p", "-t", pane, &format!("@mallee_{k}"), v]); }

    /// A turn of a conversation had in the folder, as agy writes both down.
    fn turn(&self, id: &str, said: &str) {
        let base = self.home.join(".gemini/antigravity-cli");
        let logs = base.join("brain").join(id).join(".system_generated/logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(base.join("presence").join(format!("{id}.lock")), "").unwrap();
        let at = String::from_utf8(Command::new("date").args(["-u", "+%Y-%m-%dT%H:%M:%SZ"]).output().unwrap().stdout).unwrap();
        let line = |path: &Path, v: Value| writeln!(std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap(), "{v}").unwrap();
        line(&logs.join("transcript_full.jsonl"), json!({"type": "USER_INPUT", "source": "USER_EXPLICIT", "content": "look", "created_at": at.trim()}));
        line(&logs.join("transcript_full.jsonl"), json!({"type": "PLANNER_RESPONSE", "content": said, "created_at": at.trim()}));
        line(&base.join("history.jsonl"), json!({"workspace": self.folder, "conversationId": id}));
    }

    fn holds(&self, name: &str, id: &str) { std::fs::write(self.home.join(format!("holds.{name}")), id).unwrap(); }

    fn session(&self, name: &str) -> String {
        let subs: Value = serde_json::from_str(&self.mallee(&["sub", "list", "--all", "--json"])).unwrap();
        subs.as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["session"].as_str().unwrap().into()
    }
}

#[test]
fn each_agy_in_a_folder_has_its_own_conversation_and_no_others() {
    let lab = Lab::new();
    lab.sub("one", "");
    let two = lab.sub("two", "");
    lab.turn("aaaa", "words of one");
    lab.holds("one", "aaaa");
    soon("one's is its own", || lab.session("one") == "aaaa");
    // two has said nothing yet: one's, begun since two started, is not its
    assert_eq!(lab.session("two"), "");
    assert!(!lab.mallee(&["sub", "read", "two"]).contains("words of"));
    // its own, opened later; one's stays though two's is the newer
    lab.turn("bbbb", "words of two");
    lab.holds("two", "bbbb");
    soon("two's is its own", || lab.session("two") == "bbbb");
    assert_eq!(lab.session("one"), "aaaa");
    assert!(lab.mallee(&["sub", "read", "one"]).contains("words of one"));
    assert!(lab.mallee(&["sub", "read", "two"]).contains("words of two"));
    // two ends and is started again: nobody's until it opens one, then the one it went on with
    lab.tmux(&["kill-pane", "-t", &two]);
    std::fs::remove_file(lab.home.join("holds.two")).unwrap();
    lab.sub("two", "");
    assert_eq!(lab.session("two"), "");
    assert!(!lab.mallee(&["sub", "read", "two"]).contains("words of"));
    lab.holds("two", "bbbb");
    soon("the one it went on with", || lab.session("two") == "bbbb");
}

#[test]
fn an_agy_another_started_is_not_taken_for_it() {
    let lab = Lab::new();
    lab.turn("cccc", "words of the reviewer");
    lab.holds("reviewer", "cccc");
    let pane = lab.sub("lead", "reviewer");
    let pid = lab.tmux(&["display-message", "-p", "-t", &pane, "#{pane_pid}"]);
    // the reviewer runs under the lead and holds its conversation
    let mut of = String::new();
    soon("the reviewer is up", || {
        let ps = String::from_utf8(Command::new("ps").args(["-A", "-o", "pid=,ppid=,args="]).output().unwrap().stdout).unwrap();
        of = ps.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).find(|f| f.get(1) == Some(&pid.as_str()) && f.last() == Some(&"reviewer")).map_or(String::new(), |f| f[0].into());
        !of.is_empty() && lab.command(env!("CARGO_BIN_EXE_mallee")).args(["thread", "of", &of, "agy"]).output().unwrap().status.success()
    });
    assert_eq!(lab.session("lead"), "");
    assert!(!lab.mallee(&["sub", "read", "lead"]).contains("words of"));
    assert!(!lab.command(env!("CARGO_BIN_EXE_mallee")).args(["thread", "of", &pid, "agy"]).output().unwrap().status.success());
    lab.turn("dddd", "words of the lead");
    lab.turn("cccc", "more words of the reviewer");
    lab.holds("lead", "dddd");
    soon("its own", || lab.session("lead") == "dddd");
    assert!(lab.mallee(&["sub", "read", "lead"]).contains("words of the lead"));
}

#[test]
fn short_wait_keeps_the_full_reply_available() {
    let lab = Lab::new();
    lab.sub("one", "");
    let said = format!("Partial result\n{}Blocked on approval\nA\nB\nC\nD", "detail\n".repeat(100));
    lab.turn("aaaa", &said);
    lab.holds("one", "aaaa");
    soon("its own", || lab.session("one") == "aaaa");
    assert!(lab.command("git").args(["-c", "user.name=Other", "-c", "user.email=other@example.org",
        "commit", "--allow-empty", "-m", "Unrelated"]).status().unwrap().success());
    let brief = lab.mallee(&["sub", "wait", "one", "--timeout", "10"]);
    assert!(brief.contains("Partial result\nBlocked on approval\nA\nB\nC\nD\nFull reply: mallee sub read one"), "{brief}");
    assert!(!brief.contains("detail") && !brief.contains("Commits:"), "{brief}");
    assert!(lab.mallee(&["sub", "read", "one"]).contains(&said));
}

#[test]
fn a_reply_is_told_once() {
    let lab = Lab::new();
    let pane = lab.sub("one", "");
    lab.turn("aaaa", "first words");
    lab.holds("one", "aaaa");
    soon("its own", || lab.session("one") == "aaaa");
    let wait_for = |seconds: &str| lab.mallee(&["sub", "wait", "one", "--timeout", seconds]);
    let wait = || wait_for("8");
    assert!(wait().contains("one agy replied:\nfirst words"));
    // told more, and still at rest with nothing new said: the words told before are not its answer
    lab.tag(&pane, "sent", &(now() - 16).to_string());
    let said = wait();
    assert!(!said.contains("first words") && said.contains("still"), "{said}");
    // no answer comes (an error only its screen shows): said so, not waited for without end
    for _ in 0..2 {
        let said = wait_for("40");
        assert!(!said.contains("first words") && said.contains("no words of its reply found"), "{said}");
    }
    lab.turn("aaaa", "second words");
    assert!(wait().contains("one agy replied:\nsecond words"));
}

// Draws its box anew all the time, as agy does. A key is written down and takes the box away; with `again` there the same
// box comes back at once.
const ASKING: &str = r#"
base="$HOME/.gemini/antigravity-cli"
exec 3<&0; stty -icanon -icrnl -echo
while :; do
  dd bs=1 count=1 <&3 >> "$HOME/keys" 2>/dev/null
  mv "$HOME/box" "$HOME/was"; sleep .1
  if [ -e "$HOME/again" ]; then mv "$HOME/was" "$HOME/box"; fi
done &
while :; do
  if [ -e "$base/presence/aaaa.lock" ] && [ -z "$held" ]; then exec 8<"$base/presence/aaaa.lock"; held=1; fi
  shown=$(cat "$HOME/box" 2>/dev/null || printf '────────────\n>\n────────────\n? for shortcuts          auto · Gemini Neon · high')
  printf '\033[2J\033[H%s\n' "$shown"
  sleep .3
done
"#;

#[test]
fn what_agy_asks_is_answered_by_the_id_it_was_read_with_and_once() {
    let lab = Lab::new();
    std::fs::write(lab.home.join("asking.sh"), ASKING).unwrap();
    let trust = "Accessing workspace:\n/tmp/k/r\nDo you trust the contents of this project?\nAntigravity CLI requires permission to read, edit, and execute files here.\n> Yes, I trust this folder\n  No, exit\n  ↑/↓ Navigate · enter Confirm\n                    auto · Gemini 4 Neon · low\n";
    let file = "────────────\nRead: /tmp/k/r/.git\nAllow access to this file?\n\n> 1. Yes, allow access\n  2. No, deny access\n\n  ↑/↓ Navigate\nesc to cancel          auto · Gemini Neon · high\n";
    let asks = |text: &str| std::fs::write(lab.home.join("box"), text).unwrap();
    let again = |on: bool| if on { std::fs::write(lab.home.join("again"), "").unwrap() } else { std::fs::remove_file(lab.home.join("again")).unwrap() };
    let keys = || std::fs::read_to_string(lab.home.join("keys")).unwrap_or_default();
    asks(trust);
    let run = format!("exec {0}/bin/agy {0}/asking.sh", lab.home.display());
    let pane = lab.tmux(&["new-session", "-d", "-s", "lab", "-x", "120", "-y", "30", "-P", "-F", "#{pane_id}", "-c", lab.folder.to_str().unwrap(), &run]);
    // its first task is still held for it
    for (k, v) in [("agent", "agy"), ("parent", "%99"), ("name", "one"), ("task", "look"), ("pending", "look around")] { lab.tag(&pane, k, v); }
    let shows = |words: &str| soon(words, || lab.tmux(&["capture-pane", "-p", "-t", &pane]).contains(words));
    let id = || lab.mallee(&["sub", "read", "one"]).split_once("--ask ").map(|(_, rest)| rest.split(' ').next().unwrap().to_string());
    let choose = |id: &str, n: &str| {
        let out = lab.command(env!("CARGO_BIN_EXE_mallee")).args(["sub", "answer", "one", "--ask", id, n]).output().unwrap();
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    };
    let answer = |id: &str| choose(id, "1");
    let redrawn = || std::thread::sleep(Duration::from_millis(1000));
    // no id, or another after each redraw where tmux counts them
    let changes = || { let first = id(); redrawn(); first.is_none() || first != id() };

    // the folder, before its first task: one id however often it is drawn, and used up by one answer
    shows("Do you trust");
    let first = id().expect("an id before its task");
    redrawn();
    assert_eq!(id().as_ref(), Some(&first));
    again(true);
    let (_, said) = answer(&first);
    assert_eq!(keys(), "\r", "{said}");
    shows("Do you trust");
    redrawn();
    let (ok, said) = answer(&first);
    assert!(!ok && keys() == "\r", "the same words again, answered unseen: {said}");
    assert!(id().is_none(), "asked again, it is answered in its terminal");
    again(false);
    // once it was told something, a question that looks so is as any other
    lab.tmux(&["set-option", "-pu", "-t", &pane, "@mallee_answered"]);
    lab.tag(&pane, "sent", "1");
    assert!(changes());
    lab.tmux(&["set-option", "-pu", "-t", &pane, "@mallee_pending"]);

    // about a call: by its place in the transcript, once it is written there
    asks(file);
    shows("Allow access");
    assert!(changes(), "no call is known yet");
    lab.turn("aaaa", "Looking.");
    // the id is of its conversation too: the read that first finds that one notes it after it said the id
    soon("its conversation is noted", || { id(); lab.tmux(&["display-message", "-p", "-t", &pane, "#{@mallee_conv}"]) == "aaaa" });
    let log = lab.home.join(".gemini/antigravity-cli/brain/aaaa/.system_generated/logs/transcript_full.jsonl");
    let writes = |v: Value| writeln!(std::fs::OpenOptions::new().append(true).open(&log).unwrap(), "{v}").unwrap();
    let calls = |step: u64, name: &str| writes(json!({"type": "PLANNER_RESPONSE", "source": "MODEL", "step_index": step, "tool_calls": [{"name": name, "args": {"AbsolutePath": "/tmp/k/r/.git"}}]}));
    // agy's own command runs, and a subagent of its asks: not about that call
    writes(json!({"type": "PLANNER_RESPONSE", "source": "MODEL", "step_index": 2, "tool_calls": [{"name": "run_command", "args": {"CommandLine": "cargo test", "Cwd": "/tmp/k/r"}}]}));
    assert!(changes(), "a subagent's question under the call agy waits on");
    writes(json!({"type": "RUN_COMMAND", "source": "MODEL", "step_index": 3, "content": "ok"}));
    calls(4, "view_file");
    // (a look can meet the box half drawn)
    let known = |what: &str| { let mut found = None; soon(what, || { found = id(); found.is_some() }); found.unwrap() };
    let first = known("the call it waits on");
    redrawn();
    assert_eq!(known("it still"), first);
    // the same call asks in the same words once more, at once: one key, and none for the second
    again(true);
    let (ok, said) = answer(&first);
    // (the box gone between the two, for a moment longer on a busy machine: then the first is known to be answered)
    assert!((ok || said.contains("Look before you answer")) && keys() == "\r\r", "{said}");
    shows("Allow access");
    assert!(!answer(&first).0 && id().is_none() && keys() == "\r\r");
    again(false);
    // another call for the same file: another question
    writes(json!({"type": "VIEW_FILE", "source": "MODEL", "step_index": 5, "content": "x"}));
    calls(6, "view_file");
    let second = known("an id for the next call");
    assert!(second != first && !answer(&first).0 && keys() == "\r\r");
    // a number that answers by itself gets no Enter after it
    let (ok, said) = choose(&second, "2");
    assert!(ok && keys() == "\r\r2", "{said}");
    // nor while the one call that sent it waits
    writes(json!({"type": "VIEW_FILE", "source": "MODEL", "step_index": 7, "content": "x"}));
    calls(8, "invoke_subagent");
    asks(file);
    shows("Allow access");
    assert!(changes());
}
