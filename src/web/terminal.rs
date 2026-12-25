//! A fresh PTY owned by one authenticated window. Only the local child's state picks its directory.
use base64::{Engine, engine::general_purpose::STANDARD};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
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
        use rustix::process::{Pid, Signal, kill_process_group};
        if let Some(group) = self.master.process_group_leader().and_then(Pid::from_raw) {
            let _ = kill_process_group(group, Signal::HUP);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Action {
    Start { cols: u16, rows: u16 },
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

    pub(super) fn act(&mut self, p: &Value, key: &str) -> Result<(), String> {
        let (thread, cwd) = self
            .here
            .as_ref()
            .filter(|(t, _)| p["thread"] == *t)
            .ok_or("Open a local thread first.")?;
        let action: Action =
            serde_json::from_value(p.clone()).map_err(|_| "Invalid terminal action.")?;
        if let Action::Start { cols, rows } = action {
            if key.is_empty() || p["id"] != key || !cwd.is_dir() || thread.is_empty() {
                return Err("Terminal unavailable.".into());
            }
            let pair = native_pty_system()
                .openpty(size(cols, rows))
                .map_err(|e| e.to_string())?;
            let mut command =
                CommandBuilder::new(std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into()));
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
        let start = json!({"thread":"shop", "op":"start", "id":"one-press", "rows":20, "cols":80});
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
