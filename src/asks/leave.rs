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
/// before the call is written there, for a box that doesn't name what the call is about, and for an agy that ever sent a
/// subagent: those work on while it does, and their questions come up in the same place, in the same words.
// ponytail: known gap: such an agy gets no yes and no no from elsewhere, only in its own terminal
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

const EDITS: [&str; 3] = ["Do you want to make this edit to ", "Do you want to create ", "Do you want to overwrite "];

/// The path claude's question about an edit names, however it wraps.
fn edits(a: &Asks) -> Option<String> {
    let said = spaced(&a.text);
    let at = EDITS.iter().filter_map(|q| said.rfind(q).map(|i| i + q.len())).max()?;
    Some(squeezed(said[at..].strip_suffix('?')?)).filter(|p| !p.is_empty())
}

/// Whether it is claude's box about an edit, and taller than its window: then only `change` says what it is about.
pub(crate) fn tall_edit(agent: &str, a: &Asks) -> bool {
    agent == "claude" && a.drawn.is_empty() && mallee_driver::asks::approval(agent, a) && edits(a).is_some()
}

/// A conversation, and claude's calls in it, its helpers' too, that have no result yet.
pub(super) type Open = (String, Vec<crate::readers::claude::Call>);

/// None where not all of them are known.
pub(super) fn open(pane: &str, agent: &str) -> Option<Open> {
    use crate::mux::tagged;
    if agent != "claude" || !mallee_mux::at::At::now().is_here() || !tagged(pane, "machine").is_empty() || !tagged(pane, "stream").is_empty() { return None; }
    let session = super::conversation(pane, agent);
    crate::readers::claude::open_calls(&session).map(|calls| (session, calls))
}

/// The calls one of which was answered, for the pane's mark: all that were open as it was first looked at or right
/// before the last look, for of two helpers that ask in the same words nobody knows which one's box it was. None that began
/// since: that is the next question's. Only where one is seen to be what the box asks about: else that one may not be written down yet.
pub(super) fn answered(a: &Asks, first: Option<Open>, last: Option<Open>) -> Option<String> {
    let ((session, mut calls), (now, more)) = (first?, last?);
    if session != now { return None; }
    calls.extend(more);
    // (a helper's own call is open as long as it works, and asks nothing)
    calls.retain(|c| !matches!(c.name.as_str(), "Task" | "Agent"));
    let shown = squeezed(&format!("{} {}", a.text, a.drawn));
    let says = |said: &serde_json::Value| said.as_str().map(squeezed).is_some_and(|s| !s.is_empty() && shown.contains(&s));
    let file = edits(a);
    let about = |c: &crate::readers::claude::Call| says(&c.input["command"]) || says(&c.input["url"])
        || c.input["questions"].as_array().into_iter().flatten().any(|q| says(&q["question"]))
        || file.as_ref().zip(c.input["file_path"].as_str()).is_some_and(|(shown, path)| squeezed(path).ends_with(shown.as_str()));
    if !calls.iter().any(about) { return None; }
    let mut ids: Vec<_> = calls.into_iter().map(|c| c.id).collect();
    ids.sort_unstable();
    ids.dedup();
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (plain(&session) && ids.iter().all(|id| plain(id))).then(|| format!("{session}:{}", ids.join(",")))
}

/// Whether each call that mark names has its result: then the question it was made at is over, whatever stands there now.
pub(super) fn over(mark: &str) -> bool {
    let Some((session, ids)) = mark.split(' ').nth(4).and_then(|calls| calls.split_once(':')) else { return false };
    crate::readers::claude::open_calls(session).is_some_and(|open| open.iter().all(|c| ids.split(',').all(|id| id != c.id)))
}

/// The whole change such a box asks leave for, as claude's call gives it, with an `id` made of all of that. Only where one
/// open call alone fits all the box shows, in its own transcript and its helpers'. Whatever isn't sure is None.
/// The transcripts are read first and the box after them: what this says is so once both are.
pub(crate) fn change(pane: &str, a: &Asks) -> Option<serde_json::Value> {
    use crate::mux::tagged;
    if !tall_edit("claude", a) || !mallee_mux::at::At::now().is_here() || !tagged(pane, "machine").is_empty() || !tagged(pane, "stream").is_empty() { return None; }
    let named = edits(a)?;
    let calls = crate::readers::claude::open_calls(&tagged(pane, "session"))?;
    let (screen, _) = super::look(pane, "claude", a)?;
    only(&screen, &named, calls.iter().map(|c| (c.name.as_str(), &c.input)))
}

fn only<'a>(screen: &str, named: &str, calls: impl Iterator<Item = (&'a str, &'a serde_json::Value)>) -> Option<serde_json::Value> {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let rows = rows(screen)?;
    let mut found = None;
    for (tool, input) in calls {
        // claude may ask in these words for a `sed -i` too: whatever it does and to which file, it could be the one that asks
        if tool == "Bash" && input["command"].as_str().is_none_or(|c| c.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "sed" | "gsed"))) { return None; }
        let Some(path) = input["file_path"].as_str().or(input["notebook_path"].as_str()) else { continue };
        let whole = squeezed(path);
        if whole != named && !whole.strip_suffix(named).is_some_and(|dir| dir.ends_with('/')) { continue; }
        let given = |known: &[&str]| input.as_object().is_some_and(|o| o.keys().all(|k| known.contains(&k.as_str())));
        let text = |k: &str| input[k].as_str();
        let there = match std::fs::metadata(path) {
            Ok(m) if m.is_file() && m.len() <= 4 << 20 => Some(std::fs::read_to_string(path).ok()?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            _ => return None,
        };
        // (a tool that isn't known here, or is given more than is shown, could be the one that asks)
        let (fits, mut told) = match tool {
            "Read" => continue,
            "Edit" if given(&["file_path", "old_string", "new_string", "replace_all"]) => {
                let (old, new, all) = (text("old_string")?, text("new_string")?, match &input["replace_all"] { serde_json::Value::Null => false, all => all.as_bool()? });
                // (claude can find words that aren't found here: then this may be the one that asks)
                (edited(there.as_deref()?, old, new, all)?.shows(&rows), json!({"old": old, "new": new, "all": all}))
            }
            "Write" if given(&["file_path", "content"]) => {
                let new = text("content")?;
                let fits = match &there {
                    Some(was) => Edited { was: lines(was, true), is: lines(new, true) }.shows(&rows),
                    None => creates(new, &rows),
                };
                (fits, json!({"new": new, "replaces": there.is_some()}))
            }
            _ => return None,
        };
        if !fits { continue; }
        // of two, nobody knows which
        if found.is_some() || told.to_string().len() > 256 << 10 { return None; }
        (told["tool"], told["path"]) = (json!(tool), json!(path));
        // (`replaces` is no part of the call, but was shown as well)
        told["id"] = json!(crate::hex(&Sha256::digest(json!([tool, input, told["replaces"]]).to_string())));
        found = Some(told);
    }
    found
}

/// A line of the change as the box draws it: its number, "+", "-" or " ", and its words without their spaces.
#[derive(Debug, PartialEq)]
struct Row { n: usize, sign: char, words: String }

/// What the box shows above its question, from wherever it is cut. None where a line isn't drawn in a way known here.
fn rows(screen: &str) -> Option<Vec<Row>> {
    let all: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let end = all.iter().rposition(|l| EDITS.iter().any(|q| l.trim_start().starts_with(q.trim_end())))?;
    let mut above: Vec<&str> = all[..end].iter().copied().filter(|l| !l.trim().is_empty()).collect();
    above.pop_if(|l| l.trim().chars().all(|c| c == '╌'));
    let mut rows: Vec<Row> = vec![];
    for l in above {
        let l = l.trim_start();
        // (between two parts of it)
        if l == "..." { continue; }
        if l.contains(['…', '⋯', '╌', '─']) { return None; }
        let rest = l.trim_start_matches(|c: char| c.is_ascii_digit());
        match l[..l.len() - rest.len()].parse() {
            Ok(n) if rest.is_empty() || rest.starts_with(' ') => {
                let rest = rest.get(1..).unwrap_or("");
                let sign = rest.chars().next().filter(|c| matches!(c, '+' | '-')).unwrap_or(' ');
                rows.push(Row { n, sign, words: squeezed(rest.strip_prefix(sign).unwrap_or(rest)) });
            }
            // the rest of a line too long for the window
            _ => rows.last_mut()?.words.push_str(&squeezed(l)),
        }
    }
    Some(rows)
}

/// Each line without its spaces, and whether the change touches it.
fn lines(text: &str, touched: bool) -> Vec<(String, bool)> { text.lines().map(|l| (squeezed(l), touched)).collect() }

struct Edited { was: Vec<(String, bool)>, is: Vec<(String, bool)> }

/// The file before and after it. None where it can't be worked out here.
fn edited(was: &str, old: &str, new: &str, all: bool) -> Option<Edited> {
    let places = if old.is_empty() { 0 } else { was.matches(old).count() };
    if places == 0 || places > 1 && !all { return None; }
    let is = was.replace(old, new);
    let mut out = Edited { was: lines(was, false), is: lines(&is, false) };
    let (mut before, mut after, mut rest) = (0, 0, was);
    while let Some(at) = rest.find(old) {
        let above = rest[..at].matches('\n').count();
        for (list, from, words) in [(&mut out.was, before + above, old), (&mut out.is, after + above, new)] {
            // (one that ends its last line touches none after it)
            let last = from + words.strip_suffix('\n').unwrap_or(words).matches('\n').count();
            for l in list.iter_mut().take(last + 1).skip(from) { l.1 = true; }
        }
        before += above + old.matches('\n').count();
        after += above + new.matches('\n').count();
        rest = &rest[at + old.len()..];
    }
    Some(out)
}

impl Edited {
    /// Every row, in order: "-" among what goes, "+" among what comes, any other in the file before and after. One that
    /// changes something has to be there, and not only a blank one.
    fn shows(&self, rows: &[Row]) -> bool {
        let found = |file: &[(String, bool)], not: char| {
            let mut file = file.iter();
            rows.iter().filter(|r| r.sign != not).all(|r| file.any(|(words, touched)| *words == r.words && (r.sign == ' ' || *touched)))
        };
        rows.iter().any(|r| r.sign != ' ' && !r.words.is_empty()) && found(&self.was, '+') && found(&self.is, '-')
    }
}

/// A new file has no signs in its box: every line stands at its own number.
fn creates(new: &str, rows: &[Row]) -> bool {
    let new = lines(new, true);
    rows.iter().any(|r| !r.words.is_empty())
        && rows.iter().all(|r| r.sign == ' ' && r.n.checked_sub(1).and_then(|i| new.get(i)).is_some_and(|(words, _)| *words == r.words))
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
    fn a_tall_box_is_the_only_open_edit_that_fits_all_it_shows() {
        use serde_json::{Value, json};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cart.ts");
        let was: String = (1..=60).map(|n| format!("line {n}\n")).collect();
        std::fs::write(&file, &was).unwrap();
        let path = file.to_str().unwrap();
        let edit = |old: &str, new: &str| json!({"file_path": path, "old_string": old, "new_string": new});
        let screen = |body: &str, ask: &str| format!("{body}\n Do you want to {ask} cart.ts?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n");
        let told = |body: &str, calls: &[(&str, &Value)]| only(&screen(body, "make this edit to"), "cart.ts", calls.iter().copied());
        let first = edit("line 40\nline 41", "row 40\n\nrow 41");
        let body = " 40 -line 40\n 41 -line 41\n 40 +row 40\n 41 +\n 42 +row 41\n 43  line 42\n 44  line 43\n╌╌╌╌╌╌";
        let got = told(body, &[("Edit", &first)]).expect("it fits");
        assert_eq!((&got["tool"], &got["path"], &got["old"], &got["new"], &got["all"]), (&json!("Edit"), &json!(path), &first["old_string"], &first["new_string"], &json!(false)));
        // all it is given makes its id
        let mut every = first.clone();
        every["replace_all"] = json!(true);
        assert_ne!(told(body, &[("Edit", &every)]).unwrap()["id"], got["id"]);
        // another edit of the file that shows something else doesn't matter; one that fits as well does, whoever's it is
        let (elsewhere, wider) = (edit("line 9", "row 9"), edit("line 39\nline 40\nline 41", "line 39\nrow 40\n\nrow 41"));
        assert_eq!(told(body, &[("Edit", &elsewhere), ("Edit", &first)]).unwrap()["id"], got["id"]);
        for others in [[("Edit", &first), ("Edit", &first)], [("Edit", &first), ("Edit", &wider)]] { assert_eq!(told(body, &others), None, "of two nobody knows which"); }
        // not one that may be about this file in a way not known here
        let mut more = first.clone();
        more["mode"] = json!("fast");
        for other in [("MultiEdit", &first), ("Edit", &more)] { assert_eq!(told(body, &[("Edit", &first), other]), None); }
        // nothing changed is in view, or only a blank line; a line of another change, out of order, cut, or drawn unlike any
        for bad in [" 43  line 42\n 44  line 43", " 41 +\n 43  line 42", " 40 +row 40\n 42 +row 42", " 42 +row 41\n 40 +row 40",
            " 40 +row 4…", "row 40\n 41 +row 41", " 42 +row 41\n 43  line 44x", " 40 -line 42", " 9 +row 9", ""] {
            assert_eq!(told(bad, &[("Edit", &first)]), None, "{bad}");
        }
        // nor beside one that can't be worked out: claude may find its words in another way
        for asks in [edit("line “40”", "row 40"), edit("line 1", "row 1")] {
            for calls in [[("Edit", &first), ("Edit", &asks)], [("Edit", &asks), ("Edit", &first)]] { assert_eq!(told(body, &calls), None); }
        }
        // nor beside a command that may edit a file itself, in any order; another command doesn't matter
        let runs = |command: &str| json!({"command": command});
        for command in ["sed -i 's/line 40/row 40/' cart.ts", "cd src && /usr/bin/sed -i.bak s/a/b/ *.ts"] {
            for calls in [[("Edit", &first), ("Bash", &runs(command))], [("Bash", &runs(command)), ("Edit", &first)]] { assert_eq!(told(body, &calls), None, "{command}"); }
        }
        assert_eq!(told(body, &[("Edit", &first), ("Bash", &json!({}))]), None);
        assert_eq!(told(body, &[("Edit", &first), ("Bash", &runs("npm test -- used"))]).unwrap()["id"], got["id"]);
        // a line that wraps, at a space or in a word
        assert!(told(" 40 +row 40\n 41 +\n 42 +ro\n    w 41", &[("Edit", &first)]).is_some());
        // another file of that name's end, and an edit claude would refuse
        assert_eq!(only(&screen(body, "make this edit to"), "xcart.ts", [("Edit", &first)].into_iter()), None);
        assert_eq!(told(" 1 +row", &[("Edit", &edit("line 1", "row"))]), None, "it stands there more than once");
        // a file written anew: said so; one that is new has no signs, and stands at its numbers
        let write = json!({"file_path": path, "content": "row 1\nrow 2\n"});
        assert_eq!(told(" 1 +row 1\n 2 +row 2", &[("Write", &write)]).unwrap()["replaces"], true);
        std::fs::remove_file(&file).unwrap();
        let new = |body: &str| only(&screen(body, "create"), "cart.ts", [("Write", &write)].into_iter());
        assert_eq!(new(" 1 row 1\n 2 row 2").unwrap()["replaces"], false);
        assert_eq!((new(" 2 row 1"), new(" 1 row 1\n 3 row 2")), (None, None));
    }

    #[test]
    fn a_question_about_an_edit_names_its_file_however_it_wraps() {
        let named = |text: &str| edits(&Asks { text: text.into(), ..Default::default() });
        assert_eq!(named("Do you want to make this edit to\n /srv/shop/ca\n rt.ts?").as_deref(), Some("/srv/shop/cart.ts"));
        assert_eq!(named("Do you want to create a.rs?").as_deref(), Some("a.rs"));
        assert_eq!((named("Do you want to proceed?"), named("Do you want to create ?")), (None, None));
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
        assert!(!said_whole("Allow it? publish: docs", &json!({"include": "docs"})));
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
