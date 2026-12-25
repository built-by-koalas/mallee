//! What was used, as every page shows it: the count, the person's own prices with it, and a limit that stands on an agent's
//! screen now.

use mallee_threads::usage::{self, Agent, Answer, By, Limit, Own, OwnPrice};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use serde_json::Value;
use toml_edit::{Document, Item, TableLike};

static USAGE_RUNNING: AtomicBool = AtomicBool::new(false);

/// Return the available count immediately while one background worker updates it.
pub(crate) fn report(days: u32, mut by: Vec<By>) -> Result<Value, String> {
    let days = days.clamp(1,usage::DAYS);
    if by.is_empty() { by.push(By::Agent); }
    if usage::counting().is_none() && USAGE_RUNNING.compare_exchange(false, true, SeqCst, SeqCst).is_ok() {
        std::thread::spawn(move || {
            struct Done;
            impl Drop for Done { fn drop(&mut self) { USAGE_RUNNING.store(false, SeqCst); } }
            let _done = Done;
            let _ = usage::answer(30, &[], &usage::Own::default());
        });
    }
    let mut ans = crate::used::so_far(days, &by).map_err(|e| format!("Couldn't read usage: {e}"))?;
    let layout=crate::api::side::enabled();
    if layout {
        // Before the first count there are no rows, including providers that need an explicit Ask.
        for &name in mallee_threads::AGENTS {
            if !ans.agents.iter().any(|a|a.name==name) {ans.agents.push(unreported(name));}
        }
    }
    let mut told = serde_json::to_value(&ans).map_err(|e| e.to_string())?;
    told["cache_summary"] = ans.cache_summary().into();
    told["asking"] = usage::asking().into();
    if layout {told["askable"]=serde_json::json!(usage::ASKED);}
    if let Some(hint) = crate::status_line::hint() { told["claude_hint"] = hint.into(); }
    Ok(told)
}

pub(crate) fn limits(agent: &str, ask: bool) -> Result<Value,String> {
    if !mallee_threads::AGENTS.contains(&agent) { return Err("Unknown agent.".into()); }
    if ask {
        if !usage::ASKED.contains(&agent) { return Err("This agent reports its limits automatically.".into()); }
        if !usage::ask_one(agent) { return Err("Could not start the limit check. Try again shortly.".into()); }
    }
    let report = so_far(1,&[]).map_err(|e|e.to_string())?;
    let row = report.agents.into_iter().find(|a| a.name==agent).unwrap_or_else(|| unreported(agent));
    serde_json::to_value(row).map_err(|e|e.to_string())
}

fn unreported(agent:&str)->Agent {
    Agent {
        name:agent.into(), plans:vec![], limits:vec![], ask_failed:None,
        limits_why: Some(if usage::ASKED.contains(&agent) {"Not asked yet"} else {"No limits reported"}.into())
    }
}

/// The order agents appear in the limits list, matching the approved design.
const LIMIT_ORDER: &[&str] = &["claude", "codex", "agy", "grok", "opencode", "pi"];
const NEAR_PERCENT: f64 = 80.0;

pub fn ordered_agents(agents: &[Agent]) -> Vec<&Agent> {
    let rank = |name: &str| LIMIT_ORDER.iter().position(|a| *a == name).unwrap_or(LIMIT_ORDER.len());
    let mut out: Vec<&Agent> = agents.iter().collect();
    out.sort_by_key(|a| rank(&a.name));
    out
}

pub fn limit_is_amber(l: &Limit) -> bool {
    l.reached || l.used_percent.is_some_and(|p| p >= NEAR_PERCENT)
}

/// `usage::answer`, with the person's own prices.
pub fn answer(days: u32, by: &[By]) -> std::io::Result<Answer> { usage::answer(days, by, &own()).map(seen) }

/// `usage::so_far`, with the person's own prices.
pub fn so_far(days: u32, by: &[By]) -> std::io::Result<Answer> { usage::so_far(days, by, &own()).map(seen) }

/// agy says that it is at its limit on its screen alone, while its menu about it stands there. Only shown: nothing is kept, and
/// it refuses nothing. Its own answer goes before it, where that says so too.
fn seen(mut a: Answer) -> Answer {
    let Some(agy) = a.agents.iter_mut().find(|x| x.name == "agy").filter(|x| !x.limits.iter().any(|l| l.reached)) else { return a };
    for p in crate::mux::all_panes().iter().filter(|p| p.agent == "agy" && p.machine.is_empty()) {
        let Some(limit) = usage::on_screen(&p.agent, &crate::mux::capture(&p.id)) else { continue };
        if agy.limits.iter().any(|l| l.reached && l.models == limit.models) { continue; }
        agy.limits.insert(0, limit);
        agy.limits_why = None;
    }
    a
}

/// The person's own prices and what their plans cost them, from `prices.toml`. What can't be read is said and left out. A file of
/// its own: a mistake in it stops no agent, and an older mallee, which reads `models.toml`, never sees it.
fn own() -> Own {
    match std::fs::read_to_string(crate::config_file("prices.toml")) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Own::default(),
        Err(_) => Own { wrong: Some(unread("")), ..Default::default() },
    }
}

fn unread(line: &str) -> String { format!("prices.toml can't be read{line}: your own prices and plans are left out.") }

fn parse(text: &str) -> Own {
    let line = |at: Option<std::ops::Range<usize>>| at.and_then(|at| text.get(..at.start)).map(|before| before.matches('\n').count() + 1);
    let doc = match Document::parse(text) {
        Ok(doc) => doc,
        Err(e) => return Own { wrong: Some(unread(&line(e.span()).map_or(String::new(), |n| format!(" (line {n})")))), ..Default::default() },
    };
    let mut own = Own::default();
    let mut wrong: Vec<String> = Vec::new();
    let mut miss = |of: &dyn TableLike, name: &str| wrong.push(match line(of.key(name).and_then(|k| k.span())) { Some(n) => format!("{name} (line {n})"), None => name.into() });
    for (name, item) in doc.as_table().iter() {
        let Some(table) = item.as_table_like().filter(|_| matches!(name, "prices" | "plans")) else { miss(doc.as_table(), name); continue };
        for (of, item) in table.iter() {
            if name == "prices" {
                match price(of, item) { Some(p) => own.prices.push(p), None => miss(table, of) }
            } else if !item.as_str().is_some_and(|s| s.trim().is_empty()) {
                // (one left empty: no price given)
                match usd(item).filter(|n| *n > 0.0 && crate::readers::AGENTS.contains(&of)) { Some(n) => { own.plans.insert(of.into(), n); } None => miss(table, of) }
            }
        }
    }
    if !wrong.is_empty() { own.wrong = Some(format!("prices.toml: the price of {} can't be read and is left out.", wrong.join(", "))); }
    own
}

fn usd(i: &Item) -> Option<f64> { i.as_float().or(i.as_integer().map(|n| n as f64)).filter(|n| n.is_finite() && *n >= 0.0) }

fn price(model: &str, item: &Item) -> Option<OwnPrice> {
    let t = item.as_table_like()?;
    if t.iter().any(|(k, v)| !["input", "cached", "cache_write", "output"].contains(&k) || usd(v).is_none()) { return None; }
    let (input, output) = (usd(t.get("input")?)?, usd(t.get("output")?)?);
    // (one that names no price for the cache has none that is lower)
    let or_input = |k: &str| t.get(k).and_then(usd).unwrap_or(input);
    Some(OwnPrice { model: model.into(), input, cached: or_input("cached"), cache_write: or_input("cache_write"), output })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_price_that_cant_be_read_is_said_with_its_line_and_the_others_hold() {
        let own = parse(r#"[prices."glm-6"]
input = 1
cached = 0.25
output = 4.5
[prices]
"local/fast" = { input = 0, output = 0 }
dear = { input = 1, output = "much" }
[prices.glm-5.1]
input = 1
output = 2
[plans]
claude = 100
codex = ""
bakery = 5
[price]
"#);
        let price = |model: &str, input, cached, output| OwnPrice { model: model.into(), input, cached, cache_write: input, output };
        assert_eq!(own.prices, [price("glm-6", 1.0, 0.25, 4.5), price("local/fast", 0.0, 0.0, 0.0)]);
        assert_eq!(own.plans.iter().map(|(a, n)| (a.as_str(), *n)).collect::<Vec<_>>(), [("claude", 100.0)]);
        assert_eq!(own.wrong.as_deref(), Some("prices.toml: the price of dear (line 7), glm-5 (line 8), bakery (line 14), price (line 15) can't be read and is left out."));
        assert_eq!(parse(""), Own::default());
        assert_eq!(parse("[plans]\nclaude = 100\ncodex = = 20\n"), Own { wrong: Some("prices.toml can't be read (line 3): your own prices and plans are left out.".into()), ..Default::default() });
    }
}
