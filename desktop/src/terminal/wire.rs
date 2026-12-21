//! The shell's terminals until the tab layer owns them.
// ponytail: one terminal shown in the centre, split beside the thread; tabs replace this after the restack.
use super::{Action, Checkout, TerminalView};
use crate::{
    Shell, Theme,
    jobs::{JobInfo, Jobs},
};
use gpui::{Context, Div, Entity, div, prelude::*, px, relative};

#[derive(Default)]
pub(crate) struct Terminals {
    views: Vec<Entity<TerminalView>>,
    shown: Option<usize>,
    split: bool,
}

impl Shell {
    pub(crate) fn checkout_here(&self) -> Option<Checkout> {
        self.thread().and_then(Checkout::for_thread)
    }

    /// Follows the selected thread's checkout. Never starts a shell.
    pub(crate) fn bind_jobs(&mut self, cx: &mut Context<Self>) {
        let here = self.checkout_here();
        if self.job_list.as_ref().map(|j| &j.read(cx).checkout) != here.as_ref() {
            let name = self.status_project().map_or("", |p| p.name());
            let branch = self.thread().and_then(|t| t.remote.as_ref()).map(|r| r.branch.as_str());
            let branch = branch.or_else(|| self.tree.as_ref().map(|w| w.branch.as_str()));
            let title = branch.filter(|b| !b.is_empty()).map_or_else(|| name.to_owned(), |b| format!("{name} / {b}"));
            self.job_list = here.map(|checkout| {
                let jobs = cx.new(|cx| Jobs::new(checkout, title, cx));
                cx.observe(&jobs, |s, _, cx| {
                    s.sync_terminals(cx);
                    cx.notify();
                })
                .detach();
                cx.subscribe(&jobs, |s, source, row: &JobInfo, cx| {
                    if s.job_list.as_ref() == Some(&source) {
                        s.open_terminal(Some(row.clone()), cx);
                    }
                })
                .detach();
                jobs
            });
        }
        self.sync_terminals(cx);
    }

    /// A shell (None) or a job's read-only screen. Reuses the open one for the same checkout.
    pub(crate) fn open_terminal(&mut self, job: Option<JobInfo>, cx: &mut Context<Self>) {
        let Some(checkout) = self.job_list.as_ref().map(|j| j.read(cx).checkout.clone()) else { return };
        let run = job.as_ref().map(|j| j.job.run.clone());
        let found = self.terminals.views.iter().position(|v| {
            let v = v.read(cx);
            v.checkout == checkout && v.job.as_ref().map(|j| &j.job.run) == run.as_ref()
        });
        let i = found.unwrap_or_else(|| {
            let view = cx.new(|cx| TerminalView::new(checkout, job, cx));
            cx.subscribe(&view, |s, source, action: &Action, cx| {
                match action {
                    Action::Stop => {
                        let view = source.read(cx);
                        if let Some(jobs) = &s.job_list
                            && jobs.read(cx).checkout == view.checkout
                            && let Some(job) = view.job.as_ref().map(|j| j.job.clone())
                        {
                            jobs.update(cx, |jobs, cx| jobs.stop(job, cx));
                        }
                    }
                    Action::Split => s.terminals.split = true,
                    Action::Unsplit => s.terminals.split = false,
                }
                s.sync_terminals(cx);
                cx.notify();
            })
            .detach();
            self.terminals.views.push(view);
            self.terminals.views.len() - 1
        });
        self.terminals.shown = Some(i);
        self.sync_terminals(cx);
        cx.notify();
    }

    /// ctrl-`: hide the shown terminal (its shell or job keeps running), or show this checkout's shell.
    pub(crate) fn toggle_shell(&mut self, cx: &mut Context<Self>) {
        if self.shown_terminal(cx).is_some() {
            self.terminals.shown = None;
            self.sync_terminals(cx);
            cx.notify();
        } else {
            self.open_terminal(None, cx);
        }
    }

    fn shown_terminal(&self, cx: &gpui::App) -> Option<&Entity<TerminalView>> {
        let here = &self.job_list.as_ref()?.read(cx).checkout;
        self.terminals.views.get(self.terminals.shown?).filter(|v| &v.read(cx).checkout == here)
    }

    fn sync_terminals(&mut self, cx: &mut Context<Self>) {
        let shown = self.shown_terminal(cx).cloned();
        let split = self.terminals.split;
        let rows = self.job_list.as_ref().map(|j| j.read(cx).rows.clone()).unwrap_or_default();
        for view in &self.terminals.views {
            view.update(cx, |v, cx| {
                v.show(shown.as_ref().is_some_and(|s| s.entity_id() == cx.entity_id()), cx);
                if v.split != split {
                    v.split = split;
                    cx.notify();
                }
                if let Some(old) = &v.job
                    && let Some(row) = rows.iter().find(|r| r.job.run == old.job.run)
                    && old != row
                {
                    v.job = Some(row.clone());
                    cx.notify();
                }
            });
        }
    }

    /// The centre pane: the thread, a terminal, or both split (side by side when wide, stacked when narrow).
    pub(crate) fn centre(&self, document: Div, wide: bool, cx: &Context<Self>) -> Div {
        let Some(view) = self.shown_terminal(cx) else { return document };
        let pane = div().flex().size_full().min_h_0().min_w_0().overflow_hidden();
        let terminal = div().flex_1().min_h_0().min_w_0().overflow_hidden().child(view.clone());
        if !self.terminals.split {
            return pane.child(terminal);
        }
        let t = cx.global::<Theme>();
        let rule = div().relative().flex_none().flex().items_center().justify_center().bg(t.line);
        let grip = div().flex_none().rounded_full().bg(t.line2);
        let document = document.flex_none().min_h_0().min_w_0().overflow_hidden();
        if wide {
            pane.child(document.w(relative(0.55)))
                .child(rule.w(px(1.)).child(grip.w(px(5.)).h(px(28.))))
                .child(terminal)
        } else {
            pane.flex_col()
                .child(document.h(relative(0.525)))
                .child(rule.h(px(1.)).child(grip.w(px(28.)).h(px(5.))))
                .child(terminal)
        }
    }
}
