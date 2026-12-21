//! Named mallee runs for the selected checkout. Tab visibility never owns a job's lifetime.
mod forward;
mod menu;

use crate::{Theme, terminal::Checkout};
use gpui::{Context, EventEmitter, Hsla, Task};
use mallee::{
    job::{Job, Status},
    jobs,
};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JobInfo {
    pub job: Job,
    pub port: Option<u16>,
}

fn state(status: &Status) -> &'static str {
    match status {
        Status::Running | Status::Ready => "●",
        Status::Exited(0) => "✓",
        Status::Exited(_) | Status::Signal(_) => "✕",
    }
}

impl JobInfo {
    pub fn symbol(&self) -> &'static str {
        state(&self.job.status)
    }
    pub fn failed(&self) -> bool {
        !self.job.status.live() && self.job.status != Status::Exited(0)
    }
    pub fn color(&self, t: &Theme) -> Hsla {
        if self.failed() {
            t.fail
        } else if self.job.status.live() {
            t.tint
        } else {
            t.t3
        }
    }
}

// Never use arbitrary job output as a URL or ssh destination. The last one advertised is the current one:
// a URL, or an address on a line that says it listens, so `ECONNREFUSED 127.0.0.1:8080` is not one.
fn port_in(output: &str) -> Option<u16> {
    let says = |line: &str| {
        let line = line.to_lowercase();
        ["listen", "ready", "running", "serving", "started", "local:"].iter().any(|w| line.contains(w))
    };
    output
        .lines()
        .flat_map(|line| line.split_whitespace().filter(move |w| w.contains("://") || says(line)))
        .filter_map(|word| {
            let url = word.strip_prefix("http://").or_else(|| word.strip_prefix("https://")).unwrap_or(word);
            let (host, number) = url.split('/').next()?.rsplit_once(':')?;
            let port = number.parse::<u16>().ok().filter(|&p| p != 0)?;
            matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]" | "[::]").then_some(port)
        })
        .next_back()
}

fn list(here: &Checkout, previous: &[JobInfo]) -> Result<Vec<JobInfo>, String> {
    let jobs: Vec<Job> = if here.machine.is_some() {
        let json = here.remote("mallee", &["jobs", "--json"])?;
        serde_json::from_str(&json).map_err(|e| e.to_string())?
    } else {
        jobs::list()?
    };
    let mut rows: Vec<_> = jobs
        .into_iter()
        .filter(|job| valid(job) && (job.run.wt == here.cwd || here.machine.is_none() && same_folder(&job.run.wt, &here.cwd)))
        .map(|job| {
            let mut port = None;
            if job.status.live() {
                // The latest advertisement wins, so a restarted server's new port replaces the old one.
                // ponytail: a remote job's log is read over ssh every poll; cache by log size if that costs.
                let preview = if here.machine.is_some() {
                    here.remote("mallee", &["logs", &job.run.name, "--lines", "40"])
                } else {
                    jobs::preview(&job)
                };
                port = preview.ok().and_then(|s| port_in(&s)).or_else(|| {
                    previous.iter().find(|j| j.job.run == job.run).and_then(|j| j.port)
                });
            }
            JobInfo { job, port }
        })
        .collect();
    rows.sort_by_key(|j| j.job.run.started);
    Ok(rows)
}

/// One folder named two ways, through a symlink or with a trailing slash.
fn same_folder(a: &str, b: &str) -> bool {
    std::fs::canonicalize(a).is_ok_and(|a| std::fs::canonicalize(b).is_ok_and(|b| a == b))
}

fn valid(job: &Job) -> bool {
    mallee::job::valid_name(&job.run.name)
        && job.pane.strip_prefix('%').is_some_and(|id| id.parse::<u32>().is_ok())
        && job.run.id.len() == 16
        && job.run.id.bytes().all(|b| b.is_ascii_hexdigit())
}

impl EventEmitter<JobInfo> for Jobs {}

/// A port's Open: show the page it serves, in a preview tab.
pub(crate) struct OpenPreview(pub u16);
impl EventEmitter<OpenPreview> for Jobs {}

pub(crate) struct Jobs {
    pub checkout: Checkout,
    title: String,
    forwards: std::collections::BTreeMap<u16, forward::Forward>,
    pub rows: Vec<JobInfo>,
    pub open: bool,
    error: Option<String>,
    read_error: Option<String>,
    watch: Option<Task<()>>,
}

impl Jobs {
    pub fn new(checkout: Checkout, title: String, cx: &mut Context<Self>) -> Self {
        let mut jobs = Self {
            checkout,
            title,
            forwards: Default::default(),
            rows: vec![],
            open: false,
            error: None,
            read_error: None,
            watch: None,
        };
        cx.on_app_quit(|jobs, _| {
            jobs.forwards.clear();
            async {}
        })
        .detach();
        jobs.watch(cx);
        jobs
    }

    fn watch(&mut self, cx: &mut Context<Self>) {
        let here = self.checkout.clone();
        let mut previous = self.rows.clone();
        self.watch = Some(cx.spawn(async move |this, cx| {
            loop {
                let place = here.clone();
                let rows = cx.background_executor().spawn(async move { list(&place, &previous) }).await;
                let Ok(next) = this.update(cx, |jobs, cx| {
                    let changed = match rows {
                        Ok(rows) => {
                            let changed = jobs.rows != rows || jobs.read_error.is_some();
                            jobs.forwards
                                .retain(|port, f| rows.iter().any(|j| j.job.run.id == f.run && j.port == Some(*port)));
                            jobs.rows = rows;
                            jobs.read_error = None;
                            changed
                        }
                        Err(error) => jobs.read_error.replace(error.clone()) != Some(error),
                    };
                    if changed {
                        cx.notify();
                    }
                    jobs.rows.clone()
                }) else {
                    break;
                };
                previous = next;
                cx.background_executor().timer(Duration::from_secs(if here.machine.is_some() { 3 } else { 1 })).await;
            }
        }));
    }

    pub fn stop(&mut self, job: Job, cx: &mut Context<Self>) {
        if !self.rows.iter().any(|j| j.job.run == job.run && j.job.status.live()) {
            return;
        }
        let here = self.checkout.clone();
        let run = job.run;
        let task = cx.background_executor().spawn(async move {
            if here.machine.is_some() {
                here.remote("mallee", &["jobs", "stop", &run.name, "--run-id", &run.id]).map(|_| ())
            } else {
                jobs::stop(&here.cwd, &run.name, Some(&run.id))
            }
        });
        cx.spawn(async move |this, cx| {
            let error = task.await.err();
            this.update(cx, |jobs, cx| {
                jobs.error = error;
                jobs.open |= jobs.error.is_some();
                jobs.watch(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(status: Status) -> JobInfo {
        JobInfo {
            job: Job {
                status,
                pane: "%1".into(),
                session: String::new(),
                run: mallee::job::Run {
                    id: "0123456789abcdef".into(),
                    name: "web".into(),
                    wt: "/repo".into(),
                    cwd: "/repo".into(),
                    owner: String::new(),
                    thread: None,
                    program: "npm run dev".into(),
                    head: String::new(),
                    branch: None,
                    started: 0,
                },
            },
            port: None,
        }
    }

    #[test]
    fn a_ports_open_asks_for_its_preview_not_the_browser() {
        let mut app = gpui::TestAppContext::single();
        app.set_global(Theme::dark());
        let row = JobInfo { port: Some(5173), ..info(Status::Ready) };
        let (jobs, cx) = app.add_window_view(|_, _| Jobs {
            checkout: Checkout { cwd: "/repo".into(), machine: None },
            title: "mallee".into(),
            forwards: Default::default(),
            rows: vec![row],
            open: true,
            error: None,
            read_error: None,
            watch: None,
        });
        let asked = std::rc::Rc::new(std::cell::Cell::new(None));
        let heard = asked.clone();
        cx.update(|_, cx| cx.subscribe(&jobs, move |_, &OpenPreview(port), _| heard.set(Some(port))).detach());
        cx.run_until_parked();
        crate::review::tests::click(cx, "port-open-5173");
        assert_eq!(asked.get(), Some(5173));
        assert_eq!(cx.opened_url(), None);
        assert!(!jobs.read_with(cx, |j, _| j.open), "the menu closes");
    }

    #[test]
    fn status_uses_the_same_result_as_mallee_jobs() {
        for (status, mark, label) in [
            (Status::Running, "●", "running"),
            (Status::Ready, "●", "ready"),
            (Status::Exited(0), "✓", "passed"),
            (Status::Exited(17), "✕", "exit 17"),
            (Status::Signal("INT".into()), "✕", "stopped INT"),
        ] {
            assert_eq!((state(&status), status.label().as_str()), (mark, label));
        }
        // Done reads as done (t3), not as added lines.
        let t = Theme::dark();
        assert_eq!(info(Status::Exited(0)).color(&t), t.t3);
        assert_eq!(info(Status::Ready).color(&t), t.tint);
        assert_eq!(info(Status::Exited(2)).color(&t), t.fail);
    }

    #[test]
    fn ports_come_only_from_local_addresses() {
        assert_eq!(port_in("Local: http://localhost:5173/"), Some(5173));
        assert_eq!(port_in("ready on [::1]:8080"), Some(8080));
        assert_eq!(port_in("Local: http://localhost:5173/\nrestarted\nLocal: http://localhost:5174/"), Some(5174));
        assert_eq!(port_in("Local: http://localhost:5173/\nError: connect ECONNREFUSED 127.0.0.1:8080\npostgres at localhost:5432"), Some(5173));
        assert_eq!(
            port_in(
                "http://other:8000/localhost:9999 127.0.0.1:0 localhost:65536 evil.localhost:88 localhost:4555@host"
            ),
            None
        );
    }
}
