//! An agent's plan for review beside the thread: live markdown, line comments, and Start.
use crate::{
    Theme, ThreadView,
    thread::{code, rich},
};
use gpui::{Context, Div, FontWeight, Role, ScrollHandle, div, prelude::*, px, relative};
use mallee::{
    plan::{self, Reply, Said},
    sub::State,
    transcript,
};
use std::path::PathBuf;

/// The plan waiting in this thread, and its text as last read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub of: plan::Plan,
    pub text: String,
}

impl Plan {
    pub fn key(&self) -> (u64, String) {
        self.of.key()
    }
}

#[derive(Default)]
pub(crate) struct PlanState {
    pub current: Option<Plan>,
    /// Closed by the user for this (version, file); a newer version reopens it automatically.
    pub closed: Option<(u64, String)>,
    /// Picked line to comment on: ((version, file), line_index, quoted_line).
    pub picked: Option<((u64, String), usize, String)>,
    pub scroll: ScrollHandle,
    /// The plan (version, file) whose Start is on its way, until the thread has it.
    pub starting: Option<(u64, String)>,
}

impl PlanState {
    pub fn has_plan(&self) -> bool {
        self.current.is_some()
    }

    /// The plan while it is waiting to start and has not been closed at this version.
    pub fn shown(&self) -> Option<&Plan> {
        let plan = self.current.as_ref()?;
        (self.closed != Some(plan.key())).then_some(plan)
    }

    pub fn is_starting(&self) -> bool {
        self.starting.is_some() && self.starting == self.current.as_ref().map(Plan::key)
    }

    /// The picked line index and quote, only while that exact plan version and file are shown.
    pub fn picked_entry(&self) -> Option<(usize, &str)> {
        let (key, idx, line) = self.picked.as_ref()?;
        (self.shown()?.key() == *key).then_some((*idx, line.as_str()))
    }

    pub fn picked_line(&self) -> Option<&str> {
        self.picked_entry().map(|(_, line)| line)
    }

    /// `words` as a comment on the picked line, with the plan it is on.
    pub fn comment(&self, words: &str) -> Option<(plan::Plan, Reply)> {
        let line = self.picked_line()?.to_owned();
        Some((self.shown()?.of.clone(), Reply::Comment { line, words: words.to_owned() }))
    }

    /// Updates the live plan from the background follower. Returns true when anything changed.
    pub fn set(&mut self, next: Option<Plan>) -> bool {
        if self.current == next {
            return false;
        }
        // A pick is of one version: kept, it is picked_entry's to drop, so a thread come back to still has it.
        if self.current.as_ref().map(|p| p.key().1) != next.as_ref().map(|p| p.key().1) {
            self.scroll = ScrollHandle::new();
        }
        self.current = next;
        true
    }

    pub fn close(&mut self) {
        self.closed = self.current.as_ref().map(Plan::key);
        self.picked = None;
    }

    pub fn reopen(&mut self) {
        self.closed = None;
        self.scroll = ScrollHandle::new();
    }

    /// Picks a line again by its quote, when a comment on it could not be delivered.
    pub fn repick(&mut self, line: &str) {
        if self.picked_entry().is_none()
            && let Some(plan) = self.shown()
            && let Some(idx) = plan.text.lines().position(|l| quote(l) == line)
        {
            self.toggle_line(idx, line.to_owned());
        }
    }

    pub fn toggle_line(&mut self, idx: usize, line: String) {
        if self.picked_entry() == Some((idx, line.as_str())) {
            self.picked = None;
        } else if let Some(plan) = self.shown() {
            self.picked = Some((plan.key(), idx, line));
        }
    }
}

/// A line of the plan's markdown as a comment quotes it: that line, not an earlier one like it.
fn quote(line: &str) -> String {
    plan::quote(line, line.trim().trim_start_matches(['#', '-', '*', '+', '>', ' ']))
}

fn is_rule(trimmed: &str) -> bool {
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && matches!(bytes[0], b'-' | b'*' | b'_')
        && bytes.iter().all(|&b| b == bytes[0] || b == b' ')
        && bytes.iter().filter(|&&b| b == bytes[0]).count() >= 3
}

impl ThreadView {
    pub(crate) fn has_plan(&self) -> bool {
        self.plan.has_plan()
    }

    pub(crate) fn reopen_plan(&mut self, cx: &mut Context<Self>) {
        if self.plan.has_plan() {
            self.plan.reopen();
            cx.notify();
        }
    }

    pub(crate) fn start_plan(&mut self, cx: &mut Context<Self>) {
        if self.plan.is_starting() {
            return;
        }
        let Some(plan) = self.plan.shown().map(|p| p.of.clone()) else {
            return;
        };
        let starting = Some(plan.key());
        let Some(outcome) = self.reply_plan(plan, Reply::Start, cx) else {
            let reason = if self.compose.asking() || self.compose.state == State::Waiting {
                "Answer the pending question before starting the plan."
            } else {
                "Cannot start the plan right now."
            };
            self.notice(reason.into(), cx);
            return;
        };
        self.plan.starting = starting;
        // The line a comment being written is on: put back when the start fails.
        let picked = self.plan.picked.take();
        self.update_tail(true, cx);
        cx.spawn(async move |this, cx| {
            let result = outcome.recv().await;
            this.update(cx, |this, cx| {
                // Once sent, it stays starting until the thread has it (or the plan changes): the agent can be busy.
                if let Ok(Err(why)) = result {
                    this.plan.starting = None;
                    if this.plan.picked_line().is_none() {
                        this.plan.picked = picked;
                    }
                    this.notice(why, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Renders a person turn, stripping the machine instructions appended by `mallee::plan`.
    pub(crate) fn plan_person_body(&self, text: &str, images: &[(usize, PathBuf)], t: &Theme) -> Div {
        match plan::said(text) {
            Some(Said::Start) => div().child("Start the plan"),
            Some(Said::Comment { line, words }) => div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .pb(px(3.))
                        .text_size(px(12.5))
                        .line_height(px(17.))
                        .text_color(t.t3)
                        .child(div().flex_none().text_color(t.tint_t).child("On the plan"))
                        .child("·")
                        .child(div().min_w_0().truncate().child(format!("“{line}”"))),
                )
                .child(self.prose(words, images, t)),
            Some(Said::Asked(words)) => self.prose(words, images, t),
            None => self.prose(text, images, t),
        }
    }

    /// Quiet chip in the thread corner when a plan is waiting to start but closed by the user.
    pub(crate) fn plan_reopen_chip(&self, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        if !self.plan.has_plan() || self.plan.shown().is_some() {
            return None;
        }
        let (hover, focus) = (t.sel, t.tint_s);
        Some(
            div().absolute().top(px(12.)).right(px(16.)).child(
                div()
                    .id("plan-reopen")
                    .debug_selector(|| "plan-reopen".into())
                    .role(Role::Button)
                    .aria_label("Show the plan")
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(26.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .bg(t.side)
                    .border_1()
                    .border_color(t.line2)
                    .text_size(px(12.5))
                    .line_height(px(16.))
                    .text_color(t.t2)
                    .hover(move |s| s.bg(hover))
                    .focus_visible(move |s| s.bg(focus))
                    .child(icon!("note", t.t2).size(px(13.)))
                    .child("Plan for review")
                    .on_click(cx.listener(|this, _, window, cx| {
                        window.focus(&this.compose.focus, cx);
                        this.reopen_plan(cx);
                    })),
            ),
        )
    }

    /// Context line right above the composer while a plan line is picked for commenting.
    pub(crate) fn plan_comment_bar(&self, t: &Theme, cx: &Context<Self>) -> Option<Div> {
        let line = self.plan.picked_line()?;
        let hover = t.hov;
        Some(
            div()
                .debug_selector(|| "plan-comment-bar".into())
                .flex()
                .items_center()
                .gap(px(6.))
                .pb(px(4.))
                .text_size(px(12.5))
                .line_height(px(17.))
                .text_color(t.t3)
                .child(div().flex_none().text_color(t.tint_t).font_weight(FontWeight::MEDIUM).child("On the plan"))
                .child("·")
                .child(div().flex_1().min_w_0().truncate().child(format!("“{line}”")))
                .child(
                    div()
                        .id("plan-pick-clear")
                        .debug_selector(|| "plan-pick-clear".into())
                        .role(Role::Button)
                        .aria_label("Clear selected plan line")
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .rounded(px(4.))
                        .hover(move |s| s.bg(hover))
                        .child(icon!("x", t.t3).size(px(10.)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.plan.picked = None;
                            this.update_tail(false, cx);
                        })),
                ),
        )
    }

    /// Side panel showing the agent's plan beside the thread document.
    pub(crate) fn plan_panel(&self, plan: &Plan, t: &Theme, cx: &Context<Self>) -> Div {
        let (hover, focus) = (t.hov, t.tint_s);
        let picked = self.plan.picked_entry();
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(38.))
            .px(px(14.))
            .gap(px(7.))
            .border_b_1()
            .border_color(t.line)
            .child(crate::icons::agent_icon(&plan.of.agent, 14., t))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(13.)).text_color(t.t1).child(format!("{}’s plan", plan.of.agent)))
            .child(div().text_size(px(12.)).text_color(t.t3).child("for review"))
            .child(div().flex_1())
            .child(
                div()
                    .id("plan-close")
                    .debug_selector(|| "plan-close".into())
                    .role(Role::Button)
                    .aria_label("Close plan")
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .rounded(px(6.))
                    .hover(move |s| s.bg(hover))
                    .focus_visible(move |s| s.bg(focus))
                    .child(icon!("x", t.t2).size(px(11.)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        window.focus(&this.compose.focus, cx);
                        this.plan.close();
                        this.compose.comment_on_plan(false);
                        this.update_tail(false, cx);
                    })),
            );

        let mut body = div()
            .id("plan-body")
            .debug_selector(|| "plan-body".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.plan.scroll)
            .px(px(16.))
            .py(px(14.))
            .text_size(px(13.5))
            .line_height(px(20.))
            .text_color(t.t1);

        let mut fence = String::new();
        let mut lang = "";
        for (idx, line) in plan.text.lines().enumerate() {
            if let Some(info) = transcript::fence_info(line, &mut fence) {
                lang = info;
                continue;
            }
            let trimmed = line.trim_start();
            if fence.is_empty() && trimmed.is_empty() {
                body = body.child(div().h(px(8.)));
                continue;
            }
            if fence.is_empty() && is_rule(trimmed) {
                body = body.child(div().h(px(1.)).my(px(8.)).bg(t.line));
                continue;
            }
            let quote = quote(line);
            let selected = picked.is_some_and(|(i, q)| i == idx && q == quote);
            let inner = if !fence.is_empty() {
                div()
                    .font_family(self.mono)
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .when(!selected, |d| d.bg(t.code))
                    .px(px(8.))
                    .py(px(1.))
                    .child(code(line, lang, t))
            } else if let Some(heading) = trimmed.strip_prefix("# ") {
                div()
                    .text_size(px(17.))
                    .line_height(px(23.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pt(px(2.))
                    .pb(px(3.))
                    .child(rich(heading, t, self.mono))
            } else if let Some(heading) = trimmed.strip_prefix("## ") {
                div()
                    .text_size(px(14.5))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pt(px(8.))
                    .pb(px(2.))
                    .child(rich(heading, t, self.mono))
            } else if let Some(heading) = trimmed.strip_prefix("### ") {
                div()
                    .text_size(px(13.5))
                    .line_height(px(19.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pt(px(6.))
                    .pb(px(1.))
                    .child(rich(heading, t, self.mono))
            } else if let Some((mark, item)) = ["- ", "* ", "• "]
                .iter()
                .find_map(|m| trimmed.strip_prefix(m).map(|item| ("•", item)))
                .or_else(|| transcript::numbered(trimmed))
            {
                div()
                    .flex()
                    .pl(px(((line.len() - trimmed.len()).min(16) * 6) as f32))
                    .gap(px(8.))
                    .child(div().min_w(px(14.)).text_color(t.t3).child(mark.to_owned()))
                    .child(div().flex_1().min_w_0().child(rich(item, t, self.mono)))
            } else if let Some(quoted) = trimmed.strip_prefix("> ") {
                div()
                    .border_l_2()
                    .border_color(t.line2)
                    .pl(px(12.))
                    .text_color(t.t2)
                    .child(rich(quoted, t, self.mono))
            } else {
                div().child(rich(line, t, self.mono))
            };

            if quote.is_empty() {
                body = body.child(inner);
                continue;
            }
            let row = div()
                .id(("plan-line", idx))
                .debug_selector(move || format!("plan-line-{idx}"))
                .role(Role::Button)
                .aria_selected(selected)
                .cursor_pointer()
                .rounded(px(4.))
                .px(px(6.))
                .mx(px(-6.))
                .py(px(1.))
                .when(selected, |d| d.bg(t.tint_s).border_l_2().border_color(t.tint).pl(px(4.)))
                .when(!selected, |d| d.hover(move |s| s.bg(hover)))
                .child(inner)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.plan.toggle_line(idx, quote.clone());
                    this.compose.comment_on_plan(this.plan.picked_line().is_some());
                    if this.plan.picked_line().is_some() {
                        this.compose.keyboard_ready = true;
                        this.compose.notice = None;
                        window.focus(&this.compose.focus, cx);
                    }
                    this.update_tail(true, cx);
                }));
            body = body.child(row);
        }

        let c = &self.compose;
        let busy = self.plan.is_starting() || !c.takes_plan(&plan.of.agent);
        let start_label = if self.plan.is_starting() { "Starting…" } else { "Start" };
        let hint = match self.plan.picked_line() {
            Some(line) => format!("Commenting on “{line}”"),
            None => "Click a line to comment".into(),
        };
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .px(px(14.))
            .py(px(10.))
            .border_t_1()
            .border_color(t.line)
            .child(
                div()
                    .id("plan-start")
                    .debug_selector(|| "plan-start".into())
                    .role(Role::Button)
                    .aria_label("Start the plan")
                    .focusable()
                    .tab_stop(true)
                    .h(px(26.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .bg(t.pri)
                    .text_color(t.on_pri)
                    .flex()
                    .flex_none()
                    .items_center()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .when(busy, |b| b.opacity(0.6))
                    .cursor_pointer()
                    .child(start_label)
                    .on_click(cx.listener(|this, _, window, cx| {
                        window.focus(&this.compose.focus, cx);
                        this.start_plan(cx);
                    })),
            )
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(t.t3).child(hint));

        div()
            .flex_none()
            .flex()
            .flex_col()
            .w(px(420.))
            .max_w(relative(0.45))
            .h_full()
            .overflow_hidden()
            .debug_selector(|| "plan-panel".into())
            .border_l_1()
            .border_color(t.line)
            .bg(t.side)
            .text_color(t.t1)
            .font_family(".SystemUIFont")
            .child(header)
            .child(body)
            .child(footer)
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl crate::Shell {
    /// `MALLEE_DESKTOP_PLAN=pick|record`: drives the plan panel for proof shots and recordings.
    pub(crate) fn proof_plan(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(mode) = std::env::var("MALLEE_DESKTOP_PLAN") else { return false };
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        let shot = std::env::var_os("MALLEE_DESKTOP_SHOT").unwrap();
        let frames = std::env::var_os("MALLEE_DESKTOP_FRAMES").map(PathBuf::from);
        let doc = self.document.clone();
        cx.spawn(async move |_, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(std::time::Duration::from_millis(ms));
            let window = cx.update(|cx| cx.windows()[0]);
            let mut n = 0usize;
            let mut save = |cx: &mut gpui::AsyncApp, path: Option<PathBuf>| {
                let path = path.or_else(|| frames.as_ref().map(|dir| dir.join(format!("frame-{n:04}.png"))));
                n += 1;
                window
                    .update(cx, |_, w, cx| {
                        w.draw(cx).clear(cx);
                        if let Some(path) = path {
                            w.render_to_image().expect("render").save(path).expect("save");
                        }
                    })
                    .ok();
            };
            while !cx.update(|cx| {
                doc.as_ref().is_some_and(|d| d.read(cx).loaded && d.read(cx).has_plan())
            }) {
                wait(50).await;
            }
            wait(200).await;
            let click_line = |cx: &mut gpui::AsyncApp, idx: usize| {
                if let Some(d) = &doc {
                    d.update(cx, |v, cx| {
                        if let Some(plan) = v.plan.shown().cloned()
                            && let Some(line) = plan.text.lines().nth(idx)
                        {
                            v.plan.toggle_line(idx, quote(line));
                            v.compose.keyboard_ready = true;
                            v.update_tail(true, cx);
                        }
                    });
                }
            };
            if mode == "pick" {
                let idx = std::env::var("MALLEE_DESKTOP_PLAN_LINE").ok().and_then(|s| s.parse().ok()).unwrap_or(6);
                click_line(cx, idx);
                if let Some(d) = &doc {
                    d.update(cx, |v, cx| {
                        v.compose.draft.buf.text = "Keep the temp file in the same directory so rename stays on one filesystem.".into();
                        v.compose.draft.buf.at = v.compose.draft.buf.text.chars().count();
                        v.update_tail(true, cx);
                    });
                }
                wait(150).await;
                save(cx, Some(PathBuf::from(shot)));
                cx.update(|cx| cx.quit());
                return;
            }
            // "record": initial plan -> pick line -> type comment -> live file update -> close -> reopen.
            for _ in 0..10 {
                save(cx, None);
                wait(100).await;
            }
            click_line(cx, 6);
            for _ in 0..8 {
                save(cx, None);
                wait(100).await;
            }
            let comment = "Also fsync the parent dir after rename.";
            for ch in comment.chars() {
                if let Some(d) = &doc {
                    d.update(cx, |v, cx| {
                        v.compose.draft.buf.text.push(ch);
                        v.compose.draft.buf.at = v.compose.draft.buf.text.chars().count();
                        v.update_tail(true, cx);
                    });
                }
                save(cx, None);
                wait(50).await;
            }
            for _ in 0..8 {
                save(cx, None);
                wait(100).await;
            }
            // Live update on disk: append a step, wait for background follower to pick it up.
            if let Some(file) = doc.as_ref().and_then(|d| cx.update(|cx| d.read(cx).plan.shown().map(|p| p.key().1))) {
                let mut text = std::fs::read_to_string(&file).unwrap_or_default();
                text.push_str("\n4. Fsync the parent directory after renaming so the entry survives power loss.\n");
                let _ = std::fs::write(&file, text);
            }
            for _ in 0..14 {
                save(cx, None);
                wait(100).await;
            }
            // Close the plan, pause on the reopen chip, then reopen it.
            if let Some(d) = &doc {
                d.update(cx, |v, cx| {
                    v.plan.close();
                    v.update_tail(false, cx);
                });
            }
            for _ in 0..10 {
                save(cx, None);
                wait(100).await;
            }
            if let Some(d) = &doc {
                d.update(cx, |v, cx| v.reopen_plan(cx));
            }
            for _ in 0..10 {
                save(cx, None);
                wait(100).await;
            }
            save(cx, Some(PathBuf::from(shot)));
            cx.update(|cx| cx.quit());
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests;
