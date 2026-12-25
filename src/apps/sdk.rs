//! Host-side SDK. Clients receive a scoped snapshot and send typed actions, never SQL or executable code.
use super::*;
use crate::factory::{
    self,
    app::{Factory, Job},
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub version: u64,
    pub title: String,
    pub fields: BTreeMap<String, String>,
    pub runs: Vec<Job>,
    #[serde(default)]
    pub linked: Vec<RepositoryRun>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Create {
        id: String,
        title: String,
        fields: BTreeMap<String, String>,
    },
    Update {
        id: String,
        version: u64,
        title: String,
        fields: BTreeMap<String, String>,
    },
    Start {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin_thread: Option<crate::api::ThreadKey>,
        id: String,
        factory: String,
        stamp: String,
        request: String,
    },
    Submit {
        id: String,
        run: String,
        revision: u64,
        output: String,
    },
    SaveApproved {
        id: String,
        key: factory::AskKey,
        field: String,
    },
    Agent {
        id: String,
        target: factory::app::Target,
        command: factory::app::Control,
    },
    Worker {
        id: String,
        run: String,
        step: String,
        attempt: u32,
        command: factory::app::WorkerAction,
    },
    Stop {
        id: String,
        run: String,
    },
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct Snapshot {
    pub records: Vec<Record>,
    pub revision: u64,
}

impl Record {
    pub fn preview(&self, f: &Factory) -> Result<String> {
        Ok(crate::notes::hash(
            &serde_json::to_vec(&(&self.id, self.version, &self.title, &self.fields, f))
                .map_err(err)?,
        ))
    }
}

impl Snapshot {
    fn start_in(&mut self, m:&Manifest, action:Action, dir:Option<PathBuf>) -> Result<()> {
        let Action::Start{request,..} = &action else {return Err("Expected start".into())};
        let key = request.clone();
        let existing = self.jobs().any(|j|j.request == key);
        self.apply(m,action)?;
        let job = self.records.iter_mut().flat_map(|r|&mut r.runs).find(|j|j.request==key).ok_or("Missing run")?;
        if existing && job.command_dir != dir { return Err("Request ID already used".into()); }
        job.command_dir = dir;
        Ok(())
    }

    pub fn apply(&mut self, m: &Manifest, action: Action) -> Result<()> {
        if !m.permissions.contains(&Permission::Records) {
            return Err("Records permission required".into());
        }
        match action {
            Action::Create { id, title, fields }
            | Action::Update {
                id, title, fields, ..
            } if !identifier(&id)
                || !label(&title)
                || fields.len() > 32
                || fields.iter().any(|(k, v)| {
                    !identifier(k)
                        || v.len() > 8192
                        || v.contains(|c: char| c.is_control() && c != '\n' && c != '\t')
                }) =>
            {
                return Err("Invalid record fields".into());
            }
            Action::Create { id, title, fields } => {
                if self.records.iter().any(|r| r.id == id) {
                    return Err("Record already exists".into());
                }
                self.records.push(Record {
                    id,
                    title,
                    fields,
                    version: 1,
                    runs: vec![],
                    linked: vec![],
                });
            }
            Action::Update {
                id,
                version,
                title,
                fields,
            } => {
                let r = self.record(&id)?;
                if r.version != version {
                    return Err("Record changed. Refresh before saving.".into());
                }
                if r.runs.iter().any(|j| !j.run.state.over()) {
                    return Err("Stop the pending run before changing its input".into());
                }
                r.title = title;
                r.fields = fields;
                r.version += 1;
            }
            Action::Start {
                origin_thread,
                id,
                factory,
                stamp,
                request,
            } => {
                if !m.permissions.contains(&Permission::Factories) || !identifier(&request) {
                    return Err("Factory permission and a request ID required".into());
                }
                for record in &self.records {
                    if let Some(job) = record.runs.iter().find(|j| j.request == request) {
                        return if record.id == id && job.factory.id == factory && job.stamp == stamp && job.run.origin_thread == origin_thread
                        {
                            Ok(())
                        } else {
                            Err("Request ID already used".into())
                        };
                    }
                }
                let f = m
                    .factories
                    .iter()
                    .find(|f| f.id == factory)
                    .ok_or("Unknown factory")?;
                let r = self.record(&id)?;
                if r.preview(f)? != stamp {
                    return Err("Preview changed. Review again.".into());
                }
                let source = r
                    .fields
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                let mut job = Job::new(
                    &m.id,
                    f.clone(),
                    r.title.clone(),
                    source,
                    stamp,
                    request,
                )?;
                job.run.origin_thread = origin_thread;
                r.runs.push(job);
            }
            Action::Submit {
                id,
                run,
                revision,
                output,
            } => {
                if !m.permissions.contains(&Permission::Factories) {
                    return Err("Factory permission required".into());
                }
                let job = self
                    .record(&id)?
                    .runs
                    .iter_mut()
                    .find(|j| j.run.id == run)
                    .ok_or("Unknown run")?;
                if job.factory.steps[0].route.is_some() {
                    return Err("Specify the graph step and attempt".into());
                }
                if job.agent().is_some() {
                    return Err("An automatic agent owns this step".into());
                }
                job.submit(revision, output)?;
            }
            Action::SaveApproved { id, key, field } => {
                if !m.permissions.contains(&Permission::Factories)
                    || !m.pages.iter().any(|p| p.fields.contains(&field))
                {
                    return Err("Expected a declared record field and factory permission".into());
                }
                let record = self.record(&id)?;
                let job = record
                    .runs
                    .iter()
                    .find(|j| j.run.id == key.run)
                    .ok_or("Unknown run")?;
                let last = job.factory.steps.last().ok_or("Missing step")?;
                if !matches!(job.run.state, factory::RunState::Finished { .. })
                    || last.id != key.step
                    || last.action != factory::app::Action::Review
                    || !job
                        .run
                        .answered
                        .last()
                        .is_some_and(|a| a.key == key && a.pick == factory::Pick::Approve)
                    || record.preview(&job.factory)? != job.stamp
                    || record.runs.iter().any(|j| !j.run.state.over())
                {
                    return Err("Expected current final approval for this record".into());
                }
                let text = job.input(job.factory.steps.len() - 1).clone();
                if text.len() > 8192
                    || text.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t'))
                    || (record.fields.len() >= 32 && !record.fields.contains_key(&field))
                {
                    return Err("Approved text exceeds record limits".into());
                }
                record.fields.insert(field, text);
                record.version += 1;
            }
            Action::Agent {
                id,
                target,
                command,
            } => {
                let job = self
                    .record(&id)?
                    .runs
                    .iter_mut()
                    .find(|j| j.run.id == target.run)
                    .ok_or("Unknown run")?;
                if !m.permissions.contains(&Permission::Factories) {
                    return Err("Factory permission required".into());
                }
                job.control(&target, command)?;
            }
            Action::Worker {
                id,
                run,
                step,
                attempt,
                command,
            } => {
                if !m.permissions.contains(&Permission::Factories) {
                    return Err("Factory permission required".into());
                }
                self.record(&id)?
                    .runs
                    .iter_mut()
                    .find(|j| j.run.id == run)
                    .ok_or("Unknown run")?
                    .worker(&step, attempt, command)?;
            }
            Action::Stop { id, run } => {
                if !m.permissions.contains(&Permission::Factories) {
                    return Err("Factory permission required".into());
                }
                self.record(&id)?
                    .runs
                    .iter_mut()
                    .find(|j| j.run.id == run)
                    .ok_or("Unknown run")?
                    .stop()?;
            }
        }
        self.revision += 1;
        Ok(())
    }
    fn record(&mut self, id: &str) -> Result<&mut Record> {
        self.records
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| "No such record in this app".into())
    }
    fn jobs(&self) -> impl Iterator<Item = &Job> {
        self.records.iter().flat_map(|r| &r.runs)
    }
}

impl Registry {
    fn load(db: &Connection, id: &str) -> Result<(Manifest, Snapshot)> {
        let (source,data):(String,Option<String>)=db.query_row("SELECT source,data FROM apps LEFT JOIN app_data USING (id) WHERE id=?1 AND installed",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(err)?.ok_or("App unavailable")?;
        let m = Manifest::parse(&source)?;
        if !m.permissions.contains(&Permission::Records) {
            return Ok((m, Snapshot::default()));
        }
        let snap: Snapshot = data
            .map(|s| serde_json::from_str(&s))
            .transpose()
            .map_err(err)?
            .unwrap_or_default();

        Ok((m, snap))
    }
    pub(crate) fn installed(&mut self) -> Result<Vec<(Manifest, Snapshot)>> {
        let tx = self.0.transaction().map_err(err)?;
        let mut q = tx
            .prepare("SELECT id FROM apps WHERE installed ORDER BY id")
            .map_err(err)?;
        q.query_map([], |r| r.get::<_, String>(0))
            .map_err(err)?
            .map(|id| {
                let (m, mut s) = Self::load(&tx, &id.map_err(err)?)?;
                if !m.permissions.contains(&Permission::Engineering) {
                    for r in &mut s.records {
                        r.linked.clear()
                    }
                }
                Ok((m, s))
            })
            .collect()
    }
    pub fn preview(&mut self, app: &str, record: &str, factory: &str) -> Result<String> {
        let (m, s) = self.access(app, None)?;
        let f = m
            .factories
            .iter()
            .find(|f| f.id == factory)
            .ok_or("Unknown factory")?;
        s.records
            .iter()
            .find(|r| r.id == record)
            .ok_or("Unknown record")?
            .preview(f)
    }
    fn access(&mut self, id: &str, change: Option<Change>) -> Result<(Manifest, Snapshot)> {
        let tx = self
            .0
            .transaction_with_behavior(if change.is_some() {
                rusqlite::TransactionBehavior::Immediate
            } else {
                rusqlite::TransactionBehavior::Deferred
            })
            .map_err(err)?;
        let (m, mut snap) = Self::load(&tx, id)?;
        if !m.permissions.contains(&Permission::Records) {
            return Err("Records permission required".into());
        }
        if let Some(change) = change {
            let before: std::collections::HashSet<_> = snap
                .jobs()
                .flat_map(|j| j.launches().into_iter().map(|(_,token)| (j.run.id.clone(), token)))
                .collect();
            let mut failure = None;
            match change {
                Change::Finish(run, revision, result) => {
                    let job = snap
                        .records
                        .iter_mut()
                        .flat_map(|r| &mut r.runs)
                        .find(|j| j.run.id == run)
                        .ok_or("Unknown run")?;
                    job.select_launch(revision)?;
                    if !permitted(&m, job) {
                        return Err("Agent step changed".into());
                    }
                    // A later compose step can fail after submit has advanced this run.
                    let saved = job.clone();
                    if let Err(e) = result.and_then(|output|match output {
                        Outcome::Text(text)=>job.submit(job.run.revision,text),
                        Outcome::Command(ok,line)=>job.command_result(ok,&line),
                    }) {
                        *job = saved;
                        job.events.push(format!(
                            "Agent failed · {e} · mallee apps resume {id} {run}"
                        ));
                        job.run.revision += 1;
                        failure = Some(e);
                    }
                    snap.revision += 1;
                }
                Change::Attach(record, link) => {
                    if !m.permissions.contains(&Permission::Engineering) {
                        return Err("Engineering permission required".into());
                    }
                    let r = snap.record(&record)?;
                    if !r
                        .linked
                        .iter()
                        .any(|l| l.id == link.id && l.folder == link.folder)
                    {
                        r.linked.push(link);
                        snap.revision += 1;
                    }
                }
                Change::NewTask { expected, factory, words, request, origin_thread, dir } => {
                    // The manifest can change after the card is drawn. Check it again under the write lock.
                    if crate::api::stamp(&m)? != expected {
                        return Err("The app changed. Review it again.".into());
                    }
                    let id = format!("task-{}", crate::notes::hash(request.as_bytes()));
                    let fields = BTreeMap::from([("goal".into(), words.clone())]);
                    let title = words.split_whitespace().collect::<Vec<_>>().join(" ");
                    let title = title
                        .chars()
                        .scan(0, |len, c| {
                            *len += c.len_utf8();
                            (*len <= 160).then_some(c)
                        })
                        .collect::<String>();
                    if let Some(previous) = snap.records.iter().find(|r| r.id == id) {
                        if previous.fields != fields || !previous.runs.iter().any(|j| j.request == request) {
                            return Err("Request ID already used".into());
                        }
                    } else {
                        snap.apply(&m, Action::Create { id: id.clone(), title, fields })?;
                    }
                    let flow = m.factories.iter().find(|f| f.id == factory).ok_or("Unknown app workflow")?;
                    let stamp = snap.record(&id)?.preview(flow)?;
                    snap.start_in(&m, Action::Start { id, factory, stamp, request, origin_thread }, dir)?;
                }
                Change::StartRecord(action,dir) => snap.start_in(&m,action,dir)?,
                Change::Act(action, expected) => {
                    if let Action::Start{factory,..} = &action
                        && m.factories.iter().filter(|f|f.id==*factory).flat_map(|f|&f.steps).any(|s|s.action==factory::app::Action::Command) {
                        return Err("Review the commands and project on the start card first.".into());
                    }
                    if let Some((run, revision)) = expected
                        && !snap.jobs().any(|j| j.run.id == run && j.run.revision == revision)
                    {
                        return Err("The run changed. Look again.".into());
                    }
                    snap.apply(&m, action)?;
                }
                Change::Answer(key, pick, reason, screen) => {
                    if !m.permissions.contains(&Permission::Factories)
                        || crate::mux::factory_run().is_some()
                    {
                        return Err("Only the person can decide".into());
                    }
                    let job = snap
                        .records
                        .iter_mut()
                        .flat_map(|r| &mut r.runs)
                        .find(|j| j.run.id == key.run)
                        .ok_or("Unknown run")?;
                    job.answer(&key, pick, &reason, screen)?;
                    snap.revision += 1;
                }
            }
            let mut next = vec![];
            for job in snap.records.iter_mut().flat_map(|r| &mut r.runs) {
                job.refresh_drivers()?;
                let mut denied = false;
                for (task,token) in job.launches() {
                    let key = (job.run.id.clone(),token);
                    if before.contains(&key) { continue }
                    if allowed(&m, task) {
                        next.push(key);
                    } else {
                        denied = true;
                    }
                }
                if denied {
                    job.events.push("Agent permission removed · restore permission to resume".into());
                }
            }
            tx.execute(
                "INSERT OR REPLACE INTO app_data(id,data) VALUES(?1,?2)",
                params![id, serde_json::to_string(&snap).map_err(err)?],
            )
            .map_err(err)?;
            tx.commit().map_err(err)?;
            if let Some(error) = failure {
                return Err(error);
            }
            let mut failed = None;
            for (run, token) in next {
                if let Err(e) = agent::launch(id, &run, token) {
                    if let Err(error) = self.finish(id, run, token, Err(e)) {
                        failed = Some(error);
                    }
                }
            }
            if let Some(e) = failed { return Err(e) }
        }
        if !m.permissions.contains(&Permission::Engineering) {
            for r in &mut snap.records {
                r.linked.clear();
            }
        }
        Ok((m, snap))
    }
    pub(super) fn pending(&mut self, app: &str, run: &str, revision: u64) -> Result<Job> {
        let (m, snap) = self.access(app, None)?;
        let mut job = snap.records.into_iter().flat_map(|r| r.runs)
            .find(|j| j.run.id == run).ok_or("Agent step changed")?;
        job.select_launch(revision)?;
        if !permitted(&m, &job) {
            return Err("Agent permission required".into());
        }
        Ok(job)
    }
    pub(super) fn finish(
        &mut self,
        app: &str,
        run: String,
        revision: u64,
        result: Result<Outcome>,
    ) -> Result<()> {
        self.access(app, Some(Change::Finish(run, revision, result)))?;
        Ok(())
    }
    pub fn attach(&mut self, app: &str, record: &str, folder: &Path, id: String) -> Result<()> {
        if id.len() != 8 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Expected a repository run ID".into());
        }
        let link = RepositoryRun {
            folder: folder.canonicalize().map_err(err)?,
            id,
        };
        link.work()?;
        self.access(app, Some(Change::Attach(record.into(), link)))?;
        Ok(())
    }
    pub(crate) fn start_record(&mut self,app:&str,action:Action,dir:Option<PathBuf>) -> Result<Snapshot> {
        Ok(self.access(app,Some(Change::StartRecord(action,dir)))?.1)
    }
    pub(crate) fn start_task(
        &mut self,
        app: &str,
        expected: String,
        factory: String,
        words: String,
        request: String,
        origin_thread: Option<crate::api::ThreadKey>,
        dir: Option<PathBuf>,
    ) -> Result<Snapshot> {
        Ok(self.access(app, Some(Change::NewTask { expected, factory, words, request, origin_thread, dir }))?.1)
    }
    pub fn read(&mut self, id: &str) -> Result<Snapshot> {
        Ok(self.access(id, None)?.1)
    }
    pub fn act(&mut self, id: &str, action: Action) -> Result<Snapshot> {
        Ok(self.access(id, Some(Change::Act(action, None)))?.1)
    }
    pub(crate) fn act_at(&mut self, id: &str, action: Action, run: String, revision: u64) -> Result<()> {
        self.access(id, Some(Change::Act(action, Some((run, revision)))))?;
        Ok(())
    }
    pub fn waiting(&mut self) -> Result<Vec<factory::Run>> {
        let mut runs = vec![];
        for m in self.list()? {
            if m.permissions.contains(&Permission::Factories) {
                let snap = self.read(&m.id)?;
                runs.extend(
                    snap.jobs()
                        .filter(|j| j.run.ask.is_some())
                        .map(|j| j.run.clone()),
                );
            }
        }
        Ok(runs)
    }
    pub(crate) fn show(&mut self, app: &str, id: &str) -> Result<factory::Run> {
        self.read(app)?
            .jobs()
            .find(|j| j.run.id == id)
            .map(|j| j.run.clone())
            .ok_or_else(|| "Run unavailable".into())
    }
    pub(crate) fn answer(
        &mut self,
        app: &str,
        key: &factory::AskKey,
        pick: factory::Pick,
        reason: &str,
        screen: factory::Screen,
    ) -> Result<factory::Run> {
        self.access(
            app,
            Some(Change::Answer(key.clone(), pick, reason.into(), screen)),
        )?
        .1
        .jobs()
        .find(|j| j.run.id == key.run)
        .map(|j| j.run.clone())
        .ok_or_else(|| "Run unavailable".into())
    }
}
fn permitted(m: &Manifest, job: &Job) -> bool {
    job.agent().is_some_and(|task| allowed(m, task))
}
fn allowed(m: &Manifest, task: &factory::app::Task) -> bool {
    m.permissions.contains(&Permission::Factories)
        && Permission::agent(task.action).is_some_and(|p| m.permissions.contains(&p))
}
pub(super) enum Outcome {
    Text(String),
    Command(bool,String),
}
enum Change {
    NewTask {
        expected: String,
        factory: String,
        words: String,
        request: String,
        origin_thread: Option<crate::api::ThreadKey>,
        dir: Option<PathBuf>,
    },
    StartRecord(Action,Option<PathBuf>),
    Finish(String, u64, Result<Outcome>),
    Attach(String, RepositoryRun),
    Act(Action, Option<(String, u64)>),
    Answer(factory::AskKey, factory::Pick, String, factory::Screen),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factory::{Pick, RunState, Screen};

    const WORK: &str = r#"
version=1
id="desk"
name="Desk"
entry="topics"
permissions=["records","factories"]
pages=[{id="topics",title="Topics"}]
[[factories]]
id="report"
title="Prepare report"
retries=1
steps=[
 {id="draft",title="Draft",owner="Writer",action="compose",text="{source} {feedback}"},
 {id="check",title="Check",owner="Host",action="require",text="Source A",back="draft"},
 {id="review",title="Report",owner="You",action="review",text="Ready?",back="draft"}
]
"#;
    fn setup(source: &str) -> (tempfile::TempDir, Registry, Action) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("mallee.toml"), WORK).unwrap();
        let mut reg = Registry::at(&dir.path().join("db")).unwrap();
        let m = reg.install(dir.path(), false, true).unwrap();
        let state = reg
            .act(
                "desk",
                Action::Create {
                    id: "a".into(),
                    title: "Topic".into(),
                    fields: BTreeMap::from([("notes".into(), source.into())]),
                },
            )
            .unwrap();
        let stamp = state.records[0].preview(&m.factories[0]).unwrap();
        (
            dir,
            reg,
            Action::Start {
                origin_thread: None,
                id: "a".into(),
                factory: "report".into(),
                stamp,
                request: "one".into(),
            },
        )
    }
    #[test]
    fn duplicate_and_stale_actions_are_safe_across_restarts() {
        let (dir, mut reg, start) = setup("Source A");
        let retry = serde_json::to_string(&start).unwrap();
        assert!(
            reg.act("other", serde_json::from_str(&retry).unwrap())
                .is_err()
        );
        reg.act("desk", start).unwrap();
        drop(reg);
        let mut reg = Registry::at(&dir.path().join("db")).unwrap();
        let state = reg
            .act("desk", serde_json::from_str(&retry).unwrap())
            .unwrap();
        assert_eq!(state.records[0].runs.len(), 1);
        let old = reg.waiting().unwrap().remove(0).ask.unwrap().key;
        assert!(
            reg.answer("desk", &old, Pick::SendBack, " ", Screen::Terminal)
                .is_err()
        );
        let next = reg
            .answer(
                "desk",
                &old,
                Pick::SendBack,
                "Explain evidence",
                Screen::Terminal,
            )
            .unwrap();
        let ask = next.ask.unwrap();
        assert!(ask.pieces[0].text.contains("Explain evidence"));
        assert!(
            reg.answer("desk", &old, Pick::Approve, "", Screen::Browser)
                .is_err()
        );
        let done = reg
            .answer("desk", &ask.key, Pick::Approve, "", Screen::Browser)
            .unwrap();
        assert!(matches!(done.state, RunState::Finished { .. }));
        assert_eq!(done.answered.len(), 2);
        assert!(reg.waiting().unwrap().is_empty());
        reg.remove("desk").unwrap();
        assert!(reg.read("desk").is_err());
        reg.install(dir.path(), false, true).unwrap();
        assert_eq!(
            reg.read("desk").unwrap().records[0].runs[0].artifacts.len(),
            2
        );
    }
    #[test]
    fn bounded_failure_then_stop() {
        let (_dir, mut reg, start) = setup("Source B");
        reg.act("desk", start).unwrap();
        let run = reg.waiting().unwrap().remove(0);
        assert_eq!(run.steps[0].attempts.len(), 2);
        assert!(
            reg.answer(
                "desk",
                &run.ask.unwrap().key,
                Pick::Approve,
                "",
                Screen::Browser
            )
            .is_err()
        );
        reg.act(
            "desk",
            Action::Stop {
                id: "a".into(),
                run: run.id,
            },
        )
        .unwrap();
        assert!(reg.waiting().unwrap().is_empty());
    }
}

#[cfg(test)]
fn graph_registry() -> (tempfile::TempDir, Registry, String) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("mallee.toml"), super::builder::GRAPH).unwrap();
    let mut reg = Registry::at(&dir.path().join("db")).unwrap();
    let m = reg.install(dir.path(), false, true).unwrap();
    let state = reg
        .act(
            "repair",
            Action::Create {
                id: "a".into(),
                title: "Fix".into(),
                fields: BTreeMap::new(),
            },
        )
        .unwrap();
    let stamp = state.records[0].preview(&m.factories[0]).unwrap();
    let start = || Action::Start {
        origin_thread: None,
        id: "a".into(),
        factory: "work".into(),
        stamp: stamp.clone(),
        request: "one".into(),
    };
    reg.act("repair", start()).unwrap();
    let state = reg.act("repair", start()).unwrap();
    assert_eq!(state.records[0].runs.len(), 1);
    (dir, reg, state.records[0].runs[0].run.id.clone())
}

#[test]
fn stopped_reviewer_blocks_join_across_restart() {
    use factory::app::WorkerAction::*;
    let (dir, mut reg, run) = graph_registry();
    let act = |step: &str, attempt, command| Action::Worker {
        id: "a".into(),
        run: run.clone(),
        step: step.into(),
        attempt,
        command,
    };
    let done = || Complete {
        output: "OK".into(),
    };
    let s = reg.act("repair", act("fix", 1, done())).unwrap();
    let steps = &s.records[0].runs[0].run.steps;
    assert_eq!((steps[1].attempts.len(), steps[2].attempts.len()), (1, 1));
    reg.act("repair", act("review", 1, Pause)).unwrap();
    reg.act("repair", act("tests", 1, done())).unwrap();
    reg.act("repair", act("tests", 1, Retry)).unwrap();
    drop(reg);
    let mut reg = Registry::at(&dir.path().join("db")).unwrap();
    assert!(reg.act("repair", act("tests", 1, done())).is_err());
    let state = reg.act("repair", act("tests", 2, done())).unwrap();
    let r = &state.records[0].runs[0].run;
    assert!(!r.steps[2].passed && r.ask.is_none());
    assert_eq!(r.steps[1].attempts.len(), 2);
    reg.act("repair", act("review", 1, Resume)).unwrap();
    let s = reg.act("repair", act("review", 1, done())).unwrap();
    assert_eq!(
        s.records[0].runs[0].run.ask.as_ref().unwrap().key.step,
        "approve"
    );
}

#[test]
fn decision_is_single_use_across_connections() {
    use factory::{Pick, Screen, app::WorkerAction};
    let (dir, mut reg, run) = graph_registry();
    for step in ["fix", "tests", "review"] {
        reg.act(
            "repair",
            Action::Worker {
                id: "a".into(),
                run: run.clone(),
                step: step.into(),
                attempt: 1,
                command: WorkerAction::Complete {
                    output: step.into(),
                },
            },
        )
        .unwrap();
    }
    let ask = reg.waiting().unwrap().pop().unwrap().ask.unwrap();
    assert_eq!(ask.pieces.last().unwrap().text, "fix");
    assert!(ask.bound.iter().any(|b| b.contains("tests attempt 1")));
    let mut stale = ask.key.clone();
    stale.inputs.push('0');
    assert!(
        reg.answer("repair", &stale, Pick::Approve, "", Screen::Terminal)
            .is_err()
    );
    assert!(
        reg.answer("repair", &ask.key, Pick::SendBack, " ", Screen::Terminal)
            .is_err()
    );
    let mut other = Registry::at(&dir.path().join("db")).unwrap();
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|sc| {
        let a = sc.spawn(|| {
            barrier.wait();
            other.answer("repair", &ask.key, Pick::Approve, "", Screen::Browser)
        });
        barrier.wait();
        let b = reg.answer("repair", &ask.key, Pick::Approve, "", Screen::Terminal);
        assert_ne!(a.join().unwrap().is_ok(), b.is_ok());
    });
    drop(reg);
    let mut reg = Registry::at(&dir.path().join("db")).unwrap();
    let r = reg.show("repair", &run).unwrap();
    assert!(r.state.over() && r.ask.is_none());
    assert_eq!(r.answered.len(), 1);
    assert_eq!(r.answered[0].bound, ask.bound);
    assert!(
        reg.answer("repair", &ask.key, Pick::Approve, "", Screen::Terminal)
            .is_err()
    );
}

#[test]
fn provider_commands_are_bound_to_the_original_recipient() {
    use factory::app::{Control, Target};
    let src = super::builder::GRAPH
        .replace("action=\"worker\"", "action=\"codex\"")
        .replace("\"records\",", "\"records\",\"codex\",");
    let m = Manifest::parse(&src).unwrap();
    let mut job = Job::new(
        "repair",
        m.factories[0].clone(),
        "task".into(),
        "record".into(),
        "v1".into(),
        "one".into(),
    )
    .unwrap();
    let mut target = Target {
        thread: job.run.thread.clone(),
        run: job.run.id.clone(),
        step: "review".into(),
        attempt: 1,
        revision: 1,
    };
    assert!(job.control(&target, Control::Pause).is_err());
    target.step = "fix".into();
    job.control(&target, Control::Pause).unwrap();
    assert!(job.agent().is_none());
    assert!(job.control(&target, Control::Resume).is_err());
    target.revision += 1;
    job.control(&target, Control::Resume).unwrap();
    target.revision += 1;
    job.control(
        &target,
        Control::Message {
            text: "Use fixtures".into(),
        },
    )
    .unwrap();
    assert_eq!(job.run.attempt().unwrap().number, 2);
    assert!(job.submit(target.revision, "late".into()).is_err());
    assert_eq!(job.instructions[0].target.step, "fix");
}

#[test]
fn gatherly_revision_and_approved_save_without_git() {
    use factory::{Pick, Screen, app::WorkerAction};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let file = dir.path().join("mallee.toml");
    let source = r#"version=2
id="gatherly"
name="Gatherly"
entry="events"
permissions=["records","factories"]
pages=[{id="events",title="Events",fields=["facts","copy"],actions=["announce"]}]
[[factories]]
id="announce"
title="Announce"
retries=1
steps=[
{id="write",title="Draft",owner="Writer",action="worker",text="Draft",route={after=[]}},
{id="edit",title="Edit",owner="Editor",action="worker",text="Edit",route={after=["write"],input="write"}},
{id="check",title="Check",owner="Host",action="require",text="Event:",back="edit",route={after=["edit"],input="edit"}},
{id="approve",title="Approve",owner="You",action="review",text="Save?",back="edit",route={after=["check"],input="edit"}}
]"#;
    fs::write(&file, source).unwrap();
    let mut reg = Registry::at(&db).unwrap();
    let m = reg.install(dir.path(), false, true).unwrap();
    let s = reg
        .act(
            "gatherly",
            Action::Create {
                id: "walk".into(),
                title: "Lantern Walk".into(),
                fields: BTreeMap::from([("facts".into(), "Fern Hall".into())]),
            },
        )
        .unwrap();
    let stamp = s.records[0].preview(&m.factories[0]).unwrap();
    let s = reg
        .act(
            "gatherly",
            Action::Start {
                origin_thread: None,
                id: "walk".into(),
                factory: "announce".into(),
                request: "one".into(),
                stamp: stamp.clone(),
            },
        )
        .unwrap();
    let run = s.records[0].runs[0].run.id.clone();
    let submit = |step: &str, attempt, output: &str| Action::Worker {
        id: "walk".into(),
        run: run.clone(),
        step: step.into(),
        attempt,
        command: WorkerAction::Complete {
            output: output.into(),
        },
    };
    reg.act("gatherly", submit("write", 1, "Draft")).unwrap();
    reg.act("gatherly", submit("edit", 1, "Bad prefix"))
        .unwrap();
    fs::write(&file, source.replace("Event:", "Title:")).unwrap();
    let update = reg.install(dir.path(), true, true).unwrap();
    assert_ne!(stamp, s.records[0].preview(&update.factories[0]).unwrap());
    drop(reg);
    let mut reg = Registry::at(&db).unwrap();
    reg.act("gatherly", submit("edit", 2, "Event: Lantern Walk"))
        .unwrap();
    let key = reg.waiting().unwrap().pop().unwrap().ask.unwrap().key;
    reg.answer(
        "gatherly",
        &key,
        Pick::SendBack,
        "Add venue",
        Screen::Terminal,
    )
    .unwrap();
    reg.act(
        "gatherly",
        submit("edit", 3, "Event: Lantern Walk at Fern Hall"),
    )
    .unwrap();
    let key = reg.waiting().unwrap().pop().unwrap().ask.unwrap().key;
    let save = || Action::SaveApproved {
        id: "walk".into(),
        key: key.clone(),
        field: "copy".into(),
    };
    assert!(reg.act("gatherly", save()).is_err());
    reg.answer("gatherly", &key, Pick::Approve, "", Screen::Terminal)
        .unwrap();
    assert!(
        !reg.read("gatherly").unwrap().records[0]
            .fields
            .contains_key("copy")
    );
    let saved = reg.act("gatherly", save()).unwrap();
    assert_eq!(
        saved.records[0].fields["copy"],
        "Event: Lantern Walk at Fern Hall"
    );
    assert!(reg.act("gatherly", save()).is_err());
    assert!(!dir.path().join(".git").exists());
}
