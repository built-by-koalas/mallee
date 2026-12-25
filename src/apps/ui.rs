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
pub struct History {
    pub id: String,
    pub title: String,
    pub status: String,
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
                    let run = job.run;
                    History {
                        id: run.id,
                        title: job.factory.title,
                        status: job.events.last().cloned().unwrap_or_default(),
                        events: job.events,
                        artifacts: job.artifacts,
                        active: !run.state.over(),
                        decisions: run
                            .answered
                            .iter()
                            .map(|a| format!("{} · {:?} · {}", a.title, a.pick, a.reason))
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
