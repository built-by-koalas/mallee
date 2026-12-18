//! Where the programs mallee-driver runs run (the agents, and what finds them): here, or on another
//! machine through a prefix a caller gives, the start of a command (`["ssh", "-o",
//! "BatchMode=yes", "box"]`). Every program is started through `command`, the one place that puts
//! the prefix before it. A headless agent's stream folder stays here: its lines go to it and
//! come back over the prefix's own stdin and stdout.

use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

/// What is put before every program run; empty, here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct At {
    pub prefix: Vec<String>,
}

// ponytail: one for the process (mallee-driver starts no threads); to drive two machines at once, two processes
static NOW: Mutex<Vec<String>> = Mutex::new(Vec::new());

impl At {
    pub fn on(prefix: Vec<String>) -> At {
        At { prefix }
    }

    /// Where what is run from now on runs.
    pub fn set(self) {
        *NOW.lock().unwrap_or_else(|e| e.into_inner()) = self.prefix;
    }

    /// Where what is run now runs.
    pub fn now() -> At {
        At { prefix: NOW.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    }

    pub fn is_here(&self) -> bool {
        self.prefix.is_empty()
    }

    /// `built` as it runs here or after the prefix. After it, its folder, environment and words
    /// are one shell line (`cd 'dir' && exec env K=v 'prog' 'arg'…`): ssh's prefix is given that
    /// line, as ssh joins what follows it into one line for the shell there; another prefix
    /// (`docker exec box`) runs it with sh -c, or takes the words as they are when there is no
    /// folder or environment to carry.
    pub fn command(&self, built: &Command) -> Command {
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
            line += &format!("cd {} && ", crate::quote(&d.to_string_lossy()));
        }
        line += "exec ";
        if !env.is_empty() {
            line += &format!("env {} ", env.iter().map(|w| crate::quote(w)).collect::<Vec<_>>().join(" "));
        }
        line += &words.iter().map(|w| crate::quote(w)).collect::<Vec<_>>().join(" ");
        let mut c = Command::new(first);
        c.args(rest);
        let ssh = self.prefix.iter().any(|w| Path::new(w).file_name().is_some_and(|n| n == "ssh"));
        if ssh {
            c.arg(line);
        } else if plain {
            c.args(words);
        } else {
            c.args(["sh", "-c", &line]);
        }
        c
    }
}

/// `built` as it runs where programs run now.
pub fn command(built: &Command) -> Command {
    At::now().command(built)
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
        let mut built = Command::new("tmux"); // any program
        built.args(["ls", "-F", "#{session_name} it's"]);
        // here: itself
        assert_eq!(said(&At::default().command(&built)), ["tmux", "ls", "-F", "#{session_name} it's"]);
        // ssh: one line for the shell there
        let ssh = At::on(vec!["/usr/bin/ssh".into(), "-o".into(), "BatchMode=yes".into(), "box".into()]);
        assert_eq!(said(&ssh.command(&built)), ["/usr/bin/ssh", "-o", "BatchMode=yes", "box", "exec tmux ls -F '#{session_name} it'\\''s'"]);
        // another: the words as they are, or sh -c when a folder or environment goes with them
        let docker = At::on(vec!["docker".into(), "exec".into(), "box".into()]);
        assert_eq!(said(&docker.command(&built)), ["docker", "exec", "box", "tmux", "ls", "-F", "#{session_name} it's"]);
        built.current_dir("/srv/a b").env("K", "v 1").env_remove("TMUX");
        let line = "cd '/srv/a b' && exec env 'K=v 1' -u TMUX tmux ls -F '#{session_name} it'\\''s'";
        assert_eq!(said(&docker.command(&built)), ["docker", "exec", "box", "sh", "-c", line]);
        assert_eq!(said(&ssh.command(&built)).last().unwrap(), line);
        // the folder and environment stay with it here
        let here = At::default().command(&built);
        assert_eq!(here.get_current_dir(), Some(Path::new("/srv/a b")));
        assert_eq!(here.get_envs().count(), 2);
        assert_eq!(parse(r#"["ssh","box"]"#).unwrap(), At::on(vec!["ssh".into(), "box".into()]));
        assert!(parse("ssh box").is_err());
    }
}
