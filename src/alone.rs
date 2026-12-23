//! mallee's own environment on the libraries. What it knows is said in the shapes of places.rs, so
//! the dashboard and places read
//! one or the other alike.

use crate::remote::machine as hosts;
use crate::{places, mux, tmux};
pub use mallee_review::Row;

fn git(path: &std::path::Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = std::process::Command::new("git").arg("-C").arg(path).arg("--no-optional-locks").args(args).output().ok()?;
    out.status.success().then_some(out.stdout)
}

pub use mallee_branches::{Change, ChangedFile};

/// The files behind the checkout status bar's branch totals.
pub fn checkout_changes(status: &places::Worktree) -> Result<Vec<ChangedFile>, String> {
    if status.main || status.branch.is_empty() {
        return Ok(vec![]);
    }
    let path = std::path::Path::new(&status.path);
    let tree = mallee_branches::Repo::open(path)?.here(path)?;
    // As the worktree list: a branch with no base it can find has no branch changes.
    // Nor one with no commit yet, whose head git lists as zeros.
    if tree.base.is_empty() || tree.head.trim_start_matches('0').is_empty() {
        return Ok(vec![]);
    }
    mallee_branches::changed_files(path, &tree.base, &tree.head)
}

/// No commit yet in this checkout, so no HEAD to compare with.
fn unborn(root: &std::path::Path) -> bool {
    git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_none()
}

/// A new file's lines as git counts them: none for a binary one, by git's own test, a NUL early on.
// ponytail: every poll reads the file again; keep counts by size and time if big untracked files are slow.
fn count_lines(file: &std::path::Path) -> std::io::Result<u64> {
    use std::io::Read;
    let mut file = std::fs::File::open(file)?;
    let mut buf = [0; 8000];
    let (mut lines, mut last, mut start) = (0, b'\n', true);
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(lines + u64::from(last != b'\n'));
        }
        if std::mem::take(&mut start) && buf[..n].contains(&0) {
            return Ok(0);
        }
        lines += buf[..n].iter().filter(|&&b| b == b'\n').count() as u64;
        last = buf[n - 1];
    }
}

/// Uncommitted work in the worktree whose top is `root`: staged and unstaged edits against HEAD, then
/// untracked regular files (no links, no repositories nested here), all their lines added.
/// Paths are from the worktree's top, as `checkout_changes` names them. Main has these too.
pub fn checkout_edits(root: &std::path::Path) -> Result<Vec<ChangedFile>, String> {
    let mut files = match mallee_branches::diffed_files(root, "HEAD") {
        // Before the first commit, against git's empty tree.
        Err(_) if unborn(root) => {
            let empty = git(root, &["hash-object", "-t", "tree", "--stdin"]).ok_or("Could not name git's empty tree.")?;
            mallee_branches::diffed_files(root, String::from_utf8_lossy(&empty).trim())?
        }
        files => files?,
    };
    // `git rm --cached` leaves a file both deleted and untracked. It is the deletion its diff shows.
    let listed: std::collections::HashSet<_> = files.iter().map(|f| f.path.clone()).collect();
    let bytes = git(root, &["ls-files", "-z", "--others", "--exclude-standard"]).ok_or("Could not list untracked files.")?;
    for path in String::from_utf8_lossy(&bytes).split_terminator('\0') {
        let file = root.join(path);
        if listed.contains(std::path::Path::new(path)) || !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        let added = count_lines(&file).unwrap_or(0);
        files.push(ChangedFile { path: path.into(), kind: Change::Added, added, deleted: 0 });
    }
    Ok(files)
}

/// The files that are gone under their name, in the branch's commits or since: where one was renamed, `checkout_changes` and
/// `checkout_edits` name only the new one.
pub fn checkout_gone(status: &places::Worktree) -> Result<Vec<String>, String> {
    let root = std::path::Path::new(&status.path);
    if unborn(root) { return Ok(vec![]); }
    let tree = mallee_branches::Repo::open(root)?.here(root)?;
    let branch = (!status.main && !tree.base.is_empty()).then(|| format!("{}...{}", tree.base, tree.head));
    let mut gone = Vec::new();
    for revs in branch.iter().map(String::as_str).chain(["HEAD"]) {
        let out = git(root, &["diff", "--no-ext-diff", "--no-renames", "--name-only", "--diff-filter=D", "-z", revs, "--"]).ok_or("Could not list the files that are gone.")?;
        gone.extend(String::from_utf8_lossy(&out).split_terminator('\0').filter(|p| root.join(p).symlink_metadata().is_err()).map(String::from));
    }
    Ok(gone)
}

/// Tracked and untracked paths for @, the file browser and full-tree searches.
/// A tracked file deleted from the worktree is gone: -t tags it R beside its cached H entry.
pub fn checkout_files(root: &std::path::Path) -> Result<Vec<String>, String> {
    let tagged = listed(root, &["-t", "--deleted"])?;
    let deleted: std::collections::HashSet<&str> = tagged.iter().filter_map(|p| p.strip_prefix("R ")).collect();
    Ok(tagged.iter().filter_map(|p| p.get(2..)).filter(|p| !deleted.contains(p)).map(String::from).collect())
}

/// Which of the files under this folder aren't as they were committed, or are new. None, where git can't say.
pub fn checkout_changed(root: &std::path::Path) -> std::collections::HashSet<String> {
    [&["diff", "--name-only", "-z", "--relative", "--no-ext-diff", "--ignore-submodules", "HEAD"][..], &["ls-files", "-z", "--others", "--exclude-standard"]].iter()
        .filter_map(|args| git(root, args)).flat_map(|names| String::from_utf8_lossy(&names).split_terminator('\0').map(String::from).collect::<Vec<_>>()).collect()
}

/// The files under a folder that is not in git, for @: hidden entries and
/// common generated trees left out, breadth-first so the cap keeps shallow files.
// ponytail: stops at 20000 files, so mallee opened in ~ does not walk the whole disk
pub fn files_under(root: &std::path::Path) -> Vec<String> {
    let (mut found, mut dirs) = (Vec::new(), std::collections::VecDeque::from([root.to_path_buf()]));
    while let Some(dir) = dirs.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            let path = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => {
                    if !matches!(name.as_ref(), "node_modules" | "target" | "__pycache__") {
                        dirs.push_back(path);
                    }
                }
                Ok(t) if t.is_file() => found.extend(path.strip_prefix(root).ok().map(|p| p.to_string_lossy().into_owned())),
                _ => {}
            }
            if found.len() >= 20000 {
                return found;
            }
        }
    }
    found
}

fn listed(root: &std::path::Path, args: &[&str]) -> Result<Vec<String>, String> {
    let mut flags = vec!["--literal-pathspecs", "ls-files", "-z", "--cached", "--others", "--exclude-standard"];
    flags.extend_from_slice(args);
    let bytes = git(root, &flags).ok_or("Could not list checkout files.")?;
    Ok(String::from_utf8_lossy(&bytes).split_terminator('\0').map(String::from).collect())
}

/// One level of the checkout. Git can leave whole untracked directories unopened.
pub fn checkout_children(root: &std::path::Path, dir: &std::path::Path) -> Result<Vec<(std::path::PathBuf, bool)>, String> {
    use std::path::Component;
    if !dir.components().all(|p| matches!(p, Component::Normal(_))) {
        return Err("Folder is outside this checkout.".into());
    }
    let folder = dir.to_str().ok_or("The path is not UTF-8.")?;
    let path = if folder.is_empty() { "." } else { folder };
    let mut files = listed(root, &["--directory", "--no-empty-directory", "--", path])?;
    if files.len() == 1 && files[0].strip_suffix('/') == Some(folder) {
        files = listed(root, &["--", path])?;
    }
    let names = files.iter().filter_map(|p| {
        let mut parts = std::path::Path::new(p).strip_prefix(dir).ok()?.components();
        let Component::Normal(name) = parts.next()? else { return None };
        Some(dir.join(name))
    }).collect::<std::collections::BTreeSet<_>>();
    let mut children = Vec::new();
    for name in names {
        if let Ok(meta) = root.join(&name).symlink_metadata() {
            children.push((name, meta.is_dir()));
        }
    }
    children.sort_by_key(|(_, folder)| !folder);
    Ok(children)
}

#[derive(Clone, Copy, Default)]
struct Counts {
    added: u64,
    deleted: u64,
    ahead: u64,
}

/// The repository's worktrees: mallee-branches' list (its names), each
/// with mallee's agents in it as its windows, whether its work is uncommitted, and the lines its branch
/// added and deleted since its base.
pub fn worktrees(root: &str) -> Vec<places::Worktree> {
    worktrees_for(root, None, true)
}

/// The same worktrees by name, label, branch and folder alone, for a picker over many: no status, diff or tmux.
pub fn worktree_names(root: &str) -> Vec<places::Worktree> {
    let all = mallee_branches::Repo::open(std::path::Path::new(root)).and_then(|r| r.worktrees()).unwrap_or_default();
    all.into_iter().map(|w| places::Worktree {
        label: label(&w), name: w.name, branch: w.branch.unwrap_or_default(), main: w.main, machine: "local".into(),
        path: w.path.to_string_lossy().into_owned(), ..Default::default()
    }).collect()
}

fn label(w: &mallee_branches::Worktree) -> Option<String> {
    std::fs::read_to_string(w.git_dir.join("mallee-label")).ok().filter(|s| valid_label(s))
}

/// Git lists canonical paths. A conversation can run below a checkout or reach it via a symlink.
pub fn checkout_path<'a>(cwd: &str, paths: impl Iterator<Item = &'a std::path::Path>) -> Option<&'a std::path::Path> {
    let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.into());
    paths.filter(|p| cwd.starts_with(p)).max_by_key(|p| p.components().count())
}

/// The same branch totals as the worktree list for just this checkout, without its agent windows.
pub fn checkout_status(root: &str, cwd: &str) -> Option<places::Worktree> {
    worktrees_for(root, Some(cwd), false).pop()
}

/// Files larger than this show a notice instead of their lines.
const LARGEST: u64 = 4 << 20;

pub(crate) fn too_large(file: &std::path::Path) -> Option<Row> {
    let len = std::fs::metadata(file).ok()?.len();
    (len > LARGEST).then(|| Row::notice(&format!("too large to show: {:.1} MB", len as f64 / (1 << 20) as f64)))
}

/// The file browser's numbered lines, as they are on disk.
pub fn checkout_file(root: &std::path::Path, path: &str) -> Result<Vec<Row>, String> {
    let file = root.join(path);
    if let Some(notice) = too_large(&file) {
        return Ok(vec![notice]);
    }
    let bytes = std::fs::read(file).map_err(|e| format!("{path}: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    if text.lines().any(mallee_review::binary) {
        return Ok(vec![Row::notice("binary: not shown")]);
    }
    Ok(text.lines().enumerate().map(|(i, l)| Row { kind: "context".into(), new: Some(i as u64 + 1), old: Some(i as u64 + 1), text: l.to_string(), ..Default::default() }).collect())
}

/// Include uncommitted edits on top of this checkout's changes, relative to its own stack parent if any.
pub fn checkout_diff(root: &std::path::Path, path: &str) -> Result<Vec<Row>, String> {
    diff_since(root, path, Span::All)
}

/// Only what the branch committed, as `checkout_changes` counts it: HEAD against its base.
pub fn committed_diff(root: &std::path::Path, path: &str) -> Result<Vec<Row>, String> {
    diff_since(root, path, Span::Committed)
}

/// Only the uncommitted edits: the working tree against HEAD.
pub fn uncommitted_diff(root: &std::path::Path, path: &str) -> Result<Vec<Row>, String> {
    if unborn(root) {
        // Every line is new. A notice has no number and stays as it is.
        let added = |r: Row| if r.new.is_some() { Row { kind: "add".into(), old: None, ..r } } else { r };
        return Ok(checkout_file(root, path)?.into_iter().map(added).collect());
    }
    diff_since(root, path, Span::Uncommitted)
}

/// Which of a checkout's changes a diff shows.
#[derive(Clone, Copy, PartialEq)]
enum Span {
    All,
    Committed,
    Uncommitted,
}

fn diff_since(root: &std::path::Path, path: &str, span: Span) -> Result<Vec<Row>, String> {
    if span != Span::Committed && let Some(notice) = too_large(&root.join(path)) {
        return Ok(vec![notice]);
    }
    let tree = mallee_branches::Repo::open(root)?.here(root)?;
    // The checkout can be a folder inside the worktree. Git names paths from the worktree's top.
    let full = root.canonicalize().map_err(|e| e.to_string())?.join(path);
    let path = full.strip_prefix(&tree.path).ok().and_then(|p| p.to_str()).ok_or(format!("{path} is outside this worktree"))?;
    // As checkout_status: the main checkout has no branch diff, only its uncommitted edits.
    let base = if span == Span::Uncommitted || tree.main || tree.base.is_empty() { "HEAD" } else { &tree.base };
    // A deleted file, or one that was large before, is measured as it was in git.
    // ponytail: sized at the base branch's tip, not the merge base; close enough for a guard.
    let size = |at: &str| {
        let out = std::process::Command::new("git").arg("-C").arg(&tree.path).args(["cat-file", "-s", &format!("{at}:{path}")]).output();
        String::from_utf8(out.ok()?.stdout).ok()?.trim().parse::<u64>().ok()
    };
    let committed = (span == Span::Committed).then(|| size("HEAD")).flatten();
    if let Some(len) = size(base).max(committed).filter(|&len| len > LARGEST) {
        return Ok(vec![Row::notice(&format!("too large to show: {:.1} MB", len as f64 / (1 << 20) as f64))]);
    }
    mallee_review::Reviews::at(&tree.path).checkout_diff(base, path, span == Span::Committed).map_err(|e| e.to_string())
}

/// `panes` reads mallee's agent windows too, which opens a tmux watcher.
fn worktrees_for(root: &str, only: Option<&str>, panes: bool) -> Vec<places::Worktree> {
    let Ok((repo, mut all)) = mallee_branches::Repo::open(std::path::Path::new(root)).and_then(|r| { let all = r.worktrees()?; Ok((r, all)) }) else { return vec![] };
    if let Some(cwd) = only {
        let Some(path) = checkout_path(cwd, all.iter().map(|w| w.path.as_path())).map(|p| p.to_owned()) else { return vec![] };
        all.retain(|w| w.path == path);
    }
    let mut heads: std::collections::HashMap<_, _> = all.iter().filter_map(|w| Some((w.branch.as_deref()?, w.head.clone()))).collect();
    // A remote base such as origin/main need not have a checkout. Resolve it once per refresh.
    for w in all.iter().filter(|w| !w.main && w.branch.is_some() && !w.base.is_empty()) {
        heads.entry(&w.base).or_insert_with(|| repo.commit(&w.base).unwrap_or_default());
    }
    // The poller keeps just its last set of successful comparisons. Dirty files are always live.
    type History = std::collections::HashMap<(String, String, std::path::PathBuf), Counts>;
    thread_local! { static LAST: std::cell::RefCell<History> = std::cell::RefCell::default(); }
    let previous = LAST.take();
    let comparison = |w: &mallee_branches::Worktree| heads.get(w.base.as_str()).filter(|base| !base.is_empty()).map(|base| (base.clone(), w.head.clone(), w.path.clone()));

    // Walk the history once for the largest group with a common base. Older Git and refs
    // that moved since the worktree listing fall back to rev-list on the captured commits.
    let mut groups = std::collections::HashMap::<String, Vec<String>>::new();
    for w in all.iter().filter(|w| !w.main) {
        if let (Some(branch), Some(key)) = (&w.branch, comparison(w))
            && key.0 != key.1 && !previous.contains_key(&key)
        {
            groups.entry(key.0).or_default().push(format!("refs/heads/{branch}"));
        }
    }
    let (common, refs) = groups.into_iter().max_by_key(|(_, refs)| refs.len()).unwrap_or_default();
    let mut ahead_by_head = std::collections::HashMap::new();
    if refs.len() > 1 {
        let format = format!("--format=%(objectname) %(ahead-behind:{common})");
        let mut args = vec!["for-each-ref", &format];
        args.extend(refs.iter().map(String::as_str));
        if let Some(out) = git(std::path::Path::new(root), &args) {
            for line in String::from_utf8_lossy(&out).lines() {
                let mut fields = line.split_whitespace();
                if let (Some(head), Some(ahead)) = (fields.next(), fields.next().and_then(|n| n.parse::<u64>().ok())) {
                    ahead_by_head.insert(head.to_string(), ahead);
                }
            }
        }
    }
    let mut stats = vec![(0, Counts::default(), None); all.len()];
    let jobs = std::sync::Mutex::new(all.iter().zip(&mut stats));
    let panes = std::thread::scope(|s| {
        let panes = panes.then(|| s.spawn(mux::all_panes));
        for _ in 0..all.len().min(8) {
            s.spawn(|| loop {
                let Some((w, (changed, counts, keep))) = jobs.lock().unwrap().next() else { break };
                *changed = mallee_branches::changed(w);
                let Some(branch) = w.branch.as_deref().filter(|_| !w.main) else { continue };
                let key = comparison(w);
                if let Some(pair) = &key {
                    if pair.0 == pair.1 {
                        continue;
                    }
                    if let Some(cached) = previous.get(pair) {
                        *counts = *cached;
                        *keep = key;
                        continue;
                    }
                }
                let (base, head) = key.as_ref().map_or((w.base.as_str(), branch), |(b, h, _)| (b.as_str(), h.as_str()));
                let batch = if base == common { ahead_by_head.get(head).copied() } else { None };
                let ahead = batch.or_else(|| {
                    let count = git(&w.path, &["rev-list", "--count", &format!("{base}..{head}")])?;
                    std::str::from_utf8(&count).ok()?.trim().parse().ok()
                });
                let lines = if ahead == Some(0) { Some((0, 0)) } else { mallee_branches::lines_changed(&w.path, base, head).ok() };
                if lines.is_some() && ahead.is_some() {
                    *keep = key;
                }
                let (added, deleted) = lines.unwrap_or_default();
                *counts = Counts { added, deleted, ahead: ahead.unwrap_or(0) };
            });
        }
        panes.and_then(|p| p.join().ok()).unwrap_or_default()
    });
    LAST.set(stats.iter_mut().filter_map(|(_, counts, key)| Some((key.take()?, *counts))).collect());
    all.into_iter().zip(stats).map(|(w, (changed, Counts { added, deleted, ahead }, _))| {
        let path = w.path.to_string_lossy().into_owned();
        let windows = windows(&path, &panes);
        places::Worktree { label: label(&w), session: !windows.is_empty(), name: w.name, branch: w.branch.unwrap_or_default(), main: w.main, machine: "local".into(), path, windows, dirty: changed > 0, added, deleted, changed, ahead, ..Default::default() }
    }).collect()
}

/// The agents mallee runs in a worktree, as windows: those in its session (started by a mallee there)
/// and the subs given it as a worktree of their own (labelled `worktree`, in their parent's session).
fn windows(path: &str, panes: &[mux::Pane]) -> Vec<places::Window> {
    let session = tmux::session(path);
    panes
        .iter()
        // A remote sub's checkout is there. Its SSH terminal belongs to the session here.
        .filter(|p| if p.worktree.is_empty() || !p.machine.is_empty() { p.session == session } else { p.worktree.trim_end_matches('/') == path.trim_end_matches('/') })
        .map(|p| places::Window {
            index: p.window, pane: p.id.clone(), machine: p.machine.clone(), since: p.since,
            parent: (!p.parent.is_empty()).then(|| p.parent.clone()), failed: p.state == "failed",
            name: p.actor().into(), kind: "agent".into(), agent: p.agent.clone(), ..Default::default()
        })
        .collect()
}

/// The agents in worktrees already listed, read again without git.
pub fn refresh_windows(list: &mut [places::Worktree]) {
    let panes = mux::all_panes();
    for w in list {
        w.windows = windows(&w.path, &panes);
        w.session = !w.windows.is_empty();
    }
}

/// Other opened projects with live agents, without running status or diff in each checkout.
pub fn inbox(projects: &[String]) -> Vec<places::Worktree> {
    let mut out = Vec::new();
    let panes = mux::all_panes();
    if panes.is_empty() { return out; }
    for project in projects {
        let root = std::path::Path::new(project);
        let name = root.file_name().unwrap_or_default().to_string_lossy();
        let Ok(all) = mallee_branches::Repo::open(root).and_then(|r| r.worktrees()) else { continue };
        for w in all {
            let path = w.path.to_string_lossy().into_owned();
            let windows = windows(&path, &panes);
            if windows.is_empty() || path.contains("/.claude/worktrees/") { continue; }
            out.push(places::Worktree {
                name: if w.name == name { w.name } else { format!("{name}/{}", w.name) }, branch: w.branch.unwrap_or_default(),
                path, windows, ..Default::default()
            });
        }
    }
    out
}

/// The session mallee keeps for a worktree, begun there (detached) when it has none yet: where /go
/// goes. None where tmux would not.
pub fn session(path: &str) -> Option<String> {
    let name = tmux::session(path);
    if tmux::run(&["has-session", "-t", &format!("={name}")]).is_err() {
        tmux::run(&["new-session", "-d", "-s", &name, "-c", path]).ok()?;
    }
    Some(name)
}

/// /remove never closes terminals. A refusal explains what still needs attention.
pub fn remove(root: &str, worktree: &places::Worktree) -> String {
    crate::removal::remove(root, &worktree.path, None, false).unwrap_or_else(|e| e)
}

/// Every other machine mallee knows (mallee-machines' list) with this repository's worktrees there, as
/// the mallee installed there says them: mallee to mallee, `mallee worktrees --json` run there over the
/// machine's protocol (ssh), on the folder at the same place under its home. Read only.
pub fn machines(root: &str) -> Vec<places::Machine> {
    let mut all = Vec::new();
    each_machine(root, false, |i, m| all.push((i, m)));
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, m)| m).collect()
}

/// The same, each machine said as it answers with its place in the list: one that is away takes
/// seconds, and holds up no other. `timed`, with how long one whose mallee answered takes to.
pub fn each_machine(root: &str, timed: bool, mut say: impl FnMut(usize, places::Machine)) {
    let known = mallee_machines::machines::Store::mallee().all().unwrap_or_default();
    let guard = std::cell::OnceCell::new();
    let (tx, rx) = std::sync::mpsc::channel();
    for (i, m) in known.into_iter().filter(|m| m.name != "local").enumerate() {
        let request = guard.get_or_init(|| hosts::project_guard(root)).clone().and_then(|guard| {
            let dir = hosts::folder(root, &m.name)?;
            hosts::repo_command(&m.name, &dir, &format!("{guard}; mallee worktrees --json ."))
        });
        let tx = tx.clone();
        std::thread::spawn(move || {
            let said = match request {
                Ok((host, command)) => {
                    let answer = hosts::request(&host, &command);
                    // timed on its own, without the git the list took there
                    let latency_ms = if timed && answer.is_ok() { hosts::round_trip(&host.ssh) } else { None };
                    places::Machine { latency_ms, ..machine(&m.name, &m.ssh, answer) }
                }
                Err(detail) => places::Machine { name: m.name, ssh: m.ssh, detail, ..Default::default() },
            };
            let _ = tx.send((i, said));
        });
    }
    drop(tx);
    for (i, m) in rx { say(i, m); }
}

/// The version of `mallee connect`'s stream. A mallee that reads another number says so rather than
/// misread it.
pub const CONNECT: u64 = 1;

/// `mallee connect <dir>`: the repository's worktrees here and mallee's agents in them, with what each
/// shows and asks, as one stream another machine's mallee keeps open over ssh. The first line says the
/// version (`{"connect":1}`); then the whole list, as `mallee worktrees --json --inbox` says it, a line
/// each time it changes. A reader that asks for it (`MALLEE_BEATS`; an older one would refuse the line) gets an
/// empty line every 5s besides, so that silence means a dead connection. It ends when its reader closes its end
/// (stdin), or no longer reads it.
pub fn connect(dir: &str) -> Result<(), String> {
    fn say(line: &str) -> bool {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        writeln!(out, "{line}").and_then(|()| out.flush()).is_ok()
    }
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        // the tmux control client kept for its many asks let go of first: one lost crashes tmux 3.4 to 3.7b
        mallee_mux::tmux::let_go();
        std::process::exit(0)
    });
    let beats = std::env::var_os("MALLEE_BEATS").is_some();
    let said = if say(&serde_json::json!({ "connect": CONNECT, "beats": beats }).to_string()) {
        // of its own: reading a slow checkout is not silence, but one that takes over two minutes is
        static BEATS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        use std::sync::atomic::Ordering::Relaxed;
        if beats {
            std::thread::spawn(|| loop {
                std::thread::sleep(std::time::Duration::from_secs(5));
                if BEATS.fetch_add(1, Relaxed) < 24 && !say("") { break; }
            });
        }
        snapshots(dir, say, |d| { std::thread::sleep(d); BEATS.store(0, Relaxed); true })
    } else { Ok(()) };
    mallee_mux::tmux::let_go();
    said
}

pub(crate) fn snapshots(dir: &str, mut say: impl FnMut(&str) -> bool, wait: impl Fn(std::time::Duration) -> bool) -> Result<(), String> {
    use std::time::{Duration, Instant};
    let (mut list, mut git_read, mut last) = (Vec::new(), None::<Instant>, String::new());
    loop {
        // ponytail: git every 10s and the agents' screens every 2s, read here and said only when they
        // change, whether anyone looks or not; the reader saying when it looks (on stdin) if this costs
        if git_read.is_none_or(|t| t.elapsed() >= Duration::from_secs(10)) {
            list = worktrees(dir);
            git_read = Some(Instant::now());
        } else {
            refresh_windows(&mut list);
        }
        for w in list.iter_mut().filter(|w| !w.path.contains("/.claude/worktrees/")) {
            for win in &mut w.windows { crate::session::InboxPreview::read(win); }
        }
        let now = serde_json::to_string(&list).map_err(|e| e.to_string())?;
        if now != last {
            if !say(&now) { return Ok(()); }
            last = now;
        }
        if !wait(Duration::from_secs(2)) { return Ok(()); }
    }
}

/// Every other machine's stream kept open (`mallee connect` there, over ssh, one each): `say` hears
/// every machine as last heard each time one says something new, until it returns false. A stream that
/// ends is opened again, its machine kept as it was last seen meanwhile. Each `again` has them all said
/// again, opens again at once those that ended, and follows machines added since.
pub fn follow_machines(root: &str, again: std::sync::mpsc::Receiver<()>, say: impl Fn(Vec<places::Machine>) -> bool + Send + Sync + 'static) {
    use std::sync::{Arc, Mutex};
    let all: Arc<Mutex<Vec<places::Machine>>> = Arc::default();
    let say = Arc::new(say);
    // each stream says its machine when it first answers; with none to follow, that there are none
    let (mut first, mut wakes) = (true, Vec::new());
    loop {
        for m in mallee_machines::machines::Store::mallee().all().unwrap_or_default() {
            if m.name == "local" || all.lock().unwrap().iter().any(|x| x.name == m.name) { continue; }
            all.lock().unwrap().push(places::Machine { name: m.name.clone(), ssh: m.ssh.clone(), ..Default::default() });
            let (root, all, say) = (root.to_string(), all.clone(), say.clone());
            let (wake, woken) = std::sync::mpsc::sync_channel(1);
            wakes.push(wake);
            std::thread::spawn(move || follow(&root, &m.name, woken, |change: &dyn Fn(&mut places::Machine)| {
                // (forgotten since: its stream ends with this)
                let kept = hosts::list().is_ok_and(|known| known.iter().any(|k| k.name == m.name && k.ssh == m.ssh));
                let mut all = all.lock().unwrap();
                if kept { if let Some(x) = all.iter_mut().find(|x| x.name == m.name) { change(x); } }
                else { all.retain(|x| x.name != m.name || x.ssh != m.ssh); }
                say(all.clone()) && kept
            }));
        }
        {
            // said under the lock, so a stream's newer word is never said over by this older one
            let all = all.lock().unwrap();
            if (!first || all.is_empty()) && !say(all.clone()) { return; }
        }
        first = false;
        if again.recv().is_err() { return; }
        for w in &wakes { let _ = w.try_send(()); }
    }
}

/// One machine's stream, opened again each time it ends (after a while, or once `woken`), until `tell`
/// (a change made to the machine and said) returns false, or nothing wakes it any more. One that went quiet, or was
/// slept through here, has ended too: what it said may have been answered since.
// ponytail: a mallee there without beats is quiet either way: a network that drops shows once ssh gives up, 45s
fn follow(root: &str, name: &str, woken: std::sync::mpsc::Receiver<()>, tell: impl Fn(&dyn Fn(&mut places::Machine)) -> bool) {
    use std::io::BufRead;
    use std::process::Stdio;
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::{Duration, SystemTime};
    let mut wait = Duration::from_secs(5);
    // its mallee has no `connect` (older): asked as before, every 6s, until a refresh tries the stream again
    let mut older = false;
    loop {
        if older {
            let asked = hosts::project_guard(root).and_then(|g| hosts::repo_command(name, &hosts::folder(root, name)?, &format!("{g}; mallee worktrees --json . --inbox")));
            let fresh = match asked {
                Ok((host, command)) => machine(name, "", hosts::request(&host, &command)),
                Err(detail) => places::Machine { detail, ..Default::default() },
            };
            let up = fresh.answers == Some(true) && fresh.detail.is_empty();
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
            if !tell(&|m| {
                let (ssh, seen) = (m.ssh.clone(), m.last_seen);
                *m = places::Machine { ssh, last_seen: if up { Some(now) } else { seen }, ..fresh.clone() };
                if up { m.detail = "its mallee is older: asked every 6s, update it to connect".into(); }
                // (one seen before and not reached now is away, as it was last seen)
                if !up && m.answers != Some(true) && seen.is_some() { m.answers = Some(false); }
            }) { return; }
            let asked = SystemTime::now();
            let woke = woken.recv_timeout(Duration::from_secs(6));
            if woke == Err(RecvTimeoutError::Disconnected) { return; }
            // slept through, woken or not: away until it has said it anew
            if since(asked) > QUIET && !tell(&|m| m.answers = m.last_seen.map(|_| false)) { return; }
            older = woke.is_err();
            continue;
        }
        // the project checked each time (its history may have begun since)
        let request = hosts::project_guard(root).and_then(|g| {
            let dir = hosts::folder(root, name)?;
            hosts::repo_command(name, &dir, &format!("{g}; exec env MALLEE_BEATS=1 mallee connect ."))
        });
        let started = request.and_then(|(host, command)| {
            let child = mallee_machines::run::Tool::new(host.at(), "sh").command(&["-c", &command])
                .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
            Ok((host, child))
        });
        let (host, mut child) = match started {
            Ok(r) => r,
            Err(detail) => {
                // (one seen before is away meanwhile, as it was last seen)
                if !tell(&|m| { m.answers = m.last_seen.map(|_| false); m.detail.clone_from(&detail); }) { return; }
                if let Err(RecvTimeoutError::Disconnected) = woken.recv_timeout(Duration::from_secs(60)) { return; }
                continue;
            }
        };
        let stderr = last_words(child.stderr.take().expect("piped"));
        // (its stdin stays open, held by `child`, while it is read: the end of it ends `mallee connect` there)
        let mut out = std::io::BufReader::new(child.stdout.take().expect("piped"));
        let (tx, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            // a line cut off as the connection dropped is not one it said
            while matches!(out.read_line(&mut line), Ok(1..)) && line.ends_with('\n') {
                if tx.send(std::mem::take(&mut line)).is_err() { break; }
            }
        });
        let (mut refused, mut first, mut beats, mut heard_at, mut quiet) = (None, true, false, SystemTime::now(), false);
        loop {
            let line = match lines.recv_timeout(Duration::from_secs(1)) {
                Err(RecvTimeoutError::Disconnected) => break,
                line => line.ok(),
            };
            // before the line is taken: one that waited here while this computer slept is as old
            quiet = since(heard_at) > QUIET;
            if quiet { let _ = child.kill(); break; }
            if line.is_some() || !beats { heard_at = SystemTime::now(); }
            let Some(line) = line.filter(|l| l != "\n") else { continue };
            let ws = if first { version(&line).map(|()| None) } else { snapshot(&line).map(Some) };
            if first { beats = serde_json::from_str::<serde_json::Value>(&line).is_ok_and(|v| v["beats"] == true); }
            first = false;
            match ws {
                Err(e) => { hosts::answered(&host.ssh); refused = Some(e); let _ = child.kill(); break; }
                Ok(None) => {}
                Ok(Some(ws)) => {
                    wait = Duration::from_secs(5);
                    if !tell(&|m| heard(m, ws.clone())) { let _ = child.kill(); let _ = child.wait(); return; }
                }
            }
            hosts::answered(&host.ssh);
        }
        let code = child.wait().ok().and_then(|s| s.code());
        let code = if quiet { Some(255) } else { code };
        let stderr = stderr.read();
        // a wake that came while it was open is not one to open it again for; one that came as it failed to open is
        if !first { let _ = woken.try_recv(); }
        if !tell(&|m| ended(m, refused.as_deref(), code, &stderr, &host.at().to_string())) { return; }
        // (the connection it was on ended: the machine asked whether it is still there, not told by that)
        if code == Some(255) { let _ = hosts::ask_now(name, &host.ssh); }
        if refused.is_none() && stderr.contains("unknown argument") { older = true; continue; }
        if let Err(RecvTimeoutError::Disconnected) = woken.recv_timeout(wait) { return; }
        wait = (wait * 2).min(Duration::from_secs(60));
    }
}

/// What it says on stderr read as it comes (unread, a pipe that fills stops it), its last 4 KiB kept.
pub(crate) struct LastWords { kept: std::sync::Arc<std::sync::Mutex<Vec<u8>>>, ended: std::sync::mpsc::Receiver<()> }

pub(crate) fn last_words(mut err: std::process::ChildStderr) -> LastWords {
    use std::io::Read;
    let kept = std::sync::Arc::<std::sync::Mutex<Vec<u8>>>::default();
    let (said, (ends, ended)) = (kept.clone(), std::sync::mpsc::channel());
    std::thread::spawn(move || {
        let _ends = ends;
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = err.read(&mut buf) {
            let mut kept = said.lock().unwrap();
            kept.extend_from_slice(&buf[..n]);
            let over = kept.len().saturating_sub(4096);
            kept.drain(..over);
        }
    });
    LastWords { kept, ended }
}

impl LastWords {
    /// Of a program that exited. The ssh master it forked may hold its stderr for minutes: what was said by then is enough.
    pub fn read(self) -> String {
        let _ = self.ended.recv_timeout(std::time::Duration::from_secs(1));
        String::from_utf8_lossy(&self.kept.lock().unwrap()).into_owned()
    }
}

/// Many projects' worktrees and agents on every other machine, over one connection to each: sshd takes ten
/// sessions on one, so not one for each project. The projects are read there in turn, by the `mallee worktrees`
/// of any version. `say` hears a project's root and one machine as it stands there, when that changes, until it
/// returns false. Each `roots` is the projects from then on: all of them are said again once the machine gives a
/// sign, a connection that ended or gives none soon is opened again, and machines added since are followed.
// ponytail: a whole `mallee worktrees` for each project each turn; a `mallee connect` that takes many folders and
// reads git only now and then, once the machines' own mallees have it.
pub fn follow_projects(roots: std::sync::mpsc::Receiver<Vec<String>>, say: impl Fn(&str, places::Machine) -> bool + Send + Sync + 'static) {
    use std::sync::{Arc, Mutex, mpsc::{TrySendError, sync_channel}};
    let (now, say) = (Arc::new(Mutex::new((0, Vec::new()))), Arc::new(say));
    let mut wakes = std::collections::HashMap::new();
    while let Ok(next) = roots.recv() {
        {
            let mut now = now.lock().unwrap();
            *now = (now.0 + 1, next);
        }
        wakes.retain(|_, w: &mut std::sync::mpsc::SyncSender<()>| !matches!(w.try_send(()), Err(TrySendError::Disconnected(()))));
        for m in hosts::list().unwrap_or_default().into_iter().filter(|m| m.name != "local") {
            wakes.entry((m.name.clone(), m.ssh.clone())).or_insert_with(|| {
                let (wake, woken) = sync_channel(1);
                let (now, say) = (now.clone(), say.clone());
                std::thread::spawn(move || in_turn(&m, &now, &woken, &*say));
                wake
            });
        }
    }
}

/// The line a machine runs to say its projects in turn, over and over: `<n> <exit> <worktrees>` for each, `<n> -`
/// for one that is not there. After each turn it rests as long as that took, and 2s. There is a `.` every 5s, in a
/// rest and while a project is read: a slow one is not silence, but for one that takes over two minutes. What says
/// it has ended before the project's own line is written, so that nothing comes within that.
fn turns(folders: &[(String, String)]) -> String {
    let mut each = String::new();
    for (n, (cd, guard)) in folders.iter().enumerate() {
        each += "( i=0; while [ $i -lt 24 ]; do sleep 5 </dev/null >/dev/null 2>&1; kill -0 $$ 2>/dev/null || exit; echo . || exit; i=$(( i + 1 )); done ) & b=$!; ";
        each += &format!("if ( {cd}; {guard} ) >/dev/null 2>&1; then out=$( {cd}; mallee worktrees --json --inbox . 2>/dev/null </dev/null ); c=$?; else c=-; fi; ");
        each += &format!("{{ kill $b; wait $b; }} 2>/dev/null; if [ $c = - ]; then echo '{n} -'; else printf '%s %s %s\\n' {n} $c \"$(printf %s \"$out\" | tr -d '\\n')\"; fi || exit; ");
    }
    format!("{}; while :; do t=$(date +%s); {each}n=$(( $(date +%s) - t + 2 )); while [ $n -gt 0 ]; do echo . || exit; if [ $n -gt 5 ]; then sleep 5; else sleep $n; fi; n=$(( n - 5 )); done; done", hosts::PATH)
}

/// How long a machine has to say its first word before it counts as silent.
const SILENT: std::time::Duration = std::time::Duration::from_secs(60);

/// How long one that says a word every 5s may say none: its connection is dead then, or this computer slept.
const QUIET: std::time::Duration = std::time::Duration::from_secs(20);

/// By the clock on the wall: the other one stands still while this computer sleeps.
fn since(at: std::time::SystemTime) -> std::time::Duration { at.elapsed().unwrap_or_default() }

/// How long a connection has to give a sign once it is asked for one: its machine may have been away meanwhile, and
/// what it was on is gone though nothing here says so.
const SIGN: std::time::Duration = std::time::Duration::from_secs(15);

/// One machine's connection of [`follow_projects`], opened again when it ends or the projects change. `roots` are
/// counted: the same ones sent again are to be said again. It ends with its machine forgotten here.
fn in_turn(m: &hosts::Machine, roots: &std::sync::Mutex<(u64, Vec<String>)>, woken: &std::sync::mpsc::Receiver<()>, say: &impl Fn(&str, places::Machine) -> bool) {
    use std::io::BufRead;
    use std::process::Stdio;
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::{Duration, Instant, SystemTime};
    let mut wait = Duration::from_secs(5);
    let mut seen: std::collections::HashMap<String, places::Machine> = Default::default();
    // (a list that can't be read forgets nobody)
    let known = || hosts::list().map_or(true, |all| all.iter().any(|k| k.name == m.name && k.ssh == m.ssh));
    let say = |root: &str, m: &places::Machine| known() && say(root, m.clone());
    // only what changed is said (but for when it was last seen)
    let tell = |root: &str, before: &mut places::Machine, now: places::Machine| {
        let same = places::Machine { last_seen: before.last_seen, ..now.clone() } == *before;
        *before = now;
        same || say(root, before)
    };
    // the projects asked for again and not said since: old words are not said as if they held, only once it speaks
    let (mut said, mut owed) = (0, std::collections::HashSet::new());
    // the project it went silent at: the next connection starts after it, so the others are heard
    let mut stuck = None::<String>;
    loop {
        let (count, all) = roots.lock().unwrap().clone();
        seen.retain(|root, _| all.contains(root));
        if std::mem::replace(&mut said, count) != count { owed.extend(seen.keys().cloned()); }
        let (mut asked, mut folders, mut new) = (Vec::new(), Vec::new(), Vec::new());
        for root in &all {
            let guard = hosts::project_guard(root);
            if guard.is_err() { new.push(root.clone()); }
            // without a commit yet, no other machine can have it
            if guard.is_err() && !seen.contains_key(root) { continue; }
            let line = guard.and_then(|guard| Ok((hosts::cd(&hosts::folder(root, &m.name)?)?, guard)));
            // until it is first heard, that it is being asked
            if !seen.contains_key(root) {
                let first = places::Machine { name: m.name.clone(), ssh: m.ssh.clone(), ..Default::default() };
                if !say(root, &first) { return; }
                seen.insert(root.clone(), first);
            }
            match line {
                Ok(line) => {
                    asked.push(root.clone());
                    folders.push(line);
                }
                // what it said before may no longer hold, and it can't be asked
                Err(why) => {
                    let before = seen.get_mut(root).expect("just put there");
                    let now = places::Machine { answers: None, detail: why, ..before.clone() };
                    if !tell(root, before, now) || owed.remove(root) && !say(root, before) { return; }
                }
            }
        }
        if asked.is_empty() {
            match woken.recv_timeout(Duration::from_secs(60)) {
                Err(RecvTimeoutError::Disconnected) => return,
                _ => continue,
            }
        }
        if let Some(n) = stuck.take().and_then(|root| asked.iter().position(|r| *r == root)) {
            asked.rotate_left(n + 1);
            folders.rotate_left(n + 1);
        }
        let child = mallee_machines::run::Tool::new(m.at(), "sh").command(&["-c", &turns(&folders)])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        // asked for while this one was failing: that says nothing of the machine since, so it is tried again at once
        let mut late = false;
        let (code, stderr, again) = match child {
            Err(e) => (Some(255), e.to_string(), false),
            Ok(mut child) => {
                let stderr = last_words(child.stderr.take().expect("piped"));
                let out = std::io::BufReader::new(child.stdout.take().expect("piped"));
                let (tx, lines) = std::sync::mpsc::channel();
                std::thread::spawn(move || for line in out.lines().map_while(Result::ok) { if tx.send((Instant::now(), line)).is_err() { break; } });
                let (mut again, mut checked) = (false, Instant::now());
                let mut silent;
                let (mut heard, mut spoke, mut next, mut sign) = (SystemTime::now(), false, 0, None::<Instant>);
                loop {
                    let line = lines.recv_timeout(Duration::from_secs(1));
                    // before the line is taken: one that waited here while this computer slept is as old
                    silent = if spoke { since(heard) > QUIET } else { line.is_err() && since(heard) > SILENT };
                    if silent { stuck = asked.get(next).cloned(); break; }
                    // (what still says `.` after its own shell ended is not the machine)
                    if line.as_ref().map_or(true, |(_, l)| l == ".") && matches!(child.try_wait(), Ok(Some(_))) { break; }
                    let (count, now) = { let now = roots.lock().unwrap(); (now.0, (now.0 != said).then(|| now.1.clone())) };
                    if let Some(now) = now {
                        if now != all { again = true; break; }
                        said = count;
                        owed.extend(seen.keys().cloned());
                        sign = Some(Instant::now());
                    }
                    let (at, line) = match line {
                        Ok(line) => line,
                        Err(RecvTimeoutError::Timeout) => {
                            // no sign: dead as well, so away until the next one speaks
                            silent = sign.is_some_and(|asked| asked.elapsed() > SIGN);
                            if silent { break; }
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    };
                    (heard, spoke) = (SystemTime::now(), true);
                    // the connection stood all along, so what was said on it holds; on a new one each project waits its turn
                    let (answers, stood) = signed(&mut sign, at);
                    if !known() { let _ = child.kill(); let _ = child.wait(); return; }
                    hosts::answered(&m.ssh);
                    wait = Duration::from_secs(5);
                    if let Some((n, root, said)) = line.split_once(' ').and_then(|(n, said)| { let n = n.parse::<usize>().ok()?; Some((n, asked.get(n)?, said)) }) {
                        next = (n + 1) % asked.len();
                        let before = seen.get_mut(root).expect("asked");
                        let mut now = before.clone();
                        said_in_turn(&mut now, said);
                        if !tell(root, before, now) || answers && owed.remove(root) && !say(root, before) { let _ = child.kill(); let _ = child.wait(); return; }
                    }
                    if stood && !owed.drain().all(|root| seen.get(&root).is_none_or(|m| say(&root, m))) { let _ = child.kill(); let _ = child.wait(); return; }
                    let began = !new.is_empty() && checked.elapsed() > Duration::from_secs(60) && {
                        checked = Instant::now();
                        new.iter().any(|r| hosts::project_guard(r).is_ok())
                    };
                    if began { again = true; break; }
                }
                late = sign.is_some();
                let _ = child.kill();
                let code = child.wait().ok().and_then(|s| s.code());
                (if silent { Some(255) } else { code }, stderr.read(), again)
            }
        };
        if again { continue; }
        for root in &asked {
            let before = seen.get_mut(root).expect("asked");
            let mut now = before.clone();
            ended(&mut now, None, code, &stderr, &m.at().to_string());
            // said again though it was away before: when it was last seen is said with it
            if !tell(root, before, now) || !say(root, before) { return; }
        }
        owed.clear();
        // (the connection it was on ended: the machine asked whether it is still there, not told by that; asking lets go
        // of a dead one, which the next would share)
        if code == Some(255) { let _ = hosts::ask_now(&m.name, &m.ssh); }
        let _ = woken.try_recv();
        if late || roots.lock().unwrap().0 != said { continue; }
        if let Err(RecvTimeoutError::Disconnected) = woken.recv_timeout(wait) { return; }
        wait = (wait * 2).min(Duration::from_secs(60));
    }
}

/// Whether a line read at `at` can answer what was asked last, and whether it is the sign waited for: one that came
/// before it was asked for says nothing of the connection now.
fn signed(sign: &mut Option<std::time::Instant>, at: std::time::Instant) -> (bool, bool) {
    let answers = sign.is_none_or(|asked| at > asked);
    (answers, answers && sign.take().is_some())
}

#[test]
fn a_line_from_before_a_sign_was_asked_for_is_none() {
    let asked = std::time::Instant::now();
    let (before, after) = (asked - std::time::Duration::from_millis(1), asked + std::time::Duration::from_millis(1));
    let mut sign = Some(asked);
    assert_eq!(signed(&mut sign, before), (false, false));
    assert_eq!(sign, Some(asked), "still waited for");
    assert_eq!(signed(&mut sign, after), (true, true));
    assert_eq!(signed(&mut sign, after), (true, false));
}

/// A machine by what it said of one project in its turn, after the project's number.
fn said_in_turn(m: &mut places::Machine, said: &str) {
    let (code, json) = said.split_once(' ').unwrap_or((said, ""));
    match (code, snapshot(json)) {
        ("0", Ok(ws)) => heard(m, ws),
        ("-", _) => heard(m, Vec::new()),
        (code, _) => {
            heard(m, Vec::new());
            m.detail = if code == "127" { "mallee is not installed there" } else { "its mallee did not say its worktrees: update it" }.into();
        }
    }
}

/// The first line of a machine's stream: its version, or why it is not one this mallee reads.
pub(crate) fn version(line: &str) -> Result<(), String> {
    match serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| v["connect"].as_u64()) {
        Some(CONNECT) => Ok(()),
        Some(n) => Err(format!("its mallee speaks connect v{n}, this one v{CONNECT}: update the older one")),
        None => Err("its mallee said nothing mallee reads".into()),
    }
}

/// A line after it: the worktrees there.
fn snapshot(line: &str) -> Result<Vec<places::Worktree>, String> {
    serde_json::from_str(line).map_err(|_| "its mallee said nothing mallee reads".to_string())
}

/// What a machine that answered has to say of a project it does not have.
pub const NOT_THERE: &str = "this repository is not there";

/// A machine as it said its worktrees, now.
fn heard(m: &mut places::Machine, ws: Vec<places::Worktree>) {
    m.answers = Some(true);
    m.detail = if ws.is_empty() { NOT_THERE.into() } else { String::new() };
    m.worktrees = ws.into_iter().map(|w| places::Worktree { machine: m.name.clone(), ..w }).collect();
    m.last_seen = Some(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs());
}

/// A machine as its stream left it when it ended: why (a line it said that mallee does not read, else
/// its exit and what it said on stderr, `at` the machine). Not reached, or its stream ended, it is away,
/// kept as it was last seen; reached and answered that it cannot (no mallee, too old), it says so.
fn ended(m: &mut places::Machine, refused: Option<&str>, code: Option<i32>, stderr: &str, at: &str) {
    let older = stderr.contains("unknown argument");
    m.detail = why_ended(refused, code, stderr, at);
    m.answers = match code {
        // it answered that it cannot: nothing of what it said before holds
        _ if refused.is_some() || older || code == Some(127) => { m.worktrees.clear(); Some(true) }
        Some(255) => Some(false),
        _ if m.last_seen.is_some() => Some(false),
        c => c.map(|_| true),
    };
}

pub(crate) const OLDER: &str = "its mallee is older: update it to connect";

/// Why a machine's stream ended, in words.
pub(crate) fn why_ended(refused: Option<&str>, code: Option<i32>, stderr: &str, at: &str) -> String {
    let first = mallee_machines::run::first_line(stderr.trim());
    match (refused, code) {
        (Some(why), _) => why.into(),
        (_, Some(127)) => "mallee is not installed there".into(),
        _ if stderr.contains("unknown argument") => OLDER.into(),
        _ if first.is_empty() => "its stream ended".into(),
        _ => format!("{at}: {first}"),
    }
}

/// The shell line that runs mallee with these words on another machine (where its PATH may not have
/// it yet).
pub(crate) fn mallee_line(words: &[&str]) -> String {
    let words: Vec<String> = words.iter().map(|w| tmux::quote(w)).collect();
    format!("{}; exec mallee {}", hosts::PATH, words.join(" "))
}

/// mallee run on a machine with these words: what it said, or its exit code and why not.
fn mallee_on(m: &mallee_machines::machines::Machine, words: &[&str]) -> Result<String, (i32, String)> {
    if m.ssh.is_empty() || m.ssh.starts_with('-') { return Err((1, "invalid SSH target".into())); }
    hosts::request_checked(m, &mallee_line(words)).map_err(|(e, started)| {
        // only an exit code of the line's own says how it ended: cut off (255 is ssh's), it may have done it, offline or not
        let ended = matches!(&e, mallee_machines::Error::Failed(mallee_machines::Failure { code: Some(c), .. }) if *c != 255);
        let why = hosts::why_offline(m, &e).unwrap_or_else(|| match &e {
            mallee_machines::Error::TooLong(t) if *t == hosts::WITHIN => format!("{} is slow to answer.", m.name),
            _ => e.to_string(),
        });
        (e.exit_code(), if started && !ended { format!("{why} What was sent {} there.", hosts::MAYBE_SENT) } else { why })
    })
}

/// What another machine's mallee does to this repository's worktree there (`<worktree>@<machine>`):
/// `mallee worktree <verb> <dir> <worktree> <more…>` run there, mallee to mallee. What it said, or why not.
pub fn ask(target: &str, root: &str, verb: &str, more: &[&str]) -> Result<String, String> {
    // (a folder's name may have one of its own, a machine's never)
    let (wt, name) = target.rsplit_once('@').ok_or(format!("{target} is not on another machine"))?;
    let m = hosts::target(name)?;
    let dir = hosts::folder(root, &m.name)?;
    hosts::verify(root, name, &dir)?;
    let mut words = vec!["worktree", verb, &dir, wt];
    words.extend(more);
    mallee_on(&m, &words).map_err(|(code, e)| why_not(name, code, &e))
}

/// A branch taken to a machine, mallee to mallee: `commit` pushed as that branch to the repository's
/// checkout there (made when there is none), and a worktree made there on it. Nothing here changes.
/// The machine's ssh target, the worktree's path and name there.
pub fn take_to(root: &str, commit: &str, branch: &str, machine: &str) -> Result<(String, String, String), String> {
    let m = hosts::target(machine)?;
    let dir = hosts::folder(root, &m.name)?;
    hosts::ensure(root, &m, &dir)?;
    hosts::push(root, &m, &dir, commit, &format!("refs/heads/{branch}")).map_err(|e| format!("{branch} could not go to {machine}: {e}"))?;
    let path = mallee_on(&m, &["worktree", "new", &dir, branch]).map_err(|(code, e)| why_not(machine, code, &e))?.trim().to_string();
    let name = path.rsplit('/').next().unwrap_or(branch).to_string();
    Ok((m.ssh, path, name))
}

/// A worktree made on a machine by its mallee (`mallee worktree new`, mallee to mallee), with `more` after
/// the branch (from, --with, --say): its folder there.
pub fn ask_new(root: &str, machine: &str, branch: &str, more: &[&str]) -> Result<String, String> {
    let m = hosts::target(machine)?;
    let dir = hosts::folder(root, &m.name)?;
    hosts::verify(root, machine, &dir)?;
    let mut words = vec!["worktree", "new", &dir, branch];
    words.extend(more);
    mallee_on(&m, &words).map(|p| p.trim().to_string()).map_err(|(code, e)| why_not(machine, code, &e))
}

/// Create a new worktree locally or on a remote machine, returning its folder path.
pub fn create_worktree(spec: &crate::branch::WorktreeSpec) -> Result<String, String> {
    let branch = spec.branch.trim();
    if branch.is_empty() {
        return Err("Enter a branch name".into());
    }
    // both are words among flags, for the mallee there too
    mallee_branches::check_branch(branch)?;
    if let Some(from) = spec.from.as_deref().filter(|f| f.starts_with('-')) { return Err(format!("{from} is not a branch")); }
    let mut words = vec!["new".into(), spec.checkout.clone(), branch.to_string()];
    if let Some(from) = spec.from.as_deref().filter(|s| !s.is_empty()) {
        words.push(from.to_string());
    }
    if spec.machine.is_some()
        && let Some(prefix) = spec.prefix.as_deref().filter(|s| !s.is_empty())
    {
        words.push(format!("--prefix={prefix}"));
    }
    if let Some(with) = spec.with.as_deref().filter(|s| !s.is_empty()) {
        words.extend(["--with".into(), with.to_string(), "--say".into(), spec.say.trim().into()]);
    }
    match spec.machine.as_deref().filter(|m| !m.is_empty()) {
        None => run(&words),
        Some(machine) => {
            let more: Vec<&str> = words[3..].iter().map(String::as_str).collect();
            ask_new(&words[1], machine, &words[2], &more)
        }
    }
}

/// Why another machine's mallee did not do it, as said here.
fn why_not(machine: &str, code: i32, e: &str) -> String {
    match code {
        127 => format!("mallee is not installed on {machine}"),
        _ if e.contains("unknown argument") => format!("{machine}'s mallee is older: it has no mallee worktree"),
        _ => e.to_string(),
    }
}

/// An agent's screen, as another machine's mallee says it (`mallee worktree read`).
#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
pub struct Screen {
    pub agent: String,
    pub screen: String,
}

/// The checkout name must work in tmux and in name@machine. Leave the Git branch intact.
pub fn worktree_name(branch: &str) -> String {
    branch.trim().replace(['/', ' ', '.', '@'], "-")
}

fn valid_label(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= 64 && !s.chars().any(char::is_control)
}

/// `mallee worktree <read|answer|tell|preview|remove|attach|new> <dir> <worktree> [<n> | <words…> | <from>]`: what another
/// machine's mallee asks of a worktree here. read says its agent's screen (JSON); answer presses an
/// option's number in what it asks; tell says words to it; remove takes the worktree away as
/// /remove does; attach is this terminal on its session; new makes it, on that branch. What was done, said.
pub fn run(args: &[String]) -> Result<String, String> {
    const RENAME: &str = "mallee worktree rename [<worktree>] <display-name|--clear>";
    const NEW: &str = "mallee worktree new [<dir>] <branch> [--from <base>] [--with <agent|shell> [--say <task>]]";
    const PREFIX: &str = "mallee worktree prefix [<prefix> | --clear]   e.g. team/ for new branches in this project";
    const USAGE: &str = "mallee worktree <read|answer|tell|preview|remove|attach> <dir> <worktree> [<n> | <words…>]";
    if args.is_empty() || matches!(args, [flag] if flag == "--help" || flag == "-h") {
        let places = crate::session::config_file("places.toml");
        return Ok(format!("{NEW}\n{RENAME} (keeps folder and branch)\n{PREFIX}\nmallee worktrees [--json] [<dir>]\n{USAGE}\n\nIn Mallee, press Ctrl+Z then N to create a worktree or Ctrl+Z then W to browse.\nFor new folders, edit {} and add names to the list, e.g. names = [\"sydney\", \"perth\", \"canberra\"]. Use letters, digits, - or _. First available wins. Set names = [] for branch names.", places.display()));
    }
    if let [verb, rest @ ..] = args && verb == "rename" {
        use std::{io::Write, path::Path};
        let (target, label) = match rest {
            [label] if label == "--help" || label == "-h" => return Ok(RENAME.into()),
            [label] => (".", label.trim()),
            [target, label] => (target.as_str(), label.trim()),
            _ => return Err(RENAME.into()),
        };
        // an app is in no folder of the project: a full path says which
        let at = if target.starts_with('/') { target } else { "." };
        let tree = mallee_branches::Repo::open(Path::new(at))?.resolve(target)?;
        let path = tree.git_dir.join("mallee-label");
        if label == "--clear" {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => return Ok(format!("Restored {}", tree.name)),
            }
        }
        if !valid_label(label) { return Err("Use 1–64 characters on one line".into()); }
        let mut tmp = tempfile::NamedTempFile::new_in(tree.git_dir).map_err(|e| e.to_string())?;
        tmp.write_all(label.as_bytes()).map_err(|e| e.to_string())?;
        tmp.persist(path).map_err(|e| e.to_string())?;
        return Ok(format!("{} now displays as {label} · folder and branch unchanged", tree.name));
    }
    if let [verb, rest @ ..] = args && verb == "prefix" {
        let dir = std::path::Path::new(".");
        let prefix = match rest {
            [] => return Ok(mallee_branches::Repo::open(dir)?.config.prefix.unwrap_or_default()),
            [arg] if arg == "--help" || arg == "-h" => return Ok(PREFIX.into()),
            [arg] if arg == "--clear" => "",
            [arg] if !arg.is_empty() => arg,
            _ => return Err(PREFIX.into()),
        };
        crate::branch::set_prefix(dir, prefix)?;
        return Ok(if prefix.is_empty() { "Branch prefix cleared".into() } else { format!("New branches use {prefix}") });
    }
    if let [verb, rest @ ..] = args && verb == "new" {
        use clap::Parser;
        #[derive(Parser)]
        #[command(bin_name = "mallee worktree new", about = "Create a sibling checkout and print its path.", override_usage = NEW)]
        struct New {
            #[arg(value_name = "BRANCH")]
            first: String,
            // Older clients send <dir> <branch> [<base>].
            #[arg(hide = true)]
            branch: Option<String>,
            #[arg(hide = true, conflicts_with = "from")]
            base: Option<String>,
            /// Start a new branch at this commit, branch or tag
            #[arg(long)]
            from: Option<String>,
            // Use the initiating project's prefix without changing the other machine's settings.
            #[arg(long, hide = true)]
            prefix: Option<String>,
            /// Start an agent or shell in a tmux session
            #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(crate::agents::AGENTS.iter().copied().chain(["shell"])))]
            with: Option<String>,
            /// First task for an agent, or command for a shell
            #[arg(long, requires = "with", allow_hyphen_values = true)]
            say: Option<String>,
        }
        let new = match New::try_parse_from(std::iter::once(verb).chain(rest)) {
            Ok(parsed) => parsed,
            Err(e) if e.kind() == clap::error::ErrorKind::DisplayHelp => return Ok(e.to_string()),
            Err(e) => return Err(e.to_string()),
        };
        let (dir, branch) = match new.branch {
            Some(branch) => (home_dir(&new.first), branch),
            None => (".".into(), new.first),
        };
        let from = new.from.or(new.base);
        let mut repo = mallee_branches::Repo::open(std::path::Path::new(&dir))?;
        if let Some(prefix) = new.prefix {
            crate::branch::validate(&prefix)?;
            repo.config.prefix = Some(prefix);
        }
        if let Some(agent) = new.with.as_deref()
            && agent != "shell" && !crate::agents::found(agent)?
        {
            return Err(format!("{agent} is not installed here"));
        }
        let trees = repo.worktrees()?;
        let target = if repo.config.prefix.is_some() { crate::branch::Names::load(&repo)?.worktree(&branch) } else { branch.clone() };
        if let Some(w) = trees.iter().find(|w| w.branch.as_deref() == Some(&target)) {
            let Some(with) = new.with else { return Err(format!("Already checked out as {} · choose an agent to start one in it", w.name)) };
            // the worktree there is used as it is, if nothing runs in it yet
            let path = w.path.to_string_lossy().into_owned();
            if !windows(&path, &mux::all_panes()).is_empty() || tmux::run(&["has-session", "-t", &format!("={}", tmux::session(&path))]).is_ok() {
                return Err(format!("Already checked out as {}, and in use", w.name));
            }
            start_in(&path, &with, new.say.as_deref().unwrap_or_default())?;
            return Ok(path);
        }
        // Supply the displayed default without overriding a matching local or origin branch.
        if from.is_none() && repo.config.base.is_none() {
            let base = repo.base();
            repo.config.base = (!base.is_empty()).then_some(base);
        }
        let name = crate::branch::next_place(&repo)?.unwrap_or_else(|| worktree_name(&branch));
        let made = repo.create(&branch, from.as_deref(), Some(&name))?;
        if trees.iter().any(|w| w.path == made.path) {
            return Err(format!("Already checked out as {}", made.name));
        }
        let path = made.path.to_string_lossy().into_owned();
        if let Some(with) = new.with {
            start_in(&path, &with, new.say.as_deref().unwrap_or_default())?;
        }
        return Ok(path);
    }
    let [verb, dir, name, more @ ..] = args else { return Err(USAGE.into()) };
    let dir = home_dir(dir);
    if verb == "preview" {
        let p = crate::removal::preview(&dir, name)?;
        return match more {
            [] => Ok(crate::removal::describe(&p)),
            [arg] if arg == "--json" => serde_json::to_string(&p).map_err(|e| e.to_string()),
            _ => Err(USAGE.into()),
        };
    }
    if verb == "remove" {
        let (stamp, include) = match more {
            [] => (None, false),
            [arg, stamp] if arg == "--confirm" => (Some(stamp.as_str()), false),
            [arg, stamp, flag] if arg == "--confirm" && flag == "--include-ignored" => (Some(stamp.as_str()), true),
            _ => return Err("mallee worktree remove <dir> <worktree> [--confirm <stamp> [--include-ignored]]".into()),
        };
        return crate::removal::remove(&dir, name, stamp, include);
    }
    let w = worktrees(&dir).into_iter().find(|w| w.name == *name).ok_or(format!("no worktree called {name}"))?;
    let pane = || mux::panes(&w.path).into_iter().next().ok_or(format!("{name} has no agent here"));
    match verb.as_str() {
        // Use distinct verbs so an older Mallee never interprets this as "answer the first pane".
        "inbox-answer" | "inbox-open" | "inbox-tell" => {
            let [id, args @ ..] = more else { return Err(USAGE.into()) };
            let win = w.windows.iter().find(|win| win.pane == *id && !id.is_empty()).ok_or("The agent's terminal changed")?;
            match (verb.as_str(), args) {
                ("inbox-open", []) => {
                    use std::os::unix::process::CommandExt;
                    Err(format!("tmux: {}", tmux::agent_screen(id, false)?.exec()))
                }
                ("inbox-answer", [expected, n]) => {
                    use crate::asks;
                    let input = mux::input(id)?;
                    let n = n.parse().map_err(|_| "Choose a numbered option")?;
                    const CHANGED: &str = "The question changed. Refresh the inbox.";
                    let a = asks::on_pane(id, &win.agent, &mux::capture(id)).filter(|a| asks::quick_choice(a, &win.agent, n)).ok_or(CHANGED)?;
                    // an older Mallee gave out ids that a second question in the same words shares
                    let prompt = asks::pane_prompt(id, &win.agent, &a).ok_or("Cannot verify this question. Answer it in Terminal.")?;
                    if asks::exact_id(&prompt, &a) != *expected { return Err(CHANGED.into()); }
                    asks::reply_locked(input, id, &win.agent, &a, &asks::Reply::Choices(vec![n]), Some(&prompt), None)?;
                    Ok(format!("Answered {} in {name}", win.agent))
                }
                ("inbox-tell", [agent, words]) if *agent == win.agent => {
                    mux::say(id, agent, words).map(|_| format!("told {agent} in {name}"))
                }
                // (a mallee before this refuses a word more, and types nothing)
                ("inbox-tell", [agent, words, conversation]) if *agent == win.agent => {
                    mux::say_in(id, agent, conversation, words, false).map(|_| format!("told {agent} in {name}"))
                }
                // (and one before this, one more: it doesn't know that a Stop holds what waited)
                ("inbox-tell", [agent, words, conversation, waited]) if *agent == win.agent && waited == "waited" => {
                    mux::say_in(id, agent, conversation, words, true).map(|_| format!("told {agent} in {name}"))
                }
                _ => Err(USAGE.into()),
            }
        }
        "read" => {
            let p = pane()?;
            serde_json::to_string(&Screen { screen: mux::capture(&p.id), agent: p.agent }).map_err(|e| e.to_string())
        }
        "answer" => {
            let n = more.first().and_then(|n| n.parse().ok()).ok_or(USAGE)?;
            let p = pane()?;
            crate::asks::answer(&p.id, &p.agent, n).map(|_| format!("answered {n} in {name}"))
        }
        "tell" => {
            let p = pane()?;
            mux::say(&p.id, &p.agent, &more.join(" ")).map(|_| format!("told {} in {name}", p.agent))
        }
        "attach" => {
            use std::os::unix::process::CommandExt;
            let s = session(&w.path).ok_or(format!("{name} has no session and none could be begun"))?;
            Err(format!("tmux: {}", tmux::attach_command(&s).exec()))
        }
        _ => Err(USAGE.into()),
    }
}

/// A worktree's session begun (it has none yet) running mallee on `with` (an agent), told `say` once open;
/// or, for "shell", a shell, `say` run in it first. The session's name.
pub fn start_in(path: &str, with: &str, say: &str) -> Result<String, String> {
    let name = tmux::session(path);
    let line = match with {
        "shell" if say.trim().is_empty() => String::new(),
        "shell" => format!("{say}\nexec \"${{SHELL:-sh}}\" -l"),
        agent => {
            let exe = crate::executable().map_err(|e| format!("{path} made, but cannot locate mallee: {e}"))?;
            let mut l = format!("{} {}", tmux::quote(&exe.to_string_lossy()), tmux::quote(agent));
            if !say.trim().is_empty() {
                l += &format!(" --say {}", tmux::quote(say));
            }
            // mallee failing to start says why there, not a session gone without a word
            l + "; s=$?; [ $s = 0 ] || { echo; echo \"mallee ended ($s) · ⏎ closes this\"; read -r _; }"
        }
    };
    let mut args = vec!["new-session", "-d", "-s", &name, "-c", path];
    if !line.is_empty() {
        args.push(&line);
    }
    tmux::run(&args).map(|_| name.clone()).map_err(|e| format!("{path} made, but its session did not begin: {e}"))
}

/// A folder another machine's mallee gave as `~/…`: under this home.
pub fn home_dir(dir: &str) -> String {
    match dir.strip_prefix('~') {
        Some(rest) => format!("{}{rest}", std::env::var("HOME").unwrap_or_default()),
        None => dir.to_string(),
    }
}

/// `mallee go <worktree>@<machine>`, alone: this terminal on that worktree's session there, through
/// the mallee installed there (`mallee worktree attach`), over the machine's protocol with a terminal.
pub fn go(target: &str) -> Result<(), String> {
    go_to_pane(target, None)
}

pub fn go_to_pane(target: &str, pane: Option<&str>) -> Result<(), String> {
    let (wt, name) = target.rsplit_once('@').ok_or("mallee go <worktree>@<machine>")?;
    let m = hosts::target(name)?;
    let root = crate::sub::root()?;
    let dir = hosts::folder(&root, &m.name)?;
    hosts::verify(&root, name, &dir)?;
    let mut argv = m.at().prefix();
    if argv.is_empty() {
        return Err(format!("{name} is this computer"));
    }
    argv.insert(1, "-t".into());
    argv.push(match pane {
        Some(id) => mallee_line(&["worktree", "inbox-open", &dir, wt, id]),
        None => mallee_line(&["worktree", "attach", &dir, wt]),
    });
    use std::os::unix::process::CommandExt;
    Err(format!("{}: {}", argv[0], std::process::Command::new(&argv[0]).args(&argv[1..]).exec()))
}

/// A machine as its mallee answered: its worktrees, or why there are none (its mallee is not
/// installed, or too old to answer, or the machine did not answer).
fn machine(name: &str, ssh: &str, said: Result<String, mallee_machines::Error>) -> places::Machine {
    use mallee_machines::{Error, Failure};
    let mut m = places::Machine { name: name.into(), ssh: ssh.into(), answers: Some(true), ..Default::default() };
    match said {
        Ok(out) => match serde_json::from_str::<Vec<places::Worktree>>(&out) {
            Ok(ws) if ws.is_empty() => m.detail = NOT_THERE.into(),
            Ok(ws) => m.worktrees = ws.into_iter().map(|w| places::Worktree { machine: name.into(), ..w }).collect(),
            Err(_) => m.detail = "its mallee said nothing mallee reads".into(),
        },
        Err(e) => {
            // A remote command error is still a reply. A local launch failure is not a probe.
            m.answers = match &e {
                Error::Halted | Error::Failed(Failure { code: None, .. }) => None,
                Error::TooLong(_) | Error::Failed(Failure { code: Some(255), .. }) => Some(false),
                _ => Some(true),
            };
            m.detail = match e.exit_code() {
                127 => "mallee is not installed there".into(),
                _ if m.answers == Some(true) && e.to_string().contains("unknown argument") => "its mallee is older: it has no mallee worktrees".into(),
                _ => e.to_string(),
            };
        }
    }
    m
}

/// What finished and was not looked at yet in a repository's worktrees (their dashboard targets),
/// as mallee alone keeps it across restarts: `<root>\t<target>` a line in `file` (`unread` in its
/// config folder), every repository's in one.
pub fn unread(file: &std::path::Path, root: &str) -> std::collections::HashSet<String> {
    std::fs::read_to_string(file).unwrap_or_default().lines().filter_map(|l| l.split_once('\t')).filter(|(r, _)| *r == root).map(|(_, t)| t.to_string()).collect()
}

/// A repository's unread changed as it is on disk now, and what it became: another mallee may have changed it since it was
/// read. The others' stay as they were.
pub fn change_unread(file: &std::path::Path, root: &str, change: impl FnOnce(&mut std::collections::HashSet<String>)) -> std::collections::HashSet<String> {
    let _turn = crate::files::turn(file);
    let mut now = unread(file, root);
    let before = now.clone();
    change(&mut now);
    if now == before { return now; }
    let was = std::fs::read_to_string(file).unwrap_or_default();
    let mut lines: Vec<String> = was.lines().filter(|l| l.split_once('\t').is_some_and(|(r, _)| r != root)).map(String::from).collect();
    let mut mine: Vec<&String> = now.iter().collect();
    mine.sort();
    lines.extend(mine.into_iter().map(|t| format!("{root}\t{t}")));
    let _ = crate::files::write(file, &lines.iter().map(|l| format!("{l}\n")).collect::<String>());
    now
}

/// What said that a thread was unread, taken away (`Sources::unread_of`): from its pane, or off the file.
pub fn keep_read(file: &std::path::Path, lines: Vec<(String, String)>) {
    for (root, target) in lines {
        if root.is_empty() { crate::acts::read(&target); } else { change_unread(file, &root, |all| { all.remove(&target); }); }
    }
}

#[test]
fn threads_read_at_once_all_come_off_the_unread_file() {
    let file = std::env::temp_dir().join(format!("mallee-unread-many-{}", std::process::id()));
    let targets: Vec<String> = (0..64).map(|i| format!("local:/shop#%{i}")).collect();
    change_unread(&file, "/shop", |all| all.extend(targets.iter().cloned()));
    let start = std::sync::Barrier::new(targets.len());
    std::thread::scope(|s| {
        for t in &targets {
            s.spawn(|| {
                start.wait();
                keep_read(&file, vec![("/shop".into(), t.clone())]);
            });
        }
    });
    assert!(unread(&file, "/shop").is_empty());
    std::fs::remove_file(&file).unwrap();
}

/// The projects mallee has been opened in, alone (folders, a repository's by its main checkout), the
/// last opened first: kept one to a line in `file` (mallee's own, `projects` in its config folder).
/// Those whose folder is gone are left out.
pub fn projects(file: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(file).unwrap_or_default().lines().filter(|p| !p.is_empty() && std::path::Path::new(p).is_dir()).map(String::from).collect()
}

/// The projects an app started from a launcher shows: the folder it started in when that is a project
/// (a launcher starts it in / or the home folder, which are not), then those mallee was opened in; with
/// none of those, the projects agents have worked in (`found`, the latest first), so a machine where
/// mallee only ever ran agents still shows them. The home folder is one only where mallee was opened in it.
pub fn app_projects(cwd: &std::path::Path, saved: Vec<String>, home: &std::path::Path, found: impl FnOnce() -> Vec<String>) -> Vec<String> {
    // by either path: one of them can go through a link
    let at = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let (home, known) = (at(home), saved.clone());
    let real = |p: &String| !p.is_empty() && p != "/" && (known.contains(p) || at(std::path::Path::new(p)) != home);
    let mut roots: Vec<String> = Vec::new();
    for root in std::iter::once(project(cwd)).chain(saved) {
        if real(&root) && !roots.contains(&root) {
            roots.push(root);
        }
    }
    if roots.is_empty() {
        for root in found().iter().map(std::path::Path::new).filter(|p| p.is_dir()).map(project) {
            if real(&root) && !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    roots
}

/// The repository's main checkout, or the folder itself outside Git.
pub fn project(path: &std::path::Path) -> String {
    mallee_branches::Repo::open(path).map_or_else(|_| path.to_path_buf(), |r| r.root).to_string_lossy().into_owned()
}

/// mallee opened in `dir`: its project (the repository's main checkout, else the folder) put first
/// in the list. Which project that is, said.
pub fn opened(file: &std::path::Path, dir: &str) -> String {
    let project = project(std::path::Path::new(dir));
    let put_first = || {
        let _turn = crate::files::turn(file)?;
        let was = crate::files::read(file)?;
        // One whose folder is not there now stays: its disk may only be away.
        let rest = was.lines().filter(|p| !p.is_empty() && *p != project);
        let all: String = std::iter::once(project.as_str()).chain(rest).map(|p| format!("{p}\n")).collect();
        crate::files::write(file, &all)
    };
    let _: Result<(), String> = put_first();
    project
}

#[cfg(test)]
mod tests {
    use super::*;

    /// claude asks the same question again and again, on a tmux that doesn't count what a pane draws (3.4, 3.7b).
    #[test]
    fn an_inbox_answer_never_goes_to_the_same_words_asked_again() {
        use crate::asks;
        use serde_json::json;
        use std::{os::unix::fs::PermissionsExt, time::Duration};
        let Some(dir) = std::env::var_os("MALLEE_TEST_AGAIN").map(std::path::PathBuf::from) else {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().canonicalize().unwrap();
            let real = std::process::Command::new("sh").args(["-c", "command -v tmux"]).output().unwrap().stdout;
            // the counter taken out of what is asked, and no client kept, which would ask past this
            std::fs::write(dir.join("tmux"), format!("#!/bin/sh\nfor a do\n  shift\n  [ \"$a\" = -C ] && exit 1\n  set -- \"$@\" \"${{a%'#{{pane_output_generation}}'}}\"\ndone\nexec '{}' \"$@\"\n", String::from_utf8(real).unwrap().trim())).unwrap();
            std::fs::set_permissions(dir.join("tmux"), std::fs::Permissions::from_mode(0o700)).unwrap();
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env("MALLEE_TEST_AGAIN", &dir).env("HOME", &dir).env("XDG_CONFIG_HOME", dir.join("config")).env("MALLEE_MUX_TMUX_SOCKET", dir.join("mux"))
                .env("PATH", format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()))
                .env_remove("TMUX").env_remove("TMUX_PANE").env_remove("MALLEE_MUX").current_dir(&dir).output().unwrap();
            let _ = std::process::Command::new("tmux").arg("-S").arg(dir.join("mux")).arg("kill-server").output();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        };
        let repo = dir.join("shop");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-qb", "main"]).unwrap();
        git(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "one"]).unwrap();
        // each key it is sent is written down and takes its box away; the next, in the same words, comes once `next` is there
        let agent = r#"cd "$HOME"; stty raw -echo; while :; do
            printf '\033[2J\033[HWhich tests?\r\n❯ 1. Basic\r\n  2. All\r\nEnter to select · ↑/↓ to navigate · Esc to cancel\r\n'
            dd bs=1 count=1 2>/dev/null >> typed; printf '\033[2J\033[Hgone\r\n'
            until rm next 2>/dev/null; do sleep .02; done; done"#;
        let (root, home) = (repo.to_str().unwrap(), &dir);
        let id = &tmux::run(&["new-session", "-d", "-x", "100", "-y", "20", "-P", "-F", "#{pane_id}", "-n", "claude", "-c", root, agent]).unwrap().trim().to_string();
        for (k, v) in [("agent", "claude"), ("worktree", root), ("parent", "%99"), ("name", "tests")] { mux::tag(id, k, v); }
        let until = |words: &str| {
            for _ in 0..500 {
                if mux::capture(id).contains(words) { return; }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("never showed {words}: {}", mux::capture(id));
        };
        let typed = || std::fs::read_to_string(home.join("typed")).unwrap_or_default();
        // answered by hand, and asked again in the same words
        let again = |request: &str| {
            tmux::run(&["send-keys", "-t", id, "x"]).unwrap();
            until("gone");
            if !request.is_empty() { for (k, v) in [("permission", request), ("state", "asks")] { mux::tag(id, k, v); } }
            std::fs::write(home.join("next"), "").unwrap();
            until("Esc to cancel");
        };
        let told = || {
            let mut win = places::Window { pane: id.clone(), agent: "claude".into(), ..Default::default() };
            crate::session::InboxPreview::read(&mut win);
            serde_json::to_value(win.inbox).unwrap()
        };
        let sub_answer = |ask: &str| crate::sub::run(&["answer", "tests", "--ask", ask, "1"].map(String::from));
        let sub_id = || {
            let a = asks::on_pane(id, "claude", &mux::capture(id)).unwrap();
            asks::shown_id(id, "claude", &a, None)
        };
        let answer = |prompt: &str| run(&["inbox-answer", root, "shop", id, prompt, "1"].map(String::from));

        until("Esc to cancel");
        // the id an older Mallee gave out
        let a = asks::on_pane(id, "claude", &mux::capture(id)).unwrap();
        let first = asks::exact_id(a.prompt.as_ref().unwrap(), &a);
        again("");
        let said = answer(&first);
        assert_eq!(typed(), "x", "a question nobody has seen was answered: {said:?}");
        assert!(said.unwrap_err().contains("Answer it in Terminal"));
        let now = told();
        // nor through `mallee sub answer`, which gives out no id for it
        assert_eq!(sub_id(), None);
        assert!(sub_answer("0a1b2c3d").unwrap_err().contains("in its own terminal"));
        assert_eq!(typed(), "x");
        assert!(now["question"] == "Which tests?" && now["prompt"].is_null() && now["options"] == json!([]), "{now}");

        // with an id of its hook's own, only the one that was read is answered
        again("one");
        let (first, first_sub) = (told()["prompt"].as_str().unwrap().to_string(), sub_id().unwrap());
        again("two");
        assert!(answer(&first).unwrap_err().contains("changed"));
        assert!(sub_answer(&first_sub).unwrap_err().contains("changed"));
        assert_eq!(typed(), "xxx");
        let now = told();
        assert_eq!(now["options"], json!(["Basic", "All"]));
        answer(now["prompt"].as_str().unwrap()).unwrap();
        assert_eq!(typed(), "xxx1");
        until("gone");
        mux::tag(id, "permission", "three");
        std::fs::write(home.join("next"), "").unwrap();
        until("Esc to cancel");
        sub_answer(&sub_id().unwrap()).unwrap();
        assert_eq!(typed(), "xxx11");
    }

    #[test]
    fn a_branch_without_a_base_has_no_branch_changes() {
        let dir = tempfile::tempdir().unwrap();
        let (root, fix) = (dir.path().join("r"), dir.path().join("fix"));
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "-qb", "trunk"]).unwrap();
        git(&root, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "one"]).unwrap();
        git(&root, &["worktree", "add", "-qb", "fix", fix.to_str().unwrap()]).unwrap();
        let status = checkout_status(root.to_str().unwrap(), fix.to_str().unwrap()).unwrap();
        assert_eq!((status.branch.as_str(), status.main), ("fix", false));
        assert_eq!(checkout_changes(&status), Ok(vec![]));
    }

    #[test]
    fn uncommitted_edits_count_staged_unstaged_and_untracked_files_on_main_too() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-qb", "main"]).unwrap();
        std::fs::write(root.join("kept.rs"), "a\nb\nc\n").unwrap();
        std::fs::write(root.join("gone.rs"), "x\ny\n").unwrap();
        std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
        git(root, &["add", "."]).unwrap();
        git(root, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "one"]).unwrap();
        assert_eq!(checkout_edits(root), Ok(vec![]));
        std::fs::write(root.join("kept.rs"), "a\nB\nc\nd\n").unwrap();
        std::fs::remove_file(root.join("gone.rs")).unwrap();
        std::fs::write(root.join("staged.rs"), "1\n").unwrap();
        git(root, &["add", "staged.rs"]).unwrap();
        std::fs::create_dir_all(root.join("new/deep")).unwrap();
        std::fs::write(root.join("new/deep/a.rs"), "1\n2\n3").unwrap();
        std::fs::write(root.join("new/logo.png"), b"\x89PNG\0\0\n\n").unwrap();
        std::fs::create_dir(root.join("target")).unwrap();
        std::fs::write(root.join("target/out"), "ignored\n").unwrap();
        let file = |path: &str, kind, added, deleted| ChangedFile { path: path.into(), kind, added, deleted };
        assert_eq!(checkout_edits(root).unwrap(), [
            file("gone.rs", Change::Deleted, 0, 2),
            file("kept.rs", Change::Modified, 2, 1),
            file("staged.rs", Change::Added, 1, 0),
            file("new/deep/a.rs", Change::Added, 3, 0),
            file("new/logo.png", Change::Added, 0, 0),
        ]);
    }

    #[test]
    fn untracked_edits_are_regular_files_only_and_counted_past_one_buffer() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-qb", "main"]).unwrap();
        git(root, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "one"]).unwrap();
        std::fs::create_dir(root.join("nested")).unwrap();
        git(&root.join("nested"), &["init", "-q"]).unwrap();
        std::fs::write(root.join("nested/a.rs"), "1\n").unwrap();
        // A NUL past git's first 8000 bytes leaves it text; its last line has no newline.
        std::fs::write(root.join("long.txt"), "line\n".repeat(5000) + "\0end").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("long.txt", root.join("link")).unwrap();
        assert_eq!(checkout_edits(root).unwrap(), [ChangedFile { path: "long.txt".into(), kind: Change::Added, added: 5001, deleted: 0 }]);
    }

    #[test]
    fn before_the_first_commit_every_file_is_an_uncommitted_addition() {
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("r");
        std::fs::create_dir(root).unwrap();
        git(root, &["init", "-qb", "main"]).unwrap();
        std::fs::write(root.join("staged.rs"), "1\n2\n").unwrap();
        git(root, &["add", "."]).unwrap();
        std::fs::write(root.join("new.rs"), "3\n").unwrap();
        let file = |path: &str, added| ChangedFile { path: path.into(), kind: Change::Added, added, deleted: 0 };
        assert_eq!(checkout_edits(root).unwrap(), [file("staged.rs", 2), file("new.rs", 1)]);
        let rows = |path: &str| uncommitted_diff(root, path).unwrap().into_iter().map(|r| (r.kind, r.old, r.new, r.text)).collect::<Vec<_>>();
        assert_eq!(rows("staged.rs"), [("add".into(), None, Some(1), "1".into()), ("add".into(), None, Some(2), "2".into())]);
        assert_eq!(rows("new.rs"), [("add".into(), None, Some(1), "3".into())]);
        // A linked worktree on a branch with no commit yet has edits and no branch changes.
        git(root, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "one"]).unwrap();
        let fix = &dir.path().join("fix");
        git(root, &["worktree", "add", "-qb", "fix", fix.to_str().unwrap()]).unwrap();
        git(fix, &["checkout", "-q", "--orphan", "fresh"]).unwrap();
        let status = checkout_status(root.to_str().unwrap(), fix.to_str().unwrap()).unwrap();
        assert_eq!(checkout_changes(&status), Ok(vec![]));
        assert_eq!(checkout_edits(fix).unwrap(), [file("staged.rs", 2)]);
    }

    #[test]
    fn a_file_untracked_but_kept_on_disk_is_one_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-qb", "main"]).unwrap();
        std::fs::write(root.join("a.rs"), "1\n2\n").unwrap();
        git(root, &["add", "."]).unwrap();
        git(root, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "one"]).unwrap();
        git(root, &["rm", "-q", "--cached", "a.rs"]).unwrap();
        assert_eq!(checkout_edits(root).unwrap(), [ChangedFile { path: "a.rs".into(), kind: Change::Deleted, added: 0, deleted: 2 }]);
        // The row opens the lines it counts.
        assert_eq!(uncommitted_diff(root, "a.rs").unwrap().iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), ["del", "del"]);
    }

    #[test]
    fn checkout_tree_expands_one_folder_at_a_time_and_searches_below_ignored_siblings() {
        use std::path::Path;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q"]).unwrap();
        for path in ["src/a.rs", "src/[new]/a b.rs", "src/generated/a.rs", "out/a", "new/nested/c.rs"] {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        std::fs::write(root.join(".gitignore"), "out/\ngenerated/\n").unwrap();
        std::fs::write(root.join("gone.rs"), "").unwrap();
        git(root, &["add", "src/a.rs", "gone.rs"]).unwrap();
        std::fs::remove_file(root.join("gone.rs")).unwrap();
        let children = |path: &str| checkout_children(root, Path::new(path)).unwrap();
        assert_eq!(children(""), [("new".into(), true), ("src".into(), true), (".gitignore".into(), false)]);
        assert_eq!(children("src"), [("src/[new]".into(), true), ("src/a.rs".into(), false)]);
        assert_eq!(children("src/[new]"), [("src/[new]/a b.rs".into(), false)]);
        assert_eq!(children("new"), [("new/nested".into(), true)]);
        let mut files = checkout_files(root).unwrap();
        files.sort();
        assert_eq!(files, [".gitignore", "new/nested/c.rs", "src/[new]/a b.rs", "src/a.rs"]);
        assert!(checkout_children(root, Path::new("../")).is_err());
    }

    #[test]
    fn a_worktrees_agents_are_its_sessions_and_its_subs() {
        let pane = |id: &str, session: &str, agent: &str, window: u64| mux::Pane { id: id.into(), session: session.into(), agent: agent.into(), window, ..Default::default() };
        let shop = tmux::session("/src/shop.bondi");
        // %2 is a sub of the main checkout's agent, with bondi as its own worktree
        let main = tmux::session("/src/shop");
        let panes = [pane("%1", &shop, "claude", 1), mux::Pane { worktree: "/src/shop.bondi/".into(), name: "save-tests".into(), ..pane("%2", &main, "codex", 2) }, pane("%3", &main, "pi", 3)];
        let w = windows("/src/shop.bondi", &panes);
        assert_eq!(w.iter().map(|w| (w.name.as_str(), w.index)).collect::<Vec<_>>(), [("claude", 1), ("save-tests", 2)]);
        assert_eq!((w[1].agent.as_str(), w[1].pane.as_str()), ("codex", "%2"));
        assert_eq!(windows("/src/shop", &panes).iter().map(|w| w.pane.as_str()).collect::<Vec<_>>(), ["%3"]);
        assert!(windows("/src/shop.manly", &panes).is_empty());
    }

    #[test]
    fn a_remote_sub_stays_with_its_local_ssh_pane() {
        let panes = [mux::Pane {
            session: tmux::session("/src/shop"), id: "%8".into(), agent: "claude".into(),
            name: "relay-tests".into(), worktree: "/src/shop.remote".into(), machine: "lab".into(), since: Some(123), ..Default::default()
        }];
        assert!(windows("/src/shop.remote", &panes).is_empty());
        let list = windows("/src/shop", &panes);
        assert_eq!((list[0].pane.as_str(), list[0].machine.as_str(), list[0].since), ("%8", "lab", Some(123)));
        assert_eq!((list[0].name.as_str(), list[0].label().as_str()), ("relay-tests", "relay-tests @lab"));
    }

    #[test]
    fn another_machines_mallee_answered_or_why_not() {
        let said = r#"[{"name": "bondi", "path": "/home/k/src/shop.bondi", "branch": "fix", "machine": "local", "windows": [{"index": 1, "name": "claude", "kind": "agent", "agent": "claude"}]}]"#;
        let m = machine("box", "me@box", Ok(said.into()));
        assert_eq!((m.answers, m.worktrees[0].name.as_str(), m.worktrees[0].machine.as_str(), m.worktrees[0].windows[0].agent.as_str()), (Some(true), "bondi", "box", "claude"));
        assert_eq!(machine("box", "", Ok("[]".into())).detail, "this repository is not there");
        // a long rest between two turns gives a sign every 5s, or it would count as silence (the clock is made to jump)
        let clock = std::env::temp_dir().join(format!("mallee-turns-{}", std::process::id()));
        let _ = std::fs::remove_file(&clock);
        let fakes = format!("date() {{ if [ -e '{0}' ]; then echo 20; else : >'{0}'; echo 0; fi; }}; sleep() {{ echo \"rest $1\"; [ $1 = 5 ] || exit; }}; ", clock.display());
        let out = std::process::Command::new("sh").args(["-c", &(fakes + &turns(&[("true".into(), "false".into())]))]).output().unwrap();
        let _ = std::fs::remove_file(&clock);
        // (signs while the project is read: as many as fit in before it, where `sleep` takes no time)
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_start_matches(".\n"), format!("0 -\n{}.\nrest 2\n", ".\nrest 5\n".repeat(4)));

        let failed = |code, why: &str| machine("box", "", Err(mallee_machines::Error::Failed(mallee_machines::Failure {
            at: mallee_machines::Where::Here, args: vec![], code, stderr: why.into(),
        })));
        assert_eq!(failed(Some(127), "mallee: not found").detail, "mallee is not installed there");
        assert_eq!(failed(Some(1), "unknown argument --json").detail, "its mallee is older: it has no mallee worktrees");
        assert_eq!(failed(Some(2), "no such checkout").answers, Some(true));
        assert_eq!(failed(None, "ssh missing").answers, None);
        assert_eq!(machine("box", "", Err(mallee_machines::Error::TooLong(std::time::Duration::from_secs(15)))).answers, Some(false));
        let gone = failed(Some(255), "box: ssh: connect to host box port 22: Connection refused");
        assert!(gone.answers == Some(false) && gone.detail.contains("Connection refused"));
    }

    #[test]
    fn a_machines_stream_says_its_version_then_its_worktrees_and_is_kept_when_it_ends() {
        assert_eq!(version("{\"connect\":1}\n"), Ok(()));
        assert_eq!(version(r#"{"connect":2}"#), Err("its mallee speaks connect v2, this one v1: update the older one".into()));
        assert!(version("[").is_err() && snapshot("nope").is_err());
        let mut m = places::Machine { name: "box".into(), ..Default::default() };
        heard(&mut m, snapshot(r#"[{"name":"bondi","path":"/h/shop.bondi","windows":[{"index":1,"pane":"%3","name":"claude","kind":"agent","agent":"claude","working":true}]}]"#).unwrap());
        assert_eq!((m.answers, m.worktrees[0].machine.as_str(), m.worktrees[0].windows[0].pane.as_str()), (Some(true), "box", "%3"));
        assert!(m.last_seen.is_some());
        // the connection drops: away, as it was last seen
        ended(&mut m, None, Some(255), "Connection reset\n", "box");
        assert_eq!((m.answers, m.worktrees.len(), m.detail.as_str()), (Some(false), 1, "box: Connection reset"));
        // its stream ends otherwise (killed there): away still
        ended(&mut m, None, None, "", "box");
        assert_eq!((m.answers, m.worktrees.len()), (Some(false), 1));
        // reached, and its mallee is gone or older, seen before or not: said, and nothing of before holds
        for seen in [m.clone(), places::Machine::default()] {
            let mut old = seen;
            ended(&mut old, None, Some(1), "mallee: unknown argument .", "box");
            assert_eq!((old.answers, old.detail.as_str(), old.worktrees.len()), (Some(true), "its mallee is older: update it to connect", 0));
            ended(&mut old, None, Some(127), "sh: mallee: not found", "box");
            assert_eq!((old.answers, old.detail.as_str()), (Some(true), "mallee is not installed there"));
        }
        // a version it does not read
        ended(&mut m, Some("its mallee speaks connect v2, this one v1: update the older one"), None, "", "box");
        assert_eq!((m.answers, m.worktrees.len()), (Some(true), 0));
    }

    #[test]
    fn checkout_rows_include_branch_and_local_edits_without_opening_a_review() {
        let dir = tempfile::tempdir().unwrap();
        let (main, root) = (&dir.path().join("main"), &dir.path().join("feature"));
        std::fs::create_dir(main).unwrap();
        let run = |args: &[&str]| git(root, args).unwrap();
        let commit = || run(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "test"]);
        git(main, &["init", "-q", "-b", "main"]).unwrap();
        std::fs::write(main.join(".mallee.toml"), "base = 'main'").unwrap();
        let path = "a[1].rs";
        std::fs::write(main.join(path), "old\n").unwrap();
        git(main, &["add", "."]).unwrap();
        git(main, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "test"]).unwrap();
        // A branch's own checkout; the main checkout compares with its HEAD.
        git(main, &["worktree", "add", "-qb", "feature", &root.to_string_lossy()]).unwrap();
        std::fs::write(root.join(path), "committed\n").unwrap();
        std::fs::write(root.join("a1.rs"), "different file\n").unwrap();
        run(&["add", "."]);
        commit();
        std::fs::write(root.join(path), "committed\nlocal\n").unwrap();
        let file = checkout_file(root, path).unwrap();
        assert_eq!((file[1].new, file[1].text.as_str()), (Some(2), "local"));
        let diff = checkout_diff(root, path).unwrap();
        assert_eq!(diff.iter().map(|r| (r.kind.as_str(), r.text.as_str())).collect::<Vec<_>>(),
            [("del", "old"), ("add", "committed"), ("add", "local")]);
        let edits = uncommitted_diff(root, path).unwrap();
        assert_eq!(edits.iter().filter(|r| r.kind != "context").map(|r| (r.kind.as_str(), r.text.as_str())).collect::<Vec<_>>(),
            [("add", "local")], "only what is not committed");
        let committed = committed_diff(root, path).unwrap();
        assert_eq!(committed.iter().map(|r| (r.kind.as_str(), r.text.as_str())).collect::<Vec<_>>(),
            [("del", "old"), ("add", "committed")], "only what the branch committed");
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/b.rs"), "new\n").unwrap();
        assert_eq!(checkout_diff(&root.join("sub"), "b.rs").unwrap().iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["new"]);
        std::fs::remove_file(root.join(path)).unwrap();
        assert_eq!(checkout_diff(root, path).unwrap(), diff[..1]);
        assert_eq!(committed_diff(root, path).unwrap(), committed, "deleting it since is not committed");
        assert!(!main.join(".git/mallee-review").exists());
    }

    #[test]
    fn the_main_checkout_diffs_against_its_own_head() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = |args: &[&str]| git(root, args).unwrap();
        let commit = || run(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "test"]);
        run(&["init", "-q", "-b", "main"]);
        std::fs::write(root.join(".mallee.toml"), "base = 'origin/main'").unwrap();
        std::fs::write(root.join("a.rs"), "one\n").unwrap();
        run(&["add", "."]);
        commit();
        std::fs::write(root.join("a.rs"), "two\n").unwrap();
        commit();
        std::fs::write(root.join("a.rs"), "three\n").unwrap();
        let diff = checkout_diff(root, "a.rs").unwrap();
        assert_eq!(diff.iter().map(|r| (r.kind.as_str(), r.text.as_str())).collect::<Vec<_>>(), [("del", "two"), ("add", "three")]);
    }

    #[test]
    fn binary_and_large_checkout_files_are_one_notice() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = |args: &[&str]| git(root, args).unwrap();
        let commit = || run(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "test"]);
        run(&["init", "-q", "-b", "main"]);
        std::fs::write(root.join(".mallee.toml"), "base = 'main'").unwrap();
        std::fs::write(root.join("logo.png"), b"\x89PNG\r\n\x00\x01\n").unwrap();
        run(&["add", "."]);
        commit();
        run(&["checkout", "-qb", "feature"]);
        std::fs::write(root.join("logo.png"), b"\x89PNG\r\n\x00\x02\n").unwrap();
        let binary = [Row::notice("binary: not shown")];
        assert_eq!(checkout_file(root, "logo.png").unwrap(), binary);
        assert_eq!(checkout_diff(root, "logo.png").unwrap(), binary);
        std::fs::write(root.join("big.log"), "line\n".repeat(1 << 20)).unwrap();
        let large = [Row::notice("too large to show: 5.0 MB")];
        assert_eq!(checkout_file(root, "big.log").unwrap(), large);
        assert_eq!(checkout_diff(root, "big.log").unwrap(), large);
        // Committed large, then deleted: measured as it was in git.
        run(&["add", "big.log"]);
        commit();
        run(&["checkout", "-qb", "after", "feature"]);
        std::fs::write(root.join(".mallee.toml"), "base = 'feature'").unwrap();
        std::fs::remove_file(root.join("big.log")).unwrap();
        assert_eq!(checkout_diff(root, "big.log").unwrap(), large);
    }

    #[test]
    fn an_app_started_from_a_launcher_shows_real_projects() {
        let dir = std::env::temp_dir().join(format!("mallee-app-projects-{}", std::process::id()));
        let (home, a, b) = (dir.join("home"), dir.join("a"), dir.join("b"));
        for d in [&home, &a, &b] {
            std::fs::create_dir_all(d).unwrap();
        }
        let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
        let none = || -> Vec<String> { panic!("agents' folders are read only when nothing else names a project") };
        // started in / or the home folder: those are not projects; the saved ones are
        assert_eq!(app_projects(std::path::Path::new("/"), vec![s(&a)], &home, none), vec![s(&a)]);
        assert_eq!(app_projects(&home, vec![s(&a)], &home, none), vec![s(&a)]);
        // started in a project: it comes first, once
        assert_eq!(app_projects(&b, vec![s(&a), s(&b)], &home, none), vec![s(&b), s(&a)]);
        // nothing saved: the folders agents worked in, those still there, never / or home
        let gone = s(&dir.join("gone"));
        assert_eq!(app_projects(std::path::Path::new("/"), vec![], &home, || vec![s(&b), gone, s(&home), "/".into(), s(&a), s(&b)]), vec![s(&b), s(&a)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn projects_are_the_folders_mallee_was_opened_in_the_last_first() {
        let top = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("mallee-projects-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let (shop, notes, file) = (top.join("shop"), top.join("notes"), top.join("mallee/projects"));
        std::fs::create_dir_all(shop.join("src")).unwrap();
        std::fs::create_dir_all(&notes).unwrap();
        assert!(std::process::Command::new("git").current_dir(&shop).args(["init", "-q"]).output().unwrap().status.success());
        let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
        // opened deep in a repository: the repository is the project
        assert_eq!(opened(&file, &s(&shop.join("src"))), s(&shop));
        assert_eq!(opened(&file, &s(&notes)), s(&notes));
        assert_eq!(projects(&file), [s(&notes), s(&shop)]);
        assert_eq!(opened(&file, &s(&shop)), s(&shop));
        assert_eq!(projects(&file), [s(&shop), s(&notes)]);
        std::fs::remove_dir_all(&notes).unwrap();
        assert_eq!(projects(&file), [s(&shop)], "one whose folder is gone is left out");
        opened(&file, &s(&shop));
        std::fs::create_dir_all(&notes).unwrap();
        assert_eq!(projects(&file), [s(&shop), s(&notes)], "and back with it");
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn another_machines_mallee_says_why_it_did_not() {
        assert_eq!(why_not("box", 127, "box: sh: mallee: not found"), "mallee is not installed on box");
        assert_eq!(why_not("box", 1, "box: mallee: unknown argument read"), "box's mallee is older: it has no mallee worktree");
        assert_eq!(why_not("box", 255, "box: Connection refused"), "box: Connection refused");
        assert_eq!(mallee_line(&["worktree", "read", "~/src/shop", "bondi"]), r#"export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; exec mallee worktree read '~/src/shop' bondi"#);
        assert_eq!(home_dir("/abs"), "/abs");
    }

    #[test]
    fn what_another_mallee_asks_of_a_worktree_here() {
        let top = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("mallee-asked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let shop = top.join("shop");
        std::fs::create_dir_all(&shop).unwrap();
        let git = |args: &[&str]| assert!(std::process::Command::new("git").current_dir(&shop).args(args).output().unwrap().status.success());
        git(&["init", "-q", "-b", "main"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "first"]);
        // made with a mallee config folder of the test's own (removing it reads, never writes, the real names)
        let made = mallee_branches::Repo::at(&shop, top.join("mallee")).unwrap().create("fix", None, None).unwrap();
        assert_eq!(made.name, "bondi");
        // ponytail: reading and removing ask tmux about panes: tests/removal.rs does them on a private server
        let dir = shop.to_string_lossy().into_owned();
        let ask = |words: &[&str]| run(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        assert!(ask(&["--help"]).unwrap().contains("mallee worktree new"));
        assert!(ask(&["new", "--help"]).unwrap().contains("--from"));
        assert_eq!(ask(&["read", &dir, "nowhere"]), Err("no worktree called nowhere".into()));
        assert!(ask(&["answer", &dir, "bondi", "x"]).unwrap_err().starts_with("mallee worktree <read"));
        assert_eq!(ask(&["remove", &dir, "shop"]), Err("shop is the main checkout".into()));
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn unread_is_kept_per_repository() {
        let file = std::env::temp_dir().join(format!("mallee-unread-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let set = |ts: &[&str]| ts.iter().map(|t| t.to_string()).collect::<std::collections::HashSet<_>>();
        change_unread(&file, "/src/shop", |all| *all = set(&["bondi", "fitzroy@box"]));
        change_unread(&file, "/src/notes", |all| *all = set(&["tamworth"]));
        assert_eq!(unread(&file, "/src/shop"), set(&["bondi", "fitzroy@box"]));
        change_unread(&file, "/src/shop", |all| { all.remove("bondi"); });
        assert_eq!(unread(&file, "/src/shop"), set(&["fitzroy@box"]));
        assert_eq!(unread(&file, "/src/notes"), set(&["tamworth"]), "another repository's stays");
        // read in the browser meanwhile: the terminal's next line brings it not back
        keep_read(&file, vec![("/src/shop".into(), "fitzroy@box".into())]);
        assert_eq!(change_unread(&file, "/src/shop", |all| { all.insert("perth@box".into()); }), set(&["perth@box"]));
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn worktrees_said_as_mallee_says_them() {
        let top = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("mallee-alone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let root = top.join("shop");
        std::fs::create_dir_all(&root).unwrap();
        let git = |args: &[&str]| assert!(std::process::Command::new("git").current_dir(&root).args(args).output().unwrap().status.success());
        git(&["init", "-q", "-b", "main"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "one"]);
        // made with a mallee config folder of the test's own; listed (read only) as mallee reads it
        mallee_branches::Repo::at(&root, top.join("mallee")).unwrap().create("fix", None, None).unwrap();
        let w = worktrees_for(&root.to_string_lossy(), None, false);
        let said: Vec<_> = w.iter().map(|w| (w.name.as_str(), w.branch.as_str(), w.main, w.machine.as_str())).collect();
        assert_eq!(said, [("shop", "main", true, "local"), ("bondi", "fix", false, "local")]);
        assert_eq!(crate::session::project_checkouts(&root.to_string_lossy()), [(w[0].path.clone(), "main".into()), (w[1].path.clone(), "fix".into())]);
        assert_eq!((w[1].dirty, w[1].added, w[1].deleted), (false, 0, 0));
        // a commit of two lines on its branch, and a file not yet committed
        let fix = top.join("shop.bondi");
        std::fs::write(fix.join("a.txt"), "one\ntwo\n").unwrap();
        let git_in = |args: &[&str]| assert!(std::process::Command::new("git").current_dir(&fix).args(args).output().unwrap().status.success());
        let w = worktrees_for(&root.to_string_lossy(), None, false);
        assert_eq!((w[1].dirty, w[1].changed, w[1].ahead, w[1].added), (true, 1, 0, 0));
        git_in(&["add", "."]);
        git_in(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "two"]);
        std::fs::write(fix.join("b.txt"), "new\n").unwrap();
        git(&["worktree", "add", "-q", "-b", "next", "../shop.zz", "fix"]);
        git(&["-C", "../shop.zz", "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "next"]);
        let w = worktrees_for(&root.to_string_lossy(), None, false);
        let next = w.iter().find(|w| w.branch == "next").unwrap();
        assert_eq!((next.ahead, next.added, next.deleted), (2, 2, 0));
        assert_eq!((w[1].dirty, w[1].added, w[1].deleted, w[1].changed, w[1].ahead), (true, 2, 0, 1, 1));
        assert!(!w[0].dirty);
        // The desktop status and the TUI list both count committed lines, even with local edits.
        std::fs::write(fix.join("a.txt"), "edited\n").unwrap();
        std::fs::create_dir(fix.join("src")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&fix, top.join("link")).unwrap();
        let folder = if cfg!(unix) { top.join("link") } else { fix.clone() };
        let one = checkout_status(&root.to_string_lossy(), &format!("{}/src/", folder.display())).unwrap();
        assert_eq!((one.branch.as_str(), one.added, one.deleted), ("fix", w[1].added, w[1].deleted));
        assert_eq!(checkout_changes(&one).unwrap(), [ChangedFile {
            path: "a.txt".into(), kind: Change::Added, added: one.added, deleted: one.deleted,
        }]);
        let main = checkout_status(&root.to_string_lossy(), &root.to_string_lossy()).unwrap();
        assert_eq!((main.branch.as_str(), main.added, main.deleted), ("main", 0, 0));
        assert!(checkout_status(&root.to_string_lossy(), &format!("{}-sibling", fix.display())).is_none());
        std::fs::write(fix.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(fix.join("c.txt"), "new\n").unwrap();
        let w = worktrees_for(&root.to_string_lossy(), None, false);
        assert_eq!((w[1].changed, w[1].ahead, w[1].added), (2, 1, 2));
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
        git(&["update-ref", "refs/remotes/origin/main", "fix"]);
        let w = worktrees_for(&root.to_string_lossy(), None, false);
        assert_eq!((w[1].changed, w[1].ahead, w[1].added), (2, 0, 0));
        git(&["symbolic-ref", "-d", "refs/remotes/origin/HEAD"]);
        git(&["merge", "--ff-only", "fix"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "ahead of fix"]);
        let w = worktrees_for(&root.to_string_lossy(), None, false);
        assert_eq!((w[1].dirty, w[1].ahead, w[1].added, w[1].deleted), (true, 0, 0, 0));
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn the_home_folder_is_no_project_by_any_of_its_paths() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().canonicalize().unwrap();
        let (home, link, a) = (at.join("home"), at.join("link"), at.join("a"));
        for d in [&home, &a] { std::fs::create_dir(d).unwrap(); }
        std::os::unix::fs::symlink(&home, &link).unwrap();
        let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
        for (cwd, home) in [(&home, &link), (&link, &home)] {
            assert_eq!(app_projects(cwd, vec![s(&a)], home, Vec::new), vec![s(&a)]);
        }
        assert_eq!(app_projects(&home, vec![s(&a), s(&home)], &link, Vec::new), vec![s(&home), s(&a)], "mallee was opened in it");
    }

    #[test]
    fn a_stderr_left_open_by_a_program_that_runs_on_holds_nobody_up() {
        let begun = std::time::Instant::now();
        let mut child = std::process::Command::new("sh").args(["-c", "echo no route >&2; sleep 8 &"]).stderr(std::process::Stdio::piped()).spawn().unwrap();
        let said = last_words(child.stderr.take().unwrap());
        child.wait().unwrap();
        assert_eq!(said.read(), "no route\n");
        assert!(begun.elapsed() < std::time::Duration::from_secs(5), "{:?}", begun.elapsed());
    }

    #[test]
    fn create_worktree_validates_branch_and_makes_a_sibling_checkout() {
        if std::env::var_os("MALLEE_TEST_WT_ISOLATED").is_some() {
            let dir = tempfile::tempdir().unwrap();
            let repo = dir.path().join("app");
            std::fs::create_dir(&repo).unwrap();
            let g = |args: &[&str]| assert!(git(&repo, args).is_some());
            g(&["init", "-q", "-b", "main"]);
            g(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]);
            assert!(create_worktree(&crate::branch::WorktreeSpec {
                checkout: repo.to_string_lossy().into_owned(),
                branch: "  ".into(),
                ..Default::default()
            })
            .is_err());
            let made = create_worktree(&crate::branch::WorktreeSpec {
                checkout: repo.to_string_lossy().into_owned(),
                branch: "fix/login".into(),
                from: Some("main".into()),
                ..Default::default()
            })
            .unwrap();
            assert!(std::path::Path::new(&made).is_dir());
            assert!(made.ends_with("app.fix-login"));
            // a name read as a flag would start a shell, or be told the help as if it were made
            for (branch, from) in [("--with=shell", Some("main")), ("--help", None), ("-x", None), ("@{-1}", None), ("a b", None), ("ok", Some("--help"))] {
                let spec = crate::branch::WorktreeSpec { checkout: repo.to_string_lossy().into_owned(), branch: branch.into(), from: from.map(String::from), ..Default::default() };
                assert!(create_worktree(&spec).is_err(), "{branch}");
            }
            for name in ["--json", "--insert", "--worktree", "-x", "@{-1}"] {
                let e = crate::stack::run_in(&repo, &["new".into(), name.into()]).unwrap_err();
                assert!(e.contains("no - first"), "{name}: {e}");
            }
            assert_eq!(git(&repo, &["branch", "--format=%(refname:short)"]).unwrap().trim_ascii(), b"fix/login\nmain");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env("MALLEE_TEST_WT_ISOLATED", "1")
            .env("XDG_CONFIG_HOME", dir.path().join("config"))
            .env("HOME", dir.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn remote_drop_after_starting_says_maybe_sent_even_when_offline() {
        use std::os::unix::fs::PermissionsExt;
        if std::env::var_os("MALLEE_TEST_MAYBE_SENT").is_some() {
            let home = std::env::var("HOME").unwrap();
            let ask = |name: &str, mode: &str| {
                let ssh = format!("dev@{name}");
                hosts::save(name, &ssh, None).unwrap();
                std::fs::write(format!("{home}/mode"), mode).unwrap();
                let m = mallee_machines::machines::Machine { name: name.into(), ssh, engine: None };
                mallee_on(&m, &["worktree", "inbox-tell", "/repo", "side", "%1", "codex", "hi", "t1"]).unwrap_err().1
            };
            // First probe fails: the line never started, so it may be retried.
            let before = ask("down", "down");
            assert!(before.contains("offline") && !before.contains(hosts::MAYBE_SENT), "{before}");
            // Line drops with 255 and the next probe marks it offline: still maybe sent.
            let offline = ask("drop-off", "drop-offline");
            assert!(offline.contains("offline") && offline.contains(hosts::MAYBE_SENT), "{offline}");
            // Line drops with 255 while the machine still answers: also maybe sent.
            let up = ask("drop-up", "drop-up");
            assert!(up.contains(hosts::MAYBE_SENT), "{up}");
            // The ssh here is killed: nobody said how the line ended.
            let cut = ask("cut", "cut");
            assert!(cut.contains(hosts::MAYBE_SENT), "{cut}");
            // Remote mallee replied with exit 1: not maybe sent.
            let refused = ask("refused", "refuse");
            assert!(!refused.contains(hosts::MAYBE_SENT), "{refused}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let ssh = bin.join("ssh");
        std::fs::write(
            &ssh,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do case \"$1\" in -o) shift 2;; -*) shift;; *) break;; esac; done\nshift; [ \"$1\" = -O ] && exit 1; [ \"$1\" = -- ] && shift\nmode=$(cat \"$HOME/mode\")\nif [ \"$1\" = true ]; then\n  case \"$mode\" in\n    down|drop-offline-ran) echo 'ssh: connect to host mini port 22: No route to host' >&2; exit 255 ;;\n    drop-offline) echo drop-offline-ran >\"$HOME/mode\"; exit 0 ;;\n    *) exit 0 ;;\n  esac\nfi\ncase \"$mode\" in\n  drop-offline-ran|drop-up) echo 'Connection to mini closed by remote host.' >&2; exit 255 ;;\n  cut) kill -9 $$ ;;\n  refuse) echo 'no worktree' >&2; exit 1 ;;\nesac\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env("MALLEE_TEST_MAYBE_SENT", "1")
            .env("XDG_CONFIG_HOME", dir.path().join("config"))
            .env("HOME", dir.path())
            .env("PATH", path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
}
