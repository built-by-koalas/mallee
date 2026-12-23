//! The limits in what agy's and grok's own programs print when the person asks them. Only what is known to mean one thing is
//! read; nothing here starts a program.

use super::{Limit, now};
use crate::{Value, seconds};

/// The limits in what this agent printed. None: it can't be read, which says nothing of its limits.
pub fn printed(agent: &str, text: &str) -> Option<Vec<Limit>> {
    match agent {
        "agy" => agy(text),
        "grok" => grok(text, now(), crate::offset),
        _ => None,
    }
}

/// `grok usage`, seen of 2.0.25: "Weekly limit: 7%", what is USED of it by grok's own source, and "Next reset: December 27,
/// 09:30", on the clock here and without a year. The name of the plan is left alone.
fn grok(text: &str, now: i64, offset: impl Fn(i64) -> i64) -> Option<Vec<Limit>> {
    // (a line of any other kind, or a second limit: this isn't the print that is known)
    let lines = || text.lines().map(str::trim).filter(|l| !l.is_empty());
    if !lines().all(|l| ["Plan: ", "Weekly limit: ", "Monthly limit: ", "Next reset: "].iter().any(|k| l.starts_with(k))) || lines().filter(|l| l.contains(" limit: ")).count() != 1 { return None; }
    let after = |label: &str| lines().find_map(|l| l.strip_prefix(label)).map(str::trim);
    let (name, used) = [("week", "Weekly limit:"), ("month", "Monthly limit:")].into_iter().find_map(|(name, label)| Some((name, after(label)?)))?;
    let used: u8 = used.strip_suffix('%')?.parse().ok().filter(|used| *used <= 100)?;
    let ends = |said: &str| {
        let (day, clock) = said.split_once(", ")?;
        let ((month, day), (hour, minute)) = (day.split_once(' ')?, clock.split_once(':')?);
        let month = 1 + ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"].iter().position(|m| *m == month)?;
        let (day, hour, minute): (u8, u8, u8) = (day.parse().ok()?, hour.parse().ok()?, minute.parse().ok()?);
        if !(1..=31).contains(&day) || hour > 23 || minute > 59 { return None; }
        next(month, day, hour, minute, now, &offset)
    };
    Some(vec![Limit {
        name: name.into(),
        used_percent: Some(used.into()),
        resets_at: after("Next reset:").and_then(ends),
        reached: used == 100,
        models: vec![],
        account: String::new(),
        from: "grok's own answer",
        as_of: now,
    }])
}

/// The next such day and time on the clock here; one that was just now is over, not a year away.
fn next(month: usize, day: u8, hour: u8, minute: u8, now: i64, offset: &impl Fn(i64) -> i64) -> Option<i64> {
    let year: i64 = crate::rfc3339(now + offset(now))[..4].parse().ok()?;
    let of = |year: i64| seconds(&format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:00Z")).map(|here| here - offset(here));
    of(year).filter(|at| at + 86400 > now).or_else(|| of(year + 1))
}

/// The limit an agent's own window says it is at, now. None: it says none, or one that is over.
pub fn on_screen(agent: &str, screen: &str) -> Option<Limit> { if agent == "agy" { agy_menu(screen, now(), crate::offset) } else { None } }

/// Whether an agent's menu about its limit stands on its screen, whatever it says and also when its day is over: an Enter there buys.
pub fn menu_stands(agent: &str, screen: &str) -> bool { agent == "agy" && agy_menu_lines(screen).is_some() }

/// The lines of agy's menu at its limit. What agy wrote itself stands above the last rule.
fn agy_menu_lines(screen: &str) -> Option<Vec<&str>> {
    let lines: Vec<&str> = screen.lines().map(str::trim).collect();
    let menu = &lines[lines.iter().rposition(|l| l.starts_with("────"))? + 1..];
    (menu.iter().any(|l| l.starts_with("Quota limit reached")) && menu.iter().any(|l| l.starts_with("Keyboard:"))).then(|| menu.to_vec())
}

/// agy's menu at its limit, in place of its box, seen on 23 December 2026: "Quota limit reached", "Wait until quota resets Dec 27
/// at 6:40 PM", and in its last line the model. It names no window, and says nothing of agy's other models.
fn agy_menu(screen: &str, now: i64, offset: impl Fn(i64) -> i64) -> Option<Limit> {
    let menu = agy_menu_lines(screen)?;
    let ends = |said: &str| {
        let (day, clock) = said.split_once(" at ")?;
        let ((month, day), (clock, half)) = (day.split_once(' ')?, clock.split_once(' ')?);
        let (hour, minute) = clock.split_once(':')?;
        let month = 1 + ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|m| *m == month)?;
        let (day, hour, minute): (u8, u8, u8) = (day.parse().ok()?, hour.parse().ok()?, minute.parse().ok()?);
        if !(1..=31).contains(&day) || !(1..=12).contains(&hour) || minute > 59 { return None; }
        let hour = hour % 12 + match half { "AM" => 0, "PM" => 12, _ => return None };
        next(month, day, hour, minute, now, &offset)
    };
    let resets_at = menu.iter().find_map(|l| l.strip_prefix("Wait until quota resets ")).and_then(ends);
    // (a menu left standing after its day: none of its windows is so long)
    if resets_at.is_some_and(|at| at <= now || at > now + 40 * 86400) { return None; }
    let model = menu.iter().rev().find(|l| !l.is_empty()).and_then(|l| l.split(" · ").nth(1));
    Some(Limit { name: "limit".into(), used_percent: None, resets_at, reached: true, models: model.map(String::from).into_iter().collect(), account: String::new(), from: "agy's own screen", as_of: now })
}

/// `agy usage --json`, since 1.5.22: what is LEFT of each window, for Gemini's models and for those of other makers.
fn agy(text: &str) -> Option<Vec<Limit>> {
    let v: Value = serde_json::from_str(text).ok()?;
    let groups = v["command"]["data"]["groups"].as_array()?;
    // (a window or a group of models not known here is left out: without its models it would stand for all of them)
    let all: Vec<Limit> = groups.iter().filter_map(|g| g["buckets"].as_array()).flatten().filter_map(|b| {
        let models: &[&str] = match b["id"].as_str()? {
            id if id.starts_with("gemini-") => &["gemini"],
            id if id.starts_with("3p-") => &["claude", "gpt"],
            _ => return None,
        };
        let name = match b["window"].as_str()? { "weekly" => "week", "5h" => "5 hours", _ => return None };
        // (missing, or a count in its place: not known, never 0)
        let left = b["remaining_fraction"].as_f64().filter(|left| (0.0..=1.0).contains(left));
        Some(Limit {
            name: name.into(),
            used_percent: left.map(|left| (1000.0 * (1.0 - left)).round() / 10.0),
            resets_at: b["reset_time"].as_str().and_then(seconds),
            reached: left == Some(0.0),
            models: models.iter().map(|m| m.to_string()).collect(),
            account: String::new(),
            from: "agy's own answer",
            as_of: now(),
        })
    }).collect();
    (!all.is_empty()).then_some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agys_answer_says_what_is_left_and_one_that_cant_be_read_says_nothing() {
        let said = |buckets: Value| printed("agy", &serde_json::json!({"command": {"data": {"groups": [{"name": "shop", "buckets": buckets}]}}}).to_string())
            .map(|all| all.into_iter().map(|l| (l.name, l.used_percent, l.resets_at, l.reached, l.models.join(" "))).collect::<Vec<_>>());
        let of = |name: &str, used, resets_at, reached, models: &str| (name.to_string(), used, resets_at, reached, models.to_string());
        assert_eq!(said(serde_json::json!([
            {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.9, "reset_time": "1970-01-02T00:00:00Z"},
            {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0, "reset_time": "1970-01-01T01:00:00Z"},
            {"id": "3p-weekly", "window": "weekly", "remaining_amount": 12},
            {"id": "3p-5h", "window": "5h", "remaining_fraction": 1.0},
            {"id": "shop-weekly", "window": "weekly", "remaining_fraction": 0.5},
            {"id": "gemini-monthly", "window": "monthly", "remaining_fraction": 0.5},
        ])), Some(vec![
            of("week", Some(10.0), Some(86400), false, "gemini"), of("5 hours", Some(100.0), Some(3600), true, "gemini"),
            of("week", None, None, false, "claude gpt"), of("5 hours", Some(0.0), None, false, "claude gpt"),
        ]));
        assert_eq!((said(serde_json::json!([])), said(serde_json::json!([{"id": "shop-weekly", "window": "weekly"}]))), (None, None));
        for text in ["", "Sign in first.", "{}", r#"{"command":{"data":{"groups":[]}}}"#] { assert_eq!(printed("agy", text), None, "{text}"); }
    }

    #[test]
    fn agys_menu_at_its_limit_says_until_when_and_for_which_model() {
        // 2026-12-23 12:00 in UTC, three hours later here
        const NOW: i64 = 1798027200;
        let rule = "─".repeat(60);
        let menu = |waits: &str| format!("  I told the shop.\n\n{rule}\n>\n{rule}\nAntigravity CLI  quota limit reached\nQuota limit reached  (Google AI Ultra)\n\n> Upgrade your plan\n  Higher rate limits and faster quota refreshes\n  Add AI credits\n  Purchase top-up credits in your browser\n  Switch model\n  Continue with another available model (/model)\n  Not now\n  {waits}\n\nKeyboard: ↑/↓ Navigate  enter Select  esc Close\n\n{}auto · Gemini Neon · high\n", " ".repeat(40));
        let said = |screen: &str, now| agy_menu(screen, now, |_| 3 * 3600).map(|l| (l.reached, l.used_percent, l.resets_at.map(crate::rfc3339), l.models.join(" ")));
        let of = |ends: Option<&str>| Some((true, None, ends.map(String::from), "Gemini Neon".to_string()));
        assert_eq!(said(&menu("Wait until quota resets Dec 27 at 6:40 PM"), NOW), of(Some("2026-12-27T15:40:00Z")));
        assert_eq!(said(&menu("Wait until quota resets Dec 24 at 12:05 AM"), NOW), of(Some("2026-12-23T21:05:00Z")));
        assert_eq!(said(&menu("Wait until quota resets Jan 2 at 12:05 PM"), NOW), of(Some("2027-01-02T09:05:00Z")));
        // no end that can be read: it is at its limit all the same
        for waits in ["Wait until quota resets soon", ""] { assert_eq!(said(&menu(waits), NOW), of(None), "{waits}"); }
        // over, an hour or a month ago
        for now in [1798386000 + 3600, 1798386000 + 30 * 86400] { assert_eq!(said(&menu("Wait until quota resets Dec 27 at 6:40 PM"), now), None); }
        // but it stands there all the same, with any day or none
        for waits in ["Wait until quota resets Dec 27 at 6:40 PM", "Wait until quota resets Jan 2 at 6:40 PM", "Wait until quota resets soon", ""] { assert!(menu_stands("agy", &menu(waits)) && !menu_stands("codex", &menu(waits)), "{waits}"); }
        // its box is there again, and it only wrote of one
        let wrote = format!("{}\n{rule}\n>\n{rule}\n  auto · Gemini Neon · high\n", menu("Wait until quota resets Dec 27 at 6:40 PM"));
        for screen in [wrote.as_str(), "Quota limit reached", ""] { assert!(said(screen, NOW).is_none() && !menu_stands("agy", screen), "{screen}"); }
    }

    #[test]
    fn groks_answer_says_what_is_used_and_when_it_ends_on_the_clock_here() {
        // 2026-12-23 12:00 in UTC, five hours earlier here
        const NOW: i64 = 1798027200;
        let said = |text: &str, now: i64| grok(text, now, |_| -5 * 3600).map(|all| all.into_iter().map(|l| (l.name, l.used_percent, l.resets_at.map(crate::rfc3339), l.reached)).collect::<Vec<_>>());
        let of = |name: &str, used: f64, ends: Option<&str>| Some(vec![(name.to_string(), Some(used), ends.map(String::from), used == 100.0)]);
        assert_eq!(crate::rfc3339(NOW), "2026-12-23T12:00:00Z");
        assert_eq!(said("Plan: Shopper Plus\nWeekly limit: 7%\nNext reset: December 27, 09:30\n", NOW), of("week", 7.0, Some("2026-12-27T14:30:00Z")));
        assert_eq!(said("Monthly limit: 100%\nNext reset: January 3, 00:05", NOW), of("month", 100.0, Some("2027-01-03T05:05:00Z")));
        // just over, and it is the new year in UTC but not here
        assert_eq!(said("Weekly limit: 7%\nNext reset: December 23, 06:00", NOW), of("week", 7.0, Some("2026-12-23T11:00:00Z")));
        assert_eq!(said("Weekly limit: 7%\nNext reset: December 31, 23:00", NOW + 8 * 86400 + 14 * 3600), of("week", 7.0, Some("2027-01-01T04:00:00Z")));
        // no end, or one that can't be read: the rest stands
        for ends in ["", "Next reset: soon", "Next reset: Dezember 27, 09:30", "Next reset: December 27, 29:30"] { assert_eq!(said(&format!("Weekly limit: 0%\n{ends}"), NOW), of("week", 0.0, None), "{ends}"); }
        for text in ["", "Sign in first.", "Usage: 7%", "Weekly limit left: 7%", "Weekly limit: 7", "Weekly limit: 700%", "Weekly limit: 7% left", "Weekly: 40% used", "Weekly limit: 7%\nUsage limits are managed by your team.", "Weekly limit: 7%\nMonthly limit: 8%"] { assert_eq!(said(text, NOW), None, "{text}"); }
    }
}
