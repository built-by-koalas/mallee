//! Choosing a folder of this computer in the page, and making a project of it. The page names each by an id it was given
//! here, never by a path: only what was listed can be opened.
use crate::{alone, local_http as http};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// More than this in one folder aren't listed.
const MOST: usize = 1000;
/// Of the home folder on a Mac. A look into one asks the person whether mallee may, so only opening it does.
const ASKED_FOR: [&str; 7] = ["Desktop", "Documents", "Downloads", "Library", "Movies", "Music", "Pictures"];

pub(super) struct Folders {
    pub home: PathBuf,
    /// the list of projects
    pub projects: PathBuf,
    pub known: Mutex<HashMap<String, PathBuf>>,
}

impl Folders {
    /// What the page asks of folders. None: this is about something else.
    pub fn asked(&self, method: &str, p: &Value) -> Option<Result<Value, String>> {
        match method {
            "folders" if p["folder"].is_null() => Some(self.list(&self.home)),
            "folders" => Some(self.named(p).and_then(|dir| self.list(&dir))),
            "add" => Some(self.named(p).and_then(|dir| self.add(&dir))),
            _ => None,
        }
    }

    fn named(&self, p: &Value) -> Result<PathBuf, String> {
        self.known.lock().unwrap().get(p["folder"].as_str().unwrap_or("")).cloned().ok_or_else(|| "That folder is no longer known here. Begin again at your home folder.".into())
    }

    fn id(&self, path: PathBuf) -> Result<String, String> {
        let mut known = self.known.lock().unwrap();
        if let Some((id, _)) = known.iter().find(|(_, p)| **p == path) { return Ok(id.clone()); }
        let id = http::key()?;
        known.insert(id.clone(), path);
        Ok(id)
    }

    fn list(&self, dir: &Path) -> Result<Value, String> {
        let dir = dir.canonicalize().map_err(|e| refused(dir, &e))?;
        let projects = alone::projects(&self.projects);
        let mut names: Vec<String> = std::fs::read_dir(&dir).map_err(|e| refused(&dir, &e))?.flatten()
            // a link to a folder is one as well
            .filter(|f| f.file_type().is_ok_and(|t| t.is_dir() || (t.is_symlink() && f.path().is_dir())))
            .filter_map(|f| f.file_name().into_string().ok()).filter(|n| !n.starts_with('.')).collect();
        names.sort_by_key(|n| n.to_lowercase());
        let more = names.len().saturating_sub(MOST);
        names.truncate(MOST);
        let folders = names.into_iter().map(|name| {
            let path = dir.join(&name);
            let look = !(cfg!(target_os = "macos") && dir == self.home && ASKED_FOR.contains(&name.as_str()));
            let mut told = json!({"name": name, "git": look && path.join(".git").exists(), "project": projects.iter().any(|p| Path::new(p) == path)});
            if look && rustix::fs::access(&path, rustix::fs::Access::READ_OK | rustix::fs::Access::EXEC_OK).is_err() { told["closed"] = json!("You are not allowed to open it"); }
            told["id"] = json!(self.id(path)?);
            Ok(told)
        }).collect::<Result<Vec<_>, String>>()?;
        let mut told = json!({"path": self.shown(&dir), "folders": folders});
        if more > 0 { told["more"] = json!(more); }
        if let Some(up) = dir.parent() { told["up"] = json!(self.id(up.to_owned())?); }
        Ok(told)
    }

    /// As a mallee opened in that folder does: its repository, where it is in one.
    fn add(&self, dir: &Path) -> Result<Value, String> {
        let dir = dir.canonicalize().map_err(|e| refused(dir, &e))?;
        std::fs::read_dir(&dir).map_err(|e| refused(&dir, &e))?;
        let project = PathBuf::from(alone::project(&dir));
        // agents would have all of it to work in
        if self.home.starts_with(&project) { return Err("This has your whole home folder in it. Choose a folder inside.".into()); }
        let project = alone::opened(&self.projects, &project.to_string_lossy());
        if !alone::projects(&self.projects).contains(&project) { return Err("The list of projects could not be written.".into()); }
        Ok(json!({"project": project}))
    }

    fn shown(&self, dir: &Path) -> String {
        match dir.strip_prefix(&self.home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => dir.display().to_string(),
        }
    }
}

fn refused(dir: &Path, e: &std::io::Error) -> String {
    let name = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
    match e.kind() {
        std::io::ErrorKind::NotFound => format!("{name} is no longer there."),
        std::io::ErrorKind::PermissionDenied if cfg!(target_os = "macos") => format!("This computer doesn't let Mallee open {name}. Allow it in System Settings, Privacy & Security, Files and Folders."),
        std::io::ErrorKind::PermissionDenied => format!("You are not allowed to open {name}."),
        _ => format!("{name}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_found_by_steps_from_home_and_becomes_a_project() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap().join("home");
        for d in ["shop/src", "notes", ".hidden"] { std::fs::create_dir_all(home.join(d)).unwrap(); }
        std::fs::write(home.join("letter.txt"), "").unwrap();
        assert!(std::process::Command::new("git").args(["init", "-q"]).arg(home.join("shop")).status().unwrap().success());
        let folders = Folders { home: home.clone(), projects: home.join(".config/projects"), known: Mutex::default() };
        let ask = |method: &str, id: &Value| folders.asked(method, &json!({"folder": id})).unwrap();
        let top = ask("folders", &Value::Null).unwrap();
        let named = |v: &Value| v["folders"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap().to_owned(), f["git"] == true, f["project"] == true)).collect::<Vec<_>>();
        assert_eq!((top["path"].as_str(), named(&top)), (Some("~"), vec![("notes".into(), false, false), ("shop".into(), true, false)]));
        // only by an id from here, whatever else is asked for
        for other in [json!("shop"), json!(home), json!("../.."), json!(1)] { assert!(ask("folders", &other).is_err() && ask("add", &other).is_err(), "{other}"); }
        let inside = ask("folders", &top["folders"][1]["id"]).unwrap();
        assert_eq!((inside["path"].as_str(), named(&inside)), (Some("~/shop"), vec![("src".into(), false, false)]));
        assert_eq!(named(&ask("folders", &inside["up"]).unwrap()), named(&top));
        // deep in a repository: the repository is the project
        assert_eq!(ask("add", &inside["folders"][0]["id"]), Ok(json!({"project": home.join("shop")})));
        assert!(named(&ask("folders", &Value::Null).unwrap())[1].2);
        // not all of the home folder, nor what is around it
        assert!(ask("add", &inside["up"]).is_err() && ask("add", &top["up"]).is_err());
        std::fs::remove_dir(home.join("notes")).unwrap();
        assert!(ask("add", &top["folders"][0]["id"]).unwrap_err().contains("no longer there"));
    }
}
