//! What of a question the person could have read before they answered it.
use gpui::{App, Bounds, IntoElement, Pixels, Size, Styled, canvas, px};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

/// How long all of a question is on the screen before an answer to it counts. A window draws a new question
/// before it hands on the next key, so a key already on its way would answer what nobody has read.
pub(crate) const READ: Duration = Duration::from_millis(300);

/// How much of one question has been on the screen, and since when all of it.
#[derive(Clone, Default)]
pub(crate) struct Sight(Rc<RefCell<Seen>>);

#[derive(Default)]
struct Seen {
    size: Size<Pixels>,
    /// The part shown so far, from its top. A question taller than its list is scrolled through.
    part: Option<(Pixels, Pixels)>,
    whole: Option<Instant>,
}

impl Sight {
    /// Goes last in a `relative` element that holds all of the question and its choices, and nothing that changes size.
    pub fn mark(&self) -> impl IntoElement + use<> {
        let sight = self.clone();
        let drawn = move |all: Bounds<Pixels>, window: &mut gpui::Window, cx: &mut App| {
            sight.drawn(all, window.content_mask().bounds, cx.background_executor().now());
        };
        canvas(drawn, |_, _, _, _| {}).absolute().top_0().left_0().size_full()
    }

    fn drawn(&self, all: Bounds<Pixels>, view: Bounds<Pixels>, now: Instant) {
        // Where it is drawn is rounded to the screen's pixels.
        let near = px(1.);
        let mut seen = self.0.borrow_mut();
        if (seen.size.width - all.size.width).abs() > near || (seen.size.height - all.size.height).abs() > near {
            *seen = Seen { size: all.size, ..Seen::default() };
        }
        let (from, to) = (view.top().max(all.top()) - all.top(), view.bottom().min(all.bottom()) - all.top());
        if seen.whole.is_some() || to <= from {
            return;
        }
        let (from, to) = match seen.part {
            Some((a, b)) if from <= b && a <= to => (a.min(from), b.max(to)),
            _ => (from, to),
        };
        seen.part = Some((from, to));
        if from <= near && to >= all.size.height - near {
            seen.whole = Some(now);
        }
    }

    pub fn whole(&self) -> bool {
        self.0.borrow().whole.is_some()
    }

    /// Whether an answer counts now, or why not.
    pub fn read(&self, cx: &App) -> Result<(), &'static str> {
        match self.0.borrow().whole {
            Some(at) if cx.background_executor().now().saturating_duration_since(at) >= READ => Ok(()),
            Some(_) => Err("This question is new. Read it, then answer. Nothing was sent."),
            None => Err("Read the whole question first. Nothing was sent."),
        }
    }
}

/// `text` with each character that shows as nothing, or turns the text around it, as its code: a command must
/// not look like another one. Only for the screen: what is compared and answered stays as it came.
// ponytail: `mallee_driver::asks::visible` takes its place once the approval fix that brings it is merged here
pub(crate) fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let hidden = (c.is_control() && !matches!(c, '\n' | '\t'))
            || matches!(c,
                '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
                | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0e}' | '\u{feff}' | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}');
        if hidden {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn a_question_is_whole_once_every_part_was_on_the_screen() {
        let now = Instant::now();
        let view = Bounds::new(point(px(0.), px(100.)), size(px(400.), px(200.)));
        let at = |top: f32, height: f32| Bounds::new(point(px(0.), px(top)), size(px(400.), px(height)));
        let sight = Sight::default();
        sight.drawn(at(250., 100.), view, now);
        assert!(!sight.whole(), "its end is below the edge");
        sight.drawn(at(150., 100.), view, now);
        assert!(sight.whole());
        sight.drawn(at(150., 130.), view, now);
        assert!(sight.whole(), "another size is drawn whole again");
        // Taller than the view: its top and its end are not enough, what is between them counts too.
        let sight = Sight::default();
        sight.drawn(at(100., 600.), view, now);
        sight.drawn(at(-300., 600.), view, now);
        assert!(!sight.whole());
        for top in [-120., 60., 100.] {
            sight.drawn(at(top, 600.), view, now);
        }
        assert!(sight.whole());
        // Not on the screen at all.
        let sight = Sight::default();
        sight.drawn(at(400., 50.), view, now);
        assert!(!sight.whole());
    }

    #[test]
    fn what_hides_or_turns_text_shows_as_its_code() {
        assert_eq!(visible("rm \u{202e}gpj.exe\u{2069}"), "rm \\u{202e}gpj.exe\\u{2069}");
        assert_eq!(visible("l\u{200b}s\u{feff}\r\u{1b}[8m\u{e0041}"), "l\\u{200b}s\\u{feff}\\u{d}\\u{1b}[8m\\u{e0041}");
        let plain = "$ echo `done` \u{2192} e\u{301} 日本 ⚠\u{fe0f}\n\tnext";
        assert_eq!(visible(plain), plain);
    }
}
