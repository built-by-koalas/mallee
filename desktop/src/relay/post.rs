//! Writing to a team thread: a draft at the end of its posts, a review of the exact text and every device that can
//! read it, then the post. Drafts that wait are shown until they went out. Editing is the composer's own input.
use super::{
    api::{Step, ThreadStep},
    form::{Look, button, hex, small},
    initial,
    steps::Offer,
    team::{Link, Team, UNSIGNED},
};
use crate::{
    Theme,
    compose::input::{Field, Input},
};
use gpui::{Context, Div, FocusHandle, FontWeight, KeyDownEvent, ListState, Role, Stateful, Window, div, prelude::*, px};
use mallee::relay::ui::{HeldDraft, PublishOutcome, Recipient, Review, Since, draft_kept, sanitize};

/// How far the words being written are.
#[derive(Debug, PartialEq)]
pub(crate) enum Posting {
    Writing,
    Preparing,
    /// Exactly this text goes to exactly these devices, once the person says so.
    Review(Review, String),
    Sending,
}

impl Team {
    /// This device is in the signed audience and nothing holds the thread.
    pub(super) fn can_post(&self) -> bool {
        let row = self.row.as_ref().is_some_and(|r| !r.quarantined && !r.locked && !r.frozen);
        row && match &self.people {
            Some(p) => p.epoch > 0 && !p.frozen && p.members.iter().any(|m| m.you),
            // Offline since it was opened: this machine's copy says who can read it, and the post waits as a draft.
            None => matches!(self.link, Link::Lost(_)) && self.row.as_ref().is_some_and(|r| r.epoch > 0 && r.verified),
        }
    }

    /// The end of the document changed its height.
    pub(super) fn tail(&self) {
        let last = self.list.item_count() - 1;
        self.list.splice(last..last + 1, 1);
    }

    /// Says why something about a post did not work.
    pub(super) fn say(&mut self, why: String, cx: &mut Context<Self>) {
        self.said = Some((why, true));
        self.tail();
        cx.notify();
    }

    fn posting(&mut self, to: Posting, said: Option<(String, bool)>, cx: &mut Context<Self>) {
        (self.posting, self.said) = (to, said);
        self.tail();
        cx.notify();
    }

    /// Accounts to tell from each other, before their names are known.
    pub(super) fn meet<'a>(&mut self, them: impl Iterator<Item = &'a Recipient>) {
        self.names.learn(them.map(|r| (r.account.clone(), None)));
    }

    /// Whoever can read it changed, so what was reviewed or offered is out of date.
    pub(super) fn audience_changed(&mut self, cx: &mut Context<Self>) {
        self.steps.update(cx, |s, cx| {
            s.offer = None;
            cx.notify();
        });
        self.preparing = None;
        if matches!(self.posting, Posting::Review(..) | Posting::Preparing) {
            self.posting(Posting::Writing, Some(("The devices in this thread changed. Review your post again.".into(), true)), cx);
        }
    }

    /// Reads who would get it. Nothing leaves this machine.
    fn prepare(&mut self, cx: &mut Context<Self>) {
        // Without control characters, so that what is shown is what is sent.
        let text = sanitize(&self.draft.buf.text).trim().to_owned();
        if text.is_empty() || self.posting != Posting::Writing || !self.can_post() {
            return;
        }
        self.posting(Posting::Preparing, None, cx);
        let (log, sent) = (self.log.clone(), text.clone());
        let read = self.me.ask(move |api| api.review(&log, &sent));
        self.preparing = Some(cx.spawn(async move |this, cx| {
            let Some(review) = read.get().await else { return };
            this.update(cx, |v, cx| match review {
                Ok(review) => {
                    v.meet(review.recipients.iter().chain(review.since.iter().flat_map(|s| s.added.iter().chain(&s.removed))));
                    v.showing_devices = v.news(review.since.as_ref()).is_some();
                    v.posting(Posting::Review(review, text), None, cx);
                }
                Err(e) => v.posting(Posting::Writing, Some((e, true)), cx),
            })
            .ok();
        }));
    }

    fn publish(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.posting, Posting::Review(..)) || !self.can_post() {
            return;
        }
        let Posting::Review(review, text) = std::mem::replace(&mut self.posting, Posting::Sending) else { return };
        self.posting(Posting::Sending, None, cx);
        // Gone from the unsent words at once: coming back to the thread meanwhile must not offer them again.
        let (relay, log) = (self.relay.clone(), self.log.clone());
        relay.update(cx, |r, _| r.unsent.remove(&log));
        let (to, words) = (log.clone(), text.clone());
        let sent = self.me.act(move |api| api.publish(&to, &words, &review.code));
        cx.spawn(async move |this, cx| {
            let Some(sent) = sent.get().await else { return };
            let refused = matches!(&sent, Err(e) if !draft_kept(e));
            if refused {
                // Words written there since come after these.
                relay.update(cx, |r, _| {
                    let words = r.unsent.entry(log).or_default();
                    *words = if words.is_empty() { text } else { format!("{text}\n\n{words}") };
                });
            }
            this.update(cx, |v, cx| {
                if !refused {
                    v.draft.take();
                }
                let said = match sent {
                    Ok(PublishOutcome::Sent { row, .. }) => {
                        v.changed(row, cx);
                        None
                    }
                    Ok(PublishOutcome::QueuedOffline { row, .. }) => {
                        v.changed(row, cx);
                        Some(("Offline. Your post is kept on this device and goes out on its own when the relay answers.".into(), false))
                    }
                    Err(e) => Some((e, true)),
                };
                v.posting(Posting::Writing, said, cx);
                v.look(cx);
            })
            .ok();
        })
        .detach();
    }

    fn compose_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Enter on a focused button presses it.
        if self.draft.marked.is_some() || !self.focus.is_focused(window) {
            return;
        }
        match e.keystroke.key.as_str() {
            "enter" if !e.keystroke.modifiers.modified() => {
                if !e.is_held {
                    self.prepare(cx);
                }
            }
            _ if self.editable() && self.draft.edit(e, cx) => self.edited(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// From the review back to the words.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus.clone(), cx);
        self.posting(Posting::Writing, None, cx);
    }

    /// Who can read it, by name: each account once, and two accounts that share a name both.
    pub(super) fn readers(&self, list: &[Recipient]) -> String {
        let mut seen = vec![&self.me.info.account];
        for r in list {
            if !seen.contains(&&r.account) {
                seen.push(&r.account);
            }
        }
        let names: Vec<_> = seen.into_iter().map(|id| self.names.who(id)).collect();
        match names.split_last() {
            Some((last, rest @ [_, ..])) => format!("{} and {last} can read it", rest.join(", ")),
            _ => "Only you can read it".into(),
        }
    }

    /// Why the devices are worth looking at again: a first post, or who came and went since the last one.
    pub(super) fn news(&self, since: Option<&Since>) -> Option<String> {
        let Some(since) = since else { return Some("Your first post here from this device.".into()) };
        let told = |list: &[Recipient], what: &str| {
            let mut of: Vec<(&str, usize)> = vec![];
            for r in list {
                match of.iter_mut().find(|(id, _)| *id == r.account) {
                    Some((_, n)) => *n += 1,
                    None => of.push((&r.account, 1)),
                }
            }
            of.into_iter()
                .map(|(id, n)| (self.names.who(id), n))
                .map(|(who, n)| if n == 1 { format!("a device of {who} was {what}") } else { format!("{n} devices of {who} were {what}") })
                .collect::<Vec<_>>()
        };
        let parts = [told(&since.added, "added"), told(&since.removed, "removed")].concat();
        (!parts.is_empty()).then(|| format!("Since your last post: {}.", parts.join(", ")))
    }

    fn devices(&self, list: &[Recipient], mono: &'static str, t: &Theme) -> Div {
        div().flex().flex_col().gap(px(6.)).children(list.iter().map(|r| {
            let who = if r.you { "This device".into() } else { self.names.who(&r.account) };
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .child(div().w(px(130.)).flex_none().truncate().child(who))
                .child(div().w(px(420.)).flex_none().child(hex(&r.fingerprint, mono, t)))
        }))
    }

    /// A draft that has not gone out, and who joined or left when that holds it.
    fn waiting_draft(&self, d: &HeldDraft, mono: &'static str, t: &Theme) -> Div {
        let id = d.id.clone();
        let words = match (&d.text, &d.problem) {
            (_, Some(p)) => format!("It cannot be opened: {p}"),
            (Some(text), None) => text.text.clone(),
            (None, None) => String::new(),
        };
        let state = if d.held { "Held. The devices in this thread changed after you wrote this." } else { "Not sent yet. It goes out when the relay answers." };
        let part = |words: &'static str, list: &[Recipient]| {
            (!list.is_empty()).then(|| div().flex().flex_col().gap(px(6.)).child(small(words, t)).child(self.devices(list, mono, t)))
        };
        div()
            .debug_selector(move || format!("draft-{id}"))
            .flex()
            .flex_col()
            .gap(px(8.))
            .pb(px(16.))
            .child(small(state, t).when(d.held, |d| d.text_color(t.wait)))
            .child(div().text_size(px(15.)).line_height(px(23.)).text_color(t.t2).child(words))
            .children(d.text.as_ref().filter(|text| text.omitted > 0).map(|text| {
                small(format!("{} more characters are not shown.", text.omitted), t).debug_selector(|| "draft-omitted".into())
            }))
            .children(part("It would now also reach:", &d.added))
            .children(part("It would no longer reach:", &d.removed))
            .when(!d.added.is_empty() || !d.removed.is_empty(), |d| d.child(small(UNSIGNED, t)))
    }

    pub(super) fn end(&self, empty: bool, mono: &'static str, t: &Theme, cx: &Context<Self>) -> Div {
        let quiet = empty && self.link == Link::Live;
        let waiting = self.drafts.as_ref().map_or(&[][..], |d| &d.drafts);
        let held = waiting.iter().filter(|d| d.held).count();
        let reviewing = match &self.posting {
            Posting::Review(review, text) => Some(self.review(review, text, mono, t, cx)),
            _ => None,
        };
        let writes = self.can_post() || !self.draft.buf.text.is_empty();
        div()
            .pb(px(32.))
            .when(quiet, |d| d.child(small("No posts yet.", t).pb(px(16.))))
            .children(waiting.iter().map(|d| self.waiting_draft(d, mono, t)))
            .when(held > 0 && self.can_post(), |d| {
                d.child(div().flex().pb(px(16.)).child(
                    button("drafts-confirm", "Send to everyone in it now…", Look::Plain, true, t).on_click(cx.listener(|v, _, _, cx| v.confirm(cx))),
                ))
            })
            .map(|d| match reviewing {
                Some(review) => d.child(review),
                None => d.when(writes, |d| d.child(self.writer(t, cx))),
            })
            .when_some(self.said.clone(), |d, (words, bad)| {
                d.child(small(words, t).debug_selector(|| "post-note".into()).pt(px(8.)).when(bad, |d| d.text_color(t.delt)))
            })
    }

    /// The held drafts, sent to whoever is in the thread now.
    fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(drafts) = &self.drafts else { return };
        let held = drafts.drafts.iter().filter(|d| d.held).count();
        let offer = Offer {
            step: Step::Thread(self.log.clone(), ThreadStep::Confirm(drafts.epoch, drafts.head.clone())),
            ask: if held == 1 { "Send the held post?".into() } else { format!("Send the {held} held posts?").into() },
            about: format!("All {} devices now in {} will be able to read what you wrote before.", drafts.recipients.len(), self.title()).into(),
            fingerprint: None,
            yes: "Send",
            danger: false,
        };
        self.steps.update(cx, |s, cx| s.offer(offer, cx));
    }

    fn writer(&self, t: &Theme, cx: &Context<Self>) -> Stateful<Div> {
        let busy = match self.posting {
            Posting::Sending => Some("Sending…"),
            Posting::Preparing => Some("Reading who can read it…"),
            _ => None,
        };
        let title = self.title();
        let can = self.can_post() && busy.is_none() && !self.draft.buf.text.trim().is_empty();
        let field = self
            .bind_field(self.field(" Write to the thread…".into(), 23., t, cx), cx)
            .id("team-draft")
            .debug_selector(|| "team-draft".into())
            .role(Role::MultilineTextInput)
            .aria_label(format!("Post to {title}"))
            .aria_value(self.draft.buf.text.clone())
            .relative()
            .text_size(px(15.))
            .line_height(px(23.))
            .on_key_down(cx.listener(Self::compose_key));
        #[cfg(all(debug_assertions, feature = "proof"))]
        let field = field.child(super::proof::spot("team-draft"));
        div()
            .id("team-writer")
            .relative()
            .border_t_1()
            .border_color(t.line)
            .pt(px(14.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(small(format!("Team draft · private until you post to {title}"), t))
            .child(div().relative().child(div().absolute().left(px(-40.)).child(initial(&self.me.info.name, 22.))).child(field))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(button("post-review", "Review…", Look::Main, can, t).on_click(cx.listener(|v, _, window, cx| {
                        // The button goes, and Escape has to reach the review.
                        window.focus(&v.focus.clone(), cx);
                        v.prepare(cx);
                    })))
                    .children(busy.map(|words| small(words, t))),
            )
    }

    fn review(&self, review: &Review, text: &str, mono: &'static str, t: &Theme, cx: &Context<Self>) -> Div {
        let news = self.news(review.since.as_ref());
        let show = if self.showing_devices { "Hide devices" } else { "Show devices" };
        div()
            .debug_selector(|| "post-reviewed".into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    v.back(window, cx);
                    cx.stop_propagation();
                }
            }))
            .p(px(14.))
            .rounded(px(8.))
            .bg(t.pop)
            .border_1()
            .border_color(t.line2)
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(div().font_weight(FontWeight::MEDIUM).child(format!("Post this to {}?", self.title())))
            .child(div().p(px(11.)).rounded(px(7.)).bg(t.code).text_size(px(15.)).line_height(px(23.)).child(text.to_owned()))
            .children(news.map(|words| small(words, t).text_color(t.wait)))
            .child(
                div().flex().items_center().gap(px(10.)).child(self.readers(&review.recipients)).child(
                    button("post-show-devices", show, Look::Link, true, t).on_click(cx.listener(|v, _, _, cx| {
                        v.showing_devices = !v.showing_devices;
                        v.tail();
                        cx.notify();
                    })),
                ),
            )
            .when(self.showing_devices, |d| {
                d.child(self.devices(&review.recipients, mono, t).debug_selector(|| "post-devices".into())).child(small(UNSIGNED, t))
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(button("post-publish", "Post", Look::Main, true, t).on_click(cx.listener(|v, _, _, cx| v.publish(cx))))
                    .child(button("post-back", "Keep writing", Look::Plain, true, t).on_click(cx.listener(|v, _, window, cx| v.back(window, cx)))),
            )
    }
}

impl Field for Team {
    fn input(&self) -> &Input {
        &self.draft
    }
    fn input_mut(&mut self) -> &mut Input {
        &mut self.draft
    }
    fn field_focus(&self) -> &FocusHandle {
        &self.focus
    }
    /// What is reviewed or on its way stays as it is.
    fn editable(&self) -> bool {
        self.posting == Posting::Writing
    }
    fn scroller(&self) -> Option<ListState> {
        Some(self.list.clone())
    }
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        self.said = None;
        let (log, words) = (self.log.clone(), self.draft.buf.text.clone());
        self.relay.update(cx, |r, _| r.unsent.insert(log, words));
        self.tail();
        cx.notify();
    }
}
