use super::{JobInfo, Jobs};
use crate::{Theme, theme::mono};
use gpui::{
    Anchor, ClipboardItem, Context, Div, MouseButton, Role, Stateful, Window, anchored, deferred, div, prelude::*, px,
};

impl JobInfo {
    pub fn mark(&self, t: &Theme) -> Div {
        let color = self.color(t);
        if self.job.status.live() {
            div().flex_none().size(px(6.)).rounded_full().bg(color)
        } else {
            div().flex_none().text_size(px(13.)).text_color(color).child(self.symbol())
        }
    }
}

pub(crate) fn button(label: &'static str, t: &Theme) -> Stateful<Div> {
    let hover = t.sel;
    div()
        .id(label)
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .flex_none()
        .px(px(9.))
        .py(px(3.))
        .rounded(px(6.))
        .text_size(px(12.5))
        .text_color(t.t2)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .focus_visible(move |s| s.bg(hover))
        .child(label)
}

impl Jobs {
    fn row(&self, row: &JobInfo, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let hover = t.hov;
        let info = row.clone();
        let job = &row.job;
        let id = job.run.id.clone();
        let label = job.run.name.clone();
        let program = job.run.program.clone();
        div()
            .id(id)
            .flex()
            .items_center()
            .p(px(10.))
            .gap(px(4.))
            .rounded(px(8.))
            .hover(move |s| s.bg(hover))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(row.mark(t))
                            .child(div().text_color(t.t1).truncate().child(label.clone()))
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(if row.failed() { t.delt } else { t.t3 })
                                    .child(job.status.label()),
                            )
                            .child(div().truncate().child(format!("· {}", self.checkout.host())))
                            .when_some(row.port, |d, port| {
                                d.child(div().font_family(mono(cx)).child(format!(":{port}")))
                            }),
                    )
                    .child(div().ml(px(15.)).truncate().text_size(px(12.)).font_family(mono(cx)).child(program)),
            )
            .child(
                button("Open", t)
                    .debug_selector(move || format!("job-open-{label}"))
                    .bg(t.hov)
                    .text_color(t.t1)
                    .on_click(cx.listener(move |jobs, _, _, cx| {
                        jobs.open = false;
                        if jobs.rows.iter().any(|j| j.job.run == info.job.run) {
                            cx.emit(info.clone());
                        }
                        cx.notify();
                    })),
            )
            .when(job.status.live(), |d| {
                let job = job.clone();
                d.child(button("Stop", t).on_click(cx.listener(move |jobs, _, _, cx| jobs.stop(job.clone(), cx))))
            })
    }

    fn port_row(&self, row: &JobInfo, port: u16, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let forward = self.forwards.get(&port);
        let accessible = self.checkout.machine.is_none() || forward.is_some_and(|f| f.ready);
        let label = if self.checkout.machine.is_none() {
            format!("Local listener for {}", row.job.run.name)
        } else if accessible {
            format!("Forwarded to {} for {}", mallee::places::this_host(), row.job.run.name)
        } else if forward.is_some() {
            "Connecting…".into()
        } else {
            format!("Remote listener for {}", row.job.run.name)
        };
        div()
            .id(("port", port as usize))
            .flex()
            .items_center()
            .gap(px(5.))
            .p(px(10.))
            .child(icon!("globe", t.t3).size(px(13.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.5))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(format!("{}  :{port}", self.checkout.host()))
                            .when(accessible, |d| {
                                d.child("→").child(
                                    div().font_family(mono(cx)).text_color(t.t1).child(format!("localhost:{port}")),
                                )
                            }),
                    )
                    .child(label),
            )
            .when(accessible, |d| {
                d.child(
                    button("Open", t)
                        .bg(t.hov)
                        .text_color(t.t1)
                        .debug_selector(move || format!("port-open-{port}"))
                        .on_click(cx.listener(move |jobs, _, _, cx| {
                            jobs.open = false;
                            cx.emit(super::OpenPreview(port));
                            cx.notify();
                        })),
                )
                .child(button("Copy", t).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(format!("http://localhost:{port}")))
                }))
            })
            .when(forward.is_some(), |d| {
                d.child(button("Stop forwarding", t).on_click(cx.listener(move |jobs, _, _, cx| {
                    jobs.forwards.remove(&port);
                    cx.notify();
                })))
            })
            .when(!accessible && forward.is_none(), |d| {
                let info = row.clone();
                d.child(button("Forward", t).on_click(cx.listener(move |jobs, _, _, cx| jobs.forward(&info, cx))))
            })
    }

    fn popover(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let t = cx.global::<Theme>();
        let host = self.checkout.host();
        let remote = self.checkout.machine.is_some();
        let mut ports = std::collections::BTreeSet::new();
        let listeners = self
            .rows
            .iter()
            .filter_map(|j| j.port.filter(|p| ports.insert(*p)).map(|p| self.port_row(j, p, cx)))
            .collect::<Vec<_>>();
        div()
            .id("jobs-menu")
            .role(Role::Menu)
            .debug_selector(|| "jobs-menu".into())
            .occlude()
            .w(px(478.))
            .max_h(window.viewport_size().height - px(58.))
            .overflow_y_scroll()
            .p(px(6.))
            .rounded(px(14.))
            .shadow_lg()
            .bg(t.pop)
            .border_1()
            .border_color(t.line)
            .text_size(px(13.5))
            .text_color(t.t3)
            .line_height(px(18.))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|jobs, _, _, cx| {
                    jobs.open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(10.))
                    .text_size(px(12.))
                    .child("Jobs · mallee run")
                    .child(div().max_w(px(275.)).truncate().child(self.title.clone())),
            )
            .when_some(self.error.as_ref().or(self.read_error.as_ref()), |d, e| {
                d.child(div().text_color(t.delt).p(px(8.)).child(e.clone()))
            })
            .children(self.rows.iter().map(|j| self.row(j, cx)))
            .child(
                div()
                    .px(px(10.))
                    .py(px(9.))
                    .text_size(px(11.5))
                    .child("Open reveals the job’s terminal tab. Closing a tab hides it. Stop sends Ctrl-C."),
            )
            .when(!listeners.is_empty(), |d| {
                d.child(
                    div()
                        .mx(px(5.))
                        .mt(px(4.))
                        .px(px(5.))
                        .pt(px(12.))
                        .pb(px(5.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.))
                        .border_t_1()
                        .border_color(t.line)
                        .child(if remote { "Forwarded ports" } else { "Local ports" })
                        .when(remote, |d| d.child(format!("SSH · {host} → {}", mallee::places::this_host()))),
                )
                .children(listeners)
            })
    }
}

impl Render for Jobs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        if self.rows.is_empty() && self.read_error.is_none() && self.error.is_none() {
            return div();
        }
        let open = self.open;
        let hover = t.hov;
        let port = self.rows.iter().find_map(|r| r.port);
        let first = self.rows.is_empty();
        let mut summary = div()
            .flex()
            .min_w_0()
            .overflow_hidden()
            .items_center()
            .gap(px(5.))
            .when(first, |d| d.child("Jobs unavailable"));
        for (i, row) in self.rows.iter().take(3).enumerate() {
            summary = summary
                .when(i != 0, |d| d.child("·"))
                .child(div().min_w_0().truncate().child(row.job.run.name.clone()))
                .child(
                    div()
                        .flex_none()
                        .text_color(if row.failed() { t.delt } else { t.t3 })
                        .child(row.job.status.label()),
                );
        }
        div()
            .relative()
            .min_w_0()
            .mr(px(8.))
            .when(open, |d| {
                d.capture_key_down(cx.listener(|jobs, e: &gpui::KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        jobs.open = false;
                        cx.emit(super::Closed);
                        cx.notify();
                    }
                }))
            })
            .child(
                div()
                    .id("jobs-summary")
                    .debug_selector(|| "jobs-summary".into())
                    .role(Role::Button)
                    .aria_label("Jobs and ports")
                    .aria_expanded(open)
                    .focusable()
                    .tab_stop(true)
                    .flex()
                    .items_center()
                    .min_w_0()
                    .overflow_hidden()
                    .gap(px(7.))
                    .cursor_pointer()
                    .rounded(px(6.))
                    .px(px(7.))
                    .py(px(3.))
                    .text_size(px(13.))
                    .text_color(t.t3)
                    .hover(move |s| s.bg(hover))
                    .when(open, |d| d.bg(t.sel))
                    .on_click(cx.listener(move |jobs, _, _, cx| {
                        jobs.open = !open;
                        cx.notify();
                    }))
                    .child(icon!("term", t.t3).size(px(13.)))
                    .child(summary)
                    .when(self.rows.len() > 3, |d| d.child(format!("+{}", self.rows.len() - 3)))
                    .when_some(port, |d, p| {
                        // One on this computer is already where the name beside it says.
                        let forwarded = self.forwards.get(&p).is_some_and(|f| f.ready);
                        d.child(icon!("globe", t.t3).ml(px(10.)).size(px(13.)))
                            .child(div().font_family(mono(cx)).text_size(px(12.)).child(format!(":{p}")))
                            .when(forwarded, |d| d.child(format!("→ {}", mallee::places::this_host())))
                    }),
            )
            .when(open, |d| {
                d.child(
                    div().absolute().bottom(px(32.)).right_0().child(deferred(
                        anchored()
                            .anchor(Anchor::BottomRight)
                            .snap_to_window_with_margin(px(8.))
                            .child(self.popover(window, cx)),
                    )),
                )
            })
    }
}
