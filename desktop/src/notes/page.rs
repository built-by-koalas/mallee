//! Desktop-only helpers for selecting words in a note and formatting timestamps.
use jiff::{Timestamp, ToSpan, Zoned};
use mallee::notes::hits;
use std::ops::Range;

pub(super) const SEVERAL: &str = "A comment goes on words in one paragraph, heading or list item. Select less.";
pub(super) const CODE: &str = "Words in code and tables can’t be marked.";
pub(super) const CHANGED: &str = "These words changed since you selected them. Select them again; what you typed is kept.";

/// Words selected to comment on: where the drag began and where it is, each a block and a place in its words.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Picked {
    pub from: (usize, usize),
    pub to: (usize, usize),
    /// What the first block said then, to know it again when the note changes. None in code or a table.
    pub said: Option<String>,
}

impl Picked {
    /// The words in the note as it is now, or why a comment can't mark them.
    pub fn place(&self, texts: &[String]) -> Result<(usize, Range<usize>), &'static str> {
        let said = self.said.as_ref().ok_or(CODE)?;
        let mut same = texts.iter().enumerate().filter(|(_, text)| *text == said).map(|(i, _)| i);
        let block = match (same.next(), same.next()) {
            _ if texts.get(self.from.0) == Some(said) => self.from.0,
            (Some(only), None) => only,
            _ => return Err(CHANGED),
        };
        if self.from.0 != self.to.0 {
            return Err(SEVERAL);
        }
        let (start, end) = (self.from.1.min(self.to.1), self.from.1.max(self.to.1));
        let words = &said[start..end];
        let start = start + words.len() - words.trim_start().len();
        Ok((block, start..start + words.trim().len()))
    }

    pub fn is_empty(&self) -> bool {
        self.from == self.to || self.said.as_ref().is_some_and(|said| matches!(self.place(std::slice::from_ref(said)), Ok((_, r)) if r.is_empty()))
    }

    /// The words to draw as selected in a block.
    pub fn within(&self, block: usize, texts: &[String]) -> Option<Range<usize>> {
        match self.place(texts) {
            Ok((at, words)) => (at == block).then_some(words),
            Err(SEVERAL) => {
                let (first, last) = (self.from.min(self.to), self.from.max(self.to));
                let end = if block == last.0 { texts[block].floor_char_boundary(last.1) } else { texts[block].len() };
                let start = if block == first.0 { texts[block].floor_char_boundary(first.1) } else { 0 };
                ((first.0..=last.0).contains(&block) && start < end).then_some(start..end)
            }
            Err(_) => None,
        }
    }

    /// The words and which of their occurrences they are, as a comment keeps them.
    pub fn quote(&self, texts: &[String]) -> Result<(String, u32), &'static str> {
        let (block, words) = self.place(texts)?;
        let quote = texts[block][words.clone()].to_owned();
        let nth = hits(texts, &quote).iter().position(|hit| *hit == (block, words.clone())).ok_or(CHANGED)?;
        Ok((quote, nth as u32))
    }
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
    use mallee::notes::{Comment, blocks, talks, texts};

    #[test]
    fn a_comment_on_any_words_of_a_block_lands_on_them_and_no_others() {
        let body = "Aaa **aaa** and `**`.\n\n> aaa\n> and\n\nLast [aaa](x) é.";
        let blocks = blocks(body);
        let texts = texts(&blocks);
        let picked = |from: (usize, usize), to| Picked { from, to, said: Some(texts[from.0].clone()) };
        for (i, text) in texts.iter().enumerate() {
            let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).chain([text.len()]).collect();
            for (n, &a) in ends.iter().enumerate() {
                for &b in &ends[n + 1..] {
                    // Dragged either way.
                    let picked = if n % 2 == 0 { picked((i, a), (i, b)) } else { picked((i, b), (i, a)) };
                    if picked.is_empty() {
                        continue;
                    }
                    let (quote, occurrence) = picked.quote(&texts).unwrap();
                    assert_eq!(quote, text[a..b].trim());
                    let comment = Comment { id: 1, slug: "a".into(), quote, occurrence, text: "t".into(), by: "you".into(), at: 1 };
                    assert_eq!(talks(&blocks, vec![comment])[0].at, Some(picked.place(&texts).unwrap()), "{a}..{b} of {text:?}");
                }
            }
        }
        assert_eq!(picked((0, 1), (1, 2)).quote(&texts), Err(SEVERAL));
        assert_eq!(Picked { said: None, ..picked((0, 0), (0, 1)) }.quote(&texts), Err(CODE));
        // The block moved, went, or is there twice.
        let last = picked((2, 0), (2, 4));
        let moved = [texts.clone(), vec!["New".into()], texts[..2].to_vec()].concat();
        assert_eq!(last.quote(&moved[1..5]), Ok(("Last".into(), 0)));
        assert_eq!(last.quote(&moved[..2]), Err(CHANGED));
        assert_eq!(last.quote(&[vec!["New".into()], vec![texts[2].clone(); 2]].concat()[..1]), Err(CHANGED));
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
