//! Pinned SSH routes to a relay. The file holds a host and the relay origin, never a secret.
//! SSH authenticates the host. The pinned origin stops a re-pointed host from receiving a session.
use super::client::hello;
use std::collections::BTreeMap;
use std::io::{BufReader, Cursor, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const SSH: &str = "/usr/bin/ssh";
const FILE: &str = "remotes.json";
const DEFAULT_COMMAND: &str = "mallee relay serve --stdio";

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Remote {
    target: String,
    origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<String>,
}

type Remotes = BTreeMap<String, Remote>;

/// A spawned relay whose greeting has been checked. `input` replays the greeting first.
pub(super) struct Link {
    pub child: Child,
    pub input: BufReader<std::io::Chain<Cursor<Vec<u8>>, ChildStdout>>,
    pub output: ChildStdin,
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
    let mut stdout = BufReader::new(child.stdout.take().ok_or("relay pipe missing")?);
    let mut greeting = Vec::new();
    let checked = super::line(&mut stdout).and_then(|line| {
        let line = line.ok_or(super::client::DROPPED)?;
        let found = hello(&mut &line[..])?;
        if pinned.is_some_and(|origin| origin != found.origin) {
            return Err("relay origin differs from the pinned remote; no credentials sent".into());
        }
        greeting = line;
        Ok(())
    });
    if let Err(e) = checked {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    // The BufReader may already hold bytes after the greeting. Keep them in order.
    let buffered = stdout.buffer().to_vec();
    greeting.extend(buffered);
    let input = BufReader::new(Cursor::new(greeting).chain(stdout.into_inner()));
    let output = child.stdin.take().ok_or("relay pipe missing")?;
    Ok(Link { child, input, output })
}

/// The process for `--remote <name>`, or the local relay.
pub(super) fn open(root: &Path, name: Option<&str>) -> Result<Link, String> {
    match name {
        None => {
            let mut cmd = Command::new(crate::executable().map_err(|e| e.to_string())?);
            cmd.args(["relay", "serve", "--stdio"]);
            connect(cmd, None)
        }
        Some(name) => {
            let remotes = load(root)?;
            let remote = remotes.get(name).ok_or_else(|| format!("no relay remote named {name}"))?;
            connect(ssh(remote), Some(&remote.origin))
        }
    }
}

fn load(root: &Path) -> Result<Remotes, String> {
    let path = root.join("relay").join(FILE);
    if !path.exists() {
        return Ok(Remotes::new());
    }
    // Trust pins only from the private relay directory.
    super::directory(root, false).map_err(|e| e.to_string())?;
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| format!("invalid {}: {e}", path.display()))
}

fn save(root: &Path, remotes: &Remotes) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    super::directory(root, true).map_err(|e| e.to_string())?;
    let dir = root.join("relay");
    let temp = dir.join(format!("{FILE}.{}", std::process::id()));
    let mut file =
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temp).map_err(|e| e.to_string())?;
    let written = serde_json::to_vec_pretty(remotes)
        .map_err(|e| e.to_string())
        .and_then(|bytes| file.write_all(&bytes).and_then(|()| file.sync_all()).map_err(|e| e.to_string()))
        .and_then(|()| std::fs::rename(&temp, dir.join(FILE)).map_err(|e| e.to_string()));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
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
    let mut remotes = load(root)?;
    if remotes.contains_key(name) {
        return Err(format!("relay remote {name} exists. Remove it before pinning a new origin"));
    }
    let mut remote = Remote { target: target.into(), origin: String::new(), command: command.map(Into::into) };
    remote.origin = pin(cmd(&remote))?;
    let message = format!("pinned {name} at {target} to relay origin {}", remote.origin);
    remotes.insert(name.into(), remote);
    save(root, &remotes)?;
    Ok(message)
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
        ["remove", name] => {
            let mut remotes = load(root)?;
            remotes.remove(*name).ok_or_else(|| format!("no relay remote named {name}"))?;
            save(root, &remotes)?;
        }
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
        for option in ["BatchMode=yes", "StrictHostKeyChecking=yes", "ForwardAgent=no", "ClearAllForwardings=yes"] {
            assert!(args.contains(&option), "{option}");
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
}
