#[path = "../src/no_tmux.rs"]
mod no_tmux;
use mallee::terminal::*;
use std::process::Command;

#[test]
fn private_terminal_lifecycle() {
    if std::env::var_os("MALLEE_TERMINAL_CHILD").is_none() {
        let dir = tempfile::Builder::new()
            .prefix("mt-")
            .tempdir_in("/tmp")
            .unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .env("MALLEE_TERMINAL_CHILD", "yes")
            .env("XDG_CONFIG_HOME", dir.path().canonicalize().unwrap())
            .env("HOME", dir.path())
            .env("SHELL", "/bin/sh")
            .env("TMUX_TMPDIR", dir.path())
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let folder = std::env::current_dir().unwrap();
    assert!(
        folder.starts_with(std::path::Path::new("/tmp").canonicalize().unwrap())
            && mallee::config_file("web").starts_with(&folder)
    );
    let tab = new_tab(&folder).unwrap();
    struct Cleanup<'a>(&'a std::path::Path, &'a str);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = terminate(self.0, self.1);
        }
    }
    let _cleanup = Cleanup(&folder, &tab.id);
    let pid = || {
        let args = attach(&folder, &tab.id).unwrap();
        let output = Command::new("tmux")
            .args(&args[..5])
            .args([
                "display-message",
                "-p",
                "-t",
                &format!("=tab-{}:", tab.id),
                "#{pane_pid}",
            ])
            .output()
            .unwrap();
        assert!(output.status.success());
        output.stdout
    };
    let original = pid();
    assert!(
        String::from_utf8_lossy(&original)
            .trim()
            .parse::<u32>()
            .is_ok()
    );
    let mut clients = Vec::new();
    for _ in 0..2 {
        use portable_pty::{CommandBuilder, PtySize, native_pty_system};
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let mut c = CommandBuilder::new("tmux");
        c.args(attach(&folder, &tab.id).unwrap());
        c.env("TERM", "xterm-256color");
        let child = pair.slave.spawn_command(c).unwrap();
        let mut reader = pair.master.try_clone_reader().unwrap();
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut reader, &mut std::io::sink());
        });
        clients.push((pair, child));
    }
    std::thread::sleep(std::time::Duration::from_millis(250));
    let args = attach(&folder, &tab.id).unwrap();
    for (_, child) in &mut clients {
        assert!(child.try_wait().unwrap().is_none());
    }
    assert!(
        Command::new("tmux")
            .args(&args[..5])
            .args(["detach-client", "-s", &format!("=tab-{}", tab.id)])
            .status()
            .unwrap()
            .success()
    );
    for (_pair, mut child) in clients {
        for _ in 0..100 {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(child.try_wait().unwrap().is_some());
    }
    assert_eq!(original, pid());
    assert!(attach(folder.parent().unwrap(), &tab.id).is_err());
    interrupt(&folder, &tab.id).unwrap();
    terminate(&folder, &tab.id).unwrap();
    assert!(attach(&folder, &tab.id).is_err());
    assert!(list(&folder).unwrap().is_empty());
}
