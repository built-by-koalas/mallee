//! A page a job serves on this computer, shown in its own tab through the system web view.
//! macOS embeds WKWebView (through wry) as a gpui native view. Elsewhere there is no web view
//! inside a gpui window yet, so the tab opens the page in the browser and says so.

use crate::{Close, OpenPalette, Quit, Theme, TogglePanel, ToggleShell, theme::mono};
use gpui::{Context, Div, Focusable, NativeView, Role, Stateful, Window, div, prelude::*, px};
use std::{ffi::c_void, ptr::NonNull};

/// Runs a script in the page; it owns the web view, which goes when it is dropped.
pub(crate) type Run = Box<dyn Fn(&str)>;

/// Makes a web view showing `url` for `window`, telling `loaded` each address it goes to.
pub(crate) type Make = fn(url: &str, loaded: async_channel::Sender<String>, &Window) -> Result<(NonNull<c_void>, Run), String>;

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
    /// The address the page is at now, as the web view last said.
    pub url: String,
    page: Option<Page>,
    /// Why there is no web view; the page went to the browser instead.
    pub failed: Option<String>,
    /// Set when the tab comes to the front, so the page takes the keyboard once it is there.
    pub focus_on_show: bool,
}

impl PreviewView {
    pub fn new(port: u16) -> Self {
        Self { port, url: format!("http://localhost:{port}/"), page: None, failed: None, focus_on_show: true }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let make = cx.try_global::<MakePage>().map_or(system as Make, |m| m.0);
        let (send, loaded) = async_channel::unbounded();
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
                page.view.set_background(cx.global::<Theme>().bg, cx);
                self.page = Some(page);
                cx.spawn(async move |this, cx| {
                    while let Ok(url) = loaded.recv().await {
                        let gone = this.update(cx, |p, cx| {
                            p.url = url;
                            cx.notify();
                        });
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

    fn run(&self, script: &str) {
        if let Some(page) = &self.page {
            (page.run)(script);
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
                        .on_click(cx.listener(|p, _, _, _| p.run("history.back()"))),
                )
                .child(
                    button("preview-forward", "Forward")
                        .child(icon!("chev", t.t3).size(px(12.)))
                        .on_click(cx.listener(|p, _, _, _| p.run("history.forward()"))),
                )
                .child(
                    button("preview-reload", "Reload")
                        .text_size(px(14.))
                        .child("↻")
                        .on_click(cx.listener(|p, _, _, _| p.run("location.reload()"))),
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
        if let Some(page) = &self.page
            && std::mem::take(&mut self.focus_on_show)
        {
            window.focus(&page.view.focus_handle(cx), cx);
        }
        let t = cx.global::<Theme>();
        let t3 = t.t3;
        div()
            .debug_selector(|| "preview".into())
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.toolbar(cx))
            .child(match (&self.page, &self.failed) {
                (Some(page), _) => div().flex_1().min_h_0().child(page.view.clone()),
                (None, why) => div()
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
fn system(url: &str, loaded: async_channel::Sender<String>, window: &Window) -> Result<(NonNull<c_void>, Run), String> {
    use wry::WebViewExtMacOS;
    let web = wry::WebViewBuilder::new()
        .with_url(url)
        .with_focused(false)
        .with_on_page_load_handler(move |_, url| {
            let _ = loaded.try_send(url);
        })
        .build_as_child(window)
        .map_err(|e| format!("No web view: {e}."))?;
    let view = web.webview();
    view.removeFromSuperview();
    let view = NonNull::from(&*view).cast();
    Ok((
        view,
        Box::new(move |script| {
            let _ = web.evaluate_script(script);
        }),
    ))
}

#[cfg(not(target_os = "macos"))]
fn system(_: &str, _: async_channel::Sender<String>, _: &Window) -> Result<(NonNull<c_void>, Run), String> {
    Err("This build has no web view inside the window.".into())
}

#[cfg(test)]
mod tests;
