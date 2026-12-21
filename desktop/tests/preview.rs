//! The two programs as built: only the preview's window needs WebKitGTK, and without it only that program fails.
#![cfg(target_os = "linux")]

use std::{fs, os::unix::fs::PermissionsExt, process::{Command, Output}};

const APP: &str = env!("CARGO_BIN_EXE_mallee-desktop");
const HELPER: &str = env!("CARGO_BIN_EXE_mallee-preview");
const WEBKIT: &[u8] = b"libwebkit2gtk-4.1.so.0";

fn names_webkit(program: &[u8]) -> bool {
    program.windows(WEBKIT.len()).any(|w| w == WEBKIT)
}

fn run(program: &str, url: &str) -> Output {
    Command::new(program).arg(url).output().unwrap()
}

#[test]
fn only_the_helper_links_webkit() {
    let libraries = Command::new("ldd").arg(APP).output().unwrap().stdout;
    let libraries = String::from_utf8(libraries).unwrap();
    assert!(libraries.contains("libc.so"), "{libraries}");
    assert!(!libraries.contains("webkit") && !libraries.contains("libgtk"), "{libraries}");
    assert!(names_webkit(&fs::read(HELPER).unwrap()));
}

#[test]
fn without_its_library_the_helper_ends_with_127() {
    // The helper asking for a library no system has.
    let mut program = fs::read(HELPER).unwrap();
    while let Some(at) = program.windows(WEBKIT.len()).position(|w| w == WEBKIT) {
        program[at + WEBKIT.len() - 1] = b'9';
    }
    let copy = std::env::temp_dir().join(format!("mallee-preview-unloadable-{}", std::process::id()));
    fs::write(&copy, program).unwrap();
    fs::set_permissions(&copy, fs::Permissions::from_mode(0o755)).unwrap();
    let ended = run(copy.to_str().unwrap(), "http://localhost:5173/");
    fs::remove_file(&copy).unwrap();
    let why = String::from_utf8_lossy(&ended.stderr);
    assert_eq!(ended.status.code(), Some(127), "{why}");
    assert!(why.contains("libwebkit2gtk-4.1.so.9"), "{why}");
}

#[test]
fn the_helper_takes_only_a_localhost_address() {
    for url in ["https://example.com/", "file:///etc/hosts", "http://localhost:5173@example.com/"] {
        assert_eq!(run(HELPER, url).status.code(), Some(2), "{url}");
    }
}
