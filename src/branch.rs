//! Project branch names, read from the common Git directory.
use mallee_branches::Repo;
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path, process::Command};

pub fn new_name(prefix: &str, name: &str) -> String {
    if name.starts_with(prefix) { name.to_owned() } else { format!("{prefix}{name}") }
}

/// Mirror Repo::create for previews without running Git on every keystroke.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names {
    pub prefix: String,
    pub place: Option<String>,
    existing: std::collections::HashSet<String>,
}

impl Names {
    pub fn load(repo: &Repo) -> Result<Self, String> {
        let refs = Command::new("git").arg("-C").arg(&repo.root)
            .args(["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes/origin"])
            .output().map_err(|e| e.to_string())?;
        if !refs.status.success() { return Err(String::from_utf8_lossy(&refs.stderr).trim().into()); }
        let existing = String::from_utf8_lossy(&refs.stdout).lines()
            .filter_map(|r| r.strip_prefix("refs/heads/").or_else(|| r.strip_prefix("refs/remotes/origin/")))
            .map(str::to_owned).collect();
        Ok(Self { prefix: repo.config.prefix.clone().unwrap_or_default(), place: next_place(repo)?, existing })
    }

    pub fn worktree(&self, name: &str) -> String {
        if self.exists(name) { name.to_owned() } else { new_name(&self.prefix, name) }
    }

    pub fn exists(&self, name: &str) -> bool { self.existing.contains(name) }
}

/// The place names worktrees are named from, as places.toml has them, checked; none without the file.
pub fn place_names() -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Places { names: Vec<String> }
    let file = crate::session::config_file("places.toml");
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let Places { mut names } = toml::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    for name in &mut names {
        name.make_ascii_lowercase();
        if !name.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) {
            return Err(format!("{}: invalid place {name:?}. Use letters, numbers, - or _", file.display()));
        }
    }
    Ok(names)
}

/// Mallee chooses the folder. Repo::create claims that exact name under the registry lock.
pub fn next_place(repo: &Repo) -> Result<Option<String>, String> {
    let names = place_names()?;
    if names.is_empty() { return Ok(None); }
    let trees = repo.worktrees()?;
    let registry = mallee_branches::names::Names { path: &repo.home.join("names.json"), own: &[] };
    for round in 1..=1000 {
        for base in &names {
            let name = if round == 1 { base.clone() } else { format!("{base}-{round}") };
            if trees.iter().any(|w| w.name.eq_ignore_ascii_case(&name)) ||
                registry.owner(&name).is_some_and(|p| p.exists()) { continue; }
            let path = format!("{}.{name}", repo.root.display());
            match fs::symlink_metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Some(name)),
                Err(e) => return Err(format!("{path}: {e}")),
                Ok(_) => {}
            }
        }
    }
    Err("No available place names. Add more in places.toml".into())
}

pub fn validate(prefix: &str) -> Result<(), String> {
    let valid = Command::new("git").args(["check-ref-format", "--branch", &format!("{prefix}topic")])
        .output().map_err(|e| e.to_string())?.status.success();
    if valid { Ok(()) } else { Err("Invalid branch prefix. Try team/ or fix-".into()) }
}

pub fn set_prefix(dir: &Path, prefix: &str) -> Result<(), String> {
    validate(prefix)?;
    let store = Repo::open(dir)?.common.join("mallee");
    let path = store.join("config.toml");
    let lock = store.join("config.toml.lock");
    let error = |e: std::io::Error| format!("{}: {e}", path.display());
    fs::create_dir_all(&store).map_err(error)?;
    let mut file = fs::File::options().create_new(true).write(true).mode(0o600).open(&lock).map_err(error)?;
    let result = (|| {
        // Replace just the top-level value, preserving comments, tables and unrelated settings.
        #[derive(serde::Deserialize)]
        struct Local { prefix: Option<toml::Spanned<String>> }
        if path.is_symlink() { return Err("Cannot replace a linked Mallee config".into()); }
        let mut text = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(error(e)),
        };
        let local: Local = toml::from_str(&text).map_err(|e| e.to_string())?;
        let value = toml::Value::String(prefix.into()).to_string();
        match local.prefix {
            Some(old) => text.replace_range(old.span(), &value),
            None => text.insert_str(0, &format!("prefix = {value}\n")),
        }
        file.write_all(text.as_bytes()).map_err(error)?;
        fs::rename(&lock, &path).map_err(error)
    })();
    if result.is_err() { let _ = fs::remove_file(lock); }
    result
}
