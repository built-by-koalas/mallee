//! The limits in what agy's and grok's own programs print when the person asks them. Only what is documented is read; nothing
//! here starts a program.

use super::{Limit, now};
use crate::{Value, seconds};

/// The limits in what this agent printed. None: it can't be read, which says nothing of its limits.
pub fn printed(agent: &str, text: &str) -> Option<Vec<Limit>> {
    match agent {
        "agy" => agy(text),
        // (`grok usage`: what it prints is documented nowhere)
        _ => None,
    }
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
}
