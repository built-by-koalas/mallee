use super::*;
use rusqlite::Connection;

#[test]
fn checkpoints_bind_the_log_and_require_exact_lowercase_hex() {
    let d = tempfile::tempdir().unwrap();
    let checkpoint = "34069cedf4dd9d6e31117b04022e1f48e7146968d213c95303cade41d1c05e32";
    let request = |log, value| json!({"op":"read","log":log,"after":1,"checkpoint":value});
    let mut input = String::new();
    for log in ["a", "b"] {
        let append = json!({"op":"append","log":log,"id":"z","body":"AP8K"});
        input.push_str(&format!("{append}\n{}\n", request(log, json!(checkpoint))));
    }
    for bad in [
        Value::Null,
        json!(""),
        json!("0".repeat(63)),
        json!("0".repeat(65)),
        json!("g".repeat(64)),
        json!(checkpoint.to_uppercase()),
    ] {
        input.push_str(&format!("{}\n", request("a", bad)));
    }
    let replies = serve(d.path(), &input);
    assert_eq!(replies[1], json!({"op":"end","log":"a","seq":1}));
    assert_eq!(replies[3], json!({"op":"diverged"}));
    assert_eq!(replies[4..], vec![json!({"op":"invalid"}); 6]);
}

#[test]
fn incompatible_databases_are_refused_before_the_greeting() {
    let d = tempfile::tempdir().unwrap();
    assert!(serve(d.path(), "").is_empty());
    let db = Connection::open(d.path().join("mallee/relay/relay.db")).unwrap();
    let version = || db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(version(), 1);
    for bad in [0, 591] {
        db.pragma_update(None, "user_version", bad).unwrap();
        let result = run(d.path(), &["serve", "--stdio"], b"");
        assert!(!result.status.success() && result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains("relay schema"));
        assert_eq!(version(), bad);
    }
}
