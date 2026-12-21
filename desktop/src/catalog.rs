//! A single read of the agent histories for all local projects and koala.
use jiff::{Timestamp, Zoned};
use mallee::{alone, config_file, kept, mux, readers, session, sub, tmux, types::ConversationHead};
use std::{collections::HashMap, path::Path, sync::Arc};

pub use mallee::sub::State;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Day {
    Pinned,
    Today,
    Yesterday,
    Earlier,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ThreadKey {
    Transcript(String, std::path::PathBuf),
    Pane(String),
}

pub struct Thread {
    pub head: ConversationHead,
    pub pane: Option<Arc<mux::Pane>>,
    pub state: State,
    pub project: Option<usize>,
    pub remote: Option<Remote>,
    pub subs: Vec<Thread>,
    pub day: Day,
}

pub struct Remote {
    pub machine: String,
    pub branch: String,
}

impl Thread {
    pub fn key(&self) -> ThreadKey {
        match self.conversation() {
            Some(c) => ThreadKey::Transcript(c.id.clone(), c.file.clone()),
            None => ThreadKey::Pane(self.head.pane.clone()),
        }
    }

    pub fn title(&self) -> &str {
        let title = self.head.title();
        if title.is_empty() {
            "New Thread"
        } else {
            title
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
}

pub struct Catalog {
    pub projects: Vec<Project>,
    pub koala: Thread,
    pub waiting: bool,
}

#[derive(Default)]
struct Sources {
    roots: Vec<String>,
    folders: HashMap<String, usize>,
    home: String,
    panes: Vec<mux::Pane>,
    states: HashMap<String, State>,
    pinned: Vec<String>,
    archived: Vec<String>,
}

impl Sources {
    fn read(cwd: &Path) -> (Vec<String>, Self) {
        let home = config_file("agent").to_string_lossy().into_owned();
        let mut roots = Vec::new();
        let saved = alone::projects(&config_file("projects"));
        for root in std::iter::once(alone::project(cwd)).chain(saved) {
            if !root.is_empty() && Path::new(&root) != Path::new(&home) && !roots.contains(&root) {
                roots.push(root);
            }
        }
        let mut folders = HashMap::new();
        for (i, root) in roots.iter().enumerate() {
            for path in session::project_roots(root) {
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
                home,
                panes,
                states,
                pinned: kept::ids("pinned"),
                archived: kept::ids("archived"),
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
            let h = match heads.iter_mut().find(|h| h.pane == p.id) {
                Some(h) => h,
                None => {
                    if p.parent.is_empty()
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
            if (!p.parent.is_empty() || h.title().is_empty())
                && let Some(name) = [&p.name, &p.task].into_iter().find(|s| !s.is_empty())
            {
                h.asked.clone_from(name);
            }
            if h.model.is_empty() {
                h.model.clone_from(&p.model);
            }
        }
        heads.retain(|h| !self.archived.contains(&h.id));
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

    fn group(sources: &Sources, heads: Vec<ConversationHead>, now: &Zoned) -> Self {
        let Sources {
            roots,
            folders,
            home,
            panes,
            states,
            pinned,
            ..
        } = sources;
        let mut projects: Vec<_> = roots
            .iter()
            .cloned()
            .map(|root| Project {
                root,
                threads: vec![],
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
        };
        let home_session = tmux::session(home);
        let is_koala = |p: &mux::Pane| p.session == home_session && p.parent.is_empty();
        let waiting = states.values().any(|s| *s == State::Waiting);
        let sessions: HashMap<_, _> = folders
            .iter()
            .map(|(path, &index)| (tmux::session(path), (path, index)))
            .collect();
        let by_id: HashMap<_, _> = panes.iter().map(|p| (p.id.as_str(), p)).collect();
        for mut h in heads {
            let pane = by_id.get(h.pane.as_str()).copied();
            let state = match states.get(&h.pane) {
                Some(&state) => state,
                None if h.said.is_empty() => State::Idle,
                None => State::Done,
            };
            let parent = pane.map_or("", |p| p.parent.as_str());
            if parent.is_empty() && (h.cwd == *home || pane.is_some_and(is_koala)) {
                if koala.head.id.is_empty() || (koala.head.pane.is_empty() && pane.is_some()) {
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
            let day = if pinned.contains(&h.id) {
                Day::Pinned
            } else if date >= Some(now.date()) {
                Day::Today
            } else if date == now.date().yesterday().ok() {
                Day::Yesterday
            } else {
                Day::Earlier
            };
            let remote = pane.filter(|p| !p.machine.is_empty()).map(|p| Remote {
                machine: p.machine.clone(),
                branch: p.branch.clone(),
            });
            let local = folders.get(&h.cwd).copied().filter(|_| remote.is_none());
            let project = local.or_else(|| {
                let (path, index) = sessions.get(&pane?.session)?;
                if remote.is_none() {
                    h.cwd.clone_from(path);
                }
                Some(*index)
            });
            let thread = Thread {
                head: h,
                pane: pane.cloned().map(Arc::new),
                state,
                project,
                remote,
                day,
                subs: vec![],
            };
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
        for project in &mut projects {
            project
                .threads
                .sort_by_key(|t| (t.day, std::cmp::Reverse(t.head.conv.active)));
        }
        Self {
            projects,
            koala,
            waiting,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mallee::{mux::Pane, readers::Conversation};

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
                "koala" => "/agent",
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
            pinned: vec!["pin".into()],
            ..Default::default()
        };
        let data = Catalog::group(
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
                ("pin", Day::Pinned),
                ("first", Day::Today),
                ("second", Day::Today),
                ("parent", Day::Yesterday),
                ("old", Day::Earlier)
            ]
        );
        assert_eq!(data.koala.subs[0].head.id, "helper");
        assert_eq!(data.koala.subs[0].project, Some(1));
        assert!(data.projects[1].threads.is_empty());
        assert_eq!(roots[3].subs[0].head.id, "child");
        assert_eq!(roots[3].subs[0].subs[0].head.id, "grandchild");
        assert_eq!(roots[3].state, State::Done);
        assert_eq!(roots[3].activity(), State::Waiting);
        assert!(data.waiting);
    }
}
