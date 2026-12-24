//! mallee's own window host (`tmux -L mallee-ui-<id>`) once its terminal is gone. Closing the terminal,
//! its crash or a dropped ssh leaves the host running with no one told its name: opening mallee again
//! makes another. So after a while each mallee in it ends itself, as if quit, and the host goes with the
//! last. One whose name was told ("Resume with tmux -L … attach") can be come back to, and stays.
//! A mallee only ever ends itself: it can't know whose another host is. Agents run on another tmux server,
//! so none goes with a host.
use std::path::{Path, PathBuf};
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::time::{Duration, Instant};

use mallee::{attention, mux};

/// How long a host waits for a terminal to come back. MALLEE_HOST_GRACE (seconds) sets it, for tests.
const GRACE: Duration = Duration::from_secs(600);
/// Set on a host whose name was told.
pub const TOLD: &str = "@mallee_resume";
/// On a host: the process id of the mallee that opened it, which waits outside to tell its name.
pub const OPENER: &str = "@mallee_opener";

/// Set on a mallee whose terminal came to it holding keys as typed: it hands it back reading lines. "1" where ⌃S and ⌃Q
/// stopped and started what it shows (IXON), "0" where the person had that off.
pub const BORN_RAW: &str = "MALLEE_BORN_RAW";

/// Whether the terminal had IXON before mallee, or the one it replaced, took it raw.
fn flow() -> bool {
    static FLOW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FLOW.get_or_init(|| std::env::var(BORN_RAW).map_or_else(
        |_| rustix::termios::tcgetattr(std::io::stdin()).is_ok_and(|modes| modes.input_modes.contains(rustix::termios::InputModes::IXON)),
        |had| had != "0",
    ))
}

/// Before the terminal is first taken: its IXON is noted, and a panic hands it back reading lines too. ratatui's own hook,
/// set after this one, restores what it found and then comes here.
pub fn found() {
    flow();
    let next = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| { cooked(); next(panic) }));
}

/// What the mallee that replaces this one is told in `BORN_RAW`.
pub fn born() -> &'static str { if flow() { "1" } else { "0" } }

/// The tty reads lines (`true`), or holds keys as they are typed.
fn lines(tty: impl std::os::fd::AsFd, on: bool) -> rustix::io::Result<()> {
    use rustix::termios::{InputModes, LocalModes, OptionalActions, OutputModes, tcgetattr, tcsetattr};
    let mut modes = tcgetattr(&tty)?;
    modes.input_modes.set(InputModes::ICRNL, on);
    modes.input_modes.set(InputModes::IXON, on && flow());
    modes.local_modes.set(LocalModes::ICANON | LocalModes::ECHO | LocalModes::ISIG | LocalModes::IEXTEN, on);
    if on { modes.output_modes.insert(OutputModes::OPOST); }
    tcsetattr(&tty, OptionalActions::Now, &modes)
}

/// For a mallee that goes before it took the terminal, or that gives it to a program which expects lines.
pub fn cooked() {
    if std::env::var_os(BORN_RAW).is_some() { let _ = lines(std::io::stdin(), true); }
}

/// `ratatui::restore`, for a terminal that may have come to it raw.
pub fn give_back() {
    ratatui::restore();
    cooked();
}

/// Opens a window for another mallee, and shows it once its tty holds keys as typed. A new tty reads lines till that
/// mallee has started: what was typed meanwhile was edited as one, and ↵ came to it as a new line.
pub fn window(tmux: impl Fn() -> Command, args: &[&str]) -> Result<(), String> {
    let run = |args: &[&str]| match tmux().args(args).stdin(Stdio::null()).output() {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(e) => Err(format!("tmux: {e}")),
    };
    let born = format!("{BORN_RAW}=1");
    let made = run(&[&["new-window", "-d", "-e", &born, "-P", "-F", "#{window_id} #{pane_tty}"], args].concat())?;
    let (id, tty) = made.trim().split_once(' ').ok_or("tmux named no window")?;
    // (where its tty can't be set, the window is shown as it is)
    let tty = std::fs::File::options().read(true).write(true).custom_flags(rustix::fs::OFlags::NOCTTY.bits() as i32).open(tty);
    let _ = tty.map(|tty| lines(tty, false));
    run(&["select-window", "-t", id]).map(drop)
}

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
    // one that can't be asked may have a terminal still
    let Some(said) = heard(socket).then(|| ask(socket, &["show", "-gqv", TOLD, ";", "list-clients", "-F", "terminal"])).flatten() else {
        return Some("Another Mallee still has this thread, and can't be reached".into());
    };
    if said.lines().any(|l| l == "terminal") { return Some(OPEN.into()); }
    (!said.trim().is_empty()).then(|| format!("{}this thread waits there", back(socket)))
}

/// How to come back to the host.
pub fn back(socket: &str) -> String {
    Path::new(socket).file_name().map_or(String::new(), |n| format!("tmux -L {} attach · ", n.to_string_lossy()))
}

fn ask(socket: &str, args: &[&str]) -> Option<String> {
    let said = Command::new("tmux").args(["-S", socket]).args(args).stdin(std::process::Stdio::null()).output().ok()?;
    said.status.success().then(|| String::from_utf8_lossy(&said.stdout).into_owned())
}

/// Whether the host answers on its socket. One whose socket was taken away (a cleaned /tmp, a removed test
/// folder) is told to make it again: only the host itself knows for certain whether a terminal is on it.
fn heard(socket: &str) -> bool {
    let answers = || std::os::unix::net::UnixStream::connect(socket).is_ok();
    if answers() { return true; }
    // it runs this mallee, so it is this one's parent: no other process is signalled
    let server = std::env::var("TMUX").ok().and_then(|t| t.rsplitn(3, ',').nth(1)?.parse().ok());
    let Some(server) = rustix::process::getppid().filter(|p| Some(p.as_raw_nonzero().get()) == server) else { return false };
    if let Some(dir) = Path::new(socket).parent().filter(|d| !d.is_dir()) {
        use std::os::unix::fs::DirBuilderExt;
        if std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).is_err() { return false; }
    }
    if rustix::process::kill_process(server, rustix::process::Signal::USR1).is_err() { return false; }
    (0..20).any(|_| { std::thread::sleep(Duration::from_millis(50)); answers() })
}

/// What the host must find to close the pane of the mallee `me`, asked in the step that closes it: the pane is that
/// mallee's own, no terminal is on the host, its name was not told (but where that leads to is `gone`), and with
/// `since` every pane was ready to end then or later.
fn alone(me: u32, gone: bool, since: Option<u64>) -> String {
    let mut all = vec![format!("#{{==:#{{pane_pid}},{me}}}"), "#{==:#{S:#{?session_attached,x,}},}".to_string()];
    if !gone { all.push(format!("#{{==:#{{{TOLD}}},}}")); }
    if let Some(since) = since {
        // a letter a pane. (Compared as text: both are ten digits, and none at all comes before any)
        let panes = format!("#{{S:#{{W:#{{P:#{{?#{{>=:#{{{READY}}},{since}}},y,x}}}}}}}}");
        all.extend([format!("#{{m:*y*,{panes}}}"), format!("#{{==:#{{m:*x*,{panes}}},0}}")]);
    }
    all.into_iter().reduce(|a, b| format!("#{{&&:{a},{b}}}")).unwrap_or_default()
}

/// The one way a mallee ends by itself, with all of it kept before: its host closes its pane in the same step in
/// which it finds `alone` to hold, so no terminal can come in between. Returns only where this mallee stays, and
/// it stays wherever that can't be made certain. `warm`, an agent nothing was said to, ends after this mallee and
/// not before: where it stays, so does that one.
pub fn leave(socket: &str, gone: bool, since: Option<u64>, warm: Option<&str>) {
    let tty = || std::io::IsTerminal::is_terminal(&std::io::stdin());
    let pane = std::env::var("TMUX_PANE").unwrap_or_default();
    // The mallee that opened the host tells its name once its own terminal is let go of: while that one runs, the
    // name may be about to be told. Once it has ended it was told, or its terminal is what went.
    let opener = ask(socket, &["show", "-gqv", OPENER]).unwrap_or_default();
    let opener = opener.trim();
    // (a client lost as this one ends would crash the agents' server)
    if tty() && pane.starts_with('%') && !opener.is_empty() && !mux::followed_elsewhere(opener) && mallee_mux::tmux::keep(false) {
        let after = warm.and_then(ended_after);
        ask(socket, &["if-shell", "-F", "-t", &pane, &alone(std::process::id(), gone, since), &format!("kill-pane -t {pane}")]);
        // ended by the loss of its pane; where that is ignored, by itself
        if !tty() { std::process::exit(0); }
        if let Some(mut after) = after {
            let _ = after.kill();
            let _ = after.wait();
        }
    }
    mallee_mux::tmux::keep(true);
    STATE.store(STAYS, Relaxed);
}

/// Ends this agent's pane once this mallee is gone: a shell waits for the end of the pipe that only this one holds, in a
/// group of its own, so that the loss of the terminal doesn't end it too.
fn ended_after(pane: &str) -> Option<std::process::Child> {
    let mut run = Command::new("/bin/sh");
    run.args(["-c", r#"trap "" HUP; read -r _; exec tmux -S "$1" kill-pane -t "$2""#, "sh", &mallee_mux::tmux::socket(), pane]);
    std::os::unix::process::CommandExt::process_group(&mut run, 0);
    run.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().ok()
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

/// The look before this mallee ends, asked of the host itself: a terminal may have come, or its name been told,
/// since `watch` looked. Every mallee in it must be ready to end, as they can only go together: since when they
/// are, for `leave`. Where it doesn't hold, this one stays, and asks again after `watch`'s next look.
pub fn ready(socket: &str, root: &Path) -> Option<u64> {
    let pane = std::env::var("TMUX_PANE").unwrap_or_default();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let since = now.saturating_sub((grace() / 4).as_secs().max(2));
    let ready = heard(socket) && ask(socket, &["set", "-p", "-t", &pane, READY, &now.to_string(), ";", "show", "-gqv", TOLD, ";",
            "list-clients", "-F", "terminal", ";", "list-panes", "-a", "-F", &format!("pane #{{{READY}}}")])
        .is_some_and(|said| all_ready(&said, since, gone(root)));
    if !ready { STATE.store(STAYS, Relaxed); }
    ready.then_some(since)
}

/// What the host said to `ready`: the option told, a line a terminal, a line a pane, ready at `since` or later.
fn all_ready(said: &str, since: u64, gone: bool) -> bool {
    let mut panes = said.lines().filter(|l| l.starts_with("pane")).peekable();
    panes.peek().is_some() && panes.all(|l| l[4..].trim().parse().is_ok_and(|at: u64| at >= since)) && !said.lines().any(|l| l == "terminal" || l == "1" && !gone)
}

/// A way back to a folder that is gone leads nowhere.
pub fn gone(root: &Path) -> bool {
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

#[cfg(test)]
#[test]
fn a_pane_is_closed_only_by_all_it_must_find() {
    assert_eq!(alone(42, true, None), "#{&&:#{==:#{pane_pid},42},#{==:#{S:#{?session_attached,x,}},}}");
    assert!(alone(42, false, None).ends_with("#{==:#{@mallee_resume},}}"));
    let together = alone(42, false, Some(1_790_000_000));
    assert!(together.contains("#{>=:#{@mallee_ready},1790000000}"));
    assert_eq!(together.matches('{').count(), together.matches('}').count(), "{together}");
}

#[cfg(test)]
mod window_tests {
    use std::process::Command;

    /// Typed while the new window's program starts: it reads it as typed, ↵ as ↵.
    #[test]
    fn what_is_typed_while_a_new_window_starts_is_read_as_typed() {
        let dir = tempfile::tempdir().unwrap();
        let (socket, got) = (dir.path().join("mux"), dir.path().join("got"));
        let tmux = || { let mut tmux = Command::new("tmux"); tmux.arg("-S").arg(&socket).env_remove("TMUX"); tmux };
        assert!(tmux().args(["-f", "/dev/null", "new-session", "-d", "sleep 30"]).status().unwrap().success());
        // (a program slow to take its terminal raw, as a mallee on a loaded machine is)
        let late = format!("sleep 1; stty raw; head -c 2 > '{}'", got.display());
        super::window(tmux, &["sh", "-c", &late]).unwrap();
        assert!(tmux().args(["send-keys", "x", "Enter"]).status().unwrap().success());
        for _ in 0..250 {
            if std::fs::metadata(&got).is_ok_and(|file| file.len() == 2) { break; }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = tmux().arg("kill-server").status();
        assert_eq!(std::fs::read(&got).unwrap_or_default(), b"x\r");
    }

    /// A mallee that came to a raw terminal and crashes hands it back reading lines.
    #[test]
    fn a_crash_in_a_mallee_that_replaced_another_leaves_lines_read() {
        if std::env::var_os("MALLEE_TEST_CRASH").is_some() {
            super::found();
            let _terminal = ratatui::init();
            panic!("as asked");
        }
        let dir = tempfile::tempdir().unwrap();
        let (socket, got) = (dir.path().join("mux"), dir.path().join("got"));
        let tmux = || { let mut tmux = Command::new("tmux"); tmux.arg("-S").arg(&socket).env_remove("TMUX"); tmux };
        // (raw, as the mallee it replaces left it)
        let crash = format!("stty raw -echo; MALLEE_TEST_CRASH=1 {}=1 '{}' --exact hosted::window_tests::a_crash_in_a_mallee_that_replaced_another_leaves_lines_read; stty -a > '{}.part'; mv '{}.part' '{}'",
            super::BORN_RAW, std::env::current_exe().unwrap().display(), got.display(), got.display(), got.display());
        assert!(tmux().args(["-f", "/dev/null", "new-session", "-d", &crash]).status().unwrap().success());
        for _ in 0..500 {
            if got.exists() { break; }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = tmux().arg("kill-server").status();
        let modes = std::fs::read_to_string(&got).unwrap_or_default();
        let has = |mode: &str| modes.split_whitespace().any(|word| word == mode);
        assert!(has("icrnl") && has("icanon") && has("echo"), "{modes}");
    }
}
