//! rex, the terminal app, through its `rex` command: a pane is a block (block:<uuid>), in a window
//! (a tab) of a session. A block has a label (its name) but no labels of key=value. `rex` is on
//! PATH, or in Rex's server app.

use std::process::{Command, Stdio};

/// The `rex` command: on PATH, else the one Rex's server app carries.
fn bin() -> String {
    // on another machine, the rex on its PATH
    if !crate::at::At::now().is_here() {
        return "rex".into();
    }
    let on_path = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join("rex")).find(|r| r.is_file()));
    on_path.map_or_else(|| format!("{}/Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex", std::env::var("HOME").unwrap_or_default()), |r| r.to_string_lossy().into_owned())
}

/// Runs rex; its output, or what it said went wrong.
pub fn run(args: &[&str]) -> Result<String, String> {
    let out = crate::at::command(Command::new(bin()).args(args)).stdin(Stdio::null()).output().map_err(|e| format!("rex: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn json(args: &[&str]) -> Result<serde_json::Value, String> {
    serde_json::from_str(&run(args)?).map_err(|e| format!("rex {}: {e}", args[0]))
}

/// A block's method called (`process`, `title`, `size`…); None when the block is gone.
fn call(pane: &str, method: &str) -> Option<serde_json::Value> {
    json(&["block", "call", "-b", pane, method]).ok()
}

/// The words that start argv directly (no shell), kept open once it ends (as tmux's
/// remain-on-exit), the focus left where it is, in `cwd`.
fn started(head: &[&str], cwd: &str, argv: &[String]) -> Vec<String> {
    let mut a: Vec<String> = head.iter().map(|s| s.to_string()).collect();
    a.extend(["-c", cwd, "--focus=false", "--keep-open", "--json", "--shell=none", "--"].map(String::from));
    a.extend(argv.iter().cloned());
    a
}

/// The sessions: id and label each.
fn sessions() -> Vec<(String, String)> {
    try_sessions().unwrap_or_default()
}

fn try_sessions() -> Result<Vec<(String, String)>, String> {
    let s = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    json(&["ls", "--json"]).map(|d| d["sessions"].as_array().into_iter().flatten().map(|x| (s(&x["session_id"]), s(&x["label"]))).collect())
}

/// A command started in a new window `name`: of session `place` (made with it when there is none),
/// or of the session this runs in for "". Its block.
pub fn open(place: &str, name: &str, cwd: &str, argv: &[String]) -> Result<String, String> {
    let a = if place.is_empty() {
        started(&["run", "--label", name], cwd, argv)
    } else if let Some((sid, _)) = sessions().into_iter().find(|(_, l)| l == place) {
        started(&["window", "new", name, "-s", &sid], cwd, argv)
    } else {
        // `new` takes no --focus: it shows nothing in the app
        let mut a = started(&["new", place, "--window", name], cwd, argv);
        a.retain(|w| w != "--focus=false");
        a
    };
    let made = json(&a.iter().map(String::as_str).collect::<Vec<_>>())?;
    made["block_ids"][0].as_str().or(made["initial_windows"][0]["block_ids"][0].as_str()).map(String::from).ok_or_else(|| "rex said no block".into())
}

/// A command started in a new block to the right of `pane`: its id.
pub fn split(pane: &str, cwd: &str, argv: &[String]) -> Result<String, String> {
    let a = started(&["run", "--split=right", "-b", pane], cwd, argv);
    let made = json(&a.iter().map(String::as_str).collect::<Vec<_>>())?;
    made["block_ids"][0].as_str().map(String::from).ok_or_else(|| "rex said no block".into())
}

pub fn focus(pane: &str) -> Result<(), String> {
    run(&["block", "focus", pane]).map(|_| ())
}

pub fn swap(a: &str, b: &str) -> Result<(), String> {
    run(&["swap", a, b]).map(|_| ())
}

pub fn close(pane: &str) {
    let _ = run(&["block", "close", pane]);
}

/// Its screen, and `back` lines above it; with its escapes (vt) when `escapes`. rex prints the
/// whole scrollback: its last screenful (and `back`) kept.
pub fn capture_back(pane: &str, escapes: bool, back: u32) -> Result<String, String> {
    let mut a = vec!["capture", "-b", pane, "--trim"];
    if escapes {
        a.push("--format=vt");
    }
    let all = run(&a)?;
    let rows = call(pane, "size").and_then(|s| s["rows"].as_u64()).unwrap_or(50) as usize;
    let lines: Vec<&str> = all.lines().collect();
    Ok(lines[lines.len().saturating_sub(rows + back as usize)..].iter().map(|l| format!("{l}\n")).collect())
}

/// Presses keys, by tmux's names (rex's are kitty's: ctrl+c, enter, escape).
pub fn keys(pane: &str, keys: &[&str]) -> Result<(), String> {
    let named: Vec<String> = keys.iter().map(|k| crate::kitty::key(k)).collect();
    let mut a = vec!["send-key", "-b", pane];
    a.extend(named.iter().map(String::as_str));
    run(&a).map(|_| ())
}

/// Typed as it is, no Enter after.
pub fn press(pane: &str, text: &str) -> Result<(), String> {
    run(&["send", "-b", pane, text]).map(|_| ())
}

/// Pasted, no Enter after: bracketed when its program asked for that, so a line break is no Enter.
pub fn paste(pane: &str, text: &str) -> Result<(), String> {
    let bracketed = call(pane, "modes").is_some_and(|m| m["modes"].as_array().into_iter().flatten().any(|x| x["name"] == "bracketed_paste" && x["set"] == true));
    if bracketed { press(pane, &format!("\x1b[200~{text}\x1b[201~")) } else { press(pane, text) }
}

/// A message typed into the block's agent and sent: pasted, then Enter.
pub fn say(pane: &str, agent: &str, text: &str) -> Result<(), String> {
    paste(pane, text)?;
    std::thread::sleep(std::time::Duration::from_millis(if agent == "codex" { 400 } else { 80 }));
    keys(pane, &["Enter"])
}

/// Every block of every session: its window by number and label; rex keeps no labels of
/// key=value, so each asked for is "".
pub fn panes(keys: &[&str]) -> Result<Vec<crate::Pane>, String> {
    let s = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let mut all = vec![];
    for (sid, label) in try_sessions()? {
        let Ok(ws) = json(&["window", "ls", "-s", &sid, "--json"]) else { continue };
        let windows = ws["windows"].as_array().cloned().unwrap_or_default();
        let front = windows.iter().find(|w| w["window_id"] == ws["active_window_id"]).map(|w| s(&w["focused_block_id"])).unwrap_or_default();
        let Ok(bs) = json(&["block", "ls", "-s", &sid, "--json"]) else { continue };
        // ponytail: two calls a block for its pid and title; rex events if a listing gets slow
        for b in bs["blocks"].as_array().into_iter().flatten() {
            let id = s(&b["block_id"]);
            let at = windows.iter().position(|w| w["window_id"] == b["window_id"]);
            all.push(crate::Pane {
                place: label.clone(),
                window: at.map_or(0, |i| i as u64 + 1),
                name: at.map(|i| s(&windows[i]["label"])).unwrap_or_default(),
                pid: call(&id, "process").and_then(|p| p["child"]["pid"].as_u64()).unwrap_or(0) as u32,
                title: title(&id).unwrap_or_default(),
                watched: id == front,
                labels: keys.iter().map(|k| (k.to_string(), String::new())).collect(),
                id,
                ..Default::default()
            });
        }
    }
    Ok(all)
}

pub fn title(pane: &str) -> Option<String> {
    call(pane, "title").map(|t| t["title"].as_str().unwrap_or_default().to_string())
}

pub fn there(pane: &str) -> bool {
    run(&["block", "inspect", pane, "--json"]).is_ok()
}

/// Whether its program still runs: a block kept open after it ended has its last exit.
pub fn alive(pane: &str) -> bool {
    call(pane, "process").is_some_and(|p| p["last_exit"].is_null() && !p["child"].is_null())
}

pub fn pid(pane: &str) -> Option<u32> {
    call(pane, "process")?["child"]["pid"].as_u64().map(|p| p as u32)
}

pub fn cwd(pane: &str) -> String {
    call(pane, "process").and_then(|p| p["foreground"]["cwd"].as_str().map(String::from)).unwrap_or_default()
}

/// The rex server's socket, for a sandbox to reach.
pub fn socket() -> String {
    format!("{}/Library/Application Support/rex/server.sock", std::env::var("HOME").unwrap_or_default())
}

#[cfg(test)]
mod tests {
    #[test]
    fn started_directly_and_kept_open() {
        let a = super::started(&["run", "--split=right", "-b", "block:1"], "/w", &["sh".into(), "-c".into(), "x".into()]);
        assert_eq!(a, ["run", "--split=right", "-b", "block:1", "-c", "/w", "--focus=false", "--keep-open", "--json", "--shell=none", "--", "sh", "-c", "x"]);
    }
}
