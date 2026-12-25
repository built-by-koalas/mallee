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
            .arg("apps")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(call(&["inspect", sample]).contains("records"));
    assert_eq!(call(&["list"]).trim(), "[]");
    let installed = call(&["install", sample, "--grant"]);
    assert_eq!(call(&["list"]), installed);
    call(&["remove", "notebook"]);
    assert_eq!(call(&["list"]).trim(), "[]");
}

#[test]
fn worker_returns_to_the_same_record_after_a_failed_check() {
    use serde_json::{Value, json};
    let home = tempfile::tempdir().unwrap();
    let call = |args: &[&str]| -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_mallee"))
            .current_dir(home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .arg("apps")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    call(&[
        "install",
        concat!(env!("CARGO_MANIFEST_DIR"), "/examples/apps/brief"),
        "--grant",
    ]);
    let act = |v: Value| call(&["act", "brief", &v.to_string()]);
    act(json!({"op":"create","id":"a","title":"Notes","fields":{"notes":"Meeting minutes"}}));
    let preview = call(&["preview", "brief", "a", "summarize"]);
    let started = act(
        json!({"op":"start","id":"a","factory":"summarize","stamp":preview["stamp"],"request":"r1"}),
    );
    let run = &started["records"][0]["runs"][0]["run"]["id"];
    let submit = |revision: u32, output: &str| {
        act(json!({"op":"submit","id":"a","run":run,"revision":revision,"output":output}))
    };
    let failed = submit(1, "No citation");
    assert_eq!(failed["records"][0]["runs"][0]["run"]["returns_used"], 1);
    submit(2, "Source: Meeting minutes");
    let saved = call(&["read", "brief"]);
    let job = &saved["records"][0]["runs"][0];
    assert_eq!(job["run"]["state"]["kind"], "needs_you");
    assert_eq!(
        job["run"]["ask"]["pieces"][0]["text"],
        "Source: Meeting minutes"
    );
    assert_eq!(job["artifacts"].as_array().unwrap().len(), 2);
}
