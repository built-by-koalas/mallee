//! Local applications. Installed definitions are snapshots, never executable code.
mod agent;
pub(crate) use agent::suggest;
mod builder;
pub use builder::{Draft, Edit, GUIDE, Installing, Problem, Field, Spot, StepKind};
mod repository;
pub use repository::{RepositoryRun, Work};
mod sdk;
use crate::factory::app::Factory;
use rusqlite::{Connection, OptionalExtension, params};
pub use sdk::{Action, Record, Snapshot};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Records,
    Factories,
    Engineering,
    Commands,
    Claude,
    Codex,
    Pi,
}

mod ui;
pub use ui::{History, Layout, Page, Row, View};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub entry: String,
    pub pages: Vec<Page>,
    pub factories: Vec<Factory>,
    pub permissions: Vec<Permission>,
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 160 && !s.contains(char::is_control)
}

impl Permission {
    fn agent(step: crate::factory::app::Action) -> Option<Self> {
        use crate::factory::app::Action as Step;
        match step {
            Step::Claude => Some(Self::Claude),
            Step::Codex => Some(Self::Codex),
            Step::Pi => Some(Self::Pi),
            Step::Command => Some(Self::Commands),
            _ => None,
        }
    }
}
impl Manifest {
    pub fn parse(text: &str) -> Result<Self> {
        let m: Self = toml::from_str(text).map_err(err)?;
        if !matches!(m.version, 1 | 2) {
            return Err("Unsupported app version. Expected version 1 or 2.".into());
        }
        if !identifier(&m.id) || !label(&m.name) {
            return Err("Invalid app id or name".into());
        }
        let mut seen = std::collections::HashSet::new();
        for p in &m.pages {
            if !identifier(&p.id) || !label(&p.title) || !seen.insert(&p.id) {
                return Err(format!("Invalid or duplicate page {}", p.id));
            }
        }
        if !seen.contains(&m.entry) {
            return Err("Entry must name a page".into());
        }
        if !m.factories.is_empty()
            && (!m.permissions.contains(&Permission::Records)
                || !m.permissions.contains(&Permission::Factories))
        {
            return Err("Factories require records and factories permissions".into());
        }
        let mut ids = std::collections::HashSet::new();
        for f in &m.factories {
            if !identifier(&f.id)
                || !ids.insert(&f.id)
                || !label(&f.title)
                || f.retries > 2
                || !(1..=32).contains(&f.steps.len())
            {
                return Err(format!("Invalid factory {}", f.id));
            }
            let mut prior = std::collections::HashSet::new();
            for t in &f.steps {
                if t.action == crate::factory::app::Action::Command {
                    if m.version != 2 { return Err("Commands require a version 2 app.".into()); }
                    t.argv()?;
                }
                if let Some(permission) = Permission::agent(t.action)
                    && !m.permissions.contains(&permission)
                {
                    return Err(format!("Missing {permission:?} permission for {}", t.title));
                }
                if !identifier(&t.id)
                    || !label(&t.owner)
                    || !label(&t.title)
                    || t.text.trim().is_empty()
                    || t.text.len() > 4096
                    || t.text
                        .contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t'))
                    || t.back.as_ref().is_some_and(|b| !prior.contains(b))
                    || !prior.insert(&t.id)
                {
                    return Err(format!("Invalid step or return target {}", t.id));
                }
            }
            f.validate_routes(m.version)?;
        }
        for page in &m.pages {
            let mut seen = std::collections::HashSet::new();
            if page.actions.len() > 9 {
                return Err("A page can have up to nine numbered actions".into());
            }
            if page.text.contains(char::is_control)
                || page
                    .fields
                    .iter()
                    .any(|f| !identifier(f) || !seen.insert(f))
                || page.actions.iter().any(|a| !ids.contains(a))
            {
                return Err(format!("Invalid field or factory binding on {}", page.id));
            }
        }
        Ok(m)
    }
}

pub struct Registry(Connection);

impl Registry {
    pub fn open() -> Result<Self> {
        Self::at(&crate::config_file("apps.sqlite"))
    }
    fn at(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(err)?;
        }
        let db = Connection::open(path).map_err(err)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS app_data(id TEXT PRIMARY KEY, data TEXT NOT NULL); CREATE TABLE IF NOT EXISTS apps(id TEXT PRIMARY KEY, folder TEXT UNIQUE NOT NULL, source TEXT NOT NULL, installed INTEGER NOT NULL)").map_err(err)?;
        Ok(Self(db))
    }

    pub fn list(&self) -> Result<Vec<Manifest>> {
        let mut q = self
            .0
            .prepare("SELECT source FROM apps WHERE installed ORDER BY id")
            .map_err(err)?;
        q.query_map([], |r| r.get::<_, String>(0))
            .map_err(err)?
            .map(|r| Manifest::parse(&r.map_err(err)?))
            .collect()
    }

    fn install(&mut self, folder: &Path, update: bool, grant: bool) -> Result<Manifest> {
        let (root, text, m) = inspect(folder)?;
        if !grant && !m.permissions.is_empty() {
            return Err(format!(
                "Review {:?} with mallee apps inspect, then pass --grant",
                m.permissions
            ));
        }
        let tx = self.0.transaction().map_err(err)?;
        let previous: Option<(PathBuf, bool)> = tx
            .query_row(
                "SELECT folder, installed FROM apps WHERE id=?1",
                [&m.id],
                |r| Ok((PathBuf::from(r.get::<_, String>(0)?), r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        if previous.as_ref().is_some_and(|(dir, _)| dir != &root) {
            return Err("That app ID belongs to another folder. Choose a new ID.".into());
        }
        if previous.is_some_and(|(_, installed)| installed) != update {
            return Err("Use update for an installed app, install for a new one".into());
        }
        tx.execute("INSERT INTO apps VALUES(?1,?2,?3,1) ON CONFLICT(id) DO UPDATE SET source=excluded.source, installed=1",
            params![m.id,root.to_str().ok_or("Expected a UTF-8 folder")?,text]).map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(m)
    }
    fn remove(&self, id: &str) -> Result<()> {
        if self
            .0
            .execute(
                "UPDATE apps SET installed=0 WHERE id=?1 AND installed",
                [id],
            )
            .map_err(err)?
            == 0
        {
            return Err("App is not installed".into());
        }
        Ok(())
    }
}

fn inspect(folder: &Path) -> Result<(PathBuf, String, Manifest)> {
    let root = folder
        .canonicalize()
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    let file = root.join("mallee.toml");
    let meta = file
        .symlink_metadata()
        .map_err(|e| format!("{}: {e}", file.display()))?;
    if !meta.is_file() || meta.len() > 1_048_576 {
        return Err("Expected a regular mallee.toml under 1 MiB inside the app folder".into());
    }
    let text = fs::read_to_string(file).map_err(err)?;
    let m = Manifest::parse(&text)?;
    Ok((root, text, m))
}

#[derive(clap::Parser)]
#[command(name = "mallee apps")]
enum Command {
    /// Ask Claude to edit the shared draft. Sends current source and request.
    Design {
        request: String,
    },
    #[command(hide = true)]
    Drive {
        app: String,
        run: String,
        revision: u64,
    },
    /// Restart an interrupted agent step.
    Resume {
        app: String,
        run: String,
    },
    List,
    Attach {
        id: String,
        record: String,
        run: String,
    },
    View {
        id: String,
    },
    Draft,
    Save {
        revision: u64,
    },
    Export {
        id: String,
    },
    Events {
        id: String,
    },
    Read {
        id: String,
    },
    Act {
        id: String,
        action: String,
    },
    Preview {
        id: String,
        record: String,
        factory: String,
    },
    Inspect {
        folder: PathBuf,
    },
    Install {
        folder: PathBuf,
        #[arg(long)]
        grant: bool,
    },
    Update {
        folder: PathBuf,
        #[arg(long)]
        grant: bool,
    },
    Remove {
        id: String,
    },
}

pub fn run(args: &[String]) -> Result<()> {
    use clap::Parser;
    let command = Command::parse_from(args);
    let result = match command {
        Command::Design { request } => return agent::design(request),
        Command::Drive { app, run, revision } => return agent::drive(app, run, revision),
        Command::Resume { app, run } => {
            let state = Registry::open()?.read(&app)?;
            let job = state.records.iter().flat_map(|r| &r.runs).find(|j| j.run.id == run).ok_or("Unknown run")?;
            let launches = job.launches();
            if launches.is_empty() { return Err("Not an agent step".into()) }
            let mut result = Ok(());
            for (_, token) in launches {
                result = result.and(agent::drive(app.clone(), run.clone(), token));
            }
            return result;
        }
        Command::Events { id } => {
            use std::io::Write;
            let mut reg = Registry::open()?;
            let mut last = None;
            loop {
                let snap = reg.read(&id)?;
                if last != Some(snap.revision) {
                    if writeln!(
                        std::io::stdout(),
                        "{}",
                        serde_json::to_string(&snap).map_err(err)?
                    )
                    .is_err()
                    {
                        return Ok(());
                    }
                    last = Some(snap.revision);
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
        Command::Read { id } => {
            println!(
                "{}",
                serde_json::to_string(&Registry::open()?.read(&id)?).map_err(err)?
            );
            return Ok(());
        }
        Command::Act { id, action } => {
            println!(
                "{}",
                serde_json::to_string(
                    &Registry::open()?.act(&id, serde_json::from_str(&action).map_err(err)?)?
                )
                .map_err(err)?
            );
            return Ok(());
        }
        Command::Preview {
            id,
            record,
            factory,
        } => {
            let mut reg = Registry::open()?;
            let m = reg
                .list()?
                .into_iter()
                .find(|m| m.id == id)
                .ok_or("App unavailable")?;
            let f = m
                .factories
                .iter()
                .find(|f| f.id == factory)
                .ok_or("Unknown factory")?;
            let snap = reg.read(&id)?;
            let r = snap
                .records
                .iter()
                .find(|r| r.id == record)
                .ok_or("Unknown record")?;
            println!("{}", serde_json::json!({"factory":f,"stamp":r.preview(f)?}));
            return Ok(());
        }
        Command::Attach { id, record, run } => {
            let mut reg = Registry::open()?;
            reg.attach(&id, &record, &std::env::current_dir().map_err(err)?, run)?;
            return Ok(());
        }
        Command::View { id } => {
            let mut reg = Registry::open()?;
            let app = reg
                .list()?
                .into_iter()
                .find(|a| a.id == id)
                .ok_or("App unavailable")?;
            println!(
                "{}",
                serde_json::to_string(&reg.view(&app, None)?).map_err(err)?
            );
            return Ok(());
        }
        Command::Export { id } => {
            let source: String = Registry::open()?
                .0
                .query_row(
                    "SELECT source FROM apps WHERE id=?1 AND installed",
                    [id],
                    |r| r.get(0),
                )
                .map_err(err)?;
            print!("{source}");
            return Ok(());
        }
        Command::Draft | Command::Save { .. } => {
            use std::io::Read;
            let edit = if let Command::Save { revision } = command {
                let mut source = String::new();
                std::io::stdin()
                    .take(1_048_577)
                    .read_to_string(&mut source)
                    .map_err(err)?;
                Some((revision, Edit::Save { source }))
            } else {
                None
            };
            let d = Registry::open()?.draft(edit)?;
            println!(
                "{}",
                serde_json::json!({"guide":GUIDE,"source":d.source,"revision":d.revision,"error":Manifest::parse(&d.source).err()})
            );
            return Ok(());
        }
        Command::Inspect { folder } => vec![inspect(&folder)?.2],
        Command::List => Registry::open()?.list()?,
        Command::Install { folder, grant } => {
            vec![Registry::open()?.install(&folder, false, grant)?]
        }
        Command::Update { folder, grant } => vec![Registry::open()?.install(&folder, true, grant)?],
        Command::Remove { id } => return Registry::open()?.remove(&id),
    };
    println!("{}", serde_json::to_string_pretty(&result).map_err(err)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = include_str!("../examples/apps/notebook/mallee.toml");
    #[test]
    fn bindings_are_checked_before_installation() {
        let brief = include_str!("../examples/apps/brief/mallee.toml");
        assert!(Manifest::parse(brief).is_ok());
        assert!(Manifest::parse(&brief.replace("summarize\"]", "missing\"]")).is_err());
        assert!(Manifest::parse(&brief.replace("board", "unknown")).is_err());
    }
    #[test]
    fn installed_snapshot_survives_invalid_updates_and_removal() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let db = root.join("db");
        let file = root.join("mallee.toml");
        fs::write(&file, SAMPLE).unwrap();
        let mut reg = Registry::at(&db).unwrap();
        assert!(reg.install(root, false, false).is_err());
        reg.install(root, false, true).unwrap();
        assert!(reg.install(root, false, true).is_err());
        for invalid in [
            SAMPLE.replace("version = 1", "version = 3"),
            SAMPLE.replace("reports", "../reports"),
        ] {
            fs::write(&file, invalid).unwrap();
            assert!(reg.install(root, true, true).is_err());
        }
        fs::rename(&file, root.join("original")).unwrap();
        std::os::unix::fs::symlink(root.join("original"), &file).unwrap();
        assert!(inspect(root).is_err());
        assert_eq!(Registry::at(&db).unwrap().list().unwrap()[0].pages.len(), 2);
        reg.remove("notebook").unwrap();
        assert!(reg.list().unwrap().is_empty() && file.exists());
    }
}
