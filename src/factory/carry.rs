//! The process that carries a run: it starts each step's agent as a sub, runs the checks as jobs, judges the
//! gates and moves on, back, or to a question for the person. Mallee decides, not an agent: an agent's
//! report only says what to look at, except where a gate asks for its judgment.
//!
//! The state is saved before each launch. Opened again after a crash, a launch that is there is followed,
//! and one that cannot be told apart from none waits for the person. Nothing here pushes, opens or merges.
use super::proof::{self, Ran, Said, Verdict};
use super::run::*;
use super::{By, Choice, Gate, Mode, STARTER, Workflow, run::Store};
use crate::job::Status;
use crate::review::{Open, Reviews};
use crate::session::now;
use crate::{jobs, mux, notes, sub};
use std::path::Path;
use std::time::{Duration, Instant};

const LOOK: Duration = Duration::from_millis(500);

/// Why a wait was cut short.
enum Cut { Stop, Time }

/// Carry run `id` until it is over. Returns at once when another process has it.
pub fn carry(dir: &Path, id: &str) -> Result<(), String> {
    let store = Store::at(dir, id)?;
    let Some(_own) = store.own()? else { return Ok(()) };
    let mut c = Carrier { store, watch: None, since: Instant::now(), owed: Duration::ZERO, silent: None };
    loop {
        let run = c.store.read()?;
        if run.state.over() { return Ok(()); }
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

fn git(dir: &str, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).stdin(std::process::Stdio::null()).output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).trim().into()) } else { Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&out.stderr).trim())) }
}

fn short(commit: &str) -> &str { commit.get(..7).unwrap_or(commit) }

fn first_line(text: &str) -> String { proof::redact(text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default()).chars().take(200).collect() }

/// What the run rests on that others can change.
#[derive(Default)]
struct Live {
    /// the branch's commit
    head: Option<String>,
    dirty: bool,
    /// each plan's version now, by its note
    notes: Vec<(String, i64)>,
    /// blockers in the last review, whoever filed them and whatever an agent says of them
    blockers: usize,
}

fn plan_of(a: &Attempt) -> Option<(&str, i64)> {
    a.evidence.iter().find_map(|e| match e { Evidence::Note { slug, version } => Some((slug.as_str(), *version)), _ => None })
}

fn look(run: &Run) -> Result<Live, String> {
    let mut live = Live::default();
    let Some(wt) = run.worktree.as_deref().filter(|_| run.setup.workflow.edits()) else { return Ok(live) };
    let branch = run.setup.branch.as_deref().ok_or("This run has no branch")?;
    live.head = Some(git(wt, &["rev-parse", "--verify", &format!("refs/heads/{branch}")])?);
    live.dirty = mallee_branches::dirty(Path::new(wt))?;
    let mut slugs: Vec<&str> = run.steps.iter().filter_map(|s| plan_of(s.attempts.last()?).map(|(slug, _)| slug)).collect();
    slugs.dedup();
    if !slugs.is_empty() {
        let all = notes::Notes::open(&notes::repo_dir_in(Path::new(wt)).ok_or("No notes folder")?)?;
        // a plan taken out has no version to approve
        for slug in slugs { live.notes.push((slug.into(), all.read(slug)?.map_or(0, |n| n.version))); }
    }
    if let Some(slug) = run.steps.iter().filter(|s| s.passed).filter_map(|s| s.attempts.last()?.review.as_deref()).next_back() {
        live.blockers = blockers(&Reviews::at(wt).on(slug).state().map_err(|e| e.to_string())?).len();
    }
    Ok(live)
}

/// A blocker counts until a person resolves it. An agent's `wontfix` or claimed fix does not clear it, nor does
/// losing its line.
fn blockers(state: &crate::review::State) -> Vec<Finding> {
    state.threads.iter().filter(|t| t.severity == "blocker" && t.state != "resolved")
        .map(|t| Finding { review: state.slug.clone(), file: t.file.clone(), line: t.line, what: first_line(&t.first) }).collect()
}

fn edits(w: &Workflow, owner: &str) -> bool { w.roles.get(owner).is_some_and(|r| r.mode == Mode::Edits) }
/// The last step that edits.
fn editor(run: &Run) -> Option<usize> { run.setup.workflow.steps.iter().rposition(|s| edits(&run.setup.workflow, &s.owner)) }

/// Take back what rested on a commit or plan that has changed since. Whether the run moved.
fn drift(run: &mut Run, live: &Live) -> bool {
    let Some(at) = run.index() else { return false };
    for i in 0..at {
        let Some((slug, version)) = run.steps[i].attempts.last().filter(|_| run.steps[i].passed).and_then(plan_of) else { continue };
        let Some((_, now_at)) = live.notes.iter().find(|(s, _)| s == slug) else { continue };
        if *now_at == version { continue; }
        let line = format!("The plan changed to v{now_at}. What rested on v{version} no longer counts");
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

fn end(run: &mut Run, state: AttemptState, line: &str) {
    if let Some(a) = run.attempt_mut() {
        (a.state, a.ended) = (state, Some(now()));
        if !line.is_empty() { a.line = line.into(); }
    }
}

fn pass(run: &mut Run, line: &str) {
    end(run, AttemptState::Passed, line);
    let Some(i) = run.index() else { return };
    run.steps[i].passed = true;
    (run.returned, run.ask, run.state) = (None, None, RunState::Working);
    if let Some(next) = run.steps.get(i + 1) { run.at = Some(next.id.clone()); return; }
    run.at = None;
    let ends = if run.setup.workflow.edits() { run.pr_draft = Some(draft(run)); run.setup.ends.clone() }
        else if evidence(run).any(|e| matches!(e, Evidence::Review { findings: 1.., .. })) { "Reviewed with findings".into() }
        else { run.setup.ends.clone() };
    run.state = RunState::Finished { ends };
}

/// Each step's last attempt's evidence.
fn evidence(run: &Run) -> impl Iterator<Item = &Evidence> { run.steps.iter().filter_map(|s| s.attempts.last()).flat_map(|a| &a.evidence) }

/// A gate failed: back to its step's return, or to the person when there is none or the returns are used.
fn fail(run: &mut Run, why: &str) {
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
    for e in run.attempt().into_iter().flat_map(|a| &a.evidence) {
        if let Evidence::Command { argv, commit, excerpt, expected: false, .. } = e { told += &format!("\n\n$ {}  (at {})\n{excerpt}", mallee_machines::run::shell_join(argv), short(commit)); }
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
    let shown = serde_json::json!([kind, title, question, bound, options, run.head, run.answered.len()]);
    let key = AskKey {
        run: run.id.clone(),
        step: run.at.clone().unwrap_or_else(|| "setup".into()),
        attempt: run.attempt().map_or(run.prepared.len() as u32, |a| a.number),
        inputs: notes::hash(shown.to_string().as_bytes())[..12].to_owned(),
    };
    run.ask = Some(Ask { key, kind, title, question, recommend, why, bound, options });
    run.state = RunState::NeedsYou;
}

/// The current step's person gate, drawn from what is there now.
fn approve(run: &mut Run, live: &Live) {
    let Some(i) = run.index() else { return };
    let step = run.setup.workflow.steps[i].clone();
    let mut what = step.title.clone();
    let mut bound = vec![];
    if let Some(a) = run.attempt_mut() {
        for e in &mut a.evidence {
            if let Evidence::Note { slug, version } = e {
                if let Some((_, v)) = live.notes.iter().find(|(s, _)| s == slug) { *version = *v; }
                what = format!("{} v{version}", step.title);
                bound.push(what.clone());
            }
        }
    }
    let after = editor(run).is_some_and(|e| i > e);
    let mut against = vec![];
    if after {
        what = short(run.head.as_deref().unwrap_or_default()).to_owned();
        bound.push(format!("head {what}"));
        if live.dirty { against.push("The worktree has changes that are not committed, so they are not in what was checked".to_owned()); }
        if live.blockers > 0 { against.push(format!("The review has {} open blocker{}", live.blockers, if live.blockers == 1 { "" } else { "s" })); }
    } else if bound.is_empty() && step.owner != STARTER {
        against.push("The plan's note is gone".into());
    }
    bound.extend(against.iter().cloned());
    let mut question = if after { format!("Accept {what}? {}", step.done) } else { format!("Approve {what}? {}", step.done) };
    if after && !run.fixed.is_empty() {
        question += " Approving also confirms these are fixed:";
        for f in &run.fixed { question += &format!("\n- {}:{} {}", f.file, f.line, f.what); }
    }
    let others: usize = if after { evidence(run).map(|e| if let Evidence::Review { findings, blockers, .. } = e { findings - blockers } else { 0 }).sum() } else { 0 };
    if others > 0 { question += &format!("\nThe review also left {others} finding{} that do not block.", if others == 1 { "" } else { "s" }); }
    let mut why = if after { proven(run) } else { run.attempt().map(|a| a.line.clone()).unwrap_or_default() };
    let mut options = vec![];
    if against.is_empty() {
        let next = run.steps.get(i + 1).map_or_else(|| run.setup.ends.clone(), |s| format!("Goes on to {}", name(run, &s.id)));
        options.push(option(Pick::Approve, format!("Approve {what}"), next, false));
    } else { why = against.join(". "); }
    if let Some(to) = &step.on_fail {
        let to = name(run, to);
        options.push(option(Pick::SendBack, format!("Send back to {to}"), format!("{to} runs again with your reason"), true));
    }
    options.push(stopping());
    let recommend = if against.is_empty() { Pick::Approve } else { Pick::SendBack };
    let recommend = options.iter().any(|o| o.pick == recommend).then_some(recommend);
    ask(run, AskKind::Approve, format!("{} asks you", step.title), question, recommend, why, bound, options);
}

/// What the evidence shows, in a sentence.
fn proven(run: &Run) -> String {
    let mut said = vec![];
    for e in evidence(run) {
        match e {
            Evidence::Command { name, exit, expected: true, commit, .. } if *exit == Some(0) => said.push(format!("{name} passes at {}", short(commit))),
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

/// A question about the branch or the plan drawn again, when either has changed since. From the carrier while it
/// waits, and before any answer is taken.
pub(super) fn refresh(store: &Store) -> Result<Run, String> {
    let run = store.read()?;
    let Some(ask) = run.ask.as_ref().filter(|a| matches!(a.kind, AskKind::Approve | AskKind::Judge)) else { return Ok(run) };
    let live = look(&run)?;
    store.update(|r| {
        if r.ask.as_ref().is_some_and(|a| a.key == ask.key) && !drift(r, &live) && ask.kind == AskKind::Approve { approve(r, &live); }
        Ok(())
    })
}

/// The person's answer, applied. `ask` was live and offers `pick`.
pub(super) fn answered(run: &mut Run, ask: &Ask, pick: Pick, reason: String) {
    run.answered.push(Answered { key: ask.key.clone(), title: ask.title.clone(), pick, reason: reason.clone(), at: now() });
    run.ask = None;
    run.state = if run.at.is_some() { RunState::Working } else { RunState::Preparing };
    let to = run.index().and_then(|i| run.setup.workflow.steps[i].on_fail.clone());
    match (pick, to) {
        (Pick::Stop, _) => (run.stop, run.state) = (true, RunState::Stopping),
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
        Evidence::Command { argv, commit, exit, expected: true, .. } => Some(format!("- `{}` at {}: {}", mallee_machines::run::shell_join(argv), short(commit), if *exit == Some(0) { "passes" } else { "fails, as it should without the fix" })),
        _ => None,
    }).collect();
    if !checks.is_empty() { out += &format!("\n## Checked on {}\n\n{}\n\nThese ran locally. They are not this pull request's CI.\n", run.setup.host.label, checks.join("\n")); }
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
        if run.at.is_none() { return self.prepare(&run); }
        match run.attempt().filter(|a| a.ended.is_none()).map(|a| a.state) {
            None => self.dispatch(&run, &panes),
            Some(AttemptState::Launching) => self.reconcile(&run, &panes),
            Some(AttemptState::Checking) => self.judge(&run),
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
            if git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"])? != *branch && let Err(e) = git(&wt, &["checkout", "-q", branch]) {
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
        let number = run.steps[i].attempts.len() as u32 + 1;
        let mut next = Attempt { number, sub: None, state: AttemptState::Waiting, line: String::new(), started: now(), ended: None, added: 0, removed: 0, evidence: vec![], from: run.head.clone(), review: None };
        let By::Agent { choice, mode, .. } = &run.setup.steps[i].by else {
            // the person's own step: the next look draws its question
            return self.update(|r| r.steps[i].attempts.push(next)).map(|_| ());
        };
        let choice = choice.clone().ok_or("No agent was chosen for this step")?;
        if step.gate == Some(Gate::Review) {
            // Opened on the exact commits, so a new head gets a review with nothing in it yet.
            let change = match (&run.head, &run.setup.input.change) {
                (Some(head), _) => Open::Range(format!("{}..{head}", run.setup.base.commit)),
                (None, change) => change.clone(),
            };
            match Reviews::at(&wt).open(&change) {
                Ok(state) => next.review = Some(state.slug),
                Err(e) => return self.update(|r| pause(r, &format!("The review could not be opened: {e}"))).map(|_| ()),
            }
        }
        let words = prompt(run, i, next.review.as_deref(), &wt)?;
        (next.state, next.sub) = (AttemptState::Launching, None);
        // The one who made the change is told what came of it. Everyone else is new to it each time.
        let last = run.steps[i].attempts.last().and_then(|a| a.sub.as_ref());
        let live_pane = |s: &Sub| panes.iter().find(|p| Some(&p.id) == s.pane.as_ref() && p.name == s.name && p.alive != Some(false)).cloned();
        if let Some((s, p)) = last.filter(|_| editing).and_then(|s| Some((s.clone(), live_pane(s)?))) {
            next.sub = Some(s);
            self.update(|r| r.steps[i].attempts.push(next))?;
            self.watch = None;
            return match sub::tell(&p, &words) {
                Ok(()) => self.update(|r| if let Some(a) = r.attempt_mut() { a.state = AttemptState::Working }).map(|_| ()),
                Err(e) => self.update(|r| pause(r, &format!("{} could not be told: {e}", p.name))).map(|_| ()),
            };
        }
        // A cut-off attempt's agent never works beside its replacement.
        if let Some(p) = last.and_then(|s| panes.iter().find(|p| p.name == s.name && !p.parent.is_empty())) { mux::close(&p.id); }
        let name = named(run, &step.id, number, &mux::try_all_panes()?);
        next.sub = Some(Sub { name: name.clone(), pane: None, choice: choice.clone() });
        self.update(|r| r.steps[i].attempts.push(next))?;
        let mode = match mode { Mode::Ask => "ask", Mode::Edits => "edits", Mode::Plan => "plan" };
        let Choice { agent, model, effort } = choice;
        let mut args = vec![agent, "--new".into(), "--name".into(), name.clone(), "--mode".into(), mode.into()];
        for (flag, value) in [("--model", model), ("--effort", effort)] { if let Some(v) = value { args.extend([flag.into(), v]); } }
        args.push(words);
        std::env::set_current_dir(&wt).map_err(|e| format!("{wt}: {e}"))?;
        self.watch = None;
        let started = sub::start(&wt, &args, None);
        self.tick(true)?;
        let pane = mux::try_all_panes()?.into_iter().find(|p| p.name == name && !p.parent.is_empty()).map(|p| p.id);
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
        if let Some(p) = panes.iter().find(|p| p.name == s.name && !p.parent.is_empty()) {
            let told = mux::tagged(&p.id, "sent").parse::<i64>().is_ok_and(|at| at >= a.started) || !mux::tagged(&p.id, "pending").is_empty();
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
            self.halt(run)?;
            return self.ask_time();
        }
        let Some(p) = panes.iter().find(|p| Some(&p.id) == s.pane.as_ref() && p.name == s.name) else {
            return self.update(|r| pause(r, &format!("{} was closed before it was done", s.name))).map(|_| ());
        };
        if self.watch.as_ref().is_none_or(|(id, _)| *id != p.id) { (self.watch, self.silent) = (Some((p.id.clone(), sub::Watch::default())), None); }
        let watch = &mut self.watch.as_mut().expect("just set").1;
        let outcome = watch.step(run.worktree.as_deref().unwrap_or(&run.root), p, &s.name);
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
            "done" if told => {
                let report = proof::report(&said);
                // An answer can still be coming in. Give one with no result a while to end.
                if report.said.is_some() || self.silent.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(20) {
                    (self.watch, self.silent) = (None, None);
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
        let mut found: Vec<Evidence> = report.evidence.iter().map(|e| proof::redact(e))
            .filter(|e| Path::new(wt).join(e).is_file()).map(|path| Evidence::File { path }).collect();
        let editing = edits(&run.setup.workflow, &step.owner);
        let from = run.attempt().and_then(|a| a.from.clone());
        let mut stat = (0, 0);
        let wrong = if run.setup.workflow.edits() && live.dirty { Some(format!("{who} left changes that are not committed")) }
            else if editing && live.head == from { Some(format!("{who} made no commit")) }
            else if !editing && live.head != run.head { Some(format!("{who} committed to the branch, which is not its to change")) }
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
                None => pause(r, &format!("{who} stopped without saying whether it is done")),
                Some(Said::Pass) if step.gate.is_some() => if let Some(a) = r.attempt_mut() {
                    a.state = if step.gate == Some(Gate::Person) { AttemptState::Waiting } else { AttemptState::Checking };
                },
                Some(Said::Pass) => pass(r, ""),
                Some(Said::Fail) if step.gate == Some(Gate::Review) => if let Some(a) = r.attempt_mut() { a.state = AttemptState::Checking },
                Some(Said::Fail) if step.gate.is_some() => fail(r, if line.is_empty() { "It did not hold" } else { &line }),
                Some(Said::Unsure) if judged => doubt(r, &line),
                _ => pause(r, if line.is_empty() { "It could not be done" } else { &line }),
            }
        }).map(|_| ())
    }

    fn judge(&mut self, run: &Run) -> Result<(), String> {
        let i = run.index().ok_or("The run is at no step")?;
        match run.setup.workflow.steps[i].gate.clone() {
            Some(Gate::Tests { regression, checks }) => self.tests(run, regression, checks),
            Some(Gate::Review) => self.review(run),
            Some(Gate::Judgment { .. }) => self.update(|r| {
                // a yes with nothing to show for it is not one
                let shown = r.attempt().is_some_and(|a| a.evidence.iter().any(|e| matches!(e, Evidence::File { .. })));
                if shown { pass(r, "") } else { doubt(r, "It says yes, and links nothing that shows it") }
            }).map(|_| ()),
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
            let to: &[&str] = if alone { &["checkout", "-q", "--detach", &commit] } else { &["checkout", "-q", &branch] };
            git(&wt, to)?;
            let job = format!("{}-{}-{}-{}", run.id, attempt_step(run), attempt.number, n + 1);
            let ran = match self.job(&job, &wt, &check.argv, u64::from(check.timeout_s))? {
                Ok(ran) => ran,
                Err(cut) => { git(&wt, &["checkout", "-q", &branch])?; return self.cut(cut); }
            };
            let clean = !mallee_branches::dirty(Path::new(&wt))? && git(&wt, &["rev-parse", "HEAD"])? == commit;
            let mut verdict = if alone { proof::on_base(&name, &ran) } else { proof::on_fix(&name, &ran) };
            if !clean && verdict == Verdict::Pass { verdict = Verdict::Unclear(format!("{name} changed the worktree it ran in")); }
            let one = self.kept(&job, &name, &check.argv, &wt, &commit, &ran, verdict == Verdict::Pass)?;
            if clean { git(&wt, &["checkout", "-q", &branch])?; }
            let held = verdict == Verdict::Pass;
            // In one change: cut off between the two, a failed check would be taken as done.
            self.update(|r| {
                if let Some(a) = r.attempt_mut() { a.evidence.push(one); }
                match verdict { Verdict::Pass => {} Verdict::Fail(why) => fail(r, &why), Verdict::Unclear(why) => pause(r, &why) }
            })?;
            self.cleared(&wt, &job);
            if !held { return Ok(()); }
        }
        self.update(|r| pass(r, "")).map(|_| ())
    }

    /// What this review of these commits holds, not what its reviewer or another says of it.
    fn review(&mut self, run: &Run) -> Result<(), String> {
        let wt = run.worktree.clone().ok_or("The run has no worktree")?;
        let slug = run.attempt().and_then(|a| a.review.clone()).ok_or("The attempt has no review")?;
        let reviews = Reviews::at(&wt).on(&slug);
        let state = reviews.state().map_err(|e| e.to_string())?;
        if let Some(head) = &run.head && state.head != *head { return self.update(|r| pause(r, "The review is of another commit")).map(|_| ()); }
        let stops = if state.path.is_empty() { reviews.propose_path().map_err(|e| e.to_string())? } else { state.path.clone() };
        let (found, count) = (blockers(&state), state.threads.len());
        self.update(|r| {
            r.path = stops.into_iter().map(|s| ReadingStop { file: s.file, line: s.line, why: s.why }).collect();
            if let Some(a) = r.attempt_mut() { a.evidence.push(Evidence::Review { slug, findings: count, blockers: found.len() }); }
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
        let mut job = match find()? { Some(j) => j, None => jobs::launch(wt, name, Some("."), &[], argv)? };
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
        std::fs::write(&log, &output).map_err(|e| format!("{}: {e}", log.display()))?;
        Ok(Evidence::Command {
            name: name.into(), argv: argv.to_vec(), host: crate::places::this_host().into(), folder: wt.into(), commit: commit.into(),
            exit: ran.exit, expected, seconds: ran.seconds, excerpt: proof::excerpt(&output), log: log.to_string_lossy().into_owned(),
        })
    }

    /// Its evidence is saved: the terminal, which still has the output as it was, can go.
    fn cleared(&self, wt: &str, name: &str) {
        if let Ok(all) = jobs::list() && let Some(j) = all.iter().find(|j| j.run.name == name && j.run.wt == wt) { let _ = jobs::close(j); }
    }

    /// Stop the current attempt's sub, and see that it stopped.
    fn halt(&mut self, run: &Run) -> Result<(), String> {
        self.watch = None;
        let Some(s) = run.attempt().filter(|a| a.ended.is_none()).and_then(|a| a.sub.as_ref()) else { return Ok(()) };
        let find = || mux::try_all_panes().map(|all| all.into_iter().find(|p| p.name == s.name && !p.parent.is_empty() && s.pane.as_ref().is_none_or(|id| *id == p.id)));
        let Some(p) = find()? else { return Ok(()) };
        let _ = sub::interrupt(&p);
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(LOOK);
            match find()? { None => return Ok(()), Some(p) if sub::state(&p) != sub::State::Working && sub::state(&p) != sub::State::Waiting => return Ok(()), _ => {} }
        }
        mux::close(&p.id);
        if find()?.is_some() { return Err(format!("{} did not stop", s.name)); }
        Ok(())
    }

    /// The person stopped the run: what runs is halted, the worktree and its commits are kept.
    fn halt_all(&mut self, run: &Run) -> Result<(), String> {
        self.halt(run)?;
        for j in jobs::list()?.into_iter().filter(|j| j.status.live() && j.run.name.starts_with(&format!("{}-", run.id))) { jobs::close(&j)?; }
        if let (Some(branch), Some(wt)) = (&run.setup.branch, &run.worktree) {
            // never left on the base, where a check may have been
            if Path::new(wt).exists() && git(wt, &["rev-parse", "--abbrev-ref", "HEAD"])? == "HEAD" { let _ = git(wt, &["checkout", "-q", branch]); }
        }
        self.store.update(|r| {
            if r.attempt().is_some_and(|a| a.ended.is_none()) { end(r, AttemptState::Stopped, "You stopped it"); }
            (r.ask, r.state) = (None, RunState::Stopped { why: "You stopped it".into() });
            Ok::<_, String>(())
        }).map(|_| ())
    }
}

fn attempt_step(run: &Run) -> &str { run.at.as_deref().unwrap_or_default() }

/// An uncertain judgment, for the person to make from the same evidence.
fn doubt(run: &mut Run, why: &str) {
    let Some(i) = run.index() else { return };
    let step = run.setup.workflow.steps[i].clone();
    let Some(Gate::Judgment { question }) = &step.gate else { return };
    if let Some(a) = run.attempt_mut() { a.state = AttemptState::Waiting; }
    let next = run.steps.get(i + 1).map_or_else(|| run.setup.ends.clone(), |s| format!("Goes on to {}", name(run, &s.id)));
    let mut options = vec![option(Pick::Yes, "Yes", next, true)];
    if let Some(to) = &step.on_fail { let to = name(run, to); options.push(option(Pick::No, "No", format!("{to} runs again with your reason"), true)); }
    options.push(stopping());
    let bound = run.head.iter().map(|h| format!("head {}", short(h))).collect();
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
fn prompt(run: &Run, i: usize, review: Option<&str>, wt: &str) -> Result<String, String> {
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
            let body = notes::Notes::open(&dir)?.version(slug, version)?.map(|v| v.1).unwrap_or_default();
            let _ = writeln!(out, "\n{} v{version}, approved by the person:\n{body}", s.title);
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
        let _ = writeln!(out, "Commit all of your work to {}.", run.setup.branch.as_deref().unwrap_or("this branch"));
    } else { let _ = writeln!(out, "\nDo not change, commit or stage any file in {wt}. Put evidence you make in {}.", evidence_dir(run)?); }
    let _ = write!(out, "Never push, open a pull request or merge.\n\n{}", proof::FORM);
    Ok(out)
}

/// Where agents leave recordings and transcripts: beside the run, not in its worktree.
fn evidence_dir(run: &Run) -> Result<String, String> {
    let dir = Store::at(Path::new(&run.root), &run.id)?.dir.join("evidence");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir.to_string_lossy().into_owned())
}
