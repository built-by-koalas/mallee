//! A host attaches a real run from its current checkout. A definition cannot choose a filesystem path.
use super::*;
use crate::factory::{self, Evidence, RunState};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepositoryRun {
    pub folder: PathBuf,
    pub id: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Work {
    pub id: String,
    pub title: String,
    pub state: String,
    pub branch: String,
    pub checkout: String,
    pub steps: Vec<String>,
    pub evidence: Vec<String>,
    pub agents: Vec<factory::Sub>,
    pub decisions: Vec<String>,
    pub review: Option<String>,
}

impl RepositoryRun {
    pub fn work(&self) -> Result<Work> {
        let run = factory::show(&self.folder, &self.id)?;
        if run.id != self.id {
            return Err("Linked run changed identity".into());
        }
        let state = match &run.state {
            RunState::Preparing => "Preparing",
            RunState::Working => "Working",
            RunState::NeedsYou => "Needs you",
            RunState::Stopping => "Stopping",
            RunState::Stopped { .. } => "Stopped",
            RunState::Unknown { .. } => "Blocked",
            RunState::Finished { ends } => ends,
        };
        let mut work = Work {
            id: run.id,
            title: run.setup.workflow.title,
            state: state.into(),
            branch: run.setup.branch.unwrap_or_default(),
            checkout: run.worktree.unwrap_or(run.root),
            steps: vec![],
            evidence: vec![],
            agents: vec![],
            review: None,
            decisions: run
                .answered
                .iter()
                .map(|a| format!("{} · {:?} · {}", a.title, a.pick, a.reason))
                .collect(),
        };
        for (step, result) in run.setup.workflow.steps.iter().zip(&run.steps) {
            let status = if result.passed {
                "Passed"
            } else if result.skipped.is_some() {
                "Skipped"
            } else if run.at.as_ref() == Some(&step.id) {
                "Current"
            } else {
                "Pending"
            };
            work.steps
                .push(format!("{status} · {} · {}", step.title, step.owner));
            for attempt in &result.attempts {
                if let Some(agent) = &attempt.sub {
                    work.agents.push(agent.clone());
                }
                if !attempt.line.is_empty() {
                    work.steps
                        .push(format!("  {} · {}", attempt.number, attempt.line));
                }
                for proof in &attempt.evidence {
                    work.evidence.push(match proof {
                        Evidence::Command {
                            name,
                            commit,
                            exit,
                            expected,
                            excerpt,
                            ..
                        } => format!(
                            "{name} at {commit} · exit {exit:?} · expected {expected}\n{excerpt}"
                        ),
                        Evidence::Review {
                            slug,
                            findings,
                            blockers,
                            ..
                        } => {
                            work.review = Some(slug.clone());
                            format!("Review {slug} · {findings} findings · {blockers} blockers")
                        }
                        Evidence::Note { slug, version } => format!("Note {slug} v{version}"),
                        Evidence::File { path } => format!("File {path}"),
                    });
                }
            }
        }
        Ok(work)
    }
}
