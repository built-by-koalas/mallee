//! A container engine, podman or docker, here or through a prefix: the containers, images,
//! volumes and compose projects an environment is made of.

use crate::at::At;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::os::fd::AsFd;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus, Stdio};

/// A container engine: the program (podman or docker, a path or a name on PATH there) and where
/// it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    pub binary: String,
    pub at: At,
}

/// A container to start: its name and image, the worktree it mounts (and works in), its labels,
/// the environment variables passed in, and its private volumes (volume name → path inside).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spec {
    pub name: String,
    pub image: String,
    pub mount: String,
    pub labels: BTreeMap<String, String>,
    pub pass: BTreeMap<String, String>,
    pub private: BTreeMap<String, String>,
}

/// What `compose config` says of a project's services.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct ComposeConfig {
    #[serde(default)]
    pub services: BTreeMap<String, ComposeService>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct ComposeService {
    #[serde(default)]
    pub container_name: String,
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub network_mode: String,
    #[serde(default)]
    pub ports: Vec<serde_json::Value>,
}

/// What a terminal in the container is told it is.
const TERMINAL: [&str; 2] = ["-e", "TERM=xterm-256color"];

impl Engine {
    /// podman, else docker, on this computer's PATH.
    pub fn find() -> Result<Engine, String> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        for candidate in ["podman", "docker"] {
            if let Some(found) = std::env::split_paths(&path).map(|d| d.join(candidate)).find(|p| p.is_file()) {
                return Ok(Engine { binary: found.to_string_lossy().into_owned(), at: At::default() });
            }
        }
        Err("no container engine — environments need podman or docker: https://podman.io/docs/installation".into())
    }

    /// The engine with `args`, where it runs.
    pub fn command(&self, args: &[&str], tty: bool) -> Command {
        let mut built = Command::new(&self.binary);
        built.args(args);
        self.at.command(&built, tty)
    }

    fn short(&self) -> &str {
        short(&self.binary)
    }

    /// Run with `args`: its output, trimmed, or what went wrong, as mallee says it
    /// (`podman inspect on box: no such container`).
    fn run(&self, args: &[&str]) -> Result<String, String> {
        self.output(args, self.command(args, false))
    }

    /// `c`, the command `args` make, run: its output, or what went wrong.
    fn output(&self, args: &[&str], mut c: Command) -> Result<String, String> {
        let fail = |detail: String| {
            let on = self.at.target().map(|t| format!(" on {t}")).unwrap_or_default();
            format!("{} {}{on}: {}", self.short(), args[0], what_went_wrong(&detail))
        };
        let out = c.stdin(Stdio::null()).output().map_err(|e| fail(e.to_string()))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(fail(if stderr.is_empty() { exit_text(out.status) } else { stderr }));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// Whether it can run containers.
    pub fn ready(&self) -> Result<(), String> {
        let format = if self.short() == "docker" { "{{.Architecture}}" } else { "{{.Host.Arch}}" };
        self.run(&["info", "--format", format]).map(drop).map_err(|e| match self.at.target() {
            Some(t) => format!("{t} cannot run containers — `systemctl --user start podman.socket` there, or check the machine is up"),
            None => format!("{e} — `podman machine list` says which machines are up, and podman talks to whichever `podman system connection list` marks default: start that one, or `podman system connection default <name>` to point it at another"),
        })
    }

    /// A container started as `spec` says: started again when it is there and stopped, left
    /// alone when it runs.
    pub fn start(&self, spec: &Spec) -> Result<(), String> {
        match self.state(&spec.name).as_deref() {
            Some("running") => return Ok(()),
            Some("exited" | "created" | "stopped") => return self.run(&["start", &spec.name]).map(drop),
            _ => {}
        }
        let mount = parent_of(&spec.mount);
        let mut args: Vec<String> = ["run", "-d", "--name", &spec.name].map(String::from).to_vec();
        args.extend(["-v".into(), format!("{mount}:{mount}"), "--security-opt".into(), "label=disable".into()]);
        args.extend(["-w".into(), spec.mount.clone()]);
        for (volume, at) in &spec.private {
            args.extend(["-v".into(), format!("{volume}:{at}")]);
        }
        for (name, value) in &spec.pass {
            args.extend(["-e".into(), format!("{name}={value}")]);
        }
        for (key, value) in &spec.labels {
            args.extend(["--label".into(), format!("{key}={value}")]);
        }
        args.extend([spec.image.clone(), "sleep".into(), "infinity".into()]);
        self.run(&args.iter().map(String::as_str).collect::<Vec<_>>()).map(drop)
    }

    /// A container's state as the engine says it (running, exited, …); None when there is none.
    pub fn state(&self, name: &str) -> Option<String> {
        self.run(&["inspect", "--format", "{{.State.Status}}", name]).ok().filter(|s| !s.is_empty())
    }

    /// A label of a container.
    pub fn label(&self, name: &str, key: &str) -> Result<String, String> {
        let format = format!("{{{{index .Config.Labels {}}}}}", serde_json::to_string(key).unwrap_or_default());
        self.run(&["inspect", "--format", &format, name])
    }

    pub fn stop(&self, name: &str) -> Result<(), String> {
        if self.state(name).is_none() {
            return Ok(());
        }
        self.run(&["stop", "-t", "5", name]).map(drop)
    }

    /// Volumes taken away; one that is not there, or in use, is left as it is.
    pub fn remove_volumes(&self, names: &[String]) {
        for name in names {
            let _ = self.run(&["volume", "rm", "-f", name]);
        }
    }

    pub fn remove(&self, name: &str) -> Result<(), String> {
        if self.state(name).is_none() {
            return Ok(());
        }
        self.run(&["rm", "-f", name]).map(drop)
    }

    /// A command run in the container from /: what it printed.
    pub fn exec(&self, name: &str, argv: &[&str]) -> Result<String, String> {
        let mut args = vec!["exec", "-w", "/", name];
        args.extend(argv);
        self.run(&args)
    }

    /// A command run in the container, in `dir`, on this terminal; with `out_to_err` what it
    /// prints goes to stderr (stdout being a caller's JSON). How it ended, or why it did not start.
    pub fn exec_interactive(&self, name: &str, dir: &str, argv: &[String], out_to_err: bool) -> Result<ExitStatus, String> {
        let mut args = vec!["exec", "-it", "-w", dir];
        args.extend(TERMINAL);
        args.push(name);
        args.extend(argv.iter().map(String::as_str));
        let mut c = self.command(&args, true);
        if out_to_err {
            let err = std::io::stderr().as_fd().try_clone_to_owned().map_err(|e| e.to_string())?;
            c.stdout(Stdio::from(err));
        }
        c.status().map_err(|e| format!("{} exec: {e}", self.short()))
    }

    /// A command started in the container, in `dir`, left running.
    pub fn exec_detached(&self, name: &str, dir: &str, argv: &[String]) -> Result<(), String> {
        let mut args = vec!["exec", "-d", "-w", dir, name];
        args.extend(argv.iter().map(String::as_str));
        self.run(&args).map(drop)
    }

    /// The words that open `argv` in the container on a terminal, run on the machine the
    /// engine runs on (for a window there): no prefix.
    pub fn exec_argv(&self, name: &str, dir: &str, argv: &[String]) -> Vec<String> {
        let mut words: Vec<String> = [self.binary.as_str(), "exec", "-it", "-w", dir].map(String::from).to_vec();
        words.extend(TERMINAL.map(String::from));
        words.push(name.into());
        words.extend(argv.iter().cloned());
        words
    }

    /// A command run in the container, in `dir`, reading `stdin`.
    pub fn exec_stdin(&self, name: &str, dir: &str, argv: &[String], stdin: Stdio) -> Result<(), String> {
        let mut args = vec!["exec", "-i", "-w", dir, name];
        args.extend(argv.iter().map(String::as_str));
        let first = argv.first().map(String::as_str).unwrap_or_default();
        let out = self.command(&args, false).stdin(stdin).stdout(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| format!("{first}: {e}"))?;
        if out.status.success() {
            return Ok(());
        }
        Err(format!("{first}: {}", first_line(String::from_utf8_lossy(&out.stderr).trim())))
    }

    /// A command run in the container, in `dir`: its exit code (-1 when a signal ended it, 1 when
    /// it did not start) and what it printed on stdout and stderr together.
    pub fn exec_status(&self, name: &str, dir: &str, argv: &[String]) -> (i32, String) {
        let mut args = vec!["exec", "-w", dir, name];
        args.extend(argv.iter().map(String::as_str));
        combined(self.command(&args, false)).unwrap_or((1, String::new()))
    }

    pub fn has_image(&self, image: &str) -> bool {
        self.run(&["image", "inspect", image]).is_ok()
    }

    /// An image pulled, what the engine says going to stderr.
    pub fn pull(&self, image: &str) -> Result<(), String> {
        let err = || std::io::stderr().as_fd().try_clone_to_owned().map(Stdio::from).map_err(|e| e.to_string());
        let status = self.command(&["pull", image], false).stdin(Stdio::null()).stdout(err()?).stderr(err()?).status().map_err(|e| e.to_string())?;
        if status.success() { Ok(()) } else { Err(exit_text(status)) }
    }

    /// An image built as `tag` from a Containerfile, what the engine says going to stderr.
    pub fn build(&self, tag: &str, containerfile: &str) -> Result<(), String> {
        let out = std::io::stderr().as_fd().try_clone_to_owned().map_err(|e| e.to_string())?;
        let mut child = self
            .command(&["build", "-t", tag, "-f", "-", "."], false)
            .stdin(Stdio::piped())
            .stdout(Stdio::from(out))
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(containerfile.as_bytes());
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        if status.success() { Ok(()) } else { Err(exit_text(status)) }
    }

    /// The ports something listens on inside the container, whatever tools its image has.
    pub fn listening(&self, name: &str) -> Result<Vec<u16>, String> {
        let out = self.exec(name, &["sh", "-c", "ss -ltnH 2>/dev/null || netstat -ltn 2>/dev/null || cat /proc/net/tcp /proc/net/tcp6 2>/dev/null"])?;
        Ok(parse_listening(&out))
    }

    pub fn compose_ready(&self) -> Result<(), String> {
        self.run(&["compose", "version"]).map(drop)
    }

    /// A compose command for a worktree's project. The file is told where the worktree is mounted
    /// from as `MALLEE_WORKTREE` (here, or its copy on a machine), so it can mount it at that same path,
    /// where its setup, shells and services are run: `- ${MALLEE_WORKTREE}:${MALLEE_WORKTREE}`.
    fn compose(&self, dir: &str, project: &str, file: &str, rest: &[&str]) -> Result<String, String> {
        let mut args = vec!["compose", "-p", project, "-f", file];
        args.extend_from_slice(rest);
        let mut built = Command::new(&self.binary);
        built.args(&args).env("MALLEE_WORKTREE", dir);
        self.output(&args, self.at.command(&built, false))
    }

    pub fn compose_config(&self, dir: &str, project: &str, file: &str) -> Result<ComposeConfig, String> {
        let out = self.compose(dir, project, file, &["config", "--format", "json"])?;
        serde_json::from_str(&out).map_err(|e| format!("compose config was not JSON: {e}"))
    }

    pub fn compose_up(&self, dir: &str, project: &str, file: &str) -> Result<(), String> {
        self.compose(dir, project, file, &["up", "-d", "--remove-orphans"]).map(drop)
    }

    /// The one container of a compose service; None when it has none yet.
    pub fn compose_id(&self, dir: &str, project: &str, file: &str, service: &str) -> Result<Option<String>, String> {
        let out = self.compose(dir, project, file, &["ps", "-q", service])?;
        let ids: Vec<&str> = out.split_whitespace().collect();
        if ids.len() > 1 {
            return Err(format!("compose service {service} has more than one container; mallee needs exactly one"));
        }
        Ok(ids.first().map(|s| s.to_string()))
    }

    pub fn compose_stop(&self, dir: &str, project: &str, file: &str) -> Result<(), String> {
        self.compose(dir, project, file, &["stop"]).map(drop)
    }

    pub fn compose_remove(&self, dir: &str, project: &str, file: &str) -> Result<(), String> {
        self.compose(dir, project, file, &["down", "--remove-orphans"]).map(drop)
    }
}

/// A command's exit code (-1 for a signal) and its stdout and stderr together, as they came;
/// None when it did not start.
pub(crate) fn combined(mut c: Command) -> Option<(i32, String)> {
    let (mut reader, writer) = std::io::pipe().ok()?;
    let second = writer.try_clone().ok()?;
    c.stdin(Stdio::null()).stdout(second).stderr(writer);
    let child = c.spawn();
    drop(c); // its ends of the pipe, so reading ends when the child's do
    let mut child = child.ok()?;
    let mut out = vec![];
    let _ = reader.read_to_end(&mut out);
    let code = child.wait().map(|s| s.code().unwrap_or(-1)).unwrap_or(1);
    Some((code, String::from_utf8_lossy(&out).into_owned()))
}

/// The listening TCP ports in what ss, netstat or /proc/net/tcp printed, in order, once each.
pub fn parse_listening(output: &str) -> Vec<u16> {
    let mut seen = std::collections::BTreeSet::new();
    for line in output.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 4 {
            continue;
        }
        if fields[3].eq_ignore_ascii_case("0A") {
            if let Some((_, hex)) = fields[1].split_once(':')
                && let Ok(port) = u16::from_str_radix(hex, 16)
                && port > 0
            {
                seen.insert(port);
            }
            continue;
        }
        if let Some(at) = fields[3].rfind(':')
            && let Ok(port) = fields[3][at + 1..].parse::<u16>()
            && port > 0
        {
            seen.insert(port);
        }
    }
    seen.into_iter().collect()
}

/// How a command ended, as Go says it (`exit status 3`, `signal: killed`).
pub(crate) fn exit_text(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit status {code}"),
        (None, Some(1)) => "signal: hangup".into(),
        (None, Some(2)) => "signal: interrupt".into(),
        (None, Some(9)) => "signal: killed".into(),
        (None, Some(15)) => "signal: terminated".into(),
        (None, Some(n)) => format!("signal: signal {n}"),
        (None, None) => "exit status unknown".into(),
    }
}

fn parent_of(path: &str) -> &str {
    match path.rfind('/') {
        Some(i) if i > 0 => &path[..i],
        _ => path,
    }
}

pub(crate) fn short(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The engine's own words for what went wrong: its `Error: ` line, else the first.
fn what_went_wrong(text: &str) -> String {
    // podman's compose provider (docker-compose) talks to podman's API socket, off until it is started
    if text.contains("docker API") && text.contains("podman.sock") {
        return "compose reaches podman through its socket, which is not running: `systemctl --user enable --now podman.socket` starts it (and at every login)".into();
    }
    text.lines()
        .find_map(|l| l.trim().strip_prefix("Error: "))
        .map(String::from)
        .unwrap_or_else(|| first_line(text).to_string())
}

pub(crate) fn first_line(text: &str) -> &str {
    text.split('\n').next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_without_podmans_socket_says_how_to_start_it() {
        let said = "failed to connect to the docker API at unix:///run/user/1000/podman/podman.sock; check if the path is correct and if the daemon is running: dial unix /run/user/1000/podman/podman.sock: connect: no such file or directory\nError: executing docker-compose: exit status 1";
        assert!(what_went_wrong(said).contains("systemctl --user enable --now podman.socket"));
        assert_eq!(what_went_wrong("Error: no such container"), "no such container");
        // podman itself without its machine (a Mac's) is not compose's: said as podman says it
        let mac = "Cannot connect to Podman.\nError: unable to connect to Podman socket: dial unix /var/folders/x/podman/podman.sock: connect: no such file or directory";
        assert!(!what_went_wrong(mac).contains("systemctl"));
    }

    #[test]
    fn a_compose_file_is_told_where_the_worktree_is_mounted_from() {
        // an "engine" that says the MALLEE_WORKTREE it was given and its words
        let dir = std::env::temp_dir().join(format!("mallee-env-compose-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("engine");
        // written by another process: a test forking beside this one would hold our open file, and Linux
        // refuses to run a file that is open for writing ("Text file busy")
        let wrote = std::process::Command::new("sh").arg("-c")
            .arg(r#"printf '%s\n' '#!/bin/sh' 'echo "$MALLEE_WORKTREE $*"' > "$0" && chmod 755 "$0""#).arg(&fake).status().unwrap();
        assert!(wrote.success());
        let here = Engine { binary: fake.to_string_lossy().into(), at: crate::at::At::default() };
        assert_eq!(here.compose("/src/shop.b", "mallee-b", "/src/shop.b/compose.yaml", &["stop"]).unwrap(), "/src/shop.b compose -p mallee-b -f /src/shop.b/compose.yaml stop");
        // on a machine, through its prefix: the variable goes with the command
        let there = Engine { binary: fake.to_string_lossy().into(), at: crate::at::At::on(vec!["env".into()]) };
        assert!(there.compose("/home/me/.mallee/shop/b", "mallee-b", "f.yaml", &["stop"]).unwrap().starts_with("/home/me/.mallee/shop/b compose"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn listening_ports_survive_an_image_with_no_tools() {
        let proc_net_tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid
   0: 00000000:1F40 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000
   1: 00000000:1435 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000
   2: 0100007F:1F40 0100007F:C1B4 01 00000000:00000000 00:00000000 00000000  1000";
        assert_eq!(parse_listening(proc_net_tcp), [5173, 8000]);
        let ss = "LISTEN 0 511 0.0.0.0:5173 0.0.0.0:*\nLISTEN 0 2048 [::]:8000 [::]:*";
        assert_eq!(parse_listening(ss), [5173, 8000]);
        assert!(parse_listening("").is_empty());
    }

    #[test]
    fn the_engine_repeats_what_podman_actually_said() {
        assert_eq!(what_went_wrong("time=x level=warn\nError: no such container mallee-x\n"), "no such container mallee-x");
        assert_eq!(what_went_wrong("exit status 125"), "exit status 125");
        assert_eq!(parent_of("/src/shop.bondi"), "/src");
        assert_eq!(short("/opt/homebrew/bin/podman"), "podman");
    }

    #[test]
    fn a_terminal_in_a_container_is_told_what_terminal_it_is_on() {
        let e = Engine { binary: "podman".into(), at: At::default() };
        assert_eq!(e.exec_argv("mallee-x", "/w", &["zsh".into()]), ["podman", "exec", "-it", "-w", "/w", "-e", "TERM=xterm-256color", "mallee-x", "zsh"]);
        let (code, out) = combined({
            let mut c = Command::new("sh");
            c.args(["-c", "echo out; echo err >&2; exit 3"]);
            c
        })
        .unwrap();
        assert!(combined(Command::new("/no/such/program")).is_none());
        assert_eq!((code, out.as_str()), (3, "out\nerr\n"));
    }
}
