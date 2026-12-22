//! mallee's own window host (`tmux -L mallee-ui-<id>`) once its terminal is gone. Closing the terminal,
//! its crash or a dropped ssh leaves the host running with no one told its name: opening mallee again
//! makes another. So after a while each mallee in it ends itself, as if quit, and the host goes with the
//! last. One whose name was told ("Resume with tmux -L … attach") can be come back to, and stays.
//! A mallee only ever ends itself: it can't know whose another host is. Agents run on another tmux server,
//! so none goes with a host.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::time::{Duration, Instant};

use mallee::{attention, mux};

/// How long a host waits for a terminal to come back. MALLEE_HOST_GRACE (seconds) sets it, for tests.
const GRACE: Duration = Duration::from_secs(600);
/// Set on a host whose name was told.
pub const TOLD: &str = "@mallee_resume";

const STAYS: u8 = 0;
const ENDS: u8 = 1;
/// On a mallee's pane: when it last could end, in seconds since 1970.
const READY: &str = "@mallee_ready";
static STATE: AtomicU8 = AtomicU8::new(STAYS);

/// The agents another mallee asks this one for, which no terminal shows any more.
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// No one can come back to this mallee, and nothing else runs beside it but other mallees.
pub fn over() -> bool {
    STATE.load(Relaxed) != STAYS
}

pub fn asked() -> Vec<String> {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The one asked for is refused, or without a reason was let go of.
pub fn answer(pane: &str, no: Option<&str>) {
    if let Some(why) = no { mux::refuse(pane, why); }
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| p != pane);
}

/// Why this mallee can't end for another: someone is at its host, or was told how to come back to it. None where
/// neither is so now (`leave` makes sure).
pub fn reached(socket: Option<&str>) -> Option<String> {
    const OPEN: &str = "This thread is open in another terminal window";
    let Some(socket) = socket else { return Some(OPEN.into()) };
    let said = Command::new("tmux").args(["-S", socket, "show", "-gqv", TOLD, ";", "list-clients", "-F", "terminal"]).stdin(std::process::Stdio::null()).output();
    // one that can't be asked may have a terminal still
    let Some(said) = said.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()) else {
        return Some("Another Mallee still has this thread, and can't be reached".into());
    };
    if said.lines().any(|l| l == "terminal") { return Some(OPEN.into()); }
    (!said.trim().is_empty()).then(|| format!("{}this thread waits there", back(socket)))
}

/// How to come back to the host.
pub fn back(socket: &str) -> String {
    Path::new(socket).file_name().map_or(String::new(), |n| format!("tmux -L {} attach · ", n.to_string_lossy()))
}

/// Ends this mallee for another, with all of it kept before: its host closes its pane in the same step in which
/// it finds no terminal there and its name not told, so none can come in between. Returns only where it stays.
pub fn leave(socket: &str) {
    let pane = std::env::var("TMUX_PANE").unwrap_or_default();
    // (a client lost as this one ends would crash the agents' server)
    if !pane.is_empty() && mallee_mux::tmux::keep(false) {
        let alone = format!("#{{&&:#{{==:#{{S:#{{?session_attached,x,}}}},}},#{{==:#{{{TOLD}}},}}}}");
        let _ = Command::new("tmux").args(["-S", socket, "if-shell", "-F", "-t", &pane, &alone, &format!("kill-pane -t {pane}")]).stdin(std::process::Stdio::null()).output();
        // ended by the loss of its pane; where that is ignored, by itself
        if !std::io::IsTerminal::is_terminal(&std::io::stdin()) { std::process::exit(0); }
    }
    mallee_mux::tmux::keep(true);
}

/// Listens for another mallee that asks for an agent of this one's (`mux::ask_free`): refused at once where a
/// terminal shows this one, else for the screen's loop to answer. Asked over the one connection kept to tmux.
pub fn listen(socket: Option<String>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        let mut panes = mux::asked_for();
        if !panes.is_empty() && let Some(why) = reached(socket.as_deref()) {
            for pane in std::mem::take(&mut panes) { mux::refuse(&pane, &why); }
        }
        *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = panes;
    });
}

/// No server is on this socket: no one can come by it.
fn silent(socket: &str) -> bool {
    std::os::unix::net::UnixStream::connect(socket)
        .is_err_and(|e| matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused))
}

/// Whether no terminal is on the host now, asked of the host itself where `watch` said it could end.
/// With one there, or no answer, this mallee stays until `watch`'s next look.
pub fn deserted(socket: &str) -> bool {
    let none = silent(socket) || Command::new("tmux").args(["-S", socket, "list-clients", "-F", "terminal"]).stdin(std::process::Stdio::null()).output()
        .is_ok_and(|o| o.status.success() && o.stdout.is_empty());
    if !none { STATE.store(STAYS, Relaxed); }
    none
}

/// The last look before this mallee ends, asked of the host itself: a terminal may have come, or its name
/// been told, since `watch` looked. Every mallee in it must be ready to end, as they can only go together.
/// Where it no longer holds, this one stays, and asks again after `watch`'s next look.
pub fn ends(socket: &str, root: &Path) -> bool {
    let pane = std::env::var("TMUX_PANE").unwrap_or_default();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // (on a silent one `watch` has seen in ps that no terminal is left)
    let ends = silent(socket) || Command::new("tmux").args(["-S", socket, "set", "-p", "-t", &pane, READY, &now.to_string(), ";", "show", "-gqv", TOLD, ";",
                "list-clients", "-F", "terminal", ";", "list-panes", "-a", "-F", &format!("pane #{{{READY}}}")])
        .stdin(std::process::Stdio::null()).output()
        .is_ok_and(|o| o.status.success() && all_ready(&String::from_utf8_lossy(&o.stdout), now - (grace() / 4).as_secs().max(2), gone(root)));
    if !ends { STATE.store(STAYS, Relaxed); }
    ends
}

/// What the host said to `ends`: the option told, a line a terminal, a line a pane, ready at `since` or later.
fn all_ready(said: &str, since: u64, gone: bool) -> bool {
    let mut panes = said.lines().filter(|l| l.starts_with("pane")).peekable();
    panes.peek().is_some() && panes.all(|l| l[4..].trim().parse().is_ok_and(|at: u64| at >= since)) && !said.lines().any(|l| l == "terminal" || l == "1" && !gone)
}

/// A way back to a folder that is gone leads nowhere.
fn gone(root: &Path) -> bool {
    !root.is_dir() || !home_there()
}

/// tmux leaves the socket of a server that ended: those of mallee's hosts beside `socket` that nothing
/// answers on are taken away. (A server just starting has its socket a moment before it answers.)
pub fn sweep(socket: &str) {
    for f in Path::new(socket).parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        let old = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t > Duration::from_secs(2));
        if old && f.file_name().to_string_lossy().starts_with("mallee-ui-")
            && std::os::unix::net::UnixStream::connect(f.path()).is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionRefused) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

#[derive(Debug, PartialEq)]
struct Seen {
    terminals: usize,
    others: usize,
}

/// What `ps -o pid=,ppid=,args=` says of the host `name`, whose server is `server`: asked of ps, not of
/// tmux, as a host outlives its socket (a cleaned /tmp, a removed test folder) and its terminals do too.
fn seen(ps: &str, server: &str, name: &str, me: &str) -> Seen {
    let mut out = Seen { terminals: 0, others: 0 };
    for l in ps.lines() {
        let mut words = l.split_whitespace();
        let (Some(pid), Some(parent), Some(program)) = (words.next(), words.next(), words.next()) else { continue };
        if pid == me || pid == server || l.ends_with("<defunct>") { continue; }
        let program = program.rsplit('/').next().unwrap_or(program);
        if parent == server {
            if program != "mallee" { out.others += 1; }
        } else if program == "tmux" {
            let words: Vec<&str> = words.collect();
            if words.iter().any(|w| w.rsplit('/').next() == Some(name)) && terminal(&words) { out.terminals += 1; }
        }
    }
    out
}

/// Whether a tmux run with these words is a terminal on its server, not one that only asks or sets
/// something there (koala looks through every host; so does another mallee in this one).
fn terminal(words: &[&str]) -> bool {
    let mut words = words.iter();
    let command = loop {
        match words.next() {
            Some(&("-L" | "-S" | "-f" | "-T" | "-c")) => { words.next(); }
            Some(w) if w.starts_with('-') => {}
            w => break w,
        }
    };
    // none starts a session, as `new` does
    command.is_none_or(|c| "attach-session".starts_with(c) || "new-session".starts_with(c))
}

fn grace() -> Duration {
    std::env::var("MALLEE_HOST_GRACE").ok().and_then(|s| s.parse().ok()).map_or(GRACE, |s: u64| Duration::from_secs(s.max(1)))
}

fn told(socket: &str) -> bool {
    Command::new("tmux").args(["-S", socket, "show", "-gqv", TOLD]).stdin(std::process::Stdio::null()).output()
        .is_ok_and(|o| !o.stdout.trim_ascii().is_empty())
}

/// Watches this mallee's host from a thread of its own, for as long as it runs.
pub fn watch(socket: String, root: PathBuf) {
    let server = std::env::var("TMUX").ok().and_then(|t| t.rsplitn(3, ',').nth(1).map(String::from));
    let (Some(server), Some(name)) = (server, Path::new(&socket).file_name().map(|n| n.to_string_lossy().into_owned())) else { return };
    let grace = grace();
    let me = std::process::id().to_string();
    std::thread::spawn(move || {
        let mut alone: Option<Instant> = None;
        let mut resumes = false;
        loop {
            std::thread::sleep(grace / 10);
            let ps = Command::new("ps").args(["-A", "-ww", "-o", "pid=,ppid=,args="]).stdin(std::process::Stdio::null()).output();
            let Some(now) = ps.ok().filter(|o| o.status.success()).map(|o| seen(&String::from_utf8_lossy(&o.stdout), &server, &name, &me)) else { continue };
            // tmux tells of a terminal gone or come back as of the focus; this is for a tmux that doesn't
            if now.terminals > 0 {
                if alone.take().is_some() { attention::looked(true); }
                STATE.store(STAYS, Relaxed);
                continue;
            }
            if attention::on() { attention::looked(false); }
            let waited = alone.get_or_insert_with(Instant::now).elapsed() >= grace;
            let ends = waited && now.others == 0 && (gone(&root) || { resumes = resumes || told(&socket); !resumes });
            STATE.store(if ends { ENDS } else { STAYS }, Relaxed);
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
  24     9 vim mallee-ui-ab
  25     9 tmux -S /tmp/tmux-501/mallee-ui-ab show -gqv @mallee_resume
  26     9 tmux -L mallee-ui-ab\n";
    assert_eq!(seen(ps, "10", "mallee-ui-ab", "11"), Seen { terminals: 3, others: 1 });
}

#[cfg(test)]
#[test]
fn a_host_ends_only_as_its_last_look_finds_it() {
    assert!(all_ready("pane 90\npane 95\n", 90, false));
    assert!(!all_ready("pane 90\npane \n", 90, false), "another mallee in it has something to lose");
    assert!(!all_ready("pane 90\npane 40\n", 90, false), "it could have ended once, not now");
    assert!(!all_ready("terminal\npane 90\n", 90, false), "a terminal came");
    assert!(!all_ready("1\npane 90\n", 90, false), "its name was told");
    assert!(all_ready("1\npane 90\n", 90, true), "to a folder that is gone");
    assert!(!all_ready("terminal\npane 90\n", 90, true));
    assert!(!all_ready("", 90, false));
}
