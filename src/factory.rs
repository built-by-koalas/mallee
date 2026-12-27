//! A project's factory: its workflows as ordered steps with an owner, a gate and a way back.
//!
//! Reading and previewing change nothing: no command, agent or machine is started or asked. They do run
//! git and look at files, so an app calls them off its UI thread. Nothing here prints or exits.
use crate::review::Open;
use mallee_branches::Repo;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

mod carry;
pub mod app;
mod file;
mod guard;
mod proof;
mod report;
pub use report::{decisions, report};
mod run;
pub use carry::{carry, shown_line};
pub use file::{Edited, edit, parse, save, to_text};
pub use run::*;

/// Where a project keeps its workflows, from the checkout's root.
pub const FILE: &str = ".mallee/factory.toml";
/// The Bug fix template, as the file to save. Its check commands are left to choose.
pub const BUG_FIX: &str = include_str!("factory/bug_fix.toml");
const REVIEW_TOML: &str = include_str!("factory/review_only.toml");
/// The built-in workflow's id. It works with no project file.
pub const REVIEW_ONLY: &str = "review_only";
/// How a workflow that edits ends. Kept in runs and in what an approval is held to.
const READY: &str = "Ready for PR";
/// The owner that is the person who starts the run.
pub const STARTER: &str = "starter";
/// The defaults, and the most a file may ask for.
pub const MAX: Limits = Limits { active_minutes: 30, automatic_returns: 2 };

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// time agents and checks work, not time spent waiting on a person
    pub active_minutes: u32,
    /// returns to an earlier step before the run asks
    pub automatic_returns: u32,
}

/// Where a workflow comes from. Only `BuiltIn` and `Reviewed` can start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// ships with Mallee
    BuiltIn,
    /// ships with Mallee, to copy into the project's file
    Template,
    /// the project's file at the base commit
    Reviewed,
    /// the checkout's file, with changes the base does not have
    Draft,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    /// `bug_fix`: unique within its origin
    pub id: String,
    /// `Bug fix`
    pub title: String,
    pub origin: Origin,
    /// `local`, or a name each person maps to a machine of theirs
    pub machine: String,
    pub limits: Limits,
    /// None starts at the first step
    pub start: Option<StartRule>,
    pub steps: Vec<Step>,
    pub roles: BTreeMap<String, Role>,
    pub checks: BTreeMap<String, Check>,
}

impl Workflow {
    /// Whether a step of it changes source. Such a run gets a branch and worktree of its own.
    pub fn edits(&self) -> bool {
        self.steps.iter().any(|s| self.roles.get(&s.owner).is_some_and(|r| r.mode == Mode::Edits))
    }
}

/// The one yes or no a start takes: does the goal already say `if_provided`?
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartRule {
    pub if_provided: String,
    /// the step to start at on yes
    pub then: String,
    /// and on no
    pub otherwise: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub title: String,
    /// a role's name, or `STARTER`
    pub owner: String,
    /// the result it must show
    pub done: String,
    pub optional: bool,
    pub gate: Option<Gate>,
    /// the earlier step a failed gate returns to. None pauses the run.
    pub on_fail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Gate {
    /// the starter approves exactly what is shown
    Person,
    /// Mallee runs these checks. The regression must fail on the base with the test alone, then pass on the fix.
    Tests { regression: Option<String>, checks: Vec<String> },
    /// a first pass on this exact change finds no blockers
    Review,
    /// a question answered with evidence. An uncertain answer goes to the person.
    Judgment { question: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub mode: Mode,
    /// None uses the agent chosen at Start
    pub choice: Option<Choice>,
    /// where the role pins the run to, when it does
    pub machine: Option<String>,
}

/// What an agent may do without asking. Nothing here approves a tool for the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode { Ask, Edits, Plan }

impl Mode {
    pub fn name(self) -> &'static str { match self { Mode::Ask => "ask", Mode::Edits => "edits", Mode::Plan => "plan" } }
}

/// An agent, and its model and effort where they are not its own defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// run at the checkout's root. Empty until someone chooses it.
    pub argv: Vec<String>,
    pub timeout_s: u32,
}

/// Something wrong in a factory file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    /// `.mallee/factory.toml` in the checkout, or `origin/main:.mallee/factory.toml`
    pub file: String,
    /// None when the file could not be read
    pub line: Option<usize>,
    /// the step it is about, by the id the file gives it
    pub step: Option<String>,
    pub what: String,
    /// what to change
    pub fix: String,
}

/// The commit a run starts from, and whose factory file it follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Base {
    /// `origin/main`
    pub name: String,
    pub commit: String,
}

/// Every workflow here, Review only first. A file with problems lists none of its workflows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub base: Base,
    pub workflows: Vec<Workflow>,
    pub problems: Vec<Problem>,
}

/// What the person gives a run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    pub goal: String,
    /// the answer to `StartRule::if_provided`
    pub provided: bool,
    /// the new branch, for a workflow that edits or runs checks
    pub branch: Option<String>,
    /// what to review, for one that does not
    pub change: Open,
    /// for roles that name no agent
    pub choice: Option<Choice>,
}

/// What Start would do. Two previews are equal when nothing they rest on has changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub workflow: Workflow,
    pub input: Input,
    pub base: Base,
    pub host: Host,
    /// the branch to be made, with the project's prefix
    pub branch: Option<String>,
    pub steps: Vec<Planned>,
    /// every command Mallee itself runs, in order
    pub commands: Vec<Command>,
    /// what goes beyond this computer. A run never pushes to a forge or posts to the relay.
    pub leaves: Vec<Leaves>,
    /// where it waits for the person
    pub stops: Vec<Stop>,
    /// `Ready for PR` or `Reviewed`
    pub ends: String,
    /// what is missing. Start needs this empty.
    pub gaps: Vec<Gap>,
}

/// The one machine a run works on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    pub name: String,
    /// `this computer` (`this Mac` in a run from before 0.4.2), or its name: `carry::place` shows it
    pub label: String,
    /// None for this computer, and for a name not mapped yet (which is a gap)
    pub ssh: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Planned {
    pub step: Step,
    pub by: By,
    /// why it will not run
    pub skipped: Option<String>,
}

/// Who does a step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum By {
    Person,
    Agent {
        role: String,
        /// None until an agent is chosen (a gap)
        choice: Option<Choice>,
        /// the mode it is started in: `Ask` for a role that edits when its agent has no edits mode
        mode: Mode,
        /// may change source
        edits: bool,
        /// what it asks the person as it works, to show with the step. None until an agent is chosen
        asks: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    /// None for the worktree's setup
    pub step: Option<String>,
    pub purpose: Purpose,
    /// its name under [checks]
    pub check: Option<String>,
    pub argv: Vec<String>,
    pub timeout_s: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// readies the new worktree. No agent starts unless it succeeds.
    Setup,
    /// must fail on the base with the test alone, then pass on the fix
    Regression,
    /// must pass
    Check,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaves {
    pub by: Way,
    /// the agent, machine or service it goes to
    pub to: String,
    pub what: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way { ModelProvider, Ssh, GitHub }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    pub step: String,
    /// false when it only waits on an uncertain answer
    pub always: bool,
    pub what: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gap {
    /// the step to show it on. None is about the whole run.
    pub step: Option<String>,
    /// `Choose a test command`
    pub what: String,
    pub why: String,
}

/// `bug_fix` as `Bug fix`.
fn title(id: &str) -> String {
    let words = id.replace(['_', '-'], " ");
    words.get(..1).map_or(String::new(), |first| first.to_uppercase() + &words[1..])
}

fn git(dir: &Path, args: &[&str]) -> String {
    crate::remote::output(&dir.to_string_lossy(), "git", args)
}

fn base(repo: &Repo) -> Result<Base, String> {
    let name = Some(repo.base()).filter(|b| !b.is_empty()).unwrap_or_else(|| "HEAD".into());
    let commit = git(&repo.root, &["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")]).trim().to_owned();
    if commit.is_empty() { return Err(format!("No commit at {name} to start from. Commit something, or fetch it")); }
    Ok(Base { name, commit })
}

/// The factory file at a commit. None when it has none.
fn file_at(root: &Path, commit: &str) -> Option<String> {
    Some(git(root, &["show", &format!("{commit}:{FILE}")])).filter(|t| !t.is_empty())
}

/// The workflows of the repository `dir` is in: what ships, the base's file, and this checkout's edits to it.
pub fn list(dir: &Path) -> Result<Listing, String> {
    let repo = Repo::open(dir)?;
    let base = base(&repo)?;
    let root = repo.here(dir)?.path;
    let (mut workflows, mut problems) = (file::shipped(REVIEW_TOML, Origin::BuiltIn), vec![]);
    let mut take = |read: Result<Vec<Workflow>, Vec<Problem>>| match read {
        Ok(mut found) => workflows.append(&mut found),
        Err(mut found) => problems.append(&mut found),
    };
    let reviewed = file_at(&root, &base.commit);
    if let Some(text) = &reviewed { take(parse(text, &format!("{}:{FILE}", base.name), Origin::Reviewed)); }
    match std::fs::read_to_string(root.join(FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => take(Err(vec![Problem { file: FILE.into(), line: None, step: None, what: e.to_string(), fix: "Make it a readable text file".into() }])),
        Ok(text) if reviewed.as_ref() == Some(&text) => {}
        Ok(text) => {
            // A checkout that is only behind the base has the file as it was, not a draft.
            let fork = git(&root, &["merge-base", "HEAD", &base.commit]);
            if reviewed.is_none() || file_at(&root, fork.trim()).as_ref() != Some(&text) { take(parse(&text, FILE, Origin::Draft)); }
        }
    }
    if !workflows.iter().any(|w| w.id == "bug_fix") { workflows.extend(file::shipped(BUG_FIX, Origin::Template)); }
    Ok(Listing { base, workflows, problems })
}

/// What starting `workflow` in the repository `dir` is in would do. It runs none of the workflow's commands,
/// writes nothing and contacts no other machine.
pub fn preview(dir: &Path, workflow: &Workflow, input: &Input) -> Result<Preview, String> {
    let repo = Repo::open(dir)?;
    let base = base(&repo)?;
    let root = repo.here(dir)?.path;
    let edits = workflow.edits();
    let mut gaps = vec![];
    let mut gap = |step: Option<&str>, what: String, why: String| {
        let one = Gap { step: step.map(str::to_owned), what, why };
        if !gaps.contains(&one) { gaps.push(one); }
    };
    match workflow.origin {
        Origin::BuiltIn | Origin::Reviewed => {}
        Origin::Template => gap(None, format!("Save this as {FILE}"), format!("A project's workflow starts once its file is on {}", base.name)),
        Origin::Draft => gap(None, format!("Land {FILE} on {}", base.name), "This checkout's file has changes that are not reviewed yet".into()),
    }

    let local = workflow.machine == mallee_machines::machines::LOCAL;
    let mut host = Host { name: workflow.machine.clone(), label: workflow.machine.clone(), ssh: None };
    if local {
        host.label = crate::places::this_host().into();
    } else {
        match crate::remote::machine::target(&workflow.machine) {
            Ok(m) => {
                host.ssh = Some(m.ssh);
                gap(None, format!("Choose {}", crate::places::this_host()), "Runs on another machine are not built yet".into());
            }
            Err(why) => gap(None, format!("Connect a machine named {}", workflow.machine), why),
        }
    }

    let mut branch = None;
    let tests = workflow.steps.iter().any(|step| matches!(step.gate, Some(Gate::Tests { .. })));
    if tests && !edits && workflow.steps.iter().any(|step| step.gate == Some(Gate::Review)) {
        gap(None, "Separate review and test runs".into(), "Tests use a clean copy of the base, which excludes the change under review".into());
    }
    if edits || tests {
        if edits && input.goal.trim().is_empty() { gap(None, "Say what to do".into(), "Every step works from this goal".into()); }
        match input.branch.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
            None => gap(None, "Name a branch".into(), "The run works on a new branch in a worktree of its own".into()),
            Some(name) => {
                let names = crate::branch::Names::load(&repo)?;
                let full = names.worktree(name);
                if git(&root, &["check-ref-format", "--branch", &full]).trim() != full {
                    gap(None, "Choose another branch name".into(), format!("Git does not take {full:?}"));
                } else if names.exists(&full) {
                    gap(None, "Choose another branch name".into(), format!("{full} already exists"));
                }
                branch = Some(full);
            }
        }
    } else if workflow.steps.iter().any(|s| s.gate == Some(Gate::Review)) {
        match reviewable(&root, &input.change) {
            Ok(true) => {}
            Ok(false) => gap(None, "Choose a change to review".into(), "There is nothing changed here".into()),
            Err(why) => gap(None, "Choose a change to review".into(), why),
        }
    }

    let first = workflow.start.as_ref().map(|s| if input.provided { &s.then } else { &s.otherwise });
    let first = first.and_then(|id| workflow.steps.iter().position(|s| s.id == *id)).unwrap_or(0);
    let mut installed: BTreeMap<String, bool> = BTreeMap::new();
    let mut providers: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (mut steps, mut stops) = (vec![], vec![]);
    let mut commands = if branch.is_some() && local && !repo.config.setup.is_empty() {
        vec![Command { step: None, purpose: Purpose::Setup, check: None, argv: repo.config.setup.clone(), timeout_s: None }]
    } else { vec![] };
    for (i, step) in workflow.steps.iter().enumerate() {
        let id = Some(step.id.as_str());
        let by = match workflow.roles.get(&step.owner) {
            None => By::Person,
            Some(role) => {
                let choice = role.choice.clone().or_else(|| input.choice.clone());
                let mut mode = role.mode;
                match &choice {
                    _ if i < first => {}
                    None => gap(id, format!("Choose an agent for {}", step.owner), "Its role names none".into()),
                    Some(c) if !crate::mux::AGENTS.contains(&c.agent.as_str()) => gap(id, format!("Choose an agent for {}", step.owner), format!("Mallee has no agent {}", c.agent)),
                    Some(c) => {
                        providers.entry(c.agent.clone()).or_default().push(step.title.clone());
                        if local {
                            let there = match installed.get(&c.agent) {
                                Some(there) => *there,
                                None => crate::agents::found(&c.agent)?,
                            };
                            installed.insert(c.agent.clone(), there);
                            if !there { gap(id, format!("Install {}, or choose another agent", c.agent), format!("It is not on {}", host.label)); }
                        }
                        let modes = crate::commands::modes(&c.agent);
                        // The others plan by their own ways, which can let commands go ahead unasked.
                        if mode == Mode::Plan && c.agent != "claude" {
                            gap(id, format!("Choose another agent for {}", step.owner), format!("A run starts only claude in plan mode, not {}", c.agent));
                        }
                        if mode == Mode::Edits && !modes.contains(&"edits") { mode = Mode::Ask; }
                    }
                }
                let asks = choice.as_ref().map(|c| crate::commands::asks(&c.agent, mode.name()));
                By::Agent { role: step.owner.clone(), choice, mode, edits: role.mode == Mode::Edits, asks }
            }
        };
        let skipped = (i < first).then(|| match &workflow.start {
            Some(s) if input.provided => format!("{} is in your message", s.if_provided),
            _ => "The workflow starts later".into(),
        });
        if skipped.is_none() {
            match &step.gate {
                None | Some(Gate::Review) => {}
                Some(Gate::Person) => stops.push(Stop { step: step.id.clone(), always: true, what: step.done.clone() }),
                Some(Gate::Judgment { question }) => stops.push(Stop { step: step.id.clone(), always: false, what: question.clone() }),
                Some(Gate::Tests { regression, checks }) => {
                    let named = regression.iter().map(|c| (Purpose::Regression, c)).chain(checks.iter().map(|c| (Purpose::Check, c)));
                    for (purpose, name) in named {
                        let Some(check) = workflow.checks.get(name) else { return Err(format!("{} names no check {name}", step.title)) };
                        match check.argv.first() {
                            None => gap(id, "Choose a test command".into(), format!("{name} has no command")),
                            // A path in the checkout. One on PATH may come from setup, so only the run can tell.
                            Some(program) if program.contains('/') && !Path::new(program).is_absolute() => {
                                let kept = git(&root, &["ls-tree", "--name-only", &base.commit, "--", program.trim_start_matches("./")]);
                                if kept.is_empty() && !root.join(program).exists() {
                                    gap(id, "Choose a test command".into(), format!("{program} is not in this project"));
                                }
                            }
                            Some(_) => {}
                        }
                        commands.push(Command { step: Some(step.id.clone()), purpose, check: Some(name.clone()), argv: check.argv.clone(), timeout_s: Some(check.timeout_s) });
                    }
                }
            }
        }
        steps.push(Planned { step: step.clone(), by, skipped });
    }

    let mut leaves: Vec<Leaves> = providers.into_iter()
        .map(|(to, steps)| Leaves { by: Way::ModelProvider, to, what: format!("Prompts, what the agent reads and its replies, for {}", steps.join(", ")) }).collect();
    if !local {
        leaves.push(Leaves { by: Way::Ssh, to: workflow.machine.clone(), what: "This project's commits. The worktree, its setup, the agents and the checks run there".into() });
    }
    if let (false, Open::Pr(n)) = (edits, &input.change) {
        leaves.push(Leaves { by: Way::GitHub, to: "GitHub".into(), what: format!("Reads pull request #{n} through gh") });
    }
    let ends = if edits { READY } else { "Reviewed" }.into();
    Ok(Preview { workflow: workflow.clone(), input: input.clone(), base, host, branch, steps, commands, leaves, stops, ends, gaps })
}

/// Whether a change has anything in it to review. A pull request is not asked for: that would go to GitHub.
fn reviewable(root: &Path, change: &Open) -> Result<bool, String> {
    let range = match change {
        Open::Pr(_) => return Ok(true),
        Open::Range(r) => Some(r.clone()),
        Open::Worktree => crate::review::engine::Repo::open(root).map_err(|e| e.to_string())?.default_revset(),
    };
    match range {
        Some(r) if r.starts_with('-') => Err(format!("{r:?} is not a range")),
        Some(r) => mallee_branches::diffed_files(root, &if r.contains("..") { r } else { format!("{r}..HEAD") }).map(|f| !f.is_empty()),
        None => mallee_branches::dirty(root),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Project(tempfile::TempDir);

    impl Project {
        /// A repository on main, with one commit.
        fn new() -> Self {
            let p = Project(tempfile::tempdir().unwrap());
            fs::create_dir(p.dir()).unwrap();
            p.git(&["init", "-q", "-b", "main"]);
            p.write("a.txt", "one\n");
            p.commit();
            p
        }
        fn dir(&self) -> std::path::PathBuf { self.0.path().join("shop") }
        fn git(&self, args: &[&str]) {
            let out = std::process::Command::new("git").current_dir(self.dir()).args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "maintenance.auto=false"]).args(args).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        }
        fn write(&self, file: &str, text: &str) {
            let file = self.dir().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        fn commit(&self) {
            self.git(&["add", "-A"]);
            self.git(&["commit", "-qm", "change"]);
        }
        fn origins(&self) -> Vec<(String, Origin)> {
            list(&self.dir()).unwrap().workflows.into_iter().map(|w| (w.id, w.origin)).collect()
        }
        /// Every file, the git folder's too, with its contents.
        fn everything(&self) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
            let (mut out, mut left) = (BTreeMap::new(), vec![self.0.path().to_path_buf()]);
            while let Some(dir) = left.pop() {
                for e in fs::read_dir(dir).unwrap() {
                    let path = e.unwrap().path();
                    if path.is_dir() { left.push(path) } else { let bytes = fs::read(&path).unwrap(); out.insert(path, bytes); }
                }
            }
            out
        }
    }

    fn filled() -> String {
        BUG_FIX.replace("regression = { argv = []", "regression = { argv = [\"./check\", \"regression\"]").replace("suite = { argv = []", "suite = { argv = [\"cargo\", \"test\"]")
    }

    fn whats(p: &Preview) -> Vec<&str> { p.gaps.iter().map(|g| g.what.as_str()).collect() }

    #[test]
    fn a_draft_is_listed_apart_from_what_was_reviewed() {
        let p = Project::new();
        let bug = |o| ("bug_fix".to_string(), o);
        let review = (REVIEW_ONLY.to_string(), Origin::BuiltIn);
        assert_eq!(p.origins(), [review.clone(), bug(Origin::Template)]);
        p.write(FILE, &filled());
        assert_eq!(p.origins(), [review.clone(), bug(Origin::Draft)]);
        p.commit();
        assert_eq!(p.origins(), [review.clone(), bug(Origin::Reviewed)]);
        // a branch left behind has the older file, not a draft; its own edit is one
        p.git(&["branch", "old"]);
        p.write(FILE, &filled().replace("active_minutes = 30", "active_minutes = 20"));
        p.commit();
        p.git(&["checkout", "-q", "old"]);
        assert_eq!(p.origins(), [review.clone(), bug(Origin::Reviewed)]);
        p.write(FILE, "schema = 1\nnope = 2\n");
        let l = list(&p.dir()).unwrap();
        assert_eq!(l.workflows.iter().find(|w| w.id == "bug_fix").unwrap().limits.active_minutes, 20);
        assert_eq!((l.problems.len(), l.problems[0].file.as_str(), l.problems[0].line), (1, FILE, Some(2)));
        assert!(list(p.0.path()).is_err(), "outside a repository");
    }

    #[test]
    fn checks_without_an_editor_still_need_an_isolated_branch() {
        let p = Project::new();
        let workflow = parse(r#"schema = 1
[roles]
tester = { mode = "ask" }
[checks]
suite = { argv = ["python3","-m","unittest","discover"], timeout_s = 30 }
[[workflows.check.steps]]
id = "verify"
owner = "tester"
done = "Return CHECKED as the summary. No tools or edits."
gate = { kind = "tests", checks = ["suite"] }"#, FILE, Origin::Reviewed).unwrap().remove(0);
        let mut input = Input::default();
        assert!(whats(&preview(&p.dir(), &workflow, &input).unwrap()).contains(&"Name a branch"));
        input.branch = Some("verify".into());
        let seen = preview(&p.dir(), &workflow, &input).unwrap();
        assert!(seen.branch.is_some());
        assert_eq!(seen.ends, "Reviewed");
    }

    #[test]
    fn a_preview_says_what_is_missing_and_changes_nothing() {
        let p = Project::new();
        let ran = p.0.path().join("ran");
        p.write("check", &format!("#!/bin/sh\ntouch {}\n", ran.display()));
        p.write(".mallee.toml", &format!("setup = [\"touch\", {:?}]\n", ran.to_str().unwrap()));
        p.commit();
        let before = p.everything();
        let l = list(&p.dir()).unwrap();
        let template = &l.workflows[1];
        let empty = preview(&p.dir(), template, &Input::default()).unwrap();
        for what in ["Save this as .mallee/factory.toml", "Say what to do", "Name a branch", "Choose an agent for builder", "Choose a test command"] {
            assert!(whats(&empty).contains(&what), "{what}: {:?}", empty.gaps);
        }
        assert!(empty.gaps.iter().any(|g| g.step.as_deref() == Some("test") && g.what == "Choose a test command"));

        let choice = Some(Choice { agent: "codex".into(), model: None, effort: None });
        let input = Input { goal: "Keep my draft".into(), provided: true, branch: Some("fix/draft".into()), choice, ..Input::default() };
        let reviewed = parse(&filled(), FILE, Origin::Reviewed).unwrap().remove(0);
        let full = preview(&p.dir(), &reviewed, &input).unwrap();
        assert!(full.gaps.iter().all(|g| g.what.starts_with("Install codex")), "{:?}", full.gaps);
        assert_eq!((full.branch.as_deref(), full.ends.as_str(), full.host.ssh.as_deref()), (Some("fix/draft"), "Ready for PR", None));
        assert!(full.steps[0].skipped.is_some() && full.steps[1].skipped.is_none());
        // codex has no edits mode: it is started asking, still the one role that edits
        assert!(matches!(&full.steps[3].by, By::Agent { mode: Mode::Ask, edits: true, asks: Some(a), .. } if a.contains("asks you before edits")));
        assert_eq!(full.commands.iter().map(|c| c.purpose).collect::<Vec<_>>(), [Purpose::Setup, Purpose::Regression, Purpose::Check]);
        assert_eq!(full.stops.iter().map(|s| (s.step.as_str(), s.always)).collect::<Vec<_>>(), [("plan", true), ("try", false), ("accept", true)]);
        assert!(full.leaves.len() == 1 && full.leaves[0].by == Way::ModelProvider);
        assert_eq!(preview(&p.dir(), &reviewed, &input).unwrap(), full);
        let mut planned = reviewed.clone();
        planned.roles.get_mut("planner").unwrap().mode = Mode::Plan;
        assert!(preview(&p.dir(), &planned, &input).unwrap().gaps.iter().any(|g| g.why.contains("only claude in plan mode")), "codex plans, but not under a run");

        for (branch, why) in [("main", "already exists"), ("a..b", "Git does not take"), ("-x", "Git does not take"), ("@{-1}", "Git does not take")] {
            let g = preview(&p.dir(), &reviewed, &Input { branch: Some(branch.into()), ..input.clone() }).unwrap().gaps;
            assert!(g.iter().any(|g| g.what == "Choose another branch name" && g.why.contains(why)), "{branch}: {g:?}");
        }
        assert!(!ran.exists());
        let after = p.everything();
        assert!(before.keys().eq(after.keys()), "files came or went");
        assert_eq!(before.iter().filter(|(k, v)| after[*k] != **v).map(|(k, _)| k).collect::<Vec<_>>(), Vec::<&std::path::PathBuf>::new());
    }

    #[test]
    fn a_run_stays_on_one_mapped_machine() {
        let p = Project::new();
        let text = filled().replace("machine = \"local\"", "machine = \"factory-test-nowhere\"");
        let w = parse(&text, FILE, Origin::Reviewed).unwrap().remove(0);
        let away = preview(&p.dir(), &w, &Input::default()).unwrap();
        assert!(whats(&away).contains(&"Connect a machine named factory-test-nowhere"));
        assert!(away.leaves.iter().any(|l| l.by == Way::Ssh));
    }

    #[test]
    fn review_only_needs_a_change_and_no_file() {
        let p = Project::new();
        let review = list(&p.dir()).unwrap().workflows.remove(0);
        let see = |change| preview(&p.dir(), &review, &Input { change, choice: Some(Choice { agent: "claude".into(), model: None, effort: None }), ..Input::default() }).unwrap();
        let asks = |p: &Preview| whats(p).contains(&"Choose a change to review");
        assert!(asks(&see(Open::Worktree)));
        p.write("new.txt", "two\n");
        let ready = see(Open::Worktree);
        assert!(!asks(&ready) && ready.commands.is_empty() && ready.branch.is_none() && ready.stops.is_empty());
        assert_eq!(ready.ends, "Reviewed");
        p.commit();
        assert!(!asks(&see(Open::Range("HEAD~1..HEAD".into()))) && !asks(&see(Open::Range("HEAD~1".into()))));
        assert!(asks(&see(Open::Range("HEAD..HEAD".into()))) && asks(&see(Open::Range("gone..HEAD".into()))) && asks(&see(Open::Range("--output=x".into()))));
        assert!(see(Open::Pr(12)).leaves.iter().any(|l| l.by == Way::GitHub && l.what.contains("#12")));
    }

    #[test]
    fn a_save_never_overwrites_a_file_changed_since_it_was_read() {
        let p = Project::new();
        let read = || fs::read_to_string(p.dir().join(FILE)).unwrap();
        save(&p.dir(), BUG_FIX, None).unwrap();
        assert!(save(&p.dir(), "x", None).unwrap_err().contains("changed since"));
        save(&p.dir(), &filled(), Some(BUG_FIX)).unwrap();
        assert!(save(&p.dir(), "x", Some(BUG_FIX)).is_err());
        assert_eq!(read(), filled());
        fs::remove_file(p.dir().join(FILE)).unwrap();
        assert!(save(&p.dir(), "x", Some(BUG_FIX)).is_err() && !p.dir().join(FILE).exists());
    }
}
