//! Start a team thread from the title bar's Share. Nothing of the thread beside it goes anywhere: it only suggests a name.
use super::{
    Me, Relay, blank,
    api::Step,
    form::{Entered, Line, Look, button, labelled, small},
    steps::{Done, Steps},
};
use crate::Theme;
use gpui::{Context, Entity, EventEmitter, FontWeight, Window, div, prelude::*, px};
use mallee::relay::ui::valid_name;

pub(crate) struct Share {
    steps: Entity<Steps>,
    orgs: Vec<String>,
    org: usize,
    name: Entity<Line>,
    focus_on_open: bool,
}

/// The thread now exists.
pub(crate) struct Started(pub String);
impl EventEmitter<Started> for Share {}

/// A relay thread name out of a title: `Make saving atomic` is `make-saving-atomic`.
pub(crate) fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() && !out.is_empty() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() == 32 {
            break;
        }
    }
    out.trim_end_matches('-').to_owned()
}

impl Share {
    pub fn new(relay: &Entity<Relay>, me: Me, title: &str, cx: &mut Context<Self>) -> Self {
        let orgs = relay.read(cx).orgs().iter().filter(|o| o.approved).map(|o| o.org.to_string()).collect();
        let steps = cx.new(|cx| Steps::new(me, cx));
        let relay = relay.clone();
        cx.subscribe(&steps, move |_, _, Done(step): &Done, cx| {
            if let Step::Start(log) = step {
                relay.update(cx, |r, cx| r.refresh(cx));
                cx.emit(Started(log.clone()));
            }
        })
        .detach();
        let name = Line::new("Name", "lowercase name", "", cx);
        name.update(cx, |l, cx| l.set(&slug(title), cx));
        cx.subscribe(&name, |v, _, _: &Entered, cx| v.start(cx)).detach();
        Self { steps, orgs, org: 0, name, focus_on_open: true }
    }

    #[cfg(any(test, all(debug_assertions, feature = "proof")))]
    pub fn settled(&self, cx: &gpui::App) -> bool {
        self.steps.read(cx).busy.is_none()
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let (name, org) = (self.name.read(cx).text().to_owned(), self.orgs.get(self.org).cloned());
        self.steps.update(cx, |s, cx| match org {
            Some(org) if valid_name(&name) => s.run(Step::Start(format!("{org}/{name}")), "Started.", cx),
            Some(_) => {
                s.note = Some(("Thread names use lowercase letters, digits, - or _, and start with a letter.".into(), true));
                cx.notify();
            }
            None => {}
        });
    }
}

impl Render for Share {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.focus_on_open) {
            window.focus(&self.name.read(cx).focus.clone(), cx);
        }
        let t = cx.global::<Theme>();
        blank("share-page").child(
            div()
                .w(px(420.))
                .pt(px(96.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(div().text_size(px(19.)).line_height(px(26.)).font_weight(FontWeight::SEMIBOLD).child("Start a team thread"))
                .child(small("It starts with you alone, and people join when you let them in. Your own thread stays private: only what you post there leaves this machine.", t))
                .when(self.orgs.len() > 1, |d| {
                    d.child(labelled("Organization", "", t)).child(div().flex().flex_wrap().gap(px(6.)).children(
                        self.orgs.iter().enumerate().map(|(i, org)| {
                            let look = if i == self.org { Look::Main } else { Look::Plain };
                            button(format!("share-in-{org}"), org.clone(), look, true, t).on_click(cx.listener(move |v, _, _, cx| {
                                v.org = i;
                                cx.notify();
                            }))
                        }),
                    ))
                })
                .child(self.name.clone())
                .child(div().flex().child(button("share-start", "Start", Look::Main, true, t).on_click(cx.listener(|v, _, _, cx| v.start(cx)))))
                .child(self.steps.clone()),
        )
    }
}

#[cfg(test)]
#[test]
fn a_title_suggests_a_name_the_relay_takes() {
    for (title, name) in [
        ("Make saving atomic", "make-saving-atomic"),
        ("  3 Ünïque   things! ", "n-que-things"),
        ("Match comments to plans before they go out", "match-comments-to-plans-before-t"),
        ("日本", ""),
    ] {
        assert_eq!(slug(title), name);
        assert!(name.is_empty() || valid_name(name));
    }
}
