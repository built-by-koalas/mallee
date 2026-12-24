//! One foreground command at a time per Git repository. Each submitter owns its ticket.
use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::os::unix::{fs::OpenOptionsExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HELP: &str = "mallee queue [--build <profile>] -- <command> [args…]\nmallee queue list\nmallee queue cancel <waiting-id>\n--build sets Cargo output and MALLEE_BUILD_DIR for this command. Inspect with mallee storage.\nCtrl+C stops your foreground command.";

struct Ticket {
    id: u128,
    running: bool,
    path: PathBuf,
}

// Under the directory lock. A killed waiter or finished command leaves an unlocked ticket.
fn live(dir: &Path) -> io::Result<Vec<Ticket>> {
    let mut jobs = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some((id, state)) = name.to_str().and_then(|n| n.split_once('.')) else { continue };
        let (Ok(id), "waiting" | "running") = (id.parse(), state) else { continue };
        if !entry.file_type()?.is_file() { continue; }
        let path = entry.path();
        let file = File::open(&path)?;
        match file.try_lock() {
            Ok(()) => fs::remove_file(path)?,
            Err(TryLockError::WouldBlock) => jobs.push(Ticket { id, running: state == "running", path }),
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
    jobs.sort_by_key(|job| job.id);
    Ok(jobs)
}

pub fn run(args: &[OsString]) -> io::Result<()> {
    let action = args.first().and_then(|a| a.to_str()).unwrap_or("");
    if matches!(action, "-h" | "--help" | "help") { println!("{HELP}"); return Ok(()); }
    let cwd = std::env::current_dir()?;
    let common = mallee_branches::common_dir(&cwd).ok_or_else(|| io::Error::other("run inside a Git worktree"))?;
    let dir = common.join("mallee-queue");
    let lock = || crate::files::turn(&dir.join("tickets")).map_err(io::Error::other);
    let mut guard = lock()?;
    let mut jobs = live(&dir)?;
    let (profile, argv) = match (action, args.len()) {
        ("list", 1) | ("", 0) => {
            for job in jobs {
                let state = if job.running { "running" } else { "waiting" };
                println!("{}  {state}  {}", job.id, fs::read_to_string(job.path)?);
            }
            return Ok(());
        }
        ("cancel", 2) => {
            let id = args[1].to_str().and_then(|s| s.parse().ok());
            let job = jobs.iter().find(|j| Some(j.id) == id).ok_or_else(|| io::Error::other("no such ticket"))?;
            if job.running { return Err(io::Error::other("already running, interrupt it in its terminal")); }
            return fs::remove_file(&job.path);
        }
        ("--", 2..) => (None, &args[1..]),
        ("--build", 4..) if args[2] == "--" => (Some(&args[1]), &args[3..]),
        _ => return Err(io::Error::other(HELP)),
    };
    if std::env::var_os("MALLEE_QUEUE").as_deref() == Some(dir.as_os_str()) {
        return Err(io::Error::other("already inside this repository's queue"));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let id = now.max(jobs.last().map_or(0, |job| job.id + 1));
    let path = dir.join(format!("{id}.waiting"));
    let mut ticket = File::options().write(true).create_new(true).mode(0o600).open(&path)?;
    ticket.lock()?;
    // Arguments and the environment may contain secrets. Only the executable and location are listed.
    write!(ticket, "{:?}  {cwd:?}", argv[0])?;
    while jobs.iter().any(|job| job.id < id) {
        drop(guard);
        std::thread::sleep(Duration::from_millis(200));
        guard = lock()?;
        if !path.try_exists()? { return Err(io::Error::other("cancelled while waiting")); }
        jobs = live(&dir)?;
    }
    fs::rename(&path, path.with_extension("running"))?;
    drop(guard);
    crate::storage::space(if profile.is_some() { &common } else { &cwd }, false)?;
    let mut command = Command::new(&argv[0]);
    let _build = profile.map(|p| crate::storage::prepare(&common, &cwd, p, argv, &mut command)).transpose()?;
    // Replace this process so the caller gets the command's exact streams, signals and exit status.
    rustix::io::fcntl_setfd(&ticket, rustix::io::FdFlags::empty())?;
    Err(command.args(&argv[1..]).env("MALLEE_QUEUE", dir).exec())
}
