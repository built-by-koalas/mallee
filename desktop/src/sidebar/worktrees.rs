//! The worktree filter: the picker over a project's worktrees on every machine, the chip that says which one the
//! list shows, and that worktree's threads. New thread's checkout chip opens the same picker over those here. Kept for this window only; `mallee::worktrees` works out what is where.
use super::{Listed, button, disclosure, meta, menu, row};
use crate::{
    Project, Shell, Theme,
    catalog::{State, Thread},
    compose::input::{Field, Input},
    icons::{agent_icon, state_glyph},
    machines::{At, placed, tilde},
};
use gpui::{
    AnyElement, Context, Div, Entity, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, Pixels, Role, ScrollHandle,
    Stateful, Window, anchored, deferred, div, prelude::*, px,
};
use mallee::{
    alone,
    branch::{self, NewWorktreeContext},
    impact::Preview,
    places::{Machine, host_label},
    removal,
    worktrees::{self, Agent, Entry, Key},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Default)]
pub(crate) struct Worktrees {
    /// By the project's root, once its worktrees were asked for.
    projects: HashMap<String, Places>,
    picker: Option<(Pixels, Entity<Picker>)>,
}

#[derive(Default)]
struct Places {
    /// This machine by an empty name, and the others as each last answered.
    machines: Vec<Machine>,
    agents: Vec<Agent>,
    filter: Option<Filter>,
    /// What the list was narrowed to until it was deleted: said in the chip's place until the next pick.
    gone: Option<String>,
    /// Which reading this is: what an earlier one still says is dropped.
    read: u64,
}

impl Worktrees {
    /// ssh reaches these machines again: that they did not answer no longer holds, whoever asked them.
    pub fn came_back(&mut self, back: &[String]) {
        for m in self.projects.values_mut().flat_map(|at| &mut at.machines) {
            if m.answers == Some(false) && back.contains(&m.name) {
                m.answers = None;
            }
        }
    }
}

impl Places {
    fn entries(&self) -> Vec<Entry> {
        worktrees::entries(&self.machines, &self.agents)
    }

    fn live(&self) -> usize {
        self.agents.iter().filter(|a| a.live).count()
    }

    /// A machine's answer. One that did not answer, or whose mallee could not say them, keeps the worktrees it last had.
    fn hear(&mut self, mut m: Machine) {
        let Some(old) = self.machines.iter_mut().find(|o| o.name == m.name) else { return self.machines.push(m) };
        let said = m.answers == Some(true) && (!m.worktrees.is_empty() || m.detail.is_empty() || m.detail == alone::NOT_THERE);
        if !said && !m.name.is_empty() {
            m.worktrees = std::mem::take(&mut old.worktrees);
        }
        *old = m;
    }

    /// The filter under the name its worktree has now, or none once that is gone.
    fn follow(&mut self) {
        let Some(f) = self.filter.take() else { return };
        match self.entries().into_iter().find(|e| e.key == f.key) {
            Some(e) => self.filter = Some(Filter { name: e.name, branch: e.branch, ..f }),
            None => self.gone = Some(called(&f.name, &f.branch).0.to_owned()),
        }
    }
}

pub(super) struct Filter {
    pub key: Key,
    pub name: String,
    branch: String,
    /// The chip's, so that Escape right after a pick clears it.
    focus: FocusHandle,
}

/// A worktree's name and its branch, or the branch alone where its folder's name only says that again.
fn called<'a>(name: &'a str, branch: &'a str) -> (&'a str, &'a str) {
    let same = !branch.is_empty() && (name == branch || name.ends_with(&format!(".{}", alone::worktree_name(branch))));
    if same { (branch, "") } else { (name, branch) }
}

/// Each thread's own, whatever its machine.
fn id(t: &Thread) -> String {
    format!("{:?}", t.key())
}

/// The worktree a thread is in. One here has had its links looked up as the catalog was read: `Key::of` would look up
/// every thread's again, on the window's thread.
fn place(machine: &str, folder: &str, places: &[Machine]) -> Key {
    if !machine.is_empty() {
        return Key::of(machine, folder, places);
    }
    let here = places.iter().filter(|m| m.name.is_empty()).flat_map(|m| &m.worktrees);
    let around = here.filter(|w| !w.path.contains("/.claude/worktrees/") && Path::new(folder).starts_with(&w.path));
    let path = around.max_by_key(|w| w.path.len()).map_or(folder, |w| &w.path);
    Key { machine: String::new(), path: path.to_owned() }
}

/// The project's threads and subs, and koala's subs that work in it.
fn agents(koala: &Thread, threads: &[Thread], project: usize, places: &[Machine]) -> Vec<Agent> {
    fn add(t: &Thread, parent: Option<&str>, inside: bool, project: usize, places: &[Machine], out: &mut Vec<Agent>) {
        let inside = inside || t.project == Some(project);
        let id = id(t);
        if inside {
            out.push(Agent {
                id: id.clone(),
                parent: parent.map(str::to_owned),
                agent: t.head.agent.clone(),
                at: place(t.remote.as_ref().map_or("", |r| &r.machine), &t.head.cwd, places),
                state: t.state,
                // A run has no terminal of its own, and may ask for one of its steps.
                live: t.pane.is_some() || crate::factory::is_run(t) && matches!(t.state, State::Working | State::Waiting),
            });
        }
        for sub in &t.subs {
            add(sub, Some(&id), inside, project, places, out);
        }
    }
    let mut out = vec![];
    for t in threads {
        add(t, None, true, project, places, &mut out);
    }
    let top = id(koala);
    for t in &koala.subs {
        add(t, Some(&top), false, project, places, &mut out);
    }
    out
}

impl Shell {
    fn places(&self, project: &Project) -> Option<&Places> {
        self.worktrees.projects.get(&project.root)
    }

    fn filter_of(&self, project: &Project) -> Option<&Filter> {
        self.places(project)?.filter.as_ref()
    }

    /// The worktree the open project's list is narrowed to.
    pub(crate) fn worktree_filter(&self) -> Option<&Key> {
        Some(&self.filter_of(self.project()?)?.key)
    }

    /// The open project's worktrees, as far as they were read.
    pub(crate) fn worktree_entries(&self) -> Vec<Entry> {
        self.project().and_then(|p| self.places(p)).map(Places::entries).unwrap_or_default()
    }

    /// The worktrees New thread can start in, those with agents first.
    pub(crate) fn place_new(&self, cx: &mut Context<Self>) {
        let (Some(data), Some(page)) = (&self.data, &self.new_thread) else { return };
        page.update(cx, |v, cx| {
            let Some(i) = data.projects.iter().position(|p| p.root == v.project) else { return };
            let here = [Machine { worktrees: v.trees.clone(), ..Default::default() }];
            v.set_entries(worktrees::entries(&here, &agents(&data.koala, &data.projects[i].threads, i, &here)), cx);
        });
    }

    /// The agents placed again, after each reading of the threads or the worktrees.
    pub(crate) fn place_agents(&mut self, cx: &mut Context<Self>) {
        self.place_new(cx);
        let Some(data) = &self.data else { return };
        for (i, p) in data.projects.iter().enumerate() {
            if let Some(at) = self.worktrees.projects.get_mut(&p.root) {
                for m in at.machines.iter_mut().filter(|m| !m.name.is_empty()) {
                    m.answers = self.there.answers(&p.root, m);
                }
                at.agents = agents(&data.koala, &p.threads, i, &at.machines);
                at.agents.extend(placed(&self.there, &p.root, &at.machines));
            }
        }
        let Some((_, picker)) = &self.worktrees.picker else { return };
        picker.update(cx, |p, cx| {
            if let Some(at) = self.worktrees.projects.get(&p.root) {
                p.set(at.entries(), at.live(), cx);
            }
        });
    }

    /// Reads the open project's worktrees here and, if `everywhere`, asks every machine; each shows as it answers.
    fn read_worktrees(&mut self, everywhere: bool, cx: &mut Context<Self>) {
        if let Some(root) = self.project().map(|p| p.root.clone()) {
            self.read_worktrees_of(root, everywhere, cx);
        }
    }

    fn read_worktrees_of(&mut self, root: String, everywhere: bool, cx: &mut Context<Self>) {
        let at = self.worktrees.projects.entry(root.clone()).or_default();
        at.read += 1;
        let read = at.read;
        let (tx, rx) = async_channel::unbounded();
        // Threads of their own: git and ssh can take long, and the app's few are for quick work.
        let (dir, said) = (root.clone(), tx.clone());
        std::thread::spawn(move || drop(said.try_send(Machine { worktrees: alone::worktree_names(&dir), ..Default::default() })));
        if everywhere {
            let dir = root.clone();
            std::thread::spawn(move || alone::each_machine(&dir, false, |_, m| drop(tx.try_send(m))));
        } else {
            drop(tx);
        }
        cx.spawn(async move |this, cx| {
            let mut heard = HashSet::new();
            while let Ok(m) = rx.recv().await {
                heard.insert(m.name.clone());
                if !this.update(cx, |s, cx| s.hear_worktrees(&root, read, |at| at.hear(m), cx)).unwrap_or(false) {
                    return;
                }
            }
            // Machines forgotten since.
            if everywhere {
                this.update(cx, |s, cx| s.hear_worktrees(&root, read, |at| at.machines.retain(|m| heard.contains(&m.name)), cx)).ok();
            }
        })
        .detach();
    }

    /// False once a later reading took over.
    fn hear_worktrees(&mut self, root: &str, read: u64, hear: impl FnOnce(&mut Places), cx: &mut Context<Self>) -> bool {
        let Some(at) = self.worktrees.projects.get_mut(root).filter(|at| at.read == read) else { return false };
        hear(at);
        at.follow();
        self.place_agents(cx);
        self.refresh_palette(cx);
        cx.notify();
        true
    }

    /// One was made in this project, here or on a machine: ⌘K, which reads them once, has it too.
    pub(crate) fn reread_worktrees(&mut self, root: &str, everywhere: bool, cx: &mut Context<Self>) {
        if self.worktrees.projects.contains_key(root) {
            self.read_worktrees_of(root.to_owned(), everywhere, cx);
        }
    }

    /// After each reading of the threads: the folder the list is narrowed to may have been deleted since.
    pub(crate) fn check_filter(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(path) = self.worktree_filter().filter(|k| k.machine.is_empty()).map(|k| k.path.clone()) else { return };
        let gone = cx.background_spawn(async move { (!Path::new(&path).is_dir()).then_some(path) });
        cx.spawn(async move |this, cx| {
            let Some(path) = gone.await else { return };
            this.update(cx, |s, cx| {
                let Some(at) = s.worktrees.projects.get_mut(&root) else { return };
                // Git goes on listing a folder that was deleted without it.
                for m in at.machines.iter_mut().filter(|m| m.name.is_empty()) {
                    m.worktrees.retain(|w| w.path != path);
                }
                at.follow();
                s.place_agents(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The open project's list narrowed to the worktree in this folder, with no machine asked.
    #[cfg(test)]
    pub(crate) fn narrow(&mut self, path: &str, cx: &mut Context<Self>) {
        let root = self.project().unwrap().root.clone();
        let here = Machine { worktrees: alone::worktree_names(&root), ..Default::default() };
        self.worktrees.projects.entry(root).or_default().hear(here);
        self.place_agents(cx);
        self.show_worktree(Some(Key { machine: String::new(), path: path.into() }), cx);
        assert!(self.worktree_filter().is_some());
    }

    /// Whether the open project's list shows a thread in this folder here.
    pub(crate) fn in_filter(&self, cwd: &str) -> bool {
        let Some(at) = self.project().and_then(|p| self.places(p)) else { return true };
        at.filter.as_ref().is_none_or(|f| f.key == place("", cwd, &at.machines))
    }

    /// For ⌘K, which finds worktrees by name or branch: read once, then as the picker last heard them.
    pub(crate) fn worktrees_for_palette(&mut self, cx: &mut Context<Self>) {
        if self.project().is_some_and(|p| self.places(p).is_none()) {
            // Tests that open it have no home of their own: they must not reach the person's machines.
            self.read_worktrees(!cfg!(test), cx);
        }
    }

    pub(crate) fn toggle_worktrees(&mut self, y: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menus(cx);
        if self.worktrees.picker.take().is_some() {
            return;
        }
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let current = self.worktree_filter().cloned();
        let picker = cx.new(|cx| Picker::new(root, current, cx));
        cx.subscribe_in(&picker, window, Self::worktree_said).detach();
        let focus = picker.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.worktrees.picker = Some((y, picker));
        self.place_agents(cx);
        self.read_worktrees(true, cx);
    }

    /// Another panel takes the place of the picker, or of New thread's: what has the keyboard once that closes.
    pub(crate) fn close_worktrees(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<FocusHandle> {
        let page = self.new_thread.as_ref().and_then(|page| page.update(cx, |v, cx| v.leave_places(cx)));
        cx.notify();
        page.or_else(|| window.focused(cx).filter(|_| self.worktrees.picker.take().is_none()))
    }

    /// A machine is forgotten, and what was shown of it.
    pub(crate) fn forget_worktrees(&mut self, machine: &str, cx: &mut Context<Self>) {
        for at in self.worktrees.projects.values_mut() {
            at.machines.retain(|m| m.name != machine);
            // Taken away by the person: nothing to tell.
            at.filter.take_if(|f| f.key.machine == machine);
        }
        self.there.forget(machine);
        self.sync_inbox(cx);
        self.place_agents(cx);
    }

    /// After a pick, so that Escape clears it: the chip, and not the composer, where Escape stops the agent.
    pub(crate) fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(focus) = self.project().and_then(|p| self.filter_of(p)).map(|f| f.focus.clone()) else {
            return self.focus_back(None, window, cx);
        };
        if let Some(doc) = &self.document {
            doc.update(cx, |v, _| v.compose.focus_on_open = false);
        }
        window.focus(&focus, cx);
    }

    fn worktree_said(&mut self, picker: &Entity<Picker>, said: &Said, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(said, Said::Changed) {
            self.worktrees.picker = None;
            // Another project was opened behind it: its worktrees are not that one's.
            if self.project().is_none_or(|p| p.root != picker.read(cx).root) {
                return self.focus_back(None, window, cx);
            }
        }
        match said {
            Said::Dismiss => self.focus_back(None, window, cx),
            Said::Changed => {
                self.read_worktrees(true, cx);
                self.read_machines(cx);
                if let Some(page) = &self.new_thread {
                    page.update(cx, |v, cx| v.read_trees(cx));
                }
            }
            Said::Pick(key) => {
                self.show_worktree(key.clone(), cx);
                self.focus_filter(window, cx);
            }
            Said::Open(key) => {
                self.show_worktree(Some(key.clone()), cx);
                let first = self.project().map(|p| self.sorted(self.in_worktree(p))).unwrap_or_default();
                if let Some(key) = first.first().map(|l| l.thread.key()) {
                    self.select(key, cx);
                    self.focus_back(None, window, cx);
                } else if key.machine.is_empty() {
                    self.in_notes = false;
                    self.open_new_thread(false, "", cx);
                } else {
                    self.focus_filter(window, cx);
                }
            }
            Said::New | Said::Make(_) => self.open_machines_of(picker.read(cx).root.clone(), At::New, cx),
            Said::Stack(path) => self.open_machines_of(picker.read(cx).root.clone(), At::Stack(path.clone()), cx),
        }
    }

    /// Narrows the open project's list to a worktree, or shows them all again. What is open stays open.
    pub(crate) fn show_worktree(&mut self, key: Option<Key>, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(at) = self.worktrees.projects.get_mut(&root) else { return };
        let entry = key.and_then(|key| at.entries().into_iter().find(|e| e.key == key));
        at.gone = None;
        at.filter = entry.map(|e| Filter { key: e.key, name: e.name, branch: e.branch, focus: cx.focus_handle() });
        let narrowed = at.filter.is_some();
        self.project_folded = false;
        (self.hidden_open, self.archived_open) = (false, false);
        // One with only older threads would look empty under a folded Earlier.
        let recent = |s: &Self| {
            let g = s.marks.groups(s.project().map(|p| s.in_worktree(p)).unwrap_or_default());
            !(g.pinned.is_empty() && g.sections.is_empty() && g.today.is_empty() && g.yesterday.is_empty())
        };
        self.earlier = narrowed && !recent(self);
        cx.notify();
    }

    /// Escape in the sidebar shows every worktree again.
    pub(super) fn sidebar_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.key == "escape" && !e.keystroke.modifiers.modified() && self.worktree_filter().is_some() {
            cx.stop_propagation();
            self.show_worktree(None, cx);
            self.focus_back(None, window, cx);
        }
    }

    /// The threads the filter shows, each with its parent's name when that is not shown too. A thread that is shown
    /// brings all its subs.
    fn in_worktree<'a>(&'a self, project: &'a Project) -> Vec<Listed<'a>> {
        let Some((at, key)) = self.places(project).and_then(|at| Some((at, &at.filter.as_ref()?.key))) else { return vec![] };
        let shown: HashSet<&str> = worktrees::shown(key, &at.agents).agents.iter().map(|(a, _)| a.id.as_str()).collect();
        let mut out = vec![];
        let mut rest: Vec<(&Thread, Option<&str>)> = project.threads.iter().map(|t| (t, None)).collect();
        rest.extend(self.data.iter().flat_map(|d| &d.koala.subs).map(|t| (t, Some("koala"))));
        while let Some((thread, parent)) = rest.pop() {
            if shown.contains(id(thread).as_str()) {
                out.push(Listed { thread, project: None, parent });
            } else {
                rest.extend(thread.subs.iter().map(|sub| (sub, Some(self.marks.name(thread)))));
            }
        }
        out
    }

    fn clear_filter(cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        button(div(), "worktree-clear".into(), "Show all worktrees", false, t)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(18.))
            .rounded(px(4.))
            .child(icon!("x", t.t3).size(px(11.)))
            .on_click(cx.listener(|s, _, window, cx| {
                s.show_worktree(None, cx);
                s.focus_back(None, window, cx);
            }))
    }

    /// In the chip's place, once the worktree the open project's list was narrowed to is deleted.
    pub(super) fn worktree_gone(&self, cx: &Context<Self>) -> Option<Div> {
        let name = self.places(self.project()?)?.gone.as_ref()?;
        let words = format!("{name} is gone. All worktrees are shown.");
        Some(
            div()
                .debug_selector(|| "worktree-gone".into())
                .flex()
                .items_start()
                .gap(px(6.))
                .mt(px(2.))
                .mr(px(13.))
                .mb(px(6.))
                .ml(px(32.))
                .text_size(px(12.))
                .text_color(cx.global::<Theme>().t2)
                .child(div().flex_1().min_w_0().child(words))
                .child(Self::clear_filter(cx)),
        )
    }

    /// The open project's rows: all of its threads, or the chip and one worktree's.
    pub(super) fn project_threads(&self, project: &Project, cx: &Context<Self>) -> Div {
        let Some(at) = self.places(project) else { return self.all_threads(project, cx) };
        let Some(filter) = &at.filter else {
            return div().children(self.worktree_gone(cx)).child(self.all_threads(project, cx));
        };
        let t = cx.global::<Theme>();
        let (name, branch) = called(&filter.name, &filter.branch);
        let machine = &filter.key.machine;
        let others = worktrees::shown(&filter.key, &at.agents).left_out;
        let chip = div()
            .id("worktree-chip")
            .debug_selector(|| "worktree-chip".into())
            .track_focus(&filter.focus)
            .flex()
            .flex_none()
            .items_center()
            .h(px(24.))
            .mt(px(2.))
            .mr(px(9.))
            .mb(px(6.))
            .ml(px(32.))
            .pl(px(8.))
            .pr(px(4.))
            .gap(px(6.))
            .rounded(px(6.))
            .bg(t.sel)
            .child(icon!("branch", t.tint).size(px(13.)))
            .child(div().min_w_0().truncate().child(name.to_owned()))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(t.t3)
                    .child(branch.to_owned()),
            )
            .when(!machine.is_empty(), |c| {
                let on = div().debug_selector(|| "worktree-chip-machine".into()).flex_none().text_size(px(12.)).text_color(t.t3);
                c.child(on.child(machine.clone()))
            })
            .child(Self::clear_filter(cx));
        let list = div().child(chip).child(self.threads(self.in_worktree(project), Some(filter), cx));
        list.when(others > 0, |l| {
            l.child(
                disclosure(&format!("{others} in other worktrees"), false, t).mt(px(8.)).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, e: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        s.toggle_worktrees(e.position.y, window, cx);
                    }),
                ),
            )
        })
    }

    fn all_threads(&self, project: &Project, cx: &Context<Self>) -> Div {
        self.threads(project.threads.iter().map(|thread| Listed { thread, project: None, parent: None }).collect(), None, cx)
    }

    /// The branch icon in the list's header: lit while the picker is open or the list is narrowed.
    pub(super) fn worktrees_icon(&self, cx: &Context<Self>) -> (bool, Stateful<Div>) {
        let t = cx.global::<Theme>();
        let on = self.worktrees.picker.is_some() || self.worktree_filter().is_some();
        let hover = t.hov;
        let icon = div()
            .id("worktrees")
            .debug_selector(|| "worktrees".into())
            .role(Role::Button)
            .aria_label("Worktrees")
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .size(px(20.))
            .mr(px(2.))
            .rounded(px(5.))
            .hover(move |s| s.bg(hover))
            .when(on, |d| d.bg(t.sel))
            .when(!on, |d| d.opacity(0.).group_hover("list-header", |s| s.opacity(1.)))
            .child(icon!("branch", if on { t.t1 } else { t.t2 }).size(px(14.)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    s.toggle_worktrees(e.position.y, window, cx);
                }),
            );
        (on, icon)
    }

    /// The open picker beside the sidebar, over a scrim that takes the next click away from the window.
    pub(crate) fn worktree_picker(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let (y, picker) = self.worktrees.picker.as_ref()?;
        // Room for a few rows, however low it was opened from.
        let top = (*y - px(10.)).min(window.viewport_size().height - px(360.)).max(px(8.));
        let dismiss = |s: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            s.worktrees.picker = None;
            s.focus_back(None, window, cx);
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(move |s, _, window, cx| dismiss(s, window, cx)))
                .on_mouse_down(MouseButton::Right, cx.listener(move |s, _, window, cx| dismiss(s, window, cx)))
                .child(
                    div()
                        .absolute()
                        .left(px(246.))
                        .right(px(8.))
                        .top(top)
                        .max_h(window.viewport_size().height - top - px(16.))
                        .flex()
                        .flex_col()
                        .child(picker.clone()),
                ),
        )
    }
}

/// What the picker asks of the window. All but `Changed` close it.
pub(crate) enum Said {
    Pick(Option<Key>),
    /// Narrow to it and open its first thread.
    Open(Key),
    Stack(String),
    New,
    /// A worktree on this branch, once New thread is sent.
    Make(String),
    /// A worktree was renamed or deleted.
    Changed,
    Dismiss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    All,
    /// An index in the entries.
    Tree(usize),
    More(usize),
    New,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Open,
    Rename,
    Stack,
    Delete,
}

struct Deleting {
    tree: Entry,
    /// What it would take away; None while git is asked.
    preview: Option<Result<Preview, String>>,
    busy: bool,
    /// Cancel's and Delete's.
    buttons: [FocusHandle; 2],
}

impl Deleting {
    /// Why it stays, once that is known.
    fn why(&self) -> Option<String> {
        match self.preview.as_ref()? {
            Ok(p) => refused(p),
            Err(e) => Some(e.clone()),
        }
    }

    fn ready(&self) -> bool {
        self.preview.is_some() && self.why().is_none() && !self.busy
    }
}

/// The branch of a worktree New thread makes, and where that would be, once git said.
struct Naming {
    branch: Input,
    context: Option<Result<NewWorktreeContext, String>>,
}

pub(crate) struct Picker {
    root: String,
    /// New thread's: it picks where to start, or names a new worktree, and does nothing else to them.
    placing: bool,
    naming: Option<Naming>,
    pub current: Option<Key>,
    typed: Input,
    pub focus: FocusHandle,
    entries: Vec<Entry>,
    live: usize,
    /// The one picked, in `lines`.
    at: usize,
    /// Picked by hand: it stays where it is as machines answer, and once its worktree is gone nothing is picked.
    moved: bool,
    /// What the lines were last found by.
    found: String,
    /// Every worktree without agents, not the first few.
    all: bool,
    menu: Option<Entry>,
    renaming: Option<(Entry, Input)>,
    deleting: Option<Deleting>,
    pub note: Option<String>,
    scroll: ScrollHandle,
}

impl EventEmitter<Said> for Picker {}

/// How many worktrees without agents are listed before "more".
const QUIET: usize = 2;
/// The agents a row has room for.
const LOGOS: usize = 3;
/// The branch's and the machine's columns: "this computer" is wider than "this Mac".
const COLUMNS: (f32, f32) = if cfg!(target_os = "macos") { (120., 72.) } else { (98., 94.) };

/// A row's first column, its name.
const NAME: f32 = 92.;

impl Picker {
    fn new(root: String, current: Option<Key>, cx: &mut Context<Self>) -> Self {
        Self {
            root,
            placing: false,
            naming: None,
            current,
            typed: Input::default(),
            focus: cx.focus_handle(),
            entries: vec![],
            live: 0,
            at: 0,
            moved: false,
            found: String::new(),
            all: false,
            menu: None,
            renaming: None,
            deleting: None,
            note: None,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn places(root: String, current: Option<Key>, cx: &mut Context<Self>) -> Self {
        Self { placing: true, ..Self::new(root, current, cx) }
    }

    fn query(&self) -> &str {
        self.typed.buf.text.trim()
    }

    /// All worktrees, those with agents, a few of those without, New worktree…; what is typed lists every match.
    fn lines(&self) -> Vec<Line> {
        let typed = !self.query().is_empty();
        let fits = |i: &usize| worktrees::matches(&self.entries[*i], self.query());
        let (busy, quiet): (Vec<_>, Vec<_>) = (0..self.entries.len()).filter(fits).partition(|&i| !self.entries[i].agents.is_empty());
        // "1 more" would take the row of the one it hides.
        let cut = if typed || self.all || quiet.len() <= QUIET + 1 { quiet.len() } else { QUIET };
        let more = quiet.len() - cut;
        (!typed && !self.placing)
            .then_some(Line::All)
            .into_iter()
            .chain(busy.into_iter().chain(quiet.into_iter().take(cut)).map(Line::Tree))
            .chain((more > 0).then_some(Line::More(more)))
            .chain([Line::New])
            .collect()
    }

    fn tree(&self, line: Option<&Line>) -> Option<&Entry> {
        match line {
            Some(Line::Tree(i)) => self.entries.get(*i),
            _ => None,
        }
    }

    /// Whether it is the shown worktree's line.
    fn is_current(&self, line: &Line) -> bool {
        self.tree(Some(line)).is_some_and(|e| Some(&e.key) == self.current.as_ref())
    }

    /// The shown worktree's line, else the first worktree's, else the first.
    fn home(&self) -> usize {
        let lines = self.lines();
        lines.iter().position(|l| self.is_current(l)).or_else(|| lines.iter().position(|l| matches!(l, Line::Tree(_)))).unwrap_or(0)
    }

    pub fn set(&mut self, entries: Vec<Entry>, live: usize, cx: &mut Context<Self>) {
        let was_at = self.at;
        let was = self.lines().get(self.at).copied();
        let key = self.tree(was.as_ref()).map(|e| e.key.clone());
        (self.entries, self.live) = (entries, live);
        // The shown one is never behind "more".
        if self.current.is_some() && !self.lines().iter().any(|l| self.is_current(l)) {
            self.all = true;
        }
        let lines = self.lines();
        let same = was.and_then(|was| self.find(was, key.as_ref()));
        // Never another in place of the one picked: Enter may be on its way. By hand, not even once that is gone.
        // Told from what was drawn it could not be: gpui draws a change before it hands on a key, shown or not.
        let stays = same.filter(|_| key.is_some() && !lines.iter().any(|l| self.is_current(l)));
        self.at = if self.moved { same.unwrap_or(lines.len()) } else { stays.unwrap_or_else(|| self.home()) };
        // The menu is its row's: it goes with a row that is no longer picked, and never acts out of sight.
        let picked = self.tree(lines.get(self.at)).cloned();
        self.menu = self.menu.take().and(picked).filter(|e| Some(&e.key) == key.as_ref());
        if self.at < lines.len() && self.at != was_at {
            self.scroll.scroll_to_item(self.at);
        }
        cx.notify();
    }

    /// Where a line is now: a worktree by its key, for the entries may have been sorted again since it was drawn.
    fn find(&self, line: Line, key: Option<&Key>) -> Option<usize> {
        self.lines().iter().position(|l| match (key, line) {
            (Some(key), _) => self.tree(Some(l)).is_some_and(|e| e.key == *key),
            (None, Line::More(_)) => matches!(l, Line::More(_)),
            (None, line) => *l == line,
        })
    }

    fn point(&mut self, line: Line, key: Option<&Key>, cx: &mut Context<Self>) {
        if let Some(at) = self.find(line, key).filter(|&at| self.menu.is_none() && at != self.at) {
            (self.at, self.moved) = (at, true);
            cx.notify();
        }
    }

    /// Tab and shift-tab stay in the picker: along its rows, or between the buttons of a delete.
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(d) = &self.deleting {
            let delete = d.ready() && d.buttons[0].is_focused(window);
            window.focus(&d.buttons[usize::from(delete)], cx);
        } else if self.menu.is_none() && self.renaming.is_none() && self.naming.is_none() {
            self.pick(by, cx);
        }
    }

    fn pick(&mut self, by: isize, cx: &mut Context<Self>) {
        let len = self.lines().len() as isize;
        // With nothing picked, down goes to the first and up to the last.
        let at = if by > 0 && self.at as isize >= len { -1 } else { self.at as isize };
        self.at = (at + by).rem_euclid(len) as usize;
        self.moved = true;
        self.scroll.scroll_to_item(self.at);
        cx.notify();
    }

    fn go(&mut self, line: Line, cx: &mut Context<Self>) {
        match line {
            Line::All => cx.emit(Said::Pick(None)),
            Line::Tree(i) => cx.emit(Said::Pick(Some(self.entries[i].key.clone()))),
            Line::More(_) => {
                (self.all, self.moved) = (true, true);
                cx.notify();
            }
            Line::New if self.placing => {
                let mut branch = Input::default();
                branch.replace(None, self.query());
                self.naming = Some(Naming { branch, context: None });
                let root = self.root.clone();
                self.work(cx, move || branch::new_worktree_context(Path::new(&root)), |p, context, _| {
                    if let Some(naming) = &mut p.naming {
                        naming.context = Some(context);
                    }
                });
                cx.notify();
            }
            Line::New => cx.emit(Said::New),
        }
    }

    #[cfg(test)]
    pub fn branches_for_test(&mut self, read: Option<Result<NewWorktreeContext, String>>) {
        if let Some(naming) = &mut self.naming {
            naming.context = read;
        }
    }

    /// The branch as it will be called, what is said of it, and the worktree that has it already.
    pub fn named(&self) -> Option<(String, String, Option<&Entry>)> {
        let naming = self.naming.as_ref()?;
        let typed = naming.branch.buf.text.trim();
        let Some(Ok(at)) = &naming.context else { return None };
        if typed.is_empty() {
            return None;
        }
        let branch = at.names.worktree(typed);
        let there = self.entries.iter().find(|e| e.branch == branch);
        let folder = tilde(&branch::destination_path(&at.root, typed, at.names.place.as_deref()));
        let says = match there {
            Some(e) => format!("{branch} is already in the worktree {}", e.name),
            None if at.names.exists(&branch) => format!("{branch} exists already · {folder}"),
            None => format!("{branch} from {} · {folder}", at.from[0]),
        };
        Some((branch, says, there))
    }

    /// The worktree to make, or the one that has the branch already.
    fn make(&mut self, cx: &mut Context<Self>) {
        let Some(naming) = &self.naming else { return };
        let typed = naming.branch.buf.text.trim().to_owned();
        if typed.is_empty() {
            return self.note = Some("Enter a branch name".into());
        }
        let Some((branch, _, there)) = self.named() else { return };
        if let Some(there) = there {
            return cx.emit(Said::Pick(Some(there.key.clone())));
        }
        let asked = branch.clone();
        self.work(cx, move || branch::check_branch(&asked), move |p, valid, cx| {
            // Not if something else was typed since.
            if p.naming.as_ref().is_none_or(|n| n.branch.buf.text.trim() != typed) {
                return;
            }
            match valid {
                Ok(()) => cx.emit(Said::Make(branch)),
                Err(why) => p.note = Some(why),
            }
        });
    }

    fn open_menu(&mut self, key: &Key, cx: &mut Context<Self>) {
        let Some(at) = self.find(Line::All, Some(key)).filter(|_| !self.placing) else { return };
        (self.at, self.moved) = (at, true);
        self.menu = self.tree(self.lines().get(at)).cloned();
        cx.notify();
    }

    /// What can be done to a worktree. One on another machine only opens: mallee renames, stacks and deletes here.
    fn can(tree: &Entry, act: Do) -> bool {
        let here = tree.key.machine.is_empty();
        match act {
            Do::Open => true,
            Do::Rename => here,
            Do::Stack => here && !tree.branch.is_empty(),
            Do::Delete => here && !tree.main,
        }
    }

    fn act(&mut self, act: Do, cx: &mut Context<Self>) {
        let Some(tree) = self.menu.take_if(|tree| Self::can(tree, act)) else { return };
        self.note = None;
        match act {
            Do::Open => cx.emit(Said::Open(tree.key)),
            Do::Stack => cx.emit(Said::Stack(tree.key.path)),
            Do::Rename => {
                let mut name = Input::default();
                name.replace(None, &tree.name);
                self.renaming = Some((tree, name));
            }
            Do::Delete => {
                let (root, path) = (self.root.clone(), tree.key.path.clone());
                self.deleting = Some(Deleting { tree, preview: None, busy: false, buttons: [cx.focus_handle(), cx.focus_handle()] });
                let asked = path.clone();
                self.work(cx, move || removal::preview(&root, &path), move |p, preview, _| {
                    if let Some(d) = p.deleting.as_mut().filter(|d| d.tree.key.path == asked) {
                        d.preview = Some(preview);
                    }
                });
            }
        }
        cx.notify();
    }

    fn work<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let done = cx.background_spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |p, cx| {
                then(p, done, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Its display name; empty gives back the folder's. The folder and branch keep theirs.
    fn rename(&mut self, cx: &mut Context<Self>) {
        let Some((tree, name)) = &self.renaming else { return };
        let name = name.buf.text.trim();
        let name = if name.is_empty() { "--clear" } else { name };
        let words = ["rename".to_owned(), tree.key.path.clone(), name.to_owned()];
        self.work(cx, move || alone::run(&words), |p, done, cx| match done {
            Ok(_) => {
                (p.renaming, p.note) = (None, None);
                cx.emit(Said::Changed);
            }
            Err(e) => p.note = Some(e),
        });
    }

    /// Deletes what the preview showed, or refuses if that has changed since.
    fn delete(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.deleting.as_mut().filter(|d| !d.busy) else { return };
        let Some(Ok(preview)) = d.preview.as_ref().filter(|_| d.ready()) else { return };
        let (root, path, stamp) = (self.root.clone(), preview.path.clone(), preview.stamp.clone());
        d.busy = true;
        self.work(cx, move || removal::remove(&root, &path, Some(&stamp), false), |p, done, cx| match done {
            Ok(_) => {
                (p.deleting, p.moved) = (None, false);
                cx.emit(Said::Changed);
            }
            Err(e) => {
                if let Some(d) = &mut p.deleting {
                    (d.preview, d.busy) = (Some(Err(e)), false);
                }
            }
        });
        cx.notify();
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.input().marked.is_some() {
            return;
        }
        let m = e.keystroke.modifiers;
        let (plain, ctrl) = (!m.modified(), m.control && !m.platform && !m.alt && !m.shift);
        let key = e.keystroke.key.as_str();
        if self.deleting.is_some() {
            if key != "escape" {
                // Enter and space press the button that has focus.
                return;
            }
            self.deleting = None;
            window.focus(&self.focus, cx);
        } else if self.naming.is_some() {
            match key {
                "escape" if plain => (self.naming, self.note) = (None, None),
                "enter" if plain => {
                    if !e.is_held {
                        self.make(cx);
                    }
                }
                _ if self.input_mut().edit(e, cx) => self.edited(window, cx),
                _ => return,
            }
        } else if self.renaming.is_some() {
            match key {
                "escape" if plain => (self.renaming, self.note) = (None, None),
                "enter" if plain => {
                    if !e.is_held {
                        self.rename(cx);
                    }
                }
                _ if self.input_mut().edit(e, cx) => self.edited(window, cx),
                _ => return,
            }
        } else if self.menu.is_some() {
            match key {
                "escape" | "left" if plain => self.menu = None,
                "enter" | "o" if plain => self.act(Do::Open, cx),
                "r" if plain => self.act(Do::Rename, cx),
                "s" if plain => self.act(Do::Stack, cx),
                "d" if plain => self.act(Do::Delete, cx),
                _ => return,
            }
        } else {
            match key {
                "escape" if plain => cx.emit(Said::Dismiss),
                "up" if plain => self.pick(-1, cx),
                "p" if ctrl => self.pick(-1, cx),
                "down" if plain => self.pick(1, cx),
                "n" if ctrl => self.pick(1, cx),
                "right" if plain && self.typed.buf.at == self.typed.buf.text.chars().count() => {
                    if let Some(key) = self.tree(self.lines().get(self.at)).map(|e| e.key.clone()) {
                        self.open_menu(&key, cx);
                    }
                }
                "enter" if plain => {
                    if let Some(line) = self.lines().get(self.at).copied().filter(|_| !e.is_held) {
                        self.go(line, cx);
                    }
                }
                _ if self.input_mut().edit(e, cx) => self.edited(window, cx),
                _ => return,
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn line(&self, i: usize, line: Line, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let on = i == self.at;
        let tree = self.tree(Some(&line));
        let checked = match line {
            Line::All => self.current.is_none(),
            _ => tree.is_some_and(|e| Some(&e.key) == self.current.as_ref()),
        };
        let cell = |width: f32| div().w(px(width)).pr(px(8.)).truncate();
        // A click is the worktree's that was drawn, wherever it is sorted by now.
        let (key, over) = (tree.map(|e| e.key.clone()), tree.map(|e| e.key.clone()));
        let id = key.as_ref().map_or_else(|| format!("{i}"), |k| format!("{}:{}", k.machine, k.path));
        let name = match (line, tree) {
            (Line::Tree(_), Some(e)) => format!("worktree-{}", e.name),
            (Line::More(_), _) => "worktrees-more".into(),
            (Line::New, _) => "worktrees-new".into(),
            _ => "worktrees-all".into(),
        };
        let words = match (line, tree) {
            (_, Some(e)) => [&e.name, &e.branch, &host_label(&e.key.machine)].map(String::as_str).join(", "),
            (Line::More(n), _) => format!("{n} more"),
            (Line::New, _) => "New worktree…".into(),
            _ => "All worktrees".into(),
        };
        let mut r = div()
            .id(id)
            .debug_selector(move || name)
            .role(Role::ListBoxOption)
            .aria_label(words.clone())
            .aria_selected(on)
            .flex()
            .flex_none()
            .items_center()
            .h(px(28.))
            .pr(px(10.))
            .rounded(px(5.))
            .cursor_pointer()
            .when(on, |r| r.bg(t.tint_s))
            .child(div().flex_none().w(px(26.)).pl(px(7.)).text_size(px(12.)).child(if checked { "✓" } else { "" }))
            // Not on_hover, which also tells of a row that came to be under a mouse at rest.
            .on_mouse_move(cx.listener(move |p, _, _, cx| p.point(line, over.as_ref(), cx)))
            .on_click(cx.listener(move |p, _, _, cx| match &key {
                Some(key) => cx.emit(Said::Pick(Some(key.clone()))),
                None => p.go(line, cx),
            }));
        r = match tree {
            Some(e) => {
                let (quiet, key) = (e.agents.is_empty(), e.key.clone());
                let (name, branch) = called(&e.name, &e.branch);
                let (wide, all) = (branch.is_empty(), format!("worktree-name-{}", e.name));
                let first = cell(if wide { NAME + COLUMNS.0 } else { NAME }).debug_selector(move || all);
                r.child(first.map(|d| if wide { d.min_w_0() } else { d.flex_none() }).when(quiet, |d| d.text_color(t.t2)).child(name.to_owned()))
                    .when(!wide, |r| r.child(cell(COLUMNS.0).min_w_0().text_color(t.t3).child(branch.to_owned())))
                    .child(cell(COLUMNS.1).flex_none().text_color(t.t3).child(host_label(&e.key.machine)))
                    .child(div().flex_1())
                    .child(self.logos(e, t))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |p, _, _, cx| {
                        cx.stop_propagation();
                        p.open_menu(&key, cx);
                    }))
                    .when(on && !self.placing, |r| r.child(self.more(e, cx)))
            }
            None => {
                let color = if matches!(line, Line::More(_)) { t.t2 } else { t.t1 };
                let agents = if self.live == 1 { "1 agent".into() } else { format!("{} agents", self.live) };
                r.child(div().text_color(color).child(words))
                    .when(matches!(line, Line::More(_)), |r| r.child(icon!("chev", t.t2).size(px(12.)).ml(px(6.))))
                    .when(line == Line::All, |r| r.child(div().flex_1()).child(div().text_color(t.t3).child(agents)))
            }
        };
        r
    }

    /// Each agent's logo and state, or that its machine is away.
    fn logos(&self, e: &Entry, t: &Theme) -> Div {
        let more = e.agents.len().saturating_sub(LOGOS);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.))
            .when(e.unreachable, |d| d.child(meta("offline".into(), t)))
            .children(first(e).into_iter().map(|(agent, state)| {
                div().flex().items_center().gap(px(2.)).child(agent_icon(agent, 14., t)).children(state_glyph(*state, t))
            }))
            .when(more > 0, |d| d.child(meta(format!("+{more}"), t)))
    }

    /// The picked row's "⋯", and the menu under it while that is open.
    fn more(&self, tree: &Entry, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let open = self.menu.as_ref().is_some_and(|m| m.key == tree.key);
        let key = tree.key.clone();
        let dots = div()
            .id("worktree-more")
            .debug_selector(|| "worktree-more".into())
            .role(Role::Button)
            .aria_label(format!("What {} can do", tree.name))
            .aria_expanded(open)
            .flex_none()
            .ml(px(8.))
            .text_color(t.t2)
            .child("⋯")
            .on_click(cx.listener(move |p, _, _, cx| {
                cx.stop_propagation();
                p.open_menu(&key, cx);
            }));
        if !open {
            return dots;
        }
        let item = |label: &str, hint, act| {
            let mut it = menu::item(label, hint, act);
            if let Some(it) = &mut it {
                it.enabled = Self::can(tree, act);
            }
            it
        };
        let items = vec![
            item("Open", "O", Do::Open),
            item("Rename…", "R", Do::Rename),
            item("Stack", "S", Do::Stack),
            None,
            item("Delete…", "D", Do::Delete),
        ];
        let picker = cx.entity().downgrade();
        let go = move |act: &Do, over: bool, _: &mut Window, cx: &mut gpui::App| {
            if !over {
                cx.stop_propagation();
                picker.update(cx, |p, cx| p.act(*act, cx)).ok();
            }
        };
        let panel = menu::rows(menu::panel("worktree-menu", 150., t), items, false, None, None, t, go);
        // A click beside it closes it and does nothing else.
        let panel = panel.on_mouse_down_out(cx.listener(|p, _, _, cx| {
            p.menu = None;
            cx.notify();
        }));
        dots.child(deferred(anchored().snap_to_window_with_margin(px(8.)).child(panel)))
    }

    fn list(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = cx.global::<Theme>();
        let mut lines = self.lines();
        let new = lines.pop();
        let quiet = |l: &Line| self.tree(Some(l)).is_some_and(|e| e.agents.is_empty());
        let label = lines.iter().position(quiet);
        let none = !lines.iter().any(|l| matches!(l, Line::Tree(_)));
        // One child to a line, so a line is scrolled to by its place.
        let rows = lines.iter().enumerate().map(|(i, &line)| {
            div()
                .flex_none()
                .when(label == Some(i), |d| {
                    let words = div().h(px(24.)).pt(px(4.)).pl(px(26.)).text_size(px(11.5)).text_color(t.t3).child("No agents");
                    d.when(i > 0, |d| d.child(rule(t))).child(words)
                })
                .child(self.line(i, line, cx))
        });
        let empty = if self.query().is_empty() { "Reading worktrees…" } else { "No worktree matches" };
        let list = div()
            .id("worktree-list")
            .debug_selector(|| "worktree-list".into())
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .children(rows)
            .when(none, |l| l.child(row().pl(px(26.)).text_color(t.t3).child(empty)));
        let new = new.map(|line| self.line(lines.len(), line, cx).into_any_element());
        [list.into_any_element(), rule(t).into_any_element()].into_iter().chain(new).collect()
    }

    fn confirm(&self, d: &Deleting, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let small = |text: String| div().text_size(px(12.)).text_color(t.t3).child(text);
        let press = |label: &'static str| {
            button(div(), label.into(), label, false, t).px(px(10.)).py(px(3.)).rounded(px(5.)).bg(t.hov).child(label)
        };
        let (why, ready) = (d.why(), d.ready());
        let stays = if d.tree.branch.is_empty() { "Its commits stay in git.".into() } else { format!("Its folder goes; branch {} stays.", d.tree.branch) };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(8.))
            .child(format!("Delete “{}”?", d.tree.name))
            .when(why.is_none(), |c| c.child(small(stays)))
            .when(d.preview.is_none(), |c| c.child(small("Checking what is in it…".into())))
            .when(d.busy, |c| c.child(small("Deleting…".into())))
            .children(why.map(|why| div().debug_selector(|| "worktree-stays".into()).text_size(px(12.)).text_color(t.wait).child(why)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(6.))
                    .child(press("Cancel").track_focus(&d.buttons[0]).on_click(cx.listener(|p, _, window, cx| {
                        p.deleting = None;
                        window.focus(&p.focus, cx);
                        cx.notify();
                    })))
                    .when(ready, |b| b.child(press("Delete").track_focus(&d.buttons[1]).text_color(t.delt).on_click(cx.listener(|p, _, window, cx| {
                        // The button goes while it works.
                        window.focus(&p.focus, cx);
                        p.delete(cx);
                    })))),
            )
    }
}

/// The agents a row has room for: one that waits is never behind the "+1".
fn first(e: &Entry) -> Vec<&(String, State)> {
    let mut agents: Vec<_> = e.agents.iter().collect();
    agents.sort_by_key(|(_, state)| std::cmp::Reverse(*state));
    agents.truncate(LOGOS);
    agents
}

/// Why it stays, as the TUI refuses it: work not committed, something running, or ignored files that would go too.
fn refused(p: &Preview) -> Option<String> {
    if p.blocked() {
        // Each as its agent or program, without the tmux ids: "2 claude, zsh".
        let mut counts = std::collections::BTreeMap::new();
        for r in &p.running {
            let who = if r.starts_with("job ") { r } else { r.split(' ').next().unwrap_or(r) };
            *counts.entry(who).or_insert(0) += 1;
        }
        let running = counts.into_iter().map(|(who, n)| if n == 1 { who.to_owned() } else { format!("{n} {who}") }).collect();
        return Some(format!("It stays: {}", Preview { running, ..p.clone() }.problems().join(" · ")));
    }
    (p.ignored > 0).then(|| format!("It stays: {}", p.ignored_note()))
}

fn rule(t: &Theme) -> Div {
    div().flex_none().h(px(1.)).mx(px(6.)).mt(px(5.)).mb(px(6.)).bg(t.line2)
}

impl Field for Picker {
    fn input(&self) -> &Input {
        if let Some(naming) = &self.naming {
            return &naming.branch;
        }
        self.renaming.as_ref().map_or(&self.typed, |(_, name)| name)
    }
    fn input_mut(&mut self) -> &mut Input {
        if let Some(naming) = &mut self.naming {
            return &mut naming.branch;
        }
        self.renaming.as_mut().map_or(&mut self.typed, |(_, name)| name)
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.focus
    }
    /// What is typed goes nowhere while a menu or a delete is over the list.
    fn editable(&self) -> bool {
        self.menu.is_none() && self.deleting.is_none()
    }
    fn revision(&self) -> u64 {
        (self.renaming.is_some() || self.naming.is_some()).into()
    }
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = &mut self.input_mut().buf.text;
        if text.contains(['\n', '\r', '\t']) {
            *text = text.replace(['\n', '\r', '\t'], " ");
        }
        self.note = None;
        // A caret that moved, or a word no longer composed, finds the same lines: the pick stays.
        if self.renaming.is_none() && self.naming.is_none() && self.found != self.query() {
            self.found = self.query().to_owned();
            self.moved = false;
            self.at = self.home();
            self.scroll.scroll_to_item(self.at);
        }
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Drawn after what is behind it, which may have taken the keyboard: a thread that opened by itself does.
        if !self.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        let t = cx.global::<Theme>();
        let (hint, icon) = match (&self.renaming, &self.naming) {
            (Some(_), _) => ("Its folder's name", icon!("pencil", t.t2)),
            (_, Some(_)) => ("Its branch, like fix-login", icon!("branch", t.t2)),
            _ => ("Find a worktree or branch…", icon!("search", t.t2)),
        };
        let field = self.bind_field(self.field(hint.into(), 18., t, cx).whitespace_nowrap().overflow_hidden(), cx);
        let field = field.id("worktree-find").debug_selector(|| "worktree-find".into()).role(Role::TextInput).aria_label(hint);
        let top = div().flex().flex_none().items_center().h(px(30.)).px(px(10.)).gap(px(9.)).child(icon.size(px(13.)));
        let body = match (&self.deleting, &self.renaming) {
            (Some(d), _) => vec![self.confirm(d, cx).into_any_element()],
            (_, Some((tree, _))) => {
                let words = format!("Rename {} · ⏎ keep · Esc cancel", tree.name);
                vec![
                    top.child(field.flex_1().min_w_0().aria_value(self.input().buf.text.clone())).into_any_element(),
                    div().px(px(10.)).py(px(4.)).text_size(px(11.5)).text_color(t.t3).child(words).into_any_element(),
                ]
            }
            _ if let Some(naming) = &self.naming => {
                let words = div().px(px(10.)).py(px(4.)).text_size(px(11.5)).text_color(t.t3);
                let named = self.named();
                let hint = match &named {
                    None => "Esc back",
                    Some((_, _, Some(_))) => "⏎ start there · Esc back",
                    _ => "⏎ use it, made when you send · Esc back",
                };
                let place = match &naming.context {
                    None => div().child("Reading branches…"),
                    Some(Err(why)) => div().text_color(t.wait).child(why.clone()),
                    Some(Ok(_)) => div().children(named.map(|(_, says, _)| says)),
                };
                vec![
                    top.child(field.flex_1().min_w_0().aria_value(self.input().buf.text.clone())).into_any_element(),
                ]
                .into_iter()
                // A name that is refused gets no folder and no Enter: only why, below.
                .chain(self.note.is_none().then(|| words.debug_selector(|| "worktree-place".into()).child(place).child(hint).into_any_element()))
                .collect()
            }
            _ => {
                let find = top.child(field.flex_1().min_w_0().aria_value(self.input().buf.text.clone()));
                [find.into_any_element(), rule(t).into_any_element()].into_iter().chain(self.list(cx)).collect()
            }
        };
        div()
            .id("worktree-picker")
            .debug_selector(|| "worktree-picker".into())
            .role(Role::Dialog)
            .aria_label("Worktrees")
            .occlude()
            .w(px(466.))
            .max_w_full()
            .min_h_0()
            .p(px(6.))
            .flex()
            .flex_col()
            .rounded(px(10.))
            .shadow_lg()
            .bg(t.pop)
            .border_1()
            .border_color(t.line2)
            .text_size(px(13.))
            .line_height(px(16.))
            .text_color(t.t1)
            // On the picker too: while it asks about a delete there is no field to hold the focus.
            .when(self.deleting.is_some(), |p| p.track_focus(&self.focus))
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(|p, _: &crate::Next, window, cx| p.step(1, window, cx)))
            .on_action(cx.listener(|p, _: &crate::Previous, window, cx| p.step(-1, window, cx)))
            .on_action(cx.listener(|_, _: &crate::Close, _, cx| cx.emit(Said::Dismiss)))
            .on_action(|_: &crate::TogglePanel, _, _| {})
            .on_action(|_: &crate::ToggleShell, _, _| {})
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .children(body)
            .children(self.note.clone().map(|n| div().px(px(10.)).py(px(4.)).text_size(px(12.)).text_color(t.wait).child(n)))
    }
}

/// Under a narrowed list: a thread started in that worktree, or how work on another machine is started instead.
pub(super) fn new_thread_words(filter: &Filter) -> Result<String, String> {
    if filter.key.machine.is_empty() {
        Ok(format!("New thread in {}", filter.name))
    } else {
        // ponytail: New thread starts agents on this machine only; what is missing is in the note plan/remote-threads.
        Err(format!("New threads start on {}. Ask an agent to start a sub on {}.", host_label(""), filter.key.machine))
    }
}

#[cfg(test)]
mod tests;
