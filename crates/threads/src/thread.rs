//! Threads: every agent's conversations in a repository's folders, as one list to find, read and
//! search. A thread is the conversation as its agent keeps it: nothing is copied. Its id is the start
//! of the agent's own session id, which a thread keeps for good.

use crate::{self as readers, Conversation, Turn};

/// Short id: the agent's session id, without opencode's ses_, cut to 8.
pub fn id_of(c: &Conversation) -> String {
    c.id.trim_start_matches("ses_").chars().take(8).collect()
}

/// The folders this repository is had in: its checkout and each worktree; else the folder itself.
pub fn folders() -> Vec<String> {
    let out = std::process::Command::new("git").args(["worktree", "list", "--porcelain"]).output();
    let text = out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let mut all: Vec<String> = text.lines().filter_map(|l| l.strip_prefix("worktree ")).map(str::to_string).collect();
    if all.is_empty() {
        all.push(std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default());
    }
    all
}

/// The folders under a repository's `root`: it and `folders`, and each folder named `root`.<name>, or
/// within either, that claude or pi have conversations of, one since removed too (as mallee names a
/// worktree). ponytail: found by claude's and pi's folders alone; another agent's conversation in a
/// removed worktree neither had one in is left out.
pub fn under(root: &str, folders: &[String]) -> Vec<String> {
    let root = root.trim_end_matches('/');
    let mut all: Vec<String> = Vec::new();
    for f in std::iter::once(root).chain(folders.iter().map(String::as_str)) {
        if !all.iter().any(|a| a == f) {
            all.push(f.to_string());
        }
    }
    for dir in crate::claude::alike(root).into_iter().chain(crate::pi::alike(root)) {
        let Some(cwd) = cwd_in(&dir) else { continue };
        let within = cwd == root || cwd.strip_prefix(root).is_some_and(|r| r.starts_with('.') || r.starts_with('/'));
        if within && !all.contains(&cwd) {
            all.push(cwd);
        }
    }
    all
}

/// The folder a conversation in this folder of an agent's was had in, as its first lines say.
fn cwd_in(dir: &std::path::Path) -> Option<String> {
    use std::io::BufRead;
    let file = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "jsonl"))?;
    let lines = std::io::BufReader::new(std::fs::File::open(file).ok()?).lines().take(30);
    lines.map_while(Result::ok).find_map(|l| cwd_of(&l))
}

/// A transcript line's "cwd", read where it stands: a whole line parsed only for one with escapes in it.
fn cwd_of(line: &str) -> Option<String> {
    let (_, rest) = line.split_once("\"cwd\":")?;
    let rest = rest.trim_start().strip_prefix('"')?;
    let (cwd, _) = rest.split_once('"')?;
    if cwd.contains('\\') {
        return serde_json::from_str::<serde_json::Value>(line).ok()?["cwd"].as_str().filter(|c| !c.is_empty()).map(str::to_string);
    }
    (!cwd.is_empty()).then(|| cwd.to_string())
}

pub fn all() -> Vec<Conversation> {
    readers::list_all(&folders())
}

/// The thread an id names: the one whose session id starts with it (or with ses_ and it).
pub fn find<'a>(threads: &'a [Conversation], id: &str) -> Result<&'a Conversation, String> {
    // a whole session id is that thread; of one there twice (copied to another folder or account),
    // the copy last written to, the first of a list
    if let Some(whole) = threads.iter().find(|c| c.id == id) {
        return Ok(whole);
    }
    let hits: Vec<&Conversation> = threads.iter().filter(|c| c.id.starts_with(id) || c.id.trim_start_matches("ses_").starts_with(id)).collect();
    match hits.as_slice() {
        [one] => Ok(one),
        [] => Err(format!("mallee-threads: no thread {id} here (list them)")),
        many => Err(format!("mallee-threads: {id} is the start of {} threads: say more of it", many.len())),
    }
}

/// Where a word starts a word in a lowercased text, from byte `from` on: "board" in "the board",
/// "boards" or "board's", not in "clipboard".
pub fn word_at(low: &str, word: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(i) = low.get(at..)?.find(word) {
        let i = at + i;
        if !low[..i].chars().next_back().is_some_and(char::is_alphanumeric) {
            return Some(i);
        }
        at = i + word.len();
    }
    None
}

/// The first tool result reporting this Git commit and the last request before it.
/// Keep just the request as we scan, even for a repository with years of transcripts.
pub fn committed(c: &Conversation, hash: &str) -> Option<(Turn, String)> {
    let (mut asked, mut found, mut n) = (String::new(), None, 0);
    let mut visit = |mut t: Turn| {
        n += 1;
        if t.kind == "asked" {
            asked = t.text;
        } else if found.is_none() && t.kind == "commit" && t.hash.len() >= 7 && hash.starts_with(&t.hash) {
            t.n = n;
            found = Some((t, std::mem::take(&mut asked)));
        }
    };
    if let Some(line) = crate::parser(c.agent) {
        crate::scan_lines(&c.file, line, 0, usize::MAX, |_| false, &mut visit).ok()?;
        if c.agent == "pi" {
            let mut live = crate::Ctx::default();
            crate::pi::add_live(&c.file, &mut live);
            live.turns.into_vec().into_iter().for_each(visit);
        }
    } else {
        readers::read(c).into_iter().for_each(visit);
    }
    found
}

/// Keep only the latest preview between requests. A caller holding an older one still owns it.
pub fn turns(c: &Conversation) -> std::sync::Arc<Vec<Turn>> {
    use std::sync::{Arc, Mutex};
    type Stamp = Option<(u64, std::time::SystemTime)>;
    struct Preview {
        source: Conversation,
        saved: Stamp,
        live: Stamp,
        turns: Arc<Vec<Turn>>,
    }
    static LAST: Mutex<Option<Preview>> = Mutex::new(None);
    let stamp = |file: &std::path::Path| {
        let meta = file.metadata().ok()?;
        Some((meta.len(), meta.modified().ok()?))
    };
    let saved = stamp(&c.file);
    let live = if c.agent == "pi" { stamp(&crate::pi::live_of(&c.file)) } else { None };
    {
        let mut last = LAST.lock().unwrap();
        if let Some(p) = &*last && p.source == *c && p.saved == saved && p.live == live {
            return p.turns.clone();
        }
        *last = None;
    }
    // The follower delivers the complete first batch without leaving a second copy in the cursor cache.
    let turns = Arc::new(if crate::parser(c.agent).is_some() {
        crate::Follower::new(c.clone()).changes()
    } else {
        readers::read(c)
    });
    *LAST.lock().unwrap() = Some(Preview { source: c.clone(), saved, live, turns: turns.clone() });
    turns
}

/// Warm the first conversation the caller is likely to open.
pub fn read_ahead(convs: &[Conversation]) {
    if let Some(c) = convs.first() {
        turns(c);
    }
}

/// Search a few transcripts at a time, keeping only the matches after each one.
pub fn search(convs: &[Conversation], words: &[String]) -> Vec<(String, Vec<Turn>)> {
    search_limited(convs, words, usize::MAX).into_iter().map(|(c, hits)| (c.id.clone(), hits)).collect()
}

/// Keep each match with its source, even for copies of the same session in other folders.
pub fn search_limited<'a>(convs: &'a [Conversation], words: &[String], per_thread: usize) -> Vec<(&'a Conversation, Vec<Turn>)> {
    search_each(convs, words, |c, words| {
        let hits: Vec<_> = said(c, words, per_thread).into_iter().take(per_thread).map(Spoken::turn).collect();
        (!hits.is_empty()).then_some(hits)
    })
}

/// The last matching turn in each conversation, in conversation order.
pub fn search_latest<'a>(convs: &'a [Conversation], words: &[String]) -> Vec<(&'a Conversation, Turn)> {
    search_each(convs, words, |c, words| matching(c, words, Selection::Latest).pop().map(Spoken::turn))
}

fn search_each<'a, T: Send>(convs: &'a [Conversation], words: &[String],
    select: impl Fn(&Conversation, &[String]) -> Option<T> + Sync,
) -> Vec<(&'a Conversation, T)> {
    let words: Vec<_> = words.iter().map(|w| w.to_lowercase()).collect();
    let find = |c: &'a Conversation| select(c, &words).map(|hits| (c, hits));
    std::thread::scope(|s| {
        let each = convs.len().div_ceil(4).max(1);
        let reads: Vec<_> = convs.chunks(each).map(|cs| s.spawn(move || cs.iter().filter_map(find).collect::<Vec<_>>())).collect();
        reads.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Spoken {
    n: u64,
    kind: String,
    at: String,
    text: String,
}

impl Spoken {
    fn turn(self) -> Turn {
        Turn { n: self.n, kind: self.kind, at: self.at, text: self.text, ..Default::default() }
    }
}

/// One index per transcript. A new reply rewrites only its own index.
#[derive(Clone, serde::Serialize, serde::Deserialize, Default)]
struct Index {
    key: String,
    stamp: (i64, u64, Option<std::time::SystemTime>),
    size: u64,
    offset: u64,
    count: u64,
    words: Vec<Spoken>,
}

impl Index {
    fn add(&mut self, t: Turn) {
        self.count += 1;
        if !t.text.is_empty() {
            self.words.push(Spoken { n: self.count, kind: t.kind, at: t.at, text: t.text });
        }
    }
}

// A longer prefix can only remove matches. Keep small hit sets for the next keystroke.
// These are never written over the full on-disk index.
type Hits = std::collections::HashMap<String, (Vec<String>, Index)>;
static HITS: std::sync::LazyLock<std::sync::Mutex<Hits>> = std::sync::LazyLock::new(Default::default);

/// By which a conversation's index is known, and where it is kept.
fn index_of(c: &Conversation) -> (String, std::path::PathBuf) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let key = format!("{}:{}:{}", c.agent, c.id, c.file.display());
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    let path = crate::kept_file().with_file_name("said-3").join(format!("{:016x}.json", hash.finish()));
    (key, path)
}

/// Its words are no longer kept for the search: it was deleted.
pub fn forget(c: &Conversation) {
    let (key, path) = index_of(c);
    HITS.lock().unwrap().remove(&key);
    let _ = std::fs::remove_file(path);
}

fn index(c: &Conversation, words: &[String]) -> Index {
    let (key, path) = index_of(c);
    let meta = c.file.metadata().ok();
    let size = meta.as_ref().map_or(0, |m| m.len());
    let stamp = (c.active, c.turns, meta.and_then(|m| m.modified().ok()));
    if let Some((prior, hits)) = HITS.lock().unwrap().remove(&key)
        && hits.size == size && hits.stamp == stamp
        && prior.iter().all(|p| words.iter().any(|w| w.starts_with(p)))
    {
        return hits;
    }
    let mut index = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Index>(&b).ok())
        .filter(|i| i.key == key).unwrap_or_default();
    if index.key == key && index.size == size && index.stamp == stamp {
        return index;
    }
    let line = crate::parser(c.agent);
    if line.is_none() || size <= index.size || index.offset > index.size {
        index = Index::default();
    }
    if let Some(line) = line {
        let Ok((_, read)) = crate::scan_lines(&c.file, line, index.offset, usize::MAX, |_| false, |t| index.add(t)) else {
            return index;
        };
        index.offset = read;
    } else {
        for t in crate::read(c) {
            index.add(t);
        }
    }
    index.key = key;
    index.stamp = stamp;
    index.size = size;
    let _ = crate::save_cache(&path, &index);
    index
}

fn said(c: &Conversation, words: &[String], per_thread: usize) -> Vec<Spoken> {
    matching(c, words, Selection::First(per_thread))
}

enum Selection { First(usize), Latest }

fn matching(c: &Conversation, words: &[String], selection: Selection) -> Vec<Spoken> {
    let mut index = index(c, words);
    if !words.is_empty() {
        // One hit beyond the cache limit proves the set is too large to reuse.
        const CACHE_HITS: usize = 16;
        let hits = index.words.into_iter().filter(|t| contains(&t.text, words));
        index.words = match selection {
            Selection::First(limit) => hits.take(limit.max(CACHE_HITS + 1)).collect(),
            Selection::Latest => {
                let mut recent: Vec<_> = hits.rev().take(CACHE_HITS + 1).collect();
                // A subsequent forward search can reuse the complete small set.
                recent.reverse();
                recent
            }
        };
        // Limit the working set even for common words and projects with years of history.
        if index.stamp.2.is_some() && index.words.len() <= CACHE_HITS
            && words.len() <= 16 && words.iter().map(String::len).sum::<usize>() <= 256
            && index.words.iter().map(|t| t.text.len() + t.at.len()).sum::<usize>() <= 4096
        {
            let mut hits = HITS.lock().unwrap();
            if hits.len() >= 256 && let Some(old) = hits.keys().next().cloned() {
                hits.remove(&old);
            }
            hits.insert(index.key.clone(), (words.to_vec(), index.clone()));
        }
    }
    // Pi's pending text can change independently of the saved transcript. Never persist it twice.
    if c.agent == "pi" {
        let mut live = crate::Ctx::default();
        crate::pi::add_live(&c.file, &mut live);
        let saved = index.count;
        let mut pending = live.turns.into_vec().into_iter().enumerate()
            .filter(|(_, t)| !t.text.is_empty() && (words.is_empty() || contains(&t.text, words)))
            .map(|(i, t)| Spoken { n: saved + i as u64 + 1, kind: t.kind, at: t.at, text: t.text });
        match selection {
            Selection::Latest => index.words.extend(pending.next_back()),
            Selection::First(_) => index.words.extend(pending),
        }
    }
    index.words
}

/// Whether it says every word, each given in lower case, at a word's start.
pub fn contains(text: &str, words: &[String]) -> bool {
    let text = text.to_lowercase();
    words.iter().all(|w| word_at(&text, w, 0).is_some())
}

/// The turns that say every word (any case, at a word's start), each a match.
pub fn matches<'a>(turns: &'a [Turn], words: &[String]) -> Vec<&'a Turn> {
    let words: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    turns.iter().filter(|t| !t.text.is_empty() && contains(&t.text, &words)).collect()
}

/// When a conversation was begun: its file's birth, else its last write.
pub fn begun(c: &Conversation) -> i64 {
    if c.agent == "grok"
        && let Some(at) = crate::grok::begun(c) {
            return at;
        }
    if c.agent == "opencode"
        && let Some(at) = crate::opencode::begun(&c.id) {
            return at;
        }
    std::fs::metadata(&c.file)
        .and_then(|m| m.created())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(c.active, |d| d.as_secs() as i64)
}

/// The conversation an agent process identifies, even before its first message.
pub fn session(pid: &str, agent: &str) -> Option<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    match agent {
        "claude" | "claude-code" => std::fs::read_to_string(format!("{home}/.claude/sessions/{pid}.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| v["sessionId"].as_str().map(str::to_string)),
        "agy" => crate::agy::session(pid),
        // grok leases the session it has open, the lease's first line its pid: the newest of its leases
        "grok" => std::fs::read_dir(format!("{home}/.grok/agent-host/session-leases"))
            .ok()?
            .flatten()
            .filter(|d| std::fs::read_to_string(d.path()).is_ok_and(|t| t.lines().next() == Some(pid)))
            .max_by_key(|d| d.metadata().and_then(|m| m.modified()).ok())
            .and_then(|d| d.path().file_stem().map(|s| s.to_string_lossy().into_owned())),
        _ => None,
    }
}

/// When a process began, seconds since 1970 (now less how long ps says it has run).
fn started(pid: &str) -> Option<i64> {
    let out = std::process::Command::new("ps").args(["-o", "etime=", "-p", pid]).output().ok()?;
    let ran = ran_for(String::from_utf8_lossy(&out.stdout).trim())?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    Some(now - ran)
}

/// Whether a conversation may be the one this process has open: written to since the process began, or, of one started
/// `new`, begun since. Yes where nobody can say when the process began.
pub fn may_have(c: &Conversation, pid: &str, new: bool) -> bool {
    started(pid).is_none_or(|at| (if new { begun(c) } else { c.active.max(crate::mtime(&c.file)) }) + 2 >= at)
}

/// ps's elapsed time, [[dd-]hh:]mm:ss, in seconds.
fn ran_for(t: &str) -> Option<i64> {
    let (days, rest) = t.split_once('-').map_or(Some((0, t)), |(d, r)| d.parse::<i64>().ok().map(|d| (d, r)))?;
    let secs = rest.split(':').try_fold(0i64, |a, p| p.parse::<i64>().ok().map(|n| a * 60 + n))?;
    Some(days * 86400 + secs)
}

/// The thread a process has open: the one its agent says (claude's session file, grok's lease); else, of
/// its agent's here, the first begun since the process started (two of one agent in a folder each have
/// their own, not both the newest), and the newest when it began none (one it resumed).
pub fn of<'a>(threads: &'a [Conversation], pid: &str, agent: &str, cwd: &str) -> Option<&'a Conversation> {
    let agent = if agent == "claude-code" { "claude" } else { agent };
    if let Some(id) = session(pid, agent) {
        return threads.iter().find(|c| c.id == id);
    }
    // agy's own files say it, or it has none yet: the newest here can be another agy's
    if agent == "agy" { return None; }
    let here: Vec<&Conversation> = threads.iter().filter(|c| c.agent == agent && c.cwd.trim_end_matches('/') == cwd.trim_end_matches('/')).collect();
    let since = started(pid);
    since
        .and_then(|s| here.iter().filter(|c| begun(c) >= s - 2).min_by_key(|c| begun(c)))
        .or_else(|| here.iter().max_by_key(|c| c.active))
        .copied()
}


#[cfg(test)]
mod tests {
    #[test]
    fn a_lines_cwd_is_read_without_parsing_it() {
        assert_eq!(super::cwd_of(r#"{"type":"user","cwd":"/a/b c","x":1}"#).as_deref(), Some("/a/b c"));
        assert_eq!(super::cwd_of(r#"{"cwd": "/a/\"q\"","x":1}"#).as_deref(), Some("/a/\"q\""));
        assert_eq!(super::cwd_of(r#"{"type":"summary"}"#), None);
        assert_eq!(super::cwd_of(r#"{"cwd":""}"#), None);
    }

    use super::*;
    use std::io::Write;

    fn conv(agent: &'static str, id: &str) -> Conversation {
        Conversation { agent, id: id.into(), ..Default::default() }
    }

    #[test]
    fn an_id_names_one_thread() {
        let threads = [conv("claude", "4f2a91c0-aaaa"), conv("opencode", "ses_4f2b1234"), conv("codex", "019a-77")];
        assert_eq!(id_of(&threads[1]), "4f2b1234");
        assert_eq!(find(&threads, "4f2a").unwrap().agent, "claude");
        assert_eq!(find(&threads, "4f2b").unwrap().agent, "opencode", "without its ses_");
        assert!(find(&threads, "4f2").is_err(), "two start so");
        assert!(find(&threads, "zz").is_err());
        let copies = [conv("claude", "4f2a91c0-aaaa"), conv("claude", "4f2a91c0-aaaa")];
        assert!(std::ptr::eq(find(&copies, "4f2a91c0-aaaa").unwrap(), &copies[0]), "a whole id: its first copy");
    }

    #[test]
    fn an_agents_thread_is_its_newest_in_its_folder() {
        let at = |agent, id: &str, cwd: &str, active| Conversation { agent, id: id.into(), cwd: cwd.into(), active, ..Default::default() };
        let threads = [at("codex", "old", "/w", 1), at("codex", "new", "/w/", 5), at("codex", "else", "/x", 9), at("pi", "pi", "/w", 7)];
        assert_eq!(of(&threads, "0", "codex", "/w").unwrap().id, "new");
        assert!(of(&threads, "0", "grok", "/w").is_none());
        assert!(of(&[at("agy", "another's", "/w", 5)], "0", "agy", "/w").is_none(), "never a guess");
    }

    #[test]
    fn a_commit_keeps_the_preceding_request_and_its_position() {
        let file = std::env::temp_dir().join(format!("mallee-threads-commit-{}.jsonl", std::process::id()));
        let c = Conversation { file: file.clone(), ..conv("codex", "log") };
        std::fs::write(&file, r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"first"}]}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"commit this"}]}}
{"type":"response_item","payload":{"type":"function_call_output","output":"[main 1234abc] hello"}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"later"}]}}
"#).unwrap();
        let (made, asked) = committed(&c, "1234abcd").unwrap();
        assert_eq!(asked, "commit this");
        assert_eq!(made, readers::read(&c)[2]);
        assert!(committed(&c, "1234abd").is_none());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn an_unchanged_conversation_is_read_once() {
        let f = std::env::temp_dir().join(format!("mallee-threads-turns-{}.jsonl", std::process::id()));
        std::fs::write(&f, r#"{"type":"user","timestamp":"t1","message":{"content":"the board, please"}}"#.to_string() + "\n").unwrap();
        let mut c = Conversation { agent: "claude", id: format!("t{}", std::process::id()), file: f.clone(), active: 1, turns: 1, ..Default::default() };
        let preview = std::sync::Arc::downgrade(&turns(&c));
        let a = turns(&c);
        assert!(std::sync::Arc::ptr_eq(&a, &preview.upgrade().unwrap()), "reused between calls");
        assert!(!crate::TAILS.lock().unwrap().as_ref().is_some_and(|tails| tails.contains_key(&c.file)));
        assert_eq!(search(std::slice::from_ref(&c), &["board".into()]).len(), 1);
        c.active = 2;
        assert!(!std::sync::Arc::ptr_eq(&a, &turns(&c)), "written to since: read again");
        drop(a);
        assert!(preview.upgrade().is_none(), "released when the preview changed");
        std::fs::write(&f, "{\"type\":\"user\",\"message\":{\"content\":\"new\"}}\n").unwrap();
        assert_eq!(turns(&c)[0].text, "new");
        std::fs::remove_file(&f).unwrap();

        // Pi can start and retract a pending reply without changing the saved transcript.
        c.agent = "pi";
        let live = crate::pi::live_of(&c.file);
        assert!(turns(&c).is_empty());
        let msg = serde_json::json!({"type":"message","message":{"role":"assistant","content":"pending"}});
        std::fs::write(&live, format!("{{\"size\":-1}}\n{msg}\n")).unwrap();
        assert_eq!(turns(&c)[0].text, "pending");
        let latest = || search_latest(std::slice::from_ref(&c), &["pend".into()]);
        assert_eq!(latest()[0].1.text, "pending");
        let other = serde_json::json!({"type":"message","message":{"role":"user","content":"other"}});
        writeln!(std::fs::OpenOptions::new().append(true).open(&live).unwrap(), "{other}\n{msg}\n{other}").unwrap();
        assert_eq!(latest()[0].1.n, 3);
        std::fs::remove_file(live).unwrap();
        assert!(latest().is_empty());
        assert!(turns(&c).is_empty());
        forget(&c);
    }

    #[test]
    fn a_grown_transcript_is_searched_on_from_where_it_was_read() {
        let f = std::env::temp_dir().join(format!("mallee-threads-grown-{}.jsonl", std::process::id()));
        let line = |text: &str| format!(r#"{{"type":"user","timestamp":"t1","message":{{"content":"{text}"}}}}"#) + "\n";
        std::fs::write(&f, line("the board, please")).unwrap();
        let mut c = Conversation { agent: "claude", id: format!("g{}", std::process::id()), file: f.clone(), active: 1, turns: 1, ..Default::default() };
        assert_eq!(said(&c, &[], usize::MAX).len(), 1);
        std::fs::OpenOptions::new().append(true).open(&f).unwrap().write_all(line("and the kettle").as_bytes()).unwrap();
        c.active = 2;
        let t = said(&c, &[], usize::MAX);
        assert_eq!(t.iter().map(|t| (t.n, t.text.as_str())).collect::<Vec<_>>(), [(1, "the board, please"), (2, "and the kettle")], "the new turn alone read, numbered on");
        c.active = 3;
        assert_eq!(said(&c, &[], usize::MAX).len(), 2, "nothing read twice");
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    fn search_tracks_partial_replies_and_keeps_copies_of_one_id_separate() {
        let root = std::env::temp_dir().join(format!("mallee-search-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let c = Conversation { agent: "codex", id: "same".into(), file: root.join("one.jsonl"), ..Default::default() };
        let other = Conversation { file: root.join("two.jsonl"), ..c.clone() };
        let line = |text: &str| serde_json::json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"text":text}]}}).to_string();
        std::fs::write(&c.file, format!("{}\n{}", line("first"), line("next"))).unwrap();
        std::fs::write(&other.file, format!("{}\n", line("elsewhere"))).unwrap();
        assert_eq!(said(&c, &[], usize::MAX).len(), 1);
        assert_eq!(said(&other, &[], usize::MAX)[0].text, "elsewhere");
        let mut file = std::fs::OpenOptions::new().append(true).open(&c.file).unwrap();
        writeln!(file).unwrap();
        let got = said(&c, &[], usize::MAX);
        assert_eq!((got.len(), got[1].n, got[1].text.as_str()), (2, 2, "next"));
        std::fs::write(&c.file, format!("{}\n", line("replaced"))).unwrap();
        assert_eq!(said(&c, &[], usize::MAX)[0].text, "replaced");
        assert!(!crate::TAILS.lock().unwrap().as_ref().is_some_and(|tails| tails.contains_key(&c.file)));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn narrowing_a_query_rechecks_the_source_and_broadening_restores_misses() {
        use std::io::Write;
        let file = std::env::temp_dir().join(format!("mallee-prefix-{}.jsonl", std::process::id()));
        let c = Conversation { agent: "claude", id: "test".into(), file: file.clone(), ..Default::default() };
        let mut out = std::fs::File::create(&file).unwrap();
        let msg = |s: &str| serde_json::json!({"type":"user","message":{"content":s}});
        writeln!(out, "{}\n{}\n{}", msg("blue board"), msg("brown boots"), msg("blue velvet")).unwrap();
        let find = |ws: &[&str]| said(&c, &ws.iter().map(|w| w.to_string()).collect::<Vec<_>>(), usize::MAX).into_iter().map(|t| t.n).collect::<Vec<_>>();
        let hits = search_limited(std::slice::from_ref(&c), &["bo".into()], 1);
        assert_eq!(hits[0].1.len(), 1);
        assert_eq!(hits[0].1[0].n, 1);
        assert_eq!(find(&["bo"]), [1, 2]);
        assert_eq!(find(&["blue", "boa"]), [1]);
        assert_eq!(find(&["blue"]), [1, 3]);
        assert!(find(&["red"]).is_empty());
        writeln!(out, "{}", msg("reddish")).unwrap();
        assert_eq!(find(&["redd"]), [4]);
        assert_eq!(find(&["brown"]), [2]);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn latest_keeps_rare_hits_in_order_and_never_caches_a_suffix() {
        let file = std::env::temp_dir().join(format!("mallee-latest-{}.jsonl", std::process::id()));
        let c = Conversation { agent: "claude", id: "latest".into(), file, ..Default::default() };
        let mut out = std::fs::File::create(&c.file).unwrap();
        for text in ["Éclair", "École"].into_iter().chain(std::iter::repeat_n("Été", 20)).chain(["other"]) {
            writeln!(out, "{}", serde_json::json!({"type":"user","message":{"content":text}})).unwrap();
        }
        let threads = std::slice::from_ref(&c);
        let latest = |word: &str| search_latest(threads, &[word.into()]).pop().unwrap().1;
        assert_eq!(latest("é").n, 22);
        let hit = latest("ÉC");
        assert_eq!((hit.n, hit.text.as_str()), (2, "École"));
        let key = index_of(&c).0;
        assert_eq!(HITS.lock().unwrap().get(&key).map(|(_, i)| i.words.len()), Some(2));
        assert_eq!(search_limited(threads, &["éc".into()], 1)[0].1[0].n, 1);
        assert_eq!(latest("écl").n, 1);
        assert_eq!(latest("é").n, 22);
        forget(&c);
        std::fs::remove_file(&c.file).unwrap();
    }

    #[test]
    fn limited_search_never_caches_a_partial_result() {
        let file = std::env::temp_dir().join(format!("mallee-limit-{}.jsonl", std::process::id()));
        let c = Conversation { agent: "claude", id: "limit".into(), file, ..Default::default() };
        let mut out = std::fs::File::create(&c.file).unwrap();
        for i in 1..=20 {
            let text = if i == 20 { "boardwalk" } else { "board" };
            writeln!(out, "{}", serde_json::json!({"type":"user","message":{"content":text}})).unwrap();
        }
        let words = ["board".to_string()];
        assert_eq!(said(&c, &words, 1).len(), 17);
        let threads = std::slice::from_ref(&c);
        let hits = search_limited(threads, &words, 19);
        assert_eq!(hits[0].1.iter().map(|t| t.n).collect::<Vec<_>>(), (1..=19).collect::<Vec<_>>());
        let narrowed = search_limited(threads, &["boardw".into()], 1);
        assert_eq!(narrowed[0].1[0].n, 20);
        forget(&c);
        std::fs::remove_file(&c.file).unwrap();
    }

    #[test]
    fn search_takes_turns_with_every_word() {
        let t = |text: &str| Turn { kind: "said".into(), text: text.into(), ..Default::default() };
        let turns = [t("The retry loop sleeps"), t("retry once"), t("")];
        let words = ["RETRY".to_string(), "sleeps".to_string()];
        assert_eq!(matches(&turns, &words).len(), 1);
        let turns = [t("save clipboard images"), t("the boards' tasks")];
        assert_eq!(matches(&turns, &["board".to_string()]).len(), 1, "at a word's start only");
        assert_eq!(word_at("clipboard, board", "board", 0), Some(11));
    }
}

#[cfg(test)]
mod process_tests {
    #[test]
    fn ps_elapsed_times_are_read() {
        assert_eq!(super::ran_for("05:07"), Some(307));
        assert_eq!(super::ran_for("1:02:03"), Some(3723));
        assert_eq!(super::ran_for("2-00:00:10"), Some(172_810));
        assert_eq!(super::ran_for(""), None);
    }
}
