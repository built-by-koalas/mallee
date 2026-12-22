//! New thread with a workflow picked: what a run of it would do, read again as the words change, and Start.
use super::{Menu, NewThread, model_label};
use crate::{
    Theme,
    factory::{run::short, setup::origin},
    relay::form::{Entered, Line, Look, button, small},
};
use gpui::{App, Context, Div, Entity, EventEmitter, FontWeight, Role, Stateful, Task, div, prelude::*, px};
use mallee::factory::{self, By, Choice, Gate, Input, Listing, Origin, Preview, Run, Workflow, said::{here, place}};
use std::{path::PathBuf, time::Duration};

pub(crate) enum Event {
    Started(Box<Run>),
    /// The project's Factory, for a workflow that cannot start yet.
    SetUp,
}

impl EventEmitter<Event> for NewThread {}

/// A workflow by its id and where it is from: a draft and the reviewed one share an id.
type Which = (Origin, String);

#[derive(Default)]
pub(crate) struct Picker {
    listing: Option<Result<Listing, String>>,
    pub picked: Option<Which>,
    /// The person's answer to the workflow's start rule.
    provided: bool,
    branch: Option<Entity<Line>>,
    /// The branch named from the words, until the person names one.
    suggested: String,
    /// The preview shown, and what it was made from.
    pub shown: Option<(Input, Result<Preview, String>)>,
    folded: bool,
    read: Option<Task<()>>,
}

fn value((origin, id): &Which) -> String {
    format!("{origin:?} {id}")
}

fn which(w: &Workflow) -> Which {
    (w.origin, w.id.clone())
}

/// A branch from the first words of a goal.
fn branch_name(goal: &str) -> String {
    let slug = mallee::notes::slugify(goal.lines().find(|l| !l.trim().is_empty()).unwrap_or_default());
    slug.split('-').filter(|w| !w.is_empty()).take(4).collect::<Vec<_>>().join("-")
}

impl NewThread {
    pub(super) fn workflows(&self) -> Vec<(String, String)> {
        let found = self.factory.listing.iter().flatten().flat_map(|l| &l.workflows);
        std::iter::once((String::new(), "Factory off".into())).chain(found.map(|w| (value(&which(w)), format!("{} · {}", w.title, origin(w.origin).to_lowercase())))).collect()
    }

    pub(super) fn picked_value(&self) -> String {
        self.factory.picked.as_ref().map_or(String::new(), value)
    }

    pub(super) fn pick_value(&mut self, value_picked: &str, cx: &mut Context<Self>) {
        let found = self.factory.listing.iter().flatten().flat_map(|l| &l.workflows).map(which).find(|w| value(w) == value_picked);
        self.pick_workflow(found, cx);
    }

    pub(crate) fn pick_workflow(&mut self, picked: Option<Which>, cx: &mut Context<Self>) {
        if self.factory.branch.is_none() {
            let line = Line::new("Branch", "", "a name for the new branch", cx);
            cx.subscribe(&line, |v, _, _: &Entered, cx| v.send(cx)).detach();
            cx.observe(&line, |v, line, cx| {
                // The worktree to be made is called as the run's, for when Factory is off again.
                if v.tree.is_some() {
                    v.tree = Some(line.read(cx).text().to_owned()).filter(|name| !name.is_empty());
                }
                v.read_run(cx);
            })
            .detach();
            self.factory.branch = Some(line);
        }
        (self.factory.picked, self.factory.shown, self.notice) = (picked, None, None);
        self.run_takes_tree(cx);
        self.read_run(cx);
        cx.notify();
    }

    /// A run makes its worktree itself: the branch of one to be made names the run's, and is an agent's again with
    /// Factory off.
    pub(super) fn run_takes_tree(&mut self, cx: &mut Context<Self>) {
        if self.factory.picked.is_some()
            && let Some(line) = self.factory.branch.clone()
            && let Some(branch) = self.tree.clone()
        {
            line.update(cx, |l, cx| l.set(&branch, cx));
        }
    }

    /// The picked workflow has no step that edits.
    pub(super) fn run_only_reads(&self) -> bool {
        let mut found = self.factory.listing.iter().flatten().flat_map(|l| &l.workflows);
        self.factory.picked.as_ref().is_some_and(|p| found.any(|w| which(w) == *p && !w.edits()))
    }

    /// The branch the person named for the run, not the one its words suggest.
    pub(super) fn named_branch(&self, cx: &App) -> Option<String> {
        self.factory.picked.as_ref()?;
        let name = self.factory.branch.as_ref()?.read(cx).text();
        (!name.is_empty() && name != self.factory.suggested).then(|| name.to_owned())
    }

    fn run_input(&self, cx: &App) -> Input {
        let branch = self.factory.branch.as_ref().map(|b| b.read(cx).text().to_owned());
        Input {
            goal: self.draft.buf.clone().sent(),
            provided: self.factory.provided,
            branch: branch.filter(|b| !b.is_empty()),
            choice: Some(Choice {
                agent: self.agent.clone(),
                model: Some(self.model.clone()).filter(|m| !m.is_empty()),
                effort: Some(self.effort.clone()).filter(|e| !e.is_empty()),
            }),
            ..Default::default()
        }
    }

    /// Reads the workflows here, and what the picked one would do. Nothing is started, run or written.
    pub(super) fn read_run(&mut self, cx: &mut Context<Self>) {
        // What starts was read for the words sent, not for those written since.
        if self.starting.is_some() || self.koala || self.factory.picked.is_none() && self.menu != Some(Menu::Workflow) {
            return;
        }
        if let Some(line) = self.factory.branch.clone() {
            let name = branch_name(&self.draft.buf.text);
            if line.read(cx).text() == self.factory.suggested && name != self.factory.suggested {
                // Its own notice reads the run again.
                self.factory.suggested.clone_from(&name);
                return line.update(cx, |l, cx| {
                    l.set(&name, cx);
                    cx.notify();
                });
            }
        }
        let input = self.run_input(cx);
        if self.factory.read.is_none() && self.factory.shown.as_ref().is_some_and(|(of, _)| *of == input) {
            return;
        }
        let (dir, picked, asked) = (PathBuf::from(&self.cwd), self.factory.picked.clone(), input.clone());
        let timer = cx.background_executor().timer(Duration::from_millis(if self.factory.shown.is_some() { 250 } else { 0 }));
        self.factory.read = Some(cx.spawn(async move |this, cx| {
            // The next key pressed starts it over.
            timer.await;
            let read = cx.background_spawn(async move {
                let listing = factory::list(&dir);
                let shown = picked.map(|picked| {
                    let all = listing.as_ref().map_err(String::clone)?;
                    let workflow = all.workflows.iter().find(|w| which(w) == picked).ok_or("This checkout has no such workflow any more")?;
                    factory::preview(&dir, workflow, &asked)
                });
                (listing, shown.map(|s| (asked, s)))
            });
            let (listing, shown) = read.await;
            this.update(cx, |v, cx| {
                (v.factory.listing, v.factory.shown, v.factory.read) = (Some(listing), shown, None);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Starts what is shown, and only that.
    pub(super) fn start_run(&mut self, cx: &mut Context<Self>) {
        let input = self.run_input(cx);
        let say = |v: &mut Self, words: String, cx: &mut Context<Self>| {
            v.notice = Some(words);
            cx.notify();
        };
        let shown = match &self.factory.shown {
            Some((of, Ok(p))) if self.factory.read.is_none() && *of == input => p.clone(),
            Some((_, Err(why))) if self.factory.read.is_none() => return say(self, why.clone(), cx),
            _ => return say(self, "Reading what it would do. Start it once its steps show.".into(), cx),
        };
        if let Some(gap) = shown.gaps.first() {
            return say(self, format!("Before it can start: {}.", here(&gap.what)), cx);
        }
        let dir = PathBuf::from(&self.cwd);
        self.follow(cx.background_spawn(async move { factory::start(&dir, &shown) }), cx);
    }

    /// The words are the run's from here; what is typed until it has started stays on this page.
    fn follow(&mut self, task: gpui::Task<Result<Run, String>>, cx: &mut Context<Self>) {
        self.sent = Some(std::mem::take(&mut self.draft).buf.clone());
        self.attach.close();
        (self.notice, self.menu) = (None, None);
        self.starting = Some(cx.spawn(async move |this, cx| {
            let started = task.await;
            this.update(cx, |v, cx| {
                v.starting = None;
                match started {
                    Ok(run) => {
                        v.sent = None;
                        v.factory = Picker::default();
                        // Made, by the run.
                        v.tree.take_if(|_| run.setup.workflow.edits());
                        cx.emit(Event::Started(Box::new(run)));
                    }
                    Err(why) => {
                        v.take_back();
                        v.notice = Some(why);
                        v.factory.shown = None;
                        v.read_run(cx);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Whether a step's agent is the one picked in the bar.
    pub(super) fn takes_agent(&self) -> bool {
        self.factory.shown.as_ref().and_then(|(_, p)| p.as_ref().ok()).is_none_or(|p| p.steps.iter().any(|s| p.workflow.roles.get(&s.step.owner).is_some_and(|r| r.choice.is_none())))
    }

    pub(super) fn workflow_chip(&self, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let found = self.factory.listing.iter().flatten().flat_map(|l| &l.workflows);
        let title = self.factory.picked.as_ref().map(|p| found.into_iter().find(|w| which(w) == *p).map_or(p.1.clone(), |w| w.title.clone()));
        self.menu_chip("chip-workflow", Menu::Workflow, cx)
            .when(title.is_some(), |c| c.bg(t.sel).text_color(t.t1))
            .child(icon!("stack", t.t2).size(px(13.)))
            .child(div().min_w_0().truncate().child(title.unwrap_or_else(|| "Factory off".into())))
            .child(icon!("updown", t.t3).size(px(11.)))
    }

    pub(super) fn start_button(&self, t: &Theme, cx: &Context<Self>) -> Stateful<Div> {
        button("new-send", if self.starting.is_some() { "Starting…" } else { "Start" }, Look::Main, self.starting.is_none(), t).flex_none().ml(px(4.)).on_click(cx.listener(|v, _, _, cx| v.send(cx)))
    }

    /// The picked workflow under the words: a line on the whole, its steps, what is missing where it is missing.
    pub(super) fn workflow(&self, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        self.factory.picked.as_ref()?;
        let body = div().debug_selector(|| "new-workflow".into()).mt(px(24.)).text_size(px(13.5)).line_height(px(20.));
        let p = match &self.factory.shown {
            None => return Some(body.text_color(t.t3).child("Reading its steps…")),
            Some((_, Err(why))) => return Some(body.text_color(t.delt).child(why.clone())),
            Some((_, Ok(p))) => p,
        };
        let title = |id: &str| p.workflow.steps.iter().find(|s| s.id == id).map_or(id.to_owned(), |s| s.title.clone());
        let stops: Vec<_> = p.stops.iter().filter(|s| s.always).map(|s| title(&s.step)).collect();
        let asks = if stops.is_empty() { "asks you only if something is missing".into() } else { format!("asks you at {}", stops.join(" and ")) };
        let whole = format!("· {} · {} · {} min · {asks}", short(&p.base.commit), place(&p.host), p.workflow.limits.active_minutes);
        let folded = self.factory.folded;
        let head = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .pb(px(8.))
            .border_b_1()
            .border_color(t.line)
            .text_size(px(13.))
            .text_color(t.t2)
            .child(icon!("stack", t.t2).size(px(13.)))
            .child(div().flex_none().text_color(t.t1).font_weight(FontWeight::MEDIUM).child(p.workflow.title.clone()))
            .child(div().flex_1().min_w_0().truncate().child(whole))
            .child(
                div()
                    .id("workflow-fold")
                    .debug_selector(|| "workflow-fold".into())
                    .role(Role::Button)
                    .aria_expanded(!folded)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(5.))
                    .cursor_pointer()
                    .child(if folded { "Show" } else { "Hide" })
                    .child(if folded { icon!("chev", t.t2) } else { icon!("down", t.t2) }.size(px(12.)))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.factory.folded = !v.factory.folded;
                        cx.notify();
                    })),
            );
        let gap = |words: String| div().debug_selector(|| "workflow-gap".into()).text_color(t.wait).child(words);
        let whole = p.gaps.iter().filter(|g| g.step.is_none()).map(|g| gap(format!("◆ {}", here(&g.what))).child(small(here(&g.why), t)));
        let mut body = body.child(head).child(div().flex().flex_col().gap(px(6.)).pt(px(9.)).children(whole));
        if !matches!(p.workflow.origin, Origin::BuiltIn | Origin::Reviewed) {
            body = body.child(div().pt(px(8.)).flex().child(button("workflow-setup", "Set it up in Factory", Look::Plain, true, t).on_click(cx.listener(|_, _, _, cx| cx.emit(Event::SetUp)))));
        }
        if folded {
            return Some(body);
        }
        for s in &p.steps {
            let (who, how) = match &s.by {
                By::Person => ("you", String::new()),
                By::Agent { role, choice, edits, .. } => {
                    let agent = choice.as_ref().map(|c| format!("· {} · {}", c.agent, model_label(c.model.as_deref().unwrap_or_default())));
                    let branch = p.branch.as_ref().filter(|_| *edits).map(|b| format!(" · edits {b}"));
                    (role.as_str(), [agent, branch].into_iter().flatten().collect())
                }
            };
            let back = s.step.on_fail.as_deref().map_or(String::new(), |to| format!(", or back to {}", title(to)));
            let gate = match &s.step.gate {
                Some(Gate::Person) => "you approve".to_owned(),
                Some(Gate::Review) => format!("no blockers{back}"),
                Some(Gate::Judgment { .. }) => format!("meets the plan{back}"),
                Some(Gate::Tests { .. }) => p.commands.iter().filter(|c| c.step.as_ref() == Some(&s.step.id) && !c.argv.is_empty()).map(|c| factory::shown_line(&c.argv)).collect::<Vec<_>>().join(" · "),
                None => String::new(),
            };
            let missing = p.gaps.iter().filter(|g| g.step.as_ref() == Some(&s.step.id)).map(|g| here(&g.what)).collect::<Vec<_>>().join(" · ");
            let (id, skipped) = (s.step.id.clone(), s.skipped.is_some());
            body = body.child(
                div()
                    .debug_selector(move || format!("workflow-step-{id}"))
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .child(div().flex_none().w(px(22.)).pl(px(2.)).text_size(px(10.)).text_color(t.t3).child(if skipped { "–" } else { "○" }))
                    .child(div().flex_none().w(px(84.)).when(skipped, |d| d.text_color(t.t3)).child(s.step.title.clone()))
                    .child(div().flex_none().text_color(t.t2).child(who.to_owned()))
                    .child(div().flex_1().min_w_0().truncate().pl(px(8.)).text_color(t.t3).child(s.skipped.as_ref().map_or(how, |why| format!("— skipped: {why}"))))
                    .child(if missing.is_empty() { div().flex_none().text_size(px(12.5)).text_color(t.t2).child(gate) } else { gap(missing).flex_none().text_size(px(12.5)) }),
            );
            // What its agent does before asking, or without: known before it starts.
            if let By::Agent { asks: Some(asks), .. } = &s.by
                && !skipped
            {
                let id = s.step.id.clone();
                body = body.child(small(asks.clone(), t).debug_selector(move || format!("workflow-asks-{id}")).pl(px(106.)).pb(px(4.)));
            }
        }
        if let Some(rule) = &p.workflow.start {
            let on = self.factory.provided;
            let pick = |id: &'static str, words: &'static str, yes: bool| {
                button(id, words, if on == yes { Look::Plain } else { Look::Link }, true, t).px(px(9.)).on_click(cx.listener(move |v, _, _, cx| {
                    v.factory.provided = yes;
                    v.read_run(cx);
                }))
            };
            let ask = format!("Does your message have the {}? Then {} is skipped.", rule.if_provided, title(&rule.otherwise));
            body = body.child(div().flex().items_center().gap(px(6.)).pt(px(12.)).child(div().flex_1().text_color(t.t2).child(ask)).child(pick("provided-yes", "Yes", true)).child(pick("provided-no", "No", false)));
        }
        if p.workflow.edits() {
            let branch = div().pt(px(12.)).max_w(px(360.)).children(self.factory.branch.clone());
            // Its field has keys of its own: an open menu lets go of them.
            body = body.child(branch.on_mouse_down(gpui::MouseButton::Left, cx.listener(|v, _, _, cx| {
                v.menu = None;
                cx.notify();
            })));
        }
        let returns = match p.workflow.limits.automatic_returns {
            0 => "every return asks you first".into(),
            n => format!("{n} automatic return{}, then koala asks you", if n == 1 { "" } else { "s" }),
        };
        let place = if p.host.ssh.is_none() { "all steps run here, with no SSH jobs or Relay posts" } else { "all steps run there" };
        Some(body.child(small(format!("One step at a time · {returns} · {place}. Nothing starts until you press Start."), t).pt(px(16.))))
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl NewThread {
    pub fn proof_workflows(&mut self, cx: &mut Context<Self>) {
        self.toggle(Menu::Workflow, cx);
    }

    pub fn proof_provided(&mut self, cx: &mut Context<Self>) {
        self.factory.provided = true;
        self.read_run(cx);
    }
}

#[cfg(test)]
impl NewThread {
    pub fn said(&self) -> String {
        self.notice.clone().unwrap_or_default()
    }

    pub fn words(&self) -> String {
        self.draft.buf.text.clone()
    }

    pub fn is_starting(&self) -> bool {
        self.starting.is_some()
    }

    /// A start that takes a moment and ends so.
    pub fn starts_with(&mut self, words: &str, result: Result<Run, String>, cx: &mut Context<Self>) {
        self.draft = Default::default();
        self.draft.replace(None, words);
        let timer = cx.background_executor().timer(Duration::from_millis(100));
        self.follow(cx.background_spawn(async move { timer.await; result }), cx);
    }

    /// Whether Start would take what is shown for what is written.
    pub fn up_to_date(&self, cx: &App) -> bool {
        self.factory.read.is_none() && self.factory.shown.as_ref().is_some_and(|(of, _)| *of == self.run_input(cx))
    }

    pub fn why_not(&self) -> Option<String> {
        self.factory.shown.as_ref()?.1.clone().err()
    }

    pub fn shown_run(&self) -> Option<Preview> {
        self.factory.shown.as_ref()?.1.clone().ok()
    }
}
