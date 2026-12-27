//! Moving about the conversation as vim does, and copying from it: a line in
//! hand (j k, a count before them, gg G, { } and [[ ]] by block, ⌃D ⌃U by half
//! a page), lines chosen (v V) and copied (y, yy for the line, Y for its
//! block), commented on (c) or remembered (m), found (/ then n N). Entered with ↑ on an empty card, esc on one
//! while the agent rests, or ⌃G; left with i, a, q, esc, enter, or down past the last line.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::Line;

/// The last visible line, including any wrapped rows below the viewport. Store no chat text.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Bookmark {
    line: usize,
    hidden: u16,
    signature: u64,
    // While changing layouts the last visible row (e.g. turn stats) can disappear.
    #[serde(skip)]
    previous: Option<u64>,
}

fn signature(line: &Line) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::hash::DefaultHasher::new();
    // The gutter and Chat's padding change sides without changing the words.
    // An agent's line is known without its machine, which is filled in once that is read.
    let words = line.spans.iter().skip(1).filter(|s| !s.content.trim().is_empty() && s.style != crate::view::PLACE);
    for span in words { span.content.hash(&mut hash); }
    hash.finish()
}

impl Bookmark {
    pub fn at(lines: &[Line], mut scroll: usize, height: impl Fn(usize) -> u16) -> Option<Self> {
        if scroll == 0 { return None; }
        for line in (0..lines.len()).rev() {
            let rows = height(line) as usize;
            if scroll < rows || line == 0 {
                let previous = (0..line).rev().find(|&i| lines[i].spans.iter().skip(1).any(|s| !s.content.trim().is_empty()))
                    .map(|i| signature(&lines[i]));
                return Some(Self { line, hidden: scroll.min(rows.saturating_sub(1)) as u16, signature: signature(&lines[line]), previous });
            }
            scroll -= rows;
        }
        None
    }

    /// Canvas adds a speaker row where Chat uses the gutter. Keep the same distance to
    /// the next speaker so repeated lines, especially gaps and turn stats, stay in their turn.
    pub fn reflow(&mut self, old: &[Line], new: &[Line]) {
        if old.len() == new.len() { return; }
        let speakers = |lines: &[Line]| lines.iter().enumerate()
            .filter(|(_, l)| l.spans.first().is_some_and(|s| !s.content.trim().is_empty()))
            .map(|(i, _)| i).collect::<Vec<_>>();
        let (before, after) = (speakers(old), speakers(new));
        if before.is_empty() || before.len() != after.len() { return; }
        let next = before.partition_point(|&i| i <= self.line);
        let distance = before.get(next).copied().unwrap_or(old.len()).saturating_sub(self.line);
        self.line = after.get(next).copied().unwrap_or(new.len()).saturating_sub(distance);
    }

    pub fn offset(&self, lines: &[Line], height: impl Fn(usize) -> u16) -> usize {
        if lines.is_empty() { return 0; }
        let mut at = self.line.min(lines.len() - 1);
        // Older history may arrive after the tail or the terminal may have been resized.
        if signature(&lines[at]) != self.signature {
            let find = |hash| (0..lines.len()).filter(|&i| signature(&lines[i]) == hash).min_by_key(|i| i.abs_diff(self.line));
            at = find(self.signature).or_else(|| self.previous.and_then(find)).unwrap_or(at);
        }
        let below: usize = (at + 1..lines.len()).map(|i| height(i) as usize).sum();
        below + self.hidden.min(height(at).saturating_sub(1)) as usize
    }
}

#[test]
fn reading_a_wrapped_line_survives_new_history_and_reopening() {
    let line = |s: &'static str| Line::from(vec!["".into(), s.into()]);
    let old = [line("start"), line("reading"), line("end")];
    let mark = Bookmark::at(&old, 3, |i| [1, 4, 1][i]).unwrap();
    let stored = serde_json::to_string(&mark).unwrap();
    assert!(!stored.contains("reading"));
    let mark: Bookmark = serde_json::from_str(&stored).unwrap();
    let now = [line("earlier"), line("start"), line("reading"), line("end"), line("new")];
    assert_eq!(mark.offset(&now, |i| [1, 1, 4, 1, 2][i]), 5);
    assert_eq!(mark.offset(&now, |_| 1), 2);
    assert!(Bookmark::at(&now, 0, |_| 1).is_none());
    let stats = [line("reply"), line(""), line("2s · 4 tokens"), line("next")];
    let mark = Bookmark::at(&stats, 1, |_| 1).unwrap();
    assert_eq!(mark.offset(&[line("reply"), line("next")], |_| 1), 1);
}

#[test]
fn an_agents_line_keeps_the_place_when_its_machine_is_filled_in() {
    use ratatui::text::Span;
    let turn = |on: &'static str, at: &'static str| [Line::from(vec!["   ".into(), "ask".into()]),
        Line::from(vec!["✳  ".into(), "claude".into(), Span::styled(on, crate::view::PLACE), at.into()]), Line::from(vec!["   ".into(), "reply".into()])];
    let page = |on| [turn(on, "  5:22"), turn(on, "  5:40")].concat();
    // the second of two turns by one agent, with more of the thread before it
    let mark = Bookmark::at(&page(""), 1, |_| 1).unwrap();
    assert_eq!(mark.offset(&[turn("  box", "  5:01").to_vec(), page("  box")].concat(), |_| 1), 1);
}

#[test]
fn switching_layouts_keeps_identical_rows_in_their_turn() {
    let line = |mark: &'static str, words: &'static str| Line::from(vec![mark.into(), words.into()]);
    let chat: Vec<_> = [line("❯", "ask"), line("", ""), line("✳", "OK")].into_iter().cycle().take(12).collect();
    let canvas: Vec<_> = [line("❯", "You"), line("", "ask"), line("", ""), line("✳", "agent"), line("", "OK")].into_iter().cycle().take(20).collect();
    for (from, to) in [(1, 2), (3, 5), (7, 12)] {
        let mut mark = Bookmark::at(&chat, from, |_| 1).unwrap();
        mark.reflow(&chat, &canvas);
        assert_eq!(mark.offset(&canvas, |_| 1), to);
        mark.reflow(&canvas, &chat);
        assert_eq!(mark.offset(&chat, |_| 1), from);
    }
}

/// Where the conversation is read from, and what is being typed for it.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Nav {
    /// the line in hand, of the conversation's lines
    pub at: usize,
    /// where a choice of lines began (v)
    pub anchor: Option<usize>,
    /// a count typed before a motion (5j)
    count: String,
    /// the first key of two (g of gg, y of yy, [ of [[, ] of ]])
    pending: Option<char>,
    /// what is typed after / while it is typed
    pub finding: Option<String>,
    /// what was last looked for
    pub found: String,
}

/// What a key came to.
#[derive(Debug, PartialEq)]
pub enum Did {
    Nothing,
    /// back to the card
    Leave,
    /// these lines to the clipboard
    Copy(String, usize),
    /// what was looked for is nowhere
    NotFound(String),
    /// these lines, to say something of to the agent
    Comment(String),
    /// these lines, to keep as a fact every agent here starts with
    Remember(String),
}

/// A line is a gap between blocks when nothing but spaces is on it.
fn blank(l: &str) -> bool {
    l.trim().is_empty()
}

impl Nav {
    pub fn at_end(lines: usize) -> Self {
        Nav { at: lines.saturating_sub(1), ..Default::default() }
    }

    /// The lines chosen, first to last: the choice, or the line in hand.
    pub fn chosen(&self) -> (usize, usize) {
        let a = self.anchor.unwrap_or(self.at);
        (a.min(self.at), a.max(self.at))
    }

    /// The block the line is in: from the gap before it to the gap after it.
    fn block(lines: &[String], at: usize) -> (usize, usize) {
        let mut a = at;
        while a > 0 && !blank(&lines[a - 1]) {
            a -= 1;
        }
        let mut b = at;
        while b + 1 < lines.len() && !blank(&lines[b + 1]) {
            b += 1;
        }
        (a, b)
    }

    /// The next block's first line after `at` (or before it).
    fn next_block(lines: &[String], at: usize, down: bool) -> usize {
        let mut i = at;
        if down {
            while i + 1 < lines.len() && !blank(&lines[i]) {
                i += 1;
            }
            while i + 1 < lines.len() && blank(&lines[i]) {
                i += 1;
            }
            i
        } else {
            let start = Self::block(lines, at).0;
            if start < at {
                return start;
            }
            i = start.saturating_sub(1);
            while i > 0 && blank(&lines[i]) {
                i -= 1;
            }
            Self::block(lines, i).0
        }
    }

    fn find(&self, lines: &[String], down: bool) -> Option<usize> {
        let q = self.found.to_lowercase();
        if q.is_empty() {
            return None;
        }
        let n = lines.len();
        (1..=n).map(|k| if down { (self.at + k) % n } else { (self.at + n - k) % n }).find(|i| lines[*i].to_lowercase().contains(&q))
    }

    /// A key, on the conversation's lines as text; `page` is how many fit.
    pub fn key(&mut self, key: KeyEvent, lines: &[String], page: usize) -> Did {
        if lines.is_empty() {
            return Did::Leave;
        }
        let last = lines.len() - 1;
        // Reflow can remove the line where the selection began.
        self.anchor = self.anchor.map(|a| a.min(last));
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // typing what to look for
        if let Some(q) = self.finding.as_mut() {
            match key.code {
                KeyCode::Esc => self.finding = None,
                KeyCode::Backspace => {
                    if q.pop().is_none() {
                        self.finding = None;
                    }
                }
                KeyCode::Enter => {
                    self.found = self.finding.take().unwrap_or_default();
                    return match self.find(lines, true) {
                        Some(i) => {
                            self.at = i;
                            Did::Nothing
                        }
                        None => Did::NotFound(self.found.clone()),
                    };
                }
                KeyCode::Char(c) => q.push(c),
                _ => {}
            }
            return Did::Nothing;
        }
        let count: usize = self.count.parse().unwrap_or(1).max(1);
        let pending = self.pending.take();
        if let KeyCode::Char(c) = key.code
            && c.is_ascii_digit() && !ctrl && (c != '0' || !self.count.is_empty()) {
                self.count.push(c);
                return Did::Nothing;
            }
        self.count.clear();
        match (pending, key.code) {
            (Some('g'), KeyCode::Char('g')) => self.at = 0,
            (Some('y'), KeyCode::Char('y')) => {
                let text = lines[self.at].clone();
                return Did::Copy(text, 1);
            }
            (Some(']'), KeyCode::Char(']')) => self.at = Self::next_block(lines, self.at, true),
            (Some('['), KeyCode::Char('[')) => self.at = Self::next_block(lines, self.at, false),
            (_, KeyCode::Char(c @ ('g' | '[' | ']'))) => self.pending = Some(c),
            (_, KeyCode::Char('y')) if self.anchor.is_none() => self.pending = Some('y'),
            // past the last line, or enter: back to the card, to reply
            (_, KeyCode::Char('j') | KeyCode::Down) if self.at == last && self.anchor.is_none() => return Did::Leave,
            (_, KeyCode::Enter) if self.anchor.is_none() => return Did::Leave,
            (_, KeyCode::Char('j') | KeyCode::Down) => self.at = (self.at + count).min(last),
            (_, KeyCode::Char('k') | KeyCode::Up) => self.at = self.at.saturating_sub(count),
            (_, KeyCode::Char('d')) if ctrl => self.at = (self.at + page / 2).min(last),
            (_, KeyCode::Char('u')) if ctrl => self.at = self.at.saturating_sub(page / 2),
            (_, KeyCode::PageDown) => self.at = (self.at + page).min(last),
            (_, KeyCode::PageUp) => self.at = self.at.saturating_sub(page),
            (_, KeyCode::Char('G')) => self.at = last,
            (_, KeyCode::Char('}')) => {
                for _ in 0..count {
                    self.at = Self::next_block(lines, self.at, true);
                }
            }
            (_, KeyCode::Char('{')) => {
                for _ in 0..count {
                    self.at = Self::next_block(lines, self.at, false);
                }
            }
            (_, KeyCode::Char('v' | 'V')) => self.anchor = if self.anchor.is_some() { None } else { Some(self.at) },
            (_, KeyCode::Char('y')) => {
                let (a, b) = self.chosen();
                self.anchor = None;
                return Did::Copy(lines[a..=b].join("\n"), b - a + 1);
            }
            (_, KeyCode::Char('Y')) => {
                let (a, b) = Self::block(lines, self.at);
                return Did::Copy(lines[a..=b].join("\n"), b - a + 1);
            }
            (_, KeyCode::Char(c @ ('c' | 'm'))) if !ctrl => {
                let (a, b) = self.chosen();
                self.anchor = None;
                let text = lines[a..=b].join("\n");
                return if c == 'c' { Did::Comment(text) } else { Did::Remember(text) };
            }
            (_, KeyCode::Char('/')) => self.finding = Some(String::new()),
            (_, KeyCode::Char(c @ ('n' | 'N'))) => match self.find(lines, c == 'n') {
                Some(i) => self.at = i,
                None if !self.found.is_empty() => return Did::NotFound(self.found.clone()),
                None => {}
            },
            (_, KeyCode::Esc) if self.anchor.is_some() => self.anchor = None,
            (_, KeyCode::Esc | KeyCode::Char('i' | 'a' | 'q')) => return Did::Leave,
            _ => {}
        }
        Did::Nothing
    }
}

/// What lines copy as: their trailing spaces gone, the edges of what you said
/// (╭ │ ╰) and of a code block's shading left off, the indent they share taken out.
pub fn clean(text: &str) -> String {
    let text = text.replace(crate::view::EMPTY_CODE, "");
    // a paragraph wrapped at the measure: its rows one line again
    let mut joined = String::new();
    let mut soft = false;
    for l in text.split('\n') {
        if soft {
            joined.push(' ');
            joined.push_str(l.trim_start());
        } else {
            if !joined.is_empty() {
                joined.push('\n');
            }
            joined.push_str(l);
        }
        soft = joined.ends_with(crate::view::SOFT);
        if soft {
            joined.pop();
        }
    }
    let text = joined;
    let lines: Vec<String> = text
        .lines()
        .filter(|l| !l.trim().chars().all(|c| matches!(c, '╭' | '╮' | '╰' | '╯' | '─')) || l.trim().is_empty())
        // a code block's language, alone at the far right of its first row
        .filter(|l| !(l.len() - l.trim_start().len() > 20 && !l.trim().is_empty() && !l.trim().contains(' ')))
        .map(|l| {
            let t = l.trim_end();
            let inner = t.trim_start();
            // a line of what you said: │ words │
            if inner.starts_with('│') && inner.ends_with('│') && inner.matches('│').count() == 2 {
                let lead = t.len() - inner.len();
                return format!("{}{}", &t[..lead], inner.trim_matches('│').trim());
            }
            t.to_string()
        })
        .collect();
    let indent = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    lines.iter().map(|l| l.get(indent..).unwrap_or("").to_string()).collect::<Vec<_>>().join("\n").trim_matches('\n').to_string()
}

pub use mallee::compose::copy;

/// Saves the image on the clipboard as a PNG in /tmp (outside $TMPDIR, which
/// sandboxed agents cannot read), and gives its path; none when it holds no image.
pub fn paste_image() -> Option<String> {
    use std::process::Command;
    let file = tempfile::Builder::new().prefix("mallee-img-").suffix(".png").tempfile_in("/tmp").ok()?;
    let path = file.path().to_str()?.to_owned();
    let saved = if cfg!(target_os = "macos") {
        // osascript prints the image as hex: it writes the bytes to the file itself
        let script = format!(
            "set f to open for access POSIX file \"{path}\" with write permission\ntry\nwrite (the clipboard as «class PNGf») to f\nend try\nclose access f"
        );
        Command::new("osascript").args(["-e", &script]).output().is_ok_and(|o| o.status.success())
    } else {
        ["image/png", "image/jpeg", "image/webp", "image/gif"].iter().any(|&mime| {
            [("wl-paste", &["--no-newline", "--type", mime][..]), ("xclip", &["-selection", "clipboard", "-t", mime, "-o"])]
                .iter().any(|(cmd, args)| {
                    let Ok(out) = Command::new(cmd).args(*args).output() else { return false };
                    if !out.status.success() { return false; }
                    if out.stdout.starts_with(b"\x89PNG\r\n\x1a\n") { return std::fs::write(&path, out.stdout).is_ok(); }
                    image::load_from_memory(&out.stdout).is_ok_and(|img| img.save(&path).is_ok())
                })
        })
    };
    if !saved || file.as_file().metadata().ok()?.len() == 0 { return None; }
    file.keep().ok()?;
    Some(path)
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(T[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The row of the next fold (a tool call, thinking, a subagent's card) after `at`, or the one before it.
pub fn next_fold(rows: &[usize], at: usize, forward: bool) -> Option<usize> {
    if forward { rows.iter().copied().filter(|r| *r > at).min() } else { rows.iter().copied().filter(|r| *r < at).max() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_goes_fold_to_fold() {
        let rows = [3, 9, 14];
        assert_eq!(next_fold(&rows, 20, false), Some(14));
        assert_eq!(next_fold(&rows, 14, false), Some(9));
        assert_eq!(next_fold(&rows, 9, true), Some(14));
        assert_eq!(next_fold(&rows, 14, true), None);
        assert_eq!(next_fold(&rows, 3, false), None);
    }

    fn k(c: char) -> KeyEvent {
        KeyEvent::from(KeyCode::Char(c))
    }

    #[test]
    fn a_selection_survives_the_last_line_wrapping_back_up() {
        let mut n = Nav::at_end(2);
        let narrow = ["some".into(), "words".into()];
        n.key(k('v'), &narrow, 10);
        n.key(k('k'), &narrow, 10);
        assert_eq!(n.key(k('y'), &["some words".into()], 10), Did::Copy("some words".into(), 1));
    }

    #[test]
    fn moves_chooses_copies_and_finds() {
        let lines: Vec<String> = ["claude  haiku", "first", "second", "", "claude  haiku", "third", "fourth", "", "fifth"].map(String::from).to_vec();
        let mut n = Nav::at_end(lines.len());
        assert_eq!(n.at, 8);
        n.key(k('g'), &lines, 10);
        n.key(k('g'), &lines, 10);
        assert_eq!(n.at, 0);
        n.key(k('2'), &lines, 10);
        n.key(k('j'), &lines, 10);
        assert_eq!(n.at, 2);
        n.key(k('}'), &lines, 10);
        assert_eq!(n.at, 4);
        n.key(k('{'), &lines, 10);
        assert_eq!(n.at, 0);
        // v j y: two lines
        n.key(k('j'), &lines, 10);
        n.key(k('v'), &lines, 10);
        n.key(k('j'), &lines, 10);
        assert_eq!(n.key(k('y'), &lines, 10), Did::Copy("first\nsecond".into(), 2));
        assert_eq!(n.anchor, None);
        // yy: the line; Y: its block
        assert_eq!({ n.key(k('y'), &lines, 10); n.key(k('y'), &lines, 10) }, Did::Copy("second".into(), 1));
        assert_eq!(n.key(k('Y'), &lines, 10), Did::Copy("claude  haiku\nfirst\nsecond".into(), 3));
        // / fourth ⏎
        n.key(k('/'), &lines, 10);
        for c in "FOURTH".chars() {
            n.key(k(c), &lines, 10);
        }
        n.key(KeyEvent::from(KeyCode::Enter), &lines, 10);
        assert_eq!(n.at, 6);
        assert_eq!(n.key(k('i'), &lines, 10), Did::Leave);
    }

    #[test]
    fn chosen_lines_are_commented_on_or_remembered() {
        let lines: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let mut n = Nav::at_end(lines.len());
        n.key(k('v'), &lines, 10);
        n.key(k('k'), &lines, 10);
        assert_eq!(n.key(k('c'), &lines, 10), Did::Comment("b\nc".into()));
        assert_eq!(n.anchor, None);
        assert_eq!(n.key(k('m'), &lines, 10), Did::Remember("b".into()), "the line in hand alone");
    }

    #[test]
    fn down_past_the_last_line_or_enter_is_back_to_the_card() {
        let lines: Vec<String> = ["a", "b"].map(String::from).to_vec();
        let mut n = Nav::at_end(lines.len());
        assert_eq!(n.key(k('k'), &lines, 10), Did::Nothing);
        assert_eq!(n.key(k('j'), &lines, 10), Did::Nothing);
        assert_eq!(n.key(k('j'), &lines, 10), Did::Leave);
        assert_eq!(n.key(KeyEvent::from(KeyCode::Enter), &lines, 10), Did::Leave);
    }

    #[test]
    fn copies_clean() {
        let said = "          ╭────────╮\n          │ fix it │\n          ╰────────╯";
        assert_eq!(clean(said), "fix it");
        assert_eq!(clean("  fn main() {      \n      x();   \n  }"), "fn main() {\n    x();\n}");
        assert_eq!(clean(&format!("{}python \n  print(1)", " ".repeat(60))), "print(1)");
        assert_eq!(base64(b"hi!"), "aGkh");
        assert_eq!(base64(b"ok"), "b2s=");
    }
}
