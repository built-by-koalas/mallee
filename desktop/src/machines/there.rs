//! Agents other machines' own mallees run in this window's projects, as those say them (`mallee connect` there,
//! kept open): who asks is in the Inbox, on the machine's row and in the worktree filter, and is answered there.
//! Their threads are not read here; what is missing for that is in the note plan/remote-threads.
use crate::{Shell, catalog::State};
use gpui::Context;
use mallee::{
    alone,
    asks::own_key,
    places::Machine,
    remote::machine::{self, Offline},
    sub::Question,
    types::Asks,
    worktrees::{Agent, Key},
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::Path,
    sync::mpsc::{Sender, channel},
    time::Duration,
};

/// How often the window looks whether a machine went away or came back.
pub(super) const LOOK: Duration = Duration::from_secs(2);

/// What follows the machines, and what they last said of each project by its root.
#[derive(Default)]
pub(crate) struct There {
    pub(super) projects: HashMap<String, Followed>,
    pub(super) follows: Option<Sender<Vec<String>>>,
    /// The machines ssh cannot reach, by name: what the Inbox, Machines and the worktree filter all go by, as each
    /// thread on one does (`Pane::watch_machine`).
    pub offline: HashMap<String, Offline>,
    look: Option<gpui::Task<()>>,
}

#[derive(Default)]
pub(super) struct Followed {
    pub(super) machines: Vec<Machine>,
    /// When each agent that asks was first heard to.
    since: HashMap<String, i64>,
}

/// An agent in a worktree on another machine.
#[derive(Clone, Debug)]
pub(crate) struct Away {
    /// Its own among all machines' and projects'.
    pub id: String,
    pub root: String,
    pub at: Key,
    pub tree: String,
    pub agent: String,
    pane: String,
    pub state: State,
    pub question: Option<Question>,
    pub since: i64,
}

impl Away {
    fn target(&self) -> String {
        format!("{}@{}", self.tree, self.at.machine)
    }

    /// What opens it in a terminal here, for a question this window cannot answer.
    pub fn command(&self) -> String {
        let words = |w: &[&str]| w.iter().map(|w| mallee::remote::quote(w)).collect::<Vec<_>>().join(" ");
        format!("cd {} && mallee go {}", words(&[&self.root]), words(&[&self.target(), "--pane", &self.pane]))
    }

    /// Answers with an option by its number, if the question is still the one shown: its machine looks again.
    pub fn answer(&self, n: u64) -> Result<(), String> {
        let prompt = self.question.as_ref().and_then(|q| q.asks.prompt.as_deref()).ok_or("Answer this one in a terminal.")?;
        alone::ask(&self.target(), &self.root, "inbox-answer", &[&self.pane, prompt, &n.to_string()]).map(|_| ())
    }
}

/// A machine whose agents cannot be read just now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Unread {
    pub machine: String,
    /// It has not answered for the first time yet.
    first: bool,
    /// When it last said its agents or answered at all, in seconds since 1970.
    seen: Option<u64>,
    /// How many waited then.
    waited: usize,
    /// Why, when it is not that it cannot be reached.
    why: String,
    offline: Option<Offline>,
}

impl Unread {
    pub fn words(&self) -> String {
        let name = &self.machine;
        if let Some(offline) = &self.offline {
            let waited = match self.waited {
                0 => String::new(),
                n => format!("; {n} waited on you then"),
            };
            return format!("{offline} Agents that wait there are not shown{waited}.");
        }
        if self.first {
            return format!("Asking {name} who waits there…");
        }
        let since = match self.seen.and_then(|s| crate::thread::elapsed(Some(s as i64))) {
            Some(ago) => format!(" Last read {ago} ago"),
            None if self.seen.is_some() => " Last read just now".into(),
            None => " It has not been read yet".into(),
        };
        let waited = match self.waited {
            0 => String::new(),
            1 => ", when 1 agent waited on you".into(),
            n => format!(", when {n} agents waited on you"),
        };
        let why = if self.why.is_empty() { String::new() } else { format!(" ({})", self.why) };
        format!("{name} can't be read now{why}, so agents that wait there are not shown.{since}{waited}.")
    }
}

/// The agents in a project's worktrees on these machines.
fn agents(root: &str, machines: &[Machine]) -> Vec<Away> {
    let mut out = vec![];
    for m in machines.iter().filter(|m| !m.name.is_empty()) {
        for w in m.worktrees.iter().filter(|w| !w.path.contains("/.claude/worktrees/")) {
            for win in w.windows.iter().filter(|win| !win.agent.is_empty()) {
                let d = win.inbox.clone().unwrap_or_default().detail(win.working);
                let sign_in = || Asks { text: format!("{} asks you to sign in", win.agent), ..Default::default() };
                let asks = d.asks.map(|a| Asks { prompt: d.prompt, ..a }).or_else(|| d.sign_in.then(sign_in));
                let custom = asks.as_ref().is_some_and(|a| own_key(a, &win.agent).is_some());
                let question = asks.map(|asks| Question { asks, request: None, custom });
                out.push(Away {
                    id: format!("{}:{}:{}:{}", m.name, w.path, win.pane, win.index),
                    root: root.into(),
                    at: Key { machine: m.name.clone(), path: w.path.clone() },
                    tree: w.name.clone(),
                    agent: win.agent.clone(),
                    pane: win.pane.clone(),
                    state: match question {
                        Some(_) => State::Waiting,
                        None if win.failed => State::Failed,
                        None if win.working => State::Working,
                        None => State::Idle,
                    },
                    question,
                    since: 0,
                });
            }
        }
    }
    out
}

/// Those agents for the worktree filter, by what each machine says now, else by what the picker last read. None of a
/// machine that is asked again or whose mallee can't say them: what waited there then may be answered since. An
/// offline one keeps what was last read, as its row says that it is offline.
pub(crate) fn placed(there: &There, root: &str, read: &[Machine]) -> Vec<Agent> {
    let now = there.projects.get(root).map(|f| f.machines.as_slice()).unwrap_or_default();
    let known = read.iter().filter_map(|m| match now.iter().find(|n| n.name == m.name) {
        Some(n) if n.answers == Some(true) => Some(n),
        Some(n) if n.answers.is_none() && !there.offline.contains_key(&n.name) => None,
        _ => Some(m),
    });
    let known: Vec<Machine> = known.cloned().collect();
    let agent = |a: Away| Agent { id: a.id, parent: None, agent: a.agent, at: Some(a.at), state: a.state, live: true, ..Default::default() };
    agents(root, &known).into_iter().map(agent).collect()
}

impl There {
    /// The agents on machines that answer: one that does not may have been answered since.
    pub fn agents(&self) -> Vec<Away> {
        let of = |(root, f): (&String, &Followed)| {
            let up = f.machines.iter().filter(|m| m.answers == Some(true) && !self.offline.contains_key(&m.name));
            let up: Vec<_> = up.cloned().collect();
            agents(root, &up).into_iter().map(|a| Away { since: f.since.get(&a.id).copied().unwrap_or_default(), ..a }).collect::<Vec<_>>()
        };
        // Two projects here can be one folder there: its agents are the first one's, and the same one's each time.
        let mut projects: Vec<_> = self.projects.iter().collect();
        projects.sort_by_key(|(root, _)| *root);
        let mut once = HashSet::new();
        projects.into_iter().flat_map(of).filter(|a| once.insert(a.id.clone())).collect()
    }

    /// Each machine that cannot be read now, once, however many projects it has.
    pub fn unread(&self) -> Vec<Unread> {
        let (mut out, mut once): (Vec<Unread>, HashSet<String>) = Default::default();
        for (root, f) in &self.projects {
            for m in &f.machines {
                // One without mallee or without the project has no agents to miss.
                let refused = m.worktrees.is_empty() && m.detail.starts_with("its mallee");
                let offline = self.offline.get(&m.name);
                if m.answers == Some(true) && !refused && offline.is_none() {
                    continue;
                }
                let waiting = agents(root, std::slice::from_ref(m)).into_iter().filter(|a| a.state == State::Waiting);
                let waited = waiting.filter(|a| once.insert(a.id.clone())).count();
                let i = out.iter().position(|u| u.machine == m.name).unwrap_or_else(|| {
                    out.push(Unread { machine: m.name.clone(), first: true, seen: None, waited: 0, why: String::new(), offline: offline.cloned() });
                    out.len() - 1
                });
                let u = &mut out[i];
                u.first &= m.answers.is_none() && m.detail.is_empty();
                u.seen = u.seen.max(m.last_seen);
                u.waited += waited;
                if refused || m.answers.is_none() {
                    u.why.clone_from(&m.detail);
                }
            }
        }
        out.sort_by(|a, b| a.machine.cmp(&b.machine));
        out
    }

    /// Machines whose connection ended are tried again at once, and those added since are followed.
    pub fn again(&self) {
        if let Some(follows) = &self.follows {
            let _ = follows.send(self.projects.keys().cloned().collect::<BTreeSet<_>>().into_iter().collect());
        }
    }

    /// Whether a machine the picker read answers, by what is known of it now.
    pub fn answers(&self, root: &str, read: &Machine) -> Option<bool> {
        if self.offline.contains_key(&read.name) {
            return Some(false);
        }
        let now = self.projects.get(root).and_then(|f| f.machines.iter().find(|m| m.name == read.name));
        now.and_then(|m| m.answers).or(read.answers)
    }

    pub fn forget(&mut self, machine: &str) {
        self.offline.remove(machine);
        for f in self.projects.values_mut() {
            f.machines.retain(|m| m.name != machine);
        }
    }

    /// Whether the machine began or stopped answering, or has other worktrees or branches of the project than before.
    pub(super) fn hear(&mut self, root: &str, machine: Machine) -> bool {
        let Some(f) = self.projects.get_mut(root) else { return false };
        let key = |m: &Machine| (m.answers, m.worktrees.iter().map(|w| (w.path.clone(), w.branch.clone())).collect::<Vec<_>>());
        // That it is being asked is no news: what it then says is.
        let (new, asked) = (key(&machine), machine.answers.is_none() && machine.detail.is_empty());
        let changed = match f.machines.iter_mut().find(|m| m.name == machine.name) {
            Some(m) => key(&std::mem::replace(m, machine)) != new && !asked,
            None => {
                f.machines.push(machine);
                !asked
            }
        };
        let waits = agents(root, &f.machines).into_iter().filter(|a| a.state == State::Waiting);
        let now = mallee::session::now();
        f.since = waits.map(|a| (f.since.get(&a.id).copied().unwrap_or(now), a.id)).map(|(at, id)| (id, at)).collect();
        changed
    }
}

impl Shell {
    /// Who works in this worktree on another machine, whose threads this window does not list.
    pub(crate) fn there_words(&self, at: &Key) -> Option<String> {
        if let Some(offline) = self.there.offline.get(&at.machine) {
            return Some(format!("{offline} Agents that run there are not shown."));
        }
        let here: Vec<_> = self.there.agents().into_iter().filter(|a| a.at == *at).collect();
        let names = here.iter().map(|a| a.agent.as_str()).collect::<Vec<_>>().join(", ");
        let runs = if here.len() == 1 { "runs" } else { "run" };
        let waits = here.iter().any(|a| a.state == State::Waiting);
        let then = if waits { "What it asks you is in Inbox." } else { "Its thread is on that machine; what it asks you comes to Inbox." };
        (!here.is_empty()).then(|| format!("{names} {runs} here on {}. {then}", at.machine))
    }

    /// Looks all the while whether ssh reaches the machines, as any mallee here last found.
    pub(super) fn look_at_machines(&mut self, cx: &mut Context<Self>) {
        if self.there.look.is_some() {
            return;
        }
        self.there.look = Some(cx.spawn(async move |this, cx| {
            loop {
                let look = || -> Result<HashMap<String, Offline>, String> {
                    let known = machine::list()?.into_iter().filter(|m| m.name != "local");
                    Ok(known.filter_map(|m| machine::can_send(&m.name).err().map(|o| (m.name, o))).collect())
                };
                let now = cx.background_executor().spawn(async move { look() }).await;
                let told = this.update(cx, |s, cx| {
                    if now.is_ok_and(|now| s.hear_offline(now, cx)) {
                        s.read_machines(cx);
                    }
                });
                if told.is_err() {
                    break;
                }
                cx.background_executor().timer(LOOK).await;
            }
        }));
    }

    /// Everything that says a machine is away follows at once. True when one came back and the Machines page has to
    /// ask it: a project that is followed is read again as its machine says it (`follow_there`).
    pub(super) fn hear_offline(&mut self, now: HashMap<String, Offline>, cx: &mut Context<Self>) -> bool {
        let there = &mut self.there;
        let back: Vec<String> = there.offline.keys().filter(|m| !now.contains_key(*m)).cloned().collect();
        let changed = there.offline != now;
        // How long ago it was last seen goes on too.
        if changed || !now.is_empty() {
            cx.notify();
        }
        there.offline = now;
        if !back.is_empty() {
            // It is asked again, and what it said before no longer holds, good or bad: its connection may have died
            // with nobody told, and an agent there been answered since.
            for m in there.projects.values_mut().flat_map(|f| &mut f.machines) {
                if back.contains(&m.name) {
                    (m.answers, m.detail) = (None, String::new());
                }
            }
            there.again();
            self.worktrees.came_back(&back);
        }
        if changed {
            self.place_agents(cx);
            self.sync_inbox(cx);
        }
        !back.is_empty() && !self.machines.as_ref().is_some_and(|p| self.there.projects.contains_key(&p.root))
    }

    /// Follows every machine for the listed projects, over one connection to each, while this window is open.
    pub(crate) fn follow_there(&mut self, cx: &mut Context<Self>) {
        self.look_at_machines(cx);
        let Some(data) = &self.data else { return };
        // A folder outside git has no worktrees anywhere.
        let roots: BTreeSet<String> = data.projects.iter().map(|p| p.root.clone()).filter(|r| Path::new(r).join(".git").exists()).collect();
        if roots.len() == self.there.projects.len() && roots.iter().all(|r| self.there.projects.contains_key(r)) {
            return;
        }
        self.there.projects.retain(|r, _| roots.contains(r));
        for root in roots {
            self.there.projects.entry(root).or_default();
        }
        if self.there.follows.is_none() {
            let (follows, projects) = channel();
            let (tx, rx) = async_channel::unbounded();
            self.there.follows = Some(follows);
            std::thread::spawn(move || {
                alone::follow_projects(projects, move |root, mut m| {
                    if m.answers != Some(true) && m.last_seen.is_none() {
                        m.last_seen = machine::can_send(&m.name).err().and_then(|o| o.last_seen);
                    }
                    tx.try_send((root.to_owned(), m)).is_ok()
                })
            });
            cx.spawn(async move |this, cx| {
                while let Ok((root, m)) = rx.recv().await {
                    let heard = this.update(cx, |s, cx| {
                        if s.there.hear(&root, m) && s.machines.as_ref().is_some_and(|p| p.root == root) {
                            s.read_machines(cx);
                        }
                        s.place_agents(cx);
                        s.sync_inbox(cx);
                        cx.notify();
                    });
                    if heard.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        self.there.again();
    }
}

#[cfg(test)]
mod tests;
