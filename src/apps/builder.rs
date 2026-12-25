//! A shared draft has its own revision and never writes over the original app folder.
use super::*;
use crate::factory::{Pick, Screen, app::Action as Step};
const BLANK: &str = "version = 1\nid = \"my-app\"\nname = \"My app\"\nentry = \"home\"\npermissions = [\"records\"]\nfactories = []\npages = [{id=\"home\",title=\"Home\",fields=[\"notes\"]}]\n";
const STARTER: &str = include_str!("../../examples/apps/brief/mallee.toml");
pub const GUIDE: &str = "Use mallee apps draft to read the shared draft JSON. Edit only its source (TOML). Pipe the complete TOML to mallee apps save REVISION. On conflict, re-read and reconcile. Do not install or run live work. Version 1 uses id, name, entry, permissions (records and factories, plus the matching permission for each provider), pages and factories. Pages have id, title, fields, actions (factory IDs) and layout (list, board, timeline, evidence). Factories have id, title, retries (0-2), steps. Each step has id, title, owner, action (compose, require, worker for external submission, claude/codex/pi for automatic text generation, review), text, optional back (earlier step id). Use lowercase IDs. Include factories = [] if none. Compose uses {title}, {source}, {previous}, {feedback}.";

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Draft {
    pub revision: u64,
    pub source: String,
    pub previous: String,
    pub good: String,
    pub base: Option<String>,
    pub original: String,
}
impl Default for Draft {
    fn default() -> Self {
        Self {
            revision: 0,
            source: BLANK.into(),
            previous: String::new(),
            good: BLANK.into(),
            base: None,
            original: String::new(),
        }
    }
}
#[derive(Deserialize, Serialize, Debug)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Assign {
        factory: String,
        step: String,
        agent: Step,
    },
    Blank,
    Starter,
    Open {
        id: String,
    },
    Save {
        source: String,
    },
    Undo,
    Install,
}

impl Draft {
    pub fn preview(&self) -> Result<Manifest> {
        Manifest::parse(&self.good)
    }
    pub fn simulate(&self, fail: bool) -> Result<View> {
        self.simulate_with(fail, Default::default())
    }
    pub fn simulate_with(
        &self,
        fail: bool,
        mut fields: std::collections::BTreeMap<String, String>,
    ) -> Result<View> {
        let m = self.preview()?;
        if fields.is_empty()
            && let Some(page) = m.pages.iter().find(|p| p.id == m.entry)
        {
            for name in &page.fields {
                fields.insert(name.clone(), format!("Sample {name}"));
            }
        }
        let state = self.simulated(&m, fail, fields)?;
        View::of(&m, state)
    }
    pub fn simulation(
        &self,
        fail: bool,
        fields: std::collections::BTreeMap<String, String>,
    ) -> Result<Snapshot> {
        let manifest = Manifest::parse(&self.source)?;
        self.simulated(&manifest, fail, fields)
    }
    fn simulated(
        &self,
        m: &Manifest,
        fail: bool,
        fields: std::collections::BTreeMap<String, String>,
    ) -> Result<Snapshot> {
        let mut state = Snapshot::default();
        if m.permissions.contains(&Permission::Records) {
            state.apply(
                &m,
                Action::Create {
                    id: "sample".into(),
                    title: "Sample topic".into(),
                    fields,
                },
            )?;
            for flow in &m.factories {
                let stamp = state.records[0].preview(flow)?;
                state.apply(
                    &m,
                    Action::Start {
                        origin_thread: None,
                        id: "sample".into(),
                        factory: flow.id.clone(),
                        stamp,
                        request: flow.id.clone(),
                    },
                )?;
                let job = state.records[0]
                    .runs
                    .last_mut()
                    .ok_or("Missing simulated job")?;
                for _ in 0..128 {
                    if let Some(q) = job.run.ask.clone() {
                        if !fail && q.options.iter().any(|o| o.pick == Pick::Approve) {
                            job.answer(&q.key, Pick::Approve, "Simulation", Screen::Terminal)?;
                            continue;
                        }
                        break;
                    }
                    if job.run.state.over() {
                        break;
                    }
                    let mut answer = format!("Simulated output\n{}", job.source);
                    if !fail {
                        for task in &flow.steps {
                            if task.action == Step::Require {
                                answer.push_str(&format!("\n{}", task.text));
                            }
                        }
                    }
                    job.submit(job.run.revision, answer)?;
                }
            }
        }
        Ok(state)
    }
}

impl Registry {
    pub fn draft(&mut self, edit: Option<(u64, Edit)>) -> Result<Draft> {
        self.0.execute_batch("CREATE TABLE IF NOT EXISTS app_draft (singleton INTEGER PRIMARY KEY CHECK(singleton=1), body TEXT NOT NULL)").map_err(err)?;
        let tx = self
            .0
            .transaction_with_behavior(if edit.is_some() {
                rusqlite::TransactionBehavior::Immediate
            } else {
                rusqlite::TransactionBehavior::Deferred
            })
            .map_err(err)?;
        let raw: Option<String> = tx
            .query_row("SELECT body FROM app_draft", [], |r| r.get(0))
            .optional()
            .map_err(err)?;
        let mut d: Draft = raw
            .map(|s| serde_json::from_str(&s))
            .transpose()
            .map_err(err)?
            .unwrap_or_default();
        let Some((rev, op)) = edit else { return Ok(d) };
        if d.revision != rev {
            return Err("Draft changed in another window. Reload before saving.".into());
        }
        let old = d.source.clone();
        match op {
            Edit::Assign {
                factory,
                step,
                agent,
            } => {
                let mut m = Manifest::parse(&d.source)?;
                let i = m
                    .factories
                    .iter()
                    .position(|f| f.id == factory)
                    .ok_or("Unknown factory")?;
                let j = m.factories[i]
                    .steps
                    .iter()
                    .position(|s| s.id == step)
                    .ok_or("Unknown step")?;
                let old = m.factories[i].steps[j].action;
                if !old.assignable() || !agent.assignable() {
                    return Err("Only worker steps can be assigned".into());
                }
                let mut doc = d.source.parse::<toml_edit::DocumentMut>().map_err(err)?;
                let action = &mut doc["factories"][i]["steps"][j]["action"];
                let decor = action.as_value().ok_or("Missing action")?.decor().clone();
                let mut value = toml_edit::Value::from(agent.provider().unwrap_or("worker"));
                *value.decor_mut() = decor;
                *action = toml_edit::Item::Value(value);
                if old != agent
                    && let Some(table) = doc["factories"][i]["steps"][j].as_table_like_mut()
                {
                    table.remove("model");
                }
                m.factories[i].steps[j].action = agent;
                let permissions = doc["permissions"]
                    .as_array_mut()
                    .ok_or("Missing permissions")?;
                if let Some(previous) = old.provider()
                    && !m
                        .factories
                        .iter()
                        .flat_map(|f| &f.steps)
                        .any(|s| s.action == old)
                {
                    permissions.retain(|p| p.as_str() != Some(previous));
                }
                if let Some(name) = agent.provider()
                    && !permissions.iter().any(|p| p.as_str() == Some(name))
                {
                    permissions.push(name);
                }
                d.source = doc.to_string();
                Manifest::parse(&d.source)?;
            }
            Edit::Save { source } => {
                if source.len() > 1_048_576 {
                    return Err("Draft exceeds 1 MiB".into());
                }
                d.source = source;
            }
            Edit::Undo => {
                if d.previous.is_empty() {
                    return Err("No earlier edit".into());
                }
                d.source = d.previous.clone();
            }
            Edit::Open { id } => {
                d.source = tx
                    .query_row(
                        "SELECT source FROM apps WHERE id=?1 AND installed",
                        [&id],
                        |r| r.get(0),
                    )
                    .map_err(err)?;
                d.base = Some(id);
                d.original = d.source.clone();
            }
            Edit::Blank | Edit::Starter => {
                d.source = if matches!(op, Edit::Starter) {
                    STARTER
                } else {
                    BLANK
                }
                .into();
                d.base = None;
                d.original.clear();
            }
            Edit::Install => {
                let app = Manifest::parse(&d.source)?;
                if d.base.as_ref() == Some(&app.id) {
                    if tx
                        .execute(
                            "UPDATE apps SET source=?1 WHERE id=?2 AND source=?3 AND installed",
                            params![d.source, app.id, d.original],
                        )
                        .map_err(err)?
                        != 1
                    {
                        return Err("Installed version changed. Reopen and reconcile.".into());
                    }
                } else {
                    let changed = tx
                        .execute(
                            "INSERT OR IGNORE INTO apps VALUES(?1,?2,?3,1)",
                            params![app.id, format!("builder:{}", app.id), d.source],
                        )
                        .map_err(err)?;
                    if changed != 1 {
                        return Err(
                            "ID already in use. Open that app to edit it, or choose another ID."
                                .into(),
                        );
                    }
                }
                d.base = Some(app.id);
                d.original = d.source.clone();
            }
        }
        if old != d.source {
            d.previous = old;
        }
        if Manifest::parse(&d.source).is_ok() {
            d.good = d.source.clone();
        }
        d.revision += 1;
        tx.execute(
            "INSERT OR REPLACE INTO app_draft VALUES(1,?1)",
            [serde_json::to_string(&d).map_err(err)?],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(d)
    }
}

#[test]
fn simulated_edits_never_touch_installed_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = Registry::at(&dir.path().join("db")).unwrap();
    let d = r.draft(Some((0, Edit::Starter))).unwrap();
    let view = d.simulate(false).unwrap();
    let h = &view.rows[0].history[0];
    assert_eq!(h.status, "Completed");
    assert!(h.stages.iter().all(|s| s.passed));
    assert_eq!(h.producers[&0], "Writer");
    let paused = d.simulate(true).unwrap();
    let run = &paused.rows[0].history[0];
    assert!(run.question.is_some());
    assert_eq!(run.stages.iter().filter(|s| s.current).count(), 1);
    assert_eq!(run.status, "Needs you");
    let custom = d
        .simulate_with(
            false,
            std::collections::BTreeMap::from([("notes".into(), "First meeting".into())]),
        )
        .unwrap();
    assert!(custom.rows[0].history[0].artifacts[0].contains("First meeting"));
    let d = r.draft(Some((1, Edit::Install))).unwrap();
    let bad = r
        .draft(Some((
            2,
            Edit::Save {
                source: d.source.replace("summarize\"]", "missing\"]"),
            },
        )))
        .unwrap();
    assert_ne!(bad.good, bad.source);
    assert_eq!(bad.good, d.source);
    assert!(r.draft(Some((2, Edit::Undo))).is_err());
    assert!(r.draft(Some((3, Edit::Install))).is_err());
    assert_eq!(r.draft(Some((3, Edit::Undo))).unwrap().source, d.source);
    assert!(r.read("brief").unwrap().records.is_empty());
}

#[test]
fn assignment_keeps_roles_and_human_gates() {
    let dir = tempfile::tempdir().unwrap();
    let mut reg = Registry::at(&dir.path().join("db")).unwrap();
    let source = include_str!("../../examples/apps/gatherly/mallee.toml").to_owned();
    reg.draft(Some((
        0,
        Edit::Save {
            source: source.clone(),
        },
    )))
    .unwrap();
    let route = |id: &str, agent| Edit::Assign {
        factory: "announce".into(),
        step: id.into(),
        agent,
    };
    for id in ["check", "approve"] {
        assert!(reg.draft(Some((1, route(id, Step::Codex)))).is_err());
    }
    let d = reg.draft(Some((1, route("edit", Step::Codex)))).unwrap();
    let m = d.preview().unwrap();
    assert!(
        m.permissions.contains(&Permission::Claude) && m.permissions.contains(&Permission::Codex)
    );
    assert_eq!(m.factories[0].steps[1].owner, "Editor");
    assert_eq!(m.factories[0].steps[0].action, Step::Claude);
    assert_eq!(m.factories[0].steps[1].action, Step::Codex);
    assert!(reg.draft(Some((1, route("draft", Step::Pi)))).is_err());
    let d = reg.draft(Some((2, route("draft", Step::Pi)))).unwrap();
    assert!(
        !d.preview()
            .unwrap()
            .permissions
            .contains(&Permission::Claude)
    );
    assert_eq!(
        d.simulate(false).unwrap().rows[0].history[0].stages[0].provider,
        Some("pi")
    );
    assert!(reg.list().unwrap().is_empty());
}

#[cfg(test)]
pub(crate) const GRAPH: &str = r#"
version=2
id="repair"
name="Repair"
entry="tasks"
permissions=["records","factories"]
pages=[{id="tasks",title="Tasks",fields=["goal"],actions=["work"]}]
[[factories]]
id="work"
title="Repair"
retries=1
steps=[
{id="fix",title="Fix",owner="Writer",action="worker",text="Make a change",route={after=[]}},
{id="tests",title="Tests",owner="Tester",action="worker",text="Test",route={after=["fix"],input="fix"}},
{id="review",title="Review",owner="Reviewer",action="worker",text="Inspect",route={after=["fix"],input="fix"}},
{id="approve",title="Approve",owner="You",action="review",text="Keep?",back="fix",route={after=["tests","review"],input="fix"}}
]
"#;

#[test]
fn versioned_graph_validation() {
    for src in [
        STARTER.to_owned(),
        GRAPH.to_owned(),
        GRAPH
            .replace("repair", "gatherly")
            .replace("Repair", "Gatherly"),
    ] {
        let m = Manifest::parse(&src).unwrap();
        Manifest::parse(&toml::to_string(&m).unwrap()).unwrap();
    }
    for (a, b) in [
        ("version=2", "version=1"),
        ("id=\"tests\"", "id=\"fix\""),
        ("after=[\"fix\"]", "after=[\"review\"]"),
        ("input=\"fix\"", "input=\"unknown\""),
        ("back=\"fix\"", "back=\"deleted\""),
        ("action=\"worker\"", "action=\"claude\""),
        ("after=[\"tests\",\"review\"]", "after=[]"),
    ] {
        assert!(Manifest::parse(&GRAPH.replace(a, b)).is_err(), "{b}");
    }
}
