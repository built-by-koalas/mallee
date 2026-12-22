//! Shells and jobs are tabs of the thread whose checkout they run in. Hiding a tab keeps its shell or job;
//! closing a shell's tab ends that shell.
use super::{Action, Checkout, TerminalView};
use crate::{
    Shell, Theme,
    jobs::{JobInfo, Jobs},
    tabs::Tab,
};
use gpui::{Context, Div, Entity, div, prelude::*, px, relative};
use std::path::Path;

impl Shell {
    /// Where this thread's shells and jobs run: its remote checkout, or the local worktree it is in.
    pub(crate) fn checkout_here(&self) -> Option<Checkout> {
        let thread = self.thread()?;
        if thread.remote.is_some() {
            return Checkout::for_thread(thread);
        }
        // Outside git, or before the worktree is read, the thread's own folder.
        let cwd = &thread.head.cwd;
        let tree = self.tree.as_ref().filter(|t| mallee::alone::checkout_path(cwd, std::iter::once(Path::new(&t.path))).is_some());
        let cwd = tree.map_or(cwd, |t| &t.path);
        Path::new(cwd).is_absolute().then(|| Checkout { cwd: cwd.clone(), machine: None })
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
                    s.settle_tabs(cx);
                    s.sync_terminals(cx);
                    cx.notify();
                })
                .detach();
                cx.subscribe(&jobs, |s, _, _: &crate::jobs::Closed, cx| s.focus_composer(cx)).detach();
                cx.subscribe(&jobs, |s, source, &crate::jobs::OpenPreview(port), cx| {
                    if s.job_list.as_ref() == Some(&source) {
                        s.open_tab(Tab::Preview(port), cx);
                    }
                })
                .detach();
                cx.subscribe(&jobs, |s, source, row: &JobInfo, cx| {
                    if s.job_list.as_ref() == Some(&source) {
                        s.open_tab(Tab::Job(row.job.run.name.clone()), cx);
                    }
                })
                .detach();
                jobs
            });
        }
        self.settle_tabs(cx);
        self.sync_terminals(cx);
    }

    /// Once this checkout's jobs are read, the selected thread's tabs brought back by a restart lose those with nothing
    /// to show, and the job in front gets its screen.
    fn settle_tabs(&mut self, cx: &mut Context<Self>) {
        let Some(jobs) = self.job_list.as_ref().map(|j| j.read(cx)).filter(|j| j.known) else { return };
        // Until git has named the checkout's top, these are the jobs of the thread's own folder alone.
        let git = || Path::new(&jobs.checkout.cwd).ancestors().any(|dir| dir.join(".git").exists());
        if jobs.checkout.machine.is_none() && self.tree.is_none() && git() {
            return;
        }
        let rows = jobs.rows.clone();
        let tabs = self.selected.as_ref().and_then(|k| self.tabs.get_mut(k));
        if tabs.is_some_and(|t| t.settle(&rows)) {
            if let Some(tab @ Tab::Job(_)) = self.active_tab().cloned() {
                self.terminal(&tab, cx);
            }
            cx.notify();
        }
    }

    /// The latest run of a job by its name in the selected checkout.
    pub(crate) fn job_row(&self, name: &str, cx: &gpui::App) -> Option<JobInfo> {
        let jobs = self.job_list.as_ref()?.read(cx);
        jobs.rows.iter().rev().find(|j| j.job.run.name == name).cloned()
    }

    /// The view of a shell or job tab of the selected thread, made the first time it is shown.
    pub(crate) fn terminal(&mut self, tab: &Tab, cx: &mut Context<Self>) -> Option<Entity<TerminalView>> {
        // An open view keeps showing while the checkout or the job list is read again.
        if let Some(view) = self.current_tabs()?.terminals.get(tab) {
            return Some(view.clone());
        }
        let checkout = self.job_list.as_ref()?.read(cx).checkout.clone();
        let job = match tab {
            Tab::Shell(_) => None,
            Tab::Job(name) => Some(self.job_row(name, cx)?),
            _ => return None,
        };
        let tabs = self.tabs.get_mut(self.selected.as_ref()?)?;
        let split = tabs.split.as_ref().is_some_and(|(with, of)| of == tab || with.as_ref() == Some(tab));
        let view = cx.new(|cx| {
            let mut view = TerminalView::new(checkout, job, cx);
            view.split = split;
            view
        });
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
                Action::Split | Action::Unsplit => {
                    let split = matches!(action, Action::Split);
                    let active = s.active_tab().cloned();
                    if let Some(tabs) = s.selected.as_ref().and_then(|k| s.tabs.get_mut(k)) {
                        tabs.split = active.filter(|_| split).map(|of| (tabs.previous.clone(), of));
                    }
                }
            }
            s.sync_terminals(cx);
            cx.notify();
        })
        .detach();
        tabs.terminals.insert(tab.clone(), view.clone());
        Some(view)
    }

    /// ctrl-`: hide the shown terminal (its shell or job keeps running), or show this thread's shell.
    pub(crate) fn toggle_shell(&mut self, cx: &mut Context<Self>) {
        if matches!(self.active_tab(), Some(Tab::Shell(_) | Tab::Job(_))) {
            return self.activate_tab(0, cx);
        }
        let Some(tabs) = self.current_tabs() else {
            return self.open_tab(Tab::Shell(1), cx);
        };
        match tabs.other.iter().position(|t| matches!(t, Tab::Shell(_))) {
            Some(i) => self.activate_tab(i + 1, cx),
            None => {
                let shell = tabs.next_shell();
                self.open_tab(shell, cx)
            }
        }
    }

    /// Shown terminals read their screen; hidden ones pause. Job tabs follow their job's latest run.
    pub(crate) fn sync_terminals(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected.clone();
        let rows = self.job_list.as_ref().map(|j| j.read(cx).rows.clone()).unwrap_or_default();
        let here = self.job_list.as_ref().map(|j| j.read(cx).checkout.clone());
        for (key, tabs) in &mut self.tabs {
            let this = Some(key) == selected.as_ref();
            let active = tabs.active.checked_sub(1).and_then(|i| tabs.other.get(i)).cloned();
            // The split shows only while its terminal is the active tab.
            let on = tabs.split.as_ref().filter(|(_, of)| Some(of) == active.as_ref());
            let (split, beside) = (on.is_some(), on.and_then(|(with, _)| with.clone()));
            // A job run again under the same name gets a fresh screen.
            tabs.terminals.retain(|tab, view| match tab {
                Tab::Job(name) if this && here.as_ref() == Some(&view.read(cx).checkout) => {
                    let latest = rows.iter().rev().find(|j| j.job.run.name == *name);
                    latest.is_none_or(|j| view.read(cx).job.as_ref().is_some_and(|v| v.job.run == j.job.run))
                }
                _ => true,
            });
            for (tab, view) in &tabs.terminals {
                let is_active = this && active.as_ref() == Some(tab);
                let visible = is_active || this && beside.as_ref() == Some(tab);
                view.update(cx, |v, cx| {
                    // Only the active tab takes the keyboard; the one beside it just shows.
                    v.show(visible, is_active, cx);
                    if v.split != (visible && split) {
                        v.split = visible && split;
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
    }

    /// Two tabs at once: side by side when wide, stacked when narrow. The first is the one shown before.
    pub(crate) fn split_panes(&self, first: Div, second: Div, wide: bool, cx: &Context<Self>) -> Div {
        let t = cx.global::<Theme>();
        let pane = div().flex().flex_1().size_full().min_h_0().min_w_0().overflow_hidden();
        let rule = div().relative().flex_none().flex().items_center().justify_center().bg(t.line);
        let grip = div().flex_none().rounded_full().bg(t.line2);
        let first = first.flex_none().min_h_0().min_w_0().overflow_hidden();
        let second = second.flex_1().min_h_0().min_w_0().overflow_hidden();
        if wide {
            pane.child(first.w(relative(0.55))).child(rule.w(px(1.)).child(grip.w(px(5.)).h(px(28.)))).child(second)
        } else {
            pane.flex_col().child(first.h(relative(0.525))).child(rule.h(px(1.)).child(grip.w(px(28.)).h(px(5.)))).child(second)
        }
    }
}

#[cfg(all(debug_assertions, feature = "proof"))]
impl Shell {
    /// `MALLEE_DESKTOP_OPEN`: shell, split, jobs or job:<name>. Saves `MALLEE_DESKTOP_SHOT` once the screen settles.
    /// With `MALLEE_DESKTOP_FRAMES=<dir>` it types `ls` and `cargo --version` into the shell and saves a frame every 100 ms.
    pub(crate) fn proof_terminal(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(open) = std::env::var("MALLEE_DESKTOP_OPEN") else { return false };
        if std::mem::replace(&mut self.proof_started, true) {
            return true;
        }
        let shot = std::env::var_os("MALLEE_DESKTOP_SHOT").unwrap();
        let frames = std::env::var_os("MALLEE_DESKTOP_FRAMES").map(std::path::PathBuf::from);
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let wait = |ms| executor.timer(std::time::Duration::from_millis(ms));
            wait(2500).await;
            this.update(cx, |s, cx| match open.as_str() {
                "jobs" => {
                    if let Some(j) = &s.job_list {
                        j.update(cx, |j, cx| {
                            j.open = true;
                            cx.notify()
                        })
                    }
                }
                name => {
                    let tab = name.strip_prefix("job:").map_or(Tab::Shell(1), |n| Tab::Job(n.into()));
                    s.open_tab(tab, cx);
                    if name == "split" || name.starts_with("job:") {
                        let active = s.active_tab().cloned();
                        if let Some(tabs) = s.selected.as_ref().and_then(|k| s.tabs.get_mut(k)) {
                            tabs.split = active.map(|of| (None, of));
                        }
                        s.sync_terminals(cx);
                    }
                }
            })
            .ok();
            wait(2000).await;
            let window = cx.update(|cx| cx.windows()[0]);
            let save = |cx: &mut gpui::AsyncApp, path: &std::path::Path| {
                window
                    .update(cx, |_, w, cx| {
                        w.draw(cx).clear(cx);
                        w.render_to_image().expect("render").save(path).expect("save");
                    })
                    .ok();
            };
            if let Some(dir) = frames {
                let mut n = 0;
                let mut frame = |cx: &mut gpui::AsyncApp| {
                    save(cx, &dir.join(format!("frame-{n:04}.png")));
                    n += 1;
                };
                for _ in 0..5 {
                    frame(cx);
                    wait(100).await;
                }
                let lines: [&[&str]; 2] = [
                    &["l", "s", "enter"],
                    &["c", "a", "r", "g", "o", "space", "-", "-", "v", "e", "r", "s", "i", "o", "n", "enter"],
                ];
                for line in lines {
                    for key in line {
                        let Ok(stroke) = gpui::Keystroke::parse(key) else { continue };
                        window.update(cx, |_, w, cx| w.dispatch_keystroke(stroke, cx)).ok();
                        wait(100).await;
                        frame(cx);
                    }
                    for _ in 0..20 {
                        wait(100).await;
                        frame(cx);
                    }
                }
            }
            save(cx, std::path::Path::new(&shot));
            cx.update(|cx| cx.quit());
        })
        .detach();
        true
    }
}
