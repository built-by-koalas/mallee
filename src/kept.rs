//! Threads you set apart, kept as the terminal mallee's conversations read
//! them: pinned, archived, deleted (taken back from, never removed).

use std::path::PathBuf;

use mallee_threads::Conversation;

fn file(list: &str) -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    config.join("mallee").join(list)
}

/// Threads by id, one a line in ~/.config/mallee/<list>: "pinned", or "archived" (hidden from the sidebar, not deleted).
pub fn ids(list: &str) -> Vec<String> {
    std::fs::read_to_string(file(list)).unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

/// A list of threads, kept.
pub fn keep_ids(list: &str, ids: &[String]) -> Result<(), String> {
    let file = file(list);
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(file, ids.iter().map(|i| format!("{i}\n")).collect::<String>()).map_err(|e| e.to_string())
}

fn deleted_dir(agent: &str) -> Result<PathBuf, String> {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share"));
    let dir = data.join("mallee/deleted").join(agent);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// opencode keeps its threads in a database: the session exported into the deleted folder first (`opencode
/// import` takes it back), then deleted by opencode itself; never deleted unless the export was kept.
fn delete_opencode(c: &Conversation) -> Result<(), String> {
    let run = |args: &[&str]| std::process::Command::new("opencode").args(args).current_dir(if c.cwd.is_empty() { "/" } else { c.cwd.as_str() }).output().map_err(|e| format!("opencode: {e}"));
    let out = run(&["session", "export", &c.id])?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(format!("opencode could not export {}: {}", c.id, String::from_utf8_lossy(&out.stderr).trim()));
    }
    std::fs::write(deleted_dir("opencode")?.join(format!("{}.json", c.id)), &out.stdout).map_err(|e| e.to_string())?;
    let out = run(&["session", "delete", &c.id])?;
    if !out.status.success() {
        return Err(format!("opencode could not delete {}: {}", c.id, String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

/// A thread deleted: its file moved into `$XDG_DATA_HOME/mallee/deleted/<agent>/`, where it can be taken back
/// from, never removed. Only a file of its own (its name says its id); an agent that keeps every thread in one
/// file (a database) is refused, as moving that would take them all.
pub fn delete(c: &Conversation) -> Result<(), String> {
    if c.agent == "opencode" {
        return delete_opencode(c);
    }
    let name = c.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if c.id.is_empty() || !name.contains(&c.id) {
        return Err(format!("{} keeps its threads together: archive this one instead", c.agent));
    }
    let dir = deleted_dir(c.agent)?;
    std::fs::rename(&c.file, dir.join(&name)).map_err(|e| format!("{}: {e}", c.file.display()))?;
    // where it was, to be put back
    std::fs::write(dir.join(format!("{name}.from")), c.file.to_string_lossy().as_bytes()).map_err(|e| e.to_string())
}
