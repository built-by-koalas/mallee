//! The relay in the app: who is signed in, and the pages shown in place of a thread. Nobody without a relay sees
//! more than the account row's way in, and nothing here asks the keychain until this machine has used one.
mod account;
mod api;
pub(crate) mod form;
mod org;
mod sign_in;
mod steps;

use crate::{Shell, Theme};
use api::{Api, Door};
use account::{Account, OpenOrg};
use form::blocking;
use gpui::{Context, Div, Entity, FontWeight, Role, Task, div, prelude::*, px, rgb};
use mallee::relay::ui::{AccountInfo, OrgRow, Refreshed, session_over};
use org::OrgPage;
use sign_in::SignIn;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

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
}

/// Who is signed in, until they are signed out.
#[derive(Clone)]
pub(crate) struct Me {
    api: Arc<dyn Api>,
    pub info: AccountInfo,
    here: Arc<AtomicBool>,
}

impl Me {
    fn new(api: Arc<dyn Api>) -> Self {
        Self { info: api.info(), api, here: Arc::new(true.into()) }
    }

    /// False once signed out, also for whoever signs in next, as the same account or another.
    fn here(&self) -> bool {
        self.here.load(Ordering::Relaxed)
    }

    /// Asks off the UI thread. Everything the relay or this machine's copy answers an account comes back this way.
    fn ask<T: Send + 'static>(&self, job: impl FnOnce(&dyn Api) -> T + Send + 'static) -> Late<T> {
        let api = self.api.clone();
        Late { answer: blocking(move || job(&*api)), me: self.clone() }
    }
}

/// An answer on its way to the account that asked.
pub(crate) struct Late<T> {
    answer: async_channel::Receiver<T>,
    me: Me,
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
                Ok(None) => {}
                Ok(Some(me)) => r.enter(me, cx),
                Err(e) => r.leave(Some(e), cx),
            })
            .ok();
        });
        Self { door, me: None, note: None, seen: None, offline: None, rounds: Some(task), page: None, leaving: None, stuck: None }
    }

    fn enter(&mut self, me: Me, cx: &mut Context<Self>) {
        self.end(Some(me));
        (self.note, self.page, self.stuck) = (None, None, None);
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

    /// The account before `next` is over, and so is all it still waits for.
    fn end(&mut self, next: Option<Me>) {
        if let Some(old) = std::mem::replace(&mut self.me, next) {
            old.here.store(false, Ordering::Relaxed);
        }
    }

    /// Signed out: nothing of the account stays on screen.
    fn leave(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        self.end(None);
        (self.seen, self.offline, self.rounds, self.note) = (None, None, None, why);
        // One still signing out must not end the next session, nor say it failed there.
        (self.leaving, self.stuck) = (None, None);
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
                let Some(seen) = me.ask(|api| api.refresh(None)).get().await else { return };
                let on = this.update(cx, |r, cx| r.took(seen, cx));
                if !matches!(on, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(ROUND).await;
            }
        }));
        cx.notify();
    }

    /// False once the session is over.
    fn took(&mut self, seen: Result<Refreshed, String>, cx: &mut Context<Self>) -> bool {
        match seen {
            Ok(seen) => (self.seen, self.offline) = (Some(seen), None),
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
}

impl Page {
    pub fn view(&self) -> gpui::AnyElement {
        match self {
            Self::SignIn(v) => v.clone().into_any_element(),
            Self::Account(v) => v.clone().into_any_element(),
            Self::Factory(v) => v.clone().into_any_element(),
            Self::Org(v) => v.clone().into_any_element(),
        }
    }

    pub fn title(&self, cx: &gpui::App) -> String {
        match self {
            Self::SignIn(_) => "Sign in".into(),
            Self::Account(_) => "Account".into(),
            Self::Org(_) => "Organization".into(),
            Self::Factory(v) => v.read(cx).title(),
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
            if relay.read(cx).me.is_none() && matches!(shell.page, Some(Page::Account(_))) {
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

    fn open_org(&mut self, org: String, cx: &mut Context<Self>) {
        let Some(relay) = self.relay.clone() else { return };
        let Some(me) = relay.read(cx).me.clone() else { return };
        let page = cx.new(|cx| OrgPage::new(relay, me, org, cx));
        self.show_page(Page::Org(page), cx);
    }

    /// The organizations this device may act in, over the sidebar. Nothing without one.
    pub(crate) fn org_row(&self, row: Div, cx: &Context<Self>) -> Option<gpui::Stateful<Div>> {
        let t = cx.global::<Theme>();
        let orgs: Vec<_> = self.relay.as_ref()?.read(cx).orgs().iter().filter(|o| o.approved).map(|o| o.org.clone()).collect();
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

    pub(crate) fn account_row(&self, row: Div, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = cx.global::<Theme>();
        let me = self.relay.as_ref().and_then(|r| r.read(cx).me.as_ref());
        let hover = t.hov;
        let open = !self.in_notes && matches!(self.page, Some(Page::Account(_) | Page::SignIn(_) | Page::Org(_)));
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
mod proof;

#[cfg(test)]
mod tests;
