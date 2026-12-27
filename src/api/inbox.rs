//! One entry per outstanding prompt, regardless of how many tabs show it.
use super::{Backend, Result, ThreadKey, side};
use crate::{factory, home};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Question,
    Decision,
    Permission,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Waiting {
    pub id: String,
    pub kind: Kind,
    pub from: String,
    pub title: String,
    pub thread: Option<ThreadKey>,
    pub run: Option<String>,
    pub step: Option<String>,
    pub checkout: String,
    pub asked_at: i64,
}

impl Waiting {
    pub(super) fn prompt_id(thread: &ThreadKey, request: &str) -> Result<String> {
        super::stamp(&(thread, request))
    }

    pub(super) fn run(run: &factory::Run, app: Option<(&str, &factory::app::Job)>) -> Option<Self> {
        let ask = run.ask.as_ref()?;
        let checkout = run
            .origin_thread
            .as_ref()
            .map(|t| t.cwd.clone())
            .or_else(|| {
                app.and_then(|(_, j)| j.command_dir.as_ref())
                    .map(|p| p.to_string_lossy().into_owned())
            })
            .or_else(|| run.worktree.clone())
            .unwrap_or_else(|| run.root.clone());
        let title = app
            .and_then(|(_, job)| {
                job.factory
                    .steps
                    .iter()
                    .find(|t| t.id == ask.key.step && t.action == factory::app::Action::Review)
            })
            .map_or_else(|| ask.question.clone(), |t| t.text.clone());
        Some(Self {
            id: ask.key.to_string(),
            kind: Kind::Decision,
            from: app
                .map_or(run.setup.workflow.title.as_str(), |(name, _)| name)
                .to_owned(),
            title,
            thread: run.origin_thread.clone(),
            run: Some(run.id.clone()),
            step: Some(ask.key.step.clone()),
            checkout,
            asked_at: run.changed,
        })
    }

    pub(super) fn local(thread: ThreadKey, entry: &home::Thread) -> Result<Self> {
        let q = entry.question.as_ref();
        let prompt = q.and_then(|q| q.asks.prompt.as_ref().or(q.request.as_ref()));
        let permission = entry
            .pane
            .as_ref()
            .is_some_and(|p| if p.stream.is_empty() { crate::asks::permission(&p.id).is_some() }
                else { crate::sub::wire_pending(&p.stream).is_some_and(|q| q.permission) });
        Ok(Self {
            id: match prompt {
                Some(id) => Self::prompt_id(&thread, id)?,
                None => {
                    super::stamp(&(&thread, q.map(crate::sub::Question::key), entry.row.active))?
                }
            },
            kind: if permission {
                Kind::Permission
            } else {
                Kind::Question
            },
            from: thread.agent.clone(),
            title: entry
                .row
                .asks
                .clone()
                .unwrap_or_else(|| "Waiting on you".into()),
            checkout: thread.cwd.clone(),
            thread: Some(thread),
            run: None,
            step: None,
            asked_at: entry.row.since.unwrap_or(entry.row.active),
        })
    }
}

#[test]
fn prompt_ids_are_unique_to_the_thread_and_owning_host() -> Result<()> {
    let mut thread = ThreadKey { agent: "codex".into(), cwd: "@one//srv/shop".into(), id: "c1".into() };
    let first = Waiting::prompt_id(&thread, "1")?;
    assert_eq!(first, Waiting::prompt_id(&thread, "1")?);
    assert_ne!(first, Waiting::prompt_id(&thread, "2")?);
    thread.id = "c2".into();
    assert_ne!(first, Waiting::prompt_id(&thread, "1")?);
    thread.id = "c1".into();
    thread.cwd = "@two//srv/shop".into();
    assert_ne!(first, Waiting::prompt_id(&thread, "1")?);
    Ok(())
}

impl Backend {
    pub fn inbox(&mut self) -> Result<Vec<Waiting>> {
        if !side::enabled() {
            return Err("Turn on New layout first.".into());
        }
        Ok(self.catalog(side::Group::Project)?.waiting)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    AddTask { what: String },
    TakeTask { n: u32, target: super::PaneTarget },
    Done { n: u32, result: String },
    ReopenTask { n: u32 },
}
impl Edit {
    pub(super) fn apply(self, root: &std::path::Path) -> Result<()> {
        use super::workspace::Action;
        let action = match self {
            Self::AddTask { what } => Action::AddTask { what },
            Self::TakeTask { n, target } => Action::TakeTask { n, target },
            Self::Done { n, result } => Action::Done { n, result },
            Self::ReopenTask { n } => Action::ReopenTask { n },
        };
        action.execute(root)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Group {
    #[serde(rename = "Waiting on you")]
    Waiting,
    Working,
    #[serde(rename = "To do")]
    Todo,
    Done,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Task {
    #[serde(flatten)]
    pub task: crate::board::Task,
    pub group: Group,
    pub thread: Option<ThreadKey>,
    pub run: Option<String>,
}

impl Backend {
    pub fn tasks(&mut self, checkout: &str) -> Result<Vec<Task>> {
        let dir = self.checkout_dir(checkout)?;
        let tasks =
            crate::board::checked(&crate::board::file(dir.to_str().ok_or("Invalid checkout")?))?;
        if tasks.is_empty() {
            return Ok(vec![]);
        }
        let waiting = self.inbox()?;
        let mut rows = Vec::new();
        for task in tasks {
            let thread = task
                .attempts
                .last()
                .and_then(|a| {
                    Some(ThreadKey {
                        agent: a.agent.clone(),
                        id: a.thread.clone()?,
                        cwd: checkout.into(),
                    })
                })
                .filter(|_| !task.by.is_empty());
            let ask = thread
                .as_ref()
                .and_then(|t| waiting.iter().find(|q| q.thread.as_ref() == Some(t)));
            let group = if task.done {
                Group::Done
            } else if ask.is_some() {
                Group::Waiting
            } else if !task.by.is_empty() {
                Group::Working
            } else {
                Group::Todo
            };
            rows.push(Task {
                task,
                group,
                thread,
                run: ask.and_then(|q| q.run.clone()),
            });
        }
        rows.sort_by_key(|r| r.group);
        Ok(rows)
    }
}
