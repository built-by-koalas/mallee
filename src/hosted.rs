//! mallee's own window host (`tmux -L mallee-ui-<id>`) once its terminal is gone. Closing the terminal,
//! its crash or a dropped ssh leaves the host running with no one told its name: opening mallee again
//! makes another. So after a while each mallee in it ends itself, as if quit, and the host goes with the
//! last. One whose name was told ("Resume with tmux -L … attach") can be come back to, and stays.
//! A mallee only ever ends itself: it can't know whose another host is.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::time::{Duration, Instant};

use mallee::attention;

/// How long a host waits for a terminal to come back. MALLEE_HOST_GRACE (seconds) sets it, for tests.
const GRACE: Duration = Duration::from_secs(600);
/// Set on a host whose name was told.
pub const TOLD: &str = "@mallee_resume";

const STAYS: u8 = 0;
const ENDS: u8 = 1;
/// This mallee is the last program in it, so its socket goes too.
const ENDS_LAST: u8 = 2;
static STATE: AtomicU8 = AtomicU8::new(STAYS);

/// No one can come back to this mallee, and nothing else runs beside it but other mallees.
pub fn over() -> bool {
    STATE.load(Relaxed) != STAYS
}

/// tmux leaves the socket of a server that ended.
pub fn leave(socket: &str) {
    if STATE.load(Relaxed) == ENDS_LAST { let _ = std::fs::remove_file(socket); }
}

#[derive(Debug, PartialEq)]
struct Seen {
    terminals: usize,
    mallees: usize,
    others: usize,
}

/// What `ps -o pid=,ppid=,args=` says of the host `name`, whose server is `server`: asked of ps, not of
/// tmux, as a host outlives its socket (a cleaned /tmp, a removed test folder) and its terminals do too.
fn seen(ps: &str, server: &str, name: &str, me: &str) -> Seen {
    let mut out = Seen { terminals: 0, mallees: 0, others: 0 };
    for l in ps.lines() {
        let mut words = l.split_whitespace();
        let (Some(pid), Some(parent), Some(program)) = (words.next(), words.next(), words.next()) else { continue };
        if pid == me || pid == server || l.ends_with("<defunct>") { continue; }
        let program = program.rsplit('/').next().unwrap_or(program);
        if parent == server {
            if program == "mallee" { out.mallees += 1 } else { out.others += 1 }
        } else if program == "tmux" {
            let words: Vec<&str> = words.collect();
            // one that only asks (koala looks through every host) is no terminal
            if words.iter().any(|w| w.rsplit('/').next() == Some(name)) && !words.contains(&"list-panes") { out.terminals += 1; }
        }
    }
    out
}

fn told(socket: &str) -> bool {
    Command::new("tmux").args(["-S", socket, "show", "-gqv", TOLD]).stdin(std::process::Stdio::null()).output()
        .is_ok_and(|o| !o.stdout.trim_ascii().is_empty())
}

/// Watches this mallee's host from a thread of its own, for as long as it runs.
pub fn watch(socket: String, root: PathBuf) {
    let server = std::env::var("TMUX").ok().and_then(|t| t.rsplitn(3, ',').nth(1).map(String::from));
    let (Some(server), Some(name)) = (server, Path::new(&socket).file_name().map(|n| n.to_string_lossy().into_owned())) else { return };
    let grace = std::env::var("MALLEE_HOST_GRACE").ok().and_then(|s| s.parse().ok()).map_or(GRACE, |s: u64| Duration::from_secs(s.max(1)));
    let me = std::process::id().to_string();
    std::thread::spawn(move || {
        let mut alone: Option<Instant> = None;
        let mut resumes = false;
        loop {
            std::thread::sleep(grace / 10);
            let ps = Command::new("ps").args(["-A", "-ww", "-o", "pid=,ppid=,args="]).stdin(std::process::Stdio::null()).output();
            let Some(now) = ps.ok().filter(|o| o.status.success()).map(|o| seen(&String::from_utf8_lossy(&o.stdout), &server, &name, &me)) else { continue };
            // tmux says nothing of the focus as a host's last terminal goes, or as one comes back
            if now.terminals > 0 {
                if alone.take().is_some() { attention::looked(true); }
                STATE.store(STAYS, Relaxed);
                continue;
            }
            if attention::on() { attention::looked(false); }
            let waited = alone.get_or_insert_with(Instant::now).elapsed() >= grace;
            // a way back to a folder that is gone leads nowhere
            let gone = || !root.is_dir() || !home_there();
            let ends = waited && now.others == 0 && (gone() || { resumes = resumes || told(&socket); !resumes });
            STATE.store(if !ends { STAYS } else if now.mallees == 0 { ENDS_LAST } else { ENDS }, Relaxed);
        }
    });
}

pub fn home_there() -> bool {
    std::env::var_os("HOME").is_some_and(|h| Path::new(&h).is_dir())
}

#[cfg(test)]
#[test]
fn a_hosts_terminals_and_programs_are_told_from_ps() {
    let ps = "  10     1 tmux -T RGB -u -L mallee-ui-ab -f /dev/null new-session -s mallee-ui-ab exec /bin/mallee
  11    10 /bin/mallee
  12    10 /opt/mallee claude --new
  13    10 -zsh
  14    13 cargo test
  15    10 [mallee] <defunct>
  20     9 tmux -T RGB -u -L mallee-ui-ab -f /dev/null new-session -s mallee-ui-ab exec /bin/mallee
  21     9 tmux -S /tmp/tmux-501/mallee-ui-ab attach
  22     9 tmux -S /tmp/tmux-501/mallee-ui-ab list-panes -a
  23     9 tmux -L mallee-ui-abc attach
  24     9 vim mallee-ui-ab\n";
    assert_eq!(seen(ps, "10", "mallee-ui-ab", "11"), Seen { terminals: 2, mallees: 1, others: 1 });
}
