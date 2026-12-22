//! One change at a time on a relay page: confirmed first where it takes something away or trusts a device, run in the
//! background, asking for the secrets it needs, and what came of it.
use super::{
    Me,
    api::{Step, ThreadStep},
    form::{Look, Prompter, button, hex, small},
};
use crate::Theme;
use gpui::{Context, Entity, EventEmitter, FontWeight, SharedString, Task, Window, div, prelude::*, px};

/// A change waiting for the person's yes.
pub(crate) struct Offer {
    pub step: Step,
    pub ask: SharedString,
    pub about: SharedString,
    /// Shown in full, to compare with what the other person or screen says.
    pub fingerprint: Option<String>,
    pub yes: &'static str,
    pub danger: bool,
}

pub(crate) struct Steps {
    me: Me,
    pub offer: Option<Offer>,
    pub prompter: Entity<Prompter>,
    pub busy: Option<Task<()>>,
    pub note: Option<(SharedString, bool)>,
}

/// This step went through: what the page shows is out of date.
pub(crate) struct Done(pub Step);
impl EventEmitter<Done> for Steps {}

/// It did not, maybe because what the page shows is out of date.
pub(crate) struct Failed(pub Step);
impl EventEmitter<Failed> for Steps {}

impl Steps {
    pub fn new(me: Me, cx: &mut Context<Self>) -> Self {
        let prompter = cx.new(|_| Prompter::default());
        cx.observe(&prompter, |_, _, cx| cx.notify()).detach();
        Self { me, offer: None, prompter, busy: None, note: None }
    }

    pub fn offer(&mut self, offer: Offer, cx: &mut Context<Self>) {
        if self.busy.is_none() {
            (self.offer, self.note) = (Some(offer), None);
            cx.notify();
        }
    }

    pub fn run(&mut self, step: Step, said: impl Into<SharedString>, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        (self.offer, self.note) = (None, None);
        let said = said.into();
        let ask = self.prompter.update(cx, |p, cx| p.ask(cx));
        let sent = step.clone();
        // Asked for, so it goes on when the page closes.
        let answer = self.me.ask(move |api| api.act(&sent, ask)).kept();
        self.busy = Some(cx.spawn(async move |this, cx| {
            let Some(done) = answer.get().await else { return };
            this.update(cx, |s, cx| {
                s.busy = None;
                s.prompter.update(cx, |p, cx| p.cancel(cx));
                match done {
                    Ok(()) => {
                        s.note = Some((said, false));
                        cx.emit(Done(step));
                    }
                    Err(e) => {
                        s.note = Some((e.into(), true));
                        cx.emit(Failed(step));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn yes(&mut self, cx: &mut Context<Self>) {
        if let Some(offer) = self.offer.take() {
            self.run(offer.step, "Done.", cx);
        }
    }
}

impl Render for Steps {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mono = crate::theme::mono(cx);
        let t = cx.global::<Theme>();
        let asking = self.prompter.read(cx).open();
        let boxed = || div().w_full().max_w(px(560.)).p(px(14.)).rounded(px(8.)).bg(t.pop).border_1().border_color(t.line2);
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .when(asking, |d| d.child(boxed().child(self.prompter.clone())))
            .when(self.busy.is_some() && !asking, |d| d.child(small("Asking the relay…", t)))
            .when_some(self.offer.as_ref(), |d, offer| {
                d.child(
                    boxed()
                        .debug_selector(|| "offer".into())
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(div().child(offer.ask.clone()))
                        .child(small(offer.about.clone(), t))
                        .when_some(offer.fingerprint.as_ref(), |d, f| {
                            d.child(div().debug_selector(|| "fingerprint".into()).p(px(11.)).rounded(px(7.)).bg(t.code).child(hex(f, mono, t)))
                        })
                        // Out of the step itself, so that whoever gets the key is who was shown.
                        .when_some(if let Step::Thread(_, ThreadStep::Rotate(key)) = &offer.step { Some(key) } else { None }, |d, key| {
                            let part = |id: &'static str, words: &'static str, list: &[(String, String)]| {
                                (!list.is_empty()).then(|| {
                                    div().flex().flex_col().gap(px(6.)).child(small(words, t)).children(list.iter().map(|(who, fingerprint)| {
                                        let tag = format!("{id}-{fingerprint}");
                                        div()
                                            .debug_selector(move || tag)
                                            .p(px(11.))
                                            .rounded(px(7.))
                                            .bg(t.code)
                                            .child(div().font_weight(FontWeight::MEDIUM).child(who.clone()))
                                            .child(hex(fingerprint, mono, t))
                                    }))
                                })
                            };
                            d.children(part("leave", "Out, and reads no new posts:", &key.leaves))
                                .children(part("join", "Comes in:", &key.joins))
                                .children(part("stay", "Stays:", &key.stays))
                        })
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(
                                    button("offer-yes", offer.yes, if offer.danger { Look::Danger } else { Look::Main }, true, t)
                                        .on_click(cx.listener(|s, _, _, cx| s.yes(cx))),
                                )
                                .child(button("offer-no", "Cancel", Look::Plain, true, t).on_click(cx.listener(|s, _, _, cx| {
                                    s.offer = None;
                                    cx.notify();
                                }))),
                        ),
                )
            })
            .when_some(self.note.clone(), |d, (note, bad)| {
                d.child(
                    div()
                        .debug_selector(|| "steps-note".into())
                        .text_size(px(12.5))
                        .text_color(if bad { t.delt } else { t.addt })
                        .child(note),
                )
            })
    }
}
