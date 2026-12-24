//! What an agent at work shows on its own screen before its transcript has
//! it: the reply as it is being written (claude writes a reply to its
//! transcript only once the block is done), and what it is doing now.
//!
//! claude draws each block of a reply after a ⏺, text or a tool call
//! (⏺ Bash(cargo test)), its spinner line under them (✻ Whirring… (esc to
//! interrupt)), and its prompt between two rules under that.

/// What the screen shows: the reply being written, and what it does now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub writing: String,
    pub doing: String,
    /// what its spinner says after the word, its time and "esc to interrupt" left out (↓ 16.0k tokens · thinking some more)
    pub detail: String,
}

/// The verbs claude starts a folded line of tool calls with.
pub const TOOL_VERBS: &[&str] = &["Running ", "Ran ", "Reading ", "Read ", "Searching", "Searched ", "Listing", "Listed ", "Writing ", "Wrote ", "Editing ", "Edited ", "Updating ", "Updated ", "Fetching ", "Fetched "];

fn rule(l: &str) -> bool {
    let t = l.trim();
    t.chars().count() >= 20 && t.chars().all(|c| matches!(c, '─' | '━' | '▔' | '▁' | '╭' | '╮' | '╰' | '╯'))
}

/// A tool call's block: ⏺ Name( or ⏺ Name, a word and nothing else.
fn call(block: &str) -> bool {
    let name: String = block.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':').collect();
    !name.is_empty() && block[name.len()..].starts_with('(')
}

/// claude's screen, read.
pub fn claude(screen: &str) -> Live {
    let lines: Vec<&str> = screen.lines().collect();
    // everything above its prompt's upper rule
    let Some(top) = lines.iter().rposition(|l| rule(l)).and_then(|b| lines[..b].iter().rposition(|l| rule(l))) else { return Live::default() };
    let mut above = &lines[..top];
    // Claude's cost bar uses the same ● as a reply. On narrow screens its
    // numbers wrap onto indented rows and the button labels get clipped.
    if let Some(i) = above.iter().rposition(|l| !l.is_empty() && !l.starts_with(' '))
        && let Some(row) = above[i].strip_prefix("● ")
        && (row.contains("[-]") || row.contains("[+]"))
        && (row.contains("Review  Audit") || row.starts_with("full  ") || row.starts_with("off  "))
    {
        above = &above[..i];
    }
    let mut live = Live::default();
    // the spinner's line: its words, up to the …
    if let Some(s) = above.iter().rev().take(4).find(|l| l.contains("esc to interrupt") || l.contains('…')) {
        let words = s.trim().trim_start_matches(|c: char| !c.is_alphanumeric());
        live.doing = words.split('…').next().unwrap_or("").trim().to_string();
        let inside = s.split_once('(').and_then(|(_, r)| r.rsplit_once(')')).map_or("", |(i, _)| i);
        let time = |p: &str| p.split_whitespace().all(|w| w.trim_end_matches(['s', 'm', 'h']).chars().all(|c| c.is_ascii_digit()) && w.chars().any(|c| c.is_ascii_digit()));
        live.detail = inside.split(" · ").map(str::trim).filter(|p| !p.is_empty() && !time(p) && *p != "esc to interrupt").collect::<Vec<_>>().join(" · ");
    }
    // only what came after the last thing you said
    let from = above.iter().rposition(|l| l.starts_with("❯ ") || l.starts_with("> ")).map_or(0, |i| i + 1);
    let above = &above[from..];
    // claude folds its tool calls into a line of their own (Running cat a.txt…, Ran 2 shell commands)
    let folded = |l: &str| l.starts_with("  ") && !l.starts_with("   ") && TOOL_VERBS.iter().any(|v| l.trim_start().starts_with(v));
    let tool_at = above.iter().rposition(|l| folded(l));
    // ⏺ on macOS, ● where its font has no ⏺ (Linux)
    let mark = |l: &str| l.trim_start().starts_with(['⏺', '●']);
    // stopped: the call it stopped at still stands, and runs no more, whatever claude draws under it
    let last = above.iter().rposition(|l| mark(l) || folded(l)).unwrap_or(0);
    // (but for a turn that has begun since, which says so by its spinner)
    if !working("claude", screen) && above[last..].iter().any(|l| l.trim_start().strip_prefix('⎿').is_some_and(|t| t.trim_start().starts_with("Interrupted · "))) { return Live::default(); }
    // a running call's ⏺ blinks: drawn off, its line is two in with its ⎿ result right under it (text never has one)
    let blinked = |i: usize| {
        let l = above[i];
        l.starts_with("  ") && !l.starts_with("   ") && !l.trim().is_empty()
            && above[i + 1..].iter().map(|l| l.trim_start()).find(|t| !t.is_empty()).is_some_and(|t| t.starts_with('⎿'))
    };
    let Some(at) = (0..above.len()).rev().find(|&i| mark(above[i]) || blinked(i)) else {
        if let Some(t) = tool_at {
            live.doing = above[t].trim().trim_end_matches('…').chars().take(80).collect();
        }
        return live;
    };
    if let Some(t) = tool_at.filter(|t| *t > at) {
        live.doing = above[t].trim().trim_end_matches('…').chars().take(80).collect();
        return live;
    }
    let first = above[at].trim_start().trim_start_matches(['⏺', '●']).trim();
    // a call claude names in words (its ⏺ blinks while it runs): its ⎿ result right under it, as text never has
    let under = above[at + 1..].iter().map(|l| l.trim_start()).find(|t| !t.is_empty());
    if under.is_some_and(|t| t.starts_with('⎿')) && !call(first) {
        live.doing = first.trim_end_matches('…').chars().take(80).collect();
        return live;
    }
    if call(first) {
        let name = &first[..first.find('(').unwrap_or(first.len())];
        let arg = first[name.len()..].trim_start_matches('(').trim_end_matches(')').trim_end_matches('…');
        live.doing = format!("{name} {arg}").trim().chars().take(80).collect();
        return live;
    }
    // the block's text: its first line, then each line under it indented as it is, to the spinner or a gap
    let mut text = vec![first.to_string()];
    let mut gap = 0;
    for l in &above[at + 1..] {
        let t = l.trim_start();
        if folded(l) || t.starts_with('⎿') || t.contains("esc to interrupt") || t.starts_with(['✻', '✶', '✳', '✢', '·', '*', '✽']) {
            break;
        }
        if t.is_empty() {
            gap += 1;
            if gap > 1 {
                break;
            }
            text.push(String::new());
            continue;
        }
        // a line far to the right is claude's own notice (✔ Update installed · Restart to update), not its reply
        if l.len() - t.len() >= 24 {
            continue;
        }
        gap = 0;
        text.push(l.strip_prefix("  ").unwrap_or(l).trim_end().to_string());
    }
    live.writing = without_stale(text).join("\n").trim().to_string();
    live
}

/// A reply taller than its window is drawn again under what is left of its last drawing, so lines
/// come twice: from where a line seen before comes again, what was drawn before it is stale.
fn without_stale(mut text: Vec<String>) -> Vec<String> {
    let mut i = 1;
    while i < text.len() {
        // a long line twice is a drawing again, not a list saying the same short thing
        let again = (text[i].trim().chars().count() >= 20).then(|| text[..i].iter().position(|l| *l == text[i])).flatten();
        match again {
            Some(j) => {
                text.drain(j..i);
                i = j + 1;
            }
            None => i += 1,
        }
    }
    text
}

/// agy's screen at work: a braille spinner before what it does (⣻  Running command...),
/// and esc to cancel under its prompt.
fn agy_doing(screen: &str) -> Option<String> {
    let l = screen.lines().rev().find(|l| l.trim_start().starts_with(|c: char| ('\u{2801}'..='\u{28ff}').contains(&c)))?;
    let words = l.trim_start().trim_start_matches(|c: char| ('\u{2800}'..='\u{28ff}').contains(&c)).trim();
    Some(words.trim_end_matches('.').trim_end_matches('…').to_string())
}

/// The reply agy is writing, as its screen draws it: the lines after what was
/// said to it (> …), two spaces in, up to its spinner; its tool calls (● Ran …)
/// and what they gave back (further in) are not the reply.
fn agy_writing(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().collect();
    let braille = |l: &str| l.trim_start().starts_with(|c: char| ('\u{2801}'..='\u{28ff}').contains(&c));
    let Some(spin) = lines.iter().rposition(|l| braille(l)) else { return String::new() };
    let Some(said) = lines[..spin].iter().rposition(|l| l.starts_with("> ") && l.len() > 2) else { return String::new() };
    let mut text: Vec<&str> = Vec::new();
    let mut in_tool = false;
    for l in &lines[said + 1..spin] {
        if l.trim_start().starts_with('●') {
            in_tool = true;
            continue;
        }
        if l.trim().is_empty() {
            in_tool = false;
            text.push("");
            continue;
        }
        // its answer is two in; a list in it, or a line of an item carried on, further in (kept, so a
        // nested list is not lost)
        if in_tool || !l.starts_with("  ") {
            continue;
        }
        text.push(&l[2..]);
    }
    // the blank lines between its paragraphs, one each
    text.dedup_by(|a, b| a.trim().is_empty() && b.trim().is_empty());
    text.join("\n").trim().to_string()
}

/// The reply opencode is writing, as its full interface draws it while it
/// works (esc interrupt under its prompt): the lines five spaces in under
/// what was said to it (┃  …), its spinner and its footer (Build · …) left out.
fn opencode_writing(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().collect();
    if !lines.iter().any(|l| opencode_foot(l)) {
        return String::new();
    }
    let footer = |t: &str| t.starts_with("Build ·") || t.starts_with("Plan ·");
    let braille = |t: &str| t.starts_with(|c: char| ('\u{2800}'..='\u{28ff}').contains(&c));
    let from = lines.iter().rposition(|l| l.starts_with("  ┃  ") && !l[5..].trim().is_empty() && !footer(l[5..].trim())).map_or(0, |i| i + 1);
    let text: Vec<&str> = lines[from..]
        .iter()
        .filter(|l| l.starts_with("     ") || l.trim().is_empty())
        .map(|l| l.get(5..).unwrap_or("").trim_end())
        // its sidebar (MCP servers, far right on a line of its own) and its hints are not the answer
        .filter(|t| t.len() - t.trim_start().len() < 30 && !t.trim_start().starts_with("Press ctrl+"))
        .filter(|t| !braille(t.trim_start()) && !footer(t.trim_start()) && !t.trim_start().starts_with('┃'))
        .collect();
    text.join("\n").trim().to_string()
}

/// The screen of an agent, read as that agent draws it.
pub fn read(agent: &str, screen: &str) -> Live {
    match agent {
        "claude" => claude(screen),
        "agy" => Live { writing: agy_writing(screen), doing: agy_doing(screen).unwrap_or_default(), ..Default::default() },
        // it names no command while one runs, only that work can go to the background
        "opencode" => Live {
            writing: opencode_writing(screen),
            doing: if working("opencode", screen) && screen.contains("Press ctrl+b to move running work") { "Running a command".into() } else { String::new() },
            ..Default::default()
        },
        // grok's spinner line says what it does (⠧ Thinking… 0.2s), as agy's does
        // and what else it says there is the call it runs (⠹ Sleep 20s then echo done2… 1.6s)
        "grok" => Live { doing: agy_doing(screen).map(|d| grok_doing(d.split('…').next().unwrap_or("").trim())).unwrap_or_default(), ..Default::default() },
        _ => Live::default(),
    }
}

fn grok_doing(d: &str) -> String {
    if d.is_empty() || ["Thinking", "Working", "Responding", "Generating", "Waiting"].iter().any(|w| d.starts_with(w)) || TOOL_VERBS.iter().any(|v| d.starts_with(v)) {
        d.to_string()
    } else {
        format!("Running {d}")
    }
}

/// An agent's modes, in the order shift+tab steps them on its own screen,
/// each with what it lets the agent do. pi has none: its thinking level instead.
pub fn modes(agent: &str) -> &'static [(&'static str, &'static str)] {
    match agent {
        "claude" => &[
            ("auto", "edits and safe commands go ahead"),
            ("manual", "asks before each change and command"),
            ("accept edits", "edits go ahead, commands ask"),
            ("plan", "reads and plans, changes nothing"),
        ],
        "agy" => &[
            ("auto", "edits and safe commands go ahead"),
            ("plan", "reads and plans, changes nothing"),
            ("ask", "asks before it acts"),
            ("accept edits", "edits go ahead, commands ask"),
        ],
        "opencode" => &[("build", "makes changes"), ("plan", "reads and plans, changes nothing")],
        "grok" => &[
            ("auto-review", "it reviews what it would do, and asks of the risky"),
            ("always-approve", "everything goes ahead"),
            ("default", "grok decides by its own settings what it asks"),
            ("plan", "reads and plans, changes nothing"),
            ("ask", "answers, changes nothing"),
        ],
        "pi" => &[("low", "thinks briefly"), ("medium", "thinks a while"), ("high", "thinks hard"), ("xhigh", "thinks hardest"), ("plan", "asks for a plan with your next message")],
        "codex" => &[("plan", "reads and plans, changes nothing")],
        _ => &[],
    }
}

/// Whether an agent in this mode does things before it asks. (claude's "bypass permissions" and "don't ask" are none of `modes`.)
pub fn free(mode: &str) -> bool { matches!(mode, "auto" | "accept edits" | "build" | "auto-review" | "always-approve" | "bypass permissions" | "don't ask") }

/// The mode an agent's screen says it is in: claude's under its prompt (⏸ plan
/// mode on), agy's before its model at the bottom right (plan · Gemini 4 Neon ·
/// low, nothing there when it asks), opencode's before its model (Build · …),
/// pi's thinking level after its model (gemini-4-neon • xhigh).
pub fn mode(agent: &str, screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().filter(|l| !l.trim().is_empty()).collect();
    let found = match agent {
        "claude" => lines.iter().rev().take(4).find_map(|l| {
            [("auto mode on", "auto"), ("manual mode on", "manual"), ("accept edits on", "accept edits"), ("plan mode on", "plan")]
                .iter()
                .find(|(k, _)| l.contains(k))
                .map(|(_, m)| m.to_string())
        }),
        "agy" => {
            let right = lines.last()?.rsplit("   ").next()?.trim();
            match right.split(" · ").collect::<Vec<_>>().as_slice() {
                [m, _, _] => Some(m.replace('-', " ")),
                [_, _] => Some("ask".to_string()),
                _ => None,
            }
        }
        "opencode" => lines.iter().rev().find_map(|l| {
            let t = l.trim_start_matches([' ', '┃']);
            if t.starts_with("Build · ") {
                Some("build".to_string())
            } else if t.starts_with("Plan · ") {
                Some("plan".to_string())
            } else {
                None
            }
        }),
        // grok's, after its model in its prompt's bottom edge (Grok 4.7 (high) · plan ─╯), none there by default
        "grok" => lines.iter().rev().take(5).find(|l| l.trim_end().ends_with("─╯")).map(|l| {
            let edge = l.trim_end().trim_end_matches("─╯").trim_end();
            let said = edge.rsplit("─ ").next().unwrap_or("");
            said.split_once(" · ").map_or("default".to_string(), |(_, m)| m.trim().to_string())
        }),
        "pi" => lines.iter().rev().take(4).find_map(|l| l.rsplit_once(" • ").map(|(_, lv)| lv.trim().to_string())),
        _ => None,
    };
    found.filter(|m| modes(agent).iter().any(|(n, _)| n == m))
}

/// Whether an agent's screen is asking you to sign in: grok's and claude's sign-in screens,
/// and what each says when a sign-in ran out.
pub fn sign_in(screen: &str) -> bool {
    let tail: Vec<&str> = screen.lines().rev().filter(|l| !l.trim().is_empty()).take(14).collect();
    tail.iter().any(|l| {
        let l = l.to_lowercase();
        let status = l.trim_start_matches(|c: char| !c.is_alphanumeric());
        if l.trim_start().starts_with(['❯', '›', '>']) { return false; }
        status.starts_with("sign in with your") || status.starts_with("waiting for approval") || l.contains("please run /login") || l.contains("sign-in expired. run /connect")
            || status.starts_with("not authenticated") || status.starts_with("you are not authenticated")
            || l.contains(": not authenticated") || status.starts_with("select login method")
    })
}

/// opencode at work says how to interrupt it, and after a first Escape that it takes another.
fn opencode_foot(line: &str) -> bool { line.contains("esc interrupt") || line.contains("esc again to interrupt") }

/// Whether the agent's own screen says it is at work, for an agent whose
/// pane says nothing else (no hook, no spinner in its title).
pub fn working(agent: &str, screen: &str) -> bool {
    match agent {
        "agy" => agy_doing(screen).is_some() || screen.lines().rev().take(4).any(|l| l.trim_start().starts_with("esc to cancel")),
        // grok says how to cancel under its prompt only while it works
        "grok" => screen.lines().rev().filter(|l| !l.trim().is_empty()).take(3).any(|l| l.contains("Ctrl+c:cancel")),
        // opencode's footer says how to interrupt it only while it works
        "opencode" => screen.lines().rev().filter(|l| !l.trim().is_empty()).take(2).any(opencode_foot),
        // claude's spinner over its prompt, a glyph and a word still going (· Smooshing… (4s · ↓ 186 tokens));
        // done, it says for how long (✻ Churned for 1s), no …
        // (counted from its last line: a pane it has not filled yet is empty below)
        "claude" => screen.trim_end().lines().rev().take(12).any(|l| l.trim_start().starts_with(['✻', '✶', '✳', '✢', '·', '*', '✽']) && l.contains('…') && l.contains('(')),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "────────────────────────────────────────";

    #[test]
    fn an_expired_sign_in_is_a_sign_in() {
        assert!(sign_in("  ┃  Error: sign-in expired. Run /connect\n"));
    }

    #[test]
    fn a_stopped_call_runs_no_more_under_a_notice() {
        for call in ["⏺ Bash(sleep 100)", "  Running 1 shell command…"] {
            let screen = format!("❯ count the pears\n\n{call}\n  ⎿  Interrupted · What should Claude do instead?\n\n                                        new task? /clear to save 90k tokens\n{RULE}\n❯ \n{RULE}\n  ? for shortcuts\n");
            assert!(!working("claude", &screen) && claude(&screen).doing.is_empty(), "{screen}");
            let again = screen.replace("new task? /clear to save 90k tokens", "✻ Working… (2s · esc to interrupt)");
            assert!(working("claude", &again) && !claude(&again).doing.is_empty(), "{again}");
        }
    }

    #[test]
    fn a_reply_drawn_again_and_a_notice_are_not_the_reply() {
        let screen = "\u{276f} list what you can do\n\n\u{23fa} Here is what I can do.\n\n  Code and repo work\n  \u{2022} Read, search and edit files in the repo.\n  \u{2022} Commit tested changes locally, never pushed.\n  \u{2022} Review diffs for bugs (/code-review,\n  \u{2022} Read, search and edit files in the repo.\n  \u{2022} Commit tested changes locally, never pushed.\n  \u{2022} Review diffs for bugs (/code-review, /simplify).\n                                                     \u{2714} Update installed \u{b7} Restart to update\n\n\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\n\u{276f} \n\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\n";
        assert_eq!(
            claude(screen).writing,
            "Here is what I can do.\n\nCode and repo work\n\u{2022} Read, search and edit files in the repo.\n\u{2022} Commit tested changes locally, never pushed.\n\u{2022} Review diffs for bugs (/code-review, /simplify)."
        );
    }

    #[test]
    fn claudes_cost_and_controls_are_not_a_reply() {
        let footer = "● full  $0.28  last $0.28  8s      Review  Audit  Board  Details [-]";
        let waiting = format!("❯ run it\n  Ran 2 shell commands\n✽ Coalescing… (1s · ↓ 45 tokens)\n{footer}\n\n{RULE}\n❯ \n{RULE}");
        let live = claude(&waiting);
        assert!(live.writing.is_empty(), "{live:?}");
        assert_eq!(live.doing, "Ran 2 shell commands");

        for bar in [
            footer,
            "● off  $0.33  last $0.03  11s      Review  Audit  Board  Details [-]",
            "● full  $0.  last   1    Review  Audit  Board  Details [-]\n        38   $0.03  4\n                    s",
            "● full          Review  Audit  Board [-]t",
            "● full          Revie[-]A",
        ] {
            let screen = format!("❯ cost?\n⏺ It cost $0.28.\n  Review the audit.\n✻ Brewed for 3s\n{bar}\n\n{RULE}\n❯ \n{RULE}");
            assert_eq!(claude(&screen).writing, "It cost $0.28.\nReview the audit.");
        }
        let reply = format!("❯ cost?\n● full  $0.28  last $0.28  8s\n{RULE}\n❯ \n{RULE}");
        assert_eq!(claude(&reply).writing, "full  $0.28  last $0.28  8s");
    }

    #[test]
    fn a_reply_being_written_and_a_tool_at_work() {
        let writing = format!("> fix it\n\n⏺ I looked at the retry loop. It sleeps\n  before the first try, so\n\n✻ Whirring… (12s · esc to interrupt)\n\n{RULE}\n> \n{RULE}\n  -- INSERT --\n");
        let l = claude(&writing);
        assert_eq!(l.writing, "I looked at the retry loop. It sleeps\nbefore the first try, so");
        assert_eq!(l.doing, "Whirring");
        // claude on Linux marks a reply with ●
        let linux = format!("❯ say ok\n● ok\n✻ Churned for 1s · done 1:32 AM\n{RULE}\n❯ \n{RULE}\n  -- INSERT --\n");
        assert_eq!(claude(&linux).writing, "ok");
        // at work by its spinner alone (it says no "esc to interrupt" now); done, it is not
        let thinking = format!("❯ write a story\n· Smooshing… (4s · ↓ 186 tokens · thinking with medium effort)\n{RULE}\n❯ \n{RULE}\n");
        assert_eq!(claude(&format!("❯ go\n✻ Synthesizing… (3m 48s · ↓ 16.0k tokens · thinking some more)\n{RULE}\n❯ \n{RULE}\n")).detail, "↓ 16.0k tokens · thinking some more");
        assert_eq!(claude(&format!("❯ go\n✻ Whirring… (12s · esc to interrupt)\n{RULE}\n❯ \n{RULE}\n")).detail, "");
        assert!(working("claude", &thinking) && working("claude", &writing) && !working("claude", &linux));
        let tool = format!("⏺ Done.\n\n⏺ Bash(cargo test)\n  ⎿  Running…\n\n✶ Testing… (3s)\n\n{RULE}\n> \n{RULE}\n");
        let l = claude(&tool);
        assert_eq!((l.writing.as_str(), l.doing.as_str()), ("", "Bash cargo test"));
        // its ⏺ blinked off: the same call, not the text block before it read again
        let on = format!("❯ go\n⏺ The only thing left is an import.\n  Fixing that:\n\n⏺ Checking layer 1 · 1m 8s\n  ⎿  $ cd /tmp && sed -i x\n\n✻ Fermenting… (1m 40s)\n\n{RULE}\n❯ \n{RULE}\n");
        let off = on.replace("⏺ Checking", "  Checking");
        assert_eq!(claude(&off), claude(&on));
        assert_eq!(claude(&off).doing, "Checking layer 1 · 1m 8s");
        assert!(claude(&off).writing.is_empty());
        let words = "❯ run it\n⏺ Sleeping 15 seconds then echo done2\n  ⎿  $ sleep 15 && echo done2\n✽ Newspapering… (3s)\n".to_string() + &"─".repeat(30) + "\n❯ \n" + &"─".repeat(30) + "\n";
        let l = claude(&words);
        assert_eq!((l.writing.as_str(), l.doing.as_str()), ("", "Sleeping 15 seconds then echo done2"));
        assert_eq!(claude("no rules here"), Live::default());
        // a folded tool line after the last thing you said: doing it, writing nothing; an older reply is not read
        let folded = format!("⏺ An older reply.\n❯ add a test\n  Running cat internal/check/retry.go…\n\n✻ Jitterbugging… (esc to interrupt)\n\n{RULE}\n❯ \n{RULE}\n");
        let l = claude(&folded);
        assert_eq!((l.writing.as_str(), l.doing.as_str()), ("", "Running cat internal/check/retry.go"));
    }

    #[test]
    fn reads_each_agents_mode() {
        assert_eq!(mode("claude", "❯ \n────\n  -- INSERT -- ⏸ plan mode on (shift+tab to cycle) · ← 4 agents\n").as_deref(), Some("plan"));
        assert_eq!(mode("claude", "❯ \n────\n  -- INSERT -- ⏵⏵ accept edits on (shift+tab to cycle)\n").as_deref(), Some("accept edits"));
        assert_eq!(mode("agy", "────\n? for shortcuts                         accept-edits · Gemini 4 Neon · low\n").as_deref(), Some("accept edits"));
        assert_eq!(mode("agy", "────\n? for shortcuts                                Gemini 4 Neon · low\n").as_deref(), Some("ask"));
        assert_eq!(mode("opencode", "   ┃  Plan · kimi-k3.1-pro opencode-go\n   ╹▀▀▀▀\n").as_deref(), Some("plan"));
        assert_eq!(mode("pi", "0.0%/1.0M (auto)              (radius) gemini-4-neon • xhigh\n○ ponytail\n").as_deref(), Some("xhigh"));
        assert_eq!(mode("claude", "nothing here\n"), None);
        assert_eq!(mode("grok", "  │ ❯   │\n  ╰──────────────── Grok 4.7 (high) · auto-review ─╯\n     [unified]\n").as_deref(), Some("auto-review"));
        assert_eq!(mode("grok", "  │ ❯   │\n  ╰──────────────────────── Grok 4.7 (high) ─╯\n  Shift+Tab:mode\n").as_deref(), Some("default"));
    }

    #[test]
    fn agys_reply_as_it_is_written() {
        let screen = format!("  2. A fox.\n> write twelve lines\n● Ran (ls) (ctrl+o to expand)\n    total 8\n\n  1. A cheetah runs\n  fast across the savanna.\n  2. Emperor pe\n⡿  Generating...\n└ Tip: Use /voice\n{RULE}\n>\n{RULE}\nesc to cancel        auto · Gemini 4 Neon · low\n");
        assert_eq!(read("agy", &screen).writing, "1. A cheetah runs\nfast across the savanna.\n2. Emperor pe");
        // at rest (no spinner): nothing being written
        assert_eq!(read("agy", "> hi\n  Hello.\n────\n>\n? for shortcuts\n").writing, "");
    }

    #[test]
    fn opencodes_reply_as_it_is_written() {
        let work = " ⠹ Eight bird sentences          +\n  ┃\n  ┃  write eight lines about birds\n  ┃\n\n     1. The peregrine falcon dives.\n     2. Ravens mimic\n     ⠦ Thinking…\n  ┃\n  ┃  Build · Kimi K3.1 Pro OpenCode Go · max\n  ╹▀▀▀▀\n   ⬝⬝⬝⬝ esc interrupt\n";
        assert_eq!(read("opencode", work).writing, "1. The peregrine falcon dives.\n2. Ravens mimic");
        let thinking = " ⠹ Eight\n  ┃  write eight lines\n\n     ⠦ Thinking…\n  ┃\n  ┃  Build · Kimi\n   ⬝⬝⬝⬝ esc interrupt\n";
        assert_eq!(read("opencode", thinking).writing, "");
        let rest = "  ┃  write eight lines\n     1. A robin.\n     Build · Kimi K3.1 Pro · 7.5s\n  ┃\n  /tmp/r:main\n";
        assert_eq!(read("opencode", rest).writing, "");
        assert_eq!(read("grok", "     ◆ Running sleep\n   ⠹ Sleep 20s then echo done2… 1.6s\n").doing, "Running Sleep 20s then echo done2");
        assert_eq!(read("grok", "   ⠧ Thinking… 0.2s\n").doing, "Thinking");
        let side = format!("  ┃  run it\n{}• pencil                        Error\n     Press ctrl+b to move running work to the background\n  ┃\n  ┃  Build · DeepSeek V4.1 Flash OpenCode Go\n", " ".repeat(160));
        assert_eq!(read("opencode", &side).writing, "");
        // at work, a command running; at rest, not
        let running = "  ┃  run it\n     ⠹ 1 thought\n     Press ctrl+b to move running work to the background\n  ┃\n  ┃  Build · DeepSeek\n  ╹▀▀▀▀\n   ⬝⬝■■ esc interrupt                ctrl+p commands\n";
        assert!(working("opencode", running) && working("opencode", &running.replace("esc interrupt", "esc again to interrupt")));
        assert_eq!(read("opencode", running).doing, "Running a command");
        assert!(!working("opencode", rest) && !working("opencode", "  ┃  Build · DeepSeek\n  ╹▀▀▀▀\n  /tmp/r:main\n"));
    }

    #[test]
    fn a_sign_in_screen_is_known() {
        assert!(sign_in("   Sign in with your Cursor account in the browser\n      Waiting for approval\n  Back Esc | Quit Ctrl+q\n"));
        assert!(sign_in("⏺ Login reached its time limit · Please run /login\n❯ \n"));
        assert!(!sign_in("⏺ Done.\n❯ \n  ? for shortcuts\n"));
        assert!(sign_in("Not authenticated. Sign in to continue."));
        assert!(!sign_in("Why does it say not authenticated?\n────────\n❯ \n────────"));
        assert!(!sign_in("❯ Why does it say not authenticated?\n⏺ Done.\n❯ "));
    }

    #[test]
    fn agy_at_work_and_at_rest() {
        let work = format!("> run ls\n⣻  Running command...\n└ Tip: View artifacts with /artifact.\n{RULE}\n>\n{RULE}\nesc to cancel        auto · Gemini 4 Neon · low\n");
        assert!(working("agy", &work));
        assert_eq!(read("agy", &work).doing, "Running command");
        let rest = format!("> run ls\nHere it is.\n{RULE}\n>\n{RULE}\n? for shortcuts        auto · Gemini 4 Neon · low\n");
        assert!(!working("agy", &rest));
        assert!(!working("claude", &work));
        let grok = "  ┃  The user just\n   ⠧ Thinking… 0.2s                 2.0s [stop]\n  ╭────╮\n  │ ❯  │\n  ╰── Grok 4.7 (high) ─╯\n  Shift+Tab:mode  │  Ctrl+c:cancel  │  Ctrl+x:shortcuts\n";
        assert!(working("grok", grok));
        assert_eq!(read("grok", grok).doing, "Thinking");
        assert!(!working("grok", "  ╰── Grok 4.7 (high) ─╯\n  Shift+Tab:mode  │  Ctrl+x:shortcuts\n"));
    }

    #[test]
    fn agys_answer_keeps_its_nested_list_and_one_blank_line() {
        let screen = "> explore the language\n● Ran 2 commands (head src/*.rs)\n    src/main.rs\n\n  Primary language: Rust.\n\n\n  Dependencies, only three:\n    • ratatui for drawing\n    • serde for JSON\n⡿  Generating...\n────\n>\n────\nesc to cancel\n";
        assert_eq!(agy_writing(screen), "Primary language: Rust.\n\nDependencies, only three:\n  • ratatui for drawing\n  • serde for JSON");
    }
}
