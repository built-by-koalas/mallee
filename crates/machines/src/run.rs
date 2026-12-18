//! Running a program here or on a machine: one `Where`, one `Tool`, and its ways of running.

use std::fmt;
use std::fs::File;
use std::io::{IsTerminal, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Where a program runs: this computer, or a machine reached by a protocol. Every way of running
/// goes through one match over it (`Tool::command`); a new protocol is an arm here and in that
/// match, and nothing in what calls this.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Where {
    Here,
    /// over ssh, to a target ssh takes (`host`, `user@host`, a name in ~/.ssh/config)
    Ssh { target: String },
}

impl Where {
    /// The place a machine's target names (mallee's runtimes file's `ssh`): "" is here; a target
    /// with no `scheme://` is ssh's, as mallee has always taken it. A new protocol is a new scheme.
    pub fn of(target: &str) -> Where {
        if target.is_empty() { Where::Here } else { Where::Ssh { target: target.into() } }
    }
}

impl Where {
    /// The start of a command that runs what follows it there, as a brick takes it (--on-prefix):
    /// here, nothing; over ssh, ssh with mallee's options and the target, which joins what follows
    /// into one line for the shell there.
    pub fn prefix(&self) -> Vec<String> {
        match self {
            Where::Here => vec![],
            Where::Ssh { target } => {
                let mut p = vec![ssh_binary().to_string_lossy().into_owned()];
                p.extend(ssh_options());
                p.push(target.clone());
                p
            }
        }
    }
}

impl fmt::Display for Where {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Where::Here => f.write_str("here"),
            Where::Ssh { target } => f.write_str(target),
        }
    }
}

/// mallee's config folder: `$XDG_CONFIG_HOME/mallee`, else `~/.config/mallee`.
pub fn mallee_home() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|x| !x.is_empty()) {
        Some(x) => PathBuf::from(x).join("mallee"),
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/mallee"),
    }
}

/// The ssh run: the first `ssh` on PATH (a fake one first on PATH stands in), else /usr/bin/ssh.
pub fn ssh_binary() -> PathBuf {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join("ssh"))
        .find(|p| p.is_file() && !p.to_string_lossy().contains(' '))
        .unwrap_or_else(|| "/usr/bin/ssh".into())
}

// OpenSSH first binds <ControlPath>.<16 random bytes> before renaming it.
// macOS sun_path has 104 bytes including the terminator. %C expands to 40 bytes.
fn socket_fits(dir: &std::path::Path) -> bool {
    dir.as_os_str().len() + 1 + 40 + 1 + 16 < 104
}

/// ssh's options as mallee gives them: never asking (BatchMode), one connection per machine kept
/// five minutes in mallee's `ssh/` folder, giving up on a machine that does not answer in 6s.
pub fn ssh_options() -> Vec<String> {
    let mut control = mallee_home().join("ssh");
    if !socket_fits(&control) {
        control = std::path::PathBuf::from(format!("/tmp/mallee-ssh-{}", std::env::var("USER").unwrap_or_default()));
    }
    let _ = std::fs::create_dir_all(&control);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&control, std::fs::Permissions::from_mode(0o700));
    }
    [
        "BatchMode=yes".into(),
        "ControlMaster=auto".into(),
        "ControlPersist=5m".into(),
        format!("ControlPath={}", control.join("%C").display()),
        "ServerAliveInterval=15".into(),
        "ConnectTimeout=6".into(),
    ]
    .into_iter()
    .flat_map(|o| ["-o".to_string(), o])
    .collect()
}

/// Words quoted for a POSIX shell, each in single quotes.
pub fn shell_join<S: AsRef<str>>(argv: &[S]) -> String {
    argv.iter().map(|a| format!("'{}'", a.as_ref().replace('\'', r"'\''"))).collect::<Vec<_>>().join(" ")
}

/// The first line of what was said.
pub fn first_line(text: &str) -> &str {
    text.split('\n').next().unwrap_or("")
}

/// A program and where and how it runs.
#[derive(Debug, Clone)]
pub struct Tool {
    pub binary: String,
    pub at: Where,
    /// its folder, here; a machine's command starts where the protocol puts it (ssh: the home)
    pub dir: Option<PathBuf>,
    /// set in the environment of what is started here (ssh itself, for a machine)
    pub env: Vec<(String, String)>,
    /// left out of the inherited environment
    pub drop: Vec<String>,
    /// a terminal on the machine, when a person is at this one
    pub tty: bool,
    /// how long `capture` waits: one not finished by then is killed, `Error::TooLong`
    pub within: Option<Duration>,
}

impl Tool {
    pub fn new(at: Where, binary: impl Into<String>) -> Tool {
        Tool { binary: binary.into(), at, dir: None, env: vec![], drop: vec![], tty: false, within: None }
    }

    /// The process that runs it with args: the one match over `Where`.
    pub fn command<S: AsRef<str>>(&self, args: &[S]) -> Command {
        let mut c = match &self.at {
            Where::Here => {
                let mut c = Command::new(&self.binary);
                c.args(args.iter().map(AsRef::as_ref));
                if let Some(d) = &self.dir {
                    c.current_dir(d);
                }
                c
            }
            Where::Ssh { .. } => {
                let prefix = self.at.prefix();
                let mut c = Command::new(&prefix[0]);
                c.args(&prefix[1..prefix.len() - 1]);
                if self.tty && std::io::stdin().is_terminal() {
                    c.arg("-t");
                }
                let mut argv = vec![self.binary.as_str()];
                argv.extend(args.iter().map(AsRef::as_ref));
                c.args([&prefix[prefix.len() - 1], "--", &shell_join(&argv)]);
                c
            }
        };
        for name in &self.drop {
            c.env_remove(name);
        }
        c.envs(self.env.iter().map(|(k, v)| (k, v)));
        c
    }

    /// Run, its stdout given back trimmed; a failure carries its stderr and exit code.
    pub fn capture<S: AsRef<str>>(&self, args: &[S]) -> Result<String, Error> {
        let mut c = self.command(args);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let started = Instant::now();
        let mut child = {
            let halt = HALT.lock().unwrap_or_else(|e| e.into_inner());
            if *halt {
                return Err(Error::Halted);
            }
            c.spawn().map_err(|e| self.failure(args, e.to_string(), None))?
        };
        let out = drain(child.stdout.take());
        let err = drain(child.stderr.take());
        let mut killed = None;
        // ponytail: polled every 10ms for Halt and `within`; a kill a few ms late is no harm
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Ok(s),
                Ok(None) => {}
                Err(e) => break Err(e),
            }
            if *HALT.lock().unwrap_or_else(|e| e.into_inner()) {
                killed = Some(Error::Halted);
            } else if self.within.is_some_and(|w| started.elapsed() >= w) {
                killed = Some(Error::TooLong(self.within.unwrap_or_default()));
            }
            if killed.is_some() {
                let _ = child.kill();
                let _ = child.wait();
                break Ok(ExitStatus::default());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        // exited, the ssh master its first command forks may hold its output a moment more
        let (out, err) = (out.recv_timeout(Duration::from_secs(1)).unwrap_or_default(), err.recv_timeout(Duration::from_secs(1)).unwrap_or_default());
        self.tick(args, started);
        if let Some(k) = killed {
            return Err(k);
        }
        let status = status.map_err(|e| self.failure(args, e.to_string(), None))?;
        if !status.success() {
            return Err(self.failure(args, String::from_utf8_lossy(&err).into(), status.code()));
        }
        Ok(String::from_utf8_lossy(&out).trim().to_string())
    }

    /// Run, stdout and stderr as one, given back trimmed; a failure carries all it said.
    pub fn combined<S: AsRef<str>>(&self, args: &[S]) -> Result<String, Error> {
        let (code, out) = self.status(args);
        match code {
            Some(0) => Ok(out.trim().to_string()),
            code => Err(self.failure(args, out, code)),
        }
    }

    /// Run, its exit code (None when it could not start or was killed) and all it said.
    pub fn status<S: AsRef<str>>(&self, args: &[S]) -> (Option<i32>, String) {
        let mut said = Vec::new();
        match self.stream(&mut said, args) {
            Ok(s) => (s.code(), String::from_utf8_lossy(&said).into()),
            Err(e) => (None, e.to_string()),
        }
    }

    /// Run on this terminal: its stdin, stdout and stderr.
    pub fn interactive<S: AsRef<str>>(&self, args: &[S]) -> std::io::Result<ExitStatus> {
        self.command(args).status()
    }

    /// Run, all it says (stdout and stderr) written to `to` as it says it.
    pub fn stream<S: AsRef<str>>(&self, to: &mut dyn Write, args: &[S]) -> std::io::Result<ExitStatus> {
        let started = Instant::now();
        let (mut reader, writer) = std::io::pipe()?;
        let mut c = self.command(args);
        c.stdin(Stdio::null()).stdout(writer.try_clone()?).stderr(writer);
        let mut child = c.spawn()?;
        drop(c); // its copies of the pipe's writing end, so the reading ends when the program does
        std::io::copy(&mut reader, to)?;
        let s = child.wait();
        self.tick(args, started);
        s
    }

    /// Started in a process group of its own, all it says written to `to`, and not waited for:
    /// a terminal closing does not take it with it.
    pub fn detached<S: AsRef<str>>(&self, to: File, args: &[S]) -> std::io::Result<Child> {
        // ponytail: a process group (setpgid), not Go's setsid; a session of its own needs libc
        self.command(args).stdin(Stdio::null()).stdout(to.try_clone()?).stderr(to).process_group(0).spawn()
    }

    fn failure<S: AsRef<str>>(&self, args: &[S], stderr: String, code: Option<i32>) -> Error {
        Error::Failed(Failure {
            at: self.at.clone(),
            args: args.iter().map(|a| a.as_ref().to_string()).collect(),
            stderr: stderr.trim().to_string(),
            code,
        })
    }

    /// With MALLEE_TRACE set, how long each command took, on stderr.
    fn tick<S: AsRef<str>>(&self, args: &[S], started: Instant) {
        if std::env::var_os("MALLEE_TRACE").is_some_and(|v| !v.is_empty()) {
            let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
            eprintln!("{:<7} {:>6}ms {:<26} {}", self.binary, started.elapsed().as_millis(), self.at, args.join(" "));
        }
    }
}

/// A login shell on a machine, on this terminal; here, this one's `$SHELL`.
pub fn shell(at: &Where) -> std::io::Result<ExitStatus> {
    match at {
        Where::Here => Command::new(std::env::var("SHELL").unwrap_or_else(|_| "sh".into())).status(),
        Where::Ssh { target } => Command::new(ssh_binary()).args(ssh_options()).args(["-t", target]).status(),
    }
}

fn drain<R: Read + Send + 'static>(from: Option<R>) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = from {
            let _ = r.read_to_end(&mut buf);
        }
        let _ = tx.send(buf);
    });
    rx
}

static HALT: Mutex<bool> = Mutex::new(false);

/// Kill every command `capture` is running and run none until `resume`: for a process that has
/// what it came for while something it began in the background still runs. Others run on.
pub fn halt() {
    *HALT.lock().unwrap_or_else(|e| e.into_inner()) = true;
}

/// Undoes `halt`.
pub fn resume() {
    *HALT.lock().unwrap_or_else(|e| e.into_inner()) = false;
}

/// What running a program came to when it did not succeed.
#[derive(Debug)]
pub enum Error {
    /// it ran and failed, or could not start
    Failed(Failure),
    /// killed for not finishing within this long
    TooLong(Duration),
    /// not run, or killed, by `halt`
    Halted,
}

/// A program that failed: where, with what, all its stderr, and its exit code (None when it
/// could not start).
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub at: Where,
    pub args: Vec<String>,
    pub stderr: String,
    pub code: Option<i32>,
}

impl Error {
    /// The exit code: 0 for none, 1 when it did not exit with one (Go's run.ExitCode).
    pub fn exit_code(&self) -> i32 {
        match self {
            Error::Failed(Failure { code: Some(c), .. }) => *c,
            _ => 1,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Failed(x) => match &x.at {
                Where::Here => f.write_str(first_line(&x.stderr)),
                at => write!(f, "{at}: {}", first_line(&x.stderr)),
            },
            Error::TooLong(d) => write!(f, "did not finish in time: {}s", d.as_secs_f64()),
            Error::Halted => f.write_str("halted"),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserve_the_temporary_socket_suffix() {
        assert!(socket_fits(std::path::Path::new(&"a".repeat(45))));
        assert!(!socket_fits(std::path::Path::new(&"a".repeat(46))));
    }

    fn sh() -> Tool {
        Tool::new(Where::Here, "sh")
    }

    #[test]
    fn capture_trims_and_a_failure_keeps_stderr_and_code() {
        assert_eq!(sh().capture(&["-c", "printf ' hello \\n'"]).unwrap(), "hello");
        let e = sh().capture(&["-c", "echo 'first line' >&2; echo second >&2; exit 3"]).unwrap_err();
        assert_eq!(e.to_string(), "first line");
        assert_eq!(e.exit_code(), 3);
        let Error::Failed(f) = e else { panic!("not a failure") };
        assert!(f.stderr.contains("second"));
    }

    #[test]
    fn status_and_combined_take_both_streams() {
        let (code, out) = sh().status(&["-c", "echo out; echo err >&2; exit 7"]);
        assert_eq!(code, Some(7));
        assert!(out.contains("out") && out.contains("err"));
        assert_eq!(sh().combined(&["-c", "echo a; echo b >&2"]).unwrap(), "a\nb");
    }

    #[test]
    fn within_kills_one_too_long() {
        let mut t = sh();
        t.within = Some(Duration::from_millis(100));
        let started = Instant::now();
        assert!(matches!(t.capture(&["-c", "sleep 5"]), Err(Error::TooLong(_))));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn shell_join_survives_quotes() {
        assert_eq!(shell_join(&["echo", "it's"]), r"'echo' 'it'\''s'");
    }

    #[test]
    fn over_ssh_the_command_is_one_quoted_word_after_the_target() {
        let t = Tool::new(Where::of("box"), "uname");
        let c = t.command(&["-s", "a b"]);
        let args: Vec<String> = c.get_args().map(|a| a.to_string_lossy().into()).collect();
        assert!(args.contains(&"BatchMode=yes".to_string()));
        assert_eq!(args[args.len() - 3..], ["box", "--", "'uname' '-s' 'a b'"]);
        assert_eq!(Where::of(""), Where::Here);
    }
}
