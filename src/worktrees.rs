//! The sidebar's worktrees, for both apps: a project's on every machine with the agents in each, what picking one
//! shows, and the project's threads grouped by worktree. Worked out from what the app has read already: no git, tmux or ssh here.

use crate::kept;
use crate::places::{Machine, Worktree};
use crate::sub::State;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// A worktree: its folder, and the machine that is on ("" is this one).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Key {
    pub machine: String,
    pub path: String,
}

impl Key {
    pub fn new(machine: &str, path: &str) -> Self {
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
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Agent {
    /// Its own among all given, whatever the machine: rows that aren't agents need one too.
    pub id: String,
    /// The one that started it as its sub.
    pub parent: Option<String>,
    /// claude, codex, …
    pub agent: String,
    /// The worktree it runs in, by `Key::of`. None for a row that has none: a new thread's page, a factory run.
    pub at: Option<Key>,
    pub state: State,
    /// It has a pane. A thread that ended is shown with its worktree, and the picker counts it nowhere.
    pub live: bool,
    /// Last activity, in seconds since 1970. None where it isn't known.
    pub active: Option<i64>,
    /// These four count for a thread, never for a sub, which stands under its parent.
    pub pinned: bool,
    /// The person's own section it is in: where that comes in their order, and its name.
    pub section: Option<(usize, String)>,
    pub hidden: bool,
    /// It would stand under Earlier, by the app's own rule.
    pub old: bool,
    /// Its folder was looked for and isn't there any more: its worktree was deleted. False where that isn't known.
    pub gone: bool,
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
    // (the first where an id is there twice, as in `groups`)
    let by_id: HashMap<_, _> = agents.iter().rev().map(|a| (a.id.as_str(), a)).collect();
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
        for key in line.iter().filter_map(|a| a.at.as_ref()).collect::<HashSet<_>>() {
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
        if a.at.as_ref() == Some(key) { return Some((a, Why::RunsHere)); }
        if line.iter().any(|a| a.at.as_ref() == Some(key)) { return Some((a, Why::WithParent)); }
        left_out += usize::from(a.live);
        None
    }).collect();
    Shown { agents, left_out }
}

/// What the person folded or opened themselves in one project. The None key is the group of deleted worktrees.
pub type Folds = HashMap<Option<Key>, bool>;

/// A row of the grouped list.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed<'a> {
    pub agent: &'a Agent,
    /// 0 for a thread, 1 for its sub, 2 for that one's.
    pub depth: usize,
    /// The name of the worktree it runs in, where what stands over it doesn't say that: under Pinned, a section or
    /// Hidden, and for a sub in another worktree than its parent. Not the machine: that is `agent.at`'s.
    pub place: Option<String>,
}

/// A worktree's heading, and the threads under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Group<'a> {
    /// None: the threads of all worktrees that were deleted.
    pub key: Option<Key>,
    /// Its nickname, else "main checkout", else its folder without the repository's name in front; or "worktree deleted".
    pub name: String,
    /// Said after the name, then the machine if that is another. Empty when detached or not known.
    pub branch: String,
    pub main: bool,
    /// Its machine did not answer: this is how it was last seen.
    pub unreachable: bool,
    /// Each thread with its subs right under it, the threads in the order given.
    pub threads: Vec<Placed<'a>>,
    /// The same, for those that stand under Earlier. None of them waits, works, failed or is in hand.
    pub earlier: Vec<Placed<'a>>,
    /// How many of all under this heading wait, work or failed, subs too.
    pub waiting: usize,
    pub working: usize,
    pub failed: usize,
    /// How many of its threads are done: not subs, whose end is their parent's to hear, and not those under Earlier.
    pub done: usize,
    /// The thread in hand stands here.
    pub in_hand: bool,
    pub open: bool,
}

/// A project's list by worktree, from the top down. Each agent given is in it exactly once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Groups<'a> {
    pub pinned: Vec<Placed<'a>>,
    /// In the person's order.
    pub sections: Vec<(String, Vec<Placed<'a>>)>,
    /// Those without a worktree, in the order given.
    pub loose: Vec<Placed<'a>>,
    pub trees: Vec<Group<'a>>,
    /// How many worktrees have no heading here, as no thread stands under it: "3 more worktrees".
    pub more: usize,
    /// None of them waits: one that does, or whose sub does, stands where it would if it weren't hidden.
    pub hidden: Vec<Placed<'a>>,
    /// False in a project of one worktree: its threads are drawn without a heading over them.
    pub headings: bool,
}

/// A project's threads by worktree. `agents` in the order the app sorts its threads; `in_hand` is the id of the one in
/// front in this window. Only once this machine's worktrees were read: before that every folder is a worktree not known.
///
/// The worktrees where something waits come first, then those where something works, then the main checkout, then by
/// last activity. One is open if something in it waits or works or the thread in hand is there, unless `folds` says
/// otherwise.
pub fn groups<'a>(places: &[Machine], agents: &'a [Agent], in_hand: Option<&str>, folds: &Folds) -> Groups<'a> {
    let trees = Names::of(places);
    let mut first = HashMap::new();
    for (i, a) in agents.iter().enumerate() { first.entry(a.id.as_str()).or_insert(i); }
    let up: Vec<Option<usize>> = agents.iter().enumerate()
        .map(|(i, a)| a.parent.as_deref().and_then(|p| first.get(p)).copied().filter(|&p| p != i)).collect();
    let mut below = vec![vec![]; agents.len()];
    for (i, p) in up.iter().enumerate() { if let Some(p) = p { below[*p].push(i); } }
    // Threads first; what is left then hangs from some that name each other, and one of those stands for the thread.
    let ring = |i: usize| {
        let mut line = vec![i];
        while let Some(p) = up[line[line.len() - 1]] {
            if line.contains(&p) { return p; }
            line.push(p);
        }
        line[line.len() - 1]
    };
    let mut seen = vec![false; agents.len()];
    let mut out = Groups::default();
    let mut sections: BTreeMap<(usize, &str), Vec<Placed>> = BTreeMap::new();
    let mut under: HashMap<Option<&Key>, (Vec<Placed>, Vec<Placed>)> = HashMap::new();
    for i in (0..agents.len()).filter(|&i| up[i].is_none()).chain(0..agents.len()) {
        if seen[i] { continue; }
        let mut rows: Vec<Placed> = vec![];
        let mut next = vec![(ring(i), 0)];
        while let Some((i, depth)) = next.pop() {
            if std::mem::replace(&mut seen[i], true) { continue; }
            let a = &agents[i];
            let said = depth > 0 && up[i].is_some_and(|p| agents[p].at == a.at);
            rows.push(Placed { agent: a, depth, place: a.at.as_ref().filter(|_| !said).map(|at| trees.name(at, a.gone)) });
            next.extend(below[i].iter().rev().map(|&sub| (sub, depth + 1)));
        }
        let a = rows[0].agent;
        if a.hidden && !rows.iter().any(|r| r.agent.state == State::Waiting) {
            out.hidden.append(&mut rows);
        } else if a.pinned {
            out.pinned.append(&mut rows);
        } else if let Some((at, name)) = &a.section {
            sections.entry((*at, name.as_str())).or_default().append(&mut rows);
        } else if let Some(at) = &a.at {
            rows[0].place = None;
            let (threads, earlier) = under.entry(Some(at).filter(|at| !trees.deleted(at, a.gone))).or_default();
            let stays = |r: &Placed| r.agent.state >= State::Working || Some(r.agent.id.as_str()) == in_hand;
            let list = if a.old && !rows.iter().any(stays) { earlier } else { threads };
            list.append(&mut rows);
        } else {
            out.loose.append(&mut rows);
        }
    }
    out.sections = sections.into_iter().map(|((_, name), rows)| (name.to_owned(), rows)).collect();
    out.more = trees.known.keys().filter(|k| !under.contains_key(&Some(*k))).count();
    out.headings = under.len() + out.more > 1;
    let headings = out.headings;
    let mut all: Vec<_> = under.into_iter().map(|(key, (threads, earlier))| {
        let count = |state| threads.iter().filter(|r| r.agent.state == state).count();
        let (waiting, working) = (count(State::Waiting), count(State::Working));
        let in_hand = threads.iter().any(|r| Some(r.agent.id.as_str()) == in_hand);
        let key = key.cloned();
        let open = folds.get(&key).copied().unwrap_or(waiting + working > 0 || in_hand) || !headings;
        let tree = key.as_ref().and_then(|k| trees.known.get(k));
        let active = threads.iter().chain(&earlier).filter_map(|r| r.agent.active).max();
        (active, Group {
            name: key.as_ref().map_or_else(|| DELETED.into(), |k| trees.name(k, false)),
            branch: tree.map(|t| t.branch.clone()).unwrap_or_default(), main: tree.is_some_and(|t| t.main),
            unreachable: match (&key, tree) {
                (_, Some(tree)) => tree.unreachable,
                (Some(k), None) => !k.machine.is_empty() && !places.iter().any(|m| m.name == k.machine && m.answers == Some(true)),
                (None, None) => false,
            },
            waiting, working, failed: count(State::Failed),
            done: threads.iter().filter(|r| r.depth == 0 && r.agent.state == State::Done).count(),
            key, threads, earlier, in_hand, open,
        })
    }).collect();
    all.sort_by(|(a_at, a), (b_at, b)| {
        let rank = |g: &Group| (g.waiting == 0, g.waiting > 0 || g.working == 0, !g.main);
        // (the rest only so that two alike don't change places)
        rank(a).cmp(&rank(b)).then_with(|| b_at.cmp(a_at)).then_with(|| {
            let last = |g: &Group| (g.name.clone(), g.key.clone().map(|k| (k.machine, k.path)));
            last(a).cmp(&last(b))
        })
    });
    out.trees = all.into_iter().map(|(_, g)| g).collect();
    out
}

const DELETED: &str = "worktree deleted";

struct Tree {
    name: String,
    branch: String,
    main: bool,
    unreachable: bool,
}

/// The project's worktrees by what they are called.
struct Names {
    known: HashMap<Key, Tree>,
    /// The repository's folder names, said over the list already: mallee.arusha is arusha.
    repos: Vec<String>,
}

impl Names {
    fn of(places: &[Machine]) -> Self {
        let mut names = Self { known: HashMap::new(), repos: vec![] };
        let all = || places.iter().flat_map(|m| yours(m).map(move |w| (m, w)));
        names.repos = all().filter(|(_, w)| w.main).filter_map(|(_, w)| last(&w.path)).map(Into::into).collect();
        names.known = all().map(|(m, w)| (Key::new(&m.name, &w.path), Tree {
            name: match &w.label {
                Some(label) => label.clone(),
                None if w.main => "main checkout".into(),
                None => names.short(&w.name),
            },
            branch: w.branch.clone(), main: w.main, unreachable: w.unreachable || m.answers == Some(false),
        })).collect();
        names
    }

    fn short(&self, name: &str) -> String {
        self.repos.iter().find_map(|repo| name.strip_prefix(repo.as_str())?.strip_prefix('.')).unwrap_or(name).into()
    }

    /// One still listed has its name, even where its folder is gone.
    fn deleted(&self, key: &Key, gone: bool) -> bool {
        gone && !self.known.contains_key(key)
    }

    fn name(&self, key: &Key, gone: bool) -> String {
        match self.known.get(key) {
            Some(tree) => tree.name.clone(),
            None if gone => DELETED.into(),
            None => self.short(last(&key.path).unwrap_or(&key.path)),
        }
    }
}

fn last(path: &str) -> Option<&str> {
    Path::new(path).file_name()?.to_str()
}

/// Whether a worktree is still there: false only where its machine said its worktrees and this one isn't among them.
/// None where that isn't known: not read yet, or its machine doesn't answer.
pub fn stands(key: &Key, places: &[Machine]) -> Option<bool> {
    let m = places.iter().find(|m| Key::new(&m.name, "").machine == key.machine)?;
    if yours(m).any(|w| Key::new(&m.name, &w.path) == *key) { return Some(true); }
    let said = if key.machine.is_empty() { !m.worktrees.is_empty() }
        else { m.answers == Some(true) && (m.detail.is_empty() || m.detail == crate::alone::NOT_THERE) };
    said.then_some(false)
}

/// The thread that focusing on `focus` opens. The one in hand, where the focus shows it: nothing changes under what is
/// being typed. Else of the worktree's own threads one that waits, or whose sub does, then one at work, then the last
/// active; the first of two alike. None: its new thread's page. A sub alone there, its parent listed or not, is no
/// reason to leave that page: words typed then would go to someone else's sub. A new thread's page is no agent: whoever
/// has one in hand keeps it.
pub fn goes_to<'a>(focus: &Key, in_hand: Option<&str>, agents: &'a [Agent]) -> Option<&'a Agent> {
    if let Some((a, _)) = shown(focus, agents).agents.into_iter().find(|(a, _)| Some(a.id.as_str()) == in_hand) { return Some(a); }
    let over = |state| lines(agents).filter(|l| l[0].state == state).flatten().map(|a| a.id.as_str()).collect::<HashSet<_>>();
    let (waits, works) = (over(State::Waiting), over(State::Working));
    agents.iter().rev().filter(|a| a.parent.is_none() && a.at.as_ref() == Some(focus) && (!a.hidden || waits.contains(a.id.as_str())))
        .max_by_key(|a| (waits.contains(a.id.as_str()), works.contains(a.id.as_str()), a.active))
}

/// Who waits out of sight while the list is focused on `focus`: in other worktrees, in rows without one, and in the
/// other projects. `projects` is each project's agents, all of them. Not one that `shown` gives for the focus, nor the
/// thread in hand, whose row stands there wherever it is from (its subs' don't). Each once.
pub fn waiting_elsewhere<'a>(focus: &Key, in_hand: Option<&str>, projects: &[&'a [Agent]]) -> Vec<&'a Agent> {
    let mut sight: HashSet<&str> = projects.iter().flat_map(|agents| shown(focus, agents).agents).map(|(a, _)| a.id.as_str()).collect();
    sight.extend(in_hand);
    projects.iter().flat_map(|agents| agents.iter()).filter(|a| a.state == State::Waiting && sight.insert(&a.id)).collect()
}

/// A project's folds, as both apps keep them. Read with the lists of threads, never while drawing.
pub fn folds(project: &str) -> Folds {
    kept::ids("worktree-folds").iter().filter_map(|l| fold(l)).filter(|(at, ..)| at == project).map(|(_, key, open)| (key, open)).collect()
}

/// One line of them: the project, the worktree and whether it is open. As JSON, for a path can have any character.
fn fold(line: &str) -> Option<(String, Option<Key>, bool)> {
    let (project, key, open): (String, Option<(String, String)>, bool) = serde_json::from_str(line).ok()?;
    Some((project, key.map(|(machine, path)| Key { machine, path }), open))
}

/// Folded or opened by the person (None: by the rule again), and the project's folds then.
pub fn keep_fold(project: &str, key: Option<&Key>, open: Option<bool>) -> Result<Folds, String> {
    kept::change("worktree-folds", |lines| {
        lines.retain(|l| fold(l).is_none_or(|(at, k, _)| at != project || k.as_ref() != key));
        lines.extend(open.map(|open| serde_json::json!([project, key.map(|k| (&k.machine, &k.path)), open]).to_string()));
    })?;
    Ok(folds(project))
}

/// An app: each begins with its own last focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
    Terminal,
    Desktop,
}

/// The worktree the app's last window in `project` was focused on. Only to begin with: a window's focus is its own and
/// follows no other's. Let go of it once `stands` says the worktree isn't there.
pub fn last_focus(app: App, project: &str) -> Option<Key> {
    kept::ids("worktree-focus").iter().filter_map(|l| focus(l)).find(|(a, at, _)| *a == app.word() && at == project).map(|(.., key)| key)
}

fn focus(line: &str) -> Option<(String, String, Key)> {
    let (app, project, machine, path) = serde_json::from_str(line).ok()?;
    Some((app, project, Key { machine, path }))
}

/// Kept at each change of a window's focus; None when it shows all again.
pub fn keep_focus(app: App, project: &str, key: Option<&Key>) -> Result<(), String> {
    kept::change("worktree-focus", |lines| {
        lines.retain(|l| focus(l).is_none_or(|(a, at, _)| a != app.word() || at != project));
        lines.extend(key.map(|k| serde_json::json!([app.word(), project, k.machine, k.path]).to_string()));
    }).map(drop)
}

impl App {
    fn word(self) -> &'static str {
        match self { Self::Terminal => "terminal", Self::Desktop => "desktop" }
    }
}
