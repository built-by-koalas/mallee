//! Popups: the bundled typing game and executable files in
//! `<repository>/.mallee/popups/` or `~/.config/mallee/popups/` (the repository's first where both have a
//! name): an agent builds one by writing it there. Inside tmux it floats over mallee; elsewhere it takes
//! mallee's screen until it exits.
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub name: String,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    TypingGame,
    Project(PathBuf),
    Personal(PathBuf),
}

impl Popup {
    pub fn hint(&self) -> &'static str {
        match self.source {
            Source::TypingGame => "Typing game · built-in",
            Source::Project(_) => "Project popup",
            Source::Personal(_) => "Personal popup",
        }
    }

    pub fn command(&self) -> Command {
        match &self.source {
            Source::TypingGame => {
                let mut cmd = Command::new("python3");
                cmd.args(["-I", "-c", include_str!("../docs/popups/type")]);
                cmd
            }
            Source::Project(path) | Source::Personal(path) => Command::new(path),
        }
    }
}

pub fn executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// A checkout can override a personal popup, and either can override the built-in game.
pub fn list(root: &Path) -> Vec<Popup> {
    let mut all: Vec<Popup> = Vec::new();
    let project = root.join(".mallee/popups");
    for dir in [&project, &crate::config_file("popups")] {
        let mut here: Vec<Popup> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| executable(p))
            .filter_map(|path| {
                let name = path.file_stem()?.to_str()?;
                if name.starts_with('.') || name.chars().any(char::is_control) || all.iter().any(|a| a.name == name) {
                    return None;
                }
                Some(Popup {
                    name: name.into(),
                    source: if dir == &project { Source::Project(path) } else { Source::Personal(path) },
                })
            })
            .collect();
        here.sort_by(|a, b| a.name.cmp(&b.name));
        here.dedup_by(|a, b| a.name == b.name);
        all.extend(here);
    }
    if !all.iter().any(|p| p.name == "type") {
        all.insert(0, Popup { name: "type".into(), source: Source::TypingGame });
    }
    all
}

pub fn complete(root: &Path, query: &str) -> Vec<crate::slash::Item> {
    let q = query.to_lowercase();
    let mut rows: Vec<_> = list(root)
        .into_iter()
        .filter(|p| p.name.to_lowercase().contains(&q) || p.hint().to_lowercase().contains(&q))
        .map(|p| crate::slash::Item {
            insert: format!("/popup {}", p.name),
            hint: p.hint().into(),
            label: p.name,
            group: "Popups".into(),
            run: true,
            key: String::new(),
            agent: String::new(),
        })
        .collect();
    // A fully typed name must win over a shorter or partial match.
    rows.sort_by_key(|r| (r.label != query, !r.label.to_lowercase().starts_with(&q)));
    rows
}

#[test]
fn a_repositorys_popup_comes_before_yours_of_the_same_name_and_only_executables_count() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = root.join(".mallee/popups");
    std::fs::create_dir_all(&repo).unwrap();
    for (name, mode) in [("type.sh", 0o755), ("notes.txt", 0o644), ("board", 0o755), ("a-board", 0o755)] {
        std::fs::write(repo.join(name), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(repo.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let all = list(root);
    assert!(!all.iter().any(|p| p.name == "notes"));
    assert_eq!(all.iter().filter(|p| p.name == "type").count(), 1);
    assert_eq!(complete(root, "type")[0].hint, "Project popup");
    let rows = complete(root, "board");
    assert_eq!(rows[0].insert, "/popup board");
    assert!(rows.iter().any(|r| r.label == "a-board"));
}

use crate::{files, terminal};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, os::unix::fs::PermissionsExt};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    BuiltIn,
    Project,
    Yours,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub hint: String,
    pub from: Origin,
    pub trusted: bool,
    pub open: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Open {
    Confirm { question: String, sha256: String },
    Terminal { tab: terminal::Shared },
}

pub fn valid(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains("..")
        && !name.ends_with(';')
        && !name.chars().any(char::is_control)
}

struct Approval {
    sha256: String,
    copy: PathBuf,
    bytes: Vec<u8>,
}

impl Approval {
    fn read(root: &Path, p: &Popup) -> Result<Option<Self>, String> {
        let Source::Project(path) = &p.source else { return Ok(None) };
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let sha256 = crate::hex(&Sha256::digest(&bytes));
        let key = crate::api::stamp(&(root, &p.name, &sha256))?;
        Ok(Some(Self { sha256, copy: crate::config_file("popup-trust").join(key), bytes }))
    }
    fn trusted(&self) -> bool {
        fs::read(&self.copy).is_ok_and(|b| b == self.bytes)
    }
    // Run precisely the reviewed bytes even if the checkout changes during launch.
    fn keep(&self) -> Result<(), String> {
        let dir = crate::local_http::private("popup-trust").map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        tmp.write_all(&self.bytes).map_err(|e| e.to_string())?;
        tmp.as_file().set_permissions(fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        tmp.persist(&self.copy).map_err(|e| e.to_string())?;
        Ok(())
    }
}

pub fn entries(root: &Path) -> Result<Vec<Entry>, String> {
    let active = terminal::popup(root)?;
    list(root)
        .into_iter()
        .filter(|p| valid(&p.name))
        .map(|p| {
            let trusted = Approval::read(root, &p)?.is_none_or(|a| a.trusted());
            Ok(Entry {
                open: active.as_ref().filter(|t| t.title == p.name).map(|t| t.id.clone()),
                from: match p.source {
                    Source::TypingGame => Origin::BuiltIn,
                    Source::Project(_) => Origin::Project,
                    Source::Personal(_) => Origin::Yours,
                },
                hint: p.hint().into(),
                name: p.name,
                trusted,
            })
        })
        .collect()
}

pub fn open(root: &Path, name: &str, agent: &str, trust: Option<&str>) -> Result<Open, String> {
    if !valid(name) {
        return Err("Invalid popup name.".into());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let dir = crate::local_http::private("popup-trust").map_err(|e| e.to_string())?;
    let _lock = files::turn(&dir.join("open"))?;
    if let Some(tab) = terminal::popup(&root)? {
        return if tab.title == name {
            Ok(Open::Terminal { tab })
        } else {
            Err(format!("{} is open. Close it first.", tab.title))
        };
    }
    let p = list(&root).into_iter().find(|p| p.name == name).ok_or("Unknown popup.")?;
    let program = if let Some(a) = Approval::read(&root, &p)? {
        if trust.is_some_and(|hash| hash != a.sha256) || (!a.trusted() && trust.is_none()) {
            return Ok(Open::Confirm {
                question: format!("{name} comes with this project. Run it?"),
                sha256: a.sha256,
            });
        }
        if !a.trusted() {
            a.keep()?
        }
        Command::new(a.copy)
    } else {
        if trust.is_some() {
            return Err("The popup changed. Choose it again.".into());
        }
        p.command()
    };
    let mut args = vec![
        "/usr/bin/env".into(),
        format!("MALLEE_ROOT={}", root.display()),
        format!("MALLEE_AGENT={agent}"),
        format!("MALLEE_POPUP={name}"),
    ];
    for s in std::iter::once(program.get_program()).chain(program.get_args()) {
        args.push(s.to_str().ok_or("Invalid popup path.")?.to_owned());
    }
    Ok(Open::Terminal { tab: terminal::launch_popup(&root, name, &args)? })
}
