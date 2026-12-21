//! tmux has already interpreted cursor movement and erases. Its -e screen carries only styles.
use crate::Theme;
use gpui::{FontStyle, FontWeight, HighlightStyle, Hsla, StyledText, UnderlineStyle, px, rgb};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Color {
    Indexed(u8),
    Rgb(u32),
}

impl Color {
    fn resolve(self, t: &Theme) -> Hsla {
        let i = match self {
            Self::Rgb(n) => return rgb(n).into(),
            Self::Indexed(n) => n as usize,
        };
        match i {
            0..16 => [
                rgb(0x111315).into(),
                t.delt,
                t.addt,
                t.wait,
                rgb(0x649bea).into(),
                rgb(0xc17ede).into(),
                t.tint_t,
                t.t1,
                t.t3,
                t.fail,
                t.addt,
                t.wait,
                rgb(0x84b8ff).into(),
                rgb(0xdb9df3).into(),
                t.tint,
                t.t1,
            ][i],
            16..232 => {
                let n = i - 16;
                let levels = [0, 95, 135, 175, 215, 255];
                rgb(levels[n / 36] << 16 | levels[n / 6 % 6] << 8 | levels[n % 6]).into()
            }
            _ => rgb((8 + 10 * (i as u32 - 232)) * 0x010101).into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Style {
    fg: Option<Color>,
    bg: Option<Color>,
    bold: bool,
    faint: bool,
    italic: bool,
    underline: bool,
    reverse: bool,
}

impl Style {
    fn update(&mut self, params: &str) {
        let mut args = params.split(';').map(|p| if p.is_empty() { Some(0) } else { p.parse::<u8>().ok() });
        while let Some(Some(n)) = args.next() {
            match n {
                0 => *self = Self::default(),
                1 => self.bold = true,
                2 => self.faint = true,
                22 => {
                    self.bold = false;
                    self.faint = false;
                }
                3 | 23 => self.italic = n == 3,
                4 | 24 => self.underline = n == 4,
                7 | 27 => self.reverse = n == 7,
                30..=37 => self.fg = Some(Color::Indexed(n - 30)),
                40..=47 => self.bg = Some(Color::Indexed(n - 40)),
                90..=97 => self.fg = Some(Color::Indexed(n - 90 + 8)),
                100..=107 => self.bg = Some(Color::Indexed(n - 100 + 8)),
                39 => self.fg = None,
                49 => self.bg = None,
                38 | 48 => {
                    let color = match args.next() {
                        Some(Some(5)) => args.next().flatten().map(Color::Indexed),
                        Some(Some(2)) => match (args.next(), args.next(), args.next()) {
                            (Some(Some(r)), Some(Some(g)), Some(Some(b))) => {
                                Some(Color::Rgb(u32::from_be_bytes([0, r, g, b])))
                            }
                            _ => None,
                        },
                        _ => None,
                    };
                    if n == 38 {
                        self.fg = color;
                    } else {
                        self.bg = color;
                    }
                }
                _ => {}
            }
        }
    }

    fn highlight(self, t: &Theme) -> HighlightStyle {
        let fg = self.fg.map(|c| c.resolve(t));
        let bg = self.bg.map(|c| c.resolve(t));
        HighlightStyle {
            color: if self.reverse { bg.or(Some(t.bg)) } else { fg },
            background_color: if self.reverse { fg.or(Some(t.t1)) } else { bg },
            font_weight: self.bold.then_some(FontWeight::BOLD),
            font_style: self.italic.then_some(FontStyle::Italic),
            underline: self.underline.then_some(UnderlineStyle { thickness: px(1.), ..Default::default() }),
            fade_out: self.faint.then_some(0.4),
            ..Default::default()
        }
    }
}

#[derive(Default, PartialEq)]
pub(super) struct Row {
    pub text: String,
    runs: Vec<(Range<usize>, Style)>,
}

impl Row {
    pub fn styled(&self, t: &Theme) -> StyledText {
        StyledText::new(self.text.clone())
            .with_highlights(self.runs.iter().map(|(range, s)| (range.clone(), s.highlight(t))))
    }
}

pub(super) fn rows(screen: &str) -> Vec<Row> {
    // Soft-wrapped lines inherit the previous row's final SGR.
    let mut style = Style::default();
    screen
        .lines()
        .map(|line| {
            let mut row = Row::default();
            let parts = line.split("\x1b[");
            for (i, part) in parts.enumerate() {
                let text = if i == 0 {
                    part
                } else if let Some((params, rest)) = part.split_once('m') {
                    style.update(params);
                    rest
                } else {
                    continue;
                };
                if !text.is_empty() {
                    let start = row.text.len();
                    row.text.push_str(text);
                    if style != Style::default() {
                        row.runs.push((start..row.text.len(), style));
                    }
                }
            }
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styled_runs_follow_utf8_offsets_wrap_and_selective_resets() {
        let lines = rows("λ\x1b[1;32mok\né\x1b[22;48;5;123m!\x1b[0m.\n\n");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "λok");
        assert_eq!(lines[0].runs[0].0, 2..4);
        assert_eq!(lines[1].text, "é!.");
        assert_eq!(lines[1].runs.len(), 2);
        assert!(lines[1].runs[0].1.bold);
        let (_, s) = lines[1].runs[1];
        assert!(!s.bold);
        assert_eq!(s.fg, Some(Color::Indexed(2)));
        assert_eq!(s.bg, Some(Color::Indexed(123)));
        assert_eq!(s.highlight(&Theme::light()).color, Some(Theme::light().addt));
    }

    #[test]
    fn truecolor_inverse_and_bright_colors() {
        let line = rows("\x1b[7;38;2;255;13;128;104mA\x1b[27;39;49mB\x1b[38;2;99m");
        let (_, s) = line[0].runs[0];
        assert_eq!(s.bg, Some(Color::Indexed(12)));
        assert_eq!(s.highlight(&Theme::dark()).background_color, Some(rgb(0xff0d80).into()));
        assert_eq!(line[0].runs.len(), 1);
    }
}
