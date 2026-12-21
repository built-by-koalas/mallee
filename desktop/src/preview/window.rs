//! A port's page in a window of its own, off macOS: the helper program `mallee-preview` shows it with WebKitGTK.
//! Where the helper is missing, can't load WebKitGTK or stops, the page opens in the browser and the tab says why.

use crate::Theme;
use gpui::{App, Context, Entity, Global, Task, WeakEntity, prelude::*};
use std::{collections::HashMap, io::Write, path::PathBuf, process::{ChildStdin, Command, ExitStatus, Stdio}};

/// The open windows by port: one each, however many threads show it. The tabs hold them.
#[derive(Default)]
struct Windows(HashMap<u16, WeakEntity<PageWindow>>);
impl Global for Windows {}

/// Tests put their own helper here; the app runs the one installed beside it.
pub(super) struct Helper(pub PathBuf);
impl Global for Helper {}

pub(super) struct PageWindow {
    port: u16,
    /// The helper's stdin while it runs. The helper ends when this closes: with the last tab on the port, or with the
    /// app, however the app ends.
    asks: Option<ChildStdin>,
    /// Why the page went to the browser instead.
    pub failed: Option<String>,
    ended: Option<Task<()>>,
}

/// The port's window, brought forward if it is open.
pub(super) fn open(port: u16, cx: &mut App) -> Entity<PageWindow> {
    let window = cx.default_global::<Windows>().0.get(&port).and_then(WeakEntity::upgrade).unwrap_or_else(|| {
        let window = cx.new(|cx| {
            cx.observe_global::<Theme>(|w: &mut PageWindow, cx| {
                w.ask(scheme(cx));
            })
            .detach();
            PageWindow { port, asks: None, failed: None, ended: None }
        });
        cx.default_global::<Windows>().0.insert(port, window.downgrade());
        window
    });
    window.update(cx, |w, cx| w.show(cx));
    window
}

fn scheme(cx: &App) -> &'static str {
    if cx.global::<Theme>().bg.l < 0.5 { "dark" } else { "light" }
}

impl PageWindow {
    pub fn is_open(&self) -> bool {
        self.asks.is_some()
    }

    /// Brings the window forward, or opens it if it was closed or never opened.
    pub fn show(&mut self, cx: &mut Context<Self>) {
        if !self.ask("show") {
            self.start(cx);
        }
        cx.notify();
    }

    fn ask(&mut self, what: &str) -> bool {
        self.asks.as_mut().is_some_and(|asks| asks.write_all(format!("{what}\n").as_bytes()).is_ok())
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.failed = None;
        let beside = || std::env::current_exe().unwrap_or_default().with_file_name("mallee-preview");
        let helper = cx.try_global::<Helper>().map_or_else(beside, |h| h.0.clone());
        let started = Command::new(helper).arg(format!("http://localhost:{}/", self.port)).arg(scheme(cx)).stdin(Stdio::piped()).spawn();
        let mut child = match started {
            Ok(child) => child,
            Err(e) => return self.open_browser(format!("The preview window did not start: {e}."), cx),
        };
        self.asks = child.stdin.take();
        let (send, ended) = async_channel::bounded(1);
        std::thread::spawn(move || send.send_blocking(child.wait()));
        self.ended = Some(cx.spawn(async move |this, cx| {
            let Ok(ended) = ended.recv().await else { return };
            this.update(cx, |w, cx| {
                w.asks = None;
                if let Some(why) = ended.map_or_else(|e| Some(e.to_string()), why) {
                    w.open_browser(why, cx);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn open_browser(&mut self, why: String, cx: &mut Context<Self>) {
        cx.open_url(&format!("http://localhost:{}/", self.port));
        self.failed = Some(why);
    }
}

/// Why the helper ended, unless the person closed its window.
fn why(ended: ExitStatus) -> Option<String> {
    match ended.code() {
        Some(0) => None,
        // The dynamic loader's, before the helper runs at all.
        Some(127) => Some("Its own window needs webkit2gtk-4.1, which is not installed or could not be loaded.".into()),
        _ => Some(format!("The preview window stopped ({ended}).")),
    }
}

#[cfg(test)]
mod tests;
