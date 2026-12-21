use crate::{
    Shell, Theme,
    catalog::{Day, Project, State, Thread, ThreadKey},
    icons::{agent_icon, state_glyph},
};
use gpui::{
    Bounds, Context, Div, FontWeight, Role, ScrollHandle, Stateful, canvas, div, fill,
    linear_color_stop, linear_gradient, point, prelude::*, px, rgb, size,
};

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
        .debug_selector(|| name.to_owned())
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

fn disclosure(name: &str, expanded: bool, t: &Theme) -> Stateful<Div> {
    let arrow = if expanded {
        icon!("down", t.t2)
    } else {
        icon!("chev", t.t2)
    };
    button(row().pl(px(32.)), name.into(), name, false, t)
        .text_color(t.t2)
        .aria_expanded(expanded)
        .child(label(name))
        .child(
            div()
                .flex()
                .flex_none()
                .justify_center()
                .w(px(12.))
                .child(arrow.size(px(13.))),
        )
}

fn guide(x: f32, t: &Theme) -> Div {
    div()
        .absolute()
        .left(px(x))
        .top_0()
        .bottom_0()
        .w(px(1.))
        .bg(t.line2)
}

fn scroll_hint(scroll: ScrollHandle) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            let max = scroll.max_offset().y;
            if max <= px(0.) {
                return;
            }
            let t = cx.global::<Theme>();
            let bounds = scroll.bounds();
            let top = -scroll.offset().y;
            if top < max {
                let fade = linear_gradient(
                    180.,
                    linear_color_stop(t.side.opacity(0.), 0.),
                    linear_color_stop(t.side, 0.7),
                );
                let origin = point(bounds.left(), bounds.bottom() - px(28.));
                window.paint_quad(fill(
                    Bounds::new(origin, size(bounds.size.width, px(28.))),
                    fade,
                ));
            }
            let height = px(64.).min(bounds.size.height);
            let y = bounds.top() + (bounds.size.height - height) * (top / max);
            let thumb = Bounds::new(point(bounds.right() - px(3.), y), size(px(2.), height));
            window.paint_quad(fill(thumb, t.line2));
        },
    )
    .absolute()
    .size_full()
}

fn meta(text: String, t: &Theme) -> Div {
    div()
        .flex_none()
        .text_size(px(12.))
        .text_color(t.t3)
        .child(text)
}

impl Shell {
    fn project_row(&self, i: usize, project: &Project, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let expanded = i == self.project && !self.project_folded;
        let folder = button(row(), format!("project-{i}"), project.name(), false, t)
            .aria_expanded(expanded)
            .child(icon!("folder", t.t2))
            .child(label(project.name()))
            .when(!expanded, |r| {
                let state = project.activity();
                r.child(meta(project.threads.len().to_string(), t))
                    .when(state >= State::Working, |r| {
                        r.children(state_glyph(state, t))
                    })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.project_folded = expanded;
                if this.project == i {
                    cx.notify();
                } else {
                    this.project = i;
                    this.earlier = false;
                    this.other_checkouts = false;
                    this.selected = None;
                    this.open_selected(cx);
                }
            }));
        div()
            .child(folder)
            .when(expanded, |d| d.child(self.threads(project, cx)))
    }

    pub(crate) fn unread(&self, thread: &Thread, key: &ThreadKey) -> bool {
        if thread.state != State::Done || self.selected.as_ref() == Some(key) {
            return false;
        }
        if self.finished.contains(key) {
            return true;
        }
        let active = thread.head.conv.active;
        match self.read.get(key) {
            Some(&seen) => active > seen,
            None => {
                active > self.opened_at
                    || self.data.as_ref().is_some_and(|d| d.unread.contains_key(key))
            }
        }
    }

    fn thread_row(&self, thread: &Thread, depth: usize, koala: bool, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let key = thread.key();
        let selected = self.selected.as_ref() == Some(&key);
        let folded = !thread.subs.is_empty() && self.folded.contains(&key);
        let root = koala && depth == 0;
        let title = if root { "koala" } else { thread.title() };
        let unread = self.unread(thread, &key);
        let gutter = if koala { 20. } else { 24. };
        let left = if root {
            12.
        } else {
            gutter + 8. + 16. * depth as f32
        };
        let state = if folded {
            thread.activity()
        } else {
            thread.state
        };
        let quiet = state == State::Done || state == State::Idle && thread.day >= Day::Yesterday;
        let mut name = label(title)
            .when(unread, |l| {
                l.font_weight(FontWeight::SEMIBOLD)
                    .debug_selector(|| format!("unread-{title}"))
            })
            .when(!selected && !unread && !root && quiet, |l| {
                l.text_color(t.t2)
            });
        if selected && !root {
            name = div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(name.flex_none())
                .child(meta(thread.place(), t).line_height(px(14.)).truncate());
        }
        let icon = if root {
            agent_icon("koala", 16., t)
        } else {
            agent_icon(&thread.head.agent, 14., t)
        };
        let badge = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .child(icon)
            .when(!root, |badge| {
                // Logo, gap and state slot, so idle titles line up with their siblings.
                badge.w(px(25.)).debug_selector(|| format!("badge-{title}")).children(
                    state_glyph(state, t)
                        .map(|g| g.w(px(9.)).debug_selector(|| format!("state-{title}"))),
                )
            });
        let mut line = button(
            row()
                .relative()
                .pl(px(left))
                .when(!root, |r| r.gap(px(4.)))
                .when(selected && !root, |r| r.h(px(44.))),
            format!("thread-{key:?}"),
            title,
            selected,
            t,
        )
        .children((0..depth).map(|n| guide(gutter + n as f32 * 16., t)))
        .when(!root, |r| {
            let suffix = if unread { ", unread" } else { "" };
            r.aria_label(format!("{title}, {}{suffix}", thread.head.agent))
        })
        .child(badge)
        .child(name)
        // Koala's rollup sits at the right edge, under Inbox's.
        .when(root && state >= State::Working, |r| {
            r.children(
                state_glyph(state, t).map(|g| g.debug_selector(|| format!("state-{title}"))),
            )
        });
        if !thread.subs.is_empty() {
            let id = key.clone();
            let contains_selection = self
                .selected
                .as_ref()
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
                    .debug_selector(|| format!("toggle-{title}"))
                    .role(Role::Button)
                    .aria_label(format!("Toggle subs of {title}"))
                    .aria_expanded(!folded)
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |r| r.bg(focus))
                    .flex()
                    .items_center()
                    .justify_center()
                    .absolute()
                    .left(px(if root { 8. } else { left - 19. }))
                    .w(px(if root { 24. } else { 18. }))
                    .top_0()
                    .bottom_0()
                    .when(!root, |d| d.child(chevron.size(px(12.))))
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
        let (inline, earlier) = project.groups(if self.earlier {
            None
        } else {
            self.selected.as_ref()
        });
        let thread = |item| self.thread_row(item, 0, false, cx);
        let mut list = div().children(inline.into_iter().map(thread));
        if !earlier.is_empty() {
            list = list.child(disclosure("Earlier", self.earlier, t).on_click(cx.listener(
                |this, _, _, cx| {
                    this.earlier = !this.earlier;
                    cx.notify();
                },
            )));
            if self.earlier {
                list = list.children(earlier.into_iter().map(thread));
            }
        }
        list = list.child(row().pl(px(32.)).text_color(t.t2).child("New thread"));
        let count = project.other_checkouts.len();
        if count > 0 {
            let title = if count == 1 {
                "1 other checkout".into()
            } else {
                format!("{count} other checkouts")
            };
            list = list.child(
                disclosure(&title, self.other_checkouts, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.other_checkouts = !this.other_checkouts;
                        cx.notify();
                    },
                )),
            );
            if self.other_checkouts {
                list = list.children(project.other_checkouts.iter().map(|c| {
                    row()
                        .relative()
                        .debug_selector(|| format!("checkout-{}", c.branch))
                        .pl(px(44.))
                        .text_color(t.t2)
                        .child(guide(24., t))
                        .child(icon!("branch", t.t3).size(px(13.)))
                        .child(label(&c.branch))
                        .child(meta(c.host().into(), t))
                }));
            }
        }
        list
    }

    pub fn sidebar(&self, palette_key: String, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let initial = std::env::var("USER")
            .ok()
            .and_then(|name| name.chars().next())
            .unwrap_or('M')
            .to_uppercase()
            .to_string();
        div()
            .w(px(240.))
            .when(cfg!(target_os = "macos"), |bar| {
                bar.font_weight(FontWeight::LIGHT)
            })
            .flex_none()
            .flex()
            .flex_col()
            .bg(t.side)
            .border_r_1()
            .border_color(t.line)
            .child(self.sidebar_top(cx))
            .child(
                row()
                    .h(px(37.))
                    .text_color(t.t2)
                    .child(label("koalas"))
                    .child(icon!("updown", t.t2)),
            )
            .child(
                button(row().mt(px(4.)), "sidebar-search".into(), "Search", false, t)
                    .child(icon!("search", t.t2))
                    .child(label("Search"))
                    .child(meta(palette_key, t))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_palette(window, cx))),
            )
            .child(
                button(row(), "sidebar-inbox".into(), "Inbox", self.inbox.is_some(), t)
                    .debug_selector(|| "sidebar-inbox".into())
                    .child(icon!("inbox", t.t2))
                    .child(label("Inbox"))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_inbox(window, cx)))
                    .when(self.data.as_ref().is_some_and(|d| d.waiting), |r| {
                        r.children(
                            state_glyph(State::Waiting, t)
                                .map(|g| g.debug_selector(|| "state-inbox".into())),
                        )
                    }),
            )
            .child(
                div()
                    .id("sidebar")
                    .track_scroll(&self.sidebar_scroll)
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
                    .child(
                        row()
                            .debug_selector(|| "sidebar-notes".into())
                            .child(icon!("note", t.t2))
                            .child("Notes"),
                    )
                    .child(row().child(icon!("design", t.t2)).child("Designs"))
                    .child(row().child(icon!("server", t.t2)).child("Machines")),
            )
            .child(
                row()
                    .h(px(37.))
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
                    .child(label("Mallee account")),
            )
            .child(scroll_hint(self.sidebar_scroll.clone()))
    }
}
