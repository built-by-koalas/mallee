//! The process that carries a run: it starts each step's agent as a sub, runs the checks as jobs, judges the
//! gates and moves on, back, or to a question for the person. Mallee decides, not an agent: an agent's
//! report only says what to look at, except where a gate asks for its judgment.
//!
//! The state is saved before each launch. Opened again after a crash, a launch that is there is followed,
//! and one that cannot be told apart from none waits for the person. Nothing here pushes, opens or merges.
use super::proof::{self, Ran, Said, Verdict};
use super::run::*;
use super::{By, Choice, Gate, Host, Mode, STARTER, Workflow, run::Store};
use crate::job::Status;
use crate::review::{Open, Reviews};
use crate::session::now;
use crate::{jobs, mux, notes, sub};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long an agent at rest may take to show its result.
const GRACE: Duration = Duration::from_secs(20);
const LOOK: Duration = Duration::from_millis(500);

/// Where a run works. One from before 0.4.2 has "this Mac" as its label.
fn place(host: &Host) -> &str {
    if host.name == mallee_machines::machines::LOCAL { crate::places::this_host() } else { &host.label }
}

/// Why a wait was cut short.
enum Cut { Stop, Time }

/// Carry run `id` until it is over. Returns at once when another process has it.
pub fn carry(dir: &Path, id: &str) -> Result<(), String> {
    // What it starts carries the mark of the process it starts in.
    if mux::factory_run().as_deref() != Some(id) { return Err("Mallee starts this itself. Open the run to carry it on".into()); }
    let store = Store::at(dir, id)?;
    let Some(_own) = store.own()? else { return Ok(()) };
    let mut c = Carrier { store, watch: None, since: Instant::now(), owed: Duration::ZERO, silent: None };
    loop {
        let run = c.store.read()?;
        if run.state.over() {
            // One still at work, or asking, is waited for. Opening the run closes what this process could not.
            let began = Instant::now();
            while began.elapsed() < Duration::from_secs(30 * 60) && !close_resting(id).is_ok_and(|(_, left)| left == 0) { std::thread::sleep(LOOK * 2); }
            return Ok(());
        }
        match c.step(run) {
            Ok(()) => { c.known()?; }
            // What failed is a look or a write, not the work. Say so, start nothing, and look again.
            Err(why) => {
                c.update(|r| r.state = RunState::Unknown { why: why.clone() })?;
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }
}

struct Carrier {
    store: Store,
    /// the sub being followed, by its pane
    watch: Option<(String, sub::Watch)>,
    since: Instant,
    /// active time not saved yet
    owed: Duration,
    /// since when the current sub rests without a report
    silent: Option<Instant>,
}

pub(super) fn git(dir: &str, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).stdin(std::process::Stdio::null()).output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).trim().into()) } else { Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&out.stderr).trim())) }
}

/// A command as a person types it: quotes only where a word needs them.
pub fn shown_line(argv: &[String]) -> String { argv.iter().map(|a| crate::tmux::quote(a)).collect::<Vec<_>>().join(" ") }

const DIRTY: &str = "The worktree has changes that are not committed, so they are not in what was checked";

fn short(commit: &str) -> &str { commit.get(..7).unwrap_or(commit) }

/// A name on one line, whatever it holds: a second line would read as another entry.
fn one_line(name: &str) -> String { name.replace(['\n', '\r'], "⏎") }

fn first_line(text: &str) -> String { proof::redact(text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default()).chars().take(200).collect() }

/// What the run rests on that others can change.
#[derive(Default)]
pub(super) struct Live {
    /// the branch's commit
    head: Option<String>,
    dirty: bool,
    /// each plan's version now and its words, by its note
    notes: Vec<(String, i64, String)>,
    /// for a workflow that edits nothing, what it reviews, as `Attempt::seen` has it
    reviewed: Option<String>,
    /// what the last review holds, whoever filed it and whatever an agent says of it
    blockers: usize,
    /// each in its reviewer's words
    warnings: Vec<String>,
}

fn plan_of(a: &Attempt) -> Option<(&str, i64)> {
    a.evidence.iter().find_map(|e| match e { Evidence::Note { slug, version } => Some((slug.as_str(), *version)), _ => None })
}

fn look(run: &Run) -> Result<Live, String> {
    let mut live = Live::default();
    let Some(wt) = run.worktree.as_deref() else { return Ok(live) };
    if let Some(branch) = run.setup.branch.as_deref() {
        live.head = Some(git(wt, &["rev-parse", "--verify", &format!("refs/heads/{branch}")])?);
        live.dirty = mallee_branches::dirty(Path::new(wt))?;
    } else if run.steps.iter().any(|s| s.passed && s.attempts.last().is_some_and(|a| a.seen.is_some())) {
        live.reviewed = exact(wt, &run.setup.input.change)?;
    }
    let mut slugs: Vec<&str> = run.steps.iter().filter_map(|s| plan_of(s.attempts.last()?).map(|(slug, _)| slug)).collect();
    slugs.dedup();
    if !slugs.is_empty() {
        let all = notes::Notes::open(&notes::repo_dir_in(Path::new(wt)).ok_or("No notes folder")?)?;
        // a plan taken out has no version to approve
        for slug in slugs { let (version, words) = all.read(slug)?.map_or_else(Default::default, |n| (n.version, n.body));
            live.notes.push((slug.into(), version, words)); }
    }
    if let Some(slug) = run.steps.iter().filter(|s| s.passed).filter_map(|s| s.attempts.last()?.review.as_deref()).next_back() {
        let state = Reviews::at(wt).on(slug).state().map_err(|e| e.to_string())?;
        (live.blockers, live.warnings) = (blockers(&state).len(), warnings(&state));
    }
    Ok(live)
}

/// A blocker counts until a person resolves it. An agent's `wontfix` or claimed fix does not clear it, nor does
/// losing its line.
fn blockers(state: &crate::review::State) -> Vec<Finding> {
    let gates = state.gates.iter().filter(|g| g.gate.as_ref().is_some_and(|j| j.state == "fail"))
        .map(|g| Finding { review: state.slug.clone(), file: ".mallee/gates.md".into(), line: 0, what: first_line(&format!("{} fails: {}", g.name, g.gate.as_ref().map_or("", |j| &j.note))) });
    state.threads.iter().filter(|t| t.severity == "blocker" && t.standing != "resolved")
        .map(|t| Finding { review: state.slug.clone(), file: t.file.clone(), line: t.line, what: first_line(&t.first) }).chain(gates).collect()
}

/// What does not block, and is not settled by a person either.
fn warnings(state: &crate::review::State) -> Vec<String> {
    state.threads.iter().filter(|t| t.severity != "blocker" && t.standing != "resolved" && (!t.severity.is_empty() || !["praise", "note"].contains(&t.kind.as_str())))
        .map(|t| format!("- {}:{} {}", one_line(&t.file), t.line, t.first))
        .chain(state.gates.iter().filter_map(|g| g.gate.as_ref().filter(|j| j.state == "warn").map(|j| format!("- {}: {}", one_line(&g.name), j.note)))).collect()
}

fn edits(w: &Workflow, owner: &str) -> bool { w.roles.get(owner).is_some_and(|r| r.mode == Mode::Edits) }
/// The last step that edits.
fn editor(run: &Run) -> Option<usize> { run.setup.workflow.steps.iter().rposition(|s| edits(&run.setup.workflow, &s.owner)) }

/// Take back what rested on a commit or plan that has changed since. Whether the run moved.
fn drift(run: &mut Run, live: &Live) -> bool {
    let Some(at) = run.index() else { return false };
    for i in 0..at {
        if live.reviewed.is_some() && run.steps[i].passed && run.steps[i].attempts.last().is_some_and(|a| a.seen.is_some() && a.seen != live.reviewed) {
            let line = "What was reviewed has changed. What rested on that review no longer counts";
            go(run, i, line);
            run.returned = Some(line.into());
            return true;
        }
        let Some((slug, version)) = run.steps[i].attempts.last().filter(|_| run.steps[i].passed).and_then(plan_of) else { continue };
        let Some((_, now_at, _)) = live.notes.iter().find(|(s, ..)| s == slug) else { continue };
        if *now_at == version { continue; }
        let line = if *now_at == 0 { format!("The plan was deleted. What rested on v{version} no longer counts") } else { format!("The plan changed to v{now_at}. What rested on v{version} no longer counts") };
        go(run, i, &line);
        // the plan is written: it is the approval that is due again
        let a = run.steps[i].attempts.last_mut().expect("it passed");
        (a.state, a.ended, a.line) = (AttemptState::Waiting, None, line);
        approve(run, live);
        return true;
    }
    if let (Some(e), Some(head)) = (editor(run), &live.head)
        && at > e && run.head.as_ref() != Some(head)
    {
        let line = format!("The branch moved to {}. What rested on {} no longer counts", short(head), short(run.head.as_deref().unwrap_or_default()));
        go(run, e + 1, &line);
        run.head = Some(head.clone());
        run.returned = Some(line);
        return true;
    }
    false
}

/// To step `to`: it and every later one is due again. Their attempts stay to be read.
fn go(run: &mut Run, to: usize, why: &str) {
    if let Some(a) = run.attempt_mut() && a.ended.is_none() { (a.state, a.line, a.ended) = (AttemptState::Inconclusive, why.into(), Some(now())); }
    for s in &mut run.steps[to..] { s.passed = false; }
    (run.at, run.ask, run.state) = (Some(run.steps[to].id.clone()), None, RunState::Working);
}

/// The attempt under way ends. One that has ended stays as it was judged.
pub(super) fn end(run: &mut Run, state: AttemptState, line: &str) {
    if let Some(a) = run.attempt_mut().filter(|a| a.ended.is_none()) {
        (a.state, a.ended) = (state, Some(now()));
        if !line.is_empty() { a.line = line.into(); }
    }
}

/// The check that has not passed on the very commit the run is about, up to step `i`, or the regression that was
/// not seen to fail before it.
fn unproven(run: &Run, i: usize) -> Option<String> {
    run.setup.workflow.steps.iter().zip(&run.steps).take(i + 1).filter(|(_, r)| r.skipped.is_none()).find_map(|(s, r)| {
        let Some(Gate::Tests { regression, checks }) = &s.gate else { return None };
        let ran = |name: &str, passed: bool| r.attempts.last().is_some_and(|a| a.evidence.iter().any(|e| matches!(e, Evidence::Command { name: n, commit, exit: Some(code), expected: true, .. }
            if n == name && (*code == 0) == passed && (Some(commit) == run.head.as_ref()) == passed)));
        regression.iter().chain(checks).find(|name| !ran(name, true)).map(|name| format!("{name} has not passed at {}", short(run.head.as_deref().unwrap_or_default())))
            .or_else(|| regression.iter().find(|name| !ran(name, false)).map(|name| format!("{name} was not seen to fail before the fix")))
    })
}

pub(super) fn pass(run: &mut Run, line: &str) {
    let Some(i) = run.index() else { return };
    let last = i + 1 == run.steps.len();
    if (last || matches!(run.setup.workflow.steps[i].gate, Some(Gate::Tests { .. }))) && let Some(why) = unproven(run, i) { return pause(run, &why); }
    end(run, AttemptState::Passed, line);
    run.steps[i].passed = true;
    (run.returned, run.ask, run.state) = (None, None, RunState::Working);
    if let Some(next) = run.steps.get(i + 1) { run.at = Some(next.id.clone()); return; }
    run.at = None;
    let ends = if run.setup.workflow.edits() { run.pr_draft = Some(draft(run)); run.setup.ends.clone() }
        else if evidence(run).any(|e| matches!(e, Evidence::Review { findings: 1.., .. })) || !run.fixed.is_empty() { "Reviewed with findings".into() }
        else { run.setup.ends.clone() };
    run.state = RunState::Finished { ends };
}

/// Each step's last attempt's evidence.
fn evidence(run: &Run) -> impl Iterator<Item = &Evidence> { run.steps.iter().filter_map(|s| s.attempts.last()).flat_map(|a| &a.evidence) }

/// A gate failed: back to its step's return, or to the person when there is none or the returns are used.
pub(super) fn fail(run: &mut Run, why: &str) {
    let Some(i) = run.index() else { return };
    end(run, AttemptState::Failed, why);
    let Some(to) = run.setup.workflow.steps[i].on_fail.clone() else { return pause(run, why) };
    if run.returns_used >= run.returns_allowed {
        let title = format!("{} used every automatic return", run.setup.workflow.steps[i].title);
        let used = run.returns_used;
        return ask(run, AskKind::Returns, title, why.into(), None, "Open Review and read the failure before you allow another".into(), vec![format!("returns {used} of {used}")], vec![
            option(Pick::Allow, "Allow one more return", format!("Goes back to {} with this failure", name(run, &to)), false), stopping()]);
    }
    run.returns_used += 1;
    back(run, &to, why);
}

fn back(run: &mut Run, to: &str, why: &str) {
    let mut told = why.to_owned();
    // not an older attempt's, of another commit
    for e in run.attempt().filter(|a| a.from == run.head).into_iter().flat_map(|a| &a.evidence) {
        if let Evidence::Command { argv, commit, excerpt, expected: false, .. } = e { told += &format!("\n\n$ {}  (at {})\n{excerpt}", shown_line(argv), short(commit)); }
        if let Evidence::Review { slug, blockers: 1.., .. } = e { told += &format!("\n\nRead the findings with `mallee review -t {slug} threads`."); }
    }
    let Some(i) = run.steps.iter().position(|s| s.id == to) else { return };
    go(run, i, why);
    run.returned = Some(told);
}

fn name(run: &Run, step: &str) -> String { run.setup.workflow.steps.iter().find(|s| s.id == step).map_or_else(|| step.into(), |s| s.title.clone()) }

fn option(pick: Pick, label: impl Into<String>, consequence: impl Into<String>, needs_reason: bool) -> Choose {
    Choose { pick, label: label.into(), consequence: consequence.into(), needs_reason }
}
fn stopping() -> Choose { option(Pick::Stop, "Stop", "Ends the run and keeps its work", false) }

/// Neither pass nor fail: the person says what next.
fn pause(run: &mut Run, why: &str) {
    let i = run.index();
    if run.attempt().is_some_and(|a| a.ended.is_none()) { end(run, AttemptState::Inconclusive, why); }
    let step = i.map(|i| run.setup.workflow.steps[i].clone());
    let title = step.as_ref().map_or("The worktree is not ready".into(), |s| format!("{} needs you", s.title));
    let mut options = vec![option(Pick::Again, "Try again", step.as_ref().map_or("Readies the worktree again".into(), |s| format!("Runs {} again. Say what to do differently, if anything", s.title)), false)];
    if let Some(to) = step.and_then(|s| s.on_fail) {
        let to = name(run, &to);
        options.push(option(Pick::SendBack, format!("Send back to {to}"), format!("{to} runs again with your reason"), true));
    }
    options.push(stopping());
    ask(run, AskKind::Paused, title, why.into(), None, "Mallee cannot tell from this whether the work is right".into(), vec![], options);
}

#[allow(clippy::too_many_arguments)]
fn ask(run: &mut Run, kind: AskKind, title: String, question: String, recommend: Option<Pick>, why: String, bound: Vec<String>, options: Vec<Choose>) {
    let key = AskKey {
        run: run.id.clone(),
        step: run.at.clone().unwrap_or_else(|| "setup".into()),
        attempt: run.attempt().map_or(run.prepared.len() as u32, |a| a.number),
        inputs: String::new(),
    };
    run.ask = Some(Ask { key, kind, title, question, recommend, why, bound, diff: None, cut: false, pieces: vec![], options });
    run.state = RunState::NeedsYou;
    shows(run, |_| ());
}

/// What else the question shows. Its key is of all that is shown.
pub(super) fn shows(run: &mut Run, more: impl FnOnce(&mut Ask)) {
    let (head, answers) = (run.head.clone(), run.answered.len());
    let Some(a) = &mut run.ask else { return };
    more(a);
    // (why, as the record keeps it: drawn again from there it is the same question. A diff is of the commit and the files bound)
    let shown = serde_json::json!([a.kind, a.title, a.question, a.bound, a.options, head, answers, proof::redact(&a.why), a.pieces, a.cut]);
    a.key.inputs = notes::hash(shown.to_string().as_bytes())[..12].to_owned();
}

/// Each file agents left as evidence so far, by name with a hash of what it holds now, and those that are gone.
fn files(run: &Run) -> (Vec<String>, Vec<String>) {
    let (mut there, mut gone) = (vec![], vec![]);
    for e in run.steps.iter().take(run.index().map_or(0, |i| i + 1)).filter_map(|s| s.attempts.last()).flat_map(|a| &a.evidence) {
        let Evidence::File { path } = e else { continue };
        let name = one_line(&Path::new(path).file_name().unwrap_or_default().to_string_lossy());
        match std::fs::read(path) {
            Ok(bytes) => there.push(format!("{name} {}", &notes::hash(&bytes)[..12])),
            Err(_) => gone.push(format!("The evidence {name} is gone")),
        }
    }
    (there, gone)
}

/// The current step's person gate, drawn from what is there now.
pub(super) fn approve(run: &mut Run, live: &Live) {
    let Some(i) = run.index() else { return };
    let step = run.setup.workflow.steps[i].clone();
    let mut what = step.title.clone();
    let (mut bound, mut against, mut pieces) = (vec![], vec![], vec![]);
    if let Some(a) = run.attempt_mut() {
        for e in &mut a.evidence {
            if let Evidence::Note { slug, version } = e {
                match live.notes.iter().find(|(s, ..)| s == slug) {
                    Some((_, 0, _)) => { against.push("The plan was deleted".to_owned()); continue; }
                    Some((_, v, words)) => {
                        *version = *v;
                        pieces.push(Piece { what: PieceKind::Plan, text: words.clone() });
                    }
                    None => {}
                }
                what = format!("{} v{version}", step.title);
                bound.push(what.clone());
            }
        }
    }
    let after = editor(run).is_some_and(|e| i > e);
    if after {
        what = short(run.head.as_deref().unwrap_or_default()).to_owned();
        bound.push(format!("head {what}"));
        if live.dirty { against.push(DIRTY.to_owned()); }
        if live.blockers > 0 { against.push(format!("The review has {} open blocker{}", live.blockers, if live.blockers == 1 { "" } else { "s" })); }
    } else if bound.is_empty() && against.is_empty() && step.owner != STARTER {
        against.push("The plan's note is gone".into());
    }
    let (there, gone) = files(run);
    bound.extend(there);
    against.extend(gone);
    bound.extend(against.iter().cloned());
    let mut question = if after { format!("Accept {what}? {}", step.done) } else { format!("Approve {what}? {}", step.done) };
    if after && !run.fixed.is_empty() {
        question += " Approving also confirms that what a review found is fixed.";
        pieces.push(Piece { what: PieceKind::Fixed, text: run.fixed.iter().map(|f| format!("- {}:{} {}\n", one_line(&f.file), f.line, one_line(&f.what))).collect() });
    }
    if after { question += &format!("\nThe change itself: git diff {}..{}", run.setup.base.commit, run.head.as_deref().unwrap_or_default()); }
    let warned = if after { live.warnings.len() } else { 0 };
    if warned > 0 { pieces.push(Piece { what: PieceKind::Warnings, text: live.warnings.join("\n") }); }
    if warned > 0 { question += &format!("\nThe review left {warned} warning{} open. Say why that is all right.", if warned == 1 { "" } else { "s" }); }
    if after && let Some(own) = &run.own_checks { question += &format!("\nThis change edits what checks it, which you allowed: {}.", one_line(&own.files.join(", "))); }
    let mut why = if after { proven(run) } else { run.attempt().map(|a| a.line.clone()).unwrap_or_default() };
    let mut options = vec![];
    if against.is_empty() {
        let next = run.steps.get(i + 1).map_or_else(|| run.setup.ends.clone(), |s| format!("Goes on to {}", name(run, &s.id)));
        options.push(option(Pick::Approve, format!("Approve {what}"), next, warned > 0));
    } else { why = against.join(". "); }
    if let Some(to) = &step.on_fail {
        let to = name(run, to);
        options.push(option(Pick::SendBack, format!("Send back to {to}"), format!("{to} runs again with your reason"), true));
    }
    options.push(stopping());
    let recommend = if against.is_empty() { Pick::Approve } else { Pick::SendBack };
    let recommend = options.iter().any(|o| o.pick == recommend).then_some(recommend);
    ask(run, AskKind::Approve, format!("{} asks you", step.title), question, recommend, why, bound, options);
    shows(run, |a| a.pieces = pieces);
}

/// What the evidence shows, in a sentence.
fn proven(run: &Run) -> String {
    let mut said = vec![];
    for e in evidence(run) {
        match e {
            Evidence::Command { name, exit, tests, expected: true, commit, .. } if *exit == Some(0) => said.push(format!("{name} passes at {}{}", short(commit), if tests.is_none() { " (it gives no test count)" } else { "" })),
            Evidence::Command { name, expected: true, commit, .. } => said.push(format!("{name} fails without the fix ({})", short(commit))),
            Evidence::Review { blockers: 0, .. } => said.push("the review found no blockers".into()),
            _ => {}
        }
    }
    for (s, r) in run.setup.workflow.steps.iter().zip(&run.steps) {
        if let (Some(Gate::Judgment { .. }), Some(a)) = (&s.gate, r.attempts.last().filter(|_| r.passed)) { said.push(format!("{}: {}", s.title, a.line)); }
    }
    let mut text = said.join(", ");
    if let Some(c) = text.get(..1) { text = c.to_uppercase() + &text[1..]; }
    text
}

/// A question about the change, the plan or the evidence drawn again, when any has changed since. From the carrier while it
/// waits, and before any answer is taken.
pub(super) fn refresh(store: &Store) -> Result<Run, String> {
    let run = store.read()?;
    let Some(ask) = run.ask.as_ref().filter(|a| matches!(a.kind, AskKind::Approve | AskKind::Judge | AskKind::Checks)) else { return Ok(run) };
    let live = look(&run)?;
    store.update(|r| {
        if r.ask.as_ref().is_none_or(|a| a.key != ask.key) || drift(r, &live) { return Ok(()); }
        match ask.kind {
            AskKind::Judge => doubt(r, &ask.why, &live),
            AskKind::Checks => ask_checks(r, ask.diff.clone().unwrap_or_default(), ask.cut, &live),
            _ => approve(r, &live),
        }
        Ok(())
    })
}

/// The person's answer, applied. `ask` was live and offers `pick`.
pub(super) fn answered(run: &mut Run, ask: &Ask, pick: Pick, reason: String, from: Screen) {
    run.answered.push(Answered { key: ask.key.clone(), title: ask.title.clone(), pick, reason: reason.clone(), at: now(), from: Some(from), bound: ask.bound.clone() });
    run.ask = None;
    run.state = if run.at.is_some() { RunState::Working } else { RunState::Preparing };
    let to = run.index().and_then(|i| run.setup.workflow.steps[i].on_fail.clone());
    match (pick, to) {
        (Pick::Stop, _) => (run.stop, run.state) = (true, RunState::Stopping),
        // the step starts, on the change as the person saw it
        (Pick::Approve, _) if ask.kind == AskKind::Checks => if let Some(c) = &mut run.own_checks { c.allowed = true; },
        (Pick::Approve, _) => pass(run, "Approved by you"),
        (Pick::Yes, _) => pass(run, &if reason.is_empty() { "You said yes".into() } else { format!("You said yes: {reason}") }),
        (Pick::SendBack | Pick::No, Some(to)) => {
            end(run, AttemptState::Failed, &format!("You sent it back: {reason}"));
            back(run, &to, &format!("The person sent it back: {reason}"));
        }
        // the step's own gate failed and its line says why
        (Pick::Allow, Some(to)) if ask.kind == AskKind::Returns => {
            run.returns_allowed += 1;
            run.returns_used += 1;
            let why = run.attempt().map(|a| a.line.clone()).unwrap_or_default();
            back(run, &to, &why);
        }
        (Pick::Allow, _) => run.limit_seconds += u64::from(run.setup.workflow.limits.active_minutes) * 60,
        (Pick::Again | Pick::SendBack | Pick::No, _) => {
            end(run, AttemptState::Inconclusive, "");
            if !reason.is_empty() { run.returned = Some(format!("The person says: {reason}")); }
        }
    }
}

/// The pull request's text, for the person to copy.
fn draft(run: &Run) -> String {
    let mut out = format!("# {}\n\n{}\n", first_line(&run.setup.input.goal), run.setup.input.goal.trim());
    let checks: Vec<String> = evidence(run).filter_map(|e| match e {
        Evidence::Command { argv, commit, exit, expected: true, .. } => Some(format!("- `{}` at {}: {}", shown_line(argv), short(commit), if *exit == Some(0) { "passes" } else { "fails, as it should without the fix" })),
        _ => None,
    }).collect();
    if !checks.is_empty() { out += &format!("\n## Checked on {}\n\n{}\n\nThese ran locally. They are not this pull request's CI.\n", place(&run.setup.host), checks.join("\n")); }
    for (s, r) in run.setup.workflow.steps.iter().zip(&run.steps) {
        if let (Some(Gate::Judgment { question }), Some(a)) = (&s.gate, r.attempts.last()) { out += &format!("\n## {}\n\n{question}\n\n{}\n", s.title, a.line); }
    }
    if !run.path.is_empty() {
        out += "\n## Where to start reading\n\n";
        for (i, p) in run.path.iter().enumerate() { out += &format!("{}. `{}:{}` {}\n", i + 1, p.file, p.line, p.why); }
    }
    out
}

impl Carrier {
    /// A change of the carrier's own, with the active time since the last.
    fn update(&mut self, change: impl FnOnce(&mut Run)) -> Result<Run, String> {
        let whole = self.owed.as_secs();
        let run = self.store.update(|r| {
            r.active_seconds += whole;
            change(r);
            // an answer or a stop that came meanwhile stands
            if r.stop && !r.state.over() { r.state = RunState::Stopping; }
            Ok::<_, String>(())
        })?;
        self.owed -= Duration::from_secs(whole);
        Ok(run)
    }

    /// A look succeeded: what the run does is known again.
    fn known(&mut self) -> Result<(), String> {
        if !matches!(self.store.read()?.state, RunState::Unknown { .. }) { return Ok(()); }
        self.update(|r| if matches!(r.state, RunState::Unknown { .. }) {
            let asking = r.ask.is_some() || r.attempt().is_some_and(|a| a.state == AttemptState::Asking);
            r.state = if asking { RunState::NeedsYou } else if r.at.is_some() { RunState::Working } else { RunState::Preparing };
        }).map(|_| ())
    }

    /// Time passes: it counts when an agent or a check was at work.
    fn tick(&mut self, active: bool) -> Result<(), String> {
        let spent = std::mem::replace(&mut self.since, Instant::now()).elapsed();
        if active { self.owed += spent; }
        if self.owed.as_secs() >= 10 { self.update(|_| ())?; }
        Ok(())
    }

    fn out_of_time(&self, run: &Run) -> bool { run.active_seconds + self.owed.as_secs() >= run.limit_seconds }

    fn ask_time(&mut self) -> Result<(), String> {
        self.update(|r| {
            end(r, AttemptState::Stopped, "The active time ran out");
            r.returned.get_or_insert_with(|| "The last attempt was cut off by the time limit. What it committed or changed is still there".into());
            let (minutes, more) = (r.limit_seconds / 60, r.setup.workflow.limits.active_minutes);
            ask(r, AskKind::Time, "The active time is used".into(), format!("This run has worked for {minutes} minutes. Go on?"), None, "What it has done is kept".into(), vec![format!("{minutes} active minutes")], vec![
                option(Pick::Allow, format!("Allow {more} more minutes"), "Starts the current step again", false), stopping()]);
        }).map(|_| ())
    }

    /// One look at the run, and what it calls for.
    fn step(&mut self, run: Run) -> Result<(), String> {
        if run.stop { return self.halt_all(&run); }
        if run.ask.is_some() {
            std::thread::sleep(LOOK * 2);
            self.tick(false)?;
            refresh(&self.store)?;
            return Ok(());
        }
        // Nothing starts while it cannot be seen what already runs.
        let panes = mux::try_all_panes()?;
        jobs::list()?;
        // All agents are stopped: a step under way is finished, its checks too, and none is begun. The time doesn't count.
        let begins = run.at.is_none() || run.attempt().is_none_or(|a| a.ended.is_some());
        if begins && crate::halt::over(&run.root).is_some() {
            std::thread::sleep(LOOK * 2);
            return self.tick(false);
        }
        if run.at.is_none() { return self.prepare(&run); }
        match run.attempt().filter(|a| a.ended.is_none()).map(|a| a.state) {
            None => self.dispatch(&run, &panes),
            Some(AttemptState::Launching) => self.reconcile(&run, &panes),
            // Its agent may have been done long ago, before another process carried the run.
            Some(AttemptState::Checking) => {
                let live = look(&run)?;
                let testing = run.index().is_some_and(|i| matches!(run.setup.workflow.steps[i].gate, Some(Gate::Tests { .. })));
                let mut held = true;
                let run = self.update(|r| {
                    // a check under way may be writing: tests look again once theirs are over
                    if drift(r, &live) { held = false; } else if live.dirty && !testing { held = false; pause(r, DIRTY); }
                })?;
                if held { self.judge(&run) } else { Ok(()) }
            }
            Some(AttemptState::Waiting) => {
                let live = look(&run)?;
                self.update(|r| approve(r, &live)).map(|_| ())
            }
            Some(_) => self.follow(&run, &panes),
        }
    }

    /// The branch, its worktree and its setup. No agent starts before all three are right.
    fn prepare(&mut self, run: &Run) -> Result<(), String> {
        self.tick(false)?;
        let repo = mallee_branches::Repo::open(Path::new(&run.root))?;
        let branch = run.setup.branch.clone().ok_or("This run has no branch")?;
        let made = repo.worktrees()?.into_iter().find(|w| w.branch.as_deref() == Some(&branch));
        let wt = match (&run.worktree, made) {
            // saved before it was made: ours
            (Some(planned), Some(w)) if Path::new(planned) == w.path => planned.clone(),
            (_, Some(w)) => return self.update(|r| pause(r, &format!("{branch} is checked out in {}, which this run did not make", w.path.display()))).map(|_| ()),
            (_, None) => {
                let place = crate::branch::next_place(&repo)?.unwrap_or_else(|| crate::alone::worktree_name(&branch));
                let path = format!("{}.{place}", repo.root.display());
                self.update(|r| r.worktree = Some(path.clone()))?;
                if let Err(e) = repo.create(&branch, Some(&run.setup.base.commit), Some(&place)) {
                    return self.update(|r| pause(r, &format!("No worktree for {branch}: {e}"))).map(|_| ());
                }
                path
            }
        };
        if git(&wt, &["rev-parse", "HEAD"])? != run.setup.base.commit {
            return self.update(|r| pause(r, &format!("{branch} does not start at {}", short(&r.setup.base.commit)))).map(|_| ());
        }
        let ready = run.prepared.last().is_some_and(|e| matches!(e, Evidence::Command { expected: true, .. }));
        if !repo.config.setup.is_empty() && !ready {
            let job = format!("{}-setup-{}", run.id, run.prepared.len() + 1);
            let left = run.limit_seconds.saturating_sub(run.active_seconds);
            let ran = match self.job(&job, &wt, &repo.config.setup, left)? { Ok(ran) => ran, Err(cut) => return self.cut(cut) };
            let ok = ran.exit == Some(0);
            let one = self.kept(&job, "setup", &repo.config.setup, &wt, &run.setup.base.commit, &ran, ok)?;
            self.update(|r| {
                r.prepared.push(one);
                if !ok { pause(r, "The worktree's setup failed, so no agent was started"); }
            })?;
            self.cleared(&wt, &job);
            if !ok { return Ok(()); }
        }
        self.update(|r| {
            (r.at, r.state) = (r.steps.iter().find(|s| s.skipped.is_none()).map(|s| s.id.clone()), RunState::Working);
        }).map(|_| ())
    }

    /// Start the current step again or for the first time.
    fn dispatch(&mut self, run: &Run, panes: &[mux::Pane]) -> Result<(), String> {
        self.tick(false)?;
        if self.out_of_time(run) { return self.ask_time(); }
        let i = run.index().ok_or("The run is at no step")?;
        let step = run.setup.workflow.steps[i].clone();
        let wt = run.worktree.clone().ok_or("The run has no worktree")?;
        let live = look(run)?;
        let mut moved = false;
        let run = &self.update(|r| moved = drift(r, &live))?;
        if moved { return Ok(()); }
        let editing = edits(&run.setup.workflow, &step.owner);
        if let Some(branch) = &run.setup.branch {
            // a check cut off on the base leaves the worktree there
            if git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"])? != *branch && let Err(e) = git(&wt, &["switch", "-q", branch]) {
                return self.update(|r| pause(r, &format!("The worktree is not on {branch}: {e}"))).map(|_| ());
            }
            if live.head != run.head {
                // An agent cut off here may have committed, and a person told of the commits may say to go on.
                let known = !run.steps[i].attempts.is_empty() || run.answered.last().is_some_and(|a| a.pick == Pick::Again && a.key.step == step.id);
                if !known { return self.update(|r| pause(r, &format!("{branch} has commits this run did not make"))).map(|_| ()); }
                // An editing attempt keeps where it began, so what was committed counts as its work.
                if !editing { return self.update(|r| r.head = live.head.clone()).map(|_| ()); }
            }
            if live.dirty && !editing { return self.update(|r| pause(r, "The worktree has changes that are not committed")).map(|_| ()); }
        }
        if let (Some(head), Some(e)) = (&run.head, editor(run)) && i > e {
            let files = super::guard::touched(&wt, &run.setup.base.commit, head, &run.setup.workflow)?;
            if files.is_empty() {
                if run.own_checks.is_some() { return self.update(|r| r.own_checks = None).map(|_| ()); }
            } else {
                let mut args = vec!["diff", "--no-ext-diff", run.setup.base.commit.as_str(), head, "--"];
                args.extend(files.iter().map(String::as_str));
                let diff = git(&wt, &args)?;
                let hash = notes::hash(diff.as_bytes());
                if run.own_checks.as_ref().is_none_or(|c| c.hash != hash || !c.allowed) { return self.ask_checks(files, diff, hash, &live); }
            }
        }
        let number = run.steps[i].attempts.len() as u32 + 1;
        let mut next = Attempt { number, sub: None, state: AttemptState::Waiting, line: String::new(), started: now(), ended: None, added: 0, removed: 0, evidence: vec![], from: run.head.clone(), review: None, seen: None, before: None };
        let By::Agent { choice, mode, .. } = &run.setup.steps[i].by else {
            // the person's own step: the next look draws its question
            return self.update(|r| r.steps[i].attempts.push(next)).map(|_| ());
        };
        if i > 0 && let Some(why) = unproven(run, i - 1) {
            return self.update(|r| pause(r, &why)).map(|_| ());
        }
        // Leave the attempt unstarted so drift and proof are checked again when a slot opens.
        if !sub::factory_room(&wt, panes)? {
            std::thread::sleep(LOOK * 2);
            return Ok(());
        }
        let choice = choice.clone().ok_or("No agent was chosen for this step")?;
        if step.gate == Some(Gate::Review) {
            // Blockers of a pass that was cut off are not lost with it.
            if let Some(old) = run.steps[i].attempts.last().filter(|a| !a.evidence.iter().any(|e| matches!(e, Evidence::Review { .. }))).and_then(|a| a.review.as_deref()) {
                let found = blockers(&Reviews::at(&wt).on(old).state().map_err(|e| e.to_string())?);
                self.update(|r| for f in found { if !r.fixed.contains(&f) { r.fixed.push(f); } })?;
            }
            // Opened on the exact commits, by a name no other attempt has: nothing in it yet.
            let change = match (&run.head, &run.setup.input.change) {
                (Some(head), _) => Open::Range(format!("{}..{head}", run.setup.base.commit)),
                (None, change) => change.clone(),
            };
            if run.head.is_none() { next.seen = exact(&wt, &change)?; }
            match Reviews::at(&wt).open_fresh(&change, &format!("{}-{}-{number}", run.id, step.id)) {
                Ok(state) => next.review = Some(state.slug),
                Err(e) => return self.update(|r| pause(r, &format!("The review could not be opened: {e}"))).map(|_| ()),
            }
        }
        if !editing { next.before = Some(checkout(&wt)?); }
        let words = prompt(run, i, number, next.review.as_deref(), &wt)?;
        (next.state, next.sub) = (AttemptState::Launching, None);
        // The one who made the change is told what came of it. Everyone else is new to it each time.
        let last = run.steps[i].attempts.last().and_then(|a| a.sub.as_ref());
        let editor = last.filter(|_| editing).and_then(|s| {
            let p = panes.iter().find(|p| Some(&p.id) == s.pane.as_ref() && p.alive != Some(false))?;
            Some((s, p))
        });
        if let Some((s, p)) = editor {
            let (input, reuse) = match sub::mode_input(p, mode.name()) {
                Some(input) => (input, true),
                None => (mux::input(&p.id)?, false),
            };
            // A pane can have resumed another thread while the tests ran. Neither tell it nor close it.
            let fresh = mux::try_all_panes()?;
            let Some(p) = p.current(&fresh).ok().filter(|p| p.factory == run.id && p.name == s.name && p.agent == s.choice.agent
                && crate::koala::Target::of(p).conv == s.conversation.as_deref().unwrap_or_default()) else {
                return self.update(|r| pause(r, &format!("Cannot confirm {} is still in the same thread.", s.name))).map(|_| ());
            };
            if reuse {
                next.sub = Some(s.clone());
                self.update(|r| r.steps[i].attempts.push(next))?;
                self.watch = None;
                return match sub::tell_with_input(p, &words, crate::halt::Who::Itself, Some(input)) {
                    Ok(()) => {
                        // Not before: a mark with no words behind it would be followed for an answer that never comes.
                        mux::tag(&p.id, "told", &format!("{}/{number}", step.id));
                        self.update(|r| if let Some(a) = r.attempt_mut() { a.state = AttemptState::Working }).map(|_| ())
                    }
                    Err(e) => self.update(|r| pause(r, &format!("{} could not be told: {e}", p.name))).map(|_| ()),
                };
            }
            if let Err(e) = sub::closable(p, s.conversation.as_deref()) {
                return self.update(|r| pause(r, &format!("{} could not be replaced. {e}", p.name))).map(|_| ());
            }
            mux::close(&p.id);
        } else if let Some(s) = last {
            // its launch was cut off: what came of it may not even have its name yet
            if s.pane.is_none() { let left = put_down(&run.id); if !left.is_empty() { return Err(left.join(". ")); } }
            else { for p in panes.iter().filter(|p| p.factory == run.id && p.name == s.name && (!editing || Some(&p.id) == s.pane.as_ref())) { mux::close(&p.id); } }
        }
        let panes = mux::try_all_panes()?;
        if let Some(s) = last.filter(|_| editing) && panes.iter().any(|p| Some(&p.id) == s.pane.as_ref() || p.factory == run.id && p.name == s.name) {
            return self.update(|r| pause(r, &format!("{} did not close. No new editor was started.", s.name))).map(|_| ());
        }
        let name = named(run, &step.id, number, &panes);
        next.sub = Some(Sub { name: name.clone(), pane: None, conversation: None, choice: choice.clone() });
        self.update(|r| {
            let attempts = &mut r.steps[i].attempts;
            if let Some((_, p)) = editor && let Some(a) = attempts.last_mut() {
                a.line.push_str(&format!(" {} did not confirm {} mode. Starting a fresh editor.", p.name, mode.name()));
            }
            attempts.push(next);
        })?;
        let Choice { agent, model, effort } = choice;
        let mut args = vec![agent, "--new".into(), "--name".into(), name.clone(), "--mode".into(), mode.name().into()];
        for (flag, value) in [("--model", model), ("--effort", effort)] { if let Some(v) = value { args.extend([flag.into(), v]); } }
        args.push(words);
        std::env::set_current_dir(&wt).map_err(|e| format!("{wt}: {e}"))?;
        self.watch = None;
        let started = sub::start(&wt, &args, None);
        self.tick(true)?;
        let pane = mux::try_all_panes()?.into_iter().find(|p| p.factory == run.id && p.name == name).map(|p| p.id);
        self.update(|r| match (started, pane) {
            (_, Some(pane)) => if let Some(a) = r.attempt_mut() {
                a.state = AttemptState::Working;
                if let Some(s) = &mut a.sub { s.pane = Some(pane); }
            },
            (Err(e), None) => pause(r, &format!("{name} did not start: {}", first_line(&e))),
            (Ok(_), None) => pause(r, &format!("{name} ended as it started")),
        }).map(|_| ())
    }

    /// Saved as about to launch, and then this process died. Follow it if it was launched and told; else ask.
    fn reconcile(&mut self, run: &Run, panes: &[mux::Pane]) -> Result<(), String> {
        let Some((a, s)) = run.attempt().and_then(|a| Some((a, a.sub.as_ref()?))) else { return Err("The attempt has no sub".into()) };
        if let Some(p) = panes.iter().find(|p| p.factory == run.id && p.name == s.name) {
            // One told before was told of this attempt only if it says so. A new one was told once it was told anything.
            let told = if s.pane.is_some() { mux::tagged(&p.id, "told") == format!("{}/{}", attempt_step(run), a.number) }
                else { !mux::tagged(&p.id, "sent").is_empty() || !mux::tagged(&p.id, "pending").is_empty() };
            if told {
                let id = p.id.clone();
                return self.update(|r| if let Some(a) = r.attempt_mut() {
                    a.state = AttemptState::Working;
                    if let Some(s) = &mut a.sub { s.pane = Some(id); }
                }).map(|_| ());
            }
        }
        let name = s.name.clone();
        self.update(|r| {
            if let Some(a) = r.attempt_mut() { a.state = AttemptState::Waiting; }
            ask(r, AskKind::Launch, format!("{name} may not have started"), format!("Mallee was cut off while starting {name}, and cannot tell whether it got its task. Start it again?"), Some(Pick::Again), "Nothing else runs until you say".into(), vec![], vec![
                option(Pick::Again, "Start it again", format!("Ends {name} if it is there, and starts a new one"), false), stopping()]);
        }).map(|_| ())
    }

    /// Look at the sub at work: still at it, asking, done, or gone.
    fn follow(&mut self, run: &Run, panes: &[mux::Pane]) -> Result<(), String> {
        let a = run.attempt().ok_or("The run has no attempt")?;
        let s = a.sub.as_ref().ok_or("The attempt has no sub")?;
        self.tick(a.state == AttemptState::Working)?;
        if self.out_of_time(run) {
            self.watch = None;
            let left = put_down(&run.id);
            return if left.is_empty() { self.ask_time() } else { Err(left.join(". ")) };
        }
        let Some(p) = panes.iter().find(|p| p.factory == run.id && Some(&p.id) == s.pane.as_ref() && p.name == s.name) else {
            return self.update(|r| pause(r, &format!("{} was closed before it was done", s.name))).map(|_| ());
        };
        if self.watch.as_ref().is_none_or(|(id, _)| *id != p.id) { (self.watch, self.silent) = (Some((p.id.clone(), sub::Watch::default())), None); }
        let watch = &mut self.watch.as_mut().expect("just set").1;
        let outcome = watch.step(run.worktree.as_deref().unwrap_or(&run.root), p, &s.name);
        // From its hooks, else the transcript the watch just matched. Saved now: its pane may be gone at the next look.
        let id = Some(p.conversation().to_owned()).filter(|c| !c.is_empty()).unwrap_or_else(|| mux::last_conv(&p.id, &p.agent));
        // One that its hooks do not say, and that has not answered yet: its process may.
        let id = if id.is_empty() && s.conversation.is_none() { crate::session::said_session(p.pid, &p.agent).unwrap_or_default() } else { id };
        if !id.is_empty() && s.conversation.as_ref() != Some(&id) {
            self.update(|r| if let Some(s) = r.attempt_mut().and_then(|a| a.sub.as_mut()) { s.conversation = Some(id); })?;
        }
        let watch = &self.watch.as_ref().expect("just set").1;
        let told = outcome.is_some();
        let (state, said) = (watch.state, watch.said.clone());
        match state {
            "asks" if told => {
                // Its own question, answered as any sub's. A permission is the person's, so nothing here answers.
                if a.state != AttemptState::Asking {
                    self.update(|r| {
                        r.state = RunState::NeedsYou;
                        if let Some(a) = r.attempt_mut() { (a.state, a.line) = (AttemptState::Asking, first_line(&said)); }
                    })?;
                }
            }
            "ended" if told => return self.update(|r| pause(r, &first_line(&outcome.map(|o| o.1).unwrap_or_default()))).map(|_| ()),
            // Whether or not any words were found. An answer can still be coming in, so one with no result has a while
            // from when it first rests, which is before the watch is sure its turn is over.
            "done" | "resting" => {
                let quiet = self.silent.get_or_insert_with(Instant::now).elapsed() > GRACE;
                let mut report = proof::report(&said);
                // one that may not have its task is never sure to be done: the person looks
                let over = state == "done" || mux::tagged(&p.id, "reported").ends_with(":unsure");
                if over && (report.said.is_some() || quiet) {
                    (self.watch, self.silent) = (None, None);
                    // What the person approves is its last message, where that holds it: not what it said while working.
                    if let Some(last) = sub::final_words(run.worktree.as_deref().unwrap_or(&run.root), p).map(|l| proof::report(&l)).filter(|l| l.said.is_some() && !l.body.is_empty()) { report.body = last.body; }
                    return self.reported(run, report);
                }
            }
            _ => {
                self.silent = None;
                if a.state == AttemptState::Asking && state == "working" {
                    self.update(|r| {
                        r.state = RunState::Working;
                        if let Some(a) = r.attempt_mut() { (a.state, a.line) = (AttemptState::Working, String::new()); }
                    })?;
                }
            }
        }
        std::thread::sleep(LOOK);
        Ok(())
    }

    /// The agent is done. Check what it left, keep what it said, and send it to its gate.
    fn reported(&mut self, run: &Run, report: proof::Report) -> Result<(), String> {
        let i = run.index().ok_or("The run is at no step")?;
        let step = &run.setup.workflow.steps[i];
        let wt = run.worktree.as_deref().ok_or("The run has no worktree")?;
        let line = first_line(&report.summary);
        let live = look(run)?;
        let who = run.attempt().and_then(|a| a.sub.as_ref()).map(|s| s.name.clone()).unwrap_or_default();
        let dir = evidence_dir(run, &step.id, run.attempt().map_or(0, |a| a.number))?;
        let mut found = vec![];
        for e in &report.evidence { found.extend(shown(&dir, e)?.map(|path| Evidence::File { path })); }
        let editing = edits(&run.setup.workflow, &step.owner);
        let from = run.attempt().and_then(|a| a.from.clone());
        let mut stat = (0, 0);
        // Whoever changed it, a step that only reads was not on what it began with.
        let left = match run.attempt().and_then(|a| a.before.as_ref()) { Some(was) => changed(was, &checkout(wt)?), None => None };
        // Nor on the plan that was approved.
        let note = run.steps[..i].iter().filter(|s| s.passed).filter_map(|s| plan_of(s.attempts.last()?))
            .find_map(|(slug, was)| live.notes.iter().find(|(s, is, _)| s == slug && *is != was).map(|(_, is, _)| (was, *is)));
        let wrong = if editing && live.dirty { Some(format!("{who} left changes that are not committed")) }
            else if editing && live.head == from { Some(format!("{who} made no commit")) }
            else if !editing && live.head != run.head { Some(format!("{who} committed to the branch, which is not its to change")) }
            else if let Some(what) = left { Some(format!("{who} may only read, and the worktree changed during its step: {what}")) }
            else if !editing && let Some((was, is)) = note { Some(format!("{who} may only read, and the plan you approved changed during its step: v{was} {}", if is == 0 { "was deleted".into() } else { format!("is now v{is}") })) }
            else { None };
        if editing && let (Some(a), Some(b)) = (&from, &live.head) { stat = mallee_branches::lines_changed(Path::new(wt), a, b)?; }
        if wrong.is_none() && step.gate == Some(Gate::Person) && report.said == Some(Said::Pass) {
            if report.body.is_empty() { return self.update(|r| pause(r, &format!("{who} wrote nothing to approve"))).map(|_| ()); }
            let dir = notes::repo_dir_in(Path::new(wt)).ok_or("No notes folder")?;
            let slug = format!("factory/{}-{}", run.id, step.id);
            let title = format!("{}: {}", step.title, first_line(&run.setup.input.goal));
            let note = notes::Notes::open(&dir)?.write(&slug, Some(title), Some(line.clone()), proof::redact(&report.body), None, &who, None)?;
            found.push(Evidence::Note { slug, version: note.version });
        }
        self.update(|r| {
            if let Some(a) = r.attempt_mut() { (a.line, a.added, a.removed, a.evidence) = (line.clone(), stat.0, stat.1, found); }
            if let Some(why) = wrong { return pause(r, &why); }
            if editing { r.head = live.head.clone(); }
            let judged = matches!(step.gate, Some(Gate::Judgment { .. }));
            match report.said {
                None => {
                    // its last words can be why: a sign-in that ran out, a model it cannot have
                    let last = report.body.lines().map(str::trim).rfind(|l| !l.is_empty()).map(|l| format!(". It ended with: {}", first_line(l))).unwrap_or_default();
                    pause(r, &format!("{who} stopped without saying whether it is done{last}"));
                }
                Some(Said::Pass) if step.gate.is_some() => if let Some(a) = r.attempt_mut() {
                    a.state = if step.gate == Some(Gate::Person) { AttemptState::Waiting } else { AttemptState::Checking };
                },
                Some(Said::Pass) => pass(r, ""),
                Some(Said::Fail) if step.gate == Some(Gate::Review) => if let Some(a) = r.attempt_mut() { a.state = AttemptState::Checking },
                Some(Said::Fail) if step.gate.is_some() => fail(r, if line.is_empty() { "It did not hold" } else { &line }),
                Some(Said::Unsure) if judged => doubt(r, &line, &live),
                _ => pause(r, if line.is_empty() { "It could not be done" } else { &line }),
            }
        }).map(|_| ())
    }

    fn judge(&mut self, run: &Run) -> Result<(), String> {
        let i = run.index().ok_or("The run is at no step")?;
        match run.setup.workflow.steps[i].gate.clone() {
            Some(Gate::Tests { regression, checks }) => self.tests(run, regression, checks),
            Some(Gate::Review) => self.review(run),
            Some(Gate::Judgment { .. }) => {
                let live = look(run)?;
                self.update(|r| {
                    // a yes with nothing to show for it is not one
                    let shown = r.attempt().is_some_and(|a| a.evidence.iter().any(|e| matches!(e, Evidence::File { .. })));
                    if shown { pass(r, "") } else { doubt(r, "It says yes, and links nothing that shows it", &live) }
                }).map(|_| ())
            }
            Some(Gate::Person) | None => Err("This step has nothing to judge".into()),
        }
    }

    /// The named checks, run here by Mallee on commits it checks out itself.
    fn tests(&mut self, run: &Run, regression: Option<String>, checks: Vec<String>) -> Result<(), String> {
        let wt = run.worktree.clone().ok_or("The run has no worktree")?;
        let (base, head) = (run.setup.base.commit.clone(), run.head.clone().ok_or("The run has no commit")?);
        let branch = run.setup.branch.clone().ok_or("This run has no branch")?;
        let mut all: Vec<(String, String, bool)> = vec![];
        if let Some(name) = regression {
            let commits = git(&wt, &["rev-list", "--reverse", "--first-parent", &format!("{base}..{head}")])?;
            let commits: Vec<&str> = commits.lines().collect();
            let [test, _, ..] = commits[..] else { return self.update(|r| fail(r, "The regression test is not in a commit of its own, before the fix")).map(|_| ()) };
            let files = git(&wt, &["diff", "--name-only", "-z", &base, test])?;
            let mut args = vec!["diff", "--name-only", test, head.as_str(), "--"];
            args.extend(files.split_terminator('\0'));
            let since = git(&wt, &args)?;
            if !since.is_empty() { return self.update(|r| fail(r, &format!("The regression changed after its own commit: {}", since.replace('\n', ", ")))).map(|_| ()); }
            all.extend([(name.clone(), test.to_owned(), true), (name, head.clone(), false)]);
        }
        all.extend(checks.into_iter().map(|c| (c, head.clone(), false)));
        let attempt = run.attempt().ok_or("The run has no attempt")?;
        let done = attempt.evidence.iter().filter(|e| matches!(e, Evidence::Command { .. })).count();
        for (n, (name, commit, alone)) in all.into_iter().enumerate().skip(done) {
            let check = run.setup.workflow.checks.get(&name).ok_or_else(|| format!("No check {name}"))?.clone();
            let to: &[&str] = if alone { &["switch", "-q", "--detach", &commit] } else { &["switch", "-q", &branch] };
            git(&wt, to)?;
            let job = format!("{}-{}-{}-{}", run.id, attempt_step(run), attempt.number, n + 1);
            let ran = match self.job(&job, &wt, &check.argv, u64::from(check.timeout_s))? {
                Ok(ran) => ran,
                Err(cut) => { git(&wt, &["switch", "-q", &branch])?; return self.cut(cut); }
            };
            let clean = !mallee_branches::dirty(Path::new(&wt))? && git(&wt, &["rev-parse", "HEAD"])? == commit;
            let mut verdict = if alone { proof::on_base(&name, &ran) } else { proof::on_fix(&name, &ran) };
            if !clean && verdict == Verdict::Pass { verdict = Verdict::Unclear(format!("{name} changed the worktree it ran in")); }
            let one = self.kept(&job, &name, &check.argv, &wt, &commit, &ran, verdict == Verdict::Pass)?;
            if clean { git(&wt, &["switch", "-q", &branch])?; }
            let held = verdict == Verdict::Pass;
            // In one change: cut off between the two, a failed check would be taken as done.
            self.update(|r| {
                if let Some(a) = r.attempt_mut() { a.evidence.push(one); }
                match verdict { Verdict::Pass => {} Verdict::Fail(why) => fail(r, &why), Verdict::Unclear(why) => pause(r, &why) }
            })?;
            self.cleared(&wt, &job);
            if !held { return Ok(()); }
        }
        // The branch can have moved while they ran.
        let live = look(run)?;
        self.update(|r| if !drift(r, &live) { if live.dirty { pause(r, DIRTY) } else { pass(r, "") } }).map(|_| ())
    }

    /// What this review of these commits holds, not what its reviewer or another says of it.
    fn review(&mut self, run: &Run) -> Result<(), String> {
        let wt = run.worktree.clone().ok_or("The run has no worktree")?;
        let slug = run.attempt().and_then(|a| a.review.clone()).ok_or("The attempt has no review")?;
        let reviews = Reviews::at(&wt).on(&slug);
        let state = reviews.state().map_err(|e| e.to_string())?;
        if let Some(head) = &run.head && state.head != *head { return self.update(|r| pause(r, "The review is of another commit")).map(|_| ()); }
        let change = &run.setup.input.change;
        if run.head.is_none() && run.attempt().is_some_and(|a| a.seen.is_some()) && run.attempt().map(|a| a.seen.clone()) != Some(exact(&wt, change)?) {
            return self.update(|r| pause(r, "What is reviewed changed during the review")).map(|_| ());
        }
        let commit = if state.head.is_empty() { git(&wt, &["rev-parse", "HEAD"])? } else { state.head.clone() };
        let stops = if state.path.is_empty() { reviews.propose_path().map_err(|e| e.to_string())? } else { state.path.clone() };
        let (found, warned, count) = (blockers(&state), warnings(&state), state.threads.len());
        self.update(|r| {
            r.path = stops.into_iter().map(|s| ReadingStop { file: s.file, line: s.line, why: s.why }).collect();
            if let Some(a) = r.attempt_mut() { a.evidence.push(Evidence::Review { slug, commit, findings: count.max(found.len() + warned.len()), blockers: found.len(), warnings: warned.len() }); }
            if !r.setup.workflow.edits() || found.is_empty() { return pass(r, ""); }
            let why = format!("The review found {} blocker{}: {}", found.len(), if found.len() == 1 { "" } else { "s" }, found[0].what);
            r.fixed.extend(found);
            fail(r, &why);
        }).map(|_| ())
    }

    /// Run a command as a job in the worktree, or follow it when it already runs, until it ends or its time is up.
    fn job(&mut self, name: &str, wt: &str, argv: &[String], timeout: u64) -> Result<Result<Ran, Cut>, String> {
        let find = || jobs::list().map(|all| all.into_iter().find(|j| j.run.name == name && j.run.wt == wt));
        self.tick(false)?;
        // One of this name that is not the run's is left alone: launching beside it is refused.
        let own = mux::factory_panes(&run_of(&self.store))?;
        let mut job = match find()?.filter(|j| own.iter().any(|(_, id, _)| *id == j.pane)) { Some(j) => j, None => jobs::launch(wt, name, Some("."), &[], argv)? };
        loop {
            self.tick(true)?;
            let run = self.store.read()?;
            let spent = (now() - job.run.started as i64).max(0) as u64;
            if !job.status.live() {
                let exit = if let Status::Exited(code) = job.status { Some(code) } else { None };
                return Ok(Ok(Ran { exit, timed_out: false, seconds: spent, output: jobs::output(&job, "-")? }));
            }
            let cut = if run.stop { Some(Cut::Stop) } else if self.out_of_time(&run) { Some(Cut::Time) } else { None };
            if cut.is_some() || spent >= timeout {
                let output = jobs::output(&job, "-").unwrap_or_default();
                let _ = jobs::stop(wt, name, Some(&job.run.id));
                let began = Instant::now();
                while began.elapsed() < Duration::from_secs(3) && find()?.is_some_and(|j| j.status.live()) { std::thread::sleep(LOOK / 2); }
                if let Some(j) = find()?.filter(|j| j.status.live()) { jobs::close(&j)?; }
                if find()?.is_some_and(|j| j.status.live()) { return Err(format!("{name} did not stop")); }
                return Ok(match cut { Some(cut) => Err(cut), None => Ok(Ran { exit: None, timed_out: true, seconds: spent, output }) });
            }
            std::thread::sleep(LOOK / 2);
            match find()? {
                Some(j) if j.run.id == job.run.id => job = j,
                _ => return Ok(Ok(Ran { exit: None, timed_out: false, seconds: spent, output: String::new() })),
            }
        }
    }

    fn cut(&mut self, cut: Cut) -> Result<(), String> {
        // a stop is taken up by the next look
        match cut { Cut::Stop => Ok(()), Cut::Time => self.ask_time() }
    }

    /// A finished command as evidence, its output redacted before it is written.
    #[allow(clippy::too_many_arguments)]
    fn kept(&self, job: &str, name: &str, argv: &[String], wt: &str, commit: &str, ran: &Ran, expected: bool) -> Result<Evidence, String> {
        let output = proof::redact(&ran.output);
        let log = self.store.dir.join("logs").join(format!("{job}.log"));
        whole(&log, output.as_bytes())?;
        Ok(Evidence::Command {
            name: name.into(), argv: argv.to_vec(), host: crate::places::this_host().into(), folder: wt.into(), commit: commit.into(),
            exit: ran.exit, tests: proof::tests_run(&output), expected, seconds: ran.seconds, excerpt: proof::excerpt(&output), log: log.to_string_lossy().into_owned(),
        })
    }

    /// Its evidence is saved: the terminal, which still has the output as it was, can go.
    fn cleared(&self, wt: &str, name: &str) {
        if let Ok(all) = jobs::list() && let Some(j) = all.iter().find(|j| j.run.name == name && j.run.wt == wt) { let _ = jobs::close(j); }
    }

    /// The person stopped the run: all it runs ends, the worktree and its commits are kept. What could not be done
    /// is said. It is stopped either way.
    fn halt_all(&mut self, run: &Run) -> Result<(), String> {
        self.watch = None;
        let mut left = put_down(&run.id);
        if let (Some(branch), Some(wt)) = (&run.setup.branch, &run.worktree) && run.at.is_some() {
            // never left on the base, where a check may have been
            if !Path::new(wt).exists() { left.push(format!("Its worktree {wt} is gone")); }
            else if let Err(e) = git(wt, &["rev-parse", "--abbrev-ref", "HEAD"]).and_then(|at| if at == "HEAD" { git(wt, &["switch", "-q", branch]) } else { Ok(at) }) {
                left.push(format!("Its worktree could not be put back on {branch}: {e}"));
            }
        }
        self.store.update(|r| { stopped(r, left); Ok::<_, String>(()) }).map(|_| ())
    }

    /// The change edits what checks it: nothing may go green on it until the person has seen how.
    fn ask_checks(&mut self, files: Vec<String>, diff: String, hash: String, live: &Live) -> Result<(), String> {
        const MOST: usize = 100_000;
        let shown: String = diff.chars().take(MOST).collect();
        let cut = shown.len() < diff.len();
        self.update(|r| {
            r.own_checks = Some(OwnChecks { files, hash, allowed: false });
            ask_checks(r, shown, cut, live);
        }).map(|_| ())
    }
}

/// `cut`: `diff` is only its beginning, and nobody says yes to what they were not shown.
fn ask_checks(run: &mut Run, diff: String, cut: bool, live: &Live) {
    let (Some(i), Some(files)) = (run.index(), run.own_checks.as_ref().map(|c| c.files.iter().map(|f| one_line(f)).collect::<Vec<_>>())) else { return };
    let step = run.setup.workflow.steps[i].clone();
    let mut options = if live.dirty || cut { vec![] } else { vec![option(Pick::Approve, "Go on with these changes", format!("Runs {} with them", step.title), true)] };
    if let Some(to) = &step.on_fail { let to = name(run, to); options.push(option(Pick::SendBack, format!("Send back to {to}"), format!("{to} runs again with your reason"), true)); }
    options.push(stopping());
    let bound = std::iter::once(format!("head {}", short(run.head.as_deref().unwrap_or_default()))).chain(files.iter().cloned()).chain(live.dirty.then(|| DIRTY.into())).collect();
    let why = "A change that edits its own checks can pass without being right".into();
    let mut question = format!("It changes {}, which the checks or the review go by.", files.join(", "));
    question += if cut { " This change is too long to be shown whole, so it can't be approved here. Only its beginning is below." } else { " Go on?" };
    ask(run, AskKind::Checks, "The change edits what checks it".into(), question, None, why, bound, options);
    shows(run, |a| (a.diff, a.cut) = (Some(diff), cut));
}

/// Stopped, with what could not be cleaned up in words.
pub(super) fn stopped(run: &mut Run, left: Vec<String>) {
    end(run, AttemptState::Stopped, "You stopped it");
    let why = std::iter::once("You stopped it".to_owned()).chain(left).collect::<Vec<_>>().join(". ");
    (run.ask, run.state) = (None, RunState::Stopped { why });
}

fn run_of(store: &Store) -> String { store.dir.file_name().unwrap_or_default().to_string_lossy().into_owned() }

/// Processes now: each with its parent and whether it is more than a zombie.
fn processes() -> Result<Vec<(u32, u32)>, String> {
    let out = std::process::Command::new("ps").args(["-A", "-o", "pid=,ppid=,stat="]).output().map_err(|e| format!("ps: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| {
        let mut f = l.split_whitespace();
        let row = (f.next()?.parse().ok()?, f.next()?.parse().ok()?);
        (!f.next()?.starts_with('Z')).then_some(row)
    }).collect())
}

/// Closes the run's own agents that are at rest: how many, and how many are left at work or asking. What the run
/// did not start stays.
pub(super) fn close_resting(run: &str) -> Result<(usize, usize), String> {
    let (resting, busy): (Vec<_>, Vec<_>) = mux::try_all_panes()?.into_iter().filter(|p| p.factory == run && !p.agent.is_empty()).partition(sub::at_rest);
    if !resting.is_empty() {
        let left = end_panes(run, |id| resting.iter().any(|p| p.id == id));
        if !left.is_empty() { return Err(left.join(". ")); }
    }
    Ok((resting.len(), busy.len()))
}

/// Ends every pane that carries the run's mark.
fn put_down(run: &str) -> Vec<String> { end_panes(run, |_| true) }

/// Ends the panes of the run's mark that `which` takes, with all they started, and sees that they ended. What did not, in words.
// ponytail: found by parent, so a program that detached before this look, its parent gone, is not. cgroups would see it on Linux.
fn end_panes(run: &str, which: impl Fn(&str) -> bool) -> Vec<String> {
    // Protocol workers have no terminal. Stop them through their owning driver.
    for id in crate::wired::all() {
        if !run.is_empty() && which(&id) && mux::tagged(&id, "factory") == run {
            crate::wired::close(&id);
        }
    }
    let mine = || mux::factory_panes(run).map(|mut all| { all.retain(|(_, id, _)| which(id)); all });
    let mut left = vec![];
    // Again, for what an agent was opening as it was ended.
    for _ in 0..3 {
        left.clear();
        let panes = match mine() { Ok(p) => p, Err(e) => return vec![format!("Mallee could not look for what it left running: {e}")] };
        if panes.is_empty() { return left; }
        let mut kin: Vec<u32> = panes.iter().map(|p| p.2).filter(|p| *p > 1).collect();
        let all = match processes() { Ok(all) => all, Err(e) => { left.push(e); vec![] } };
        let mut i = 0;
        while i < kin.len() {
            let more: Vec<u32> = all.iter().filter(|(p, up)| *up == kin[i] && !kin.contains(p)).map(|(p, _)| *p).collect();
            kin.extend(more);
            i += 1;
        }
        for (mux, id, _) in &panes { mux.close(id); }
        let alive = || processes().unwrap_or_default().into_iter().map(|(p, _)| p).filter(|p| kin.contains(p)).collect::<Vec<_>>();
        let began = Instant::now();
        while !alive().is_empty() && began.elapsed() < Duration::from_secs(3) { std::thread::sleep(LOOK / 2); }
        for pid in alive() { let _ = std::process::Command::new("kill").args(["-KILL", &pid.to_string()]).status(); }
        std::thread::sleep(LOOK / 5);
        left.extend(alive().iter().map(|pid| format!("Process {pid} did not end")));
    }
    if let Ok(panes) = mine() { left.extend(panes.iter().map(|(_, id, _)| format!("Terminal {id} did not close"))); }
    left
}

/// A checkout as it is: where it is, and every file that differs from its commit.
fn checkout(wt: &str) -> Result<Checkout, String> {
    let mut files = std::collections::BTreeMap::new();
    for args in [&["diff", "--no-ext-diff", "--no-renames", "--name-only", "-z", "HEAD"][..], &["ls-files", "-z", "--others", "--exclude-standard", "--full-name", ":/"], &["diff", "--no-ext-diff", "--no-renames", "--name-only", "-z", "--cached"]] {
        for path in git(wt, args)?.split('\0').filter(|p| !p.is_empty()) {
            // named by two of them when it is staged, which counts too
            files.entry(path.to_owned()).and_modify(|h: &mut String| h.push('+')).or_insert_with(|| std::fs::read(Path::new(wt).join(path)).map_or("gone".into(), |b| notes::hash(&b)));
        }
    }
    Ok(Checkout { branch: git(wt, &["rev-parse", "--abbrev-ref", "HEAD"])?, head: git(wt, &["rev-parse", "HEAD"])?, files })
}

/// What changed in a checkout between two looks, in words.
fn changed(was: &Checkout, is: &Checkout) -> Option<String> {
    let mut all = vec![];
    if was.branch != is.branch { all.push(format!("it is on {}, not {}", is.branch, was.branch)); }
    if was.head != is.head { all.push(format!("{} is now at {}", is.branch, short(&is.head))); }
    let mut files: Vec<&str> = was.files.keys().chain(is.files.keys()).filter(|f| was.files.get(*f) != is.files.get(*f)).map(String::as_str).collect();
    files.sort_unstable();
    files.dedup();
    all.extend(files.iter().take(5).map(|f| (*f).to_owned()));
    if files.len() > 5 { all.push(format!("{} more", files.len() - 5)); }
    (!all.is_empty()).then(|| all.join(", "))
}

/// What a review of a checkout or a range looks at, as it is now. None for a pull request, whose commits were fetched.
fn exact(wt: &str, change: &Open) -> Result<Option<String>, String> {
    let mut seen = git(wt, &["rev-parse", "HEAD"])?;
    match change {
        Open::Pr(_) => return Ok(None),
        Open::Range(r) => {
            let (a, b) = r.split_once("...").or_else(|| r.split_once("..")).unwrap_or((r, "HEAD"));
            seen.clear();
            for end in [a, b] { seen += &git(wt, &["rev-parse", "--verify", &format!("{}^{{commit}}", if end.is_empty() { "HEAD" } else { end })])?; }
        }
        Open::Worktree => {
            seen += &git(wt, &["diff", "--no-ext-diff", "--binary", "HEAD"])?;
            for path in git(wt, &["ls-files", "-z", "--others", "--exclude-standard", "--full-name", ":/"])?.split('\0').filter(|p| !p.is_empty()) {
                seen += &format!("\0{path}\0{}", notes::hash(&std::fs::read(Path::new(wt).join(path)).unwrap_or_default()));
            }
        }
    }
    Ok(Some(notes::hash(seen.as_bytes())))
}

/// A file an agent names as evidence, when it is one it left in its attempt's own folder. Redacted if it is text.
fn shown(dir: &Path, named: &str) -> Result<Option<String>, String> {
    let (Ok(dir), Ok(path)) = (dir.canonicalize(), dir.join(named).canonicalize()) else { return Ok(None) };
    if !path.starts_with(&dir) || !path.is_file() || path.to_string_lossy().contains(char::is_control) { return Ok(None); }
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.is_empty() { return Ok(None); }
    if let Ok(text) = std::str::from_utf8(&bytes) {
        let clean = proof::redact(text);
        if clean != text { whole(&path, clean.as_bytes())?; }
    }
    Ok(Some(path.to_string_lossy().into_owned()))
}

fn attempt_step(run: &Run) -> &str { run.at.as_deref().unwrap_or_default() }

/// An uncertain judgment, for the person to make from the same evidence.
fn doubt(run: &mut Run, why: &str, live: &Live) {
    let Some(i) = run.index() else { return };
    let step = run.setup.workflow.steps[i].clone();
    let Some(Gate::Judgment { question }) = &step.gate else { return };
    if let Some(a) = run.attempt_mut() { a.state = AttemptState::Waiting; }
    let next = run.steps.get(i + 1).map_or_else(|| run.setup.ends.clone(), |s| format!("Goes on to {}", name(run, &s.id)));
    let (there, mut against) = files(run);
    if live.dirty { against.push(DIRTY.into()); }
    let mut options = if against.is_empty() { vec![option(Pick::Yes, "Yes", next, true)] } else { vec![] };
    if let Some(to) = &step.on_fail { let to = name(run, to); options.push(option(Pick::No, "No", format!("{to} runs again with your reason"), true)); }
    options.push(stopping());
    let bound = run.head.iter().map(|h| format!("head {}", short(h))).chain(there).chain(against).collect();
    ask(run, AskKind::Judge, format!("{} is not sure", step.title), question.clone(), None, why.into(), bound, options);
}

/// `draft-fix`, `draft-test-2`: what the run is about, the step and its attempt. Free now.
fn named(run: &Run, step: &str, attempt: u32, panes: &[mux::Pane]) -> String {
    let about = run.setup.branch.as_deref().and_then(|b| b.rsplit('/').next()).map(sub::names::slug).filter(|s| !s.is_empty()).unwrap_or_else(|| "run".into());
    let step: String = step.replace('_', "-").chars().take(8).collect();
    let step = step.trim_matches('-').replace("--", "-");
    let tail = if attempt > 1 { format!("{step}-{attempt}") } else { step };
    let mut stem = about.split('-').next().unwrap_or("run").to_owned();
    for n in 2.. {
        let name = sub::names::suffix(&stem, &tail);
        if sub::names::check(&name).is_ok() && sub::names::available(panes, &name).is_ok() { return name; }
        stem = format!("r{n}");
    }
    unreachable!("some number is free")
}

/// All a step's agent is told: the goal, what was settled, what came back, the result due and how to say it.
fn prompt(run: &Run, i: usize, attempt: u32, review: Option<&str>, wt: &str) -> Result<String, String> {
    use std::fmt::Write;
    let w = &run.setup.workflow;
    let step = &w.steps[i];
    let editing = edits(w, &step.owner);
    let mut out = String::new();
    let _ = writeln!(out, "You do one step, {}, of the workflow {} in {wt}. Mallee runs the workflow: do this step only.\n\nGoal:\n{}", step.title, w.title, run.setup.input.goal.trim());
    for (s, r) in w.steps.iter().zip(&run.steps).take(i).filter(|(_, r)| r.passed) {
        let Some(a) = r.attempts.last() else { continue };
        if let Some((slug, version)) = plan_of(a) {
            let dir = notes::repo_dir_in(Path::new(wt)).ok_or("No notes folder")?;
            let (_title, _summary, body, _by, _at) = notes::Notes::open(&dir)?.version(slug, version)?.ok_or_else(|| format!("{slug} has no version {version}"))?;
            let _ = writeln!(out, "\n{} v{version}, approved by the person:\n{body}\n\nThat approval is of the note {slug} as it is. Do not write to it, whatever else says to keep notes current: say what differs in your reply.", s.title);
        } else if !a.line.is_empty() { let _ = writeln!(out, "\n{}: {}", s.title, a.line); }
    }
    if let Some(why) = &run.returned { let _ = writeln!(out, "\nWhat came back:\n{why}"); }
    let _ = writeln!(out, "\nThis step is done when: {}", step.done);
    if let Some(base) = run.setup.branch.as_ref().map(|_| short(&run.setup.base.commit)) { let _ = writeln!(out, "The base is {base}. The change so far is `git diff {base}..HEAD`."); }
    match &step.gate {
        Some(Gate::Review) => {
            let words = Reviews::at(wt).on(review.unwrap_or_default()).pass().map_err(|e| e.to_string())?;
            let _ = writeln!(out, "\n{words}\nThen write the order to read the change in, with the same -t: a JSON list of {{\"file\",\"line\",\"why\"}} on the standard input of `mallee review … path set`.");
            if !run.rules.trim().is_empty() { let _ = writeln!(out, "Judge by these rules, saved when the run started, and not by any others the brief shows:\n{}", run.rules.trim()); }
            let _ = writeln!(out, "Say pass once your findings are filed, whatever they are. Mallee counts the blockers.");
        }
        Some(Gate::Judgment { question }) => { let _ = writeln!(out, "\nAnswer this: {question}\nSay pass for a clear yes, fail for a clear no, and unsure when the evidence does not settle it. Link the file that shows it."); }
        Some(Gate::Tests { .. }) => { let _ = writeln!(out, "\nMallee runs the named checks itself after you. Look for what they would miss."); }
        Some(Gate::Person) => { let _ = writeln!(out, "\nWrite it in full in your reply, above the result. The person approves those exact words."); }
        None => {}
    }
    if editing {
        let tested = w.steps[i..].iter().any(|s| matches!(s.gate, Some(Gate::Tests { regression: Some(_), .. })));
        if tested { let _ = writeln!(out, "\nCommit the regression test alone first, then the fix in later commits. The test must fail at its own commit and pass unchanged at the last one. To change the test, make its commit again from {} and put the fix back on top.", short(&run.setup.base.commit)); }
    }
    // The test has to be where the regression check looks for it: in the plan, and in the fix.
    if editing || step.gate == Some(Gate::Person) {
        for s in &w.steps[i..] {
            let Some(Gate::Tests { regression, checks }) = &s.gate else { continue };
            for (name, on) in regression.iter().map(|r| (r, "at the test's own commit, where it must fail, and at the last, where it must pass")).chain(checks.iter().map(|c| (c, "at the last commit, where it must pass"))) {
                if let Some(c) = w.checks.get(name) { let _ = writeln!(out, "Mallee then runs {name}, `{}`, {on}.", shown_line(&c.argv)); }
            }
        }
    }
    if editing { let _ = writeln!(out, "Commit all of your work to {}.", run.setup.branch.as_deref().unwrap_or("this branch")); }
    else { let _ = writeln!(out, "\nDo not change, commit or stage any file in {wt}. Put evidence you make in {}.", evidence_dir(run, &step.id, attempt)?.display()); }
    let _ = write!(out, "Never push, open a pull request or merge.\n\n{}", proof::FORM);
    Ok(out)
}

/// Where an attempt's agent leaves recordings and transcripts: beside the run, not in its worktree.
fn evidence_dir(run: &Run, step: &str, attempt: u32) -> Result<std::path::PathBuf, String> {
    let dir = Store::at(Path::new(&run.root), &run.id)?.dir.join("evidence").join(format!("{step}-{attempt}"));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finding_settled_by_a_person_holds_nothing_back_once_its_line_goes() {
        let count = |standing: &str| {
            let thread = |severity: &str| serde_json::json!({ "state": "detached", "standing": standing, "severity": severity });
            let state = serde_json::from_value(serde_json::json!({ "threads": [thread("blocker"), thread("minor")] })).unwrap();
            (blockers(&state).len(), warnings(&state).len())
        };
        assert_eq!((count("open"), count("wontfix"), count("resolved")), ((1, 1), (1, 1), (0, 0)));
    }

    /// A run at the first step of these, waiting for nothing yet.
    fn at_step(id: &str) -> Run {
        let steps = serde_json::json!([{"id": "fix", "title": "Fix", "owner": "maker", "done": "It is mended.", "optional": false}, {"id": "test", "title": "Test", "owner": "maker", "done": "It passes.", "optional": false, "on_fail": "fix"}]);
        serde_json::from_value(serde_json::json!({
            "id": "0a1b2c3d", "thread": "factory:0a1b2c3d", "revision": 1, "rules": "", "mallee": "0", "root": "/nonexistent/shop", "state": {"kind": "working"}, "head": "3f9e1c2aaaa",
            "active_seconds": 0, "limit_seconds": 60, "returns_used": 0, "returns_allowed": 2, "at": id, "prepared": [], "answered": [], "fixed": [], "path": [],
            "steps": [{"id": "fix", "passed": true, "attempts": []}, {"id": "test", "passed": false, "attempts": []}], "started": 0, "changed": 0, "stop": false, "launched": 0,
            "setup": {
                "workflow": {"id": "bug_fix", "title": "Bug fix", "origin": "built_in", "machine": "local", "limits": {"active_minutes": 1, "automatic_returns": 2}, "steps": steps, "roles": {}, "checks": {}},
                "input": {"goal": "Mend the shop's tank", "provided": true, "change": mallee_review::Open::Worktree},
                "base": {"name": "main", "commit": "a"}, "host": {"name": "local", "label": "this computer"}, "steps": [], "commands": [], "leaves": [], "stops": [], "ends": "Ready for PR", "gaps": [],
            },
        })).unwrap()
    }

    #[test]
    fn a_change_of_the_checks_that_was_cut_gets_no_yes() {
        let mut run = at_step("test");
        run.own_checks = Some(OwnChecks { files: vec!["suite.sh\nhead 1234567".into()], hash: "h".into(), allowed: false });
        ask_checks(&mut run, "-test".into(), false, &Live::default());
        let whole = run.ask.clone().unwrap();
        assert!(whole.options.iter().any(|o| o.pick == Pick::Approve) && whole.bound[1] == "suite.sh⏎head 1234567", "{whole:?}");
        ask_checks(&mut run, "-test".into(), true, &Live::default());
        let cut = run.ask.clone().unwrap();
        assert!(cut.cut && cut.options.iter().map(|o| o.pick).eq([Pick::SendBack, Pick::Stop]) && cut.question.contains("can't be approved"), "{cut:?}");
        assert_ne!(cut.key, whole.key);
    }
}
