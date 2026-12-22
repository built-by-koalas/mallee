use super::*;
use gpui::{TestAppContext, size};
use mallee::tmux;
use std::{cell::Cell, env, process::Command, rc::Rc, thread, time::Instant};

#[test]
fn maps_control_keys_navigation_and_unicode() {
    for (key, expected) in [
        ("ctrl-c", "\x03"),
        ("ctrl-d", "\x04"),
        ("ctrl-u", "\x15"),
        ("shift-tab", "\x1b[Z"),
        ("enter", "\r"),
        ("left", "\x1b[D"),
        ("backspace", "\x7f"),
    ] {
        assert_eq!(keys(&Keystroke::parse(key).unwrap()).unwrap(), expected.as_bytes());
    }
    assert!(keys(&Keystroke::parse("cmd-q").unwrap()).is_none());
    let utf8 = Keystroke { key: "e".into(), key_char: Some("é".into()), ..Default::default() };
    assert_eq!(keys(&utf8).unwrap(), "é".as_bytes());
}

#[track_caller]
fn until(mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for the private terminal");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Whether a command printed `text`. A shell without a line editor (dash, Ubuntu's sh) prints its prompt
/// after keys typed ahead of it, so their output follows on the prompt's row: `$ 987`.
fn printed(view: &TerminalView, text: &str) -> bool {
    view.rows.iter().any(|row| row.text.strip_suffix(text).is_some_and(|before| matches!(before, "" | "$ ")))
}

#[test]
fn input_and_resize_only_reach_the_original_shell() {
    let Ok(root) = env::var("MALLEE_DESKTOP_TERMINAL_TEST") else {
        let result = Command::new("python3")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/terminal.py"))
            .arg(env::current_exe().unwrap())
            .arg(thread::current().name().unwrap())
            .status()
            .unwrap();
        assert!(result.success());
        return;
    };
    let dir = Path::new(&root).parent().unwrap();
    assert_eq!(env::current_dir().unwrap(), Path::new(&root));
    assert_eq!(env::var_os("MALLEE_MUX_TMUX_SOCKET").unwrap(), dir.join("home/private.sock"));
    assert_eq!(env::var_os("TMUX_TMPDIR").unwrap(), dir);
    assert!(env::var_os("TMUX").is_none() && env::var_os("TMUX_PANE").is_none());
    let here = Checkout { cwd: root.clone(), machine: None };
    let mut app = TestAppContext::single();
    // The shell is read on a thread of its own, which wakes the view. gpui's test scheduler takes that
    // for non-determinism and records a symbolized backtrace under its lock on every wake, which on
    // Linux stalls the test thread for tens of seconds. This test is about real I/O: allow it.
    app.executor().allow_parking();
    app.set_global(Theme::dark());
    let (view, cx) = app.add_window_view(|_, cx| TerminalView::new(here.clone(), None, cx));
    cx.simulate_resize(size(px(840.), px(470.)));
    until(|| {
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert_eq!(v.error, None);
            v.cursor.is_some()
        })
    });
    let pane =
        tmux::run(&["list-panes", "-a", "-F", "#{pane_id}", "-f", "#{m:mallee-shell-*,#{session_name}}"]).unwrap();
    let id = pane.trim();
    assert!(id.starts_with('%') && !id.contains('\n'));
    let dims = || tmux::run(&["display", "-p", "-t", id, "#{pane_width} #{pane_height}"]).unwrap();
    until(|| dims().ends_with(" 21\n"));
    cx.simulate_keystrokes("p w d enter");
    until(|| {
        cx.run_until_parked();
        view.read_with(cx, |v, _| printed(v, &root))
    });
    cx.simulate_resize(size(px(640.), px(330.)));
    until(|| dims().ends_with(" 14\n"));
    cx.simulate_keystrokes("s l e e p space 2 0 enter");
    until(|| tmux::run(&["display", "-p", "-t", id, "#{pane_current_command}"]).unwrap().trim() == "sleep");
    cx.simulate_keystrokes("ctrl-c e c h o space 9 8 7 enter");
    until(|| {
        cx.run_until_parked();
        view.read_with(cx, |v, _| printed(v, "987"))
    });
    // Off macOS a shell keeps ctrl-w and ctrl-q: neither closes the tab nor quits.
    let window_keys = Rc::new(Cell::new(0));
    cx.update(|_, cx| {
        cx.bind_keys(crate::bindings(false));
        let n = window_keys.clone();
        cx.on_action(move |_: &crate::Close, _| n.set(n.get() + 1));
        let n = window_keys.clone();
        cx.on_action(move |_: &crate::Quit, _| n.set(n.get() + 1));
    });
    cx.simulate_keystrokes("ctrl-q e c h o space a b ctrl-w x y enter");
    until(|| {
        cx.run_until_parked();
        view.read_with(cx, |v, _| printed(v, "xy"))
    });
    assert_eq!(window_keys.get(), 0);
    if !cfg!(target_os = "macos") {
        cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("echo pas''ted".into())));
        cx.simulate_keystrokes("ctrl-shift-v enter");
        until(|| {
            cx.run_until_parked();
            view.read_with(cx, |v, _| printed(v, "pasted"))
        });
    }
    tmux::run(&["respawn-pane", "-k", "-t", id, "cat"]).unwrap();
    cx.simulate_keystrokes("w r o n g enter");
    until(|| {
        cx.run_until_parked();
        view.read_with(cx, |v, _| v.error.is_some())
    });
    assert!(!tmux::run(&["capture-pane", "-p", "-t", id]).unwrap().contains("wrong"));
    assert_eq!(tmux::run(&["display", "-p", "-t", id, "#{pane_dead}"]).unwrap(), "0\n");
    // A terminal that no longer takes input leaves ctrl-w to the window.
    cx.simulate_keystrokes("ctrl-w");
    assert_eq!(window_keys.get(), 1);
    // A shell that ended is not one that was replaced: its last screen is read and its pane closed.
    let mut shell = ShellPane::open(&here).unwrap();
    shell.send(b"echo 654; exit\n").unwrap();
    until(|| shell.read().unwrap().is_some_and(|s| s.ended && s.text.contains("654")));
    drop(shell);
    let left = tmux::run(&["list-panes", "-a", "-F", "#{pane_dead}", "-f", "#{m:mallee-shell-*,#{session_name}}"]);
    assert_eq!(left.unwrap(), "0\n");
}
