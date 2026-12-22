//! The sidebar's worktree filter, for both apps: a project's worktrees on every machine with the agents in each,
//! and what picking one shows. Worked out from what the app has read already: no git, tmux or ssh here.

use crate::places::{Machine, Worktree};
use crate::sub::State;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// A worktree: its folder, and the machine that is on ("" is this one).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Key {
    pub machine: String,
    pub path: String,
}

impl Key {
    fn new(machine: &str, path: &str) -> Self {
        let machine = if machine == mallee_machines::LOCAL { "" } else { machine };
        let path = if path.len() > 1 { path.trim_end_matches('/') } else { path };
        Self { machine: machine.into(), path: path.into() }
    }

    /// The worktree `folder` is in: of those around it the innermost, else the folder itself. Here a folder reached
    /// through a link is looked up, so work it out once a reading, not while drawing.
    pub fn of(machine: &str, folder: &str, places: &[Machine]) -> Self {
        let at = Self::new(machine, folder);
        let paths = places.iter().filter(|m| Self::new(&m.name, "").machine == at.machine).flat_map(yours).map(|w| Path::new(&w.path));
        let found = if at.machine.is_empty() {
            crate::alone::checkout_path(&at.path, paths)
        } else {
            paths.filter(|p| Path::new(&at.path).starts_with(p)).max_by_key(|p| p.components().count())
        };
        match found.and_then(Path::to_str) {
            Some(path) => Self::new(machine, path),
            None => at,
        }
    }
}

/// Those an agent made for itself are not places of yours.
fn yours(m: &Machine) -> impl Iterator<Item = &Worktree> {
    m.worktrees.iter().filter(|w| !w.path.contains("/.claude/worktrees/"))
}

/// A thread in the project's list, or a sub.
#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    /// Its own among all given, whatever the machine.
    pub id: String,
    /// The one that started it as its sub.
    pub parent: Option<String>,
    /// claude, codex, …
    pub agent: String,
    /// The worktree it runs in, by `Key::of`.
    pub at: Key,
    pub state: State,
    /// It has a pane. A thread that ended is shown with its worktree, and counted nowhere.
    pub live: bool,
}

/// A worktree in the picker, with the live agents that picking it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: Key,
    pub name: String,
    /// Empty when detached.
    pub branch: String,
    pub main: bool,
    pub running: usize,
    pub waiting: usize,
    /// Its machine did not answer: this is how it was last seen.
    pub unreachable: bool,
    /// Each one's agent and state, in the order given.
    pub agents: Vec<(String, State)>,
}

/// Why picking a worktree shows an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Where its parent is not shown too, it is drawn with the parent's name in front.
    RunsHere,
    WithParent,
}

#[derive(Debug, PartialEq)]
pub struct Shown<'a> {
    /// In the order given.
    pub agents: Vec<(&'a Agent, Why)>,
    /// Live agents not shown.
    pub left_out: usize,
}

/// For each agent, itself, its parent, its parent's and so on.
fn lines(agents: &[Agent]) -> impl Iterator<Item = Vec<&Agent>> {
    let by_id: HashMap<_, _> = agents.iter().map(|a| (a.id.as_str(), a)).collect();
    agents.iter().map(move |a| {
        let mut line = vec![a];
        while let Some(&up) = line.last().and_then(|a| by_id.get(a.parent.as_deref()?)) {
            // Two that name each other.
            if line.iter().any(|a| a.id == up.id) { break; }
            line.push(up);
        }
        line
    })
}

/// The project's worktrees: this machine's as one of `places` ("" or "local"), then the others'. Those with agents
/// come first, by how many wait and then work; then the main one, then by name.
pub fn entries(places: &[Machine], agents: &[Agent]) -> Vec<Entry> {
    let mut there: HashMap<&Key, Vec<&Agent>> = HashMap::new();
    for line in lines(agents).filter(|l| l[0].live) {
        for key in line.iter().map(|a| &a.at).collect::<HashSet<_>>() {
            there.entry(key).or_default().push(line[0]);
        }
    }
    let mut all: Vec<_> = places.iter().flat_map(|m| yours(m).map(move |w| (m, w))).map(|(m, w)| {
        let key = Key::new(&m.name, &w.path);
        let agents = there.get(&key).map_or(&[][..], Vec::as_slice);
        let count = |s| agents.iter().filter(|a| a.state == s).count();
        Entry {
            name: w.label.as_ref().unwrap_or(&w.name).clone(), branch: w.branch.clone(), main: w.main,
            running: count(State::Working), waiting: count(State::Waiting),
            unreachable: w.unreachable || m.answers == Some(false),
            agents: agents.iter().map(|a| (a.agent.clone(), a.state)).collect(), key,
        }
    }).collect();
    all.sort_by(|a, b| {
        let rank = |e: &Entry| (e.agents.is_empty(), std::cmp::Reverse((e.waiting, e.running)), !e.main);
        rank(a).cmp(&rank(b)).then_with(|| (&a.name, &a.key.machine).cmp(&(&b.name, &b.key.machine)))
    });
    all
}

/// Whether what is typed finds it: by name, branch or machine.
pub fn matches(entry: &Entry, typed: &str) -> bool {
    crate::fits(typed, &format!("{} {} {}", entry.name, entry.branch, crate::places::host_label(&entry.key.machine)))
}

/// What picking `key` shows: each agent that runs there, and everything those started, wherever that runs.
pub fn shown<'a>(key: &Key, agents: &'a [Agent]) -> Shown<'a> {
    let mut left_out = 0;
    let agents = lines(agents).filter_map(|line| {
        let a = line[0];
        if a.at == *key { return Some((a, Why::RunsHere)); }
        if line.iter().any(|a| a.at == *key) { return Some((a, Why::WithParent)); }
        left_out += usize::from(a.live);
        None
    }).collect();
    Shown { agents, left_out }
}
