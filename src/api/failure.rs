//! Preserve legacy messages for older clients. Only report recovery guaranteed by the operation.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Offline,
    SignedOut,
    Gone,
    Limit,
    Conflict,
    NotAllowed,
    Full,
    Broken,
}

// Only the write itself can make this promise. A later refresh can fail after a successful save.
pub(super) fn setting_error(message: String) -> String {
    if describe(&message).0 == Kind::Full {
        format!("{message}. Nothing was lost so far.")
    } else {
        message
    }
}

pub fn describe(message: &str) -> (Kind, Option<&'static str>) {
    use Kind::*;
    let text = message.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    // Keep recovery details visible if even the rollback failed.
    let kind = if has(&["could not restore undo:", "could not remove unused undo:"]) {
        Broken
    } else if has(&[
        "no space left on device",
        "disk is full",
        "disk quota exceeded",
    ]) {
        Full
    } else if has(&[
        "isn't signed in",
        "not signed in",
        "sign in first",
        "authentication required",
    ]) {
        SignedOut
    } else if has(&["rate limit", "usage limit", "has used up", "limit reached"]) {
        Limit
    } else if has(&[
        "offline",
        "not connected",
        "connection refused",
        "connection reset",
        "timed out",
        "no answer from",
        "doesn't answer",
    ]) {
        Offline
    } else if has(&[
        "permission denied",
        "not allowed",
        "turn on new layout",
        "outside the workspace",
        "outside this checkout",
        "read-only",
    ]) {
        NotAllowed
    } else if has(&[
        "changed.",
        "changed elsewhere",
        "changed since",
        "stale revision",
        "no longer waiting",
        "conflict",
        "being saved",
    ]) {
        Conflict
    } else if has(&[
        "isn't here any more",
        "unknown thread",
        "unknown checkout",
        "no such file or directory",
        "no longer active",
        "no longer open",
        "not found",
        "is gone",
    ]) {
        Gone
    } else {
        Broken
    };
    let undo = ["Nothing was sent.", "Nothing was started.", "Undo skipped.", "Nothing was lost so far."]
        .into_iter()
        .find(|p| message.ends_with(p));
    (kind, undo)
}

#[test]
fn legacy_failures_keep_their_message_and_only_confirm_known_outcomes() {
    use Kind::*;
    for (message, kind) in [
        ("Connection refused (os error 61)", Offline),
        ("claude isn't signed in.", SignedOut),
        ("Unknown thread", Gone),
        ("Rate limit reached", Limit),
        ("Question changed. Read it again.", Conflict),
        ("Permission denied (os error 13)", NotAllowed),
        ("No space left on device (os error 28)", Full),
        ("unexpected response", Broken),
    ] {
        assert_eq!(describe(message), (kind, None));
    }
    assert_eq!(
        describe("The agent changed. Nothing was sent."),
        (Conflict, Some("Nothing was sent."))
    );
    let full = "No space left on device (os error 28)";
    assert_eq!(
        describe(&setting_error(full.into())),
        (Full, Some("Nothing was lost so far."))
    );
    let rollback = format!("{full}. Could not restore undo: {full}. Backup in /tmp/example");
    assert_eq!(describe(&setting_error(rollback)), (Broken, None));
    let old: super::Outcome =
        serde_json::from_str(r#"{"error":{"code":"rejected","message":"Unknown thread"}}"#)
            .unwrap();
    assert!(matches!(
        old,
        super::Outcome::Error {
            kind: None,
            undo: None,
            ..
        }
    ));
}
