//! A project's Factory: a workflow's steps to read and change, then Preview, which shows what a run would do
//! beside the file it would be saved as. Only Save writes, and only that file.
use super::run::short;
use crate::{
    Theme,
    icons::agent_icon,
    relay::form::{Entered, Line, Look, button, small},
    thread::{code, code_row},
};
use gpui::{Context, Div, Entity, EventEmitter, FontWeight, Role, SharedString, Stateful, Task, Window, deferred, div, prelude::*, px};
use mallee::{
    agents::AgentInfo,
    factory::{self, By, Choice, Gate, Input, Listing, Origin, Preview, Purpose, Role as Part, STARTER, Way, Workflow},
};
use std::{path::PathBuf, sync::Arc};

pub(crate) enum Event {
    /// A new thread with this built-in workflow picked.
    Try(String),
}

impl EventEmitter<Event> for Setup {}

/// What a menu changes. The step ones are for the step that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Workflow,
    Minutes,
    Returns,
    Owner,
    Agent,
    Model,
    Fail,
}

/// The project's workflows as they are now, and the checkout's file as text.
type Read = Result<(Listing, Option<String>), String>;

/// What Save would write, shown first.
struct Draft {
    text: String,
    comments_lost: bool,
    /// What a run of it would do, or why there is none.
    shown: Result<Preview, Vec<String>>,
}

pub(crate) struct Setup {
    root: PathBuf,
    project: String,
    read: Option<Read>,
    /// Every workflow to pick from, with the changes made here.
    all: Vec<Workflow>,
    at: usize,
    changed: bool,
    open: Option<String>,
    menu: Option<Field>,
    /// The check whose command is being written.
    writing: Option<(String, Entity<Line>)>,
    draft: Option<Draft>,
    agents: Arc<Vec<AgentInfo>>,
    note: Option<String>,
    task: Option<Task<()>>,
    _agents: Option<Task<()>>,
}

/// A command line as its words. Mallee runs it with no shell, so quotes only hold spaces together.
fn words(line: &str) -> Result<Vec<String>, String> {
    let (mut out, mut word, mut quote) = (vec![], None::<String>, None);
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.get_or_insert_default().push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => out.extend(word.take()),
            None => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("A quote is not closed.".into());
    }
    out.extend(word);
    if out.iter().any(|w| matches!(w.as_str(), "|" | "||" | "&&" | ";" | ">" | "<")) {
        return Err("A check is one command, run with no shell. Put more than one in a script.".into());
    }
    Ok(out)
}

/// The lines of `new` against `old`: each its number, sign and words.
// ponytail: compares every pair of lines, fine for a factory file.
fn diff<'a>(old: &'a str, new: &'a str) -> Vec<(usize, &'static str, &'a str)> {
    let (a, b): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let mut same = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            same[i][j] = if a[i] == b[j] { same[i + 1][j + 1] + 1 } else { same[i + 1][j].max(same[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push((j + 1, " ", b[j]));
            (i, j) = (i + 1, j + 1);
        } else if i < a.len() && (j == b.len() || same[i + 1][j] >= same[i][j + 1]) {
            out.push((i + 1, "-", a[i]));
            i += 1;
        } else {
            out.push((j + 1, "+", b[j]));
            j += 1;
        }
    }
    out
}

pub(crate) fn origin(o: Origin) -> &'static str {
    match o {
        Origin::BuiltIn => "Built in",
        Origin::Template => "Template",
        Origin::Reviewed => "Reviewed",
        Origin::Draft => "Draft",
    }
}

/// `you`, or the role's name.
fn owner(name: &str) -> &str {
    if name == STARTER { "you" } else { name }
}

fn model(m: &str) -> String {
    if m.is_empty() { "default model".into() } else { mallee::session::model_name(m) }
}

fn read(root: &std::path::Path) -> Read {
    let listing = factory::list(root)?;
    let file = root.join(factory::FILE);
    match std::fs::read_to_string(&file) {
        Ok(text) => Ok((listing, Some(text))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((listing, None)),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

impl Setup {
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    pub fn new(root: &str, project: &str, agents: Option<Arc<Vec<AgentInfo>>>, cx: &mut Context<Self>) -> Self {
        // The agents known without asking any come first, as in New thread.
        let _agents = agents.is_none().then(|| {
            let (send, found) = async_channel::unbounded();
            cx.background_spawn(async move { mallee::agents::discover(|list| drop(send.send_blocking(list))) }).detach();
            cx.spawn(async move |this, cx| {
                while let Ok(list) = found.recv().await {
                    let set = this.update(cx, |v: &mut Self, cx| {
                        v.agents = Arc::new(list);
                        cx.notify();
                    });
                    if set.is_err() {
                        return;
                    }
                }
            })
        });
        let mut v = Self {
            root: root.into(),
            project: project.to_owned(),
            read: None,
            all: vec![],
            at: 0,
            changed: false,
            open: None,
            menu: None,
            writing: None,
            draft: None,
            agents: agents.unwrap_or_default(),
            note: None,
            task: None,
            _agents,
        };
        v.reload(cx);
        v
    }

    /// Runs `job` off the main thread; `then` has what it gives.
    fn away<T: Send + 'static>(&mut self, job: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static, cx: &mut Context<Self>) {
        let job = cx.background_spawn(async move { job() });
        self.task = Some(cx.spawn(async move |this, cx| {
            let done = job.await;
            this.update(cx, |v, cx| {
                v.task = None;
                then(v, done, cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let root = self.root.clone();
        self.away(move || read(&root), |v, read, _| v.took(read), cx);
    }

    fn took(&mut self, read: Read) {
        let was = self.all.get(self.at).map(|w| w.id.clone());
        if let Ok((listing, _)) = &read {
            let drafted = |id: &str| listing.workflows.iter().any(|w| w.id == id && w.origin == Origin::Draft);
            // The one to change is the checkout's own; the reviewed one it came from is in git.
            self.all = listing.workflows.iter().filter(|w| w.origin != Origin::Reviewed || !drafted(&w.id)).cloned().collect();
            let project = |w: &Workflow| w.origin != Origin::BuiltIn;
            self.at = self.all.iter().position(|w| Some(&w.id) == was.as_ref()).or_else(|| self.all.iter().position(project)).unwrap_or(0);
        }
        (self.read, self.changed) = (Some(read), false);
    }

    fn now(&self) -> Option<&Workflow> {
        self.all.get(self.at)
    }

    /// The checkout's file as it was read.
    fn file(&self) -> Option<&str> {
        self.read.as_ref()?.as_ref().ok()?.1.as_deref()
    }

    fn editable(&self) -> bool {
        self.now().is_some_and(|w| w.origin != Origin::BuiltIn) && self.task.is_none()
    }

    /// Roles, checks and limits are the file's, so a change to them is every workflow's in it.
    fn edit(&mut self, change: impl Fn(&mut Workflow)) {
        self.all.iter_mut().filter(|w| w.origin != Origin::BuiltIn).for_each(change);
        (self.changed, self.note) = (true, None);
    }

    fn edit_step(&mut self, change: impl Fn(&mut factory::Step)) {
        let Some(id) = self.open.clone() else { return };
        if let Some(s) = self.all.get_mut(self.at).and_then(|w| w.steps.iter_mut().find(|s| s.id == id)) {
            change(s);
            (self.changed, self.note) = (true, None);
        }
    }

    fn step(&self) -> Option<&factory::Step> {
        self.now()?.steps.iter().find(|s| Some(&s.id) == self.open.as_ref())
    }

    fn role(&self) -> Option<(&String, &Part)> {
        self.now()?.roles.get_key_value(&self.step()?.owner)
    }

    fn choice(&self) -> Option<&Choice> {
        self.role()?.1.choice.as_ref()
    }

    /// A menu's choices: each its value, its words, and whether it is the one set.
    pub fn options(&self, field: Field) -> Vec<(String, String, bool)> {
        let Some(now) = self.now() else { return vec![] };
        let numbers = |all: &[u32], set: u32, words: fn(u32) -> String| all.iter().map(|&n| (n.to_string(), words(n), n == set)).collect();
        match field {
            Field::Workflow => self.all.iter().enumerate().map(|(i, w)| (i.to_string(), format!("{} · {}", w.title, origin(w.origin).to_lowercase()), i == self.at)).collect(),
            Field::Minutes => numbers(&[10, 15, 20, factory::MAX.active_minutes], now.limits.active_minutes, |n| format!("{n} active min")),
            Field::Returns => numbers(&[0, 1, factory::MAX.automatic_returns], now.limits.automatic_returns, returns),
            Field::Owner => {
                let set = self.step().map(|s| s.owner.as_str());
                now.roles.keys().map(String::as_str).chain([STARTER]).map(|o| (o.to_owned(), owner(o).to_owned(), Some(o) == set)).collect()
            }
            Field::Agent => {
                let set = self.choice().map_or("", |c| &c.agent);
                let there = self.agents.iter().filter(|a| a.installed || a.name == set).map(|a| (a.name.clone(), a.name.clone(), a.name == set));
                std::iter::once((String::new(), "chosen at Start".into(), set.is_empty())).chain(there).collect()
            }
            Field::Model => {
                let set = self.choice().and_then(|c| c.model.as_deref()).unwrap_or_default();
                let info = self.choice().and_then(|c| self.agents.iter().find(|a| a.name == c.agent));
                let all = info.into_iter().flat_map(|a| &a.models).map(|m| (m.id.clone(), if m.label.is_empty() { model(&m.id) } else { m.label.clone() }, m.id == set));
                std::iter::once((String::new(), model(""), set.is_empty())).chain(all).collect()
            }
            Field::Fail => {
                let set = self.step().and_then(|s| s.on_fail.as_deref());
                let before = now.steps.iter().take_while(|s| Some(&s.id) != self.open.as_ref());
                before.map(|s| (s.id.clone(), format!("Return to {}", s.title), Some(s.id.as_str()) == set)).chain([(String::new(), "Ask you".into(), set.is_none())]).collect()
            }
        }
    }

    pub fn choose(&mut self, field: Field, value: &str, cx: &mut Context<Self>) {
        self.menu = None;
        let some = |v: &str| Some(v.to_owned()).filter(|v| !v.is_empty());
        let role = self.role().map(|(name, _)| name.clone());
        let set = |v: &mut Self, choice: &dyn Fn(Option<&Choice>) -> Option<Choice>| {
            let Some(role) = &role else { return };
            v.edit(|w| {
                if let Some(r) = w.roles.get_mut(role) {
                    r.choice = choice(r.choice.as_ref());
                }
            });
        };
        match field {
            Field::Workflow if !self.settled(cx) => {}
            Field::Workflow => (self.at, self.open, self.writing) = (value.parse().unwrap_or(0), None, None),
            Field::Minutes => self.edit(|w| w.limits.active_minutes = value.parse().unwrap_or(w.limits.active_minutes)),
            Field::Returns => self.edit(|w| w.limits.automatic_returns = value.parse().unwrap_or(w.limits.automatic_returns)),
            Field::Owner => self.edit_step(|s| s.owner = value.to_owned()),
            Field::Fail => self.edit_step(|s| s.on_fail = some(value)),
            // Another agent's models are its own.
            Field::Agent => set(self, &|_| some(value).map(|agent| Choice { agent, model: None, effort: None })),
            Field::Model => set(self, &|had| had.map(|c| Choice { model: some(value), ..c.clone() })),
        }
        cx.notify();
    }

    /// The command being written is kept, unless it cannot be: then it stays open, and why is said.
    fn settled(&mut self, cx: &mut Context<Self>) -> bool {
        self.keep_check(cx);
        self.writing.is_none()
    }

    pub fn write_check(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settled(cx) {
            return;
        }
        let argv = self.now().and_then(|w| w.checks.get(name)).map(|c| factory::shown_line(&c.argv)).unwrap_or_default();
        let line = Line::new("Command", "run at the checkout's root, with no shell", "./check all", cx);
        line.update(cx, |l, cx| l.set(&argv, cx));
        cx.subscribe(&line, |v, _, _: &Entered, cx| v.keep_check(cx)).detach();
        window.focus(&line.read(cx).focus.clone(), cx);
        self.writing = Some((name.to_owned(), line));
        cx.notify();
    }

    fn keep_check(&mut self, cx: &mut Context<Self>) {
        let Some((name, line)) = &self.writing else { return };
        match words(line.read(cx).text()) {
            Ok(argv) => {
                let name = name.clone();
                self.writing = None;
                if self.now().and_then(|w| w.checks.get(&name)).is_none_or(|c| c.argv == argv) {
                    return cx.notify();
                }
                self.edit(|w| {
                    if let Some(c) = w.checks.get_mut(&name) {
                        c.argv = argv.clone();
                    }
                });
            }
            Err(why) => self.note = Some(why),
        }
        cx.notify();
    }

    /// What the file would hold: the project's own workflows, and the template once it is the one shown.
    fn kept(&self) -> Vec<Workflow> {
        let mine = |(i, w): &(usize, &Workflow)| matches!(w.origin, Origin::Reviewed | Origin::Draft) || w.origin == Origin::Template && *i == self.at;
        self.all.iter().enumerate().filter(mine).map(|(_, w)| w.clone()).collect()
    }

    pub fn preview(&mut self, cx: &mut Context<Self>) {
        if !self.settled(cx) || self.task.is_some() {
            return;
        }
        let Some(now) = self.now().cloned() else { return };
        let (root, was) = (self.root.clone(), self.file().unwrap_or_default().to_owned());
        let (kept, changed) = (self.kept(), self.changed);
        let first = self.agents.iter().find(|a| a.installed).map(|a| a.name.clone());
        let done = move || {
            let edited = match now.origin {
                // The template's own comments say how to fill it in.
                Origin::Template if was.is_empty() => factory::edit(factory::BUG_FIX, &kept),
                Origin::Template => factory::edit(&was, &kept),
                _ if changed => factory::edit(&was, &kept),
                _ => factory::Edited { text: was, comments_lost: false },
            };
            let found = match now.origin {
                Origin::BuiltIn | Origin::Reviewed if !changed => Ok(now.clone()),
                _ => factory::parse(&edited.text, factory::FILE, Origin::Draft)
                    .map_err(|all| all.iter().map(|p| format!("{} {}: {}. {}", p.file, p.line.map_or(String::new(), |l| format!("line {l}")), p.what, p.fix)).collect())
                    .and_then(|all| all.into_iter().find(|w| w.id == now.id).ok_or_else(|| vec!["The file has no such workflow".into()])),
            };
            // Not a start: a goal and branch stand in, so only what the workflow itself lacks is a gap.
            let last = mallee::session::last_chosen().or_else(|| Some((first?, String::new())));
            let choice = last.map(|(agent, model)| Choice { agent, model: Some(model).filter(|m| !m.is_empty()), effort: None });
            let input = Input { goal: "What you ask".into(), branch: Some("factory-preview".into()), choice, ..Default::default() };
            let shown = found.and_then(|w| factory::preview(&root, &w, &input).map_err(|e| vec![e]));
            Draft { text: edited.text, comments_lost: edited.comments_lost, shown }
        };
        self.away(done, |v, draft, _| v.draft = Some(draft), cx);
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.draft.as_ref().filter(|d| d.shown.is_ok() && self.task.is_none() && d.text != self.file().unwrap_or_default()) else { return };
        let (root, text, was) = (self.root.clone(), draft.text.clone(), self.file().map(str::to_owned));
        let done = move || factory::save(&root, &text, was.as_deref()).map(|()| read(&root));
        let after = |v: &mut Self, done: Result<Read, String>, _: &mut Context<Self>| match done {
            Ok(read) => {
                let base = read.as_ref().map_or("the main branch".into(), |(l, _)| l.base.name.clone());
                v.took(read);
                (v.draft, v.note) = (None, Some(format!("Saved {}. Commit it and have it reviewed: it can start once it is on {base}.", factory::FILE)));
            }
            Err(why) => v.note = Some(why),
        };
        self.away(done, after, cx);
    }

    /// Where the page is, from the project down.
    pub fn title(&self) -> String {
        format!("{} › Factory{}", self.project, if self.draft.is_some() { " › Preview" } else { "" })
    }

    /// Whether a field can be changed now. A preview on its way is of the workflow shown.
    pub fn opens(&self, field: Field) -> bool {
        self.editable() || field == Field::Workflow && self.task.is_none()
    }

    /// Words that open a menu under them. Plain words where nothing can be changed.
    fn pick(&self, field: Field, words: String, t: &Theme, cx: &Context<Self>) -> Stateful<Div> {
        let id = SharedString::from(format!("factory-{field:?}").to_lowercase());
        let tag = id.clone();
        let row = div().id(id).debug_selector(move || tag.to_string()).relative().flex().flex_none().items_center().gap(px(6.)).child(words);
        if !self.opens(field) {
            return row;
        }
        let hover = t.t1;
        let open = self.menu == Some(field);
        row.role(Role::Button)
            .aria_expanded(open)
            .cursor_pointer()
            .hover(move |s| s.text_color(hover))
            .child(icon!("down", t.t2).size(px(12.)))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.menu = (v.menu != Some(field)).then_some(field);
                cx.notify();
            }))
            .when(open, |d| d.child(deferred(self.menu(field, t, cx))))
    }

    fn menu(&self, field: Field, t: &Theme, cx: &Context<Self>) -> Stateful<Div> {
        let hover = t.hov;
        div()
            .id("factory-menu")
            .role(Role::Menu)
            .occlude()
            .absolute()
            .top(px(28.))
            .left(px(-10.))
            .min_w(px(180.))
            .max_h(px(300.))
            .overflow_y_scroll()
            .p(px(5.))
            .rounded(px(8.))
            .bg(t.pop)
            .shadow_lg()
            .border_1()
            .border_color(t.line2)
            .text_size(px(13.))
            .line_height(px(18.))
            .font_weight(FontWeight::NORMAL)
            .text_color(t.t1)
            .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                v.menu = None;
                cx.notify();
            }))
            .children(self.options(field).into_iter().enumerate().map(|(i, (value, words, on))| {
                let tag = format!("pick-{words}");
                div()
                    .id(("pick", i))
                    .debug_selector(move || tag)
                    .role(Role::MenuItem)
                    .aria_selected(on)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(5.))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(div().flex_1().child(words))
                    .when(on, |r| r.child(div().text_size(px(12.)).text_color(t.t2).child("✓")))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        cx.stop_propagation();
                        v.choose(field, &value, cx);
                    }))
            }))
    }

    fn head(&self, now: &Workflow, t: &Theme, cx: &Context<Self>) -> Div {
        let dot = || div().text_color(t.t3).child("·");
        let host = if now.machine == "local" { mallee::places::this_host().to_owned() } else { now.machine.clone() };
        let limits = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .mt(px(8.))
            .text_size(px(13.))
            .text_color(t.t2)
            .child(host)
            .child(dot())
            .child(self.pick(Field::Minutes, format!("{} active min", now.limits.active_minutes), t, cx))
            .child(dot())
            .child(self.pick(Field::Returns, returns(now.limits.automatic_returns), t, cx));
        let title = self.pick(Field::Workflow, now.title.clone(), t, cx).text_size(px(24.)).line_height(px(31.)).font_weight(FontWeight::SEMIBOLD);
        let review = self.all.iter().find(|w| w.origin == Origin::BuiltIn && w.id != now.id);
        let tried = review.map(|w| {
            let id = w.id.clone();
            div()
                .flex()
                .flex_col()
                .items_end()
                .child(button("factory-try", format!("Try {} ›", w.title), Look::Link, true, t).text_size(px(13.5)).text_color(t.t1).on_click(cx.listener(move |_, _, _, cx| cx.emit(Event::Try(id.clone())))))
                .child(small("No project file needed", t))
        });
        div().flex().justify_between().items_start().child(div().flex().flex_col().items_start().child(title).child(limits)).children(tried)
    }

    fn step_row(&self, now: &Workflow, step: &factory::Step, t: &Theme, cx: &Context<Self>) -> Div {
        let open = self.open.as_ref() == Some(&step.id);
        let role = now.roles.get(&step.owner);
        let hover = t.hov;
        let (id, tag) = (step.id.clone(), format!("factory-step-{}", step.id));
        let asks = step.gate == Some(Gate::Person);
        let bare = now.checks.iter().any(|(n, c)| c.argv.is_empty() && matches!(&step.gate, Some(Gate::Tests { regression, checks }) if regression.as_ref() == Some(n) || checks.contains(n)));
        let head = div()
            .id(SharedString::from(tag.clone()))
            .debug_selector(move || tag)
            .role(Role::Button)
            .aria_expanded(open)
            .cursor_pointer()
            .flex()
            .items_center()
            .h(px(if open { 48. } else { 39. }))
            .when(!open, |r| r.hover(move |s| s.bg(hover)))
            .child(div().flex_none().w(px(105.)).text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(step.title.clone()))
            .on_click(cx.listener(move |v, _, _, cx| {
                if v.settled(cx) {
                    v.open = (v.open.as_ref() != Some(&id)).then(|| id.clone());
                }
                v.menu = None;
                cx.notify();
            }));
        let chevron = div().flex_none().ml(px(12.)).child(if open { icon!("down", t.t2) } else { icon!("chev", t.t2) }.size(px(12.)));
        if !open {
            let row = head
                .child(div().flex_none().w(px(135.)).text_color(t.t2).child(owner(&step.owner).to_owned()))
                .child(div().flex_1().min_w_0().truncate().text_color(t.t2).child(if step.optional { format!("{} Skipped when your message has it.", step.done) } else { step.done.clone() }))
                .when(bare, |r| r.child(div().flex_none().ml(px(12.)).text_size(px(13.)).text_color(t.wait).child("choose a command")))
                .when(asks, |r| r.child(div().flex_none().ml(px(12.)).text_size(px(13.)).text_color(t.t2).child("asks you")))
                .child(chevron);
            return div().border_t_1().border_color(t.line).child(row);
        }
        // The menus keep their clicks from folding the row.
        let still = |d: Div| d.id("still").on_click(|_, _, cx| cx.stop_propagation());
        let choice = role.and_then(|r| r.choice.as_ref());
        let plays = div().flex().items_center().gap(px(8.)).when(role.is_some(), |d| {
            d.children(choice.map(|c| agent_icon(&c.agent, 18., t)))
                .child(self.pick(Field::Agent, choice.map_or("agent chosen at Start".into(), |c| c.agent.clone()), t, cx))
                .when_some(choice, |d, c| d.child(div().text_color(t.t3).child("·")).child(self.pick(Field::Model, model(c.model.as_deref().unwrap_or_default()), t, cx)))
        });
        let head = head
            .child(still(div().flex_none().w(px(135.)).flex().child(self.pick(Field::Owner, owner(&step.owner).to_owned(), t, cx))))
            .child(still(div().flex_1().flex().child(plays)))
            .children(role.map(|r| div().flex_none().text_size(px(13.)).text_color(t.t2).child(match r.mode {
                factory::Mode::Ask => "asks before it acts",
                factory::Mode::Edits => "edits the branch",
                factory::Mode::Plan => "only plans",
            })))
            .child(chevron);
        let line = |name: &'static str, body: Div| {
            div().flex().pb(px(12.)).child(div().flex_none().w(px(105.))).child(div().flex_none().w(px(135.)).text_color(t.t2).child(name)).child(body.flex_1().min_w_0())
        };
        let gate = match &step.gate {
            None => "None: it goes on when its agent says it passed".to_owned(),
            Some(Gate::Person) => "You approve".into(),
            Some(Gate::Tests { .. }) => "Tests green".into(),
            Some(Gate::Review) => "No blockers".into(),
            Some(Gate::Judgment { question }) => question.clone(),
        };
        let back = step.gate.is_some().then(|| {
            let to = step.on_fail.as_ref().and_then(|to| now.steps.iter().find(|s| s.id == *to));
            div()
                .flex()
                .flex_none()
                .gap(px(11.))
                .child(div().text_color(t.t2).child("On failure"))
                .child(self.pick(Field::Fail, to.map_or("Ask you".into(), |s| format!("Return to {}", s.title)), t, cx))
        });
        let checks = match &step.gate {
            Some(Gate::Tests { regression, checks }) => regression.iter().chain(checks).filter_map(|n| Some((n, now.checks.get(n)?))).collect(),
            _ => vec![],
        };
        div()
            .mx(px(-15.))
            .px(px(15.))
            .pb(px(2.))
            .rounded(px(8.))
            .bg(t.hov)
            .child(head)
            .child(line("Done", div().child(step.done.clone())))
            .when(!checks.is_empty(), |d| d.child(line("Checks", div().flex().flex_col().gap(px(4.)).children(checks.into_iter().map(|(name, c)| self.check(name, c, t, cx))))))
            .child(line("Gate", div().flex().flex_wrap().gap(px(40.)).child(gate).children(back)))
    }

    fn check(&self, name: &str, check: &factory::Check, t: &Theme, cx: &Context<Self>) -> Div {
        if let Some((_, line)) = self.writing.as_ref().filter(|(n, _)| n == name) {
            let what = small(format!("{name} · {} s", check.timeout_s), t).flex_none().h(px(36.)).flex().items_center();
            let keep = button("factory-keep", "Keep", Look::Plain, true, t).h(px(36.)).on_click(cx.listener(|v, _, _, cx| v.keep_check(cx)));
            return div().flex().items_end().gap(px(8.)).child(line.clone()).child(keep).child(what);
        }
        let mono = crate::theme::mono(cx);
        let (tag, own) = (format!("factory-check-{name}"), name.to_owned());
        let empty = check.argv.is_empty();
        let words = if empty { "Choose a test command".into() } else { factory::shown_line(&check.argv) };
        let command = div()
            .id(SharedString::from(tag.clone()))
            .debug_selector(move || tag)
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().when(!empty, |d| d.font_family(mono).text_size(px(12.5))).when(empty, |d| d.text_color(t.wait)).child(words))
            .when(self.editable(), |d| {
                d.role(Role::Button).cursor_pointer().child(icon!("pencil", t.t2).size(px(12.))).on_click(cx.listener(move |v, _, window, cx| v.write_check(&own, window, cx)))
            });
        div().flex().items_center().gap(px(12.)).child(command).child(small(format!("{name} · {} s", check.timeout_s), t))
    }

    fn steps(&self, t: &Theme, cx: &Context<Self>) -> Div {
        let column = div().w_full().max_w(px(720.)).pt(px(47.)).pb(px(40.));
        let Some(now) = self.now() else {
            let words = match &self.read {
                Some(Err(why)) => why.clone(),
                _ => "Reading the project's workflows…".into(),
            };
            return column.text_color(t.t2).child(words);
        };
        let problems = self.read.iter().flatten().flat_map(|(l, _)| &l.problems);
        let broken = self.read.iter().flatten().any(|(l, _)| l.problems.iter().any(|p| p.file == factory::FILE));
        let built = now.origin == Origin::BuiltIn;
        let foot = div()
            .flex()
            .items_center()
            .gap(px(9.))
            .pt(px(20.))
            .border_t_1()
            .border_color(t.line)
            .text_size(px(13.))
            .text_color(t.t2)
            .child(icon!("file", t.t2).size(px(13.)))
            .when(!built, |d| d.child(div().font_family(crate::theme::mono(cx)).text_size(px(12.)).child(factory::FILE)).child("·"))
            .child(if self.changed && !built { "Changed here, not saved" } else { origin(now.origin) })
            .child(div().flex_1())
            .child(button("factory-preview", "Preview", Look::Main, self.task.is_none() && !broken, t).h(px(28.)).when(!broken, |b| b.on_click(cx.listener(|v, _, _, cx| v.preview(cx)))));
        column
            .child(self.head(now, t, cx))
            .children(problems.map(|p| {
                let at = p.line.map_or(String::new(), |l| format!(":{l}"));
                div().debug_selector(|| "factory-problem".into()).mt(px(14.)).text_color(t.delt).child(format!("{}{at}  {}. {}", p.file, p.what, p.fix))
            }))
            .child(div().mt(px(26.)).children(now.steps.iter().map(|s| self.step_row(now, s, t, cx))))
            .child(foot)
            .children(self.note.clone().map(|n| div().debug_selector(|| "factory-note".into()).mt(px(14.)).text_color(t.t2).child(n)))
    }

    fn previewed(&self, draft: &Draft, t: &Theme, cx: &Context<Self>) -> Div {
        let mono = crate::theme::mono(cx);
        let now = self.now();
        let title = now.map_or("", |w| &w.title);
        let mut left = div().w_full().max_w(px(546.)).pt(px(34.)).pb(px(30.));
        left = left
            .child(div().text_size(px(24.)).line_height(px(31.)).font_weight(FontWeight::SEMIBOLD).child(format!("Preview · {title}")))
            .child(div().mt(px(6.)).mb(px(22.)).text_size(px(13.)).text_color(t.t2).child("Preview runs no commands and writes no files."));
        left = match &draft.shown {
            Ok(p) => left.children(rows(p).into_iter().map(|(name, body)| {
                div()
                    .debug_selector(move || format!("preview-{name}"))
                    .flex()
                    .gap(px(12.))
                    .py(px(13.))
                    .border_t_1()
                    .border_color(t.line)
                    .child(div().flex_none().w(px(136.)).text_size(px(12.5)).text_color(t.t2).child(name))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(3.)).children(body.into_iter().map(|(kind, words)| match kind {
                        Kind::Main => div().w_full().child(words),
                        Kind::Command => div().w_full().font_family(mono).text_size(px(12.5)).child(words),
                        Kind::Small => small(words, t).w_full(),
                        Kind::Gap => div().w_full().text_color(t.wait).child(words),
                    })))
            })),
            Err(why) => left.children(why.iter().map(|w| div().debug_selector(|| "factory-problem".into()).text_color(t.delt).child(w.clone()))),
        };
        // Review only is Mallee's own: it has no file to save.
        let was = self.file().unwrap_or_default();
        let own = now.is_some_and(|w| w.origin != Origin::BuiltIn);
        let left = div().id("factory-says").flex_1().min_w_0().h_full().overflow_y_scroll().flex().items_start().justify_center().px(px(40.)).child(left);
        let base = self.read.iter().flatten().next().map_or(String::new(), |(l, _)| short(&l.base.commit).to_owned());
        let same = draft.text == was;
        let ready = draft.shown.is_ok() && !same && self.task.is_none();
        let back = button("factory-back", "Back", Look::Plain, true, t).h(px(28.)).on_click(cx.listener(|v, _, _, cx| {
            (v.draft, v.note) = (None, None);
            cx.notify();
        }));
        if !own {
            return div().size_full().flex().flex_col().child(left).child(div().flex().justify_end().px(px(18.)).py(px(12.)).child(back));
        }
        let lines = diff(was, &draft.text);
        let (add, del) = (lines.iter().filter(|l| l.1 == "+").count(), lines.iter().filter(|l| l.1 == "-").count());
        let words = match (same, was.is_empty()) {
            (true, _) => "no changes".to_owned(),
            (_, true) => "new file".into(),
            _ => format!("−{del}"),
        };
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(44.))
            .px(px(18.))
            .gap(px(8.))
            .border_b_1()
            .border_color(t.line)
            .child(div().font_weight(FontWeight::MEDIUM).child("Review changes"))
            .child(div().font_family(mono).text_size(px(12.)).text_color(t.t3).child(factory::FILE))
            .child(div().flex_1())
            .when(add > 0, |d| d.child(div().text_color(t.addt).child(format!("+{add}"))))
            .child(div().text_size(px(12.)).text_color(if del > 0 { t.delt } else { t.t3 }).child(words));
        let file = div().id("factory-file").flex_1().min_h_0().mx(px(18.)).my(px(14.)).py(px(6.)).overflow_y_scroll().rounded(px(8.)).border_1().border_color(t.line2).bg(t.code).font_family(mono).text_size(px(11.)).line_height(px(16.));
        let file = file.children(lines.into_iter().map(|(n, sign, text)| code_row(Some(n as u64), Some(sign), div().child(code(text, "toml", t)), t).min_h(px(16.))));
        let foot = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(6.))
            .px(px(18.))
            .pt(px(11.))
            .pb(px(13.))
            .border_t_1()
            .border_color(t.line)
            .when(draft.comments_lost, |d| d.child(div().debug_selector(|| "comments-lost".into()).text_color(t.wait).child("Moving steps writes the file afresh: some of your comments are not in it.")))
            .children(self.note.clone().map(|n| div().debug_selector(|| "factory-note".into()).text_color(t.t2).child(n)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .text_color(t.t2)
                    .child(icon!("file", t.t2).size(px(13.)))
                    .child(format!("{base} · {}", if same { now.map_or("", |w| origin(w.origin)) } else { "Draft" }))
                    .child(div().flex_1())
                    .child(back)
                    .child(button("factory-save", format!("Save {}", factory::FILE), Look::Main, ready, t).h(px(28.)).on_click(cx.listener(|v, _, _, cx| v.save(cx)))),
            )
            .child(div().text_size(px(11.5)).text_color(t.t3).text_right().child("Writes the file for you to review and commit. Starts nothing."));
        let right = div().flex_none().w(gpui::relative(0.48)).max_w(px(580.)).h_full().flex().flex_col().border_l_1().border_color(t.line).child(head).child(file).child(foot);
        div().size_full().flex().child(left).child(right)
    }

    /// A step opened, and a check's command set, as clicks do.
    #[cfg(all(debug_assertions, feature = "proof"))]
    pub fn proof_step(&mut self, id: &str, check: Option<(&str, &str)>, cx: &mut Context<Self>) {
        self.open = Some(id.to_owned());
        if let Some((name, command)) = check {
            let argv = words(command).expect("a command");
            self.edit(|w| {
                if let Some(c) = w.checks.get_mut(name) {
                    c.argv.clone_from(&argv);
                }
            });
        }
        cx.notify();
    }

    #[cfg(all(debug_assertions, feature = "proof"))]
    pub fn proof_save(&mut self, cx: &mut Context<Self>) {
        self.save(cx);
    }

    #[cfg(test)]
    pub fn argv(&self, check: &str) -> Vec<String> {
        self.now().unwrap().checks[check].argv.clone()
    }

    #[cfg(test)]
    pub fn changed(&self) -> bool {
        self.changed
    }

    #[cfg(test)]
    pub fn note_words(&self) -> &str {
        self.note.as_deref().unwrap_or_default()
    }
}

fn returns(n: u32) -> String {
    match n {
        0 => "no automatic returns, always ask".into(),
        1 => "1 automatic return, then ask".into(),
        n => format!("{n} automatic returns, then ask"),
    }
}

enum Kind {
    Main,
    Command,
    Small,
    /// Something missing, shown where it belongs.
    Gap,
}

/// What a preview says, a line for each thing the person decides on.
fn rows(p: &Preview) -> Vec<(&'static str, Vec<(Kind, String)>)> {
    let title = |id: &str| p.workflow.steps.iter().find(|s| s.id == id).map_or(id.to_owned(), |s| s.title.clone());
    let path = p.steps.iter().map(|s| if s.step.optional { format!("{} (skipped if your message has it)", s.step.title) } else { s.step.title.clone() });
    let path = path.chain([p.ends.clone()]).collect::<Vec<_>>().join(" → ");
    let edits = p.workflow.edits();
    let mut out = vec![("Success path", vec![
        (Kind::Main, path),
        (Kind::Small, if edits { "Runs on a new branch in a fresh worktree; pushing and opening a pull request stay yours." } else { "Reads the change where it is. It edits nothing." }.into()),
    ])];
    let back: Vec<_> = p.steps.iter().filter_map(|s| Some(format!("{} → {}", s.step.title, title(s.step.on_fail.as_deref()?)))).collect();
    let limit = match p.workflow.limits.automatic_returns {
        0 => "Every return asks you first.".to_owned(),
        n => format!("After {n} automatic return{}, the run waits with ◆ in your Inbox.", if n == 1 { "" } else { "s" }),
    };
    out.push(("On failure", if back.is_empty() { vec![(Kind::Main, "It stops and asks you".into())] } else { vec![(Kind::Main, back.join(" · ")), (Kind::Small, limit)] }));
    let mut commands: Vec<_> = p.commands.iter().filter(|c| !c.argv.is_empty()).flat_map(|c| {
        let time = c.timeout_s.map_or(String::new(), |s| format!("{s} s · "));
        let why = match c.purpose {
            Purpose::Setup => "readies the new worktree",
            Purpose::Regression => "fails on the base with the test alone, passes on the fix",
            Purpose::Check => "must pass, at the worktree's root",
        };
        [(Kind::Command, factory::shown_line(&c.argv)), (Kind::Small, format!("{time}{why}"))]
    }).collect();
    if commands.is_empty() {
        commands.push((Kind::Main, "Mallee runs none itself".into()));
    }
    commands.push((Kind::Small, "Agents run their own, asking as they do in any thread.".into()));
    out.push(("Commands", commands));
    let leaves = |way: Way| p.leaves.iter().filter(move |l| l.by == way);
    let mut leaving = vec![(Kind::Main, if leaves(Way::Ssh).next().is_none() { "No SSH jobs or Relay posts".into() } else { "Nothing goes to the Relay".to_owned() })];
    leaving.extend(p.leaves.iter().map(|l| (Kind::Small, format!("{}: {}", l.to, l.what))));
    out.push(("Data leaving", leaving));
    let stops = p.stops.iter().map(|s| (if s.always { Kind::Main } else { Kind::Small }, format!("{} · {}{}", title(&s.step), if s.always { "" } else { "only when unsure: " }, s.what)));
    out.push(("Human stops", stops.chain(p.stops.is_empty().then(|| (Kind::Main, "Nowhere, unless something is missing".into()))).collect()));
    out.push(("Limits", vec![
        (Kind::Main, format!("1 active step · {} active min · {}", p.workflow.limits.active_minutes, returns(p.workflow.limits.automatic_returns))),
        (Kind::Small, "Waiting on you does not count. Stop halts what runs and keeps the worktree.".into()),
    ]));
    let mut agents: Vec<(&str, Vec<&str>)> = vec![];
    for s in &p.steps {
        let By::Agent { asks: Some(asks), .. } = &s.by else { continue };
        match agents.iter_mut().find(|(said, _)| said == asks) {
            Some((_, steps)) => steps.push(&s.step.title),
            None => agents.push((asks, vec![&s.step.title])),
        }
    }
    if !agents.is_empty() {
        let mut lines: Vec<_> = agents.iter().flat_map(|(asks, steps)| [(Kind::Main, steps.join(" · ")), (Kind::Small, (*asks).to_owned())]).collect();
        let open = p.steps.iter().any(|s| p.workflow.roles.get(&s.step.owner).is_some_and(|r| r.choice.is_none()));
        if let Some(c) = p.input.choice.as_ref().filter(|_| open) {
            lines.push((Kind::Small, format!("A role with no agent of its own takes the one you choose at Start. Shown here with {}.", c.agent)));
        }
        out.push(("Agents", lines));
    }
    if !p.gaps.is_empty() {
        let gaps = p.gaps.iter().flat_map(|g| {
            let at = g.step.as_deref().map_or(String::new(), |s| format!("{}: ", title(s)));
            [(Kind::Gap, format!("{at}{}", g.what)), (Kind::Small, g.why.clone())]
        });
        out.insert(0, ("Before it can start", gaps.collect()));
    }
    out
}

impl Render for Setup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let page = div().id("factory-page").debug_selector(|| "factory-page".into()).size_full().text_size(px(13.5)).line_height(px(20.)).text_color(t.t1);
        match &self.draft {
            Some(draft) => page.child(self.previewed(draft, &t, cx)),
            None => page
                .overflow_y_scroll()
                .flex()
                .items_start()
                .justify_center()
                .px(px(52.))
                .child(self.steps(&t, cx)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_is_split_into_its_words_as_typed() {
        assert_eq!(words(" ./check  'all of it' \"\" ").unwrap(), ["./check", "all of it", ""]);
        assert_eq!(words(&factory::shown_line(&["sh".into(), "a b".into()])).unwrap(), ["sh", "a b"]);
        assert!(words("./check 'all").is_err());
        assert!(words("make && ./check").is_err());
    }

    #[test]
    fn a_diff_keeps_the_lines_both_have() {
        assert_eq!(diff("a\nb\nc", "a\nx\nc\nd"), [(1, " ", "a"), (2, "-", "b"), (2, "+", "x"), (3, " ", "c"), (4, "+", "d")]);
        assert_eq!(diff("", "a"), [(1, "+", "a")]);
    }
}
