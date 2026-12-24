//! `mallee stop --work` and `mallee lift` as a person and an agent run them, each in a process of its own: with no agent there,
//! and nothing of the computer they run on in reach.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use std::path::Path;
use std::process::Command;

/// Another machine: a home of its own here, and in place of ssh a script that runs what it is told in it.
#[test]
fn the_other_machines_are_stopped_and_lifted_with_this_one_and_each_that_was_not_is_named() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let write = |file: &str, words: &str| {
        use std::os::unix::fs::PermissionsExt;
        let file = home.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, words).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
    };
    std::fs::create_dir(home.join("shop")).unwrap();
    for args in [&["init", "-q"][..], &["-c", "user.name=Lab", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "first"]] {
        assert!(Command::new("git").args(args).current_dir(home.join("shop")).status().unwrap().success());
    }
    // box has the project, and garden has not; old's mallee writes down what it is told; far is not reached
    assert!(Command::new("git").args(["clone", "-q", "shop", "box/shop"]).current_dir(&home).status().unwrap().success());
    // moved's folder was said, and is gone; cut does what it is told, and is cut off before it can say so
    assert!(Command::new("git").args(["clone", "-q", "shop", "cut/shop"]).current_dir(&home).status().unwrap().success());
    write("config/mallee/machine-roots.json", &format!(r#"{{"{}/shop":{{"moved":"~/away/shop"}}}}"#, home.display()));
    for name in ["box", "garden", "moved", "cut"] {
        std::fs::create_dir_all(home.join(name).join(".local/bin")).unwrap();
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_mallee"), home.join(name).join(".local/bin/mallee")).unwrap();
    }
    assert!(Command::new("git").args(["clone", "-q", "shop", "old/shop"]).current_dir(&home).status().unwrap().success());
    write("old/.local/bin/mallee", "#!/bin/sh\necho \"$*\" >> \"$HOME/told\"\necho \"mallee: unknown argument $1\" >&2\nexit 1\n");
    write("away", "");
    write("bin/ssh", &format!(r#"#!/bin/sh
while [ "$1" = -o ] || [ "$1" = -T ]; do [ "$1" = -o ] && shift; shift; done
name=$1; shift
case "$1" in -O) exit 1 ;; --) shift ;; esac
if [ "$name" = far ] || {{ [ "$name" = box ] && [ -f "{0}/away" ]; }}; then echo "ssh: connect to host $name port 22: No route to host" >&2; exit 255; fi
export HOME="{0}/$name" XDG_CONFIG_HOME="{0}/$name/config" XDG_DATA_HOME="{0}/$name/data" XDG_CACHE_HOME="{0}/$name/cache" MALLEE_MUX_TMUX_SOCKET="{0}/$name/mux"
cd "$HOME"
sh -c "$*"; code=$?
case "$name $*" in "cut "*begin*) echo "Connection to cut closed by remote host." >&2; exit 255 ;; esac
exit $code
"#, home.display()));
    write("config/mallee/runtimes.json", r#"[{"name":"box","ssh":"box"},{"name":"cut","ssh":"cut"},{"name":"moved","ssh":"moved"},{"name":"far","ssh":"far"},{"name":"garden","ssh":"garden"},{"name":"old","ssh":"old"}]"#);
    let run = |args: &[&str]| mallee(&home, "shop", false, args);
    let stopped = |name: &str| std::fs::read_to_string(home.join(name).join("config/mallee/stopped.json")).is_ok_and(|all| all.contains("\"at\""));

    // not reached: named, and only this computer is stopped
    let said = run(&["stop", "--work"]);
    assert!(said.0 && ["shop is stopped.", "box was not stopped: ", "far was not stopped: ", "old was not stopped: Its mallee is older"].iter().all(|s| said.1.contains(s)), "{said:?}");
    assert!(!said.1.contains("garden") && !stopped("box"), "the project isn't there: {said:?}");
    assert!(["moved was not stopped: ", "~/away/shop", "Nobody can say whether cut is stopped: "].iter().all(|s| said.1.contains(s)) && stopped("cut"), "{said:?}");
    std::fs::remove_file(home.join("away")).unwrap();
    let said = run(&["stop", "--work"]);
    assert!(said.0 && said.1.contains("box is stopped too.\n") && stopped("box") && !stopped("garden"), "{said:?}");
    // everything: also where this project isn't
    let said = run(&["stop", "--work", "--everywhere"]);
    assert!(said.0 && said.1.contains("garden is stopped too.") && stopped("garden"), "{said:?}");
    // nobody was told to stop in the words that end every agent there
    let told = std::fs::read_to_string(home.join("old/told")).unwrap();
    assert!(told.lines().count() == 3 && told.lines().all(|l| l.starts_with("halt begin")), "{told}");

    // lifted here while one isn't reached: it is named, and the same words lift it there later
    write("away", "");
    let said = run(&["lift", "--everywhere"]);
    assert!(said.0 && ["Lifted.", "If box is stopped, it still is: ", "garden was lifted too."].iter().all(|s| said.1.contains(s)) && !said.1.contains("old"), "{said:?}");
    std::fs::remove_file(home.join("away")).unwrap();
    // an agent lifts it nowhere, in none of the words
    for args in [&["lift", "--everywhere"][..], &["halt", "lift", "--everywhere"]] {
        let said = mallee(&home, "shop", true, args);
        assert!(!said.0 && said.1.contains("Only the person"), "{said:?}");
    }
    let said = run(&["lift", "--everywhere"]);
    assert!(said.0 && said.1.contains("box was lifted too.") && stopped("box"), "its project is stopped for itself still: {said:?}");
    let said = run(&["lift"]);
    assert!(said.0 && said.1.contains("box was lifted too.") && !stopped("box"), "{said:?}");
    let said = run(&["lift"]);
    assert!(!said.0 && said.1.contains("Nothing is stopped here."), "{said:?}");
}

fn mallee(home: &Path, folder: &str, agent: bool, args: &[&str]) -> (bool, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_mallee"));
    c.args(args).current_dir(home.join(folder))
        .env("HOME", home).env("XDG_CONFIG_HOME", home.join("config")).env("XDG_DATA_HOME", home.join("data")).env("XDG_CACHE_HOME", home.join("cache"))
        .env("MALLEE_MUX_TMUX_SOCKET", home.join("mux")).env("TMUX_TMPDIR", home)
        // (a test's own ssh)
        .env("PATH", format!("{}:{}", home.join("bin").display(), std::env::var("PATH").unwrap()));
    for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX", "MALLEE_REVIEW_AGENT"] { c.env_remove(var); }
    if agent { c.env("MALLEE_REVIEW_AGENT", "1"); }
    let out = c.output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
}

#[test]
fn a_stop_outlasts_its_command_and_only_a_person_lifts_it() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    for name in ["shop", "garden"] {
        std::fs::create_dir(home.join(name)).unwrap();
        assert!(Command::new("git").args(["init", "-q"]).current_dir(home.join(name)).status().unwrap().success());
    }
    let run = |folder: &str, args: &[&str]| mallee(&home, folder, false, args);
    let refused = |said: (bool, String), why: &str| assert!(!said.0 && said.1.contains(why), "{why}: {said:?}");

    // a slip in the word ends nobody, and stops nothing
    for slip in [&["stop", "--wrok"][..], &["stop", "--everywhere"], &["stop", "--work", "shop"]] { refused(run("shop", slip), "Nothing was stopped."); }
    refused(run("shop", &["lift"]), "Nothing is stopped here.");

    let said = run("shop", &["stop", "--work"]);
    assert!(said.0 && said.1.contains("shop is stopped."), "{said:?}");
    // another project isn't, and an agent there is refused, whatever it adds
    refused(run("garden", &["lift"]), "Nothing is stopped here.");
    for args in [&["lift"][..], &["lift", "--everywhere"]] { refused(mallee(&home, "shop", true, args), "Only the person"); }
    // nor may one start a helper there meanwhile
    refused(mallee(&home, "shop", true, &["sub", "start", "claude", "paint the gate"]), "All agents are stopped, by the person.");
    let said = run("shop", &["lift"]);
    assert!(said.0 && said.1.contains("Lifted."), "{said:?}");
    refused(run("shop", &["lift"]), "Nothing is stopped here.");

    // everything is lifted as everything
    assert!(run("shop", &["stop", "--everywhere", "--work"]).0);
    refused(run("garden", &["lift"]), "mallee lift --everywhere");
    assert!(run("garden", &["lift", "--everywhere"]).0);
    refused(run("shop", &["lift"]), "Nothing is stopped here.");
}
