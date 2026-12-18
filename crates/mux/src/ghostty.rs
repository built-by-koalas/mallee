//! Ghostty, through its AppleScript dictionary (macOS, `macos-applescript`, on by default): a pane is
//! a terminal, known by its id, in a tab of a window. It opens, splits, focuses and closes terminals,
//! types into them and presses keys, and says their title and folder; it cannot read a terminal's
//! screen, swap two, or keep labels, and says no pid.

use std::process::{Command, Stdio};

/// Runs an AppleScript; what it returned, or what went wrong.
fn run(script: &str) -> Result<String, String> {
    let out = crate::at::command(Command::new("osascript").args(["-e", script])).stdin(Stdio::null()).output().map_err(|e| format!("osascript: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string())
    } else {
        Err(format!("ghostty: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// A string as AppleScript writes one.
fn string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A script told to Ghostty.
fn tell(body: &str) -> String {
    format!("tell application \"Ghostty\"\n{body}\nend tell")
}

fn terminal(pane: &str) -> String {
    format!("terminal id {}", string(pane))
}

/// The lines that make `cfg`: argv run (a shell line, as Ghostty takes its command) in `cwd`, its
/// screen kept once it ends (as tmux's remain-on-exit).
fn configured(cwd: &str, argv: &[String]) -> String {
    let line = argv.iter().map(|w| crate::quote(w)).collect::<Vec<_>>().join(" ");
    format!("set cfg to new surface configuration\nset command of cfg to {}\nset initial working directory of cfg to {}\nset wait after command of cfg to true", string(&line), string(cwd))
}

fn open_script(cwd: &str, argv: &[String]) -> String {
    tell(&format!(
        "{}\nif (count of windows) is 0 then\nset t to selected tab of (new window with configuration cfg)\nelse\nset t to new tab in front window with configuration cfg\nend if\nreturn id of focused terminal of t",
        configured(cwd, argv)
    ))
}

/// A command started in a new tab of the front window (a new window when there is none): its
/// terminal's id. Ghostty names a tab after its title; it takes no name.
pub fn open(cwd: &str, argv: &[String]) -> Result<String, String> {
    run(&open_script(cwd, argv))
}

fn split_script(pane: &str, cwd: &str, argv: &[String]) -> String {
    tell(&format!("{}\nreturn id of (split {} direction right with configuration cfg)", configured(cwd, argv), terminal(pane)))
}

/// A command started in a new terminal to the right of `pane`: its id.
pub fn split(pane: &str, cwd: &str, argv: &[String]) -> Result<String, String> {
    run(&split_script(pane, cwd, argv))
}

pub fn focus(pane: &str) -> Result<(), String> {
    run(&tell(&format!("focus {}", terminal(pane)))).map(|_| ())
}

pub fn close(pane: &str) {
    let _ = run(&tell(&format!("close {}", terminal(pane))));
}

/// A tmux key name (Enter, Escape, C-c, S-Left, BTab, Down) as Ghostty's key and its modifiers.
fn key(k: &str) -> (String, Vec<&'static str>) {
    let (mods, rest) = match k.split_once('-').filter(|(m, r)| m.len() == 1 && !r.is_empty()) {
        Some(("C", r)) => (vec!["control"], r),
        Some(("S", r)) => (vec!["shift"], r),
        Some(("M", r)) => (vec!["option"], r),
        _ => (vec![], k),
    };
    let name = match rest {
        "Up" | "Down" | "Left" | "Right" => format!("arrow_{}", rest.to_lowercase()),
        "BTab" => return ("tab".into(), vec!["shift"]),
        "BSpace" => "backspace".into(),
        "PageUp" | "PPage" => "page_up".into(),
        "PageDown" | "NPage" => "page_down".into(),
        _ => rest.to_lowercase(),
    };
    (name, mods)
}

fn keys_script(pane: &str, keys: &[&str]) -> String {
    let lines: Vec<String> = keys
        .iter()
        .map(|k| {
            let (name, mods) = key(k);
            let with = if mods.is_empty() { String::new() } else { format!(" modifiers {}", string(&mods.join(","))) };
            format!("send key {}{with} to {}", string(&name), terminal(pane))
        })
        .collect();
    tell(&lines.join("\n"))
}

pub fn keys(pane: &str, keys: &[&str]) -> Result<(), String> {
    run(&keys_script(pane, keys)).map(|_| ())
}

/// Typed in as a paste (bracketed where its program asked for that), no Enter after.
pub fn paste(pane: &str, text: &str) -> Result<(), String> {
    run(&tell(&format!("input text {} to {}", string(text), terminal(pane)))).map(|_| ())
}

/// A message typed into the terminal's agent and sent: pasted, then Enter.
pub fn say(pane: &str, agent: &str, text: &str) -> Result<(), String> {
    paste(pane, text)?;
    std::thread::sleep(std::time::Duration::from_millis(if agent == "codex" { 400 } else { 80 }));
    keys(pane, &["Enter"])
}

/// Every terminal: a line each, its id, its tab's number and whether that tab is in front, its
/// title and its folder, between tabs.
const LS: &str = "set out to \"\"
repeat with w in windows
repeat with t in tabs of w
repeat with x in terminals of t
set out to out & (id of x) & tab & (index of t) & tab & (selected of t) & tab & (name of x) & tab & (working directory of x) & linefeed
end repeat
end repeat
end repeat
return out";

fn listed(out: &str) -> Vec<crate::Pane> {
    out.lines()
        .filter_map(|l| {
            let [id, index, selected, title, cwd] = l.splitn(5, '\t').collect::<Vec<_>>()[..] else { return None };
            Some(crate::Pane { id: id.into(), place: cwd.into(), window: index.parse().unwrap_or(0), title: title.into(), watched: selected == "true", ..Default::default() })
        })
        .collect()
}

/// Every terminal; `place` is its folder, as Ghostty keeps no session. Labels it has none: each
/// asked for is "".
pub fn panes(keys: &[&str]) -> Result<Vec<crate::Pane>, String> {
    let mut all = listed(&run(&tell(LS))?);
    for p in &mut all {
        p.labels = keys.iter().map(|k| (k.to_string(), String::new())).collect();
    }
    Ok(all)
}

fn one(pane: &str) -> Option<crate::Pane> {
    listed(&run(&tell(LS)).ok()?).into_iter().find(|p| p.id == pane)
}

pub fn title(pane: &str) -> Option<String> {
    one(pane).map(|p| p.title)
}

pub fn there(pane: &str) -> bool {
    one(pane).is_some()
}

pub fn cwd(pane: &str) -> String {
    one(pane).map(|p| p.place).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_said_as_ghostty_takes_them() {
        assert_eq!(string(r#"say "hi" \ there"#), r#""say \"hi\" \\ there""#);
        let s = split_script("T-1", "/w", &["sh".into(), "-c".into(), "echo it's".into()]);
        assert!(s.contains("set command of cfg to \"sh -c 'echo it'\\\\''s'\""), "{s}");
        assert!(s.contains("set initial working directory of cfg to \"/w\"") && s.contains("wait after command of cfg to true"));
        assert!(s.contains("return id of (split terminal id \"T-1\" direction right with configuration cfg)"));
        assert!(open_script("/w", &["cat".into()]).contains("new tab in front window with configuration cfg"));
        assert_eq!(
            keys_script("T", &["Enter", "C-c", "BTab", "Down", "2"]),
            tell("send key \"enter\" to terminal id \"T\"\nsend key \"c\" modifiers \"control\" to terminal id \"T\"\nsend key \"tab\" modifiers \"shift\" to terminal id \"T\"\nsend key \"arrow_down\" to terminal id \"T\"\nsend key \"2\" to terminal id \"T\"")
        );
        let ps = listed("A1\t2\ttrue\t✳ Fix it\t/src/shop\nbad line\n");
        assert_eq!((ps.len(), ps[0].id.as_str(), ps[0].window, ps[0].watched, ps[0].title.as_str(), ps[0].place.as_str()), (1, "A1", 2, true, "✳ Fix it", "/src/shop"));
    }
}
