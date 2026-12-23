//! What was last done to an agent, on its pane, where every mallee that types there sees it: the terminal and the browser
//! follow one thread at once, and an agent takes a moment to show what was typed. All of this is looked at and written with
//! the pane's input lock held, but for `hold`.
use crate::{mux, sub};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

pub const BUSY: &str = "The agent is at work.";
/// Another process typed a moment ago: at work on that, or done with it already.
pub(crate) const JUST: &str = "Another message has just gone there.";
pub const HELD: &str = "Stopped: it waits until you send something.";
/// The end of every reason for which nothing goes by itself (`why_held`).
pub const WAITS: &str = "it waits until you send something.";
pub(crate) const ANOTHER_TURN: &str = "Another message has just gone. Press Stop again to stop that.";
/// Pressed soon after another Stop. (claude, stopped before it answers, counts as at work a moment longer) Said alone, without "Couldn't stop": the
/// first one may well be stopping it.
pub const STILL: &str = "Stop was pressed there a moment ago, and it may still be at work. Press Stop again in a few seconds.";
const ENDED: &str = "The turn has ended";

/// How long an agent may take to show that it works, or that it stopped.
// ponytail: a guess, for web-both to measure with the slowest agent
const FRESH: u128 = 3000;
/// How long a turn another one began can be news to who presses Stop.
const NEWS: u128 = 2000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Act { Began, Steered, Stopped }

#[derive(Clone, Debug, PartialEq)]
struct Mark { at: u128, by: u32, act: Act }

fn now() -> u128 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis()) }

impl Mark {
    fn read(said: &str) -> Option<Self> {
        let [at, by, act] = said.split(' ').collect::<Vec<_>>()[..] else { return None };
        let act = match act { "began" => Act::Began, "steered" => Act::Steered, "stopped" => Act::Stopped, _ => return None };
        Some(Self { at: at.parse().ok()?, by: by.parse().ok()?, act })
    }

    /// (one from a clock that was set back since is no news)
    fn within(&self, ms: u128, now: u128) -> bool { now.checked_sub(self.at).is_some_and(|ago| ago < ms) }
}

pub(crate) fn mark(pane: &str, act: Act) {
    let act = match act { Act::Began => "began", Act::Steered => "steered", Act::Stopped => "stopped" };
    mux::tag(pane, "acted", &format!("{} {} {act}", now(), std::process::id()));
}

fn last(pane: &str) -> Option<Mark> { Mark::read(&mux::tagged(pane, "acted")) }

/// A person pressed Stop, whatever comes of it: nothing goes by itself to this agent until one sends something. Written
/// before the wait for the lock, for a turn that ends meanwhile would let the next message go.
pub fn hold(pane: &str) {
    // (tmux takes no name for the pane it is asked from)
    if pane.is_empty() { return; }
    if let Some(pid) = mux::pid(pane) { mux::tag(pane, "held", &pid.to_string()); }
}

/// Why nothing goes by itself to an agent.
enum Hold { Stopped, Limit(String), Failed }

/// A person stopped it, it is at its limit, or its last turn failed otherwise: the next message would fail too and be
/// spent. The limit by its screen, for a codex whose hooks aren't trusted says it nowhere else.
fn hold_of(pane: &str) -> Option<Hold> {
    if pane.is_empty() { return None; }
    let by = mux::tagged(pane, "held");
    if !by.is_empty() && mux::pid(pane).is_some_and(|pid| pid.to_string() == by) { return Some(Hold::Stopped); }
    let (agent, failed) = (mux::tagged(pane, "agent"), mux::tagged(pane, "state") == "failed");
    if (failed || agent == "codex") && let Some(words) = crate::session::at_limit(&agent, &mux::capture(pane)) { return Some(Hold::Limit(words)); }
    failed.then_some(Hold::Failed)
}

/// Why nothing goes by itself to it, said to a person. Every queue asks here, the terminal's and the browser's.
pub fn why_held(pane: &str) -> Option<String> {
    Some(match hold_of(pane)? {
        Hold::Stopped => HELD.into(),
        Hold::Limit(words) => format!("At its limit: {WAITS} {words}"),
        Hold::Failed => format!("Its last turn failed: {WAITS}"),
    })
}

pub fn held(pane: &str) -> bool { hold_of(pane).is_some() }

/// A person's message was sent, not only tried.
pub fn goes_on(pane: &str) { if !pane.is_empty() { mux::untag(pane, "held"); } }

/// Refused for what passes by itself soon.
pub fn passes(why: &str) -> bool { why.contains(BUSY) || why.contains(JUST) }

/// At work by its hook or by its screen. `p` as it was listed just now.
pub(crate) fn works(p: &mux::Pane) -> bool { sub::state(p) == sub::State::Working || draws_work(p) }

fn draws_work(p: &mux::Pane) -> bool {
    let screen = mux::capture(&p.id);
    // (stopped, the call it stopped at still stands above, as if it did that)
    !crate::session::stopped_short(&p.agent, &screen) && crate::session::detail_of(&p.agent, &screen).working
}

/// Words in the agent's box can be a message that was sent this moment, not drawn away yet.
pub(crate) fn just_sent(pane: &str) -> bool { last(pane).is_some_and(|m| m.act != Act::Stopped && m.within(FRESH, now())) }

pub(crate) fn said_to(p: &mux::Pane) -> Act { if works(p) { Act::Steered } else { Act::Began } }

fn rests(p: &mux::Pane, own: bool) -> Result<(), String> {
    if sub::state(p) == sub::State::Waiting || works(p) { return Err(BUSY.into()); }
    let news = |m: Mark| (own || m.by != std::process::id()) && m.act != Act::Stopped && m.within(FRESH, now());
    if last(&p.id).is_some_and(news) { Err(JUST.into()) } else { Ok(()) }
}

/// For what may only begin a turn. This process's own message is no hindrance: the thread in front saw that turn end.
pub(crate) fn at_rest(p: &mux::Pane) -> Result<(), String> { rests(p, false) }

/// For what goes by itself in the thread in front: a message that waited, a helper's report.
pub(crate) fn may_go(p: &mux::Pane) -> Result<(), String> { why_held(&p.id).map_or_else(|| at_rest(p), Err) }

/// For what goes by itself to any other: nobody here saw a turn end, one's own neither.
pub(crate) fn may_go_unseen(p: &mux::Pane) -> Result<(), String> { why_held(&p.id).map_or_else(|| rests(p, true), Err) }

#[derive(Debug, PartialEq)]
enum Stop { Now, Look, Already, Still, Another, Ended }

fn stops(last: Option<&Mark>, works: bool, me: u32, seen: Option<&Mark>, now: u128) -> Stop {
    match last {
        // (at work still: slow to stop, or on a turn begun since that no mallee sent. Not waited for: whoever sees to its rest
        // needs the lock)
        Some(m) if m.act == Act::Stopped && m.within(FRESH, now) => if works { Stop::Still } else { Stop::Already },
        Some(m) if m.act == Act::Began && m.by != me && m.within(NEWS, now) && seen != Some(m) => Stop::Another,
        Some(m) if !works && m.act != Act::Stopped && m.within(FRESH, now) => Stop::Look,
        _ if works => Stop::Now,
        _ => Stop::Ended,
    }
}

/// What the last Stop was refused for, which the next one stops.
static SEEN: Mutex<Option<Mark>> = Mutex::new(None);

/// Stops its turn, or finds that it is being stopped. A message that was only just sent is waited for.
pub(crate) fn stop(pane: &str, agent: &str) -> Result<(), String> {
    loop {
        let p = mux::all_panes().into_iter().find(|p| p.id == pane).ok_or("The agent has ended")?;
        let last = last(pane);
        let seen = SEEN.lock().unwrap().clone();
        match stops(last.as_ref(), works(&p), std::process::id(), seen.as_ref(), now()) {
            Stop::Now => return stopping(pane, || mux::stop(pane, agent)),
            Stop::Look => std::thread::sleep(Duration::from_millis(100)),
            Stop::Already => return Ok(()),
            Stop::Still => return Err(STILL.into()),
            Stop::Another => { *SEEN.lock().unwrap() = last; return Err(ANOTHER_TURN.into()); }
            Stop::Ended => return Err(ENDED.into()),
        }
    }
}

/// `keys` that stop it. Not sent, the next Stop is the first.
pub(crate) fn stopping(pane: &str, keys: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    mark(pane, Act::Stopped);
    keys().inspect_err(|_| mux::untag(pane, "acted"))
}

/// claude stopped before it answers tells its hooks nothing, and would be at work for ever: said for it once it rests, as
/// a session does for the thread in front. Off the screen's thread, with the lock let go.
pub(crate) fn rests_after_stop(p: &mux::Pane) {
    let began = std::time::Instant::now();
    while began.elapsed() < crate::session::STOP_TIMEOUT {
        std::thread::sleep(Duration::from_millis(300));
        // (stopped, claude can be a moment without either sign)
        if began.elapsed() < Duration::from_millis(1500) || draws_work(p) { continue; }
        let Ok(Some(_input)) = mux::pane_lock(&p.id, "input") else { continue };
        if last(&p.id).is_some_and(|m| m.act == Act::Stopped) && mux::tagged(&p.id, "state") == "busy" && !draws_work(p) { mux::tag(&p.id, "state", "done"); }
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_is_for_the_turn_it_was_pressed_for() {
        let mark = |at, by, act| Mark { at, by, act };
        let stop = |last: &Mark, works, seen, now| stops(Some(last), works, 7, seen, now);
        let theirs = mark(1000, 8, Act::Began);
        assert_eq!(stop(&theirs, true, None, 2000), Stop::Another);
        // pressed again, at once
        assert_eq!(stop(&theirs, true, Some(&theirs), 2001), Stop::Now);
        assert_eq!(stop(&theirs, true, None, 3000), Stop::Now, "no news any more");
        assert_eq!(stop(&mark(1000, 8, Act::Steered), true, None, 1100), Stop::Now, "the same turn");
        // one's own, not seen at work yet
        let mine = mark(1000, 7, Act::Began);
        assert_eq!((stop(&mine, false, None, 1500), stop(&mine, true, None, 1500), stop(&mine, false, None, 4000)), (Stop::Look, Stop::Now, Stop::Ended));
        // two stops are one key, unless it works on
        let stopped = mark(1000, 8, Act::Stopped);
        assert_eq!((stop(&stopped, true, None, 1500), stop(&stopped, false, None, 1500)), (Stop::Still, Stop::Already));
        assert_eq!((stop(&stopped, true, None, 4000), stop(&stopped, false, None, 4000)), (Stop::Now, Stop::Ended));
        assert_eq!((stops(None, true, 7, None, 0), stops(None, false, 7, None, 0)), (Stop::Now, Stop::Ended));
    }

    #[test]
    fn a_mark_is_read_as_it_was_written_and_no_other() {
        assert_eq!(Mark::read("1000 7 began"), Some(Mark { at: 1000, by: 7, act: Act::Began }));
        for other in ["", "1000 7", "1000 7 slept", "x 7 began", "1000 7 began more"] { assert_eq!(Mark::read(other), None, "{other}"); }
        assert!(!Mark { at: 2000, by: 7, act: Act::Began }.within(FRESH, 1000), "the clock was set back");
    }
}
