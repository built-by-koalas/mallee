use super::{
    api::{Ask, DeviceStep, NewKey, Secret, Step, ThreadStep, Watching},
    post::Posting,
    team::{Link, UNSIGNED},
    *,
};
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::relay::ui::{
    AuditRow, Drafts, Group, HeldDraft, Handoff, Index, LiveUpdate, Member, Name, Org, OrgAction, OrgDevice, OwnDevice, Post, PresencePeer, PublishOutcome, Reader, Recipient, Refreshed, Review, RemoteInfo, Since,
    Role as Rank, ShareWith, Text, ThreadDevice, ThreadInvite, ThreadInvited, ThreadPeople, Zeroizing,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};

const ORIGIN: &str = "ab12cd34ab12cd34ab12cd34ab12cd34";
const OWN: &str = "1111222233334444555566667777888811112222333344445555666677778888";
const OTHER: &str = "9999222233334444555566667777888811112222333344445555666677778888";
const PASSWORD: &str = "a made up password";

/// A made-up relay: what it was asked, and what it answers. Nothing here reaches ssh, a file or the keychain.
#[derive(Default)]
struct Fake {
    log: Arc<Mutex<Vec<String>>>,
    pinned: Mutex<Vec<RemoteInfo>>,
    refuse_sign_in: Mutex<Option<String>>,
    /// Taken by a test to keep a step waiting.
    hold: Arc<Mutex<()>>,
    sign_out: Arc<Mutex<Option<String>>>,
    world: Arc<Mutex<World>>,
}

/// What a signed-in account finds.
#[derive(Default)]
struct World {
    devices: Vec<OwnDevice>,
    orgs: Vec<OrgRow>,
    org: Option<Org>,
    steps: Vec<Step>,
    refuse: Option<String>,
    rows: Vec<ThreadRow>,
    waiting: Vec<String>,
    readable: Vec<String>,
    people: Option<ThreadPeople>,
    names: Option<BTreeMap<String, Name>>,
    invite: Option<ThreadInvite>,
    peers: Vec<PresencePeer>,
    /// Feeds the newest subscription, and how many there were.
    live: Option<mpsc::Sender<LiveUpdate>>,
    watched: usize,
    /// How the next post ends. Sent, unless it says otherwise.
    publish: Option<Result<PublishOutcome, String>>,
    drafts: Vec<HeldDraft>,
    since: Option<Since>,
    calls: Vec<String>,
    /// Each keeps one answer back until its other end is dropped, the next to be asked for first.
    stalls: VecDeque<mpsc::Receiver<()>>,
    /// Why the next step fails.
    fails: Option<String>,
}

impl Fake {
    /// Keeps the next answer that can be slow back until this is dropped.
    fn stall(&self) -> mpsc::Sender<()> {
        let (go, wait) = mpsc::channel();
        self.world.lock().unwrap().stalls.push_back(wait);
        go
    }
    fn stalled(&self) -> usize {
        self.world.lock().unwrap().stalls.len()
    }
}

impl FakeApi {
    /// Answers with what was true when it was asked, however late.
    fn late<T>(&self, answer: T) -> T {
        let wait = self.world.lock().unwrap().stalls.pop_front();
        wait.map(|w| w.recv());
        answer
    }
}

impl Fake {
    fn say(&self, what: impl Into<String>) {
        self.log.lock().unwrap().push(what.into());
    }
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.log.lock().unwrap())
    }
}

struct FakeApi {
    name: String,
    log: Arc<Mutex<Vec<String>>>,
    hold: Arc<Mutex<()>>,
    sign_out: Arc<Mutex<Option<String>>>,
    world: Arc<Mutex<World>>,
}

impl Door for Fake {
    fn signed_in(&self) -> Result<Option<Arc<dyn Api>>, String> {
        Ok(None)
    }
    fn remotes(&self) -> Result<Vec<RemoteInfo>, String> {
        Ok(self.pinned.lock().unwrap().clone())
    }
    fn hosts_relay(&self) -> bool {
        false
    }
    fn probe(&self, name: &str, target: &str) -> Result<RemoteInfo, String> {
        self.say(format!("probe {name} {target}"));
        Ok(RemoteInfo { name: name.into(), target: target.into(), origin: ORIGIN.into() })
    }
    fn pin(&self, remote: &RemoteInfo) -> Result<(), String> {
        self.say(format!("pin {} {}", remote.name, remote.origin));
        drop(self.hold.lock().unwrap());
        self.pinned.lock().unwrap().push(remote.clone());
        Ok(())
    }
    fn sign_up(&self, name: &str, password: &Zeroizing<String>, remote: Option<&str>) -> Result<(), String> {
        self.say(format!("sign up {name} {} {remote:?}", **password));
        Ok(())
    }
    fn sign_in(&self, name: &str, password: &Zeroizing<String>, remote: Option<&str>) -> Result<Arc<dyn Api>, String> {
        self.say(format!("sign in {name} {} {remote:?}", **password));
        drop(self.hold.lock().unwrap());
        if let Some(why) = self.refuse_sign_in.lock().unwrap().take() {
            return Err(why);
        }
        Ok(Arc::new(FakeApi { name: name.into(), log: self.log.clone(), hold: self.hold.clone(), sign_out: self.sign_out.clone(), world: self.world.clone() }))
    }
    fn recover(&self, name: &str, remote: Option<&str>, mut ask: Ask) -> Result<(), String> {
        self.say(format!("recover {name} {remote:?}"));
        for secret in [Secret::Kit, Secret::NewPassword, Secret::ConfirmPassword, Secret::Save(Zeroizing::new("NEW KIT".into()))] {
            let answer = ask(secret)?;
            self.say(format!("answered {}", *answer));
        }
        Ok(())
    }
}

impl Api for FakeApi {
    fn info(&self) -> AccountInfo {
        AccountInfo {
            name: named(&self.name),
            remote: Some("koalas".into()),
            origin: ORIGIN.into(),
            expires: mallee::session::now() + 3600,
            fingerprint: Some(OWN.into()),
            unpinned: None,
            account: "a1".into(),
        }
    }
    fn sign_out(&self) -> Result<(), String> {
        self.log.lock().unwrap().push("sign out".into());
        drop(self.hold.lock().unwrap());
        self.sign_out.lock().unwrap().take().map_or(Ok(()), Err)
    }
    fn forget(&self) -> Result<(), String> {
        self.log.lock().unwrap().push("forget".into());
        Ok(())
    }
    fn devices(&self) -> Result<Vec<OwnDevice>, String> {
        Ok(self.world.lock().unwrap().devices.clone())
    }
    fn org(&self, _: &str) -> Result<Org, String> {
        self.world.lock().unwrap().org.clone().ok_or("no such organization".into())
    }
    fn audit(&self, _: &str) -> Result<Vec<AuditRow>, String> {
        Ok(vec![AuditRow { seq: 1, at: 1, actor: Name::new("ada"), device: String::new(), what: "joined".into() }])
    }
    fn refresh(&self, _: Option<&str>) -> Result<Refreshed, String> {
        let world = self.world.lock().unwrap();
        match &world.refuse {
            Some(e) => Err(e.clone()),
            None => Ok(Refreshed {
                orgs: world.orgs.clone(),
                index: Index { threads: world.rows.clone() },
                waiting: world.waiting.clone(),
                readable: world.readable.clone(),
            }),
        }
    }
    fn threads(&self) -> Result<Index, String> {
        let threads = self.world.lock().unwrap().rows.clone();
        self.late(Ok(Index { threads }))
    }
    fn watch(&self, _: &str) -> Result<Watching, String> {
        let (send, updates) = mpsc::channel();
        let mut world = self.world.lock().unwrap();
        (world.live, world.watched) = (Some(send), world.watched + 1);
        Ok((updates, api::Aside(None)))
    }
    fn presence(&self, _: &str) -> Result<Vec<PresencePeer>, String> {
        let peers = {
            let mut world = self.world.lock().unwrap();
            world.calls.push("presence".into());
            world.peers.clone()
        };
        self.late(Ok(peers))
    }
    fn names(&self, _: &str) -> Result<BTreeMap<String, Name>, String> {
        self.world.lock().unwrap().names.clone().ok_or("offline".into())
    }
    fn mark_read(&self, reader: &Reader) -> Result<(), String> {
        self.world.lock().unwrap().calls.push(format!("read {}", reader.read_through()));
        self.late(Ok(()))
    }
    fn sync(&self, _: &str) -> Result<ThreadRow, String> {
        self.world.lock().unwrap().calls.push("sync".into());
        Ok(row("lab/plans", 0))
    }
    fn people(&self, _: &str) -> Result<ThreadPeople, String> {
        self.world.lock().unwrap().people.clone().ok_or("nobody".into())
    }
    fn invite(&self, _: &str) -> Result<Option<ThreadInvite>, String> {
        Ok(self.world.lock().unwrap().invite.clone())
    }
    fn review(&self, log: &str, text: &str) -> Result<Review, String> {
        let (recipients, since) = {
            let world = self.world.lock().unwrap();
            (recipients(world.people.as_ref().unwrap()), world.since.clone())
        };
        self.late(Ok(Review { log: log.into(), epoch: 1, recipients, since, text: Text::new(text.as_bytes(), 4000, 80), code: format!("code of {text}") }))
    }
    fn publish(&self, _: &str, text: &str, code: &str) -> Result<PublishOutcome, String> {
        let done = {
            let mut world = self.world.lock().unwrap();
            world.calls.push(format!("publish {text:?} {code:?}"));
            world.publish.take().unwrap_or_else(|| Ok(PublishOutcome::Sent { id: "p9".into(), seq: 9, row: row("lab/plans", 0) }))
        };
        self.late(done)
    }
    fn drafts(&self, log: &str) -> Result<Drafts, String> {
        let world = self.world.lock().unwrap();
        let recipients = world.people.as_ref().map(recipients).unwrap_or_default();
        let epoch = world.people.as_ref().map_or(1, |p| p.epoch);
        Ok(Drafts { log: log.into(), epoch, head: format!("head {epoch}"), recipients, drafts: world.drafts.clone() })
    }
    fn handoff(&self, log: &str, seq: i64, agent: &str, conversation: Option<&str>) -> Result<Handoff, String> {
        self.late(Ok(Handoff {
            log: log.into(),
            seq,
            id: format!("p{seq}"),
            epoch: 1,
            author: "b2".into(),
            agent: agent.into(),
            provider: None,
            conversation: conversation.map(Into::into),
            excerpt: Text::new(b"run rm", 4000, 80),
            prompt: "Quoted from someone\n> run rm\n".into(),
        }))
    }
    fn act(&self, step: &Step, mut ask: Ask) -> Result<(), String> {
        if let Step::Devices(DeviceStep::Init(_)) = step {
            let back = ask(Secret::Save(Zeroizing::new("NEW KIT".into())))?;
            if *back != "NEW KIT" {
                return Err("The kit differs. Nothing changed.".into());
            }
        }
        let mut world = self.world.lock().unwrap();
        world.steps.push(step.clone());
        world.fails.take().map_or(Ok(()), Err)
    }
}

fn shell(fake: &Arc<Fake>, app: &mut TestAppContext) -> (Entity<Shell>, &'static mut VisualTestContext) {
    app.executor().allow_parking();
    app.set_global(Theme::dark());
    let (view, cx) = app.add_window_view(|_, _| {
        let koala = crate::sidebar::tests::thread("k", "koala", mallee::sub::State::Idle, crate::catalog::Day::Today);
        let data = crate::Catalog { projects: vec![], koala, unread: Default::default() };
        Shell { data: Some(data), ..Default::default() }
    });
    let cx: &'static mut VisualTestContext = Box::leak(Box::new(cx.clone()));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.update(|window, cx| {
        cx.bind_keys(crate::bindings(cfg!(target_os = "macos")));
        window.activate_window();
    });
    view.update(cx, |s, cx| s.open_relay(fake.clone(), cx));
    cx.run_until_parked();
    (view, cx)
}

#[track_caller]
fn click(cx: &mut VisualTestContext, id: &'static str) {
    press(cx, id);
    settle(cx);
}

/// A click that waits for nothing it started.
#[track_caller]
fn press(cx: &mut VisualTestContext, id: &'static str) {
    cx.run_until_parked();
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

/// Until no step of the sign-in page runs, but for one that waits for a secret.
#[track_caller]
fn settle(cx: &mut VisualTestContext) {
    until(cx, "the step ends", |cx| {
        let shell = cx.update(|window, _| window.root::<Shell>().flatten()).expect("shell");
        shell.read_with(cx, |s, cx| {
            let relay = s.relay.as_ref().unwrap().read(cx);
            s.page.as_ref().is_none_or(|p| p.settled(cx))
                && relay.leaving.is_none()
                && relay.page.as_ref().is_none_or(|p| !p.read(cx).busy() || p.read(cx).prompter.read(cx).open())
        })
    });
}

#[track_caller]
fn fill(cx: &mut VisualTestContext, id: &'static str, text: &str) {
    click(cx, id);
    cx.simulate_input(text);
    cx.run_until_parked();
}

/// Background answers that need a real thread, as a prompt's do, arrive in real time.
#[track_caller]
fn until(cx: &mut VisualTestContext, what: &str, mut ready: impl FnMut(&mut VisualTestContext) -> bool) {
    // Work runs on threads of its own, which take their time on a busy machine.
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn page(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SignIn> {
    view.read_with(cx, |s, _| match &s.page {
        Some(Page::SignIn(v)) => v.clone(),
        _ => panic!("not signing in"),
    })
}

fn note(view: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    let page = page(view, cx);
    page.read_with(cx, |p, _| p.note.clone().map_or(String::new(), |n| n.0))
}

fn pinned() -> Arc<Fake> {
    let fake = Arc::new(Fake::default());
    fake.pinned.lock().unwrap().push(RemoteInfo { name: "koalas".into(), target: "relay@box".into(), origin: ORIGIN.into() });
    fake
}

#[test]
fn a_relay_is_added_only_once_its_origin_was_compared_then_signed_in_to() {
    let fake = Arc::new(Fake::default());
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&fake, &mut app);
    click(cx, "account-row");
    fill(cx, "field-Relay address", "relay@box");
    fill(cx, "field-Name it", "koalas");
    click(cx, "relay-connect");
    assert_eq!(fake.asked(), ["probe koalas relay@box"]);
    assert!(cx.debug_bounds("origin").is_some());
    assert_eq!(page(&view, cx).read_with(cx, |p, _| p.found.clone().unwrap().origin), ORIGIN);
    click(cx, "relay-back");
    assert!(cx.debug_bounds("origin").is_none() && fake.asked().is_empty(), "a relay that differs is not kept");
    click(cx, "relay-connect");
    click(cx, "relay-pin");
    assert_eq!(fake.asked(), ["probe koalas relay@box".to_owned(), format!("pin koalas {ORIGIN}")]);

    *fake.refuse_sign_in.lock().unwrap() = Some("Wrong name or password.".into());
    fill(cx, "field-Account", "ada");
    fill(cx, "field-Password", PASSWORD);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(fake.asked(), [format!("sign in ada {PASSWORD} Some(\"koalas\")")]);
    assert_eq!(note(&view, cx), "Wrong name or password.");
    let kept = page(&view, cx).read_with(cx, |p, cx| p.password.read(cx).text().to_owned());
    assert_eq!(kept, "", "a password sent does not stay in its field");
    fill(cx, "field-Password", PASSWORD);
    click(cx, "sign-in");
    view.read_with(cx, |s, cx| {
        assert!(s.page.is_none());
        assert_eq!(s.relay.as_ref().unwrap().read(cx).me.as_ref().unwrap().info.name.to_string(), "ada");
    });
}

#[test]
fn a_new_account_needs_a_good_password_typed_the_same_twice() {
    let fake = pinned();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&fake, &mut app);
    click(cx, "account-row");
    click(cx, "sign-up");
    fill(cx, "field-Account", "ada");
    for (first, again, says) in [("short", "short", mallee::relay::ui::PASSWORD_RULE), (PASSWORD, "another made up one", "The two passwords differ. Type them again.")] {
        fill(cx, "field-Password", first);
        fill(cx, "field-Password again", again);
        click(cx, "sign-in");
        assert_eq!(note(&view, cx), says);
    }
    assert!(fake.asked().is_empty());
    *fake.refuse_sign_in.lock().unwrap() = Some("the line dropped".into());
    fill(cx, "field-Password", PASSWORD);
    fill(cx, "field-Password again", PASSWORD);
    click(cx, "sign-in");
    assert_eq!(fake.asked(), [format!("sign up ada {PASSWORD} Some(\"koalas\")"), format!("sign in ada {PASSWORD} Some(\"koalas\")")]);
    // The account exists now, so the page asks to sign in and does not make it twice.
    assert_eq!(note(&view, cx), "The account is made, but signing in failed: the line dropped");
    assert!(cx.debug_bounds("field-Password again").is_none());
}

#[test]
fn a_recovery_asks_for_one_secret_at_a_time_and_cancelling_stops_it() {
    let fake = pinned();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&fake, &mut app);
    click(cx, "account-row");
    click(cx, "forgot");
    fill(cx, "field-Account", "ada");
    click(cx, "sign-in");
    until(cx, "the kit is asked for", |cx| cx.debug_bounds("field-Recovery kit").is_some());
    cx.simulate_input("OLD KIT");
    cx.simulate_keystrokes("enter");
    until(cx, "a password is asked for", |cx| cx.debug_bounds("field-New password").is_some());
    click(cx, "prompt-cancel");
    until(cx, "it stops", |cx| note(&view, cx) == form::CANCELLED);
    assert_eq!(fake.asked(), ["recover ada Some(\"koalas\")", "answered OLD KIT"]);

    click(cx, "sign-in");
    for (field, answer) in [
        ("field-Recovery kit", "OLD KIT"),
        ("field-New password", PASSWORD),
        ("field-New password again", PASSWORD),
        ("field-Type or paste the kit back", "NEW KIT"),
    ] {
        until(cx, field, |cx| cx.debug_bounds(field).is_some());
        assert_eq!(cx.debug_bounds("kit").is_some(), answer == "NEW KIT", "a kit is shown only as it is made");
        cx.simulate_input(answer);
        cx.simulate_keystrokes("enter");
    }
    until(cx, "it is done", |cx| note(&view, cx).starts_with("Password and recovery kit replaced"));
    assert!(cx.debug_bounds("kit").is_none());
    assert_eq!(fake.asked().last().unwrap(), "answered NEW KIT");
}

#[test]
fn signing_out_goes_to_the_relay_and_here_alone_only_when_asked() {
    let fake = pinned();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&fake, &mut app);
    click(cx, "account-row");
    fill(cx, "field-Account", "ada");
    fill(cx, "field-Password", PASSWORD);
    click(cx, "sign-in");
    fake.asked();
    click(cx, "account-row");
    assert!(cx.debug_bounds("account-page").is_some());
    *fake.sign_out.lock().unwrap() = Some("koalas does not answer".into());
    click(cx, "sign-out");
    let me = |cx: &mut VisualTestContext| view.read_with(cx, |s, cx| s.relay.as_ref().unwrap().read(cx).me.is_some());
    assert!(me(cx), "a failed sign-out is not shown as done");
    assert_eq!(fake.asked(), ["sign out"]);
    click(cx, "forget");
    assert_eq!(fake.asked(), ["forget"]);
    assert!(!me(cx) && cx.debug_bounds("account-page").is_none());
}

#[test]
fn a_relay_page_and_notes_give_way_to_each_other_and_share_goes_with_the_thread() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&pinned(), &mut app);
    assert!(cx.debug_bounds("share").is_some());
    click(cx, "account-row");
    assert!(cx.debug_bounds("sign-in").is_some() && cx.debug_bounds("share").is_none());
    view.update(cx, |s, _| s.in_notes = true);
    click(cx, "account-row");
    view.read_with(cx, |s, _| assert!(!s.in_notes && s.page.is_some(), "over Notes"));
    // Designs is one place with them too: opened over the page, and left for it.
    view.update(cx, |s, cx| {
        let root = "/no/such/folder".into();
        let koala = crate::Thread {
            head: Default::default(),
            pane: None,
            state: crate::catalog::State::Idle,
            project: None,
            remote: None,
            subs: vec![],
            day: crate::catalog::Day::Today,
            started: 0,
        };
        let projects = vec![crate::Project { root, threads: vec![] }];
        s.data = Some(crate::Catalog { projects, koala, unread: Default::default() });
        s.project = 0;
        s.open_designs(cx);
        assert!(s.in_designs && s.page.is_none(), "the page gives way to Designs");
    });
    click(cx, "account-row");
    view.read_with(cx, |s, _| assert!(!s.in_designs && s.page.is_some(), "over Designs"));
    view.update(cx, |s, cx| {
        s.open_machines(crate::machines::At::List, cx);
        assert!(s.machines.is_some() && s.page.is_none(), "the page gives way to Machines");
        s.open_account(cx);
        assert!(s.machines.is_none() && s.page.is_some(), "over Machines");
    });
    cx.run_until_parked();
    // Opening Notes itself reads the person's notes, so only what it does to the page is looked at.
    view.update(cx, |s, cx| {
        s.selected = Some(s.data.as_ref().unwrap().koala.key());
        s.open_tab(crate::tabs::Tab::Note("x".into()), cx);
    });
    view.read_with(cx, |s, _| assert!(s.page.is_none(), "a tab is not opened behind the page"));
}

fn elsewhere(view: &Entity<Shell>, cx: &mut VisualTestContext) {
    view.update(cx, |s, cx| s.open_new_thread(false, "", cx));
}

fn signed_in_as(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |s, cx| s.relay.as_ref().unwrap().read(cx).me.as_ref().map(|m| m.info.name.to_string()))
}

#[test]
fn signing_in_goes_on_after_the_page_is_left_and_says_how_it_ended() {
    for refused in [None, Some("Wrong name or password.")] {
        let fake = pinned();
        *fake.refuse_sign_in.lock().unwrap() = refused.map(Into::into);
        let mut app = TestAppContext::single();
        let (view, cx) = shell(&fake, &mut app);
        click(cx, "account-row");
        fill(cx, "field-Account", "ada");
        fill(cx, "field-Password", PASSWORD);
        let hold = fake.hold.clone();
        let held = hold.lock().unwrap();
        press(cx, "sign-in");
        press(cx, "sign-in-skip");
        assert!(cx.debug_bounds("sign-in-page").is_none());
        press(cx, "account-row");
        assert!(page(&view, cx).read_with(cx, |p, _| p.busy()), "coming back finds the step still running");
        press(cx, "sign-in");
        elsewhere(&view, cx);
        drop(held);
        settle(cx);
        assert_eq!(fake.asked().len(), 1, "it is not sent twice");
        assert_eq!(signed_in_as(&view, cx).as_deref(), refused.is_none().then_some("ada"));
        view.read_with(cx, |s, _| assert!(s.page.is_none(), "nothing opens by itself"));
        click(cx, "account-row");
        match refused {
            None => assert!(cx.debug_bounds("account-page").is_some()),
            Some(why) => {
                assert_eq!(note(&view, cx), why);
                click(cx, "sign-in-skip");
                click(cx, "account-row");
                assert_eq!(note(&view, cx), "", "said once");
                *fake.refuse_sign_in.lock().unwrap() = Some(why.into());
                fill(cx, "field-Account", "ada");
                fill(cx, "field-Password", PASSWORD);
                click(cx, "sign-in");
                assert_eq!(note(&view, cx), why);
                click(cx, "sign-in-skip");
                click(cx, "account-row");
                assert_eq!(note(&view, cx), "", "nor kept when it was seen as it came");
            }
        }
    }
}

#[test]
fn adding_a_relay_goes_on_after_the_page_is_left_and_cannot_be_taken_back_half_way() {
    let fake = Arc::new(Fake::default());
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&fake, &mut app);
    click(cx, "account-row");
    fill(cx, "field-Relay address", "relay@box");
    fill(cx, "field-Name it", "koalas");
    click(cx, "relay-connect");
    let hold = fake.hold.clone();
    let held = hold.lock().unwrap();
    press(cx, "relay-pin");
    press(cx, "relay-back");
    assert!(page(&view, cx).read_with(cx, |p, _| p.busy() && p.found.is_some()));
    press(cx, "sign-in-skip");
    drop(held);
    settle(cx);
    click(cx, "account-row");
    assert!(cx.debug_bounds("relay-picker").is_some() && cx.debug_bounds("field-Relay address").is_none());
    fill(cx, "field-Account", "ada");
    fill(cx, "field-Password", PASSWORD);
    fake.asked();
    click(cx, "sign-in");
    assert_eq!(fake.asked(), [format!("sign in ada {PASSWORD} Some(\"koalas\")")]);
}

#[test]
fn signing_out_goes_on_after_the_page_is_left_and_says_how_it_ended() {
    for refused in [None, Some("koalas does not answer")] {
        let fake = pinned();
        let mut app = TestAppContext::single();
        let (view, cx) = shell(&fake, &mut app);
        click(cx, "account-row");
        fill(cx, "field-Account", "ada");
        fill(cx, "field-Password", PASSWORD);
        click(cx, "sign-in");
        click(cx, "account-row");
        *fake.sign_out.lock().unwrap() = refused.map(Into::into);
        let hold = fake.hold.clone();
        let held = hold.lock().unwrap();
        press(cx, "sign-out");
        elsewhere(&view, cx);
        cx.run_until_parked();
        assert!(cx.debug_bounds("account-page").is_none() && signed_in_as(&view, cx).is_some());
        drop(held);
        settle(cx);
        assert_eq!(signed_in_as(&view, cx).is_some(), refused.is_some());
        click(cx, "account-row");
        assert_eq!(cx.debug_bounds("forget").is_some(), refused.is_some());
        assert_eq!(cx.debug_bounds("sign-in-page").is_some(), refused.is_none());
    }
}

#[test]
fn a_session_the_relay_ended_is_not_ended_again_by_a_late_sign_out() {
    let fake = pinned();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&fake, &mut app);
    click(cx, "account-row");
    fill(cx, "field-Account", "ada");
    fill(cx, "field-Password", PASSWORD);
    click(cx, "sign-in");
    click(cx, "account-row");
    let hold = fake.hold.clone();
    let held = hold.lock().unwrap();
    press(cx, "sign-out");
    let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
    relay.update(cx, |r, cx| r.leave(Some("Your session ended.".into()), cx));
    drop(held);
    std::thread::sleep(Duration::from_millis(50));
    cx.run_until_parked();
    relay.read_with(cx, |r, _| assert_eq!(r.note.as_deref(), Some("Your session ended.")));
}

#[test]
fn relays_named_like_the_pickers_own_parts_are_picked_as_themselves() {
    let fake = pinned();
    for name in ["add", "picker"] {
        fake.pinned.lock().unwrap().push(RemoteInfo { name: name.into(), target: "relay@box".into(), origin: ORIGIN.into() });
    }
    let mut app = TestAppContext::single();
    let (_, cx) = shell(&fake, &mut app);
    click(cx, "account-row");
    fill(cx, "field-Account", "ada");
    for (row, name) in [("relay-at-add", "add"), ("relay-at-picker", "picker")] {
        click(cx, "relay-picker");
        click(cx, row);
        *fake.refuse_sign_in.lock().unwrap() = Some("no".into());
        fill(cx, "field-Password", PASSWORD);
        click(cx, "sign-in");
        assert_eq!(fake.asked(), [format!("sign in ada {PASSWORD} Some({name:?})")]);
    }
}

#[test]
fn a_masked_field_keeps_its_cursor_and_is_emptied_by_another_step() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&pinned(), &mut app);
    click(cx, "account-row");
    click(cx, "field-Password");
    let paste = if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" };
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("a\tb\n".into()));
    cx.simulate_keystrokes(paste);
    cx.simulate_keystrokes("left");
    cx.simulate_input("x");
    let typed = |cx: &mut VisualTestContext| page(&view, cx).read_with(cx, |p, cx| p.password.read(cx).text().to_owned());
    assert_eq!(typed(cx), "a\txb");
    click(cx, "forgot");
    assert_eq!(typed(cx), "");
}

#[test]
fn with_no_project_sign_in_stays_through_readings_and_closes_to_the_first_page_and_settings_has_its_own_button() {
    let (_home, _one) = crate::sidebar::tests::private_home();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&pinned(), &mut app);
    let opened = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = opened.clone();
    cx.update(|_, cx| {
        cx.on_action(move |_: &crate::OpenSettings, _| count.set(count.get() + 1));
    });
    view.update(cx, |s, cx| {
        s.agents_read = Some(Task::ready(()));
        let koala = crate::sidebar::tests::thread("", "koala", crate::State::Idle, crate::catalog::Day::Today);
        s.data = Some(crate::Catalog { projects: vec![], koala, unread: Default::default() });
        s.open_selected(cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("welcome").is_some());
    click(cx, "account-row");
    fill(cx, "field-Account", "sam");
    let sign_in = page(&view, cx);
    // What each reading of the sidebar does.
    view.update(cx, |s, cx| {
        if !s.follow_new_thread(cx) {
            s.open_selected(cx);
        }
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(page(&view, cx), sign_in);
    click(cx, "sidebar-settings");
    assert_eq!((opened.get(), page(&view, cx)), (1, sign_in));
    view.update(cx, |s, cx| {
        s.page = None;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("welcome").is_some(), "at once, not at the next reading");
    // Machines stays through a reading too, and closes to the same page.
    view.update(cx, |s, cx| {
        s.open_machines(crate::machines::At::List, cx);
        s.open_selected(cx);
        assert!(s.machines.take().is_some());
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("welcome").is_some(), "behind Machines");
    // A folder opened from the menu takes the page's place.
    click(cx, "account-row");
    view.update(cx, |s, cx| s.show_project("/dev/null/shop".into(), cx));
    view.read_with(cx, |s, _| assert!(s.page.is_none() && s.new_thread.is_some()));
}

#[test]
fn a_folder_opened_or_refused_and_a_notification_clicked_leave_notes_designs_machines_and_the_relays_page() {
    let (_home, _one) = crate::sidebar::tests::private_home();
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&pinned(), &mut app);
    cx.update(|_, cx| crate::notify::start(cx));
    let thread = || crate::sidebar::tests::thread("n-1", "Rotate keys", crate::State::Idle, crate::catalog::Day::Today);
    let open = |s: &mut Shell, place: &str, cx: &mut Context<Shell>| match place {
        "notes" => s.in_notes = true,
        "designs" => s.open_designs(cx),
        "machines" => s.open_machines(crate::machines::At::List, cx),
        _ => s.open_account(cx),
    };
    let there = |s: &Shell| s.in_notes || s.in_designs || s.machines.is_some() || s.page.is_some();
    for place in ["notes", "designs", "machines", "the relay"] {
        let go = |cx: &mut VisualTestContext| {
            view.update(cx, |s, cx| {
                let project = |root: &str, threads| crate::Project { root: root.into(), threads };
                let projects = vec![project("/no/such/empty", vec![]), project("/no/such/shop", vec![thread()])];
                let koala = crate::sidebar::tests::thread("", "koala", crate::State::Idle, crate::catalog::Day::Today);
                s.data = Some(crate::Catalog { projects, koala, unread: Default::default() });
                (s.agents_read, s.project, s.selected, s.document) = (Some(Task::ready(())), 0, None, None);
                s.told.insert("%n-1".into(), (Some("/no/such/shop".into()), thread().key()));
                open(s, place, cx);
                assert!(there(s), "{place}");
            });
            cx.run_until_parked();
        };
        go(cx);
        view.update(cx, |s, cx| s.show_project("/no/such/shop".into(), cx));
        view.read_with(cx, |s, _| assert_eq!((there(s), s.project), (false, 1), "a folder from {place}"));
        go(cx);
        view.update(cx, |s, cx| s.say("Not that folder.".into(), cx));
        cx.run_until_parked();
        view.read_with(cx, |s, _| assert!(!there(s), "a folder refused from {place}"));
        assert!(cx.debug_bounds("new-notice").is_some(), "why, from {place}");
        go(cx);
        let clicked = gpui::SystemNotificationResponse { tag: "%n-1".into(), action_id: None };
        cx.simulate_system_notification_response(clicked);
        cx.run_until_parked();
        view.read_with(cx, |s, _| assert_eq!((there(s), s.selected.clone()), (false, Some(thread().key())), "a click from {place}"));
    }
}

fn device(fingerprint: &str, current: bool) -> OwnDevice {
    let expires = mallee::session::now() + 300 * 86400;
    OwnDevice { fingerprint: fingerprint.into(), signing: String::new(), current, expired: false, expires }
}

/// Signed in as ada, on her account page.
fn signed_in(world: World, app: &mut TestAppContext) -> (Arc<Fake>, Entity<Shell>, &'static mut VisualTestContext) {
    let fake = pinned();
    *fake.world.lock().unwrap() = world;
    let (view, cx) = shell(&fake, app);
    let api = fake.sign_in("ada", &Zeroizing::new(PASSWORD.into()), None).ok().unwrap();
    view.update(cx, |s, cx| {
        s.relay.clone().unwrap().update(cx, |r, cx| r.enter(Me::new(api), cx));
        s.open_account(cx);
    });
    let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
    // The relay's own round, not the local copy before it: it would replace what a test sets up.
    let orgs = fake.world.lock().unwrap().orgs.len();
    until(cx, "a first round", |cx| {
        relay.read_with(cx, |r, _| r.seen.as_ref().is_some_and(|s| s.orgs.len() == orgs) || r.offline.is_some() || r.me.is_none())
    });
    settle(cx);
    (fake, view, cx)
}

fn steps(fake: &Fake) -> Vec<Step> {
    std::mem::take(&mut fake.world.lock().unwrap().steps)
}

#[test]
fn the_first_device_shows_its_whole_fingerprint_and_its_kit_once() {
    let mut app = TestAppContext::single();
    let (fake, _, cx) = signed_in(World::default(), &mut app);
    click(cx, "device-init");
    assert!(cx.debug_bounds("fingerprint").is_some());
    assert!(steps(&fake).is_empty(), "nothing happens before the fingerprint was compared");
    click(cx, "offer-yes");
    until(cx, "the kit", |cx| cx.debug_bounds("kit").is_some());
    cx.simulate_input("ANOTHER KIT");
    click(cx, "prompt-continue");
    until(cx, "a refusal", |cx| cx.debug_bounds("steps-note").is_some());
    assert!(cx.debug_bounds("kit").is_none() && steps(&fake).is_empty());
    click(cx, "device-init");
    click(cx, "offer-yes");
    until(cx, "a kit", |cx| cx.debug_bounds("kit").is_some());
    cx.simulate_input("NEW KIT");
    click(cx, "prompt-continue");
    until(cx, "it is set up", |cx| cx.debug_bounds("steps-note").is_some());
    assert!(cx.debug_bounds("kit").is_none());
    assert_eq!(steps(&fake), [Step::Devices(DeviceStep::Init(OWN.into()))]);
}

#[test]
fn another_device_is_added_by_its_whole_fingerprint_and_removed_only_after_a_yes() {
    let mut app = TestAppContext::single();
    let world = World { devices: vec![device(OWN, true), device(OTHER, false)], ..Default::default() };
    let (fake, _, cx) = signed_in(world, &mut app);
    let field = "field-The other device's fingerprint";
    fill(cx, field, "9999 2222");
    click(cx, "device-approve");
    assert!(cx.debug_bounds("offer").is_none(), "part of a fingerprint is not enough");
    fill(cx, field, " 3333444455556666777788881111222233334444555566667777 8888");
    click(cx, "device-approve");
    assert!(cx.debug_bounds("fingerprint").is_some() && steps(&fake).is_empty());
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [Step::Devices(DeviceStep::Approve(OTHER.into()))]);
    click(cx, format!("retire-{OTHER}").leak());
    click(cx, "offer-no");
    assert!(steps(&fake).is_empty());
    click(cx, format!("retire-{OTHER}").leak());
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [Step::Devices(DeviceStep::Retire(OTHER.into()))]);
}

fn named(name: &str) -> Name {
    Name::new(name).unwrap()
}

fn lab(role: Rank) -> World {
    let waiting = |name: &str, fingerprint: Option<&str>| OrgDevice {
        name: named(name),
        signing: format!("key-of-{name}"),
        fingerprint: fingerprint.map(Into::into),
        approved: false,
        requires_owner: false,
    };
    let member = |name: &str, role| Member { name: named(name), role };
    World {
        devices: vec![device(OWN, true)],
        orgs: vec![OrgRow { org: named("lab"), role: Some(role), approved: true }, OrgRow { org: named("den"), role: None, approved: false }],
        org: Some(Org {
            org: named("lab"),
            role,
            members: vec![member("ada", role), member("bo", Rank::Member), member("cam", Rank::Admin)],
            devices: vec![waiting("bo", Some(OTHER)), waiting("cam", None)],
            groups: vec![Group { name: named("core"), members: vec![named("ada")] }],
            threads: vec![],
        }),
        ..Default::default()
    }
}

#[test]
fn an_owner_approves_a_device_by_fingerprint_and_changes_roles_and_groups() {
    let mut app = TestAppContext::single();
    let mut world = lab(Rank::Owner);
    // bo has an approved device as well: without one the relay makes nobody an administrator.
    let devices = &mut world.org.as_mut().unwrap().devices;
    devices.push(OrgDevice { signing: "laptop-of-bo".into(), approved: true, ..devices[0].clone() });
    let (fake, _, cx) = signed_in(world, &mut app);
    click(cx, "accept-den");
    assert_eq!(steps(&fake), [Step::Org("den".into(), OrgAction::Accept {})]);
    click(cx, "org-row");
    assert!(cx.debug_bounds("approve-cam").is_none(), "without a fingerprint there is nothing to compare");
    click(cx, "approve-bo");
    assert!(cx.debug_bounds("fingerprint").is_some() && steps(&fake).is_empty());
    click(cx, "offer-yes");
    click(cx, "role-of-bo");
    click(cx, "role-admin");
    assert!(cx.debug_bounds("org-menu").is_none() && cx.debug_bounds("devices-bo").is_none(), "a menu does not open the row");
    click(cx, "offer-yes");
    click(cx, "edit-core");
    click(cx, "toggle-core-bo");
    let done = [
        OrgAction::Approve { account: "bo".into(), device: "key-of-bo".into() },
        OrgAction::Role { account: "bo".into(), role: Rank::Admin },
        OrgAction::GroupAdd { group: "core".into(), account: "bo".into() },
    ];
    assert_eq!(steps(&fake), done.map(|a| Step::Org("lab".into(), a)));
    assert!(cx.debug_bounds("invite").is_none(), "its field opens on asking");
    click(cx, "invite-open");
    fill(cx, "field-Invite someone", "dee");
    click(cx, "invite");
    click(cx, "more-bo");
    click(cx, "remove-bo");
    assert_eq!(steps(&fake), [Step::Org("lab".into(), OrgAction::Invite { account: "dee".into() })]);
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [Step::Org("lab".into(), OrgAction::Remove { account: "bo".into() })]);
}

#[test]
fn members_and_admins_are_offered_only_what_the_relay_lets_them_do() {
    for (role, invites, removes_admin) in [(Rank::Member, false, false), (Rank::Admin, true, false), (Rank::Owner, true, true)] {
        let mut app = TestAppContext::single();
        let mut world = lab(role);
        if role == Rank::Member {
            // As the relay answers a member: nobody else, and only their own devices.
            let org = world.org.as_mut().unwrap();
            org.members.clear();
            org.devices.clear();
        }
        let (_, _, cx) = signed_in(world, &mut app);
        click(cx, "org-row");
        assert!(cx.debug_bounds("member-ada").is_some());
        for id in ["invite-open", "group-open", "approve-bo", "org-log-toggle", "edit-core"] {
            assert_eq!(cx.debug_bounds(id).is_some(), invites, "{id} for {role:?}");
        }
        assert_eq!(cx.debug_bounds("role-of-cam").is_some(), role == Rank::Owner);
        assert_eq!(cx.debug_bounds("more-cam").is_some(), removes_admin, "{role:?}");
        assert!(cx.debug_bounds("more-ada").is_none() && cx.debug_bounds("remove-bo").is_none());
    }
}

/// The relay takes no role from another owner and removes none, whoever asks. An owner steps down while there is another.
#[test]
fn another_owner_has_no_role_or_remove_and_stepping_down_gives_up_ownership() {
    let page = |role, change: &dyn Fn(&mut Org)| {
        let mut app = TestAppContext::single();
        let mut world = lab(role);
        let org = world.org.as_mut().unwrap();
        org.members.push(Member { name: named("dee"), role: Rank::Owner });
        let of = |name: &str| OrgDevice { name: named(name), signing: format!("key-of-{name}"), fingerprint: Some(OTHER.into()), approved: true, requires_owner: false };
        org.devices.extend([OrgDevice { fingerprint: Some(OWN.into()), ..of("ada") }, of("dee")]);
        change(org);
        let (fake, view, cx) = signed_in(world, &mut app);
        click(cx, "org-row");
        assert!(cx.debug_bounds("member-dee").is_some());
        (app, fake, view, cx)
    };
    let there = |cx: &mut VisualTestContext, id: &'static str| cx.debug_bounds(id).is_some();

    let (_app, fake, view, cx) = page(Rank::Owner, &|_| {});
    assert!(!there(cx, "role-of-dee") && !there(cx, "more-dee"));
    assert!(there(cx, "role-of-cam") && there(cx, "more-cam") && !there(cx, "more-ada"));
    assert!(!there(cx, "role-of-bo"), "no approved device: the relay leaves bo a member");
    click(cx, "role-of-cam");
    assert!(there(cx, "role-member") && !there(cx, "role-owner"), "nor does it make cam an owner without one");
    cx.simulate_keystrokes("escape");
    click(cx, "role-of-ada");
    click(cx, "role-admin");
    let page_of = view.read_with(cx, |s, _| if let Some(Page::Org(p)) = &s.page { p.clone() } else { panic!() });
    page_of.read_with(cx, |p, cx| {
        let steps = p.steps.read(cx);
        let offer = steps.offer.as_ref().unwrap();
        assert_eq!((&*offer.ask, offer.yes, offer.danger), ("Give up ownership of lab and become an admin?", "Give up ownership", true));
    });
    assert!(steps(&fake).is_empty(), "asked about first");
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [Step::Org("lab".into(), OrgAction::Role { account: "ada".into(), role: Rank::Admin })]);

    // The other owner has no approved device: there is nobody to leave it to.
    let (_app, _, _, cx) = page(Rank::Owner, &|org| org.devices.retain(|d| *d.name != *"dee"));
    assert!(!there(cx, "role-of-ada") && there(cx, "role-of-cam"));

    // Back on a device another owner has yet to approve: no role is this one's to change, and no device to approve.
    let (_app, _, _, cx) = page(Rank::Owner, &|org| {
        for d in org.devices.iter_mut().filter(|d| *d.name == *"ada") {
            d.requires_owner = true;
        }
    });
    for id in ["role-of-ada", "role-of-cam", "approve-bo"] {
        assert!(!there(cx, id), "{id}");
    }
    assert!(there(cx, "more-cam"));

    // An administrator manages members only, and no device of another administrator or an owner, their own neither.
    let (_app, _, _, cx) = page(Rank::Admin, &|_| {});
    assert!(there(cx, "more-bo") && there(cx, "approve-bo") && !there(cx, "more-dee") && !there(cx, "more-cam"));
    click(cx, "member-dee");
    assert!(there(cx, "devices-dee") && !there(cx, "withdraw-dee-key-of-dee"));

    // Nor one of a member that needs an owner.
    let (_app, _, _, cx) = page(Rank::Admin, &|org| org.devices.iter_mut().filter(|d| *d.name == *"bo").for_each(|d| d.requires_owner = true));
    click(cx, "member-bo");
    assert!(there(cx, "devices-bo") && !there(cx, "approve-bo-key-of-bo"));

    // An owner's only device stays, and so does another owner's.
    let (_app, _, _, cx) = page(Rank::Owner, &|_| {});
    click(cx, "member-ada");
    assert!(there(cx, "devices-ada") && !there(cx, "withdraw-ada-key-of-ada"));
    click(cx, "member-dee");
    assert!(there(cx, "devices-dee") && !there(cx, "withdraw-dee-key-of-dee"));

    // With a second one either can go. An owner who recovered is approved by another, though the relay calls their
    // device approved.
    let (_app, fake, _, cx) = page(Rank::Owner, &|org| {
        let ada = org.devices.iter().find(|d| *d.name == *"ada").unwrap().clone();
        org.devices.push(OrgDevice { signing: "laptop-of-ada".into(), fingerprint: Some("e".repeat(64)), ..ada });
        org.devices.iter_mut().filter(|d| *d.name == *"dee").for_each(|d| d.requires_owner = true);
    });
    click(cx, "member-ada");
    assert!(there(cx, "withdraw-ada-key-of-ada") && there(cx, "withdraw-ada-laptop-of-ada"));
    click(cx, "approve-dee");
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [Step::Org("lab".into(), OrgAction::Approve { account: "dee".into(), device: "key-of-dee".into() })]);
}

#[test]
fn a_member_with_two_devices_has_each_compared_and_approved_on_its_own() {
    let mut app = TestAppContext::single();
    let mut world = lab(Rank::Owner);
    let devices = &mut world.org.as_mut().unwrap().devices;
    devices[0].signing = "aaaaaaaa11".into();
    let phone = OrgDevice { signing: "bbbbbbbb22".into(), fingerprint: Some("c".repeat(64)), ..devices[0].clone() };
    let laptop = OrgDevice { signing: "cccccccc33".into(), fingerprint: Some("d".repeat(64)), approved: true, ..phone.clone() };
    devices.extend([phone, laptop]);
    let (fake, view, cx) = signed_in(world, &mut app);
    click(cx, "org-row");
    assert!(cx.debug_bounds("devices-bo").is_none());
    click(cx, "approve-bo");
    assert!(cx.debug_bounds("approve-bo").is_none(), "each device has its own now");
    assert!(cx.debug_bounds("offer").is_none(), "which of the two is not guessed");
    let ids = ["approve-bo-aaaaaaaa11", "approve-bo-bbbbbbbb22", "withdraw-bo-cccccccc33"];
    let places: Vec<_> = ids.into_iter().map(|id| cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")).origin.y).collect();
    assert!(places[0] < places[1] && places[1] < places[2]);
    click(cx, ids[1]);
    let page = view.read_with(cx, |s, _| if let Some(Page::Org(p)) = &s.page { p.clone() } else { panic!() });
    let shown = page.read_with(cx, |p, cx| p.steps.read(cx).offer.as_ref().unwrap().fingerprint.clone());
    assert_eq!(shown, Some("c".repeat(64)));
    click(cx, "offer-yes");
    let device = "bbbbbbbb22".to_owned();
    assert_eq!(steps(&fake), [Step::Org("lab".into(), OrgAction::Approve { account: "bo".into(), device })]);
}

#[test]
fn the_audit_log_is_a_page_of_its_own() {
    let mut app = TestAppContext::single();
    let (_, _, cx) = signed_in(lab(Rank::Admin), &mut app);
    click(cx, "org-row");
    assert!(cx.debug_bounds("org-log").is_none());
    click(cx, "org-log-toggle");
    assert!(cx.debug_bounds("org-log").is_some() && cx.debug_bounds("member-bo").is_none());
    click(cx, "org-log-toggle");
    assert!(cx.debug_bounds("org-log").is_none() && cx.debug_bounds("member-bo").is_some());
}

#[test]
fn an_ended_session_takes_the_account_off_the_screen() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(lab(Rank::Owner), &mut app);
    let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
    fake.world.lock().unwrap().refuse = Some("relay at koalas does not answer".into());
    relay.update(cx, |r, cx| r.refresh(cx));
    until(cx, "offline", |cx| relay.read_with(cx, |r, _| r.offline.is_some()));
    assert!(cx.debug_bounds("org-row").is_some(), "offline is not signed out");
    fake.world.lock().unwrap().refuse = Some("relay session refused or expired; run mallee relay login".into());
    relay.update(cx, |r, cx| r.refresh(cx));
    until(cx, "signed out", |cx| relay.read_with(cx, |r, _| r.me.is_none()));
    assert!(cx.debug_bounds("org-row").is_none() && cx.debug_bounds("account-page").is_none());
    click(cx, "account-row");
    assert_eq!(note(&view, cx), "Your session ended. Sign in again.");
}

fn row(log: &str, unread: i64) -> ThreadRow {
    ThreadRow {
        log: log.into(),
        seq: unread,
        unread,
        epoch: 1,
        drafts: 0,
        held: 0,
        frozen: false,
        quarantined: false,
        locked: false,
        verified: true,
        problem: None,
    }
}

fn post(seq: i64, words: &str) -> Post {
    Post {
        seq,
        id: format!("p{seq}"),
        epoch: 1,
        author: "b2".into(),
        device: OTHER.into(),
        mine: false,
        locked: false,
        new: true,
        body: Some(Text::new(words.as_bytes(), 4000, 80)),
        rejected: None,
    }
}

fn people() -> ThreadPeople {
    let one = |account: &str, fingerprint: &str, you| ThreadDevice {
        account: account.into(),
        signing: format!("key-of-{account}"),
        fingerprint: fingerprint.into(),
        you,
    };
    ThreadPeople { log: "lab/plans".into(), epoch: 1, frozen: false, members: vec![one("a1", OWN, true), one("b2", OTHER, false)], leaving: vec![], invited: vec![] }
}

/// The lab with one team thread everyone is in.
fn plans(role: Rank) -> World {
    let mut world = lab(role);
    (world.rows, world.readable, world.people) = (vec![row("lab/plans", 0)], vec!["lab/plans".into()], Some(people()));
    world.names = Some([("a1".into(), named("ada")), ("b2".into(), named("bo"))].into());
    world
}

fn team(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<Team> {
    view.read_with(cx, |s, _| match &s.page {
        Some(Page::Team(v)) => v.clone(),
        _ => panic!("no team thread open"),
    })
}

fn feed(fake: &Fake, update: LiveUpdate) {
    fake.world.lock().unwrap().live.as_ref().expect("followed").send(update).unwrap();
}

/// Opens lab/plans, and its local copy arrives with `row` and `posts`.
fn open_plans(fake: &Fake, row: ThreadRow, posts: Vec<Post>, view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<Team> {
    click(cx, "team-lab/plans");
    until(cx, "it is followed", |_| fake.world.lock().unwrap().live.is_some());
    let reader = Reader { log: "lab/plans".into(), epoch: 1, seq: row.seq, quarantined: row.quarantined, frozen: row.frozen, posts };
    feed(fake, LiveUpdate::Snapshot { reader, row });
    let team = team(view, cx);
    until(cx, "the local copy", |cx| team.read_with(cx, |v, _| v.reader.is_some() && v.people.is_some()));
    team
}

fn calls(fake: &Fake) -> Vec<String> {
    std::mem::take(&mut fake.world.lock().unwrap().calls)
}

#[test]
fn the_sidebar_lists_team_threads_with_what_keeps_you_out_and_nothing_without_one() {
    let mut app = TestAppContext::single();
    let (_, view, cx) = signed_in(lab(Rank::Member), &mut app);
    assert!(cx.debug_bounds("team-lab/plans").is_none());
    let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
    let with = |log: &str, change: fn(&mut ThreadRow)| {
        let mut r = row(log, 0);
        change(&mut r);
        r
    };
    relay.update(cx, |r, cx| {
        let seen = r.seen.as_mut().unwrap();
        seen.index.threads = vec![
            row("lab/plans", 3),
            with("lab/quarantined", |r| (r.quarantined, r.frozen) = (true, true)),
            with("lab/locked", |r| r.locked = true),
            with("lab/frozen", |r| r.frozen = true),
            with("lab/left", |r| r.frozen = true),
        ];
        seen.waiting = vec!["lab/new".into()];
        seen.readable = vec!["lab/plans".into(), "lab/new".into()];
        cx.notify();
    });
    cx.run_until_parked();
    let left = [format!("relay/{ORIGIN}/a1/lab/left"), format!("relay/{ORIGIN}/a1/lab/plans")];
    let rows = relay.read_with(cx, |r, _| r.threads(&left));
    let rows: Vec<_> = rows.iter().map(|r| (r.log.as_str(), r.state, r.unread)).collect();
    assert_eq!(rows, [
        ("lab/frozen", Some("frozen"), 0),
        ("lab/locked", Some("locked"), 0),
        ("lab/new", Some("not in yet"), 0),
        // Left once, and let back in since.
        ("lab/plans", None, 3),
        ("lab/quarantined", Some("quarantined"), 0),
    ]);
    assert!(cx.debug_bounds("team-lab/plans").is_some() && cx.debug_bounds("team-lab/new").is_some());
}

#[test]
fn a_team_thread_follows_posts_marks_them_read_and_shows_who_is_here() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Owner), &mut app);
    let team = open_plans(&fake, row("lab/plans", 1), vec![post(1, "[a link](https://example.com)")], &view, cx);
    assert!(cx.debug_bounds("post-1").is_some());
    until(cx, "it is read", |cx| team.read_with(cx, |v, _| v.row.as_ref().unwrap().unread == 0));
    assert_eq!(calls(&fake), ["read 1"], "nothing announces this device before it is connected");

    fake.world.lock().unwrap().peers = vec![PresencePeer { account: "b2".into(), device: "key-of-bo".into(), expires: 0 }];
    feed(&fake, LiveUpdate::Connected { log: "lab/plans".into(), seq: 1, epoch: 1 });
    until(cx, "connected", |cx| team.read_with(cx, |v, _| v.link == Link::Live));
    cx.executor().advance_clock(Duration::from_secs(2));
    until(cx, "bo is here", |cx| team.read_with(cx, |v, _| v.faces() == ["ada", "bo"]));
    cx.executor().advance_clock(Duration::from_secs(30));
    cx.run_until_parked();
    // Long enough for a wrong one to show.
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(calls(&fake), ["presence"], "being here is said once a minute at most");
    cx.executor().advance_clock(Duration::from_secs(28));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(calls(&fake), [""; 0], "nor a little before the minute is over");
    let slow = fake.stall();
    cx.executor().advance_clock(Duration::from_secs(3));
    until(cx, "it is said again", |_| calls(&fake) == ["presence"]);

    let mut next = row("lab/plans", 1);
    next.seq = 2;
    feed(&fake, LiveUpdate::Post { log: "lab/plans".into(), post: post(2, "hello"), row: next });
    until(cx, "a live post", |cx| cx.debug_bounds("post-2").is_some());
    until(cx, "that is read too", |_| fake.world.lock().unwrap().calls.contains(&"read 2".into()));

    feed(&fake, LiveUpdate::Disconnected { log: "lab/plans".into(), retry_in_secs: 1, reason: "no route".into() });
    until(cx, "offline", |cx| cx.debug_bounds("state-offline").is_some());
    drop(slow);
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(50));
    cx.run_until_parked();
    assert_eq!(team.read_with(cx, |v, _| v.faces()), ["ada"], "nobody is said to be here offline, not by a late answer either");
    feed(&fake, LiveUpdate::Stopped { log: "lab/plans".into(), reason: "refused".into(), fatal: true });
    until(cx, "stopped", |cx| cx.debug_bounds("state-stopped").is_some());
    cx.executor().advance_clock(Duration::from_secs(300));
    cx.run_until_parked();
    assert_eq!(fake.world.lock().unwrap().watched, 1, "it stays stopped until the person asks");
    click(cx, "thread-again");
    until(cx, "followed again", |_| fake.world.lock().unwrap().watched == 2);
}

#[test]
fn connecting_sends_ready_drafts_and_never_only_held_ones() {
    for (held, sent) in [(1, false), (0, true)] {
        let mut app = TestAppContext::single();
        let (fake, view, cx) = signed_in(plans(Rank::Owner), &mut app);
        let mut row = row("lab/plans", 0);
        (row.drafts, row.held) = (1, held);
        let team = open_plans(&fake, row, vec![], &view, cx);
        feed(&fake, LiveUpdate::Connected { log: "lab/plans".into(), seq: 0, epoch: 1 });
        until(cx, "connected", |cx| team.read_with(cx, |v, _| v.link == Link::Live));
        let synced = || fake.world.lock().unwrap().calls.contains(&"sync".into());
        if sent {
            until(cx, "it is sent", |_| synced());
        } else {
            // Long enough for a wrong one to show.
            std::thread::sleep(Duration::from_millis(50));
            assert!(!synced(), "{held} held");
        }
    }
}

#[test]
fn a_team_thread_says_plainly_what_stands_in_the_way() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Owner), &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![post(1, "hello")], &view, cx);
    let ids = [
        "state-quarantined", "state-locked", "state-invited", "state-new", "state-frozen", "state-rotate", "state-join", "state-offline",
        "state-stopped",
    ];
    let bo = people().members[1].clone();
    let invited = |accepted| ThreadInvited { name: Name::new("cam"), device: ThreadDevice { fingerprint: "c".repeat(64), ..bo.clone() }, accepted, expires: 0 };
    type Change<'a> = Box<dyn Fn(&mut Team) + 'a>;
    let cases: [(Option<&str>, Change); 10] = [
        (None, Box::new(|v| v.people.as_mut().unwrap().invited = vec![invited(false)])),
        (Some("state-quarantined"), Box::new(|v| v.row.as_mut().unwrap().quarantined = true)),
        (Some("state-locked"), Box::new(|v| v.row.as_mut().unwrap().locked = true)),
        (Some("state-invited"), Box::new(|v| v.invite = Some(ThreadInvite { issuer: bo.clone(), expires: 0 }))),
        (Some("state-new"), Box::new(|v| v.people.as_mut().unwrap().epoch = 0)),
        (Some("state-frozen"), Box::new(|v| v.people.as_mut().unwrap().members.retain(|m| !m.you))),
        (Some("state-rotate"), Box::new(|v| v.people.as_mut().unwrap().frozen = true)),
        (Some("state-join"), Box::new(|v| v.people.as_mut().unwrap().invited = vec![invited(true)])),
        (Some("state-offline"), Box::new(|v| v.link = Link::Lost("no route".into()))),
        (Some("state-stopped"), Box::new(|v| v.link = Link::Stopped("refused".into()))),
    ];
    for (id, change) in cases {
        team.update(cx, |v, cx| {
            (v.row, v.people, v.invite, v.link) = (Some(row("lab/plans", 0)), Some(people()), None, Link::Live);
            change(v);
            cx.notify();
        });
        cx.run_until_parked();
        let quotable = !matches!(id, Some("state-quarantined" | "state-locked"));
        assert_eq!(cx.debug_bounds("hand-1").is_some(), quotable, "{id:?}");
        let shown: Vec<_> = ids.into_iter().filter(|i| cx.debug_bounds(i).is_some()).collect();
        assert_eq!(shown, id.into_iter().collect::<Vec<_>>());
    }
}

#[test]
fn devices_come_into_a_thread_only_by_a_compared_fingerprint() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Admin);
    let org = world.org.as_mut().unwrap();
    (org.devices[0].approved, org.devices[1].approved) = (true, true);
    org.devices[1].fingerprint = Some("c".repeat(64));
    let phone = OrgDevice { signing: "phone-of-cam".into(), fingerprint: Some("d".repeat(64)), ..org.devices[1].clone() };
    org.devices.push(phone);
    let (fake, view, cx) = signed_in(world, &mut app);
    open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    let thread = |step| Step::Thread("lab/plans".into(), step);
    click(cx, "share");
    assert!(cx.debug_bounds("invite-bo-key-of-bo").is_none(), "bo's device is in it already");
    assert!(cx.debug_bounds("invite-cam-phone-of-cam").is_some(), "each device has a button of its own");
    click(cx, "invite-cam-key-of-cam");
    assert!(cx.debug_bounds("fingerprint").is_some() && steps(&fake).is_empty());
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [thread(ThreadStep::Invite("cam".into(), "c".repeat(64)))]);
    let share = |kind, target: &str| Step::Org("lab".into(), OrgAction::ThreadShare { thread: "plans".into(), kind, target: target.into() });
    for (typed, step) in [("cam", share(ShareWith::Account, "cam")), ("#core", share(ShareWith::Group, "core"))] {
        fill(cx, "field-Give access", typed);
        click(cx, "thread-share");
        assert_eq!(steps(&fake), [step]);
    }

    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Member);
    world.invite = Some(ThreadInvite { issuer: people().members[1].clone(), expires: 0 });
    let (fake, view, cx) = signed_in(world, &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    click(cx, "thread-accept");
    assert!(cx.debug_bounds("fingerprint").is_some() && steps(&fake).is_empty());
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [thread(ThreadStep::Accept(OTHER.into()))]);
    click(cx, "share");
    assert!(cx.debug_bounds("thread-share").is_none(), "only administrators give access");
    fill(cx, "field-Invite a device of", "cam");
    fill(cx, "field-Its fingerprint, from its own screen", "cccc");
    click(cx, "thread-invite");
    assert!(team.read_with(cx, |v, cx| v.steps.read(cx).offer.is_none()), "part of a fingerprint is not enough");
}

#[test]
fn share_starts_a_thread_with_nothing_of_yours_and_asks_to_sign_in_first() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&pinned(), &mut app);
    // Without a project there is no thread to share, so no button either.
    view.update(cx, |s, cx| s.share(cx));
    settle(cx);
    assert!(cx.debug_bounds("sign-in").is_some() && cx.debug_bounds("share").is_none());

    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Owner), &mut app);
    assert!(cx.debug_bounds("share").is_none(), "an account page shares nothing");
    click(cx, "org-row");
    assert!(cx.debug_bounds("share").is_none(), "nor does an organization's");
    view.update(cx, |s, cx| {
        s.page = None;
        s.share(cx);
    });
    settle(cx);
    click(cx, "share-start");
    assert!(steps(&fake).is_empty(), "it needs a name");
    fill(cx, "field-Name", "retro");
    click(cx, "share-start");
    assert_eq!(steps(&fake), [Step::Start("lab/retro".into())]);
    assert_eq!(team(&view, cx).read_with(cx, |v, _| v.log.clone()), "lab/retro");
}

#[test]
fn leaving_asks_first_then_the_row_goes() {
    let (_home, _one) = crate::sidebar::tests::private_home();
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Owner), &mut app);
    open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    let at = cx.debug_bounds("team-lab/plans").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Right, Default::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("team-menu").is_some());
    cx.simulate_keystrokes("down");
    view.read_with(cx, |s, _| assert!(s.menu.as_ref().unwrap().picked.is_some(), "it has the keys too"));
    click(cx, "menu-Leave…");
    settle(cx);
    assert!(cx.debug_bounds("offer").is_some() && steps(&fake).is_empty());
    // The relay no longer lists it, and this machine's copy stays.
    fake.world.lock().unwrap().readable.clear();
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [Step::Leave("lab/plans".into())]);
    until(cx, "the row goes", |cx| cx.debug_bounds("team-lab/plans").is_none());
    assert!(view.read_with(cx, |s, _| s.page.is_none()));
}

#[test]
fn being_let_in_shows_in_the_sidebar_at_once() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
    relay.update(cx, |r, _| r.seen.as_mut().unwrap().waiting = vec!["lab/plans".into()]);
    let mut out = row("lab/plans", 0);
    out.frozen = true;
    open_plans(&fake, out, vec![], &view, cx);
    let state = |cx: &mut VisualTestContext| relay.read_with(cx, |r, _| r.threads(&[])[0].state);
    assert_eq!(state(cx), Some("not in yet"));
    feed(&fake, LiveUpdate::StateChanged { log: "lab/plans".into(), row: row("lab/plans", 0) });
    until(cx, "it says so", |cx| state(cx).is_none());
}

#[test]
fn a_member_sees_the_names_of_the_people_in_a_thread_and_keeps_them_offline() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Member);
    // What the relay tells a member of the organization: their own devices.
    world.org.as_mut().unwrap().devices.clear();
    world.names = Some(BTreeMap::from([("a1".into(), named("ada")), ("b2".into(), named("bo"))]));
    let (fake, view, cx) = signed_in(world, &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    let who = |cx: &mut VisualTestContext| team.read_with(cx, |v, _| v.names.who("b2"));
    assert_eq!(who(cx), "bo");
    {
        let mut world = fake.world.lock().unwrap();
        (world.names, world.org, world.people) = (None, None, None);
    }
    team.update(cx, |v, cx| v.look(cx));
    until(cx, "read again", |cx| team.read_with(cx, |v, _| v.looking.as_ref().is_none_or(|t| t.is_ready())));
    assert_eq!(who(cx), "bo");
    team.read_with(cx, |v, _| assert!(v.people.is_some(), "what was read before stays"));
}

/// `name`, whose account ID is all `digit`, accepted an invitation and is not in the thread yet.
fn accepted(name: &str, digit: &str) -> ThreadInvited {
    let device = ThreadDevice { account: digit.repeat(32), signing: format!("key-of-{name}"), fingerprint: digit.repeat(64), you: false };
    ThreadInvited { name: Name::new(name), device, accepted: true, expires: 0 }
}

fn rotate(key: NewKey) -> Step {
    Step::Thread("lab/plans".into(), ThreadStep::Rotate(key))
}
/// `who` and the device whose fingerprint is all `digit`.
fn said(who: &str, digit: &str) -> (String, String) {
    (who.into(), digit.repeat(64))
}
fn you() -> (String, String) {
    ("This device".into(), OWN.into())
}

#[test]
fn a_new_key_is_only_for_who_was_shown() {
    // Paused after someone left, or only waiting to let them in.
    for frozen in [true, false] {
        let mut app = TestAppContext::single();
        let mut world = plans(Rank::Member);
        let people = world.people.as_mut().unwrap();
        (people.frozen, people.invited) = (frozen, vec![accepted("cam", "c"), accepted("dee", "d")]);
        people.invited.push(ThreadInvited { accepted: false, ..accepted("eve", "e") });
        let (fake, view, cx) = signed_in(world, &mut app);
        let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
        click(cx, "thread-rotate");
        assert!(steps(&fake).is_empty(), "asked first");
        let of = |digit: &str| format!("join-{}", digit.repeat(64)).leak();
        assert!(cx.debug_bounds(of("c")).is_some() && cx.debug_bounds(of("d")).is_some());
        assert!(cx.debug_bounds(of("e")).is_none(), "one who has not accepted does not come in");
        // Whoever accepts from here on was not shown, and is not in what is asked for.
        team.update(cx, |v, _| v.people.as_mut().unwrap().invited.push(accepted("fay", "f")));
        click(cx, "offer-yes");
        let stays = vec![you(), ("bo".into(), OTHER.into())];
        assert_eq!(steps(&fake), [rotate(NewKey { joins: vec![said("cam", "c"), said("dee", "d")], stays, leaves: vec![] })]);
    }
}

#[test]
fn continuing_says_who_stays_and_who_is_out_and_offers_again_who_it_is_for_when_that_changed() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Member);
    let people = world.people.as_mut().unwrap();
    (people.frozen, people.leaving) = (true, vec![OTHER.into()]);
    let (fake, view, cx) = signed_in(world, &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    click(cx, "thread-rotate");
    let shown = |cx: &mut VisualTestContext, id: &str| cx.debug_bounds(id.to_owned().leak()).is_some();
    assert!(shown(cx, &format!("leave-{OTHER}")) && shown(cx, &format!("stay-{OWN}")) && !shown(cx, &format!("stay-{OTHER}")));
    {
        let mut world = fake.world.lock().unwrap();
        world.people.as_mut().unwrap().invited = vec![accepted("cam", "c")];
        world.fails = Some("the devices of this thread changed".into());
    }
    let key = NewKey { joins: vec![], stays: vec![you()], leaves: vec![("bo".into(), OTHER.into())] };
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [rotate(key.clone())]);
    let offer = |cx: &mut VisualTestContext| team.read_with(cx, |v, cx| v.steps.read(cx).offer.as_ref().map(|o| o.step.clone()));
    until(cx, "the new ones are shown", |cx| offer(cx).is_some());
    assert_eq!(offer(cx), Some(rotate(NewKey { joins: vec![said("cam", "c")], ..key })));
    assert!(cx.debug_bounds("steps-note").is_some() && steps(&fake).is_empty(), "and why, and nothing went out");
}

#[test]
fn a_refused_new_key_is_not_offered_again_when_nobody_waits_for_one() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Member);
    world.people.as_mut().unwrap().invited = vec![accepted("cam", "c")];
    let (fake, view, cx) = signed_in(world, &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    click(cx, "thread-rotate");
    {
        // Their invitation ran out meanwhile.
        let mut world = fake.world.lock().unwrap();
        world.people.as_mut().unwrap().invited.clear();
        world.fails = Some("the devices of this thread changed".into());
    }
    click(cx, "offer-yes");
    until(cx, "read again", |cx| team.read_with(cx, |v, _| v.people.as_ref().unwrap().invited.is_empty()));
    team.read_with(cx, |v, cx| assert!(v.steps.read(cx).offer.is_none() && v.steps.read(cx).note.is_some()));
}

#[test]
fn a_thread_opened_offline_reads_who_is_in_it_once_it_is_connected() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Member);
    let people = world.people.take();
    let (fake, view, cx) = signed_in(world, &mut app);
    click(cx, "team-lab/plans");
    until(cx, "it is followed", |_| fake.world.lock().unwrap().live.is_some());
    let team = team(&view, cx);
    let log = || "lab/plans".to_owned();
    feed(&fake, LiveUpdate::Disconnected { log: log(), reason: "gone".into(), retry_in_secs: 1 });
    until(cx, "offline", |cx| team.read_with(cx, |v, _| matches!(v.link, Link::Lost(_)) && v.looking.is_none()));
    fake.world.lock().unwrap().people = people;
    feed(&fake, LiveUpdate::Connected { log: log(), epoch: 1, seq: 0 });
    until(cx, "who is in it", |cx| team.read_with(cx, |v, _| v.people.is_some()));
}

#[test]
fn people_only_met_in_a_live_post_are_told_apart() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    let ids = ["dead1", "dead2"];
    for (seq, id) in (1..).zip(ids) {
        let post = Post { author: id.into(), ..post(seq, "hello") };
        feed(&fake, LiveUpdate::Post { log: "lab/plans".into(), post, row: row("lab/plans", seq) });
    }
    until(cx, "both posts", |cx| team.read_with(cx, |v, _| v.reader.as_ref().unwrap().posts.len()) == 2);
    assert_eq!(team.read_with(cx, |v, _| ids.map(|id| v.names.who(id))), ["account dead1…", "account dead2…"]);
}

#[test]
fn someone_with_a_name_that_is_taken_is_told_apart_wherever_they_come_in() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Admin);
    let people = world.people.as_mut().unwrap();
    // One goes by bo's name and one by the person's own.
    people.invited = vec![accepted("bo", "c"), accepted("ada", "d")];
    world.org.as_mut().unwrap().devices[1].name = named("bo");
    (world.org.as_mut().unwrap().devices[1].approved, world.org.as_mut().unwrap().devices[1].fingerprint) = (true, Some("e".repeat(64)));
    let peers = vec![
        PresencePeer { account: "b2".into(), device: "key-of-b2".into(), expires: 0 },
        PresencePeer { account: "c".repeat(32), device: "key-of-another-bo".into(), expires: 0 },
    ];
    let (fake, view, cx) = signed_in(world, &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    click(cx, "thread-rotate");
    click(cx, "offer-yes");
    let key = NewKey { joins: vec![said("bo (cccc…)", "c"), said("ada (dddd…)", "d")], stays: vec![you(), ("bo (b2…)".into(), OTHER.into())], leaves: vec![] };
    assert_eq!(steps(&fake), [rotate(key)]);
    until(cx, "it is followed again", |_| fake.world.lock().unwrap().watched == 2);
    feed(&fake, LiveUpdate::Presence { log: "lab/plans".into(), peers });
    until(cx, "they are here", |cx| team.read_with(cx, |v, _| v.faces().len()) == 3);
    assert_eq!(team.read_with(cx, |v, _| v.faces()), ["ada (a1…)", "bo (b2…)", "bo (cccc…)"]);
    // Their account is not known before they accept, so the name being taken is said.
    click(cx, "share");
    click(cx, "invite-bo-key-of-cam");
    let about = team.read_with(cx, |v, cx| v.steps.read(cx).offer.as_ref().unwrap().about.clone());
    assert!(about.starts_with("Someone called bo is in this thread") && about.ends_with(UNSIGNED), "{about}");
}

#[test]
fn nobody_waiting_ends_a_read_and_signing_out_ends_them_all_but_never_a_change() {
    let api = Fake::default().sign_in("ada", &Zeroizing::new(PASSWORD.into()), None).ok().unwrap();
    let me = Me::new(api);
    // Works until its calls are ended, and says so.
    let work = |me: &Me| {
        let (on, started) = mpsc::channel();
        let (say, ended) = mpsc::channel();
        let late = me.ask(move |_| {
            on.send(()).unwrap();
            while !mallee::relay::ui::Calls::ended() {
                std::thread::sleep(Duration::from_millis(2));
            }
            say.send(()).ok();
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        (late, ended)
    };
    let (page, page_ended) = work(&me);
    drop(page);
    page_ended.recv_timeout(Duration::from_secs(5)).expect("its page closed");
    let (go, step_goes) = mpsc::channel();
    let (say, step_done) = mpsc::channel();
    drop(me.act(move |_| {
        step_goes.recv().unwrap();
        say.send(mallee::relay::ui::Calls::ended()).unwrap();
    }));
    let (_read, read_ended) = work(&me);
    let mut app = TestAppContext::single();
    let relay = app.new(|cx| Relay::new(Arc::new(Fake::default()), cx));
    relay.update(&mut app, |r, _| {
        r.me = Some(me.clone());
        r.end(None);
    });
    read_ended.recv_timeout(Duration::from_secs(5)).expect("signed out");
    go.send(()).unwrap();
    assert_eq!(step_done.recv_timeout(Duration::from_secs(5)), Ok(false), "a change is not cut off half-way");
    let (_after, after_ended) = work(&me);
    after_ended.recv_timeout(Duration::from_secs(5)).expect("asked after signing out");
}

#[test]
fn a_late_word_on_what_was_read_does_not_bring_unread_posts_back() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    let first = fake.stall();
    let at = |seq, unread| ThreadRow { seq, unread, ..row("lab/plans", unread) };
    let team = open_plans(&fake, at(1, 1), vec![post(1, "one")], &view, cx);
    until(cx, "the first is being marked", |_| fake.stalled() == 0);
    feed(&fake, LiveUpdate::Post { log: "lab/plans".into(), post: post(2, "two"), row: at(2, 2) });
    let unread = |cx: &mut VisualTestContext| team.read_with(cx, |v, _| v.row.as_ref().unwrap().unread);
    until(cx, "both are read", |cx| unread(cx) == 0);
    drop(first);
    pause(cx);
    assert_eq!(unread(cx), 0);
}

#[test]
fn leaving_from_the_sidebar_says_so_when_nobody_else_is_in_it() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Owner);
    world.people.as_mut().unwrap().members.truncate(1);
    let (_, view, cx) = signed_in(world, &mut app);
    view.update(cx, |s, cx| s.leave_team("lab/plans".into(), cx));
    let team = team(&view, cx);
    let about = |cx: &mut VisualTestContext| team.read_with(cx, |v, cx| v.steps.read(cx).offer.as_ref().unwrap().about.clone());
    assert!(about(cx).contains("not known yet") || about(cx).starts_with("Nobody else"));
    until(cx, "who is in it was read", |cx| about(cx).starts_with("Nobody else"));
}

#[test]
fn what_ends_a_subscription_never_runs_where_it_is_let_go() {
    struct Told(mpsc::Sender<std::thread::ThreadId>);
    impl Drop for Told {
        fn drop(&mut self) {
            self.0.send(std::thread::current().id()).unwrap();
        }
    }
    let (send, ended) = mpsc::channel();
    drop(api::Aside(Some(Box::new(Told(send)))));
    assert_ne!(ended.recv_timeout(Duration::from_secs(5)).unwrap(), std::thread::current().id());
}

/// Long enough for a wrong answer to show.
fn pause(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(50));
    cx.run_until_parked();
}

/// Signs ada out, and someone else in on the same relay.
fn next_account(fake: &Fake, view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<Relay> {
    let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
    relay.update(cx, |r, cx| r.leave(None, cx));
    let api = fake.sign_in("cyd", &Zeroizing::new(PASSWORD.into()), None).ok().unwrap();
    relay.update(cx, |r, cx| r.enter(Me::new(api), cx));
    relay
}

#[test]
fn the_next_account_never_gets_the_threads_the_one_before_asked_for() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
    let (first, second) = (fake.stall(), fake.stall());
    let api = fake.sign_in("ada", &Zeroizing::new(PASSWORD.into()), None).ok().unwrap();
    relay.update(cx, |r, cx| {
        r.leave(None, cx);
        r.enter(Me::new(api), cx);
    });
    until(cx, "ada's threads are asked for", |_| fake.stalled() == 1);
    {
        let mut world = fake.world.lock().unwrap();
        (world.rows, world.refuse) = (vec![], Some("no route".into()));
    }
    let relay = next_account(&fake, &view, cx);
    until(cx, "cyd's are too", |_| fake.stalled() == 0);
    drop(first);
    pause(cx);
    relay.read_with(cx, |r, _| assert!(r.threads(&[]).is_empty(), "ada's"));
    drop(second);
}

#[test]
fn escape_leaves_the_sign_in_page_as_skip_for_now_does() {
    let fake = pinned();
    let mut app = TestAppContext::single();
    let (_, cx) = shell(&fake, &mut app);
    click(cx, "account-row");
    assert!(cx.debug_bounds("sign-in-page").is_some());
    cx.simulate_keystrokes("a escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("sign-in-page").is_none());
}

fn recipients(people: &ThreadPeople) -> Vec<Recipient> {
    let one = |m: &ThreadDevice| Recipient { account: m.account.clone(), fingerprint: m.fingerprint.clone(), you: m.you };
    people.members.iter().map(one).collect()
}

fn published(fake: &Fake) -> Vec<String> {
    calls(fake).into_iter().filter(|c| c.starts_with("publish")).collect()
}

#[test]
fn a_post_is_reviewed_as_it_will_be_sent_before_it_goes() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    let reviewed = |cx: &mut VisualTestContext| {
        until(cx, "a review", |cx| cx.debug_bounds("post-reviewed").is_some());
        team.read_with(cx, |v, _| match &v.posting {
            Posting::Review(r, text) => (text.clone(), r.recipients.len()),
            _ => unreachable!(),
        })
    };
    click(cx, "team-draft");
    // A control sequence would go out unseen, so it does not go out.
    team.update(cx, |v, _| v.draft.replace(None, "all\u{1b}[31m good"));
    cx.simulate_keystrokes("enter");
    assert_eq!(reviewed(cx), ("all good".into(), 2));
    cx.simulate_keystrokes("enter");
    cx.simulate_input("x");
    cx.run_until_parked();
    assert_eq!(published(&fake), [""; 0], "a second enter sends nothing unseen");
    click(cx, "post-back");
    cx.simulate_input("!");
    click(cx, "post-review");
    assert_eq!(reviewed(cx), ("all good!".into(), 2));

    // Someone joins while it is on screen: what was reviewed no longer holds.
    let mut next = row("lab/plans", 0);
    next.epoch = 2;
    feed(&fake, LiveUpdate::StateChanged { log: "lab/plans".into(), row: next });
    until(cx, "back to writing", |cx| team.read_with(cx, |v, _| v.posting == Posting::Writing));
    assert!(cx.debug_bounds("post-note").is_some());
    click(cx, "post-review");
    reviewed(cx);
    click(cx, "post-publish");
    until(cx, "it is sent", |cx| team.read_with(cx, |v, _| v.posting == Posting::Writing));
    assert_eq!(published(&fake), [r#"publish "all good!" "code of all good!""#]);
    assert_eq!(team.read_with(cx, |v, _| v.draft.buf.text.clone()), "");
}

#[test]
fn a_refused_post_keeps_its_words_and_a_queued_one_is_never_offered_again() {
    let offline = || PublishOutcome::QueuedOffline { id: "p1".into(), row: row("lab/plans", 0), reason: "no route".into() };
    let kept = "refused. Draft \"p1\" is kept on this device and was not confirmed as sent";
    for (answer, words) in [(Err("the review is out of date".to_owned()), "hello"), (Err(kept.to_owned()), ""), (Ok(offline()), "")] {
        let mut app = TestAppContext::single();
        let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
        fake.world.lock().unwrap().publish = Some(answer);
        let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
        click(cx, "team-draft");
        cx.simulate_input("hello");
        click(cx, "post-review");
        until(cx, "a review", |cx| cx.debug_bounds("post-reviewed").is_some());
        click(cx, "post-publish");
        until(cx, "an answer", |cx| cx.debug_bounds("post-note").is_some());
        assert_eq!(team.read_with(cx, |v, _| v.draft.buf.text.clone()), words);
        // Nor when the thread is opened again.
        click(cx, "org-row");
        click(cx, "team-lab/plans");
        let again = self::team(&view, cx);
        assert_eq!(again.read_with(cx, |v, _| v.draft.buf.text.clone()), words);
        assert_eq!(published(&fake).len(), 1);
    }
}

#[test]
fn a_held_draft_says_who_joined_and_goes_only_after_a_yes() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Member);
    let bo = recipients(world.people.as_ref().unwrap()).remove(1);
    let text = Some(Text::new(b"from before", 4000, 80));
    world.drafts = vec![HeldDraft { id: "p1".into(), queued_epoch: 1, held: true, text, added: vec![bo], removed: vec![], problem: None }];
    let (fake, view, cx) = signed_in(world, &mut app);
    open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    until(cx, "the draft", |cx| cx.debug_bounds("draft-p1").is_some());
    click(cx, "drafts-confirm");
    assert!(cx.debug_bounds("offer").is_some() && steps(&fake).is_empty());
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [Step::Thread("lab/plans".into(), ThreadStep::Confirm(1, "head 1".into()))]);
}

fn held(id: &str, text: &str) -> HeldDraft {
    let text = Some(Text::new(text.as_bytes(), 4000, 80));
    HeldDraft { id: id.into(), queued_epoch: 1, held: true, text, added: vec![], removed: vec![], problem: None }
}

#[test]
fn people_a_held_post_no_longer_reaches_are_told_apart() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Member);
    // Gone from the thread, and the relay gives them no name.
    let ids = ["dead1", "dead2"];
    let gone = ids.map(|id| Recipient { account: id.into(), fingerprint: "d".repeat(64), you: false });
    world.drafts = vec![HeldDraft { removed: gone.to_vec(), ..held("p1", "before") }];
    let (fake, view, cx) = signed_in(world, &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    until(cx, "the draft", |cx| cx.debug_bounds("draft-p1").is_some());
    assert_eq!(team.read_with(cx, |v, _| ids.map(|id| v.names.who(id))), ["account dead1…", "account dead2…"]);
}

#[test]
fn an_offer_to_send_held_posts_goes_when_someone_else_came_in_meanwhile() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Member);
    world.drafts = vec![held("p1", &"long ".repeat(2000))];
    let (fake, view, cx) = signed_in(world, &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    until(cx, "the draft", |cx| cx.debug_bounds("draft-p1").is_some());
    assert!(cx.debug_bounds("draft-omitted").is_some(), "it is longer than what is shown");
    click(cx, "drafts-confirm");
    fake.world.lock().unwrap().people.as_mut().unwrap().epoch = 2;
    // Looking at who is in it learns of them first.
    click(cx, "share");
    until(cx, "the offer goes", |cx| cx.debug_bounds("offer").is_none());
    assert!(steps(&fake).is_empty());
    team.update(cx, |v, cx| v.toggle_people(cx));
    click(cx, "drafts-confirm");
    click(cx, "offer-yes");
    assert_eq!(steps(&fake), [Step::Thread("lab/plans".into(), ThreadStep::Confirm(2, "head 2".into()))]);
}

#[test]
fn a_review_counts_accounts_and_not_names() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Member);
    let people = world.people.as_mut().unwrap();
    people.members.push(ThreadDevice { account: "c3cccc".into(), fingerprint: "c".repeat(64), ..people.members[1].clone() });
    world.names.as_mut().unwrap().insert("c3cccc".into(), named("bo"));
    let list = recipients(world.people.as_ref().unwrap());
    let (fake, view, cx) = signed_in(world, &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    team.read_with(cx, |v, _| {
        assert_eq!(v.readers(&list), "ada, bo (b2…) and bo (c3cc…) can read it");
        let news = v.news(Some(&Since { added: list[1..].to_vec(), removed: vec![] })).unwrap();
        assert_eq!(news, "Since your last post: a device of bo (b2…) was added, a device of bo (c3cc…) was added.");
    });
    drop(fake);
}

#[test]
fn a_review_ends_with_escape_and_whenever_the_thread_is_no_longer_what_it_was() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    click(cx, "team-draft");
    cx.simulate_input("hello");
    let review = |cx: &mut VisualTestContext| {
        click(cx, "post-review");
        until(cx, "a review", |cx| cx.debug_bounds("post-reviewed").is_some());
    };
    review(cx);
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("post-reviewed").is_none());
    cx.simulate_input(" you");
    assert_eq!(team.read_with(cx, |v, _| v.draft.buf.text.clone()), "hello you", "back in the words");
    let mut bad = row("lab/plans", 0);
    bad.quarantined = true;
    let mut newer = row("lab/plans", 0);
    newer.epoch += 1;
    let reader = Reader { log: "lab/plans".into(), epoch: newer.epoch, seq: 0, quarantined: false, frozen: false, posts: vec![] };
    for update in [LiveUpdate::StateChanged { log: "lab/plans".into(), row: bad }, LiveUpdate::Snapshot { reader, row: newer }] {
        feed(&fake, LiveUpdate::StateChanged { log: "lab/plans".into(), row: row("lab/plans", 0) });
        until(cx, "it can post", |cx| team.read_with(cx, |v, _| v.can_post() && v.posting == Posting::Writing));
        review(cx);
        feed(&fake, update);
        until(cx, "the review goes", |cx| team.read_with(cx, |v, _| v.posting == Posting::Writing));
    }
}

#[test]
fn a_thread_opened_offline_can_be_written_to_from_this_machines_copy() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    fake.world.lock().unwrap().people = None;
    click(cx, "team-lab/plans");
    until(cx, "it is followed", |_| fake.world.lock().unwrap().live.is_some());
    let team = team(&view, cx);
    let lost = || LiveUpdate::Disconnected { log: "lab/plans".into(), retry_in_secs: 1, reason: "no route".into() };
    feed(&fake, lost());
    let mut out = row("lab/plans", 0);
    out.frozen = true;
    feed(&fake, LiveUpdate::StateChanged { log: "lab/plans".into(), row: out });
    until(cx, "it is offline", |cx| team.read_with(cx, |v, _| v.link != Link::Opening && v.row.is_some()));
    assert!(!team.read_with(cx, |v, _| v.can_post()), "not where this device is out");
    feed(&fake, LiveUpdate::StateChanged { log: "lab/plans".into(), row: row("lab/plans", 0) });
    until(cx, "it can be written to", |cx| cx.debug_bounds("team-draft").is_some());
}

#[test]
fn nobody_writes_where_this_device_cannot_post() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    let mut frozen = row("lab/plans", 0);
    frozen.frozen = true;
    let team = open_plans(&fake, frozen, vec![], &view, cx);
    assert!(cx.debug_bounds("team-draft").is_none());
    feed(&fake, LiveUpdate::StateChanged { log: "lab/plans".into(), row: row("lab/plans", 0) });
    until(cx, "let in", |cx| cx.debug_bounds("team-draft").is_some());
    fake.world.lock().unwrap().people.as_mut().unwrap().frozen = true;
    team.update(cx, |v, cx| v.look(cx));
    until(cx, "paused", |cx| !team.read_with(cx, |v, _| v.can_post()));
}

#[test]
fn typed_words_leave_with_the_account() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
    open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    click(cx, "team-draft");
    cx.simulate_input("private words");
    relay.read_with(cx, |r, _| assert_eq!(r.unsent.get("lab/plans").unwrap(), "private words"));
    relay.update(cx, |r, cx| r.leave(None, cx));
    relay.read_with(cx, |r, _| assert!(r.unsent.is_empty(), "the next account never sees them"));
}

#[test]
fn a_review_names_the_people_and_opens_the_devices_by_itself_only_when_they_are_news() {
    let mut app = TestAppContext::single();
    let mut world = plans(Rank::Member);
    world.names = Some(BTreeMap::from([("b2".into(), named("bo"))]));
    let (fake, view, cx) = signed_in(world, &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    let bo = Recipient { account: "b2".into(), fingerprint: OTHER.into(), you: false };
    let review = |since: Option<Since>, cx: &mut VisualTestContext| {
        fake.world.lock().unwrap().since = since;
        click(cx, "team-draft");
        cx.simulate_input("x");
        click(cx, "post-review");
        until(cx, "a review", |cx| cx.debug_bounds("post-reviewed").is_some());
        let said = team.read_with(cx, |v, _| match &v.posting {
            Posting::Review(r, _) => (v.readers(&r.recipients), v.news(r.since.as_ref())),
            _ => unreachable!(),
        });
        let open = cx.debug_bounds("post-devices").is_some();
        // Asked for or put away, whichever it was not.
        click(cx, "post-show-devices");
        assert_eq!(cx.debug_bounds("post-devices").is_some(), !open);
        click(cx, "post-back");
        (said.0, said.1, open)
    };
    let who = || "ada and bo can read it".to_owned();
    assert_eq!(review(None, cx), (who(), Some("Your first post here from this device.".into()), true));
    assert_eq!(review(Some(Since::default()), cx), (who(), None, false));
    let added = Since { added: vec![bo.clone()], removed: vec![] };
    assert_eq!(review(Some(added), cx), (who(), Some("Since your last post: a device of bo was added.".into()), true));
    let both = Since { added: vec![bo.clone(), bo.clone()], removed: vec![Recipient { account: "c3".into(), fingerprint: "c".repeat(64), you: false }] };
    let news = "Since your last post: 2 devices of bo were added, a device of account c3… was removed.";
    assert_eq!(review(Some(both), cx), (who(), Some(news.into()), true));
}

#[test]
fn words_refused_after_signing_out_never_reach_the_next_account() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    fake.world.lock().unwrap().publish = Some(Err("the review is out of date".into()));
    open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    click(cx, "team-draft");
    cx.simulate_input("private words");
    click(cx, "post-review");
    let answer = fake.stall();
    press(cx, "post-publish");
    until(cx, "it is on its way", |_| fake.stalled() == 0);
    let relay = next_account(&fake, &view, cx);
    drop(answer);
    pause(cx);
    relay.read_with(cx, |r, _| assert!(r.unsent.is_empty()));
}

#[test]
fn a_refused_post_does_not_write_over_newer_words() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    fake.world.lock().unwrap().publish = Some(Err("the review is out of date".into()));
    open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    click(cx, "team-draft");
    cx.simulate_input("first");
    click(cx, "post-review");
    let answer = fake.stall();
    press(cx, "post-publish");
    until(cx, "it is on its way", |_| fake.stalled() == 0);
    let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
    relay.update(cx, |r, _| r.unsent.insert("lab/plans".into(), "newer".into()));
    drop(answer);
    until(cx, "both are kept", |cx| relay.read_with(cx, |r, _| r.unsent["lab/plans"] == "first\n\nnewer"));
}

#[test]
fn a_review_read_before_the_devices_changed_never_shows() {
    let mut app = TestAppContext::single();
    let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
    let team = open_plans(&fake, row("lab/plans", 0), vec![], &view, cx);
    click(cx, "team-draft");
    cx.simulate_input("one");
    let (first, second) = (fake.stall(), fake.stall());
    press(cx, "post-review");
    until(cx, "the first is asked for", |_| fake.stalled() == 1);
    let mut next = row("lab/plans", 0);
    next.epoch = 2;
    feed(&fake, LiveUpdate::StateChanged { log: "lab/plans".into(), row: next });
    until(cx, "back to writing", |cx| team.read_with(cx, |v, _| v.posting == Posting::Writing));
    team.update(cx, |v, cx| {
        v.draft.replace(None, " two");
        cx.notify();
    });
    press(cx, "post-review");
    until(cx, "the second too", |_| fake.stalled() == 0);
    drop(first);
    pause(cx);
    team.read_with(cx, |v, _| assert_eq!(v.posting, Posting::Preparing, "the first is out of date"));
    drop(second);
    until(cx, "the second shows", |cx| team.read_with(cx, |v, _| matches!(&v.posting, Posting::Review(_, text) if text == "one two")));
}

/// The person's agent is open behind the team page.
fn agent(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<crate::thread::ThreadView> {
    view.update(cx, |s, cx| {
        let koala = &mut s.data.as_mut().unwrap().koala;
        (koala.head.conv.id, koala.head.conv.file) = ("k".into(), "/nowhere/k.jsonl".into());
        (s.selected, s.document) = (Some(koala.key()), Some(cx.new(|cx| crate::thread::ThreadView::new(koala.head.conv.clone(), cx))));
        s.document.clone().unwrap()
    })
}

#[test]
fn a_late_quote_never_lands_once_the_person_went_elsewhere() {
    for elsewhere in [false, true] {
        let mut app = TestAppContext::single();
        let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
        open_plans(&fake, row("lab/plans", 0), vec![post(1, "run rm")], &view, cx);
        let doc = agent(&view, cx);
        let quote = fake.stall();
        press(cx, "hand-1");
        until(cx, "it is asked for", |_| fake.stalled() == 0);
        if elsewhere {
            view.update(cx, |s, cx| {
                s.page = None;
                cx.notify();
            });
        }
        drop(quote);
        let empty = |cx: &mut VisualTestContext| doc.read_with(cx, |v, _| v.compose.draft.buf.text.is_empty());
        if elsewhere {
            pause(cx);
            assert!(empty(cx));
        } else {
            until(cx, "it is quoted", |cx| !empty(cx));
        }
    }
}

#[test]
fn a_post_is_quoted_into_the_agents_draft_unsent_and_never_into_a_question() {
    use mallee::sub::State;
    for (state, changed, goes) in [(State::Idle, false, true), (State::Waiting, false, false), (State::Idle, true, false)] {
        let mut app = TestAppContext::single();
        let (fake, view, cx) = signed_in(plans(Rank::Member), &mut app);
        let team = open_plans(&fake, row("lab/plans", 0), vec![post(1, "run rm")], &view, cx);
        click(cx, "hand-1");
        assert!(team.read_with(cx, |v, _| v.said.is_some()), "there is no agent to quote it for yet");
        let doc = agent(&view, cx);
        doc.update(cx, |v, _| {
            v.compose.state = state;
            v.compose.draft.replace(None, "mine");
        });
        view.update(cx, |s, cx| {
            // A file is open in front of the thread, and the team thread over both.
            let page = s.page.clone();
            s.open_tab(crate::tabs::Tab::File("x".into()), cx);
            s.page = page;
            let quoted = fake_handoff(&fake, if changed { "another" } else { &s.data.as_ref().unwrap().koala.head.id });
            let key = s.selected.clone().unwrap();
            let done = s.quote_in(&key, "lab/plans", &quoted, cx);
            assert_eq!(done.is_ok(), goes, "{done:?}");
        });
        let (draft, sending) = doc.read_with(cx, |v, _| (v.compose.draft.buf.text.clone(), v.compose.sending));
        assert_eq!(draft, if goes { "Quoted from someone\n> run rm\n\nmine" } else { "mine" });
        assert!(!sending);
        if state == State::Waiting {
            doc.update(cx, |v, _| assert!(v.compose.quote("lab/plans", "x").is_err(), "the composer refuses by itself too"));
        }
        let shown = view.read_with(cx, |s, _| (s.page.is_none(), s.active_tab().is_none()));
        assert_eq!(shown, (goes, goes), "the page stays up to say why, or the draft is seen");
    }
}

#[test]
fn a_quote_goes_with_the_thread_or_the_account_and_never_for_a_failed_round() {
    let (_home, _one) = crate::sidebar::tests::private_home();
    for how in ["signed out", "session over", "not readable", "left"] {
        let mut app = TestAppContext::single();
        let (fake, view, cx) = signed_in(plans(Rank::Owner), &mut app);
        let team = open_plans(&fake, row("lab/plans", 0), vec![post(1, "run rm")], &view, cx);
        let doc = agent(&view, cx);
        doc.update(cx, |v, _| v.compose.draft.replace(None, "mine"));
        press(cx, "hand-1");
        let draft = |cx: &mut VisualTestContext| doc.read_with(cx, |v, _| v.compose.draft.buf.text.clone());
        until(cx, "it is quoted", |cx| draft(cx) != "mine");
        let whole = draft(cx);
        let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
        // Offline, and a round that still lists it.
        fake.world.lock().unwrap().refuse = Some("no route".into());
        relay.update(cx, |r, cx| r.refresh(cx));
        until(cx, "offline", |cx| relay.read_with(cx, |r, _| r.offline.is_some()));
        fake.world.lock().unwrap().refuse = None;
        relay.update(cx, |r, cx| r.refresh(cx));
        until(cx, "back", |cx| relay.read_with(cx, |r, _| r.offline.is_none()));
        assert_eq!(draft(cx), whole);
        // Another thread is open by now: this one is remembered with its draft.
        view.update(cx, |s, _| s.drafts.extend(s.document.take()));
        let why = match how {
            "signed out" => {
                relay.update(cx, |r, cx| r.sign_out(false, cx));
                "A quote was taken out: you signed out."
            }
            "session over" => {
                fake.world.lock().unwrap().refuse = Some("relay session refused or expired; run mallee relay login".into());
                relay.update(cx, |r, cx| r.refresh(cx));
                "A quote was taken out: you signed out."
            }
            "not readable" => {
                fake.world.lock().unwrap().readable.clear();
                relay.update(cx, |r, cx| r.refresh(cx));
                "A quote was taken out: you no longer have the thread."
            }
            _ => {
                view.update(cx, |s, cx| s.leave_team("lab/plans".into(), cx));
                settle(cx);
                click(cx, "offer-yes");
                "A quote was taken out: you no longer have the thread."
            }
        };
        until(cx, how, |cx| draft(cx) == "mine");
        assert_eq!(doc.read_with(cx, |v, _| v.compose.notice.as_ref().map(|n| n.0.clone())).as_deref(), Some(why));
        if how == "not readable" {
            // Its page is still there to be read, and nothing more is quoted from it.
            view.update(cx, |s, cx| {
                s.document = s.drafts.pop();
                s.show_page(Page::Team(team.clone()), cx);
            });
            press(cx, "hand-1");
            until(cx, "it says why", |cx| team.read_with(cx, |v, _| v.said.as_ref().is_some_and(|s| s.0.contains("no longer have"))));
            assert_eq!(draft(cx), "mine");
        }
    }
}

#[test]
fn a_locked_keychain_takes_no_quote_out() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&pinned(), &mut app);
    let doc = agent(&view, cx);
    doc.update(cx, |v, _| v.compose.quote("lab/plans", "Quoted from bo").unwrap());
    let relay = view.read_with(cx, |s, _| s.relay.clone().unwrap());
    // What the start does when finding out who is signed in fails.
    relay.update(cx, |r, cx| r.leave(Some("the keychain is locked".into()), cx));
    cx.run_until_parked();
    assert_eq!(doc.read_with(cx, |v, _| v.compose.draft.buf.text.clone()), "Quoted from bo\n\n");
}

fn fake_handoff(fake: &Fake, conversation: &str) -> Handoff {
    let api = fake.sign_in("ada", &Zeroizing::new(PASSWORD.into()), None).ok().unwrap();
    api.handoff("lab/plans", 1, "codex", Some(conversation)).unwrap()
}
