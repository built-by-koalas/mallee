//! The Machines place: this computer and the machines mallee knows, what runs on each, their worktrees,
//! a new worktree (with an agent in it) on any of them, and the stacks of the worktrees here.
use crate::{
    Shell, Theme,
    catalog::{State, ThreadKey},
    compose::input::{Field, Input},
    icons::{agent_icon, state_glyph},
    sidebar::button,
};
use gpui::{
    AnyElement, Context, Div, Entity, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, Role, ScrollHandle, Stateful,
    Svg, Window, div, prelude::*, px,
};
use mallee::{
    alone,
    branch::{self, NewWorktreeContext, WorktreeSpec},
    places::{Machine, Worktree, this_host},
    remote::machine::{self, Offline, Probe, ReachState},
    stack::{self, Layer},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

mod there;
pub(crate) use there::{Away, There, Unread, placed};

/// One line of typing, with what it is for before it.
pub(crate) struct Line {
    input: Input,
    focus: FocusHandle,
    name: &'static str,
    hint: &'static str,
    /// A branch's name takes no spaces.
    branch: bool,
    focus_on_open: bool,
}

enum Typed {
    Edited,
    Enter,
    Escape,
}

impl EventEmitter<Typed> for Line {}

impl Line {
    fn new(name: &'static str, hint: &'static str, branch: bool, focus_on_open: bool, cx: &mut Context<Self>) -> Self {
        Self { input: Input::default(), focus: cx.focus_handle(), name, hint, branch, focus_on_open }
    }

    fn text(&self) -> String {
        self.input.buf.text.trim().to_owned()
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.marked.is_some() {
            return;
        }
        let plain = !e.keystroke.modifiers.modified();
        match e.keystroke.key.as_str() {
            "escape" if plain => cx.emit(Typed::Escape),
            "enter" if plain => {
                if !e.is_held {
                    cx.emit(Typed::Enter);
                }
            }
            _ if self.input.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Field for Line {
    fn input(&self) -> &Input {
        &self.input
    }
    fn input_mut(&mut self) -> &mut Input {
        &mut self.input
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.focus
    }

    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = &mut self.input.buf.text;
        let blank = |c: char| matches!(c, '\n' | '\r' | '\t') || self.branch && c == ' ';
        if text.contains(blank) {
            *text = text.replace(blank, if self.branch { "-" } else { " " });
        }
        window.notify_text_input_changed(&self.focus);
        cx.emit(Typed::Edited);
        cx.notify();
    }
}

impl Render for Line {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.focus_on_open) {
            window.focus(&self.focus, cx);
        }
        let t = cx.global::<Theme>();
        let field = self.field(self.hint.into(), 21., t, cx).whitespace_nowrap().overflow_hidden();
        div()
            .flex()
            .w_full()
            .gap(px(20.))
            .pt(px(6.))
            .pb(px(7.))
            .border_b_1()
            .border_color(t.line2)
            .text_size(px(15.))
            .line_height(px(21.))
            .child(div().flex_none().text_color(t.t2).child(self.name))
            .child(
                self.bind_field(field, cx)
                    .id(self.name)
                    .debug_selector(|| format!("line-{}", self.name))
                    .role(Role::TextInput)
                    .aria_label(self.name)
                    .aria_value(self.input.buf.text.clone())
                    .flex_1()
                    .min_w_0()
                    .on_key_down(cx.listener(Self::key_down)),
            )
    }
}

/// What came of the last thing asked: said in its own words, or why not.
type Said = Option<Result<String, String>>;

/// The SSH target typed under Add Machine.
#[derive(Default)]
enum Test {
    #[default]
    Untried,
    Asking,
    Answered(Box<Probe>),
    Failed(String),
}

/// How often the page looks whether a machine shown offline is back.
const LOOK: std::time::Duration = std::time::Duration::from_secs(3);

struct NewWorktree {
    /// Empty for this computer.
    machine: String,
    branch: Entity<Line>,
    task: Entity<Line>,
    /// None is where the machine starts from by itself.
    from: Option<String>,
    /// Starts from the branch here once that is read.
    from_here: bool,
    with: Option<String>,
    busy: bool,
    said: Said,
}

/// A machine asked to be removed, until that is confirmed.
struct Removing {
    machine: String,
    /// The question's, so Escape is its answer too.
    focus: FocusHandle,
    busy: bool,
    said: Said,
}

struct Stack {
    path: String,
    layers: Vec<Layer>,
    /// The branches in a stack, which can be taken out of it.
    stacked: HashSet<String>,
    /// The name of a new layer, and whether it goes under those on this one.
    name: Option<(Entity<Line>, bool)>,
    /// The layer to take out if it is asked again.
    out: Option<String>,
    /// The layer whose restack a conflict stopped, for as long as it is so.
    stopped: Option<String>,
    /// Undoing that is done if it is asked again.
    undo: bool,
    busy: bool,
    said: Said,
}

pub(crate) struct Page {
    /// The project whose worktrees are listed.
    root: String,
    /// The checkout a new worktree starts from: the thread's, else the project's.
    checkout: String,
    /// Which reading of everything this is: what an earlier one still says is dropped.
    read: u64,
    here: Vec<Worktree>,
    machines: Vec<Machine>,
    /// The project's folder on each machine.
    folders: HashMap<String, String>,
    /// Machines not heard from since they were last asked.
    asking: HashSet<String>,
    /// Machines ssh could not reach, in the words a refused message has.
    offline: HashMap<String, Offline>,
    /// Machines shown open, this computer by an empty name.
    open: HashSet<String>,
    /// None until it is read.
    context: Option<Result<NewWorktreeContext, String>>,
    agents: Vec<String>,
    ssh: Entity<Line>,
    test: Test,
    added: Said,
    new: Option<NewWorktree>,
    removing: Option<Removing>,
    stack: Option<Stack>,
    scroll: ScrollHandle,
}

/// What the page opens on.
pub(crate) enum At {
    List,
    New,
    /// The stack of the worktree in this folder.
    Stack(String),
}

/// An agent running on a machine, as the sidebar knows it.
struct Run {
    project: usize,
    key: ThreadKey,
    title: String,
    agent: String,
    state: State,
}

impl Page {
    /// What a new worktree on a machine (this computer: "") can start from, what it does by itself first,
    /// and what can run in it. Another machine's own branches, and any agent: it says if it has not got it.
    fn choices(&self, machine: &str) -> (Vec<String>, Vec<String>) {
        if machine.is_empty() {
            let from = self.context.as_ref().and_then(|c| c.as_ref().ok()).map(|c| c.from.clone());
            return (from.unwrap_or_default(), self.agents.clone());
        }
        let trees = self.machines.iter().find(|m| m.name == machine).map(|m| m.worktrees.as_slice()).unwrap_or_default();
        let mut from = vec!["its base".to_owned()];
        from.extend(trees.iter().map(|w| w.branch.clone()).filter(|b| !b.is_empty()));
        (from, mallee::mux::AGENTS.iter().map(|a| a.to_string()).chain(["shell".into()]).collect())
    }
}

/// The choice after this one; None is the first, or for `none` one before it.
fn next(list: &[String], now: Option<&String>, none: bool) -> Option<String> {
    let first = usize::from(!none);
    let at = now.and_then(|n| list.iter().position(|l| l == n)).map_or(first, |i| i + 1);
    list.get(at).cloned()
}

/// A machine's state at the right of its row.
fn standing(m: &Machine, asking: bool, offline: bool) -> String {
    match (m.answers, m.latency_ms) {
        _ if offline => "Offline".into(),
        (Some(true), Some(ms)) => format!("Online · {ms} ms"),
        (Some(true), None) => "Online".into(),
        (Some(false), _) => "No answer".into(),
        (None, _) if asking => "Checking…".into(),
        (None, _) => "Not checked".into(),
    }
}

/// A worktree's uncommitted files and commits, when it has any.
fn work(w: &Worktree) -> String {
    let changed = (w.changed > 0).then(|| format!("{} changed", w.changed));
    let ahead = (w.ahead > 0).then(|| format!("{} ahead", w.ahead));
    changed.into_iter().chain(ahead).collect::<Vec<_>>().join(" · ")
}

pub(crate) fn tilde(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    match path.strip_prefix(&home).filter(|rest| !home.is_empty() && rest.starts_with('/')) {
        Some(rest) => format!("~{rest}"),
        None => path.to_owned(),
    }
}

fn caption(text: impl Into<String>, t: &Theme) -> Div {
    div().text_size(px(13.5)).line_height(px(20.)).text_color(t.t2).child(text.into())
}

/// What was said, or why not, under what was asked.
fn said(said: &Said, t: &Theme) -> Option<Div> {
    let (text, color) = match said.as_ref()? {
        Ok(text) => (text, t.t2),
        Err(text) => (text, t.fail),
    };
    Some(caption(text.clone(), t).text_color(color).mt(px(8.)).debug_selector(|| "machines-said".into()))
}

fn main_row(icon: Svg, name: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(13.))
        .text_size(px(16.))
        .line_height(px(24.))
        .child(icon.size(px(17.)))
        .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(name.to_owned()))
}

fn child_row() -> Div {
    div().flex().items_center().gap(px(11.)).text_size(px(14.)).line_height(px(21.)).py(px(8.)).pl(px(30.)).rounded(px(6.))
}

/// The page's own actions: teal words, a chevron after the one that goes on.
fn link(name: &str, go: bool, t: &Theme) -> Stateful<Div> {
    let row = div().flex().flex_none().items_center().gap(px(6.)).rounded(px(4.));
    button(row, format!("machines-{name}"), name, false, t)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.tint_t)
        .child(name.to_owned())
        .when(go, |l| l.child(icon!("chev", t.tint_t).size(px(13.))))
}

/// A choice that each click moves on.
fn chip(id: &str, value: &str, t: &Theme) -> Stateful<Div> {
    let row = div().flex().flex_none().items_center().gap(px(5.)).rounded(px(4.));
    button(row, format!("machines-{id}"), id, false, t)
        .aria_label(format!("{id}: {value}"))
        .text_size(px(13.5))
        .text_color(t.t2)
        .child(value.to_owned())
        .child(icon!("updown", t.t3).size(px(12.)))
}

impl Shell {
    pub(crate) fn open_machines(&mut self, at: At, cx: &mut Context<Self>) {
        let root = self.status_project().map(|p| p.root.clone()).unwrap_or_default();
        self.open_machines_of(root, at, cx);
    }

    /// The worktrees here on the page, by the names they go by.
    #[cfg(test)]
    pub(crate) fn machines_here(&self) -> Vec<String> {
        self.machines.iter().flat_map(|p| &p.here).map(|w| w.label.as_ref().unwrap_or(&w.name).clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn machines_root(&self) -> Option<String> {
        self.machines.as_ref().map(|p| p.root.clone())
    }

    /// For the project with this root, which the open thread may not be of.
    pub(crate) fn open_machines_of(&mut self, root: String, at: At, cx: &mut Context<Self>) {
        if self.in_designs {
            self.leave_designs(cx);
            self.offer_new_thread(cx);
        }
        (self.in_notes, self.page) = (false, None);
        let here = self.thread().is_some() && self.status_project().is_some_and(|p| p.root == root);
        let tree = self.tree.as_ref().map(|t| t.path.clone()).filter(|_| here);
        let checkout = tree.unwrap_or_else(|| root.clone());
        if self.machines.as_ref().is_none_or(|p| p.root != root) {
            let ssh = self.line("SSH target", "user@host", false, false, cx, |s, typed, cx| match typed {
                Typed::Enter => s.test_or_add(cx),
                Typed::Edited => {
                    // An answer is only for the target that was asked.
                    if let Some(p) = &mut s.machines {
                        (p.test, p.added) = (Test::Untried, None);
                    }
                }
                Typed::Escape => {}
            });
            self.machines = Some(Page {
                root,
                checkout: String::new(),
                read: 0,
                here: vec![],
                machines: vec![],
                folders: HashMap::new(),
                asking: HashSet::new(),
                offline: HashMap::new(),
                open: HashSet::new(),
                context: None,
                agents: vec![],
                ssh,
                test: Test::Untried,
                added: None,
                new: None,
                removing: None,
                stack: None,
                scroll: ScrollHandle::new(),
            });
        }
        if let Some(p) = self.machines.as_mut().filter(|p| p.checkout != checkout) {
            (p.checkout, p.context) = (checkout, None);
        }
        self.read_machines(cx);
        match at {
            At::List => {}
            At::New => self.new_worktree(String::new(), true, cx),
            At::Stack(path) => {
                if self.machines.as_ref().is_some_and(|p| p.stack.as_ref().is_none_or(|s| s.path != path)) {
                    self.open_stack(path, cx);
                }
            }
        }
        cx.notify();
    }

    fn line(
        &self,
        name: &'static str,
        hint: &'static str,
        branch: bool,
        focus: bool,
        cx: &mut Context<Self>,
        typed: impl Fn(&mut Self, &Typed, &mut Context<Self>) + 'static,
    ) -> Entity<Line> {
        let line = cx.new(|cx| Line::new(name, hint, branch, focus, cx));
        cx.subscribe(&line, move |s, _, e: &Typed, cx| {
            typed(s, e, cx);
            cx.notify();
        })
        .detach();
        line
    }

    /// Runs `work` on a thread of its own, as ssh and git can take long and the app's few are for quick work,
    /// and gives each thing it says to the page, if that is still open.
    fn on_page<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&dyn Fn(T)) + Send + 'static,
        mut then: impl FnMut(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let Some(page) = self.machines.as_ref().map(|p| p.ssh.entity_id()) else { return };
        let (tx, rx) = async_channel::unbounded();
        #[cfg(test)]
        tests::WORKING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::thread::spawn(move || {
            work(&|said| {
                let _ = tx.try_send(said);
            })
        });
        cx.spawn(async move |this, cx| {
            while let Ok(said) = rx.recv().await {
                let open = this.update(cx, |s, cx| {
                    let open = s.machines.as_ref().is_some_and(|p| p.ssh.entity_id() == page);
                    if open {
                        then(s, said, cx);
                        cx.notify();
                    }
                    open
                });
                if !open.unwrap_or(false) {
                    break;
                }
            }
            #[cfg(test)]
            tests::WORKING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        })
        .detach();
    }

    /// Reads the worktrees here, then asks every machine; each shows as it answers.
    pub(crate) fn read_machines(&mut self, cx: &mut Context<Self>) {
        enum Heard {
            Context(Result<NewWorktreeContext, String>),
            Here(Vec<Worktree>, Vec<String>),
            Known(Vec<Machine>, HashMap<String, String>),
            One(Box<Machine>, Option<Offline>),
            All,
        }
        let Some(page) = &mut self.machines else { return };
        page.read += 1;
        let read = page.read;
        let hear = move |s: &mut Self, heard: Heard, cx: &mut Context<Self>| {
            // Read again since: only the last reading is shown.
            let Some(p) = s.machines.as_mut().filter(|p| p.read == read) else { return };
            match heard {
                Heard::Context(context) => {
                    if let (Ok(c), Some(new)) = (&context, &mut p.new)
                        && std::mem::take(&mut new.from_here)
                    {
                        new.from = c.current_from.filter(|i| *i > 0).and_then(|i| c.from.get(i)).cloned();
                    }
                    p.context = Some(context);
                }
                Heard::Here(here, agents) => (p.here, p.agents) = (here, agents),
                Heard::Known(known, folders) => {
                    p.asking = known.iter().map(|m| m.name.clone()).collect();
                    // What a machine said before stays until it answers again.
                    let mut before = std::mem::take(&mut p.machines);
                    p.machines = known
                        .into_iter()
                        .map(|m| match before.iter().position(|b| b.name == m.name && b.ssh == m.ssh) {
                            Some(i) => before.swap_remove(i),
                            None => m,
                        })
                        .collect();
                    p.folders = folders;
                }
                Heard::One(m, offline) => {
                    p.asking.remove(&m.name);
                    p.offline.remove(&m.name);
                    p.offline.extend(offline.map(|o| (m.name.clone(), o)));
                    if let Some(known) = p.machines.iter_mut().find(|k| k.name == m.name) {
                        let before = std::mem::replace(known, *m);
                        // One that does not answer has the worktrees it last said, and so has a form begun under it.
                        if known.answers != Some(true) {
                            known.worktrees = before.worktrees;
                        }
                    }
                }
                Heard::All => {
                    p.asking.clear();
                    let offline: Vec<String> = p.offline.keys().cloned().collect();
                    if !offline.is_empty() {
                        s.read_when_back(offline, read, cx);
                    }
                }
            }
        };
        let (root, checkout) = (page.root.clone(), page.checkout.clone());
        self.on_page(
            cx,
            move |say| {
                // The branches first: a new worktree waits for them, not for git in every worktree.
                say(Heard::Context(branch::new_worktree_context(Path::new(&checkout))));
                let agents = mallee::mux::AGENTS.iter().filter(|a| mallee::agents::found(a) == Ok(true));
                let agents = agents.map(|a| a.to_string()).chain(["shell".into()]).collect::<Vec<_>>();
                let trees = if root.is_empty() { vec![] } else { alone::worktrees(&root) };
                say(Heard::Here(trees.into_iter().filter(|w| !w.path.contains("/.claude/worktrees/")).collect(), agents));
            },
            hear,
        );
        let root = self.machines.as_ref().map(|p| p.root.clone()).unwrap_or_default();
        self.on_page(
            cx,
            move |say| {
                let known = machine::list().unwrap_or_default().into_iter().filter(|m| m.name != "local");
                let known: Vec<_> = known.map(|m| Machine { name: m.name, ssh: m.ssh, ..Default::default() }).collect();
                let folder = |m: &Machine| Some((m.name.clone(), machine::folder(&root, &m.name).ok()?));
                let folders = known.iter().filter_map(folder).collect();
                say(Heard::Known(known, folders));
                alone::each_machine(&root, true, |_, m| {
                    let offline = machine::can_send(&m.name).err();
                    say(Heard::One(Box::new(m), offline));
                });
                say(Heard::All);
            },
            hear,
        );
    }

    /// While the page shows a machine offline, looks whether it is back, and reads again when it is.
    fn read_when_back(&self, offline: Vec<String>, read: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let names = offline.clone();
                // Only a file here is read; what looks at the machine itself goes on beside it, at most every 30 s.
                let back = cx.background_spawn(async move { names.iter().any(|n| machine::can_send(n).is_ok()) }).await;
                let on = this.update(cx, |s, cx| {
                    let on = s.machines.as_ref().is_some_and(|p| p.read == read);
                    if on && back {
                        s.there.again();
                        s.read_machines(cx);
                    }
                    on && !back
                });
                if !on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Asks the typed SSH target once; when it has answered, saves it.
    fn test_or_add(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.machines else { return };
        page.added = None;
        match std::mem::take(&mut page.test) {
            Test::Asking => page.test = Test::Asking,
            Test::Answered(probe) => {
                let added = machine::save(&probe.name, &probe.ssh, probe.engine.clone());
                if added.is_ok() {
                    page.ssh.update(cx, |l, cx| {
                        l.input = Input::default();
                        cx.notify();
                    });
                }
                page.added = Some(added);
                self.read_machines(cx);
            }
            Test::Untried | Test::Failed(_) => {
                let ssh = page.ssh.read(cx).text();
                if ssh.is_empty() {
                    page.test = Test::Failed("Type an SSH alias or user@host".into());
                    return cx.notify();
                }
                page.test = Test::Asking;
                let asked = ssh.clone();
                self.on_page(
                    cx,
                    move |say| say(machine::examine(&ssh)),
                    move |s, probe, cx| {
                        // Another target may have been typed since.
                        let Some(p) = s.machines.as_mut().filter(|p| p.ssh.read(cx).text() == asked) else { return };
                        p.test = match probe {
                            Ok(probe) if probe.examined.reach.state == ReachState::Ok => Test::Answered(Box::new(probe)),
                            Ok(probe) => {
                                let reach = probe.examined.reach;
                                let words = reach.detail.into_iter().chain(reach.fix).collect::<Vec<_>>();
                                Test::Failed(words.join(" · "))
                            }
                            Err(e) => Test::Failed(e),
                        };
                    },
                );
            }
        }
        cx.notify();
    }

    /// The form for a new worktree on a machine; while one is being made, its own stays.
    fn new_worktree(&mut self, machine: String, from_here: bool, cx: &mut Context<Self>) {
        if self.machines.as_ref().is_some_and(|p| p.new.as_ref().is_some_and(|n| n.busy)) {
            return;
        }
        let form = |s: &mut Self, typed: &Typed, cx: &mut Context<Self>| {
            let Some(new) = s.machines.as_mut().and_then(|p| p.new.as_mut()) else { return };
            match typed {
                Typed::Enter => s.create_worktree(cx),
                Typed::Edited => new.said = None,
                Typed::Escape => {
                    if !new.busy {
                        s.machines.as_mut().unwrap().new = None;
                    }
                }
            }
        };
        let branch = self.line("Branch", "fix-login", true, true, cx, form);
        let task = self.line("Task", "What to do first", false, false, cx, form);
        let Some(page) = &mut self.machines else { return };
        page.open.insert(machine.clone());
        page.new = Some(NewWorktree { machine, branch, task, from: None, from_here, with: None, busy: false, said: None });
        cx.notify();
    }

    /// The form for an agent in a worktree that is there already on another machine.
    fn start_there(&mut self, machine: String, branch: String, cx: &mut Context<Self>) {
        self.new_worktree(machine, false, cx);
        if let Some(new) = self.machines.as_mut().and_then(|p| p.new.as_mut()).filter(|n| !n.busy) {
            new.with = Some("claude".into());
            new.branch.update(cx, |l, _| l.input.replace(None, &branch));
        }
    }

    fn create_worktree(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.machines else { return };
        let Some(new) = page.new.as_mut().filter(|n| !n.busy) else { return };
        let context = match &page.context {
            Some(Ok(context)) => context,
            other => {
                let why = other.as_ref().and_then(|c| c.as_ref().err()).cloned();
                new.said = Some(Err(why.unwrap_or_else(|| "Still reading this project's branches. Try again in a moment".into())));
                return cx.notify();
            }
        };
        let with = new.with.clone();
        let had: Vec<String> = page.machines.iter().filter(|m| m.name == new.machine).flat_map(|m| &m.worktrees).map(|w| w.path.clone()).collect();
        let what = with.clone().unwrap_or_default();
        let spec = WorktreeSpec {
            checkout: context.checkout.clone(),
            branch: new.branch.read(cx).text(),
            from: new.from.clone(),
            prefix: Some(context.names.prefix.clone()),
            machine: Some(new.machine.clone()).filter(|m| !m.is_empty()),
            say: if with.is_some() { new.task.read(cx).text() } else { String::new() },
            with,
        };
        (new.busy, new.said) = (true, None);
        let away = spec.machine.is_some();
        self.on_page(
            cx,
            move |say| say(alone::create_worktree(&spec)),
            move |s, made, cx| {
                if made.is_ok() && let Some(root) = s.machines.as_ref().map(|p| p.root.clone()) {
                    s.reread_worktrees(&root, away, cx);
                }
                if let Some(new) = s.machines.as_mut().and_then(|p| p.new.as_mut()) {
                    new.busy = false;
                    if made.is_ok() {
                        for line in [&new.branch, &new.task] {
                            line.update(cx, |l, cx| {
                                l.input = Input::default();
                                cx.notify();
                            });
                        }
                    }
                    new.said = Some(made.map(|path| match had.contains(&path) {
                        true => format!("Started {what} in {}", tilde(&path)),
                        false => format!("Created {}", tilde(&path)),
                    }));
                }
                s.read_machines(cx);
            },
        );
        cx.notify();
    }

    /// Opens the stack of the worktree here in this folder, or closes it.
    fn open_stack(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(page) = &mut self.machines else { return };
        page.open.insert(String::new());
        // What runs in one is said there.
        if page.stack.as_ref().is_some_and(|s| s.busy) {
            return cx.notify();
        }
        if page.stack.take().is_some_and(|s| s.path == path) {
            return cx.notify();
        }
        page.stack = Some(Stack { path, layers: vec![], stacked: HashSet::new(), name: None, out: None, stopped: None, undo: false, busy: false, said: None });
        self.run_stack(vec![], cx);
    }

    /// `mallee stack <args>` in the open stack's worktree, then its layers read again; no args only reads.
    fn run_stack(&mut self, args: Vec<String>, cx: &mut Context<Self>) {
        let Some(page) = self.machines.as_mut() else { return };
        let root = page.root.clone();
        let Some(stack) = page.stack.as_mut().filter(|s| !s.busy) else { return };
        (stack.busy, stack.out, stack.undo, stack.said) = (true, None, false, None);
        // A name git refuses stays to be put right.
        let naming = args.first().is_some_and(|a| a == "new");
        if !naming {
            stack.name = None;
        }
        let (path, at) = (stack.path.clone(), stack.path.clone());
        let ran = !args.is_empty();
        self.on_page(
            cx,
            move |say| {
                let path = Path::new(&path);
                let did = ran.then(|| stack::run_in(path, &args));
                say((did, stack::stopped(path), stack::layers(path), stack::parents(Path::new(&root))));
            },
            move |s, (did, stopped, layers, parents), cx| {
                let Some(stack) = s.machines.as_mut().and_then(|p| p.stack.as_mut()).filter(|s| s.path == at) else { return };
                stack.busy = false;
                stack.stopped = stopped;
                if naming && matches!(did, Some(Ok(_))) {
                    stack.name = None;
                }
                match layers {
                    Ok(layers) => {
                        stack.stacked = parents.into_iter().filter(|(b, on)| b != on).map(|(b, _)| b).collect();
                        (stack.layers, stack.said) = (layers, did);
                    }
                    Err(e) => stack.said = did.filter(Result::is_err).or(Some(Err(e))),
                }
                if ran {
                    s.read_machines(cx);
                }
            },
        );
        cx.notify();
    }

    fn name_layer(&mut self, insert: bool, cx: &mut Context<Self>) {
        let line = self.line(if insert { "Insert layer" } else { "New layer" }, "next-step", true, true, cx, move |s, typed, cx| {
            let Some(stack) = s.machines.as_mut().and_then(|p| p.stack.as_mut()) else { return };
            match typed {
                Typed::Enter => {
                    let name = stack.name.as_ref().map(|(line, _)| line.read(cx).text()).unwrap_or_default();
                    if !name.is_empty() {
                        let insert = insert.then(|| "--insert".to_owned());
                        s.run_stack(["new".into(), name].into_iter().chain(insert).collect(), cx);
                    }
                }
                Typed::Edited => stack.said = None,
                Typed::Escape => stack.name = None,
            }
        });
        if let Some(stack) = self.machines.as_mut().and_then(|p| p.stack.as_mut()) {
            (stack.name, stack.said) = (Some((line, insert)), None);
        }
        cx.notify();
    }

    /// The `gh pr create` lines of the stack, bottom first, for the person to run after pushing.
    fn copy_prs(&mut self, cx: &mut Context<Self>) {
        let Some(stack) = self.machines.as_mut().and_then(|p| p.stack.as_mut()).filter(|s| !s.busy) else { return };
        (stack.busy, stack.said) = (true, None);
        let path = stack.path.clone();
        self.on_page(
            cx,
            move |say| say(stack::run_in(Path::new(&path), &["pr".into()])),
            |s, lines, cx| {
                // (none other is opened while it is busy)
                let Some(stack) = s.machines.as_mut().and_then(|p| p.stack.as_mut()) else { return };
                stack.busy = false;
                stack.said = Some(lines.map(|lines| {
                    if lines.is_empty() {
                        return "No layer to open a PR for".into();
                    }
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(lines));
                    "Copied PR commands · run in order after pushing".into()
                }));
            },
        );
    }

    /// Asks before a machine is removed: nothing is until that is clicked too.
    fn ask_remove(&mut self, machine: String, cx: &mut Context<Self>) {
        if let Some(page) = self.machines.as_mut().filter(|p| p.removing.as_ref().is_none_or(|r| !r.busy)) {
            let focus = cx.focus_handle();
            page.removing = Some(Removing { machine, focus, busy: false, said: None });
            cx.notify();
        }
    }

    /// Not removed after all, unless it already is being.
    fn keep_machine(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.machines {
            p.removing.take_if(|r| !r.busy);
        }
        cx.notify();
    }

    fn remove_machine(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.machines else { return };
        let Some(removing) = page.removing.as_mut().filter(|r| !r.busy) else { return };
        let name = removing.machine.clone();
        if page.new.as_ref().is_some_and(|n| n.busy && n.machine == name) {
            removing.said = Some(Err(format!("A worktree is being created on {name}. Wait for it first")));
            return cx.notify();
        }
        (removing.busy, removing.said) = (true, None);
        let gone = name.clone();
        self.on_page(
            cx,
            move |say| say(machine::remove(&name)),
            move |s, removed, cx| {
                if removed.is_ok() {
                    s.forget_worktrees(&gone, cx);
                }
                let Some(p) = &mut s.machines else { return };
                match removed {
                    Ok(said) => {
                        (p.removing, p.added) = (None, Some(Ok(said)));
                        p.machines.retain(|m| m.name != gone);
                        p.open.remove(&gone);
                        p.new.take_if(|n| n.machine == gone);
                        s.read_machines(cx);
                    }
                    Err(e) => {
                        if let Some(r) = &mut p.removing {
                            (r.busy, r.said) = (false, Some(Err(e)));
                        }
                    }
                }
            },
        );
        cx.notify();
    }

    /// The agents running on each machine (this computer: ""), as the sidebar knows them.
    fn running(&self) -> HashMap<String, Vec<Run>> {
        let mut runs: HashMap<String, Vec<Run>> = HashMap::new();
        if let Some(data) = &self.data {
            data.each(&mut |t| {
                if let (Some(project), true) = (t.project, t.pane.is_some()) {
                    let machine = t.remote.as_ref().map(|r| r.machine.clone()).unwrap_or_default();
                    runs.entry(machine).or_default().push(Run {
                        project,
                        key: t.key(),
                        title: self.marks.name(t).to_owned(),
                        agent: t.head.agent.clone(),
                        state: t.state,
                    });
                }
            });
        }
        for list in runs.values_mut() {
            list.sort_by_key(|r| std::cmp::Reverse(r.state));
        }
        runs
    }

    pub(crate) fn machines_page(&self, page: &Page, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let runs = self.running();
        let here = Machine { answers: Some(true), worktrees: page.here.clone(), ..Default::default() };
        div()
            .id("machines")
            .debug_selector(|| "machines-page".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&page.scroll)
            .child(
                div()
                    .max_w(px(720.))
                    .mx_auto()
                    .pt(px(35.))
                    .pb(px(40.))
                    .child(self.host(page, &here, runs.get(""), cx))
                    .children(page.machines.iter().map(|m| self.host(page, m, runs.get(&m.name), cx)))
                    .child(self.add_machine(page, t, cx)),
            )
    }

    fn host(&self, page: &Page, m: &Machine, runs: Option<&Vec<Run>>, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let local = m.name.is_empty();
        let open = page.open.contains(&m.name);
        let (icon, title) = if local {
            let host = this_host();
            (icon!("laptop", t.t2), format!("{}{}", host[..1].to_uppercase(), &host[1..]))
        } else {
            (icon!("server", t.t2), m.name.clone())
        };
        let offline = page.offline.get(&m.name);
        let state = if local { "Local".into() } else { standing(m, page.asking.contains(&m.name), offline.is_some()) };
        let arrow = if open { icon!("down", t.t2) } else { icon!("chev", t.t2) };
        let name = m.name.clone();
        let removing = page.removing.as_ref().filter(|r| r.machine == m.name);
        let remove = (!local).then(|| {
            let name = m.name.clone();
            let label = format!("Remove {name}…");
            let x = div().flex().flex_none().items_center().justify_center().size(px(20.)).rounded(px(5.));
            button(x, format!("remove-{name}"), &label, removing.is_some(), t)
                .when(!open && removing.is_none(), |d| d.opacity(0.).group_hover("machine", |s| s.opacity(1.)).focus_visible(|s| s.opacity(1.)))
                .child(icon!("x", t.t3).size(px(11.)))
                .on_click(cx.listener(move |s, _, window, cx| {
                    cx.stop_propagation();
                    s.ask_remove(name.clone(), cx);
                    if let Some(r) = s.machines.as_ref().and_then(|p| p.removing.as_ref()) {
                        window.focus(&r.focus, cx);
                    }
                }))
        });
        let waits = self.there.agents().iter().filter(|a| a.at.machine == m.name && a.state == State::Waiting).count();
        let waits = (waits > 0).then(|| if waits == 1 { "1 agent waits on you".into() } else { format!("{waits} agents wait on you") });
        let row = button(main_row(icon, &title).rounded(px(6.)), format!("machine-{}", m.name), &title, false, t)
            .group("machine")
            .aria_expanded(open)
            .aria_label(format!("{title}, {}{state}", waits.as_ref().map_or(String::new(), |w| format!("{w}, "))))
            .child(div().ml(px(3.)).min_w_0().truncate().text_size(px(14.)).text_color(t.t2).child(m.ssh.clone()))
            .children(waits.map(|w| {
                let words = div().flex().flex_none().items_center().gap(px(4.)).debug_selector(|| "machine-waits".into());
                words.children(state_glyph(State::Waiting, t)).child(caption(w, t).text_color(t.wait))
            }))
            .child(div().flex_1())
            .children(remove)
            .child(caption(state, t).flex_none())
            .child(arrow.size(px(13.)))
            .on_click(cx.listener(move |s, _, _, cx| {
                if let Some(p) = &mut s.machines
                    && !p.open.remove(&name)
                {
                    p.open.insert(name.clone());
                }
                s.keep_machine(cx);
            }));
        let note = match offline {
            Some(o) => Some(format!("{o} Saved threads are read-only until it reconnects.")),
            None => Some(m.detail.clone()).filter(|d| !d.is_empty()),
        };
        div()
            .border_b_1()
            .border_color(t.line)
            .py(px(22.))
            .child(row)
            .children(note.map(|n| caption(n, t).mt(px(5.)).ml(px(30.))))
            .children(removing.map(|r| self.confirm_remove(r, t, cx)))
            .when(open, |d| d.children(self.host_projects(page, m, runs, cx)))
    }

    /// What removing a machine does and what it leaves, before it is done.
    fn confirm_remove(&self, removing: &Removing, t: &Theme, cx: &Context<Self>) -> Div {
        let name = &removing.machine;
        let words = format!(
            "This computer forgets {name}: its SSH target, its project folders and when it was last seen. \
             Its worktrees, threads and agents stay on {name} as they are."
        );
        let act = if removing.busy {
            caption("Removing…", t).into_any_element()
        } else {
            link(&format!("Remove {name}"), false, t)
                .text_color(t.fail)
                .on_click(cx.listener(|s, _, _, cx| s.remove_machine(cx)))
                .into_any_element()
        };
        div()
            .debug_selector(|| "confirm-remove".into())
            .track_focus(&removing.focus)
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" && !e.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    s.keep_machine(cx);
                }
            }))
            .ml(px(30.))
            .mt(px(12.))
            .p(px(14.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.line2)
            .child(div().text_size(px(14.5)).line_height(px(21.)).font_weight(FontWeight::MEDIUM).child(format!("Remove {name}?")))
            .child(caption(words, t).mt(px(3.)))
            .children(said(&removing.said, t))
            .child(div().flex().gap(px(18.)).mt(px(10.)).child(act).when(!removing.busy, |d| {
                d.child(link("Cancel", false, t).text_color(t.t2).on_click(cx.listener(|s, _, _, cx| s.keep_machine(cx))))
            }))
    }

    /// Each project with something on the machine: its folder, the agents there, then this project's worktrees.
    fn host_projects(&self, page: &Page, m: &Machine, runs: Option<&Vec<Run>>, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = cx.global::<Theme>();
        let projects = self.data.as_ref().map(|d| d.projects.as_slice()).unwrap_or_default();
        let runs = runs.map(Vec::as_slice).unwrap_or_default();
        let local = m.name.is_empty();
        let mut rows = vec![];
        for (i, project) in projects.iter().enumerate() {
            let this = project.root == page.root;
            let mut agents = runs.iter().filter(|r| r.project == i).peekable();
            if !this && agents.peek().is_none() {
                continue;
            }
            let folder = if local {
                Some(tilde(&project.root))
            } else {
                page.folders.get(&m.name).filter(|_| this).cloned()
            };
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .mt(px(14.))
                    .mb(px(9.))
                    .ml(px(29.))
                    .text_size(px(13.))
                    .text_color(t.t2)
                    .child(icon!("folder", t.t2).size(px(13.)))
                    .child(div().flex_none().child(project.name().to_owned()))
                    .children(folder.map(|f| div().min_w_0().truncate().font_family(crate::theme::mono(cx)).text_size(px(12.5)).child(f)))
                    .into_any_element(),
            );
            rows.extend(agents.map(|r| self.run_row(r, &project.root, t, cx).into_any_element()));
            if !this {
                continue;
            }
            for w in &m.worktrees {
                rows.push(self.worktree_row(page, w, local, t, cx).into_any_element());
                if let Some(stack) = page.stack.as_ref().filter(|s| local && s.path == w.path) {
                    rows.push(self.stack_rows(page, stack, t, cx).into_any_element());
                }
            }
            let filled = page.new.as_ref().is_some_and(|n| n.machine == m.name);
            if filled || m.answers == Some(true) && (local && !matches!(page.context, Some(Err(_))) || !m.worktrees.is_empty()) {
                rows.push(self.new_worktree_row(page, &m.name, t, cx).into_any_element());
            }
        }
        rows
    }

    fn run_row(&self, r: &Run, root: &str, t: &Theme, cx: &Context<Self>) -> Stateful<Div> {
        let state = match r.state {
            State::Waiting => "Waiting on you",
            State::Working => "Working",
            State::Failed => "Failed",
            State::Done => "Done",
            State::Idle => "",
        };
        let (root, key) = (root.to_owned(), r.key.clone());
        let badge = div().flex().flex_none().items_center().gap(px(2.)).w(px(27.)).child(agent_icon(&r.agent, 14., t));
        button(child_row(), format!("machine-run-{key:?}"), &format!("run-{}", r.title), false, t)
            .aria_label(format!("{}, {}, {state}", r.title, r.agent))
            .child(badge.children(state_glyph(r.state, t)))
            .child(div().min_w_0().truncate().child(r.title.clone()))
            .child(div().flex_none().text_color(t.t2).child(r.agent.clone()))
            .child(div().flex_1())
            .child(caption(state, t).flex_none())
            .child(icon!("chev", t.t2).size(px(13.)))
            .on_click(cx.listener(move |s, _, _, cx| s.go_thread(Some(root.clone()), key.clone(), cx)))
    }

    fn worktree_row(&self, page: &Page, w: &Worktree, local: bool, t: &Theme, cx: &Context<Self>) -> Stateful<Div> {
        let name = if w.branch.is_empty() { &w.name } else { &w.branch };
        let open = page.stack.as_ref().is_some_and(|s| local && s.path == w.path);
        let there = self.there.agents().into_iter().filter(|a| !local && a.at.machine == w.machine && a.at.path == w.path).collect::<Vec<_>>();
        // An agent on a machine keeps its terminal in a session here, but does not run here.
        let mut agents: Vec<&str> =
            w.windows.iter().filter(|w| w.machine.is_empty() && !w.agent.is_empty()).map(|w| w.agent.as_str()).collect();
        agents.dedup();
        if !there.is_empty() {
            agents.clear();
        }
        let asks = there.iter().find_map(|a| Some((a, a.question.as_ref()?)));
        let words = asks.map(|(a, q)| format!("{} asks: {}", a.agent, q.asks.text.trim().lines().next().unwrap_or_default()));
        let row = child_row()
            .child(div().flex().flex_none().w(px(27.)).child(icon!("branch", t.t2).size(px(13.))))
            .child(div().min_w_0().truncate().child(name.clone()))
            .children(agents.into_iter().map(|a| agent_icon(a, 14., t)))
            .children(there.iter().map(|a| {
                div().flex().flex_none().items_center().gap(px(2.)).child(agent_icon(&a.agent, 14., t)).children(state_glyph(a.state, t))
            }))
            .children(words.map(|w| div().min_w_0().truncate().text_color(t.t2).child(w)))
            .child(div().flex_1())
            .child(caption(if asks.is_some() { "Answer in Inbox".into() } else { work(w) }, t).flex_none());
        let id = format!("worktree-{}-{}", w.machine, w.path);
        if asks.is_some() {
            return button(row, id, &format!("worktree-{name}"), false, t)
                .child(icon!("chev", t.t2).size(px(13.)))
                .on_click(cx.listener(|s, _, window, cx| s.toggle_inbox(window, cx)));
        }
        // ponytail: only worktrees here open their stack; one there needs a restack no lost connection can cut short.
        let answers = page.machines.iter().any(|m| m.name == w.machine && m.answers == Some(true));
        if !local && answers && there.is_empty() && !w.session && w.windows.is_empty() && !w.branch.is_empty() {
            let (machine, branch) = (w.machine.clone(), w.branch.clone());
            return button(row, id, &format!("worktree-{name}"), false, t)
                .aria_label(format!("Start an agent in {name} on {machine}"))
                .child(icon!("plus", t.t2).size(px(13.)))
                .on_click(cx.listener(move |s, _, _, cx| s.start_there(machine.clone(), branch.clone(), cx)));
        }
        if !local {
            return row.id(id).debug_selector(|| format!("worktree-{name}")).child(div().flex_none().w(px(13.)));
        }
        let path = w.path.clone();
        let arrow = if open { icon!("down", t.t2) } else { icon!("chev", t.t2) };
        button(row, id, &format!("worktree-{name}"), false, t)
            .aria_label(format!("Stack of {name}"))
            .aria_expanded(open)
            .child(arrow.size(px(13.)))
            .on_click(cx.listener(move |s, _, _, cx| s.open_stack(path.clone(), cx)))
    }

    fn stack_rows(&self, page: &Page, stack: &Stack, t: &Theme, cx: &Context<Self>) -> Div {
        let layers = stack.layers.iter().map(|l| {
            let out = stack.out.as_ref() == Some(&l.branch);
            let state = if out {
                "Click again to take it out · the branch stays".into()
            } else if stack.stopped.as_ref() == Some(&l.branch) {
                "The restack stopped here".into()
            } else if l.current {
                "Checked out".into()
            } else if l.landed {
                "Landed".into()
            } else if l.needs_restack {
                "Needs restack".into()
            } else if let Some(w) = &l.worktree {
                format!("In {w}")
            } else {
                String::new()
            };
            // One checked out elsewhere is shown there; another is checked out here.
            let there = l.worktree.as_ref().and_then(|name| page.here.iter().find(|w| w.name == *name)).map(|w| w.path.clone());
            let (branch, elsewhere) = (l.branch.clone(), l.worktree.is_some());
            let row = child_row().py(px(5.)).pl(px(68. + 16. * stack::depth(&stack.layers, l) as f32));
            button(row, format!("layer-{}", l.branch), &format!("layer-{}", l.branch), false, t)
                .child(icon!("stack", t.t3).size(px(13.)))
                .child(div().min_w_0().truncate().when(!l.current, |d| d.text_color(t.t2)).child(l.branch.clone()))
                .child(div().flex_1())
                .child(caption(state, t).flex_none())
                .when(!l.current, |r| {
                    r.on_click(cx.listener(move |s, _, _, cx| match &there {
                        Some(path) => s.open_stack(path.clone(), cx),
                        None if elsewhere => {}
                        None => s.run_stack(vec!["go".into(), branch.clone()], cx),
                    }))
                })
                .when(stack.stacked.contains(&l.branch), |r| {
                    let branch = l.branch.clone();
                    let x = div().flex().flex_none().items_center().justify_center().size(px(18.)).rounded(px(4.));
                    r.child(
                        button(x, "take-out".into(), &format!("take-out-{}", l.branch), out, t)
                            .aria_label(format!("Take {} out of the stack", l.branch))
                            .child(icon!("x", t.t3).size(px(10.)))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                cx.stop_propagation();
                                if out {
                                    return s.run_stack(vec!["forget".into(), branch.clone()], cx);
                                }
                                if let Some(stack) = s.machines.as_mut().and_then(|p| p.stack.as_mut()) {
                                    stack.out = Some(branch.clone());
                                }
                                cx.notify();
                            })),
                    )
                })
        });
        let undo = stack.stopped.as_ref().map(|_| {
            let label = if stack.undo { "Click again to undo · what was resolved is lost" } else { "Undo restack" };
            link(label, false, t).when(stack.undo, |l| l.text_color(t.fail)).on_click(cx.listener(|s, _, _, cx| {
                let Some(stack) = s.machines.as_mut().and_then(|p| p.stack.as_mut()).filter(|s| !s.busy) else { return };
                if std::mem::replace(&mut stack.undo, true) {
                    s.run_stack(vec!["restack".into(), "--abort".into()], cx);
                }
                cx.notify();
            }))
        });
        let actions = div()
            .flex()
            .gap(px(18.))
            .mt(px(6.))
            .children(undo)
            .child(link("New layer", false, t).on_click(cx.listener(|s, _, _, cx| s.name_layer(false, cx))))
            .child(link("Insert layer", false, t).on_click(cx.listener(|s, _, _, cx| s.name_layer(true, cx))))
            .when(stack.stopped.is_none(), |d| d.child(link("Restack", false, t).on_click(cx.listener(|s, _, _, cx| s.run_stack(vec!["restack".into()], cx)))))
            .child(link("Copy PR commands", false, t).on_click(cx.listener(|s, _, _, cx| s.copy_prs(cx))));
        // Said as long as it is so; just stopped, that says where and in which files.
        let stopped = stack.stopped.as_ref().filter(|_| !stack.busy && !matches!(stack.said, Some(Err(_)))).map(|layer| {
            let advice = format!("The restack stopped at {layer} for a conflict. {}, or undo it.", stack::REBASE_STOPPED);
            caption(advice, t).whitespace_normal().mt(px(8.))
        });
        div().pb(px(10.)).children(layers).child(
            div()
                .ml(px(68.))
                .children(stack.name.as_ref().map(|(line, _)| line.clone()))
                .child(actions)
                .children(stopped)
                .when(stack.busy, |d| d.child(caption("Working…", t).mt(px(8.))))
                .children(said(&stack.said, t)),
        )
    }

    fn new_worktree_row(&self, page: &Page, machine: &str, t: &Theme, cx: &Context<Self>) -> Div {
        let new = page.new.as_ref().filter(|n| n.machine == machine);
        let (at, open) = (machine.to_owned(), new.is_some());
        let row = button(child_row(), format!("new-worktree-{machine}"), &format!("new-worktree-{machine}"), false, t)
            .aria_label("New worktree")
            .aria_expanded(open)
            .text_color(t.t2)
            .child(div().flex().flex_none().w(px(27.)).child(icon!("plus", t.t2).size(px(13.))))
            .child("New worktree")
            .on_click(cx.listener(move |s, _, _, cx| {
                let new = s.machines.as_mut().map(|p| &mut p.new);
                match new {
                    Some(new) if open => {
                        if new.as_ref().is_some_and(|n| !n.busy) {
                            *new = None;
                        }
                        cx.notify();
                    }
                    _ => s.new_worktree(at.clone(), false, cx),
                }
            }));
        let Some(new) = new else { return div().child(row) };
        let (froms, _) = page.choices(machine);
        let from = new.from.clone().or(froms.first().cloned()).unwrap_or_default();
        let with = new.with.as_ref();
        // Only this computer's folder names are known here.
        let context = page.context.as_ref().and_then(|c| c.as_ref().ok());
        let to = context.filter(|_| machine.is_empty()).map(|c| {
            tilde(&branch::destination_path(&c.root, &new.branch.read(cx).text(), c.names.place.as_deref()))
        });
        let choices = div()
            .flex()
            .items_center()
            .gap(px(18.))
            .mt(px(10.))
            .child(chip("From", &format!("From {from}"), t).on_click(cx.listener(|s, _, _, cx| {
                if let Some(p) = &mut s.machines
                    && let Some(mut new) = p.new.take()
                {
                    new.from = next(&p.choices(&new.machine).0, new.from.as_ref(), false);
                    new.from_here = false;
                    p.new = Some(new);
                }
                cx.notify();
            })))
            .child(
                chip("With", &with.map_or("No agent".into(), |w| format!("With {w}")), t).on_click(cx.listener(|s, _, _, cx| {
                    if let Some(p) = &mut s.machines
                        && let Some(mut new) = p.new.take()
                    {
                        new.with = next(&p.choices(&new.machine).1, new.with.as_ref(), true);
                        // A shell runs these words, an agent reads them.
                        let shell = new.with.as_deref() == Some("shell");
                        new.task.update(cx, |l, cx| {
                            (l.name, l.hint) = if shell { ("Command", "What to run first") } else { ("Task", "What to do first") };
                            cx.notify();
                        });
                        p.new = Some(new);
                    }
                    cx.notify();
                })),
            )
            .children(to.map(|to| {
                div().min_w_0().truncate().font_family(crate::theme::mono(cx)).text_size(px(12.5)).text_color(t.t3).child(to)
            }));
        let create = if new.busy {
            caption("Creating…", t).flex_none().into_any_element()
        } else {
            link("Create", true, t).on_click(cx.listener(|s, _, _, cx| s.create_worktree(cx))).into_any_element()
        };
        div().child(row).child(
            div()
                .ml(px(68.))
                .pb(px(10.))
                .child(div().flex().items_center().gap(px(10.)).child(div().flex_1().child(new.branch.clone())).child(create))
                .when(with.is_some(), |d| d.child(div().mt(px(6.)).child(new.task.clone())))
                .child(choices)
                .children(said(&new.said, t)),
        )
    }

    fn add_machine(&self, page: &Page, t: &Theme, cx: &Context<Self>) -> Div {
        let act = match &page.test {
            Test::Asking => caption("Testing…", t).flex_none().into_any_element(),
            test => {
                let name = match test {
                    Test::Answered(probe) => format!("Add {}", probe.name),
                    _ => "Test Connection".into(),
                };
                link(&name, true, t).on_click(cx.listener(|s, _, _, cx| s.test_or_add(cx))).into_any_element()
            }
        };
        let note = match &page.test {
            Test::Answered(p) => {
                let missing = [("mallee", p.has_mallee), ("tmux", p.has_tmux)].into_iter().filter(|(_, has)| !has);
                let missing = missing.map(|(tool, _)| format!("install {tool} there to run agents on it"));
                let words = [format!("{} answered in {} ms", p.name, p.examined.took.as_millis())].into_iter().chain(missing);
                Some(Ok(words.collect::<Vec<_>>().join(" · ")))
            }
            Test::Failed(e) => Some(Err(e.clone())),
            _ => page.added.clone(),
        };
        div()
            .pt(px(23.))
            .child(main_row(icon!("plus", t.t2), "Add Machine"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .ml(px(30.))
                    .mt(px(15.))
                    .child(div().flex_1().child(page.ssh.clone()))
                    .child(act),
            )
            .children(said(&note, t).map(|n| n.ml(px(30.))))
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl Shell {
    /// `MALLEE_DESKTOP_MACHINES=<list, new, remove or stack>`: opens the page on it, every machine that answers open,
    /// and leaves the window up for a grab from outside: gpui saves no frame on Linux.
    pub(crate) fn proof_machines(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(at) = std::env::var("MALLEE_DESKTOP_MACHINES") else { return false };
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        let tree = self.tree.as_ref().map(|t| t.path.clone()).unwrap_or_default();
        self.open_machines(if at == "stack" { At::Stack(tree) } else { At::List }, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(4)).await;
            this.update(cx, |s, cx| {
                match at.as_str() {
                    "new" => s.new_worktree("box".into(), false, cx),
                    "remove" => {
                        s.machines.as_mut().unwrap().open.insert("box".into());
                        s.ask_remove("fedora".into(), cx);
                    }
                    "list" => {
                        let page = s.machines.as_mut().unwrap();
                        page.open.insert("box".into());
                        page.ssh.update(cx, |l, _| {
                            l.input.replace(None, "dev@lab");
                            l.focus_on_open = true;
                        });
                    }
                    _ => {}
                }
                if let Some(new) = s.machines.as_mut().and_then(|p| p.new.as_mut()) {
                    new.with = Some("claude".into());
                    new.branch.update(cx, |l, _| l.input.replace(None, "phone-login"));
                    new.task.update(cx, |l, _| l.input.replace(None, "Add the login screen"));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests;
