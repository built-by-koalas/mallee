//! A port's page in a window of its own, off macOS: the helper program `mallee-preview` shows it with WebKitGTK.
//! Where the helper is missing, can't load WebKitGTK or stops, the page opens in the browser and the tab says why.

use crate::Theme;
use gpui::{App, Context, Entity, FutureExt, Global, Task, WeakEntity, prelude::*};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write, copy, sink},
    path::PathBuf,
    process::{Child, Command, ExitStatus, Stdio},
    time::Duration,
};

/// How long the helper may take to have WebKit load a page. A slow server doesn't count: WebKit says so before it answers.
const OPENS_WITHIN: Duration = Duration::from_secs(15);

/// The open windows by port: one each, however many threads show it. The tabs hold them.
#[derive(Default)]
struct Windows(HashMap<u16, WeakEntity<PageWindow>>);
impl Global for Windows {}

/// Tests put their own helper here; the app runs the one installed beside it.
pub(super) struct Helper(pub PathBuf);
impl Global for Helper {}

/// The helper while it runs. It ends with the last tab on the port, stuck or not. It also ends when its stdin closes,
/// so with the app, however the app ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) struct PageWindow {
    port: u16,
    running: Option<Running>,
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
            PageWindow { port, running: None, failed: None, ended: None }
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
        self.running.is_some()
    }

    /// Brings the window forward, or opens it if it was closed or never opened.
    pub fn show(&mut self, cx: &mut Context<Self>) {
        if !self.ask("show") {
            self.start(cx);
        }
        cx.notify();
    }

    fn ask(&mut self, what: &str) -> bool {
        let asks = self.running.as_mut().and_then(|r| r.0.stdin.as_mut());
        asks.is_some_and(|asks| asks.write_all(format!("{what}\n").as_bytes()).is_ok())
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        // What an earlier run left, and news of its end, are over.
        (self.failed, self.running, self.ended) = (None, None, None);
        let helper = match cx.try_global::<Helper>() {
            Some(helper) => Ok(helper.0.clone()),
            None => std::env::current_exe().map(|app| app.with_file_name("mallee-preview")),
        };
        let started = helper.and_then(|helper| {
            let url = format!("http://localhost:{}/", self.port);
            Command::new(helper).arg(url).arg(scheme(cx)).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()
        });
        let mut child = match started {
            Ok(child) => child,
            Err(e) => return self.open_browser(format!("The preview window did not start: {e}."), cx),
        };
        // The helper writes a line once it is up, and only its end closes the pipe, so waiting for it then is short.
        let (send, up) = async_channel::bounded(1);
        if let Some(out) = child.stdout.take() {
            std::thread::spawn(move || {
                let mut out = BufReader::new(out);
                if out.read_line(&mut String::new()).is_ok_and(|read| read > 0) {
                    let _ = send.send_blocking(());
                }
                let _ = copy(&mut out, &mut sink());
            });
        }
        self.running = Some(Running(child));
        self.ended = Some(cx.spawn(async move |this, cx| {
            let in_time = up.recv().with_timeout(OPENS_WITHIN, cx.background_executor()).await;
            if let Ok(Ok(())) = in_time {
                let _ = up.recv().await;
            }
            this.update(cx, |w, cx| {
                let Some(mut running) = w.running.take() else { return };
                let why = match in_time {
                    Err(_) => Some(format!("The preview window did not open in {} seconds.", OPENS_WITHIN.as_secs())),
                    Ok(_) => running.0.wait().map_or_else(|e| Some(e.to_string()), why),
                };
                if let Some(why) = why {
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
