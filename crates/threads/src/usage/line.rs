//! What claude tells its status line and no file: how much of its limits is used, and how much a conversation can hold.
//! mallee gives a claude it starts a line of its own, which keeps these numbers and passes all of it on to the person's.

use super::count::{folder, hash, kept};
use super::{Limit, WEEK, Window, homes};
use crate::Value;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

/// The last numbers of one conversation. No path, and nothing that was said.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Told {
    /// the account, hashed
    account: u64,
    /// minutes, percent used, when it resets; and when that was first told, for a line is run again with old numbers too
    windows: Vec<(i64, f64, i64, i64)>,
    /// how many tokens it can hold; 0: not told
    holds: u64,
}

fn dir() -> PathBuf { kept().join("line") }

fn file(dir: &Path, conversation: &str) -> PathBuf { dir.join(format!("{:016x}.json", hash(conversation))) }

fn read(file: &Path) -> Option<Told> { serde_json::from_slice(&std::fs::read(file).ok()?).ok() }

/// Keeps the numbers of what claude gave its status line.
pub fn keep_line(given: &[u8]) -> std::io::Result<()> { keep(&dir(), &homes("claude"), given, super::now()) }

fn keep(dir: &Path, homes: &[(String, PathBuf)], given: &[u8], now: i64) -> std::io::Result<()> {
    let Ok(v) = serde_json::from_slice::<Value>(given) else { return Ok(()) };
    // whose it is, by where it keeps its thread
    let (Some(id), Some(thread)) = (v["session_id"].as_str(), v["transcript_path"].as_str()) else { return Ok(()) };
    let Some((account, _)) = homes.iter().find(|(_, home)| Path::new(thread).starts_with(home)) else { return Ok(()) };
    let window = |minutes: i64, w: &Value| Some((minutes, w["used_percentage"].as_f64()?, w["resets_at"].as_i64()?));
    let limits = &v["rate_limits"];
    let windows: Vec<_> = [window(300, &limits["five_hour"]), window(WEEK / 60, &limits["seven_day"])].into_iter().flatten().collect();
    let file = file(dir, id);
    let was = read(&file);
    let mut told = was.clone().unwrap_or_default();
    told.account = hash(account);
    // (none before its first reply, also of one taken up again: what it told before stands, until its time comes)
    for (minutes, used, resets) in windows {
        if told.windows.iter().any(|w| (w.0, w.1, w.2) == (minutes, used, resets)) { continue; }
        told.windows.retain(|w| w.0 != minutes);
        told.windows.push((minutes, used, resets, now));
    }
    if let Some(holds) = v["context_window"]["context_window_size"].as_u64() { told.holds = holds; }
    if was.as_ref() == Some(&told) { return Ok(()); }
    folder(dir)?;
    if was.is_none() { forget(dir, now); }
    crate::save_cache(&file, &told)
}

/// Those of conversations that told nothing new for over a week.
fn forget(dir: &Path, now: i64) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if ((crate::mtime_ms(&e.path()) / 1000) as i64) < now - WEEK - 86_400 { let _ = std::fs::remove_file(e.path()); }
    }
}

/// How many tokens this conversation can hold: as claude told its line, or as opencode told of this model when it was last asked
/// ("Ask all"); None: not known. Looked for every two seconds at most: a window asks each time it draws.
pub fn holds(agent: &str, conversation: &str, model: &str) -> Option<u64> {
    static LAST: Mutex<Option<(String, Instant, Option<u64>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    let asked = format!("{agent} {conversation} {model}");
    if let Some((of, at, holds)) = &*last && *of == asked && at.elapsed().as_secs() < 2 { return *holds; }
    let holds = match agent {
        "claude" => read(&file(&dir(), conversation)).map(|t| t.holds).filter(|n| *n > 0),
        "opencode" => super::size_asked(agent, model).map(|s| s.0),
        _ => None,
    };
    *last = Some((asked, Instant::now(), holds));
    holds
}

/// Puts what an account's conversations told last beside what its files say. Only a refusal says that a limit is reached:
/// a full window told here refuses nothing.
pub(super) fn beside(limits: &mut Vec<Limit>, account: &str, now: i64) { join(&dir(), limits, account, now) }

fn join(dir: &Path, limits: &mut Vec<Limit>, account: &str, now: i64) {
    let of = hash(account);
    let mut newest: Vec<(i64, Window)> = vec![];
    for told in std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| read(&e.path())).filter(|t| t.account == of) {
        for (minutes, used, resets, at) in told.windows.into_iter().filter(|w| w.2 > now) {
            let w = Window { minutes, used: Some(used), resets_at: Some(resets) };
            match newest.iter_mut().find(|n| n.1.minutes == minutes) {
                Some(n) if at > n.0 => *n = (at, w),
                Some(_) => {}
                None => newest.push((at, w)),
            }
        }
    }
    newest.sort_by_key(|n| n.1.minutes);
    for (at, w) in newest {
        let l = w.limit(at, false, vec![], super::LINE);
        match limits.iter_mut().find(|o| o.name == l.name && o.models.is_empty()) {
            // reached: that stands, with its own time
            Some(o) => o.used_percent = o.used_percent.or(l.used_percent),
            None => limits.push(l),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_796_000_000;

    struct Home(PathBuf);
    impl Drop for Home { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn home(name: &str) -> (Home, PathBuf, [(String, PathBuf); 2]) {
        let at = std::env::temp_dir().join(format!("mallee-line-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        (Home(at.clone()), at.join("line"), [(String::new(), at.join("usual")), ("bakery".into(), at.join("bakery"))])
    }

    fn given(home: &Path, id: &str, five: Option<(f64, i64)>, week: Option<(f64, i64)>) -> Vec<u8> {
        let mut v = json!({"session_id": id, "transcript_path": home.join("projects/shop/x.jsonl"), "cwd": "/src/shop", "session_name": "Trim the API",
            "context_window": {"context_window_size": 200_000, "used_percentage": 8}});
        for (key, w) in [("five_hour", five), ("seven_day", week)] {
            if let Some((used, resets)) = w { v["rate_limits"][key] = json!({"used_percentage": used, "resets_at": resets}); }
        }
        v.to_string().into_bytes()
    }

    fn said(dir: &Path, account: &str, now: i64) -> Vec<(String, Option<f64>, bool)> {
        let mut l = vec![];
        join(dir, &mut l, account, now);
        l.into_iter().map(|l| (l.name, l.used_percent, l.reached)).collect()
    }

    #[test]
    fn a_limit_is_known_before_it_is_reached_for_its_own_account() {
        let (_h, dir, homes) = home("before");
        let usual = &homes[0].1;
        keep(&dir, &homes, &given(usual, "a", Some((41.0, NOW + 900)), Some((23.5, NOW + 9000))), NOW).unwrap();
        keep(&dir, &homes, &given(usual, "b", Some((44.0, NOW + 900)), None), NOW + 60).unwrap();
        // a's line run again, with its old numbers; and taken up again, with none
        keep(&dir, &homes, &given(usual, "a", Some((41.0, NOW + 900)), Some((23.5, NOW + 9000))), NOW + 120).unwrap();
        keep(&dir, &homes, &given(usual, "a", None, None), NOW + 180).unwrap();
        // another account's; one of a folder nobody knows; and what isn't JSON
        keep(&dir, &homes, &given(&homes[1].1, "c", Some((100.0, NOW + 900)), None), NOW).unwrap();
        keep(&dir, &homes, &given(Path::new("/src/other"), "d", Some((99.0, NOW + 900)), None), NOW + 200).unwrap();
        keep(&dir, &homes, b"{", NOW).unwrap();
        assert_eq!(said(&dir, "", NOW + 200), [("5 hours".into(), Some(44.0), false), ("week".into(), Some(23.5), false)]);
        // full, and yet only a refusal says reached
        assert_eq!(said(&dir, "bakery", NOW), [("5 hours".into(), Some(100.0), false)]);
        // its time has come: gone, not 0. A line that then tells the week alone, as it was, doesn't make that newer
        keep(&dir, &homes, &given(usual, "b", None, Some((30.0, NOW + 9000))), NOW + 300).unwrap();
        keep(&dir, &homes, &given(usual, "a", None, Some((23.5, NOW + 9000))), NOW + 901).unwrap();
        assert_eq!(said(&dir, "", NOW + 901), [("week".into(), Some(30.0), false)]);
    }

    #[test]
    fn a_reached_limit_stays_reached_and_only_learns_its_percent() {
        let (_h, dir, homes) = home("reached");
        keep(&dir, &homes, &given(&homes[0].1, "a", Some((97.0, NOW + 900)), None), NOW).unwrap();
        let mut l = vec![Window { minutes: 300, used: None, resets_at: Some(NOW + 900) }.limit(NOW - 9, true, vec![], "claude's session files")];
        let was = l[0].clone();
        join(&dir, &mut l, "", NOW);
        assert_eq!(l, [Limit { used_percent: Some(97.0), ..was }]);
    }

    #[test]
    fn only_numbers_are_kept_and_not_for_good() {
        let (_h, dir, homes) = home("numbers");
        keep(&dir, &homes, &given(&homes[1].1, "a", Some((41.0, NOW + 900)), None), NOW).unwrap();
        let text = std::fs::read_to_string(file(&dir, "a")).unwrap();
        assert!(!["shop", "Trim", "bakery", "src", "\"a\""].iter().any(|w| text.contains(w)), "{text}");
        assert_eq!(read(&file(&dir, "a")).unwrap().holds, 200_000);
        // (by the file's own time, which is today's)
        keep(&dir, &homes, &given(&homes[0].1, "b", None, None), super::super::now() + 9 * 86_400).unwrap();
        assert!(!file(&dir, "a").exists() && file(&dir, "b").exists());
    }
}
