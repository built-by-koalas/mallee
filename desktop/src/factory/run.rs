//! A run's page: its steps with who did them and what they left, the proof of its last checks, the reviewer's
//! reading path, and what it asks. Looking at it changes nothing; only Send, Carry on and Stop do.
use super::{asked, attempt_state, title};
use crate::{
    State, Theme,
    icons::state_glyph,
    notes,
    relay::form::{Entered, Line, Look, button, small},
    tabs::Tab,
    thread::{code_row, rich},
};
use gpui::{
    AnyElement, ClipboardItem, Context, Div, Entity, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, Role, ScrollHandle,
    SharedString, Stateful, Window, div, point, prelude::*, px,
};
use mallee::{
    factory::{self, AnswerError, Ask, AskKey, AskKind, Attempt, AttemptState, By, Choose, Evidence, Run, RunState, Sub},
    transcript::{PatchLine, patch_lines},
};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(crate) enum Event {
    /// The run as something done here left it.
    Changed(Box<Run>),
    Tab(Tab),
    /// The review of this slug, None the checkout's own.
    Review(Option<String>),
    Sub(Sub),
}

impl EventEmitter<Event> for RunView {}

/// Why the last choice went nowhere.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Note {
    Said(String),
    /// The question changed under the choice: what moved, and the choice as it was worded.
    Stale(String, String),
}

/// A note's title and body, or why it was not read.
type PlanWords = Result<(String, String), String>;

pub(crate) struct RunView {
    pub run: Run,
    /// The option chosen, and the question it answers.
    picked: Option<(AskKey, usize)>,
    reason: Entity<Line>,
    /// An answer, Carry on or Stop on its way.
    sending: Option<gpui::Task<()>>,
    stopping: bool,
    note: Option<Note>,
    /// The plan its question is about: the note's slug and version, then its title and words once read.
    plan: Option<(String, i64, Option<PlanWords>)>,
    /// Agents still open though the run is over.
    pub open: Vec<(Sub, State)>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    pub focus_on_open: bool,
}

pub(crate) fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

/// `2 min 41 s`
fn took(s: u64) -> String {
    if s < 60 { format!("{s} s") } else { format!("{} min {} s", s / 60, s % 60) }
}

/// What a question is about and how that stands, where it says both: `Plan v2`, `head 3f9e1c2`, `proof.txt <hash>`.
fn stands(bound: &str) -> Option<(&str, &str)> {
    let (what, at) = bound.rsplit_once(' ')?;
    let version = at.strip_prefix('v').is_some_and(|v| v.parse::<i64>().is_ok());
    let hash = at.len() >= 7 && at.chars().all(|c| c.is_ascii_hexdigit());
    (version || hash).then_some((what, at))
}

/// A file's hash says nothing to a person: its name does.
pub(super) fn shown(bound: &str) -> &str {
    stands(bound).filter(|(_, at)| at.len() == 12).map_or(bound, |(what, _)| what)
}

/// What moved between two askings: from `Plan v2` to `Plan v3`, `Plan changed to v3`. None when nothing named did.
fn moved(was: &[String], now: &[String]) -> Option<String> {
    let old: Vec<_> = was.iter().filter_map(|b| stands(b)).collect();
    let (what, at) = now.iter().filter_map(|b| stands(b)).find(|(what, at)| old.iter().any(|(w, a)| w == what && a != at))?;
    Some(match (what, at.len()) {
        (_, 12) => format!("{what} changed"),
        ("head", _) => format!("The branch moved to {at}"),
        _ => format!("{what} changed to {at}"),
    })
}

/// A git patch as `patch_lines` reads one: a file's name in place of git's own header lines.
fn patch(diff: &str) -> String {
    let (mut out, mut header) = (String::new(), false);
    for line in diff.lines() {
        if let Some(names) = line.strip_prefix("diff --git ") {
            header = true;
            out += &format!("*** {}\n", names.rsplit_once(" b/").map_or(names, |(_, name)| name));
            continue;
        }
        header &= !line.starts_with("@@");
        if !header || line.starts_with("Binary ") {
            out += &format!("{line}\n");
        }
    }
    out
}

fn clock(at: i64) -> Option<String> {
    let at = jiff::Timestamp::from_second(at).ok()?;
    Some(at.to_zoned(jiff::tz::TimeZone::system()).strftime("%H:%M").to_string())
}

/// An approval given and asked for again: what it was of has changed since, so it no longer counts. What is said of
/// it, and the approval as it was.
fn lapsed(run: &Run) -> Option<(String, String)> {
    let ask = asked(run)?;
    // A step can ask more than one kind of question; the title tells them apart.
    let last = run.answered.iter().rev().find(|a| a.key.step == ask.key.step && a.title == ask.title)?;
    (last.pick == factory::Pick::Approve && last.key != ask.key).then(|| {
        // Not always one of the things named: a check or the worktree can have changed. Older answers name none.
        let said = moved(&last.bound, &ask.bound).unwrap_or_else(|| "What you approved has changed since".into());
        (format!("{said}. Your approval no longer counts."), format!("Approved {}", clock(last.at).unwrap_or_default()))
    })
}

/// The last review left: its attempt, slug, findings and how many of them block.
fn reviewed(run: &Run) -> Option<(&Attempt, &str, usize, usize)> {
    let mut reviews = run.steps.iter().flat_map(|s| &s.attempts).filter_map(|a| {
        a.evidence.iter().rev().find_map(|e| match e {
            Evidence::Review { slug, findings, blockers, .. } => Some((a, slug.as_str(), *findings, *blockers)),
            _ => None,
        })
    });
    reviews.next_back()
}

impl RunView {
    pub fn new(run: Run, cx: &mut Context<Self>) -> Self {
        let reason = Line::new("Reason", "", "Say why", cx);
        cx.subscribe(&reason, |v, _, _: &Entered, cx| v.send(cx)).detach();
        Self { run, picked: None, reason, sending: None, stopping: false, note: None, plan: None, open: vec![], scroll: ScrollHandle::new(), focus: cx.focus_handle(), focus_on_open: true }
    }

    pub fn say(&mut self, words: String, cx: &mut Context<Self>) {
        self.note = Some(Note::Said(words));
        cx.notify();
    }

    /// The run as it is now. A choice made on a question that moved on is let go, and that is said.
    pub fn set_run(&mut self, run: &Run, cx: &mut Context<Self>) {
        if self.run == *run {
            return;
        }
        let was = std::mem::replace(&mut self.run, run.clone());
        let same = was.ask.as_ref().map(|a| &a.key) == run.ask.as_ref().map(|a| &a.key);
        if !same && self.sending.is_none() {
            self.note = None;
            if let (Some((_, n)), Some(ask)) = (self.picked.take(), &was.ask) {
                self.stale(ask, n, run.ask.as_ref());
            }
        }
        self.stopping &= !run.state.over();
        cx.notify();
    }

    fn stale(&mut self, was: &Ask, n: usize, now: Option<&Ask>) {
        let said = match now {
            None => "This is no longer asked".into(),
            Some(now) => moved(&was.bound, &now.bound).filter(|_| was.key.step == now.key.step).unwrap_or_else(|| "The question changed".into()),
        };
        let label = was.options.get(n).map_or_else(String::new, |o| o.label.clone());
        (self.picked, self.note) = (None, Some(Note::Stale(said, label)));
    }

    fn choice(&self) -> Option<(&Ask, usize, &Choose)> {
        let ask = asked(&self.run)?;
        let (key, n) = self.picked.as_ref()?;
        (*key == ask.key).then_some(())?;
        Some((ask, *n, ask.options.get(*n)?))
    }

    pub fn pick(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ask) = asked(&self.run) else { return };
        let Some(option) = ask.options.get(n).filter(|_| self.sending.is_none()) else { return };
        if option.needs_reason {
            window.focus(&self.reason.read(cx).focus.clone(), cx);
            // The field and Send come last.
            self.scroll.scroll_to_bottom();
        }
        (self.picked, self.note) = (Some((ask.key.clone(), n)), None);
        cx.notify();
    }

    pub fn send(&mut self, cx: &mut Context<Self>) {
        if self.sending.is_some() || asked(&self.run).is_none() {
            return;
        }
        let Some((ask, n, option)) = self.choice() else { return self.say("Choose an option first.".into(), cx) };
        if option.pick == factory::Pick::Approve && matches!(self.plan, Some((_, _, None))) {
            return self.say("Its words are still being read. Send it once they show.".into(), cx);
        }
        let reason = if option.needs_reason { self.reason.read(cx).text().to_owned() } else { String::new() };
        if option.needs_reason && reason.is_empty() {
            return self.say("Say why first: it goes with your answer.".into(), cx);
        }
        let (ask, pick, dir) = (ask.clone(), option.pick, PathBuf::from(&self.run.root));
        let key = ask.key.clone();
        let task = cx.background_spawn(async move { factory::answer(&dir, &key, pick, &reason) });
        self.note = None;
        self.sending = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |v, cx| {
                v.sending = None;
                match result {
                    Ok(run) => {
                        v.picked = None;
                        v.reason.update(cx, |r, cx| drop(r.take(cx)));
                        cx.emit(Event::Changed(Box::new(run)));
                    }
                    Err(AnswerError::Stale { now }) => {
                        v.stale(&ask, n, now.as_deref());
                        // What is asked now, or the next reading takes the note for one on an older question.
                        v.run.ask = now.map(|a| *a);
                    }
                    // The choice stays, to send again.
                    Err(why) => v.note = Some(Note::Said(format!("{why}."))),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Carry on, or Stop: a call that gives the run back.
    fn act(&mut self, call: fn(&Path, &str) -> Result<Run, String>, cx: &mut Context<Self>) {
        if self.sending.is_some() {
            return;
        }
        let (dir, id) = (PathBuf::from(&self.run.root), self.run.id.clone());
        let task = cx.background_spawn(async move { call(&dir, &id) });
        (self.note, self.stopping) = (None, false);
        self.sending = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |v, cx| {
                v.sending = None;
                match result {
                    Ok(run) => cx.emit(Event::Changed(Box::new(run))),
                    Err(why) => v.note = Some(Note::Said(why)),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.modifiers.modified() {
            return;
        }
        let page = self.scroll.bounds().size.height * 0.9;
        let down = match e.keystroke.key.as_str() {
            "pageup" => -page,
            "pagedown" => page,
            "up" => px(-40.),
            "down" => px(40.),
            "home" => -self.scroll.max_offset().y,
            "end" => self.scroll.max_offset().y,
            _ => px(0.),
        };
        if down != px(0.) {
            let y = (self.scroll.offset().y - down).clamp(-self.scroll.max_offset().y, px(0.));
            self.scroll.set_offset(point(px(0.), y));
            cx.notify();
            return cx.stop_propagation();
        }
        // A digit typed in the reason is a word of it.
        if asked(&self.run).is_none() || self.reason.read(cx).focus.is_focused(window) {
            return;
        }
        match e.keystroke.key.as_str() {
            "enter" if !e.is_held && self.picked.is_some() => self.send(cx),
            key => match key.parse::<usize>() {
                Ok(n) if n > 0 => self.pick(n - 1, window, cx),
                _ => return,
            },
        }
        cx.stop_propagation();
    }

    /// Reads the plan that is to be approved, once for each version asked about.
    fn read_plan(&mut self, cx: &mut Context<Self>) {
        let ask = asked(&self.run).filter(|a| a.kind == AskKind::Approve);
        let note = ask.and_then(|a| {
            // As the question names it: an answer that came too late brings the next question before the step's own news.
            let version = a.bound.iter().find_map(|b| stands(b)?.1.strip_prefix('v')?.parse::<i64>().ok())?;
            let left = self.run.steps.iter().find(|s| s.id == a.key.step)?.attempts.last()?;
            left.evidence.iter().rev().find_map(|e| match e {
                Evidence::Note { slug, .. } => Some((slug.clone(), version)),
                _ => None,
            })
        });
        let Some((slug, version)) = note else { return self.plan = None };
        if self.plan.as_ref().is_some_and(|(s, v, _)| (s, *v) == (&slug, version)) {
            return;
        }
        self.plan = Some((slug.clone(), version, None));
        let root = PathBuf::from(&self.run.root);
        cx.spawn(async move |this, cx| {
            let from = slug.clone();
            let read = cx.background_spawn(async move {
                let dir = mallee::notes::repo_dir_in(&root).ok_or("this folder keeps no notes")?;
                let note = mallee::notes::Notes::open(&dir)?.version(&from, version)?.ok_or("its note is gone")?;
                Ok((note.0, note.2))
            });
            let read = read.await;
            this.update(cx, |v, cx| {
                if let Some((_, _, words)) = v.plan.as_mut().filter(|(s, v, _)| (s, *v) == (&slug, version)) {
                    *words = Some(read);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The words that are approved, all of them: they are read before the answer below.
    fn plan(&self, mono: &'static str, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        let (slug, version, words) = self.plan.as_ref()?;
        let slug = slug.clone();
        let open = div()
            .id("run-plan-open")
            .debug_selector(|| "run-plan-open".into())
            .role(Role::Button)
            .cursor_pointer()
            .hover(|s| s.underline())
            .child("Open its note")
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Event::Tab(Tab::Note(slug.clone())))));
        let step = asked(&self.run).map_or("", |a| self.step_title(&a.key.step));
        let head = div().flex().justify_between().mb(px(8.)).text_size(px(12.5)).text_color(t.t2).child(format!("{step} v{version}")).child(open);
        let quote = div().debug_selector(|| "run-plan".into()).mt(px(12.)).px(px(14.)).py(px(10.)).rounded(px(8.)).border_1().border_color(t.line2).text_size(px(14.)).line_height(px(21.)).child(head);
        Some(match words {
            None => quote.child(small("Reading it…", t)),
            Some(Err(why)) => quote.child(div().text_color(t.delt).child(format!("It could not be read: {why}."))),
            Some(Ok((title, body))) => quote.children(notes::words(title, body, mono, t, cx)),
        })
    }

    fn step_title<'a>(&'a self, id: &'a str) -> &'a str {
        self.run.setup.workflow.steps.iter().find(|s| s.id == id).map_or(id, |s| &s.title)
    }

    /// `Bug fix · a81c2e4 · this Mac · 19 of 30 min · returns 1 of 2`, and Stop while it runs.
    fn meta(&self, t: &Theme, cx: &Context<Self>) -> Div {
        let r = &self.run;
        let words = [
            r.setup.workflow.title.clone(),
            short(&r.setup.base.commit).to_owned(),
            r.setup.host.label.clone(),
            format!("{} of {} min", r.active_seconds / 60, r.limit_seconds / 60),
            format!("returns {} of {}", r.returns_used, r.returns_allowed),
        ];
        let live = !r.state.over() && r.state != RunState::Stopping;
        div()
            .flex()
            .items_center()
            .h(px(26.))
            .gap(px(10.))
            .mb(px(7.))
            .text_size(px(12.5))
            .text_color(t.t2)
            .child(div().debug_selector(|| "run-meta".into()).flex_1().min_w_0().truncate().child(words.join(" · ")))
            .when(live && !self.stopping, |d| {
                d.child(button("run-stop", "Stop run", Look::Plain, self.sending.is_none(), t).on_click(cx.listener(|v, _, _, cx| {
                    v.stopping = true;
                    cx.notify();
                })))
            })
            .when(live && self.stopping, |d| {
                d.child("Stop it? Its branch and commits stay.")
                    .child(button("run-stop-now", "Stop", Look::Danger, true, t).on_click(cx.listener(|v, _, _, cx| v.act(factory::stop, cx))))
                    .child(button("run-keep", "Keep going", Look::Plain, true, t).on_click(cx.listener(|v, _, _, cx| {
                        v.stopping = false;
                        cx.notify();
                    })))
            })
    }

    /// What an attempt left, in a word, and where it opens.
    pub(super) fn left(&self, step: &str, tries: usize, a: &Attempt) -> (String, Option<Event>) {
        let last = a.evidence.last();
        let opens = last.map(|e| match e {
            Evidence::Command { log, .. } => Event::Tab(Tab::File(log.into())),
            Evidence::Note { slug, .. } => Event::Tab(Tab::Note(slug.clone())),
            Evidence::Review { slug, .. } => Event::Review(Some(slug.clone())),
            Evidence::File { path } => Event::Tab(Tab::File(path.into())),
        });
        let word = match last {
            _ if a.added + a.removed > 0 => format!("+{} −{}", a.added, a.removed),
            Some(Evidence::Review { findings: 0, .. }) => "no findings".into(),
            Some(Evidence::Review { findings: 1, .. }) => "1 finding".into(),
            Some(Evidence::Review { findings, .. }) => format!("{findings} findings"),
            Some(Evidence::Note { version, .. }) => {
                // When this attempt's was answered, unless it is asked again: then the version that is asked about.
                let asked = self.run.ask.as_ref().is_some_and(|a| a.key.step == step);
                let at = self.run.answered.iter().rev().find(|x| x.key.step == step && x.key.attempt == a.number && !asked).map(|x| x.at);
                at.and_then(clock).unwrap_or_else(|| format!("v{version}"))
            }
            Some(Evidence::File { path }) => Path::new(path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned()),
            _ if tries > 1 => format!("attempt {}", a.number),
            Some(Evidence::Command { tests: Some(n), .. }) => format!("{n} tests"),
            Some(Evidence::Command { .. }) => "output".into(),
            None => String::new(),
        };
        (word, opens)
    }

    fn attempt_row(&self, id: String, row: Div, sub: Option<&Sub>, t: &Theme, cx: &Context<Self>) -> Stateful<Div> {
        let hover = t.hov;
        let sub = sub.cloned();
        let tag = id.clone();
        let row = row.id(SharedString::from(id)).debug_selector(move || tag).rounded(px(5.));
        match sub {
            Some(sub) => row
                .role(Role::Button)
                .aria_label(format!("Open {}", sub.name))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(div().flex().flex_none().w(px(12.)).justify_end().child(icon!("chev", t.t3).size(px(11.))))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Event::Sub(sub.clone())))),
            None => row,
        }
    }

    fn steps(&self, t: &Theme, cx: &Context<Self>) -> Div {
        let r = &self.run;
        let line = || div().flex().items_center().h(px(26.)).text_size(px(13.5));
        let glyph = |state, width: f32| div().flex().flex_none().w(px(width)).children(state_glyph(attempt_state(state, &r.state), t));
        let mut list = div().flex().flex_col();
        for (planned, step) in r.setup.steps.iter().zip(&r.steps) {
            let name = |color| div().flex_none().w(px(84.)).text_color(color).child(planned.step.title.clone());
            let Some(a) = step.attempts.last() else {
                let who = match (&step.skipped, &planned.by) {
                    (Some(why), _) => format!("skipped  — {why}"),
                    (None, By::Person) => "you".into(),
                    (None, By::Agent { role, .. }) => role.clone(),
                };
                let mark = div().flex_none().w(px(22.)).pl(px(3.)).child(if step.skipped.is_some() { "–" } else { "" });
                let row = line().debug_selector(|| format!("run-step-{}", step.id)).text_color(t.t3);
                list = list.child(row.child(mark).child(name(t.t3)).child(div().min_w_0().truncate().child(who)));
                continue;
            };
            // The question under the list is that step's row.
            if a.sub.is_none() && asked(r).is_some_and(|ask| ask.key.step == step.id) {
                continue;
            }
            // Passed on something that has changed since.
            let again = a.state == AttemptState::Passed && !step.passed;
            let (word, opens) = self.left(&step.id, step.attempts.len(), a);
            let word = if again { "runs again".into() } else { word };
            let who = a.sub.as_ref().map_or("you", |s| &s.name).to_owned();
            let id = step.id.clone();
            let row = line()
                .child(glyph(a.state, 22.))
                .child(name(if again { t.t3 } else { t.t1 }))
                .child(div().flex_none().text_color(t.t2).child(who))
                .child(div().flex_1().min_w_0().truncate().pl(px(9.)).text_color(t.t2).when(!a.line.is_empty(), |d| d.child(format!("— {}", a.line))))
                .when(!word.is_empty(), |row| {
                    let word = div().id("evidence").debug_selector(move || format!("run-left-{id}")).flex_none().pl(px(10.)).text_size(px(12.5)).text_color(t.t2).child(word);
                    row.child(match opens {
                        Some(opens) => word.role(Role::Button).cursor_pointer().hover(|s| s.underline()).on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(opens.clone());
                        })),
                        None => word,
                    })
                });
            list = list.child(self.attempt_row(format!("run-step-{}", step.id), row, a.sub.as_ref(), t, cx));
            let earlier = &step.attempts[..step.attempts.len() - 1];
            if earlier.is_empty() {
                continue;
            }
            let back = planned.step.on_fail.as_deref().map(|to| self.step_title(to));
            list = list.child(div().ml(px(22.)).pl(px(10.)).mb(px(6.)).border_l_1().border_color(t.line2).children(earlier.iter().map(|a| {
                let sub = a.sub.as_ref().map_or(String::new(), |s| format!(" · {}", s.name));
                let to = back.filter(|_| a.state == AttemptState::Failed).map_or(String::new(), |to| format!(" · returned to {to}"));
                let words = format!("Attempt {}{sub} — {}{to}", a.number, a.line);
                let row = line().text_size(px(13.)).text_color(t.t2).child(glyph(a.state, 20.)).child(div().flex_1().min_w_0().truncate().child(words));
                self.attempt_row(format!("run-step-{}-{}", step.id, a.number), row, a.sub.as_ref(), t, cx)
            })));
        }
        list
    }

    /// The last commands Mallee ran, as they ended.
    fn proof(&self, mono: &'static str, t: &Theme, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let r = &self.run;
        let command = |e: &&Evidence| matches!(e, Evidence::Command { .. });
        let tried = r.steps.iter().flat_map(|s| s.attempts.iter().map(move |a| (s, a))).filter(|(_, a)| a.evidence.iter().any(|e| command(&e)));
        let (head, by, evidence) = match tried.max_by_key(|(_, a)| a.started) {
            Some((s, a)) => (format!("Proof · {} attempt {}", self.step_title(&s.id), a.number), a.sub.as_ref().map(|s| s.name.clone()), &a.evidence),
            None if !r.prepared.is_empty() => ("Setup".into(), None, &r.prepared),
            None => return None,
        };
        let at = [Some(r.setup.host.label.clone()), r.setup.branch.clone().zip(r.head.as_deref()).map(|(b, h)| format!("{b} @ {}", short(h)))];
        let at = at.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let title = div()
            .flex()
            .items_center()
            .h(px(30.))
            .px(px(12.))
            .gap(px(8.))
            .border_b_1()
            .border_color(t.line)
            .text_size(px(12.5))
            .text_color(t.t2)
            .child(icon!("term", t.t2).size(px(13.)))
            .child(head)
            .child(div().flex_1().min_w_0().truncate().child(format!("· {at}")))
            .children(by);
        let mut body = div().flex().flex_col().px(px(12.)).py(px(8.)).font_family(mono).text_size(px(12.)).line_height(px(20.));
        for (i, e) in evidence.iter().filter(command).enumerate() {
            let Evidence::Command { argv, commit, exit, tests, expected, seconds, excerpt, log, .. } = e else { continue };
            let good = *exit == Some(0);
            let (color, word) = match (exit, tests) {
                (Some(0), Some(n)) => (t.addt, format!("{n} passed")),
                (Some(0), None) => (t.addt, "passed".into()),
                (Some(code), _) => (t.delt, format!("exit {code}")),
                (None, _) => (t.delt, "did not finish".into()),
            };
            let why = match (good, expected) {
                (false, true) => " · expected: it has no fix yet",
                (true, false) => " · it should have failed here",
                _ => "",
            };
            let log = PathBuf::from(log);
            body = body.child(
                div()
                    .id(("proof", i))
                    .debug_selector(move || format!("proof-{i}"))
                    .role(Role::Button)
                    .aria_label("Open the whole output")
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_none().text_color(t.t3).child("$"))
                    .child(div().min_w_0().truncate().child(factory::shown_line(argv)))
                    .child(div().flex_none().text_color(t.t3).child(format!("# {}", short(commit))))
                    .child(div().flex_none().text_color(color).child(word))
                    .child(div().flex_none().text_color(t.t3).child(format!("{why} · {}", took(*seconds)).trim_start_matches(" · ").to_owned()))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Event::Tab(Tab::File(log.clone()))))),
            );
            // What passed needs no reading; what failed as it should, only its end.
            if !good || !expected {
                let lines: Vec<&str> = excerpt.lines().collect();
                let from = lines.len().saturating_sub(if *expected { 3 } else { 20 });
                body = body.children(lines[from..].iter().map(|l| div().w_full().text_color(t.t2).child((*l).to_owned())));
            }
        }
        Some(
            div()
                .id("run-proof")
                .debug_selector(|| "run-proof".into())
                .mt(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(t.line2)
                .bg(t.code)
                .overflow_hidden()
                .child(title)
                .child(body),
        )
    }

    fn reading(&self, mono: &'static str, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        let r = &self.run;
        if r.path.is_empty() {
            return None;
        }
        let head = reviewed(r).map_or("Reading path".into(), |(a, _, findings, blockers)| {
            let who = a.sub.as_ref().map_or("The review", |s| &s.name);
            let blockers = if blockers == 0 { "no blockers".into() } else { format!("{blockers} blocking") };
            format!("{who}'s reading path · {blockers}, {findings} finding{}", if findings == 1 { "" } else { "s" })
        });
        let root = PathBuf::from(r.worktree.as_ref().unwrap_or(&r.root));
        let rows = r.path.iter().enumerate().map(|(i, stop)| {
            let file = root.join(&stop.file);
            div()
                .id(("reading", i))
                .debug_selector(move || format!("reading-{i}"))
                .role(Role::Button)
                .cursor_pointer()
                .hover(|s| s.underline())
                .flex()
                .gap(px(9.))
                .min_h(px(23.))
                .child(div().flex_none().text_color(t.t3).child((i + 1).to_string()))
                .child(div().flex_none().font_family(mono).text_size(px(12.5)).child(format!("{}:{}", stop.file, stop.line)))
                .child(div().min_w_0().text_color(t.t2).child(format!("— {}", stop.why)))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Event::Tab(Tab::File(file.clone())))))
        });
        Some(div().mt(px(14.)).child(small(head, t).text_color(t.t2).mb(px(6.))).children(rows))
    }

    /// A line over what the run says or asks, its words large under it.
    fn said(&self, mark: Option<Stateful<Div>>, lead: &str, bound: &str, question: &str, mono: &'static str, t: &Theme) -> Div {
        div()
            .mt(px(14.))
            .pt(px(14.))
            .border_t_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .child(
                div().flex().items_center().gap(px(6.)).text_size(px(12.5)).text_color(t.t2).children(mark).child(lead.to_owned()).when(!bound.is_empty(), |d| {
                    d.child(div().text_color(t.t3).child(format!("· {bound}")))
                }),
            )
            .children(question.lines().enumerate().map(|(i, l)| {
                // Under the question itself, what it is about.
                let l = div().w_full().child(rich(l, t, mono));
                if i == 0 { l.mt(px(6.)).text_size(px(17.)).line_height(px(25.)).font_weight(FontWeight::SEMIBOLD) } else { l.text_size(px(14.)).line_height(px(21.)) }
            }))
    }

    fn ask(&self, ask: &Ask, mono: &'static str, t: &Theme, cx: &Context<Self>) -> Div {
        let picked = self.choice().map(|(_, n, _)| n);
        let why = match ask.recommend.and_then(|p| ask.options.iter().find(|o| o.pick == p)) {
            Some(o) => format!("**koala recommends {}.** {}", o.label, ask.why),
            None => ask.why.clone(),
        };
        let mut body = self.said(state_glyph(State::Waiting, t), &ask.title, &ask.bound.iter().map(|b| shown(b)).collect::<Vec<_>>().join(" · "), &ask.question, mono, t).debug_selector(|| "run-ask".into());
        if !ask.why.is_empty() {
            body = body.child(div().mt(px(6.)).text_size(px(14.)).line_height(px(21.)).text_color(t.t2).child(rich(&why, t, mono)));
        }
        if let Some(diff) = &ask.diff {
            let diff = patch(diff);
            let rows = patch_lines(&diff).into_iter().map(|line| match line {
                PatchLine::File(f) => code_row(None, None, div().text_color(t.t2).child(f.to_owned()), t),
                PatchLine::Gap => code_row(None, None, div().child("…"), t),
                PatchLine::Line { number, sign, body } => code_row(number, Some(sign), div().child(body.to_owned()), t),
            });
            let block = div().id("run-diff").mt(px(10.)).py(px(6.)).max_h(px(320.)).overflow_y_scroll().rounded(px(8.)).bg(t.code).font_family(mono).text_size(px(12.));
            body = body.child(block.children(rows));
        }
        body = body.children(self.plan(mono, t, cx)).child(div().h(px(10.)));
        let hover = t.hov;
        for (n, o) in ask.options.iter().enumerate() {
            let on = picked == Some(n);
            body = body.child(
                div()
                    .id(("run-option", n))
                    .debug_selector(move || format!("run-option-{}", n + 1))
                    .role(Role::Button)
                    .aria_label(o.label.clone())
                    .aria_selected(on)
                    .cursor_pointer()
                    .min_h(px(38.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(11.))
                    .rounded(px(8.))
                    .text_size(px(15.))
                    .line_height(px(21.))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .when(on, |r| r.border_color(t.tint).bg(t.tint_s))
                    .when(!on, |r| r.hover(move |s| s.bg(hover)))
                    .child(div().min_w(px(10.)).text_size(px(12.)).text_color(if on { t.tint_t } else { t.t3 }).child((n + 1).to_string()))
                    .child(div().flex_1().min_w_0().child(o.label.clone()))
                    .child(div().max_w(gpui::relative(0.55)).text_size(px(12.5)).line_height(px(17.)).text_color(t.t3).child(o.consequence.clone()))
                    .on_click(cx.listener(move |v, _, window, cx| v.pick(n, window, cx))),
            );
        }
        let sending = self.sending.is_some();
        let label = format!("{} koala on {}", if sending { "Sending to" } else { "Send to" }, self.run.setup.host.label);
        body.when(self.choice().is_some_and(|(_, _, o)| o.needs_reason), |b| b.child(div().mt(px(8.)).child(self.reason.clone()))).child(
            div()
                .mt(px(14.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(button("run-send", label, Look::Main, !sending, t).on_click(cx.listener(|v, _, _, cx| v.send(cx))))
                .when(self.run.worktree.is_some(), |d| {
                    d.child(button("run-review", "Open Review", Look::Plain, true, t).on_click(cx.listener(|v, _, _, cx| {
                        let slug = reviewed(&v.run).map(|(_, slug, ..)| slug.to_owned());
                        cx.emit(Event::Review(slug));
                    })))
                }),
        )
    }

    /// Where the run stands when it asks nothing itself.
    fn standing(&self, mono: &'static str, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        let mark = |state| state_glyph(state, t);
        let sent = self.sending.is_none();
        Some(match &self.run.state {
            RunState::NeedsYou => {
                let sub = self.run.attempt().filter(|a| a.state == AttemptState::Asking)?.sub.clone()?;
                let step = self.step_title(self.run.at.as_deref().unwrap_or_default());
                let open = format!("Open {}", sub.name);
                self.said(mark(State::Waiting), step, &format!("{} asks you", sub.name), "Answer it in its thread. The run goes on from there.", mono, t)
                    .child(div().mt(px(12.)).flex().child(button("run-open-sub", open, Look::Main, true, t).on_click(cx.listener(move |_, _, _, cx| cx.emit(Event::Sub(sub.clone()))))))
            }
            RunState::Unknown { why } => self
                .said(mark(State::Waiting), "Not known", "nothing new starts until it is", why, mono, t)
                .child(div().mt(px(12.)).flex().child(button("run-carry-on", "Carry on", Look::Main, sent, t).on_click(cx.listener(|v, _, _, cx| v.act(factory::open, cx))))),
            RunState::Stopping => self.said(mark(State::Working), "Stopping", "", "Ending what still runs. Its branch and commits stay.", mono, t),
            RunState::Stopped { why } => self.said(None, "Stopped", "its branch and commits stay", why, mono, t),
            RunState::Finished { ends } => {
                let done = self.said(mark(State::Done), "Finished", "", ends, mono, t);
                match &self.run.pr_draft {
                    Some(draft) => {
                        let copied = draft.clone();
                        done.child(div().mt(px(6.)).text_color(t.t2).child("Pushing and opening the pull request stay yours. Its text, to copy:"))
                            .child(div().debug_selector(|| "run-pr".into()).mt(px(10.)).p(px(12.)).rounded(px(8.)).bg(t.code).font_family(mono).text_size(px(12.)).line_height(px(19.)).child(draft.clone()))
                            .child(div().mt(px(10.)).flex().child(button("run-copy", "Copy", Look::Plain, true, t).on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                            })))
                    }
                    None => done,
                }
            }
            RunState::Preparing => small("Making its worktree and running the project's setup…", t).mt(px(12.)),
            RunState::Working => return None,
        })
    }

    /// A finished run closes its agents, but not one that asks, waits for a sign-in or still has work.
    fn still_open(&self, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        // The others are only just being closed, at first.
        let settled = mallee::session::now() - self.run.changed > 10;
        let left = || self.open.iter().filter(|(_, state)| settled || *state == State::Waiting);
        let rows = left().map(|(sub, state)| {
            let word = match state {
                State::Waiting => "waits for you",
                State::Working => "still works",
                _ => "not closed yet",
            };
            let row = div().flex().items_center().h(px(26.)).child(div().flex().flex_none().w(px(22.)).children(state_glyph(*state, t))).child(div().flex_none().child(sub.name.clone())).child(div().flex_1().min_w_0().truncate().pl(px(9.)).text_color(t.t2).child(word));
            self.attempt_row(format!("run-open-{}", sub.name), row, Some(sub), t, cx)
        });
        (matches!(self.run.state, RunState::Finished { .. }) && left().next().is_some()).then(|| div().mt(px(14.)).child(small("Still open", t).text_color(t.t2).mb(px(4.))).children(rows))
    }

    fn noted(&self, t: &Theme) -> Option<AnyElement> {
        let note = div().debug_selector(|| "run-note".into()).mt(px(12.)).text_color(t.t2);
        let (said, was) = match &self.note {
            Some(Note::Said(words)) => return Some(note.child(words.clone()).into_any_element()),
            Some(Note::Stale(moved, label)) => (format!("{moved}. Your answer was not sent."), label.clone()),
            None => lapsed(&self.run)?,
        };
        Some(
            note.child(div().text_size(px(16.)).line_height(px(23.)).font_weight(FontWeight::SEMIBOLD).text_color(t.t1).child(said))
                .child(div().mt(px(4.)).flex().justify_between().opacity(0.5).child(was).child("stale"))
                .into_any_element(),
        )
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl RunView {
    /// The last command's output, `Open Review` or Stop, as pressed.
    pub fn proof_press(&mut self, what: &str, cx: &mut Context<Self>) {
        let log = self.run.steps.iter().flat_map(|s| &s.attempts).flat_map(|a| &a.evidence).rev().find_map(|e| match e {
            Evidence::Command { log, .. } => Some(PathBuf::from(log)),
            _ => None,
        });
        match what {
            "log" => cx.emit(Event::Tab(Tab::File(log.expect("a command")))),
            "review" => cx.emit(Event::Review(reviewed(&self.run).map(|(_, slug, ..)| slug.to_owned()))),
            _ => self.act(factory::stop, cx),
        }
    }

    pub fn proof_reason(&mut self, words: &str, cx: &mut Context<Self>) {
        self.reason.update(cx, |r, cx| r.set(words, cx));
        cx.notify();
    }
}

#[cfg(test)]
impl RunView {
    pub fn note_words(&self) -> String {
        match &self.note {
            Some(Note::Said(words)) => words.clone(),
            Some(Note::Stale(moved, _)) => format!("{moved}. Your answer was not sent."),
            None => lapsed(&self.run).map_or_else(String::new, |(said, _)| said),
        }
    }

    pub fn reason(&self, cx: &gpui::App) -> String {
        self.reason.read(cx).text().to_owned()
    }

    pub fn still_reading(&mut self) {
        self.plan.as_mut().expect("a plan").2 = None;
    }

    pub fn plan_words(&self) -> Option<Result<String, String>> {
        self.plan.as_ref()?.2.clone().map(|r| r.map(|(_, body)| body))
    }

    pub fn chosen(&self) -> Option<usize> {
        self.choice().map(|(_, n, _)| n)
    }
}

impl Render for RunView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.focus_on_open) {
            window.focus(&self.focus, cx);
        }
        // The field goes with its question, and must not take the keyboard along.
        if !self.choice().is_some_and(|(_, _, o)| o.needs_reason) && self.reason.read(cx).focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        self.read_plan(cx);
        let mono = crate::theme::mono(cx);
        let t = cx.global::<Theme>().clone();
        let column = div()
            .w_full()
            .max_w(px(720.))
            .pt(px(13.))
            .pb(px(40.))
            .child(self.meta(&t, cx))
            .child(self.steps(&t, cx))
            .children(self.proof(mono, &t, cx))
            .children(self.reading(mono, &t, cx))
            .children(self.noted(&t))
            .children(match asked(&self.run) {
                Some(ask) => Some(self.ask(ask, mono, &t, cx)),
                None => self.standing(mono, &t, cx),
            })
            .children(self.still_open(&t, cx));
        div()
            .id("run-page")
            .debug_selector(|| "run-page".into())
            .role(Role::Document)
            .aria_label(title(&self.run).to_owned())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            // Its own height, or there is nothing to scroll.
            .items_start()
            .justify_center()
            .px(px(52.))
            .text_size(px(13.5))
            .line_height(px(20.))
            .text_color(t.t1)
            .child(column)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_moved_is_named_only_when_the_question_names_it() {
        let moved = |was: &[&str], now: &[&str]| moved(&was.iter().map(|b| (*b).to_owned()).collect::<Vec<_>>(), &now.iter().map(|b| (*b).to_owned()).collect::<Vec<_>>());
        assert_eq!(moved(&["Plan v2"], &["Plan v3"]).as_deref(), Some("Plan changed to v3"));
        assert_eq!(moved(&["head 3f9e1c2"], &["head 166fec1", "proof.txt 0a1b2c3d4e5f"]).as_deref(), Some("The branch moved to 166fec1"));
        assert_eq!(moved(&["head 3f9e1c2", "proof.txt 0a1b2c3d4e5f"], &["head 3f9e1c2", "proof.txt ffffffffffff"]).as_deref(), Some("proof.txt changed"));
        assert_eq!(moved(&["Plan v2"], &["Plan v2", "The worktree has changes that are not committed"]), None);
        assert_eq!(moved(&["The evidence proof.txt is gone"], &["The worktree has changes that are not committed"]), None);
        assert_eq!(moved(&[], &["Plan v2"]), None, "an older answer");
        assert_eq!((shown("proof.txt 0a1b2c3d4e5f"), shown("Plan v2"), shown("tests/a.sh")), ("proof.txt", "Plan v2", "tests/a.sh"));
    }

    #[test]
    fn a_patchs_header_is_its_files_name() {
        let diff = "diff --git a/t/a.sh b/t/a.sh\nnew file mode 100644\nindex 0..5\n--- /dev/null\n+++ b/t/a.sh\n@@ -0,0 +1,2 @@\n+one\n--- kept\ndiff --git a/b b/b\nBinary files a/b and b/b differ\n";
        assert_eq!(patch(diff), "*** t/a.sh\n@@ -0,0 +1,2 @@\n+one\n--- kept\n*** b\nBinary files a/b and b/b differ\n");
    }
}
