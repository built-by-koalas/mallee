//! A window owns only the tmux client. The worktree's private server owns the shells.
use base64::{Engine, engine::general_purpose::STANDARD};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    Weak,
    mpsc::{SyncSender, sync_channel},
};

type Output = Weak<SyncSender<String>>;
#[derive(Default)]
pub(super) struct Panel {
    here: Option<(String, PathBuf)>,
    output: Output,
    shell: Option<Shell>,
}

struct Shell {
    id: String,
    seq: u64,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    keys: SyncSender<String>,
}

impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Action {
    Start { cols: u16, rows: u16, tab: String },
    Write { seq: u64, data: String },
    Resize { seq: u64, cols: u16, rows: u16 },
    Close,
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols: cols.clamp(2, 500),
        rows: rows.clamp(1, 250),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn socket(cwd: &Path) -> Result<PathBuf, String> {
    let path = cwd.canonicalize().map_err(|e| e.to_string())?;
    let name = crate::hex(&Sha256::digest(path.as_os_str().as_encoded_bytes())[..10]);
    Ok(super::socket()?.with_file_name(format!("pty-{name}")))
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
    if !super::is_key(tab) {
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

fn create(cwd: &Path, key: &str) -> Result<(), String> {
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
    let id = super::http::key()?;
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
        let Some(tab) = id.strip_prefix("tab-").filter(|t| super::is_key(t)) else {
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

impl Panel {
    pub(super) fn state(&mut self, state: &Value, host: Option<&String>, output: Output) {
        self.output = output;
        let here = (|| {
            let host = host?;
            if host.is_empty() || state["machine"].as_str()? != host {
                return None;
            }
            let cwd = state["cwd"].as_str()?;
            let path = if cwd == "~" || cwd.starts_with("~/") {
                PathBuf::from(std::env::var_os("HOME")?)
                    .join(cwd.trim_start_matches('~').trim_start_matches('/'))
            } else {
                PathBuf::from(cwd)
            };
            path.is_absolute()
                .then_some((state["thread"].as_str()?.to_owned(), path))
        })();
        if here != self.here {
            self.shell = None;
            self.here = here;
        }
    }

    fn folder(&self, p: &Value) -> Result<&Path, String> {
        self.here
            .as_ref()
            .filter(|(t, _)| !t.is_empty() && p["thread"] == *t)
            .map(|(_, cwd)| cwd.as_path())
            .ok_or_else(|| "Open a local thread first.".into())
    }

    pub(super) fn tabs(&self, p: &Value, key: &str) -> Result<Vec<Shared>, String> {
        let cwd = self.folder(p)?;
        match p["op"].as_str() {
            Some("list") if key.is_empty() => {}
            Some("create") if !key.is_empty() => create(cwd, key)?,
            Some("end") if !key.is_empty() => {
                let to = target(p["tab"].as_str().unwrap_or(""))?;
                tmux(&socket(cwd)?, &["kill-session", "-t", &to])?;
            }
            _ => return Err("Invalid terminal action.".into()),
        }
        list(cwd)
    }

    pub(super) fn act(&mut self, p: &Value, key: &str) -> Result<(), String> {
        let cwd = self.folder(p)?;
        let action: Action =
            serde_json::from_value(p.clone()).map_err(|_| "Invalid terminal action.")?;
        if let Action::Start { cols, rows, tab } = action {
            if key.is_empty() || p["id"] != key || !cwd.is_dir() {
                return Err("Terminal unavailable.".into());
            }
            let pair = native_pty_system()
                .openpty(size(cols, rows))
                .map_err(|e| e.to_string())?;
            let mut command = CommandBuilder::new("tmux");
            command.args(attach(cwd, &tab)?);
            command.cwd(cwd);
            command.env("TERM", "xterm-256color");
            command.env("PWD", cwd);
            for var in ["TMUX", "TMUX_PANE"] {
                command.env_remove(var);
            }
            let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
            let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
            let child = pair
                .slave
                .spawn_command(command)
                .map_err(|e| e.to_string())?;
            let (keys, inputs) = sync_channel::<String>(16);
            self.shell = Some(Shell {
                id: key.into(),
                seq: 0,
                master: pair.master,
                child,
                keys,
            });
            std::thread::spawn(move || {
                for data in inputs {
                    if writer.write_all(data.as_bytes()).is_err() {
                        break;
                    }
                }
            });
            let (out, id) = (self.output.clone(), key.to_owned());
            std::thread::spawn(move || {
                let mut buf = [0; 16384];
                loop {
                    let n = reader.read(&mut buf).unwrap_or(0);
                    let Some(tx) = out.upgrade() else { break };
                    let line =
                        json!({"event":"terminal","id":id,"data":STANDARD.encode(&buf[..n])});
                    if tx.send(line.to_string()).is_err() || n == 0 {
                        break;
                    }
                }
            });
            return Ok(());
        }
        if !key.is_empty() {
            return Err("Invalid terminal action.".into());
        }
        let shell = self
            .shell
            .as_mut()
            .filter(|s| p["id"] == s.id)
            .ok_or("Terminal closed.")?;
        match action {
            Action::Close => self.shell = None,
            Action::Write { seq, data } if seq == shell.seq && data.len() <= 65536 => {
                shell
                    .keys
                    .try_send(data)
                    .map_err(|_| "Terminal input stalled.")?;
                shell.seq += 1;
            }
            Action::Resize { seq, cols, rows } if seq == shell.seq => {
                shell
                    .master
                    .resize(size(cols, rows))
                    .map_err(|e| e.to_string())?;
                shell.seq += 1;
            }
            _ => return Err("Terminal input out of order or too large.".into()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_current_local_thread_can_start_a_terminal() {
        let mut panel = Panel::default();
        let host = String::from("desk");
        let start = json!({"thread":"shop", "op":"start", "tab":"my-terminal", "id":"one-press", "rows":20, "cols":80});
        for (machine, thread) in [("away", "shop"), ("desk", "other")] {
            panel.state(
                &json!({"machine":machine,"thread":thread,"cwd":"/"}),
                Some(&host),
                Weak::new(),
            );
            assert!(panel.act(&start, "one-press").is_err());
        }
        panel.state(
            &json!({"machine":"desk","thread":"shop","cwd":"/"}),
            Some(&host),
            Weak::new(),
        );
        assert!(panel.act(&start, "").is_err());
        assert!(panel.act(&start, "different").is_err());
        assert!(panel.shell.is_none());
    }
}
