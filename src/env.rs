//! `mallee env`: a worktree's environment. It is
//! mallee-env's: a container `mallee-<name>` on podman or docker, made from the worktree's `.mallee.toml`
//! (`[env]`, `[[service]]`, …). What mallee adds is where it is: the worktree, its name
//! and repository, and the machine it runs on (`mallee env host <machine>`), with the worktree's
//! files kept in step there by mutagen, in its copy and session, so either takes up
//! what the other started.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const HELP: &str = "mallee env <show|up [--recreate]|down|rm|ports|services|wait|shell|exec -- <cmd>…|logs <id>|service start|stop <id>|dial <port>> [-C <worktree>] [--json]
mallee env host [<machine>|local] [-C <worktree>]   where its environment runs; a machine gets a copy of the worktree, kept in step (mutagen)";

/// What mutagen leaves out of a machine's copy, as mallee does: git's own files, what a machine builds
/// for itself, and secrets.
const IGNORES: &[&str] = &[
    ".git", "node_modules", ".venv", "venv", ".tox", "__pycache__", "*.pyc", ".pytest_cache", ".mypy_cache", ".ruff_cache", "target", "dist", "build",
    ".next/cache", ".turbo", ".parcel-cache", ".yarn/cache", ".yarn/unplugged", ".yarn/install-state.gz", ".pnpm-store", ".gradle", ".m2", ".DS_Store",
    ".env", ".env.*", ".envrc", ".netrc", ".npmrc", ".pypirc", "*.pem", "*.key", "*.p12", "*.pfx", "id_rsa*", "id_ed25519*",
];

/// A worktree as its environment needs it.
#[derive(Debug, Clone, PartialEq)]
struct Place {
    path: PathBuf,
    name: String,
    /// the repository's main checkout
    repo: PathBuf,
}

fn place(dir: &str) -> Result<Place, String> {
    let at = std::path::absolute(dir).map_err(|e| format!("{dir}: {e}"))?;
    let repo = mallee_branches::Repo::open(&at)?;
    let all = repo.worktrees()?;
    let main = all.iter().find(|w| w.main).map(|w| w.path.clone()).unwrap_or_else(|| at.clone());
    // the worktree the folder is in, the deepest that holds it
    let w = all.into_iter().filter(|w| at.starts_with(&w.path)).max_by_key(|w| w.path.as_os_str().len()).ok_or(format!("{dir} is in no worktree"))?;
    // as it names a container, a copy's folder and a mutagen session (which takes no dots)
    Ok(Place { path: w.path, name: mallee_env::sanitise(&w.name), repo: main })
}

/// Where each worktree's environment runs, when not here: mallee's file of it.
fn hosts_file() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME").filter(|x| !x.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    base.join("mallee").join("env-hosts.json")
}

fn hosts() -> BTreeMap<String, String> {
    std::fs::read_to_string(hosts_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// The machine a worktree's environment runs on; None, here.
pub fn host_of(path: &Path) -> Option<String> {
    hosts().get(&*path.to_string_lossy()).cloned()
}

fn keep_host(path: &Path, machine: Option<&str>) -> Result<(), String> {
    let mut all = hosts();
    let key = path.to_string_lossy().into_owned();
    match machine {
        Some(m) => all.insert(key, m.into()),
        None => all.remove(&key),
    };
    let file = hosts_file();
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(&file, serde_json::to_string_pretty(&all).unwrap_or_default()).map_err(|e| format!("{}: {e}", file.display()))
}

/// The worktree's copy on a machine, as mallee places it: `~/.mallee/<repository>/<name>` there.
fn staging(home: &str, p: &Place) -> String {
    format!("{home}/.mallee/{}/{}", p.repo.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), p.name)
}

/// The words mallee-env is given for a worktree: where it is, its name, repository and config, and on a
/// machine, the start of a command there, its copy there and its engine.
fn words(p: &Place, there: Option<(&mallee_machines::Machine, String)>) -> Vec<String> {
    let mut w: Vec<String> = vec!["-C".into(), p.path.to_string_lossy().into(), "--name".into(), p.name.clone(), "--repo".into(), p.repo.to_string_lossy().into()];
    let config = p.path.join(".mallee.toml");
    if config.is_file() {
        w.extend(["--config".into(), config.to_string_lossy().into()]);
    }
    if let Some((m, dir)) = there {
        let prefix = m.at().prefix();
        w.extend(["--on-prefix".into(), serde_json::to_string(&prefix).unwrap_or_default(), "--dir".into(), dir, "--machine".into(), m.name.clone()]);
        w.extend(["--engine".into(), m.engine.clone().unwrap_or_else(|| "podman".into())]);
    }
    w
}

/// The mutagen session that keeps the worktree's copy on the machine, made when there is none.
fn mirror(p: &Place, m: &mallee_machines::Machine, dir: &str) -> Result<(), String> {
    let session = format!("mallee-{}", p.name);
    let listed = Command::new("mutagen").args(["sync", "list", &session]).output().map_err(|e| format!("mutagen: {e} (an environment on another machine needs it: https://mutagen.io)"))?;
    if listed.status.success() {
        return Ok(());
    }
    let _ = Command::new("ssh").args([&m.ssh, "mkdir", "-p", dir]).status();
    let mut c = Command::new("mutagen");
    c.args(["sync", "create", &format!("--name={session}"), "--sync-mode=two-way-safe", "--no-global-configuration", "--default-file-mode=0644", "--default-directory-mode=0755"]);
    c.args(IGNORES.iter().map(|i| format!("--ignore={i}")));
    c.arg(&p.path).arg(format!("{}:{dir}", m.ssh));
    let out = c.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("mutagen: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    // the first copy whole before anything runs on it
    let _ = Command::new("mutagen").args(["sync", "flush", &session]).status();
    Ok(())
}

fn forget_mirror(p: &Place) {
    let _ = Command::new("mutagen").args(["sync", "terminate", &format!("mallee-{}", p.name)]).output();
}

/// `-C <dir>` taken out of the words, else this folder.
fn take_dir(args: &mut Vec<String>) -> String {
    match args.iter().position(|a| a == "-C") {
        Some(i) if i + 1 < args.len() => {
            let d = args[i + 1].clone();
            args.drain(i..i + 2);
            d
        }
        _ => ".".into(),
    }
}

pub fn run(args: &[String]) -> Result<(), String> {
    let mut args = args.to_vec();
    if args.is_empty() || args[0] == "help" || args[0] == "--help" {
        println!("{HELP}");
        return Ok(());
    }
    let dir = take_dir(&mut args);
    let p = place(&dir)?;
    let machines = mallee_machines::Store::mallee();
    if args[0] == "host" {
        let to = args.get(1).filter(|a| !a.starts_with('-')).cloned();
        let now = host_of(&p.path);
        let Some(to) = to else {
            println!("{}", now.as_deref().unwrap_or("local"));
            return Ok(());
        };
        let to = (to != "local").then_some(to);
        if to == now {
            println!("{} already runs {}", p.name, to.as_deref().map_or("here".into(), |m| format!("on {m}")));
            return Ok(());
        }
        // where it ran, taken away (its private volumes too: the next up starts fresh where it goes)
        let was = match &now {
            Some(m) => {
                let m = machines.get(m)?;
                let home = m.home().map_err(|e| e.to_string())?;
                Some((m, staging(&home, &p)))
            }
            None => None,
        };
        let mut rm = words(&p, was.as_ref().map(|(m, d)| (m, d.clone())));
        rm.push("rm".into());
        let _ = mallee_env::cli::run("mallee env", &rm);
        if now.is_some() {
            forget_mirror(&p);
        }
        if let Some(m) = &to {
            let m = machines.get(m)?;
            let home = m.home().map_err(|e| e.to_string())?;
            mirror(&p, &m, &staging(&home, &p))?;
        }
        keep_host(&p.path, to.as_deref())?;
        println!("{} runs {} now: mallee env up starts it there", p.name, to.as_deref().map_or("here".into(), |m| format!("on {m}")));
        return Ok(());
    }
    let there = match host_of(&p.path) {
        Some(m) => {
            let m = machines.get(&m)?;
            let home = m.home().map_err(|e| e.to_string())?;
            let dir = staging(&home, &p);
            // the copy there in step before it is used
            if args[0] == "up" {
                mirror(&p, &m, &dir)?;
            }
            Some((m, dir))
        }
        None => None,
    };
    let mut all = words(&p, there.as_ref().map(|(m, d)| (m, d.clone())));
    all.extend(args);
    mallee_env::cli::run("mallee env", &all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_is_given_to_mallee_env_where_its_environment_runs() {
        let p = Place { path: "/src/shop.bondi".into(), name: "bondi".into(), repo: "/src/shop".into() };
        assert_eq!(words(&p, None), ["-C", "/src/shop.bondi", "--name", "bondi", "--repo", "/src/shop"]);
        assert_eq!(staging("/home/me", &p), "/home/me/.mallee/shop/bondi");
        let m = mallee_machines::Machine { name: "box".into(), ssh: "me@box".into(), ..Default::default() };
        let w = words(&p, Some((&m, "/home/me/.mallee/shop/bondi".into())));
        let at = |f: &str| w.iter().position(|x| x == f).map(|i| w[i + 1].clone());
        assert_eq!(at("--dir").as_deref(), Some("/home/me/.mallee/shop/bondi"));
        assert_eq!(at("--machine").as_deref(), Some("box"));
        assert_eq!(at("--engine").as_deref(), Some("podman"));
        let prefix: Vec<String> = serde_json::from_str(&at("--on-prefix").unwrap()).unwrap();
        assert_eq!(prefix.last().map(String::as_str), Some("me@box"));
    }
}
