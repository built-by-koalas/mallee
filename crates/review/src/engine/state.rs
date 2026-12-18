//! A review's state as `mallee review state --json` says it (its `data`): built from the stored review alone, no git.

use serde_json::{json, Value};

use super::model::{quiet, verdict_label, Review};
use super::store::Repo;

/// null for an empty list
fn list(rows: Vec<Value>) -> Value {
    if rows.is_empty() { Value::Null } else { Value::Array(rows) }
}

fn some(n: i64) -> Value {
    if n == 0 { Value::Null } else { json!(n) }
}

pub fn state(repo: &Repo, r: &Review, agent: bool) -> Value {
    let (read, total) = r.read_count();
    let (seen, stops) = r.stop_progress();
    let (added, removed) = r.files.values().fold((0, 0), |(a, d), f| (a + f.added, d + f.removed));
    let threads = r.threads.iter().map(|t| thread_row(r, t, agent)).collect();
    json!({
        "slug": r.slug, "label": r.target.label(&repo.root), "target": r.target,
        "store": repo.path(&r.slug).to_string_lossy(), "root": repo.root,
        "base": r.base, "head": r.head, "checkout": r.checkout, "snapshot": r.snapshot(),
        "summary": r.summary, "files": file_rows(r), "threads": list(threads), "path": stop_rows(r),
        "verdict": verdict_row(r), "checks": r.checks, "gates": gate_rows(repo, r),
        "counts": {"read": read, "files": total, "moved": r.moved(), "open": r.open(), "confirm": r.to_confirm(),
            "seen": seen, "stops": stops, "blockers": r.blockers(), "added": added, "removed": removed},
    })
}

pub fn file_rows(r: &Review) -> Value {
    list(r.files.iter().map(|(path, f)| {
        let mark = if f.stale { "moved" } else if f.read { "read" } else { "" };
        let open = r.threads.iter().filter(|t| t.file == *path && t.live()).count();
        let since = if f.since_added > 0 || f.since_removed > 0 { json!({"added": f.since_added, "removed": f.since_removed}) } else { Value::Null };
        json!({
            "path": path, "status": f.status, "added": f.added, "removed": f.removed,
            "read": f.read, "reviewed": f.read, "stale": f.stale, "mark": mark, "threads": open, "since": since,
            "quiet": quiet(path, f.added, f.removed), "since_added": f.since_added, "since_removed": f.since_removed,
        })
    }).collect())
}

pub fn thread_row(r: &Review, t: &super::model::Thread, agent: bool) -> Value {
    let place = match (t.file.is_empty(), t.line) {
        (true, _) => "review".to_string(),
        (false, 0) => t.file.clone(),
        _ => format!("{}:{}", t.file, t.line),
    };
    let fixable = t.state == "open" && !t.file.is_empty() && (t.kind == "issue" || t.kind == "suggestion") && r.hosted.is_empty();
    let posts: Vec<Value> = t.posts.iter().map(|p| json!({"author": p.author, "at": p.at, "body": p.body, "agent": p.agent})).collect();
    json!({
        "id": t.id, "file": t.file, "line": some(t.line), "end_line": some(t.end_line), "side": t.side,
        "type": t.kind, "severity": t.severity, "state": t.state, "for": t.for_,
        "from": t.from(), "tray": t.tray(), "sender": t.sender(), "to": t.to(r.target.kind == "pr"),
        "where": place, "first": t.first().split('\n').next().unwrap_or_default(), "touched": t.touched,
        "count": t.posts.len(), "author": t.posts.last().map_or("", |p| p.author.as_str()), "actions": t.actions(agent),
        "has_evidence": !t.claim.is_empty(), "fixable": fixable,
        "check": t.check, "suggest": t.suggest, "suggest_from": t.suggest_from, "applied_at": t.applied_at,
        "checks": if t.checks.is_empty() { Value::Null } else { json!(t.checks) },
        "check_passed": t.checks.last().map(|c| c.passed), "addressed_at": t.addressed_at,
        "anchor_text": t.anchor.text, "detached_from": t.detached_from, "remote": t.remote, "posts": posts,
    })
}

pub fn stop_rows(r: &Review) -> Value {
    list(r.path.iter().enumerate().map(|(i, s)| {
        let untouched = !r.files.contains_key(&s.file);
        json!({
            "id": s.id, "n": i + 1, "file": s.file, "line": s.line, "end_line": some(s.end_line), "side": s.side,
            "why": s.why, "part": s.part, "read": s.read, "seen": s.read, "detached": s.detached, "lines": s.lines,
            "threads": r.threads_on_stop(s), "untouched": untouched, "kind": if untouched { "context" } else { "diff" },
            "where": format!("{}:{}", s.file, s.line),
        })
    }).collect())
}

pub fn verdict_row(r: &Review) -> Value {
    json!({
        "verdict": r.verdict, "label": verdict_label(&r.verdict), "by": r.verdict_by, "at": r.verdict_at,
        "summary": r.summary, "blockers": r.blockers(), "confirm": r.to_confirm(), "open": r.open(),
    })
}

pub fn gate_rows(repo: &Repo, r: &Review) -> Value {
    Value::Array(repo.gate_checks().into_iter().map(|(name, text)| json!({"name": name, "text": text, "gate": r.gates.get(&name)})).collect())
}
