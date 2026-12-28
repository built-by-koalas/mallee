//! The parts of a conversation shared by the terminal, the browser and the phone, before line wrapping or styling.

use crate::types::Turn;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Inline { Text, Italic, Code, Link }

/// A line of Markdown, with the bold state of each run.
pub fn inline<'a>(l: &'a str, mut span: impl FnMut(&'a str, Inline, bool)) {
    // bold runs across code: **`a` b** is bold throughout, the code in it too
    let mut bold = false;
    for (i, part) in l.split('`').enumerate() {
        if i % 2 == 1 {
            span(part, Inline::Code, bold);
        } else {
            for (j, p) in part.split("**").enumerate() {
                bold ^= j > 0;
                // a link [words](where) is its words, underlined
                let mut rest = p;
                while let Some(mid) = rest.find("](") {
                    let (Some(open), Some(close)) = (rest[..mid].rfind('['), rest[mid..].find(')')) else { break };
                    italics(&rest[..open], bold, &mut span);
                    span(&rest[open + 1..mid], Inline::Link, bold);
                    rest = &rest[mid + close + 1..];
                }
                italics(rest, bold, &mut span);
            }
        }
    }
}

/// Words between single stars are slanted, the stars gone. Only where both clearly are marks: a space or a bracket
/// before the first and a letter or a number after it, and the other way round behind. So "2*3*4", "5 * 3", "*.ts" and
/// "src/*/*.rs" stand as they are. No character an agent said may vanish: what reads like a command between two stars
/// ("*rs -o -name b*") keeps them.
fn italics<'a>(text: &'a str, bold: bool, span: &mut impl FnMut(&'a str, Inline, bool)) {
    let opens = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '"' | '—' | '“'));
    let closes = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '"' | '—' | '”'));
    // in doubt, as written: a flag, or what a path, a name in code or a shell is made of
    let command = |said: &str| said.contains(['/', '\\', '_', '|', '$', '=', '<', '>', '~', '&']) || said.split_whitespace().any(|word| word.starts_with('-'));
    let (mut done, mut from) = (0, 0);
    while let Some(at) = text[from..].find('*').map(|i| from + i) {
        from = at + 1;
        if !opens(text[..at].chars().next_back()) || !text[from..].starts_with(char::is_alphanumeric) { continue; }
        // the next star or none: one that can't close is not reached past
        let Some(end) = text[from..].find('*').map(|i| from + i)
            .filter(|&end| !text[..end].ends_with(char::is_whitespace) && closes(text[end + 1..].chars().next()) && !command(&text[from..end])) else { continue };
        if done < at { span(&text[done..at], Inline::Text, bold); }
        span(&text[from..end], Inline::Italic, bold);
        (done, from) = (end + 1, end + 1);
    }
    if done == 0 || done < text.len() { span(&text[done..], Inline::Text, bold); }
}

/// A longer outer fence can contain shorter examples, even during streaming.
pub fn fence_info<'a>(line: &'a str, open: &mut String) -> Option<&'a str> {
    let t = line.trim_start();
    let marker = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = t.trim_start_matches(marker);
    let run = &t[..t.len() - rest.len()];
    if run.len() < 3 { return None; }
    if open.is_empty() {
        if marker == '`' && rest.contains('`') { return None; }
        open.push_str(run);
    } else if run.starts_with(open.as_str()) && rest.trim().is_empty() {
        open.clear();
    } else {
        return None;
    }
    Some(rest.trim())
}

/// "12. text" or "3) text": its number and its text.
pub fn numbered(t: &str) -> Option<(&str, &str)> {
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    let rest = &t[digits..];
    (digits > 0 && (rest.starts_with(". ") || rest.starts_with(") "))).then(|| (&t[..digits + 1], &rest[2..]))
}

/// The image a reply's line is, alone on it: its path bare or in backticks, or a markdown link or image to it.
pub fn reply_image(line: &str) -> Option<String> {
    reply_image_path(line).filter(|p| std::path::Path::new(p).is_file())
}

/// Parse without looking on disk so the viewer can resolve a relative path in its checkout.
pub fn reply_image_path(line: &str) -> Option<String> {
    let t = line.trim().trim_matches('`');
    let t = t.strip_suffix(')').and_then(|r| r.rsplit_once("](")).map_or(t, |(text, path)| {
        if text.trim_start_matches('!').starts_with('[') { path } else { t }
    });
    image_path(t)
}

pub fn dropped_image(text: &str) -> Option<String> {
    image_path(text).filter(|p| std::path::Path::new(p).is_file())
}

fn image_path(text: &str) -> Option<String> {
    let t = text.trim();
    let t = t.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')).or_else(|| t.strip_prefix('"').and_then(|t| t.strip_suffix('"'))).unwrap_or(t);
    let path = if let Some(uri) = t.strip_prefix("file://").filter(|u| u.starts_with('/')) {
        let mut bytes = uri.bytes();
        let mut path = Vec::new();
        while let Some(byte) = bytes.next() {
            path.push(if byte == b'%' {
                let hi = (bytes.next()? as char).to_digit(16)?;
                let lo = (bytes.next()? as char).to_digit(16)?;
                (hi * 16 + lo) as u8
            } else { byte });
        }
        String::from_utf8(path).ok()?
    } else { t.replace("\\ ", " ") };
    (!path.contains('\n') && crate::readers::is_image(&path)).then_some(path)
}

/// Counts in order of first use. Keep failures distinct even when a summary is clipped.
pub struct ToolCounts {
    pub kinds: Vec<(String, usize)>,
    pub add: u64,
    pub del: u64,
    pub failed: usize,
    pub thought: bool,
    pub edits: bool,
}

pub fn tool_skipped(t: &Turn) -> bool {
    matches!(t.status.as_str(), "rejected" | "interrupted")
}

/// A saved tool label describes the request in the past tense, even after No.
pub(crate) fn rejected_tool(t: &Turn) -> String {
    if let Some(command) = t.text.strip_prefix("Ran ").or_else(|| t.text.strip_prefix("You refused ")) {
        let why = if t.refused_by_user { "Not run, the person refused it" } else { "Not run" };
        return format!("{why}: {command}");
    }
    if t.is_edit() || t.text == "Rejected edit" {
        let why = if t.refused_by_user { "Edit refused by the person" } else { "Rejected edit" };
        return match std::path::Path::new(&t.file).file_name() {
            Some(file) => format!("{why}: {}", file.to_string_lossy()),
            None => why.into(),
        };
    }
    if t.refused_by_user { return format!("Refused by the person: {}", t.text); }
    if t.name.is_empty() { t.text.clone() } else { format!("Rejected: {}", t.text) }
}

/// Codex can record the wrapper without an extractable shell command.
pub fn tool_label(t: &Turn) -> &str {
    match t.text.as_str() {
        "Used exec" | "Used exec_command" | "Used shell_command" => "Ran a command",
        text => text,
    }
}

pub fn tool_counts(steps: &[&Turn]) -> ToolCounts {
    let mut kinds: Vec<(String, usize)> = Vec::new();
    let (mut add, mut del, mut failed, mut thought, mut edits) = (0u64, 0u64, 0, false, false);
    let mut count = |key: String| match kinds.iter_mut().find(|k| k.0 == key) {
        Some(k) => k.1 += 1,
        None => kinds.push((key, 1)),
    };
    for t in steps {
        if t.kind == "thought" {
            thought = true;
            continue;
        }
        // what a tool showed (a browser's screenshot): counted, drawn only when the fold is opened
        if t.kind == "image" {
            count("showed".into());
            continue;
        }
        if tool_skipped(t) {
            count(t.status.clone());
            continue;
        }
        failed += usize::from(t.status == "error");
        if t.is_edit() && t.status != "ok" {
            if t.status != "error" { count("unconfirmed".into()); }
            continue;
        }
        let verb = tool_label(t).split(' ').next().unwrap_or("");
        for w in t.text.split(' ') {
            if let Some(n) = w.strip_prefix('+').and_then(|n| n.parse::<u64>().ok()) {
                add = add.saturating_add(n);
            } else if let Some(n) = w.strip_prefix('−').and_then(|n| n.parse::<u64>().ok()) {
                del = del.saturating_add(n);
            }
        }
        match verb {
            "Read" => count("read".into()),
            "Edited" | "Wrote" | "Updated" | "Created" => {
                edits |= matches!(verb, "Edited" | "Updated");
                count("edited".into())
            }
            "Ran" => count("ran".into()),
            "Searched" | "Grep" | "Glob" => count("searched".into()),
            "Listed" => count("listed".into()),
            "Fetched" => count("fetched".into()),
            "Used" => {
                // "Used the skill mallee-sub" is the mallee-sub skill
                if let Some(skill) = t.text.strip_prefix("Used the skill ") {
                    count(format!("used the {} skill", skill.trim()))
                } else {
                    let what = t.text.rsplit(" of ").next().filter(|_| t.text.contains(" of ")).unwrap_or_else(|| t.text.trim_start_matches("Used ").split(' ').next().unwrap_or(""));
                    count(format!("used {what}"))
                }
            }
            "" => {}
            other => count(format!("used {other}")),
        }
    }
    ToolCounts { kinds, add, del, failed, thought, edits }
}

/// The lines an edit added and removed.
pub fn diff_totals(t: &Turn) -> (u64, u64) {
    if let Some(totals) = &t.truncated_patch_totals {
        return **totals;
    }
    if !t.patch.is_empty() {
        return t.patch.lines().fold((0, 0), |(add, del), line| {
            (add + u64::from(line.starts_with('+')), del + u64::from(line.starts_with('-')))
        });
    }
    let counts = tool_counts(&[t]);
    if counts.add == 0 && counts.del == 0 { (t.wrote.len() as u64, 0) } else { (counts.add, counts.del) }
}

/// A file a thread changed, and by how many lines where its transcript says.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Changed {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed: Option<u64>,
}

/// The files these turns edited, in the order first touched, those under `cwd` by their path in it. Only what
/// the agent's own edits say: a command can change files too.
pub fn files_changed<'a>(turns: impl IntoIterator<Item = &'a Turn>, cwd: &str) -> Vec<Changed> {
    let mut all: Vec<Changed> = Vec::new();
    let mut add = |path: &str, counts: Option<(u64, u64)>| {
        let path = std::path::Path::new(path).strip_prefix(cwd).ok().and_then(|p| p.to_str()).filter(|p| !cwd.is_empty() && !p.is_empty()).unwrap_or(path);
        let i = all.iter().position(|f| f.path == path).unwrap_or_else(|| {
            all.push(Changed { path: path.into(), added: Some(0), removed: Some(0) });
            all.len() - 1
        });
        let sum = |a: Option<u64>, b: Option<u64>| Some(a?.saturating_add(b?));
        (all[i].added, all[i].removed) = (sum(all[i].added, counts.map(|c| c.0)), sum(all[i].removed, counts.map(|c| c.1)));
    };
    for t in turns.into_iter().filter(|t| t.is_edit() && t.status == "ok") {
        if t.files.is_empty() {
            if !t.file.is_empty() { add(&t.file, Some(diff_totals(t))); }
            continue;
        }
        // several files in one patch: each one's lines are under its name, unless the patch was cut
        let whole = t.truncated_patch_totals.is_none() && !t.patch.is_empty();
        let mut counts: std::collections::HashMap<&str, (u64, u64)> = Default::default();
        let mut file = "";
        for line in patch_lines(&t.patch) {
            match line {
                PatchLine::File(f) => file = f,
                PatchLine::Line { sign: "+", .. } => counts.entry(file).or_default().0 += 1,
                PatchLine::Line { sign: "-", .. } => counts.entry(file).or_default().1 += 1,
                _ => {}
            }
        }
        for f in &t.files { add(f, whole.then(|| counts.get(f.as_str()).copied().unwrap_or_default())); }
    }
    all
}

#[test]
fn a_threads_files_are_its_own_edits_with_only_counts_that_are_known() {
    let edit = |file: &str, patch: &str| Turn { kind: "tool".into(), status: "ok".into(), text: "Edited".into(), file: file.into(), patch: patch.into(), ..Default::default() };
    let both = Turn { files: vec!["a.rs".into(), "b.rs".into()], ..edit("", "*** a.rs\n+x\n*** b.rs\n-y\n-z") };
    let cut = Turn { truncated_patch_totals: Some(Box::new((900, 3))), ..both.clone() };
    let refused = Turn { status: "rejected".into(), ..edit("/w/no.rs", "+x") };
    let file = |path: &str, n: Option<(u64, u64)>| Changed { path: path.into(), added: n.map(|n| n.0), removed: n.map(|n| n.1) };
    let turns = [edit("/w/a.rs", "@@ -1 +1 @@\n+one\n-two"), both, refused, edit("/other/c.rs", "+x")];
    assert_eq!(files_changed(&turns, "/w"), [file("a.rs", Some((2, 1))), file("b.rs", Some((0, 2))), file("/other/c.rs", Some((1, 0)))]);
    assert_eq!(files_changed([&turns[0], &cut], "/w"), [file("a.rs", None), file("b.rs", None)]);
}

#[derive(Debug, PartialEq, Eq)]
pub enum PatchLine<'a> {
    File(&'a str),
    Gap,
    Line { number: Option<u64>, sign: &'a str, body: &'a str },
}

/// Claude supplies hunk offsets. Codex supplies file names and often no offsets.
pub fn patch_lines(patch: &str) -> Vec<PatchLine<'_>> {
    let mut rows = Vec::new();
    let mut offsets = None;
    let mut hunk = false;
    for line in patch.lines() {
        if let Some(file) = line.strip_prefix("*** ") {
            rows.push(PatchLine::File(file));
            offsets = None;
            hunk = false;
        } else if let Some(header) = line.strip_prefix("@@") {
            if hunk { rows.push(PatchLine::Gap); }
            hunk = true;
            let mut fields = header.split_whitespace();
            let mut start = |sign| fields.next()?.strip_prefix(sign)?.split(',').next()?.parse::<u64>().ok();
            offsets = start('-').zip(start('+'));
        } else {
            hunk = true;
            let (sign, body) = if line.starts_with(['-', '+', ' ']) { line.split_at(1) } else { ("", line) };
            let number = offsets.as_mut().map(|(old, new)| {
                let n = if sign == "-" { *old } else { *new };
                if sign != "+" { *old = old.saturating_add(1); }
                if sign != "-" { *new = new.saturating_add(1); }
                n
            });
            rows.push(PatchLine::Line { number, sign, body });
        }
    }
    rows
}

/// The child's own words take precedence over a launch acknowledgement in its parent.
pub fn sub_reply<'a>(t: &'a Turn, own: &'a [Turn]) -> &'a str {
    own.iter().rev().find(|x| x.kind == "said").map(|x| x.text.as_str()).filter(|w| !w.trim().is_empty())
        .unwrap_or_else(|| if t.note.contains(':') || t.output.starts_with("Async agent launched") { "" } else { &t.output })
}

pub fn sub_stopped(t: &Turn, own: &[Turn]) -> bool {
    matches!(t.status.as_str(), "rejected" | "interrupted")
        || (t.output.starts_with("Async agent launched") && !t.note.is_empty() && !own.iter().any(|x| x.note == "handback"))
}

pub struct SubNews<'a> {
    /// which pane it is of, as `sub::id_of` says a pane; its name in old transcripts
    pub id: &'a str,
    pub name: &'a str,
    pub agent: &'a str,
    pub how: &'a str,
    pub body: Vec<&'a str>,
}

/// Where a sub stands by what mallee last told its parent of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubStanding {
    /// its question was answered, so it went on
    Working,
    Asks { text: String, options: Vec<String> },
    Replied(String),
    /// it ended, and why where that is known
    Failed(String),
    /// words of mallee's no rule here knows
    Other(String),
}

impl SubNews<'_> {
    pub fn standing(&self) -> SubStanding {
        if self.how.starts_with("replied") {
            SubStanding::Replied(self.body.join("\n").trim().into())
        } else if self.how.starts_with("asks") {
            let (mut text, mut options) = (Vec::new(), Vec::new());
            // the last line tells the parent agent how to answer: no part of the question
            for line in self.body.iter().take_while(|l| !l.starts_with("answer it (")) {
                match line.strip_prefix("  ").and_then(|s| s.split_once(' ')).filter(|(n, _)| n.parse::<usize>().ok() == Some(options.len() + 1)) {
                    Some((_, option)) => options.push(option.to_owned()),
                    None => text.push(*line),
                }
            }
            SubStanding::Asks { text: text.join("\n"), options }
        } else if self.how.contains("answered its question") {
            SubStanding::Working
        } else if self.how.starts_with("ended") {
            SubStanding::Failed(self.how.trim_start_matches("ended:").trim().into())
        } else {
            SubStanding::Other(self.how.into())
        }
    }
}

/// The subs a `mallee sub start` says it started, each its name and agent.
pub fn sub_starts(output: &str) -> Vec<(&str, &str)> {
    output.lines().filter_map(|line| {
        let (name, rest) = line.split_once(' ')?;
        let (agent, how) = rest.split_once(' ')?;
        (crate::mux::AGENTS.contains(&agent) && (how.starts_with("started on its task") || how.starts_with("started, and "))).then_some((name, agent))
    }).collect()
}

/// Whether a command starts several agents on one task, to compare them.
pub fn sub_compare(command: &str) -> bool {
    command.split_once("sub start ").and_then(|(_, rest)| rest.split_whitespace().next()).is_some_and(|agents| agents.contains(','))
}

/// An option as it reads, and whether its agent recommends it: only where its words say so.
pub fn recommended(option: &str) -> (&str, bool) {
    let at = option.len().saturating_sub("(recommended)".len());
    match option.get(at..) {
        Some(end) if end.eq_ignore_ascii_case("(recommended)") => (option[..at].trim_end(), true),
        _ => (option, false),
    }
}

/// Mallee delivers several helpers' replies or questions in a single [mallee] turn.
pub fn sub_news(text: &str) -> Vec<SubNews<'_>> {
    // "[s12] save codex replied:" carries a stable ID for the agent. Old transcripts say "s12 codex replied:".
    fn head(line: &str) -> Option<SubNews<'_>> {
        let (id, rest) = line.split_once(' ')?;
        let (name, rest, id) = if let Some(raw) = id.strip_prefix("[s").and_then(|s| s.strip_suffix(']')) {
            let hc = raw.strip_prefix('t').is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()));
            if raw.is_empty() || !(raw.bytes().all(|b| b.is_ascii_digit()) || hc || raw.contains(':')) { return None; }
            let (name, rest) = rest.split_once(' ')?;
            (name, rest, &id[1..id.len() - 1])
        } else if id.starts_with('s') && id.len() > 1 && id[1..].chars().all(|c| c.is_ascii_digit()) {
            (id, rest, id)
        } else { return None };
        let (agent, how) = rest.split_once([' ', ':'])?;
        let how = how.trim_start_matches(':').trim();
        if !crate::mux::AGENTS.contains(&agent) || !["replied:", "asks:", "ended:", "the person answered", "the manager answered", "the question is no longer visible"].iter().any(|s| how.starts_with(s)) { return None; }
        Some(SubNews { id, name, agent, how, body: Vec::new() })
    }
    let mut blocks = Vec::new();
    for line in text.lines().skip(1) {
        if let Some(h) = head(line) {
            blocks.push(h);
        } else if let Some(b) = blocks.last_mut() {
            b.body.push(line);
        }
    }
    blocks
}

/// Words a language keeps for itself, across the languages replies show most.
const KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "pub", "use", "mod", "impl", "struct", "enum", "trait", "match", "if", "else", "for", "while", "loop", "in",
    "return", "break", "continue", "def", "class", "import", "from", "as", "with", "try", "except", "finally", "raise", "lambda",
    "pass", "yield", "async", "await", "func", "package", "go", "defer", "chan", "select", "case", "switch", "default", "type",
    "interface", "var", "const", "function", "new", "this", "self", "export", "extends", "of", "do", "true", "false", "nil",
    "null", "None", "True", "False", "undefined", "static", "where", "dyn", "ref", "move", "unsafe", "and", "or", "not", "is",
    "then", "fi", "done", "echo", "local", "elif", "range", "map", "struct", "throw", "catch", "void", "int", "string", "bool",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Token { Plain, Keyword, String, Number, Call, Comment }

/// One word list for every language, with no state across lines.
pub fn code(line: &str, lang: &str, mut span: impl FnMut(String, Token)) {
    // prose has no keywords: "from" in a .txt or .md is a word
    if matches!(lang, "txt" | "text" | "md" | "markdown") {
        return span(line.to_string(), Token::Plain);
    }
    let hash = matches!(lang, "python" | "py" | "sh" | "bash" | "zsh" | "shell" | "ruby" | "rb" | "yaml" | "yml" | "toml" | "r" | "perl");
    let cs: Vec<char> = line.chars().collect();
    let mut plain = String::new();
    let mut i = 0;
    let mut push = |plain: &mut String, s: String, token| {
        if !plain.is_empty() {
            span(std::mem::take(plain), Token::Plain);
        }
        span(s, token);
    };
    while i < cs.len() {
        let c = cs[i];
        let rest = &cs[i..];
        // (// after a letter or a colon is a path's or an address's, not a comment's)
        let free = i == 0 || cs[i - 1].is_whitespace();
        if (free && rest.starts_with(&['/', '/'])) || (hash && c == '#') || rest.starts_with(&['-', '-', ' ']) && matches!(lang, "sql" | "lua" | "haskell") {
            push(&mut plain, rest.iter().collect(), Token::Comment);
            break;
        }
        if matches!(c, '"' | '\'' | '`') {
            let end = cs[i + 1..].iter().enumerate().find(|(k, ch)| **ch == c && cs[i + k] != '\\').map_or(cs.len(), |(k, _)| i + 2 + k);
            push(&mut plain, cs[i..end].iter().collect(), Token::String);
            i = end;
            continue;
        }
        if c.is_ascii_digit() && (i == 0 || !(cs[i - 1].is_alphanumeric() || cs[i - 1] == '_')) {
            let end = cs[i..].iter().position(|ch| !(ch.is_ascii_alphanumeric() || *ch == '.' || *ch == '_')).map_or(cs.len(), |k| i + k);
            push(&mut plain, cs[i..end].iter().collect(), Token::Number);
            i = end;
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let end = cs[i..].iter().position(|ch| !(ch.is_alphanumeric() || *ch == '_')).map_or(cs.len(), |k| i + k);
            let word: String = cs[i..end].iter().collect();
            if KEYWORDS.contains(&word.as_str()) {
                push(&mut plain, word, Token::Keyword);
            } else if cs.get(end).is_some_and(|ch| *ch == '(' || *ch == '!') {
                push(&mut plain, word, Token::Call);
            } else {
                plain.push_str(&word);
            }
            i = end;
            continue;
        }
        plain.push(c);
        i += 1;
    }
    if !plain.is_empty() {
        span(plain, Token::Plain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_between_single_stars_are_slanted_and_other_stars_stay() {
        let read = |l| {
            let mut out = Vec::new();
            super::inline(l, |part, kind, _| out.push((part, kind == super::Inline::Italic)));
            out
        };
        assert_eq!(read("a line says *rounded from 12.98*."), [("a line says ", false), ("rounded from 12.98", true), (".", false)]);
        assert_eq!(read("*all* of it"), [("all", true), (" of it", false)]);
        for plain in ["2*3*4", "5 * 3 * 2", "*.ts and *.js", "src/*/*.rs", "a * b", "**", "*not closed", "find *rs -name *.c or b*", "",
            "find -name *rs -o -name b*", "ls *md src/a*", "rm *log tmp_*", "cat *toml | grep b*"] {
            assert!(read(plain).iter().all(|(_, slanted)| !slanted), "{plain}");
            assert_eq!(read(plain).iter().map(|(p, _)| *p).collect::<String>(), plain.replace("**", ""), "{plain}");
        }
    }

    #[test]
    fn a_subs_start_and_standing_are_read_from_what_mallee_said() {
        let out = "carrying on x\nsave-claude claude started on its task in /w (branch save); mallee sub wait save-claude for its reply\ndocs agy started, and asks before it takes the task:\nlate pi started, and does not have its task yet: x\nit started on its task";
        assert_eq!(sub_starts(out), [("save-claude", "claude"), ("docs", "agy"), ("late", "pi")]);
        let news = sub_news("[mallee] x\n[s1] docs agy asks:\nWhich suite?\n  1 Unit\n  2 All\nanswer it (about its task): mallee sub answer s1 <number>\n[s2] log claude ended: lost connection\n[s3] t codex replied:\nDone.\n");
        assert_eq!(news.iter().map(SubNews::standing).collect::<Vec<_>>(), [
            SubStanding::Asks { text: "Which suite?".into(), options: vec!["Unit".into(), "All".into()] },
            SubStanding::Failed("lost connection".into()),
            SubStanding::Replied("Done.".into()),
        ]);
        assert_eq!(news.iter().map(|n| n.id).collect::<Vec<_>>(), ["s1", "s2", "s3"]);
        let updates = sub_news("[mallee] x\n[s1] one agy: the manager answered its question\n[s2] two codex: the question is no longer visible");
        assert_eq!(updates[0].standing(), SubStanding::Working);
        assert_eq!(updates[1].standing(), SubStanding::Other("the question is no longer visible".into()));
        assert_eq!(sub_news("[mallee] x\ns12 codex replied:\nDone.")[0].id, "s12");
        assert!(sub_compare("Ran mallee sub start claude,codex --name save fix it"));
        assert!(!sub_compare("Ran mallee sub start claude a; mallee sub start codex b"));
        assert_eq!((recommended("iOS (Recommended)"), recommended("Recommended by nobody")), (("iOS", true), ("Recommended by nobody", false)));
    }
}
