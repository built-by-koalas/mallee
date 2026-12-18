//! Setups: an agent with a model and an effort. Each start or switch of an agent with one is
//! written down, with where, in a history that keeps the last 500 (mallee's `setups.json`, in
//! `$XDG_CONFIG_HOME/mallee`, under `setups.lock`); the setups a person uses, the usual one first,
//! are what a picker offers.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// How many uses the history keeps; the oldest go first.
pub const KEPT: usize = 500;

/// One start or switch of an agent with a model or an effort, and the account it was on.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Use {
    pub agent: String,
    pub model: String,
    pub effort: String,
    /// the repository it was started in, by its main checkout's folder name
    pub repository: String,
    pub worktree: String,
    pub machine: String,
    /// when, in UTC, as RFC 3339 (Go's RFC3339Nano)
    pub at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account: String,
}

/// An agent, a model and an effort, with how much they were used.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub agent: String,
    pub model: String,
    pub effort: String,
    /// how many times an agent was started with it or switched to it
    pub uses: u32,
    /// in how many worktrees
    pub sessions: u32,
    pub last: Last,
    /// the one used in the most worktrees of the repository asked
    pub usual: bool,
}

/// Where a setup was used last.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Last {
    pub repository: String,
    pub worktree: String,
    pub machine: String,
    pub at: String,
}

/// The history's file: `setups.json` in mallee's config folder.
pub fn path() -> Option<PathBuf> {
    let dir = match std::env::var_os("XDG_CONFIG_HOME").filter(|x| !x.is_empty()) {
        Some(x) => PathBuf::from(x),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
    };
    Some(dir.join("mallee").join("setups.json"))
}

/// The history, oldest first; none where there is none, or it cannot be read.
pub fn uses() -> Vec<Use> {
    path().and_then(|p| std::fs::read(p).ok()).and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

/// A time as RFC 3339 says it, made comparable: Go trims a fraction's trailing zeros, so
/// "05.1Z" and "05.12Z" do not sort as text. ponytail: UTC ("Z") only, as the history is written.
fn when(at: &str) -> (String, String) {
    let at = at.trim_end_matches('Z');
    let (whole, frac) = at.split_once('.').unwrap_or((at, ""));
    (whole.to_string(), format!("{frac:0<9}"))
}

/// Now, in UTC, as Go's RFC3339Nano writes it.
fn now() -> String {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let (secs, nanos) = (d.as_secs() as i64, d.subsec_nanos());
    // the civil date from days since 1970 (Howard Hinnant's days_from_civil, reversed)
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let s = secs.rem_euclid(86_400);
    let frac = match nanos {
        0 => String::new(),
        n => format!(".{n:09}").trim_end_matches('0').to_string(),
    };
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}{frac}Z", s / 3600, s % 3600 / 60, s % 60)
}

/// Writes down that an agent was started with, or switched to, a model or an effort: the use
/// as written, its time now where it has none.
pub fn used(mut one: Use) -> Result<Use, String> {
    let Some(path) = path() else { return Err("no home folder, so no history".into()) };
    if one.agent.is_empty() {
        return Err("a use is an agent's".into());
    }
    let dir = path.parent().unwrap_or(&path).to_path_buf();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let lock = std::fs::File::options().create(true).truncate(false).write(true).open(dir.join("setups.lock")).map_err(|e| format!("setups.lock: {e}"))?;
    lock.lock().map_err(|e| format!("setups.lock: {e}"))?;
    if one.at.is_empty() {
        one.at = now();
    }
    let mut all = uses();
    all.push(one.clone());
    let all = &all[all.len().saturating_sub(KEPT)..];
    let mut data = serde_json::to_vec(all).map_err(|e| e.to_string())?;
    data.push(b'\n');
    let temp = dir.join(format!(".sessions-{}", std::process::id()));
    std::fs::write(&temp, data).and_then(|_| std::fs::rename(&temp, &path)).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(one)
}

/// The setups used in a repository, or in every one for None: the repository's usual first,
/// then the last used first. A use with neither model nor effort is no setup.
pub fn setups(history: &[Use], repository: Option<&str>) -> Vec<Setup> {
    let mut out: Vec<Setup> = vec![];
    let mut worktrees: BTreeMap<(String, String, String), BTreeSet<(String, String)>> = BTreeMap::new();
    for u in history.iter().filter(|u| repository.is_none_or(|r| u.repository == r) && !(u.model.is_empty() && u.effort.is_empty())) {
        let key = (u.agent.clone(), u.model.clone(), u.effort.clone());
        let i = match out.iter().position(|s| (&s.agent, &s.model, &s.effort) == (&key.0, &key.1, &key.2)) {
            Some(i) => i,
            None => {
                let at = Last { repository: String::new(), worktree: String::new(), machine: String::new(), at: String::new() };
                out.push(Setup { agent: key.0.clone(), model: key.1.clone(), effort: key.2.clone(), uses: 0, sessions: 0, last: at, usual: false });
                out.len() - 1
            }
        };
        let seen = worktrees.entry(key).or_default();
        seen.insert((u.repository.clone(), u.worktree.clone()));
        let s = &mut out[i];
        s.uses += 1;
        s.sessions = seen.len() as u32;
        if s.last.at.is_empty() || when(&u.at) >= when(&s.last.at) {
            s.last = Last { repository: u.repository.clone(), worktree: u.worktree.clone(), machine: u.machine.clone(), at: u.at.clone() };
        }
    }
    out.sort_by_key(|s| std::cmp::Reverse(when(&s.last.at)));
    if repository.is_some() && !out.is_empty() {
        // the most worktrees; a tie stays with the later used
        let usual = (0..out.len()).fold(0, |best, i| if out[i].sessions > out[best].sessions { i } else { best });
        out[usual].usual = true;
        let one = out.remove(usual);
        out.insert(0, one);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(agent: &str, model: &str, worktree: &str, at: &str) -> Use {
        Use { agent: agent.into(), model: model.into(), repository: "shop".into(), worktree: worktree.into(), machine: "local".into(), at: at.into(), ..Use::default() }
    }

    #[test]
    fn the_usual_first_then_the_last_used() {
        let history = [
            at("claude", "opus", "a", "2026-01-01T00:00:01.5Z"),
            at("claude", "opus", "b", "2026-01-01T00:00:02Z"),
            at("codex", "gpt", "a", "2026-01-01T00:00:03.12Z"),
            at("claude", "", "a", "2026-01-01T00:00:04Z"), // nothing chosen
            at("pi", "x", "c", "2026-01-01T00:00:03.2Z"),
        ];
        let said: Vec<_> = setups(&history, Some("shop")).into_iter().map(|s| (s.agent, s.uses, s.sessions, s.usual)).collect();
        assert_eq!(said, [("claude".into(), 2, 2, true), ("pi".into(), 1, 1, false), ("codex".into(), 1, 1, false)]);
        assert!(setups(&history, Some("other")).is_empty());
        assert!(!setups(&history, None)[0].usual);
    }

    #[test]
    fn now_as_go_writes_it() {
        let n = now();
        assert!(n.len() >= 20 && n.ends_with('Z') && n.as_bytes()[10] == b'T', "{n}");
        assert!(n[..4].parse::<u32>().unwrap() >= 2026);
    }
}
