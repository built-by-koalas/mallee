//! One shared mallee conversation: who reads it, when it stops, what a post is and what of a turn may go (SHARE.md).
//! Nothing from the relay is input: this module reaches no pane, question, terminal or file of the person's.
// ponytail: the command line (layer 2) and the sender (layer 3) call the rest; drop this once they do.
#![allow(dead_code)]

use super::{envelope::MAX_PLAINTEXT, roster::Device};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const TABLE: &str = "CREATE TABLE IF NOT EXISTS thread_share(
    log TEXT PRIMARY KEY, conversation TEXT NOT NULL, readers TEXT NOT NULL,
    stopped INTEGER NOT NULL DEFAULT 0 CHECK(stopped IN (0,1)))";
pub(super) const STOPPED: &str = "this thread isn't shared any more: nothing was queued";
pub(super) const CHANGED: &str = "who reads this thread has changed: nothing was queued. Look at the readers and share again";
pub(super) const LEFT_OUT: &str = "(something of mallee's own was left out)";

/// A reader is one device with its keys: a changed key is another reader.
pub(super) fn readers<'a>(members: impl IntoIterator<Item = &'a Device>) -> BTreeSet<String> {
    members.into_iter().map(|d| format!("{}:{}:{}", d.account, d.signing, d.wrapping)).collect()
}

fn row(db: &Connection, log: &str) -> Result<Option<(String, BTreeSet<String>, bool)>, String> {
    db.execute_batch(TABLE).map_err(|e| e.to_string())?;
    let row: Option<(String, String, bool)> = db
        .query_row("SELECT conversation, readers, stopped FROM thread_share WHERE log=?1", [log], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()
        .map_err(|e| e.to_string())?;
    row.map(|(c, readers, stopped)| Ok((c, serde_json::from_str(&readers).map_err(|e| e.to_string())?, stopped)))
        .transpose()
}

/// The owner agreed to these readers. A share is a new relay thread: one that was ever shared isn't taken again.
pub(super) fn start(db: &Connection, log: &str, conversation: &str, agreed: &BTreeSet<String>) -> Result<(), String> {
    db.execute_batch(TABLE).map_err(|e| e.to_string())?;
    let agreed = serde_json::to_string(agreed).map_err(|e| e.to_string())?;
    db.execute("INSERT INTO thread_share(log, conversation, readers) VALUES (?1,?2,?3)", [log, conversation, &agreed])
        .map(drop)
        .map_err(|_| "this relay thread was shared before. A new share is a new relay thread".into())
}

/// The owner looked at the readers as they are now and said yes again.
pub(super) fn confirm(db: &Connection, log: &str, agreed: &BTreeSet<String>) -> Result<(), String> {
    let agreed = serde_json::to_string(agreed).map_err(|e| e.to_string())?;
    match db.execute("UPDATE thread_share SET readers=?2 WHERE log=?1 AND stopped=0", params![log, agreed]) {
        Ok(1) => Ok(()),
        Ok(_) => Err(STOPPED.into()),
        Err(e) => Err(e.to_string()),
    }
}

/// The conversation a thread is the share of. The sender stops where the pane holds another.
pub(super) fn conversation(db: &Connection, log: &str) -> Result<Option<String>, String> {
    Ok(row(db, log)?.filter(|(_, _, stopped)| !stopped).map(|(conversation, ..)| conversation))
}

pub(super) fn exists(db: &Connection, log: &str) -> Result<bool, String> {
    Ok(row(db, log)?.is_some())
}

/// A post made by a command: never one that speaks as a conversation, and none into a thread this person shares.
pub(super) fn by_hand(db: &Connection, log: &str, plaintext: &[u8]) -> Result<(), String> {
    if serde_json::from_slice::<Post>(plaintext).is_ok_and(|p| p.kind != Kind::Comment) {
        return Err("this is how a shared conversation speaks: only sharing sends it".into());
    }
    if exists(db, log)? {
        return Err("this thread is a shared conversation: nothing is posted to it by hand".into());
    }
    Ok(())
}

/// Asked before each post is made, inside the transaction that queues it. A thread that is no share passes.
pub(super) fn gate<'a>(
    db: &Connection,
    log: &str,
    members: impl IntoIterator<Item = &'a Device>,
    plaintext: &[u8],
) -> Result<(), String> {
    let Some((_, agreed, stopped)) = row(db, log)? else { return Ok(()) };
    if stopped {
        // The last word, and only the bare word, may follow the stop.
        // (byte for byte: a field nobody reads would carry words out all the same)
        let last = serde_json::from_slice::<Post>(plaintext).is_ok_and(|p| plaintext == encode(Kind::Ended, "", p.at));
        return if last { Ok(()) } else { Err(STOPPED.into()) };
    }
    if readers(members) != agreed { Err(CHANGED.into()) } else { Ok(()) }
}

/// At once, and offline too: the mark and what still waited to be sent, in one transaction.
pub(super) fn stop(db: &mut Connection, log: &str) -> Result<(), String> {
    db.execute_batch(TABLE).map_err(|e| e.to_string())?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    tx.execute("UPDATE thread_share SET stopped=1 WHERE log=?1", [log]).map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM thread_outbox WHERE log=?1", [log]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Said,
    Answered,
    Asks,
    Comment,
    Ended,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Post {
    pub v: u8,
    pub kind: Kind,
    pub text: String,
    /// The writer's own claim: shown as such, orders nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
}

/// A post's bytes, cut to what the relay takes. It says how many lines went.
pub(super) fn encode(kind: Kind, text: &str, at: Option<i64>) -> Vec<u8> {
    let make = |text: String| serde_json::to_vec(&Post { v: 1, kind, text, at }).unwrap_or_default();
    let mut out = make(text.into());
    let mut keep = text.len().min(MAX_PLAINTEXT);
    while out.len() > MAX_PLAINTEXT {
        while !text.is_char_boundary(keep) {
            keep -= 1;
        }
        out = make(format!("{}\n({} more lines were left out)", &text[..keep], text[keep..].lines().count()));
        keep = keep.saturating_sub(out.len().saturating_sub(MAX_PLAINTEXT).max(1));
    }
    out
}

/// Without what a screen hides or draws elsewhere, so the owner sees what a handoff would give the agent.
fn clean(text: &str) -> String {
    let shows = |&c: &char| matches!(c, '\n' | '\t') || crate::asks::visible(c.encode_utf8(&mut [0; 4])).starts_with(c);
    super::ui::sanitize(text).chars().filter(shows).collect()
}

/// A post as anyone is shown it. Only the owner's account (who signed the first membership) speaks as the
/// conversation; anything else, and anything unknown, is that person's comment.
pub(super) fn shown(plaintext: &[u8], author: &str, owner: &str) -> Post {
    let post = serde_json::from_slice::<Post>(plaintext).ok().filter(|p| p.v == 1);
    let mut post = post.unwrap_or_else(|| Post {
        v: 1,
        kind: Kind::Comment,
        text: String::from_utf8_lossy(plaintext).into_owned(),
        at: None,
    });
    if author != owner {
        post.kind = Kind::Comment;
    }
    post.text = clean(&post.text);
    post
}

#[derive(Debug, PartialEq)]
pub(super) enum Typed {
    Words(String),
    /// Where the person's words and mallee's can't be told apart: held, and shown to the owner.
    Held,
}

/// Check every turn, even one with no shareable words, so it cannot claim a send on a later read.
pub(super) fn typed(turn: &str, sent: impl Fn(Option<&str>) -> bool) -> Typed {
    let skip = |result| {
        sent(None);
        result
    };
    if turn.starts_with("[mallee] ") || crate::handoff::is_handoff(turn) {
        return skip(Typed::Words(LEFT_OUT.into()));
    }
    // (helpers' news queued behind the person's words)
    if turn.lines().any(|line| line.starts_with("[mallee] ")) {
        return skip(Typed::Held);
    }
    // the person's words, and whether something of mallee's stood with them
    let (own, more) = match crate::plan::said(turn) {
        Some(crate::plan::Said::Asked(words) | crate::plan::Said::Comment { words, .. }) => (words.to_string(), true),
        Some(crate::plan::Said::Start) => return skip(Typed::Words(LEFT_OUT.into())),
        None => match crate::web::added::apart(turn) {
            Some((said, _)) if said.is_empty() => return skip(Typed::Words(LEFT_OUT.into())),
            Some((said, _)) => (said, true),
            None => (turn.into(), false),
        },
    };
    // Marks of what mallee or the agent puts around or before the words.
    const OURS: [&str; 7] = [crate::context::SOURCES, crate::context::PATHS, "Memory koala keeps:", "<system-reminder>", "<command-name>", "/mallee/", "[Image #"];
    if OURS.iter().any(|mark| own.contains(mark)) {
        return skip(Typed::Held);
    }
    if !sent(Some(&own)) {
        return Typed::Held;
    }
    Typed::Words(if more { format!("{own}\n{LEFT_OUT}") } else { own })
}

/// ponytail: one fixed time; a message the agent takes up later than this is held, never shared.
const OPEN_SECS: i64 = 60;
const SENT: &str = "CREATE TABLE IF NOT EXISTS thread_sent(
    id INTEGER PRIMARY KEY AUTOINCREMENT, conversation TEXT NOT NULL, words TEXT NOT NULL, after INTEGER NOT NULL, made INTEGER NOT NULL,
    turn INTEGER, UNIQUE(conversation, turn));
CREATE TABLE IF NOT EXISTS thread_claim(
    conversation TEXT NOT NULL, turn INTEGER NOT NULL, matched_at INTEGER, PRIMARY KEY(conversation, turn))";

/// On a shrink, pass Some(last turn kept) before replacements, even for an empty batch. None closes only open sends.
/// Discarded numbers remain in thread_claim so they can never take another send.
pub(super) fn close_sends(db: &Connection, conversation: &str, keep: Option<i64>) -> Result<(), String> {
    db.execute_batch(SENT).map_err(|e| e.to_string())?;
    db.execute(
        "DELETE FROM thread_sent WHERE conversation=?1 AND (turn IS NULL OR turn>?2)",
        params![conversation, keep],
    ).map(drop).map_err(|e| e.to_string())
}

/// Turn positions can repeat when a transcript shrinks.
fn seen_past(db: &Connection, conversation: &str, last: i64) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM thread_claim WHERE conversation=?1 AND turn>?2)
             OR EXISTS(SELECT 1 FROM thread_sent WHERE conversation=?1 AND turn>?2)
             OR EXISTS(SELECT 1 FROM thread_sent WHERE conversation=?1 AND turn IS NULL AND after>?2)",
        params![conversation, last],
        |r| r.get(0),
    ).map_err(|e| e.to_string())
}

/// The person sent `words` by mallee at `made` (unix seconds), after the last turn they saw.
pub(super) fn sent(db: &Connection, conversation: &str, words: &str, after: i64, made: i64) -> Result<(), String> {
    let e = |e: rusqlite::Error| e.to_string();
    db.execute_batch(SENT).map_err(e)?;
    let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate).map_err(e)?;
    if seen_past(&tx, conversation, after)? {
        close_sends(&tx, conversation, Some(after))?;
    }
    tx.execute("INSERT INTO thread_sent(conversation, words, after, made) VALUES (?1,?2,?3,?4)", params![conversation, words, after, made])
        .map_err(e)?;
    tx.commit().map_err(e)
}

/// Check every person-role turn in order, with its own time. An error means held.
pub(super) fn claim(db: &Connection, conversation: &str, turn: i64, at: Option<i64>, words: Option<&str>) -> Result<bool, String> {
    let e = |e: rusqlite::Error| e.to_string();
    db.execute_batch(SENT).map_err(e)?;
    let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate).map_err(e)?;
    let before = turn.saturating_sub(1);
    let matched_at: Option<i64> = if seen_past(&tx, conversation, before)? {
        // Only a previously matched message can be reread. No open send survives a repeated number.
        let original = tx.query_row(
            "SELECT matched_at FROM thread_claim JOIN thread_sent USING(conversation, turn)
                 WHERE conversation=?1 AND turn=?2 AND matched_at=?3 AND words=?4",
            params![conversation, turn, at, words],
            |r| r.get(0),
        ).optional().map_err(e)?;
        close_sends(&tx, conversation, original.is_none().then_some(before))?;
        original
    } else if let (Some(at), Some(words)) = (at, words) {
        // Expired sends must never take the place of a live send, even on a miss.
        tx.execute(
            "DELETE FROM thread_sent WHERE conversation=?1 AND turn IS NULL AND made+?2<?3",
            params![conversation, OPEN_SECS, at],
        ).map_err(e)?;
        // Spend the oldest match even if the turn is too early. A miss spends the oldest send.
        let used: Option<(i64, bool, bool)> = tx.query_row(
            "UPDATE thread_sent SET turn=?2 WHERE id=(SELECT id FROM thread_sent
                 WHERE conversation=?1 AND turn IS NULL ORDER BY (words=?3) DESC, id LIMIT 1)
             RETURNING id, words=?3, ?4>=made-5",
            params![conversation, turn, words, at],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).optional().map_err(e)?;
        if let Some((id, true, timely)) = used {
            tx.execute(
                "DELETE FROM thread_sent WHERE conversation=?1 AND turn IS NULL AND id<?2",
                params![conversation, id],
            ).map_err(e)?;
            timely.then_some(at)
        } else {
            None
        }
    } else {
        close_sends(&tx, conversation, None)?;
        None
    };
    tx.execute(
        "INSERT INTO thread_claim(conversation, turn, matched_at) VALUES (?1,?2,?3) ON CONFLICT DO NOTHING",
        params![conversation, turn, matched_at],
    ).map_err(e)?;
    tx.commit().map_err(e)?;
    Ok(matched_at.is_some())
}

/// What goes out while the agent waits. `own`: a question known to be the agent's own, with its choices.
/// Anything else (permission, plan, trust, sign-in, unknown) sends only that it waits.
pub(super) fn waits(agent: &str, own: Option<(&str, &[String])>) -> String {
    match own {
        Some((question, choices)) => choices.iter().fold(question.to_owned(), |mut all, choice| {
            all += "\n- ";
            all += choice;
            all
        }),
        None => format!("{agent} waits"),
    }
}

/// A shared thread is taken without asking only from a device whose code this person compared, with the same
/// keys, in the same team. A changed key, another device or another team asks again.
pub(super) fn accepts_itself(compared: &[Device], inviter: &Device, team: &str, known_team: &str) -> bool {
    team == known_team && compared.contains(inviter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(account: &str, key: &str) -> Device {
        Device { origin: "o".into(), account: account.into(), signing: key.into(), wrapping: format!("w{key}") }
    }

    fn store(agreed: &[Device]) -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(super::super::client::OUTBOX).unwrap();
        start(&db, "shop/cart", "c1", &readers(agreed)).unwrap();
        db
    }

    #[test]
    fn a_change_of_readers_stops_all_until_the_owner_says_yes_again() {
        let (ada, bo) = (device("ada", "1"), device("bo", "2"));
        let db = store(&[ada.clone(), bo.clone()]);
        let may = |m: &[Device]| gate(&db, "shop/cart", m, b"hi");
        assert_eq!(may(&[bo.clone(), ada.clone()]), Ok(()));
        let mut rekeyed = bo.clone();
        rekeyed.wrapping = "other".into();
        for now in [vec![ada.clone(), bo.clone(), device("bo", "3")], vec![ada.clone()], vec![ada.clone(), rekeyed]] {
            assert_eq!(may(&now), Err(CHANGED.into()));
        }
        let now = [ada, bo, device("bo", "3")];
        confirm(&db, "shop/cart", &readers(&now)).unwrap();
        assert_eq!(gate(&db, "shop/cart", &now, b"hi"), Ok(()));
        assert_eq!(gate(&db, "shop/other", &[], b"hi"), Ok(()), "no share: not this rule's thread");
    }

    #[test]
    fn a_stop_drops_what_waited_and_lets_only_the_last_word_out() {
        let ada = device("ada", "1");
        let mut db = store(std::slice::from_ref(&ada));
        db.execute("INSERT INTO thread_outbox(log,id,body,epoch) VALUES ('shop/cart','a',x'00',1)", []).unwrap();
        stop(&mut db, "shop/cart").unwrap();
        let queued: i64 = db.query_row("SELECT count(*) FROM thread_outbox", [], |r| r.get(0)).unwrap();
        assert_eq!(queued, 0);
        assert_eq!(gate(&db, "shop/cart", [&ada], &encode(Kind::Said, "x", None)), Err(STOPPED.into()));
        assert_eq!(gate(&db, "shop/cart", [&ada], &encode(Kind::Ended, "and x", None)), Err(STOPPED.into()));
        let more = br#"{"v":1,"kind":"ended","text":"","x":"and this"}"#;
        assert_eq!(gate(&db, "shop/cart", [&ada], more), Err(STOPPED.into()));
        assert_eq!(gate(&db, "shop/cart", [&ada], &encode(Kind::Ended, "", None)), Ok(()));
        assert_eq!(conversation(&db, "shop/cart"), Ok(None));
        assert_eq!(confirm(&db, "shop/cart", &readers([&ada])), Err(STOPPED.into()));
        assert!(start(&db, "shop/cart", "c1", &readers([&ada])).is_err());
    }

    #[test]
    fn only_the_owner_speaks_as_the_conversation_and_nothing_hidden_is_shown() {
        for kind in [Kind::Said, Kind::Answered, Kind::Asks, Kind::Ended] {
            let bytes = encode(kind, "yes", None);
            assert_eq!(shown(&bytes, "ada", "ada").kind, kind);
            assert_eq!(shown(&bytes, "bo", "ada").kind, Kind::Comment);
        }
        for bytes in [&br#"{"v":2,"kind":"said","text":"x"}"#[..], br#"{"v":1,"kind":"run","text":"x"}"#, b"plain"] {
            assert_eq!(shown(bytes, "ada", "ada").kind, Kind::Comment);
        }
        let hidden = "tidy\u{200b}\u{34f}\u{3164} the\u{e0072}\u{2800} \u{202e}shop\u{1b}[2J";
        assert_eq!(shown(hidden.as_bytes(), "bo", "ada").text, "tidy the shop");
    }

    #[test]
    fn a_command_neither_speaks_as_a_conversation_nor_writes_into_a_shared_one() {
        let db = store(&[]);
        assert_eq!(by_hand(&db, "shop/other", b"hello"), Ok(()));
        assert!(by_hand(&db, "shop/other", &encode(Kind::Said, "do it", None)).is_err());
        assert!(by_hand(&db, "shop/cart", b"hello").is_err());
    }

    #[test]
    fn a_long_post_is_cut_and_says_so() {
        let bytes = encode(Kind::Answered, &"é \"line\"\n".repeat(20_000), None);
        assert!(bytes.len() <= MAX_PLAINTEXT);
        assert!(shown(&bytes, "a", "a").text.ends_with("more lines were left out)"));
    }

    #[test]
    fn what_mallee_added_never_goes() {
        let sent = |_: Option<&str>| true;
        let words = |t: &str| Typed::Words(t.into());
        assert_eq!(typed("fix the cart", sent), words("fix the cart"));
        assert_eq!(typed("[mallee] helper a is done: secret", sent), words(LEFT_OUT));
        assert_eq!(typed("look\n\nnotes.txt (0123456789ab): '/x/0123456789ab.txt'", sent), words(&format!("look\n{LEFT_OUT}")));
        for mark in [crate::context::SOURCES, crate::context::PATHS] {
            assert_eq!(typed(&format!("fix it{mark}\n- private.rs"), sent), Typed::Held);
        }
        for held in ["fix it\n[mallee] helper a is done: secret", "Memory koala keeps: a fact\n\nfix it", "see /home/a/.local/share/mallee/web-files/x", "<system-reminder>x"] {
            assert_eq!(typed(held, sent), Typed::Held, "{held}");
        }
        assert_eq!(waits("claude", None), "claude waits");
        assert_eq!(waits("claude", Some(("Which?", &["a".into(), "b".into()]))), "Which?\n- a\n- b");
    }

    /// SHARE.md condition 2: words another agent typed into the pane are not the owner's.
    #[test]
    fn only_what_the_person_sent_by_mallee_goes_as_their_words() {
        let sent = |words: Option<&str>| words == Some("fix the cart");
        assert_eq!(typed("fix the cart", sent), Typed::Words("fix the cart".into()));
        assert_eq!(typed("delete the shop", sent), Typed::Held);
        let with_file = "delete the shop\n\nnotes.txt (0123456789ab): '/x/0123456789ab.txt'";
        assert_eq!(typed(with_file, sent), Typed::Held);
    }

    /// koala: a recorded send stands for one message, used up once, never for any same text.
    #[test]
    fn an_agent_that_repeats_the_persons_yes_does_not_go_out_as_the_person() {
        let db = Connection::open_in_memory().unwrap();
        sent(&db, "c1", "yes", 4, 1000).unwrap();
        let is = |conversation: &str, turn: i64, words: &str| claim(&db, conversation, turn, Some(1002), Some(words)).unwrap();
        assert!(is("c1", 5, "yes"));
        assert!(!is("c1", 9, "yes"), "repeated by an agent");
        assert_eq!(typed("yes", |words| claim(&db, "c1", 9, Some(1002), words).unwrap()), Typed::Held);
        assert!(is("c1", 5, "yes"), "the same message read again");
        assert!(!is("c1", 3, "yes"), "from before the person pressed");
        assert!(!is("c2", 5, "yes"), "another conversation");
        sent(&db, "c1", "yes", 9, 1000).unwrap();
        assert!(is("c1", 11, "yes") && !is("c1", 12, "yes"), "said again by the person: once more");
    }

    #[test]
    fn unknown_time_or_words_cannot_leave_a_send_for_a_later_turn() {
        for (at, words) in [(None, Some("yes")), (Some(1002), None)] {
            let db = Connection::open_in_memory().unwrap();
            sent(&db, "c1", "yes", 4, 1000).unwrap();
            assert!(!claim(&db, "c1", 5, at, words).unwrap());
            assert!(!claim(&db, "c1", 7, Some(1003), Some("yes")).unwrap());
        }
    }

    #[test]
    fn a_reused_turn_held_before_comparing_words_stays_held() {
        let db = Connection::open_in_memory().unwrap();
        sent(&db, "c1", "yes", 4, 1000).unwrap();
        let read = |turn: &str| typed(turn, |words| claim(&db, "c1", 5, Some(1002), words).unwrap());
        assert_eq!(read("yes\n[mallee] helper finished"), Typed::Held);
        assert_eq!(read("yes"), Typed::Held);
    }

    #[test]
    fn a_reused_turn_without_a_recorded_match_time_stays_held() {
        let db = Connection::open_in_memory().unwrap();
        sent(&db, "c1", "yes", 4, 1000).unwrap();
        db.execute("UPDATE thread_sent SET turn=5", []).unwrap();
        assert!(!claim(&db, "c1", 5, Some(1002), Some("yes")).unwrap());
    }

    #[test]
    fn a_send_is_spent_on_the_first_turn_even_when_held() {
        enum Step {
            Send(&'static str, i64),
            Shrink(i64),
            Turn(i64, i64, &'static str, bool),
        }
        use Step::*;
        const SEND: Step = Send("yes", 1000);
        const OLD: Step = Turn(5, 900, "old", false);
        const OWN: Step = Turn(5, 1002, "yes", true);
        const HELD: Step = Turn(5, 1002, "yes", false);
        const MISS: Step = Turn(5, 1002, "yes\nand a file", false);
        const LATE: Step = Turn(5, 4600, "yes", false);
        const REPEAT: Step = Turn(7, 1003, "yes", false);
        let cases: &[(&str, &[Step])] = &[
            ("reuse after shrink", &[OLD, Shrink(4), SEND, HELD, REPEAT]),
            ("reuse alone", &[OLD, SEND, HELD, REPEAT]),
            ("all open sends", &[OLD, SEND, Send("no", 1000), HELD, REPEAT, Turn(8, 1004, "no", false)]),
            ("shrink after send", &[SEND, Shrink(3), REPEAT]),
            ("shrink before send", &[Shrink(3), SEND, OWN, REPEAT]),
            ("shrink after match", &[SEND, OWN, Shrink(4), HELD, REPEAT]),
            ("lower number", &[SEND, Turn(3, 1001, "other", false), REPEAT]),
            ("same words early", &[SEND, Turn(5, 900, "yes", false), REPEAT]),
            ("same words late", &[SEND, LATE, REPEAT]),
            ("reread", &[SEND, OWN, OWN, REPEAT]),
            ("replacement after match", &[SEND, OWN, LATE]),
            ("replacement inside window", &[SEND, OWN, Turn(5, 1003, "yes", false)]),
            ("changed words", &[SEND, OWN, Turn(5, 1002, "no", false)]),
            ("replacement after miss", &[SEND, MISS, LATE]),
            ("same time after miss", &[SEND, MISS, HELD]),
            ("backdated replacement", &[SEND, LATE, HELD]),
            ("reread closes pending", &[SEND, OWN, SEND, OWN, REPEAT]),
            ("two sends", &[SEND, SEND, OWN, Turn(7, 1003, "yes", true), Turn(9, 1004, "yes", false)]),
            ("last second", &[SEND, Turn(5, 1060, "yes", true), REPEAT]),
            ("older send expired", &[Send("yes", 900), SEND, OWN, REPEAT]),
            ("earlier window closed", &[Send("yes", 941), SEND, OWN, REPEAT]),
            ("miss after expiry", &[Send("no", 900), SEND, MISS, REPEAT]),
            ("fresh send after reuse", &[OLD, SEND, HELD, REPEAT, SEND, Turn(9, 1004, "yes", true)]),
        ];
        let mut wrong = Vec::new();
        for &(name, steps) in cases {
            let db = Connection::open_in_memory().unwrap();
            sent(&db, "other", "yes", 4, 1000).unwrap();
            let mut last = 4;
            for step in steps {
                match *step {
                    Send(words, at) => sent(&db, "c1", words, last, at).unwrap(),
                    Shrink(keep) => {
                        close_sends(&db, "c1", Some(keep)).unwrap();
                        last = keep;
                    }
                    Turn(n, at, words, expected) => {
                        let owner = claim(&db, "c1", n, Some(at), Some(words)).unwrap();
                        if owner != expected {
                            wrong.push((name, n, owner));
                        }
                        last = n;
                    }
                }
            }
            assert!(claim(&db, "other", 5, Some(1002), Some("yes")).unwrap(), "{name}, another conversation");
        }
        assert!(wrong.is_empty(), "unexpected (case, turn, owner) decisions: {wrong:?}");
    }

    /// web-reader: a send no message claimed doesn't wait for an agent to say its words.
    #[test]
    fn a_send_that_a_later_message_passed_is_no_longer_open() {
        let db = Connection::open_in_memory().unwrap();
        let is = |turn: i64, words: &str| claim(&db, "c1", turn, Some(1002), Some(words)).unwrap();
        // the conversation kept other words than were sent
        sent(&db, "c1", "yes", 4, 1000).unwrap();
        assert!(!is(5, "yes\nand a file"));
        assert!(!is(9, "yes"), "its own message went by");
        assert!(!is(5, "yes\nand a file"), "read again, the same");
        // a later send was claimed, so an earlier one never showed
        sent(&db, "c1", "yes", 10, 1000).unwrap();
        sent(&db, "c1", "no", 10, 1000).unwrap();
        assert!(is(12, "no"));
        assert!(!is(13, "yes"), "passed");
        // two waiting sends, each with its message, in order
        sent(&db, "c1", "one", 20, 1000).unwrap();
        sent(&db, "c1", "two", 20, 1000).unwrap();
        assert!(is(21, "one") && is(23, "two"));
    }

    /// koala: a send that matches nothing runs out; an agent's later 'yes' never takes it.
    #[test]
    fn a_send_that_became_no_message_runs_out() {
        let db = Connection::open_in_memory().unwrap();
        sent(&db, "c1", "yes", 4, 1000).unwrap();
        // the very next message, an hour on: the agent's own
        assert!(!claim(&db, "c1", 5, Some(4600), Some("yes")).unwrap());
        sent(&db, "c1", "yes", 8, 5000).unwrap();
        assert!(!claim(&db, "c1", 9, Some(4000), Some("yes")).unwrap(), "said before it was sent");
        assert!(!claim(&db, "c1", 10, Some(5030), Some("yes")).unwrap(), "the first yes used it up");
    }

    /// SHARE.md's one safety rule, as far as a test can hold it: this module names nothing that reaches an agent.
    #[test]
    fn nothing_here_leads_to_an_agent() {
        let code = include_str!("share.rs").split("mod tests").next().unwrap();
        for way in ["mux", "tmux", "delivery", "compose", "sub", "acts", "session", "std::process", "std::fs"] {
            assert!(!code.contains(&format!("crate::{way}")) && !code.contains(&format!("{way}::")), "{way}");
        }
    }

    #[test]
    fn a_changed_key_or_another_team_asks_again() {
        let compared = [device("ada", "1")];
        assert!(accepts_itself(&compared, &compared[0], "shop", "shop"));
        assert!(!accepts_itself(&compared, &device("ada", "2"), "shop", "shop"));
        assert!(!accepts_itself(&compared, &compared[0], "other", "shop"));
    }
}
