//! The same command boundary as SSH, with the server side confined to a test folder.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;

#[test]
fn mapping_is_per_project_and_failed_checks_leave_the_working_path_alone() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let remote = dir.join("other's code $here");
    for folder in ["here", "unrelated"] {
        let repo = dir.join(folder);
        assert!(Command::new("git").args(["init", "-q"]).arg(&repo).status().unwrap().success());
        assert!(Command::new("git").current_dir(repo)
            .args(["-c", "user.name=Lab", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false",
                "commit", "-q", "--allow-empty", "-m", folder]).status().unwrap().success());
    }
    assert!(Command::new("git").current_dir(&dir).args(["clone", "-q", "here"]).arg(&remote).status().unwrap().success());
    let ssh = dir.join("ssh");
    std::fs::write(&ssh, r#"#!/bin/sh
while [ "$1" = "-o" ]; do shift 2; done
[ "$1" = fixture ] || exit 255
shift
if [ "$1" = -- ]; then shift; fi
exec sh -c "$*"
"#).unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o700)).unwrap();
    symlink(env!("CARGO_BIN_EXE_mallee"), dir.join("mallee")).unwrap();
    let machine = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_mallee")).arg("machine").args(args)
            .current_dir(dir.join("here")).env("HOME", &dir).env("XDG_CONFIG_HOME", dir.join("config"))
            .env("MALLEE_MUX_TMUX_SOCKET", dir.join("socket"))
            .env("PATH", format!("{}:{}", dir.display(), std::env::var("PATH").unwrap())).output().unwrap()
    };
    assert!(!machine(&["add", "lab", "offline"]).status.success());
    assert!(machine(&["list"]).stdout.is_empty());
    assert!(machine(&["add", "lab", "fixture"]).status.success());
    assert!(!machine(&["add", "lab", "fixture"]).status.success());
    let out = machine(&["map", "lab", "~/other's code $here"]);
    assert!(out.status.success(), "{out:?}");
    assert!(!machine(&["map", "lab", "~/not here"]).status.success());
    assert!(!machine(&["map", "lab", "~"]).status.success());
    let other = machine(&["map", "lab", "~/unrelated"]);
    assert!(!other.status.success() && String::from_utf8_lossy(&other.stderr).contains("No shared history"));
    assert!(machine(&["check", "lab"]).status.success());
    assert!(String::from_utf8(machine(&["list"]).stdout).unwrap().contains("~/other's code $here"));
    std::fs::rename(&remote, dir.join("moved")).unwrap();
    std::fs::rename(dir.join("unrelated"), &remote).unwrap();
    let stale = machine(&["check", "lab"]);
    assert!(!stale.status.success() && String::from_utf8_lossy(&stale.stderr).contains("No shared history"));
    assert!(machine(&["unmap", "lab"]).status.success());
    assert!(String::from_utf8(machine(&["list"]).stdout).unwrap().contains("~/here"));
}

#[test]
fn a_missing_worktree_does_not_execute_in_the_parent_process_directory() {
    let d = tempfile::tempdir().unwrap();
    let mut c = mallee::remote::command(d.path().join("missing").to_str().unwrap(), "pwd", &[]);
    assert!(c.output().is_err());
}
