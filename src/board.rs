//! mallee sub board: the tasks an agent and its subs share. The main agent adds them and gives them
//! out (or a sub takes one), and each is marked done with what it came to. Kept as JSON in the
//! worktree's git folder, so nothing new shows in the repository; the sidebar reads it there.

use crate::{mux::Pane, sub::id_of};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Task {
    pub n: u32,
    pub what: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<u32>,
    /// the sub that has it (s25), "" while it waits to be taken
    pub by: String,
    /// Its name at assignment, for a sub that has since stopped.
    pub name: String,
    /// A new tmux server can issue the same pane number to someone else.
    pub pid: u32,
    pub agent: String,
    pub done: bool,
    /// what it came to, said as it was marked done
    pub came_to: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attempts: Vec<Assignment>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Assignment {
    pub agent: String,
    pub thread: Option<String>,
    pub started: i64,
    pub ended: Option<i64>,
}

impl Task {
    fn begin(&mut self, p: &Pane, at: i64) {
        if !p.machine.is_empty() { return; }
        self.attempts.push(Assignment {
            agent: p.agent.clone(), thread: (!p.conversation().is_empty()).then(|| p.conversation().to_owned()),
            started: at, ended: None,
        });
    }

    fn end(&mut self, at: i64) {
        if let Some(a) = self.attempts.last_mut() { a.ended.get_or_insert(at); }
    }

    fn holder(&mut self, p: &Pane) {
        self.pid = p.pid;
        self.agent.clone_from(&p.agent);
        self.name = p.actor().into();
    }

    pub fn held_by(&self, pane: &str, pid: u32) -> bool {
        // tmux 3.8 gives no pid (0) once the pane's program ended
        (self.pid == 0 || pid == 0 || self.pid == pid) && id_of(pane) == self.by
    }

    pub(crate) fn who(&self, panes: &[Pane]) -> String {
        if let Some(p) = panes.iter().find(|p| self.held_by(&p.id, p.pid)) {
            return p.actor().to_string();
        }
        if self.name.is_empty() { self.by.clone() } else { format!("{} (last)", self.name) }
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
    checked(file).unwrap_or_default()
}

/// Only a missing board is empty. Never replace unreadable tasks on an add.
pub(crate) fn checked(file: &Path) -> Result<Vec<Task>, String> {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !file.is_symlink() => return Ok(vec![]),
        Err(e) => return Err(format!("Couldn't read tasks: {e}. Nothing was changed.")),
    };
    serde_json::from_slice(&bytes).map_err(|e| {
        format!("Couldn't read tasks at line {}, column {}. Nothing was changed.", e.line(), e.column())
    })
}

fn write(file: &Path, tasks: &[Task]) -> Result<(), String> {
    use std::io::Write;
    let text = serde_json::to_string_pretty(tasks).map_err(|e| e.to_string())?;
    // A handoff can update another checkout. Never write through an existing temporary path.
    tempfile::NamedTempFile::new_in(file.parent().unwrap_or(Path::new("."))).and_then(|mut tmp| {
        tmp.write_all(text.as_bytes())?;
        tmp.persist(file)?;
        Ok(())
    }).map_err(|e| format!("mallee sub board: {e}"))
}

/// How a task stands, as a mark: ◻ to do, ◆ taken, ✓ done.
pub fn mark(t: &Task) -> &'static str {
    if t.done { "✓" } else if t.by.is_empty() { "◻" } else { "◆" }
}

/// The board, a line a task, as `mallee sub board` says it.
pub fn said(tasks: &[Task], panes: &[Pane]) -> String {
    if tasks.is_empty() {
        return "the board is empty: mallee sub board add <task> puts one on it".into();
    }
    tasks
        .iter()
        .map(|t| {
            let mut who = if t.by.is_empty() { "to do".to_string() } else { t.who(panes) };
            if !t.agent.is_empty() && t.agent != who { who.push(' '); who.push_str(&t.agent); }
            let came = if t.came_to.is_empty() { String::new() } else { format!("\n      {}", t.came_to) };
            format!("{} {:<3} {:<48} {who}{came}", mark(t), t.n, t.what)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Adds a task; its number.
pub fn add(file: &Path, what: &str) -> Result<u32, String> {
    add_after(file, what, None)
}

pub(crate) fn add_after(file: &Path, what: &str, after: Option<u32>) -> Result<u32, String> {
    let mut tasks = checked(file)?;
    if let Some(id) = after && !tasks.iter().any(|t| t.n == id) {
        return Err(format!("No prerequisite task {id}"));
    }
    let n = tasks.iter().map(|t| t.n).max().unwrap_or(0) + 1;
    tasks.push(Task { n, after, what: what.to_string(), ..Task::default() });
    write(file, &tasks)?;
    Ok(n)
}

/// Gives task n (the first to do, with none) to a sub; the task.
pub fn take(file: &Path, n: Option<u32>, by: &str, panes: &[Pane]) -> Result<Task, String> {
    let mut tasks = checked(file)?;
    let i = match n {
        Some(n) => tasks.iter().position(|t| t.n == n).ok_or(format!("no task {n} on the board"))?,
        None => tasks.iter().position(|t| t.by.is_empty() && !t.done && ready(&tasks, t).is_ok()).ok_or("nothing on the board is ready")?,
    };
    ready(&tasks, &tasks[i])?;
    let t = &mut tasks[i];
    if t.done {
        return Err(format!("task {} is done already", t.n));
    }
    let holder = panes.iter().find(|p| id_of(&p.id) == by);
    if !t.by.is_empty() && (t.by != by || (t.pid != 0 && holder.is_none_or(|p| p.pid != t.pid))) {
        return Err(format!("task {} is {}'s already", t.n, t.who(panes)));
    }
    if t.by.is_empty() && let Some(p) = holder.filter(|p| !p.parent.is_empty()) { t.begin(p, crate::session::now()); }
    t.by = by.to_string();
    if let Some(p) = holder { t.holder(p); }
    let t = t.clone();
    write(file, &tasks)?;
    Ok(t)
}

// Hold the same writer lock as take/done across the first delivery. Until
// that succeeds there is nothing to roll back, even if the server exits.
pub(crate) struct Starting {
    _lock: std::fs::File,
    _names: std::fs::File,
    file: PathBuf,
    root: String,
    seen: Task,
}

pub(crate) fn starting(root: &str, n: u32, words: &str) -> Result<Starting, String> {
    // Same order as MCP. CLI board and handoff take names, workspace takes the file.
    let names = crate::sub::names::lock()?;
    let file = file(root);
    let lock = crate::files::turn(&file)?;
    let seen = available(&file, n, words)?;
    Ok(Starting { _lock: lock, _names: names, file, root: root.to_owned(), seen })
}

pub(crate) fn available(file: &Path, n: u32, words: &str) -> Result<Task, String> {
    let tasks = checked(file)?;
    let t = tasks.iter().find(|t| t.n == n && !t.done && t.by.is_empty() && t.what == words)
        .ok_or("The task changed or is no longer open. Check Tasks again.")?;
    ready(&tasks, t)?;
    Ok(t.clone())
}

impl Starting {
    pub(crate) fn assign(self, p: &Pane) -> Result<(), String> {
        if p.folder() != self.root || !p.machine.is_empty() || !p.parent.is_empty() || p.id.is_empty() {
            return Err("The agent changed.".into());
        }
        let mut tasks = checked(&self.file)?;
        let t = tasks.iter_mut().find(|t| **t == self.seen).ok_or("The task changed.")?;
        t.begin(p, crate::session::now());
        t.by = id_of(&p.id);
        t.holder(p);
        write(&self.file, &tasks)
    }
}

/// As it was before `take`, for a task that was neither sent to its sub nor kept for it. Not where it changed since: done, or
/// handed on with its sub.
pub(crate) fn put_back(file: &Path, was: Task, taken: &Task) -> Result<(), String> {
    let mut tasks = checked(file)?;
    let Some(t) = tasks.iter_mut().find(|t| **t == *taken) else { return Ok(()) };
    *t = was;
    write(file, &tasks)
}

/// Transfer current work only. Completed tasks still credit the original agent.
pub(crate) fn handoff(files: &[PathBuf], old: &Pane, new: &Pane) -> Result<(), String> {
    let mut moved: Vec<(&Path, Vec<Task>)> = Vec::new();
    for file in files {
        let before = read(file);
        let held = |t: &Task| !t.done && t.held_by(&old.id, old.pid);
        if !before.iter().any(held) { continue; }
        let mut tasks = before.clone();
        for t in tasks.iter_mut().filter(|t| held(t)) {
            let at = crate::session::now();
            t.end(at);
            t.begin(new, at);
            t.by = id_of(&new.id);
            t.pid = new.pid;
            t.name.clone_from(&old.name);
            t.agent.clone_from(&new.agent);
        }
        if let Err(e) = write(file, &tasks) {
            // The original pane stays open when a switch fails.
            for (path, original) in moved {
                write(path, &original).map_err(|why| format!("{e}, could not restore {}: {why}", path.display()))?;
            }
            return Err(e);
        }
        moved.push((file, before));
    }
    Ok(())
}

fn ready(tasks: &[Task], task: &Task) -> Result<(), String> {
    if let Some(id) = task.after && !tasks.iter().any(|t| t.n == id && t.done) {
        return Err(format!("Task {} waits for task {id}",task.n));
    }
    Ok(())
}

/// Marks task n done, with what it came to.
pub fn done(file: &Path, n: u32, came_to: &str) -> Result<Task, String> {
    let mut tasks = checked(file)?;
    let i = tasks.iter().position(|t| t.n == n).ok_or(format!("no task {n} on the board"))?;
    ready(&tasks, &tasks[i])?;
    let t = &mut tasks[i];
    t.end(crate::session::now());
    (t.done, t.came_to) = (true, came_to.to_string());
    let t = t.clone();
    write(file, &tasks)?;
    Ok(t)
}

/// Return a completed task to the unassigned list without erasing its history.
pub(crate) fn reopen(file: &Path, n: u32) -> Result<Task, String> {
    let mut tasks = checked(file)?;
    if tasks.iter().any(|t| t.after == Some(n) && (t.done || !t.by.is_empty())) {
        return Err("Reopen or finish dependent work before reopening this prerequisite".into());
    }
    let t = tasks.iter_mut().find(|t|t.n == n && t.done).ok_or("That task is no longer done.")?;
    *t = Task { n, after: t.after, what: std::mem::take(&mut t.what), attempts: std::mem::take(&mut t.attempts), ..Default::default() };
    let task = t.clone();
    write(file,&tasks)?;
    Ok(task)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_moves_only_the_live_panes_open_work() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("board.json");
        let old = Pane { id: "%11".into(), pid: 50, name: "search".into(), agent: "claude".into(), ..Default::default() };
        let new = Pane { id: "%12".into(), pid: 51, agent: "codex".into(), ..Default::default() };
        let active = Task { by: "s11".into(), pid: 50, agent: "claude".into(), ..Task::default() };
        let done = Task { done: true, ..active.clone() };
        let stale = Task { pid: 49, ..active.clone() };
        write(&file, &[active, done.clone(), stale.clone()]).unwrap();
        let other = dir.path().join("unrelated");
        std::os::unix::fs::symlink(&other, file.with_extension("json.tmp")).unwrap();
        handoff(std::slice::from_ref(&file), &old, &new).unwrap();
        assert!(!other.exists());
        let tasks = read(&file);
        assert!(tasks[0].held_by("%12", 51));
        assert_eq!((&*tasks[0].name, &*tasks[0].agent), ("search", "codex"));
        assert_eq!(tasks[1..], [done, stale]);
    }

    #[test]
    fn attempts_follow_handoffs_and_close_once() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("board.json");
        let pane = |id: &str, session: &str| Pane { id: id.into(), agent: "claude".into(), parent: "%1".into(), agent_session: session.into(), ..Default::default() };
        let panes = [pane("%2", "a"), pane("%3", "b")];
        add(&f, "check").unwrap();
        for _ in 0..2 { take(&f, Some(1), "s2", &panes).unwrap(); }
        handoff(std::slice::from_ref(&f), &panes[0], &panes[1]).unwrap();
        let t = done(&f, 1, "verified").unwrap();
        assert_eq!(t.attempts.len(), 2);
        assert_eq!(t.attempts[0].thread.as_deref(), Some("a"));
        assert_eq!(t.attempts[0].ended, Some(t.attempts[1].started));
        assert_eq!(t.attempts[1].thread.as_deref(), Some("b"));
        assert!(t.attempts[1].ended.is_some());
    }

    #[test]
    fn a_task_is_added_taken_and_done() {
        let f = std::env::temp_dir().join(format!("mallee-board-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&f);
        assert_eq!((add(&f, "refactor Ctx").unwrap(), add(&f, "tests").unwrap()), (1, 2));
        let mut panes = [Pane { id: "%25".into(), pid: 42, agent: "codex".into(), name: "refactor".into(), ..Default::default() }];
        assert_eq!(take(&f, None, "s25", &panes).unwrap().n, 1, "the first to do");
        panes[0].name = "cleanup".into();
        assert_eq!(take(&f, Some(1), "s26", &panes).unwrap_err(), "task 1 is cleanup's already");
        let was = read(&f).remove(1);
        let taken = take(&f, None, "s26", &panes).unwrap();
        put_back(&f, was.clone(), &taken).unwrap();
        assert_eq!(read(&f)[1], was);
        assert_eq!(take(&f, None, "s26", &panes).unwrap().n, 2);
        assert!(take(&f, None, "s27", &panes).is_err(), "none waits");
        done(&f, 1, "one Ctx now").unwrap();
        let tasks = read(&f);
        assert_eq!(tasks.iter().map(mark).collect::<Vec<_>>(), ["✓", "◆"]);
        // (done meanwhile, it stays so)
        put_back(&f, Task { n: 1, ..Task::default() }, &Task { done: false, came_to: String::new(), ..tasks[0].clone() }).unwrap();
        assert_eq!(read(&f), tasks);
        assert!(said(&tasks, &panes).contains("one Ctx now"));
        assert!(said(&tasks, &panes).contains("cleanup codex"));
        assert!(said(&tasks, &[]).contains("refactor (last) codex"));
        assert!(tasks[0].held_by("%25", 42));
        panes[0].pid = 43;
        assert!(!tasks[0].held_by("%25", 43));
        assert!(said(&tasks, &panes).contains("refactor (last) codex"));
        panes[0].pid = 0;
        assert!(said(&tasks, &panes).contains("cleanup codex"), "its program ended");
        assert_eq!(tasks[0].by, "s25");
        std::fs::remove_file(&f).unwrap();
    }
}

#[test]
fn dependency_survives_reopen_and_blocks_delivery_and_completion() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("board");
    assert!(add_after(&f, "cycle", Some(1)).is_err());
    let a = add(&f, "prepare").unwrap();
    let b = add_after(&f, "inspect", Some(a)).unwrap();
    assert!(take(&f, Some(b), "you", &[]).is_err());
    assert!(done(&f, b, "too soon").is_err());
    done(&f, a, "ready").unwrap();
    take(&f, Some(b), "you", &[]).unwrap();
    done(&f, b, "verified").unwrap();
    assert!(reopen(&f, a).is_err());
    assert_eq!(reopen(&f, b).unwrap().after, Some(a));
}
