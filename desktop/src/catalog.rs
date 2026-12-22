//! A single read of the agent histories for all local projects and koala.
use jiff::{Timestamp, Zoned};
use mallee::{alone, config_file, mux, readers, session, sub, tmux, types::ConversationHead};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

pub use mallee::sub::State;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Day {
    Today,
    Yesterday,
    Earlier,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ThreadKey {
    Transcript(String, std::path::PathBuf),
    Pane(String),
}

pub struct Thread {
    pub head: ConversationHead,
    pub pane: Option<Arc<mux::Pane>>,
    pub state: State,
    pub project: Option<usize>,
    pub remote: Option<Checkout>,
    pub subs: Vec<Thread>,
    pub day: Day,
    /// When it began: its pane's start, else its transcript's birth, else its last activity.
    pub started: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Checkout {
    pub machine: String,
    pub branch: String,
}

impl Checkout {
    pub fn host(&self) -> &str {
        if self.machine.is_empty() {
            mallee::places::this_host()
        } else {
            &self.machine
        }
    }

    fn remote(pane: &mux::Pane) -> Option<Self> {
        (!pane.machine.is_empty()).then(|| Self {
            machine: pane.machine.clone(),
            branch: pane.branch.clone(),
        })
    }
}

fn born(file: &Path) -> Option<i64> {
    let at = std::fs::metadata(file).ok()?.created().ok()?;
    Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}

/// Old sub IDs still address panes, but are not names for the UI.
pub(crate) fn work_name(label: &str) -> Option<&str> {
    let label = label.trim();
    let (first, rest) = label.split_once(" · ").unwrap_or((label, ""));
    let pane =
        first.len() > 1 && first.starts_with(['s', '%']) && mux::pane_of(first).starts_with('%');
    let name = if pane { rest } else { label };
    (!name.is_empty()).then_some(name)
}

impl Thread {
    pub fn key(&self) -> ThreadKey {
        match self.conversation() {
            Some(c) => ThreadKey::Transcript(c.id.clone(), c.file.clone()),
            None => ThreadKey::Pane(self.head.pane.clone()),
        }
    }

    /// Its pane, but not that of an agent of yours that ended with its conversation kept: a message starts it again.
    pub fn running_pane(&self) -> Option<&Arc<mux::Pane>> {
        self.pane.as_ref().filter(|p| {
            p.alive != Some(false) || !p.parent.is_empty() || !p.machine.is_empty() || self.conversation().is_none()
        })
    }

    pub fn title(&self) -> &str {
        work_name(self.head.title()).unwrap_or("New Thread")
    }

    /// Where it runs: `branch · host`, or the host alone.
    pub fn place(&self) -> String {
        let (branch, host) = match &self.remote {
            Some(r) => (r.branch.as_str(), r.host()),
            None => (self.head.worktree.as_str(), mallee::places::this_host()),
        };
        if branch.is_empty() {
            host.to_owned()
        } else {
            format!("{branch} · {host}")
        }
    }

    fn matching(&self, test: impl Fn(&Thread) -> bool + Copy) -> Option<&Self> {
        if test(self) {
            Some(self)
        } else {
            self.subs.iter().find_map(|s| s.matching(test))
        }
    }

    pub fn find(&self, key: &ThreadKey) -> Option<&Self> {
        self.matching(|t| match key {
            ThreadKey::Transcript(id, file) => t.head.conv.id == *id && t.head.conv.file == *file,
            // Only a selection made before the first transcript can follow a pane.
            ThreadKey::Pane(pane) => {
                t.head.pane == *pane && (!pane.is_empty() || t.conversation().is_none())
            }
        })
    }

    pub fn conversation(&self) -> Option<&readers::Conversation> {
        let conv = &self.head.conv;
        (!conv.file.as_os_str().is_empty()).then_some(conv)
    }

    /// Working, waiting or holding the selection: never folded away under Earlier or Hidden.
    pub fn stays(&self, selected: Option<&ThreadKey>) -> bool {
        self.activity() >= State::Working || selected.is_some_and(|key| self.find(key).is_some())
    }

    pub fn activity(&self) -> State {
        self.subs
            .iter()
            .map(Self::activity)
            .fold(self.state, State::max)
    }

    fn nest(&mut self, children: &mut HashMap<String, Vec<Thread>>) {
        self.subs = children.remove(&self.head.pane).unwrap_or_default();
        for sub in &mut self.subs {
            sub.nest(children);
        }
    }
}

pub struct Project {
    pub root: String,
    pub threads: Vec<Thread>,
    pub other_checkouts: Vec<Checkout>,
}

impl Project {
    pub fn find(&self, key: &ThreadKey) -> Option<&Thread> {
        self.threads.iter().find_map(|t| t.find(key))
    }

    pub fn name(&self) -> &str {
        Path::new(&self.root)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&self.root)
    }

    pub fn activity(&self) -> State {
        self.threads
            .iter()
            .map(Thread::activity)
            .max()
            .unwrap_or(State::Idle)
    }

}

pub struct Catalog {
    pub projects: Vec<Project>,
    pub koala: Thread,
    pub waiting: bool,
    /// Each finished thread not looked at yet, with the `(checkout, target)` lines that say so on disk.
    pub unread: HashMap<ThreadKey, Vec<(String, String)>>,
}

#[derive(Default)]
struct Sources {
    roots: Vec<String>,
    folders: HashMap<String, usize>,
    branches: HashMap<String, String>,
    unread: Vec<(String, String)>,
    home: String,
    panes: Vec<mux::Pane>,
    states: HashMap<String, State>,
}

impl Sources {
    fn read(cwd: &Path) -> (Vec<String>, Self) {
        let home = config_file("agent").to_string_lossy().into_owned();
        // Read again each round: the agents' folders only once, and only while nothing else names a project.
        static FOUND: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        let user_home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
        let roots: Vec<String> = alone::app_projects(cwd, alone::projects(&config_file("projects")), &user_home, || FOUND.get_or_init(readers::folders).clone())
            .into_iter()
            .filter(|root| Path::new(root) != Path::new(&home))
            .collect();
        let mut folders = HashMap::new();
        let mut branches = HashMap::new();
        let mut unread = Vec::new();
        let file = config_file("unread");
        for (i, root) in roots.iter().enumerate() {
            for (path, branch) in session::project_checkouts(root) {
                unread.extend(alone::unread(&file, &path).into_iter().map(|t| (path.clone(), t)));
                if !branch.is_empty() {
                    branches.insert(path.clone(), branch);
                }
                folders.insert(path, i);
            }
        }
        let panes = mux::all_panes();
        let mut paths: Vec<_> = folders.keys().cloned().collect();
        paths.push(home.clone());
        // Transcript providers filter by exact cwd, including agents started in a subfolder.
        let local = panes
            .iter()
            .filter(|p| p.machine.is_empty())
            .map(mux::Pane::folder);
        for dir in local.chain(cwd.to_str()) {
            if !dir.is_empty()
                && !paths.iter().any(|p| p == dir)
                && alone::checkout_path(dir, folders.keys().map(Path::new)).is_some()
            {
                paths.push(dir.into());
            }
        }
        let states = panes
            .iter()
            .map(|p| (p.id.clone(), sub::state(p)))
            .collect();
        (
            paths,
            Self {
                roots,
                folders,
                branches,
                unread,
                home,
                panes,
                states,
            },
        )
    }

    fn heads(&self, conversations: Vec<readers::Conversation>, now: i64) -> Vec<ConversationHead> {
        let mut panes = self.panes.clone();
        let mut subs: Vec<_> = panes
            .extract_if(.., |p| !p.parent.is_empty() && p.machine.is_empty())
            .collect();
        for p in &mut subs {
            if p.agent_session.is_empty() {
                p.agent_session.clone_from(&p.conv);
            }
        }
        sub::place_sessions_with(&mut subs, &conversations);
        panes.extend(subs);
        let mut heads = session::list_heads(conversations, panes);
        // A pane can have subs or be waiting before its first local transcript exists.
        let home_session = tmux::session(&self.home);
        for p in &self.panes {
            let h = match heads.iter().position(|h| h.pane == p.id) {
                Some(i) => &mut heads[i],
                // An ended agent whose conversation is listed with another pane: that thread is its.
                None if p.alive == Some(false)
                    && p.parent.is_empty()
                    && p.machine.is_empty()
                    && heads.iter().any(|h| !h.id.is_empty() && h.id == p.conversation() && h.agent == p.agent) =>
                {
                    continue;
                }
                None => {
                    // A remote agent never has a local transcript; it keeps its thread after it finishes.
                    // One started with a message says since when.
                    if p.parent.is_empty()
                        && p.since.is_none()
                        && p.machine.is_empty()
                        && p.session != home_session
                        && self.states[&p.id] < State::Working
                        && !self.panes.iter().any(|s| s.parent == p.id)
                    {
                        continue;
                    }
                    let active = p
                        .since
                        .and_then(|t| i64::try_from(t).ok())
                        .filter(|t| *t > 0)
                        .unwrap_or(now);
                    heads.push(ConversationHead {
                        pane: p.id.clone(),
                        id: p.conversation().into(),
                        active: readers::rfc3339(active),
                        conv: readers::Conversation {
                            active,
                            ..Default::default()
                        },
                        running: true,
                        agent: p.agent.clone(),
                        cwd: p.folder().into(),
                        window: Some(mallee::types::WinRef { index: p.window }),
                        ..Default::default()
                    });
                    heads.last_mut().unwrap()
                }
            };
            if (!p.parent.is_empty() || work_name(h.title()).is_none())
                && let Some(name) = [&p.name, &p.task].into_iter().find(|s| !s.is_empty())
            {
                h.asked.clone_from(name);
            }
            if h.model.is_empty() {
                h.model.clone_from(&p.model);
            }
        }
        // Preserve the original cwd on the conversation for the reader.
        for head in &mut heads {
            if head.cwd != self.home
                && !self.folders.contains_key(&head.cwd)
                && let Some(path) =
                    alone::checkout_path(&head.cwd, self.folders.keys().map(Path::new))
            {
                head.cwd = path.to_string_lossy().into_owned();
            }
        }
        heads
    }
}

impl Catalog {
    pub fn each(&self, visit: &mut impl FnMut(&Thread)) {
        fn walk(t: &Thread, visit: &mut impl FnMut(&Thread)) {
            visit(t);
            for sub in &t.subs {
                walk(sub, visit);
            }
        }
        walk(&self.koala, visit);
        for t in self.projects.iter().flat_map(|p| &p.threads) {
            walk(t, visit);
        }
    }

    /// The key of that thread as it is listed: one changes when its pane gets a transcript or its transcript moves on.
    pub fn now(&self, key: &ThreadKey) -> Option<ThreadKey> {
        let (mut same, mut listed) = (None, false);
        self.each(&mut |t| {
            let now = t.key();
            listed |= now == *key;
            let follows = match (key, &now) {
                (ThreadKey::Transcript(id, _), ThreadKey::Transcript(new, _)) => id == new,
                (ThreadKey::Pane(pane), _) => *pane == t.head.pane,
                _ => false,
            };
            if same.is_none() && follows {
                same = Some(now);
            }
        });
        if listed { Some(key.clone()) } else { same }
    }

    #[cfg(all(debug_assertions, feature = "proof"))]
    pub fn proof_thread(&self, id: &str) -> Option<(usize, &Thread)> {
        if id == "koala" {
            return Some((0, &self.koala));
        }
        let matches = |t: &Thread| t.head.id == id && t.conversation().is_some();
        if let Some(t) = self.koala.matching(matches) {
            return Some((0, t));
        }
        self.projects
            .iter()
            .enumerate()
            .find_map(|(i, p)| Some((i, p.threads.iter().find_map(|t| t.matching(matches))?)))
    }

    pub fn read(cwd: &Path, mut publish: impl FnMut(Self) -> bool) {
        session::watch_histories(
            || Sources::read(cwd),
            |sources, conversations| {
                let now = Zoned::now();
                let heads = sources.heads(conversations, now.timestamp().as_second());
                publish(Self::group(sources, heads, &now))
            },
        );
    }

    /// One whole reading, as `read` publishes them.
    #[cfg(test)]
    pub fn once(cwd: &Path) -> Self {
        let (roots, sources) = Sources::read(cwd);
        let now = Zoned::now();
        let heads = sources.heads(readers::list_all(&roots), now.timestamp().as_second());
        Self::group(&sources, heads, &now)
    }

    fn group(sources: &Sources, heads: Vec<ConversationHead>, now: &Zoned) -> Self {
        let Sources {
            roots,
            folders,
            home,
            panes,
            states,
            ..
        } = sources;
        let mut projects: Vec<_> = roots
            .iter()
            .cloned()
            .map(|root| Project {
                root,
                threads: vec![],
                other_checkouts: vec![],
            })
            .collect();
        let mut children: HashMap<String, Vec<Thread>> = HashMap::new();
        let mut koala = Thread {
            pane: None,
            head: ConversationHead {
                asked: "koala".into(),
                ..Default::default()
            },
            state: State::Idle,
            project: None,
            remote: None,
            subs: vec![],
            day: Day::Today,
            started: 0,
        };
        let home_session = tmux::session(home);
        let is_koala = |p: &mux::Pane| p.session == home_session && p.parent.is_empty();
        let waiting = states.values().any(|s| *s == State::Waiting);
        let sessions: HashMap<_, _> = folders
            .iter()
            .map(|(path, &index)| (tmux::session(path), (path, index)))
            .collect();
        let by_id: HashMap<_, _> = panes.iter().map(|p| (p.id.as_str(), p)).collect();
        let mut occupied = HashSet::new();
        let mut unread = HashMap::new();
        let local_checkout = |branch: &str| Checkout {
            machine: String::new(),
            branch: branch.to_owned(),
        };
        for mut h in heads {
            let pane = by_id.get(h.pane.as_str()).copied();
            let state = match states.get(&h.pane) {
                Some(&state) => state,
                None if h.said.is_empty() => State::Idle,
                None => State::Done,
            };
            let parent = pane.map_or("", |p| p.parent.as_str());
            if parent.is_empty() && (h.cwd == *home || pane.is_some_and(is_koala)) {
                // The one running; of several the last started with a message here, else the last active.
                let since = |p: Option<&mux::Pane>| p.and_then(|p| p.since);
                let newest = koala.head.pane.is_empty()
                    || (since(pane), h.conv.active) >= (since(koala.pane.as_deref()), koala.head.conv.active);
                if koala.head.id.is_empty() && koala.head.pane.is_empty() || pane.is_some() && newest {
                    koala.head = h;
                    koala.pane = pane.cloned().map(Arc::new);
                    koala.head.asked = "koala".into();
                    koala.state = state;
                }
                continue;
            }
            let date = Timestamp::from_second(h.conv.active)
                .ok()
                .map(|t| t.to_zoned(now.time_zone().clone()).date());
            let day = if date >= Some(now.date()) {
                Day::Today
            } else if date == now.date().yesterday().ok() {
                Day::Yesterday
            } else {
                Day::Earlier
            };
            let remote = pane.and_then(Checkout::remote);
            let local = folders.get(&h.cwd).copied().filter(|_| remote.is_none());
            let project = local.or_else(|| {
                let (path, index) = sessions.get(&pane?.session)?;
                if remote.is_none() {
                    h.cwd.clone_from(path);
                }
                Some(*index)
            });
            if let Some(i) = project {
                if let Some(checkout) = &remote {
                    occupied.insert((i, checkout.clone()));
                } else if let Some(branch) = sources.branches.get(&h.cwd) {
                    h.worktree.clone_from(branch);
                    occupied.insert((i, local_checkout(branch)));
                }
            }
            let started = pane.and_then(|p| p.since).map(|s| s as i64).or_else(|| born(&h.conv.file)).unwrap_or(h.conv.active);
            let thread = Thread {
                started,
                head: h,
                pane: pane.cloned().map(Arc::new),
                state,
                project,
                remote,
                day,
                subs: vec![],
            };
            if state == State::Done
                && let Some(p) = pane
            {
                // The TUI keys a remote agent by its own machine's pane, which this Mac never sees.
                let host = thread.remote.as_ref().map_or("local", |r| &r.machine);
                let seen: Vec<_> = sources
                    .unread
                    .iter()
                    .filter(|(_, target)| {
                        let Some((path, id)) = target
                            .split_once(':')
                            .filter(|(machine, _)| *machine == host)
                            .and_then(|(_, rest)| rest.rsplit_once('#'))
                        else {
                            return false;
                        };
                        path == thread.head.cwd && (thread.remote.is_some() || id == p.id)
                    })
                    .cloned()
                    .collect();
                if !seen.is_empty() {
                    unread.insert(thread.key(), seen);
                }
            }
            if !parent.is_empty() && parent != "-" {
                children.entry(parent.into()).or_default().push(thread);
            } else if let Some(project) = project {
                projects[project].threads.push(thread);
            }
        }
        // Window numbers can be reused and only have meaning inside their session.
        let order = |thread: &Thread| {
            let p = by_id[thread.head.pane.as_str()];
            (p.since.unwrap_or(u64::MAX), p.window)
        };
        for siblings in children.values_mut() {
            siblings.sort_by_key(order);
        }
        for pane in panes.iter().filter(|p| is_koala(p)) {
            // Any koala pane asking or working shows on koala's row, not only the one it opens.
            if let Some(&state) = states.get(&pane.id) {
                koala.state = koala.state.max(state);
            }
            for mut sub in children.remove(&pane.id).unwrap_or_default() {
                sub.nest(&mut children);
                koala.subs.push(sub);
            }
        }
        koala.subs.sort_by_key(order);
        for root in projects.iter_mut().flat_map(|p| &mut p.threads) {
            root.nest(&mut children);
        }
        // A missing or untracked parent must not hide a child in a known project.
        for orphan in children.into_values().flatten() {
            if let Some(i) = orphan.project {
                projects[i].threads.push(orphan);
            }
        }
        // A checkout with a thread or sub already has a home in the tree. Every remote pane does.
        let local = sources
            .branches
            .iter()
            .map(|(path, branch)| (folders[path], local_checkout(branch)));
        for (i, checkout) in local {
            if !checkout.branch.is_empty() && occupied.insert((i, checkout.clone())) {
                projects[i].other_checkouts.push(checkout);
            }
        }
        for project in &mut projects {
            project.other_checkouts.sort();
            project
                .threads
                .sort_by_key(|t| (t.day, std::cmp::Reverse(t.head.conv.active)));
        }
        Self {
            projects,
            koala,
            waiting,
            unread,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mallee::{mux::Pane, readers::Conversation};

    #[test]
    fn pane_ids_never_replace_work_names() {
        assert_eq!(work_name("s23"), None);
        assert_eq!(work_name("%23"), None);
        assert_eq!(work_name("s23 · relay-tests"), Some("relay-tests"));
        assert_eq!(work_name("s3-checks"), Some("s3-checks"));
    }

    #[test]
    fn only_unrepresented_checkouts_are_offered_and_unread_follows_the_pane() {
        let pane = |id: &str, path: &str| Pane {
            id: id.into(),
            cwd: path.into(),
            session: tmux::session(path),
            agent: "codex".into(),
            agent_session: id.into(),
            ..Default::default()
        };
        let remote = |id: &str| Pane {
            session: tmux::session("/app"),
            branch: "connect-ssh".into(),
            machine: "fedora".into(),
            ..pane(id, "/server/app")
        };
        let sources = Sources {
            roots: vec!["/app".into()],
            folders: ["/app", "/fix", "/tests", "/copy"]
                .map(|p| (p.into(), 0))
                .into(),
            branches: [
                ("/app".into(), "main".into()),
                ("/fix".into(), "save".into()),
                ("/tests".into(), "check".into()),
            ]
            .into(),
            panes: vec![
                pane("parent", "/fix"),
                Pane {
                    parent: "parent".into(),
                    name: "relay-tests".into(),
                    task: "Run the relay tests".into(),
                    ..pane("child", "/tests")
                },
                remote("one"),
                remote("two"),
            ],
            states: ["parent", "child", "one", "two"]
                .map(|id| (id.into(), State::Done))
                .into(),
            unread: vec![
                ("/fix".into(), "local:/fix#parent".into()),
                ("/app".into(), "fedora:/server/app#%7".into()),
            ],
            ..Default::default()
        };
        let saved = |id: &str, cwd: &str| Conversation {
            id: id.into(),
            cwd: cwd.into(),
            agent: "codex",
            file: Path::new(cwd).join(id),
            said: "Done".into(),
            ..Default::default()
        };
        let heads = sources.heads(
            vec![
                saved("parent", "/fix"),
                saved("parent", "/copy"),
                saved("child", "/tests"),
            ],
            1,
        );
        let data = Catalog::group(&sources, heads, &Zoned::now());
        let project = &data.projects[0];
        let other: Vec<_> = project
            .other_checkouts
            .iter()
            .map(|c| (c.branch.as_str(), c.host()))
            .collect();
        assert_eq!(other, [("main", mallee::places::this_host())]);
        // Finished remote agents stay in the thread list, on their own checkout.
        assert_eq!(project.threads.len(), 4);
        let remote: Vec<_> = project.threads.iter().filter_map(|t| t.remote.as_ref()).collect();
        assert_eq!(remote.len(), 2);
        assert!(remote.iter().all(|r| r.host() == "fedora" && r.branch == "connect-ssh"));
        let parent = project.threads.iter().find(|t| t.head.pane == "parent").unwrap();
        assert_eq!(parent.subs.len(), 1);
        assert_eq!(parent.subs[0].title(), "relay-tests");
        assert_eq!(parent.head.worktree, "save");
        assert_eq!(data.unread[&parent.key()], [("/fix".into(), "local:/fix#parent".into())]);
        // The remote pane id is the remote machine's own; both agents there are unread.
        assert_eq!(data.unread.len(), 3);
        assert!(project.threads.iter().filter(|t| t.remote.is_some()).all(|t| data.unread.contains_key(&t.key())));
    }

    #[test]
    fn worktree_sessions_and_orphaned_subs_keep_their_projects() {
        let pane = |id: &str, parent: &str, cwd: &str| Pane {
            id: id.into(),
            parent: parent.into(),
            cwd: cwd.into(),
            alive: Some(true),
            state: "busy".into(),
            ..Default::default()
        };
        let panes = [
            pane("root", "", "/app/trees/fix/src/"),
            Pane {
                since: Some(20),
                window: 1,
                ..pane("later", "root", "/app")
            },
            Pane {
                since: Some(10),
                window: 8,
                session: tmux::session("/app/trees/fix"),
                machine: "box".into(),
                branch: "topic".into(),
                state: "asks".into(),
                ..pane("earlier", "root", "/remote/app")
            },
            pane("absent", "", "/elsewhere"),
            pane("orphan", "absent", "/app/"),
        ];
        let sources = Sources {
            roots: vec!["/app/".into()],
            folders: HashMap::from([("/app".into(), 0), ("/app/trees/fix".into(), 0)]),
            states: panes
                .iter()
                .map(|p| (p.id.clone(), sub::state(p)))
                .collect(),
            panes: panes.into(),
            ..Default::default()
        };
        let data = Catalog::group(
            &sources,
            sources.heads(vec![], session::now()),
            &Zoned::now(),
        );
        assert!(data.waiting);
        let project = &data.projects[0];
        assert_eq!(project.name(), "app");
        let roots = &project.threads;
        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0].head.cwd, "/app/trees/fix");
        assert_eq!(roots[1].head.pane, "orphan");
        let subs = &roots[0].subs;
        assert_eq!(
            [subs[0].head.pane.as_str(), subs[1].head.pane.as_str()],
            ["earlier", "later"]
        );
        assert_eq!(subs[0].project, Some(0));
        assert_eq!(subs[0].remote.as_ref().unwrap().branch, "topic");
        assert_eq!(roots[0].activity(), State::Waiting);
    }

    #[test]
    fn active_panes_show_up_before_their_first_transcript() {
        let now: Zoned = "2026-03-09T12:00:00-04:00[America/New_York]"
            .parse()
            .unwrap();
        let at = now.timestamp().as_second();
        let panes = ["asks", "busy", "failed", "done"].map(|state| Pane {
            id: state.into(),
            cwd: "/project".into(),
            alive: Some(true),
            state: state.into(),
            since: (state == "busy").then_some((at - 86_400) as u64),
            task: format!("Test {state}"),
            ..Default::default()
        });
        let sources = Sources {
            roots: vec!["/project".into()],
            folders: HashMap::from([("/project".into(), 0)]),
            states: panes
                .iter()
                .map(|p| (p.id.clone(), sub::state(p)))
                .collect(),
            panes: panes.into(),
            ..Default::default()
        };
        let data = Catalog::group(&sources, sources.heads(vec![], at), &now);
        assert!(data.waiting);
        let rows: Vec<_> = data.projects[0]
            .threads
            .iter()
            .map(|t| (t.title(), t.day, t.state))
            .collect();
        assert_eq!(
            rows,
            [
                ("Test asks", Day::Today, State::Waiting),
                ("Test failed", Day::Today, State::Failed),
                ("Test busy", Day::Yesterday, State::Working)
            ]
        );
    }

    #[test]
    fn an_agent_started_with_a_message_is_listed_before_its_transcript_and_takes_koalas_row() {
        let pane = |id: &str, path: &str, since| Pane {
            id: id.into(),
            cwd: path.into(),
            session: tmux::session(path),
            agent: "codex".into(),
            alive: Some(true),
            since,
            ..Default::default()
        };
        let panes = vec![
            pane("%1", "/app", None),
            pane("%2", "/app", Some(100)),
            pane("%3", "/agent", Some(100)),
            pane("%4", "/agent", Some(100)),
            pane("%5", "/agent", None),
        ];
        let sources = Sources {
            roots: vec!["/app".into()],
            folders: [("/app".into(), 0)].into(),
            home: "/agent".into(),
            states: panes.iter().map(|p| (p.id.clone(), State::Idle)).collect(),
            panes,
            ..Default::default()
        };
        let data = Catalog::group(&sources, sources.heads(vec![], 5000), &Zoned::now());
        let listed: Vec<_> = data.projects[0].threads.iter().map(|t| &*t.head.pane).collect();
        assert_eq!(listed, ["%2"], "%1 was only opened");
        // Two in one second: the later. %5 was only opened, though it counts as active now.
        assert_eq!(data.koala.head.pane, "%4");
    }

    #[test]
    fn only_roots_count_and_a_new_sub_does_not_change_its_parents_day() {
        let now: Zoned = "2026-03-09T00:15:00-04:00[America/New_York]"
            .parse()
            .unwrap();
        let at = now.timestamp().as_second();
        let pane = |id: &str, parent: &str, state: &str| Pane {
            id: id.into(),
            parent: parent.into(),
            agent: "codex".into(),
            agent_session: id.into(),
            cwd: match id {
                "koala" | "koala-2" => "/agent",
                "helper" => "/other",
                "parent" => "/project",
                _ => "/tree",
            }.into(),
            alive: Some(true),
            state: state.into(),
            ..Default::default()
        };
        let panes = [
            Pane {
                session: tmux::session("/agent"),
                ..pane("koala", "", "done")
            },
            Pane {
                session: tmux::session("/agent"),
                ..pane("koala-2", "", "asks")
            },
            pane("helper", "koala", "done"),
            pane("parent", "", "done"),
            pane("child", "parent", "busy"),
            pane("grandchild", "child", "asks"),
        ];
        let head = |id: &str, cwd: &str, age: i64| {
            session::head(
                Conversation {
                    id: id.into(),
                    agent: "codex",
                    cwd: cwd.into(),
                    active: at - age,
                    asked: id.into(),
                    ..Default::default()
                },
                &panes,
            )
        };
        let sources = Sources {
            roots: vec!["/project".into(), "/other".into()],
            folders: HashMap::from([
                ("/project".into(), 0),
                ("/tree".into(), 0),
                ("/other".into(), 1),
            ]),
            home: "/agent".into(),
            panes: panes.to_vec(),
            states: panes
                .iter()
                .map(|p| (p.id.clone(), sub::state(p)))
                .collect(),
            ..Default::default()
        };
        let mut data = Catalog::group(
            &sources,
            vec![
                head("grandchild", "/tree", 1),
                head("child", "/tree", 2),
                head("helper", "/other", 3),
                head("first", "/project", 4),
                head("second", "/project", 5),
                head("parent", "/project", 3600),
                // The spring daylight-saving transition made yesterday 23 hours long.
                head("old", "/project", 86400),
                head("pin", "/project", 172800),
                head("koala", "/agent", 7),
                // Just started: listed last, before its first transcript.
                head("koala-2", "/agent", 0),
            ],
            &now,
        );
        let roots = &data.projects[0].threads;
        assert_eq!(
            roots
                .iter()
                .map(|r| (r.head.id.as_str(), r.day))
                .collect::<Vec<_>>(),
            [
                ("first", Day::Today),
                ("second", Day::Today),
                ("parent", Day::Yesterday),
                ("old", Day::Earlier),
                ("pin", Day::Earlier)
            ]
        );
        // With no pane and no file, a thread began when it was last active.
        assert_eq!(roots[1].started, at - 5);
        assert_eq!(data.koala.head.id, "koala-2");
        assert_eq!(data.koala.subs[0].head.id, "helper");
        assert_eq!(data.koala.state, State::Waiting);
        assert_eq!(data.koala.subs[0].project, Some(1));
        assert!(data.projects[1].threads.is_empty());
        assert_eq!(roots[2].subs[0].head.id, "child");
        assert_eq!(roots[2].subs[0].subs[0].head.id, "grandchild");
        assert_eq!(roots[2].state, State::Done);
        assert_eq!(roots[2].activity(), State::Waiting);
        assert!(data.waiting);
        let project = &mut data.projects[0];
        let parent = &mut project.threads[2];
        parent.day = Day::Earlier;
        parent.state = State::Failed;
        assert_eq!(project.activity(), State::Waiting);
        assert!(project.threads[2].stays(None));
        project.threads[2].subs[0].subs[0].state = State::Done;
        assert_eq!(project.activity(), State::Failed);
        project.threads[2].state = State::Done;
        assert_eq!(project.activity(), State::Working);
        project.threads[2].subs[0].state = State::Done;
        assert!(!project.threads[2].stays(None));
        let selected = project.threads[2].subs[0].subs[0].key();
        assert!(project.threads[2].stays(Some(&selected)));
        assert!(!project.threads[3].stays(Some(&selected)));
    }
}
