//! The rest of what a review does that a program calls, in process: the reviews kept here, one file's rows with
//! its findings, the repository's rules and gates, what an agent is told to fix, a finding's check run and its
//! suggestion applied, and a pull request: listed, described, opened (fetched, in a checkout of its own).
//! Each answers what `mallee review … --json` puts in `data`.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};

use super::model::{Check, Review, Target, Thread};
use super::store::Repo;
use super::write::{lines, now, Author};
use crate::{Error, Result};

fn refuse(message: impl Into<String>, fix: &str) -> Error {
    Error { code: "refused".into(), message: message.into(), fix: fix.into() }
}

fn git(dir: &str, args: &[&str]) -> Result<String> {
    let out = Command::new("git").current_dir(dir).args(args).output().map_err(|e| refuse(format!("git: {e}"), ""))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(refuse(String::from_utf8_lossy(&out.stderr).trim().to_string(), ""))
}

fn gh(dir: &str, args: &[&str]) -> Result<Vec<u8>> {
    let out = Command::new("gh").current_dir(dir).args(args).stdin(Stdio::null()).output().map_err(|_| refuse("`gh` is not on PATH; it is what talks to GitHub", ""))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    Err(refuse(String::from_utf8_lossy(&out.stderr).trim().to_string(), ""))
}

/// A file kept beside the reviews, while younger than `fresh`.
fn cached(path: &Path, fresh: Duration) -> Option<Vec<u8>> {
    let age = std::fs::metadata(path).ok()?.modified().ok().and_then(|m| SystemTime::now().duration_since(m).ok())?;
    (age < fresh).then(|| std::fs::read(path).ok()).flatten()
}

/// Where a finding is: `review`, a file, or `file:line`.
pub fn place(t: &Thread) -> String {
    match (t.file.is_empty(), t.line) {
        (true, _) => "review".into(),
        (false, 0) => t.file.clone(),
        _ => format!("{}:{}", t.file, t.line),
    }
}

/// An open issue or suggestion on a file: an agent's to fix.
pub fn fixable(t: &Thread) -> bool {
    t.standing() == "open" && !t.file.is_empty() && (t.kind == "issue" || t.kind == "suggestion")
}

// --- rules (.mallee/rules.md) ---

/// `- what [glob, glob]` lines: the words, and the paths they reach (none: every path).
pub fn rules(repo: &Repo) -> Vec<(String, Vec<String>)> {
    let body = std::fs::read_to_string(Path::new(&repo.main_checkout()).join(".mallee/rules.md")).unwrap_or_default();
    body.split('\n').filter_map(rule_line).collect()
}

fn rule_line(line: &str) -> Option<(String, Vec<String>)> {
    let rest = line.trim_start().strip_prefix(['-', '*'])?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim();
    let (text, scope) = match rest.strip_suffix(']').and_then(|r| r.rsplit_once('[')).filter(|(_, s)| !s.contains(']')) {
        Some((text, scope)) => (text.trim_end(), scope.split(',').map(str::trim).filter(|g| !g.is_empty()).map(String::from).collect()),
        None => (rest, vec![]),
    };
    (!text.is_empty()).then(|| (text.to_string(), scope))
}

/// A rule written at the end of .mallee/rules.md (the file made, with its heading, when there is none).
pub fn learn(repo: &Repo, text: &str, scope: &[String]) -> Result<()> {
    use std::io::Write as _;
    if text.trim().is_empty() {
        return Err(refuse("a rule needs words", "`mallee review learn \"Controllers never call the database.\" --path src/controllers/**`"));
    }
    let full = Path::new(&repo.main_checkout()).join(".mallee/rules.md");
    let fail = |e: std::io::Error| refuse(e.to_string(), "");
    std::fs::create_dir_all(full.parent().unwrap_or(Path::new("."))).map_err(fail)?;
    let mut f = std::fs::OpenOptions::new().append(true).create(true).open(&full).map_err(fail)?;
    if f.metadata().map(|m| m.len() == 0).unwrap_or(false) {
        f.write_all(b"# Rules\n\nWhat this repository accepts and refuses, one line each; paths it applies to in brackets.\n\n").map_err(fail)?;
    }
    let mut line = format!("- {}", text.trim());
    if !scope.is_empty() {
        line += &format!(" [{}]", scope.join(", "));
    }
    writeln!(f, "{line}").map_err(fail)
}

pub fn rules_json(repo: &Repo) -> Value {
    Value::Array(rules(repo).into_iter().map(|(text, scope)| if scope.is_empty() { json!({"text": text}) } else { json!({"text": text, "scope": scope}) }).collect())
}

/// A single-file patch with full context, without the checkout fallback or review annotations.
pub fn patch_rows(out: &str) -> impl Iterator<Item = crate::Row> + '_ {
    let (mut old, mut new, mut body) = (0u64, 0u64, false);
    out.split('\n').filter_map(move |line| {
        if !body {
            if let Some(h) = line.strip_prefix("@@ -") {
                let num = |s: &str| s.split(',').next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(1).saturating_sub(1);
                let mut parts = h.split(' ');
                old = num(parts.next().unwrap_or("1"));
                new = num(parts.next().unwrap_or("+1").trim_start_matches('+'));
                body = true;
            }
            return None;
        }
        let kind = match line.as_bytes().first()? {
            b'-' => "del",
            b'+' => "add",
            b' ' => "context",
            _ => return None,
        };
        if kind != "add" { old += 1; }
        if kind != "del" { new += 1; }
        Some(crate::Row { kind: kind.into(), old: (kind != "add").then_some(old), new: (kind != "del").then_some(new), text: line[1..].into(), ..Default::default() })
    })
}

impl Review {
    // --- gates ---

    /// A gate of .mallee/gates.md judged: pass, warn or fail, and why.
    pub fn set_gate(&mut self, repo: &Repo, name: &str, state: &str, note: &str, by: &str) -> Result<()> {
        let known = repo.gate_checks().iter().any(|(n, _)| n == name);
        let what = if !known { name } else if !["pass", "warn", "fail"].contains(&state) { state } else { "" };
        if !what.is_empty() {
            return Err(refuse(format!("no check or state called `{what}` — `mallee review gates` lists the checks; states are pass, warn and fail"), ""));
        }
        self.gates.insert(name.into(), super::model::Gate { state: state.into(), note: note.into(), by: by.into(), at: now() });
        self.touch();
        Ok(())
    }

    // --- a file's rows ---

    /// One file as rows (context, add, del with their numbers), each with the findings on it and its stop.
    pub fn file_rows(&self, repo: &Repo, path: &str) -> Result<Value> {
        let mut args = vec!["--literal-pathspecs", "-c", "core.quotePath=true", "diff", "--no-ext-diff", "--no-textconv", "--no-color", "--no-renames", "-U1000000", "--src-prefix=a/", "--dst-prefix=b/", &self.base];
        if !self.head.is_empty() {
            args.push(&self.head);
        }
        args.extend(["--", path]);
        let out = git(&repo.root, &args)?;
        let mut rows: Vec<_> = patch_rows(&out).map(|r| (r.kind, r.old.unwrap_or(0) as i64, r.new.unwrap_or(0) as i64, r.text)).collect();
        if rows.is_empty() && out.lines().any(|l| l.starts_with("Binary files ")) {
            let status = self.files.get(path).map_or("M".to_string(), |f| f.status.clone());
            return Ok(json!({"file": path, "status": status, "rows": [{"kind": "context", "text": "binary: not shown"}]}));
        }
        if rows.is_empty() {
            let fresh = self.content(repo, path, "new")?;
            let was = self.content(repo, path, "old")?;
            let all = if fresh.is_empty() { vec![] } else { lines(&fresh) };
            let kind = if was.trim().is_empty() { "add" } else { "context" };
            rows = all.into_iter().enumerate().map(|(i, t)| (kind.to_string(), if kind == "add" { 0 } else { i as i64 + 1 }, i as i64 + 1, t)).collect();
        }
        let rows: Vec<Value> = rows.into_iter().map(|(kind, o, n, text)| {
            let (line, side) = if kind == "del" { (o, "old") } else { (n, "new") };
            let threads: Vec<&str> = self.threads.iter().filter(|t| t.file == path && t.line == line && t.side == side
                && t.state != "detached" && (t.anchor.text.is_empty() || t.anchor.text == text)).map(|t| t.id.as_str()).collect();
            let stop = self.path.iter().filter(|s| side == "new" && s.covers(path, line)).next_back().map(|s| s.id.clone());
            let mut row = json!({"kind": kind, "text": text});
            if o > 0 { row["old"] = json!(o); }
            if n > 0 { row["new"] = json!(n); }
            if !threads.is_empty() { row["threads"] = json!(threads); }
            if let Some(s) = stop { row["stop"] = json!(s); }
            row
        }).collect();
        let status = self.files.get(path).map_or("M".to_string(), |f| f.status.clone());
        Ok(json!({"file": path, "status": status, "rows": rows}))
    }

    // --- what an agent is told to fix ---

    fn agent_target(&self) -> String {
        format!("{}@{}", self.slug, self.snapshot())
    }

    /// These findings (else every fixable one) as one task for an agent.
    pub fn fix_prompt(&self, ids: &[&str]) -> Result<String> {
        if !self.hosted.is_empty() {
            return Err(refuse(format!("this review is hosted on {}: its worktree is not here to fix in", self.hosted), "open it where it is hosted"));
        }
        let mut ts: Vec<&Thread> = vec![];
        for id in ids {
            let t = self.threads.iter().find(|t| t.id == *id).ok_or_else(|| refuse(format!("no finding called `{id}` — `mallee review threads` lists them"), ""))?;
            if !fixable(t) {
                return Err(refuse(format!("{id} is not an agent's to fix: only an open issue or suggestion on a file is"), "`mallee review threads` lists them"));
            }
            ts.push(t);
        }
        if ids.is_empty() {
            ts = self.threads.iter().filter(|t| fixable(t)).collect();
        }
        if ts.is_empty() {
            return Err(refuse("nothing here is an agent's to fix", "an open issue or suggestion on a file is"));
        }
        let id = if ts.len() == 1 { ts[0].id.as_str() } else { "ID" };
        let named = ts.iter().map(|t| format!("{} ({})", t.id, place(t))).collect::<Vec<_>>().join(", ");
        let target = self.agent_target();
        // one whose line is gone says what it was written on: the file no longer does
        let gone: String = ts.iter().filter(|t| t.state == "detached" && !t.anchor.text.is_empty()).map(|t| {
            let around = |lines: &[String]| lines.iter().map(|l| format!("\n  {l}")).collect::<String>();
            format!("\n\n{} is outdated: its line has changed since. {} as it was (> its line):\n```{}\n> {}{}\n```", t.id, place(t), around(&t.anchor.before), t.anchor.text, around(&t.anchor.after))
        }).collect();
        Ok(format!("Fix the findings of the review in this worktree, one at a time: {named}. \
            Pass `-t {target}` to every mallee review command. If the review changed, stop and say so. \
            Read each with `mallee review -t {target} show {id}`, and `mallee review -t {target} brief` once for the review and this repository's rules. \
            Make the smallest change that resolves it at its root, run what checks it, \
            then claim it with `mallee review -t {target} address {id} -m \"what you changed and how you checked it\"` before starting the next. \
            One you cannot fix, leave open and say why. \
            Do not resolve, commit or push: the reviewer confirms.{gone}"))
    }

    /// What an agent is told to review this change with, before the person reads it: findings filed, nothing fixed.
    pub fn pass_prompt(&self) -> Result<String> {
        if !self.hosted.is_empty() {
            return Err(refuse(format!("this review is hosted on {}: its worktree is not here to review in", self.hosted), "open it where it is hosted"));
        }
        let (slug, base, target) = (&self.slug, &self.base, self.agent_target());
        let diff = if self.head.is_empty() { format!("git diff {base}") } else { format!("git diff {base}..{}", self.head) };
        Ok(format!("Give the change in the review `{slug}` a first pass, before the person reads it. \
            Pass `-t {target}` to every mallee review command. If the review changed, stop and say so. \
            Read `mallee review -t {target} brief` for what it is of and this repository's rules, `mallee review -t {target} files` for its files, \
            and the change itself with `{diff}` in {checkout}; a new file the diff leaves out (untracked), read whole there. \
            Judge it as a careful reviewer: does it do what it says, is it the smallest change, does it reuse what is here, is it tested where it can break, edges and errors, names, safety. \
            File each finding that holds up on its line with `mallee review -t {target} add -f FILE -l LINE --type TYPE --severity SEVERITY \"what and why\"` \
            (TYPE one of issue, suggestion, question; SEVERITY one of blocker, major, minor, nit; on a removed line add `--side old` with its old line number), \
            and nothing you are unsure of. If the brief shows no summary yet, write one line with `mallee review -t {target} summary -m \"...\"`; else say it in your reply. \
            Do not change any file, resolve, commit or push: the person reviews your findings with the change.", checkout = self.checkout))
    }

    // --- a finding's check, and its suggestion ---

    /// The command a finding carries, run in the repository (five minutes at most): the run kept on it.
    pub fn run_check(&mut self, repo: &Repo, id: &str, by: &Author) -> Result<Check> {
        let t = self.thread_mut(id)?;
        if t.check.is_empty() {
            return Err(refuse(format!("`{id}` carries no check"), &format!("file one with `mallee review add --check \"go test ./...\"`, or `mallee review check {id} --set \"…\"`")));
        }
        let run = run(&repo.root, &t.check, &by.name);
        t.checks.push(run.clone());
        self.touch();
        Ok(run)
    }

    /// The edit a finding suggests, made on disk, if the lines it replaces are still what they were.
    pub fn apply(&mut self, id: &str) -> Result<()> {
        let checkout = self.checkout.clone();
        let t = self.thread_mut(id)?;
        if t.suggest.is_empty() {
            return Err(refuse(format!("{id} suggests no edit"), ""));
        }
        if t.file.is_empty() || t.line < 1 {
            return Err(refuse("a suggestion needs a file and a line", ""));
        }
        let (before, after) = (t.suggest_from.clone(), t.suggest.trim_end_matches('\n').to_string());
        if before == after {
            return Err(refuse("the suggestion is what the file already says", ""));
        }
        let path = Path::new(&checkout).join(&t.file);
        let on_disk = std::fs::read_to_string(&path).map_err(|e| refuse(e.to_string(), ""))?;
        let body = lines(&on_disk);
        let last = t.end_line.max(t.line) as usize;
        if last > body.len() {
            return Err(refuse(format!("`{}` on disk has {} lines; the suggestion covers {}-{last}", t.file, body.len(), t.line), ""));
        }
        let at = t.line as usize - 1;
        if body[at..last].join("\n") != before {
            return Err(refuse(format!("`{}` has changed since this was suggested; read it again before applying", t.file), ""));
        }
        let mut out: Vec<String> = body[..at].to_vec();
        out.extend(after.split('\n').map(String::from));
        out.extend(body[last..].iter().cloned());
        let mut text = out.join("\n");
        if on_disk.ends_with('\n') {
            text.push('\n');
        }
        std::fs::write(&path, text).map_err(|e| refuse(e.to_string(), ""))?;
        t.applied_at = Some(now());
        self.touch();
        Ok(())
    }
}

/// `sh -c` the check (MALLEE_REVIEW_CHECK=1), its last 40 lines kept.
fn run(dir: &str, check: &str, by: &str) -> Check {
    let child = Command::new("sh").args(["-c", check]).current_dir(dir).env("MALLEE_REVIEW_CHECK", "1").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let Ok(mut child) = child else { return Check { at: now(), by: by.into(), passed: false, code: -1, output: "the check could not start".into() } };
    let deadline = Instant::now() + Duration::from_secs(300);
    // ponytail: output read after exit; a check printing more than a pipe holds would block until the deadline
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Check { at: now(), by: by.into(), passed: false, code: -1, output: "the check did not finish within 5m0s".into() };
            }
        }
    }
    let Ok(out) = child.wait_with_output() else { return Check { at: now(), by: by.into(), passed: false, code: -1, ..Check::default() } };
    let code = out.status.code().map(i64::from).unwrap_or(-1);
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text += &String::from_utf8_lossy(&out.stderr);
    let text = text.trim_end_matches('\n');
    let all: Vec<&str> = if text.is_empty() { vec![] } else { text.split('\n').collect() };
    let output = if all.len() <= 40 { text.to_string() } else { format!("…\n{}", all[all.len() - 40..].join("\n")) };
    Check { at: now(), by: by.into(), passed: code == 0, code, output }
}

impl Repo {
    /// `mallee review list`: the reviews of this worktree (all with `all`), not archived.
    pub fn list(&self, all: bool) -> Value {
        Value::Array(self.slugs().into_iter().filter_map(|slug| {
            let r = self.read(&slug).ok()?;
            let archived = r.extra.get("archived_at").is_some_and(|v| !v.is_null());
            if (archived || !r.here(&self.root)) && !all {
                return None;
            }
            let (read, files) = r.read_count();
            Some(json!({"slug": slug, "label": r.target.label(&self.root), "kind": r.target.kind, "target": r.target,
                "files": files, "read": read, "open": r.open(), "confirm": r.to_confirm(),
                "updated_at": r.extra.get("updated_at"), "archived_at": r.extra.get("archived_at")}))
        }).collect())
    }

    /// The open pull requests (`gh pr list`, kept two minutes in prs.json beside the reviews).
    pub fn prs(&self) -> Result<Value> {
        const FIELDS: &str = "number,title,body,url,author,isDraft,additions,deletions,headRefOid,baseRefName,baseRefOid,statusCheckRollup";
        let at = self.reviews().join("prs.json");
        let body = match cached(&at, Duration::from_secs(120)) {
            Some(b) => b,
            None => {
                let b = gh(&self.root, &["pr", "list", "--limit", "100", "--json", FIELDS])?;
                let _ = std::fs::create_dir_all(self.reviews()).and_then(|()| std::fs::write(&at, &b));
                b
            }
        };
        serde_json::from_slice(&body).map_err(|e| refuse(e.to_string(), ""))
    }

    /// A pull request's number, title, body and author (gh's answer kept ten minutes).
    pub fn description(&self, number: i64) -> Result<Value> {
        let fields = "number,title,body,author,comments";
        let at = self.reviews().join(format!("description-{number}-{fields}.json"));
        let body = match cached(&at, Duration::from_secs(600)) {
            Some(b) => b,
            None => {
                let b = gh(&self.root, &["pr", "view", &number.to_string(), "--json", fields])?;
                let _ = std::fs::create_dir_all(self.reviews()).and_then(|()| std::fs::write(&at, &b));
                b
            }
        };
        let v: Value = serde_json::from_slice(&body).map_err(|e| refuse(e.to_string(), ""))?;
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let login = |c: &Value| c["author"]["login"].as_str().unwrap_or_default().to_string();
        let mut md = format!("# #{} {}\n\n_{}_\n\n{}\n", v["number"], s("title"), login(&v), s("body"));
        for c in v["comments"].as_array().into_iter().flatten() {
            md += &format!("\n---\n\n**{}**\n\n{}\n", login(c), c["body"].as_str().unwrap_or_default());
        }
        Ok(json!({"number": v["number"], "title": s("title"), "body": s("body"), "author": login(&v), "markdown": md}))
    }

    /// `mallee review open --pr N`: the pull request read (listed recently, else asked of gh), its head and base fetched
    /// when they are not here, checked out in `<main checkout>.review` (unless this worktree is at its head),
    /// the review read or made, refreshed and re-anchored; its slug.
    pub fn open_pr(&self, number: i64, force: bool) -> Result<String> {
        let pr = self.listed_pr(number).map_or_else(|| {
            let b = gh(&self.root, &["pr", "view", &number.to_string(), "--json", "number,title,body,url,headRefName,headRefOid,baseRefName,baseRefOid,mergeCommit"])
                .map_err(|_| refuse(format!("gh could not read pull request {number}"), ""))?;
            serde_json::from_slice::<Value>(&b).map_err(|e| refuse(e.to_string(), ""))
        }, Ok)?;
        let s = |k: &str| pr[k].as_str().unwrap_or_default().to_string();
        let url = s("url");
        let (owner, name) = owner_of(&url).ok_or_else(|| refuse("could not tell which repository owns that pull request", ""))?;
        let target = Target { kind: "pr".into(), owner: owner.clone(), repo: name.clone(), number: pr["number"].as_i64().unwrap_or(number), title: s("title"), body: s("body"), ..Target::default() };
        let remote = self.remote_of(&owner, &name);
        let rev = |r: &str| git(&self.root, &["rev-parse", "--verify", "--quiet", &format!("{r}^{{commit}}")]).map(|o| o.trim().to_string());
        let fetch = |what: &str| git(&self.root, &["fetch", "--quiet", &remote, what]).and_then(|_| rev("FETCH_HEAD"));
        let head = rev(&s("headRefOid")).or_else(|_| fetch(&format!("refs/pull/{number}/head")))
            .map_err(|_| refuse(format!("`{}` could not be reached here — fetch it: `git fetch {remote} refs/pull/{number}/head`", s("headRefName")), ""))?;
        let mut tip = s("baseRefOid");
        if tip.is_empty() || rev(&tip).is_err() {
            tip = fetch(&s("baseRefName")).unwrap_or_else(|_| format!("{remote}/{}", s("baseRefName")));
        }
        let mut base = git(&self.root, &["merge-base", &head, &tip]).map(|o| o.trim().to_string()).or_else(|_| rev(&tip))
            .map_err(|_| refuse(format!("`{}` could not be reached here — fetch it, so the merge base can be found", s("baseRefName")), ""))?;
        // merged already: the base is where it was merged from
        if base == head && let Some(m) = pr["mergeCommit"]["oid"].as_str().filter(|m| !m.is_empty()) && let Ok(before) = rev(&format!("{m}^1")) && let Ok(mb) = git(&self.root, &["merge-base", &head, &before]) {
            base = mb.trim().to_string();
        }
        let checks = self.checks_for(number);
        let slug = target.slug();
        let here_at_head = rev("HEAD").is_ok_and(|h| h == head);
        self.locked(|| {
            let checkout = if here_at_head { self.root.clone() } else { self.ensure_checkout(&head, force)? };
            let mut r = self.read(&slug).unwrap_or_else(|_| {
                let mut r = Review { version: super::store::VERSION, ..Review::default() };
                r.extra.insert("created_at".into(), now().into());
                r.extra.insert("next_thread".into(), 0.into());
                r.extra.insert("next_stop".into(), 0.into());
                r
            });
            r.extra.remove("archived_at");
            (r.target, r.base, r.head, r.checkout, r.slug) = (target, base, head, checkout.clone(), slug.clone());
            r.refresh(self)?;
            r.reanchor(self);
            if checks.is_some() {
                r.checks = checks;
            }
            r.touch();
            self.write(&slug, &r)?;
            for dir in [self.root.clone(), checkout] {
                if let Ok(g) = git(&dir, &["rev-parse", "--path-format=absolute", "--git-dir"]) {
                    let d = Path::new(g.trim()).join("mallee-review");
                    let _ = std::fs::create_dir_all(&d).and_then(|()| std::fs::write(d.join("current"), format!("{slug}\n")));
                }
            }
            Ok(slug.clone())
        })
    }

    fn listed_pr(&self, number: i64) -> Option<Value> {
        let rows: Vec<Value> = serde_json::from_slice(&cached(&self.reviews().join("prs.json"), Duration::from_secs(120))?).ok()?;
        rows.into_iter().find(|p| p["number"].as_i64() == Some(number) && ["headRefOid", "url", "baseRefName"].iter().all(|k| p[*k].as_str().is_some_and(|v| !v.is_empty())))
    }

    /// The remote whose fetch URL is this owner's repository, else origin.
    fn remote_of(&self, owner: &str, name: &str) -> String {
        let want = format!("{owner}/{name}").to_lowercase();
        git(&self.root, &["remote", "-v"]).unwrap_or_default().lines().find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let at = f.get(1)?.trim_end_matches('/').trim_end_matches(".git").to_lowercase();
            (f.get(2) == Some(&"(fetch)") && (at.ends_with(&format!("/{want}")) || at.ends_with(&format!(":{want}")))).then(|| f[0].to_string())
        }).unwrap_or_else(|| "origin".into())
    }

    /// CI as counted from the list's rollup, else `gh pr checks`.
    fn checks_for(&self, number: i64) -> Option<super::model::PrChecks> {
        let mut c = super::model::PrChecks::default();
        if let Some(pr) = self.listed_pr(number) && let Some(rows) = pr["statusCheckRollup"].as_array().filter(|r| !r.is_empty()) {
            for row in rows {
                let st = |k: &str| row[k].as_str().unwrap_or_default();
                let verdict = if st("state").is_empty() { st("conclusion") } else { st("state") };
                match verdict {
                    _ if !st("status").is_empty() && st("status") != "COMPLETED" => c.pending += 1,
                    "PENDING" | "EXPECTED" | "" => c.pending += 1,
                    "SUCCESS" => c.passing += 1,
                    "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE" => c.failing += 1,
                    _ => c.skipped += 1,
                }
            }
            return Some(c);
        }
        let rows: Vec<Value> = serde_json::from_slice(&gh(&self.root, &["pr", "checks", &number.to_string(), "--json", "bucket"]).unwrap_or_default()).unwrap_or_default();
        if rows.is_empty() {
            return None;
        }
        for row in rows {
            match row["bucket"].as_str().unwrap_or_default() {
                "pass" => c.passing += 1,
                "fail" | "cancel" => c.failing += 1,
                "pending" => c.pending += 1,
                _ => c.skipped += 1,
            }
        }
        Some(c)
    }

    /// `<main checkout>.review`, made (detached at `commit`) or moved there; refused when it holds work.
    fn ensure_checkout(&self, commit: &str, force: bool) -> Result<String> {
        let path = format!("{}.review", self.main_checkout());
        let _ = git(&self.root, &["worktree", "prune"]);
        if !Path::new(&path).join(".git").exists() {
            git(&self.root, &["worktree", "add", "--detach", "--quiet", &path, commit])?;
            return Ok(path);
        }
        if git(&path, &["rev-parse", "HEAD"]).is_ok_and(|h| h.trim() == commit) {
            return Ok(path);
        }
        // our own description file left there is not work
        if git(&path, &["status", "--porcelain", "--", "PULL_REQUEST.md"]).is_ok_and(|o| o.starts_with("?? ")) {
            let _ = std::fs::remove_file(Path::new(&path).join("PULL_REQUEST.md"));
        }
        let dirty = git(&path, &["status", "--porcelain"]).unwrap_or_default();
        if !dirty.trim().is_empty() && !force {
            let shown: Vec<&str> = dirty.trim().lines().take(10).collect();
            return Err(Error { code: "dirty".into(), message: format!("the review checkout has uncommitted work in it:\n  {path}\n    {}\ncommit or discard it, or pass --force to move it anyway", shown.join("\n    ")), fix: String::new() });
        }
        let mut args = vec!["checkout", "--detach", "--quiet"];
        if force {
            args.push("--force");
        }
        args.push(commit);
        git(&path, &args)?;
        Ok(path)
    }
}

/// `https://host/owner/repo/pull/N` → (owner, repo)
fn owner_of(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let mut parts = rest.split('/');
    let (_, owner, repo, pull, n) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (pull == "pull" && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| (owner.to_string(), repo.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_lines_as_go_reads_them() {
        assert_eq!(rule_line("- Tokens are never logged."), Some(("Tokens are never logged.".into(), vec![])));
        assert_eq!(rule_line("* Controllers stay thin [src/c/**, *.go]"), Some(("Controllers stay thin".into(), vec!["src/c/**".into(), "*.go".into()])));
        assert_eq!(rule_line("# Rules"), None);
        assert_eq!(rule_line("-no space"), None);
    }

    #[test]
    fn a_pull_requests_owner() {
        assert_eq!(owner_of("https://github.com/ada/notes/pull/14"), Some(("ada".into(), "notes".into())));
        assert_eq!(owner_of("https://github.com/ada/notes/issues/14"), None);
    }
}
