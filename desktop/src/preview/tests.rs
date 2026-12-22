use super::*;
use crate::{Shell, ThreadKey, tabs::Tab};
use gpui::{TestAppContext, VisualTestContext, size};
use std::{cell::RefCell, rc::Rc};

thread_local! {
    /// What the fake web view was asked, and whether it is still alive.
    static FAKE: RefCell<(Vec<Do>, bool)> = const { RefCell::new((vec![], false)) };
    /// Speaks as the fake web view.
    static SAY: RefCell<Option<async_channel::Sender<Said>>> = const { RefCell::new(None) };
}

struct Alive;
impl Drop for Alive {
    fn drop(&mut self) {
        FAKE.with_borrow_mut(|f| f.1 = false);
    }
}

/// A web view the test window can hold: it never reads the pointer.
fn fake(_: &str, said: async_channel::Sender<Said>, _: &Window) -> Result<(NonNull<c_void>, Run), String> {
    FAKE.with_borrow_mut(|f| f.1 = true);
    SAY.set(Some(said));
    let alive = Rc::new(Alive);
    Ok((NonNull::dangling(), Box::new(move |what| {
        let _ = &alive;
        FAKE.with_borrow_mut(|f| f.0.push(what));
    })))
}

fn alive() -> bool {
    FAKE.with_borrow(|f| f.1)
}

fn asked() -> Option<Do> {
    FAKE.with_borrow(|f| f.0.last().cloned())
}

fn say(said: Said, cx: &mut VisualTestContext) {
    SAY.with_borrow(|s| s.as_ref().unwrap().try_send(said)).unwrap();
    cx.run_until_parked();
}

fn focused(view: &gpui::Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    let page = preview(view, cx).expect("preview made");
    cx.update(|window, cx| {
        let handle = page.read(cx).page.as_ref().map(|p| p.view.focus_handle(cx));
        handle.is_some_and(|h| h.is_focused(window))
    })
}

fn shell(app: &mut TestAppContext, web: bool) -> (gpui::Entity<Shell>, &mut VisualTestContext) {
    app.set_global(Theme::dark());
    if web {
        app.set_global(MakePage(fake));
    }
    let (view, cx) = app.add_window_view(|_, _| Shell { selected: Some(ThreadKey::Pane("%1".into())), ..Default::default() });
    cx.simulate_resize(size(px(1440.), px(900.)));
    view.update(cx, |s, cx| s.open_tab(Tab::Preview(5173), cx));
    cx.run_until_parked();
    (view, cx)
}

fn preview(view: &gpui::Entity<Shell>, cx: &mut VisualTestContext) -> Option<gpui::Entity<PreviewView>> {
    view.read_with(cx, |s, _| s.current_tabs()?.previews.get(&5173).cloned())
}

#[test]
fn a_preview_is_a_localhost_tab_whose_page_takes_the_keyboard_and_its_buttons() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, true);
    assert_eq!(Tab::Preview(5173).label(), "localhost:5173");
    assert_eq!(view.read_with(cx, |s, _| s.active_tab().cloned()), Some(Tab::Preview(5173)));
    assert!(alive());
    assert!(focused(&view, cx), "the page has the keyboard");
    let reload = Do::Reload("http://localhost:5173/".into());
    for (button, what) in [("preview-back", Do::Back), ("preview-forward", Do::Forward), ("preview-reload", reload)] {
        crate::review::tests::click(cx, button);
        assert_eq!(asked(), Some(what));
    }
    assert_eq!(cx.opened_url(), None);
    crate::review::tests::click(cx, "preview-browser");
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:5173/"));
}

#[test]
fn switching_away_keeps_the_page_unshown_and_closing_drops_it() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, true);
    assert!(cx.debug_bounds("preview").is_some());
    view.update(cx, |s, cx| s.activate_tab(0, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("preview").is_none(), "not drawn behind the thread");
    assert!(alive(), "kept while another tab is in front");
    view.update(cx, |s, cx| s.activate_tab(1, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("preview").is_some());
    let page = preview(&view, cx).unwrap().downgrade();
    view.update(cx, |s, cx| s.close_tab(cx));
    cx.run_until_parked();
    assert!(preview(&view, cx).is_none());
    assert!(page.upgrade().is_none() && !alive(), "the web view goes with its tab");
}

#[test]
fn without_a_web_view_the_page_opens_in_the_browser_and_the_tab_says_so() {
    let mut app = TestAppContext::single();
    // The test window has no native handle, so the system web view can't be made in it. Elsewhere a window of its own is
    // tried, and there is no helper.
    #[cfg(not(target_os = "macos"))]
    app.set_global(window::Helper("/nowhere/mallee-preview".into()));
    let (view, cx) = shell(&mut app, false);
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:5173/"));
    let page = preview(&view, cx).unwrap();
    assert!(page.read_with(cx, |p, _| p.page.is_none() && p.failed.is_some()));
    assert!(cx.debug_bounds("preview-back").is_none(), "no history to move through");
}

#[test]
fn the_edit_keys_a_page_leaves_reach_its_web_view() {
    let mut app = TestAppContext::single();
    let (_, cx) = shell(&mut app, true);
    cx.update(|_, cx| cx.bind_keys(crate::bindings(true)));
    for (key, command) in [("cmd-c", c"copy:"), ("cmd-v", c"paste:"), ("cmd-x", c"cut:"), ("cmd-a", c"selectAll:"), ("cmd-z", c"undo:"), ("cmd-shift-z", c"redo:")] {
        cx.simulate_keystrokes(key);
        assert_eq!(asked(), Some(Do::Edit(command)), "{key}");
    }
}

#[test]
fn the_address_follows_the_page_and_only_web_addresses_leave_the_app() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, true);
    say(Said::At("http://localhost:5173/users/7".into()), cx);
    // A failed load has no address, and the system would open other schemes in any app.
    say(Said::At(String::new()), cx);
    say(Said::At("file:///etc/hosts".into()), cx);
    assert_eq!(preview(&view, cx).unwrap().read_with(cx, |p, _| p.url.clone()), "http://localhost:5173/users/7");
    crate::review::tests::click(cx, "preview-browser");
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:5173/users/7"));
}

#[test]
fn a_new_window_opens_in_place_for_the_port_and_in_the_browser_for_the_web() {
    let mut app = TestAppContext::single();
    let (_, cx) = shell(&mut app, true);
    say(Said::NewWindow("http://localhost:5173/docs".into()), cx);
    assert_eq!(asked(), Some(Do::Load("http://localhost:5173/docs".into())));
    say(Said::NewWindow("file:///etc/hosts".into()), cx);
    assert_eq!(cx.opened_url(), None);
    // Another port whose number starts the same is another server.
    for url in ["http://localhost:51730/", "https://example.com/"] {
        say(Said::NewWindow(url.into()), cx);
        assert_eq!(cx.opened_url().as_deref(), Some(url));
    }
    assert_eq!(FAKE.with_borrow(|f| f.0.len()), 1, "only the port's own page loaded in the tab");
}

#[test]
fn coming_back_to_a_thread_on_its_preview_gives_the_page_the_keyboard() {
    let thread = |pane: &str, subs| crate::Thread {
        head: mallee::types::ConversationHead { pane: pane.into(), ..Default::default() },
        pane: None,
        state: crate::State::Idle,
        project: None,
        remote: None,
        subs,
        started: 0,
        day: crate::catalog::Day::Today,
    };
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, true);
    let threads = vec![thread("%1", vec![thread("%2", vec![])])];
    let projects = vec![crate::Project { root: "/dev/null/mallee".into(), other_checkouts: vec![], threads }];
    view.update(cx, |s, _| {
        s.data = Some(crate::Catalog { projects, koala: thread("", vec![]), waiting: false, unread: Default::default() });
    });
    for (pane, on_page) in [("%2", false), ("%1", true)] {
        cx.update(|window, cx| window.blur(cx));
        view.update(cx, |s, cx| s.select(ThreadKey::Pane(pane.into()), cx));
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("preview").is_some(), on_page);
    }
    assert!(focused(&view, cx));
    // Reading the threads again leaves the keyboard where it is.
    cx.update(|window, cx| window.blur(cx));
    view.update(cx, |s, cx| s.open_selected(cx));
    cx.run_until_parked();
    assert!(!focused(&view, cx));
}
