//! Editing words as vim does: normal mode's motions, operators and text objects, visual mode, counts,
//! registers, undo and redo, over a String and a cursor (a byte index). The field feeds it a key at a
//! time; what comes of it (insert again, something yanked) it is told.
//!
//! ponytail: no `.` repeat, no macros, no named registers, no marks; add when someone asks.

/// What mode the words are in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Insert,
    Normal,
    /// chosen from `anchor` to the cursor; `lines` for V
    Visual { anchor: usize, lines: bool },
}

/// What a key came to, for the field.
#[derive(Debug, PartialEq)]
pub enum Did {
    /// nothing more to do than draw again (a motion, a key of several)
    Moved,
    /// the words changed
    Changed,
    /// the words changed, or not, and it types again (i a o c…)
    Insert,
    /// taken (y): the words for the clipboard
    Yanked(String),
    /// not a key vim knows here: dropped
    Unknown,
}

pub struct Vim {
    pub mode: Mode,
    /// keys of a command not finished ("2d", "f")
    pub pending: String,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    /// the last taken or deleted, and whether whole lines
    reg: (String, bool),
    /// the last f t F T, for ; and ,
    find: Option<(char, char)>,
}

impl Default for Vim {
    fn default() -> Self {
        Vim { mode: Mode::Insert, pending: String::new(), undo: vec![], redo: vec![], reg: (String::new(), false), find: None }
    }
}

// --- the words, by characters and lines ---

fn next(t: &str, at: usize) -> usize {
    t[at..].chars().next().map_or(t.len(), |c| at + c.len_utf8())
}
fn prev(t: &str, at: usize) -> usize {
    t[..at].chars().next_back().map_or(0, |c| at - c.len_utf8())
}
fn ch(t: &str, at: usize) -> Option<char> {
    t[at..].chars().next()
}
fn line_start(t: &str, at: usize) -> usize {
    t[..at].rfind('\n').map_or(0, |i| i + 1)
}
fn line_end(t: &str, at: usize) -> usize {
    t[at..].find('\n').map_or(t.len(), |i| at + i)
}
fn first_blank(t: &str, at: usize) -> usize {
    let s = line_start(t, at);
    let e = line_end(t, s);
    t[s..e].find(|c: char| !c.is_whitespace()).map_or(e, |i| s + i)
}
/// The last character of the line (normal mode's $), or its start when it is empty.
fn last_char(t: &str, at: usize) -> usize {
    let (s, e) = (line_start(t, at), line_end(t, at));
    if e > s { prev(t, e) } else { s }
}
fn line_starts(t: &str) -> Vec<usize> {
    std::iter::once(0).chain(t.match_indices('\n').map(|(i, _)| i + 1)).collect()
}
/// Where the cursor is on the next (or previous) line, keeping its column.
fn vertical(t: &str, at: usize, down: bool, n: usize) -> usize {
    let starts = line_starts(t);
    let row = starts.iter().rposition(|&s| s <= at).unwrap_or(0);
    let col = t[starts[row]..at].chars().count();
    let to = if down { (row + n).min(starts.len() - 1) } else { row.saturating_sub(n) };
    let (s, e) = (starts[to], line_end(t, starts[to]));
    t[s..e].char_indices().nth(col).map_or(if e > s { prev(t, e) } else { s }, |(i, _)| s + i)
}

/// A character's kind for word motions: blank, a word's, or punctuation (big words: blank or not).
fn kind(c: char, big: bool) -> u8 {
    if c.is_whitespace() {
        0
    } else if big || c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}
fn word_next(t: &str, mut at: usize, big: bool) -> usize {
    if let Some(c) = ch(t, at) {
        let k = kind(c, big);
        while ch(t, at).is_some_and(|c| k != 0 && kind(c, big) == k) {
            at = next(t, at);
        }
    }
    while ch(t, at).is_some_and(|c| c.is_whitespace()) {
        at = next(t, at);
    }
    at
}
fn word_end(t: &str, mut at: usize, big: bool) -> usize {
    at = next(t, at);
    while ch(t, at).is_some_and(|c| c.is_whitespace()) {
        at = next(t, at);
    }
    let Some(c) = ch(t, at) else { return prev(t, t.len()) };
    let k = kind(c, big);
    while ch(t, next(t, at)).is_some_and(|c| kind(c, big) == k) {
        at = next(t, at);
    }
    at
}
fn word_back(t: &str, mut at: usize, big: bool) -> usize {
    at = prev(t, at);
    while at > 0 && ch(t, at).is_some_and(|c| c.is_whitespace()) {
        at = prev(t, at);
    }
    let Some(c) = ch(t, at) else { return 0 };
    let k = kind(c, big);
    while at > 0 && ch(t, prev(t, at)).is_some_and(|c| kind(c, big) == k) {
        at = prev(t, at);
    }
    at
}

/// A motion's end: where it goes, whether whole lines, whether the character there is taken too.
struct Went {
    to: usize,
    lines: bool,
    inclusive: bool,
}

/// A text object (iw, a", i(…): the range it is.
fn object(t: &str, at: usize, inner: bool, what: char) -> Option<std::ops::Range<usize>> {
    match what {
        'w' | 'W' => {
            let big = what == 'W';
            let k = kind(ch(t, at)?, big);
            let mut s = at;
            while s > 0 && ch(t, prev(t, s)).is_some_and(|c| kind(c, big) == k && c != '\n') {
                s = prev(t, s);
            }
            let mut e = at;
            while ch(t, e).is_some_and(|c| kind(c, big) == k && c != '\n') {
                e = next(t, e);
            }
            if !inner {
                // a word with the blanks after it (or, at the line's end, before it)
                let mut e2 = e;
                while ch(t, e2).is_some_and(|c| c == ' ' || c == '\t') {
                    e2 = next(t, e2);
                }
                if e2 > e {
                    e = e2;
                } else {
                    while s > 0 && ch(t, prev(t, s)).is_some_and(|c| c == ' ' || c == '\t') {
                        s = prev(t, s);
                    }
                }
            }
            Some(s..e)
        }
        '"' | '\'' | '`' => {
            let (ls, le) = (line_start(t, at), line_end(t, at));
            let quotes: Vec<usize> = t[ls..le].match_indices(what).map(|(i, _)| ls + i).collect();
            let pair = quotes.chunks(2).find(|p| p.len() == 2 && p[0] <= at && at <= p[1]).or_else(|| quotes.chunks(2).find(|p| p.len() == 2 && p[0] > at))?;
            Some(if inner { pair[0] + 1..pair[1] } else { pair[0]..pair[1] + 1 })
        }
        _ => {
            let (open, close) = match what {
                '(' | ')' | 'b' => ('(', ')'),
                '[' | ']' => ('[', ']'),
                '{' | '}' | 'B' => ('{', '}'),
                '<' | '>' => ('<', '>'),
                _ => return None,
            };
            // the open one before (or under) the cursor not closed before it, and its close
            let mut depth = 0;
            let mut s = None;
            let mut i = at;
            loop {
                match ch(t, i) {
                    Some(c) if c == close && i != at => depth += 1,
                    Some(c) if c == open => {
                        if depth == 0 {
                            s = Some(i);
                            break;
                        }
                        depth -= 1;
                    }
                    _ => {}
                }
                if i == 0 {
                    break;
                }
                i = prev(t, i);
            }
            let s = s?;
            let mut depth = 0;
            let mut e = next(t, s);
            loop {
                match ch(t, e)? {
                    c if c == open => depth += 1,
                    c if c == close && depth == 0 => break,
                    c if c == close => depth -= 1,
                    _ => {}
                }
                e = next(t, e);
            }
            Some(if inner { next(t, s)..e } else { s..next(t, e) })
        }
    }
}

impl Vim {
    pub fn normal(&self) -> bool {
        self.mode != Mode::Insert
    }

    /// Out of insert (esc): normal mode, the cursor back on the character it was after.
    pub fn leave_insert(&mut self, t: &str, at: &mut usize) {
        self.mode = Mode::Normal;
        self.pending.clear();
        if *at > line_start(t, *at) {
            *at = prev(t, *at);
        }
    }

    /// Back to insert, as the words are set anew (sent, cleared).
    pub fn reset(&mut self) {
        self.mode = Mode::Insert;
        self.pending.clear();
    }

    /// What is chosen in visual mode, as a range of the words (whole lines for V).
    pub fn chosen(&self, t: &str, at: usize) -> Option<std::ops::Range<usize>> {
        let Mode::Visual { anchor, lines } = self.mode else { return None };
        let (a, b) = (anchor.min(at), anchor.max(at));
        Some(if lines { line_start(t, a)..(line_end(t, b) + 1).min(t.len()) } else { a..next(t, b).min(t.len()) })
    }

    fn keep(&mut self, t: &str, at: usize) {
        self.undo.push((t.to_string(), at));
        self.redo.clear();
    }

    /// The cursor on a character, as normal mode has it: never past the line's last.
    fn settle(&self, t: &str, at: &mut usize) {
        *at = (*at).min(t.len());
        while !t.is_char_boundary(*at) {
            *at -= 1;
        }
        if self.mode != Mode::Insert && *at == line_end(t, *at) && *at > line_start(t, *at) {
            *at = prev(t, *at);
        }
    }

    fn motion(&mut self, t: &str, at: usize, m: &str, n: usize, counted: bool) -> Option<Went> {
        let rep = |f: &dyn Fn(usize) -> usize| (0..n).fold(at, |a, _| f(a));
        let w = |to, lines, inclusive| Some(Went { to, lines, inclusive });
        match m {
            "h" => w(rep(&|a| if a > line_start(t, a) { prev(t, a) } else { a }), false, false),
            "l" | " " => w(rep(&|a| if a < line_end(t, a) { next(t, a) } else { a }), false, false),
            "j" => w(vertical(t, at, true, n), true, true),
            "k" => w(vertical(t, at, false, n), true, true),
            "w" => w(rep(&|a| word_next(t, a, false)), false, false),
            "W" => w(rep(&|a| word_next(t, a, true)), false, false),
            "e" => w(rep(&|a| word_end(t, a, false)), false, true),
            "E" => w(rep(&|a| word_end(t, a, true)), false, true),
            "b" => w(rep(&|a| word_back(t, a, false)), false, false),
            "B" => w(rep(&|a| word_back(t, a, true)), false, false),
            "0" => w(line_start(t, at), false, false),
            "^" => w(first_blank(t, at), false, false),
            "$" => w(last_char(t, vertical(t, at, true, n - 1)), false, true),
            "gg" | "G" => {
                let starts = line_starts(t);
                let row = if counted { n.saturating_sub(1).min(starts.len() - 1) } else if m == "G" { starts.len() - 1 } else { 0 };
                w(first_blank(t, starts[row]), true, true)
            }
            _ => {
                let mut cs = m.chars();
                let (f, c) = match (cs.next()?, cs.next()) {
                    // ; the last f t F T again, , the other way
                    (';' | ',', None) => {
                        let (f, c) = self.find?;
                        let f = if m == "," { match f { 'f' => 'F', 'F' => 'f', 't' => 'T', _ => 't' } } else { f };
                        (f, c)
                    }
                    (f @ ('f' | 'F' | 't' | 'T'), Some(c)) => {
                        self.find = Some((f, c));
                        (f, c)
                    }
                    _ => return None,
                };
                let (ls, le) = (line_start(t, at), line_end(t, at));
                let mut to = at;
                for _ in 0..n {
                    let from = if f == 't' && to == at { next(t, to) } else { to };
                    let found = match f {
                        'f' | 't' => t[next(t, from).min(le)..le].find(c).map(|i| next(t, from) + i),
                        _ => t[ls..prev(t, if f == 'T' && to == at { prev(t, from).max(ls) } else { from }).max(ls)].rfind(c).map(|i| ls + i).filter(|_| from > ls),
                    }?;
                    to = found;
                }
                let to = match f {
                    't' => prev(t, to),
                    'T' => next(t, to),
                    _ => to,
                };
                w(to, false, f == 'f' || f == 't')
            }
        }
    }

    /// One key in normal or visual mode: a character, or "ctrl-r".
    pub fn key(&mut self, t: &mut String, at: &mut usize, key: &str) -> Did {
        if key == "ctrl-r" {
            self.pending.clear();
            return match self.redo.pop() {
                Some((text, a)) => {
                    self.undo.push((t.clone(), *at));
                    (*t, *at) = (text, a);
                    self.settle(t, at);
                    Did::Changed
                }
                None => Did::Moved,
            };
        }
        self.pending.push_str(key);
        let p = self.pending.clone();
        // a count, then an operator, then its own count, then what it acts on
        let digits = p.find(|c: char| !c.is_ascii_digit() || (c == '0' && p.starts_with('0'))).unwrap_or(p.len());
        let (count1, rest) = p.split_at(if p.starts_with('0') { 0 } else { digits });
        if rest.is_empty() {
            return Did::Moved;
        }
        let (op, rest) = match rest.chars().next() {
            Some(o @ ('d' | 'c' | 'y' | '>' | '<')) if !matches!(self.mode, Mode::Visual { .. }) => (Some(o), &rest[1..]),
            _ => (None, rest),
        };
        let d2 = rest.find(|c: char| !c.is_ascii_digit() || (c == '0' && rest.starts_with('0'))).unwrap_or(rest.len());
        let (count2, cmd) = rest.split_at(if rest.starts_with('0') { 0 } else { d2 });
        let counted = !count1.is_empty() || !count2.is_empty();
        let n = count1.parse::<usize>().unwrap_or(1).max(1) * count2.parse::<usize>().unwrap_or(1).max(1);
        if cmd.is_empty() {
            return Did::Moved;
        }
        // keys still to come: g…, f t F T r…, an operator's text object
        let waits = matches!(cmd, "g" | "f" | "F" | "t" | "T" | "r") || (op.is_some() || matches!(self.mode, Mode::Visual { .. })) && matches!(cmd, "i" | "a");
        if waits {
            return Did::Moved;
        }
        self.pending.clear();
        let did = self.run(t, at, op, cmd, n, counted);
        if self.mode != Mode::Insert {
            self.settle(t, at);
        }
        did
    }

    fn run(&mut self, t: &mut String, at: &mut usize, op: Option<char>, cmd: &str, n: usize, counted: bool) -> Did {
        let visual = matches!(self.mode, Mode::Visual { .. });
        // what an operator (or visual mode's) acts on
        let range: Option<(std::ops::Range<usize>, bool)> = if visual {
            None
        } else if let Some(o) = op {
            if cmd.len() == 1 && cmd.starts_with(o) {
                // dd cc yy >> <<: whole lines, n of them
                let s = line_start(t, *at);
                let e = line_end(t, vertical(t, *at, true, n - 1));
                Some((s..e, true))
            } else if let Some(obj) = cmd.strip_prefix('i').or(cmd.strip_prefix('a')).filter(|o| o.chars().count() == 1) {
                object(t, *at, cmd.starts_with('i'), obj.chars().next().unwrap_or(' ')).map(|r| (r, false))
            } else {
                // cw on a word is ce; dw stops at the line's end
                let cmd = if o == 'c' && ch(t, *at).is_some_and(|c| !c.is_whitespace()) { cmd.replace('w', "e").replace('W', "E") } else { cmd.to_string() };
                let Some(went) = self.motion(t, *at, &cmd, n, counted) else { return Did::Unknown };
                let (a, b) = ((*at).min(went.to), (*at).max(went.to));
                if went.lines {
                    Some((line_start(t, a)..line_end(t, b), true))
                } else {
                    let b = if went.inclusive { next(t, b) } else if cmd == "w" || cmd == "W" { b.min(line_end(t, a)) } else { b };
                    Some((a..b, false))
                }
            }
        } else {
            None
        };
        if let Some(o) = op {
            let Some((r, lines)) = range else { return Did::Unknown };
            return self.operate(t, at, o, r, lines);
        }
        if visual {
            return self.in_visual(t, at, cmd, n, counted);
        }
        if let Some(went) = self.motion(t, *at, cmd, n, counted) {
            *at = went.to;
            return Did::Moved;
        }
        let le = line_end(t, *at);
        match cmd {
            "i" => self.insert(t, at, *at),
            "a" => self.insert(t, at, if *at < le { next(t, *at) } else { *at }),
            "I" => self.insert(t, at, first_blank(t, *at)),
            "A" => self.insert(t, at, le),
            "o" | "O" => {
                self.keep(t, *at);
                let to = if cmd == "o" { le } else { line_start(t, *at) };
                t.insert(to, '\n');
                *at = if cmd == "o" { to + 1 } else { to };
                self.mode = Mode::Insert;
                Did::Insert
            }
            "x" | "X" | "s" | "D" | "C" | "S" | "Y" => {
                let (o, m) = match cmd {
                    "x" => ('d', "l"),
                    "X" => ('d', "h"),
                    "s" => ('c', "l"),
                    "D" => ('d', "$"),
                    "C" => ('c', "$"),
                    "S" => ('c', "c"),
                    _ => ('y', "y"),
                };
                self.run(t, at, Some(o), m, n, counted)
            }
            "p" | "P" => {
                let (text, lines) = self.reg.clone();
                if text.is_empty() {
                    return Did::Moved;
                }
                self.keep(t, *at);
                let all = text.repeat(n);
                if lines {
                    let to = if cmd == "p" { le } else { line_start(t, *at) };
                    let put = if cmd == "p" { format!("\n{}", all.trim_end_matches('\n')) } else { all.clone() };
                    t.insert_str(to, &put);
                    *at = if cmd == "p" { to + 1 } else { to };
                } else {
                    let to = if cmd == "p" && *at < le { next(t, *at) } else { *at };
                    t.insert_str(to, &all);
                    *at = prev(t, to + all.len());
                }
                Did::Changed
            }
            "J" => {
                self.keep(t, *at);
                for _ in 0..n.max(2) - 1 {
                    let e = line_end(t, *at);
                    if e >= t.len() {
                        break;
                    }
                    let rest = t[e + 1..].len() - t[e + 1..].trim_start_matches([' ', '\t']).len();
                    t.replace_range(e..e + 1 + rest, " ");
                    *at = e;
                }
                Did::Changed
            }
            "~" => {
                self.keep(t, *at);
                for _ in 0..n {
                    let Some(c) = ch(t, *at).filter(|&c| c != '\n') else { break };
                    let swapped: String = if c.is_uppercase() { c.to_lowercase().collect() } else { c.to_uppercase().collect() };
                    t.replace_range(*at..next(t, *at), &swapped);
                    *at = if next(t, *at) < line_end(t, *at) { next(t, *at) } else { *at };
                }
                Did::Changed
            }
            "u" => {
                // back past what changed nothing (an insert where nothing was typed)
                while let Some((text, a)) = self.undo.pop() {
                    if text != *t {
                        self.redo.push((t.clone(), *at));
                        (*t, *at) = (text, a);
                        return Did::Changed;
                    }
                }
                Did::Moved
            }
            "v" | "V" => {
                self.mode = Mode::Visual { anchor: *at, lines: cmd == "V" };
                Did::Moved
            }
            c if c.len() == 2 && c.starts_with('r') => {
                let with = &c[1..];
                let mut e = *at;
                for _ in 0..n {
                    if e >= le {
                        return Did::Unknown;
                    }
                    e = next(t, e);
                }
                self.keep(t, *at);
                t.replace_range(*at..e, &with.repeat(n));
                *at = prev(t, *at + with.len() * n);
                Did::Changed
            }
            _ => Did::Unknown,
        }
    }

    fn insert(&mut self, t: &str, at: &mut usize, to: usize) -> Did {
        self.keep(t, *at);
        *at = to;
        self.mode = Mode::Insert;
        Did::Insert
    }

    fn operate(&mut self, t: &mut String, at: &mut usize, o: char, r: std::ops::Range<usize>, lines: bool) -> Did {
        let taken = t[r.clone()].to_string();
        self.reg = (if lines { format!("{taken}\n") } else { taken.clone() }, lines);
        match o {
            'y' => {
                *at = if lines { (*at).min(r.start).max(line_start(t, *at)) } else { r.start };
                Did::Yanked(self.reg.0.clone())
            }
            'd' => {
                self.keep(t, *at);
                // whole lines go with their line break
                let r = if lines && r.end < t.len() { r.start..r.end + 1 } else if lines && r.start > 0 { r.start - 1..r.end } else { r };
                t.replace_range(r.clone(), "");
                *at = if lines { first_blank(t, r.start.min(t.len())) } else { r.start };
                Did::Changed
            }
            'c' => {
                self.keep(t, *at);
                // cc keeps the line's indent
                let r = if lines { first_blank(t, r.start)..r.end } else { r };
                t.replace_range(r.clone(), "");
                *at = r.start;
                self.mode = Mode::Insert;
                Did::Insert
            }
            '>' | '<' => {
                self.keep(t, *at);
                let starts: Vec<usize> = line_starts(t).into_iter().filter(|&s| s >= line_start(t, r.start) && s <= r.end).collect();
                for s in starts.into_iter().rev() {
                    if o == '>' {
                        t.insert_str(s, "  ");
                    } else {
                        let blanks = t[s..].len() - t[s..].trim_start_matches(' ').len();
                        t.replace_range(s..s + blanks.min(2), "");
                    }
                }
                *at = first_blank(t, r.start.min(t.len()));
                Did::Changed
            }
            _ => Did::Unknown,
        }
    }

    fn in_visual(&mut self, t: &mut String, at: &mut usize, cmd: &str, n: usize, counted: bool) -> Did {
        let Mode::Visual { anchor, lines } = self.mode else { return Did::Unknown };
        if let Some(obj) = cmd.strip_prefix('i').or(cmd.strip_prefix('a')).filter(|o| o.chars().count() == 1) {
            if let Some(r) = object(t, *at, cmd.starts_with('i'), obj.chars().next().unwrap_or(' ')).filter(|r| r.end > r.start) {
                self.mode = Mode::Visual { anchor: r.start, lines: false };
                *at = prev(t, r.end);
            }
            return Did::Moved;
        }
        if let Some(went) = self.motion(t, *at, cmd, n, counted) {
            *at = went.to;
            return Did::Moved;
        }
        let Some(r) = self.chosen(t, *at) else { return Did::Unknown };
        // V's range takes its last line break; an operator takes the lines without it
        let lr = if lines && r.end > r.start && t[..r.end].ends_with('\n') { r.start..r.end - 1 } else { r.clone() };
        let op = match cmd {
            "d" | "x" | "X" | "D" => 'd',
            "c" | "s" | "S" | "C" => 'c',
            "y" | "Y" => 'y',
            ">" => '>',
            "<" => '<',
            "o" => {
                self.mode = Mode::Visual { anchor: *at, lines };
                *at = anchor;
                return Did::Moved;
            }
            "v" | "V" => {
                let to_lines = cmd == "V";
                self.mode = if to_lines == lines { Mode::Normal } else { Mode::Visual { anchor, lines: to_lines } };
                return Did::Moved;
            }
            "~" | "u" | "U" => {
                self.keep(t, *at);
                let s: String = t[r.clone()].chars().map(|c| match cmd {
                    "u" => c.to_lowercase().next().unwrap_or(c),
                    "U" => c.to_uppercase().next().unwrap_or(c),
                    _ if c.is_uppercase() => c.to_lowercase().next().unwrap_or(c),
                    _ => c.to_uppercase().next().unwrap_or(c),
                }).collect();
                t.replace_range(r.clone(), &s);
                self.mode = Mode::Normal;
                *at = r.start;
                return Did::Changed;
            }
            _ => return Did::Unknown,
        };
        self.mode = Mode::Normal;
        self.operate(t, at, op, lr, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keys typed in normal mode over `text` with the cursor at `at` (a "|" in it): the words after, the cursor as "|".
    fn typed(text: &str, keys: &str) -> String {
        let at0 = text.find('|').expect("a cursor");
        let mut t = text.replacen('|', "", 1);
        let mut at = at0;
        let mut v = Vim { mode: Mode::Normal, ..Default::default() };
        let mut ks = keys.chars().peekable();
        while let Some(k) = ks.next() {
            if v.mode == Mode::Insert {
                // in insert, words go in until <
                if k == '<' {
                    v.leave_insert(&t, &mut at);
                } else {
                    t.insert(at, k);
                    at += k.len_utf8();
                }
                continue;
            }
            if k == '^' && ks.peek() == Some(&'R') {
                ks.next();
                v.key(&mut t, &mut at, "ctrl-r");
            } else {
                v.key(&mut t, &mut at, &k.to_string());
            }
        }
        let mut out = t.clone();
        out.insert(at.min(out.len()), '|');
        out
    }

    #[test]
    fn motions_move_as_vim_moves() {
        assert_eq!(typed("|one two.three four", "w"), "one |two.three four");
        assert_eq!(typed("|one two.three four", "ww"), "one two|.three four");
        assert_eq!(typed("|one two.three four", "W"), "one |two.three four");
        assert_eq!(typed("|one two.three four", "2W"), "one two.three |four");
        assert_eq!(typed("one two |three", "b"), "one |two three");
        assert_eq!(typed("|one two", "e"), "on|e two");
        assert_eq!(typed("|one two", "$"), "one tw|o");
        assert_eq!(typed("  one t|wo", "^"), "  |one two");
        assert_eq!(typed("  one t|wo", "0"), "|  one two");
        assert_eq!(typed("|a(b)c", "f)"), "a(b|)c");
        assert_eq!(typed("|a(b)c", "t)"), "a(|b)c");
        assert_eq!(typed("a(b)|c", "F("), "a|(b)c");
        assert_eq!(typed("|a.b.c", "f.;"), "a.b|.c");
        assert_eq!(typed("|a.b.c", "f.;,"), "a|.b.c");
        assert_eq!(typed("ab|cd\nef\nghij", "j"), "abcd\ne|f\nghij");
        assert_eq!(typed("ab|cd\nef\nghij", "2j"), "abcd\nef\ngh|ij");
        assert_eq!(typed("ab|cd\nef\nghij", "G"), "abcd\nef\n|ghij");
        assert_eq!(typed("abcd\nef\ngh|ij", "gg"), "|abcd\nef\nghij");
        assert_eq!(typed("abcd\nef\ngh|ij", "2G"), "abcd\n|ef\nghij");
        assert_eq!(typed("|abc", "5l"), "ab|c");
    }

    #[test]
    fn operators_take_what_motions_and_objects_cover() {
        assert_eq!(typed("|one two three", "dw"), "|two three");
        assert_eq!(typed("|one two three", "2dw"), "|three");
        assert_eq!(typed("|one two three", "d2w"), "|three");
        assert_eq!(typed("|one two\nnext", "dw"), "|two\nnext");
        assert_eq!(typed("one |two\nnext", "dw"), "one| \nnext");
        assert_eq!(typed("|one two", "cwnew<"), "ne|w two");
        assert_eq!(typed("one t|wo three", "diw"), "one | three");
        assert_eq!(typed("one t|wo three", "daw"), "one |three");
        assert_eq!(typed("say \"he|llo\" now", "ci\"bye<"), "say \"by|e\" now");
        assert_eq!(typed("f(a, (|b), c)", "di("), "f(a, (|), c)");
        assert_eq!(typed("f(a, (b), |c)", "da("), "|f");
        assert_eq!(typed("one t|wo", "D"), "one |t");
        assert_eq!(typed("one t|wo", "C!<"), "one t|!");
        assert_eq!(typed("|abc", "x"), "|bc");
        assert_eq!(typed("|abc", "2x"), "|c");
        assert_eq!(typed("ab|c", "X"), "a|c");
        assert_eq!(typed("|abc", "rz"), "|zbc");
        assert_eq!(typed("|abc", "~~"), "AB|c");
        assert_eq!(typed("a\nb|\nc", "dd"), "a\n|c");
        assert_eq!(typed("a\nb\n|c", "dd"), "a\n|b");
        assert_eq!(typed("|a\nb\nc", "2dd"), "|c");
        assert_eq!(typed("  a|b\nc", "ccx<"), "  |x\nc");
        assert_eq!(typed("|a\nb", "dj"), "|");
        assert_eq!(typed("|a\nb", ">>"), "  |a\nb");
        assert_eq!(typed("|one\n  two", "J"), "one| two");
    }

    #[test]
    fn yank_put_undo_and_redo() {
        assert_eq!(typed("|ab cd", "ywP"), "ab| ab cd");
        assert_eq!(typed("|ab cd", "yw$p"), "ab cdab| ");
        assert_eq!(typed("|one\ntwo", "yyp"), "one\n|one\ntwo");
        assert_eq!(typed("one\n|two", "yyP"), "one\n|two\ntwo");
        assert_eq!(typed("|one\ntwo", "ddp"), "two\n|one");
        assert_eq!(typed("|abc", "xu"), "|abc");
        assert_eq!(typed("|abc", "xxuu^R"), "|bc");
        assert_eq!(typed("|abc", "i<u"), "|abc");
    }

    #[test]
    fn inserts_and_visual_mode() {
        assert_eq!(typed("a|b", "iX<"), "a|Xb");
        assert_eq!(typed("a|b", "aX<"), "ab|X");
        assert_eq!(typed("a|b", "AX<"), "ab|X");
        assert_eq!(typed("  a|b", "IX<"), "  |Xab");
        assert_eq!(typed("a|b\nc", "oX<"), "ab\n|X\nc");
        assert_eq!(typed("a|b\nc", "OX<"), "|X\nab\nc");
        assert_eq!(typed("|one two", "ved"), "| two");
        assert_eq!(typed("|one two", "vey"), "|one two");
        assert_eq!(typed("a\n|b\nc\nd", "Vjd"), "a\n|d");
        assert_eq!(typed("one t|wo three", "viwc2<"), "one |2 three");
        assert_eq!(typed("|abc", "vlU"), "|ABc");
    }
}
