use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    #[default]
    List,
    Board,
    Timeline,
    Evidence,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub layout: Layout,
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub actions: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub version: u64,
    pub fields: std::collections::BTreeMap<String, String>,
    pub status: String,
    pub previews: std::collections::BTreeMap<String, String>,
    pub history: Vec<History>,
    pub work: Vec<Work>,
    pub unavailable: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Stage {
    pub title: String,
    pub owner: String,
    pub provider: Option<&'static str>,
    pub attempts: usize,
    pub passed: bool,
    pub current: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct History {
    pub id: String,
    pub title: String,
    pub status: String,
    pub question: Option<String>,
    pub live: Option<String>,
    pub stages: Vec<Stage>,
    pub producers: std::collections::BTreeMap<usize, String>,
    pub events: Vec<String>,
    pub artifacts: Vec<String>,
    pub active: bool,
    pub decisions: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct View {
    pub revision: u64,
    pub rows: Vec<Row>,
}

impl View {
    pub fn of(m: &Manifest, snap: Snapshot) -> Result<Self> {
        let mut rows = Vec::new();
        for r in snap.records {
            let previews = m
                .factories
                .iter()
                .map(|f| Ok((f.id.clone(), r.preview(f)?)))
                .collect::<Result<_>>()?;
            let history: Vec<_> = r
                .runs
                .into_iter()
                .rev()
                .map(|job| {
                    // The exclusive driver lock doubles as a revision-scoped, transient preview.
                    // An unlocked file after a crash must never look like a running agent.
                    let live = job.agent().and_then(|task| {
                        if !matches!(
                            task.action,
                            crate::factory::app::Action::Claude
                                | crate::factory::app::Action::Codex
                        ) {
                            return None;
                        }
                        let path = crate::config_file(&format!(
                            "{}.{}.lock",
                            job.run.id, job.run.revision
                        ));
                        let file = fs::File::open(path).ok()?;
                        if !matches!(file.try_lock_shared(), Err(fs::TryLockError::WouldBlock)) {
                            return None;
                        }
                        use std::io::Read;
                        let mut text = String::new();
                        file.take(65536).read_to_string(&mut text).ok()?;
                        Some(text)
                    });
                    let run = job.run;
                    let stages = job
                        .factory
                        .steps
                        .iter()
                        .zip(&run.steps)
                        .map(|(task, step)| Stage {
                            title: task.title.clone(),
                            owner: task.owner.clone(),
                            provider: task.action.provider(),
                            attempts: step.attempts.len(),
                            passed: step.passed,
                            current: !run.state.over() && run.at.as_ref() == Some(&task.id),
                        })
                        .collect();
                    History {
                        live,
                        stages,
                        question: run.ask.as_ref().map(|ask| ask.question.clone()),
                        producers: job.producers,
                        id: run.id,
                        title: job.factory.title,
                        status: job.events.last().cloned().unwrap_or_default(),
                        events: job.events,
                        artifacts: job.artifacts,
                        active: !run.state.over(),
                        decisions: run
                            .answered
                            .iter()
                            .map(|a| {
                                use crate::factory::Pick;
                                let action = match a.pick {
                                    Pick::Approve => "Approved",
                                    Pick::SendBack => "Sent back",
                                    Pick::Stop => "Stopped",
                                    Pick::Again => "Retried",
                                    Pick::Allow => "Allowed",
                                    Pick::Yes => "Yes",
                                    Pick::No => "No",
                                };
                                let title = a.title.trim_end_matches(" asks you");
                                if a.reason.is_empty() {
                                    format!("{action} · {title}")
                                } else {
                                    format!("{action} · {title} · {}", a.reason)
                                }
                            })
                            .collect(),
                    }
                })
                .collect();
            let mut work = vec![];
            let mut unavailable = vec![];
            if m.permissions.contains(&Permission::Engineering) {
                for link in r.linked.iter().rev() {
                    match link.work() {
                        Ok(w) => work.push(w),
                        Err(e) => unavailable.push(format!("Run {} unavailable: {e}", link.id)),
                    }
                }
            }
            rows.push(Row {
                id: r.id,
                title: r.title,
                version: r.version,
                fields: r.fields,
                status: work.first().map(|w| w.state.clone()).unwrap_or_else(|| {
                    history
                        .iter()
                        .find(|h| h.active)
                        .or_else(|| history.first())
                        .map_or("New".into(), |h| h.status.clone())
                }),
                work,
                unavailable,
                previews,
                history,
            });
        }
        Ok(Self {
            revision: snap.revision,
            rows,
        })
    }
}

impl Registry {
    pub fn view(&mut self, m: &Manifest, action: Option<Action>) -> Result<View> {
        let data = match action {
            Some(a) => self.act(&m.id, a)?,
            None => self.read(&m.id)?,
        };
        View::of(m, data)
    }
}
