//! The review card at the right of the thread.

use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};

use crate::review;
use crate::view::{cut, dim};

// In a narrow card, put each stop or finding over its location. Both rows open the same thing.
pub(super) fn review_rows(
    lines: Vec<(&'static str, review::Home, String, String)>, at: usize, width: usize, focused: bool,
) -> Vec<(Option<usize>, Line<'static>)> {
    let compact = width < 58;
    let mut rows = vec![];
    let mut group = None;
    for (i, (label, to, left, right)) in lines.into_iter().enumerate() {
        if group != Some(label) {
            if group.is_some() { rows.push((None, Line::default())); }
            group = Some(label);
            rows.push((None, Line::styled(format!(" {label}"), dim())));
        }
        let held = i == at;
        let bg = match (held, focused, compact) {
            (true, true, true) => SELECTED,
            (true, true, _) => Color::Indexed(24),
            (true, _, _) => Color::Indexed(239),
            (_, _, true) => Color::Reset,
            _ => Color::Indexed(235),
        };
        let text = if held { Style::new().bold() } else { Style::new() };
        let meta = if held && focused { Style::new().fg(Color::Gray) } else { dim() };
        if compact && !matches!(to, review::Home::Folder(_)) {
            rows.push((Some(i), Line::styled(format!(" {}", cut(&left, width.saturating_sub(2))), text.bg(bg))));
            rows.push((Some(i), Line::styled(format!("   {}", cut(&right, width.saturating_sub(4))), meta.bg(bg))));
        } else {
            let room = width.saturating_sub(Span::raw(&right).width() + 6);
            let name = cut(&left, room);
            let gap = " ".repeat(room.saturating_sub(Span::raw(&name).width()));
            rows.push((Some(i), Line::from(vec![
                Span::styled(format!("  {name}{gap}"), text),
                Span::styled(format!("  {right} ›"), meta),
            ]).bg(bg)));
        }
    }
    rows
}

const SELECTED: Color = Color::Rgb(18, 49, 46);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_review_keeps_the_location_under_the_finding() {
        let items = vec![
            ("NEEDS YOU", review::Home::Finding("t1".into()), "! Test an empty query".into(), "src/search.js:5".into()),
            ("FILES", review::Home::Folder("src".into()), "src".into(), "2 files  +12".into()),
        ];
        let rows = review_rows(items, 0, 30, true);
        assert_eq!(rows[1].1.to_string().trim(), "! Test an empty query");
        assert_eq!(rows[2].1.to_string().trim(), "src/search.js:5");
        assert_eq!(rows.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [None, Some(0), Some(0), None, None, Some(1)]);
    }
}
