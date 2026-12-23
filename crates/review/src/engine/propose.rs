//! A reading path drafted from the change alone, as `mallee review path propose --json` gives it:
//! the biggest hunks, each file's first, put back in reading order (code before tests, the file that changed most
//! first, each file top to bottom), in parts named for their folders, then the files history says move with these.
//! Nothing here scores risk; a stop says where to start.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::model::{quiet, Review};
use super::store::Repo;
use crate::{Error, Result};

/// One drafted stop: a row of `mallee review path propose --json`'s `data`, field for field.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub n: i64,
    pub file: String,
    pub line: i64,
    pub side: String,
    pub why: String,
    pub part: String,
    #[serde(rename = "where")]
    pub at: String,
}

/// A hunk by where it starts: its file and line.
type Key = (String, i64);

const STOPS: usize = 8;
const ELSEWHERE: usize = 3;
const PART_STOPS: usize = 10;
const PART_CRUMB: usize = 2;
const CO_CHANGE_DEPTH: &str = "400";
const CO_CHANGE_AT_LEAST: i64 = 2;
const MOVED_AT_LEAST: usize = 4;

/// A hunk of `git diff -U0`.
#[derive(Debug, Clone, Default)]
struct Hunk {
    file: String,
    line: i64,
    added: i64,
    removed: i64,
    deleted: bool,
    context: String,
    body: Vec<String>,
}

impl Hunk {
    fn key(&self) -> Key {
        (self.file.clone(), self.line)
    }
    fn size(&self) -> i64 {
        self.added + self.removed
    }
}

/// A stop being drafted.
#[derive(Debug, Clone)]
struct Draft {
    file: String,
    line: i64,
    side: &'static str,
    why: String,
    part: String,
}

fn git(repo: &Repo, args: &[&str]) -> Result<String> {
    let out = Command::new("git").current_dir(&repo.root).args(args).output()
        .map_err(|e| Error { code: "refused".into(), message: format!("git: {e}"), fix: String::new() })?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(Error { code: "refused".into(), message: if text.is_empty() { format!("git {}: {}", args.join(" "), out.status) } else { text }, fix: String::new() })
}

impl Review {
    /// `mallee review path propose --json`'s `data`: the drafted path, kept nowhere.
    pub fn propose(&self, repo: &Repo) -> Result<Vec<Proposal>> {
        let hunks: Vec<Hunk> = self.hunks(repo)?.into_iter().filter(|h| !self.is_quiet(&h.file)).collect();
        // an edit repeated across files is read once, from the map: its copies are not stops
        let repeated = repeated(&hunks);
        let hunks: Vec<Hunk> = hunks.into_iter().filter(|h| !repeated.contains(&h.key())).collect();
        // code that moved is read where it landed; code only re-indented is not read at all
        let (from, gone) = moved_blocks(&hunks);
        let hunks: Vec<Hunk> = hunks.into_iter().filter(|h| !gone.contains(&h.key()) && !reformatted(h)).collect();
        let files: HashSet<&str> = hunks.iter().map(|h| h.file.as_str()).collect();
        let stops = STOPS.max(files.len());
        let created: HashSet<&str> = self.files.iter().filter(|(_, e)| e.status == "A").map(|(p, _)| p.as_str()).collect();
        let mut drafts = reading_order(&hunks, stops, &created);
        for d in &mut drafts {
            if let Some(src) = from.get(&(d.file.clone(), d.line)) {
                d.why = src.clone();
            }
        }
        name_parts(&mut drafts);
        order_by_description(&mut drafts, &format!("{}\n{}", self.target.title, self.target.body));
        look_first(&mut drafts, &hunks);
        drafts.extend(self.elsewhere(repo, ELSEWHERE)?);
        Ok(drafts.into_iter().enumerate().map(|(i, d)| Proposal {
            n: i as i64 + 1, at: format!("{}:{}", d.file, d.line), file: d.file, line: d.line, side: d.side.into(), why: d.why, part: d.part,
        }).collect())
    }

    /// The file is there on the new side and not empty (its bytes are read: a binary file has text too).
    fn has_text(&self, repo: &Repo, path: &str) -> bool {
        self.content_bytes(repo, path, "new").is_ok_and(|b| !b.is_empty())
    }

    fn is_quiet(&self, file: &str) -> bool {
        let (a, r) = self.files.get(file).map_or((0, 0), |e| (e.added, e.removed));
        !quiet(file, a, r).is_empty()
    }

    /// The change's hunks, with a working tree's untracked files as one hunk each.
    fn hunks(&self, repo: &Repo) -> Result<Vec<Hunk>> {
        let mut args = vec!["-c", "core.quotePath=true", "diff", "--no-ext-diff", "--no-textconv", "-U0", "--no-color", "--no-renames", "--src-prefix=a/", "--dst-prefix=b/", &self.base];
        if !self.head.is_empty() {
            args.push(&self.head);
        }
        let out = git(repo, &args)?;
        let mut hunks: Vec<Hunk> = vec![];
        let (mut path, mut old_path, mut deleted) = (String::new(), String::new(), false);
        for line in out.split('\n') {
            if line.starts_with("--- ") {
                old_path = patch_path(line);
            } else if line.starts_with("+++ ") {
                deleted = line == "+++ /dev/null";
                path = if deleted { old_path.clone() } else { patch_path(line) };
            } else if line.starts_with("@@") {
                let Some((removed, start, added, context)) = header(line) else { continue };
                if path.is_empty() {
                    continue;
                }
                let at = if added == 0 && start < 1 { 1 } else { start };
                hunks.push(Hunk { file: path.clone(), line: at.max(1), deleted, added, removed, context: context.trim().to_string(), body: vec![] });
            } else if (line.starts_with('+') || line.starts_with('-')) && let Some(h) = hunks.last_mut() {
                h.body.push(line.to_string());
            }
        }
        if self.head.is_empty() {
            let seen: HashSet<String> = hunks.iter().map(|h| h.file.clone()).collect();
            for (path, e) in &self.files {
                if e.status != "A" || e.removed != 0 || seen.contains(path) {
                    continue;
                }
                if self.has_text(repo, path) {
                    hunks.push(Hunk { file: path.clone(), line: 1, added: e.added, ..Hunk::default() });
                }
            }
        }
        Ok(hunks)
    }

    /// The files this change does not touch that history says move with the ones it does.
    fn elsewhere(&self, repo: &Repo, keep: usize) -> Result<Vec<Draft>> {
        if keep == 0 || self.files.is_empty() {
            return Ok(vec![]);
        }
        let changed: HashSet<&str> = self.files.keys().map(String::as_str).collect();
        let out = git(repo, &["log", "-n", CO_CHANGE_DEPTH, "--no-merges", "--no-renames", "--format=%x01", "--name-only"])?;
        let mut counts: BTreeMap<&str, i64> = BTreeMap::new();
        for commit in out.split('\x01') {
            let touched: Vec<&str> = commit.split('\n').filter(|s| !s.is_empty()).collect();
            if !touched.iter().any(|f| changed.contains(f)) {
                continue;
            }
            for f in touched.into_iter().filter(|f| !changed.contains(f)) {
                *counts.entry(f).or_default() += 1;
            }
        }
        let mut ranked: Vec<(&str, i64)> = counts.into_iter().filter(|(_, n)| *n >= CO_CHANGE_AT_LEAST).collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let mut drafts = vec![];
        for (path, n) in ranked {
            if drafts.len() == keep {
                break;
            }
            // a file history remembers may not be here any more
            if !self.has_text(repo, path) {
                continue;
            }
            drafts.push(Draft { file: path.into(), line: 1, side: "new", why: format!("untouched here, but it has moved with these files {n} times before"), part: "What moves with it".into() });
        }
        Ok(drafts)
    }
}

/// `@@ -a[,b] +c[,d] @@rest` as (removed, new start, added, rest); a missing count is 1.
fn header(line: &str) -> Option<(i64, i64, i64, &str)> {
    fn digits(s: &str) -> Option<(i64, &str)> {
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        (end > 0).then(|| (s[..end].parse().unwrap_or(0), &s[end..]))
    }
    fn count(s: &str) -> Option<(i64, &str)> {
        match s.strip_prefix(',') {
            Some(rest) => digits(rest),
            None => Some((1, s)),
        }
    }
    let (_, s) = digits(line.strip_prefix("@@ -")?)?;
    let (removed, s) = count(s)?;
    let (start, s) = digits(s.strip_prefix(" +")?)?;
    let (added, s) = count(s)?;
    let rest = s.strip_prefix(" @@")?;
    (!rest.contains('\n')).then_some((removed, start, added, rest))
}

fn patch_path(line: &str) -> String {
    let value = line[4..].trim();
    if value == "/dev/null" {
        return String::new();
    }
    let value = if value.len() > 2 && value.as_bytes()[1] == b'/' { &value[2..] } else { value };
    unquote(value)
}

/// A path git quoted, unquoted (C-style escapes, octal bytes); the text as it is when it is not one.
fn unquote(value: &str) -> String {
    let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) else { return value.to_string() };
    let mut out: Vec<u8> = vec![];
    let b = inner.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'"' || c == b'\n' {
            return value.to_string();
        }
        if c != b'\\' {
            out.push(c);
            i += 1;
            continue;
        }
        let Some(&e) = b.get(i + 1) else { return value.to_string() };
        let simple = match e {
            b'a' => Some(7),
            b'b' => Some(8),
            b'f' => Some(12),
            b'n' => Some(b'\n'),
            b'r' => Some(b'\r'),
            b't' => Some(b'\t'),
            b'v' => Some(11),
            b'\\' => Some(b'\\'),
            b'"' => Some(b'"'),
            _ => None,
        };
        if let Some(s) = simple {
            out.push(s);
            i += 2;
            continue;
        }
        let (radix, len, from) = match e {
            b'0'..=b'7' => (8, 3, i + 1),
            b'x' => (16, 2, i + 2),
            _ => return value.to_string(),
        };
        let Some(n) = b.get(from..from + len).and_then(|d| std::str::from_utf8(d).ok()).and_then(|d| u32::from_str_radix(d, radix).ok()) else { return value.to_string() };
        let Ok(byte) = u8::try_from(n) else { return value.to_string() };
        out.push(byte);
        i = from + len;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn sides(h: &Hunk) -> (Vec<String>, Vec<String>) {
    let (mut removed, mut added) = (vec![], vec![]);
    for line in &h.body {
        let text = line[1..].trim().to_string();
        if line.starts_with('-') { removed.push(text) } else { added.push(text) }
    }
    (removed, added)
}

/// The hunks that are copies of one edit made in three files or more.
fn repeated(hunks: &[Hunk]) -> HashSet<Key> {
    let mut groups: HashMap<String, (HashSet<&str>, Vec<&Hunk>)> = HashMap::new();
    for h in hunks {
        let (removed, added) = sides(h);
        if removed.is_empty() && added.is_empty() {
            continue;
        }
        let g = groups.entry(shape(&removed, &added)).or_default();
        g.0.insert(&h.file);
        g.1.push(h);
    }
    groups.into_values().filter(|(files, _)| files.len() >= 3).flat_map(|(_, members)| members.into_iter().map(Hunk::key)).collect()
}

/// What a hunk does without where.
fn shape(removed: &[String], added: &[String]) -> String {
    let edits = pair_edits(removed, added);
    if !removed.is_empty() && removed.len() == added.len() && !edits.is_empty() {
        return format!("~{}", edits.join("\n"));
    }
    format!("{}\0{}", removed.join("\n"), added.join("\n"))
}

fn pair_edits(removed: &[String], added: &[String]) -> Vec<String> {
    let mut used = vec![false; added.len()];
    let mut edits = vec![];
    for old in removed {
        let (mut best, mut score) = (None, 0);
        for (j, now) in added.iter().enumerate() {
            if used[j] {
                continue;
            }
            let (p, s) = common_ends(old, now);
            if p + s > score {
                (best, score) = (Some(j), p + s);
            }
        }
        let Some(best) = best else {
            edits.push(format!("{old} → "));
            continue;
        };
        used[best] = true;
        let edit = line_edit(old, &added[best]);
        if !edit.is_empty() {
            edits.push(edit);
        }
    }
    for (j, now) in added.iter().enumerate() {
        if !used[j] {
            edits.push(format!(" → {now}"));
        }
    }
    edits
}

fn is_word(c: char) -> bool {
    c == '_' || c.is_alphabetic() || c.is_numeric()
}

/// A line as words, runs of space, and single other characters.
fn tokens(line: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut it = line.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let mut end = i + c.len_utf8();
        let same: Option<fn(char) -> bool> = if is_word(c) { Some(is_word as fn(char) -> bool) } else if c.is_whitespace() { Some(char::is_whitespace as fn(char) -> bool) } else { None };
        if let Some(same) = same {
            while let Some(&(j, d)) = it.peek() && same(d) {
                end = j + d.len_utf8();
                it.next();
            }
        }
        out.push(&line[i..end]);
    }
    out
}

/// The bytes two lines share at their start and their end, in whole tokens.
fn common_ends(a: &str, b: &str) -> (usize, usize) {
    let (ta, tb) = (tokens(a), tokens(b));
    let mut p = 0;
    let mut prefix = 0;
    while p < ta.len() && p < tb.len() && ta[p] == tb[p] {
        prefix += ta[p].len();
        p += 1;
    }
    let mut suffix = 0;
    let mut k = 1;
    while k <= ta.len() - p && k <= tb.len() - p && ta[ta.len() - k] == tb[tb.len() - k] {
        suffix += ta[ta.len() - k].len();
        k += 1;
    }
    (prefix, suffix)
}

fn unbalanced(s: &str) -> bool {
    let n = |c: char| s.matches(c).count();
    n('(') > n(')') || n('[') > n(']') || n('{') > n('}')
}

fn line_edit(a: &str, b: &str) -> String {
    if a == b {
        return String::new();
    }
    let (prefix, mut suffix) = common_ends(a, b);
    let mid = |s: &'_ str, suffix: usize| -> String { s.get(prefix..s.len() - suffix).unwrap_or_default().to_string() };
    while suffix > 0 && b")]}".contains(&a.as_bytes()[a.len() - suffix]) && (unbalanced(&mid(a, suffix)) || unbalanced(&mid(b, suffix))) {
        suffix -= 1;
    }
    let (old, now) = (mid(a, suffix), mid(b, suffix));
    let (old, now) = (old.trim(), now.trim());
    if old.is_empty() && now.is_empty() {
        return String::new();
    }
    format!("{old} → {now}")
}

/// Pairs a hunk that only removes a block with one that only adds it: the reason for the stop where it landed,
/// and the hunks that are only where it left.
fn moved_blocks(hunks: &[Hunk]) -> (HashMap<Key, String>, HashSet<Key>) {
    let (mut from, mut gone) = (HashMap::new(), HashSet::new());
    let text = |lines: Vec<String>| -> Vec<String> { lines.into_iter().filter(|l| !l.is_empty()).collect() };
    let mut removed_at: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, h) in hunks.iter().enumerate() {
        let (removed, added) = sides(h);
        let removed = text(removed);
        if added.is_empty() && removed.len() >= MOVED_AT_LEAST {
            removed_at.entry(removed.join("\n")).or_default().push(i);
        }
    }
    for h in hunks {
        let (removed, added) = sides(h);
        let added = text(added);
        if !removed.is_empty() || added.len() < MOVED_AT_LEAST {
            continue;
        }
        let Some(sources) = removed_at.get_mut(&added.join("\n")).filter(|s| !s.is_empty()) else { continue };
        let src = &hunks[sources.remove(0)];
        let at = if src.file == h.file { format!("line {}", src.line) } else { src.file.clone() };
        from.insert(h.key(), format!("moved from {at}, {} lines", added.len()));
        gone.insert(src.key());
    }
    (from, gone)
}

/// A hunk that changes only blank space.
fn reformatted(h: &Hunk) -> bool {
    let (removed, added) = sides(h);
    if removed.is_empty() || added.is_empty() {
        return false;
    }
    let squash = |lines: &[String]| -> String { lines.iter().flat_map(|l| l.chars()).filter(|c| !c.is_whitespace()).collect() };
    squash(&removed) == squash(&added)
}

/// The biggest hunks (each file's first before any file's second), put back in the order a person reads.
fn reading_order(hunks: &[Hunk], keep: usize, created: &HashSet<&str>) -> Vec<Draft> {
    let mut weight: HashMap<&str, i64> = HashMap::new();
    for h in hunks {
        *weight.entry(&h.file).or_default() += h.size();
    }
    let mut by_size: Vec<&Hunk> = hunks.iter().collect();
    by_size.sort_by(|a, b| b.size().cmp(&a.size()).then(a.file.cmp(&b.file)).then(a.line.cmp(&b.line)));
    let (mut chosen, mut deeper) = (vec![], vec![]);
    let mut led = HashSet::new();
    for h in by_size {
        if led.insert(h.file.as_str()) { chosen.push(h) } else { deeper.push(h) }
    }
    chosen.extend(deeper);
    chosen.truncate(keep);
    chosen.sort_by(|a, b| {
        is_test(&a.file).cmp(&is_test(&b.file)).then(weight[b.file.as_str()].cmp(&weight[a.file.as_str()])).then(a.file.cmp(&b.file)).then(a.line.cmp(&b.line))
    });
    chosen.into_iter().map(|h| Draft {
        file: h.file.clone(), line: h.line, side: if h.deleted { "old" } else { "new" }, why: why(h, created.contains(h.file.as_str())), part: String::new(),
    }).collect()
}

fn dir_segments(file: &str) -> Vec<String> {
    match file.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() => dir.split('/').map(String::from).collect(),
        _ => vec![],
    }
}

fn test_dir(dir: &str) -> bool {
    matches!(dir, "tests" | "test" | "__tests__" | "testdata")
}

/// A file the change's tests live in, by the conventions of Go, Python, JavaScript and TypeScript.
fn is_test(file: &str) -> bool {
    let (dir, base) = file.rsplit_once('/').unwrap_or((".", file));
    dir.split('/').any(test_dir)
        || base.ends_with("_test.go") || base.starts_with("test_") || base.ends_with("_test.py")
        || base.contains(".test.") || base.contains(".spec.")
}

/// Titles drafted stops after the folder just below the one every stop shares; a part bigger than a sitting
/// splits a folder deeper, and a crumb of one or two stops goes back into its parent.
fn name_parts(drafts: &mut [Draft]) {
    let mut shared: Option<Vec<String>> = None;
    for d in drafts.iter().filter(|d| !is_test(&d.file)) {
        let dir = dir_segments(&d.file);
        shared = Some(match shared {
            None => dir,
            Some(mut s) => {
                let n = s.iter().zip(&dir).take_while(|(a, b)| a == b).count();
                s.truncate(n);
                s
            }
        });
    }
    let shared = shared.unwrap_or_default();
    let under = |dir: &[String]| dir.len() >= shared.len() && dir[..shared.len()] == shared[..];
    let test: Vec<bool> = drafts.iter().map(|d| is_test(&d.file)).collect();
    let floor = |i: usize| usize::from(!test[i]);
    let rel: Vec<Vec<String>> = drafts.iter().map(|d| {
        let dir = dir_segments(&d.file);
        if under(&dir) { dir[shared.len()..].to_vec() } else { dir }
    }).collect();
    let mut depth: Vec<usize> = (0..drafts.len()).map(|i| floor(i).min(rel[i].len())).collect();
    let key = |i: usize, depth: &[usize]| {
        let k = rel[i][..depth[i]].join("/");
        if test[i] { format!("Tests\0{k}") } else { k }
    };
    let counts = |depth: &[usize]| {
        let mut count: HashMap<String, usize> = HashMap::new();
        for i in 0..drafts.len() {
            *count.entry(key(i, depth)).or_default() += 1;
        }
        count
    };
    loop {
        let count = counts(&depth);
        let mut split = false;
        for i in 0..drafts.len() {
            if count[&key(i, &depth)] > PART_STOPS && depth[i] < rel[i].len() {
                depth[i] += 1;
                split = true;
            }
        }
        if !split {
            break;
        }
    }
    loop {
        let count = counts(&depth);
        let mut merged = false;
        for i in 0..drafts.len() {
            if depth[i] > floor(i).max(1) && count[&key(i, &depth)] <= PART_CRUMB {
                depth[i] -= 1;
                merged = true;
            }
        }
        if !merged {
            break;
        }
    }
    let tests: HashSet<String> = (0..drafts.len()).filter(|&i| test[i]).map(|i| key(i, &depth)).collect();
    let mut first: HashMap<String, usize> = HashMap::new();
    for (i, d) in drafts.iter_mut().enumerate() {
        let mut at = rel[i][..depth[i]].join("/");
        if test[i] {
            at = rel[i][..depth[i]].iter().filter(|s| !test_dir(s)).cloned().collect::<Vec<_>>().join("/");
            if at.is_empty() && !shared.is_empty() && under(&dir_segments(&d.file)) {
                at = shared[shared.len() - 1].clone();
            }
        }
        d.part = match () {
            _ if test[i] && (tests.len() == 1 || at.is_empty()) => "Tests".into(),
            _ if test[i] => format!("Tests · {at}"),
            _ if !at.is_empty() => at,
            _ => shared.last().cloned().unwrap_or_else(|| "The top level".into()),
        };
        first.entry(d.part.clone()).or_insert(i);
    }
    drafts.sort_by_key(|d| first[&d.part]);
}

fn not_word(c: char) -> bool {
    !is_word(c)
}

/// The parts the description talks about first, keeping the order among the rest, and tests last.
fn order_by_description(drafts: &mut [Draft], description: &str) {
    let words: HashSet<String> = description.to_lowercase().split(not_word).filter(|w| w.len() >= 4).map(String::from).collect();
    if words.is_empty() {
        return;
    }
    let (mut score, mut first): (HashMap<String, usize>, HashMap<String, usize>) = (HashMap::new(), HashMap::new());
    for (i, d) in drafts.iter().enumerate() {
        first.entry(d.part.clone()).or_insert(i);
        let text = format!("{} {}", d.file, d.why).to_lowercase();
        let named: HashSet<&str> = text.split(not_word).filter(|w| words.contains(*w)).collect();
        *score.entry(d.part.clone()).or_default() += named.len();
    }
    drafts.sort_by(|a, b| {
        let (a, b) = (&a.part, &b.part);
        a.starts_with("Tests").cmp(&b.starts_with("Tests"))
            .then(score.get(b).copied().unwrap_or(0).cmp(&score.get(a).copied().unwrap_or(0)))
            .then(first[a].cmp(&first[b]))
    });
}

/// A stop whose added lines look like a secret goes to the front, in a part of its own.
fn look_first(drafts: &mut Vec<Draft>, hunks: &[Hunk]) {
    let at: HashMap<Key, &Hunk> = hunks.iter().map(|h| (h.key(), h)).collect();
    let (mut first, mut rest) = (vec![], vec![]);
    for mut d in std::mem::take(drafts) {
        let mut found = if secret_file(&d.file) { "a file of secrets".to_string() } else { String::new() };
        if let Some(h) = at.get(&(d.file.clone(), d.line))
            && let Some(line) = h.body.iter().find(|l| l.starts_with('+') && secret(l))
        {
            found = trim(line[1..].trim(), 48);
        }
        if found.is_empty() {
            rest.push(d);
            continue;
        }
        (d.part, d.why) = ("Look first".into(), format!("looks like a secret: {found}"));
        first.push(d);
    }
    first.extend(rest);
    *drafts = first;
}

fn trim(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_string(),
    }
}

/// What a hunk does in a reviewer's words: a new file, a function added, removed or changed, lines added to one.
fn why(h: &Hunk, created: bool) -> String {
    let ctx = h.context.trim();
    let ctx = ctx.strip_suffix('{').unwrap_or(ctx).trim();
    let at = if definition(ctx).is_some() { trim(ctx, 60) } else { String::new() };
    let lines = |n: i64| if n == 1 { "1 line".to_string() } else { format!("{n} lines") };
    let def = defined(&h.body);
    let (a, r) = (h.added, h.removed);
    if created {
        let mut out = format!("new file, {}", lines(a));
        let names = definitions(&h.body);
        if !names.is_empty() {
            out += &format!(" — defines {}", names[..names.len().min(3)].join(", "));
            if names.len() > 3 {
                out += &format!(" +{}", names.len() - 3);
            }
        }
        return out;
    }
    match () {
        _ if r == 0 && !def.is_empty() => format!("adds {def}, {}", lines(a)),
        _ if a == 0 && !def.is_empty() => format!("removes {def}, {}", lines(r)),
        _ if !def.is_empty() => format!("changes {def} (+{a} −{r})"),
        _ if r == 0 && !at.is_empty() => format!("adds {} to {at}", lines(a)),
        _ if r == 0 => format!("adds {}", lines(a)),
        _ if a == 0 && !at.is_empty() => format!("removes {} from {at}", lines(r)),
        _ if a == 0 => format!("removes {}", lines(r)),
        _ if !at.is_empty() => format!("changes {at} (+{a} −{r})"),
        _ => format!("changes {} (+{a} −{r})", lines(a.max(r))),
    }
}

/// What a hunk's first non-blank line defines (`func Load`, `method fetch`), or "".
fn defined(body: &[String]) -> String {
    for line in body {
        let text = line[1..].trim();
        if text.is_empty() || text.starts_with("//") || text.starts_with('#') || text.starts_with('@') {
            continue;
        }
        let Some((group, name)) = definition(text) else {
            return match method(text) {
                Some(m) if !KEYWORDS.contains(&m) => format!("method {m}"),
                _ => String::new(),
            };
        };
        let kind = if group.starts_with("func") && group.contains('(') { "method" } else { group.split_whitespace().next().unwrap_or(group) };
        return format!("{kind} {name}");
    }
    String::new()
}

/// Every name a hunk's lines define: types first, then what is exported, then helpers.
fn definitions(body: &[String]) -> Vec<String> {
    let mut names: Vec<String> = vec![];
    let mut rank: HashMap<String, u8> = HashMap::new();
    for line in body {
        let Some((group, name)) = definition(line[1..].trim()) else { continue };
        names.push(name.into());
        let kind = group.split_whitespace().next().unwrap_or(group);
        let r = if matches!(kind, "type" | "class" | "interface") { 0 } else if name.starts_with(|c: char| c.is_ascii_uppercase()) { 1 } else { 2 };
        rank.insert(name.into(), r);
    }
    names.sort_by_key(|n| rank[n]);
    names
}

const KEYWORDS: &[&str] = &["if", "for", "while", "switch", "catch", "return", "function", "else", "with", "do"];

// --- small regular expressions, by hand: \s and \w are ASCII ---

fn space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' ')
}

fn spaces0(s: &str) -> &str {
    s.trim_start_matches(space)
}

fn spaces1(s: &str) -> Option<&str> {
    s.starts_with(space).then(|| spaces0(s))
}

/// `[A-Za-z_$][\w$]*` at the start of `s`: the name and what follows it.
fn name(s: &str) -> Option<(&str, &str)> {
    if !s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '$') {
        return None;
    }
    let end = s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$')).unwrap_or(s.len());
    Some(s.split_at(end))
}

/// `^(?:export\s+)?(?:default\s+)?(?:async\s+)?(func(?:\s*\([^)]*\))?|def|class|function\*?|type|interface)\s+([A-Za-z_$][\w$]*)`:
/// the keyword group and the name.
fn definition(text: &str) -> Option<(&str, &str)> {
    let mut s = text;
    for word in ["export", "default", "async"] {
        if let Some(rest) = s.strip_prefix(word).and_then(spaces1) {
            s = rest;
        }
    }
    let named = |group_len: usize| -> Option<(&str, &str)> { Some((&s[..group_len], name(spaces1(&s[group_len..])?)?.0)) };
    if let Some(rest) = s.strip_prefix("func") {
        let after = spaces0(rest);
        if let Some(close) = after.strip_prefix('(').and_then(|r| r.find(')')) {
            let len = s.len() - after.len() + close + 2;
            if let Some(m) = named(len) {
                return Some(m);
            }
        }
        if let Some(m) = named(4) {
            return Some(m);
        }
    }
    for kw in ["def", "class", "function*", "function", "type", "interface"] {
        if s.starts_with(kw) && let Some(m) = named(kw.len()) {
            return Some(m);
        }
    }
    None
}

/// `^(?:(?:public|private|protected|static|async|override|readonly|get|set)\s+)*([A-Za-z_$][\w$]*)\s*(?:<[^>]*>)?\([^)]*\)\s*(?::\s*[^{]+)?\{\s*$`:
/// the name, trying the most modifiers first as a leftmost-first match does.
fn method(text: &str) -> Option<&str> {
    let mut starts = vec![text];
    'more: loop {
        let s = starts[starts.len() - 1];
        for m in ["public", "private", "protected", "static", "async", "override", "readonly", "get", "set"] {
            if let Some(rest) = s.strip_prefix(m).and_then(spaces1) {
                starts.push(rest);
                continue 'more;
            }
        }
        break;
    }
    starts.into_iter().rev().find_map(|s| {
        let (n, rest) = name(s)?;
        let mut rest = spaces0(rest);
        if let Some(g) = rest.strip_prefix('<') {
            rest = &g[g.find('>')? + 1..];
        }
        let args = rest.strip_prefix('(')?;
        let rest = spaces0(&args[args.find(')')? + 1..]);
        let rest = match rest.strip_prefix(':') {
            Some(typed) => {
                let brace = typed.find('{').filter(|&b| b > 0)?;
                &typed[brace..]
            }
            None => rest,
        };
        spaces0(rest.strip_prefix('{')?).is_empty().then_some(n)
    })
}

/// A character as (?i) compares it to an ASCII letter.
fn fold(c: char) -> char {
    match c {
        '\u{212A}' => 'k',
        '\u{17F}' => 's',
        _ => c.to_ascii_lowercase(),
    }
}

/// The lowercase literal `lit` at `at`, case aside: where it ends.
fn lit(c: &[char], at: usize, lit: &str) -> Option<usize> {
    let mut i = at;
    for l in lit.chars() {
        if fold(*c.get(i)?) != l {
            return None;
        }
        i += 1;
    }
    Some(i)
}

/// How many characters from `at` are in the class.
fn run(c: &[char], at: usize, class: impl Fn(char) -> bool) -> usize {
    c.get(at..).map_or(0, |s| s.iter().take_while(|&&x| class(fold(x))).count())
}

fn alnum(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit()
}

/// A line that looks like a credential (a key, a token, a password assigned, a private key block).
fn secret(line: &str) -> bool {
    let c: Vec<char> = line.chars().collect();
    let at = |i: usize| -> bool {
        if let Some(j) = lit(&c, i, "-----begin ") {
            let n = run(&c, j, |x| x.is_ascii_lowercase() || x == ' ');
            if (j..=j + n).any(|k| lit(&c, k, "private key-----").is_some()) {
                return true;
            }
        }
        if lit(&c, i, "akia").is_some_and(|j| run(&c, j, alnum) >= 16) {
            return true;
        }
        if let Some(j) = lit(&c, i, "gh") && c.get(j).is_some_and(|&x| "pousr".contains(fold(x))) && lit(&c, j + 1, "_").is_some() && run(&c, j + 2, alnum) >= 20 {
            return true;
        }
        if let Some(j) = lit(&c, i, "xox") && c.get(j).is_some_and(|&x| "baprs".contains(fold(x))) && lit(&c, j + 1, "-").is_some() && run(&c, j + 2, |x| alnum(x) || x == '-') >= 10 {
            return true;
        }
        let sep = |j: usize| if c.get(j).is_some_and(|&x| x == '_' || x == '-') { j + 1 } else { j };
        let word = lit(&c, i, "api").and_then(|j| lit(&c, sep(j), "key"))
            .or_else(|| lit(&c, i, "secret"))
            .or_else(|| lit(&c, i, "token"))
            .or_else(|| lit(&c, i, "passw").and_then(|j| lit(&c, j, "ord").or_else(|| lit(&c, j, "d"))))
            .or_else(|| lit(&c, i, "private").and_then(|j| lit(&c, sep(j), "key")));
        let Some(mut j) = word else { return false };
        j += run(&c, j, space);
        if !c.get(j).is_some_and(|&x| x == ':' || x == '=') {
            return false;
        }
        j += 1;
        j += run(&c, j, space);
        if c.get(j).is_some_and(|&x| x == '\'' || x == '"') {
            j += 1;
        }
        run(&c, j, |x| alnum(x) || "/+_-".contains(x)) >= 12
    };
    (0..c.len()).any(at)
}

/// A secret file: `.env`, `.env.*`, `id_rsa`, `id_ed25519`, or a `.pem`, `.key` or `.p12`, case aside.
fn secret_file(file: &str) -> bool {
    let lower: String = file.chars().map(fold).collect();
    let starts = std::iter::once(0).chain(lower.match_indices('/').map(|(i, _)| i + 1));
    starts.into_iter().any(|s| {
        let t = &lower[s..];
        !t.contains('\n')
            && (t == ".env" || t.starts_with(".env.") || t == "id_rsa" || t == "id_ed25519" || t.ends_with(".pem") || t.ends_with(".key") || t.ends_with(".p12"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_read_as_go_reads_them() {
        assert_eq!(definition("func (r *Review) Hunks() ([]Hunk, error) {"), Some(("func (r *Review)", "Hunks")));
        assert_eq!(definition("export async function load(x) {"), Some(("function", "load")));
        assert_eq!(definition("default x"), None);
        assert_eq!(definition("function* gen() {"), Some(("function*", "gen")));
        assert_eq!(method("async fetchUser(id: string): Promise<User> {"), Some("fetchUser"));
        assert_eq!(method("async (x) {"), Some("async"));
        assert_eq!(method("if (x) {"), Some("if"));
        assert_eq!(method("foo(a, b);"), None);
        assert_eq!(method("get x(): {"), Some("x"));
        assert_eq!(method("get x():{"), None);
        assert_eq!(defined(&["+// doc".into(), "+func Load() {".into()]), "func Load");
    }

    #[test]
    fn secrets_look_as_go_says_they_do() {
        assert!(secret("+API_KEY = 'abcdefghijkl1234'"));
        assert!(secret("-----BEGIN RSA PRIVATE KEY-----"));
        assert!(secret("x ghp_abcdefghijklmnopqrstuvwxyz"));
        assert!(!secret("token: short"));
        assert!(secret_file("config/.env.local") && secret_file("a/b.PEM") && secret_file("id_rsa"));
        assert!(!secret_file("src/env.go") && !secret_file("a/x.envy"));
    }

    #[test]
    fn edits_and_paths() {
        assert_eq!(line_edit("tx := db.Begin()", "tx := db.BeginTx(ctx, nil)"), "Begin() → BeginTx(ctx, nil)");
        assert_eq!(unquote(r#""b/caf\303\251.txt""#), "b/café.txt");
        assert_eq!(header("@@ -3,0 +4,2 @@ func x() {"), Some((0, 4, 2, " func x() {")));
        assert_eq!(header("@@ -3 +4 @@"), Some((1, 4, 1, "")));
        assert_eq!(trim("abcdef", 3), "abc…");
        assert!(is_test("pkg/a_test.go") && is_test("tests/x.rs") && !is_test("src/a.go"));
    }
}
