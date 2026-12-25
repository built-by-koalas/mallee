//! Local policy for automatic work. A master switch at either scope wins.
use serde::Deserialize;
use std::path::Path;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Settings {
    enabled: Option<bool>,
    compact_reports: Option<bool>,
    local_reads: Option<bool>,
    sharing: Option<bool>,
    stable_context: Option<bool>,
    reuse: Option<bool>,
    overlap: Option<bool>,
    coordination: Option<bool>,
    routing: Option<bool>,
    proactive: Option<bool>,
    experiments: Option<bool>,
}

fn settings(path: &Path) -> Result<Settings, ()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Config { efficiency: Settings }
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str::<Config>(&text).map(|c| c.efficiency).map_err(|_| ()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(_) => Err(()),
    }
}

pub(crate) fn reports(project: Option<&Path>) -> (bool, &'static str) {
    policy(project, |s| s.compact_reports)
}

pub(crate) fn local_reads(project: &Path) -> bool {
    policy(Some(project), |s| s.local_reads).0
}

pub(crate) fn sharing(project: &Path) -> bool {
    policy(Some(project), |s| s.sharing).0
}

pub(crate) fn stable_context(project: &Path) -> bool {
    policy(Some(project), |s| s.stable_context).0
}

pub(crate) fn reuse(project: Option<&Path>) -> bool {
    policy(project, |s| s.reuse).0
}

pub(crate) fn overlap(project: Option<&Path>, coordinate: bool) -> bool {
    if coordinate { policy(project, |s| s.coordination).0 } else { policy(project, |s| s.overlap).0 }
}

pub(crate) fn routing(project: &Path) -> bool {
    policy(Some(project), |s| s.routing).0
}

pub(crate) fn proactive(project: &Path) -> bool {
    let (enabled, source) = policy(Some(project), |s| s.proactive);
    enabled && source != "default"
}

pub(crate) fn experiments(project: &Path) -> bool {
    let (enabled, source) = policy(Some(project), |s| s.experiments);
    enabled && source != "default"
}

fn policy(project: Option<&Path>, setting: fn(&Settings) -> Option<bool>) -> (bool, &'static str) {
    let Ok(global) = settings(&crate::config_file("config.toml")) else { return (false, "unreadable global settings") };
    let Ok(local) = project.map(|p| settings(&p.join("config.toml"))).transpose() else { return (false, "unreadable project settings") };
    resolve(global, local.unwrap_or_default(), setting)
}

fn resolve(global: Settings, local: Settings, setting: fn(&Settings) -> Option<bool>) -> (bool, &'static str) {
    if global.enabled == Some(false) { return (false, "global off switch"); }
    if local.enabled == Some(false) { return (false, "project off switch"); }
    if let Some(on) = setting(&local) { return (on, "project setting"); }
    if let Some(on) = setting(&global) { return (on, "global setting"); }
    (true, "default")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_overrides_defaults_but_cannot_enable_disabled_work() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let on = || Settings { enabled: Some(true), compact_reports: Some(true), ..Settings::default() };
        let resolve = |g, l| resolve(g, l, |s| s.compact_reports);
        std::fs::write(file.path(), "[efficiency]\ncompact_reports = false").unwrap();
        assert_eq!(resolve(settings(file.path()).unwrap(), on()), (true, "project setting"));
        std::fs::write(file.path(), "[efficiency]\nenabled = false").unwrap();
        assert!(!resolve(settings(file.path()).unwrap(), on()).0);
        assert!(!resolve(on(), settings(file.path()).unwrap()).0);
        std::fs::write(file.path(), "[efficiency]\nenabled = 'yes'").unwrap();
        assert!(settings(file.path()).is_err());
    }
}
