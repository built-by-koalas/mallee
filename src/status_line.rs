//! `mallee status-line`: mallee's own line in front of claude's. claude tells its limits and how much it can hold to its
//! status line alone, so a claude started here is given one that keeps those numbers (`usage::keep_line`) and hands all of it
//! on to the person's own. Given as it starts, never written into anybody's settings.

use crate::kept;
use serde_json::{Value, json};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

const LIST: &str = "status-line";

/// On unless turned off.
fn on() -> bool { !kept::ids(LIST).iter().any(|l| l == "off") }

/// `mallee status-line`: what claude gives it, kept and passed on. `on` and `off`: whether claudes started from then on get it.
pub fn run(args: &[String]) -> Result<(), String> {
    match args {
        [] if std::io::stdin().is_terminal() => println!("mallee reads claude's limits from its status line: {}. mallee status-line on|off", if on() { "on" } else { "off" }),
        [] => {
            let mut given = vec![];
            let _ = std::io::stdin().lock().read_to_end(&mut given);
            // the person's own first: it waits for nothing of ours. (It may read nothing: that is no fault)
            let _ = std::io::stdout().lock().write_all(&given);
            if on() { let _ = mallee_threads::usage::keep_line(&given); }
        }
        [word] if word == "on" || word == "off" => kept::keep_ids(LIST, std::slice::from_ref(word))?,
        _ => return Err("mallee status-line [on|off]".into()),
    }
    Ok(())
}

/// A claude's command with mallee's line in it. Any other command stays as it is: one on another machine or without a screen
/// begins with ssh or sh, and one with settings of its own keeps them, for claude's docs don't say what two of them do.
pub(crate) fn given(argv: Vec<String>, cwd: &str) -> Vec<String> {
    if !on() { return argv; }
    let user = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".claude")));
    with(argv, Path::new(cwd), user.as_deref())
}

fn with(mut argv: Vec<String>, cwd: &Path, user: Option<&Path>) -> Vec<String> {
    let Some(at) = argv.iter().position(|w| w != "env" && !w.contains('=')).filter(|at| argv[*at] == "claude") else { return argv };
    let end = argv.iter().position(|w| w == "--").unwrap_or(argv.len());
    if argv[at..end].iter().any(|w| w == "--settings" || w.starts_with("--settings=")) { return argv; }
    let settings = json!({ "statusLine": line(own(cwd, user)) }).to_string();
    argv.splice(end..end, ["--settings".to_string(), settings]);
    argv
}

/// The person's own status line, where claude would take it from: the folder's local settings, the folder's, then theirs.
/// Nothing else is taken from these files.
// ponytail: read as claude starts; one changed after that shows at the next start
fn own(cwd: &Path, user: Option<&Path>) -> Option<Value> {
    let project = cwd.join(".claude");
    [Some(project.join("settings.local.json")), Some(project.join("settings.json")), user.map(|u| u.join("settings.json"))].into_iter().flatten()
        .find_map(|file| serde_json::from_slice::<Value>(&std::fs::read(file).ok()?).ok()?.get_mut("statusLine").map(Value::take))
        .filter(|l| l["command"].is_string())
}

/// mallee's line before this one, whose other settings (its padding, how often it runs) stay. Theirs runs in claude's own
/// shell as it always does; without mallee it is given what claude says all the same.
fn line(own: Option<Value>) -> Value {
    let Some(mut own) = own else { return json!({"type": "command", "command": "mallee status-line >/dev/null"}) };
    own["command"] = format!("{{ mallee status-line 2>/dev/null || cat; }} | {{ {}\n}}", own["command"].as_str().unwrap_or_default()).into();
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> { line.split(' ').map(String::from).collect() }

    #[test]
    fn only_a_claude_started_here_is_given_the_line() {
        let dir = tempfile::tempdir().unwrap();
        let with = |line: &str| with(words(line), dir.path(), None);
        let given = with("env MALLEE_KOALA_PROJECT=/src/shop claude --resume a -- --settings");
        assert_eq!((given[..6].join(" "), given[7..].join(" ")), ("env MALLEE_KOALA_PROJECT=/src/shop claude --resume a --settings".into(), "-- --settings".into()));
        assert_eq!(serde_json::from_str::<Value>(&given[6]).unwrap(), json!({"statusLine": {"type": "command", "command": "mallee status-line >/dev/null"}}));
        for other in ["ssh box claude", "sh -c claude", "codex --no-daemon", "claude --settings {}", "claude --settings={}"] { assert_eq!(with(other), words(other)); }
    }

    #[test]
    fn the_persons_own_line_is_the_one_claude_would_take_and_keeps_its_settings() {
        let dir = tempfile::tempdir().unwrap();
        let (user, shop) = (dir.path().join("user"), dir.path().join("shop"));
        let write = |file: PathBuf, v: Value| { std::fs::create_dir_all(file.parent().unwrap()).unwrap(); std::fs::write(file, v.to_string()).unwrap(); };
        let command = |c: &str| json!({"env": {"KEY": "not ours"}, "statusLine": {"type": "command", "command": c, "padding": 2, "refreshInterval": 5}});
        assert_eq!(own(&shop, Some(&user)), None);
        write(user.join("settings.json"), command("theirs"));
        assert_eq!(own(&shop, Some(&user)).unwrap()["command"], "theirs");
        write(shop.join(".claude/settings.json"), command("the shop's"));
        assert_eq!(own(&shop, Some(&user)).unwrap()["command"], "the shop's");
        write(shop.join(".claude/settings.local.json"), command("here only"));
        let l = line(own(&shop, Some(&user)));
        assert_eq!((&l["padding"], &l["refreshInterval"], l.as_object().unwrap().len()), (&json!(2), &json!(5), 4));
        assert!(l["command"].as_str().unwrap().contains("here only") && !l.to_string().contains("not ours"));
    }

    #[test]
    fn the_persons_own_line_runs_as_before_with_and_without_mallee() {
        let dir = tempfile::tempdir().unwrap();
        let bin = |name: &str, text: &str| {
            use std::os::unix::fs::PermissionsExt;
            let folder = dir.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("mallee"), text).unwrap();
            std::fs::set_permissions(folder.join("mallee"), std::fs::Permissions::from_mode(0o755)).unwrap();
            folder
        };
        // one that passes on, and a machine that has none
        let (there, none) = (bin("there", "#!/bin/sh\ncat\n"), dir.path().join("none"));
        let run = |own: &str, first: &Path| {
            let command = line(Some(json!({"type": "command", "command": own})))["command"].as_str().unwrap().to_string();
            let mut child = std::process::Command::new("/bin/sh").args(["-c", &command]).env("PATH", format!("{}:/usr/bin:/bin", first.display()))
                .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(b"{\"a\":1}").unwrap();
            let out = child.wait_with_output().unwrap();
            (String::from_utf8(out.stdout).unwrap(), out.status.code())
        };
        for first in [&there, &none] {
            assert_eq!(run("cat", first), ("{\"a\":1}".into(), Some(0)));
            // two rows, a remark at its end, and one that reads nothing
            assert_eq!(run("cat; echo; echo \"it's shop\" # mine", first), ("{\"a\":1}\nit's shop\n".into(), Some(0)));
            assert_eq!(run("printf x", first).0, "x");
            // one that fails still fails: claude then shows nothing, as before
            assert_eq!(run("exit 3", first).1, Some(3));
        }
    }
}
