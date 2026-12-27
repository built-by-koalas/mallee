//! Project a saved run or a read-only start card into the same dependency rows.
mod suggest;
pub use suggest::Suggestion;
use super::{Backend, State, ThreadKey, side, stamp};
use crate::{
    apps,
    factory::{
        self, AttemptState, Run, RunState,
        app::{Action, Factory, Task},
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum GraphOf {
    Run(String),
    Draft {
        app: String,
        factory: Option<String>,
    },
    Before {
        app: String,
        project: String,
        words: String,
        factory: Option<String>,
        record: Option<String>,
        branch: Option<String>,
        choice: Option<factory::Choice>,
    },
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Graph {
    pub id: String,
    pub app: String,
    pub title: String,
    pub icon: String,
    pub revision: String,
    pub state: State,
    pub done: u16,
    pub total: u16,
    pub rows: Vec<Vec<StepView>>,
    pub back: Vec<Back>,
    pub waits: Option<Question>,
    pub answers: Vec<factory::Answered>,
    pub ends: Option<String>,
    pub about: Vec<(String, String)>,
    pub gaps: Vec<String>,
    pub record: Option<String>,
    pub factory: String,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct StepView {
    pub id: String,
    pub name: String,
    pub kind: StepKind,
    pub by: String,
    pub line: String,
    pub state: State,
    pub attempts: Vec<AttemptView>,
    pub can: Vec<Can>,
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Agent,
    Question,
    Command,
    Transform,
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Can {
    Message,
    Stop,
    GoOn,
    StartOver,
    Terminal,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct AttemptView {
    pub number: u32,
    pub state: State,
    pub line: String,
    pub started: i64,
    pub ended: Option<i64>,
    pub added: u32,
    pub removed: u32,
    pub thread: Option<ThreadKey>,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Back {
    pub from: String,
    pub to: String,
    pub why: String,
    pub taken: bool,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Question {
    pub key: String,
    pub step: String,
    pub words: String,
    pub choices: Vec<Choice>,
    pub about: Vec<String>,
    pub seen: String,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub note: String,
    pub needs_words: bool,
}

fn question(a: &factory::Ask) -> Question {
    let mut about = a.bound.clone();
    about.extend(a.pieces.iter().map(|piece| piece.text.clone()));
    about.extend(a.diff.iter().cloned());
    Question {
        key: a.key.to_string(),
        step: a.key.step.clone(),
        words: a.question.clone(),
        about,
        seen: a.key.inputs.clone(),
        choices: a
            .options
            .iter()
            .map(|o| Choice {
                id: match o.pick {
                    factory::Pick::Approve => "approve",
                    factory::Pick::SendBack => "send_back",
                    factory::Pick::Yes => "yes",
                    factory::Pick::No => "no",
                    factory::Pick::Allow => "allow",
                    factory::Pick::Again => "again",
                    factory::Pick::Stop => "stop",
                }
                .into(),
                name: o.label.clone(),
                note: o.consequence.clone(),
                needs_words: o.needs_reason,
            })
            .collect(),
    }
}

pub(super) fn attempt(a: &factory::Attempt, r: &Run, kind: StepKind) -> AttemptView {
    let state = match a.state {
        AttemptState::Waiting if kind == StepKind::Question => State::Asks,
        AttemptState::Asking => State::Asks,
        AttemptState::Passed => State::Done,
        AttemptState::Failed | AttemptState::Inconclusive => State::Failed,
        AttemptState::Stopped => State::Stopped,
        _ => State::Working,
    };
    let thread = a.sub.as_ref().and_then(|s| {
        Some(ThreadKey {
            agent: s.choice.agent.clone(),
            id: s.conversation.clone()?,
            cwd: r.worktree.as_ref().unwrap_or(&r.root).clone(),
        })
    });
    AttemptView {
        number: a.number,
        state,
        line: a.line.lines().next().unwrap_or_default().into(),
        started: a.started,
        ended: a.ended,
        added: a.added.try_into().unwrap_or(u32::MAX),
        removed: a.removed.try_into().unwrap_or(u32::MAX),
        thread,
    }
}
fn actor(step: &factory::Step, task: Option<&Task>, setup: Option<&factory::Preview>) -> (StepKind, String) {
    if step.owner == factory::STARTER {
        return (StepKind::Question, "You".into());
    }
    if let Some(t) = task {
        if t.action == Action::Command { return (StepKind::Command, "$".into()); }
        let kind = if t.action.assignable() { StepKind::Agent } else { StepKind::Transform };
        return (kind, t.action.provider().unwrap_or(&t.owner).into());
    }
    let agent = setup.and_then(|p| p.steps.iter().find(|s| s.step.id == step.id)).and_then(|p| match &p.by {
        factory::By::Agent { choice: Some(c), .. } => Some(c.agent.clone()),
        _ => None,
    });
    if let Some(agent) = agent {
        return (StepKind::Agent, agent);
    }
    if matches!(step.gate, Some(factory::Gate::Tests { .. })) {
        return (StepKind::Command, "$".into());
    }
    (StepKind::Agent, step.owner.clone())
}
fn available(task: Option<&Task>, run: Option<&Run>, step: &factory::RunStep) -> Vec<Can> {
    let mut can = vec![];
    let Some(a) = step.attempts.last() else { return can };
    let Some(_) = run.filter(|r| r.state == RunState::Working) else { return can };
    if a.sub.as_ref().is_some_and(|s| s.pane.is_some()) && a.ended.is_none() {
        can.push(Can::Terminal)
    }
    let Some(t) = task else { return can };
    let provider = t.action.provider().is_some() && a.ended.is_none();
    if provider || (t.action == Action::Worker && t.route.is_some()) {
        match a.state {
            AttemptState::Waiting if a.ended.is_none() => can.push(Can::Stop),
            AttemptState::Stopped if a.ended.is_none() => {
                can.push(Can::GoOn);
                if !provider {
                    can.push(Can::StartOver)
                }
            }
            AttemptState::Passed if t.action == Action::Worker && step.passed => can.push(Can::StartOver),
            _ => {}
        }
        if provider && a.ended.is_none() {
            can.extend([Can::Message, Can::StartOver])
        }
    }
    can
}

impl Graph {
    fn draw(
        workflow: &factory::Workflow,
        flow: Option<&Factory>,
        setup: Option<&factory::Preview>,
        run: Option<&Run>,
    ) -> Result<Self, String> {
        let total = workflow.steps.len().try_into().map_err(|_| "Too many steps")?;
        let mut levels = BTreeMap::new();
        let mut rows: Vec<Vec<StepView>> = vec![];
        let mut back = vec![];
        let mut done = 0;
        for (i, s) in workflow.steps.iter().enumerate() {
            let task = flow.and_then(|f| f.steps.iter().find(|t| t.id == s.id));
            let depth = match task.and_then(|t| t.route.as_ref()) {
                Some(route) => route.after.iter().try_fold(0usize, |depth, id| -> Result<usize, String> {
                    let parent = levels.get(id.as_str()).ok_or_else(|| format!("Unknown dependency {id}"))?;
                    Ok(depth.max(*parent + 1))
                })?,
                None => i,
            };
            if levels.insert(s.id.as_str(), depth).is_some() {
                return Err("Duplicate step".into());
            }
            rows.resize_with(rows.len().max(depth + 1), Vec::new);
            let (kind, by) = actor(s, task, setup);
            let mut view = StepView {
                id: s.id.clone(),
                name: s.title.clone(),
                kind,
                by,
                line: s.done.lines().next().unwrap_or_default().into(),
                state: State::Idle,
                attempts: vec![],
                can: vec![],
            };
            if let Some(r) = run
                && let Some(step) = r.steps.iter().find(|x| x.id == s.id)
            {
                view.attempts = step.attempts.iter().map(|a| attempt(a, r, kind)).collect();
                if let Some(last) = view.attempts.last() {
                    view.state = last.state;
                    if !last.line.is_empty() {
                        view.line = last.line.clone()
                    }
                }
                if step.passed || step.skipped.is_some() {
                    done += 1;
                    view.state = State::Done;
                    if let Some(reason) = &step.skipped {
                        view.line = reason.clone()
                    }
                } else if r.ask.as_ref().is_some_and(|a| a.key.step == s.id) {
                    view.state = State::Asks
                } else if view.state == State::Done {
                    view.state = State::Idle
                }
                if view.state == State::Working && task.is_some_and(|t| t.action == Action::Worker && t.route.is_none())
                    && step.attempts.last().is_some_and(|a| a.state == AttemptState::Waiting && a.ended.is_none())
                {
                    view.line = "Waiting for an external worker to submit a result".into();
                }
                view.can = available(task, run, step);
            }
            if let Some(to) = &s.on_fail {
                let taken = run.is_some_and(|r| {
                    r.answered.iter().any(|a| a.key.step == s.id && a.pick == factory::Pick::SendBack)
                        || r.steps.iter().find(|step| step.id == *to).is_some_and(|target| {
                            target.attempts.iter().skip(1).any(|next| {
                                view.attempts
                                    .iter()
                                    .any(|prev| prev.state == State::Failed && prev.ended.is_some_and(|end| end <= next.started))
                            })
                        })
                });
                back.push(Back {
                    from: s.id.clone(),
                    to: to.clone(),
                    why: if kind == StepKind::Question { "Send back" } else { "If it fails" }.into(),
                    taken,
                });
            }
            rows[depth].push(view);
        }
        let state = match run.map(|r| &r.state) {
            None => State::Idle,
            Some(RunState::Finished { .. }) => State::Done,
            Some(RunState::Stopped { .. }) => State::Stopped,
            Some(RunState::NeedsYou) => State::Asks,
            Some(RunState::Unknown { .. }) => State::Failed,
            _ => State::Working,
        };
        let ends = run.and_then(|r| match &r.state {
            RunState::Finished { ends } => Some(format!("Finished. {}. Nothing was pushed.", ends.trim_end_matches('.'))),
            RunState::Stopped { why } => Some(format!("Stopped. Its work is kept. {why}")),
            _ => None,
        });
        let agents = rows
            .iter()
            .flatten()
            .filter(|s| s.kind == StepKind::Agent)
            .map(|s| format!("{} · {}", s.by, s.name))
            .collect::<Vec<_>>();
        let asks = rows.iter().flatten().filter(|s| s.kind == StepKind::Question).map(|s| s.name.as_str()).collect::<Vec<_>>();
        let mut commands = setup.iter().flat_map(|p| &p.commands).map(|c| c.argv.join(" ")).collect::<Vec<_>>();
        commands.extend(flow.iter().flat_map(|f| &f.steps).filter(|s|s.action==Action::Command).map(|s|s.text.clone()));
        let place = if let Some(p) = setup.filter(|p| p.branch.is_some()) {
            format!("In a new worktree from {}", p.base.name)
        } else {
            "In this project".into()
        };
        let about = vec![
            ("Where".into(), place),
            ("Agents".into(), agents.join(", ")),
            ("Runs".into(), commands.join(", ")),
            ("Asks you".into(), asks.join(", ")),
        ];
        let gaps = setup.iter().flat_map(|p| &p.gaps).map(|g| format!("{} · {}", g.what, g.why)).collect();
        Ok(Self {
            id: run.map(|r| r.id.clone()).unwrap_or_default(),
            app: workflow.id.clone(),
            title: workflow.title.clone(),
            icon: "▦".into(),
            revision: run.map(|r| r.revision.to_string()).unwrap_or_default(),
            state,
            done,
            total,
            rows,
            back,
            answers: run.map(|r| r.answered.clone()).unwrap_or_default(),
            waits: run.and_then(|r| r.ask.as_ref().map(question)),
            ends,
            about,
            gaps,
            record: None,
            factory: workflow.id.clone(),
        })
    }
}
fn select<'a>(m: &'a apps::Manifest, id: Option<&str>) -> Result<&'a Factory, String> {
    match (id, m.factories.as_slice()) {
        (None, [one]) => Ok(one),
        (None, []) => Err("This app has no steps yet.".into()),
        (None, _) => Err("Choose which workflow to run.".into()),
        (Some(id), all) => all.iter().find(|f| f.id == id).ok_or_else(|| "Unknown workflow".into()),
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StepCommand {
    Stop,
    GoOn,
    StartOver,
    Message { text: String },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum GraphAction {
    StopRun,
    Step { step: String, attempt: u32, command: StepCommand },
}

impl Backend {
    pub fn graph_control(&mut self, run: String, revision: String, action: GraphAction) -> Result<Graph, String> {
        use factory::app::{Control, Target, WorkerAction};
        let graph = self.graph(GraphOf::Run(run.clone()))?;
        if graph.revision != revision {
            return Err("The run changed. Look again.".into());
        }
        let revision = revision.parse().map_err(|_| "Invalid revision.")?;
        if let Some(id) = graph.record {
            let act = match action {
                GraphAction::StopRun => apps::Action::Stop { id, run: run.clone() },
                GraphAction::Step { step, attempt, command } => {
                    let view = graph.rows.iter().flatten().find(|v| v.id == step).ok_or("Unknown step.")?;
                    if view.attempts.last().is_none_or(|a| a.number != attempt) {
                        return Err("That try is over. Send it to the new one?".into());
                    }
                    let required = match &command {
                        StepCommand::Stop => Can::Stop,
                        StepCommand::GoOn => Can::GoOn,
                        StepCommand::StartOver => Can::StartOver,
                        StepCommand::Message { .. } => Can::Message,
                    };
                    if !view.can.contains(&required) {
                        return Err("This step changed. Look again.".into());
                    }
                    if view.can.contains(&Can::Message) {
                        let thread = self.registry.show(&graph.app, &run)?.thread;
                        let target = Target { thread, run: run.clone(), step, attempt, revision };
                        let command = match command {
                            StepCommand::Stop => Control::Pause,
                            StepCommand::GoOn => Control::Resume,
                            StepCommand::StartOver => Control::Retry,
                            StepCommand::Message { text } => Control::Message { text },
                        };
                        apps::Action::Agent { id, target, command }
                    } else {
                        let command = match command {
                            StepCommand::Stop => WorkerAction::Pause,
                            StepCommand::GoOn => WorkerAction::Resume,
                            StepCommand::StartOver => WorkerAction::Retry,
                            StepCommand::Message { .. } => return Err("No agent here.".into()),
                        };
                        apps::Action::Worker { id, run: run.clone(), step, attempt, command }
                    }
                }
            };
            self.registry.act_at(&graph.app, act, run.clone(), revision)?;
        } else if matches!(action, GraphAction::StopRun) {
            let (root, _) = self.project_run(&run)?;
            factory::stop_at(&root, &run, Some(revision))?;
        } else {
            return Err("This step has no controls.".into());
        }
        self.graph(GraphOf::Run(run))
    }

    fn project_run(&self, id: &str) -> Result<(std::path::PathBuf, Run), String> {
        let mut found = None;
        for root in crate::catalog::Sources::read(&self.root).1.roots {
            if let Ok(run) = factory::show(std::path::Path::new(&root), id) {
                if let Some((_, other)) = &found {
                    let other: &Run = other;
                    if other.root != run.root {
                        return Err("Ambiguous run id.".into());
                    }
                }
                found = Some((std::path::PathBuf::from(root), run));
            }
        }
        found.ok_or_else(|| "Unknown project run.".into())
    }

    pub fn graph_answer(
        &mut self,
        run: String,
        key: String,
        seen: String,
        pick: factory::Pick,
        reason: String,
        screen: factory::Screen,
    ) -> Result<Graph, String> {
        if !side::enabled() {
            return Err("Turn on New layout first.".into());
        }
        let key: factory::AskKey = key.parse()?;
        if key.run != run {
            return Err("This question belongs to another run.".into());
        }
        let check = |r: &Run| -> Result<(), String> {
            let a = r.ask.as_ref().ok_or("This question is no longer waiting. Look again.")?;
            if a.key.step != key.step || a.key.attempt != key.attempt {
                return Err("This question changed. Look again.".into());
            }
            if a.key.inputs != seen || a.key != key {
                return Err("The change is newer than this question. Look again.".into());
            }
            Ok(())
        };
        if run.starts_with("app-") {
            let app = self
                .registry
                .installed()?
                .into_iter()
                .find_map(|(m, state)| {
                    state.records.iter().any(|rec| rec.runs.iter().any(|job| job.run.id == run)).then_some(m.id)
                })
                .ok_or("Unknown app run.")?;
            check(&self.registry.show(&app, &run)?)?;
            self.registry.answer(&app, &key, pick, &reason, screen)?;
        } else {
            let (root, r) = self.project_run(&run)?;
            check(&r)?;
            factory::answer(&root, &key, pick, &reason, screen).map_err(|e| e.to_string())?;
        }
        self.graph(GraphOf::Run(run))
    }

    pub fn graph(&mut self, of: GraphOf) -> Result<Graph, String> {
        if !side::enabled() {
            return Err("Turn on New layout first.".into());
        }
        match of {
            GraphOf::Run(id) => {
                if id.starts_with("app-") {
                    for (m, state) in self.registry.installed()? {
                        for rec in state.records {
                            if let Some(job) = rec.runs.into_iter().find(|job| job.run.id == id) {
                                let mut graph = Graph::draw(&job.run.setup.workflow, Some(&job.factory), None, Some(&job.run))?;
                                for step in graph.rows.iter_mut().flatten() {
                                    if let Some(last) = step.attempts.last_mut()
                                        && let Some(text) = job.output(&step.id, last.number)
                                        && let Some(line) = text.lines().find(|line| !line.trim().is_empty())
                                    {
                                        last.line = line.into();
                                        step.line = line.into();
                                    }
                                }
                                // The binding hashes are for answer validation. Show the evidence they bind.
                                if let Some(q) = graph.waits.as_mut()
                                    && let Some(ask) = &job.run.ask
                                    && ask.bound.iter().any(|b| b == &format!("Input {}", job.stamp))
                                {
                                    q.about = ask.pieces.iter().map(|p| p.text.clone()).collect();
                                    for step in graph.rows.iter().flatten().filter(|s| s.state == State::Done) {
                                        if let Some(a) = step.attempts.last()
                                            && let Some(text) = job.output(&step.id, a.number)
                                            && !ask.pieces.iter().any(|p| p.text == text)
                                        {
                                            q.about.push(format!("{} · {}", step.name, text));
                                        }
                                    }
                                    q.about.extend(ask.diff.iter().cloned());
                                    if let Some(task) =
                                        job.factory.steps.iter().find(|t| t.id == q.step && t.action == Action::Review)
                                    {
                                        q.words = task.text.clone();
                                        if let Some(choice) = q.choices.iter_mut().find(|c| c.id == "approve") {
                                            choice.name = "Approve".into();
                                            choice.note = if choice.note == "Complete" {
                                                "The run finishes. Nothing is pushed".into()
                                            } else {
                                                "The run goes on".into()
                                            };
                                        }
                                    }
                                }
                                graph.app = m.id;
                                graph.record = Some(rec.id);
                                return Ok(graph);
                            }
                        }
                    }
                    return Err("Unknown app run.".into());
                }
                let (_, r) = self.project_run(&id)?;
                Graph::draw(&r.setup.workflow, None, Some(&r.setup), Some(&r))
            }
            GraphOf::Draft { app, factory } => {
                let draft = self.registry.draft(None)?;
                let m = draft.editable()?;
                if m.id != app {
                    return Err("The open draft has changed.".into());
                }
                let f = select(&m, factory.as_deref())?;
                let mut graph = Graph::draw(&f.workflow(), Some(f), None, None)?;
                graph.app = app;
                graph.revision = draft.revision.to_string();
                Ok(graph)
            }
            of @ GraphOf::Before { .. } => Ok(self.plan_graph(of)?.0),
        }
    }

    fn plan_graph(&mut self, of: GraphOf) -> Result<(Graph, Plan), String> {
        let GraphOf::Before { app, project, words, factory, record, branch, choice } = of else {
            return Err("Review a start card first.".into());
        };
        let root = self.checkout_dir(&project)?;
        let (mut graph, plan) = if let Some((m, state)) = self.registry.installed()?.into_iter().find(|(m, _)| m.id == app) {
            if branch.is_some() || choice.is_some() {
                return Err("This app uses its installed agent assignments.".into());
            }
            let f = select(&m, factory.as_deref())?;
            let mut g = Graph::draw(&f.workflow(), Some(f), None, None)?;
            g.app = app;
            let dir = if f.steps.iter().any(|t| t.action == Action::Command) {
                if project == "koala" { return Err("Choose a project for commands.".into()); }
                Some(root.canonicalize().map_err(|e| e.to_string())?)
            } else { None };
            let plan = if let Some(id) = record {
                let rec = state.records.iter().find(|r| r.id == id).ok_or("Unknown record.")?;
                if !words.is_empty() && words != rec.title {
                    return Err("The record title has changed.".into());
                }
                let preview = rec.preview(f)?;
                g.revision = stamp(&(&project, &dir, &g.app, &preview))?;
                g.record = Some(id.clone());
                Plan::Record { id, preview, dir }
            } else {
                g.revision = stamp(&(&project, &dir, &words, &m, f))?;
                if words.trim().is_empty() {
                    g.gaps.push("Describe the task.".into())
                }
                if words.len() > 8192 {
                    g.gaps.push("Use at most 8192 bytes for this task.".into())
                }
                Plan::NewTask { words, expected: stamp(&m)?, dir }
            };
            (g, plan)
        } else {
            if record.is_some() || factory.is_some() {
                return Err("Unknown app.".into());
            }
            let workflow = factory::list(&root)?.workflows.into_iter().find(|w| w.id == app).ok_or("Unknown app.")?;
            let input = factory::Input { goal: words, branch, choice, ..Default::default() };
            let setup = factory::preview(&root, &workflow, &input)?;
            let mut g = Graph::draw(&workflow, None, Some(&setup), None)?;
            g.revision = stamp(&(&project, &setup))?;
            (g, Plan::Project(root, Box::new(setup)))
        };
        graph.about[0].1 = format!("{project} · {}", graph.about[0].1);
        Ok((graph, plan))
    }

    pub fn graph_start(
        &mut self,
        of: GraphOf,
        revision: String,
        request: String,
        origin_thread: Option<ThreadKey>,
    ) -> Result<Graph, String> {
        if let Some(t) = &origin_thread {
            if !matches!(&of,GraphOf::Before{project,..} if project==&t.cwd) {
                return Err("Choose a conversation in this checkout.".into());
            }
            self.story(&super::story::Of::Thread(t.clone()), None, 1)?;
        }
        let (g, plan) = self.plan_graph(of)?;
        if g.revision != revision {
            return Err("The start card changed. Review it again. Nothing was started.".into());
        }
        if let Some(gap) = g.gaps.first() {
            return Err(gap.clone());
        }
        let state = match plan {
            Plan::Project(root, setup) => {
                let run = factory::start_from(&root, &setup, origin_thread)?;
                return Graph::draw(&run.setup.workflow, None, Some(&run.setup), Some(&run));
            }
            Plan::Record { id, preview, dir } => self.registry.start_record(
                &g.app,
                apps::Action::Start { id, origin_thread, factory: g.factory, stamp: preview, request: request.clone() }, dir,
            )?,
            Plan::NewTask { words, expected, dir } => {
                self.registry.start_task(&g.app, expected, g.factory, words, request.clone(), origin_thread, dir)?
            }
        };
        let job = state.records.iter().flat_map(|r| &r.runs).find(|j| j.request == request).ok_or("Run unavailable.")?;
        self.graph(GraphOf::Run(job.run.id.clone()))
    }
}
enum Plan {
    Project(std::path::PathBuf, Box<factory::Preview>),
    Record { id: String, preview: String, dir: Option<std::path::PathBuf> },
    NewTask { words: String, expected: String, dir: Option<std::path::PathBuf> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_repair_reads_the_same_from_an_old_workflow_and_an_app() {
        let flow: Factory = serde_json::from_value(serde_json::json!({
            "id":"repair","title":"Repair","retries":2,"steps":[
                {"id":"fix","title":"Fix","owner":"Writer","text":"Fix","action":"worker"},
                {"id":"approve","title":"Approve","owner":"You","action":"review","text":"Ready?","back":"fix"}
            ]
        }))
        .unwrap();
        let mut run = factory::app::Job::new("repair", flow.clone(), "Fix".into(), "source".into(), "stamp".into(), "one".into())
            .unwrap()
            .run;
        let waiting = Graph::draw(&run.setup.workflow, Some(&flow), None, Some(&run)).unwrap();
        assert!(waiting.rows[0][0].line.contains("external worker"));
        let a = run.steps[0].attempts.last_mut().unwrap();
        a.state = AttemptState::Failed;
        a.line = "No tests passed\nDetails".into();
        a.ended = Some(a.started);
        let app = Graph::draw(&run.setup.workflow, Some(&flow), None, Some(&run)).unwrap();
        assert_eq!(app.rows[0][0].state, State::Failed);
        assert_eq!(app.rows[0][0].line, "No tests passed");
        let mut saved = serde_json::to_value(run).unwrap();
        saved.as_object_mut().unwrap().remove("origin_thread");
        let old: Run = serde_json::from_value(saved).unwrap();
        assert_eq!(Graph::draw(&old.setup.workflow, None, Some(&old.setup), Some(&old)).unwrap(), app);
    }
}
