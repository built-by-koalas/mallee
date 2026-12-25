#[path = "../src/no_tmux.rs"]
mod no_tmux;
use std::process::Command;

#[test]
fn local_apps_install_and_reopen_without_a_repository() {
    let home = tempfile::tempdir().unwrap();
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/apps/notebook");
    let call = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_mallee"))
            .current_dir(home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .arg("apps").args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(call(&["inspect", sample]).contains("records"));
    assert_eq!(call(&["list"]).trim(), "[]");
    let installed = call(&["install", sample, "--grant"]);
    assert_eq!(call(&["list"]), installed);
    call(&["remove", "notebook"]);
    assert_eq!(call(&["list"]).trim(), "[]");
}
