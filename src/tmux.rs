//! mallee's sessions in tmux: each worktree has one of mallee's, mallee-<folder>-<hash>; its agents' panes are mallee-mux's (mux.rs). And tmux as the terminal mallee is
//! shown in (switch-client, a popup), through `run`.

pub use mallee_mux::tmux::{label_words, names_image, run};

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
    screen_command(pane, beside, None)
}

pub(crate) fn screen_command(pane: &str, beside: bool, desktop: Option<u32>) -> Result<std::process::Command, String> {
    if pane.is_empty() { return Err("Start an agent first".into()); }
    if crate::wired::is(pane) { return Err("This thread has no screen of its own · ⌃\\ on it opens it in its own terminal".into()); }
    let target = run(&["display-message", "-p", "-t", pane, "#{socket_path}\t#{window_id}\t#{pane_id}\t#{pane_pid}:#{window_panes}:#{pane_dead}"])?;
    let mut fields = target.trim_end().rsplitn(4, '\t');
    if let Some(pid) = desktop {
        if fields.next() != Some(format!("{pid}:1:0").as_str()) { return Err("The agent changed or shares a window.".into()); }
    } else { fields.next(); }
    let (Some(id), Some(window), Some(socket)) = (fields.next(), fields.next(), fields.next()) else {
        return Err("The agent's terminal is no longer open".into());
    };
    if id != pane || window.is_empty() { return Err("The agent's terminal changed".into()); }
    let view = match desktop {
        Some(pid) => format!("mallee-native-{}-{}", std::process::id(), pid),
        None => format!("mallee-native-{}-{}", std::process::id(), if beside { "split" } else { "full" }),
    };
    if beside && run(&["has-session", "-t", &format!("={view}")]).is_ok() {
        return Err("Agent terminal already open · Open in Chat closes its view".into());
    }
    let back = if beside { "Open in Chat" } else { "Back to Mallee" };
    let mut cmd = std::process::Command::new("tmux");
    // Link only the agent's window. Grouping the chat window too recursively shrinks a nested tmux.
    cmd.env_remove("TMUX").env_remove("TMUX_PANE")
        .args(["-u", "-S", socket, "new-session", "-s", &view, "-n", "mallee-screen", "/bin/cat",
            ";", "set-option", "-t", &view, "status", if desktop.is_some() { "off" } else { "on" },
            ";", "set-option", "-t", &view, "status-style", "default",
            ";", "set-option", "-t", &view, "status-format[0]", &format!("#[range=left,bold,fg=cyan]  ‹ {back}  F12 · Ctrl+\\#[norange,default] "),
            ";", "set-option", "-t", &view, "mouse", "on",
            // not destroy-unattached: tmux's server (3.4 to 3.7b) can crash as the client leaves a session ended that way
            ";", "set-hook", "-t", &view, "client-detached", &format!("kill-session -t ={view}"),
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

pub(crate) const OWN_SCREEN: &str = "The agent's own screen is open in the terminal. Close it there first.";

/// Direct terminal input bypasses Mallee's lock. Include linked native views.
pub(crate) fn check_unattached(pane: &str) -> Result<(), String> {
    // no terminal, so nobody's screen
    if crate::wired::is(pane) { return if crate::wired::there(pane) { Ok(()) } else { Err("The koala is no longer running.".into()) }; }
    let rows = run(&["list-panes", "-a", "-F", "#{pane_id} #{window_active} #{session_attached}"])?;
    let mut found = false;
    for row in rows.lines() {
        let mut fields = row.split_whitespace();
        if fields.next() != Some(pane) { continue; }
        found = true;
        if fields.next() == Some("1") && fields.next() != Some("0") {
            return Err(OWN_SCREEN.into());
        }
    }
    if found { Ok(()) } else { Err("The koala is no longer running.".into()) }
}

/// A canonical terminal withholds a numbered answer from the program until newline.
pub(crate) fn line_input(pane: &str) -> Result<bool, String> {
    use rustix::{fs::{Mode, OFlags, open}, termios::{LocalModes, tcgetattr}};
    if crate::mux::under() != mallee_mux::Mux::Tmux || !mallee_mux::at::At::now().is_here() { return Ok(false); }
    let status = run(&["display", "-p", "-t", pane, "#{pane_tty}\t#{cursor_x}"])?;
    let (tty, column) = status.trim_end().split_once('\t').ok_or("Cannot check the answer line.")?;
    let fd = open(tty, OFlags::RDONLY | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty()).map_err(|e| e.to_string())?;
    let flags = tcgetattr(fd).map_err(|e| e.to_string())?.local_modes;
    if !flags.contains(LocalModes::ICANON) { return Ok(false); }
    if column != "0" || !flags.contains(LocalModes::ECHO) {
        return Err("Finish or clear the answer in Terminal.".into());
    }
    Ok(true)
}

/// How much was typed into a pane that its program hasn't read yet. None where that can't be seen from here.
pub(crate) fn unread(pane: &str) -> Option<u64> {
    use rustix::fs::{Mode, OFlags, open};
    if crate::mux::under() != mallee_mux::Mux::Tmux || !mallee_mux::at::At::now().is_here() { return None; }
    // (another machine's agent runs under an ssh here, which reads every key at once)
    if !crate::mux::tagged(pane, "machine").is_empty() { return None; }
    let tty = run(&["display", "-p", "-t", pane, "#{pane_tty}"]).ok()?;
    let fd = open(tty.trim_end(), OFlags::RDONLY | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty()).ok()?;
    rustix::io::ioctl_fionread(&fd).ok()
}

/// A draft can survive detaching the terminal. Dim suggestions need the styled capture.
pub(crate) fn check_phone_input(pane: &str, agent: &str, screen: &str) -> Result<(), String> {
    if matches!(agent, "claude" | "codex") && crate::mux::under() == mallee_mux::Mux::Tmux {
        check_phone_prompt(agent, &box_screen(pane, agent)?)
    } else {
        check_phone_prompt(agent, screen)
    }
}

fn check_phone_prompt(agent: &str, screen: &str) -> Result<(), String> {
    match empty_box(agent, screen, true) {
        Some(true) => Ok(()),
        None if !clipped(agent, screen) => Err(unread_box(agent)),
        _ => Err(format!("Check {agent}’s own terminal (Ctrl+\\), not the Mallee composer. Its input may contain a draft or menu. Nothing was sent.")),
    }
}

/// A draft in claude's or codex's box whose upper edge has scrolled away.
fn clipped(agent: &str, screen: &str) -> bool { matches!(agent, "claude" | "codex") && draft(screen).is_some() }

fn unread_box(agent: &str) -> String { format!("{agent}'s message box can't be read, so nothing was typed. Look in Terminal · ⌃\\") }

/// Whether nothing stands in the agent's message box. None where that box can't be read for sure: that is never "empty".
/// `menus`: nor where a row under it begins as a menu's choice does.
fn empty_box(agent: &str, screen: &str, menus: bool) -> Option<bool> {
    let lines: Vec<_> = screen.lines().collect();
    let region = editor(agent, &lines).filter(|r| !r.is_empty() && (r.start > 0 || agent == "opencode") && !(menus && selector(&lines[r.end..])))?;
    // (codex at effort "ultra": an empty box has its hint, so a sign with nothing behind it can be a long draft's empty row)
    if agent == "codex" && lines[region.clone()].iter().any(|l| plain(l).trim() == "»") { return None; }
    match agent {
        "claude" | "codex" => occupied(&lines[region]).map(|draft| !draft),
        // (opencode's hint, before a conversation has begun)
        "pi" | "agy" | "grok" | "opencode" => boxed(agent, screen)
            .map(|(typed, _)| typed.is_empty() || agent == "opencode" && ["Ask anything… \"", "Ask anything... \""].iter().any(|hint| typed.starts_with(hint))),
        _ => None,
    }
}

/// codex's dim hint says that its box is empty, also where the box itself can't be read. Not for the page and the phone: they
/// press Enter only on words they see there.
/// Its sign is another at effort "ultra".
/// Pictures of a message taken up again stand over it, and the hint is drawn all the same: that box is not empty.
fn codex_hints(screen: &str) -> bool {
    let rows: Vec<&str> = screen.lines().collect();
    let Some(sign) = rows.iter().rposition(|l| plain_start(l).starts_with(['›', '»'])) else { return false };
    codex_hint(rows[sign]) && !rows[..sign].iter().rev().map(|l| plain(l)).find(|l| !l.trim().is_empty()).is_some_and(|l| pictures(&l))
}

fn pictures(row: &str) -> bool { row.trim_start().starts_with("[Image #") }

fn codex_hint(line: &str) -> bool {
    let line = &plain_start(line).replacen('»', "›", 1);
    let mut parts = line.trim_start_matches('›').split("\x1b[");
    let first = parts.next().unwrap_or("").to_owned();
    let text = parts.fold(first, |text, part| text + part.split_once('m').map_or("", |(_, words)| words));
    // (the hint begins right behind the sign: a dim arrow at the far edge says that a draft is scrolled up)
    if text.trim().is_empty() || text.starts_with("  ") { return false; }
    // (a screen without its colours has only the words)
    (occupied(&[line]) == Some(false) || text.trim() == "Ask Codex to do anything")
}

/// The screen as `check_box` takes it: with its colours where a hint is told from a draft by them.
pub(crate) fn box_screen(pane: &str, agent: &str) -> Result<String, String> {
    match agent {
        "claude" => run(&["capture-pane", "-p", "-e", "-t", pane]),
        "codex" => run(&["capture-pane", "-p", "-e", "-t", pane]).map(|styled| edged(&styled)),
        _ => Ok(screen(pane, agent)),
    }
}

/// Before anything is typed: words go only into a box that is surely empty. Behind a draft they would be sent with it, and
/// typed and not sent they would stand in the person's way.
pub(crate) fn check_box(agent: &str, screen: &str, coloured: bool) -> Result<(), String> {
    if !crate::mux::AGENTS.contains(&agent) || (agent == "codex" && codex_hints(screen)) { return Ok(()); }
    // (the person's own status line under claude's box can begin with such a sign; a question there was looked for before)
    match empty_box(agent, screen, agent != "claude") {
        Some(true) => Ok(()),
        // (without its colours claude's hint has only its words)
        Some(false) if agent == "claude" && !coloured && boxed(agent, screen).is_some_and(|(typed, _)| typed.starts_with("Try \"")) => Ok(()),
        None if !clipped(agent, screen) => Err(unread_box(agent)),
        _ => Err(RETURNED.into()),
    }
}

/// claude's own row for its mode, whichever that is.
fn claude_mode_row(row: &str) -> bool {
    let row = row.trim_start();
    ["-- INSERT --", "-- NORMAL --"].iter().find_map(|v| row.strip_prefix(v)).unwrap_or(row).trim_start().starts_with(['⏵', '⏸'])
}

/// Whether claude's screen offers shift+tab for something else than its modes: its question about an edit, its notice of auto mode,
/// or one not known yet, wherever it stands, for `asks::may_ask` doesn't look past a whole message box.
pub(crate) fn claude_offers_tab(screen: &str) -> bool {
    screen.lines().any(|l| !claude_mode_row(l) && l.to_lowercase().replace("shift+tab to cycle", "").contains("shift+tab"))
}

/// claude's normal mode where it draws no name for it, told by its box: surely empty, both its lines there, and no question's keys or
/// choices under it. What else stands there is the person's own status line. A mode's name, cut off or not known, is another mode.
pub(crate) fn claude_normal(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    let Some(region) = editor("claude", &lines) else { return false };
    let under: Vec<&str> = lines.iter().skip(region.end + 1).map(|l| l.trim())
        .filter(|l| !matches!(*l, "" | "-- INSERT --" | "-- NORMAL --")).collect();
    // (a row "❯ garden main" alone can be the person's; with others it can be a list)
    let choice = |l: &str| {
        let words = l.trim_start_matches(['❯', '›', '>']).trim_start();
        under.len() > 1 && words.len() < l.len() && !words.is_empty() || words.split_once(". ").is_some_and(|(n, _)| n.parse::<u8>().is_ok())
    };
    // ("Press Ctrl-C again to exit" stands where a mode's name was)
    let keys = |l: &str| { let l = l.to_lowercase(); ["enter to ", "enter confirm", "esc to cancel", "to navigate", "again to "].iter().any(|k| l.contains(k)) };
    lines[region].iter().find(|l| !l.trim().is_empty()).is_some_and(|l| l.starts_with('❯'))
        && !under.iter().any(|l| claude_mode_row(l) || choice(l) || keys(l)) && check_box("claude", screen, false).is_ok()
}

// A permission menu can appear below the editor one row at a time.
fn selector(lines: &[&str]) -> bool {
    lines.iter().any(|line| plain_start(line.trim_start()).trim_start().starts_with(['❯', '›', '>']))
}

/// Only Enter into the editor that received this paste. Inspect the surrounding UI for
/// approvals and login screens without mistaking the person's own words for either.
pub(crate) fn after_paste(agent: &str, before: &str, after: &str, words: &str, canonical: bool) -> Option<String> {
    if canonical {
        let echo = after.strip_prefix(before.trim_end())?;
        return (!echo.trim().is_empty() && same(echo, words)).then(|| before.to_owned());
    }
    let (prompt, ui) = boxed(agent, after)?;
    holds(agent, &prompt, words).then_some(ui)
}

/// `after_paste` where `pictures` went in before the words: the editor has just as many signs for them, and then the
/// words. One that wasn't taken, or one more that someone else put in, and Enter isn't pressed.
pub(crate) fn after_pictures(agent: &str, before: &str, after: &str, words: &str, canonical: bool, pictures: usize) -> Option<String> {
    if pictures == 0 { return after_paste(agent, before, after, words, canonical); }
    let (prompt, ui) = boxed(agent, after)?;
    let rest = past_images(&prompt);
    (prompt[..prompt.len() - rest.len()].matches("[Image #").count() == pictures && holds(agent, rest, words)).then_some(ui)
}

fn same(text: &str, words: &str) -> bool { text.split_whitespace().eq(words.split_whitespace()) }

/// Whether an agent's editor with `prompt` in it has these words: as they are, or as it folds a long paste.
fn holds(agent: &str, prompt: &str, words: &str) -> bool {
    let folded = match agent {
        // opencode's own rule: of three lines or more, or over 150 long ("~1 lines" for one long line)
        "opencode" => {
            let words = words.replace("\r\n", "\n").replace('\r', "\n");
            let (words, lines) = (words.trim(), words.trim().matches('\n').count() + 1);
            (lines >= 3 || words.encode_utf16().count() > 150) && prompt == format!("[Pasted ~{lines} lines]")
        }
        // pi's own rule: control characters go and a tab is four spaces, then over ten lines or over 1000 long
        "pi" => {
            let words: String = words.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ").chars().filter(|c| *c >= ' ' || *c == '\n').collect();
            let (lines, long) = (words.matches('\n').count() + 1, words.encode_utf16().count());
            let size = prompt.strip_prefix("[paste #").and_then(|p| p.split_once(' ')).filter(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map(|(_, size)| size);
            (lines > 10 && size == Some(&format!("+{lines} lines]"))) || (lines <= 10 && long > 1000 && size == Some(&format!("{long} chars]")))
        }
        _ => (prompt.starts_with("[Pasted text #") || prompt.starts_with("[Pasted Content ")) && prompt.ends_with(']'),
    };
    folded || same(prompt, words)
}

/// after_paste for words sent from here (the desktop, the terminal, `mallee sub ask`): the editor has them and nothing
/// else. None where no editor can be read, as in a menu a word opens: those went before it was looked for, and still do.
pub(crate) fn pasted(agent: &str, after: &str, words: &str) -> Option<bool> { pasted_as(agent, after, words, char::is_alphanumeric) }

/// `pasted`, a "?" or "!!" that someone typed after them seen as well. Only signs every keyboard has: a screen gives those
/// back as they were typed, others (a joined emoji, a space of another kind) not always.
pub(crate) fn pasted_alone(agent: &str, after: &str, words: &str) -> Option<bool> { pasted_as(agent, after, words, |c| c.is_alphanumeric() || c.is_ascii_punctuation()) }

fn pasted_as(agent: &str, after: &str, words: &str, counts: fn(char) -> bool) -> Option<bool> {
    let letters = |t: &str| t.chars().filter(|c| counts(*c)).collect::<String>();
    // a command draws its own hint beside itself
    if words.trim_start().starts_with(['/', '!']) || !words.contains(char::is_alphanumeric) { return None; }
    let (prompt, _) = boxed(agent, after)?;
    let prompt = past_images(&prompt);
    // one whose folding rule is not known here (grok's program says "Pasted: 15 lines", not when) is not held up by it
    let chip = prompt.strip_prefix('[').and_then(|p| p.strip_suffix(']')).filter(|p| !p.contains(['[', ']'])).is_some_and(|p| p.to_lowercase().contains("paste"))
        || (prompt.starts_with("Pasted: ") && prompt.split(' ').count() == 3);
    if chip && !matches!(agent, "claude" | "codex" | "opencode" | "pi") { return None; }
    // a word broken at the editor's edge is the same word, and a tall message shows only its end: where the same
    // letters stand earlier too, it may be a part of it still being drawn
    let (shown, sent) = (letters(prompt), letters(words));
    Some(holds(agent, prompt, words) || shown == sent || (shown.chars().count() >= 40 && sent.find(&shown) == Some(sent.len() - shown.len().min(sent.len()))))
}

/// Pictures go in before the words.
fn past_images(mut prompt: &str) -> &str {
    while let Some((_, rest)) = prompt.strip_prefix("[Image #").and_then(|p| p.split_once(']')) { prompt = rest.trim_start(); }
    prompt
}

/// How far the editor has drawn these words, in letters: a beginning of them, or in a tall message a piece from
/// further on. None when it holds anything else.
fn drawn(agent: &str, after: &str, words: &str) -> Option<usize> {
    let letters = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let (shown, sent) = (letters(past_images(&boxed(agent, after)?.0)), letters(words));
    if shown.is_empty() { return None; }
    if sent.starts_with(&shown) { return Some(shown.len()); }
    sent.find(&shown).filter(|_| shown.chars().count() >= 40).map(|at| at + shown.len())
}

/// Looks until all the words are in the editor, as `whole` knows it: a loaded machine draws a long paste bit by bit.
/// Waited for while more of them comes, 20 seconds at most; false once nothing came for 2.
pub(crate) fn arrived(agent: &str, words: &str, look: impl Fn() -> Result<String, String>, whole: impl Fn(&str) -> bool) -> Result<bool, String> {
    use std::time::{Duration, Instant};
    let begun = Instant::now();
    let (mut most, mut grew) = (0, begun);
    loop {
        let screen = look()?;
        if whole(&screen) { return Ok(true); }
        if let Some(n) = drawn(agent, &screen, words).filter(|n| *n > most) { (most, grew) = (n, Instant::now()); }
        if grew.elapsed() >= Duration::from_secs(2) || begun.elapsed() >= Duration::from_secs(20) { return Ok(false); }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// What is in an agent's editor, and the screen around it.
pub(crate) fn boxed(agent: &str, after: &str) -> Option<(String, String)> {
    let mut lines: Vec<_> = after.lines().collect();
    let region = editor(agent, &lines)?;
    if (region.start == 0 && agent != "opencode") || selector(&lines[region.end..]) { return None; }
    // opencode's sidebar stands right of its box
    let foot = lines.get(region.end + 1).filter(|l| agent == "opencode" && l.trim_start().starts_with("╹▀")).map(|l| l.trim_end().chars().count()).filter(|w| *w >= 20).unwrap_or(usize::MAX);
    let text = lines.drain(region).map(|line| match agent {
        "grok" => line.trim().trim_matches('│').trim(),
        "opencode" => line.char_indices().nth(foot).map_or(line, |(at, _)| &line[..at]).trim_start().trim_start_matches('┃').trim(),
        _ => line.trim(),
    }).collect::<Vec<_>>().join(" ");
    let prompt = match agent {
        "claude" | "codex" | "grok" => text.trim().strip_prefix(['❯', '›', '»'])?.trim(),
        "agy" => text.trim().strip_prefix('>').unwrap_or(&text).trim(),
        _ => text.trim(),
    };
    Some((prompt.to_owned(), lines.join("\n")))
}

// The dim suggestion and a real draft can contain identical words, even with
// the cursor at column two. Read the attributes before pasting into the prompt.
pub fn check_draft(pane: &str, agent: &str) -> Result<(), String> {
    if !matches!(agent, "claude" | "codex") { return Ok(()); }
    if draft(&box_screen(pane, agent)?) == Some(true) {
        return Err("Unsent text in Terminal · ⌃\\ to finish or clear it".into());
    }
    Ok(())
}

/// What claude gave back to its prompt, stopped before it answered, cleared so the next words can be
/// typed: ⌃U a line at a time (it empties a line, then joins it to the one before; ⌃C would arm its
/// exit). Only `words`, what was stopped, and only while what is left is the beginning of them: a person's
/// own there are never touched. With the pane's input lock held.
pub(crate) fn clear_returned(pane: &str, words: &str) -> Result<(), String> {
    let words = letters(words);
    let mut was: Option<usize> = None;
    // ponytail: up to 64 lines of it; longer is left, said as unsent text when next typed
    for _ in 0..64 {
        if draft(&run(&["capture-pane", "-p", "-e", "-t", pane])?) != Some(true) { return Ok(()); }
        let there = boxed("claude", &run(&["capture-pane", "-p", "-t", pane])?).map(|(prompt, _)| letters(&prompt)).ok_or(RETURNED)?;
        if !returned(&there, &words, was) { return Err(RETURNED.into()); }
        was = Some(there.len());
        run(&["send-keys", "-t", pane, "C-u", "C-u"])?;
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    Err(RETURNED.into())
}

const RETURNED: &str = "Unsent text in Terminal · ⌃\\ to finish or clear it";

fn letters(text: &str) -> String { text.split_whitespace().collect() }

/// Whether `there` is all of the words, or, once some of it was cleared, what is left of them.
fn returned(there: &str, words: &str, was: Option<usize>) -> bool {
    match was {
        None => !there.is_empty() && there == words,
        Some(was) => there.len() < was && words.starts_with(there),
    }
}

fn plain_start(mut line: &str) -> &str {
    while let Some((_, tail)) = line.strip_prefix("\x1b[").and_then(|s| s.split_once('m')) { line = tail; }
    line
}

/// A pane's screen, to look for its agent's editor on. pi's notices stand between rules as wide as its
/// editor's, which its colours alone tell from one typed in a draft: those are left out (see unnoticed). And codex's box has
/// its edges, though it be only filled with a colour (see edged).
pub(crate) fn screen(pane: &str, agent: &str) -> String {
    if crate::wired::is(pane) { return String::new(); }
    if matches!(agent, "pi" | "codex") && crate::mux::under() == mallee_mux::Mux::Tmux
        && let Ok(styled) = run(&["capture-pane", "-p", "-e", "-J", "-t", pane]) { return if agent == "pi" { unnoticed(&styled) } else { plain(&edged(&styled)) }; }
    crate::mux::capture(pane)
}

/// How a screen's text looks, after the codes before it; tmux says it only where it changes, also from row to row.
#[derive(Default)]
struct Look { text: Option<String>, fill: Option<String>, bold: bool, dim: bool }

impl Look {
    fn now(&mut self, sgr: &str) {
        let mut codes = sgr.split(';');
        while let Some(code) = codes.next() {
            match code {
                "" | "0" => *self = Self::default(),
                "1" => self.bold = true,
                "2" => self.dim = true,
                "22" => (self.bold, self.dim) = (false, false),
                "39" => self.text = None,
                "49" => self.fill = None,
                "38" | "48" | "58" => {
                    let kind = codes.next().unwrap_or("");
                    let value: Vec<&str> = codes.by_ref().take(if kind == "2" { 3 } else { 1 }).collect();
                    let colour = Some(format!("{kind};{}", value.join(";")));
                    match code { "38" => self.text = colour, "48" => self.fill = colour, _ => {} }
                }
                _ if code.starts_with("38:") || matches!(code.parse(), Ok(30..=37 | 90..=97)) => self.text = Some(code.into()),
                _ if code.starts_with("48:") || matches!(code.parse(), Ok(40..=47 | 100..=107)) => self.fill = Some(code.into()),
                _ => {}
            }
        }
    }

    /// Each sign of a row, and how it looks.
    fn along(&mut self, row: &str, mut each: impl FnMut(char, &Self)) {
        let mut rest = row;
        while let Some(c) = rest.chars().next() {
            if let Some(tail) = rest.strip_prefix("\x1b[") {
                let Some(end) = tail.find(|c: char| ('@'..='~').contains(&c)) else { return };
                if tail[end..].starts_with('m') { self.now(&tail[..end]); }
                rest = &tail[end + 1..];
            } else if let Some(tail) = rest.strip_prefix("\x1b]") {
                // a link
                let Some(end) = tail.find("\x1b\\") else { return };
                rest = &tail[end + 2..];
            } else {
                each(c, self);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
}

fn plain(styled: &str) -> String {
    let (mut look, mut out) = (Look::default(), String::new());
    for row in styled.lines() { look.along(row, |c, _| out.push(c)); out.push('\n'); }
    out
}

/// Where codex knows the terminal's own colour it draws no edges, but fills its box with another, an empty row over and under
/// what is typed. Here those two rows are the rules it draws elsewhere, so that the box is read in one way. Its sign is bold; one
/// that is dim too, or red, begins a message sent before, filled as the box is. Left as it is, and so not read: a sign with nothing
/// behind it, for an empty box has its hint and a long draft can be scrolled to its empty rows; and a box with pictures in it.
fn edged(styled: &str) -> String {
    struct Row { text: String, fill: Option<String>, sign: bool }
    let mut look = Look::default();
    let rows: Vec<Row> = styled.lines().map(|line| {
        let mut row = Row { text: String::new(), fill: None, sign: false };
        let mut one = true;
        look.along(line, |c, look| {
            if row.text.is_empty() {
                row.sign = matches!(c, '›' | '»') && look.bold && !look.dim && !matches!(look.text.as_deref(), Some("31" | "5;1"));
                row.fill = look.fill.clone();
            }
            one &= row.fill == look.fill;
            row.text.push(c);
        });
        // (of a row of spaces tmux may give only the colour)
        if row.text.is_empty() { row.fill = look.fill.clone(); }
        if !one { row.fill = None; }
        row
    }).collect();
    let Some(sign) = rows.iter().rposition(|r| r.sign && r.fill.is_some()) else { return styled.into() };
    let filled = |r: &Row| r.fill == rows[sign].fill;
    let empty = |r: &Row| r.text.trim().is_empty();
    // (that tmux tells the colour of a row that was only cleared isn't relied on over the sign)
    let top = rows[..sign].iter().rposition(|r| !filled(r) || empty(r)).filter(|&i| empty(&rows[i]));
    let end = sign + rows[sign..].iter().take_while(|r| filled(r)).count() - 1;
    let Some(top) = top.filter(|_| end > sign && empty(&rows[end])) else { return styled.into() };
    // (an arrow at the edge says that there is more of it)
    let nothing = |text: &str| text.trim_matches([' ', '↑', '↓']).is_empty();
    let bare = nothing(rows[sign].text.trim_start_matches(['›', '»'])) && rows[sign + 1..end].iter().all(|r| nothing(&r.text));
    if bare || rows[..top].last().is_some_and(|r| pictures(&r.text)) { return styled.into(); }
    let rule = "─".repeat(40);
    styled.lines().enumerate().map(|(i, line)| format!("{}\n", if i == top || i == end { rule.as_str() } else { line })).collect()
}

/// A styled capture as plain text, without the rules of pi's notices: its editor lies between the last two rules of
/// its borders' colour, and every coloured rule above those is a notice's, of that colour too in some themes.
/// A rule with no colour, as one typed in a draft or written in a reply, stays wherever it is.
fn unnoticed(styled: &str) -> String {
    let (mut look, mut rows) = (Look::default(), Vec::new());
    for line in styled.lines() {
        let (mut text, mut rule) = (String::new(), None);
        look.along(line, |c, look| {
            if c == '─' && text.is_empty() { rule = Some(look.text.clone()); }
            text.push(c);
        });
        let rule = rule.filter(|_| text.trim_end().chars().all(|c| c == '─') || pi_edge(&text));
        rows.push((text, rule));
    }
    let mut rules = rows.iter().enumerate().rev().filter_map(|(i, (_, rule))| Some((i, rule.as_ref()?)));
    if let Some((_, border @ Some(_))) = rules.next() && let Some((top, _)) = rules.find(|(_, rule)| *rule == border) {
        for (text, rule) in &mut rows[..top] {
            if matches!(rule, Some(Some(_))) { text.clear(); }
        }
    }
    rows.into_iter().map(|(text, _)| text + "\n").collect()
}

/// The upper edge of pi's box while it works, its spinner in it (since 0.85): "── ⠹ Working ────".
pub(crate) fn pi_edge(line: &str) -> bool {
    let line = line.trim();
    line.starts_with('─') && line.ends_with('─')
        && line.trim_start_matches('─').trim_start().starts_with(|c: char| ('\u{2800}'..='\u{28ff}').contains(&c))
}

/// A background task as agy lists it: "● [15:01:15] npm run dev running".
fn agy_task(line: &str) -> bool {
    line.trim().strip_prefix("● [").and_then(|l| l.split_once("] ")).is_some_and(|(at, does)| does.ends_with(" running")
        && at.len() == 8 && at.bytes().enumerate().all(|(i, b)| if matches!(i, 2 | 5) { b == b':' } else { b.is_ascii_digit() }))
}

// The first visible row may already be inside a clipped editor.
pub(crate) fn editor(agent: &str, lines: &[&str]) -> Option<std::ops::Range<usize>> {
    if agent == "opencode" {
        // its mode and model stand over the box's foot, under an empty row: a mode can be the person's own
        let bar = |l: &str| l.trim_start().strip_prefix('┃').map(str::to_owned);
        let named = lines.iter().rposition(|l| l.trim_start().starts_with("╹▀▀")).and_then(|foot| (foot.saturating_sub(3).max(1)..foot).rev().find(|&i|
            bar(lines[i]).is_some_and(|l| l.contains(" · ")) && bar(lines[i - 1]).is_some_and(|l| l.chars().take(8).all(char::is_whitespace))));
        // (over a foot, a draft's last row "Build the gate" is no mode's)
        let foot = lines.iter().any(|l| l.trim_start().starts_with("╹▀▀"));
        let end = named.or_else(|| lines.iter().rposition(|l| l.trim_start().strip_prefix('┃').is_some_and(|mode|
            matches!(mode.split_whitespace().next(), Some("Build" | "Plan")) && (!foot || mode.contains('·') || matches!(mode.trim(), "Build" | "Plan")))))?;
        let start = lines[..end].iter().rposition(|l| !l.trim_start().starts_with('┃')).map_or(0, |n| n + 1);
        return Some(start..end);
    }
    if agent == "grok" {
        let end = lines.iter().rposition(|l| l.trim().starts_with('╰') && l.trim().ends_with('╯'))?;
        let start = lines[..end].iter().rposition(|l| l.trim_start().starts_with('╭'))?;
        return Some(start + 1..end);
    }
    // An indented, shorter or annotated separator may itself be part of a draft.
    let border = |line: &str| {
        let line = plain_start(line);
        let text = line.trim_start();
        let dash = text.chars().next().filter(|c| matches!(c, '─' | '━'))?;
        let tail = text.trim_start_matches(dash);
        let width = text.len() - tail.len();
        (width >= 4 * dash.len_utf8() && plain_start(tail).trim().is_empty()).then_some((line.len() - text.len(), width, dash))
    };
    let mut end = lines.iter().rposition(|l| border(l).is_some())?;
    let bottom = border(lines[end]);
    // agy lists its background tasks under its box, with a rule of their own under them: the box ends at the one over them
    let over = lines[..end].iter().rposition(|l| border(l) == bottom).filter(|over| agent == "agy" && over + 1 < end && lines[over + 1..end].iter().all(|l| agy_task(l)));
    if let Some(over) = over { end = over; }
    // (one that says "↑ 2 more" has part of the draft over it: no top, as without a spinner)
    // claude has a thread's name in it ("── garden ────"); a draft's own rows are set in
    let named = |l: &str| matches!(agent, "claude" | "codex") && plain_start(l).starts_with('─') && l.matches('─').count() >= 20;
    let top = |l: &str| border(l) == bottom || named(l) || agent == "pi" && pi_edge(l) && !l.contains('↑')
        && bottom.is_some_and(|(indent, width, dash)| l.len() - l.trim_start().len() == indent && l.trim().chars().count() * dash.len_utf8() == width);
    let start = lines[..end].iter().rposition(|l| top(l)).map_or(0, |n| n + 1);
    // Without a distinct prompt glyph an exact-width rule in a draft looks like its top edge.
    if matches!(agent, "pi" | "agy") && lines[..start.saturating_sub(1)].iter().any(|l| top(l)) {
        return None;
    }
    // (such rows can be the end of a long draft: then no sign stands over them)
    if over.is_some() && !lines[start].starts_with('>') { return None; }
    Some(start..end)
}

fn draft(screen: &str) -> Option<bool> {
    let lines: Vec<_> = screen.lines().collect();
    let region = editor("claude", &lines)?;
    let complete = region.start != 0;
    occupied(&lines[region]).filter(|&draft| complete || draft)
}

fn occupied(lines: &[&str]) -> Option<bool> {
    let body: Vec<_> = lines.iter().map(|line| plain_start(plain_start(line).trim()).trim()).collect();
    let prompt = body.iter().find(|l| l.starts_with(['❯', '›', '»']))?;
    let continuation = body.iter().filter(|l| !l.is_empty()).count() > 1;
    let mut rest = prompt.strip_prefix(['❯', '›', '»'])?.trim_start();
    while let Some((sgr, tail)) = rest.strip_prefix("\x1b[").and_then(|s| s.split_once('m')) {
        // (a dim "↑" alone is codex's sign that the draft goes on above, not its hint)
        if matches!(sgr, "2" | "0;2") || sgr.starts_with("2;") { return Some(continuation || tail.split('\x1b').next().is_some_and(|t| t.trim() == "↑")); }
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
pub(crate) mod tests {
    /// Grok Build 2.0.25's screen, made up: its conversation (`said`, then its box and `keys`), `wide` columns in all, with
    /// its sidebar of 39 columns and their rule left of it where `bar`.
    pub(crate) fn grok_screen(wide: usize, bar: bool, said: &[&str], typed: &str, keys: &str) -> String {
        let wide = if bar { wide - 40 } else { wide };
        let mut rows: Vec<String> = said.iter().map(|l| l.to_string()).collect();
        let line = "─".repeat(wide - 6);
        rows.extend([format!("  ╭{line}╮"), format!("  │ ❯ {typed:<w$}│", w = wide - 9), format!("  ╰{} Grok 4.7 (high) ─╯", "─".repeat(wide - 24)), String::new(), format!("  {keys}")]);
        let side = ["", "  + New Agent", "", "  Projects                        [+]", "  Sessions", "  ◇ Round the till once · 店      now", "  ◇ Count the shop's jars…       2d"];
        rows.iter().enumerate().map(|(n, row)| {
            if !bar { return format!("{row}\n"); }
            let left = side.get(n).copied().unwrap_or("");
            format!("{left}{}│{row}\n", " ".repeat(39 - ratatui::text::Line::from(left).width()))
        }).collect()
    }

    /// With its sidebar and without, at any width, mallee reads the same: its box, what is typed there, whether it works, its
    /// mode, its approval and its plan's review. A table or a tree of the person's own is no sidebar.
    #[test]
    fn groks_sidebar_is_not_read_as_its_conversation() {
        const BUSY: &str = "Shift+Tab:mode  │  Ctrl+c:cancel  │  Ctrl+x:shortcuts";
        const REST: &str = "Shift+Tab:mode  │  Ctrl+x:shortcuts";
        let said = ["", "  [Sidebar] main ~/shop", "     ❯ Round the till once", "     ◈ Exploring 3 files", "   ⠴ Running 4 hooks… 0.4s   8.4s [stop]", "", ""];
        for wide in [80, 120, 200] {
            for bar in [false, true] {
                let read = |said: &[&str], typed: &str, keys: &str| mallee_mux::one_pane(grok_screen(wide, bar, said, typed, keys));
                let screen = read(&said, "", BUSY);
                assert!(!screen.contains("New Agent"), "{wide} {bar}\n{screen}");
                // (as it stands on the pane its box is not read: that is why it is cut)
                assert_eq!(check_box("grok", &grok_screen(wide, bar, &said, "", BUSY), false).is_err(), bar, "{wide} {bar}");
                assert!(check_box("grok", &screen, false).is_ok(), "{wide} {bar}\n{screen}");
                assert!(crate::live::working("grok", &screen) && !crate::live::working("grok", &read(&said[..4], "", REST)), "{wide} {bar}");
                assert_eq!(crate::live::mode("grok", &screen).as_deref(), Some("default"), "{wide} {bar}");
                assert!(crate::session::takes_words("grok", &screen) && crate::asks::on_screen("grok", &screen).is_none(), "{wide} {bar}");
                assert_eq!(pasted("grok", &read(&said, "Paint the gate", BUSY), "Paint the gate"), Some(true), "{wide} {bar}");
                let step = ["", "   ›  Tidy up", "   │ rm -rf build", "   2 (●) Yes, proceed", "   3 (○) No, reject", "   2/3:select  │  Tab:next option"];
                let asked = crate::asks::on_screen("grok", &read(&step, "", REST)).unwrap_or_else(|| panic!("{wide} {bar}"));
                assert!(asked.text.starts_with("grok asks to: Tidy up"), "{}", asked.text);
                let plan = mallee_mux::one_pane(grok_screen(wide, bar, &["", "  │ a approve  |  q quit plan │"], "", "c:comment  │  a:approve  │  Tab:prompt").replace("(high) ─╯", "(high) · plan approval ─╯"));
                assert_eq!(crate::asks::on_screen("grok", &plan).map(|a| a.text), Some(mallee_driver::asks::GROK_PLAN.into()), "{wide} {bar}\n{plan}");
            }
        }
        // what stands in a person's words has not every row: a table, a tree, a screen of this kind quoted in a transcript
        for own in ["  Name        │ Price\n  ───────────┼──\n  plum        │ 2\n❯ \n", "  + New Agent         │ quoted\nand a row with no rule\n", "\n            │ a\n            │ b\n"] {
            assert_eq!(mallee_mux::one_pane(own.into()), own);
        }
    }

    use super::*;

    #[test]
    fn enter_follows_pictures_only_when_each_left_its_sign() {
        let shown = |typed: &str| format!("────────\n❯ {typed}\n────────\n");
        let with = |typed: &str, pictures| after_pictures("claude", "", &shown(typed), "Water the beds", false, pictures).is_some();
        assert!(with("[Image #1] Water the beds", 1) && with("[Image #1] [Image #2] Water the beds", 2) && with("Water the beds", 0));
        // not taken as a picture, one too few, one more than was pasted, other words
        assert!(!with("/tmp/a.png Water the beds", 1) && !with("[Image #1] Water the beds", 2) && !with("[Image #1] [Image #2] Water the beds", 1) && !with("[Image #1] Water", 1));
    }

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
    fn a_paste_needs_its_own_editor_and_does_not_turn_into_a_login_warning() {
        let words = "Why does it say not authenticated?";
        for (agent, prompt) in [
            ("claude", "────────\n❯ |\n────────\n? for shortcuts"),
            ("codex", "────────\n› |\n────────"),
            ("pi", "────────\n|\n────────\nmodel"),
            ("agy", "────────\n> |\n────────\n? for shortcuts"),
            ("grok", "╭────╮\n│ ❯ |  │\n╰── Grok ─╯\nShift+Tab:mode"),
            ("opencode", "  ┃ |\n  ┃\n  ┃  Build · model\n  ╹▀▀▀▀"),
        ] {
            let before = prompt.replace('|', "");
            let after = prompt.replace('|', words);
            let ui = after_paste(agent, &before, &after, words, false).unwrap_or_else(|| panic!("{agent}"));
            assert!(!crate::live::sign_in(&ui));
            assert!(after_paste(agent, &before, &after, "other", false).is_none());
            assert!(after_paste(agent, &before, "Allow this edit?\n❯ 1. Yes", words, false).is_none());
            let interrupted = format!("{after}\nAllow this edit?\n❯ 1. Yes");
            assert!(after_paste(agent, &before, &interrupted, words, false).is_none(), "{agent}");
            let echo = format!("{before}\n{words}");
            assert!(after_paste(agent, &before, &echo, words, false).is_none());
            assert!(after_paste(agent, &before, &echo, words, true).is_some());
        }
    }

    #[test]
    fn opencode_folds_a_long_paste_and_only_that_paste_is_entered() {
        // opencode 2.5 itself, given a comment on its plan
        let real = include_str!("testdata/opencode-paste.screen");
        let fold = "[Pasted ~4 lines]";
        assert_eq!(real.matches(fold).count(), 1);
        let (four, long) = ("On the plan\n\nRead them back.\nWhich?", "word ".repeat(31));
        let sent = |typed: &str, words: &str| {
            let after = real.replace(fold, typed);
            let phone = after_paste("opencode", &real.replace(fold, ""), &after, words, false).is_some();
            assert_eq!(pasted("opencode", &after, words), Some(phone), "every way in alike: {typed}");
            phone
        };
        assert!(sent(fold, four) && sent(fold, &format!("\n{four}\n")) && sent(fold, &four.replace('\n', "\r\n")));
        assert!(sent("[Pasted ~1 lines]", &long) && sent("two  ┃  lines", "two ┃ lines"));
        for (typed, words) in [
            ("[Pasted ~5 lines]", four), ("[Pasted ~1 lines]", "short"), ("[Pasted ~2 lines]", "two\nlines"), ("", four), (&format!("draft {fold}"), four),
            (&format!("{fold} draft"), four), (&format!("{fold} {fold}"), four), ("[Pasted text #1 +4 lines]", four),
        ] { assert!(!sent(typed, words), "{typed}"); }
        // the others do not draw it so: there it is someone's words
        assert!(after_paste("pi", "────────\n\n────────\nm", &format!("────────\n{fold}\n────────\nm"), four, false).is_none());
        // the sidebar beside the box is not in it
        let rows: Vec<String> = real.lines().map(|l| if l.contains(fold) { format!("{l:<200}  2 files changed") } else { l.into() }).collect();
        assert_eq!(pasted("opencode", &rows.join("\n"), four), Some(true));
    }

    #[test]
    fn words_from_here_are_entered_when_the_editor_has_them() {
        let screen = |typed: &str| format!("────────\n❯ {typed}\n────────\n? for shortcuts");
        let (words, long) = ("Look at https://example.com/a/b", "Say each of these words again, one by one, slowly, then stop there.");
        let seen = |typed: &str, words: &str| pasted("claude", &screen(typed), words);
        for typed in [words, "Look at https://exam\n  ple.com/a/b", "[Image #1] Look at https://example.com/a/b", "[Pasted text #1 +4 lines]"] { assert_eq!(seen(typed, words), Some(true), "{typed}"); }
        assert_eq!(seen(&long[4..], long), Some(true), "its top is scrolled away");
        for typed in ["", "draft Look at https://example.com/a/b", "b", "something else"] { assert_eq!(seen(typed, words), Some(false), "{typed}"); }
        // typed on with signs alone: after a wait that counts too, and what the screen changes of the words does not
        for on in ["?", " !!", " ..."] {
            let more = format!("Did it, or not? Say so — it's \"done\"{on}");
            assert_eq!((seen(&more, "Did it, or not? Say so — it's \"done\""), pasted_alone("claude", &screen(&more), "Did it, or not? Say so — it's \"done\"")), (Some(true), Some(false)), "{on}");
        }
        assert_eq!(pasted_alone("claude", &screen("Did it, or not? Say so it's \"done\""), "Did it, or not?\nSay so — it's \"done\" ✅"), Some(true));
        // no editor to read, a command, no words
        assert_eq!((pasted("claude", "? for shortcuts\n❯ ", words), seen("/compact  [instructions]", "/compact"), seen("?", "?")), (None, None, None));
    }

    /// Each agent's own screen at work (as live.rs has them), said something while it goes on drawing.
    #[test]
    fn words_said_while_it_works_are_known_to_be_in_its_box_and_only_there() {
        let words = "Also run the slow tests";
        for (agent, screen) in [
            ("claude", "⏺ Sleeping\n  ⎿  $ sleep 45 (~s)\n✻ Coalescing… (~s)\n────────\n❯ |\n────────\n  esc to interrupt"),
            ("codex", "› run tools\n• Working (7m ~s • esc to interrupt)\n────────\n› |\n────────"),
            ("pi", "run tools\n⠹ Working ~s\n────────\n|\n────────\ngemini-4-neon • xhigh"),
            ("agy", "> run ls\n⣻  Running command ~...\n└ Tip: View artifacts with /artifact.\n────────\n> |\n────────\nesc to cancel        auto · Gemini 4 Neon · low"),
            ("grok", "  ┃  The user just\n   ⠧ Thinking… ~s                 2.0s [stop]\n  ╭────╮\n  │ ❯ |  │\n  ╰── Grok 4.7 (high) ─╯\n  Shift+Tab:mode  │  Ctrl+c:cancel  │  Ctrl+x:shortcuts"),
            ("opencode", "  ┃  run it\n     ⠹ ~ thoughts\n     Press ctrl+b to move running work to the background\n  ┃ |\n  ┃  Build · DeepSeek\n  ╹▀▀▀▀\n   ⬝⬝■■ esc interrupt                ctrl+p commands"),
        ] {
            let at = |time: &str, typed: &str| screen.replace('~', time).replace('|', typed);
            let (before, after) = (at("19", ""), at("20", words));
            assert!(agent == "codex" || agent == "pi" || crate::live::working(agent, &before), "{agent} works");
            let asks = |ui: &str| crate::asks::may_ask(agent, ui) || crate::live::sign_in(ui);
            assert!(!asks(&before), "{agent}");
            let ui = after_paste(agent, &before, &after, words, false).unwrap_or_else(|| panic!("{agent}"));
            assert!(!asks(&ui), "{agent}: {ui}");
            // written elsewhere, or beside a draft: no Enter
            let elsewhere = format!("{words}\n{}", at("20", ""));
            assert!(after_paste(agent, &before, &elsewhere, words, false).is_none(), "{agent}");
            assert!(after_paste(agent, &before, &at("20", &format!("draft {words}")), words, false).is_none(), "{agent}");
            // a permission came up under the box, or in its place
            for asked in [format!("{after}\nDo you want to proceed?\n❯ 1. Yes\n  2. No\nEsc to cancel"), "Do you want to proceed?\n❯ 1. Yes\n  2. No\nEsc to cancel".into()] {
                assert!(after_paste(agent, &before, &asked, words, false).is_none_or(|ui| asks(&ui)), "{agent}");
            }
        }
    }

    #[test]
    fn native_drafts_and_suggestions_are_distinct() {
        let occupied = |prompt| draft(&format!("› old message\n────────\n{prompt}\n────────\n  shortcuts")) == Some(true);
        assert!(!occupied("\x1b[1m›\x1b[0m \x1b[2mAsk Codex to do anything\x1b[0m"));
        assert!(!occupied("❯\u{a0}\x1b[2mTry editing the file\x1b[0m"));
        assert!(!occupied("❯\u{a0}"));
        assert!(occupied("\x1b[1m›\x1b[0m      \x1b[2m↑\x1b[0m"));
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
    fn clipped_editors_keep_their_drafts_but_never_look_ready_for_remote_input() {
        assert_eq!(draft("› unfinished\n────────"), Some(true));
        assert_eq!(draft("❯ private\n  more\n────────\n? for shortcuts"), Some(true));
        assert!(check_phone_prompt("codex", "› \n────────").is_err());
    }

    #[test]
    fn pis_notices_are_told_from_a_rule_in_a_draft_by_colour_alone() {
        const RULE: &str = "────────────";
        const EDGE: &str = "\x1b[38;2;90;100;200m";
        // as tmux writes it: a colour at its change, and back at the next row's start
        let notice = format!("\x1b[33m{RULE}\n\x1b[39m \x1b[1m\x1b[33mUpdate Available\n\x1b[0m \x1b]8;;https://x.example\x1b\\Changelog\x1b]8;;\x1b\\\n\x1b[33m{RULE}\n\x1b[39m\n");
        let editor = |draft: &str| format!("{EDGE}{RULE}\n\x1b[39m{draft}\n{EDGE}{RULE}\n\x1b[39m~/src (main)\n");
        let ready = |styled: String| check_phone_prompt("pi", &unnoticed(&styled)).is_ok();
        assert!(ready(editor("")));
        assert!(ready(format!("{notice}{notice} READY\n{}", editor(""))));
        assert!(!ready(format!("{notice}{}", editor("private"))));
        // a rule in the draft, alone or with a notice above; and one in a reply, which has no colour either
        assert!(!ready(editor(&format!("private\n{RULE}\n "))));
        assert!(!ready(format!("{notice}{}", editor(&format!("private\n{RULE}\n ")))));
        assert!(!ready(format!("{RULE}\n{}", editor(""))));
        // a notice of the editor's own colour, as in some themes
        let alike = notice.replace("\x1b[33m", EDGE);
        assert!(ready(format!("{alike}{notice}{alike}{}", editor(""))));
        assert!(!ready(format!("{alike}{}", editor(&format!("private\n{RULE}\n ")))));
        // its top scrolled away under a notice; borders with no colour; no colours at all
        for notice in [&notice, &alike] { assert!(!ready(format!("{notice}{EDGE}─── ↑ 3 more\n\x1b[39mprivate\n{EDGE}{RULE}\n"))); }
        assert!(!ready(format!("{notice}{RULE}\n\n{RULE}\n")));
        assert!(!ready(format!("{RULE}\n Update Available\n{RULE}\n\n{RULE}\n\n{RULE}\n")));
        // pi 1.9 itself, its theme's notices as its borders; and with words left in its box
        let real = include_str!("testdata/pi-notices.screen");
        assert!(ready(real.into()));
        let empty = "\x1b[7m\x1b[39m \x1b[0m";
        assert_eq!(real.matches(empty).count(), 1);
        assert!(!ready(real.replace(empty, "\x1b[39mprivate")));
        assert!(!ready(real.replace(empty, &format!("\x1b[39mprivate\n{}\n ", "─".repeat(200)))));
        // what was pasted is found again under the notice, and only that
        let (before, after) = (unnoticed(&format!("{notice}{}", editor(""))), unnoticed(&format!("{notice}{}", editor("Go on"))));
        assert!(after_paste("pi", &before, &after, "Go on", false).is_some());
        assert!(after_paste("pi", &before, &after, "Go", false).is_none());
    }

    /// Every form of its box that a real agent is known to draw: at rest, at work, narrow, with a draft.
    #[test]
    fn words_go_only_into_a_box_that_is_surely_empty_and_into_each_usual_one() {
        let wide = "─".repeat(100);
        let (narrow, titled) = ("─".repeat(30), format!("── garden {}", "─".repeat(90)));
        let codex = |typed: &str| format!("\x1b[1m›\x1b[0m Fix it\n\n• Done.\n\n\x1b[48;5;236m\n\x1b[1m›\x1b[0m\x1b[48;5;236m {typed}\n\n\x1b[49m  gpt-6 · ~/garden");
        let hint = "\x1b[2mAsk Codex to do anything\x1b[0m\x1b[48;5;236m";
        let long = include_str!("testdata/opencode-long.screen");
        let grok = |typed: &str| format!("  ╭{0}╮\n  │ ❯ {typed:<56}│\n  ╰{1} Grok 4.7 (high) ─╯\n  Shift+Tab:mode", "─".repeat(60), "─".repeat(41));
        let open = |typed: &str, mode: &str| format!("  ┃\n  ┃  {typed}\n  ┃\n  ┃  {mode} · Kimi K3.1 Pro\n  ╹{}\n  ~/garden:main", "▀".repeat(60));
        let empty = [
            ("claude", format!("⏺ Done.\n{wide}\n❯ \n{wide}\n  ? for shortcuts")), ("claude", format!("{narrow}\n❯\u{a0}\x1b[2mTry \"fix it\"\x1b[0m\n{narrow}\n  ⏵⏵ auto mode on")),
            ("claude", format!("✻ Smooshing… (4s · ↓ 186 tokens)\n\x1b[38;5;244m{titled}\x1b[39m\n❯ \n\x1b[38;5;244m{wide}\x1b[39m\n  esc to interrupt")),
            ("codex", format!("{wide}\n› {hint}\n{wide}\n  gpt-6")), ("codex", format!("• Working (3s • esc to interrupt)\n{narrow}\n› \n{narrow}\n  gpt-6")), ("codex", codex(hint)),
            ("codex", codex(hint).replace("• Done.", "• Working (3s • esc to interrupt)")),
            ("pi", unnoticed(include_str!("testdata/pi-notices.screen"))), ("pi", format!("Done.\n── ⠹ Working {}\n\n{wide}\n0.0%/1.0M (auto)", "─".repeat(87))),
            ("pi", format!("⠹ Working...\n\n{narrow}\n\n{narrow}\n0.0%/1.0M (auto)")),
            ("agy", format!("{wide}\n> \n{wide}\n? for shortcuts        auto · Gemini 4 Neon · low")), ("agy", format!("⣻  Running command...\n{narrow}\n>\n{narrow}\nesc to cancel")),
            ("grok", grok("")), ("grok", format!("   ⠧ Thinking… 2s   2.0s [stop]\n{}  │  Ctrl+c:cancel", grok(""))),
            ("opencode", long.into()), ("opencode", include_str!("testdata/opencode-reply.screen").into()), ("opencode", open("", "Shopkeeper")),
            ("opencode", open("Ask anything… \"Fix a TODO in the code\"", "Build")), ("opencode", open("", "Build").replace("~/garden:main", "⬝⬝■■ esc interrupt")),
        ];
        for (agent, screen) in &empty { assert_eq!(check_box(agent, screen, true), Ok(()), "{agent}:\n{screen}"); }
        // from the page and the phone only where the words can be read once they stand there, or they would stay without Enter
        for (agent, screen) in &empty {
            let screen = &if *agent == "codex" { edged(screen) } else { screen.clone() };
            assert_eq!(check_phone_prompt(agent, screen), Ok(()), "{agent}:\n{screen}");
            let mut lines: Vec<&str> = screen.lines().collect();
            let region = editor(agent, &lines).unwrap();
            lines[region.clone()].fill(if *agent == "opencode" { "  ┃" } else { "" });
            lines[region.start] = match *agent { "claude" => "❯ Water the beds", "codex" => "› Water the beds", "agy" => "> Water the beds", "grok" => "  │ ❯ Water the beds │", "opencode" => "  ┃  Water the beds", _ => "Water the beds" };
            assert!(after_paste(agent, screen, &lines.join("\n"), "Water the beds", false).is_some(), "{agent}:\n{}", lines.join("\n"));
        }
        // a codex without edges: at rest, at work, with two rules in the reply over it, and right under a message sent before
        let filled = |typed: &str| edged(&codex(typed));
        let sent = |sign: &str, words: &str| format!("• Done.\n\x1b[48;5;236m\n{sign}›\x1b[0m\x1b[48;5;236m {words}\n\n\x1b[49m");
        let before = sent("\x1b[1m\x1b[2m", "Water the beds");
        for over in ["• Working (3s • esc to interrupt)", &format!("{wide}\n• Done.\n{wide}"), &before] {
            let screen = |typed: &str| edged(&codex(typed).replace("• Done.", over));
            assert_eq!((check_phone_prompt("codex", &screen(hint)), check_box("codex", &screen(hint), true)), (Ok(()), Ok(())), "{over}");
            for typed in ["And the f", "\n  And the f", "And\n\n  the f"] {
                assert!(check_phone_prompt("codex", &screen(typed)).is_err() && check_box("codex", &screen(typed), true).is_err(), "{over}\n{typed}");
                assert_eq!(draft(&screen(typed)), Some(true), "{over}\n{typed}");
            }
            // short, broken at its edge, of many lines; whole, and nothing beside it
            for (words, typed) in [("Water the beds", "Water the beds"), ("Water the beds, then the pots by the wall", "Water the beds, then the\n  pots by the wall"), ("Water:\n\n- the beds\n- the pots", "Water:\n\n  - the beds\n  - the pots")] {
                let after = plain(&screen(typed));
                assert!(after_paste("codex", "", &after, words, false).is_some(), "{over}\n{after}");
                assert_eq!((pasted("codex", &after, words), pasted("codex", &after, "Mow the lawn")), (Some(true), Some(false)), "{over}\n{after}");
                assert!(after_paste("codex", "", &plain(&screen(&format!("And the f{typed}"))), words, false).is_none(), "{over}\n{typed}");
            }
        }
        // the same words where the box is gone: as they were sent, spoken, or a menu's choice. No Enter
        for gone in [before.clone(), sent("\x1b[1m\x1b[38;5;1m", "Water the beds"), sent("\x1b[1m  ", "Water the beds"), format!("{before}\n› 1. Yes, proceed (y)"), codex("Water the beds").replace("\x1b[49m", "\x1b[49m› 1. Yes\n")] {
            assert!(after_paste("codex", "", &plain(&edged(&gone)), "Water the beds", false).is_none(), "{gone}");
        }
        assert!(check_phone_prompt("codex", &filled("And the f")).is_err());
        // its other sign, at effort "ultra": read in the same way
        let ultra = |typed: &str| edged(&codex(typed).replace("\x1b[48;5;236m\n\x1b[1m›", "\x1b[48;5;236m\n\x1b[1m»"));
        assert!(ultra(hint).contains('»') && check_phone_prompt("codex", &ultra(hint)).is_ok() && check_box("codex", &ultra(hint), true).is_ok());
        assert!(check_phone_prompt("codex", &ultra("And the f")).is_err() && check_box("codex", &ultra("And the f"), true).is_err());
        assert!(after_paste("codex", "", &plain(&ultra("Water the beds")), "Water the beds", false).is_some());
        // no hint, so a long draft scrolled to its empty rows; and pictures over the hint
        let edge = format!("{}\x1b[2m↑\x1b[0m\x1b[48;5;236m", " ".repeat(90));
        let pictured = codex(hint).replace("\x1b[48;5;236m\n", "\x1b[48;5;236m\n  \x1b[36m[Image #1]\x1b[39m\n\n");
        assert!(pictured.contains("[Image #1]"));
        for screen in [codex(""), codex("\n\n"), codex(&edge), codex(&format!("{edge}\n")), pictured, format!("{wide}\n  [Image #1]\n\n› {hint}\n{wide}\n  gpt-6")] {
            let screen = edged(&screen);
            assert!(check_box("codex", &screen, true).is_err() && check_phone_prompt("codex", &screen).is_err(), "{screen}");
        }
        let draft = [
            ("claude", format!("{titled}\n❯ And the f\n{wide}\n  ? for shortcuts")), ("codex", format!("{wide}\n› And the f\n{wide}\n  gpt-6")), ("codex", codex("And the f")),
            ("codex", codex("")), ("pi", format!("── ⠹ Working {}\nAnd the f\n{wide}", "─".repeat(87))), ("agy", format!("{wide}\n> And the f\n{wide}")), ("grok", grok("And the f")),
            ("opencode", open("And the f", "Shopkeeper")), ("opencode", open("And the f", "Build")), ("opencode", open("Build it · now", "Shopkeeper")),
        ];
        for (agent, screen) in &draft { assert!(check_box(agent, screen, true).is_err(), "{agent}:\n{screen}"); }
        // codex at effort "ultra" has another sign, in both forms of its box
        for (typed, may) in [(hint, true), ("And the f", false), ("", false)] {
            for screen in [codex(typed), format!("{wide}\n\x1b[1m›\x1b[0m {typed}\n{wide}\n  gpt-6")] {
                let at = screen.rfind('›').unwrap();
                let ultra = format!("{}»{}", &screen[..at], &screen[at + '›'.len_utf8()..]);
                assert_eq!(check_box("codex", &ultra, true).is_ok(), may, "{ultra}");
            }
        }
        // a long draft scrolled to an empty row of it: the arrow at its edge is dim, and no hint
        for sign in ["›", "»"] {
            let scrolled = codex(&format!("{}\x1b[2m↑\x1b[0m\x1b[48;5;236m\n  And the f", " ".repeat(90))).replace("\x1b[1m›\x1b[0m\x1b[48", &format!("\x1b[1m{sign}\x1b[0m\x1b[48"));
            assert!(check_box("codex", &scrolled, true).is_err(), "{scrolled}");
        }
        // a status line of the person's own is no menu
        assert_eq!(check_box("claude", &format!("{wide}\n❯ \n{wide}\n  ❯ garden main"), true), Ok(()));
        // an opencode whose mode can't be told
        assert!(check_box("opencode", "  ┃\n  ┃  And the f\n  ┃  Build the gate\n  ┃\n  ┃  Shopkeeper\n  ╹▀▀▀▀▀▀▀▀", true).is_err());
        // a terminal that gives no colours
        for (typed, may) in [("", true), ("Try \"fix it\"", true), ("And the f", false)] {
            assert_eq!(check_box("claude", &format!("{wide}\n❯ {typed}\n{wide}\n  ? for shortcuts"), false).is_ok(), may, "{typed}");
        }
        assert!(check_box("codex", "› Ask Codex to do anything\n\n  gpt-6", false).is_ok() && check_box("codex", "› And the f\n\n  gpt-6", false).is_err());
        // edges that nobody here knows, empty or not
        for agent in crate::mux::AGENTS {
            for typed in ["", "And the f"] {
                let screen = format!("Done.\n┏━━ {agent} ━━┓\n  {typed}\n┗━━ ready ━━┛\n");
                let said = check_box(agent, &screen, true);
                assert!(said.as_ref().is_err_and(|why| why.contains("Look in Terminal")), "{agent}: {said:?}");
                assert_eq!(check_phone_prompt(agent, &screen), said, "from the page");
            }
        }
    }

    #[test]
    fn pis_box_is_read_with_its_spinner_in_the_upper_edge() {
        const RULE: &str = "────────────";
        const EDGE: &str = "\x1b[38;2;90;100;200m";
        let notice = format!("\x1b[33m{RULE}\n\x1b[39m Update Available\n\x1b[33m{RULE}\n\x1b[39m\n");
        let alike = notice.replace("\x1b[33m", EDGE);
        let boxed = |top: &str, draft: &str| format!("{EDGE}{top}\n\x1b[39m{draft}\n{EDGE}{RULE}\n\x1b[39m~/src (main)\n");
        for top in ["── ⠹ Work ──", "───⠹────────"] {
            for above in ["", &notice, &alike] {
                let screen = |draft: &str| unnoticed(&format!("{above}{}", boxed(top, draft)));
                assert!(check_phone_prompt("pi", &screen("")).is_ok(), "{top}");
                assert!(check_phone_prompt("pi", &screen("private")).is_err(), "{top}");
                assert_eq!(pasted("pi", &screen("Go on"), "Go on"), Some(true), "{top}");
                assert_eq!(pasted("pi", &screen("private Go on"), "Go on"), Some(false), "{top}");
                assert!(after_paste("pi", &screen(""), &screen("Go on"), "Go on", false).is_some(), "{top}");
                // such a line in the draft hides nothing over it
                assert!(check_phone_prompt("pi", &screen(&format!("private\n{top}\n "))).is_err(), "{top}");
                assert!(check_phone_prompt("pi", &screen(&format!("private\n{RULE}\n "))).is_err(), "{top}");
            }
            assert!(check_phone_prompt("pi", &unnoticed(&boxed(RULE, &format!("private\n{top}\n ")))).is_err(), "{top}");
        }
        // part of the draft is scrolled away: not read, and no notice is taken for its top
        let more = unnoticed(&format!("{notice}{}", boxed("─ ⠹ ↑ 2 more ─", "")));
        assert!(check_phone_prompt("pi", &more).is_err());
        assert_eq!(pasted("pi", &more, "Go on"), None);
    }

    #[test]
    fn a_short_rule_in_the_editor_does_not_hide_unsent_text() {
        assert!(check_phone_prompt("pi", "────────\nprivate\n──── notes\n \n────────").is_err());
        assert!(check_phone_prompt("pi", "────────\nprivate\n────\n \n────────").is_err());
        assert!(check_phone_prompt("pi", "────────\nprivate\n────────\n \n────────").is_err());
        assert!(check_phone_prompt("agy", "────────\n> private\n────────\n>\n────────").is_err());
    }

    /// As recorded from an agy with a task in the background; the words are made up.
    #[test]
    fn agys_box_is_read_with_its_background_tasks_under_it() {
        let rule = "─".repeat(60);
        let task = "  ● [15:01:15] npm run dev running        ";
        let screen = |draft: &str, under: &[&str]| format!("  The gate is painted.\n\n{rule}\n{draft}\n{rule}\n{}\n{rule}\n? for shortcuts        \n", under.join("\n"));
        let check = |screen: &str| check_phone_prompt("agy", screen);
        for under in [&[task][..], &[task, "  ● [15:02:40] npm test -- --watch running"]] {
            let (empty, typed) = (screen(">           ", under), screen("> Water the beds", under));
            assert_eq!(check(&empty), Ok(()));
            assert!(check(&typed).unwrap_err().contains("agy’s own terminal"));
            assert!(after_paste("agy", &empty, &typed, "Water the beds", false).is_some());
            // a draft with such a rule in it, or whose first rows are out of sight, is never taken for an empty box
            assert!(check(&screen(&format!("> private\n{rule}\n>"), under)).is_err());
            assert!(check(&screen("the end of a long draft", under)).is_err());
        }
        // rows like that in the draft itself, and rows under the box that say something else
        assert!(check(&format!("Done.\n{rule}\n> \n{task}\n{rule}\n? for shortcuts")).is_err());
        assert!(check(&format!("Done.\n{rule}\n{task}\n{rule}\n? for shortcuts")).is_err());
        assert!(check(&format!("> Paint it\n{rule}\nDone.\n{rule}\n{task}\n{rule}\n? for shortcuts")).is_err());
        for other in ["  Allow this command?", "> ● [15:01:15] npm run dev running", "  ● [now] npm run dev running", "  ● [15:01:15] npm run dev failed"] { assert!(check(&screen(">", &[task, other])).is_err(), "{other}"); }
    }

    #[test]
    fn a_session_a_worktree() {
        assert!(session("/Users/x/src/shop").starts_with("mallee-shop-"));
        assert_ne!(session("/a/shop"), session("/b/shop"));
        assert_eq!(quote("--model"), "--model");
        assert_eq!(quote("it's here"), "'it'\\''s here'");
    }

    #[test]
    fn a_paste_drawn_bit_by_bit_is_waited_for_and_never_entered_in_part() {
        let words = "Water the beds, then the pots by the wall and at last the trees behind the shed.";
        let screen = |typed: &str| format!("────────\n> {typed}\n────────\n? for shortcuts");
        let whole = |s: &str| pasted("agy", s, words) != Some(false);
        // pieces, each after the last look: how many are drawn in the end
        let run = |pieces: &[&str]| {
            let n = std::cell::Cell::new(0);
            let took = arrived("agy", words, || { n.set(n.get() + 1); Ok(screen(pieces[((n.get() - 1) / 6).min(pieces.len() - 1)])) }, whole).unwrap();
            (took, n.get())
        };
        std::thread::scope(|t| {
            t.spawn(|| assert!(run(&["", &words[..10], &words[..30], &words[..50], &words[..70], words]).0));
            t.spawn(|| { let (took, looks) = run(&["", &words[..30]]); assert!(!took && looks > 10, "stopped half way"); });
            t.spawn(|| { let (took, looks) = run(&["mine"]); assert!(!took && looks <= 21, "something else"); });
            t.spawn(|| assert!(arrived("agy", words, || Err("gone".into()), whole).is_err()));
        });
        // the end of a tall message is all of it, unless those letters come before as well
        let tall = format!("{} the end of it all, where nothing comes again", "again ".repeat(30));
        assert_eq!(pasted("agy", &screen(&tall[90..]), &tall), Some(true));
        assert_eq!(pasted("agy", &screen(&"again ".repeat(10)), &"again ".repeat(30)), Some(false));
        assert_eq!(drawn("agy", &screen("Water the"), words), Some(8));
        assert_eq!(drawn("agy", &screen("[Image #1] Water the"), words), Some(8));
        assert_eq!(drawn("agy", &screen("the pots"), words), None);
    }

    #[test]
    fn a_paste_pi_folds_is_known_by_its_count_and_one_with_no_known_rule_holds_nobody_up() {
        let boxed = |typed: &str| format!("────────\n{typed}\n────────\nmodel • high");
        let phone = |typed: &str, words: &str| after_paste("pi", &boxed(""), &boxed(typed), words, false).is_some();
        let (fifteen, long) = (vec!["a line"; 15].join("\n"), "word ".repeat(240));
        for (typed, words) in [
            ("[paste #1 +15 lines]", &fifteen), ("[paste #12 +15 lines]", &fifteen), ("[paste #2 +16 lines]", &format!("{fifteen}\n")),
            ("[paste #1 +15 lines]", &fifteen.replace('\n', "\r\n")), ("[paste #3 1200 chars]", &long), ("[paste #1 1203 chars]", &format!("\t{}", &long[1..])),
        ] { assert!(phone(typed, words) && pasted("pi", &boxed(typed), words) == Some(true), "{typed}"); }
        for (typed, words) in [
            ("[paste #1 +14 lines]", &fifteen), ("[paste #1 90 chars]", &fifteen), ("[paste #1 +10 lines]", &vec!["a line"; 10].join("\n")), ("[paste #1 1199 chars]", &long),
            ("draft [paste #1 +15 lines]", &fifteen), ("[paste #1 +15 lines] draft", &fifteen), ("[paste #x +15 lines]", &fifteen), ("[paste #1 +15 lines][paste #2 +15 lines]", &fifteen),
        ] { assert!(!phone(typed, words) && pasted("pi", &boxed(typed), words) == Some(false), "{typed}"); }
        // grok's program has these words, not when it folds: from here it is sent as before, from a phone it is not
        let grok = |typed: &str| format!("╭────╮\n│ ❯ {typed}  │\n╰── Grok ─╯\nShift+Tab:mode");
        for typed in ["Pasted: 15 lines", "Pasted: 1 line", "[Pasted: 2 KB]"] {
            assert_eq!(pasted("grok", &grok(typed), &fifteen), None, "{typed}");
            assert!(after_paste("grok", &grok(""), &grok(typed), &fifteen, false).is_none());
        }
        for typed in ["draft Pasted: 15 lines", "Pasted: 15 lines draft", "[Image: a cat]", ""] { assert_eq!(pasted("grok", &grok(typed), &fifteen), Some(false), "{typed}"); }
    }

    #[test]
    fn only_what_was_stopped_is_cleared_from_claudes_box() {
        let words = letters("Fix the cart\nand the search");
        assert!(returned("Fixthecartandthesearch", &words, None));
        assert!(!returned("Fixthecart", &words, None) && !returned("", &words, None) && !returned("[Pastedtext#1+3lines]", &words, None));
        assert!(returned("Fixthecart", &words, Some(22)));
        assert!(!returned("Fixthecartmine", &words, Some(22)) && !returned("Fixthecart", &words, Some(10)), "typed there, or not getting less");
    }
}

#[cfg(test)]
mod no_terminal {
    #[test]
    fn a_thread_with_no_terminal_is_never_shown_by_tmux() {
        let said = super::agent_screen("w-abc123", false).err().unwrap();
        assert!(said.contains("no screen of its own"), "{said}");
    }
}
