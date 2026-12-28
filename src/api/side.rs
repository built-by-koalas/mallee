use super::inbox::{Waiting,Kind as WaitKind};
use super::{Backend, Result, Thread, ThreadKey, artifacts, factory, readers};
use crate::{catalog::Sources, home, kept, places};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Asks,
    Working,
    Failed,
    Stopped,
    Done,
    #[default]
    Idle,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Project,
    State,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Heading,
    Project,
    Worktree,
    More,
    Thread,
    Run,
    Design,
    Note,
    New,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemotePane {
    #[serde(default)]
    pub address: Option<String>,
    pub target: String,
    pub pane: String,
    pub offline: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Row {
    pub kind: Kind,
    pub depth: u8,
    pub id: String,
    pub name: String,
    pub note: String,
    pub agent: Option<String>,
    pub thread: Option<ThreadKey>,
    pub machine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemotePane>,
    pub pinned: bool,
    pub state: Option<State>,
    pub folded: bool,
    pub hidden: bool,
    pub address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsent: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub saved: bool,
    pub count: u32,
    pub project: String,
}
impl Row {
    pub(super) fn live_local(&self, key: &ThreadKey) -> bool {
        self.kind == Kind::Thread && self.thread.as_ref() == Some(key)
            && self.remote.is_none() && self.address.is_some()
    }

    fn new(kind: Kind, depth: u8, project: &str, id: String, name: String) -> Self {
        Self {
            kind,
            depth,
            id,
            name,
            project: project.into(),
            note: String::new(),
            agent: None,
            thread: None,
            machine: None,
            remote: None,
            pinned: false,
            state: None,
            folded: false,
            hidden: false,
            address: None,
            moved_from: None,
            unsent: false,
            saved: false,
            count: 0,
        }
    }
}
pub fn enabled() -> bool {
    crate::tui::display_source()
        .ok()
        .and_then(|s| s.parse::<toml::Table>().ok())
        .and_then(|t| t.get("new-layout")?.as_bool())
        .unwrap_or(false)
}
pub fn group() -> Group {
    if kept::ListOptions::read().frame_state {
        Group::State
    } else {
        Group::Project
    }
}
/// Remove only the exact entry from recent projects. A disconnected disk can come back.
pub fn forget_missing(project: &str) -> Result<()> {
    forget_project(project, true)
}

pub(super) fn forget_project(project: &str, missing_only: bool) -> Result<()> {
    if !enabled() { return Err("Turn on New layout first.".into()); }
    let file = crate::config_file("projects");
    let _turn = crate::files::turn(&file)?;
    let was = crate::files::read(&file)?;
    if !was.lines().any(|line| line == project) {
        return Err("This folder is not in recent projects.".into());
    }
    let path = Path::new(project);
    if missing_only {
        if !super::panes::missing_checkout(path) {
            return Err("This folder is available again or cannot be checked. The project was kept.".into());
        }
    } else if !path.is_absolute() || path.parent().is_none() || !path.is_dir() {
        return Err("Choose a listed local project.".into());
    }
    let keep: String = was.split_inclusive('\n').filter(|line| line.trim_end_matches(['\r', '\n']) != project).collect();
    crate::files::write(&file, &keep)
}

pub fn set(g: Option<Group>, fold: Option<(String, bool)>) -> Result<()> {
    if !enabled() {
        return Err("Turn on New layout first.".into());
    }
    if let Some((id, yes)) = fold {
        if id.is_empty() || id.chars().any(char::is_control) {
            return Err("Expected a sidebar row.".into());
        }
        // More starts folded, so only exceptions need saving.
        kept::set("frame-folds", &id, yes != id.starts_with("more:"))?;
    }
    if let Some(g) = g {
        kept::ListOptions::change(|o| o.frame_state = g == Group::State)?;
    }
    Ok(())
}
fn name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_owned(), |s| s.to_string_lossy().into_owned())
}
fn location(machine: &str, detail: &str) -> String {
    if detail.is_empty() { machine.to_owned() } else { format!("{machine} · {detail}") }
}
fn key(t: &Thread) -> ThreadKey {
    ThreadKey {
        agent: t.agent.clone(),
        id: t.id.clone(),
        cwd: t.cwd.clone(),
    }
}
// Unattended folders and remote hosts follow the dashboard's slow history cadence.
#[derive(Default)]
pub(super) struct Background {
    pub tracker: super::news::Tracker,
    pub news: Vec<super::news::News>,
    last: Option<std::time::Instant>,
    history: Vec<readers::Conversation>,
}
pub struct WindowState {
    pub rows: Vec<Row>,
    pub machines: Vec<super::machines::Machine>,
    pub waiting: Vec<Waiting>,
    pub news: Vec<super::news::News>,
}
pub(super) struct Catalog {
    pub machines: Vec<super::machines::Machine>,
    pub signals: super::news::Snapshot,
    pub waiting: Vec<Waiting>,
    pub threads: Vec<Thread>,
    pub rows: Vec<Row>,
    pub revisions: BTreeMap<String, String>,
}
impl Backend {
    pub fn everywhere() -> Result<Self> {
        let mut backend = Self::open(&std::env::current_dir().map_err(super::err)?)?;
        backend.all = true;
        Ok(backend)
    }
    pub fn side(&mut self, group: Group) -> Result<Vec<Row>> {
        if !enabled() {
            return Err("Turn on New layout first.".into());
        }
        Ok(self.catalog(group)?.rows)
    }
    /// Read both views in the same pass, including threads hidden by collapsed groups.
    pub fn side_and_machines(&mut self) -> Result<(Vec<Row>, Vec<super::machines::Machine>)> {
        let c = self.window_catalog()?;
        Ok((c.rows, c.machines))
    }
    /// Poll once per frame so the inbox, notices and sidebar describe the same activity.
    pub fn polling_window(root: &Path) -> Result<Self> {
        let mut backend = Self::open(root)?;
        backend.polling_window = true;
        Ok(backend)
    }
    pub fn window_state(&mut self) -> Result<WindowState> {
        let c = self.window_catalog()?;
        Ok(WindowState {
            rows: c.rows, machines: c.machines, waiting: c.waiting,
            news: self.notices.poll(c.signals)?,
        })
    }
    fn window_catalog(&mut self) -> Result<Catalog> {
        if !enabled() {
            return Err("Turn on New layout first.".into());
        }
        let mut c = self.catalog(group())?;
        c.machines.insert(0, super::machines::Machine {
            name: "local".into(),
            answers: true,
            since: None,
            projects: c.revisions.keys().cloned().collect(),
            threads: c.threads.iter().map(key).collect(),
        });
        Ok(c)
    }
    pub(super) fn catalog(&mut self, group: Group) -> Result<Catalog> {
        // Keep Git's order and the same checkout snapshot used to assign threads to projects.
        let mut checkouts = Vec::new();
        let (paths, sources) = Sources::read_with_checkouts(&self.root, |trees, git, saved| checkouts.push((trees.to_vec(), git, saved)));
        let conversations = if let Some(bg) = &mut self.background {
            if bg
                .last
                .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(9))
            {
                bg.history = readers::list_all(&paths);
                bg.last = Some(std::time::Instant::now());
            }
            bg.history.clone()
        } else {
            readers::list_for_window(&paths, self.polling_window)
        };
        let local = home::sidebar(&sources, conversations);
        let known=mallee_machines::machines::Store::mallee().all().unwrap_or_default();
        let mut summary=BTreeMap::new();
        let mut rows = vec![];
        let mut threads = vec![];
        let mut seen = HashSet::new();
        let mut revisions = BTreeMap::new();
        let folds = kept::ids("frame-folds");
        let closed = |id: &str| folds.contains(&id.to_owned()) != id.starts_with("more:");
        let order = kept::ids("order");
        let sort = kept::ListOptions::read().sort;
        let stopped = kept::ids("stopped");
        let archived = kept::ids("archived");
        let apps = self.registry.installed()?;
        let mut runs: Vec<_> = apps
            .iter()
            .flat_map(|(_, s)| s.records.iter())
            .flat_map(|r| &r.runs)
            .map(|j| &j.run)
            .collect();
        let mut saved = vec![];
        for (root, (_, git, _)) in sources.roots.iter().zip(&mut checkouts) {
            // A broken Mallee config can prevent Repo::open even inside Git.
            *git = *git || crate::notes::repo_dir_in(Path::new(root)).is_some();
            if *git {
                saved.extend(factory::runs(Path::new(root))?);
            }
        }
        runs.extend(&saved);
        let mut waiting: Vec<_> = saved.iter().filter_map(|r| Waiting::run(r,None)).collect();
        for (app, state) in &apps {
            waiting.extend(state.records.iter().flat_map(|r| &r.runs)
                .filter_map(|job|Waiting::run(&job.run,Some((&app.name,job)))));
        }
        let mut signals = super::news::Snapshot::default();
        for entry in local.iter().filter(|e|e.row.koala && !e.archived) {
            let key=ThreadKey {agent:entry.row.agent.clone(),id:entry.row.thread.clone(),cwd:entry.head.cwd.clone()};
            let state=match entry.row.state {
                home::State::Asks => {waiting.push(Waiting::local(key.clone(),entry)?); State::Asks},
                home::State::Working=>State::Working, home::State::Failed=>State::Failed,
                home::State::Unread=>State::Done, home::State::Idle=>State::Idle
            };
            signals.local(entry,key,state);
        }
        for (i, (project, (mut trees, git, saved_project))) in sources.roots.iter().zip(checkouts).enumerate() {
            let mut items = vec![];
            let mut project_row = Row::new(
                Kind::Project,
                0,
                project,
                format!("project:{project}"),
                name(project),
            );
            project_row.saved = saved_project;
            let mut members = vec![];
            for entry in &local {
                let h = &entry.head;
                if sources.folders.get(&h.cwd) != Some(&i)
                    || entry.row.koala
                    || entry.archived
                    || archived.contains(&h.id)
                {
                    continue;
                }
                let mut t = Thread {
                    agent: h.agent.clone(),
                    id: if h.id.is_empty() {
                        entry.row.thread.clone()
                    } else {
                        h.id.clone()
                    },
                    cwd: h.cwd.clone(),
                    project: project.clone(),
                    model: h.model.clone(),
                    running: h.running,
                    title: entry.row.title.clone(),
                    latest: h.said.clone(),
                    active: h.active.clone(),
                    parent: entry.row.parent.clone(),
                    asks: entry.row.asks.clone(),
                    state: match entry.row.state {
                        home::State::Asks => State::Asks,
                        home::State::Working => State::Working,
                        home::State::Failed => State::Failed,
                        home::State::Unread => State::Done,
                        home::State::Idle => State::Idle,
                    },
                };
                if t.state != State::Asks && stopped.contains(&entry.row.thread) {
                    t.state = State::Stopped;
                }
                if !matches!(t.state, State::Asks | State::Stopped)
                    && entry.pane.as_ref().is_some_and(|p| {
                        p.alive == Some(false)
                            && matches!(p.state.as_str(), "busy" | "working" | "run" | "failed")
                    })
                {
                    t.state = State::Failed;
                }
                let identity = key(&t);
                let related: Vec<_> = runs
                    .iter()
                    .copied()
                    .filter(|r| r.origin_thread.as_ref() == Some(&identity))
                    .collect();
                if entry.row.state == home::State::Asks {
                    waiting.push(Waiting::local(identity.clone(),entry)?);
                }
                signals.local(entry,identity.clone(),t.state);
                if let Some(q) = waiting.iter().find(|q| q.thread.as_ref() == Some(&identity)) {
                    t.state = State::Asks;
                    t.asks = Some(q.title.split_whitespace().collect::<Vec<_>>().join(" "));
                }
                if entry.away && t.state != State::Asks || !seen.insert(key(&t)) {
                    continue;
                }
                let mut row = Row::new(
                    Kind::Thread,
                    if git { 2 } else { 1 },
                    project,
                    format!("thread:{}", super::stamp(&key(&t))?),
                    t.title.clone(),
                );
                row.address = Some(entry.row.thread.clone());
                row.thread = Some(identity);
                row.agent = Some(t.agent.clone());
                row.state = Some(t.state);
                row.pinned = entry.row.pinned;
                row.machine = (entry.row.machine != "local" && !entry.row.machine.is_empty())
                    .then(|| entry.row.machine.clone());
                let rank = if sort == kept::Sort::Manual {
                    order.iter().position(|id| id == &t.id)
                } else {
                    None
                };
                let active = if sort == kept::Sort::Started {
                    readers::thread::begun(&h.conv)
                } else {
                    entry.row.active
                };
                members.push((row, t.running, rank.unwrap_or(usize::MAX), active, related));
                threads.push(t);
            }
            let machines=super::machines::read(project,&known,&mut summary);
            for m in &machines {
                for tree in &m.worktrees {
                    trees.push((format!("@{}/{}", m.name, tree.path), location(&m.name, &tree.branch)));
                    for w in &tree.windows {
                        let preview = w.inbox.clone().unwrap_or_default();
                        let permission = preview.permission;
                        let detail = preview.detail(w.working);
                        let mut row = Row::new(
                            Kind::Thread,
                            2,
                            project,
                            format!("remote:{}:{}:{}", m.name, tree.path, w.pane),
                            w.name.clone(),
                        );
                        row.machine = Some(m.name.clone());
                        row.remote = Some(RemotePane {
                            address: (!detail.thread.is_empty()).then(|| format!("@{}/{}:{}", m.name, w.agent, detail.thread)),
                            target: format!("{}@{}", tree.name, m.name),
                            pane: w.pane.clone(),
                            offline: tree.unreachable || m.answers != Some(true),
                        });
                        row.agent = Some(w.agent.clone());
                        row.thread = Some(ThreadKey {
                            agent: w.agent.clone(),
                            cwd: format!("@{}/{}", m.name, tree.path),
                            id: if detail.thread.is_empty() {
                                w.pane.clone()
                            } else {
                                detail.thread
                            },
                        });
                        row.state = Some(if !tree.unreachable && m.answers == Some(true) && (detail.asks.is_some() || detail.sign_in) {
                            let thread = row.thread.as_ref().unwrap();
                            let title = detail.asks.as_ref().map_or_else(|| "Sign in".into(), |q| q.text.clone());
                            waiting.push(Waiting {
                                id: match detail.prompt {Some(id)=>Waiting::prompt_id(thread,&id)?,None=>super::stamp(&(thread,&title))?},
                                kind: if detail.sign_in || permission {WaitKind::Permission} else {WaitKind::Question},
                                from: w.agent.clone(), title, checkout: thread.cwd.clone(),
                                thread: Some(thread.clone()), run: None, step: None, asked_at: 0
                            });
                            State::Asks
                        } else {
                            match places::window_state(w, None) {
                                "working" => State::Working,
                                "failed" => State::Failed,
                                _ => State::Idle,
                            }
                        });
                        signals.remote(row.thread.clone().unwrap(),row.state.unwrap(),&row.name,project,&m.name);
                        members.push((row, true, usize::MAX, 0, vec![]));
                    }
                }
            }
            members.sort_by_key(|(r, _, rank, at, _)| (!r.pinned, *rank, std::cmp::Reverse(*at)));
            let links = if members.is_empty() {
                vec![]
            } else {
                artifacts::Store::existing(Path::new(project))?
            };
            project_row.count = members.len() as u32;
            project_row.folded = closed(&project_row.id);
            items.push(project_row);
            let mut quiet = vec![];
            let mut open = vec![];
            for (path, branch) in trees {
                let mut tree = Row::new(
                    Kind::Worktree,
                    1,
                    project,
                    format!("tree:{path}"),
                    name(&path),
                );
                tree.note = branch;
                tree.folded = closed(&tree.id);
                let mut children = vec![];
                let mut active = false;
                for (row, live, _, _, related) in &members {
                    let Some(k) = row.thread.as_ref().filter(|k| k.cwd == path) else {
                        continue;
                    };
                    tree.machine.clone_from(&row.machine);
                    active |= *live || row.state == Some(State::Asks);
                    tree.count += 1;
                    let mut row = row.clone();
                    row.folded = closed(&row.id);
                    children.push(row.clone());
                    for run in related {
                        let mut child = Row::new(
                            Kind::Run,
                            row.depth + 1,
                            project,
                            format!("run:{}", run.id),
                            run.setup.workflow.title.clone(),
                        );
                        child.state = Some(if run.ask.is_some() {
                            State::Asks
                        } else if matches!(run.state, factory::RunState::Stopped { .. }) {
                            State::Stopped
                        } else if matches!(run.state, factory::RunState::NeedsYou) {
                            State::Asks
                        } else if run.state.over() {
                            State::Done
                        } else {
                            State::Working
                        });
                        child.thread = Some(k.clone());
                        children.push(child);
                    }
                    for link in links.iter().filter(|l| l.belongs_to(&k)) {
                        let (kind, slug) = match &link.revision {
                            artifacts::Revision::Note { slug, .. } => (Kind::Note, slug),
                            artifacts::Revision::Design { slug, .. } => (Kind::Design, slug),
                            _ => continue,
                        };
                        let mut child = Row::new(
                            kind,
                            row.depth + 1,
                            project,
                            format!("{kind:?}:{}:{slug}", row.id),
                            slug.clone(),
                        );
                        child.thread = Some(k.clone());
                        if !children.iter().any(|c| c.id == child.id) {
                            children.push(child)
                        }
                    }
                }
                if !git {
                    open.extend(children);
                    continue;
                }
                let to = if active { &mut open } else { &mut quiet };
                to.push(tree);
                to.extend(children);
            }
            items.extend(open);
            if !quiet.is_empty() {
                let n = quiet.iter().filter(|r| r.kind == Kind::Worktree).count();
                let mut more = Row::new(
                    Kind::More,
                    1,
                    project,
                    format!("more:{project}"),
                    format!("{n} more worktree{}", if n == 1 { "" } else { "s" }),
                );
                more.folded = closed(&more.id);
                more.count = n as u32;
                items.push(more);
                for mut r in quiet {
                    r.depth += 1;
                    items.push(r);
                }
            }
            items.push(Row::new(
                Kind::New,
                1,
                project,
                format!("new:{project}"),
                "New thread".into(),
            ));
            revisions.insert(
                project.clone(),
                super::stamp(&(
                    &items,
                    group,
                    folds
                        .iter()
                        .filter(|id| id.starts_with("heading:"))
                        .collect::<Vec<_>>(),
                ))?,
            );
            if group == Group::Project {
                rows.extend(items)
            } else {
                for (mut r, ..) in members {
                    r.depth = 1;
                    r.note = name(project);
                    if let Some(machine) = &r.machine {
                        r.note = location(machine, &r.note);
                    }
                    rows.push(r)
                }
            }
        }
        if group == Group::State {
            let mut grouped = vec![];
            for (label, states) in [
                ("Waiting on you", &[State::Asks][..]),
                ("Working", &[State::Working]),
                (
                    "Idle",
                    &[State::Done, State::Failed, State::Stopped, State::Idle],
                ),
            ] {
                let mut head = Row::new(
                    Kind::Heading,
                    0,
                    "",
                    format!("heading:{label}"),
                    label.into(),
                );
                let list: Vec<_> = rows
                    .iter()
                    .filter(|r| r.state.is_some_and(|s| states.contains(&s)))
                    .cloned()
                    .collect();
                if !list.is_empty() {
                    head.count = list.len() as u32;
                    head.folded = closed(&head.id);
                    grouped.push(head);
                    grouped.extend(list);
                }
            }
            rows = grouped;
        }
        let mut folded = None;
        for row in &mut rows {
            row.hidden = folded.is_some_and(|d| row.depth > d);
            if !row.hidden {
                folded = row.folded.then_some(row.depth);
            }
        }
        waiting.sort_by_key(|w| w.asked_at);
        let mut ids = HashSet::new();
        waiting.retain(|w| ids.insert(w.id.clone()));
        signals.questions(&waiting);
        Ok(Catalog {
            machines:summary.into_values().collect(),
            signals,
            waiting,
            rows,
            threads,
            revisions,
        })
    }
}
