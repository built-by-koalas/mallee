//! GPUI and the Mac text input system use UTF-16, the layout uses bytes and mallee edits characters.
use super::{Attaching, Theme, ThreadView};
use gpui::{
    App, Bounds, ClipboardItem, Context, Div, Entity, FocusHandle, HighlightStyle, InputHandler, KeyDownEvent,
    ListState, MouseButton, Pixels, Point, StyledText, TextLayout, UTF16Selection, Window, canvas, div, fill, point, prelude::*,
    px, size,
};
use mallee::compose::Composer;
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

#[derive(Default)]
pub(crate) struct Input {
    pub buf: Composer,
    anchor: usize,
    pub marked: Option<Range<usize>>,
    layout: Rc<RefCell<Option<TextLayout>>>,
    /// Scroll the caret into view once its new position is laid out.
    pub reveal: Rc<Cell<bool>>,
    /// A password: drawn as dots, never copied, and hidden from the system's text services.
    masked: bool,
}

impl Drop for Input {
    fn drop(&mut self) {
        if self.masked {
            drop(mallee::relay::ui::Zeroizing::new(std::mem::take(&mut self.buf.text)));
        }
    }
}

const DOT: &str = "•";

fn chars(text: &str, units: usize) -> usize {
    let mut used = 0;
    text.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= units
        })
        .count()
}

impl Input {
    pub(crate) fn masked() -> Self {
        // Room for the longest password, so typing one does not leave pieces behind in freed memory.
        let buf = Composer { text: String::with_capacity(2048), ..Default::default() };
        let mut input = Self::default();
        (input.masked, input.buf) = (true, buf);
        input
    }

    /// Everything typed, leaving the field empty.
    pub(crate) fn take(&mut self) -> String {
        let empty = if self.masked { Self::masked() } else { Self::default() };
        std::mem::take(&mut std::mem::replace(self, empty).buf.text)
    }

    /// The text as drawn, and a character's place in it.
    fn drawn(&self) -> String {
        if self.masked { DOT.repeat(self.buf.text.chars().count()) } else { self.buf.text.clone() }
    }

    fn drawn_byte(&self, at: usize) -> usize {
        if self.masked { at * DOT.len() } else { self.byte(at) }
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.buf.at)..self.anchor.max(self.buf.at)
    }

    fn byte(&self, at: usize) -> usize {
        self.buf.text.char_indices().nth(at).map_or(self.buf.text.len(), |(i, _)| i)
    }

    fn bytes(&self, range: Range<usize>) -> Range<usize> {
        self.byte(range.start)..self.byte(range.end)
    }

    fn utf16(&self, range: Range<usize>) -> Range<usize> {
        let pos = |at| self.buf.text[..self.byte(at)].encode_utf16().count();
        pos(range.start)..pos(range.end)
    }

    fn char_range(&self, range: Range<usize>) -> Range<usize> {
        chars(&self.buf.text, range.start)..chars(&self.buf.text, range.end)
    }

    pub(crate) fn replace(&mut self, range: Option<Range<usize>>, words: &str) -> usize {
        let r = range.map(|r| self.char_range(r)).or(self.marked.take()).unwrap_or_else(|| self.selection());
        let bytes = self.bytes(r.clone());
        self.buf.text.replace_range(bytes, words);
        self.buf.at = r.start + words.chars().count();
        self.anchor = self.buf.at;
        r.start
    }

    /// Words put before the rest, the caret and what is composed staying where they are in it.
    pub(super) fn prepend(&mut self, words: &str) {
        let n = words.chars().count();
        self.buf.text.insert_str(0, words);
        (self.buf.at, self.anchor) = (self.buf.at + n, self.anchor + n);
        self.marked = self.marked.take().map(|r| r.start + n..r.end + n);
    }

    /// A message that did not go, back before what was written since.
    pub(crate) fn put_before(&mut self, mut said: Composer) {
        if self.buf.text.is_empty() && self.buf.attached.is_empty() {
            (self.anchor, self.marked) = (said.at, None);
            self.buf = said;
            return;
        }
        if !said.text.is_empty() && !self.buf.text.is_empty() {
            said.text.push('\n');
        }
        self.prepend(&said.text);
        said.attached.append(&mut self.buf.attached);
        self.buf.attached = said.attached;
    }

    /// Characters taken out, the caret where they began.
    pub(crate) fn remove(&mut self, range: Range<usize>) {
        let bytes = self.bytes(range.clone());
        self.buf.text.replace_range(bytes, "");
        (self.buf.at, self.anchor, self.marked) = (range.start, range.start, None);
    }

    /// Bytes taken out, the caret staying where it is in the rest.
    pub(super) fn cut(&mut self, range: Range<usize>) {
        let at = |byte: usize| self.buf.text[..byte].chars().count();
        let (from, to) = (at(range.start), at(range.end));
        let place = |at: usize| if at >= to { at - (to - from) } else { at.min(from) };
        (self.buf.at, self.anchor, self.marked) = (place(self.buf.at), place(self.anchor), None);
        self.buf.text.replace_range(range, "");
    }

    fn at_point(&self, pos: Point<Pixels>) -> Option<usize> {
        let byte = self.layout.borrow().as_ref()?.index_for_position(pos).unwrap_or_else(|i| i);
        if self.masked {
            return Some((byte / DOT.len()).min(self.buf.text.chars().count()));
        }
        Some(self.buf.text[..self.buf.text.floor_char_boundary(byte)].chars().count())
    }

    pub(crate) fn edit(&mut self, event: &KeyDownEvent, cx: &mut App) -> bool {
        let m = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let sel = self.selection();
        // ⌘ on macOS, ctrl elsewhere.
        let secondary = if cfg!(target_os = "macos") { m.platform } else { m.control };
        if secondary {
            match key {
                "a" => {
                    self.anchor = 0;
                    self.buf.at = self.buf.text.chars().count();
                }
                "c" | "x" if self.masked => {}
                "c" | "x" if !sel.is_empty() => {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.buf.text[self.bytes(sel)].to_owned()));
                    if key == "x" {
                        self.replace(None, "");
                    }
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        self.replace(None, &text.replace("\r\n", "\n").replace('\r', "\n"));
                    }
                }
                "left" if m.platform => self.buf.home(),
                "right" if m.platform => self.buf.end(),
                // ctrl moves and deletes by word off macOS.
                "left" => self.buf.word_left(),
                "right" => self.buf.word_right(),
                "backspace" if !m.platform && !sel.is_empty() => {
                    self.replace(None, "");
                }
                "backspace" if !m.platform => self.buf.kill_word(),
                _ => return false,
            }
            if !matches!(key, "left" | "right" | "backspace") {
                return true;
            }
        } else {
            match key {
                "enter" if m.shift => {
                    self.replace(None, "\n");
                }
                "left" if !m.shift && !sel.is_empty() => self.buf.at = sel.start,
                "right" if !m.shift && !sel.is_empty() => self.buf.at = sel.end,
                "left" if m.alt => self.buf.word_left(),
                "right" if m.alt => self.buf.word_right(),
                "left" => self.buf.left(),
                "right" => self.buf.right(),
                "home" => self.buf.home(),
                "end" => self.buf.end(),
                "up" | "down" => {
                    let pos = self.layout.borrow().as_ref().and_then(|l| l.position_for_index(self.drawn_byte(self.buf.at)));
                    if let Some(at) =
                        pos.and_then(|p| self.at_point(p + point(px(0.), px(if key == "up" { -12. } else { 34. }))))
                    {
                        self.buf.at = at;
                    } else {
                        self.buf.vertical(key == "up");
                    }
                }
                "backspace" | "delete" if !sel.is_empty() => {
                    self.replace(None, "");
                }
                "backspace" if m.alt => self.buf.kill_word(),
                "backspace" => self.buf.back(),
                "delete" => self.buf.delete(),
                _ => return false,
            }
        }
        if !m.shift || matches!(key, "backspace" | "delete") {
            self.anchor = self.buf.at;
        }
        true
    }
}

impl ThreadView {
    pub(crate) fn bind_input(&mut self, page: Div, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if std::mem::take(&mut self.compose.focus_on_open) {
            window.focus(&self.compose.focus, cx);
        }
        let page = page.on_action(cx.listener(|v, _: &crate::Next, window, cx| {
            let ours = v.compose.focus.is_focused(window) && v.compose.editable() && !v.compose.asking();
            if !ours || !v.attach_take(cx) {
                cx.propagate();
            }
        }));
        self.bind_field(page.on_key_down(cx.listener(Self::key_down)), cx)
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let m = stroke.modifiers;
        if self.compose.replaced {
            return;
        }
        // Enter on a focused button in the thread or the plan presses it, never sends the draft.
        if stroke.key == "enter" && !self.compose.focus.is_focused(window) {
            return;
        }
        if !self.compose.keyboard_ready && !m.modified() {
            if stroke.key == "tab" && !event.is_held {
                self.compose.keyboard_ready = true;
                self.compose.notice = None;
                self.update_tail(true, cx);
            } else if matches!(stroke.key.as_str(), "enter" | "escape") || stroke.key.parse::<u8>().is_ok() {
                self.notice("The input target changed. Click it or press Tab to continue.".into(), cx);
            } else {
                return;
            }
            return cx.stop_propagation();
        }
        if self.compose.editable() && self.compose.input().marked.is_some() {
            return;
        }
        if self.compose.editable() && !self.compose.asking() && self.attach_key(event, cx) {
            return cx.stop_propagation();
        }
        if !m.platform && !m.shift && !m.control && m.alt && stroke.key == "enter" {
            if !event.is_held {
                self.queue_draft(cx);
            }
        } else if !m.platform && !m.shift && !m.control && !m.alt && stroke.key == "escape" {
            if !event.is_held {
                self.escape(cx);
            }
        } else if !m.platform && !m.shift && !m.control && !m.alt && stroke.key == "enter" {
            if !event.is_held {
                self.submit(cx);
            }
        } else if !self.compose.editable() {
            if m.modified() {
                return;
            }
            let Ok(n @ 1..=9) = stroke.key.parse::<usize>() else { return };
            if !event.is_held {
                self.stage(n, window, cx);
            }
        } else if self.compose.input_mut().edit(event, cx) {
            self.edited(window, cx);
        } else {
            return;
        }
        cx.stop_propagation();
    }

    pub(super) fn editor(&self, agent: &str, theme: &Theme, cx: &Context<Self>) -> Div {
        let placeholder = if !self.compose.asking() && self.plan.picked_line().is_some() {
            " Comment on this line…".into()
        } else {
            format!(" Tell {agent} more…")
        };
        self.field(placeholder, 23., theme, cx)
    }
}

impl Field for ThreadView {
    fn input(&self) -> &Input {
        self.compose.input()
    }
    fn input_mut(&mut self) -> &mut Input {
        self.compose.input_mut()
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.compose.focus
    }
    fn editable(&self) -> bool {
        self.compose.editable()
    }
    fn revision(&self) -> u64 {
        self.compose.revision
    }
    fn clicked(&mut self) {
        self.compose.keyboard_ready = true;
        self.compose.notice = None;
    }
    fn scroller(&self) -> Option<ListState> {
        Some(self.list.clone())
    }

    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.compose.focus);
        let input = self.compose.input();
        // Follow the document's end only while editing at the end of the draft.
        let at_end = input.buf.at == input.buf.text.chars().count();
        if !at_end {
            self.list.pause_following_tail();
            input.reveal.set(true);
        }
        self.update_tail(at_end, cx);
        if !self.compose.asking() {
            self.attach_edited(cx);
        }
    }
}

/// Text editing and native input are shared. Only the composer handles sending and answering.
pub(crate) trait Field: Sized + 'static {
    fn input(&self) -> &Input;
    fn input_mut(&mut self) -> &mut Input;
    fn field_focus(&self) -> &FocusHandle;
    fn editable(&self) -> bool {
        true
    }
    /// Changes when the field is replaced, so a click on an old one is ignored.
    fn revision(&self) -> u64 {
        0
    }
    fn clicked(&mut self) {}
    /// The list to scroll so the caret stays in view.
    fn scroller(&self) -> Option<ListState> {
        None
    }
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>);

    fn bind_field(&self, page: Div, cx: &Context<Self>) -> Div {
        let focus = self.field_focus().clone();
        let view = cx.entity();
        page.track_focus(&focus).when(self.editable(), |p| {
            p.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, Handler { view, bounds }, cx);
                    },
                )
                .absolute()
                .size_full(),
            )
        })
    }

    fn field(&self, placeholder: String, height: f32, theme: &Theme, cx: &Context<Self>) -> Div {
        let input = self.input();
        let empty = input.buf.text.is_empty();
        let mut text = if empty { placeholder } else { input.drawn() };
        if text.ends_with('\n') {
            text.push('\u{200b}');
        }
        let highlight = input.marked.clone().unwrap_or_else(|| input.selection());
        let styled = StyledText::new(text).with_highlights((!highlight.is_empty()).then(|| {
            (input.drawn_byte(highlight.start)..input.drawn_byte(highlight.end), HighlightStyle { background_color: Some(theme.tint_s), ..Default::default() })
        }));
        let layout = styled.layout().clone();
        let placed = input.layout.clone();
        let focus = self.field_focus().clone();
        let revision = self.revision();
        let caret = input.drawn_byte(input.buf.at);
        let color = theme.tint;
        let reveal = input.reveal.clone();
        let list = self.scroller();
        div()
            .relative()
            .w_full()
            .min_h(px(height))
            .cursor_text()
            .when(empty, |d| d.text_color(theme.t3))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                    if this.revision() != revision {
                        return;
                    }
                    window.focus(this.field_focus(), cx);
                    this.clicked();
                    cx.notify();
                    let input = this.input_mut();
                    if let Some(at) = input.at_point(e.position) {
                        input.buf.at = at;
                        if !e.modifiers.shift {
                            input.anchor = at;
                        }
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    let input = this.input_mut();
                    if let Some(at) = input.at_point(e.position) {
                        input.buf.at = at;
                        cx.notify();
                    }
                }
            }))
            .child(styled)
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let pos = layout.position_for_index(caret);
                        if focus.is_focused(window)
                            && let Some(pos) = pos
                        {
                            window.paint_quad(fill(
                                Bounds::new(pos + point(px(0.), px(1.)), size(px(2.), px(height - 3.))),
                                color,
                            ));
                        }
                        if reveal.take()
                            && let Some(pos) = pos
                            && let Some(list) = &list
                        {
                            let view = list.viewport_bounds();
                            let (top, bottom) = (pos.y - px(12.), pos.y + px(35.));
                            let by = if top < view.top() {
                                top - view.top()
                            } else if bottom > view.bottom() {
                                bottom - view.bottom()
                            } else {
                                px(0.)
                            };
                            if by != px(0.) {
                                list.scroll_by(by);
                                window.refresh();
                            }
                        }
                        placed.replace(Some(layout));
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

struct Handler<V: Field> {
    view: Entity<V>,
    bounds: Bounds<Pixels>,
}

impl<V: Field> InputHandler for Handler<V> {
    fn prefers_ime_for_printable_keys(&mut self, _: &mut Window, _: &mut App) -> bool {
        true
    }

    fn element_bounds(&mut self, _: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        Some(self.bounds)
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        let d = self.view.read(cx).input();
        let range = d.char_range(range);
        *actual = Some(d.utf16(range.clone()));
        if d.masked {
            return Some(DOT.repeat(d.utf16(range).len()));
        }
        Some(d.buf.text[d.bytes(range)].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, cx: &mut App) -> Option<UTF16Selection> {
        let d = self.view.read(cx).input();
        Some(UTF16Selection { range: d.utf16(d.selection()), reversed: d.anchor > d.buf.at })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut App) {
        self.view.update(cx, |view, cx| {
            let d = view.input_mut();
            let r = d.char_range(range);
            d.anchor = r.start;
            d.buf.at = r.end;
            window.notify_text_selection_changed(view.field_focus());
            cx.notify();
        });
    }

    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut App) -> Option<usize> {
        Some(self.view.read(cx).input().buf.text.encode_utf16().count())
    }

    fn marked_text_range(&mut self, _: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        let d = self.view.read(cx).input();
        d.marked.clone().map(|r| d.utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut App) {
        self.view.update(cx, |view, cx| {
            view.input_mut().marked = None;
            view.edited(window, cx);
        });
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut App) {
        self.view.update(cx, |view, cx| {
            if view.editable() {
                view.input_mut().replace(range, text);
                view.edited(window, cx);
            }
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.view.update(cx, |view, cx| {
            if !view.editable() {
                return;
            }
            let d = view.input_mut();
            let start = d.replace(range, text);
            d.marked = (!text.is_empty()).then_some(start..d.buf.at);
            if let Some(s) = selection {
                d.anchor = start + chars(text, s.start);
                d.buf.at = start + chars(text, s.end);
            }
            view.edited(window, cx);
        });
    }

    fn bounds_for_range(&mut self, range: Range<usize>, _: &mut Window, cx: &mut App) -> Option<Bounds<Pixels>> {
        let d = self.view.read(cx).input();
        let index = d.drawn_byte(chars(&d.buf.text, range.start));
        let pos = d.layout.borrow().as_ref()?.position_for_index(index)?;
        Some(Bounds::new(pos, size(px(2.), self.bounds.size.height.min(px(23.)))))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, cx: &mut App) -> Option<usize> {
        let d = self.view.read(cx).input();
        let at = d.at_point(p)?;
        Some(d.utf16(0..at).end)
    }
}

#[cfg(test)]
#[test]
fn mac_text_ranges_edit_whole_characters_and_replace_marked_text() {
    let mut d = Input::default();
    d.replace(None, "a🍃日");
    assert_eq!(d.utf16(1..2), 1..3);
    d.replace(Some(1..3), "に");
    d.marked = Some(1..2);
    d.replace(None, "本");
    assert_eq!(d.buf.text, "a本日");
    assert_eq!(d.selection(), 2..2);
    assert!(d.marked.is_none());
}

#[cfg(all(test, not(target_os = "macos")))]
#[test]
fn ctrl_moves_and_deletes_by_word_off_mac() {
    let mut d = Input::default();
    d.replace(None, "say hello world");
    let key = |d: &mut Input, keys: &'static str| {
        let event = KeyDownEvent { keystroke: gpui::Keystroke::parse(keys).unwrap(), is_held: false, prefer_character_input: false };
        gpui::TestAppContext::single().update(|cx| assert!(d.edit(&event, cx)));
    };
    key(&mut d, "ctrl-backspace");
    assert_eq!(d.buf.text, "say hello ");
    key(&mut d, "ctrl-left");
    assert_eq!(d.selection(), 4..4);
}

#[cfg(test)]
#[test]
fn a_masked_field_draws_dots_and_is_never_copied() {
    let mut d = Input::masked();
    d.replace(None, "né sécret 🍃");
    assert_eq!(d.drawn(), "•".repeat(11));
    assert_eq!(d.drawn_byte(11), d.drawn().len());
    let keys = if cfg!(target_os = "macos") { ["cmd-a", "cmd-c", "cmd-x"] } else { ["ctrl-a", "ctrl-c", "ctrl-x"] };
    gpui::TestAppContext::single().update(|cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
        for k in keys {
            let keystroke = gpui::Keystroke::parse(k).unwrap();
            assert!(d.edit(&KeyDownEvent { keystroke, is_held: false, prefer_character_input: false }, cx));
        }
        assert_eq!(cx.read_from_clipboard().and_then(|i| i.text()).as_deref(), Some("before"));
    });
    assert_eq!(d.take(), "né sécret 🍃");
    assert!(d.masked && d.buf.text.is_empty() && d.buf.at == 0);
}
