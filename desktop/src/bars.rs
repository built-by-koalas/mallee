use crate::{
    Shell, Theme, Thread,
    icons::{agent_icon, state_glyph},
};
use gpui::{Context, Div, Hsla, Role, div, prelude::*, px, relative};

fn parent_path(parent: &Thread, selected: &Thread) -> Option<String> {
    parent.subs.iter().find_map(|sub| {
        if std::ptr::eq(sub, selected) {
            Some(parent.title().to_owned())
        } else {
            parent_path(sub, selected).map(|path| format!("{}  ›  {path}", parent.title()))
        }
    })
}

fn agent_label(agent: &str, model: &str) -> String {
    let model = mallee::session::model_name(model);
    [agent, &model]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn top_strip(line: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .flex_none()
        .h(px(38.))
        .border_b_1()
        .border_color(line)
}

fn tool() -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(26.))
        .h(px(24.))
        .rounded(px(6.))
}

impl Shell {
    fn toggle(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let hover = theme.hov;
        let focus = theme.tint_s;
        tool()
            .id("sidebar-toggle")
            .debug_selector(|| "sidebar-toggle".into())
            .focusable()
            .tab_stop(true)
            .focus_visible(move |r| r.bg(focus))
            .role(Role::Button)
            .aria_label(if self.hidden {
                "Show sidebar"
            } else {
                "Hide sidebar"
            })
            .aria_expanded(!self.hidden)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(icon!("sidebar", theme.t2))
            .on_click(cx.listener(|this, _, _, cx| {
                this.hidden = !this.hidden;
                cx.notify();
            }))
    }

    pub fn sidebar_top(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        top_strip(t.line)
            .pl(px(82.))
            .pr(px(10.))
            .gap(px(2.))
            .child(self.toggle(cx))
            .child(div().flex_1())
            .child(tool().child(icon!("clock", t.t2)))
    }

    pub fn title_bar(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let thread = self.thread();
        let title = thread.map_or("New Thread", |thread| thread.title());
        let parents = thread.and_then(|selected| {
            std::iter::once(&self.data.as_ref()?.koala)
                .chain(self.project().into_iter().flat_map(|p| &p.threads))
                .find_map(|root| parent_path(root, selected))
        });
        top_strip(t.line)
            .pl(px(if self.hidden { 82. } else { 20. }))
            .pr(px(14.))
            .gap(px(4.))
            .when(self.hidden, |bar| bar.child(self.toggle(cx)))
            .when_some(parents, |bar, parents| {
                bar.child(
                    div()
                        .min_w_0()
                        .max_w(relative(0.35))
                        .truncate()
                        .text_color(t.t3)
                        .child(parents),
                )
                .child(div().flex_none().text_color(t.t3).child(" › "))
            })
            .when_some(thread.filter(|s| !s.head.agent.is_empty()), |bar, s| {
                bar.child(div().mr(px(3.)).child(agent_icon(&s.head.agent, 14., t)))
            })
            .child(div().min_w_0().truncate().child(title.to_owned()))
            .when_some(thread.filter(|s| !s.head.agent.is_empty()), |bar, s| {
                bar.child(
                    div()
                        .text_color(t.t3)
                        .flex_none()
                        .child(format!("· {}", s.head.agent)),
                )
            })
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(8.))
                    .text_size(px(13.))
                    .text_color(t.t2)
                    .child(icon!("share", t.t2).size(px(14.)))
                    .child("Share"),
            )
            .child(tool().child(icon!("inspector", t.t2)))
    }

    pub fn status_bar(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let thread = self.thread();
        let name = self.status_project().map_or("", |p| p.name());
        let remote = thread.and_then(|s| s.remote.as_ref());
        let tree = self.tree.as_ref();
        let branch = remote
            .map(|s| s.branch.as_str())
            .or_else(|| tree.map(|w| w.branch.as_str()));
        let folder = match branch {
            Some(b) if !b.is_empty() => format!("{name} / {b}"),
            _ => name.into(),
        };
        div()
            .flex()
            .items_center()
            .flex_none()
            .h(px(36.))
            .border_t_1()
            .border_color(t.line)
            .pl(px(21.))
            .pr(px(10.))
            .gap(px(5.))
            .text_size(px(13.))
            .text_color(t.t2)
            .child(icon!("folder", t.t2).size(px(13.)))
            .child(div().min_w_0().truncate().child(folder))
            .when_some(tree.filter(|w| w.added + w.deleted > 0), |bar, w| {
                bar.child(
                    div()
                        .ml(px(6.))
                        .text_color(t.addt)
                        .child(format!("+{}", w.added)),
                )
                .child(div().text_color(t.delt).child(format!("−{}", w.deleted)))
            })
            .child(div().flex_1())
            .child(
                if remote.is_some() {
                    icon!("server", t.t2)
                } else {
                    icon!("laptop", t.t2)
                }
                .size(px(13.)),
            )
            .child(
                div()
                    .flex_none()
                    .child(remote.map_or_else(|| "this Mac".into(), |s| s.machine.clone())),
            )
            .when_some(thread, |bar, s| {
                let agent = agent_label(&s.head.agent, &s.head.model);
                // The catalog polls every few seconds; an open thread's composer watches its pane live.
                let compose = self.document.as_ref().map(|doc| &doc.read(cx).compose);
                let state = compose
                    .filter(|c| !c.replaced && c.pane.is_some())
                    .map_or(s.state, |c| c.state);
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .ml(px(13.))
                        .gap(px(5.))
                        .min_w_0()
                        .child(agent_icon(&s.head.agent, 14., t))
                        .children(state_glyph(state, t))
                        .child(div().min_w_0().truncate().child(agent)),
                )
            })
            .when_some(self.document.as_ref(), |bar, doc| {
                let compose = &doc.read(cx).compose;
                let stop = compose.working();
                if compose.replaced || (compose.asking() && !stop) {
                    return bar;
                }
                let target = doc.entity_id();
                let hover = t.line2;
                bar.child(
                    tool()
                        .id("send-or-stop")
                        .debug_selector(|| "send-or-stop".into())
                        .role(Role::Button)
                        .aria_label(if stop { "Stop agent" } else { "Send" })
                        .cursor_pointer()
                        .ml(px(9.))
                        .w(px(24.))
                        .bg(t.sel)
                        .hover(move |s| s.bg(hover))
                        .when(stop, |b| {
                            b.child(div().size(px(9.)).rounded(px(2.)).bg(t.t1))
                        })
                        .when(!stop, |b| b.child(icon!("send", t.t1)))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            if let Some(doc) = shell
                                .document
                                .as_ref()
                                .filter(|doc| doc.entity_id() == target)
                            {
                                doc.update(cx, |v, cx| {
                                    if stop && v.compose.working() {
                                        v.stop(cx);
                                    } else if !stop && !v.compose.working() && !v.compose.asking() {
                                        v.submit(cx);
                                    }
                                });
                            }
                        })),
                )
            })
    }
}

#[test]
fn status_uses_the_tui_model_name_and_skips_empty_parts() {
    assert_eq!(
        agent_label("claude", "anthropic/claude-haiku-5-5"),
        "claude · haiku 5.5"
    );
    assert_eq!(agent_label("", "openai/gpt-6.3"), "gpt-6.3");
    assert_eq!(agent_label("codex", ""), "codex");
    assert!(agent_label("", "").is_empty());
}
