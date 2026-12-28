//! What a person wrote in the browser: a draft for each thread, the words that left it and may still come back, and the
//! messages that wait for its agent. Kept here and not by the page: the next `mallee web` can have another port, which to a browser is another place.
use super::added::{Added, Files, MOST};
use crate::{drafts, files};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}, sync::Mutex, time::{Duration, Instant}};

/// A file for each thread, for this person alone.
pub(super) struct Words {
    pub dir: PathBuf,
    /// this start of `mallee web`: what waited in one before doesn't go by itself
    pub run: String,
    /// the names threads have now, by those they had, and since when. Held while a thread's words are written: none under one just gone
    pub names: Mutex<HashMap<String, (String, Instant)>>,
    /// the last number of each window's stream in each thread, for as long as this runs: what hung on its way can come
    /// after its window, and what goes to two threads in any order. A page of an earlier start hasn't this one's key
    pub counts: Mutex<HashMap<(String, String), u64>>,
    /// the messages that left the queue since this started: whether they were sent, else they were taken back, and their words.
    /// Noted before that is written, for a window can close just between: the queue is asked first
    pub went: Mutex<HashMap<String, (bool, String, Vec<Added>)>>,
    /// what was added to them lies there
    pub added: Files,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// what is in the box: surely not sent
    draft: String,
    /// what was added to it, and stands in it until it goes or is taken out
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<Added>,
    /// the ids of those that went from here: they are the thread's, for as long as they are kept
    #[serde(skip_serializing_if = "Vec::is_empty")]
    had: Vec<String>,
    queue: Vec<Waiting>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    sent: Vec<Sent>,
    /// the keys that were used here, and those a window was told never will be
    #[serde(skip_serializing_if = "Vec::is_empty")]
    past: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    never: Vec<String>,
    /// the times of the messages it was gone on from, and the key of the words that did. All of them: a window that is
    /// behind can ask from an earlier one
    #[serde(skip_serializing_if = "Vec::is_empty")]
    gone_on: Vec<(String, String)>,
    /// a file of this thread could not be read once: a key that isn't known here can have been used. Another mark each time,
    /// so that a window sees whether it was since it looked last
    #[serde(skip_serializing_if = "Option::is_none")]
    lost: Option<String>,
}

/// Words that left the box. Written down before any of them is typed and kept until the page takes them out
/// or another thread takes them.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Sent {
    key: String,
    text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<Added>,
    /// the last turn the page had then
    seen: u64,
    /// sent, to an agent that ran
    #[serde(skip_serializing_if = "Option::is_none")]
    through: Option<u64>,
    /// why they surely weren't
    #[serde(skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    startup: Option<(String, To)>,
    /// when they first left a box, in ms
    #[serde(skip_serializing_if = "Option::is_none")]
    left: Option<u64>,
    /// "Go on", and the turn it goes on from: nobody wrote these words. Not known of one kept before this was
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    /// the same words before these may have arrived: so it is never said that they didn't
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    again: bool,
    /// the model they were to wake their agent on: tried again, they go with it, or not at all
    #[serde(skip_serializing_if = "Option::is_none")]
    with: Option<Choice>,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Choice { agent: String, model: String, effort: String }

impl Sent {
    fn unsure(&self) -> bool { self.through.is_none() && self.failed.is_none() }
    fn fails(&mut self, why: &str) { if !self.again { self.failed = Some(why.into()); } }
}

/// The last thousand: a tab opened again much later asks for the keys it had, and one that went must not be told as unused.
fn remember(keys: &mut Vec<String>, key: &str) {
    if keys.iter().any(|k| k == key) { return; }
    keys.push(key.into());
    keys.drain(..keys.len().saturating_sub(1000));
}

fn has(keys: &Value, key: &str) -> bool { keys.as_array().is_some_and(|keys| keys.iter().any(|k| k == key)) }

fn changed<T>(why: &str) -> Result<T, Value> { Err(super::refused(why, "changed")) }

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Waiting {
    id: String,
    text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<Added>,
    /// the agent it was written for
    to: To,
    run: String,
    /// why it doesn't go by itself, nor any after it. Written before it is sent, so that one cut off there never goes twice
    #[serde(skip_serializing_if = "Option::is_none")]
    held: Option<String>,
    /// held as one that may be there, or half typed: it doesn't go back into the box
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    maybe: bool,
}

/// `conv` is empty while its conversation has no name yet.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct To { pane: String, pid: u64, agent: String, conv: String }

impl To {
    fn read(target: &Value) -> Option<Self> { serde_json::from_value(target.clone()).ok().filter(|to| *to != Self::default()) }

    /// The shell and its pane outlast an agent started there by hand: the next one has another conversation.
    fn is(&self, now: &Self) -> bool {
        (&self.pane, self.pid, &self.agent) == (&now.pane, now.pid, &now.agent) && (self.conv.is_empty() || self.conv == now.conv)
    }

    /// The same agent on the same conversation, started again for another model.
    fn goes_on_as(&self, now: &Self) -> bool {
        self.agent == now.agent && (self.conv.is_empty() || self.conv == now.conv)
            && now.pane.strip_prefix('%').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            && crate::switching::took_over((&now.pane, now.pid), (&self.pane, self.pid), &self.conv)
    }
}

const AN_EARLIER_START: &str = "This was written before Mallee was started again. Look before you send it.";
const ANOTHER_AGENT: &str = "This was written for an agent that has ended since. Look before you send it.";
const MAY_BE_THERE: &str = "This may have been sent already. Look before you send it again.";
const GIVEN_BACK: &str = "Nothing was sent this time. Look in the thread and the message box first.";

/// Asked with the name the thread has now, and nobody writes until it is answered.
type May<'a> = &'a dyn Fn(&str) -> Result<(), Value>;

impl Words {
    pub fn new(dir: PathBuf, run: String) -> Self {
        use std::os::unix::fs::PermissionsExt;
        // (made by an earlier mallee, others can look into it. Where this fails so does every write, which says why)
        let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)));
        let added = Files::new(dir.with_file_name("web-files"));
        Self { dir, run, names: Mutex::default(), counts: Mutex::default(), went: Mutex::default(), added }
    }

    /// One more in this thread's box. Refused, it isn't kept.
    pub fn adds(&self, thread: &str, file: &Added, may: May) -> Result<(), Value> {
        let told = self.change_if(thread, may, |k, _| {
            if k.files.len() >= MOST { return Err(super::refused(&format!("At most {MOST} files go with one message."), "unsupported")); }
            k.adds([file.clone()]);
            Ok(())
        });
        if told.is_err() { self.added.remove(file); }
        told
    }

    /// What goes with these words: of this thread alone, and all of it there still. Else nothing goes.
    pub(super) fn pictures(&self, thread: &str, ids: &[String]) -> Result<(), Value> {
        if ids.is_empty() {return Ok(())}
        let kept = read(&self.file(&self.now(thread))).map_err(|e| super::refused(&e, "changed"))?;
        if ids.len() > MOST || ids.iter().any(|id| !kept.file(id).is_some_and(|f|
            f.size <= super::added::BIG && super::added::story_picture(id, &f.name).is_some_and(|p| p.bytes == f.size))) {
            return Err(super::refused("Choose uploaded pictures from this conversation, up to 20 MB each.", "changed"));
        }
        Ok(())
    }

    fn goes(&self, k: &Kept, p: &Value) -> Result<Vec<Added>, Value> {
        let ids: Vec<&str> = p["files"].as_array().into_iter().flatten().map(|id| id.as_str().unwrap_or("")).collect();
        if ids.len() > MOST { return Err(super::refused(&format!("At most {MOST} files go with one message. Nothing was sent."), "unsupported")); }
        let found: Vec<Added> = ids.iter().map(|id| k.file(id).cloned().unwrap_or_else(|| Added { id: (*id).into(), name: "A file".into(), ..Default::default() })).collect();
        self.all_there(&found).map(|()| found)
    }

    fn all_there(&self, files: &[Added]) -> Result<(), Value> {
        let gone: Vec<&Added> = files.iter().filter(|f| !self.added.has(f)).collect();
        let Some(first) = gone.first() else { return Ok(()) };
        let mut no = super::refused(&format!("{} is no longer here. Add it again. Nothing was sent.", first.name), "changed");
        no["gone"] = json!(gone.iter().map(|f| &f.id).collect::<Vec<_>>());
        Err(no)
    }

    /// These words, which left the box under this key, as the agent gets them.
    pub fn typed(&self, thread: &str, key: &str, text: &str) -> Result<String, Value> {
        let k = read(&self.file(&self.now(thread))).map_err(|e| super::refused(&format!("Your words could not be read, so nothing was sent: {e}"), "unsaved"))?;
        // (never without its files, unsaid)
        let Some(s) = k.sent.iter().find(|s| s.key == key) else { return changed("These words are no longer kept here. Nothing was sent.") };
        Ok(self.added.typed(text, &s.files))
    }

    /// The first words of a fork, which are kept with the new thread and not here, as its agent gets them. And what goes with them.
    pub fn forks(&self, thread: &str, p: &Value, text: &str) -> Result<(String, Vec<Added>), Value> {
        let k = read(&self.file(&self.now(thread))).map_err(|e| super::refused(&format!("Your words could not be read, so nothing was sent: {e}"), "unsaved"))?;
        let files = self.goes(&k, p)?;
        Ok((self.added.typed(text, &files), files))
    }

    /// They went, so they leave the box.
    pub fn went_with(&self, thread: &str, files: &[Added]) -> Result<(), Value> {
        if files.is_empty() { return Ok(()); }
        self.change(thread, |k| { self.go(k, files); Ok(()) })
    }

    fn go(&self, k: &mut Kept, files: &[Added]) {
        k.files.retain(|f| files.iter().all(|gone| gone.id != f.id));
        for file in files {
            remember(&mut k.had, &file.id);
            self.added.sent(file);
        }
    }

    /// Lets go of the files that no words name any more. Is there a thread whose words can't be read, none of them.
    pub fn cleans(&self) {
        let (mut named, mut had, mut lost) = (HashSet::new(), HashSet::new(), false);
        let Ok(all) = std::fs::read_dir(&self.dir) else { return };
        for file in all {
            let Ok(file) = file else { return };
            // (beside them lie a lock, and what was set aside)
            if !file.file_name().to_str().is_some_and(|n| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit())) { continue; }
            let Ok(k) = read(&file.path()) else { return };
            named.extend(k.all_files().map(|f| f.id.clone()));
            had.extend(k.had);
            lost |= k.lost.is_some();
        }
        self.added.clean(&named, &had, lost);
    }

    /// The page's own words about them; `key` is that of what the person did, `may` whether this window can write there.
    /// None: not a method of these.
    pub fn asked(&self, method: &str, p: &Value, key: &str, stream: &str, may: May) -> Option<Result<Value, Value>> {
        let thread = p["thread"].as_str().unwrap_or("");
        let text = || p["text"].as_str().map(str::to_owned).ok_or(json!({"error": "There are no words."}));
        // (the last save of a window whose `kept` never arrived: refused, its words would be lost with it)
        if method == "draft" && p["over"].is_array() { let _ = self.sets_aside(thread); }
        Some(match method {
            "kept" => {
                // (one that can't be read is set aside here, for a `draft` with `over`, in `moved`, and nowhere else. The keys that were used are lost with it)
                if let Err(e) = self.sets_aside(thread) { return Some(Err(super::refused(&format!("Your words could not be read: {e}"), "unsaved"))); }
                self.change(thread, |k| {
                    for w in k.queue.iter_mut().filter(|w| w.run != self.run) { w.held.get_or_insert_with(|| AN_EARLIER_START.into()); }
                    // a window is gone that never heard what became of these: not used by now, they never will be
                    let (mut never, mut doubt) = (vec![], vec![]);
                    for key in p["mine"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|k| super::is_key(k)).take(100) {
                        k.unknown(key);
                        if k.doubtful(key) { doubt.push(key); }
                        if k.used(key) { continue; }
                        remember(&mut k.never, key);
                        never.push(key);
                    }
                    let queue: Vec<_> = k.queue.iter().map(|w| {
                        let mut told = json!({"id": w.id, "text": w.text});
                        if !w.files.is_empty() { told["files"] = json!(w.files); }
                        if let Some(held) = &w.held { told["held"] = json!(held); }
                        if w.maybe { told["maybe"] = json!(true); }
                        told
                    }).collect();
                    let sent: Vec<_> = k.sent.iter().map(|s| {
                        let mut told = json!({"key": s.key, "text": s.text, "seen": s.seen});
                        if !s.files.is_empty() { told["files"] = json!(s.files); }
                        if let Some(through) = s.through { told["through"] = json!(through); }
                        if let Some(why) = &s.failed {
                            told["failed"] = json!(why);
                            if let Some((run, to)) = &s.startup && *run == self.run { told["startup"] = json!(to); }
                            if let Some(age) = s.left.and_then(crate::acts::before_now) { told["age"] = json!(age); }
                        }
                        if let Some(from) = &s.from { told["from"] = json!(from); }
                        if let Some(with) = &s.with { told["with"] = json!(with); }
                        told
                    }).collect();
                    let mut told = json!({"draft": k.draft, "queue": queue, "sent": sent});
                    if !k.files.is_empty() { told["files"] = json!(k.files); }
                    if !never.is_empty() { told["never"] = json!(never); }
                    if !doubt.is_empty() { told["doubt"] = json!(doubt); }
                    if let Some(lost) = &k.lost { told["lost"] = json!(lost); }
                    Ok(told)
                })
            }
            "draft" => text().and_then(|mut text| {
                let ids = || p["unqueue"].as_array().into_iter().flatten().filter_map(Value::as_str);
                self.change_if(thread, may, |k, now| {
                    if self.older(stream, now, p) { return changed("Something was written after this. This draft was not kept."); }
                    for id in ids() {
                        let at = k.queue.iter().position(|w| w.id == id);
                        if let Some(at) = at && (!k.queue[at].maybe || p["anyway"] == true) {
                            let back = k.queue.remove(at);
                            k.given_back(&back.id);
                            k.adds(back.files.clone());
                            self.went.lock().unwrap().insert(back.id, (false, back.text, back.files));
                            continue;
                        }
                        // It was sent meanwhile, or taken back already, also by this window, which never heard so. The rest of the
                        // box is kept all the same: a window that closes says this once. (Not where that is written over what is there)
                        let known = at.map(|at| (true, k.queue[at].text.clone(), k.queue[at].files.clone())).or_else(|| self.went.lock().unwrap().get(id).cloned());
                        let Some((stands, words, files)) = known.filter(|_| p["over"].is_array()) else { return changed("This message may have been sent already, or doesn't wait any more. It stays where it is."); };
                        if !stands && holds(&k.draft, &words) { continue; }
                        // no more in the box: another window can have sent them since, so they don't go back there as unsent
                        text = without(text, &words);
                        if !stands && k.sent.iter().all(|s| s.key != id) { k.sent.push(Sent { key: id.into(), text: words, files, ..Default::default() }); }
                    }
                    // (before what they were sent with is let go of)
                    let back: Vec<Added> = p["files"].as_array().into_iter().flatten().filter_map(|id| k.file(id.as_str()?).cloned()).collect();
                    k.adds(back);
                    k.sent.retain(|s| !has(&p["done"], &s.key));
                    k.boxed(text, &p["left"], &p["over"])?;
                    Ok(if p["text"] == *k.draft { json!(true) } else { json!({"draft": k.draft}) })
                })
            }),
            // its id is the key: asked again, it is the same message
            "queue" => text().and_then(|text| self.change_if(thread, may, |k, now| {
                if text.trim().is_empty() && p["files"].as_array().is_none_or(Vec::is_empty) { return Err(json!({"error": "There are no words."})); }
                if k.doubtful(key) { return Err(super::maybe()); }
                if k.never.iter().any(|n| n == key) { return changed(GIVEN_BACK); }
                if k.used(key) { return Ok(json!({"id": key})); }
                if k.queue.len() >= 50 { return Err(json!({"error": "50 messages wait already."})); }
                let to = To::read(&p["target"]).ok_or(json!({"error": "Its agent doesn't run. Send this instead."}))?;
                let files = self.goes(k, p)?;
                k.files.retain(|f| files.iter().all(|gone| gone.id != f.id));
                remember(&mut k.past, key);
                if !self.older(stream, now, p) && let Some(draft) = p["draft"].as_str() { k.left_with(&text, draft, &p["over"]); }
                k.queue.push(Waiting { id: key.into(), text, files, to, run: self.run.clone(), held: None, maybe: false });
                Ok(json!({"id": key}))
            })),
            "unqueue" => self.change(thread, |k| {
                if let Some(at) = k.queue.iter().position(|w| p["id"] == *w.id) {
                    let back = k.queue.remove(at);
                    k.given_back(&back.id);
                    self.went.lock().unwrap().insert(back.id, (false, back.text, back.files));
                }
                Ok(json!(true))
            }),
            // out of the box; and it goes, unless other words here have it
            "unadd" => self.change_if(thread, may, |k, _| {
                let Some(at) = k.files.iter().position(|f| p["id"] == *f.id) else { return Ok(None) };
                let file = k.files.remove(at);
                Ok(Some(file).filter(|f| k.file(&f.id).is_none() && !k.had.contains(&f.id)))
            }).map(|gone| { if let Some(file) = gone { self.added.remove(&file); } json!(true) }),
            _ => return None,
        })
    }

    /// Whether this left its window before something that was written to this thread already.
    fn older(&self, stream: &str, thread: &str, p: &Value) -> bool {
        let Some(n) = p["n"].as_u64() else { return false };
        let mut counts = self.counts.lock().unwrap();
        let last = counts.entry((stream.into(), thread.into())).or_default();
        if n < *last { return true; }
        *last = n;
        false
    }

    /// Words are about to be sent: they leave the box and are kept under their key, in one write. An error: nothing was
    /// written, so nothing may be typed. Nor where something is told: that is what is known of them.
    /// Those of a thread that begins are "new"'s until it is there (`began`).
    pub fn leaves(&self, thread: &str, p: &Value, key: &str, text: &str, stream: &str, may: May) -> Result<Option<Value>, Value> {
        self.change_if(thread, may, |k, now| {
            if k.doubtful(key) { return Ok(Some(super::maybe())); }
            if k.never.iter().any(|n| n == key) { return Err(super::refused(GIVEN_BACK, if thread == "new" || thread.starts_with("new:/") || thread.starts_with("new:@") { "not_started" } else { "changed" })); }
            // once from each place, whoever says it, also while nobody knows whether that arrived
            let with = p.get("with").and_then(|c| Choice::deserialize(c).ok());
            let goes_on = p["goes_on"].as_str().map(|at| (at.to_owned(), key.to_owned()));
            if goes_on.iter().any(|new| k.gone_on.iter().any(|was| new.0 == was.0 && new.1 != was.1)) { return Err(super::refused(crate::serve::WENT_ON, "went_on")); }
            if let Some(s) = k.sent.iter_mut().find(|s| s.key == key) {
                if p["startup"].is_string() { return changed("Check the waiting message before sending again."); }
                // (tried again, they can be there; and the box has gone on since)
                if s.failed.is_some() { self.all_there(&s.files)?; }
                if s.failed.take().is_some() {
                    s.with.clone_from(&with);
                    k.goes_on(goes_on);
                    return Ok(None);
                }
                return Ok(Some(s.through.map_or_else(super::maybe, |n| json!({"result": {"through": n}}))));
            }
            if k.used(key) { return Ok(Some(super::maybe())); }
            let files = self.goes(k, p)?;
            // Claim the exact unsent message once, even if two windows saw the same startup screen.
            if let Some(old) = p["startup"].as_str() {
                let to = k.sent.iter().find(|s| s.key == old && s.failed.is_some() && s.text == text && s.files == files)
                    .and_then(|s| s.startup.as_ref());
                if !has(&p["done"], old) || !to.is_some_and(|(run, to)| *run == self.run && To::read(&p["target"]).is_some_and(|now| to.is(&now))) {
                    return changed("The waiting message changed. Nothing was sent.");
                }
            }
            self.go(k, &files);
            remember(&mut k.past, key);
            k.goes_on(goes_on);
            let done = |s: &Sent| has(&p["done"], &s.key);
            let again = k.sent.iter().any(|s| done(s) && (s.unsure() || s.again));
            k.sent.retain(|s| !done(s));
            k.sent.push(Sent { key: key.into(), text: text.into(), files, seen: p["seen"].as_u64().unwrap_or(0), from: p["goes_on"].as_str().map(Into::into), again, left: crate::acts::before_now(p["again"].as_u64().unwrap_or(0)),
                with, ..Default::default() });
            if !self.older(stream, now, p) {
                match p["draft"].as_str() {
                    Some(draft) => k.left_with(text, draft, &p["over"]),
                    None => k.no_draft(text),
                }
            }
            Ok(None)
        })
    }

    /// What was answered to them. One at `rest` is told once its agent runs, and can still come back.
    pub fn heard(&self, thread: &str, key: &str, told: &Value, rest: bool) -> Result<(), Value> {
        self.change(thread, |k| {
            if let Some(s) = k.sent.iter_mut().find(|s| s.key == key) {
                if !rest { s.through = told["result"]["through"].as_u64(); }
            }
            if super::nothing_was_sent(told) { k.fails(key, told["error"].as_str().unwrap_or("Nothing was sent.")); }
            Ok(())
        })
    }

    /// The agent that was started for them was surely not told them.
    pub fn failed(&self, thread: &str, key: &str, why: &str, startup: &Value) -> Result<(), Value> {
        self.change(thread, |k| {
            k.fails(key, why);
            if let Some(s) = k.sent.iter_mut().find(|s| s.key == key && s.failed.is_some()) {
                s.startup = To::read(startup).map(|to| (self.run.clone(), to));
            }
            Ok(())
        })
    }

    /// It is there now, and its first words are its own.
    pub fn began(&self, draft_box: &str, thread: &str, key: &str, text: &str) -> Result<(), Value> {
        let files = read(&self.file(draft_box)).ok().and_then(|k| k.sent.into_iter().find(|s| s.key == key)).map(|s| s.files).unwrap_or_default();
        self.change(thread, |k| {
            // (told again, the page can have taken them out)
            if !k.used(key) {
                remember(&mut k.past, key);
                self.go(k, &files);
                k.sent.push(Sent { key: key.into(), text: text.into(), files, ..Default::default() });
            }
            Ok(())
        })?;
        self.sent_elsewhere(draft_box, thread, key)
    }

    pub fn sent_elsewhere(&self, from: &str, to: &str, key: &str) -> Result<(), Value> {
        let to = self.now(to);
        self.change_if(from, &|_| Ok(()), |k, now| {
            if now != to { k.sent.retain(|s| s.key != key); }
            Ok(())
        })
    }

    /// The first that waits, to be sent now. From here on it is held, until `settle` hears what came of it.
    /// `key` is that of the sending, not the message's own: used up here too.
    pub fn take(&self, thread: &str, id: &str, target: &Value, key: &str) -> Result<String, Value> {
        self.change(thread, |k| {
            if k.never.iter().any(|n| n == key) { return changed(GIVEN_BACK); }
            let Some(w) = k.queue.first_mut().filter(|w| w.id == id && w.held.is_none()) else {
                return changed("This message doesn't wait any more, or not as the first. Nothing was sent.");
            };
            let gone = self.all_there(&w.files).err();
            let why = if let Some(no) = &gone { no["error"].as_str().unwrap_or(MAY_BE_THERE) } else if w.run != self.run { AN_EARLIER_START } else if !To::read(target).is_some_and(|now| w.to.is(&now) || w.to.goes_on_as(&now)) { ANOTHER_AGENT } else { MAY_BE_THERE };
            w.held = Some(why.into());
            w.maybe = why == MAY_BE_THERE;
            let (goes, text, files) = (w.maybe, self.added.typed(&w.text, &w.files), w.files.clone());
            if goes { self.go(k, &files); }
            remember(&mut k.past, key);
            // (either way that is written down)
            Ok(if goes { Ok(text) } else { gone.clone().map_or_else(|| changed(why), Err) })
        })?
    }

    /// A thread has another name now: what was kept under the one before is this one's too.
    pub fn moved(&self, was: &str, now: &str) -> Result<(), String> {
        let (from, to) = (self.file(was), self.file(now));
        if was == now { return Ok(()); }
        let mut names = self.names.lock().unwrap();
        // (one that can't be read would leave the two apart, and the new name knowing of no loss)
        if from.exists() {
            self.aside(&from)?;
            self.aside(&to)?;
            self.join(&from, &to)?;
        }
        names.remove(now);
        // (told again by each window: it moved when the first one said so)
        if names.get(was).is_none_or(|n| n.0 != now) { names.insert(was.into(), (now.into(), Instant::now())); }
        let mut counts = self.counts.lock().unwrap();
        for ((stream, _), n) in counts.extract_if(|(_, thread), _| thread == was).collect::<Vec<_>>() {
            let last = counts.entry((stream, now.into())).or_default();
            *last = n.max(*last);
        }
        Ok(())
    }

    /// A thread is listed under this name: it has no other. One that goes by its pane can be of an agent started by hand in
    /// the shell of the one before, or a window that is a moment behind lists it so when it has its own name already.
    // ponytail: by time alone. An agent that got its name, an end and a successor within these 5 seconds leaves its words in
    // the next one's box (what waits doesn't go there, see To); what a window further behind writes is apart until it hears of
    // the new name. And of two in one shell that never got a name nothing tells the second from the first, not even To
    pub fn listed(&self, thread: &str) {
        let mut names = self.names.lock().unwrap();
        let behind = thread.rsplit('/').next().is_some_and(|name| name.starts_with("pane:")) && names.get(thread).is_some_and(|n| n.1.elapsed() < Duration::from_secs(5));
        // (such a window asks for its keys under this name: what was sent is known here too, and never given back as unsent)
        if !behind && names.contains_key(thread) && self.knows(&self.file(thread), &self.file(&named(&names, thread))).is_ok() { names.remove(thread); }
    }

    /// Every key that was used or given back in `other` is so in `file`.
    fn knows(&self, file: &Path, other: &Path) -> Result<(), String> {
        let _turn = files::turn(file)?;
        let (old, mut new) = (read(other)?, read(file)?);
        for key in old.past { remember(&mut new.past, &key); }
        for key in old.never { remember(&mut new.never, &key); }
        new.lost = new.lost.or(old.lost);
        new.goes_on(old.gone_on);
        drafts::keep(file, &new).map_err(|e| e.to_string())
    }

    /// The name this thread has now.
    pub fn now(&self, thread: &str) -> String { named(&self.names.lock().unwrap(), thread) }

    fn join(&self, from: &Path, to: &Path) -> Result<(), String> {
        let _turn = files::turn(to)?;
        let (old, mut new) = (read(from)?, read(to)?);
        // (cut off before the old one was removed, it comes again: nothing is there twice, nor what was taken back since. Or the page wrote on under the old name)
        if old.draft.contains(&new.draft) { new.draft = old.draft; }
        else if !new.draft.contains(&old.draft) { new.draft = [old.draft, new.draft].into_iter().filter(|d| !d.is_empty()).collect::<Vec<_>>().join("\n\n"); }
        for id in old.had { remember(&mut new.had, &id); }
        let mine: Vec<_> = old.files.into_iter().filter(|f| new.file(&f.id).is_none() && !new.had.contains(&f.id)).collect();
        new.files.splice(0..0, mine);
        new.queue.splice(0..0, old.queue.into_iter().filter(|o| new.queue.iter().all(|n| n.id != o.id) && !new.never.contains(&o.id)).collect::<Vec<_>>());
        // the same key in both: what is known of it, and never "not sent" where one doesn't say so
        for n in &mut new.sent {
            let Some(o) = old.sent.iter().find(|o| o.key == n.key) else { continue };
            n.through = n.through.or(o.through);
            if n.through.is_some() || o.failed.is_none() { n.failed = None; }
            n.again |= o.again;
            n.from = n.from.take().or_else(|| o.from.clone());
        }
        new.sent.splice(0..0, old.sent.into_iter().filter(|o| new.sent.iter().all(|n| n.key != o.key)).collect::<Vec<_>>());
        for key in old.past { remember(&mut new.past, &key); }
        for key in old.never { remember(&mut new.never, &key); }
        new.lost = new.lost.or(old.lost);
        new.goes_on(old.gone_on);
        drafts::keep(to, &new).and_then(|()| std::fs::remove_file(from)).map_err(|e| e.to_string())
    }

    pub fn settle(&self, thread: &str, id: &str, told: &Value) -> Result<(), Value> {
        self.change(thread, |k| {
            if let Some(at) = k.queue.iter().position(|w| w.id == id && told.get("result").is_some()) {
                let sent = k.queue.remove(at);
                self.went.lock().unwrap().insert(sent.id, (true, sent.text, sent.files));
            }
            if let Some(w) = k.queue.iter_mut().find(|w| w.id == id) {
                w.held = match told["code"].as_str() {
                    Some("maybe") => Some(MAY_BE_THERE.into()),
                    // these don't pass by themselves: the person has to do something there first
                    Some("draft" | "own_screen") => Some(told["error"].as_str().unwrap_or(MAY_BE_THERE).into()),
                    _ if super::nothing_was_sent(told) => None,
                    // (it can be half typed: the person looks)
                    _ => Some(told["error"].as_str().unwrap_or(MAY_BE_THERE).into()),
                };
                w.maybe = !super::nothing_was_sent(told);
            }
            Ok(())
        })
    }

    /// Whether a message waits there, by the name it has now. One can, where that can't be read.
    /// Whether this one that waits has files with it.
    pub fn carries(&self, thread: &str, id: &str) -> bool { read(&self.file(&self.now(thread))).is_ok_and(|k| k.queue.iter().any(|w| w.id == id && !w.files.is_empty())) }

    pub fn waits(&self, thread: &str) -> bool { read(&self.file(thread)).map_or(true, |k| !k.queue.is_empty()) }

    /// Look only in boxes whose rows could be folded. Asking for "kept" here would settle keys on the window's behalf.
    pub fn moves(&self, rows: &mut [crate::api::side::Row], moves: Vec<(String, String)>) {
        if moves.is_empty() { return; }
        let moves: HashMap<_, _> = moves.into_iter().collect();
        let sources: HashSet<_> = moves.values().collect();
        for row in rows {
            let Some(id) = &row.address else { continue };
            row.moved_from = moves.get(id).filter(|from| from.contains(':')).cloned();
            if sources.contains(id) {
                row.unsent = read(&self.file(id)).map_or(true, |k|
                    !k.draft.trim().is_empty() || !k.files.is_empty() || !k.queue.is_empty()
                        || k.sent.iter().any(|s| s.through.is_none() || s.failed.is_some()));
            }
        }
    }

    /// How many messages wait for it, whether words or files stand in its box, and a mark that is another once either is; can they not
    /// be read, some may.
    pub fn left(&self, thread: &str) -> (usize, bool, String) {
        let Ok(k) = read(&self.file(thread)) else { return (0, true, "unread".into()) };
        let ids = |files: &[Added]| files.iter().map(|f| f.id.clone()).collect::<Vec<_>>();
        let all = json!([k.draft, ids(&k.files), k.queue.iter().map(|w| (&w.id, &w.text, ids(&w.files))).collect::<Vec<_>>()]);
        let boxed = !k.draft.trim().is_empty() || !k.files.is_empty();
        (k.queue.len(), boxed, Sha256::digest(all.to_string()).iter().take(8).map(|b| format!("{b:02x}")).collect())
    }

    fn sets_aside(&self, thread: &str) -> Result<(), String> {
        if thread.is_empty() { return Ok(()); }
        let names = self.names.lock().unwrap();
        self.aside(&self.file(&named(&names, thread)))
    }

    /// Begun anew where it can't be read, and written down in the same step that it was: also the next window is told so.
    /// Whoever calls it holds the names.
    fn aside(&self, file: &Path) -> Result<(), String> {
        let _turn = files::turn(file)?;
        if read(file).is_ok() { return Ok(()); }
        drafts::keep(file, &Kept { lost: Some(crate::local_http::key()?), ..drafts::kept(file) }).map_err(|e| e.to_string())
    }

    fn file(&self, thread: &str) -> PathBuf { self.dir.join(crate::hex(&Sha256::digest(thread))) }

    fn change<T>(&self, thread: &str, f: impl FnOnce(&mut Kept) -> Result<T, Value>) -> Result<T, Value> { self.change_if(thread, &|_| Ok(()), |k, _| f(k)) }

    /// Read and written back in one step, with no other window's change between and under the name the thread has now. An
    /// error, also of `f`, which is told that name: it is as it was.
    fn change_if<T>(&self, thread: &str, may: May, f: impl FnOnce(&mut Kept, &str) -> Result<T, Value>) -> Result<T, Value> {
        if thread.is_empty() { return Err(super::refused("No thread is named. Nothing was sent.", "gone")); }
        let unsaved = |e: String| super::refused(&format!("Your words could not be saved, so nothing was sent: {e}"), "unsaved");
        let names = self.names.lock().unwrap();
        let thread = named(&names, thread);
        let file = self.file(&thread);
        let _turn = files::turn(&file).map_err(unsaved)?;
        may(&thread)?;
        let was = read(&file).map_err(unsaved)?;
        let mut now = was.clone();
        let told = f(&mut now, &thread)?;
        if now != was { drafts::keep(&file, &now).map_err(|e| unsaved(e.to_string()))?; }
        Ok(told)
    }
}

impl Kept {
    fn all_files(&self) -> impl Iterator<Item = &Added> { self.files.iter().chain(self.queue.iter().flat_map(|w| &w.files)).chain(self.sent.iter().flat_map(|s| &s.files)) }

    /// One of this thread's, by its id.
    fn file(&self, id: &str) -> Option<&Added> { self.all_files().find(|f| f.id == id) }

    /// Into the box, each once.
    fn adds(&mut self, files: impl IntoIterator<Item = Added>) {
        for file in files { if self.files.iter().all(|f| f.id != file.id) { self.files.push(file); } }
    }

    /// Whether words went under this key, or wait under it.
    fn used(&self, key: &str) -> bool { self.past.iter().any(|k| k == key) || self.sent.iter().any(|s| s.key == key) || self.queue.iter().any(|w| w.id == key) }

    /// Its words are here, in one of the two.
    fn stands(&self, key: &str) -> bool { self.sent.iter().any(|s| s.key == key) || self.queue.iter().any(|w| w.id == key) }

    /// Asked for after a file was lost, and its words are not here: nobody knows what became of them.
    fn doubtful(&self, key: &str) -> bool { self.lost.is_some() && !self.stands(key) && self.past.iter().any(|k| k == key) && self.never.iter().any(|k| k == key) }

    /// Where a file was lost, a key that isn't known can have been used: so it is from now on, and it never goes.
    fn unknown(&mut self, key: &str) { if self.lost.is_some() && !self.used(key) && !self.never.iter().any(|k| k == key) { self.given_back(key); } }

    /// Out of the queue, and it never goes from there. It stays used: whoever took it back can have sent its words since, so
    /// no window is told that they surely never went.
    fn given_back(&mut self, key: &str) {
        remember(&mut self.past, key);
        remember(&mut self.never, key);
    }

    /// What is in the box now. `left`: words of the page that went before and that it has no answer about. Those that are not
    /// here by now go back into the box, before the rest, and never go. So they are in one place, whichever arrives, and in
    /// whatever order. `over`: see `joined`.
    fn boxed(&mut self, draft: String, left: &Value, over: &Value) -> Result<(), Value> {
        let mut all = vec![];
        for w in left.as_array().into_iter().flatten() {
            let (Some(key), Some(words)) = (w["key"].as_str().filter(|k| super::is_key(k)), w["text"].as_str()) else { return Err(super::refused("Words on their way were not named. This draft was not kept.", "unsupported")) };
            self.unknown(key);
            match (self.used(key), self.never.iter().any(|k| k == key)) {
                // taken back, or a file was lost: nobody knows what became of them, so they stand beside the box
                (true, true) if !self.stands(key) => self.sent.push(Sent { key: key.into(), text: words.into(), ..Default::default() }),
                // they went, and stand nowhere now but in the box: another window put them back there, and this one takes them
                // for its own old text
                (true, false) if !self.stands(key) && holds(&self.draft, words) && !holds(&draft, words) => all.push(words.to_owned()),
                (true, _) => {}
                (false, _) => { remember(&mut self.never, key); all.push(words.to_owned()); }
            }
        }
        all.push(draft);
        all.retain(|t| !t.is_empty());
        let said = all.join("\n\n");
        self.draft = match texts(over) {
            Some(over) => joined(&self.draft, &over, &said),
            None => said,
        };
        Ok(())
    }

    /// `text` leaves the box to be sent or to wait, and `draft` is what its window has left there. With `over` another one's
    /// words stay, as with a draft; but where `draft` stood there already, beside what goes now, that is no draft said again.
    fn left_with(&mut self, text: &str, draft: &str, over: &Value) {
        let Some(over) = texts(over) else { return self.draft = draft.into() };
        let mut now = joined(&self.draft, &over, draft);
        if now == self.draft && !holds(draft, text) && over.iter().any(|o| holds(o, text)) { now = without(now, text); }
        self.draft = now;
    }

    /// These words were surely not sent: said so with them, and whoever wants to go on from there can.
    fn fails(&mut self, key: &str, why: &str) {
        let Some(s) = self.sent.iter_mut().find(|s| s.key == key) else { return };
        s.fails(why);
        if s.failed.is_some() { self.gone_on.retain(|g| g.1 != key); }
    }

    /// The last thousand, as with the keys.
    fn goes_on(&mut self, from: impl IntoIterator<Item = (String, String)>) {
        for new in from { if !self.gone_on.contains(&new) { self.gone_on.push(new); } }
        self.gone_on.drain(..self.gone_on.len().saturating_sub(1000));
    }

    /// These words are no draft any more, if they are all of it.
    fn no_draft(&mut self, text: &str) { if self.draft.trim() == text.trim() { self.draft.clear(); } }
}

/// Whether these words stand there in one piece.
fn holds(text: &str, words: &str) -> bool { !words.trim().is_empty() && format!("\n\n{text}\n\n").contains(&format!("\n\n{words}\n\n")) }

/// Where they stand there in one piece, the last time: gone.
fn without(text: String, words: &str) -> String {
    // (a message of files alone has none)
    if words.trim().is_empty() { return text; }
    let all = format!("\n\n{text}\n\n");
    let Some((before, after)) = all.rsplit_once(&format!("\n\n{words}\n\n")) else { return text };
    [before, after].map(|part| part.trim_matches('\n')).into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")
}

fn texts(over: &Value) -> Option<Vec<&str>> { Some(over.as_array()?.iter().filter_map(Value::as_str).collect()) }

/// What is in the box once a window has written `said` over one of `over`, which are all the texts it knows of here. Is it
/// none of these by now, another window wrote: its words stay, before those that were said. Only what this one wrote before
/// and has changed since goes, where it stands in one piece, and a paragraph it had before and still has stands once. One that
/// both wrote stands twice: without it the other's words could say something else. Those of `said` stay together.
fn joined(now: &str, over: &[&str], said: &str) -> String {
    if over.contains(&now) { return said.into(); }
    let all = format!("\n\n{now}\n\n");
    // (it is there: said again, or another one put it there)
    if holds(now, said) { return now.into(); }
    let own = over.iter().filter(|o| !o.trim().is_empty()).filter_map(|o| all.split_once(&format!("\n\n{o}\n\n")).map(|parts| (o.len(), parts))).max_by_key(|(len, _)| *len);
    let (before, after) = own.map_or((all.as_str(), ""), |(_, parts)| parts);
    let mut both: Vec<_> = said.split("\n\n").filter(|p| over.iter().any(|o| holds(o, p))).collect();
    let mut rest = |part: &str| part.trim_matches('\n').split("\n\n").filter(|p| both.iter().position(|b| b == p).map(|at| both.swap_remove(at)).is_none()).collect::<Vec<_>>().join("\n\n");
    let parts = [rest(before), said.to_owned(), rest(after)];
    parts.into_iter().filter(|p| !p.trim().is_empty()).collect::<Vec<_>>().join("\n\n")
}

fn named(names: &HashMap<String, (String, Instant)>, thread: &str) -> String {
    let mut now = thread;
    while let Some((next, _)) = names.get(now) { now = next; }
    now.into()
}

/// Not begun anew where it can't be read: a key that was used can be in it.
fn read(file: &Path) -> Result<Kept, String> {
    match std::fs::read(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
        was => serde_json::from_slice(&was.map_err(|e| e.to_string())?).map_err(|e| e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANY: May = &|_| Ok(());

    #[test]
    fn a_message_that_waits_goes_once_and_in_its_turn() {
        let dir = tempfile::tempdir().unwrap();
        let run = |run: &str| Words::new(dir.path().join("words"), run.into());
        let words = || run("today");
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": "c1", "machine": "here"});
        let ask = |method: &str, p: Value, key: &str| words().asked(method, &p, key, "", ANY).unwrap();
        let queue = || ask("kept", json!({"thread": "claude:c1"}), "").unwrap()["queue"].clone();
        for (key, text) in [("first-one", "Fix the cart"), ("first-one", "Fix the cart"), ("second-one", "Then the search")] {
            assert_eq!(ask("queue", json!({"thread": "claude:c1", "text": text, "target": target}), key), Ok(json!({"id": key})));
        }
        assert_eq!(queue(), json!([{"id": "first-one", "text": "Fix the cart"}, {"id": "second-one", "text": "Then the search"}]));
        assert!(ask("queue", json!({"thread": "claude:c1", "text": "At rest"}), "third-one").is_err());
        let take = |id: &str| words().take("claude:c1", id, &target, "send-it-one");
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
        // another conversation in the same shell, or one that has no name yet: an agent started there by hand since
        for conv in ["c2", ""] {
            let next = To::read(&json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": conv})).unwrap();
            let (named, unnamed) = (To::read(&target).unwrap(), To { conv: String::new(), ..next.clone() });
            assert!(!named.is(&next) && unnamed.is(&next) && unnamed.is(&named));
        }
        // its agent ended and another runs there
        let another = json!({"pane": "%1", "pid": 8, "agent": "claude", "conv": "c1", "machine": "here"});
        assert_eq!(words().take("claude:c1", "second-one", &another, "send-it-one"), changed(ANOTHER_AGENT));
        assert_eq!(queue()[0]["held"], ANOTHER_AGENT);
        assert!(take("second-one").is_err(), "nor to the first one later");
        ask("unqueue", json!({"thread": "claude:c1", "id": "second-one"}), "").unwrap();
        assert_eq!(queue(), json!([]));

        // tomorrow, to the same agent: neither by itself nor looking as if it would go
        for id in ["fourth-one", "fifth-one"] { ask("queue", json!({"thread": "claude:c1", "text": id, "target": target}), id).unwrap(); }
        assert_eq!(run("tomorrow").take("claude:c1", "fourth-one", &target, "send-it-one"), changed(AN_EARLIER_START));
        let kept = run("tomorrow").asked("kept", &json!({"thread": "claude:c1"}), "", "", ANY).unwrap().unwrap();
        assert_eq!((&kept["queue"][0]["held"], &kept["queue"][1]["held"]), (&json!(AN_EARLIER_START), &json!(AN_EARLIER_START)));
    }

    #[test]
    fn files_go_with_their_words_and_come_back_with_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut page = page(&dir);
        let put = |page: &Page, name: &str| {
            let file = page.words.added.receive(name, 1, |f| std::io::Write::write_all(f, b"x")).unwrap();
            page.words.adds(page.thread, &file, ANY).unwrap();
            file
        };
        let ids = |list: Value| list.as_array().into_iter().flatten().map(|f| f["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": "c1"});
        let (mug, texts) = (put(&page, "mug.pdf"), put(&page, "texts.csv"));
        page.ask("a", "draft", "", json!({"text": "Like this", "n": 1})).unwrap();
        page = page.again();
        assert_eq!(ids(page.kept("files")), [&*mug.id, &texts.id], "a draft says nothing of them, and they stay");
        // with the words, and only those that were named
        assert_eq!(page.ask("a", "say", "press-one", json!({"text": "", "draft": "", "files": [mug.id]})), Ok(GO));
        assert_eq!((ids(page.kept("files")), ids(page.kept("sent")[0]["files"].clone())), (vec![texts.id.clone()], vec![mug.id.clone()]));
        let typed = page.words.typed(page.thread, "press-one", "").unwrap();
        assert!(typed.starts_with(&format!("mug.pdf ({}): /", mug.id)) && typed.ends_with(&format!("/web-files/{}.pdf", mug.id)), "{typed}");
        // not sent after all: back into the box, in the write that lets the words go
        page.heard("press-one", json!({"error": "Busy.", "code": "busy"}));
        page.ask("a", "draft", "", json!({"text": "", "done": ["press-one"], "files": [mug.id], "n": 2})).unwrap();
        assert_eq!((ids(page.kept("files")), page.kept("sent")), (vec![texts.id.clone(), mug.id.clone()], json!([])));
        // one waits with its file, and is taken back with it
        page.ask("a", "queue", "wait-one", json!({"text": "", "target": target, "files": [texts.id]})).unwrap();
        assert_eq!((ids(page.kept("files")), ids(page.kept("queue")[0]["files"].clone())), (vec![mug.id.clone()], vec![texts.id.clone()]));
        page.ask("a", "draft", "", json!({"text": "", "unqueue": ["wait-one"], "n": 3})).unwrap();
        assert_eq!((ids(page.kept("files")), page.kept("queue")), (vec![mug.id.clone(), texts.id.clone()], json!([])));
        page.ask("a", "queue", "wait-two", json!({"text": "These", "target": target, "files": [texts.id]})).unwrap();
        assert!(page.words.take(page.thread, "wait-two", &target, "send-two").unwrap().starts_with(&format!("These\n\ntexts.csv ({}): /", texts.id)));
        // another thread's, a path, one that is gone, too many: nothing goes, and the words aren't used up
        page.words.added.remove(&mug);
        for (files, gone) in [(json!([mug.id]), json!([mug.id])), (json!(["../../etc/passwd"]), json!(["../../etc/passwd"])), (json!([7]), json!([""])), (json!(vec![&texts.id; 11]), Value::Null)] {
            let before = page.kept("sent");
            let no = page.ask("a", "say", "press-two", json!({"text": "Look", "files": files})).unwrap_err();
            assert_eq!(no["gone"], gone);
            assert!(super::super::nothing_was_sent(&no) && page.kept("sent") == before);
        }
        let other = page.words.leaves("claude:c2", &json!({"files": [texts.id]}), "press-three", "Look", "", ANY);
        assert_eq!(other.unwrap_err()["code"], "changed");
        assert_eq!(page.ask("a", "say", "press-two", json!({"text": "Look"})), Ok(GO));
    }

    #[test]
    fn a_look_before_a_delete_knows_of_added_files_too() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let put = || {
            let file = page.words.added.receive("mug.pdf", 1, |f| std::io::Write::write_all(f, b"x")).unwrap();
            page.words.adds(page.thread, &file, ANY).unwrap();
            file
        };
        let look = || page.words.left(page.thread);
        let none = look();
        let one = put();
        let boxed = look();
        assert!(!none.1 && boxed.1 && none.2 != boxed.2, "files alone are a draft");
        let two = put();
        assert_ne!(look().2, boxed.2);
        // of two that wait with the same words, each has its own
        let marks = [&one, &two].map(|file| {
            page.ask("a", "queue", &format!("wait-{}", file.id), json!({"text": "", "target": {"pane": "%1", "pid": 7, "agent": "claude"}, "files": [file.id]})).unwrap();
            look()
        });
        assert_eq!(((marks[0].0, marks[0].1), (marks[1].0, marks[1].1)), ((1, true), (2, false)));
        assert_ne!(marks[0].2, marks[1].2);
    }

    #[test]
    fn a_file_taken_out_is_gone_unless_words_have_it_and_a_thread_that_begins_keeps_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let put = |thread: &str| {
            let file = page.words.added.receive("a.pdf", 1, |f| std::io::Write::write_all(f, b"x")).unwrap();
            page.words.adds(thread, &file, ANY).map(|()| file)
        };
        let (one, two) = (put(page.thread).unwrap(), put(page.thread).unwrap());
        page.ask("a", "say", "press-one", json!({"text": "Look", "files": [two.id]})).unwrap();
        page.ask("a", "draft", "", json!({"text": "", "files": [two.id]})).unwrap();
        for file in [&one, &two, &one] { page.ask("a", "unadd", "", json!({"id": file.id})).unwrap(); }
        assert_eq!((page.words.added.has(&one), page.words.added.has(&two), page.kept("files")), (false, true, Value::Null));
        for _ in 0..MOST { put(page.thread).unwrap(); }
        assert_eq!(put(page.thread).unwrap_err()["code"], "unsupported");

        let plan = put("new").unwrap();
        page.words.leaves("new", &json!({"files": [plan.id]}), "start-one", "Plan the shop", "", ANY).unwrap();
        page.words.began("new", "claude:c3", "start-one", "Plan the shop").unwrap();
        assert_eq!(page.words.typed("claude:c3", "start-one", "Plan the shop").unwrap().lines().count(), 3);
        page.words.moved("claude:c3", "claude:c4").unwrap();
        assert_eq!(page.words.typed("claude:c4", "start-one", "Plan the shop").unwrap().lines().count(), 3);
        assert_eq!(page.words.typed("new", "start-one", "Plan the shop").unwrap_err()["code"], "changed", "never without its file, unsaid");

        let source = "new:/srv/shop";
        let other = put("new:/srv/other").unwrap();
        let plan = put(source).unwrap();
        page.words.leaves(source, &json!({"files": [plan.id]}), "start-scoped", "Plan the shop", "", ANY).unwrap();
        page.words.began(source, "claude:scoped", "start-scoped", "Plan the shop").unwrap();
        let thread = read(&page.words.file("claude:scoped")).unwrap();
        assert!(thread.file(&plan.id).is_some());
        assert!(thread.file(&other.id).is_none());
        assert!(read(&page.words.file("new:/srv/other")).unwrap().file(&other.id).is_some());

        // long ago: what a box, or words that are still kept, name stays; and all of it where some words can't be read
        let old = |file: &Added| std::fs::File::open(page.words.added.dir.join(format!("{}.pdf", file.id))).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(90 * 86_400)).unwrap();
        let stray = page.words.added.receive("b.pdf", 1, |f| std::io::Write::write_all(f, b"x")).unwrap();
        for file in [&two, &plan, &stray] { old(file); }
        let broken = page.words.dir.join("a".repeat(64));
        std::fs::write(&broken, "{").unwrap();
        page.words.cleans();
        assert!(page.words.added.has(&stray));
        std::fs::remove_file(&broken).unwrap();
        page.words.cleans();
        assert_eq!([&two, &plan, &stray].map(|f| page.words.added.has(f)), [true, true, false]);
    }

    #[test]
    fn what_was_kept_goes_with_the_thread_to_its_new_name() {
        let dir = tempfile::tempdir().unwrap();
        let words = Words::new(dir.path().join("words"), "today".into());
        let ask = |method: &str, p: Value, key: &str| words.asked(method, &p, key, "", ANY).unwrap().unwrap();
        let wait = |thread: &str, id: &str| ask("queue", json!({"thread": thread, "text": id, "target": {"pane": "%1", "pid": 7, "agent": "claude"}}), id);
        ask("draft", json!({"thread": "pane:7:%1", "text": "Is the cart"}), "");
        let one = words.left("pane:7:%1");
        wait("pane:7:%1", "older-one");
        let two = words.left("pane:7:%1");
        assert_eq!(((one.0, one.1), (two.0, two.1)), ((0, true), (1, true)));
        assert!(one.2 != two.2 && two == words.left("pane:7:%1") && words.left("claude:none").0 == 0);
        ask("draft", json!({"thread": "claude:c1", "text": "And the search"}), "");
        wait("claude:c1", "newer-one");
        for _ in 0..2 { words.moved("pane:7:%1", "claude:c1").unwrap(); }
        assert_eq!(ask("kept", json!({"thread": "claude:c1"}), "")["draft"], "Is the cart\n\nAnd the search");
        // a page that hasn't heard the new name yet writes on under the old one
        for text in ["Is the cart\n\nAnd the search too", "Is the cart"] {
            ask("draft", json!({"thread": "pane:7:%1", "text": text}), "");
            words.moved("pane:7:%1", "claude:c1").unwrap();
        }
        // both names are the one thread from the first move on
        for thread in ["claude:c1", "pane:7:%1"] {
            assert_eq!(ask("kept", json!({"thread": thread}), ""),
                json!({"draft": "Is the cart", "queue": [{"id": "older-one", "text": "older-one"}, {"id": "newer-one", "text": "newer-one"}], "sent": []}));
        }
    }

    /// One thread's words, as a page has them: what it asks, and what it is told of them.
    struct Page { words: Words, thread: &'static str }

    impl Page {
        fn ask(&self, stream: &str, method: &str, key: &str, mut p: Value) -> Result<Value, Value> {
            p["thread"] = json!(self.thread);
            if method != "say" { return self.words.asked(method, &p, key, stream, ANY).unwrap(); }
            self.words.leaves(self.thread, &p, key, p["text"].as_str().unwrap(), stream, ANY).map(|told| told.unwrap_or_default())
        }
        fn kept(&self, field: &str) -> Value { self.ask("", "kept", "", json!({})).unwrap()[field].clone() }
        fn heard(&self, key: &str, told: Value) { self.words.heard(self.thread, key, &told, false).unwrap(); }
        /// mallee is started again
        fn again(self) -> Self { Self { words: Words::new(self.words.dir, "tomorrow".into()), ..self } }
    }

    fn page(dir: &tempfile::TempDir) -> Page { Page { words: Words::new(dir.path().join("words"), "today".into()), thread: "claude:c1" } }

    const GO: Value = Value::Null;

    #[test]
    fn moving_a_conversation_keeps_a_draft_or_failed_send_visible_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let p = page(&dir);
        let listed = |p: &Page| {
            let mut rows = [p.thread, "codex:c1", "codex:c2"].map(|id| serde_json::from_value(json!({
                "kind":"thread", "depth":1, "id":id, "name":"Cart", "project":"shop", "note":"",
                "pinned":false, "folded":false, "hidden":false, "count":0, "address":id
            })).unwrap());
            p.words.moves(&mut rows, vec![("codex:c2".into(), p.thread.into())]);
            assert_eq!(rows[2].moved_from.as_deref(), Some(p.thread));
            assert!(rows[0].moved_from.is_none() && rows[1].moved_from.is_none() && !rows[1].unsent);
            rows[0].unsent
        };
        assert!(!listed(&p));
        p.ask("", "draft", "", json!({"text":"Keep this"})).unwrap();
        assert!(listed(&p));
        p.ask("", "say", "cart-123", json!({"text":"Keep this"})).unwrap();
        p.words.failed(p.thread, "cart-123", "Not sent", &Value::Null).unwrap();
        assert!(listed(&p.again()));
    }

    #[test]
    fn words_that_were_sent_stand_beside_the_draft_until_the_page_takes_them_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut page = page(&dir);
        page.ask("a", "draft", "", json!({"text": "Fix the cart", "n": 1})).unwrap();
        let say = |page: &Page, key: &str, text: &str, more: Value| {
            let mut p = json!({"text": text, "draft": "", "seen": 3});
            for (k, v) in more.as_object().into_iter().flatten() { p[k] = v.clone(); }
            page.ask("a", "say", key, p)
        };
        assert_eq!(say(&page, "press-one", "Fix the cart", json!({"draft": "Then", "n": 2})), Ok(GO));
        // mallee ended there, typed or not: nobody knows, and it is never typed a second time
        page = page.again();
        let one = json!({"key": "press-one", "text": "Fix the cart", "seen": 3});
        assert_eq!((page.kept("draft"), page.kept("sent")), (json!("Then"), json!([one])));
        assert_eq!(say(&page, "press-one", "Fix the cart", Value::Null), Ok(super::super::maybe()));
        assert_eq!((page.kept("draft"), page.kept("sent")), (json!("Then"), json!([one])));
        // a good answer is known from then on
        page.heard("press-one", json!({"result": {"through": 4}}));
        assert_eq!(page.kept("sent")[0]["through"], 4);
        assert_eq!(say(&page, "press-one", "Fix the cart", Value::Null), Ok(json!({"result": {"through": 4}})));

        // half typed it may be, a sure refusal it is; tried again under its key it is neither, and the box has gone on
        say(&page, "press-two", "Then the search", Value::Null).unwrap();
        page.heard("press-two", json!({"error": "The prompt changed after paste."}));
        assert_eq!(page.kept("sent")[1], json!({"key": "press-two", "text": "Then the search", "seen": 3}));
        page.heard("press-two", super::super::lost());
        assert_eq!(page.kept("sent")[1]["failed"], super::super::lost()["error"]);
        page.ask("a", "draft", "", json!({"text": "More"})).unwrap();
        assert_eq!(say(&page, "press-two", "Then the search", Value::Null), Ok(GO));
        assert_eq!((page.kept("draft"), page.kept("sent")[1].get("failed")), (json!("More"), None));

        // sent again under another key: the one before may have arrived, so this one is never surely unsent
        assert_eq!(say(&page, "press-three", "Then the search", json!({"done": ["press-two", "press-one", "no-such-one"]})), Ok(GO));
        page.heard("press-three", super::super::lost());
        assert_eq!(page.kept("sent"), json!([{"key": "press-three", "text": "Then the search", "seen": 3}]));
        assert_eq!(say(&page, "press-two", "Then the search", Value::Null), Ok(super::super::maybe()), "its key was used");
        // out in the same write as the box
        page.ask("a", "draft", "", json!({"text": "Then the search, please", "done": ["press-three"]})).unwrap();
        assert_eq!((page.kept("draft"), page.kept("sent")), (json!("Then the search, please"), json!([])));
        // a page that doesn't say what is left
        for (text, left) in [("Something else", "Then the search, please"), ("Then the search, please\n", "")] {
            page.ask("a", "say", &format!("no-draft-{}", text.len()), json!({"text": text})).unwrap();
            assert_eq!(page.kept("draft"), left);
        }
    }

    #[test]
    fn what_hung_on_its_way_does_not_bring_words_back() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        page.ask("a", "draft", "", json!({"text": "Fix the cart", "n": 1})).unwrap();
        page.ask("a", "say", "press-one", json!({"text": "Fix the cart", "draft": "", "n": 3})).unwrap();
        // its window is gone by now
        assert_eq!(page.ask("a", "draft", "", json!({"text": "Fix the ca", "n": 2, "done": ["press-one"]})).unwrap_err()["code"], "changed");
        assert_eq!((page.kept("draft"), page.kept("sent")[0]["key"].clone()), (json!(""), json!("press-one")));
        // a say that a later draft overtook still goes, and that is the box
        page.ask("a", "draft", "", json!({"text": "And then", "n": 5})).unwrap();
        assert_eq!(page.ask("a", "say", "press-two", json!({"text": "The search", "draft": "", "n": 4})), Ok(GO));
        assert_eq!((page.kept("draft"), page.kept("sent")[1]["key"].clone()), (json!("And then"), json!("press-two")));
        // the next window counts anew
        page.ask("b", "draft", "", json!({"text": "And then this", "n": 1})).unwrap();
        // it knows of keys the server never saw: they never go, however late they come, and it is told so each time
        for _ in 0..2 { assert_eq!(page.ask("b", "kept", "", json!({"mine": ["press-two", "press-late", "queue-late"]})).unwrap()["never"], json!(["press-late", "queue-late"])); }
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
        for (method, key) in [("say", "press-late"), ("queue", "queue-late")] {
            assert_eq!(page.ask("a", method, key, json!({"text": "The search", "draft": "", "target": target, "n": 9})).unwrap_err()["code"], "changed");
        }
        assert_eq!((page.kept("draft"), page.kept("sent").as_array().unwrap().len(), page.kept("queue")), (json!("And then this"), 2, json!([])));
        // another window has the thread
        let no = page.words.asked("draft", &json!({"thread": "claude:c1", "text": "Old"}), "", "a", &|_| changed("Another window has it."));
        assert!(no.unwrap().is_err() && page.words.leaves("claude:c1", &json!({"draft": "Old"}), "press-old", "Old", "a", &|_| changed("Another window has it.")).is_err());
        assert_eq!((page.kept("draft"), page.kept("sent").as_array().unwrap().len()), (json!("And then this"), 2));
    }

    #[test]
    fn a_window_that_closes_loses_nothing_that_was_on_its_way() {
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
        for method in ["say", "queue"] {
            let send = |page: &Page| page.ask("a", method, "press-one", json!({"text": "Fix the cart", "draft": "", "target": target, "n": 2}));
            let close = |page: &Page| page.ask("a", "draft", "", json!({"text": "Then", "left": [{"key": "press-one", "text": "Fix the cart"}], "n": 3})).unwrap();
            let there = |page: &Page| page.kept(if method == "say" { "sent" } else { "queue" }).as_array().unwrap().len();
            let begin = |dir: &tempfile::TempDir| { let page = page(dir); page.ask("a", "draft", "", json!({"text": "Fix the cart", "n": 1})).unwrap(); page };
            // it arrived
            let dir = tempfile::tempdir().unwrap();
            let page = begin(&dir);
            send(&page).unwrap();
            close(&page);
            assert_eq!((page.kept("draft"), there(&page)), (json!("Then"), 1), "{method}");
            // it didn't, or comes after all: also asked of the next window
            let dir = tempfile::tempdir().unwrap();
            let page = begin(&dir);
            close(&page);
            assert_eq!((page.kept("draft"), there(&page)), (json!("Fix the cart\n\nThen"), 0), "{method}");
            assert_eq!(send(&page).unwrap_err()["code"], "changed");
            assert_eq!(page.ask("b", "kept", "", json!({"mine": ["press-one"]})).unwrap()["never"], json!(["press-one"]));
            assert_eq!((page.kept("draft"), there(&page)), (json!("Fix the cart\n\nThen"), 0), "{method}");
            // only that arrived which was sent: the box is as it was
            let dir = tempfile::tempdir().unwrap();
            let page = begin(&dir);
            assert_eq!((page.kept("draft"), there(&page)), (json!("Fix the cart"), 0));
        }
    }

    #[test]
    fn a_message_taken_back_is_in_one_place_when_nobody_heard_of_it() {
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
        for arrived in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let page = page(&dir);
            page.ask("a", "queue", "wait-one", json!({"text": "Fix the cart", "draft": "", "target": target, "n": 1})).unwrap();
            let back = || page.ask("a", "draft", "", json!({"text": "Fix the cart", "unqueue": ["wait-one"], "n": 2}));
            if arrived { back().unwrap(); }
            // the last save of a window that closes
            let close = |n: u64| page.ask("a", "draft", "", json!({"text": "And", "left": [{"key": "wait-one", "text": "Fix the cart"}], "n": n})).unwrap();
            close(3);
            // (whoever took them back can have sent them since: they stay in sight, and as doubtful)
            let now = if arrived { (json!([]), json!([{"key": "wait-one", "text": "Fix the cart", "seen": 0}])) } else { (json!([{"id": "wait-one", "text": "Fix the cart"}]), json!([])) };
            assert_eq!((page.kept("draft"), page.kept("queue"), page.kept("sent")), (json!("And"), now.0.clone(), now.1.clone()));
            // once, also when it is said again; and the take-back can come after all
            close(4);
            assert_eq!(back().unwrap_err()["code"], "changed");
            assert_eq!((page.kept("draft"), page.kept("queue"), page.kept("sent")), (json!("And"), now.0, now.1));
        }
    }

    #[test]
    fn a_message_another_window_took_back_is_never_said_to_be_unsent() {
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
        for (method, p) in [("unqueue", json!({"id": "wait-one"})), ("draft", json!({"text": "Fix the cart", "unqueue": ["wait-one"]}))] {
            let dir = tempfile::tempdir().unwrap();
            let page = page(&dir);
            let queue = || page.ask("a", "queue", "wait-one", json!({"text": "Fix the cart", "draft": "", "target": target}));
            queue().unwrap();
            let before = std::fs::read(page.words.file("claude:c1")).unwrap();
            page.ask("b", method, "", p).unwrap();
            page.ask("b", "say", "press-one", json!({"text": "Fix the cart", "draft": ""})).unwrap();
            // the first one never heard an answer, and is loaded again
            let kept = page.ask("c", "kept", "", json!({"mine": ["wait-one"]})).unwrap();
            assert_eq!((kept.get("never"), &kept["draft"], &kept["queue"]), (None, &json!(""), &json!([])), "{method}");
            assert_eq!(queue().unwrap_err()["code"], "changed");
            // nor does it wait again where the file of the name before was left behind
            std::fs::write(page.words.file("pane:7:%1"), before).unwrap();
            page.words.moved("pane:7:%1", "claude:c1").unwrap();
            assert_eq!((page.kept("queue"), page.kept("sent").as_array().unwrap().len()), (json!([]), 1), "{method}");
        }
    }

    #[test]
    fn a_draft_goes_over_what_its_window_knew_and_joins_what_another_wrote() {
        for (now, over, said, is, why) in [
            // nobody else wrote: as it was said, also where something was deleted, or an answer was lost
            ("One\n\nTwo", vec!["One\n\nTwo"], "One", "One", "deleted"),
            ("One", vec!["One"], "", "", "all deleted"),
            ("One tw", vec!["One", "One tw"], "One two", "One two", "an answer was lost"),
            ("", vec!["One"], "One two", "One two", "nothing is there"),
            // another window wrote: both stay
            ("Theirs", vec!["One"], "One two", "Theirs\n\nOne two", "both"),
            ("Theirs", vec![""], "", "Theirs", "nothing said"),
            ("Theirs", vec!["One"], "", "Theirs", "all deleted here"),
            // it arrives again, or the one after it that knows no more than it did
            ("Theirs\n\nOne two", vec!["One"], "One two", "Theirs\n\nOne two", "twice"),
            ("One two\n\nTheirs", vec!["One"], "One two", "One two\n\nTheirs", "twice, in its order"),
            ("Theirs\n\nOne two", vec!["One two"], "One two three", "Theirs\n\nOne two three", "typed on"),
            ("One\n\nTheirs", vec!["One"], "", "Theirs", "its own deleted"),
            ("Mine\n\nSaid\n\nMine", vec!["Mine"], "Said", "Mine\n\nSaid\n\nMine", "twice, and theirs has what was changed here"),
            ("A\n\nOne\n\nTwo\n\nB", vec!["One", "One\n\nTwo"], "Three", "A\n\nThree\n\nB", "the longest it knew"),
            // a paragraph this one had before stands once, and what was said stays in one piece
            ("Same\n\nTheirs", vec!["Same\n\nTwo"], "One\n\nSame\n\nTwo", "Theirs\n\nOne\n\nSame\n\nTwo", "had before"),
            // but one that the other wrote as well belongs to its words
            ("Ship today?\n\nNo", vec![""], "Ship Monday?\n\nNo", "Ship today?\n\nNo\n\nShip Monday?\n\nNo", "each its own"),
            // part of a line is another line; and lines without a blank one between them are one paragraph
            ("One two three", vec!["One two"], "One two 3", "One two three\n\nOne two 3", "part of a line"),
            ("One\nTheirs", vec!["One"], "", "One\nTheirs", "part of a paragraph"),
            ("가게\n\n장바구니", vec!["장바구니"], "장바구니를", "가게\n\n장바구니를", "other letters"),
        ] { assert_eq!(joined(now, &over, said), is, "{why}"); }
    }

    #[test]
    fn a_last_save_never_goes_over_another_windows_words() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let draft = |stream: &str, p: Value| page.ask(stream, "draft", "", p);
        // a page that doesn't say what it wrote over: as before
        draft("a", json!({"text": "Fix the ca", "n": 1})).unwrap();
        assert_eq!(draft("b", json!({"text": "The search", "over": ["Fix the ca"], "n": 1})), Ok(json!(true)));
        // the first one closes, and what is on its way there is put before its own
        let close = json!({"text": "Fix the cart", "over": ["Fix the ca"], "left": [{"key": "press-one", "text": "The tests"}], "n": 2});
        for _ in 0..2 { assert_eq!(draft("a", close.clone()), Ok(json!({"draft": "The search\n\nThe tests\n\nFix the cart"}))); }
        assert_eq!(page.kept("draft"), "The search\n\nThe tests\n\nFix the cart");
    }

    #[test]
    fn a_message_is_taken_back_once_however_often_its_window_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
        for id in ["wait-one", "wait-two"] { page.ask("a", "queue", id, json!({"text": id, "draft": "Then", "target": target})).unwrap(); }
        let back = |stream: &str, text: &str, over: Value, ids: Value| page.ask(stream, "draft", "", json!({"text": text, "over": over, "unqueue": ids}));
        back("a", "Then\n\nwait-one", json!(["Then"]), json!(["wait-one"])).unwrap();
        // (a page that doesn't say what it writes over is refused, as before)
        assert_eq!(back("a", "Then this\n\nwait-one", Value::Null, json!(["wait-one"])).unwrap_err()["code"], "changed");
        // no answer came, and it closes, with what was typed since
        for _ in 0..2 {
            back("a", "Then this\n\nwait-one", json!(["Then", "Then\n\nwait-one"]), json!(["wait-one"])).unwrap();
            assert_eq!((page.kept("draft"), page.kept("queue").as_array().unwrap().len()), (json!("Then this\n\nwait-one"), 1));
        }
        // one that never waited is refused, and nothing is done of what was asked with it
        assert_eq!(back("a", "wait-one", json!([""]), json!(["wait-two", "no-such-one"])).unwrap_err()["code"], "changed");
        assert_eq!((page.kept("draft"), page.kept("queue").as_array().unwrap().len()), (json!("Then this\n\nwait-one"), 1));
        // it sends them from the box, and only then the first one closes: they stand beside the box, once, and what was typed stays
        page.ask("b", "say", "press-one", json!({"text": "Then this\n\nwait-one", "draft": "Theirs"})).unwrap();
        for _ in 0..2 {
            back("a", "And more\n\nwait-one", json!(["Then", "Then this\n\nwait-one"]), json!(["wait-one"])).unwrap();
            let sent = page.kept("sent");
            assert_eq!((page.kept("draft"), sent.as_array().unwrap().len(), &sent[1]), (json!("Theirs\n\nAnd more"), 2, &json!({"key": "wait-one", "text": "wait-one", "seen": 0})));
        }
    }

    #[test]
    fn a_message_that_went_as_it_was_taken_back_takes_no_other_words_with_it() {
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
        for (how, waits, doubtful) in [("sent", 0, 0), ("on its way", 1, 0), ("taken back", 0, 1), ("thrown away", 0, 1)] {
            let dir = tempfile::tempdir().unwrap();
            let page = page(&dir);
            page.ask("a", "queue", "wait-one", json!({"text": "Fix the cart", "draft": "Then", "target": target})).unwrap();
            let close = |over: Value| page.ask("a", "draft", "", json!({"text": "Then this\n\nFix the cart", "over": over, "unqueue": ["wait-one"]}));
            if doubtful == 0 { page.words.take("claude:c1", "wait-one", &target, "send-one").unwrap(); }
            match how {
                "sent" => page.words.settle("claude:c1", "wait-one", &json!({"result": {"through": 4}})).unwrap(),
                "taken back" => {
                    page.ask("b", "draft", "", json!({"text": "Then\n\nFix the cart", "over": ["Then"], "unqueue": ["wait-one"]})).unwrap();
                    page.ask("b", "say", "press-one", json!({"text": "Fix the cart", "draft": "Then"})).unwrap();
                    page.ask("b", "draft", "", json!({"text": "Then", "done": ["press-one"]})).unwrap();
                }
                "thrown away" => { page.ask("b", "unqueue", "", json!({"id": "wait-one"})).unwrap(); }
                _ => {}
            }
            // (a page that doesn't say what it writes over is refused, as before)
            assert_eq!((close(Value::Null).unwrap_err()["code"].clone(), page.kept("draft")), (json!("changed"), json!("Then")), "{how}");
            // told what is kept, for it is less than was said; and the same again
            for _ in 0..2 { assert_eq!(close(json!(["Then", "Then\n\nFix the cart"])), Ok(json!({"draft": "Then this"})), "{how}"); }
            let there = |field: &str| page.kept(field).as_array().unwrap().len();
            assert_eq!((page.kept("draft"), there("queue"), there("sent")), (json!("Then this"), waits, doubtful), "{how}");
        }
        // it went or it waits; the first take-back arrived, comes after the last save, or never; and the person typed the same words
        for (gone, first, own) in [true, false].into_iter().flat_map(|gone| ["arrived", "late", "never"].into_iter().flat_map(move |first| ["", "Then this", "Fix the cart"].map(|own| (gone, first, own)))) {
            let dir = tempfile::tempdir().unwrap();
            let page = page(&dir);
            let why = format!("gone {gone}, {first}, {own:?}");
            page.ask("a", "queue", "wait-one", json!({"text": "Fix the cart", "draft": "Then", "target": target})).unwrap();
            if gone {
                page.words.take("claude:c1", "wait-one", &target, "send-one").unwrap();
                page.words.settle("claude:c1", "wait-one", &json!({"result": {"through": 4}})).unwrap();
            }
            let back = || page.ask("a", "draft", "", json!({"text": "Then\n\nFix the cart", "over": ["Then"], "unqueue": ["wait-one"], "n": 1}));
            if first == "arrived" { back().unwrap(); }
            let text = if own.is_empty() { "Fix the cart".into() } else { format!("{own}\n\nFix the cart") };
            let told = page.ask("a", "draft", "", json!({"text": text, "over": ["Then", "Then\n\nFix the cart"], "unqueue": ["wait-one"], "n": 2})).unwrap();
            if first == "late" { assert_eq!(back().unwrap_err()["code"], "changed", "{why}"); }
            let is = if gone { own } else { text.as_str() };
            assert_eq!(told, if gone { json!({"draft": is}) } else { json!(true) }, "{why}");
            assert_eq!((page.kept("draft"), page.kept("queue"), page.kept("sent")), (json!(is), json!([]), json!([])), "{why}");
        }
    }

    #[test]
    fn a_message_waits_or_stands_in_the_box_and_never_both() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
        let queue = |id: &str| page.ask("a", "queue", id, json!({"text": id, "draft": "", "target": target}));
        let back = |ids: Value| page.ask("a", "draft", "", json!({"text": "Back", "unqueue": ids}));
        page.ask("a", "draft", "", json!({"text": "first-one"})).unwrap();
        queue("first-one").unwrap();
        assert_eq!((page.kept("draft"), page.kept("queue")), (json!(""), json!([{"id": "first-one", "text": "first-one"}])));
        page.ask("a", "draft", "", json!({"text": "More"})).unwrap();
        assert!(queue("first-one").is_ok() && page.kept("draft") == "More", "asked again it is done already");
        queue("second-one").unwrap();
        page.words.take("claude:c1", "first-one", &target, "send-first").unwrap();
        assert_eq!(page.kept("queue")[0]["maybe"], true);
        for ids in [json!(["second-one", "first-one"]), json!(["second-one", "no-such-one"])] { assert_eq!(back(ids).unwrap_err()["code"], "changed"); }
        assert_eq!((page.kept("draft"), page.kept("queue").as_array().unwrap().len()), (json!(""), 2));
        // the person saw that and wants it all the same; but not one that is sent for sure
        let anyway = |id: &str| page.ask("a", "draft", "", json!({"text": "Back", "unqueue": [id], "anyway": true}));
        assert!(anyway("no-such-one").is_err() && anyway("first-one").is_ok());
        assert_eq!((page.kept("draft"), page.kept("queue").as_array().unwrap().len()), (json!("Back"), 1));
        queue("third-one").unwrap();
        page.words.take("claude:c1", "second-one", &target, "send-second").unwrap();
        page.words.settle("claude:c1", "second-one", &json!({"error": "Words stand in its box.", "code": "draft"})).unwrap();
        back(json!(["second-one", "third-one"])).unwrap();
        assert_eq!((page.kept("draft"), page.kept("queue")), (json!("Back"), json!([])));
    }

    #[test]
    fn sent_words_go_with_the_thread_to_its_new_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut page = page(&dir);
        page.thread = "pane:7:%1";
        page.ask("a", "draft", "", json!({"text": "Fix the cart"})).unwrap();
        page.words.moved("pane:7:%1", "claude:c1").unwrap();
        // the page hasn't heard yet
        page.ask("a", "say", "press-one", json!({"text": "Fix the cart", "draft": ""})).unwrap();
        page.words.moved("pane:7:%1", "claude:c1").unwrap();
        page.thread = "claude:c1";
        assert_eq!((page.kept("draft"), page.kept("sent")), (json!(""), json!([{"key": "press-one", "text": "Fix the cart", "seen": 0}])));
        // under both, each once, and "not sent" only where neither says otherwise
        let sent = |key: &str, failed: Option<&str>| Sent { key: key.into(), failed: failed.map(Into::into), ..Default::default() };
        for (thread, all) in [("pane:7:%2", [sent("one", Some("No.")), sent("two", None), sent("three", Some("No."))]), ("claude:c2", [sent("one", None), sent("two", Some("No.")), sent("three", Some("No."))])] {
            page.words.change(thread, |k| { k.sent = all.to_vec(); Ok(()) }).unwrap();
        }
        page.words.moved("pane:7:%2", "claude:c2").unwrap();
        page.thread = "claude:c2";
        assert_eq!(page.kept("sent").as_array().unwrap().iter().map(|s| s.get("failed").is_some()).collect::<Vec<_>>(), [false, false, true]);
    }

    #[test]
    fn words_that_were_not_sent_say_how_long_ago_they_first_left() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        page.ask("a", "say", "press-one", json!({"text": "Fix the cart", "again": 60_000})).unwrap();
        assert_eq!(page.kept("sent")[0].get("age"), None, "they may have arrived");
        page.heard("press-one", super::super::lost());
        assert!(page.again().kept("sent")[0]["age"].as_u64().is_some_and(|age| (60_000..120_000).contains(&age)));
    }

    #[test]
    fn words_that_did_not_go_still_have_the_model_they_were_for() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let with = json!({"agent": "claude", "model": "two", "effort": "high"});
        page.ask("a", "say", "press-one", json!({"text": "Fix it", "with": with})).unwrap();
        page.heard("press-one", json!({"error": "It runs by now.", "code": "gone"}));
        // read by a window that never had them, after mallee was started again
        let page = page.again();
        assert_eq!((&page.kept("sent")[0]["with"], &page.kept("sent")[0]["failed"]), (&with, &json!("It runs by now.")));
        // the same press again, now to the agent that runs
        page.ask("a", "say", "press-one", json!({"text": "Fix it"})).unwrap();
        assert!(page.kept("sent")[0].get("with").is_none());
    }

    #[test]
    fn a_new_threads_words_leave_the_box_before_it_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let mut page = page(&dir);
        page.thread = "new";
        let start = |page: &Page| page.ask("a", "say", "start-one", json!({"text": "Plan the shop", "n": 2}));
        page.ask("a", "draft", "", json!({"text": "Plan the shop", "n": 1})).unwrap();
        assert_eq!(start(&page), Ok(GO));
        // what hung on its way stays out. (Not over a start of mallee: that has another key, and takes nothing of an older page's)
        assert_eq!(page.ask("a", "draft", "", json!({"text": "Plan the sh", "n": 1})).unwrap_err()["code"], "changed");
        // loaded again while it starts, or looked at from a browser that knows of nothing; and mallee started again as well
        let one = json!({"key": "start-one", "text": "Plan the shop", "seen": 0});
        for mine in [json!(["start-one"]), Value::Null] {
            let kept = page.ask("b", "kept", "", json!({"mine": mine})).unwrap();
            assert_eq!((kept.get("never"), &kept["sent"], &kept["draft"]), (None, &json!([one]), &json!("")));
            page = page.again();
        }
        // nobody knows, or it surely didn't start
        page.words.heard("new", "start-one", &super::super::maybe(), true).unwrap();
        assert_eq!((page.kept("sent"), start(&page)), (json!([one]), Ok(super::super::maybe())));
        page.words.heard("new", "start-one", &json!({"error": "It did not start.", "code": "not_started"}), true).unwrap();
        assert_eq!(page.kept("sent")[0]["failed"], "It did not start.");
        assert_eq!((start(&page), page.kept("sent")), (Ok(GO), json!([one])));
        // what another window writes for its own new thread stays
        page.ask("c", "draft", "", json!({"text": "Another"})).unwrap();
        page.words.began("new", "claude:c3", "start-one", "Plan the shop").unwrap();
        assert_eq!((page.kept("draft"), page.kept("sent")), (json!("Another"), json!([])));
        let sent = |page: &Page| page.words.asked("kept", &json!({"thread": "claude:c3"}), "", "", ANY).unwrap().unwrap()["sent"].clone();
        assert_eq!(sent(&page), json!([one]));
        page.words.failed("claude:c3", "start-one", crate::delivery::STARTUP, &Value::Null).unwrap();
        assert_eq!(sent(&page)[0]["failed"], "The agent wasn’t ready. Nothing was sent. Answer any startup question, then send again.");
        // taken out, it doesn't come again
        page.words.asked("draft", &json!({"thread": "claude:c3", "text": "", "done": ["start-one"]}), "", "", ANY).unwrap().unwrap();
        assert_eq!(start(&page), Ok(super::super::maybe()));
        page.words.began("new", "claude:c3", "start-one", "Plan the shop").unwrap();
        assert_eq!((sent(&page), page.kept("sent")), (json!([]), json!([])));
        assert_eq!(page.ask("b", "kept", "", json!({"mine": ["start-late"]})).unwrap()["never"], json!(["start-late"]));
        assert_eq!(page.ask("a", "say", "start-late", json!({"text": "Late"})).unwrap_err()["code"], "not_started");
    }

    #[test]
    fn startup_message_can_only_leave_once_and_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let leave = |key, text, p: &Value| page.words.leaves("claude:c3", p, key, text, "a", ANY);
        let first = json!({"target": {"pane":"%1", "agent":"claude", "pid":123, "conv":"c3"}, "done":["start-one"], "startup":"start-one"});
        leave("start-one", "Check the cart", &json!({})).unwrap();
        assert!(leave("retry-one", "Check the cart", &first).is_err());
        page.words.failed("claude:c3", "start-one", crate::delivery::STARTUP, &first["target"]).unwrap();
        assert!(leave("start-one", "Check the cart", &first).is_err());
        let other_run = Words::new(page.words.dir.clone(), "restarted".into());
        assert!(other_run.leaves("claude:c3", &first, "retry-one", "Check the cart", "a", ANY).is_err());
        for (field, value) in [("pid", json!(124)), ("conv", json!("other")), ("pane", json!("%2"))] {
            let mut other = first.clone();
            other["target"][field] = value;
            assert!(leave("retry-one", "Check the cart", &other).is_err());
        }
        assert!(leave("retry-one", "Check another", &first).is_err());
        assert_eq!(leave("retry-one", "Check the cart", &first), Ok(None));
        assert!(leave("retry-two", "Check the cart", &first).is_err());
    }

    #[test]
    fn what_goes_to_two_threads_in_any_order_is_right_in_both() {
        let dir = tempfile::tempdir().unwrap();
        let mut page = page(&dir);
        let ask = |page: &mut Page, thread: &'static str, method: &str, key: &str, p: Value| { page.thread = thread; page.ask("a", method, key, p) };
        ask(&mut page, "claude:c1", "draft", "", json!({"text": "Fix the cart", "n": 1})).unwrap();
        // the later one, of the other thread, is first
        ask(&mut page, "claude:c2", "draft", "", json!({"text": "The search", "n": 3})).unwrap();
        ask(&mut page, "claude:c1", "say", "press-one", json!({"text": "Fix the cart", "draft": "", "n": 2})).unwrap();
        assert_eq!((page.kept("draft"), page.kept("sent")[0]["key"].clone()), (json!(""), json!("press-one")));
        ask(&mut page, "claude:c1", "draft", "", json!({"text": "Then", "n": 5})).unwrap();
        ask(&mut page, "claude:c2", "draft", "", json!({"text": "The search too", "n": 4})).unwrap();
        assert_eq!(page.kept("draft"), "The search too");
        // the count goes along to a thread's new name
        ask(&mut page, "pane:7:%1", "draft", "", json!({"text": "Is it", "n": 7})).unwrap();
        page.words.moved("pane:7:%1", "claude:c4").unwrap();
        assert!(ask(&mut page, "claude:c4", "draft", "", json!({"text": "Is", "n": 6})).is_err());
        assert_eq!(page.kept("draft"), "Is it");
        // a window that is a moment behind still lists the old one
        page.words.listed("pane:7:%1");
        ask(&mut page, "pane:7:%1", "say", "press-two", json!({"text": "Is it", "draft": "", "n": 8})).unwrap();
        page.thread = "claude:c4";
        assert_eq!((page.kept("draft"), page.kept("sent")[0]["key"].clone()), (json!(""), json!("press-two")));
        // listed long after that, it is of another agent, started by hand in the same shell: that one's words are its own, and
        // what waited for the one before doesn't go to it, though pane, shell and kind of agent are the same
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
        page.words.asked("queue", &json!({"thread": "claude:c4", "text": "Then the tests", "target": target}), "wait-one", "", ANY).unwrap().unwrap();
        page.words.names.lock().unwrap().get_mut("pane:7:%1").unwrap().1 -= Duration::from_secs(5);
        page.words.moved("pane:7:%1", "claude:c4").unwrap();
        page.words.listed("pane:7:%1");
        // (or of a window far behind: what it sent isn't said to be unsent, nor sent again)
        assert_eq!(ask(&mut page, "pane:7:%1", "kept", "", json!({"mine": ["press-two"]})).unwrap().get("never"), None);
        assert_eq!(ask(&mut page, "pane:7:%1", "say", "press-two", json!({"text": "Is it", "n": 8})), Ok(super::super::maybe()));
        ask(&mut page, "pane:7:%1", "draft", "", json!({"text": "Another agent's", "n": 9})).unwrap();
        assert_eq!(page.kept("draft"), "Another agent's");
        assert!(page.words.take("pane:7:%1", "wait-one", &target, "send-it-one").is_err());
        page.thread = "claude:c4";
        assert_eq!(page.kept("draft"), "");
    }

    #[test]
    fn a_message_that_comes_late_leaves_what_another_window_wrote_since() {
        // (what the window had saved, what stands there by now, what it sends of it and leaves in the box, and what is there then)
        for (over, now, text, draft, left) in [
            // the line was gone as Send was pressed, and another window wrote before it came through (seeds 12092 and 16063)
            (&["Fix the cart\n\nThen this"][..], "Their words\n\nFix the cart\n\nThen this", "Fix the cart\n\nThen this", "", "Their words"),
            (&["", "Fix the cart"], "Their words\n\nFix the cart", "Fix the cart", "", "Their words"),
            // nobody wrote: as it was said
            (&["Fix the cart\n\nThen this"], "Fix the cart\n\nThen this", "Fix the cart", "Then this", "Then this"),
            // the rest stood there already: what is sent goes all the same, and only that
            (&["Fix the cart\n\nThen this"], "Fix the cart\n\nThen this\n\nTheir words", "Fix the cart", "Then this", "Then this\n\nTheir words"),
            // another window wrote the same by itself, and this one never had it there: it stays
            (&["Then this"], "Fix the cart\n\nThen this", "Fix the cart", "Then this", "Fix the cart\n\nThen this"),
        ] {
            for method in ["say", "queue"] {
                let dir = tempfile::tempdir().unwrap();
                let page = page(&dir);
                page.ask("b", "draft", "", json!({"text": now, "over": [""], "n": 1})).unwrap();
                let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
                page.ask("a", method, "press-one", json!({"text": text, "draft": draft, "over": over, "target": target, "n": 2})).unwrap();
                assert_eq!(page.kept("draft"), left, "{method}: {text} out of {now}");
                assert_eq!(page.kept(if method == "say" { "sent" } else { "queue" })[0]["text"], text);
                // overtaken by its own window's next save, it leaves the box as it is
                page.ask("a", "draft", "", json!({"text": "Typed since", "n": 4})).unwrap();
                page.ask("a", method, "press-two", json!({"text": "Typed", "draft": "", "over": ["Typed since"], "target": target, "n": 3})).unwrap();
                assert_eq!(page.kept("draft"), "Typed since");
            }
        }
    }

    #[test]
    fn a_last_save_keeps_a_sent_message_that_another_window_put_back() {
        // seed 16116: it arrived and its answer didn't, another window put it back into the box, and the first one closes
        let close = |now: &str, done: Value, text: &str| {
            let dir = tempfile::tempdir().unwrap();
            let page = page(&dir);
            page.ask("a", "say", "press-one", json!({"text": "Fix the cart\n\nThen this", "draft": "", "over": [""], "n": 1})).unwrap();
            page.ask("b", "draft", "", json!({"text": now, "over": [""], "done": done, "n": 1})).unwrap();
            let left = json!([{"key": "press-one", "text": "Fix the cart\n\nThen this"}]);
            page.ask("a", "draft", "", json!({"text": text, "over": ["Fix the cart\n\nThen this", ""], "left": left, "n": 2})).unwrap();
            assert_eq!(page.ask("a", "say", "press-one", json!({"text": "Fix the cart\n\nThen this", "draft": ""})), Ok(super::super::maybe()), "never a second time");
            (page.kept("draft"), page.kept("sent").as_array().unwrap().len())
        };
        let back = "Fix the cart\n\nThen this";
        assert_eq!(close(back, json!(["press-one"]), "More"), (json!("Fix the cart\n\nThen this\n\nMore"), 0));
        assert_eq!(close(&format!("Their words\n\n{back}"), json!(["press-one"]), "More"), (json!("Their words\n\nFix the cart\n\nThen this\n\nMore"), 0));
        // it stands among those sent: it isn't put into the box as well
        assert_eq!(close("", json!([]), "More"), (json!("More"), 1));
        // a turn has it, and nobody put it back
        assert_eq!(close("", json!(["press-one"]), "More"), (json!("More"), 0));
        // this window has it in its box itself: once
        assert_eq!(close(back, json!(["press-one"]), &format!("{back}\n\nMore")), (json!("Fix the cart\n\nThen this\n\nMore"), 0));
    }

    #[test]
    fn it_is_gone_on_from_one_place_once() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let goes = |page: &Page, window: &str, key: &str, at: &str| page.ask(window, "say", key, json!({"text": "Go on", "goes_on": at})).map_err(|e| e["code"].clone());
        let went = Err(json!("went_on"));
        assert_eq!(goes(&page, "a", "go-one", "t1"), Ok(GO));
        // on its way, and with nobody knowing; the same press again is that one, and a refused one is kept nowhere
        assert_eq!(goes(&page, "b", "go-two", "t1"), went);
        page.heard("go-one", super::super::maybe());
        assert_eq!((goes(&page, "b", "go-two", "t1"), goes(&page, "a", "go-one", "t1")), (went.clone(), Ok(super::super::maybe())));
        // told as what it is, also where it surely didn't go (below)
        assert_eq!(page.kept("sent"), json!([{"key": "go-one", "text": "Go on", "seen": 0, "from": "t1"}]));
        // also once the page took it out of its list, and once mallee was started again
        page.ask("a", "draft", "", json!({"text": "", "done": ["go-one"]})).unwrap();
        let page = page.again();
        assert_eq!(goes(&page, "b", "go-two", "t1"), went);
        // what stops after the next message is another place
        assert_eq!(goes(&page, "b", "go-two", "t2"), Ok(GO));
        // surely not sent: another may, and then the first one's second try may not
        page.heard("go-two", json!({"error": "It is at work.", "code": "busy"}));
        assert_eq!((&page.kept("sent")[0]["from"], &page.kept("sent")[0]["failed"]), (&json!("t2"), &json!("It is at work.")));
        assert_eq!(goes(&page, "a", "go-three", "t2"), Ok(GO));
        assert_eq!(goes(&page, "b", "go-two", "t2"), went);
        // a window that is behind asks from an earlier place, and is refused by the child: what is taken stays so
        assert_eq!(goes(&page, "c", "go-late", "t0"), Ok(GO));
        page.heard("go-late", super::super::refused(crate::serve::WENT_ON, "went_on"));
        for at in ["t1", "t2"] { assert_eq!(goes(&page, "b", "go-more", at), went, "{at}"); }
        // under two names, each gone on from: once they are one thread both are taken
        for (thread, at) in [("pane:7:%2", "u1"), ("claude:c2", "u2")] {
            page.words.leaves(thread, &json!({"goes_on": at}), &format!("go-from-{at}"), "Go on", "", ANY).unwrap();
        }
        page.words.moved("pane:7:%2", "claude:c2").unwrap();
        for at in ["u1", "u2"] { assert_eq!(page.words.leaves("claude:c2", &json!({"goes_on": at}), "go-again", "Go on", "", ANY).unwrap_err()["code"], "went_on", "{at}"); }
        // words of one's own go whenever, and are one's own also where they are the same
        assert_eq!(page.ask("b", "say", "own-one", json!({"text": "Go on"})), Ok(GO));
        assert_eq!(page.kept("sent").as_array().unwrap().last(), Some(&json!({"key": "own-one", "text": "Go on", "seen": 0})));
        // kept by a mallee that didn't note it yet
        let old: Sent = serde_json::from_value(json!({"key": "go-old", "text": "Go on", "seen": 3})).unwrap();
        assert_eq!((old.seen, old.from), (3, None));
    }

    #[test]
    fn a_waiting_message_that_went_used_up_the_key_it_was_sent_with() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
        for id in ["first-one", "second-one"] { page.ask("a", "queue", id, json!({"text": id, "target": target})).unwrap(); }
        page.words.take("claude:c1", "first-one", &target, "send-first").unwrap();
        page.words.settle("claude:c1", "first-one", &json!({"result": {"through": 4}})).unwrap();
        assert_eq!(page.ask("b", "kept", "", json!({"mine": ["send-first", "first-one", "send-late"]})).unwrap()["never"], json!(["send-late"]));
        assert_eq!(page.words.take("claude:c1", "second-one", &target, "send-late").unwrap_err()["code"], "changed");
        assert!(page.kept("queue")[0].get("held").is_none(), "nothing was written");
    }

    #[test]
    fn nobody_else_can_look_into_the_folder_with_the_words() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mode = |of: &Path| of.metadata().unwrap().permissions().mode() & 0o777;
        let page = page(&dir);
        page.ask("a", "draft", "", json!({"text": "Fix the cart"})).unwrap();
        assert_eq!((mode(&page.words.dir), mode(&page.words.file("claude:c1"))), (0o700, 0o600));
        // as an earlier mallee made it: the words in it stay
        std::fs::set_permissions(&page.words.dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let page = self::page(&dir);
        assert_eq!((mode(&page.words.dir), page.kept("draft")), (0o700, json!("Fix the cart")));
    }

    #[test]
    fn words_that_cannot_be_kept_are_not_sent() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let say = || page.ask("a", "say", "press-one", json!({"text": "Fix the cart", "draft": ""}));
        page.ask("a", "draft", "", json!({"text": "Fix the cart"})).unwrap();
        // nothing can be written there (root can all the same)
        std::fs::set_permissions(&page.words.dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        if std::fs::write(page.words.dir.join("any"), "").is_err() {
            let no = say().unwrap_err();
            assert!(no["code"] == "unsaved" && super::super::nothing_was_sent(&no));
        }
        std::fs::set_permissions(&page.words.dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((page.kept("draft"), page.kept("sent")), (json!("Fix the cart"), json!([])));
        let file = page.words.file("claude:c1");
        std::fs::write(&file, "{\"draft\": \"Fix").unwrap();
        assert_eq!(say().unwrap_err()["code"], "unsaved");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"draft\": \"Fix", "as it was");
        // set aside as the thread is opened, it goes on. Which keys were used is lost: nobody is told that one never was
        for _ in 0..2 { assert_eq!(page.ask("a", "kept", "", json!({"mine": ["press-old"]})).unwrap().get("never"), None); }
        assert_eq!((page.kept("draft"), say()), (json!(""), Ok(GO)));
    }

    #[test]
    fn where_a_file_was_lost_nobody_is_told_that_words_never_went() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let mine = |page: &Page, key: &str| { let k = page.ask("a", "kept", "", json!({"mine": [key]})).unwrap(); (k["doubt"].clone(), k["never"].clone()) };
        let file = page.words.file("claude:c1");
        page.ask("a", "say", "press-one", json!({"text": "Fix the cart", "draft": ""})).unwrap();
        let broken = std::fs::read_to_string(&file).unwrap().replace("\"queue\"", "queue");
        std::fs::write(&file, &broken).unwrap();
        // only looked at, it stays; and a window that asks for no key is the first to read it
        assert!(page.words.waits("claude:c1") && std::fs::read_to_string(&file).unwrap() == broken);
        page.kept("draft");
        assert_eq!(std::fs::read_to_string(file.with_extension("unread-1")).unwrap(), broken, "the words are there still");
        // told so each time, also after another start, and the key types nothing
        let page = page.again();
        for _ in 0..2 { assert_eq!(mine(&page, "press-one"), (json!(["press-one"]), Value::Null)); }
        assert_eq!(page.ask("a", "say", "press-one", json!({"text": "Fix the cart", "draft": ""})), Ok(super::super::maybe()));
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude"});
        assert_eq!(page.ask("a", "queue", "press-one", json!({"text": "Fix the cart", "target": target})), Err(super::super::maybe()));
        // named by the window as it closes, they stand here, also those nobody asked for before: then there is no more to tell
        page.ask("a", "draft", "", json!({"text": "And", "left": [{"key": "press-one", "text": "Fix the cart"}, {"key": "press-none", "text": "The tests"}]})).unwrap();
        assert_eq!((page.kept("draft"), page.kept("sent")), (json!("And"), json!([{"key": "press-one", "text": "Fix the cart", "seen": 0}, {"key": "press-none", "text": "The tests", "seen": 0}])));
        assert_eq!(mine(&page, "press-one"), (Value::Null, Value::Null));
        // what goes from here on is known, and the thread's next name knows of it as well
        page.ask("a", "say", "press-two", json!({"text": "The search", "draft": ""})).unwrap();
        assert_eq!(mine(&page, "press-two"), (Value::Null, Value::Null));
        page.words.moved("claude:c1", "claude:c2").unwrap();
        assert_eq!(mine(&page, "press-old"), (json!(["press-old"]), Value::Null));
        // lost before the thread got its name, or under that one: the two are one all the same, with what can be read of either
        for (broken, other, draft) in [("pane:7:%1", "claude:c1", "Under c1"), ("claude:c1", "pane:7:%1", "Under pane")] {
            let dir = tempfile::tempdir().unwrap();
            let mut page = self::page(&dir);
            page.thread = broken;
            page.ask("a", "say", "press-one", json!({"text": "Fix the cart", "draft": ""})).unwrap();
            std::fs::write(page.words.file(broken), "{\"draft\": \"Fix").unwrap();
            page.thread = other;
            page.ask("a", "draft", "", json!({"text": draft})).unwrap();
            page.words.moved("pane:7:%1", "claude:c1").unwrap();
            page.thread = "claude:c1";
            assert_eq!((mine(&page, "press-one"), page.kept("draft")), ((json!(["press-one"]), Value::Null), json!(draft)), "{broken}");
            assert_eq!(page.words.now("pane:7:%1"), "claude:c1");
        }
    }

    #[test]
    fn a_window_sees_that_a_file_was_lost_since_it_looked() {
        let dir = tempfile::tempdir().unwrap();
        let page = page(&dir);
        let breaks = |page: &Page| std::fs::write(page.words.file(page.thread), "{\"draft\": \"Fix").unwrap();
        page.ask("a", "draft", "", json!({"text": "Own words"})).unwrap();
        assert_eq!(page.kept("lost"), Value::Null);
        breaks(&page);
        let first = page.kept("lost");
        assert!(first.is_string() && page.kept("draft") == "");
        // the same for every window that asks, whatever was written since: another one's emptying is no loss
        page.ask("b", "draft", "", json!({"text": "Theirs"})).unwrap();
        page.ask("b", "draft", "", json!({"text": ""})).unwrap();
        let mut page = page.again();
        assert_eq!(page.kept("lost"), first);
        // another loss is another one; and the thread's next name tells it too
        breaks(&page);
        let second = page.kept("lost");
        assert!(second.is_string() && second != first);
        page.words.moved("claude:c1", "claude:c2").unwrap();
        page.thread = "claude:c2";
        assert_eq!(page.kept("lost"), second);
        // a last save, before any `kept` arrived: it is kept, and the others see the loss. One that would only write over is refused
        breaks(&page);
        assert_eq!(page.ask("c", "draft", "", json!({"text": "Typed"})).unwrap_err()["code"], "unsaved");
        assert_eq!(page.ask("c", "draft", "", json!({"text": "Typed", "over": []})), Ok(json!(true)));
        let third = page.kept("lost");
        assert!(page.kept("draft") == "Typed" && third.is_string() && third != second);
    }

    #[test]
    fn a_draft_is_kept_for_its_thread() {
        let dir = tempfile::tempdir().unwrap();
        let words = Words::new(dir.path().join("words"), "today".into());
        let draft = |thread: &str| words.asked("kept", &json!({"thread": thread}), "", "", ANY).unwrap().unwrap()["draft"].clone();
        words.asked("draft", &json!({"thread": "claude:c1", "text": "Is the cart"}), "", "", ANY).unwrap().unwrap();
        assert_eq!((draft("claude:c1"), draft("claude:c2")), (json!("Is the cart"), json!("")));
        assert!(words.asked("say", &json!({}), "", "", ANY).is_none());
    }
}
