//! What was last done to an agent, on its pane, where every mallee that types there sees it: the terminal and the browser
//! follow one thread at once, and an agent takes a moment to show what was typed. All of this is looked at and written with
//! the pane's input lock held, but for `hold`.
use crate::{mux, readers::usage, sub, switching};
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
pub const STILL: &str = "Stop was pressed there a moment ago. Press it again in a few seconds.";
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

/// When something was last typed there by mallee, or its screen last changed: a turn begun in its own window shows only there.
// ponytail: a window made larger draws anew, and counts
pub(crate) fn acted_at(pane: &str) -> Option<u64> {
    let drawn = (mux::under() == mallee_mux::Mux::Tmux).then(|| crate::tmux::run(&["display-message", "-p", "-t", pane, "#{window_activity}"]).ok()?.trim().parse::<u64>().ok()).flatten();
    drawn.map(|s| s * 1000).max(last(pane).and_then(|m| u64::try_from(m.at).ok()))
}

/// In milliseconds.
pub fn now() -> u128 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis()) }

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
    if crate::api::side::enabled() && !matches!(act, Act::Stopped) { crate::kept::record_stop(pane, false); }
    let act = match act { Act::Began => "began", Act::Steered => "steered", Act::Stopped => "stopped" };
    mux::tag(pane, "acted", &format!("{} {} {act}", now(), std::process::id()));
}

fn known(words: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    words.split_whitespace().for_each(|w| w.hash(&mut h));
    format!("{:016x}", h.finish())
}

/// These words went to the agent from the terminal. It can hold them back until its turn is over, and no turn has them till
/// then: so they are noted on its pane, by a number and not as they read. The last five.
pub(crate) fn went(pane: &str, words: &str) {
    let Some(pid) = mux::pid(pane) else { return };
    let (new, before) = (format!("{} {pid} {}", now(), known(words)), mux::tagged(pane, "went"));
    let all: Vec<_> = std::iter::once(new.as_str()).chain(before.split(',').filter(|w| !w.is_empty())).take(5).collect();
    mux::tag(pane, "went", &all.join(","));
}

/// `ms` before now, by this computer's clock; None: before all time.
pub(crate) fn before_now(ms: u64) -> Option<u64> { u64::try_from(now()).ok()?.checked_sub(ms) }

/// Whether they went to the agent that is there now, in the last `age` ms. In doubt they didn't: words told twice are seen,
/// those that never went are not.
// ponytail: not noted: a send that ended unsure, and one to a helper without a screen. Without hooks a /new in between isn't
// seen: the page says then that they may have arrived, and "Send it again" types them
pub(crate) fn went_since(pane: &str, words: &str, age: u64) -> bool {
    let Some(since) = before_now(age).filter(|_| !pane.is_empty()) else { return false };
    let (all, pid, words) = (mux::tagged(pane, "went"), mux::pid(pane).map(|p| p.to_string()), known(words));
    all.split(',').any(|w| match w.split(' ').collect::<Vec<_>>()[..] {
        [at, by, said] => at.parse().is_ok_and(|at: u64| at >= since) && Some(by) == pid.as_deref() && said == words,
        _ => false,
    })
}

fn last(pane: &str) -> Option<Mark> { Mark::read(&mux::tagged(pane, "acted")) }

/// When mallee last sent it something, in seconds since 1970; a Stop is nothing sent.
pub(crate) fn last_at(pane: &str) -> Option<i64> { last(pane).filter(|m| m.act != Act::Stopped).map(|m| (m.at / 1000) as i64) }

/// A person pressed Stop, whatever comes of it: nothing goes by itself to this agent until one sends something. Written
/// before the wait for the lock, for a turn that ends meanwhile would let the next message go. Where another agent took this
/// one's place just now, that one is stopped: `sub::replace` can have looked for this mark already.
pub fn hold(pane: &str) {
    // (tmux takes no name for the pane it is asked from)
    if pane.is_empty() { return; }
    if let Some(pid) = mux::pid(pane) {
        mark_as(pane, pid, now());
    }
    let mut next = mux::tagged(pane, "replaced_by");
    // (closed by now, it says nothing more)
    if next.is_empty() && mux::pid(pane).is_none() {
        let new = |p: &mux::Pane| mux::tagged(&p.id, "replaced").split(' ').next() == Some(pane);
        next = mux::all_panes().into_iter().find(new).map_or(String::new(), |p| p.id);
    }
    if next != pane { hold(&next); }
}

fn mark_as(pane: &str, pid: u32, at: u128) {
    // (a label of its own: a mallee from before it compares all of "held". First, or the mark would have the time of an older one)
    mux::tag(pane, "held_at", &at.to_string());
    mux::tag(pane, "held", &pid.to_string());
}

/// The mark of a Stop of all agents, by its time (`halt::mark`).
pub(crate) fn mark_held(pane: &str, at: u128) { if let Some(pid) = mux::pid(pane) { mark_as(pane, pid, at); } }

/// Stopped by a person at this time or later (`now`), and sent nothing since. A mark without a time is an older one.
pub(crate) fn stopped_since(pane: &str, since: u128) -> bool {
    stopped(pane) && held_at(pane) >= since
}

pub(crate) const STOPPED_FIRST: &str = "Stopped before your message went. Nothing was sent.";

/// Whether a person stopped the agent that is there now, and sent it nothing since.
pub(crate) fn stopped(pane: &str) -> bool {
    let by = mux::tagged(pane, "held");
    !by.is_empty() && mux::pid(pane).is_some_and(|pid| pid.to_string() == by)
}

/// The agent in place of one stopped `since` then is as stopped: what waits still waits for a person.
pub(crate) fn carry_hold(old: &str, new: &str, since: u128) { if stopped_since(old, since) { hold(new); } }

/// Why nothing goes by itself to an agent.
enum Hold { Stopped, All, Limit(String), Failed, Switch(switching::Switch) }

/// A person stopped it, it is at its limit, or its last turn failed otherwise: the next message would fail too and be
/// spent. The limit by its screen, for a codex whose hooks aren't trusted says it nowhere else.
fn hold_of(pane: &str) -> Option<Hold> {
    if pane.is_empty() { return None; }
    if crate::halt::of(pane).is_some() { return Some(Hold::All); }
    if stopped(pane) { return Some(Hold::Stopped); }
    let (agent, failed) = (mux::tagged(pane, "agent"), mux::tagged(pane, "state") == "failed");
    if (failed || agent == "codex") && let Some(words) = crate::session::at_limit(&agent, &mux::capture(pane)) { return Some(Hold::Limit(words)); }
    if let Some(at) = menu_until(pane, &agent, || mux::capture(pane)) { return Some(Hold::Limit(at.map_or(NO_END.into(), |at| format!("It goes on {at}.")))); }
    // in other words than those known, or none: its file says it, also where its hooks go on saying that it works
    let conversation = conversation(pane);
    let refused = failed || refused_at(pane, &agent, &conversation).is_some();
    if refused {
        match usage::refused(&agent, &conversation, 5) {
            Some(usage::Refused::Until(l)) => return Some(Hold::Limit(goes_on_at(&l).map_or(NO_END.into(), |at| format!("It goes on {at}.")))),
            // (refused by its file, and nothing says at which limit)
            None if usage::turn_refused(&agent, &conversation).is_some() => return Some(Hold::Limit(NO_END.into())),
            _ => {}
        }
    }
    // (after the limit, which holds more: helpers' reports too)
    if let Some(s) = switching::failed(pane) { return Some(Hold::Switch(s)); }
    refused.then_some(Hold::Failed)
}

const NO_END: &str = "Its end is not known.";

/// As `Pane::conversation`, of one that isn't listed.
fn conversation(pane: &str) -> String {
    let session = mux::tagged(pane, "session");
    if session.is_empty() { mux::tagged(pane, "conv") } else { session }
}

/// When its last turn was refused at its limit, by its file, with nothing sent since.
// ponytail: a command (/model) typed by mallee counts as sent, though it begins no turn: then its hooks and its screen alone say
// how it does, until the next refusal. Typed into its own window after one, it is at its limit until its file has the new turn
fn refused_at(pane: &str, agent: &str, conversation: &str) -> Option<i64> {
    let at = usage::turn_refused(agent, conversation)?;
    // (another machine's files aren't here)
    if !mux::tagged(pane, "machine").is_empty() { return None; }
    let sent = last_at(pane).max(mux::tagged(pane, "sent").parse().ok());
    sent.is_none_or(|sent| at >= sent).then_some(at)
}

/// Whether the last thing in its own file is that it was refused at its limit, whatever was sent since.
pub(crate) fn last_refused(p: &mux::Pane) -> bool {
    // (another machine's files aren't here)
    p.machine.is_empty() && usage::turn_refused(&p.agent, p.conversation()).is_some()
}

/// For what an agent sends to another (`mallee sub ask`): not to one at its limit, for as long as that is the last thing in its
/// own file, whatever was sent since. A person's own words go to it all the same: they may have bought more.
pub(crate) fn may_ask(p: &mux::Pane) -> Result<(), String> {
    if let Some(says) = menu_says(&p.id, &p.agent, || mux::capture(&p.id)) { return Err(format!("{} is {says}. Nothing was sent.", p.actor())); }
    if !last_refused(p) { return Ok(()); }
    match usage::refused(&p.agent, p.conversation(), 5) {
        Some(usage::Refused::Over) => Ok(()),
        r => Err(format!("{} is {}. Nothing was sent.", p.actor(), said(r.as_ref()))),
    }
}

/// For a person's own message from the browser: also to one at its limit whose hooks and screen still say that it works. A
/// question open there and a message of this moment hold it as ever. And whether it is at its limit.
pub(crate) fn takes_a_persons(p: &mux::Pane) -> Result<bool, String> {
    // (pi takes a person's words into its turn, and the page doesn't know of one that only its spinner shows)
    let unsaid = || p.agent == "pi" && !matches!(sub::state(p), sub::State::Working | sub::State::Waiting);
    if !last_refused(p) { return at_rest(p).or_else(|e| if unsaid() { no_news(p, false) } else { Err(e) }).map(|()| false); }
    if sub::state(p) == sub::State::Waiting { return Err(BUSY.into()); }
    no_news(p, false).map(|()| true)
}

fn goes_on_at(l: &usage::Limit) -> Option<String> {
    l.resets_at.map(|at| crate::readers::clock(at, crate::session::now(), crate::readers::offset))
}

/// Said of one refused at a limit whose time has come.
pub const OVER: &str = "limit over, it can go on";

fn said(refused: Option<&usage::Refused>) -> String {
    let at = match refused {
        Some(usage::Refused::Over) => return OVER.into(),
        Some(usage::Refused::Until(l)) => goes_on_at(l),
        None => None,
    };
    until_said(at)
}

fn until_said(at: Option<String>) -> String {
    at.map_or_else(|| format!("{}, end not known", sub::AT_LIMIT), |at| format!("{} until {at}", sub::AT_LIMIT))
}

/// agy tells its limit on its screen alone, by a menu that stands there: until when, None where that isn't known. Another
/// machine's clock isn't this one's.
fn menu_until(pane: &str, agent: &str, screen: impl FnOnce() -> String) -> Option<Option<String>> {
    if agent != "agy" { return None; }
    let screen = screen();
    mallee_threads::usage::menu_stands(agent, &screen).then(|| {
        mallee_threads::usage::on_screen(agent, &screen).filter(|_| mux::tagged(pane, "machine").is_empty()).and_then(|l| goes_on_at(&l))
    })
}

/// `menu_until` in the words of every list.
pub(crate) fn menu_says(pane: &str, agent: &str, screen: impl FnOnce() -> String) -> Option<String> { menu_until(pane, agent, screen).map(until_said) }

/// Why nothing should be started on this model now ("" the agent as a whole), in the same words: only a limit that is known to be
/// reached, with its end, in seconds since 1970. `conversation`: of the account that has it, "" the usual one. Reads the
/// agent's files: off the screen's thread.
pub fn at_limit(agent: &str, conversation: &str, model: &str) -> Option<(String, i64)> {
    let l = usage::at_limit(agent, &usage::account_of(agent, conversation), model)?;
    let ends = l.resets_at?;
    // (of a model, not of an agent)
    Some((format!("{}: goes on {}", sub::LIMIT, goes_on_at(&l)?), ends))
}

/// How an agent stands whose last turn was refused at its limit, in words: until when, or that it is over.
pub(crate) fn until(agent: &str, conversation: &str) -> String { said(usage::refused(agent, conversation, 300).as_ref()) }

/// `until`, where its file says that its last turn ended so and nothing was sent since, whatever its hooks and its screen still
/// say. For every list: nobody need have it open.
pub fn limited(p: &mux::Pane) -> Option<String> {
    refused_at(&p.id, &p.agent, p.conversation()).map(|_| until(&p.agent, p.conversation()))
        .or_else(|| menu_says(&p.id, &p.agent, || mux::capture(&p.id)))
}

/// The agents listed as at work or failed that are at their limit, marked so; agy, which has no hooks, whatever it is listed
/// as. Off the screen's thread.
// ponytail: one look at each agy's screen every 2 s
pub fn limits(panes: &mut [mux::Pane]) {
    let may_be = |p: &&mut mux::Pane| p.agent == "agy" && p.alive != Some(false) || matches!(sub::State::word(&p.state), Some(sub::State::Working | sub::State::Failed));
    for p in panes.iter_mut().filter(may_be) {
        if let Some(says) = limited(p) { (p.state, p.limit) = ("failed".into(), says); }
    }
}

/// Why nothing goes by itself to it, said to a person. Every queue asks here, the terminal's and the browser's.
pub fn why_held(pane: &str) -> Option<String> {
    Some(match hold_of(pane)? {
        Hold::Stopped => HELD.into(),
        Hold::All => crate::halt::HELD.into(),
        Hold::Limit(words) => format!("At its limit: {WAITS} {words}"),
        Hold::Failed => format!("Its last turn failed: {WAITS}"),
        Hold::Switch(s) => format!("The switch to {} didn't happen{}: {WAITS}", if s.agent.is_empty() { &s.model } else { &s.agent }, s.why.map(|w| format!(", {}", w.said())).unwrap_or_default()),
    })
}

pub fn held(pane: &str) -> bool { hold_of(pane).is_some() }

/// A person's message was sent, not only tried; they sent it at `since` (`now`). A Stop pressed after that, while it was typed,
/// is of this turn, and holds on.
pub fn goes_on(pane: &str, since: u128) {
    if pane.is_empty() { return; }
    switching::seen(pane);
    crate::halt::let_go(pane, since);
    if stopped_since(pane, since) { return; }
    mux::untag(pane, "held");
    // (pressed between that look and this: its time is written before its mark)
    if held_at(pane) >= since { hold(pane); }
}

/// (one from a clock that was set back since is an older one, or nothing a person sends would end it)
pub(crate) fn held_at(pane: &str) -> u128 { mux::tagged(pane, "held_at").parse().ok().filter(|at| *at <= now()).unwrap_or(0) }

/// Refused for what passes by itself soon.
pub fn passes(why: &str) -> bool { [BUSY, JUST, switching::FIRST, switching::GOING].iter().any(|w| why.contains(w)) }

/// At work by its hook or by its screen. `p` as it was listed just now.
pub(crate) fn works(p: &mux::Pane) -> bool { sub::state(p) == sub::State::Working || draws_work(p) }

pub(crate) fn draws_work(p: &mux::Pane) -> bool {
    let looks = || shows_work(&p.agent, &crate::tmux::screen(&p.id, &p.agent));
    // (inside a turn, before it tries again or goes on compacted, pi has no spinner for a moment)
    looks() || p.agent == "pi" && { std::thread::sleep(Duration::from_millis(150)); looks() }
}

fn shows_work(agent: &str, screen: &str) -> bool {
    // (stopped, the call it stopped at still stands above, as if it did that)
    !crate::session::stopped_short(agent, screen) && (crate::session::detail_of(agent, screen).working || agent == "pi" && crate::koala::pi_works(screen))
}

/// Words in the agent's box can be a message that was sent this moment, not drawn away yet.
pub(crate) fn just_sent(pane: &str) -> bool { last(pane).is_some_and(|m| m.act != Act::Stopped && m.within(FRESH, now())) }

/// (refused at its limit it begins one, whatever its screen still draws)
pub(crate) fn said_to(p: &mux::Pane) -> Act {
    if refused_at(&p.id, &p.agent, p.conversation()).is_none() && works(p) { Act::Steered } else { Act::Began }
}

fn rests(p: &mux::Pane, own: bool) -> Result<(), String> {
    if sub::state(p) == sub::State::Waiting || works(p) { return Err(BUSY.into()); }
    no_news(p, own)
}

/// Nothing was sent to it a moment ago (`own`: by this process neither).
pub(crate) fn no_news(p: &mux::Pane, own: bool) -> Result<(), String> {
    let news = |m: Mark| (own || m.by != std::process::id()) && m.act != Act::Stopped && m.within(FRESH, now());
    if last(&p.id).is_some_and(news) { Err(JUST.into()) } else { Ok(()) }
}

/// For what may only begin a turn. This process's own message is no hindrance: the thread in front saw that turn end.
pub(crate) fn at_rest(p: &mux::Pane) -> Result<(), String> { rests(p, false) }

/// Why a helper's report doesn't go to its lead now: a person stopped that, or it is at its limit, until the time it said
/// itself. After another failure, of a turn or a switch, it goes: a lead that failed once would else wait for a person all night.
// ponytail: one that goes into a turn that fails is told all the same; it stands in the lead's thread
pub(crate) fn why_no_report(pane: &str) -> Option<String> {
    match hold_of(pane)? {
        Hold::Stopped => Some(HELD.into()),
        Hold::All => Some(crate::halt::HELD.into()),
        Hold::Limit(words) if !limit_over(pane, &words) => Some(format!("At its limit. {words}")),
        _ => None,
    }
}

pub(crate) fn may_report(p: &mux::Pane) -> Result<(), String> { why_no_report(&p.id).map_or_else(|| switching::may_go(&p.id).and_then(|()| at_rest(p)), Err) }

/// Whether the time has come that it named, counted from the turn that was refused: "4:59 PM" said at 2 PM is today's,
/// whenever that is looked at. Where the words name none, its file does; else it is over once a person sends something.
// ponytail: typed straight into its window and refused in the very same words, it counts from the refusal before
fn limit_over(pane: &str, words: &str) -> bool {
    let now = crate::session::now();
    let (turn, kept) = (last(pane).map_or(0, |m| (m.at / 1000) as i64), mux::tagged(pane, "limit_seen"));
    let from = match kept.splitn(3, ' ').collect::<Vec<_>>()[..] {
        [from, of, said] if of == turn.to_string() => if said == words { from.parse().unwrap_or(now) } else { now },
        _ => if turn > 0 { turn } else { now },
    };
    let seen = format!("{from} {turn} {words}");
    if kept != seen { mux::tag(pane, "limit_seen", &seen); }
    // (how far this machine is from UTC, which std doesn't say)
    let zone = std::process::Command::new("date").arg("+%z").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    // ("resets Mon 3pm", or no time at all: its file has it to the second)
    resets(words, &zone, from).map_or_else(|| usage::refused(&mux::tagged(pane, "agent"), &conversation(pane), 5) == Some(usage::Refused::Over), |at| now >= at)
}

/// When a limit is over by its agent's words ("try again at Dec 26th, 2026 4:59 PM", "resets 4:59pm", "resets Dec 26 at
/// 3am") said at `from`, a minute later to be sure. `zone` as `date` says it: +0100.
fn resets(words: &str, zone: &str, from: i64) -> Option<i64> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let low = words.to_lowercase();
    let said = ["try again at ", "resets "].iter().find_map(|k| low.split_once(k)).map(|(_, said)| said)?;
    let (mut month, mut day, mut year, mut clock) = (None, None, None, None);
    let mut words = said.split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')')).map(|w| w.trim_end_matches('.')).filter(|w| !w.is_empty()).peekable();
    while let (Some(w), None) = (words.next(), clock) {
        let (digits, rest) = w.split_at(w.find(|c: char| !c.is_ascii_digit()).unwrap_or(w.len()));
        let half = [rest, words.peek().copied().unwrap_or("")].into_iter().find_map(|w| w.strip_suffix("am").map(|_| 0).or(w.strip_suffix("pm").map(|_| 12)));
        match digits.parse::<i64>() {
            // ponytail: a weekday is not worked out: held until a person sends something
            Err(_) if ["mon", "tue", "wed", "thu", "fri", "sat", "sun"].iter().any(|d| w.starts_with(d)) => return None,
            Err(_) => month = month.or(MONTHS.iter().position(|m| w.starts_with(m)).map(|m| m + 1)),
            Ok(n) if digits.len() == 4 => year = Some(n),
            Ok(n) if matches!(rest, "st" | "nd" | "rd" | "th") || rest.is_empty() && month.is_some() && day.is_none() => day = Some(n),
            Ok(n) => {
                let minutes = rest.strip_prefix(':').and_then(|r| r.get(..2)).map_or(Some(0), |m| m.parse::<i64>().ok())?;
                clock = Some((half.map_or(n, |half| n % 12 + half), minutes));
            }
        }
    }
    let (hour, minutes) = clock?;
    let (sign, zone) = zone.split_at_checked(1)?;
    let away = (zone.get(..2)?.parse::<i64>().ok()? * 60 + zone.get(2..4)?.parse::<i64>().ok()?) * if sign == "-" { -60 } else { 60 };
    let today = crate::types::rfc3339(from + away);
    let today = today.get(..10)?;
    let on = |date: &str| crate::types::seconds(&format!("{date}T{hour:02}:{minutes:02}:00Z")).map(|at| at - away + 60);
    let (Some(month), Some(day)) = (month, day) else { return on(today).map(|at| if at <= from { at + 86400 } else { at }) };
    let this: i64 = today.get(..4)?.parse().ok()?;
    let at = |year: i64| on(&format!("{year:04}-{month:02}-{day:02}"));
    match year {
        Some(year) => at(year),
        // said in December of a day in January
        None => at(this).filter(|at| at + 86400 > from).or_else(|| at(this + 1)),
    }
}

/// For what goes by itself in the thread in front: a message that waited.
pub(crate) fn may_go(p: &mux::Pane) -> Result<(), String> { why_held(&p.id).map_or_else(|| switching::may_go(&p.id).and_then(|()| at_rest(p)), Err) }

/// For what goes by itself to any other: nobody here saw a turn end, one's own neither.
pub(crate) fn may_go_unseen(p: &mux::Pane) -> Result<(), String> { why_held(&p.id).map_or_else(|| switching::may_go(&p.id).and_then(|()| rests(p, true)), Err) }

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
        mux::may_key(pane, agent)?;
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
    keys().inspect(|_| { if crate::api::side::enabled() { crate::kept::record_stop(pane, true); } }).inspect_err(|_| mux::untag(pane, "acted"))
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

/// A turn is at work, or it is over and nobody looked at it yet.
const RAN: &str = "ran";
pub(crate) const UNREAD: &str = "unread";
/// How long whoever has a thread in sight has to say so once its turn is over: a look at the list, every 2 s, and some more.
const IN_SIGHT: Duration = Duration::from_secs(3);

type Over = std::collections::BTreeMap<String, std::time::Instant>;

/// What finished and was not looked at yet, by the list of agents that the terminal, the browser and a phone each read
/// every 2 s. It stands on the agent's pane, so it is marked once, whoever saw it work or end, and read for all of them.
/// `front`: the pane in sight here, "" for none. `screen`: what one without hooks (agy, grok) does, by its screen; None where
/// nobody looked. Off the screen's thread.
// ponytail: a turn that begins and ends between two looks is not seen; its hooks could write the sign themselves
pub fn turns(panes: &mut [mux::Pane], front: &str, screen: impl Fn(&mux::Pane) -> Option<sub::State>) {
    static OVER: Mutex<Over> = Mutex::new(Over::new());
    looks(panes, front, &screen, &mut OVER.lock().unwrap_or_else(|e| e.into_inner()), IN_SIGHT);
}

fn looks(panes: &mut [mux::Pane], front: &str, screen: &dyn Fn(&mux::Pane) -> Option<sub::State>, over: &mut Over, in_sight: Duration) {
    // (koala itself is always there to be spoken to, and what a helper did its lead has read)
    let home = crate::tmux::session(&crate::config_file("agent").to_string_lossy());
    let bare = |p: &mux::Pane| p.state.is_empty();
    let does = |p: &mux::Pane| if bare(p) { screen(p) } else { sub::State::word(&p.state) };
    let done = |p: &mux::Pane| match does(p) { Some(sub::State::Done) => true, Some(sub::State::Idle) => bare(p), _ => false };
    over.retain(|id, _| panes.iter().any(|p| p.id == *id && p.turn == RAN && done(p)));
    for p in panes.iter_mut().filter(|p| !p.helper() && p.session != home) {
        if does(p) == Some(sub::State::Working) {
            if p.turn != RAN { mux::tag(&p.id, "turn", RAN); }
        } else if p.turn.is_empty() || !done(p) {
        } else if p.id == front {
            ended(p, false);
        } else if p.turn == RAN && over.entry(p.id.clone()).or_insert_with(std::time::Instant::now).elapsed() >= in_sight {
            ended(p, true);
        }
    }
}

/// Says that its turn is over, if it still is as it was listed: another may have said so since, and somebody read it.
fn ended(p: &mut mux::Pane, unread: bool) {
    let Ok(Some(_turn)) = mux::pane_lock(&p.id, "turn") else { return };
    let is = |k: &str, v: &str| mux::try_tagged(&p.id, k).is_ok_and(|now| now == v);
    // (one started in a terminal of yours has its state elsewhere)
    if !is("turn", &p.turn) || (p.terminal.is_none() && !is("state", &p.state)) { return; }
    // ponytail: stopped by a person, that is no news to them; one that goes on in its own screen after it isn't told apart
    if unread && !stopped(&p.id) {
        mux::tag(&p.id, "turn", UNREAD);
        p.turn = UNREAD.into();
    } else {
        mux::untag(&p.id, "turn");
        p.turn.clear();
    }
}

/// Somebody looked at it. A turn that began since keeps its sign.
pub fn read(pane: &str) {
    if mux::tagged(pane, "turn") == UNREAD { mux::untag(pane, "turn"); }
}

#[cfg(test)]
pub(crate) fn a_turn_that_ended_is_unread_once(pane: &str) {
    const SOON: Duration = Duration::from_millis(100);
    let listed = || mux::all_panes().into_iter().filter(|p| p.id == pane).collect::<Vec<_>>();
    let look = |over: &mut Over, front: &str| { let mut panes = listed(); looks(&mut panes, front, &|_| None, over, SOON); panes[0].unread() };
    let state = |now: &str| mux::tag(pane, "state", now);
    let waits = || std::thread::sleep(SOON * 2);
    let (mut browser, mut terminal) = (Over::new(), Over::new());
    mux::untag(pane, "held");
    mux::untag(pane, "turn");
    // done before anybody saw it work: no news
    state("done");
    for _ in 0..2 { assert!(!look(&mut browser, "")); waits(); }
    // the browser alone
    let turn = |browser: &mut Over| { state("busy"); look(browser, ""); assert_eq!(mux::tagged(pane, "turn"), RAN); state("done"); };
    turn(&mut browser);
    assert!(!look(&mut browser, ""), "whoever has it in sight says so first");
    waits();
    assert!(look(&mut browser, "") && listed()[0].unread());
    // both: read in one, the other's older list brings it not back, nor do its later looks
    turn(&mut browser);
    let (mut old, _) = (listed(), (look(&mut browser, ""), look(&mut terminal, "")));
    waits();
    assert!(look(&mut browser, ""));
    read(pane);
    looks(&mut old, "", &|_| None, &mut terminal, SOON);
    for _ in 0..2 { assert!(!look(&mut terminal, "") && !look(&mut browser, "") && mux::tagged(pane, "turn").is_empty()); waits(); }
    // in sight in one of them
    turn(&mut browser);
    assert!(!look(&mut browser, "") && !look(&mut terminal, pane));
    waits();
    assert!(!look(&mut browser, "") && mux::tagged(pane, "turn").is_empty());
    // opened later
    turn(&mut browser);
    look(&mut browser, "");
    waits();
    assert!(look(&mut browser, "") && !look(&mut terminal, pane) && !look(&mut browser, ""));
    // stopped by a person; not when that was the agent before this one
    for (held, unread) in [(listed()[0].pid, false), (1, true)] {
        turn(&mut browser);
        mux::tag(pane, "held", &held.to_string());
        look(&mut browser, "");
        waits();
        assert_eq!((look(&mut browser, ""), mux::tagged(pane, "turn").as_str()), (unread, if unread { UNREAD } else { "" }));
    }
    mux::untag(pane, "held");
    // read as the next turn begins: that one is told of too
    turn(&mut browser);
    read(pane);
    assert_eq!(mux::tagged(pane, "turn"), RAN);
    // a helper's is its lead's to read; one started from a shell has none
    for (parent, sign) in [("%99999", ""), ("-", RAN)] {
        mux::untag(pane, "turn");
        mux::tag(pane, "parent", parent);
        state("busy");
        look(&mut browser, "");
        assert_eq!(mux::tagged(pane, "turn"), sign, "{parent}");
    }
    mux::untag(pane, "parent");
    // the same words are known again, those before the last too, and only from then on
    for words in ["Paint the  gate", "And the fence"] { went(pane, words); }
    assert!(went_since(pane, "Paint the gate\n", 60_000) && went_since(pane, "And the fence", 60_000));
    waits();
    assert!(!went_since(pane, "And the shed", 60_000) && !went_since(pane, "And the fence", 1) && !went_since(pane, "And the fence", u64::MAX));
    // no hooks: by its screen, for who looks at that
    use sub::State::{Idle, Waiting, Working};
    mux::untag(pane, "state");
    mux::untag(pane, "turn");
    let mut sees = |does: Option<sub::State>, front: &str| {
        waits();
        looks(&mut listed(), front, &|_| does, &mut browser, SOON);
        mux::tagged(pane, "turn")
    };
    assert_eq!([Some(Idle), Some(Idle), None].map(|s| sees(s, "")), [""; 3], "at rest before anybody saw it work");
    // a moment at rest between two steps is no end, nor is a question
    assert_eq!([Some(Working), Some(Idle), Some(Working), Some(Idle), Some(Waiting), Some(Idle)].map(|s| sees(s, "")), [RAN; 6]);
    assert_eq!([Some(Idle), None].map(|s| sees(s, "")), [UNREAD; 2]);
    assert!(listed()[0].unread());
    assert_eq!([sees(Some(Idle), pane), sees(Some(Working), pane), sees(Some(Idle), pane)], ["", RAN, ""], "in sight");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pi without mallee's hooks says no state: a switch or a message that waits would go into its turn.
    #[test]
    fn a_pi_without_hooks_works_while_its_spinner_turns() {
        let screen = |over: &str| format!("> Fix it\n\n{over}\n────────\n \n────────\n0.0%/1.0M (auto)   gemini-4-neon • xhigh");
        assert!(shows_work("pi", &screen("⠹ Working...")));
        assert!(!shows_work("pi", &screen("Done.")) && !shows_work("claude", &screen("⠹ Working...")));
    }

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

#[cfg(test)]
mod limit {
    #[test]
    fn a_limit_is_over_at_the_time_the_agent_named() {
        let at = |t: &str| crate::types::seconds(t).unwrap();
        // said at 21:00 on the 22nd, an hour ahead of UTC
        let over = |words: &str| super::resets(words, "+0100", at("2026-12-22T20:00:00Z"));
        for (words, when) in [
            ("You've hit your usage limit. Visit the page to purchase more credits or try again at Dec 26th, 2026 4:59 PM.", "2026-12-26T15:59:00Z"),
            ("Try again at 11:05 PM.", "2026-12-22T22:05:00Z"),
            ("You've hit your limit · resets 4:59pm", "2026-12-23T15:59:00Z"),
            ("You've hit your limit · resets 12am (Europe/Rome)", "2026-12-22T23:00:00Z"),
            ("You've hit your limit · resets Jan 3 at 3am", "2027-01-03T02:00:00Z"),
        ] { assert_eq!(over(words), Some(at(when) + 60), "{words}"); }
        for none in ["You've hit your usage limit. Upgrade to go on.", "You've hit your limit · resets Mon 3pm"] { assert_eq!(over(none), None, "{none}"); }
    }
}
