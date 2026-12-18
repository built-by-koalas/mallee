//! herdr-core's terminals, through its `hc` command: what Herdr's window shows. A terminal is known
//! by its address (t5f) and carries labels (key=value). hc keeps a terminal whose program ended
//! until it is removed, as tmux's remain-on-exit does.

use std::process::{Command, Stdio};

/// Runs hc; its output, or what it said went wrong.
pub fn run(args: &[&str]) -> Result<String, String> {
    let out = crate::at::command(Command::new("hc").args(args)).stdin(Stdio::null()).output().map_err(|e| format!("hc: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// A terminal as hc says it (`hc get --json`): address, pid, state, title, labels, cwd, foreground,
/// status; None when there is none.
pub fn get(t: &str) -> Option<serde_json::Value> {
    match api("terminal.get", serde_json::json!({"terminal": t})) {
        Some(said) => said.ok(),
        None => serde_json::from_str(&run(&["get", t, "--json"]).ok()?).ok(),
    }
}

/// A method of Herdr's API asked over the one connection this process keeps (opened at the first ask,
/// again once it is lost): its result, or the error it said; None when hc cannot be reached that way.
pub fn api(method: &str, params: serde_json::Value) -> Option<Result<serde_json::Value, String>> {
    static KEPT: std::sync::Mutex<Option<Connection>> = std::sync::Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    for _ in 0..2 {
        if kept.is_none() {
            *kept = Connection::open();
        }
        match kept.as_mut()?.call(method, &params) {
            Some(said) => return Some(said),
            // lost (hc's server restarted): opened again, once
            None => *kept = None,
        }
    }
    None
}

/// hc's server socket, for a sandbox to reach.
pub fn socket() -> String {
    std::env::var("HC_TERMINAL_SOCKET").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| format!("{}/.local/state/herdr-core/default/default.sock", std::env::var("HOME").unwrap_or_default()))
}

/// Starts a command in a new terminal in `cwd`, labelled (key=value each): its address. Its parent
/// is the terminal it is started from, so Herdr nests it there; it outlives it, and says nothing
/// itself (what runs in it says what it does).
pub fn open(cwd: &str, labels: &[String], argv: &[String]) -> Result<String, String> {
    let mut args = vec!["run", "--bg", "--json", "--outlive-parent", "--no-notify", "--cwd", cwd];
    for l in labels {
        args.extend(["--label", l.as_str()]);
    }
    args.push("--");
    args.extend(argv.iter().map(String::as_str));
    let out: serde_json::Value = serde_json::from_str(&run(&args)?).map_err(|e| format!("hc run: {e}"))?;
    out["address"].as_str().map(String::from).ok_or_else(|| "hc run said no address".into())
}

/// The terminals whose program still runs or waits, with the labels `keys` read: those labelled
/// `only` (key, value), else every one, one get each.
pub fn panes(only: Option<(&str, &str)>, keys: &[&str]) -> Result<Vec<crate::Pane>, String> {
    // the API's list says each terminal whole, its labels too; `hc ls` does not, so through it one get a terminal
    let labels: serde_json::Map<String, serde_json::Value> = only.map(|(k, v)| (k.to_string(), serde_json::json!(v))).into_iter().collect();
    let list = match api("terminal.list", serde_json::json!({"all": true, "labels": labels})) {
        Some(said) => said?,
        None => {
            let filter = only.map(|(k, v)| format!("{k}={v}"));
            let mut args = vec!["ls", "--all", "--json"];
            if let Some(f) = &filter {
                args.extend(["--label", f.as_str()]);
            }
            serde_json::from_str(&run(&args)?).map_err(|e| format!("hc ls: {e}"))?
        }
    };
    // a finished terminal's program ended: not one to join
    Ok(list["terminals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["state"] != "finished")
        .filter_map(|t| if t["labels"].is_object() { Some(t.clone()) } else { get(t["address"].as_str()?) })
        .map(|v| crate::Pane {
            id: v["address"].as_str().unwrap_or_default().into(),
            pid: v["pid"].as_u64().unwrap_or(0) as u32,
            name: v["name"].as_str().unwrap_or_default().into(),
            title: v["title"].as_str().unwrap_or_default().into(),
            // ponytail: hc does not say who is looking at a terminal; none is, as far as this knows
            watched: false,
            labels: keys.iter().map(|k| (k.to_string(), v["labels"][*k].as_str().unwrap_or_default().to_string())).collect(),
            ..Default::default()
        })
        .collect())
}

/// Labels a terminal: its `key` is `value` ("" takes it off).
pub fn label(t: &str, key: &str, value: &str) {
    if api("terminal.label", serde_json::json!({"terminal": t, "labels": {key: value}})).is_none() {
        let _ = run(&["label", t, &format!("{key}={value}")]);
    }
}

/// A terminal's label, "" when it has none.
pub fn labelled(t: &str, key: &str) -> String {
    get(t).map(|v| v["labels"][key].as_str().unwrap_or_default().to_string()).unwrap_or_default()
}

pub fn capture(t: &str) -> String {
    match api("terminal.read", serde_json::json!({"terminal": t})) {
        Some(said) => said.ok().and_then(|r| r["text"].as_str().map(String::from)).unwrap_or_default(),
        None => run(&["read", t]).unwrap_or_default(),
    }
}

/// tmux's key names (Enter, Escape, C-c, S-Left, BTab, Down) as hc's (enter, esc, ctrl+c, shift+left, shift+tab, down).
fn key(k: &str) -> String {
    match k {
        "Escape" => "esc".into(),
        "BTab" => "shift+tab".into(),
        "BSpace" => "backspace".into(),
        _ if k.chars().count() == 1 => k.into(),
        _ => match k.split_once('-') {
            Some(("C", rest)) => format!("ctrl+{}", key(rest)),
            Some(("S", rest)) => format!("shift+{}", key(rest)),
            Some(("M", rest)) => format!("alt+{}", key(rest)),
            _ => k.to_lowercase(),
        },
    }
}

/// Presses keys, by tmux's names.
pub fn keys(t: &str, keys: &[&str]) -> Result<(), String> {
    let named: Vec<String> = keys.iter().map(|k| key(k)).collect();
    let mut args = vec!["keys", t];
    args.extend(named.iter().map(String::as_str));
    run(&args).map(|_| ())
}

/// Types a message into the terminal's agent and sends it; claude's vim prompt put in INSERT first.
pub fn say(t: &str, agent: &str, text: &str) -> Result<(), String> {
    if agent == "claude" && crate::tmux::claude_vim() && !capture(t).contains("-- INSERT --") {
        keys(t, &["i"])?;
    }
    // ponytail: an image's path goes in with the words, where tmux pastes it alone first so claude
    // and codex attach it; hc's send always presses Enter after its paste.
    // The words are a person's, typed through this: sent as from no terminal, hc does not tag them <hc from=…>
    let out = crate::at::command(Command::new("hc").args(["send", t, text]).env_remove("HC_TERMINAL_ID")).stdin(Stdio::null()).output().map_err(|e| format!("hc: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// Ends the terminal's program and removes it.
pub fn close(t: &str) {
    let _ = run(&["kill", t]);
    let _ = run(&["rm", t]);
}

pub fn alive(t: &str) -> bool {
    get(t).is_some_and(|v| v["state"] == "live")
}

pub fn there(t: &str) -> bool {
    get(t).is_some()
}

/// The folder its program is in, else the terminal's; "" when it cannot say.
pub fn cwd(t: &str) -> String {
    get(t).and_then(|v| v["foreground"]["cwd"].as_str().or(v["cwd"].as_str()).map(String::from)).unwrap_or_default()
}

/// Why hc's server cannot be reached from here, when a sandbox shuts it out.
pub fn shut_out() -> Option<String> {
    run(&["server", "status"]).err().filter(|e| e.contains("Operation not permitted") || e.contains("Permission denied"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn tmux_key_names_become_hcs() {
        let k = |s| super::key(s);
        assert_eq!([k("Enter"), k("Escape"), k("C-c"), k("S-Left"), k("BTab"), k("Down"), k("1"), k("t")], ["enter", "esc", "ctrl+c", "shift+left", "shift+tab", "down", "1", "t"]);
    }
}

/// Herdr's API over one connection kept open: its socket here (the JSON-RPC `hc connect` speaks, with no
/// program started: one is seconds under load, as macOS checks each), else one `hc connect` (on another
/// machine, or a Herdr whose socket is not where it is looked for). A terminal is read again and again
/// without starting hc each time (a screen watched is read several times a second).
pub struct Connection {
    to: Box<dyn std::io::Write + Send>,
    from: std::io::BufReader<Box<dyn std::io::Read + Send>>,
    child: Option<std::process::Child>,
    asked: u64,
}


impl Connection {
    pub fn open() -> Option<Connection> {
        if crate::at::At::now().is_here()
            && let Ok(stream) = std::os::unix::net::UnixStream::connect(socket())
        {
            // a Herdr that took the ask and never answers is given up on, not waited for by every caller
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok()?;
            let from = stream.try_clone().ok()?;
            return Some(Connection { to: Box::new(stream), from: std::io::BufReader::new(Box::new(from)), child: None, asked: 0 });
        }
        let mut child = crate::at::command(Command::new("hc").arg("connect")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let to = child.stdin.take()?;
        let from = child.stdout.take()?;
        Some(Connection { to: Box::new(to), from: std::io::BufReader::new(Box::new(from)), child: Some(child), asked: 0 })
    }

    /// Its screen, as `hc read` prints it; None when the connection or the terminal is gone.
    pub fn read(&mut self, t: &str) -> Option<String> {
        self.call("terminal.read", &serde_json::json!({"terminal": t}))?.ok()?["text"].as_str().map(String::from)
    }

    /// A method asked: its result, or the error it said; None when the connection is gone.
    pub fn call(&mut self, method: &str, params: &serde_json::Value) -> Option<Result<serde_json::Value, String>> {
        use std::io::{BufRead, Write};
        self.asked += 1;
        let ask = serde_json::json!({"jsonrpc": "2.0", "id": self.asked, "method": method, "params": params});
        writeln!(self.to, "{ask}").ok()?;
        self.to.flush().ok()?;
        // its answer, past any notification
        loop {
            let mut line = String::new();
            if self.from.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let said: serde_json::Value = serde_json::from_str(&line).ok()?;
            if said["id"] == self.asked {
                return Some(match said.get("result") {
                    Some(r) => Ok(r.clone()),
                    None => Err(said["error"]["message"].as_str().unwrap_or("hc said no").to_string()),
                });
            }
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(c) = self.child.as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
