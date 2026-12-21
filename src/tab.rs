//! What a document tab is called, and which file it holds, the same in the terminal and the desktop.
use std::path::{Component, Path, PathBuf};

/// The path with `.` and `..` resolved by name, so one file opens one tab.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if matches!(out.components().next_back(), Some(Component::Normal(_))) => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// A file's or a diff's tab: the file's name, the whole path where it has none.
pub fn file_word(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// A shell's tab: the first one plain, the next ones numbered.
pub fn shell_word(n: u32) -> String {
    if n == 1 { "shell".into() } else { format!("shell {n}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_named_two_ways_is_one_path() {
        assert_eq!(normalize(Path::new("./src/a.rs")), Path::new("src/a.rs"));
        assert_eq!(normalize(Path::new("/repo/src/../src/store.rs")), Path::new("/repo/src/store.rs"));
        assert_eq!(normalize(Path::new("../a/./b/..")), Path::new("../a"));
    }

    #[test]
    fn tab_words() {
        assert_eq!(file_word(Path::new("src/store.rs")), "store.rs");
        assert_eq!(file_word(Path::new("/repo/src/..")), "/repo/src/..");
        assert_eq!((shell_word(1), shell_word(2)), ("shell".into(), "shell 2".into()));
    }
}
