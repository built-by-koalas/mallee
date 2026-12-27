//! A shared draft has its own revision and never writes over the original app folder.
use super::*;
mod steps;
use crate::factory::{Pick, Screen, app::Action as Step};
pub use steps::{Field, Spot, StepKind};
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problems: Option<Vec<Problem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uninstalled: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Problem {
    pub step: String,
    pub field: String,
    pub words: String,
}

// Keep the undo texts out of API replies. The flattened shape reads pre-layout drafts.
#[derive(Serialize, Deserialize, Default)]
struct Saved {
    #[serde(flatten)]
    draft: Draft,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    undo: Vec<String>,
}

impl Draft {
    fn assign(&mut self, factory: &str, step: &str, agent: Step) -> Result<()> {
        let mut m = Manifest::parse(&self.source)?;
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
        let mut doc = self.source.parse::<toml_edit::DocumentMut>().map_err(err)?;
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
        self.source = doc.to_string();
        Manifest::parse(&self.source)?;
        Ok(())
    }

    fn describe(&mut self, count: usize) {
        self.undo_count = Some(count);
        let mut problems = Vec::new();
        if let Err(error) = Manifest::parse(&self.source) {
            if let Ok(m) = toml::from_str::<Manifest>(&self.source) {
                for f in m.factories {
                    let mut prior = Vec::new();
                    for step in f.steps {
                        let mut issue = |field: &str, words: &str| {
                            problems.push(Problem {
                                step: step.id.clone(),
                                field: field.into(),
                                words: words.into(),
                            })
                        };
                        if !label(&step.title) {
                            issue("name", "Give this step a name.")
                        }
                        if !label(&step.owner) {
                            issue("owner", "Give this step an owner.")
                        }
                        if step.text.trim().is_empty() {
                            issue("text", "Fill in this step.")
                        }
                        if step.back.as_ref().is_some_and(|b| !prior.contains(b)) {
                            issue(
                                "back",
                                &format!("{} needs to go back to an earlier step.", step.title),
                            )
                        }
                        prior.push(step.id);
                    }
                }
            }
            if problems.is_empty() {
                problems.push(Problem {
                    step: String::new(),
                    field: "source".into(),
                    words: error,
                });
            }
        }
        self.problems = Some(problems);
    }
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
            problems: None,
            undo_count: None,
            uninstalled: vec![],
            notes: vec![],
        }
    }
}
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    AddStep {
        factory: String,
        kind: StepKind,
        at: Spot,
    },
    MoveStep {
        factory: String,
        step: String,
        at: Spot,
    },
    RemoveStep {
        factory: String,
        step: String,
    },
    SetStep {
        factory: String,
        step: String,
        field: Field,
        value: String,
    },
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
    Import {
        source: String,
    },
    Save {
        source: String,
    },
    Undo,
    Install,
}

impl Edit {
    pub fn from_folder(folder: &Path) -> Result<Self> {
        let (_, source, _) = inspect(folder)?;
        Ok(Self::Import { source })
    }
}

impl Draft {
    // Invalid fields must stay editable, but only validated manifests can run.
    pub fn editable(&self) -> Result<Manifest> {
        if self.problems.is_some()
            && let Ok(m) = toml::from_str::<Manifest>(&self.source)
        {
            return Ok(m);
        }
        self.preview()
    }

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
                    if job.agent().is_some_and(|t| t.action == Step::Command) {
                        job.command_result(
                            !fail,
                            if fail {
                                "Simulated failure"
                            } else {
                                "Simulated success"
                            },
                        )?;
                        continue;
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

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct Installing {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
    pub reordered: Vec<String>,
    pub may_run: Vec<String>,
    pub may_use: Vec<String>,
    pub new_permissions: Vec<Permission>,
    pub running: u32,
}

impl Registry {
    pub fn installing(&mut self, revision: u64) -> Result<Installing> {
        if !crate::api::side::enabled() {
            return Err("Enable New layout first.".into());
        }
        let d = self.draft(None)?;
        if revision != d.revision {
            return Err("Draft changed in another window. Reload before saving.".into());
        }
        let app = Manifest::parse(&d.source)?;
        let mut summary = Installing::default();
        let old = if d.base.as_ref() == Some(&app.id) {
            let current: String = self
                .0
                .query_row(
                    "SELECT source FROM apps WHERE installed AND id=?1",
                    [&app.id],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if current != d.original {
                return Err("Installed version changed. Reopen and reconcile.".into());
            }
            summary.running = self
                .read(&app.id)?
                .records
                .iter()
                .flat_map(|r| &r.runs)
                .filter(|job| !job.run.state.over())
                .count() as u32;
            Some(Manifest::parse(&current)?)
        } else {
            None
        };
        for p in &app.permissions {
            if !old.as_ref().is_some_and(|m| m.permissions.contains(p)) {
                summary.new_permissions.push(p.clone());
            }
        }
        for f in &app.factories {
            let before = old.iter().flat_map(|m| &m.factories).find(|v| v.id == f.id);
            let mut last = None;
            for s in &f.steps {
                if s.action == Step::Command {
                    summary.may_run.push(s.text.clone());
                }
                if let Some(provider) = s.action.provider()
                    && !summary.may_use.iter().any(|v| v == provider)
                {
                    summary.may_use.push(provider.into());
                }
                let previous =
                    before.and_then(|v| v.steps.iter().enumerate().find(|(_, t)| t.id == s.id));
                if let Some((index, t)) = previous {
                    if t != s {
                        summary.changed.push(s.title.clone());
                    }
                    if last.is_some_and(|n| index < n) {
                        summary.reordered.push(s.title.clone());
                    }
                    last = Some(index);
                } else {
                    summary.added.push(s.title.clone());
                }
            }
        }
        for f in old.iter().flat_map(|m| &m.factories) {
            let after = app.factories.iter().find(|v| v.id == f.id);
            for t in &f.steps {
                if !after.is_some_and(|v| v.steps.iter().any(|s| s.id == t.id)) {
                    summary.removed.push(t.title.clone());
                }
            }
        }
        Ok(summary)
    }

    pub fn draft(&mut self, edit: Option<(u64, Edit)>) -> Result<Draft> {
        self.0.execute_batch("CREATE TABLE IF NOT EXISTS app_draft (singleton INTEGER PRIMARY KEY CHECK(singleton=1), body TEXT NOT NULL)").map_err(err)?;
        let layout = crate::api::side::enabled();
        if layout {
            self.0.execute_batch("CREATE TABLE IF NOT EXISTS app_drafts (id TEXT PRIMARY KEY, body TEXT NOT NULL)").map_err(err)?;
        }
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
        let Saved {
            draft: mut d,
            mut undo,
        } = raw
            .map(|s| serde_json::from_str::<Saved>(&s))
            .transpose()
            .map_err(err)?
            .unwrap_or_default();
        if layout {
            if d.undo_count.is_none() && !d.previous.is_empty() {
                undo.push(d.previous.clone());
            }
            if edit.is_none() {
                d.describe(undo.len());
                d.uninstalled = tx.prepare("SELECT id FROM app_drafts EXCEPT SELECT id FROM apps ORDER BY id")
                    .map_err(err)?.query_map([], |row| row.get(0)).map_err(err)?
                    .collect::<rusqlite::Result<_>>().map_err(err)?;
                if d.base.is_none() && (d.source != BLANK || !undo.is_empty()) {
                    let id = d.editable()?.id;
                    if !d.uninstalled.contains(&id) { d.uninstalled.push(id); }
                }
            }
        } else {
            d.problems = None;
            d.undo_count = None;
        }
        let Some((rev, op)) = edit else { return Ok(d) };
        if d.revision != rev {
            return Err("Draft changed in another window. Reload before saving.".into());
        }
        let old = d.source.clone();
        let switching = matches!(op, Edit::Open { .. } | Edit::Import { .. } | Edit::Blank | Edit::Starter);
        let reset = switching || matches!(op, Edit::Install);
        let reverting = matches!(op, Edit::Undo);
        if layout && switching && !(d.base.is_none() && d.source == BLANK && undo.is_empty()) {
            let key = d.base.clone().unwrap_or(d.preview()?.id);
            tx.execute(
                "INSERT OR REPLACE INTO app_drafts VALUES(?1,?2)",
                params![
                    key,
                    serde_json::to_string(&Saved {
                        draft: d.clone(),
                        undo: std::mem::take(&mut undo)
                    })
                    .map_err(err)?
                ],
            )
            .map_err(err)?;
        }

        d.notes.clear();
        match op {
            Edit::AddStep { .. }
            | Edit::MoveStep { .. }
            | Edit::RemoveStep { .. }
            | Edit::SetStep { .. } => {
                if !layout {
                    return Err("Enable New layout first.".into());
                }
                d.change(&op)?;
                if d.source.len() > 1_048_576 {
                    return Err("Draft exceeds 1 MiB".into());
                }
            }
            Edit::Assign { .. } => d.change(&op)?,
            Edit::Import { source } => {
                if !layout {
                    return Err("Enable New layout first.".into());
                }
                if source.len() > 1_048_576 {
                    return Err("Draft exceeds 1 MiB".into());
                }
                let app = Manifest::parse(&source)?;
                let taken: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM apps WHERE id=?1 UNION ALL SELECT 1 FROM app_drafts WHERE id=?1)",
                    [&app.id], |row| row.get(0),
                ).map_err(err)?;
                if taken {
                    return Err("This ID already belongs to an app or draft. Open it to continue.".into());
                }
                d.source = source;
                d.base = None;
                d.original.clear();
                undo.clear();
            }
            Edit::Save { source } => {
                if source.len() > 1_048_576 {
                    return Err("Draft exceeds 1 MiB".into());
                }
                d.source = source;
            }
            Edit::Undo if layout => {
                d.source = undo.pop().ok_or("No earlier edit")?;
            }
            Edit::Undo => {
                if d.previous.is_empty() {
                    return Err("No earlier edit".into());
                }
                d.source = d.previous.clone();
            }
            Edit::Open { id } => {
                let cached: Option<String> = if layout {
                    tx.query_row("SELECT body FROM app_drafts WHERE id=?1", [&id], |r| {
                        r.get(0)
                    })
                    .optional()
                    .map_err(err)?
                } else {
                    None
                };
                if let Some(saved) = cached
                    .map(|raw| serde_json::from_str::<Saved>(&raw))
                    .transpose()
                    .map_err(err)?
                    && (saved.draft.base.is_none() || saved.draft.source != saved.draft.original)
                {
                    d = saved.draft;
                    d.revision = rev;
                    undo = saved.undo;
                } else {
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
            }
            Edit::Blank | Edit::Starter => {
                d.source = if matches!(op, Edit::Starter) {
                    STARTER
                } else {
                    BLANK
                }
                .into();
                if layout && matches!(op, Edit::Blank) {
                    let mut n = 1;
                    let mut id = String::from("my-app");
                    while tx.query_row("SELECT EXISTS(SELECT 1 FROM apps WHERE id=?1 UNION ALL SELECT 1 FROM app_drafts WHERE id=?1)", [&id], |row| row.get::<_,bool>(0)).map_err(err)? {
                        n += 1;
                        id = format!("my-app-{n}");
                    }
                    d.source = BLANK.replace("my-app", &id);
                }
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
                if layout {
                    tx.execute("DELETE FROM app_drafts WHERE id=?1", [&app.id])
                        .map_err(err)?;
                }
                d.base = Some(app.id);
                d.original = d.source.clone();
            }
        }
        if layout {
            if reset && !switching {
                undo.clear();
            } else if !reset && !reverting && old != d.source {
                undo.push(old);
                if undo.len() > 50 {
                    undo.remove(0);
                }
            }
            d.previous = undo.last().cloned().unwrap_or_default();
            d.describe(undo.len());
        } else if old != d.source {
            d.previous = old;
            undo.clear();
        }
        if Manifest::parse(&d.source).is_ok() {
            d.good = d.source.clone();
        }
        d.revision += 1;
        let saved = Saved { draft: d, undo };
        tx.execute(
            "INSERT OR REPLACE INTO app_draft VALUES(1,?1)",
            [serde_json::to_string(&saved).map_err(err)?],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(saved.draft)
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
