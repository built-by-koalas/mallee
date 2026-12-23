//! The composer: what you are writing, edited at a cursor as any field is,
//! over as many rows as it takes. Nothing is drawn around it; the agent's
//! name stands before its first row and the rows under it start where the
//! words do.

/// The text and where the cursor is in it, in characters.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Composer {
    pub text: String,
    pub at: usize,
    /// The paths of the images pasted in: [Image #n] stands for the nth.
    pub images: Vec<String>,
    /// Notes, design frames and pull requests attached with @, said after the words.
    pub attached: Vec<Attachment>,
}

/// Something attached with @: named in the message with the command that reads it, so the agent
/// reads it itself, in full and as it is when it does.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Attachment {
    Note { slug: String, title: String },
    Frame { design: String, frame: String },
    Pr { number: u64, title: String },
}

impl Attachment {
    /// How a picker row or a chip names it.
    pub fn label(&self) -> String {
        match self {
            Self::Note { slug, title } if title.is_empty() => slug.clone(),
            Self::Note { title, .. } => title.clone(),
            Self::Frame { design, frame } => format!("{design} › {frame}"),
            Self::Pr { number, title } => format!("#{number} {title}"),
        }
    }

    /// Its line in the message. The agent runs the command: names are quoted, as a shell takes them.
    pub fn line(&self) -> String {
        let q = mallee_driver::quote;
        match self {
            Self::Note { slug, .. } => format!("Attached note {slug}: read it with `mallee notes read {}`.", q(slug)),
            Self::Frame { design, frame } => {
                format!("Attached design frame {frame} of {design}: see it with `mallee design shot {} {}`.", q(design), q(frame))
            }
            Self::Pr { number, .. } => format!("Attached pull request #{number}: read it with `gh pr view {number}`."),
        }
    }
}

/// A thread's title without the lines its attachments added after your words; with no words, what the first one names.
pub fn title(asked: &str) -> &str {
    let lines = asked.match_indices("Attached ").filter(|(at, _)| asked[..*at].chars().next_back().is_none_or(char::is_whitespace));
    for (at, _) in lines {
        let line = &asked[at..];
        let Some((named, rest)) = line.split_once(": ") else { continue };
        let ours = ["Attached note ", "Attached design frame ", "Attached pull request #"].iter().any(|start| named.starts_with(start))
            && ["read it with `mallee notes read ", "see it with `mallee design shot ", "read it with `gh pr view "].iter().any(|how| rest.starts_with(how))
            && !named[1..].contains("Attached ");
        if ours {
            let words = asked[..at].trim_end();
            return if words.is_empty() { named } else { words };
        }
    }
    asked
}

/// Every note, design frame and open pull request a checkout can attach, in that order.
/// Pull requests ask the forge (gh): read this off the main thread. A name goes into a command the agent
/// runs, and a design's file can name a frame anything: only plain names, none that reads as a flag.
pub fn attachable(root: &std::path::Path) -> Vec<Attachment> {
    let plain = |name: &str| !name.starts_with('-') && crate::notes::checked(name).is_ok();
    let mut out = vec![];
    if let Some(dir) = crate::notes::repo_dir_in(root) {
        let notes = crate::notes::read_files(&dir).unwrap_or_default();
        out.extend(notes.into_iter().filter(|n| plain(&n.slug)).map(|n| Attachment::Note { slug: n.slug, title: n.title }));
    }
    // The design files as they are: no database is opened or made.
    let designs = crate::design::repo_dir_in(root).filter(|d| d.is_dir());
    let mut designs = designs.and_then(|d| crate::notes::files(&d, ".mled").ok()).unwrap_or_default();
    designs.sort();
    for (slug, html) in designs.into_iter().filter(|(slug, _)| plain(slug)) {
        let frames = html.and_then(|h| crate::design::frames(&h).ok()).unwrap_or_default();
        out.extend(frames.into_iter().filter(|f| plain(&f.name)).map(|f| Attachment::Frame { design: slug.clone(), frame: f.name }));
    }
    let prs = crate::review::Reviews::at(root).prs().unwrap_or_default();
    out.extend(prs.into_iter().map(|p| Attachment::Pr { number: p.number, title: p.title }));
    out
}

/// A path in a message, quoted (as a terminal quotes a file dropped on it) when it has spaces or would open the message,
/// where an agent would take it for a command.
pub(crate) fn as_word(path: &str, first: bool) -> String {
    if first || path.contains(char::is_whitespace) { format!("'{path}'") } else { path.into() }
}

fn byte(s: &str, chars: usize) -> usize {
    s.char_indices().nth(chars).map_or(s.len(), |(i, _)| i)
}

impl Composer {
    fn len(&self) -> usize {
        self.text.chars().count()
    }
    fn at(&self) -> usize {
        self.at.min(self.len())
    }
    /// Puts text in whole, the cursor after it.
    pub fn set(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.at = self.len();
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn insert(&mut self, s: &str) {
        let at = self.at();
        let b = byte(&self.text, at);
        self.text.insert_str(b, s);
        self.at = at + s.chars().count();
    }
    /// Single-line prompts share the same editing keys and cursor as the conversation.
    pub fn field_key(&mut self, key: ratatui::crossterm::event::KeyCode) {
        use ratatui::crossterm::event::KeyCode as K;
        match key {
            K::Left => self.left(),
            K::Right => self.right(),
            K::Home => self.home(),
            K::End => self.end(),
            K::Delete => self.delete(),
            K::Backspace => self.back(),
            K::Char(c) if !c.is_control() => self.insert(&c.to_string()),
            _ => {}
        }
    }

    fn field_view(&self, columns: u16) -> (usize, u16) {
        use ratatui::text::Line;
        let prefix = &self.text[..byte(&self.text, self.at())];
        let available = columns.saturating_sub(3) as usize;
        let mut start = prefix.len();
        let mut width = 0;
        for (i, ch) in prefix.char_indices().rev() {
            let next = width + Line::from(ch.to_string()).width();
            if next > available { break; }
            start = i;
            width = next;
        }
        (start, width as u16)
    }

    pub fn field_click(&mut self, columns: u16, col: u16, active: bool) {
        let start = if active { self.field_view(columns).0 } else { 0 };
        self.at = self.text[..start].chars().count() + chars_at(&self.text[start..], col.saturating_sub(2));
    }

    pub fn draw_field(&self, f: &mut ratatui::Frame, area: ratatui::layout::Rect) {
        use ratatui::text::Line;
        let (start, width) = self.field_view(area.width);
        let marker = if start > 0 { "…" } else { "›" };
        f.render_widget(Line::from(format!("{marker} {}", &self.text[start..])), area);
        f.set_cursor_position((area.x + 2 + width, area.y));
    }

    /// An image, as [Image #n] at the cursor; its path goes in its place when sent.
    pub fn attach(&mut self, path: String) {
        self.images.push(path);
        self.insert(&format!("[Image #{}] ", self.images.len()));
    }
    /// What is sent: each [Image #n] its image's path (`as_word`); then a line for each attachment.
    pub fn sent(self) -> String {
        let mut text = self.text;
        for (i, path) in self.images.iter().enumerate() {
            let tag = format!("[Image #{}]", i + 1);
            let first = text.trim_start().starts_with(&tag);
            text = text.replace(&tag, &as_word(path, first));
        }
        if !self.attached.is_empty() {
            let lines: Vec<String> = self.attached.iter().map(Attachment::line).collect();
            text = format!("{}\n\n{}", text.trim_end(), lines.join("\n")).trim_start_matches('\n').into();
        }
        text
    }
    pub fn back(&mut self) {
        let at = self.at();
        // an [Image #n] right before the cursor goes whole
        let before = &self.text[..byte(&self.text, at)];
        if let Some(tag) = (1..=self.images.len()).map(|n| format!("[Image #{n}]")).find(|t| before.ends_with(t.as_str())) {
            let n = tag.chars().count();
            let (a, b) = (byte(&self.text, at - n), byte(&self.text, at));
            self.text.replace_range(a..b, "");
            self.at = at - n;
            return;
        }
        if at > 0 {
            let (a, b) = (byte(&self.text, at - 1), byte(&self.text, at));
            self.text.replace_range(a..b, "");
            self.at = at - 1;
        }
    }
    pub fn delete(&mut self) {
        let at = self.at();
        if at < self.len() {
            let (a, b) = (byte(&self.text, at), byte(&self.text, at + 1));
            self.text.replace_range(a..b, "");
        }
    }
    pub fn left(&mut self) {
        self.at = self.at().saturating_sub(1);
    }
    pub fn right(&mut self) {
        self.at = (self.at() + 1).min(self.len());
    }
    /// The start of the row the cursor is on, and its end.
    fn row(&self) -> (usize, usize) {
        let chars: Vec<char> = self.text.chars().collect();
        let at = self.at();
        let start = chars[..at].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
        let end = chars[at..].iter().position(|c| *c == '\n').map_or(chars.len(), |i| at + i);
        (start, end)
    }
    pub fn home(&mut self) {
        self.at = self.row().0;
    }
    pub fn end(&mut self) {
        self.at = self.row().1;
    }
    /// Back to the start of the word before the cursor.
    pub fn word_left(&mut self) {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.at();
        while i > 0 && chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        self.at = i;
    }
    /// On past the end of the word after the cursor.
    pub fn word_right(&mut self) {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.at();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        self.at = i;
    }
    /// ⌃W: the word before the cursor goes.
    pub fn kill_word(&mut self) {
        let end = self.at();
        self.word_left();
        let (a, b) = (byte(&self.text, self.at), byte(&self.text, end));
        self.text.replace_range(a..b, "");
    }
    /// ⌃K: the rest of the row goes.
    pub fn kill_end(&mut self) {
        let (at, end) = (self.at(), self.row().1);
        let (a, b) = (byte(&self.text, at), byte(&self.text, end));
        self.text.replace_range(a..b, "");
    }
    /// Up or down a row of what you wrote; false at the first or last.
    pub fn vertical(&mut self, up: bool) -> bool {
        let chars: Vec<char> = self.text.chars().collect();
        let (start, end) = self.row();
        let col = self.at() - start;
        if up {
            if start == 0 {
                return false;
            }
            let prev_end = start - 1;
            let prev_start = chars[..prev_end].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
            self.at = prev_start + col.min(prev_end - prev_start);
        } else {
            if end >= chars.len() {
                return false;
            }
            let next_start = end + 1;
            let next_end = chars[next_start..].iter().position(|c| *c == '\n').map_or(chars.len(), |i| next_start + i);
            self.at = next_start + col.min(next_end - next_start);
        }
        true
    }

    /// The rows it takes at this width, wrapped, and the cursor's row and column.
    pub fn layout(&self, width: usize) -> (Vec<String>, (usize, usize)) {
        let (rows, cursor) = self.rows_at(width);
        (rows.into_iter().map(|(_, r)| r).collect(), cursor)
    }

    /// layout's rows, each with the character it starts at in the words.
    pub fn rows_at(&self, width: usize) -> (Vec<(usize, String)>, (usize, usize)) {
        let width = width.max(1);
        let mut rows = Vec::new();
        let mut cursor = (0, 0);
        let at = self.at();
        let mut seen = 0usize;
        for line in self.text.split('\n') {
            let (mut start, mut used, mut row) = (seen, 0, String::new());
            for g in ratatui::text::Span::raw(line).styled_graphemes(ratatui::style::Style::default()) {
                let cells = ratatui::text::Span::raw(g.symbol).width();
                if used > 0 && used + cells > width {
                    rows.push((start, std::mem::take(&mut row)));
                    (start, used) = (seen, 0);
                }
                let n = g.symbol.chars().count();
                if (seen..seen + n).contains(&at) { cursor = (rows.len(), used); }
                row.push_str(g.symbol);
                used += cells;
                seen += n;
            }
            rows.push((start, row));
            if at == seen {
                if used >= width {
                    cursor = (rows.len(), 0);
                    rows.push((seen, String::new()));
                } else {
                    cursor = (rows.len() - 1, used);
                }
            }
            seen += 1;
        }
        (rows, cursor)
    }
}

/// Count characters by terminal cells, including wide characters and combining marks.
pub fn chars_at(text: &str, col: u16) -> usize {
    let mut occupied = 0;
    ratatui::text::Span::raw(text).styled_graphemes(ratatui::style::Style::default()).take_while(|g| {
        occupied += ratatui::text::Span::raw(g.symbol).width();
        occupied <= col as usize
    }).map(|g| g.symbol.chars().count()).sum()
}

/// Copies text to the clipboard: inside tmux by its buffer (tmux passes it on
/// to the terminal's clipboard, over ssh too), else by pbcopy, else by OSC 52.
pub fn copy(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let pipe = |cmd: &str, args: &[&str]| -> bool {
        Command::new(cmd).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok_and(|mut c| {
            c.stdin.take().is_some_and(|mut i| i.write_all(text.as_bytes()).is_ok()) && c.wait().is_ok_and(|s| s.success())
        })
    };
    // Mallee's embedded terminal does not accept OSC 52 from tmux.
    if cfg!(target_os = "macos") && std::env::var("TERM_PROGRAM").as_deref() == Ok("mallee") {
        return pipe("pbcopy", &[]).then_some(()).ok_or_else(|| "Could not copy to the Mac clipboard".into());
    }
    if std::env::var_os("TMUX").is_some() && pipe("tmux", &["load-buffer", "-w", "-"]) {
        return Ok(());
    }
    if pipe("pbcopy", &[]) {
        return Ok(());
    }
    // the terminal's own clipboard, by escape
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    let mut out = std::io::stdout();
    write!(out, "\x1b]52;c;{b64}\x07").and_then(|_| out.flush()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachments_follow_the_words_each_with_the_command_that_reads_it() {
        let mut c = Composer::default();
        c.insert("Match this  \n");
        c.attached = vec![
            Attachment::Note { slug: "plan/app-parity".into(), title: "App parity".into() },
            Attachment::Frame { design: "mac-simple".into(), frame: "new-agent".into() },
            Attachment::Pr { number: 68, title: "Release 0.3.0".into() },
        ];
        assert_eq!(c.attached[0].label(), "App parity");
        assert_eq!(c.attached[1].label(), "mac-simple › new-agent");
        assert_eq!(c.attached[2].label(), "#68 Release 0.3.0");
        assert_eq!(
            c.sent(),
            "Match this\n\n\
             Attached note plan/app-parity: read it with `mallee notes read plan/app-parity`.\n\
             Attached design frame new-agent of mac-simple: see it with `mallee design shot mac-simple new-agent`.\n\
             Attached pull request #68: read it with `gh pr view 68`."
        );
        let alone = Composer { attached: vec![Attachment::Pr { number: 68, title: String::new() }], ..Default::default() };
        let alone = alone.sent();
        assert_eq!(alone, "Attached pull request #68: read it with `gh pr view 68`.");
        // Their lines are not the thread's title, on one line or several.
        assert_eq!(title(&alone), "Attached pull request #68");
        assert_eq!(title("Read Attached note plan/relay: read it with `mallee notes read plan/relay`. Attached pull…"), "Read");
        assert_eq!(title("Attached note to self. Attached note a: read it with `mallee notes read a`."), "Attached note to self.");
        assert_eq!(title("Attached note taking: is it any good?"), "Attached note taking: is it any good?");
        let odd = Attachment::Frame { design: "site".into(), frame: "a;$(id)".into() };
        assert!(odd.line().ends_with("`mallee design shot site 'a;$(id)'`."), "{}", odd.line());
    }

    #[test]
    fn a_checkout_attaches_its_notes_and_design_frames() {
        let repo = tempfile::tempdir().unwrap();
        assert!(std::process::Command::new("git").arg("init").arg("-q").arg(repo.path()).status().unwrap().success());
        let notes = crate::notes::repo_dir_in(repo.path()).unwrap();
        crate::notes::Notes::open(&notes).unwrap().write("plan/x", Some("Plan X".into()), None, "body".into(), None, "you", None).unwrap();
        let designs = crate::design::repo_dir_in(repo.path()).unwrap();
        // Written by hand: mallee's own command never sees these names.
        std::fs::create_dir_all(&designs).unwrap();
        let html = "<!--\n$(id) 10x10 at 0,0\na;id 10x10 at 0,0\n`id` 10x10 at 0,0\n--out=/x 10x10 at 0,0\n--help 10x10 at 0,0\nhome 10x10 at 0,0\n-->\n";
        std::fs::write(designs.join("site.mled"), html).unwrap();
        let found = attachable(repo.path());
        assert_eq!(found.iter().filter(|a| matches!(a, Attachment::Frame { .. })).count(), 1, "{found:?}");
        assert_eq!(found[..2], [
            Attachment::Note { slug: "plan/x".into(), title: "Plan X".into() },
            Attachment::Frame { design: "site".into(), frame: "home".into() },
        ]);
    }

    #[test]
    fn an_image_that_opens_the_message_or_has_spaces_is_sent_quoted() {
        let mut c = Composer::default();
        c.attach("/d/a shot.png".into());
        c.insert("look");
        assert_eq!(c.sent(), "'/d/a shot.png' look");
        let mut c = Composer::default();
        c.insert("see ");
        c.attach("/d/a.png".into());
        assert_eq!(c.sent(), "see /d/a.png ");
    }

    #[test]
    fn edits_at_the_cursor() {
        let mut c = Composer::default();
        c.insert("hello world");
        c.word_left();
        c.insert("big ");
        assert_eq!(c.text, "hello big world");
        c.end();
        c.kill_word();
        assert_eq!(c.text, "hello big ");
        c.home();
        c.delete();
        assert_eq!(c.text, "ello big ");
        c.right();
        c.kill_end();
        assert_eq!(c.text, "e");
    }

    #[test]
    fn an_image_is_a_tag_until_sent() {
        let mut c = Composer::default();
        c.insert("see ");
        c.attach("/tmp/a.png".into());
        c.attach("/tmp/b.png".into());
        assert_eq!(c.text, "see [Image #1] [Image #2] ");
        c.back();
        c.back();
        assert_eq!(c.text, "see [Image #1] ", "backspace takes the tag whole");
        c.insert("here");
        assert_eq!(c.sent(), "see /tmp/a.png here");
    }

    #[test]
    fn draft_indices_are_characters_but_wrap_and_cursor_use_cells() {
        let mut c = Composer::default();
        c.set("a研究e\u{301}-END");
        assert_eq!(c.rows_at(4), (vec![(0, "a研".into()), (2, "究e\u{301}-".into()), (6, "END".into())], (2, 3)));
        c.at = 3;
        assert_eq!(c.layout(4).1, (1, 2));
        assert_eq!(chars_at("究e\u{301}", 3), 3);
        c.set("1234\nnext");
        c.at = 4;
        assert_eq!(c.layout(4).1, (1, 0));
    }

    #[test]
    fn rows_and_the_cursor_on_them() {
        let mut c = Composer::default();
        c.set("one two three\nfour");
        assert_eq!(c.layout(6), (vec!["one tw".into(), "o thre".into(), "e".into(), "four".into()], (3, 4)));
        c.at = 2;
        assert_eq!(c.layout(6).1, (0, 2));
        assert!(c.vertical(false));
        assert_eq!(c.at, 16, "down a row keeps the column");
        assert!(!c.vertical(false));
    }
}
