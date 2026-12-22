//! `mallee review …`: every verb of a review as words, for an agent's shell and for the terminal app's keys alike.
//! `run` answers with what to print; nothing here runs another program.

use std::path::Path;

use crate::{Add, Error, NewStop, Open, Result, Reviews, State, Thread};

pub const HELP: &str = "mallee review [-t REVIEW] <verb> …   code review, kept in the repository's git directory

  open [-r BASE..HEAD | --pr N]   open (or refresh) a review: the working tree, a range, a pull request
  brief                           what it is of, its rules and gates, the findings open, the path
  state [--json] · list · files · threads
  show ID                         a finding and what was said on it
  add -f FILE -l N [-e END] [--side old] [--type issue|suggestion|note|praise|question]
      [--severity blocker|major|minor|nit] [--for WHO] [--check CMD] [--suggest TEXT] WORDS
  reply ID -m WORDS · address ID -m WHAT CHANGED · wontfix ID -m WHY · retype ID TYPE
  resolve ID · reopen ID [-m WHY] · apply ID · check ID · evidence ID · fix [ID…]
  pass [AGENT [--model M …]]      an agent's first pass: it files findings before you look (started with mallee sub)
  read FILE · summary -m WORDS · gate NAME pass|warn|fail [-m WHY] · verdict approve|changes|comment
  rules · learn RULE [--path GLOB] · pull · submit
  path                            the reading path
  path propose [--json]           a path drafted from the change
  path set                        the path written from JSON on stdin: [{\"file\",\"line\",\"end_line\"?,\"why\",\"part\"?}]

Use -t SLUG@SNAPSHOT from fix or pass to stop if the reviewed commits change.
An agent (MALLEE_REVIEW_AGENT set) files and addresses findings; resolving, applying and the verdict are the person's.";

/// The words after `mallee review`, run on the repository at `root`; `input` is read only by `path set`.
pub fn run(root: &Path, args: &[String], agent: bool, input: impl FnOnce() -> String) -> Result<String> {
    let mut args: Vec<String> = args.to_vec();
    let mut on = Reviews::at(root).as_agent(agent);
    if let Some(i) = args.iter().position(|a| a == "-t") {
        let slug = args.get(i + 1).cloned().ok_or_else(|| usage("-t needs a review"))?;
        args.drain(i..=i + 1);
        on = on.on(&slug);
    }
    let json = take_flag(&mut args, "--json");
    let Some(verb) = args.first().cloned() else { return Ok(HELP.into()) };
    let mut a = Args(args[1..].to_vec());
    let out = match verb.as_str() {
        "help" | "-h" | "--help" => HELP.into(),
        "open" => {
            let what = if let Some(r) = a.opt("-r") { Open::Range(r) } else if let Some(n) = a.opt("--pr") { Open::Pr(n.parse().map_err(|_| usage("--pr takes a number"))?) } else { Open::Worktree };
            let s = on.open(&what)?;
            format!("{}  {} files · {} findings open", s.label, s.files.len(), s.verdict.open)
        }
        "state" if json => serde_json::to_string_pretty(&crate::engine::state(root, on.slug())?).unwrap_or_default(),
        "state" | "brief" => brief(&on.state()?, &on, verb == "brief"),
        "list" => on.list()?.iter().map(|l| format!("{}  {}  {} files · {} open · {} read", l.slug, l.label, l.files, l.open, l.read)).collect::<Vec<_>>().join("\n"),
        "files" => on.state()?.files.iter().map(|f| format!("{} {}  +{} -{}{}", f.status, f.path, f.added, f.removed, if f.read { "  read" } else { "" })).collect::<Vec<_>>().join("\n"),
        "threads" => on.state()?.threads.iter().map(line).collect::<Vec<_>>().join("\n"),
        "show" => {
            let id = a.first("show needs a finding: t1")?;
            let s = on.state()?;
            let t = s.threads.iter().find(|t| t.id == id).ok_or_else(|| usage(&format!("no finding called `{id}`")))?;
            show(t)
        }
        "add" => on.add(&Add {
            file: a.opt("-f").ok_or_else(|| usage("add needs -f FILE"))?,
            line: a.opt("-l").ok_or_else(|| usage("add needs -l LINE"))?.parse().map_err(|_| usage("-l takes a line number"))?,
            end: a.opt("-e").map(|e| e.parse().map_err(|_| usage("-e takes a line number"))).transpose()?,
            old: a.opt("--side").is_some_and(|s| s == "old"),
            kind: a.opt("--type"),
            severity: a.opt("--severity"),
            for_: a.opt("--for"),
            check: a.opt("--check"),
            suggest: a.opt("--suggest"),
            body: a.rest(),
        })?,
        "reply" => { let id = a.first("reply needs a finding")?; on.reply(&id, &a.words())? }
        "address" => { let id = a.first("address needs a finding")?; on.address(&id, &a.words())? }
        "wontfix" => { let id = a.first("wontfix needs a finding")?; on.wontfix(&id, &a.words())? }
        "reopen" => {
            let id = a.first("reopen needs a finding")?;
            match a.words() { why if why.is_empty() => on.reopen(&id)?, why => on.send_back(&id, &why)? }
        }
        "resolve" => on.resolve(&a.first("resolve needs a finding")?)?,
        "apply" => on.apply(&a.first("apply needs a finding")?)?,
        "check" => on.check(&a.first("check needs a finding")?)?,
        "evidence" => on.evidence(&a.first("evidence needs a finding")?)?,
        "retype" => { let id = a.first("retype needs a finding")?; on.retype(&id, &a.first("retype needs a type")?)? }
        "pass" => on.pass()?,
        "fix" => on.fix(&a.0.iter().map(String::as_str).collect::<Vec<_>>())?,
        "read" => on.read(&a.first("read needs a file")?)?,
        "summary" => on.set_summary(&a.words())?,
        "gate" => {
            let name = a.first("gate needs a name")?;
            let state = a.first("gate needs pass, warn or fail")?;
            on.gate(&name, &state, &a.words())?
        }
        "verdict" => on.verdict(&a.first("verdict needs approve, changes or comment")?)?,
        "rules" => on.rules()?.iter().map(|r| if r.scope.is_empty() { format!("- {}", r.text) } else { format!("- {} [{}]", r.text, r.scope.join(", ")) }).collect::<Vec<_>>().join("\n"),
        "learn" => { let path = a.opt("--path"); on.learn(&a.rest(), path.as_deref())? }
        "pull" => on.pull()?,
        "submit" => on.submit()?,
        "path" => match a.0.first().map(String::as_str) {
            None => path(&on.state()?),
            Some("propose") if json => {
                let (repo, slug) = (crate::engine::Repo::open(root)?, on.slug());
                let drafted = repo.read(&repo.slug_for(slug)?)?.propose(&repo)?;
                serde_json::to_string_pretty(&drafted).unwrap_or_default()
            }
            Some("propose") => on.propose_path()?.iter().enumerate().map(|(i, s)| format!("{}. {}:{}  {}", i + 1, s.file, s.line, s.why)).collect::<Vec<_>>().join("\n"),
            Some("set") => {
                let stops: Vec<NewStop> = serde_json::from_str(&input()).map_err(|e| usage(&format!("path set reads a JSON list of stops: {e}")))?;
                on.set_path(&stops)?
            }
            Some(other) => return Err(usage(&format!("no `path {other}`: path, path propose or path set"))),
        },
        other => return Err(usage(&format!("no verb `{other}` — `mallee review help` lists them"))),
    };
    Ok(out)
}

fn usage(message: &str) -> Error {
    Error { code: "usage".into(), message: message.into(), fix: String::new() }
}

fn take_flag(args: &mut Vec<String>, flag: &str) -> bool {
    let had = args.iter().any(|a| a == flag);
    args.retain(|a| a != flag);
    had
}

/// The words after the verb: options taken out by name, then what is left.
struct Args(Vec<String>);

impl Args {
    fn opt(&mut self, name: &str) -> Option<String> {
        let i = self.0.iter().position(|a| a == name)?;
        let v = self.0.get(i + 1).cloned();
        self.0.drain(i..(i + 2).min(self.0.len()));
        v
    }

    fn first(&mut self, missing: &str) -> Result<String> {
        if self.0.is_empty() { return Err(usage(missing)); }
        Ok(self.0.remove(0))
    }

    /// `-m WORDS`, else the words left.
    fn words(&mut self) -> String {
        self.opt("-m").unwrap_or_else(|| self.rest())
    }

    fn rest(&mut self) -> String {
        std::mem::take(&mut self.0).join(" ").trim().to_string()
    }
}

fn place(t: &Thread) -> String {
    match (t.file.as_str(), t.end_line) {
        ("", _) => "the change".into(),
        (f, Some(e)) if e > t.line => format!("{f}:{}-{e}", t.line),
        (f, _) => format!("{f}:{}", t.line),
    }
}

fn line(t: &Thread) -> String {
    let grade = [t.kind.as_str(), t.severity.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
    let first = t.first.lines().next().unwrap_or_default();
    format!("{}  {}  {grade}  {}  {first}", t.id, t.state, place(t))
}

fn show(t: &Thread) -> String {
    let mut out = format!("{}  {}  {} {}  {}  from {} to {}\n", t.id, t.state, t.kind, t.severity, place(t), t.sender, t.to);
    for p in &t.posts {
        out += &format!("\n{}{}:\n{}\n", p.author, if p.agent { " (agent)" } else { "" }, p.body.trim_end());
    }
    if !t.suggest.is_empty() { out += &format!("\nsuggests:\n{}\n", t.suggest.trim_end()); }
    if !t.check.is_empty() { out += &format!("\ncheck: {}{}\n", t.check, match t.check_passed { Some(true) => "  (passed)", Some(false) => "  (failed)", None => "" }); }
    out.trim_end().to_string()
}

fn path(s: &State) -> String {
    if s.path.is_empty() { return "no reading path yet: `mallee review path set` writes one".into(); }
    let mut out = Vec::new();
    for (i, p) in s.path.iter().enumerate() {
        if !p.part.is_empty() { out.push(format!("— {}", p.part)); }
        out.push(format!("{}. {}:{}  {}{}", i + 1, p.file, p.line, p.why, if p.read { "  ✓" } else { "" }));
    }
    out.join("\n")
}

/// The review in a few lines: what it is of, what the repository asks of it, what is open, how far it is read.
fn brief(s: &State, on: &Reviews, rules: bool) -> String {
    let read = s.files.iter().filter(|f| f.read).count();
    let mut out = vec![format!("{}  ({})  {} files, {read} read", s.label, s.slug, s.files.len())];
    if !s.summary.is_empty() { out.push(format!("summary: {}", s.summary)); }
    if s.verdict.verdict.is_empty() { out.push(format!("verdict: none · {} open, {} blocking, {} to confirm", s.verdict.open, s.verdict.blockers, s.verdict.confirm)); }
    else { out.push(format!("verdict: {} by {}", s.verdict.label, s.verdict.by)); }
    for g in &s.gates {
        out.push(format!("gate {}: {}{}", g.name, g.text, g.gate.as_ref().map(|j| format!("  [{}{}]", j.state, if j.note.is_empty() { String::new() } else { format!(": {}", j.note) })).unwrap_or_default()));
    }
    if rules && let Ok(rs) = on.rules() && !rs.is_empty() {
        out.push("rules:".into());
        out.extend(rs.iter().map(|r| format!("  - {}{}", r.text, if r.scope.is_empty() { String::new() } else { format!(" [{}]", r.scope.join(", ")) })));
    }
    let open: Vec<&Thread> = s.threads.iter().filter(|t| matches!(t.standing.as_str(), "open" | "addressed")).collect();
    if !open.is_empty() {
        out.push("findings:".into());
        out.extend(open.iter().map(|t| format!("  {}", line(t))));
    }
    if !s.path.is_empty() { out.push(format!("path: {} of {} stops read", s.path.iter().filter(|p| p.read).count(), s.path.len())); }
    out.join("\n")
}
