//! Which conversation each agy sub is in, and that its reply is told once: agy is a stand-in (bash under
//! its name) that holds a conversation's presence lock open, as agy does, each in a pane of a private tmux.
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
