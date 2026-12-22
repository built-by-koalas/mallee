//! The removal preview the CLI shows before it changes Git.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Preview {
    pub name: String,
    pub path: String,
    pub branch: Option<String>,
    pub head: String,
    pub tracked: usize,
    pub untracked: usize,
    pub ignored: usize,
    pub samples: Vec<String>,
    pub ignored_samples: Vec<String>,
    pub running: Vec<String>,
    pub blockers: Vec<String>,
    pub stamp: String,
}

impl Preview {
    pub fn blocked(&self) -> bool {
        self.tracked + self.untracked > 0 || !self.running.is_empty() || !self.blockers.is_empty()
    }

    pub fn problems(&self) -> Vec<String> {
        let mut lines = self.blockers.clone();
        if self.tracked + self.untracked > 0 {
            let mut counts = Vec::new();
            for (n, label) in [(self.tracked, "tracked change"), (self.untracked, "untracked file")] {
                if n > 0 { counts.push(format!("{n} {label}{}", if n == 1 { "" } else { "s" })); }
            }
            lines.push(format!("{} · {}", counts.join(" · "), self.samples.join(", ")));
        }
        if !self.running.is_empty() {
            lines.push(format!("Still running · {}", self.running.join(", ")));
        }
        lines
    }

    pub fn ignored_note(&self) -> String {
        let more = self.ignored.saturating_sub(self.ignored_samples.len());
        let tail = if more == 0 { String::new() } else { format!(" and {more} more") };
        let paths = if self.ignored == 1 { "path" } else { "paths" };
        format!("Removal deletes {} ignored {paths} · {}{tail}", self.ignored, self.ignored_samples.join(", "))
    }
}
