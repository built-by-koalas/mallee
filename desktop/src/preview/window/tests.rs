use super::{Helper, OPENS_WITHIN};
use crate::{Shell, Theme, ThreadKey, preview::PreviewView, tabs::Tab};
use gpui::{Entity, TestAppContext, VisualTestContext, size, px};
use std::{fs, path::PathBuf, process::Command, time::Duration};

/// A helper that writes down how it was started, what it was asked, and that it ended.
struct Fake(PathBuf);

impl Fake {
    fn new(name: &str, script: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mallee-preview-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // Written by a shell: a file this process wrote can be busy to run while another test forks.
        let write = r#"printf '#!/bin/sh\nlog=%s/log\n%s\n' "$1" "$2" > "$1/helper" && chmod +x "$1/helper""#;
        assert!(Command::new("sh").args(["-c", write, "sh"]).arg(&dir).arg(script).status().unwrap().success());
        Self(dir)
    }

    fn log(&self) -> Vec<String> {
        fs::read_to_string(self.0.join("log")).unwrap_or_default().lines().map(str::to_owned).collect()
    }
}

impl Fake {
    /// Whether the last helper started still runs, or is dead and not cleaned up.
    fn runs(&self) -> bool {
        let pids = fs::read_to_string(self.0.join("log.pid")).unwrap();
        PathBuf::from("/proc").join(pids.lines().last().unwrap()).exists()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const WINDOW: &str = r#"echo up; echo $$ >> $log.pid; echo "start $*" >> $log; while read ask; do [ "$ask" = close ] && exit; echo "$ask" >> $log; done"#;

fn wait(cx: &mut VisualTestContext, what: &str, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    for _ in 0..500 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never: {what}");
}

fn shell(app: &mut TestAppContext, helper: PathBuf) -> (Entity<Shell>, &mut VisualTestContext) {
    app.set_global(Theme::dark());
    app.set_global(Helper(helper));
    let (view, cx) = app.add_window_view(|_, _| Shell { selected: Some(ThreadKey::Pane("%1".into())), ..Default::default() });
    cx.simulate_resize(size(px(1440.), px(900.)));
    view.update(cx, |s, cx| s.open_tab(Tab::Preview(5173), cx));
    cx.run_until_parked();
    (view, cx)
}

fn preview(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<PreviewView> {
    view.read_with(cx, |s, _| s.current_tabs().unwrap().previews[&5173].clone())
}

fn failed(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    preview(view, cx).read_with(cx, |p, _| p.failed.clone())
}

#[test]
fn a_port_has_one_window_that_comes_forward_and_goes_with_its_last_tab() {
    let fake = Fake::new("one", WINDOW);
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, fake.0.join("helper"));
    let started = "start http://localhost:5173/ dark";
    wait(cx, "started", |_| fake.log() == [started]);
    view.update(cx, |s, cx| s.open_tab(Tab::Preview(5173), cx));
    wait(cx, "the same port again", |_| fake.log() == [started, "show"]);
    crate::review::tests::click(cx, "preview-forward-window");
    wait(cx, "the button", |_| fake.log() == [started, "show", "show"]);
    // Showing the tab again, or its thread, leaves the window where it is.
    view.update(cx, |s, cx| s.activate_tab(0, cx));
    view.update(cx, |s, cx| s.activate_tab(1, cx));
    cx.run_until_parked();
    cx.update(|_, cx| cx.set_global(Theme::light()));
    wait(cx, "the theme", |_| fake.log()[3..] == ["light"]);
    // Another thread opens the same port.
    view.update(cx, |s, cx| {
        s.selected = Some(ThreadKey::Pane("%2".into()));
        s.open_tab(Tab::Preview(5173), cx);
    });
    wait(cx, "another thread", |_| fake.log()[4..] == ["show"]);
    view.update(cx, |s, cx| s.close_tab(cx));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(100));
    assert!(fake.runs() && fake.log().len() == 5, "the first thread's tab still holds it");
    view.update(cx, |s, cx| {
        s.selected = Some(ThreadKey::Pane("%1".into()));
        s.close_tab(cx);
    });
    wait(cx, "ended", |_| !fake.runs());
    assert_eq!(cx.opened_url(), None);
}

#[test]
fn a_window_the_person_closed_opens_again() {
    let fake = Fake::new("again", WINDOW);
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, fake.0.join("helper"));
    let window = preview(&view, cx).read_with(cx, |p, _| p.window.clone()).unwrap();
    window.update(cx, |w, _| assert!(w.ask("close")));
    wait(cx, "closed", |cx| !window.read_with(cx, |w, _| w.is_open()));
    assert_eq!((failed(&view, cx), cx.opened_url()), (None, None), "closing it is no failure");
    crate::review::tests::click(cx, "preview-forward-window");
    wait(cx, "a second start", |_| fake.log().iter().filter(|l| l.starts_with("start")).count() == 2);
}

#[test]
fn the_windows_end_with_the_app() {
    let fake = Fake::new("quit", WINDOW);
    let mut app = TestAppContext::single();
    let (_, cx) = shell(&mut app, fake.0.join("helper"));
    wait(cx, "started", |_| fake.log().len() == 1);
    // Quitting drops the windows. After a crash the closed pipe ends the real helper (tests/preview.rs).
    cx.update(|window, _| window.remove_window());
    app.run_until_parked();
    assert!(!fake.runs(), "the helper outlived its app");
}

#[test]
fn a_helper_that_hangs_is_ended_and_the_page_opens_in_the_browser() {
    let hangs = "echo $$ >> $log.pid; exec sleep 100";
    let fake = Fake::new("hang", hangs);
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, fake.0.join("helper"));
    wait(cx, "started", |_| fake.0.join("log.pid").exists());
    cx.executor().advance_clock(OPENS_WITHIN - Duration::from_millis(1));
    cx.run_until_parked();
    assert!(fake.runs() && cx.opened_url().is_none(), "it may take its time");
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:5173/"));
    assert_eq!(failed(&view, cx).unwrap(), "The preview window did not open in 15 seconds.");
    assert!(!fake.runs());
}

#[test]
fn a_hung_helper_goes_with_its_tab() {
    let hangs = "echo $$ >> $log.pid; echo up; exec sleep 100";
    let fake = Fake::new("hung", hangs);
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, fake.0.join("helper"));
    wait(cx, "started", |_| fake.0.join("log.pid").exists());
    view.update(cx, |s, cx| s.close_tab(cx));
    cx.run_until_parked();
    assert!(!fake.runs());
}

#[test]
fn a_start_that_fails_is_not_overwritten_by_the_end_of_the_run_before() {
    let fake = Fake::new("stale", WINDOW);
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, fake.0.join("helper"));
    wait(cx, "started", |_| fake.log().len() == 1);
    let window = preview(&view, cx).read_with(cx, |p, _| p.window.clone()).unwrap();
    // It dies, and before the app has heard, the helper is gone and the person asks for the page again.
    window.update(cx, |w, cx| {
        w.running.as_mut().unwrap().0.kill().unwrap();
        while w.ask("light") {
            std::thread::sleep(Duration::from_millis(1));
        }
        fs::remove_file(fake.0.join("helper")).unwrap();
        w.show(cx);
        assert!(!w.is_open());
    });
    std::thread::sleep(Duration::from_millis(100));
    cx.run_until_parked();
    let why = failed(&view, cx).unwrap();
    assert!(why.starts_with("The preview window did not start"), "{why}");
}

#[test]
fn without_the_helper_the_page_opens_in_the_browser_and_the_tab_says_why() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, "/nowhere/mallee-preview".into());
    assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:5173/"));
    assert!(failed(&view, cx).unwrap().starts_with("The preview window did not start: No such file"));
    assert!(cx.debug_bounds("preview-forward-window").is_none(), "no window to bring forward");
}

#[test]
fn a_helper_that_cannot_load_webkit_or_stops_leaves_the_page_to_the_browser() {
    // tests/preview.rs checks that the real one ends with 127 without the library.
    for (name, script, says) in [("load", "exit 127", "webkit2gtk-4.1"), ("stop", "kill -SEGV $$", "stopped (signal: 11")] {
        let fake = Fake::new(name, script);
        let mut app = TestAppContext::single();
        let (view, cx) = shell(&mut app, fake.0.join("helper"));
        wait(cx, name, |cx| cx.opened_url().is_some());
        assert_eq!(cx.opened_url().as_deref(), Some("http://localhost:5173/"));
        let why = failed(&view, cx).unwrap();
        assert!(why.contains(says), "{why}");
    }
}
