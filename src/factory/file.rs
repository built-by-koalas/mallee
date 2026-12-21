//! `.mallee/factory.toml` read and checked. Every fault is a `Problem` with its line, never a panic or a guess.
use super::{Check, Choice, FILE, Gate, Limits, MAX, Mode, Origin, Problem, REVIEW_ONLY, Role, STARTER, StartRule, Step, Workflow, title};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::Path;
use toml::Spanned;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    schema: Spanned<i64>,
    machine: Option<Spanned<String>>,
    active_minutes: Option<Spanned<i64>>,
    automatic_returns: Option<Spanned<i64>>,
    #[serde(default)]
    roles: BTreeMap<Spanned<String>, RawRole>,
    #[serde(default)]
    checks: BTreeMap<Spanned<String>, RawCheck>,
    #[serde(default)]
    workflows: BTreeMap<Spanned<String>, RawWorkflow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRole {
    mode: Spanned<String>,
    agent: Option<Spanned<String>>,
    model: Option<Spanned<String>>,
    effort: Option<Spanned<String>>,
    machine: Option<Spanned<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCheck {
    argv: Spanned<Vec<String>>,
    timeout_s: Spanned<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWorkflow {
    start: Option<Spanned<RawStart>>,
    steps: Vec<Spanned<RawStep>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStart {
    if_provided: Spanned<String>,
    then: Spanned<String>,
    otherwise: Spanned<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    id: Spanned<String>,
    owner: Spanned<String>,
    done: Spanned<String>,
    #[serde(default)]
    optional: bool,
    gate: Option<Spanned<RawGate>>,
    on_fail: Option<Spanned<String>>,
}

/// Flat, not an enum: serde loses the lines inside a tagged one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGate {
    kind: Spanned<String>,
    who: Option<Spanned<String>>,
    regression: Option<Spanned<String>>,
    checks: Option<Vec<Spanned<String>>>,
    question: Option<Spanned<String>>,
}

/// The faults found so far, each at its line.
struct Problems<'a> {
    text: &'a str,
    file: &'a str,
    /// the step being read
    step: Option<String>,
    found: Vec<Problem>,
}

impl Problems<'_> {
    fn add(&mut self, at: Range<usize>, what: impl Into<String>, fix: impl Into<String>) {
        let line = self.text.bytes().take(at.start).filter(|b| *b == b'\n').count() + 1;
        self.found.push(Problem { file: self.file.into(), line: Some(line), step: self.step.clone(), what: what.into(), fix: fix.into() });
    }

    fn name(&mut self, s: &Spanned<String>, what: &str) {
        let n = s.get_ref();
        let ok = n.len() <= 24 && n.starts_with(|c: char| c.is_ascii_lowercase()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b));
        if !ok { self.add(s.span(), format!("{n:?} cannot name a {what}"), "Use 1–24 lowercase letters, digits, - or _, starting with a letter"); }
    }

    fn words(&mut self, s: &Spanned<String>, what: &str) {
        if s.get_ref().trim().is_empty() { self.add(s.span(), format!("{what} is empty"), "Fill it in or remove it"); }
    }

    fn number(&mut self, n: &Spanned<i64>, what: &str, allowed: Range<u32>) -> u32 {
        match u32::try_from(*n.get_ref()).ok().filter(|v| allowed.contains(v)) {
            Some(v) => v,
            None => {
                self.add(n.span(), format!("{what} is {}", n.get_ref()), format!("Use {} to {}", allowed.start, allowed.end - 1));
                // the most, so one bad limit does not fault what is measured against it
                allowed.end - 1
            }
        }
    }
}

/// The workflows a project's factory file holds, or everything wrong with it. `file` is how to name it.
pub fn parse(text: &str, file: &str, origin: Origin) -> Result<Vec<Workflow>, Vec<Problem>> {
    let mut p = Problems { text, file, step: None, found: vec![] };
    let raw: RawFile = match toml::from_str(text) {
        Ok(raw) => raw,
        Err(e) => {
            let (what, fix) = match e.message().split_once(", expected ") {
                Some((what, expected)) => (what.to_owned(), format!("Use {expected}")),
                None if e.message().starts_with("missing field") => (e.message().to_owned(), "Add it here".into()),
                None => (e.message().to_owned(), "Correct the TOML at this line".into()),
            };
            p.add(e.span().unwrap_or(0..0), what, fix);
            return Err(p.found);
        }
    };
    if *raw.schema.get_ref() != 1 {
        p.add(raw.schema.span(), format!("schema {} is not one this Mallee reads", raw.schema.get_ref()), "Use schema = 1, or update Mallee");
    }
    let limits = Limits {
        active_minutes: raw.active_minutes.as_ref().map_or(MAX.active_minutes, |n| p.number(n, "active_minutes", 1..MAX.active_minutes + 1)),
        automatic_returns: raw.automatic_returns.as_ref().map_or(MAX.automatic_returns, |n| p.number(n, "automatic_returns", 0..MAX.automatic_returns + 1)),
    };
    if let Some(m) = &raw.machine { p.words(m, "machine"); }
    let roles: BTreeMap<String, Role> = raw.roles.iter().map(|(name, r)| (name.get_ref().clone(), role(&mut p, name, r))).collect();
    let checks: BTreeMap<String, Check> = raw.checks.iter().map(|(name, c)| {
        p.name(name, "check");
        // An empty argv is a choice still to make, which preview asks for in its place.
        if c.argv.get_ref().first().is_some_and(|a| a.trim().is_empty() || a.starts_with('-')) {
            p.add(c.argv.span(), format!("{} starts with no program", name.get_ref()), "Put the program first, e.g. [\"./check\", \"all\"]");
        }
        let timeout_s = p.number(&c.timeout_s, "timeout_s", 1..limits.active_minutes * 60 + 1);
        (name.get_ref().clone(), Check { argv: c.argv.get_ref().clone(), timeout_s })
    }).collect();
    if raw.workflows.is_empty() {
        p.add(0..0, "no workflow in this file", "Add one, e.g. [[workflows.bug_fix.steps]]");
    }
    let mut out = vec![];
    for (id, w) in &raw.workflows {
        p.name(id, "workflow");
        if id.get_ref() == REVIEW_ONLY && origin != Origin::BuiltIn {
            p.add(id.span(), "review_only is built in", "Give this workflow another name");
        }
        let steps = steps(&mut p, w, &roles, &checks);
        if steps.is_empty() { p.add(id.span(), format!("{} has no steps", id.get_ref()), "Add at least one step"); }
        let start = start(&mut p, w);
        let machine = machine(&mut p, w, &raw);
        out.push(Workflow { id: id.get_ref().clone(), title: title(id.get_ref()), origin, machine, limits, start, steps, roles: roles.clone(), checks: checks.clone() });
    }
    if p.found.is_empty() { Ok(out) } else {
        p.found.sort_by_key(|f| f.line);
        Err(p.found)
    }
}

/// The template and Review only ship with Mallee, checked as a project's file is (a test holds them to it).
pub(super) fn shipped(text: &str, origin: Origin) -> Vec<Workflow> {
    parse(text, FILE, origin).unwrap_or_default()
}

fn role(p: &mut Problems, name: &Spanned<String>, r: &RawRole) -> Role {
    p.name(name, "role");
    if name.get_ref() == STARTER {
        p.add(name.span(), "starter is the person who starts the run", "Give this role another name");
    }
    let mode = match r.mode.get_ref().as_str() {
        "ask" => Mode::Ask,
        "edits" => Mode::Edits,
        "plan" => Mode::Plan,
        "auto" => {
            p.add(r.mode.span(), "auto approves tools without you", "Use ask, edits or plan. Tool permissions always go to the person");
            Mode::Ask
        }
        other => {
            p.add(r.mode.span(), format!("no mode {other:?}"), "Use ask, edits or plan");
            Mode::Ask
        }
    };
    for (key, value) in [("model", &r.model), ("effort", &r.effort), ("machine", &r.machine)] {
        let Some(value) = value else { continue };
        p.words(value, key);
        if r.agent.is_none() && key != "machine" {
            p.add(value.span(), format!("{} has {} {key} but no agent", name.get_ref(), if key == "model" { "a" } else { "an" }), "Name its agent too, or remove this");
        }
    }
    let said = |s: &Option<Spanned<String>>| s.as_ref().map(|s| s.get_ref().clone());
    let choice = r.agent.as_ref().map(|a| {
        if !crate::mux::AGENTS.contains(&a.get_ref().as_str()) {
            p.add(a.span(), format!("no agent {}", a.get_ref()), format!("Use one of {}", crate::mux::AGENTS.join(", ")));
        }
        Choice { agent: a.get_ref().clone(), model: said(&r.model), effort: said(&r.effort) }
    });
    Role { mode, choice, machine: said(&r.machine) }
}

fn steps(p: &mut Problems, w: &RawWorkflow, roles: &BTreeMap<String, Role>, checks: &BTreeMap<String, Check>) -> Vec<Step> {
    let mut out: Vec<Step> = vec![];
    let mut editor: Option<&str> = None;
    let edits = |owner: &str| roles.get(owner).is_some_and(|r| r.mode == Mode::Edits);
    for s in &w.steps {
        let s = s.get_ref();
        let (id, owner) = (s.id.get_ref().as_str(), s.owner.get_ref().as_str());
        p.step = Some(id.into());
        p.name(&s.id, "step");
        p.words(&s.done, "done");
        if out.iter().any(|o| o.id == id) {
            p.add(s.id.span(), format!("two steps are called {id}"), "Rename one of them");
        }
        if owner != STARTER && !roles.contains_key(owner) {
            p.add(s.owner.span(), format!("no role {owner}"), format!("Add {owner} under [roles], or use starter for the person"));
        }
        if edits(owner) {
            if editor.is_some_and(|e| e != owner) {
                p.add(s.owner.span(), format!("{} and {owner} both edit", editor.unwrap_or_default()), "Let one role edit the source. Give the other mode = \"ask\"");
            }
            editor = Some(owner);
        }
        let gate = s.gate.as_ref().and_then(|g| gate(p, g, checks));
        if owner == STARTER && s.gate.as_ref().is_none_or(|g| g.get_ref().kind.get_ref() != "person") {
            p.add(s.owner.span(), format!("{id} is the person's, with nothing to decide"), "Give it gate = { kind = \"person\", who = \"starter\" }, or an agent's role");
        }
        if let (Some(g), Some(Gate::Review)) = (&s.gate, &gate) && edits(owner) {
            p.add(g.span(), format!("{owner} would review its own edits"), "Give the review to a role with mode = \"ask\"");
        }
        if let (Some(g), Some(Gate::Tests { regression: Some(_), .. })) = (&s.gate, &gate) && editor.is_none() {
            p.add(g.span(), "a regression compares a fix with its base, and nothing has edited yet", "Move this after the step that edits, or list the check under checks");
        }
        if let (Some(g), true) = (&s.gate, s.optional) {
            p.add(g.span(), format!("{id} is optional, so its gate could be skipped"), "Remove optional, or move the gate to a step that always runs");
        }
        if let Some(to) = &s.on_fail {
            if s.gate.is_none() {
                p.add(to.span(), format!("{id} has no gate to fail"), "Add a gate, or remove on_fail");
            }
            if !out.iter().any(|o| o.id == *to.get_ref()) {
                p.add(to.span(), format!("{id} cannot return to {}", to.get_ref()), "Name an earlier step of this workflow");
            }
        }
        out.push(Step { id: id.into(), title: title(id), owner: owner.into(), done: s.done.get_ref().clone(), optional: s.optional, gate, on_fail: s.on_fail.as_ref().map(|t| t.get_ref().clone()) });
    }
    // Nothing edited may leave by a way that skips the fresh review and the person.
    if let Some(last) = out.iter().rposition(|s| edits(&s.owner)) {
        let at = w.steps[last].get_ref().id.span();
        p.step = Some(out[last].id.clone());
        if !out[last + 1..].iter().any(|s| s.gate == Some(Gate::Review)) {
            p.add(at.clone(), format!("nothing reviews what {} edits", out[last].id), "Add a later step with gate = { kind = \"review\" }");
        }
        if last + 1 == out.len() || out.last().is_none_or(|s| s.gate != Some(Gate::Person)) {
            p.add(at, format!("no one accepts what {} edits", out[last].id), "End with a step with gate = { kind = \"person\", who = \"starter\" }");
        }
    }
    p.step = None;
    out
}

fn gate(p: &mut Problems, g: &Spanned<RawGate>, checks: &BTreeMap<String, Check>) -> Option<Gate> {
    let at = g.span();
    let g = g.get_ref();
    let kind = g.kind.get_ref().as_str();
    let allowed: &[&str] = match kind {
        "person" => &["who"],
        "tests" => &["regression", "checks"],
        "review" => &[],
        "judgment" => &["question"],
        other => {
            p.add(g.kind.span(), format!("no gate {other:?}"), "Use person, tests, review or judgment");
            return None;
        }
    };
    let given = [
        ("who", g.who.as_ref().map(Spanned::span)),
        ("regression", g.regression.as_ref().map(Spanned::span)),
        ("checks", g.checks.as_ref().map(|c| c.first().map_or(at.clone(), Spanned::span))),
        ("question", g.question.as_ref().map(Spanned::span)),
    ];
    for (key, span) in given {
        if let Some(span) = span && !allowed.contains(&key) {
            p.add(span, format!("a {kind} gate takes no {key}"), format!("Remove {key}"));
        }
    }
    match kind {
        "person" => {
            match &g.who {
                None => p.add(at, "this gate names no one", "Add who = \"starter\""),
                Some(who) if who.get_ref() != STARTER => p.add(who.span(), format!("{} cannot approve yet", who.get_ref()), "Use who = \"starter\", the person who starts the run"),
                Some(_) => {}
            }
            Some(Gate::Person)
        }
        "tests" => {
            let named: Vec<&Spanned<String>> = g.regression.iter().chain(g.checks.iter().flatten()).collect();
            if named.is_empty() { p.add(at, "this gate runs no checks", "Add checks = [\"suite\"], naming one under [checks]"); }
            for c in named {
                if !checks.contains_key(c.get_ref()) {
                    p.add(c.span(), format!("no check {}", c.get_ref()), format!("Add {} under [checks]", c.get_ref()));
                }
            }
            Some(Gate::Tests { regression: g.regression.as_ref().map(|r| r.get_ref().clone()), checks: g.checks.iter().flatten().map(|c| c.get_ref().clone()).collect() })
        }
        "review" => Some(Gate::Review),
        _ => {
            match &g.question {
                None => p.add(at, "this gate asks nothing", "Add question = \"…\""),
                Some(q) => p.words(q, "question"),
            }
            Some(Gate::Judgment { question: g.question.as_ref().map(|q| q.get_ref().clone()).unwrap_or_default() })
        }
    }
}

/// Where a run begins. Only steps marked optional may be passed over.
fn start(p: &mut Problems, w: &RawWorkflow) -> Option<StartRule> {
    let s = w.start.as_ref()?.get_ref();
    p.name(&s.if_provided, "start input");
    for to in [&s.then, &s.otherwise] {
        let Some(at) = w.steps.iter().position(|x| x.get_ref().id.get_ref() == to.get_ref()) else {
            p.add(to.span(), format!("cannot start at {}", to.get_ref()), "Name a step of this workflow");
            continue;
        };
        let missed: Vec<&str> = w.steps[..at].iter().map(Spanned::get_ref).filter(|x| !x.optional).map(|x| x.id.get_ref().as_str()).collect();
        if !missed.is_empty() {
            p.add(to.span(), format!("starting at {} skips {}", to.get_ref(), missed.join(", ")), "Start earlier, or mark a step without a gate optional = true");
        }
    }
    Some(StartRule { if_provided: s.if_provided.get_ref().clone(), then: s.then.get_ref().clone(), otherwise: s.otherwise.get_ref().clone() })
}

/// One machine for the whole run: the file's, or the one its roles agree on.
fn machine(p: &mut Problems, w: &RawWorkflow, raw: &RawFile) -> String {
    let owners: BTreeSet<&str> = w.steps.iter().map(|s| s.get_ref().owner.get_ref().as_str()).collect();
    let pins = raw.roles.iter().filter(|(name, _)| owners.contains(name.get_ref().as_str())).filter_map(|(_, r)| r.machine.as_ref());
    let mut named = raw.machine.iter().chain(pins);
    let Some(first) = named.next() else { return mallee_machines::machines::LOCAL.into() };
    for other in named.filter(|m| m.get_ref() != first.get_ref()) {
        p.add(other.span(), format!("one run cannot use both {} and {}", first.get_ref(), other.get_ref()), "Choose one machine for every step");
    }
    first.get_ref().clone()
}

/// The project's file for these workflows. What ships with Mallee as built in is left out.
pub fn to_text(workflows: &[Workflow]) -> String {
    use std::fmt::Write;
    let q = |s: &str| toml::Value::String(s.into()).to_string();
    let list = |all: &[String]| all.iter().map(|s| q(s)).collect::<Vec<_>>().join(", ");
    let all: Vec<&Workflow> = workflows.iter().filter(|w| w.origin != Origin::BuiltIn).collect();
    let Some(first) = all.first() else { return "schema = 1\n".into() };
    let mut out = String::from("schema = 1\n");
    // Workflows on different machines are told apart by their roles' pins alone.
    if all.iter().all(|w| w.machine == first.machine) { let _ = writeln!(out, "machine = {}", q(&first.machine)); }
    let _ = writeln!(out, "active_minutes = {}\nautomatic_returns = {}", first.limits.active_minutes, first.limits.automatic_returns);
    let roles: BTreeMap<&String, &Role> = all.iter().flat_map(|w| &w.roles).collect();
    if !roles.is_empty() { out += "\n[roles]\n"; }
    for (name, r) in roles {
        let mode = match r.mode { Mode::Ask => "ask", Mode::Edits => "edits", Mode::Plan => "plan" };
        let c = r.choice.as_ref();
        let keys = [("agent", c.map(|c| c.agent.as_str())), ("model", c.and_then(|c| c.model.as_deref())), ("effort", c.and_then(|c| c.effort.as_deref())), ("mode", Some(mode)), ("machine", r.machine.as_deref())];
        let keys: Vec<String> = keys.into_iter().filter_map(|(k, v)| Some(format!("{k} = {}", q(v?)))).collect();
        let _ = writeln!(out, "{name} = {{ {} }}", keys.join(", "));
    }
    let checks: BTreeMap<&String, &Check> = all.iter().flat_map(|w| &w.checks).collect();
    if !checks.is_empty() { out += "\n[checks]\n"; }
    for (name, c) in checks { let _ = writeln!(out, "{name} = {{ argv = [{}], timeout_s = {} }}", list(&c.argv), c.timeout_s); }
    for w in all {
        if let Some(s) = &w.start {
            let _ = writeln!(out, "\n[workflows.{}]\nstart = {{ if_provided = {}, then = {}, otherwise = {} }}", w.id, q(&s.if_provided), q(&s.then), q(&s.otherwise));
        }
        for s in &w.steps {
            let _ = writeln!(out, "\n[[workflows.{}.steps]]\nid = {}\nowner = {}\ndone = {}", w.id, q(&s.id), q(&s.owner), q(&s.done));
            if s.optional { out += "optional = true\n"; }
            let gate = s.gate.as_ref().map(|g| match g {
                Gate::Person => format!("kind = \"person\", who = {}", q(STARTER)),
                Gate::Review => "kind = \"review\"".into(),
                Gate::Judgment { question } => format!("kind = \"judgment\", question = {}", q(question)),
                Gate::Tests { regression, checks } => {
                    let regression = regression.as_ref().map_or(String::new(), |r| format!(", regression = {}", q(r)));
                    let checks = if checks.is_empty() { String::new() } else { format!(", checks = [{}]", list(checks)) };
                    format!("kind = \"tests\"{regression}{checks}")
                }
            });
            if let Some(g) = gate { let _ = writeln!(out, "gate = {{ {g} }}"); }
            if let Some(to) = &s.on_fail { let _ = writeln!(out, "on_fail = {}", q(to)); }
        }
    }
    out
}

/// A file's text with an edit made to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    pub text: String,
    /// some of the person's comments are not in `text`: say so before saving it
    pub comments_lost: bool,
}

/// `was`, changed to hold `workflows`. A changed value keeps every comment. Steps added, removed or moved
/// write the file afresh.
pub fn edit(was: &str, workflows: &[Workflow]) -> Edited {
    let fresh = to_text(workflows);
    let text = patched(was, &fresh).unwrap_or(fresh);
    let comments_lost = comments(was).iter().any(|c| !text.contains(c));
    Edited { text, comments_lost }
}

fn patched(was: &str, fresh: &str) -> Option<String> {
    let read = |text: &str| parse(text, FILE, Origin::Draft).ok();
    let (before, after) = (read(was)?, read(fresh)?);
    // The same steps in another order would leave each comment on the wrong one.
    let moved = after.iter().any(|w| before.iter().find(|b| b.id == w.id).is_some_and(|b| {
        let ids = |w: &Workflow| w.steps.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        let (one, two) = (ids(b), ids(w));
        one != two && (one.len() != two.len() || one.iter().collect::<BTreeSet<_>>() == two.iter().collect())
    }));
    if moved { return None; }
    let mut doc = was.parse::<toml_edit::DocumentMut>().ok()?;
    crate::patch::patch(doc.as_table_mut(), &to_text(&before).parse().ok()?, &fresh.parse().ok()?).ok()?;
    let text = doc.to_string();
    (read(&text)? == after).then_some(text)
}

/// The words after each `#` outside a string.
fn comments(text: &str) -> Vec<&str> {
    text.lines().filter_map(|line| {
        let (mut quote, mut escaped) = (None, false);
        for (i, c) in line.char_indices() {
            match quote {
                None if c == '#' => return Some(line[i..].trim_end()),
                None if c == '"' || c == '\'' => quote = Some(c),
                Some('"') if c == '\\' && !escaped => { escaped = true; continue; }
                Some(q) if c == q && !escaped => quote = None,
                _ => {}
            }
            escaped = false;
        }
        None
    }).collect()
}

/// The checkout's file written. `was` is its text as the app read it, None when there was none:
/// a file changed since is left alone.
pub fn save(dir: &Path, text: &str, was: Option<&str>) -> Result<(), String> {
    let repo = mallee_branches::Repo::open(dir)?;
    let file = repo.here(dir)?.path.join(FILE);
    let fail = |e: std::io::Error| format!("{FILE}: {e}");
    if file.is_symlink() { return Err(format!("{FILE} is a link. Edit the file it names")); }
    let now = match std::fs::read_to_string(&file) {
        Ok(now) => Some(now),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(fail(e)),
    };
    if now.as_deref() != was { return Err(format!("{FILE} changed since you opened it. Open it again. Nothing was saved")); }
    let folder = file.parent().ok_or("No folder to save in")?;
    std::fs::create_dir_all(folder).map_err(fail)?;
    let mut next = tempfile::NamedTempFile::new_in(folder).map_err(fail)?;
    std::io::Write::write_all(&mut next, text.as_bytes()).map_err(fail)?;
    // a file git shares: readable as any other, not a temp file's private mode
    std::fs::set_permissions(next.path(), std::os::unix::fs::PermissionsExt::from_mode(0o644)).map_err(fail)?;
    if now.is_none() { next.persist_noclobber(&file).map_err(|e| fail(e.error))?; } else { next.persist(&file).map_err(|e| fail(e.error))?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factory::{BUG_FIX, REVIEW_TOML};

    fn problems(text: &str) -> Vec<(usize, String)> {
        parse(text, FILE, Origin::Draft).err().unwrap_or_default().into_iter().map(|p| {
            assert!(p.file == FILE && !p.fix.is_empty(), "{p:?}");
            (p.line.unwrap(), p.what)
        }).collect()
    }

    /// The template with one passage changed: its one problem, and that its line is the changed one.
    fn broken(from: &str, to: &str, what: &str) {
        assert_eq!(BUG_FIX.matches(from).count(), 1, "{from}");
        let text = BUG_FIX.replacen(from, to, 1);
        let line = BUG_FIX[..BUG_FIX.find(from).unwrap()].matches('\n').count() + 1;
        let found = problems(&text);
        let last = line + to.matches('\n').count();
        assert!(found.len() == 1 && found[0].1.contains(what) && (line..=last).contains(&found[0].0), "{what:?} near {line}: {found:?}");
    }

    #[test]
    fn what_ships_is_valid() {
        let review = parse(REVIEW_TOML, FILE, Origin::BuiltIn).unwrap();
        assert!(review.len() == 1 && review[0].id == REVIEW_ONLY && !review[0].edits());
        let [bug] = &parse(BUG_FIX, FILE, Origin::Template).unwrap()[..] else { panic!() };
        assert_eq!((bug.title.as_str(), bug.steps.len(), bug.limits, bug.edits()), ("Bug fix", 8, MAX, true));
        assert_eq!(bug.steps[4].gate, Some(Gate::Tests { regression: Some("regression".into()), checks: vec!["suite".into()] }));
    }

    #[test]
    fn each_fault_is_said_at_its_line() {
        broken("active_minutes = 30", "active_minuts = 30", "unknown field `active_minuts`");
        broken("schema = 1", "schema = 2", "schema 2");
        broken("active_minutes = 30", "active_minutes = 31", "active_minutes is 31");
        broken("automatic_returns = 2", "automatic_returns = -1", "automatic_returns is -1");
        broken("planner = { mode = \"ask\" }", "planner = { mode = \"auto\" }", "without you");
        broken("planner = { mode = \"ask\" }", "planner = { mode = \"ask\", model = \"opus\" }", "no agent");
        broken("planner = { mode = \"ask\" }", "planner = { mode = \"ask\", agent = \"clod\" }", "no agent clod");
        broken("planner = { mode = \"ask\" }", "planner = { mode = \"ask\", machine = \"box\" }", "both local and box");
        broken("id = \"plan\"", "id = \"gather\"", "two steps are called gather");
        broken("owner = \"planner\"", "owner = \"architect\"", "no role architect");
        broken("checks = [\"suite\"]", "checks = [\"all\"]", "no check all");
        broken("timeout_s = 600", "timeout_s = 1801", "timeout_s is 1801");
        broken("on_fail = \"reproduce\"", "on_fail = \"accept\"", "cannot return to accept");
        broken("on_fail = \"reproduce\"", "on_fail = \"plan\"", "cannot return to plan");
        broken("then = \"reproduce\"", "then = \"fix\"", "skips reproduce, plan");
        broken("otherwise = \"gather\"", "otherwise = \"nowhere\"", "cannot start at nowhere");
        broken(", otherwise = \"gather\"", "", "missing field `otherwise`");
        broken("id = \"review\"\nowner = \"reviewer\"\ndone = \"Compare the diff to the plan and record findings.\"\ngate = { kind = \"review\" }", "id = \"review\"\nowner = \"builder\"\ndone = \"Compare\"\ngate = { kind = \"tests\", checks = [\"suite\"] }", "nothing reviews what");
        broken("gate = { kind = \"review\" }", "gate = { kind = \"review\", who = \"starter\" }", "takes no who");
        broken("[workflows.bug_fix]", "[workflows.bug_fix]\nautomatic = true", "unknown field `automatic`");
    }

    #[test]
    fn a_gate_cannot_be_optional_or_left_out() {
        let accept = BUG_FIX.rfind("[[workflows").unwrap();
        assert_eq!(problems(&BUG_FIX[..accept]).iter().map(|p| p.1.as_str()).collect::<Vec<_>>(), ["no one accepts what fix edits"]);
        let optional = problems(&BUG_FIX.replace("on_fail = \"reproduce\"", "on_fail = \"reproduce\"\noptional = true"));
        assert_eq!(optional.iter().map(|p| p.1.as_str()).collect::<Vec<_>>(), ["plan is optional, so its gate could be skipped"]);
        // said where the second editor comes in, not at its role
        let both = problems(&BUG_FIX.replace("planner = { mode = \"ask\" }", "planner = { mode = \"edits\" }"));
        assert_eq!(both, [(BUG_FIX[..BUG_FIX.find("owner = \"builder\"").unwrap()].matches('\n').count() + 1, "planner and builder both edit".into())]);
        let two = problems("schema = 1\n[roles]\nr = { mode = \"nope\" }\n[[workflows.x.steps]]\nid = \"a\"\nowner = \"starter\"\ndone = \"\"\n");
        assert_eq!(two.iter().map(|p| p.0).collect::<Vec<_>>(), [3, 6, 7], "every problem at once: {two:?}");
        assert_eq!(problems("schema = 1\n[[workflows.review_only.steps]]\nid = \"a\"\nowner = \"starter\"\ndone = \"d\"\ngate = { kind = \"person\", who = \"starter\" }\n"), [(2, "review_only is built in".into())]);
        assert_eq!(problems("schema = 1\n"), [(1, "no workflow in this file".into())]);
    }

    #[test]
    fn a_row_says_its_own_problems() {
        let bad = BUG_FIX.replace("checks = [\"suite\"]", "checks = [\"all\"]").replace("then = \"reproduce\"", "then = \"fix\"");
        let found = parse(&bad, FILE, Origin::Draft).unwrap_err();
        assert_eq!(found.iter().map(|p| p.step.as_deref()).collect::<Vec<_>>(), [None, Some("test")]);
    }

    #[test]
    fn an_edited_row_keeps_the_files_comments() {
        let mut all = parse(BUG_FIX, FILE, Origin::Draft).unwrap();
        assert_eq!(parse(&to_text(&all), FILE, Origin::Draft).unwrap(), all, "written and read back");
        assert_eq!(edit(BUG_FIX, &all), Edited { text: BUG_FIX.into(), comments_lost: false });

        let was = BUG_FIX.replace("id = \"plan\"", "id = \"plan\" # ours # \"quoted\"");
        all[0].steps[2].done = "Write it # down.".into();
        all[0].checks.get_mut("suite").unwrap().argv = vec!["./check".into(), "all".into()];
        all[0].roles.get_mut("builder").unwrap().choice = Some(Choice { agent: "claude".into(), model: None, effort: None });
        all[0].roles.insert("writer".into(), Role { mode: Mode::Ask, choice: None, machine: None });
        let now = edit(&was, &all);
        assert!(!now.comments_lost && now.text.contains("# ours # \"quoted\"") && now.text.contains("# A role with no agent"));
        assert_eq!(parse(&now.text, FILE, Origin::Draft).unwrap(), all);

        let gone = all[0].steps.remove(0);
        all[0].start = None;
        assert!(edit(&was, &all).comments_lost, "a removed step writes the file afresh");
        assert!(!edit(&to_text(&all), &all).comments_lost);
        all[0].steps.insert(1, gone);
        assert_eq!(parse(&edit(&was, &all).text, FILE, Origin::Draft).unwrap(), all);
    }
}
