//! mallee design: designs kept like notes. A repository's are in its git folder
//! (`<git-common-dir>/mallee-designs/`, shared by its worktrees, nothing new in git status).
//!
//! A design is a `.mled` file: plain HTML and CSS that agents read and edit. A short header comment lists
//! its frames, each the element with `data-frame` of that name; colours and spacing are CSS variables:
//!
//! ```text
//! <!--
//! home      1440x900 at 0,0
//! settings  1440x900 at 1540,0
//! -->
//! <style>:root { --ink: #eee; --gap: 16px } .card { padding: var(--gap) }</style>
//! <section data-frame="home"><h1 class="title">Welcome</h1></section>
//! <section data-frame="settings">…</section>
//! ```
//!
//! SQLite (`designs.db`) keeps every version, comments and a search index; the file beside it is what
//! agents edit, and one changed outside mallee is taken in as a new version by "file" when the designs are
//! next opened. A write made from an older version than the design's is refused. A comment anchors to an
//! element by a mark mallee adds only to commented elements (`data-c="c7"`); when that element is gone the
//! comment stays on its frame, detached.
//!
//! A design named `systems/…` or `databases/…` is a diagram: a system's parts, or a database's tables, drawn as
//! any design. It may carry its source, `<script type="text/mermaid">` or `<script type="text/sql">`, to copy.
use crate::notes::{checked, database, hash, now, place, take_in};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Design {
    pub slug: String,
    pub html: String,
    pub version: i64,
    /// who wrote this version: you, an agent's name, or "file" for an edit made outside mallee
    pub by: String,
    pub at: i64,
}

/// A frame as the header lists it: its name, size and place on the canvas.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Frame {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub x: i64,
    pub y: i64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Comment {
    pub id: i64,
    pub slug: String,
    pub frame: String,
    /// the `data-c` mark of the element it is on
    pub mark: String,
    pub text: String,
    pub by: String,
    pub at: i64,
    /// its element is gone from the design: it stays on its frame
    pub detached: bool,
}

/// What a design draws, as its name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Canvas,
    System,
    Database,
}

/// A design's kind, and its name without the folder that says so.
pub fn kind(slug: &str) -> (Kind, &str) {
    match slug.split_once('/') {
        Some(("systems", name)) => (Kind::System, name),
        Some(("databases", name)) => (Kind::Database, name),
        _ => (Kind::Canvas, slug),
    }
}

/// The source a diagram carries: what it is written in (Mermaid, SQL), and its text.
pub fn source(html: &str) -> Option<(&'static str, String)> {
    tags(html).iter().find_map(|t| {
        let tag = &html[t.start..t.end];
        let what = match attr(tag, "type")?.to_ascii_lowercase().as_str() {
            "text/mermaid" => "Mermaid",
            "text/sql" => "SQL",
            _ => return None,
        };
        let text = &html[t.end..];
        let end = text.to_ascii_lowercase().find("</script").unwrap_or(text.len());
        tag[1..].get(..6).filter(|n| n.eq_ignore_ascii_case("script")).map(|_| (what, format!("{}\n", text[..end].trim())))
    })
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS designs(slug TEXT PRIMARY KEY, html TEXT NOT NULL, version INTEGER NOT NULL, by TEXT NOT NULL,
  at INTEGER NOT NULL, file_hash TEXT NOT NULL, deleted INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS history(slug TEXT NOT NULL, version INTEGER NOT NULL, html TEXT NOT NULL, by TEXT NOT NULL,
  at INTEGER NOT NULL, file_hash TEXT NOT NULL, PRIMARY KEY(slug, version));
CREATE TABLE IF NOT EXISTS comments(id INTEGER PRIMARY KEY, slug TEXT NOT NULL, frame TEXT NOT NULL, mark TEXT NOT NULL,
  text TEXT NOT NULL, by TEXT NOT NULL, at INTEGER NOT NULL, resolved INTEGER NOT NULL DEFAULT 0);
CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(slug UNINDEXED, html);
";

/// The frames a design's header lists (none when it has no header).
pub fn frames(html: &str) -> Result<Vec<Frame>, String> {
    let Some((head, _)) = html.trim_start().strip_prefix("<!--").and_then(|r| r.split_once("-->")) else { return Ok(vec![]) };
    head.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| {
        let bad = || format!("{l:?} is no frame: <name> <width>x<height> at <x>,<y>");
        let w: Vec<&str> = l.split_whitespace().collect();
        let [name, size, "at", place] = w[..] else { return Err(bad()) };
        let (width, height) = size.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).ok_or_else(bad)?;
        let (x, y) = place.split_once(',').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).ok_or_else(bad)?;
        Ok(Frame { name: name.into(), width, height, x, y })
    }).collect()
}

/// An element's start tag: where it is in the text, and how many elements it is inside.
struct Tag {
    start: usize,
    /// just after its name: where a mark goes
    name_end: usize,
    end: usize,
    depth: usize,
}

/// Every element's start tag, in order. Comments, doctype and the text of style and script are skipped.
// ponytail: closes by end tags, and an open <p> or <li> as a browser does (the rest of its implied ends are not
// read: an unclosed <td> or <option> nests what follows it); a real parser if agents write such HTML
fn tags(html: &str) -> Vec<Tag> {
    // a start tag of these closes an open <p>, as in a browser
    const CLOSE_P: [&str; 31] = ["address", "article", "aside", "blockquote", "details", "dialog", "div", "dl", "fieldset", "figcaption", "figure", "footer",
        "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr", "main", "menu", "nav", "ol", "p", "pre", "section", "table", "ul"];
    const VOID: [&str; 14] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
    // their insides are text, or (a template's) a fragment of their own, no element of the page
    const RAW: [&str; 5] = ["script", "style", "template", "textarea", "title"];
    let lower = html.to_ascii_lowercase();
    let after = |from: usize, s: &str| lower[from..].find(s).map_or(html.len(), |e| from + e + s.len());
    let name_at = |from: usize| lower[from..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>();
    let (mut out, mut open, mut i) = (Vec::new(), Vec::<String>::new(), 0);
    while let Some(o) = lower[i..].find('<') {
        let s = i + o;
        let rest = &lower[s..];
        if rest.starts_with("<!--") { i = after(s, "-->"); continue; }
        if rest.starts_with("<!") || rest.starts_with("<?") { i = after(s, ">"); continue; }
        if rest.starts_with("</") {
            let name = name_at(s + 2);
            let at = open.iter().rposition(|n| *n == name);
            // a </p> with no <p> open is an empty <p> to a browser: kept in its place as this end tag, which is
            // named /p, so it is never taken for the element a browser shows there
            if name == "p" && at.is_none_or(|p| open.iter().rposition(|n| n == "button").is_some_and(|b| b > p)) {
                out.push(Tag { start: s, name_end: s + 3, end: after(s, ">"), depth: open.len() });
            }
            if let Some(k) = at { open.truncate(k); }
            i = after(s, ">");
            continue;
        }
        let name = name_at(s + 1);
        if name.is_empty() { i = s + 1; continue; }
        let last = |open: &[String], n: &str| open.iter().rposition(|o| o == n);
        if let Some(p) = last(&open, "p").filter(|&p| CLOSE_P.contains(&name.as_str()) && last(&open, "button").is_none_or(|b| b < p)) { open.truncate(p); }
        if let Some(li) = last(&open, "li").filter(|&li| name == "li" && last(&open, "ul").max(last(&open, "ol")).max(last(&open, "menu")).is_none_or(|l| l < li)) { open.truncate(li); }
        // the start tag ends at the first > outside quotes
        let (from, mut quote) = (s + 1 + name.len(), None);
        let close = lower[from..].bytes().position(|c| match (quote, c) {
            (Some(q), _) => { if c == q { quote = None; } false }
            (None, b'"' | b'\'') => { quote = Some(c); false }
            (None, c) => c == b'>',
        });
        // a start tag never closed is no element: the text ends inside it
        let Some(k) = close else { break };
        let end = from + k + 1;
        out.push(Tag { start: s, name_end: from, end, depth: open.len() });
        i = end;
        if RAW.contains(&name.as_str()) {
            // to its end tag: </style itself, not </stylesheet
            let mut j = end;
            while { j = after(j, &format!("</{name}")); j < html.len() && (lower.as_bytes()[j].is_ascii_alphanumeric() || lower.as_bytes()[j] == b'-') } {}
            i = after(j, ">");
        }
        else if !VOID.contains(&name.as_str()) && !html[..end].ends_with("/>") { open.push(name); }
    }
    out
}

/// A start tag's attributes in order: each one's name, its value (quoted or not), and the two as written.
fn attrs(tag: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    let mut rest = tag.trim_start_matches('<').trim_start_matches(|c: char| !c.is_whitespace() && !matches!(c, '>' | '/'));
    std::iter::from_fn(move || {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() || rest.starts_with('>') { return None; }
        let from = rest;
        let (key, after) = rest.split_at(rest.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/')).unwrap_or(rest.len()));
        let (value, next) = match after.trim_start().strip_prefix('=').map(str::trim_start) {
            Some(v) if v.starts_with(['"', '\'']) => {
                let e = v[1..].find(&v[..1]).map_or(v.len(), |e| e + 1);
                (&v[1..e], &v[(e + 1).min(v.len())..])
            }
            Some(v) => v.split_at(v.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(v.len())),
            None => ("", after),
        };
        // a = with no name before it is no attribute's: passed over
        rest = if next.len() == from.len() { &from[from.chars().next().map_or(0, char::len_utf8)..] } else { next };
        Some((key, value, &from[..from.len() - next.len()]))
    })
}

/// An attribute's value in a start tag, quoted or not.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    attrs(tag).find(|(key, ..)| key.eq_ignore_ascii_case(name)).map(|(_, value, _)| value)
}

/// The element at `path` in a frame: the frame's element itself for none, else child by child, each its
/// place among its parent's elements (0 the first).
fn element<'t>(tags: &'t [Tag], html: &str, frame: &str, path: &[usize]) -> Option<&'t Tag> {
    let mut at = tags.iter().position(|t| attr(&html[t.start..t.end], "data-frame") == Some(frame))?;
    for &k in path {
        let d = tags[at].depth;
        at = (at + 1..tags.len()).take_while(|&j| tags[j].depth > d).filter(|&j| tags[j].depth == d + 1).nth(k)?;
    }
    tags.get(at)
}

/// The name of the element at `path` in a frame (as `element` finds it), lower case.
pub fn element_name(html: &str, frame: &str, path: &[usize]) -> Option<String> {
    let all = tags(html);
    let t = element(&all, html, frame, path)?;
    Some(html[t.start + 1..t.name_end].to_ascii_lowercase())
}

/// Whether the .mled reads the elements on the way to `path` as a browser did (`names`, step by step, lower
/// case): a browser adds some the text may not have, as a table's <tbody>, and the way then leads elsewhere.
pub fn same_way(html: &str, frame: &str, path: &[usize], names: &[Option<String>]) -> Result<(), String> {
    let ours: Vec<Option<String>> = (1..=path.len()).map(|k| element_name(html, frame, &path[..k])).collect();
    if ours == names { return Ok(()); }
    Err("that element could not be found in the .mled as written (a browser adds some, as a table's <tbody>): pick the element around it".into())
}

/// Where the element `all[i]` ends: after its end tag, else where the next element not inside it starts.
fn end_of(all: &[Tag], html: &str, lower: &str, i: usize) -> usize {
    let t = &all[i];
    let next = all[i + 1..].iter().find(|u| u.depth <= t.depth).map_or(html.len(), |u| u.start);
    let name = format!("</{}", &lower[t.start + 1..t.name_end]);
    lower[t.end..next].rfind(&name).and_then(|k| lower[t.end + k..next].find('>').map(|e| t.end + k + e + 1)).unwrap_or(next)
}

/// The element at `path` in a frame as HTML to paste anywhere: with the design's styles around it, in their
/// order, and nothing that would run there (scripts, templates, on… handlers, javascript: addresses), nor
/// mallee's comment marks. As the canvas in the browser copies it.
pub fn element_html(html: &str, frame: &str, path: &[usize]) -> Option<String> {
    let (all, lower) = (tags(html), html.to_ascii_lowercase());
    let start = element(&all, html, frame, path)?.start;
    let i = all.iter().position(|t| t.start == start)?;
    let end = end_of(&all, html, &lower, i);
    let name = |t: &Tag| &lower[t.start + 1..t.name_end];
    let clean = |from: usize, to: usize| {
        let (mut out, mut at) = (String::new(), from);
        for (k, t) in all.iter().enumerate().filter(|(_, t)| t.start >= from && t.start < to) {
            // inside something left out
            if t.start < at { continue; }
            out.push_str(&html[at..t.start]);
            if matches!(name(t), "script" | "template") { at = end_of(&all, html, &lower, k).min(to); continue; }
            let tag = &html[t.start..t.end];
            out.push_str(&html[t.start..t.name_end]);
            for (key, value, written) in attrs(tag) {
                let key = key.to_ascii_lowercase();
                let to: String = decoded(value).chars().filter(|c| !c.is_whitespace() && !c.is_control()).take(11).collect();
                if matches!(key.as_str(), "data-c" | "srcdoc") || key.starts_with("on") || to.eq_ignore_ascii_case("javascript:") { continue; }
                out.push(' ');
                out.push_str(written);
            }
            out.push_str(if tag.ends_with("/>") { "/>" } else { ">" });
            at = t.end;
        }
        out + &html[at.min(to)..to]
    };
    let styles = |after: bool| all.iter().enumerate().filter(|(_, t)| if after { t.start >= end } else { t.start < start })
        .filter(|(_, t)| name(t) == "style" || name(t) == "link" && attr(&html[t.start..t.end], "rel").is_some_and(|r| r.split_whitespace().any(|w| w.eq_ignore_ascii_case("stylesheet"))))
        .map(|(k, t)| clean(t.start, if name(t) == "link" { t.end } else { end_of(&all, html, &lower, k) }) + "\n").collect::<String>();
    Some(format!("{}{}\n{}", styles(false), clean(start, end), styles(true)))
}

/// The comment marks a design's elements carry.
fn marks(html: &str) -> Vec<String> {
    tags(html).iter().filter_map(|t| attr(&html[t.start..t.end], "data-c").map(str::to_string)).collect()
}

/// Each comment mark a design's elements carry, with the frame it is in (none outside every frame).
fn framed_marks(html: &str) -> Vec<(String, String)> {
    let (mut inside, mut out) = (Vec::<(usize, String)>::new(), vec![]);
    for t in tags(html) {
        let tag = &html[t.start..t.end];
        inside.retain(|(d, _)| *d < t.depth);
        if let Some(f) = attr(tag, "data-frame") { inside.push((t.depth, f.to_string())); }
        if let Some(m) = attr(tag, "data-c") { out.push((inside.last().map(|f| f.1.clone()).unwrap_or_default(), m.to_string())); }
    }
    out
}

/// Around a named character reference not decoded here, kept as written: to a browser it is one or two
/// characters, not ASCII, or (a name HTML does not have, as in AT&T;) itself.
const REF: char = '\u{e000}';
const FER: char = '\u{e001}';

/// Text as a browser reads it from HTML: its character references decoded (the usual named ones, and numbers;
/// another name kept between REF and FER).
fn decoded(raw: &str) -> String {
    let (mut out, mut rest) = (String::new(), raw);
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(40).find(|&(_, c)| c == ';').map(|(k, _)| k);
        let c = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''), "nbsp" => Some('\u{a0}'),
            n => n.strip_prefix("#x").or_else(|| n.strip_prefix("#X")).and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok())).and_then(char::from_u32)
,
        });
        match (c, end) {
            (Some(c), Some(e)) => { out.push(c); rest = &rest[e + 1..]; }
            (None, Some(e)) if e > 1 && rest[1..e].chars().all(|c| c.is_ascii_alphanumeric()) => {
                out.extend([REF].into_iter().chain(rest[..=e].chars()).chain([FER]));
                rest = &rest[e + 1..];
            }
            _ => { out.push('&'); rest = &rest[1..]; }
        }
    }
    out + rest
}

/// Whether text read from the .mled (decoded) is what a browser showed: a reference kept between REF and
/// FER is itself, or one or two characters that are not ASCII.
fn shows(ours: &[char], seen: &[char]) -> bool {
    match ours.split_first() {
        None => seen.is_empty(),
        Some((&REF, rest)) => {
            let k = rest.iter().position(|&c| c == FER).unwrap_or(rest.len());
            let (name, after) = (&rest[..k], rest.get(k + 1..).unwrap_or_default());
            (seen.starts_with(name) && shows(after, &seen[name.len()..]))
                || (1..=2).any(|n| seen.len() >= n && seen[..n].iter().all(|c| !c.is_ascii()) && shows(after, &seen[n..]))
        }
        Some((c, rest)) => seen.first() == Some(c) && shows(rest, &seen[1..]),
    }
}

/// Text's words, as HTML collapses its whitespace (a no-break space is no whitespace).
fn words(text: &str) -> String {
    text.split([' ', '\t', '\n', '\r', '\x0c']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The frames lines written to a design are in: each line counted where it is in one frame alone (a
/// `</div>` that is in every frame says nothing).
pub fn frames_of(html: &str, lines: &[String]) -> Vec<String> {
    let all = tags(html);
    // each frame's element: from its start tag to its end tag (else to the next element not inside it)
    let lower = html.to_ascii_lowercase();
    let spans: Vec<(&str, usize, usize)> = all.iter().enumerate().filter_map(|(i, t)| {
        let name = attr(&html[t.start..t.end], "data-frame")?;
        let next = all[i + 1..].iter().find(|u| u.depth <= t.depth).map_or(html.len(), |u| u.start);
        let close = lower[t.start..next].rfind(&format!("</{}", &lower[t.start + 1..t.name_end])).map_or(next, |k| t.start + k);
        Some((name, t.start, close))
    }).collect();
    let mut out: Vec<String> = vec![];
    for l in lines {
        let mut at: Vec<&str> = html.match_indices(l.as_str()).filter_map(|(i, _)| spans.iter().find(|s| s.1 <= i && i < s.2).map(|s| s.0)).collect();
        at.dedup();
        if let [one] = at[..] && !out.iter().any(|o| o == one) { out.push(one.into()); }
    }
    out
}

/// An agent editing a design: its thread, the frames it wrote to, when it last did.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Editor {
    pub agent: String,
    pub thread: String,
    pub frames: Vec<String>,
    pub at: i64,
}

/// Who is editing a design now, read from the threads had in `folders` (the repository's): each agent that edited its .mled in
/// the last five minutes, and the frames what it wrote is in (none: only its styles or header).
pub fn editing(slug: &str, html: &str, folders: &[String]) -> Vec<Editor> {
    let (since, tail) = (now() - 300, format!("mallee-designs/{slug}.mled"));
    let mut out = vec![];
    for c in mallee_threads::list_all(folders).into_iter().filter(|c| c.active >= since) {
        let turns = mallee_threads::read(&c);
        let at = |t: &mallee_threads::Turn| mallee_threads::seconds(&t.at).unwrap_or(0);
        // edits that went through (not refused, failed or stopped)
        let mine: Vec<_> = turns.iter().filter(|t| t.kind == "tool" && !t.name.eq_ignore_ascii_case("read") && at(t) >= since
            && !matches!(t.status.as_str(), "error" | "rejected" | "interrupted")
            && (t.file.ends_with(&tail) || t.files.iter().any(|f| f.ends_with(&tail)))).collect();
        let Some(last) = mine.last() else { continue };
        // a patch to several files: its lines may be another file's, so they place it on no frame
        let lines: Vec<String> = mine.iter().filter(|t| t.file.ends_with(&tail)).flat_map(|t| t.wrote.iter().cloned()).collect();
        out.push(Editor { agent: c.agent.into(), thread: mallee_threads::thread::id_of(&c), frames: frames_of(html, &lines), at: at(last) });
    }
    out
}

/// The repository's designs folder (in its git folder), else None outside git.
pub fn repo_dir_in(dir: &Path) -> Option<PathBuf> {
    crate::notes::repo_dir_in(dir)?.parent().map(|g| g.join("mallee-designs"))
}

pub struct Designs {
    dir: PathBuf,
    db: Connection,
}

impl Designs {
    /// The designs in `dir`, files changed outside mallee taken in first.
    pub fn open(dir: &Path) -> Result<Self, String> {
        let db = database(dir, "designs.db")?;
        db.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        let mut designs = Designs { dir: dir.to_path_buf(), db };
        designs.take_in()?;
        Ok(designs)
    }

    /// The design's .mled file, the one agents edit.
    pub fn file(&self, slug: &str) -> PathBuf {
        self.dir.join(format!("{slug}.mled"))
    }

    fn take_in(&mut self) -> Result<(), String> {
        take_in(&mut self.db, &self.dir, "designs", ".mled", |tx, slug, html| {
            save(tx, &self.dir, slug, html, "file", None)?;
            Ok(())
        })
    }

    /// A design written (made, or its next version): from `base` when given, refused if it has moved on
    /// since. Its header must list frames the body has.
    pub fn write(&mut self, slug: &str, html: String, by: &str, base: Option<i64>) -> Result<Design, String> {
        checked(slug)?;
        // an edit to the file since this was opened is a version to be measured against, not overwritten
        self.take_in()?;
        let all = tags(&html);
        for f in frames(&html)? {
            if element(&all, &html, &f.name, &[]).is_none() {
                return Err(format!("frame {} is in the header but no element has data-frame=\"{}\"", f.name, f.name));
            }
        }
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let d = save(&tx, &self.dir, slug, html, by, base)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(d)
    }

    pub fn read(&self, slug: &str) -> Result<Option<Design>, String> {
        get(&self.db, slug)
    }

    /// The designs, the last written first.
    pub fn list(&self) -> Result<Vec<Design>, String> {
        let mut q = self.db.prepare("SELECT slug FROM designs WHERE deleted = 0 ORDER BY at DESC, slug").map_err(|e| e.to_string())?;
        let slugs: Vec<String> = q.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?.flatten().collect();
        slugs.iter().filter_map(|s| get(&self.db, s).transpose()).collect()
    }

    /// The designs whose text says every word (any case, a word's start), the best first.
    pub fn search(&self, words: &[String]) -> Result<Vec<Design>, String> {
        let q: Vec<String> = words.iter().map(|w| format!("\"{}\"*", w.replace('"', "\"\""))).collect();
        if q.is_empty() { return Ok(vec![]); }
        let mut st = self.db.prepare("SELECT slug FROM search WHERE search MATCH ?1 ORDER BY rank LIMIT 50").map_err(|e| e.to_string())?;
        let slugs: Vec<String> = st.query_map([q.join(" ")], |r| r.get(0)).map_err(|e| e.to_string())?.flatten().collect();
        slugs.iter().filter_map(|s| get(&self.db, s).transpose()).collect()
    }

    /// Each version of a design: its number, who wrote it and when. The last first.
    pub fn history(&self, slug: &str) -> Result<Vec<(i64, String, i64)>, String> {
        let mut q = self.db.prepare("SELECT version, by, at FROM history WHERE slug = ?1 ORDER BY version DESC").map_err(|e| e.to_string())?;
        let rows = q.query_map([slug], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    /// One version as it was.
    pub fn version(&self, slug: &str, version: i64) -> Result<Option<Design>, String> {
        self.db.query_row("SELECT slug, html, version, by, at FROM history WHERE slug = ?1 AND version = ?2", params![slug, version],
            |r| Ok(Design { slug: r.get(0)?, html: r.get(1)?, version: r.get(2)?, by: r.get(3)?, at: r.get(4)? })).optional().map_err(|e| e.to_string())
    }

    /// A comment on an element of a frame (`path` as `element` reads it), made from version `base`: refused
    /// if the design has moved on, since the path may point elsewhere now. The element is given a mark the
    /// first time (a new version by `by`); a later comment on it shares the mark.
    pub fn comment(&mut self, slug: &str, frame: &str, path: &[usize], text: &str, by: &str, base: i64) -> Result<i64, String> {
        self.take_in()?;
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let d = get(&tx, slug)?.ok_or_else(|| format!("no design {slug}"))?;
        if d.version != base { return Err(format!("{slug} is at version {} now, not {base}: look again, then comment", d.version)); }
        let all = tags(&d.html);
        let el = element(&all, &d.html, frame, path).ok_or_else(|| format!("{slug} has no element at {path:?} in frame {frame}"))?;
        if d.html[el.start..].starts_with("</") { return Err(format!("{slug} has no element at {path:?} in frame {frame}")); }
        let has = attr(&d.html[el.start..el.end], "data-c").map(str::to_string);
        tx.execute("INSERT INTO comments(slug, frame, mark, text, by, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![slug, frame, has.clone().unwrap_or_default(), text, by, now()]).map_err(|e| e.to_string())?;
        let id = tx.last_insert_rowid();
        if has.is_none() {
            // c<its id>, unless the file already has that mark (one written by hand, or copied)
            let taken = marks(&d.html);
            let mark = (id..).map(|n| format!("c{n}")).find(|m| !taken.contains(m)).unwrap_or_default();
            tx.execute("UPDATE comments SET mark = ?1 WHERE id = ?2", params![mark, id]).map_err(|e| e.to_string())?;
            let html = format!("{} data-c=\"{mark}\"{}", &d.html[..el.name_end], &d.html[el.name_end..]);
            save(&tx, &self.dir, slug, html, by, Some(base))?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(id)
    }

    /// An answer to open comment `id` of `slug`: a comment on the same element, so in its thread (the
    /// comments sharing a mark). The design is not touched; a detached thread can still be answered.
    /// An element's text set to `text`, made from version `base` (refused if the design has moved on). Only
    /// an element that holds text alone: one holding elements, or a comment, is edited in the file. The
    /// whitespace around its text is kept.
    #[allow(clippy::too_many_arguments)]
    pub fn set_text(&mut self, slug: &str, frame: &str, path: &[usize], seen: &str, text: &str, by: &str, base: i64) -> Result<Design, String> {
        self.take_in()?;
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let d = get(&tx, slug)?.ok_or_else(|| format!("{slug}: no such design"))?;
        if d.version != base { return Err(format!("{slug} is at version {} now, not {base}: look again, then edit", d.version)); }
        let all = tags(&d.html);
        let el = element(&all, &d.html, frame, path).ok_or_else(|| format!("{slug} has no element at {path:?} in frame {frame}"))?;
        let (from, name) = (el.end, &d.html[el.start + 1..el.name_end]);
        // to the first < that starts markup (a < before a space is text)
        let b = d.html.as_bytes();
        let to = (from..b.len()).find(|&k| b[k] == b'<' && b.get(k + 1).is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?'))).unwrap_or(b.len());
        if !d.html[to..].get(..name.len() + 2).is_some_and(|s| s.eq_ignore_ascii_case(&format!("</{name}"))) {
            return Err(format!("<{name}> holds more than text: only text alone is edited here, the rest in its .mled"));
        }
        let old = &d.html[from..to];
        // the element the browser showed may not be the one the .mled has there (HTML the parser here reads otherwise)
        let (ours, theirs) = (words(&decoded(old)), words(seen));
        if !shows(&ours.chars().collect::<Vec<_>>(), &theirs.chars().collect::<Vec<_>>()) { return Err(format!("<{name}> there reads differently in the .mled than on the canvas: edit it in the file")); }
        let new = text.trim_matches([' ', '\t', '\n', '\r', '\x0c']).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        if old.trim_matches([' ', '\t', '\n', '\r', '\x0c']) == new { return Ok(d); }
        // its text alone replaced: start..end, inside the whitespace around it (all whitespace: kept before it)
        const WS: [char; 5] = [' ', '\t', '\n', '\r', '\x0c'];
        let start = to - old.trim_start_matches(WS).len();
        let end = (from + old.trim_end_matches(WS).len()).max(start);
        let html = format!("{}{new}{}", &d.html[..start], &d.html[end..]);
        let d = save(&tx, &self.dir, slug, html, by, Some(base))?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(d)
    }

    /// A new frame, empty, at `f`'s size and place: a line in the header (one made if there is none) and its
    /// element at the end. Made from version `base`; its name one word, not taken.
    pub fn add_frame(&mut self, slug: &str, f: &Frame, by: &str, base: i64) -> Result<Design, String> {
        if f.name.is_empty() || !f.name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) {
            return Err("a frame's name is one word: letters, digits, - and _".into());
        }
        if f.width == 0 || f.height == 0 { return Err("a frame is at least 1 × 1".into()); }
        self.take_in()?;
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
        let d = get(&tx, slug)?.ok_or_else(|| format!("{slug}: no such design"))?;
        if d.version != base { return Err(format!("{slug} is at version {} now, not {base}: look again, then add it", d.version)); }
        if frames(&d.html)?.iter().any(|g| g.name == f.name) || element(&tags(&d.html), &d.html, &f.name, &[]).is_some() {
            return Err(format!("{slug} has a frame {} already", f.name));
        }
        let line = format!("{} {}x{} at {},{}", f.name, f.width, f.height, f.x, f.y);
        let lead = d.html.len() - d.html.trim_start().len();
        // as frames reads the header: the comment the text starts with
        let html = match d.html[lead..].strip_prefix("<!--").and_then(|r| r.find("-->")).map(|k| lead + 4 + k) {
            // on a line of its own, before the comment's end
            Some(end) => format!("{}{}{line}\n{}", &d.html[..end], if d.html[..end].ends_with('\n') { "" } else { "\n" }, &d.html[end..]),
            None => format!("<!--\n{line}\n-->\n{}", d.html),
        };
        let html = format!("{}\n<section data-frame=\"{}\"></section>\n", html.trim_end(), f.name);
        let d = save(&tx, &self.dir, slug, html, by, Some(base))?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(d)
    }

    pub fn reply(&mut self, slug: &str, id: i64, text: &str, by: &str) -> Result<i64, String> {
        // one statement: a comment resolved, or a design taken away, meanwhile is not answered
        let n = self.db.execute("INSERT INTO comments(slug, frame, mark, text, by, at) SELECT slug, frame, mark, ?3, ?4, ?5 FROM comments
            WHERE id = ?1 AND slug = ?2 AND resolved = 0 AND EXISTS(SELECT 1 FROM designs WHERE slug = ?2 AND deleted = 0)", params![id, slug, text, by, now()]).map_err(|e| e.to_string())?;
        if n == 0 { return Err(format!("{slug} has no open comment {id}: mallee design comments {slug}")); }
        Ok(self.db.last_insert_rowid())
    }

    pub fn resolve(&mut self, id: i64) -> Result<(), String> {
        let n = self.db.execute("UPDATE comments SET resolved = 1 WHERE id = ?1 AND resolved = 0", [id]).map_err(|e| e.to_string())?;
        if n == 0 { Err(format!("no open comment {id}")) } else { Ok(()) }
    }

    /// The comments not resolved, on one design or on all; each detached when its element is gone.
    pub fn comments(&self, slug: Option<&str>) -> Result<Vec<Comment>, String> {
        let mut q = self.db.prepare("SELECT id, slug, frame, mark, text, by, at FROM comments WHERE resolved = 0 AND (?1 IS NULL OR slug = ?1) ORDER BY id").map_err(|e| e.to_string())?;
        let rows = q.query_map([slug], |r| Ok(Comment { id: r.get(0)?, slug: r.get(1)?, frame: r.get(2)?, mark: r.get(3)?, text: r.get(4)?, by: r.get(5)?, at: r.get(6)?, detached: false }))
            .map_err(|e| e.to_string())?;
        let mut out: Vec<Comment> = rows.flatten().collect();
        // on its frame: a mark copied to another frame does not keep it attached
        let mut seen: Vec<(String, Vec<(String, String)>)> = vec![];
        for c in &mut out {
            if !seen.iter().any(|(s, _)| *s == c.slug) { seen.push((c.slug.clone(), get(&self.db, &c.slug)?.map(|d| framed_marks(&d.html)).unwrap_or_default())); }
            c.detached = !seen.iter().any(|(s, m)| *s == c.slug && m.iter().any(|(f, k)| *f == c.frame && *k == c.mark));
        }
        Ok(out)
    }
}

/// The design with every frame but `f` hidden, and `f` at its header's size pinned to the top left (where
/// nothing that stayed in view can push it).
fn frame_page(html: &str, f: &Frame) -> String {
    // a CSS string: its quote, backslash and < (which would end the <style>) escaped
    let name = f.name.replace('\\', "\\\\").replace('"', "\\\"").replace('<', "\\3c ");
    format!("{html}\n<style>[data-frame]:not([data-frame=\"{name}\"]) {{ display: none !important }}
[data-frame=\"{name}\"] {{ position: fixed !important; inset: 0 auto auto 0 !important; margin: 0 !important; z-index: 2147483647 !important;
  box-sizing: border-box; width: {}px !important; height: {}px !important; overflow: hidden }}</style>\n", f.width, f.height)
}

/// Chrome or Chromium, where it is installed.
fn chrome() -> Option<PathBuf> {
    let apps = ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/Applications/Chromium.app/Contents/MacOS/Chromium"];
    let names = ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"];
    let path = std::env::var_os("PATH").unwrap_or_default();
    apps.iter().map(PathBuf::from).chain(std::env::split_paths(&path).flat_map(|d| names.map(|n| d.join(n)))).find(|p| p.is_file())
}

/// A frame of a design (the first when none is named) rendered to the PNG `out` by headless Chrome, at the
/// size its header gives. `dir` is where the design's file is, for its relative URLs. `out` is written only
/// when Chrome made the picture.
pub fn shot(html: &str, dir: &Path, frame: Option<&str>, out: &Path) -> Result<Frame, String> {
    if out.extension().is_none_or(|e| !e.eq_ignore_ascii_case("png")) { return Err(format!("{}: a shot is a .png", out.display())); }
    let f = drawable(html, frame)?;
    let (picture, _) = render(&frame_page(html, &f), dir, &f, 1, None)?;
    if let Some(p) = out.parent().filter(|p| !p.as_os_str().is_empty()) { std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?; }
    picture.save_with_format(out, image::ImageFormat::Png).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(f)
}

/// A frame there is something to draw of: the named one, else the first.
fn drawable(html: &str, frame: Option<&str>) -> Result<Frame, String> {
    let all = frames(html)?;
    let f = match frame {
        Some(n) => all.into_iter().find(|f| f.name == n).ok_or_else(|| format!("no frame {n} in its header"))?,
        None => all.into_iter().next().ok_or("its header lists no frames: <!--\\nname 1440x900 at 0,0\\n-->")?,
    };
    if f.width == 0 || f.height == 0 { return Err(format!("frame {} is {}x{}: nothing to show", f.name, f.width, f.height)); }
    // Chrome's picture has four pixels for each of these on a canvas, and four bytes for each of those
    if f.width > 16_000 || f.height > 16_000 || u64::from(f.width) * u64::from(f.height) > 16_000_000 {
        return Err(format!("frame {} is {}x{}: too large to draw (at most 16,000 a side and 16 million pixels)", f.name, f.width, f.height));
    }
    if element(&tags(html), html, &f.name, &[]).is_none() { return Err(format!("frame {} is in the header but no element has data-frame=\"{}\"", f.name, f.name)); }
    Ok(f)
}

/// An element as Chrome laid it out in its frame, for a canvas that shows the frame as a picture.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Element {
    /// The way to it from the frame's element, child by child (none: that element itself).
    pub path: Vec<usize>,
    pub name: String,
    /// Its place in the frame: left, top, width, height.
    pub at: [f32; 4],
    pub radius: f32,
    /// The mark comments on it are kept by (`data-c`).
    pub mark: Option<String>,
    /// Its text when it holds text alone, so can be edited in place.
    pub text: Option<Text>,
}

/// An element's text and how it looks.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Text {
    pub words: String,
    /// The text's own place in the frame, without the room around it.
    pub at: [f32; 4],
    pub size: f32,
    pub line: f32,
    pub weight: f32,
    pub family: String,
    /// Red, green, blue and alpha.
    pub color: [u8; 4],
    /// What is behind it: its own background, else the nearest around it (alpha 0: none has one).
    pub behind: [u8; 4],
}

/// Says to the page around it where every element of the frame is, once all of it is loaded. An <svg> is one element.
const LAYOUT: &str = r#"addEventListener('load', () => {
  const root = document.querySelector(`[data-frame="${CSS.escape(FRAME)}"]`), out = [];
  const ink = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const rgba = c => { ink.clearRect(0, 0, 1, 1); ink.fillStyle = c; ink.fillRect(0, 0, 1, 1); return [...ink.getImageData(0, 0, 1, 1).data]; };
  const box = b => [b.left, b.top, b.width, b.height];
  const NO_TEXT = /^(img|input|br|hr|video|audio|iframe|canvas|svg|select|object|embed|style|script|template)$/;
  const say = (e, path) => {
    const cs = getComputedStyle(e), name = e.tagName.toLowerCase(), size = parseFloat(cs.fontSize);
    const one = { path, name, at: box(e.getBoundingClientRect()), radius: parseFloat(cs.borderTopLeftRadius) || 0, mark: e.dataset.c ?? null, text: null };
    if (!e.children.length && !NO_TEXT.test(name) && e.textContent.trim()) {
      const r = document.createRange(); r.selectNodeContents(e);
      let behind = [0, 0, 0, 0];
      for (let n = e; n && !behind[3]; n = n.parentElement) behind = rgba(getComputedStyle(n).backgroundColor);
      const words = /^pre|break-spaces/.test(cs.whiteSpace) ? e.textContent : e.textContent.replace(/[ \t\n\r\f]+/g, ' ').replace(/^ | $/g, '');
      one.text = { words, at: box(r.getBoundingClientRect()), size, line: parseFloat(cs.lineHeight) || size * 1.2, weight: parseFloat(cs.fontWeight) || 400, family: cs.fontFamily, color: rgba(cs.color), behind };
    }
    // nothing shown of it, nor to click on
    if (cs.visibility !== 'hidden' && cs.display !== 'none') out.push(one);
    if (name !== 'svg') [...e.children].forEach((c, k) => say(c, [...path, k]));
  };
  if (root) say(root, []);
  parent.postMessage(JSON.stringify(out), '*');
});"#;

/// How many pixels a side a drawn frame has for each of its own, so it is sharp on a dense screen.
pub const DRAWN: u32 = 2;

/// Where drawn frames are kept.
fn drawn_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache")).join("mallee/designs")
}

/// A frame drawn for an app's canvas: its picture, DRAWN pixels to one of the frame's and see-through where the
/// design paints nothing, and where its elements are. `dark` is the scheme it is asked for
/// (prefers-color-scheme). Kept until the frame, a
/// style or its size changes; `again` draws it anew (an image it shows may have changed).
pub fn drawn(html: &str, dir: &Path, frame: &str, dark: bool, again: bool) -> Result<(PathBuf, Vec<Element>), String> {
    drawn_in(&drawn_dir(), html, dir, frame, dark, again)
}

fn drawn_in(kept: &Path, html: &str, dir: &Path, frame: &str, dark: bool, again: bool) -> Result<(PathBuf, Vec<Element>), String> {
    let f = drawable(html, Some(frame))?;
    // ponytail: the other frames left out of the key, so an edit to one draws one; a style that reads a frame's
    // neighbours (:nth-child, +) is drawn anew only with the frame itself or `again`
    let key = hash(format!("2 {dark} {} {} {} {}\n{}", dir.display(), f.name, f.width, f.height, alone(html, frame)).as_bytes());
    let (png, places) = (kept.join(format!("{key}.png")), kept.join(format!("{key}.json")));
    if !again && png.is_file() && let Some(e) = std::fs::read(&places).ok().and_then(|b| serde_json::from_slice(&b).ok()) { return Ok((png, e)); }
    let (picture, said) = render(&frame_page(html, &f), dir, &f, DRAWN, Some(dark))?;
    let elements: Vec<Element> = serde_json::from_str(&said).map_err(|e| format!("Chrome did not say where the elements of {frame} are: {e}"))?;
    let io = |e: std::io::Error| format!("{}: {e}", kept.display());
    std::fs::create_dir_all(kept).map_err(io)?;
    // two weeks unchanged: likely an old version's
    let old = |p: &Path| p.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 14 * 86400));
    for e in std::fs::read_dir(kept).map_err(io)?.flatten().filter(|e| old(&e.path())) { let _ = std::fs::remove_file(e.path()); }
    // each put in its place whole: another app may be reading it
    let tmp = tempfile::Builder::new().suffix(".png").tempfile_in(kept).map_err(io)?;
    picture.save_with_format(tmp.path(), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    let list = tempfile::NamedTempFile::new_in(kept).map_err(io)?;
    std::fs::write(list.path(), &said).map_err(io)?;
    list.persist(&places).map_err(|e| e.to_string())?;
    tmp.persist(&png).map_err(|e| e.to_string())?;
    Ok((png, elements))
}

/// The design without its other frames.
fn alone(html: &str, frame: &str) -> String {
    let (all, lower) = (tags(html), html.to_ascii_lowercase());
    // the header names every frame's place: this one's size is all that matters here
    let mut at = html.find("-->").filter(|_| html.trim_start().starts_with("<!--")).map_or(0, |k| k + 3);
    let mut out = String::new();
    for (i, t) in all.iter().enumerate() {
        if t.start < at || attr(&html[t.start..t.end], "data-frame").is_none_or(|n| n == frame) { continue; }
        let end = end_of(&all, html, &lower, i);
        // one around this frame stays
        if all[i..].iter().take_while(|u| u.start < end).any(|u| attr(&html[u.start..u.end], "data-frame") == Some(frame)) { continue; }
        out.push_str(&html[at..t.start]);
        at = end;
    }
    out + &html[at..]
}

/// Runs what it is given in a process group that dies with this process, however that ends: a reader waits on the
/// pipe held here, and once that is closed kills the whole group, itself last.
const HELD: &str = r#"exec 3<&0; "$0" "$@" </dev/null 3<&- & run=$!
{ read -r _ <&3; kill -KILL 0; } >/dev/null 2>&1 &
wait $run"#;

/// How many Chromes run at once in this process, whoever asks for a drawing: each is some twenty processes.
pub const DRAWING: usize = 3;

/// One of the DRAWING places, waited for, and given back when dropped.
struct Place;

static TAKEN: (std::sync::Mutex<usize>, std::sync::Condvar) = (std::sync::Mutex::new(0), std::sync::Condvar::new());

impl Place {
    fn wait() -> Self {
        let taken = TAKEN.0.lock().unwrap_or_else(|e| e.into_inner());
        *TAKEN.1.wait_while(taken, |n| *n >= DRAWING).unwrap_or_else(|e| e.into_inner()) += 1;
        Place
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        *TAKEN.0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        TAKEN.1.notify_one();
    }
}

/// A program and all it started, stopped when this is dropped, and only then is its place another's.
struct Held(std::process::Child, #[allow(dead_code, reason = "given back when dropped")] Place);

impl Held {
    fn start(program: &Path, args: &[std::ffi::OsString], out: std::fs::File, log: std::fs::File) -> Result<Self, String> {
        let place = Place::wait();
        std::os::unix::process::CommandExt::process_group(&mut std::process::Command::new("/bin/sh"), 0).args(["-c", HELD]).arg(program).args(args)
            .stdin(std::process::Stdio::piped()).stdout(out).stderr(log).spawn().map(|c| Self(c, place)).map_err(|e| format!("{}: {e}", program.display()))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        // ended here too: a machine out of processes may not have had one for the reader
        if matches!(self.0.try_wait(), Ok(None)) { let _ = rustix::process::kill_process_group(rustix::process::Pid::from_child(&self.0), rustix::process::Signal::KILL); }
        let _ = self.0.wait();
    }
}

/// Whether frames can be drawn here: Chrome or Chromium is installed.
pub fn can_draw() -> bool {
    chrome().is_some()
}

/// A page drawn by headless Chrome in an iframe of frame `f`'s size, `scale` pixels to one: nothing of it runs, and
/// nothing it names is fetched but pictures, fonts and styles on this disk. With `places` (dark or not) it is drawn
/// for a canvas: see-through, in that scheme; and what LAYOUT says comes with the picture.
fn render(html: &str, dir: &Path, f: &Frame, scale: u32, places: Option<bool>) -> Result<(image::DynamicImage, String), String> {
    let chrome = chrome().ok_or("drawing a design needs Chrome or Chromium installed")?;
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    // beside its file, so its relative URLs (and any <base> of its own) read as they do there; a dot file, which designs skip
    let page = tempfile::Builder::new().prefix(".shot-").suffix(".html").tempfile_in(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // only a script that says this runs: a name made just now, which the design cannot know
    let nonce = hash(page.path().file_name().unwrap_or_default().as_encoded_bytes());
    let (scheme, listen, layout) = match places {
        Some(dark) => (if dark { "color-scheme: dark" } else { "color-scheme: light" }, format!("<script nonce=\"{nonce}\">addEventListener('message', e => {{ \
const p = document.createElement('pre'); p.id = 'places'; p.hidden = true; p.textContent = e.data; document.body.append(p) }})</script>"),
            format!("\n<script nonce=\"{nonce}\">const FRAME = {};\n{LAYOUT}</script>", serde_json::to_string(&f.name).unwrap_or_default().replace('<', "\\u003c"))),
        None => ("", String::new(), String::new()),
    };
    // in an iframe of the frame's size: Chrome lays a window's page out at least 500px wide, an iframe's at its own
    // size, so media queries and vw/vh read the frame's. Its text is the iframe's srcdoc, as on the browser's canvas:
    // it is held to this page's policy, and can neither frame another page nor become one
    std::fs::write(page.path(), format!("<!DOCTYPE html><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
script-src 'nonce-{nonce}'; style-src 'unsafe-inline' file: data:; img-src file: data:; font-src file: data:\">\
<style>html, body {{ margin: 0; overflow: hidden }} iframe {{ border: 0; display: block; {scheme} }}</style>\
<body>{listen}<iframe srcdoc=\"{}\" width=\"{}\" height=\"{}\"></iframe>", format!("{html}{layout}").replace('&', "&amp;").replace('"', "&quot;"), f.width, f.height)).map_err(|e| e.to_string())?;
    let (png, log, dump) = (tmp.path().join("shot.png"), tmp.path().join("chrome.log"), tmp.path().join("page.html"));
    let mut args: Vec<std::ffi::OsString> = ["--headless", "--disable-gpu", "--hide-scrollbars", "--no-first-run", "--no-default-browser-check",
        // a page of the design's own, read from disk: nothing of Chrome's to fetch or update meanwhile
        "--disable-background-networking", "--disable-component-update", "--disable-sync", "--disable-extensions",
        // and no host is found, this machine's own ports neither, whatever the policy above lets by (a <link rel=preconnect>)
        "--host-resolver-rules=MAP * ~NOTFOUND"].map(Into::into).into();
    if places.is_some() { args.extend(["--default-background-color=00000000", "--dump-dom"].map(Into::into)); }
    args.extend([format!("--force-device-scale-factor={scale}"), format!("--user-data-dir={}", tmp.path().join("profile").display()),
        // Chrome hangs now and then in a short window: one at least 500px a side, cropped to the frame
        format!("--window-size={},{}", f.width.max(500), f.height.max(500)), format!("--screenshot={}", png.display())].map(Into::into));
    args.push(page.path().into());
    let file = |p: &Path| std::fs::File::create(p).map_err(|e| e.to_string());
    let mut run = Held::start(&chrome, &args, file(&dump)?, file(&log)?)?;
    // a page that never settles is given up on, not waited on for ever
    let started = std::time::Instant::now();
    while run.0.try_wait().map_err(|e| e.to_string())?.is_none() {
        if started.elapsed() > std::time::Duration::from_secs(60) { return Err("Chrome had not made the picture after a minute: gave up".into()); }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // its helpers, if any is left, before the folder they write in goes
    drop(run);
    // its exit status says nothing: Chrome exits 2 now and then having made the picture
    if !png.is_file() { return Err(format!("Chrome made no picture: {}", std::fs::read_to_string(&log).unwrap_or_default().trim())); }
    let picture = image::open(&png).map_err(|e| format!("Chrome's picture: {e}"))?.crop_imm(0, 0, f.width * scale, f.height * scale);
    let dump = std::fs::read_to_string(&dump).unwrap_or_default();
    let said = dump.split_once("<pre id=\"places\"").and_then(|(_, r)| r.split_once('>')).and_then(|(_, r)| r.split_once("</pre>")).map_or("", |(t, _)| t);
    // a page's text as Chrome writes it out: these alone are escaped
    Ok((picture, said.replace("&nbsp;", "\u{a0}").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")))
}

/// Opens the browser's canvas for the repository at `root` at a design, served while this process runs. It can take 2 s.
pub fn in_browser(root: &Path, slug: &str) -> Result<(), String> {
    crate::local_http::open_browser(&address(root, slug)?).map_err(|e| format!("The browser could not be opened: {e}"))
}

/// Its key is in it: for no program's arguments.
fn address(root: &Path, slug: &str) -> Result<String, String> {
    crate::notes_page::canvas(root).map(|url| format!("{url}&design={slug}"))
}

/// Who edits a design's frames now, among the threads of the project at `root` and its worktrees.
pub fn editing_in(root: &Path, slug: &str, html: &str) -> Vec<Editor> {
    let root = root.to_string_lossy();
    let trees: Vec<String> = crate::session::project_checkouts(&root).into_iter().map(|(path, _)| path).collect();
    editing(slug, html, &mallee_threads::thread::under(&root, &trees))
}

/// What an agent is told at its start, as of notes: the repository's designs, their files and open threads.
pub fn index_here() -> String {
    repo_dir_in(Path::new(".")).filter(|d| d.join("designs.db").exists()).map_or_else(String::new, |d| index(&d))
}

fn index(dir: &Path) -> String {
    let Ok(designs) = Designs::open(dir) else { return String::new() };
    let (Ok(all), Ok(open)) = (designs.list(), designs.comments(None)) else { return String::new() };
    if all.is_empty() { return String::new(); }
    let mut out = String::from("Designs in this repository (plain HTML and CSS: edit the file itself; `mallee design shot <name> [frame]` shows you a frame as a PNG; `mallee design comments <name>` reads the open comments by thread, `mallee design reply <name> <id> \"<text>\"` answers one):\n");
    out.push_str("A system or a database is a design too, named `systems/<name>` or `databases/<name>`: the diagram drawn as its frame, with its Mermaid in a `<script type=\"text/mermaid\">` or its SQL in a `<script type=\"text/sql\">`.\n");
    for d in all.iter().take(30) {
        // comments, not threads, as notes count them: an answer in a thread already open counts too
        let said = match open.iter().filter(|c| c.slug == d.slug).count() { 0 => String::new(), 1 => ", 1 open comment".into(), n => format!(", {n} open comments") };
        out.push_str(&format!("- {} — {} (v{}, {} by {}{said})\n", d.slug, designs.file(&d.slug).display(), d.version, crate::notes::ago(d.at), d.by));
    }
    out
}

/// Comments as threads: those on one element of a frame (a mark copied to another frame is another),
/// in the order each was first said.
pub fn threads(comments: &[Comment]) -> Vec<Vec<&Comment>> {
    let mut out: Vec<Vec<&Comment>> = vec![];
    for c in comments {
        match out.iter_mut().find(|t| (&t[0].slug, &t[0].frame, &t[0].mark) == (&c.slug, &c.frame, &c.mark)) {
            Some(t) => t.push(c),
            None => out.push(vec![c]),
        }
    }
    out
}

const HELP: &str = "mallee design [list] [--json]                   the designs here
mallee design open [<name>] [--no-browser]     the canvas in your browser: every frame drawn live; pan, zoom, comment, edit a text, add a frame
mallee design path <name>                       its .mled file, the one to edit (taken in as a new version when next opened)
mallee design shot <name> [frame] [--out f.png] [--json]   a frame (the first when none is named) as a PNG, to look at what you made
mallee design comments [<name>] [--json]        the open threads, on one design or all: each comment's id, who said it, on what
mallee design reply <name> <comment> <text…> [--by <who>]   an answer in that comment's thread

shot needs Chrome or Chromium installed. A design is a .mled file of plain HTML and CSS, kept in the repository's git folder, shared by its worktrees.
One named systems/<name> or databases/<name> is a diagram of a system or a database's tables; its source, if it has one, goes in <script type=\"text/mermaid\"> or <script type=\"text/sql\">.";

/// mallee design …
pub fn run(args: &[String]) -> Result<(), String> {
    use crate::notes::{ago, print, take, writer};
    if matches!(args.first().map(String::as_str), Some("--help" | "-h" | "help")) {
        println!("{HELP}");
        return Ok(());
    }
    let mut args = args.to_vec();
    let json = args.iter().any(|a| a == "--json");
    args.retain(|a| a != "--json");
    let by = take(&mut args, "--by").unwrap_or_else(writer);
    if args.first().is_some_and(|a| a == "open") {
        let browser = !args.iter().any(|a| a == "--no-browser");
        let slug = args.get(1).filter(|a| !a.starts_with("--")).map(|s| checked(s).map(|s| format!("&design={s}"))).transpose()?;
        return crate::notes_page::serve("Mallee Design", "/design", &slug.unwrap_or_default(), browser);
    }
    let dir = repo_dir_in(Path::new(".")).ok_or("not in a git repository: designs are kept in one")?;
    let mut designs = Designs::open(&dir)?;
    match args.first().map(String::as_str) {
        None | Some("list") => {
            let all = designs.list()?;
            if json { print(&all.iter().map(|d| serde_json::json!({"slug": d.slug, "version": d.version, "by": d.by, "at": d.at, "file": designs.file(&d.slug)})).collect::<Vec<_>>()); return Ok(()); }
            if all.is_empty() { println!("no designs here yet: write one at mallee design path <name>\n\n{HELP}"); }
            for d in all { println!("{}  v{}  {} by {}", d.slug, d.version, ago(d.at), d.by); }
            Ok(())
        }
        Some("path") => {
            let slug = checked(args.get(1).ok_or(HELP)?)?;
            println!("{}", designs.file(slug).display());
            Ok(())
        }
        Some("shot") => {
            let out = take(&mut args, "--out").map(PathBuf::from);
            let slug = args.get(1).ok_or(HELP)?;
            let d = designs.read(slug)?.ok_or_else(|| format!("no design {slug}: mallee design lists them"))?;
            let file = designs.file(slug);
            // none named: a new file in the temporary folder, never another shot's
            let fresh = out.is_none().then(|| tempfile::Builder::new().prefix(&format!("{}-v{}-", slug.replace('/', "-"), d.version)).suffix(".png").tempfile())
                .transpose().map_err(|e| e.to_string())?;
            let out = out.or_else(|| fresh.as_ref().map(|t| t.path().to_path_buf())).ok_or(HELP)?;
            let f = shot(&d.html, file.parent().unwrap_or(&dir), args.get(2).map(String::as_str), &out)?;
            if let Some(t) = fresh { t.keep().map_err(|e| e.to_string())?; }
            let png = out.canonicalize().map_err(|e| format!("{}: {e}", out.display()))?;
            if json { print(&serde_json::json!({"slug": slug, "version": d.version, "frame": f, "png": png})); return Ok(()); }
            println!("{slug} v{} frame {} ({}x{}): {}", d.version, f.name, f.width, f.height, png.display());
            Ok(())
        }
        Some("comments") => {
            let slug = args.get(1).map(String::as_str);
            if let Some(s) = slug && designs.read(s)?.is_none() { return Err(format!("no design {s}: mallee design lists them")); }
            let mut open = designs.comments(slug)?;
            // a design taken away keeps its comments in the database, not here
            let live: Vec<String> = designs.list()?.into_iter().map(|d| d.slug).collect();
            open.retain(|c| live.contains(&c.slug));
            if json { print(&open); return Ok(()); }
            if open.is_empty() { println!("no open comments"); }
            for said in threads(&open) {
                let (c, gone) = (said[0], if said[0].detached { ", its element gone" } else { "" });
                println!("{}  frame {}  on data-c=\"{}\"{gone}", c.slug, c.frame, c.mark);
                for c in said { println!("  [{}] {} ({}): {}", c.id, c.by, ago(c.at), c.text); }
            }
            Ok(())
        }
        Some("reply") => {
            let (slug, id) = (args.get(1).cloned().ok_or(HELP)?, args.get(2).and_then(|i| i.parse().ok()).ok_or(HELP)?);
            let text = args.get(3..).map(|t| t.join(" ")).unwrap_or_default();
            if text.trim().is_empty() { return Err(HELP.into()); }
            println!("comment {}", designs.reply(&slug, id, &text, &by)?);
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}

fn get(db: &Connection, slug: &str) -> Result<Option<Design>, String> {
    db.query_row("SELECT slug, html, version, by, at FROM designs WHERE slug = ?1 AND deleted = 0", [slug],
        |r| Ok(Design { slug: r.get(0)?, html: r.get(1)?, version: r.get(2)?, by: r.get(3)?, at: r.get(4)? })).optional().map_err(|e| e.to_string())
}

/// The next version of a design, in the database (not yet committed) and in its file.
fn save(tx: &Transaction<'_>, dir: &Path, slug: &str, html: String, by: &str, base: Option<i64>) -> Result<Design, String> {
    let was: Option<i64> = tx.query_row("SELECT version FROM designs WHERE slug = ?1", [slug], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    if let (Some(base), Some(v)) = (base, was) && base != v {
        return Err(format!("{slug} is at version {v} now, not {base}: read it again, then write"));
    }
    let d = Design { slug: slug.into(), version: was.map_or(1, |v| v + 1), html, by: by.into(), at: now() };
    let h = hash(d.html.as_bytes());
    // the file as last taken in, or as this writes it (taking it in): else someone saved it since, or it could not be read
    // ponytail: checked just before the file is replaced, not as one step with it; a write in between is lost
    let kept: Option<String> = tx.query_row("SELECT file_hash FROM designs WHERE slug = ?1", [slug], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    if let Some(now) = crate::notes::placed_hash(dir, &format!("{slug}.mled")) && now != h && Some(now) != kept {
        return Err(format!("{slug}.mled was changed just now, not yet taken in (or is no UTF-8 text): look again, then write"));
    }
    (|| {
        tx.execute("INSERT INTO designs(slug, html, version, by, at, file_hash, deleted) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)
            ON CONFLICT(slug) DO UPDATE SET html = ?2, version = ?3, by = ?4, at = ?5, file_hash = ?6, deleted = 0",
            params![slug, d.html, d.version, d.by, d.at, h])?;
        tx.execute("INSERT INTO history(slug, version, html, by, at, file_hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![slug, d.version, d.html, d.by, d.at, h])?;
        tx.execute("DELETE FROM search WHERE slug = ?1", [slug])?;
        tx.execute("INSERT INTO search(slug, html) VALUES (?1, ?2)", params![slug, d.html])?;
        Ok::<_, rusqlite::Error>(())
    })().map_err(|e| e.to_string())?;
    place(dir, &format!("{slug}.mled"), &d.html)?;
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "<!--\nhome 1440x900 at 0,0\nsettings 800x600 at 1540,-20\n-->\n<style>:root { --gap: 16px } .a > .b { gap: var(--gap) }</style>\n\
<section data-frame=\"home\">\n  <!-- <div> not an element -->\n  <h1 class=\"title\">Welcome</h1>\n  <img src=\"x.png\">\n  <ul class=\"list\"><li>one</li><li class='two'>two<br/></li></ul>\n</section>\n\
<section data-frame=\"settings\"><p>quiet</p></section>\n";

    #[test]
    fn the_header_lists_frames_and_elements_are_found_by_their_place() {
        let f = frames(HOME).unwrap();
        assert_eq!(f[1], Frame { name: "settings".into(), width: 800, height: 600, x: 1540, y: -20 });
        assert!(frames("<!--\nhome big at 0,0\n-->").is_err());
        assert!(frames("<p>no header</p>").unwrap().is_empty());
        let all = tags(HOME);
        let at = |frame: &str, path: &[usize]| element(&all, HOME, frame, path).map(|t| &HOME[t.start..t.end]);
        assert_eq!(at("home", &[]), Some("<section data-frame=\"home\">"));
        // the commented <div>, the style's text and the void <img> are no elements to count or nest in
        assert_eq!(at("home", &[1]), Some("<img src=\"x.png\">"));
        assert_eq!(at("home", &[2, 1]), Some("<li class='two'>"));
        assert_eq!(at("home", &[2, 1, 0]), Some("<br/>"));
        assert_eq!(at("settings", &[0]), Some("<p>"));
        assert_eq!(at("home", &[9]), None);
        assert_eq!(at("nowhere", &[]), None);
        assert_eq!((element_name(HOME, "home", &[2, 1]).as_deref(), element_name(HOME, "home", &[7])), (Some("li"), None));
    }

    #[test]
    fn a_shot_is_one_frame_alone_at_its_size() {
        let settings = &frames(HOME).unwrap()[1];
        let page = frame_page(HOME, settings);
        assert!(page.starts_with(HOME) && page.contains("[data-frame]:not([data-frame=\"settings\"]) { display: none !important }"));
        assert!(page.contains("width: 800px !important; height: 600px !important"));
        // a name that would end the <style> is kept inside its string
        assert!(!frame_page(HOME, &Frame { name: "</style>".into(), ..settings.clone() }).contains("\"</style>"));
        let t = tempfile::tempdir().unwrap();
        // a folder whose name a file:// URL would have to escape
        let d = t.path().join("de #signs?");
        std::fs::create_dir(&d).unwrap();
        let png = d.join("s.png");
        assert!(shot(HOME, &d, Some("nowhere"), &png).unwrap_err().contains("no frame nowhere"));
        assert!(shot(HOME, &d, None, &d.join("s.jpg")).unwrap_err().contains("a shot is a .png"));
        assert!(shot(&HOME.replace("1440x900", "0x900"), &d, None, &png).unwrap_err().contains("nothing to show"));
        // the header naming a frame the body no longer has: refused, not a blank picture
        assert!(shot(&HOME.replace("data-frame=\"settings\"", ""), &d, Some("settings"), &png).unwrap_err().contains("no element"));
        if chrome().is_none() { eprintln!("no Chrome here: the shot itself is not tried"); return; }

        // the first frame forced to stay in view and the body padded: the second is still the whole picture, and the
        // page as wide as it (its media query blue)
        let two = "<!--\na 200x100 at 0,0\nb 120x80 at 300,0\n-->\n<style>body { padding: 30px } [data-frame=b] { background: rgb(255, 0, 0) }\n\
@media (max-width: 120px) { [data-frame=b] { background: rgb(0, 0, 255) } }</style>\n\
<section data-frame=\"a\" style=\"display: block !important; height: 100px; background: rgb(255, 0, 0)\"></section><section data-frame=\"b\"></section>";
        assert_eq!(shot(two, &d, Some("b"), &png).unwrap().name, "b");
        let img = image::open(&png).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (120, 80));
        assert!([(0, 0), (60, 40), (119, 79)].iter().all(|&(x, y)| img.get_pixel(x, y).0 == [0, 0, 255]), "the frame fills the picture");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "the page it rendered is gone, the PNG kept");
    }

    #[test]
    fn a_design_reaches_nothing_beyond_its_disk_while_drawn() {
        if chrome().is_none() { eprintln!("no Chrome here: drawing is not tried"); return; }
        let t = tempfile::tempdir().unwrap();
        let (dir, kept) = (t.path().join("designs"), t.path().join("kept"));
        std::fs::create_dir(&dir).unwrap();
        let web = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        web.set_nonblocking(true).unwrap();
        let at = format!("http://{}", web.local_addr().unwrap());
        // a page elsewhere on the disk, all red; and a picture beside the design, all green
        let red = t.path().join("red.html");
        std::fs::write(&red, "<body style='margin: 0; background: rgb(255, 0, 0)'>").unwrap();
        image::RgbImage::from_pixel(4, 4, image::Rgb([0, 255, 0])).save(dir.join("green.png")).unwrap();
        let page = |more: &str| format!("<!--\na 200x100 at 0,0\n-->\n<link rel=preconnect href=\"{at}\"><link rel=stylesheet href=\"{at}/a.css\">\n\
<style>@import url({at}/b.css); @font-face {{ font-family: f; src: url({at}/f.woff) }} section {{ font-family: f; background: url({at}/c.png) }} img, iframe, object {{ position: absolute; left: 0; top: 0; width: 50px; height: 50px; border: 0 }}</style>\n\
{more}\n<section data-frame=\"a\">text<img src=\"{at}/d.png\"><iframe src=\"{at}/e\"></iframe><iframe src=\"file://{red}\"></iframe><object data=\"file://{red}\"></object>\
<img src=\"green.png\" style=\"left: 100px\"></section><script src=\"{at}/g.js\"></script>", red = red.display());
        for more in [String::new(), format!("<meta http-equiv=\"refresh\" content=\"0;url=file://{}\">", red.display()), format!("<meta http-equiv=\"refresh\" content=\"0;url={at}/h\">")] {
            let html = page(&more);
            let (png, _) = drawn_in(&kept, &html, &dir, "a", false, false).unwrap();
            let shown = image::open(&png).unwrap().to_rgba8();
            assert!(shown.pixels().all(|p| p.0 != [255, 0, 0, 255]), "a page of the disk is drawn: {more}");
            // one that sends itself elsewhere is drawn as Chrome's word that it was not let
            if more.is_empty() { assert_eq!(shown.get_pixel(240, 40).0, [0, 255, 0, 255], "the picture beside it is drawn"); }
            shot(&html, &dir, None, &t.path().join("s.png")).unwrap();
            assert!(image::open(t.path().join("s.png")).unwrap().to_rgb8().pixels().all(|p| p.0 != [255, 0, 0]), "in a shot: {more}");
        }
        assert_eq!(web.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock, "something was asked of the network");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing left beside the designs");
    }

    #[test]
    fn an_app_opens_a_projects_canvas_in_the_browser() {
        use std::io::{Read, Write};
        let t = tempfile::tempdir().unwrap();
        assert!(std::process::Command::new("git").args(["init", "-q"]).arg(t.path()).status().unwrap().success());
        Designs::open(&repo_dir_in(t.path()).unwrap()).unwrap().write("systems/home", HOME.into(), "you", None).unwrap();
        let url = address(t.path(), "systems/home").unwrap();
        assert_eq!(address(t.path(), "systems/home").unwrap(), url, "served once");
        let (host, asked) = url.strip_prefix("http://").unwrap().split_once("/design?k=").unwrap();
        let key = asked.strip_suffix("&design=systems/home").unwrap();
        let mut s = std::net::TcpStream::connect(host).unwrap();
        write!(s, "GET /api/designs HTTP/1.1\r\nHost: {host}\r\nX-Mallee-Key: {key}\r\n\r\n").unwrap();
        let mut said = String::new();
        s.read_to_string(&mut said).unwrap();
        assert!(said.contains("\"slug\":\"systems/home\""), "{said}");
    }

    #[test]
    fn what_draws_a_frame_is_stopped_with_all_it_started() {
        let t = tempfile::tempdir().unwrap();
        let file = |n: &str| std::fs::File::create(t.path().join(n)).unwrap();
        // one that never ends, with a helper of its own
        let args = ["-c", "sleep 300 & echo $! $$; wait"].map(Into::into);
        let said = || std::fs::read_to_string(t.path().join("out")).unwrap();
        let runs = |pid: &str| std::process::Command::new("kill").args(["-0", pid]).stderr(std::process::Stdio::null()).status().unwrap().success();
        // given up on, or left by a mallee that died: its end of the pipe closes, and nothing else is done
        for died in [false, true] {
            let mut run = Held::start(Path::new("/bin/sh"), &args, file("out"), file("log")).unwrap();
            while !said().ends_with('\n') { std::thread::sleep(std::time::Duration::from_millis(10)); }
            assert!(said().split_whitespace().all(runs));
            let run = if died { drop(run.0.stdin.take()); Some(run) } else { drop(run); None };
            let ended = || !said().split_whitespace().any(runs);
            for _ in 0..200 { if ended() { break; } std::thread::sleep(std::time::Duration::from_millis(10)); }
            assert!(ended(), "left running, died {died}: {}", said());
            drop(run);
        }
    }

    #[test]
    fn no_more_than_three_chromes_run_at_once_however_many_ask() {
        let t = tempfile::tempdir().unwrap();
        let mark = t.path().display().to_string();
        // the process groups that carry this test's mark
        let groups = || {
            let out = std::process::Command::new("ps").args(["-axo", "pgid=,args="]).output().unwrap();
            let all = String::from_utf8_lossy(&out.stdout).into_owned();
            all.lines().filter(|l| l.contains(&mark)).filter_map(|l| l.split_whitespace().next().map(str::to_owned)).collect::<std::collections::HashSet<_>>().len()
        };
        let most = std::thread::scope(|s| {
            // each hangs, and is given up on
            let asked: Vec<_> = (0..10).map(|n| s.spawn({
                let (t, mark) = (&t, &mark);
                move || {
                    let file = |k: &str| std::fs::File::create(t.path().join(format!("{n}{k}"))).unwrap();
                    let args = ["-c", "sleep 300; :", mark].map(Into::into);
                    let run = Held::start(Path::new("/bin/sh"), &args, file("out"), file("log")).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    drop(run);
                }
            })).collect();
            let mut most = 0;
            while !asked.iter().all(|a| a.is_finished()) { most = most.max(groups()); }
            most
        });
        assert!((1..=DRAWING).contains(&most), "{most} at once");
        for _ in 0..200 { if groups() == 0 { break; } std::thread::sleep(std::time::Duration::from_millis(10)); }
        assert_eq!(groups(), 0, "left running");
    }

    #[test]
    fn a_frame_too_large_to_draw_is_refused() {
        let f = |size: &str| drawable(&HOME.replace("1440x900", size), None).map(|f| f.width);
        assert_eq!(f("1440x9000"), Ok(1440));
        for size in ["4000000000x4000000000", "20000x10", "8000x8000"] { assert!(f(size).unwrap_err().contains("too large to draw"), "{size}"); }
    }

    #[test]
    fn agents_are_told_how_a_system_and_a_database_are_named() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(index(t.path()), "");
        Designs::open(t.path()).unwrap().write("home", HOME.into(), "you", None).unwrap();
        let said = index(t.path());
        assert!(said.contains("`systems/<name>` or `databases/<name>`") && said.contains("text/mermaid") && said.contains("- home — "), "{said}");
    }

    #[test]
    fn a_frame_is_drawn_with_where_its_elements_are_and_none_of_its_scripts() {
        if chrome().is_none() { eprintln!("no Chrome here: drawing is not tried"); return; }
        let d = tempfile::tempdir().unwrap();
        let (dir, kept) = (d.path().join("designs"), d.path().join("kept"));
        std::fs::create_dir(&dir).unwrap();
        let html = "<!--\na 200x100 at 0,0\nb 50x50 at 300,0\n-->\n<style>:root { color-scheme: light dark } body { margin: 0 } h1 { margin: 0; font: 600 20px/30px serif; color: light-dark(rgb(255, 0, 0), rgb(0, 0, 255)) }\n\
div { position: absolute; left: 100px; top: 40px; width: 60px; height: 20px; border-radius: 6px; background: rgb(0, 255, 0) }</style>\n\
<section data-frame=\"a\"><h1>  Fish &amp;\n chips </h1><div data-c=\"c4\">ok</div></section><section data-frame=\"b\"><p>other</p></section>\n\
<script>document.querySelector('h1').textContent = 'RAN'</script>";
        let (png, all) = drawn_in(&kept, html, &dir, "a", false, false).unwrap();
        assert_eq!(all.iter().map(|e| (e.path.as_slice(), e.name.as_str())).collect::<Vec<_>>(), [(&[][..], "section"), (&[0][..], "h1"), (&[1][..], "div")]);
        let text = all[1].text.as_ref().unwrap();
        assert_eq!((text.words.as_str(), text.size, text.line, text.weight, text.color, text.behind), ("Fish & chips", 20., 30., 600., [255, 0, 0, 255], [0; 4]));
        assert!(text.at[2] < all[1].at[2], "the text's own place is narrower than its element's");
        assert_eq!(all.iter().map(|e| e.mark.as_deref()).collect::<Vec<_>>(), [None, None, Some("c4")]);
        assert_eq!((all[2].at, all[2].radius, all[2].text.as_ref().unwrap().behind), ([100., 40., 60., 20.], 6., [0, 255, 0, 255]));
        let img = image::open(&png).unwrap().to_rgba8();
        assert_eq!((img.dimensions(), img.get_pixel(399, 199).0[3], img.get_pixel(210, 100).0), ((400, 200), 0, [0, 255, 0, 255]), "twice its size, see-through where nothing is painted");
        // the other frame edited or moved: the same picture; this one, its style or its scheme: another
        let same = |h: &str| drawn_in(&kept, h, &dir, "a", false, false).unwrap().0 == png;
        assert!(same(&html.replace("other", "another").replace("at 300,0", "at 400,0")));
        assert!(!same(&html.replace(">ok<", ">no<")) && !same(&html.replace("600 20px", "500 20px")));
        let dark = drawn_in(&kept, html, &dir, "a", true, false).unwrap();
        assert_eq!(dark.1[1].text.as_ref().unwrap().color, [0, 0, 255, 255]);
        // kept: not drawn again until asked to
        std::fs::write(&png, "kept").unwrap();
        assert!(same(html) && std::fs::read(&png).unwrap() == b"kept");
        drawn_in(&kept, html, &dir, "a", false, true).unwrap();
        assert!(image::open(&png).is_ok());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing left beside the designs");
    }

    #[test]
    fn an_element_is_copied_with_its_styles_and_nothing_that_runs() {
        let html = "<style>p { color: red }</style><script>x()</script><section data-frame=\"f\"><p>a</p>\
<DIV class=card onclick=\"go()\" data-c=\"c1\"><a href=\" java&#x73;cript:x\" title='ok'>b</a><script>y()</script><template><i onload=z></template><img src=x.png /></DIV><p>c</p></section>\
<link rel=\"stylesheet\" href=\"s.css\"><style>b {}</style>";
        assert_eq!(element_html(html, "f", &[1]).unwrap(),
            "<style>p { color: red }</style>\n<DIV class=card><a title='ok'>b</a><img src=x.png/></DIV>\n<link rel=\"stylesheet\" href=\"s.css\">\n<style>b {}</style>\n");
        assert_eq!(element_html(html, "f", &[9]), None);
    }

    #[test]
    fn a_diagram_is_named_by_its_folder_and_carries_its_source() {
        assert_eq!([kind("systems/relay"), kind("databases/relay"), kind("phone/notes")],
            [(Kind::System, "relay"), (Kind::Database, "relay"), (Kind::Canvas, "phone/notes")]);
        assert_eq!(source("<p>a</p><script type=\"text/sql\">\nCREATE TABLE a(b < 3);\n</script>"), Some(("SQL", "CREATE TABLE a(b < 3);\n".into())));
        assert_eq!(source("<script>x()</script><style type=\"text/sql\"></style>"), None);
    }

    #[test]
    fn the_database_and_the_files_stay_one() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Designs::open(d.path()).unwrap();
        assert_eq!(s.write("app/home", HOME.into(), "claude", None).unwrap().version, 1);
        assert_eq!(std::fs::read_to_string(d.path().join("app/home.mled")).unwrap(), HOME);
        assert!(s.write("bad", "<!--\nhome 1x1 at 0,0\n-->\n<p>no frame</p>".into(), "claude", None).is_err());

        // a save made from an older version is refused
        s.write("app/home", HOME.replace("Welcome", "Hello"), "codex", Some(1)).unwrap();
        assert!(s.write("app/home", HOME.into(), "agy", Some(1)).unwrap_err().contains("version 2"));

        // the file edited outside mallee: a new version by "file"; opened again unchanged: none
        std::fs::write(d.path().join("app/home.mled"), HOME.replace("Welcome", "Hi there")).unwrap();
        let s = Designs::open(d.path()).unwrap();
        let now = s.read("app/home").unwrap().unwrap();
        assert_eq!((now.version, now.by.as_str()), (3, "file"));
        assert_eq!(Designs::open(d.path()).unwrap().read("app/home").unwrap().unwrap().version, 3);
        assert_eq!(s.search(&["THERE".into()]).unwrap().len(), 1);
        assert_eq!(s.version("app/home", 2).unwrap().unwrap().html, HOME.replace("Welcome", "Hello"));
        assert_eq!(s.history("app/home").unwrap().len(), 3);

        // its file taken away: gone from the list, its history kept
        std::fs::remove_file(d.path().join("app/home.mled")).unwrap();
        let s = Designs::open(d.path()).unwrap();
        assert!(s.list().unwrap().is_empty() && s.history("app/home").unwrap().len() == 3);
    }

    #[test]
    fn comments_mark_their_element_and_stay_on_the_frame_when_it_goes() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Designs::open(d.path()).unwrap();
        s.write("home", HOME.into(), "claude", None).unwrap();
        let a = s.comment("home", "home", &[0], "warmer?", "you", 1).unwrap();
        let html = std::fs::read_to_string(s.file("home")).unwrap();
        assert!(html.contains(&format!("<h1 data-c=\"c{a}\" class=\"title\">")), "{html}");
        // only that element is marked; a self-closing tag keeps its />
        assert_eq!(html.matches("data-c=").count(), 1);
        assert!(s.comment("home", "home", &[0], "stale", "you", 1).unwrap_err().contains("version 2"));
        let b = s.comment("home", "home", &[0], "and bigger", "codex", 2).unwrap();
        assert_eq!(s.read("home").unwrap().unwrap().version, 2, "a mark there already: no new version");
        let br = s.comment("home", "home", &[2, 1, 0], "drop it", "you", 2).unwrap();
        assert!(std::fs::read_to_string(s.file("home")).unwrap().contains(&format!("<br data-c=\"c{br}\"/>")));
        let cs = s.comments(Some("home")).unwrap();
        assert_eq!(cs.iter().map(|c| (c.id, c.mark.clone(), c.detached)).collect::<Vec<_>>(),
            vec![(a, format!("c{a}"), false), (b, format!("c{a}"), false), (br, format!("c{br}"), false)]);

        // the marked heading copied into the other frame: still attached on home, as it is still there
        let html = std::fs::read_to_string(s.file("home")).unwrap();
        let h1 = &html[html.find("<h1").unwrap()..html.find("</h1>").unwrap() + 5];
        std::fs::write(s.file("home"), html.replace("<p>quiet</p>", &format!("<p>quiet</p>{h1}"))).unwrap();
        let s = Designs::open(d.path()).unwrap();
        assert!(s.comments(Some("home")).unwrap().iter().all(|c| !c.detached));

        // an agent rewrites the heading on home: its comments stay on the frame, detached, though the copy keeps the mark
        let html = std::fs::read_to_string(s.file("home")).unwrap();
        let cut = html.find("<h1").unwrap()..html.find("</h1>").unwrap() + 5;
        std::fs::write(s.file("home"), format!("{}<h2>Hi</h2>{}", &html[..cut.start], &html[cut.end..])).unwrap();
        let mut s = Designs::open(d.path()).unwrap();
        let cs = s.comments(Some("home")).unwrap();
        assert_eq!(cs.iter().map(|c| (c.frame.as_str(), c.detached)).collect::<Vec<_>>(), vec![("home", true), ("home", true), ("home", false)]);
        s.resolve(a).unwrap();
        assert_eq!(s.comments(None).unwrap().len(), 2);

        // a reply joins its comment's thread, detached or not, and leaves the design alone
        let v = s.read("home").unwrap().unwrap().version;
        let r = s.reply("home", b, "made it bigger", "claude").unwrap();
        let ids = |cs: &[Comment]| threads(cs).iter().map(|t| t.iter().map(|c| c.id).collect()).collect::<Vec<Vec<i64>>>();
        assert_eq!(ids(&s.comments(Some("home")).unwrap()), vec![vec![b, r], vec![br]]);
        // the same mark on another frame (an element copied there) is a thread of its own
        let copied = Comment { frame: "settings".into(), ..s.comments(Some("home")).unwrap()[0].clone() };
        assert_eq!(threads(&[s.comments(Some("home")).unwrap()[0].clone(), copied]).len(), 2);
        let on = s.comments(Some("home")).unwrap().into_iter().find(|c| c.id == r).unwrap();
        assert_eq!((on.frame.as_str(), on.mark, on.detached), ("home", format!("c{a}"), true));
        assert_eq!(s.read("home").unwrap().unwrap().version, v);
        assert!(s.reply("home", a, "resolved already", "claude").is_err());
        assert!(s.reply("other", br, "wrong design", "claude").is_err());
        std::fs::remove_file(s.file("home")).unwrap();
        let mut s = Designs::open(d.path()).unwrap();
        assert!(s.reply("home", br, "its design is gone", "claude").is_err());
    }

    #[test]
    fn a_comment_on_a_whole_frame_marks_the_frame_and_stays_attached() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Designs::open(d.path()).unwrap();
        s.write("home", HOME.into(), "claude", None).unwrap();
        let a = s.comment("home", "settings", &[], "too quiet", "you", 1).unwrap();
        assert!(std::fs::read_to_string(s.file("home")).unwrap().contains(&format!("<section data-c=\"c{a}\" data-frame=\"settings\">")));
        let r = s.reply("home", a, "louder now", "claude").unwrap();
        let open = s.comments(Some("home")).unwrap();
        assert_eq!(threads(&open).iter().map(|t| t.iter().map(|c| (c.id, c.frame.as_str(), c.detached)).collect()).collect::<Vec<Vec<_>>>(),
            vec![vec![(a, "settings", false), (r, "settings", false)]]);
    }

    #[test]
    fn text_is_edited_in_place_frames_added_and_writes_found_on_their_frame() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Designs::open(d.path()).unwrap();
        let html = HOME.replace("<h1 class=\"title\">Welcome</h1>", "<h1 class=\"title\">\n    Welcome\n  </h1>");
        s.write("home", html, "claude", None).unwrap();
        // its text alone, the whitespace around it kept, what it says escaped
        assert!(s.set_text("home", "home", &[0], "Hello", "x", "you", 1).unwrap_err().contains("reads differently"), "not what was seen there");
        let v = s.set_text("home", "home", &[0], "Welcome", " Hi <you> & me ", "you", 1).unwrap();
        assert!(v.html.contains("<h1 class=\"title\">\n    Hi &lt;you&gt; &amp; me\n  </h1>"), "{}", v.html);
        assert_eq!((v.version, v.by.as_str()), (2, "you"));
        let seen = "Hi  <you>\n& me";
        assert_eq!(s.set_text("home", "home", &[0], seen, "Hi <you> & me", "you", 2).unwrap().version, 2, "the same text: no new version");
        assert!(s.set_text("home", "home", &[0], seen, "x", "you", 1).unwrap_err().contains(" now, not "));
        // an element holding elements, or none (an img), is not edited here
        assert!(s.set_text("home", "home", &[2], "", "x", "you", 2).unwrap_err().contains("<ul> holds more than text"));
        assert!(s.set_text("home", "home", &[1], "", "x", "you", 2).is_err());
        assert!(s.set_text("home", "settings", &[0], "quiet", "loud", "you", 2).unwrap().html.contains("<p>loud</p>"));

        // a frame: a header line and an empty element, read back as a frame
        let v = s.add_frame("home", &Frame { name: "card".into(), width: 390, height: 844, x: 2500, y: -40 }, "you", 3).unwrap();
        assert_eq!(frames(&v.html).unwrap().last(), Some(&Frame { name: "card".into(), width: 390, height: 844, x: 2500, y: -40 }));
        assert!(v.html.ends_with("<section data-frame=\"card\"></section>\n"));
        let f = |n: &str| Frame { name: n.into(), width: 10, height: 10, x: 0, y: 0 };
        assert!(s.add_frame("home", &f("card"), "you", 4).unwrap_err().contains("already"));
        assert!(s.add_frame("home", &f("two words"), "you", 4).is_err());
        assert!(s.add_frame("home", &f("late"), "you", 3).unwrap_err().contains(" now, not "));
        // a design with no header is given one
        s.write("bare", "<p>hi</p>".into(), "you", None).unwrap();
        let v = s.add_frame("bare", &f("a"), "you", 1).unwrap();
        assert_eq!(frames(&v.html).unwrap(), vec![f("a")]);

        // a body element of that name, though the header does not list it, is a frame already
        std::fs::write(s.file("bare"), "<!--\na 10x10 at 0,0\n-->\n<p>hi</p>\n<section data-frame=\"a\"></section>\n<div data-frame=\"b\"></div>").unwrap();
        assert!(s.add_frame("bare", &f("b"), "you", 3).unwrap_err().contains("already"));
        // a file saved outside mallee and not yet taken in (here, as it is no UTF-8 text) is never written over
        std::fs::write(s.file("bare"), b"<p>\xff</p>").unwrap();
        assert!(s.add_frame("bare", &f("c"), "you", 3).unwrap_err().contains("changed just now"));
        assert_eq!(std::fs::read(s.file("bare")).unwrap(), b"<p>\xff</p>");

        // a paragraph left open is closed by a block, as a browser does; a < before a space is text; entities read as text
        s.write("open", "<div data-frame=\"f\"><p>Lead<div>First</div><div>2 < 3 &amp; 4</div></div>".into(), "you", None).unwrap();
        assert_eq!(element_name(&s.read("open").unwrap().unwrap().html, "f", &[1]).as_deref(), Some("div"));
        assert!(s.set_text("open", "f", &[1], "First", "One", "you", 1).unwrap().html.contains("<div>One</div><div>2 < 3"));
        assert!(s.set_text("open", "f", &[2], "2 < 3 & 4", "2 < 4", "you", 2).unwrap().html.contains("<div>2 &lt; 4</div>"));
        assert_eq!(decoded("a &amp; b &#x41;&#66; &lt;é&amp &nbsp; &ééééééééééé; &mdash;"), "a & b AB <é&amp \u{a0} &ééééééééééé; \u{e000}&mdash;\u{e001}");
        let shown = |ours: &str, seen: &str| shows(&decoded(ours).chars().collect::<Vec<_>>(), &seen.chars().collect::<Vec<_>>());
        assert!(shown("Terms &DoubleRightArrow; FAQ", "Terms ⇒ FAQ") && shown("AT&T; Verizon", "AT&T; Verizon") && !shown("x &zz; y", "x ff y"));
        s.write("ent", "<h1 data-frame=\"f\">Cost &mdash; details</h1>".into(), "you", None).unwrap();
        assert!(s.set_text("ent", "f", &[], "Cost — details", "Cost", "you", 1).is_ok(), "an entity not decoded here stands for what the browser showed");
        assert!(s.set_text("ent", "f", &[], "Price", "x", "you", 2).is_err());
        // a <template>'s insides are no element of the page: its <hr> closes no <p>
        s.write("tpl", "<div data-frame=\"f\"><p>Title<template><hr></template></p><div>Price</div></div>".into(), "you", None).unwrap();
        assert_eq!(element_name(&s.read("tpl").unwrap().unwrap().html, "f", &[1]).as_deref(), Some("div"));
        assert_eq!(element_name(&s.read("tpl").unwrap().unwrap().html, "f", &[0, 0, 0]), None);
        // no-break spaces around a text are its own: edited twice, not doubled
        s.write("nb", "<b data-frame=\"f\">\u{a0}Sale\u{a0}</b>".into(), "you", None).unwrap();
        s.set_text("nb", "f", &[], "\u{a0}Sale\u{a0}", "\u{a0}Offer\u{a0}", "you", 1).unwrap();
        assert!(s.set_text("nb", "f", &[], "\u{a0}Offer\u{a0}", "\u{a0}Offer!\u{a0}", "you", 2).unwrap().html.contains(">\u{a0}Offer!\u{a0}</b>"));
        // a stray </p> is an empty <p> to a browser: what follows is where the browser has it, and it is no element to mark
        s.write("stray", "<div data-frame=\"f\"><p>Same<div>Same</div></p><div>Same</div><menu><li>a<menu><li>b</menu></menu></div>".into(), "you", None).unwrap();
        let html = s.read("stray").unwrap().unwrap().html;
        assert_eq!([1, 2, 3, 4].map(|k| element_name(&html, "f", &[k])), [Some("div".into()), Some("/p".into()), Some("div".into()), Some("menu".into())]);
        assert!(s.comment("stray", "f", &[2], "x", "you", 1).is_err());
        assert!(s.set_text("stray", "f", &[3], "Same", "Third", "you", 1).unwrap().html.ends_with("</p><div>Third</div><menu><li>a<menu><li>b</menu></menu></div>"));
        assert_eq!(element_name(&html, "f", &[4, 0, 0]).as_deref(), Some("menu"), "an <li> in a nested <menu> is that menu's");

        // lines written found where they are in one frame alone
        let html = s.read("home").unwrap().unwrap().html;
        let lines = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(frames_of(&html, &lines(&["<p>loud</p>", "</section>", "Hi &lt;you&gt; &amp; me"])), vec!["settings", "home"]);
        assert!(frames_of(&html, &lines(&[".a > .b { gap: var(--gap) }"])).is_empty(), "styles are in no frame");
        let between = html.replace("</section>\n<section data-frame=\"settings\">", "</section>\n<!-- between them -->\n<section data-frame=\"settings\">");
        assert!(frames_of(&between, &lines(&["<!-- between them -->"])).is_empty(), "after a frame's end tag is outside it");
    }

    #[test]
    fn odd_html_is_read_as_a_browser_would_and_outside_edits_are_never_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Designs::open(d.path()).unwrap();
        // a value that says data-frame is no frame; unquoted values count; a mark goes before them all
        let html = "<p title=' data-frame=\"f\"'>no</p><div data-frame=f><img src=/img/><i data-c=\"c1\"></i>\
<style>.x:after{content:\"</stylesheet><b>\"}</style><button>Go</button></div>";
        s.write("odd", html.into(), "you", None).unwrap();
        s.comment("odd", "f", &[0], "src kept", "you", 1).unwrap();
        let now = s.read("odd").unwrap().unwrap().html;
        assert!(now.contains("<div data-frame=f><img data-c=\"c2\" src=/img/>"), "the c1 already there is not taken again: {now}");
        s.comment("odd", "f", &[3], "the button, not the css", "you", 2).unwrap();
        assert!(s.read("odd").unwrap().unwrap().html.contains("<button data-c=\"c3\">Go"));
        // a tag the text ends inside of is no element
        s.write("cut", "<div data-frame=\"f\"><b title=\"é".into(), "you", None).unwrap();
        assert!(s.comment("cut", "f", &[0], "x", "you", 1).is_err());

        // an open handle: the file edited since is taken in before a write or comment, so a stale one is refused
        std::fs::write(s.file("odd"), "<p>by hand</p>").unwrap();
        assert!(s.write("odd", "<p>mine</p>".into(), "you", Some(3)).unwrap_err().contains("version 4"));
        assert_eq!(s.read("odd").unwrap().unwrap().html, "<p>by hand</p>");
    }
}
