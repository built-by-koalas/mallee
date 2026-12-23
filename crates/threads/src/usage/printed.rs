//! The limits in what agy's and grok's own programs print when the person asks them. Only what is documented is read; nothing
//! here starts a program.

use super::asked::Says;
use super::{Limit, now};
use crate::{Value, seconds};

/// The limits in what this agent printed. None: it can't be read, which says nothing of its limits.
pub fn printed(agent: &str, text: &str) -> Option<Vec<Limit>> {
    match agent {
        "agy" => agy(text),
        // (grok: `grok_says`)
        _ => None,
    }
}

/// `grok usage`, as 2.0.25 prints it: its plan, a limit or two and the next reset, a line each. No page of its maker's says whether
/// the percent is used or left, nor in which zone the time is: it stays grok's own words. None where one line is of another form.
pub(super) fn grok_says(text: &str) -> Option<Says> {
    let (mut plan, mut limits, mut reset) = (None, vec![], None);
    for line in text.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
        match line.split_once(": ")? {
            ("Plan", name) if plan.is_none() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || " +-".contains(c)) => plan = Some(name.to_string()),
            ("Weekly limit" | "Monthly limit", percent) if !limits.iter().any(|l: &String| l.split_once(": ").map(|l| l.0) == line.split_once(": ").map(|l| l.0)) => {
                let number = percent.strip_suffix('%')?;
                number.bytes().all(|b| b.is_ascii_digit() || b == b'.').then(|| number.parse::<f64>().ok())?.filter(|n| *n <= 100.0)?;
                limits.push(line.to_string());
            }
            ("Next reset", at) if reset.is_none() && is_time(at) => reset = Some(format!("resets {at}")),
            _ => return None,
        }
    }
    if limits.is_empty() { return None; }
    limits.extend(reset);
    Some(Says { plan, words: limits.join(" · ") })
}

/// "December 27, 09:30"
fn is_time(at: &str) -> bool {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let number = |n: &str, most: u32| n.len() <= 2 && n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_ok_and(|n| n <= most);
    at.split_once(", ").and_then(|(date, clock)| Some((date.split_once(' ')?, clock.split_once(':')?)))
        .is_some_and(|((month, day), (h, m))| MONTHS.contains(&month) && number(day, 31) && number(h, 23) && number(m, 59))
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
        assert_eq!(printed("grok", "Weekly: 40% used"), None, "documented nowhere");
    }

    #[test]
    fn what_grok_says_stays_its_own_words_and_only_in_the_form_that_is_known() {
        let said = grok_says("Plan: Shopper\nWeekly limit: 7%\nNext reset: December 27, 09:30\n").unwrap();
        assert_eq!((said.plan.as_deref(), said.words.as_str()), (Some("Shopper"), "Weekly limit: 7% · resets December 27, 09:30"));
        assert_eq!(grok_says("Weekly limit: 7%\nMonthly limit: 12.5%\n").unwrap().words, "Weekly limit: 7% · Monthly limit: 12.5%");
        assert_eq!(printed("grok", "Weekly limit: 7%\n"), None, "never a limit");
        for not in ["", "Plan: Shopper\n", "Usage limits are managed by your team.\n", "Weekly limit: 7%\nSigned in as: ann@example.com\n", "Weekly limit: 7%\nHello\n",
            "Weekly limit: 7% used\n", "Weekly limit: 107%\n", "Weekly limit: -7%\n", "Weekly limit: %\n", "Weekly limit: 7%\nWeekly limit: 8%\n", "Daily limit: 7%\n",
            "Weekly limit: 7%\nNext reset: tomorrow\n", "Weekly limit: 7%\nNext reset: December 27, 09:30 for ann\n", "Plan: ann@example.com\nWeekly limit: 7%\n"] {
            assert_eq!(grok_says(not), None, "{not}");
        }
    }
}
