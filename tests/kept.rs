//! A delete that fails, in a data folder of its own: alone in this file, as it sets the environment.
use mallee::readers::Conversation;

#[test]
fn a_delete_that_fails_leaves_the_file_where_it_is() {
    let dir = std::env::temp_dir().join(format!("mallee-kept-{}", std::process::id()));
    // SAFETY: the only test in this process, before anything else reads the environment.
    unsafe { std::env::set_var("XDG_DATA_HOME", dir.join("data")) };
    // Where the file was can't be written down: a folder has that name.
    let from = dir.join("data/mallee/deleted/codex/t-1.jsonl.from");
    std::fs::create_dir_all(&from).unwrap();
    let file = dir.join("t-1.jsonl");
    std::fs::write(&file, "{}").unwrap();
    let c = Conversation { id: "t-1".into(), agent: "codex", file: file.clone(), ..Default::default() };
    assert!(mallee::kept::delete(&c).is_err());
    assert!(file.exists());
    std::fs::remove_dir(&from).unwrap();
    mallee::kept::delete(&c).unwrap();
    assert!(!file.exists() && from.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
