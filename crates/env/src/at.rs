//! Where the engine runs: here, or on another machine through a prefix a caller gives, the start
//! of a command (`["ssh", "-o", "BatchMode=yes", "box"]`, as `mallee-machines prefix box --json`
//! says it). Every program is started through `At::command`, the one place that puts the prefix
//! before it.

use std::io::IsTerminal;
use std::path::Path;
use std::process::Command;

/// What is put before every program run; empty, here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct At {
    pub prefix: Vec<String>,
}

impl At {
    pub fn on(prefix: Vec<String>) -> At {
        At { prefix }
    }

    pub fn is_here(&self) -> bool {
        self.prefix.is_empty()
    }

    /// What the machine is called in what is said of a failure there: the prefix's last word
    /// (ssh's target), None here.
    pub fn target(&self) -> Option<&str> {
        self.prefix.iter().rev().find(|w| *w != "--").map(String::as_str)
    }

    fn ssh(&self) -> bool {
        self.prefix.iter().any(|w| Path::new(w).file_name().is_some_and(|n| n == "ssh"))
    }

    /// `built` as it runs here or after the prefix. After it, its folder, environment and words
    /// are one shell line (`cd 'dir' && exec env K=v 'prog' 'arg'…`): ssh's prefix is given that
    /// line, as ssh joins what follows it into one line for the shell there; another prefix
    /// (`docker exec box`) runs it with sh -c, or takes the words as they are when there is no
    /// folder or environment to carry. `tty`: ssh is asked for a terminal when this one is one.
    pub fn command(&self, built: &Command, tty: bool) -> Command {
        let Some((first, rest)) = self.prefix.split_first() else {
            let mut c = Command::new(built.get_program());
            c.args(built.get_args());
            if let Some(d) = built.get_current_dir() {
                c.current_dir(d);
            }
            for (k, v) in built.get_envs() {
                match v {
                    Some(v) => c.env(k, v),
                    None => c.env_remove(k),
                };
            }
            return c;
        };
        let lossy = |s: &std::ffi::OsStr| s.to_string_lossy().into_owned();
        let words: Vec<String> = std::iter::once(built.get_program()).chain(built.get_args()).map(lossy).collect();
        let mut env: Vec<String> = vec![];
        for (k, v) in built.get_envs() {
            match v {
                Some(v) => env.push(format!("{}={}", lossy(k), lossy(v))),
                None => env.extend(["-u".to_string(), lossy(k)]),
            }
        }
        let plain = built.get_current_dir().is_none() && env.is_empty();
        let mut line = String::new();
        if let Some(d) = built.get_current_dir() {
            line += &format!("cd {} && ", quote(&d.to_string_lossy()));
        }
        line += "exec ";
        if !env.is_empty() {
            line += &format!("env {} ", env.iter().map(|w| quote(w)).collect::<Vec<_>>().join(" "));
        }
        line += &words.iter().map(|w| quote(w)).collect::<Vec<_>>().join(" ");
        let mut c = Command::new(first);
        if self.ssh() {
            if tty && std::io::stdin().is_terminal() {
                c.arg("-t");
            }
            c.args(rest);
            c.arg(line);
        } else if plain {
            c.args(rest);
            c.args(words);
        } else {
            c.args(rest);
            c.args(["sh", "-c", &line]);
        }
        c
    }
}

/// A word quoted for a POSIX shell when it needs it.
fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c)) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// The prefix a caller said (`--on-prefix`): a JSON array of words, `[]` for here.
pub fn parse(json: &str) -> Result<At, String> {
    serde_json::from_str(json).map(At::on).map_err(|e| format!("--on-prefix takes a JSON array of words: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(c: &Command) -> Vec<String> {
        std::iter::once(c.get_program()).chain(c.get_args()).map(|s| s.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn put_before_what_runs_as_the_prefix_needs() {
        let mut built = Command::new("podman");
        built.args(["inspect", "--format", "{{.State.Status}}", "it's"]);
        assert_eq!(said(&At::default().command(&built, false)), ["podman", "inspect", "--format", "{{.State.Status}}", "it's"]);
        let ssh = At::on(vec!["/usr/bin/ssh".into(), "-o".into(), "BatchMode=yes".into(), "box".into(), "--".into()]);
        assert_eq!(said(&ssh.command(&built, false)), ["/usr/bin/ssh", "-o", "BatchMode=yes", "box", "--", "exec podman inspect --format '{{.State.Status}}' 'it'\\''s'"]);
        assert_eq!(ssh.target(), Some("box"));
        let docker = At::on(vec!["docker".into(), "exec".into(), "box".into()]);
        assert_eq!(said(&docker.command(&built, false)), ["docker", "exec", "box", "podman", "inspect", "--format", "{{.State.Status}}", "it's"]);
        built.current_dir("/srv/a b").env("K", "v 1");
        assert_eq!(said(&docker.command(&built, false)), ["docker", "exec", "box", "sh", "-c", "cd '/srv/a b' && exec env 'K=v 1' podman inspect --format '{{.State.Status}}' 'it'\\''s'"]);
        assert_eq!(parse(r#"["ssh","box"]"#).unwrap(), At::on(vec!["ssh".into(), "box".into()]));
        assert!(parse("ssh box").is_err());
        assert_eq!(At::default().target(), None);
    }
}
