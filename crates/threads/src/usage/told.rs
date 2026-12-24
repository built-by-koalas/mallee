//! What codex's app server tells of the plan's limits (`account/rateLimits/read` and
//! `account/rateLimits/updated`): its session files have them only after a turn. Kept per codex folder,
//! numbers and times alone.

use std::path::{Path, PathBuf};

use super::Window;
use super::count::{folder, hash, kept};
use crate::Value;

type Kept = Vec<(i64, i64, f64, Option<i64>)>;

fn file(dir: &Path, home: &Path) -> PathBuf {
    dir.join(format!("{:016x}.json", hash(&home.to_string_lossy())))
}

/// Keeps the limits in a line its app server wrote, for the codex folder `home`.
pub fn keep_told(home: &Path, line: &[u8]) -> std::io::Result<()> {
    keep(&kept().join("told"), home, line, super::now())
}

fn keep(dir: &Path, home: &Path, line: &[u8], now: i64) -> std::io::Result<()> {
    let Ok(v) = serde_json::from_slice::<Value>(line) else { return Ok(()) };
    let r = if v["method"] == "account/rateLimits/updated" {
        &v["params"]["rateLimits"]
    } else if v["id"].as_str().is_some_and(|i| i.starts_with("limits-")) {
        &v["result"]["rateLimits"]
    } else {
        return Ok(());
    };
    // another plan's or one model's says nothing of codex's own (as in its files)
    if r["limitId"].as_str().is_some_and(|id| id != "codex") { return Ok(()); }
    let windows: Kept = [&r["primary"], &r["secondary"]].into_iter()
        .filter_map(|w| Some((now, w["windowDurationMins"].as_i64().unwrap_or(0), w["usedPercent"].as_f64()?, w["resetsAt"].as_i64())))
        .collect();
    if windows.is_empty() { return Ok(()); }
    folder(dir)?;
    crate::save_cache(&file(dir, home), &windows)
}

pub(super) fn windows(home: &Path) -> Vec<(i64, Window)> {
    read(&kept().join("told"), home)
}

fn read(dir: &Path, home: &Path) -> Vec<(i64, Window)> {
    let kept: Kept = std::fs::read(file(dir, home)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    kept.into_iter().map(|(at, minutes, used, resets_at)| (at, Window { minutes, used: Some(used), resets_at })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_app_server_tells_is_a_limit_and_other_lines_are_not() {
        let dir = std::env::temp_dir().join(format!("mallee-told-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = Path::new("/nowhere/.codex");
        let line = |id: &str, limit: &str| format!(r#"{{"id":"{id}","result":{{"rateLimits":{{"limitId":"{limit}","primary":{{"usedPercent":40,"windowDurationMins":300,"resetsAt":2000000000}}}}}}}}"#);
        keep(&dir, home, line("open-1", "codex").as_bytes(), 100).unwrap();
        keep(&dir, home, line("limits-1", "premium").as_bytes(), 100).unwrap();
        assert!(read(&dir, home).is_empty());
        keep(&dir, home, line("limits-1", "codex").as_bytes(), 100).unwrap();
        let limits = super::super::codex(&[], 200, read(&dir, home));
        assert_eq!(limits.len(), 1);
        assert_eq!((limits[0].name.as_str(), limits[0].used_percent, limits[0].resets_at, limits[0].reached), ("5 hours", Some(40.0), Some(2000000000), false));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
