//! What an agent's own program answered when the person asked it for its limits: kept with its time, for only a key press asks
//! again. It is shown and refuses nothing: whether more was bought since isn't known, and only a reply would say.

use super::count::{folder, kept};
use super::{DAY, Limit};
use crate::clock;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A window: its name, percent, end, whether reached, and the models it holds for.
type Window = (String, Option<f64>, Option<i64>, bool, Vec<String>);

/// Why an asking brought nothing. mallee's own words, never the agent's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failed { NotInstalled, TooOld, SignIn, NoAnswer, Unreadable }

impl Failed {
    fn says(self, agent: &str) -> String {
        match self {
            Failed::NotInstalled => "not installed here".into(),
            Failed::TooOld => format!("needs {agent} {}", if agent == "grok" { "2.0.25" } else { "1.5.22" }),
            Failed::SignIn => format!("sign in to {agent} first"),
            Failed::NoAnswer => "didn't answer".into(),
            Failed::Unreadable => "its answer couldn't be read".into(),
        }
    }
}

/// What an agent prints of its limits where nobody knows whether the percent is used or left: shown as its own words, never as
/// a limit, so nothing is held back or chosen by it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Says { pub plan: Option<String>, pub words: String }

/// What one agent told last. No account, no path, and none of its words but `Says`, which is read by its exact form.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Asked {
    /// when it told these windows; None: it never did
    at: Option<i64>,
    windows: Vec<Window>,
    says: Option<Says>,
    /// the last asking, where that brought no limits
    failed: Option<(i64, Failed)>,
    /// how many tokens each of its models can hold, where it said that too, and when
    sizes: Vec<(String, u64, i64)>,
}

fn file(dir: &Path, agent: &str) -> PathBuf { dir.join(format!("asked-{agent}.json")) }

fn read(dir: &Path, agent: &str) -> Option<Asked> { serde_json::from_slice(&std::fs::read(file(dir, agent)).ok()?).ok() }

/// Keeps what this agent answered now, in place of what it did before. What it didn't answer, its limits or its sizes, stands
/// as it was, with its time. So does the size of a model it leaves out: opencode names those loaded in the folder it is asked in.
pub fn keep_asked(agent: &str, limits: Result<&[Limit], Failed>, sizes: Option<&[(String, u64)]>) -> std::io::Result<()> { keep(&kept(), agent, limits, sizes, super::now()) }

fn keep(dir: &Path, agent: &str, limits: Result<&[Limit], Failed>, sizes: Option<&[(String, u64)]>, now: i64) -> std::io::Result<()> {
    let mut a = read(dir, agent).unwrap_or_default();
    match limits {
        Ok(limits) => {
            // (0 is no end. One just past is one: that window is over)
            a.windows = limits.iter().map(|l| (l.name.clone(), l.used_percent, l.resets_at.filter(|at| *at > 0), l.reached, l.models.clone())).collect();
            (a.at, a.says, a.failed) = (Some(now), None, None);
        }
        Err(why) => a.failed = Some((now, why)),
    }
    for (model, size) in sizes.into_iter().flatten().filter(|s| s.1 > 0) {
        a.sizes.retain(|s| s.0 != *model);
        a.sizes.push((model.clone(), *size, now));
    }
    save(dir, agent, &a)
}

fn save(dir: &Path, agent: &str, a: &Asked) -> std::io::Result<()> {
    folder(dir)?;
    crate::save_cache(&file(dir, agent), a)
}

pub(super) fn keep_says(dir: &Path, agent: &str, says: Says, now: i64) -> std::io::Result<()> {
    let a = read(dir, agent).unwrap_or_default();
    save(dir, agent, &Asked { at: Some(now), windows: vec![], says: Some(says), failed: None, ..a })
}

/// What the page shows of an agent that is asked: its limits, or what it says in its own words, why there are none, that the last asking failed; and whether it
/// has anything to show for having been asked.
#[derive(Debug, PartialEq)]
pub(super) struct Shown { pub limits: Vec<Limit>, pub plan: Option<String>, pub says: Option<String>, pub why: Option<String>, pub failed: Option<String>, pub asked: bool }

/// None: this agent isn't one that is asked.
pub(super) fn shown(agent: &str, offset: &impl Fn(i64) -> i64) -> Option<Shown> { show(&kept(), agent, super::now(), offset) }

fn show(dir: &Path, agent: &str, now: i64, offset: &impl Fn(i64) -> i64) -> Option<Shown> {
    let from = match agent { "agy" => "agy's own answer", "grok" => "grok's own answer", "opencode" => "opencode's own answer", _ => return None };
    let a = read(dir, agent).unwrap_or_default();
    // (one that isn't here and never was has nothing to show)
    let asked = a.at.is_some() || a.failed.is_some_and(|f| f.1 != Failed::NotInstalled);
    let failed = a.failed.map(|(at, why)| format!("asked {}: {}", clock(at, now, offset), why.says(agent)));
    let Some(at) = a.at else { return Some(Shown { why: Some(if asked { "not known yet" } else { "not asked yet" }.into()), failed, asked, limits: vec![], plan: None, says: None }) };
    // (one that names no end, or no limit at all, holds for a day)
    let still = |end: Option<i64>| now < end.unwrap_or(at + DAY);
    let Says { plan, words } = a.says.filter(|_| still(None)).unwrap_or(Says { plan: None, words: String::new() });
    let says = (!words.is_empty()).then(|| format!("{agent} says: {words} · as of {}", clock(at, now, offset)));
    let none = a.windows.is_empty() && still(None);
    let limits: Vec<Limit> = a.windows.into_iter().filter(|w| still(w.2)).map(|(name, used_percent, resets_at, reached, models)| Limit { name, used_percent, resets_at, reached, models, account: String::new(), from, as_of: at }).collect();
    let why = (limits.is_empty() && says.is_none()).then(|| if none { "doesn't say".into() } else { format!("asked {}, out of date · ask again", clock(at, now, offset)) });
    Some(Shown { limits, plan, says, why, failed, asked })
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
    fn an_answer_is_kept_with_its_time_and_what_did_not_come_leaves_it() {
        let dir = std::env::temp_dir().join(format!("mallee-asked-{}", std::process::id()));
        let l = |name: &str, used, resets_at| Limit { name: name.into(), used_percent: used, resets_at, reached: used == Some(100.0), models: vec![], account: "bakery".into(), from: "", as_of: 0 };
        let utc = |_: i64| 0;
        let at = |then: i64, now: i64| clock(then, now, utc);
        let show = |agent: &str, now| { let s = show(&dir, agent, now, &utc).unwrap(); (s.limits.into_iter().map(|l| (l.name, l.used_percent, l.as_of)).collect::<Vec<_>>(), s.why, s.failed) };
        let why = |w: &str| Some(w.to_string());
        assert_eq!(show("agy", NOW), (vec![], why("not asked yet"), None));
        assert!(super::show(&dir, "claude", NOW, &utc).is_none());

        keep(&dir, "agy", Ok(&[l("5 hours", Some(100.0), Some(NOW + 60)), l("week", Some(40.0), Some(0))]), None, NOW).unwrap();
        keep(&dir, "grok", Ok(&[]), None, NOW).unwrap();
        let both = vec![("5 hours".to_string(), Some(100.0), NOW), ("week".to_string(), Some(40.0), NOW)];
        assert_eq!(show("agy", NOW + 59), (both.clone(), None, None));
        // asked again and failed: said, and what was known stays with its own time
        keep(&dir, "agy", Err(Failed::NoAnswer), None, NOW + 30).unwrap();
        assert_eq!(show("agy", NOW + 59), (both, None, Some(format!("asked {}: didn't answer", at(NOW + 30, NOW + 59)))));
        // each until its own end, one without an end for a day; then its time is told, with the day, and not that nobody asked
        assert_eq!(show("agy", NOW + 60).0, [("week".to_string(), Some(40.0), NOW)]);
        assert_eq!((show("grok", NOW + 1).1, show("grok", NOW + DAY).1), (why("doesn't say"), Some(format!("asked {}, out of date · ask again", at(NOW, NOW + DAY)))));
        assert_eq!(show("agy", NOW + DAY).1, Some(format!("asked {}, out of date · ask again", at(NOW, NOW + DAY))));
        assert!(at(NOW, NOW).len() == 5 && at(NOW, NOW + DAY).len() > 5, "{}", at(NOW, NOW + DAY));
        // a window that ended as it was told is over, not without an end
        keep(&dir, "agy", Ok(&[l("5 hours", Some(100.0), Some(NOW + 79))]), None, NOW + 80).unwrap();
        assert_eq!(show("agy", NOW + 80), (vec![], Some(format!("asked {}, out of date · ask again", at(NOW + 80, NOW + 80))), None));
        // an answer ends the failure; one that never came is not "not asked yet", but for a program that isn't here
        keep(&dir, "agy", Ok(&[]), None, NOW + 90).unwrap();
        assert_eq!(show("agy", NOW + 91), (vec![], why("doesn't say"), None));
        keep(&dir, "opencode", Err(Failed::NotInstalled), None, NOW).unwrap();
        assert_eq!(show("opencode", NOW), (vec![], why("not asked yet"), Some(format!("asked {}: not installed here", at(NOW, NOW)))));
        assert!(!super::show(&dir, "opencode", NOW, &utc).unwrap().asked, "no row for one that isn't here");
        keep(&dir, "opencode", Err(Failed::NoAnswer), None, NOW).unwrap();
        assert_eq!(show("opencode", NOW).1, why("not known yet"));

        // what grok says in its own words is no limit, and is over after a day like one without an end
        keep_says(&dir, "grok", Says { plan: Some("Shopper".into()), words: "Weekly limit: 7%".into() }, NOW).unwrap();
        let grok = |now| super::show(&dir, "grok", now, &utc).unwrap();
        assert_eq!((grok(NOW + 5).says, grok(NOW + 5).plan, grok(NOW + 5).limits, grok(NOW + 5).why), (Some(format!("grok says: Weekly limit: 7% · as of {}", at(NOW, NOW + 5))), why("Shopper"), vec![], None));
        assert_eq!((grok(NOW + DAY).says, grok(NOW + DAY).plan, grok(NOW + DAY).why), (None, None, Some(format!("asked {}, out of date · ask again", at(NOW, NOW + DAY)))));
        keep(&dir, "grok", Err(Failed::TooOld), None, NOW + 6).unwrap();
        assert_eq!((grok(NOW + 7).says.is_some(), grok(NOW + 7).failed), (true, Some(format!("asked {}: needs grok 2.0.25", at(NOW + 6, NOW + 7)))));

        // limits and sizes come by two askings, and each fails alone
        let sizes = |all: &[(&str, u64)]| all.iter().map(|(m, n)| (m.to_string(), *n)).collect::<Vec<_>>();
        keep(&dir, "opencode", Ok(&[l("week", Some(7.0), Some(NOW + 99))]), Some(&sizes(&[("shop/sol", 200_000), ("shop/old", 0)])), NOW).unwrap();
        keep(&dir, "opencode", Ok(&[l("week", Some(8.0), Some(NOW + 99))]), None, NOW + 5).unwrap();
        keep(&dir, "opencode", Err(Failed::Unreadable), Some(&sizes(&[("shop/luna", 120_000), ("shop/sol", 0)])), NOW + 7).unwrap();
        assert_eq!(show("opencode", NOW + 8).0, [("week".to_string(), Some(8.0), NOW + 5)]);
        assert_eq!(["shop/sol", "shop/luna", "shop/old", "sol"].map(|m| size(&dir, "opencode", m)), [Some((200_000, NOW)), Some((120_000, NOW + 7)), None, None]);
        assert_eq!(size(&dir, "agy", "shop/sol"), None);
        let text = std::fs::read_to_string(file(&dir, "agy")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!text.contains("bakery"), "{text}");
    }
}
