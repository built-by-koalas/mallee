//! Per-project remote snapshots shared by the feed and short-lived browser calls.
//! A slow SSH process never owns the cache lock, and a remapped target never inherits old rows.
use super::ThreadKey;
use crate::{places, remote::machine as hosts};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Serialize, Deserialize)]
pub struct Machine {
    pub name: String,
    pub answers: bool,
    pub since: Option<u64>,
    pub projects: Vec<String>,
    pub threads: Vec<ThreadKey>,
}

#[derive(Clone, Ord, PartialOrd, Eq, PartialEq)]
struct Route {
    root: String,
    name: String,
    ssh: String,
    dir: String,
}
struct Probe {
    start: Instant,
    pending: bool,
    seen: places::Machine,
    since: Option<u64>,
}
static PROBES: LazyLock<Mutex<BTreeMap<Route, Probe>>> = LazyLock::new(Default::default);

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

type Guard = std::sync::Arc<std::sync::OnceLock<Result<String, String>>>;
fn observe(key: Route, started: Instant, guard: Guard) {
    let request = guard
        .get_or_init(|| hosts::project_guard(&key.root))
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|guard| {
            hosts::repo_command(
                &key.name,
                &key.dir,
                &format!("{guard}; mallee worktrees --json --inbox ."),
            )
        });
    let mut m = match request {
        Ok((host, command)) if host.ssh == key.ssh => {
            let result = mallee_machines::machines::run(
                &host.at(),
                &["sh", "-c", &command],
                Some(Duration::from_secs(5)),
            );
            crate::alone::machine(&key.name, &key.ssh, result)
        }
        _ => places::Machine {
            name: key.name.clone(),
            ..Default::default()
        },
    };
    let mut cache = PROBES.lock().unwrap();
    let Some(probe) = cache.get_mut(&key).filter(|p| p.start == started) else {
        return;
    };
    probe.pending = false;
    if m.answers == Some(true) {
        m.last_seen = Some(now());
        probe.since = None;
    } else {
        probe.since.get_or_insert_with(now);
        m.worktrees = std::mem::take(&mut probe.seen.worktrees);
        m.last_seen = probe.seen.last_seen;
        for tree in &mut m.worktrees {
            tree.unreachable = true;
        }
    }
    probe.seen = m;
}

pub(super) fn read(
    root: &str,
    known: &[mallee_machines::machines::Machine],
    summary: &mut BTreeMap<String, Machine>,
) -> Vec<places::Machine> {
    let routes: Vec<_> = known
        .iter()
        .filter(|m| m.name != "local")
        .filter_map(|m| {
            Some(Route {
                root: root.into(),
                name: m.name.clone(),
                ssh: m.ssh.clone(),
                dir: hosts::folder(root, &m.name).ok()?,
            })
        })
        .collect();
    let mut cache = PROBES.lock().unwrap();
    cache.retain(|key, p| {
        if key.root == root {
            routes.contains(key)
        } else {
            p.start.elapsed() < Duration::from_secs(300)
        }
    });
    let mut rows = vec![];
    let guard = Guard::default();
    for key in routes {
        let start = Instant::now();
        let probe = cache.entry(key.clone()).or_insert_with(|| Probe {
            start,
            pending: false,
            seen: places::Machine {
                name: key.name.clone(),
                ..Default::default()
            },
            since: None,
        });
        if !probe.pending
            && (probe.start == start || probe.start.elapsed() >= Duration::from_secs(9))
        {
            probe.start = start;
            probe.pending = true;
            let route = key.clone();
            let guard = guard.clone();
            if std::thread::Builder::new()
                .name("machine-snapshot".into())
                .spawn(move || observe(route, start, guard))
                .is_err()
            {
                probe.pending = false;
            }
        }
        let m = &probe.seen;
        let host = summary.entry(key.name.clone()).or_insert_with(|| Machine {
            name: key.name,
            answers: false,
            since: None,
            projects: vec![],
            threads: vec![],
        });
        host.answers |= m.answers == Some(true);
        host.since = if host.answers {
            None
        } else {
            host.since.or(probe.since)
        };
        if let Some(main) = m.worktrees.iter().find(|w| w.main) {
            host.projects.push(main.path.clone());
        }
        for tree in &m.worktrees {
            for w in &tree.windows {
                let id = w.inbox.clone().unwrap_or_default().detail(w.working).thread;
                host.threads.push(ThreadKey {
                    agent: w.agent.clone(),
                    cwd: format!("@{}/{}", m.name, tree.path),
                    id: if id.is_empty() { w.pane.clone() } else { id },
                });
            }
        }
        rows.push(m.clone());
    }
    rows
}
