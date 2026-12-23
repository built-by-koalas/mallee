//! The agents, and how each is started: with its model and effort as its own
//! command line takes them (as mallee's agent table had it), and switched while
//! it runs by what is typed into it, or, for one that takes a model only as it
//! starts, started again on its conversation.

use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// One of an agent's models: its id, as the agent takes it, and what to call it.
#[derive(Deserialize, Serialize, Default, Debug, Clone)]
#[serde(default)]
pub struct Model {
    pub id: String,
    pub label: String,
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
    pairs.iter().map(|(id, label)| Model { id: id.to_string(), label: label.to_string() }).collect()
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
    let cached = if here && fresh(&file) { std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Vec<Model>>(&b).ok()) } else { None };
    let list: Vec<Model> = cached.unwrap_or_else(|| {
        let pi = program == "pi";
        let list: Vec<Model> = crate::at::command(Command::new(program).arg(if pi { "--list-models" } else { "models" }))
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(if pi { pi_line } else { model_line }).collect())
            .unwrap_or_default();
        if here && !list.is_empty() {
            let _ = std::fs::create_dir_all(cache_dir()).and_then(|_| std::fs::write(&file, serde_json::to_vec(&list).unwrap_or_default()));
        }
        list
    });
    let mut kept = KEPT.lock().unwrap();
    kept.retain(|(p, ..)| p != program);
    kept.push((program.to_string(), Instant::now(), list.clone()));
    list
}

/// mallee-driver's cache folder: `$XDG_CACHE_HOME/mallee/driver`, else `~/.cache/mallee/driver`.
fn cache_dir() -> std::path::PathBuf {
    std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()).map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache")).join("mallee").join("driver")
}

/// A line of `pi --list-models`, a table: its provider and model, each model as pi takes it (provider/model).
fn pi_line(line: &str) -> Option<Model> {
    let mut w = line.split_whitespace();
    let (provider, model) = (w.next()?, w.next()?);
    if provider == "provider" {
        return None;
    }
    Some(Model { id: format!("{provider}/{model}"), label: model.to_string() })
}

/// A line of `<agent> models`: an id, then a label after a tab (agy), or the id alone (opencode).
fn model_line(line: &str) -> Option<Model> {
    // (grok lists each as "* id (label)")
    let line = line.trim().trim_start_matches(['*', '-']).trim();
    let line = match line.split_once(" (") {
        Some((id, label)) if !id.contains(' ') && label.ends_with(')') => &format!("{id}\t{}", label.trim_end_matches(')')),
        _ => line,
    };
    let (id, label) = line.trim().split_once('\t').map_or((line.trim(), ""), |(i, l)| (i.trim(), l.trim()));
    if id.is_empty() || id.contains(' ') {
        return None;
    }
    let label = if label.is_empty() { id.rsplit('/').next().unwrap_or(id) } else { label };
    Some(Model { id: id.to_string(), label: label.to_string() })
}

/// codex's own list, as it last fetched it (`$CODEX_HOME/models_cache.json`): the ones its picker
/// shows, in its order. None when codex has not fetched one yet.
fn codex_models() -> Option<Vec<Model>> {
    let home = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()).map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".codex"));
    codex_cache_models(&std::fs::read(home.join("models_cache.json")).ok()?)
}

fn codex_cache_models(bytes: &[u8]) -> Option<Vec<Model>> {
    #[derive(serde::Deserialize)]
    struct Cache { models: Vec<Entry> }
    #[derive(serde::Deserialize)]
    struct Entry { slug: String, display_name: String, visibility: String, priority: i64 }
    let mut listed: Vec<Entry> = serde_json::from_slice::<Cache>(bytes).ok()?.models.into_iter().filter(|m| m.visibility == "list").collect();
    listed.sort_by_key(|m| m.priority);
    (!listed.is_empty()).then(|| listed.into_iter().map(|m| Model { id: m.slug, label: m.display_name }).collect())
}

/// One agent's models: claude's, codex's and pi's as known here, the others' as they say.
pub fn models_for(agent: &str) -> Vec<Model> {
    match agent {
        "claude" => models(&[("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku"), ("fable", "Fable")]),
        "codex" => codex_models().unwrap_or_else(|| models(&[("gpt-6-luna", "GPT-6 Luna"), ("gpt-5.6-terra", "GPT-5.6 Terra"), ("gpt-5.6-luna", "GPT-5.6 Luna")])),
        // pi's own list: every provider signed in to (google's, openai-codex's, kimi's…)
        "opencode" | "agy" | "grok" | "pi" if installed(agent) => asked(agent),
        _ => vec![],
    }
}

/// The agents this drives, by the name each is run by.
pub const AGENTS: &[&str] = &["claude", "codex", "pi", "opencode", "agy", "grok"];

/// Every agent, with what it can be started with; one that could not be looked for is not
/// installed (`try_all` says why).
pub fn all() -> Vec<AgentInfo> {
    listed(|name| Ok(installed(name)), models_for).unwrap_or_default()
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

/// Every agent, with what it can be started with; what went wrong when they could not be looked
/// for (the prefix before them failing), not each one not installed.
pub fn try_all() -> Result<Vec<AgentInfo>, String> {
    listed(found, models_for)
}

fn listed(found: impl Fn(&str) -> Result<bool, String> + Sync, models: impl Fn(&str) -> Vec<Model> + Sync) -> Result<Vec<AgentInfo>, String> {
    let efforts = |e: &[&str]| e.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let five = ["low", "medium", "high", "xhigh", "max"];
    let info = |name: &str, efforts: Vec<String>| -> Result<AgentInfo, String> {
        let installed = found(name)?;
        Ok(AgentInfo { name: name.into(), models: models(name), efforts, model: String::new(), installed })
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

/// The model a name means for an agent: an id it has, or the first whose id or label has the name in
/// it ("neon" is agy's gemini-4-neon-…); a name in none of them goes as it is where the agent takes
/// ids not listed here (claude, codex, pi), and is refused where its list is the agent's own.
pub fn resolve_model(agent: &str, name: &str) -> Result<String, String> {
    // (none named: the agent isn't run for its list, which can take long, or never come)
    if name.is_empty() { return Ok(String::new()); }
    let list = models_for(agent);
    if list.iter().any(|m| m.id == name) {
        return Ok(name.to_string());
    }
    let n = name.to_lowercase();
    if let Some(m) = list.iter().find(|m| m.id.to_lowercase().contains(&n) || m.label.to_lowercase().contains(&n)) {
        return Ok(m.id.clone());
    }
    if matches!(agent, "opencode" | "agy" | "grok") && !list.is_empty() {
        return Err(format!("{agent} has no model {name}: one of {}", list.iter().map(|m| m.id.as_str()).collect::<Vec<_>>().join(", ")));
    }
    Ok(name.to_string())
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

pub use crate::commands::{asks, held_to, helper_mode, in_shown_mode, may, mode_flags, with_mode};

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

/// What is typed into a running agent to switch it; None for one that takes
/// a model only as it starts (opencode, agy): it is started again on its conversation.
pub fn typed_switch(agent: &str, model: &str, effort: &str) -> Option<Vec<String>> {
    match agent {
        "claude" => {
            let mut l = vec![format!("/model {model}")];
            if !effort.is_empty() {
                l.push(format!("/effort {effort}"));
            }
            Some(l)
        }
        "pi" => {
            let mut l = vec![format!("/model {model}")];
            if !effort.is_empty() {
                l.push(format!("/thinking {effort}"));
            }
            Some(l)
        }
        "codex" => Some(vec![if effort.is_empty() { format!("/model {model}") } else { format!("/model {model} --reasoning={effort}") }]),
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
    fn started_as_each_takes_it() {
        assert_eq!(argv("claude", "haiku", "high", &[]), ["claude", "--model", "haiku", "--effort", "high"]);
        assert_eq!(mode_flags("claude", "auto").unwrap(), ["--permission-mode", "auto"]);
        assert_eq!(mode_flags("claude", "edits").unwrap(), ["--permission-mode", "acceptEdits"]);
        assert_eq!(mode_flags("codex", "auto").unwrap(), ["--approve-for-me"]);
        assert!(mode_flags("codex", "").unwrap().is_empty());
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
