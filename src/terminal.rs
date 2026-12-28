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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default)]
    pub cwd: String,
    pub running: Option<String>,
    pub ended: Option<i32>,
    #[serde(default)]
    pub ours: bool,
}

pub(crate) fn create(cwd: &Path, key: &str) -> Result<(), String> {
    create_program(cwd, key, &[], None, None, None)
}
fn create_program(
    cwd: &Path,
    key: &str,
    program: &[String],
    provider: Option<&str>,
    popup: Option<&str>,
    machine: Option<(&str,&str)>,
) -> Result<(), String> {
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
    let mut args = args.to_vec();
    args.extend([";", "set-option", "-t", &name, "@mallee_ours", "1"]);
    if let Some((host,route)) = machine {
        args.extend([";", "set-option", "-t", &name, "@mallee_route", route]);
        args.extend([";", "set-option", "-t", &name, "@mallee_machine", host]);
    }
    if let Some(name_of_popup) = popup {
        args.extend([";", "set-option", "-t", &name, "@mallee_popup", name_of_popup]);
    } else if crate::api::side::enabled() {
        // tmux's own exit banner clears the last screen on macOS.
        args.extend([
            ";",
            "set-option",
            "-qw",
            "-t",
            &name,
            "remain-on-exit-format",
            "",
        ]);
        args.extend([";", "set-option", "-w", "-t", &name, "remain-on-exit", "on"]);
    }
    // A final semicolon separates tmux commands unless escaped, even in a distinct argv slot.
    let escaped: Vec<_> = program
        .iter()
        .map(|s| match s.strip_suffix(';') {
            Some(start) => std::borrow::Cow::Owned(format!("{start}\\;")),
            None => std::borrow::Cow::Borrowed(s.as_str()),
        })
        .collect();
    if let Some(first) = program.first() {
        if first.is_empty()
            || first.starts_with('-')
            || first.contains('=')
            || program.iter().any(|v| v.contains('\0'))
        {
            return Err("Expected program and separate arguments".into());
        }
        // Two or more arguments force tmux to use exec, never a shell command string.
        args.splice(
            6..6,
            std::iter::once("/usr/bin/env").chain(escaped.iter().map(|s| s.as_ref())),
        );
        if let Some(provider) = provider {
            args.extend([";", "set-option", "-t", &name, "@mallee_provider", provider]);
        }
    }
    tmux(&socket(cwd)?, &args).map(|_| ())
}

#[derive(Debug, serde::Serialize, Deserialize)]
pub struct Editor {
    pub file: String,
    pub line: u32,
    pub unsaved: bool,
}

pub(crate) fn editor(cwd: &Path, tab: &str) -> Result<Option<Editor>, String> {
    use mallee_machines::run::{Tool, Where};
    target(tab)?;
    let path = crate::config_file("web").join(format!("nv-{tab}"));
    if !path.exists()
        || !list(cwd)?
            .iter()
            .any(|t| t.id == tab && t.ours && t.running.as_deref() == Some("nvim"))
    {
        return Ok(None);
    }
    let mut tool = Tool::new(Where::Here, "nvim");
    tool.within = Some(std::time::Duration::from_millis(500));
    let expr = r#"json_encode({"file":expand("%:p"),"line":line("."),"unsaved":&modified?v:true:v:false})"#;
    let Ok(out) = tool.capture(&[
        "--server",
        path.to_str().ok_or("Invalid socket path")?,
        "--remote-expr",
        expr,
    ]) else {
        return Ok(None);
    };
    let Ok(mut pos) = serde_json::from_str::<Editor>(&out) else {
        return Ok(None);
    };
    if pos.file.is_empty() {
        return Ok(None);
    }
    if let Ok(file) = Path::new(&pos.file).strip_prefix(cwd) {
        pos.file = file.to_string_lossy().into_owned();
    }
    Ok(Some(pos))
}

pub(crate) fn remote(cwd: &Path, id: &str, argv: &[String], machine: &str, route: &str) -> Result<(), String> {
    create_program(cwd,id,argv,None,None,Some((machine,route)))
}

/// SSH owns the attachment. The checkout's existing multiplexer owns the program.
pub fn peer(tool: &str, id: &str) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    if !crate::api::side::enabled() { return Err("Turn on New layout on this machine first.".into()); }
    target(id)?;
    let cwd = std::env::current_dir().map_err(|e|e.to_string())?;
    let program = match tool {
        "shell" => vec![],
        "editor" => crate::api::offers::editor().ok_or("No editor installed on this machine.")?,
        "workspace" => vec!["/usr/bin/env".into(), "MALLEE_START=here".into(), "mallee".into()],
        _ => return Err("Unknown remote tool.".into()),
    };
    if !list(&cwd)?.iter().any(|t| t.id==id && t.ours) {
        create_program(&cwd,id,&program,None,None,None)?;
    }
    // The local tab keeps the final screen. The peer must release SSH when the tool exits.
    tmux(&socket(&cwd)?, &["set-option","-w","-t",&format!("{}:",target(id)?),"remain-on-exit","off"])?;
    Err(Command::new("tmux").env_remove("TMUX").env_remove("TMUX_PANE")
        .args(attach(&cwd,id)?).exec().to_string())
}

pub fn new_tab(cwd: &Path) -> Result<Shared, String> {
    launch(cwd, &[])
}
pub fn launch(cwd: &Path, program: &[String]) -> Result<Shared, String> {
    let provider = program
        .first()
        .map(String::as_str)
        .filter(|p| crate::agents::AGENTS.contains(p));
    launch_as(cwd, program, provider)
}
pub(crate) fn launch_as(
    cwd: &Path,
    program: &[String],
    provider: Option<&str>,
) -> Result<Shared, String> {
    let id = crate::local_http::key()?;
    let mut with_socket;
    let program = if program
        .first()
        .and_then(|s| Path::new(s).file_name())
        .is_some_and(|n| n == "nvim")
        && crate::api::side::enabled()
        && !program.iter().any(|s| s == "--listen")
    {
        let path = crate::local_http::private("web")
            .map_err(|e| e.to_string())?
            .join(format!("nv-{id}"));
        if path.as_os_str().len() < 104 {
            with_socket = program.to_vec();
            with_socket.splice(
                1..1,
                ["--listen".into(), path.to_string_lossy().into_owned()],
            );
            &with_socket[..]
        } else {
            program
        }
    } else {
        program
    };
    create_program(cwd, &id, program, provider,None,None)?;
    list(cwd)?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| "The shell exited.".into())
}

macro_rules! foreground {
    () => {
        "#{pane_current_command}"
    };
}
pub(crate) use foreground;

pub fn list(cwd: &Path) -> Result<Vec<Shared>, String> {
    sessions(cwd,false)
}

pub(crate) fn popup(cwd:&Path) -> Result<Option<Shared>,String> {
    Ok(sessions(cwd,true)?.into_iter().next())
}

pub(crate) fn launch_popup(cwd:&Path,name:&str,program:&[String])->Result<Shared,String>{
    let id=crate::local_http::key()?;
    create_program(cwd,&id,program,None,Some(name),None)?;
    popup(cwd)?.filter(|t|t.id==id).ok_or_else(||"The popup ended.".into())
}

fn sessions(cwd:&Path,popups:bool) -> Result<Vec<Shared>, String> {
    let socket = socket(cwd)?;
    if !socket.exists() {
        return Ok(vec![]);
    }
    // tmux can replace literal tabs in a format argument with underscores.
    let separator = crate::local_http::key()?;
    let rows = tmux(
        &socket,
        &[
            "list-sessions",
            "-F",
            &concat!(
                "#{session_id} #{session_name} #{@mallee_popup}\t#{@mallee_machine}\t#{@mallee_provider} #{@mallee_ours} ",
                "#{pane_dead} #{pane_dead_status} #{pane_dead_signal} #{b:default-shell} ",
                foreground!(),
                "\t#{?pane_current_path,#{pane_current_path},#{session_path}}"
            ).replace('\t', &separator),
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
        let Some((popup,title)) = title.split_once(separator.as_str()) else {continue};
        if popup.is_empty()==popups {continue}
        let Some((machine, title)) = title.split_once(separator.as_str()) else {continue};
        let Some((fields, path)) = title.split_once(separator.as_str()) else {
            continue;
        };
        let fields: Vec<_> = fields.splitn(7, ' ').collect();
        let [provider, ours, dead, status, signal, shell, title] = fields[..] else {
            continue;
        };
        let ended = (dead == "1").then(|| {
            status
                .parse()
                .unwrap_or_else(|_| 128 + signal.parse::<i32>().unwrap_or(0))
        });
        let (machine, title) = match machine.split_once(':') {
            Some((name,"editor")) => (name,"Editor"),
            Some((name,"workspace")) => (name,"Mallee"),
            Some((name,"shell")) => (name,"Terminal"),
            _ => (machine,title),
        };
        let idle = title == shell || (shell == "sh" && title == "bash");
        let running = (ended.is_none() && !idle && !title.is_empty()).then(|| title.to_owned());
        tabs.push(Shared {
            machine: (!machine.is_empty()).then(||machine.to_owned()),
            provider: (!provider.is_empty()).then(|| provider.to_owned()),
            id: tab.into(),
            n: n + 1,
            title: if popups {popup.into()} else {title.into()},
            cwd: path.into(),
            ours: ours == "1",
            running,
            ended,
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

/// The visible text for a client without a terminal emulator.
pub fn screen(cwd: &Path, tab: &str) -> Result<String, String> {
    tmux(
        &socket(cwd)?,
        &["capture-pane", "-p", "-t", &format!("{}:", target(tab)?)],
    )
}
pub fn interrupt(cwd: &Path, tab: &str) -> Result<(), String> {
    tmux(
        &socket(cwd)?,
        &["send-keys", "-t", &format!("{}:", target(tab)?), "C-c"],
    )
    .map(drop)
}
pub fn restart(cwd: &Path, tab: &str) -> Result<(), String> {
    let pane = format!("{}:", target(tab)?);
    let ended = "Choose a terminal that ended.";
    if !crate::api::side::enabled() { return Err(ended.into()); }
    let found = list(cwd)?.into_iter().find(|t| t.id == tab && t.ours && t.ended.is_some()).ok_or(ended)?;
    if let Some(name) = found.machine {
        let (route, _) = crate::api::offers::route(cwd.to_str().ok_or("Invalid folder.")?, &name)?;
        let saved = tmux(&socket(cwd)?, &["show-options","-qv","-t",&format!("tab-{tab}"),"@mallee_route"])?;
        if saved.trim() != route { return Err("The machine or folder changed. Choose it again.".into()); }
    }
    // Without -k, tmux also refuses if another window has restarted the program.
    tmux(&socket(cwd)?, &["respawn-pane", "-t", &pane]).map(drop)
}

#[derive(Debug)]
pub enum CloseError {
    Busy(String),
    Other(String),
}
impl From<String> for CloseError {
    fn from(error: String) -> Self { Self::Other(error) }
}
impl std::fmt::Display for CloseError {
    fn fmt(&self, f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        match self {
            Self::Busy(command)=>write!(f,"{command} is running. Close again to stop it."),
            Self::Other(error)=>f.write_str(error),
        }
    }
}
pub fn close(cwd: &Path, tab: &str, sure: bool) -> Result<(), CloseError> {
    target(tab)?;
    if popup(cwd)?.is_some_and(|p|p.id==tab && p.ours){
        return terminate(cwd,tab).map_err(Into::into);
    }
    let Some(found) = list(cwd)?.into_iter().find(|t| t.id == tab && t.ours) else {
        return Ok(());
    };
    if !sure && let Some(command) = found.running {
        return Err(CloseError::Busy(command));
    }
    if let Err(error) = terminate(cwd, tab)
        && list(cwd)?.iter().any(|t| t.id == tab)
    {
        return Err(error.into());
    }
    Ok(())
}

pub fn terminate(cwd: &Path, tab: &str) -> Result<(), String> {
    tmux(&socket(cwd)?, &["kill-session", "-t", &target(tab)?]).map(drop)
}

use base64::{Engine, engine::general_purpose::STANDARD};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::Write;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};

pub struct Attachment {
    pub(crate) tab: String,
    _checkout: Option<std::fs::File>,
    master: Box<dyn MasterPty + Send>,
    child: Option<Box<dyn portable_pty::Child + Send + Sync>>,
    output: Receiver<Vec<u8>>,
    keys: SyncSender<Vec<u8>>,
    next: u64,
}
fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols: cols.clamp(2, 500),
        rows: rows.clamp(1, 250),
        pixel_width: 0,
        pixel_height: 0,
    }
}
pub fn attach_command(cwd: &Path, tab: &str) -> Result<CommandBuilder, String> {
    let mut command = CommandBuilder::new("tmux");
    command.args(attach(cwd, tab)?);
    command.cwd(cwd);
    command.env("TERM", "xterm-256color");
    command.env("PWD", cwd);
    for var in ["TMUX", "TMUX_PANE"] {
        command.env_remove(var);
    }
    Ok(command)
}

impl Attachment {
    pub fn open(cwd: &Path, tab: &str, cols: u16, rows: u16) -> Result<Self, String> {
        Self::spawn(attach_command(cwd, tab)?, tab, cols, rows, None)
    }

    pub(crate) fn spawn(c: CommandBuilder, tab: &str, cols: u16, rows: u16, checkout: Option<std::fs::File>) -> Result<Self, String> {
        let pair = native_pty_system()
            .openpty(size(cols, rows))
            .map_err(|e| e.to_string())?;
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let child = pair.slave.spawn_command(c).map_err(|e| e.to_string())?;
        let (tx, output) = sync_channel(32);
        let (keys, rx) = sync_channel::<Vec<u8>>(16);
        std::thread::spawn(move || {
            let mut bytes = [0; 16384];
            while let Ok(n) = reader.read(&mut bytes) {
                if n == 0 || tx.send(bytes[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            for data in rx {
                if writer.write_all(&data).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            tab: tab.into(),
            _checkout: checkout,
            master: pair.master,
            child: Some(child),
            keys,
            output,
            next: 0,
        })
    }
    pub fn read(&self, wait_ms: u64) -> Result<(String, bool), String> {
        match self
            .output
            .recv_timeout(std::time::Duration::from_millis(wait_ms.min(1000)))
        {
            Ok(data) => Ok((STANDARD.encode(data), false)),
            Err(RecvTimeoutError::Timeout) => Ok((String::new(), false)),
            Err(RecvTimeoutError::Disconnected) => Ok((String::new(), true)),
        }
    }
    pub fn write(&mut self, seq: u64, data: &str) -> Result<(), String> {
        if seq != self.next || data.len() > 87384 {
            return Err("Invalid input length or sequence".into());
        }
        self.keys
            .try_send(STANDARD.decode(data).map_err(|e| e.to_string())?)
            .map_err(|_| "Terminal input stalled")?;
        self.next += 1;
        Ok(())
    }
    pub fn resize(&mut self, seq: u64, cols: u16, rows: u16) -> Result<(), String> {
        if seq != self.next {
            return Err("Invalid resize sequence".into());
        }
        self.master
            .resize(size(cols, rows))
            .map_err(|e| e.to_string())?;
        self.next += 1;
        Ok(())
    }
}
impl Drop for Attachment {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let _ = child.kill();
        // Never block the request loop while the terminal drains on disconnect.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}
