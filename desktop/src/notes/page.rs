//! What a note's text and its comments become on the page: blocks of Markdown, and where each comment's words are.
use jiff::{Timestamp, ToSpan, Zoned};
use mallee::{notes::Comment, transcript};
use std::ops::Range;

#[derive(Debug, PartialEq)]
pub(super) enum Kind {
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
pub(super) struct Block {
    pub kind: Kind,
    pub text: String,
}

// ponytail: the Markdown agents write in notes; images and nested quotes show as their text.
pub(super) fn blocks(body: &str) -> Vec<Block> {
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
pub(super) fn cells(table: &str) -> Vec<Vec<&str>> {
    table
        .lines()
        .map(|row| row.trim_matches('|').split('|').map(str::trim).collect::<Vec<_>>())
        .filter(|row| !row.iter().all(|c| !c.is_empty() && c.chars().all(|c| matches!(c, '-' | ':'))))
        .collect()
}

/// A block's words as `thread::marked` shows them.
fn words(text: &str) -> String {
    let mut words = String::new();
    transcript::inline(text, |part, _, _| words.push_str(part));
    words
}

/// The comments on the same words, the first and its replies.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Talk {
    /// The block it is on and the words there; none when the note no longer says them.
    pub at: Option<(usize, Range<usize>)>,
    pub comments: Vec<Comment>,
}

pub(super) fn talks(blocks: &[Block], comments: Vec<Comment>) -> Vec<Talk> {
    let same = |s: &str| s.replace(['\u{a0}', '\n'], " ");
    let texts: Vec<String> = blocks.iter().map(|b| same(&words(&b.text))).collect();
    // The page counts a quote's occurrences over its whole text; one edited away falls back to the first.
    let find = |quote: &str, occurrence: usize| {
        let hits: Vec<_> = texts
            .iter()
            .enumerate()
            .filter(|_| !quote.is_empty())
            .flat_map(|(i, text)| text.match_indices(quote).map(move |(at, _)| (i, at..at + quote.len())))
            .collect();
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
        let at = first.and_then(|first| {
            find(same(&words(&c.quote)).trim(), c.occurrence as usize).or_else(|| find(same(&words(first)).trim(), 0))
        });
        out.push(Talk { at, comments: vec![c] });
    }
    out
}

/// When a note was written, as the frames say it; with `clock`, today's by the time of day. Empty when not known.
pub(super) fn when(at: i64, now: &Zoned, clock: bool) -> String {
    let Some(then) = Timestamp::from_second(at).ok().filter(|_| at > 0).map(|t| t.to_zoned(now.time_zone().clone())) else {
        return String::new();
    };
    let (day, today) = (then.date(), now.date());
    let minutes = (now.timestamp().as_second() - at) / 60;
    if day >= today {
        return match minutes {
            _ if clock => then.strftime("Today, %-H:%M").to_string(),
            ..1 => "just now".into(),
            1..60 => format!("{minutes} min ago"),
            _ => format!("{} hr ago", minutes / 60),
        };
    }
    let since = |days: i64| today.checked_sub(days.days()).is_ok_and(|d| day >= d);
    let format = if since(1) {
        "Yesterday"
    } else if since(6) {
        "%A"
    } else if day.year() == today.year() {
        "%-d %b"
    } else {
        "%-d %b %Y"
    };
    then.strftime(format).to_string()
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
    fn times_read_as_the_frames_say_them() {
        let now: Zoned = "2026-12-21T09:41:00[UTC]".parse().unwrap();
        let at = |s: &str| s.parse::<Timestamp>().unwrap().as_second();
        for (then, clock, said) in [
            ("2026-12-21T09:17:00Z", false, "24 min ago"),
            ("2026-12-21T09:17:00Z", true, "Today, 9:17"),
            ("2026-12-21T07:40:00Z", false, "2 hr ago"),
            ("2026-12-20T23:50:00Z", false, "Yesterday"),
            ("2026-12-18T10:00:00Z", true, "Friday"),
            ("2026-12-14T10:00:00Z", false, "14 Dec"),
            ("2025-12-14T10:00:00Z", false, "14 Dec 2025"),
        ] {
            assert_eq!(when(at(then), &now, clock), said);
        }
        assert_eq!(when(0, &now, false), "");
    }
}
