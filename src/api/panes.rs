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
    Begin {
        id: String,
        project: Option<String>,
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
                    if left
                        != matches!(
                            tab,
                            Tab::Thread(_)
                                | Tab::Begin { .. }
                                | Tab::Step { .. }
                                | Tab::Setup { .. }
                        )
                    {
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
                        Tab::Begin { project, .. } => *project = None,
                        Tab::File { path }
                            if path.is_empty()
                                || Path::new(path)
                                    .components()
                                    .any(|p| !matches!(p, std::path::Component::Normal(_))) =>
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

impl Backend {
    pub fn panes(&mut self, checkout: &str, save: Option<(u64, Panes)>) -> Result<(Panes, bool)> {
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
        let mut installed = None;
        let mut terminals = None;
        let mut runs = None;
        let mut exists = |tab: &Tab| -> Result<bool> {
            Ok(match tab {
                Tab::Thread(k) => heads
                    .get_or_insert_with(|| readers::list_all(&roots))
                    .iter()
                    .any(|h| h.id == k.id && h.agent == k.agent && h.cwd == cwd),
                Tab::Begin { .. } => true,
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
        p.left.retain(&mut exists)?;
        p.right.retain(&mut exists)?;
        if p.left.panes.is_empty() && dir.is_dir() {
            if let Some(h) = heads
                .get_or_insert_with(|| readers::list_all(&roots))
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
