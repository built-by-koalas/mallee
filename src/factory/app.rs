//! Record workflows use the same transitions and trusted questions as repository runs.
//! These operations have no external side effects and commit together with their evidence.
use super::*;
use crate::session::now;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Factory {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub retries: u32,
    pub steps: Vec<Task>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub owner: String,
    pub action: Action,
    pub text: String,
    pub back: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<Route>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Worker,
    Claude,
    Codex,
    Pi,
    Compose,
    Require,
    Command,
    Review,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Job {
    pub run: Run,
    pub factory: Factory,
    pub stamp: String,
    pub request: String,
    pub source: String,
    pub artifacts: Vec<String>,
    /// Output index to producing step. Older runs have no attribution.
    #[serde(default, deserialize_with = "producers")]
    pub producers: BTreeMap<usize, String>,
    pub events: Vec<String>,
    #[serde(default)]
    pub outputs: BTreeMap<String, usize>,
    /// Unlike outputs, this survives a send-back. Never show a later try's work in an older tab.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) attempt_outputs: BTreeMap<String, usize>,
    #[serde(default)]
    pub instructions: Vec<Instruction>,
    /// Active provider step -> (attempt, launch ID). Older jobs use the single run cursor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) drivers: Option<BTreeMap<String, (u32, u64)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) command_dir: Option<std::path::PathBuf>,
}

/// In v2 the list is topologically ordered. Every dependency is required.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub after: Vec<String>,
    /// Text output of an ancestor. Omit to use the original record.
    pub input: Option<String>,
    /// Run this transformation only when the input contains this literal.
    pub contains: Option<String>,
}

impl Factory {
    pub(crate) fn workflow(&self) -> Workflow {
        let steps: Vec<_> = self
            .steps
            .iter()
            .map(|s| Step {
                id: s.id.clone(),
                title: s.title.clone(),
                owner: if s.action == Action::Review {
                    STARTER.into()
                } else {
                    s.owner.clone()
                },
                done: s.text.clone(),
                optional: false,
                gate: (s.action == Action::Review).then_some(Gate::Person),
                on_fail: s.back.clone(),
            })
            .collect();
        Workflow {
            id: self.id.clone(),
            title: self.title.clone(),
            origin: Origin::Reviewed,
            machine: "local".into(),
            limits: Limits {
                automatic_returns: self.retries,
                active_minutes: 1,
            },
            start: None,
            steps,
            roles: BTreeMap::new(),
            checks: BTreeMap::new(),
        }
    }

    pub(crate) fn validate_routes(&self, version: u32) -> Result<(), String> {
        let mut ancestors = BTreeMap::<&str, std::collections::BTreeSet<&str>>::new();
        for (i, t) in self.steps.iter().enumerate() {
            let bad = |field: &str| format!("{}.{}.route.{field}", self.id, t.id);
            if t.model.as_ref().is_some_and(|name| {
                t.action.provider().is_none()
                    || name.is_empty()
                    || name.starts_with('-')
                    || name.len() > 128
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
            }) {
                return Err(format!("Invalid model for {}", t.id));
            }
            if version == 1 {
                if t.route.is_some() {
                    return Err(bad("requires version 2"));
                }
                continue;
            }
            let route = t.route.as_ref().ok_or_else(|| bad("missing"))?;
            if route.after.is_empty() != (i == 0) {
                return Err(bad("after: only the entry can have no dependencies"));
            }
            let mut parents = std::collections::BTreeSet::new();
            for dep in &route.after {
                let prior = ancestors
                    .get(dep.as_str())
                    .ok_or_else(|| bad(&format!("after: {dep} must be an earlier step")))?;
                if !parents.insert(dep.as_str()) {
                    return Err(bad("after: duplicate dependency"));
                }
                parents.extend(prior);
            }
            if let Some(id) = &route.input {
                if !parents.contains(id.as_str())
                    || !self.steps.iter().any(|s| {
                        s.id == *id && (s.action.assignable() || s.action == Action::Compose)
                    })
                {
                    return Err(bad("input: expected an ancestor with text output"));
                }
            }
            if route.contains.as_ref().is_some_and(|v| {
                v.trim().is_empty()
                    || v.len() > 4096
                    || matches!(t.action, Action::Review | Action::Require | Action::Command)
            }) {
                return Err(bad(
                    "contains: expected a nonempty filter on a transformation",
                ));
            }
            if let Some(id) = &t.back
                && (!parents.contains(id.as_str())
                    || !matches!(t.action, Action::Require | Action::Review)
                    || !self.steps.iter().any(|s| {
                        s.id == *id
                            && (s.action.assignable() || s.action == Action::Compose)
                            && s.route.as_ref().is_some_and(|r| r.contains.is_none())
                    }))
            {
                return Err(bad("back: expected an unconditional producing ancestor"));
            }
            ancestors.insert(&t.id, parents);
        }
        Ok(())
    }
}

impl Task {
    pub(crate) fn argv(&self) -> Result<Vec<String>,String> {
        if self.action != Action::Command || self.text.contains(char::is_control) {
            return Err("Enter a single command line.".into());
        }
        let args = shell_words::split(&self.text).map_err(|e| e.to_string())?;
        if args.first().is_none_or(String::is_empty) {return Err("Enter a program to run.".into());}
        Ok(args)
    }
}

impl Action {
    pub(crate) fn driven(self) -> bool {
        self.provider().is_some() || self == Self::Command
    }

    pub fn provider(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("claude"),
            Self::Codex => Some("codex"),
            Self::Pi => Some("pi"),
            _ => None,
        }
    }
    pub fn assignable(self) -> bool {
        self == Self::Worker || self.provider().is_some()
    }
}

impl Job {
    pub(crate) fn new(
        app: &str,
        factory: Factory,
        title: String,
        source: String,
        stamp: String,
        request: String,
    ) -> Result<Self, String> {
        let workflow = factory.workflow();
        let steps = workflow
            .steps
            .iter()
            .map(|s| RunStep {
                id: s.id.clone(),
                skipped: None,
                passed: false,
                attempts: vec![],
            })
            .collect();
        let setup = Preview {
            workflow,
            input: Input {
                goal: title,
                ..Default::default()
            },
            base: Base {
                name: "App".into(),
                commit: stamp.clone(),
            },
            host: Host {
                name: "local".into(),
                label: "this computer".into(),
                ssh: None,
            },
            branch: None,
            steps: vec![],
            commands: vec![],
            leaves: vec![],
            stops: vec![],
            ends: "Complete".into(),
            gaps: vec![],
        };
        let id = format!("app-{:016x}", getrandom::u64().map_err(|e| e.to_string())?);
        let run = Run {
            origin_thread: None,
            thread: format!("factory:{id}"),
            id,
            revision: 1,
            root: format!("app:{app}"),
            rules: String::new(),
            mallee: crate::VERSION.into(),
            worktree: None,
            head: None,
            state: RunState::Working,
            active_seconds: 0,
            limit_seconds: 60,
            returns_used: 0,
            returns_allowed: factory.retries,
            at: Some(factory.steps.first().ok_or("No steps")?.id.clone()),
            steps,
            prepared: vec![],
            ask: None,
            answered: vec![],
            fixed: vec![],
            path: vec![],
            pr_draft: None,
            started: now(),
            changed: now(),
            returned: None,
            own_checks: None,
            stop: false,
            launched: now(),
            setup,
        };
        let parallel = factory.steps.first().is_some_and(|s| s.route.is_some())
            && factory.steps.iter().any(|s| s.action.driven())
            && crate::api::side::enabled();
        let mut job = Self {
            command_dir: None,
            drivers: parallel.then(BTreeMap::new),
            run,
            factory,
            stamp,
            request,
            source,
            artifacts: vec![],
            producers: BTreeMap::new(),
            events: vec![],
            outputs: BTreeMap::new(),
            attempt_outputs: BTreeMap::new(),
            instructions: vec![],
        };
        job.advance()?;
        Ok(job)
    }

    pub(crate) fn input(&self, i: usize) -> &String {
        match &self.factory.steps[i].route {
            None => self.artifacts.last().unwrap_or(&self.source),
            Some(route) => route
                .input
                .as_ref()
                .and_then(|id| self.outputs.get(id))
                .and_then(|i| self.artifacts.get(*i))
                .unwrap_or(&self.source),
        }
    }

    fn graph(&self) -> bool {
        self.factory.steps[0].route.is_some()
    }

    // Run.at remains the legacy cursor. Independent workers can finish in any order.
    fn ready(&self, i: usize) -> bool {
        let s = &self.run.steps[i];
        !s.passed
            && s.skipped.is_none()
            && self.factory.steps[i].route.as_ref().is_some_and(|r| {
                r.after.iter().all(|id| {
                    self.run
                        .steps
                        .iter()
                        .any(|p| p.id == *id && (p.passed || p.skipped.is_some()))
                })
            })
    }

    fn reset_branch(&mut self, i: usize) {
        let mut reset = std::collections::BTreeSet::new();
        for (n, t) in self.factory.steps.iter().enumerate().skip(i) {
            if n == i
                || t.route
                    .as_ref()
                    .is_some_and(|r| r.after.iter().any(|d| reset.contains(d)))
            {
                reset.insert(t.id.clone());
                self.outputs.remove(&t.id);
                let s = &mut self.run.steps[n];
                s.passed = false;
                s.skipped = None;
                if let Some(a) = s.attempts.last_mut().filter(|a| a.ended.is_none()) {
                    a.state = AttemptState::Stopped;
                    a.ended = Some(now());
                }
            }
        }
    }

    pub(crate) fn worker(
        &mut self,
        id: &str,
        attempt: u32,
        op: WorkerAction,
    ) -> Result<(), String> {
        let i = self
            .factory
            .steps
            .iter()
            .position(|s| s.id == id && s.action == Action::Worker)
            .ok_or("Unknown worker")?;
        if self.run.state != RunState::Working || !self.ready_or_passed(i) {
            return Err("Inactive step".into());
        }
        let a = self.run.steps[i]
            .attempts
            .last_mut()
            .filter(|a| a.number == attempt)
            .ok_or("Stale attempt")?;
        match op {
            WorkerAction::Complete { output } if a.state == AttemptState::Waiting => {
                self.run.at = Some(id.into());
                return self.submit(self.run.revision, output);
            }
            WorkerAction::Pause if a.state == AttemptState::Waiting => {
                a.state = AttemptState::Stopped
            }
            WorkerAction::Resume if a.state == AttemptState::Stopped && a.ended.is_none() => {
                a.state = AttemptState::Waiting
            }
            WorkerAction::Retry if (a.ended.is_some() && a.state == AttemptState::Passed)
                || (a.ended.is_none() && a.state == AttemptState::Stopped && crate::api::side::enabled()) => {
                self.reset_branch(i)
            }
            _ => return Err("Invalid worker transition".into()),
        }
        self.run.revision += 1;
        self.run.changed = now();
        self.advance()
    }

    fn ready_or_passed(&self, i: usize) -> bool {
        self.graph() && (self.ready(i) || self.run.steps[i].passed)
    }

    fn independent(&self, task: &Task) -> bool {
        task.action == Action::Worker || (self.drivers.is_some() && task.action.driven())
    }

    // A sibling finishing increments the run revision. Keep the other drivers' locks,
    // live previews and result checks bound to the launches that actually own them.
    pub(crate) fn refresh_drivers(&mut self) -> Result<(), String> {
        let Some(active) = &mut self.drivers else { return Ok(()) };
        let old = std::mem::take(active);
        if self.run.state != RunState::Working { return Ok(()) }
        for (task, step) in self.factory.steps.iter().zip(&self.run.steps) {
            if !task.action.driven() { continue }
            let Some(a) = step.attempts.last().filter(|a| a.state == AttemptState::Waiting && a.ended.is_none()) else { continue };
            let launch = match old.get(&step.id) {
                Some(&(n, token)) if n == a.number => token,
                _ => getrandom::u64().map_err(|e| e.to_string())? >> 11,
            };
            active.insert(step.id.clone(), (a.number, launch));
        }
        Ok(())
    }

    pub(crate) fn launches(&self) -> Vec<(&Task, u64)> {
        match &self.drivers {
            Some(active) => self.factory.steps.iter().filter_map(|t| active.get(&t.id).map(|&(_,id)| (t,id))).collect(),
            None => self.agent().map(|t| (t,self.run.revision)).into_iter().collect(),
        }
    }

    pub(crate) fn select_launch(&mut self, token: u64) -> Result<(), String> {
        let step = self.launches().into_iter().find(|(_,id)| *id == token)
            .ok_or("Agent step changed")?.0.id.clone();
        self.run.at = Some(step);
        Ok(())
    }

    fn advance(&mut self) -> Result<(), String> {
        let graph = self.graph();
        while self.run.state == RunState::Working {
            if graph {
                let mut active = None;
                let mut next = None;
                for i in 0..self.run.steps.len() {
                    if !self.ready(i) {
                        continue;
                    }
                    let task = &self.factory.steps[i];
                    if self.run.steps[i]
                        .attempts
                        .last()
                        .is_some_and(|a| a.ended.is_none())
                    {
                        if active.is_none() || task.action.driven() {
                            active = Some(i)
                        }
                    } else if self.independent(task) {
                        next = Some(i);
                        break;
                    } else if next.is_none() {
                        next = Some(i)
                    }
                }
                if let Some(i) = active
                    && next.is_none_or(|n| !self.independent(&self.factory.steps[n]))
                {
                    self.run.at = Some(self.run.steps[i].id.clone());
                    return Ok(());
                }
                let Some(i) = next else {
                    if self
                        .run
                        .steps
                        .iter()
                        .any(|s| !s.passed && s.skipped.is_none())
                    {
                        return Err("Unreachable workflow join".into());
                    }
                    self.run.at = None;
                    self.run.state = RunState::Finished {
                        ends: "Complete".into(),
                    };
                    break;
                };
                self.run.at = Some(self.run.steps[i].id.clone());
                let task = &self.factory.steps[i];
                if task
                    .route
                    .as_ref()
                    .and_then(|r| r.contains.as_ref())
                    .is_some_and(|v| !self.input(i).contains(v))
                {
                    self.run.steps[i].skipped = Some("Condition did not match".into());
                    if let Some(k) = task
                        .route
                        .as_ref()
                        .and_then(|r| r.input.as_ref())
                        .and_then(|id| self.outputs.get(id))
                        .copied()
                    {
                        self.outputs.insert(task.id.clone(), k);
                    }
                    continue;
                }
            }
            let i = self.run.index().ok_or("Missing workflow step")?;
            let previous = self.input(i).clone();
            let task = &self.factory.steps[i];
            let r = &mut self.run;
            let number = r.steps[i].attempts.len() as u32 + 1;
            r.steps[i].attempts.push(Attempt {
                number,
                sub: None,
                state: AttemptState::Waiting,
                line: String::new(),
                started: now(),
                ended: None,
                added: 0,
                removed: 0,
                evidence: vec![],
                from: None,
                review: None,
                seen: None,
                before: None,
            });
            self.events.push(format!(
                "{} · {} · attempt {number}",
                task.owner, task.title
            ));

            match task.action {
                Action::Claude | Action::Codex | Action::Pi | Action::Command => {
                    self.events
                        .push(format!("{:?} · {}", task.action, task.owner));
                    if self.drivers.is_some() { continue; }
                    return Ok(());
                }
                Action::Worker => {
                    self.events.push(format!("Waiting for {}", task.owner));
                    if graph {
                        continue;
                    }
                    return Ok(());
                }
                Action::Compose => {
                    // Expand once. A record value is data even if it contains a placeholder.
                    let mut output = String::new();
                    for part in task.text.split_inclusive('}') {
                        let value = part.rsplit_once('{').and_then(|(prefix, key)| {
                            Some((
                                prefix,
                                match key {
                                    "title}" => r.setup.input.goal.as_str(),
                                    "source}" => &self.source,
                                    "previous}" => previous.as_str(),
                                    "feedback}" => {
                                        r.answered.last().map_or("", |a| a.reason.as_str())
                                    }
                                    _ => return None,
                                },
                            ))
                        });
                        let (prefix, word) = value.unwrap_or(("", part));
                        if output.len() + prefix.len() + word.len() > 65536 {
                            return Err("Artifact exceeds 64 KiB".into());
                        }
                        output.push_str(prefix);
                        output.push_str(word);
                    }
                    self.producers
                        .insert(self.artifacts.len(), task.owner.clone());
                    self.outputs.insert(task.id.clone(), self.artifacts.len());
                    self.artifacts.push(output);
                    carry::pass(r, "Artifact recorded");
                }
                Action::Require => {
                    if previous.contains(&task.text) {
                        carry::pass(r, "Check passed");
                    } else {
                        let why = format!("Missing required text: {}", task.text);
                        self.events.push(why.clone());
                        let passed: Vec<_> = r.steps.iter().map(|s| s.passed).collect();
                        carry::fail(r, &why);
                        if graph && r.state == RunState::Working {
                            let to = r.index().ok_or("Missing retry target")?;
                            for (s, v) in r.steps.iter_mut().zip(passed) {
                                s.passed = v
                            }
                            self.reset_branch(to);
                        }
                    }
                }
                Action::Review => {
                    let mut evidence = Vec::new();
                    if graph {
                        for step in &r.steps {
                            if let Some(a) = step.attempts.last().filter(|_| step.passed) {
                                let digest = self
                                    .outputs
                                    .get(&step.id)
                                    .map(|n| crate::notes::hash(self.artifacts[*n].as_bytes()))
                                    .unwrap_or_default();
                                evidence.push(format!(
                                    "{} attempt {} {} {}",
                                    step.id, a.number, a.line, digest
                                ));
                            }
                        }
                    }
                    carry::approve(r, &Default::default());
                    carry::shows(r, |q| {
                        q.bound.push(format!("Input {}", self.stamp));
                        q.bound.extend(evidence);
                        q.pieces.push(Piece {
                            what: PieceKind::Artifact,
                            text: previous.clone(),
                        });
                    });
                }
            }
        }
        self.events.push(
            match self.run.state {
                RunState::NeedsYou => "Needs you",
                RunState::Finished { .. } => "Completed",
                _ => "Stopped",
            }
            .into(),
        );
        Ok(())
    }

    pub(crate) fn control(&mut self, target: &Target, command: Control) -> Result<(), String> {
        let i = if self.drivers.is_some() {
            self.factory.steps.iter().position(|t| t.id == target.step)
        } else {
            self.run.index()
        }.ok_or("No agent")?;
        let task = &self.factory.steps[i];
        let a = self.run.steps[i].attempts.last_mut().ok_or("No attempt")?;
        if !task.action.driven()
            || self.run.thread != target.thread
            || self.run.id != target.run
            || task.id != target.step
            || a.number != target.attempt
            || self.run.revision != target.revision
            || self.run.state != RunState::Working
            || a.ended.is_some()
        {
            return Err("Agent target changed".into());
        }
        if task.action == Action::Command && matches!(command,Control::Message{..}) {
            return Err("Commands cannot receive messages.".into());
        }
        match command {
            Control::Pause if a.state == AttemptState::Waiting => a.state = AttemptState::Stopped,
            Control::Resume if a.state == AttemptState::Stopped => a.state = AttemptState::Waiting,
            Control::Stop => return self.stop(),
            Control::Retry | Control::Message { .. } => {
                if let Control::Message { text } = command {
                    if text.trim().is_empty() || text.len() > 8192 {
                        return Err("Invalid message".into());
                    }
                    self.instructions.push(Instruction {
                        target: target.clone(),
                        text,
                    });
                }
                a.state = AttemptState::Stopped;
                a.ended = Some(now());
                self.advance()?;
            }
            _ => return Err("Invalid agent transition".into()),
        }
        self.run.revision += 1;
        self.run.changed = now();
        Ok(())
    }

    pub(crate) fn agent(&self) -> Option<&Task> {
        let task = self.factory.steps.get(self.run.index()?)?;
        (self.run.state == RunState::Working
            && self.run.attempt()?.state == AttemptState::Waiting
            && task.action.driven())
        .then_some(task)
    }

    pub(crate) fn command_result(&mut self, passed: bool, line: &str) -> Result<(), String> {
        if !self.agent().is_some_and(|t| t.action == Action::Command) {
            return Err("Command changed.".into());
        }
        let r = &mut self.run;
        if passed {
            carry::pass(r,line);
            r.state = RunState::Working;
        } else {
            let passed:Vec<_> = r.steps.iter().map(|s|s.passed).collect();
            carry::fail(r,line);
            if r.state == RunState::Working {
                let to = r.index().ok_or("Missing retry target")?;
                for (s,v) in r.steps.iter_mut().zip(passed) { s.passed = v; }
                self.reset_branch(to);
            }
        }
        self.run.revision += 1;
        self.run.changed = now();
        self.advance()
    }

    pub(crate) fn submit(&mut self, revision: u64, output: String) -> Result<(), String> {
        let graph = self.graph();
        let r = &mut self.run;
        if r.revision != revision
            || r.state != RunState::Working
            || !r
                .index()
                .is_some_and(|i| self.factory.steps[i].action.assignable())
        {
            return Err("No matching worker step".into());
        }
        if output.trim().is_empty()
            || output.len() > 65536
            || output.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t'))
        {
            return Err("Expected a text artifact up to 64 KiB".into());
        }
        let step = r.index().ok_or("Missing workflow step")?;
        self.producers
            .insert(self.artifacts.len(), self.factory.steps[step].owner.clone());
        if !r
            .attempt()
            .is_some_and(|a| a.state == AttemptState::Waiting)
        {
            return Err("Worker paused".into());
        }
        self.outputs
            .insert(r.steps[step].id.clone(), self.artifacts.len());
        if crate::api::side::enabled() {
            let current = &r.steps[step];
            self.attempt_outputs.insert(format!("{}:{}", current.id, current.attempts.len()), self.artifacts.len());
        }
        self.artifacts.push(output);
        carry::pass(r, "Worker artifact recorded");
        if graph {
            r.state = RunState::Working;
        }
        r.revision += 1;
        r.changed = now();
        self.advance()
    }

    pub(crate) fn answer(
        &mut self,
        key: &AskKey,
        pick: Pick,
        reason: &str,
        screen: Screen,
    ) -> Result<(), String> {
        let r = &mut self.run;
        let ask = r
            .ask
            .clone()
            .filter(|a| a.key == *key)
            .ok_or("Question changed. Refresh the Inbox.")?;
        let option = ask
            .options
            .iter()
            .find(|o| o.pick == pick)
            .ok_or("Choice unavailable")?;
        let reason = proof::redact(reason.trim());
        if reason.len() > 8192 || (option.needs_reason && reason.is_empty()) {
            return Err("Check the reason".into());
        }
        let passed: Vec<_> = r.steps.iter().map(|s| s.passed).collect();
        carry::answered(r, &ask, pick, reason, screen);
        self.events.push(option.label.clone());
        r.changed = now();
        r.revision += 1;
        if r.stop {
            return self.stop();
        }
        if self.factory.steps[0].route.is_some() {
            if matches!(pick, Pick::SendBack | Pick::Allow | Pick::No) {
                let to = r.index().ok_or("Missing retry target")?;
                for (s, v) in r.steps.iter_mut().zip(passed) {
                    s.passed = v
                }
                self.reset_branch(to);
            }
            self.run.state = RunState::Working;
        }
        self.advance()
    }

    pub(crate) fn stop(&mut self) -> Result<(), String> {
        let r = &mut self.run;
        if r.state.over() {
            return Err("Run already ended".into());
        }
        carry::end(r, AttemptState::Stopped, "Stopped");
        for s in &mut r.steps {
            if let Some(a) = s.attempts.last_mut().filter(|a| a.ended.is_none()) {
                a.state = AttemptState::Stopped;
                a.ended = Some(now());
            }
        }
        r.ask = None;
        r.state = RunState::Stopped {
            why: "Stopped by you".into(),
        };
        r.changed = now();
        r.revision += 1;
        self.events.push("Stopped".into());
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkerAction {
    Complete { output: String },
    Pause,
    Resume,
    Retry,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub thread: String,
    pub run: String,
    pub step: String,
    pub attempt: u32,
    pub revision: u64,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    Pause,
    Resume,
    Stop,
    Retry,
    Message { text: String },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Instruction {
    pub target: Target,
    pub text: String,
}

// JSON object keys stay strings when a tagged client reply is buffered by serde.
fn producers<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<usize, String>, D::Error> {
    BTreeMap::<String, String>::deserialize(d)?
        .into_iter()
        .map(|(k, v)| Ok((k.parse().map_err(serde::de::Error::custom)?, v)))
        .collect()
}
