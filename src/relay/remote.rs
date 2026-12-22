//! Pinned SSH routes to a relay. The file holds a host and the relay origin, never a secret.
//! SSH authenticates the host. The pinned origin stops a re-pointed host from receiving a session.
use super::client::hello;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{AtFlags, Mode, OFlags};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader, Cursor, Read, Write};
use std::os::fd::AsFd;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const SSH: &str = "/usr/bin/ssh";
const FILE: &str = "remotes.json";
/// Seconds without a byte before a relay counts as gone. A live one answers at once, or sends a heartbeat every
/// 15 s, so a connected but stuck relay cannot hang a client.
const SILENCE: i64 = if cfg!(test) { 5 } else { 60 };
const DEFAULT_COMMAND: &str = "mallee relay serve --stdio";

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Remote {
    pub target: String,
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<String>,
}

pub(super) type Remotes = BTreeMap<String, Remote>;

pub(super) type Input = BufReader<io::Chain<Cursor<Vec<u8>>, Wire<ChildStdout>>>;
pub(super) type Output = Wire<ChildStdin>;

/// A spawned relay whose greeting has been checked. `input` replays the greeting first.
pub(super) struct Link {
    pub child: Child,
    pub input: Input,
    pub output: Output,
}

/// A pipe to the relay. Any failure on it is a dropped connection, unlike a failure on local output.
pub(super) struct Wire<T>(T);

fn dropped(_: io::Error) -> io::Error {
    io::Error::other(super::client::DROPPED)
}

impl<T: Read + AsFd> Read for Wire<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let silence = Timespec { tv_sec: SILENCE, tv_nsec: 0 };
        loop {
            match poll(&mut [PollFd::new(&self.0, PollFlags::IN)], Some(&silence)) {
                Err(rustix::io::Errno::INTR) => continue,
                Ok(0) => return Err(dropped(io::ErrorKind::TimedOut.into())),
                Err(e) => return Err(dropped(e.into())),
                Ok(_) => {}
            }
            match self.0.read(buf) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                result => return result.map_err(dropped),
            }
        }
    }
}

impl<T: Write> Write for Wire<T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            match self.0.write(buf) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                result => return result.map_err(dropped),
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush().map_err(dropped)
    }
}

fn target_ok(target: &str) -> bool {
    // A leading dash would be read as an ssh option.
    (1..=255).contains(&target.len()) && !target.starts_with('-') && target.bytes().all(|b| b.is_ascii_graphic())
}

fn command_ok(command: &str) -> bool {
    (1..=1024).contains(&command.len()) && command.bytes().all(|b| b == b' ' || b.is_ascii_graphic())
}

fn ssh(remote: &Remote) -> Command {
    let mut cmd = Command::new(SSH);
    cmd.args([
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "ForwardAgent=no",
        "-o",
        "ClearAllForwardings=yes",
        // Settings in ~/.ssh/config must not share a connection, open a display or run a local command.
        "-o",
        "ControlMaster=no",
        "-o",
        "ControlPath=none",
        "-o",
        "ForwardX11=no",
        "-o",
        "PermitLocalCommand=no",
        // A dead network ends ssh, so a watching client sees the drop and reconnects.
        "-o",
        "ServerAliveInterval=15",
        "-o",
        "ServerAliveCountMax=3",
        "--",
        &remote.target,
        remote.command.as_deref().unwrap_or(DEFAULT_COMMAND),
    ]);
    cmd
}

/// Start a relay and check its greeting before any credential is sent.
pub(super) fn connect(mut cmd: Command, pinned: Option<&str>) -> Result<Link, String> {
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    match greet(child.stdin.take(), child.stdout.take(), pinned) {
        Ok((input, output)) => Ok(Link { child, input, output }),
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(e)
        }
    }
}

/// Check the greeting on a spawned relay's pipes. The caller keeps the process, so it can end a silent one.
pub(super) fn greet(
    stdin: Option<ChildStdin>,
    stdout: Option<ChildStdout>,
    pinned: Option<&str>,
) -> Result<(Input, Output), String> {
    let mut stdout = BufReader::new(Wire(stdout.ok_or("relay pipe missing")?));
    let output = Wire(stdin.ok_or("relay pipe missing")?);
    let mut greeting = super::line(&mut stdout)?.ok_or(super::client::DROPPED)?;
    let found = hello(&mut &greeting[..])?;
    if pinned.is_some_and(|origin| origin != found.origin) {
        return Err("relay origin differs from the pinned remote; no credentials sent".into());
    }
    // The BufReader may already hold bytes after the greeting. Keep them in order.
    let buffered = stdout.buffer().to_vec();
    greeting.extend(buffered);
    Ok((BufReader::new(Cursor::new(greeting).chain(stdout.into_inner())), output))
}

/// Look up a pinned remote without contacting it.
pub(super) fn find(root: &Path, name: &str) -> Result<Remote, String> {
    if !super::auth::name_ok(name) {
        return Err(format!("invalid relay remote name {name:?}"));
    }
    load(root)?.remove(name).ok_or_else(|| missing(name))
}

fn missing(name: &str) -> String {
    format!("no relay remote named {name}")
}

/// The command that reaches a pinned remote, or the local relay.
pub(super) fn command(remote: Option<&Remote>) -> Result<Command, String> {
    if let Some(remote) = remote {
        return Ok(ssh(remote));
    }
    let mut cmd = Command::new(crate::executable().map_err(|e| e.to_string())?);
    cmd.args(["relay", "serve", "--stdio"]);
    Ok(cmd)
}

/// The process for a pinned remote, or the local relay.
pub(super) fn open(remote: Option<&Remote>) -> Result<Link, String> {
    connect(command(remote)?, remote.map(|r| r.origin.as_str()))
}

pub(super) fn load(root: &Path) -> Result<Remotes, String> {
    match super::directory(root, false) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Remotes::new()),
        Err(e) => Err(e.to_string()),
        Ok(dir) => read(&dir),
    }
}

/// Trust pins only from a private regular file in the private relay directory, and check every field again.
fn read(dir: &File) -> Result<Remotes, String> {
    use std::os::unix::fs::MetadataExt;
    // NONBLOCK keeps a planted FIFO from hanging the open.
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let mut file = match rustix::fs::openat(dir, FILE, flags, Mode::empty()) {
        Err(rustix::io::Errno::NOENT) => return Ok(Remotes::new()),
        Err(rustix::io::Errno::LOOP) => return Err(format!("{FILE} must not be a symbolic link")),
        opened => File::from(opened.map_err(|e| e.to_string())?),
    };
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    let user = rustix::process::geteuid().as_raw();
    if !metadata.is_file() || metadata.uid() != user || metadata.mode() & 0o077 != 0 {
        return Err(format!("{FILE} must be a regular file owned by you with mode 0600"));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let remotes: Remotes = serde_json::from_slice(&bytes).map_err(|e| format!("invalid {FILE}: {e}"))?;
    for (name, r) in &remotes {
        if !super::auth::name_ok(name)
            || !target_ok(&r.target)
            || !super::client::hex(&r.origin, 32)
            || r.command.as_deref().is_some_and(|c| !command_ok(c))
        {
            return Err(format!("invalid {FILE}: check the entry {name:?}"));
        }
    }
    Ok(remotes)
}

/// Read, change and replace the file under one lock, so concurrent edits cannot lose a pin.
fn update(root: &Path, change: impl FnOnce(&mut Remotes) -> Result<(), String>) -> Result<(), String> {
    let dir = super::directory(root, true).map_err(|e| e.to_string())?;
    dir.lock().map_err(|e| e.to_string())?;
    let mut remotes = read(&dir)?;
    change(&mut remotes)?;
    let bytes = serde_json::to_vec_pretty(&remotes).map_err(|e| e.to_string())?;
    let temp = format!("{FILE}.{}", crate::hex(&super::auth::random::<16>()?));
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut file =
        File::from(rustix::fs::openat(&dir, &temp, flags, Mode::from_raw_mode(0o600)).map_err(|e| e.to_string())?);
    let written = file
        .write_all(&bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| Ok(rustix::fs::renameat(&dir, &temp, &dir, FILE)?));
    if written.is_err() {
        let _ = rustix::fs::unlinkat(&dir, &temp, AtFlags::empty());
    }
    written.and_then(|()| dir.sync_all()).map_err(|e| e.to_string())
}

/// Learn the origin over SSH. SSH has already checked the host key against known_hosts.
fn pin(cmd: Command) -> Result<String, String> {
    let mut link = connect(cmd, None)?;
    let origin = hello(&mut link.input)?.origin;
    drop((link.input, link.output));
    let _ = link.child.wait();
    Ok(origin)
}

fn add(
    root: &Path,
    name: &str,
    target: &str,
    command: Option<&str>,
    cmd: impl FnOnce(&Remote) -> Command,
) -> Result<String, String> {
    if !super::auth::name_ok(name) || !target_ok(target) || command.is_some_and(|c| !command_ok(c)) {
        return Err(super::HELP.into());
    }
    if load(root)?.contains_key(name) {
        return Err(exists(name));
    }
    let mut remote = Remote { target: target.into(), origin: String::new(), command: command.map(Into::into) };
    remote.origin = pin(cmd(&remote))?;
    let message = format!("pinned {name} at {target} to relay origin {}", remote.origin);
    // No lock is held across the network, so another process may have pinned this name meanwhile.
    insert(root, name, remote)?;
    Ok(message)
}

fn exists(name: &str) -> String {
    format!("relay remote {name} exists. Remove it before pinning a new origin")
}

fn insert(root: &Path, name: &str, remote: Remote) -> Result<(), String> {
    update(root, |remotes| {
        if remotes.contains_key(name) {
            return Err(exists(name));
        }
        remotes.insert(name.into(), remote);
        Ok(())
    })
}

/// The command that reaches `target` before it is pinned, to read its origin.
pub(super) fn unpinned(target: &str) -> Result<Command, String> {
    if !target_ok(target) {
        return Err("a relay's address is an SSH destination, such as relay@relay.example.net, without spaces".into());
    }
    Ok(ssh(&Remote { target: target.into(), origin: String::new(), command: None }))
}

/// Pin `target` to an origin the person has compared. Contacts nothing: every later connection checks it.
pub(super) fn pin_as(root: &Path, name: &str, target: &str, origin: &str) -> Result<(), String> {
    if !super::auth::name_ok(name) || !target_ok(target) || !super::client::hex(origin, 32) {
        return Err("invalid relay name, address or origin".into());
    }
    insert(root, name, Remote { target: target.into(), origin: origin.into(), command: None })
}

pub(super) fn remove(root: &Path, name: &str) -> Result<(), String> {
    // Check first, so a mistyped name creates nothing.
    find(root, name)?;
    update(root, |remotes| remotes.remove(name).map(|_| ()).ok_or_else(|| missing(name)))
}

pub(super) fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    match args {
        ["add", name, target] => println!("{}", add(root, name, target, None, ssh)?),
        ["add", name, target, "--command", command] => println!("{}", add(root, name, target, Some(command), ssh)?),
        ["list"] => {
            for (name, r) in load(root)? {
                println!("{name}\t{}\t{}", r.target, r.origin);
            }
        }
        ["remove", name] => remove(root, name)?,
        _ => return Err(super::HELP.into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;

    fn fake(greeting: &str) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", &format!("printf '%s\\n' '{greeting}'; printf '{{\"op\":\"ready\"}}\\n'; cat >/dev/null")]);
        cmd
    }

    fn greeting(origin: &str) -> String {
        format!(r#"{{"relay":{},"origin":"{origin}","challenge":"{}"}}"#, super::super::VERSION, "c".repeat(64))
    }

    #[test]
    fn ssh_runs_without_forwarding_or_trust_on_first_use() {
        let remote = Remote { target: "box".into(), origin: "a".repeat(32), command: None };
        let cmd = ssh(&remote);
        assert_eq!(cmd.get_program(), "/usr/bin/ssh");
        let args: Vec<_> = cmd.get_args().map(|a| a.to_str().unwrap()).collect();
        for option in [
            "BatchMode=yes",
            "StrictHostKeyChecking=yes",
            "ForwardAgent=no",
            "ClearAllForwardings=yes",
            "ControlMaster=no",
            "ControlPath=none",
            "ForwardX11=no",
            "PermitLocalCommand=no",
        ] {
            assert!(args.windows(2).any(|w| w == ["-o", option]), "{option}");
        }
        assert_eq!(args[0], "-T");
        assert_eq!(&args[args.len() - 3..], ["--", "box", DEFAULT_COMMAND]);
    }

    #[test]
    fn targets_and_commands_cannot_smuggle_options_or_lines() {
        assert!(target_ok("ada@box.example"));
        for bad in ["", "-oProxyCommand=x", "box host", "box\n", &"b".repeat(256)] {
            assert!(!target_ok(bad), "{bad:?}");
        }
        assert!(command_ok("env XDG_DATA_HOME=/tmp/x mallee relay serve --stdio"));
        assert!(!command_ok("mallee\nrm"));
    }

    #[test]
    fn a_changed_origin_is_refused_and_the_greeting_is_replayed_when_pinned() {
        let (a, b) = ("a".repeat(32), "b".repeat(32));
        let err = connect(fake(&greeting(&b)), Some(&a)).err().unwrap();
        assert!(err.contains("pinned"), "{err}");
        let mut link = connect(fake(&greeting(&a)), Some(&a)).unwrap();
        assert_eq!(hello(&mut link.input).unwrap().origin, a);
        let mut next = String::new();
        link.input.read_line(&mut next).unwrap();
        assert_eq!(next, "{\"op\":\"ready\"}\n");
        drop(link.output);
        link.child.wait().unwrap();
        assert!(connect(fake("{\"relay\":1}"), None).is_err());
    }

    #[test]
    fn a_relay_that_goes_silent_counts_as_a_lost_connection() {
        let started = std::time::Instant::now();
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "exec sleep 600"]);
        assert_eq!(connect(cmd, None).err().unwrap(), super::super::client::DROPPED);
        assert!(started.elapsed() < std::time::Duration::from_secs(60), "{:?}", started.elapsed());
    }

    #[test]
    fn add_pins_once_and_stores_no_secret() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("mallee");
        let origin = "d".repeat(32);
        add(&root, "lab", "box", None, |_| fake(&greeting(&origin))).unwrap();
        let err = add(&root, "lab", "box", None, |_| fake(&greeting(&"e".repeat(32)))).unwrap_err();
        assert!(err.contains("exists"), "{err}");
        assert!(add(&root, "x", "-oProxyCommand=y", None, |_| unreachable!()).is_err());
        let text = std::fs::read_to_string(root.join("relay").join(FILE)).unwrap();
        let stored: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(stored, serde_json::json!({"lab":{"target":"box","origin":origin}}));
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(root.join("relay").join(FILE)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        run(&root, &["remove", "lab"]).unwrap();
        assert!(load(&root).unwrap().is_empty());
        assert!(run(&root, &["remove", "lab"]).is_err());
    }

    fn home() -> (tempfile::TempDir, std::path::PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("mallee");
        (home, root)
    }

    #[test]
    fn a_linked_exposed_or_edited_pin_file_is_refused() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let (_home, root) = home();
        let origin = "d".repeat(32);
        add(&root, "lab", "box", None, |_| fake(&greeting(&origin))).unwrap();
        let path = root.join("relay").join(FILE);
        let good = std::fs::read_to_string(&path).unwrap();

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load(&root).err().unwrap().contains("0600"));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

        for (from, to) in [
            ("\"box\"", "\"-oProxyCommand=x\""),
            (origin.as_str(), "short"),
            ("\"lab\"", "\"--stdio\""),
            ("\"target\"", "\"command\": \"a\\nb\", \"target\""),
        ] {
            std::fs::write(&path, good.replace(from, to)).unwrap();
            assert!(load(&root).err().unwrap().contains("check the entry"), "{to}");
        }

        // Neither a link to a valid file nor a dangling one is followed, read as empty or replaced.
        let elsewhere = root.join("elsewhere.json");
        std::fs::remove_file(&path).unwrap();
        symlink(&elsewhere, &path).unwrap();
        for _ in 0..2 {
            assert!(load(&root).err().unwrap().contains("symbolic link"));
            assert!(add(&root, "new", "box", None, |_| unreachable!()).is_err());
            std::fs::write(&elsewhere, &good).unwrap();
            std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o600)).unwrap();
        }

        // The directory is checked even when it holds no file at all.
        std::fs::remove_file(&path).unwrap();
        std::fs::set_permissions(root.join("relay"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(load(&root).err().unwrap().contains("0700"));
    }

    #[test]
    fn concurrent_adds_keep_every_pin_and_only_one_wins_a_name() {
        let (_home, root) = home();
        let origin = "d".repeat(32);
        std::thread::scope(|scope| {
            for i in 0..12 {
                let (root, origin) = (&root, &origin);
                scope.spawn(move || add(root, &format!("r{i}"), "box", None, |_| fake(&greeting(origin))).unwrap());
            }
        });
        assert_eq!(load(&root).unwrap().len(), 12);
        // Another process pins the same name while this one is still connecting.
        let error = add(&root, "same", "slow", None, |_| {
            add(&root, "same", "fast", None, |_| fake(&greeting(&origin))).unwrap();
            fake(&greeting(&origin))
        })
        .unwrap_err();
        assert!(error.contains("exists"), "{error}");
        assert_eq!(load(&root).unwrap()["same"].target, "fast");
        let left = std::fs::read_dir(root.join("relay")).unwrap().count();
        assert_eq!(left, 1, "no temporary file may remain");
    }
}
