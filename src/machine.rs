//! A project can live at a different path on each machine. mallee-machines keeps the SSH targets.
use mallee_machines::{Machine, Store};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

type Roots = BTreeMap<String, BTreeMap<String, String>>;

fn file() -> PathBuf {
    mallee_machines::run::mallee_home().with_file_name("mallee").join("machine-roots.json")
}

fn roots() -> Result<Roots, String> {
    match std::fs::read(file()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Roots::new()),
        Err(e) => Err(e.to_string()),
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("Check {}: {e}", file().display())),
    }
}

pub fn folder(root: &str, name: &str) -> Result<String, String> {
    let mappings = roots()?;
    let mapped = |path: &str| mappings.get(path).and_then(|r| r.get(name));
    if let Some(path) = mapped(root) { return Ok(path.clone()); }
    // `machine map` records the main repository even when invoked from a linked checkout.
    if !mappings.is_empty() && Path::new(root).join(".git").is_file()
        && let Ok(repo) = mallee_branches::Repo::open(Path::new(root))
        && let Some(path) = mapped(&repo.root.to_string_lossy())
    {
        return Ok(path.clone());
    }
    let home = std::env::var("HOME").unwrap_or_default();
    match root.strip_prefix(&home).filter(|s| !home.is_empty() && (s.is_empty() || s.starts_with('/'))) {
        Some(rel) => Ok(format!("~{rel}")),
        None => Ok(root.to_string()),
    }
}

pub fn target(name: &str) -> Result<Machine, String> {
    let m = Store::mallee().get(name)?;
    if m.ssh.is_empty() || m.ssh.starts_with('-') || m.ssh.contains(char::is_whitespace) {
        return Err(format!("Check the SSH target for {name}"));
    }
    Ok(m)
}

pub(crate) fn request(m: &Machine, line: &str) -> Result<String, mallee_machines::Error> {
    mallee_machines::machines::run(&m.at(), &["sh", "-c", line], Some(Duration::from_secs(15)))
}

fn query(m: &Machine, line: &str) -> Result<String, String> {
    request(m, line).map_err(|e| match e.exit_code() {
        127 => format!("Install mallee on {}", m.name),
        255 => format!("Check SSH for {}: {e}", m.name),
        _ => e.to_string(),
    })
}

pub const PATH: &str = r#"export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH""#;

pub fn add(name: &str, ssh: &str) -> Result<String, String> {
    if name == "local" || name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return Err("Choose a machine name using letters, digits, dots, - or _".into());
    }
    if ssh.is_empty() || ssh.starts_with('-') || !ssh.bytes().all(|b| b.is_ascii_alphanumeric() || b"@.-_:[]%".contains(&b)) {
        return Err("Use an SSH alias or user@host".into());
    }
    let store = Store::mallee();
    if store.all()?.iter().any(|other| other.name == name) {
        return Err(format!("{name} already exists. Choose another name or check the existing machine"));
    }
    let mut m = Machine { name: name.into(), ssh: ssh.into(), engine: None };
    let engine = query(&m, &format!("{PATH}; command -v podman || command -v docker || true"))?;
    m.engine = engine.lines().next().filter(|s| !s.is_empty()).map(str::to_owned);
    store.add(m)?;
    Ok(format!("Connected to {name}"))
}

pub(crate) fn cd(path: &str) -> Result<String, String> {
    if path.contains(char::is_control) { return Err("Invalid checkout path".into()); }
    let word = if path == "~" { "\"$HOME\"".into() }
        else if let Some(rel) = path.strip_prefix("~/") { format!("\"$HOME\"/{}", super::quote(rel)) }
        else if Path::new(path).is_absolute() { super::quote(path) }
        else { return Err("Use an absolute path or ~/folder on the machine".into()) };
    Ok(format!("cd {word} || exit 2; prefix=$(git rev-parse --show-prefix) && [ -z \"$prefix\" ] && git rev-parse --is-inside-work-tree | grep -qx true || {{ echo 'Choose the root of a Git checkout' >&2; exit 3; }}"))
}

pub fn in_repo(name: &str, path: &str, line: &str) -> Result<String, String> {
    let (m, cmd) = repo_command(name, path, line)?;
    query(&m, &cmd)
}

pub(crate) fn repo_command(name: &str, path: &str, line: &str) -> Result<(Machine, String), String> {
    Ok((target(name)?, format!("{PATH}; {}; {line}", cd(path)?)))
}

pub fn check(root: &str, name: &str, path: &str) -> Result<String, String> {
    let guard = project_guard(root)?;
    let result = in_repo(name, path, &format!("{guard}; command -v tmux >/dev/null || {{ echo 'Install tmux' >&2; exit 4; }}; mallee worktrees --json ."))?;
    let list: Vec<serde_json::Value> = serde_json::from_str(&result).map_err(|_| "Check the remote Mallee version")?;
    if list.is_empty() { return Err(format!("No worktrees at {path}")); }
    Ok(format!("{name} · {path} · {} worktrees", list.len()))
}

/// Check inferred paths as well as saved mappings. Share one history walk across a scan's hosts.
pub fn project_guard(root: &str) -> Result<String, String> {
    let history = std::process::Command::new("git").args(["rev-list", "--first-parent", "--max-parents=0", "HEAD"])
        .current_dir(root).output().map_err(|e| e.to_string())?;
    let base = std::str::from_utf8(&history.stdout).map_err(|e| e.to_string())?.trim();
    if !history.status.success() || base.is_empty() || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Could not identify the project history".into());
    }
    Ok(format!("git cat-file -e '{base}^{{commit}}' 2>/dev/null || {{ echo 'No shared history. Check the repository or fetch missing history' >&2; exit 1; }}"))
}

pub fn verify(root: &str, name: &str, dir: &str) -> Result<(), String> {
    in_repo(name, dir, &project_guard(root)?).map(|_| ())
}

pub fn map(root: &str, name: &str, path: Option<&str>) -> Result<String, String> {
    let note = match path {
        Some(dir) => {
            check(root, name, dir)?
        }
        None => format!("Using the default path for {name}"),
    };
    let mut all = roots()?;
    if let Some(dir) = path {
        all.entry(root.into()).or_default().insert(name.into(), dir.into());
    } else if let Some(paths) = all.get_mut(root) {
        paths.remove(name);
        if paths.is_empty() { all.remove(root); }
    }
    let file = file();
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?)
        .and_then(|_| std::fs::rename(tmp, file)).map_err(|e| e.to_string())?;
    Ok(note)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remote_paths_are_literal_after_expanding_only_home() {
        assert!(cd("~/Code/Jo's $app").unwrap().starts_with("cd \"$HOME\"/'Code/Jo'\\''s $app' || exit"));
        assert!(cd("/one two").unwrap().starts_with("cd '/one two' || exit"));
        assert!(cd("other").is_err());
        assert!(add("local", "somewhere").is_err());
        assert!(add("lab", "-V").is_err());
    }
}
