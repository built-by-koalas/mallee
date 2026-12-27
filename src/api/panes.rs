//! Per-checkout tabs. Each writer compares its revision under the same lock as removal.
use super::{Backend, Result, ThreadKey, err, side};
use crate::{artifacts, design, files, notes, readers, terminal};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panes {
    pub revision: u64,
    pub left: PaneSide,
    pub right: PaneSide,
    pub right_open: bool,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaneSide {
    pub panes: Vec<Pane>,
    pub split: Split,
    pub front: u8,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pane {
    pub tabs: Vec<Tab>,
    pub current: u16,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    #[default]
    Beside,
    Below,
}
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Tab {
    Thread(ThreadKey),
    Chooser,
    Begin {
        id: String,
        project: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
    },
    Step {
        run: String,
        step: String,
        kept: bool,
    },
    Setup {
        app: String,
    },
    Run {
        run: String,
    },
    Design {
        name: String,
    },
    Note {
        name: String,
    },
    Terminal {
        tab: String,
    },
    File {
        path: String,
    },
    Page {
        page: Page,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    New,
    Changes,
    Tasks,
    Docs,
    Files,
    Usage,
    Machines,
    Inbox,
    Apps,
    App(String),
    Notes,
    Designs,
    Agents,
    Jobs,
    Worktrees,
}

impl Panes {
    fn validate(&self, checkout: &str) -> Result<()> {
        let mut seen = HashSet::new();
        for (left, side) in [(true, &self.left), (false, &self.right)] {
            if side.panes.len() > 2 || usize::from(side.front) >= side.panes.len().max(1) {
                return Err(
                    "Choose an existing pane on each side, with at most two per side.".into(),
                );
            }
            for pane in &side.panes {
                if usize::from(pane.current) >= pane.tabs.len()
                    || pane.tabs.len() > usize::from(u16::MAX) + 1
                {
                    return Err("Choose an existing tab in each pane.".into());
                }
                for tab in &pane.tabs {
                    if left != tab.left() {
                        return Err(
                            "Keep conversations on the left and other tabs on the right.".into(),
                        );
                    }
                    let mut id = tab.clone();
                    match &mut id {
                        Tab::Thread(t)
                            if t.cwd != checkout || t.id.is_empty() || t.agent.is_empty() =>
                        {
                            return Err("Choose a thread in this checkout.".into());
                        }
                        Tab::Step { kept, .. } => *kept = false,
                        Tab::Begin { project, provider, .. } => {
                            *project = None;
                            *provider = None;
                        }
                        Tab::File { path } if !file_path(path) =>
                        {
                            return Err("Choose a file inside this checkout.".into());
                        }
                        _ => (),
                    }
                    if !seen.insert(id) {
                        return Err("A tab can only be open once.".into());
                    }
                }
            }
        }
        Ok(())
    }
}
fn file_path(path: &str) -> bool {
    !path.is_empty() && Path::new(path).components().all(|p| matches!(p, std::path::Component::Normal(_)))
}

pub const GONE: &str = "That isn't here any more.";

impl PaneSide {
    fn retain(&mut self, mut exists: impl FnMut(&Tab) -> Result<bool>) -> Result<()> {
        let mut front = 0;
        let mut kept = vec![];
        for (i, mut pane) in self.panes.drain(..).enumerate() {
            let mut current = 0;
            let mut tabs = vec![];
            for (j, tab) in pane.tabs.drain(..).enumerate() {
                if j == usize::from(pane.current) {
                    current = tabs.len();
                }
                if exists(&tab)? {
                    tabs.push(tab)
                }
            }
            if tabs.is_empty() {
                continue;
            }
            if i == usize::from(self.front) {
                front = kept.len() as u8;
            }
            kept.push(Pane {
                current: current.min(tabs.len() - 1) as u16,
                tabs,
            });
        }
        self.panes = kept;
        self.front = front;
        Ok(())
    }
}
pub(crate) fn file(checkout: &str) -> PathBuf {
    crate::config_file("panes").join(format!("{}.json", notes::hash(checkout.as_bytes())))
}

/// Only a known missing directory counts. A permission error does not mean it moved.
pub fn missing_checkout(path: &Path) -> bool {
    path.is_absolute() && match path.metadata() {
        Ok(info) => !info.is_dir(),
        Err(e) => matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory),
    }
}

impl Backend {
    pub(crate) fn checkout_dir(&self, checkout: &str) -> Result<PathBuf> {
        if !side::enabled() {
            return Err("Turn on New layout first.".into());
        }
        let dir = if checkout == "koala" {
            crate::config_file("agent")
        } else {
            let path = Path::new(checkout);
            if !path.is_absolute() || !path.is_dir() {
                return Err("Choose an existing checkout.".into());
            }
            let here = self.root.to_string_lossy();
            if here != checkout
                && !std::iter::once(here.into_owned())
                    .chain(crate::alone::projects(&crate::config_file("projects")))
                    .any(|root| {
                        crate::session::project_checkouts(&root)
                            .iter()
                            .any(|(p, _)| p == checkout)
                    })
            {
                return Err("Choose a checkout in a registered project.".into());
            }
            path.to_owned()
        };
        Ok(dir)
    }
    pub fn panes(&mut self, checkout: &str, save: Option<(u64, Panes)>) -> Result<(Panes, bool)> {
        self.checked_panes(checkout, save, None)
    }

    fn checked_panes(&mut self, checkout: &str, save: Option<(u64, Panes)>, opening: Option<&Tab>) -> Result<(Panes, bool)> {
        let dir = self.checkout_dir(checkout)?;
        let path = file(checkout);
        let (saved, stale) = {
            let _lock = files::turn(&path)?;
            if checkout != "koala" && !dir.is_dir() {
                return Err("This checkout was removed.".into());
            }
            let text = files::read(&path)?;
            let mut previous = if text.is_empty() {
                None
            } else {
                Some(serde_json::from_str::<Panes>(&text).map_err(err)?)
            };
            let revision = previous.as_ref().map_or(0, |p| p.revision);
            let mut stale = false;
            if let Some((expect, mut value)) = save {
                if expect != revision {
                    stale = true
                } else {
                    value.validate(checkout)?;
                    value.revision = revision.checked_add(1).ok_or("Pane revision exhausted.")?;
                    files::write(&path, &serde_json::to_string(&value).map_err(err)?)?;
                    previous = Some(value);
                }
            }
            (previous, stale)
        };
        let mut p = saved.unwrap_or(Panes {
            revision: 0,
            left: PaneSide::default(),
            right: PaneSide::default(),
            right_open: false,
        });
        let cwd = dir.to_str().ok_or("Invalid checkout.")?;
        let roots = [cwd.to_owned()];
        let mut heads = None;
        let mut active = None;
        let mut installed = None;
        let mut terminals = None;
        let mut runs = None;
        let mut exists = |tab: &Tab| -> Result<bool> {
            Ok(match tab {
                Tab::Thread(k) => {
                    // Both the app-server and Claude can name a live session before its first transcript.
                    if !k.id.starts_with("pane:") && (crate::wired::running_thread(k)
                        || heads.get_or_insert_with(|| readers::list_all(&roots))
                            .iter().any(|h| h.id == k.id && h.agent == k.agent && h.cwd == cwd)) {
                        true
                    } else {
                        if active.is_none() { active = Some(self.side(side::group())?); }
                        active.as_ref().is_some_and(|rows| rows.iter().any(|r| r.live_local(k)
                            || k.id.starts_with("pane:") && r.thread.as_ref() == Some(k)))
                    }
                }
                Tab::Begin { .. } | Tab::Chooser => true,
                Tab::Setup { app } | Tab::Page {page: Page::App(app)}
                    if {
                        let draft = self.registry.draft(None)?;
                        draft.uninstalled.contains(app) || draft.editable()?.id == *app
                    } => true,
                Tab::Page {
                    page: Page::App(app),
                }
                | Tab::Setup { app } => {
                    if installed.is_none() {
                        installed = Some(self.registry.installed()?);
                    }
                    installed
                        .as_ref()
                        .unwrap()
                        .iter()
                        .any(|(m, _)| m.id == *app)
                }
                Tab::Page { .. } => true,
                Tab::Step { run, .. } | Tab::Run { run } => {
                    if runs.is_none() {
                        let mut all = if notes::repo_dir_in(&dir).is_some() {
                            crate::factory::runs(&dir)?
                        } else {
                            vec![]
                        };
                        if installed.is_none() {
                            installed = Some(self.registry.installed()?);
                        }
                        all.extend(
                            installed
                                .as_ref()
                                .unwrap()
                                .iter()
                                .flat_map(|(_, s)| &s.records)
                                .flat_map(|r| &r.runs)
                                .map(|j| j.run.clone()),
                        );
                        runs = Some(all);
                    }
                    runs.as_ref().unwrap().iter().any(|r| {
                        r.id == *run
                            && match tab {
                                Tab::Step { step, .. } => r.steps.iter().any(|s| s.id == *step),
                                _ => true,
                            }
                    })
                }
                Tab::Terminal { tab } => {
                    if terminals.is_none() {
                        terminals = Some(terminal::list(&dir)?)
                    }
                    terminals.as_ref().unwrap().iter().any(|t| t.id == *tab)
                }
                Tab::File { path } => dir.join(path).is_file(),
                Tab::Design { name } => design::Designs::open(
                    &artifacts::Store::directory(&dir)?.join("mallee-designs"),
                )?
                .read(name)?
                .is_some(),
                Tab::Note { name } => {
                    notes::Notes::open(&artifacts::Store::directory(&dir)?.join("mallee-notes"))?
                        .read(name)?
                        .is_some()
                }
            })
        };
        // A link can disappear between listing and selection. Never save a phantom tab.
        if let Some(tab) = opening {
            match tab {
                Tab::File { path } if !file_path(path) => return Err("Choose a file inside this checkout.".into()),
                Tab::Thread(t) if t.cwd != checkout => return Err("Choose a thread in this checkout.".into()),
                _ if !exists(tab)? => return Err(GONE.into()),
                _ => {}
            }
        }
        p.left.retain(&mut exists)?;
        let had_tabs = !p.right.panes.is_empty();
        p.right.retain(&mut exists)?;
        // A terminal may already have disappeared before Close reaches the pane store.
        if had_tabs && p.right.panes.is_empty() {
            p.right_open = false;
        }
        if p.left.panes.is_empty() && dir.is_dir() {
            if let Some(h) = heads
                .get_or_insert_with(|| readers::list_for_window(&roots, self.polling_window))
                .iter()
                .filter(|h| h.cwd == cwd)
                .max_by_key(|h| h.active)
            {
                p.left.panes.push(Pane {
                    tabs: vec![Tab::Thread(ThreadKey {
                        agent: h.agent.into(),
                        id: h.id.clone(),
                        cwd: checkout.into(),
                    })],
                    current: 0,
                });
            }
        }
        Ok((p, stale))
    }
}

/// Space available to the two sides after the sidebar has taken its share.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "unit", rename_all = "snake_case", deny_unknown_fields)]
pub enum Room {
    Pixels { width: u32, height: u32 },
    Cells { width: u16, height: u16 },
}

/// Both clients send identities, never indexes that could point at a different tab after a race.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Open { tab: Tab },
    Began { id: String, thread: ThreadKey },
    Close { tab: Tab },
    Split { tab: Tab, split: Split, room: Room },
    Right { open: bool },
}

impl Tab {
    fn left(&self) -> bool {
        matches!(
            self,
            Self::Thread(_)
                | Self::Chooser
                | Self::Begin { .. }
                | Self::Step { .. }
                | Self::Setup { .. }
        )
    }
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Step { run, step, .. },
                Self::Step {
                    run: r, step: s, ..
                },
            ) => run == r && step == s,
            (Self::Begin { id, .. }, Self::Begin { id: i, .. }) => id == i,
            _ => self == other,
        }
    }
}

impl Panes {
    pub(super) fn can_split(&self, tab: &Tab, split: Split, room: Room) -> Result<usize> {
        let (side, other) = if tab.left() {
            (&self.left, &self.right)
        } else {
            (&self.right, &self.left)
        };
        let [pane] = side.panes.as_slice() else {
            return Err(if side.panes.is_empty() {
                "Open a tab first."
            } else {
                "This side already has two panes."
            }
            .into());
        };
        let index = pane
            .tabs
            .iter()
            .position(|t| t.same(tab))
            .ok_or("That tab is no longer open.")?;
        let beside = split == Split::Beside;
        let other_width = if tab.left() && !self.right_open {
            0
        } else if other.split == Split::Beside && other.panes.len() == 2 {
            2
        } else {
            1
        };
        let fits = match room {
            Room::Pixels { width, height } => {
                if beside {
                    width >= 320 * (2 + other_width)
                } else {
                    height >= 520 && width > 720
                }
            }
            Room::Cells { width, height } => {
                if beside {
                    u32::from(width) >= 89 + 45 * other_width
                } else {
                    height >= 30 && width >= 89
                }
            }
        };
        if !fits {
            return Err(if beside
                || matches!(
                    room,
                    Room::Pixels { width: 0..=720, .. } | Room::Cells { width: 0..=88, .. }
                ) {
                "No room for two here. Make the window wider."
            } else {
                "No room for two here. Make the window higher."
            }
            .into());
        }
        if pane.tabs.len() == 1 && matches!(tab, Tab::Chooser | Tab::Page { page: Page::New }) {
            return Err("Open another tab first.".into());
        }
        Ok(index)
    }

    fn apply(&mut self, action: Action) -> Result<()> {
        let tab = match action {
            Action::Began { id, thread } => {
                let draft = Tab::Begin { id, project: None, provider: None };
                let tab = Tab::Thread(thread);
                let existing = self.left.panes.iter().any(|p| p.tabs.iter().any(|t| t.same(&tab)));
                if existing {
                    return self.apply(Action::Close { tab: draft });
                }
                let slot = self.left.panes.iter_mut().flat_map(|p| &mut p.tabs)
                    .find(|t| t.same(&draft)).ok_or("The new thread tab was closed. Open the conversation from the list.")?;
                *slot = tab;
                return Ok(());
            }
            Action::Right { open } => {
                self.right_open = open;
                return Ok(());
            }
            Action::Split { tab, split, room } => {
                let index = self.can_split(&tab, split, room)?;
                let side = if tab.left() {
                    &mut self.left
                } else {
                    self.right_open = true;
                    &mut self.right
                };
                let source = &mut side.panes[0];
                let moved = if source.tabs.len() == 1 {
                    if tab.left() {
                        Tab::Chooser
                    } else {
                        Tab::Page { page: Page::New }
                    }
                } else {
                    let moved = source.tabs.remove(index);
                    let active = usize::from(source.current);
                    source.current =
                        (active - usize::from(index < active)).min(source.tabs.len() - 1) as u16;
                    moved
                };
                side.panes.push(Pane {
                    tabs: vec![moved],
                    current: 0,
                });
                side.split = split;
                side.front = 1;
                return Ok(());
            }
            Action::Open { ref tab } | Action::Close { ref tab } => tab,
        };
        let left = tab.left();
        let side = if left {
            &mut self.left
        } else {
            &mut self.right
        };
        let found = side
            .panes
            .iter()
            .enumerate()
            .find_map(|(i, p)| p.tabs.iter().position(|t| t.same(tab)).map(|j| (i, j)));
        if matches!(action, Action::Close { .. }) {
            let Some((i, j)) = found else { return Ok(()) };
            if left && i == 0 && j == 0 && matches!(tab, Tab::Thread(_)) {
                return Err("The conversation stays open.".into());
            }
            let pane = &mut side.panes[i];
            pane.tabs.remove(j);
            if pane.tabs.is_empty() {
                side.panes.remove(i);
                side.front = 0;
                if !left && side.panes.is_empty() {
                    self.right_open = false
                }
            } else {
                let current = usize::from(pane.current);
                pane.current = (current - usize::from(j < current)).min(pane.tabs.len() - 1) as u16;
            }
            return Ok(());
        }
        if !left {
            self.right_open = true
        }
        if let Some((i, j)) = found {
            side.front = i as u8;
            let p = &mut side.panes[i];
            p.current = j as u16;
            if matches!(tab, Tab::Step { kept: true, .. }) {
                p.tabs[j] = tab.clone()
            }
            return Ok(());
        }
        if matches!(tab, Tab::Thread(_))
            && !side
                .panes
                .get(usize::from(side.front))
                .is_some_and(|p| p.tabs == [Tab::Chooser])
        {
            side.front = 0
        }
        if side.panes.is_empty() {
            side.panes.push(Pane {
                tabs: vec![],
                current: 0,
            })
        }
        let p = &mut side.panes[usize::from(side.front)];
        let replace = match tab {
            _ if matches!(
                p.tabs.as_slice(),
                [Tab::Chooser] | [Tab::Page { page: Page::New }]
            ) =>
            {
                Some(0)
            }
            Tab::Thread(_) if matches!(p.tabs.first(), Some(Tab::Thread(_))) => Some(0),
            Tab::Step { .. } => p
                .tabs
                .iter()
                .position(|t| matches!(t, Tab::Step { kept: false, .. })),
            _ => None,
        };
        if let Some(j) = replace {
            p.tabs[j] = tab.clone();
            p.current = j as u16
        } else if matches!(tab, Tab::Thread(_)) {
            p.tabs.insert(0, tab.clone());
            p.current = 0
        } else {
            p.current = p.tabs.len().try_into().map_err(|_| "Too many tabs.")?;
            p.tabs.push(tab.clone())
        }
        Ok(())
    }
}

impl Backend {
    pub fn pane_action(&mut self, checkout: &str, action: Action) -> Result<Panes> {
        let opening = match &action {
            Action::Open { tab } => Some(tab),
            _ => None,
        };
        let (mut panes, _) = self.checked_panes(checkout, None, opening)?;
        for _ in 0..2 {
            let before = panes.clone();
            panes.apply(action.clone())?;
            if panes == before {
                return Ok(panes);
            }
            let stale;
            (panes, stale) = self.panes(checkout, Some((before.revision, panes)))?;
            if !stale {
                return Ok(panes);
            }
        }
        Err("Tabs changed again. Try again.".into())
    }
}

#[test]
fn frame_tab_identity_and_close() {
    let mut p = Panes {
        revision: 0,
        left: PaneSide::default(),
        right: PaneSide::default(),
        right_open: false,
    };
    let thread = |id: &str| {
        Tab::Thread(ThreadKey {
            agent: "codex".into(),
            cwd: "/shop".into(),
            id: id.into(),
        })
    };
    let open = |tab| Action::Open { tab };
    p.apply(open(thread("a"))).unwrap();
    p.apply(open(Tab::Begin {
        id: "draft".into(),
        project: None,
        provider: None,
    }))
    .unwrap();
    p.apply(open(thread("b"))).unwrap();
    assert_eq!(p.left.panes[0].tabs.len(), 2);
    assert_eq!(
        p.apply(Action::Close { tab: thread("b") }).unwrap_err(),
        "The conversation stays open."
    );
    let sent = Action::Began { id: "draft".into(), thread: ThreadKey { agent: "codex".into(), cwd: "/shop".into(), id: "c".into() } };
    p.apply(sent.clone()).unwrap();
    p.apply(sent).unwrap();
    assert_eq!(p.left.panes[0].tabs, vec![thread("b"), thread("c")]);
    assert_eq!(p.left.panes[0].current, 0);
    let tab = Tab::Page { page: Page::Usage };
    p.apply(open(tab.clone())).unwrap();
    p.apply(Action::Right { open: false }).unwrap();
    p.apply(open(tab.clone())).unwrap();
    assert!(p.right_open);
    p.apply(Action::Close { tab }).unwrap();
    assert!(!p.right_open);
}

#[test]
fn splitting_preserves_drafts_and_selects_the_moved_tab() {
    let draft = |name: &str| Tab::Begin {
        id: name.into(),
        project: None,
        provider: None,
    };
    let mut p = Panes {
        revision: 0,
        left: PaneSide::default(),
        right: PaneSide::default(),
        right_open: false,
    };
    for id in ["one", "two", "three"] {
        p.apply(Action::Open { tab: draft(id) }).unwrap();
    }
    for (width, height, split, ok) in [
        (80, 30, Split::Beside, false),
        (80, 30, Split::Below, false),
        (89, 29, Split::Beside, true),
        (89, 29, Split::Below, false),
        (89, 30, Split::Below, true),
    ] {
        let room = Room::Cells { width, height };
        let mut copy = p.clone();
        let result = copy.apply(Action::Split {
            tab: draft("two"),
            room,
            split,
        });
        assert_eq!(result.is_ok(), ok);
        if !ok {
            assert_eq!(copy, p);
            continue;
        }
        assert_eq!(copy.left.panes[0].tabs, vec![draft("one"), draft("three")]);
        assert_eq!(copy.left.panes[0].current, 1);
        assert_eq!(copy.left.panes[1].tabs, vec![draft("two")]);
        assert_eq!(copy.left.front, 1);
        assert_eq!(copy.left.split, split);
        copy.validate("/shop").unwrap();
        copy.apply(Action::Close { tab: draft("two") }).unwrap();
        assert_eq!(copy.left.front, 0);
        assert_eq!(copy.left.panes.len(), 1);
        copy.validate("/shop").unwrap();
    }
}

#[test]
fn explicit_split_waits_for_a_second_thread_without_creating_one() {
    let thread = |id: &str| {
        Tab::Thread(ThreadKey {
            agent: "claude".into(),
            id: id.into(),
            cwd: "/shop".into(),
        })
    };
    let mut p = Panes {
        left: PaneSide::default(),
        right: PaneSide::default(),
        right_open: false,
        revision: 0,
    };
    assert!(p.left.panes.is_empty());
    p.apply(Action::Open { tab: thread("a") }).unwrap();
    p.apply(Action::Split {
        tab: thread("a"),
        split: Split::Beside,
        room: Room::Pixels {
            width: 1180,
            height: 760,
        },
    })
    .unwrap();
    assert_eq!(p.left.panes[1].tabs, [Tab::Chooser]);
    p.validate("/shop").unwrap();
    p.apply(Action::Open { tab: thread("b") }).unwrap();
    assert_eq!(p.left.panes[0].tabs, [thread("a")]);
    assert_eq!(p.left.panes[1].tabs, [thread("b")]);
    assert_eq!(p.left.front, 1);
    p.validate("/shop").unwrap();
}
