//! Whether anyone looks at this mallee, as its terminal's focus says. What is asked of git, opencode and
//! other machines only to be shown waits longer while no one does. What agents wait on never does.
//! A program that says nothing of it (the desktop, `mallee serve`) is looked at.
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Looked at; how many times that, or the terminal's size, has changed; how many times someone looked again.
static NOW: Mutex<(bool, u64, u64)> = Mutex::new((true, 0, 0));
static CHANGED: Condvar = Condvar::new();

fn now() -> (bool, u64, u64) {
    *NOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// The terminal came in front, went behind, or changed size.
pub fn looked(on: bool) {
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    let again = on && !now.0;
    mallee_branches::looked(on);
    // what opencode said while no one looked will not do
    if again { crate::readers::opencode::ask_again(); }
    *now = (on, now.1 + 1, now.2 + u64::from(again));
    CHANGED.notify_all();
}

/// Something new is there to be listed, though nobody looked away: as if someone looked again.
pub(crate) fn look_again() {
    NOW.lock().unwrap_or_else(|e| e.into_inner()).2 += 1;
}

pub fn on() -> bool {
    now().0
}

/// Another number each time `looked` is told something.
pub fn turn() -> u64 {
    now().1
}

/// Another number each time someone looks again.
pub fn looks() -> u64 {
    now().2
}

/// How often to do what is only to be seen.
pub fn every(looked: Duration, away: Duration) -> Duration {
    if on() { looked } else { away }
}

/// Waits as long as `every` says, or until someone looks again or changes the size.
pub fn wait(looked: Duration, away: Duration) {
    let began = Instant::now();
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    let turn = now.1;
    while !(now.0 && now.1 != turn) {
        let Some(left) = (if now.0 { looked } else { away }).checked_sub(began.elapsed()).filter(|d| !d.is_zero()) else { return };
        now = CHANGED.wait_timeout(now, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

#[cfg(test)]
#[test]
fn a_wait_away_ends_as_soon_as_someone_looks() {
    let long = Duration::from_secs(60);
    looked(false);
    assert_eq!(every(Duration::ZERO, long), long);
    let waits = std::thread::spawn(move || { let t = Instant::now(); wait(Duration::ZERO, long); t.elapsed() });
    std::thread::sleep(Duration::from_millis(50));
    assert!(!waits.is_finished(), "waits while no one looks");
    looked(true);
    assert!(waits.join().unwrap() < Duration::from_secs(5));
}
