//! Where every thread on this machine comes from: the projects, their checkouts, the agents' panes and what
//! finished unread. The browser's and the phone's home lists make their threads of it.
use crate::{alone, config_file, mux, readers, session, sub::{self, State}, tmux, types::ConversationHead};
use std::{collections::{HashMap, HashSet}, path::Path};

/// Old sub IDs still address panes, but are not names for the UI.
pub fn work_name(label: &str) -> Option<&str> {
    let label = label.trim();
    let (first, rest) = label.split_once(" · ").unwrap_or((label, ""));
    let pane =
        first.len() > 1 && first.starts_with(['s', '%']) && (mux::pane_of(first).starts_with('%') || crate::wired::is(&mux::pane_of(first)));
    let name = if pane { rest } else { label };
    (!name.is_empty()).then_some(name)
}

/// Labels each agent that mallee began with the thread its own process says it has, where no label says one (begun from a
/// phone or the browser and never opened) or an older one (/clear in its own terminal, and nobody watched): that thread would
/// be listed as if at rest, and nothing written there would reach it. Only once it is written, for then its first message is
/// in: a label that comes before would look like another agent to whoever sends it.
pub(crate) fn name_begun(panes: &mut [mux::Pane], conversations: &[readers::Conversation]) {
    // Asking an agy costs a program: only when a thread that no pane is labelled with is new or was written to since.
    type Seen = HashMap<(String, u32), HashSet<(String, i64)>>;
    static SEEN: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
    let claimed: HashSet<(String, String)> = panes.iter().filter(|p| p.alive != Some(false)).map(|p| (p.agent.clone(), p.conversation().to_owned())).collect();
    let free: Vec<_> = conversations.iter().filter(|c| !claimed.contains(&(c.agent.to_owned(), c.id.clone()))).collect();
    for p in panes.iter_mut().filter(|p| p.managed && p.parent.is_empty() && p.machine.is_empty() && p.terminal.is_none()
        && p.alive != Some(false) && p.agent_session.is_empty()) {
        let now: HashSet<_> = free.iter().filter(|c| c.agent == p.agent).map(|c| (c.id.clone(), c.active)).collect();
        let key = (p.id.clone(), p.pid);
        if SEEN.lock().unwrap().get_or_insert_default().get(&key).map_or(now.is_empty(), |seen| now.is_subset(seen)) { continue; }
        let Some(id) = crate::threads::session(&p.pid.to_string(), &p.agent) else { continue };
        if free.iter().any(|c| c.agent == p.agent && c.id == id) {
            mux::tag(&p.id, "conv", &id);
            p.conv = id;
        }
        SEEN.lock().unwrap().get_or_insert_default().insert(key, now);
    }
    crate::switching::begun(panes, conversations);
}

#[derive(Clone, Default)]
pub struct Sources {
    pub roots: Vec<String>,
    pub folders: HashMap<String, usize>,
    pub branches: HashMap<String, String>,
    pub tips: HashMap<String, String>,
    pub unread: Vec<(String, String)>,
    pub home: String,
    pub panes: Vec<mux::Pane>,
    pub states: HashMap<String, State>,
}

impl Sources {
    pub fn read(cwd: &Path) -> (Vec<String>, Self) {
        Self::read_with_checkouts(cwd, |_, _, _| {})
    }

    pub(crate) fn read_with_checkouts(cwd: &Path, mut visit: impl FnMut(&[(String, String)], bool, bool)) -> (Vec<String>, Self) {
        let home = config_file("agent").to_string_lossy().into_owned();
        // Read again each round: the agents' folders only once, and only while nothing else names a project.
        static FOUND: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        let user_home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
        let file = config_file("projects");
        let recent = alone::projects(&file);
        let saved: HashSet<_> = recent.iter().cloned().collect();
        let roots: Vec<String> = alone::app_projects(cwd, recent, &user_home, || {
            // Discover on first use, never refill a recent list the person emptied.
            if file.exists() { Vec::new() } else { FOUND.get_or_init(readers::folders).clone() }
        })
            .into_iter()
            .filter(|root| Path::new(root) != Path::new(&home))
            .collect();
        let mut folders = HashMap::new();
        let mut branches = HashMap::new();
        let mut tips = HashMap::new();
        // Home, sidebar and inbox can start together. Bound cold Git probes across readers
        // and merge each batch in saved order so folder indices stay stable.
        static LANES: [std::sync::Mutex<()>; 6] = [const { std::sync::Mutex::new(()) }; 6];
        let mut projects = vec![None; roots.len()];
        std::thread::scope(|scope| {
            let size = roots.len().div_ceil(LANES.len()).max(1);
            for ((chunk, out), lane) in roots.chunks(size).zip(projects.chunks_mut(size)).zip(&LANES) {
                scope.spawn(move || {
                    let _turn = lane.lock().unwrap_or_else(|e| e.into_inner());
                    for (root, slot) in chunk.iter().zip(out) {
                        let repo = mallee_branches::Repo::open(Path::new(root)).ok();
                        *slot = Some((session::checkout_heads(root, repo.as_ref()), repo.is_some()));
                    }
                });
            }
        });
        for (i, project) in projects.into_iter().enumerate() {
            let (heads, git) = project.unwrap();
            let trees: Vec<_> = heads.into_iter().map(|(path, name, tip)| {
                if !tip.is_empty() { tips.insert(path.clone(), tip); }
                (path, name)
            }).collect();
            visit(&trees, git, saved.contains(&roots[i]));
            for (path, branch) in trees {
                if !branch.is_empty() {
                    branches.insert(path.clone(), branch);
                }
                folders.insert(path, i);
            }
        }
        let mut sources = Self { roots, folders, branches, tips, home, ..Default::default() };
        sources.look();
        let Self { folders, panes, home, .. } = &sources;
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
        (paths, sources)
    }

    /// The panes, what each does and what is unread, as they are now.
    pub fn look(&mut self) {
        let file = config_file("unread");
        self.unread = self.folders.keys()
            .flat_map(|path| alone::unread(&file, path).into_iter().map(|t| (path.clone(), t)))
            .collect();
        self.panes = mux::all_panes();
        // A run's agent is looked at on its screen: one it left open can wait there, for a sign-in too, though its
        // hooks say it is done.
        self.states = self.panes.iter().map(|p| (p.id.clone(), if p.factory.is_empty() { sub::state(p) } else { sub::observe(p).0 })).collect();
    }

    /// `name_begun`, of the panes read here.
    pub fn name_begun(&mut self, conversations: &[readers::Conversation]) { name_begun(&mut self.panes, conversations); }

    pub fn heads(&self, conversations: Vec<readers::Conversation>, now: i64) -> Vec<ConversationHead> {
        self.heads_of(session::list_heads, conversations, now)
    }

    /// As `heads`, also of the threads that are too many to list.
    pub(crate) fn every_head(&self, conversations: Vec<readers::Conversation>, now: i64) -> Vec<ConversationHead> {
        self.heads_of(session::every_head, conversations, now)
    }

    fn heads_of(&self, list: fn(Vec<readers::Conversation>, Vec<mux::Pane>) -> Vec<ConversationHead>, conversations: Vec<readers::Conversation>, now: i64) -> Vec<ConversationHead> {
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
        let mut heads = list(conversations, panes);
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
                        // (one of two that a switch left: whichever has the conversation's row, a person chooses between both)
                        && (p.alive == Some(false) || p.conversation().is_empty()
                            || !self.panes.iter().any(|o| o.id != p.id && o.alive != Some(false) && o.agent == p.agent && o.conversation() == p.conversation()))
                        && mux::tagged(&p.id, crate::switching::MADE_FOR).is_empty()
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
                        window: Some(crate::types::WinRef { index: p.window }),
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
            if h.model.is_empty() || p.marks_after(h.conv.model_at) {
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

    /// The checkouts by the tmux session mallee keeps for each.
    pub fn sessions(&self) -> HashMap<String, (&str, usize)> {
        self.folders.iter().map(|(path, &i)| (tmux::session(path), (path.as_str(), i))).collect()
    }

    /// The checkout here a thread belongs to, and its project (its place in `roots`): by its folder, else
    /// by its pane's session, which is all that places an agent running on another machine.
    pub fn placed(&self, sessions: &HashMap<String, (&str, usize)>, cwd: &str, pane: Option<&mux::Pane>) -> Option<(String, usize)> {
        let local = pane.is_none_or(|p| p.machine.is_empty());
        if local && let Some(&i) = self.folders.get(cwd) {
            return Some((cwd.to_owned(), i));
        }
        sessions.get(&pane?.session).map(|&(path, i)| (path.to_owned(), i))
    }

    /// What says that this finished thread was not looked at yet, for `alone::keep_read` to take away: its pane (after
    /// "", for no checkout), and the `(checkout, target)` lines on disk; `machine` is "" for one here. The TUI keys a
    /// remote agent by its own machine's pane, which is never seen here.
    pub fn unread_of(&self, machine: &str, cwd: &str, pane: &str) -> Vec<(String, String)> {
        let host = if machine.is_empty() { "local" } else { machine };
        self.unread
            .iter()
            .filter(|(_, target)| {
                target
                    .split_once(':')
                    .filter(|(at, _)| *at == host)
                    .and_then(|(_, rest)| rest.rsplit_once('#'))
                    .is_some_and(|(path, id)| path == cwd && (!machine.is_empty() || id == pane))
            })
            .cloned()
            .chain(self.panes.iter().filter(|p| p.id == pane && p.unread()).map(|p| (String::new(), p.id.clone())))
            .collect()
    }
}

#[test]
fn pane_ids_never_replace_work_names() {
    assert_eq!(work_name("s23"), None);
    assert_eq!(work_name("%23"), None);
    assert_eq!(work_name("s23 · relay-tests"), Some("relay-tests"));
    assert_eq!(work_name("s3-checks"), Some("s3-checks"));
}
