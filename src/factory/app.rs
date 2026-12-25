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

#[derive(Debug, Clone, Deserialize, Serialize)]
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
    #[serde(default)]
    pub producers: BTreeMap<usize, String>,
    pub events: Vec<String>,
}

/// In v2 the list is topologically ordered. Every dependency is required.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub after: Vec<String>,
    /// Text output of an ancestor. Omit to use the original record.
    pub input: Option<String>,
    /// Run this transformation only when the input contains this literal.
    pub contains: Option<String>,
}

impl Factory {
    pub(crate) fn validate_routes(&self, version: u32) -> Result<(), String> {
        let mut ancestors = BTreeMap::<&str, std::collections::BTreeSet<&str>>::new();
        for (i, t) in self.steps.iter().enumerate() {
            let bad = |field: &str| format!("{}.{}.route.{field}", self.id, t.id);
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
                    || matches!(t.action, Action::Review | Action::Require)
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

impl Action {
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
        if factory.steps.iter().any(|s| s.route.is_some()) {
            return Err("Graph execution unavailable".into());
        }
        let steps: Vec<_> = factory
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
        let workflow = Workflow {
            id: factory.id.clone(),
            title: factory.title.clone(),
            origin: Origin::Reviewed,
            machine: "local".into(),
            limits: Limits {
                automatic_returns: factory.retries,
                active_minutes: 1,
            },
            start: None,
            steps,
            roles: BTreeMap::new(),
            checks: BTreeMap::new(),
        };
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
        let mut job = Self {
            run,
            factory,
            stamp,
            request,
            source,
            artifacts: vec![],
            producers: BTreeMap::new(),
            events: vec![],
        };
        job.advance()?;
        Ok(job)
    }

    fn advance(&mut self) -> Result<(), String> {
        let r = &mut self.run;
        while r.state == RunState::Working {
            let i = r.index().ok_or("Missing workflow step")?;
            let task = &self.factory.steps[i];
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
            let previous = self.artifacts.last().unwrap_or(&self.source);
            match task.action {
                Action::Claude | Action::Codex | Action::Pi => {
                    self.events
                        .push(format!("{:?} · {}", task.action, task.owner));
                    return Ok(());
                }
                Action::Worker => {
                    self.events.push(format!("Waiting for {}", task.owner));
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
                    self.artifacts.push(output);
                    carry::pass(r, "Artifact recorded");
                }
                Action::Require => {
                    if previous.contains(&task.text) {
                        carry::pass(r, "Check passed");
                    } else {
                        let why = format!("Missing required text: {}", task.text);
                        self.events.push(why.clone());
                        carry::fail(r, &why);
                    }
                }
                Action::Review => {
                    carry::approve(r, &Default::default());
                    carry::shows(r, |q| {
                        q.bound.push(format!("Input {}", self.stamp));
                        q.pieces.push(Piece {
                            what: PieceKind::Artifact,
                            text: previous.clone(),
                        });
                    });
                }
            }
        }
        self.events.push(
            match r.state {
                RunState::NeedsYou => "Needs you",
                RunState::Finished { .. } => "Completed",
                _ => "Stopped",
            }
            .into(),
        );
        Ok(())
    }

    pub(crate) fn agent(&self) -> Option<&Task> {
        let task = self.factory.steps.get(self.run.index()?)?;
        (self.run.state == RunState::Working && task.action.provider().is_some()).then_some(task)
    }

    pub(crate) fn submit(&mut self, revision: u64, output: String) -> Result<(), String> {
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
        self.artifacts.push(output);
        carry::pass(r, "Worker artifact recorded");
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
        carry::answered(r, &ask, pick, reason, screen);
        self.events.push(option.label.clone());
        r.changed = now();
        r.revision += 1;
        if r.stop {
            return self.stop();
        }
        self.advance()
    }

    pub(crate) fn stop(&mut self) -> Result<(), String> {
        let r = &mut self.run;
        if r.state.over() {
            return Err("Run already ended".into());
        }
        carry::end(r, AttemptState::Stopped, "Stopped");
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
