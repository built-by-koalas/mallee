//! The agents mallee runs, and how, are mallee-driver's; mallee adds its memory to grok's line,
//! as rules on its system prompt (grok has no hook for it).

pub use mallee_driver::agents::*;

pub(crate) fn missing(agent: &str, folder: &str) -> String {
    let host = crate::places::host_name().unwrap_or_else(|| "this machine".into());
    format!("Mallee could not find {agent} on its PATH on {host} before launch in {folder}. Check `command -v {agent}` in the same account and launch environment.")
}

/// mallee-driver's line, with mallee's memory here as grok's --rules, before its effort.
pub fn argv(agent: &str, model: &str, effort: &str, then: &[String]) -> Vec<String> {
    let mut a = mallee_driver::agents::argv(agent, model, effort, then);
    let memory = if agent == "grok" { crate::memory::here() } else { String::new() };
    if !memory.is_empty() {
        let at = a.iter().position(|w| w == "--reasoning-effort").unwrap_or(a.len());
        a.splice(at..at, ["--rules".to_string(), memory]);
    }
    a
}
