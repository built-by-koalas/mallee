//! Offline evaluation of ordinary ask tasks. Only the placement of verification text varies.
use super::discoveries::{original, render, supplement};
use crate::{efficiency, files};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize)]
pub(crate) struct Group<'a> {
    pub label: &'a str,
    pub agent: &'a str,
    pub model: &'a str,
    pub effort: &'a str,
    pub wired: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum ResultOf { Accepted, Failed, Diagnostics, Verification, Rework, Permission, Interrupted }

#[derive(Serialize, Deserialize)]
struct Observation {
    id: String,
    cohort: String,
    version: u8,
    baseline: String,
    strategy: String,
    bytes: usize,
    attempts: Vec<ResultOf>,
}

fn history(file: &Path) -> Result<Vec<Observation>, String> {
    let text = files::read(file)?;
    if text.is_empty() { return Ok(Vec::new()); }
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn save(file: &Path, rows: &[Observation]) -> Result<(), String> {
    files::write(file, &serde_json::to_string(rows).map_err(|e| e.to_string())?)
}

fn eligible(rows: &[Observation], cohort: &str, baseline: &str) -> bool {
    let mut clean = 0;
    for row in rows.iter().filter(|r| r.version == 1 && r.cohort == cohort && r.baseline == baseline) {
        if row.attempts != [ResultOf::Accepted] { return false; }
        if row.strategy == baseline { clean += 1; } else { clean = 0; }
    }
    clean >= 5
}

pub(crate) fn prepare(dir: &Path, folder: &str, task: &str, group: Group<'_>) -> Result<(String, Option<String>), String> {
    let task = original(task);
    let Some((stable, paths)) = supplement(folder, group.agent, task) else { return Ok((task.into(), None)); };
    let file = dir.join("evaluation/context.json");
    let _guard = files::turn(&file)?;
    let mut rows = history(&file)?;
    let cohort = crate::notes::hash(&serde_json::to_vec(&group).map_err(|e| e.to_string())?);
    let layout = |stable| if stable { "stable" } else { "task-first" };
    let baseline = layout(stable);
    let trial = efficiency::experiments(dir) && eligible(&rows, &cohort, baseline);
    let strategy = layout(stable != trial);
    let message = render(task, &paths, stable != trial);
    let id = format!("{}-{}", super::now(), rows.len() + 1);
    rows.push(Observation { id: id.clone(), cohort, version: 1, baseline: baseline.into(),
        strategy: strategy.into(), bytes: message.len(), attempts: vec![] });
    save(&file, &rows)?;
    Ok((message, Some(format!("Context v1 · {} · {strategy} · baseline {baseline} · mallee context outcome {id} RESULT…", group.label))))
}

pub(super) fn record(dir: &Path, id: &str, attempts: &[&str]) -> Result<(), String> {
    let file = dir.join("evaluation/context.json");
    let _guard = files::turn(&file)?;
    let mut rows = history(&file)?;
    let row = rows.iter_mut().find(|r| r.id == id).ok_or("Unknown context observation")?;
    let results: Vec<ResultOf> = serde_json::from_value(serde_json::json!(attempts))
        .map_err(|_| "Use accepted, failed, diagnostics, verification, rework, permission or interrupted")?;
    if results.is_empty() || !results.starts_with(&row.attempts) { return Err("Include each prior attempt in order".into()); }
    row.attempts = results;
    save(&file, &rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_or_regressed_attempts_keep_the_baseline() {
        let mut rows: Vec<_> = (0..5).map(|i| Observation { id: i.to_string(), cohort: "a".into(), version: 1,
            baseline: "stable".into(), strategy: "stable".into(), bytes: 120, attempts: vec![ResultOf::Accepted] }).collect();
        assert!(!eligible(&rows[..4], "a", "stable"));
        assert!(!eligible(&rows, "b", "stable"));
        assert!(!eligible(&rows, "a", "task-first"));
        assert!(eligible(&rows, "a", "stable"));
        for regression in [ResultOf::Diagnostics, ResultOf::Permission, ResultOf::Verification, ResultOf::Rework, ResultOf::Failed] {
            rows[0].attempts = vec![regression, ResultOf::Accepted];
            assert!(!eligible(&rows, "a", "stable"));
        }
        rows[0].attempts.clear();
        assert!(!eligible(&rows, "a", "stable"));
    }
}
