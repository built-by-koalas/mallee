use crate::{
    Shell, Theme,
    catalog::{Day, Project, State, Thread},
};
use gpui::{Context, Div, FontWeight, RenderImage, Role, Stateful, div, img, prelude::*, px, rgb};
use std::sync::{Arc, OnceLock};

static MARK: OnceLock<Arc<RenderImage>> = OnceLock::new();

fn row() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(28.))
        .px(px(12.))
        .gap(px(8.))
}

fn label(text: &str) -> Div {
    div().min_w_0().flex_1().truncate().child(text.to_owned())
}

fn heading(text: &'static str, t: &Theme) -> Div {
    div()
        .pt(px(16.))
        .pb(px(7.))
        .pl(px(11.))
        .text_color(t.t3)
        .child(text)
}

fn button(row: Div, id: String, name: &str, selected: bool, t: &Theme) -> Stateful<Div> {
    let hover = t.hov;
    let focus = t.tint_s;
    row.id(id)
        .role(Role::Button)
        .aria_label(name.to_owned())
        .aria_selected(selected)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .focus_visible(move |r| r.bg(focus))
        .when(selected, |r| r.bg(t.sel))
        .when(!selected, |r| r.hover(move |s| s.bg(hover)))
}

fn glyph(state: State, t: &Theme) -> Option<Stateful<Div>> {
    let (sign, color, name) = match state {
        State::Working => ("●", t.tint, "Working"),
        State::Waiting => ("◆", t.wait, "Waiting"),
        State::Done => ("✓", t.t3, "Done"),
        State::Failed => ("✕", t.fail, "Failed"),
        State::Idle => return None,
    };
    Some(
        div()
            .flex_none()
            .w(px(12.))
            .text_center()
            .text_size(px(10.))
            .line_height(px(12.))
            .text_color(color)
            .id("status")
            .role(Role::Label)
            .aria_label(name)
            .child(sign),
    )
}

impl Shell {
    fn project_row(&self, i: usize, project: &Project, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let selected = i == self.project;
        let activity = project
            .threads
            .iter()
            .map(Thread::activity)
            .max()
            .unwrap_or(State::Idle);
        button(row(), format!("project-{i}"), project.name(), selected, t)
            .child(icon!("folder", t.t2))
            .child(div().min_w_0().truncate().child(project.name().to_owned()))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(t.t3)
                    .child(project.threads.len().to_string()),
            )
            .child(div().flex_1())
            .when(selected, |r| {
                r.child(div().text_color(t.t2).child("···"))
                    .child(icon!("plus", t.t2).size(px(13.)))
            })
            .when(activity >= State::Working, |r| {
                r.children(glyph(activity, t))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.project != i {
                    this.project = i;
                    this.earlier = false;
                    this.select_first();
                    this.read_trees(cx);
                    cx.notify();
                }
            }))
    }

    fn thread_row(&self, thread: &Thread, depth: usize, koala: bool, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let key = thread.key().to_owned();
        let selected = self.selected.as_deref() == Some(key.as_str());
        let folded = !thread.subs.is_empty() && self.folded.contains(&key);
        let root = koala && depth == 0;
        let title = if root { "koala" } else { thread.title() };
        let left = if root {
            12.
        } else {
            (if koala { 30. } else { 32. }) + 14. * depth as f32
        };
        let state = if folded {
            thread.activity()
        } else {
            thread.state
        };
        let mut line = button(
            row().relative().pl(px(left)),
            format!("thread-{key}"),
            title,
            selected,
            t,
        )
        .children((0..depth).map(|n| {
            let x = if koala { 20. } else { 24. };
            div()
                .absolute()
                .left(px(x + n as f32 * 14.))
                .top_0()
                .bottom_0()
                .w(px(1.))
                .bg(t.line2)
        }))
        .when(root, |r| {
            let mark = MARK.get_or_init(|| {
                cx.svg_renderer()
                    .render_single_frame(include_bytes!("../../design/mallee-mark.svg"), 1.)
                    .expect("embedded mallee mark")
            });
            r.child(img(mark.clone()).size(px(16.)).flex_none())
        })
        .child(label(title).when(!root && state <= State::Done, |l| l.text_color(t.t2)))
        .when(folded, |r| {
            r.child(
                div()
                    .text_size(px(12.))
                    .text_color(t.t3)
                    .child(thread.subs.len().to_string()),
            )
        })
        .when(!root || folded || state >= State::Working, |r| {
            r.children(glyph(state, t))
        });
        if !thread.subs.is_empty() {
            let id = key.clone();
            let contains_selection = self
                .selected
                .as_deref()
                .is_some_and(|s| !selected && thread.find(s).is_some());
            let focus = t.tint_s;
            let chevron = if folded {
                icon!("chev", t.t3)
            } else {
                icon!("down", t.t3)
            };
            line = line.child(
                div()
                    .id("disclosure")
                    .role(Role::Button)
                    .aria_label(format!("Toggle subs of {title}"))
                    .aria_expanded(!folded)
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |r| r.bg(focus))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(if root { 12. } else { 18. }))
                    .h(px(28.))
                    .when(!root, |d| d.absolute().left(px(left - 19.)))
                    .child(chevron.size(px(12.)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if !this.folded.remove(&id) {
                            this.folded.insert(id.clone());
                            if contains_selection {
                                this.select(id.clone(), cx);
                            }
                        }
                        cx.notify();
                    })),
            );
        }
        line = line.on_click(cx.listener(move |this, _, _, cx| {
            this.select(key.clone(), cx);
        }));
        div().flex_none().child(line).when(!folded, |rows| {
            rows.children(
                thread
                    .subs
                    .iter()
                    .map(|sub| self.thread_row(sub, depth + 1, koala, cx)),
            )
        })
    }

    fn threads(&self, project: &Project, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let mut list = div().flex_none().child(heading("Threads", t));
        for group in project.threads.chunk_by(|a, b| a.day == b.day) {
            let name = match group[0].day {
                Day::Pinned => "Pinned",
                Day::Today => "Today",
                Day::Yesterday => "Yesterday",
                Day::Earlier => {
                    let (visible, quiet): (Vec<_>, Vec<_>) = group.iter().partition(|thread| {
                        thread.activity() >= State::Working
                            || self
                                .selected
                                .as_deref()
                                .is_some_and(|key| thread.find(key).is_some())
                    });
                    let row_for = |thread| self.thread_row(thread, 0, false, cx);
                    list = list.children(visible.into_iter().map(row_for));
                    if quiet.is_empty() {
                        continue;
                    }
                    let arrow = if self.earlier {
                        icon!("down", t.t2)
                    } else {
                        icon!("chev", t.t2)
                    };
                    list = list.child(
                        button(row().pl(px(32.)), "earlier".into(), "Earlier", false, t)
                            .text_color(t.t2)
                            .aria_expanded(self.earlier)
                            .child(label("Earlier"))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(12.))
                                    .child(arrow.size(px(13.))),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.earlier = !this.earlier;
                                cx.notify();
                            })),
                    );
                    if self.earlier {
                        list = list.children(quiet.into_iter().map(row_for));
                    }
                    continue;
                }
            };
            list = list
                .child(
                    div()
                        .pt(px(8.))
                        .pb(px(3.))
                        .pl(px(32.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(t.t3)
                        .child(name),
                )
                .children(
                    group
                        .iter()
                        .map(|thread| self.thread_row(thread, 0, false, cx)),
                );
        }
        list.child(row().pl(px(32.)).text_color(t.t2).child("New Thread"))
    }

    pub fn sidebar(&self, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let user = std::env::var("USER").unwrap_or_else(|_| "Mallee account".into());
        let initial = user
            .chars()
            .next()
            .unwrap_or('M')
            .to_uppercase()
            .to_string();
        div()
            .w(px(240.))
            .flex_none()
            .flex()
            .flex_col()
            .bg(t.side)
            .border_r_1()
            .border_color(t.line)
            .child(self.sidebar_top(cx))
            .child(
                row()
                    .h(px(36.))
                    .text_color(t.t2)
                    .child(label("koalas"))
                    .child(icon!("updown", t.t2)),
            )
            .child(
                row()
                    .mt(px(4.))
                    .child(icon!("inbox", t.t2))
                    .child(label("Inbox"))
                    .when(self.data.as_ref().is_some_and(|d| d.waiting), |r| {
                        r.children(glyph(State::Waiting, t))
                    }),
            )
            .child(
                div()
                    .id("sidebar")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when_some(self.data.as_ref(), |list, data| {
                        list.child(
                            div()
                                .pb(px(6.))
                                .border_b_1()
                                .border_color(t.line)
                                .child(self.thread_row(&data.koala, 0, true, cx)),
                        )
                        .child(heading("Projects", t))
                        .children(
                            data.projects
                                .iter()
                                .enumerate()
                                .map(|(i, p)| self.project_row(i, p, cx)),
                        )
                        .when_some(self.project(), |list, project| {
                            list.child(self.threads(project, cx))
                        })
                    })
                    .when(self.data.is_none(), |list| {
                        list.child(row().text_color(t.t3).child("Reading conversations…"))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(t.line)
                    .py(px(4.))
                    .child(row().child(icon!("note", t.t2)).child("Notes"))
                    .child(row().child(icon!("design", t.t2)).child("Designs"))
                    .child(row().child(icon!("server", t.t2)).child("Machines")),
            )
            .child(
                row()
                    .h(px(36.))
                    .border_t_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .size(px(18.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(0x5e6ad2))
                            .text_color(rgb(0xffffff))
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(10.))
                            .child(initial),
                    )
                    .child(label(&user)),
            )
    }
}
