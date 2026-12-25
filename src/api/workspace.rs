use crate::{alone, board, branch, files, jobs, memory, remote::machine, removal};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Hooks,
    Popups,
    Popup {
        name: String,
    },
    PrivateDrafts {
        thread: String,
    },
    Recap {
        agent: String,
        id: String,
    },
    ToProtocol {
        target: super::PaneTarget,
    },
    ToTerminal {
        target: super::PaneTarget,
    },
    Helper {
        agent: String,
        task: String,
        model: Option<String>,
        effort: Option<String>,
        name: Option<String>,
        #[serde(default)]
        headless: bool,
    },
    Layout,
    Keys,
    SaveLayout {
        settings: std::collections::BTreeMap<String, String>,
    },
    UndoLayout,
    Screen {
        target: super::PaneTarget,
    },
    Interrupt {
        target: super::PaneTarget,
    },
    End {
        target: super::PaneTarget,
    },
    Answer {
        target: super::PaneTarget,
        shown: String,
        n: Option<Vec<u64>>,
        text: Option<String>,
    },
    Worktrees,
    RemoteWorktrees,
    NewContext {
        branch: Option<String>,
    },
    RenameTree {
        target: String,
        label: Option<String>,
    },
    Stack,
    Layer {
        name: String,
        #[serde(default)]
        insert: bool,
        #[serde(default)]
        worktree: bool,
    },
    Checkout {
        branch: String,
    },
    Unstack {
        branch: String,
    },
    Restack {
        #[serde(default)]
        abort: bool,
    },
    PrLines,
    New {
        branch: String,
        from: Option<String>,
        machine: Option<String>,
        prefix: Option<String>,
        with: Option<String>,
        #[serde(default)]
        say: String,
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
    ReopenTask { n: u32 },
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

pub(super) fn jobs_in(wt: &str) -> Result<Vec<crate::job::Job>, String> {
    Ok(jobs::list()?
        .into_iter()
        .filter(|j| j.run.wt == wt)
        .collect())
}

pub(super) fn prompt(p: &crate::mux::Pane, q: &crate::sub::Question) -> Value {
    let mut value = crate::asks::describe(&q.asks, &p.agent);
    value["shown"] = json!(crate::asks::shown_id(
        &p.id,
        &p.agent,
        &q.asks,
        q.request.as_deref()
    ));
    value["custom"] = json!(q.custom);
    if let Some(id) = &q.request {
        value["request"] = json!(id);
    }
    value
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
        let find = |target: super::PaneTarget| {
            super::recipients(wt)
                .into_iter()
                .find(|(t, _)| t == &target)
                .map(|(_, p)| p)
                .ok_or("Agent target changed")
        };
        Ok(match self {
            Self::Hooks => json!(crate::hooks::status()),
            Self::PrivateDrafts { thread } => {
                use crate::drafts::{self, Kept};
                use sha2::{Digest, Sha256};
                // Same checkout and conversation scope as App::path_of. Never claim a live editor's draft.
                let hash = Sha256::new().chain_update(wt.as_bytes()).chain_update([0]).chain_update(thread.as_bytes()).finalize();
                let scope = crate::config_file("terminal-drafts").join(hash.iter().map(|b|format!("{b:02x}")).collect::<String>());
                let mut choices = vec![];
                for path in drafts::available(&scope).map_err(super::err)? {
                    let state = match drafts::kind(&path) {
                        Kept::Unsent => "unsent",
                        Kept::Cleared => "cleared",
                        Kept::Sent => "possibly_sent",
                    };
                    let (_claim, input) = drafts::read(&scope, &path).map_err(super::err)?;
                    choices.push(json!({"state":state,"text":input.text,"images":input.images}));
                }
                Value::Array(choices)
            }
            Self::Recap { agent, id } => {
                let c = crate::readers::list(&agent, &[wt.into()]).into_iter().find(|c| c.id == id && c.cwd == wt).ok_or("Unknown thread")?;
                let turns = crate::readers::read(&c);
                json!(crate::recap::write(crate::recap::Kind::Whole, &agent, &turns).ok_or("Recap unavailable")?)
            }
            Self::ToTerminal { target } => json!(crate::sub::to_terminal(wt, &find(target)?, crate::halt::Who::of_command())?),
            Self::ToProtocol { target } => json!(crate::sub::to_protocol(wt, &find(target)?, crate::halt::Who::of_command())?),
            Self::Helper { agent, task, model, effort, name, headless } => {
                if !crate::mux::AGENTS.contains(&agent.as_str()) || task.trim().is_empty() || task.starts_with('-') {
                    return Err("Expected one provider and a task".into());
                }
                let mut args = vec![agent, "--new".into()];
                for (key, value) in [("--name", name), ("--model", model), ("--effort", effort)] {
                    if let Some(value) = value {
                        args.extend([key.into(), value]);
                    }
                }
                if headless {
                    args.push("--headless".into());
                }
                args.push(task);
                json!(crate::sub::start(wt, &args, None)?)
            }
            Self::Popup { name } => {
                let exe = crate::executable().map_err(super::err)?;
                let exe = exe.to_str().ok_or("Invalid CLI path")?;
                json!(crate::terminal::launch(root, &["/usr/bin/env".into(), "-u".into(), "TMUX".into(), "-u".into(), "TMUX_PANE".into(), exe.into(), "popup".into(), "open".into(), name])?)
            }
            Self::Layout => Value::String(crate::tui::settings::legacy(None,false)?),
            Self::SaveLayout { settings } => {
                let args=settings.into_iter().flat_map(|(id,value)|[id,value]).collect();
                Value::String(crate::tui::settings::legacy(Some(args),false)?)
            }
            Self::UndoLayout => Value::String(crate::tui::settings::legacy(None,true)?),
            Self::Popups | Self::Keys => {
                // Configuration validation and undo live in the CLI alongside the bindings.
                let mut cli = std::process::Command::new(crate::executable().map_err(super::err)?);
                match self {
                    Self::Popups => {
                        cli.args(["popup", "list"]);
                    }
                    Self::Keys => {
                        cli.args(["keys", "show"]);
                    }
                    _ => unreachable!(),
                }
                let result = cli.current_dir(root).output().map_err(super::err)?;
                if !result.status.success() {
                    return Err(String::from_utf8_lossy(&result.stderr).trim().into());
                }
                Value::String(String::from_utf8(result.stdout).map_err(super::err)?)
            }
            Self::Screen { target } => {
                let p = find(target)?;
                let screen = crate::mux::capture(&p.id);
                let question = crate::sub::observe(&p).1.map(|q| prompt(&p, &q));
                p.current(&crate::mux::try_all_panes()?)?;
                json!({"screen":screen,"question":question})
            }
            Self::Interrupt { target } => {
                crate::sub::interrupt(&find(target)?)?;
                Value::Null
            }
            Self::End { target } => {
                use crate::sub::Stopped;
                match crate::sub::stop_agent(&find(target)?, &[])? {
                    Stopped::All => Value::Null,
                    Stopped::Changed(_) => return Err("End the subagents first".into()),
                    Stopped::Part(why) => return Err(why),
                }
            }
            Self::Answer { target, shown, n, text } => {
                let p = find(target)?;
                crate::halt::asked(&p.id)?;
                let q = crate::sub::observe(&p).1.ok_or("No question pending")?;
                if !q.verified() || crate::asks::shown_id(&p.id, &p.agent, &q.asks, q.request.as_deref()).as_deref() != Some(&shown) {
                    return Err("Question changed. Read it again.".into());
                }
                let reply = match (n, text) {
                    (Some(ns), None) => {
                        crate::asks::changes(&q.asks, &ns)?;
                        crate::asks::Reply::Choices(ns)
                    }
                    (None, Some(t)) if q.custom && !t.trim().is_empty() => crate::asks::Reply::Words(t),
                    _ => return Err("Choose an option or enter a reply".into()),
                };
                crate::sub::by_command(&p, &q.asks, q.request.as_deref(), &reply)?;
                crate::sub::answer_shown(&p, &q, q.asks.ticked.clone(), reply)?;
                Value::Null
            }
            Self::Worktrees => json!(alone::worktrees(wt)),
            Self::RemoteWorktrees if super::side::enabled() => {
                json!(super::machines::read(wt, &machine::list()?, &mut Default::default()))
            }
            Self::RemoteWorktrees => json!(alone::machines(wt)),
            Self::NewContext { branch } => {
                let c = branch::new_worktree_context(root)?;
                let name = branch.map(|b| c.names.worktree(&b));
                let destination = name.as_ref().map(|b| branch::destination_path(&c.root, b, c.names.place.as_deref()));
                json!({"root":c.root, "checkout":c.checkout, "from":c.from, "current_from":c.current_from,
                    "prefix":c.names.prefix, "place":c.names.place,"branch":name,"destination":destination})
            }
            Self::RenameTree { target, label } => {
                let tree = mallee_branches::Repo::open(root)?.resolve(&target)?;
                let label = match label {
                    Some(name) if name.trim() == "--clear" => return Err("Use a null label to clear".into()),
                    Some(name) => name,
                    None => "--clear".into(),
                };
                json!(alone::run(&["rename".into(), tree.path.to_str().ok_or("Invalid target")?.into(), label])?)
            }
            Self::Stack => json!(crate::stack::layers(root)?),
            Self::PrLines => json!(crate::stack::pr_lines(&crate::stack::layers(root)?, root)),
            Self::Layer { name, insert, worktree } => {
                mallee_branches::check_branch(&name)?;
                let mut args = vec!["new".into(), name];
                if insert {
                    args.push("--insert".into())
                }
                if worktree {
                    args.push("--worktree".into())
                }
                json!(crate::stack::run_in(root, &args)?)
            }
            Self::Checkout { ref branch } | Self::Unstack { ref branch } => {
                mallee_branches::check_branch(branch)?;
                if !crate::stack::layers(root)?.iter().any(|l| l.branch == *branch) {
                    return Err("Not in this stack".into());
                }
                let op = if matches!(self, Self::Checkout { .. }) { "go" } else { "forget" };
                json!(crate::stack::run_in(root, &[op.into(), branch.clone()])?)
            }
            Self::Restack { abort } => {
                let mut args = vec!["restack".into()];
                if abort {
                    args.push("--abort".into())
                }
                json!(crate::stack::run_in(root, &args)?)
            }
            Self::New { branch, from, machine, prefix, with, say } => {
                if with.as_deref().is_some_and(|agent| agent != "shell" && !crate::mux::AGENTS.contains(&agent)) || (with.is_none() && !say.is_empty()) {
                    return Err("Choose a provider or shell for the first task".into());
                }
                let spec = branch::WorktreeSpec { checkout: wt.into(), branch, from, prefix, machine, with, say };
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
                json!(rows)
            }
            Self::Edits => {
                let mut counts = std::collections::HashMap::new();
                let layout = super::side::enabled();
                if layout {
                    for finding in super::remarks::findings(root)?.into_iter().filter(|f| f.state == "open") {
                        *counts.entry(finding.file).or_insert(0usize) += 1;
                    }
                }
                Value::Array(alone::checkout_edits(root)?
                    .into_iter()
                    .map(|f| {
                        use mallee_branches::Change;
                        let kind = match f.kind {
                            Change::Added => "added",
                            Change::Modified => "modified",
                            Change::Deleted => "deleted",
                        };
                        let mut row = json!({"path": f.path, "kind": kind, "added": f.added, "deleted": f.deleted});
                        if layout { row["findings"] = json!(counts.get(f.path.to_string_lossy().as_ref()).copied().unwrap_or(0)); }
                        row
                    })
                    .collect())
            },
            Self::Inbox => json!(alone::inbox(&[wt.to_string()])),
            Self::Jobs => json!(jobs_in(wt)?),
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
            Self::Tasks => json!(board::checked(&board())?),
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
            Self::ReopenTask { n } => {
                if !super::side::enabled() { return Err("Turn on New layout first.".into()); }
                let file = board();
                let _lock = files::turn(&file)?;
                json!(board::reopen(&file,n)?)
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
