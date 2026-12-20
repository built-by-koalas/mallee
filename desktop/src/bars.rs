use crate::{Shell, Theme};
use gpui::{Context, Div, Hsla, Role, div, prelude::*, px};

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
            .child(tool().child(icon!("search", t.t2)))
            .child(div().flex_1())
            .child(tool().child(icon!("clock", t.t2)))
    }

    pub fn title_bar(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let thread = self.thread();
        let title = thread.map_or("New Thread", |thread| thread.title());
        top_strip(t.line)
            .pl(px(if self.hidden { 82. } else { 20. }))
            .pr(px(14.))
            .gap(px(4.))
            .when(self.hidden, |bar| bar.child(self.toggle(cx)))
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

    pub fn status_bar(&self, t: &Theme) -> Div {
        let thread = self.thread();
        let name = self.status_project().map_or("", |p| p.name());
        let remote = thread.and_then(|s| s.remote.as_ref());
        let tree = self
            .trees
            .iter()
            .find(|w| remote.is_none() && thread.map_or(w.main, |s| w.path == s.head.cwd));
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
            .pr(px(17.))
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
                let agent = if s.head.model.is_empty() {
                    s.head.agent.clone()
                } else {
                    format!("{} · {}", s.head.agent, s.head.model)
                };
                bar.child(div().ml(px(13.)).min_w_0().truncate().child(agent))
            })
    }
}
