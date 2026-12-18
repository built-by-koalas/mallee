//! A place is a folder here (`/Users/…`), or `<machine>:<folder there>` (`fedora:/home/mallee/src/shop`):
//! what is done in it is done here, or there over the machine's protocol (mallee-machines), mallee to mallee.

#[path = "machine.rs"]
pub mod machine;
use std::process::Command;

/// The machine a place is on (None: here) and its folder there.
pub fn split(place: &str) -> (Option<&str>, &str) {
    match place.split_once(':') {
        Some((m, dir)) if !m.is_empty() && !m.contains('/') && dir.starts_with('/') => (Some(m), dir),
        _ => (None, place),
    }
}

pub fn place(machine: &str, dir: &str) -> String {
    format!("{machine}:{dir}")
}

/// A word for a shell line, quoted.
pub fn quote(w: &str) -> String {
    format!("'{}'", w.replace('\'', r"'\''"))
}

/// What starts a command on the machine (`ssh … fedora`); empty for here, None for a machine not known.
pub fn prefix(machine: &str) -> Option<Vec<String>> {
    let m = machine::target(machine).ok()?;
    Some(m.at().prefix())
}

/// `program args…` run in a place: here in its folder, or there through the machine's prefix, in its folder,
/// with mallee's own folders on PATH (a login shell's PATH is not ssh's).
pub fn command(place: &str, program: &str, args: &[&str]) -> Command {
    match split(place) {
        (None, dir) => {
            let mut c = Command::new(program);
            c.args(args);
            if !dir.is_empty() { c.current_dir(dir); }
            c
        }
        (Some(m), dir) => {
            let prefix = prefix(m).unwrap_or_else(|| vec!["false".into()]);
            let line = shell_line(dir, program, args);
            let mut c = Command::new(&prefix[0]);
            c.args(&prefix[1..]).arg(line);
            c
        }
    }
}

/// What a command in a place prints, or nothing.
pub fn output(place: &str, program: &str, args: &[&str]) -> String {
    command(place, program, args).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

fn shell_line(dir: &str, program: &str, args: &[&str]) -> String {
    let words: Vec<String> = std::iter::once(program).chain(args.iter().copied()).map(quote).collect();
    format!("{}; cd {} || exit 1; exec {}", machine::PATH, quote(dir), words.join(" "))
}

#[test]
fn ssh_commands_require_the_exact_directory() {
    let dir = std::env::temp_dir().join(format!("Mallee's test {}", std::process::id()));
    let line = shell_line(dir.to_str().unwrap(), "printf", &["%s", "it's here"]);
    let run = || Command::new("sh").args(["-c", &line]).output().unwrap();
    let missing = run();
    assert!(!missing.status.success() && missing.stdout.is_empty());
    std::fs::create_dir(&dir).unwrap();
    let present = run();
    std::fs::remove_dir(&dir).unwrap();
    assert!(present.status.success());
    assert_eq!(present.stdout, b"it's here");
}
