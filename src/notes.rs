//! mallee notes: documents next to the work (specs, decisions, checklists), for the person and every
//! agent. A repository's are kept in its git folder (`<git-common-dir>/mallee-notes/`, shared by its
//! worktrees, nothing new in git status); yours everywhere in `~/.local/share/mallee/notes/`.
//!
//! SQLite (`notes.db`) holds each note, every version of it, comments on it and a search index; each
//! note is also a plain .md file beside it (frontmatter, then the body) that agents and editors read
//! and edit. A write puts the file in place while holding the database's write lock, before commit.
//! A file changed outside mallee is taken in as a new version by "file" on open and before a version check.
//! A write made from an older version than the note's is refused, so nothing is overwritten unseen.
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params};
use rustix::fs::{self, AtFlags, Dir, FileType, Mode, OFlags};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

pub use crate::notes_view::{Block, Kind, Stamp, Talk, blocks, cells, changes, hits, stamp, talks, texts};

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Note {
    pub slug: String,
    pub id: String,
    pub title: String,
    pub summary: String,
    pub body: String,
    /// what it is about: worktrees, threads, files ("thread:abc123", "file:src/a.rs", "worktree:x")
    pub links: Vec<String>,
    pub version: i64,
    /// who wrote this version: you, an agent's name, or "file" for an edit made outside mallee
    pub by: String,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Comment {
    pub id: i64,
    pub slug: String,
    pub quote: String,
    /// Zero-based match of the quote in the editor's text.
    pub occurrence: u32,
    pub text: String,
    pub by: String,
    pub at: i64,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS notes(slug TEXT PRIMARY KEY, id TEXT NOT NULL, title TEXT NOT NULL, summary TEXT NOT NULL,
  body TEXT NOT NULL, links TEXT NOT NULL, version INTEGER NOT NULL, by TEXT NOT NULL, at INTEGER NOT NULL,
  file_hash TEXT NOT NULL, deleted INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS history(slug TEXT NOT NULL, version INTEGER NOT NULL, title TEXT NOT NULL, summary TEXT NOT NULL,
  body TEXT NOT NULL, links TEXT NOT NULL, by TEXT NOT NULL, at INTEGER NOT NULL, file_hash TEXT NOT NULL, PRIMARY KEY(slug, version));
CREATE TABLE IF NOT EXISTS comments(id INTEGER PRIMARY KEY, slug TEXT NOT NULL, quote TEXT NOT NULL, text TEXT NOT NULL,
  by TEXT NOT NULL, at INTEGER NOT NULL, resolved INTEGER NOT NULL DEFAULT 0, occurrence INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS seen(slug TEXT PRIMARY KEY, version INTEGER NOT NULL);
CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(slug UNINDEXED, title, summary, body);
";

pub struct Notes {
    dir: PathBuf,
    db: Connection,
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub(crate) fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// A slug names a note and its file: words, numbers, - and _, folders by /.
pub fn checked(slug: &str) -> Result<&str, String> {
    let ok = !slug.is_empty() && !slug.starts_with('/') && !slug.ends_with('/')
        && slug.split('/').all(|p| !p.is_empty() && !p.starts_with('.') && p.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_')));
    if ok { Ok(slug) } else { Err(format!("{slug:?} is no note name: words, numbers, - and _, folders by /")) }
}

/// The body without a repeated leading `# <title>` heading.
pub fn body_without_title<'a>(body: &'a str, title: &str) -> &'a str {
    if title.is_empty() {
        return body;
    }
    let Some(rest) = body.strip_prefix("# ").and_then(|s| s.strip_prefix(title)) else {
        return body;
    };
    match rest.strip_prefix('\r').unwrap_or(rest) {
        "" => "",
        s if s.starts_with('\n') => s.trim_start_matches(['\r', '\n']),
        _ => body,
    }
}

/// Whether a note's Markdown says these words as they are shown: without its marks, any spaces and line breaks alike.
fn says(body: &str, quote: &str) -> bool {
    let shown = |text: &str| {
        let mut out = String::new();
        for line in text.lines() {
            crate::transcript::inline(line.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '>' | '#')), |part, _, _| out.push_str(part));
            out.push(' ');
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let body = shown(body);
    [quote.split_whitespace().collect::<Vec<_>>().join(" "), shown(quote)].iter().any(|q| !q.is_empty() && body.contains(q))
}

/// One changed passage between two versions of a note, under its section heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassageChange {
    pub heading: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

fn passages(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut heading = String::new();
    let mut buf = Vec::<&str>::new();
    let mut fence = String::new();
    let flush = |buf: &mut Vec<&str>, heading: &str, out: &mut Vec<(String, String)>| {
        if !buf.is_empty() {
            let text = buf.join("\n").trim().to_string();
            if !text.is_empty() {
                out.push((heading.to_owned(), text));
            }
            buf.clear();
        }
    };
    for line in body.lines() {
        let trimmed = line.trim_start();
        let text = trimmed.trim_start_matches('#');
        if crate::transcript::fence_info(line, &mut fence).is_some() || !fence.is_empty() {
            buf.push(line);
        } else if trimmed.is_empty() {
            flush(&mut buf, &heading, &mut out);
        } else if (1..=6).contains(&(trimmed.len() - text.len())) && text.starts_with(' ') {
            flush(&mut buf, &heading, &mut out);
            heading = text.trim().to_owned();
        } else {
            buf.push(line);
        }
    }
    flush(&mut buf, &heading, &mut out);
    out
}

/// The passages that changed between `old` and `new`, grouped by section heading.
pub fn diff_passages(old: &str, new: &str) -> Vec<PassageChange> {
    let a = passages(old);
    let b = passages(new);
    let (n, m) = (a.len(), b.len());
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut matches = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            matches.push((i, j));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    matches.push((n, m));
    let mut changes = Vec::new();
    let (mut ai, mut bi) = (0, 0);
    for (ma, mb) in matches {
        let removed = &a[ai..ma];
        let added = &b[bi..mb];
        let mut aj = 0;
        for (rh, rt) in removed {
            if let Some(rel) = added[aj..].iter().position(|(ah, _)| ah == rh) {
                for (ah, at) in &added[aj..aj + rel] {
                    changes.push(PassageChange { heading: ah.clone(), old: None, new: Some(at.clone()) });
                }
                changes.push(PassageChange { heading: rh.clone(), old: Some(rt.clone()), new: Some(added[aj + rel].1.clone()) });
                aj += rel + 1;
            } else {
                changes.push(PassageChange { heading: rh.clone(), old: Some(rt.clone()), new: None });
            }
        }
        for (ah, at) in &added[aj..] {
            changes.push(PassageChange { heading: ah.clone(), old: None, new: Some(at.clone()) });
        }
        ai = ma + 1;
        bi = mb + 1;
    }
    changes
}

/// The note as its file says it.
fn render(n: &Note) -> String {
    let one = |s: &str| s.replace('\n', " ");
    format!("---\nid: {}\ntitle: {}\nsummary: {}\nlinks: {}\nversion: {}\nupdated_by: {}\nupdated_at: {}\n---\n\n{}\n",
        n.id, one(&n.title), one(&n.summary), n.links.join(", "), n.version, n.by, n.at, n.body.trim_end())
}

/// Mallee's own frontmatter block, or one holding only title, summary and links (LF or CRLF).
fn frontmatter(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))?;
    let mut at = 0;
    for raw in rest.split_inclusive('\n') {
        if raw.trim_end_matches(['\r', '\n']) == "---" {
            let head = &rest[..at];
            return is_frontmatter(head).then_some((head, &rest[at + raw.len()..]));
        }
        at += raw.len();
    }
    None
}

fn is_frontmatter(head: &str) -> bool {
    let (mut any, mut own) = (false, [false; 4]);
    for line in head.lines() {
        let Some((k, _)) = line.split_once(':') else { return false };
        any = true;
        match k.trim() {
            "title" | "summary" | "links" => {}
            "id" => own[0] = true,
            "version" => own[1] = true,
            "updated_by" => own[2] = true,
            "updated_at" => own[3] = true,
            _ => return false,
        }
    }
    any && (own == [false; 4] || own == [true; 4])
}

/// What a file says: its title, summary and links (frontmatter, any of them may be missing), and its body.
fn parse(text: &str) -> (String, String, Vec<String>, String) {
    let (mut title, mut summary, mut links) = (String::new(), String::new(), Vec::new());
    let body = match frontmatter(text) {
        Some((head, body)) => {
            for line in head.lines() {
                let Some((k, v)) = line.split_once(':') else { continue };
                let v = v.trim().to_string();
                match k.trim() {
                    "title" => title = v,
                    "summary" => summary = v,
                    "links" => links = v.split(',').map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect(),
                    _ => {}
                }
            }
            body
        }
        None => text,
    };
    let body = body.trim_start_matches(['\r', '\n']).trim_end().replace("\r\n", "\n");
    if title.is_empty() {
        title = body.lines().find_map(|l| l.strip_prefix("# ")).unwrap_or("").trim().to_string();
    }
    (title, summary, links, body)
}

/// The repository's notes folder (in its git folder), else None outside git.
pub fn repo_dir() -> Option<PathBuf> {
    repo_dir_in(Path::new("."))
}

/// The notes folder of the repository `dir` is in.
pub fn repo_dir_in(dir: &Path) -> Option<PathBuf> {
    mallee_branches::common_dir(dir).map(|d| d.join("mallee-notes"))
}

/// Your notes everywhere.
pub fn global_dir() -> PathBuf {
    crate::data_dir().join("notes")
}

pub(crate) fn database(dir: &Path, name: &str) -> Result<Connection, String> {
    let db = connect_database(dir, name)?;
    db.pragma_update(None, "journal_mode", "WAL").map_err(|e| e.to_string())?;
    Ok(db)
}

pub(crate) fn connect_database(dir: &Path, name: &str) -> Result<Connection, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // SQLite checks every component. Resolve aliases above the store (e.g. /tmp on macOS) only.
    let root = std::path::absolute(dir).map_err(|e| e.to_string())?;
    let path = match (root.parent(), root.file_name()) {
        (Some(parent), Some(folder)) => parent.canonicalize().map_err(|e| e.to_string())?.join(folder),
        _ => root,
    }.join(name);
    let db = Connection::open_with_flags(&path, OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    // several mallees and agents at once: readers never wait on a writer, a writer waits its turn
    db.busy_timeout(std::time::Duration::from_secs(10)).map_err(|e| e.to_string())?;
    Ok(db)
}

// Open one component at a time: a link swapped in after the scan must not redirect a read or rename.
fn folder(dir: &Path, relative: &Path, create: bool) -> io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut fd = fs::open(dir, flags, Mode::empty())?;
    for part in relative {
        if create && let Err(e) = fs::mkdirat(&fd, part, Mode::from_raw_mode(0o777)) && e != rustix::io::Errno::EXIST {
            return Err(e.into());
        }
        fd = fs::openat(&fd, part, flags, Mode::empty())?;
    }
    Ok(fd)
}

/// Each `suffix` file under `dir` with a valid slug: its slug and text, None when it can't be read.
pub(crate) fn files(dir: &Path, suffix: &str) -> Result<Vec<(String, Option<String>)>, String> {
    let mut found = Vec::new();
    let mut dirs = vec![PathBuf::new()];
    while let Some(relative) = dirs.pop() {
        let error = |e: io::Error| format!("{}: {e}", dir.join(&relative).display());
        let fd = folder(dir, &relative, false).map_err(error)?;
        for entry in Dir::read_from(&fd).map_err(|e| error(e.into()))? {
            let entry = entry.map_err(|e| error(e.into()))?;
            let Ok(name) = entry.file_name().to_str() else { continue };
            if name.starts_with('.') { continue; }
            let path = relative.join(name);
            let fail = |e: io::Error| format!("{}: {e}", dir.join(&path).display());
            let stat = fs::statat(&fd, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|e| fail(e.into()))?;
            match FileType::from_raw_mode(stat.st_mode) {
                FileType::Directory if checked(name).is_ok() => dirs.push(path),
                FileType::RegularFile if name.ends_with(suffix) => {
                    let Some(slug) = path.to_str().and_then(|s| s.strip_suffix(suffix)) else { continue };
                    if checked(slug).is_err() { continue; }
                    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
                    let file = File::from(fs::openat(&fd, name, flags, Mode::empty()).map_err(|e| fail(e.into()))?);
                    if !file.metadata().map_err(fail)?.is_file() {
                        eprintln!("warning: skipping {}: changed during scan", dir.join(&path).display());
                        found.push((slug.to_owned(), None));
                        continue;
                    }
                    let text = match io::read_to_string(file) {
                        Ok(text) => text,
                        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                            eprintln!("warning: skipping {}", fail(e));
                            found.push((slug.to_owned(), None));
                            continue;
                        }
                        Err(e) => return Err(fail(e)),
                    };
                    found.push((slug.to_owned(), Some(text)));
                }
                _ => {}
            }
        }
    }
    Ok(found)
}

/// Compare only with the current version. Restoring older bytes in an editor is itself an edit.
pub(crate) fn take_in(db: &mut Connection, dir: &Path, table: &'static str, suffix: &str,
    save: impl Fn(&Transaction<'_>, &str, String) -> Result<(), String>) -> Result<(), String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    let mut live = {
        let mut q = tx.prepare(&format!("SELECT slug, file_hash FROM {table} WHERE deleted = 0")).map_err(|e| e.to_string())?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<HashMap<_, _>>>().map_err(|e| e.to_string())?
    };
    // A skipped file is still present. Keep its last good version.
    let changed: Vec<_> = files(dir, suffix)?.into_iter().filter_map(|(slug, text)| {
        let previous = live.remove(&slug);
        text.filter(|text| previous.is_none_or(|h| h != hash(text.as_bytes()))).map(|text| (slug, text))
    }).collect();
    for slug in live.keys() {
        tx.execute(&format!("UPDATE {table} SET deleted = 1 WHERE slug = ?1"), [slug]).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM search WHERE slug = ?1", [slug]).map_err(|e| e.to_string())?;
    }
    for (slug, text) in changed { save(&tx, &slug, text)?; }
    tx.commit().map_err(|e| e.to_string())
}

/// The notes in `dir` as their files say them, by slug, for a reader that must change nothing:
/// no database is opened or made. Only the slug, title, summary, links and body are filled.
pub fn read_files(dir: &Path) -> Result<Vec<Note>, String> {
    if !dir.try_exists().map_err(|e| format!("{}: {e}", dir.display()))? {
        return Ok(vec![]);
    }
    let mut notes: Vec<Note> = files(dir, ".md")?.into_iter().filter_map(|(slug, text)| {
        let (title, summary, links, body) = parse(&text?);
        Some(Note { slug, title, summary, body, links, ..Default::default() })
    }).collect();
    // The most recently changed first, as `mallee notes list` shows them.
    let changed = |slug: &str| std::fs::metadata(dir.join(format!("{slug}.md"))).and_then(|m| m.modified()).ok();
    notes.sort_by_cached_key(|n| std::cmp::Reverse(changed(&n.slug)));
    Ok(notes)
}

impl Notes {
    /// The notes in `dir`, files changed outside mallee taken in first.
    pub fn open(dir: &Path) -> Result<Self, String> {
        let mut db = database(dir, "notes.db")?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        tx.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        if !tx.column_exists(None, "comments", "occurrence").map_err(|e| e.to_string())? {
            tx.execute_batch("ALTER TABLE comments ADD COLUMN occurrence INTEGER NOT NULL DEFAULT 0").map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        let mut notes = Notes { dir: dir.to_path_buf(), db };
        notes.take_in()?;
        Ok(notes)
    }

    fn file(&self, slug: &str) -> PathBuf {
        self.dir.join(format!("{slug}.md"))
    }

    fn take_in(&mut self) -> Result<(), String> {
        take_in(&mut self.db, &self.dir, "notes", ".md", |tx, slug, text| {
            let (title, summary, links, body) = parse(&text);
            save(tx, &self.dir, slug, title, summary, body, links, "file", None)?;
            Ok(())
        })
    }

    /// A note written (made, or its next version): from `base` when given, refused if the note has
    /// moved on since. What is not given (title, summary, links) is kept from the version before.
    #[allow(clippy::too_many_arguments)]
    pub fn write(&mut self, slug: &str, title: Option<String>, summary: Option<String>, body: String, links: Option<Vec<String>>, by: &str, base: Option<i64>) -> Result<Note, String> {
        checked(slug)?;
        // an edit made in the file since these notes were opened is a version of its own, never written over
        self.take_in()?;
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let was = get(&tx, slug)?;
        let keep = |new: Option<String>, old: fn(&Note) -> &String| new.or_else(|| was.as_ref().map(|n| old(n).clone())).unwrap_or_default();
        let title = keep(title, |n| &n.title);
        let summary = keep(summary, |n| &n.summary);
        let links = links.or_else(|| was.as_ref().map(|n| n.links.clone())).unwrap_or_default();
        let note = save(&tx, &self.dir, slug, title, summary, body, links, by, base)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(note)
    }

    pub fn read(&self, slug: &str) -> Result<Option<Note>, String> {
        get(&self.db, slug)
    }

    /// The notes, the last written first.
    pub fn list(&self) -> Result<Vec<Note>, String> {
        let mut q = self.db.prepare("SELECT slug FROM notes WHERE deleted = 0 ORDER BY at DESC, slug").map_err(|e| e.to_string())?;
        let slugs: Vec<String> = q.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?.flatten().collect();
        slugs.iter().filter_map(|s| get(&self.db, s).transpose()).collect()
    }

    /// The notes that say every word (any case, a word's start), the best first.
    pub fn search(&self, words: &[String]) -> Result<Vec<Note>, String> {
        let q: Vec<String> = words.iter().map(|w| format!("\"{}\"*", w.replace('"', "\"\""))).collect();
        if q.is_empty() { return Ok(vec![]); }
        let mut st = self.db.prepare("SELECT slug FROM search WHERE search MATCH ?1 ORDER BY rank LIMIT 50").map_err(|e| e.to_string())?;
        let slugs: Vec<String> = st.query_map([q.join(" ")], |r| r.get(0)).map_err(|e| e.to_string())?.flatten().collect();
        slugs.iter().filter_map(|s| get(&self.db, s).transpose()).collect()
    }

    /// Each version of a note: its number, who wrote it and when, its title. The last first.
    pub fn history(&self, slug: &str) -> Result<Vec<(i64, String, i64, String)>, String> {
        let mut q = self.db.prepare("SELECT version, by, at, title FROM history WHERE slug = ?1 ORDER BY version DESC").map_err(|e| e.to_string())?;
        let rows = q.query_map([slug], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    /// One version as it was: its title, summary, body, writer and time.
    pub fn version(&self, slug: &str, version: i64) -> Result<Option<(String, String, String, String, i64)>, String> {
        self.db.query_row("SELECT title, summary, body, by, at FROM history WHERE slug = ?1 AND version = ?2", params![slug, version],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).optional().map_err(|e| e.to_string())
    }

    /// An older version written again as the newest (a note taken out comes back so too); from `base`
    /// when given, as `write` does.
    pub fn revert(&mut self, slug: &str, version: i64, by: &str, base: Option<i64>) -> Result<Note, String> {
        let old = self.db.query_row("SELECT title, summary, body, links FROM history WHERE slug = ?1 AND version = ?2", params![slug, version],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))).optional().map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{slug} has no version {version}: mallee notes history {slug}"))?;
        self.write(slug, Some(old.0), Some(old.1), old.2, Some(split_links(&old.3)), by, base)
    }

    /// A comment on words of a note: as its text has them or as they are shown, or those of an open comment it answers.
    pub fn comment(&mut self, slug: &str, quote: &str, text: &str, by: &str) -> Result<i64, String> {
        self.comment_at(slug, quote, 0, text, by)
    }

    pub fn comment_at(&mut self, slug: &str, quote: &str, occurrence: u32, text: &str, by: &str) -> Result<i64, String> {
        let n = self.read(slug)?.ok_or_else(|| format!("no note {slug}"))?;
        let answers = || Ok::<_, String>(self.comments(Some(slug))?.iter().any(|c| c.quote == quote && c.occurrence == occurrence));
        if !n.body.contains(quote) && !says(&n.body, quote) && !answers()? {
            return Err(format!("{slug} does not say {quote:?}"));
        }
        self.db.execute("INSERT INTO comments(slug, quote, occurrence, text, by, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![slug, quote, occurrence, text, by, now()]).map_err(|e| e.to_string())?;
        Ok(self.db.last_insert_rowid())
    }

    /// You have read this version (opened it in mallee, or read it yourself).
    pub fn seen(&mut self, slug: &str, version: i64) -> Result<(), String> {
        self.db.execute("INSERT INTO seen(slug, version) VALUES (?1, ?2) ON CONFLICT(slug) DO UPDATE SET version = max(version, ?2)", params![slug, version]).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The notes someone else wrote since you last read them, the last written first.
    pub fn unseen(&self) -> Result<Vec<Note>, String> {
        Ok(self.list()?.into_iter().filter(|n| n.by != "you").filter(|n| {
            let seen: i64 = self.db.query_row("SELECT version FROM seen WHERE slug = ?1", [&n.slug], |r| r.get(0)).optional().ok().flatten().unwrap_or(0);
            n.version > seen
        }).collect())
    }

    pub fn resolve(&mut self, id: i64) -> Result<(), String> {
        let n = self.db.execute("UPDATE comments SET resolved = 1 WHERE id = ?1 AND resolved = 0", [id]).map_err(|e| e.to_string())?;
        if n == 0 { Err(format!("no open comment {id}")) } else { Ok(()) }
    }

    /// The comments not resolved, on one note or on all.
    pub fn comments(&self, slug: Option<&str>) -> Result<Vec<Comment>, String> {
        let mut q = self.db.prepare("SELECT id, slug, quote, occurrence, text, by, at FROM comments WHERE resolved = 0 AND (?1 IS NULL OR slug = ?1) ORDER BY id").map_err(|e| e.to_string())?;
        let rows = q.query_map([slug], |r| Ok(Comment { id: r.get(0)?, slug: r.get(1)?, quote: r.get(2)?, occurrence: r.get(3)?, text: r.get(4)?, by: r.get(5)?, at: r.get(6)? })).map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }
}

/// A note as it goes between machines: what it says now, and what each of its versions said (by their text).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Carried {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub body: String,
    pub links: Vec<String>,
    pub by: String,
    pub at: i64,
    /// each version's text, hashed: whether the other side's is one of them
    pub had: Vec<String>,
    /// deleted there: only its name and what it had are said. Given only to a mallee that asks (`export --deleted`): one
    /// from before would take it for a note.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
}

fn said(title: &str, summary: &str, body: &str, links: &str) -> String {
    hash(format!("{title}\0{summary}\0{body}\0{links}").as_bytes())
}

impl Notes {
    /// Every note to send to another machine.
    pub fn export(&self) -> Result<Vec<Carried>, String> {
        self.list()?.into_iter().map(|n| {
            let had = self.had(&n.slug)?;
            Ok(Carried { slug: n.slug, title: n.title, summary: n.summary, body: n.body, links: n.links, by: n.by, at: n.at, had, deleted: false })
        }).collect()
    }

    /// The notes deleted here, by name and what each had said.
    pub fn deleted(&self) -> Result<Vec<Carried>, String> {
        let mut q = self.db.prepare("SELECT slug FROM notes WHERE deleted = 1 ORDER BY slug").map_err(|e| e.to_string())?;
        let slugs = q.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?.collect::<rusqlite::Result<Vec<String>>>().map_err(|e| e.to_string())?;
        slugs.into_iter().map(|slug| Ok(Carried { had: self.had(&slug)?, slug, deleted: true, ..Default::default() })).collect()
    }

    fn had(&self, slug: &str) -> Result<Vec<String>, String> {
        let mut q = self.db.prepare("SELECT title, summary, body, links FROM history WHERE slug = ?1").map_err(|e| e.to_string())?;
        let had = q.query_map([slug], |r| Ok(said(&r.get::<_, String>(0)?, &r.get::<_, String>(1)?, &r.get::<_, String>(2)?, &r.get::<_, String>(3)?)))
            .map_err(|e| e.to_string())?.flatten().collect();
        Ok(had)
    }

    /// Another machine's notes taken in: one it has moved on from here is fast-forwarded; one moved on here
    /// is sent back; one changed on both keeps the newer, the other beside it as `<name>-conflict-<machine>`.
    /// One deleted on one side stays deleted there, unless the other says something it never said there. Nothing is
    /// deleted by this: a side that still has the note keeps it.
    /// What it says: the notes to write over there, and a line of what happened to each.
    pub fn merge(&mut self, theirs: Vec<Carried>, machine: &str) -> Result<(Vec<Carried>, Vec<String>), String> {
        let (gone_there, theirs): (Vec<_>, Vec<_>) = theirs.into_iter().partition(|t| t.deleted);
        let (ours, gone_here) = (self.export()?, self.deleted()?);
        let (mut send, mut said_) = (Vec::new(), Vec::new());
        let now_of = |c: &Carried| said(&c.title, &c.summary, &c.body, &c.links.join("\n"));
        for t in &theirs {
            let take = |me: &mut Self, slug: &str, c: &Carried| me.write(slug, Some(c.title.clone()), Some(c.summary.clone()), c.body.clone(), Some(c.links.clone()), &format!("{}@{machine}", c.by.split('@').next().unwrap_or("")), None);
            match ours.iter().find(|o| o.slug == t.slug) {
                None => match gone_here.iter().find(|g| g.slug == t.slug) {
                    Some(g) if g.had.contains(&now_of(t)) => said_.push(format!("{} stays deleted here; {machine} still has it", t.slug)),
                    Some(_) => { take(self, &t.slug, t)?; said_.push(format!("{} came back from {machine}: it was changed there", t.slug)); }
                    None => { take(self, &t.slug, t)?; said_.push(format!("{} came from {machine}", t.slug)); }
                },
                Some(o) if now_of(o) == now_of(t) => {}
                Some(o) if t.had.contains(&now_of(o)) => { take(self, &t.slug, t)?; said_.push(format!("{} brought up to {machine}'s", t.slug)); }
                Some(o) if o.had.contains(&now_of(t)) => { send.push(o.clone()); said_.push(format!("{} sent to {machine}", t.slug)); }
                Some(o) => {
                    // both changed it since they last agreed: the newer stays, the other is kept beside it to merge by hand
                    let other = format!("{}-conflict-{}", t.slug, machine.replace(|c: char| !c.is_alphanumeric(), "-"));
                    if t.at > o.at {
                        take(self, &t.slug, t)?;
                        self.write(&other, Some(format!("{} (as it was here)", o.title)), Some(o.summary.clone()), o.body.clone(), Some(o.links.clone()), "conflict", None)?;
                    } else {
                        self.write(&other, Some(format!("{} (as {machine} had it)", t.title)), Some(t.summary.clone()), t.body.clone(), Some(t.links.clone()), "conflict", None)?;
                    }
                    let mine = self.export()?.into_iter().find(|c| c.slug == t.slug).ok_or("lost a note")?;
                    send.push(mine);
                    said_.push(format!("{} changed on both: the newer kept, the other in {other} to merge by hand", t.slug));
                }
            }
        }
        let only_here: Vec<Carried> = self.export()?.into_iter().filter(|o| !theirs.iter().any(|t| t.slug == o.slug)).collect();
        for o in only_here {
            if gone_there.iter().any(|g| g.slug == o.slug && g.had.contains(&now_of(&o))) {
                said_.push(format!("{} stays deleted on {machine}; it is still here", o.slug));
            } else {
                said_.push(format!("{} sent to {machine}", o.slug));
                send.push(o);
            }
        }
        Ok((send, said_))
    }
}

fn split_links(s: &str) -> Vec<String> {
    s.lines().filter(|l| !l.is_empty()).map(str::to_string).collect()
}

fn get(db: &Connection, slug: &str) -> Result<Option<Note>, String> {
    db.query_row("SELECT slug, id, title, summary, body, links, version, by, at FROM notes WHERE slug = ?1 AND deleted = 0", [slug], |r| {
        Ok(Note { slug: r.get(0)?, id: r.get(1)?, title: r.get(2)?, summary: r.get(3)?, body: r.get(4)?, links: split_links(&r.get::<_, String>(5)?), version: r.get(6)?, by: r.get(7)?, at: r.get(8)? })
    }).optional().map_err(|e| e.to_string())
}

/// The hash of a file as it is on disk, read as take_in reads one (no link followed, nothing waited on); None
/// when it is not there or is no plain file (which take_in passes over, and place replaces).
pub(crate) fn placed_hash(dir: &Path, name: &str) -> Option<String> {
    let (parent, leaf) = name.rsplit_once('/').unwrap_or(("", name));
    let fd = folder(dir, Path::new(parent), false).ok()?;
    let file = File::from(fs::openat(&fd, leaf, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK, Mode::empty()).ok()?);
    if !file.metadata().ok()?.is_file() { return None; }
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut &file, &mut bytes).ok()?;
    Some(hash(&bytes))
}

/// Publish under the writer lock. A failed rename aborts the transaction, including history and search.
pub(crate) fn place(dir: &Path, name: &str, text: &str) -> Result<(), String> {
    let (parent, leaf) = name.rsplit_once('/').unwrap_or(("", name));
    let fail = |e: io::Error| format!("{}: {e}", dir.join(name).display());
    let fd = folder(dir, Path::new(parent), true).map_err(fail)?;
    let tmp = format!(".{:016x}.tmp", getrandom::u64().map_err(|e| e.to_string())?);
    let flags = OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC;
    let file = fs::openat(&fd, &tmp, flags, Mode::from_raw_mode(0o666)).map_err(|e| fail(e.into()))?;
    let result = File::from(file).write_all(text.as_bytes())
        .and_then(|()| fs::renameat(&fd, &tmp, &fd, leaf).map_err(Into::into));
    if result.is_err() { let _ = fs::unlinkat(&fd, &tmp, AtFlags::empty()); }
    result.map_err(fail)
}

/// The next version of a note, in the database (not yet committed) and in its file.
#[allow(clippy::too_many_arguments)]
fn save(tx: &Transaction<'_>, dir: &Path, slug: &str, title: String, summary: String, body: String, links: Vec<String>, by: &str, base: Option<i64>) -> Result<Note, String> {
    let was: Option<(String, i64, i64)> = tx.query_row("SELECT id, version, deleted FROM notes WHERE slug = ?1", [slug], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(|e| e.to_string())?;
    if let (Some(base), Some((_, v, _))) = (base, &was) && base != *v {
        return Err(format!("{slug} is at version {v} now, not {base}: read it again (mallee notes read {slug}), then write"));
    }
    let id = was.as_ref().map(|w| w.0.clone()).unwrap_or_else(|| format!("n_{}", &hash(format!("{slug}{}{}", now(), std::process::id()).as_bytes())[..8]));
    let version = was.as_ref().map_or(1, |w| w.1 + 1);
    let note = Note { slug: slug.into(), id, title, summary, body, links, version, by: by.into(), at: now() };
    let text = render(&note);
    let h = hash(text.as_bytes());
    let links = note.links.join("\n");
    (|| {
        tx.execute("INSERT INTO notes(slug, id, title, summary, body, links, version, by, at, file_hash, deleted) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0)
            ON CONFLICT(slug) DO UPDATE SET id = ?2, title = ?3, summary = ?4, body = ?5, links = ?6, version = ?7, by = ?8, at = ?9, file_hash = ?10, deleted = 0",
            params![slug, note.id, note.title, note.summary, note.body, links, version, note.by, note.at, h])?;
        tx.execute("INSERT INTO history(slug, version, title, summary, body, links, by, at, file_hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![slug, version, note.title, note.summary, note.body, links, note.by, note.at, h])?;
        tx.execute("DELETE FROM search WHERE slug = ?1", [slug])?;
        tx.execute("INSERT INTO search(slug, title, summary, body) VALUES (?1, ?2, ?3, ?4)", params![slug, note.title, note.summary, note.body])?;
        Ok::<_, rusqlite::Error>(())
    })().map_err(|e| e.to_string())?;
    place(dir, &format!("{slug}.md"), &text)?;
    Ok(note)
}

/// A note's file as the panel shows it: its title, version and writer (from its frontmatter), and its body.
pub fn shown(file: &Path) -> Option<(String, String, String)> {
    let text = std::fs::read_to_string(file).ok()?;
    let (title, _, _, body) = parse(&text);
    let head = frontmatter(&text).map_or("", |(h, _)| h);
    let field = |k: &str| head.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim().to_string()).unwrap_or_default();
    // the title is the panel's: a heading at the top saying it again is left out
    let body = body_without_title(&body, &title).to_string();
    Some((title, format!("v{} by {}", field("version:"), field("updated_by:")), body))
}

pub fn ago(at: i64) -> String {
    let s = (now() - at).max(0);
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", s / 60),
        3600..86400 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86400),
    }
}

/// What codex puts into the shells it runs (its exec_env.rs, unified_exec and npm launcher). Not every CODEX_
/// variable: CODEX_HOME, CODEX_API_KEY and the like are a person's to export.
const CODEX_GIVES: [&str; 14] = [
    "CODEX_THREAD_ID", "CODEX_SESSION_ID", "CODEX_TOOL_CALL_ID", "CODEX_CI", "CODEX_VERSION", "CODEX_PERMISSION_PROFILE",
    "CODEX_SANDBOX", "CODEX_SANDBOX_NETWORK_DISABLED", "CODEX_NETWORK_PROXY_ACTIVE", "CODEX_MANAGED_BY_NPM",
    "CODEX_MANAGED_BY_BUN", "CODEX_MANAGED_BY_PNPM", "CODEX_MANAGED_BY_VITE_PLUS", "CODEX_MANAGED_PACKAGE_ROOT",
];

/// What codex's docs (environment variables) have a person set in their own shell.
const CODEX_PERSONS: [&str; 7] = [
    "CODEX_HOME", "CODEX_SQLITE_HOME", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN", "CODEX_CA_CERTIFICATE", "CODEX_INSTALL_DIR",
    "CODEX_NON_INTERACTIVE",
];

/// For the recovery kit and for posting, which fail closed: the mark in this environment, any CODEX_ variable that
/// is not a person's own among them, so that a new name of codex's opens nothing.
pub(crate) fn guard_mark() -> Option<String> {
    let named = std::env::var("MALLEE_AGENT").is_ok_and(|a| !a.is_empty()).then(|| "MALLEE_AGENT".to_owned());
    named.or_else(|| agent_mark(|k| std::env::var_os(k).is_some()).map(|m| m.0.to_owned())).or_else(|| {
        std::env::vars_os()
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .find(|k| k.starts_with("CODEX_") && !CODEX_PERSONS.contains(&k.as_str()))
    })
}

/// The variable that says an agent's shell this is, and whose.
pub(crate) fn agent_mark(set: impl Fn(&str) -> bool) -> Option<(&'static str, &'static str)> {
    let codex = CODEX_GIVES.iter().map(|var| (*var, "codex"));
    std::iter::once(("CLAUDECODE", "claude")).chain(codex).chain([("OPENCODE", "opencode")]).find(|(var, _)| set(var))
}

/// Who is writing: the agent whose shell this is (each says so in its environment), else you.
pub(crate) fn writer() -> String {
    if let Some(a) = std::env::var("MALLEE_AGENT").ok().filter(|a| !a.is_empty()) { return a; }
    agent_mark(|k| std::env::var_os(k).is_some()).map_or("you", |(_, agent)| agent).into()
}

/// What an agent is told at its start: the repository's notes and yours, one line each (not their text).
pub fn index_here() -> String {
    let mut out = String::new();
    for (name, dir) in repo_dir().map(|d| ("in this repository", d)).into_iter().chain([("of yours, everywhere", global_dir())]) {
        if !dir.join("notes.db").exists() { continue; }
        let Ok(notes) = Notes::open(&dir) else { continue };
        let (Ok(all), Ok(open)) = (notes.list(), notes.comments(None)) else { continue };
        if all.is_empty() { continue; }
        out.push_str(&format!("Notes {name} (`mallee notes read <name>`{}):\n", if name.starts_with("of") { " --mine" } else { "" }));
        for n in all.iter().take(30) {
            let c = open.iter().filter(|c| c.slug == n.slug).count();
            let said = if n.summary.is_empty() { String::new() } else { format!(": {}", n.summary) };
            let comments = if c > 0 { format!(", {c} open comment{}", if c == 1 { "" } else { "s" }) } else { String::new() };
            out.push_str(&format!("- {} — {}{said} ({} by {}{comments})\n", n.slug, n.title, ago(n.at), n.by));
        }
    }
    if !out.is_empty() {
        out.push_str("Read a note before working on what it is about; keep it current when the work changes it (`mallee notes write <name> --base <version>`).\n");
    }
    out
}

const HELP: &str = "mallee notes [list] [--mine] [--json]          the notes here (the repository's; --mine, yours everywhere)
mallee notes read <name> [--json]               a note, its version and its open comments
mallee notes write <name> [--title t] [--summary s] [--link kind:what]… [--base <version>] [--by <who>] [--file f]
                                               writes it from the file or stdin; --base refuses if it moved on since
mallee notes patch <name> --old <text> --new <text> [--by <who>]   one passage changed (it must be there once)
mallee notes search <words…> [--json]           the notes that say them
mallee notes history <name>  ·  mallee notes revert <name> <version>
mallee notes comment <name> [--quote <its words>] <text…>  ·  mallee notes resolve <id>
mallee notes from-thread <thread> [name]        a note drafted from a conversation (its decisions, what is open)
mallee notes sync <machine> [--in <repo there>]  the notes here and on a machine mallee reaches made the same
mallee notes open [name] [--no-browser]         the notes in your browser: read, edit, comment, history, live as agents write
mallee notes path <name>                        its .md file, to edit as it is (taken in as a new version when next opened)

A repository's notes are kept in its git folder, shared by its worktrees; --mine anywhere means yours.
Names are words, numbers, - and _, folders by / (spec/rollout).";

pub(crate) fn take(args: &mut Vec<String>, flag: &str) -> Option<String> {
    let i = args.iter().position(|a| a == flag)?;
    if i + 1 >= args.len() { return None; }
    let v = args.remove(i + 1);
    args.remove(i);
    Some(v)
}

fn take_all(args: &mut Vec<String>, flag: &str) -> Vec<String> {
    std::iter::from_fn(|| take(args, flag)).collect()
}

/// mallee notes …
pub fn run(args: &[String]) -> Result<(), String> {
    if matches!(args.first().map(String::as_str), Some("--help" | "-h" | "help")) {
        println!("{HELP}");
        return Ok(());
    }
    let mut args = args.to_vec();
    let mine = args.iter().any(|a| a == "--mine");
    let json = args.iter().any(|a| a == "--json");
    args.retain(|a| a != "--mine" && a != "--json");
    let by = take(&mut args, "--by").unwrap_or_else(writer);
    let dir = if mine { global_dir() } else { repo_dir().ok_or("not in a git repository: --mine for your notes everywhere")? };
    let mut notes = Notes::open(&dir)?;
    match args.first().map(String::as_str) {
        None | Some("list") => {
            let all = notes.list()?;
            if json { print(&all); return Ok(()); }
            if all.is_empty() { println!("no notes {} yet: mallee notes write <name> < file.md\n\n{HELP}", if mine { "of yours" } else { "here" }); }
            for n in all { println!("{}  v{}  {}  {} by {}{}", n.slug, n.version, n.title, ago(n.at), n.by, if n.summary.is_empty() { String::new() } else { format!("\n    {}", n.summary) }); }
            Ok(())
        }
        Some("read" | "show") => {
            let slug = args.get(1).ok_or(HELP)?;
            let n = notes.read(slug)?.ok_or_else(|| format!("no note {slug}: mallee notes lists them"))?;
            let open = notes.comments(Some(slug))?;
            if by == "you" { notes.seen(slug, n.version)?; }
            if json { print(&serde_json::json!({"note": n, "comments": open})); return Ok(()); }
            println!("{}  (version {}, {} by {})\n", n.title, n.version, ago(n.at), n.by);
            if !n.summary.is_empty() { println!("{}\n", n.summary); }
            if !n.links.is_empty() { println!("about: {}\n", n.links.join(", ")); }
            println!("{}", n.body);
            for c in open { println!("\n[comment {}] {} on {:?}: {}", c.id, c.by, c.quote, c.text); }
            Ok(())
        }
        Some("write") => {
            let slug = args.get(1).cloned().ok_or(HELP)?;
            let title = take(&mut args, "--title");
            let summary = take(&mut args, "--summary");
            let links = take_all(&mut args, "--link");
            let base = take(&mut args, "--base").map(|b| b.parse::<i64>().map_err(|_| format!("--base {b}: a version number"))).transpose()?;
            let body = match take(&mut args, "--file") {
                Some(f) => std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?,
                None => { let mut s = String::new(); std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(|e| e.to_string())?; s }
            };
            // a whole file given (frontmatter and all) is its body, its title and summary unless named here
            let (t, s, l, body) = parse(&body);
            let n = notes.write(&slug, title.or(Some(t).filter(|t| !t.is_empty())), summary.or(Some(s).filter(|s| !s.is_empty())), body,
                Some(links).filter(|l| !l.is_empty()).or(Some(l).filter(|l| !l.is_empty())), &by, base)?;
            println!("{} version {}", n.slug, n.version);
            Ok(())
        }
        Some("patch") => {
            let slug = args.get(1).cloned().ok_or(HELP)?;
            let (old, new) = (take(&mut args, "--old").ok_or(HELP)?, take(&mut args, "--new").ok_or(HELP)?);
            let n = notes.read(&slug)?.ok_or_else(|| format!("no note {slug}"))?;
            match n.body.matches(&old).count() {
                1 => {}
                0 => return Err(format!("{slug} does not say {old:?}")),
                k => return Err(format!("{slug} says {old:?} {k} times: give more of it")),
            }
            let n = notes.write(&slug, None, None, n.body.replacen(&old, &new, 1), None, &by, Some(n.version))?;
            println!("{} version {}", n.slug, n.version);
            Ok(())
        }
        Some("search") => {
            let found = notes.search(&args[1..])?;
            if json { print(&found); return Ok(()); }
            if found.is_empty() { println!("no note says that"); }
            for n in found { println!("{}  {}  {}", n.slug, n.title, ago(n.at)); }
            Ok(())
        }
        Some("history") => {
            let slug = args.get(1).ok_or(HELP)?;
            for (v, by, at, title) in notes.history(slug)? { println!("v{v}  {}  by {by}  {title}", ago(at)); }
            Ok(())
        }
        Some("revert") => {
            let (slug, v) = (args.get(1).ok_or(HELP)?, args.get(2).and_then(|v| v.trim_start_matches('v').parse().ok()).ok_or(HELP)?);
            let n = notes.revert(slug, v, &by, None)?;
            println!("{} version {} (as version {v} was)", n.slug, n.version);
            Ok(())
        }
        Some("comment") => {
            let slug = args.get(1).cloned().ok_or(HELP)?;
            let quote = take(&mut args, "--quote").unwrap_or_default();
            let text = args[2..].join(" ");
            if text.trim().is_empty() { return Err(HELP.into()); }
            println!("comment {}", notes.comment(&slug, &quote, &text, &by)?);
            Ok(())
        }
        Some("resolve") => {
            let id = args.get(1).and_then(|i| i.parse().ok()).ok_or(HELP)?;
            notes.resolve(id)
        }
        Some("from-thread") => {
            let id = args.get(1).cloned().ok_or(HELP)?;
            let slug = args.get(2).cloned().unwrap_or_else(|| format!("thread-{}", &id[..id.len().min(8)]));
            checked(&slug)?;
            let turns = crate::mcp::turns_of(&id, "", "")?;
            eprintln!("drafting {slug} from the thread…");
            let text = crate::recap::write_text(crate::recap::Kind::Note, crate::recap::transcript("agent", &turns)).ok_or("no draft: claude did not answer")?;
            let (title, _, _, body) = parse(&text);
            let n = notes.write(&slug, Some(title).filter(|t| !t.is_empty()), None, body, Some(vec![format!("thread:{id}")]), &by, None)?;
            println!("{} version {}: mallee notes read {}", n.slug, n.version, n.slug);
            Ok(())
        }
        Some("export") => {
            let mut all = notes.export()?;
            if args.iter().any(|a| a == "--deleted") { all.extend(notes.deleted()?); }
            print(&all);
            Ok(())
        }
        Some("import") => {
            // another machine's notes, sent by its `mallee notes sync`: each written here as the newest
            let mut s = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(|e| e.to_string())?;
            let from = take(&mut args, "--from").unwrap_or_else(|| "another machine".into());
            for c in serde_json::from_str::<Vec<Carried>>(&s).map_err(|e| e.to_string())? {
                notes.write(&c.slug, Some(c.title), Some(c.summary), c.body, Some(c.links), &format!("{}@{from}", c.by.split('@').next().unwrap_or("")), None)?;
            }
            Ok(())
        }
        Some("sync") => {
            let machine = args.get(1).cloned().ok_or(HELP)?;
            let ssh = crate::remote::machine::target(&machine)?.ssh;
            // the same repository there: at the path given, else the mapped or home-relative folder
            let there = match take(&mut args, "--in") {
                Some(p) => Some(p),
                None if !mine => repo_dir()
                    .and_then(|d| d.parent().and_then(Path::parent).map(|p| p.to_string_lossy().into_owned()))
                    .map(|root| crate::remote::machine::folder(&root, &machine))
                    .transpose()?,
                None => None,
            };
            let on = |sub: &[&str]| -> Result<String, String> {
                let mut argv = vec!["mallee", "notes"];
                argv.extend(sub);
                if mine { argv.push("--mine"); }
                let line = mallee_machines::run::shell_join(&argv);
                let body = match (&there, mine) {
                    (Some(p), false) => format!("{}; {}; {line}", crate::remote::machine::PATH, crate::remote::machine::cd(p)?),
                    _ => format!("{}; {line}", crate::remote::machine::PATH),
                };
                Ok(mallee_machines::run::shell_join(&["sh", "-c", &body]))
            };
            let run = |line: String, input: Option<String>| -> Result<String, String> {
                let c = std::process::Command::new("ssh").args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=5", "--", &ssh, &line])
                    .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
                let out = send_and_wait(c, input).map_err(|e| e.to_string())?;
                if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) } else { Err(format!("{machine}: {}", String::from_utf8_lossy(&out.stderr).trim())) }
            };
            let theirs: Vec<Carried> = serde_json::from_str(&run(on(&["export", "--deleted"])?, None)?).map_err(|e| format!("{machine} said no notes: {e}"))?;
            let (send, said_) = notes.merge(theirs, &machine)?;
            if !send.is_empty() {
                let here = crate::places::host_name().unwrap_or_default();
                run(on(&["import", "--from", &here])?, Some(serde_json::to_string(&send).map_err(|e| e.to_string())?))?;
            }
            if said_.is_empty() { println!("the notes here and on {machine} are the same"); }
            for s in said_ { println!("{s}"); }
            Ok(())
        }
        Some("open") => {
            drop(notes);
            let _ = dir;
            let browser = !args.iter().any(|a| a == "--no-browser");
            crate::notes_page::run(mine, args.get(1).filter(|a| !a.starts_with("--")).cloned(), browser)
        }
        Some("path") => {
            let slug = checked(args.get(1).ok_or(HELP)?)?;
            println!("{}", notes.file(slug).display());
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}

fn send_and_wait(mut child: std::process::Child, input: Option<String>) -> io::Result<std::process::Output> {
    if let Some(input) = input {
        let wrote = child.stdin.take().ok_or_else(|| io::Error::other("no stdin")).and_then(|mut stdin| stdin.write_all(input.as_bytes()));
        if let Err(error) = wrote {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    }
    drop(child.stdin.take());
    child.wait_with_output()
}

pub(crate) fn print(v: &impl serde::Serialize) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::Designs;
    use std::fs;

    #[test]
    fn a_failed_write_reaps_the_import_child() {
        let child = std::process::Command::new("sh").args(["-c", "exec 0<&-; sleep 2"])
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let pid = child.id().to_string();
        assert!(send_and_wait(child, Some("x".repeat(1024 * 1024))).is_err());
        let output = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid]).output().unwrap();
        assert!(String::from_utf8_lossy(&output.stdout).trim().is_empty());
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mallee-notes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn parse_keeps_foreign_frontmatter_and_rules_and_reads_crlf_headers() {
        let rule = "---\n## Section 1\nKeep payments idempotent.\n\n---\n## Section 2\nFollow-up.\n";
        let (title, summary, links, body) = parse(rule);
        assert_eq!((title.as_str(), summary.as_str(), links.len()), ("", "", 0));
        assert_eq!(body, rule.trim_end());

        let foreign = "---\nname: api\nowner: team\nstatus: draft\n---\n# API\nBody\n";
        let (_, _, _, body) = parse(foreign);
        assert!(body.contains("name: api") && body.contains("owner: team") && body.contains("status: draft"), "{body}");

        let partial = "---\ntitle: API\nversion: 2.0\n---\nBody\n";
        let (_, _, _, body) = parse(partial);
        assert!(body.contains("version: 2.0") && body.contains("title: API"), "{body}");

        let simple = "---\ntitle: Plan\nsummary: Short\nlinks: file:a.rs, file:b.rs\n---\n\nBody\n";
        let (title, summary, links, body) = parse(simple);
        assert_eq!((title.as_str(), summary.as_str(), body.as_str()), ("Plan", "Short", "Body"));
        assert_eq!(links, vec!["file:a.rs", "file:b.rs"]);

        let d = tempfile::tempdir().unwrap();
        let mut n = Notes::open(d.path()).unwrap();
        n.write("plan", Some("Payment plan".into()), None, rule.trim_end().into(), None, "you", None).unwrap();
        let path = n.file("plan");
        let edited = fs::read_to_string(&path).unwrap().replace("Follow-up.", "Follow-up 2.");
        fs::write(&path, edited).unwrap();
        let kept = Notes::open(d.path()).unwrap().read("plan").unwrap().unwrap();
        assert_eq!(kept.title, "Payment plan");
        assert!(kept.body.contains("Keep payments idempotent.") && kept.body.contains("Follow-up 2."), "{}", kept.body);

        n.write("spec", Some("Spec".into()), Some("Short".into()), "Hello\nWorld".into(), Some(vec!["file:a.rs".into()]), "you", None).unwrap();
        let spec = n.file("spec");
        let crlf = fs::read_to_string(&spec).unwrap().replace('\n', "\r\n") + "Edited\r\n";
        fs::write(&spec, crlf).unwrap();
        let (shown_title, shown_meta, shown_body) = shown(&spec).unwrap();
        assert_eq!((shown_title.as_str(), shown_meta.as_str()), ("Spec", "v1 by you"));
        assert_eq!(shown_body, "Hello\nWorld\nEdited");
        let taken = Notes::open(d.path()).unwrap().read("spec").unwrap().unwrap();
        assert_eq!((taken.title.as_str(), taken.summary.as_str(), taken.body.as_str()), ("Spec", "Short", "Hello\nWorld\nEdited"));
        assert_eq!(taken.links, vec!["file:a.rs"]);
    }

    #[test]
    fn reading_the_files_makes_and_changes_nothing() {
        let d = dir("files");
        assert!(read_files(&d).unwrap().is_empty() && !d.exists());
        std::fs::create_dir_all(d.join("plan")).unwrap();
        std::fs::write(d.join("plan/save.md"), "---\ntitle: Saving notes\n---\n\nbody\n").unwrap();
        std::fs::write(d.join("a.md"), "# From the heading\n").unwrap();
        std::fs::write(d.join("skip.txt"), "").unwrap();
        let notes = read_files(&d).unwrap();
        let listed: Vec<_> = notes.iter().map(|n| (n.slug.as_str(), n.title.as_str())).collect();
        assert_eq!(listed, [("a", "From the heading"), ("plan/save", "Saving notes")]);
        let mut left: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["a.md", "plan", "skip.txt"], "no notes.db");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_database_and_the_files_stay_one() {
        let d = dir("one");
        let mut n = Notes::open(&d).unwrap();
        let a = n.write("spec/auth", Some("Auth".into()), Some("signed tokens".into()), "# Auth\nstep one".into(), Some(vec!["file:src/auth.rs".into()]), "claude", None).unwrap();
        assert_eq!(a.version, 1);
        let file = std::fs::read_to_string(d.join("spec/auth.md")).unwrap();
        assert!(file.contains("title: Auth") && file.contains("version: 1") && file.ends_with("step one\n"), "{file}");

        // a write from an old version is refused; from the current one it goes on
        n.write("spec/auth", None, None, "step two".into(), None, "codex", Some(1)).unwrap();
        let refused = n.write("spec/auth", None, None, "lost".into(), None, "agy", Some(1)).unwrap_err();
        assert!(refused.contains("version 2"), "{refused}");

        // the file edited outside mallee: taken in as a new version by "file", title kept from its frontmatter
        let edited = std::fs::read_to_string(d.join("spec/auth.md")).unwrap().replace("step two", "step two, by hand");
        std::fs::write(d.join("spec/auth.md"), edited).unwrap();
        let n = Notes::open(&d).unwrap();
        let now = n.read("spec/auth").unwrap().unwrap();
        assert_eq!((now.version, now.by.as_str(), now.title.as_str(), now.body.as_str()), (3, "file", "Auth", "step two, by hand"));
        assert_eq!(now.links, vec!["file:src/auth.rs".to_string()]);
        assert_eq!(n.search(&["HAND".into()]).unwrap().len(), 1);

        // opened again with nothing changed: no new version
        let n = Notes::open(&d).unwrap();
        assert_eq!(n.read("spec/auth").unwrap().unwrap().version, 3);

        // its file taken away: the note is gone, its history kept; revert brings it back
        std::fs::remove_file(d.join("spec/auth.md")).unwrap();
        let mut n = Notes::open(&d).unwrap();
        assert!(n.read("spec/auth").unwrap().is_none() && n.list().unwrap().is_empty());
        let back = n.revert("spec/auth", 3, "you", None).unwrap();
        assert_eq!((back.version, back.body.as_str()), (4, "step two, by hand"));
        assert!(d.join("spec/auth.md").exists());

        // comments: only on what it says
        let id = n.comment("spec/auth", "by hand", "who did this?", "you").unwrap();
        assert!(n.comment("spec/auth", "not there", "x", "you").is_err());
        assert_eq!(n.comments(Some("spec/auth")).unwrap().len(), 1);
        n.resolve(id).unwrap();
        assert!(n.comments(None).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn comments_from_before_occurrences_stay_on_the_first_match() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        notes.write("qa", None, None, "Two\n\nTwo".into(), None, "you", None).unwrap();
        notes.comment("qa", "Two", "first", "you").unwrap();
        notes.db.execute_batch("ALTER TABLE comments DROP COLUMN occurrence").unwrap();
        drop(notes);

        let mut notes = Notes::open(dir.path()).unwrap();
        notes.comment_at("qa", "Two", 1, "second", "you").unwrap();
        let comments = notes.comments(Some("qa")).unwrap();
        assert_eq!(comments.iter().map(|c| (c.text.as_str(), c.occurrence)).collect::<Vec<_>>(), [("first", 0), ("second", 1)]);
    }

    #[test]
    fn store_takes_an_editor_undo_as_a_new_version() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        let mut designs = Designs::open(dir.path()).unwrap();
        notes.write("plan", None, None, "one".into(), None, "you", None).unwrap();
        let first = fs::read(notes.file("plan")).unwrap();
        notes.write("plan", None, None, "two".into(), None, "you", Some(1)).unwrap();
        designs.write("home", "one".into(), "you", None).unwrap();
        designs.write("home", "two".into(), "you", Some(1)).unwrap();
        fs::write(notes.file("plan"), first).unwrap();
        fs::write(designs.file("home"), "one").unwrap();
        assert!(notes.write("plan", None, None, "stale".into(), None, "you", Some(2)).is_err());
        assert!(designs.write("home", "stale".into(), "you", Some(2)).is_err());
        let n = notes.read("plan").unwrap().unwrap();
        let d = designs.read("home").unwrap().unwrap();
        assert_eq!((n.version, n.by.as_str(), n.body.as_str()), (3, "file", "one"));
        assert_eq!((d.version, d.by.as_str(), d.html.as_str()), (3, "file", "one"));
    }

    #[test]
    fn store_rolls_back_a_failed_rename() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        let mut designs = Designs::open(dir.path()).unwrap();
        fs::create_dir(notes.file("plan")).unwrap();
        fs::create_dir(designs.file("home")).unwrap();
        assert!(notes.write("plan", None, None, "lost".into(), None, "you", None).is_err());
        assert!(designs.write("home", "lost".into(), "you", None).is_err());
        assert!(notes.history("plan").unwrap().is_empty());
        assert!(designs.history("home").unwrap().is_empty());
        assert!(notes.search(&["lost".into()]).unwrap().is_empty());
        assert!(designs.search(&["lost".into()]).unwrap().is_empty());
    }

    #[test]
    fn store_scans_after_the_writer_releases_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = Notes::open(dir.path()).unwrap();
        let mut writer = Notes::open(dir.path()).unwrap();
        writer.db.execute_batch("BEGIN IMMEDIATE").unwrap();
        // Finish a write exactly when the reader first waits for the lock.
        reader.db.busy_handler(Some(move |_| {
            writer.db.execute_batch("COMMIT").unwrap();
            writer.write("late", None, None, "new".into(), None, "you", None).unwrap();
            true
        })).unwrap();
        reader.take_in().unwrap();
        assert_eq!(reader.read("late").unwrap().unwrap().version, 1);
    }

    #[test]
    fn store_does_not_follow_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("plan.md"), "private").unwrap();
        fs::write(outside.path().join("home.mled"), "private").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(outside.path(), &link).unwrap();
        for file in ["plan.md", "home.mled"] {
            std::os::unix::fs::symlink(outside.path().join(file), dir.path().join(file)).unwrap();
        }
        let mut notes = Notes::open(dir.path()).unwrap();
        let mut designs = Designs::open(dir.path()).unwrap();
        assert!(notes.list().unwrap().is_empty() && designs.list().unwrap().is_empty());
        assert!(notes.write("link/sub/plan", None, None, "x".into(), None, "you", None).is_err());
        assert!(designs.write("link/sub/home", "x".into(), "you", None).is_err());
        assert!(!outside.path().join("sub").exists());
        assert!(Notes::open(&link).is_err() && Designs::open(&link).is_err());
    }

    #[test]
    fn store_skips_invalid_utf8_and_keeps_the_last_good_version() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        let mut designs = Designs::open(dir.path()).unwrap();
        let plan = notes.write("plan", None, None, "saved".into(), None, "you", None).unwrap();
        let home = designs.write("home", "saved".into(), "you", None).unwrap();
        fs::write(notes.file("other"), "pending").unwrap();
        fs::write(designs.file("other"), "pending").unwrap();
        for path in [notes.file("plan"), designs.file("home")] {
            fs::write(path, [0xff]).unwrap();
        }
        let notes = Notes::open(dir.path()).unwrap();
        let designs = Designs::open(dir.path()).unwrap();
        assert_eq!(notes.read("other").unwrap().unwrap().body, "pending");
        assert_eq!(designs.read("other").unwrap().unwrap().html, "pending");
        assert_eq!(notes.read("plan").unwrap(), Some(plan));
        assert_eq!(designs.read("home").unwrap(), Some(home));
        assert_eq!(fs::read(notes.file("plan")).unwrap(), [0xff]);
        assert_eq!(fs::read(designs.file("home")).unwrap(), [0xff]);
    }

    #[test]
    fn comment_quotes_match_the_spaces_shown_in_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        let body = "Check\u{a0}the selected\u{a0}words";
        notes.write("qa", None, None, body.into(), None, "you", None).unwrap();
        notes.comment("qa", "the selected words", "OK", "you").unwrap();
        assert!(notes.comment("qa", "the words", "missing", "you").is_err());
        assert_eq!(notes.comments(Some("qa")).unwrap()[0].quote, "the selected words");
        let note = notes.read("qa").unwrap().unwrap();
        assert_eq!((note.body.as_str(), note.version), (body, 1));
    }

    #[test]
    fn a_comment_quotes_words_as_shown_and_a_reply_outlives_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        notes.write("qa", None, None, "New **members**\nsee `all` posts.\n\n> one\n> two `**`".into(), None, "you", None).unwrap();
        for quote in ["New members see all", "one two", "**members**", "two **"] {
            notes.comment("qa", quote, "said", "you").unwrap();
        }
        for quote in ["posts. one two three", "``"] {
            assert!(notes.comment("qa", quote, "not said", "you").is_err(), "{quote}");
        }
        // the words edited away: their open comment can still be answered, new ones not started
        notes.write("qa", None, None, "Gone.".into(), None, "codex", None).unwrap();
        notes.comment("qa", "one two", "answer", "you").unwrap();
        assert!(notes.comment_at("qa", "one two", 1, "another place", "you").is_err());
    }

    #[test]
    fn restoring_writes_over_nothing_unseen() {
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(dir.path()).unwrap();
        for body in ["one", "two"] {
            notes.write("plan", None, None, body.into(), None, "you", None).unwrap();
        }
        // an edit made in the file while these notes are open is kept as a version, whether or not a base is given
        let file = dir.path().join("plan.md");
        std::fs::write(&file, "by hand").unwrap();
        assert!(notes.revert("plan", 1, "you", Some(2)).unwrap_err().contains("at version 3 now, not 2"));
        assert_eq!(notes.revert("plan", 1, "you", Some(3)).unwrap().body, "one");
        std::fs::write(&file, "by hand again").unwrap();
        notes.revert("plan", 1, "you", None).unwrap();
        assert_eq!(notes.version("plan", 3).unwrap().unwrap().2, "by hand");
        assert_eq!(notes.version("plan", 5).unwrap().unwrap().2, "by hand again");
    }

    #[test]
    fn a_new_file_dropped_in_is_a_note_and_bad_names_are_refused() {
        let d = dir("new");
        std::fs::create_dir_all(d.join("runbooks")).unwrap();
        std::fs::write(d.join("runbooks/deploy.md"), "# Deploy\n\n1. build\n2. ship").unwrap();
        let mut n = Notes::open(&d).unwrap();
        let note = n.read("runbooks/deploy").unwrap().unwrap();
        assert_eq!((note.title.as_str(), note.by.as_str(), note.version), ("Deploy", "file", 1));
        // written by someone else: new to you until you read it; your own writes never are
        assert_eq!(n.unseen().unwrap().len(), 1);
        n.seen("runbooks/deploy", 1).unwrap();
        assert!(n.unseen().unwrap().is_empty());
        n.write("runbooks/deploy", None, None, "3. watch".into(), None, "you", None).unwrap();
        assert!(n.unseen().unwrap().is_empty());
        n.write("runbooks/deploy", None, None, "4. done".into(), None, "codex", None).unwrap();
        assert_eq!(n.unseen().unwrap()[0].version, 3);
        for bad in ["../x", "/x", "a//b", ".hidden", "a b"] {
            assert!(n.write(bad, None, None, "x".into(), None, "you", None).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn two_machines_notes_are_made_the_same_and_both_edits_kept() {
        let (da, db) = (dir("mac"), dir("box"));
        let (mut a, mut b) = (Notes::open(&da).unwrap(), Notes::open(&db).unwrap());
        // what `sync` does over ssh: their export merged here, what it says to send imported there
        let sync = |a: &mut Notes, b: &mut Notes| {
            let (send, said) = a.merge(b.export().unwrap(), "box").unwrap();
            for c in send { b.write(&c.slug, Some(c.title), Some(c.summary), c.body, Some(c.links), &c.by, None).unwrap(); }
            said
        };
        a.write("plan", Some("Plan".into()), None, "one".into(), None, "you", None).unwrap();
        b.write("box-only", Some("Box".into()), None, "here".into(), None, "codex", None).unwrap();
        sync(&mut a, &mut b);
        assert_eq!(b.read("plan").unwrap().unwrap().body, "one");
        assert_eq!(a.read("box-only").unwrap().unwrap().by, "codex@box");
        assert!(sync(&mut a, &mut b).is_empty(), "nothing left to do");

        // changed on one side only: the other is brought up to it, either way
        b.write("plan", None, None, "two".into(), None, "codex", None).unwrap();
        assert!(sync(&mut a, &mut b)[0].contains("brought up"));
        assert_eq!(a.read("plan").unwrap().unwrap().body, "two");
        a.write("plan", None, None, "three".into(), None, "you", None).unwrap();
        assert!(sync(&mut a, &mut b)[0].contains("sent"));
        assert_eq!(b.read("plan").unwrap().unwrap().body, "three");

        // changed on both: the newer kept on both, the other beside it on both
        a.write("plan", None, None, "four here".into(), None, "you", None).unwrap();
        b.write("plan", None, None, "four there".into(), None, "codex", None).unwrap();
        b.db.execute("UPDATE notes SET at = at + 100 WHERE slug = 'plan'", []).unwrap();
        assert!(sync(&mut a, &mut b)[0].contains("both"));
        assert_eq!(a.read("plan").unwrap().unwrap().body, "four there");
        assert_eq!(b.read("plan").unwrap().unwrap().body, "four there");
        assert_eq!(b.read("plan-conflict-box").unwrap().unwrap().body, "four here");
        assert!(sync(&mut a, &mut b).is_empty());
        let _ = (std::fs::remove_dir_all(da), std::fs::remove_dir_all(db));
    }

    #[test]
    fn a_deleted_note_stays_deleted_unless_the_other_machine_changed_it() {
        let (da, db) = (dir("gone-mac"), dir("gone-box"));
        // as `sync` from here: their export with what they deleted, and what is to be sent written there
        let sync = |a: &Path, b: &Path| {
            let (mut a, mut b) = (Notes::open(a).unwrap(), Notes::open(b).unwrap());
            let theirs: Vec<Carried> = b.export().unwrap().into_iter().chain(b.deleted().unwrap()).collect();
            let theirs = serde_json::from_str(&serde_json::to_string(&theirs).unwrap()).unwrap();
            let (send, said) = a.merge(theirs, "box").unwrap();
            for c in send { b.write(&c.slug, Some(c.title), Some(c.summary), c.body, Some(c.links), &c.by, None).unwrap(); }
            said
        };
        let write = |d: &Path, slug: &str, body: &str| { Notes::open(d).unwrap().write(slug, None, None, body.into(), None, "you", None).unwrap(); };
        let body = |d: &Path, slug: &str| Notes::open(d).unwrap().read(slug).unwrap().map(|n| n.body);
        for slug in ["old-spec", "plan"] { write(&da, slug, "one"); }
        sync(&da, &db);

        // deleted here, as it was there: it doesn't come back, and nothing is deleted there. Said so each time.
        fs::remove_file(da.join("old-spec.md")).unwrap();
        for _ in 0..2 {
            assert_eq!(sync(&da, &db), ["old-spec stays deleted here; box still has it"]);
            assert_eq!((body(&da, "old-spec"), body(&db, "old-spec").as_deref()), (None, Some("one")));
        }
        // asked from the other side: not sent here either
        assert_eq!(sync(&db, &da), ["old-spec stays deleted on box; it is still here"]);
        assert_eq!((body(&da, "old-spec"), body(&db, "old-spec").as_deref()), (None, Some("one")));

        // changed there since: it comes back, whichever side asks
        write(&db, "old-spec", "two");
        assert_eq!(sync(&da, &db), ["old-spec came back from box: it was changed there"]);
        assert_eq!(body(&da, "old-spec").as_deref(), Some("two"));
        fs::remove_file(da.join("plan.md")).unwrap();
        assert_eq!(body(&da, "plan"), None);
        write(&db, "plan", "two");
        assert_eq!(sync(&db, &da), ["plan sent to box"]);
        assert_eq!(body(&da, "plan").as_deref(), Some("two"));

        // deleted on both: nothing to say. An older mallee, which doesn't ask, is told of no deleted note
        for d in [&da, &db] { fs::remove_file(d.join("plan.md")).unwrap(); }
        assert!(sync(&da, &db).is_empty());
        assert!(!serde_json::to_string(&Notes::open(&da).unwrap().export().unwrap()).unwrap().contains("plan"));
        let _ = (fs::remove_dir_all(da), fs::remove_dir_all(db));
    }

    #[test]
    fn a_body_without_its_title_loses_only_that_title() {
        assert_eq!(body_without_title("# Sharing a thread\n\nMaya has a fix.", "Sharing a thread"), "Maya has a fix.");
        assert_eq!(body_without_title("# Sharing a thread more\n\nMaya.", "Sharing a thread"), "# Sharing a thread more\n\nMaya.");
        assert_eq!(body_without_title("Maya has a fix.", "Sharing a thread"), "Maya has a fix.");
    }

    #[test]
    fn diff_passages_pairs_changed_sections_and_keeps_additions_and_removals() {
        let old = "Maya has a fix.\n\n## When someone joins\n\nA new member sees future posts by default.\n\n## Offline drafts\n\nThe reply goes out when the connection returns.";
        let new = "Maya has a fix.\n\n## When someone joins\n\nNew members see future posts. An owner or admin can share earlier posts separately.\n\n## Offline drafts\n\nDevon writes a reply offline.";
        let diff = diff_passages(old, new);
        assert_eq!(diff, vec![
            PassageChange {
                heading: "When someone joins".into(),
                old: Some("A new member sees future posts by default.".into()),
                new: Some("New members see future posts. An owner or admin can share earlier posts separately.".into()),
            },
            PassageChange {
                heading: "Offline drafts".into(),
                old: Some("The reply goes out when the connection returns.".into()),
                new: Some("Devon writes a reply offline.".into()),
            },
        ]);
        // Added section and removed section across headings stay separate.
        let added_removed = diff_passages(
            "## Gone\n\nOld text.\n\n## Kept\n\nBefore.",
            "## Added\n\nFresh text.\n\n## Kept\n\nAfter.",
        );
        assert_eq!(added_removed, vec![
            PassageChange { heading: "Gone".into(), old: Some("Old text.".into()), new: None },
            PassageChange { heading: "Added".into(), old: None, new: Some("Fresh text.".into()) },
            PassageChange { heading: "Kept".into(), old: Some("Before.".into()), new: Some("After.".into()) },
        ]);
        // A line that opens and closes its own code starts no block, and every depth of heading is one.
        assert_eq!(diff_passages("```foo``` runs\n\n###### Deep\n\nBefore.", "```foo``` runs\n\n###### Deep\n\nAfter."), vec![
            PassageChange { heading: "Deep".into(), old: Some("Before.".into()), new: Some("After.".into()) },
        ]);
        // Identical bodies have no passage changes.
        assert!(diff_passages(old, old).is_empty());
    }

    #[test]
    fn sync_uses_mapped_folder_and_path() {
        use std::os::unix::fs::PermissionsExt;
        if std::env::var_os("MALLEE_TEST_NOTES_SYNC").is_some() {
            let log = PathBuf::from(std::env::var_os("MALLEE_TEST_NOTES_SYNC_LOG").unwrap());
            let sh_body = || {
                let raw = fs::read_to_string(&log).unwrap_or_default();
                let line = raw.trim();
                let inner = line.strip_prefix("'sh' '-c' '").and_then(|s| s.strip_suffix('\''))
                    .unwrap_or_else(|| panic!("expected sh -c wrapper: {line}"));
                inner.replace("'\\''", "'")
            };

            run(&["sync".into(), "box".into()]).unwrap();
            let mapped = sh_body();
            assert!(mapped.contains(crate::remote::machine::PATH), "missing PATH: {mapped}");
            assert!(mapped.contains("'/srv/shop'"), "ignored mapped folder: {mapped}");

            fs::write(&log, "").unwrap();
            run(&["sync".into(), "box".into(), "--mine".into()]).unwrap();
            let mine = sh_body();
            assert!(mine.contains(crate::remote::machine::PATH), "missing PATH for --mine: {mine}");
            assert!(mine.contains("--mine") && !mine.contains("'/srv/shop'"), "{mine}");

            fs::remove_file(PathBuf::from(std::env::var_os("XDG_CONFIG_HOME").unwrap()).join("mallee/machine-roots.json")).unwrap();
            fs::write(&log, "").unwrap();
            run(&["sync".into(), "box".into()]).unwrap();
            let home_rel = sh_body();
            assert!(home_rel.contains("\"$HOME\"/'shop'"), "expected ~/shop expansion: {home_rel}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let (cfg, data, bin, shop, log) = (home.join("cfg"), home.join("data"), home.join("bin"), home.join("shop"), home.join("ssh.log"));
        for d in [cfg.join("mallee"), data.clone(), bin.clone(), shop.clone()] { fs::create_dir_all(d).unwrap(); }
        let g = std::process::Command::new("git").current_dir(&shop).args(["init", "-q", "-b", "main"]).output().unwrap();
        assert!(g.status.success());
        fs::write(cfg.join("mallee/runtimes.json"), r#"[{"name":"box","ssh":"me@box"}]"#).unwrap();
        fs::write(cfg.join("mallee/machine-roots.json"), serde_json::json!({ shop.to_string_lossy().as_ref(): { "box": "/srv/shop" } }).to_string()).unwrap();
        let ssh = bin.join("ssh");
        fs::write(&ssh, format!("#!/bin/sh\nfor last; do :; done\nprintf '%s\\n' \"$last\" >> '{}'\nprintf '[]\\n'\n", log.display())).unwrap();
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .current_dir(&shop)
            .env("MALLEE_TEST_NOTES_SYNC", "1")
            .env("MALLEE_TEST_NOTES_SYNC_LOG", &log)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &cfg)
            .env("XDG_DATA_HOME", &data)
            .env("PATH", path)
            .output().unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
}

#[cfg(test)]
mod who_writes {
    #[test]
    fn codexs_shell_is_codex_and_a_persons_codex_settings_are_not() {
        let with = |var: &'static str| super::agent_mark(move |k| k == var).map(|m| m.1);
        for var in super::CODEX_GIVES {
            assert_eq!(with(var), Some("codex"), "{var}");
        }
        for var in ["CODEX_HOME", "CODEX_API_KEY", "CODEX_SQLITE_HOME", "CODEX_CA_CERTIFICATE"] {
            assert_eq!(with(var), None, "{var}");
        }
        assert_eq!(with("CLAUDECODE"), Some("claude"));
    }
}
