//! Attribute each measured reply once. A board completion is a claim, never a check.
use super::{Answer, plain, usage};
use mallee::{board, factory};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
struct Check {
    name: String,
    commit: String,
    exit: Option<i32>,
    expected: bool,
}

#[derive(Serialize)]
struct Attempt {
    step: String,
    number: u32,
    assignment: board::Assignment,
    checks: Vec<Check>,
    tokens: u64,
}

#[derive(Default, Serialize)]
struct Report {
    tasks: BTreeMap<String, Vec<Attempt>>,
    unattributed: u64,
    total: u64,
}

impl Report {
    fn charge(&mut self, agent: &str, thread: &str, at: i64, tokens: u64) {
        self.total += tokens;
        let mut owners = self.tasks.values_mut().flatten().filter(|a| {
            let s = &a.assignment;
            !thread.is_empty() && s.agent == agent && s.thread.as_deref() == Some(thread)
                && s.started <= at && s.ended.is_none_or(|end| at < end)
        });
        match (owners.next(), owners.next()) {
            (Some(owner), None) => owner.tokens += tokens,
            _ => self.unattributed += tokens,
        }
    }
}

fn checks(evidence: &[factory::Evidence]) -> Vec<Check> {
    evidence.iter().filter_map(|e| match e {
        factory::Evidence::Command { name, commit, exit, expected, .. } => Some(Check {
            name: name.clone(), commit: commit.clone(), exit: *exit, expected: *expected,
        }),
        _ => None,
    }).collect()
}

pub(super) fn run(ans: &Answer, json: bool) -> Result<(), String> {
    let root = mallee::sub::root()?;
    let mut report = Report::default();
    for task in board::read(&board::file(&root)) {
        for (i, assignment) in task.attempts.into_iter().enumerate() {
            report.tasks.entry(format!("board/{}", task.n)).or_default().push(Attempt {
                step: "assignment".into(), number: i as u32 + 1, assignment, checks: vec![], tokens: 0,
            });
        }
    }
    let dir = std::path::Path::new(&root);
    if dir.join(".git").exists() {
        for run in factory::runs(dir)? {
            for step in run.steps {
                for attempt in step.attempts {
                    let (agent, thread) = attempt.sub.map(|s| (s.choice.agent, s.conversation)).unwrap_or_default();
                    let assignment = board::Assignment {
                        agent, thread: thread.filter(|_| run.setup.host.ssh.is_none()),
                        // Factory timestamps include the second in which the final reply arrived.
                        started: attempt.started, ended: attempt.ended.map(|t| t.saturating_add(1)),
                    };
                    report.tasks.entry(format!("factory/{}", run.id)).or_default().push(Attempt {
                        step: step.id.clone(), number: attempt.number, assignment, checks: checks(&attempt.evidence), tokens: 0,
                    });
                }
            }
        }
    }
    usage::visit_replies(ans.days, ans.as_of, |agent, thread, at, tokens| report.charge(agent, thread, at, tokens))
        .map_err(|e| e.to_string())?;
    if report.total != ans.used.iter().map(|r| r.input + r.cache_read + r.cache_write + r.output).sum::<u64>() {
        return Err("Usage changed during attribution. Run mallee usage --tasks again.".into());
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        for (task, attempts) in report.tasks {
            println!("{}  {} tokens", plain(&task), attempts.iter().map(|a| a.tokens).sum::<u64>());
            for a in attempts {
                println!("  {} #{}  {}  {} tokens", plain(&a.step), a.number, plain(&a.assignment.agent), a.tokens);
                for c in a.checks {
                    let result = match c.exit { None => "incomplete", Some(_) if c.expected => "as expected", _ => "unexpected" };
                    println!("    {}  {}  {result}", plain(&c.name), plain(&c.commit));
                }
            }
        }
        println!("Unattributed  {} tokens\nAll  {} tokens", report.unattributed, report.total);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_handoff_and_ambiguous_ownership_reconcile() {
        let attempt = |thread: &str, started, ended| Attempt {
            assignment: board::Assignment { agent: "claude".into(), thread: Some(thread.into()), started, ended },
            step: "assignment".into(), number: 1, checks: vec![], tokens: 0,
        };
        let mut r = Report::default();
        r.tasks.insert("one".into(), vec![attempt("a", 1, Some(5)), attempt("b", 5, None)]);
        r.tasks.insert("two".into(), vec![attempt("a", 5, None), attempt("b", 8, None)]);
        for (thread, at, n) in [("a", 4, 1), ("a", 5, 2), ("b", 6, 4), ("b", 9, 8), ("lead", 7, 16)] {
            r.charge("claude", thread, at, n);
        }
        assert_eq!(r.tasks["one"].iter().map(|a| a.tokens).collect::<Vec<_>>(), [1, 4]);
        assert_eq!(r.tasks["two"][0].tokens, 2);
        assert_eq!((r.unattributed, r.total), (24, 31));
        assert!(checks(&[factory::Evidence::File { path: "done".into() }]).is_empty());
    }
}
