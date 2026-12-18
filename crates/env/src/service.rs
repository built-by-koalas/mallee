//! Services: programs kept running in the environment, each with its pid and log under /run/mallee,
//! started again when they fail (or stop answering) as their `restart` says.

use crate::config::{Restart, Service};
use crate::shell_join;
use serde::Serialize;

const RUNTIME_DIR: &str = "/run/mallee";
const DEFAULT_GRACE: u32 = 60;
const HEALTH_STRIKES: u32 = 3;
const HEALTH_EVERY: u32 = 10;

/// How a service stands.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Status {
    pub id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub run: Vec<String>,
    pub running: bool,
    /// None when it has no health command, is not running, or its check did not complete
    #[serde(skip_serializing_if = "Option::is_none")]
    pub healthy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The gateway to this computer from inside a container.
const HOST_GATEWAY: &str = "host.containers.internal";

/// The service that forwards a port inside to the same port on this computer.
pub fn host_forward(port: u16) -> Service {
    Service {
        id: format!("host-{port}"),
        run: vec!["socat".into(), format!("TCP-LISTEN:{port},fork,reuseaddr,bind=127.0.0.1"), format!("TCP:{HOST_GATEWAY}:{port}")],
        autostart: true,
        ..Service::default()
    }
}

pub(crate) fn pid_file(id: &str) -> String {
    shell_join(&[format!("{RUNTIME_DIR}/{id}.pid")])
}

pub(crate) fn log_file(id: &str) -> String {
    shell_join(&[format!("{RUNTIME_DIR}/{id}.log")])
}

pub(crate) fn log_path(id: &str) -> String {
    format!("{RUNTIME_DIR}/{id}.log")
}

impl Service {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.is_empty() {
            return Err("service: id is required".into());
        }
        if self.run.is_empty() {
            return Err(format!("service {}: run is required", self.id));
        }
        if self.restart == Restart::OnUnhealthy && self.health.is_empty() {
            return Err(format!("service {}: restart = \"on-unhealthy\" needs a `health` command to judge by", self.id));
        }
        Ok(())
    }

    /// The shell script that runs it: its pid kept, its output logged, and, as `restart` says,
    /// started again.
    pub fn script(&self) -> String {
        let (pid, log, run) = (pid_file(&self.id), log_file(&self.id), shell_join(&self.run));
        if self.restart == Restart::Never {
            return format!("mkdir -p {RUNTIME_DIR} && echo $$ > {pid} && exec {run} >> {log} 2>&1");
        }
        let grace = if self.grace == 0 { DEFAULT_GRACE } else { self.grace };
        let watch = match self.restart {
            Restart::OnUnhealthy => format!(
                "started=$(date +%s); bad=0
  while kill -0 $child 2>/dev/null; do
    sleep {HEALTH_EVERY}
    [ $(( $(date +%s) - started )) -lt {grace} ] && continue
    if {health} >/dev/null 2>&1; then bad=0; else bad=$((bad+1)); fi
    if [ $bad -ge {HEALTH_STRIKES} ]; then echo \"mallee: not answering {HEALTH_STRIKES} times, restarting\" >> {log}; kill $child 2>/dev/null; break; fi
  done",
                health = shell_join(&self.health)
            ),
            _ => "while kill -0 $child 2>/dev/null; do sleep 1; done".into(),
        };
        format!(
            "mkdir -p {RUNTIME_DIR} && echo $$ > {pid}
trap 'kill $child 2>/dev/null; exit 0' TERM INT
while :; do
  {run} >> {log} 2>&1 &
  child=$!
  {watch}
  wait $child; code=$?
  [ $code -eq 0 ] && exit 0
  echo \"mallee: exited $code, restarting\" >> {log}
  sleep 2
done"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_restart_is_the_exec_form_and_ids_stay_literal() {
        let s = Service { id: "we b".into(), run: vec!["serve".into(), "it's".into()], ..Service::default() };
        assert_eq!(s.script(), "mkdir -p /run/mallee && echo $$ > '/run/mallee/we b.pid' && exec 'serve' 'it'\\''s' >> '/run/mallee/we b.log' 2>&1");
    }

    #[test]
    fn a_restarting_service_restarts_a_failing_command_and_lets_a_clean_exit_stop() {
        let dir = std::env::temp_dir().join(format!("mallee-env-restart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let count = dir.join("count");
        // fails twice, then exits cleanly: the loop runs it three times and stops
        let s = Service {
            id: "flaky".into(),
            run: vec!["sh".into(), "-c".into(), format!("echo x >> {0}; [ $(wc -l < {0}) -ge 3 ]", count.display())],
            restart: Restart::OnFailure,
            ..Service::default()
        };
        let script = s.script().replace(RUNTIME_DIR, &dir.to_string_lossy()).replace("sleep 2", "sleep 0");
        let out = std::process::Command::new("sh").args(["-c", &script]).output().unwrap();
        assert!(out.status.success());
        assert_eq!(std::fs::read_to_string(&count).unwrap().lines().count(), 3);
        let log = std::fs::read_to_string(dir.join("flaky.log")).unwrap();
        assert_eq!(log.matches("restarting").count(), 2, "{log}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn on_unhealthy_needs_a_health_command() {
        let s = Service { id: "w".into(), run: vec!["x".into()], restart: Restart::OnUnhealthy, ..Service::default() };
        assert!(s.validate().unwrap_err().contains("needs a `health` command"));
        assert_eq!(host_forward(5432).run, ["socat", "TCP-LISTEN:5432,fork,reuseaddr,bind=127.0.0.1", "TCP:host.containers.internal:5432"]);
    }
}
