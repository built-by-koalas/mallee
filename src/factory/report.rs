//! A manager can request one finished check without changing the terminal or running it again.
use super::run::{Evidence, Store};
use rustix::fs::{Mode, OFlags, openat};
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

fn compact(text: &str) -> (String, usize) {
    let mut kept = String::new();
    let mut omitted = 0;
    let mut suite = false;
    for line in text.split_inclusive('\n') {
        let s = line.trim_end();
        if let Some(n) = s.strip_prefix("running ").and_then(|s| s.strip_suffix(" tests").or_else(|| s.strip_suffix(" test"))) {
            if suite || n.parse::<usize>().is_err() { return (text.to_owned(), 0); }
            suite = true;
        }
        if suite && let Some(name) = s.strip_prefix("test ").and_then(|s| s.strip_suffix(" ... ok"))
            && !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':') {
            omitted += 1;
            continue;
        }
        if s.starts_with("test result: ok.") || s.starts_with("test result: FAILED.") {
            suite = false;
        }
        kept.push_str(line);
    }
    if suite || omitted == 0 { (text.to_owned(), 0) } else { (kept, omitted) }
}

fn private(dir: &File, leaf: &str, flags: OFlags) -> std::io::Result<File> {
    let f = File::from(openat(dir, leaf, flags | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK, Mode::from_raw_mode(0o600))?);
    let meta = f.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o077 != 0 || meta.uid() != rustix::process::geteuid().as_raw() {
        return Err(std::io::Error::other("Expected a private factory file"));
    }
    Ok(f)
}

/// Only a log already recorded for this run. Never follow a path from run.json.
pub fn report(dir: &Path, id: &str, job: Option<&str>, raw: bool, mut out: impl Write) -> Result<(), String> {
    let store = Store::at(dir, id)?;
    let run = store.read()?;
    let (enabled, source) = crate::efficiency::reports(store.dir.parent().and_then(Path::parent));
    let (raw, source) = if raw { (true, "explicit --raw") }
        else if std::env::var("MALLEE_COMPACT_REPORTS").as_deref() == Ok("0") { (true, "environment") }
        else { (!enabled, source) };
    let evidence = run.steps.iter().flat_map(|s| &s.attempts).flat_map(|a| &a.evidence);
    let (key, exit) = evidence.filter_map(|e| {
        let Evidence::Command { log, exit, .. } = e else { return None };
        let key = Path::new(log).file_stem()?.to_str()?;
        (key.starts_with(&format!("{id}-")) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            && job.is_none_or(|j| j == key)).then_some((key, *exit))
    }).next_back().ok_or("No matching check recorded in this run")?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let root = File::from(rustix::fs::open(&store.dir, flags, Mode::empty()).map_err(|e| e.to_string())?);
    let logs = File::from(openat(&root, "logs", flags, Mode::empty()).map_err(|e| e.to_string())?);
    let mut text = String::new();
    private(&logs, &format!("{key}.log"), OFlags::RDONLY).and_then(|mut f| f.read_to_string(&mut text)).map_err(|e| e.to_string())?;
    let source_bytes = text.len();
    let hint = format!("Full redacted log: mallee factory report {id} {key} --raw\n");
    let (body, omitted) = if raw || exit.is_none() {
        (text, 0)
    } else {
        let (short, n) = compact(&text);
        if short.len() + hint.len() + 20 < source_bytes { (short, n) } else { (text, 0) }
    };
    let status = exit.map_or_else(|| "incomplete".into(), |n| format!("exit {n}"));
    let mut message = format!("{key} · {status} · {omitted} passing lines omitted\n");
    if omitted > 0 { message += &hint; }
    message += &body;
    let mut history = private(&root, "reports.jsonl", OFlags::WRONLY | OFlags::CREATE | OFlags::APPEND).map_err(|e| e.to_string())?;
    history.lock().map_err(|e| e.to_string())?;
    out.write_all(message.as_bytes()).and_then(|()| out.flush()).map_err(|e| e.to_string())?;
    let receipt = serde_json::json!({"job":key,"at":crate::session::now(),"exit":exit,"raw":raw,"omitted":omitted,
        "source_bytes":source_bytes,"sent_bytes":message.len(),"setting":source,
        "reason": if raw { "disabled" } else if exit.is_none() { "incomplete" } else if omitted > 0 { "passing tests" } else { "no safe reduction" }});
    writeln!(history, "{receipt}").map_err(|e| format!("Report sent but receipt failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_must_be_private_regular_files() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let root = File::open(dir.path()).unwrap();
        let log = dir.path().join("check.log");
        std::fs::write(&log, "example").unwrap();
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(private(&root, "check.log", OFlags::RDONLY).is_err());
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&log, dir.path().join("link")).unwrap();
        assert!(private(&root, "link", OFlags::RDONLY).is_err());
        assert!(private(&root, "check.log", OFlags::RDONLY).is_ok());
    }

    #[test]
    fn failures_and_warnings_survive_at_every_position() {
        for index in [0, 50, 100] {
            let mut lines: Vec<_> = (0..100).map(|i| format!("test suite::case_{i} ... ok\n")).collect();
            lines.insert(index, "warning: retry\ntest actual ... FAILED\nexpected 12 got 13\n".into());
            let raw = format!("running 101 tests\n{}test result: FAILED. 100 passed; 1 failed\n", lines.concat());
            let (body, omitted) = compact(&raw);
            assert_eq!(omitted, 100);
            assert!(body.contains("warning: retry\ntest actual ... FAILED\nexpected 12 got 13"));
            assert!(body.len() + 160 < raw.len());
        }
        for raw in ["custom\ntest example ... ok\n", "running 1 test\ntest example ... ok\n"] {
            assert_eq!(compact(raw), (raw.into(), 0));
        }
    }
}

/// Same on-demand view for Usage and the CLI. No command output or task text.
pub fn decisions(here: Option<&Path>) -> Vec<String> {
    use std::io::{BufRead, BufReader};
    #[derive(serde::Deserialize)]
    struct Receipt {
        at: i64, job: String, omitted: usize, sent_bytes: usize,
        #[serde(default)] setting: String,
        #[serde(default)] reason: String,
    }
    let mut lines = vec!["Compact factory reports".to_string()];
    let show = |project: Option<&Path>| {
        let (on, why) = crate::efficiency::reports(project);
        format!("{} ({why})", if on { "on" } else { "off" })
    };
    lines.push(format!("Global · {}", show(None)));
    let mut seen = std::collections::HashSet::new();
    let mut recent = vec![];
    let saved = crate::alone::projects(&crate::config_file("projects"));
    for dir in here.into_iter().chain(saved.iter().map(Path::new)) {
        let Ok(home) = super::run::home(dir) else { continue };
        if !seen.insert(home.clone()) { continue; }
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        lines.push(format!("{name} · {}", show(home.parent())));
        let Ok(entries) = std::fs::read_dir(home) else { continue };
        for entry in entries.flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            if id.len() != 8 || !id.bytes().all(|b| b.is_ascii_hexdigit()) { continue; }
            let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let Ok(root) = rustix::fs::open(entry.path(), flags, Mode::empty()) else { continue };
            let Ok(file) = private(&File::from(root), "reports.jsonl", OFlags::RDONLY) else { continue };
            for line in BufReader::new(file).lines().map_while(Result::ok) {
                let Ok(r) = serde_json::from_str::<Receipt>(&line) else { continue };
                let action = if r.omitted > 0 { "compact" } else { "full" };
                let reason = if r.reason.is_empty() { "legacy receipt".into() } else { format!("{} · {}", r.setting, r.reason) };
                recent.push((r.at, format!("{name} · {} · {action} · {} bytes · {reason}", r.job, r.sent_bytes)));
            }
        }
    }
    lines.push("Use --raw for a full report. Set [efficiency] enabled = false to disable.".into());
    recent.sort_by_key(|r| r.0);
    lines.extend(recent.into_iter().rev().take(10).map(|(_, line)| line));
    for l in &mut lines { l.retain(|c| !c.is_control()); }
    lines
}
