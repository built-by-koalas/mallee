//! The relay in the app: who is signed in, and the pages shown in place of a thread. Nobody without a relay sees
//! more than the account row's way in, and nothing here asks the keychain until this machine has used one.
mod api;
mod form;
mod sign_in;

use crate::{Shell, Theme};
use api::{Api, Door};
use form::{Look, button, small};
use gpui::{Context, Div, Entity, FontWeight, Role, Task, Window, div, prelude::*, px, rgb};
use mallee::relay::ui::AccountInfo;
use sign_in::SignIn;
use std::sync::Arc;

pub(crate) struct Relay {
    door: Arc<dyn Door>,
    pub me: Option<Me>,
    /// Why nobody is signed in, when someone was or the keychain would not say.
    note: Option<String>,
    task: Option<Task<()>>,
}

#[derive(Clone)]
pub(crate) struct Me {
    api: Arc<dyn Api>,
    pub info: AccountInfo,
}

impl Relay {
    fn new(door: Arc<dyn Door>, cx: &mut Context<Self>) -> Self {
        let read = door.clone();
        let read = cx.background_spawn(async move { Ok::<_, String>(read.signed_in()?.map(|api| Me { info: api.info(), api })) });
        let task = cx.spawn(async move |this, cx| {
            let me = read.await;
            this.update(cx, |r, cx| {
                match me {
                    Ok(me) => r.me = me,
                    Err(e) => r.note = Some(e),
                }
                cx.notify();
            })
            .ok();
        });
        Self { door, me: None, note: None, task: Some(task) }
    }

    fn enter(&mut self, api: Arc<dyn Api>, cx: &mut Context<Self>) {
        let read = cx.background_spawn(async move { Me { info: api.info(), api } });
        self.task = Some(cx.spawn(async move |this, cx| {
            let me = read.await;
            this.update(cx, |r, cx| {
                (r.me, r.note) = (Some(me), None);
                cx.notify();
            })
            .ok();
        }));
    }
}

/// The account: who, where, and until when.
pub(crate) struct Account {
    relay: Entity<Relay>,
    busy: Option<Task<()>>,
    /// Signing out failed: the relay may be gone, so the session can be forgotten here alone.
    stuck: Option<String>,
}

impl Account {
    fn new(relay: Entity<Relay>, cx: &mut Context<Self>) -> Self {
        cx.observe(&relay, |_, _, cx| cx.notify()).detach();
        Self { relay, busy: None, stuck: None }
    }

    fn sign_out(&mut self, here_alone: bool, cx: &mut Context<Self>) {
        let Some(me) = self.relay.read(cx).me.clone().filter(|_| self.busy.is_none()) else { return };
        let done = cx.background_spawn(async move { if here_alone { me.api.forget() } else { me.api.sign_out() } });
        self.busy = Some(cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |v, cx| {
                v.busy = None;
                match done {
                    Ok(()) => v.relay.update(cx, |r, cx| {
                        r.me = None;
                        cx.notify();
                    }),
                    Err(e) => v.stuck = Some(e),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }
}

impl Render for Account {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let Some(Me { info, .. }) = &self.relay.read(cx).me else { return div() };
        let at = info.remote.clone().unwrap_or_else(|| mallee::places::this_host().into());
        let until = jiff::Timestamp::from_second(info.expires)
            .map(|at| at.to_zoned(jiff::tz::TimeZone::system()).strftime("%H:%M").to_string())
            .unwrap_or_default();
        let idle = self.busy.is_none();
        div()
            .debug_selector(|| "account-page".into())
            .size_full()
            .flex()
            .justify_center()
            .text_size(px(13.5))
            .child(
                div()
                    .w(px(720.))
                    .pt(px(36.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().text_size(px(19.)).line_height(px(26.)).font_weight(FontWeight::SEMIBOLD).child(info.name.clone()))
                    .child(small(format!("Signed in to {at} until {until}"), t))
                    .child(div().flex().child(
                        button("sign-out", if idle { "Sign out" } else { "Signing out…" }, Look::Plain, idle, t)
                            .on_click(cx.listener(|v, _, _, cx| v.sign_out(false, cx))),
                    ))
                    .when_some(self.stuck.clone(), |d, why| {
                        d.child(div().text_color(t.delt).child(why))
                            .child(small("You can sign out on this machine alone. The relay ends the session itself within 24 hours.", t))
                            .child(div().flex().child(
                                button("forget", "Sign out here only", Look::Danger, idle, t)
                                    .on_click(cx.listener(|v, _, _, cx| v.sign_out(true, cx))),
                            ))
                    }),
            )
    }
}

/// What is shown in place of a thread.
#[derive(Clone)]
pub(crate) enum Page {
    SignIn(Entity<SignIn>),
    Account(Entity<Account>),
}

impl Page {
    pub fn view(&self) -> gpui::AnyElement {
        match self {
            Self::SignIn(v) => v.clone().into_any_element(),
            Self::Account(v) => v.clone().into_any_element(),
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            Self::SignIn(_) => "Sign in",
            Self::Account(_) => "Account",
        }
    }
}

/// A round picture with someone's initial.
pub(crate) fn initial(name: &str, size: f32) -> Div {
    // The first is the person's own, as in their threads.
    let letter: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    div()
        .size(px(size))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(0x5e6ad2))
        .text_color(rgb(0xffffff))
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(px(10.))
        .child(letter)
}

impl Shell {
    pub(crate) fn start_relay(&mut self, cx: &mut Context<Self>) {
        self.open_relay(Arc::new(api::Live { root: mallee::data_dir() }), cx);
    }

    fn open_relay(&mut self, door: Arc<dyn Door>, cx: &mut Context<Self>) {
        let relay = cx.new(|cx| Relay::new(door, cx));
        cx.observe(&relay, |shell, relay, cx| {
            // Signed out, here or by the relay: its pages have nothing to show.
            if relay.read(cx).me.is_none() && !matches!(shell.page, None | Some(Page::SignIn(_))) {
                shell.page = None;
            }
            cx.notify();
        })
        .detach();
        self.relay = Some(relay);
    }

    /// The account row: its page, or the way in.
    pub(crate) fn open_account(&mut self, cx: &mut Context<Self>) {
        let Some(relay) = self.relay.clone() else { return };
        let page = if relay.read(cx).me.is_some() {
            Page::Account(cx.new(|cx| Account::new(relay, cx)))
        } else {
            let (door, note) = (relay.read(cx).door.clone(), relay.read(cx).note.clone());
            let page = cx.new(|cx| SignIn::new(door, note, cx));
            cx.subscribe(&page, move |shell, _, event: &sign_in::Event, cx| {
                shell.page = None;
                if let sign_in::Event::In(api) = event {
                    relay.update(cx, |r, cx| r.enter(api.clone(), cx));
                }
                cx.notify();
            })
            .detach();
            Page::SignIn(page)
        };
        self.leave_new_thread(cx);
        (self.in_notes, self.page) = (false, Some(page));
        cx.notify();
    }

    pub(crate) fn account_row(&self, row: Div, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = cx.global::<Theme>();
        let me = self.relay.as_ref().and_then(|r| r.read(cx).me.as_ref());
        let hover = t.hov;
        let open = !self.in_notes && matches!(self.page, Some(Page::Account(_) | Page::SignIn(_)));
        let name = me.map_or("Sign in…", |m| &m.info.name).to_owned();
        row.id("account-row")
            .debug_selector(|| "account-row".into())
            .role(Role::Button)
            .aria_label(if me.is_some() { format!("Account {name}") } else { "Sign in to a relay, optional".into() })
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .when(open, |r| r.bg(t.sel))
            .when(!open, |r| r.hover(move |s| s.bg(hover)))
            .map(|r| match me {
                Some(me) => r.child(initial(&me.info.name, 18.)).child(div().min_w_0().flex_1().truncate().child(name)),
                None => r
                    .text_color(t.t2)
                    .child(div().min_w_0().flex_1().child(name))
                    .child(div().flex_none().text_size(px(12.)).text_color(t.t3).child("Optional")),
            })
            .on_click(cx.listener(|shell, _, _, cx| shell.open_account(cx)))
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl Shell {
    /// `MALLEE_DESKTOP_RELAY`: steps parted by `;` (`account`, `key:<keys>`, `type:<words>`, `wait:<ms>`, and `secret`,
    /// which types a made-up password), then prints `ready` and stays up to be photographed from outside.
    pub(crate) fn proof_relay(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(steps) = std::env::var("MALLEE_DESKTOP_RELAY") else { return false };
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        cx.spawn(async move |_, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(std::time::Duration::from_millis(ms));
            let window = cx.update(|cx| cx.windows()[0]);
            wait(2500).await;
            for step in steps.split(';').filter(|s| !s.is_empty()) {
                let (step, with) = step.split_once(':').unwrap_or((step, ""));
                let typed = if step == "secret" { "a made up password" } else { with };
                match step {
                    "account" => {
                        window.downcast::<Shell>().expect("shell").update(cx, |s, _, cx| s.open_account(cx)).ok();
                    }
                    "key" => {
                        let stroke = gpui::Keystroke::parse_with_os(with, cx.update(|cx| cx.platform_info().os));
                        window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke.expect("key"), cx)).ok();
                    }
                    "type" | "secret" => {
                        for c in typed.chars() {
                            let stroke = gpui::Keystroke {
                                key: if c == ' ' { "space".into() } else { c.to_string() },
                                key_char: Some(c.to_string()),
                                modifiers: Default::default(),
                            };
                            window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke, cx)).ok();
                        }
                    }
                    "wait" => wait(with.parse().expect("ms")).await,
                    _ => panic!("no step {step}"),
                }
                wait(400).await;
            }
            println!("ready");
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests;
