//! Agents declared as data, not built in: a plugin's (mallee's plugins say one in their manifest's
//! `agent`), or anyone's. What starts one, its models and efforts, the words that choose them, the
//! lines that switch them while it runs, and the variable that names an account's folder.

use crate::accounts::{Kind, valid_env};
use crate::agents::{AgentInfo, Model};
use serde::{Deserialize, Serialize};

/// An agent declared: the shape of a mallee plugin manifest's `agent`.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Declared {
    pub name: String,
    /// first words of a command line that mean it; its name when none
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
    /// a regular expression a pane's title matches when it runs there (not checked here)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Model>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    /// words put after what runs it to start it with a model: each %s is the one chosen
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub with_model: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub with_effort: Vec<String>,
    /// the line typed into it to switch its model while it runs; none when it cannot
    #[serde(skip_serializing_if = "String::is_empty")]
    pub switch_model: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub switch_effort: String,
    /// the variable that names the folder it keeps its sign-in in, for one with several accounts
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account_env: String,
}

/// Agents declared, as a JSON array, checked as mallee checks a plugin's: a name of one word, an
/// account variable that is a variable's name.
pub fn parse(json: &str) -> Result<Vec<Declared>, String> {
    let all: Vec<Declared> = serde_json::from_str(json).map_err(|e| format!("--declared takes a JSON array of agents: {e}"))?;
    for d in &all {
        if d.name.is_empty() || d.name.chars().any(char::is_whitespace) {
            return Err(format!("agent {:?} must be one word", d.name));
        }
        if !d.account_env.is_empty() && !valid_env(&d.account_env) {
            return Err(format!("agent account_env {:?} is not the name of a variable", d.account_env));
        }
    }
    Ok(all)
}

impl Declared {
    /// The words that start it with a model and an effort: those it has words for.
    pub fn with(&self, model: &str, effort: &str) -> Vec<String> {
        let fill = |words: &[String], chosen: &str| words.iter().map(|w| w.replace("%s", chosen)).collect::<Vec<_>>();
        let mut said = vec![];
        if !model.is_empty() {
            said.extend(fill(&self.with_model, model));
        }
        if !effort.is_empty() {
            said.extend(fill(&self.with_effort, effort));
        }
        said
    }

    /// The command line that starts it: what runs it, then its words for a model and an effort.
    pub fn argv(&self, model: &str, effort: &str) -> Vec<String> {
        let run = self.commands.first().map_or(self.name.clone(), |c| c.split_whitespace().next().unwrap_or(&self.name).to_string());
        [vec![run], self.with(model, effort)].concat()
    }

    /// The lines typed into it, running, to switch to a model and an effort: those it has a line for.
    pub fn switch(&self, model: &str, effort: &str) -> Vec<String> {
        [(model, &self.switch_model), (effort, &self.switch_effort)].into_iter().filter(|(c, l)| !c.is_empty() && !l.is_empty()).map(|(c, l)| l.replace("%s", c)).collect()
    }

    /// It in the agents' list: installed where what runs it is found.
    pub fn info(&self, found: impl Fn(&str) -> Result<bool, String>) -> Result<AgentInfo, String> {
        Ok(AgentInfo { name: self.name.clone(), models: self.models.clone(), efforts: self.efforts.clone(), model: String::new(), installed: found(&self.argv("", "")[0])? })
    }

    /// What it keeps accounts by; None for one with no account variable.
    pub fn kind(&self) -> Option<Kind> {
        (!self.account_env.is_empty()).then(|| Kind { agent: self.name.clone(), env: self.account_env.clone(), home: String::new(), signed_in: String::new(), keychain: vec![], shared: vec![] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declared_agent_started_and_switched() {
        let d = &parse(r#"[{"name": "kimi", "commands": ["kimi-cli --yolo"], "with_model": ["-m", "%s"], "with_effort": ["--think=%s"], "switch_model": "/model %s", "account_env": "KIMI_HOME"}]"#).unwrap()[0];
        assert_eq!(d.argv("k2", "high"), ["kimi-cli", "-m", "k2", "--think=high"]);
        assert_eq!(d.argv("", ""), ["kimi-cli"]);
        assert_eq!(d.switch("k2", "high"), ["/model k2"]);
        assert_eq!(d.kind().unwrap().env, "KIMI_HOME");
        assert!(parse(r#"[{"name": "two words"}]"#).is_err());
        assert!(parse(r#"[{"name": "x", "account_env": "1X"}]"#).is_err());
        assert!(parse(r#"{"name": "x"}"#).is_err());
    }
}
