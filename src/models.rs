//! Rules for agents and models from `~/.config/mallee/models.toml`.
//!
//! Example:
//! ```toml
//! "*:*fable*" = "never"
//! "agy:gemini-helium-*" = "first choice for ordinary code"
//! "codex:gpt-6.3-astra" = "only for review"
//! ```
//!
//! `"never"` is enforced everywhere mallee starts or switches an agent via [`allow`].
//! Any other rule text is shown alongside the model, not enforced.

use std::path::Path;

/// One rule entry from `models.toml`: `"agent:model" = "text"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub agent: String,
    pub model: String,
    pub text: String,
}

impl Rule {
    pub fn is_never(&self) -> bool {
        self.text.trim().eq_ignore_ascii_case("never")
    }

    pub fn matches(&self, agent: &str, model: &str) -> bool {
        glob_match(&self.agent, agent) && glob_match(&self.model, model)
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
        let Some((agent, model)) = key.split_once(':') else {
            return Err(format!("models.toml: \"{key}\" must be \"agent:model\""));
        };
        let Some(val) = item.as_str() else {
            return Err(format!("models.toml: \"{key}\" must be a string"));
        };
        let text = val.trim().to_string();
        if !agent.is_empty() && !model.is_empty() && !text.is_empty() {
            rules.push(Rule { agent: agent.to_string(), model: model.to_string(), text });
        }
    }
    Ok(rules)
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
    if model.is_empty() {
        return None;
    }
    let matching: Vec<&Rule> = rules.iter().filter(|r| r.matches(agent, model)).collect();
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
pub fn allow_with(rules: &[Rule], agent: &str, model: &str) -> Result<(), String> {
    if model.is_empty() {
        return Ok(());
    }
    if rules.iter().any(|r| r.is_never() && r.matches(agent, model)) {
        return Err(format!("{agent} {model}: never (your rule in models.toml)."));
    }
    Ok(())
}

/// The one function every agent start and every model switch asks to enforce `"never"` rules from
/// `~/.config/mallee/models.toml`.
pub fn allow(agent: &str, model: &str) -> Result<(), String> {
    allow_with(&load()?, agent, model)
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
        assert!(parse_rules(r#""claude:fable" = true"#).is_err());
        assert!(parse_rules("not toml = [").is_err());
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
}
