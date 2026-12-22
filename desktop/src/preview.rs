//! A page a job serves on this computer, shown in its own tab through the system web view.
//! macOS embeds WKWebView (through wry) as a gpui native view. Elsewhere gpui has none, so the page opens in a window
//! of its own (`window`) that the tab names. Where neither can be made, it opens in the browser and the tab says so.

use crate::{Close, OpenPalette, Quit, Theme, TogglePanel, ToggleShell, theme::mono};
use gpui::{Context, Div, Focusable, NativeView, Role, Stateful, Window, div, prelude::*, px};
use std::{
    ffi::{CStr, c_void},
    ptr::NonNull,
};

#[cfg(not(target_os = "macos"))]
mod window;

/// What the app asks of the web view.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Do {
    Back,
    Forward,
    /// Loads the page again, or this address when no page has loaded yet.
    Reload(String),
    Load(String),
    /// An Edit menu command by its selector, as `copy:`.
    Edit(&'static CStr),
    #[cfg(all(debug_assertions, feature = "proof", target_os = "macos"))]
    Script(String),
}

/// What the web view tells the app.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) enum Said {
    /// The page is at this address now, by a load or by its own script.
    At(String),
    /// The page wants this address in a new window.
    NewWindow(String),
}

/// An Edit menu command for the page. The app has no Edit menu, and a web view has no such keys of its own.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = desktop, no_json)]
pub(crate) struct Edit(pub &'static CStr);

/// Asks something of the web view; it owns the web view, which goes when it is dropped.
pub(crate) type Run = Box<dyn Fn(Do)>;

/// Makes a web view showing `url` for `window`; it reports to `said`.
pub(crate) type Make = fn(url: &str, said: async_channel::Sender<Said>, &Window) -> Result<(NonNull<c_void>, Run), String>;

fn is_web(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// Tests put their own web view here; the app uses the system's.
pub(crate) struct MakePage(pub Make);
impl gpui::Global for MakePage {}

struct Page {
    /// Declared before `run`, so the view leaves the window before the web view is dropped.
    view: NativeView,
    run: Run,
}

pub(crate) struct PreviewView {
    pub port: u16,
    /// The last web address the page was at; never empty or another scheme, as the browser opens it.
    pub url: String,
    page: Option<Page>,
    /// The page's own window, where a tab can't hold it.
    #[cfg(not(target_os = "macos"))]
    window: Option<gpui::Entity<window::PageWindow>>,
    /// Why there is no web view; the page went to the browser instead.
    pub failed: Option<String>,
    /// Set when the tab comes to the front, so the page takes the keyboard once it is there.
    pub focus_on_show: bool,
}

impl PreviewView {
    pub fn new(port: u16) -> Self {
        Self {
            port,
            url: format!("http://localhost:{port}/"),
            page: None,
            #[cfg(not(target_os = "macos"))]
            window: None,
            failed: None,
            focus_on_show: true,
        }
    }

    /// Brings the page's window forward, making it first if it has none.
    #[cfg(not(target_os = "macos"))]
    pub fn show_window(&mut self, cx: &mut Context<Self>) {
        if self.page.is_some() {
            return;
        }
        if let Some(window) = &self.window {
            return window.update(cx, |w, cx| w.show(cx));
        }
        let window = window::open(self.port, cx);
        cx.observe(&window, |p, w, cx| {
            p.failed = w.read(cx).failed.clone();
            cx.notify();
        })
        .detach();
        self.failed = window.read(cx).failed.clone();
        self.window = Some(window);
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let make = cx.try_global::<MakePage>().map(|m| m.0);
        #[cfg(target_os = "macos")]
        let make = make.unwrap_or(system);
        #[cfg(not(target_os = "macos"))]
        let Some(make) = make else {
            if self.window.is_none() {
                self.show_window(cx);
            }
            return;
        };
        let (send, said) = async_channel::unbounded();
        let made = make(&self.url, send, window).and_then(|(view, run)| {
            // SAFETY: `make` hands over a live NSView that is in no other view hierarchy.
            let view = unsafe { NativeView::new(view, window, cx) }.map_err(|e| e.to_string())?;
            Ok(Page { view, run })
        });
        match made {
            Ok(page) => {
                for action in [
                    NativeView::reserve_action::<Close>,
                    NativeView::reserve_action::<OpenPalette>,
                    NativeView::reserve_action::<Quit>,
                    NativeView::reserve_action::<TogglePanel>,
                    NativeView::reserve_action::<ToggleShell>,
                ] {
                    action(&page.view);
                }
                self.page = Some(page);
                cx.spawn(async move |this, cx| {
                    while let Ok(said) = said.recv().await {
                        let gone = this.update(cx, |p, cx| p.hear(said, cx));
                        if gone.is_err() {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(why) => {
                cx.open_url(&self.url);
                self.failed = Some(why);
            }
        }
    }

    fn hear(&mut self, said: Said, cx: &mut Context<Self>) {
        match said {
            Said::At(url) if is_web(&url) => {
                self.url = url;
                cx.notify();
            }
            // A tab holds one page: the port's own links open in it, others in the browser.
            Said::NewWindow(url) if self.serves(&url) => self.run(Do::Load(url)),
            Said::NewWindow(url) if is_web(&url) => cx.open_url(&url),
            _ => {}
        }
    }

    fn serves(&self, url: &str) -> bool {
        url.strip_prefix(&format!("http://localhost:{}", self.port))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
    }

    pub(crate) fn run(&self, what: Do) {
        if let Some(page) = &self.page {
            (page.run)(what);
        }
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let (hover, focus) = (t.hov, t.tint_s);
        let button = |id: &'static str, label: &'static str| -> Stateful<Div> {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Button)
                .aria_label(label)
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.bg(focus))
                .hover(move |s| s.bg(hover))
                .cursor_pointer()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(22.))
                .rounded(px(5.))
        };
        let live = self.page.is_some();
        let shown = self.url.strip_prefix("http://").unwrap_or(&self.url).to_owned();
        div()
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .border_b_1()
            .border_color(t.line)
            .text_size(px(12.))
            .text_color(t.t3)
            .when(live, |bar| {
                bar.child(
                    button("preview-back", "Back")
                        .child(icon!("chev", t.t3).size(px(12.)).with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI))))
                        .on_click(cx.listener(|p, _, _, _| p.run(Do::Back))),
                )
                .child(
                    button("preview-forward", "Forward")
                        .child(icon!("chev", t.t3).size(px(12.)))
                        .on_click(cx.listener(|p, _, _, _| p.run(Do::Forward))),
                )
                .child(
                    button("preview-reload", "Reload")
                        .text_size(px(14.))
                        .child("↻")
                        .on_click(cx.listener(|p, _, _, _| p.run(Do::Reload(p.url.clone())))),
                )
            })
            .child(div().ml(px(6.)).flex_1().min_w_0().truncate().font_family(mono(cx)).text_color(t.t1).child(shown))
            .child(
                button("preview-browser", "Open in browser")
                    .child(icon!("share", t.t3).size(px(12.)))
                    .on_click(cx.listener(|p, _, _, cx| cx.open_url(&p.url))),
            )
    }
}

impl Render for PreviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.page.is_none() && self.failed.is_none() {
            self.open(window, cx);
        }
        if let Some(page) = &self.page {
            page.view.set_background(cx.global::<Theme>().bg, cx);
            if std::mem::take(&mut self.focus_on_show) {
                window.focus(&page.view.focus_handle(cx), cx);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let own = self.window.clone().filter(|_| self.failed.is_none()).map(|window| {
            let open = window.read(cx).is_open();
            let label = if open { "Bring forward" } else { "Open again" };
            let button = crate::jobs::menu::button(label, cx.global::<Theme>())
                .debug_selector(|| "preview-forward-window".into())
                .on_click(cx.listener(|p, _, _, cx| p.show_window(cx)));
            let port = self.port;
            let words = if open { format!("Opened localhost:{port} in its own window.") } else { format!("The window of localhost:{port} is closed.") };
            (words, button)
        });
        #[cfg(target_os = "macos")]
        let own: Option<(String, Div)> = None;
        let t = cx.global::<Theme>();
        let t3 = t.t3;
        div()
            .debug_selector(|| "preview".into())
            .key_context("Preview")
            .on_action(cx.listener(|p, edit: &Edit, _, _| p.run(Do::Edit(edit.0))))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.toolbar(cx))
            .child(match (&self.page, own, &self.failed) {
                (Some(page), ..) => div().flex_1().min_h_0().child(page.view.clone()),
                (None, Some((text, button)), _) => {
                    div().pt(px(36.)).flex().flex_col().items_center().gap(px(8.)).text_color(t3).child(text).child(button)
                }
                (None, None, why) => div()
                    .pt(px(36.))
                    .px(px(24.))
                    .text_center()
                    .text_color(t3)
                    .child(format!("Opened localhost:{} in your browser.", self.port))
                    .children(why.clone()),
            })
    }
}

/// WKWebView through wry, taken out of the window's view for gpui to place.
#[cfg(target_os = "macos")]
fn system(url: &str, said: async_channel::Sender<Said>, window: &Window) -> Result<(NonNull<c_void>, Run), String> {
    use objc2::{ClassType, msg_send, runtime::{AnyObject, Sel}, sel};
    use wry::WebViewExtMacOS;
    let new_window = said.clone();
    let web = wry::WebViewBuilder::new()
        .with_url(url)
        .with_focused(false)
        .with_new_window_req_handler(move |url, _| {
            let _ = new_window.try_send(Said::NewWindow(url));
            wry::NewWindowResponse::Deny
        })
        .build_as_child(window)
        .map_err(|e| format!("No web view: {e}."))?;
    // wry keeps every ⌘ key from a child web view, so that menus get them. gpui already asks the page first
    // and takes back what it leaves, so WKWebView's own method goes back in place of wry's.
    let (class, key) = (wry::WryWebView::class(), sel!(performKeyEquivalent:));
    if let (Some(wrys), Some(own)) = (class.instance_method(key), class.superclass().and_then(|c| c.instance_method(key))) {
        // SAFETY: the superclass's implementation of the same method, on the main thread.
        unsafe { wrys.set_implementation(own.implementation()) };
    }
    let view = web.webview();
    #[cfg(all(debug_assertions, feature = "proof"))]
    proof::WEB.set(Some((web.ns_window(), view.clone())));
    view.removeFromSuperview();
    let address = address::Address::follow(view.clone(), said);
    let placed = NonNull::from(&*view).cast();
    Ok((
        placed,
        Box::new(move |what| {
            let _ = &address;
            let _ = match what {
                Do::Back => web.go_back(),
                Do::Forward => web.go_forward(),
                // A page that never loaded has no address, and reloading it does nothing.
                Do::Reload(url) if web.url().is_err() => web.load_url(&url),
                Do::Reload(_) => web.reload(),
                Do::Load(url) => web.load_url(&url),
                Do::Edit(command) => {
                    // SAFETY: a live responder; it passes on, up to the window, a command it does not have (undo).
                    let _: bool = unsafe { msg_send![&*view, tryToPerform: Sel::register(command), with: None::<&AnyObject>] };
                    Ok(())
                }
                #[cfg(all(debug_assertions, feature = "proof"))]
                Do::Script(script) => web.evaluate_script(&script),
            };
        }),
    ))
}

/// Follows WKWebView's `URL`, which also changes when a page's script moves it (`history.pushState`) without a load.
#[cfg(target_os = "macos")]
mod address {
    use super::Said;
    use objc2::{
        AllocAnyThread, DefinedClass, define_class, msg_send,
        rc::Retained,
        runtime::{AnyObject, NSObject},
    };
    use objc2_foundation::{NSKeyValueObservingOptions, NSObjectNSKeyValueObserverRegistration, NSString, ns_string};
    use std::{ffi::c_void, ptr::null_mut};

    define_class!(
        #[unsafe(super(NSObject))]
        #[ivars = (Retained<wry::WryWebView>, async_channel::Sender<Said>)]
        pub(super) struct Address;

        impl Address {
            #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
            fn changed(&self, _: Option<&NSString>, _: Option<&AnyObject>, _: Option<&AnyObject>, _: *mut c_void) {
                let (view, said) = self.ivars();
                // SAFETY: WKWebView's `URL` is an NSURL or nil.
                let url: Option<Retained<AnyObject>> = unsafe { msg_send![&**view, URL] };
                let url: Option<Retained<NSString>> = url.and_then(|url| unsafe { msg_send![&*url, absoluteString] });
                if let Some(url) = url {
                    let _ = said.try_send(Said::At(url.to_string()));
                }
            }
        }
    );

    impl Address {
        pub(super) fn follow(view: Retained<wry::WryWebView>, said: async_channel::Sender<Said>) -> Retained<Self> {
            let this = Self::alloc().set_ivars((view, said));
            // SAFETY: NSObject's init; the observer holds the view and stops observing before it lets it go.
            unsafe {
                let this: Retained<Self> = msg_send![super(this), init];
                this.ivars().0.addObserver_forKeyPath_options_context(&this, ns_string!("URL"), NSKeyValueObservingOptions::New, null_mut());
                this
            }
        }
    }

    impl Drop for Address {
        fn drop(&mut self) {
            // SAFETY: added in `follow`.
            unsafe { self.ivars().0.removeObserver_forKeyPath(self, ns_string!("URL")) };
        }
    }
}

/// `MALLEE_DESKTOP_OPEN=preview:<port>`: opens the port's preview and saves `MALLEE_DESKTOP_SHOT` as the screen shows it
/// (the web view is drawn by AppKit, not gpui). With `MALLEE_DESKTOP_FRAMES=<dir>` it saves frames while it clicks the
/// page's first link, clicks Back, and goes to the thread tab and back.
#[cfg(all(debug_assertions, feature = "proof", target_os = "macos"))]
mod proof {
    use crate::{Shell, tabs::Tab};
    use gpui::Context;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSFloatingWindowLevel, NSWindow};
    use objc2_foundation::NSPoint;
    use std::{cell::Cell, fs, path::{Path, PathBuf}};

    thread_local! {
        pub(super) static WEB: Cell<Option<(Retained<NSWindow>, Retained<wry::WryWebView>)>> = const { Cell::new(None) };
    }

    fn web() -> Option<(Retained<NSWindow>, Retained<wry::WryWebView>)> {
        let web = WEB.take();
        WEB.set(web.clone());
        web
    }

    /// A press and release at a point in the web view, `from_top` below its top edge (negative is above it).
    fn click(x: f64, from_top: f64) {
        let Some((window, view)) = web() else { return };
        let frame = view.convertRect_toView(view.bounds(), None);
        let at = NSPoint::new(frame.origin.x + x, frame.origin.y + frame.size.height - from_top);
        for kind in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
            let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                at,
                NSEventModifierFlags::empty(),
                0.,
                window.windowNumber(),
                None,
                0,
                1,
                1.,
            );
            if let Some(event) = event {
                window.sendEvent(&event);
            }
        }
    }

    /// The app can't record the screen itself, so it asks the proof script to: it writes the window number and the
    /// path to `<shot>.want`, and the script removes that file once the window is saved there.
    async fn capture(path: PathBuf, want: &Path, window: gpui::AnyWindowHandle, cx: &mut gpui::AsyncApp) {
        let Some((w, _)) = web() else { return };
        // The script saves the screen where the window is, so the window floats above the others while it does,
        // without taking the keyboard from the app in front.
        w.setLevel(NSFloatingWindowLevel);
        w.orderFrontRegardless();
        let _ = fs::write(want, format!("{} {}", w.windowNumber(), path.display()));
        while want.exists() {
            // A window behind others gets no frames of its own.
            window.update(cx, |_, w, cx| w.draw(cx).clear(cx)).ok();
            cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
        }
    }

    impl Shell {
        pub(crate) fn proof_preview(&mut self, cx: &mut Context<Self>) -> bool {
            let open = std::env::var("MALLEE_DESKTOP_OPEN").unwrap_or_default();
            let Some(port) = open.strip_prefix("preview:").and_then(|p| p.parse().ok()) else { return false };
            if std::mem::replace(&mut self.proof_started, true) {
                return true;
            }
            let shot = PathBuf::from(std::env::var_os("MALLEE_DESKTOP_SHOT").unwrap());
            let want = shot.with_extension("want");
            let frames = std::env::var_os("MALLEE_DESKTOP_FRAMES").map(PathBuf::from);
            let theme = std::env::var("MALLEE_DESKTOP_THEME").unwrap_or_default();
            cx.spawn(async move |this, cx| {
                let executor = cx.background_executor().clone();
                let wait = |ms| executor.timer(std::time::Duration::from_millis(ms));
                wait(1500).await;
                this.update(cx, |s, cx| s.open_tab(Tab::Preview(port), cx)).ok();
                let window = cx.update(|cx| cx.windows()[0]);
                // A window behind others gets no frames of its own, so draw it while the page loads.
                for _ in 0..25 {
                    window.update(cx, |_, w, cx| w.draw(cx).clear(cx)).ok();
                    wait(100).await;
                }
                let run = |cx: &mut gpui::AsyncApp, script: String| {
                    this.update(cx, |s, cx| {
                        if let Some(view) = s.current_tabs().and_then(|t| t.previews.get(&port)) {
                            view.read(cx).run(super::Do::Script(script.clone()));
                        }
                    })
                    .ok();
                };
                run(cx, format!("document.documentElement.dataset.theme = '{theme}'"));
                wait(500).await;
                if let Some(dir) = frames {
                    let mut n = 0;
                    macro_rules! frames {
                        ($count:expr) => {
                            for _ in 0..$count {
                                capture(dir.join(format!("frame-{n:04}.png")), &want, window, cx).await;
                                n += 1;
                            }
                        };
                    }
                    frames!(4);
                    // The fixture's first link sits 60 px in and 210 px down.
                    click(60., 210.);
                    frames!(6);
                    // Back, in the toolbar above the page.
                    click(21., -15.);
                    frames!(6);
                    this.update(cx, |s, cx| s.activate_tab(0, cx)).ok();
                    frames!(4);
                    this.update(cx, |s, cx| {
                        let i = s.current_tabs().and_then(|t| t.other.iter().position(|t| *t == Tab::Preview(port)));
                        s.activate_tab(i.map_or(0, |i| i + 1), cx);
                    })
                    .ok();
                    frames!(5);
                }
                capture(shot, &want, window, cx).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
            true
        }
    }
}

/// `MALLEE_DESKTOP_OPEN=preview:<port>`: opens the port's preview and stays, so the proof script can save the screen
/// with the page's own window on it, and drive both.
#[cfg(all(debug_assertions, feature = "proof", not(target_os = "macos")))]
impl crate::Shell {
    pub(crate) fn proof_preview(&mut self, cx: &mut Context<Self>) -> bool {
        let open = std::env::var("MALLEE_DESKTOP_OPEN").unwrap_or_default();
        let Some(port) = open.strip_prefix("preview:").and_then(|p| p.parse().ok()) else { return false };
        if !std::mem::replace(&mut self.proof_started, true) {
            self.open_tab(crate::tabs::Tab::Preview(port), cx);
        }
        true
    }
}

#[cfg(test)]
mod tests;
