//! Host-local routines. Project files can never opt the user into recurring work.
use clap::{Parser, Subcommand};
use mallee::{factory, files};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::{Path}};

#[derive(Parser)]
#[command(name="mallee routine", about="Saved agent tasks and confirmed factories for this checkout")]
struct Cli {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Create a new routine, initially unscheduled
    Save { name: String, #[command(subcommand)] job: Job },
    /// Show saved names and status
    List { #[arg(long)] json: bool },
    /// Inspect a definition and its latest launch
    Show { name: String },
    /// Start now, leaving all approval decisions to the user
    Run { name: String },
    /// Forget a definition without stopping an existing run
    Remove { name: String },
}

#[derive(Subcommand)]
enum Job {
    /// A fresh helper with the usual ask policy
    Task {
        #[arg(long)] agent: String,
        #[arg(long)] model: Option<String>,
        #[arg(long, requires="model")] effort: Option<String>,
        prompt: String,
    },
    /// Use the same arguments and confirmation stamp as factory start
    Factory { #[command(flatten)] what: crate::factory_cli::What, #[arg(long)] confirm: String },
}

#[derive(Serialize, Deserialize)]
#[serde(tag="kind", rename_all="snake_case")]
enum Work {
    Task { agent: String, model: Option<String>, effort: Option<String>, prompt: String },
    Factory { preview: Box<factory::Preview> },
}

impl Job {
    fn checked(self, cwd: &Path) -> Result<Work, String> {
        match self {
            Job::Task {agent, model, effort, prompt} => {
                if !mallee::mux::AGENTS.contains(&agent.as_str()) || agent == "pi" {
                    return Err("Choose an agent supporting ask mode: codex, claude, agy, opencode or grok".into());
                }
                if prompt.trim().is_empty() || prompt.trim_start().starts_with('-') {
                    return Err("Give a task starting with words, not an option".into());
                }
                Ok(Work::Task {agent,model,effort,prompt})
            }
            Job::Factory {what,confirm} => {
                let preview = what.preview(cwd)?;
                if preview.stamp() != confirm { return Err("Check the current factory preview and confirm its stamp".into()); }
                if let Some(gap) = preview.gaps.first() { return Err(format!("{}: {}", gap.what, gap.why)); }
                Ok(Work::Factory {preview: Box::new(preview)})
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Routine {
    work: Work,
    last: Option<Launch>,
}

type Saved = BTreeMap<String,Routine>;

fn store(path: &Path, saved: &Saved) -> Result<(),String> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut tmp,saved).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e|e.to_string())?;
    tmp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn run(args: &[String]) -> Result<(),String> {
    let action = Cli::parse_from(args).action;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let key: String = Sha256::digest(cwd.as_os_str().as_encoded_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let path = mallee::config_file("routines").join(&key).join("saved.json");
    if !path.is_absolute() { return Err("Use an absolute config directory".into()); }
    let _lock = files::turn(&path)?;
    let mut saved: Saved = match std::fs::read(&path) {
        Ok(data) => serde_json::from_slice(&data).map_err(|e|format!("Cannot read routines: {e}"))?,
        Err(e) if e.kind()==std::io::ErrorKind::NotFound => Saved::new(),
        Err(e) => return Err(e.to_string()),
    };
    match action {
        Action::Save {name,job} => {
            if !name.starts_with(|c: char| c.is_ascii_alphanumeric()) || name.len()>64 ||
                !name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c,b'-'|b'_')) {
                return Err("Use a short name with letters, numbers, underscores or hyphens".into());
            }
            if saved.contains_key(&name) { return Err(format!("{name} already exists")); }
            saved.insert(name.clone(), Routine {work: job.checked(&cwd)?,last: None});
            store(&path,&saved)?;
            println!("Saved {name} in {} (manual only)",cwd.display());
        }
        Action::Run {name} => launch(&cwd,&path,&mut saved,&name)?,
        Action::Show {name} => {
            let item = saved.get(&name).ok_or_else(||format!("No routine {name} here"))?;
            println!("{}",serde_json::to_string_pretty(item).map_err(|e|e.to_string())?);
        }
        Action::List {json:true} => println!("{}",serde_json::to_string(&saved).map_err(|e|e.to_string())?),
        Action::List {json:false} => {
            if saved.is_empty() { println!("No routines in {}",cwd.display()); }
            for (name,routine) in &saved {
                let kind = match &routine.work {Work::Task {agent,..} => agent.as_str(), Work::Factory {preview} => &preview.workflow.id};
                println!("{name}\t{kind}");
            }
        }
        Action::Remove {name} => {
            saved.remove(&name).ok_or_else(||format!("No routine {name} here"))?;
            store(&path,&saved)?;
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(tag="status",rename_all="snake_case")]
enum Launch {
    Starting,
    Task { helper: String },
    Factory { run: String },
    Failed { error: String },
}

fn busy(cwd: &Path, last: &Option<Launch>) -> Result<bool,String> {
    use mallee::{mux, sub};
    match last {
        Some(Launch::Starting) => Err("Previous launch interrupted. Inspect its delivery before removing and saving again".into()),
        Some(Launch::Factory { run }) => Ok(!factory::show(cwd,run)?.state.over()),
        Some(Launch::Task { helper }) => {
            if let Some(e) = mux::shut_out() { return Err(e); }
            Ok(mux::panes(&sub::root()?).iter().any(|p| p.name==*helper &&
                matches!(sub::state(p),sub::State::Working|sub::State::Waiting)))
        }
        _ => Ok(false),
    }
}

fn dispatch(cwd: &Path, work: &Work) -> Result<Launch,String> {
    match work {
        Work::Factory {preview} => {
            let run = factory::start(cwd,preview)?;
            println!("{}",run.id);
            Ok(Launch::Factory {run:run.id})
        }
        Work::Task {agent,model,effort,prompt} => {
            let helper = format!("r{:x}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?.as_micros());
            let mut args = vec!["start".into(),agent.clone(),"--name".into(),helper.clone(),"--mode".into(),"ask".into(),"--independent".into()];
            if let Some(m) = model { args.extend(["--model".into(),m.clone()]); }
            if let Some(e) = effort { args.extend(["--effort".into(),e.clone()]); }
            args.push(prompt.clone());
            mallee::sub::run(&args)?;
            Ok(Launch::Task {helper})
        }
    }
}

fn launch(cwd: &Path, path: &Path, saved: &mut Saved, name: &str) -> Result<(),String> {
    let item = saved.get_mut(name).ok_or_else(||format!("No routine {name} here"))?;
    if busy(cwd,&item.last)? { return Err(format!("{name} is still running or waiting for an answer")); }
    // A crash between spawning the worker and recording its ID must not cause an automatic retry.
    item.last = Some(Launch::Starting);
    store(path,saved)?;
    let result = dispatch(cwd,&saved[name].work);
    let failure = result.as_ref().err().cloned();
    saved.get_mut(name).unwrap().last = Some(result.unwrap_or_else(|error|Launch::Failed {error}));
    store(path,saved)?;
    failure.map_or(Ok(()),Err)
}
