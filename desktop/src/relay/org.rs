//! One organization (frames `tui-org` and `tui-org-log`): one list of members with their roles, groups and devices, the
//! groups, and the audit log on a page of its own. A member sees their own row and groups, and nothing they may not change.
use super::{
    Me, Relay,
    api::Step,
    blank,
    form::{Entered, Line, Look, button, hex, small},
    headed,
    steps::{Done, Offer, Steps},
};
use crate::{Theme, sidebar::menu::panel};
use gpui::{Context, Div, Entity, FontWeight, Stateful, Task, Window, deferred, div, prelude::*, px};
use mallee::relay::ui::{AccountInfo, AuditRow, Group, Member, Org, OrgAction, OrgDevice, Role, valid_name};

pub(crate) struct OrgPage {
    pub org: String,
    me: Me,
    pub steps: Entity<Steps>,
    read: Option<Result<Org, String>>,
    /// Newest first. Administrators only, read when asked for.
    audit: Option<Result<Vec<AuditRow>, String>>,
    task: Option<Task<()>>,
    audit_task: Option<Task<()>>,
    /// The audit log instead of the members.
    log: bool,
    /// The member whose row is open, on their devices.
    open: Option<String>,
    menu: Option<Menu>,
    /// The field shown under its button.
    adding: Option<Adding>,
    /// The group being edited.
    group: Option<String>,
    invite: Entity<Line>,
    new_group: Entity<Line>,
}

/// A menu on a member's row, by their name.
#[derive(Clone, PartialEq)]
enum Menu {
    Role(String),
    More(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Adding {
    Member,
    Group,
}

/// What the relay lets this device do to one member (`change` in mallee's `relay/org.rs`). It refuses the rest without
/// saying why, so the rest is not offered.
struct May {
    /// The roles they can have, their own among them. Empty when it is not this person's to change.
    roles: Vec<Role>,
    remove: bool,
    /// Their devices to approve and to withdraw, by signing key.
    approve: Vec<String>,
    withdraw: Vec<String>,
}

/// Still to be approved. One an owner recovered with can count as approved already, and yet do little until another
/// owner approves it.
fn waits(d: &OrgDevice) -> bool {
    d.requires_owner || !d.approved
}

impl May {
    fn of(view: &Org, m: &Member, me: &AccountInfo) -> Self {
        let own = m.name == me.name;
        let sound = |d: &OrgDevice| !waits(d) && d.fingerprint.is_some();
        // An owner back on a new device changes no roles and approves nothing until another owner approved it.
        let held = view.devices.iter().any(|d| d.requires_owner && d.name == me.name && d.fingerprint == me.fingerprint);
        let manages = match view.role {
            Role::Owner => !(held && m.role == Role::Owner),
            Role::Admin => m.role == Role::Member,
            Role::Member => false,
        };
        // Nobody takes an owner's role from them, and the last owner keeps it.
        let another = || {
            let mut owners = view.members.iter().filter(|o| o.role == Role::Owner && o.name != me.name);
            owners.any(|o| view.devices.iter().any(|d| d.name == o.name && sound(d)))
        };
        let changes = view.role == Role::Owner && !held && (m.role != Role::Owner || own && another());
        let theirs = || view.devices.iter().filter(|d| d.name == m.name);
        // Only one with an approved device can become more than a member.
        let approved = theirs().any(|d| d.approved);
        let mut roles = vec![Role::Member, Role::Admin, Role::Owner];
        roles.retain(|r| changes && (*r == Role::Member || *r == m.role || approved));
        if roles == [m.role] {
            roles.clear();
        }
        let approves = |d: &&OrgDevice| {
            let by_owner = view.role == Role::Owner && !own;
            manages && !held && waits(d) && d.fingerprint.is_some() && (by_owner || !d.requires_owner)
        };
        // An owner's own while they have another one to go on with. Another owner's only for minutes after their
        // sessions were revoked, which this page can't see.
        let withdraws = |d: &&OrgDevice| {
            let spare = || own && theirs().any(|o| o.signing != d.signing && sound(o));
            manages && d.approved && d.fingerprint.is_some() && (m.role != Role::Owner || spare())
        };
        Self {
            roles,
            remove: manages && !own && m.role != Role::Owner,
            approve: theirs().filter(approves).map(|d| d.signing.clone()).collect(),
            withdraw: theirs().filter(withdraws).map(|d| d.signing.clone()).collect(),
        }
    }
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

impl OrgPage {
    pub fn new(relay: Entity<Relay>, me: Me, org: String, cx: &mut Context<Self>) -> Self {
        let steps = cx.new(|cx| Steps::new(me.clone(), cx));
        cx.subscribe(&steps, move |v, _, _: &Done, cx| {
            (v.menu, v.adding, v.audit) = (None, None, None);
            if v.log {
                v.load_audit(cx);
            }
            for line in [&v.invite, &v.new_group] {
                line.update(cx, |l, cx| drop(l.take(cx)));
            }
            v.load(cx);
            relay.update(cx, |r, cx| r.refresh(cx));
        })
        .detach();
        let invite = Line::new("Invite someone", "their account name", "", cx);
        let new_group = Line::new("New group", "lowercase name", "", cx);
        cx.subscribe(&invite, |v, _, _: &Entered, cx| v.invite(cx)).detach();
        cx.subscribe(&new_group, |v, _, _: &Entered, cx| v.create_group(cx)).detach();
        let mut page = Self {
            org,
            me,
            steps,
            read: None,
            audit: None,
            task: None,
            audit_task: None,
            log: false,
            open: None,
            menu: None,
            adding: None,
            group: None,
            invite,
            new_group,
        };
        page.load(cx);
        page
    }

    #[cfg(any(test, all(debug_assertions, feature = "proof")))]
    pub fn settled(&self, cx: &gpui::App) -> bool {
        self.task.is_none() && self.audit_task.is_none() && self.steps.read(cx).busy.is_none()
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let org = self.org.clone();
        let read = self.me.ask(move |api| api.org(&org));
        self.task = Some(cx.spawn(async move |this, cx| {
            let Some(read) = read.get().await else { return };
            this.update(cx, |v, cx| {
                (v.read, v.task) = (Some(read), None);
                cx.notify();
            })
            .ok();
        }));
    }

    fn load_audit(&mut self, cx: &mut Context<Self>) {
        let org = self.org.clone();
        let read = self.me.ask(move |api| api.audit(&org));
        self.audit_task = Some(cx.spawn(async move |this, cx| {
            let Some(read) = read.get().await else { return };
            this.update(cx, |v, cx| {
                (v.audit, v.audit_task) = (Some(read), None);
                cx.notify();
            })
            .ok();
        }));
    }

    fn run(&mut self, action: OrgAction, said: impl Into<gpui::SharedString>, cx: &mut Context<Self>) {
        let step = Step::Org(self.org.clone(), action);
        let said = said.into();
        self.steps.update(cx, |s, cx| s.run(step, said, cx));
    }

    fn offer(&mut self, action: OrgAction, ask: String, about: &'static str, fingerprint: Option<String>, yes: &'static str, cx: &mut Context<Self>) {
        let danger = fingerprint.is_none() || matches!(action, OrgAction::Unapprove { .. });
        let step = Step::Org(self.org.clone(), action);
        let offer = Offer { step, ask: ask.into(), about: about.into(), fingerprint, yes, danger };
        self.steps.update(cx, |s, cx| s.offer(offer, cx));
    }

    /// The name in `line`, or a note about what a name looks like.
    fn name(&self, line: &Entity<Line>, cx: &mut Context<Self>) -> Option<String> {
        let name = line.read(cx).text().to_owned();
        if valid_name(&name) {
            return Some(name);
        }
        self.steps.update(cx, |s, cx| {
            s.note = Some(("Names use lowercase letters, digits, - or _, and start with a letter.".into(), true));
            cx.notify();
        });
        None
    }

    fn invite(&mut self, cx: &mut Context<Self>) {
        if let Some(account) = self.name(&self.invite.clone(), cx) {
            let said = format!("Invited {account}. They join from their own account page.");
            self.run(OrgAction::Invite { account }, said, cx);
        }
    }

    fn create_group(&mut self, cx: &mut Context<Self>) {
        if let Some(group) = self.name(&self.new_group.clone(), cx) {
            let said = format!("#{group} created.");
            self.run(OrgAction::GroupCreate { group }, said, cx);
        }
    }

    /// A part's name and count, with the button that opens its field.
    fn head(&self, words: &'static str, count: usize, adds: Option<(Adding, &'static str, &'static str)>, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(18.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(words))
            .child(div().flex_1().child(small(count.to_string(), t)))
            .children(adds.map(|(adding, id, words)| {
                button(id, words, Look::Plain, true, t).on_click(cx.listener(move |v, _, window, cx| {
                    v.adding = (v.adding != Some(adding)).then_some(adding);
                    if v.adding.is_some() {
                        let line = if adding == Adding::Member { &v.invite } else { &v.new_group };
                        window.focus(&line.read(cx).focus.clone(), cx);
                    }
                    cx.notify();
                }))
            }))
    }

    fn members(&self, view: &Org, mono: &'static str, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let admin = view.role != Role::Member;
        // The relay lists the others to administrators only.
        let me = [Member { name: self.me.info.name.clone(), role: view.role }];
        let members = if view.members.is_empty() { &me[..] } else { &view.members };
        let head = if admin {
            self.head("Members", members.len(), Some((Adding::Member, "invite-open", "Invite…")), cx)
        } else {
            headed("You")
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(head)
            .when(self.adding == Some(Adding::Member), |d| {
                d.child(
                    div()
                        .flex()
                        .items_end()
                        .gap(px(8.))
                        .py(px(6.))
                        .child(div().w(px(300.)).child(self.invite.clone()))
                        .child(button("invite", "Invite", Look::Main, true, t).h(px(36.)).on_click(cx.listener(|v, _, _, cx| v.invite(cx)))),
                )
            })
            .children(members.iter().map(|m| self.member(view, m, mono, cx)))
    }

    /// One line for a member: role, groups and how their devices stand. Opened, each device with its whole fingerprint.
    fn member(&self, view: &Org, m: &Member, mono: &'static str, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let groups: Vec<_> = view.groups.iter().filter(|g| g.members.contains(&m.name)).map(|g| format!("#{}", g.name)).collect();
        let may = May::of(view, m, &self.me.info);
        let devices: Vec<&OrgDevice> = view.devices.iter().filter(|d| d.name == m.name).collect();
        let waiting: Vec<&OrgDevice> = devices.iter().copied().filter(|d| waits(d)).collect();
        let approved = devices.len() - waiting.len();
        let open = self.open.as_deref() == Some(&*m.name);
        let state = match (waiting.len(), approved) {
            (0, 0) => "no devices".to_owned(),
            (0, n) => format!("{n} approved"),
            (n, _) => format!("{n} to approve"),
        };
        let hover = t.hov;
        let (name, label) = (m.name.to_string(), format!("{}, {}, {state}", m.name, m.role.name()));
        let row = div()
            .id(format!("member-{}", m.name))
            .debug_selector(|| format!("member-{}", m.name))
            .role(gpui::Role::Button)
            .aria_label(label)
            .aria_expanded(open)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .focus_visible(move |s| s.bg(hover))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.open = (v.open.as_ref() != Some(&name)).then(|| name.clone());
                cx.notify();
            }))
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(36.))
            .px(px(8.))
            .mx(px(-8.))
            .rounded(px(6.))
            .child(super::initial(&m.name, 20.))
            .child(div().w(px(140.)).flex_none().truncate().font_weight(FontWeight::MEDIUM).child(m.name.to_string()))
            .child(div().w(px(90.)).flex_none().map(|d| {
                if may.roles.is_empty() { d.child(small(m.role.name(), t)) } else { d.child(self.role(m, &may.roles, cx)) }
            }))
            .child(div().flex_1().min_w_0().truncate().child(small(groups.join(" "), t)))
            .child(small(state, t).when(!waiting.is_empty(), |d| d.text_color(t.wait)))
            .when(!open && !may.approve.is_empty(), |r| {
                let (name, one) = (m.name.to_string(), if let [d] = waiting[..] { Some(d.clone()) } else { None });
                r.child(button(format!("approve-{}", m.name), "Approve…", Look::Main, true, t).on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    match &one {
                        Some(d) => v.trust(d, cx),
                        // Which of them is for the person to pick.
                        None => v.open = Some(name.clone()),
                    }
                    cx.notify();
                })))
            })
            .when(may.remove, |r| r.child(self.more(m, cx)));
        #[cfg(all(debug_assertions, feature = "proof"))]
        let row = row.relative().child(super::proof::spot(&format!("member-{}", m.name)));
        div().child(row).when(open, |d| {
            d.child(
                div()
                    .debug_selector(|| format!("devices-{}", m.name))
                    .pl(px(30.))
                    .pt(px(4.))
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .when(devices.is_empty(), |d| d.child(small("They have not joined with a device yet.", t)))
                    .children(devices.iter().map(|d| self.device(d, &may, mono, cx))),
            )
        })
    }

    /// A button with a menu under it. A click beside it closes the menu.
    fn menu_button(&self, id: String, words: &'static str, name: String, menu: Menu, items: Vec<Stateful<Div>>, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let open = self.menu.as_ref() == Some(&menu);
        div()
            .relative()
            .child(button(id, words, Look::Plain, true, t).aria_label(name).aria_expanded(open).on_click(cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                v.menu = (!open).then(|| menu.clone());
                cx.notify();
            })))
            .when(open, |d| {
                d.child(deferred(
                    div().absolute().top(px(30.)).right_0().child(
                        panel("org-menu", 130., t)
                            .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                                v.menu = None;
                                cx.notify();
                            }))
                            .children(items),
                    ),
                ))
            })
    }

    fn role(&self, m: &Member, roles: &[Role], cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let items = roles.iter().map(|&role| {
            let (account, now, was, is_self) = (m.name.to_string(), role == m.role, m.role, m.name == self.me.info.name);
            let words = if now { format!("{} ✓", role.name()) } else { role.name().to_owned() };
            button(format!("role-{}", role.name()), words, Look::Link, true, t).on_click(cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                v.menu = None;
                cx.notify();
                if now {
                    return;
                }
                let next = if role == Role::Member { "a member".into() } else { format!("an {}", role.name()) };
                let self_step_down = is_self && was == Role::Owner;
                let ask = if self_step_down {
                    format!("Give up ownership of {} and become {next}?", v.org)
                } else {
                    format!("Make {account} {next}?")
                };
                let about = if self_step_down {
                    match role {
                        Role::Admin => "Only another owner can make you one again, and one has to be signed in now. An administrator invites people, approves devices and shares threads.",
                        _ => "Only another owner can make you one again, and one has to be signed in now. You keep your groups and threads.",
                    }
                } else {
                    match role {
                        Role::Owner => "An owner changes non-owner roles, members, groups and thread shares. No other owner can take that back: only they can step down.",
                        Role::Admin => "An administrator invites people, approves devices and shares threads. Check their approved devices first.",
                        Role::Member => "They keep their groups and threads.",
                    }
                };
                let step = Step::Org(v.org.clone(), OrgAction::Role { account: account.clone(), role });
                let yes = if self_step_down { "Give up ownership" } else { "Change role" };
                let offer = Offer { step, ask: ask.into(), about: about.into(), fingerprint: None, yes, danger: self_step_down };
                v.steps.update(cx, |s, cx| s.offer(offer, cx));
            }))
        });
        let label = format!("Role of {}: {}", m.name, m.role.name());
        self.menu_button(format!("role-of-{}", m.name), m.role.name(), label, Menu::Role(m.name.to_string()), items.collect(), cx)
    }

    fn more(&self, m: &Member, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let removed = m.name.to_string();
        let remove = button(format!("remove-{}", m.name), "Remove…", Look::Danger, true, t).on_click(cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            v.menu = None;
            let ask = format!("Remove {removed} from {}?", v.org);
            let about = "Their devices, groups and thread access here go now. Posts already on their devices stay there, and threads they were in wait until someone still in them continues.";
            v.offer(OrgAction::Remove { account: removed.clone() }, ask, about, None, "Remove them", cx);
            cx.notify();
        }));
        self.menu_button(format!("more-{}", m.name), "⋯", format!("More for {}", m.name), Menu::More(m.name.to_string()), vec![remove], cx)
    }

    /// Asks the person to compare a device before it is approved. Nothing to compare, nothing to approve.
    fn trust(&mut self, d: &OrgDevice, cx: &mut Context<Self>) {
        if d.fingerprint.is_none() {
            return;
        }
        let (account, device) = (d.name.to_string(), d.signing.clone());
        let ask = format!("Is this {account}'s device?");
        let about = "Call them or stand beside them, and compare every digit with what the device itself shows.";
        self.offer(OrgAction::Approve { account, device }, ask, about, d.fingerprint.clone(), "It matches: approve", cx);
    }

    fn device(&self, d: &OrgDevice, may: &May, mono: &'static str, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let state = match (d.requires_owner, d.approved) {
            (true, _) => "Another owner has to approve this device",
            (false, true) => "Approved",
            (false, false) => "Not approved",
        };
        // With its whole key, longer than any name, so that no other row can have the same.
        let id = format!("{}-{}", d.name, d.signing);
        let (device, trusted) = (d.clone(), d.clone());
        div()
            .flex()
            .items_start()
            .gap(px(14.))
            .child(div().w(px(420.)).flex_none().map(|c| match &d.fingerprint {
                Some(f) => c.child(hex(f, mono, t)),
                None => c.child(small("Not set up by its owner yet, so there is no fingerprint to compare.", t)),
            }))
            .child(div().flex_1().child(small(state, t)))
            .when(may.withdraw.contains(&d.signing), |r| {
                r.child(button(format!("withdraw-{id}"), "Withdraw…", Look::Plain, true, t).on_click(cx.listener(move |v, _, _, cx| {
                    let (account, key) = (device.name.to_string(), device.signing.clone());
                    let ask = format!("Withdraw this device of {account}?");
                    let about = "It stops reading and posting here now. Posts it already has stay on it.";
                    v.offer(OrgAction::Unapprove { account, device: key }, ask, about, device.fingerprint.clone(), "Withdraw it", cx);
                })))
            })
            .when(may.approve.contains(&d.signing), |r| {
                r.child(button(format!("approve-{id}"), "Approve…", Look::Main, true, t).on_click(cx.listener(move |v, _, _, cx| v.trust(&trusted, cx))))
            })
    }

    fn groups(&self, view: &Org, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let admin = view.role != Role::Member;
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(self.head("Groups", view.groups.len(), admin.then_some((Adding::Group, "group-open", "New group…")), cx))
            .when(self.adding == Some(Adding::Group), |d| {
                d.child(
                    div().flex().items_end().gap(px(8.)).py(px(6.)).child(div().w(px(300.)).child(self.new_group.clone())).child(
                        button("group-create", "Create", Look::Main, true, t)
                            .h(px(36.))
                            .on_click(cx.listener(|v, _, _, cx| v.create_group(cx))),
                    ),
                )
            })
            .when(view.groups.is_empty(), |d| d.child(small("A group shares a thread with several people at once.", t)))
            .children(view.groups.iter().map(|g| self.group(view, g, admin, cx)))
    }

    fn group(&self, view: &Org, g: &Group, admin: bool, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let (name, open) = (g.name.to_string(), self.group.as_deref() == Some(&*g.name));
        let row = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(32.))
            .child(div().w(px(180.)).truncate().font_weight(FontWeight::MEDIUM).child(format!("#{}", g.name)))
            .child(div().flex_1().min_w_0().truncate().child(small(g.members.iter().map(|m| &**m).collect::<Vec<_>>().join(", "), t)))
            .when(admin, |r| {
                r.child(button(format!("edit-{name}"), if open { "Close" } else { "Edit" }, Look::Plain, true, t).on_click(cx.listener(
                    move |v, _, _, cx| {
                        v.group = (!open).then(|| name.clone());
                        cx.notify();
                    },
                )))
            });
        div().child(row).when(open && admin, |d| {
            d.child(div().pl(px(14.)).pb(px(8.)).flex().flex_wrap().gap(px(6.)).children(view.members.iter().map(|m| {
                let inside = g.members.contains(&m.name);
                self.toggle(g.name.to_string(), m.name.to_string(), inside, cx)
            })))
        })
    }

    fn toggle(&self, group: String, account: String, inside: bool, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let words = format!("{} {account}", if inside { "✓" } else { "+" });
        button(format!("toggle-{group}-{account}"), words, if inside { Look::Main } else { Look::Plain }, true, t)
            .aria_label(if inside { format!("Take {account} out of {group}") } else { format!("Add {account} to {group}") })
            .on_click(cx.listener(move |v, _, _, cx| {
                let (group, account) = (group.clone(), account.clone());
                if inside {
                    let ask = format!("Take {account} out of #{group}?");
                    let about = "They lose the threads only this group gave them. Each of those threads waits until someone still in it continues.";
                    return v.offer(OrgAction::GroupRemove { group, account }, ask, about, None, "Take them out", cx);
                }
                let said = format!("{account} is in #{group}. Each of its threads still has to let their device in.");
                v.run(OrgAction::GroupAdd { group, account }, said, cx);
            }))
    }

    fn toggle_log(&mut self, cx: &mut Context<Self>) {
        self.log = !self.log;
        if self.log {
            self.load_audit(cx);
        }
        cx.notify();
    }

    fn audit(&self, mono: &'static str, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let part = div().debug_selector(|| "org-log".into()).flex().flex_col().gap(px(6.));
        match &self.audit {
            None => part.child(small("Reading the audit log…", t)),
            Some(Err(e)) => part.child(div().text_color(t.delt).child(e.clone())),
            // ponytail: the newest 200, a list that lays out only what shows if anyone needs to go further back.
            Some(Ok(rows)) => part.child(small("Who changed what, newest first. Never what a thread says.", t).pb(px(6.))).children(rows.iter().take(200).map(|r| {
                let at = jiff::Timestamp::from_second(r.at)
                    .map(|at| at.to_zoned(jiff::tz::TimeZone::system()).strftime("%b %-d %H:%M").to_string())
                    .unwrap_or_default();
                div()
                    .flex()
                    .gap(px(12.))
                    .child(div().w(px(44.)).flex_none().child(small(format!("#{}", r.seq), t)))
                    .child(div().w(px(96.)).flex_none().child(small(at, t)))
                    .child(div().w(px(100.)).flex_none().truncate().child(r.actor.as_deref().unwrap_or("someone without a proper name").to_owned()))
                    // Only to tell someone's devices apart: nothing is approved from here.
                    .child(div().w(px(80.)).flex_none().child(small(r.device.chars().take(8).collect::<String>(), t).font_family(mono)))
                    .child(div().flex_1().min_w_0().text_color(t.t2).child(r.what.clone()))
            })),
        }
    }
}

impl Render for OrgPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mono = crate::theme::mono(cx);
        let t = cx.global::<Theme>();
        let view = self.read.as_ref().and_then(|r| r.as_ref().ok());
        let admin = view.is_some_and(|v| v.role != Role::Member);
        let title = if self.log { "Audit log".to_owned() } else { self.org.clone() };
        let page = div()
            .w(px(720.))
            .pt(px(36.))
            .pb(px(60.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .on_key_down(cx.listener(|v, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    if v.menu.take().is_none() && v.adding.take().is_none() && v.log {
                        v.log = false;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(px(19.)).line_height(px(26.)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .when(admin, |d| {
                        let words = if self.log { format!("Back to {}", self.org) } else { "Audit log".into() };
                        d.child(button("org-log-toggle", words, Look::Link, true, t).on_click(cx.listener(|v, _, _, cx| v.toggle_log(cx))))
                    }),
            );
        let page = match &self.read {
            None => page.child(small("Reading the organization…", t)),
            Some(Err(e)) => page.child(div().text_color(t.delt).child(e.clone())),
            Some(Ok(_)) if self.log => page.child(self.audit(mono, cx)),
            Some(Ok(view)) => {
                let groups = plural(view.groups.len(), "group");
                let about = if admin { format!("{} · {groups} · you are an {}", plural(view.members.len(), "member"), view.role.name()) } else { format!("{groups} · you are a member") };
                page.child(small(about, t)).child(self.steps.clone()).child(self.members(view, mono, cx)).child(self.groups(view, cx))
            }
        };
        blank("org-page").child(page)
    }
}
