//! Agents other machines' own mallees run in this window's projects, as those say them (`mallee connect` there,
//! kept open): who asks is in the Inbox, on the machine's row and in the worktree filter, and is answered there.
//! Their threads are not read here; what is missing for that is in the note plan/remote-threads.
use crate::{Shell, catalog::State};
use gpui::Context;
use mallee::{
    alone,
    asks::own_key,
    places::Machine,
    remote::machine,
    sub::Question,
    types::Asks,
    worktrees::{Agent, Key},
};
use std::{
    collections::HashMap,
    path::Path,
    sync::mpsc::{Sender, channel},
    time::Duration,
};

/// By a project's root: what follows its machines, and what they last said.
#[derive(Default)]
pub(crate) struct There(HashMap<String, Followed>);

struct Followed {
    again: Sender<()>,
    machines: Vec<Machine>,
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
}

impl Unread {
    pub fn words(&self) -> String {
        let name = &self.machine;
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

/// Those agents for the worktree filter, by what each machine says now, else by what the picker last read.
pub(crate) fn placed(there: &There, root: &str, read: &[Machine]) -> Vec<Agent> {
    let now = there.0.get(root).map(|f| f.machines.as_slice()).unwrap_or_default();
    let now: Vec<Machine> = read.iter().map(|m| now.iter().find(|n| n.name == m.name && n.answers == Some(true)).unwrap_or(m).clone()).collect();
    let agent = |a: Away| Agent { id: a.id, parent: None, agent: a.agent, at: a.at, state: a.state, live: true };
    agents(root, &now).into_iter().map(agent).collect()
}

impl There {
    /// The agents on machines that answer: one that does not may have been answered since.
    pub fn agents(&self) -> Vec<Away> {
        let of = |(root, f): (&String, &Followed)| {
            let up: Vec<_> = f.machines.iter().filter(|m| m.answers == Some(true)).cloned().collect();
            agents(root, &up).into_iter().map(|a| Away { since: f.since.get(&a.id).copied().unwrap_or_default(), ..a }).collect::<Vec<_>>()
        };
        self.0.iter().flat_map(of).collect()
    }

    /// Each machine that cannot be read now, once, however many projects it has.
    pub fn unread(&self) -> Vec<Unread> {
        let mut out: Vec<Unread> = vec![];
        for (root, f) in &self.0 {
            for m in &f.machines {
                // One without mallee or without the project has no agents to miss.
                let refused = m.worktrees.is_empty() && m.detail.starts_with("its mallee");
                if m.answers == Some(true) && !refused {
                    continue;
                }
                let waited = agents(root, std::slice::from_ref(m)).iter().filter(|a| a.state == State::Waiting).count();
                let i = out.iter().position(|u| u.machine == m.name).unwrap_or_else(|| {
                    out.push(Unread { machine: m.name.clone(), first: true, seen: None, waited: 0, why: String::new() });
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
        for f in self.0.values() {
            let _ = f.again.send(());
        }
    }

    pub fn forget(&mut self, machine: &str) {
        for f in self.0.values_mut() {
            f.machines.retain(|m| m.name != machine);
        }
    }

    /// Whether a machine began or stopped answering, or has other worktrees than before.
    fn hear(&mut self, root: &str, machines: Vec<Machine>) -> bool {
        let Some(f) = self.0.get_mut(root) else { return false };
        let key = |all: &[Machine]| {
            let paths = |m: &Machine| m.worktrees.iter().map(|w| w.path.clone()).collect::<Vec<_>>();
            all.iter().map(|m| (m.name.clone(), m.answers, paths(m))).collect::<Vec<_>>()
        };
        let changed = key(&f.machines) != key(&machines);
        let waits = agents(root, &machines).into_iter().filter(|a| a.state == State::Waiting);
        let now = mallee::session::now();
        f.since = waits.map(|a| (f.since.get(&a.id).copied().unwrap_or(now), a.id)).map(|(at, id)| (id, at)).collect();
        f.machines = machines;
        changed
    }
}

impl Shell {
    /// Who works in this worktree on another machine, whose threads this window does not list.
    pub(crate) fn there_words(&self, at: &Key) -> Option<String> {
        let here: Vec<_> = self.there.agents().into_iter().filter(|a| a.at == *at).collect();
        let names = here.iter().map(|a| a.agent.as_str()).collect::<Vec<_>>().join(", ");
        let runs = if here.len() == 1 { "runs" } else { "run" };
        let waits = here.iter().any(|a| a.state == State::Waiting);
        let then = if waits { "What it asks you is in Inbox." } else { "Its thread is on that machine; what it asks you comes to Inbox." };
        (!here.is_empty()).then(|| format!("{names} {runs} here on {}. {then}", at.machine))
    }

    /// Follows every machine for each listed project that is not followed yet, while this window is open.
    // ponytail: one connection for each project on each machine; one for all of a machine's when many are listed.
    pub(crate) fn follow_there(&mut self, cx: &mut Context<Self>) {
        let Some(data) = &self.data else { return };
        let roots: Vec<String> = data.projects.iter().map(|p| p.root.clone()).filter(|r| !self.there.0.contains_key(r)).collect();
        // A folder outside git has no worktrees anywhere.
        for root in roots.into_iter().filter(|r| Path::new(r).join(".git").exists()) {
            let (again, woken) = channel();
            let (tx, rx) = async_channel::unbounded();
            self.there.0.insert(root.clone(), Followed { again, machines: vec![], since: HashMap::new() });
            let of = root.clone();
            std::thread::spawn(move || {
                // Until it has a commit, no other machine can have it, and none is asked.
                while machine::project_guard(&of).is_err() {
                    std::thread::sleep(Duration::from_secs(60));
                    if tx.is_closed() {
                        return;
                    }
                }
                // Each is said only once it answers or fails: until then, that it is being asked.
                let known = machine::list().unwrap_or_default().into_iter().filter(|m| m.name != "local");
                let _ = tx.try_send(known.map(|m| Machine { name: m.name, ssh: m.ssh, ..Default::default() }).collect::<Vec<_>>());
                alone::follow_machines(&of, woken, move |mut all| {
                    // One removed is still said until its own connection says something.
                    if let Ok(known) = machine::list() {
                        all.retain(|m| known.iter().any(|k| k.name == m.name));
                    }
                    for m in all.iter_mut().filter(|m| m.answers != Some(true) && m.last_seen.is_none()) {
                        m.last_seen = machine::can_send(&m.name).err().and_then(|o| o.last_seen);
                    }
                    tx.try_send(all).is_ok()
                })
            });
            cx.spawn(async move |this, cx| {
                while let Ok(all) = rx.recv().await {
                    let heard = this.update(cx, |s, cx| {
                        let changed = s.there.hear(&root, all);
                        if changed && s.machines.as_ref().is_some_and(|p| p.root == root) {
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
    }
}

#[cfg(test)]
mod tests;
