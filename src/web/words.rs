//! What a person wrote in the browser and hasn't sent: a draft for each thread, and the messages that wait for its
//! agent. Kept here and not by the page: the next `mallee web` can have another port, which to a browser is another place.
use crate::{drafts, files};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// A file for each thread, for this person alone.
pub(super) struct Words {
    pub dir: PathBuf,
    /// this start of `mallee web`: what waited in one before doesn't go by itself
    pub run: String,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept { draft: String, queue: Vec<Waiting> }

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Waiting {
    id: String,
    text: String,
    /// the agent it was written for
    to: To,
    run: String,
    /// why it doesn't go by itself, nor any after it. Written before it is sent, so that one cut off there never goes twice
    #[serde(skip_serializing_if = "Option::is_none")]
    held: Option<String>,
}

/// Not its conversation, which has no name at first.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct To { pane: String, pid: u64, agent: String }

impl To {
    fn read(target: &Value) -> Option<Self> { serde_json::from_value(target.clone()).ok().filter(|to| *to != Self::default()) }
}

const AN_EARLIER_START: &str = "This was written before Mallee was started again. Look before you send it.";
const ANOTHER_AGENT: &str = "This was written for an agent that has ended since. Look before you send it.";
const MAY_BE_THERE: &str = "This may have been sent already. Look before you send it again.";

impl Words {
    /// The page's own words about them; `key` is that of what the person did. None: not a method of these.
    pub fn asked(&self, method: &str, p: &Value, key: &str) -> Option<Result<Value, String>> {
        let thread = p["thread"].as_str().unwrap_or("");
        let text = || p["text"].as_str().map(str::to_owned).ok_or("There are no words.".to_owned());
        Some(match method {
            "kept" => self.change(thread, |k| {
                for w in k.queue.iter_mut().filter(|w| w.run != self.run) { w.held.get_or_insert_with(|| AN_EARLIER_START.into()); }
                let queue: Vec<_> = k.queue.iter().map(|w| match &w.held {
                    Some(held) => json!({"id": w.id, "text": w.text, "held": held}),
                    None => json!({"id": w.id, "text": w.text}),
                }).collect();
                Ok(json!({"draft": k.draft, "queue": queue}))
            }),
            "draft" => text().and_then(|text| self.change(thread, |k| { k.draft = text; Ok(json!(true)) })),
            // its id is the key: asked again, it is the same message
            "queue" => text().and_then(|text| self.change(thread, |k| {
                if text.trim().is_empty() { return Err("There are no words.".into()); }
                if k.queue.len() >= 50 { return Err("50 messages wait already.".into()); }
                let to = To::read(&p["target"]).ok_or("Its agent doesn't run. Send this instead.")?;
                if k.queue.iter().all(|w| w.id != key) { k.queue.push(Waiting { id: key.into(), text, to, run: self.run.clone(), held: None }); }
                Ok(json!({"id": key}))
            })),
            "unqueue" => self.change(thread, |k| { k.queue.retain(|w| p["id"] != w.id); Ok(json!(true)) }),
            _ => return None,
        })
    }

    /// The first that waits, to be sent now. From here on it is held, until `settle` hears what came of it.
    pub fn take(&self, thread: &str, id: &str, target: &Value) -> Result<String, String> {
        self.change(thread, |k| {
            let Some(w) = k.queue.first_mut().filter(|w| w.id == id && w.held.is_none()) else {
                return Err("This message doesn't wait any more, or not as the first. Nothing was sent.".into());
            };
            let why = if w.run != self.run { AN_EARLIER_START } else if To::read(target).as_ref() != Some(&w.to) { ANOTHER_AGENT } else { MAY_BE_THERE };
            w.held = Some(why.into());
            // (either way that is written down)
            Ok(if why == MAY_BE_THERE { Ok(w.text.clone()) } else { Err(why.to_owned()) })
        })?
    }

    /// A thread has another name now: what was kept under the one before is this one's too.
    pub fn moved(&self, was: &str, now: &str) -> Result<(), String> {
        let (from, to) = (self.file(was), self.file(now));
        if was == now || !from.exists() { return Ok(()); }
        let _turn = files::turn(&to)?;
        let (old, mut new): (Kept, Kept) = (drafts::kept(&from), drafts::kept(&to));
        // (cut off before the old one was removed, it comes again: nothing is there twice. Or the page wrote on under the old name)
        if old.draft.contains(&new.draft) { new.draft = old.draft; }
        else if !new.draft.contains(&old.draft) { new.draft = [old.draft, new.draft].into_iter().filter(|d| !d.is_empty()).collect::<Vec<_>>().join("\n\n"); }
        new.queue.splice(0..0, old.queue.into_iter().filter(|o| new.queue.iter().all(|n| n.id != o.id)).collect::<Vec<_>>());
        drafts::keep(&to, &new).and_then(|()| std::fs::remove_file(&from)).map_err(|e| e.to_string())
    }

    pub fn settle(&self, thread: &str, id: &str, told: &Value) -> Result<(), String> {
        self.change(thread, |k| {
            if told.get("result").is_some() { k.queue.retain(|w| w.id != id); }
            if let Some(w) = k.queue.iter_mut().find(|w| w.id == id) {
                w.held = match told["code"].as_str() {
                    Some("maybe") => Some(MAY_BE_THERE.into()),
                    // these don't pass by themselves: the person has to do something there first
                    Some("draft" | "own_screen") => Some(told["error"].as_str().unwrap_or(MAY_BE_THERE).into()),
                    _ if super::nothing_was_sent(told) => None,
                    // (it can be half typed: the person looks)
                    _ => Some(told["error"].as_str().unwrap_or(MAY_BE_THERE).into()),
                };
            }
            Ok(())
        })
    }

    /// Whether a message waits there.
    pub fn waits(&self, thread: &str) -> bool { !drafts::kept::<Kept>(&self.file(thread)).queue.is_empty() }

    /// Words that were sent are no draft any more.
    pub fn sent(&self, thread: &str, text: &str) -> Result<(), String> {
        self.change(thread, |k| { if k.draft.trim() == text.trim() { k.draft.clear(); } Ok(()) })
    }

    fn file(&self, thread: &str) -> PathBuf { self.dir.join(crate::hex(&Sha256::digest(thread))) }

    /// Read and written back with no other window's change between.
    fn change<T>(&self, thread: &str, f: impl FnOnce(&mut Kept) -> Result<T, String>) -> Result<T, String> {
        if thread.is_empty() { return Err("No thread is named.".into()); }
        let file = self.file(thread);
        let _turn = files::turn(&file)?;
        let was: Kept = drafts::kept(&file);
        let mut now = was.clone();
        let told = f(&mut now)?;
        if now != was { drafts::keep(&file, &now).map_err(|e| format!("Your words could not be saved: {e}"))?; }
        Ok(told)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_that_waits_goes_once_and_in_its_turn() {
        let dir = tempfile::tempdir().unwrap();
        let run = |run: &str| Words { dir: dir.path().join("words"), run: run.into() };
        let words = || run("today");
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": "c1", "machine": "here"});
        let ask = |method: &str, p: Value, key: &str| words().asked(method, &p, key).unwrap();
        let queue = || ask("kept", json!({"thread": "claude:c1"}), "").unwrap()["queue"].clone();
        for (key, text) in [("first-one", "Fix the cart"), ("first-one", "Fix the cart"), ("second-one", "Then the search")] {
            assert_eq!(ask("queue", json!({"thread": "claude:c1", "text": text, "target": target}), key), Ok(json!({"id": key})));
        }
        assert_eq!(queue(), json!([{"id": "first-one", "text": "Fix the cart"}, {"id": "second-one", "text": "Then the search"}]));
        assert!(ask("queue", json!({"thread": "claude:c1", "text": "At rest"}), "third-one").is_err());
        let take = |id: &str| words().take("claude:c1", id, &target);
        assert!(take("second-one").is_err(), "not before the first");
        assert_eq!(take("first-one").unwrap(), "Fix the cart");
        // mallee ended there: it is not sent again, nor the one after it
        assert_eq!(queue()[0]["held"], MAY_BE_THERE);
        assert!(take("first-one").is_err() && take("second-one").is_err());

        let settle = |told: Value| words().settle("claude:c1", "first-one", &told).unwrap();
        settle(json!({"error": "The prompt changed after paste."}));
        assert_eq!(queue()[0]["held"], "The prompt changed after paste.");
        settle(json!({"error": "Words stand in its box.", "code": "draft"}));
        assert_eq!(queue()[0]["held"], "Words stand in its box.");
        settle(json!({"error": "The agent is at work.", "code": "busy"}));
        assert!(queue()[0].get("held").is_none(), "nothing was sent: it waits as before");
        assert!(take("first-one").is_ok());
        settle(json!({"result": {"through": 4}}));
        assert_eq!(queue(), json!([{"id": "second-one", "text": "Then the search"}]));
        // its agent ended and another runs there
        let another = json!({"pane": "%1", "pid": 8, "agent": "claude", "conv": "c1", "machine": "here"});
        assert_eq!(words().take("claude:c1", "second-one", &another), Err(ANOTHER_AGENT.into()));
        assert_eq!(queue()[0]["held"], ANOTHER_AGENT);
        assert!(take("second-one").is_err(), "nor to the first one later");
        ask("unqueue", json!({"thread": "claude:c1", "id": "second-one"}), "").unwrap();
        assert_eq!(queue(), json!([]));

        // tomorrow, to the same agent: neither by itself nor looking as if it would go
        for id in ["fourth-one", "fifth-one"] { ask("queue", json!({"thread": "claude:c1", "text": id, "target": target}), id).unwrap(); }
        assert_eq!(run("tomorrow").take("claude:c1", "fourth-one", &target), Err(AN_EARLIER_START.into()));
        let kept = run("tomorrow").asked("kept", &json!({"thread": "claude:c1"}), "").unwrap().unwrap();
        assert_eq!((&kept["queue"][0]["held"], &kept["queue"][1]["held"]), (&json!(AN_EARLIER_START), &json!(AN_EARLIER_START)));
    }

    #[test]
    fn what_was_kept_goes_with_the_thread_to_its_new_name() {
        let dir = tempfile::tempdir().unwrap();
        let words = Words { dir: dir.path().join("words"), run: "today".into() };
        let ask = |method: &str, p: Value, key: &str| words.asked(method, &p, key).unwrap().unwrap();
        let wait = |thread: &str, id: &str| ask("queue", json!({"thread": thread, "text": id, "target": {"pane": "%1", "pid": 7, "agent": "claude"}}), id);
        ask("draft", json!({"thread": "pane:7:%1", "text": "Is the cart"}), "");
        wait("pane:7:%1", "older-one");
        ask("draft", json!({"thread": "claude:c1", "text": "And the search"}), "");
        wait("claude:c1", "newer-one");
        for _ in 0..2 { words.moved("pane:7:%1", "claude:c1").unwrap(); }
        assert_eq!(ask("kept", json!({"thread": "claude:c1"}), "")["draft"], "Is the cart\n\nAnd the search");
        // a page that hasn't heard the new name yet writes on under the old one
        for text in ["Is the cart\n\nAnd the search too", "Is the cart"] {
            ask("draft", json!({"thread": "pane:7:%1", "text": text}), "");
            words.moved("pane:7:%1", "claude:c1").unwrap();
        }
        assert_eq!(ask("kept", json!({"thread": "claude:c1"}), ""),
            json!({"draft": "Is the cart\n\nAnd the search too", "queue": [{"id": "older-one", "text": "older-one"}, {"id": "newer-one", "text": "newer-one"}]}));
        assert_eq!(ask("kept", json!({"thread": "pane:7:%1"}), ""), json!({"draft": "", "queue": []}));
    }

    #[test]
    fn a_draft_is_kept_for_its_thread_until_it_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let words = Words { dir: dir.path().join("words"), run: "today".into() };
        let draft = |thread: &str| words.asked("kept", &json!({"thread": thread}), "").unwrap().unwrap()["draft"].clone();
        words.asked("draft", &json!({"thread": "claude:c1", "text": "Is the cart"}), "").unwrap().unwrap();
        assert_eq!((draft("claude:c1"), draft("claude:c2")), (json!("Is the cart"), json!("")));
        words.sent("claude:c1", "something else").unwrap();
        assert_eq!(draft("claude:c1"), "Is the cart");
        words.sent("claude:c1", "Is the cart\n").unwrap();
        assert_eq!(draft("claude:c1"), "");
        assert!(words.asked("say", &json!({}), "").is_none());
    }
}
