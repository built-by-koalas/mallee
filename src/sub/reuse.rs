//! Rank only already eligible idle helpers. A shared filename alone is not a shared goal.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Rank { SameTask, Issue, Legacy }

impl Rank {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::SameTask => "same task and revision",
            Self::Issue => "same issue and revision",
            Self::Legacy => "insufficient evidence, using idle order",
        }
    }
}

fn issue(task: &str) -> Option<&str> {
    let mut ids = task.split_whitespace().filter_map(|w| {
        let id = w.trim_end_matches(['.', ',', ':', ')']).strip_prefix('#')?;
        (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
    });
    let first = ids.next()?;
    ids.all(|id| id == first).then_some(first)
}

pub(super) fn overlap(previous: &str, task: &str) -> bool {
    (!previous.is_empty() && task == previous && previous.chars().count() < 80)
        || issue(task).is_some_and(|id| issue(previous) == Some(id))
}

pub(super) fn rank(previous: &str, task: &str, saved: &str, head: Option<&str>) -> Option<Rank> {
    if previous.is_empty() || saved.is_empty() || head.is_none() { return Some(Rank::Legacy); }
    if Some(saved) != head { return None; }
    if task == previous && previous.chars().count() < 80 { return Some(Rank::SameTask); }
    let id = issue(task)?;
    (issue(previous) == Some(id)).then_some(Rank::Issue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ownership_requires_more_than_a_shared_path_or_ticket() {
        assert!(!overlap("Translate main.rs", "Test main.rs"));
        assert!(overlap("Find #5", "Reproduce #5"));
        assert_ne!(rank("Find #5", "Reproduce #5", "abc", Some("abc")), Some(Rank::SameTask));
        assert!(!overlap(&"x".repeat(80), &"x".repeat(80)));
        assert!(overlap("Inspect logs", "Inspect logs"));
    }

    #[test]
    fn only_matching_current_work_beats_idle_order() {
        let old = "Fix #22 in menu.rs";
        let current = |task| rank(old, task, "abc", Some("abc"));
        assert_eq!(current(old), Some(Rank::SameTask));
        assert_eq!(current("Retest #22."), Some(Rank::Issue));
        assert_eq!(current("Review #223 in menu.rs"), None);
        assert_eq!(current("Compare #22 and #23"), None);
        assert_eq!(current("Translate menu.rs"), None);
        assert_eq!(rank(old, old, "abc", Some("def")), None);
        assert_eq!(rank(old, old, "", None), Some(Rank::Legacy));
        assert!(Rank::SameTask < Rank::Issue && Rank::Issue < Rank::Legacy);
    }
}
