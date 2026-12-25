//! Persistent local terminals. Dropping an attachment detaches only that client.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
fn socket(cwd: &Path) -> Result<PathBuf, String> {
    let path = cwd.canonicalize().map_err(|e| e.to_string())?;
    let name = crate::hex(&Sha256::digest(path.as_os_str().as_encoded_bytes())[..10]);
    Ok(crate::local_http::private("web")
        .map_err(|e| e.to_string())?
        .join(format!("pty-{name}")))
}

fn tmux(socket: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("tmux")
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .args(["-f", "/dev/null", "-S"])
        .arg(socket)
        .args(args)
        .current_dir("/")
        .output()
        .map_err(|e| format!("Cannot start tmux: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let error = String::from_utf8_lossy(&out.stderr);
    if args[0] == "list-sessions" && (error.contains("no server running") || !socket.exists()) {
        return Ok(String::new());
    }
    Err(error.trim().to_owned())
}

fn target(tab: &str) -> Result<String, String> {
    if !(8..=64).contains(&tab.len())
        || !tab.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err("Invalid terminal tab.".into());
    }
    Ok(format!("=tab-{tab}"))
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct Shared {
    pub id: String,
    pub n: u32,
    pub title: String,
}

pub(crate) fn create(cwd: &Path, key: &str) -> Result<(), String> {
    target(key)?;
    let name = format!("tab-{key}");
    let folder = cwd.to_str().ok_or("Invalid folder.")?;
    let args = [
        "new-session",
        "-d",
        "-s",
        &name,
        "-c",
        folder,
        ";",
        "set-option",
        "-g",
        "status",
        "off",
        ";",
        "set-option",
        "-g",
        "prefix",
        "None",
        ";",
        "set-option",
        "-gw",
        "window-size",
        "smallest",
        ";",
        "set-option",
        "-gqw",
        "fill-character",
        " ",
        ";",
        "set-option",
        "-g",
        "mouse",
        "on",
        ";",
        "set-option",
        "-s",
        "escape-time",
        "10",
    ];
    tmux(&socket(cwd)?, &args).map(|_| ())
}

pub fn new_tab(cwd: &Path) -> Result<Shared, String> {
    let id = crate::local_http::key()?;
    create(cwd, &id)?;
    list(cwd)?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| "The shell exited.".into())
}

pub fn list(cwd: &Path) -> Result<Vec<Shared>, String> {
    let socket = socket(cwd)?;
    if !socket.exists() {
        return Ok(vec![]);
    }
    let rows = tmux(
        &socket,
        &[
            "list-sessions",
            "-F",
            "#{session_id} #{session_name} #{pane_current_command}",
        ],
    )?;
    let mut tabs = Vec::new();
    for row in rows.lines() {
        let Some((index, rest)) = row.split_once(' ') else {
            continue;
        };
        let Some((id, title)) = rest.split_once(' ') else {
            continue;
        };
        let Some(tab) = id.strip_prefix("tab-").filter(|t| target(t).is_ok()) else {
            continue;
        };
        let Some(n) = index.strip_prefix('$').and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        tabs.push(Shared {
            id: tab.into(),
            n: n + 1,
            title: title.into(),
        });
    }
    tabs.sort_by_key(|t| t.n);
    Ok(tabs)
}

pub fn attach(cwd: &Path, tab: &str) -> Result<Vec<String>, String> {
    let socket = socket(cwd)?;
    let to = target(tab)?;
    tmux(&socket, &["has-session", "-t", &to]).map_err(|_| "Shared terminal ended".to_string())?;
    Ok([
        "-u",
        "-f",
        "/dev/null",
        "-S",
        socket.to_str().ok_or("Invalid socket path.")?,
        "attach-session",
        "-t",
        &to,
    ]
    .map(String::from)
    .into())
}

pub fn interrupt(cwd: &Path, tab: &str) -> Result<(), String> {
    tmux(
        &socket(cwd)?,
        &["send-keys", "-t", &format!("{}:", target(tab)?), "C-c"],
    )
    .map(drop)
}
pub fn terminate(cwd: &Path, tab: &str) -> Result<(), String> {
    tmux(&socket(cwd)?, &["kill-session", "-t", &target(tab)?]).map(drop)
}
