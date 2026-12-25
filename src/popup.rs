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
        let mut here: Vec<Popup> = std::fs::read_dir(dir).into_iter().flatten().flatten()
            .map(|e| e.path())
            .filter(|p| executable(p))
            .filter_map(|path| {
                let name = path.file_stem()?.to_str()?;
                if name.starts_with('.') || name.chars().any(char::is_control) || all.iter().any(|a| a.name == name) { return None; }
                Some(Popup { name: name.into(), source: if dir == &project { Source::Project(path) } else { Source::Personal(path) } })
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
    let mut rows: Vec<_> = list(root).into_iter()
        .filter(|p| p.name.to_lowercase().contains(&q) || p.hint().to_lowercase().contains(&q))
        .map(|p| crate::slash::Item {
            insert: format!("/popup {}", p.name), hint: p.hint().into(), label: p.name,
            group: "Popups".into(), run: true, key: String::new(), agent: String::new(),
        }).collect();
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
