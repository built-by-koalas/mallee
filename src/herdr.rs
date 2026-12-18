//! What mallee tells the terminal it runs in. Its state, as OSC 7501: Herdr lists a terminal
//! that reports one as an agent (working, blocked, done, idle). Kitty rejects that code.
//! And its title, the conversation's first words, so two mallees do not read the same.
//! A tab beside mallee's for the agent's own screen, and Herdr's focus moved, are mallee-mux's.

pub use mallee_mux::herdr::{go, in_tab};

/// The report of a state: idle, working, blocked or done.
pub fn status(state: &str) -> String {
    format!("\x1b]7501;state={state}:app=mallee\x1b\\")
}

/// The title: one line, no control characters, at most 60 characters.
pub fn title(text: &str) -> String {
    let line: String = text.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).take(60).collect();
    format!("\x1b]2;{}\x07", if line.trim().is_empty() { "Mallee" } else { line.trim() })
}

/// What mallee's subs do, in a few words for its title ("subs: 1 asks, 2 working"); "" with none at it.
pub fn subs(states: &[&str]) -> String {
    let said: Vec<String> = ["asks", "working", "done"].iter().map(|s| (states.iter().filter(|t| *t == s).count(), s)).filter(|(n, _)| *n > 0).map(|(n, s)| format!("{n} {s}")).collect();
    if said.is_empty() { String::new() } else { format!("subs: {}", said.join(", ")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_its_state_and_a_clean_title() {
        assert_eq!(status("working"), "\x1b]7501;state=working:app=mallee\x1b\\");
        assert_eq!(title("fix the\x1b tabs\nand more"), "\x1b]2;fix the tabs\x07");
        assert_eq!(title("  "), "\x1b]2;Mallee\x07");
        assert_eq!(title(&"x".repeat(80)).chars().count(), 60 + 5);
        assert_eq!(subs(&["", "working", "asks", "resting", "working"]), "subs: 1 asks, 2 working");
        assert_eq!(subs(&["", "resting", "ended"]), "");
    }
}
