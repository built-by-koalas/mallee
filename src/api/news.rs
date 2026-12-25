//! Only transitions make news. The focus ledger holds hashes, never conversation text.
use super::{Result, ThreadKey, err, inbox::Waiting, panes::Tab, side::State, stamp};
use crate::{files, home};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Notices {
    pub asks: bool,
    pub failed: bool,
    pub done: bool,
    pub out: bool,
}
impl Default for Notices {
    fn default() -> Self {
        Self {
            asks: true,
            failed: true,
            done: true,
            out: false,
        }
    }
}
impl Notices {
    pub fn read() -> Result<Self> {
        let text = files::read(&crate::config_file("tui.toml"))?;
        Self::from_layout(&text.parse::<toml::Table>().map_err(err)?)
    }
    pub(crate) fn from_layout(layout: &toml::Table) -> Result<Self> {
        match layout.get("notices").cloned() {
            Some(value) => value.try_into().map_err(err),
            None => Ok(Self::default()),
        }
    }
    fn allows(self, w: What) -> bool {
        match w {
            What::Asks => self.asks,
            What::Failed => self.failed,
            What::Done => self.done,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Asks,
    Failed,
    Done,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct News {
    pub id: String,
    pub what: What,
    pub who: String,
    pub title: String,
    pub project: String,
    pub opens: Tab,
    pub at: i64,
    #[serde(skip)]
    pub(super) origin: Option<String>,
}

fn transition(before: Option<State>, after: State, muted: bool, helper: bool) -> Option<What> {
    if muted {
        return None;
    }
    if after == State::Asks {
        return (before != Some(State::Asks)).then_some(What::Asks);
    }
    if helper || !matches!(before, Some(State::Working | State::Asks)) {
        return None;
    }
    match after {
        State::Failed => Some(What::Failed),
        State::Done => Some(What::Done),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct Snapshot {
    threads: HashMap<ThreadKey, Signal>,
    decisions: HashMap<String, News>,
}
struct Signal {
    state: State,
    muted: bool,
    helper: bool,
    machine: String,
    was: Option<String>,
    who: String,
    title: String,
    project: String,
    active: i64,
    prompt: Option<String>,
}
impl Snapshot {
    pub fn local(&mut self, entry: &home::Thread, key: ThreadKey, state: State) {
        let row = &entry.row;
        self.threads.insert(
            key,
            Signal {
                state,
                muted: row.muted,
                helper: row.parent.is_some(),
                machine: "local".into(),
                was: row.was.clone(),
                who: if row.koala {
                    "koala".into()
                } else {
                    row.agent.clone()
                },
                title: if row.koala {
                    String::new()
                } else {
                    row.title.clone()
                },
                project: row.project.clone(),
                active: row.active,
                prompt: None,
            },
        );
    }
    pub fn remote(
        &mut self,
        key: ThreadKey,
        state: State,
        title: &str,
        project: &str,
        machine: &str,
    ) {
        self.threads.insert(
            key.clone(),
            Signal {
                state,
                muted: false,
                helper: false,
                machine: machine.into(),
                was: None,
                who: key.agent,
                title: title.into(),
                project: project.into(),
                active: 0,
                prompt: None,
            },
        );
    }
    pub fn questions(&mut self, waiting: &[Waiting]) {
        for item in waiting {
            let signal = item
                .thread
                .as_ref()
                .and_then(|key| self.threads.get_mut(key));
            let (Some(run), Some(step)) = (&item.run, &item.step) else {
                if let Some(row) = signal {
                    row.prompt = Some(item.id.clone())
                }
                continue;
            };
            if signal.is_some_and(|row| row.muted) {
                continue;
            }
            self.decisions.insert(
                item.id.clone(),
                News {
                    id: item.id.clone(),
                    what: What::Asks,
                    who: item.from.clone(),
                    title: item.title.clone(),
                    project: item.checkout.clone(),
                    opens: Tab::Step {
                        run: run.clone(),
                        step: step.clone(),
                        kept: false,
                    },
                    at: item.asked_at,
                    origin: item.thread.as_ref().map(|k| k.id.clone()),
                },
            );
        }
    }
}
#[derive(Default)]
pub(super) struct Tracker(Option<Snapshot>);
impl Tracker {
    pub fn changes(&mut self, now: Snapshot) -> Result<Vec<News>> {
        let Some(old) = self.0.replace(now) else {
            return Ok(vec![]);
        };
        let now = self.0.as_ref().unwrap();
        let machines: HashSet<_> = old.threads.values().map(|s| s.machine.as_str()).collect();
        let mut events = vec![];
        for (key, row) in &now.threads {
            if row.machine != "local" && !machines.contains(row.machine.as_str()) {
                continue;
            }
            let previous = old.threads.get(key).or_else(|| {
                old.threads.get(&ThreadKey {
                    id: row.was.clone()?,
                    ..key.clone()
                })
            });
            let Some(what) =
                transition(previous.map(|r| r.state), row.state, row.muted, row.helper)
            else {
                continue;
            };
            let id = match &row.prompt {
                Some(id) if what == What::Asks => id.clone(),
                _ => stamp(&(key, what, row.active))?,
            };
            events.push(News {
                id,
                what,
                who: row.who.clone(),
                title: row.title.clone(),
                project: row.project.clone(),
                opens: Tab::Thread(key.clone()),
                origin: None,
                at: crate::session::now(),
            });
        }
        events.extend(
            now.decisions
                .values()
                .filter(|n| !old.decisions.contains_key(&n.id))
                .cloned(),
        );
        events.sort_by_key(|n| n.at);
        Ok(events)
    }
}

// A locked marker disappears on close. After a crash its lock is released by the OS.
#[derive(Default, Serialize, Deserialize)]
struct Ledger {
    windows: Vec<(String, Option<String>)>,
    seen: VecDeque<String>,
}
impl Ledger {
    fn change(dir: &Path, update: impl FnOnce(&mut Self)) -> Result<()> {
        let file = dir.join("focus");
        let _turn = files::turn(&file)?;
        let text = files::read(&file)?;
        let mut state: Self = if text.is_empty() {
            Self::default()
        } else {
            serde_json::from_str(&text).map_err(err)?
        };
        state.windows.retain(|(name, _)| {
            if !name.starts_with("window-") || name.contains('/') {
                return false;
            }
            let path = dir.join(name);
            let Ok(marker) = std::fs::File::open(&path) else {
                return false;
            };
            if marker.try_lock().is_ok() {
                let _ = std::fs::remove_file(path);
                return false;
            }
            true
        });
        update(&mut state);
        let next = serde_json::to_string(&state).map_err(err)?;
        if next != text {
            files::write(&file, &next)?
        }
        Ok(())
    }
}
#[derive(Default)]
struct Window {
    marker: Option<tempfile::NamedTempFile>,
    tracker: Tracker,
}
#[derive(Clone, Default)]
pub(crate) struct Client(Arc<Mutex<Window>>);
impl Client {
    fn focus(&self, dir: &Path, thread: Option<String>) -> Result<()> {
        let mut window = self.0.lock().unwrap();
        if window.marker.is_none() {
            let file = tempfile::Builder::new()
                .prefix("window-")
                .tempfile_in(dir)
                .map_err(err)?;
            file.as_file().lock().map_err(err)?;
            window.marker = Some(file);
        }
        let name = window
            .marker
            .as_ref()
            .unwrap()
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let target = thread.as_ref().map(stamp).transpose()?;
        Ledger::change(dir, |state| {
            let place = state.windows.iter().position(|(id, _)| id == &name);
            if let Some(i) = place {
                state.windows.remove(i);
            }
            // Blurring the previous window can arrive after focus on the next one.
            let index = if thread.is_some() {
                state.windows.len()
            } else {
                place.unwrap_or(0)
            };
            state.windows.insert(index, (name, target));
        })
    }
    pub(super) fn looks(&self, thread: Option<String>) -> Result<()> {
        self.focus(&crate::local_http::private("notices").map_err(err)?, thread)
    }
    pub(super) fn poll(&self, snapshot: Snapshot) -> Result<Vec<News>> {
        let events = self.0.lock().unwrap().tracker.changes(snapshot)?;
        self.deliver(events)
    }
    pub(super) fn deliver(&self, events: Vec<News>) -> Result<Vec<News>> {
        if events.is_empty() {
            return Ok(vec![]);
        }
        self.route(events, Notices::read()?)
    }
    fn route(&self, events: Vec<News>, settings: Notices) -> Result<Vec<News>> {
        let window = self.0.lock().unwrap();
        let Some(marker) = &window.marker else {
            return Ok(vec![]);
        };
        let dir = marker.path().parent().unwrap();
        let mut accepted = vec![];
        let mut candidates = vec![];
        for n in events {
            let target = match &n.opens {
                Tab::Thread(key) => &key.id,
                Tab::Step { run, .. } => run,
                _ => continue,
            };
            candidates.push((
                stamp(&n.id)?,
                stamp(target)?,
                n.origin.as_ref().map(stamp).transpose()?,
                n,
            ));
        }
        Ledger::change(dir, |state| {
            if !state
                .windows
                .last()
                .is_some_and(|(id, _)| dir.join(id) == marker.path())
            {
                return;
            }
            for (id, target, origin, n) in candidates {
                if state.seen.contains(&id) {
                    continue;
                }
                state.seen.push_back(id);
                if state.seen.len() > 512 {
                    state.seen.pop_front();
                }
                if settings.allows(n.what)
                    && !state.windows.iter().any(|(_, showing)| {
                        showing
                            .as_ref()
                            .is_some_and(|s| s == &target || Some(s) == origin.as_ref())
                    })
                {
                    accepted.push(n)
                }
            }
        })?;
        Ok(accepted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_transitions_and_helpers() {
        use State::*;
        let all = [Asks, Working, Failed, Stopped, Done, Idle];
        for from in all.into_iter().map(Some).chain([None]) {
            for to in all {
                for muted in [false, true] {
                    for helper in [false, true] {
                        let want = match (muted, from, to, helper) {
                            (true, _, _, _) | (_, Some(Asks), Asks, _) => None,
                            (_, _, Asks, _) => Some(What::Asks),
                            (_, Some(Working | Asks), Failed, false) => Some(What::Failed),
                            (_, Some(Working | Asks), Done, false) => Some(What::Done),
                            _ => None,
                        };
                        assert_eq!(
                            transition(from, to, muted, helper),
                            want,
                            "{from:?} to {to:?}, muted={muted} helper={helper}"
                        );
                    }
                }
            }
        }
    }
    fn sample(state: State) -> Snapshot {
        let mut entry = home::Thread::default();
        entry.row.koala = true;
        entry.row.title = "private instruction".into();
        let mut s = Snapshot::default();
        s.local(
            &entry,
            ThreadKey {
                id: "koala-id".into(),
                agent: "pi".into(),
                cwd: "/shop".into(),
            },
            state,
        );
        s
    }
    #[test]
    fn first_sample_is_quiet_and_only_the_last_window_receives_news() {
        let dir = tempfile::tempdir().unwrap();
        let a = Client::default();
        let b = Client::default();
        let mut tracker = Tracker::default();
        assert!(tracker.changes(sample(State::Working)).unwrap().is_empty());
        let events = tracker.changes(sample(State::Asks)).unwrap();
        assert_eq!(events[0].who, "koala");
        assert_eq!(events[0].title, "");
        assert!(tracker.changes(sample(State::Asks)).unwrap().is_empty());
        a.focus(dir.path(), Some("koala-id".into())).unwrap();
        b.focus(dir.path(), Some("other".into())).unwrap();
        let send =
            |c: &Client, events: &[News]| c.route(events.to_vec(), Notices::default()).unwrap();
        assert!(send(&b, &events).is_empty());
        a.focus(dir.path(), None).unwrap();
        assert!(send(&b, &events).is_empty());
        let done = tracker.changes(sample(State::Done)).unwrap();
        assert!(send(&a, &done).is_empty());
        assert_eq!(send(&b, &done).len(), 1);
        assert!(send(&b, &done).is_empty());
        drop(b);
        let failed = tracker
            .changes(sample(State::Working))
            .and_then(|_| tracker.changes(sample(State::Failed)))
            .unwrap();
        assert_eq!(send(&a, &failed).len(), 1);
        assert!(
            !files::read(&dir.path().join("focus"))
                .unwrap()
                .contains("koala-id")
        );
    }
}
