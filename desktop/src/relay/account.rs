//! The account: its session, its own devices and recovery kit, and its organizations.
use super::{
    Me, Relay,
    api::{DeviceStep, Step},
    blank,
    form::{Entered, Line, Look, button, hex, small},
    headed,
    steps::{Done, Offer, Steps},
};
use crate::Theme;
use gpui::{Context, Div, Entity, EventEmitter, FontWeight, Task, Window, div, prelude::*, px};
use mallee::relay::ui::{AccountInfo, OrgAction, OrgRow, OwnDevice, valid_name};

pub(crate) struct OpenOrg(pub String);

pub(crate) struct Account {
    relay: Entity<Relay>,
    me: Me,
    info: AccountInfo,
    steps: Entity<Steps>,
    devices: Option<Result<Vec<OwnDevice>, String>>,
    read: Option<Task<()>>,
    /// The fingerprint read from the other device's screen.
    other: Entity<Line>,
    new_org: Entity<Line>,
}

impl EventEmitter<OpenOrg> for Account {}

impl Account {
    pub fn new(relay: Entity<Relay>, me: Me, cx: &mut Context<Self>) -> Self {
        cx.observe(&relay, |_, _, cx| cx.notify()).detach();
        let steps = cx.new(|cx| Steps::new(me.clone(), cx));
        cx.subscribe(&steps, |v, _, Done(step): &Done, cx| {
            // The relay ended every session with the lost device's.
            if matches!(step, Step::Devices(DeviceStep::Replace(_))) {
                return v.relay.update(cx, |r, cx| r.leave(Some("The lost device is replaced. Sign in again.".into()), cx));
            }
            v.other.update(cx, |l, cx| drop(l.take(cx)));
            v.new_org.update(cx, |l, cx| drop(l.take(cx)));
            v.load(cx);
            v.relay.update(cx, |r, cx| r.refresh(cx));
        })
        .detach();
        let other = Line::new("The other device's fingerprint", "all 64 digits", "", cx);
        let new_org = Line::new("New organization", "lowercase name", "", cx);
        cx.subscribe(&new_org, |v, _, _: &Entered, cx| v.create(cx)).detach();
        let mut page =
            Self { relay, info: me.info.clone(), me, steps, devices: None, read: None, other, new_org };
        page.load(cx);
        page
    }

    #[cfg(any(test, all(debug_assertions, feature = "proof")))]
    pub fn settled(&self, cx: &gpui::App) -> bool {
        let steps = self.steps.read(cx);
        self.read.is_none() && (steps.busy.is_none() || steps.prompter.read(cx).open())
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let read = self.me.ask(|api| (api.info(), api.devices()));
        self.read = Some(cx.spawn(async move |this, cx| {
            let Some((info, devices)) = read.get().await else { return };
            this.update(cx, |v, cx| {
                (v.info, v.devices, v.read) = (info, Some(devices), None);
                cx.notify();
            })
            .ok();
        }));
    }

    fn offer(&mut self, offer: Offer, cx: &mut Context<Self>) {
        self.steps.update(cx, |s, cx| s.offer(offer, cx));
    }

    fn sign_out(&self, here_alone: bool, cx: &mut Context<Self>) {
        self.relay.update(cx, |r, cx| r.sign_out(here_alone, cx));
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let org = self.new_org.read(cx).text().to_owned();
        self.steps.update(cx, |s, cx| {
            if valid_name(&org) {
                s.run(Step::Org(org, OrgAction::Create {}), "Organization created. You own it.", cx);
            } else {
                s.note = Some(("Organization names use lowercase letters, digits, - or _, and start with a letter.".into(), true));
                cx.notify();
            }
        });
    }

    /// Trust the device whose fingerprint was typed, or on a new device name one that is trusted already.
    fn other(&mut self, step: fn(String) -> DeviceStep, ask: &'static str, about: &'static str, yes: &'static str, cx: &mut Context<Self>) {
        let typed: String = self.other.read(cx).text().chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        if typed.len() != 64 || !typed.chars().all(|c| c.is_ascii_hexdigit()) {
            return self.steps.update(cx, |s, cx| {
                s.note = Some(("Type all 64 digits of the other device's fingerprint, as its own screen shows them.".into(), true));
                cx.notify();
            });
        }
        let offer = Offer {
            step: Step::Devices(step(typed.clone())),
            ask: ask.into(),
            about: about.into(),
            fingerprint: Some(typed),
            yes,
            danger: false,
        };
        self.offer(offer, cx);
    }

    fn devices(&self, mono: &'static str, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let part = headed("Your devices");
        let Some(own) = &self.info.fingerprint else {
            return part.child(small("This device's key is locked. Unlock your keychain and sign in again.", t));
        };
        let listed = matches!(&self.devices, Some(Ok(d)) if d.iter().any(|d| d.current));
        let part = part
            .child(small("Read a device's fingerprint from its own screen, aloud or side by side, whenever someone adds it.", t))
            .when(!listed, |p| p.child(div().child("This device")).child(hex(own, mono, t)));
        let devices = match &self.devices {
            None => return part.child(small("Reading your devices…", t)),
            Some(Err(e)) => return part.child(div().text_color(t.delt).child(e.clone())),
            Some(Ok(devices)) => devices,
        };
        if devices.is_empty() {
            let offer = {
                let own = own.clone();
                move || Offer {
                    step: Step::Devices(DeviceStep::Init(own.clone())),
                    ask: "Make this the account's first device?".into(),
                    about: "You get a recovery kit, shown once. Have somewhere offline to write it down.".into(),
                    fingerprint: Some(own.clone()),
                    yes: "Set up this device",
                    danger: false,
                }
            };
            return part
                .child(small("No device is set up yet. The first one makes your recovery kit, and lets you create or join organizations.", t))
                .child(div().flex().child(
                    button("device-init", "Set up this device…", Look::Main, true, t)
                        .on_click(cx.listener(move |v, _, _, cx| v.offer(offer(), cx))),
                ));
        }
        let now = mallee::session::now();
        let here = devices.iter().any(|d| d.current);
        let part = part.children(devices.iter().map(|d| {
            let (retire, replace) = (d.fingerprint.clone(), d.fingerprint.clone());
            let left = (d.expires - now).max(0) / 86400;
            let state = if d.expired { "expired".to_owned() } else { format!("{left} days left") };
            div()
                .flex()
                .items_start()
                .gap(px(14.))
                .child(div().w(px(430.)).flex_none().child(hex(&d.fingerprint, mono, t)))
                .child(div().flex_1().child(if d.current { "This device" } else { "Another device" }).child(small(state, t)))
                .when(!d.current && here, |r| {
                    r.child(button(format!("retire-{}", d.fingerprint), "Remove…", Look::Danger, true, t).on_click(cx.listener(
                        move |v, _, _, cx| {
                            let offer = Offer {
                                step: Step::Devices(DeviceStep::Retire(retire.clone())),
                                ask: "Remove this device from your account?".into(),
                                about: "Its sessions end now and its key can never be used again.".into(),
                                fingerprint: Some(retire.clone()),
                                yes: "Remove it",
                                danger: true,
                            };
                            v.offer(offer, cx);
                        },
                    )))
                })
                .when(!here, |r| {
                    r.child(button(format!("replace-{}", d.fingerprint), "I lost it…", Look::Plain, true, t).on_click(cx.listener(
                        move |v, _, _, cx| {
                            let offer = Offer {
                                step: Step::Devices(DeviceStep::Replace(replace.clone())),
                                ask: "Replace this lost device with the one you are on?".into(),
                                about: "You need your recovery kit and password. You get a new kit, and every session of this account ends, this one too.".into(),
                                fingerprint: Some(replace.clone()),
                                yes: "Replace it",
                                danger: true,
                            };
                            v.offer(offer, cx);
                        },
                    )))
                })
        }));
        if !here {
            return part
                .child(small("This device is not added yet. Type the fingerprint of a device you still have, then approve this one there within 15 minutes.", t))
                .child(div().max_w(px(560.)).child(self.other.clone()))
                .child(div().flex().child(button("device-request", "Ask to be added…", Look::Main, true, t).on_click(cx.listener(
                    |v, _, _, cx| {
                        let about = "Compare these digits with that device's own screen.";
                        v.other(DeviceStep::Request, "Is this the device you already use?", about, "It matches: ask it", cx);
                    },
                ))));
        }
        let expires = devices.iter().find(|d| d.current).map_or(0, |d| d.expires);
        part.child(div().max_w(px(560.)).pt(px(6.)).child(self.other.clone()))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(button("device-approve", "Add that device…", Look::Main, true, t).on_click(cx.listener(|v, _, _, cx| {
                        let about = "Compare these digits with the new device's own screen, not with anything the relay shows.";
                        v.other(DeviceStep::Approve, "Add this device to your account?", about, "It matches: add it", cx);
                    })))
                    .child(button("kit-new", "New recovery kit…", Look::Plain, true, t).on_click(cx.listener(|v, _, _, cx| {
                        let offer = Offer {
                            step: Step::Devices(DeviceStep::Backup),
                            ask: "Replace your recovery kit?".into(),
                            about: "You need your current kit and your password. The old kit then stops working.".into(),
                            fingerprint: None,
                            yes: "Make a new kit",
                            danger: false,
                        };
                        v.offer(offer, cx);
                    })))
                    .child(button("kit-check", "Check my kit", Look::Plain, true, t).on_click(cx.listener(|v, _, _, cx| {
                        v.steps.update(cx, |s, cx| s.run(Step::Devices(DeviceStep::Check), "Your kit is the current one.", cx));
                    })))
                    .when(expires - now < 60 * 86400, |d| {
                        d.child(button("device-renew", "Renew this device", Look::Plain, true, t).on_click(cx.listener(|v, _, _, cx| {
                            v.steps.update(cx, |s, cx| s.run(Step::Devices(DeviceStep::Renew), "Renewed for a year.", cx));
                        })))
                    }),
            )
    }

    fn orgs(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let part = headed("Organizations");
        let ready = matches!(&self.devices, Some(Ok(d)) if d.iter().any(|d| d.current));
        if !ready {
            return part.child(small("Set up this device first.", t));
        }
        let relay = self.relay.read(cx);
        let part = part.children(relay.orgs().iter().map(|o| self.org(o, cx)));
        part.when(relay.orgs().is_empty(), |p| p.child(small("None yet. An owner can invite you by your account name.", t))).child(
            div()
                .flex()
                .items_end()
                .gap(px(8.))
                .child(div().w(px(300.)).child(self.new_org.clone()))
                .child(button("org-create", "Create", Look::Plain, true, t).h(px(36.)).on_click(cx.listener(|v, _, _, cx| v.create(cx)))),
        )
    }

    fn org(&self, o: &OrgRow, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let (name, org) = (o.org.clone(), o.org.clone());
        let state = match (o.role, o.approved) {
            (None, _) => "invited you",
            (Some(_), false) => "waits for an administrator to approve this device",
            (Some(role), true) => role.name(),
        };
        let row = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(32.))
            .child(div().font_weight(FontWeight::MEDIUM).child(name.clone()))
            .child(div().flex_1().child(small(state, t)));
        match (o.role, o.approved) {
            (None, _) => row.child(button(format!("accept-{name}"), "Join", Look::Main, true, t).on_click(cx.listener(move |v, _, _, cx| {
                let step = Step::Org(org.clone(), OrgAction::Accept {});
                v.steps.update(cx, |s, cx| s.run(step, "Joined. An administrator now approves this device.", cx));
            }))),
            (_, false) => row.child(button(format!("ask-{name}"), "Ask again", Look::Plain, true, t).on_click(cx.listener(
                move |v, _, _, cx| {
                    let step = Step::Org(org.clone(), OrgAction::RequestDevice {});
                    v.steps.update(cx, |s, cx| s.run(step, "Asked. Read them this device's fingerprint.", cx));
                },
            ))),
            _ => row.child(
                button(format!("open-{name}"), "Open", Look::Plain, true, t)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenOrg(org.clone())))),
            ),
        }
    }
}

impl Render for Account {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mono = crate::theme::mono(cx);
        let t = cx.global::<Theme>();
        let relay = self.relay.read(cx);
        let at = match &self.info.unpinned {
            Some(_) => "a relay that is not pinned here".into(),
            None => self.info.remote.clone().unwrap_or_else(|| mallee::places::this_host().into()),
        };
        let until = jiff::Timestamp::from_second(self.info.expires)
            .map(|at| at.to_zoned(jiff::tz::TimeZone::system()).strftime("%A %H:%M").to_string())
            .unwrap_or_default();
        let idle = relay.leaving.is_none();
        blank("account-page").child(
            div()
                .w(px(720.))
                .pt(px(36.))
                .pb(px(60.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(19.)).line_height(px(26.)).font_weight(FontWeight::SEMIBOLD).child(self.info.name.clone()))
                .child(small(format!("Signed in to {at} until {until}"), t))
                .child(div().flex().child(
                    button("sign-out", if idle { "Sign out" } else { "Signing out…" }, Look::Plain, idle, t)
                        .on_click(cx.listener(|v, _, _, cx| v.sign_out(false, cx))),
                ))
                .children(self.info.unpinned.clone().filter(|_| relay.stuck.is_none()).map(|why| div().text_color(t.delt).child(why)))
                .when_some(relay.stuck.clone(), |d, why| {
                    d.child(div().text_color(t.delt).child(why))
                        .child(small("You can sign out on this machine alone. The relay ends the session itself within 24 hours.", t))
                        .child(div().flex().child(
                            button("forget", "Sign out here only", Look::Danger, idle, t)
                                .on_click(cx.listener(|v, _, _, cx| v.sign_out(true, cx))),
                        ))
                })
                .child(self.steps.clone())
                .child(self.devices(mono, cx))
                .child(self.orgs(cx)),
        )
    }
}
