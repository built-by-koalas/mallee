//! A project's factory in the app. A run is listed with its project's threads as one of them, its steps' subs
//! nested under it, and opens on a page of its own (`run`) in the thread's place. `setup` shows the workflows
//! and what they would do.
use crate::{
    Shell,
    catalog::{Catalog, Day, State, Thread, ThreadKey},
    new_thread::{self, NewThread},
};
use gpui::{Context, Entity, Role, Task, div, prelude::*, px};
use mallee::{
    factory::{self, Ask, AttemptState, Run, RunState, Sub},
    readers::Conversation,
    types::ConversationHead,
};
use std::{collections::HashMap, path::Path, time::Duration};

pub(crate) mod run;
pub(crate) mod setup;

/// What a run's thread is called where others have a pane.
const THREAD: &str = "factory:";

#[derive(Default)]
pub(crate) struct Factory {
    /// Every project's runs as last read, by the project's root.
    runs: HashMap<String, Vec<Run>>,
    /// The run pages opened, by run: a choice not sent yet stays on its page.
    pages: HashMap<String, Entity<run::RunView>>,
    /// How many runs were taken in one at a time: a reading begun before the last of them may lack it.
    taken: u64,
    watch: Option<Task<()>>,
}

pub(crate) fn key(run: &Run) -> ThreadKey {
    ThreadKey::Pane(run.thread.clone())
}

/// A run's row, not an agent's.
pub(crate) fn is_run(thread: &Thread) -> bool {
    is_run_pane(&thread.head.pane)
}

pub(crate) fn is_run_pane(pane: &str) -> bool {
    pane.starts_with(THREAD)
}

fn state(run: &Run) -> State {
    match run.state {
        RunState::Preparing | RunState::Working | RunState::Stopping => State::Working,
        RunState::NeedsYou | RunState::Unknown { .. } => State::Waiting,
        RunState::Finished { .. } => State::Done,
        RunState::Stopped { .. } => State::Idle,
    }
}

/// What the run asks the person now. Its last question stays in its file while it stops, or is not known to go on:
/// no answer to it would count.
fn asked(run: &Run) -> Option<&Ask> {
    run.ask.as_ref().filter(|_| run.state == RunState::NeedsYou)
}

/// The goal's first line. A review can be started with none.
pub(crate) fn title(run: &Run) -> &str {
    let goal = run.setup.input.goal.lines().map(str::trim).find(|l| !l.is_empty());
    goal.unwrap_or(&run.setup.workflow.title)
}

/// By its conversation once that is known: a pane's id can be used again after it closes.
fn plays(sub: &Sub, thread: &Thread) -> bool {
    match (&sub.conversation, thread.head.conv.id.as_str()) {
        (Some(id), had) if !had.is_empty() => id == had,
        _ => sub.pane.as_ref().is_some_and(|p| *p == thread.head.pane),
    }
}

/// A terminal the run started, from before the run's own file says which it is.
fn marked(run: &Run, thread: &Thread) -> bool {
    thread.pane.as_ref().is_some_and(|p| p.factory == run.id)
}

fn subs(run: &Run) -> impl Iterator<Item = &Sub> {
    run.steps.iter().flat_map(|s| &s.attempts).filter_map(|a| a.sub.as_ref())
}

/// The run as a thread of project `i`, over the threads of its subs.
fn thread(run: &Run, i: usize, mut own: Vec<Thread>, now: &jiff::Zoned) -> Thread {
    // A closed terminal takes its name along; the run kept it.
    for t in own.iter_mut().filter(|t| t.pane.is_none()) {
        if let Some(s) = subs(run).find(|s| plays(s, t)) {
            t.head.asked.clone_from(&s.name);
        }
    }
    own.sort_by_key(|t| subs(run).position(|s| plays(s, t)).unwrap_or(usize::MAX));
    let last = run.attempt().and_then(|a| a.sub.as_ref()).or_else(|| subs(run).last());
    let agent = last.map(|s| &s.choice).or(run.setup.input.choice.as_ref()).map(|c| c.agent.clone());
    Thread {
        head: ConversationHead {
            id: run.thread.clone(),
            pane: run.thread.clone(),
            agent: agent.unwrap_or_else(|| "koala".into()),
            cwd: run.worktree.clone().unwrap_or_else(|| run.root.clone()),
            asked: title(run).to_owned(),
            said: match (asked(run), &run.state) {
                (Some(ask), _) => ask.question.clone(),
                (_, RunState::Unknown { why }) => why.clone(),
                (_, RunState::Finished { ends }) => ends.clone(),
                _ => String::new(),
            },
            worktree: run.setup.branch.clone().unwrap_or_default(),
            conv: Conversation { active: run.changed, ..Default::default() },
            ..Default::default()
        },
        pane: None,
        state: state(run),
        project: Some(i),
        remote: None,
        subs: own,
        day: Day::of(run.changed, now),
        started: run.started,
    }
}

/// Each project's runs put among its threads, and each run's subs under it. Done again, it starts from the
/// threads alone.
fn place(data: &mut Catalog, runs: &HashMap<String, Vec<Run>>) {
    let now = jiff::Zoned::now();
    for (i, project) in data.projects.iter_mut().enumerate() {
        let (was, mut loose): (Vec<_>, Vec<_>) = std::mem::take(&mut project.threads).into_iter().partition(is_run);
        loose.extend(was.into_iter().flat_map(|t| t.subs));
        for run in runs.get(&project.root).into_iter().flatten() {
            let (own, rest) = loose.into_iter().partition(|t| marked(run, t) || subs(run).any(|s| plays(s, t)));
            loose = rest;
            loose.push(thread(run, i, own, &now));
        }
        project.threads = loose;
    }
}

/// Whether the run got its worktree since these were read.
fn placed_since(had: &[Run], run: &Run) -> bool {
    run.worktree.is_some() && !had.iter().any(|h| h.id == run.id && h.worktree == run.worktree)
}

impl Shell {
    /// Every project's runs, read from their files every two seconds for as long as the window is open.
    // ponytail: every run.json is read each time. Whether a run's process died is in no file, so skipping unchanged
    // ones is the library's to do, if projects gather hundreds.
    pub(crate) fn watch_runs(&mut self, cx: &mut Context<Self>) {
        self.factory.watch = Some(cx.spawn(async move |this, cx| {
            loop {
                let roots = this.read_with(cx, |s, _| (s.factory.taken, s.data.iter().flat_map(|d| &d.projects).map(|p| p.root.clone()).collect::<Vec<_>>()));
                let Ok((taken, roots)) = roots else { return };
                // Until the projects are listed there is nothing to read.
                let next = Duration::from_millis(if roots.is_empty() { 200 } else { 2000 });
                let read = cx.background_spawn(async move {
                    // One that cannot be read now keeps what was read before.
                    roots.into_iter().filter_map(|root| factory::runs(Path::new(&root)).ok().map(|runs| (root, runs))).collect::<Vec<_>>()
                });
                let read = read.await;
                if this.update(cx, |s, cx| s.took_reading(taken, read, cx)).is_err() {
                    return;
                }
                cx.background_executor().timer(next).await;
            }
        }));
    }

    /// A reading begun when `taken` runs had been taken in, unless one has been since: the next has it.
    pub(crate) fn took_reading(&mut self, taken: u64, read: Vec<(String, Vec<Run>)>, cx: &mut Context<Self>) {
        if self.factory.taken == taken {
            self.took_runs(read, cx);
        }
    }

    pub(crate) fn took_runs(&mut self, read: Vec<(String, Vec<Run>)>, cx: &mut Context<Self>) {
        let (mut changed, mut placed) = (false, vec![]);
        for (root, mut runs) in read {
            let had = self.factory.runs.entry(root.clone()).or_default();
            for run in &mut runs {
                // An answer's own result can be later than a read begun before it.
                if let Some(later) = had.iter().find(|h| h.id == run.id && h.revision > run.revision) {
                    *run = later.clone();
                }
            }
            if runs.iter().any(|run| placed_since(had, run)) {
                placed.push(root);
            }
            if *had != runs {
                (*had, changed) = (runs, true);
            }
        }
        if changed {
            self.runs_changed(cx);
        }
        placed.iter().for_each(|root| self.reread_worktrees(root, false, cx));
        // The last run of the app may have been left on one of these.
        if self.resume.on {
            self.show_listed(cx);
        }
    }

    pub(crate) fn runs_read(&self, root: &str) -> bool {
        self.factory.runs.contains_key(root)
    }

    /// One run as an answer, Carry on or Stop left it, or one just started.
    pub(crate) fn took_run(&mut self, run: Run, cx: &mut Context<Self>) {
        self.factory.taken += 1;
        let root = self.factory.runs.iter().find(|(_, runs)| runs.iter().any(|r| r.id == run.id)).map(|(root, _)| root.clone());
        let root = root.unwrap_or_else(|| run.root.clone());
        let runs = self.factory.runs.entry(root.clone()).or_default();
        let placed = placed_since(runs, &run);
        match runs.iter_mut().find(|r| r.id == run.id) {
            Some(had) if had.revision > run.revision => return,
            Some(had) => *had = run,
            None => runs.insert(0, run),
        }
        self.runs_changed(cx);
        if placed {
            self.reread_worktrees(&root, false, cx);
        }
    }

    fn runs_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(mut data) = self.data.take() {
            self.place_runs(&mut data);
            self.data = Some(data);
        }
        for run in self.factory.runs.values().flatten() {
            if let Some(page) = self.factory.pages.get(&run.id) {
                page.update(cx, |v, cx| v.set_run(run, cx));
            }
        }
        self.place_agents(cx);
        self.sync_inbox(cx);
        if let Some(run) = self.run() {
            // Read while it is looked at.
            let read = (key(run), run.changed);
            self.read.extend([read]);
            self.read_trees(cx);
        }
        cx.notify();
    }

    /// The runs among a new reading's threads. A step's sub that ended is the run's news, not one of its own.
    pub(crate) fn place_runs(&mut self, data: &mut Catalog) {
        place(data, &self.factory.runs);
        for run in data.projects.iter().flat_map(|p| &p.threads).filter(|t| is_run(t)) {
            self.read.extend(run.subs.iter().map(|t| (t.key(), t.head.conv.active)));
            for sub in &run.subs {
                self.finished.remove(&sub.key());
            }
        }
    }

    fn run_of(&self, thread: &Thread) -> Option<&Run> {
        let id = thread.head.pane.strip_prefix(THREAD)?;
        self.factory.runs.values().flatten().find(|r| r.id == id)
    }

    /// The run selected.
    pub(crate) fn run(&self) -> Option<&Run> {
        self.run_of(self.thread()?)
    }

    /// What a run's line in the Inbox says it is, None when it has none of its own: a sub that asks has it.
    pub(crate) fn run_line(&self, thread: &Thread) -> Option<String> {
        let run = self.run_of(thread)?;
        let asks = match run.state {
            RunState::NeedsYou => run.ask.is_some(),
            RunState::Unknown { .. } | RunState::Finished { .. } => true,
            _ => false,
        };
        let bound = asked(run).into_iter().flat_map(|a| a.bound.first().map(|b| run::shown(b).to_owned()));
        let words = [self.marks.name(thread).to_owned(), "koala".into()].into_iter().chain(bound).chain([run.setup.host.label.clone()]);
        asks.then(|| words.collect::<Vec<_>>().join(" · "))
    }

    /// The selected run's page.
    pub(crate) fn run_view(&mut self, cx: &mut Context<Self>) -> Option<Entity<run::RunView>> {
        let run = self.run()?.clone();
        let live = self.thread()?.subs.iter().filter(|t| t.pane.as_ref().is_some_and(|p| p.alive != Some(false)));
        let open: Vec<_> = live.filter_map(|t| Some((subs(&run).find(|s| plays(s, t))?.clone(), t.state))).collect();
        if let Some(page) = self.factory.pages.get(&run.id) {
            page.update(cx, |v, _| v.open = open);
            return Some(page.clone());
        }
        let id = run.id.clone();
        let page = cx.new(|cx| run::RunView::new(run, cx));
        page.update(cx, |v, _| v.open = open);
        cx.subscribe(&page, |shell, page, event: &run::Event, cx| match event {
            run::Event::Changed(run) => shell.took_run((**run).clone(), cx),
            run::Event::Tab(tab) => shell.open_tab(tab.clone(), cx),
            run::Event::Review(slug) => {
                shell.open_review(None, cx);
                if let Some(tabs) = shell.selected.as_ref().and_then(|k| shell.tabs.get_mut(k)) {
                    tabs.review_asked.clone_from(slug);
                }
                shell.review_view(None, cx);
            }
            run::Event::Sub(sub) => {
                let found = shell.thread().and_then(|t| t.subs.iter().find(|t| plays(sub, t))).map(Thread::key);
                match found {
                    Some(key) => shell.select(key, cx),
                    None => page.update(cx, |v, cx| v.say(format!("{}'s thread is not on this computer any more.", sub.name), cx)),
                }
            }
        })
        .detach();
        self.factory.pages.insert(id, page.clone());
        Some(page)
    }
}

impl Shell {
    /// A project's workflows, in the thread's place.
    pub(crate) fn open_factory(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(project) = self.data.as_ref().and_then(|d| d.projects.get(i)) else { return };
        let (root, name, agents) = (project.root.clone(), project.name().to_owned(), self.agents.clone());
        if agents.is_none() {
            self.read_agents(cx);
        }
        let page = cx.new(|cx| setup::Setup::new(&root, &name, agents.unwrap_or_default(), cx));
        cx.subscribe(&page, move |shell, _, setup::Event::Try(id), cx| {
            // The project's place may have moved in a reading since.
            let Some(i) = shell.data.as_ref().and_then(|d| d.projects.iter().position(|p| p.root == root)) else { return };
            (shell.project, shell.selected) = (i, None);
            shell.open_new_thread(false, "", cx);
            if let Some(page) = &shell.new_thread {
                page.update(cx, |v, cx| v.pick_workflow(Some((factory::Origin::BuiltIn, id.clone())), cx));
            }
        })
        .detach();
        self.leave_new_thread(cx);
        self.leave_designs(cx);
        (self.in_notes, self.machines, self.page) = (false, None, Some(crate::relay::Page::Factory(page)));
        // As behind the relay's page.
        self.offer_new_thread(cx);
        cx.notify();
    }

    pub(crate) fn run_started(&mut self, page: &Entity<NewThread>, event: &new_thread::factory::Event, cx: &mut Context<Self>) {
        let shown = self.new_thread.as_ref() == Some(page) && self.page.is_none() && self.machines.is_none() && !self.in_notes && !self.in_designs;
        match event {
            new_thread::factory::Event::SetUp => self.open_factory(self.project, cx),
            new_thread::factory::Event::Started(run) => {
                self.took_run((**run).clone(), cx);
                // What was written while it started stays there.
                self.kept_new.retain(|kept| kept != page || !page.read(cx).blank());
                if shown {
                    // One that edits gets a worktree of its own: a list narrowed to another would not show it.
                    if !run.worktree.as_ref().is_some_and(|at| self.in_filter(at)) {
                        self.show_worktree(None, cx);
                    }
                    self.select(key(run), cx);
                }
            }
        }
    }

    /// Shown on a project's row under the pointer.
    // ponytail: straight to Factory; the frames' ··· menu when the project has a second thing to open.
    pub(crate) fn factory_button(&self, i: usize, cx: &Context<Self>) -> impl IntoElement {
        let t = cx.global::<crate::Theme>();
        let hover = t.line2;
        div()
            .id("project-factory")
            .debug_selector(move || format!("project-factory-{i}"))
            .role(Role::Button)
            .aria_label("Factory")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(20.))
            .rounded(px(5.))
            .opacity(0.)
            .group_hover("project", |s| s.opacity(1.))
            .hover(move |s| s.bg(hover))
            .child(icon!("stack", t.t2).size(px(13.)))
            .on_click(cx.listener(move |shell, _, _, cx| {
                cx.stop_propagation();
                shell.open_factory(i, cx);
            }))
    }
}

/// How an attempt stands, as a thread's state is drawn. The run's own question goes quiet while it stops;
/// an agent that asks one still does.
fn attempt_state(state: AttemptState, run: &RunState) -> State {
    match state {
        AttemptState::Waiting | AttemptState::Inconclusive if *run == RunState::Stopping => State::Idle,
        AttemptState::Launching | AttemptState::Working | AttemptState::Checking => State::Working,
        AttemptState::Asking | AttemptState::Waiting | AttemptState::Inconclusive => State::Waiting,
        AttemptState::Passed => State::Done,
        AttemptState::Failed => State::Failed,
        AttemptState::Stopped => State::Idle,
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
mod proof;
#[cfg(test)]
pub(crate) mod tests;
