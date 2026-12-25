//! A shared draft has its own revision and never writes over the original app folder.
use super::*;
use crate::factory::{Pick, Screen, app::Action as Step};
const BLANK: &str = "version = 1\nid = \"my-app\"\nname = \"My app\"\nentry = \"home\"\npermissions = [\"records\"]\nfactories = []\npages = [{id=\"home\",title=\"Home\",fields=[\"notes\"]}]\n";
const STARTER: &str = include_str!("../../examples/apps/brief/mallee.toml");
pub const GUIDE: &str = "Use mallee apps draft to read the shared draft JSON. Edit only its source (TOML). Pipe the complete TOML to mallee apps save REVISION. On conflict, re-read and reconcile. Do not install or run live work. Version 1 uses id, name, entry, permissions (records and factories, plus claude for agent calls), pages and factories. Pages have id, title, fields, actions (factory IDs) and layout (list, board, timeline, evidence). Factories have id, title, retries (0-2), steps. Each step has id, title, owner, action (compose, require, worker for external submission, claude for autonomous text generation, review), text, optional back (earlier step id). Use lowercase IDs. Include factories = [] if none. Compose uses {title}, {source}, {previous}, {feedback}.";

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
#[derive(Deserialize, Debug)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Blank,
    Starter,
    Open { id: String },
    Save { source: String },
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
        View::of(&m, state)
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
