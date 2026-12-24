//! Only a project's explicit, quality-equivalent subscription choices can replace a default.
use mallee_threads::usage::{Limit, limits};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize)]
struct Policy { routes: BTreeMap<String, Route> }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    primary: String,
    independent: bool,
    quality: String,
    subscriptions: Vec<Candidate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Candidate { agent: String, model: String, quality: String }

pub(super) fn capacity(windows: &[Limit], model: &str, now: i64) -> Option<f64> {
    let mut remaining: Option<f64> = None;
    for w in windows.iter().filter(|w| w.account.is_empty() && w.holds_for(model)) {
        if !(0..=300).contains(&now.checked_sub(w.as_of)?) || w.resets_at? <= now { return None; }
        let used = if w.reached { 100.0 } else { w.used_percent? };
        if !(0.0..=100.0).contains(&used) { return None; }
        remaining = Some(remaining.unwrap_or(100.0).min(100.0 - used));
    }
    remaining
}

impl Route {
    fn select(&self, primary: &str, independent: bool, allowed: impl Fn(&str, &str) -> bool,
              read: impl Fn(&str) -> Vec<Limit>, now: i64) -> Option<&Candidate> {
        if self.primary != primary || independent != self.independent || self.quality.trim().is_empty()
            || !matches!(primary, "codex" | "claude") { return None; }
        let permitted = self.subscriptions.iter().filter(|c| c.quality == self.quality
            && matches!(c.agent.as_str(), "codex" | "claude") && c.agent != primary && !c.model.is_empty()
            && allowed(&c.agent, &c.model));
        // An unknown default or a model-specific refusal cannot justify moving an unpinned task.
        if capacity(&read(primary), "", now)? != 0.0 { return None; }
        permitted.filter_map(|c| {
            let free = capacity(&read(&c.agent), &c.model, now)?;
            (free > 0.0).then_some((c, free))
        }).max_by(|a,b| a.1.total_cmp(&b.1)).map(|(c,_)| c)
    }
}

pub(super) fn choose(dir: &Path, class: &str, primary: &str, independent: bool,
                     allowed: impl Fn(&str, &str) -> bool) -> Option<(String, String, &'static str)> {
    if !crate::efficiency::routing(dir) { return None; }
    let policy: Policy = toml::from_str(&std::fs::read_to_string(dir.join("config.toml")).ok()?).ok()?;
    let route = policy.routes.get(class)?;
    let c = route.select(primary, independent, |a,m| {
        let keys = if a == "claude" { ["ANTHROPIC_API_KEY", "ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN"] }
            else { ["OPENAI_API_KEY", "OPENAI_BASE_URL", "CODEX_API_KEY"] };
        keys.iter().all(|k| std::env::var_os(k).is_none()) && allowed(a,m)
    }, limits, super::now())?;
    Some((c.agent.clone(), c.model.clone(), "primary at limit, approved subscription has capacity"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(used: f64) -> Limit {
        Limit { name: "week".into(), used_percent: Some(used), reached: false, resets_at: Some(2000),
            as_of: 900, from: "fixture", models: vec![], account: String::new() }
    }

    #[test]
    fn require_current_capacity_in_every_applicable_window() {
        assert_eq!(capacity(&[window(12.0), window(80.0)], "", 1000), Some(20.0));
        for w in [Limit { as_of: 650, ..window(5.0) }, Limit { resets_at: None, ..window(5.0) },
            Limit { used_percent: None, ..window(5.0) }, Limit { as_of: 1050, ..window(5.0) }] {
            assert_eq!(capacity(&[window(0.0), w], "", 1000), None);
        }
    }

    #[test]
    fn project_must_approve_the_task_class() {
        let repo = tempfile::tempdir().unwrap();
        let config = repo.path().join("config.toml");
        let policy = r#"
            [routes.review]
            primary = "codex"
            independent = true
            quality = "high"
            subscriptions = [{agent="claude",model="opus",quality="high"}]
        "#;
        let select = |class| choose(repo.path(), class, "codex", true, |_,_| panic!("no provider selection"));
        assert!(select("review").is_none());
        std::fs::write(&config, policy).unwrap();
        assert!(select("fix").is_none());
        std::fs::write(&config, format!("[efficiency]\nrouting = false\n{policy}")).unwrap();
        assert!(!crate::efficiency::routing(repo.path()));
        assert!(select("review").is_none());
    }

    #[test]
    fn permission_and_quality_bound_the_route() {
        let mut route: Route = toml::from_str(r#"
            primary = "codex"
            independent = true
            quality = "review"
            subscriptions = [{agent="claude",model="opus",quality="review"}]
        "#).unwrap();
        let read = |a: &str| vec![window(if a == "codex" { 100.0 } else { 10.0 })];
        assert_eq!(route.select("codex", true, |_,_| true, read, 1000).unwrap().model, "opus");
        assert!(route.select("codex", false, |_,_| true, read, 1000).is_none());
        assert!(route.select("codex", true, |_,_| false, read, 1000).is_none());
        assert!(route.select("codex", true, |_,_| true, |_| vec![], 1000).is_none());
        assert!(route.select("codex", true, |_,_| true, read, 1400).is_none());
        assert!(route.select("codex", true, |_,_| true, |_| vec![window(20.0)], 1000).is_none());
        route.quality = "critical".into();
        assert!(route.select("codex", true, |_,_| true, read, 1000).is_none());
    }
}
