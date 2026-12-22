//! What of a question the person could have read before they answered it.
use gpui::{App, Bounds, Global, Hitbox, HitboxBehavior, IntoElement, Pixels, Size, Styled, Subscription, Window, WindowId, canvas, point, px};
use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};

/// How long all of a question is on the screen before an answer to it counts. A window draws a new question
/// before it hands on the next key, so a key already on its way would answer what nobody has read.
pub(crate) const READ: Duration = Duration::from_millis(300);

const NEW: &str = "This question is new. Read it, then answer. Nothing was sent.";
const COVERED: &str = "The question was behind something else. Read it, then answer. Nothing was sent.";

/// How much of one question has been on the screen, and since when all of it.
#[derive(Clone, Default)]
pub(crate) struct Sight(Rc<RefCell<Seen>>);

#[derive(Default)]
struct Seen {
    size: Size<Pixels>,
    /// The part shown so far, from its top. A question taller than its list is scrolled through.
    part: Option<(Pixels, Pixels)>,
    whole: Option<Instant>,
    /// Why what is drawn now doesn't count as seen: not yet known what lies over it, or something does.
    held: Option<&'static str>,
    /// Something in its own window lay over it when it was last drawn.
    over: bool,
    /// Its window took a key since the question was first drawn: in front, though nothing said so (`untold`).
    front: bool,
    keys: Option<[Subscription; 2]>,
}

/// The windows that were ever said to be in front or behind: they are told each time.
#[derive(Default)]
struct Told(HashSet<WindowId>);
impl Global for Told {}

/// This window was said to be in front or behind.
pub(crate) fn told(window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    if !cx.try_global::<Told>().is_some_and(|t| t.0.contains(&id)) {
        cx.default_global::<Told>().0.insert(id);
    }
}

/// In a test: X11 without a window manager.
#[cfg(test)]
pub(super) struct NoManager;
#[cfg(test)]
impl Global for NoManager {}

/// X11, the one place where a window may never be said to be in front: gpui goes by its FocusIn, which a window
/// manager brings about.
fn x11(cx: &App) -> bool {
    #[cfg(test)]
    if cx.has_global::<NoManager>() {
        return true;
    }
    cx.compositor_name() == "X11"
}

/// Nothing says of this window whether it is in front: no window manager lists it and it was never told. Nor is there
/// another window of ours that could lie over it.
fn untold(window: &Window, cx: &App) -> bool {
    let ours = window.window_handle();
    x11(cx)
        && !cx.try_global::<Told>().is_some_and(|t| t.0.contains(&ours.window_id()))
        && cx.windows().len() == 1
        && !cx.window_stack().is_some_and(|all| all.contains(&ours))
}

impl Seen {
    /// Only being behind held it back. What lies over it in its own window still does, until it is drawn without.
    fn in_front(&mut self) {
        if !self.over {
            self.held = None;
        }
    }
}

impl Sight {
    /// Goes last in a `relative` element that holds all of the question and its choices, and nothing that changes size.
    pub fn mark(&self) -> impl IntoElement + use<> {
        let sight = self.clone();
        let drawn = move |all: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let hitbox = window.insert_hitbox(all, HitboxBehavior::Normal);
            {
                // A key can come between this draw and the look at it: until then what the last look found holds.
                let mut seen = sight.0.borrow_mut();
                if seen.part.is_none() && seen.whole.is_none() {
                    seen.held = Some(NEW);
                }
            }
            // What lies over it is drawn after it.
            window.defer(cx, move |window, cx| {
                let now = cx.background_executor().now();
                let active = window.is_window_active();
                if active {
                    told(window, cx);
                } else {
                    sight.listen(window, cx);
                }
                let front = active || sight.0.borrow().front && untold(window, cx);
                let over = !uncovered(&hitbox, window);
                sight.0.borrow_mut().over = over;
                if front && !over {
                    sight.drawn(all, hitbox.content_mask.bounds, now);
                } else {
                    sight.covered(now);
                }
            });
        };
        canvas(drawn, |_, _, _, _| {}).absolute().top_0().left_0().size_full()
    }

    /// Where nothing else says that a window is in front, a key that comes to it does. Asked for only once the question
    /// was drawn, and heard only after that key did all it does: it starts the reading, and answers nothing.
    fn listen(&self, window: &Window, cx: &mut App) {
        if self.0.borrow().keys.is_some() || !x11(cx) {
            return;
        }
        let (ours, sight) = (window.window_handle(), Rc::downgrade(&self.0));
        let keys = cx.intercept_keystrokes(move |_, window, cx| {
            if window.window_handle() != ours || window.is_window_active() {
                return;
            }
            let sight = sight.clone();
            window.defer(cx, move |window, cx| {
                let Some(sight) = sight.upgrade() else { return };
                let mut seen = sight.borrow_mut();
                if !seen.front && untold(window, cx) {
                    seen.front = true;
                    seen.in_front();
                    window.refresh();
                }
            });
        });
        // Another window of ours may have lain over it until now: it is read anew.
        let sight = Rc::downgrade(&self.0);
        let closed = cx.on_window_closed(move |cx, _| {
            let Some(sight) = sight.upgrade() else { return };
            let mut seen = sight.borrow_mut();
            if seen.front {
                (seen.part, seen.whole, seen.held) = (None, None, Some(COVERED));
                cx.refresh_windows();
            }
        });
        self.0.borrow_mut().keys = Some([keys, closed]);
    }

    fn drawn(&self, all: Bounds<Pixels>, view: Bounds<Pixels>, now: Instant) {
        // Where it is drawn is rounded to the screen's pixels.
        let near = px(1.);
        let mut seen = self.0.borrow_mut();
        seen.held = None;
        if (seen.size.width - all.size.width).abs() > near || (seen.size.height - all.size.height).abs() > near {
            *seen = Seen { size: all.size, front: seen.front, keys: seen.keys.take(), ..Seen::default() };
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

    /// Its window came to the front or went behind. Hidden before it is drawn again, it was not read on. In front
    /// again, one scrolled out of sight is not drawn: nothing lies over it, it is to be scrolled to.
    pub fn window(&self, window: &Window, cx: &mut App) {
        told(window, cx);
        if window.is_window_active() {
            self.0.borrow_mut().in_front();
        } else {
            self.covered(cx.background_executor().now());
            self.0.borrow_mut().front = false;
        }
    }

    /// Something lies over it, or the window is behind another: what was read stays read, what was not starts anew.
    fn covered(&self, now: Instant) {
        let mut seen = self.0.borrow_mut();
        seen.held = Some(COVERED);
        if seen.whole.is_some_and(|at| now.saturating_duration_since(at) < READ) {
            (seen.part, seen.whole) = (None, None);
        }
    }

    /// Part of it is still to be scrolled to.
    pub fn cut(&self) -> bool {
        let seen = self.0.borrow();
        seen.whole.is_none() && seen.held.is_none()
    }

    /// Whether an answer counts now, or why not.
    pub fn read(&self, cx: &App) -> Result<(), &'static str> {
        let seen = self.0.borrow();
        if seen.front && cx.windows().len() > 1 {
            return Err(COVERED);
        }
        match seen.whole {
            Some(at) if cx.background_executor().now().saturating_duration_since(at) >= READ => Ok(()),
            Some(_) => Err(seen.held.unwrap_or(NEW)),
            None => Err(seen.held.unwrap_or("Read the whole question first. Nothing was sent.")),
        }
    }
}

/// Nothing that takes the pointer (`occlude`: every menu, dialog and scrim does) lies over what is in view.
/// ponytail: looks every 16 px, far less than the smallest menu.
fn uncovered(hitbox: &Hitbox, window: &Window) -> bool {
    let view = hitbox.bounds.intersect(&hitbox.content_mask.bounds);
    let steps = |from: Pixels, to: Pixels| {
        (0..).map(move |n| from + px(16.) * n as f32).take_while(move |at| *at < to).chain((to > from).then_some(to - px(0.5)))
    };
    steps(view.top(), view.bottom())
        .all(|y| steps(view.left(), view.right()).all(|x| hitbox.is_hovered_at(point(x, y), window)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, Context, InteractiveElement, ParentElement, Render, TestAppContext, div, size};

    fn whole(sight: &Sight) -> bool {
        sight.0.borrow().whole.is_some()
    }

    struct Page {
        sight: Sight,
        /// What lies over the question's corner, and its size.
        over: Option<Pixels>,
        /// Scrolled out of sight, a list doesn't draw it.
        away: bool,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .children((!self.away).then(|| div().relative().w(px(400.)).h(px(100.)).child(self.sight.mark())))
                .children(self.over.map(|side| div().absolute().left(px(400.) - side).top(px(100.) - side).size(px(200.)).occlude()))
        }
    }

    #[test]
    fn a_question_is_read_only_while_nothing_lies_over_it_and_its_window_is_in_front() {
        let mut app = TestAppContext::single();
        let (page, cx) = app.add_window_view(|_, _| Page { sight: Sight::default(), over: None, away: false });
        let sight = page.read_with(cx, |p, _| p.sight.clone());
        macro_rules! over {
            ($over:expr) => {
                page.update(cx, |p, cx| {
                    p.over = $over;
                    cx.notify();
                });
                cx.run_until_parked();
            };
        }
        macro_rules! wait {
            ($ms:expr) => {
                cx.executor().advance_clock(Duration::from_millis($ms));
                cx.run_until_parked();
            };
        }
        macro_rules! read {
            () => {
                cx.update(|_, cx| sight.read(cx))
            };
        }

        // Another window is in front.
        wait!(1000);
        assert_eq!(read!(), Err(COVERED));
        assert!(!sight.cut(), "there is nothing to scroll to");
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert_eq!(read!(), Err(NEW));
        wait!(200);
        cx.deactivate_window();
        wait!(1000);
        assert_eq!(read!(), Err(COVERED));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        wait!(200);
        assert_eq!(read!(), Err(NEW), "the time before doesn't count");

        // A corner of it is under something: not read, and what was not read before starts anew.
        over!(Some(px(20.)));
        wait!(1000);
        assert_eq!(read!(), Err(COVERED));
        over!(None);
        assert_eq!(read!(), Err(NEW));
        // Beside it, it covers nothing.
        over!(Some(px(0.)));
        wait!(300);
        assert_eq!(read!(), Ok(()));

        // Hidden before the next draw: what the window tells is enough.
        cx.deactivate_window();
        cx.update(|window, cx| {
            let sight = Sight::default();
            let all = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(100.)));
            sight.drawn(all, all, cx.background_executor().now());
            assert!(whole(&sight));
            sight.window(window, cx);
            assert!(!whole(&sight));
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();

        // Read once, it stays read.
        over!(Some(px(20.)));
        cx.deactivate_window();
        assert_eq!(read!(), Ok(()));
    }

    #[test]
    fn a_key_says_a_window_is_in_front_only_where_nothing_else_ever_does() {
        fn read(sight: &Sight, cx: &mut gpui::VisualTestContext) -> Result<(), &'static str> {
            cx.update(|_, cx| sight.read(cx))
        }
        fn wait(cx: &mut gpui::VisualTestContext) {
            cx.executor().advance_clock(READ);
            cx.run_until_parked();
        }
        let page = || Page { sight: Sight::default(), over: None, away: false };
        // Where windows are told, a key says nothing.
        let mut app = TestAppContext::single();
        let (told, cx) = app.add_window_view(|_, _| page());
        let sight = told.read_with(cx, |p, _| p.sight.clone());
        cx.simulate_keystrokes("x");
        wait(cx);
        assert_eq!(read(&sight, cx), Err(COVERED));

        let mut app = TestAppContext::single();
        app.set_global(NoManager);
        let (view, cx) = app.add_window_view(|_, _| page());
        let sight = view.read_with(cx, |p, _| p.sight.clone());
        // Another window of ours may lie over it.
        let other = cx.add_empty_window().update(|window, _| window.window_handle());
        cx.simulate_keystrokes("x");
        wait(cx);
        assert_eq!(read(&sight, cx), Err(COVERED));
        cx.update_window(other, |_, window, _| window.remove_window()).unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes("x");
        assert_eq!(read(&sight, cx), Err(NEW), "the time before the key doesn't count");
        wait(cx);
        assert_eq!(read(&sight, cx), Ok(()));
        // One opened since does too, and the time under it was no reading.
        let other = cx.add_empty_window().update(|window, _| window.window_handle());
        wait(cx);
        assert_eq!(read(&sight, cx), Err(COVERED));
        cx.update_window(other, |_, window, _| window.remove_window()).unwrap();
        cx.run_until_parked();
        assert_eq!(read(&sight, cx), Err(NEW));

        // Told once that it went behind, it is told when it is in front as well: no key says so any more, for the next
        // question neither.
        cx.update(|window, cx| sight.window(window, cx));
        cx.simulate_keystrokes("x");
        wait(cx);
        assert_eq!(read(&sight, cx), Err(COVERED));
        let next = Sight::default();
        view.update(cx, |p, cx| {
            p.sight = next.clone();
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("x");
        wait(cx);
        assert_eq!(read(&next, cx), Err(COVERED));
    }

    #[test]
    fn a_question_scrolled_away_behind_another_window_is_to_be_scrolled_to_once_back() {
        let mut app = TestAppContext::single();
        let (page, cx) = app.add_window_view(|_, _| Page { sight: Sight::default(), over: None, away: false });
        let sight = page.read_with(cx, |p, _| p.sight.clone());
        let read = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| sight.read(cx));
        let away = |cx: &mut gpui::VisualTestContext, away: bool| {
            page.update(cx, |p, cx| {
                p.away = away;
                cx.notify();
            });
            cx.run_until_parked();
        };
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert_eq!(read(cx), Err(NEW));
        cx.deactivate_window();
        cx.update(|window, cx| sight.window(window, cx));
        away(cx, true);
        assert!(read(cx) == Err(COVERED) && !sight.cut());
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.update(|window, cx| sight.window(window, cx));
        cx.executor().advance_clock(READ);
        assert!(read(cx).is_err_and(|why| why.starts_with("Read the whole question")) && sight.cut());
        // Scrolled to, it is still to be read.
        away(cx, false);
        assert_eq!(read(cx), Err(NEW));
        // What lies over it in its own window is not gone because the window is back.
        let over = |cx: &mut gpui::VisualTestContext, over| {
            page.update(cx, |p, cx| {
                p.over = over;
                cx.notify();
            });
            cx.run_until_parked();
        };
        over(cx, Some(px(20.)));
        cx.update(|window, cx| sight.window(window, cx));
        cx.executor().advance_clock(READ);
        assert_eq!(read(cx), Err(COVERED));
        over(cx, None);
        assert_eq!(read(cx), Err(NEW));
        cx.executor().advance_clock(READ);
        assert_eq!(read(cx), Ok(()));
    }

    #[test]
    fn a_question_is_whole_once_every_part_was_on_the_screen() {
        let now = Instant::now();
        let view = Bounds::new(point(px(0.), px(100.)), size(px(400.), px(200.)));
        let at = |top: f32, height: f32| Bounds::new(point(px(0.), px(top)), size(px(400.), px(height)));
        let sight = Sight::default();
        sight.drawn(at(250., 100.), view, now);
        assert!(!whole(&sight), "its end is below the edge");
        sight.drawn(at(150., 100.), view, now);
        assert!(whole(&sight));
        sight.drawn(at(150., 130.), view, now);
        assert!(whole(&sight), "another size is drawn whole again");
        // Taller than the view: its top and its end are not enough, what is between them counts too.
        let sight = Sight::default();
        sight.drawn(at(100., 600.), view, now);
        sight.drawn(at(-300., 600.), view, now);
        assert!(!whole(&sight));
        for top in [-120., 60., 100.] {
            sight.drawn(at(top, 600.), view, now);
        }
        assert!(whole(&sight));
        // Not on the screen at all.
        let sight = Sight::default();
        sight.drawn(at(400., 50.), view, now);
        assert!(!whole(&sight));
    }
}
