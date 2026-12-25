use crate::{alone, board, branch, files, jobs, memory, remote::machine, removal};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Worktrees,
    New {
        branch: String,
        from: Option<String>,
        machine: Option<String>,
        prefix: Option<String>,
    },
    Removal {
        target: String,
    },
    Remove {
        target: String,
        stamp: String,
        #[serde(default)]
        include_ignored: bool,
    },
    Prefix {
        prefix: String,
    },
    Machines,
    MachineAdd {
        name: String,
        ssh: String,
    },
    MachineRemove {
        name: String,
    },
    Map {
        name: String,
        path: Option<String>,
    },
    Location {
        name: String,
    },
    File {
        path: String,
    },
    Diff {
        path: String,
        #[serde(default)]
        uncommitted: bool,
    },
    Edits,
    Inbox,
    Jobs,
    Launch {
        name: String,
        argv: Vec<String>,
        cwd: Option<String>,
    },
    Logs {
        name: String,
        run: String,
    },
    History {
        name: String,
        run: String,
    },
    Stop {
        name: String,
        run: String,
    },
    Clear {
        name: String,
        run: String,
    },
    Tasks,
    AddTask {
        what: String,
    },
    TakeTask {
        n: u32,
        target: super::PaneTarget,
    },
    Done {
        n: u32,
        result: String,
    },
    Memory,
    Remember {
        global: bool,
        fact: String,
        #[serde(default)]
        from: String,
    },
    Forget {
        global: bool,
        expected: memory::Fact,
    },
}

impl Action {
    pub(super) fn execute(self, root: &Path) -> Result<Value, String> {
        let wt = root.to_str().ok_or("Invalid workspace")?;
        let board = || board::file(wt);
        let task = |n: u32| {
            board::read(&board())
                .into_iter()
                .find(|t| t.n == n && !t.done)
                .ok_or("Task no longer active")
        };
        let current = |name: &str, run: &str| jobs::current(wt, name, Some(run));
        Ok(match self {
            Self::Worktrees => json!(alone::worktrees(wt)),
            Self::New { branch, from, machine, prefix } => {
                let spec = branch::WorktreeSpec { checkout: wt.into(), branch, from, prefix, machine, ..Default::default() };
                json!(alone::create_worktree(&spec)?)
            }
            Self::Removal { target } => json!(removal::preview(wt, &target)?),
            Self::Remove { target, stamp, include_ignored } => json!(removal::remove(wt, &target, Some(&stamp), include_ignored)?),
            Self::Prefix { prefix } => json!(branch::set_prefix(root, &prefix)?),
            Self::Machines => json!(machine::list()?),
            Self::MachineAdd { name, ssh } => json!(machine::add(&name, &ssh)?),
            Self::MachineRemove { name } => json!(machine::remove(&name)?),
            Self::Map { name, path } => json!(machine::map(wt, &name, path.as_deref())?),
            Self::Location { name } => json!(machine::folder(wt, &name)?),
            Self::File { ref path } | Self::Diff { ref path, .. } => {
                if path.is_empty() || Path::new(path).components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
                    return Err("Expected a relative file path".into());
                }
                let mut at = root.to_owned();
                for part in Path::new(path).components() {
                    at.push(part);
                    match at.symlink_metadata() {
                        Ok(m) if m.is_symlink() => return Err("Cannot follow symlinks".into()),
                        Ok(m) if !m.is_file() && !m.is_dir() => return Err("Expected a regular file".into()),
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                        _ => {}
                    }
                }
                let rows = match self {
                    Self::File { .. } => {
                        let (mut file, len, _) = crate::phone_review::open_checked(root, path)?;
                        alone::read_opened_file(&mut file, len, path)?
                    }
                    Self::Diff { uncommitted: true, .. } => alone::uncommitted_diff(root, path)?,
                    _ => alone::checkout_diff(root, path)?,
                };
                Value::Array(rows.into_iter().map(|r| json!({"kind":r.kind,"text":r.text,"old":r.old,"new":r.new,"threads":r.threads})).collect())
            }
            Self::Edits => Value::Array(
                alone::checkout_edits(root)?
                    .into_iter()
                    .map(|f| {
                        use mallee_branches::Change;
                        let kind = match f.kind {
                            Change::Added => "added",
                            Change::Modified => "modified",
                            Change::Deleted => "deleted",
                        };
                        json!({"path": f.path, "kind": kind, "added": f.added, "deleted": f.deleted})
                    })
                    .collect(),
            ),
            Self::Inbox => json!(alone::inbox(&[wt.to_string()])),
            Self::Jobs => json!(jobs::list()?.into_iter().filter(|j| j.run.wt == wt).collect::<Vec<_>>()),
            Self::Launch { name, argv, cwd } => json!(jobs::launch(wt, &name, Some(cwd.as_deref().unwrap_or(".")), &[], &argv)?),
            Self::Logs { name, run } => json!(jobs::output(&current(&name, &run)?, "-")?),
            Self::History { name, run } => json!(jobs::history(&current(&name, &run)?)?),
            Self::Stop { name, run } => json!(jobs::stop(wt, &name, Some(&run))?),
            Self::Clear { name, run } => {
                let job = current(&name, &run)?;
                if job.status.live() {
                    return Err("Stop the job before clearing it".into());
                }
                jobs::close(&job)?;
                Value::Null
            }
            Self::Tasks => json!(board::read(&board())),
            Self::AddTask { what } => {
                if what.trim().is_empty() {
                    return Err("Expected task description".into());
                }
                let file = board();
                let _lock = files::turn(&file)?;
                json!(board::add(&file, &what)?)
            }
            Self::TakeTask { n, target } => {
                let file = board();
                let _lock = files::turn(&file)?;
                let (_, pane) = super::recipients(wt).into_iter().find(|(p, q)| p == &target && !q.parent.is_empty()).ok_or("Subagent changed")?;
                json!(board::take(&file, Some(n), &crate::sub::id_of(&pane.id), &[pane])?)
            }
            Self::Done { n, result } => {
                let file = board();
                let _lock = files::turn(&file)?;
                task(n)?;
                json!(board::done(&file, n, &result)?)
            }
            Self::Memory => json!(memory::listed_in(root)),
            Self::Remember { global, fact, from } => {
                if fact.trim().is_empty() {
                    return Err("Expected a fact".into());
                }
                let file = if global { memory::global_file() } else { memory::repo_file_in(root).ok_or("No repository")? };
                json!(memory::add(&file, &fact, &from)?)
            }
            Self::Forget { global, expected } => json!(memory::rm_fact_in(root, global, &expected)?),
        })
    }
}
