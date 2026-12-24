//! The phone's key can run nothing but mallee: its line in `authorized_keys` as sshd runs it, whatever was asked.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// What stands in `command="…"`, its quotes as the shell gets them.
const FORCED: &str = r#"exec env "PATH=$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH" mallee connect --phone"#;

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
    // Over an older line sshd starts just what was asked. A shell called sshd stands in for it.
    let sshd = home.join("sshd");
    let which = Command::new("sh").args(["-c", "command -v sh"]).output().unwrap();
    std::os::unix::fs::symlink(String::from_utf8(which.stdout).unwrap().trim(), &sshd).unwrap();
    let from = |parent: &Path, asked: Option<&str>, ssh: bool| {
        let mut run = Command::new(parent);
        // not its last command, so that it stays the parent
        run.args(["-c", r#"sh -c "$GOOD"; :"#]).current_dir(&home).env_clear().env("PATH", std::env::var_os("PATH").unwrap()).env("HOME", &home)
            .env("MALLEE_MUX_TMUX_SOCKET", home.join("private.sock")).env("TMUX_TMPDIR", &home).env("GOOD", &good);
        if let Some(asked) = asked { run.env("SSH_ORIGINAL_COMMAND", asked); }
        if ssh { run.env("SSH_CONNECTION", "192.0.2.1 5 192.0.2.2 22"); }
        greeted(run).get("only_mallee").cloned()
    };
    assert_eq!(from(&sshd, None, true), Some(json!(false)));
    // a wrapper chose it, or cleared what sshd says, or something else let the phone in: not known, so not said
    assert_eq!(from(&sshd, Some("mallee"), true), None);
    assert_eq!(from(&sshd, None, false), None);
    assert_eq!(from(Path::new("sh"), None, true), None);
}

/// A text of the app, as it stands in its source.
fn swift(source: &'static str, name: &str) -> &'static str {
    let from = source.split_once(&format!("static let {name} = #\"")).unwrap().1;
    from.split_once("\"#\n").unwrap().0
}

/// The command the phone shows to paste: it replaces the lines of its own key and nothing else, or changes nothing.
#[test]
fn the_line_to_paste_locks_nobody_out() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let connect = include_str!("../ios/Mallee/Connect.swift");
    let only = swift(include_str!("../ios/Mallee/Machine.swift"), "only");
    assert_eq!(only, format!("restrict,command=\"{}\" ", FORCED.replace('"', "\\\"")), "the key's line is the one tested above");
    let (key, other) = ("AAAAC3NzaC1lZDI1NTE5AAAAIPhone", "AAAAC3NzaC1lZDI1NTE5AAAAIOther");
    let line = format!("{only}ssh-ed25519 {key} mallee-iphone");
    let (replace, others) = (swift(connect, "replace"), swift(connect, "others"));
    // single quotes hold in every login shell but for these
    for text in [replace, others, line.as_str()] { assert!(!text.contains(['\'', '!', '\n']) && !text.contains("\\\\"), "{text}"); }
    let paste = format!("sh -c '{replace}' mallee '{line}' '{others}'");

    let theirs = [
        format!("# ssh-ed25519 {key} a comment"), format!("ssh-ed25519 {other} {key}"), String::new(),
        format!("command=\"echo ssh-ed25519 {key} x\" ssh-ed25519 {other} me"), "  ssh-rsa AAAA two  spaces\t".into(), format!("ssh-ed25519 {key}X near"),
    ].map(String::into_bytes);
    let ours = [
        format!("restrict ssh-ed25519 {key} mallee-iphone"), format!("ssh-ed25519 {key}"), format!(" ssh-ed25519 {key}\r"),
        format!("\trestrict\tssh-ed25519 {key} old"), line.clone(),
    ].map(String::into_bytes);
    // mixed, with a byte that is no UTF-8, and without a last line end
    let mut before: Vec<Vec<u8>> = ours.iter().zip(&theirs).flat_map(|(o, t)| [o.clone(), t.clone()]).collect();
    before.extend([b"ssh-rsa BBBB \xff\xfe".to_vec(), theirs[5].clone()]);
    let mut after = theirs[..5].to_vec();
    after.extend([b"ssh-rsa BBBB \xff\xfe".to_vec(), theirs[5].clone(), line.clone().into_bytes(), Vec::new()]);
    let (before, after) = (before.join(&b'\n'), after.join(&b'\n'));

    let home = || {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.path().join(".ssh")).unwrap();
        home
    };
    let names = |home: &Path| {
        let mut all: Vec<String> = std::fs::read_dir(home.join(".ssh")).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    };
    let run = |home: &Path| sh(home, &paste, None).output().unwrap();

    let there = home();
    let file = there.path().join(".ssh/authorized_keys");
    std::fs::write(&file, &before).unwrap();
    // again changes nothing more, and keeps no second copy
    for _ in 0..2 {
        let out = run(there.path());
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&std::fs::read(&file).unwrap()), String::from_utf8_lossy(&after));
        assert_eq!(std::fs::read(&file).unwrap(), after);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        let all = names(there.path());
        assert!(all.len() == 2 && all[1].starts_with("authorized_keys.old-"), "{all:?}");
        assert_eq!(std::fs::read(there.path().join(".ssh").join(&all[1])).unwrap(), before);
    }
    let new = home();
    assert!(run(new.path()).status.success());
    assert_eq!(std::fs::read(new.path().join(".ssh/authorized_keys")).unwrap(), format!("{line}\n").into_bytes());
    assert_eq!(names(new.path()), ["authorized_keys"]);

    // a limit the person put on the key is never dropped: left as it is, and the line shown
    for limit in ["from=\"100.64.0.0/10\",restrict", "restrict,expiry-time=\"20370101\"", "restrict,command=\"mine \\\"a b\\\"\"", "no-pty"] {
        let own = home();
        let file = own.path().join(".ssh/authorized_keys");
        let was = [before.as_slice(), format!("\n{limit} ssh-ed25519 {key} mallee-iphone\n").as_bytes()].concat();
        std::fs::write(&file, &was).unwrap();
        let out = run(own.path());
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains("limits of its own") && said.contains(&line), "{limit}: {said}");
        assert_eq!(std::fs::read(&file).unwrap(), was, "{limit}");
        assert_eq!(names(own.path()), ["authorized_keys"], "{limit}");
    }

    // kept by something else: left as it is, and the line shown
    let link = home();
    std::fs::write(link.path().join("keys"), &before).unwrap();
    symlink(link.path().join("keys"), link.path().join(".ssh/authorized_keys")).unwrap();
    let managed = home();
    let by = [b"# Ansible managed by ops\n".as_slice(), before.as_slice()].concat();
    std::fs::write(managed.path().join(".ssh/authorized_keys"), &by).unwrap();
    for (home, was) in [(&link, &before), (&managed, &by)] {
        let out = run(home.path());
        assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains(&line));
        assert_eq!(&std::fs::read(home.path().join(".ssh/authorized_keys")).unwrap(), was);
        assert_eq!(names(home.path()), ["authorized_keys"]);
    }
    assert!(link.path().join(".ssh/authorized_keys").is_symlink());
}
