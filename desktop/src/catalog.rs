//! A single read of the agent histories for all local projects and koala.
use jiff::{Timestamp, Zoned};
use mallee::{alone, config_file, kept, mux, readers, session, sub, tmux, types::ConversationHead};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum State {
    Idle,
    Done,
    Working,
    Failed,
    Waiting,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Day {
    Pinned,
    Today,
    Yesterday,
    Earlier,
}

pub struct Thread {
    pub head: ConversationHead,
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
    pub fn key(&self) -> &str {
        if self.head.id.is_empty() {
            &self.head.pane
        } else {
            &self.head.id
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

    pub fn find(&self, key: &str) -> Option<&Self> {
        if self.key() == key {
            Some(self)
        } else {
            self.subs.iter().find_map(|s| s.find(key))
        }
    }

    pub fn activity(&self) -> State {
        self.subs
            .iter()
            .map(Self::activity)
            .fold(self.state, State::max)
    }

    fn nest(&mut self, children: &mut HashMap<String, Vec<Thread>>) {
        self.subs = children.remove(&self.head.pane).unwrap_or_default();
        // Leave siblings in pane order while the agents take turns writing.
        self.subs
            .sort_by_key(|s| s.head.window.as_ref().map(|w| w.index));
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
    pub fn name(&self) -> &str {
        self.root.rsplit('/').next().unwrap_or(&self.root)
    }
}

pub struct Catalog {
    pub projects: Vec<Project>,
    pub koala: Thread,
    pub waiting: bool,
}

impl Catalog {
    pub fn read(cwd: &Path) -> Self {
        let home = config_file("agent").to_string_lossy().into_owned();
        let mut roots = vec![alone::project(cwd)];
        for root in alone::projects(&config_file("projects")) {
            if root != home && !roots.contains(&root) {
                roots.push(root);
            }
        }
        let mut folders = HashMap::new();
        for (i, root) in roots.iter().enumerate() {
            for path in session::project_roots(root) {
                folders.insert(path, i);
            }
        }
        let mut paths: Vec<_> = folders.keys().cloned().collect();
        paths.push(home.clone());
        let conversations = readers::list_all(&paths);
        let mut panes = mux::all_panes();
        let mut subs: Vec<_> = panes
            .extract_if(.., |p| !p.parent.is_empty() && p.machine.is_empty())
            .collect();
        for p in &mut subs {
            if p.agent_session.is_empty() {
                p.agent_session.clone_from(&p.conv);
            }
        }
        sub::place_sessions(&mut subs);
        panes.extend(subs);
        let mut heads = session::list_heads(conversations, panes.clone());
        // A pane can have subs or be waiting before its first local transcript exists.
        let home_session = tmux::session(&home);
        for p in &panes {
            if p.parent.is_empty()
                && p.session != home_session
                && !panes.iter().any(|s| s.parent == p.id)
            {
                continue;
            }
            let h = match heads.iter_mut().find(|h| h.pane == p.id) {
                Some(h) => h,
                None => {
                    let cwd = if p.worktree.is_empty() {
                        mux::cwd(&p.id)
                    } else {
                        p.worktree.clone()
                    };
                    heads.push(ConversationHead {
                        pane: p.id.clone(),
                        id: p.agent_session.clone(),
                        agent: p.agent.clone(),
                        cwd,
                        window: Some(mallee::types::WinRef { index: p.window }),
                        ..Default::default()
                    });
                    heads.last_mut().unwrap()
                }
            };
            if !p.parent.is_empty() {
                for label in ["name", "task"] {
                    let name = mux::tagged(&p.id, label);
                    if !name.is_empty() {
                        h.asked = name;
                        break;
                    }
                }
            }
            if h.model.is_empty() {
                h.model = mux::tagged(&p.id, "model");
            }
        }
        let archived = kept::ids("archived");
        heads.retain(|h| !archived.contains(&h.id));
        Self::group(
            roots,
            &folders,
            &home,
            heads,
            &panes,
            &kept::ids("pinned"),
            &Zoned::now(),
        )
    }

    fn group(
        roots: Vec<String>,
        folders: &HashMap<String, usize>,
        home: &str,
        heads: Vec<ConversationHead>,
        panes: &[mux::Pane],
        pinned: &[String],
        now: &Zoned,
    ) -> Self {
        let mut projects: Vec<_> = roots
            .into_iter()
            .map(|root| Project {
                root,
                threads: vec![],
            })
            .collect();
        let mut children: HashMap<String, Vec<Thread>> = HashMap::new();
        let mut koala = Thread {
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
        let waiting = panes
            .iter()
            .any(|p| p.machine.is_empty() && p.state == "asks");
        let parents: HashSet<_> = panes
            .iter()
            .filter(|p| is_koala(p) || heads.iter().any(|h| h.pane == p.id))
            .map(|p| p.id.as_str())
            .collect();
        for h in heads {
            let pane = panes.iter().find(|p| p.id == h.pane);
            let state = match pane.map(|p| p.state.as_str()) {
                Some("asks") => State::Waiting,
                Some("busy") => State::Working,
                Some("failed" | "error" | "ended") => State::Failed,
                Some("done") => State::Done,
                None if !h.said.is_empty() => State::Done,
                _ => State::Idle,
            };
            let parent = pane.map_or("", |p| p.parent.as_str());
            if parent.is_empty() && (h.cwd == home || pane.is_some_and(is_koala)) {
                if koala.head.id.is_empty() || (koala.head.pane.is_empty() && pane.is_some()) {
                    koala.head = h;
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
                branch: mux::tagged(&p.id, "branch"),
            });
            let project = folders.get(&h.cwd).copied().or_else(|| {
                let session = &pane?.session;
                projects
                    .iter()
                    .position(|p| tmux::session(&p.root) == *session)
            });
            let thread = Thread {
                head: h,
                state,
                project,
                remote,
                day,
                subs: vec![],
            };
            if parents.contains(parent) {
                children.entry(parent.into()).or_default().push(thread);
            } else if let Some(project) = project {
                projects[project].threads.push(thread);
            }
        }
        for pane in panes.iter().filter(|p| is_koala(p)) {
            for mut sub in children.remove(&pane.id).unwrap_or_default() {
                sub.nest(&mut children);
                koala.subs.push(sub);
            }
        }
        koala
            .subs
            .sort_by_key(|s| s.head.window.as_ref().map(|w| w.index));
        for project in &mut projects {
            project
                .threads
                .sort_by_key(|t| (t.day, std::cmp::Reverse(t.head.conv.active)));
            for thread in &mut project.threads {
                thread.nest(&mut children);
            }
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
        let data = Catalog::group(
            vec!["/project".into(), "/other".into()],
            &HashMap::from([
                ("/project".into(), 0),
                ("/tree".into(), 0),
                ("/other".into(), 1),
            ]),
            "/agent",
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
            &panes,
            &["pin".into()],
            &now,
        );
        let roots = &data.projects[0].threads;
        assert_eq!(
            roots.iter().map(|r| (r.key(), r.day)).collect::<Vec<_>>(),
            [
                ("pin", Day::Pinned),
                ("first", Day::Today),
                ("second", Day::Today),
                ("parent", Day::Yesterday),
                ("old", Day::Earlier)
            ]
        );
        assert_eq!(data.koala.subs[0].key(), "helper");
        assert_eq!(data.koala.subs[0].project, Some(1));
        assert!(data.projects[1].threads.is_empty());
        assert_eq!(roots[3].subs[0].key(), "child");
        assert_eq!(roots[3].subs[0].subs[0].key(), "grandchild");
        assert_eq!(roots[3].state, State::Done);
        assert_eq!(roots[3].activity(), State::Waiting);
        assert!(data.waiting);
    }
}
