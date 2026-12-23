//! A phone can follow the koala on the desktop without replacing the desktop's follower.
use crate::{agents, mux, readers, session};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

fn reported(agent: &str, pid: u32, hook: String) -> Option<String> {
    if !hook.is_empty() { return Some(hook); }
    if matches!(agent, "claude" | "grok" | "agy") { session::said_session(pid, agent) } else { None }
}

/// What an agent's hook or its process says it has open, whatever a mallee saw there before.
pub(crate) fn said(pane: &str, agent: &str, pid: u32) -> Option<String> { reported(agent, pid, mux::tagged(pane, "session")) }

pub(crate) fn identity(pane: &str, agent: &str, pid: u32) -> String {
    said(pane, agent, pid).unwrap_or_else(|| mux::last_conv(pane, agent))
}

/// The agent pinned there still runs, and nothing but its screen says whose conversation it has (pi, codex and opencode
/// without mallee's hooks): `matches` can't tell while no reply stands under the last message, for it works, or was stopped
/// before it said anything. It isn't gone for that. Whether it works; None: it is not so.
pub(crate) fn there_unsaid(t: &session::Target) -> Option<bool> {
    let (pid, _) = t.observing.as_ref()?;
    if t.terminal.is_some() || t.address().is_empty() || mux::last_conv(&t.pane, &t.agent) != t.address() || said(&t.pane, &t.agent, *pid).is_some() { return None; }
    let parent = t.opened.as_ref().map_or("", |p| p.parent.as_str());
    let p = mux::all_panes().into_iter().find(|p| p.id == t.pane && p.pid == *pid && p.agent == t.agent)?;
    (p.managed && p.parent == parent && p.stream.is_empty() && mux::alive(&p.id))
        .then(|| crate::sub::state(&p) == crate::sub::State::Working || t.agent == "pi" && pi_works(&crate::tmux::screen(&t.pane, "pi")))
}

/// pi's spinner over its box: "⠹ Working ~s".
// ponytail: read for that sentence alone. In `live::working` it would tell the list and the Inbox too that a pi without hooks
// works and is done: more than a sentence, and the notes say that they don't
fn pi_works(screen: &str) -> bool {
    let lines: Vec<_> = screen.lines().collect();
    let over = crate::tmux::editor("pi", &lines).map_or(0, |r| r.start.saturating_sub(1));
    lines[..over].iter().rev().map(|l| l.trim()).find(|l| !l.is_empty())
        .is_some_and(|l| l.starts_with(|c: char| ('\u{2800}'..='\u{28ff}').contains(&c)) && l.contains("Working"))
}

fn other_owns(panes: &[mux::Pane], t: &session::Target, id: &str) -> bool {
    panes.iter().any(|p| p.id != t.pane && p.agent == t.agent && (p.conv == id || p.agent_session == id))
}

/// Without a session hook a cached follower tag can outlive /new in Terminal. An
/// unclaimed newer conversation in the agent directory makes the destination ambiguous.
/// `stop`: no words go in, so a screen that says nothing of whose conversation it is will do, as in a long
/// reply whose message has scrolled off; one that shows another will not.
pub(crate) fn matches(t: &session::Target, pid: u32, stop: bool) -> bool {
    if let Some(id) = reported(&t.agent, pid, mux::tagged(&t.pane, "session")) { return id == t.address(); }
    let cached = mux::last_conv(&t.pane, &t.agent);
    if cached != t.address() { return false; }
    // a sub with no screen has nothing to draw a conversation on: its stream is its own
    if cached.is_empty() || t.opened.as_ref().is_some_and(|p| !p.stream.is_empty()) { return true; }
    let root = if t.folder.is_empty() {
        let Ok(dir) = crate::config_file("agent").canonicalize() else { return false };
        dir.to_string_lossy().into_owned()
    } else { t.folder.clone() };
    let threads = readers::list(&t.agent, std::slice::from_ref(&root));
    let Some(current) = threads.iter().find(|c| c.id == cached) else { return false };
    let panes = mux::panes(&root);
    let read = || crate::tmux::screen(&t.pane, &t.agent);
    let latest = readers::read_end(current, 32 * 1024);
    // a screen caught half drawn is looked at again
    let screen = session::settled(read, |screen| shown(&t.agent, screen, &latest).is_some());
    let shows = |c| shown(&t.agent, &screen, &readers::read_end(c, 32 * 1024));
    // opencode's screen holds one conversation alone: another is this pane's only if it is the one drawn there
    let others = threads.iter().filter(|c| c.id != cached && c.active >= current.active && !other_owns(&panes, t, &c.id));
    if others.into_iter().any(|c| t.agent != "opencode" || shows(c).is_some()) { return false; }
    // A hookless /new can replace the editor before there is a second file.
    match shown(&t.agent, &screen, &latest) {
        Some(Shown::End(end)) => !threads.iter().any(|c| c.id != cached && !other_owns(&panes, t, &c.id) && ends(c, &end)),
        shown => shown.is_some() || stop,
    }
}

/// Whether an agent that doesn't say its conversation shows another than this one on its screen, by its last message and reply,
/// as for words that go to it (`matches`). False where that can't be told.
// ponytail: one taken up by hand this moment (/resume) can still stand under the last one's words: without hooks nobody can tell
pub(crate) fn shows_another(p: &mux::Pane, c: &readers::Conversation) -> bool {
    let threads = readers::list(c.agent, std::slice::from_ref(&c.cwd));
    let Some(this) = threads.iter().find(|t| t.id == c.id) else { return false };
    let screen = crate::tmux::screen(&p.id, c.agent);
    let on = |t: &readers::Conversation| shown(c.agent, &screen, &readers::read_end(t, 32 * 1024));
    // what it shows was said there since it began
    let pid = p.terminal.as_ref().map_or(p.pid, |sh| sh.group).to_string();
    if on(this).is_some() { return false; }
    // a copy of another (pi's /clone and /fork) has that one's exchanges too, and shows them while it works on its own next
    let own: Vec<_> = readers::read(this).into_iter().filter(|t| t.kind == "asked").map(|t| t.text).collect();
    let copied = |t: &readers::Conversation| readers::read_end(t, 32 * 1024).iter().rfind(|t| t.kind == "asked").is_none_or(|t| own.contains(&t.text));
    threads.iter().filter(|t| t.id != c.id && crate::threads::may_have(t, &pid, false)).any(|t| match on(t) {
        Some(Shown::Exchange) => !copied(t),
        Some(Shown::End(end)) => !ends(this, &end) && !copied(t),
        None => false,
    })
}

/// What on a screen says whose conversation it is: its last message with the reply, or that message being scrolled
/// away, the end of the reply, in letters and digits.
#[derive(Debug, PartialEq)]
enum Shown { Exchange, End(String) }

fn letters(text: &str) -> String { text.chars().filter(|c| c.is_alphanumeric()).collect() }

/// Whether the last thing said in a conversation ends so.
fn ends(c: &readers::Conversation, end: &str) -> bool {
    // the list has a short reply whole
    if !c.said.ends_with('…') { return letters(&c.said).ends_with(end); }
    // ponytail: each other long one of the folder is read once, one by one; the list could keep its end
    static READ: std::sync::Mutex<Option<HashMap<(String, i64), String>>> = std::sync::Mutex::new(None);
    let key = (format!("{}:{}", c.agent, c.id), c.active);
    if let Some(said) = READ.lock().unwrap().get_or_insert_default().get(&key) { return said.ends_with(end); }
    let said = readers::read_end(c, 32 * 1024).iter().rfind(|t| t.kind == "said").map(|t| letters(&t.text));
    // one that could not be read may be the one
    let Some(said) = said else { return true };
    let same = said.ends_with(end);
    READ.lock().unwrap().get_or_insert_default().insert(key, said);
    same
}

/// The rows above the editor, when they are the end of this reply and enough of it to tell.
fn end_of(agent: &str, rows: &[&str], reply: &str) -> Option<String> {
    const ENOUGH: usize = 40;
    let mut rows = rows.iter().rev().filter(|r| !r.is_empty()).peekable();
    // "Build · Kimi K3.1 Pro · 3.0s · 109.5 tok/s", opencode's own under each reply
    let took = |p: &str| p.ends_with('s') && p.starts_with(|c: char| c.is_ascii_digit()) && p.chars().all(|c| c.is_ascii_digit() || ". hms".contains(c));
    if agent == "opencode" { rows.next_if(|r| r.split(" · ").skip(2).any(took)); }
    let whole = letters(reply);
    let mut left = whole.as_str();
    for row in rows {
        if command(row) || row.starts_with(['❯', '›', '┃']) { return None; }
        left = left.strip_suffix(letters(row).as_str())?;
        let end = &whole[left.len()..];
        if end.chars().count() >= ENOUGH { return Some(end.into()); }
    }
    None
}

/// A line that leaves the conversation above it.
fn command(line: &str) -> bool {
    matches!(line.split_whitespace().next(), Some("/new" | "/clear" | "/reset" | "/resume" | "/fork" | "/session"))
}

#[cfg(test)]
fn visible_exchange(agent: &str, screen: &str, turns: &[readers::Turn]) -> bool {
    shown(agent, screen, turns) == Some(Shown::Exchange)
}

/// opencode draws a notice ("Plugin failed") over the right of the conversation, a bar down each side of it: its rows
/// and the column it begins at. What it covers is not known, so a message that runs under it is still not matched.
/// ponytail: columns are counted in characters; a double-width one left of it moves that row's bars, and is refused
fn notice(lines: &[&str]) -> Option<(std::ops::Range<usize>, usize)> {
    let bars = |l: &str| {
        let l = l.trim_end().strip_suffix('┃')?;
        let left = l.rfind('┃')?;
        // the first bar of a row is a message's own
        (left > 0 && l[..left].ends_with(' ')).then(|| (l[..left].chars().count(), l.chars().count()))
    };
    let mut from = 0;
    while from < lines.len() {
        let Some(at) = bars(lines[from]) else { from += 1; continue };
        let len = lines[from..].iter().take_while(|l| bars(l) == Some(at)).count();
        // its text has an empty row above and below; its bars are far from the message's own
        if len >= 3 && at.0 >= 20 { return Some((from..from + len, at.0)); }
        from += len;
    }
    None
}

fn shown(agent: &str, screen: &str, turns: &[readers::Turn]) -> Option<Shown> {
    let asked = turns.iter().rposition(|t| t.kind == "asked");
    let answer = turns[asked.map_or(0, |n| n + 1)..].iter().find(|t| t.kind == "said");
    let lines: Vec<_> = screen.lines().collect();
    let end = crate::tmux::editor(agent, &lines).map_or(lines.len(), |r| r.start.saturating_sub(1));
    // Compare complete rows above the editor. A welcome banner or the pasted draft
    // is not a sent message. Pi can draw the user's row without a prompt marker.
    fn first(text: &str) -> &str { text.lines().map(str::trim).find(|s| !s.is_empty()).unwrap_or("") }
    // (none where only the end of a long turn was read)
    let question = asked.map_or("", |n| first(&turns[n].text));
    if asked.is_some() && question.is_empty() { return None; }
    let whole = |text: &str| text.split_whitespace().collect::<String>();
    // its first line in letters and digits, for markdown is drawn otherwise; one with none (an emoji) as it is
    let reply = answer.map(|t| t.text.lines().filter(|l| !l.trim_start().starts_with("```")).map(letters).find(|l| !l.is_empty()));
    let bare = !matches!(reply, Some(None));
    let reply = reply.map(|l| l.unwrap_or_else(|| whole(first(&answer.expect("said").text))));
    let question = whole(question);
    // How many of these rows draw the line, a long one being wrapped.
    fn drawn(rows: &[&str], line: &str, key: impl Fn(&str) -> String) -> Option<usize> {
        let mut so_far = String::new();
        for (i, row) in rows.iter().enumerate() {
            so_far += &key(row);
            if !line.is_empty() && so_far == line { return Some(i + 1); }
            if !line.starts_with(&so_far) { return None; }
        }
        None
    }
    let opencode = agent == "opencode";
    // it draws a sidebar right of the conversation, which is as wide as its box's foot
    // ponytail: counted in characters; double-width ones beside a sidebar keep some of it, and are refused
    let foot = lines.iter().rfind(|l| opencode && l.trim_start().starts_with("╹▀▀")).map_or(usize::MAX, |l| l.trim_end().chars().count());
    let over = if opencode { notice(&lines[..end]) } else { None };
    let lines: Vec<&str> = lines[..end].iter().enumerate().map(|(n, l)| {
        // words up to the notice's edge may go on under it: that row is left as it is, and matches nothing
        let clear = |at: usize| l.chars().take(at).skip(at.saturating_sub(2)).all(|c| c == ' ');
        let wide = over.as_ref().filter(|(rows, at)| rows.contains(&n) && clear(*at)).map_or(foot, |(_, at)| foot.min(*at));
        l.char_indices().nth(wide).map_or(*l, |(at, _)| &l[..at]).trim()
    }).collect();
    let (mut seen, mut matched, mut ever, mut i) = (false, false, false, 0);
    while i < lines.len() {
        // rows that belong together: up to an empty one, or all of a box's
        let boxed = lines[i].starts_with('┃');
        let len = lines[i..].iter().take_while(|l| if boxed { l.starts_with('┃') } else { !l.is_empty() }).count();
        let marked = lines[i].starts_with(['❯', '›', '>', '┃']);
        let rows: Vec<&str> = lines[i..i + len].iter().enumerate()
            .map(|(n, l)| if boxed || n == 0 { l.trim_start_matches(['❯', '›', '>', '┃']).trim() } else { l }).collect();
        if len == 0 { i += 1; continue; }
        if rows.iter().find(|r| !r.is_empty()).is_some_and(|r| command(r)) {
            (seen, matched) = (false, false);
            i += if boxed { len } else { 1 };
        } else if marked {
            let asked = drawn(&rows, &question, whole);
            // opencode's screen holds one conversation alone, and what a tool printed stands in a box as well
            if asked.is_some() || !opencode { (seen, matched) = (asked.is_some(), asked.is_some() && reply.is_none()); }
            i += if boxed { len } else { asked.unwrap_or(1) };
        } else if seen && let Some(n) = reply.as_ref().and_then(|r| drawn(&rows, r, |row| if bare { letters(row) } else { whole(row.trim_start_matches(['⏺', '•', '●'])) })) {
            matched = true;
            i += n;
        } else if let Some(n) = drawn(&rows, &question, whole) {
            seen = true;
            i += n;
        } else { i += 1; }
        ever |= seen;
    }
    if matched { return Some(Shown::Exchange); }
    let last = turns.last().filter(|t| !ever && t.kind == "said")?;
    end_of(agent, &lines, &last.text).map(Shown::End)
}

#[test]
fn pi_works_while_its_spinner_stands_over_its_box() {
    let screen = |over: &str| format!("> Fix it\n\n{over}\n────────\n \n────────\n0.0%/1.0M (auto)   gemini-4-neon • xhigh");
    for works in ["⠹ Working ~s", "⣻ Working...\n"] { assert!(pi_works(&screen(works)), "{works}"); }
    for rests in ["Done.", "Working on it, I wrote.", "⠹ Working ~s\n\nDone."] { assert!(!pi_works(&screen(rests)), "{rests}"); }
    assert!(!pi_works("⠹ Working ~s"), "no box of its own there");
}

#[test]
fn a_banner_or_draft_does_not_identify_a_conversation_without_hooks() {
    let turn = |kind: &str, text: &str| readers::Turn { kind: kind.into(), text: text.into(), ..Default::default() };
    let history = [turn("asked", "New session"), turn("said", "Hello!")];
    let visible = |screen| visible_exchange("pi", screen, &history);
    assert!(visible("> New session\nHello!\n────────\n \n────────"));
    assert!(!visible("New session\n────────\n \n────────"));
    assert!(!visible("New session\n────────\nHello!\n────────"));
    assert!(!visible("> New session\nHello!\n> /new\n────────\n \n────────"));
    assert!(!visible("> New session\nHello!\n/new\n────────\n \n────────"));
    assert!(!visible("> New session\nHello!\n/resume other\n────────\n \n────────"));
    assert!(visible("/new\n> New session\nHello!\n────────\n \n────────"));
    assert!(!visible_exchange("pi", "New session\n────────\n \n────────", &history[..1]));
}

#[test]
fn a_long_message_and_opencodes_box_identify_their_conversation() {
    let turn = |kind: &str, text: &str| readers::Turn { kind: kind.into(), text: text.into(), ..Default::default() };
    let words = "This is a check of a phone app. Never edit files and never run git. Reply with just the word READY and use no tool.";
    let history = [turn("asked", words), turn("said", "READY")];
    let other = [turn("asked", "Phone app check"), turn("said", "READY")];
    // opencode 2.5 itself, with its tabs and its sidebar
    let real = include_str!("testdata/opencode-reply.screen");
    assert!(visible_exchange("opencode", real, &history));
    assert!(!visible_exchange("opencode", real, &other), "its title is no message");
    assert!(!visible_exchange("opencode", real, &[turn("asked", words), turn("said", "NOT READY")]));
    let open = |above: &str, draft: &str| format!("{above}\n\n  ┃\n  ┃  {draft}\n  ┃\n  ┃  Build · Kimi\n  ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀\n");
    let asked = "  ┃\n  ┃  This is a check of a phone app. Never edit files and\n  ┃  never run git. Reply with just the word READY and use no\n  ┃  tool.\n  ┃\n";
    let seen = |above: &str, draft: &str| visible_exchange("opencode", &open(above, draft), &history);
    assert!(seen(&format!("{asked}\n     READY"), ""));
    assert!(seen(&format!("{asked}\n  ┃  # Lists files\n  ┃  $ ls\n\n     READY\n\n  ┃  $ pwd"), ""), "a tool's box is no message");
    assert!(!seen(asked, ""), "its reply is not there");
    assert!(!seen("     READY", words), "a draft");
    assert!(!seen(&format!("{asked}\n     READY\n\n  ┃  /new"), ""));
    assert!(!seen("  ┃  Something else\n\n     READY", ""));
    assert!(!visible_exchange("opencode", &open("  ┃  hi\n  ┃  READY", ""), &[turn("asked", "hi"), turn("said", "READY")]), "of the message itself");
    // opencode 2.5's notice, drawn over the right of the conversation and past it
    let noticed = |screen: &str, at: usize| {
        let text = ["", "Plugin failed: ~/.config/opencode/      › Open plugins", "plugins/state.js", "", "Run /plugins to view details.", ""];
        screen.lines().enumerate().map(|(n, l)| match n.checked_sub(1).and_then(|n| text.get(n)) {
            Some(t) => format!("{:<at$}┃  {t:<56}┃\n", l.chars().take(at).collect::<String>()),
            None => format!("{l}\n"),
        }).collect::<String>()
    };
    let covered = noticed(real, 138);
    assert!(covered.contains("no tool.") && covered.contains("Plugin failed"));
    assert!(visible_exchange("opencode", &covered, &history), "a notice beside the message");
    assert!(!visible_exchange("opencode", &covered, &other) && !visible_exchange("opencode", &covered, &[turn("asked", words), turn("said", "NOT READY")]));
    assert!(!visible_exchange("opencode", &noticed(real, 60), &history), "one over the message hides whose it is");
    for at in 40..100 {
        let left = words[..at - 5].trim_end();
        assert!(!visible_exchange("opencode", &noticed(real, at), &[turn("asked", left), turn("said", "READY")]), "nor is what is left of it a message: {left}");
    }
    // the others wrap it with no mark on the rows after the first
    let visible = |screen: &str| visible_exchange("pi", &format!("{screen}\n────────\n \n────────"), &history);
    let wrapped = "This is a check of a phone app. Never edit files and\n  never run git. Reply with just the word READY and use no\n  tool.";
    assert!(visible(&format!("> {wrapped}\nREADY")) && visible(&format!(" {wrapped}\n\n READY")));
    assert!(!visible(&format!("> {wrapped}")) && !visible(&format!("> {wrapped}\nREADY\n> /new")) && !visible(&format!("> {wrapped}\nREADY\n> Next")));
    assert!(!visible("> This is a check of a phone app. Never edit files and\nREADY"), "a part of it");
}

#[test]
fn a_reply_that_opens_with_markdown_is_known_as_it_is_drawn() {
    let turn = |kind: &str, text: &str| readers::Turn { kind: kind.into(), text: text.into(), ..Default::default() };
    let seen = |reply: &str, drawn: &str| visible_exchange("pi", &format!("> Fix it\n\n{drawn}\n────────\n \n────────"), &[turn("asked", "Fix it"), turn("said", reply)]);
    assert!(seen("## What **changed**\n\nOne file.", "What changed\n\nOne file."));
    assert!(seen("**Done.** See `a.rs`", "• Done. See a.rs") && seen("```\ncargo test\n```", "cargo test") && seen("👍", "• 👍"));
    assert!(!seen("## What **changed**", "What else changed") && !seen("**Done.**", "Not done.") && !seen("👍", "👎"));
    assert!(!visible_exchange("pi", "Done.\n────────\n \n────────", &[turn("asked", "Fix it"), turn("said", "**Done.**")]), "a short one alone");
}

#[test]
fn the_end_of_a_long_reply_identifies_its_conversation() {
    let turn = |kind: &str, text: &str| readers::Turn { kind: kind.into(), text: text.into(), ..Default::default() };
    let ones = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];
    let tens = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    let below = |n: usize| if n < 20 { ones[n - 1].to_string() } else if n % 10 == 0 { tens[n / 10 - 2].into() } else { format!("{}-{}", tens[n / 10 - 2], ones[n % 10 - 1]) };
    let count = (1..=120).map(|n| match n { 100 => "one hundred".into(), 101.. => format!("one hundred {}", below(n - 100)), _ => below(n) }).collect::<Vec<_>>().join("\n");
    let history = [turn("asked", "Count to one hundred twenty"), turn("said", &count)];
    // opencode 2.5 itself, 120 lines written
    let real = include_str!("testdata/opencode-long.screen");
    let Some(Shown::End(end)) = shown("opencode", real, &history) else { panic!("its own end") };
    assert!(end.chars().count() >= 40 && letters(&count).ends_with(&end), "{end}");
    let refused = |screen: &str, turns: &[readers::Turn]| assert_eq!(shown("opencode", screen, turns), None);
    refused(&real.replace("one hundred nineteen", "one hundred ninety"), &history);
    refused(&real.replace("     Build · Kimi", "  ┃  /new\n\n     Build · Kimi"), &history);
    for after in ["/new", "/clear", "  ┃  Something else", "Ask anything"] { refused(&real.replace("one hundred twenty\n", &format!("one hundred twenty\n\n{after}\n")), &history); }
    // more was said or asked since
    refused(real, &[&history[..], &[turn("asked", "And back")]].concat());
    refused(real, &[&history[..], &[turn("said", "Done.")]].concat());
    // a short reply is common to many: with its message or not at all; and a draft is no reply
    let screen = |above: &str, draft: &str| format!("{above}\n────────\n{draft}\n────────");
    let done = [turn("asked", "Fix it"), turn("said", "Done.")];
    assert_eq!(shown("pi", &screen("Done.", " "), &done), None);
    assert_eq!(shown("pi", &screen("> Fix it\nDone.", " "), &done), Some(Shown::Exchange));
    let long = "The **tank** holds `40` litres, so water the beds twice a week and check the tap.";
    let drawn = "holds 40 litres, so water the beds twice\n a week and check the tap.";
    let told = [turn("asked", "How often?"), turn("said", long)];
    for agent in ["pi", "codex"] {
        assert!(matches!(shown(agent, &screen(drawn, " "), &told), Some(Shown::End(_))), "{agent}");
        assert_eq!(shown(agent, &screen("", drawn), &told), None, "{agent}: a draft");
    }
    assert_eq!(shown("pi", &screen(&format!("How often?\n{drawn}"), " "), &told), None, "its message is there, with another reply");
    // another thread that ends the same, its reply whole in the list or not read
    let other = |said: &str| readers::Conversation { agent: "pi", id: "other".into(), said: said.into(), ..Default::default() };
    let Some(Shown::End(end)) = shown("pi", &screen(drawn, " "), &told) else { panic!() };
    assert!(ends(&other(&format!("Yes. {long}")), &end) && !ends(&other("Done."), &end));
    assert!(ends(&other("Yes. The tank…"), &end), "one that cannot be read may be it");
}

// Legacy clients publish a follower instead of holding a phone lease. Serialize that claim
// with a sessions client acquiring the lease and checking for a non-desktop follower.
pub(crate) fn claim(pane: &str, project: Option<&std::path::Path>, phone: bool) -> Result<bool, String> {
    let _lease = if phone {
        let Some(lock) = mux::pane_lock(pane, "phone")? else { return Ok(false) };
        Some(lock)
    } else { None };
    mux::claim(pane, project)
}

/// The UI and the agents are on different tmux servers. Match the follower to its
/// actual UI pane. Session activity records input; window activity includes redraws.
pub(crate) fn desktops() -> HashMap<String, (bool, u64)> {
    let mut found = HashMap::new();
    if mux::under() != mallee_mux::Mux::Tmux { return found; }
    let socket = PathBuf::from(mallee_mux::tmux::socket());
    let Some(parent) = socket.parent() else { return found };
    let dir = if let Some(tmp) = std::env::var_os("TMUX_TMPDIR").filter(|v| !v.is_empty()) {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = socket.metadata() else { return found };
        PathBuf::from(tmp).join(format!("tmux-{}", meta.uid()))
    } else {
        parent.to_owned()
    };
    let Ok(files) = std::fs::read_dir(dir) else { return found };
    use std::os::unix::fs::FileTypeExt;
    let sockets: Vec<_> = files.flatten().filter(|f| f.file_name().to_string_lossy().starts_with("mallee-ui-")
        && f.file_type().is_ok_and(|t| t.is_socket())).collect();
    // Separate UI servers, including sockets left by earlier desktops, can be numerous.
    for group in sockets.chunks(4) {
        use std::process::Stdio;
        let scans: Vec<_> = group.iter().filter_map(|entry| Command::new("tmux").arg("-S").arg(entry.path())
            .args(["list-panes", "-a", "-F", "#{pane_pid} #{pane_current_command} #{session_attached} #{window_active} #{pane_active} #{session_activity}"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()).collect();
        for scan in scans {
            let Ok(output) = scan.wait_with_output() else { continue };
            for row in String::from_utf8_lossy(&output.stdout).lines() {
                if let [pid, "mallee", attached, window, pane, at] = row.split_whitespace().collect::<Vec<_>>()[..] {
                    found.insert(pid.to_owned(), (attached != "0" && window == "1" && pane == "1", at.parse().unwrap_or(0)));
                }
            }
        }
    }
    found
}

pub(crate) fn main_agent(p: &mux::Pane) -> bool {
    p.managed && p.parent.is_empty() && p.pid != 0 && agents::AGENTS.contains(&p.agent.as_str())
        && mux::alive(&p.id)
}

pub(crate) fn current<'a>(panes: &'a [mux::Pane], agent: Option<&str>) -> Option<&'a mux::Pane> {
    if !panes.iter().any(|p| !p.follower.is_empty() && p.parent.is_empty()) { return None; }
    let visible = desktops();
    panes.iter().filter(|p| agent.is_none_or(|a| a == p.agent) && visible.get(&p.follower).is_some_and(|(active, _)| *active) && main_agent(p))
        .max_by_key(|p| (visible[&p.follower].1, p.window))
}

/// A pane survives /resume and a tmux server can recycle a pane number.
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
pub(crate) struct Target {
    pub pane: String,
    pub pid: u32,
    pub agent: String,
    pub conv: String,
}

impl Target {
    pub fn of(p: &mux::Pane) -> Self {
        let conv = reported(&p.agent, p.pid, p.agent_session.clone()).unwrap_or_else(|| p.conv.clone());
        Self { pane: p.id.clone(), pid: p.pid, agent: p.agent.clone(), conv }
    }

    pub fn selected(s: &session::Session) -> Option<Self> {
        let t = s.target();
        if t.pane.is_empty() { return None; }
        let conv = t.address().to_owned();
        Some(Self { pane: t.pane, pid: t.observing?.0, agent: t.agent, conv })
    }
}

/// The first line of what was said, cut for a row.
pub(crate) fn short(s: &str) -> String {
    s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(180).collect()
}

/// What a koala's thread is called by what it was first asked: never a command or a handoff.
pub(crate) fn title(asked: &str) -> String {
    let request = asked.trim().trim_start_matches("/goal ").trim();
    if request.starts_with('/') || crate::handoff::is_handoff(request) { String::new() } else { short(request) }
}

/// Home is the agent directory's top-level panes only. Don't send the worktree inbox
/// or enumerate saved conversations, including those of subs in this same directory.
pub(crate) fn snapshot(root: &str) -> Value {
    let panes = mux::panes(root);
    let current = current(&panes, None);
    let mut rows = Vec::new();
    for p in panes.iter().filter(|p| main_agent(p)) {
        let target = Target::of(p);
        let screen = mux::capture(&p.id);
        let detail = session::detail_of(&p.agent, &screen);
        let mut model = p.model.clone();
        let (mut title, mut last) = (String::new(), String::new());
        if !target.conv.is_empty() && let Some(mut c) = readers::find(Some(&p.agent), &[root.to_owned()], &target.conv) {
            if c.agent == "claude" { readers::claude::refresh(&mut c); }
            title = self::title(&c.asked);
            last = short(&c.said);
            if !c.model.is_empty() { model = c.model; }
        }
        let waiting = detail.sign_in || detail.asks.is_some() || (p.state == "asks" && !session::asks_but_works(&p.agent, &screen));
        // on one row, and seen to be cut
        let asked = detail.asks.as_ref().map(|a| crate::sub::on_one_row(&a.text))
            .map(|all| if all.chars().count() > 180 { all.chars().take(179).chain(['…']).collect() } else { all });
        let doing = if detail.sign_in { "Sign in on the machine" }
            else if let Some(asked) = &asked { asked }
            else if !detail.doing.is_empty() { &detail.doing }
            else if !detail.said.is_empty() { &detail.said }
            else { &last };
        rows.push(json!({"target": target, "model": model, "effort": p.effort,
            "title": title, "doing": short(doing), "busy": detail.working || p.state == "busy",
            "waiting": waiting, "current": current.is_some_and(|c| c.id == p.id)}));
    }
    json!({"event": "koalas", "koalas": rows})
}
