//! Findings written: add, reply, address, resolve, reopen, wontfix, retype and readdress, each under the store's lock, read fresh, changed, and
//! written back whole (a temp file renamed over the review), so a reader beside it never sees half of one.

use std::io::Write as _;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use super::model::{Anchor, Post, Review, Thread};
use super::store::Repo;
use crate::{Error, Result};

fn refuse(message: impl Into<String>, fix: &str) -> Error {
    Error { code: "refused".into(), message: message.into(), fix: fix.into() }
}

/// Who writes: a name, and whether an agent (an agent claims a fix; only a person confirms one).
#[derive(Debug, Clone)]
pub struct Author {
    pub name: String,
    pub agent: bool,
}

impl Author {
    /// MALLEE_REVIEW_AUTHOR, else git's user.name, else "unknown"; an agent when MALLEE_REVIEW_AGENT is set.
    pub fn from_env(repo: &Repo) -> Author {
        let name = std::env::var("MALLEE_REVIEW_AUTHOR").ok().filter(|n| !n.is_empty()).or_else(|| {
            let out = Command::new("git").current_dir(&repo.root).args(["config", "user.name"]).output().ok()?;
            Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|n| !n.is_empty())
        });
        Author { name: name.unwrap_or_else(|| "unknown".into()), agent: by_agent() }
    }
}

fn by_agent() -> bool { std::env::var_os("MALLEE_REVIEW_AGENT").is_some_and(|v| !v.is_empty()) }

/// A finding to file: where, what kind, for whom; the words go to `add`.
#[derive(Debug, Clone, Default)]
pub struct New {
    pub file: String,
    pub line: i64,
    pub end_line: i64,
    /// "old" or "new" (the default)
    pub side: String,
    /// issue, suggestion, note, praise or question; empty reads it from the words ("issue: …"), else note
    pub kind: String,
    /// blocker, major, minor, nit or empty; empty reads it from the words too
    pub severity: String,
    /// "" everyone, "author", "me", or an agent's name
    pub for_: String,
    /// a command that passes once it is fixed
    pub check: String,
    /// the lines that replace the ones it covers
    pub suggest: String,
}

const KINDS: &[&str] = &["issue", "suggestion", "note", "praise", "question"];
const LEVELS: &[&str] = &["blocker", "major", "minor", "nit"];

/// "issue: x" → ("issue", "x"), read off a body's first word.
fn prefixed<'a>(body: &'a str, words: &[&'static str]) -> Option<(&'static str, &'a str)> {
    words.iter().find_map(|w| {
        let p = format!("{w}:");
        body.get(..p.len()).filter(|h| h.eq_ignore_ascii_case(&p)).map(|_| (*w, body[p.len()..].trim()))
    })
}

/// Now as the review file keeps it (RFC 3339, UTC, nanoseconds without trailing zeros).
pub fn now() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let (secs, nanos) = (d.as_secs() as i64, d.subsec_nanos());
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // days since 1970 to a civil date (Howard Hinnant's)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let frac = if nanos == 0 { String::new() } else { format!(".{nanos:09}").trim_end_matches('0').to_string() };
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}{frac}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

fn token() -> String {
    let mut raw = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut raw)).is_err() {
        // ponytail: no /dev/urandom (not unix): the clock is unique enough for a uid
        raw[..16].copy_from_slice(&SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos().to_le_bytes());
    }
    raw.iter().map(|b| format!("{b:02x}")).collect()
}

/// A file's lines: the last newline dropped first.
pub fn lines(text: &str) -> Vec<String> {
    text.strip_suffix('\n').unwrap_or(text).split('\n').map(String::from).collect()
}

// --- anchors ---

const WINDOW: i64 = 25;
const CONTEXT: usize = 2;

pub fn anchor_at(lines: &[String], line: i64) -> Anchor {
    if line < 1 || line as usize > lines.len() {
        return Anchor::default();
    }
    let i = line as usize - 1;
    Anchor { text: lines[i].clone(), before: lines[i.saturating_sub(CONTEXT)..i].to_vec(), after: lines[(i + 1).min(lines.len())..(i + 1 + CONTEXT).min(lines.len())].to_vec() }
}

fn anchor_empty(a: &Anchor) -> bool {
    a.before.is_empty() && a.after.is_empty()
}

/// Where the anchored line is now, near `at`: 0 when it is gone or cannot be told from its twins.
pub fn find(lines: &[String], want: &Anchor, at: i64) -> i64 {
    if want.text.is_empty() {
        return 0;
    }
    let (low, high) = ((at - WINDOW).max(1), (at + WINDOW).min(lines.len() as i64));
    let found: Vec<i64> = (low..=high).filter(|n| lines[*n as usize - 1] == want.text).collect();
    match found.as_slice() {
        [] => 0,
        [one] => *one,
        _ if anchor_empty(want) => *found.iter().min_by_key(|n| (*n - at).abs()).unwrap_or(&0),
        _ => match found.iter().filter(|n| intact(lines, **n, want)).collect::<Vec<_>>().as_slice() {
            [one] => **one,
            _ => 0,
        },
    }
}

pub fn intact(lines: &[String], at: i64, want: &Anchor) -> bool {
    let i = at - 1;
    let before = want.before.iter().rev().enumerate().all(|(o, t)| {
        let n = i - (o as i64 + 1);
        n >= 0 && lines[n as usize] == *t
    });
    let after = want.after.iter().enumerate().all(|(o, t)| {
        let n = (i + o as i64 + 1) as usize;
        n < lines.len() && lines[n] == *t
    });
    before && after
}

// --- reading a side of a file ---

impl Review {
    /// One side of a file: "old" at the base, "new" at the head (or on disk while the review is of the work tree,
    /// or its checkout sits at the head). A path not there reads as empty.
    pub fn content(&self, repo: &Repo, path: &str, side: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.content_bytes(repo, path, side)?).into_owned())
    }

    /// The same as bytes (a file that is not UTF-8 is read all the same).
    pub fn content_bytes(&self, repo: &Repo, path: &str, side: &str) -> Result<Vec<u8>> {
        let commit = if side == "new" { &self.head } else { &self.base };
        let disk = || std::fs::read(Path::new(&self.checkout).join(path)).ok();
        if commit.is_empty() {
            return Ok(disk().unwrap_or_default());
        }
        if side == "new" && !self.checkout.is_empty() && self.checkout != repo.root {
            let at = Command::new("git").args(["-C", &self.checkout, "rev-parse", "HEAD"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
            if at.as_deref() == Some(commit.as_str()) && let Some(body) = disk() {
                return Ok(body);
            }
        }
        let out = Command::new("git").current_dir(&repo.root).args(["show", &format!("{commit}:{path}")]).output().map_err(|e| refuse(format!("git: {e}"), ""))?;
        if out.status.success() {
            return Ok(out.stdout);
        }
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("does not exist") || err.contains("exists on disk, but not in") {
            return Ok(vec![]);
        }
        Err(refuse(format!("git show {commit}:{path}: {}", err.trim()), ""))
    }

    /// A file's text kept in the review (by the first 16 hex of its sha256), for a later claim to diff against.
    pub fn remember(&mut self, text: String) -> String {
        use sha2::Digest;
        let key: String = sha2::Sha256::digest(text.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
        self.snapshots.insert(key.clone(), text);
        key
    }

    pub fn touch(&mut self) {
        self.revision += 1;
        self.extra.insert("updated_at".into(), now().into());
    }

    pub fn thread_mut(&mut self, id: &str) -> Result<&mut Thread> {
        self.threads.iter_mut().find(|t| t.id == id).ok_or_else(|| Error { code: "not_found".into(), message: format!("no finding called `{id}` — `mallee review threads` lists them"), fix: String::new() })
    }

    /// A new finding, anchored on its line, its file's text kept; numbered t<next>.
    pub fn add(&mut self, repo: &Repo, new: New, author: &Author, body: &str) -> Result<Thread> {
        let (kind, text) = match prefixed(body, KINDS) {
            Some((k, rest)) if new.kind.is_empty() => (k.to_string(), rest),
            Some((_, rest)) => (new.kind.clone(), rest),
            None => (if new.kind.is_empty() { "note".into() } else { new.kind.clone() }, body),
        };
        let (severity, text) = match prefixed(text, LEVELS) {
            Some((l, rest)) if new.severity.is_empty() => (l.to_string(), rest),
            Some((_, rest)) => (new.severity.clone(), rest),
            None => (new.severity.clone(), text),
        };
        if text.trim().is_empty() {
            return Err(refuse("a finding needs something said", "`mallee review add -f FILE -l N \"what is wrong\"`"));
        }
        if !KINDS.contains(&kind.as_str()) {
            return Err(refuse("--type must be one of issue, suggestion, note, praise", ""));
        }
        if !severity.is_empty() && !LEVELS.contains(&severity.as_str()) {
            return Err(refuse("--severity must be one of blocker, major, minor, nit", ""));
        }
        let side = if new.side.is_empty() { "new".to_string() } else { new.side };
        let mut t = Thread { file: new.file, line: new.line, end_line: new.end_line, side, kind, severity, check: new.check, suggest: new.suggest, for_: new.for_.strip_prefix("everyone").unwrap_or(&new.for_).to_string(), ..Thread::default() };
        if !t.file.is_empty() {
            let body = lines(&self.content(repo, &t.file, &t.side)?);
            if t.line > body.len() as i64 {
                return Err(refuse(format!("`{}` has {} lines; no line {}", t.file, body.len(), t.line), ""));
            }
            if t.line > 0 {
                t.anchor = anchor_at(&body, t.line);
            }
            let fresh = self.content(repo, &t.file, "new").unwrap_or_default();
            if !fresh.is_empty() {
                let key = self.remember(fresh);
                t.extra.insert("file_snapshot".into(), key.into());
            }
        }
        if !t.suggest.is_empty() {
            let body = lines(&self.content(repo, &t.file, "new")?);
            let last = t.end_line.max(t.line);
            if t.line < 1 || last > body.len() as i64 {
                return Err(refuse(format!("`{}` has {} lines; the suggestion covers {}-{}", t.file, body.len(), t.line, last), ""));
            }
            t.suggest_from = body[t.line as usize - 1..last as usize].join("\n");
        }
        let next = self.extra.get("next_thread").and_then(|v| v.as_i64()).unwrap_or(0) + 1;
        self.extra.insert("next_thread".into(), next.into());
        t.id = format!("t{next}");
        t.extra.insert("uid".into(), token().into());
        t.state = "open".into();
        t.posts.push(post(author, text));
        self.threads.push(t.clone());
        self.touch();
        Ok(t)
    }

    pub fn reply(&mut self, id: &str, author: &Author, body: &str) -> Result<Thread> {
        if body.trim().is_empty() {
            return Err(refuse("a reply needs something said", "`mallee review reply t3 \"…\"`"));
        }
        let t = self.thread_mut(id)?;
        t.posts.push(post(author, body));
        let t = t.clone();
        self.touch();
        Ok(t)
    }

    /// A fix claimed: the note said, the diff from what was filed on to now kept as its evidence, and the
    /// finding anchored on the code as the fix leaves it. One whose line was gone already keeps what it was
    /// written on: its old line number is some other line's now.
    pub fn address(&mut self, repo: &Repo, id: &str, author: &Author, note: &str) -> Result<Thread> {
        let t = self.thread_mut(id)?.clone();
        if note.is_empty() {
            return Err(refuse(format!("say what you changed: `mallee review address {id} -m \"…\"`"), ""));
        }
        let claim = self.claim(repo, &t);
        let now_text = if t.file.is_empty() { None } else { self.content(repo, &t.file, &t.side).ok() };
        let t = self.thread_mut(id)?;
        t.posts.push(post(author, note));
        t.stand("addressed");
        t.claim = claim;
        if let Some(text) = now_text && t.line > 0 && t.state != "detached" {
            let now = lines(&text);
            if find(&now, &t.anchor, t.line) == 0 {
                t.anchor = anchor_at(&now, t.line);
            }
        }
        t.addressed_at = Some(now());
        let t = t.clone();
        self.touch();
        Ok(t)
    }

    fn claim(&self, repo: &Repo, t: &Thread) -> String {
        let Some(was) = t.extra.get("file_snapshot").and_then(|v| v.as_str()).and_then(|k| self.snapshots.get(k)) else { return String::new() };
        let now = std::fs::read_to_string(Path::new(&self.checkout).join(&t.file)).ok().or_else(|| self.content(repo, &t.file, "new").ok());
        match now {
            Some(now) if now != *was => unified(&t.file, was, &now),
            _ => String::new(),
        }
    }

    /// resolve (a person only), reopen (saying why, if it is said) or wontfix (saying why, always).
    pub fn verb(&mut self, id: &str, author: &Author, verb: &str, note: &str) -> Result<Thread> {
        let t = self.thread_mut(id)?;
        match verb {
            "resolve" if author.agent => return Err(refuse("an agent claims a fix with `address`; a person confirms it with `resolve`", "")),
            "resolve" => t.stand("resolved"),
            "reopen" => {
                if !note.is_empty() {
                    t.posts.push(post(author, note));
                }
                t.stand("open");
            }
            "wontfix" if note.is_empty() => return Err(refuse("a decision not to fix needs a reason: `-m \"…\"`", "")),
            "wontfix" => {
                t.posts.push(post(author, note));
                t.stand("wontfix");
            }
            _ => return Err(refuse(format!("no such verb `{verb}`"), "")),
        }
        let t = t.clone();
        self.touch();
        Ok(t)
    }

    pub fn retype(&mut self, id: &str, kind: &str) -> Result<Thread> {
        if !KINDS.contains(&kind) {
            return Err(refuse("type must be one of issue, suggestion, note, praise", ""));
        }
        let t = self.thread_mut(id)?;
        t.kind = kind.into();
        let t = t.clone();
        self.touch();
        Ok(t)
    }

    /// Who it is for: "everyone" (or ""), "author", "me", or an agent's name.
    pub fn readdress(&mut self, id: &str, who: &str) -> Result<Thread> {
        let t = self.thread_mut(id)?;
        t.for_ = if who == "everyone" { String::new() } else { who.into() };
        let t = t.clone();
        self.touch();
        Ok(t)
    }
}

fn post(author: &Author, body: &str) -> Post {
    Post { author: author.name.clone(), at: now(), body: body.into(), agent: author.agent, ..Post::default() }
}

/// One hunk, from the first line that differs to the last.
fn unified(path: &str, before: &str, after: &str) -> String {
    let (l, r) = (lines(before), lines(after));
    let mut common = 0;
    while common < l.len() && common < r.len() && l[common] == r[common] {
        common += 1;
    }
    let mut tail = 0;
    while tail < l.len() - common && tail < r.len() - common && l[l.len() - 1 - tail] == r[r.len() - 1 - tail] {
        tail += 1;
    }
    let (removed, added) = (&l[common..l.len() - tail], &r[common..r.len() - tail]);
    let mut out = format!("--- a/{path}\n+++ b/{path}\n");
    if removed.is_empty() && added.is_empty() {
        return out;
    }
    out += &format!("@@ -{},{} +{},{} @@\n", common + 1, removed.len(), common + 1, added.len());
    removed.iter().for_each(|x| out += &format!("-{x}\n"));
    added.iter().for_each(|x| out += &format!("+{x}\n"));
    out
}

// --- the store ---

impl Repo {
    /// The review written whole: a temp file in the same folder, renamed over it. An agent's says when
    /// (`agent_at`): a mallee beside it shows what an agent did, not what the person did in another tab.
    pub fn write(&self, slug: &str, r: &Review) -> Result<()> {
        let mut r = r.clone();
        if by_agent() { r.extra.insert("agent_at".into(), now().into()); }
        let dir = self.reviews();
        std::fs::create_dir_all(&dir).map_err(|e| refuse(e.to_string(), ""))?;
        let mut body = serde_json::to_vec_pretty(&r).map_err(|e| refuse(e.to_string(), ""))?;
        body.push(b'\n');
        let temp = dir.join(format!(".write-{}", token()));
        let done = std::fs::File::create(&temp).and_then(|mut f| f.write_all(&body)).and_then(|()| std::fs::rename(&temp, self.path(slug)));
        if let Err(e) = done {
            let _ = std::fs::remove_file(&temp);
            return Err(refuse(e.to_string(), ""));
        }
        Ok(())
    }

    /// An exclusive lock on `<common>/mallee-review/lock` while `f` runs.
    pub fn locked<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let dir = Path::new(&self.common).join("mallee-review");
        std::fs::create_dir_all(&dir).map_err(|e| refuse(e.to_string(), ""))?;
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(dir.join("lock")).map_err(|e| refuse(e.to_string(), ""))?;
        lock.lock().map_err(|e| refuse(e.to_string(), ""))?;
        let out = f();
        let _ = lock.unlock();
        out
    }

    /// The review named (else the current one) read fresh under the lock, changed by `f`, and written back.
    pub fn update<T>(&self, named: Option<&str>, f: impl FnOnce(&mut Review) -> Result<T>) -> Result<T> {
        let slug = self.slug_for(named)?;
        self.locked(|| {
            let mut r = self.read(&slug)?;
            let out = f(&mut r)?;
            self.write(&r.slug, &r)?;
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ls(s: &str) -> Vec<String> {
        lines(s)
    }

    #[test]
    fn an_anchor_follows_its_line_and_refuses_twins() {
        let was = ls("a\nb\nx\nc\nd\n");
        let a = anchor_at(&was, 3);
        assert_eq!((a.text.as_str(), a.before.len(), a.after.len()), ("x", 2, 2));
        assert_eq!(find(&ls("new\na\nb\nx\nc\nd\n"), &a, 3), 4);
        assert_eq!(find(&ls("a\nb\nc\nd\n"), &a, 3), 0);
        // two x's, only one with its neighbours
        assert_eq!(find(&ls("x\nq\na\nb\nx\nc\nd\n"), &a, 3), 5);
        assert!(!intact(&ls("z\nb\nx\nc\nd\n"), 3, &a));
    }

    #[test]
    fn words_say_the_kind_and_level() {
        assert_eq!(prefixed("Issue: major: bad", KINDS), Some(("issue", "major: bad")));
        assert_eq!(prefixed("major: bad", LEVELS), Some(("major", "bad")));
        assert_eq!(prefixed("plain", KINDS), None);
    }

    #[test]
    fn a_claim_is_one_hunk() {
        assert_eq!(unified("f", "a\nb\nc\n", "a\nB\nc\n"), "--- a/f\n+++ b/f\n@@ -2,1 +2,1 @@\n-b\n+B\n");
    }

    #[test]
    fn now_is_rfc3339() {
        let n = now();
        assert!(n.len() >= 20 && n.ends_with('Z') && n.as_bytes()[10] == b'T', "{n}");
        assert!(n.starts_with("20"), "{n}");
    }
}
