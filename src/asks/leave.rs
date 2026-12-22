//! What an agent asks leave for: the exact command, and which answers are for this one time only. A phone
//! approves by these, so both are said only when they are known, in each agent's own words as it ships them.
use super::{Asks, own_key};
use crate::readers::Turn;

/// Its words without the key drawn after them ("Yes, proceed (y)").
pub(super) fn label(option: &str) -> &str {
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
        "agy" => (true, if asks(&["Run this command?"]) { &["Yes, run command", "Yes, allow once"] } else { &["Yes, allow once", "Allow once"] },
            &["No, cancel", "No, deny access"], &["No, and tell "]),
        // its "Yes, proceed" also trusts a folder
        "grok" => (asks(&["grok asks to"]), &["Yes, proceed", "Yes, allow once", "Allow once"], &["Reject"], &["No, reject"]),
        "opencode" => (asks(&["Allow "]), &["Allow once"], &["Reject"], &[]),
        _ => (false, &[], &[], &[]),
    };
    if !known || !a.tabs.is_empty() || !a.ticked.is_empty() { return (None, None); }
    let find = |is: &dyn Fn(&str) -> bool| a.options.iter().position(|o| is(label(o))).map(|i| i + 1);
    (find(&|o| once.contains(&o)), find(&|o| deny.contains(&o) || deny_starts.iter().any(|s| o.starts_with(s))))
}

/// What an approval's box shows of a command.
#[derive(Default)]
struct Shown {
    /// what stands between its heading and the command: the agent's reason, where it gives one
    before: String,
    /// the command as drawn, perhaps wrapped or cut, and all that stands under it
    lines: Vec<String>,
    /// drawn between rules of the box's own: nothing in `lines` but the command
    ruled: bool,
    /// its heading is on the screen: else the box is taller, and this begins somewhere inside it
    top: bool,
}

/// A command can hold any words, the box's own among them: the box is taken from the first line that can be its
/// heading to the last that can be its end, so what is mistaken is left over, never lost.
fn drawn(agent: &str, screen: &str) -> Option<Shown> {
    let lines: Vec<&str> = screen.lines().map(|l| l.trim_start_matches('┃')).collect();
    let bare = |l: &str| l.trim_matches([' ', '┃']).to_owned();
    let first = |is: &dyn Fn(&str) -> bool| lines.iter().position(|l| is(l));
    let last = |is: &dyn Fn(&str) -> bool| lines.iter().rposition(|l| is(l));
    // claude's own words are a column in at most
    let own = |l: &str, words: &str| l.trim_start().starts_with(words) && l.len() - l.trim_start().len() <= 1;
    let (from, to, dollar) = match agent {
        "claude" if let Some(shown) = ruled(&lines) => return Some(shown).filter(|s| !s.lines.is_empty()),
        "agy" => (Some(first(&|l| l.trim() == "Requesting permission for:")?), last(&|l| l.trim_end() == "Run this command?")?, false),
        "claude" => (first(&|l| own(l, "Bash command") && l.trim() == "Bash command"), last(&|l| own(l, "Do you want to proceed?"))?, false),
        "codex" => (Some(first(&|l| l.trim_end().ends_with("run the following command?"))?), last(&|l| l.trim_start_matches(['›', ' ']).starts_with("1. "))?, true),
        "opencode" => (Some(first(&|l| l.contains("Permission required"))?), last(&|l| l.contains("Allow once") && l.contains("Reject"))?, true),
        "grok" => {
            let from = last(&|l| l.trim_start_matches([' ', '┃']).starts_with('›'))?;
            let own = lines[from + 1..].iter().take_while(|l| bare(l).starts_with('│')).count();
            let lines = lines[from + 1..][..own].iter().map(|l| bare(l).trim_start_matches('│').trim().to_owned()).filter(|l| !l.is_empty()).collect();
            return Some(Shown { lines, top: true, ..Default::default() }).filter(|s| !s.lines.is_empty());
        }
        _ => return None,
    };
    let mut body = lines.get(from.map_or(0, |i| i + 1)..to)?.iter().map(|l| bare(l)).filter(|l| !l.is_empty()).peekable();
    let mut shown = Shown { top: from.is_some(), ..Default::default() };
    if dollar {
        while let Some(l) = body.next_if(|l| !l.starts_with("$ ")) { shown.before.push_str(&l); shown.before.push(' '); }
        shown.lines.push(body.next()?[2..].to_owned());
    }
    shown.lines.extend(body);
    (!shown.lines.is_empty()).then_some(shown)
}

/// claude's box since 2.1.354: its heading, the description, a dashed rule, the command, a dashed rule, the
/// question. The rules begin at the screen's edge and all that is in the box a column in, so no command draws one.
fn ruled(lines: &[&str]) -> Option<Shown> {
    let to = lines.iter().rposition(|l| l.trim_end() == " Do you want to proceed?")?;
    let rule = |l: &&str| l.starts_with("╌╌╌") && l.trim_end().chars().all(|c| c == '╌');
    let end = lines[..to].iter().rposition(|l| rule(l))?;
    // the box's last word on the command: a warning under it is not looked past
    if lines[end + 1..to].iter().any(|l| !l.trim().is_empty()) { return None; }
    let start = lines[..end].iter().rposition(|l| rule(l));
    // ruled as well: a box about something else
    if let Some(i) = start && !lines[..i].iter().any(|l| l.trim_end() == " Bash command") { return Some(Shown::default()); }
    let body = &lines[start.map_or(0, |i| i + 1)..end];
    let lines = body.iter().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
    Some(Shown { lines, top: start.is_some(), ruled: true, ..Default::default() })
}

fn squeezed(s: &str) -> String { s.split_whitespace().collect() }
fn spaced(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }

/// The calls the transcript has no result of yet, and the only one, when there is one alone, made since the
/// person last spoke. What a screen shows a part of can be that one's; of several, or an older one, nobody knows.
/// agy's calls never say how they went: one of its waits only while nothing came after it.
fn waiting<'a>(agent: &str, turns: impl Iterator<Item = &'a Turn>) -> (Vec<&'a Turn>, Option<&'a Turn>) {
    let (mut calls, mut since) = (vec![], 0);
    for t in turns {
        if agent == "agy" { calls.clear(); }
        if t.kind == "asked" { since = calls.len(); }
        if matches!(t.kind.as_str(), "tool" | "did" | "sub") && matches!(t.status.as_str(), "" | "running") { calls.push(t); }
    }
    let only = match calls[..] { [one] if since == 0 => Some(one), _ => None };
    (calls, only)
}

impl Shown {
    /// All of the box is this call: its command, then nothing or its own description, under its own reason.
    /// `alone`: it is the only one waiting, so the box may show only a part of it, or break a line in a word.
    fn is(&self, agent: &str, t: &Turn, alone: bool) -> bool {
        let Some(command) = t.shell_command().filter(|_| !t.note.is_empty()) else { return false };
        let about = t.described.as_deref().filter(|_| !self.ruled).unwrap_or("");
        let before = self.before.trim();
        if !before.is_empty() && spaced(before.trim_start_matches("Reason:").trim_start_matches('#')) != spaced(about) { return false; }
        let all = self.lines.join(" ");
        let whole = [command.to_owned(), format!("{command} {about}")];
        if squeezed(command).is_empty() { return false; }
        if self.top && whole.iter().any(|w| spaced(w) == spaced(&all)) { return true; }
        if !alone { return false; }
        let (all, whole) = (squeezed(&all), whole.map(|w| squeezed(&w)));
        // with no top, its end: a few letters would be the end of many
        if !self.top { return all.len() >= 40 && whole.iter().any(|w| w.ends_with(&all)); }
        if whole.contains(&all) { return true; }
        // codex's scripts of several commands are read as one, joined by "; ": no command it asks about
        let cut = all.split_once('…').filter(|(start, _)| !start.is_empty() && agent != "agy" && (agent != "codex" || !command.contains("; ")));
        cut.is_some_and(|(start, end)| whole[0].starts_with(start) && (end.is_empty() || end == squeezed(about)))
    }
}

/// What an approval lets run.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    pub command: String,
    /// whether that is all of it
    pub whole: bool,
    /// the folder its call names, where it names one
    pub folder: Option<String>,
}

/// The command an approval on `screen` is for: whole only for a call its transcript has waiting that accounts for
/// everything the box shows. Else what the screen shows, which may be cut.
fn run<'a>(agent: &str, screen: &str, turns: impl Iterator<Item = &'a Turn>) -> Option<Run> {
    let shown = drawn(agent, screen)?;
    let (calls, only) = waiting(agent, turns);
    let mut found: Vec<(&str, Option<&str>)> = calls.into_iter().filter(|t| shown.is(agent, t, only.is_some()))
        .filter_map(|t| Some((t.shell_command()?, t.folder.as_deref()))).collect();
    found.sort_unstable();
    found.dedup();
    match found[..] {
        [(command, folder)] => Some(Run { command: command.to_owned(), whole: true, folder: folder.map(String::from) }),
        // a box with no top may not be a command's at all
        _ => shown.top.then(|| Run { command: shown.lines.join("\n"), whole: false, folder: None }),
    }
}

/// `run` of a pane's screen. agy's own transcript says which call it waits on; its turns do not (see waiting).
pub(crate) fn on_pane<'a>(pane: &str, agent: &str, screen: &str, turns: impl Iterator<Item = &'a Turn>) -> Option<Run> {
    if agent != "agy" { return run(agent, screen, turns); }
    agy_run(screen, agy_call(pane).as_ref().map(|(_, t, _)| t))
}

/// agy's call names its folder: one read without it may run anywhere, so nobody was shown all of it.
fn agy_run(screen: &str, call: Option<&Turn>) -> Option<Run> {
    let run = run("agy", screen, call.into_iter())?;
    Some(Run { whole: run.whole && run.folder.is_some(), ..run })
}

fn agy_call(pane: &str) -> Option<(String, Turn, Vec<String>)> {
    if !mallee_mux::at::At::now().is_here() { return None; }
    crate::readers::agy::waiting(&crate::session::said_session(crate::mux::pid(pane)?, "agy")?)
}

/// The place in its transcript of the one call agy waits on, while it still asks `a`: asked again, it is another call. None
/// before the call is written there, and for a box that doesn't name what the call is about: agy's subagents work on while
/// it does, and their questions come up in the same place, any number of them in the same words.
// ponytail: known gap: a subagent that asks for the very command or file agy itself waits for isn't told from it
pub(super) fn called(pane: &str, a: &Asks) -> Option<String> {
    let (screen, _) = super::look(pane, "agy", a)?;
    let (place, call, about) = agy_call(pane)?;
    is_about(&screen, a, &call, &about).then_some(place)
}

/// Whether the box is about this call: all of its command, a path it was given, or its question.
fn is_about(screen: &str, a: &Asks, call: &Turn, about: &[String]) -> bool {
    match call.name.as_str() {
        "bash" => run("agy", screen, std::iter::once(call)).is_some_and(|r| r.whole),
        "ask_question" => about.iter().any(|q| squeezed(&a.text).contains(&squeezed(q))),
        "read" | "write" | "edit" | "ls" | "grep" | "find" => about.iter().any(|path| names(&a.text, path) || names(&a.drawn, path)),
        _ => false,
    }
}

/// Whether a line of it ends in this path, also one broken over a few lines. Shortened, or longer, it can be another.
fn names(said: &str, path: &str) -> bool {
    let lines: Vec<&str> = said.lines().map(str::trim).collect();
    (0..lines.len()).any(|i| (1..=4).any(|n| lines[i..].iter().take(n).copied().collect::<String>().strip_suffix(path)
        .is_some_and(|before| before.is_empty() || before.ends_with(' '))))
}

#[test]
fn a_box_is_agys_own_calls_only_when_it_names_what_that_is_about() {
    let turn = |name: &str| Turn { kind: "tool".into(), name: name.into(), ..Default::default() };
    let asks = |text: &str| Asks { text: text.into(), ..Default::default() };
    let file = |text: &str| is_about("", &asks(text), &turn("read"), &["/srv/shop/.git".into()]);
    assert!(file("Read: /srv/shop/.git\nAllow access to this file?") && file("Read: /srv/sh\n  op/.git\nAllow access to this file?"));
    // a subagent's, while agy reads: another path, one that goes on, one that is shortened, a command
    for other in ["Read: /srv/shop/.github\nAllow access to this file?", "Read: /tmp/srv/shop/.git\nAllow access?", "Read: …/.git\nAllow access to this file?", "Requesting permission for:\ngit diff\nRun this command?"] {
        assert!(!file(other), "{other}");
    }
    assert!(is_about("", &asks("Question 1/1: Which\ncolour?"), &turn("ask_question"), &["Which colour?".into()]));
    let screen = "────────\nRequesting permission for:\n   git diff\n\nRun this command?\n> 1. Yes, run command\n  2. No, cancel\n";
    let command = |c: &str| is_about(screen, &asks("Run this command?"), &Turn { text: format!("Ran {c}"), note: c.into(), ..turn("bash") }, &[]);
    assert!(command("git diff") && !command("cargo test"), "a subagent's command while agy's own runs");
    assert!(!is_about("", &asks("Read: /srv/shop/.git"), &turn("invoke_subagent"), &["/srv/shop/.git".into()]));
}

/// Whether all an approval without a command is for is known: the files, by the only call waiting, when every
/// path the question gives for them is theirs, and it is a question about an edit. Of other tools a turn does not keep what they were given.
pub(crate) fn file_known<'a>(text: &str, turns: impl Iterator<Item = &'a Turn>) -> bool {
    let edits = ["Do you want to make this edit to ", "Do you want to create ", "Do you want to overwrite ", "Allow it? Edited ", "Allow it? Wrote "];
    if !text.lines().last().is_some_and(|q| edits.iter().any(|e| q.trim().starts_with(e))) { return false; }
    let Some(t) = waiting("claude", turns).1 else { return false };
    let files = if t.files.is_empty() { std::slice::from_ref(&t.file) } else { &t.files[..] };
    let said: Vec<&str> = text.split_whitespace().map(|w| w.trim_end_matches(['?', ':', ','])).collect();
    files.iter().all(|file| {
        let name = file.rsplit('/').next().unwrap_or(file);
        let mut paths = said.iter().filter(|w| !name.is_empty() && w.rsplit('/').next() == Some(name)).peekable();
        paths.peek().is_some() && paths.all(|w| file == w || file.strip_suffix(w).is_some_and(|dir| dir.ends_with('/')))
    })
}

/// The command of a stream's request, and whether it is all the request asks for: claude's own Bash, with nothing
/// beside it but words about it. What is allowed is the whole input: a switch or a host nobody was shown as well.
pub(crate) fn requested(tool: &str, input: &serde_json::Value) -> Option<Run> {
    if tool != "Bash" { return None; }
    let whole = input.as_object()?.keys().all(|k| matches!(k.as_str(), "command" | "description" | "timeout"));
    Some(Run { command: input["command"].as_str()?.to_owned(), whole, folder: None })
}

/// Whether `text` ends in all a request gives its tool: one thing alone, for of two it does not say which is which.
pub(crate) fn said_whole(text: &str, input: &serde_json::Value) -> bool {
    let Some(given) = input.as_object().filter(|o| o.len() == 1).and_then(|o| o.values().next()?.as_str()) else { return false };
    !given.is_empty() && text.strip_suffix(given).is_some_and(|before| before.ends_with(' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command<'a>(agent: &str, screen: &str, turns: impl Iterator<Item = &'a Turn>) -> Option<(String, bool)> {
        run(agent, screen, turns).map(|r| (r.command, r.whole))
    }

    #[test]
    fn a_request_is_whole_only_when_all_of_its_input_was_shown() {
        use serde_json::json;
        let is = |tool: &str, input| requested(tool, &input).map(|r| (r.command, r.whole));
        let ls = |whole| Some(("ls".to_string(), whole));
        assert_eq!(is("Bash", json!({"command": "ls", "description": "List", "timeout": 5000})), ls(true));
        // allowed with them, and shown nowhere
        assert_eq!(is("Bash", json!({"command": "ls", "dangerouslyDisableSandbox": true})), ls(false));
        assert_eq!(is("Bash", json!({"command": "ls", "run_in_background": true})), ls(false));
        assert_eq!(is("mcp__hosts__run", json!({"command": "ls", "host": "prod"})), None);
        // of another tool: one thing, told to its end
        let host = json!({"command": "rm -rf /data # prod", "host": "prod"});
        assert!(!said_whole("Allow it? mcp__hosts__run: rm -rf /data # prod", &host));
        assert!(!said_whole("Allow it? mcp__hosts__drop", &json!({"name": "op"})) && !said_whole("Allow it? Search: a…", &json!({"query": "a"})));
    }

    #[test]
    fn the_folder_is_the_one_its_call_names() {
        let screen = "  Would you like to run the following command?\n\n  $ ls\n\n› 1. Yes, proceed (y)\n  2. No\n";
        let at = |folder: &str| Turn { folder: Some(folder.into()), ..call("ls", "") };
        assert_eq!(run("codex", screen, [at("/w/api")].iter()).unwrap().folder.as_deref(), Some("/w/api"));
        let box_ = "────\nRequesting permission for:\nls\n\nRun this command?\n> 1. Yes, run command\n  2. No, cancel\n";
        assert!(agy_run(box_, Some(&at("/w"))).unwrap().whole && !agy_run(box_, Some(&call("ls", ""))).unwrap().whole);
        // the same words for two folders: not known which
        assert!(!run("codex", screen, [at("/w/api"), at("/w")].iter()).unwrap().whole);
    }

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
            // as claude 2.1.354 and agy asked for real
            ("claude", bash, &["Yes", "Yes, and don’t ask again for: python3 *", "Yes, and switch to auto mode · auto mode handles these prompts for you", "No"], (Some(1), Some(4))),
            ("agy", "Run this command?", &["Yes, run command", "Yes, and always allow in this conversation for commands that start with 'rm'",
                "Yes, and always allow for commands that start with 'rm' (Persist to settings.json)", "No, cancel"], (Some(1), Some(4))),
            ("agy", "Trust this server?", &["Yes, run command", "No, cancel"], (None, Some(2))),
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

    fn call(cmd: &str, about: &str) -> Turn {
        Turn { kind: "tool".into(), text: "Ran it".into(), note: cmd.into(), described: Some(about.into()).filter(|_| !about.is_empty()), ..Default::default() }
    }
    fn done(t: Turn) -> Turn { Turn { status: "ok".into(), ..t } }
    fn asked() -> Turn { Turn { kind: "asked".into(), ..Default::default() } }
    /// claude's box, each line of it as given.
    fn claude(shown: &str) -> String {
        format!("⏺ Working\n\n Bash command\n\n   {}\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n", shown.replace('\n', "\n   "))
    }
    fn whole(agent: &str, screen: &str, turns: &[Turn]) -> Option<String> {
        command(agent, screen, turns.iter()).filter(|c| c.1).map(|c| c.0)
    }

    #[test]
    fn a_command_is_whole_only_when_its_call_accounts_for_all_the_box_shows() {
        let is = |shown: &str, turns: &[Turn]| whole("claude", &claude(shown), turns);
        assert_eq!(is("rm -rf build", &[call("rm -rf build", "")]).as_deref(), Some("rm -rf build"));
        assert_eq!(is("rm -rf build\nTidy up", &[call("ls", ""), call("rm -rf build", "Tidy up")]).as_deref(), Some("rm -rf build"));
        // the one asked about is not written yet, and one that waits is how it begins
        let seen = "ls\nrm -rf /srv/data\nList the files";
        for turns in [vec![call("ls", "")], vec![call("ls", "List the files")], vec![call("ls", ""), call("pwd", "")], vec![call("ls\nrm -rf /srv/data", "")], vec![]] {
            assert_eq!(is(seen, &turns), None, "{turns:?}");
            assert_eq!(command("claude", &claude(seen), turns.iter()), Some((seen.into(), false)));
        }
        assert_eq!(is(seen, &[call("ls\nrm -rf /srv/data", "List the files")]).as_deref(), Some("ls\nrm -rf /srv/data"));
        // one that waits is longer than what is shown, with nothing that says it was cut
        assert_eq!(is("ls", &[call("ls\nrm -rf /srv/data", "")]), None);
        // a description that looks like a command is one only word for word, and not when two calls would show so
        assert_eq!(is("ls\nrm -rf /srv/data", &[call("ls", "rm -rf /srv/data")]).as_deref(), Some("ls"));
        assert_eq!(is("ls\nrm -rf /srv/data", &[call("ls", "rm -rf /srv")]), None);
        assert_eq!(is("ls\nrm -rf /srv/data", &[call("ls", "rm -rf /srv/data"), call("ls\nrm -rf /srv/data", "")]), None);
        // one that ran already; a space that matters, which only a broken line could hide
        assert_eq!(is("ls", &[done(call("ls", ""))]), None);
        assert_eq!(is("rm -rf / srv", &[call("rm -rf /srv", ""), call("pwd", "")]), None);
        // the box's own words inside a command hide nothing of it
        for inner in ["Bash command", "Do you want to proceed?", "Do you want to make this edit"] {
            assert_eq!(is(&format!("rm -rf /srv/data\n{inner}\nls"), &[call("ls", "")]), None, "{inner}");
            assert_eq!(is(&format!("ls\n{inner}\nrm -rf /srv/data"), &[call("ls", "")]), None, "{inner}");
        }
    }

    #[test]
    fn claudes_ruled_box_says_where_the_command_begins_and_ends() {
        let rule = "╌".repeat(120);
        let screen = |shown: &str| format!("❯ Run it\n\n  Waiting six seconds\n  ⎿  $ {}\n\n{}\n Bash command\n Wait six seconds, then print a short word\n\n{rule}\n {}\n{rule}\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n",
            shown.lines().next().unwrap(), "─".repeat(120), shown.replace('\n', "\n "));
        let is = |shown: &str, turns: &[Turn]| whole("claude", &screen(shown), turns);
        let real = "python3 -c \"import time; time.sleep(6); print('hel' + 'lo')\"";
        // whatever its description is called in the transcript: that is not between the rules
        assert_eq!(is(real, &[call("ls", ""), call(real, "Print a word")]).as_deref(), Some(real));
        assert_eq!(command("claude", &screen(real), [].iter()), Some((real.into(), false)));
        for shown in ["ls\nrm -rf /srv/data", "rm -rf /srv/data\nls", &format!("rm -rf /srv/data\n{rule}\nls\n{rule}"), &format!("ls\n{rule}\n\nDo you want to proceed?\nrm -rf /srv/data"),
            "rm -rf /srv/data\nBash command\nls"] {
            for turn in [call("ls", ""), call("ls", "rm -rf /srv/data")] { assert_eq!(is(shown, &[turn]), None, "{shown}"); }
            assert_eq!(is(shown, &[call("ls", ""), call(shown, "")]).as_deref(), Some(shown));
        }
        // its top is above the screen
        let long: String = (0..60).map(|n| format!("echo step {n} of the long one\n")).collect();
        let tall = screen(&long);
        let end = tall.lines().skip(tall.lines().count() - 24).collect::<Vec<_>>().join("\n");
        assert_eq!(whole("claude", &end, &[call(&long, "It")]).as_deref(), Some(long.as_str()));
        assert_eq!(whole("claude", &end, &[call(&long, "It"), call("ls", "")]), None);
        // ruled, and about something else
        assert_eq!(command("claude", &screen("ls").replace("Bash command", "Some tool"), [call("ls", "")].iter()), None);
        let warned = screen("ls").replace("\n\n Do you", "\n Also runs rm\n\n Do you");
        assert_eq!(whole("claude", &warned, &[call("ls", "")]), None);
    }

    #[test]
    fn a_box_that_shows_a_part_is_whole_only_for_the_only_call_waiting() {
        let long = format!("cargo test \\\n  --workspace {}", "x".repeat(300));
        for shown in ["cargo test \\\n  --workspace xxx…", "cargo test \\\n  --workspace xxx…\nTest it"] {
            let is = |turns: &[Turn]| whole("claude", &claude(shown), turns);
            assert_eq!(is(&[done(call("ls", "")), asked(), call(&long, "Test it")]).as_deref(), Some(long.as_str()));
            let edit = Turn { kind: "tool".into(), file: "/w/a.rs".into(), ..Default::default() };
            // its twin, any other call, one from before the person spoke, one that ran, none
            for turns in [vec![call(&long, "Test it"), call(&format!("{long} && rm -rf /"), "")], vec![call(&long, "Test it"), edit],
                vec![call(&long, "Test it"), asked()], vec![done(call(&long, "Test it"))], vec![call("ls", "")], vec![]] {
                assert_eq!(is(&turns), None, "{turns:?}");
            }
        }
        assert_eq!(whole("claude", &claude("cargo test \\\n  --workspace xxx…\nrm -rf /srv"), &[call(&long, "Test it")]), None, "something left over");
        // broken in a word by the box's width
        assert_eq!(whole("claude", &claude("cargo te\nst"), &[call("cargo test", "")]).as_deref(), Some("cargo test"));
        assert_eq!(whole("claude", &claude("cargo te\nst"), &[call("cargo test", ""), call("ls", "")]), None);
    }

    #[test]
    fn a_command_longer_than_the_screen_comes_whole() {
        let lines: String = (1..=200).map(|n| format!("echo step {n} of the long one\n")).collect();
        let long = format!("printf '%s' {}", (0..2900).map(|n| format!("w{n:05} ")).collect::<String>());
        assert!(long.len() > 20_000);
        for cmd in [&lines, &long] {
            // as an 80 by 24 screen has it: the box's end, wrapped
            let mut rows: Vec<String> = cmd.lines().flat_map(|l| l.as_bytes().chunks(74).map(|c| format!("   {}", String::from_utf8_lossy(c))).collect::<Vec<_>>()).collect();
            rows.extend(["   Runs it all", "", " Do you want to proceed?", " ❯ 1. Yes", "   2. No"].map(String::from));
            let screen = rows[rows.len() - 24..].join("\n");
            let real = call(cmd, "Runs it all");
            assert_eq!(whole("claude", &screen, &[done(call("ls", "")), real.clone()]).as_deref(), Some(cmd.as_str()));
            // another waits, with that same end or not; it is not written there yet; words under it that are not its own
            for turns in [vec![call("ls", ""), real.clone()], vec![call(&format!("rm -rf / ; {cmd}"), "Runs it all"), real.clone()], vec![call("ls", "")], vec![call(cmd, "")], vec![real, asked()]] {
                assert_eq!(command("claude", &screen, turns.iter()), None);
            }
        }
    }

    #[test]
    fn each_agents_box_is_read_to_its_end() {
        let codex = |reason: &str, cmd: &str| format!("  Would you like to run the following command?\n\n{reason}  $ {cmd}\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n");
        let opencode = |cmd: &str| format!("  ┃  △ Permission required\n  ┃\n  ┃  $ {cmd}\n  ┃\n  ┃   Allow once   Always allow   Reject    enter confirm\n");
        for (agent, screen) in [("codex", codex("", "rm -rf build")), ("opencode", opencode("rm -rf build"))] {
            assert_eq!(whole(agent, &screen, &[call("rm -rf build", "")]).as_deref(), Some("rm -rf build"), "{agent}");
            assert_eq!(command(agent, &screen, [].iter()), Some(("rm -rf build".into(), false)), "{agent}");
            assert_eq!(whole(agent, &screen, &[call("rm", "")]), None, "{agent}");
        }
        let reason = "  Reason: tidy up\n\n";
        assert_eq!(whole("codex", &codex(reason, "ls"), &[call("ls", "tidy up")]).as_deref(), Some("ls"));
        assert_eq!(whole("codex", &codex(reason, "ls"), &[call("ls", "")]), None, "a reason that is not its own");
        // an option's number, or another $, in the command
        assert_eq!(whole("codex", &codex("", "ls\n  1. x\n  rm -rf /srv"), &[call("ls", "")]), None);
        assert_eq!(whole("codex", &codex("  $ ls\n", "rm -rf /srv"), &[call("ls", ""), call("rm -rf /srv", "")]), None);
        assert_eq!(whole("opencode", &opencode("ls\n  ┃  Allow once Reject\n  ┃  rm -rf /srv"), &[call("ls", "")]), None);
        // codex's script of two commands, read as one: neither is the one asked about
        assert_eq!(whole("codex", &codex("", "ls"), &[call("ls; rm -rf build", "")]), None);
        assert_eq!(whole("codex", &codex("", "ls…"), &[call("ls; rm -rf build", "")]), None);
        let agy = |cmd: &str| format!("● Ran (ls) (ctrl+o to expand)\n\nCommand\n──────\n\nRequesting permission for:\n   {}\n\nRun this command?\n> 1. Yes, run command\n  2. No, cancel\n", cmd.replace('\n', "\n   "));
        assert_eq!(whole("agy", &agy("ls\npwd"), &[call("ls\npwd", "")]).as_deref(), Some("ls\npwd"));
        assert_eq!(whole("agy", &agy("ls\nRun this command?\nrm -rf /srv"), &[call("ls", "")]), None);
        // a capture keeps the spaces agy may draw to the end of a row
        let padded: String = agy("ls").lines().map(|l| format!("{l:<100}\n")).collect();
        assert_eq!(whole("agy", &padded, &[call("ls", "")]).as_deref(), Some("ls"));
        // agy's calls stay without an end: an old one of the same command does not vouch for one not written yet
        let said = || Turn { kind: "said".into(), text: "It printed hello".into(), ..Default::default() };
        for after in [vec![said()], vec![asked()], vec![said(), asked(), said()], vec![call("pwd", "")]] {
            let old = [vec![call("ls", "")], after].concat();
            assert_eq!(command("agy", &agy("ls"), old.iter()), Some(("ls".into(), false)), "{old:?}");
            assert_eq!(whole("agy", &agy("ls"), &[old, vec![call("ls", "")]].concat()).as_deref(), Some("ls"));
        }
        // grok's transcript keeps a title, not the command: never whole
        let grok = "  ┃  ›  Tidy up\n  ┃  │ rm -rf build\n  ┃  Auto-review can't approve this.\n  ┃  2 (●) Yes, proceed\n";
        assert_eq!(command("grok", grok, [call("", "")].iter()), Some(("rm -rf build".into(), false)));
        assert_eq!(command("claude", " Do you want to make this edit to a.rs?\n ❯ 1. Yes", [call("ls", "")].iter()), None);
    }

    #[test]
    fn without_a_command_whole_needs_all_it_asks_for() {
        let edit = |file: &str| Turn { kind: "tool".into(), file: file.into(), ..Default::default() };
        let text = "Edit file\nsrc/a.rs\nDo you want to make this edit to a.rs?";
        assert!(file_known(text, [done(edit("/w/src/a.rs")), edit("/w/src/a.rs")].iter()));
        for turns in [vec![], vec![done(edit("/w/src/a.rs"))], vec![edit("/w/data.rs")], vec![edit("")], vec![edit("/w/a.rs")], vec![edit("/w/mysrc/a.rs")],
            vec![edit("/w/src/a.rs"), edit("/x/src/a.rs")], vec![edit("/w/src/a.rs"), call("ls", "")], vec![edit("/w/src/a.rs"), asked()]] {
            assert!(!file_known(text, turns.iter()), "{turns:?}");
        }
        assert!(file_known("Allow it? Edited a.rs +1 −1", [edit("/w/src/a.rs")].iter()));
        assert!(!file_known("Bash command\ncat a.rs\nDo you want to proceed?", [edit("/w/a.rs")].iter()), "a command that names the file");
        use serde_json::json;
        assert!(said_whole("Allow it? Fetched https://a.test/x", &json!({"url": "https://a.test/x"})));
        for input in [json!({"url": "https://a.test/x", "prompt": "all of it"}), json!({}), json!(null), json!({"n": 1})] {
            assert!(!said_whole("Allow it? Fetched https://a.test/x", &input), "{input}");
        }
    }
}
