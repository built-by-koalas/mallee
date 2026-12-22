//! kitty, through its remote control (`kitten @`): a pane is a kitty window, known by its id (7),
//! in a tab of an OS window. Its labels are kitty's user vars (`--var k=v`). It needs
//! `allow_remote_control` (and, from outside kitty, `listen_on`, reached by $KITTY_LISTEN_ON).

use std::process::{Command, Stdio};

/// Runs `kitten @`; its output, or what it said went wrong.
pub fn run(args: &[&str]) -> Result<String, String> {
    let out = crate::at::command(Command::new("kitten").arg("@").args(args)).stdin(Stdio::null()).output().map_err(|e| format!("kitten: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().trim_start_matches("Error: ").to_string())
    }
}

fn id(pane: &str) -> String {
    format!("id:{pane}")
}

/// `launch`'s words: in `cwd`, labelled, held open once its program ends (as tmux's remain-on-exit),
/// the keyboard left where it is; the command last, with no `--` (kitten takes that for one).
fn launch(kind: &[&str], cwd: &str, labels: &[(&str, &str)], argv: &[String]) -> Vec<String> {
    let mut a: Vec<String> = ["launch"].iter().chain(kind).map(|s| s.to_string()).collect();
    a.extend(["--cwd".into(), cwd.into(), "--keep-focus".into(), "--hold".into()]);
    for (k, v) in labels {
        a.extend(["--var".into(), format!("{k}={v}")]);
    }
    a.extend(argv.iter().cloned());
    a
}

/// A command started in a new tab named `name`: its window's id.
pub fn open(name: &str, cwd: &str, labels: &[(&str, &str)], argv: &[String]) -> Result<String, String> {
    let a = launch(&["--type=tab", "--tab-title", name], cwd, labels, argv);
    Ok(run(&a.iter().map(String::as_str).collect::<Vec<_>>())?.trim().to_string())
}

/// A command started in a new window to the right of `pane`, in its tab: its id.
pub fn split(pane: &str, cwd: &str, argv: &[String]) -> Result<String, String> {
    let next = id(pane);
    let a = launch(&["--type=window", "--location=vsplit", "--next-to", &next], cwd, &[], argv);
    Ok(run(&a.iter().map(String::as_str).collect::<Vec<_>>())?.trim().to_string())
}

pub fn focus(pane: &str) -> Result<(), String> {
    run(&["focus-window", "--match", &id(pane)]).map(|_| ())
}

pub fn close(pane: &str) {
    let _ = run(&["close-window", "--match", &id(pane)]);
}

/// Its screen, or `back` lines above it too; with its colours' escapes when `escapes`.
pub fn capture_back(pane: &str, escapes: bool, back: u32) -> Result<String, String> {
    let p = id(pane);
    let mut screen = vec!["get-text", "--match", &p];
    if escapes {
        screen.push("--ansi");
    }
    if back == 0 {
        return run(&screen);
    }
    let rows = run(&screen)?.lines().count();
    let all = run(&[&screen[..], &["--extent", "all"]].concat())?;
    let lines: Vec<&str> = all.lines().collect();
    Ok(lines[lines.len().saturating_sub(rows + back as usize)..].iter().map(|l| format!("{l}\n")).collect())
}

/// tmux's key names (Enter, Escape, C-c, S-Left, BTab) as kitty's (enter, escape, ctrl+c, shift+left, shift+tab).
pub(crate) fn key(k: &str) -> String {
    match k {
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

pub fn keys(pane: &str, keys: &[&str]) -> Result<(), String> {
    let named: Vec<String> = keys.iter().map(|k| key(k)).collect();
    let p = id(pane);
    let mut a = vec!["send-key", "--match", &p];
    a.extend(named.iter().map(String::as_str));
    run(&a).map(|_| ())
}

/// Typed as it is, no Enter after.
pub fn press(pane: &str, text: &str) -> Result<(), String> {
    run(&["send-text", "--match", &id(pane), "--", text]).map(|_| ())
}

/// Pasted (bracketed, so a line break in it is no Enter), no Enter after.
pub fn paste(pane: &str, text: &str) -> Result<(), String> {
    run(&["send-text", "--match", &id(pane), "--bracketed-paste", "enable", "--", text]).map(|_| ())
}

/// A message typed into the window's agent and sent: pasted, then Enter.
pub fn say(pane: &str, agent: &str, text: &str) -> Result<(), String> {
    paste(pane, text)?;
    // a moment for the paste to land before Enter submits it
    std::thread::sleep(std::time::Duration::from_millis(if agent == "codex" { 400 } else { 80 }));
    keys(pane, &["Enter"])
}

/// Every window kitty has, as `ls` says them.
fn windows() -> Result<Vec<serde_json::Value>, String> {
    let doc: serde_json::Value = serde_json::from_str(&run(&["ls"])?).map_err(|e| format!("kitten @ ls: {e}"))?;
    let mut all = vec![];
    for os in doc.as_array().into_iter().flatten() {
        for (i, tab) in os["tabs"].as_array().into_iter().flatten().enumerate() {
            for w in tab["windows"].as_array().into_iter().flatten() {
                let mut w = w.clone();
                w["tab_index"] = (i + 1).into();
                w["tab_title"] = tab["title"].clone();
                w["tab_active"] = tab["is_active"].clone();
                all.push(w);
            }
        }
    }
    Ok(all)
}

fn window(pane: &str) -> Option<serde_json::Value> {
    // (its id is a number there)
    windows().ok()?.into_iter().find(|w| w["id"].to_string() == pane)
}

/// Every window, with the labels `keys` read: its tab is its window, by number and title.
pub fn panes(keys: &[&str]) -> Result<Vec<crate::Pane>, String> {
    let s = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    Ok(windows()?
        .iter()
        .map(|w| crate::Pane {
            id: w["id"].to_string(),
            place: String::new(),
            window: w["tab_index"].as_u64().unwrap_or(0),
            pid: w["pid"].as_u64().unwrap_or(0) as u32,
            cwd: s(&w["cwd"]),
            alive: None,
            name: s(&w["tab_title"]),
            title: s(&w["title"]),
            watched: w["is_focused"] == true,
            labels: keys.iter().map(|k| (k.to_string(), s(&w["user_vars"][*k]))).collect(),
        })
        .collect())
}

/// Labels a window: its user var `key` is `value` ("" takes it off).
pub fn label(pane: &str, key: &str, value: &str) -> Result<(), String> {
    let kv = if value.is_empty() { key.to_string() } else { format!("{key}={value}") };
    run(&["set-user-vars", "--match", &id(pane), &kv]).map(|_| ())
}

pub fn labelled(pane: &str, key: &str) -> String {
    window(pane).and_then(|w| w["user_vars"][key].as_str().map(String::from)).unwrap_or_default()
}

pub fn title(pane: &str) -> Option<String> {
    window(pane).map(|w| w["title"].as_str().unwrap_or_default().to_string())
}

pub fn there(pane: &str) -> bool {
    window(pane).is_some()
}

/// Whether its program still runs: once it ends, a window held open (--hold) is a login shell
/// (-zsh) at its prompt.
// ponytail: told by the shell kitty holds it with; a window opened as a login shell at its prompt reads as ended too
pub fn alive(pane: &str) -> bool {
    window(pane).is_some_and(|w| !(w["at_prompt"] == true && w["foreground_processes"].as_array().into_iter().flatten().all(|p| p["cmdline"][0].as_str().unwrap_or_default().starts_with('-'))))
}

pub fn pid(pane: &str) -> Option<u32> {
    window(pane)?["pid"].as_u64().map(|p| p as u32)
}

pub fn cwd(pane: &str) -> String {
    window(pane).and_then(|w| w["cwd"].as_str().map(String::from)).unwrap_or_default()
}

/// kitty's socket, from $KITTY_LISTEN_ON (unix:<path>); None when it is not listening.
pub fn socket() -> Option<String> {
    std::env::var("KITTY_LISTEN_ON").ok().and_then(|l| l.strip_prefix("unix:").map(String::from))
}

#[cfg(test)]
mod tests {
    #[test]
    fn tmux_key_names_become_kittys_and_launch_says_no_dashes() {
        let k = |s| super::key(s);
        assert_eq!([k("Enter"), k("Escape"), k("C-c"), k("S-Left"), k("BTab"), k("Down"), k("1")], ["enter", "escape", "ctrl+c", "shift+left", "shift+tab", "down", "1"]);
        let a = super::launch(&["--type=tab"], "/w", &[("role", "main")], &["sh".into(), "-c".into(), "x".into()]);
        assert_eq!(a, ["launch", "--type=tab", "--cwd", "/w", "--keep-focus", "--hold", "--var", "role=main", "sh", "-c", "x"]);
    }
}
