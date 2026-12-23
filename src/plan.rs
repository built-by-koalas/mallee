//! A plan an agent made for the person to approve, the same for every agent: found in its turns,
//! read, commented on, and started. How each agent says one is `named` and `approved`; what its own
//! approval prompt looks like is `prompt`. The rest knows no agent. (plan/agent-plans has the evidence.)

use crate::{asks, mux, readers, types::Turn};
use mallee_driver::Asks;
use std::{io::Read as _, path::{Path, PathBuf}, time::Duration};

/// More than this is no plan to read beside a thread.
const CAP: u64 = 512 << 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum From {
    File(PathBuf),
    /// the words of the turn it was given in, where the agent keeps no file of it
    Turn(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub agent: String,
    pub from: From,
    /// a file's: when it changed (ns); a turn's: which
    pub version: u64,
    pub started: bool,
    /// the words claude's open call asks a yes for, beside the file they were in
    pub asked: Option<String>,
    /// the conversation's transcript, read again before a reply is sent
    pub log: PathBuf,
}

/// What a person says about a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Start,
    Comment { line: String, words: String },
}

impl Plan {
    /// Its version, and its file (its thread's, where it has none): what tells one shown from the next, in any thread.
    pub fn key(&self) -> (u64, String) {
        (self.version, match &self.from { From::File(_) => self.file().to_string(), From::Turn(_) => self.log.display().to_string() })
    }

    fn file(&self) -> &str {
        match &self.from { From::File(f) => f.to_str().unwrap_or(""), From::Turn(_) => "" }
    }

    /// Its markdown now.
    pub fn text(&self) -> String {
        self.read().unwrap_or_else(|| format!("{} is gone", self.file()))
    }

    fn read(&self) -> Option<String> {
        let text = match &self.from {
            From::Turn(text) => return Some(text.clone()),
            From::File(f) => read(f)?,
        };
        // the fields grok keeps over its plan are not the plan
        Some(match text.strip_prefix("---\n").and_then(|t| t.split_once("\n---\n")) {
            Some((_, body)) if self.agent == "grok" => body.trim_start().to_string(),
            _ => text,
        })
    }

    /// Whether a Start approves what the person was `shown`, and nothing else: the file could be read, says the same still, and is
    /// what claude asks about. A comment needs none of it.
    pub fn may_start(&self, shown: &str) -> Result<(), String> {
        let now = self.read().ok_or_else(|| unseen(&self.agent))?;
        if self.asked.as_ref().is_some_and(|a| !same(a, &now)) { return Err(unseen(&self.agent)); }
        if !same(shown, &now) { return Err(CHANGED.into()); }
        Ok(())
    }

    /// Whether claude's box, seen on its screen just now, asks for a yes to this plan: its open call is in the transcript by then,
    /// in these words. The box can stand there before its call was read, over a plan that was sent back.
    fn is_asked(&self) -> Result<(), String> {
        let turns = self.turns().unwrap_or_default();
        let call = turns.iter().rev().take_while(|t| t.kind != "asked").find(|t| t.name == "ExitPlanMode").filter(|t| matches!(t.status.as_str(), "" | "running"));
        let words = call.and_then(|t| t.plan.as_deref()).filter(|w| !w.trim().is_empty());
        words.filter(|w| self.read().is_some_and(|now| same(w, &now))).map(|_| ()).ok_or_else(|| unseen(&self.agent))
    }

    /// `reply` about it as words, for an agent not at its own approval.
    pub fn words(&self, reply: &Reply) -> String {
        match reply {
            Reply::Start => start_words(self.file()),
            Reply::Comment { line, words } => comment_words(self.file(), line, words),
        }
    }

    /// Whether it is as it was found, and still the one that waits: a file changed since, or a plan given
    /// after it, is one not yet seen. Reads the whole transcript.
    pub fn current(&self) -> bool {
        if let From::File(f) = &self.from && changed(f) != Some(self.version) { return false; }
        // a transcript on another machine, or one not read by its file alone, has nothing more to say
        self.again().is_none_or(|now| now.from == self.from && !now.started)
    }

    /// Whether claude's last call still asks for a yes to these `words`, wherever its file is by now. Reads the whole transcript.
    pub fn still_asks(&self, words: &str) -> bool {
        self.again().is_none_or(|now| !now.started && match &now.from { From::Turn(text) => text == words, From::File(_) => now.asked.as_deref() == Some(words) })
    }

    /// The plan its transcript gives last. None: nothing to read again.
    fn again(&self) -> Option<Plan> { find(&self.agent, &self.log, self.turns()?.iter()) }

    /// Its transcript, read anew. None: there is none.
    fn turns(&self) -> Option<Vec<Turn>> {
        let agent = crate::agents::AGENTS.iter().find(|a| **a == self.agent && !self.log.as_os_str().is_empty())?;
        let id = self.log.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Some(readers::read(&readers::Conversation { agent, id, file: self.log.clone(), ..Default::default() }))
    }
}

/// To whoever says yes to a plan that `agent` may not be asking about.
pub fn unseen(agent: &str) -> String { format!("This plan can't be approved from here: {agent} may be asking about another version. Answer it in the terminal.") }

/// Line by line: line breaks of another kind, or spaces before them, are no other plan.
fn same(a: &str, b: &str) -> bool { a.trim().lines().map(str::trim_end).eq(b.trim().lines().map(str::trim_end)) }

/// The file opened once and checked as opened: one swapped after it was found, or a folder on the way to
/// it, for a link, or for a pipe that would wait for a writer, is not read. Its path has no links (owned).
fn read(file: &Path) -> Option<String> {
    let file = open_unlinked(file)?;
    file.metadata().ok().filter(|m| m.is_file() && m.len() <= CAP)?;
    let mut text = Vec::new();
    file.take(CAP).read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

#[cfg(target_os = "macos")]
fn open_unlinked(file: &Path) -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    const O_NOFOLLOW_ANY: i32 = 0x2000_0000; // sys/fcntl.h
    std::fs::File::options().read(true).custom_flags(O_NOFOLLOW_ANY | rustix::fs::OFlags::NONBLOCK.bits() as i32).open(file).ok()
}

#[cfg(target_os = "linux")]
fn open_unlinked(file: &Path) -> Option<std::fs::File> {
    use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
    openat2(CWD, file, OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty(), ResolveFlags::NO_SYMLINKS).ok().map(Into::into)
}

/// When a plan's file changed (ns); None for what is not one: a link, a folder, too long, not there.
fn changed(file: &Path) -> Option<u64> {
    let m = std::fs::symlink_metadata(file).ok().filter(|m| m.is_file() && m.len() <= CAP)?;
    Some(m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64)
}

/// Where mallee asks an agent with no plan of its own to write one.
fn asked_dir(agent: &str) -> PathBuf {
    match agent {
        // the one folder its Plan agent may write in
        "opencode" => opencode_dir(),
        _ => crate::data_dir().join("plans"),
    }
}

fn opencode_dir() -> PathBuf {
    readers::home().join(".opencode").join("plan")
}

/// The folders a plan of this conversation can be in: its agent's for plans, its own session's, mallee's.
fn folders(agent: &str, transcript: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![asked_dir(agent)];
    match agent {
        "claude" => {
            dirs.push(readers::home().join(".claude").join("plans"));
            // an account's own: <its home>/projects/<folder>/<id>.jsonl
            dirs.extend(transcript.ancestors().nth(3).filter(|_| transcript.ancestors().nth(2).is_some_and(|p| p.ends_with("projects"))).map(|h| h.join("plans")));
            dirs.extend(transcript.parent().map(Path::to_path_buf));
        }
        "grok" => dirs.push(readers::home().join(".cursor").join("plans")),
        // brain/<id>/.system_generated/logs/transcript_full.jsonl
        "agy" => dirs.extend(transcript.ancestors().nth(3).map(Path::to_path_buf)),
        _ => {}
    }
    dirs.retain(|d| d.is_absolute() && d.parent().is_some());
    dirs
}

/// A path a transcript names, as a plan's, resolved: a file itself (no link, on the way to it neither out of the
/// folder) in one of `dirs`.
fn owned(file: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let file = Path::new(file);
    if !file.is_absolute() { return None; }
    changed(file)?;
    let real = file.canonicalize().ok()?;
    dirs.iter().filter_map(|d| d.canonicalize().ok()).any(|d| real.starts_with(&d)).then_some(real)
}

fn writes(t: &Turn) -> bool {
    t.kind == "tool" && matches!(t.name.to_lowercase().as_str(), "write" | "edit" | "multiedit" | "strreplace" | "write_file" | "edit_file" | "patch" | "apply_patch")
}

/// The file ending in `name` a command puts there: cp's or mv's last word, tee's, or what `>` goes to. One
/// that only reads it does not give a plan.
// ponytail: words by spaces, not a shell's reading; a path with spaces, or one written by a script, is missed
fn put<'a>(command: &'a str, name: &str) -> Option<&'a str> {
    let word = |w: &'a str| Some(w.trim_matches(['\'', '"', '(', ')'])).filter(|w| w.starts_with('/') && w.ends_with(name));
    command.split(['\n', ';', '&', '|']).rev().find_map(|part| {
        let to = part.split('>').skip(1).find_map(|t| word(t.split_whitespace().next()?));
        let copies = || matches!(part.split_whitespace().next(), Some("cp" | "mv" | "tee" | "install")).then(|| word(part.split('>').next()?.split_whitespace().last()?)).flatten();
        to.or_else(copies)
    })
}

/// The file a turn says its agent's plan is in, for agents that say one so. One given as words in a
/// turn (claude's ExitPlanMode, codex's <proposed_plan>, grok's CreatePlan, agy's file it wants feedback on)
/// has them in `Turn::plan`; a to-do list (TodoWrite, update_plan, update_steps) is neither.
fn named<'a>(agent: &str, t: &'a Turn) -> Option<&'a str> {
    const NAME: &str = "/plan-for-review.md";
    match agent {
        // its plan plugin's file: written, or put there by a command
        "claude" if writes(t) && t.file.ends_with(NAME) => Some(&t.file),
        "claude" if t.kind == "tool" => put(&t.note, NAME),
        // the file grok keeps its plan in, which it edits when asked to revise it
        "grok" if writes(t) && t.file.ends_with(".plan.md") => Some(&t.file),
        _ => None,
    }
}

/// Whether what the person said started the plan: mallee's words, or what an agent's own approval says for them.
fn approved(agent: &str, text: &str) -> bool {
    let text = bare(text);
    text.starts_with(START) || match agent {
        "grok" => text.contains("\nImplement the plan as specified, it is attached for your reference."),
        "codex" => text.trim_end() == "Implement the plan.",
        _ => false,
    }
}

/// Whether words said at `at` came after the file's version (ns), beside their order in the thread.
/// grok's turns say only the minute, and it marks its steps done in the file: for it their order tells.
// ponytail: a turn's time is in seconds; a new version in Start's own second stays hidden
fn said_after(agent: &str, at: &str, version: u64) -> bool {
    agent == "grok" || crate::types::seconds(at).is_none_or(|at| at >= (version / 1_000_000_000) as i64)
}

/// The plan an agent last gave for approval in a conversation, whether or not it is started: the file or
/// words it gave, and "started" once the person said so after it last changed.
pub fn find<'a, I>(agent: &str, transcript: &Path, turns: I) -> Option<Plan>
where
    I: DoubleEndedIterator<Item = &'a Turn> + Clone,
{
    let dirs = std::cell::OnceCell::new();
    let own = |f: &str| owned(f, dirs.get_or_init(|| folders(agent, transcript)));
    let asked_in = asked_dir(agent);
    let (n, from, asked) = turns.clone().rev().find_map(|t| {
        let given = t.plan.as_deref();
        let file = named(agent, t)
            .or_else(|| (given.is_some() || writes(t) && Path::new(&t.file).starts_with(&asked_in)).then_some(t.file.as_str()))
            .filter(|f| !f.is_empty());
        let from = file.and_then(&own).map(From::File).or_else(|| given.map(|p| From::Turn(p.to_string())))?;
        let open = t.name == "ExitPlanMode" && matches!(t.status.as_str(), "" | "running") && matches!(from, From::File(_));
        Some((t.n, from, given.filter(|_| open).map(String::from)))
    })?;
    // an edit of the same file since: a later change of it than the turn that gave it
    let file = match &from { From::File(f) => f.to_str(), From::Turn(_) => None };
    let last = file.and_then(|f| turns.clone().rev().find(|t| writes(t) && own(&t.file).is_some_and(|o| o.as_path() == Path::new(f)))).map_or(n, |t| t.n.max(n));
    let version = match &from { From::File(f) => changed(f)?, From::Turn(_) => n };
    let started = turns.into_iter().any(|t| {
        // claude's own approval is its call's result
        (t.n == n && t.name == "ExitPlanMode" && t.status == "ok")
            || t.n > last && t.kind == "asked" && approved(agent, &t.text)
                && (file.is_none() || said_after(agent, &t.at, version))
    });
    Some(Plan { agent: agent.into(), from, version, started, asked, log: transcript.into() })
}

/// The plan waiting for the person: none once it is started.
pub fn waiting<'a, I>(agent: &str, transcript: &Path, turns: I) -> Option<Plan>
where
    I: DoubleEndedIterator<Item = &'a Turn> + Clone,
{
    find(agent, transcript, turns).filter(|p| !p.started)
}

// ---- what is said about one ----

const START: &str = "Start the plan";
const ON: &str = "On the plan: ";
const ASKED: &str = "\n\nIf this asks for a plan, write it as Markdown to ";
const ASKED_END: &str = " for me to approve, and change nothing else until I say to start it.";

/// agy, in its plan mode, keeps what is said with its /plan before it.
fn bare(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix("/plan ").map_or(text, str::trim_start)
}

/// A thread's title without the request `ask` put after your words, which a title can hold in part.
pub fn title(asked: &str) -> &str {
    let request = ASKED.trim();
    let at = asked.find(request).or_else(|| {
        // cut short: what it ends with is how the request begins
        let end = asked.trim_end_matches('…');
        (end.len() < asked.len()).then(|| (8..request.len()).rev().filter(|&n| request.is_char_boundary(n)).find(|&n| end.ends_with(&request[..n])).map(|n| end.len() - n)).flatten()
    });
    at.map_or(asked, |at| asked[..at].trim_end())
}

/// Words said to an agent with no plan of its own, asking for one in a file mallee then shows. None where
/// the agent has its own. The file is new for each ask, in a folder only the person reads.
pub fn ask(agent: &str, words: &str) -> Option<String> {
    if !matches!(agent, "opencode" | "pi") || words.trim_start().starts_with('/') { return None; }
    let dir = asked_dir(agent);
    std::fs::create_dir_all(&dir).ok()?;
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some(format!("{words}{ASKED}{}{ASKED_END}", dir.join(format!("mallee-{at:x}.md")).display()))
}

/// Start, as claude's own plan box sends it: its words, and the note its plan plugin puts beside
/// them, which mallee, typing into an agent, can only send with them.
pub fn start_words(file: &str) -> String {
    if file.is_empty() { return format!("{START}\n\nThe plan is the last one you gave here."); }
    format!("{START}\n\nThe plan is in {file}. Read it again first, since the user may have edited it.")
}

/// A comment on a line of the plan, as claude's own plan box sends it (see start_words).
pub fn comment_words(file: &str, line: &str, words: &str) -> String {
    let line = serde_json::to_string(line).unwrap_or_default();
    let (of, how) = if file.is_empty() { ("the plan", "Give the whole plan again, changed") } else { (file, "Edit that file") };
    format!("{ON}{words}\n\nA message that begins \"{ON}\" comments on this line of {of}, quoted as data: {line}\n{how} only where the comment calls for it, and reply in one short sentence. Don't start the plan unless they say to.")
}

/// What a person's message about a plan actually said, without the instructions mallee put with it;
/// `None` for any other message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said<'a> {
    Start,
    Comment { line: String, words: &'a str },
    /// asked for a plan (see ask)
    Asked(&'a str),
}

const LINE: &str = "On the line ";

/// The JSON string `text` begins with, and the words after its ": ".
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut read = serde_json::Deserializer::from_str(text).into_iter::<String>();
    let line = read.next()?.ok()?;
    Some((line, text[read.byte_offset()..].strip_prefix(": ").filter(|w| !w.is_empty())?))
}

pub fn said(text: &str) -> Option<Said<'_>> {
    let text = bare(text);
    if let Some(words) = text.strip_suffix(ASKED_END).and_then(|t| t.rsplit_once(ASKED)) { return Some(Said::Asked(words.0)); }
    if let Some(rest) = text.strip_prefix(START).and_then(|t| t.strip_prefix("\n\nThe plan is ")) {
        return (rest == "the last one you gave here." || rest.starts_with("in ") && rest.ends_with(". Read it again first, since the user may have edited it.")).then_some(Said::Start);
    }
    // as claude and grok are told it, at their own approval
    if let Some((line, words)) = text.strip_prefix(LINE).and_then(quoted) { return Some(Said::Comment { line, words }); }
    let (words, tail) = text.strip_prefix(ON)?.split_once("\n\nA message that begins \"On the plan: \" comments on this line of ")?;
    let tail = tail.strip_suffix(" only where the comment calls for it, and reply in one short sentence. Don't start the plan unless they say to.")?;
    let (_, quoted) = tail.rsplit_once('\n')?.0.rsplit_once(", quoted as data: ")?;
    Some(Said::Comment { line: serde_json::from_str(quoted).ok()?, words })
}

/// What a person said as they are shown it: a word about a plan without what mallee told the agent with it.
pub fn shown(text: &str) -> std::borrow::Cow<'_, str> {
    match said(text) {
        Some(Said::Start) => START.into(),
        Some(Said::Comment { line, words }) => format!("On the plan, “{line}”:\n{words}").into(),
        Some(Said::Asked(words)) => words.into(),
        None => text.into(),
    }
}

/// The line of the plan's markdown a row of it as drawn is part of (a long line is drawn on several),
/// its marks before it dropped, as claude's box quotes it; empty for a blank row.
pub fn quote(plan: &str, row: &str) -> String {
    let bare = |t: &str| t.chars().filter(|c| !"`*_•◦▪".contains(*c)).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let row = bare(row);
    if row.is_empty() { return row; }
    // ponytail: the first line holding the row; a short row said on two lines finds the first
    let unmarked = |l: &str| l.trim().trim_start_matches(['#', '-', '*', '+', '>', ' ']).to_string();
    plan.lines().map(unmarked).find(|l| bare(l) == row).or_else(|| plan.lines().map(unmarked).find(|l| bare(l).contains(&row)))
        .unwrap_or(row)
}

/// A line of the plan's markdown as a comment quotes it: that line, not an earlier one like it.
pub fn quote_line(line: &str) -> String {
    quote(line, line.trim().trim_start_matches(['#', '-', '*', '+', '>', ' ']))
}

/// Its steps, each line as it stands and as it is shown: the numbered headings, where it has none the numbered
/// items at the edge, else the bullets there.
pub fn steps(plan: &str) -> Vec<(&str, String)> {
    let mut code = false;
    let lines: Vec<&str> = plan.lines().filter(|l| {
        let fence = l.starts_with("```") || l.starts_with("~~~");
        code ^= fence;
        !fence && !code
    }).collect();
    let numbered = |l: &str| -> Option<String> {
        let l = l.trim_start_matches(['*', '_']);
        let step = l.strip_prefix("Step ");
        let rest = step.unwrap_or(l).trim_start_matches(|c: char| c.is_ascii_digit());
        if rest.len() == step.unwrap_or(l).len() { return None; }
        let words = rest.trim_start_matches(['.', ')', ':', '*', '_']);
        // "2.5 times" is no second step
        (words.starts_with(' ') && (step.is_some() || rest.starts_with(['.', ')', ':']))).then(|| words.trim_start_matches([' ', '—', '–', '-', ':']).into())
    };
    let heading = |l: &str| l.strip_prefix('#').and_then(|l| numbered(l.trim_start_matches('#').trim_start()));
    let bullet = |l: &str| ["- ", "* ", "+ "].iter().find_map(|m| l.strip_prefix(m)).map(|l| ["[ ] ", "[x] "].iter().find_map(|m| l.strip_prefix(m)).unwrap_or(l).to_string());
    let of = |is: &dyn Fn(&str) -> Option<String>| lines.iter().filter_map(|l| Some((*l, is(l)?.replace("**", "").replace('`', "").trim().to_string()))).filter(|(_, t)| !t.is_empty()).collect::<Vec<_>>();
    [of(&heading), of(&numbered), of(&bullet)].into_iter().find(|s| !s.is_empty()).unwrap_or_default()
}

// ---- said to the agent ----

/// What a reply gets for a plan that is no longer the one shown.
pub const CHANGED: &str = "The plan changed. Look at it again first. Nothing was sent.";

/// What a reply is to what an agent's screen asks.
#[derive(Debug, PartialEq)]
enum Through {
    /// its own approval of the plan, answered so
    Prompt(asks::Reply),
    /// its approval put away with this, then the words said
    Away(asks::Reply),
}

/// How `reply` goes through an agent's own approval of its plan. None for any other question: a
/// permission, a folder to trust, a choice about the task is never answered by Start.
fn prompt(agent: &str, a: &Asks, reply: &Reply) -> Option<Through> {
    let option = |is: &dyn Fn(&str) -> bool| a.options.iter().position(|o| is(o)).map(|i| i as u64 + 1);
    let choose = |n: u64| asks::Reply::Choices(vec![n]);
    let said = |line: &str, words: &str| asks::Reply::Words(format!("{LINE}{}: {words}", serde_json::to_string(line).unwrap_or_default()));
    if !a.ticked.is_empty() { return None; }
    match (agent, reply) {
        // the least it can be given: each edit is still asked
        ("claude", _) if a.text.contains("Would you like to proceed?") => {
            option(&|o| o.starts_with("Tell Claude what to change"))?;
            let yes = option(&|o| o == "Yes, manually approve edits")?;
            Some(Through::Prompt(match reply { Reply::Start => choose(yes), Reply::Comment { line, words } => said(line, words) }))
        }
        ("codex", _) if a.text.contains("Implement this plan?") => {
            let (yes, no) = (option(&|o| o.starts_with("Yes, implement this plan"))?, option(&|o| o.starts_with("No, stay in Plan mode"))?);
            Some(match reply { Reply::Start => Through::Prompt(choose(yes)), Reply::Comment { .. } => Through::Away(choose(no)) })
        }
        ("grok", _) if a.text == mallee_driver::asks::GROK_PLAN && a.own == "s" => Some(Through::Prompt(match reply {
            Reply::Start => choose(option(&|o| o.starts_with("Approve"))?),
            Reply::Comment { line, words } => said(line, words),
        })),
        _ => None,
    }
}

/// Whether what an agent asks is its own approval of its plan, which Start and a comment answer.
pub fn approval(agent: &str, a: &Asks) -> bool {
    prompt(agent, a, &Reply::Start).is_some()
}

/// Whether it is claude's question about its plan, in the words of an older claude too. The screen has not all of that plan: a yes is
/// given only where the words of its call are shown (`Session::plan_question`), so not in a list or on a helper's card.
pub fn claudes(agent: &str, a: &Asks) -> bool {
    agent == "claude" && a.text.contains("Would you like to proceed?") && a.options.iter().any(|o| o == "Yes, manually approve edits")
}

/// Whether an agent's own screen asks for a yes to its plan, by its question alone, whatever its options have become.
pub fn wants_yes(agent: &str, a: &Asks) -> bool {
    match agent {
        "claude" => a.text.contains("Would you like to proceed?"),
        "codex" => a.text.contains("Implement this plan?"),
        "grok" => a.text == mallee_driver::asks::GROK_PLAN,
        _ => false,
    }
}

/// Says `reply` about `plan` to the agent in `pane`: through the agent's own approval of that plan while
/// it is open, otherwise as words, by `say`. Err, nothing sent, while it asks anything else, or when the
/// plan changed since it was shown.
pub fn deliver(pane: &mux::Pane, plan: &Plan, reply: &Reply, say: impl FnOnce(&str) -> Result<(), String>) -> Result<(), String> {
    if plan.started || !plan.current() { return Err(CHANGED.into()); }
    let words = plan.words(reply);
    if !pane.stream.is_empty() {
        return match crate::sub::observe(pane).1 {
            Some(_) => Err("Answer the pending question first. Nothing was sent.".into()),
            None => say(&words),
        };
    }
    let (id, agent) = (pane.id.as_str(), plan.agent.as_str());
    let screen = mux::capture(id);
    if let Some(a) = asks::on_pane(id, agent, &screen) {
        if *reply == Reply::Start && claudes(agent, &a) { plan.is_asked()?; }
        return match prompt(agent, &a, reply).ok_or("Answer the pending question first. Nothing was sent.")? {
            Through::Prompt(r) => asks::reply(id, agent, &a, &r),
            Through::Away(r) => {
                asks::reply(id, agent, &a, &r)?;
                std::thread::sleep(Duration::from_millis(400));
                let no_went = |e| no_went(asks::taken(id), e);
                unasked(pane, agent).map_err(no_went)?;
                say(&words).map_err(no_went)
            }
        };
    }
    // at grok's review a typed letter is a key: "a" approves. Seen but not read (a screen it draws anew) is no prompt
    if agent == "grok" && screen.lines().rev().filter(|l| !l.trim().is_empty()).take(6).any(|l| l.contains("· plan approval")) { return Err("mallee cannot read grok's review of its plan. Answer it in Terminal. Nothing was sent.".into()); }
    // opencode's Plan agent refuses to build until it is switched
    if agent == "opencode" && *reply == Reply::Start { build(pane)?; }
    say(&words)
}

/// Why a comment didn't follow the no that put the approval away.
fn no_went(taken: bool, e: String) -> String { crate::sub::after_answer(taken, "The no went.", "Your comment was not sent.", e) }

/// The agent's screen, or Err while it asks something: keys and Enter would answer that.
fn unasked(pane: &mux::Pane, agent: &str) -> Result<String, String> {
    let screen = mux::capture(&pane.id);
    match asks::on_pane(&pane.id, agent, &screen) {
        Some(_) => Err("Answer the pending question first. Nothing was sent.".into()),
        None => Ok(screen),
    }
}

/// opencode out of its Plan agent, seen on its screen before anything is said.
fn build(pane: &mux::Pane) -> Result<(), String> {
    let _input = mux::input(&pane.id)?;
    for _ in 0..4 {
        match crate::live::mode("opencode", &unasked(pane, "opencode")?).as_deref() {
            Some("build") => return Ok(()),
            // an agent of the person's own, or one mallee cannot read
            None => return Err("mallee cannot see which agent opencode is on. Switch it to Build in Terminal, then start.".into()),
            Some(_) => {}
        }
        mux::next_mode(&pane.id, "opencode")?;
    }
    Err("opencode would not leave its Plan agent. Nothing was sent.".into())
}

#[cfg(test)]
mod tests;
