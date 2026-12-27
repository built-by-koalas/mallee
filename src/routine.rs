//! Host-local routines. Project files can never opt the user into recurring work.
mod service;
use clap::{Parser, Subcommand};
use mallee::{factory, files};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

#[derive(Parser)]
#[command(name = "mallee routine", about = "Saved agent tasks and confirmed factories for this checkout")]
struct Cli {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Create a new routine, initially unscheduled
    Save {
        name: String,
        #[command(subcommand)]
        job: Job,
    },
    /// Show saved names and status
    List {
        #[arg(long)]
        json: bool,
    },
    /// Inspect a definition and its latest launch
    Show { name: String },
    /// Start now, leaving all approval decisions to the user
    Run { name: String },
    /// Opt in to repeating after this interval, e.g. 30m, 4h or 1d
    Enable {
        name: String,
        #[arg(long,value_parser=interval)]
        every: u64,
    },
    /// Stop future runs, leaving current work alone
    Disable { name: String },
    /// Start due routines once, for cron or a system timer
    Tick,
    /// Check this checkout until interrupted
    Watch,
    /// Print a per-user launchd plist or systemd service without installing it
    Service {
        #[arg(value_parser=["launchd","systemd"])]
        kind: String,
    },
    /// Forget a definition without stopping an existing run
    Remove { name: String },
}

#[derive(Subcommand)]
enum Job {
    /// A fresh helper with the usual ask policy
    Task {
        #[arg(long)]
        agent: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long, requires = "model")]
        effort: Option<String>,
        prompt: String,
    },
    /// Use the same arguments and confirmation stamp as factory start
    Factory {
        #[command(flatten)]
        what: crate::factory_cli::What,
        #[arg(long)]
        confirm: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Work {
    Task { agent: String, model: Option<String>, effort: Option<String>, prompt: String },
    Factory { preview: Box<factory::Preview> },
}

impl Job {
    fn checked(self, cwd: &Path) -> Result<Work, String> {
        match self {
            Job::Task { agent, model, effort, prompt } => {
                if Path::new(&mallee::sub::root()?) != cwd {
                    return Err("Save tasks from the checkout root".into());
                }
                if !mallee::mux::AGENTS.contains(&agent.as_str()) || agent == "pi" {
                    return Err("Choose an agent supporting ask mode: codex, claude, agy, opencode or grok".into());
                }
                if prompt.trim().is_empty() || prompt.trim_start().starts_with('-') {
                    return Err("Give a task starting with words, not an option".into());
                }
                Ok(Work::Task { agent, model, effort, prompt })
            }
            Job::Factory { what, confirm } => {
                let preview = what.preview(cwd)?;
                if preview.stamp() != confirm {
                    return Err("Check the current factory preview and confirm its stamp".into());
                }
                if let Some(gap) = preview.gaps.first() {
                    return Err(format!("{}: {}", gap.what, gap.why));
                }
                Ok(Work::Factory { preview: Box::new(preview) })
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Routine {
    work: Work,
    last: Option<Launch>,
    schedule: Option<Schedule>,
}

type Saved = BTreeMap<String, Routine>;

fn store(path: &Path, saved: &Saved) -> Result<(), String> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut tmp, saved).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let action = Cli::parse_from(args).action;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let key: String = Sha256::digest(cwd.as_os_str().as_encoded_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let path = mallee::config_file("routines").join(&key).join("saved.json");
    if !path.is_absolute() {
        return Err("Use an absolute config directory".into());
    }
    if let Action::Service { kind } = action {
        if mallee::config_file("routines")
            != std::path::PathBuf::from(std::env::var_os("HOME").ok_or("HOME is missing")?).join(".config/mallee/routines")
        {
            return Err("With a custom config directory, run routine watch with your own environment".into());
        }
        for key in [
            "CODEX_HOME", "CLAUDE_CONFIG_DIR", "TMUX_TMPDIR", "XDG_CACHE_HOME", "XDG_DATA_HOME",
            "MALLEE_MUX_TMUX_SOCKET", "MALLEE_MUX", "OPENCODE_CONFIG", "OPENCODE_CONFIG_DIR",
        ] {
            if std::env::var_os(key).is_some() {
                return Err(format!("With {key} set, run routine watch in your own environment"));
            }
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        eprintln!(
            "mallee-routine-{key}.{}",
            match kind.as_str() {
                "launchd" => "plist",
                _ => "service",
            }
        );
        print!("{}", service::render(&kind, &exe, &cwd, &key)?);
        return Ok(());
    }
    if matches!(action, Action::Watch) {
        loop {
            let wait = match act(Action::Tick, &cwd, &path) {
                Ok(wait) => wait,
                Err(e) => {
                    eprintln!("{e}");
                    30
                }
            };
            std::thread::sleep(std::time::Duration::from_secs(wait));
        }
    }
    act(action, &cwd, &path).map(drop)
}

fn act(action: Action, cwd: &Path, path: &Path) -> Result<u64, String> {
    let _lock = files::turn(path)?;
    let mut saved: Saved = match std::fs::read(path) {
        Ok(data) => serde_json::from_slice(&data).map_err(|e| format!("Cannot read routines: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Saved::new(),
        Err(e) => return Err(e.to_string()),
    };
    match action {
        Action::Watch | Action::Service { .. } => unreachable!(),
        Action::Tick => return tick(cwd, path, &mut saved, now()?),
        Action::Enable { name, every } => {
            if mallee::halt::by_agent() {
                return Err("Only the user can enable a recurring routine".into());
            }
            let item = saved.get_mut(&name).ok_or_else(|| format!("No routine {name} here"))?;
            item.schedule = Some(Schedule { every_seconds: every, next_unix: now()? + every });
            store(path, &saved)?;
            println!("Enabled {name}. Use routine watch or tick in this directory.");
        }
        Action::Disable { name } => {
            saved.get_mut(&name).ok_or_else(|| format!("No routine {name} here"))?.schedule = None;
            store(path, &saved)?;
            println!("Disabled {name}");
        }
        Action::Save { name, job } => {
            if !name.starts_with(|c: char| c.is_ascii_alphanumeric())
                || name.len() > 64
                || !name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            {
                return Err("Use a short name with letters, numbers, underscores or hyphens".into());
            }
            if saved.contains_key(&name) {
                return Err(format!("{name} already exists"));
            }
            saved.insert(name.clone(), Routine { work: job.checked(cwd)?, last: None, schedule: None });
            store(path, &saved)?;
            println!("Saved {name} in {} (manual only)", cwd.display());
        }
        Action::Run { name } => launch(cwd, path, &mut saved, &name)?,
        Action::Show { name } => {
            let item = saved.get(&name).ok_or_else(|| format!("No routine {name} here"))?;
            println!("{}", serde_json::to_string_pretty(item).map_err(|e| e.to_string())?);
        }
        Action::List { json: true } => println!("{}", serde_json::to_string(&saved).map_err(|e| e.to_string())?),
        Action::List { json: false } => {
            if saved.is_empty() {
                println!("No routines in {}", cwd.display());
            }
            for (name, routine) in &saved {
                let kind = match &routine.work {
                    Work::Task { agent, .. } => agent.as_str(),
                    Work::Factory { preview } => &preview.workflow.id,
                };
                let status = routine.schedule.as_ref().map_or("manual".to_string(), |s| {
                    format!("every {}m, due in {}s", s.every_seconds / 60, s.next_unix.saturating_sub(now().unwrap_or_default()))
                });
                println!("{name}\t{kind}\t{status}");
            }
        }
        Action::Remove { name } => {
            saved.remove(&name).ok_or_else(|| format!("No routine {name} here"))?;
            store(path, &saved)?;
        }
    }
    Ok(0)
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Launch {
    Starting,
    Task { helper: String, pane: String },
    Factory { run: String },
    Failed { error: String },
}

fn busy(cwd: &Path, last: &Option<Launch>) -> Result<bool, String> {
    use mallee::sub;
    match last {
        Some(Launch::Starting) => {
            Err("Previous launch interrupted. Inspect its delivery before removing and saving again".into())
        }
        Some(Launch::Factory { run }) => Ok(!factory::show(cwd, run)?.state.over()),
        Some(Launch::Task { pane, .. }) => sub::routine_busy(&sub::root()?, pane),
        _ => Ok(false),
    }
}

fn dispatch(cwd: &Path, work: &Work) -> Result<Launch, String> {
    match work {
        Work::Factory { preview } => {
            let run = factory::start(cwd, preview)?;
            println!("{}", run.id);
            Ok(Launch::Factory { run: run.id })
        }
        Work::Task { agent, model, effort, prompt } => {
            if Path::new(&mallee::sub::root()?) != cwd {
                return Err("Run saved tasks from the checkout root".into());
            }
            let helper = format!(
                "r{:x}",
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_micros()
            );
            let mut args =
                vec![agent.clone(), "--name".into(), helper.clone(), "--mode".into(), "ask".into(), "--independent".into()];
            if let Some(m) = model {
                args.extend(["--model".into(), m.clone()]);
            }
            if let Some(e) = effort {
                args.extend(["--effort".into(), e.clone()]);
            }
            args.push(prompt.clone());
            let pane = mallee::sub::start_routine(&mallee::sub::root()?, &args)?;
            Ok(Launch::Task { helper, pane })
        }
    }
}

fn launch(cwd: &Path, path: &Path, saved: &mut Saved, name: &str) -> Result<(), String> {
    if mallee::halt::over(&mallee::sub::root()?).is_some() {
        return Err(mallee::halt::REFUSED.into());
    }
    let item = saved.get_mut(name).ok_or_else(|| format!("No routine {name} here"))?;
    if busy(cwd, &item.last)? {
        return Err(format!("{name} is still running or waiting for an answer"));
    }
    // A crash between spawning the worker and recording its ID must not cause an automatic retry.
    item.last = Some(Launch::Starting);
    store(path, saved)?;
    let result = dispatch(cwd, &saved[name].work);
    let failure = result.as_ref().err().cloned();
    let item = saved.get_mut(name).unwrap();
    if failure.is_some() {
        item.schedule = None;
    }
    item.last = Some(result.unwrap_or_else(|error| Launch::Failed { error }));
    store(path, saved)?;
    failure.map_or(Ok(()), Err)
}

#[derive(Serialize, Deserialize)]
struct Schedule {
    every_seconds: u64,
    next_unix: u64,
}

fn now() -> Result<u64, String> {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|t| t.as_secs()).map_err(|e| e.to_string())
}

fn interval(text: &str) -> Result<u64, String> {
    let (digits, unit) = text.split_at_checked(text.len().saturating_sub(1)).ok_or("Use m, h or d")?;
    let scale = match unit {
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return Err("Use minutes, hours or days, e.g. 30m, 4h, 1d".into()),
    };
    digits
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
        .filter(|&n| (60..=366 * 86400).contains(&n))
        .ok_or_else(|| "Choose between 1m and 366d".into())
}

fn tick(cwd: &Path, path: &Path, saved: &mut Saved, time: u64) -> Result<u64, String> {
    let due: Vec<_> = saved
        .iter()
        .filter(|(_, item)| item.schedule.as_ref().is_some_and(|s| s.next_unix <= time))
        .map(|(n, _)| n.clone())
        .collect();
    let mut failed = Vec::new();
    for name in due {
        let s = saved.get_mut(&name).unwrap().schedule.as_mut().unwrap();
        // Claim this slot before delivery. Coalesce missed intervals and keep the original cadence.
        let every = s.every_seconds;
        if every < 60 || every > 366 * 86400 {
            return Err(format!("Invalid interval for {name}"));
        }
        s.next_unix = time + (every - (time - s.next_unix) % every);
        store(path, saved)?;
        println!("Due: {name}");
        if let Err(e) = launch(cwd, path, saved, &name) {
            failed.push(format!("{name}: {e}"));
        }
    }
    if !failed.is_empty() {
        return Err(failed.join("\n"));
    }
    Ok(saved
        .values()
        .filter_map(|r| r.schedule.as_ref())
        .map(|s| s.next_unix.saturating_sub(time))
        .min()
        .unwrap_or(30)
        .clamp(1, 30))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_intervals() {
        for bad in ["", "0m", "5s", "10é", "367d", "18446744073709551615h"] {
            assert!(interval(bad).is_err());
        }
        assert_eq!(interval("30m"), Ok(1800));
        assert_eq!(interval("4h"), Ok(14400));
        assert_eq!(interval("1d"), Ok(86400));
    }

    #[test]
    fn missed_slots_coalesce_and_uncertain_delivery_never_retries() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        let path = cwd.join("saved.json");
        let mut saved = Saved::new();
        saved.insert(
            "check".into(),
            Routine {
                work: Work::Task { agent: "codex".into(), model: None, effort: None, prompt: "Check".into() },
                last: Some(Launch::Starting),
                schedule: Some(Schedule { every_seconds: 60, next_unix: 100 }),
            },
        );
        assert_eq!(tick(cwd, &path, &mut saved, 99), Ok(1));
        assert!(tick(cwd, &path, &mut saved, 230).unwrap_err().contains("interrupted"));
        let mut saved: Saved = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["check"].schedule.as_ref().unwrap().next_unix, 280);
        assert_eq!(tick(cwd, &path, &mut saved, 230), Ok(30));
        saved.get_mut("check").unwrap().schedule = None;
        assert_eq!(tick(cwd, &path, &mut saved, 999), Ok(30));
    }
}
