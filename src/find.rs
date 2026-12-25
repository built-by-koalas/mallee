//! For the page of `mallee web` alone: the threads its list doesn't have, what was said in all of them, and what a person
//! sets apart. All of it of this machine: names, pins and what is put away stay on it.
use crate::{
    Msg,
    home::{Home, News, State, Thread, latest},
    kept, mux,
    readers::{Conversation, thread::{contains, search_limited}},
    serve::Refusal,
    session::Session,
    sub,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many threads one answer lists, or finds words in.
const A_PAGE: usize = 40;
/// How many conversations are looked through before the time is looked at: one on each of the search's threads.
const AT_ONCE: usize = 4;
/// More than one answer comes to in its time.
const A_PIECE: usize = 400;
const LOOKS: Duration = Duration::from_millis(400);

pub(crate) fn no(why: &str) -> Refusal { Refusal::Unsupported(why.into()) }

pub(crate) fn failed(why: String) -> Refusal { Refusal::NotSwitched("failed", why) }

/// A text on one line, without what a screen hides or what turns the direction of what follows.
fn plain(text: &str) -> String {
    let shows = |&c: &char| c == ' ' || c.is_ascii_graphic() || crate::asks::visible(c.encode_utf8(&mut [0; 4])).starts_with(c);
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(shows).collect()
}

fn listed(t: &Thread) -> Value {
    let mut row = json!({"thread": t.row.thread, "agent": t.row.agent, "project": t.row.project, "title": plain(&t.row.title), "active": t.row.active});
    if t.away { row["away"] = json!(if t.archived { "archived" } else { "hidden" }); }
    row
}

/// Where a page of threads ends, in their order: the last one written to first.
type Place = (i64, String);

fn place(t: &Thread) -> Place { (t.row.active, t.row.thread.clone()) }

fn in_order(threads: &mut [&Thread]) { threads.sort_by_cached_key(|t| std::cmp::Reverse(place(t))); }

/// How many of these, in order, come before where the last answer ended.
fn after(threads: &[&Thread], p: &Value) -> Result<usize, Refusal> {
    let Some(next) = p["next"].as_str() else { return Ok(0) };
    let end = next.split_once(' ').and_then(|(at, id)| Some((at.parse::<i64>().ok()?, id.to_owned()))).ok_or(Refusal::Gone)?;
    Ok(threads.partition_point(|t| place(t) >= end))
}

fn next(t: &Thread) -> Value { json!(format!("{} {}", t.row.active, t.row.thread)) }

/// The words looked for, in lower case; none where they are too few or too many to look.
fn words(p: &Value) -> Vec<String> {
    let said = p["words"].as_str().unwrap_or("");
    let words: Vec<_> = said.split_whitespace().take(17).map(str::to_lowercase).collect();
    if (2..=256).contains(&said.trim().chars().count()) && words.len() <= 16 { words } else { vec![] }
}

/// About 160 letters of a text around the first of the words in it.
fn around(text: &str, words: &[String]) -> String {
    let text: Vec<char> = plain(text).chars().collect();
    // (letter by letter: in lower case a text can have another length)
    let low: Vec<char> = text.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let words: Vec<Vec<char>> = words.iter().map(|w| w.chars().collect()).collect();
    let found = (0..low.len()).find(|&i| (i == 0 || !low[i - 1].is_alphanumeric()) && words.iter().any(|w| low[i..].starts_with(w))).unwrap_or(0);
    let from = found.saturating_sub(50);
    let to = (from + 160).min(text.len());
    let cut = |is: bool| if is { "…" } else { "" };
    format!("{}{}{}", cut(from > 0), text[from..to].iter().collect::<String>().trim(), cut(to < text.len()))
}

/// The latest place in each of these conversations that says every word, by the conversation's number, and how many were looked
/// through: until the time is over or enough was found.
pub(crate) fn look(all: &[Conversation], words: &[String], time: Duration) -> (Vec<(usize, Value)>, usize) {
    let (began, mut said, mut looked) = (Instant::now(), vec![], 0);
    for some in all.chunks(AT_ONCE) {
        for (conv, hits) in search_limited(some, words, usize::MAX) {
            let (Some(n), Some(hit)) = (some.iter().position(|c| std::ptr::eq(c, conv)), hits.last()) else { continue };
            said.push((looked + n, json!({"who": if hit.kind == "asked" { "person" } else { "agent" }, "text": around(&hit.text, words)})));
        }
        looked += some.len();
        if began.elapsed() >= time || said.len() >= A_PAGE { break; }
    }
    (said, looked)
}

/// By which a thread's marks are kept, as `home::Marks` reads them.
pub(crate) fn conv(t: &Thread) -> &str { if t.head.conv.id.is_empty() { &t.head.id } else { &t.head.conv.id } }

pub(crate) fn helper(t: &Thread) -> bool { t.row.parent.is_some() || t.pane.as_ref().is_some_and(|p| !p.parent.is_empty()) }

/// Back in the list, whichever way it was put away.
fn back(id: &str) -> Result<(), String> {
    kept::set("archived", id, false)?;
    kept::set_value("hidden", id, None).map(drop)
}

impl Home {
    /// What the page asks of this file. None: it is answered later, off this thread.
    pub(crate) fn finds(&mut self, s: &Session, method: &str, p: &Value, id: &Value) -> Option<Result<Value, Refusal>> {
        if !self.web { return Some(Err(no("Use Mallee in a terminal for it."))); }
        match method {
            "older" => Some(self.older(p)),
            "search" => self.search(s, p, id).err().map(Err),
            "rename" => self.rename(s, p, id).transpose(),
            _ => Some(self.mark(p)),
        }
    }

    /// Those of a kind that aren't in the list. A page of them, how many there are, and where the next one begins.
    fn older(&self, p: &Value) -> Result<Value, Refusal> {
        let mut all: Vec<&Thread> = match p["of"].as_str() {
            Some("older") => {
                let shown: Vec<&Thread> = self.threads.iter().filter(|t| !t.away).collect();
                let has: HashSet<String> = latest(&shown).0.into_iter().map(|r| r.thread).collect();
                shown.into_iter().filter(|t| !has.contains(&t.row.thread)).collect()
            }
            Some(of @ ("archived" | "hidden")) => self.threads.iter().filter(|t| t.away && t.row.parent.is_none() && t.archived == (of == "archived")).collect(),
            _ => return Err(no("There is no such list.")),
        };
        in_order(&mut all);
        let from = after(&all, p)?;
        let some = &all[from..(from + A_PAGE).min(all.len())];
        let mut told = json!({"threads": some.iter().map(|t| listed(t)).collect::<Vec<_>>(), "total": all.len()});
        if let Some(last) = some.last().filter(|_| from + some.len() < all.len()) { told["next"] = next(last); }
        Ok(told)
    }

    /// Looks through some of all threads, those put away too, beside this thread. One at a time for a window: a piece that
    /// takes long, for a conversation nobody searched before, is not begun again beside itself.
    fn search(&mut self, s: &Session, p: &Value, id: &Value) -> Result<(), Refusal> {
        if Arc::strong_count(&self.phone.searching) > 1 { return Err(Refusal::Busy("Still looking.".into())); }
        let words = words(p);
        let exact = p["words"].as_str().unwrap_or("").trim().to_owned();
        let mut all: Vec<&Thread> = self.threads.iter().filter(|t| t.row.machine == self.host && !conv(t).is_empty()).collect();
        in_order(&mut all);
        let (from, of) = (after(&all, p)?, all.len());
        let titled: Vec<Value> = if from > 0 || words.is_empty() { vec![] } else { all.iter().filter(|t| contains(&t.row.title, &words)).take(20).map(|t| listed(t)).collect() };
        let folder = if from == 0 && !words.is_empty() { self.open_folder(s, p) } else { None };
        let names = self.phone.names.clone();
        let (left, more) = if words.is_empty() { (&[][..], false) } else { (&all[from..(from + A_PIECE).min(of)], from + A_PIECE < of) };
        let rows: Vec<(Value, Value)> = left.iter().map(|t| (listed(t), next(t))).collect();
        let convs: Vec<Conversation> = left.iter().map(|t| t.head.conv.clone()).collect();
        let (tx, id, busy) = (s.tx.clone(), id.clone(), self.phone.searching.clone());
        self.phone.work.go(move || {
            let files = folder.as_deref().and_then(|f| names.search(f, &words, &exact).ok());
            let (found, looked) = look(&convs, &words, LOOKS);
            // (before it is answered: the next one can be asked at once)
            drop(busy);
            let said: Vec<Value> = found.into_iter().map(|(n, place)| {
                let mut row = rows[n].0.clone();
                (row["who"], row["text"]) = (place["who"].clone(), place["text"].clone());
                row
            }).collect();
            let mut told = json!({"threads": titled, "said": said, "looked": from + looked, "of": of});
            if from == 0 && let Some(files) = files { told["files"] = json!(files); }
            if looked > 0 && (looked < rows.len() || more) { told["next"] = rows[looked - 1].1.clone(); }
            let _ = tx.send(Msg::Home(News::Answered(json!({"id": id, "result": told}))));
        });
        Ok(())
    }

    /// A thread of a person's own on this machine, or a helper on it.
    pub(crate) fn mine(&self, p: &Value) -> Result<&Thread, Refusal> {
        const FAR: &str = "That is on another machine. Use Mallee in a terminal for it.";
        let thread = p["thread"].as_str().unwrap_or("");
        if self.elsewhere(thread).is_some() { return Err(no(FAR)); }
        let t = self.threads.iter().find(|t| t.row.is(thread)).ok_or(Refusal::Gone)?;
        if t.row.machine != self.host { return Err(no(FAR)); }
        if t.row.koala { return Err(no("That one is koala's, and stays as it is.")); }
        Ok(t)
    }

    /// `Ok(None)`: a helper's, which is answered later.
    fn rename(&mut self, s: &Session, p: &Value, id: &Value) -> Result<Option<Value>, Refusal> {
        let t = self.mine(p)?;
        let name = plain(p["name"].as_str().ok_or_else(|| no("There is no name."))?);
        if helper(t) {
            let pane = t.pane.clone().filter(|_| t.row.live).ok_or(Refusal::Gone)?;
            let (tx, id) = (s.tx.clone(), id.clone());
            self.phone.work.go(move || {
                // (its number can be another's by now)
                let done = if mux::pid(&pane.id) == Some(pane.pid) { sub::rename(&pane.id, &name).map_err(failed) } else { Err(Refusal::Gone) };
                let _ = tx.send(Msg::Home(News::Answered(done.map_or_else(|no| no.reply(id.clone()), |_| json!({"id": id, "result": true})))));
            });
            return Ok(None);
        }
        if conv(t).is_empty() { return Err(no(SAY_FIRST)); }
        if name.chars().count() > 120 { return Err(failed("A name has at most 120 letters.".into())); }
        kept::set_value("names", conv(t), Some(&name)).map_err(failed)?;
        Ok(Some(json!(true)))
    }

    /// One mark, as it shall be: never the other way round, so twice is the same as once. Archived, it is put away and its agent goes on.
    fn mark(&self, p: &Value) -> Result<Value, Refusal> {
        let t = self.mine(p)?;
        if helper(t) { return Err(no("A helper stays with the thread that started it.")); }
        let id = conv(t);
        if id.is_empty() { return Err(no(SAY_FIRST)); }
        let marks: Vec<_> = MARKS.iter().filter_map(|&k| Some((k, p.get(k)?.as_bool()?))).collect();
        let [(mark, on)] = marks[..] else { return Err(no("One mark at a time.")) };
        match (mark, on) {
            ("pinned", true) => kept::set("pinned", id, true).and_then(|_| back(id)),
            ("hidden", true) => kept::hide(id, t.row.active, self.waits(&t.row.thread)),
            ("hidden" | "archived", false) => back(id),
            _ => kept::set(mark, id, on).map(drop),
        }.map_err(failed)?;
        Ok(json!(true))
    }

    /// Whether it asks something, itself or a helper under it.
    fn waits(&self, thread: &str) -> bool {
        let above: HashMap<&str, &str> = self.threads.iter().filter_map(|t| Some((t.row.thread.as_str(), t.row.parent.as_deref()?))).collect();
        self.threads.iter().filter(|t| t.row.state == State::Asks).any(|t| {
            let (mut at, mut seen) = (Some(t.row.thread.as_str()), HashSet::new());
            while let Some(id) = at.filter(|id| seen.insert(*id)) {
                if id == thread { return true; }
                at = above.get(id).copied();
            }
            false
        })
    }
}

pub(crate) const MARKS: [&str; 4] = ["pinned", "muted", "hidden", "archived"];
const SAY_FIRST: &str = "Say something in it first.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::Row;

    fn thread(id: &str, active: i64) -> Thread {
        let mut t = Thread { row: Row { thread: format!("claude:{id}"), machine: "MacBook".into(), project: "shop".into(), agent: "claude".into(), title: format!("Beds {id}"), active, ..Default::default() }, ..Default::default() };
        t.head.conv.id = id.into();
        t
    }

    fn home(threads: Vec<Thread>) -> Home {
        let mut home = Home::new("/x".into());
        (home.host, home.web, home.threads) = ("MacBook".into(), true, threads);
        home
    }

    fn code(told: Result<Value, Refusal>) -> String { told.err().map_or("done".into(), |no| no.reply(Value::Null)["code"].as_str().unwrap_or("").into()) }

    #[test]
    fn pages_of_what_the_list_left_out_have_each_once() {
        // (all of one second: only their ids tell them apart)
        let home = home((0..250).map(|n| thread(&format!("c{n:03}"), 1000)).collect());
        let (mut p, mut ids) = (json!({"of": "older"}), vec![]);
        loop {
            let told = home.older(&p).ok().unwrap();
            assert_eq!(told["total"], 150);
            ids.extend(told["threads"].as_array().unwrap().iter().map(|t| t["thread"].as_str().unwrap().to_owned()));
            if told.get("next").is_none() { break; }
            p["next"] = told["next"].clone();
        }
        assert_eq!((ids.len(), ids.iter().collect::<HashSet<_>>().len()), (150, 150));
        assert_eq!(code(home.older(&json!({"of": "older", "next": "x"}))), "gone");
        assert_eq!(code(home.older(&json!({"of": "deleted"}))), "unsupported");
    }

    #[test]
    fn what_is_put_away_is_listed_by_how() {
        let (mut a, mut h, mut under) = (thread("a", 3), thread("h", 2), thread("u", 1));
        (a.away, a.archived, h.away, under.away, under.archived, under.row.parent) = (true, true, true, true, true, Some("claude:a".into()));
        let home = home(vec![a, h, under, thread("c", 4)]);
        for (of, id) in [("archived", "claude:a"), ("hidden", "claude:h")] {
            let told = home.older(&json!({"of": of})).ok().unwrap();
            assert_eq!((told["total"].as_u64(), told["threads"][0]["thread"].as_str(), told["threads"][0]["away"].as_str()), (Some(1), Some(id), Some(of)));
        }
    }

    #[test]
    fn marks_and_names_are_refused_where_the_terminal_has_none() {
        let (mut koala, mut far, mut under, mut new, asks) = (thread("k", 1), thread("f", 1), thread("u", 1), thread("", 1), thread("q", 1));
        koala.row.koala = true;
        far.row.machine = "box".into();
        (under.row.parent, under.row.state) = (Some("claude:q".into()), State::Asks);
        new.row.thread = "pane:7:%1".into();
        let home = home(vec![koala, far, under, new, asks]);
        for (id, on, says) in [("claude:k", "pinned", "unsupported"), ("claude:f", "pinned", "unsupported"), ("claude:u", "pinned", "unsupported"), ("pane:7:%1", "pinned", "unsupported"),
            ("claude:no", "pinned", "gone"), ("claude:q", "sections", "unsupported"),
            // (a helper of it asks)
            ("claude:q", "hidden", "failed")] {
            assert_eq!(code(home.mark(&json!({"thread": id, on: true}))), says, "{id} {on}");
        }
        assert_eq!(code(home.mark(&json!({"thread": "claude:q", "pinned": true, "muted": true}))), "unsupported");
        assert_eq!(code(home.mark(&json!({"thread": "claude:q", "pinned": 1}))), "unsupported");
    }

    #[test]
    fn a_place_is_a_line_around_the_word_with_nothing_hidden() {
        let long = format!("{}\nthe last\u{202e} KETTLE\tin a cart {}", "word ".repeat(60), "more ".repeat(60));
        let text = around(&long, &["kettle".into()]);
        assert!(text.starts_with('…') && text.ends_with('…') && text.contains("the last KETTLE in a cart") && text.chars().count() <= 162, "{text}");
        assert_eq!(around("İİ a kettle", &["kettle".into()]), "İİ a kettle");
        assert_eq!(around("", &["kettle".into()]), "");
        assert_eq!(plain("a\\b 🏷️"), "a\\b 🏷️");
        for (said, n) in [("k", 0), ("", 0), ("Two Kettles", 2), (&"a ".repeat(17), 0), (&"a".repeat(300), 0)] { assert_eq!(words(&json!({"words": said})).len(), n, "{said}"); }
    }

    #[test]
    fn a_piece_ends_and_says_how_far_it_came() {
        let dir = tempfile::tempdir().unwrap();
        let convs: Vec<Conversation> = (0..10).map(|n| {
            let file = dir.path().join(format!("c{n}.jsonl"));
            std::fs::write(&file, format!("{}\n", json!({"type": "user", "message": {"role": "user", "content": format!("Water the kettle {n}")}}))).unwrap();
            Conversation { id: format!("find-{n}"), agent: "claude", file, ..Default::default() }
        }).collect();
        let (said, looked) = look(&convs, &["kettle".into()], Duration::ZERO);
        assert_eq!((said.len(), looked), (4, 4), "at least some, however little time there is");
        let (said, looked) = look(&convs, &["kettle".into()], Duration::from_secs(60));
        assert_eq!((said.len(), looked), (10, 10));
        assert_eq!((said[9].0, said[9].1["who"].as_str(), said[9].1["text"].as_str()), (9, Some("person"), Some("Water the kettle 9")));
    }
}
