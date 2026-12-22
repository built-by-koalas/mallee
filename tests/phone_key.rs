//! The phone's key can run nothing but mallee: its line in `authorized_keys` as sshd runs it, whatever was asked.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// What stands in `command="…"`, its quotes as the shell gets them.
const FORCED: &str = r#"exec env "PATH=$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH" mallee connect --koala --sessions --phone"#;

/// The phone's request, as `Machine.command` in ios/Mallee/Machine.swift writes it.
fn phone(cd: &str, dir: &str) -> String {
    format!(r#"exec sh -c 'export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; dir=$(printf %s "$1" | base64 -d) || exit 1; cd -- {cd} || exit 1; exec mallee connect --koala --sessions' mallee {}"#,
        STANDARD.encode(dir))
}

fn sh(home: &Path, line: &str, asked: Option<&str>) -> Command {
    let mut run = Command::new("sh");
    run.args(["-c", line]).current_dir(home).env_clear().env("PATH", std::env::var_os("PATH").unwrap()).env("HOME", home)
        .env("MALLEE_MUX_TMUX_SOCKET", home.join("private.sock")).env("TMUX_TMPDIR", home);
    if let Some(asked) = asked { run.env("SSH_ORIGINAL_COMMAND", asked); }
    run
}

/// Its first line.
fn greeted(mut run: Command) -> Value {
    let mut child = run.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || for line in BufReader::new(out).lines().map_while(Result::ok) { if tx.send(line).is_err() { break } });
    let hello = rx.recv_timeout(Duration::from_secs(20));
    drop(child.stdin.take());
    if hello.is_err() { let _ = child.kill(); }
    let _ = child.wait();
    serde_json::from_str(&hello.expect("no greeting")).unwrap()
}

#[test]
fn the_phones_key_runs_mallee_and_nothing_else() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    for dir in [".config/mallee", ".local/bin", "my repo"] { std::fs::create_dir_all(home.join(dir)).unwrap(); }
    std::fs::write(home.join(".config/mallee/hooks-off"), "").unwrap();
    // found first, as on a machine where it is installed
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_mallee"), home.join(".local/bin/mallee")).unwrap();
    assert!(Command::new("git").args(["init", "-q"]).arg(home.join("my repo")).status().unwrap().success());

    let mark = home.join("ran");
    let touch = format!("touch '{}'", mark.display());
    let good = phone(r#""$HOME$dir""#, "/my repo");
    let refused = |asked: Option<&str>| -> Output {
        let out = sh(&home, FORCED, asked).stdin(Stdio::null()).output().unwrap();
        assert!(!out.status.success(), "{asked:?}");
        assert!(out.stdout.is_empty(), "{asked:?}");
        assert!(!mark.exists(), "ran: {asked:?}");
        out
    };
    // a command, a shell, a file transfer, another mallee, and the phone's own request with more around or in it
    let foreign = [
        touch.clone(), "/usr/libexec/sftp-server".into(), "internal-sftp".into(), "scp -t .".into(), "mallee stop".into(), String::new(),
        "mallee connect --koala --sessions".into(),
        format!("{good}; {touch}"), format!("{good}\n{touch}"), format!("{good} $({touch})"), format!("{touch}; {good}"),
        good.replace("exec mallee connect", &format!("{touch}; exec mallee connect")),
        phone(r#""$HOME$dir""#, "my repo"), phone(r#""$dir""#, "/tmp\n/"),
    ];
    for asked in foreign.iter().map(|a| Some(a.as_str())).chain([None]) {
        let out = refused(asked);
        assert!(String::from_utf8_lossy(&out.stderr).contains("This key can only run mallee."), "{asked:?}");
    }
    // the folder is a name and never a command; one that isn't there is said in the word the phone knows
    for dir in [format!("/$({touch})"), format!("/`{touch}`"), format!("/x; {touch}"), "/nowhere".into()] {
        let out = refused(Some(&phone(r#""$HOME$dir""#, &dir)));
        assert!(String::from_utf8_lossy(&out.stderr).contains("cd:"), "{dir}");
    }

    // what the phone asks for works, over its own line and over an older one, and it is told which that is
    for asked in [good.clone(), phone(r#""$dir""#, home.join("my repo").to_str().unwrap()), phone(r#""$dir""#, "./my repo")] {
        let hello = greeted(sh(&home, FORCED, Some(&asked)));
        assert_eq!((&hello["connect"], &hello["sessions"], &hello["only_mallee"]), (&json!(1), &json!(true), &json!(true)), "{asked}");
    }
    assert_eq!(greeted(sh(&home, &good, None))["only_mallee"], false);
    // some other wrapper chose it: not known, so not said
    assert_eq!(greeted(sh(&home, &good, Some("mallee"))).get("only_mallee"), None);
}
