//! Sign in to a relay (frame `sign-in`): pick a pinned one or add one by comparing its origin, then sign in,
//! create an account, or set a new password with the recovery kit.
use super::{
    Me, Relay,
    api::Door,
    form::{Entered, Line, Look, Prompter, blocking, button, hex, labelled, small},
};
use crate::{Theme, icons::agent_icon};
use gpui::{Context, Div, Entity, EventEmitter, FontWeight, Role, Task, Window, div, prelude::*, px};
use mallee::relay::ui::{PASSWORD_RULE, RemoteInfo, valid_name, valid_password};
use std::sync::Arc;

pub(crate) enum Event {
    /// Signed in, or skipped.
    Close,
    /// Nothing runs any more.
    Rest,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    SignIn,
    SignUp,
    Recover,
}

pub(crate) struct SignIn {
    /// Keeps this page while a step runs, so leaving the page loses neither the step nor how it ended.
    app: Entity<Relay>,
    door: Arc<dyn Door>,
    remotes: Vec<RemoteInfo>,
    /// This machine keeps a relay of its own, listed first.
    hosts: bool,
    /// The relay picked, by name; None is this machine's own.
    relay: Option<String>,
    picking: bool,
    loaded: bool,
    /// A relay being added: its address asked, then its origin shown until the person says it matches.
    adding: bool,
    pub found: Option<RemoteInfo>,
    name: Entity<Line>,
    target: Entity<Line>,
    step: Step,
    account: Entity<Line>,
    pub password: Entity<Line>,
    again: Entity<Line>,
    pub prompter: Entity<Prompter>,
    busy: Option<(&'static str, Task<()>)>,
    /// What went wrong, or, when the flag is off, what went right.
    pub note: Option<(String, bool)>,
    pub focus_on_open: bool,
}

impl EventEmitter<Event> for SignIn {}

impl SignIn {
    pub fn new(app: Entity<Relay>, cx: &mut Context<Self>) -> Self {
        let (door, note) = (app.read(cx).door.clone(), app.read(cx).note.clone());
        let line = |this: &Entity<Line>, cx: &mut Context<Self>, go: fn(&mut Self, &mut Context<Self>)| {
            cx.subscribe(this, move |v, _, _: &Entered, cx| go(v, cx)).detach();
        };
        let name = Line::new("Name it", "lowercase name", "lab", cx);
        let target = Line::new("Relay address", "as in ssh relay@relay.example.net", "relay@relay.example.net", cx);
        let account = Line::new("Account", "lowercase name", "", cx);
        let password = Line::secret("Password", cx);
        let again = Line::secret("Password again", cx);
        for l in [&name, &target] {
            line(l, cx, Self::connect);
        }
        for l in [&account, &password, &again] {
            line(l, cx, Self::submit);
        }
        let mut page = Self {
            app,
            door,
            remotes: vec![],
            hosts: false,
            relay: None,
            picking: false,
            loaded: false,
            adding: false,
            found: None,
            name,
            target,
            step: Step::SignIn,
            account,
            password,
            again,
            prompter: cx.new(|_| Prompter::default()),
            busy: None,
            note: note.map(|n| (n, true)),
            focus_on_open: true,
        };
        page.read(None, cx);
        page
    }

    /// Runs `job` in the background with `word` on the button; `done` gets its answer.
    fn run<T: Send + 'static>(
        &mut self,
        word: &'static str,
        cx: &mut Context<Self>,
        job: impl FnOnce(&dyn Door) -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let door = self.door.clone();
        let page = cx.entity();
        self.app.update(cx, |r, _| r.page = Some(page));
        let answer = blocking(move || job(&*door));
        let task = cx.spawn(async move |this, cx| {
            let Ok(answer) = answer.recv().await else { return };
            this.update(cx, |v, cx| {
                v.busy = None;
                done(v, answer, cx);
                if v.busy.is_none() {
                    cx.emit(Event::Rest);
                }
                cx.notify();
            })
            .ok();
        });
        self.busy = Some((word, task));
        cx.notify();
    }

    pub fn busy(&self) -> bool {
        self.busy.is_some()
    }

    fn read(&mut self, pick: Option<String>, cx: &mut Context<Self>) {
        self.run("Reading…", cx, |d| (d.remotes(), d.hosts_relay()), move |v, (remotes, hosts), cx| {
            v.loaded = true;
            v.hosts = hosts;
            match remotes {
                Ok(remotes) => v.remotes = remotes,
                Err(e) => v.fail(e, cx),
            }
            v.relay = pick.or_else(|| v.remotes.first().map(|r| r.name.clone()).filter(|_| !v.hosts));
            v.adding = v.remotes.is_empty() && !v.hosts;
            v.focus_on_open = true;
        });
    }

    fn fail(&mut self, why: String, cx: &mut Context<Self>) {
        self.note = Some((why, true));
        cx.notify();
    }

    /// Asks the relay at the address for its origin. Nothing is kept until the person has compared it.
    fn connect(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let (name, target) = (self.name.read(cx).text().to_owned(), self.target.read(cx).text().to_owned());
        if target.is_empty() || !valid_name(&name) {
            return self.fail("Give its address, and a name in lowercase letters, digits, - or _.".into(), cx);
        }
        if self.remotes.iter().any(|r| r.name == name) {
            return self.fail(format!("There is a relay named {name} already."), cx);
        }
        self.note = None;
        self.run("Connecting…", cx, move |d| d.probe(&name, &target), |v, found, cx| match found {
            Ok(found) => v.found = Some(found),
            Err(e) => v.fail(e, cx),
        });
    }

    fn pin(&mut self, cx: &mut Context<Self>) {
        let Some(found) = self.found.clone().filter(|_| self.busy.is_none()) else { return };
        let name = found.name.clone();
        self.run("Adding…", cx, move |d| d.pin(&found), |v, done, cx| {
            v.found = None;
            match done {
                Ok(()) => v.read(Some(name), cx),
                Err(e) => v.fail(e, cx),
            }
        });
    }

    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        (self.step, self.note, self.focus_on_open) = (step, None, true);
        for secret in [&self.password, &self.again] {
            secret.update(cx, |l, cx| drop(l.take(cx)));
        }
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() || !self.loaded || self.adding {
            return;
        }
        let name = self.account.read(cx).text().to_owned();
        if !valid_name(&name) {
            return self.fail("Account names use lowercase letters, digits, - or _, and start with a letter. \"you\" is taken.".into(), cx);
        }
        let relay = self.relay.clone();
        self.note = None;
        if self.step == Step::Recover {
            let ask = self.prompter.update(cx, |p, cx| p.ask(cx));
            return self.run("Waiting…", cx, move |d| d.recover(&name, relay.as_deref(), ask), |v, done, cx| {
                v.prompter.update(cx, |p, cx| p.cancel(cx));
                match done {
                    Ok(()) => {
                        v.step(Step::SignIn, cx);
                        v.note = Some(("Password and recovery kit replaced. Sign in with the new password.".into(), false));
                    }
                    Err(e) => v.fail(e, cx),
                }
            });
        }
        // Both fields empty themselves whatever comes next: a password is held only while it is sent.
        let password = self.password.update(cx, |l, cx| l.take(cx));
        let again = self.again.update(cx, |l, cx| l.take(cx));
        self.focus_on_open = true;
        let new = self.step == Step::SignUp;
        if new && !valid_password(&password) {
            return self.fail(PASSWORD_RULE.into(), cx);
        }
        if new && *password != *again {
            return self.fail("The two passwords differ. Type them again.".into(), cx);
        }
        if password.is_empty() {
            return self.fail("Type your password.".into(), cx);
        }
        let word = if new { "Creating the account…" } else { "Signing in…" };
        self.run(
            word,
            cx,
            move |d| {
                if new {
                    d.sign_up(&name, &password, relay.as_deref()).map_err(|e| (false, e))?;
                }
                d.sign_in(&name, &password, relay.as_deref()).map(Me::new).map_err(|e| (new, e))
            },
            |v, done, cx| match done {
                Ok(me) => {
                    v.app.update(cx, |r, cx| r.enter(me, cx));
                    cx.emit(Event::Close);
                }
                Err((created, e)) => {
                    if created {
                        v.step = Step::SignIn;
                    }
                    v.fail(if created { format!("The account is made, but signing in failed: {e}") } else { e }, cx);
                }
            },
        );
    }

    fn relay_words(&self) -> (String, String) {
        match &self.relay {
            None => (mallee::places::this_host().into(), "its own relay".into()),
            Some(name) => {
                let target = self.remotes.iter().find(|r| r.name == *name).map_or("", |r| &r.target);
                (name.clone(), format!("ssh://{target}"))
            }
        }
    }

    fn picker(&self, mono: &'static str, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let hover = t.hov;
        let row = |name: String, at: String| {
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(9.))
                .child(div().flex_none().child(name))
                .child(div().min_w_0().truncate().font_family(mono).text_size(px(12.)).text_color(t.t3).child(at))
        };
        let (name, at) = self.relay_words();
        let mut choices = vec![];
        if self.hosts {
            choices.push((None, mallee::places::this_host().to_owned(), "its own relay".to_owned()));
        }
        choices.extend(self.remotes.iter().map(|r| (Some(r.name.clone()), r.name.clone(), format!("ssh://{}", r.target))));
        let option = |id: String| {
            div()
                .id(gpui::SharedString::from(id.clone()))
                .debug_selector(move || id)
                .role(Role::ListBoxOption)
                .flex()
                .items_center()
                .h(px(32.))
                .px(px(11.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(labelled("Relay", "", t))
            .child(
                div()
                    .id("relay-picker")
                    .debug_selector(|| "relay-picker".into())
                    .role(Role::ComboBox)
                    .aria_label("Relay")
                    .aria_expanded(self.picking)
                    .focusable()
                    .tab_stop(true)
                    .h(px(36.))
                    .px(px(11.))
                    .flex()
                    .items_center()
                    .rounded(px(7.))
                    .bg(t.code)
                    .border_1()
                    .border_color(t.line2)
                    .cursor_pointer()
                    .child(row(name, at))
                    .child(icon!("updown", t.t3).size(px(12.)))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.picking = !v.picking;
                        cx.notify();
                    })),
            )
            .when(self.picking, |d| {
                d.child(
                    div()
                        .rounded(px(7.))
                        .bg(t.pop)
                        .border_1()
                        .border_color(t.line2)
                        .overflow_hidden()
                        .children(choices.into_iter().map(|(pick, name, at)| {
                            let id = pick.as_ref().map_or("relay-own".into(), |name| format!("relay-at-{name}"));
                            option(id).child(row(name, at)).on_click(cx.listener(move |v, _, _, cx| {
                                (v.relay, v.picking, v.note) = (pick.clone(), false, None);
                                cx.notify();
                            }))
                        }))
                        .child(option("relay-add".into()).text_color(t.tint_t).child("Add a relay…").on_click(cx.listener(
                            |v, _, _, cx| {
                                (v.adding, v.picking, v.note, v.focus_on_open) = (true, false, None, true);
                                cx.notify();
                            },
                        ))),
                )
            })
    }

    /// The relay's address, then its origin to compare.
    fn add_form(&self, mono: &'static str, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let first = self.remotes.is_empty() && !self.hosts;
        let page = div().flex().flex_col().gap(px(16.));
        // Asking a relay who it is can be dropped. Adding it cannot: it may be written already.
        let pinning = self.found.is_some() && self.busy();
        let back = |words: &'static str| {
            button("relay-back", words, Look::Link, !pinning, t).text_color(t.t3).on_click(cx.listener(move |v, _, _, cx| {
                if v.found.is_some() && v.busy() {
                    return;
                }
                if v.found.take().is_none() {
                    v.adding = false;
                }
                (v.busy, v.note) = (None, None);
                cx.emit(Event::Rest);
                cx.notify();
            }))
        };
        if let Some(found) = &self.found {
            return page
                .child(small(
                    format!("{} answered. Compare this origin with the one whoever runs the relay gives you, over the phone or in person.", found.target),
                    t,
                ))
                .child(
                    div()
                        .debug_selector(|| "origin".into())
                        .p(px(11.))
                        .rounded(px(7.))
                        .bg(t.code)
                        .child(hex(&found.origin, mono, t)),
                )
                .child(self.main("It matches: add it", "relay-pin", Self::pin, cx))
                .child(back("It differs"));
        }
        page.child(self.target.clone())
            .child(self.name.clone())
            .child(self.main("Connect", "relay-connect", Self::connect, cx))
            .when(!first, |p| p.child(back("Back")))
    }

    fn main(&self, words: &'static str, id: &'static str, go: fn(&mut Self, &mut Context<Self>), cx: &Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let busy = self.busy.as_ref().map(|(word, _)| *word);
        button(id, busy.unwrap_or(words), Look::Main, busy.is_none(), t)
            .w_full()
            .h(px(34.))
            .rounded(px(7.))
            .text_size(px(13.5))
            .on_click(cx.listener(move |v, _, _, cx| go(v, cx)))
    }
}

impl Render for SignIn {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mono = crate::theme::mono(cx);
        if self.loaded && std::mem::take(&mut self.focus_on_open) {
            let first = if self.adding {
                &self.target
            } else if self.account.read(cx).text().is_empty() || self.step == Step::Recover {
                &self.account
            } else {
                &self.password
            };
            window.focus(&first.read(cx).focus.clone(), cx);
        }
        let t = cx.global::<Theme>();
        let asking = self.prompter.read(cx).open();
        let (title, about) = match (self.adding, self.step) {
            (true, _) => ("Add a relay", "A machine you or your team reach over SSH."),
            (_, Step::SignIn) => ("Sign in to Mallee Relay", "Connect an organization to share threads."),
            (_, Step::SignUp) => ("Create an account", "It lives on this relay only."),
            (_, Step::Recover) => ("Set a new password", "You need your recovery kit and a device this account already used."),
        };
        let skip = button("sign-in-skip", "Skip for now", Look::Link, true, t)
            .text_color(t.t3)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Close)));
        let form = div().flex().flex_col().gap(px(16.));
        let form = if !self.loaded {
            form
        } else if asking {
            form.child(self.prompter.clone())
        } else if self.adding {
            form.child(self.add_form(mono, cx)).child(div().flex().justify_end().child(skip))
        } else {
            let link = |id: &'static str, words: &'static str, step: Step| {
                button(id, words, Look::Link, true, t).on_click(cx.listener(move |v, _, _, cx| v.step(step, cx)))
            };
            let (words, other) = match self.step {
                Step::SignIn => ("Sign in", link("sign-up", "Create account…", Step::SignUp)),
                Step::SignUp => ("Create account", link("back-to-sign-in", "I have an account", Step::SignIn)),
                Step::Recover => ("Continue", link("back-to-sign-in", "Back to sign in", Step::SignIn)),
            };
            form.child(self.picker(mono, cx))
                .child(self.account.clone())
                .when(self.step != Step::Recover, |f| f.child(self.password.clone()))
                .when(self.step == Step::SignUp, |f| f.child(self.again.clone()).child(small(PASSWORD_RULE, t)))
                .child(self.main(words, "sign-in", Self::submit, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(other)
                        .child(skip),
                )
                .when(self.step == Step::SignIn, |f| {
                    f.child(link("forgot", "Forgot password…", Step::Recover).text_color(t.t3).justify_start())
                })
        };
        div()
            .id("sign-in-page")
            .debug_selector(|| "sign-in-page".into())
            // As Skip for now: a step under way goes on.
            .on_key_down(cx.listener(|_, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" && !e.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    cx.emit(Event::Close);
                }
            }))
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .text_size(px(13.5))
            .child(
                div()
                    .w(px(340.))
                    .pt(px(96.))
                    .pb(px(40.))
                    .flex()
                    .flex_col()
                    .child(div().flex().justify_center().child(agent_icon("koala", 34., t)))
                    .child(
                        div()
                            .pt(px(14.))
                            .text_center()
                            .text_size(px(19.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().pt(px(4.)).pb(px(28.)).text_center().text_color(t.t3).child(about))
                    .child(form)
                    .when_some(self.note.clone(), |d, (note, bad)| {
                        d.child(
                            div()
                                .debug_selector(|| "sign-in-note".into())
                                .pt(px(14.))
                                .text_size(px(12.5))
                                .text_color(if bad { t.delt } else { t.addt })
                                .child(note),
                        )
                    })
                    .child(
                        div()
                            .pt(px(24.))
                            .text_center()
                            .text_size(px(12.))
                            .text_color(t.t3)
                            .child("An account is optional. Local threads and notes work without one."),
                    ),
            )
    }
}
