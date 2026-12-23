//! Each agent's icon, one table for every app: its official logo (a 64×64 PNG shipped in the binary),
//! the mark drawn where no picture can be, and its colour. The terminal draws the logo through kitty's
//! graphics and falls back to the mark; the browser draws the logo.

/// An agent's icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Icon {
    /// the official logo, a 64×64 PNG; None for an agent mallee has no logo of
    pub png: Option<&'static [u8]>,
    /// the mark where no picture can be drawn: each its own shape, so it reads without colour too
    pub mark: &'static str,
    /// its colour, as one of the terminal's 16 (0 black … 7 white, 8–15 the bright ones)
    pub ansi: u8,
}

/// The icon of an agent by its name (`claude-code` is claude); an unknown one gets ◇ in bright white.
/// No mark is ◆, ●, ✓ or ✕: those are states (waiting on you, running, done, failed).
pub fn of(agent: &str) -> Icon {
    let (png, mark, ansi): (Option<&'static [u8]>, _, _) = match agent {
        "claude" | "claude-code" => (Some(include_bytes!("icons/claude.png")), "✳", 3),
        "codex" => (Some(include_bytes!("icons/codex.png")), "◎", 2),
        "agy" => (Some(include_bytes!("icons/agy.png")), "▲", 6),
        "pi" => (Some(include_bytes!("icons/pi.png")), "π", 4),
        "grok" => (Some(include_bytes!("icons/grok.png")), "✦", 9),
        "opencode" => (Some(include_bytes!("icons/opencode.png")), "◧", 5),
        "mallee" => (Some(include_bytes!("icons/mallee.png")), "⚇", 2),
        _ => (None, "◇", 15),
    };
    Icon { png, mark, ansi }
}

/// Whether this computer asks for less motion (macOS's Reduce Motion, GNOME's animations off). Waits for a command.
pub fn less_motion() -> bool {
    let (ask, yes): (&[&str], _) = if cfg!(target_os = "macos") {
        (&["defaults", "read", "com.apple.universalaccess", "reduceMotion"], "1")
    } else {
        (&["gsettings", "get", "org.gnome.desktop.interface", "enable-animations"], "false")
    };
    let said = std::process::Command::new(ask[0]).args(&ask[1..]).stdin(std::process::Stdio::null()).output();
    said.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == yes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_agent_has_a_logo_and_its_own_mark_and_no_mark_is_a_state() {
        let marks: Vec<&str> = crate::mux::AGENTS.iter().map(|a| of(a).mark).collect();
        assert_eq!(marks.iter().collect::<std::collections::HashSet<_>>().len(), marks.len(), "{marks:?}");
        for a in crate::mux::AGENTS.iter().chain(&["mallee", "someone"]) {
            assert!(!["◆", "●", "✓", "✕"].contains(&of(a).mark), "{a}");
        }
        for a in crate::mux::AGENTS.iter().chain(&["mallee"]) {
            assert!(of(a).png.is_some_and(|p| p.starts_with(b"\x89PNG")), "{a}");
        }
        assert_eq!(of("claude-code"), of("claude"));
        assert_eq!((of("mallee").mark, of("mallee").ansi), ("⚇", 2));
        assert_eq!((of("someone").mark, of("someone").png), ("◇", None));
    }
}
