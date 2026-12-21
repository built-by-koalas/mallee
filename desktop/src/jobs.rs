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
            t.addt
        }
    }
}

// Never use arbitrary job output as a URL or ssh destination.
fn port_in(output: &str) -> Option<u16> {
    for word in output.split_whitespace() {
        let url = word.strip_prefix("http://").or_else(|| word.strip_prefix("https://")).unwrap_or(word);
        let Some((host, number)) = url.split('/').next()?.rsplit_once(':') else {
            continue;
        };
        if matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]" | "[::]")
            && let Ok(port) = number.parse::<u16>()
            && port != 0
        {
            return Some(port);
        }
    }
    None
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
        .filter(|job| job.run.wt == here.cwd && valid(job))
        .map(|job| {
            let mut port = None;
            if job.status.live() {
                port = previous.iter().find(|j| j.job.run == job.run).and_then(|j| j.port);
                if port.is_none() {
                    let preview = if here.machine.is_some() {
                        here.remote("mallee", &["logs", &job.run.name, "--lines", "40"])
                    } else {
                        jobs::preview(&job)
                    };
                    port = preview.ok().and_then(|s| port_in(&s));
                }
            }
            JobInfo { job, port }
        })
        .collect();
    rows.sort_by_key(|j| j.job.run.started);
    Ok(rows)
}

fn valid(job: &Job) -> bool {
    mallee::job::valid_name(&job.run.name)
        && job.pane.strip_prefix('%').is_some_and(|id| id.parse::<u32>().is_ok())
        && job.run.id.len() == 16
        && job.run.id.bytes().all(|b| b.is_ascii_hexdigit())
}

impl EventEmitter<JobInfo> for Jobs {}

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
    }

    #[test]
    fn ports_come_only_from_local_addresses() {
        assert_eq!(port_in("Local: http://localhost:5173/"), Some(5173));
        assert_eq!(port_in("ready on [::1]:8080"), Some(8080));
        assert_eq!(
            port_in(
                "http://other:8000/localhost:9999 127.0.0.1:0 localhost:65536 evil.localhost:88 localhost:4555@host"
            ),
            None
        );
    }
}
