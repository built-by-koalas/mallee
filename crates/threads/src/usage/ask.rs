//! "Ask all": agy, grok and opencode tell the limits of their plan only to a program of their own, which then asks its maker
//! with the person's sign-in. So this runs when the person presses the key for it, and never by itself.

use super::asked::{Failed, keep_asked};
use super::count::{folder, kept};
use super::{Limit, printed};
use crate::Value;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::channel;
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
pub fn ask_all() -> bool {
    if ASKING.swap(true, SeqCst) { return false; }
    struct Done;
    impl Drop for Done { fn drop(&mut self) { ASKING.store(false, SeqCst); } }
    let _done = Done;
    // in an empty folder of mallee's own: what a project sets up for its agents has no part in this
    let dir = kept().join("ask");
    if folder(&dir).is_err() { return false; }
    std::thread::scope(|s| {
        for agent in ASKED {
            let dir = &dir;
            s.spawn(move || {
                let (limits, sizes) = ask(agent, Path::new(agent), dir, WITHIN);
                // (can't be kept: the page goes on saying what it did)
                let _ = keep_asked(agent, limits.as_deref().map_err(|f| *f), sizes.as_deref());
            });
        }
    });
    true
}

type Told = (Result<Vec<Limit>, Failed>, Option<Vec<(String, u64)>>);

/// What one of them tells. `program`: itself, or a test's stand-in.
fn ask(agent: &str, program: &Path, dir: &Path, within: Duration) -> Told {
    let run = |args: &[&str]| run(program, args, dir, within);
    let read = |text: String| printed(agent, &text).ok_or(Failed::Unreadable);
    match agent {
        "agy" => (run(&["usage", "--json"]).and_then(read), None),
        "grok" => (run(&["usage"]).and_then(read), None),
        "opencode" => {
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

/// What a program prints, given nothing to read: whole, and only if it ends well in time. What it says on stderr is dropped, for
/// that can name the person's account.
fn run(program: &Path, args: &[&str], dir: &Path, within: Duration) -> Result<String, Failed> {
    // (its hooks, if it runs any, must not take the pane this mallee is in for its own)
    let mut child = Command::new(program).args(args).current_dir(dir).env_remove("TMUX").env_remove("TMUX_PANE")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { Failed::NotInstalled } else { Failed::NoAnswer })?;
    let (says, said) = channel::<Vec<u8>>();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            let (mut out, mut part) = (out.take(MOST), vec![0; 64 << 10]);
            while let Ok(n @ 1..) = out.read(&mut part) { if says.send(part[..n].to_vec()).is_err() { break; } }
        });
    }
    let begun = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if begun.elapsed() < within => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                // it alone: a server it left running is the person's
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    if !ended { return Err(Failed::NoAnswer); }
    // to its end, or as far as it came: a server it left can hold its output open
    let (mut text, until) = (vec![], Instant::now() + Duration::from_secs(1));
    while let Ok(part) = said.recv_timeout(until.saturating_duration_since(Instant::now())) { text.extend(part); }
    String::from_utf8(text).map_err(|_| Failed::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A stand-in in a folder of its own, that notes how it was called.
    fn stand_in(name: &str, does: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("mallee-ask-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join(name);
        // (written by a program of its own: one that another test starts meanwhile would hold it open, and it couldn't run)
        let text = format!("#!/bin/sh\necho \"$*|$TMUX_PANE|$(pwd -P)\" >> \"$0.calls\"\n{does}\n");
        assert!(Command::new("sh").args(["-c", "printf %s \"$1\" > \"$0\" && chmod +x \"$0\""]).arg(&program).arg(text).status().unwrap().success());
        (dir, program)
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
        for (does, within, why) in [("echo shop; exit 1", 30_000, Failed::NoAnswer), ("echo shop", 30_000, Failed::Unreadable), ("exec sleep 20", 200, Failed::NoAnswer), ("sleep 5 & echo shop", 30_000, Failed::Unreadable)] {
            let (dir, program) = stand_in("agy", does);
            let begun = Instant::now();
            let (limits, _) = ask("agy", &program, &dir, Duration::from_millis(within));
            std::fs::remove_dir_all(&dir).unwrap();
            assert_eq!(limits, Err(why), "{does}");
            assert!(begun.elapsed() < Duration::from_secs(4), "{does}: waits for nobody longer than it must");
        }
        assert_eq!(ask("grok", Path::new("/src/shop/no-grok"), Path::new("/"), WITHIN).0, Err(Failed::NotInstalled));
    }
}
