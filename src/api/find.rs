//! Each window owns one search. The first reply is ranked. Later replies append without moving the chosen row.
use super::{
    Backend, Reply, Result, ThreadKey,
    actions::Where,
    documents,
    panes::{Page, Tab},
    side::Kind,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Opens {
    Tab { tab: Tab },
    Action { id: String },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Row {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub koala_address: Option<String>,
    pub group: String,
    pub icon: String,
    pub name: String,
    pub note: String,
    pub key: String,
    pub blocked: Option<String>,
    pub opens: Opens,
}
impl Row {
    fn tab(group: &str, icon: &str, name: &str, tab: Tab) -> Self {
        Self {
            koala_address: None,
            group: group.into(),
            icon: icon.into(),
            name: name.into(),
            note: String::new(),
            key: String::new(),
            blocked: None,
            opens: Opens::Tab { tab },
        }
    }
}

fn score(name: &str, query: &str) -> Option<u8> {
    let name = name.to_lowercase();
    if name.starts_with(query) {
        return Some(0);
    }
    if name
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w.starts_with(query))
    {
        return Some(1);
    }
    let mut chars = name.chars();
    query
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|q| chars.any(|c| c == q))
        .then_some(2)
}

type Batch = Vec<(i64, Row)>;
#[derive(Clone, Default)]
pub(crate) struct Finder(Arc<Mutex<Option<Search>>>);
struct Search {
    id: String,
    rx: mpsc::Receiver<Batch>,
    rows: Vec<Row>,
    seen: HashSet<Opens>,
    started: Instant,
    finished: bool,
    _alive: Arc<()>,
}
impl Search {
    fn add(&mut self, batch: Batch, query: &str, limit: usize) {
        let mut rows: Vec<_> = batch
            .into_iter()
            .filter_map(|(at, row)| {
                let rank = if row.group == "In older threads" {
                    3
                } else {
                    score(&row.name, query)?
                };
                Some((rank, std::cmp::Reverse(at), row))
            })
            .collect();
        rows.sort_by_key(|(rank, time, _)| (*rank, *time));
        for (_, _, r) in rows {
            if self.rows.len() >= limit {
                break;
            }
            if self.seen.insert(r.opens.clone()) {
                self.rows.push(r);
            }
        }
    }
}

impl Backend {
    pub(super) fn find(&mut self, words: String, place: Where, limit: usize) -> Result<Reply> {
        let query = words.trim().to_lowercase();
        let limit = limit.clamp(1, 500);
        let id = super::stamp(&(&place, &query, limit))?;
        let dir = self.checkout_dir(&place.checkout)?;
        let finder = self.finder.clone();
        let mut slot = finder.0.lock().map_err(|_| "Search stopped")?;
        let fresh = slot.as_ref().is_none_or(|s| s.id != id || s.finished);
        let mut batch = vec![];
        if fresh {
            let (tx, rx) = mpsc::channel();
            let started = Instant::now();
            let alive = Arc::new(());
            let token = Arc::downgrade(&alive);
            *slot = Some(Search {
                id,
                rx,
                rows: vec![],
                seen: HashSet::new(),
                started,
                finished: false,
                _alive: alive,
            });
            let scope = place.checkout.clone();
            let history = tx.clone();
            let terms = query
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>();
            std::thread::Builder::new()
                .name("find-threads".into())
                .spawn(move || {
                    let koala = crate::config_file("agent").to_string_lossy().into_owned();
                    let mut paths = vec![scope, koala.clone()];
                    for root in crate::alone::projects(&crate::config_file("projects")) {
                        if token.upgrade().is_none() {
                            return;
                        }
                        paths.extend(
                            crate::session::project_checkouts(&root)
                                .into_iter()
                                .map(|(p, _)| p),
                        );
                    }
                    paths.sort();
                    paths.dedup();
                    let mut all = crate::readers::list_all(&paths);
                    all.sort_by_key(|c| std::cmp::Reverse(c.active));
                    let row = |c: &crate::readers::Conversation, group: &str| {
                        let tab = Tab::Thread(ThreadKey {
                            agent: c.agent.into(),
                            id: c.id.clone(),
                            cwd: c.cwd.clone(),
                        });
                        let name = if c.asked.is_empty() { &c.id } else { &c.asked };
                        let mut r = Row::tab(group, crate::icons::of(c.agent).mark, name, tab);
                        if c.cwd == koala {
                            r.key = "Koala".into();
                            r.koala_address = Some(format!("{}:{}", c.agent, c.id));
                        }
                        r
                    };
                    if history
                        .send(all.iter().map(|c| (c.active, row(c, "Thread"))).collect())
                        .is_err()
                        || terms.is_empty()
                    {
                        return;
                    }
                    let mut rest = &all[..];
                    while !rest.is_empty() && token.upgrade().is_some() {
                        let (hits, count) =
                            crate::find::look(rest, &terms, Duration::from_millis(150));
                        if count == 0 {
                            break;
                        }
                        let rows = hits
                            .into_iter()
                            .map(|(i, hit)| {
                                let mut r = row(&rest[i], "In older threads");
                                r.note = hit["text"].as_str().unwrap_or_default().into();
                                (rest[i].active, r)
                            })
                            .collect();
                        if history.send(rows).is_err() {
                            break;
                        }
                        rest = &rest[count..];
                    }
                })
                .map_err(super::err)?;
            let docs = tx.clone();
            let folder = dir.clone();
            let thread = place.thread.clone();
            std::thread::Builder::new()
                .name("find-documents".into())
                .spawn(move || {
                    if let Ok(list) = documents::list(&folder, thread.as_ref()) {
                        let rows = list
                            .into_iter()
                            .map(|d| {
                                let row = if d.kind == Kind::Design {
                                    Row::tab("Design", "⧉", &d.title, Tab::Design { name: d.name })
                                } else {
                                    Row::tab("Note", "≡", &d.title, Tab::Note { name: d.name })
                                };
                                (d.at, row)
                            })
                            .collect();
                        let _ = docs.send(rows);
                    }
                    if let Ok(runs) = crate::factory::runs(&folder) {
                        let _ = docs.send(
                            runs.into_iter()
                                .map(|r| {
                                    (
                                        r.started,
                                        Row::tab(
                                            "Run",
                                            "▦",
                                            &r.setup.workflow.title,
                                            Tab::Run { run: r.id },
                                        ),
                                    )
                                })
                                .collect(),
                        );
                    }
                })
                .map_err(super::err)?;
            if !query.is_empty() {
                let files = tx.clone();
                std::thread::Builder::new()
                    .name("find-files".into())
                    .spawn(move || {
                        let names = if crate::notes::repo_dir_in(&dir).is_some() {
                            crate::alone::checkout_files(&dir).unwrap_or_default()
                        } else {
                            crate::alone::files_under(&dir)
                        };
                        let _ = files.send(
                            names
                                .into_iter()
                                .map(|path| {
                                    (
                                        0,
                                        Row::tab(
                                            "File",
                                            "·",
                                            &path,
                                            Tab::File { path: path.clone() },
                                        ),
                                    )
                                })
                                .collect(),
                        );
                    })
                    .map_err(super::err)?;
            }
            for (name, icon, page) in [
                ("Changes", "±", Page::Changes),
                ("Tasks", "○", Page::Tasks),
                ("Docs", "≡", Page::Docs),
                ("Files", "▸", Page::Files),
                ("Apps", "▦", Page::Apps),
                ("Inbox", "⌸", Page::Inbox),
                ("Usage", "▤", Page::Usage),
                ("Jobs", "$", Page::Jobs),
                ("Machines", "⌂", Page::Machines),
                ("Designs", "⧉", Page::Designs),
                ("Notes", "≡", Page::Notes),
            ] {
                batch.push((0, Row::tab("Page", icon, name, Tab::Page { page })));
            }
            let actions = tx.clone();
            let root = self.root.clone();
            let location = place.clone();
            std::thread::Builder::new()
                .name("find-actions".into())
                .spawn(move || {
                    if let Ok(list) = Backend::open(&root).and_then(|mut b| b.actions(&location)) {
                        let mut batch = vec![];
                        for a in list {
                            batch.push((
                                -1,
                                Row {
                                    koala_address: None,
                                    group: a.group,
                                    icon: "▫".into(),
                                    name: a.name,
                                    note: String::new(),
                                    key: format!("{} {}", a.leader, a.key),
                                    blocked: a.blocked,
                                    opens: Opens::Action { id: a.id },
                                },
                            ));
                        }
                        let _ = actions.send(batch);
                    }
                })
                .map_err(super::err)?;
        }
        let s = slot.as_mut().unwrap();
        let timeout = if fresh {
            Duration::from_millis(55).saturating_sub(s.started.elapsed())
        } else {
            Duration::ZERO
        };
        let until = Instant::now() + timeout;
        loop {
            match s
                .rx
                .recv_timeout(until.saturating_duration_since(Instant::now()))
            {
                Ok(more) => batch.extend(more),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    s.finished = true;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
            }
        }
        if query.is_empty()
            && let Some(tab) = &place.tab
        {
            for (time, row) in &mut batch {
                if matches!(&row.opens,Opens::Tab{tab:t}if t==tab) {
                    *time = i64::MAX
                }
            }
        }
        s.add(batch, &query, limit);
        s.finished |= s.rows.len() >= limit;
        Ok(Reply::Found {
            rows: s.rows.clone(),
            pending: !s.finished,
        })
    }
}

#[test]
fn exact_word_then_subsequence() {
    assert_eq!(score("Search here", "sea"), Some(0));
    assert_eq!(score("src/search.rs", "sea"), Some(1));
    assert_eq!(score("Sample entry A", "sea"), Some(2));
    assert_eq!(score("Example", "sea"), None);
}
