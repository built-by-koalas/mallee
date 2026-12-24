//! Two mallees changing the kept lists at once: alone in this file, as it sets the environment.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use mallee::kept::{self, ListOptions, Sort};

#[test]
fn two_writers_lose_nothing_and_a_reader_never_sees_half_a_list() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this process, before anything else reads the environment.
    unsafe { std::env::set_var("XDG_CONFIG_HOME", dir.path()) };
    kept::set_value("sections", "first", Some("Release 0.3")).unwrap();
    kept::set("pinned", "first", true).unwrap();
    // One of them your own link to a file elsewhere.
    let (list, real) = (dir.path().join("mallee/pinned"), dir.path().join("pinned-elsewhere"));
    std::fs::rename(&list, &real).unwrap();
    std::os::unix::fs::symlink(&real, &list).unwrap();
    std::thread::scope(|s| {
        let writers = ["a", "b"].map(|who| s.spawn(move || for n in 0..150 {
            let id = format!("{who}{n}");
            kept::set_value("sections", &id, Some("Phone app")).unwrap();
            kept::set("pinned", &id, true).unwrap();
            ListOptions::change(|o| if who == "a" { o.time = n % 2 == 0 } else { o.sort = Sort::Manual }).unwrap();
        }));
        while !writers.iter().all(|w| w.is_finished()) {
            assert!(kept::values("sections").iter().any(|(id, _)| id == "first"), "read while it was being written");
            assert!(kept::ids("pinned").iter().any(|id| id == "first"), "read while it was being written");
        }
    });
    assert_eq!((kept::values("sections").len(), kept::ids("pinned").len()), (301, 301));
    assert_eq!(ListOptions::read(), ListOptions { sort: Sort::Manual, time: false, ..Default::default() });
    assert!(list.is_symlink() && real.is_file());
    // A list that can't be read is left as it is, not begun again.
    std::fs::write(dir.path().join("mallee/muted"), [b'a', b'\n', 0xff]).unwrap();
    assert!(kept::set("muted", "b", true).is_err());
    assert_eq!(std::fs::read(dir.path().join("mallee/muted")).unwrap(), [b'a', b'\n', 0xff]);
}
