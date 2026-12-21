use super::*;
use crate::{Shell, ThreadKey, tabs::Tab};
use gpui::{TestAppContext, VisualTestContext, size};
use std::{cell::RefCell, rc::Rc};

thread_local! {
    /// The scripts the fake web view ran, and whether it is still alive.
    static FAKE: RefCell<(Vec<String>, bool)> = const { RefCell::new((vec![], false)) };
}

struct Alive;
impl Drop for Alive {
    fn drop(&mut self) {
        FAKE.with_borrow_mut(|f| f.1 = false);
    }
}

/// A web view the test window can hold: it never reads the pointer.
fn fake(_: &str, _: async_channel::Sender<String>, _: &Window) -> Result<(NonNull<c_void>, Run), String> {
    FAKE.with_borrow_mut(|f| f.1 = true);
    let alive = Rc::new(Alive);
    Ok((NonNull::dangling(), Box::new(move |script| {
        let _ = &alive;
        FAKE.with_borrow_mut(|f| f.0.push(script.into()));
    })))
}

fn alive() -> bool {
    FAKE.with_borrow(|f| f.1)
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
    let page = preview(&view, cx).expect("preview made");
    assert!(alive());
    let focused = cx.update(|window, cx| {
        let handle = page.read(cx).page.as_ref().map(|p| p.view.focus_handle(cx));
        handle.is_some_and(|h| h.is_focused(window))
    });
    assert!(focused, "the page has the keyboard");
    for (button, script) in [("preview-back", "history.back()"), ("preview-forward", "history.forward()"), ("preview-reload", "location.reload()")] {
        crate::review::tests::click(cx, button);
        assert_eq!(FAKE.with_borrow(|f| f.0.last().cloned()), Some(script.to_owned()));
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
    // The test window has no native handle, so the system web view can't be made in it.
    let (view, cx) = shell(&mut app, false);
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:5173/"));
    let page = preview(&view, cx).unwrap();
    assert!(page.read_with(cx, |p, _| p.page.is_none() && p.failed.is_some()));
    assert!(cx.debug_bounds("preview-back").is_none(), "no history to move through");
}
