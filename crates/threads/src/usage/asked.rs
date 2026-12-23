//! What an agent's own program answered when the person asked it for its limits: kept with its time, for only a key press asks
//! again. It is shown and refuses nothing: whether more was bought since isn't known, and only a reply would say.

use super::count::{folder, kept};
use super::{DAY, Limit};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A window: its name, percent, end, whether reached, and the models it holds for.
type Window = (String, Option<f64>, Option<i64>, bool, Vec<String>);

/// One agent's last answer. No account, no path, and none of its words.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Asked {
    at: i64,
    windows: Vec<Window>,
    /// how many tokens each of its models can hold, where it said that too, and when
    sizes: Vec<(String, u64, i64)>,
}

fn file(dir: &Path, agent: &str) -> PathBuf { dir.join(format!("asked-{agent}.json")) }

fn read(dir: &Path, agent: &str) -> Option<Asked> { serde_json::from_slice(&std::fs::read(file(dir, agent)).ok()?).ok() }

/// Keeps what this agent answered now, in place of what it did before. One that didn't answer isn't kept: the last one stands.
/// So does the size of a model it leaves out: opencode names those loaded in the folder it is asked in.
pub fn keep_asked(agent: &str, limits: &[Limit], sizes: &[(String, u64)]) -> std::io::Result<()> { keep(&kept(), agent, limits, sizes, super::now()) }

fn keep(dir: &Path, agent: &str, limits: &[Limit], sizes: &[(String, u64)], now: i64) -> std::io::Result<()> {
    let windows = limits.iter().map(|l| (l.name.clone(), l.used_percent, l.resets_at, l.reached, l.models.clone())).collect();
    let mut all: Vec<_> = sizes.iter().filter(|s| s.1 > 0).map(|(model, size)| (model.clone(), *size, now)).collect();
    let before = read(dir, agent).map(|a| a.sizes).unwrap_or_default();
    all.extend(before.into_iter().filter(|b| !sizes.iter().any(|s| s.0 == b.0 && s.1 > 0)));
    folder(dir)?;
    crate::save_cache(&file(dir, agent), &Asked { at: now, windows, sizes: all })
}

/// What it answered last and still holds; None: it wasn't asked, or all of that is over. Empty: it was, and named no limit.
pub(super) fn asked(agent: &str) -> Option<Vec<Limit>> { holds(&kept(), agent, super::now()) }

fn holds(dir: &Path, agent: &str, now: i64) -> Option<Vec<Limit>> {
    let from = match agent { "agy" => "agy's own answer", "grok" => "grok's own answer", "opencode" => "opencode's own answer", _ => return None };
    let a = read(dir, agent)?;
    // (one that names no end, or no limit at all, holds for a day)
    let still = |end: Option<i64>| now < end.unwrap_or(a.at + DAY);
    if a.windows.is_empty() { return still(None).then(Vec::new); }
    let all: Vec<Limit> = a.windows.into_iter().filter(|w| still(w.2)).map(|(name, used_percent, resets_at, reached, models)| Limit { name, used_percent, resets_at, reached, models, account: String::new(), from, as_of: a.at }).collect();
    (!all.is_empty()).then_some(all)
}

/// How many tokens this model of the agent's can hold, by its last answer, and when that was. A model's size doesn't run out.
pub fn size_asked(agent: &str, model: &str) -> Option<(u64, i64)> { size(&kept(), agent, model) }

fn size(dir: &Path, agent: &str, model: &str) -> Option<(u64, i64)> {
    read(dir, agent)?.sizes.into_iter().find(|s| s.0 == model).map(|s| (s.1, s.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_000_000;

    #[test]
    fn an_answer_is_kept_with_its_time_and_ends_with_its_limits() {
        let dir = std::env::temp_dir().join(format!("mallee-asked-{}", std::process::id()));
        let l = |name: &str, used, resets_at| Limit { name: name.into(), used_percent: used, resets_at, reached: used == Some(100.0), models: vec![], account: "bakery".into(), from: "", as_of: 0 };
        let said = |agent: &str, now| holds(&dir, agent, now).map(|all| all.into_iter().map(|l| (l.name, l.used_percent, l.as_of)).collect::<Vec<_>>());
        assert_eq!(said("agy", NOW), None, "not asked yet");
        keep(&dir, "agy", &[l("5 hours", Some(100.0), Some(NOW + 60)), l("week", Some(40.0), None)], &[], NOW).unwrap();
        keep(&dir, "grok", &[], &[], NOW).unwrap();
        assert_eq!(said("agy", NOW + 59), Some(vec![("5 hours".into(), Some(100.0), NOW), ("week".into(), Some(40.0), NOW)]));
        // each until its own end, and never 0 after it
        assert_eq!(said("agy", NOW + 60), Some(vec![("week".into(), Some(40.0), NOW)]));
        assert_eq!((said("agy", NOW + DAY), said("grok", NOW + 1), said("grok", NOW + DAY)), (None, Some(vec![]), None));
        // an answer of another day takes the place of the whole one before; a size doesn't run out, and only the same model has it
        keep(&dir, "opencode", &[l("week", Some(7.0), Some(NOW + 9))], &[("shop/sol".into(), 200_000), ("shop/old".into(), 0)], NOW).unwrap();
        assert_eq!(size(&dir, "opencode", "shop/sol"), Some((200_000, NOW)));
        assert_eq!((size(&dir, "opencode", "sol"), size(&dir, "opencode", "shop/old"), size(&dir, "agy", "shop/sol")), (None, None, None));
        // asked again: a new size takes the old one's place, one left out stays with its own time
        keep(&dir, "opencode", &[], &[("shop/luna".into(), 100_000)], NOW + 5).unwrap();
        keep(&dir, "opencode", &[], &[("shop/luna".into(), 120_000), ("shop/sol".into(), 0)], NOW + 7).unwrap();
        assert_eq!((size(&dir, "opencode", "shop/sol"), size(&dir, "opencode", "shop/luna")), (Some((200_000, NOW)), Some((120_000, NOW + 7))));
        let text = std::fs::read_to_string(file(&dir, "agy")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!text.contains("bakery"), "{text}");
    }
}
