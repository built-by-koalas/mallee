//! What a person wrote in the browser and hasn't sent: a draft for each thread, and the messages that wait for its
//! agent. Kept here and not by the page: the next `mallee web` can have another port, which to a browser is another place.
use crate::{drafts, files};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// A file for each thread, for this person alone.
pub(super) struct Words(pub PathBuf);

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept { draft: String, queue: Vec<Waiting> }

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Waiting {
    id: String,
    text: String,
    /// why it doesn't go by itself, nor any after it. Written before it is sent, so that one cut off there never goes twice
    #[serde(skip_serializing_if = "Option::is_none")]
    held: Option<String>,
}

const MAY_BE_THERE: &str = "This may have been sent already. Look before you send it again.";

impl Words {
    /// The page's own words about them; `key` is that of what the person did. None: not a method of these.
    pub fn asked(&self, method: &str, p: &Value, key: &str) -> Option<Result<Value, String>> {
        let thread = p["thread"].as_str().unwrap_or("");
        let text = || p["text"].as_str().map(str::to_owned).ok_or("There are no words.".to_owned());
        Some(match method {
            "kept" => self.change(thread, |k| Ok(json!(k))),
            "draft" => text().and_then(|text| self.change(thread, |k| { k.draft = text; Ok(json!(true)) })),
            // its id is the key: asked again, it is the same message
            "queue" => text().and_then(|text| self.change(thread, |k| {
                if text.trim().is_empty() { return Err("There are no words.".into()); }
                if k.queue.len() >= 50 { return Err("50 messages wait already.".into()); }
                if k.queue.iter().all(|w| w.id != key) { k.queue.push(Waiting { id: key.into(), text, held: None }); }
                Ok(json!({"id": key}))
            })),
            "unqueue" => self.change(thread, |k| { k.queue.retain(|w| p["id"] != w.id); Ok(json!(true)) }),
            _ => return None,
        })
    }

    /// The first that waits, to be sent now. From here on it is held, until `settle` hears what came of it.
    pub fn take(&self, thread: &str, id: &str) -> Result<String, String> {
        self.change(thread, |k| match k.queue.first_mut() {
            Some(w) if w.id == id && w.held.is_none() => {
                w.held = Some(MAY_BE_THERE.into());
                Ok(w.text.clone())
            }
            _ => Err("This message doesn't wait any more, or not as the first. Nothing was sent.".into()),
        })
    }

    pub fn settle(&self, thread: &str, id: &str, told: &Value) -> Result<(), String> {
        self.change(thread, |k| {
            if told.get("result").is_some() { k.queue.retain(|w| w.id != id); }
            if let Some(w) = k.queue.iter_mut().find(|w| w.id == id) {
                w.held = match told["code"].as_str() {
                    Some("maybe") => Some(MAY_BE_THERE.into()),
                    _ if super::nothing_was_sent(told) => None,
                    // (it can be half typed: the person looks)
                    _ => Some(told["error"].as_str().unwrap_or(MAY_BE_THERE).into()),
                };
            }
            Ok(())
        })
    }

    /// Words that were sent are no draft any more.
    pub fn sent(&self, thread: &str, text: &str) -> Result<(), String> {
        self.change(thread, |k| { if k.draft.trim() == text.trim() { k.draft.clear(); } Ok(()) })
    }

    /// Read and written back with no other window's change between.
    fn change<T>(&self, thread: &str, f: impl FnOnce(&mut Kept) -> Result<T, String>) -> Result<T, String> {
        if thread.is_empty() { return Err("No thread is named.".into()); }
        let file = self.0.join(crate::hex(&Sha256::digest(thread)));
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
        let words = || Words(dir.path().join("words"));
        let ask = |method: &str, p: Value, key: &str| words().asked(method, &p, key).unwrap();
        let queue = || ask("kept", json!({"thread": "claude:c1"}), "").unwrap()["queue"].clone();
        for (key, text) in [("first-one", "Fix the cart"), ("first-one", "Fix the cart"), ("second-one", "Then the search")] {
            assert_eq!(ask("queue", json!({"thread": "claude:c1", "text": text}), key), Ok(json!({"id": key})));
        }
        assert_eq!(queue(), json!([{"id": "first-one", "text": "Fix the cart"}, {"id": "second-one", "text": "Then the search"}]));
        assert!(words().take("claude:c1", "second-one").is_err(), "not before the first");
        assert_eq!(words().take("claude:c1", "first-one").unwrap(), "Fix the cart");
        // mallee ended there: it is not sent again, nor the one after it
        assert_eq!(queue()[0]["held"], MAY_BE_THERE);
        assert!(words().take("claude:c1", "first-one").is_err() && words().take("claude:c1", "second-one").is_err());

        let settle = |told: Value| words().settle("claude:c1", "first-one", &told).unwrap();
        settle(json!({"error": "The prompt changed after paste."}));
        assert_eq!(queue()[0]["held"], "The prompt changed after paste.");
        settle(json!({"error": "It is gone.", "code": "gone"}));
        assert!(queue()[0].get("held").is_none(), "nothing was sent: it waits as before");
        assert!(words().take("claude:c1", "first-one").is_ok());
        settle(json!({"result": {"through": 4}}));
        assert_eq!(queue(), json!([{"id": "second-one", "text": "Then the search"}]));
        ask("unqueue", json!({"thread": "claude:c1", "id": "second-one"}), "").unwrap();
        assert_eq!(queue(), json!([]));
    }

    #[test]
    fn a_draft_is_kept_for_its_thread_until_it_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let words = Words(dir.path().join("words"));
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
