//! @ in a composer: a picker under it of the checkout's notes, design frames and pull requests. What is
//! picked rides on the message as the lib's composer says it (`Composer::sent`), as the TUI sends it.
use super::input::{Field, Input};
use crate::Theme;
use gpui::{Context, Div, KeyDownEvent, Role, Task, div, prelude::*, px};
use mallee::compose::Attachment;
use std::{path::PathBuf, sync::Arc};

/// The most rows the picker shows.
const ROWS: usize = 8;

#[derive(Default)]
pub(crate) struct Attach {
    /// What the checkout can attach, read on the first @.
    all: Option<Arc<Vec<Attachment>>>,
    read: Option<Task<()>>,
    open: bool,
    picked: usize,
}

impl Attach {
    pub(crate) fn close(&mut self) {
        self.open = false;
    }
}

#[cfg(test)]
impl Attach {
    /// What can be attached, as if read.
    pub(crate) fn set_all(&mut self, all: Vec<Attachment>) {
        self.all = Some(Arc::new(all));
    }

    /// As if still reading.
    pub(crate) fn take_all(&mut self) -> Vec<Attachment> {
        self.all.take().expect("read").to_vec()
    }

    pub(crate) fn picked(&self) -> usize {
        self.picked
    }
}

/// The @word the caret ends: where its @ is, in characters, and what follows it.
fn query(input: &Input) -> Option<(usize, String)> {
    let before: Vec<char> = input.buf.text.chars().take(input.buf.at).collect();
    let at = before.iter().rposition(|&c| c == '@')?;
    if at > 0 && !before[at - 1].is_whitespace() {
        return None;
    }
    let q: String = before[at + 1..].iter().collect();
    (!q.contains(char::is_whitespace)).then_some((at, q))
}

fn kind(a: &Attachment) -> (&'static str, &'static [u8]) {
    macro_rules! svg {
        ($name:literal) => {
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/icons/", $name, ".svg"))
        };
    }
    match a {
        Attachment::Note { .. } => ("note", svg!("note")),
        Attachment::Frame { .. } => ("frame", svg!("design")),
        Attachment::Pr { .. } => ("pull request", svg!("branch")),
    }
}

/// A composer that takes attachments: the thread's, and a new thread's.
pub(crate) trait Attaching: Field {
    fn attach(&self) -> &Attach;
    fn attach_mut(&mut self) -> &mut Attach;
    /// The checkout whose notes, frames and pull requests @ offers.
    fn checkout(&self) -> PathBuf;
    /// After something is attached or taken off.
    fn attached_changed(&mut self, _: &mut Context<Self>) {}

    /// After an edit: the picker opens on an @word, follows it and closes after it. The first reads
    /// what can be attached, off the main thread (pull requests ask the forge).
    fn attach_edited(&mut self, cx: &mut Context<Self>) {
        let open = query(self.input()).is_some();
        let a = self.attach_mut();
        (a.open, a.picked) = (open, 0);
        if open && a.all.is_none() && a.read.is_none() {
            let root = self.checkout();
            let read = cx.background_spawn(async move { mallee::compose::attachable(&root) });
            self.attach_mut().read = Some(cx.spawn(async move |this, cx| {
                let all = Arc::new(read.await);
                this.update(cx, |view, cx| {
                    let a = view.attach_mut();
                    (a.all, a.read) = (Some(all), None);
                    cx.notify();
                })
                .ok();
            }));
        }
    }

    /// The picker's rows: what matches the @word, label or name.
    fn attach_rows(&self) -> Vec<Attachment> {
        let (Some(all), Some((_, q))) = (&self.attach().all, query(self.input())) else { return vec![] };
        let q = q.to_lowercase();
        let taken = &self.input().buf.attached;
        all.iter()
            .filter(|a| !taken.contains(a) && format!("{} {}", a.label(), a.line()).to_lowercase().contains(&q))
            .take(ROWS)
            .cloned()
            .collect()
    }

    /// Keys while the picker is open: ↑↓ move, ⏎ takes, whatever is held with it but ⇧ (a new line), esc closes it.
    /// True when the key was its.
    fn attach_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let (key, m) = (e.keystroke.key.as_str(), e.keystroke.modifiers);
        if !self.attach().open || m.modified() && (key != "enter" || m.shift) {
            return false;
        }
        let n = self.attach_rows().len();
        let a = self.attach_mut();
        match key {
            "up" if n > 0 => a.picked = (a.picked + n - 1) % n,
            "down" if n > 0 => a.picked = (a.picked + 1) % n,
            "enter" => return self.attach_take(cx),
            "escape" => a.open = false,
            _ => return false,
        }
        cx.notify();
        true
    }

    /// ⏎ or ⇥ in the open picker takes its row: nothing yet while it reads, and it closes where nothing matches.
    /// False when it is closed.
    fn attach_take(&mut self, cx: &mut Context<Self>) -> bool {
        let n = self.attach_rows().len();
        let a = self.attach_mut();
        if !a.open {
            return false;
        }
        let i = a.picked;
        if n > 0 {
            self.take_attachment(i, cx);
        } else if a.all.is_some() {
            a.open = false;
        }
        cx.notify();
        true
    }

    /// The row's attachment goes on the message, and its @word out of the words.
    fn take_attachment(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(picked) = self.attach_rows().into_iter().nth(i) else { return };
        let Some((at, _)) = query(self.input()) else { return };
        let input = self.input_mut();
        input.remove(at..input.buf.at);
        input.buf.attached.push(picked);
        self.attach_mut().open = false;
        self.attached_changed(cx);
        cx.notify();
    }

    /// The picker, under the composer.
    fn attach_menu(&self, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        if !self.attach().open {
            return None;
        }
        let rows = self.attach_rows();
        let mut menu = div()
            .debug_selector(|| "attach-menu".into())
            .mt(px(10.))
            .w(px(420.))
            .p(px(6.))
            .rounded(px(12.))
            .bg(t.pop)
            .border_1()
            .border_color(t.line2)
            .shadow_md()
            .text_size(px(13.5))
            .line_height(px(18.))
            .child(div().px(px(10.)).pt(px(6.)).pb(px(4.)).text_size(px(12.)).text_color(t.t3).child("Attach"));
        if rows.is_empty() {
            let why = if self.attach().all.is_none() { "Reading notes, designs and pull requests…" } else { "Nothing to attach matches" };
            return Some(menu.child(div().px(px(10.)).h(px(30.)).flex().items_center().text_color(t.t3).child(why)));
        }
        let picked = self.attach().picked;
        for (i, a) in rows.iter().enumerate() {
            let (word, svg) = kind(a);
            let hover = t.hov;
            menu = menu.child(
                div()
                    .id(("attach", i))
                    .debug_selector(move || format!("attach-{i}"))
                    .role(Role::MenuItem)
                    .aria_label(a.label())
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .when(i == picked, |r| r.bg(t.sel))
                    .when(i != picked, |r| r.hover(move |s| s.bg(hover)))
                    .child(gpui::svg().data(svg).size(px(15.)).flex_none().text_color(t.t2))
                    .child(div().flex_1().min_w_0().truncate().child(a.label()))
                    .child(div().flex_none().text_size(px(12.)).text_color(t.t3).child(word))
                    .on_click(cx.listener(move |this, _, _, cx| this.take_attachment(i, cx))),
            );
        }
        Some(menu)
    }

    /// What is attached to the message, each with its ×.
    fn attached(&self, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        let all = &self.input().buf.attached;
        if all.is_empty() {
            return None;
        }
        Some(div().flex().flex_wrap().gap(px(6.)).pb(px(10.)).children(all.iter().enumerate().map(|(i, a)| {
            let (_, svg) = kind(a);
            div()
                .debug_selector(move || format!("attached-{i}"))
                .h(px(24.))
                .pl(px(8.))
                .pr(px(4.))
                .rounded(px(6.))
                .bg(t.sel)
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .text_color(t.t1)
                .child(gpui::svg().data(svg).size(px(13.)).flex_none().text_color(t.t2))
                .child(a.label())
                .child(
                    div()
                        .id(("unattach", i))
                        .debug_selector(move || format!("unattach-{i}"))
                        .role(Role::Button)
                        .aria_label(format!("Remove {}", a.label()))
                        .cursor_pointer()
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon!("x", t.t3).size(px(9.)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let all = &mut this.input_mut().buf.attached;
                            if i < all.len() {
                                all.remove(i);
                            }
                            this.attached_changed(cx);
                            cx.notify();
                        })),
                )
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_at_the_caret_after_an_at_is_the_query() {
        let mut input = Input::default();
        input.buf.set("see @plan");
        assert_eq!(query(&input), Some((4, "plan".into())));
        input.buf.set("mail@x");
        assert_eq!(query(&input), None);
        input.buf.set("see @plan now");
        assert_eq!(query(&input), None);
        input.buf.set("@");
        assert_eq!(query(&input), Some((0, String::new())));
    }
}
