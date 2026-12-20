use super::*;
use gpui::{TestAppContext, size};
use mallee::tmux;
use std::{env, process::Command, thread, time::Instant};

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

fn until(mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(5), "timed out waiting for the private terminal");
        thread::sleep(Duration::from_millis(20));
    }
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
        view.read_with(cx, |v, _| v.rows.iter().any(|row| row.text == root))
    });
    cx.simulate_resize(size(px(640.), px(330.)));
    until(|| dims().ends_with(" 14\n"));
    cx.simulate_keystrokes("s l e e p space 2 0 enter");
    until(|| tmux::run(&["display", "-p", "-t", id, "#{pane_current_command}"]).unwrap().trim() == "sleep");
    cx.simulate_keystrokes("ctrl-c e c h o space 9 8 7 enter");
    until(|| {
        cx.run_until_parked();
        view.read_with(cx, |v, _| v.rows.iter().any(|row| row.text == "987"))
    });
    tmux::run(&["respawn-pane", "-k", "-t", id, "cat"]).unwrap();
    cx.simulate_keystrokes("w r o n g enter");
    until(|| {
        cx.run_until_parked();
        view.read_with(cx, |v, _| v.error.is_some())
    });
    assert!(!tmux::run(&["capture-pane", "-p", "-t", id]).unwrap().contains("wrong"));
    assert_eq!(tmux::run(&["display", "-p", "-t", id, "#{pane_dead}"]).unwrap(), "0\n");
}
