//! The relay pages' one-line fields, buttons and secret prompts. Editing is the composer's own input.
use super::api::{Ask, Secret};
use crate::{
    Theme,
    compose::input::{Field, Input},
};
use gpui::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, Role, SharedString, Stateful, Window,
    div, prelude::*, px,
};
use mallee::relay::ui::Zeroizing;
use std::sync::mpsc;

/// Runs `job` on a thread of its own: it may wait for ssh, or for the person to type, which would hold up the
/// background pool.
pub(crate) fn blocking<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> async_channel::Receiver<T> {
    let (send, answer) = async_channel::bounded(1);
    std::thread::spawn(move || send.send_blocking(job()));
    answer
}

/// A labelled line of text. Enter emits [`Entered`].
pub(crate) struct Line {
    pub label: &'static str,
    /// Small grey words at the label's right.
    hint: &'static str,
    placeholder: &'static str,
    input: Input,
    secret: bool,
    pub focus: FocusHandle,
}

pub(crate) struct Entered;
impl EventEmitter<Entered> for Line {}

impl Line {
    pub fn new(label: &'static str, hint: &'static str, placeholder: &'static str, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            label,
            hint,
            placeholder,
            input: Input::default(),
            secret: false,
            focus: cx.focus_handle().tab_stop(true),
        })
    }

    pub fn secret(label: &'static str, cx: &mut App) -> Entity<Self> {
        let line = Self::new(label, "", "", cx);
        line.update(cx, |l, _| (l.input, l.secret) = (Input::masked(), true));
        line
    }

    pub fn text(&self) -> &str {
        self.input.buf.text.trim()
    }

    pub fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.input.take();
        self.input.replace(None, text);
        cx.notify();
    }

    /// The secret typed, which leaves the field.
    pub fn take(&mut self, cx: &mut Context<Self>) -> Zeroizing<String> {
        cx.notify();
        Zeroizing::new(self.input.take())
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.marked.is_some() {
            return;
        }
        match e.keystroke.key.as_str() {
            "enter" if !e.is_held => cx.emit(Entered),
            "enter" => {}
            _ if self.input.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Field for Line {
    fn input(&self) -> &Input {
        &self.input
    }
    fn input_mut(&mut self) -> &mut Input {
        &mut self.input
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.focus
    }
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A pasted secret ends in a line break; one inside it is left there, for the relay's own rule to refuse.
        let text = &self.input.buf.text;
        if if self.secret { text.ends_with(['\n', '\r']) } else { text.contains(['\n', '\r', '\t']) } {
            let text = if self.secret {
                let typed = Zeroizing::new(self.input.take());
                Zeroizing::new(typed.trim_end_matches(['\n', '\r']).to_owned())
            } else {
                Zeroizing::new(self.input.take().replace(['\n', '\r', '\t'], " ").trim_end().to_owned())
            };
            self.input.replace(None, &text);
        }
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
}

impl Render for Line {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let focused = self.focus.is_focused(window);
        let label = self.label;
        let field = self
            .bind_field(
                self.field(self.placeholder.into(), 18., t, cx).whitespace_nowrap().overflow_hidden(),
                cx,
            )
            .id(label)
            .debug_selector(move || format!("field-{label}"))
            .role(if self.secret { Role::PasswordInput } else { Role::TextInput })
            .aria_label(label)
            .when(!self.secret, |f| f.aria_value(self.input.buf.text.clone()))
            .relative()
            .h(px(36.))
            .px(px(11.))
            .flex()
            .items_center()
            .rounded(px(7.))
            .bg(t.code)
            .border_1()
            .border_color(if focused { t.tint } else { t.line2 })
            .on_key_down(cx.listener(Self::key_down));
        #[cfg(all(debug_assertions, feature = "proof"))]
        let field = field.child(super::proof::spot(label));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(labelled(label, self.hint, t))
            .child(field)
    }
}

/// A field's label with grey words at its right.
pub(crate) fn labelled(label: &'static str, hint: &'static str, t: &Theme) -> Div {
    div()
        .flex()
        .justify_between()
        .text_size(px(12.5))
        .text_color(t.t2)
        .child(label)
        .child(div().text_size(px(12.)).text_color(t.t3).child(hint))
}

pub(crate) fn small(text: impl Into<SharedString>, t: &Theme) -> Div {
    div().text_size(px(12.5)).line_height(px(18.)).text_color(t.t3).child(text.into())
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Look {
    /// The page's one main action.
    Main,
    Plain,
    /// Text alone, in the accent colour.
    Link,
    /// Takes something away.
    Danger,
}

/// A button by its words, which also name it for tests and screen readers.
pub(crate) fn button(id: impl Into<SharedString>, words: impl Into<SharedString>, look: Look, enabled: bool, t: &Theme) -> Stateful<Div> {
    let (id, words) = (id.into(), words.into());
    let (hover, focus, tag) = (t.sel, t.tint, id.clone());
    #[cfg(all(debug_assertions, feature = "proof"))]
    let spot = super::proof::spot(&id);
    let button = div();
    #[cfg(all(debug_assertions, feature = "proof"))]
    let button = button.relative().child(spot);
    button
        .id(id)
        .debug_selector(move || tag.to_string())
        .role(Role::Button)
        .aria_label(words.clone())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(26.))
        .rounded(px(6.))
        .text_size(px(12.5))
        .border_1()
        .border_color(gpui::transparent_black())
        .focusable()
        .tab_stop(enabled)
        .focus_visible(move |s| s.border_color(focus))
        .when(look != Look::Link, |b| b.px(px(11.)))
        .map(|b| match look {
            Look::Main => b.bg(t.pri).text_color(t.on_pri).font_weight(FontWeight::MEDIUM),
            Look::Plain => b.bg(t.hov).hover(move |s| s.bg(hover)),
            Look::Danger => b.bg(t.hov).text_color(t.delt).hover(move |s| s.bg(hover)),
            Look::Link => b.text_color(t.tint_t),
        })
        .map(|b| if enabled { b.cursor_pointer() } else { b.opacity(0.5) })
        .child(words)
}

/// A whole fingerprint as typed or pasted, without its spaces.
pub(crate) fn fingerprint(typed: &str) -> Option<String> {
    let digits: String = typed.chars().filter(|c| !c.is_whitespace()).map(|c| c.to_ascii_lowercase()).collect();
    (digits.len() == 64 && digits.chars().all(|c| c.is_ascii_hexdigit())).then_some(digits)
}

/// Hex in groups of four, wrapped where the column ends: to read aloud and compare.
pub(crate) fn hex(text: &str, mono: &'static str, t: &Theme) -> Div {
    let groups: Vec<_> = text.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect();
    div().font_family(mono).text_size(px(12.5)).line_height(px(19.)).text_color(t.t1).child(groups.join(" "))
}

type Question = (Secret, mpsc::SyncSender<Zeroizing<String>>);

struct Asking {
    secret: Secret,
    field: Entity<Line>,
    reply: mpsc::SyncSender<Zeroizing<String>>,
}

/// Asks the person for what a background step needs, one secret at a time. Letting go of it cancels the step.
#[derive(Default)]
pub(crate) struct Prompter {
    asking: Option<Asking>,
    focus_on_open: bool,
    listen: Option<gpui::Task<()>>,
}

pub(crate) const CANCELLED: &str = "Cancelled. Nothing changed.";

impl Prompter {
    /// What a background step calls to ask.
    pub fn ask(&mut self, cx: &mut Context<Self>) -> Ask {
        let (send, questions) = async_channel::bounded::<Question>(1);
        self.asking = None;
        self.listen = Some(cx.spawn(async move |this, cx| {
            while let Ok(question) = questions.recv().await {
                if this.update(cx, |p, cx| p.show(question, cx)).is_err() {
                    return;
                }
            }
            this.update(cx, |p, cx| {
                p.asking = None;
                cx.notify();
            })
            .ok();
        }));
        Box::new(move |secret| {
            let (reply, answer) = mpsc::sync_channel(1);
            send.send_blocking((secret, reply)).map_err(|_| CANCELLED)?;
            // The other end goes when the person cancels.
            answer.recv().map_err(|_| CANCELLED.to_owned())
        })
    }

    pub fn open(&self) -> bool {
        self.asking.is_some()
    }

    fn show(&mut self, (secret, reply): Question, cx: &mut Context<Self>) {
        let label = match secret {
            Secret::Save(_) => "Type or paste the kit back",
            Secret::Kit => "Recovery kit",
            Secret::Password => "Current password",
            Secret::NewPassword => "New password",
            Secret::ConfirmPassword => "New password again",
        };
        #[cfg(all(debug_assertions, feature = "proof"))]
        if let Secret::Save(kit) = &secret {
            super::proof::KIT.lock().unwrap().clone_from(kit);
        }
        let field = Line::secret(label, cx);
        cx.subscribe(&field, |p, _, _: &Entered, cx| p.answer(cx)).detach();
        self.asking = Some(Asking { secret, field, reply });
        self.focus_on_open = true;
        cx.notify();
    }

    fn answer(&mut self, cx: &mut Context<Self>) {
        if let Some(Asking { field, reply, .. }) = self.asking.take() {
            reply.send(field.update(cx, |f, cx| f.take(cx))).ok();
        }
        cx.notify();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        (self.asking, self.listen) = (None, None);
        cx.notify();
    }
}

impl Render for Prompter {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mono = crate::theme::mono(cx);
        let Some(asking) = &self.asking else { return div() };
        if std::mem::take(&mut self.focus_on_open) {
            window.focus(&asking.field.read(cx).focus.clone(), cx);
        }
        let t = cx.global::<Theme>();
        let kit = match &asking.secret {
            Secret::Save(kit) => Some(kit.clone()),
            _ => None,
        };
        div()
            .debug_selector(|| "prompter".into())
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when_some(kit, |d, kit| {
                let copied = kit.clone();
                d.child(div().font_weight(FontWeight::MEDIUM).child("Your recovery kit"))
                    .child(small(
                        "It is shown this once. With it you can replace a lost device or set a new password; anyone who has it can too. Keep it offline.",
                        t,
                    ))
                    .child(
                        div()
                            .debug_selector(|| "kit".into())
                            .p(px(11.))
                            .rounded(px(7.))
                            .bg(t.code)
                            .font_family(mono)
                            .text_size(px(12.5))
                            .line_height(px(19.))
                            .child(kit.to_string()),
                    )
                    .child(div().flex().child(button("copy-kit", "Copy", Look::Plain, true, t).on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.to_string()));
                    })))
            })
            .child(asking.field.clone())
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        button("prompt-continue", "Continue", Look::Main, true, t)
                            .on_click(cx.listener(|p, _, _, cx| p.answer(cx))),
                    )
                    .child(
                        button("prompt-cancel", "Cancel", Look::Plain, true, t)
                            .on_click(cx.listener(|p, _, _, cx| p.cancel(cx))),
                    ),
            )
    }
}
