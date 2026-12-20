//! The parts of a conversation shared by the terminal and desktop, before line wrapping or styling.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Inline { Text, Code, Link }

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
                    span(&rest[..open], Inline::Text, bold);
                    span(&rest[open + 1..mid], Inline::Link, bold);
                    rest = &rest[mid + close + 1..];
                }
                span(rest, Inline::Text, bold);
            }
        }
    }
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
    let t = line.trim().trim_matches('`');
    let t = t.strip_suffix(')').and_then(|r| r.rsplit_once("](")).map_or(t, |(text, path)| {
        if text.trim_start_matches('!').starts_with('[') { path } else { t }
    });
    dropped_image(t)
}

pub fn dropped_image(text: &str) -> Option<String> {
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
    (!path.contains('\n') && crate::readers::is_image(&path) && std::path::Path::new(&path).is_file()).then_some(path)
}
