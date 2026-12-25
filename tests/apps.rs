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

#[test]
fn autonomous_step_is_exclusive_recoverable_and_stoppable() {
    use serde_json::{Value, json};
    use std::{fs, os::unix::fs::PermissionsExt, time::Duration};
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_mallee"))
            .current_dir(root)
            .env("HOME", root)
            .env("XDG_CONFIG_HOME", root)
            .env("PATH", root)
            .arg("apps")
            .args(args)
            .output()
            .unwrap()
    };
    let call = |args: &[&str]| -> Value {
        let out = cli(args);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let provider = root.join("claude");
    fs::write(
        &provider,
        r#"#!/bin/sh
case " $* " in *" --model test-model "*) ;; *) exit 7;; esac
echo call >> "$HOME/calls"
if [ ! -f "$HOME/ready" ]; then exit 1; fi
echo '{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"unfinished "}}}'
echo $$ > "$HOME/pid"
exec /bin/sleep 20
"#,
    )
    .unwrap();
    fs::set_permissions(&provider, fs::Permissions::from_mode(0o700)).unwrap();
    let source = include_str!("../examples/apps/brief/mallee.toml")
        .replace("\"worker\"", "\"claude\", model=\"test-model\"");
    fs::write(root.join("mallee.toml"), &source).unwrap();
    assert!(!cli(&["install", ".", "--grant"]).status.success());
    fs::write(
        root.join("mallee.toml"),
        source.replace("\"factories\"", "\"factories\",\"claude\""),
    )
    .unwrap();
    assert!(!cli(&["install", "."]).status.success());
    call(&["install", ".", "--grant"]);
    call(&[
        "act",
        "brief",
        r#"{"op":"create","id":"a","title":"Meeting","fields":{}}"#,
    ]);
    let stamp = call(&["preview", "brief", "a", "summarize"]);
    let request=json!({"op":"start","id":"a","factory":"summarize","stamp":stamp["stamp"],"request":"first"}).to_string();
    let start = call(&["act", "brief", &request]);
    let run = start["records"][0]["runs"][0]["run"]["id"]
        .as_str()
        .unwrap();
    let job = || call(&["read", "brief"])["records"][0]["runs"][0].clone();
    let until = |ok: &dyn Fn() -> bool| {
        for _ in 0..100 {
            if ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("timed out: {:?}", job())
    };
    until(&|| job()["events"].to_string().contains("Agent failed"));
    call(&["act", "brief", &request]);
    let forged = json!({"op":"submit","id":"a","run":run,"revision":2,"output":"Source: invented"});
    assert!(!cli(&["act", "brief", &forged.to_string()]).status.success());
    fs::write(root.join("ready"), "").unwrap();
    std::thread::scope(|scope| {
        let resumed = scope.spawn(|| cli(&["resume", "brief", run]));
        let view = || call(&["view", "brief"])["rows"][0]["history"][0]["live"].clone();
        until(&|| root.join("pid").exists() && view() == "unfinished ");
        assert!(!cli(&["resume", "brief", run]).status.success());
        call(&[
            "act",
            "brief",
            &json!({"op":"stop","id":"a","run":run}).to_string(),
        ]);
        assert!(!resumed.join().unwrap().status.success());
        assert!(view().is_null());
    });
    assert_eq!(
        fs::read_to_string(root.join("calls")).unwrap(),
        "call\ncall\n"
    );
    assert_eq!(job()["run"]["state"]["kind"], "stopped");
    assert_eq!(job()["artifacts"], json!([]));
}
