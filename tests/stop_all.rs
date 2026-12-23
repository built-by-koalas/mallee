//! `mallee stop --work` and `mallee lift` as a person and an agent run them, each in a process of its own: with no agent there,
//! and nothing of the computer they run on in reach.
use std::path::Path;
use std::process::Command;

fn mallee(home: &Path, folder: &str, agent: bool, args: &[&str]) -> (bool, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_mallee"));
    c.args(args).current_dir(home.join(folder))
        .env("HOME", home).env("XDG_CONFIG_HOME", home.join("config")).env("XDG_DATA_HOME", home.join("data")).env("XDG_CACHE_HOME", home.join("cache"))
        .env("MALLEE_MUX_TMUX_SOCKET", home.join("mux")).env("TMUX_TMPDIR", home);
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
