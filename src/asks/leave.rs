//! What an agent asks leave for: the exact command, and which answers are for this one time only. A phone
//! approves by these, so both are said only when they are known, in each agent's own words as it ships them.
use super::{Asks, own_key};
use crate::readers::Turn;

/// Its words without the key drawn after them ("Yes, proceed (y)").
fn label(option: &str) -> &str {
    let option = option.trim();
    match option.rsplit_once(" (") {
        Some((words, key)) if key.strip_suffix(')').is_some_and(|k| (1..=3).contains(&k.len())) => words.trim_end(),
        _ => option,
    }
}

/// The options, from 1, that mean this one time only and no. None where the words are not known to: one that
/// also lets later runs through (always, don't ask again, this session or turn, a folder, a prefix) never is.
/// pi has no approval of its own: its extensions word theirs as they like.
pub(crate) fn once_and_deny(agent: &str, a: &Asks) -> (Option<usize>, Option<usize>) {
    let question = a.text.lines().last().unwrap_or("").trim();
    let asks = |starts: &[&str]| starts.iter().any(|s| question.starts_with(s) || a.text.starts_with(s));
    let (known, once, deny, deny_starts): (bool, &[&str], &[&str], &[&str]) = match agent {
        // its "Yes" is also how it keeps an API key or trusts a server: only under a tool's own question
        "claude" => (asks(&["Do you want to proceed?", "Do you want to make this edit", "Do you want to create ", "Do you want to overwrite ",
            "Do you want to allow Claude to ", "Allow it? "]) && own_key(a, agent).is_none(), &["Yes"], &["No"], &["No, and tell Claude"]),
        "codex" => (true, if asks(&["Would you like to "]) { &["Yes, proceed", "Yes, just this once"] } else { &["Yes, just this once"] },
            &["No, continue without running it"], &["No, and tell Codex"]),
        "agy" => (true, &["Yes, allow once", "Allow once"], &["No, deny access"], &["No, and tell "]),
        // its "Yes, proceed" also trusts a folder
        "grok" => (asks(&["grok asks to"]), &["Yes, proceed", "Yes, allow once", "Allow once"], &["Reject"], &["No, reject"]),
        "opencode" => (asks(&["Allow "]), &["Allow once"], &["Reject"], &[]),
        _ => (false, &[], &[], &[]),
    };
    if !known || !a.tabs.is_empty() || !a.ticked.is_empty() { return (None, None); }
    let find = |is: &dyn Fn(&str) -> bool| a.options.iter().position(|o| is(label(o))).map(|i| i + 1);
    (find(&|o| once.contains(&o)), find(&|o| deny.contains(&o) || deny_starts.iter().any(|s| o.starts_with(s))))
}

/// The lines of the command an approval shows, as its box draws them: perhaps wrapped, cut, or with words after.
/// False with them: claude's box is taller than the screen, so they begin somewhere inside it.
fn drawn(agent: &str, screen: &str) -> (Vec<String>, bool) {
    let lines: Vec<&str> = screen.lines().map(|l| l.trim_matches([' ', '┃'])).collect();
    let after = |is: &dyn Fn(&str) -> bool| lines.iter().rposition(|l| is(l)).map(|i| &lines[i + 1..]);
    let mut top = true;
    let body: Vec<&str> = match agent {
        "claude" => {
            let box_ = after(&|l| l == "Bash command").unwrap_or_else(|| {
                top = false;
                let proceed = lines.iter().rposition(|l| l.starts_with("Do you want to proceed?"));
                proceed.map_or(&[][..], |i| &lines[..=i])
            });
            box_.iter().copied().take_while(|l| !l.starts_with("Do you want to ")).collect()
        }
        "codex" | "opencode" => {
            let box_ = if agent == "codex" { after(&|l| l.ends_with("run the following command?")) } else { after(&|l| l.contains("Permission required")) };
            let option = |l: &str| l.contains("Allow once") || l.trim_start_matches(['›', ' ']).starts_with("1. ");
            box_.unwrap_or_default().iter().copied().skip_while(|l| !l.starts_with("$ ")).take_while(|l| !option(l)).enumerate()
                .map(|(i, l)| if i == 0 { &l[2..] } else { l }).collect()
        }
        "grok" => after(&|l| l.starts_with('›')).unwrap_or_default().iter().take_while(|l| l.starts_with('│')).map(|l| l.trim_start_matches('│')).collect(),
        _ => vec![],
    };
    (body.into_iter().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect(), top)
}

fn squeezed(s: &str) -> String { s.split_whitespace().collect() }

/// The calls the transcript has no result of yet, the newest first.
fn waiting<'a>(turns: impl DoubleEndedIterator<Item = &'a Turn>) -> impl Iterator<Item = &'a Turn> {
    turns.rev().take_while(|t| t.kind != "asked").filter(|t| t.kind == "tool" && matches!(t.status.as_str(), "" | "running"))
}

/// The command an approval on `screen` is for, and whether that is all of it: only one its transcript has
/// waiting, that is what the screen shows as far as it shows it. Else what the screen shows, which may be cut.
pub(crate) fn command<'a>(agent: &str, screen: &str, turns: impl DoubleEndedIterator<Item = &'a Turn>) -> Option<(String, bool)> {
    let (drawn, top) = drawn(agent, screen);
    if drawn.is_empty() { return None; }
    let mut shown = String::new();
    let ends: Vec<String> = drawn.iter().map(|l| { shown += &squeezed(l); shown.clone() }).collect();
    let is = |command: &str| {
        let all = squeezed(command);
        if all.is_empty() { return false; }
        // its end, then perhaps the agent's words for it; a few letters would be the end of many
        if !top { return ends.iter().any(|e| e.len() >= 40 && all.ends_with(e.as_str())); }
        if ends.contains(&all) { return true; }
        // codex's scripts of several commands are read as one, joined by "; ": no command it asks about
        if let Some(cut) = ends.iter().find_map(|e| e.strip_suffix('…')) { return all.starts_with(cut) && (agent != "codex" || !command.contains("; ")); }
        all.starts_with(&shown) && command.match_indices('\n').any(|(i, _)| squeezed(&command[..i]) == shown)
    };
    let mut found: Vec<&str> = waiting(turns).filter(|t| !t.note.is_empty()).filter_map(Turn::shell_command).filter(|c| is(c)).collect();
    found.sort_unstable();
    found.dedup();
    match found[..] {
        [one] => Some((one.to_owned(), true)),
        // a box with no top may not be a command's at all
        _ => top.then(|| (drawn.join("\n"), false)),
    }
}

/// Whether all an approval without a command is for is known: the file, by the one call waiting that is of
/// the file it names. Of other tools a turn does not keep what they were given.
pub(crate) fn file_known<'a>(text: &str, turns: impl DoubleEndedIterator<Item = &'a Turn>) -> bool {
    let named = |file: &str| {
        let name = file.rsplit('/').next().unwrap_or(file);
        !name.is_empty() && text.split_whitespace().any(|w| {
            let w = w.trim_end_matches(['?', ':', ',']);
            w.rsplit('/').next() == Some(name)
        })
    };
    let mut files: Vec<&[String]> = waiting(turns).map(|t| if t.files.is_empty() { std::slice::from_ref(&t.file) } else { &t.files[..] })
        .filter(|f| f.iter().all(|f| named(f))).collect();
    files.sort_unstable();
    files.dedup();
    files.len() == 1
}

/// Whether `text` says all a request gives its tool.
pub(crate) fn said_whole(text: &str, input: &serde_json::Value) -> bool {
    use serde_json::Value;
    match input {
        Value::Object(o) => !o.is_empty() && o.values().all(|v| said_whole(text, v)),
        Value::String(s) => !s.is_empty() && text.contains(s.as_str()),
        // a number or a switch says nothing without its name
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(text: &str, options: &[&str]) -> Asks {
        Asks { text: text.into(), options: options.iter().map(|o| o.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn once_is_only_ever_this_one_run() {
        let bash = "Bash command\nrm -rf build\nDo you want to proceed?";
        for (agent, text, options, want) in [
            ("claude", bash, &["Yes", "Yes, and don't ask again for rm commands in /src/shop", "No, and tell Claude what to do differently (esc)"][..], (Some(1), Some(3))),
            ("claude", bash, &["Yes, and don't ask again", "Yes", "No"], (Some(2), Some(3))),
            ("claude", bash, &["Yes, for this session", "No"], (None, Some(2))),
            ("claude", "Do you want to make this edit to a.rs?", &["Yes", "Yes, allow all edits during this session (shift+tab)", "No"], (Some(1), Some(3))),
            ("claude", "Allow it? Bash rm -rf build", &["Yes", "No"], (Some(1), Some(2))),
            ("claude", "Do you want to use this API key?", &["Yes", "No (recommended)"], (None, None)),
            ("codex", "Would you like to run the following command?", &["Yes, proceed (y)", "Yes, and don't ask again for commands that start with `rm` (p)", "No, and tell Codex what to do differently (esc)"], (Some(1), Some(3))),
            ("codex", "Would you like to run the following command?", &["Yes, and don't ask again for this command in this session (a)", "No, continue without running it (d)"], (None, Some(2))),
            ("codex", "Do you want to approve access to example.com?", &["Yes, just this once (y)", "Yes, and allow this host for this conversation (a)", "Yes, and allow this host in the future (p)", "No, and tell Codex what to do differently (esc)"], (Some(1), Some(4))),
            ("codex", "Would you like to grant these permissions?", &["Yes, grant these permissions for this turn (y)", "Yes, grant these permissions for this session (a)", "No, continue without permissions (n)"], (None, None)),
            ("agy", "Run this command?", &["Yes, allow once", "Yes, allow for this conversation", "Yes, and always allow for commands that start with 'rm' (Persist to settings)", "No, and tell agy what to do differently"], (Some(1), Some(4))),
            ("agy", "Run this command?", &["Yes, and always allow in this conversation for commands that start with 'rm'", "No, and always deny for commands that start with 'rm' in this conversation"], (None, None)),
            ("opencode", "Allow $ ls -la?", &["Allow once", "Always allow", "Reject"], (Some(1), Some(3))),
            ("opencode", "Allow $ ls -la?", &["Always allow", "Reject"], (None, Some(2))),
            ("grok", "grok asks to: Remove build", &["Yes, proceed", "No, reject (type to add feedback)"], (Some(1), Some(2))),
            ("grok", "grok asks to: Remove build", &["Always allow: rm", "Always allow on all sessions", "Reject"], (None, Some(3))),
            ("grok", "Do you trust the contents of this directory?", &["Yes, proceed", "No, quit"], (None, None)),
            ("pi", "Allow bash?", &["Yes", "Allow once", "No"], (None, None)),
            // words nobody has read
            ("claude", bash, &["Sure", "Nope"], (None, None)),
            ("codex", "Would you like to run the following command?", &["Yes", "No"], (None, None)),
            ("someone", bash, &["Yes", "No"], (None, None)),
        ] {
            assert_eq!(once_and_deny(agent, &asks(text, options)), want, "{agent} {options:?}");
        }
        // a question of claude's own, that offers words of your own, is no permission
        assert_eq!(once_and_deny("claude", &asks("Do you want to proceed?", &["Yes", "No", "Type something."])).0, None);
    }

    #[test]
    fn a_command_is_whole_only_from_the_transcript_and_only_the_one_shown() {
        let call = |cmd: &str, status: &str| Turn { kind: "tool".into(), text: "Ran it".into(), note: cmd.into(), status: status.into(), ..Default::default() };
        let long = format!("cargo test \\\n  --workspace {}", "x".repeat(300));
        let claude = |shown: &str| format!("⏺ Working\n Bash command\n\n   {shown}\n   Runs it\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n");
        // all of it shown, wrapped, with the agent's words for it after
        assert_eq!(command("claude", &claude("rm -rf\n   build"), [call("rm -rf build", "")].iter()), Some(("rm -rf build".into(), true)));
        let cut = " Bash command\n\n   cargo test \\\n     --workspace xxx…\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n";
        assert_eq!(command("claude", cut, [call(&long, "")].iter()), Some((long.clone(), true)));
        // clipped on the screen and not in the transcript yet; two that begin alike; one that ran already
        let clipped = |turns: &[Turn]| { let c = command("claude", cut, turns.iter()).unwrap(); assert!(c.0.starts_with("cargo test") && !c.1, "{c:?}"); };
        clipped(&[]);
        clipped(&[call(&long, ""), call(&format!("{long} && rm -rf /"), "")]);
        clipped(&[call(&long, "ok")]);
        clipped(&[call(&long, ""), Turn { kind: "asked".into(), ..Default::default() }]);
        // another command waiting whose words only begin the one shown
        assert!(!command("claude", &claude("ls -la /etc"), [call("ls", "")].iter()).unwrap().1);
        for (agent, screen) in [
            ("codex", "  Would you like to run the following command?\n\n  Reason: tidy up\n\n  $ rm -rf build\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n"),
            ("opencode", "  ┃  △ Permission required\n  ┃\n  ┃  $ rm -rf build\n  ┃\n  ┃   Allow once   Always allow   Reject    enter confirm\n"),
        ] {
            assert_eq!(command(agent, screen, [call("rm -rf build", "")].iter()), Some(("rm -rf build".into(), true)), "{agent}");
            assert_eq!(command(agent, screen, [].iter()), Some(("rm -rf build".into(), false)), "{agent}");
        }
        // grok's transcript keeps a title, not the command: never whole
        let grok = "  ┃  ›  Tidy up\n  ┃  │ rm -rf build\n  ┃  Auto-review can't approve this.\n  ┃  2 (●) Yes, proceed\n";
        assert_eq!(command("grok", grok, [call("", "")].iter()), Some(("rm -rf build".into(), false)));
        // codex's script of two commands, read as one: neither is the one asked about
        let codex = "  Would you like to run the following command?\n\n  $ ls\n\n› 1. Yes, proceed (y)\n";
        assert_eq!(command("codex", codex, [call("ls; rm -rf build", "")].iter()), Some(("ls".into(), false)));
        assert_eq!(command("claude", "Do you want to make this edit to a.rs?\n❯ 1. Yes", [call("ls", "")].iter()), None);
    }

    #[test]
    fn a_command_longer_than_the_screen_comes_whole() {
        let call = |cmd: &str| Turn { kind: "tool".into(), text: "Ran it".into(), note: cmd.into(), ..Default::default() };
        let lines: String = (1..=200).map(|n| format!("echo step {n} of the long one\n")).collect();
        let long = format!("printf '%s' {}", (0..2900).map(|n| format!("w{n:05} ")).collect::<String>());
        assert!(long.len() > 20_000);
        for cmd in [&lines, &long] {
            // as an 80 by 24 screen has it: the box's end, wrapped
            let mut rows: Vec<String> = cmd.lines().flat_map(|l| l.as_bytes().chunks(74).map(|c| format!("   {}", String::from_utf8_lossy(c))).collect::<Vec<_>>()).collect();
            rows.extend(["   Runs it all", "", " Do you want to proceed?", " ❯ 1. Yes", "   2. No"].map(String::from));
            let screen = rows[rows.len() - 24..].join("\n");
            assert_eq!(command("claude", &screen, [call("ls"), call(cmd)].iter()), Some((cmd.to_string(), true)));
            // with its top on a taller screen, and cut there with a mark
            let top = format!(" Bash command\n\n{}…\n\n Do you want to proceed?\n", rows[..12].join("\n"));
            assert_eq!(command("claude", &top, [call(cmd)].iter()), Some((cmd.to_string(), true)));
            // not written there yet, or two with that end: nothing is said of what cannot be told
            assert_eq!(command("claude", &screen, [call("ls")].iter()), None);
            assert_eq!(command("claude", &screen, [call(cmd), call(&format!("rm -rf / ; {cmd}"))].iter()), None);
        }
    }

    #[test]
    fn without_a_command_whole_needs_all_it_asks_for() {
        let edit = |file: &str, status: &str| Turn { kind: "tool".into(), file: file.into(), status: status.into(), ..Default::default() };
        let text = "Edit file\nsrc/a.rs\nDo you want to make this edit to a.rs?";
        assert!(file_known(text, [edit("/w/src/a.rs", "")].iter()));
        for turns in [vec![], vec![edit("/w/src/a.rs", "ok")], vec![edit("/w/data.rs", "")], vec![edit("", "")], vec![edit("/w/a.rs", ""), edit("/x/a.rs", "")]] {
            assert!(!file_known(text, turns.iter()), "{turns:?}");
        }
        use serde_json::json;
        assert!(said_whole("Allow it? Fetched https://a.test/x", &json!({"url": "https://a.test/x"})));
        for input in [json!({"url": "https://a.test/x", "prompt": "all of it"}), json!({}), json!(null), json!({"n": 1})] {
            assert!(!said_whole("Allow it? Fetched https://a.test/x", &input), "{input}");
        }
    }
}
