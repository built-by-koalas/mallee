//! One producer per workspace host. Subscribers retain a position, never a queue.
use super::*;
use std::{
    collections::{BTreeSet, VecDeque},
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    Workspace,
    Workflows,
    GraphRevisions,
    Git,
    Files,
    Notifications,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "topic", content = "data", rename_all = "snake_case")]
pub enum Update {
    Workspace(Box<Workspace>),
    Workflows(Vec<App>),
    GraphRevisions(BTreeMap<String,u64>),
    Git(Option<Git>),
    Files {
        paths: BTreeSet<String>,
        rescan: bool,
        watching: bool,
    },
    Notifications(Vec<Notice>),
    News(Vec<news::News>),
    Unavailable(String),
    Recovered,
}
impl Update {
    fn topic(&self) -> Option<Topic> {
        Some(match self {
            Self::Workspace(_) => Topic::Workspace,
            Self::Workflows(_) => Topic::Workflows,
            Self::GraphRevisions(_) => Topic::GraphRevisions,
            Self::Files { .. } => Topic::Files,
            Self::Git(_) => Topic::Git,
            Self::Notifications(_) | Self::News(_) => Topic::Notifications,
            Self::Recovered | Self::Unavailable(_) => return None,
        })
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Git {
    pub branch: String,
    pub head: String,
    pub files: Vec<File>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub status: String,
    pub modified_ns: Option<u64>,
    pub bytes: Option<u64>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Notice {
    Decision {
        app: Option<String>,
        key: factory::AskKey,
        title: String,
        question: String,
    },
    TerminalPrompt {
        tab: String,
        provider: String,
        question: String,
        options: Vec<String>,
    },
    Permission {
        target: PaneTarget,
        prompt: serde_json::Value,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Position {
    pub epoch: String,
    pub seq: u64,
    pub topics: BTreeSet<Topic>,
}
#[derive(Debug)]
pub struct Batch {
    pub position: Position,
    pub reset: bool,
    pub updates: Vec<Arc<Update>>,
}
#[derive(Default)]
struct History {
    seq: u64,
    bytes: usize,
    state: BTreeMap<Option<Topic>, (String, Arc<Update>)>,
    log: VecDeque<(u64, usize, Arc<Update>)>,
}
impl History {
    fn publish(&mut self, update: Update) -> Result<()> {
        let key = update.topic();
        let bytes = serde_json::to_vec(&update).map_err(err)?;
        let hash = crate::notes::hash(&bytes);
        if key != Some(Topic::Files) && self.state.get(&key).is_some_and(|(old, _)| *old == hash) {
            return Ok(());
        }
        let value = Arc::new(update);
        // Paths invalidate cached entries. A fresh snapshot must invalidate the entire listing.
        let snapshot = match value.as_ref() {
            Update::Files { watching, .. } => Arc::new(Update::Files {
                paths: BTreeSet::new(),
                rescan: true,
                watching: *watching,
            }),
            _ => value.clone(),
        };
        // A notification is an edge. A reset only contains the outstanding prompts.
        if !matches!(&*value, Update::News(_)) {
            self.state.insert(key, (hash, snapshot));
        }
        self.seq += 1;
        self.bytes += bytes.len();
        self.log.push_back((self.seq, bytes.len(), value));
        while self.log.len() > 256 || self.bytes > 8 * 1024 * 1024 {
            self.bytes -= self.log.pop_front().unwrap().1;
        }
        Ok(())
    }
    fn next(
        &self,
        epoch: &str,
        topics: &BTreeSet<Topic>,
        after: Option<&Position>,
    ) -> Option<Batch> {
        if self.seq == 0 {
            return None;
        }
        let accept = |u: &Update| {
            u.topic()
                .is_none_or(|t| topics.is_empty() || topics.contains(&t) || (t==Topic::GraphRevisions && topics.contains(&Topic::Workflows)))
        };
        let mut batch = Batch {
            position: Position {
                epoch: epoch.into(),
                seq: self.seq,
                topics: topics.clone(),
            },
            reset: true,
            updates: vec![],
        };
        if let Some(p) = after.filter(|p| {
            p.epoch == epoch
                && &p.topics == topics
                && p.seq <= self.seq
                && self.seq - p.seq <= self.log.len() as u64
        }) {
            let (seq, _, u) = self.log.iter().find(|(s, _, u)| *s > p.seq && accept(u))?;
            batch.position.seq = *seq;
            batch.reset = false;
            batch.updates.push(u.clone());
        } else {
            batch.updates.extend(
                self.state
                    .values()
                    .filter(|(_, u)| accept(u))
                    .map(|(_, u)| u.clone()),
            );
        }
        Some(batch)
    }
}
struct Shared {
    epoch: String,
    history: Mutex<History>,
    ready: Condvar,
}
#[derive(Clone)]
pub struct Feed(Arc<Shared>);
impl Feed {
    pub fn open(root: &std::path::Path) -> Result<Self> {
        Self::with_backend(Backend::open(root)?)
    }
    pub fn everywhere() -> Result<Self> {
        Self::with_backend(Backend::everywhere()?)
    }
    fn with_backend(mut backend: Backend) -> Result<Self> {
        backend.background = Some(side::Background::default());
        let feed = Self(Arc::new(Shared {
            epoch: crate::local_http::key()?,
            history: Mutex::default(),
            ready: Condvar::new(),
        }));
        let weak = Arc::downgrade(&feed.0);
        std::thread::Builder::new()
            .name("workspace-stream".into())
            .spawn(move || {
                let pending = Arc::new(Mutex::new(Some(BTreeSet::new())));
                let watcher = watch(&backend.root, pending.clone());
                let mut initial = true;
                let mut failed = false;
                let mut last_workspace: Option<std::time::Instant> = None;
                while let Some(shared) = weak.upgrade() {
                    let sample = sample(&mut backend);
                    let mut history = shared.history.lock().unwrap();
                    let before = history.seq;
                    let files = pending.lock().unwrap().replace(BTreeSet::new());
                    if initial || files.as_ref().is_none_or(|p| !p.is_empty()) {
                        let _ = history.publish(Update::Files {
                            watching: watcher.is_some(),
                            rescan: initial || files.is_none(),
                            paths: files.unwrap_or_default(),
                        });
                        initial = false;
                    }
                    match sample {
                        Ok(mut updates) => {
                            if failed {
                                updates.push(Update::Recovered);
                            }
                            for update in updates {
                                if matches!(update, Update::Workspace(_)) {
                                    if !failed && last_workspace.is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
                                        continue;
                                    }
                                    last_workspace = Some(std::time::Instant::now());
                                }
                                if let Err(e) = history.publish(update) {
                                    let _ = history.publish(Update::Unavailable(e));
                                    break;
                                }
                            }
                            failed = false;
                        }
                        Err(e) => {
                            failed = true;
                            let _ = history.publish(Update::Unavailable(e));
                        }
                    }
                    if before != history.seq {
                        shared.ready.notify_all()
                    }
                    drop(history);
                    drop(shared);
                    std::thread::sleep(Duration::from_millis(250));
                }
            })
            .map_err(err)?;
        Ok(feed)
    }
    pub fn subscribe(&self, topics: BTreeSet<Topic>, after: Option<Position>) -> Subscription {
        Subscription {
            joined: self.0.history.lock().unwrap().seq,
            client: news::Client::default(),
            feed: self.clone(),
            topics,
            after,
        }
    }
}
pub struct Subscription {
    joined: u64,
    pub(super) client: news::Client,
    feed: Feed,
    topics: BTreeSet<Topic>,
    after: Option<Position>,
}
impl Subscription {
    pub fn looks(&self,thread:Option<String>)->Result<()> {
        if !side::enabled(){return Err("Turn on New layout first.".into())}
        self.client.looks(thread)
    }
    pub fn recv(&mut self, timeout: Duration) -> Option<Batch> {
        let shared = &self.feed.0;
        let mut history = shared.history.lock().unwrap();
        let start = std::time::Instant::now();
        loop {
            if let Some(mut batch) = history.next(&shared.epoch, &self.topics, self.after.as_ref()) {
                self.after = Some(batch.position.clone());
                drop(history);
                if let [update] = &mut batch.updates[..]
                    && let Update::News(events) = update.as_ref()
                {
                    let delivered = if batch.position.seq <= self.joined { Ok(vec![]) }
                        else { self.client.deliver(events.clone()) };
                    match delivered {
                        Ok(rows) if rows.is_empty() => {
                            history = shared.history.lock().unwrap();
                            continue;
                        }
                        Ok(rows) => *update=Arc::new(Update::News(rows)),
                        Err(e) => *update=Arc::new(Update::Unavailable(e)),
                    }
                }
                return Some(batch);
            }
            let left = timeout.checked_sub(start.elapsed())?;
            history = shared.ready.wait_timeout(history, left).unwrap().0;
        }
    }
}

// Coalesce file invalidations. A burst or OS overflow requires a fresh listing.
fn watch(
    root: &std::path::Path,
    pending: Arc<Mutex<Option<BTreeSet<String>>>>,
) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    let base = root.to_owned();
    let mut watcher = notify::RecommendedWatcher::new(
        move |result: notify::Result<notify::Event>| {
            let mut guard = pending.lock().unwrap();
            let Some(paths) = guard.as_mut() else { return };
            let Ok(event) = result else {
                *guard = None;
                return;
            };
            if event.need_rescan() {
                *guard = None;
                return;
            }
            if event.kind.is_access() {
                return;
            }
            for path in event.paths {
                let Ok(relative) = path.strip_prefix(&base) else {
                    continue;
                };
                if relative.starts_with(".git") {
                    continue;
                }
                if paths.len() >= 256 || relative.as_os_str().is_empty() {
                    *guard = None;
                    return;
                }
                paths.insert(relative.to_string_lossy().into_owned());
            }
        },
        notify::Config::default().with_follow_symlinks(false),
    )
    .ok()?;
    watcher.watch(root, notify::RecursiveMode::Recursive).ok()?;
    Some(watcher)
}

fn sample(backend: &mut Backend) -> Result<Vec<Update>> {
    let panes = recipients(backend.root.to_str().ok_or("Invalid workspace path")?);
    let targets = panes.iter().map(|(t, _)| t.clone()).collect();
    let Changes {
        workspace, apps, ..
    } = backend.snapshot(Cursor::default(), targets)?;
    let workspace = workspace.ok_or("Missing initial workspace")?;
    let mut revisions=BTreeMap::new();
    let mut notices = Vec::new();
    let mut check = |app: Option<&str>, run: &factory::Run| {
        revisions.insert(run.id.clone(),run.revision);
        if let Some(a) = &run.ask {
            notices.push(Notice::Decision {
                app: app.map(str::to_owned),
                key: a.key.clone(),
                title: a.title.clone(),
                question: a.question.clone(),
            });
        }
    };
    for run in &workspace.runs {
        check(None, run)
    }
    for app in &apps {
        for record in &app.state.records {
            for job in &record.runs {
                check(Some(&app.manifest.id), &job.run)
            }
        }
    }
    for tab in &workspace.terminals {
        if let Some(provider) = &tab.provider
            && let Ok(screen) = terminal::screen(&backend.root, &tab.id)
            && let Some(a) = crate::asks::on_screen(provider, &screen)
        {
            notices.push(Notice::TerminalPrompt {
                tab: tab.id.clone(),
                provider: provider.clone(),
                question: a.text,
                options: a.options,
            });
        }
    }
    for (target, pane) in panes {
        if let Some(q) = crate::sub::observe(&pane).1 {
            notices.push(Notice::Permission {
                target,
                prompt: workspace::prompt(&pane, &q),
            });
        }
    }
    let mut updates=vec![
        Update::Workspace(Box::new(workspace)),
        Update::Workflows(apps),
        Update::Notifications(notices),
        Update::Git(git(&backend.root)?),
    ];
    if side::enabled() {
        updates.push(Update::GraphRevisions(revisions));
        if let Some(bg)=&mut backend.background && !bg.news.is_empty() {
            updates.push(Update::News(std::mem::take(&mut bg.news)));
        }
    }
    Ok(updates)
}

fn git(root: &std::path::Path) -> Result<Option<Git>> {
    if crate::notes::repo_dir_in(root).is_none() {
        return Ok(None);
    }
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args([
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--no-renames",
            "--untracked-files=all",
        ])
        .output()
        .map_err(err)?;
    if !out.status.success() {
        return Err("Unable to read Git status".into());
    }
    let mut git = Git {
        branch: String::new(),
        head: String::new(),
        files: vec![],
    };
    for raw in out.stdout.split(|b| *b == 0) {
        let line = String::from_utf8_lossy(raw);
        if let Some(v) = line.strip_prefix("# branch.oid ") {
            git.head = v.into();
            continue;
        }
        if let Some(v) = line.strip_prefix("# branch.head ") {
            git.branch = v.into();
            continue;
        }
        let n = match raw.first() {
            Some(b'1') => 9,
            Some(b'u') => 11,
            Some(b'?') => 2,
            _ => continue,
        };
        let path = line.splitn(n, ' ').last().unwrap();
        let status = if n == 2 { "?" } else { &line[2..4] };
        let meta = root.join(path).symlink_metadata().ok();
        git.files.push(File {
            path: path.into(),
            status: status.into(),
            bytes: meta.as_ref().map(|m| m.len()),
            modified_ns: meta
                .and_then(|m| m.modified().ok())
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as u64),
        });
    }
    Ok(Some(git))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workflow_reconnect_keeps_both_the_apps_and_the_run_versions() {
        let mut h=History::default();
        let topics=BTreeSet::from([Topic::Workflows]);
        h.publish(Update::Workflows(vec![])).unwrap();
        let first=h.next("a",&topics,None).unwrap();
        h.publish(Update::GraphRevisions(BTreeMap::from([("repair".into(),2)]))).unwrap();
        let next=h.next("a",&topics,Some(&first.position)).unwrap();
        assert!(matches!(next.updates[0].as_ref(),Update::GraphRevisions(m) if m["repair"]==2));
        assert_eq!(h.next("b",&topics,Some(&next.position)).unwrap().updates.len(),2);
    }

    #[test]
    fn lagging_readers_reset_and_filters_never_skip_the_first_snapshot() {
        let mut h = History::default();
        let all = BTreeSet::new();
        h.publish(Update::Git(None)).unwrap();
        let first = h.next("a", &all, None).unwrap();
        assert!(first.reset);
        h.publish(Update::Git(None)).unwrap();
        assert!(h.next("a", &all, Some(&first.position)).is_none());
        h.publish(Update::Workflows(vec![])).unwrap();
        let replay = h.next("a", &all, Some(&first.position)).unwrap();
        assert!(!replay.reset);
        assert_eq!(replay.position.seq, 2);
        let filtered = h
            .next("a", &BTreeSet::from([Topic::Git]), Some(&first.position))
            .unwrap();
        assert!(filtered.reset);
        assert_eq!(filtered.updates.len(), 1);
        assert!(h.next("b", &all, Some(&first.position)).unwrap().reset);
        for i in 0..260 {
            h.publish(Update::Unavailable(i.to_string())).unwrap();
        }
        let reset = h.next("a", &all, Some(&first.position)).unwrap();
        assert!(reset.reset);
        assert_eq!(reset.updates.len(), 3);
    }
}
