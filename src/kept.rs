//! Threads you set apart, kept as the terminal mallee's conversations read
//! them: pinned, archived (hidden for good), muted, deleted (taken back from,
//! never removed); one value a thread beside them: its section, when it was
//! hidden until it replies, its name; and how the sidebar lists them. All of
//! it is local to this machine.

use std::path::PathBuf;

use crate::files;
use mallee_threads::Conversation;

fn file(list: &str) -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    config.join("mallee").join(list)
}

/// Threads by id, one a line in ~/.config/mallee/<list>: "pinned", or "archived" (hidden from the sidebar, not deleted).
pub fn ids(list: &str) -> Vec<String> {
    read(list).unwrap_or_default()
}

fn read(list: &str) -> Result<Vec<String>, String> {
    Ok(files::read(&file(list))?.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
}

/// A list of threads, kept.
pub fn keep_ids(list: &str, ids: &[String]) -> Result<(), String> {
    change(list, |kept| *kept = ids.to_vec()).map(drop)
}

/// A list changed as it is on disk now, and what it became: another mallee may have changed it since it was read.
pub fn change(list: &str, change: impl FnOnce(&mut Vec<String>)) -> Result<Vec<String>, String> {
    let _turn = files::turn(&file(list))?;
    let mut ids = read(list)?;
    change(&mut ids);
    files::write(&file(list), &ids.iter().map(|i| format!("{i}\n")).collect::<String>()).map(|()| ids)
}

/// One thread put first on a list ("pinned", "archived", "muted"), or taken off it.
pub fn set(list: &str, id: &str, on: bool) -> Result<Vec<String>, String> {
    change(list, |ids| {
        ids.retain(|i| i != id);
        if on {
            ids.insert(0, id.to_owned());
        }
    })
}

/// A value a thread, one "id\tvalue" a line, in ~/.config/mallee/<list>: "sections" (its section's
/// name; a project's sections are ordered as they first appear), "hidden" (when it was last
/// active, hidden until it replies), "names" (what you renamed it to), "chosen" (the model and effort
/// you chose for it, see `switching`), "sidebar" (list options).
pub fn values(list: &str) -> Vec<(String, String)> {
    pairs(&ids(list))
}

fn pairs(lines: &[String]) -> Vec<(String, String)> {
    lines.iter().filter_map(|l| l.split_once('\t')).map(|(id, v)| (id.to_owned(), v.to_owned())).collect()
}

/// One thread's value set, last in the list, or taken off with None (or nothing but spaces).
fn put(all: &mut Vec<(String, String)>, id: &str, value: Option<&str>) {
    all.retain(|(i, _)| i != id);
    let value = value.map(|v| v.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|v| !v.is_empty());
    all.extend(value.map(|v| (id.to_owned(), v)));
}

fn change_values(list: &str, with: impl FnOnce(&mut Vec<(String, String)>)) -> Result<Vec<(String, String)>, String> {
    change(list, |lines| {
        let mut all = pairs(lines);
        with(&mut all);
        *lines = all.iter().map(|(i, v)| format!("{i}\t{v}")).collect();
    }).map(|lines| pairs(&lines))
}

/// One thread's value set or taken off.
pub fn set_value(list: &str, id: &str, value: Option<&str>) -> Result<Vec<(String, String)>, String> {
    change_values(list, |all| put(all, id, value))
}

/// One thread's value set, or left as it is: `value` is asked under the list's lock, with what stands there now.
pub(crate) fn settle_value(list: &str, id: &str, value: impl FnOnce(Option<&str>) -> Option<String>) -> Result<(), String> {
    change_values(list, |all| {
        let had = all.iter().find(|(i, _)| i == id).map(|(_, v)| v.as_str());
        if let Some(v) = value(had) { put(all, id, Some(&v)); }
    }).map(drop)
}

/// Every thread of one value (a section) moved to just before the first of another, as sections
/// are ordered by hand.
pub fn move_before(list: &str, value: &str, other: &str) -> Result<Vec<(String, String)>, String> {
    change_values(list, |all| before(all, value, other))
}

fn before(all: &mut Vec<(String, String)>, value: &str, other: &str) {
    let (moving, mut rest): (Vec<_>, Vec<_>) = all.drain(..).partition(|(_, v)| v == value);
    let at = rest.iter().position(|(_, v)| v == other).unwrap_or(rest.len());
    rest.splice(at..at, moving);
    *all = rest;
}

/// Why a thread that waits on you can't be hidden.
pub const WAITING_ON_YOU: &str = "It's waiting on you: answer or stop it first.";

/// A thread hidden until it replies, kept with when it was last active. Never one waiting on you.
pub fn hide(id: &str, active: i64, waiting: bool) -> Result<(), String> {
    if waiting {
        return Err(WAITING_ON_YOU.into());
    }
    set_value("hidden", id, Some(&active.to_string())).map(drop)
}

/// Whether a thread hidden until it replies still is: not once it asks, or was written to since and
/// is no longer `working` (what it writes on the way is not its reply yet).
pub fn still_hidden(hidden: &[(String, String)], id: &str, active: i64, working: bool, waiting: bool) -> bool {
    !waiting && hidden.iter().any(|(i, at)| i == id && (working || at.parse::<i64>().is_ok_and(|at| active <= at)))
}

/// How the sidebar orders its threads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Activity,
    Started,
    Manual,
}

/// Which rows show their worktree and machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Selected,
    Every,
    Never,
}

/// The sidebar's list options, kept in ~/.config/mallee/sidebar; what isn't there is the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListOptions {
    pub sort: Sort,
    /// Threads under their projects, else one list of every project's.
    pub by_project: bool,
    pub frame_state: bool,
    /// With `by_project`, threads under their worktrees (the default).
    pub by_worktree: bool,
    pub logo: bool,
    pub place: Place,
    pub time: bool,
    pub sub_count: bool,
}

impl Default for ListOptions {
    fn default() -> Self {
        Self { frame_state: false, sort: Sort::Activity, by_project: true, by_worktree: true, logo: true, place: Place::Selected, time: false, sub_count: true }
    }
}

impl ListOptions {
    /// Whether threads are grouped under their worktrees.
    pub fn grouped_by_worktree(&self) -> bool {
        self.by_project && self.by_worktree
    }

    pub fn read() -> Self {
        Self::from(&values("sidebar"))
    }

    fn from(lines: &[(String, String)]) -> Self {
        let mut o = Self::default();
        for (key, v) in lines {
            let on = v == "on";
            match (key.as_str(), v.as_str()) {
                ("sort", "started") => o.sort = Sort::Started,
                ("sort", "manual") => o.sort = Sort::Manual,
                ("frame-group", "state") => o.frame_state = true,
                ("group", "none") => o.by_project = false,
                ("by-worktree", _) => o.by_worktree = on,
                ("place", "every") => o.place = Place::Every,
                ("place", "never") => o.place = Place::Never,
                ("logo", _) => o.logo = on,
                ("time", _) => o.time = on,
                ("subs", _) => o.sub_count = on,
                _ => {}
            }
        }
        o
    }

    fn lines(&self) -> Vec<String> {
        let on = |b: bool| if b { "on" } else { "off" };
        let sort = match self.sort {
            Sort::Activity => "activity",
            Sort::Started => "started",
            Sort::Manual => "manual",
        };
        let place = match self.place {
            Place::Selected => "selected",
            Place::Every => "every",
            Place::Never => "never",
        };
        let group = if self.by_project { "project" } else { "none" };
        [("sort", sort), ("group", group), ("by-worktree", on(self.by_worktree)), ("logo", on(self.logo)), ("place", place), ("time", on(self.time)), ("subs", on(self.sub_count))]
            .into_iter().chain(self.frame_state.then_some(("frame-group", "state")))
            .map(|(k, v)| format!("{k}\t{v}"))
            .collect()
    }

    pub fn keep(&self) -> Result<(), String> {
        keep_ids("sidebar", &self.lines())
    }

    /// Some of them changed, the others left as they are kept now.
    pub fn change(with: impl FnOnce(&mut Self)) -> Result<(), String> {
        change("sidebar", |lines| {
            let mut options = Self::from(&pairs(lines));
            with(&mut options);
            *lines = options.lines();
        }).map(drop)
    }
}

fn deleted_dir(agent: &str) -> Result<PathBuf, String> {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share"));
    let all = data.join("mallee/deleted");
    let dir = all.join(agent);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // (whole conversations: for nobody else who uses this computer)
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&all, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("{}: {e}", all.display()))?;
    Ok(dir)
}

/// Something was written to a thread after the look at it.
pub const CHANGED: &str = "It was written to since you looked. Nothing was deleted.";

/// opencode didn't say in its time what it holds.
const SILENT: &str = "opencode did not answer. Nothing was deleted.";

/// How long opencode may take for one step.
const OPENCODE: std::time::Duration = std::time::Duration::from_secs(20);

fn marked(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The messages of an export, as a mark that is another once one is written. (What it says of the session beside them isn't
/// the conversation's.)
fn exported(file: &std::path::Path) -> Result<String, String> {
    let whole: serde_json::Value = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    whole["messages"].is_array().then(|| marked(whole["messages"].to_string().as_bytes())).ok_or_else(|| "opencode could not export it. Nothing was deleted.".into())
}

/// A thread as it was last written, for `delete` to see that nothing came since: its own file's size and time, not those of
/// a list, which is some seconds behind. opencode has no file for it, and is asked for what it holds, which takes a moment.
pub fn written(c: &Conversation) -> Result<String, String> {
    if c.agent == "opencode" {
        deletable(c)?;
        let out = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
        opencode(c, "export", out.reopen().map_err(|e| e.to_string())?.into(), OPENCODE)?.ok_or(SILENT)?;
        return exported(out.path());
    }
    let of = |e: std::io::Error| format!("{}: {e}", c.file.display());
    let file = std::fs::metadata(&c.file).map_err(of)?;
    Ok(marked(format!("{} {:?}", file.len(), file.modified().map_err(of)?).as_bytes()))
}

/// opencode was told to delete one, and nobody knows whether it did.
pub const UNSURE: &str = "opencode did not answer. It may be deleted: look before you try again.";

/// Whether opencode did this within its time, its output in `out`; None: it was ended, unfinished.
fn opencode(c: &Conversation, what: &str, out: std::process::Stdio, time: std::time::Duration) -> Result<Option<()>, String> {
    use std::process::{Command, Stdio};
    let failed = |e: std::io::Error| format!("opencode: {e}");
    let mut child = Command::new("opencode").args(["session", what, &c.id]).current_dir(if c.cwd.is_empty() { "/" } else { c.cwd.as_str() })
        .stdin(Stdio::null()).stdout(out).stderr(Stdio::null()).spawn().map_err(failed)?;
    let began = std::time::Instant::now();
    loop {
        match child.try_wait().map_err(failed)? {
            Some(how) if how.success() => return Ok(Some(())),
            Some(_) => return Err(format!("opencode could not {what} {}", c.id)),
            None if began.elapsed() > time => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(None);
            }
            None => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
}

/// opencode keeps its threads in a database: the session exported into the deleted folder first (`opencode
/// import` takes it back), then deleted by opencode itself; never deleted unless the export was kept, and is what was `seen`.
fn delete_opencode(c: &Conversation, seen: &str, dir: &std::path::Path, time: std::time::Duration) -> Result<PathBuf, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let (kept, file) = (1u32..).find_map(|n| {
        let path = dir.join(if n == 1 { format!("{}.json", c.id) } else { format!("{}-{n}.json", c.id) });
        match std::fs::File::options().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(file) => Some(Ok((path, file))),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
            Err(e) => Some(Err(format!("{}: {e}", path.display()))),
        }
    }).ok_or("too many deleted copies of this thread")??;
    let copied = opencode(c, "export", file.into(), time).and_then(|done| done.ok_or_else(|| SILENT.into()))
        .and_then(|()| exported(&kept)).and_then(|now| if seen == now { Ok(()) } else { Err(CHANGED.into()) });
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&kept);
        return Err(e);
    }
    // (does this fail the copy stays: a failure doesn't surely mean that it is still there)
    opencode(c, "delete", std::process::Stdio::null(), time)?.ok_or(UNSURE)?;
    Ok(kept)
}

/// Whether this one can be deleted, else why never. Only a file of its own (its name says its id); an agent that keeps every
/// thread in one file (a database) is refused, as moving that would take them all.
pub fn deletable(c: &Conversation) -> Result<(), String> {
    let name = c.file.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    // (opencode is told its id on a command line)
    let plain = !c.id.starts_with('-') && c.id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    let own = if c.agent == "opencode" { plain } else { name.contains(&c.id) };
    if own && !c.id.is_empty() { return Ok(()); }
    Err(format!("{} keeps its threads together: archive this one instead", c.agent))
}

/// Why one whose agent runs is not deleted.
pub const RUNS: &str = "its agent is running: stop it first";

/// Whether nobody has this conversation open, by the panes as they are now, else why it isn't deleted. One of the same kind in
/// its folder that doesn't say which it shows may have this one. One that mallee started ahead of any message, or that is on
/// its start page, shows none.
pub fn free(c: &Conversation, panes: &[crate::mux::Pane]) -> Result<(), String> {
    use crate::mux;
    for p in panes.iter().filter(|p| p.agent == c.agent && p.machine.is_empty() && p.alive.unwrap_or_else(|| mux::alive(&p.id))) {
        let has = crate::koala::Target::of(p).conv;
        if has == c.id { return Err(RUNS.into()); }
        if has.is_empty() && p.in_directory(&c.cwd) && mux::tagged(&p.id, "ahead").is_empty() && !mux::followed_elsewhere(&mux::tagged(&p.id, "start")) {
            let folder = std::path::Path::new(&c.cwd).file_name().map_or_else(|| c.cwd.clone(), |n| n.to_string_lossy().into_owned());
            let a = if c.agent.starts_with(['a', 'o']) { "An" } else { "A" };
            return Err(format!("{a} {} in {folder} doesn't say which thread it shows. Close it first, then delete.", c.agent));
        }
    }
    Ok(())
}

/// A thread deleted: its file moved into `$XDG_DATA_HOME/mallee/deleted/<agent>/`, where it can be taken back from, never
/// removed, and where it is now. `seen`: as `written` said when the person was asked; written to since, it stays. The search forgets it. Not while an agent has it, or may have; and none is started on it meanwhile.
pub fn delete(c: &Conversation, seen: &str) -> Result<PathBuf, String> {
    deletable(c)?;
    let _turn = crate::mux::start_turn()?;
    free(c, &crate::mux::try_all_panes()?)?;
    let dir = deleted_dir(c.agent)?;
    let kept = if c.agent == "opencode" { delete_opencode(c, seen, &dir, OPENCODE)? } else {
        if written(c)? != seen { return Err(CHANGED.into()); }
        delete_in(c, &c.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), &dir)?
    };
    mallee_threads::thread::forget(c);
    Ok(kept)
}

fn delete_in(c: &Conversation, name: &str, dir: &std::path::Path) -> Result<PathBuf, String> {
    use std::io::Write;
    let (stem, ext) = name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map(|(s, e)| (s, format!(".{e}"))).unwrap_or((name, String::new()));
    let (dest, mut mark, from) = (1u32..).find_map(|n| {
        let candidate = if n == 1 { name.to_owned() } else { format!("{stem}-{n}{ext}") };
        let dest = dir.join(&candidate);
        if dest.symlink_metadata().is_ok() { return None; }
        let from = dir.join(format!("{candidate}.from"));
        match std::fs::File::options().write(true).create_new(true).open(&from) {
            Ok(file) => Some(Ok((dest, file, from))),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
            Err(e) => Some(Err(e.to_string())),
        }
    }).ok_or("too many deleted copies of this thread")??;
    // where it was, to be put back: kept first, so a delete that fails leaves the file where it is
    let wrote = mark.write_all(c.file.to_string_lossy().as_bytes()).map_err(|e| e.to_string());
    drop(mark);
    let kept = wrote.and_then(|()| std::fs::rename(&c.file, &dest).map_err(|e| format!("{}: {e}", c.file.display())));
    if kept.is_err() {
        let _ = std::fs::remove_file(&from);
    }
    kept.map(|()| dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_two_copies_of_a_thread_keeps_both() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c, deleted) = (dir.path().join("a"), dir.path().join("b"), dir.path().join("c"), dir.path().join("deleted"));
        for d in [&a, &b, &c, &deleted] { std::fs::create_dir_all(d).unwrap(); }
        let make = |folder: &std::path::Path, text: &str| {
            let file = folder.join("sess-1.jsonl");
            std::fs::write(&file, text).unwrap();
            Conversation { agent: "claude", id: "sess-1".into(), file, ..Default::default() }
        };
        let (first, second, third) = (make(&a, "from a"), make(&b, "from b"), make(&c, "from c"));
        delete_in(&first, "sess-1.jsonl", &deleted).unwrap();
        delete_in(&second, "sess-1.jsonl", &deleted).unwrap();
        delete_in(&third, "sess-1.jsonl", &deleted).unwrap();
        assert!(!first.file.exists() && !second.file.exists() && !third.file.exists());
        assert_eq!(std::fs::read_to_string(deleted.join("sess-1.jsonl")).unwrap(), "from a");
        assert_eq!(std::fs::read_to_string(deleted.join("sess-1.jsonl.from")).unwrap(), first.file.to_string_lossy());
        assert_eq!(std::fs::read_to_string(deleted.join("sess-1-2.jsonl")).unwrap(), "from b");
        assert_eq!(std::fs::read_to_string(deleted.join("sess-1-2.jsonl.from")).unwrap(), second.file.to_string_lossy());
        assert_eq!(std::fs::read_to_string(deleted.join("sess-1-3.jsonl")).unwrap(), "from c");
        assert_eq!(std::fs::read_to_string(deleted.join("sess-1-3.jsonl.from")).unwrap(), third.file.to_string_lossy());

        let missing = Conversation { agent: "claude", id: "sess-1".into(), file: a.join("sess-1.jsonl"), ..Default::default() };
        assert!(delete_in(&missing, "sess-1.jsonl", &deleted).is_err());
        assert!(!deleted.join("sess-1-4.jsonl.from").exists());
    }

    #[test]
    fn one_that_an_agent_beside_it_may_have_open_is_not_deleted() {
        let c = Conversation { agent: "claude", id: "c1".into(), cwd: "/src/shop".into(), ..Default::default() };
        // (no such process or pane: nothing else says what it has)
        let pane = |agent: &str, says: &str, cwd: &str| crate::mux::Pane { id: "%99999991".into(), pid: 99_999_991, agent: agent.into(), agent_session: says.into(), session: "work".into(), cwd: cwd.into(), alive: Some(true), ..Default::default() };
        let silent = pane("claude", "", "/src/shop");
        assert_eq!(free(&c, std::slice::from_ref(&silent)).unwrap_err(), "A claude in shop doesn't say which thread it shows. Close it first, then delete.");
        assert_eq!(free(&c, &[pane("claude", "c1", "/elsewhere")]).unwrap_err(), RUNS);
        let gone = crate::mux::Pane { alive: Some(false), ..silent };
        for p in [gone, pane("claude", "c2", "/src/shop"), pane("codex", "", "/src/shop"), pane("claude", "", "/src/shop.cart")] { assert_eq!(free(&c, &[p]), Ok(())); }
        let own = Conversation { agent: "opencode", ..c };
        assert!(free(&own, &[pane("opencode", "", "/src/shop")]).unwrap_err().starts_with("An opencode in shop"));
    }

    #[test]
    fn a_thread_that_was_written_to_is_another() {
        let dir = tempfile::tempdir().unwrap();
        let c = Conversation { agent: "claude", id: "c1".into(), file: dir.path().join("c1.jsonl"), ..Default::default() };
        assert!(written(&c).is_err(), "one that isn't there is never the same");
        std::fs::write(&c.file, "one\n").unwrap();
        let was = written(&c).unwrap();
        assert_eq!(written(&c).unwrap(), was);
        std::fs::write(&c.file, "one\ntwo\n").unwrap();
        assert_ne!(written(&c).unwrap(), was);
        // opencode's
        let says = |text: &str| { std::fs::write(&c.file, text).unwrap(); exported(&c.file) };
        let one = says(r#"{"info": {"id": "s", "time": 1}, "messages": [{"id": "m1"}]}"#).unwrap();
        assert_eq!(says(r#"{"info": {"id": "s", "time": 2}, "messages": [{"id": "m1"}]}"#).unwrap(), one);
        assert_ne!(says(r#"{"info": {"id": "s", "time": 2}, "messages": [{"id": "m1"}, {"id": "m2"}]}"#).unwrap(), one);
        assert!(says("").is_err() && says("{}").is_err());
    }

    #[test]
    fn only_a_thread_with_a_file_of_its_own_can_be_deleted() {
        let conv = |agent, id: &str, file: &str| Conversation { agent, id: id.into(), file: file.into(), ..Default::default() };
        assert!(deletable(&conv("claude", "c1", "/x/c1.jsonl")).is_ok() && deletable(&conv("opencode", "ses_4f2b-1", "ses_4f2b-1")).is_ok());
        for c in [conv("claude", "c1", "/x/all.db"), conv("claude", "", "/x/c1.jsonl"), conv("opencode", "--all", ""), conv("opencode", "a b", ""), conv("opencode", "", "")] { assert!(deletable(&c).is_err(), "{c:?}"); }
    }

    #[test]
    fn a_value_moves_last_or_comes_off_and_a_hidden_thread_returns_when_it_replies_or_asks() {
        let mut all = vec![("a".into(), "Release 0.3".into()), ("b".into(), "Phone".into())];
        put(&mut all, "a", Some(" Phone\tapp "));
        assert_eq!(all, [("b".into(), "Phone".into()), ("a".into(), "Phone app".into())]);
        put(&mut all, "b", Some("  "));
        assert_eq!(all, [("a".to_owned(), "Phone app".to_owned())]);
        let mut sections: Vec<_> = [("a", "Release"), ("b", "Phone"), ("c", "Release"), ("d", "Docs")].map(|(i, v)| (i.to_owned(), v.to_owned())).into();
        before(&mut sections, "Docs", "Phone");
        assert_eq!(sections.iter().map(|(i, _)| i.as_str()).collect::<String>(), "adbc");
        let hidden = [("t".to_owned(), "100".to_owned())];
        assert!(still_hidden(&hidden, "t", 100, false, false));
        assert!(!still_hidden(&hidden, "t", 101, false, false));
        assert!(!still_hidden(&hidden, "t", 100, false, true));
        assert!(!still_hidden(&hidden, "u", 100, true, false));
        // What it writes while it works is not its reply.
        assert!(still_hidden(&hidden, "t", 101, true, false));
        assert_eq!(hide("t", 100, true), Err(WAITING_ON_YOU.into()));
        let options = ListOptions { sort: Sort::Started, by_project: false, place: Place::Never, time: true, ..Default::default() };
        let kept: Vec<_> = options.lines().iter().filter_map(|l| l.split_once('\t')).map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
        assert_eq!(ListOptions::from(&kept), options);
        assert_eq!(ListOptions::from(&[]), ListOptions::default());
        // Old options files: None stays None, and old default "project" without by-worktree opens as By worktree.
        let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        assert!(!ListOptions::from(&[pair("group", "none")]).by_project);
        assert_eq!(ListOptions::from(&[pair("group", "project")]), ListOptions::default());
        let by_proj = ListOptions { by_project: true, by_worktree: false, ..Default::default() };
        let kept_proj: Vec<_> = by_proj.lines().iter().filter_map(|l| l.split_once('\t')).map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
        assert_eq!(ListOptions::from(&kept_proj), by_proj);
    }
}

pub(crate) fn record_stop(pane: &str, stopped: bool) {
    let agent = crate::mux::tagged(pane, "agent");
    let id = crate::mux::in_conversation(pane, &agent);
    if !agent.is_empty() && !id.is_empty() {
        let _ = set("stopped", &format!("{agent}:{id}"), stopped);
    }
}
