//! New thread and New koala: the composer first, the agent · model · effort and checkout picked in the
//! status bar under it (frame `new-agent`). Nothing starts until the person sends the first message.
use crate::compose::attach::{Attach, Attaching};
use mallee::delivery::{self, Start};
use crate::compose::input::{Field, Input};
use crate::sidebar::worktrees::{Picker, Said};
use crate::{Shell, Theme, icons::agent_icon, settings::prose};
use gpui::{
    Context, Div, Entity, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, Role, Stateful, Task, Window, div,
    prelude::*, px, rgb,
};
use mallee::{
    accounts::{self, Account},
    agents::AgentInfo,
    alone,
    branch::WorktreeSpec,
    compose::Composer,
    drafts,
    places::Worktree,
    removal::{self, Made},
    worktrees::{Entry, Key},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) mod factory;
pub(crate) mod welcome;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Menu {
    Agent,
    Model,
    Effort,
    /// A factory workflow, or none.
    Workflow,
}

/// The agent runs in the page's `pane`.
pub(crate) struct Started;

/// Its worktrees were read: the window says which agents are in each.
pub(crate) struct Trees;

pub(crate) struct NewThread {
    pub koala: bool,
    /// Its project's folder; "" where there is none, and what is sent goes to koala, who needs none.
    pub project: String,
    /// The project's worktrees on this computer, read in the background.
    pub trees: Vec<Worktree>,
    /// The same, those with agents first.
    entries: Vec<Entry>,
    pub cwd: String,
    /// The branch of a worktree to make for it when it is sent; its folder is `cwd` from then on.
    tree: Option<String>,
    /// `cwd`, when it was last looked for and is no longer there.
    gone: Option<String>,
    /// A worktree was made for it, which the window has not read yet.
    made: bool,
    /// The checkout chip's list, while it is open.
    places: Option<Entity<Picker>>,
    /// Every agent mallee knows, read once by the shell; None until then.
    agents: Option<Arc<Vec<AgentInfo>>>,
    /// Who is signed in, for the first page.
    accounts: Vec<Account>,
    pub agent: String,
    pub model: String,
    pub effort: String,
    pub menu: Option<Menu>,
    /// The option of the open menu the arrows went to; the one in hand until they do.
    over: Option<String>,
    /// What is being written: once the first message is sent, what waits for its thread's composer.
    draft: Input,
    /// The first message, from the send until it comes back.
    sent: Option<Composer>,
    /// What calls it off, while its agent comes up.
    call: delivery::Call,
    focus: FocusHandle,
    attach: Attach,
    /// Set from the send until it fails or its agent is gone.
    starting: Option<Task<()>>,
    /// The agent started, whether it took the words or not: its thread opens once the sidebar lists it.
    pane: Option<String>,
    notice: Option<String>,
    factory: factory::Picker,
    focus_on_open: bool,
    /// Opened because there was nothing else to show.
    pub offered: bool,
    read: Task<()>,
}

impl EventEmitter<Started> for NewThread {}
impl EventEmitter<Trees> for NewThread {}

impl Drop for NewThread {
    /// Its words are kept for the next time: they must not be typed as well.
    fn drop(&mut self) {
        self.call.off();
    }
}

fn effort_label(e: &str) -> String {
    let mut c = e.chars();
    c.next().map_or("Default effort".into(), |f| f.to_uppercase().chain(c).collect())
}

fn model_label(m: &str) -> String {
    if m.is_empty() { "Default model".into() } else { mallee::session::model_name(m) }
}

impl NewThread {
    /// In `root`'s project, at the checkout `cwd`; koala's runs in its own home, on that project.
    pub fn new(koala: bool, root: &str, cwd: &str, words: &str, cx: &mut Context<Self>) -> Self {
        let (agent, model) = mallee::session::last_chosen().unwrap_or_else(|| ("claude".into(), String::new()));
        let mut draft = Input::default();
        draft.replace(None, words);
        let mut page = Self {
            koala,
            project: root.to_owned(),
            trees: vec![],
            entries: vec![],
            cwd: cwd.to_owned(),
            tree: None,
            gone: None,
            made: false,
            places: None,
            agents: None,
            accounts: vec![],
            agent,
            model,
            effort: String::new(),
            menu: None,
            over: None,
            draft,
            sent: None,
            call: Default::default(),
            focus: cx.focus_handle(),
            attach: Attach::default(),
            starting: None,
            pane: None,
            notice: None,
            factory: Default::default(),
            focus_on_open: true,
            offered: false,
            read: Task::ready(()),
        };
        page.read_trees(cx);
        page
    }

    pub fn read_trees(&mut self, cx: &mut Context<Self>) {
        let (project, cwd) = (self.project.clone(), self.cwd.clone());
        if project.is_empty() {
            return;
        }
        let read = cx.background_spawn(async move {
            let mut trees = alone::worktree_names(&project);
            match trees.as_mut_slice() {
                // No repository: the folder itself.
                [] => trees.push(Worktree { name: folder(&project), main: true, path: project, ..Default::default() }),
                [only] => only.path = project,
                _ => {}
            }
            (trees, Some(cwd).filter(|cwd| !Path::new(cwd).is_dir()))
        });
        self.read = cx.spawn(async move |this, cx| {
            let (trees, gone) = read.await;
            this.update(cx, |v, cx| {
                (v.trees, v.gone) = (trees, gone);
                cx.emit(Trees);
            })
            .ok();
        });
    }

    pub fn set_entries(&mut self, entries: Vec<Entry>, cx: &mut Context<Self>) {
        self.entries = entries;
        if let Some(places) = &self.places {
            let current = self.current();
            places.update(cx, |p, cx| {
                p.current = current;
                p.set(self.entries.clone(), 0, cx);
            });
        }
        cx.notify();
    }

    /// The worktree it starts in, which may be in a folder below it.
    fn here(&self) -> Option<&Entry> {
        if self.gone.as_ref() == Some(&self.cwd) {
            return None;
        }
        let around = self.entries.iter().filter(|e| Path::new(&self.cwd).starts_with(&e.key.path));
        around.max_by_key(|e| e.key.path.len()).filter(|_| !self.cwd.contains("/.claude/worktrees/"))
    }

    /// The branch of the worktree to make for an agent. A run has its own, and one that edits nothing has none.
    pub(crate) fn new_tree(&self) -> Option<&String> {
        self.tree.as_ref().filter(|_| self.factory.picked.is_none())
    }

    /// The one the list ticks.
    fn current(&self) -> Option<Key> {
        self.here().filter(|_| self.new_tree().is_none()).map(|e| e.key.clone())
    }

    /// The checkout chip's list: the worktrees here, found by typing, and a new one.
    fn toggle_places(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.places.is_some() {
            return self.close_places(window, cx);
        }
        // koala works in a home of its own.
        if self.koala || self.starting.is_some() {
            return;
        }
        (self.menu, self.draft.marked) = (None, None);
        let current = self.current();
        let (root, entries) = (self.project.clone(), self.entries.clone());
        let places = cx.new(|cx| {
            let mut places = Picker::places(root, current, cx);
            places.set(entries, 0, cx);
            places
        });
        cx.subscribe_in(&places, window, |v, _, said: &Said, window, cx| {
            match said {
                // Another checkout has workflows of its own, and starts from its own commit.
                Said::Pick(Some(key)) => (v.cwd, v.tree, v.factory.shown) = (key.path.clone(), None, None),
                Said::Make(branch) => v.tree = Some(branch.clone()),
                _ => {}
            }
            v.notice = None;
            v.run_takes_tree(cx);
            if matches!(said, Said::Make(_)) && v.run_only_reads() {
                v.notice = Some("This workflow edits nothing and makes no worktree: it runs in the checkout shown.".into());
            }
            v.read_run(cx);
            v.close_places(window, cx);
        })
        .detach();
        let focus = places.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.places = Some(places);
        self.read_trees(cx);
        cx.notify();
    }

    /// Closes its list for a panel over the window: what gets the keyboard back after it.
    pub(crate) fn leave_places(&mut self, cx: &mut Context<Self>) -> Option<FocusHandle> {
        cx.notify();
        self.places.take().map(|_| self.focus.clone())
    }

    fn close_places(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.places = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    #[cfg(test)]
    pub fn draft_text(&self) -> &str {
        &self.draft.buf.text
    }

    #[cfg(test)]
    pub fn draft_attached(&self) -> usize {
        self.draft.buf.attached.len()
    }

    #[cfg(test)]
    pub fn attach_for_test(&mut self, one: mallee::compose::Attachment) {
        self.draft.buf.attached.push(one);
    }

    /// What would be lost with the page: with the first message, until an agent has it.
    fn unsent(&self, cx: &gpui::App) -> Option<drafts::NewThread> {
        if self.blank() {
            return None;
        }
        let mut draft = Input::default();
        draft.put_before(self.draft.buf.clone());
        if self.pane.is_none() && let Some(said) = &self.sent {
            draft.put_before(said.clone());
        }
        let (text, attached) = (draft.buf.text.clone(), draft.buf.attached.clone());
        let (workflow, tree) = (self.factory.picked.clone(), self.tree.clone().or_else(|| self.named_branch(cx)));
        Some(drafts::NewThread { koala: self.koala, project: self.project.clone(), cwd: self.cwd.clone(), tree, workflow, text, attached })
    }

    /// Nothing written or attached, nor sent and not with an agent yet.
    pub(crate) fn blank(&self) -> bool {
        let going = self.sent.is_some() && self.pane.is_none();
        !going && self.draft.buf.text.trim().is_empty() && self.draft.buf.attached.is_empty()
    }

    /// The first message did not go, or its agent is gone: back before what was written since.
    fn take_back(&mut self) {
        if let Some(said) = self.sent.take() {
            self.draft.put_before(said);
        }
    }

    /// The agents to pick from; the one in hand stays if it is there, else the first installed.
    pub fn set_agents(&mut self, agents: Arc<Vec<AgentInfo>>, accounts: Vec<Account>, cx: &mut Context<Self>) {
        let installed = agents.iter().any(|a| a.name == self.agent && a.installed);
        let first = agents.iter().find(|a| a.installed).map(|a| a.name.clone());
        (self.agents, self.accounts) = (Some(agents), accounts);
        if !installed && let Some(first) = first {
            self.pick_agent(first);
            self.read_run(cx);
        }
        cx.notify();
    }

    fn info(&self) -> Option<&AgentInfo> {
        self.agents.as_ref()?.iter().find(|a| a.name == self.agent)
    }

    /// Another agent keeps the model and effort only where it has them.
    pub fn pick_agent(&mut self, agent: String) {
        let same = self.agent == agent;
        self.agent = agent;
        if let Some(info) = self.info() {
            let model = same || info.models.iter().any(|m| m.id == self.model);
            let effort = info.efforts.contains(&self.effort);
            if !model {
                self.model.clear();
            }
            if !effort {
                self.effort.clear();
            }
        }
    }

    /// The options a menu lists, each as its value and its words.
    fn options(&self, menu: Menu) -> Vec<(String, String)> {
        match menu {
            Menu::Agent => {
                let all = self.agents.iter().flat_map(|a| a.iter()).filter(|a| a.installed);
                all.map(|a| (a.name.clone(), a.name.clone())).collect()
            }
            Menu::Model => std::iter::once((String::new(), model_label("")))
                .chain(self.info().into_iter().flat_map(|i| &i.models).map(|m| {
                    let label = if m.label.is_empty() { model_label(&m.id) } else { m.label.clone() };
                    (m.id.clone(), label)
                }))
                .collect(),
            Menu::Workflow => self.workflows(),
            Menu::Effort => std::iter::once((String::new(), effort_label("")))
                .chain(self.info().into_iter().flat_map(|i| &i.efforts).map(|e| (e.clone(), effort_label(e))))
                .collect(),
        }
    }

    pub fn choose(&mut self, menu: Menu, value: String, cx: &mut Context<Self>) {
        match menu {
            Menu::Agent => self.pick_agent(value),
            Menu::Model => self.model = value,
            Menu::Effort => self.effort = value,
            Menu::Workflow => self.pick_value(&value, cx),
        }
        self.menu = None;
        self.read_run(cx);
        cx.notify();
    }

    fn toggle(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.menu = if self.menu == Some(menu) { None } else { Some(menu) };
        (self.over, self.draft.marked) = (None, None);
        self.read_run(cx);
        cx.notify();
    }

    fn chosen(&self, menu: Menu) -> String {
        match menu {
            Menu::Agent => self.agent.clone(),
            Menu::Model => self.model.clone(),
            Menu::Effort => self.effort.clone(),
            Menu::Workflow => self.picked_value(),
        }
    }

    /// Which of a menu's options ⏎ takes.
    fn at(&self, menu: Menu, options: &[(String, String)]) -> usize {
        let over = self.over.clone().unwrap_or_else(|| self.chosen(menu));
        options.iter().position(|(value, _)| *value == over).unwrap_or(0)
    }

    fn step(&mut self, menu: Menu, by: isize, cx: &mut Context<Self>) {
        let options = self.options(menu);
        if !options.is_empty() {
            let to = (self.at(menu, &options) as isize + by).rem_euclid(options.len() as isize);
            self.over = Some(options[to as usize].0.clone());
            cx.notify();
        }
    }

    /// An open menu has the keyboard: ↑↓ and ⇥ move, ⏎ takes, esc closes it, and no other key does anything.
    fn menu_key(&mut self, menu: Menu, e: &KeyDownEvent, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            _ if e.keystroke.modifiers.modified() => {}
            "up" => self.step(menu, -1, cx),
            "down" => self.step(menu, 1, cx),
            "enter" if !e.is_held => {
                let options = self.options(menu);
                if let Some((value, _)) = options.get(self.at(menu, &options)) {
                    self.choose(menu, value.clone(), cx);
                }
            }
            "escape" => {
                self.menu = None;
                cx.notify();
            }
            _ => {}
        }
    }

    fn tab(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu {
            self.step(menu, by, cx);
        } else if self.places.is_some() || by < 0 || !self.attach_take(cx) {
            cx.propagate();
        }
    }

    /// Starts the agent with the first message, which comes back when that fails. What is written meanwhile waits
    /// for its thread's composer, and is never sent by itself.
    pub fn send(&mut self, cx: &mut Context<Self>) {
        if self.starting.is_some() || self.draft.marked.is_some() {
            return;
        }
        if self.factory.picked.is_some() {
            return self.start_run(cx);
        }
        if self.blank() {
            self.notice = Some("Say what to do first.".into());
            return cx.notify();
        }
        if self.agents.as_ref().is_some_and(|all| !all.iter().any(|a| a.installed)) {
            self.notice = Some("No agent is installed here yet. Install one, then send this.".into());
            return cx.notify();
        }
        self.call = delivery::Call::default();
        let mut start = Start {
            cwd: PathBuf::from(&self.cwd),
            koala: (self.koala || self.project.is_empty()).then(|| PathBuf::from(&self.project)),
            agent: self.agent.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            words: self.draft.buf.clone().sent(),
            call: self.call.clone(),
        };
        self.sent = Some(std::mem::take(&mut self.draft).buf.clone());
        self.attach.close();
        let (tree, was) = (self.tree.clone(), self.cwd.clone());
        let spec = tree.clone().map(|branch| WorktreeSpec { checkout: self.project.clone(), branch, ..Default::default() });
        self.starting = Some(cx.spawn(async move |this, cx| {
            let mut made = None;
            if let Some(spec) = spec {
                let agent = start.agent.clone();
                let tree = cx.background_spawn(async move { place(&spec, &agent) }).await;
                if let Ok(Tree::Made(new)) = &tree {
                    start.cwd = PathBuf::from(&new.path);
                }
                let go = this.update(cx, |v, cx| {
                    match tree {
                        Ok(Tree::Made(new)) => {
                            (v.cwd, v.tree, v.made) = (new.path.clone(), None, true);
                            made = Some(new);
                        }
                        Ok(Tree::There(w)) => {
                            v.take_back();
                            v.notice = Some(format!("{} is already in the worktree {}. Send again to start there.", w.branch, w.name));
                            (v.cwd, v.tree, v.starting) = (w.path, None, None);
                        }
                        Err(why) => {
                            v.take_back();
                            (v.notice, v.starting) = (Some(why), None);
                        }
                    }
                    v.read_trees(cx);
                    cx.notify();
                });
                if go.is_err() || made.is_none() {
                    return;
                }
            }
            // (what fails once words can be in its box says so itself, and goes with them to its thread: `hand_over`)
            let (pane, mut result) = cx.background_spawn(async move { delivery::start(start, &std::cell::Cell::new(false)) }).await;
            // The agent did not start: its worktree goes again, unless something is in it by now.
            if let (None, Err(why), Some(made)) = (&pane, &mut result, made) {
                let back = cx.background_spawn(async move { made.take_back() }).await;
                match &back {
                    Ok(None) => why.push_str(" · Its new worktree was taken away again."),
                    Ok(Some(branch)) => why.push_str(&format!(" · Its new worktree was taken away again; branch {branch} stays.")),
                    Err(stays) => why.push_str(&format!(" · Its new worktree is still there: {stays}")),
                }
                this.update(cx, |v, _| {
                    if back.is_ok() {
                        (v.cwd, v.tree, v.made) = (was, tree, false);
                    }
                })
                .ok();
            }
            this.update(cx, |v, cx| {
                if let Err(why) = result {
                    v.notice = Some(why);
                    v.take_back();
                    v.read_trees(cx);
                }
                v.pane = pane.clone();
                match pane {
                    Some(_) => cx.emit(Started),
                    None => v.starting = None,
                }
                cx.notify();
            })
            .ok();
            let Some(pane) = pane else { return };
            // Until its thread opens and this page goes, it may close: the words come back then.
            let there = |pane: String| cx.background_spawn(async move { mallee::mux::there(&pane) });
            while there(pane.clone()).await {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            }
            this.update(cx, |v, cx| {
                if v.sent.is_some() {
                    v.take_back();
                    v.notice = Some("The agent closed before its thread opened.".into());
                }
                (v.pane, v.starting) = (None, None);
                cx.notify();
            })
            .ok();
        }));
        self.notice = None;
        self.menu = None;
        cx.notify();
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // What the open list did not take is not the message's.
        if self.places.is_some() {
            return;
        }
        if let Some(menu) = self.menu {
            self.menu_key(menu, e, cx);
            return cx.stop_propagation();
        }
        if self.draft.marked.is_some() || self.attach_key(e, cx) {
            return cx.stop_propagation();
        }
        let m = e.keystroke.modifiers;
        match e.keystroke.key.as_str() {
            "enter" if !m.modified() => {
                if !e.is_held {
                    self.send(cx);
                }
            }
            // Its agent comes up without them, and its thread opens with them in the message box.
            "escape" if !m.modified() && self.sent.is_some() && self.factory.picked.is_none() && self.call.off() => {
                self.take_back();
                self.notice = Some(mallee::session::CALLED_OFF.into());
                cx.notify();
            }
            _ if self.draft.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn menu_chip(&self, id: &'static str, menu: Menu, cx: &Context<Self>) -> Stateful<Div> {
        self.chip(id, self.menu == Some(menu), cx).on_click(cx.listener(move |this, _, _, cx| this.toggle(menu, cx)))
    }

    fn chip(&self, id: &'static str, on: bool, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let hover = t.hov;
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_expanded(on)
            .flex()
            .flex_none()
            .max_w_full()
            .items_center()
            .gap(px(5.))
            .px(px(7.))
            .py(px(3.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(on, |c| c.bg(t.sel).text_color(t.t1))
            .when(!on, |c| c.hover(move |s| s.bg(hover)))
    }

    fn bar(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let branch = match self.new_tree() {
            Some(branch) => Some(format!("{branch} · new worktree")),
            None if self.gone.as_ref() == Some(&self.cwd) => Some(format!("{} · gone", folder(&self.cwd))),
            None => self.here().map(|e| if e.branch.is_empty() { e.name.clone() } else { e.branch.clone() }),
        };
        let updown = || icon!("updown", t.t3).size(px(11.));
        let checkout = div()
            .flex()
            .gap(px(4.))
            .min_w_0()
            .child(folder(&self.project))
            .when_some(branch.filter(|_| !self.koala), |d, b| d.child(div().text_color(t.t3).child("/")).child(div().min_w_0().truncate().child(b)));
        let ready = !self.blank();
        // On more lines where one has no room for them; what sends stays beside them.
        let chips = div()
            .flex()
            .flex_wrap()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .when(self.project.is_empty(), |bar| {
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(7.))
                        .text_color(t.t3)
                        .child(icon!("folder", t.t3).size(px(13.)))
                        .child("No folder"),
                )
            })
            .when(!self.project.is_empty(), |bar| bar.child(
                self.chip("chip-checkout", self.places.is_some(), cx)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_places(window, cx)))
                    .child(icon!("folder", t.t2).size(px(13.)))
                    .child(checkout)
                    .when(!self.koala, |c| c.child(updown())),
            ))
            .when(!self.koala && !self.project.is_empty(), |bar| bar.child(self.workflow_chip(cx)))
            .child(div().flex_1())
            .when(self.factory.picked.is_none() || self.takes_agent(), |bar| bar.child(
                self.menu_chip("chip-agent", Menu::Agent, cx)
                    .child(agent_icon(&self.agent, 14., t))
                    .child(self.agent.clone())
                    .child(updown()),
            )
            .child(self.menu_chip("chip-model", Menu::Model, cx).child(model_label(&self.model)).child(updown()))
            .child(self.menu_chip("chip-effort", Menu::Effort, cx).child(effort_label(&self.effort)).child(updown())))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(7.))
                    .child(icon!("laptop", t.t2).size(px(13.)))
                    .child(mallee::places::this_host()),
            );
        div()
            .flex()
            .flex_none()
            .items_center()
            .min_h(px(36.))
            .py(px(5.))
            .border_t_1()
            .border_color(t.line)
            .pl(px(14.))
            .pr(px(10.))
            .gap(px(4.))
            .text_size(px(13.))
            .text_color(t.t2)
            .child(chips)
            .child(if self.factory.picked.is_some() { self.start_button(t, cx) } else {
                div()
                    .id("new-send")
                    .debug_selector(|| "new-send".into())
                    .role(Role::Button)
                    .aria_label(if self.koala { "Start koala" } else { "Start the agent" })
                    .ml(px(4.))
                    .flex_none()
                    .size(px(24.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(if ready && self.starting.is_none() { t.pri } else { t.sel })
                    .child(icon!("send", if ready { t.on_pri } else { t.t3 }).size(px(14.)))
                    .on_click(cx.listener(|this, _, _, cx| this.send(cx)))
            })
    }

    fn menu(&self, menu: Menu, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let title = match menu {
            Menu::Workflow => "Factory",
            Menu::Agent => "Agent",
            Menu::Model => "Model",
            Menu::Effort => "Effort",
        };
        let options = self.options(menu);
        let (current, at) = (self.chosen(menu), self.at(menu, &options));
        let pop = div()
            .debug_selector(|| "new-menu".into())
            .absolute()
            .bottom_full()
            .mb(px(8.))
            .w(px(300.))
            .p(px(6.))
            .rounded(px(12.))
            .bg(t.pop)
            .border_1()
            .border_color(t.line2)
            .shadow_lg()
            .text_size(px(13.5))
            .text_color(t.t1)
            .child(div().px(px(10.)).pt(px(8.)).pb(px(4.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.t3).child(title));
        let pop = if menu == Menu::Workflow { pop.left(px(14.)) } else { pop.right(px(10.)) };
        if options.is_empty() {
            let why = match menu {
                Menu::Agent if self.agents.is_none() => "Looking for agents…",
                Menu::Agent => "No agent is installed here",
                _ => "Reading…",
            };
            return pop.child(div().px(px(10.)).h(px(30.)).flex().items_center().text_color(t.t3).child(why));
        }
        let hover = t.hov;
        pop.children(options.into_iter().enumerate().map(|(i, (value, words))| {
            let on = value == current;
            let pick = value.clone();
            div()
                .id(("new-option", i))
                .debug_selector({
                    let words = words.clone();
                    move || format!("option-{words}")
                })
                .role(Role::MenuItem)
                .aria_selected(on)
                .h(px(30.))
                .px(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .when(i == at, |r| r.bg(t.sel))
                .when(i != at, |r| r.hover(move |s| s.bg(hover)))
                .when(menu == Menu::Agent, |r| r.child(agent_icon(&value, 14., t)))
                .child(div().flex_1().min_w_0().truncate().child(words))
                .when(on, |r| r.child(div().text_size(px(12.)).text_color(t.t2).child("✓")))
                .on_click(cx.listener(move |this, _, _, cx| this.choose(menu, pick.clone(), cx)))
        }))
    }
}

enum Tree {
    Made(Made),
    /// The branch was taken since it was named.
    There(Worktree),
}

/// The worktree to start `agent` in. What can be known to stop the agent is asked before anything is made.
fn place(spec: &WorktreeSpec, agent: &str) -> Result<Tree, String> {
    mallee::mux::missing()?;
    if !mallee::agents::found(agent)? {
        return Err(format!("{agent} is not installed here"));
    }
    match alone::worktree_names(&spec.checkout).into_iter().find(|w| w.branch == spec.branch) {
        Some(there) => Ok(Tree::There(there)),
        None => removal::make(spec).map(Tree::Made),
    }
}

fn folder(path: &str) -> String {
    Path::new(path).file_name().map_or(String::new(), |n| n.to_string_lossy().into())
}

impl Field for NewThread {
    fn input(&self) -> &Input {
        &self.draft
    }
    fn input_mut(&mut self) -> &mut Input {
        &mut self.draft
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.focus
    }
    fn editable(&self) -> bool {
        self.menu.is_none() && self.places.is_none()
    }
    fn clicked(&mut self) {
        self.menu = None;
    }
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        self.notice = None;
        // Notes, frames, pull requests and workflows are a project's.
        if !self.project.is_empty() {
            self.attach_edited(cx);
            self.read_run(cx);
        }
        cx.notify();
    }
}

impl Attaching for NewThread {
    fn attach(&self) -> &Attach {
        &self.attach
    }
    fn attach_mut(&mut self) -> &mut Attach {
        &mut self.attach
    }
    fn checkout(&self) -> PathBuf {
        PathBuf::from(&self.cwd)
    }
    fn attached_changed(&mut self, cx: &mut Context<Self>) {
        self.read_run(cx);
    }
}

impl Render for NewThread {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.focus_on_open) {
            window.focus(&self.focus, cx);
        }
        let t = cx.global::<Theme>().clone();
        let initial = crate::thread::initial();
        let who = if self.koala { "koala".to_owned() } else if self.factory.picked.is_some() { "the run".into() } else { self.agent.clone() };
        let first = self.project.is_empty();
        let hint = match first {
            // A run's page has no composer.
            _ if self.starting.is_some() && self.factory.picked.is_some() => "What you write now stays here, for another thread".to_owned(),
            _ if self.starting.is_some() => "What you write now waits in the thread's composer".to_owned(),
            true => "⏎ asks koala, who can work without a folder".to_owned(),
            false => format!("@ attaches a note, design frame or PR · ⏎ starts {who}"),
        };
        let ask = if first { " What are we working on?".to_owned() } else { format!(" Tell {who} what to do…") };
        let person = div()
            .absolute()
            .left(px(-40.))
            .top_0()
            .size(px(22.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(0x5e6ad2))
            .text_color(rgb(0xffffff))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(10.))
            .line_height(px(12.))
            .child(initial);
        let column = div()
            .w_full()
            .max_w(px(720.))
            .min_w_0()
            .child(
                div()
                    .relative()
                    .mt(px(6.))
                    .child(person)
                    .children(self.sent.as_ref().map(|said| div().pb(px(14.)).child(said.clone().sent())))
                    .when_some(self.starting.as_ref(), |d, _| {
                        d.child(
                            div()
                                .pb(px(14.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(14.))
                                .text_color(t.t2)
                                .when(self.factory.picked.is_none(), |d| d.child(agent_icon(&self.agent, 18., &t)))
                                .child(match &self.tree {
                                    _ if self.factory.picked.is_some() => "Starting the run…".to_owned(),
                                    Some(branch) => format!("Making a worktree for {branch}…"),
                                    None => format!("Starting {}…", self.agent),
                                }),
                        )
                    })
                    .children(self.attached(&t, cx))
                    .child(self.field(ask, 23., &t, cx)),
            )
            .child(div().mt(px(16.)).text_size(px(12.)).line_height(px(16.)).text_color(t.t3).child(hint))
            .children(self.attach_menu(&t, cx))
            .children(self.workflow(&t, cx))
            .when_some(self.notice.clone(), |d, why| {
                d.child(div().debug_selector(|| "new-notice".into()).mt(px(14.)).text_size(px(14.)).text_color(t.t2).child(why))
            });
        let welcome = first.then(|| {
            let page = div().id("welcome").flex_1().min_h_0().overflow_y_scroll().flex().justify_center().px(px(52.));
            page.child(self.welcome(window, cx))
        });
        let page = div()
            .id("new-page")
            .when(!first, |page| page.flex_1().min_h_0().overflow_y_scroll().pt(px(30.)))
            .when(first, |page| page.flex_none().pt(px(8.)).pb(px(10.)))
            .flex()
            .justify_center()
            .px(px(52.))
            .text_size(prose(16., cx))
            .line_height(prose(23., cx))
            .child(column);
        // Under the open list, over what takes the next click away from the page and the bar. One in the sidebar or the
        // panel closes the list too: it would hold on to the keyboard.
        let shade = || self.places.is_some().then(|| div().absolute().inset_0().occlude());
        let root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .font_family(".SystemUIFont")
            .text_color(t.t1)
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(|v, _: &crate::Next, _, cx| v.tab(1, cx)))
            .on_action(cx.listener(|v, _: &crate::Previous, _, cx| v.tab(-1, cx)))
            .children(welcome)
            .child(page)
            .children(shade())
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(self.bar(cx))
                    .children(self.menu.map(|m| self.menu(m, cx)))
                    .children(shade())
                    .children(self.places.clone().map(|places| {
                        let list = div().absolute().left(px(14.)).right(px(8.)).bottom_full().mb(px(8.)).max_h(window.viewport_size().height - px(130.));
                        list.flex().flex_col().items_start().child(
                            div()
                                .max_w_full()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .on_mouse_down_out(cx.listener(|v, _, window, cx| v.close_places(window, cx)))
                                .child(places),
                        )
                    })),
            );
        self.bind_field(root, cx)
    }
}

impl Shell {
    /// Opens a new thread in the sidebar's project (koala's, on that project), at the selected thread's
    /// checkout when it is there, with `words` already written.
    pub(crate) fn open_new_thread(&mut self, koala: bool, words: &str, cx: &mut Context<Self>) {
        // With no project at all, the first page: open a folder, or ask koala.
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        (self.machines, self.page, self.resume.account) = (None, None, None);
        // The worktree the list is narrowed to, if it is here.
        let only = self.worktree_filter().filter(|k| !koala && k.machine.is_empty()).map(|k| k.path.clone());
        let cwd = only.clone().unwrap_or_else(|| {
            let there = self.thread().filter(|t| t.project == Some(self.project) && t.remote.is_none());
            there.map_or(root.clone(), |t| t.head.cwd.clone())
        });
        self.leave_designs(cx);
        self.leave_new_thread(cx);
        // The one written on last.
        let kept = self.kept_new.iter().rposition(|page| {
            let page = page.read(cx);
            words.is_empty() && page.koala == koala && page.project == root && only.as_ref().is_none_or(|at| *at == page.cwd && page.new_tree().is_none())
        });
        let again = kept.is_some();
        let view = kept.map(|i| self.kept_new.remove(i));
        let view = view.unwrap_or_else(|| Self::new_page(koala, &root, &cwd, words, cx));
        view.update(cx, |v, cx| {
            (v.focus_on_open, v.places) = (true, None);
            // Kept since: its worktrees may be others now, and its workflow set up.
            if again {
                v.read_trees(cx);
                v.factory.shown = None;
                v.read_run(cx);
            }
        });
        if let Some(agents) = self.agents.clone() {
            let accounts = self.accounts.clone();
            view.update(cx, |v, cx| v.set_agents(agents, accounts, cx));
        }
        if self.agents.is_none() || self.project().is_none() {
            self.read_agents(cx);
        }
        self.new_thread = Some(view);
        self.place_new(cx);
        self.selected = None;
        cx.notify();
    }

    fn new_page(koala: bool, root: &str, cwd: &str, words: &str, cx: &mut Context<Self>) -> Entity<NewThread> {
        let view = cx.new(|cx| NewThread::new(koala, root, cwd, words, cx));
        cx.subscribe(&view, |shell, view, _: &Started, cx| {
            if shell.new_thread.as_ref() == Some(&view) {
                shell.follow_new_thread(cx);
            } else if view.read(cx).blank() {
                shell.kept_new.retain(|kept| *kept != view);
            } else {
                shell.hand_over(cx);
            }
        })
        .detach();
        cx.subscribe(&view, |shell, view, event: &factory::Event, cx| shell.run_started(&view, event, cx)).detach();
        cx.subscribe(&view, |shell, _, _: &Trees, cx| shell.place_new(cx)).detach();
        view
    }

    /// The pages that had words on them when the app last ended, for when New thread is opened there again; and
    /// from now on all of them written down as they change.
    pub(crate) fn restore_new_threads(&mut self, cx: &mut Context<Self>) {
        if !crate::compose::keeps_words() {
            return;
        }
        let was: Vec<drafts::NewThread> = drafts::kept(&drafts::new_threads());
        for page in &was {
            let view = Self::new_page(page.koala, &page.project, &page.cwd, &page.text, cx);
            view.update(cx, |v, cx| {
                v.draft.buf.attached.clone_from(&page.attached);
                v.tree.clone_from(&page.tree);
                if page.workflow.is_some() {
                    v.pick_workflow(page.workflow.clone(), cx);
                }
            });
            self.kept_new.push(view);
        }
        let write = cx.spawn(async move |this, cx| {
            while this.update(cx, |shell, cx| shell.keep_new_threads(cx)).is_ok() {
                cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            }
        });
        self.new_written = (was, Some(write));
        cx.on_app_quit(|shell, cx| {
            for page in shell.kept_new.iter().chain(&shell.new_thread) {
                page.read(cx).call.off();
            }
            shell.keep_new_threads(cx);
            async {}
        })
        .detach();
    }

    fn keep_new_threads(&mut self, cx: &mut Context<Self>) {
        let pages = self.kept_new.iter().chain(&self.new_thread);
        let now: Vec<_> = pages.filter_map(|page| page.read(cx).unsent(cx)).collect();
        if now == self.new_written.0 {
            return;
        }
        let written = drafts::keep(&drafts::new_threads(), &now);
        self.new_written.0 = now;
        if let (Err(why), Some(page)) = (written, &self.new_thread) {
            page.update(cx, |v, cx| {
                v.notice = Some(format!("Your unsent words can't be kept for a restart: {why}"));
                cx.notify();
            });
        }
    }

    /// Every agent, its models and accounts, read again unless they are being read; and again every few seconds
    /// while there is no project, for one installed or signed in meanwhile.
    pub(crate) fn read_agents(&mut self, cx: &mut Context<Self>) {
        if self.agents_read.is_some() {
            return;
        }
        let known = self.agents.is_some();
        let (send, found) = async_channel::unbounded();
        cx.background_spawn(async move {
            let report = |list| drop(send.send_blocking((list, accounts::all(&accounts::builtin()))));
            // The first time, those known without asking any come first; each installed one's own list replaces them
            // as it answers.
            if known { report(mallee::agents::all()) } else { mallee::agents::discover(report) }
        })
        .detach();
        self.agents_read = Some(cx.spawn(async move |this, cx| {
            loop {
                let (list, accounts) = match found.recv().await {
                    Ok(read) => read,
                    Err(_) if this.read_with(cx, |s, _| s.project().is_none()).unwrap_or(false) => {
                        cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                        cx.background_spawn(async { (mallee::agents::all(), accounts::all(&accounts::builtin())) }).await
                    }
                    Err(_) => break,
                };
                let agents = Arc::new(list);
                let alive = this.update(cx, |shell, cx| {
                    shell.agents = Some(agents.clone());
                    shell.accounts.clone_from(&accounts);
                    if let Some(crate::relay::Page::Factory(page)) = &shell.page {
                        page.update(cx, |v, cx| v.set_agents(agents.clone(), cx));
                    }
                    if let Some(view) = &shell.new_thread {
                        view.update(cx, |v, cx| v.set_agents(agents, accounts, cx));
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
            this.update(cx, |shell, _| shell.agents_read = None).ok();
        }));
    }

    /// A thread listed with its transcript has its first message, whether it was opened or not: the page it was
    /// written on, left with more words on it, never gives that back.
    pub(crate) fn settle_new_threads(&self, cx: &mut Context<Self>) {
        let Some(data) = &self.data else { return };
        for page in &self.kept_new {
            let Some(pane) = page.read(cx).pane.clone() else { continue };
            let mut took = false;
            data.each(&mut |t| took |= t.head.pane == pane && t.conversation().is_some());
            if took {
                page.update(cx, |v, _| v.sent = None);
            }
        }
    }

    /// Closes the new thread page, keeping one with words on it.
    pub(crate) fn leave_new_thread(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.new_thread.take()
            && !page.read(cx).blank()
        {
            self.kept_new.push(page);
        }
    }

    /// Where there is nothing to open, a project with no threads or koala before its first, a composer to start it.
    pub(crate) fn offer_new_thread(&mut self, cx: &mut Context<Self>) {
        let Some(data) = &self.data else { return };
        let koala = self.selected == Some(data.koala.key());
        if !self.in_designs && self.document.is_none() && (koala || self.selected.is_none()) {
            // Behind Machines or the relay's page, when one is open: a reading of the sidebar must not close it.
            let (machines, page, account) = (self.machines.take(), self.page.take(), self.resume.account.take());
            self.open_new_thread(koala, "", cx);
            (self.machines, self.page, self.resume.account) = (machines, page, account);
            if let Some(page) = &self.new_thread {
                page.update(cx, |v, _| v.offered = true);
            }
        }
    }

    /// The new thread's agent once the sidebar lists it: selected, and the new thread page closed, with what
    /// could not be sent in its composer. An offered page also gives way to a thread that turns up, while
    /// nothing is written on it and its list is not open: the keys meant for that would go to the thread. True while the page stays up.
    pub(crate) fn follow_new_thread(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.new_thread.clone() else { return false };
        let Some(data) = &self.data else { return true };
        // Its thread may turn up while Notes, Machines or the relay's page is open: it is selected behind it,
        // not shown over it.
        let (in_notes, over) = (self.in_notes, self.page.clone());
        if let Some(pane) = page.read(cx).pane.clone() {
            // Its row goes by its transcript once it has one.
            let listed = |t: &crate::Thread| t.head.pane == pane;
            let found = data.projects.iter().enumerate().find_map(|(i, p)| Some((i, p.threads.iter().find(|t| listed(t))?.key())));
            let found = found.or_else(|| listed(&data.koala).then(|| (self.project, data.koala.key())));
            let Some((project, key)) = found else { return true };
            self.project = project;
            // Picked elsewhere than the worktree the list is narrowed to: it would open and not be listed.
            let (koala, made, cwd) = page.read_with(cx, |v, _| (v.koala, v.made, v.cwd.clone()));
            if !koala && !self.in_filter(&cwd) {
                self.show_worktree(None, cx);
            }
            if made && let Some(root) = self.project().map(|p| p.root.clone()) {
                self.reread_worktrees(&root, false, cx);
            }
            let machines = self.machines.take();
            self.select(key, cx);
            (self.in_notes, self.machines, self.page) = (in_notes, machines, over);
            if let Some(doc) = &self.document {
                doc.update(cx, |v, _| v.compose.focus_on_open = true);
            }
            return false;
        }
        let v = page.read(cx);
        if v.project.is_empty() {
            // A project turned up: its threads take the first page's place, unless words are on it.
            return self.project().is_none() || !v.blank();
        }
        if v.offered && v.blank() && v.places.is_none() {
            let koala = Some(&data.koala).filter(|k| k.conversation().is_some() || k.pane.is_some());
            let there = if v.koala { koala } else { self.project().and_then(|p| p.threads.first()) };
            if let Some(key) = there.map(crate::Thread::key) {
                let (machines, account) = (self.machines.take(), self.resume.account.take());
                self.select(key, cx);
                (self.in_notes, self.machines, self.page, self.resume.account) = (in_notes, machines, over, account);
                return false;
            }
        }
        true
    }

    /// What was written on the page that started the open thread, given to its composer, with what the page said.
    pub(crate) fn hand_over(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.document.clone() else { return };
        let pane = doc.read(cx).compose.head.pane.clone();
        let Some(i) = self.kept_new.iter().position(|p| p.read(cx).pane.as_ref() == Some(&pane)) else { return };
        let page = self.kept_new.remove(i);
        let (draft, notice) = page.update(cx, |v, _| (std::mem::take(&mut v.draft), v.notice.take()));
        doc.update(cx, |v, cx| {
            v.compose.draft.put_before(draft.buf.clone());
            if let Some(why) = notice {
                v.notice(why, cx);
            }
        });
    }

    pub(crate) fn new_thread_view(&self) -> Option<&Entity<NewThread>> {
        self.new_thread.as_ref().filter(|_| !self.in_notes && self.machines.is_none() && self.page.is_none())
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl Shell {
    /// `MALLEE_DESKTOP_NEW=new|picker|checkout|attach|koala|empty|record`: opens New thread with the frame's
    /// words and the named menu, or koala or the first project with no threads as a click does, then saves `MALLEE_DESKTOP_SHOT`. `record` (with `MALLEE_DESKTOP_FRAMES=<dir>`, a frame every
    /// 100 ms) goes ⌘K → ⌘⏎ → agent, model and effort → more words → ⏎, then on the new thread queues two
    /// messages with ⌥⏎ while it works and takes one back.
    pub(crate) fn proof_new(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(step) = std::env::var("MALLEE_DESKTOP_NEW") else { return false };
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        const WORDS: &str = "Add a Machines pane to Settings: list each machine with its SSH target, folder map and mallee version, and a Check button.";
        let shot = std::env::var_os("MALLEE_DESKTOP_SHOT").unwrap();
        let frames = std::env::var_os("MALLEE_DESKTOP_FRAMES").map(PathBuf::from);
        cx.spawn(async move |_, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(std::time::Duration::from_millis(ms));
            let window = cx.update(|cx| cx.windows()[0]);
            let shell = window.downcast::<Shell>().expect("shell");
            let mut n = 0;
            let mut save = |cx: &mut gpui::AsyncApp, path: Option<PathBuf>| {
                let path = path.or_else(|| frames.as_ref().map(|dir| dir.join(format!("frame-{n:04}.png"))));
                n += 1;
                window
                    .update(cx, |_, w, cx| {
                        w.draw(cx).clear(cx);
                        if let Some(path) = path {
                            w.render_to_image().expect("render").save(path).expect("save");
                        }
                    })
                    .ok();
            };
            let key = |cx: &mut gpui::AsyncApp, key: &str| {
                let stroke = gpui::Keystroke::parse_with_os(key, cx.update(|cx| cx.platform_info().os));
                window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke.expect("key"), cx)).ok();
            };
            let new = |cx: &mut gpui::AsyncApp| shell.read_with(cx, |s, _| s.new_thread.clone()).ok().flatten();
            wait(2500).await;
            if step == "koala" || step == "empty" {
                shell
                    .update(cx, |s, _, cx| {
                        let data = s.data.as_ref().expect("read");
                        let koala = data.koala.key();
                        let empty = data.projects.iter().position(|p| p.threads.is_empty());
                        if step == "koala" {
                            return s.select(koala, cx);
                        }
                        s.project = empty.expect("a project with no threads");
                        s.selected = None;
                        s.open_selected(cx);
                    })
                    .ok();
                wait(9000).await;
                save(cx, Some(PathBuf::from(shot)));
                return cx.update(|cx| cx.quit());
            }
            if step != "record" {
                shell.update(cx, |s, _, cx| s.open_new_thread(false, WORDS, cx)).ok();
                wait(1500).await;
                let view = new(cx).expect("new thread");
                view.update(cx, |v, cx| v.choose(Menu::Effort, "high".into(), cx));
                match step.as_str() {
                    "picker" => view.update(cx, |v, cx| v.toggle(Menu::Agent, cx)),
                    "checkout" => drop(window.update(cx, |_, w, cx| view.update(cx, |v, cx| v.toggle_places(w, cx)))),
                    "attach" => {
                        for k in ["space", "@", "m"] {
                            key(cx, k);
                            wait(150).await;
                        }
                    }
                    _ => {}
                }
                wait(2500).await;
                save(cx, Some(PathBuf::from(shot)));
                return cx.update(|cx| cx.quit());
            }
            let mut pause = async |cx: &mut gpui::AsyncApp, frames: usize| {
                for _ in 0..frames {
                    wait(100).await;
                    save(cx, None);
                }
            };
            pause(cx, 5).await;
            shell.update(cx, |s, w, cx| s.toggle_palette(w, cx)).ok();
            pause(cx, 4).await;
            for c in "Add a Machines pane".chars() {
                key(cx, &if c == ' ' { "space".into() } else { c.to_string() });
                pause(cx, 1).await;
            }
            pause(cx, 8).await;
            key(cx, "cmd-enter");
            pause(cx, 8).await;
            let view = new(cx).expect("new thread");
            for (menu, value) in [(Menu::Agent, "claude"), (Menu::Model, "opus"), (Menu::Effort, "high")] {
                view.update(cx, |v, cx| v.toggle(menu, cx));
                pause(cx, 10).await;
                view.update(cx, |v, cx| v.choose(menu, value.into(), cx));
                pause(cx, 5).await;
            }
            for c in " to Settings, with a Check button".chars() {
                key(cx, &if c == ' ' { "space".into() } else { c.to_string() });
                pause(cx, 1).await;
            }
            pause(cx, 8).await;
            key(cx, "enter");
            // Started, then the sidebar lists it and its thread opens.
            for _ in 0..200 {
                pause(cx, 1).await;
                if new(cx).is_none() {
                    break;
                }
            }
            pause(cx, 30).await;
            for words in ["Then run the settings tests", "And open a pull request"] {
                for c in words.chars() {
                    key(cx, &if c == ' ' { "space".into() } else { c.to_string() });
                    pause(cx, 1).await;
                }
                pause(cx, 4).await;
                key(cx, "alt-enter");
                pause(cx, 8).await;
            }
            pause(cx, 12).await;
            let doc = shell.read_with(cx, |s, _| s.document.clone()).ok().flatten();
            if let Some(doc) = doc {
                doc.update(cx, |v, cx| v.unqueue(1, cx));
            }
            pause(cx, 300).await;
            save(cx, Some(PathBuf::from(shot)));
            cx.update(|cx| cx.quit());
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests;
