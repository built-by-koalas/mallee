use super::{
    api::{Ask, Secret},
    *,
};
use gpui::{TestAppContext, VisualTestContext, size};
use mallee::relay::ui::{RemoteInfo, Zeroizing};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

const ORIGIN: &str = "ab12cd34ab12cd34ab12cd34ab12cd34";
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
        Ok(Arc::new(FakeApi { name: name.into(), log: self.log.clone(), hold: self.hold.clone(), sign_out: self.sign_out.clone() }))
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
            name: self.name.clone(),
            remote: Some("koalas".into()),
            origin: ORIGIN.into(),
            expires: mallee::session::now() + 3600,
            fingerprint: None,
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
}

fn shell(fake: &Arc<Fake>, app: &mut TestAppContext) -> (Entity<Shell>, &'static mut VisualTestContext) {
    app.executor().allow_parking();
    app.set_global(Theme::dark());
    let (view, cx) = app.add_window_view(|_, _| Shell::default());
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
            relay.leaving.is_none() && relay.page.as_ref().is_none_or(|p| !p.read(cx).busy() || p.read(cx).prompter.read(cx).open())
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
    let end = Instant::now() + Duration::from_secs(5);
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
        assert_eq!(s.relay.as_ref().unwrap().read(cx).me.as_ref().unwrap().info.name, "ada");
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
        let projects = vec![crate::Project { root, threads: vec![], other_checkouts: vec![] }];
        s.data = Some(crate::Catalog { projects, koala, waiting: false, unread: Default::default() });
        s.project = 0;
        s.open_designs(cx);
        assert!(s.in_designs && s.page.is_none(), "the page gives way to Designs");
    });
    click(cx, "account-row");
    view.read_with(cx, |s, _| assert!(!s.in_designs && s.page.is_some(), "over Designs"));
    // Opening Notes itself reads the person's notes, so only what it does to the page is looked at.
    view.update(cx, |s, cx| s.open_tab(crate::tabs::Tab::Note("x".into()), cx));
    view.read_with(cx, |s, _| assert!(s.page.is_none(), "a tab is not opened behind the page"));
}

fn elsewhere(view: &Entity<Shell>, cx: &mut VisualTestContext) {
    view.update(cx, |s, cx| {
        s.open_tab(crate::tabs::Tab::Note("x".into()), cx);
        cx.notify();
    });
}

fn signed_in_as(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |s, cx| s.relay.as_ref().unwrap().read(cx).me.as_ref().map(|m| m.info.name.clone()))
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
        s.data = Some(crate::Catalog { projects: vec![], koala, waiting: false, unread: Default::default() });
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
                let project = |root: &str, threads| crate::Project { root: root.into(), threads, other_checkouts: vec![] };
                let projects = vec![project("/no/such/empty", vec![]), project("/no/such/shop", vec![thread()])];
                let koala = crate::sidebar::tests::thread("", "koala", crate::State::Idle, crate::catalog::Day::Today);
                s.data = Some(crate::Catalog { projects, koala, waiting: false, unread: Default::default() });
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
