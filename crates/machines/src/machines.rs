//! The machines one knows, in mallee's runtimes file (`<mallee config>/runtimes.json`), read and
//! written.

use crate::run::{Error, Tool, Where, first_line, mallee_home};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// This computer's name, always there and never in the file.
pub const LOCAL: &str = "local";

/// A machine as mallee's runtimes file keeps it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Machine {
    pub name: String,
    /// how it is reached: an ssh target (the file's word is `ssh`); "" for this computer.
    /// The protocol is read from it (`Where::of`).
    #[serde(default)]
    pub ssh: String,
    /// its container engine (podman or docker), as `probe` found it
    #[serde(default, deserialize_with = "empty_none", serialize_with = "none_empty")]
    pub engine: Option<String>,
}

fn empty_none<'d, D: Deserializer<'d>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Some(String::deserialize(d)?).filter(|s| !s.is_empty()))
}

// "" is written for no engine
fn none_empty<S: Serializer>(v: &Option<String>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(v.as_deref().unwrap_or(""))
}

impl Machine {
    /// This computer.
    pub fn local() -> Machine {
        Machine { name: LOCAL.into(), ..Machine::default() }
    }

    /// Where what runs on it runs.
    pub fn at(&self) -> Where {
        Where::of(&self.ssh)
    }

    /// Its home folder; a machine's asked once and kept for this process.
    pub fn home(&self) -> Result<String, Error> {
        static HOMES: Mutex<Option<HashMap<Where, String>>> = Mutex::new(None);
        let at = self.at();
        if at == Where::Here {
            return Ok(std::env::var("HOME").unwrap_or_default());
        }
        if let Some(h) = HOMES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(&at) {
            return Ok(h.clone());
        }
        let home = run(&at, &["sh", "-c", "echo $HOME"], None)?;
        HOMES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(at, home.clone());
        Ok(home)
    }
}

/// A program run where `at` says, given `within` to finish; its stdout, trimmed.
pub fn run(at: &Where, argv: &[&str], within: Option<Duration>) -> Result<String, Error> {
    let (binary, args) = argv.split_first().ok_or(Error::Failed(crate::run::Failure {
        at: at.clone(),
        args: vec![],
        stderr: "nothing to run".into(),
        code: None,
    }))?;
    let mut tool = Tool::new(at.clone(), *binary);
    tool.within = within;
    tool.capture(args)
}

/// Reach a machine and say its container engine (none is no refusal).
pub fn probe(name: &str, target: &str) -> Result<Machine, Error> {
    let out = run(&Where::of(target), &["sh", "-c", "command -v podman || command -v docker || true"], None)?;
    let engine = Some(first_line(&out).trim().to_string()).filter(|e| !e.is_empty());
    Ok(Machine { name: name.into(), ssh: target.into(), engine })
}

/// mallee's runtimes file.
#[derive(Debug, Clone)]
pub struct Store {
    pub path: PathBuf,
}

impl Store {
    /// mallee's own: `<mallee config>/runtimes.json`.
    pub fn mallee() -> Store {
        Store { path: mallee_home().join("runtimes.json") }
    }

    /// Every machine in it, by name; none when there is no file.
    pub fn all(&self) -> Result<Vec<Machine>, String> {
        let data = match std::fs::read(&self.path) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(format!("{}: {e}", self.path.display())),
        };
        // Go reads `null` as none
        let mut all: Vec<Machine> = serde_json::from_slice::<Option<Vec<Machine>>>(&data)
            .map_err(|e| format!("read {}: {e}", self.path.display()))?
            .unwrap_or_default();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(all)
    }

    /// One by its name; "" or `local` is this computer.
    pub fn get(&self, name: &str) -> Result<Machine, String> {
        if name.is_empty() || name == LOCAL {
            return Ok(Machine::local());
        }
        let all = self.all()?;
        all.iter().find(|m| m.name == name).cloned().ok_or_else(|| {
            let known: Vec<&str> = std::iter::once(LOCAL).chain(all.iter().map(|m| m.name.as_str())).collect();
            format!("no machine called \"{name}\" — there is {}", known.join(", "))
        })
    }

    /// Kept, over one of its name.
    pub fn add(&self, machine: Machine) -> Result<(), String> {
        if machine.name == LOCAL {
            return Err(format!("\"{LOCAL}\" is this computer and is always available"));
        }
        let mut all = self.all()?;
        all.retain(|m| m.name != machine.name);
        all.push(machine);
        self.write(all)
    }

    /// The one of that name forgotten.
    pub fn remove(&self, name: &str) -> Result<(), String> {
        let mut all = self.all()?;
        all.retain(|m| m.name != name);
        self.write(all)
    }

    /// As Go writes it: sorted, two-space indented, a line break after, through a temp file.
    fn write(&self, mut all: Vec<Machine>) -> Result<(), String> {
        let err = |e: std::io::Error| format!("{}: {e}", self.path.display());
        let dir = self.path.parent().unwrap_or(std::path::Path::new("."));
        std::fs::create_dir_all(dir).map_err(err)?;
        all.sort_by(|a, b| a.name.cmp(&b.name));
        // Go writes an empty list as `[]`, serde_json's pretty as `[]` too
        let data = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())? + "\n";
        let temp = dir.join(format!(".mallee-{}", std::process::id()));
        std::fs::write(&temp, data).map_err(err)?;
        std::fs::rename(&temp, &self.path).map_err(|e| {
            let _ = std::fs::remove_file(&temp);
            err(e)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_reads_and_writes_as_mallees_go_does() {
        let dir = std::env::temp_dir().join(format!("mallee-machines-store-{}", std::process::id()));
        let store = Store { path: dir.join("runtimes.json") };
        assert_eq!(store.all().unwrap(), vec![]);
        store.add(Machine { name: "fedora".into(), ssh: "fedora".into(), engine: Some("/usr/bin/podman".into()) }).unwrap();
        store.add(Machine { name: "box".into(), ssh: "me@box".into(), engine: None }).unwrap();
        assert_eq!(
            std::fs::read_to_string(&store.path).unwrap(),
            "[\n  {\n    \"name\": \"box\",\n    \"ssh\": \"me@box\",\n    \"engine\": \"\"\n  },\n  {\n    \"name\": \"fedora\",\n    \"ssh\": \"fedora\",\n    \"engine\": \"/usr/bin/podman\"\n  }\n]\n"
        );
        assert_eq!(store.get("box").unwrap().at(), Where::Ssh { target: "me@box".into() });
        assert_eq!(store.get("local").unwrap().at(), Where::Here);
        assert_eq!(store.get("nope").unwrap_err(), "no machine called \"nope\" — there is local, box, fedora");
        assert!(store.add(Machine::local()).is_err());
        store.remove("box").unwrap();
        assert_eq!(store.all().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
