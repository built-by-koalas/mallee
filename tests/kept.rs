//! A delete that fails, in folders of its own and with no agent anywhere: alone in this file, as it sets the environment.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use mallee::readers::Conversation;

#[test]
fn a_delete_that_fails_leaves_the_file_where_it_is() {
    let dir = std::env::temp_dir().join(format!("mallee-kept-{}", std::process::id()));
    // SAFETY: the only test in this process, before anything else reads the environment.
    for (name, to) in [("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"), ("XDG_CACHE_HOME", "cache"), ("MALLEE_MUX_TMUX_SOCKET", "mux")] {
        unsafe { std::env::set_var(name, dir.join(to)) };
    }
    std::fs::create_dir_all(&dir).unwrap();
    let thread = |name: String| {
        let file = dir.join(name);
        std::fs::write(&file, "{}").unwrap();
        Conversation { id: "t-1".into(), agent: "codex", file, ..Default::default() }
    };
    let deleted = dir.join("data/mallee/deleted/codex");
    // Where the file was can't be written down: with ".from" behind it the name is longer than a name can be.
    let long = thread(format!("t-1{}.jsonl", "x".repeat(244)));
    let why = mallee::kept::delete(&long, &mallee::kept::written(&long).unwrap()).unwrap_err();
    assert_ne!(why, mallee::kept::CHANGED);
    assert!(long.file.exists() && std::fs::read_dir(&deleted).unwrap().next().is_none());
    let c = thread("t-1.jsonl".into());
    // written to since it was asked about: it stays, with what came
    let seen = mallee::kept::written(&c).unwrap();
    std::fs::write(&c.file, "{}\n{}").unwrap();
    assert_eq!(mallee::kept::delete(&c, &seen).unwrap_err(), mallee::kept::CHANGED);
    assert!(std::fs::read_to_string(&c.file).unwrap() == "{}\n{}" && std::fs::read_dir(&deleted).unwrap().next().is_none());
    let to = mallee::kept::delete(&c, &mallee::kept::written(&c).unwrap()).unwrap();
    assert_eq!(to, deleted.join("t-1.jsonl"));
    assert!(!c.file.exists() && deleted.join("t-1.jsonl").exists() && deleted.join("t-1.jsonl.from").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
