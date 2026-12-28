//! A live name is an exact alias for one pane, wherever the caller is.
use crate::mux::{self, Pane};
use std::fs::File;
use std::sync::{Arc, Barrier, Mutex, OnceLock};

const LIMIT: usize = 16;

fn valid(name: &str, hc: bool) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    name.len() <= LIMIT && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.ends_with('-') && !name.contains("--") && name != "koala"
        && !name.strip_prefix('s').is_some_and(digits)
        && !(hc && name.strip_prefix('s').unwrap_or(name).strip_prefix('t').is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())))
}

pub(crate) fn check(name: &str) -> Result<(), String> {
    let hc = mux::through_hc();
    if valid(name, hc) { return Ok(()); }
    let ids = if hc { "s123, t<hex> and st<hex>" } else { "s123" };
    Err(format!("invalid sub name {name:?}: use 1–{LIMIT} lowercase letters, digits and single hyphens, starting with a letter (koala and IDs like {ids} are reserved)"))
}

fn stem(task: &str, branch: &str, agent: &str) -> String {
    let branch = branch.rsplit('/').next().unwrap_or_default();
    let hc = mux::through_hc();
    if valid(branch, hc) { return branch.into(); }
    for source in [branch, task.trim().trim_start_matches("/goal ")] {
        let base = slug(source);
        if valid(&base, hc) { return base; }
    }
    if valid(agent, hc) { agent.into() } else { "task".into() }
}

pub(crate) fn slug(source: &str) -> String {
    slug_words(source, LIMIT, &[])
}

pub(crate) fn slug_words(source: &str, limit: usize, skip: &[&str]) -> String {
    // A common assignment starts "You are the lead on GitHub issue #41 …".
    if let Some((_, issue)) = source.split_once("issue #") {
        let number: String = issue.chars().take_while(char::is_ascii_digit).take(10).collect();
        if !number.is_empty() { return format!("issue-{number}"); }
    }
    let mut base = String::new();
    let words = source.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty())
        .filter(|w| !skip.iter().any(|s| w.eq_ignore_ascii_case(s)));
    for word in words.take(3) {
        if base.is_empty() {
            if !word.as_bytes()[0].is_ascii_alphabetic() { continue; }
        } else {
            if base.len() + 1 + word.len() > limit { break; }
            base.push('-');
        }
        base.push_str(&word[..word.len().min(limit)].to_ascii_lowercase());
    }
    base
}

pub(crate) fn suffix(base: &str, tail: &str) -> String {
    let end = base.len().min(LIMIT - tail.len() - 1);
    format!("{}-{tail}", base[..end].trim_end_matches('-'))
}

// A pre-name pane has no saved claim. Its own number keeps the alias stable when siblings close.
pub(crate) fn legacy(p: &Pane) -> String {
    let id = p.id.strip_prefix("w-").unwrap_or_else(|| p.id.trim_start_matches('%'));
    let tail = if !id.is_empty() && id.len() <= 10 && id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        id.to_ascii_lowercase()
    } else {
        use sha2::{Digest, Sha256};
        crate::hex(&Sha256::digest(id)[..4])
    };
    suffix(&stem(&p.task, &p.branch, &p.agent), &tail)
}

pub(crate) fn lock() -> Result<File, String> {
    let file = lock_file()?;
    file.lock().map_err(|e| format!("cannot claim a sub name: {e}"))?;
    Ok(file)
}

/// `lock`, not waited for: None while anybody has it, this process too.
pub(crate) fn try_lock() -> Option<File> { lock_file().ok().filter(|f| f.try_lock().is_ok()) }

fn lock_file() -> Result<File, String> {
    // Clients of a named server can have different HOME and XDG settings.
    let socket = mux::under().socket().map(std::path::PathBuf::from);
    let dir = match socket.filter(|p| p.is_absolute()) {
        Some(socket) => {
            let name = socket.file_name().ok_or("no socket name")?.to_string_lossy();
            socket.with_file_name(format!(".{name}.mallee-names"))
        }
        None => crate::config_file("sub-names"),
    };
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    std::fs::DirBuilder::new().mode(0o700).recursive(true).create(&dir).map_err(|e| e.to_string())?;
    let meta = dir.symlink_metadata().map_err(|e| e.to_string())?;
    if !meta.is_dir() || meta.mode() & 0o077 != 0 { return Err(format!("expected a private directory at {}", dir.display())); }
    File::open(&dir).map_err(|e| e.to_string())
}

// Compare members prepare in parallel. Only the brief open-and-label step holds the
// server lock, shared across the set and released before any agent readiness wait.
pub(super) struct Compare {
    preparing: Barrier,
    required: Vec<String>,
    claim: OnceLock<Result<Mutex<File>, String>>,
}

impl Compare {
    pub fn new(count: usize, required: Vec<String>) -> Arc<Self> {
        Arc::new(Self { preparing: Barrier::new(count), required, claim: OnceLock::new() })
    }

    pub fn member(self: &Arc<Self>) -> Preparing {
        Preparing { group: self.clone(), ready: false }
    }

    fn claim(&self) -> Result<&Mutex<File>, String> {
        self.claim.get_or_init(|| {
            let file = lock()?;
            if !self.required.is_empty() {
                let panes = mux::try_all_panes()?;
                for name in &self.required { available(&panes, name)?; }
            }
            Ok(Mutex::new(file))
        }).as_ref().map_err(Clone::clone)
    }
}

pub(crate) struct Preparing {
    group: Arc<Compare>,
    ready: bool,
}

// Fail the whole set before releasing any peers to claim names and run the task.
impl Drop for Preparing {
    fn drop(&mut self) {
        if !self.ready { let _ = self.group.claim.set(Err("another sub failed to prepare".into())); }
        self.group.preparing.wait();
    }
}

pub(super) fn with_claim<T>(member: Option<Preparing>, open: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let Some(mut member) = member else {
        let _file = lock()?;
        return open();
    };
    member.ready = true;
    let compare = member.group.clone();
    drop(member); // all members have finished model lookup and reading their threads
    let _opening = compare.claim()?.lock().map_err(|_| "another sub failed to start")?;
    open()
}

fn by_id<'a>(panes: &'a [Pane], key: &str) -> Option<&'a Pane> {
    let raw = mux::pane_of(key);
    panes.iter().find(|p| !p.parent.is_empty() && (p.id == key || p.id == raw || super::id_of(&p.id) == key))
}

fn by_name<'a>(panes: &'a [Pane], key: &str) -> impl Iterator<Item = &'a Pane> {
    panes.iter().filter(move |p| !p.parent.is_empty() && !key.is_empty() && p.name == key)
}

fn taken(panes: &[Pane], name: &str) -> bool {
    by_id(panes, name).is_some() || by_name(panes, name).next().is_some()
}

pub(crate) fn available(panes: &[Pane], name: &str) -> Result<(), String> {
    if taken(panes, name) { return Err(format!("sub name {name} is taken: choose another name")); }
    Ok(())
}

pub(super) fn choose(panes: &[Pane], explicit: Option<&str>, task: &str, branch: &str, agent: &str, compare: bool) -> Result<String, String> {
    let base = explicit.map(str::to_owned).unwrap_or_else(|| stem(task, branch, agent));
    let base = if compare { suffix(&base, agent) } else { base };
    if explicit.is_some() { available(panes, &base)?; return Ok(base); }
    let mut name = base.clone();
    let mut n = 1;
    while taken(panes, &name) {
        n += 1;
        name = suffix(&base, &n.to_string());
    }
    Ok(name)
}

pub(super) fn set(pane: &str, name: &str) -> Result<(), String> {
    mux::tag(pane, "name", name);
    if mux::tagged(pane, "name") != name { return Err(format!("could not set sub name {name} on {pane}")); }
    Ok(())
}

pub(super) fn resolve<'a>(panes: &'a [Pane], key: &str) -> Result<&'a Pane, String> {
    if let Some(p) = by_id(panes, key) { return Ok(p); }
    let mut matches = by_name(panes, key);
    let p = matches.next().ok_or_else(|| format!("no sub {key}: mallee sub list --all says which there are"))?;
    if matches.next().is_some() { return Err(format!("ambiguous sub name {key}: use its id from mallee sub list --all --json")); }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(id: &str, name: &str) -> Pane {
        Pane { id: id.into(), parent: "%1".into(), name: name.into(), agent: "claude".into(), ..Default::default() }
    }

    #[test]
    fn a_name_never_shadows_an_id_or_targets_a_main_agent() {
        let panes = [sub("%124", "save"), sub("t5f", "tests"), sub("shop:claude-k1", "pass"), sub("13", "docs"), Pane { id: "%1".into(), ..Default::default() }];
        for key in ["s124", "%124", "124", "save"] { assert_eq!(resolve(&panes, key).unwrap().id, "%124"); }
        for key in ["st5f", "t5f", "tests"] { assert_eq!(resolve(&panes, key).unwrap().id, "t5f"); }
        assert_eq!(resolve(&panes, "sshop:claude-k1").unwrap().name, "pass");
        assert_eq!(resolve(&panes, "s13").unwrap().name, "docs");
        assert_eq!(resolve(&panes, "13").unwrap().name, "docs");
        for key in ["s1", "sav", "unknown", ""] { assert!(resolve(&panes, key).is_err()); }
        assert!(resolve(&[sub("%1", "same"), sub("%2", "same")], "same").unwrap_err().contains("ambiguous"));
    }

    #[test]
    fn names_fit_and_collisions_never_reassign_a_sibling() {
        for bad in ["", "s124", "%124", "124", "koala", "-x", "x-", "x--y", "A", "a/b", "x\ny", "12345678901234567", "abcdefghijklmnopq"] { assert!(!valid(bad, false), "{bad}"); }
        for word in ["tab", "tea", "tdd", "std", "t5f", "st5f"] {
            assert!(valid(word, false) && !valid(word, true), "{word} is an ID only on hc");
        }
        assert!(valid(&legacy(&sub("%", "")), false));
        assert_eq!(stem("/goal Fix flaky save test", "", "agy"), "fix-flaky-save");
        assert_eq!(stem("Task", "team/relay-tests", "agy"), "relay-tests");
        assert_eq!(stem("Task", "team/fix-a-b-c", "codex"), "fix-a-b-c");
        for branch in ["issues/123", "team/koala", "team/s124", "team/修正"] {
            assert_eq!(stem("Fix search", branch, "codex"), "fix-search");
        }
        assert_eq!(stem("You are the lead on GitHub issue #41.", "", "agy"), "issue-41");
        assert_eq!(stem("🦀 修正", "", "agy"), "agy");
        assert_eq!(choose(&[], Some("save"), "", "", "codex", true).unwrap(), "save-codex");
        let panes = [sub("%1", "abcdefghijklmnop"), sub("%2", "abcdefghijklmn-2")];
        assert_eq!(choose(&panes, None, "abcdefghijklmnopq", "", "codex", false).unwrap(), "abcdefghijklmn-3");
        assert!(choose(&panes, Some("abcdefghijklmnop"), "", "", "codex", false).is_err());
    }

    #[test]
    fn wired_panes_keep_readable_legacy_alias_and_resolve() {
        let p = sub("w-3fAc9x", "");
        let alias = legacy(&p);
        assert!(alias.ends_with("-3fac9x"), "expected -3fac9x suffix, got {alias}");
        assert!(valid(&alias, false), "expected valid alias, got {alias}");
        let panes = [sub("w-3fAc9x", "fix")];
        for key in ["w-3fAc9x", "sw-3fAc9x", "fix"] {
            assert_eq!(resolve(&panes, key).unwrap().id, "w-3fAc9x", "{key}");
        }
    }
}
