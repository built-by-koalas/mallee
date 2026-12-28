//! The agents, and how each is started: with its model and effort as its own
//! command line takes them (as mallee's agent table had it), and switched while
//! it runs by what is typed into it, or, for one that takes a model only as it
//! starts, started again on its conversation.

use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// One of an agent's models: its id, as the agent takes it, and what to call it.
/// Fields the agent didn't report are empty/None and omitted from JSON.
#[derive(Deserialize, Serialize, Default, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct Model {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub efforts: Option<Vec<String>>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub effort: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about_from: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about_on: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub retires: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub default: bool,
}

/// An agent, with what it can be started with.
#[derive(Deserialize, Serialize, Default, Debug, Clone)]
#[serde(default)]
pub struct AgentInfo {
    pub name: String,
    pub models: Vec<Model>,
    pub efforts: Vec<String>,
    pub model: String,
    pub installed: bool,
}

fn models(pairs: &[(&str, &str)]) -> Vec<Model> {
    pairs.iter().map(|(id, label)| Model { id: id.to_string(), label: label.to_string(), ..Model::default() }).collect()
}

fn installed(program: &str) -> bool {
    found(program).unwrap_or(false)
}

/// Whether a program is there: found, not (`command -v` says 1, a shell 127), or what went wrong
/// asking (the prefix before it failing: ssh's 255).
pub fn found(program: &str) -> Result<bool, String> {
    let out = crate::at::command(Command::new("sh").args(["-c", &format!("command -v {program}")])).output().map_err(|e| format!("sh: {e}"))?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1 | 127) => Ok(false),
        _ => Err(Some(String::from_utf8_lossy(&out.stderr).trim().to_string()).filter(|e| !e.is_empty()).unwrap_or_else(|| format!("looking for {program}: {}", out.status))),
    }
}

/// A model list an agent gives itself (`opencode models`, `agy models`, `pi --list-models`), kept for an hour.
pub fn asked(program: &str) -> Vec<Model> {
    ask_models(program, None)
}

fn ask_models(program: &str, retry: Option<mallee_threads::opencode::Discovery>) -> Vec<Model> {
    static KEPT: Mutex<Vec<(String, Instant, Vec<Model>)>> = Mutex::new(Vec::new());
    if let Some((_, at, m)) = KEPT.lock().unwrap().iter().find(|(p, ..)| p == program)
        && at.elapsed() < Duration::from_secs(3600) {
            return m.clone();
        }
    // kept a day on disk too, on this machine (agy and grok take a second to list them); not
    // locked while the agent lists them, so several agents are asked side by side
    let here = crate::at::At::now().prefix.is_empty();
    let file = cache_dir().join(format!("models-{program}.json"));
    let fresh = |f: &std::path::Path| f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(86400));
    let cached = || if here && fresh(&file) { std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Vec<Model>>(&b).ok()) } else { None };
    let list = if let Some(list) = cached() { list } else {
        let discovery = if here && program == "opencode" {
            let Some(lock) = retry.or_else(mallee_threads::opencode::Discovery::models) else { return Vec::new() };
            if let Some(list) = cached() { return list; }
            Some(lock)
        } else { None };
        let pi = program == "pi";
        let output = if let Some(lock) = &discovery {
            lock.list_models()
        } else {
            crate::at::command(Command::new(program).arg(if pi { "--list-models" } else { "models" }))
                .output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        };
        let mut list: Vec<Model> = output.unwrap_or_default().lines().filter_map(if pi { pi_line } else { model_line }).collect();
        if list.is_empty() && let Some(lock) = discovery {
            lock.failed();
            return list; // don't keep a failure for an hour
        }
        // If grok puts `*` on every line, none of them uniquely marks the default.
        if program == "grok" && list.iter().filter(|m| m.default).count() > 1 {
            for m in &mut list {
                m.default = false;
            }
        }
        if here && !list.is_empty() {
            let _ = std::fs::create_dir_all(cache_dir()).and_then(|_| std::fs::write(&file, serde_json::to_vec(&list).unwrap_or_default()));
        }
        list
    };
    let mut kept = KEPT.lock().unwrap();
    kept.retain(|(p, ..)| p != program);
    kept.push((program.to_string(), Instant::now(), list.clone()));
    list
}

/// mallee-driver's cache folder: `$XDG_CACHE_HOME/mallee/driver`, else `~/.cache/mallee/driver`.
fn cache_dir() -> std::path::PathBuf {
    xdg_cache_dir().join("mallee").join("driver")
}

fn xdg_cache_dir() -> std::path::PathBuf {
    std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()).map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"))
}

/// YYYY-MM-DD in UTC from seconds since the Unix epoch.
fn date_of(secs: i64) -> String {
    let z = secs.div_euclid(86400) + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Parses a human context column from `pi --list-models` (`1.0M`, `200K`, `128000`).
fn parse_context(text: &str) -> Option<u64> {
    let t = text.trim();
    if t.is_empty() || t == "-" {
        return None;
    }
    let (num, scale) = match t.as_bytes().last().copied() {
        Some(b'M' | b'm') => (&t[..t.len() - 1], 1_000_000.0),
        Some(b'K' | b'k') => (&t[..t.len() - 1], 1_000.0),
        _ => (t, 1.0),
    };
    let n: f64 = num.parse().ok()?;
    if !n.is_finite() || n <= 0.0 {
        return None;
    }
    let scaled = (n * scale).round() as u64;
    (scaled > 0).then_some(scaled)
}

/// A line of `pi --list-models`, a table: its provider and model, each model as pi takes it
/// (`provider/model`), plus its context size when the column gives one.
fn pi_line(line: &str) -> Option<Model> {
    let mut w = line.split_whitespace();
    let (provider, model) = (w.next()?, w.next()?);
    if provider == "provider" {
        return None;
    }
    let context = w.next().and_then(parse_context);
    Some(Model { id: format!("{provider}/{model}"), label: model.to_string(), context, ..Model::default() })
}

/// A line of `<agent> models`: an id, then a label after a tab (agy), or the id alone (opencode).
/// A leading `*` (as grok prints it) marks the agent's default model.
fn model_line(line: &str) -> Option<Model> {
    // (grok lists each as "* id (label)")
    let trimmed = line.trim();
    let default = trimmed.starts_with("* ") || trimmed.starts_with("*\t");
    let line = trimmed.trim_start_matches(['*', '-']).trim();
    let line = match line.split_once(" (") {
        Some((id, label)) if !id.contains(' ') && label.ends_with(')') => &format!("{id}\t{}", label.trim_end_matches(')')),
        _ => line,
    };
    let (id, label) = line.trim().split_once('\t').map_or((line.trim(), ""), |(i, l)| (i.trim(), l.trim()));
    if id.is_empty() || id.contains(' ') {
        return None;
    }
    let label = if label.is_empty() { id.rsplit('/').next().unwrap_or(id) } else { label };
    Some(Model { id: id.to_string(), label: label.to_string(), default, ..Model::default() })
}

/// Adds descriptions and context windows from opencode's cached `models.json` where `provider/model`
/// matches exactly. Uses the cache file's date (`on`) as `about_on`.
fn enrich_from_opencode(models: &mut [Model], bytes: &[u8], on: &str) {
    #[derive(Deserialize)]
    struct Provider {
        #[serde(default)]
        models: std::collections::HashMap<String, Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        #[serde(default)]
        description: String,
        #[serde(default)]
        limit: Limit,
    }
    #[derive(Deserialize, Default)]
    struct Limit {
        #[serde(default)]
        context: Option<u64>,
    }
    let Ok(providers) = serde_json::from_slice::<std::collections::HashMap<String, Provider>>(bytes) else {
        return;
    };
    let mut by_id: std::collections::HashMap<String, Entry> = std::collections::HashMap::new();
    for (provider, info) in providers {
        for (model_id, entry) in info.models {
            by_id.insert(format!("{provider}/{model_id}"), entry);
        }
    }
    for m in models {
        let Some(entry) = by_id.get(&m.id) else { continue };
        if m.about.is_empty() && !entry.description.is_empty() {
            m.about = entry.description.clone();
            m.about_from = "opencode".to_string();
            if !on.is_empty() {
                m.about_on = on.to_string();
            }
        }
        if m.context.is_none() {
            m.context = entry.limit.context.filter(|n| *n > 0);
        }
    }
}

fn enrich_opencode_cache(models: &mut [Model]) {
    if !crate::at::At::now().prefix.is_empty() || models.is_empty() {
        return;
    }
    let file = xdg_cache_dir().join("opencode").join("models.json");
    let Ok(bytes) = std::fs::read(&file) else { return };
    let on = file
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| date_of(d.as_secs() as i64))
        .unwrap_or_default();
    enrich_from_opencode(models, &bytes, &on);
}

/// codex's own list, as it last fetched it (`$CODEX_HOME/models_cache.json`): the ones its picker
/// shows, in its order. None when codex has not fetched one yet.
fn codex_models() -> Option<Vec<Model>> {
    let home = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()).map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".codex"));
    codex_cache_models(&std::fs::read(home.join("models_cache.json")).ok()?)
}

fn codex_cache_models(bytes: &[u8]) -> Option<Vec<Model>> {
    #[derive(serde::Deserialize)]
    struct Cache {
        #[serde(default)]
        fetched_at: String,
        models: Vec<Entry>,
    }
    #[derive(serde::Deserialize)]
    struct EffortEntry {
        effort: String,
    }
    #[derive(serde::Deserialize)]
    struct Upgrade {
        #[serde(default)]
        retirement_at: String,
    }
    #[derive(serde::Deserialize)]
    struct Entry {
        slug: String,
        display_name: String,
        visibility: String,
        priority: i64,
        #[serde(default)]
        description: String,
        #[serde(default)]
        default_reasoning_level: String,
        #[serde(default)]
        supported_reasoning_levels: Vec<EffortEntry>,
        #[serde(default)]
        context_window: Option<u64>,
        #[serde(default)]
        upgrade: Option<Upgrade>,
    }
    let cache: Cache = serde_json::from_slice(bytes).ok()?;
    let on = cache
        .fetched_at
        .get(..10)
        .filter(|d| d.as_bytes()[4] == b'-' && d.as_bytes()[7] == b'-')
        .unwrap_or("");
    let mut listed: Vec<Entry> = cache.models.into_iter().filter(|m| m.visibility == "list").collect();
    listed.sort_by_key(|m| m.priority);
    (!listed.is_empty()).then(|| {
        listed
            .into_iter()
            .map(|m| {
                let has_about = !m.description.is_empty();
                let efforts: Vec<String> = m.supported_reasoning_levels.into_iter().map(|e| e.effort).filter(|e| !e.is_empty()).collect();
                Model {
                    id: m.slug,
                    label: m.display_name,
                    efforts: (!efforts.is_empty()).then_some(efforts),
                    effort: m.default_reasoning_level,
                    about: m.description,
                    about_from: if has_about { "codex".to_string() } else { String::new() },
                    about_on: if has_about { on.to_string() } else { String::new() },
                    context: m.context_window.filter(|n| *n > 0),
                    retires: m.upgrade.map(|u| u.retirement_at).unwrap_or_default(),
                    default: false,
                }
            })
            .collect()
    })
}

/// One agent's models: claude's and codex's as known here, the others' as they say.
pub fn models_for(agent: &str) -> Vec<Model> {
    match agent {
        "claude" => models(&[("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku"), ("fable", "Fable")]),
        "codex" => codex_models().unwrap_or_else(|| models(&[("gpt-6-luna", "GPT-6 Luna"), ("gpt-5.6-terra", "GPT-5.6 Terra"), ("gpt-5.6-luna", "GPT-5.6 Luna")])),
        // pi's own list: every provider signed in to (google's, openai-codex's, kimi's…)
        "opencode" | "pi" if installed(agent) => {
            let mut list = asked(agent);
            enrich_opencode_cache(&mut list);
            list
        }
        "agy" | "grok" if installed(agent) => asked(agent),
        _ => vec![],
    }
}

/// The agents this drives, by the name each is run by.
pub const AGENTS: &[&str] = &["claude", "codex", "pi", "opencode", "agy", "grok"];

/// Every agent, with what it can be started with; one that could not be looked for is not
/// installed.
pub fn all() -> Vec<AgentInfo> {
    listed(|name| Ok(installed(name)), models_for).unwrap_or_default()
}

/// Retry a failed OpenCode lookup on the caller's worker, keeping the reservation until the cache is ready.
pub fn requested(retry: Option<mallee_threads::opencode::Discovery>) -> Vec<AgentInfo> {
    if let Some(lock) = retry && installed("opencode") {
        ask_models("opencode", Some(lock));
    }
    all()
}

/// Report usable defaults first, then replace the catalog as each installed provider responds.
/// A slow model command must not hold up the other agents or authorize an expired cache entry.
pub fn discover(mut report: impl FnMut(Vec<AgentInfo>)) {
    let mut list = listed(|name| Ok(installed(name)), |name| match name {
        "claude" | "codex" => models_for(name),
        _ => Vec::new(),
    }).unwrap_or_default();
    report(list.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    for (index, agent) in list.iter().enumerate().filter(|(_, a)| a.installed && a.models.is_empty()) {
        let (tx, name) = (tx.clone(), agent.name.clone());
        std::thread::spawn(move || { let _ = tx.send((index, models_for(&name))); });
    }
    drop(tx);
    for (index, models) in rx {
        if models.is_empty() { continue; }
        list[index].models = models;
        report(list.clone());
    }
}

/// Every agent at once, none asked: the models known without running one (claude's, codex's, pi's,
/// and those kept on disk from the last asking here, however old), each taken for installed. `all`
/// says what is so, a second or more later.
pub fn known() -> Vec<AgentInfo> {
    listed(|_| Ok(true), |agent| match agent {
        "opencode" | "agy" | "grok" | "pi" => std::fs::read(cache_dir().join(format!("models-{agent}.json"))).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
        _ => models_for(agent),
    })
    .unwrap_or_default()
}

fn listed(found: impl Fn(&str) -> Result<bool, String> + Sync, models: impl Fn(&str) -> Vec<Model> + Sync) -> Result<Vec<AgentInfo>, String> {
    let efforts = |e: &[&str]| e.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let five = ["low", "medium", "high", "xhigh", "max"];
    let info = |name: &str, efforts: Vec<String>| -> Result<AgentInfo, String> {
        let installed = found(name)?;
        let list = models(name);
        let model = list.iter().find(|m| m.default).map(|m| m.id.clone()).unwrap_or_default();
        Ok(AgentInfo { name: name.into(), models: list, efforts, model, installed })
    };
    let all = [
        ("claude", efforts(&five)),
        ("codex", efforts(&five)),
        ("pi", efforts(&["off", "minimal", "low", "medium", "high", "xhigh", "max"])),
        ("opencode", vec![]),
        ("agy", efforts(&five)),
        ("grok", efforts(&["low", "medium", "high"])),
    ];
    // side by side: agy and grok each take a second to list their models
    std::thread::scope(|s| {
        let asked: Vec<_> = all.into_iter().map(|(name, e)| s.spawn(move || info(name, e))).collect();
        asked.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("an agent's lookup panicked".into()))).collect()
    })
}

/// Levenshtein edit distance (in characters) for suggesting close model ids.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for (i, &ac) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in b.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(curr[j] + 1);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

/// Whether a model name is safe to pass to an agent: rejects a leading `-`, whitespace, or any
/// control character (even when the agent's model list is unavailable).
pub fn valid_model_name(name: &str) -> Result<(), String> {
    if name.starts_with('-') || name.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("a model name cannot start with - or contain spaces or control characters.".to_string());
    }
    Ok(())
}

/// Splits an optional context/thinking suffix that should be preserved after resolution:
/// claude's `opus[1m]` -> `("opus", "[1m]")`, pi's `provider/id:high` -> `("provider/id", ":high")`.
pub fn split_model_suffix<'a>(agent: &str, name: &'a str) -> (&'a str, &'a str) {
    if agent == "claude"
        && name.ends_with(']')
        && let Some(at) = name.rfind('[')
        && at > 0
    {
        return (&name[..at], &name[at..]);
    }
    if agent == "pi"
        && let Some(at) = name.rfind(':')
        && at > 0
        && matches!(&name[at + 1..], "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max")
    {
        return (&name[..at], &name[at..]);
    }
    (name, "")
}

/// Canonical effort order for agy split models.
pub const AGY_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Splits an agy model id like `"gemini-4-carbon-high"` into `("gemini-4-carbon", "high")`.
pub fn split_agy_effort(id: &str) -> Option<(&str, &str)> {
    let (base, eff) = id.rsplit_once('-')?;
    (!base.is_empty() && AGY_EFFORTS.contains(&eff)).then_some((base, eff))
}

/// Removes a trailing `" (High)"`-style effort suffix from an agy model label when it matches `effort`.
pub fn strip_label_effort(label: &str, effort: &str) -> String {
    if effort.is_empty() {
        return label.to_string();
    }
    let suffix = format!(" ({})", effort.to_lowercase());
    if label.len() >= suffix.len() && label.to_lowercase().ends_with(&suffix) {
        label[..label.len() - suffix.len()].trim_end().to_string()
    } else {
        label.to_string()
    }
}

/// Groups raw agy models (`<name>-low`, `<name>-high`) into one `<name>` entry with
/// `efforts: Some(ordered)`. Models without an effort suffix stay as they are with `efforts: Some([])`.
pub fn group_agy_models(raw: &[Model]) -> Vec<Model> {
    let mut out: Vec<Model> = Vec::new();
    for m in raw {
        match split_agy_effort(&m.id) {
            Some((base, eff)) => {
                if let Some(existing) = out.iter_mut().find(|e| e.id == base) {
                    let effs = existing.efforts.get_or_insert_with(Vec::new);
                    if !effs.iter().any(|x| x == eff) {
                        effs.push(eff.to_string());
                        effs.sort_by_key(|x| AGY_EFFORTS.iter().position(|k| *k == x.as_str()).unwrap_or(usize::MAX));
                    }
                    existing.default |= m.default;
                } else {
                    let mut grouped = m.clone();
                    grouped.id = base.to_string();
                    grouped.label = strip_label_effort(&m.label, eff);
                    grouped.efforts = Some(vec![eff.to_string()]);
                    out.push(grouped);
                }
            }
            None => {
                let mut single = m.clone();
                single.efforts = Some(Vec::new());
                out.push(single);
            }
        }
    }
    out
}

/// Puts `(model, effort)` back together into the id the agent actually takes.
/// For agy, combines `<name>` + `<effort>` only into an id present in `raw`.
/// For other agents, returns `model` unchanged.
pub fn id_for_in(agent: &str, model: &str, effort: &str, raw: &[Model]) -> Result<String, String> {
    if agent != "agy" || model.is_empty() || raw.is_empty() {
        return Ok(model.to_string());
    }
    if raw.iter().any(|m| m.id == model) {
        return Ok(model.to_string());
    }
    if !effort.is_empty() {
        let candidate = format!("{model}-{effort}");
        if raw.iter().any(|m| m.id == candidate) {
            return Ok(candidate);
        }
        let avail: Vec<&str> = AGY_EFFORTS
            .iter()
            .copied()
            .filter(|e| raw.iter().any(|m| m.id == format!("{model}-{e}")))
            .collect();
        if avail.is_empty() {
            return Err(format!("agy has no model \"{model}\"."));
        }
        return Err(format!("agy has no model \"{candidate}\". Efforts for {model}: {}.", avail.join(", ")));
    }
    let avail: Vec<&str> = AGY_EFFORTS
        .iter()
        .copied()
        .filter(|e| raw.iter().any(|m| m.id == format!("{model}-{e}")))
        .collect();
    match avail.as_slice() {
        [only] => Ok(format!("{model}-{only}")),
        many if many.len() > 1 => Err(format!("Name an effort for {model}: {}.", many.join(", "))),
        _ => Err(format!("agy has no model \"{model}\".")),
    }
}

/// Combines `(agent, model, effort)` into the id the agent lists (`models_for`).
pub fn id_for(agent: &str, model: &str, effort: &str) -> Result<String, String> {
    if agent != "agy" || model.is_empty() {
        return Ok(model.to_string());
    }
    id_for_in(agent, model, effort, &models_for(agent))
}

/// Resolves `name` against `list`. Returns `(model_id, label, checked)` where `checked` is false
/// when the name was allowed without being in `list` (claude full names like `claude-opus-5-6`, or
/// an empty list when the agent couldn't be queried).
pub fn resolve_in_list_with_label(agent: &str, name: &str, list: &[Model]) -> Result<(String, String, bool), String> {
    if name.is_empty() {
        return Ok((String::new(), String::new(), true));
    }
    valid_model_name(name)?;
    let (base, suffix) = split_model_suffix(agent, name);
    if base.is_empty() {
        return Err(format!("{agent} has no model \"{name}\"."));
    }
    if list.is_empty() {
        return Ok((name.to_string(), String::new(), false));
    }
    if let Some(m) = list.iter().find(|m| m.id == base) {
        return Ok((format!("{}{suffix}", m.id), m.label.clone(), true));
    }
    // claude's `best` and `opusplan` aliases aren't listed as separate model ids; keep them for rule checking.
    if agent == "claude" && (base.eq_ignore_ascii_case("best") || base.eq_ignore_ascii_case("opusplan")) {
        return Ok((name.to_string(), String::new(), false));
    }
    // agy base name (without effort suffix) matches a family of `<name>-<effort>` entries.
    if agent == "agy"
        && let Some((first, eff)) = list.iter().find_map(|m| split_agy_effort(&m.id).filter(|(b, _)| *b == base).map(|(_, e)| (m, e)))
    {
        return Ok((base.to_string(), strip_label_effort(&first.label, eff), true));
    }
    let n = base.to_lowercase();
    let matches: Vec<&Model> = list
        .iter()
        .filter(|m| m.id.to_lowercase().contains(&n) || m.label.to_lowercase().contains(&n))
        .collect();
    match matches.as_slice() {
        [one] => return Ok((format!("{}{suffix}", one.id), one.label.clone(), true)),
        many if many.len() > 1 => {
            if agent == "agy" {
                let first_base = split_agy_effort(&many[0].id);
                if let Some((base, eff)) = first_base
                    && many.iter().all(|m| split_agy_effort(&m.id).is_some_and(|(b, _)| b == base))
                {
                    return Ok((base.to_string(), strip_label_effort(&many[0].label, eff), true));
                }
            }
            let ids: Vec<&str> = many.iter().map(|m| m.id.as_str()).collect();
            return Err(format!("\"{name}\" is several of {agent}'s: {}. Name one.", ids.join(", ")));
        }
        _ => {}
    }
    // claude's full names (such as claude-opus-5-6) aren't in mallee's short list.
    if agent == "claude" && n.starts_with("claude-") {
        return Ok((name.to_string(), String::new(), false));
    }
    let max_dist = (n.chars().count() / 2).clamp(2, 4);
    let mut near: Vec<(usize, usize, &str)> = list
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let d = edit_distance(&n, &m.id.to_lowercase());
            (d <= max_dist).then_some((d, i, m.id.as_str()))
        })
        .collect();
    near.sort_by_key(|(d, i, _)| (*d, *i));
    let near: Vec<&str> = near.into_iter().take(3).map(|(_, _, id)| id).collect();
    if near.is_empty() {
        Err(format!("{agent} has no model \"{name}\"."))
    } else {
        Err(format!("{agent} has no model \"{name}\". Near: {}.", near.join(", ")))
    }
}

/// Resolves `name` against `list`. Returns `(model_id, unchecked)` where `unchecked` is true when
/// the name was allowed without being in `list`.
#[cfg(test)]
fn resolve_in_list(agent: &str, name: &str, list: &[Model]) -> Result<(String, bool), String> {
    resolve_in_list_with_label(agent, name, list).map(|(id, _, checked)| (id, !checked))
}

/// opencode's full interface on a model, as an agent (plan, build): it takes
/// no flag for either, so they go in as its config, and it runs on a server of
/// its own (the shared one keeps the global config). `argv` is opencode's own
/// line (opencode, its session), or one this made before.
pub fn opencode_as(argv: Vec<String>, model: &str, agent: &str) -> Vec<String> {
    let rest: Vec<String> = argv
        .into_iter()
        .skip_while(|w| w == "env" || w.starts_with("OPENCODE_CONFIG_CONTENT=") || w == "opencode")
        .filter(|w| w != "--standalone" && w != "mini")
        .collect();
    let mut config = serde_json::Map::new();
    if !model.is_empty() {
        config.insert("model".into(), model.into());
    }
    if !agent.is_empty() {
        config.insert("default_agent".into(), agent.into());
    }
    let mut out: Vec<String> = Vec::new();
    if !config.is_empty() {
        out = vec!["env".into(), format!("OPENCODE_CONFIG_CONTENT={}", serde_json::Value::Object(config)), "opencode".into(), "--standalone".into()];
    } else {
        out.push("opencode".into());
    }
    out.extend(rest);
    out
}

pub use crate::commands::{asks, held_to, helper_mode, in_shown_mode, may, mode_flags, opencode_ask_allowed, with_mode};

/// The command line that starts an agent on a model and an effort; `then`
/// is what it goes on with (a conversation taken up), put before them.
pub fn argv(agent: &str, model: &str, effort: &str, then: &[String]) -> Vec<String> {
    let mut a: Vec<String> = if then.is_empty() { vec![agent.to_string()] } else { then.to_vec() };
    let m = !model.is_empty();
    let e = !effort.is_empty();
    match agent {
        "claude" | "pi" | "agy" => {
            if m {
                a.extend(["--model".into(), model.into()]);
            }
            if e {
                a.extend([if agent == "pi" { "--thinking" } else { "--effort" }.into(), effort.into()]);
            }
        }
        "grok" => {
            if m {
                a.extend(["--model".into(), model.into()]);
            }
            if e {
                a.extend(["--reasoning-effort".into(), effort.into()]);
            }
        }
        "codex" => {
            // its shared background server can fail to come up, and codex with it
            a.push("--no-daemon".into());
            if m {
                a.extend(["-m".into(), model.into()]);
            }
            if e {
                a.extend(["-c".into(), format!("model_reasoning_effort={effort}")]);
            }
        }
        "opencode" => a = opencode_as(a, model, ""),
        _ => {}
    }
    a
}

/// How this agent switches models: `"typed"` in place, or `"restart"` on its conversation.
pub fn switches(agent: &str) -> &'static str {
    if matches!(agent, "claude" | "codex" | "pi") { "typed" } else { "restart" }
}

/// What is typed into a running agent to switch it; None for one that takes
/// a model only as it starts (opencode, agy): it is started again on its conversation.
/// `model` "": the effort alone, and the model stays the one it is on.
pub fn typed_switch(agent: &str, model: &str, effort: &str) -> Option<Vec<String>> {
    match agent {
        "claude" | "pi" => {
            let mut l = vec![];
            if !model.is_empty() {
                // Claude saves a named /model as the user default. Its picker has a session-only key.
                l.push(if agent == "claude" { "/model".into() } else { format!("/model {model}") });
            }
            if !effort.is_empty() {
                l.push(format!("{} {effort}", if agent == "pi" { "/thinking" } else { "/effort" }));
            }
            Some(l)
        }
        // (without a model it stays on the one it is on, since codex takes these at all: openai/codex#54378)
        "codex" => {
            let mut l = "/model".to_string();
            if !model.is_empty() {
                l += &format!(" {model}");
            }
            if !effort.is_empty() {
                l += &format!(" --reasoning={effort}");
            }
            Some(vec![l])
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_at_once_with_the_models_kept() {
        let dir = std::env::temp_dir().join(format!("mallee-driver-known-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("mallee").join("driver")).unwrap();
        std::fs::write(dir.join("mallee/driver/models-agy.json"), r#"[{"id":"gemini-4-neon-high","label":"Neon"}]"#).unwrap();
        // SAFETY: the only test reading XDG_CACHE_HOME
        unsafe { std::env::set_var("XDG_CACHE_HOME", &dir) };
        let all = known();
        unsafe { std::env::remove_var("XDG_CACHE_HOME") };
        let models = |a: &str| all.iter().find(|i| i.name == a).map(|i| i.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>()).unwrap_or_default();
        assert_eq!(all.len(), AGENTS.len());
        assert!(models("claude").contains(&"opus".to_string()));
        assert_eq!(models("agy"), ["gemini-4-neon-high"]);
        assert!(models("grok").is_empty());
    }

    #[test]
    fn an_agent_started_again_keeps_the_mode_its_screen_shows() {
        let again = |agent: &str, shown: &str, started: &str| in_shown_mode(agent, shown, started, "m", argv(agent, "m", "", &[])).join(" ");
        for (agent, shown, says) in [
            ("agy", "auto", "--mode auto"), ("agy", "plan", "--mode plan"), ("agy", "accept edits", "--mode accept-edits"),
            ("agy", "ask", r#""toolPermission":"request-review""#),
            ("grok", "auto-review", "--permission-mode auto"), ("grok", "always-approve", "--always-approve"),
            ("grok", "default", "--permission-mode default"), ("grok", "plan", "--permission-mode plan"), ("grok", "ask", "--permission-mode plan"),
            ("opencode", "plan", r#""default_agent":"plan""#),
            // not known: one that asks
            ("agy", "", r#""toolPermission":"request-review""#), ("grok", "", "--permission-mode default"),
        ] { assert!(again(agent, shown, "").contains(says), "{agent} {shown}: {}", again(agent, shown, "")); }
        // each mode a screen can show is one of those above
        for agent in ["agy", "grok"] {
            for (shown, _) in crate::live::modes(agent) { assert_ne!(again(agent, shown, ""), argv(agent, "m", "", &[]).join(" "), "{agent} {shown}"); }
        }
        // opencode's screen says Build whether it asks or not
        assert!(!again("opencode", "build", "").contains("policies"));
        assert!(again("opencode", "build", "ask").contains(r#""resource":"shell:*""#));
        assert!(again("opencode", "build", "auto").ends_with("--auto"));
        let both = again("opencode", "plan", "ask");
        assert!(both.contains(r#""default_agent":"plan""#) && both.contains(r#""resource":"edit:*""#), "{both}");
    }

    #[test]
    fn who_takes_over_may_do_no_more_than_the_one_before() {
        for (agent, shown, started, can) in [
            ("claude", "manual", "", "ask"), ("claude", "auto", "", "auto"), ("claude", "accept edits", "", "edits"), ("claude", "", "", "ask"),
            ("codex", "", "", "ask"), ("codex", "", "auto", "auto"), ("agy", "ask", "", "ask"), ("agy", "plan", "", "plan"),
            ("opencode", "build", "ask", "ask"), ("opencode", "build", "", ""), ("opencode", "plan", "", "plan"),
            ("grok", "default", "", "ask"), ("grok", "auto-review", "", "auto"), ("grok", "always-approve", "", ""), ("pi", "high", "", ""),
        ] { assert_eq!(may(agent, shown, started), can, "{agent} {shown} {started}"); }
        let line = |agent: &str, can: &'static str| held_to(agent, can, "", argv(agent, "", "", &[])).0.join(" ");
        for (agent, asks) in [("claude", "--permission-mode manual"), ("codex", "-a on-request -s read-only"), ("agy", "request-review"),
            ("grok", "--permission-mode default"), ("opencode", r#""resource":"shell:*""#)] {
            assert!(line(agent, "ask").contains(asks), "{}", line(agent, "ask"));
            // nothing held the one before: as the agent starts by itself
            assert_eq!(line(agent, ""), argv(agent, "", "", &[]).join(" "));
        }
        for (agent, can, says) in [
            ("claude", "auto", "--permission-mode auto"), ("claude", "edits", "acceptEdits"), ("claude", "plan", "--permission-mode plan"),
            ("codex", "auto", "--approve-for-me"), ("codex", "edits", "-s read-only"), ("codex", "plan", "-s read-only"),
            ("agy", "auto", "--mode auto"), ("agy", "edits", "--mode accept-edits"), ("agy", "plan", "--mode plan"),
            // never the one that approves all
            ("grok", "auto", "--permission-mode auto"), ("grok", "edits", "--permission-mode default"), ("grok", "plan", "--permission-mode plan"),
            ("opencode", "auto", "policies"), ("opencode", "edits", "policies"), ("opencode", "plan", r#""default_agent":"plan""#),
        ] { assert!(line(agent, can).contains(says), "{agent} {can}: {}", line(agent, can)); }
        // it says what it was started in, not what the one before might do: opencode from an agent in auto asks, and still
        // does when it starts again, or hands over in turn
        let (_, label) = held_to("opencode", "auto", "", argv("opencode", "", "", &[]));
        let again = in_shown_mode("opencode", "build", label, "m", argv("opencode", "m", "", &[])).join(" ");
        assert!(again.contains("policies") && !again.contains("--auto"), "{again}");
        assert_eq!(may("opencode", "build", label), "ask");
        for (agent, can, label) in [("opencode", "plan", "ask"), ("codex", "edits", "ask"), ("codex", "plan", "ask"), ("codex", "auto", "auto"),
            ("grok", "edits", "ask"), ("grok", "auto", "auto"), ("agy", "edits", "edits"), ("claude", "plan", "plan"), ("pi", "ask", ""), ("claude", "", "")] {
            assert_eq!(held_to(agent, can, "", argv(agent, "", "", &[])).1, label, "{agent} {can}");
        }
        for (agent, can, helper) in [("grok", "auto", "ask"), ("agy", "edits", "ask"), ("agy", "auto", ""), ("claude", "edits", "edits"), ("codex", "auto", "auto"), ("pi", "", "")] {
            assert_eq!(helper_mode(agent, can), helper, "{agent} {can}");
        }
    }

    #[test]
    fn model_metadata_from_each_agent() {
        let cache = br#"{
            "fetched_at": "2026-12-22T21:05:00Z",
            "models": [
                {
                    "slug": "gpt-6.2-sol",
                    "display_name": "GPT-6.2-Sol",
                    "visibility": "list",
                    "priority": 1,
                    "description": "Fast, go-to model for shop work.",
                    "default_reasoning_level": "low",
                    "supported_reasoning_levels": [{"effort": "low"}, {"effort": "high"}],
                    "context_window": 500000,
                    "upgrade": {"retirement_at": "2026-12-23T20:00:00Z"}
                },
                {
                    "slug": "bare",
                    "display_name": "Bare",
                    "visibility": "list",
                    "priority": 2
                }
            ]
        }"#;
        let got = codex_cache_models(cache).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].about, "Fast, go-to model for shop work.");
        assert_eq!((got[0].about_from.as_str(), got[0].about_on.as_str()), ("codex", "2026-12-22"));
        assert_eq!(got[0].efforts.as_deref(), Some(&["low".to_string(), "high".to_string()][..]));
        assert_eq!(got[0].effort, "low");
        assert_eq!(got[0].context, Some(500_000));
        assert_eq!(got[0].retires, "2026-12-23T20:00:00Z");
        // Unknown fields are omitted from JSON.
        let bare = serde_json::to_value(&got[1]).unwrap();
        assert_eq!(bare, serde_json::json!({"id": "bare", "label": "Bare"}));

        let m = pi_line("shop-ai  shop-model-1   1.0M     65.5K    yes       yes").unwrap();
        assert_eq!(m.context, Some(1_000_000));
        assert_eq!(parse_context("200K"), Some(200_000));
        assert_eq!(parse_context("128000"), Some(128_000));
        assert_eq!(parse_context("-"), None);

        let def = model_line("  * shop-default (Shop Default)").unwrap();
        assert_eq!((def.id.as_str(), def.label.as_str(), def.default), ("shop-default", "Shop Default", true));
        assert!(!model_line("shop-other").unwrap().default);

        let mut list = vec![
            Model { id: "shop-ai/shop-model-1".into(), label: "shop-model-1".into(), ..Model::default() },
            Model { id: "other-ai/shop-model-1".into(), label: "shop-model-1".into(), ..Model::default() },
        ];
        let oc = br#"{"shop-ai":{"models":{"shop-model-1":{"description":"For shop tasks.","limit":{"context":256000}}}}}"#;
        enrich_from_opencode(&mut list, oc, "2026-11-16");
        assert_eq!(list[0].about, "For shop tasks.");
        assert_eq!((list[0].about_from.as_str(), list[0].about_on.as_str()), ("opencode", "2026-11-16"));
        assert_eq!(list[0].context, Some(256_000));
        // Only exact provider/model matches.
        assert!(list[1].about.is_empty() && list[1].context.is_none());
        assert_eq!(date_of(0), "1970-01-01");
        assert_eq!(date_of(1_766_448_000), "2025-12-23");
    }

    #[test]
    fn resolve_checks_exact_ambiguous_near_and_unchecked() {
        let codex = [
            Model { id: "gpt-6.2-sol".into(), label: "GPT-6.2 Sol".into(), ..Model::default() },
            Model { id: "gpt-6.1-sol".into(), label: "GPT-6.1 Sol".into(), ..Model::default() },
            Model { id: "gpt-6-sol".into(), label: "GPT-6 Sol".into(), ..Model::default() },
            Model { id: "gpt-6-luna".into(), label: "GPT-6 Luna".into(), ..Model::default() },
            Model { id: "gpt-5.6-luna".into(), label: "GPT-5.6 Luna".into(), ..Model::default() },
        ];
        assert_eq!(resolve_in_list("codex", "gpt-6-luna", &codex), Ok(("gpt-6-luna".into(), false)));
        assert_eq!(resolve_in_list("codex", "luna", &codex), Err("\"luna\" is several of codex's: gpt-6-luna, gpt-5.6-luna. Name one.".into()));
        assert_eq!(resolve_in_list("codex", "sol", &codex), Err("\"sol\" is several of codex's: gpt-6.2-sol, gpt-6.1-sol, gpt-6-sol. Name one.".into()));
        assert_eq!(resolve_in_list("codex", "6.2-sol", &codex), Ok(("gpt-6.2-sol".into(), false)));
        assert_eq!(resolve_in_list("codex", "gpt-6-lunar", &codex), Err("codex has no model \"gpt-6-lunar\". Near: gpt-6-luna, gpt-5.6-luna.".into()));
        assert_eq!(resolve_in_list("codex", "shop-unknown", &codex), Err("codex has no model \"shop-unknown\".".into()));
        let claude = [
            Model { id: "opus".into(), label: "Opus".into(), ..Model::default() },
            Model { id: "sonnet".into(), label: "Sonnet".into(), ..Model::default() },
            Model { id: "fable".into(), label: "Fable".into(), ..Model::default() },
        ];
        assert_eq!(resolve_in_list("claude", "claude-opus-5-6", &claude), Ok(("claude-opus-5-6".into(), true)));
        assert_eq!(resolve_in_list("claude", "opus[1m]", &claude), Ok(("opus[1m]".into(), false)));
        assert_eq!(resolve_in_list("claude", "best", &claude), Ok(("best".into(), true)));
        let pi = [Model { id: "anthropic/shop-fast".into(), label: "Shop Fast".into(), ..Model::default() }];
        assert_eq!(resolve_in_list("pi", "shop-fast:high", &pi), Ok(("anthropic/shop-fast:high".into(), false)));
        assert_eq!(resolve_in_list("claude", "opsu", &claude), Err("claude has no model \"opsu\". Near: opus.".into()));
        assert_eq!(resolve_in_list("opencode", "shop/model", &[]), Ok(("shop/model".into(), true)));
        // Rule 4: invalid names are refused even when the list is empty.
        assert!(resolve_in_list("opencode", "-x", &[]).is_err());
        assert!(resolve_in_list("codex", "a b", &codex).is_err());
        assert!(resolve_in_list("claude", "opus\n", &claude).is_err());
        // agy effort splitting and id_for recombination.
        let agy_raw = [
            Model { id: "gemini-4-carbon-high".into(), label: "Gemini 4 Carbon (High)".into(), ..Model::default() },
            Model { id: "gemini-4-carbon-low".into(), label: "Gemini 4 Carbon (Low)".into(), ..Model::default() },
            Model { id: "gemini-4-plain".into(), label: "Gemini 4 Plain".into(), ..Model::default() },
        ];
        let grouped = group_agy_models(&agy_raw);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].id, "gemini-4-carbon");
        assert_eq!(grouped[0].label, "Gemini 4 Carbon");
        assert_eq!(grouped[0].efforts.as_deref(), Some(&["low".to_string(), "high".to_string()][..]));
        assert_eq!(grouped[1].id, "gemini-4-plain");
        assert_eq!(grouped[1].efforts.as_deref(), Some(&[][..]));
        assert_eq!(id_for_in("agy", "gemini-4-carbon", "low", &agy_raw), Ok("gemini-4-carbon-low".into()));
        assert_eq!(id_for_in("agy", "gemini-4-carbon-high", "", &agy_raw), Ok("gemini-4-carbon-high".into()));
        assert_eq!(id_for_in("agy", "gemini-4-carbon", "", &agy_raw), Err("Name an effort for gemini-4-carbon: low, high.".into()));
        assert_eq!(id_for_in("agy", "gemini-4-carbon", "max", &agy_raw), Err("agy has no model \"gemini-4-carbon-max\". Efforts for gemini-4-carbon: low, high.".into()));
        assert_eq!(id_for_in("agy", "gemini-4-plain", "", &agy_raw), Ok("gemini-4-plain".into()));
        assert_eq!(resolve_in_list("agy", "gemini-4-carbon", &agy_raw), Ok(("gemini-4-carbon".into(), false)));
        assert_eq!(switches("claude"), "typed");
        assert_eq!(switches("codex"), "typed");
        assert_eq!(switches("pi"), "typed");
        assert_eq!(switches("agy"), "restart");
        assert_eq!(switches("grok"), "restart");
        assert_eq!(switches("opencode"), "restart");
    }

    #[test]
    fn started_as_each_takes_it() {
        assert_eq!(argv("claude", "haiku", "high", &[]), ["claude", "--model", "haiku", "--effort", "high"]);
        assert_eq!(mode_flags("claude", "auto").unwrap(), ["--permission-mode", "auto"]);
        assert_eq!(mode_flags("claude", "edits").unwrap(), ["--permission-mode", "acceptEdits"]);
        assert_eq!(mode_flags("codex", "auto").unwrap(), ["--approve-for-me"]);
        assert!(mode_flags("codex", "").unwrap().is_empty());
        // grok is never said to ask first: its own settings decide (real tries, 2026-12-24)
        for mode in ["", "ask", "edits", "plan"] {
            assert_eq!(crate::commands::asks("grok", mode), "grok decides by its own settings what it asks", "{mode}");
        }
        assert!(crate::live::modes("grok").contains(&("default", "grok decides by its own settings what it asks")));
        // asking is said, never left to the machine's default
        for agent in AGENTS {
            let argv = with_mode(agent, "ask", vec![agent.to_string()]).unwrap().join(" ");
            let says = match *agent {
                "claude" => "--permission-mode manual",
                "grok" => "--permission-mode default",
                "codex" => "-a on-request -s read-only -c approvals_reviewer=user",
                "agy" => r#""toolPermission":"request-review""#,
                "opencode" => r#""resource":"shell:*""#,
                _ => { assert!(crate::commands::asks(agent, "ask").contains("never asks")); continue }
            };
            assert!(argv.contains(says), "{argv}");
        }
        // with a model too: one config that says both, and the flag once
        for model in ["", "a/b"] {
            let line = with_mode("opencode", "ask", argv("opencode", model, "", &[])).unwrap();
            assert_eq!((line[0].as_str(), &line[2..]), ("env", &["opencode".to_string(), "--standalone".into()][..]));
            let config: serde_json::Value = serde_json::from_str(line[1].strip_prefix("OPENCODE_CONFIG_CONTENT=").unwrap()).unwrap();
            assert_eq!((config["model"].as_str().unwrap_or_default(), config["policies"].as_array().unwrap().len()), (model, 2));
        }
        assert!(mode_flags("pi", "auto").is_err());
        assert_eq!(mode_flags("agy", "plan").unwrap(), ["--mode", "plan"]);
        assert_eq!(mode_flags("grok", "plan").unwrap(), ["--permission-mode", "plan"]);
        for agent in ["codex", "opencode", "pi"] { assert!(mode_flags(agent, "plan").unwrap().is_empty()); }
        assert!(mode_flags("agy", "auto").is_err());
        assert_eq!(argv("codex", "gpt-6-luna", "low", &[]), ["codex", "--no-daemon", "-m", "gpt-6-luna", "-c", "model_reasoning_effort=low"]);
        assert_eq!(argv("pi", "", "high", &[]), ["pi", "--thinking", "high"]);
        assert_eq!(argv("grok", "grok-5", "high", &[]), ["grok", "--model", "grok-5", "--reasoning-effort", "high"]);
        assert_eq!(model_line("  * default (default)").map(|m| (m.id, m.label)), Some(("default".to_string(), "default".to_string())));
        assert!(model_line("Available models:").is_none() && model_line("You are not authenticated.").is_none());
        assert_eq!(argv("opencode", "a/b", "", &[]), ["env", r#"OPENCODE_CONFIG_CONTENT={"model":"a/b"}"#, "opencode", "--standalone"]);
        let session = vec!["opencode".to_string(), "--session".into(), "s1".into()];
        assert_eq!(argv("opencode", "a/b", "", &session), ["env", r#"OPENCODE_CONFIG_CONTENT={"model":"a/b"}"#, "opencode", "--standalone", "--session", "s1"]);
        assert_eq!(argv("opencode", "", "", &session), ["opencode", "--session", "s1"]);
        // made again as plan, from a line it made before
        let made = argv("opencode", "a/b", "", &session);
        assert_eq!(opencode_as(made, "a/b", "plan"), ["env", r#"OPENCODE_CONFIG_CONTENT={"model":"a/b","default_agent":"plan"}"#, "opencode", "--standalone", "--session", "s1"]);
        let resume = vec!["claude".to_string(), "--resume".into(), "x".into()];
        assert_eq!(argv("claude", "opus", "", &resume), ["claude", "--resume", "x", "--model", "opus"]);
        assert!(typed_switch("agy", "m", "").is_none());
        for (agent, both, alone) in [("claude", "/model, /effort high", "/effort high"), ("pi", "/model m, /thinking high", "/thinking high"), ("codex", "/model m --reasoning=high", "/model --reasoning=high")] {
            assert_eq!([("m", "high"), ("", "high"), ("m", "")].map(|(m, e)| typed_switch(agent, m, e).unwrap().join(", ")), [both, alone, if agent == "claude" { "/model" } else { "/model m" }], "{agent}");
        }
        assert_eq!(model_line("gemini-4-neon-low\tGemini 4 Neon (Low)").unwrap().label, "Gemini 4 Neon (Low)");
        assert_eq!(model_line("openai/gpt-6-luna").unwrap().label, "gpt-6-luna");
        let cache = br#"{"models":[{"slug":"b","display_name":"B","visibility":"list","priority":2},{"slug":"h","display_name":"H","visibility":"hide","priority":0},{"slug":"a","display_name":"A","visibility":"list","priority":1}]}"#;
        assert_eq!(codex_cache_models(cache).unwrap().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(codex_cache_models(br#"{"models":[]}"#).is_none());
        let m = pi_line("google-ai-ultra  gemini-4-neon   1.0M     65.5K    yes       yes").unwrap();
        assert_eq!((m.id.as_str(), m.label.as_str()), ("google-ai-ultra/gemini-4-neon", "gemini-4-neon"));
        assert!(pi_line("provider         model    context").is_none() && pi_line("").is_none());
        assert!(model_line("Available models:").is_none());
    }
}
