//! Shared note presentation helpers for the terminal:
//! Markdown blocks, table cells, comment matching (with exact block ranges), passage diffs,
//! and a directory stamp for detecting changes without reading file contents.
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::notes::{self, Comment, Note, PassageChange};
use crate::transcript;

#[derive(Debug, PartialEq)]
pub enum Kind {
    Heading,
    Text,
    Quote,
    /// A list's line: its mark and how far it is indented.
    Item(String, usize),
    /// Code, by its language.
    Code(String),
    Table,
    Rule,
}

#[derive(Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub text: String,
}

// ponytail: the Markdown agents write in notes; images and nested quotes show as their text.
pub fn blocks(body: &str) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    let mut fence = String::new();
    // Whether the next line can continue the block before it.
    let mut open = false;
    for line in body.replace('\u{a0}', " ").lines() {
        if let Some(lang) = transcript::fence_info(line, &mut fence) {
            if !fence.is_empty() {
                out.push(Block { kind: Kind::Code(lang.to_owned()), text: String::new() });
            }
            open = false;
            continue;
        }
        if !fence.is_empty() {
            if let Some(code) = out.last_mut() {
                code.text.push_str(line);
                code.text.push('\n');
            }
            continue;
        }
        let t = line.trim();
        let last = out.last_mut().filter(|_| open);
        open = !t.is_empty();
        if t.is_empty() {
            continue;
        }
        let hashes = t.len() - t.trim_start_matches('#').len();
        let item = ["- ", "* ", "+ ", "• "]
            .iter()
            .find_map(|m| t.strip_prefix(m))
            .map(|item| match item.get(..4) {
                Some("[ ] ") => ("☐", &item[4..]),
                Some("[x] " | "[X] ") => ("☑", &item[4..]),
                _ => ("•", item),
            })
            .or_else(|| transcript::numbered(t));
        let (kind, text) = if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            open = false;
            (Kind::Heading, t[hashes..].trim())
        } else if t.len() >= 3 && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '*')) {
            open = false;
            (Kind::Rule, "")
        } else if let Some((mark, item)) = item {
            (Kind::Item(mark.to_owned(), (line.len() - line.trim_start().len()).min(16)), item)
        } else if let Some(quoted) = t.strip_prefix('>') {
            (Kind::Quote, quoted.trim_start())
        } else if t.starts_with('|') {
            (Kind::Table, t)
        } else {
            (Kind::Text, t)
        };
        match (last, &kind) {
            (Some(b), Kind::Text) if matches!(b.kind, Kind::Text | Kind::Item(..)) => {
                b.text.push(' ');
                b.text.push_str(text);
            }
            (Some(b), Kind::Quote | Kind::Table) if b.kind == kind => {
                b.text.push('\n');
                b.text.push_str(text);
            }
            _ => out.push(Block { kind, text: text.to_owned() }),
        }
    }
    out
}

/// A table's rows as cells, without the line under its head.
pub fn cells(table: &str) -> Vec<Vec<&str>> {
    table
        .lines()
        .map(|row| row.trim_matches('|').split('|').map(str::trim).collect::<Vec<_>>())
        .filter(|row| !row.iter().all(|c| !c.is_empty() && c.chars().all(|c| matches!(c, '-' | ':'))))
        .collect()
}

/// A block's words as inline Markdown renders them.
fn words(text: &str) -> String {
    let mut words = String::new();
    transcript::inline(text, |part, _, _| words.push_str(part));
    words
}

/// The comments on the same words, the first and its replies.
#[derive(Clone, Debug, PartialEq)]
pub struct Talk {
    /// The block it is on and the words there; none when the note no longer says them.
    pub at: Option<(usize, Range<usize>)>,
    pub comments: Vec<Comment>,
}

fn same(s: &str) -> String {
    s.replace(['\u{a0}', '\n'], " ")
}

/// Each block's words, to look for a comment's in.
pub fn texts(blocks: &[Block]) -> Vec<String> {
    blocks.iter().map(|b| same(&words(&b.text))).collect()
}

/// Everywhere the quote is said, counted as the browser page counts: from each character on.
pub fn hits(texts: &[String], quote: &str) -> Vec<(usize, Range<usize>)> {
    let says = |text: &String| {
        let at: Vec<usize> = text.char_indices().map(|(at, _)| at).filter(|&at| text[at..].starts_with(quote)).collect();
        at
    };
    let said = texts.iter().enumerate().filter(|_| !quote.is_empty());
    said.flat_map(|(i, text)| says(text).into_iter().map(move |at| (i, at..at + quote.len()))).collect()
}

pub fn talks(blocks: &[Block], comments: Vec<Comment>) -> Vec<Talk> {
    let texts = texts(blocks);
    // One edited away falls back to the first.
    let find = |quote: &str, occurrence: usize| {
        let hits = hits(&texts, quote);
        hits.get(occurrence).or(hits.first()).cloned()
    };
    let mut out: Vec<Talk> = vec![];
    for c in comments {
        let on = |t: &&mut Talk| t.comments[0].occurrence == c.occurrence && same(&t.comments[0].quote) == same(&c.quote);
        if let Some(talk) = out.iter_mut().find(on) {
            talk.comments.push(c);
            continue;
        }
        // Words over several blocks are marked in the first.
        let first = c.quote.lines().map(|l| l.trim_start_matches(['#', '>', '-', '*', ' '])).find(|l| !l.is_empty());
        let nth = c.occurrence as usize;
        let at = find(same(&c.quote).trim(), nth)
            .or_else(|| find(same(&words(&c.quote)).trim(), nth))
            .or_else(|| find(same(&words(first?)).trim(), 0));
        out.push(Talk { at, comments: vec![c] });
    }
    out
}

/// Title, summary and body differences between an older version and `now`.
pub fn changes(title: &str, summary: &str, body: &str, now: &Note) -> Vec<PassageChange> {
    let mut out = vec![];
    let said = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    for (heading, old, new) in [("Title", title, &now.title), ("Summary", summary, &now.summary)] {
        if old != new {
            out.push(PassageChange { heading: heading.into(), old: said(old), new: said(new) });
        }
    }
    out.extend(notes::diff_passages(notes::body_without_title(body, title), notes::body_without_title(&now.body, &now.title)));
    out
}

/// What changes when notes or their `.md` files do, taken while the database is closed.
/// Tracks `notes.db`, `notes.db-wal`, the open note's file, and the sorted listing of `.md` files
/// (name, modified time, size) without the folder's own mtime — SQLite updates the folder's mtime
/// whenever it touches `-wal`/`-shm` during a read.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Stamp {
    db: Option<(SystemTime, u64)>,
    wal: Option<(SystemTime, u64)>,
    open: Option<(SystemTime, u64)>,
    md_files: Vec<(String, Option<SystemTime>, u64)>,
}

fn file_stamp(path: PathBuf) -> Option<(SystemTime, u64)> {
    std::fs::symlink_metadata(path).and_then(|m| Ok((m.modified()?, m.len()))).ok()
}

fn list_md_stamps(dir: &Path, suffix: &str) -> Vec<(String, Option<SystemTime>, u64)> {
    let mut found = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(dir.join(&rel)) else { continue };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let next = rel.join(&name);
            if kind.is_dir() {
                stack.push(next);
            } else if kind.is_file() && name.ends_with(suffix) {
                let meta = std::fs::symlink_metadata(entry.path()).ok();
                let (mtime, len) = meta.map_or((None, 0), |m| (m.modified().ok(), m.len()));
                found.push((next.to_string_lossy().into_owned(), mtime, len));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Changes when the notes do. Take while `Notes` is closed (before or after opening, never within).
pub fn stamp(dir: &Path, slug: Option<&str>) -> Stamp {
    document_stamp(dir, slug, "notes.db", ".md")
}

pub(crate) fn document_stamp(dir: &Path, slug: Option<&str>, db: &str, suffix: &str) -> Stamp {
    Stamp {
        db: file_stamp(dir.join(db)),
        wal: file_stamp(dir.join(format!("{db}-wal"))),
        open: slug.and_then(|s| file_stamp(dir.join(format!("{s}{suffix}")))),
        md_files: list_md_stamps(dir, suffix),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notes_markdown_becomes_blocks_with_wrapped_lines_joined() {
        let body = "One\ntwo.\n\n## Head\nText\n> a\n> b\n\n- [ ] do\n  more\n  1. in\n\n| a | b |\n|---|:-:|\n| 1 | 2 |\n---\n```rs\n# not a head\n\n```\nend";
        let got: Vec<(Kind, String)> = blocks(body).into_iter().map(|b| (b.kind, b.text)).collect();
        let want = [
            (Kind::Text, "One two."),
            (Kind::Heading, "Head"),
            (Kind::Text, "Text"),
            (Kind::Quote, "a\nb"),
            (Kind::Item("☐".into(), 0), "do more"),
            (Kind::Item("1.".into(), 2), "in"),
            (Kind::Table, "| a | b |\n|---|:-:|\n| 1 | 2 |"),
            (Kind::Rule, ""),
            (Kind::Code("rs".into()), "# not a head\n\n"),
            (Kind::Text, "end"),
        ];
        assert_eq!(got, want.map(|(k, t)| (k, t.to_owned())));
        assert_eq!(cells(&got[6].1), [["a", "b"], ["1", "2"]]);
    }

    #[test]
    fn a_comment_marks_its_occurrence_of_the_words_and_replies_join_it() {
        let blocks = blocks("New **members** see posts.\n\nAll members\u{a0}see posts.");
        let comment = |id, quote: &str, occurrence| Comment {
            id, slug: "a".into(), quote: quote.into(), occurrence, text: "t".into(), by: "claude".into(), at: 1,
        };
        let talks = talks(&blocks, vec![
            comment(1, "members see", 1),
            comment(2, "**members** see", 0),
            comment(3, "members\u{a0}see", 1),
            comment(4, "gone", 0),
            comment(5, "New members see posts.\nAll members", 0),
            comment(6, "``", 0),
        ]);
        let got: Vec<_> = talks.iter().map(|t| (t.at.clone(), t.comments.iter().map(|c| c.id).collect::<Vec<_>>())).collect();
        assert_eq!(got, [(Some((1, 4..15)), vec![1, 3]), (Some((0, 4..15)), vec![2]), (None, vec![4]), (Some((0, 0..22)), vec![5]), (None, vec![6])]);
    }

    #[test]
    fn stamp_notices_md_file_added_renamed_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("a.md"), "one\n").unwrap();
        let s0 = stamp(root, None);
        std::fs::write(root.join("b.md"), "two\n").unwrap();
        let s1 = stamp(root, None);
        assert_ne!(s1, s0, "added .md must change stamp");
        std::fs::rename(root.join("b.md"), root.join("c.md")).unwrap();
        let s2 = stamp(root, None);
        assert_ne!(s2, s1, "renamed .md must change stamp");
        std::fs::remove_file(root.join("c.md")).unwrap();
        let s3 = stamp(root, None);
        assert_ne!(s3, s2, "removed .md must change stamp");
        // Adding and removing a non-.md file changes the folder mtime alone, not the stamp.
        std::fs::write(root.join("notes.db-shm"), "x").unwrap();
        std::fs::remove_file(root.join("notes.db-shm")).unwrap();
        let s4 = stamp(root, None);
        assert_eq!(s4, s3);
    }

    #[test]
    fn two_looks_at_an_unchanged_folder_keep_the_same_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        {
            let mut store = notes::Notes::open(root).unwrap();
            store.write("one", Some("One".into()), None, "hello\n".into(), None, "you", None).unwrap();
        }
        let s1 = stamp(root, Some("one"));
        {
            let store = notes::Notes::open(root).unwrap();
            assert_eq!(store.list().unwrap().len(), 1);
        }
        let s2 = stamp(root, Some("one"));
        assert_eq!(s1, s2, "a mere look at an unchanged folder must not change the stamp");
    }
}
