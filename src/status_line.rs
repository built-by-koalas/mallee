//! `mallee status-line`: mallee's own line in front of claude's. claude tells its limits and how much it can hold to its
//! status line alone, so a claude started here is given one that keeps those numbers (`usage::keep_line`) and hands all of it
//! on to the person's own. Given as it starts, in a file of mallee's own, never written into anybody's settings.

use crate::kept;
use serde_json::{Value, json};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LIST: &str = "status-line";
const DIR: &str = "claude-line";
/// Not started in that folder for so long: its file goes.
const OLD: Duration = Duration::from_secs(30 * 86_400);

/// What the person said of it. None, nothing yet: only a claude that shows a status line of their own is given mallee's, for
/// what claude makes of the row under its box with a line that prints nothing is not known.
fn said() -> Option<bool> { kept::ids(LIST).iter().find_map(|l| match l.as_str() { "on" => Some(true), "off" => Some(false), _ => None }) }

/// Where claude keeps the person's settings.
fn user() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".claude")))
}

/// What the usage page says under claude's limits, where they are told only once one is reached and the person has not said
/// they want that.
pub fn hint() -> Option<&'static str> {
    (said().is_none() && own(Path::new(""), user().as_deref()).is_none()).then_some("claude's limits before they're reached: mallee status-line on")
}

/// `mallee status-line`: what claude gives it, kept and passed on. `on` and `off`: whether claudes started from then on get it.
pub fn run(args: &[String]) -> Result<(), String> {
    match args {
        [] if std::io::stdin().is_terminal() => println!("mallee reads claude's limits from its status line: {}. mallee status-line on|off", match said() { Some(true) => "on", Some(false) => "off", None => "only where you have one of your own" }),
        [] => {
            let mut given = vec![];
            let _ = std::io::stdin().lock().read_to_end(&mut given);
            // the person's own first, though one that reads to the end waits for the small file kept below. (It may read
            // nothing: that is no fault)
            let _ = std::io::stdout().lock().write_all(&given);
            if said() != Some(false) { let _ = mallee_threads::usage::keep_line(&given); }
        }
        [word] if word == "on" || word == "off" => {
            kept::keep_ids(LIST, std::slice::from_ref(word))?;
            // (off, no start clears them any more)
            if word == "off" { clear(&crate::config_file(DIR), Duration::ZERO); }
        }
        _ => return Err("mallee status-line [on|off]".into()),
    }
    Ok(())
}

/// A claude's command with mallee's line in it. Any other command stays as it is: one on another machine or without a screen
/// begins with ssh or sh, and one with settings of its own keeps them, for claude's docs don't say what two of them do.
pub(crate) fn given(argv: Vec<String>, cwd: &str) -> Vec<String> {
    let said = said();
    let user = user();
    let observer = (argv.iter().any(|a| a == "claude") && crate::web::current_layout()["new_layout"] == true)
        .then(|| crate::executable().ok()).flatten();
    if said == Some(false) && observer.is_none() { return argv; }
    with(argv, Path::new(cwd), user.as_deref(), said, observer.as_deref(), |settings| {
        let whose = format!("{cwd}\0{}", user.as_deref().unwrap_or(Path::new("")).display());
        keep(&crate::local_http::private(DIR)?, &whose, settings)
    })
}

/// The file claude reads its line from: the person's own command stands in it, which can hold a key, and everybody on this
/// computer sees a program's arguments. One for each folder a claude is started in, written anew each time.
fn keep(dir: &Path, whose: &str, settings: &str) -> std::io::Result<PathBuf> {
    use sha2::{Digest, Sha256};
    clear(dir, OLD);
    let name = crate::hex(&Sha256::digest(whose));
    // whole, then in its place. (0600: tempfile's own)
    let mut tmp = tempfile::Builder::new().prefix(".line-").tempfile_in(dir)?;
    tmp.write_all(settings.as_bytes())?;
    let file = dir.join(name + ".json");
    tmp.persist(&file).map_err(|e| e.error)?;
    Ok(file)
}

/// Those written longer ago than this go, for a key can stand in them; not while a claude that was given one runs, which can be
/// long: its file stands in its arguments. Where those can't be read nothing goes.
fn clear(dir: &Path, older: Duration) {
    // (named by a hash: nothing else that lies there is ours. And not by what is in it: a name is seen by all)
    let ours = |f: &std::fs::DirEntry| f.file_name().to_str().is_some_and(|n| n.starts_with(".line-") || n.strip_suffix(".json").is_some_and(|n| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit())));
    let old = |f: &std::fs::DirEntry| f.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|t| t >= older);
    let done: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|f| ours(f) && old(f)).collect();
    if !done.is_empty() && let Some(running) = running() {
        for f in done.iter().filter(|f| !running.contains(&*f.file_name().to_string_lossy())) { let _ = std::fs::remove_file(f.path()); }
    }
}

/// The arguments of all that runs here.
fn running() -> Option<String> {
    let out = std::process::Command::new("ps").args(["-A", "-ww", "-o", "args="]).stdin(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `without`: also where the person has no line of their own.
fn with(mut argv: Vec<String>, cwd: &Path, user: Option<&Path>, said: Option<bool>, observer: Option<&Path>, keep: impl FnOnce(&str) -> std::io::Result<PathBuf>) -> Vec<String> {
    let Some(at) = argv.iter().position(|w| w != "env" && !w.contains('=')).filter(|at| argv[*at] == "claude") else { return argv };
    let end = argv.iter().position(|w| w == "--").unwrap_or(argv.len());
    if argv[at..end].iter().any(|w| w == "--settings" || w.starts_with("--settings=")) { return argv; }
    let own = own(cwd, user);
    let mut settings = json!({});
    if said.unwrap_or(own.is_some()) { settings["statusLine"] = line(own); }
    if let Some(exe) = observer.and_then(Path::to_str) {
        let command = format!("{} observe-claude >/dev/null 2>&1 || true", mallee_mux::quote(exe));
        settings["hooks"] = json!({"PermissionRequest":[{"hooks":[{"type":"command","command":command}]}]});
    }
    if settings == json!({}) { return argv; }
    let settings = settings.to_string();
    // (one that can't be kept: claude starts as it would without mallee)
    let Some(file) = keep(&settings).ok().and_then(|f| f.into_os_string().into_string().ok()) else { return argv };
    argv.splice(end..end, ["--settings".to_string(), file]);
    argv
}

/// The person's own status line, where claude would take it from: the folder's local settings, the folder's, then theirs.
/// Nothing else is taken from these files. A folder's own runs no sooner than without mallee: "Until you accept the workspace
/// trust dialog, the status line stays blank", wherever it comes from.
/// https://code.claude.com/docs/en/statusline#workspace-trust-required
// ponytail: read as claude starts; one changed after that shows at the next start
fn own(cwd: &Path, user: Option<&Path>) -> Option<Value> {
    // (no folder: theirs alone)
    let project = |file: &str| (!cwd.as_os_str().is_empty()).then(|| cwd.join(".claude").join(file));
    [project("settings.local.json"), project("settings.json"), user.map(|u| u.join("settings.json"))].into_iter().flatten()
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
        let file = dir.path().join("line.json");
        let with = |line: &str| with(words(line), dir.path(), None, Some(true), None, |s| std::fs::write(&file, s).map(|()| file.clone()));
        let given = with("env MALLEE_KOALA_PROJECT=/src/shop claude --resume a -- --settings");
        assert_eq!((given[..6].join(" "), given[7..].join(" ")), ("env MALLEE_KOALA_PROJECT=/src/shop claude --resume a --settings".into(), "-- --settings".into()));
        assert_eq!(given[6], file.to_str().unwrap());
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap(), json!({"statusLine": {"type": "command", "command": "mallee status-line >/dev/null"}}));
        for other in ["ssh box claude", "sh -c claude", "codex --no-daemon", "claude --settings {}", "claude --settings={}"] { assert_eq!(with(other), words(other)); }
    }

    #[test]
    fn who_has_no_line_of_their_own_is_given_none_before_they_want_it() {
        let dir = tempfile::tempdir().unwrap();
        let given = |without: bool| with(words("claude"), dir.path(), None, without.then_some(true), None, |_| Ok("line.json".into())).len() > 1;
        assert_eq!((given(false), given(true)), (false, true));
        std::fs::create_dir(dir.path().join(".claude")).unwrap();
        std::fs::write(dir.path().join(".claude/settings.json"), json!({"statusLine": {"type": "command", "command": "theirs"}}).to_string()).unwrap();
        assert!(given(false));
    }

    #[test]
    fn its_file_is_the_persons_alone_and_the_folder_does_not_grow() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let there = || { let mut n: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect(); n.sort(); n };
        let first = keep(dir.path(), "/src/shop", "one").unwrap();
        assert_eq!((keep(dir.path(), "/src/shop", "two").unwrap(), std::fs::read_to_string(&first).unwrap()), (first.clone(), "two".into()));
        assert_eq!((first.metadata().unwrap().permissions().mode() & 0o777, there().len()), (0o600, 1));
        // a month on, another folder's start clears it away; what isn't mallee's stays
        std::fs::write(dir.path().join("mine.json"), "").unwrap();
        let long_ago = std::time::SystemTime::now() - OLD - Duration::from_secs(60);
        for f in [first.clone(), dir.path().join("mine.json")] { std::fs::File::options().write(true).open(f).unwrap().set_modified(long_ago).unwrap(); }
        // (but not while a program that was given it runs)
        let mut runs = std::process::Command::new("sh").args(["-c", "read line; :"]).arg(&first).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let second = keep(dir.path(), "/src/bakery", "three").unwrap();
        let stays = first.exists();
        // turned off, all go at once but that one
        clear(dir.path(), Duration::ZERO);
        let off = (first.exists(), second.exists());
        let _ = (runs.kill(), runs.wait());
        assert_eq!(off, (true, false));
        assert!(stays && second == keep(dir.path(), "/src/bakery", "three").unwrap());
        assert!(!first.exists() && second.exists());
        assert_eq!(there(), { let mut n = vec!["mine.json".to_string(), second.file_name().unwrap().to_str().unwrap().into()]; n.sort(); n });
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
