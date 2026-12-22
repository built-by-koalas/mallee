//! `mallee factory`: the library's factory calls at the command line.
use clap::{Args, Parser, Subcommand};
use mallee::factory::{self, AskKey, AttemptState, Evidence, Input, Listing, Origin, Pick, Preview, Purpose, Run, RunState};
use mallee_review::Open;
use std::path::Path;

#[derive(Parser)]
#[command(name = "mallee factory", about = "Workflows of agents that end in a local change to review. A run never pushes, opens a pull request or merges")]
struct Cli {
    #[command(subcommand)]
    does: Option<Does>,
}

#[derive(Subcommand)]
enum Does {
    /// This project's workflows
    List { #[arg(long)] json: bool },
    /// What a run would do. Changes nothing, and prints the stamp that starts it
    Preview { #[command(flatten)] what: What, #[arg(long)] json: bool },
    /// Start what a preview showed
    Start {
        #[command(flatten)] what: What,
        /// The stamp the preview printed
        #[arg(long)] confirm: String,
        #[arg(long)] json: bool,
    },
    /// The runs here, or one of them
    Show { run: Option<String>, #[arg(long)] json: bool },
    /// Show a run, and carry it on if its process died
    Open { run: String, #[arg(long)] json: bool },
    /// Answer a run's question, by the key it shows
    Answer {
        key: AskKey,
        /// approve, send_back, yes, no, allow, again or stop
        option: Pick,
        #[arg(long, default_value = "")] reason: String,
        #[arg(long)] json: bool,
    },
    /// Stop a run and keep its work
    Stop { run: String, #[arg(long)] json: bool },
    /// The process that carries a run. Mallee starts it
    #[command(hide = true)]
    Carry { run: String },
}

#[derive(Args)]
struct What {
    workflow: String,
    #[arg(long, default_value = "")]
    goal: String,
    /// The goal already has what the workflow would gather first
    #[arg(long)]
    provided: bool,
    /// The new branch, for a workflow that edits
    #[arg(long)]
    branch: Option<String>,
    /// Review a range of commits (main..HEAD), not the working tree
    #[arg(long, conflicts_with = "pr")]
    range: Option<String>,
    /// Review a pull request
    #[arg(long)]
    pr: Option<u64>,
    /// The agent for roles that name none
    #[arg(long)]
    agent: Option<String>,
    #[arg(long, requires = "agent")]
    model: Option<String>,
    #[arg(long, requires = "agent")]
    effort: Option<String>,
}

impl What {
    fn preview(self, dir: &Path) -> Result<Preview, String> {
        let all = factory::list(dir)?.workflows;
        // A name can be both on the base and changed here: what is on the base can start.
        let w = all.iter().find(|w| w.id == self.workflow && w.origin != Origin::Draft).or_else(|| all.iter().find(|w| w.id == self.workflow))
            .ok_or_else(|| format!("No workflow {}. There are: {}", self.workflow, all.iter().map(|w| w.id.as_str()).collect::<Vec<_>>().join(", ")))?;
        let change = match (self.range, self.pr) { (Some(r), _) => Open::Range(r), (None, Some(n)) => Open::Pr(n), (None, None) => Open::Worktree };
        let choice = self.agent.map(|agent| factory::Choice { agent, model: self.model, effort: self.effort });
        factory::preview(dir, w, &Input { goal: self.goal, provided: self.provided, branch: self.branch, change, choice })
    }
}

fn json(value: &impl serde::Serialize) -> Result<(), String> {
    println!("{}", serde_json::to_string_pretty(value).map_err(|e| e.to_string())?);
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let cli = Cli::parse_from(std::iter::once("mallee factory").chain(args[1..].iter().map(String::as_str)));
    let dir = std::env::current_dir().map_err(|e| e.to_string())?;
    let shown = |run: &Run, as_json: bool| if as_json { json(run) } else { print_run(run); Ok(()) };
    match cli.does.unwrap_or(Does::List { json: false }) {
        Does::List { json: j } => {
            let all = factory::list(&dir)?;
            if j { json(&all) } else { print_list(&all); Ok(()) }
        }
        Does::Preview { what, json: j } => {
            let p = what.preview(&dir)?;
            if j { json(&serde_json::json!({ "stamp": p.stamp(), "preview": p })) } else { print_preview(&p); Ok(()) }
        }
        Does::Start { what, confirm, json } => {
            let p = what.preview(&dir)?;
            if p.stamp() != confirm { return Err("The setup changed since you previewed it. Preview it again. Nothing was started".into()); }
            shown(&factory::start(&dir, &p)?, json)
        }
        Does::Show { run: Some(id), json } => shown(&factory::show(&dir, &id)?, json),
        Does::Show { run: None, json: j } => {
            let all = factory::runs(&dir)?;
            if j { return json(&all); }
            for r in &all { println!("{}  {}  {}  {}", r.id, r.setup.workflow.title, state(r), r.setup.input.goal.lines().next().unwrap_or_default()); }
            Ok(())
        }
        Does::Open { run, json } => shown(&factory::open(&dir, &run)?, json),
        Does::Answer { key, option, reason, json } => shown(&factory::answer(&dir, &key, option, &reason).map_err(|e| e.to_string())?, json),
        Does::Stop { run, json } => shown(&factory::stop(&dir, &run)?, json),
        Does::Carry { run } => factory::carry(&dir, &run),
    }
}

fn print_list(all: &Listing) {
    for w in &all.workflows {
        let from = match w.origin { Origin::BuiltIn => "built in", Origin::Template => "a template to copy", Origin::Reviewed => "reviewed", Origin::Draft => "not reviewed yet" };
        println!("{}  {}  {from}, {} steps", w.id, w.title, w.steps.len());
    }
    for p in &all.problems { println!("{}{}: {}. {}", p.file, p.line.map(|l| format!(":{l}")).unwrap_or_default(), p.what, p.fix); }
}

fn print_preview(p: &Preview) {
    println!("{} on {}, from {} ({})", p.workflow.title, p.host.label, p.base.name, p.base.commit.get(..7).unwrap_or(&p.base.commit));
    if let Some(b) = &p.branch { println!("Makes the branch {b}"); }
    println!("\nSteps");
    for s in &p.steps {
        println!("  {}{}", s.step.title, s.skipped.as_ref().map(|w| format!("  (skipped: {w})")).unwrap_or_default());
        if let (None, factory::By::Agent { asks: Some(asks), .. }) = (&s.skipped, &s.by) { println!("    {asks}"); }
    }
    if !p.commands.is_empty() { println!("\nCommands Mallee runs"); }
    for c in &p.commands {
        let when = match c.purpose { Purpose::Setup => "setup", Purpose::Regression => "regression", Purpose::Check => "check" };
        println!("  {when}: {}", mallee_machines::run::shell_join(&c.argv));
    }
    if !p.leaves.is_empty() { println!("\nLeaves this computer"); }
    for l in &p.leaves { println!("  to {}: {}", l.to, l.what); }
    println!("\nWaits for you");
    for s in &p.stops { println!("  {}: {}", s.step, s.what); }
    println!("\nEnds {}", p.ends);
    if p.gaps.is_empty() { println!("\nStart it with --confirm {}", p.stamp()); return; }
    println!("\nMissing");
    for g in &p.gaps { println!("  {}. {}", g.what, g.why); }
}

fn state(r: &Run) -> String {
    match &r.state {
        RunState::Preparing => "Preparing".into(),
        RunState::Working => "Working".into(),
        RunState::NeedsYou => "Needs you".into(),
        RunState::Unknown { why } => format!("State unknown: {why}"),
        RunState::Stopping => "Stopping".into(),
        RunState::Stopped { why } => format!("Stopped: {why}"),
        RunState::Finished { ends } => ends.clone(),
    }
}

fn print_run(r: &Run) {
    println!("{}  {}  {}", r.id, r.setup.workflow.title, state(r));
    println!("{} of {} active minutes, {} of {} returns", r.active_seconds / 60, r.limit_seconds / 60, r.returns_used, r.returns_allowed);
    if let Some(wt) = &r.worktree { println!("{wt}{}", r.head.as_ref().map(|h| format!(" at {}", h.get(..7).unwrap_or(h))).unwrap_or_default()); }
    for e in &r.prepared { print_evidence(e); }
    for (s, plan) in r.steps.iter().zip(&r.setup.workflow.steps) {
        println!("\n{}{}", plan.title, s.skipped.as_ref().map(|w| format!("  (skipped: {w})")).unwrap_or_default());
        for a in &s.attempts {
            let how = match a.state {
                AttemptState::Launching => "starting", AttemptState::Working => "working", AttemptState::Asking => "asks you", AttemptState::Checking => "checking",
                AttemptState::Waiting => "waits for you", AttemptState::Passed => "passed", AttemptState::Failed => "failed", AttemptState::Inconclusive => "no verdict", AttemptState::Stopped => "stopped",
            };
            println!("  {} {how}{}{}", a.number, a.sub.as_ref().map(|s| format!("  {}", s.name)).unwrap_or_default(), if a.line.is_empty() { String::new() } else { format!("  {}", a.line) });
            for e in &a.evidence { print_evidence(e); }
        }
    }
    if let Some(a) = &r.ask {
        println!("\n{}\n{}\n{}", a.title, a.question, a.why);
        if !a.bound.is_empty() { println!("About {}", a.bound.join(", ")); }
        if let Some(diff) = &a.diff { println!("\n{diff}\n"); }
        for o in &a.options {
            let word = serde_json::to_value(o.pick).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
            println!("  {word}: {}. {}{}{}", o.label, o.consequence, if o.needs_reason { " (needs --reason)" } else { "" }, if Some(o.pick) == a.recommend { " (recommended)" } else { "" });
        }
        println!("mallee factory answer {} <option>", a.key);
    }
    if let Some(d) = &r.pr_draft { println!("\nPull request text, to copy:\n\n{d}"); }
}

fn print_evidence(e: &Evidence) {
    match e {
        Evidence::Command { argv, commit, exit, expected, seconds, .. } => println!("    {} $ {}  at {}, {}, {seconds}s", if *expected { "ok" } else { "no" }, mallee_machines::run::shell_join(argv), commit.get(..7).unwrap_or(commit), exit.map_or("cut off".into(), |c| format!("exit {c}"))),
        Evidence::Note { slug, version } => println!("    note {slug} v{version}"),
        Evidence::Review { slug, commit, findings, blockers, warnings } => println!("    review {slug} at {}: {findings} findings, {blockers} blockers, {warnings} warnings", commit.get(..7).unwrap_or(commit)),
        Evidence::File { path } => println!("    {path}"),
    }
}
