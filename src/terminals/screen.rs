//! tmux already interpreted the program. Only read styles from capture-pane -e.
use super::*;
use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::style::Modifier;

fn sgr(style: &mut Style, codes: &str) {
    let mut args = codes.split(';').map(|s| s.parse::<u8>().ok());
    while let Some(code) = args.next() {
        let Some(code) = code else { continue };
        *style = match code {
            0 => Style::reset(),
            1 => style.bold(),
            2 => style.dim(),
            3 => style.italic(),
            4 => style.underlined(),
            5 => style.slow_blink(),
            7 => style.reversed(),
            8 => style.hidden(),
            9 => style.crossed_out(),
            22 => style.remove_modifier(Modifier::BOLD | Modifier::DIM),
            23 => style.not_italic(),
            24 => style.not_underlined(),
            25 => style.not_slow_blink(),
            27 => style.not_reversed(),
            28 => style.not_hidden(),
            29 => style.not_crossed_out(),
            30..=37 => style.fg(Color::Indexed(code - 30)),
            40..=47 => style.bg(Color::Indexed(code - 40)),
            90..=97 => style.fg(Color::Indexed(code - 90 + 8)),
            100..=107 => style.bg(Color::Indexed(code - 100 + 8)),
            39 => style.fg(Color::Reset),
            49 => style.bg(Color::Reset),
            38 | 48 | 58 => {
                let color = match args.next().flatten() {
                    Some(5) => match args.next().flatten() {
                        Some(n) => Color::Indexed(n),
                        None => return,
                    },
                    Some(2) => match (args.next().flatten(), args.next().flatten(), args.next().flatten()) {
                        (Some(r), Some(g), Some(b)) => Color::Rgb(r, g, b),
                        _ => return,
                    },
                    _ => return,
                };
                match code {
                    38 => style.fg(color),
                    48 => style.bg(color),
                    _ => continue,
                }
            }
            _ => continue,
        };
    }
}

pub(super) fn row<'a>(text: &'a str, style: &mut Style) -> Line<'a> {
    let mut out = Line::default();
    let mut parts = text.split("\x1b[");
    if let Some(before) = parts.next() {
        out.push_span(Span::styled(before, *style));
    }
    for part in parts {
        if let Some((codes, words)) = part.split_once('m') {
            sgr(style, if codes.is_empty() { "0" } else { codes });
            out.push_span(Span::styled(words, *style));
        }
    }
    out
}

impl App {
    pub(crate) fn send_mouse(&mut self, event: MouseEvent, area: Rect) -> bool {
        use MouseEventKind::*;
        let button = |b| match b {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
        };
        let mut code = match event.kind {
            Down(b) | Up(b) => button(b),
            Drag(b) => button(b) + 32,
            ScrollUp => 64,
            ScrollDown => 65,
            ScrollLeft => 66,
            ScrollRight => 67,
            Moved => return false,
        };
        if event.modifiers.contains(KeyModifiers::ALT) {
            code += 8;
        }
        if event.modifiers.contains(KeyModifiers::CONTROL) {
            code += 16;
        }
        let end = if matches!(event.kind, Up(_)) { 'm' } else { 'M' };
        let x = event.column - area.x + 1;
        let y = event.row - area.y + 1;
        let bytes = format!("\x1b[<{code};{x};{y}{end}");
        self.to_shell(|target| tmux::run(&["send-keys", "-t", target, "-l", "--", &bytes]).map(drop));
        true
    }
}

#[test]
fn captured_colours_follow_cells_across_rows() {
    let mut style = Style::new();
    let first = row("\x1b[1;31mred\x1b[38;5;128;48;2;10;20;30m漢字", &mut style);
    assert_eq!(first.width(), 7);
    assert_eq!(style.fg, Some(Color::Indexed(128)));
    assert_eq!(style.bg, Some(Color::Rgb(10, 20, 30)));
    let next = row("kept\x1b[0mplain", &mut style);
    assert_eq!(next.spans[0].style.bg, Some(Color::Rgb(10, 20, 30)));
    assert_eq!(style, Style::reset());
}

#[test]
fn dropped_capture_keeps_the_previous_frame_until_the_next_success() {
    let mut screen = Screen::default();
    screen.refresh(Ok("hello\n\n".into()), true);
    screen.refresh(Err("offline".into()), true);
    assert!(screen.disconnected);
    assert_eq!(screen.lines, ["hello"]);
    screen.refresh(Ok("world".into()), true);
    assert!(!screen.disconnected);
    assert_eq!(screen.lines, ["world"]);
    screen.refresh(Err("ended".into()), false);
    assert_eq!(screen.lines, ["ended"]);
}
