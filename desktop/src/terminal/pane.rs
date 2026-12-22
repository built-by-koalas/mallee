//! Only a newly created shell has an input handle. Job screens are read-only.
use crate::Thread;
use mallee::{job, mux::Mux, remote, tmux};
use std::{fmt::Write, path::Path, process::Stdio, time::SystemTime};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Checkout {
    pub cwd: String,
    pub machine: Option<String>,
}

impl Checkout {
    pub fn for_thread(thread: &Thread) -> Option<Self> {
        let (cwd, machine) = match &thread.remote {
            Some(host) => {
                let pane = thread.pane.as_ref().filter(|p| p.machine == host.machine)?;
                // A sub on a branch names its worktree; a root agent only its folder there.
                let folder = pane.folder();
                let place = remote::place(&host.machine, folder);
                if remote::split(&place) != (Some(host.machine.as_str()), folder) {
                    return None;
                }
                (folder.to_owned(), Some(host.machine.clone()))
            }
            None => (thread.head.cwd.clone(), None),
        };
        Path::new(&cwd).is_absolute().then_some(Self { cwd, machine })
    }

    pub fn host(&self) -> &str {
        self.machine.as_deref().unwrap_or(mallee::places::this_host())
    }

    pub fn remote(&self, program: &str, args: &[&str]) -> Result<String, String> {
        let host = self.machine.as_deref().ok_or("No remote machine")?;
        let place = remote::place(host, &self.cwd);
        let out = remote::command(&place, program, args).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            let message = String::from_utf8_lossy(&out.stderr);
            return Err(message.lines().next().unwrap_or("Remote command failed").into());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

#[derive(PartialEq, Eq, Debug)]
pub(super) struct Screen {
    pub text: String,
    pub cursor: Option<(usize, usize)>,
    pub ended: bool,
}

// Enough for the default tmux history. Only visible rows are laid out.
const BACK: u32 = 2000;

pub(super) struct ShellPane {
    id: String,
    session: String,
    pid: u32,
    previous: String,
}

impl ShellPane {
    pub fn open(checkout: &Checkout) -> Result<Self, String> {
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let session = format!("mallee-shell-{}-{stamp}", std::process::id());
        let (dir, command) = if let Some(machine) = &checkout.machine {
            let mut ssh = remote::prefix(machine).ok_or_else(|| format!("Check the SSH target for {machine}"))?;
            ssh.insert(1, "-tt".into());
            ssh.push(format!("cd {} && exec \"$SHELL\" -l", remote::quote(&checkout.cwd)));
            ("/", ssh)
        } else {
            let shell = login_shell();
            // tmux itself can silently fall back to HOME when a checkout disappears.
            let line = format!("cd {} && exec {} -l", remote::quote(&checkout.cwd), remote::quote(&shell));
            (checkout.cwd.as_str(), vec!["/bin/sh".into(), "-c".into(), line])
        };
        let cwd = job::literal(&dir.replace('#', "##"));
        let target = format!("={session}:shell");
        // Create exclusively and take the initial PID in the same tmux command.
        let mut args = vec![
            "new-session",
            "-d",
            "-s",
            &session,
            "-c",
            &cwd,
            "-n",
            "shell",
            "-P",
            "-F",
            "#{pane_id} #{pane_pid}",
            "--",
        ];
        args.extend(command.iter().map(String::as_str));
        args.extend([";", "set-option", "-p", "-t", &target, "remain-on-exit", "on"]);
        let out = tmux::run(&args)?;
        let (id, pid) = out.trim().split_once(' ').ok_or("Missing shell pane")?;
        Ok(Self {
            id: id.to_owned(),
            session,
            pid: pid.parse().map_err(|_| "Missing shell PID")?,
            previous: String::new(),
        })
    }

    // A detached shell can be respawned in the same %pane. Test at execution, even for close.
    fn apply(&self, command: &str) -> Result<(), String> {
        // tmux 3.8 gives no pid once the program ended.
        let pid = format!("#{{||:#{{==:#{{pane_pid}},{}}},#{{==:#{{pane_pid}},}}}}", self.pid);
        let test = format!("#{{&&:#{{==:#{{session_name}},{}}},{pid}}}", self.session);
        let out = tmux::run(&["if-shell", "-F", "-t", &self.id, &test, command, "display-message -p changed"])?;
        if out.trim().is_empty() { Ok(()) } else { Err("The shell was replaced".into()) }
    }

    pub fn send(&self, bytes: &[u8]) -> Result<(), String> {
        // No text from the keyboard or clipboard enters tmux's command language.
        for piece in bytes.chunks(4096) {
            let mut command = format!("send-keys -H -t {}", self.id);
            for b in piece {
                write!(command, " {b:02x}").unwrap();
            }
            self.apply(&command)?;
        }
        Ok(())
    }

    pub fn resize(&self, columns: u16, rows: u16) -> Result<(), String> {
        self.apply(&format!("resize-window -t {} -x {columns} -y {rows}", self.id))
    }

    fn metadata(&self) -> Result<String, String> {
        let info = tmux::run(&[
            "display-message",
            "-p",
            "-t",
            &self.id,
            "#{session_name}\t#{pane_pid}\t#{pane_height}\t#{cursor_x}\t#{cursor_y}\t#{cursor_flag}\t#{pane_dead}\t#{pane_output_generation}",
        ])?;
        let info = info.trim_end_matches('\n');
        if own(info, &self.session, self.pid) { Ok(info.into()) } else { Err("The shell was replaced".into()) }
    }

    pub fn read(&mut self) -> Result<Option<Screen>, String> {
        let info = self.metadata()?;
        // Older tmux versions have no output generation. Still read on unchanged cursor positions.
        if info == self.previous && !info.ends_with('\t') {
            return Ok(None);
        }
        let text = Mux::Tmux.capture_back(&self.id, true, BACK)?;
        let after = self.metadata()?;
        let fields: Vec<_> = after.split('\t').collect();
        let ended = fields.get(6) == Some(&"1");
        let cursor = (|| {
            if ended || fields.get(5)? != &"1" {
                return None;
            }
            let top = text.lines().count().saturating_sub(fields[2].parse().ok()?);
            Some((fields[3].parse().ok()?, top + fields[4].parse::<usize>().ok()?))
        })();
        self.previous = info;
        Ok(Some(Screen { text, cursor, ended }))
    }
}

/// Whether a line of metadata is of the shell opened here. tmux 3.8 gives no pid once it ended.
fn own(info: &str, session: &str, pid: u32) -> bool {
    let fields: Vec<_> = info.split('\t').collect();
    fields.len() == 8 && fields[0] == session && (fields[1] == pid.to_string() || fields[1].is_empty() && fields[6] == "1")
}

#[test]
fn an_ended_shell_is_still_the_one_opened_here() {
    assert!(own("s\t42\t24\t0\t3\t1\t0\t9", "s", 42));
    assert!(own("s\t42\t24\t0\t3\t1\t1\t", "s", 42));
    assert!(own("s\t\t24\t0\t3\t1\t1\t9", "s", 42));
    assert!(!own("s\t43\t24\t0\t3\t1\t0\t9", "s", 42));
    assert!(!own("other\t\t24\t0\t3\t1\t1\t9", "s", 42));
}

impl Drop for ShellPane {
    fn drop(&mut self) {
        let _ = self.apply(&format!("kill-pane -t {}", self.id));
    }
}

pub(super) fn login_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| Path::new(s).is_absolute()).unwrap_or_else(|| "/bin/sh".into())
}

pub(super) fn job_screen(checkout: &Checkout, job: &job::Job) -> Result<Screen, String> {
    let pane = &job.pane;
    let start = format!("-{BACK}");
    let args =
        ["capture-pane", "-p", "-e", "-S", &start, "-t", pane, ";", "display-message", "-p", "-t", pane, job::FORMAT];
    let out = if checkout.machine.is_some() { checkout.remote("tmux", &args)? } else { tmux::run(&args)? };
    let (text, row) = out.trim_end().rsplit_once('\n').ok_or("No job output")?;
    let current = job::Job::parse(row)
        .filter(|j| j.session == job.session && j.pane == job.pane && j.run == job.run)
        .ok_or("The job was replaced")?;
    Ok(Screen { text: text.trim_end_matches('\n').to_owned(), cursor: None, ended: !current.status.live() })
}
