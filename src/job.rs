//! A job lives in one tmux session. Its own pane keeps the output and exit status even
//! after the CLI quits. No transcript or command arguments in the registry.
use serde::{Deserialize, Serialize};

// Older tmux can close the PTY without ever publishing pane_dead_status. Zero is a real status.
pub const FORMAT: &str = "#{session_name}\t#{pane_id}\t#{pane_dead}\t#{?#{==:#{pane_dead_status},},#{@mallee_exit},#{pane_dead_status}}\t#{pane_dead_signal}\t#{@mallee_ready}\t#{@mallee_job}";

pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn valid_key(key: &str) -> bool {
    key.as_bytes().first().is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// Resolve symlinks before checking containment, including for a checkout opened via an alias.
pub fn directory(wt: &str, relative: &str) -> Result<String, String> {
    let root = std::path::Path::new(wt).canonicalize().map_err(|e| format!("{wt}: {e}"))?;
    let path = root.join(relative).canonicalize().map_err(|e| format!("{relative}: {e}"))?;
    if std::path::Path::new(relative).is_absolute() || !path.starts_with(&root) || !path.is_dir() {
        return Err(format!("expected a directory inside this worktree: {relative}"));
    }
    path.into_os_string().into_string().map_err(|_| "the directory name is not UTF-8".into())
}

/// A trailing semicolon separates commands even when tmux receives a single argument.
pub fn literal(value: &str) -> String {
    value.strip_suffix(';').map_or_else(|| value.to_owned(), |v| format!(r"{v}\;"))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub name: String,
    pub wt: String,
    pub cwd: String,
    pub owner: String,
    pub thread: Option<String>,
    pub program: String,
    pub head: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub started: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    Ready,
    Exited(i32),
    Signal(String),
}

impl Status {
    pub fn live(&self) -> bool {
        matches!(self, Self::Running | Self::Ready)
    }
    pub fn label(&self) -> String {
        match self {
            Self::Running => "running".into(),
            Self::Ready => "ready".into(),
            Self::Exited(0) => "passed".into(),
            Self::Exited(code) => format!("exit {code}"),
            Self::Signal(s) => format!("stopped {s}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    #[serde(flatten)]
    pub run: Run,
    pub session: String,
    pub pane: String,
    pub status: Status,
}

impl Job {
    pub fn parse(row: &str) -> Option<Self> {
        let mut f = row.splitn(7, '\t');
        let (session, pane, dead, code, signal, ready) = (f.next()?, f.next()?, f.next()?, f.next()?, f.next()?, f.next()?);
        if !session.starts_with("mallee-job-") || !pane.starts_with('%') {
            return None;
        }
        let run: Run = serde_json::from_str(f.next()?).ok()?;
        let (prefix, name) = session.strip_prefix("mallee-job-")?.split_once('-')?;
        if prefix.len() != 20 || !prefix.bytes().all(|b| b.is_ascii_hexdigit()) || name != run.name {
            return None;
        }
        if run.id.len() != 16 || !run.id.bytes().all(|b| b.is_ascii_hexdigit()) || !valid_name(&run.name) || pane[1..].parse::<u32>().is_err() {
            return None;
        }
        let status = match dead {
            "1" if !signal.is_empty() => Status::Signal(signal.into()),
            "1" => Status::Exited(code.parse().unwrap_or(1)),
            "0" if ready == "1" => Status::Ready,
            "0" => Status::Running,
            _ => return None,
        };
        Some(Self {
            run,
            session: session.into(),
            pane: pane.into(),
            status,
        })
    }
}
