//! When an agent is worth a system notification, the same for every app: it asks, or its turn ended.
//! On or off for the machine in ~/.config/mallee/notifications; a muted thread never notifies.

use crate::{kept, sub::State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    Asks,
    Finished,
    Failed,
}

/// What a thread's change of state says, if anything. `was` is None for one not seen before. A sub
/// finishing is news to the agent that started it, not to the person; its question is.
pub fn news(was: Option<State>, now: State, sub: bool, muted: bool) -> Option<News> {
    let worked = matches!(was, Some(State::Working | State::Waiting));
    match now {
        _ if muted => None,
        State::Waiting if was != Some(State::Waiting) => Some(News::Asks),
        State::Done if worked && !sub => Some(News::Finished),
        State::Failed if worked && !sub => Some(News::Failed),
        _ => None,
    }
}

/// On unless turned off.
pub fn on() -> bool {
    !kept::ids("notifications").iter().any(|l| l == "off")
}

pub fn set_on(on: bool) -> Result<(), String> {
    kept::keep_ids("notifications", &[if on { "on" } else { "off" }.into()])
}

#[test]
fn an_agent_notifies_once_when_it_asks_or_ends_its_turn_and_a_sub_only_when_it_asks() {
    use State::*;
    let root = |was, now| news(was, now, false, false);
    assert_eq!(root(Some(Working), Waiting), Some(News::Asks));
    assert_eq!(root(None, Waiting), Some(News::Asks));
    assert_eq!(root(Some(Waiting), Waiting), None);
    assert_eq!(root(Some(Working), Done), Some(News::Finished));
    assert_eq!(root(Some(Waiting), Failed), Some(News::Failed));
    for was in [None, Some(Idle), Some(Done)] {
        assert_eq!(root(was, Done), None, "{was:?}: nothing was seen to end");
    }
    // The person stopped it.
    assert_eq!(root(Some(Working), Idle), None);
    assert_eq!(news(Some(Working), Done, true, false), None);
    assert_eq!(news(Some(Working), Waiting, true, false), Some(News::Asks));
    assert_eq!(news(Some(Working), Waiting, false, true), None);
}
