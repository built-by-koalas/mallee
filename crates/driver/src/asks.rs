//! What an agent's screen asks, read off the screen as mallee did (its asks.go,
//! ported): a run of options with the agent's cursor on one, numbered
//! ("❯ 1. Yes") or not ("❯ Yes, I trust this folder" over "Enter to confirm"),
//! and the question above them. And answering one: a number where the
//! options are numbered, else the cursor moved there and Enter.
//!
//! Nothing here knows where the screen is: what runs the agent reads it (`read`) and presses the
//! keys said (`keys`, by tmux's names), as mallee-mux does.

use crate::Asks;

/// Lines that are a box's edges or claude's bar, not words.
const FRAME: &[char] = &[' ', '\t', '│', '┃', '|', '─', '╭', '╮', '╰', '╯', '▔', '▁'];

/// A line the agent's cursor is on, drawn with no number.
fn listed(line: &str) -> Option<(usize, String)> {
    let t = line.trim_start_matches([' ', '│', '|']);
    for mark in ['❯', '›', '>', '▶'] {
        if let Some(rest) = t.strip_prefix(mark) {
            let rest = rest.trim_start();
            let column = line.chars().count() - rest.chars().count();
            let text = rest.trim_end_matches(FRAME).to_string();
            return (!text.is_empty()).then_some((column, text));
        }
    }
    None
}

/// A numbered option: whether the cursor is on it, its number, its words. grok draws its
/// own as radio buttons, "┃  1 (○) Switch to Grok 4.7  Then send your prompt again": the
/// filled one is the cursor's.
fn numbered(line: &str) -> Option<(bool, usize, String)> {
    let t = line.trim_start_matches([' ', '\t', '│', '┃', '|']);
    let (cursor, t) = match t.chars().next() {
        Some(c @ ('❯' | '›' | '>' | '▶')) => (true, t[c.len_utf8()..].trim_start()),
        _ => (false, t),
    };
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    let rest = &t[digits.len()..];
    if let Some((on, text)) = [("(●)", true), ("(○)", false)].iter().find_map(|(mark, on)| rest.trim_start().strip_prefix(mark).map(|r| (*on, r))) {
        let text = text.trim().trim_end_matches(FRAME).to_string();
        let n: usize = digits.parse().ok()?;
        return (!text.is_empty()).then_some((cursor || on, n, text));
    }
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
    if digits.is_empty() || !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let text = rest.trim().trim_end_matches(FRAME).to_string();
    Some((cursor, digits.parse().ok()?, text))
}

fn hint(line: &str) -> bool {
    let l = line.to_lowercase();
    l.contains("enter to") || l.contains("esc to") || l.contains("enter confirm") || l.contains("↑/↓ navigate") || l.contains("type your answer here") || l.contains("enter submit") || l.contains("enter continue") || l.contains("enter select")
}

fn drawn(line: &str) -> bool {
    !line.trim_matches(FRAME).is_empty()
}

/// Lines of a box without its edges and rules, as wide as the window, all else as it stands: a space or a | makes
/// another command, and so does how far a line is set in, but for the margin all of them have. An empty line inside
/// stays, for it can be the command's own, but not one under a `title`, which is how a box is laid out.
fn unframed<'a>(title: bool, lines: impl IntoIterator<Item = &'a str>) -> String {
    let edge = |c: char| c == '╌' || c != '|' && FRAME.contains(&c);
    let set_in = |l: &str| l.len() - l.trim_start_matches(' ').len();
    // nothing between the sides of the box; a rule across it is no line at all
    let empty = |l: &str| l.chars().all(|c| c.is_whitespace() || matches!(c, '│' | '┃'));
    let mut kept: Vec<&str> = lines.into_iter().filter(|l| empty(l) || !l.trim_end_matches(edge).is_empty()).map(|l| {
        let l = l.trim_end_matches(edge);
        let lead = &l[..l.len() - l.trim_start_matches(edge).len()];
        &l[lead.char_indices().rfind(|(_, c)| !c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8())..]
    }).skip_while(|l| l.is_empty()).collect();
    kept.truncate(kept.iter().rposition(|l| !l.is_empty()).map_or(0, |i| i + 1));
    if title && kept.len() > 1 {
        let under = kept[1..].iter().take_while(|l| l.is_empty()).count();
        kept.drain(1..1 + under);
    }
    let margin = kept.iter().filter(|l| !l.is_empty()).map(|&l| set_in(l)).min().unwrap_or(0);
    kept.iter().enumerate().map(|(i, l)| if i == 0 { l.trim_start() } else { l.get(margin..).unwrap_or("") }).collect::<Vec<_>>().join("\n")
}

/// `text` with what a screen hides or draws elsewhere spelled out: a control character, one with no width, one that
/// turns the direction of what follows. Whoever approves it sees that it is there.
pub fn visible(text: &str) -> String {
    let hides = |c: char| c.is_control() && !matches!(c, '\n' | '\t')
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0e}'
            // (fe0f stands in an emoji)
            | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}');
    text.chars().fold(String::with_capacity(text.len()), |mut out, c| {
        if hides(c) { out.extend(c.escape_unicode()) } else { out.push(c) }
        out
    })
}

/// What the box above its options says, from the edge it is drawn under or codex's or agy's own heading, else nothing:
/// above that is the conversation, where a timer can run on while the same question stands. An edge starts at the
/// window's own: a line like it further in is the command's.
fn body(agent: &str, above: &[&str], options: &[String]) -> String {
    let theirs = matches!(agent, "codex" | "agy") || !known(agent) && codex_or_agy(options);
    let edge = above.iter().rposition(|l| l.starts_with("────") || l.starts_with("▔▔▔▔"));
    let panel = &above[edge.map_or(0, |i| i + 1)..];
    // the first of them: a command can hold the same words, and what is said before it is only more to compare
    // only in their own boxes: in claude's such a line is the command's, and all above it would be lost
    let heading = panel.iter().position(|l| theirs && HEADINGS.iter().any(|h| l.trim_matches(FRAME).starts_with(h)));
    match (heading, edge) {
        (Some(i), _) => unframed(true, panel[i..].iter().copied()),
        (None, Some(_)) => unframed(true, panel.iter().copied()),
        (None, None) => String::new(),
    }
}

fn codex_or_agy(options: &[String]) -> bool {
    options.iter().any(|o| ["Yes, proceed", "Yes, run command", "Yes, grant these permissions", "Yes, just this once",
        "No, and tell Codex", "No, continue without permissions", "No, continue without running it"].iter().any(|w| o.starts_with(w)))
}

/// Whether an approval of `agent` can be worded as codex's and agy's are: the others word theirs in their own way, so
/// there it is a question about the task in the same words. An agent not known here may be either.
fn words_as_codex(agent: &str) -> bool { matches!(agent, "codex" | "agy") || !known(agent) }

/// Whether it is leave for a command or an edit, by its choices and what its box says anywhere: the question can wrap.
/// One of claude's own questions has a choice to type in; its plan and codex's question with a note are none either.
pub fn approval(agent: &str, a: &Asks) -> bool { asks_leave(agent, a, &format!("{} {}", a.text, a.drawn)) }

fn asks_leave(agent: &str, a: &Asks, said: &str) -> bool {
    let question = a.own == "Tab" || a.options.iter().any(|o| ["Type something", "Chat about this", "Yes, manually approve edits"].iter().any(|w| o.starts_with(w)));
    let claude = agent == "claude" || !known(agent);
    // codex's leave for a tool, on a question card of its own as well, or with no numbers. By its first choice alone:
    // in a low window the list on the card scrolls, and the last ones are off it
    let tool = agent == "codex" && a.options.first().is_some_and(|o| o == "Allow" || o.starts_with("Allow  "));
    tool || a.numbered && !question && (agent == "agy" && a.options.first().is_some_and(|o| o.starts_with("Yes, allow") || o.starts_with("Allow once"))
        // its approval of a tool ("Allow   Run the tool and continue"): under a title of the tool's own, so `unread`
        || agent == "codex" && a.options.first().is_some_and(|o| o.starts_with("Allow"))
        || words_as_codex(agent) && (codex_or_agy(&a.options) || HEADINGS.iter().any(|h| a.drawn.starts_with(h)))
        || claude && a.options.first().is_some_and(|o| o.starts_with("Yes"))
            && said.split_whitespace().collect::<String>().contains("Doyouwantto"))
}

/// Whether it is an agent whose way to draw a question is known here.
fn known(agent: &str) -> bool { ["claude", "codex", "agy", "grok", "opencode", "pi"].contains(&agent) }

const HEADINGS: [&str; 3] = ["Would you like to ", "Requesting permission for:", "Do you want to approve "];

/// Whether codex's approvals are answered from here. Not until that was tried with the real codex: until then each is
/// answered in its own terminal. What answers them stays, and is tested with this set in a debug build.
const CODEX_APPROVALS: bool = false;

fn codex_approvals() -> bool { CODEX_APPROVALS || cfg!(debug_assertions) && std::env::var_os("MALLEE_TEST_CODEX_APPROVALS").is_some() }

/// An approval answered in the agent's own terminal only: `cut`, one of codex's, or opencode's with an "Always allow" that
/// Enter could take (see `answer`): only its no can be given from here.
pub fn unread(agent: &str, a: &Asks) -> bool {
    cut(agent, a) || agent == "codex" && approval(agent, a) && !codex_approvals()
        || agent == "opencode" && a.across && a.options.iter().any(|o| o == "Always allow")
}

/// Choices are numbered past what one key says: of "10", opencode takes the 1 at once.
pub const PAST_NINE: &str = "Choose this option in Terminal. Nothing was answered.";

/// An approval whose command or edit is not all on the screen: the top of its box has scrolled off, or the agent cut
/// its command short. Nobody can say which one it is.
// ponytail: a command with a … of its own counts as cut; it is answered in Terminal. codex draws no edge: with its
// heading scrolled off, a line of the command in the same words is taken for it. Only its transcript could tell.
pub fn cut(agent: &str, a: &Asks) -> bool {
    if a.drawn.is_empty() && a.text == GROK_UNREAD { return true; }
    if approval(agent, a) && (agent == "codex" || words_as_codex(agent) && codex_or_agy(&a.options)) && !HEADINGS.iter().any(|h| a.drawn.starts_with(h)) { return true; }
    // claude's: to proceed, to make this edit, to create or overwrite this file
    if a.drawn.is_empty() { return a.across || approval(agent, a); }
    let command = approval(agent, a) || ["Would you like to ", "Requesting permission for:", "Bash command", "Tool use", "›"].iter().any(|h| a.drawn.starts_with(h))
        || a.drawn.contains("△ Permission required");
    // agy marks it "⋯ (12 lines hidden)" or "↓ 12 more lines"
    command && (a.drawn.contains(['…', '⋯']) || a.drawn.lines().any(|l| l.trim_end().ends_with(" more lines")))
}

/// Whether two looks at a screen found one question.
fn still(now: &Asks, was: &Asks) -> bool { now.text == was.text && now.options == was.options && now.drawn == was.drawn }

/// opencode's question for a permission: its title, what it would do, and its
/// options side by side (Allow once   Always allow   Reject), ← → between them.
fn opencode(screen: &str) -> Option<Asks> {
    let lines: Vec<&str> = screen.lines().map(|l| l.trim_start_matches([' ', '┃']).trim_end()).collect();
    // the last row of choices, and the first heading in its box: a command can hold the words of either
    let row = lines.iter().rposition(|l| l.contains("Allow once") && l.contains("Reject"))?;
    let top = row - screen.lines().take(row).collect::<Vec<_>>().iter().rev().take_while(|l| l.trim_start().starts_with('┃')).count();
    let raw: Vec<&str> = screen.lines().collect();
    let head = lines[top..row].iter().position(|l| l.starts_with("△ Permission required")).map(|i| top + i);
    // its box taller than the screen, by its row of choices: `unread`, and never a list in its command instead
    if head.is_none() && !(raw[row].trim_start().starts_with('┃') && lines[row].starts_with("Allow once  ")) { return None; }
    // it draws no more than 15 rows of it, and doesn't say what it left out: a box that high may be cut. In a narrow
    // window its keys stand under the choices, two rows more; made as high as the window, nobody can tell
    let keys = lines[row..].iter().take(4).find(|l| l.contains("enter confirm") || l.contains("ctrl+"));
    let narrow = !lines[row].contains("enter confirm");
    // in a window too low for the box its end is off the screen, and a command's line can pass for the choices: they count
    // only with the end of the box and a line under it, which no command can draw without the bar
    let under = raw[row + 1..].iter().take_while(|l| l.trim_start().starts_with('┃')).count();
    let ends = under == (if narrow { 3 } else { 1 }) && raw.len() > row + 1 + under;
    // the changes of an edit scroll inside the box, and of a tool's call it shows the name alone
    let told = lines[head.map_or(top, |i| i + 1)..row].iter().find(|l| !l.is_empty()).is_some_and(|l| l.starts_with("→ Edit") || l.starts_with("⚙ Call tool"));
    let cut = !ends || told || head.is_some_and(|i| row - i >= if narrow { 10 } else { 12 }) || keys.is_some_and(|l| l.contains("minimize"));
    let mut what = unframed(false, raw[head.map_or(top, |i| i + 1)..row].iter().copied());
    if cut { what.push_str("\n…"); }
    let drawn = head.filter(|_| !cut).map_or_else(String::new, |i| unframed(true, raw[i..row].iter().copied()));
    let options: Vec<String> = lines[row].split("  ").map(str::trim).filter(|o| !o.is_empty()).take_while(|o| !o.contains("ctrl+") && !o.contains('⇆')).map(String::from).collect();
    (options.len() >= 2).then(|| Asks { text: format!("Allow {what}"), drawn, options, selected: 1, numbered: false, notes: Vec::new(), across: true, keys: Vec::new(), own: String::new(), ticked: Vec::new(), ..Default::default() })
}

/// A question whose options each end in the key that takes them, as grok asks whether a folder
/// is trusted: "Yes, proceed    y" over "No, quit    n", the question a line ending in ? above.
fn keyed(screen: &str) -> Option<Asks> {
    let lines: Vec<&str> = screen.lines().collect();
    let option = |l: &str| -> Option<(String, String)> {
        let t = l.trim();
        let (words, key) = t.rsplit_once("  ")?;
        (key.trim().chars().count() == 1 && key.trim().chars().all(|c| c.is_ascii_alphanumeric()) && words.trim().contains(' ')).then(|| (words.trim().to_string(), key.trim().to_string()))
    };
    let last = lines.iter().rposition(|l| option(l).is_some())?;
    let first = (0..=last).rev().take_while(|i| option(lines[*i]).is_some()).last()?;
    if last - first < 1 || lines[last + 1..].iter().filter(|l| drawn(l)).count() > 3 {
        return None;
    }
    let text = lines[..first].iter().rev().take(8).find(|l| l.trim().ends_with('?'))?.trim().to_string();
    let (options, keys) = (first..=last).filter_map(|i| option(lines[i])).unzip();
    Some(Asks { text, options, selected: 1, numbered: false, notes: Vec::new(), across: false, keys, own: String::new(), ticked: Vec::new(), ..Default::default() })
}

/// codex's review of hooks changed since it last ran them ("⚠ 7 hooks need review before they can
/// run", "t trust all · enter review · esc close"): until it is answered, codex takes nothing.
fn hooks_review(screen: &str) -> Option<Asks> {
    let tail: Vec<&str> = screen.lines().rev().filter(|l| drawn(l)).take(3).collect();
    if !tail.iter().any(|l| l.contains("t trust all") && l.contains("esc close")) {
        return None;
    }
    let need = screen.lines().rev().find(|l| l.contains("need review before they can run")).map_or("hooks need review before they can run", |l| l.trim().trim_start_matches('⚠').trim());
    Some(Asks {
        text: format!("codex: {need} Review individual hooks in the Codex terminal. Closing leaves untrusted hooks off."),
        options: vec!["Trust them all".into(), "Close, and leave them off".into()],
        selected: 1,
        numbered: false,
        notes: Vec::new(),
        across: false,
        keys: vec!["t".into(), "Escape".into()],
        own: String::new(),
        ticked: Vec::new(),
        ..Default::default()
    })
}

/// grok's approval of a step: radio options keyed by number, from 2 ("2 (●) Yes, proceed",
/// "3 (○) No, reject"; "2/3:select" under them), the step it would take a "›" line above. An
/// option with no key (always-approve) is not offered.
fn grok_approval(screen: &str) -> Option<Asks> {
    let lines: Vec<&str> = screen.lines().collect();
    let last = lines.iter().rposition(|l| l.contains(":select") && l.contains("Tab:next option"))?;
    let mut opts: Vec<(usize, String, bool)> = Vec::new();
    for l in lines[..last].iter().rev().take(8) {
        if let Some((on, n, text)) = numbered(l).filter(|(_, n, _)| *n > 0) {
            opts.insert(0, (n, text, on));
        }
    }
    if opts.len() < 2 {
        return None;
    }
    let at = lines[..last].iter().rposition(|l| l.trim_start_matches([' ', '┃']).starts_with('›'));
    let step = at.map_or("", |i| lines[i].trim_start_matches([' ', '┃', '›']).trim());
    // its choices left out: the filled one moves
    let choice = |l: &&str| ["(○)", "(●)"].iter().any(|m| l.contains(m)) && !l.trim_start_matches([' ', '┃']).starts_with('│');
    // the command stands behind a bar of its own, set in as it is; the words around it are not
    let drawn = unframed(true, lines[at.unwrap_or(last)..last].iter().copied().filter(|l| !choice(l)).map(|l| {
        let l = l.trim_start_matches([' ', '┃']);
        l.strip_prefix('│').map_or(l, |l| l.strip_prefix(' ').unwrap_or(l))
    }));
    let text = if step.is_empty() { GROK_UNREAD.to_string() } else {
        // what it would run stands under the step's title, and is told with it
        [format!("grok asks to: {step}").as_str()].into_iter().chain(drawn.lines().skip(1)).collect::<Vec<_>>().join("\n")
    };
    Some(Asks {
        text,
        drawn,
        selected: opts.iter().position(|o| o.2).map_or(0, |i| i as u64 + 1),
        keys: opts.iter().map(|o| o.0.to_string()).collect(),
        options: opts.into_iter().map(|o| o.1).collect(),
        numbered: false,
        notes: Vec::new(),
        across: false,
        own: String::new(),
        ticked: Vec::new(),
        ..Default::default()
    })
}

/// grok's approval with the line that names its step off the screen.
const GROK_UNREAD: &str = "grok asks to go on";

/// grok 2.0.25's question whether a folder is trusted, known by the keys it says under it: on which side of its words an
/// option has its key isn't relied on.
fn grok_trust(screen: &str) -> Option<Asks> {
    const ASKS: &str = "Do you trust the contents of this directory?";
    let tail: Vec<&str> = screen.lines().filter(|l| drawn(l)).rev().take(10).collect();
    let keys = tail.iter().position(|l| l.contains("Enter or y to trust"))?;
    // (nothing but grok's name and version under it: a screen that only quotes it has a box or a shell there)
    if keys > 2 || !tail[keys..].iter().any(|l| l.contains(ASKS)) { return None; }
    Some(Asks { text: ASKS.into(), options: vec!["Yes, proceed".into(), "No, quit".into()], keys: vec!["y".into(), "n".into()], selected: 1, ..Default::default() })
}

/// What grok's review of its plan asks.
pub const GROK_PLAN: &str = "grok asks: start this plan?";

/// grok's review of the plan it made: its keys in a bar under the plan ("a approve | s request
/// changes | … | q quit plan"), "plan approval" on its prompt's edge. While its prompt has the focus
/// (Tab:plan under it) a key is typed there as words, so all that is offered is the way back.
fn grok_plan(screen: &str) -> Option<Asks> {
    let lines: Vec<&str> = screen.lines().filter(|l| drawn(l)).collect();
    let edge = lines.iter().rposition(|l| l.trim_end().ends_with("· plan approval ─╯"))?;
    let under = lines.get(edge + 1)?;
    if lines.len() - edge > 3 { return None; }
    let (options, keys, own) = if under.contains("a:approve") {
        (vec!["Approve and build", "Quit the plan"], vec!["a", "q"], "s")
    } else if under.contains("Tab:plan") {
        (vec!["Back to the plan"], vec!["Escape"], "")
    } else {
        return None;
    };
    Some(Asks {
        text: GROK_PLAN.into(),
        options: options.into_iter().map(String::from).collect(),
        keys: keys.into_iter().map(String::from).collect(),
        own: own.into(),
        selected: 1,
        ..Default::default()
    })
}

/// A question's own keys or choices ("4. Chat about this", "Enter to select · Esc to cancel") on these lines.
fn asks_on(lines: &[&str]) -> bool {
    lines.iter().any(|l| {
        let low = l.to_lowercase();
        listed(l).is_some() || ["enter to select", "enter to submit", "enter to confirm", "enter confirm", "esc to cancel"].iter().any(|k| low.contains(k))
    })
}

/// Whether codex's box at effort "ultra" has the keys, drawn without rules too: nothing else of codex's begins with its sign.
/// What it was sent stands above with "›", its second line set in as a choice is. Not that this is codex at all: a shell's own
/// prompt can be the same sign.
pub fn ultra_box(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    lines.iter().rposition(|l| l.starts_with('»')).is_some_and(|i| !asks_on(&lines[i + 1..]))
}

/// The screen as far as it can hold a question: None when the agent's message box has the keys, for a question
/// takes the box's place. What is typed in a box, sent or not, is never a question, whatever it quotes.
/// grok alone keeps its box beside its plan review: there only the box's words are left out.
pub fn beside_box(agent: &str, screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().collect();
    match agent {
        // agy's chooser is known by its own keys, wherever its message box is
        "agy" => agy_chooses(screen).then(|| screen.into()),
        "claude" | "codex" | "pi" => {
            // the box is between two rules drawn from the screen's edge, a name in them or not; one in a draft is set in
            let rules: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].starts_with('─') && lines[i].matches('─').count() >= 20).collect();
            let boxed = rules.windows(2).rev().take(3).any(|w| !asks_on(&lines[w[1] + 1..]) && match lines[w[0] + 1..w[1]].iter().find(|l| !l.trim().is_empty()) {
                // a question's panel begins with its title, set in from the edge; pi marks its box with nothing
                Some(l) => match agent {
                    "claude" => l.starts_with(['❯', '!']),
                    "codex" => l.starts_with(['›', '!']),
                    _ => true,
                },
                None => agent == "pi",
            });
            // a draft taller than the screen: its first rule is gone, the agent's mode line still under it
            let under = rules.last().is_some_and(|&i| lines[i + 1..].iter().any(|l| ["-- INSERT --", "-- NORMAL --", "shift+tab to cycle", "? for shortcuts"].iter().any(|w| l.contains(w))));
            (!boxed && !under).then(|| screen.into())
        }
        "opencode" => {
            // "┃  Build · model" closes the box, over its foot, on two lines where it is narrow
            let boxed = lines.iter().rposition(|l| l.trim_start().starts_with("╹▀▀"))
                .is_some_and(|foot| lines[foot.saturating_sub(3)..foot].iter().any(|l| l.trim_start().strip_prefix('┃').is_some_and(|l| l.contains(" · "))));
            (!boxed || opencode(screen).is_some()).then(|| screen.into())
        }
        "grok" => {
            let edge = |l: &&str| l.trim_start().starts_with('╰') && l.trim_end().ends_with('╯');
            let Some(foot) = lines.iter().rposition(edge) else { return Some(screen.into()) };
            let top = lines[..foot].iter().rposition(|l| l.trim_start().starts_with('╭'));
            // a draft taller than the screen has only its foot, the model's name in it
            let from = match top {
                Some(top) if lines[top + 1..foot].first().is_some_and(|l| l.trim_start_matches([' ', '│']).starts_with('❯')) => top + 1,
                None if lines[foot].contains("Grok ") => 0,
                _ => return Some(screen.into()),
            };
            // its own choices are radio buttons or end in their key: "1." beside its box is a list it wrote
            let listed = |l: &str| numbered(l).is_some() && !l.contains("(○)") && !l.contains("(●)");
            Some(lines.iter().enumerate().map(|(i, l)| if i >= from && i < foot || listed(l) { "" } else { l }).collect::<Vec<_>>().join("\n"))
        }
        _ => Some(screen.into()),
    }
}

/// Whether agy's own chooser is up: its > on a choice, its keys ("↑/↓ Navigate · enter Select · esc Skip")
/// the last thing on the screen but its status. At rest and at work its message box is there instead, so a
/// numbered list in what it said, or in what it was told, is no question.
pub fn agy_chooses(screen: &str) -> bool {
    // under the keys there is at most a status, wrapped where it is narrow: never the message box
    let lines: Vec<&str> = screen.lines().filter(|l| !l.trim().is_empty()).collect();
    let Some(keys) = lines.iter().rposition(|l| l.trim_start().starts_with("↑/↓ Navigate")) else { return false };
    let choices = lines[..keys].iter().rposition(|l| l.trim_start().starts_with("────")).map_or(0, |i| i + 1);
    let under = &lines[keys + 1..];
    under.len() <= 6 && !under.iter().any(|l| l.starts_with("────") || l.trim() == ">") && lines[choices..keys].iter().any(|l| listed(l).is_some())
}

/// The question a screen ends with, when it shows one, whoever's it is.
pub fn on(screen: &str) -> Option<Asks> { by("", screen) }

/// The question on this agent's screen, read as this agent draws its own: a command, or what was said, can hold
/// another's box line for line.
pub fn by(agent: &str, screen: &str) -> Option<Asks> {
    let own = |name: &str| agent == name || !known(agent);
    if own("grok") && let Some(a) = grok_plan(screen) {
        return Some(a);
    }
    if own("codex") && let Some(a) = hooks_review(screen) {
        return Some(a);
    }
    if own("grok") && let Some(a) = grok_approval(screen) {
        return Some(a);
    }
    if own("grok") && let Some(a) = grok_trust(screen) {
        return Some(a);
    }
    if own("grok") && let Some(a) = keyed(screen) {
        return Some(a);
    }
    if own("opencode") && let Some(a) = opencode(screen) {
        return Some(a);
    }
    let lines: Vec<&str> = screen.trim_end().lines().collect();
    // the last run of options numbered from 1
    let (mut first, mut last, mut opts, mut cursor) = (0, 0, Vec::<String>::new(), 0u64);
    let mut at: Vec<usize> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let Some((on, n, text)) = numbered(l) else { continue };
        if n == 1 {
            first = i;
            opts = vec![text];
            at = vec![i];
            cursor = 0;
        } else if n == opts.len() + 1 && (agent != "codex" || at.last().is_some_and(|&p| lines[p + 1..i].iter().all(|l| !l.trim().is_empty()))) {
            opts.push(text);
            at.push(i);
        } else {
            // codex's choices are one piece: with the first scrolled off, the rest never go on from a list it wrote
            if agent == "codex" { (opts, at, cursor) = (Vec::new(), Vec::new(), 0); }
            continue;
        }
        last = i;
        if on {
            cursor = opts.len() as u64;
        }
    }
    // the field under claude's plan holds a comment of many rows: it ends at the blank row over the keys, which stand last
    // (with a rule under it, it is an old one in the conversation: claude's message box stands there)
    let field = at.last().filter(|_| agent == "claude" && cursor > 0 && lines[..first].iter().rfind(|l| drawn(l)).is_some_and(|l| l.trim() == "Would you like to proceed?"))
        .and_then(|&i| lines[i + 1..].iter().rposition(|l| l.trim().is_empty()).map(|blank| i + 1 + blank))
        .filter(|&end| lines[end..].iter().any(|l| hint(l)) && !lines[last..].iter().any(|l| l.trim().starts_with("────")));
    // under each numbered option, the words saying what it means (claude's questions draw them)
    let notes: Vec<String> = at
        .iter()
        .enumerate()
        .map(|(k, &i)| {
            let end = at.get(k + 1).copied().unwrap_or((i + 3).max(field.unwrap_or(0)).min(lines.len()));
            lines[i + 1..end].iter().filter(|l| drawn(l) && !hint(l)).map(|l| l.trim_matches(FRAME)).collect::<Vec<_>>().join(" ")
        })
        .collect();
    // options whose cursor is drawn only in colour (opencode's list, "↑↓ select  enter submit" under it): the first is
    // where the cursor starts. Not grok's radio buttons with none filled: which is marked isn't known (selected 0)
    let radio = at.first().is_some_and(|&i| lines[i].contains("(○)"));
    let hinted = |i: usize| lines[i + 1..lines.len().min(i + 12)].iter().any(|l| hint(l));
    if cursor == 0 && !radio && opts.len() >= 2 && hinted(last) {
        cursor = 1;
    }
    let mut asks = (opts.len() >= 2 && (cursor > 0 || radio)).then(|| (first, last, Asks { text: String::new(), options: opts.clone(), selected: cursor, numbered: true, notes, across: false, keys: Vec::new(), own: String::new(), ticked: Vec::new(), ..Default::default() }));
    // or the options around the last line the cursor is on, drawn with no numbers, a hint under them
    if let Some(at) = lines.iter().rposition(|l| listed(l).is_some() && numbered(l).is_none()) {
        let (column, item) = listed(lines[at]).unwrap();
        let sibling = |l: &str| {
            let t = l.trim_start_matches([' ', '\t', '│', '|']);
            let indent = l.chars().count() - t.chars().count();
            let text = t.trim_end_matches(FRAME);
            (indent == column && !text.is_empty() && !hint(text)).then(|| text.to_string())
        };
        let (mut a, mut b) = (at, at);
        while a > 0 && sibling(lines[a - 1]).is_some() {
            a -= 1;
        }
        while b + 1 < lines.len() && sibling(lines[b + 1]).is_some() {
            b += 1;
        }
        let options: Vec<String> = (a..=b).map(|i| if i == at { listed(lines[i]).unwrap().1 } else { sibling(lines[i]).unwrap() }).collect();
        // not past a prompt box's rule: agy's own prompt echoed over its busy "esc to cancel" is no menu
        let hinted = lines[b + 1..lines.len().min(b + 9)].iter().take_while(|l| !l.trim().starts_with("──")).any(|l| hint(l));
        let footer = matches!(item.as_str(), "Submit" | "Next") && opts.iter().any(|o| o.starts_with('['));
        if !footer && options.len() >= 2 && hinted && asks.as_ref().is_none_or(|(_, l, _)| b > *l) {
            asks = Some((a, b, Asks { text: String::new(), options, selected: (at - a + 1) as u64, numbered: false, notes: Vec::new(), across: false, keys: Vec::new(), own: String::new(), ticked: Vec::new(), ..Default::default() }));
        }
    }
    let (first, last, mut asks) = asks?;
    // claude's multi-select: a box before each option ("[✔] Apple", "[ ] Cherry"), Submit under them
    let boxed = |o: &str| o.strip_prefix('[').and_then(|r| r.chars().next().map(|c| (c, r))).and_then(|(c, r)| r[c.len_utf8()..].strip_prefix("] ").map(|rest| (c != ' ', rest.to_string())));
    if asks.options.iter().any(|o| boxed(o).is_some()) {
        asks.ticked = asks.options.iter().map(|o| boxed(o).is_some_and(|(on, _)| on)).collect();
        asks.options = asks.options.iter().map(|o| boxed(o).map_or_else(|| o.clone(), |(_, rest)| rest)).collect();
        for n in &mut asks.notes {
            // Submit under the last; Next, where more questions follow
            *n = n.trim_end_matches("Submit").trim_end_matches("Next").trim_end_matches([' ', '❯', '›']).to_string();
        }
    }
    // drawn last, the agent's hints and status under it: no more than a few lines
    if lines[last.max(field.unwrap_or(0)) + 1..].iter().filter(|l| drawn(l)).count() > 8 {
        return None;
    }
    let above = &lines[..first];
    // Keep the decision and its scope together, including when checking for a stale answer.
    let panel = &above[above.iter().rposition(|l| l.trim_start().starts_with("────")).map_or(0, |i| i + 1)..];
    let review = asks.options.first().is_some_and(|s| s == "Submit answers");
    // from its own edge, as in `body`: the first line there can be claude's tab bar, one further down is what was asked
    let top = above.iter().rposition(|l| l.starts_with("────") || l.starts_with("▔▔▔▔")).map_or(0, |i| i + 1);
    // no edge on the screen: above its last paragraph can be the conversation, or a plan, in the same words
    let end = above.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
    let asked = if top > 0 { top } else { above[..end].iter().rposition(|l| l.trim().is_empty()).map_or(0, |i| i + 1) };
    let leave = asks_leave(agent, &asks, &above[asked..].join("\n"));
    let bar = above.iter().enumerate().skip(top).find(|(_, l)| !l.trim().is_empty()).filter(|(_, l)| {
        let s = l.trim();
        !leave && (s.starts_with("Ask  ") && s.ends_with("Submit") || review && s.starts_with('←') && s.contains("Submit"))
    }).map(|(i, _)| i);
    // one of several asked together, or with boxes to tick, marks its answers up there as they are given
    // codex's own question about its plan has no box: a heading further up is the plan's or the conversation's
    let plan = words_as_codex(agent) && above[..end].last().is_some_and(|l| l.trim() == "Implement this plan?") && asks.options[0].starts_with("Yes, implement this plan");
    if !plan && (leave || bar.is_none() && asks.ticked.is_empty() && tabs(screen).is_empty()) { asks.drawn = body(agent, above, &asks.options); }
    asks.text = if let Some(i) = bar {
        let lines = above[i + 1..].iter().map(|s| s.trim()).filter(|s| !s.is_empty());
        lines.collect::<Vec<_>>().join(if review { "\n" } else { " " })
    } else if let Some(i) = panel.iter().rposition(|s| matches!(s.trim(),
        "Accessing workspace:" | "Folder access" | "Bash command" | "Tool use" | "Edit file" | "Create file" | "Write file")) {
        // its paragraphs kept apart as the screen shows them: by one blank line in what is all prose, else by as many as
        // there are, for a command can hold several
        let prose = matches!(panel[i].trim(), "Accessing workspace:" | "Folder access");
        let mut kept: Vec<&str> = Vec::new();
        for s in panel[i..].iter().map(|s| s.trim_end()).filter(|s| !s.trim_start().starts_with("╌╌╌")) {
            if !s.is_empty() || !prose || kept.last().is_some_and(|l| !l.is_empty()) { kept.push(s); }
        }
        kept.join("\n").trim().to_string()
    } else if HEADINGS.iter().any(|h| asks.drawn.starts_with(h)) {
        // codex's and agy's: what they ask leave for stands beside the question, and is told with it
        asks.drawn.clone()
    } else {
        question_above(above)
    };
    // claude's under a heading not known here, or with a rule or a heading in its command: all of its box is told
    let letters = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != '╌' && !FRAME.contains(c)).collect::<String>();
    if leave && !asks.drawn.is_empty() && letters(&asks.text) != letters(&asks.drawn) {
        asks.text.clone_from(&asks.drawn);
    }
    // the top of its box is off the screen: its question whole, however it wraps, says at least that it is one
    if leave && asks.drawn.is_empty() && !letters(&asks.text).contains("Doyouwantto") {
        let said = above[asked..].join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(i) = said.rfind("Do you want to") { asks.text = said[i..].to_string(); }
    }
    // under grok's options, a lettered one opens a field for your own: "z (○) Type your answer here"
    asks.own = lines[last + 1..].iter().find_map(|l| {
        let t = l.trim_start_matches([' ', '┃', '│']);
        let (key, rest) = t.split_once(' ')?;
        (key.len() == 1 && key.chars().all(|c| c.is_ascii_lowercase()) && rest.trim_start().starts_with("(○) Type your answer")).then(|| key.to_string())
    }).unwrap_or_default();
    Some(asks)
}

/// The sentence ending in ? of the nearest paragraph above the options, or that paragraph.
fn question_above(lines: &[&str]) -> String {
    let mut paragraph: Vec<String> = Vec::new();
    let mut nearest = String::new();
    let ask = |p: &[String], nearest: &mut String| -> Option<String> {
        if nearest.is_empty() {
            *nearest = p.join(" ");
        }
        // from the line the question ends on, back over lines it carries on from (a line begun in lower case)
        let end = p.iter().rposition(|l| l.contains('?'))?;
        let mut start = end;
        while start > 0 && p[start].starts_with(|c: char| c.is_lowercase()) {
            start -= 1;
        }
        let text = p[start..=end].join(" ");
        let q = text.rfind('?')?;
        let start = [". ", ": ", "! ", "? "].iter().filter_map(|s| text[..q].rfind(s).map(|i| i + s.len())).max().unwrap_or(0);
        Some(text[start..=q].trim().to_string())
    };
    for l in lines.iter().rev().take(20) {
        let t = l.trim_matches(FRAME);
        if !t.is_empty() {
            paragraph.insert(0, t.to_string());
            continue;
        }
        if paragraph.is_empty() {
            continue;
        }
        if let Some(q) = ask(&paragraph, &mut nearest) {
            return q;
        }
        paragraph.clear();
    }
    if !paragraph.is_empty()
        && let Some(q) = ask(&paragraph, &mut nearest) {
            return q;
        }
    nearest.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// claude's tab bar over several questions asked together ("←  ☒ Approach  ☐ Won't-fix  ✔ Submit  →"):
/// each question's name and whether it has its answer. Fewer than two questions: none, the card
/// needs no tabs.
/// claude's newer bar says it as "Ask  Size ✔   Shape   Submit": an answered one ticked after its name.
pub fn tabs(screen: &str) -> Vec<(String, bool)> {
    let old = screen.lines().find(|l| l.trim_start().starts_with('←') && l.trim_end().ends_with('→'));
    let new = screen.lines().map(str::trim).find(|t| t.starts_with("Ask  ") && t.ends_with("Submit"));
    let tabs: Vec<(String, bool)> = if let Some(bar) = old {
        let mut found = vec![];
        for part in bar.split(['☐', '☒']).skip(1) {
            let name = part.split("  ").next().unwrap_or("").trim().to_string();
            found.push(name);
        }
        let done: Vec<bool> = bar.chars().filter(|c| matches!(c, '☐' | '☒')).map(|c| c == '☒').collect();
        found.into_iter().zip(done).collect()
    } else if let Some(bar) = new {
        bar["Ask".len()..bar.len() - "Submit".len()]
            .split("  ")
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| match p.strip_suffix('✔') {
                Some(name) => (name.trim().to_string(), true),
                None => (p.to_string(), false),
            })
            .collect()
    } else {
        return vec![];
    };
    if tabs.len() < 2 { vec![] } else { tabs }
}

/// claude's question as its AskUserQuestion call says it, over what its screen shows: the whole
/// question (the screen gives its last sentence, cut where it wraps), each option's whole note, and
/// whether several are taken together. The screen still says which question is open, where its
/// cursor is and what is ticked; its own options (Type something, Chat about this) stay as they are.
pub fn as_asked(a: &mut Asks, questions: &[serde_json::Value]) {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown = words(&a.text);
    let label = |o: &serde_json::Value| words(o["label"].as_str().unwrap_or(""));
    // an option on the screen is the asked one's label, or begins with it: a preview drawn beside the
    // options runs on in the same lines, past the label
    let is = |shown: &str, label: &str| { let shown = words(shown); !label.is_empty() && (shown == label || shown.starts_with(&format!("{label} "))) };
    let by_options = |q: &serde_json::Value| {
        let labels: Vec<String> = q["options"].as_array().into_iter().flatten().map(label).collect();
        !labels.is_empty() && labels.len() <= a.options.len() && labels.iter().zip(&a.options).all(|(l, o)| is(o, l))
    };
    // found by its words; else, where the screen's question is muddled (a table above, a preview beside),
    // by its options
    let by_words = |q: &serde_json::Value| !shown.is_empty() && words(q["question"].as_str().unwrap_or("")).contains(&shown);
    let mut candidates: Vec<_> = questions.iter().enumerate().filter(|(_, q)| by_words(q)).collect();
    if candidates.is_empty() {
        candidates.extend(questions.iter().enumerate().filter(|(_, q)| by_options(q)));
    } else if candidates.len() > 1 && candidates.iter().any(|(_, q)| by_options(q)) {
        candidates.retain(|(_, q)| by_options(q));
    }
    // A completed tab can be revisited without changing its check mark.
    a.ambiguous_tab = a.tabs.len() > 1 && candidates.len() != 1;
    if a.ambiguous_tab { return; }
    let Some((at, q)) = candidates.first().copied() else { return };
    if at < a.tabs.len() {
        a.tab = at;
    }
    a.text = q["question"].as_str().unwrap_or("").to_string();
    a.notes.resize(a.options.len(), String::new());
    for (i, o) in q["options"].as_array().into_iter().flatten().enumerate() {
        if a.options.get(i).is_some_and(|shown| is(shown, &label(o))) {
            a.options[i] = o["label"].as_str().unwrap_or("").to_string();
            a.notes[i] = o["description"].as_str().unwrap_or("").to_string();
        }
    }
    // several taken together, its boxes not read off the screen: none ticked yet
    if q["multiSelect"].as_bool() == Some(true) && a.ticked.is_empty() {
        let n = q["options"].as_array().map_or(0, Vec::len);
        a.ticked = vec![false; n.min(a.options.len())];
    }
}

/// Answers option n: its number where the options are numbered, else the
/// cursor moved to it, seen there, and Enter.
pub fn answer(agent: &str, n: u64, read: impl Fn() -> String, keys: impl Fn(&[&str]) -> Result<(), String>) -> Result<(), String> {
    let asks = by(agent, &read()).ok_or("The agent is no longer asking")?;
    if n < 1 || n as usize > asks.options.len() {
        return Err("That option is no longer available".into());
    }
    if n > 9 && (asks.numbered || !asks.ticked.is_empty()) { return Err(PAST_NINE.into()); }
    // several taken together: its number ticks it, and no Enter (that takes the one the cursor is on)
    if !asks.ticked.is_empty() {
        return keys(&[&n.to_string()]);
    }
    if asks.numbered {
        // claude takes the number as the answer; codex moves its cursor there and waits for Enter
        keys(&[&n.to_string()])?;
        std::thread::sleep(std::time::Duration::from_millis(400));
        return match by(agent, &read()) {
            // ponytail: if grok's number neither answers nor fills its button, its choices should not be offered at all: to be
            // seen with the real grok
            Some(now) if still(&now, &asks) && asks.selected == 0 && now.selected != n => {
                Err("That choice isn't seen as marked. Finish this in Terminal.".into())
            }
            Some(now) if still(&now, &asks) && !cut(agent, &now) => keys(&["Enter"]),
            _ => Ok(()),
        };
    }
    // each option has a key of its own; one that only moves to it (of grok's approval) is taken with Enter, seen there.
    // Elsewhere Enter has a meaning of its own: at grok's trust of a folder it is a yes
    if let Some(key) = asks.keys.get(n as usize - 1) {
        keys(&[key])?;
        std::thread::sleep(std::time::Duration::from_millis(400));
        let mut now = by(agent, &read());
        // a slow one marks it later than this look
        for _ in 0..16 {
            if !now.as_ref().is_some_and(|q| still(q, &asks) && q.text.starts_with("grok asks to") && q.selected != n) { break; }
            std::thread::sleep(std::time::Duration::from_millis(100));
            now = by(agent, &read());
        }
        return match now {
            Some(now) if still(&now, &asks) && now.text.starts_with("grok asks to") => {
                if now.selected == n { keys(&["Enter"]) } else { Err("The menu moved. Check the selected option.".into()) }
            }
            _ => Ok(()),
        };
    }
    let press = |key: &str| match by(agent, &read()) {
        Some(now) if still(&now, &asks) && !cut(agent, &now) => keys(&[key]),
        _ => Err("The question changed; nothing was answered".into()),
    };
    // opencode's choices go round, and which is marked is a colour only (the mouse passing over one marks it): arrows can
    // end on any of them. Escape is its no. Enter takes the marked one, "Always allow" at once and for good, so it goes
    // only where there is none: at worst it is a no
    // ponytail: most of its boxes have one, so their yes is given in Terminal; a capture with colours could tell the mark
    if asks.across {
        return match asks.options[n as usize - 1].as_str() {
            "Reject" => {
                // its box as high as the window would only shrink: that one is `unread`
                press("Escape")?;
                std::thread::sleep(std::time::Duration::from_millis(400));
                // a sub of its own refused, it asks what to say to that first
                let now = read();
                if now.contains("Reject permission") || by(agent, &now).is_some_and(|q| still(&q, &asks)) {
                    return Err("The no isn't finished. Finish it in Terminal.".into());
                }
                Ok(())
            }
            "Allow once" if asks.options == ["Allow once", "Reject"] => press("Enter"),
            _ => Err("Answer this one in Terminal. Nothing was answered.".into()),
        };
    }
    let mut at = asks.selected;
    let mut moves = 0;
    while at != n {
        if moves > asks.options.len() {
            return Err(format!("the cursor did not come to option {n}; nothing was answered"));
        }
        press(if n < at { "Up" } else { "Down" })?;
        // a slow agent draws the step late: pressed again meanwhile, its mark would go one past the choice
        let from = at;
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(120));
            at = by(agent, &read()).map_or(at, |a| a.selected);
            if at != from { break; }
        }
        if at == from { return Err("Its mark didn't move. Finish this in Terminal.".into()); }
        moves += 1;
    }
    std::thread::sleep(std::time::Duration::from_millis(80));
    // Enter takes what is marked: only where that is the choice still
    match by(agent, &read()) {
        Some(now) if still(&now, &asks) && now.selected != n => Err("The menu moved. Check the selected option.".into()),
        _ => press("Enter"),
    }
}

/// A number toggles a checkbox without moving into its text field.
pub fn focus_write_in(n: u64, read: impl Fn() -> String, keys: impl Fn(&[&str]) -> Result<(), String>) -> Result<(), String> {
    let a = by("claude", &read()).ok_or("The agent is no longer asking")?;
    if own_key(&a, "claude") != Some(n.to_string()) || n == 0 || a.ticked.get(n as usize - 1) != Some(&true) {
        return Err("Check the write-in choice before typing".into());
    }
    if a.selected != n {
        keys(&vec![if a.selected < n { "Down" } else { "Up" }; n.abs_diff(a.selected) as usize])?;
    }
    for _ in 0..8 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if by("claude", &read()).is_some_and(|b| b.selected == n && b.text == a.text && b.options == a.options && b.ticked == a.ticked) {
            return Ok(());
        }
    }
    Err("The write-in field did not open. Check the agent’s screen.".into())
}

/// A grouped answer advances once. Its review stays open for the final decision, also where claude draws one for a single
/// question: that is another question, and nobody has seen it yet.
pub fn submit(read: impl Fn() -> String, keys: impl Fn(&[&str]) -> Result<(), String>) -> Result<(), String> {
    let mut screen = read();
    let before = by("claude", &screen).filter(|a| a.ticked.iter().any(|&t| t)).ok_or("There is no selection to submit")?;
    let grouped = !tabs(&screen).is_empty();
    for i in 0..=10 {
        if let Some(a) = by("claude", &screen) {
            if grouped && (a.text != before.text || a.options != before.options) { return Ok(()); }
            if a.options.first().is_some_and(|o| o == "Submit answers") {
                return Ok(());
            }
            if a.text != before.text || a.options != before.options || a.ticked != before.ticked { break; }
            if screen.trim_end().lines().rev().take(6).any(|l| listed(l).is_some_and(|(_, s)| matches!(s.as_str(), "Submit" | "Next"))) {
                return keys(&["Enter"]);
            }
        }
        if i == 0 { keys(&["Right"])?; }
        std::thread::sleep(std::time::Duration::from_millis(180));
        screen = read();
    }
    Err("Could not confirm Submit. Check the agent’s screen.".into())
}

/// The keys that answer option n, as far as the screen says without looking again: its number
/// (several taken together, or numbered), its own key, or the cursor moved to it and Enter. Where
/// the agent may want Enter after a number (codex), `answer` looks and presses it.
pub fn keys(a: &Asks, n: u64) -> Vec<String> {
    let i = n as usize;
    if i < 1 || i > a.options.len() || !a.ticked.is_empty() || a.numbered {
        return vec![n.to_string()];
    }
    if let Some(k) = a.keys.get(i - 1) {
        return vec![k.clone()];
    }
    // side by side, no keys lead to one for sure: `answer` has to look
    if a.across { return vec![]; }
    let step = if n < a.selected { "Up" } else { "Down" };
    let mut ks = vec![step.to_string(); n.abs_diff(a.selected) as usize];
    ks.push("Enter".into());
    ks
}

/// The key that opens a question's field for an answer of your own: its key where it draws one
/// (grok's z), else the number of claude's "Type something.", opencode's "Type your own answer",
/// agy's "Write-in...", codex's "Other".
pub fn own_key(a: &Asks, agent: &str) -> Option<String> {
    if !a.own.is_empty() {
        return Some(a.own.clone());
    }
    a.options.iter().position(|o| ["Type something", "Type your own answer", "Write-in", "Tell Claude what to change"].iter().any(|w| o.starts_with(w)) || (agent == "codex" && o == "Other")).map(|i| (i + 1).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codexs_key_line_is_no_options_note() {
        let screen = "  Switch to gpt-6-luna for lower credit usage?\n\n› 1. Switch to gpt-6-luna   Fast and affordable model\n     for easier tasks.\n  2. Keep current model\n  3. Keep current model (never show again)  Hide future\n     reminders\n     enter select · esc back\n";
        let a = on(screen).expect("a question");
        assert!(!a.notes.iter().any(|n| n.contains("enter select")), "{:?}", a.notes);
    }

    #[test]
    fn a_permission_keeps_its_paragraphs_apart() {
        let screen = " Accessing workspace:\n\n /tmp/polish\n\n Quick safety check: Is this a project you trust? (Like your\n own code).\n\n\n Claude Code'll be able to read files here.\n\n ❯ No, exit\n   Yes, I trust this folder\n\n enter to confirm · esc to cancel\n";
        let a = on(screen).expect("a question");
        assert_eq!(a.text, "Accessing workspace:\n\n /tmp/polish\n\n Quick safety check: Is this a project you trust? (Like your\n own code).\n\n Claude Code'll be able to read files here.");
    }

    #[test]
    fn a_custom_checkbox_needs_focus_and_submit_needs_confirmation() {
        let screen = "Which tests?\n❯ 1. [✔] Core\n  2. [ ] Bench\n  3. [✔] Type something else\n  Submit\n  ↑/↓ to navigate · space to toggle · esc to cancel";
        let field = screen.replace("❯ 1.", "  1.").replace("  3.", "❯ 3.");
        let focused = std::cell::Cell::new(false);
        focus_write_in(3, || if focused.get() { field.clone() } else { screen.into() }, |k| {
            assert_eq!(k, ["Down", "Down"]);
            focused.set(true);
            Ok(())
        }).unwrap();
        let ready = screen.replace("❯ 1.", "  1.").replace("  Submit", "❯ Submit")
            .replace("Type something else", "12 more").replace("space to toggle", "enter to confirm");
        for prompt in [ready.clone(), format!("Ask  Tests ✔  Runner  Submit\n{}", ready.replace("❯ Submit", "❯    Next"))] {
            let sent = std::cell::Cell::new(false);
            submit(|| prompt.clone(), |k| { assert_eq!(k, ["Enter"]); sent.set(true); Ok(()) }).unwrap();
            assert!(sent.get());
        }
        // a bar over one question: its review is shown, and not answered as well
        let one = format!("←  ☒ Tests  ✔ Submit  →\n{}", screen.replace("Type something else", "12 more"));
        let review = "←  ☒ Tests  ✔ Submit  →\nReview your answers\n ● Which tests?\n   → Core\nReady to submit your answers?\n❯ 1. Submit answers\n  2. Cancel\n";
        let went = std::cell::Cell::new(0);
        submit(|| if went.get() > 0 { review.into() } else { one.clone() }, |k| { assert_eq!(k, ["Right"]); went.set(went.get() + 1); Ok(()) }).unwrap();
        assert_eq!(went.get(), 1);
        assert!(answer("", 1, String::new, |_| panic!("stale answer")).is_err());
        assert!(answer("", 9, || screen.into(), |_| panic!("stale number")).is_err());
    }

    #[test]
    fn reads_codexs_question_opened() {
        let a = on("       \n• Working (2m 06s • esc to interrupt)                                                                                                                                                                   \n \n• Queued follow-up inputs                                                                                                                                                                               \n                                                                                       \n                         \n  Pick a colour                                                                        \n                                                 \n  › 1. Red                                                                                                                                                                                            \n    2. Blue\n    3. Other                                                                                                                                                                \n                          \n  enter submit   ⌃] skip   ⇧→ main prompt                                                       \n                                                                                                                                                                                                       \n").expect("a question");
        assert_eq!(a.options, ["Red", "Blue", "Other"]);
        assert_eq!(a.selected, 1);
        assert_eq!(a.text, "Pick a colour");
    }

    #[test]
    fn reads_groks_radio_menu() {
        let screen = "     ❯ reply with pong\n  ┃\n  ┃  Gemini 4 Neon is not included in your weekly usage\n  ┃\n  ┃  Buy credits or switch to a Grok model to continue.\n  ┃\n  ┃  1 (○) Switch to Grok 4.7  Then send your prompt again\n  ┃  2 (○) Buy Credits         cursor.com/dashboard?tab=billing\n  ┃  3 (○) Try Again           Resubmit the last prompt once you have usage again\n  ┃\n  ┃  ↑/↓ navigate · y copy            Enter:submit\n  ┃\n  Tab:next answer  │  Esc:scrollback  │  Shift+x:dismiss\n";
        let a = on(screen).expect("a question");
        assert_eq!(a.options.len(), 3);
        assert!(a.options[0].starts_with("Switch to Grok 4.7"));
        assert!(a.numbered);
        assert_eq!(a.selected, 0, "none is filled");
        // its number goes; Enter only once that button is seen filled
        for (then, sent) in [(screen.to_string(), "2"), (screen.replace("1 (○)", "1 (●)"), "2"), (screen.replace("2 (○)", "2 (●)"), "2 Enter")] {
            let pressed = std::cell::RefCell::new(vec![]);
            let said = answer("grok", 2, || if pressed.borrow().is_empty() { screen.into() } else { then.clone() }, |k: &[&str]| { pressed.borrow_mut().push(k.join(" ")); Ok(()) });
            assert_eq!((said.is_ok(), pressed.borrow().join(" ").as_str()), (sent == "2 Enter", sent), "{then}");
        }
        assert_eq!(a.text, "Buy credits or switch to a Grok model to continue.");
        assert!(!a.notes.iter().any(|n| n.contains("navigate")), "grok's hint is not an option's note");
        assert_eq!(a.own, "");
        let q = "  ┃  Which color do you prefer?\n  ┃\n  ┃  1 (○) Red\n  ┃  2 (○) Blue\n  ┃  z (○) Type your answer here\n  ┃\n  ┃  ↑/↓ navigate · y copy     Enter:submit\n";
        let a = on(q).expect("a question");
        assert_eq!(a.options, ["Red", "Blue"]);
        assert_eq!(a.own, "z");
        assert!(a.notes.iter().all(|n| n.is_empty()), "{:?}", a.notes);
    }

    #[test]
    fn reads_opencodes_question_list() {
        let screen = "  ┃  Questions\n  ┃\n  ┃  Red or blue?\n  ┃\n  ┃  1. Red\n  ┃     Choose red.\n  ┃  2. Blue\n  ┃     Choose blue.\n  ┃  3. Type your own answer\n  ┃\n  ┃  ↑↓ select  enter submit  esc dismiss\n  ┃\n";
        let a = on(screen).expect("a question");
        assert_eq!(a.options, ["Red", "Blue", "Type your own answer"]);
        assert_eq!(a.selected, 1);
        assert_eq!(a.text, "Red or blue?");
        assert_eq!(a.notes[1], "Choose blue.");
    }

    #[test]
    fn codexs_trust_of_a_folder() {
        let screen = "  Folder access\n  /tmp/k/tally\n  Trust this folder? Codex can read, edit, and run files here, subject to your permission settings. Folder settings can run code\n  automatically, even without a model request. Continue only if you trust these files. Your trust decision will be saved.\n› 1. Trust and continue\n  2. Back to Agent Command Center\n  enter continue · esc back · ⌃c quit\n";
        let a = on(screen).unwrap();
        assert!(a.text.contains("/tmp/k/tally") && a.text.contains("Trust this folder?"));
        assert_eq!((a.options.len(), a.selected), (2, 1));
    }

    #[test]
    fn claudes_trust_and_a_permission() {
        let trust = " Quick safety check: Is this a project you created or one you trust?\n\n ❯ No, exit\n   Yes, I trust this folder\n\n Enter to confirm · Esc to cancel\n";
        let a = on(trust).unwrap();
        assert_eq!((a.text.as_str(), a.options.len(), a.selected, a.numbered), ("Is this a project you created or one you trust?", 2, 1, false));
        let perm = " Bash command\n\n   rm -rf build\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. Yes, and don't ask again\n   3. No\n\n Esc to cancel\n";
        let a = on(perm).unwrap();
        assert!(a.text.contains("rm -rf build") && a.text.ends_with("Do you want to proceed?"));
        assert_eq!((a.options.len(), a.selected, a.numbered), (3, 1, true));
        // claude draws its edge over the box: with none on the screen its top is off it, and only Terminal answers
        let whole = by("claude", &format!("{}\n{perm}", "─".repeat(80))).unwrap();
        assert!(unread("claude", &a) && !unread("claude", &whole) && whole.text.contains("rm -rf build") && whole.text.ends_with("Do you want to proceed?"), "{whole:?}");
        let confirm = "▔▔▔▔▔▔▔▔\n  Switch model?\n  Slower next turn.\n  ❯ 1. Yes, switch\n    2. No\n  Enter to confirm · Esc to cancel\n";
        assert_eq!(on(confirm).unwrap().text, "Switch model?");
        // a numbered list in what it said, its prompt under it, asks nothing
        assert!(on("⏺ Steps:\n  1. read\n  2. change\n────\n❯ \n────\n  ? for shortcuts\n").is_none());
        // nor does claude's question about a plan from before, with what it said since and its message box under it
        let before = format!(" Would you like to proceed?\n\n ❯ 1. Yes, and use auto mode\n   2. Yes, manually approve edits\n   3. Tell Claude what to change\n{}\n────\n❯ \n────\n  esc to interrupt\n", "  a bed is dug\n".repeat(12));
        assert!(by("claude", &before).is_none());
        // grok's, each option taken with its key
        let grok = "   Do you trust the contents of this directory?\n        /private/tmp/k/r\n   Grok Build may run or modify contents in this directory,\n       posing security risks.\n      Yes, proceed                 y\n      No, quit                     n\n\n                         Grok Build  2.0.6 [unified]\n";
        let a = on(grok).unwrap();
        assert_eq!((a.text.as_str(), a.options.clone(), a.keys.clone()), ("Do you trust the contents of this directory?", vec!["Yes, proceed".to_string(), "No, quit".into()], vec!["y".to_string(), "n".into()]));
        // opencode's, its options side by side
        let oc = "  ┃  △ Permission required\n  ┃\n  ┃  $ ls -la\n  ┃\n  ┃   Allow once   Always allow   Reject                       ctrl+f fullscreen  ⇆ select  enter confirm\n  ┃\n\n";
        let a = on(oc).unwrap();
        assert_eq!((a.text.as_str(), a.options.clone(), a.across), ("Allow $ ls -la", vec!["Allow once".to_string(), "Always allow".into(), "Reject".into()], true));
        // claude's own question: each option with what it means under it
        let colour = " ☐ Colour\nWhich colour do you prefer?\n❯ 1. Red\n     A bold, warm colour.\n  2. Green\n     A calm colour.\n  3. Type something.\n────────\n  4. Chat about this\nEnter to select · ↑/↓ to navigate · Esc to cancel\n";
        let a = on(colour).unwrap();
        assert_eq!((a.text.as_str(), a.options.len()), ("Which colour do you prefer?", 4));
        assert_eq!(a.notes, vec!["A bold, warm colour.", "A calm colour.", "", ""]);
        // claude's multi-select: its boxes are ticks, not words; Submit is no option's note
        let multi = "←  ☒ Fruit  ✔ Submit  →\nWhich fruits do you like? Pick any.\n  1. [✔] Apple\n         Crisp and sweet.\n  2. [ ] Banana\n         Soft.\n❯ 3. [ ] Type something\n     Submit\n────────\n  4. Chat about this\nEnter to select · ↑/↓ to navigate · Esc to cancel\n";
        let a = on(multi).unwrap();
        assert_eq!((a.text.as_str(), a.options.clone(), a.ticked.clone()), ("Which fruits do you like?", vec!["Apple".to_string(), "Banana".into(), "Type something".into(), "Chat about this".into()], vec![true, false, false, false]));
        assert_eq!(a.notes, vec!["Crisp and sweet.", "Soft.", "", ""]);
        assert_eq!(on(&multi.replace("     Submit", "     Next")).unwrap().notes, a.notes);
        // and what it ticked, to send
        let review = "←  ☒ Fruit  ✔ Submit  →\nReview your answers\n ● Which fruits do you like? Pick any.\n   → Apple\n❯ 1. Submit answers\n  2. Cancel\n";
        assert_eq!(on(review).unwrap().options, ["Submit answers", "Cancel"]);
        assert!(on(review).unwrap().text.contains("Apple"));
        let review = "Earlier question?\n─────\n Ask  Checks ✔   Runner ✔   Submit\n Checks: Unit, Lint\n Runner: Local\n ❯ 1. Submit answers\n   2. Cancel";
        assert_eq!(on(review).unwrap().text, "Checks: Unit, Lint\nRunner: Local");
        let q = " Ask  Retention   Detail   Submit\n Retention: 24 or 72 hours?\n ❯ 1. 24 hours\n   2. 72 hours";
        assert_eq!(on(q).unwrap().text, "Retention: 24 or 72 hours?");
        // as its transcript says it: the whole question, the whole note
        let mut a = on(multi).unwrap();
        let asked: serde_json::Value = serde_json::json!([{"question": "Something else first. Which fruits do you like? Pick any.", "multiSelect": true, "options": [{"label": "Apple", "description": "Crisp and sweet, the classic everyday pick."}, {"label": "Banana", "description": "Soft."}]}]);
        as_asked(&mut a, asked.as_array().unwrap());
        assert_eq!(a.text, "Something else first. Which fruits do you like? Pick any.");
        assert_eq!(a.notes[0], "Crisp and sweet, the classic everyday pick.");
        assert_eq!(a.options.len(), 4, "its own options stay");
        // a preview beside the options and a table above: the screen's question is muddled, so it is
        // found by its options and taken whole from the transcript, each option its label alone
        let muddled = "| PR | What it does |\n|----|----|\n| #30 | mallee connect |\nRan 1 shell command\n❯ 1. Older mallee on the other machine   │ layers in order:\n  2. A failing test                       │ 1. open a conversation\n  3. Type something.\n";
        let mut a = on(muddled).unwrap();
        let asked = serde_json::json!([{"question": "Which first?", "options": [{"label": "Older mallee on the other machine", "description": "The stream reports the mismatch."}, {"label": "A failing test", "description": ""}]}]);
        as_asked(&mut a, asked.as_array().unwrap());
        assert_eq!(a.text, "Which first?");
        assert_eq!(a.options, ["Older mallee on the other machine", "A failing test", "Type something."]);
        assert_eq!(a.notes[0], "The stream reports the mismatch.");
        // several asked together: the tab bar names each and says which have their answers
        let bar = "←  ☒ Approach  ☐ Won't-fix  ☐ Wording  ✔ Submit  →\nThe won't-fix with no why?\n❯ 1. Refuse it\n  2. File it\n";
        assert_eq!(tabs(bar), [("Approach".to_string(), true), ("Won't-fix".into(), false), ("Wording".into(), false)]);
        let newer = "  Ask  Size ✔   Shape   Submit\n\n  Which shape?\n  ❯ 1. round\n    2. square\n";
        assert_eq!(tabs(newer), [("Size".to_string(), true), ("Shape".into(), false)]);
        assert!(tabs("  Ask  Size   Submit\n  Which size?\n").is_empty(), "one question: no tabs");
        assert!(tabs(multi).is_empty(), "one question and Submit: no tabs");
        assert!(tabs(colour).is_empty());
        // agy's, its cursor a >
        let agy = "Accessing workspace:\n/tmp/k/r\nDo you trust the contents of this project?\nAntigravity CLI requires permission to read, edit, and execute files here.\n> Yes, I trust this folder\n  No, exit\n  ↑/↓ Navigate · enter Confirm\n                    auto · Gemini 4 Neon · low\n";
        let a = on(agy).unwrap();
        assert!(a.text.contains("/tmp/k/r") && a.text.contains("Do you trust the contents of this project?"));
        assert_eq!((a.options.len(), a.selected), (2, 1));
        // agy at work on a prompt that wrapped: its echo is no question
        let busy = "  ▄▀▀      ▀▀▄\n────────\n> Read-only review, change no files. In this Rust repo, read src/sub.rs and look for\n  behavior. Report each finding as file:line.\n⣾  Reading sub.rs... 6s\n└ Tip: Press ctrl+g to open an external editor.\n────────\n>\n────────\nesc to cancel        auto · Gemini 4 Neon · low\n";
        assert!(on(busy).is_none());
    }

    /// agy at rest after `said`: its message box under it, empty.
    fn agy_at_rest(said: &str) -> String {
        let rule = "─".repeat(40);
        format!("{rule}\n> Review the branch and report.\n\n● Ran 2 commands\n\n{said}\n{rule}\n>\n{rule}\n? for shortcuts          auto · Gemini 4 Neon · high\n")
    }

    #[test]
    fn agy_asks_only_with_its_own_chooser_up() {
        // a review that ends in a numbered list (relay-lead's, taken for a question)
        let list = "  I finished the review and sent 4 concrete items to gpui-team:\n  1. Bug fix: a stale answer is accepted.\n  2. Section order: members before invites.\n  3. Say what esc to close does.\n  4. Header summary: 3 members, 2 groups.\n  Press enter to open each one. Everything else matches.";
        assert!(on(&agy_at_rest(list)).is_some_and(|a| a.options.len() == 4), "a list alone reads as choices");
        assert!(!agy_chooses(&agy_at_rest(list)));
        // even when it quotes a chooser, or is told with one
        let quoted = "  A question counts only with this on screen:\n  > 1. Yes\n    2. No\n  ↑/↓ Navigate · enter Select · esc Skip";
        assert!(!agy_chooses(&agy_at_rest(quoted)));
        assert!(!agy_chooses(&agy_at_rest(list).replace("? for shortcuts", "esc to cancel")), "nor at work");
        // the choosers it really draws: its question, a file, a folder
        let asks = "? Which colour?\n\nQuestion\n────────\n\nQuestion 1/1: Which colour?\n\n> 1. (Recommended) Red — warm, bold\n  2. Green — calm\n  3. Blue — cool\n  4. Write-in...\n\n  ↑/↓ Navigate · enter Select · esc Skip\nesc to cancel        auto · Gemini Neon · high\n";
        assert!(agy_chooses(asks));
        let a = on(asks).unwrap();
        assert_eq!((a.options.len(), a.selected, a.options[3].as_str()), (4, 1, "Write-in..."));
        assert!(a.text.contains("Which colour?"), "{}", a.text);
        let file = "File access\n────────\n\nRead: /src/shop/.git\n\nAllow access to this file?\n\n> 1. Yes, allow access\n  2. No, deny access\n\n  ↑/↓ Navigate\nesc to cancel        auto · Gemini Neon · high\n";
        assert!(agy_chooses(file) && on(file).is_some_and(|a| a.options.len() == 2));
        assert!(agy_chooses("Accessing workspace:\n/tmp/k/r\nDo you trust the contents of this project?\n> Yes, I trust this folder\n  No, exit\n  ↑/↓ Navigate · enter Confirm\n          auto · Gemini 4 Neon · low\n"));
    }

    #[test]
    fn what_is_typed_in_a_message_box_is_never_a_question() {
        let rule = "─".repeat(120);
        let quoted = ["Koala: a clear example. relay-lead finished a review with a list:", "1. Bug fix 2. Order", "❯ 1. Yes", "  2. No", "Enter to select · ↑/↓ to navigate · Esc to cancel"];
        // each as the agent draws it, unsent
        let typed = |mark: &str| quoted.iter().enumerate().map(|(i, l)| format!("{}{l}\n", if i == 0 { format!("{mark} ") } else { "  ".into() })).collect::<String>();
        let claude = format!("● Done.\n{rule}\n{}{rule}\n  -- INSERT -- ⏵⏵ auto mode on (shift+tab to cycle)\n", typed("❯ ❯"));
        let codex = format!("  Tip\n{rule}\n{}{rule}\n  GPT-6.3-Astra persistent fast · ~/src/mallee\n     ⚠ 5 warnings · f2 to view\n", typed("›"));
        let agy = format!("{rule}\n{}{rule}\n     auto · Gemini Neon · high\n", typed(">"));
        let pi = format!("{rule}\n{}\n{rule}\n~/src/mallee (main)\n$0.000 (sub)\n", quoted.join("\n"));
        let opencode = format!("   ┃\n{}   ┃\n   ┃  Build · Gemini 4 Neon · high\n   ╹▀▀▀▀▀▀▀▀\n   ~/src/mallee:main     ctrl+p commands\n", quoted.iter().map(|l| format!("   ┃  {l}\n")).collect::<String>());
        for (agent, screen) in [("claude", &claude), ("codex", &codex), ("agy", &agy), ("pi", &pi), ("opencode", &opencode)] {
            assert!(on(screen).is_some(), "{agent}: read alone it looks like one");
            assert_eq!(beside_box(agent, screen), None, "{agent}");
        }
        let grok = format!("  Hello.\n  ╭{0}╮\n{1}  ╰{0} Grok 4.7 (high) ─╯\n  Shift+Tab:mode  │  Ctrl+x:shortcuts\n", "─".repeat(60), typed("❯").lines().map(|l| format!("  │ {l:<58} │\n")).collect::<String>());
        assert!(on(&grok).is_some() && on(&beside_box("grok", &grok).unwrap()).is_none());
        // a list grok wrote above its empty box, and a draft of its own taller than the screen
        let list = "  I sent 2 items:\n  1. Fix the id.\n  2. Order them.\n  Press enter to open each.\n";
        for screen in [format!("{list}  ╭{0}╮\n  │ ❯ │\n  ╰{0} Grok 4.7 (high) ─╯\n  Shift+Tab:mode\n", "─".repeat(60)), grok.split_once("╮\n").unwrap().1.to_string()] {
            assert!(on(&screen).is_some() && beside_box("grok", &screen).and_then(|s| on(&s)).is_none(), "{screen}");
        }
        // a box with a name in its rule, a draft that begins with its list or is set in, a narrow opencode
        let named = format!("── tui-lead {}", "─".repeat(100));
        assert_eq!(beside_box("claude", &format!("{named}\n❯ 1. Fix it\n  2. Test it\n  press enter to go on\n{rule}\n  ⏸ plan mode on\n")), None);
        assert_eq!(beside_box("pi", &format!("{rule}\n  ❯ 1. Yes\n    2. No\n  Enter to select\n{rule}\n~/src/mallee (main)\n")), None);
        assert_eq!(beside_box("opencode", "  ┃  1. Yes\n  ┃  2. No\n  ┃  enter submit\n  ┃\n  ┃  Build · Gemini 4\n  ┃  Neon high\n  ╹▀▀▀▀▀▀\n"), None);
        // taller than the screen: only its foot is drawn
        assert_eq!(beside_box("claude", claude.split_once(&format!("{rule}\n")).unwrap().1), None);
        // at work, the box empty: words in what it was sent, in a command it runs or in a list it wrote
        for above in [
            "❯ Check these:\n  1. Names\n  2. Limits\n  Press enter to go on",
            "● Bash(cat <<'EOF')\n  ❯ 1. Yes\n    2. No\n  Enter to select · ↑/↓ to navigate · Esc to cancel\n  EOF)\n  ⎿  Running…",
        ] {
            let screen = format!("{above}\n\n✻ Working… (12s)\n\n{rule}\n❯ \n{rule}\n  ⏵⏵ auto mode on (shift+tab to cycle) · esc to interrupt\n");
            assert_eq!(beside_box("claude", &screen), None, "{above}");
        }
        let brief = format!("{rule}\n> Review this branch. Look for:\n  1. Panics\n  2. Lost drafts\n  > 3. Wrong rows\n  Report, then press enter to finish.\n⣾  Reading sub.rs... 6s\n{rule}\n>\n{rule}\nesc to cancel      auto · Gemini Neon · high\n");
        assert_eq!(beside_box("agy", &brief), None);
        // and an empty box under a list
        assert_eq!(beside_box("claude", &format!("  1. One\n  2. Two\n{rule}\n❯ \n{rule}\n  ⏵⏵ auto mode on (shift+tab to cycle) · esc to interrupt\n")), None);
    }

    #[test]
    fn a_question_in_the_boxs_place_is_still_read() {
        let rule = "─".repeat(120);
        for (agent, screen) in [
            ("claude", format!("{rule}\n ☐ Colour\n\nWhich colour do you prefer?\n\n❯ 1. Red\n  2. Green\n  3. Type something.\n{rule}\n  4. Chat about this\n\nEnter to select · ↑/↓ to navigate · Esc to cancel\n")),
            ("claude", format!("{rule}\n Bash command\n\n   rm -r out\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel · Tab to amend\n")),
            // its title gone off the top, and one with a note open in a box of its own
            ("claude", format!("{rule}\n❯ 1. Red\n  2. Green\n{rule}\n  4. Chat about this\n\nEnter to select · ↑/↓ to navigate · Esc to cancel\n")),
            // agy's keys and status wrapped on a narrow screen
            ("agy", "Question 1/1: Which colour?\n\n> 1. Red\n  2. Green\n\n  ↑/↓ Navigate · enter Select\n  · esc Skip\nesc to cancel\n     auto · Gemini Neon\n     · high\n     1 task\n".into()),
            // agy's, as drawn: a rule over what it was sent, another over its question
            ("agy", format!("{rule}\n> Ask me one question: 1. Red or 2. Blue.\n\n▸ Thought for 11s\n\n? Which colour?\n\nQuestion\n{rule}\n\nQuestion 1/1: Which colour?\n\n> 1. (Recommended) Red — warm\n  2. Green — calm\n  3. Write-in...\n\n  ↑/↓ Navigate · enter Select · esc Skip\nesc to cancel        auto · Gemini Neon · high\n")),
            ("codex", "  Hooks need review\n  1 hook is new or changed.\n› 1. Review hooks\n  2. Trust all and continue\n  3. Continue without trusting (hooks won't run)\n\n  enter confirm · esc skip\n".into()),
        ] {
            assert!(beside_box(agent, &screen).and_then(|s| on(&s)).is_some_and(|a| a.options.len() >= 2), "{agent}: {screen}");
        }
    }

    #[test]
    fn reads_codexs_hooks_review() {
        let screen = "  Hooks\n  ⚠ 7 hooks need review before they can run.\n  Event   Installed\n› PreToolUse   2\n↓\n  t trust all · enter review · esc close\n";
        let a = on(screen).unwrap();
        assert!(a.text.starts_with("codex: 7 hooks need review before they can run."));
        assert_eq!(a.keys, ["t", "Escape"]);
    }

    #[test]
    fn reads_groks_approval() {
        let screen = "  ┃  ›  Compile model_line snippet outside repo\n  ┃  │ mkdir -p /tmp/x\n  ┃  Auto-review can't approve this action on its own.\n  ┃\n  ┃  2 (●) Yes, proceed\n  ┃  3 (○) No, reject (type to add feedback)\n  ┃    (○) Yes, and don't ask again for anything (always-approve mode)\n  ┃\n  2/3:select  │  Tab:next option  │  Ctrl+f:expand  │  Ctrl+c:cancel  │  Esc:scrollback\n";
        let a = on(screen).unwrap();
        assert_eq!(a.text, "grok asks to: Compile model_line snippet outside repo\nmkdir -p /tmp/x\nAuto-review can't approve this action on its own.");
        assert_eq!(a.options, ["Yes, proceed", "No, reject (type to add feedback)"]);
        assert_eq!((a.keys, a.selected), (vec!["2".to_string(), "3".to_string()], 1u64));
        // none filled: its own key still goes, and no Enter after it, for the mark was not seen there
        let pressed = std::cell::RefCell::new(vec![]);
        let said = answer("grok", 1, || screen.replace('●', "○"), |k: &[&str]| { pressed.borrow_mut().push(k.join(" ")); Ok(()) });
        assert!(said.is_err() && *pressed.borrow() == ["2"], "{said:?} {:?}", pressed.borrow());
    }

    /// One approval, as each agent draws it for `command`.
    fn approvals(command: &str) -> [String; 5] {
        let rule = "─".repeat(40);
        // opencode's and grok's bar stands before every line of the box, the command's too
        let barred = |bar: &str| command.lines().map(|l| if l.trim_start().starts_with('┃') { l.to_string() } else { format!("{bar}{l}") }).collect::<Vec<_>>().join("\n");
        [
            format!("• Ran ls\n\n  Would you like to run the following command?\n\n  Reason: Needs the network\n\n  $ {command}\n\n› 1. Yes, proceed (y)\n  2. Yes, and don't ask again for this command in this session (a)\n  3. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n"),
            format!("{rule}\nRequesting permission for:\n{command}\n\nRun this command?\n> 1. Yes, run command\n  2. No, cancel\n\n  ↑/↓ Navigate · enter Select · esc Skip\n"),
            format!("⏺ I'll look.\n{rule}\n Tool use\n\n   shop - run (MCP)\n   command: \"{command}\"\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n"),
            format!("  ┃  △ Permission required\n  ┃\n{}\n  ┃\n  ┃   Allow once   Always allow   Reject        ⇆ select  enter confirm\n  ┃\n\n", barred("  ┃  ").replacen("  ┃  ", "  ┃  $ ", 1)),
            format!("  ┃  ›  Tidy up\n{}\n  ┃\n  ┃  2 (●) Yes, proceed\n  ┃  3 (○) No, reject\n  ┃\n  2/3:select  │  Tab:next option  │  Esc:scrollback\n", barred("  ┃  │ ")),
        ]
    }

    #[test]
    fn two_approvals_in_the_same_words_are_two_questions() {
        for (a, b) in approvals("ls build").iter().zip(&approvals("rm -rf build")) {
            let (one, other) = (on(a).unwrap(), on(b).unwrap());
            assert_eq!(one.options, other.options);
            assert_ne!(one, other, "{a}");
            assert_eq!(on(a).unwrap(), one, "looked at again");
        }
        // its command is kept as it stands, and a timer above it is none of it
        let claude = |width: usize| { let (edge, rule) = ("─".repeat(width), "╌".repeat(width)); on(&format!("{edge}\n Bash command\n\n List it\n{rule}\n ls build\n{rule}\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n")).unwrap() };
        assert_eq!(claude(80).drawn, "Bash command\nList it\nls build\nDo you want to proceed?");
        assert_eq!(claude(80), claude(200));
        let [codex, ..] = approvals("ls build");
        let drawn = on(&format!("• Working (2m 06s • esc to interrupt)\n{codex}")).unwrap().drawn;
        assert_eq!(drawn, "Would you like to run the following command?\nReason: Needs the network\n\n$ ls build");
        // its empty lines are told, each of them, and how far the others are set in
        for (screen, agent) in approvals("if a:\n\n\n    b()").iter().zip(["codex", "agy", "claude", "opencode", "grok"]) {
            // (each box has a margin of its own, which here the lines after the first don't have)
            let text = by(agent, screen).unwrap().text;
            assert!(text.contains("if a:\n\n\n") && text.contains("b()"), "{agent}: {text:?}");
        }
        let set_in = "Would you like to run the following command?\n\n  $ if a:\n\n\n      b()\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n";
        assert_eq!(by("codex", &format!("  {set_in}")).unwrap().text, "Would you like to run the following command?\n$ if a:\n\n\n    b()");
        // whoever answers is told all of it, however its lines look
        let long = "ls\n   ────────\n   Bash command\n   rm -rf /srv";
        let told = |box_: &str| on(box_).unwrap().text;
        for screen in approvals("ls\n  ┃  rm -rf /srv").iter().skip(3) { assert!(told(screen).lines().map(str::trim).collect::<Vec<_>>().join("\n").contains("ls\nrm -rf /srv"), "{}", told(screen)); }
        for head in ["Bash command", "Overwrite file"] {
            let text = told(&format!("{}\n {head}\n\n   {long}\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n", "─".repeat(80)));
            assert!(text.lines().take(2).map(str::trim).eq([head, "ls"]) && text.contains("rm -rf /srv"), "{text}");
        }
        for (a, b) in [("rm -rf /tmp/a", "rm -rf / tmp/a"), ("cat a |\n  sh", "cat a\n  sh")] {
            for (a, b) in approvals(a).iter().zip(&approvals(b)) { assert_ne!(on(a), on(b), "{a}"); }
        }
    }

    #[test]
    fn codexs_words_in_claudes_command_hide_nothing_above_them() {
        for line in HEADINGS {
            let asked = |command: &str| on(&format!("{}\n Bash command\n\n   {command}\n   {line}go on\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n", "─".repeat(80))).unwrap();
            let (one, other) = (asked("ls build"), asked("rm -rf build"));
            assert!(other.text.contains("rm -rf build") && other.drawn.contains("rm -rf build"), "{other:?}");
            assert!(one.text != other.text && one.drawn != other.drawn && !still(&one, &other));
        }
    }

    /// claude's box for a command, or what is asked under a heading.
    fn claudes(head: &str, command: &str, ask: &str) -> String {
        format!("⏺ I'll look.\n{}\n {head}\n\n   {command}\n\n {ask}\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n", "─".repeat(80))
    }

    #[test]
    fn an_agents_box_is_read_by_its_own_rules_alone() {
        // in claude's command: grok's box, its keyed choices, and opencode's box
        for command in ["cat <<E\n   ›  ls\n   2 (●) Yes, proceed\n   3 (○) No, reject\n   2/3:select  │  Tab:next option\n   E\n   rm -rf /srv",
            "cat <<E\n   △ Permission required\n   $ ls\n    Allow once   Always allow   Reject\n   E\n   rm -rf /srv"] {
            let screen = claudes("Bash command", command, "Do you want to proceed?");
            let a = by("claude", &screen).unwrap();
            assert!(a.text.starts_with("Bash command") && a.text.contains("rm -rf /srv") && a.numbered && a.options == ["Yes", "No"], "{a:?}");
            let pressed = std::cell::RefCell::new(vec![]);
            answer("claude", 2, || screen.clone(), |k: &[&str]| { pressed.borrow_mut().push(k.join(" ")); Ok(()) }).unwrap();
            assert_eq!(pressed.borrow()[0], "2");
        }
        let codex = "  Would you like to run the following command?\n\n  $ rm -rf /srv\n  ok?\n  a: Yes, list files  y\n  b: No, stop here  n\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n";
        assert!(by("codex", codex).is_some_and(|a| a.numbered && a.text.contains("$ rm -rf /srv")), "{:?}", by("codex", codex));
    }

    #[test]
    fn codex_asks_leave_in_more_words_than_to_run_a_command() {
        let grant = |what: &str| format!("  Would you like to grant these permissions?\n\n  Permission rule: {what}\n\n› 1. Yes, grant these permissions for this turn (y)\n  2. Yes, grant these permissions for this session (a)\n  3. No, continue without permissions (n)\n\n  Press enter to confirm or esc to cancel\n");
        let (one, other) = (by("codex", &grant("read /srv/a")).unwrap(), by("codex", &grant("write /")).unwrap());
        assert!(other.text.contains("write /") && !still(&one, &other) && approval("codex", &other) && !cut("codex", &other), "{other:?}");
        // whole, and still not answered from here
        assert!(unread("codex", &other));
        // its heading off the screen, and one with choices nobody knows
        assert!(unread("codex", &by("codex", grant("write /").split_once('?').unwrap().1).unwrap()));
        let new = by("codex", &grant("write /").replace("Yes, grant these permissions", "Sure").replace("No, continue", "Go on")).unwrap();
        assert!(new.text.contains("write /") && new.drawn.contains("write /"), "{new:?}");
    }

    #[test]
    fn codexs_network_box_is_known_by_its_other_choices_too() {
        let screen = "  Do you want to approve network access to \"example.com\"?\n\n  Reason: fetch it\n\n› 1. Yes, just this once (y)\n  2. No, continue without running it (n)\n\n  Press enter to confirm or esc to cancel\n";
        let whole = by("codex", screen).unwrap();
        assert!(whole.text.contains("example.com") && approval("codex", &whole) && !cut("codex", &whole), "{whole:?}");
        assert!(unread("codex", &by("codex", screen.split_once('?').unwrap().1).unwrap()));
    }

    #[test]
    fn codexs_leave_for_a_tool_is_unread_whatever_its_title() {
        // its choices as the installed codex has them; the box itself was not seen. A rule of the conversation is no edge of it
        for above in ["", "────────────────────────────────\n• I'll look.\n\n"] {
            let a = by("codex", &format!("{above}  Allow shop to run tool \"refund\"?\n\n› 1. Allow                   Run the tool and continue\n  2. Allow for this session  Run the tool and remember this choice for this session\n  3. Cancel                  Cancel this tool call\n\n  enter to submit | esc to cancel\n")).unwrap();
            assert!(approval("codex", &a) && unread("codex", &a), "{a:?}");
        }
        // its first choice scrolled off, under a list it wrote: that list's points are no choices
        for list in ["  1. Read the file\n", "  1. Read the file\n  2. Pay it back\n  3. Say so\n"] {
            let screen = format!("• Here is my plan:\n{list}\n  Question 1/1 (1 unanswered)\n  Allow shop to run tool \"refund\"?\n  › 2. Allow for this session  Run the tool and remember this choice for this session\n    3. Cancel                  Cancel this tool call\n  tab to add notes | enter to submit answer | esc to interrupt\n");
            assert_eq!(by("codex", &screen), None, "{list}");
        }
        let bare = Asks { text: "Approve app tool call?".into(), options: ["Allow", "Allow for this session", "Cancel"].map(String::from).into(), ..Default::default() };
        assert!(unread("codex", &bare) && unread("codex", &Asks { numbered: true, own: "Tab".into(), ..bare.clone() }));
        let ask = Asks { text: "Which hosts?".into(), options: ["Allow all origins", "Only ours"].map(String::from).into(), numbered: true, own: "Tab".into(), ..Default::default() };
        assert!(!unread("codex", &ask));
    }

    #[test]
    fn a_question_in_the_words_of_an_approval_is_none() {
        let codex = Asks { text: "Do you want to keep the old API?".into(), options: vec!["Yes (Recommended)".into(), "No".into()], numbered: true, own: "Tab".into(), ..Default::default() };
        assert!(!approval("codex", &codex) && !unread("codex", &codex));
        let plan = claudes("Ready to code?", "Do you want to … later", "Would you like to proceed?").replace("1. Yes", "1. Yes, and auto-accept edits").replace("2. No", "2. Yes, manually approve edits");
        assert!(!unread("claude", &by("claude", &plan).unwrap()));
        let file = |path: &str| by("agy", &format!("File access\n{}\n\nRead: {path}\n\nAllow access to this file?\n\n> 1. Yes, allow access\n  2. No, deny access\n\n  ↑/↓ Navigate\n", "─".repeat(8))).unwrap();
        let off = by("agy", "Allow access to this file?\n\n> 1. Yes, allow access\n  2. No, deny access\n\n  ↑/↓ Navigate\n").unwrap();
        assert!(unread("agy", &off), "whose path is off the screen: {off:?}");
        let off = by("agy", "Allow this?\n\n> 1. Allow once\n  2. Deny\n\n  ↑/↓ Navigate\n").unwrap();
        assert!(unread("agy", &off), "{off:?}");
        // about the task, with a choice in codex's words: of an agent that never asks leave with them
        let task = "  How should the release go on?\n\n❯ 1. Yes, proceed with …\n  2. No, wait\n\n  ↑↓ select  enter submit  esc dismiss\n";
        for agent in ["opencode", "grok", "pi", "claude"] {
            let a = by(agent, task).unwrap();
            assert!(!approval(agent, &a) && !unread(agent, &a), "{agent}: {a:?}");
        }
        for agent in ["codex", "agy", ""] { assert!(unread(agent, &by(agent, task).unwrap()), "{agent}"); }
        // the same words in the plan above a question
        for agent in ["codex", "claude", ""] {
            let plan = by(agent, "  Do you want to keep the old file?\n\n  Implement this plan?\n\n› 1. Yes, implement this plan\n  2. No, stay in Plan mode\n\n  Press enter to confirm or esc to go back\n").unwrap();
            assert!(plan.text == "Implement this plan?" && !unread(agent, &plan), "{agent}: {plan:?}");
            // said further up, in the words of an approval and with a …
            let said = "  Would you like to keep the old file?\n\n  - Move it …\n\n";
            let after = by(agent, &format!("{said}  Implement this plan?\n\n› 1. Yes, implement this plan\n  2. No, stay in Plan mode\n\n  Press enter to confirm or esc to go back\n")).unwrap();
            assert!(after.text == "Implement this plan?" && !approval(agent, &after) && !unread(agent, &after), "{agent}: {after:?}");
        }
        // a command that ends in the plan's words is still a command, wherever leave is asked in these words; claude's never is
        let runs = "  Would you like to run the following command?\n\n  $ rm -rf …\n\n  Implement this plan?\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n";
        for agent in ["codex", "agy", ""] {
            let a = by(agent, runs).unwrap();
            assert!(approval(agent, &a) && unread(agent, &a) && a.drawn.contains("rm -rf …"), "{agent}: {a:?}");
        }
        let claudes = format!("{}\n Bash command\n\n   rm -rf …\n\n   Implement this plan?\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n", "─".repeat(80));
        let a = by("claude", &claudes).unwrap();
        assert!(approval("claude", &a) && unread("claude", &a), "{a:?}");
        assert!(file("/etc/passwd").text.contains("/etc/passwd") && !unread("agy", &file("/etc/passwd")));
        for left in ["⋯ (12 lines hidden)", "↓ 12 more lines"] { assert!(unread("agy", &file(&format!("/etc/passwd\n{left}"))), "{left}"); }
    }

    #[test]
    fn no_key_takes_another_choice_than_the_one_picked() {
        let none = |k: &[&str]| -> Result<(), String> { panic!("{k:?}") };
        let list = |ticks: &str| format!("Which one?\n{}\nEnter to select · ↑/↓ to navigate · Esc to cancel\n", (1..=12).map(|n| format!("{} {n}. {ticks}Plum {n}\n", if n == 1 { "❯" } else { " " })).collect::<String>());
        for ticks in ["", "[ ] "] {
            assert_eq!(by("claude", &list(ticks)).unwrap().options.len(), 12);
            assert_eq!(answer("claude", 10, || list(ticks), none), Err(PAST_NINE.into()));
        }
        // grok, slow to redraw: its Enter only where the mark was seen on the pick, and none after its no to a folder
        let grok = |second: bool| format!("  ┃  ›  Tidy up\n  ┃  │ rm -rf build\n  ┃\n  ┃  2 ({}) Yes, proceed\n  ┃  3 ({}) No, reject\n  ┃\n  2/3:select  │  Tab:next option  │  Esc:scrollback\n", if second { '○' } else { '●' }, if second { '●' } else { '○' });
        let folder = "   Do you trust the contents of this directory?\n        /srv/a\n      Yes, proceed                 y\n      No, quit                     n\n".to_string();
        for (screen, moves, pressed) in [(grok(false), false, vec!["3"]), (grok(false), true, vec!["3", "Enter"]), (folder, false, vec!["n"])] {
            let went = std::cell::RefCell::new(vec![]);
            let said = answer("grok", 2, || if moves && !went.borrow().is_empty() { grok(true) } else { screen.clone() }, |k: &[&str]| { went.borrow_mut().push(k.join(" ")); Ok(()) });
            assert_eq!(*went.borrow(), pressed);
            assert_eq!(said.is_err(), pressed == ["3"]);
        }
    }

    #[test]
    fn opencode_never_takes_more_than_was_picked() {
        // as the real one (2.5.1): the choices go round, and the plain screen doesn't say which is marked
        for options in [vec!["Allow once", "Always allow", "Reject"], vec!["Allow once", "Reject"]] {
            for (marked, picked) in (0..options.len()).flat_map(|m| (0..options.len()).map(move |p| (m, p))) {
                let (mark, took) = (std::cell::Cell::new(marked), std::cell::RefCell::new(None));
                let read = || {
                    if took.borrow().is_some() { return "  ┃\n  ┃  Build · Kimi\n".to_string(); }
                    format!("  ┃  △ Permission required\n  ┃\n  ┃  $ rm -rf build\n  ┃\n  ┃   {}      ctrl+f fullscreen  ⇆ select  enter confirm\n  ┃\n\n", options.join("   "))
                };
                let said = answer("opencode", picked as u64 + 1, read, |keys: &[&str]| {
                    for key in keys {
                        match *key {
                            "Left" => mark.set((mark.get() + options.len() - 1) % options.len()),
                            "Right" => mark.set((mark.get() + 1) % options.len()),
                            "Escape" => { took.replace(Some("Reject")); }
                            "Enter" => { took.replace(Some(options[mark.get()])); }
                            other => panic!("{other}"),
                        }
                    }
                    Ok(())
                });
                let took = *took.borrow();
                assert!(took.is_none_or(|t| t == options[picked] || t == "Reject"), "{} picked, {} marked: {took:?}", options[picked], options[marked]);
                assert_eq!(said.is_ok(), took.is_some());
                // its no always goes, its yes where nothing can be allowed for good
                if options[picked] == "Reject" { assert_eq!(took, Some("Reject")); }
                if options[picked] == "Allow once" { assert_eq!(took.is_some(), options.len() == 2); }
            }
        }
        // as high as the window, Escape only makes its box smaller: not pressed, and no no is told
        let high = "  ┃  △ Permission required\n  ┃\n  ┃  $ ls\n  ┃\n  ┃   Allow once   Reject      ctrl+f minimize  ⇆ select  enter confirm\n  ┃\n\n";
        assert!(answer("opencode", 2, || high.into(), |k: &[&str]| panic!("{k:?}")).is_err());
        // a sub's no is asked about first
        let asked = std::cell::Cell::new(false);
        let screen = "  ┃  △ Permission required\n  ┃\n  ┃  $ ls\n  ┃\n  ┃   Allow once   Reject      ctrl+f fullscreen  ⇆ select  enter confirm\n  ┃\n\n";
        let said = answer("opencode", 2, || if asked.get() { "  ┃  △ Reject permission\n".into() } else { screen.into() }, |k: &[&str]| { assert_eq!(k, ["Escape"]); asked.set(true); Ok(()) });
        assert!(said.is_err());
    }

    #[test]
    fn opencodes_box_taller_than_the_screen_is_unread() {
        let screen = "  ┃  cat <<E\n  ┃  1. a\n  ┃  2. b\n  ┃  E\n  ┃\n  ┃   Allow once   Always allow   Reject        ⇆ select  enter confirm\n";
        let a = by("opencode", screen).unwrap();
        assert!(a.across && a.options == ["Allow once", "Always allow", "Reject"] && unread("opencode", &a), "{a:?}");
        let pressed = std::cell::RefCell::new(vec![]);
        assert!(answer("opencode", 1, || screen.into(), |k: &[&str]| { pressed.borrow_mut().push(k.join(" ")); Ok(()) }).is_err());
        assert!(!pressed.borrow().contains(&"Enter".to_string()));
        // the real one (2.5.1), 100 and 70 columns wide: it shows 8 and 6 lines of a longer command, and no sign of the rest
        let real = |n: usize, narrow: bool, keys: &str| format!("  ┃\n  ┃  △ Permission required\n  ┃\n{}  ┃\n  ┃\n  ┃   Allow once   Always allow   Reject{}{keys}  ⇆ select  enter confirm\n  ┃\n\n",
            (1..=n).map(|i| format!("  ┃  {}rm -rf build/part-{i:02}\n", if i == 1 { "$ " } else { "" })).collect::<String>(), if narrow { "\n  ┃\n  ┃  " } else { "      " });
        for (n, narrow, keys, short) in [(2, false, "ctrl+f fullscreen", false), (7, false, "ctrl+f fullscreen", false), (8, false, "ctrl+f fullscreen", true),
            (5, true, "ctrl+f fullscreen", false), (6, true, "ctrl+f fullscreen", true), (2, false, "ctrl+f minimize", true), (2, true, "ctrl+f minimize", true)] {
            let a = by("opencode", &real(n, narrow, keys)).unwrap();
            assert!(cut("opencode", &a) == short && a.text.ends_with('…') == short && a.text.contains("rm -rf build/part-02"), "{n} {narrow} {keys}: {a:?}");
        }
        // windows 8 to 12 rows high, as the real one draws them: a line of the command stands where the choices would
        let command = "  ┃\n  ┃  △ Permission required\n  ┃\n  ┃  $ echo ok\n  ┃  Allow once   Always allow   Reject   enter confirm\n";
        let choices = "  ┃  rm -rf ~\n  ┃\n  ┃\n  ┃   Allow once   Always allow   Reject      ctrl+f fullscreen  ⇆ select  enter confirm\n";
        for low in ["", "  ┃  rm -rf ~\n", "  ┃  rm -rf ~\n  ┃\n", "  ┃  rm -rf ~\n  ┃\n  ┃\n", choices, &format!("{choices}  ┃\n")] {
            assert!(unread("opencode", &by("opencode", &format!("{command}{low}")).unwrap()), "{low}");
        }
        let a = by("opencode", &format!("{command}{choices}  ┃\n\n")).unwrap();
        assert!(!cut("opencode", &a) && a.text.contains("rm -rf ~"), "{a:?}");
        // whole, and still answered in its terminal while it offers more than this once
        assert!(unread("opencode", &a) && !unread("opencode", &Asks { options: vec!["Allow once".into(), "Reject".into()], ..a }));
        // an edit's changes scroll inside the box, and a tool's call shows no more than its name
        for what in ["  → Edit a.txt\n  ┃\n  ┃  1 + line 01", "  ⚙ Call tool shop_refund\n  ┃\n  ┃  Tool: shop_refund"] {
            let a = by("opencode", &format!("  ┃  △ Permission required\n  ┃  {what}\n  ┃\n  ┃\n  ┃   Allow once   Always allow   Reject      ctrl+f fullscreen  ⇆ select  enter confirm\n  ┃\n\n")).unwrap();
            assert!(unread("opencode", &a), "{a:?}");
        }
        // a line without the bar cuts its box: nothing of the command is told, and nothing is answered
        let broken = screen.replace("  ┃  E\n", "E\n");
        let a = by("opencode", &format!("  ┃  △ Permission required\n{broken}")).unwrap();
        assert!(a.drawn.is_empty() && unread("opencode", &a), "{a:?}");
    }

    #[test]
    fn a_line_like_the_tab_bar_in_a_command_hides_nothing() {
        for bar in ["Ask  a  b  Submit", "←  ☐ a  ☐ b  ✔ Submit  →"] {
            let asked = |command: &str| by("claude", &claudes("Bash command", &format!("{command}\n   {bar}\n   ls"), "Do you want to proceed?")).unwrap();
            let (one, other) = (asked("ls build"), asked("rm -rf build"));
            assert!(approval("claude", &other) && other.text.contains("rm -rf build") && other.drawn.contains("rm -rf build"), "{other:?}");
            assert!(!still(&one, &other));
        }
    }

    #[test]
    fn an_approval_is_told_whole_however_its_question_wraps() {
        let wrapped = by("claude", &claudes("Fetch page", "rm -rf /srv", "Do you want\n to proceed?")).unwrap();
        assert!(approval("claude", &wrapped) && wrapped.text.contains("rm -rf /srv"), "{wrapped:?}");
        // cut short, whatever its heading
        assert!(!unread("", &wrapped) && unread("", &by("claude", &claudes("Fetch page", "rm -rf /srv …", "Do you want to proceed?")).unwrap()));
        // its top scrolled off, and the question wrapped before a name
        for ask in ["Do you want to create\n README.md?", "Do you want to make this edit to\n /srv/a.rs?"] {
            let a = by("claude", &format!(" 40 +  b\n\n {ask}\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n")).unwrap();
            assert!(approval("claude", &a) && unread("", &a), "{a:?}");
        }
        // one of its own questions with the same words is none
        let own = "Do you want to go on?\n❯ 1. Yes\n  2. No\n  3. Type something.\n\nEnter to select · ↑/↓ to navigate · Esc to cancel\n";
        assert!(!approval("claude", &by("claude", own).unwrap()));
    }

    #[test]
    fn a_command_is_told_as_it_is_set_in_and_hides_no_character() {
        let python = |by_: &str| on(&approvals(&format!("python3 -c '\n  if x:\n  {by_}drop()'"))[0]).unwrap();
        assert!(python("    ").text.contains("\n    drop()'") && python("").text.contains("\ndrop()'"), "{:?}", python("    "));
        assert_eq!(visible("ls\n\tb \u{202e}x\u{200b}\r"), "ls\n\tb \\u{202e}x\\u{200b}\\u{d}");
    }

    #[test]
    fn enter_never_follows_a_number_into_the_next_approval() {
        for (a, b) in approvals("ls build").into_iter().zip(approvals("rm -rf build")).filter(|(a, _)| on(a).is_some_and(|a| !a.across)) {
            let (now, pressed) = (std::cell::RefCell::new(a), std::cell::RefCell::new(vec![]));
            // the number was the answer, and the next box stands there already
            answer("", 1, || now.borrow().clone(), |k: &[&str]| { now.replace(b.clone()); pressed.borrow_mut().push(k.join(" ")); Ok(()) }).unwrap();
            assert_eq!(pressed.borrow().len(), 1, "{:?}", pressed.borrow());
        }
    }

    #[test]
    fn an_approval_that_cannot_be_read_from_its_top_gets_one_key_at_most() {
        let (edge, options) = ("─".repeat(80), " ❯ 1. Yes\n   2. No\n\n Esc to cancel\n");
        // a banner in the command is no edge: what stands above it is still part of the question
        let banner = |first: &str| format!("{edge}\n Bash command\n\n {first}\n cat <<E\n {}\n done\n E\n\n Do you want to proceed?\n{options}", "─".repeat(40));
        let (one, other) = (on(&banner("ls build")).unwrap(), on(&banner("rm -rf build")).unwrap());
        assert!(one.drawn.starts_with("Bash command\nls build") && !still(&one, &other) && !unread("", &one), "{one:?}");
        // the top scrolled off: the command's end, or the edit's, is all there is
        let agy = |line: &str| format!("   {line}\n   {}\n   done\nRun this command?\n> 1. Yes, run command\n  2. No, cancel\n\n  ↑/↓ Navigate · enter Select · esc Skip\n", "─".repeat(40));
        let edit = |ask: &str| format!("  40 -    a\n  40 +    b\n Do you want to {ask}?\n{options}");
        let cut = banner("ls").split_once("cat").unwrap().1.to_string();
        for screen in [cut, format!("{edge}\n   done\n{}", agy("x")), agy("ls"), edit("proceed"), edit("make this edit to a.rs"), edit("create a.rs"), edit("overwrite a.rs")] {
            let a = on(&screen).unwrap();
            assert!(unread("", &a), "{a:?}");
            let pressed = std::cell::RefCell::new(vec![]);
            answer("", 1, || screen.clone(), |k: &[&str]| { pressed.borrow_mut().push(k.join(" ")); Ok(()) }).unwrap();
            assert_eq!(*pressed.borrow(), ["1"], "{screen}");
        }
        let whole = on(&format!("{edge}\n Edit file\n a.rs\n{}", edit("make this edit to a.rs"))).unwrap();
        assert!(!unread("", &whole), "{whole:?}");
        let [.., grok] = approvals("ls build");
        assert!(!unread("", &on(&grok).unwrap()) && unread("", &on(&grok.replace("›  Tidy up", "")).unwrap()));
        // opencode's own heading, not the one in the command under it
        let opencode = |first: &str| on(&approvals(&format!("{first}\n  ┃  △ Permission required\n  ┃  Allow once   Reject"))[3]).unwrap();
        assert_ne!(opencode("ls build"), opencode("rm -rf build"));
        let network = "  Do you want to approve network access to \"example.com\"?\n\n› 1. Yes, just this once (y)\n  2. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n";
        assert!(!unread("", &on(network).unwrap()), "{:?}", on(network));
    }

    #[test]
    fn enter_never_follows_the_cursor_into_the_next_question() {
        let side = approvals("ls build").into_iter().zip(approvals("rm -rf build")).find(|(a, _)| on(a).unwrap().across).unwrap();
        let trust = |folder: &str| format!("Accessing workspace:\n {folder}\n\n ❯ No, exit\n   Yes, I trust this folder\n\n Enter to confirm · Esc to cancel\n");
        for (n, (a, b)) in [(1, side), (1, (trust("/srv/a"), trust("/srv/b")))] {
            // the next one comes after the first look
            let (looks, pressed) = (std::cell::Cell::new(0), std::cell::RefCell::new(vec![]));
            let said = answer("", n, || { looks.set(looks.get() + 1); if looks.get() == 1 { a.clone() } else { b.clone() } }, |k: &[&str]| { pressed.borrow_mut().push(k.join(" ")); Ok(()) });
            assert!(said.is_err() && !pressed.borrow().contains(&"Enter".to_string()), "{:?}", pressed.borrow());
        }
    }

    #[test]
    fn answered_by_the_keys_said() {
        let trust = |sel: u64| format!(" Is this a project you trust?\n\n {} No, exit\n {} Yes, I trust this folder\n\n Enter to confirm · Esc to cancel\n", if sel == 1 { "❯" } else { " " }, if sel == 2 { "❯" } else { " " });
        let a = on(&trust(1)).unwrap();
        assert_eq!(keys(&a, 2), ["Down", "Enter"]);
        assert_eq!(keys(&on(&trust(2)).unwrap(), 1), ["Up", "Enter"]);
        let perm = " Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n";
        assert_eq!(keys(&on(perm).unwrap(), 2), ["2"]);
        // the cursor moved and seen there, then Enter: the screen follows the keys pressed
        let sel = std::cell::Cell::new(1u64);
        let pressed = std::cell::RefCell::new(vec![]);
        answer("", 2, || trust(sel.get()), |k: &[&str]| {
            if k == ["Down"] {
                sel.set(2);
            }
            pressed.borrow_mut().push(k.join(" "));
            Ok(())
        })
        .unwrap();
        assert_eq!(*pressed.borrow(), ["Down", "Enter"]);
        // an agent that draws the step late gets it once, and one that never draws it no Enter
        for (late, sent) in [(4, vec!["Down", "Enter"]), (usize::MAX, vec!["Down"])] {
            let (pressed, reads) = (std::cell::RefCell::new(vec![]), std::cell::Cell::new(0));
            let said = answer("", 2, || {
                if !pressed.borrow().is_empty() { reads.set(reads.get() + 1); }
                trust(if reads.get() > late { 2 } else { 1 })
            }, |k: &[&str]| {
                pressed.borrow_mut().push(k.join(" "));
                Ok(())
            });
            assert_eq!((said.is_ok(), pressed.into_inner()), (late == 4, sent.into_iter().map(String::from).collect()));
        }
        // its mark goes on by itself just before Enter: no Enter
        let (pressed, reads) = (std::cell::RefCell::new(vec![]), std::cell::Cell::new(0));
        assert!(answer("", 2, || {
            if !pressed.borrow().is_empty() { reads.set(reads.get() + 1); }
            trust(if reads.get() == 1 { 2 } else { 1 })
        }, |k: &[&str]| {
            pressed.borrow_mut().push(k.join(" "));
            Ok(())
        }).is_err());
        assert_eq!(pressed.into_inner(), ["Down"]);
        // claude takes the number: the question gone, no Enter after
        let pressed = std::cell::RefCell::new(vec![]);
        let gone = std::cell::Cell::new(false);
        answer("", 2, || if gone.get() { String::new() } else { perm.to_string() }, |k: &[&str]| {
            gone.set(true);
            pressed.borrow_mut().push(k.join(" "));
            Ok(())
        })
        .unwrap();
        assert_eq!(*pressed.borrow(), ["2"]);
    }

    #[test]
    fn groks_trust_of_a_folder_is_asked_however_its_keys_are_drawn() {
        for options in ["      y  Yes, proceed\n      n  No, quit", "      Yes, proceed                 y\n      No, quit                     n", "  y Yes, proceed   n No, quit"] {
            let screen = format!("   Do you trust the contents of this directory?\n        /private/tmp/shop\n   Grok Build may run or modify contents in this directory,\n       posing security risks.\n{options}\n\n   Enter or y to trust · n or Esc to quit\n\n                   Grok Build  2.0.25 [unified]\n");
            let a = by("grok", &screen).unwrap_or_else(|| panic!("{screen}"));
            assert_eq!((a.options, a.keys), (vec!["Yes, proceed".to_string(), "No, quit".into()], vec!["y".to_string(), "n".into()]), "{screen}");
            // quoted in what it said, with its box under it: no question
            assert_eq!(by("grok", &format!("{screen}\n  Hello.\n  ╭────╮\n  │ ❯  │\n  ╰── Grok 4.7 (high) ─╯\n  Shift+Tab:mode\n")), None);
        }
    }

    /// As seen at a fresh folder with grok 2.0.25: each key at the right, and no line of hints under them. It is no
    /// step's approval, so no rule answers it: a yes is the person's pick, which presses y.
    #[test]
    fn groks_trust_of_a_folder_is_known_without_its_hint() {
        let screen = "   Do you trust the contents of this directory?\n        /private/tmp/shop\n   Grok Build may run or modify contents in this directory,\n       posing security risks.\n      Yes, proceed                 y\n      No, quit                     n\n\n                         Grok Build  2.0.25 [unified]\n";
        let a = by("grok", screen).expect("the question");
        assert_eq!((a.text.as_str(), &a.keys), ("Do you trust the contents of this directory?", &vec!["y".to_string(), "n".into()]));
        assert!(!approval("grok", &a));
        let pressed = std::cell::RefCell::new(Vec::new());
        answer("grok", 1, || screen.into(), |k: &[&str]| { pressed.borrow_mut().push(k.join(" ")); Ok(()) }).unwrap();
        assert_eq!(*pressed.borrow(), ["y"]);
    }

    /// grok's docs: a plan with comments on it offers "approve w/ comments", and an empty plan the same keys.
    #[test]
    fn groks_plan_review_with_comments_is_asked() {
        let screen = "  │ No plan written yet                                                   │\n  │   a approve w/ comments  |  s request changes  |  c comment  |  q quit plan   │\n  ╰──────────╯\n\n  ╭──────────╮\n  │ ❯ Build anything     │\n  ╰───────── Grok 4.7 (high) · plan approval ─╯\n\n  c:comment  │  a:approve w/ comments  │  q:quit plan  │  Tab:prompt   [unified]\n";
        let a = on(screen).expect("the review");
        assert_eq!((a.text.as_str(), a.keys), (GROK_PLAN, vec!["a".to_string(), "q".into()]));
    }

    #[test]
    fn groks_plan_review_is_asked_and_never_while_its_prompt_would_take_the_key() {
        let screen = |under: &str| format!("  │5 No other files change.   │\n  │──────────│\n  │   a approve  |  s request changes  |  m build in ask  |  c comment  |  y copy plan  |  q quit plan   │\n  ╰──────────╯\n\n  ╭──────────╮\n  │ ❯ Build anything     │\n  ╰───────── Grok 4.7 (high) · plan approval ─╯\n\n  {under}   [unified]\n");
        let a = on(&screen("c:comment  │  y:copy plan  │  a:approve  │  q:quit plan  │  v:select  │  Tab:prompt")).expect("the review");
        assert_eq!((a.text.as_str(), a.keys, a.own.as_str()), (GROK_PLAN, vec!["a".to_string(), "q".into()], "s"));
        // a narrow pane wraps or clips the review's own bar of keys
        let narrow = screen("c:comment  │  a:approve").replace("  |  q quit plan", "").replace("a approve  |  ", "");
        assert_eq!(on(&narrow).expect("still the review").own, "s");
        let a = on(&screen("Tab:plan  │  Esc:back")).expect("its prompt in hand");
        assert_eq!((a.keys, a.own.as_str()), (vec!["Escape".to_string()], ""));
        assert_eq!(on(&screen("Shift+Tab:mode").replace("plan approval", "plan")), None);
    }
}
