//! An agent's accounts: its several sign-ins, each in a folder of its own that a variable names
//! as it starts (claude's CLAUDE_CONFIG_DIR, codex's CODEX_HOME, pi's PI_CODING_AGENT_DIR). The
//! default one is the agent's own folder; the others are mallee's, in
//! `$XDG_CONFIG_HOME/mallee/accounts/<agent>/<name>`. Which one a repository starts an agent on, by
//! `mallee account use`, is in `$XDG_CONFIG_HOME/mallee/accounts.json`. Whether someone signed in is
//! told by whether a file is there, never by what is in it: no key or sign-in file is read.

use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The agent's usual folder, which no variable names.
pub const DEFAULT: &str = "default";

/// What an agent keeps its accounts by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kind {
    pub agent: String,
    /// the variable that names its folder
    pub env: String,
    /// its own folder, under the home folder; "" where it is not known (an agent declared)
    pub home: String,
    /// the file it writes once someone signs in; "" where none is known
    pub signed_in: String,
    /// the systems it keeps a sign-in elsewhere on (a keychain), by Go's names (darwin, linux)
    pub keychain: Vec<String>,
    /// what of its own folder an account links to: its setup, not its sign-in
    pub shared: Vec<String>,
}

/// Whether someone signed in to an account.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LoggedIn {
    Yes,
    No,
    /// it may keep the sign-in elsewhere (a keychain), or its file is not known
    Unknown,
}

/// One account of an agent.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub agent: String,
    pub name: String,
    /// its folder; "" for the default one of an agent whose own folder is not known
    pub home: String,
    pub default: bool,
    pub logged_in: LoggedIn,
    /// what of the agent's own folder it links to, by name; none for the default one
    pub shared: Vec<String>,
}

/// The agents built in that keep accounts, in their order.
pub fn builtin() -> Vec<Kind> {
    let kind = |agent: &str, env: &str, home: &str, signed_in: &str, keychain: &[&str], shared: &[&str]| Kind {
        agent: agent.into(),
        env: env.into(),
        home: home.into(),
        signed_in: signed_in.into(),
        keychain: keychain.iter().map(|s| s.to_string()).collect(),
        shared: shared.iter().map(|s| s.to_string()).collect(),
    };
    vec![
        // its setup, the hooks in settings.json among it; not .credentials.json, .claude.json (the
        // account it is signed in as), projects, sessions, todos, history.jsonl or caches. On macOS
        // its sign-in is in the Keychain.
        kind("claude", "CLAUDE_CONFIG_DIR", ".claude", ".credentials.json", &["darwin"], &[
            "settings.json", "CLAUDE.md", "skills", "commands", "agents", "plugins", "output-styles", "hooks", "statusline.sh",
            "statusline-command.sh",
        ]),
        // auth.json, or the system's keyring when its config says so
        kind("codex", "CODEX_HOME", ".codex", "auth.json", &["darwin", "linux", "windows"], &[]),
        kind("pi", "PI_CODING_AGENT_DIR", ".pi/agent", "auth.json", &[], &[]),
    ]
}

/// mallee's config folder: `$XDG_CONFIG_HOME/mallee`, else `~/.config/mallee`.
pub fn mallee_dir() -> Option<PathBuf> {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|x| !x.is_empty()) {
        Some(x) => Some(PathBuf::from(x).join("mallee")),
        None => Some(PathBuf::from(std::env::var_os("HOME")?).join(".config").join("mallee")),
    }
}

/// Where mallee keeps the accounts it makes, a folder for each agent.
fn accounts_dir() -> Option<PathBuf> {
    mallee_dir().map(|d| d.join("accounts"))
}

/// Whether a folder is one of mallee's accounts: an agent started on one hands its variable on.
fn in_accounts(dir: &Path) -> bool {
    accounts_dir().is_some_and(|root| dir.starts_with(root))
}

/// The folder an agent keeps an account's things in. The default one is what its variable says,
/// or its own folder when nothing does; None where that is not known.
pub fn home_of(kind: &Kind, account: &str) -> Option<PathBuf> {
    if !account.is_empty() && account != DEFAULT {
        return Some(accounts_dir()?.join(&kind.agent).join(account));
    }
    if let Some(set) = std::env::var_os(&kind.env).filter(|s| !s.is_empty() && !in_accounts(Path::new(s))) {
        return Some(set.into());
    }
    match kind.home.as_str() {
        "" => None,
        home => Some(PathBuf::from(std::env::var_os("HOME")?).join(home)),
    }
}

/// What an account can be called: a folder's name anywhere.
pub fn valid_name(name: &str) -> bool {
    name.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// An agent's accounts by name, default first.
pub fn names(kind: &Kind) -> Vec<String> {
    let mut found: Vec<String> = accounts_dir()
        .and_then(|d| std::fs::read_dir(d.join(&kind.agent)).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n != DEFAULT && valid_name(n))
        .collect();
    found.sort(); // os.ReadDir's order
    [vec![DEFAULT.to_string()], found].concat()
}

/// This system, by Go's name for it.
fn system() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        os => os,
    }
}

/// Whether someone signed in to an agent in a folder, by whether a file is there.
pub fn logged_in(kind: &Kind, dir: Option<&Path>) -> LoggedIn {
    let Some(dir) = dir else { return LoggedIn::Unknown };
    if !kind.signed_in.is_empty() && std::fs::metadata(dir.join(&kind.signed_in)).is_ok() {
        return LoggedIn::Yes;
    }
    // the agent has never run with it: nothing there, or only the setup it shares
    let ran = std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        !e.file_type().is_ok_and(|t| t.is_symlink()) || !kind.shared.iter().any(|s| *s == e.file_name().to_string_lossy())
    });
    if !ran {
        return LoggedIn::No;
    }
    match kind.signed_in.is_empty() || kind.keychain.iter().any(|k| k == system()) {
        true => LoggedIn::Unknown,
        false => LoggedIn::No,
    }
}

/// What of an agent's own folder one of its accounts links to.
pub fn shared_in(kind: &Kind, name: &str) -> Vec<String> {
    let (Some(from), Some(dir)) = (home_of(kind, DEFAULT), home_of(kind, name)) else { return vec![] };
    if name == DEFAULT {
        return vec![];
    }
    kind.shared.iter().filter(|e| std::fs::read_link(dir.join(e)).is_ok_and(|to| to == from.join(e))).cloned().collect()
}

/// Every account of each agent given, by agent, the default first.
pub fn all(kinds: &[Kind]) -> Vec<Account> {
    kinds
        .iter()
        .flat_map(|k| {
            names(k).into_iter().map(|name| {
                let home = home_of(k, &name);
                Account {
                    agent: k.agent.clone(),
                    logged_in: logged_in(k, home.as_deref()),
                    home: home.map(|h| h.display().to_string()).unwrap_or_default(),
                    default: name == DEFAULT,
                    shared: shared_in(k, &name),
                    name,
                }
            })
        })
        .collect()
}

/// The account an agent is started on, when one is named: None for the default; one it has not
/// is refused, with those it has.
pub fn chosen(kind: &Kind, named: &str) -> Result<Option<String>, String> {
    if named.is_empty() || named == DEFAULT {
        return Ok(None);
    }
    let have = names(kind);
    match have.iter().any(|n| n == named) {
        true => Ok(Some(named.to_string())),
        false => Err(format!("{} has no account {named} — it has {}", kind.agent, have.join(", "))),
    }
}

/// The variable and the folder that start an agent on an account; None for the default.
pub fn env(kind: &Kind, account: &str) -> Option<(String, PathBuf)> {
    match account {
        "" | DEFAULT => None,
        a => Some((kind.env.clone(), home_of(kind, a)?)),
    }
}

/// The account a repository, by its main checkout's folder name, was told to start an agent on
/// (`mallee account use`); None where it was told none.
pub fn placed(repository: &str, agent: &str) -> Option<String> {
    let data = std::fs::read(mallee_dir()?.join("accounts.json")).ok()?;
    let said: BTreeMap<String, BTreeMap<String, String>> = serde_json::from_slice(&data).ok()?;
    said.get(repository)?.get(agent).filter(|n| !n.is_empty()).cloned()
}

/// A declared agent's account variable checked: a variable's name.
pub fn valid_env(name: &str) -> bool {
    name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_variables() {
        assert!(valid_name("work") && valid_name("w2-x_y") && !valid_name("Work") && !valid_name("-a") && !valid_name(""));
        assert!(valid_env("X_HOME") && valid_env("_a1") && !valid_env("1A") && !valid_env("A-B") && !valid_env(""));
    }

    #[test]
    fn signed_in_by_a_file_alone() {
        let dir = std::env::temp_dir().join(format!("mallee-driver-accounts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pi = builtin().into_iter().find(|k| k.agent == "pi").unwrap();
        assert_eq!(logged_in(&pi, Some(&dir)), LoggedIn::No);
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        assert_eq!(logged_in(&pi, Some(&dir)), LoggedIn::No);
        std::fs::write(dir.join("auth.json"), "secret").unwrap();
        assert_eq!(logged_in(&pi, Some(&dir)), LoggedIn::Yes);
        assert_eq!(logged_in(&pi, None), LoggedIn::Unknown);
        let declared = Kind { agent: "x".into(), env: "X_HOME".into(), home: String::new(), signed_in: String::new(), keychain: vec![], shared: vec![] };
        assert_eq!(logged_in(&declared, Some(&dir)), LoggedIn::Unknown);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
