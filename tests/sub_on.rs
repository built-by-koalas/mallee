//! `mallee sub start --on <machine>` end to end: ssh is a stand-in that runs the line in another home,
//! and the agent there is a script that writes down where it ran.
mod lab;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

fn script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir)
        .args(["-c", "user.name=Lab", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"])
        .args(args).output().unwrap();
    assert!(out.status.success(), "{args:?} {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

#[test]
fn a_sub_on_a_machine_works_in_that_machines_checkout_and_leaves_nothing_here() {
    let temp = lab::Lab::new();
    let dir = temp.path().canonicalize().unwrap();
    let (mac, lab, bin) = (dir.join("mac"), dir.join("lab"), dir.join("bin"));
    for d in [mac.join("src/garden"), lab.join(".local/bin"), bin.clone()] { std::fs::create_dir_all(d).unwrap(); }
    let main = mac.join("src/garden");
    git(&main, &["init", "-q", "-b", "main"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
    // started from a linked checkout, whose folder only this machine has
    let linked = mac.join("src/garden.pemba");
    git(&main, &["worktree", "add", "-q", "-b", "side", linked.to_str().unwrap()]);
    // a commit on a branch no origin has
    git(&linked, &["commit", "-q", "--allow-empty", "-m", "unpushed"]);
    let unpushed = git(&linked, &["rev-parse", "HEAD"]);
    git(&linked, &["branch", "topic"]);
    git(&linked, &["reset", "-q", "--hard", "main"]);

    script(&bin.join("ssh"), &format!(r#"#!/bin/sh
while :; do case "$1" in -o) shift 2 ;; -t|-T) shift ;; *) break ;; esac; done
[ "$1" = fixture ] || {{ echo "$1" >> "{0}/strays"; exit 255; }}
shift
[ "$1" = -- ] && shift
export HOME="{1}" XDG_CONFIG_HOME="{1}/.config" SHELL=/bin/sh
cd "$HOME" && exec sh -c "$*"
"#, dir.display(), lab.display()));
    std::fs::write(lab.join(".profile"), "PATH=\"$HOME/.local/bin:$PATH\"\n").unwrap();
    symlink(env!("CARGO_BIN_EXE_mallee"), lab.join(".local/bin/mallee")).unwrap();
    script(&lab.join(".local/bin/claude"), "#!/bin/sh\n(pwd; git rev-parse HEAD; git branch --show-current; while [ $# -gt 1 ]; do [ \"$1\" = --session-id ] && echo \"$2\"; shift; done) > \"$HOME/ran.tmp\"\nmv \"$HOME/ran.tmp\" \"$HOME/ran\"\necho ready\nexec sleep 60\n");
    script(&bin.join("claude"), "#!/bin/sh\nexit 1\n");

    let mallee = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_mallee")).args(args).current_dir(&linked)
            .env("HOME", &mac).env("XDG_CONFIG_HOME", mac.join(".config")).env("SHELL", "/bin/sh")
            .env("MALLEE_MUX_TMUX_SOCKET", dir.join("mux")).env("TMUX_TMPDIR", &dir)
            .env_remove("TMUX").env_remove("TMUX_PANE")
            .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap())).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
    };
    mallee(&["machine", "add", "lab", "fixture"]);
    // another machine mallee knows, which this has nothing to do with
    let known = mac.join(".config/mallee/runtimes.json");
    let mut machines: serde_json::Value = serde_json::from_slice(&std::fs::read(&known).unwrap()).unwrap();
    machines.as_array_mut().unwrap().push(serde_json::json!({"name": "other", "ssh": "elsewhere"}));
    std::fs::write(&known, machines.to_string()).unwrap();

    let before = (git(&main, &["worktree", "list"]), git(&main, &["branch"]));
    let ran = |branch: &str| {
        mallee(&["sub", "start", "claude", "--worktree", branch, "--on", "lab", "say hi"]);
        let said = std::fs::read_to_string(lab.join("ran")).unwrap();
        std::fs::remove_file(lab.join("ran")).unwrap();
        let mut said: Vec<_> = said.lines().map(str::to_owned).collect();
        // The session it was given there is kept here, to be taken up again by.
        let own = said.remove(3);
        let kept = Command::new("tmux").arg("-S").arg(dir.join("mux")).args(["list-panes", "-a", "-F", "#{@mallee_own}"]).output().unwrap();
        assert!(own.len() == 36 && String::from_utf8(kept.stdout).unwrap().lines().any(|l| l == own), "{own}");
        said
    };
    let at = |name: &str| lab.join("src").join(name).to_string_lossy().into_owned();
    // no checkout there yet: made, and the branch only this machine has reaches it
    assert_eq!(ran("topic"), [at("garden.topic"), unpushed, "topic".into()]);
    assert_eq!(git(&lab.join("src/garden"), &["branch", "--show-current"]), "main");
    assert_eq!(std::fs::read_dir(lab.join("src")).unwrap().count(), 2, "only the checkout and its worktree");
    // the checkout there is used, and a branch new to both begins where the main checkout is
    assert_eq!(ran("fresh"), [at("garden.fresh"), git(&main, &["rev-parse", "HEAD"]), "fresh".into()]);
    // the worktree there is worked in again
    assert_eq!(ran("fresh")[0], at("garden.fresh"));
    assert_eq!((git(&main, &["worktree", "list"]), git(&main, &["branch"])), before, "nothing made here");
    assert!(!dir.join("strays").exists(), "only the named machine is reached");
}
