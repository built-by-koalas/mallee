//! mallee sub board: the tasks an agent and its subs share. The main agent adds them and gives them
//! out (or a sub takes one), and each is marked done with what it came to. Kept as JSON in the
//! worktree's git folder, so nothing new shows in the repository; the sidebar reads it there.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Task {
    pub n: u32,
    pub what: String,
    /// the sub that has it (s25), "" while it waits to be taken
    pub by: String,
    /// Its name at assignment, for a sub that has since stopped.
    pub name: String,
    pub agent: String,
    pub done: bool,
    /// what it came to, said as it was marked done
    pub came_to: String,
}

impl Task {
    pub fn owner(&self) -> &str {
        if self.name.is_empty() { &self.by } else { &self.name }
    }
}

/// The board's file for a worktree: in its git folder (a worktree's own, not the main checkout's).
pub fn file(root: &str) -> PathBuf {
    let out = std::process::Command::new("git").args(["-C", root, "rev-parse", "--absolute-git-dir"]).output();
    let dir = out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    // outside git: beside the folder's other things mallee keeps, in the folder itself
    if dir.is_empty() { Path::new(root).join(".mallee-board.json") } else { Path::new(&dir).join("mallee-board.json") }
}

pub fn read(file: &Path) -> Vec<Task> {
    std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn write(file: &Path, tasks: &[Task]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(tasks).map_err(|e| e.to_string())?;
    // written whole and moved into place: the sidebar reading it never sees half a board
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, file)).map_err(|e| format!("mallee sub board: {e}"))
}

/// How a task stands, as a mark: ◻ to do, ◆ taken, ✓ done.
pub fn mark(t: &Task) -> &'static str {
    if t.done { "✓" } else if t.by.is_empty() { "◻" } else { "◆" }
}

/// The board, a line a task, as `mallee sub board` says it.
pub fn said(tasks: &[Task]) -> String {
    if tasks.is_empty() {
        return "the board is empty: mallee sub board add <task> puts one on it".into();
    }
    tasks
        .iter()
        .map(|t| {
            let who = if t.by.is_empty() { "to do".to_string() } else { format!("{} {}", t.owner(), t.agent) };
            let came = if t.came_to.is_empty() { String::new() } else { format!("\n      {}", t.came_to) };
            format!("{} {:<3} {:<48} {who}{came}", mark(t), t.n, t.what)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Adds a task; its number.
pub fn add(file: &Path, what: &str) -> Result<u32, String> {
    let mut tasks = read(file);
    let n = tasks.iter().map(|t| t.n).max().unwrap_or(0) + 1;
    tasks.push(Task { n, what: what.to_string(), ..Task::default() });
    write(file, &tasks)?;
    Ok(n)
}

/// Gives task n (the first to do, with none) to a sub; the task.
pub fn take(file: &Path, n: Option<u32>, by: &str, agent: &str, name: &str) -> Result<Task, String> {
    let mut tasks = read(file);
    let t = match n {
        Some(n) => tasks.iter_mut().find(|t| t.n == n).ok_or(format!("no task {n} on the board"))?,
        None => tasks.iter_mut().find(|t| t.by.is_empty() && !t.done).ok_or("nothing on the board waits to be taken")?,
    };
    if t.done {
        return Err(format!("task {} is done already", t.n));
    }
    if !t.by.is_empty() && t.by != by {
        return Err(format!("task {} is {}'s already", t.n, t.owner()));
    }
    (t.by, t.agent, t.name) = (by.to_string(), agent.to_string(), name.to_string());
    let t = t.clone();
    write(file, &tasks)?;
    Ok(t)
}

/// Marks task n done, with what it came to.
pub fn done(file: &Path, n: u32, came_to: &str) -> Result<Task, String> {
    let mut tasks = read(file);
    let t = tasks.iter_mut().find(|t| t.n == n).ok_or(format!("no task {n} on the board"))?;
    (t.done, t.came_to) = (true, came_to.to_string());
    let t = t.clone();
    write(file, &tasks)?;
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_is_added_taken_and_done() {
        let f = std::env::temp_dir().join(format!("mallee-board-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&f);
        assert_eq!((add(&f, "refactor Ctx").unwrap(), add(&f, "tests").unwrap()), (1, 2));
        assert_eq!(take(&f, None, "s25", "codex", "refactor").unwrap().n, 1, "the first to do");
        assert!(take(&f, Some(1), "s26", "agy", "tests").is_err(), "another's already");
        assert_eq!(take(&f, None, "s26", "agy", "tests").unwrap().n, 2);
        assert!(take(&f, None, "s27", "grok", "docs").is_err(), "none waits");
        done(&f, 1, "one Ctx now").unwrap();
        let tasks = read(&f);
        assert_eq!(tasks.iter().map(mark).collect::<Vec<_>>(), ["✓", "◆"]);
        assert!(said(&tasks).contains("one Ctx now"));
        assert!(said(&tasks).contains("refactor codex"));
        assert_eq!(tasks[0].by, "s25");
        std::fs::remove_file(&f).unwrap();
    }
}
