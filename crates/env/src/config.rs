//! What an environment is made from, as mallee's config says it (`[env]`, `[[service]]`, `[tools]`,
//! `[dotfiles]`): read from TOML or from JSON (keys as in TOML).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// The environment's config: `[env]`, `[[service]]`, `[tools]`, `[dotfiles]`. Other keys are
/// mallee's own and left alone.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub env: Settings,
    pub service: Vec<Service>,
    pub tools: Tools,
    pub dotfiles: Dotfiles,
}

/// `[env]`: what the container is.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// the image, over the worktree's devcontainer.json and its stack
    pub image: Option<String>,
    /// run in a fresh container, on its terminal
    pub setup: Vec<String>,
    /// run on the image to build one of the repository's own (`build`)
    pub image_setup: Vec<String>,
    /// what is listened on when the environment is ready
    pub ports: Vec<u16>,
    /// the port a browser opens
    pub page: Option<u16>,
    /// this computer's ports reached from inside, at the same port (socat forwarders)
    pub host_ports: Vec<u16>,
    /// worktree paths (globs) the container keeps in volumes of its own
    pub container_only: Vec<String>,
    /// absolute paths inside kept in volumes of the repository's, shared by its worktrees
    pub cache: Vec<String>,
    /// environment variables passed in, as this process has them
    pub pass: Vec<String>,
    pub compose: Compose,
}

/// `[env.compose]`: a compose file's service as the environment, in place of a container of
/// mallee's.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Compose {
    /// the file, inside the worktree
    pub file: Option<String>,
    /// the service, else `app`
    pub service: Option<String>,
}

impl Compose {
    pub fn service_name(&self) -> &str {
        self.service.as_deref().filter(|s| !s.is_empty()).unwrap_or("app")
    }

    /// Whether the file is inside the worktree and the service one name.
    pub fn validate(&self) -> Result<(), String> {
        let Some(file) = self.file.as_deref().filter(|f| !f.is_empty()) else {
            return match self.service.as_deref().filter(|s| !s.is_empty()) {
                Some(_) => Err("env.compose.service needs env.compose.file".into()),
                None => Ok(()),
            };
        };
        let clean = crate::clean(file);
        if Path::new(&clean).is_absolute() || clean == ".." || clean.starts_with("../") {
            return Err(format!("env.compose.file {file:?} must be inside the worktree"));
        }
        if self.service_name().contains(['/', ' ', '\t', '\r', '\n']) {
            return Err(format!("env.compose.service {:?} must be one service name", self.service_name()));
        }
        Ok(())
    }
}

/// `[[service]]`: a program kept running in the environment.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct Service {
    pub id: String,
    /// (Go's JSON says none as null)
    #[serde(default, deserialize_with = "null_as_empty")]
    pub run: Vec<String>,
    /// a command that exits 0 while it answers
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub health: Vec<String>,
    /// started on `up`
    #[serde(default)]
    pub autostart: bool,
    #[serde(default, skip_serializing_if = "Restart::is_never")]
    pub restart: Restart,
    /// seconds before health counts (0: 60), and how long `wait` waits at least
    #[serde(default, skip_serializing_if = "is_zero")]
    pub grace: u32,
}

/// When a service is started again.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum Restart {
    #[default]
    #[serde(rename = "")]
    Never,
    #[serde(rename = "on-failure")]
    OnFailure,
    /// when its health fails three times running
    #[serde(rename = "on-unhealthy")]
    OnUnhealthy,
}

impl Restart {
    fn is_never(&self) -> bool {
        *self == Restart::Never
    }
}

fn null_as_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(Option::<Vec<String>>::deserialize(d)?.unwrap_or_default())
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// `[tools]`: files of this computer's home carried into the environment's.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Tools {
    pub copy: Vec<String>,
    /// logins: placed 0600, never over one mallee did not place
    pub credentials: Vec<String>,
    /// placed on every `up`
    pub carry_credentials: bool,
}

/// `[dotfiles]`: a person's own setup.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Dotfiles {
    /// into the home of the machine the environment runs on
    pub machine: Vec<String>,
    /// into every environment's home (an absolute path outside the home, to that path)
    pub env: Vec<String>,
    /// what a shell in the environment runs, where the environment has it
    pub shell: Option<String>,
    /// installed when missing
    pub packages: Vec<String>,
    /// run with sh -lc after packages and files
    pub setup: Vec<String>,
}

impl Config {
    /// A config from JSON (`{…}`) or TOML.
    pub fn parse(text: &str) -> Result<Config, String> {
        if text.trim_start().starts_with('{') {
            return serde_json::from_str(text).map_err(|e| format!("the config is not JSON mallee-env reads: {e}"));
        }
        toml::from_str(text).map_err(|e| format!("the config is not TOML mallee-env reads: {e}"))
    }

    /// A config given as JSON itself, else as the path of a JSON or TOML file.
    pub fn read(given: &str) -> Result<Config, String> {
        if given.trim_start().starts_with('{') {
            return Config::parse(given);
        }
        Config::parse(&std::fs::read_to_string(given).map_err(|e| format!("{given}: {e}"))?)
    }
}

impl Settings {
    /// The variables `pass` names, as this process has them.
    pub fn passing(&self) -> BTreeMap<String, String> {
        self.pass.iter().filter_map(|n| std::env::var(n).ok().filter(|v| !v.is_empty()).map(|v| (n.clone(), v))).collect()
    }

    /// Listening ports without those forwarded to this computer.
    pub fn without_forwarded(&self, ports: Vec<u16>) -> Vec<u16> {
        ports.into_iter().filter(|p| !self.host_ports.contains(p)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_from_toml_or_json_alike() {
        let toml = r#"
[env]
image = "fixture/image:1"
ports = [3000]
page = 3000
sync_ignore = ["target"]
[env.compose]
file = "compose.yaml"
[[service]]
id = "web"
run = ["serve"]
restart = "on-unhealthy"
health = ["curl", "-f", "localhost:3000"]
[dotfiles]
shell = "zsh"
"#;
        let json = r#"{"env": {"image": "fixture/image:1", "ports": [3000], "page": 3000, "compose": {"file": "compose.yaml"}},
          "service": [{"id": "web", "run": ["serve"], "restart": "on-unhealthy", "health": ["curl", "-f", "localhost:3000"], "autostart": false}],
          "tools": {}, "dotfiles": {"shell": "zsh"}}"#;
        let a = Config::parse(toml).unwrap();
        assert_eq!(a, Config::parse(json).unwrap());
        assert_eq!(a.service[0].restart, Restart::OnUnhealthy);
        assert_eq!(a.env.compose.service_name(), "app");
        assert!(Config::parse("[[service]]\nid = \"x\"\nrestart = \"always\"\n").is_err());
        assert!(Config::parse(r#"{"service": [{"id": "x", "run": null}]}"#).unwrap().service[0].run.is_empty());
    }

    #[test]
    fn a_compose_file_stays_inside_the_worktree() {
        let c = |file: &str, service: &str| Compose { file: Some(file.into()).filter(|f: &String| !f.is_empty()), service: Some(service.into()).filter(|s: &String| !s.is_empty()) };
        assert!(c("compose.yaml", "").validate().is_ok());
        assert!(c("../x.yaml", "").validate().is_err());
        assert!(c("/x.yaml", "").validate().is_err());
        assert!(c("a.yaml", "two words").validate().is_err());
        assert!(c("", "web").validate().is_err());
    }
}
