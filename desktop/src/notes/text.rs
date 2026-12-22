//! A text field of its own: the notes search, a reply, and a note's title, summary and body while edited.
use crate::{
    Theme,
    compose::input::{Field, Input},
};
use gpui::{Context, EventEmitter, FocusHandle, KeyDownEvent, ListState, Role, Window, prelude::*};

pub(crate) enum Key {
    Enter,
    Up,
    Down,
    Escape,
    Save,
}

pub(crate) struct Text {
    input: Input,
    focus: FocusHandle,
    hint: &'static str,
    height: f32,
    /// Several lines: Enter breaks one, ↑↓ move the caret.
    lines: bool,
    /// The list it is in, scrolled to keep the caret in view.
    list: Option<ListState>,
    pub focus_on_open: bool,
}

impl EventEmitter<Key> for Text {}

impl Text {
    pub fn new(text: &str, hint: &'static str, height: f32, cx: &Context<Self>) -> Self {
        let mut input = Input::default();
        input.buf.text = text.to_owned();
        Self { input, focus: cx.focus_handle().tab_stop(true), hint, height, lines: false, list: None, focus_on_open: false }
    }

    pub fn lines(mut self, list: ListState) -> Self {
        (self.lines, self.list) = (true, Some(list));
        self
    }

    pub fn focused(mut self) -> Self {
        self.focus_on_open = true;
        self
    }

    pub fn text(&self) -> &str {
        &self.input.buf.text
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.input = Input::default();
        cx.notify();
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.marked.is_some() {
            return;
        }
        let plain = !e.keystroke.modifiers.modified();
        match e.keystroke.key.as_str() {
            "s" if e.keystroke.modifiers.secondary(cx) => cx.emit(Key::Save),
            "escape" if plain => cx.emit(Key::Escape),
            "enter" if plain && self.lines => {
                self.input.replace(None, "\n");
                self.edited(window, cx);
            }
            "enter" if plain => {
                if !e.is_held {
                    cx.emit(Key::Enter);
                }
            }
            "up" if plain && !self.lines => cx.emit(Key::Up),
            "down" if plain && !self.lines => cx.emit(Key::Down),
            _ if self.input.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Field for Text {
    fn input(&self) -> &Input {
        &self.input
    }
    fn input_mut(&mut self) -> &mut Input {
        &mut self.input
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.focus
    }
    fn scroller(&self) -> Option<ListState> {
        self.list.clone()
    }
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = &mut self.input.buf.text;
        if !self.lines && text.contains(['\n', '\r']) {
            *text = text.replace(['\n', '\r'], " ");
        }
        self.input.reveal.set(true);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
}

impl Render for Text {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.focus_on_open) {
            window.focus(&self.focus, cx);
        }
        let t = cx.global::<Theme>();
        let field = self.field(self.hint.into(), self.height, t, cx);
        self.bind_field(field, cx)
            .id(self.hint)
            .debug_selector(|| format!("field-{}", self.hint))
            .role(if self.lines { Role::MultilineTextInput } else { Role::TextInput })
            .aria_label(self.hint)
            .aria_value(self.text().to_owned())
            .on_key_down(cx.listener(Self::key_down))
    }
}
