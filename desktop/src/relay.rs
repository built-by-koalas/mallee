//! The relay in the app: who is signed in, and the pages shown in place of a thread. Nobody without a relay sees
//! more than the account row's way in, and nothing here asks the keychain until this machine has used one.
mod account;
mod api;
pub(crate) mod form;
mod org;
mod post;
mod share;
mod sign_in;
mod steps;
mod team;

use crate::{Shell, Theme};
use api::{Api, Door};
use account::{Account, OpenOrg};
use form::blocking;
use gpui::{Context, Div, Entity, FontWeight, MouseButton, MouseDownEvent, Role, Task, WeakEntity, div, prelude::*, px, rgb};
use mallee::relay::ui::{AccountInfo, AgentState, Calls, Handoff, OrgRow, Refreshed, ThreadRow, session_over};
use org::OrgPage;
use share::Share;
use sign_in::SignIn;
use std::sync::{Arc, Mutex, Weak};
use team::Team;

const NO_THREAD: &str = "A quote was taken out: you no longer have the thread.";

/// How often the organizations and the threads nobody is looking at are read again.
const ROUND: std::time::Duration = std::time::Duration::from_secs(60);

pub(crate) struct Relay {
    door: Arc<dyn Door>,
    pub me: Option<Me>,
    /// Why nobody is signed in, when someone was or the keychain would not say.
    note: Option<String>,
    /// What the last round with the relay said, and why the one after it failed.
    seen: Option<Refreshed>,
    pub offline: Option<String>,
    /// Finding out who is signed in, then reading again and again.
    rounds: Option<Task<()>>,
    /// A sign-in page with a step still running, or one that ended while the person was elsewhere.
    page: Option<Entity<SignIn>>,
    leaving: Option<Task<()>>,
    /// Signing out failed: the relay may be gone, so the session can be forgotten here alone.
    stuck: Option<String>,
    /// The team thread on screen, which follows itself.
    open: Option<WeakEntity<Team>>,
    /// What is typed in each team thread and not posted, in memory alone.
    unsent: std::collections::HashMap<String, String>,
    /// A round was answered: what `seen` calls readable is the relay's word.
    heard: bool,
}

/// Whose posts may not be shown any more, wherever they were quoted.
enum Gone {
    /// The account signed out.
    All,
    /// The person can read these threads, by the names their marks are kept under, and no other.
    But(Vec<String>),
}

impl gpui::EventEmitter<Gone> for Relay {}

/// A team thread's sidebar row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TeamRow {
    pub log: String,
    /// What keeps new posts from this device, in a word.
    pub state: Option<&'static str>,
    pub unread: i64,
}

/// Who is signed in, until they are signed out.
#[derive(Clone)]
pub(crate) struct Me {
    api: Arc<dyn Api>,
    pub info: AccountInfo,
    /// What it still reads from the relay. None once signed out.
    open: Arc<Mutex<Option<Vec<Weak<Calls>>>>>,
}

impl Me {
    fn new(api: Arc<dyn Api>) -> Self {
        Self { info: api.info(), api, open: Arc::new(Mutex::new(Some(vec![]))) }
    }

    /// False once signed out, also for whoever signs in next, as the same account or another.
    fn here(&self) -> bool {
        self.open.lock().unwrap().is_some()
    }

    /// Reads off the UI thread. Everything the relay or this machine's copy answers an account comes back this way.
    fn ask<T: Send + 'static>(&self, job: impl FnOnce(&dyn Api) -> T + Send + 'static) -> Late<T> {
        self.start(false, job)
    }

    /// The same for a change. Cut off half-way it could leave the relay and this machine disagreeing, so it runs to
    /// its end whether its page closes or the session does. Its answer still goes to nobody else.
    fn act<T: Send + 'static>(&self, job: impl FnOnce(&dyn Api) -> T + Send + 'static) -> Late<T> {
        self.start(true, job)
    }

    fn start<T: Send + 'static>(&self, kept: bool, job: impl FnOnce(&dyn Api) -> T + Send + 'static) -> Late<T> {
        let (api, calls) = (self.api.clone(), Arc::new(Calls::default()));
        match &mut *self.open.lock().unwrap() {
            Some(open) if !kept => {
                open.retain(|c| c.strong_count() > 0);
                open.push(Arc::downgrade(&calls));
            }
            Some(_) => {}
            None => calls.end(),
        }
        let own = calls.clone();
        Late { answer: blocking(move || own.within(|| job(&*api))), me: self.clone(), calls, kept }
    }
}

/// An answer on its way to the account that asked. Nobody waiting for it any more ends the relay calls it needs.
pub(crate) struct Late<T> {
    answer: async_channel::Receiver<T>,
    me: Me,
    calls: Arc<Calls>,
    kept: bool,
}

impl<T> Drop for Late<T> {
    fn drop(&mut self) {
        // Closed once the work is over. Ending a process waits for it, so not here.
        if !self.kept && !self.answer.is_closed() {
            let calls = self.calls.clone();
            std::thread::spawn(move || calls.end());
        }
    }
}

impl<T> Late<T> {
    /// None once that account is signed out: nobody else gets its answer.
    async fn get(self) -> Option<T> {
        self.answer.recv().await.ok().filter(|_| self.me.here())
    }
}

impl Relay {
    fn new(door: Arc<dyn Door>, cx: &mut Context<Self>) -> Self {
        let read = door.clone();
        let read = blocking(move || Ok::<_, String>(read.signed_in()?.map(Me::new)));
        let task = cx.spawn(async move |this, cx| {
            let Ok(me) = read.recv().await else { return };
            this.update(cx, |r, cx| match me {
                Ok(None) => {
                    r.rounds = None;
                    cx.notify();
                }
                Ok(Some(me)) => r.enter(me, cx),
                Err(e) => r.leave(Some(e), cx),
            })
            .ok();
        });
        Self { door, me: None, note: None, seen: None, offline: None, rounds: Some(task), open: None, unsent: Default::default(), heard: false, page: None, leaving: None, stuck: None }
    }

    /// Whether it was told who is signed in.
    pub(crate) fn asked(&self) -> bool {
        self.me.is_some() || self.rounds.is_none()
    }

    fn enter(&mut self, me: Me, cx: &mut Context<Self>) {
        let local = me.ask(|api| api.threads());
        self.end(Some(me));
        self.heard = false;
        (self.note, self.page, self.stuck) = (None, None, None);
        // What this machine holds shows at once, and all there is without a connection.
        cx.spawn(async move |this, cx| {
            if let Some(Ok(index)) = local.get().await {
                this.update(cx, |r, cx| {
                    r.seen.get_or_insert(Refreshed { orgs: vec![], index, waiting: vec![], readable: vec![] });
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        self.refresh(cx);
    }

    /// Goes on wherever the person goes meanwhile.
    fn sign_out(&mut self, here_alone: bool, cx: &mut Context<Self>) {
        let Some(me) = self.me.clone().filter(|_| self.leaving.is_none()) else { return };
        let done = blocking(move || if here_alone { me.api.forget() } else { me.api.sign_out() });
        self.leaving = Some(cx.spawn(async move |this, cx| {
            let Ok(done) = done.recv().await else { return };
            this.update(cx, |r, cx| {
                r.leaving = None;
                match done {
                    Ok(()) => r.leave(None, cx),
                    Err(e) => r.stuck = Some(e),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// The account before `next` is over, and so is all it still reads.
    fn end(&mut self, next: Option<Me>) {
        if let Some(old) = std::mem::replace(&mut self.me, next) {
            let calls = old.open.lock().unwrap().take();
            // Ending a process waits for it.
            std::thread::spawn(move || calls.iter().flatten().filter_map(Weak::upgrade).for_each(|c| c.end()));
        }
    }

    /// Signed out: nothing of the account stays on screen.
    fn leave(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        // With nobody signed in there is only why: a keychain that is locked says nothing of the threads.
        if self.me.is_some() {
            cx.emit(Gone::All);
        }
        self.end(None);
        self.heard = false;
        (self.seen, self.offline, self.rounds, self.note) = (None, None, None, why);
        // One still signing out must not end the next session, nor say it failed there.
        (self.leaving, self.stuck) = (None, None);
        self.unsent.clear();
        cx.notify();
    }

    pub fn orgs(&self) -> &[OrgRow] {
        self.seen.as_ref().map_or(&[], |s| &s.orgs)
    }

    /// Reads now, then every [`ROUND`].
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(me) = self.me.clone() else { return };
        self.rounds = Some(cx.spawn(async move |this, cx| {
            loop {
                let open = this.read_with(cx, |r, cx| Some(r.open.as_ref()?.upgrade()?.read(cx).log.clone())).ok().flatten();
                let Some(seen) = me.ask(move |api| api.refresh(open.as_deref())).get().await else { return };
                let on = this.update(cx, |r, cx| r.took(seen, cx));
                if !matches!(on, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(ROUND).await;
            }
        }));
        cx.notify();
    }

    /// The open thread's own word on its row, newer than the last round's.
    fn now(&mut self, log: &str, row: Option<ThreadRow>, cx: &mut Context<Self>) {
        if let (Some(seen), Some(row)) = (&mut self.seen, row) {
            if row.verified && !row.frozen {
                seen.waiting.retain(|w| w != log);
            }
            match seen.index.threads.iter_mut().find(|t| t.log == log) {
                Some(old) => *old = row,
                None => seen.index.threads.push(row),
            }
            cx.notify();
        }
    }

    /// The team threads to list. One the person left stays out, until the relay lets them read it again.
    pub fn threads(&self, archived: &[String]) -> Vec<TeamRow> {
        let (Some(seen), Some(me)) = (&self.seen, &self.me) else { return vec![] };
        let known = |log: &String| seen.index.threads.iter().any(|t| t.log == *log);
        let mut rows: Vec<_> = seen
            .index
            .threads
            .iter()
            .filter(|t| seen.readable.contains(&t.log) || !archived.contains(&kept_as(&me.info, &t.log)))
            .map(|t| TeamRow {
                log: t.log.clone(),
                state: if t.quarantined {
                    Some("quarantined")
                } else if t.locked {
                    Some("locked")
                } else if seen.waiting.contains(&t.log) {
                    Some("not in yet")
                } else if t.frozen {
                    Some("frozen")
                } else {
                    None
                },
                unread: t.unread,
            })
            .collect();
        let new = seen.waiting.iter().filter(|log| !known(log));
        rows.extend(new.map(|log| TeamRow { log: log.clone(), state: Some("not in yet"), unread: 0 }));
        rows.sort_by(|a, b| a.log.cmp(&b.log));
        rows
    }

    /// The relay said the person can't read this thread.
    fn lost(&self, log: &String) -> bool {
        self.heard && self.seen.as_ref().is_some_and(|s| !s.readable.contains(log))
    }

    /// False once the session is over.
    fn took(&mut self, seen: Result<Refreshed, String>, cx: &mut Context<Self>) -> bool {
        match seen {
            Ok(seen) => {
                if let Some(me) = &self.me {
                    cx.emit(Gone::But(seen.readable.iter().map(|log| kept_as(&me.info, log)).collect()));
                }
                (self.seen, self.offline, self.heard) = (Some(seen), None, true);
            }
            Err(e) if session_over(&e) => {
                self.leave(Some("Your session ended. Sign in again.".into()), cx);
                return false;
            }
            Err(e) => self.offline = Some(e),
        }
        cx.notify();
        true
    }
}

/// A page's scrolling column, centred as the thread's is.
fn blank(id: &'static str) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .text_size(px(13.5))
}

/// A part of a page under its heading.
fn headed(words: &'static str) -> Div {
    let words = div().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).child(words);
    div().flex().flex_col().gap(px(8.)).pt(px(22.)).child(words)
}

/// What is shown in place of a thread.
#[derive(Clone)]
pub(crate) enum Page {
    SignIn(Entity<SignIn>),
    Account(Entity<Account>),
    /// A project's workflows: not the relay's, and there with nobody signed in.
    Factory(Entity<crate::factory::setup::Setup>),
    Org(Entity<OrgPage>),
    Share(Entity<Share>),
    Team(Entity<Team>),
}

/// The name a team thread's marks are kept under on this machine.
fn kept_as(me: &AccountInfo, log: &str) -> String {
    format!("relay/{}/{}/{log}", me.origin, me.account)
}

impl Page {
    pub fn view(&self) -> gpui::AnyElement {
        match self {
            Self::SignIn(v) => v.clone().into_any_element(),
            Self::Account(v) => v.clone().into_any_element(),
            Self::Factory(v) => v.clone().into_any_element(),
            Self::Org(v) => v.clone().into_any_element(),
            Self::Share(v) => v.clone().into_any_element(),
            Self::Team(v) => v.clone().into_any_element(),
        }
    }

    pub fn title(&self, cx: &gpui::App) -> String {
        match self {
            Self::SignIn(_) => "Sign in".into(),
            Self::Account(_) => "Account".into(),
            Self::Org(_) => "Organization".into(),
            Self::Factory(v) => v.read(cx).title(),
            Self::Share(_) => "New team thread".into(),
            Self::Team(v) => v.read(cx).title().into(),
        }
    }
}

#[cfg(any(test, all(debug_assertions, feature = "proof")))]
impl Page {
    /// No step of it runs, but for one that waits for a secret.
    fn settled(&self, cx: &gpui::App) -> bool {
        match self {
            Self::SignIn(p) => !p.read(cx).busy() || p.read(cx).prompter.read(cx).open(),
            Self::Account(p) => p.read(cx).settled(cx),
            Self::Factory(_) => true,
            Self::Org(p) => p.read(cx).settled(cx),
            Self::Share(p) => p.read(cx).settled(cx),
            Self::Team(p) => p.read(cx).settled(cx),
        }
    }
}

/// The frame's faces.
const FACES: [u32; 4] = [0x5e6ad2, 0xc2557a, 0x3f8f7a, 0xb0713a];

/// A round picture with someone's initial, the same colour everywhere.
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
        .bg(rgb(FACES[name.bytes().map(usize::from).sum::<usize>() % FACES.len()]))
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
            if relay.read(cx).me.is_none() && matches!(shell.page, Some(Page::Account(_))) {
                shell.page = None;
            }
            shell.resume_account(cx);
            cx.notify();
        })
        .detach();
        cx.subscribe(&relay, |shell, _, gone: &Gone, cx| {
            shell.take_quotes(
                |from| match gone {
                    Gone::All => Some("A quote was taken out: you signed out."),
                    Gone::But(kept) => (!kept.iter().any(|k| k == from)).then_some(NO_THREAD),
                },
                cx,
            );
        })
        .detach();
        self.relay = Some(relay);
    }

    /// From the open composer and every one with something unsent.
    fn take_quotes(&mut self, gone: impl Fn(&str) -> Option<&'static str>, cx: &mut Context<Self>) {
        for doc in self.document.iter().chain(&self.drafts) {
            doc.update(cx, |v, cx| v.take_quotes(&gone, cx));
        }
    }

    /// The account row: its page, or the way in.
    pub(crate) fn open_account(&mut self, cx: &mut Context<Self>) {
        let Some(relay) = self.relay.clone() else { return };
        let page = if let Some(me) = relay.read(cx).me.clone() {
            let account = cx.new(|cx| Account::new(relay, me, cx));
            cx.subscribe(&account, |shell, _, OpenOrg(org), cx| shell.open_org(org.clone(), cx)).detach();
            Page::Account(account)
        } else if let Some(page) = relay.read(cx).page.clone() {
            // Once its step has ended, being shown is all that was left.
            if !page.read(cx).busy() {
                relay.update(cx, |r, _| r.page = None);
            }
            page.update(cx, |p, _| p.focus_on_open = true);
            Page::SignIn(page)
        } else {
            let page = cx.new(|cx| SignIn::new(relay.clone(), cx));
            cx.subscribe(&page, move |shell, page, event: &sign_in::Event, cx| {
                if !matches!(&shell.page, Some(Page::SignIn(shown)) if *shown == page) {
                    return;
                }
                match event {
                    sign_in::Event::Close => shell.page = None,
                    sign_in::Event::Rest => relay.update(cx, |r, _| r.page = None),
                }
                cx.notify();
            })
            .detach();
            Page::SignIn(page)
        };
        self.show_page(page, cx);
    }

    /// Over whatever thread, new thread or notes were there.
    fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.leave_new_thread(cx);
        self.leave_designs(cx);
        (self.in_notes, self.machines, self.page) = (false, None, Some(page));
        // With no thread to go back to, the page that offers one is behind it.
        self.offer_new_thread(cx);
        cx.notify();
    }

    pub(crate) fn open_org(&mut self, org: String, cx: &mut Context<Self>) {
        let Some(relay) = self.relay.clone() else { return };
        let Some(me) = relay.read(cx).me.clone() else { return };
        let page = cx.new(|cx| OrgPage::new(relay, me, org, cx));
        self.show_page(Page::Org(page), cx);
    }

    /// The organizations this device may act in, over the sidebar. Nothing without one.
    pub(crate) fn org_row(&self, row: Div, cx: &Context<Self>) -> Option<gpui::Stateful<Div>> {
        let t = cx.global::<Theme>();
        let orgs: Vec<_> = self.relay.as_ref()?.read(cx).orgs().iter().filter(|o| o.approved).map(|o| o.org.to_string()).collect();
        let open = match &self.page {
            Some(Page::Org(page)) => Some(page.read(cx).org.clone()),
            _ => None,
        };
        let shown = open.clone().or_else(|| orgs.first().cloned())?;
        let hover = t.hov;
        let several = orgs.len() > 1;
        // The next one, once one is open.
        let next = match orgs.iter().position(|o| Some(o) == open.as_ref()) {
            Some(at) => orgs[(at + 1) % orgs.len()].clone(),
            None => shown.clone(),
        };
        Some(
            row.id("org-row")
                .debug_selector(|| "org-row".into())
                .role(Role::Button)
                .aria_label(format!("Organization {shown}"))
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .text_color(t.t2)
                .hover(move |s| s.bg(hover))
                .child(div().min_w_0().flex_1().truncate().child(shown))
                .when(several, |r| r.child(icon!("updown", t.t3).size(px(12.))))
                .on_click(cx.listener(move |shell, _, _, cx| shell.open_org(next.clone(), cx))),
        )
    }

    pub(crate) fn open_team(&mut self, log: String, cx: &mut Context<Self>) {
        let Some(relay) = self.relay.clone() else { return };
        let Some(me) = relay.read(cx).me.clone() else { return };
        if matches!(&self.page, Some(Page::Team(v)) if v.read(cx).log == log) {
            return;
        }
        let mark = kept_as(&me.info, &log);
        let page = cx.new(|cx| Team::new(relay.clone(), me, log, cx));
        cx.subscribe(&page, move |shell, _, _: &team::Left, cx| {
            shell.take_quotes(|from| (from == mark).then_some(NO_THREAD), cx);
            // Its posts stay on this machine; the row goes.
            let kept = mallee::kept::set("archived", &mark, true);
            shell.marks = crate::sidebar::Marks::read();
            if let Err(e) = kept {
                eprintln!("mallee: {e}");
            }
            shell.page = None;
            relay.update(cx, |r, cx| r.refresh(cx));
            cx.notify();
        })
        .detach();
        cx.subscribe(&page, |shell, page, team::Hand(seq), cx| shell.quote_post(page, *seq, cx)).detach();
        if let Some(relay) = &self.relay {
            relay.update(cx, |r, _| r.open = Some(page.downgrade()));
        }
        self.show_page(Page::Team(page), cx);
    }

    /// Quotes a post into the draft of the thread that was open, as another person's words. The person sends it.
    fn quote_post(&mut self, page: Entity<Team>, seq: i64, cx: &mut Context<Self>) {
        let Some(target) = self.thread().filter(|_| self.document.is_some()) else {
            return page.update(cx, |v, cx| v.say("Open the agent's thread first, then quote the post from here.".into(), cx));
        };
        let (key, agent, id) = (target.key(), target.head.agent.clone(), target.head.id.clone());
        let (me, log) = page.read_with(cx, |v, _| (v.me.clone(), v.log.clone()));
        let (from, asked) = (kept_as(&me.info, &log), log.clone());
        let quoted = me.ask(move |api| api.handoff(&asked, seq, &agent, Some(id.as_str()).filter(|id| !id.is_empty())));
        cx.spawn(async move |this, cx| {
            let Some(quoted) = quoted.get().await else { return };
            this.update(cx, |shell, cx| {
                // The person went elsewhere meanwhile, maybe to write to that agent.
                if !matches!(&shell.page, Some(Page::Team(open)) if *open == page) {
                    return;
                }
                let lost = shell.relay.as_ref().is_some_and(|r| r.read(cx).lost(&log));
                let quoted = if lost { Err("You no longer have this thread, so its posts can't be quoted.".into()) } else { quoted };
                if let Err(e) = quoted.and_then(|q| shell.quote_in(&key, &from, &q, cx)) {
                    page.update(cx, |v, cx| v.say(e, cx));
                }
            })
            .ok();
        })
        .detach();
    }

    /// Checked again right before: the same conversation, and nothing it asks.
    pub(crate) fn quote_in(&mut self, key: &crate::catalog::ThreadKey, from: &str, quoted: &Handoff, cx: &mut Context<Self>) -> Result<(), String> {
        const CHANGED: &str = "Your agent's thread changed meanwhile. Quote the post again.";
        let thread = self.thread().filter(|t| t.key() == *key).ok_or(CHANGED)?;
        let doc = self.document.clone().filter(|d| d.read(cx).belongs_to(thread)).ok_or(CHANGED)?;
        let pending_prompt = doc.read_with(cx, |v, _| v.compose.asking() || v.compose.state == mallee::sub::State::Waiting);
        quoted.check(&AgentState { conversation: Some(thread.head.id.as_str()).filter(|id| !id.is_empty()), pending_prompt })?;
        doc.update(cx, |v, cx| {
            v.compose.quote(from, &quoted.prompt)?;
            v.notice("Quoted, not sent. Add your own words and send it when you want.".into(), cx);
            Ok::<_, String>(())
        })?;
        // Its words are in the thread itself, not in a file or shell tab left open over it.
        self.activate_tab(0, cx);
        Ok(())
    }

    pub(crate) fn leave_team(&mut self, log: String, cx: &mut Context<Self>) {
        self.open_team(log, cx);
        if let Some(Page::Team(page)) = &self.page {
            page.update(cx, |v, cx| v.leave(cx));
        }
    }

    /// The title bar's Share: who is in the team thread on screen, else a new one, after whatever that still needs.
    fn share(&mut self, cx: &mut Context<Self>) {
        if let Some(Page::Team(page)) = &self.page {
            return page.update(cx, |v, cx| v.toggle_people(cx));
        }
        let Some(relay) = self.relay.clone() else { return };
        let me = relay.read(cx).me.clone().filter(|_| relay.read(cx).orgs().iter().any(|o| o.approved));
        let Some(me) = me else { return self.open_account(cx) };
        let title = self.thread().map(|t| self.marks.name(t).to_owned()).unwrap_or_default();
        let page = cx.new(|cx| Share::new(&relay, me, &title, cx));
        cx.subscribe(&page, |shell, _, share::Started(log), cx| shell.open_team(log.clone(), cx)).detach();
        self.show_page(Page::Share(page), cx);
    }

    pub(crate) fn share_button(&self, bar: Div, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let (hover, focus) = (t.hov, t.tint_s);
        let team = match &self.page {
            Some(Page::Team(v)) => Some(v.read(cx).faces()),
            // Nothing to share on the sign-in, account and organization pages.
            Some(_) => return div(),
            None => None,
        };
        let signed_in = self.relay.as_ref().is_some_and(|r| r.read(cx).me.is_some());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .children(team.map(|names| {
                let label = format!("Here now: {}", names.join(", "));
                div()
                    .id("faces")
                    .debug_selector(|| "faces".into())
                    .role(Role::Label)
                    .aria_label(label)
                    .flex()
                    .children(names.iter().take(5).enumerate().map(|(i, n)| initial(n, 20.).when(i > 0, |d| d.ml(px(-4.)))))
            }))
            .child(
                bar.id("share")
                    .role(Role::Button)
                    .aria_label(if signed_in { "Share" } else { "Share with your team, after signing in" })
                    .focusable()
                    .tab_stop(true)
                    .h(px(26.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .focus_visible(move |s| s.bg(focus))
                    .on_click(cx.listener(|shell, _, _, cx| shell.share(cx))),
            )
    }

    /// Team threads over the projects, each with ◇. Nothing without one.
    pub(crate) fn team_rows(&self, heading: impl Fn(&'static str) -> Div, row: impl Fn() -> Div, cx: &Context<Self>) -> Option<Div> {
        let t = cx.global::<Theme>();
        let relay = self.relay.as_ref()?.read(cx);
        let rows = relay.threads(&self.marks.archived);
        if rows.is_empty() {
            return None;
        }
        let several = relay.orgs().iter().filter(|o| o.approved).count() > 1;
        let open = match &self.page {
            Some(Page::Team(v)) => Some(v.read(cx).log.clone()),
            _ => None,
        };
        let hover = t.hov;
        Some(div().flex_none().child(heading("Team")).children(rows.into_iter().map(|r| {
            let selected = open.as_ref() == Some(&r.log);
            let (org, name) = r.log.split_once('/').unwrap_or(("", &r.log));
            let (org, name) = (org.to_owned(), name.to_owned());
            let unread = r.unread > 0 && !selected;
            let label = format!("{name}, team thread{}{}", r.state.map_or(String::new(), |s| format!(", {s}")), if unread { ", unread" } else { "" });
            let (go, menu) = (r.log.clone(), r.log.clone());
            row()
                .id(format!("team-{}", r.log))
                .debug_selector(|| format!("team-{}", r.log))
                .role(Role::Button)
                .aria_label(label)
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .when(selected, |d| d.bg(t.sel))
                .when(!selected, |d| d.hover(move |s| s.bg(hover)))
                .child(div().w(px(14.)).flex_none().text_center().text_color(t.tint).child("◇"))
                .child(div().min_w_0().flex_1().truncate().when(unread, |d| d.font_weight(FontWeight::SEMIBOLD)).child(name))
                .map(|d| match r.state {
                    Some(state) => d.child(div().flex_none().text_size(px(12.)).text_color(t.wait).child(state)),
                    None if unread => d.child(div().flex_none().text_size(px(12.)).text_color(t.t2).child(r.unread.to_string())),
                    None => d.when(several, |d| d.child(div().flex_none().text_size(px(12.)).text_color(t.t3).child(org))),
                })
                .on_click(cx.listener(move |shell, _, _, cx| shell.open_team(go.clone(), cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |shell, e: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        shell.open_team_menu(menu.clone(), e.position, window, cx);
                    }),
                )
        })))
    }

    pub(crate) fn account_row(&self, row: Div, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = cx.global::<Theme>();
        let me = self.relay.as_ref().and_then(|r| r.read(cx).me.as_ref());
        let hover = t.hov;
        let open = !self.in_notes && matches!(self.page, Some(Page::Account(_) | Page::SignIn(_) | Page::Org(_)));
        let name = me.map_or("Sign in…", |m| &*m.info.name).to_owned();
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
mod proof;

#[cfg(test)]
mod tests;
