//! A window owns only the tmux client. The worktree's private server owns the shells.
use base64::{Engine, engine::general_purpose::STANDARD};
use portable_pty::{MasterPty, PtySize, native_pty_system};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{
    Weak,
    mpsc::{SyncSender, sync_channel},
};

type Output = Weak<SyncSender<String>>;
#[derive(Default)]
pub(super) struct Panel {
    here: Option<(String, PathBuf)>,
    target: Option<Value>,
    output: Output,
    shells: [Option<Shell>; 2],
}

struct Shell {
    tab: String,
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
    Start {
        cols: u16,
        rows: u16,
        tab: String,
        #[serde(default)]
        second: bool,
    },
    Write {
        seq: u64,
        data: String,
    },
    Resize {
        seq: u64,
        cols: u16,
        rows: u16,
    },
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

pub use crate::terminal::{Shared, attach, list, new_tab};
use crate::terminal::{create, terminate};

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
        self.target = here.as_ref().filter(|_| state["agent_terminal"] == true).and_then(|_| {
            let target = &state["target"];
            let pane = target["pane"].as_str()?;
            (pane.starts_with('%') || (crate::wired::is(pane) && target["agent"] == "codex"))
                .then(|| target.clone())
        });
        if here != self.here {
            self.shells = Default::default();
            self.here = here;
        }
    }

    pub(super) fn agent(&self, thread: &str, target: &Value) -> bool {
        self.here.as_ref().is_some_and(|(open, _)| !thread.is_empty() && thread == open)
            && self.target.as_ref() == Some(target)
    }

    // The agent can get its first conversation ID while attached. Pin that ID on first sight.
    pub(super) fn follows(&self, thread: &str, target: &mut Value) -> bool {
        if let Some(now) = &self.target && target["conv"] == "" {
            target["conv"] = now["conv"].clone();
        }
        self.agent(thread, target)
    }

    pub(super) fn folder(&self, p: &Value) -> Result<&Path, String> {
        self.here
            .as_ref()
            .filter(|(t, _)| !t.is_empty() && p["thread"] == *t)
            .map(|(_, cwd)| cwd.as_path())
            .ok_or_else(|| "Open a local thread first.".into())
    }

    pub(super) fn tabs(&mut self, p: &Value, key: &str) -> Result<Vec<Shared>, crate::terminal::CloseError> {
        let dir;
        let cwd = if let Some(checkout) = p["checkout"].as_str() {
            if !crate::api::side::enabled() || p["op"] == "end" {
                return Err("Invalid terminal action.".to_string().into());
            }
            dir = crate::api::Backend::everywhere()?.checkout_dir(checkout)?;
            dir.as_path()
        } else {
            self.folder(p)?
        };
        match p["op"].as_str() {
            Some("list") if key.is_empty() => {}
            Some("create") if !key.is_empty() => create(cwd, key)?,
            Some("close") if !key.is_empty() => {
                let tab = p["tab"].as_str().unwrap_or("");
                crate::terminal::close(cwd, tab, p["sure"] == true)?;
                let tabs = list(cwd)?;
                for slot in &mut self.shells {
                    if slot.as_ref().is_some_and(|shell| shell.tab == tab) {
                        *slot = None;
                    }
                }
                return Ok(tabs);
            }
            Some("restart") if !key.is_empty() => {
                crate::terminal::restart(cwd, p["tab"].as_str().unwrap_or(""))?;
            }
            Some("end") if !key.is_empty() => {
                terminate(cwd, p["tab"].as_str().unwrap_or(""))?;
            }
            _ => return Err("Invalid terminal action.".to_string().into()),
        }
        list(cwd).map_err(Into::into)
    }

    pub(super) fn act(&mut self, p: &Value, key: &str) -> Result<(), String> {
        let cwd = self.folder(p)?;
        let action: Action =
            serde_json::from_value(p.clone()).map_err(|_| "Invalid terminal action.")?;
        if let Action::Start {
            cols,
            rows,
            tab,
            second,
        } = action
        {
            if key.is_empty()
                || p["id"] != key
                || !cwd.is_dir()
                || (second && !crate::api::side::enabled())
                || self.shells.iter().flatten().any(|s| s.id == key)
            {
                return Err("Terminal unavailable.".into());
            }
            let pair = native_pty_system()
                .openpty(size(cols, rows))
                .map_err(|e| e.to_string())?;
            let command = crate::terminal::attach_command(cwd, &tab)?;
            let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
            let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
            let child = pair
                .slave
                .spawn_command(command)
                .map_err(|e| e.to_string())?;
            let (keys, inputs) = sync_channel::<String>(16);
            self.shells[usize::from(second)] = Some(Shell {
                tab,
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
        let slot = self
            .shells
            .iter_mut()
            .find(|s| s.as_ref().is_some_and(|s| p["id"] == s.id))
            .ok_or("Terminal closed.")?;
        let shell = slot.as_mut().unwrap();
        match action {
            Action::Close => *slot = None,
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

// A startup question disappearing is not proof the agent is ready for the held words.
pub(super) fn ready(target: &Value) -> bool {
    let Ok(t) = serde_json::from_value::<crate::koala::Target>(target.clone()) else { return false };
    if crate::wired::is(&t.pane) || crate::mux::pid(&t.pane) != Some(t.pid) { return false; }
    let screen = crate::mux::capture(&t.pane);
    crate::asks::on_pane(&t.pane, &t.agent, &screen).is_none() && !crate::live::sign_in(&screen)
        && crate::tmux::check_phone_input(&t.pane, &t.agent, &screen).is_ok()
}

// The client can echo a target, never choose a command, socket or path.
pub(super) fn attach_agent(target: Value, cols: u16, rows: u16) -> Result<crate::terminal::Attachment, String> {
    use crate::{koala::Target, mux, tmux, wired};
    use portable_pty::CommandBuilder;
    const CHANGED: &str = "The agent changed. Open the thread again.";
    let target: Target = serde_json::from_value(target).map_err(|_| CHANGED)?;
    let _input = mux::pane_lock(&target.pane, "input")?.ok_or("A message is on its way.")?;
    let p = mux::try_all_panes()?.into_iter().find(|p| p.id == target.pane && p.pid != 0
        && p.managed && p.machine.is_empty() && p.terminal.is_none() && p.alive == Some(true)
        && Target::of(p) == target).ok_or(CHANGED)?;
    tmux::check_unattached(&p.id)?;
    let mut cmd = if wired::is(&p.id) {
        if p.agent != "codex" || Path::new(&p.stream) != wired::dir(&p.id) {
            return Err(CHANGED.into());
        }
        let argv = crate::sub::codex_terminal(&p)?;
        let mut cmd = CommandBuilder::new(&argv[0]);
        cmd.args(&argv[1..]);
        cmd
    } else {
        if !p.stream.is_empty() { return Err(CHANGED.into()); }
        let view = tmux::screen_command(&p.id, false, Some(p.pid))?;
        let mut cmd = CommandBuilder::new(view.get_program());
        cmd.args(view.get_args());
        cmd
    };
    cmd.cwd(p.folder());
    cmd.env("TERM", "xterm-256color");
    cmd.env_remove("TMUX");
    cmd.env_remove("TMUX_PANE");
    crate::terminal::Attachment::spawn(cmd, &p.id, cols, rows, crate::stack::opening(p.folder())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_terminal_belongs_to_the_open_local_thread_and_process() {
        let mut panel = Panel::default();
        let host = "here".to_string();
        let target = json!({"agent":"claude","pid":23,"pane":"%5","conv":""});
        let mut state = json!({"thread":"shop","machine":host,"cwd":"/shop","target":target});
        // A headless Claude can have a tmux pane just to hold its stream.
        state["agent_terminal"] = json!(false);
        panel.state(&state, Some(&host), Weak::new());
        assert!(!panel.agent("shop", &target));
        state["agent_terminal"] = json!(true);
        panel.state(&state, Some(&host), Weak::new());
        assert!(panel.agent("shop", &target));
        assert!(!panel.agent("other", &target));
        for field in ["pid", "pane", "agent", "conv"] {
            let mut stale = target.clone();
            stale[field] = Value::Null;
            assert!(!panel.agent("shop", &stale));
        }
        let mut attached = target.clone();
        for (id, ok) in [("first", true), ("second", false)] {
            state["target"]["conv"] = json!(id);
            panel.state(&state, Some(&host), Weak::new());
            assert_eq!(panel.follows("shop", &mut attached), ok);
        }
        state["machine"] = json!("away");
        panel.state(&state, Some(&host), Weak::new());
        assert!(!panel.agent("shop", &target));
        state["machine"] = json!(host);
        state["target"]["pane"] = json!("w-abc123");
        panel.state(&state, Some(&host), Weak::new());
        assert!(!panel.agent("shop", &state["target"]));
        state["target"]["agent"] = json!("codex");
        panel.state(&state, Some(&host), Weak::new());
        assert!(panel.agent("shop", &state["target"]));
    }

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
        assert!(panel.shells.iter().all(Option::is_none));
    }
}
