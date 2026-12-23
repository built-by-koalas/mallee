//! Rules for agents and models from `~/.config/mallee/models.toml`.
//!
//! Example:
//! ```toml
//! "*:*fable*" = "never"
//! "agy:gemini-helium-*" = "first choice for ordinary code"
//! "codex:gpt-6.3-astra" = "only for review"
//! ```
//!
//! `"never"` is enforced everywhere mallee starts or switches an agent via [`may_start`]
//! (and [`may_start_session`] / [`may_start_known`] on the terminal's thread).
//! Note: a version-only pattern like `"claude:*-5-2" = "never"` does not match the short alias
//! `"fable"` because it does not name a family; use `"claude:fable"` or `"claude:claude-fable*"`.
//! Any other rule text is shown alongside the model, not enforced.

use mallee_threads::usage::{Own, OwnPrice};
use serde::Serialize;
use std::path::Path;

const GEMINI_NEON_ABOUT: &str = "Hard work in many steps, finished fast.";
const GEMINI_CARBON_ABOUT: &str = "Google's strongest at hard problems that need long thought.";
const GEMINI_HELIUM_ABOUT: &str = "Fast: everyday tasks, also complex ones, and many at once.";
const GEMINI_HYDROGEN_ABOUT: &str = "Quick, for everyday coding.";
const ORCHESTRATOR_ABOUT: &str = "One model plans and reviews, a faster one does the steps.";

/// mallee's approved descriptions (words.md, 23 December 2026) for models whose agent reports none.
/// Each row is `(agent, model, text, date)`. Used only when the agent gives no description of its own.
const MALLEE_ABOUT: &[(&str, &str, &str, &str)] = &[
    // claude (short names and the four exact current full names only)
    ("claude", "opus", "The usual first choice: coding and other work in several steps.", "2026-12-23"),
    ("claude", "sonnet", "Lighter tasks that are clearly described.", "2026-12-23"),
    ("claude", "haiku", "Fast, for simple tasks.", "2026-12-23"),
    ("claude", "fable", "The hardest and longest tasks.", "2026-12-23"),
    ("claude", "claude-opus-5-6", "The usual first choice: coding and other work in several steps.", "2026-12-23"),
    ("claude", "claude-sonnet-5-6", "Lighter tasks that are clearly described.", "2026-12-23"),
    ("claude", "claude-haiku-5-5", "Fast, for simple tasks.", "2026-12-23"),
    ("claude", "claude-fable-5-2", "The hardest and longest tasks.", "2026-12-23"),
    // agy (same sentence for every effort)
    ("agy", "gemini-4-neon", GEMINI_NEON_ABOUT, "2026-12-23"),
    ("agy", "gemini-4-carbon", GEMINI_CARBON_ABOUT, "2026-12-23"),
    ("agy", "gemini-helium", GEMINI_HELIUM_ABOUT, "2026-12-23"),
    ("agy", "gemini-4-hydrogen", GEMINI_HYDROGEN_ABOUT, "2026-12-23"),
    ("agy", "gemini-pro-orchestrator-neon", ORCHESTRATOR_ABOUT, "2026-12-23"),
    ("agy", "gemini-pro-orchestrator", ORCHESTRATOR_ABOUT, "2026-12-23"),
    ("agy", "claude-opus-5-5", "Can plan and review in Orchestrator.", "2026-12-23"),
    ("agy", "claude-sonnet-5-5", "Can carry out the steps in Orchestrator.", "2026-12-23"),
    // grok (its own four plus the exact same four Gemini models)
    ("grok", "grok-4.7", "Hard, long work; checks its own results.", "2026-12-23"),
    ("grok", "grok-4.6", "An older one. For most new work its maker advises 4.7.", "2026-12-23"),
    ("grok", "grok-4.5", "An older one. For most new work its maker advises 4.7.", "2026-12-23"),
    ("grok", "composer-2.5", "Everyday coding, where speed and cost matter most.", "2026-12-23"),
    ("grok", "gemini-4-neon", GEMINI_NEON_ABOUT, "2026-12-23"),
    ("grok", "gemini-4-carbon", GEMINI_CARBON_ABOUT, "2026-12-23"),
    ("grok", "gemini-helium", GEMINI_HELIUM_ABOUT, "2026-12-23"),
    ("grok", "gemini-4-hydrogen", GEMINI_HYDROGEN_ABOUT, "2026-12-23"),
];

/// mallee's own `(description, date)` for `(agent, id)`, if approved in `MALLEE_ABOUT`.
pub fn mallee_about(agent: &str, id: &str) -> Option<(&'static str, &'static str)> {
    let key = if agent == "agy" {
        crate::agents::split_agy_effort(id).map_or(id, |(base, _)| base)
    } else {
        id
    };
    MALLEE_ABOUT
        .iter()
        .find(|(a, m, _, _)| *a == agent && *m == key)
        .map(|(_, _, text, date)| (*text, *date))
}

/// At most this many models are shown per agent in short listings (`mallee agents`, MCP `models`).
pub const SHORT_LIMIT: usize = 6;

/// One model enriched with any matching rule from `models.toml`.
/// Fields not known are omitted from JSON.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CatalogModel {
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
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule: String,
    pub usable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
}

/// One agent in `mallee agents` output, keeping every field of `agents::AgentInfo`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CatalogAgent {
    pub name: String,
    pub installed: bool,
    pub model: String,
    pub efforts: Vec<String>,
    pub usable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    pub switches: &'static str,
    pub models: Vec<CatalogModel>,
    pub more: usize,
}

/// One rule entry from `models.toml`: `"agent:model" = "text"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub agent: String,
    pub model: String,
    pub text: String,
}

/// Why starting or switching to a model was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum No {
    /// A rule in `models.toml` (including unreadable file, `"Name a model"`, or missing list under a rule).
    Rule(String),
    /// The model or effort is not offered by this agent (unknown, ambiguous, or unsupported effort).
    NotOffered(String),
    /// A usage limit was reached (with optional RFC 3339 UTC reset time).
    Limit(String, Option<String>),
}

impl No {
    /// The refusal sentence.
    pub fn message(&self) -> &str {
        match self {
            No::Rule(s) | No::NotOffered(s) | No::Limit(s, _) => s,
        }
    }
}

impl std::fmt::Display for No {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl From<No> for String {
    fn from(no: No) -> String {
        match no {
            No::Rule(s) | No::NotOffered(s) | No::Limit(s, _) => s,
        }
    }
}

/// Result of [`may_start`]: the resolved model id, any non-never rule note to print, and whether
/// the id was found in the agent's own list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub model: String,
    pub rule: Option<String>,
    pub checked: bool,
}

pub(crate) fn claude_families(name: &str) -> &'static [&'static str] {
    match name.to_lowercase().as_str() {
        // `best` is fable where available, else opus.
        "best" => &["fable", "opus"],
        "opusplan" => &["opus", "sonnet"],
        "opus" => &["opus"],
        "sonnet" => &["sonnet"],
        "haiku" => &["haiku"],
        "fable" => &["fable"],
        _ => &[],
    }
}

fn claude_family(name: &str) -> Option<(&'static str, bool)> {
    let lower = name.to_lowercase();
    let short = match lower.as_str() {
        "best" | "opusplan" | "opus" | "sonnet" | "haiku" | "fable" => true,
        _ => false,
    };
    if short {
        return claude_families(&lower).first().map(|f| (*f, true));
    }
    let rest = lower.strip_prefix("claude-")?;
    let head = rest.split(['-', '*', '[']).next().unwrap_or("");
    let family = match head {
        "opus" => "opus",
        "sonnet" => "sonnet",
        "haiku" => "haiku",
        "fable" => "fable",
        _ => return None,
    };
    Some((family, false))
}

impl Rule {
    /// True when the rule's first word is `never` (any case), alone or followed by whitespace,
    /// `:`, `,`, or `.`.
    pub fn is_never(&self) -> bool {
        let lower = self.text.trim().to_lowercase();
        let Some(rest) = lower.strip_prefix("never") else {
            return false;
        };
        rest.is_empty() || matches!(rest.chars().next(), Some(' ' | '\t' | ':' | ',' | '.'))
    }

    pub fn matches(&self, agent: &str, model: &str) -> bool {
        self.matches_model(agent, model, "")
    }

    /// Matches `(agent, model)` against the rule, also checking `label` and claude's short/full
    /// family aliases (`claude:fable` <-> `claude-fable-5-2` <-> `best`).
    pub fn matches_model(&self, agent: &str, model: &str, label: &str) -> bool {
        if !glob_match(&self.agent, agent) {
            return false;
        }
        if glob_match(&self.model, model) {
            return true;
        }
        if !label.is_empty() && glob_match(&self.model, label) {
            return true;
        }
        if agent == "claude" {
            let (base, _) = crate::agents::split_model_suffix("claude", model);
            let lower = base.to_lowercase();
            let rule_lower = self.model.to_lowercase();
            if lower != model.to_lowercase() && glob_match(&self.model, base) {
                return true;
            }
            let fams = claude_families(&lower);
            if !fams.is_empty() {
                for fam in fams {
                    if glob_match(&self.model, fam) {
                        return true;
                    }
                    if let Some((rfam, _)) = claude_family(&self.model)
                        && rfam == *fam
                    {
                        return true;
                    }
                    // Wildcard patterns like `*-fable-5*` or `claude-*` apply to short aliases too.
                    if rule_lower.contains('*')
                        && (rule_lower.contains(fam)
                            || glob_match(&rule_lower, &format!("claude-{fam}-"))
                            || glob_match(&rule_lower, &format!("claude-{fam}")))
                    {
                        return true;
                    }
                }
            } else if let (Some((rfam, rshort)), Some((mfam, _))) = (claude_family(&self.model), claude_family(base))
                && rfam == mfam
                && rshort
            {
                return true;
            }
        }
        false
    }

    /// Number of literal (non-`*`) characters in the pattern, used to pick the most specific note.
    fn specificity(&self) -> usize {
        self.agent.chars().filter(|&c| c != '*').count() + self.model.chars().filter(|&c| c != '*').count()
    }
}

/// Case-insensitive wildcard match where `*` matches zero or more characters.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut match_ti = 0usize;
    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            match_ti = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Parses `models.toml` contents into ordered rules. Every key must be `"agent:model"` and every
/// value must be a string.
pub fn parse_rules(text: &str) -> Result<Vec<Rule>, String> {
    let doc = text.parse::<toml_edit::DocumentMut>().map_err(|e| format!("models.toml: {e}"))?;
    let mut rules = Vec::new();
    for (key, item) in doc.iter() {
        // the person's prices and plans, for the usage page (`own_prices`). In TOML a rule written under them would be one of theirs,
        // and hold no more without a word
        if let (PRICES | PLANS, Some(table)) = (key, item.as_table_like()) {
            let inner = table.iter().filter_map(|(_, i)| i.as_table_like()).flat_map(|t| t.iter());
            if let Some((rule, _)) = table.iter().chain(inner).find(|(k, i)| k.contains(':') && i.is_str()) {
                return Err(format!("models.toml: \"{rule}\" must stand above [{key}]"));
            }
            continue;
        }
        let Some((agent, model)) = key.split_once(':') else {
            return Err(format!("models.toml: \"{key}\" must be \"agent:model\""));
        };
        let Some(val) = item.as_str() else {
            return Err(format!("models.toml: \"{key}\" must be a string"));
        };
        let text = val.trim().to_string();
        if agent.is_empty() || model.is_empty() {
            return Err(format!("models.toml: \"{key}\" must name both agent and model"));
        }
        if !text.is_empty() {
            rules.push(Rule { agent: agent.to_string(), model: model.to_string(), text });
        }
    }
    Ok(rules)
}

const PRICES: &str = "prices";
const PLANS: &str = "plans";

/// The person's own prices and what their plans cost them, from `models.toml`. What can't be read is said and left out: it stops no agent.
pub fn own_prices() -> Own {
    match std::fs::read_to_string(crate::config_file("models.toml")) {
        Ok(text) => parse_own(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Own::default(),
        Err(_) => Own { wrong: Some(UNREAD.into()), ..Default::default() },
    }
}

const UNREAD: &str = "models.toml can't be read: your own prices and plans are left out.";

fn parse_own(text: &str) -> Own {
    let mut own = Own::default();
    let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else { return Own { wrong: Some(UNREAD.into()), ..own } };
    let usd = |i: &toml_edit::Item| i.as_float().or(i.as_integer().map(|n| n as f64)).filter(|n| n.is_finite() && *n >= 0.0);
    let mut wrong = Vec::new();
    for (model, item) in doc.get(PRICES).and_then(|t| t.as_table_like()).into_iter().flat_map(|t| t.iter()) {
        let price = item.as_table_like().and_then(|t| {
            if t.iter().any(|(k, v)| !["input", "cached", "cache_write", "output"].contains(&k) || usd(v).is_none()) { return None; }
            let (input, output) = (usd(t.get("input")?)?, usd(t.get("output")?)?);
            // (one that names no price for the cache has none that is lower)
            let or_input = |k: &str| t.get(k).and_then(usd).unwrap_or(input);
            Some(OwnPrice { model: model.into(), input, cached: or_input("cached"), cache_write: or_input("cache_write"), output })
        });
        match price { Some(p) => own.prices.push(p), None => wrong.push(model.to_string()) }
    }
    for (agent, item) in doc.get(PLANS).and_then(|t| t.as_table_like()).into_iter().flat_map(|t| t.iter()) {
        // (left empty: no price given)
        if item.as_str().is_some_and(|s| s.trim().is_empty()) { continue; }
        match usd(item).filter(|n| *n > 0.0 && crate::readers::AGENTS.contains(&agent)) { Some(n) => { own.plans.insert(agent.into(), n); } None => wrong.push(agent.to_string()) }
    }
    if !wrong.is_empty() { own.wrong = Some(format!("models.toml: the price of {} can't be read and is left out.", wrong.join(", "))); }
    own
}

/// Reads rules from a specific file path. A missing file means no rules; an unreadable or invalid
/// file returns an error so a typo never silently disables a `"never"` rule.
pub fn load_from(path: &Path) -> Result<Vec<Rule>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_rules(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("models.toml: {e}")),
    }
}

/// Reads `~/.config/mallee/models.toml`.
pub fn load() -> Result<Vec<Rule>, String> {
    load_from(&crate::config_file("models.toml"))
}

/// The rule that applies to `(agent, model)`: any matching `"never"` wins over other notes;
/// otherwise the most specific matching rule (earliest on a tie).
pub fn rule_for<'a>(rules: &'a [Rule], agent: &str, model: &str) -> Option<&'a Rule> {
    rule_for_model(rules, agent, model, "")
}

pub fn rule_for_model<'a>(rules: &'a [Rule], agent: &str, model: &str, label: &str) -> Option<&'a Rule> {
    if model.is_empty() {
        return None;
    }
    let matching: Vec<&Rule> = rules.iter().filter(|r| r.matches_model(agent, model, label)).collect();
    if let Some(never) = matching.iter().copied().find(|r| r.is_never()) {
        return Some(never);
    }
    matching.into_iter().max_by_key(|r| r.specificity())
}

/// True if any `"never"` rule in `rules` could apply to `agent` (used when no model is named).
pub fn agent_has_never(rules: &[Rule], agent: &str) -> bool {
    rules.iter().any(|r| r.is_never() && glob_match(&r.agent, agent))
}

/// Checks `rules` for `(agent, model)` and returns the plain refusal sentence when `"never"`.
/// Also rejects unsafe model names (`-`, whitespace, control chars).
pub fn allow_with(rules: &[Rule], agent: &str, model: &str) -> Result<(), String> {
    allow_model_with(rules, agent, model, "")
}

fn allow_model_with(rules: &[Rule], agent: &str, model: &str, label: &str) -> Result<(), String> {
    if model.is_empty() {
        return Ok(());
    }
    crate::agents::valid_model_name(model)?;
    if let Some(rule) = rules.iter().find(|r| r.is_never() && r.matches_model(agent, model, label)) {
        return Err(format!("{agent} {model}: {} (your rule in models.toml).", rule.text));
    }
    Ok(())
}

/// Reads `~/.config/mallee/models.toml`, returning `No::Rule` on error.
fn load_no() -> Result<Vec<Rule>, No> {
    load().map_err(No::Rule)
}

/// Checks `rules` for `(agent, model)` returning `No`.
fn allow_model_with_no(rules: &[Rule], agent: &str, model: &str, label: &str) -> Result<(), No> {
    if model.is_empty() {
        return Ok(());
    }
    crate::agents::valid_model_name(model).map_err(No::NotOffered)?;
    if let Some(rule) = rules.iter().find(|r| r.is_never() && r.matches_model(agent, model, label)) {
        return Err(No::Rule(format!("{agent} {model}: {} (your rule in models.toml).", rule.text)));
    }
    Ok(())
}

/// For `agy`, replaces a trailing `-<effort>` suffix on `model` when the person explicitly named
/// an `effort`. When `effort` is empty, `model` is returned unchanged.
pub fn agy_with_effort(agent: &str, model: &str, effort: &str) -> String {
    if agent == "agy" && !effort.is_empty() && !model.is_empty()
        && let Some((base, _)) = crate::agents::split_agy_effort(model)
    {
        return format!("{base}-{effort}");
    }
    model.to_string()
}

/// Checks `"never"` only for a model a thread already runs on or was last used with (no list
/// lookup). For `agy`, also checks the base name without its effort suffix.
pub fn allow_own_model_no(rules: &[Rule], agent: &str, model: &str) -> Result<(), No> {
    allow_model_with_no(rules, agent, model, "")?;
    if agent == "agy"
        && let Some((base, _)) = crate::agents::split_agy_effort(model)
    {
        allow_model_with_no(rules, agent, base, "")?;
    }
    Ok(())
}

/// Checks `"never"` only for a model a thread already runs on or was last used with (no list
/// lookup). For `agy`, also checks the base name without its effort suffix.
pub fn allow_own_model(rules: &[Rule], agent: &str, model: &str) -> Result<(), String> {
    allow_own_model_no(rules, agent, model).map_err(String::from)
}

/// Whether starting `agent` with `model` needs its model list (either a model is named, or a
/// `"never"` rule applies to `agent`). Rule 7: avoid spawning an agent for its list otherwise.
pub fn needs_model_list(rules: &[Rule], agent: &str, model: &str) -> bool {
    !model.is_empty() || agent_has_never(rules, agent)
}

/// THE question before any start or switch, with optional `effort` (pure version for tests).
/// Resolves `model` against `list`, enforces `"never"` (by id, label, claude family aliases,
/// and for `agy` the full `<name>-<effort>` id, replacing any ending when `effort` is named),
/// and returns the id to start or type.
pub fn may_start_effort_in(
    rules: &[Rule],
    agent: &str,
    model: &str,
    effort: &str,
    list: &[crate::agents::Model],
    _anyway: bool,
) -> Result<Started, No> {
    if model.is_empty() {
        return Ok(Started { model: String::new(), rule: None, checked: true });
    }
    let req_model = agy_with_effort(agent, model, effort);
    let (mut resolved, mut label, checked) =
        crate::agents::resolve_in_list_with_label(agent, &req_model, list).map_err(No::NotOffered)?;
    let base = crate::agents::split_model_suffix(agent, &resolved).0.to_string();
    allow_model_with_no(rules, agent, &resolved, &label)?;
    if base != resolved {
        allow_model_with_no(rules, agent, &base, &label)?;
    }
    // Point B / Must 6: if the list isn't available, refuse unresolvable names when a "never"
    // rule specifically targets this agent, or for `pi` when a name has no "/" and any "never"
    // rule applies to `pi` (since `pi` accepts part names).
    if list.is_empty() && !checked {
        let targeted = rules.iter().any(|r| r.is_never() && r.agent != "*" && glob_match(&r.agent, agent));
        let pi_part = agent == "pi" && !model.contains('/') && agent_has_never(rules, agent);
        if targeted || pi_part {
            return Err(No::Rule(format!(
                "{agent}'s model list isn't available to check \"{model}\" against your \"never\" rule in models.toml."
            )));
        }
    }
    if agent == "agy" {
        if let Some((fam, eff)) = crate::agents::split_agy_effort(&resolved) {
            let base_label = crate::agents::strip_label_effort(&label, eff);
            allow_model_with_no(rules, agent, fam, &base_label)?;
        } else if !list.is_empty() {
            let variants: Vec<&crate::agents::Model> = list
                .iter()
                .filter(|m| crate::agents::split_agy_effort(&m.id).is_some_and(|(b, _)| b == resolved))
                .collect();
            if !variants.is_empty()
                && variants.iter().all(|v| rules.iter().any(|r| r.is_never() && r.matches_model(agent, &v.id, &v.label)))
            {
                allow_model_with_no(rules, agent, &variants[0].id, &variants[0].label)?;
            }
            if !variants.is_empty() {
                let full_id = crate::agents::id_for_in("agy", &resolved, effort, list).map_err(No::NotOffered)?;
                let full_label = list.iter().find(|m| m.id == full_id).map_or(label.as_str(), |m| m.label.as_str());
                allow_model_with_no(rules, agent, &full_id, full_label)?;
                resolved = full_id;
                label = full_label.to_string();
            } else if !effort.is_empty() {
                // Grouped list (e.g. serve::choice): still check `<name>-<effort>` against rules.
                let full_id = format!("{resolved}-{effort}");
                allow_model_with_no(rules, agent, &full_id, "")?;
            }
        } else if !effort.is_empty() {
            let full_id = format!("{resolved}-{effort}");
            allow_model_with_no(rules, agent, &full_id, "")?;
        }
    }
    let rule = rule_for_model(rules, agent, &resolved, &label)
        .or_else(|| if base != resolved { rule_for_model(rules, agent, &base, &label) } else { None })
        .filter(|r| !r.is_never())
        .map(|r| r.text.clone());
    Ok(Started { model: resolved, rule, checked })
}

/// THE question before any start or switch (pure version for tests, without effort).
pub fn may_start_in(
    rules: &[Rule],
    agent: &str,
    model: &str,
    list: &[crate::agents::Model],
    anyway: bool,
) -> Result<Started, No> {
    may_start_effort_in(rules, agent, model, "", list, anyway)
}

/// Whether starting `agent` with no model named (or `grok:default` when no single default model
/// is known) is blocked by a `"never"` rule (Rule 10).
/// - `None`: allowed (no `"never"` hits any model in `list`, or a known default is allowed, or
///   `list` is empty and no `"never"` rule specifically targets `agent`).
/// - `Some(usable)`: refused, returning usable non-`"never"` model ids from `list`.
pub fn unnamed_blocked(rules: &[Rule], agent: &str, list: &[crate::agents::Model]) -> Option<Vec<String>> {
    if list.is_empty() {
        let targeted = rules.iter().any(|r| r.is_never() && r.agent != "*" && glob_match(&r.agent, agent));
        return targeted.then(Vec::new);
    }
    if let Some(def) = list.iter().find(|m| m.default && m.id != "default")
        && allow_model_with(rules, agent, &def.id, &def.label).is_ok()
    {
        return None;
    }
    let any_never = list.iter().any(|m| rules.iter().any(|r| r.is_never() && r.matches_model(agent, &m.id, &m.label)));
    if !any_never {
        return None;
    }
    let usable: Vec<String> = list
        .iter()
        .filter(|m| m.id != "default" && !rules.iter().any(|r| r.is_never() && r.matches_model(agent, &m.id, &m.label)))
        .map(|m| m.id.clone())
        .collect();
    Some(usable)
}

/// Formats the Rule 10 refusal listing usable models (at most `SHORT_LIMIT`).
pub fn name_model_err(agent: &str, usable: &[String]) -> String {
    if usable.is_empty() {
        return format!("Name a model for {agent} (mallee agents {agent}).");
    }
    let shown: Vec<&str> = usable.iter().take(SHORT_LIMIT).map(String::as_str).collect();
    if usable.len() > SHORT_LIMIT {
        format!("Name a model for {agent}: one of {} (more: mallee agents {agent}).", shown.join(", "))
    } else {
        format!("Name a model for {agent}: one of {}.", shown.join(", "))
    }
}

/// Checks a PERSON's start/switch with no model named (Rule 10): uses `last_used` if allowed,
/// otherwise refuses with `"Name a model for <agent>..."`.
pub fn may_start_unnamed_person_in(
    rules: &[Rule],
    agent: &str,
    list: &[crate::agents::Model],
    last_used: Option<&str>,
) -> Result<Started, No> {
    let Some(usable) = unnamed_blocked(rules, agent, list) else {
        return Ok(Started { model: String::new(), rule: None, checked: true });
    };
    if let Some(prev) = last_used.filter(|m| !m.is_empty() && !(agent == "grok" && *m == "default"))
        && let Ok(started) = may_start_in(rules, agent, prev, list, false)
    {
        return Ok(started);
    }
    Err(No::Rule(name_model_err(agent, &usable)))
}

/// Checks a PERSON's start/switch with a supplied model list (never runs an external agent).
pub fn may_start_person_in(
    rules: &[Rule],
    agent: &str,
    model: &str,
    effort: &str,
    list: &[crate::agents::Model],
    last_used: Option<&str>,
) -> Result<Started, No> {
    if model.is_empty() || (agent == "grok" && model == "default") {
        may_start_unnamed_person_in(rules, agent, list, last_used)
    } else {
        may_start_effort_in(rules, agent, model, effort, list, false)
    }
}

/// Models known for `agent` without spawning any external agent command.
pub fn known_models_for(agent: &str) -> Vec<crate::agents::Model> {
    crate::agents::known()
        .into_iter()
        .find(|a| a.name == agent)
        .map(|a| a.models)
        .unwrap_or_default()
}

/// Resolves `raw_model` (and optional `effort` for `agy`) leniently against `list`:
/// - If `list` resolves the name (exact, partial, or `agy` base + effort), enforces rules for that
///   resolved id and returns it.
/// - If it fits several models, refuses only when at least one match is `"never"`.
/// - If `list` doesn't know it, allows it unless `"never"` matches the name itself.
/// - If `list` is empty, refuses when a targeted `"never"` rule applies, or for `pi` when the name
///   has no `/` and any `"never"` rule applies to `pi`.
fn check_lenient_in(
    rules: &[Rule],
    agent: &str,
    raw_model: &str,
    effort: &str,
    list: &[crate::agents::Model],
) -> Result<Started, No> {
    crate::agents::valid_model_name(raw_model).map_err(No::NotOffered)?;
    let model_owned = agy_with_effort(agent, raw_model, effort);
    let model = model_owned.as_str();
    let (base, _) = crate::agents::split_model_suffix(agent, model);
    match crate::agents::resolve_in_list_with_label(agent, model, list) {
        Ok((mut resolved, label, checked)) => {
            allow_model_with_no(rules, agent, &resolved, &label)?;
            let (res_base, _) = crate::agents::split_model_suffix(agent, &resolved);
            if res_base != resolved {
                allow_model_with_no(rules, agent, res_base, &label)?;
            }
            if list.is_empty() && !checked {
                let targeted = rules.iter().any(|r| r.is_never() && r.agent != "*" && glob_match(&r.agent, agent));
                let pi_part = agent == "pi" && !model.contains('/') && agent_has_never(rules, agent);
                if targeted || pi_part {
                    return Err(No::Rule(format!(
                        "{agent}'s model list isn't available to check \"{model}\" against your \"never\" rule in models.toml."
                    )));
                }
            }
            if agent == "agy" {
                if let Some((fam, eff)) = crate::agents::split_agy_effort(&resolved) {
                    let base_label = crate::agents::strip_label_effort(&label, eff);
                    allow_model_with_no(rules, agent, fam, &base_label)?;
                } else if !list.is_empty() {
                    let variants: Vec<&crate::agents::Model> = list
                        .iter()
                        .filter(|m| crate::agents::split_agy_effort(&m.id).is_some_and(|(b, _)| b == resolved))
                        .collect();
                    if !variants.is_empty()
                        && variants.iter().all(|v| rules.iter().any(|r| r.is_never() && r.matches_model(agent, &v.id, &v.label)))
                    {
                        allow_model_with_no(rules, agent, &variants[0].id, &variants[0].label)?;
                    }
                    if !variants.is_empty() {
                        if effort.is_empty() {
                            if variants.iter().any(|v| rules.iter().any(|r| r.is_never() && r.matches_model(agent, &v.id, &v.label))) {
                                let effs: Vec<&str> = variants
                                    .iter()
                                    .filter_map(|v| crate::agents::split_agy_effort(&v.id).map(|(_, e)| e))
                                    .collect();
                                return Err(No::Rule(format!("Name an effort for {resolved}: {}.", effs.join(", "))));
                            }
                        } else {
                            let full_id = format!("{resolved}-{effort}");
                            let full_label = list.iter().find(|m| m.id == full_id).map_or("", |m| m.label.as_str());
                            allow_model_with_no(rules, agent, &full_id, full_label)?;
                            if list.iter().any(|m| m.id == full_id) {
                                resolved = full_id;
                            }
                        }
                    }
                } else if !effort.is_empty() {
                    allow_model_with_no(rules, agent, &format!("{resolved}-{effort}"), "")?;
                }
            }
            Ok(Started { model: resolved, rule: None, checked })
        }
        Err(err) => {
            if err.contains("is several of") {
                let n = base.to_lowercase();
                let any_never = list
                    .iter()
                    .filter(|m| m.id.to_lowercase().contains(&n) || m.label.to_lowercase().contains(&n))
                    .any(|m| rules.iter().any(|r| r.is_never() && r.matches_model(agent, &m.id, &m.label)));
                if any_never {
                    return Err(No::Rule(err));
                }
                return Ok(Started { model: model.to_string(), rule: None, checked: false });
            }
            // Unknown to the list: still refuse explicit "never" hits, otherwise let it through.
            allow_own_model_no(rules, agent, model)?;
            if base != model {
                allow_model_with_no(rules, agent, base, "")?;
            }
            if agent == "agy" && !effort.is_empty() && crate::agents::split_agy_effort(model).is_none() {
                allow_model_with_no(rules, agent, &format!("{model}-{effort}"), "")?;
            }
            Ok(Started { model: model.to_string(), rule: None, checked: false })
        }
    }
}

/// Checks an existing thread's own (or last-used) model without replacing an unlisted id by a
/// partial match:
/// 1. `pi`: checked leniently against `list` (so partial names still hit `"never"`), returning the
///    name as given.
/// 2. `agy`: matches only an exact id or an exact base name whose `<base>-<effort>` variants are
///    in `list` (then checked and returned with its effort ending).
/// 3. All other agents: matches only an exact id in `list`.
/// 4. When not found by (2) or (3): checks `"never"` by the name itself (for `agy`, also with
///    `effort`), and returns the name as given. Without a list, only `pi` (bare name) and `agy`
///    (targeted rule) refuse as unchecked.
fn check_own_in(
    rules: &[Rule],
    agent: &str,
    raw_model: &str,
    effort: &str,
    list: &[crate::agents::Model],
) -> Result<Started, No> {
    crate::agents::valid_model_name(raw_model).map_err(No::NotOffered)?;
    if agent == "pi" {
        let mut started = check_lenient_in(rules, agent, raw_model, effort, list)?;
        started.model = raw_model.to_string();
        return Ok(started);
    }
    let model_owned = agy_with_effort(agent, raw_model, effort);
    let model = model_owned.as_str();
    let (base, _) = crate::agents::split_model_suffix(agent, model);
    if agent == "agy" {
        if list.is_empty() {
            allow_own_model_no(rules, agent, model)?;
            if !effort.is_empty() && crate::agents::split_agy_effort(model).is_none() {
                allow_model_with_no(rules, agent, &format!("{model}-{effort}"), "")?;
            }
            if rules.iter().any(|r| r.is_never() && r.agent != "*" && glob_match(&r.agent, agent)) {
                return Err(No::Rule(format!(
                    "{agent}'s model list isn't available to check \"{model}\" against your \"never\" rule in models.toml."
                )));
            }
            return Ok(Started { model: model.to_string(), rule: None, checked: false });
        }
        let exact = list.iter().any(|m| m.id == model);
        let has_base = list.iter().any(|m| crate::agents::split_agy_effort(&m.id).is_some_and(|(b, _)| b == model));
        if exact || has_base {
            return check_lenient_in(rules, agent, model, effort, list);
        }
        allow_own_model_no(rules, agent, model)?;
        if !effort.is_empty() && crate::agents::split_agy_effort(model).is_none() {
            allow_model_with_no(rules, agent, &format!("{model}-{effort}"), "")?;
        }
        return Ok(Started { model: model.to_string(), rule: None, checked: false });
    }
    if let Some(m) = list.iter().find(|m| m.id == base) {
        allow_model_with_no(rules, agent, &m.id, &m.label)?;
        if base != model {
            allow_model_with_no(rules, agent, model, &m.label)?;
        }
        return Ok(Started { model: model.to_string(), rule: None, checked: true });
    }
    allow_own_model_no(rules, agent, model)?;
    if base != model {
        allow_model_with_no(rules, agent, base, "")?;
    }
    Ok(Started { model: model.to_string(), rule: None, checked: false })
}

/// Checks a start/switch on the terminal's own thread using `agents` (or `agents::known()` when
/// empty), never running an external agent command (Point A).
/// When `current_model` matches `model` (and for `agy` no different effort was named), checks via
/// `check_own_in` so unchecked partial names for `pi` cannot slip past `"never"` while unlisted
/// own models for other agents come back unchanged.
pub fn may_start_session(
    agents: &[crate::agents::AgentInfo],
    agent: &str,
    model: &str,
    effort: &str,
    current_model: Option<&str>,
    last_used: Option<&str>,
) -> Result<Started, No> {
    let rules = load_no()?;
    let known;
    let list: &[crate::agents::Model] = match agents.iter().find(|a| a.name == agent).filter(|a| !a.models.is_empty()) {
        Some(a) => &a.models,
        None => {
            known = known_models_for(agent);
            &known
        }
    };
    let eff_model = agy_with_effort(agent, model, effort);
    if !model.is_empty() && !(agent == "grok" && model == "default") && current_model == Some(model) && eff_model == model {
        return check_own_in(&rules, agent, model, effort, list);
    }
    may_start_person_in(&rules, agent, &eff_model, effort, list, last_used)
}

/// Checks a waiting switch right before it runs: reads `models.toml` anew and uses
/// `known_models_for` without spawning any external agent command.
pub fn may_switch(agent: &str, model: &str, effort: &str, own: Option<&str>) -> Result<Started, No> {
    let rules = load_no()?;
    let list = known_models_for(agent);
    let eff_model = agy_with_effort(agent, model, effort);
    if !model.is_empty() && !(agent == "grok" && model == "default") && own == Some(model) && eff_model == model {
        return check_own_in(&rules, agent, model, effort, &list);
    }
    may_start_person_in(&rules, agent, &eff_model, effort, &list, None)
}

/// Checks a start/switch using cached/known models only (never runs an external agent).
pub fn may_start_known(agent: &str, model: &str, effort: &str, last_used: Option<&str>) -> Result<Started, No> {
    let rules = load_no()?;
    let list = known_models_for(agent);
    may_start_person_in(&rules, agent, model, effort, &list, last_used)
}

/// Checks an AGENT's or FILE's start (`sub start`, review pass, factory) with Rule 10.
pub fn may_start_agent_in(
    rules: &[Rule],
    agent: &str,
    model: &str,
    effort: &str,
    list: &[crate::agents::Model],
) -> Result<Started, No> {
    if model.is_empty() || (agent == "grok" && model == "default") {
        if let Some(usable) = unnamed_blocked(rules, agent, list) {
            return Err(No::Rule(name_model_err(agent, &usable)));
        }
        return Ok(Started { model: String::new(), rule: None, checked: true });
    }
    may_start_effort_in(rules, agent, model, effort, list, false)
}

/// THE question before any start or switch, with optional effort (CLI commands only; may run the
/// agent for its list). On the terminal's own thread, use [`may_start_session`] or [`may_start_known`].
pub fn may_start_effort(agent: &str, model: &str, effort: &str, anyway: bool) -> Result<Started, No> {
    let rules = load_no()?;
    if model.is_empty() {
        return Ok(Started { model: String::new(), rule: None, checked: true });
    }
    let list = crate::agents::models_for(agent);
    may_start_effort_in(&rules, agent, model, effort, &list, anyway)
}

/// THE question before any start or switch (CLI commands only; may run the agent for its list).
/// On the terminal's own thread, use [`may_start_session`] or [`may_start_known`].
pub fn may_start(agent: &str, model: &str, anyway: bool) -> Result<Started, No> {
    may_start_effort(agent, model, "", anyway)
}

/// Checks words typed as `/model <name> [effort]` against `rules` and `list`.
/// - `default` counts as no name (refused only where Rule 10 says so).
/// - Ambiguous matches are refused only when at least one matching model is `"never"`.
/// - For `agy`, an explicit effort replaces any suffix on `<name>`, and no effort refuses if any
///   variant of `<name>` is `"never"`.
/// - A name not in `list` still passes `"never"` checks, then goes through to the agent.
pub fn check_slash_model_in(
    rules: &[Rule],
    agent: &str,
    text: &str,
    list: &[crate::agents::Model],
) -> Result<(), String> {
    let trimmed = text.trim_start();
    let Some(rest) = trimmed.strip_prefix("/model") else {
        return Ok(());
    };
    if rest.is_empty() || !rest.chars().next().is_some_and(char::is_whitespace) {
        return Ok(());
    }
    let mut parts = rest.split_whitespace();
    let Some(raw_model) = parts.next() else {
        return Ok(());
    };
    crate::agents::valid_model_name(raw_model)?;
    if raw_model == "default" {
        return unnamed_blocked(rules, agent, list).map_or(Ok(()), |u| Err(name_model_err(agent, &u)));
    }
    let effort = parts.next().unwrap_or("");
    check_lenient_in(rules, agent, raw_model, effort, list).map(|_| ()).map_err(String::from)
}

/// Refuses words sent as a `/model <name>` command (with any whitespace, including `\n`) if
/// [`check_slash_model_in`] refuses that model. Only words starting with `/model <name>` read
/// `models.toml` or the cached model list; all other messages return `Ok(())` at once.
pub fn check_slash_model(agent: &str, text: &str) -> Result<(), String> {
    let trimmed = text.trim_start();
    let Some(rest) = trimmed.strip_prefix("/model") else {
        return Ok(());
    };
    if rest.is_empty() || !rest.chars().next().is_some_and(char::is_whitespace) {
        return Ok(());
    }
    if rest.split_whitespace().next().is_none() {
        return Ok(());
    }
    let rules = load()?;
    let list = known_models_for(agent);
    check_slash_model_in(&rules, agent, text, &list)
}

/// At most [`SHORT_LIMIT`] models of one agent, in [`catalog`] order (with a rule of the person's,
/// the default, used last with the latest first, the agent's own order, `"never"` ones last),
/// and how many are left out.
pub fn short(agent: &CatalogAgent) -> (Vec<&CatalogModel>, usize) {
    let cap = SHORT_LIMIT.min(agent.models.len());
    (agent.models.iter().take(cap).collect(), agent.models.len() - cap)
}

/// Builds catalog entries with rules applied and models ordered: ruled usable, default,
/// recently used (latest first; `recent` is oldest first, as in `Session::recent`), the agent's
/// own order, then ruled never. For `agy`, splits `<name>-<effort>` variants into one `<name>`
/// entry whose `efforts` exclude any single effort blocked by `"never"`, and matches full ids in
/// `recent` against `<name>`.
pub fn catalog(agents: &[crate::agents::AgentInfo], rules: &[Rule], recent: &[(String, String)]) -> Vec<CatalogAgent> {
    agents
        .iter()
        .map(|a| {
            let agent_usable = a.installed;
            let agent_why = (!agent_usable).then(|| "not installed".to_string());
            let agent_until: Option<String> = None;
            let is_agy = a.name == "agy";
            let source_models = if is_agy { crate::agents::group_agy_models(&a.models) } else { a.models.clone() };
            let mut models: Vec<(usize, usize, CatalogModel)> = source_models
                .iter()
                .enumerate()
                .map(|(idx, m)| {
                    let mut rule = rule_for_model(rules, &a.name, &m.id, &m.label);
                    let mut efforts = m.efforts.clone();
                    let mut all_efforts_never = false;
                    let mut first_effort_never: Option<&Rule> = None;
                    if is_agy && let Some(ref mut effs) = efforts && !effs.is_empty() && !rule.is_some_and(Rule::is_never) {
                        let before = effs.len();
                        let mut kept = Vec::with_capacity(before);
                        for eff in effs.iter() {
                            let full_id = format!("{}-{eff}", m.id);
                            let full_label = a.models.iter().find(|raw| raw.id == full_id).map_or("", |raw| raw.label.as_str());
                            if let Some(r) = rule_for_model(rules, &a.name, &full_id, full_label) && r.is_never() {
                                if first_effort_never.is_none() {
                                    first_effort_never = Some(r);
                                }
                            } else {
                                kept.push(eff.clone());
                            }
                        }
                        if kept.is_empty() && before > 0 {
                            all_efforts_never = true;
                            rule = first_effort_never;
                        }
                        *effs = kept;
                    }
                    let never = rule.is_some_and(Rule::is_never) || all_efforts_never;
                    let rule_text = rule.map(|r| r.text.clone()).unwrap_or_default();
                    let (usable, why, until) = if never {
                        (false, format!("your rule: {rule_text}"), None)
                    } else if !agent_usable {
                        (false, agent_why.clone().unwrap_or_default(), agent_until.clone())
                    } else {
                        (true, String::new(), None)
                    };
                    let recent_pos = recent.iter().rev().position(|(ra, rm)| {
                        if ra != &a.name {
                            return false;
                        }
                        if rm == &m.id {
                            return true;
                        }
                        is_agy && crate::agents::split_agy_effort(rm).is_some_and(|(base, _)| base == m.id)
                    });
                    let bucket = if never {
                        4
                    } else if !rule_text.is_empty() {
                        0
                    } else if m.default {
                        1
                    } else if recent_pos.is_some() {
                        2
                    } else {
                        3
                    };
                    let secondary = if bucket == 2 { recent_pos.unwrap_or(idx) } else { idx };
                    let (about, about_from, about_on) = if !m.about.is_empty() {
                        (m.about.clone(), m.about_from.clone(), m.about_on.clone())
                    } else if let Some((text, date)) = mallee_about(&a.name, &m.id) {
                        (text.to_string(), "mallee".to_string(), date.to_string())
                    } else {
                        (String::new(), String::new(), String::new())
                    };
                    (
                        bucket,
                        secondary,
                        CatalogModel {
                            id: m.id.clone(),
                            label: m.label.clone(),
                            efforts,
                            effort: m.effort.clone(),
                            about,
                            about_from,
                            about_on,
                            context: m.context,
                            retires: m.retires.clone(),
                            default: m.default,
                            rule: rule_text,
                            usable,
                            why,
                            until,
                        },
                    )
                })
                .collect();
            models.sort_by_key(|(bucket, secondary, _)| (*bucket, *secondary));
            CatalogAgent {
                name: a.name.clone(),
                installed: a.installed,
                model: a.model.clone(),
                efforts: a.efforts.clone(),
                usable: agent_usable,
                why: agent_why,
                until: agent_until,
                switches: crate::agents::switches(&a.name),
                models: models.into_iter().map(|(_, _, m)| m).collect(),
                more: 0,
            }
        })
        .collect()
}

/// The catalog under the person's rules as they are now. A file that can't be read leaves nothing usable, and says why.
pub fn catalog_now(agents: &[crate::agents::AgentInfo], recent: &[(String, String)]) -> Vec<CatalogAgent> {
    let why = match load() {
        Ok(rules) => return catalog(agents, &rules, recent),
        Err(why) => why,
    };
    let mut entries = catalog(agents, &[], recent);
    for a in &mut entries {
        a.usable = false;
        a.why = Some(why.clone());
        for m in &mut a.models {
            m.usable = false;
            m.why = why.clone();
        }
    }
    entries
}

/// Marks agents and models at their plan limit using `lookup(agent, model)` returning
/// `(words, until_rfc3339, known_end)`.
/// - A known-end limit sets `usable: false`, `why`, and `until`.
/// - An unknown-end limit sets `why` (and leaves `until: None`) while keeping `usable: true`
///   (marks without forbidding).
/// - Uninstalled agents, broken `models.toml` entries, and `"never"` rules keep their own `why`.
pub fn mark_limits_with(
    entries: &mut [CatalogAgent],
    mut lookup: impl FnMut(&str, &str) -> Option<(String, Option<String>, bool)>,
) {
    for a in entries.iter_mut() {
        if !a.installed || a.why.as_deref().is_some_and(|w| w.starts_with("models.toml:")) {
            continue;
        }
        let agent_limit = lookup(&a.name, "");
        if let Some((words, until, known_end)) = &agent_limit {
            a.why = Some(words.clone());
            a.until = until.clone();
            if *known_end {
                a.usable = false;
            }
        }
        for m in &mut a.models {
            if !m.usable && m.why.starts_with("your rule:") {
                continue;
            }
            let model_limit = lookup(&a.name, &m.id);
            match (model_limit, &agent_limit) {
                (Some((w, u, true)), _) => {
                    m.usable = false;
                    m.why = w;
                    m.until = u;
                }
                (_, Some((w, u, true))) => {
                    m.usable = false;
                    m.why = w.clone();
                    m.until = u.clone();
                }
                (Some((w, u, false)), _) => {
                    m.why = w;
                    m.until = u;
                }
                (_, Some((w, u, false))) => {
                    m.why = w.clone();
                    m.until = u.clone();
                }
                (None, None) => {}
            }
        }
    }
}

/// Whether one of these is reached for this model with no end known.
fn endless(limits: &[mallee_threads::usage::Limit], model: &str) -> bool {
    limits.iter().any(|l| l.reached && l.resets_at.is_none() && l.account.is_empty() && l.holds_for(model))
}

/// Marks agents and models at their plan limit via [`crate::acts::at_limit`] (forbidding known-end
/// limits) and `usage::limits` (marking unknown-end reached limits without forbidding), with no new
/// file reader. Reads agent files: call off the terminal's screen thread.
pub fn mark_limits(entries: &mut [CatalogAgent]) {
    mark_limits_with(entries, |agent, model| {
        if let Some((words, ends)) = crate::acts::at_limit(agent, "", model) {
            return Some((words, Some(crate::types::rfc3339(ends)), true));
        }
        endless(&mallee_threads::usage::limits(agent), model).then(|| (format!("{}, end not known", crate::sub::LIMIT), None, false))
    });
}

/// Formats a single model's detail text (`about`, `default`, `retires`, `rule`, limit `why`).
pub fn model_detail(m: &CatalogModel) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !m.about.is_empty() {
        parts.push(m.about.clone());
    }
    if m.default {
        parts.push("default".to_string());
    }
    if !m.retires.is_empty() {
        let day = m.retires.get(..10).filter(|d| d.as_bytes().get(4) == Some(&b'-') && d.as_bytes().get(7) == Some(&b'-')).unwrap_or(&m.retires);
        parts.push(format!("retires {day}"));
    }
    if !m.rule.is_empty() {
        if m.usable {
            parts.push(m.rule.clone());
        } else {
            parts.push(format!("{} (your rule)", m.rule));
        }
    }
    if !m.why.is_empty() && !m.why.starts_with("your rule:") && m.why != "not installed" {
        parts.push(m.why.clone());
    }
    parts.join("  · ")
}

/// Formats agents and models for `mallee agents` and MCP `models`.
/// When `only` is `None`, shows installed agents with at most `limit` models each.
/// When `only` is `Some(name)`, shows every model of that agent.
pub fn format_catalog(agents: &[CatalogAgent], only: Option<&str>, words: &str, limit: usize) -> String {
    let needles: Vec<String> = words.to_lowercase().split_whitespace().map(str::to_string).collect();
    let matches_words = |agent: &str, m: &CatalogModel| {
        if needles.is_empty() {
            return true;
        }
        let hay = format!("{agent} {} {} {} {}", m.id, m.label, m.about, m.rule).to_lowercase();
        needles.iter().all(|w| hay.contains(w))
    };
    let mut out = String::new();
    for a in agents {
        if let Some(target) = only {
            if a.name != target {
                continue;
            }
        } else if !a.installed {
            continue;
        }
        let filtered: Vec<&CatalogModel> = a.models.iter().filter(|m| matches_words(&a.name, m)).collect();
        if !needles.is_empty() && filtered.is_empty() {
            continue;
        }
        if filtered.is_empty() {
            if only.is_some() {
                if !a.installed {
                    out.push_str(&format!("{}: not installed\n", a.name));
                } else {
                    match a.why.as_deref() {
                        Some(why) => out.push_str(&format!("{:<9} (no models listed)  {why}\n", a.name)),
                        None => out.push_str(&format!("{:<9} (no models listed)\n", a.name)),
                    }
                }
            } else {
                match a.why.as_deref() {
                    Some(why) => out.push_str(&format!("{:<9} {why}\n", a.name)),
                    None => out.push_str(&format!("{}\n", a.name)),
                }
            }
            continue;
        }
        let cap = if only.is_some() || !needles.is_empty() { filtered.len() } else { limit.min(filtered.len()) };
        let shown = &filtered[..cap];
        let hidden = filtered.len() - cap;
        let width = shown.iter().map(|m| m.id.len()).max().unwrap_or(0).max(12);
        for (i, m) in shown.iter().enumerate() {
            let lead = if i == 0 { format!("{:<9}", a.name) } else { "         ".to_string() };
            let detail = model_detail(m);
            if detail.is_empty() {
                out.push_str(&format!("{lead}{}\n", m.id));
            } else {
                out.push_str(&format!("{lead}{:<width$}  {detail}\n", m.id));
            }
        }
        if hidden > 0 {
            out.push_str(&format!("         {hidden} more: mallee agents {}\n", a.name));
        }
    }
    out
}

/// Runs `mallee agents [<agent>] [--json]`.
pub fn run_cli(args: &[String]) -> Result<(), String> {
    let json_out = args.iter().any(|a| a == "--json");
    let only = args.iter().find(|a| !a.starts_with('-')).map(String::as_str);
    let all = crate::agents::all();
    let rules = load()?;
    let mut entries = catalog(&all, &rules, &[]);
    mark_limits(&mut entries);
    if let Some(name) = only {
        if !entries.iter().any(|a| a.name == name) {
            return Err(format!("mallee agents: no agent {name} (one of {})", crate::agents::AGENTS.join(", ")));
        }
        entries.retain(|a| a.name == name);
    }
    if json_out {
        println!("{}", serde_json::to_string_pretty(&entries).map_err(|e| e.to_string())?);
    } else {
        print!("{}", format_catalog(&entries, only, "", SHORT_LIMIT));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_matching_is_case_insensitive() {
        assert!(glob_match("*fable*", "fable"));
        assert!(glob_match("*fable*", "anthropic/claude-FABLE-5"));
        assert!(glob_match("gemini-helium-*", "gemini-helium-high"));
        assert!(!glob_match("gemini-helium-*", "gemini-neon-high"));
        assert!(glob_match("shop-*", "shop-"));
        assert!(glob_match("*", "anything"));
        assert!(glob_match("exact", "EXACT"));
        assert!(!glob_match("exact", "exact-2"));
    }

    #[test]
    fn parses_rules_and_rejects_bad_entries() {
        let rules = parse_rules(
            r#"
            "*:*fable*" = "never"
            "agy:gemini-helium-*" = "first choice for shop code"
            "codex:gpt-6.3-astra" = "only for review"
            "#,
        )
        .unwrap();
        assert_eq!(rules.len(), 3);
        assert!(rules[0].is_never());
        assert!(!rules[1].is_never());
        assert!(parse_rules(r#"fable = "never""#).is_err());
        assert!(parse_rules(r#"":*fable*" = "never""#).is_err());
        assert!(parse_rules(r#""claude:" = "never""#).is_err());
        assert!(parse_rules(r#""claude:fable" = true"#).is_err());
        assert!(parse_rules("not toml = [").is_err());
    }

    #[test]
    fn own_prices_and_plans_stand_under_the_rules_and_swallow_none() {
        let text = r#"
            "claude:*fable*" = "never"
            [prices."glm-6"]
            input = 1
            cached = 0.25
            output = 4.5
            [prices]
            "local/fast" = { input = 0, output = 0 }
            dear = { input = 1, output = "much" }
            typo = { input = 1, outputs = 1 }
            [plans]
            claude = 100
            codex = ""
            bakery = 5
        "#;
        assert!(parse_rules(text).unwrap().iter().all(|r| r.is_never()) && parse_rules(text).unwrap().len() == 1);
        let own = parse_own(text);
        let price = |model: &str, input, cached, output| OwnPrice { model: model.into(), input, cached, cache_write: input, output };
        assert_eq!(own.prices, [price("glm-6", 1.0, 0.25, 4.5), price("local/fast", 0.0, 0.0, 0.0)]);
        assert_eq!(own.plans.into_iter().collect::<Vec<_>>(), [("claude".to_string(), 100.0)]);
        assert_eq!(own.wrong.as_deref(), Some("models.toml: the price of dear, typo, bakery can't be read and is left out."));
        for under in ["[plans]\nclaude = 100\n\"claude:opus\" = \"never\"", "[prices.glm-6]\ninput = 1\noutput = 2\n\"claude:opus\" = \"never\""] {
            assert!(parse_rules(under).is_err_and(|e| e.contains("\"claude:opus\" must stand above [p")), "{under}");
        }
        assert_eq!((parse_own(""), parse_own("[plans").wrong.as_deref()), (Own::default(), Some(UNREAD)));
    }

    #[test]
    fn never_always_wins_and_is_enforced_across_agents() {
        let rules = parse_rules(
            r#"
            "*:*" = "general shop note"
            "*:*fable*" = "never"
            "claude:fable" = "still never"
            "agy:gemini-helium-*" = "first choice for shop code"
            "#,
        )
        .unwrap();
        assert_eq!(allow_with(&rules, "claude", "fable"), Err("claude fable: never (your rule in models.toml).".into()));
        assert_eq!(allow_with(&rules, "opencode", "anthropic/fable-4"), Err("opencode anthropic/fable-4: never (your rule in models.toml).".into()));
        assert_eq!(allow_with(&rules, "pi", "anthropic/claude-fable"), Err("pi anthropic/claude-fable: never (your rule in models.toml).".into()));
        // Rule 1: never followed by :, ,, ., or space, said back in the person's own words.
        let own = parse_rules(
            r#"
            "claude:fable" = "NEVER: too expensive"
            "codex:shop-never" = "never, ask first"
            "grok:shop-word" = "nevermind just a note"
            "#,
        )
        .unwrap();
        assert!(own[0].is_never() && own[1].is_never() && !own[2].is_never());
        assert_eq!(allow_with(&own, "claude", "fable"), Err("claude fable: NEVER: too expensive (your rule in models.toml).".into()));
        // Rule 5: short rule claude:fable stops claude-fable-5-2, and label matching works.
        assert!(allow_with(&own, "claude", "claude-fable-5-2").is_err());
        assert!(own[0].matches_model("claude", "short-id", "Fable"));
        // Rule 4: unsafe names refused even without rules.
        assert!(allow_with(&[], "claude", "-x").is_err());
        assert!(allow_with(&[], "claude", "a b").is_err());
        assert!(allow_with(&[], "claude", "a\nb").is_err());
        // may_start_in: resolves label/substring, catches best, claude full <-> short, and label-only never.
        use crate::agents::Model;
        let claude = [
            Model { id: "opus".into(), label: "Opus".into(), ..Model::default() },
            Model { id: "sonnet".into(), label: "Sonnet".into(), ..Model::default() },
            Model { id: "fable".into(), label: "Fable".into(), ..Model::default() },
        ];
        let pi = [Model { id: "anthropic/shop-fast".into(), label: "Shop Fast Label".into(), ..Model::default() }];
        let label_rule = parse_rules(r#""pi:Shop Fast Label" = "never""#).unwrap();
        assert!(may_start_in(&label_rule, "pi", "shop-fast", &pi, false).is_err());
        let fable_star = parse_rules(r#""*:*fable*" = "never""#).unwrap();
        assert!(may_start_in(&fable_star, "claude", "best", &claude, false).is_err());
        assert!(may_start_in(&fable_star, "claude", "fable", &claude, false).is_err());
        assert!(may_start_in(&fable_star, "claude", "opus[1m]", &claude, false).is_ok());
        let pi_fab = [Model { id: "anthropic/claude-fable-5".into(), label: "Fable 5".into(), ..Model::default() }];
        assert!(may_start_in(&fable_star, "pi", "fab", &pi_fab, false).is_err());
        // Reverse claude family match: full rule stops short alias and best.
        let full_rule = parse_rules(r#""claude:claude-fable-5-2" = "never""#).unwrap();
        assert!(may_start_in(&full_rule, "claude", "fable", &claude, false).is_err());
        assert!(may_start_in(&full_rule, "claude", "best", &claude, false).is_err());
        assert!(may_start_in(&full_rule, "claude", "opus", &claude, false).is_ok());
        let prefix_rule = parse_rules(r#""claude:claude-fable*" = "never""#).unwrap();
        assert!(may_start_in(&prefix_rule, "claude", "fable", &claude, false).is_err());
        assert!(may_start_in(&prefix_rule, "claude", "best", &claude, false).is_err());
        // Distinct full versions do not block each other.
        assert!(may_start_in(&full_rule, "claude", "claude-fable-5-1", &claude, false).is_ok());
        // check_slash_model rejects /model <never> and leaves ordinary words alone.
        assert!(check_slash_model("claude", "please read /model fable docs").is_ok());
        assert!(check_slash_model("claude", "/models").is_ok());
        assert!(allow_with(&rules, "claude", "opus").is_ok());
        assert!(allow_with(&rules, "claude", "").is_ok());
        assert!(agent_has_never(&rules, "claude"));
        assert!(agent_has_never(&rules, "grok"));
        assert_eq!(rule_for(&rules, "agy", "gemini-helium-high").map(|r| r.text.as_str()), Some("first choice for shop code"));
        assert_eq!(rule_for(&rules, "claude", "fable").map(|r| r.text.as_str()), Some("never"));
        assert_eq!(rule_for(&rules, "codex", "gpt-6-luna").map(|r| r.text.as_str()), Some("general shop note"));
    }

    #[test]
    fn missing_file_allows_and_invalid_file_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_from(&dir.path().join("missing.toml")).unwrap().is_empty());
        let bad = dir.path().join("models.toml");
        std::fs::write(&bad, "bad = [").unwrap();
        assert!(load_from(&bad).is_err());
    }

    #[test]
    fn check_slash_model_skips_rules_for_ordinary_words() {
        if std::env::var_os("MALLEE_SLASH_BROKEN_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let cfg = home.path().join("mallee");
            std::fs::create_dir_all(&cfg).unwrap();
            std::fs::write(cfg.join("models.toml"), "bad = [\n").unwrap();
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "models::tests::check_slash_model_skips_rules_for_ordinary_words", "--nocapture"])
                .env("MALLEE_SLASH_BROKEN_TEST", "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path())
                .env("XDG_CACHE_HOME", home.path().join("cache"))
                .env("CODEX_HOME", home.path().join("codex"))
                .output()
                .unwrap();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        assert!(check_slash_model("claude", "go on").is_ok());
        assert!(check_slash_model("claude", "/models").is_ok());
        assert!(check_slash_model("claude", "/model").is_ok());
        assert!(matches!(check_slash_model("claude", "/model sonnet"), Err(e) if e.contains("models.toml")));
    }

    #[test]
    fn every_door_refuses_never_models() {
        use crate::agents::{AgentInfo, Model};
        use crate::session::{Hand, Msg, Session};
        use std::process::Command;
        use std::sync::{Arc, Mutex, mpsc};
        if std::env::var_os("MALLEE_MODELS_DOOR_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let cfg = home.path().join("mallee");
            std::fs::create_dir_all(&cfg).unwrap();
            std::fs::write(
                cfg.join("models.toml"),
                r#"
                "*:*fable*" = "never"
                "claude:claude-opus-5-6" = "never"
                "claude:haiku" = "never: shop test"
                "#,
            )
            .unwrap();
            use std::os::unix::fs::PermissionsExt;
            let tmux_dir = home.path().join("tmux");
            std::fs::create_dir_all(&tmux_dir).unwrap();
            let fake_bin = home.path().join("bin");
            std::fs::create_dir_all(&fake_bin).unwrap();
            for stub in ["claude", "codex", "agy", "grok", "opencode", "pi"] {
                let p = fake_bin.join(stub);
                std::fs::write(&p, "#!/bin/sh\ncase \"$1\" in models|--list-models) exit 1;; esac\nexec sleep 60\n").unwrap();
                let mut perms = std::fs::metadata(&p).unwrap().permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(&p, perms).unwrap();
            }
            let path = format!("{}:{}", fake_bin.display(), std::env::var("PATH").unwrap_or_default());
            struct KillTmux(std::path::PathBuf);
            impl Drop for KillTmux {
                fn drop(&mut self) {
                    let _ = Command::new("tmux")
                        .arg("kill-server")
                        .env("TMUX_TMPDIR", &self.0)
                        .env_remove("TMUX")
                        .env_remove("TMUX_PANE")
                        .env_remove("MALLEE_MUX_TMUX_SOCKET")
                        .output();
                }
            }
            let _guard = KillTmux(tmux_dir.clone());
            let mut run = Command::new(std::env::current_exe().unwrap());
            run.args(["--exact", "models::tests::every_door_refuses_never_models", "--nocapture"])
                .current_dir(home.path())
                .env("MALLEE_MODELS_DOOR_TEST", "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path())
                .env("XDG_DATA_HOME", home.path())
                .env("XDG_CACHE_HOME", home.path().join("cache"))
                .env("CODEX_HOME", home.path().join("codex"))
                .env("PATH", path)
                .env("TMUX_TMPDIR", &tmux_dir);
            for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX_TMUX_SOCKET", "CLAUDE_CONFIG_DIR"] {
                run.env_remove(var);
            }
            let out = run.output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
            return;
        }
        let root = std::env::current_dir().unwrap();
        let make = |agent: &str, model: &str| {
            let (tx, rx) = mpsc::channel();
            let mut s = Session::new(root.clone(), agent.into(), Arc::new(Mutex::new(Default::default())), tx, mpsc::channel().1);
            s.model = model.into();
            (s, rx)
        };
        // First start: sets note AND sends Msg::SendFailed (never hangs delivery::start or leaves pending).
        let (mut s, rx) = make("claude", "fable");
        s.start(Some("hi"));
        assert!(s.note.contains("never"), "{}", s.note);
        assert!(matches!(rx.try_recv(), Ok(Msg::SendFailed(_, why)) if why.contains("never")));
        // switch_model catches best and full-version rule.
        let (mut s, _) = make("claude", "sonnet");
        s.switch_model("best", None);
        assert!(s.note.contains("never") && s.model == "sonnet", "{}", s.note);
        s.note.clear();
        s.switch_model("opus", None);
        assert!(s.note.contains("never") && s.model == "sonnet", "{}", s.note);
        // hand from codex to claude fable is refused before touching hand_next.
        let (mut s, _) = make("codex", "gpt-6-luna");
        s.hand("claude", Some("fable"), None);
        assert!(s.note.contains("never") && s.hand_next.is_none(), "{}", s.note);
        // fork to claude fable is refused before touching hand_next.
        let (mut s, _) = make("claude", "sonnet");
        s.fork(Some("claude"), Some("fable"), None, None);
        assert!(s.note.contains("never") && s.hand_next.is_none(), "{}", s.note);
        // hand_now refuses BEFORE writing handoff file or starting recap.
        let (mut s, rx) = make("claude", "fable");
        let h = Hand {
            from: "codex".into(),
            id: "c1".into(),
            turns: vec![crate::types::Turn { kind: "asked".into(), text: "shop question".into(), ..Default::default() }],
            was: ("codex".into(), "gpt-6-luna".into(), String::new()),
            fork: false,
        };
        s.hand_now(h, "go on");
        assert!(s.note.contains("never") && !s.recapping && s.hand_next.is_some(), "{}", s.note);
        assert!(matches!(rx.try_recv(), Ok(Msg::SendFailed(_, why)) if why.contains("never")));
        assert!(!root.join(".mallee").exists());
        // serve::choice refuses never and allows sonnet.
        let agents = vec![AgentInfo {
            name: "claude".into(),
            installed: true,
            models: vec![
                Model { id: "fable".into(), label: "Fable".into(), ..Model::default() },
                Model { id: "sonnet".into(), label: "Sonnet".into(), ..Model::default() },
            ],
            ..Default::default()
        }];
        let refused = crate::serve::choice(&agents, &serde_json::json!({"agent": "claude", "model": "fable", "effort": ""}));
        assert!(refused.is_err());
        let ok = crate::serve::choice(&agents, &serde_json::json!({"agent": "claude", "model": "sonnet", "effort": ""}));
        assert!(ok.is_ok());
        // /model typed as words is refused for never, best, and newline separator (Point G).
        assert!(check_slash_model("claude", "/model fable").is_err());
        assert!(check_slash_model("claude", "/model best").is_err());
        assert!(check_slash_model("claude", "/model\nfable").is_err());
        assert!(check_slash_model("claude", "look at /model fable").is_ok());
        // Point C: thread's own hidden model skips list lookup (e.g. `/effort high`).
        let (mut s, _) = make("codex", "hidden-shop-model");
        s.agents = vec![AgentInfo {
            name: "codex".into(),
            installed: true,
            models: vec![Model { id: "gpt-6-luna".into(), label: "GPT-6 Luna".into(), ..Model::default() }],
            ..Default::default()
        }];
        s.switch_model("hidden-shop-model", Some("high"));
        // (no agent runs here to be told: that is what it says, and nothing of the list or a rule)
        assert!(s.note.contains("isn't running"), "{}", s.note);
        // Point D: serve::choice uses the list it holds, not models_for.
        let custom_codex = vec![AgentInfo {
            name: "codex".into(),
            installed: true,
            models: vec![Model { id: "astra".into(), label: "Astra".into(), ..Model::default() }],
            ..Default::default()
        }];
        assert!(crate::serve::choice(&custom_codex, &serde_json::json!({"agent": "codex", "model": "astra", "effort": ""})).is_ok());
        // Point E: remote model checks rule only, not this machine's list.
        assert!(allow_with(&load().unwrap(), "codex", "remote-only-shop-model").is_ok());
        assert!(allow_with(&load().unwrap(), "claude", "fable").is_err());
        // Point B: empty list with targeted agent never refuses unresolvable name.
        let pi_rule = parse_rules(r#""pi:*fable*" = "never""#).unwrap();
        assert!(may_start_in(&pi_rule, "pi", "fab", &[], false).is_err());
        // Point F: wildcard patterns `*-fable-5*` and `claude-*`, plus `best` -> opus and `opusplan`.
        let star_fable = parse_rules(r#""claude:*-fable-5*" = "never""#).unwrap();
        assert!(may_start_in(&star_fable, "claude", "fable", &agents[0].models, false).is_err());
        assert!(may_start_in(&star_fable, "claude", "best", &agents[0].models, false).is_err());
        let star_all = parse_rules(r#""claude:claude-*" = "never""#).unwrap();
        assert!(may_start_in(&star_all, "claude", "fable", &agents[0].models, false).is_err());
        assert!(may_start_in(&star_all, "claude", "best", &agents[0].models, false).is_err());
        let opus_never = parse_rules(r#""claude:opus" = "never""#).unwrap();
        let claude_full = [
            Model { id: "opus".into(), label: "Opus".into(), ..Model::default() },
            Model { id: "sonnet".into(), label: "Sonnet".into(), ..Model::default() },
            Model { id: "fable".into(), label: "Fable".into(), ..Model::default() },
        ];
        assert!(may_start_in(&opus_never, "claude", "best", &claude_full, false).is_err());
        assert!(may_start_in(&opus_never, "claude", "opusplan", &claude_full, false).is_err());
        // (it plans on opus, which the rules here refuse by its full name; one on fable alone leaves it)
        assert!(may_start_in(&load().unwrap(), "claude", "opusplan", &claude_full, false).is_err());
        assert!(may_start_in(&star_fable, "claude", "opusplan", &claude_full, false).is_ok());
        // recap respects haiku never rule without running claude.
        assert!(crate::recap::write_text(crate::recap::Kind::Whole, "shop text".into()).is_none());
        // Rule 10: unnamed start on claude with no remembered model refuses with "Name a model" and sends SendFailed.
        let (mut s, rx) = make("claude", "");
        s.start(Some("shop words"));
        assert!(s.note.starts_with("Name a model for claude"), "{}", s.note);
        assert!(matches!(rx.try_recv(), Ok(Msg::SendFailed(_, why)) if why.starts_with("Name a model for claude")));
        // Rule 10: fork with same agent keeps the thread's own model (sonnet).
        let (mut s, _) = make("claude", "sonnet");
        s.fork(None, None, None, None);
        assert!(s.hand_next.is_some() && !s.note.contains("Name a model"), "{}", s.note);
        // Must 2: hand_now accepts the thread's own hidden model when agent matches h.was.0.
        let (mut s, rx) = make("codex", "hidden-shop-model");
        s.agents = vec![AgentInfo {
            name: "codex".into(),
            installed: true,
            models: vec![Model { id: "gpt-6-luna".into(), label: "GPT-6 Luna".into(), ..Model::default() }],
            ..Default::default()
        }];
        let h_own = Hand {
            from: "codex".into(),
            id: "c2".into(),
            turns: vec![],
            was: ("codex".into(), "hidden-shop-model".into(), String::new()),
            fork: true,
        };
        s.hand_now(h_own, "carry on");
        assert!(!s.note.contains("has no model"), "{}", s.note);
        assert!(s.pending.is_some() && s.starting.is_some());
        drop(rx);
        // Must 2: start and warm_up accept last_used hidden model without "has no model".
        let (mut s, _) = make("codex", "hidden-shop-model");
        s.agents = vec![AgentInfo {
            name: "codex".into(),
            installed: true,
            models: vec![Model { id: "gpt-6-luna".into(), label: "GPT-6 Luna".into(), ..Model::default() }],
            ..Default::default()
        }];
        s.recent.push(("codex".into(), "hidden-shop-model".into()));
        s.start(Some("hi"));
        assert!(!s.note.contains("has no model") && s.starting.is_some(), "{}", s.note);
        let (mut s, _) = make("codex", "hidden-shop-model");
        s.agents = vec![AgentInfo {
            name: "codex".into(),
            installed: true,
            models: vec![Model { id: "gpt-6-luna".into(), label: "GPT-6 Luna".into(), ..Model::default() }],
            ..Default::default()
        }];
        s.recent.push(("codex".into(), "hidden-shop-model".into()));
        s.warm_up();
        assert!(s.warm.is_some());
        // Must 5: agy name + effort enforced across switch_model, hand, fork, serve::choice.
        let agy_info = vec![AgentInfo {
            name: "agy".into(),
            installed: true,
            efforts: vec!["low".into(), "high".into()],
            models: vec![
                Model { id: "gemini-4-carbon-low".into(), label: "Gemini 4 Carbon (Low)".into(), ..Model::default() },
                Model { id: "gemini-4-carbon-high".into(), label: "Gemini 4 Carbon (High)".into(), ..Model::default() },
            ],
            ..Default::default()
        }];
        let agy_cfg = root.join("mallee/models.toml");
        std::fs::write(
            &agy_cfg,
            r#"
            "*:*fable*" = "never"
            "claude:claude-opus-5-6" = "never"
            "claude:haiku" = "never: shop test"
            "codex:gpt-6-luna" = "never"
            "agy:gemini-4-carbon-high" = "never"
            "#,
        )
        .unwrap();
        let (mut s, _) = make("agy", "gemini-4-carbon-low");
        s.agents = agy_info.clone();
        s.switch_model("gemini-4-carbon", Some("high"));
        assert!(s.note.contains("never") && s.model == "gemini-4-carbon-low", "{}", s.note);
        let (mut s, _) = make("claude", "sonnet");
        s.agents = agy_info.clone();
        s.hand("agy", Some("gemini-4-carbon"), Some("high"));
        assert!(s.note.contains("never") && s.hand_next.is_none(), "{}", s.note);
        let (mut s, _) = make("claude", "sonnet");
        s.agents = agy_info.clone();
        s.fork(Some("agy"), Some("gemini-4-carbon"), Some("high"), None);
        assert!(s.note.contains("never") && s.hand_next.is_none(), "{}", s.note);
        assert!(crate::serve::choice(&agy_info, &serde_json::json!({"agent": "agy", "model": "gemini-4-carbon", "effort": "high"})).is_err());
        assert_eq!(
            crate::serve::choice(&agy_info, &serde_json::json!({"agent": "agy", "model": "gemini-4-carbon", "effort": "low"})),
            Ok(("agy".into(), "gemini-4-carbon-low".into(), "low".into()))
        );
        // Must 8: sub::tell itself refuses /model fable before touching tmux.
        let pane = crate::mux::Pane { id: "%999".into(), agent: "claude".into(), ..Default::default() };
        assert!(matches!(crate::sub::tell(&pane, "/model fable"), Err(e) if e.contains("never")));
        // Must 8: Home::start for another machine refuses never model before checking links.
        let (s, _) = make("claude", "sonnet");
        let mut home_state = crate::home::Home::new(root.clone());
        home_state.watched = true;
        home_state.read = true;
        let remote_err = home_state.start(
            &s,
            &serde_json::json!({"machine": "other-shop-box", "agent": "claude", "model": "fable", "text": "hi"}),
            &serde_json::json!(1),
        );
        assert!(matches!(remote_err, Err(crate::serve::Refusal::Message(ref m)) if m.contains("never")), "{remote_err:?}");
        // Must 2: remote start checks agy <name>-<effort> too.
        let remote_agy_err = home_state.start(
            &s,
            &serde_json::json!({"machine": "other-shop-box", "agent": "agy", "model": "gemini-4-carbon", "effort": "high", "text": "hi"}),
            &serde_json::json!(2),
        );
        assert!(matches!(remote_agy_err, Err(crate::serve::Refusal::Message(ref m)) if m.contains("never")), "{remote_agy_err:?}");
        // Must 1: /effort high on agy's own -low model replaces ending and is refused; /model -high with old effort low stays -high.
        let (mut s, _) = make("agy", "gemini-4-carbon-low");
        s.agents = agy_info.clone();
        s.effort = "low".into();
        s.switch_model("gemini-4-carbon-low", Some("high"));
        assert!(s.note.contains("never") && s.model == "gemini-4-carbon-low", "{}", s.note);
        let (mut s, _) = make("agy", "gemini-4-carbon-low");
        s.agents = agy_info.clone();
        s.effort = "high".into();
        s.start(Some("hi"));
        assert!(s.note.contains("never"), "{}", s.note);
        // Must 1: with NO named effort, /model gemini-4-carbon-high stays -high (old effort low does not override or remain beside it).
        std::fs::write(&agy_cfg, "").unwrap();
        let (mut s, _) = make("agy", "gemini-4-carbon-low");
        s.agents = agy_info.clone();
        s.effort = "low".into();
        s.switch_model("gemini-4-carbon-high", None);
        assert!(!s.note.contains("never") && !s.note.contains("has no model"), "{}", s.note);
        assert_eq!(
            may_start_session(&agy_info, "agy", "gemini-4-carbon-high", "", Some("gemini-4-carbon-low"), None).unwrap().model,
            "gemini-4-carbon-high"
        );
        assert_eq!(crate::session::switch_effort_now("agy", "gemini-4-carbon-high", None, "low"), "high");
        // Restore rules for the remaining door checks.
        std::fs::write(
            &agy_cfg,
            r#"
            "*:*fable*" = "never"
            "claude:claude-opus-5-6" = "never"
            "claude:haiku" = "never: shop test"
            "codex:gpt-6-luna" = "never"
            "agy:gemini-4-carbon-high" = "never"
            "#,
        )
        .unwrap();
        // Must 7: choice_no returns No::Rule for never and No::NotOffered for unlisted model/effort; may_switch re-reads rules.
        assert!(matches!(
            crate::serve::choice_no(&agy_info, &serde_json::json!({"agent": "agy", "model": "gemini-4-carbon", "effort": "high"})),
            Err(No::Rule(_))
        ));
        assert!(matches!(
            crate::serve::choice_no(&agy_info, &serde_json::json!({"agent": "agy", "model": "unknown-shop", "effort": ""})),
            Err(No::NotOffered(_))
        ));
        assert!(matches!(
            crate::serve::choice_no(&agy_info, &serde_json::json!({"agent": "agy", "model": "gemini-4-carbon", "effort": "max"})),
            Err(No::NotOffered(_))
        ));
        assert!(matches!(may_switch("claude", "fable", "", None), Err(No::Rule(_))));
        assert!(matches!(may_switch("claude", "unknown-shop", "", None), Err(No::NotOffered(_))));
        assert!(matches!(may_switch("agy", "gemini-4-carbon-low", "high", Some("gemini-4-carbon-low")), Err(No::Rule(_))));
        // b-factory conditions: choice_no round-trips through may_switch (agy full id included);
        // own model passes even when absent from the list, stopped only by "never".
        let agy_cache = root.join("cache/mallee/driver");
        std::fs::create_dir_all(&agy_cache).unwrap();
        std::fs::write(agy_cache.join("models-agy.json"), serde_json::to_vec(&agy_info[0].models).unwrap()).unwrap();
        let (ca, cm, ce) = crate::serve::choice_no(
            &agy_info,
            &serde_json::json!({"agent": "agy", "model": "gemini-4-carbon", "effort": "low"}),
        )
        .unwrap();
        assert_eq!(may_switch(&ca, &cm, &ce, None).unwrap().model, cm);
        assert_eq!(may_switch("codex", "hidden-shop-model", "high", Some("hidden-shop-model")).unwrap().model, "hidden-shop-model");
        assert!(matches!(may_switch("codex", "gpt-6-luna", "high", Some("gpt-6-luna")), Err(No::Rule(_))));
        // Sixth reading: start and warm_up must resolve "last used" partial names (pi "fab") and
        // agy bare name + effort through the list, while still allowing a hidden codex model.
        let pi_models = vec![Model { id: "anthropic/fable-5-2".into(), label: "Fable 5.2".into(), ..Model::default() }];
        std::fs::write(agy_cache.join("models-pi.json"), serde_json::to_vec(&pi_models).unwrap()).unwrap();
        let (mut s, _) = make("pi", "fab");
        s.used("pi", "fab");
        s.start(Some("hi"));
        assert!(s.note.contains("never") && s.starting.is_none(), "{}", s.note);
        let (mut s, _) = make("pi", "fab");
        s.used("pi", "fab");
        s.warm_up();
        assert!(s.warm.is_none());
        crate::session::remember("pi", "fab");
        let (mut s, _) = make("pi", "fab");
        s.start(Some("hi"));
        assert!(s.note.contains("never") && s.starting.is_none(), "{}", s.note);
        let (mut s, _) = make("pi", "fab");
        s.warm_up();
        assert!(s.warm.is_none());
        let (mut s, _) = make("agy", "gemini-4-carbon");
        s.agents = agy_info.clone();
        s.effort = "high".into();
        s.used("agy", "gemini-4-carbon");
        s.start(Some("hi"));
        assert!(s.note.contains("never") && s.starting.is_none(), "{}", s.note);
        let (mut s, _) = make("agy", "gemini-4-carbon");
        s.agents = agy_info.clone();
        s.effort = "low".into();
        s.used("agy", "gemini-4-carbon");
        s.start(Some("hi"));
        assert_eq!(s.model, "gemini-4-carbon-low", "{}", s.note);
        assert!(s.starting.is_some());
        // Seventh reading: own model is never replaced by a partial match (codex or pi); pi "fab" still refused.
        let codex_dir = root.join("codex");
        std::fs::create_dir_all(&codex_dir).unwrap();
        std::fs::write(
            codex_dir.join("models_cache.json"),
            r#"{"fetched_at":"2026-12-23T00:00:00Z","models":[{"slug":"gpt-6-luna","display_name":"GPT-6 Luna","visibility":"list","priority":1}]}"#,
        )
        .unwrap();
        let codex_info = vec![AgentInfo {
            name: "codex".into(),
            installed: true,
            models: vec![Model { id: "gpt-6-luna".into(), label: "GPT-6 Luna".into(), ..Model::default() }],
            ..Default::default()
        }];
        let pi_gpt_models = vec![
            Model { id: "openai/gpt-6-luna".into(), label: "GPT-6 Luna".into(), ..Model::default() },
            Model { id: "anthropic/fable-5-2".into(), label: "Fable 5.2".into(), ..Model::default() },
        ];
        std::fs::write(agy_cache.join("models-pi.json"), serde_json::to_vec(&pi_gpt_models).unwrap()).unwrap();
        let pi_info = vec![AgentInfo { name: "pi".into(), installed: true, models: pi_gpt_models, ..Default::default() }];
        // With codex:gpt-6-luna = "never" already in models.toml:
        assert_eq!(may_switch("codex", "gpt-6", "", Some("gpt-6")).unwrap().model, "gpt-6");
        assert_eq!(may_start_session(&codex_info, "codex", "gpt-6", "", Some("gpt-6"), None).unwrap().model, "gpt-6");
        assert!(matches!(may_switch("pi", "fab", "", Some("fab")), Err(No::Rule(_))));
        assert!(matches!(may_start_session(&pi_info, "pi", "fab", "", Some("fab"), None), Err(No::Rule(_))));
        // With no rules at all:
        std::fs::write(&agy_cfg, "").unwrap();
        assert_eq!(may_switch("codex", "gpt-6", "", Some("gpt-6")).unwrap().model, "gpt-6");
        assert_eq!(may_start_session(&codex_info, "codex", "gpt-6", "", Some("gpt-6"), None).unwrap().model, "gpt-6");
        assert_eq!(may_switch("pi", "openai/gpt-6", "", Some("openai/gpt-6")).unwrap().model, "openai/gpt-6");
        assert_eq!(
            may_start_session(&pi_info, "pi", "openai/gpt-6", "", Some("openai/gpt-6"), None).unwrap().model,
            "openai/gpt-6"
        );
        // Eighth reading: grok's "default" is treated as unnamed by both doors and last_used.
        let grok_models = vec![
            Model { id: "default".into(), label: "default".into(), ..Model::default() },
            Model { id: "grok-def".into(), label: "Grok Def".into(), ..Model::default() },
            Model { id: "grok-other".into(), label: "Grok Other".into(), ..Model::default() },
        ];
        std::fs::write(agy_cache.join("models-grok.json"), serde_json::to_vec(&grok_models).unwrap()).unwrap();
        let grok_info = vec![AgentInfo { name: "grok".into(), installed: true, models: grok_models, ..Default::default() }];
        std::fs::write(&agy_cfg, "\"grok:grok-def\" = \"never\"\n").unwrap();
        assert!(matches!(
            may_start_session(&grok_info, "grok", "default", "", Some("default"), Some("default")),
            Err(No::Rule(ref e)) if e.starts_with("Name a model for grok")
        ));
        assert!(matches!(
            may_switch("grok", "default", "", Some("default")),
            Err(No::Rule(ref e)) if e.starts_with("Name a model for grok")
        ));
        std::fs::write(&agy_cfg, "").unwrap();
        assert!(may_start_session(&grok_info, "grok", "default", "", Some("default"), Some("default")).is_ok());
        assert!(may_switch("grok", "default", "", Some("default")).is_ok());
        // Restore rules for the remaining door checks.
        std::fs::write(
            &agy_cfg,
            r#"
            "*:*fable*" = "never"
            "claude:claude-opus-5-6" = "never"
            "claude:haiku" = "never: shop test"
            "codex:gpt-6-luna" = "never"
            "agy:gemini-4-carbon-high" = "never"
            "#,
        )
        .unwrap();
        // Must 3 & Must 8: create a tiny fake claude transcript for thread resume and sub start --from.
        let cwd_str = root.to_string_lossy().into_owned();
        let claude_key: String = cwd_str.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let proj = root.join(".claude/projects").join(claude_key);
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(
            proj.join("shop-thread.jsonl"),
            format!(
                "{{\"type\":\"user\",\"cwd\":{:?},\"timestamp\":\"2026-12-23T10:00:00Z\",\"message\":{{\"content\":\"shop task\"}}}}\n\
                 {{\"type\":\"assistant\",\"timestamp\":\"2026-12-23T10:00:01Z\",\"message\":{{\"id\":\"m1\",\"model\":\"claude-sonnet-5-6\",\"content\":[{{\"type\":\"text\",\"text\":\"done\"}}],\"usage\":{{\"input_tokens\":10,\"output_tokens\":5}}}}}}\n",
                cwd_str
            ),
        )
        .unwrap();
        let res_err = crate::threads::resume(&["shop-thread".into(), "--model".into(), "fable".into()]);
        assert!(matches!(res_err, Err(ref e) if e.contains("never")), "{res_err:?}");
        // Must 6: never silently skip sub::start checks if tmux is missing.
        assert!(crate::mux::missing().is_ok(), "tmux must be on PATH for sub::start door tests");
        // Must 8: comparison whose second member is refused starts none.
        let cmp_err = crate::sub::start(&cwd_str, &["claude:sonnet,codex:gpt-6-luna".into(), "shop compare".into()], None);
        assert!(matches!(cmp_err, Err(ref e) if e.contains("never")), "{cmp_err:?}");
        // Must 4: comparison forwards --effort and --from into the pre-check.
        let cmp_eff_err = crate::sub::start(
            &cwd_str,
            &["claude:sonnet,agy:gemini-4-carbon-low".into(), "--effort".into(), "high".into(), "shop compare".into()],
            None,
        );
        assert!(matches!(cmp_eff_err, Err(ref e) if e.contains("never")), "{cmp_eff_err:?}");
        let cmp_from_err = crate::sub::start(
            &cwd_str,
            &["claude,codex:gpt-6-luna".into(), "--from".into(), "shop-thread".into(), "shop compare".into()],
            None,
        );
        assert!(matches!(cmp_from_err, Err(ref e) if e.contains("never") && !e.contains("Name a model")), "{cmp_from_err:?}");
        // Must 3: sub start --from on same agent without --model keeps the thread's own model (no "Name a model").
        let from_err = crate::sub::start(
            &cwd_str,
            &["claude".into(), "--from".into(), "shop-thread".into(), "--worktree".into(), "missing-shop".into(), "go on".into()],
            None,
        );
        assert!(!matches!(from_err, Err(ref e) if e.contains("Name a model")), "{from_err:?}");
    }

    #[test]
    fn third_reading_rules_for_pi_slash_model_agy_and_list_need() {
        use crate::agents::Model;
        let fable_star = parse_rules(r#""*:*fable*" = "never""#).unwrap();
        let agy_high_never = parse_rules(r#""agy:gemini-4-carbon-high" = "never""#).unwrap();
        let claude = [
            Model { id: "opus".into(), label: "Opus".into(), ..Model::default() },
            Model { id: "sonnet".into(), label: "Sonnet".into(), ..Model::default() },
            Model { id: "fable".into(), label: "Fable".into(), ..Model::default() },
        ];
        let agy_list = [
            Model { id: "gemini-4-carbon-low".into(), label: "Gemini 4 Carbon (Low)".into(), ..Model::default() },
            Model { id: "gemini-4-carbon-high".into(), label: "Gemini 4 Carbon (High)".into(), ..Model::default() },
            Model { id: "gemini-4-neon-low".into(), label: "Gemini 4 Neon (Low)".into(), ..Model::default() },
        ];
        // Must 4: only query an agent for its list when a model is named or a never rule applies.
        assert!(!needs_model_list(&[], "grok", ""));
        assert!(needs_model_list(&[], "grok", "grok-4.7"));
        assert!(needs_model_list(&fable_star, "grok", ""));
        // Must 5 + Should 1 + Fourth Must 1: agy short/partial name + effort replaces suffix and enforces rule on it.
        assert!(matches!(may_start_effort_in(&agy_high_never, "agy", "gemini-4-carbon", "high", &agy_list, false), Err(No::Rule(_))));
        assert!(matches!(may_start_effort_in(&agy_high_never, "agy", "gemini-4-carbon-low", "high", &agy_list, false), Err(No::Rule(_))));
        assert_eq!(
            may_start_effort_in(&agy_high_never, "agy", "carbon", "low", &agy_list, false).unwrap().model,
            "gemini-4-carbon-low"
        );
        assert_eq!(
            may_start_effort_in(&[], "agy", "gemini-4-carbon-high", "", &agy_list, false).unwrap().model,
            "gemini-4-carbon-high"
        );
        // Must 6: pi with empty list refuses bare name (no `/`) under global `*:*fable*`, allows provider/model.
        assert!(matches!(may_start_in(&fable_star, "pi", "fab", &[], false), Err(No::Rule(_))));
        assert!(may_start_in(&fable_star, "pi", "anthropic/sonnet", &[], false).is_ok());
        assert!(matches!(may_start_in(&fable_star, "pi", "anthropic/fable", &[], false), Err(No::Rule(_))));
        // Must 7 + Fourth Must 3: /model default counts as no name; /model carbon refuses if any effort is never.
        assert!(check_slash_model_in(&[], "claude", "/model default", &claude).is_ok());
        assert!(matches!(check_slash_model_in(&fable_star, "claude", "/model default", &claude), Err(e) if e.starts_with("Name a model for claude")));
        assert!(check_slash_model_in(&fable_star, "claude", "/model shop-agent-only", &claude).is_ok());
        assert!(matches!(check_slash_model_in(&agy_high_never, "agy", "/model carbon", &agy_list), Err(e) if e.contains("Name an effort")));
        assert!(check_slash_model_in(&[], "agy", "/model carbon", &agy_list).is_ok());
        assert!(check_slash_model_in(&agy_high_never, "agy", "/model gemini-4-carbon high", &agy_list).is_err());
        assert!(check_slash_model_in(&agy_high_never, "agy", "/model gemini-4-carbon-low high", &agy_list).is_err());
        assert!(check_slash_model_in(&agy_high_never, "agy", "/model gemini-4-carbon low", &agy_list).is_ok());
        // Fourth Must 7: No::Rule vs No::NotOffered classification.
        assert!(matches!(may_start_in(&fable_star, "claude", "shop-nope", &claude, false), Err(No::NotOffered(_))));
        assert!(matches!(may_start_agent_in(&fable_star, "claude", "", "", &claude), Err(No::Rule(_))));
    }

    #[test]
    fn rule_10_unnamed_starts_and_agent_defaults() {
        use crate::agents::Model;
        let claude = [
            Model { id: "opus".into(), label: "Opus".into(), ..Model::default() },
            Model { id: "sonnet".into(), label: "Sonnet".into(), ..Model::default() },
            Model { id: "haiku".into(), label: "Haiku".into(), ..Model::default() },
            Model { id: "fable".into(), label: "Fable".into(), ..Model::default() },
        ];
        let codex = [
            Model { id: "gpt-6-luna".into(), label: "GPT-6 Luna".into(), ..Model::default() },
            Model { id: "gpt-6.2-sol".into(), label: "GPT-6.2 Sol".into(), ..Model::default() },
        ];
        let grok_def = [
            Model { id: "grok-4.7".into(), label: "Grok 4.7".into(), default: true, ..Model::default() },
            Model { id: "grok-fable".into(), label: "Grok Fable".into(), ..Model::default() },
        ];
        let grok_plain = [
            Model { id: "default".into(), label: "default".into(), ..Model::default() },
            Model { id: "grok-x".into(), label: "Grok X".into(), ..Model::default() },
            Model { id: "grok-y".into(), label: "Grok Y".into(), ..Model::default() },
        ];
        let fable_star = parse_rules(r#""*:*fable*" = "never""#).unwrap();
        let grok_rule = parse_rules(r#""grok:grok-x" = "never""#).unwrap();
        // 1. Refused only when a never fits a model in the agent's list, or list is unknown and rule targets that agent.
        assert_eq!(unnamed_blocked(&fable_star, "codex", &codex), None);
        assert_eq!(unnamed_blocked(&fable_star, "claude", &claude), Some(vec!["opus".into(), "sonnet".into(), "haiku".into()]));
        assert_eq!(unnamed_blocked(&fable_star, "codex", &[]), None);
        assert_eq!(unnamed_blocked(&grok_rule, "grok", &[]), Some(vec![]));
        // Known allowed default (grok's `*`) counts as named.
        assert_eq!(unnamed_blocked(&fable_star, "grok", &grok_def), None);
        // 2. Person start uses last used model if allowed, else refuses with usable names.
        assert_eq!(may_start_unnamed_person_in(&fable_star, "claude", &claude, Some("opus")).unwrap().model, "opus");
        assert!(may_start_unnamed_person_in(&fable_star, "claude", &claude, Some("fable")).is_err());
        assert_eq!(
            may_start_unnamed_person_in(&fable_star, "claude", &claude, None),
            Err(No::Rule("Name a model for claude: one of opus, sonnet, haiku.".into()))
        );
        // 3. Agent/file start refuses with usable names; grok:default treated as unnamed.
        assert_eq!(
            may_start_agent_in(&fable_star, "claude", "", "", &claude),
            Err(No::Rule("Name a model for claude: one of opus, sonnet, haiku.".into()))
        );
        assert!(may_start_agent_in(&fable_star, "codex", "", "", &codex).is_ok());
        assert_eq!(
            may_start_agent_in(&grok_rule, "grok", "default", "", &grok_plain),
            Err(No::Rule("Name a model for grok: one of grok-y.".into()))
        );
    }

    #[test]
    fn mallee_words_fill_gaps_only_and_skip_unknown_or_older_versions() {
        use crate::agents::{AgentInfo, Model};
        // Approved sentences for claude short + exact current full names only.
        assert_eq!(mallee_about("claude", "opus"), Some(("The usual first choice: coding and other work in several steps.", "2026-12-23")));
        assert_eq!(mallee_about("claude", "claude-opus-5-6"), mallee_about("claude", "opus"));
        assert_eq!(mallee_about("claude", "claude-sonnet-5-6"), mallee_about("claude", "sonnet"));
        assert_eq!(mallee_about("claude", "claude-haiku-5-5"), mallee_about("claude", "haiku"));
        assert_eq!(mallee_about("claude", "claude-fable-5-2"), mallee_about("claude", "fable"));
        // Older claude full names and unknown models have no words.
        assert_eq!(mallee_about("claude", "claude-opus-5-5"), None);
        assert_eq!(mallee_about("claude", "claude-sonnet-5-5"), None);
        assert_eq!(mallee_about("claude", "claude-haiku-4-5"), None);
        assert_eq!(mallee_about("claude", "shop-unknown"), None);
        // agy: same sentence across efforts; orchestrators and Claude 5.5 entries.
        assert_eq!(mallee_about("agy", "gemini-4-carbon-high"), Some(("Google's strongest at hard problems that need long thought.", "2026-12-23")));
        assert_eq!(mallee_about("agy", "gemini-4-carbon-low"), mallee_about("agy", "gemini-4-carbon"));
        assert_eq!(mallee_about("agy", "gemini-pro-orchestrator-neon"), Some(("One model plans and reviews, a faster one does the steps.", "2026-12-23")));
        assert_eq!(mallee_about("agy", "gemini-pro-orchestrator"), mallee_about("agy", "gemini-pro-orchestrator-neon"));
        assert_eq!(mallee_about("agy", "claude-opus-5-5"), Some(("Can plan and review in Orchestrator.", "2026-12-23")));
        assert_eq!(mallee_about("agy", "claude-sonnet-5-5"), Some(("Can carry out the steps in Orchestrator.", "2026-12-23")));
        // grok: own four + exact same four Gemini models; other makers have none.
        assert_eq!(mallee_about("grok", "grok-4.7"), Some(("Hard, long work; checks its own results.", "2026-12-23")));
        assert_eq!(mallee_about("grok", "grok-4.6"), Some(("An older one. For most new work its maker advises 4.7.", "2026-12-23")));
        assert_eq!(mallee_about("grok", "grok-4.5"), Some(("An older one. For most new work its maker advises 4.7.", "2026-12-23")));
        assert_eq!(mallee_about("grok", "composer-2.5"), Some(("Everyday coding, where speed and cost matter most.", "2026-12-23")));
        assert_eq!(mallee_about("grok", "gemini-4-neon"), mallee_about("agy", "gemini-4-neon"));
        assert_eq!(mallee_about("grok", "gemini-4-argon"), None);
        assert_eq!(mallee_about("grok", "claude-opus-5-5"), None);
        // An agent's own words always win over mallee's.
        let infos = vec![AgentInfo {
            name: "claude".into(),
            installed: true,
            model: String::new(),
            efforts: vec![],
            models: vec![
                Model {
                    id: "opus".into(),
                    label: "Opus".into(),
                    about: "Agent's own words.".into(),
                    about_from: "claude".into(),
                    about_on: "2026-12-20".into(),
                    ..Model::default()
                },
                Model { id: "haiku".into(), label: "Haiku".into(), ..Model::default() },
                Model { id: "claude-opus-4-1".into(), label: "Old Opus".into(), ..Model::default() },
            ],
        }];
        let cat = catalog(&infos, &[], &[]);
        assert_eq!(cat[0].models[0].about, "Agent's own words.");
        assert_eq!(cat[0].models[0].about_from, "claude");
        assert_eq!(cat[0].models[1].about, "Fast, for simple tasks.");
        assert_eq!((cat[0].models[1].about_from.as_str(), cat[0].models[1].about_on.as_str()), ("mallee", "2026-12-23"));
        assert!(cat[0].models[2].about.is_empty());
        assert!(cat[0].models[2].about_from.is_empty());
        // No date in `mallee agents` text output.
        let text = format_catalog(&cat, None, "", SHORT_LIMIT);
        assert!(text.contains("Fast, for simple tasks.") && !text.contains("2026-12-23"));
    }

    #[test]
    fn catalog_orders_limits_and_keeps_json_fields() {
        use crate::agents::{AgentInfo, Model};
        let rules = parse_rules(
            r#"
            "*:*fable*" = "never"
            "claude:opus" = "first choice for shop code"
            "#,
        )
        .unwrap();
        let infos = vec![
            AgentInfo {
                name: "claude".into(),
                installed: true,
                model: String::new(),
                efforts: vec!["low".into(), "high".into()],
                models: vec![
                    Model { id: "sonnet".into(), label: "Sonnet".into(), ..Model::default() },
                    Model { id: "fable".into(), label: "Fable".into(), ..Model::default() },
                    Model { id: "opus".into(), label: "Opus".into(), ..Model::default() },
                ],
            },
            AgentInfo {
                name: "grok".into(),
                installed: true,
                model: "grok-def".into(),
                efforts: vec!["low".into(), "high".into()],
                models: (0..8)
                    .map(|i| Model {
                        id: if i == 5 { "grok-def".into() } else { format!("grok-{i}") },
                        label: format!("Grok {i}"),
                        default: i == 5,
                        retires: if i == 0 { "2026-12-23T20:00:00Z".into() } else { String::new() },
                        ..Model::default()
                    })
                    .collect(),
            },
        ];
        let entries = catalog(&infos, &rules, &[]);
        // claude order: opus (ruled usable), sonnet (other), fable (ruled never last).
        assert_eq!(entries[0].models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["opus", "sonnet", "fable"]);
        assert!(entries[0].models[0].usable && entries[0].models[0].why.is_empty());
        assert!(!entries[0].models[2].usable && entries[0].models[2].why == "your rule: never");
        // grok default comes first.
        assert_eq!(entries[1].models[0].id, "grok-def");
        // Short output caps at 6 and names how many more.
        let short = format_catalog(&entries, None, "", SHORT_LIMIT);
        assert!(short.contains("opus") && short.contains("first choice for shop code"));
        assert!(short.contains("fable") && short.contains("never (your rule)"));
        assert!(short.contains("grok-def") && short.contains("default"));
        assert!(short.contains("2 more: mallee agents grok"));
        assert!(short.contains("retires 2026-12-23"));
        // Single agent output shows all models with no cap.
        let full = format_catalog(&entries, Some("grok"), "", SHORT_LIMIT);
        assert!(!full.contains("more: mallee agents grok"));
        assert!(full.contains("grok-7"));
        // Word filter narrows across id/label/about/rule.
        let filtered = format_catalog(&entries, None, "shop", SHORT_LIMIT);
        assert!(filtered.contains("opus") && !filtered.contains("grok-def"));
        // JSON preserves today's AgentInfo fields and omits unknown model fields.
        let json = serde_json::to_value(&entries[0]).unwrap();
        assert_eq!(json["name"], "claude");
        assert_eq!(json["installed"], true);
        assert_eq!(json["model"], "");
        assert_eq!(json["efforts"], serde_json::json!(["low", "high"]));
        assert_eq!(json["usable"], true);
        assert!(json.get("why").is_none());
        assert!(json.get("until").is_none());
        assert_eq!(json["switches"], "typed");
        assert!(json["models"][1].get("efforts").is_none());
        assert_eq!(json["models"][1]["about"], "Lighter tasks that are clearly described.");
        assert_eq!(json["models"][1]["about_from"], "mallee");
        assert_eq!(json["models"][1]["about_on"], "2026-12-23");
        assert!(json["models"][1].get("context").is_none());
        assert!(json["models"][1].get("why").is_none());
        // No date in `mallee agents` text output.
        assert!(!short.contains("2026-12-23") || short.contains("retires 2026-12-23"));
        assert!(!full.contains("2026-12-23") || full.contains("retires 2026-12-23"));
        // agy splits efforts, strips label suffix, and removes only the never effort from efforts.
        let agy_rules = parse_rules(r#""agy:gemini-4-carbon-high" = "never""#).unwrap();
        let agy_info = vec![AgentInfo {
            name: "agy".into(),
            installed: true,
            model: String::new(),
            efforts: vec!["low".into(), "medium".into(), "high".into()],
            models: vec![
                Model { id: "gemini-4-carbon-high".into(), label: "Gemini 4 Carbon (High)".into(), ..Model::default() },
                Model { id: "gemini-4-carbon-low".into(), label: "Gemini 4 Carbon (Low)".into(), ..Model::default() },
                Model { id: "gemini-4-plain".into(), label: "Gemini 4 Plain".into(), ..Model::default() },
            ],
        }];
        let agy_cat = catalog(&agy_info, &agy_rules, &[]);
        assert_eq!(agy_cat[0].switches, "restart");
        assert_eq!(agy_cat[0].models.len(), 2);
        assert_eq!(agy_cat[0].models[0].id, "gemini-4-carbon");
        assert_eq!(agy_cat[0].models[0].label, "Gemini 4 Carbon");
        assert_eq!(agy_cat[0].models[0].efforts.as_deref(), Some(&["low".to_string()][..]));
        assert!(agy_cat[0].models[0].usable);
        assert_eq!(agy_cat[0].models[1].efforts.as_deref(), Some(&[][..]));
        let plain_json = serde_json::to_value(&agy_cat[0].models[1]).unwrap();
        assert_eq!(plain_json["efforts"], serde_json::json!([]));
        // Uninstalled agent propagates usable: false and why, while never rule why takes precedence.
        let off = vec![AgentInfo {
            name: "claude".into(),
            installed: false,
            model: String::new(),
            efforts: vec![],
            models: vec![
                Model { id: "opus".into(), label: "Opus".into(), ..Model::default() },
                Model { id: "fable".into(), label: "Fable".into(), ..Model::default() },
            ],
        }];
        let off_cat = catalog(&off, &rules, &[]);
        assert!(!off_cat[0].usable && off_cat[0].why.as_deref() == Some("not installed"));
        let opus_off = off_cat[0].models.iter().find(|m| m.id == "opus").unwrap();
        let fable_off = off_cat[0].models.iter().find(|m| m.id == "fable").unwrap();
        assert!(!opus_off.usable && opus_off.why == "not installed");
        assert!(!fable_off.usable && fable_off.why == "your rule: never");
    }

    #[test]
    fn catalog_recent_puts_latest_first() {
        use crate::agents::{AgentInfo, Model};
        let infos = vec![AgentInfo {
            name: "claude".into(),
            installed: true,
            model: String::new(),
            efforts: vec![],
            models: vec![
                Model { id: "opus".into(), label: "Opus".into(), ..Model::default() },
                Model { id: "sonnet".into(), label: "Sonnet".into(), ..Model::default() },
                Model { id: "haiku".into(), label: "Haiku".into(), ..Model::default() },
            ],
        }];
        // Session::recent keeps the oldest first, so haiku was used before sonnet.
        let recent = vec![("claude".into(), "haiku".into()), ("claude".into(), "sonnet".into())];
        let cat = catalog(&infos, &[], &recent);
        assert_eq!(cat[0].models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["sonnet", "haiku", "opus"]);
    }

    #[test]
    fn catalog_agy_recent_matches_full_id() {
        use crate::agents::{AgentInfo, Model};
        let infos = vec![AgentInfo {
            name: "agy".into(),
            installed: true,
            model: String::new(),
            efforts: vec!["low".into(), "high".into()],
            models: vec![
                Model { id: "gemini-4-plain".into(), label: "Gemini 4 Plain".into(), ..Model::default() },
                Model { id: "gemini-4-neon-low".into(), label: "Gemini 4 Neon (Low)".into(), ..Model::default() },
                Model { id: "gemini-4-carbon-low".into(), label: "Gemini 4 Carbon (Low)".into(), ..Model::default() },
                Model { id: "gemini-4-carbon-high".into(), label: "Gemini 4 Carbon (High)".into(), ..Model::default() },
            ],
        }];
        // Full ids stored in Session::recent match the grouped base names, latest first.
        let recent = vec![
            ("agy".into(), "gemini-4-neon-low".into()),
            ("agy".into(), "gemini-4-carbon-high".into()),
        ];
        let cat = catalog(&infos, &[], &recent);
        assert_eq!(
            cat[0].models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["gemini-4-carbon", "gemini-4-neon", "gemini-4-plain"]
        );
    }

    #[test]
    fn catalog_never_comes_last_even_after_used_and_default() {
        use crate::agents::{AgentInfo, Model};
        let rules = parse_rules(
            r#"
            "claude:opus" = "first choice for shop code"
            "claude:fable" = "never"
            "claude:blocked-def" = "never"
            "#,
        )
        .unwrap();
        let infos = vec![AgentInfo {
            name: "claude".into(),
            installed: true,
            model: String::new(),
            efforts: vec![],
            models: vec![
                Model { id: "other".into(), label: "Other".into(), ..Model::default() },
                Model { id: "fable".into(), label: "Fable".into(), ..Model::default() },
                Model { id: "blocked-def".into(), label: "Blocked Default".into(), default: true, ..Model::default() },
                Model { id: "used-old".into(), label: "Used Old".into(), ..Model::default() },
                Model { id: "def".into(), label: "Default".into(), default: true, ..Model::default() },
                Model { id: "used-new".into(), label: "Used New".into(), ..Model::default() },
                Model { id: "opus".into(), label: "Opus".into(), ..Model::default() },
            ],
        }];
        let recent = vec![
            ("claude".into(), "fable".into()),
            ("claude".into(), "used-old".into()),
            ("claude".into(), "used-new".into()),
        ];
        let cat = catalog(&infos, &rules, &recent);
        assert_eq!(
            cat[0].models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["opus", "def", "used-new", "used-old", "other", "fable", "blocked-def"]
        );
    }

    #[test]
    fn short_returns_six_and_left_out_count() {
        use crate::agents::{AgentInfo, Model};
        let infos = vec![
            AgentInfo {
                name: "grok".into(),
                installed: true,
                model: String::new(),
                efforts: vec![],
                models: (0..8)
                    .map(|i| Model { id: format!("grok-{i}"), label: format!("Grok {i}"), ..Model::default() })
                    .collect(),
            },
            AgentInfo {
                name: "claude".into(),
                installed: true,
                model: String::new(),
                efforts: vec![],
                models: (0..3)
                    .map(|i| Model { id: format!("m-{i}"), label: format!("M {i}"), ..Model::default() })
                    .collect(),
            },
        ];
        let cat = catalog(&infos, &[], &[]);
        let (shown, more) = short(&cat[0]);
        assert_eq!(shown.len(), 6);
        assert_eq!(more, 2);
        let (shown_all, more_none) = short(&cat[1]);
        assert_eq!(shown_all.len(), 3);
        assert_eq!(more_none, 0);
    }

    #[test]
    fn mark_limits_forbids_known_end_and_only_marks_unknown_end() {
        use crate::agents::{AgentInfo, Model};
        let rules = parse_rules(r#""claude:fable" = "never""#).unwrap();
        let infos = vec![
            AgentInfo {
                name: "claude".into(),
                installed: true,
                models: vec![
                    Model { id: "opus".into(), label: "Opus".into(), ..Model::default() },
                    Model { id: "fable".into(), label: "Fable".into(), ..Model::default() },
                ],
                ..Default::default()
            },
            AgentInfo {
                name: "codex".into(),
                installed: true,
                models: vec![Model { id: "gpt-6-luna".into(), label: "GPT-6 Luna".into(), ..Model::default() }],
                ..Default::default()
            },
            AgentInfo {
                name: "pi".into(),
                installed: false,
                models: vec![Model { id: "shop/m".into(), label: "M".into(), ..Model::default() }],
                ..Default::default()
            },
        ];
        let mut entries = catalog(&infos, &rules, &[]);
        mark_limits_with(&mut entries, |agent, model| match (agent, model) {
            // Known-end limit on claude as a whole.
            ("claude", "") => Some(("limit reached: goes on 16:59".into(), Some("2026-12-23T21:59:00Z".into()), true)),
            // Unknown-end limit on codex as a whole: marks, does NOT forbid.
            ("codex", "") => Some(("limit reached, end not known".into(), None, false)),
            ("pi", "") => Some(("limit reached: goes on 16:59".into(), Some("2026-12-23T21:59:00Z".into()), true)),
            _ => None,
        });
        // claude: agent and opus forbidden with until; fable keeps its "never" rule why.
        assert!(!entries[0].usable);
        assert_eq!(entries[0].why.as_deref(), Some("limit reached: goes on 16:59"));
        assert_eq!(entries[0].until.as_deref(), Some("2026-12-23T21:59:00Z"));
        let opus = entries[0].models.iter().find(|m| m.id == "opus").unwrap();
        assert!(!opus.usable && opus.why == "limit reached: goes on 16:59" && opus.until.as_deref() == Some("2026-12-23T21:59:00Z"));
        let fable = entries[0].models.iter().find(|m| m.id == "fable").unwrap();
        assert!(!fable.usable && fable.why == "your rule: never" && fable.until.is_none());
        // codex: marked with why, still usable, no until.
        assert!(entries[1].usable);
        assert_eq!(entries[1].why.as_deref(), Some("limit reached, end not known"));
        assert!(entries[1].until.is_none());
        assert!(entries[1].models[0].usable && entries[1].models[0].why == "limit reached, end not known" && entries[1].models[0].until.is_none());
        // Uninstalled pi keeps "not installed".
        assert!(!entries[2].usable && entries[2].why.as_deref() == Some("not installed") && entries[2].until.is_none());
        // Text output carries the exact limit words.
        let text = format_catalog(&entries, None, "", SHORT_LIMIT);
        assert!(text.contains("limit reached: goes on 16:59"));
        assert!(text.contains("limit reached, end not known"));
        // Broken models.toml error is not overwritten by a limit.
        let mut broken = catalog(&infos, &[], &[]);
        broken[0].usable = false;
        broken[0].why = Some("models.toml: parse error".into());
        mark_limits_with(&mut broken, |agent, _| (agent == "claude").then(|| ("limit reached: goes on 16:59".into(), Some("2026-12-23T21:59:00Z".into()), true)));
        assert_eq!(broken[0].why.as_deref(), Some("models.toml: parse error"));
    }

    #[test]
    fn mark_limits_reads_known_and_unknown_end_from_agent_files() {
        if std::env::var_os("MALLEE_MODELS_LIMIT_FILE_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let cfg = home.path().join("mallee");
            std::fs::create_dir_all(&cfg).unwrap();
            std::fs::write(cfg.join("models.toml"), "").unwrap();
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "models::tests::mark_limits_reads_known_and_unknown_end_from_agent_files", "--nocapture"])
                .env("MALLEE_MODELS_LIMIT_FILE_TEST", "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path())
                .env("XDG_CACHE_HOME", home.path().join("cache"))
                .env_remove("CODEX_HOME")
                .env_remove("CLAUDE_CONFIG_DIR")
                .output()
                .unwrap();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        use crate::agents::{AgentInfo, Model};
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        let now = crate::session::now();
        let future = now + 3600;
        let codex_dir = home.join(".codex/sessions/2026/12/23");
        std::fs::create_dir_all(&codex_dir).unwrap();
        let entry = serde_json::json!({
            "timestamp": crate::types::rfc3339(now - 10),
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "rate_limits": {
                    "limit_id": "codex",
                    "primary": {"used_percent": 100.0, "window_minutes": 10080, "resets_at": future}
                }
            }
        });
        // (a full window alone is no limit reached: codex refused a turn at it)
        let refused = serde_json::json!({
            "timestamp": crate::types::rfc3339(now - 5),
            "type": "event_msg",
            "payload": {"type": "task_complete", "error": {"codex_error_info": "usage_limit_exceeded"}}
        });
        std::fs::write(codex_dir.join("rollout-shop.jsonl"), format!("{entry}\n{refused}\n")).unwrap();
        let claude_dir = home.join(".claude/projects/-shop");
        std::fs::create_dir_all(&claude_dir).unwrap();
        let claude_entry = serde_json::json!({
            "timestamp": crate::types::rfc3339(now - 10),
            "type": "assistant",
            "isApiErrorMessage": true,
            "apiError": "usage_limit_reached",
            "message": {"model": "<synthetic>", "content": [{"type": "text", "text": "You've hit your limit"}]}
        });
        std::fs::write(claude_dir.join("shop.jsonl"), format!("{claude_entry}\n")).unwrap();
        let infos = vec![
            AgentInfo {
                name: "codex".into(),
                installed: true,
                models: vec![Model { id: "gpt-6-luna".into(), label: "GPT-6 Luna".into(), ..Model::default() }],
                ..Default::default()
            },
            AgentInfo {
                name: "claude".into(),
                installed: true,
                models: vec![Model { id: "opus".into(), label: "Opus".into(), ..Model::default() }],
                ..Default::default()
            },
        ];
        let mut entries = catalog(&infos, &[], &[]);
        mark_limits(&mut entries);
        // codex: known reset time -> unusable with RFC 3339 until and acts::at_limit wording.
        assert!(!entries[0].usable);
        assert_eq!(entries[0].until.as_deref(), Some(crate::types::rfc3339(future).as_str()));
        assert!(entries[0].why.as_deref().is_some_and(|w| w.starts_with("limit reached: goes on ")));
        // claude: reached with unknown end -> marked, still usable, no until.
        assert!(entries[1].usable);
        assert_eq!(entries[1].why.as_deref(), Some("limit reached, end not known"));
        assert!(entries[1].until.is_none());
    }

    #[test]
    fn an_endless_limit_marks_its_own_model_and_no_other() {
        let mini = mallee_threads::usage::Limit { name: "limit".into(), used_percent: None, resets_at: None, reached: true, models: vec!["openai-codex/gpt-5.4-mini".into()], account: String::new(), from: "", as_of: 0 };
        let marked = ["openai-codex/gpt-5.4-mini", "openai-codex/gpt-5.4", "gpt-5.4", ""].map(|model| endless(std::slice::from_ref(&mini), model));
        assert_eq!(marked, [true, false, false, false]);
    }
}
