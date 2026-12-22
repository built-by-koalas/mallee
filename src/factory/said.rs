//! What a run says to the person, in the same words in every app: its title and state, what it asks, and what
//! became of an answer since. Read from the run alone; nothing here draws, sends or changes anything.
//!
//! What a run keeps is not reworded where it is made: agents are told it, and an approval is held to a hash of it.
use super::{Ask, AskKind, Attempt, Choose, Evidence, Host, Mode, Pick, READY, Run, RunState};
use crate::sub::State;

/// The goal's first line. A review can be started with none.
pub fn title(run: &Run) -> &str {
    let goal = run.setup.input.goal.lines().map(str::trim).find(|l| !l.is_empty());
    goal.unwrap_or(&run.setup.workflow.title)
}

pub fn state(run: &Run) -> State {
    match run.state {
        RunState::Preparing | RunState::Working | RunState::Stopping => State::Working,
        RunState::NeedsYou | RunState::Unknown { .. } => State::Waiting,
        RunState::Finished { .. } => State::Done,
        RunState::Stopped { .. } => State::Idle,
    }
}

/// What the run asks the person now. Its last question stays in its file while it stops, or is not known to go on:
/// no answer to it would count.
pub fn asked(run: &Run) -> Option<&Ask> {
    run.ask.as_ref().filter(|_| run.state == RunState::NeedsYou)
}

/// What a question is about and how that stands, where it says both: `Plan v2`, `head 3f9e1c2`, `proof.txt <hash>`.
pub fn stands(bound: &str) -> Option<(&str, &str)> {
    let (what, at) = bound.rsplit_once(' ')?;
    let version = at.strip_prefix('v').is_some_and(|v| v.parse::<i64>().is_ok());
    let hash = at.len() >= 7 && at.chars().all(|c| c.is_ascii_hexdigit());
    (version || hash).then_some((what, at))
}

/// One thing a question is about, for the person. A file's hash says nothing to them: its name does.
pub fn shown(bound: &str) -> String {
    match stands(bound) {
        Some((what, at)) if at.len() == 12 => what.into(),
        Some(("head", at)) => format!("commit {at}"),
        _ => match (bound.strip_suffix(" active minutes"), bound.strip_prefix("returns ")) {
            (Some(n), _) => format!("{n} min of work"),
            (_, Some(used)) => format!("{used} returns"),
            _ => bound.into(),
        },
    }
}

/// This machine, on the factory's pages.
pub const HERE: &str = "this computer";

/// Where a run works.
pub fn place(host: &Host) -> &str {
    if host.name == mallee_machines::machines::LOCAL { HERE } else { &host.label }
}

/// What is missing before a start, which names this machine as the rest of the app does.
pub fn here(words: &str) -> String { words.replace(crate::places::this_host(), HERE) }

/// How a run ends.
pub fn finish(ends: &str) -> &str { if ends == READY { "Ready for a PR" } else { ends } }

/// Why a step was left out.
pub fn skip(why: &str) -> String {
    match why.strip_suffix(" is in your message") {
        Some("repro") => "you gave the steps at the start".into(),
        Some(what) => format!("you gave the {what} at the start"),
        None => why.into(),
    }
}

/// When a step is done. The template's own words are what its agent is told; a project's are shown as written.
pub fn plain(done: &str) -> &str {
    match done {
        "Demonstrate the reported failure on the base revision." => "Show the reported failure without a fix.",
        "Write scope, excluded cases and expected proof in a note." => "Write what's in, what's out and how to prove it.",
        "Supply the test-only commit and the candidate." => "Commit a failing test, then the fix.",
        "Prove the regression and run the suite." => "Same test fails without the fix, passes with it; all tests pass.",
        "Compare the diff to the plan and record findings." => "A fresh review against the plan and the rules.",
        "Attach evidence for each acceptance criterion." => "Try it and compare with what was asked.",
        "Confirm fixes and decide on the exact change." => "Look at the fixes and approve the commit for a PR.",
        _ => done,
    }
}

/// The commit an approval is of, once something was edited.
fn commit(ask: &Ask) -> Option<&str> {
    if ask.kind != AskKind::Approve { return None; }
    ask.bound.iter().filter_map(|b| stands(b)).find(|(what, at)| *what == "head" && at.len() == 7).map(|(_, at)| at)
}

/// The line over a question.
pub fn heading(ask: &Ask) -> String {
    match ask.title.strip_suffix(" asks you") {
        Some(step) if ask.kind == AskKind::Approve => format!("{step} · you decide"),
        _ => ask.title.clone(),
    }
}

/// The question itself, with all that it adds: fixes it confirms, warnings, checks the change edits.
pub fn question(run: &Run, ask: &Ask) -> String {
    let steps = &run.setup.workflow.steps;
    let parts = steps.iter().position(|s| s.id == ask.key.step).filter(|_| ask.kind == AskKind::Approve).and_then(|i| {
        let (lead, rest) = ask.question.split_once("? ")?;
        Some((i, lead, rest.strip_prefix(steps[i].done.as_str())?))
    });
    let Some((i, lead, more)) = parts else { return ask.question.clone() };
    let (done, own) = (plain(&steps[i].done), plain(&steps[i].done) == steps[i].done);
    match commit(ask) {
        Some(_) if i + 1 == steps.len() && run.setup.ends == READY => {
            let done = if own { format!(" {done}") } else { String::new() };
            format!("Approve this commit as ready for a PR?{done}{more}")
        }
        Some(at) => format!("Approve commit {at}? {done}{more}"),
        None => format!("{lead}? {done}{more}"),
    }
}

/// An option's name, and what it does.
pub fn option(run: &Run, ask: &Ask, o: &Choose) -> (String, String) {
    let at = commit(ask);
    let label = match at {
        Some(at) if o.pick == Pick::Approve => format!("Approve commit {at}"),
        _ => o.label.clone(),
    };
    let w = &run.setup.workflow;
    // Only a step that edits makes another commit, which nothing was checked on.
    let edits = || {
        let to = w.steps.iter().find(|s| s.id == ask.key.step).and_then(|s| s.on_fail.as_ref());
        let owner = w.steps.iter().find(|s| Some(&s.id) == to).map(|s| &s.owner);
        owner.and_then(|o| w.roles.get(o)).is_some_and(|r| r.mode == Mode::Edits)
    };
    let does = if o.consequence == READY { "Marks it ready and drafts the PR".into() }
        else if at.is_some() && o.pick == Pick::SendBack && edits() { "Give a reason; the checks no longer count".into() }
        else { o.consequence.clone() };
    (label, does)
}

/// What moved between two askings: from `Plan v2` to `Plan v3`, `Plan changed to v3`. None when nothing named did.
pub fn moved(was: &[String], now: &[String]) -> Option<String> {
    let old: Vec<_> = was.iter().filter_map(|b| stands(b)).collect();
    let (what, at) = now.iter().filter_map(|b| stands(b)).find(|(what, at)| old.iter().any(|(w, a)| w == what && a != at))?;
    Some(match (what, at.len()) {
        (_, 12) => format!("{what} changed"),
        ("head", _) => format!("The branch moved to {at}"),
        _ => format!("{what} changed to {at}"),
    })
}

/// Why a choice made on the question `was` is let go, now that `now` is asked.
pub fn since(was: &Ask, now: Option<&Ask>) -> String {
    match now {
        None => "This is no longer asked".into(),
        Some(now) => moved(&was.bound, &now.bound).filter(|_| was.key.step == now.key.step).unwrap_or_else(|| "The question changed".into()),
    }
}

/// An approval given and asked for again: what it was of has changed since, so it no longer counts. What is said of
/// it, and when it was given.
pub fn lapsed(run: &Run) -> Option<(String, i64)> {
    let ask = asked(run)?;
    // A step can ask more than one kind of question; the title tells them apart.
    let last = run.answered.iter().rev().find(|a| a.key.step == ask.key.step && a.title == ask.title)?;
    (last.pick == Pick::Approve && last.key != ask.key).then(|| {
        // Not always one of the things named: a check or the worktree can have changed. Older answers name none.
        let said = moved(&last.bound, &ask.bound).unwrap_or_else(|| "What you approved has changed since".into());
        (format!("{said}. Your approval no longer counts."), last.at)
    })
}

/// The last review left: its attempt, slug, findings and how many of them block.
pub fn reviewed(run: &Run) -> Option<(&Attempt, &str, usize, usize)> {
    let mut reviews = run.steps.iter().flat_map(|s| &s.attempts).filter_map(|a| {
        a.evidence.iter().rev().find_map(|e| match e {
            Evidence::Review { slug, findings, blockers, .. } => Some((a, slug.as_str(), *findings, *blockers)),
            _ => None,
        })
    });
    reviews.next_back()
}

/// A command line as its words. Mallee runs it with no shell, so quotes only hold spaces together.
pub fn words(line: &str) -> Result<Vec<String>, String> {
    let (mut out, mut word, mut quote) = (vec![], None::<String>, None);
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.get_or_insert_default().push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => out.extend(word.take()),
            None => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("A quote is not closed.".into());
    }
    out.extend(word);
    if out.iter().any(|w| matches!(w.as_str(), "|" | "||" | "&&" | ";" | ">" | "<")) {
        return Err("A check is one command, run with no shell. Put more than one in a script.".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::{Answered, AskKey, AskKind, BUG_FIX, Base, FILE, Host, Input, Origin, Preview, RunStep, parse};
    use super::*;
    use serde_json::json;

    fn bounds(all: &[&str]) -> Vec<String> { all.iter().map(|b| (*b).to_owned()).collect() }

    /// Asked at `step`, about `bound`. `inputs` is what its key holds of all that was shown.
    fn ask(step: &str, bound: &[&str], inputs: &str) -> Ask {
        Ask {
            key: AskKey { run: "0a1b2c3d".into(), step: step.into(), attempt: 1, inputs: inputs.into() },
            kind: AskKind::Approve,
            title: "Plan asks you".into(),
            question: "Approve it?".into(),
            recommend: None,
            why: String::new(),
            bound: bounds(bound),
            diff: None,
            options: vec![],
        }
    }

    fn answered(ask: &Ask, pick: Pick) -> Answered {
        Answered { key: ask.key.clone(), title: ask.title.clone(), pick, reason: String::new(), at: 1_700_000_000, bound: ask.bound.clone() }
    }

    /// Bug fix, waiting on `ask`.
    fn run(ask: Option<Ask>) -> Run {
        let setup = Preview {
            workflow: parse(BUG_FIX, FILE, Origin::Template).unwrap().remove(0),
            input: Input { goal: "\n  Keep my draft\nwhen I switch threads".into(), ..Input::default() },
            base: Base { name: "main".into(), commit: "a81c2e4f00".into() },
            host: Host { name: "local".into(), label: "this Mac".into(), ssh: None },
            branch: None, steps: vec![], commands: vec![], leaves: vec![], stops: vec![], ends: "Ready for PR".into(), gaps: vec![],
        };
        serde_json::from_value(json!({
            "id": "0a1b2c3d", "thread": "factory:0a1b2c3d", "revision": 1, "setup": setup, "rules": "", "mallee": "0", "root": "/dev/null/garden",
            "worktree": null, "head": null, "state": {"kind": "needs_you"}, "active_seconds": 0, "limit_seconds": 1800, "returns_used": 0,
            "returns_allowed": 2, "at": "plan", "steps": [], "prepared": [], "ask": ask, "answered": [], "fixed": [], "path": [], "pr_draft": null,
            "started": 0, "changed": 0, "returned": null, "own_checks": null, "stop": false, "launched": 0,
        })).unwrap()
    }

    #[test]
    fn a_title_is_the_goals_first_words_or_the_workflows() {
        let mut r = run(None);
        assert_eq!(title(&r), "Keep my draft");
        r.setup.input.goal = " \n".into();
        assert_eq!(title(&r), r.setup.workflow.title);
    }

    #[test]
    fn a_run_not_known_to_go_on_waits_for_you() {
        let mut r = run(None);
        let why = || "gone".to_owned();
        for (s, says) in [
            (RunState::Preparing, State::Working), (RunState::Working, State::Working), (RunState::Stopping, State::Working),
            (RunState::NeedsYou, State::Waiting), (RunState::Unknown { why: why() }, State::Waiting),
            (RunState::Finished { ends: "Ready for PR".into() }, State::Done), (RunState::Stopped { why: why() }, State::Idle),
        ] {
            r.state = s;
            assert_eq!(state(&r), says, "{:?}", r.state);
        }
    }

    #[test]
    fn a_question_is_asked_only_while_an_answer_counts() {
        let mut r = run(Some(ask("plan", &["Plan v2"], "a")));
        assert_eq!(asked(&r), r.ask.as_ref());
        for s in [RunState::Stopping, RunState::Unknown { why: "gone".into() }, RunState::Stopped { why: "you".into() }] {
            r.state = s;
            assert_eq!(asked(&r), None, "{:?}", r.state);
        }
    }

    #[test]
    fn only_a_version_or_a_hash_says_how_a_thing_stands() {
        assert_eq!(stands("Plan v2"), Some(("Plan", "v2")));
        assert_eq!(stands("head 3f9e1c2"), Some(("head", "3f9e1c2")));
        for plain in ["tests/a.sh", "The evidence proof.txt is gone", "Plan vast", "head abc"] { assert_eq!(stands(plain), None, "{plain}"); }
    }

    #[test]
    fn a_files_hash_is_left_out() {
        for (bound, says) in [("my proof.txt 0a1b2c3d4e5f", "my proof.txt"), ("Plan v2", "Plan v2"), ("head 3f9e1c2", "commit 3f9e1c2"), ("30 active minutes", "30 min of work"), ("returns 2 of 2", "2 of 2 returns")] {
            assert_eq!(shown(bound), says);
        }
    }

    #[test]
    fn the_templates_words_are_shown_plainly_and_a_projects_as_written() {
        let steps = parse(BUG_FIX, FILE, Origin::Template).unwrap().remove(0).steps;
        let same: Vec<_> = steps.iter().filter(|s| plain(&s.done) == s.done).map(|s| s.id.as_str()).collect();
        assert_eq!(same, ["gather"], "the template's words changed: `plain` has the old ones");
        assert_eq!(plain("Ship it."), "Ship it.");
        assert_eq!((finish("Ready for PR"), finish("Reviewed with findings")), ("Ready for a PR", "Reviewed with findings"));
        assert_eq!((skip("repro is in your message"), skip("The workflow starts later")), ("you gave the steps at the start".into(), "The workflow starts later".into()));
        let away = Host { name: "box".into(), label: "box".into(), ssh: Some("box".into()) };
        assert_eq!((place(&run(None).setup.host), place(&away)), ("this computer", "box"));
    }

    #[test]
    fn an_approval_of_a_commit_says_all_it_was_asked() {
        let done = "Confirm fixes and decide on the exact change.";
        let more = " Approving also confirms these are fixed:\n- a.rs:3 leaks\nThe review left 1 warning open. Say why that is all right.";
        let choose = |pick, label: &str, does: &str| Choose { pick, label: label.into(), consequence: does.into(), needs_reason: false };
        let options = vec![choose(Pick::Approve, "Approve 3f9e1c2", "Ready for PR"), choose(Pick::SendBack, "Send back to Fix", "Fix runs again with your reason")];
        let asked = Ask { title: "Accept asks you".into(), question: format!("Accept 3f9e1c2? {done}{more}"), options, ..ask("accept", &["head 3f9e1c2"], "a") };
        let mut r = run(Some(asked.clone()));
        assert_eq!(heading(&asked), "Accept · you decide");
        assert_eq!(question(&r, &asked), format!("Approve this commit as ready for a PR?{more}"));
        let words = |r: &Run| asked.options.iter().map(|o| option(r, &asked, o)).collect::<Vec<_>>();
        let says = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let approve = says("Approve commit 3f9e1c2", "Marks it ready and drafts the PR");
        assert_eq!(words(&r), [approve.clone(), says("Send back to Fix", "Give a reason; the checks no longer count")]);
        // back to a step that edits nothing: the checks still count
        r.setup.workflow.steps.last_mut().unwrap().on_fail = Some("review".into());
        assert_eq!(words(&r), [approve, says("Send back to Fix", "Fix runs again with your reason")]);
        // a project's own words are not left out
        r.setup.workflow.steps.last_mut().unwrap().done = "Read it twice.".into();
        let own = Ask { question: format!("Accept 3f9e1c2? Read it twice.{more}"), ..asked.clone() };
        assert_eq!(question(&r, &own), format!("Approve this commit as ready for a PR? Read it twice.{more}"));
        // and what is not as it was made is shown as it is
        assert_eq!(question(&r, &asked), asked.question);
        let plan = Ask { question: "Approve Plan v2? Write scope, excluded cases and expected proof in a note.".into(), ..ask("plan", &["Plan v2"], "a") };
        assert_eq!(question(&r, &plan), "Approve Plan v2? Write what's in, what's out and how to prove it.");
    }

    #[test]
    fn what_moved_is_named() {
        let moved = |was: &[&str], now: &[&str]| moved(&bounds(was), &bounds(now));
        assert_eq!(moved(&["Plan v2"], &["Plan v3"]).as_deref(), Some("Plan changed to v3"));
        assert_eq!(moved(&["head 3f9e1c2"], &["head 166fec1"]).as_deref(), Some("The branch moved to 166fec1"));
        assert_eq!(moved(&["proof.txt 0a1b2c3d4e5f"], &["proof.txt ffffffffffff"]).as_deref(), Some("proof.txt changed"));
        assert_eq!(moved(&["Plan v2"], &["Plan v2", "head 166fec1"]), None, "nothing it was asked about before");
    }

    #[test]
    fn a_choice_let_go_says_why() {
        let was = ask("plan", &["Plan v2"], "a");
        assert_eq!(since(&was, None), "This is no longer asked");
        assert_eq!(since(&was, Some(&ask("plan", &["Plan v3"], "b"))), "Plan changed to v3");
        assert_eq!(since(&was, Some(&ask("accept", &["Plan v3"], "b"))), "The question changed", "another step's");
        assert_eq!(since(&was, Some(&ask("plan", &["Plan v2"], "b"))), "The question changed", "nothing named moved");
    }

    #[test]
    fn an_approval_lapses_with_anything_it_was_shown() {
        let was = ask("plan", &["Plan v2", "head 3f9e1c2"], "a");
        let said = |now: Ask, last: Answered| {
            let mut r = run(Some(now));
            r.answered = vec![last];
            lapsed(&r)
        };
        let gone = |why: &str| Some((format!("{why}. Your approval no longer counts."), 1_700_000_000));
        let approved = || answered(&was, Pick::Approve);
        assert_eq!(said(ask("plan", &["Plan v3", "head 3f9e1c2"], "b"), approved()), gone("Plan changed to v3"));
        assert_eq!(said(ask("plan", &["Plan v2", "head 166fec1"], "b"), approved()), gone("The branch moved to 166fec1"));
        // a check, or the worktree: only the key's hash has it
        assert_eq!(said(ask("plan", &["Plan v2", "head 3f9e1c2"], "b"), approved()), gone("What you approved has changed since"));
        assert_eq!(said(was.clone(), approved()), None, "the very question approved");
        assert_eq!(said(ask("plan", &["Plan v3"], "b"), answered(&was, Pick::SendBack)), None, "it was not approved");
        assert_eq!(said(ask("accept", &["Plan v3"], "b"), approved()), None, "another step's");
        assert_eq!(said(Ask { title: "Checks changed".into(), ..ask("plan", &["Plan v3"], "b") }, approved()), None, "another question of the step");
        let mut over = run(Some(ask("plan", &["Plan v3"], "b")));
        (over.answered, over.state) = (vec![approved()], RunState::Stopping);
        assert_eq!(lapsed(&over), None, "nothing is asked");
    }

    #[test]
    fn the_last_review_is_the_one_told() {
        let mut r = run(None);
        assert!(reviewed(&r).is_none());
        let attempt = |number: u32, evidence: serde_json::Value| -> Attempt {
            serde_json::from_value(json!({
                "number": number, "sub": null, "state": "passed", "line": "", "started": 0, "ended": null, "added": 0, "removed": 0,
                "evidence": evidence, "from": null, "review": null, "seen": null, "before": null,
            })).unwrap()
        };
        let review = |slug: &str, findings: usize, blockers: usize| json!({"kind": "review", "slug": slug, "commit": "a81c2e4", "findings": findings, "blockers": blockers, "warnings": 0});
        let step = |id: &str, attempts| RunStep { id: id.into(), skipped: None, passed: false, attempts };
        let note = json!({"kind": "note", "slug": "plan", "version": 1});
        r.steps = vec![step("review", vec![attempt(1, json!([review("first", 3, 2)])), attempt(2, json!([review("second", 1, 0), note]))]), step("accept", vec![attempt(1, json!([]))])];
        assert_eq!(reviewed(&r).map(|(a, slug, findings, blockers)| (a.number, slug, findings, blockers)), Some((2, "second", 1, 0)));
    }

    #[test]
    fn a_checks_words_are_split_as_typed() {
        assert_eq!(words("  cargo test  'two words' a\"b c\"d ''").unwrap(), ["cargo", "test", "two words", "ab cd", ""]);
        assert_eq!(words("grep 'a | b'").unwrap(), ["grep", "a | b"], "inside a word it is no pipe");
        assert_eq!(words("sh 'it").unwrap_err(), "A quote is not closed.");
        assert!(words("a && b").unwrap_err().starts_with("A check is one command"));
    }
}
