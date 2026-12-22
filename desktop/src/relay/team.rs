//! A thread shared through a relay (frame `team-thread`): its posts as they arrive, who is here, and what stands in
//! the way of posting. Everything other people wrote is shown as plain text: no markdown, links or pictures.
use super::{
    Me, Relay,
    api::{Aside, NewKey, Step, ThreadStep},
    form::{Line, fingerprint, Look, button, hex, small},
    initial,
    post::Posting,
    steps::{Done, Failed, Offer, Steps},
};
use crate::{Theme, compose::input::Input};
use gpui::{
    Context, Div, Entity, EventEmitter, FocusHandle, FollowMode, FontWeight, ListAlignment, ListState, Task, Window, div, list, prelude::*, px,
};
use mallee::relay::ui::{Drafts, LiveUpdate, Names, Org, OrgAction, Post, PresencePeer, Reader, Role as Rank, ShareWith, ThreadInvite, ThreadPeople, ThreadRow, valid_name};
use std::time::Duration;

/// How often this device says it is here, at most.
const PRESENCE: Duration = Duration::from_secs(60);

pub(super) const UNSIGNED: &str = "Names come from the relay and are not signed, so go by the fingerprints.";

/// Someone left the thread, or it is gone.
pub(crate) struct Left;

/// How the thread's connection stands.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Link {
    Opening,
    Live,
    /// Retrying on its own.
    Lost(String),
    /// It will not go on until the person asks it to.
    Stopped(String),
}

pub(crate) struct Team {
    pub log: String,
    pub(super) me: Me,
    pub(super) relay: Entity<Relay>,
    pub steps: Entity<Steps>,
    pub link: Link,
    pub row: Option<ThreadRow>,
    pub reader: Option<Reader>,
    /// The relay's word for who has the thread open, unsigned.
    here: Vec<PresencePeer>,
    pub people: Option<ThreadPeople>,
    pub invite: Option<ThreadInvite>,
    org: Option<Org>,
    pub(super) names: Names,
    /// A new key that was refused, until who is in it was read again.
    refused: Option<NewKey>,
    pub(super) draft: Input,
    pub(super) focus: FocusHandle,
    pub posting: Posting,
    /// What came of the last post, and whether that is bad.
    pub said: Option<(String, bool)>,
    /// The review lists every device and its fingerprint, not the people alone.
    pub(super) showing_devices: bool,
    /// Posts queued on this device.
    pub drafts: Option<Drafts>,
    /// Who is in it, shown over the posts.
    pub showing_people: bool,
    /// Whom to share it with: an account, or `#group`.
    share_with: Entity<Line>,
    /// The device to invite, by its account and whole fingerprint.
    account: Entity<Line>,
    device: Entity<Line>,
    /// The newest post marked as read, or tried.
    marked: i64,
    pub(super) list: ListState,
    /// Ends the subscription when the view goes.
    live: Option<Aside>,
    tasks: Vec<Task<()>>,
    /// The newest look at who is in it: an older one must not answer after it.
    pub(super) looking: Option<Task<()>>,
    /// The newest review being read, likewise.
    pub(super) preparing: Option<Task<()>>,
}

/// What decides whether this device can read and post, and with whom.
fn standing(row: &ThreadRow) -> (u32, bool, bool, bool) {
    (row.epoch, row.frozen, row.quarantined, row.locked)
}

impl EventEmitter<Left> for Team {}

/// The person wants this post quoted for their agent.
pub(crate) struct Hand(pub i64);
impl EventEmitter<Hand> for Team {}

/// Sync only what the relay may take: held drafts wait for the person.
fn ready(row: &ThreadRow) -> bool {
    row.drafts > row.held
}

impl Team {
    pub fn new(relay: Entity<Relay>, me: Me, log: String, cx: &mut Context<Self>) -> Self {
        let steps = cx.new(|cx| Steps::new(me.clone(), cx));
        cx.subscribe(&steps, |v, _, Done(step): &Done, cx| {
            if matches!(step, Step::Leave(_)) {
                cx.emit(Left);
                return;
            }
            for line in [&v.share_with, &v.account, &v.device] {
                line.update(cx, |l, cx| drop(l.take(cx)));
            }
            // A new epoch, or a way in: read it all again under the new key.
            v.follow(cx);
            v.look(cx);
        })
        .detach();
        cx.subscribe(&steps, |v, _, Failed(step): &Failed, cx| {
            if let Step::Thread(_, ThreadStep::Rotate(key)) = step {
                v.refused = Some(key.clone());
            }
            v.look(cx);
        })
        .detach();
        let list = ListState::new(1, ListAlignment::Top, px(240.));
        list.set_follow_mode(FollowMode::Tail);
        let mut draft = Input::default();
        if let Some(words) = relay.read(cx).unsent.get(&log) {
            draft.replace(None, words);
        }
        let mut view = Self {
            draft,
            focus: cx.focus_handle().tab_stop(true),
            posting: Posting::Writing,
            said: None,
            showing_devices: false,
            drafts: None,
            names: Names::new(&me.info),
            refused: None,
            log,
            me,
            relay,
            steps,
            link: Link::Opening,
            row: None,
            reader: None,
            here: vec![],
            people: None,
            invite: None,
            org: None,
            showing_people: false,
            share_with: Line::new("Give access", "account, or #group", "", cx),
            account: Line::new("Invite a device of", "account", "", cx),
            device: Line::new("Its fingerprint, from its own screen", "all 64 digits", "", cx),
            marked: 0,
            list,
            live: None,
            tasks: vec![],
            looking: None,
            preparing: None,
        };
        view.follow(cx);
        view.look(cx);
        view
    }

    #[cfg(any(test, all(debug_assertions, feature = "proof")))]
    pub fn settled(&self, cx: &gpui::App) -> bool {
        self.steps.read(cx).busy.is_none() && !matches!(self.posting, Posting::Preparing | Posting::Sending)
    }

    fn org_name(&self) -> &str {
        self.log.split_once('/').map_or("", |(org, _)| org)
    }

    pub fn title(&self) -> &str {
        self.log.split_once('/').map_or(&self.log, |(_, thread)| thread)
    }

    /// Follows the thread from its local copy on, instead of whatever was followed before.
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.link = Link::Opening;
        self.live = None;
        let log = self.log.clone();
        let (send, updates) = async_channel::unbounded();
        let opened = self.me.ask(move |api| api.watch(&log));
        let task = cx.spawn(async move |this, cx| {
            let Some(opened) = opened.get().await else { return };
            let rx = match opened {
                Ok((rx, live)) => {
                    let kept = this.update(cx, |v, _| v.live = Some(live));
                    if kept.is_err() {
                        return;
                    }
                    rx
                }
                Err(e) => {
                    this.update(cx, |v, cx| v.stopped(e, cx)).ok();
                    return;
                }
            };
            std::thread::spawn(move || {
                while let Ok(update) = rx.recv() {
                    if send.send_blocking(update).is_err() {
                        return;
                    }
                }
            });
            while let Ok(update) = updates.recv().await {
                if this.update(cx, |v, cx| v.took(update, cx)).is_err() {
                    return;
                }
            }
        });
        let around = cx.spawn(async move |this, cx| {
            let mut wait = Duration::from_secs(1);
            loop {
                cx.background_executor().timer(wait).await;
                // Following again starts another loop.
                let Ok(Some(asked)) = this.update(cx, |v, _| {
                    let log = v.log.clone();
                    let live = v.link == Link::Live;
                    (!matches!(v.link, Link::Stopped(_))).then(|| live.then(|| v.me.ask(move |api| api.presence(&log))))
                }) else {
                    return;
                };
                // At once when connected, so the others see this device come.
                wait = if asked.is_some() { PRESENCE } else { Duration::from_secs(1) };
                if let Some(asked) = asked
                    && let Some(Ok(peers)) = asked.get().await
                {
                    this.update(cx, |v, cx| {
                        if v.link == Link::Live {
                            v.came(peers);
                            cx.notify();
                        }
                    })
                    .ok();
                }
            }
        });
        self.tasks = vec![task, around];
        cx.notify();
    }

    fn came(&mut self, peers: Vec<PresencePeer>) {
        self.names.learn(peers.iter().map(|p| (p.account.clone(), None)));
        self.here = peers;
    }

    fn stopped(&mut self, why: String, cx: &mut Context<Self>) {
        (self.link, self.here) = (Link::Stopped(why), vec![]);
        cx.notify();
    }

    fn took(&mut self, update: LiveUpdate, cx: &mut Context<Self>) {
        match update {
            LiveUpdate::Snapshot { reader, row } => {
                self.list.reset(reader.posts.len() + 1);
                self.list.set_follow_mode(FollowMode::Tail);
                if self.row.as_ref().is_some_and(|old| standing(old) != standing(&row)) {
                    self.audience_changed(cx);
                }
                self.names.learn(reader.posts.iter().map(|p| (p.author.clone(), None)));
                (self.reader, self.row) = (Some(reader), Some(row));
            }
            LiveUpdate::Connected { .. } => {
                // Who is in it could not be read without a connection, and may have changed since.
                let back = matches!(self.link, Link::Lost(_));
                self.link = Link::Live;
                if back || self.people.is_none() && self.looking.is_none() {
                    self.look(cx);
                }
                if self.row.as_ref().is_some_and(ready) {
                    self.sync(cx);
                }
            }
            LiveUpdate::Post { post, row, .. } => {
                self.names.learn([(post.author.clone(), None)]);
                if let Some(reader) = &mut self.reader {
                    (reader.seq, reader.epoch) = (post.seq, row.epoch);
                    let at = reader.posts.len();
                    reader.posts.push(post);
                    self.list.splice(at..at, 1);
                }
                self.changed(row, cx);
            }
            LiveUpdate::StateChanged { row, .. } => self.changed(row, cx),
            LiveUpdate::Presence { peers, .. } => self.came(peers),
            LiveUpdate::Disconnected { reason, .. } => (self.link, self.here) = (Link::Lost(reason), vec![]),
            LiveUpdate::Stopped { reason, fatal, .. } => {
                if fatal {
                    self.stopped(reason, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn changed(&mut self, row: ThreadRow, cx: &mut Context<Self>) {
        let epoch = self.row.as_ref().is_some_and(|old| standing(old) != standing(&row));
        if let Some(reader) = &mut self.reader {
            (reader.quarantined, reader.frozen) = (row.quarantined, row.frozen);
        }
        let drafts = self.row.as_ref().is_some_and(|old| (old.drafts, old.held) != (row.drafts, row.held));
        self.relay.update(cx, |r, cx| r.now(&row.log, Some(row.clone()), cx));
        self.row = Some(row);
        if epoch {
            self.audience_changed(cx);
        }
        if epoch || drafts {
            self.look(cx);
        }
    }

    /// Everything verified on screen is read, once the person is looking at it.
    fn seen(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.row.as_ref().filter(|r| r.unread > 0 && r.seq > self.marked) else { return };
        let Some(reader) = &self.reader else { return };
        // Once for each new post, also when it fails.
        self.marked = row.seq;
        let reader = reader.clone();
        let through = reader.read_through();
        let done = self.me.act(move |api| api.mark_read(&reader));
        cx.spawn(async move |this, cx| {
            if let Some(Ok(())) = done.get().await {
                this.update(cx, |v, cx| {
                    if let Some(row) = &mut v.row {
                        // An older answer may come after a newer one.
                        row.unread = row.unread.min((row.seq - through).max(0));
                    }
                    let (log, row) = (v.log.clone(), v.row.clone());
                    v.relay.update(cx, |r, cx| r.now(&log, row, cx));
                })
                .ok();
            }
        })
        .detach();
    }

    /// Sends the drafts that are ready. A held one fails it, and is shown for the person to decide.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let log = self.log.clone();
        let done = self.me.act(move |api| api.sync(&log));
        cx.spawn(async move |this, cx| {
            if let Some(Ok(row)) = done.get().await {
                this.update(cx, |v, cx| {
                    v.changed(row, cx);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Who is in it, their names, and an invitation for this device if it is not.
    pub(super) fn look(&mut self, cx: &mut Context<Self>) {
        let (log, org) = (self.log.clone(), self.org_name().to_owned());
        let read = self.me.ask(move |api| {
            (api.people(&log).ok(), api.invite(&log), api.org(&org), api.names(&log), api.drafts(&log).ok())
        });
        self.looking = Some(cx.spawn(async move |this, cx| {
            let Some((people, invite, org, names, drafts)) = read.get().await else { return };
            this.update(cx, |v, cx| {
                v.looking = None;
                // Offline, what was read before stays.
                let fresh = people.is_some();
                v.names.learn(names.unwrap_or_default().into_iter().map(|(id, name)| (id, Some(name))));
                if let Some(people) = people {
                    v.names.learn(people.members.iter().map(|m| (m.account.clone(), None)));
                    v.names.learn(people.invited.iter().map(|i| (i.device.account.clone(), i.name.clone())));
                    v.people = Some(people);
                }
                if let Ok(invite) = invite {
                    v.names.learn(invite.iter().map(|i| (i.issuer.account.clone(), None)));
                    v.invite = invite;
                }
                v.org = org.ok().or(v.org.take());
                if let (Some(old), Some(new)) = (&v.drafts, &drafts)
                    && (old.epoch, &old.head) != (new.epoch, &new.head)
                {
                    v.audience_changed(cx);
                }
                // A new key was refused: offer it again to whoever it would be for now.
                let refused = v.refused.take().filter(|_| fresh);
                if refused.is_some_and(|old| old != v.new_key()) && v.can_rotate() {
                    let why = v.steps.read(cx).note.clone();
                    v.rotate(cx);
                    v.steps.update(cx, |s, _| s.note = why);
                }
                if matches!(&v.steps.read(cx).offer, Some(Offer { step: Step::Leave(_), .. })) {
                    v.leave(cx);
                }
                if let Some(d) = &drafts {
                    v.meet(d.recipients.iter().chain(d.drafts.iter().flat_map(|h| h.added.iter().chain(&h.removed))));
                }
                v.drafts = drafts;
                v.tail();
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn toggle_people(&mut self, cx: &mut Context<Self>) {
        self.showing_people = !self.showing_people;
        if self.showing_people {
            self.look(cx);
        }
        cx.notify();
    }

    pub fn leave(&mut self, cx: &mut Context<Self>) {
        let about = match self.people.as_ref().map(|p| p.members.iter().all(|m| m.you)) {
            Some(true) => "Nobody else is in it, so nobody will be able to open it again. What is on this machine stays.",
            Some(false) => "You stop reading and posting here. The others go on once one of them continues it. An administrator can let you back in.",
            None => "Who else is in it is not known yet. If nobody is, nobody will be able to open it again. What is on this machine stays.",
        };
        let offer = Offer {
            step: Step::Leave(self.log.clone()),
            ask: format!("Leave {}?", self.title()).into(),
            about: about.into(),
            fingerprint: None,
            yes: "Leave",
            danger: true,
        };
        self.steps.update(cx, |s, cx| s.offer(offer, cx));
    }

    fn note(&mut self, words: &'static str, cx: &mut Context<Self>) {
        self.steps.update(cx, |s, cx| {
            s.note = Some((words.into(), true));
            cx.notify();
        });
    }

    /// Lets an account or a group ask to read it. Their devices still have to be invited.
    fn share(&mut self, cx: &mut Context<Self>) {
        let typed = self.share_with.read(cx).text().to_owned();
        let (kind, target) = match typed.strip_prefix('#') {
            Some(group) => (ShareWith::Group, group.to_owned()),
            None => (ShareWith::Account, typed),
        };
        if !valid_name(&target) {
            return self.note("Type an account name, or a group's with # before it.", cx);
        }
        let step = Step::Org(self.org_name().to_owned(), OrgAction::ThreadShare { thread: self.title().to_owned(), kind, target });
        self.steps.update(cx, |s, cx| s.run(step, "They have access. Now invite their device.", cx));
    }

    fn invite_typed(&mut self, cx: &mut Context<Self>) {
        let account = self.account.read(cx).text().to_owned();
        match (valid_name(&account), fingerprint(self.device.read(cx).text())) {
            (true, Some(device)) => self.invite_device(account, device, cx),
            _ => self.note("Type their account name and all 64 digits their device shows.", cx),
        }
    }

    fn invite_device(&mut self, account: String, device: String, cx: &mut Context<Self>) {
        let offer = Offer {
            step: Step::Thread(self.log.clone(), ThreadStep::Invite(account.clone(), device.clone())),
            ask: format!("Invite this device of {account}?").into(),
            about: {
                let taken = if self.names.taken(&account) { format!("Someone called {account} is in this thread, so this must be one more device of theirs. ") } else { String::new() };
                format!("{taken}Compare every digit with what the device itself shows. They have 15 minutes to accept, then you let it in. {UNSIGNED}").into()
            },
            fingerprint: Some(device),
            yes: "It matches: invite",
            danger: false,
        };
        self.steps.update(cx, |s, cx| s.offer(offer, cx));
    }

    fn step(&mut self, step: ThreadStep, said: &'static str, cx: &mut Context<Self>) {
        let step = Step::Thread(self.log.clone(), step);
        self.steps.update(cx, |s, cx| s.run(step, said, cx));
    }

    /// Someone waits for a new key, and this device can make one.
    fn can_rotate(&self) -> bool {
        self.people.as_ref().is_some_and(|p| {
            (p.frozen || p.invited.iter().any(|i| i.accepted))
                && p.members.iter().any(|m| m.you && !p.leaving.contains(&m.fingerprint))
        })
    }

    /// Whom a new key would be for, as last read.
    fn new_key(&self) -> NewKey {
        let mut key = NewKey::default();
        if let Some(p) = &self.people {
            for m in &p.members {
                let who = if m.you { "This device".into() } else { self.names.who(&m.account) };
                let list = if p.leaving.contains(&m.fingerprint) { &mut key.leaves } else { &mut key.stays };
                list.push((who, m.fingerprint.clone()));
            }
            let accepted = p.invited.iter().filter(|i| i.accepted);
            key.joins.extend(accepted.map(|i| (self.names.who(&i.device.account), i.device.fingerprint.clone())));
        }
        key
    }

    /// A new key. Whoever it lets in, keeps and leaves out is named first.
    fn rotate(&mut self, cx: &mut Context<Self>) {
        let key = self.new_key();
        let (ask, yes) = match key.joins.len() {
            0 => (format!("Continue {} with a new key?", self.title()), "Continue"),
            1 => ("Let this device in?".into(), "It matches: let it in"),
            n => (format!("Let these {n} devices in?"), "They match: let them in"),
        };
        let about = if !key.joins.is_empty() {
            "Compare every digit with what the device itself shows. It reads every post from now on, none from before."
        } else if key.leaves.is_empty() {
            "The relay paused it, but names nobody who is out. Everyone here goes on reading every post."
        } else {
            "Whoever stays reads every post from now on."
        };
        let offer = Offer {
            ask: ask.into(),
            step: Step::Thread(self.log.clone(), ThreadStep::Rotate(key)),
            about: format!("{about} {UNSIGNED}").into(),
            fingerprint: None,
            yes,
            danger: false,
        };
        self.steps.update(cx, |s, cx| s.offer(offer, cx));
    }

    /// What stands in the way, said plainly, and the one thing to do about it.
    fn state(&self, cx: &Context<Self>) -> Option<Div> {
        let t = cx.global::<Theme>();
        let row = self.row.as_ref();
        let line = |id: &'static str, words: String| {
            div()
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(7.))
                .bg(t.code)
                .text_size(px(13.))
                .text_color(t.t2)
                .child(div().flex_1().min_w_0().child(words))
        };
        if row.is_some_and(|r| r.quarantined) {
            return Some(line(
                "state-quarantined",
                "Quarantined. The relay showed this thread a different history than before, so nothing new is trusted and you cannot post. Compare with the others in person, then ask whoever runs the relay.".into(),
            ));
        }
        if row.is_some_and(|r| r.locked) {
            return Some(line("state-locked", "Locked. This device's key is not available. Unlock your keychain and sign in again.".into()));
        }
        if let Some(invite) = &self.invite {
            let who = self.names.who(&invite.issuer.account);
            let fingerprint = invite.issuer.fingerprint.clone();
            return Some(line("state-invited", format!("{who} invites this device in.")).child(
                button("thread-accept", "Accept…", Look::Main, true, t).on_click(cx.listener(move |v, _, _, cx| {
                    let step = Step::Thread(v.log.clone(), ThreadStep::Accept(fingerprint.clone()));
                    let offer = Offer {
                        step,
                        ask: format!("Accept {who}'s invitation?").into(),
                        about: format!("Compare these digits with their own screen first. They then let you in. {UNSIGNED}").into(),
                        fingerprint: Some(fingerprint.clone()),
                        yes: "It matches: accept",
                        danger: false,
                    };
                    v.steps.update(cx, |s, cx| s.offer(offer, cx));
                })),
            ));
        }
        let in_it = self.people.as_ref().map(|p| p.members.iter().any(|m| m.you));
        if self.people.as_ref().is_some_and(|p| p.epoch == 0) {
            return Some(line("state-new", "Nobody has set up this thread's keys yet.".into()).child(
                button("thread-init", "Set it up", Look::Main, true, t)
                    .on_click(cx.listener(|v, _, _, cx| v.step(ThreadStep::Init, "Ready. You can post.", cx))),
            ));
        }
        if row.is_some_and(|r| r.frozen) || in_it == Some(false) {
            return Some(line(
                "state-frozen",
                "Frozen for you. This device is not among those that can read new posts. Ask someone in the thread to invite it.".into(),
            ));
        }
        let waiting = self.people.as_ref().map_or(0, |p| p.invited.iter().filter(|i| i.accepted).count());
        if self.people.as_ref().is_some_and(|p| p.frozen) {
            return Some(line("state-rotate", "Paused. Someone left, so nobody can post until one of you continues it with a new key.".into()).child(
                button("thread-rotate", "Continue…", Look::Main, true, t)
                    .on_click(cx.listener(|v, _, _, cx| v.rotate(cx))),
            ));
        }
        if waiting > 0 {
            let words = if waiting == 1 { "1 device accepted its invitation.".into() } else { format!("{waiting} devices accepted their invitations.") };
            return Some(line("state-join", words).child(
                button("thread-rotate", "Let in…", Look::Main, true, t).on_click(cx.listener(|v, _, _, cx| v.rotate(cx))),
            ));
        }
        match &self.link {
            Link::Stopped(why) => Some(line("state-stopped", format!("Stopped: {why}")).child(
                button("thread-again", "Try again", Look::Plain, true, t).on_click(cx.listener(|v, _, _, cx| {
                    v.follow(cx);
                    v.look(cx);
                })),
            )),
            Link::Lost(_) => Some(line("state-offline", "Offline. Trying again on its own. What you see is this machine's copy.".into())),
            _ => row.and_then(|r| r.problem.clone()).map(|p| line("state-problem", p)),
        }
    }

    fn people(&self, mono: &'static str, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let part = div().debug_selector(|| "thread-people".into()).flex().flex_col().gap(px(8.)).pb(px(14.));
        let Some(people) = &self.people else { return part.child(small("Reading who is in it…", t)) };
        let admin = self.org.as_ref().is_some_and(|o| o.role != Rank::Member);
        let inside = |f: &String| people.members.iter().any(|m| m.fingerprint == *f) || people.invited.iter().any(|i| i.device.fingerprint == *f);
        let devices = self.org.iter().filter(|_| admin).flat_map(|o| &o.devices);
        let outside: Vec<_> = devices.filter(|d| d.approved && d.fingerprint.as_ref().is_some_and(|f| !inside(f))).collect();
        let one = |who: String, fingerprint: &str, state: String| {
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .child(div().w(px(130.)).flex_none().truncate().font_weight(FontWeight::MEDIUM).child(who))
                .child(div().w(px(420.)).flex_none().child(hex(fingerprint, mono, t)))
                .child(div().flex_1().child(small(state, t)))
        };
        part.child(small(format!("Every device that can read new posts. {UNSIGNED}"), t))
            .children(people.members.iter().map(|m| {
                let state = if m.you {
                    "This device"
                } else if people.leaving.contains(&m.fingerprint) {
                    "Out with the next key"
                } else if self.here.iter().any(|p| p.device == m.signing) {
                    "Here now"
                } else {
                    ""
                };
                one(self.names.who(&m.account), &m.fingerprint, state.into())
            }))
            .children(people.invited.iter().map(|i| {
                let state = if i.accepted { "Accepted, not let in yet" } else { "Invited" };
                let who = match (&*i.device.account, &i.name) {
                    ("", None) => "No name".into(),
                    ("", Some(name)) => name.to_string(),
                    (id, _) => self.names.who(id),
                };
                one(who, &i.device.fingerprint, state.into())
            }))
            .children(outside.into_iter().map(|d| {
                let (account, device) = (d.name.to_string(), d.fingerprint.clone().unwrap_or_default());
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(div().w(px(130.)).flex_none().truncate().child(d.name.to_string()))
                    .child(div().w(px(420.)).flex_none().child(hex(&device, mono, t)))
                    .child(div().flex_1())
                    .child(
                        button(format!("invite-{account}-{}", d.signing), "Invite…", Look::Plain, true, t)
                            .on_click(cx.listener(move |v, _, _, cx| v.invite_device(account.clone(), device.clone(), cx))),
                    )
            }))
            .when(admin, |d| {
                d.child(
                    div().flex().items_end().gap(px(8.)).child(div().w(px(300.)).child(self.share_with.clone())).child(
                        button("thread-share", "Give access", Look::Plain, true, t)
                            .h(px(36.))
                            .on_click(cx.listener(|v, _, _, cx| v.share(cx))),
                    ),
                )
            })
            // Only administrators see other people's devices, so anyone else types what they were read.
            .when(!admin, |d| {
                d.child(small("An administrator gives people access. Then anyone in the thread can invite their device.", t))
                    .child(div().w(px(300.)).child(self.account.clone()))
                    .child(div().w(px(560.)).child(self.device.clone()))
                    .child(div().flex().child(
                        button("thread-invite", "Invite…", Look::Plain, true, t).on_click(cx.listener(|v, _, _, cx| v.invite_typed(cx))),
                    ))
            })
    }

    /// Faces of the people here now, for the title bar.
    pub fn faces(&self) -> Vec<String> {
        let mut here = vec![&self.me.info.account];
        for p in &self.here {
            if !here.contains(&&p.account) {
                here.push(&p.account);
            }
        }
        here.into_iter().map(|id| self.names.who(id)).collect()
    }

    fn post(&self, p: &Post, t: &Theme, cx: &Context<Self>) -> Div {
        let seq = p.seq;
        let sound = self.row.as_ref().is_some_and(|r| !r.quarantined && !r.locked);
        let who = if p.author == self.me.info.account { "You".to_owned() } else { self.names.who(&p.author) };
        let face = if p.author == self.me.info.account { &*self.me.info.name } else { &who };
        let body = match (&p.body, &p.rejected) {
            (_, Some(why)) => div().text_color(t.delt).child(format!("Not shown: it failed verification ({why}).")),
            (None, None) => div().text_color(t.t3).child("Locked: written before this device joined."),
            (Some(text), None) => {
                let left = text.omitted;
                // One plain string: nothing in it is a link, a command or markup.
                div().child(text.text.clone()).when(left > 0, |d| d.child(small(format!("{left} more characters are not shown."), t)))
            }
        };
        div()
            .debug_selector(|| format!("post-{}", p.seq))
            .group("post")
            .relative()
            .pt(px(6.))
            .pb(px(18.))
            .child(div().absolute().left(px(-40.)).top(px(6.)).child(initial(face, 22.)))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .child(div().font_weight(FontWeight::MEDIUM).child(who))
                    .when(p.new && !p.mine, |d| d.child(div().text_color(t.tint_t).child("New")))
                    .child(div().flex_1())
                    .when(sound && p.body.is_some() && p.rejected.is_none(), |d| {
                        d.child(
                            button(format!("hand-{seq}"), "Quote for my agent", Look::Link, true, t)
                                .h(px(18.))
                                .opacity(0.)
                                .group_hover("post", |s| s.opacity(1.))
                                .focus_visible(|s| s.opacity(1.))
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Hand(seq)))),
                        )
                    }),
            )
            .child(div().pt(px(2.)).text_size(px(15.)).line_height(px(23.)).child(body))
    }

    fn item(&self, i: usize, mono: &'static str, t: &Theme, cx: &Context<Self>) -> Div {
        let posts = self.reader.as_ref().map_or(&[][..], |r| &r.posts);
        let content = match posts.get(i) {
            Some(p) => self.post(p, t, cx),
            None => self.end(posts.is_empty(), mono, t, cx),
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(52.))
            .when(i == 0, |d| d.pt(px(24.)))
            .child(div().w_full().max_w(px(720.)).min_w_0().child(content))
    }
}

impl Render for Team {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.is_window_active() {
            self.seen(cx);
        }
        let mono = crate::theme::mono(cx);
        let theme = cx.global::<Theme>().clone();
        let top = div()
            .flex_none()
            .w_full()
            .flex()
            .justify_center()
            .px(px(52.))
            .child(
                div()
                    .w_full()
                    .max_w(px(720.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .pt(px(12.))
                    .children(self.state(cx))
                    .child(self.steps.clone())
                    .when(self.showing_people, |d| d.child(self.people(mono, cx))),
            );
        let posts = list(self.list.clone(), cx.processor(move |v, i, _, cx| v.item(i, mono, &theme, cx).into_any())).flex_1().min_h_0();
        div().debug_selector(|| "team-page".into()).size_full().flex().flex_col().text_size(px(13.5)).child(top).child(posts)
    }
}
