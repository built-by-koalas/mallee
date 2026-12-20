//! mallee's sessions in tmux: each worktree has one of mallee's, mallee-<folder>-<hash>; its agents' panes are mallee-mux's (mux.rs). And tmux as the terminal mallee is
//! shown in (switch-client, a popup), through `run`.

pub use mallee_mux::tmux::run;

/// Interactive attachments must use the same server as mallee-mux's session creation.
pub fn attach_command(session: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new("tmux");
    cmd.arg("-u");
    if let Some(socket) = std::env::var_os("MALLEE_MUX_TMUX_SOCKET").filter(|s| !s.is_empty()) {
        cmd.arg("-S").arg(socket);
    }
    cmd.args(["attach", "-t", &format!("={session}")]);
    cmd
}

/// A temporary view keeps the agent in its original window, even across tmux servers.
pub fn agent_screen(pane: &str, beside: bool) -> Result<std::process::Command, String> {
    if pane.is_empty() { return Err("Start an agent first".into()); }
    let target = run(&["display-message", "-p", "-t", pane, "#{socket_path}\t#{window_id}\t#{pane_id}"])?;
    let mut fields = target.trim_end().rsplitn(3, '\t');
    let (Some(id), Some(window), Some(socket)) = (fields.next(), fields.next(), fields.next()) else {
        return Err("The agent's terminal is no longer open".into());
    };
    if id != pane || window.is_empty() { return Err("The agent's terminal changed".into()); }
    let view = format!("mallee-native-{}-{}", std::process::id(), if beside { "split" } else { "full" });
    if beside && run(&["has-session", "-t", &format!("={view}")]).is_ok() {
        return Err("Agent terminal already open · Open in Chat closes its view".into());
    }
    let back = if beside { "Open in Chat" } else { "Back to Mallee" };
    let mut cmd = std::process::Command::new("tmux");
    // Link only the agent's window. Grouping the chat window too recursively shrinks a nested tmux.
    cmd.env_remove("TMUX").env_remove("TMUX_PANE")
        .args(["-u", "-S", socket, "new-session", "-s", &view, "-n", "mallee-screen", "/bin/cat",
            ";", "set-option", "-t", &view, "status", "on",
            ";", "set-option", "-t", &view, "status-style", "default",
            ";", "set-option", "-t", &view, "status-format[0]", &format!("#[range=left,bold,fg=cyan]  ‹ {back}  F12 · Ctrl+\\#[norange,default] "),
            ";", "set-option", "-t", &view, "mouse", "on",
            ";", "set-option", "-t", &view, "destroy-unattached", "on",
            ";", "bind-key", "-T", "mallee-native", "C-\\", "detach-client",
            ";", "bind-key", "-T", "mallee-native", "F12", "detach-client",
            ";", "bind-key", "-T", "mallee-native", "MouseDown1StatusLeft", "detach-client",
            ";", "set-option", "-t", &view, "key-table", "mallee-native",
            ";", "link-window", "-k", "-s", window, "-t", &format!("={view}:^"),
            ";", "select-pane", "-t", pane]);
    Ok(cmd)
}

pub fn terminal(pane: &str) -> Option<crate::terminal_link::Shell> {
    if !pane.strip_prefix('%').is_some_and(|id| id.parse::<u32>().is_ok()) || crate::mux::under() != mallee_mux::Mux::Tmux { return None; }
    // A Mallee-launched agent owns its pane. A manually launched agent only
    // owns the foreground job and the pane survives it.
    let format = format!("#{{@mallee_started}}\t{}", crate::terminal_link::FORMAT);
    // display-message follows the attached client to a linked native view.
    // Only the original window identifies the checkout and shell.
    let filter = format!("#{{==:#{{pane_id}},{pane}}}");
    let rows = run(&["list-panes", "-a", "-f", &filter, "-F", &format]).ok()?;
    let row = rows.lines().filter_map(|l| l.strip_prefix('\t')).find(|l| !l.starts_with("mallee-native-"))?;
    crate::terminal_link::Shell::parse(row).filter(|sh| sh.pane == pane && sh.group != 0)
}

/// Direct terminal input bypasses Mallee's lock. Include linked native views.
pub(crate) fn check_unattached(pane: &str) -> Result<(), String> {
    let rows = run(&["list-panes", "-a", "-F", "#{pane_id} #{window_active} #{session_attached}"])?;
    let mut found = false;
    for row in rows.lines() {
        let mut fields = row.split_whitespace();
        if fields.next() != Some(pane) { continue; }
        found = true;
        if fields.next() == Some("1") && fields.next() != Some("0") {
            return Err("Leave the agent's Terminal view before sending from the phone.".into());
        }
    }
    if found { Ok(()) } else { Err("The koala is no longer running.".into()) }
}

/// A canonical terminal withholds a numbered answer from the program until newline.
pub(crate) fn reads_lines(pane: &str) -> bool {
    use rustix::{fs::{Mode, OFlags, open}, termios::{LocalModes, tcgetattr}};
    if crate::mux::under() != mallee_mux::Mux::Tmux || !mallee_mux::at::At::now().is_here() { return false; }
    let Ok(tty) = run(&["display", "-p", "-t", pane, "#{pane_tty}"]) else { return false };
    let Ok(fd) = open(tty.trim_end(), OFlags::RDONLY | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty()) else { return false };
    tcgetattr(fd).is_ok_and(|t| t.local_modes.contains(LocalModes::ICANON))
}

/// A draft can survive detaching the terminal. Dim suggestions need the styled capture.
pub(crate) fn check_phone_input(pane: &str, agent: &str, screen: &str) -> Result<(), String> {
    if matches!(agent, "claude" | "codex") {
        check_phone_prompt(agent, &run(&["capture-pane", "-p", "-e", "-t", pane])?)
    } else {
        check_phone_prompt(agent, screen)
    }
}

fn check_phone_prompt(agent: &str, screen: &str) -> Result<(), String> {
    let mut lines = screen.trim_end().lines().rev().map(str::trim);
    let empty = match agent {
        "claude" | "codex" => draft(screen) == Some(false),
        "pi" | "agy" => prompt_box(screen).is_some_and(|body| !body.is_empty()
            && body.iter().all(|l| l.is_empty() || (agent == "agy" && *l == ">"))),
        "grok" => {
            let bottom = lines.find(|l| l.starts_with('╰') && l.ends_with('╯'));
            bottom.is_some() && lines.next().is_some_and(|l| l.trim_matches('│').trim() == "❯")
                && lines.next().is_some_and(|l| l.starts_with('╭'))
        }
        "opencode" => {
            let mode = lines.find(|l| l.starts_with('┃') && matches!(l.trim_start_matches('┃').split_whitespace().next(), Some("Build" | "Plan")));
            mode.is_some() && lines.take_while(|l| l.starts_with('┃')).all(|l| l.trim_start_matches('┃').trim().is_empty())
        }
        _ => false,
    };
    if empty { Ok(()) } else { Err("Finish or clear the draft in Terminal before sending.".into()) }
}

// The dim suggestion and a real draft can contain identical words, even with
// the cursor at column two. Read the attributes before pasting into the prompt.
pub fn check_draft(pane: &str, agent: &str) -> Result<(), String> {
    if !matches!(agent, "claude" | "codex") { return Ok(()); }
    let screen = run(&["capture-pane", "-p", "-e", "-t", pane])?;
    if draft(&screen) == Some(true) {
        return Err("Unsent text in Terminal · ⌃\\ to finish or clear it".into());
    }
    Ok(())
}

/// What claude gave back to its prompt, stopped before it answered, cleared so the next words can be
/// typed: ⌃U a line at a time (it empties a line, then joins it to the one before; ⌃C would arm its
/// exit), looked at again after each.
pub fn clear_draft(pane: &str) -> Result<(), String> {
    // ponytail: up to 64 lines of it; longer is left, said as unsent text when next typed
    for _ in 0..64 {
        if draft(&run(&["capture-pane", "-p", "-e", "-t", pane])?) != Some(true) { return Ok(()); }
        run(&["send-keys", "-t", pane, "C-u", "C-u"])?;
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    Err("Unsent text in Terminal · ⌃\\ to finish or clear it".into())
}

// Preserve the border column. An indented row of dashes can be part of a multiline draft.
fn prompt_box(screen: &str) -> Option<Vec<&str>> {
    fn plain_start(mut line: &str) -> &str {
        while let Some((_, tail)) = line.strip_prefix("\x1b[").and_then(|s| s.split_once('m')) { line = tail; }
        line
    }
    let border = |line: &str| {
        let text = line.trim_start();
        (text.starts_with("────") || text.starts_with("━━━━")).then_some(line.len() - text.len())
    };
    let mut lines = screen.lines().rev().map(plain_start);
    let column = lines.find_map(border)?;
    let mut body = Vec::new();
    for line in lines {
        if border(line) == Some(column) { return Some(body); }
        body.push(plain_start(line.trim()).trim());
    }
    None
}

// Unknown screens are not empty prompts. Only the phone requires positive proof of an empty box.
fn draft(screen: &str) -> Option<bool> {
    let body = prompt_box(screen)?;
    let prompt = body.iter().find(|l| l.starts_with(['❯', '›']))?;
    let continuation = body.iter().filter(|l| !l.is_empty()).count() > 1;
    let mut rest = prompt.strip_prefix(['❯', '›'])?.trim_start();
    while let Some((sgr, tail)) = rest.strip_prefix("\x1b[").and_then(|s| s.split_once('m')) {
        if matches!(sgr, "2" | "0;2") || sgr.starts_with("2;") { return Some(continuation); }
        rest = tail.trim_start();
    }
    Some(continuation || !rest.is_empty())
}

/// The session mallee keeps a worktree's agents in.
pub fn session(root: &str) -> String {
    let base: String = root.rsplit('/').next().unwrap_or("mallee").chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
    let hash = root.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
    format!("mallee-{base}-{:06x}", hash & 0xffffff)
}

pub use mallee_driver::quote;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_never_submits_a_desktop_draft() {
        for (agent, prompt, cursor) in [
            ("claude", "────────\n❯ |\n────────\n? for shortcuts", "|"),
            ("codex", "────────\n› |\n────────", "|"),
            ("pi", "────────\n|\n────────\nmodel • high", "|"),
            ("agy", "────────\n> |\n────────\n? for shortcuts", "|"),
            ("grok", "╭────╮\n│ ❯ |  │\n╰── Grok ─╯\nShift+Tab:mode", "|"),
            ("opencode", "  ┃ |\n  ┃\n  ┃  Build · model\n  ╹▀▀▀▀", "|"),
        ] {
            assert!(check_phone_prompt(agent, &prompt.replace(cursor, "")).is_ok(), "{agent}");
            assert!(check_phone_prompt(agent, &prompt.replace(cursor, "unfinished")).is_err(), "{agent}");
            assert!(check_phone_prompt(agent, "unknown prompt").is_err(), "{agent}");
        }
    }

    #[test]
    fn native_drafts_and_suggestions_are_distinct() {
        let occupied = |prompt| draft(&format!("› old message\n────────\n{prompt}\n────────\n  shortcuts")) == Some(true);
        assert!(!occupied("\x1b[1m›\x1b[0m \x1b[2mAsk Codex to do anything\x1b[0m"));
        assert!(!occupied("❯\u{a0}\x1b[2mTry editing the file\x1b[0m"));
        assert!(!occupied("❯\u{a0}"));
        assert!(occupied("› Ask Codex to do anything"));
        assert!(occupied("› keep ──────── private"));
        assert!(occupied("❯ ━━━━━━━━"));
        assert!(occupied("❯ keep\n  ❯"));
        assert!(occupied("› \n  second ❯ line ────────"));
        assert!(occupied("❯\u{a0}BLUE-Q16"));
        assert!(occupied("› \n  second line"));
        assert!(occupied("› private\n  ────────\n  ›"));
        assert!(occupied("[Image #1]\n› unfinished"));
        assert!(occupied("❯ \x1b[38;2;42;42;42mUser text"));
        assert!(check_phone_prompt("pi", "────────\nprivate\n  ────────\n \n────────").is_err());
        assert!(check_phone_prompt("agy", "────────\n> private\n  ────────\n>\n────────").is_err());
    }

    #[test]
    fn a_session_a_worktree() {
        assert!(session("/Users/x/src/shop").starts_with("mallee-shop-"));
        assert_ne!(session("/a/shop"), session("/b/shop"));
        assert_eq!(quote("--model"), "--model");
        assert_eq!(quote("it's here"), "'it'\\''s here'");
    }
}
