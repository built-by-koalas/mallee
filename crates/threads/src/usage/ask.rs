//! "Ask all": agy, grok and opencode tell the limits of their plan only to a program of their own, which then asks its maker
//! with the person's sign-in. So this runs when the person presses the key for it, and never by itself.

use super::asked::{Failed, Says, keep_asked, keep_says};
use super::count::{folder, kept};
use super::printed::grok_says;
use super::{Limit, printed};
use crate::Value;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// Those that are asked.
pub const ASKED: [&str; 3] = ["agy", "grok", "opencode"];
const WITHIN: Duration = Duration::from_secs(30);
/// More than any of them prints: the rest isn't read.
const MOST: u64 = 4 << 20;

static ASKING: AtomicBool = AtomicBool::new(false);

/// Whether they are being asked now, by this process.
pub fn asking() -> bool { ASKING.load(SeqCst) }

/// Asks each of them once, all at the same time, and keeps what they answer; back when the last one has, half a minute at most.
/// Pressed again meanwhile it does nothing: false.
pub fn ask_all() -> bool { begin().is_some_and(|b| b.ask()) }

/// The same for one who doesn't wait: `asking` is so from here on, until the last has answered.
pub fn ask_all_aside() { if let Some(b) = begin() { std::thread::spawn(move || b.ask()); } }

struct Begun;
impl Drop for Begun { fn drop(&mut self) { ASKING.store(false, SeqCst); } }
fn begin() -> Option<Begun> { (!ASKING.swap(true, SeqCst)).then(|| Begun) }

impl Begun {
    fn ask(self) -> bool {
        // in an empty folder of mallee's own: what a project sets up for its agents has no part in this
        let dir = kept().join("ask");
        if folder(&dir).is_err() { return false; }
        std::thread::scope(|s| {
            for agent in ASKED {
                let dir = &dir;
                s.spawn(move || {
                    // (can't be kept: the page goes on saying what it did)
                    let _ = if agent == "grok" {
                        match ask_grok(Path::new(agent), dir, WITHIN) { Ok(says) => keep_says(&kept(), agent, says, super::now()), Err(why) => keep_asked(agent, Err(why), None) }
                    } else {
                        let (limits, sizes) = ask(agent, Path::new(agent), dir, WITHIN);
                        keep_asked(agent, limits.as_deref().map_err(|f| *f), sizes.as_deref())
                    };
                });
            }
        });
        true
    }
}

type Told = (Result<Vec<Limit>, Failed>, Option<Vec<(String, u64)>>);

/// What one of them tells. `program`: itself, or a test's stand-in.
fn ask(agent: &str, program: &Path, dir: &Path, within: Duration) -> Told {
    let until = Instant::now() + within;
    match agent {
        "agy" => {
            let Ok(browser) = no_browser(dir) else { return (Err(Failed::NoAnswer), None) };
            let run = |args: &[&str]| run(program, args, dir, until, true, Some(&browser));
            // (one before 1.1.11 would send these words to its model, as a message)
            (run(&["--version"]).and_then(|v| if new_enough(&v) { run(&["usage", "--json"]) } else { Err(Failed::TooOld) })
                .and_then(|text| printed(agent, &text).ok_or_else(|| if wants_sign_in(&text) { Failed::SignIn } else { Failed::Unreadable })), None)
        }
        "opencode" => {
            let run = |args: &[&str]| run(program, args, dir, until, false, None);
            // (the first may start its server, which the second then finds)
            let json = |text: &String| serde_json::from_str::<Value>(text).unwrap_or_default();
            let limits = run(&["api", "GET", "/api/experimental/usage/limits"]);
            let models = if limits == Err(Failed::NotInstalled) { Value::Null } else { run(&["api", "GET", "/api/model"]).as_ref().map(json).unwrap_or_default() };
            let (told, sizes) = crate::opencode::told(&limits.as_ref().map(json).unwrap_or_default(), &models, super::now());
            (limits.and_then(|_| told.ok_or(Failed::Unreadable)), sizes)
        }
        _ => (Err(Failed::NotInstalled), None),
    }
}

/// What grok tells, by the version whose print is known or a later one.
fn ask_grok(program: &Path, dir: &Path, within: Duration) -> Result<Says, Failed> {
    let until = Instant::now() + within;
    let run = |args: &[&str]| run(program, args, dir, until, true, None);
    // "grok 2.0.25 (…, public 1.0.116) [unified]"
    let says = run(&["--version"])?;
    let mut words = says.split_whitespace();
    if words.next() != Some("grok") || !words.next().and_then(version).is_some_and(|v| v >= [2, 0, 25]) { return Err(Failed::TooOld); }
    grok_says(&run(&["usage"])?).ok_or(Failed::Unreadable)
}

fn version(word: &str) -> Option<[u32; 3]> { word.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>()?.try_into().ok() }

/// A script of mallee's own. Written by a program of its own: one started meanwhile by another thread would hold it open, and
/// then it can't run.
fn script(file: &Path, text: &str) -> std::io::Result<()> {
    let done = Command::new("sh").args(["-c", "printf %s \"$1\" > \"$0\" && chmod 700 \"$0\""]).arg(file).arg(text).stdin(Stdio::null()).status()?;
    if done.success() { Ok(()) } else { Err(std::io::Error::other("a script could not be written")) }
}

/// A folder of what programs open a browser with, which here open none and leave a mark: an agy that isn't signed in would
/// put a window in front of the person.
// ponytail: one that names /usr/bin/open by its whole path isn't caught
fn no_browser(dir: &Path) -> std::io::Result<PathBuf> {
    let bin = dir.join("no-browser");
    folder(&bin)?;
    for name in ["open", "xdg-open", "x-www-browser", "www-browser", "sensible-browser"] { script(&bin.join(name), "#!/bin/sh\n: > \"${0%/*}/opened\"\n")?; }
    Ok(bin)
}

/// Whether what a program printed in place of an answer asks for a sign-in.
fn wants_sign_in(text: &str) -> bool {
    let text = text.to_lowercase();
    ["sign in", "signed in", "log in", "logged in", "login", "authenticat"].iter().any(|w| text.contains(w))
}

/// Whether this is what an agy that knows `usage --json` says of its version: one word with a number in it and no other, 1.5.22
/// or later. What can't be read for sure isn't.
fn new_enough(says: &str) -> bool {
    let numbers: Vec<&str> = says.split_whitespace().filter(|w| w.contains(|c: char| c.is_ascii_digit())).collect();
    matches!(numbers[..], [one] if version(one).is_some_and(|v| v >= [1, 5, 22]))
}

/// What a program prints, given nothing to read and no terminal: whole, and only if it ends well by `until`; else it is ended,
/// with what it started where it is `whole`. What it says on stderr is dropped, for that can name the person's account; with
/// `browser` (of `no_browser`) it is looked at for a sign-in where no answer came, and dropped then. One that opens a browser
/// is ended at once.
fn run(program: &Path, args: &[&str], dir: &Path, until: Instant, whole: bool, browser: Option<&Path>) -> Result<String, Failed> {
    let opened = browser.map(|b| b.join("opened"));
    if let Some(f) = &opened { let _ = std::fs::remove_file(f); }
    // (its hooks, if it runs any, must not take the pane this mallee is in for its own)
    let mut ask = Command::new(program);
    ask.args(args).current_dir(dir).env_remove("TMUX").env_remove("TMUX_PANE").stdin(Stdio::null()).stdout(Stdio::piped())
        .stderr(if browser.is_some() { Stdio::piped() } else { Stdio::null() });
    if let Some(b) = browser {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let Ok(path) = std::env::join_paths(std::iter::once(b.to_path_buf()).chain(std::env::split_paths(&path))) else { return Err(Failed::NoAnswer) };
        ask.env("PATH", path).env("BROWSER", b.join("open"));
    }
    // a session of its own, which has no terminal: a sign-in it asks for can neither be drawn over mallee nor take its keys
    // SAFETY: setsid is one system call and touches no memory
    unsafe { ask.pre_exec(|| rustix::process::setsid().map(|_| ()).map_err(Into::into)); }
    let mut child = ask.spawn()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { Failed::NotInstalled } else { Failed::NoAnswer })?;
    let (said, complained) = (child.stdout.take().map(hear), child.stderr.take().map(hear));
    let has_opened = || opened.as_ref().is_some_and(|f| f.exists());
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < until && !has_opened() => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                // (all it started, for it can be a wrapper; opencode alone: a server it left running is the person's)
                if whole { let _ = rustix::process::kill_process_group(rustix::process::Pid::from_child(&child), rustix::process::Signal::KILL); }
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    if has_opened() { return Err(Failed::SignIn); }
    let text = said.map(heard).unwrap_or_default();
    if !ended {
        let all = [text, complained.map(heard).unwrap_or_default()].concat();
        return Err(if browser.is_some() && wants_sign_in(&String::from_utf8_lossy(&all)) { Failed::SignIn } else { Failed::NoAnswer });
    }
    String::from_utf8(text).map_err(|_| Failed::Unreadable)
}

fn hear(out: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (says, said) = channel();
    std::thread::spawn(move || {
        let (mut out, mut part) = (out.take(MOST), vec![0; 64 << 10]);
        while let Ok(n @ 1..) = out.read(&mut part) { if says.send(part[..n].to_vec()).is_err() { break; } }
    });
    said
}

/// To its end, or as far as it came: a server left running can hold its output open.
fn heard(said: Receiver<Vec<u8>>) -> Vec<u8> {
    let (mut text, until) = (vec![], Instant::now() + Duration::from_secs(1));
    while let Ok(part) = said.recv_timeout(until.saturating_duration_since(Instant::now())) { text.extend(part); }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in in a folder of its own, that notes how it was called.
    fn stand_in(name: &str, does: &str) -> (PathBuf, PathBuf) {
        static NTH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("mallee-ask-{}-{}", std::process::id(), NTH.fetch_add(1, SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join(name);
        script(&program, &format!("#!/bin/sh\necho \"$*|$TMUX_PANE|$(pwd -P)\" >> \"$0.calls\"\n{does}\n")).unwrap();
        (dir, program)
    }

    #[test]
    fn one_asking_at_a_time() {
        let first = begin().unwrap();
        assert!(asking() && begin().is_none() && !ask_all());
        drop(first);
        assert!(!asking());
    }

    #[test]
    fn opencode_is_asked_for_both_and_each_can_fail() {
        // (what it leaves running holds its output open: the answer counts all the same)
        let does = r#"sleep 3 & case "$3" in */limits) echo '{"data":{"go":{"weekly":{"percent":18.5,"limited":false,"resetsAt":4000000000000}}}}';; *) exit 1;; esac"#;
        let (dir, program) = stand_in("opencode", does);
        let (limits, sizes) = ask("opencode", &program, &dir, WITHIN);
        let calls = std::fs::read_to_string(dir.join("opencode.calls")).unwrap();
        let here = dir.canonicalize().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((limits.unwrap().iter().map(|l| (l.name.clone(), l.used_percent)).collect::<Vec<_>>(), sizes), (vec![("week".into(), Some(18.5))], None));
        assert_eq!(calls, format!("api GET /api/experimental/usage/limits||{0}\napi GET /api/model||{0}\n", here.display()));
    }

    #[test]
    fn an_asking_that_brings_nothing_says_why() {
        const NEW: &str = "[ $1 = --version ] && echo 1.5.22 && exit";
        for (does, within, why) in [("echo shop; exit 1", 30_000, Failed::NoAnswer), ("echo shop", 30_000, Failed::Unreadable), ("exec sleep 20", 200, Failed::NoAnswer), ("sleep 5 & echo shop", 30_000, Failed::Unreadable)] {
            let (dir, program) = stand_in("agy", &format!("{NEW}\n{does}"));
            let begun = Instant::now();
            let (limits, _) = ask("agy", &program, &dir, Duration::from_millis(within));
            std::fs::remove_dir_all(&dir).unwrap();
            assert_eq!(limits, Err(why), "{does}");
            assert!(begun.elapsed() < Duration::from_secs(4), "{does}: waits for nobody longer than it must");
        }
        assert_eq!(ask("agy", Path::new("/src/shop/no-agy"), Path::new("/"), WITHIN).0, Err(Failed::NotInstalled));
    }
    #[test]
    fn an_agy_that_would_take_the_words_for_a_message_is_not_asked() {
        for (says, asks) in [("1.1.10", false), ("", false), ("shop 1.5.22-beta", false), ("1.1.10, but 1.6.3 is out", false), ("1.5.21", false), ("1.5.22", true), ("agy 1.10.0", true)] {
            let (dir, program) = stand_in("agy", &format!("[ $1 = --version ] && echo '{says}'"));
            let (limits, _) = ask("agy", &program, &dir, WITHIN);
            let calls = std::fs::read_to_string(dir.join("agy.calls")).unwrap();
            std::fs::remove_dir_all(&dir).unwrap();
            assert_eq!((calls.lines().count(), limits == Err(Failed::TooOld)), if asks { (2, false) } else { (1, true) }, "{says}: {calls}");
            assert!(calls.starts_with("--version|"), "{calls}");
        }
    }

    #[test]
    fn an_agy_that_is_not_signed_in_opens_nothing_and_is_ended() {
        for does in ["open https://example.com; sleep 20", "xdg-open https://example.com & sleep 20", "$BROWSER https://example.com", "echo 'Please sign in.' >&2; exit 1", "echo 'You are not logged in'"] {
            let (dir, program) = stand_in("agy", &format!("[ $1 = --version ] && echo 1.6.3 && exit\n{does}"));
            let begun = Instant::now();
            let (limits, _) = ask("agy", &program, &dir, WITHIN);
            std::fs::remove_dir_all(&dir).unwrap();
            assert_eq!(limits, Err(Failed::SignIn), "{does}");
            assert!(begun.elapsed() < Duration::from_secs(5), "{does}: ended at once");
        }
    }

    #[test]
    fn grok_is_asked_where_its_print_is_known() {
        const SAYS: &str = "[ $1 = usage ] && printf 'Plan: Shopper\\nWeekly limit: 7%%\\nNext reset: December 27, 09:30\\n' && exit";
        for (version, usage, told) in [
            ("grok 2.0.25 (d45bc0d81417, public 1.0.116) [unified]", SAYS, Ok("Weekly limit: 7% · resets December 27, 09:30")),
            ("grok 2.0.24 (d45bc0d81417, public 2.0.99)", SAYS, Err(Failed::TooOld)),
            ("2.0.25", SAYS, Err(Failed::TooOld)),
            ("grok 2.1.0", "[ $1 = usage ] && echo 'Usage limits are managed by your team.' && exit", Err(Failed::Unreadable)),
            ("grok 2.1.0", "[ $1 = usage ] && exit 1", Err(Failed::NoAnswer)),
        ] {
            let (dir, program) = stand_in("grok", &format!("{usage}\necho '{version}'"));
            let got = ask_grok(&program, &dir, WITHIN);
            let calls = std::fs::read_to_string(dir.join("grok.calls")).unwrap();
            std::fs::remove_dir_all(&dir).unwrap();
            assert_eq!(got.as_ref().map(|s| s.words.as_str()).map_err(|f| *f), told, "{version}");
            assert_eq!(calls.lines().count(), if told == Err(Failed::TooOld) { 1 } else { 2 }, "{version}: {calls}");
        }
    }

    #[test]
    fn it_has_no_terminal_and_ends_with_all_it_started() {
        let (dir, program) = stand_in("agy", "echo $$ $(ps -o pgid= -p $$) > \"$0.group\"; cut -d' ' -f6 /proc/$$/stat > \"$0.session\"; sleep 20 & echo $! > \"$0.started\"; wait");
        let got = run(&program, &[], &dir, Instant::now() + Duration::from_millis(500), true, None);
        let read = |what: &str| std::fs::read_to_string(dir.join(format!("agy.{what}"))).unwrap();
        let (group, session, started) = (read("group"), read("session"), read("started"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(got, Err(Failed::NoAnswer));
        let (own, of) = group.trim().split_once(' ').unwrap();
        assert_eq!(own, of.trim());
        if cfg!(target_os = "linux") { assert_eq!(session.trim(), own, "a session of its own"); }
        let runs = || Command::new("kill").args(["-0", started.trim()]).stderr(Stdio::null()).status().unwrap().success();
        assert!((0..50).any(|_| { std::thread::sleep(Duration::from_millis(20)); !runs() }), "what it started still runs");
    }
}
