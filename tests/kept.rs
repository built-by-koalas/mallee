//! A delete that fails, in a data folder of its own: alone in this file, as it sets the environment.
use mallee::readers::Conversation;

#[test]
fn a_delete_that_fails_leaves_the_file_where_it_is() {
    let dir = std::env::temp_dir().join(format!("mallee-kept-{}", std::process::id()));
    // SAFETY: the only test in this process, before anything else reads the environment.
    unsafe { std::env::set_var("XDG_DATA_HOME", dir.join("data")) };
    std::fs::create_dir_all(&dir).unwrap();
    let thread = |name: String| {
        let file = dir.join(name);
        std::fs::write(&file, "{}").unwrap();
        Conversation { id: "t-1".into(), agent: "codex", file, ..Default::default() }
    };
    let deleted = dir.join("data/mallee/deleted/codex");
    // Where the file was can't be written down: with ".from" behind it the name is longer than a name can be.
    let long = thread(format!("t-1{}.jsonl", "x".repeat(244)));
    assert!(mallee::kept::delete(&long).is_err());
    assert!(long.file.exists() && std::fs::read_dir(&deleted).unwrap().next().is_none());
    let c = thread("t-1.jsonl".into());
    mallee::kept::delete(&c).unwrap();
    assert!(!c.file.exists() && deleted.join("t-1.jsonl").exists() && deleted.join("t-1.jsonl.from").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
