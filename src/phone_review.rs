//! The changes of an open thread's checkout as a phone reads them, and its findings handed to the agent. The stops
//! are the reading path of the review kept there, else one drafted from it; with no review, the changed files.
use crate::{alone, api::remarks::{CheckoutDiff, DiffFile}, serve::Refusal, shut::{moved, shut}};
use mallee_branches::{Change, FileStat};
use mallee_review::{Reviews, Row, Stop, Thread, folds};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// A phone is sent no more rows than this of a stop, and of all of them.
const STOP_ROWS: usize = 400;
const ALL_ROWS: usize = 3000;
/// Of more files than this only the names and counts are told.
const FILES: usize = 200;
/// A row longer than this is cut: a minified file is one line.
const WIDE: usize = 400;

/// A changed file: its lines, all of them, or None when there were too many files or bytes to read.
struct File { path: String, added: u64, removed: u64, rows: Option<Vec<Row>> }

/// Whether this file is in the checkout itself: a link can lead anywhere, and a review's path can name anything.
// ponytail: a link that leads out shows no lines, not even where it leads
fn within(checkout: &Path, path: &str) -> bool {
    use std::path::Component;
    if !Path::new(path).components().all(|c| matches!(c, Component::Normal(_))) { return false; }
    match (checkout.canonicalize(), checkout.join(path).canonicalize()) {
        (Ok(root), Ok(file)) => file.strip_prefix(&root).ok().is_some_and(|rel| shut(path) || !shut(&rel.to_string_lossy())),
        // one that was deleted has its lines in git alone
        (_, Err(e)) => e.kind() == std::io::ErrorKind::NotFound,
        _ => false,
    }
}

/// Without the lines of files that can hold secrets, also under a new name: their names and counts stay, and that lines are
/// left out. What a stop says of such a file can quote it. Returns the paths hidden by this check.
fn keep_shut(files: &mut [File], path: &mut [Stop]) -> HashSet<String> {
    let all = |f: &File, kind: &str| f.rows.as_ref().is_some_and(|rows| !rows.is_empty() && rows.iter().all(|r| r.kind == kind));
    let gone: Vec<Vec<String>> = files.iter().filter(|f| shut(&f.path) && all(f, "del")).map(|f| f.rows.iter().flatten().map(|r| r.text.clone()).collect()).collect();
    let mut hidden = HashSet::new();
    for f in files {
        let was = || all(f, "add") && {
            let new: HashSet<&str> = f.rows.iter().flatten().map(|r| r.text.trim()).collect();
            gone.iter().any(|old| moved(old.iter().map(String::as_str), &new))
        };
        if !shut(&f.path) && !was() { continue; }
        hidden.insert(f.path.clone());
        f.rows = None;
        for s in path.iter_mut().filter(|s| s.file == f.path) { (s.why, s.part) = Default::default(); }
    }
    hidden
}

/// Checkout root used by Changes, Find, and `file`: the git checkout top when in git, else `folder`.
pub(crate) fn root_of(folder: &str) -> PathBuf {
    alone::checkout_status(folder, folder).map(|t| PathBuf::from(t.path)).unwrap_or_else(|| PathBuf::from(folder))
}

struct LoadedChanges {
    files: Vec<File>,
    hidden: HashSet<String>,
    path: Vec<Stop>,
    threads: Vec<Thread>,
    at: PathBuf,
    base: String,
    head: Option<String>,
}

fn load_one(i: usize, path: String, (added, removed): (u64, u64), at: &Path, only: Option<&[&str]>, rows: &dyn Fn(&str) -> Result<Vec<Row>, String>) -> File {
    let count = |rows: &[Row], kind: &str| rows.iter().filter(|r| r.kind == kind).count() as u64;
    // one file that cannot be read leaves the others: `cut` says rows are missing
    // (one kept shut is read all the same: a new file can be that one renamed)
    // (a picture has no lines, so no git is started to read them, however many there are)
    let needed = only.is_none_or(|targets| targets.contains(&path.as_str()) || shut(&path));
    let read = if !needed { None }
        else if pictured(&path) && within(at, &path) { Some(vec![Row::notice("binary: not shown")]) }
        else if only.is_none() && i >= FILES && !shut(&path) || !within(at, &path) || alone::too_large(&at.join(&path)).is_some() { None }
        else { rows(&path).ok() };
    match read {
        Some(rows) => File { added: count(&rows, "add"), removed: count(&rows, "del"), path, rows: Some(rows) },
        None => File { path, added, removed, rows: None },
    }
}

fn load_git_changes(root: &Path, tree: &crate::places::Worktree, only: Option<&[&str]>, full: bool) -> Result<LoadedChanges, String> {
    let mut files = BTreeMap::new();
    for f in alone::checkout_changes(tree)?.into_iter().chain(alone::checkout_edits(root)?) {
        files.insert(f.path.to_string_lossy().into_owned(), (f.added, f.deleted));
    }
    // a renamed file as the review tells it once it is kept, one gone and one new: by its old name it can be one kept shut
    let gone = alone::checkout_gone(tree)?;
    for path in &gone { files.entry(path.clone()).or_insert((0, 0)); }
    let base = base_of(root, tree.main);
    // For a batch of new files, check the base once instead of opening Git for every line set.
    let original = if full && files.len() > 16 && !base.starts_with('-') {
        git(root, &["ls-tree","-rz","--name-only",&base])?.map(|names|
            names.split(|c|*c==0).map(|n|String::from_utf8_lossy(n).into_owned()).collect::<HashSet<_>>())
    } else { None };
    // the main checkout has its uncommitted edits only, also before its first commit
    let rows = |path: &str| {
        if original.as_ref().is_some_and(|names|!names.contains(path))
            && let Ok((mut file, len, _)) = open_checked(root,path)
        {
            let mut rows = alone::read_opened_file(&mut file,len,path)?;
            for row in &mut rows {
                if row.new.is_some() { row.kind = "add".into(); row.old = None; }
            }
            return Ok(rows);
        }
        let all = if tree.main { alone::uncommitted_diff(root, path) } else { alone::checkout_diff(root, path) };
        // (made in this branch and renamed since: its base has nothing of it)
        if !tree.main && gone.iter().any(|g| g == path) && !all.as_ref().is_ok_and(|rows| rows.iter().any(|r| r.kind == "del")) { alone::uncommitted_diff(root, path) } else { all }
    };
    let mut files: Vec<File> = files.into_iter().enumerate().map(|(i, (path, n))| load_one(i, path, n, root, only, &rows)).collect();
    let hidden = keep_shut(&mut files, &mut []);
    Ok(LoadedChanges { files, hidden, path: Vec::new(), threads: Vec::new(), at: root.to_path_buf(), base, head: None })
}

fn load_changes(root: &Path, tree: &crate::places::Worktree, full: bool) -> Result<LoadedChanges, String> {
    let Some(state) = Reviews::at(root).checkout_state().map_err(|e| e.to_string())? else {
        return load_git_changes(root, tree, None, full);
    };
    let reviews = Reviews::at(root).on(&state.slug);
    let mut path = if state.path.is_empty() { reviews.propose_path().unwrap_or_default() } else { state.path };
    let at = if state.checkout.is_empty() { root.to_path_buf() } else { PathBuf::from(&state.checkout) };
    let mut names: Vec<(String, (u64, u64))> = state.files.into_iter().map(|f| (f.path, (f.added, f.removed))).collect();
    // a stop or a finding can be on a file the change leaves as it is
    for file in path.iter().map(|s| &s.file).chain(state.threads.iter().map(|t| &t.file)) {
        if !file.is_empty() && !names.iter().any(|(n, _)| n == file) { names.push((file.clone(), (0, 0))); }
    }
    let rows = |path: &str| reviews.file(path).map_err(|e| e.to_string());
    let mut files: Vec<File> = names.into_iter().enumerate().map(|(i, (path, n))| load_one(i, path, n, &at, None, &rows)).collect();
    let hidden = keep_shut(&mut files, &mut path);
    let base = if state.base.is_empty() { "HEAD".into() } else { state.base };
    let head = Some(state.head).filter(|h| !h.is_empty());
    Ok(LoadedChanges { files, hidden, path, threads: state.threads, at, base, head })
}

/// Whether a review is kept of this checkout.
pub(crate) fn kept(folder: &str) -> bool {
    Reviews::at(folder).checkout_state().is_ok_and(|s| s.is_some())
}

struct DiffBudget { rows: usize, bytes: usize }

impl DiffBudget {
    fn new() -> Self { Self { rows: 50_000, bytes: 12 << 20 } }

    fn fill(&mut self, file: &mut DiffFile, rows: Option<Vec<Row>>) {
        file.folded = file.added + file.removed > 1000;
        file.cut = rows.is_none();
        for row in rows.into_iter().flatten() {
            if self.rows == 0 || row.text.len() > self.bytes {
                file.cut = true;
                break;
            }
            self.rows -= 1;
            self.bytes -= row.text.len();
            file.rows.push(row);
        }
        if file.rows.len() > 40 {
            file.folds = folds(&file.rows, &HashSet::new(), false);
        }
    }
}

/// One row set per file, including folded lines for the native and browser find commands.
pub(crate) fn checkout_diff(root: &Path) -> Result<CheckoutDiff, String> {
    let folder = root.to_string_lossy();
    let Some(tree) = alone::checkout_status(&folder, &folder) else {
        return Ok(CheckoutDiff { git: false, files: vec![] });
    };
    let loaded = load_changes(root, &tree, true)?;
    let mut metadata = json!({"stops":loaded.files.iter().map(|f|json!({"file":f.path})).collect::<Vec<_>>()});
    says(&mut metadata, &loaded.at, &loaded.base, loaded.head.as_deref());
    let mut files = Vec::new();
    let mut budget = DiffBudget::new();
    for (i, f) in loaded.files.into_iter().enumerate() {
        let mut file: DiffFile = serde_json::from_value(metadata["stops"][i].take()).map_err(|e|e.to_string())?;
        file.added = f.added;
        file.removed = f.removed;
        budget.fill(&mut file, f.rows);
        if file.rows.first().is_some_and(|r|r.text.starts_with("binary:") && r.new.is_none()) && !pictured(&file.file) {
            let size = |rev: &str, path: &str| {
                if rev.starts_with('-') || shut(path) { return None; }
                let bytes = git(&loaded.at, &["cat-file","-s",&format!("{rev}:{path}")]).ok()??;
                String::from_utf8_lossy(&bytes).trim().parse::<u64>().ok()
            };
            file.old_size = size(&loaded.base, file.from.as_deref().unwrap_or(&file.file));
            file.size = match &loaded.head {
                Some(head) => size(head, &file.file),
                None => open_checked(&loaded.at, &file.file).ok().map(|(_,n,_)|n),
            };
        }
        files.push(file);
    }
    let renamed: HashSet<_> = files.iter().filter_map(|f| f.from.clone()).collect();
    files.retain(|f| f.change.as_deref()!=Some("deleted") || !renamed.contains(&f.file));
    Ok(CheckoutDiff { git: true, files })
}

// Run against the object store, even when the project has a checkout. Neither the
// index nor the checkout's attributes, files or kept review describe this layer.
fn layer_git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut opts = vec!["--bare", "--no-optional-locks", "--no-replace-objects"];
    opts.extend_from_slice(args);
    git(dir, &opts)?.ok_or_else(|| "Couldn't read the two commits of this layer.".into())
}

fn layer_size(dir: &Path, id: &str) -> Option<u64> {
    let out = layer_git(dir, &["cat-file", "-s", id]).ok()?;
    String::from_utf8_lossy(&out).trim().parse().ok()
}

const LAYER_FILE: u64 = 4 << 20;

// As in keep_shut, a move Git missed may appear as a deletion and an addition.
// When the old text cannot be checked, withhold the new files' lines.
fn private_sources(dir: &Path, stats: &[FileStat<'_>]) -> Option<Vec<String>> {
    let mut gone = Vec::new();
    if !stats.iter().any(|s| s.file.kind == Change::Added) { return Some(gone); }
    let mut left = DiffBudget::new().bytes as u64;
    for s in stats {
        if s.file.kind == Change::Added || !shut(s.from.unwrap_or(s.file.path.to_str()?)) { continue; }
        if !s.regular { return None; }
        let size = layer_size(dir, s.old)?;
        if size > LAYER_FILE || gone.len() >= FILES { return None; }
        left = left.checked_sub(size)?;
        gone.push(String::from_utf8_lossy(&layer_git(dir, &["cat-file", "blob", s.old]).ok()?).into_owned());
    }
    Some(gone)
}

fn layer_rows(dir: &Path, s: &FileStat<'_>, file: &mut DiffFile, gone: Option<&[String]>, limit: usize) -> Option<Vec<Row>> {
    if !s.regular || shut(&file.file) || s.from.is_some_and(shut) { return None; }
    if s.old == s.new { return Some(vec![]); }
    if s.file.kind != Change::Added { file.old_size = Some(layer_size(dir, s.old)?); }
    if s.file.kind != Change::Deleted { file.size = Some(layer_size(dir, s.new)?); }
    if file.size.max(file.old_size)? > LAYER_FILE { return None; }
    // Object ids, never pathspecs: a file replaced by a directory would also
    // match all its children, including files that must be kept shut.
    let changed = s.file.kind == Change::Modified;
    let added = s.file.kind == Change::Added;
    let bytes = if changed {
        layer_git(dir, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "-U4194304", s.old, s.new, "--"])
    } else {
        layer_git(dir, &["cat-file", "blob", if added { s.new } else { s.old }])
    }.ok()?;
    let text = String::from_utf8_lossy(&bytes);
    if text.lines().any(mallee_review::binary) || changed && text.lines().any(|l| l.starts_with("Binary files ")) {
        return Some(vec![Row::notice("binary: not shown")]);
    }
    if changed { return Some(mallee_review::engine::verbs::patch_rows(&text).take(limit + 1).collect()); }
    if added && !gone?.is_empty() {
        let new = text.lines().map(str::trim).collect();
        if gone?.iter().any(|old| moved(old.lines(), &new)) { return None; }
    }
    Some(text.lines().take(limit + 1).enumerate().map(|(i, line)| Row {
        kind: if added { "add" } else { "del" }.into(), text: line.into(),
        old: (!added).then_some(i as u64 + 1), new: added.then_some(i as u64 + 1), ..Default::default()
    }).collect())
}

/// Just what this layer changed since it left its parent, even when neither is checked out.
pub(crate) fn layer_diff(root: &Path, parent_tip: &str, tip: &str, summary: bool) -> Result<CheckoutDiff, String> {
    if ![parent_tip, tip].iter().all(|id| matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err("This layer needs both commit ids.".into());
    }
    let dir = mallee_branches::common_dir(root).ok_or("Couldn't find this project's Git folder.")?;
    let raw = layer_git(&dir, &["diff", "--raw", "--numstat", "--no-abbrev", "-z", "-M", "--no-ext-diff", "--no-textconv",
        "--no-color", "--submodule=short", &format!("{parent_tip}...{tip}"), "--"])?;
    let stats = mallee_branches::file_stats(std::str::from_utf8(&raw).map_err(|_| "A file name isn't UTF-8.")?)?;
    let gone = if summary { None } else { private_sources(&dir, &stats) };
    let mut files = Vec::new();
    let mut budget = DiffBudget::new();
    for (i, s) in stats.iter().enumerate() {
        let mut file = DiffFile { file: s.file.path.to_string_lossy().into_owned(), added: s.file.added, removed: s.file.deleted, ..Default::default() };
        if !summary {
            let change = match s.file.kind {
                Change::Added => "new",
                Change::Deleted => "deleted",
                Change::Modified if s.from.is_some() => "renamed",
                Change::Modified => "changed",
            };
            file.change = Some(change.into());
            file.from = s.from.map(str::to_owned);
            let rows = if i >= FILES || budget.rows == 0 || budget.bytes == 0 { None }
                else { layer_rows(&dir, s, &mut file, gone.as_deref(), budget.rows) };
            budget.fill(&mut file, rows);
        }
        files.push(file);
    }
    Ok(CheckoutDiff { git: true, files })
}

pub(crate) fn read(folder: &str) -> Result<Value, String> {
    let tree = alone::checkout_status(folder, folder).ok_or("This thread's folder is not a git checkout.")?;
    let root = PathBuf::from(&tree.path);
    let loaded = load_changes(&root, &tree, false)?;
    let mut all = told(&loaded.files, &loaded.path, &loaded.threads);
    says(&mut all, &loaded.at, &loaded.base, loaded.head.as_deref());
    Ok(all)
}

/// What a change is measured from where no review says it, as its lines are: the main checkout has its uncommitted edits
/// only, a branch is measured from where it left its base.
fn base_of(root: &Path, main: bool) -> String {
    let branch = (!main).then(|| mallee_branches::Repo::open(root).ok()?.here(root).ok()).flatten().filter(|t| !t.base.is_empty());
    branch.and_then(|t| git(root, &["merge-base", &t.base, "HEAD"]).ok().flatten()).map_or_else(|| "HEAD".into(), |out| String::from_utf8_lossy(&out).trim().to_string())
}

/// What git says of each file in the list: `change` (new, deleted, renamed with `from`, changed), and of a picture, which
/// has no lines to tell a later change by, `blob`: git's id of the new side, none where that isn't there or the name is
/// one kept shut.
fn says(told: &mut Value, at: &Path, base: &str, head: Option<&str>) {
    let (base, head) = (Some(base).filter(|r| !r.starts_with('-')), head.filter(|r| !r.starts_with('-')));
    // (raw: each line also says the old side's id, `was`)
    let mut args = vec!["diff", "--raw", "--no-abbrev", "--no-ext-diff", "-M", "-z"];
    args.extend(base);
    args.extend(head);
    args.push("--");
    let out = git(at, &args).ok().flatten().unwrap_or_default();
    let mut words = out.split(|b| *b == 0).map(|w| String::from_utf8_lossy(w).into_owned());
    let mut of: std::collections::HashMap<String, (&str, Option<String>)> = Default::default();
    let mut was: std::collections::HashMap<String, String> = Default::default();
    while let (Some(line), Some(path)) = (words.next(), words.next()) {
        let [_, _, old, _, status] = line.split(' ').collect::<Vec<_>>()[..] else { break };
        let mut old = Some(old.to_owned()).filter(|id| id.bytes().any(|b| b != b'0'));
        match status.chars().next() {
            Some('R') => {
                let Some(to) = words.next() else { break };
                if shut(&path) { old = None; }
                if let Some(old) = old { was.insert(to.clone(), old); }
                of.insert(to, ("renamed", Some(path)));
                continue;
            }
            _ => { if let Some(old) = old { was.insert(path.clone(), old); } }
        }
        match status.chars().next() {
            // (the old name of a rename, where the list has it: gone)
            Some('D') => { of.insert(path, ("deleted", None)); }
            Some('A') => { of.insert(path, ("new", None)); }
            _ => { of.insert(path, ("changed", None)); }
        }
    }
    let renamed: Vec<String> = of.values().filter_map(|(_, from)| from.clone()).collect();
    for old in renamed { of.entry(old).or_insert(("deleted", None)); }
    // (one git for all of them, never one a file: a folder can hold thousands of new screenshots)
    let listed: Vec<String> = told["stops"].as_array().into_iter().flatten().filter_map(|s| s["file"].as_str().filter(|p| !p.is_empty()).map(str::to_owned)).collect();
    let pictures: HashSet<&str> = listed.iter().map(String::as_str).filter(|p| pictured(p) && !shut(p)).collect();
    let mut ids: std::collections::HashMap<String, String> = Default::default();
    // (git's diff leaves out what it doesn't follow yet)
    let mut new: HashSet<String> = HashSet::new();
    if let Some(rev) = head {
        let tree = if pictures.is_empty() { None } else { git(at, &["ls-tree", "-r", "-z", "--full-tree", rev]).ok().flatten() };
        for entry in tree.unwrap_or_default().split(|b| *b == 0) {
            let entry = String::from_utf8_lossy(entry);
            let Some((meta, path)) = entry.split_once('\t') else { continue };
            if !pictures.contains(path) { continue; }
            if let [_, "blob", id] = meta.split(' ').collect::<Vec<_>>()[..] { ids.insert(path.into(), id.into()); }
        }
    } else {
        let others = git(at, &["ls-files", "--others", "--exclude-standard", "-z"]).ok().flatten().unwrap_or_default();
        new.extend(others.split(|b| *b == 0).map(|p| String::from_utf8_lossy(p).into_owned()));
        let mut small = Vec::new();
        for path in pictures {
            let Ok(meta) = at.join(path).symlink_metadata() else { continue };
            if !meta.is_file() || !within(at, path) { continue; }
            // (one too big to show isn't read either: its size and time tell it from the last)
            if meta.len() > PICTURE {
                let time = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_nanos());
                ids.insert(path.into(), format!("{}-{time}", meta.len()));
            // ponytail: a name git would read as quoted, or two lines, gets no id
            } else if !path.starts_with('"') && !path.contains('\n') { small.push(path); }
        }
        ids.extend(hashed(at, &small));
    }
    for stop in told["stops"].as_array_mut().into_iter().flatten() {
        let Some(path) = stop["file"].as_str().map(str::to_owned) else { continue };
        match of.get(&path) {
            Some((change, from)) => {
                stop["change"] = json!(change);
                if let Some(from) = from { stop["from"] = json!(from); }
            }
            None if new.contains(&path) => stop["change"] = json!("new"),
            None => {}
        }
        if let Some(id) = ids.get(&path) { stop["blob"] = json!(id); }
        if let Some(id) = was.get(&path).filter(|_| pictured(&path) && !shut(&path)) { stop["was"] = json!(id); }
    }
}

/// git's id of each of these files as it lies there (no filter of the repository's is run), from one git that is told
/// the names on its input: they needn't fit on a command line.
fn hashed(at: &Path, paths: &[&str]) -> Vec<(String, String)> {
    use std::{io::Write, process::Stdio};
    if paths.is_empty() { return Vec::new(); }
    let mut command = std::process::Command::new("git");
    command.arg("-C").arg(at).args(["hash-object", "--no-filters", "--stdin-paths"]).env("GIT_NO_LAZY_FETCH", "1");
    let Ok(mut child) = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return Vec::new() };
    let Some(mut input) = child.stdin.take() else { return Vec::new() };
    let names: String = paths.iter().map(|p| format!("{p}\n")).collect();
    // (written aside: git answers while it is still being told, and either pipe can fill)
    let out = std::thread::scope(|s| {
        s.spawn(move || input.write_all(names.as_bytes()));
        child.wait_with_output()
    });
    let Ok(out) = out else { return Vec::new() };
    paths.iter().zip(String::from_utf8_lossy(&out.stdout).lines()).map(|(p, id)| (p.to_string(), id.to_string())).collect()
}

/// By its name, as the page chooses which card draws a picture.
fn pictured(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, end)| ["png", "jpg", "jpeg", "gif", "webp"].iter().any(|e| end.eq_ignore_ascii_case(e)))
}

/// A side of a changed picture is told up to this many bytes, and no more pixels than this.
const PICTURE: u64 = 5 << 20;
/// Drawn, a pixel is four bytes: this is 64 MB a side, and a 5K screen's picture still fits.
const PIXELS: u64 = 16 << 20;

/// One side of a picture that this change has: as it was in the change's base, or as it is now. Of a file of this change
/// only, none that is kept shut, and only png, jpeg, webp or gif by its first bytes. Nothing of it on that side: `{}`.
pub fn picture(folder: &str, path: &str, before: bool) -> Result<Value, String> {
    let (at, base, head) = changed(folder, path)?;
    let rev = if before { Some(base) } else { head };
    let bytes = match rev { Some(rev) => blob(&at, &rev, path)?, None => on_disk(&at, path)? };
    Ok(match bytes {
        None => json!({}),
        Some(Err(size)) => json!({"size": size, "why": format!("Too big to show: at most {} MB.", PICTURE >> 20)}),
        Some(Ok(bytes)) => shown(&bytes),
    })
}

pub(crate) fn open_checked(root: &Path, path: &str) -> Result<(std::fs::File, u64, String), String> {
    use rustix::fs::{Mode, OFlags};
    use std::os::unix::fs::MetadataExt;
    use std::path::Component;
    const NOT: &str = "This file can't be shown here.";
    if shut(path) || path.is_empty() || !Path::new(path).components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(NOT.into());
    }
    let canon_root = root.canonicalize().map_err(|_| NOT.to_string())?;
    let joined = root.join(path);
    let fd = rustix::fs::open(&joined, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty())
        .map_err(|_| NOT.to_string())?;
    let file = std::fs::File::from(fd);
    let fd_meta = file.metadata().map_err(|_| NOT.to_string())?;
    if !fd_meta.is_file() { return Err(NOT.to_string()); }
    let real = joined.canonicalize().map_err(|_| NOT.to_string())?;
    let real_meta = std::fs::metadata(&real).map_err(|_| NOT.to_string())?;
    if (fd_meta.dev(), fd_meta.ino()) != (real_meta.dev(), real_meta.ino()) {
        return Err(NOT.to_string());
    }
    let rel = real.strip_prefix(&canon_root).map_err(|_| NOT.to_string())?;
    let rel_str = rel.to_string_lossy().into_owned();
    if rel_str.is_empty() || shut(&rel_str) {
        return Err(NOT.to_string());
    }
    Ok((file, fd_meta.len(), rel_str))
}

/// An open file of this checkout for the Changes/Review reader: never one kept shut (including renamed secrets),
/// ignored, or outside the checkout. Opened once and judged/read from that same handle.
pub(crate) fn checked_file(folder: &str, path: &str) -> Result<(std::fs::File, u64, String), String> {
    const NOT: &str = "This file can't be shown here.";
    let tree = alone::checkout_status(folder, folder);
    let root = tree.as_ref().map(|t| PathBuf::from(&t.path)).unwrap_or_else(|| PathBuf::from(folder));
    if crate::names::holds_home(&root) { return Err(NOT.into()); }
    let (opened, len, rel) = open_checked(&root, path)?;
    let listed = alone::checkout_files(&root).unwrap_or_else(|_| alone::files_under(&root));
    if !listed.iter().any(|p| p == path) || (rel != path && !listed.iter().any(|p| p == &rel)) {
        return Err(NOT.into());
    }
    if let Some(tree) = tree.as_ref() {
        let targets = [path, &rel];
        let live = load_git_changes(&root, tree, Some(&targets), false)?;
        if live.hidden.contains(path) || (rel != path && live.hidden.contains(&rel)) {
            return Err(NOT.into());
        }
    }
    Ok((opened, len, rel))
}

pub(crate) fn file(folder: &str, path: &str) -> Result<Value, String> {
    use std::io::Read;
    let (mut opened, len, rel) = checked_file(folder, path)?;
    if pictured(&rel) {
        if len > PICTURE {
            return Ok(json!({"file": path, "rows": [], "cut": false, "picture": {"size": len, "why": format!("Too big to show: at most {} MB.", PICTURE >> 20)}}));
        }
        let mut bytes = Vec::new();
        opened.take(PICTURE + 1).read_to_end(&mut bytes).map_err(|e| format!("{path}: {e}"))?;
        let actual = bytes.len() as u64;
        let pic = if actual > PICTURE { json!({"size": actual, "why": format!("Too big to show: at most {} MB.", PICTURE >> 20)}) } else { shown(&bytes) };
        return Ok(json!({"file": path, "rows": [], "cut": false, "picture": pic}));
    }
    let raw = alone::read_opened_file(&mut opened, len, path)?;
    let mut rows = Vec::new();
    let mut cut = false;
    for r in &raw {
        if rows.len() >= ALL_ROWS { cut = true; break; }
        let mut text: String = r.text.chars().take(WIDE).collect();
        if text.len() < r.text.len() { text.push('…'); }
        let kind = if r.new.is_some() { "same" } else { "skip" };
        rows.push(json!({"kind": kind, "new": r.new, "text": text}));
    }
    Ok(json!({"file": path, "rows": rows, "cut": cut}))
}

/// Where this file of the change is read, what it is compared with, and where its new side is when that isn't the disk.
/// An error for any path that isn't one of the change's.
fn changed(folder: &str, path: &str) -> Result<(PathBuf, String, Option<String>), String> {
    use std::path::Component;
    const NOT: &str = "This file isn't part of the change.";
    if shut(path) || path.is_empty() || !Path::new(path).components().all(|c| matches!(c, Component::Normal(_))) { return Err(NOT.into()); }
    let tree = alone::checkout_status(folder, folder).ok_or("This thread's folder is not a git checkout.")?;
    let root = PathBuf::from(&tree.path);
    if let Some(state) = Reviews::at(&root).checkout_state().map_err(|e| e.to_string())? {
        if !state.files.iter().any(|f| f.path == path) { return Err(NOT.into()); }
        let at = if state.checkout.is_empty() { root } else { PathBuf::from(&state.checkout) };
        let base = if state.base.is_empty() { "HEAD".into() } else { state.base };
        return Ok((at, base, Some(state.head).filter(|h| !h.is_empty())));
    }
    let is = |p: &Path| p.to_str() == Some(path);
    let listed = alone::checkout_changes(&tree)?.iter().chain(&alone::checkout_edits(&root)?).any(|f| is(&f.path))
        || alone::checkout_gone(&tree)?.iter().any(|p| p == path);
    if !listed { return Err(NOT.into()); }
    let base = base_of(&root, tree.main);
    Ok((root, base, None))
}

/// What git says, and None where it refuses. Never fetching for it.
fn git(at: &Path, args: &[&str]) -> Result<Option<Vec<u8>>, String> {
    let out = std::process::Command::new("git").arg("-C").arg(at).args(args).env("GIT_NO_LAZY_FETCH", "1").output().map_err(|e| format!("git: {e}"))?;
    Ok(out.status.success().then_some(out.stdout))
}

/// A file's bytes, or only its length where that is over the limit. None: it isn't there.
type Bytes = Option<Result<Vec<u8>, u64>>;

fn blob(at: &Path, rev: &str, path: &str) -> Result<Bytes, String> {
    if rev.starts_with('-') { return Ok(None); }
    let name = format!("{rev}:{path}");
    let Some(size) = git(at, &["cat-file", "-s", &name])?.and_then(|out| String::from_utf8_lossy(&out).trim().parse::<u64>().ok()) else { return Ok(None) };
    if size > PICTURE { return Ok(Some(Err(size))); }
    Ok(git(at, &["cat-file", "blob", &name])?.map(Ok))
}

/// Only a plain file of the checkout itself: a link, or a folder that leads out, is as if nothing were there.
fn on_disk(at: &Path, path: &str) -> Result<Bytes, String> {
    use std::io::Read;
    let file = at.join(path);
    let Ok(meta) = file.symlink_metadata() else { return Ok(None) };
    if !meta.is_file() || !within(at, path) { return Ok(None); }
    if meta.len() > PICTURE { return Ok(Some(Err(meta.len()))); }
    let mut bytes = Vec::new();
    std::fs::File::open(file).and_then(|f| f.take(PICTURE + 1).read_to_end(&mut bytes)).map_err(|e| format!("{path}: {e}"))?;
    let len = bytes.len() as u64;
    Ok(Some(if len > PICTURE { Err(len) } else { Ok(bytes) }))
}

/// The picture as the page draws it, by what its first bytes say it is, whatever its name. Never an svg.
fn shown(bytes: &[u8]) -> Value {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use image::ImageFormat::{Gif, Jpeg, Png, WebP};
    let size = bytes.len();
    let kind = match image::guess_format(bytes) {
        Ok(Png) => ("image/png", Png),
        Ok(Jpeg) => ("image/jpeg", Jpeg),
        Ok(Gif) => ("image/gif", Gif),
        Ok(WebP) => ("image/webp", WebP),
        _ => return json!({"size": size, "why": "Not a picture mallee can show."}),
    };
    // (its head alone is read, never the picture)
    let Ok((width, height)) = image::ImageReader::with_format(std::io::Cursor::new(bytes), kind.1).into_dimensions() else {
        return json!({"size": size, "why": "This picture can't be read."});
    };
    if u64::from(width) * u64::from(height) > PIXELS { return json!({"size": size, "why": format!("Too large to show: {width} × {height}.")}); }
    json!({"size": size, "type": kind.0, "width": width, "height": height, "data": STANDARD.encode(bytes)})
}

/// Every changed line is under one stop: a file's stops share its rows, each from its own line to the next one's.
fn told(files: &[File], path: &[Stop], threads: &[Thread]) -> Value {
    let name = |file: &str| file.rsplit('/').next().unwrap_or(file).to_string();
    let (mut left, mut cut) = (ALL_ROWS, false);
    let finding = |t: &Thread| {
        let agent = crate::agents::AGENTS.iter().find(|a| **a == t.sender);
        let mut severity = t.severity.clone();
        if let Some(first) = severity.get_mut(..1) { first.make_ascii_uppercase(); }
        json!({"id": t.id, "by": t.sender, "agent": agent, "severity": severity, "line": t.line, "fixable": t.fixable,
            "text": t.posts.first().map_or(t.first.as_str(), |p| p.body.as_str()),
            // one that lost its line is still open; one that will not be fixed is settled
            "state": match t.state.as_str() { "addressed" => "addressed", "resolved" | "wontfix" => "resolved", _ => "open" }})
    };
    let mut stops: Vec<Value> = Vec::new();
    let general: Vec<Value> = threads.iter().filter(|t| t.file.is_empty()).map(finding).collect();
    if !general.is_empty() { stops.push(json!({"title": "The whole change", "why": "", "file": "", "added": 0, "removed": 0, "rows": [], "cut": false, "findings": general})); }
    let none = Stop::default();
    let mut order: Vec<(&File, usize, &Stop)> = path.iter().enumerate().filter_map(|(n, s)| Some((files.iter().find(|f| f.path == s.file)?, n, s))).collect();
    order.extend(files.iter().filter(|f| !path.iter().any(|s| s.file == f.path)).map(|f| (f, usize::MAX, &none)));
    for (f, n, stop) in order {
        let all = f.rows.as_deref().unwrap_or_default();
        let at = |line: u64, side: &str| all.iter().position(|r| line > 0 && (if side == "old" { r.old } else { r.new }) == Some(line)).unwrap_or(0);
        // where each stop of this file begins: what its line replaces, and a little above it, goes with it
        let mut begins: Vec<(usize, usize)> = path.iter().enumerate().filter(|(_, s)| s.file == f.path).map(|(n, s)| (at(s.line, &s.side), n)).collect();
        begins.sort();
        for i in 1..begins.len() {
            let (above, mut from) = (begins[i - 1].0, begins[i].0);
            while from > above + 1 && all[from - 1].kind == "del" { from -= 1; }
            for _ in 0..3 { if from > above + 1 && all[from - 1].kind == "context" { from -= 1; } }
            begins[i].0 = from;
        }
        let mine = begins.iter().position(|(_, m)| *m == n).unwrap_or(0);
        let from = if mine == 0 { 0 } else { begins[mine].0 };
        let to = begins.get(mine + 1).map_or(all.len(), |b| b.0).max(from);
        let place = |t: &Thread| all.iter().position(|r| r.threads.contains(&t.id)).unwrap_or_else(|| at(t.line, &t.side));
        let found: Vec<&Thread> = threads.iter().filter(|t| t.file == f.path)
            .filter(|t| { let p = place(t); (from..to).contains(&p) || (mine == 0 && p == 0) }).collect();
        let part = &all[from..to];
        // nothing changed here: the lines around it
        let quiet = part.iter().all(|r| r.kind == "context" && r.threads.is_empty());
        let near = found.first().map_or_else(|| at(stop.line, &stop.side), |t| place(t)).saturating_sub(from);
        let mut rows = Vec::new();
        let mut short = f.rows.is_none();
        let mut row = |r: &Row| {
            if rows.len() >= STOP_ROWS || left == 0 { short = true; return; }
            left -= 1;
            let mut text: String = r.text.chars().take(WIDE).collect();
            if text.len() < r.text.len() { text.push('…'); }
            // a notice ("binary: not shown") has no number
            let kind = match r.kind.as_str() { "add" => "add", "del" => "del", "skip" => "skip", _ if r.old.is_none() && r.new.is_none() => "skip", _ => "same" };
            rows.push(json!({"kind": kind, "old": r.old, "new": r.new, "text": text}));
        };
        if quiet && !part.is_empty() {
            for r in &part[near.saturating_sub(5).min(part.len())..(near + 6).min(part.len())] { row(r); }
        } else {
            let folded = folds(part, &HashSet::new(), false);
            for (i, r) in part.iter().enumerate() {
                match folded.iter().find(|(a, b)| (*a..*b).contains(&i)) {
                    None => row(r),
                    Some((a, b)) if i == *a && *a > 0 && *b < part.len() =>
                        row(&Row { kind: "skip".into(), text: format!("{} unchanged lines", b - a), threads: vec![], ..r.clone() }),
                    _ => {}
                }
            }
        }
        cut |= short;
        let count = |kind: &str| part.iter().filter(|r| r.kind == kind).count() as u64;
        let (added, removed) = if f.rows.is_some() { (count("add"), count("del")) } else if mine == 0 { (f.added, f.removed) } else { (0, 0) };
        stops.push(json!({"title": if stop.part.is_empty() { name(&f.path) } else { stop.part.clone() }, "why": stop.why, "file": f.path,
            "added": added, "removed": removed, "rows": rows, "cut": short, "findings": found.into_iter().map(finding).collect::<Vec<_>>()}));
    }
    let changed = files.iter().filter(|f| f.rows.is_none() || f.added + f.removed > 0 || f.rows.as_ref().is_some_and(|r| r.iter().any(|r| r.old.is_none() && r.new.is_none()))).count();
    json!({"added": files.iter().map(|f| f.added).sum::<u64>(), "removed": files.iter().map(|f| f.removed).sum::<u64>(), "files": changed, "stops": stops, "cut": cut})
}

/// What the agent is told to fix: these findings, each still open in the review kept of its checkout.
pub(crate) fn fix(folder: &str, p: &Value) -> Result<String, Refusal> {
    let ids: Vec<&str> = p["findings"].as_array().and_then(|ids| ids.iter().map(Value::as_str).collect()).filter(|ids: &Vec<_>| !ids.is_empty()).ok_or("Choose a finding.")?;
    let more = if p["text"].as_str().is_none_or(|t| t.trim().is_empty()) { None } else { Some(crate::start::words(p)?) };
    let state = Reviews::at(folder).checkout_state().map_err(|e| e.to_string())?.ok_or(Refusal::ReviewChanged)?;
    for id in &ids {
        let t = state.threads.iter().find(|t| t.id == *id && t.state == "open").ok_or(Refusal::ReviewChanged)?;
        if !t.fixable { return Err("Only an issue or a suggestion on a file can be fixed. Nothing was sent.".into()); }
    }
    let words = Reviews::at(folder).on(&state.slug).fix(&ids).map_err(|e| e.to_string())?;
    Ok(match more { Some(more) => format!("{words}\n\n{more}"), None => words })
}

/// Made-up changes, as `read` tells them.
#[cfg(test)]
pub(crate) fn sample() -> Value {
    let row = |kind: &str, old: u64, new: u64, text: &str| Row { kind: kind.into(), old: Some(old).filter(|n| *n > 0), new: Some(new).filter(|n| *n > 0), text: text.into(), threads: vec![] };
    let mut store: Vec<Row> = (1..=20).map(|n| row("context", n, n, &format!("// line {n}"))).collect();
    store.splice(3..4, [row("del", 4, 0, "fn save(run: &Run) {"), row("add", 0, 4, "fn save(run: &Run) -> io::Result<()> {")]);
    store.insert(20, row("add", 0, 20, "    file.sync_all()?;"));
    store[20].threads = vec!["t1".into()];
    for r in &mut store[21..] { r.new = r.new.map(|n| n + 1); }
    let files = [
        File { path: "src/store.rs".into(), added: 2, removed: 1, rows: Some(store) },
        File { path: "assets/logo.png".into(), added: 0, removed: 0, rows: Some(vec![Row::notice("binary: not shown")]) },
    ];
    let path = [Stop { file: "src/store.rs".into(), line: 4, side: "new".into(), part: "Keep each run".into(), why: "A failed write is told now.".into(), ..Default::default() }];
    let t = |id: &str, state: &str, line, text: &str| Thread { id: id.into(), file: "src/store.rs".into(), line, side: "new".into(), state: state.into(), kind: "issue".into(), severity: "major".into(), first: text.into(), sender: "codex".into(), ..Default::default() };
    told(&files, &path, &[Thread { fixable: true, ..t("t1", "open", 20, "Sync the folder as well.") }, t("t2", "addressed", 4, "Say which file failed."),
        Thread { kind: "note".into(), severity: String::new(), ..t("t3", "open", 4, "The caller logs it already.") }])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(root: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git").arg("-C").arg(root)
            .args(["-c", "user.name=a", "-c", "user.email=a@b", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn layer_diff_reads_only_the_commits_from_their_common_base() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        at(root, &["init", "-b", "main"]);
        let put = |path: &str, text: &str| std::fs::write(root.join(path), text).unwrap();
        put("cart", "same\nold\n");
        put(".env", "token=hidden\n");
        put(".env.local", "token=also-hidden\n");
        put("old-file", "removed\n");
        at(root, &["add", "-f", "."]);
        at(root, &["commit", "-m", "base"]);
        at(root, &["switch", "-c", "layer"]);
        put("cart", "same\nnew\n");
        at(root, &["mv", ".env", "public"]);
        at(root, &["rm", ".env.local", "old-file"]);
        put("report", "token=also-hidden\na large addition to disguise a move from Git\n");
        std::fs::create_dir(root.join("old-file")).unwrap();
        put("old-file/.env", "hidden child\n");
        std::os::unix::fs::symlink("../hidden", root.join("link")).unwrap();
        put("added", "new line\n");
        at(root, &["add", "-f", "."]);
        at(root, &["commit", "-m", "layer"]);
        let tip = at(root, &["rev-parse", "HEAD"]);
        at(root, &["switch", "main"]);
        put("later", "parent only\n");
        at(root, &["add", "-f", "later"]);
        at(root, &["commit", "-m", "parent moved"]);
        let parent = at(root, &["rev-parse", "HEAD"]);
        put("cart", "staged content\n");
        at(root, &["add", "cart"]);
        put("cart", "uncommitted\n");
        put(".gitattributes", "cart -diff\nadded diff=custom\n");
        at(root, &["add", "-f", ".gitattributes"]);
        at(root, &["config", "diff.custom.textconv", "false"]);
        at(root, &["config", "diff.external", "false"]);
        let index = std::fs::read(root.join(".git/index")).unwrap();
        let summary = layer_diff(root, &parent, &tip, true).unwrap();
        let full = layer_diff(root, &parent, &tip, false).unwrap();
        assert_eq!(index, std::fs::read(root.join(".git/index")).unwrap());
        assert!(summary.git && full.git);
        assert!(summary.files.iter().all(|f| f.rows.is_empty() && f.change.is_none()));
        let stats = |d: &CheckoutDiff| d.files.iter().map(|f| (f.file.clone(), f.added, f.removed)).collect::<Vec<_>>();
        assert_eq!(stats(&summary), stats(&full));
        assert!(!full.files.iter().any(|f| f.file == "later"));
        let file = |path: &str| full.files.iter().find(|f| f.file == path).unwrap();
        let cart = file("cart");
        assert_eq!((cart.added, cart.removed), (1, 1));
        assert_eq!(cart.rows.iter().map(|r| (r.text.as_str(), r.old, r.new)).collect::<Vec<_>>(),
            [("same", Some(1), Some(1)), ("old", Some(2), None), ("new", None, Some(2))]);
        assert_eq!(file("added").rows[0].kind, "add");
        assert_eq!(file("old-file").rows[0].text, "removed");
        assert_eq!(file("public").from.as_deref(), Some(".env"));
        for path in ["public", "report", "old-file/.env", "link"] {
            assert!(file(path).cut && file(path).rows.is_empty(), "{path}");
        }
        assert!(!serde_json::to_string(&full).unwrap().contains("hidden"));
        assert!(layer_diff(root, "main", &tip, false).is_err());
    }

    #[test]
    fn layer_diff_keeps_counts_beyond_the_size_and_row_limits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        at(root, &["init", "-b", "main"]);
        at(root, &["commit", "--allow-empty", "-m", "base"]);
        let parent = at(root, &["rev-parse", "HEAD"]);
        std::fs::write(root.join("large"), "a".repeat(LAYER_FILE as usize + 1)).unwrap();
        std::fs::write(root.join("many"), "line\n".repeat(50_001)).unwrap();
        at(root, &["add", "-f", "."]);
        at(root, &["commit", "-m", "large"]);
        let tip = at(root, &["rev-parse", "HEAD"]);
        let diff = layer_diff(root, &parent, &tip, false).unwrap();
        assert!(diff.files.iter().all(|f| f.cut));
        assert_eq!((diff.files[0].added, diff.files[0].rows.len()), (1, 0));
        assert_eq!((diff.files[1].added, diff.files[1].rows.len()), (50_001, 50_000));
    }

    fn row(kind: &str, old: u64, new: u64) -> Row {
        Row { kind: kind.into(), old: Some(old).filter(|n| *n > 0), new: Some(new).filter(|n| *n > 0), text: format!("{kind} {old} {new}"), threads: vec![] }
    }
    fn file(path: &str, rows: Vec<Row>) -> File {
        let count = |kind: &str| rows.iter().filter(|r| r.kind == kind).count() as u64;
        File { path: path.into(), added: count("add"), removed: count("del"), rows: Some(rows) }
    }
    fn stop(file: &str, line: u64) -> Stop { Stop { file: file.into(), line, side: "new".into(), why: "why".into(), ..Default::default() } }
    fn on(id: &str, file: &str, line: u64) -> Thread { Thread { id: id.into(), file: file.into(), line, side: "new".into(), state: "open".into(), ..Default::default() } }

    #[test]
    fn a_changed_picture_is_told_before_and_after_and_nothing_else_is() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let run = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&root).args(["-c", "user.name=a", "-c", "user.email=a@b"]).args(args).status().unwrap().success(), "{args:?}");
        let png = |width: u32| {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::RgbImage::new(width, 1).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
            bytes.into_inner()
        };
        let folder = root.to_str().unwrap();
        run(&["init", "-q"]);
        for (name, bytes) in [("shelf.png", png(1)), ("same.png", png(1)), ("note.png", b"words".to_vec())] { std::fs::write(root.join(name), bytes).unwrap(); }
        run(&["add", "."]);
        run(&["commit", "-qm", "one"]);
        std::fs::write(root.join("shelf.png"), png(3)).unwrap();
        std::fs::write(root.join("note.png"), "<svg/>").unwrap();
        std::fs::write(root.join("new.gif"), "GIF89a").unwrap();
        std::fs::write(root.join(".env"), png(1)).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", root.join("link.png")).unwrap();
        // (git knows it, so it is one of the change's files)
        run(&["add", "link.png"]);
        let of = |path: &str, before| picture(folder, path, before);
        let (was, now) = (of("shelf.png", true).unwrap(), of("shelf.png", false).unwrap());
        assert_eq!((&was["width"], &was["type"], &now["width"]), (&json!(1), &json!("image/png"), &json!(3)));
        // by its first bytes, not its name
        for before in [true, false] { assert_eq!(of("note.png", before).unwrap()["why"], "Not a picture mallee can show."); }
        assert_eq!(of("new.gif", true).unwrap(), json!({}));
        assert_eq!(of("link.png", false).unwrap(), json!({}), "a link leads nowhere");
        // only files of this change, none kept shut, no way out of the checkout
        for path in ["same.png", ".env", "../shelf.png", "/etc/hosts", "./shelf.png", ""] { assert!(of(path, false).is_err(), "{path}"); }
        // and says what became of each file
        let said = |path: &str, key: &str| read(folder).unwrap()["stops"].as_array().unwrap().iter().find(|s| s["file"] == path).map(|s| s[key].clone()).unwrap_or_default();
        assert_eq!((said("shelf.png", "change"), said("new.gif", "change")), (json!("changed"), json!("new")));
        run(&["mv", "same.png", "moved.png"]);
        assert_eq!((said("moved.png", "change"), said("moved.png", "from")), (json!("renamed"), json!("same.png")));
        // the review names each picture's bytes, so that one looked at says when it is another
        let blob = |path: &str| read(folder).unwrap()["stops"].as_array().unwrap().iter().find(|s| s["file"] == path).map(|s| s["blob"].clone()).unwrap_or_default();
        let was = blob("shelf.png");
        assert!(was.as_str().is_some_and(|id| id.len() >= 40), "{was}");
        std::fs::write(root.join("shelf.png"), png(4)).unwrap();
        assert_ne!(blob("shelf.png"), was);
        // and the old side's id, which only another base changes
        let (old, new) = (said("shelf.png", "was"), blob("shelf.png"));
        assert!(old.as_str().is_some_and(|id| id.len() >= 40) && old != new, "{old} {new}");
        assert_eq!((said("new.gif", "was"), said("moved.png", "was").is_string()), (Value::Null, true));
        // one too big to show isn't read, and still has a name that changes with it
        std::fs::write(root.join("big.png"), vec![0; PICTURE as usize + 1]).unwrap();
        assert!(blob("big.png").as_str().is_some_and(|id| id.starts_with(&format!("{}-", PICTURE + 1))));
        assert_eq!(said("big.png", "change"), json!("new"));
        assert_eq!((blob("link.png"), blob(".env")), (Value::Null, Value::Null));
        std::fs::remove_file(root.join("shelf.png")).unwrap();
        assert_eq!((blob("shelf.png"), said("shelf.png", "change")), (Value::Null, json!("deleted")));
        assert_eq!((of("shelf.png", false).unwrap(), of("shelf.png", true).unwrap()["width"].clone()), (json!({}), json!(1)));
    }

    #[test]
    fn two_thousand_new_pictures_are_read_by_a_few_gits() {
        // (in a process of its own: what counts them is set in the environment, which the other tests share)
        const AT: &str = "MALLEE_TEST_PICTURES";
        if let Ok(folder) = std::env::var(AT) {
            let v = read(&folder).unwrap();
            let stops = v["stops"].as_array().unwrap();
            assert!(stops.len() == 2000 && stops.iter().all(|s| s["change"] == "new" && s["blob"].is_string()), "{:?}", stops.first());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (root, trace) = (dir.path().join("shop"), dir.path().join("trace"));
        std::fs::create_dir(&root).unwrap();
        assert!(std::process::Command::new("git").arg("-C").arg(&root).args(["init", "-q"]).status().unwrap().success());
        for i in 0..2000 { std::fs::write(root.join(format!("shelf-{i}.png")), format!("\0{i}")).unwrap(); }
        let name = format!("{}::two_thousand_new_pictures_are_read_by_a_few_gits", module_path!().split_once("::").unwrap().1);
        let out = std::process::Command::new(std::env::current_exe().unwrap()).args([&name, "--exact"]).env(AT, &root).env("GIT_TRACE2_EVENT", &trace).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let started = std::fs::read_to_string(&trace).unwrap().matches(r#""event":"start""#).count();
        assert!((1..40).contains(&started), "{started} gits");
    }

    #[test]
    fn every_changed_line_and_finding_is_under_one_stop() {
        // two stops in one new file, out of order; one in the middle of an old one; a file on no path
        let new = file("a.rs", (1..=30).map(|n| row("add", 0, n)).collect());
        let mut old: Vec<Row> = (1..=60).map(|n| row("context", n, n)).collect();
        old.splice(29..30, [row("del", 30, 0), row("add", 0, 30)]);
        let v = told(&[new, file("b.rs", old), file("c.rs", vec![row("add", 0, 1)])], &[stop("a.rs", 20), stop("b.rs", 30), stop("a.rs", 1)],
            &[on("t1", "a.rs", 25), on("t2", "a.rs", 2), on("t3", "b.rs", 30), on("t4", "", 0), on("t5", "c.rs", 99)]);
        let stops = v["stops"].as_array().unwrap();
        let brief: Vec<_> = stops.iter().map(|s| (s["file"].as_str().unwrap(), s["added"].as_u64().unwrap(), s["findings"].as_array().unwrap().iter().map(|f| f["id"].as_str().unwrap()).collect::<Vec<_>>())).collect();
        assert_eq!(brief, [("", 0, vec!["t4"]), ("a.rs", 11, vec!["t1"]), ("b.rs", 1, vec!["t3"]), ("a.rs", 19, vec!["t2"]), ("c.rs", 1, vec!["t5"])]);
        assert_eq!((v["added"].as_u64(), v["removed"].as_u64(), v["files"].as_u64(), v["cut"].as_bool()), (Some(32), Some(1), Some(3), Some(false)));
        // three lines each side of the change, and nothing said of what is above and below
        let rows = stops[2]["rows"].as_array().unwrap();
        assert_eq!((rows.len(), rows[0]["new"].as_u64(), rows[3]["kind"].as_str()), (8, Some(27), Some("del")));
    }

    #[test]
    fn a_checkout_is_read_before_its_first_commit_and_only_open_findings_are_fixed() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, folder) = (tmp.path(), tmp.path().to_str().unwrap());
        let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=A", "-c", "user.email=a@example.com"]).args(args).output().unwrap().status.success(), "{args:?}");
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("shed.txt"), "rake\nspade\n").unwrap();
        let v = read(folder).unwrap();
        assert_eq!((v["added"].as_u64(), v["stops"][0]["rows"][1]["text"].as_str(), v["cut"].as_bool()), (Some(2), Some("spade"), Some(false)), "{v}");
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "A shed"]);
        assert!(!kept(folder) && matches!(fix(folder, &json!({"findings": ["t1"]})), Err(Refusal::ReviewChanged)));
        std::fs::write(dir.join("shed.txt"), "rake\nspade\nhoe\n").unwrap();
        let reviews = Reviews::at(dir);
        reviews.open(&mallee_review::Open::Worktree).unwrap();
        reviews.add(&mallee_review::Add { file: "shed.txt".into(), line: 3, kind: Some("issue".into()), severity: Some("major".into()), body: "Two hoes.".into(), ..Default::default() }).unwrap();
        assert!(kept(folder));
        let v = read(folder).unwrap();
        let id = v["stops"][0]["findings"][0]["id"].as_str().unwrap().to_owned();
        // the person's own words come after the task, whole
        let words = fix(folder, &json!({"findings": [id], "text": "Mind the rake.\nIt is old."})).unwrap();
        assert!(words.contains(&id) && words.ends_with("\n\nMind the rake.\nIt is old."), "{words}");
        for p in [json!({"findings": []}), json!({"findings": [1]}), json!({"findings": [id], "text": "\u{1b}[31m"})] { assert!(fix(folder, &p).is_err(), "{p}"); }
        reviews.address(&id, "Bought").unwrap();
        assert!(matches!(fix(folder, &json!({"findings": [id]})), Err(Refusal::ReviewChanged)));
    }

    #[test]
    fn no_program_of_the_repositorys_is_run_and_no_link_is_followed_out_of_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, ran) = (tmp.path().join("shop"), tmp.path().join("ran"));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(tmp.path().join("private"), "the secret\n").unwrap();
        let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=A", "-c", "user.email=a@example.com"]).args(args).output().unwrap().status.success(), "{args:?}");
        git(&["init", "-q", "-b", "main"]);
        std::os::unix::fs::symlink(tmp.path().join("private"), dir.join("link")).unwrap();
        std::fs::write(dir.join("cart.txt"), "one\n").unwrap();
        git(&["add", "."]);
        let folder = dir.to_str().unwrap();
        let v = read(folder).unwrap().to_string();
        assert!(v.contains("one") && !v.contains("the secret"), "before the first commit: {v}");
        git(&["commit", "-q", "-m", "A shop"]);
        let program = format!("touch '{}'; cat", ran.display());
        for key in ["diff.external", "diff.shop.command", "diff.shop.textconv"] { git(&["config", key, &program]); }
        std::fs::write(dir.join(".git/info/attributes"), "*.txt diff=shop\n").unwrap();
        std::fs::write(dir.join("cart.txt"), "one\ntwo\n").unwrap();
        assert_eq!(read(folder).unwrap()["added"], 1);
        // and with a review kept there, whose path can name a file outside
        let reviews = Reviews::at(&dir);
        reviews.open(&mallee_review::Open::Worktree).unwrap();
        assert!(read(folder).unwrap().to_string().contains("two"));
        assert!(!ran.exists(), "a program of the repository's was run");
        for path in ["../private", "/etc/hosts", "link"] { assert!(!within(&dir, path), "{path}"); }
        assert!(within(&dir, "cart.txt") && within(&dir, "was/deleted.txt"));
    }

    #[test]
    fn no_line_of_a_file_that_can_hold_secrets_is_told() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("shop");
        std::fs::create_dir(&dir).unwrap();
        let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=A", "-c", "user.email=a@example.com"]).args(args).output().unwrap().status.success(), "{args:?}");
        git(&["init", "-q", "-b", "main"]);
        for (file, text) in [(".env", "KEY=hidden one\nPORT=hidden two\n"), ("old.pem", "hidden three\n"), ("deploy.key", "hidden four\n"), ("cart.txt", "one\n")] { std::fs::write(dir.join(file), text).unwrap(); }
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "A shop"]);
        // changed, gone, new, and renamed: once as git knows it, once only on the disk
        std::fs::write(dir.join(".env"), "KEY=hidden five\nPORT=hidden two\n").unwrap();
        std::fs::write(dir.join(".env.local"), "hidden six\n").unwrap();
        git(&["mv", "old.pem", "notes.txt"]);
        std::fs::rename(dir.join("deploy.key"), dir.join("more.txt")).unwrap();
        for (file, text) in [("cart.txt", "one\ntwo\n"), (".env.example", "KEY=\n")] { std::fs::write(dir.join(file), text).unwrap(); }
        let holds = |kept: bool| {
            let v = read(dir.to_str().unwrap()).unwrap();
            assert!(!v.to_string().contains("hidden") && v.to_string().contains("two") && v.to_string().contains("KEY="), "review kept {kept}: {v}");
            for file in [".env", ".env.local", "old.pem", "notes.txt", "deploy.key", "more.txt"] {
                let stop = v["stops"].as_array().unwrap().iter().find(|s| s["file"] == file).unwrap_or_else(|| panic!("{file} isn't named: {v}"));
                assert!(stop["rows"] == json!([]) && stop["cut"] == true && stop["added"].as_u64().unwrap() + stop["removed"].as_u64().unwrap() > 0, "{stop}");
            }
            v
        };
        holds(false);
        let reviews = Reviews::at(&dir);
        reviews.open(&mallee_review::Open::Worktree).unwrap();
        reviews.add(&mallee_review::Add { file: ".env".into(), line: 1, body: "Not here.".into(), suggest: Some("hidden seven".into()), ..Default::default() }).unwrap();
        assert!(holds(true).to_string().contains("Not here."));
    }

    #[test]
    fn rows_left_out_are_said_to_be() {
        let long = file("a.rs", (1..=1000).map(|n| row("add", 0, n)).collect());
        let v = told(&[long, File { path: "big.bin".into(), added: 7, removed: 2, rows: None }], &[], &[]);
        assert_eq!((v["stops"][0]["rows"].as_array().unwrap().len(), v["stops"][0]["added"].as_u64(), v["cut"].as_bool()), (STOP_ROWS, Some(1000), Some(true)));
        assert_eq!((v["stops"][1]["added"].as_u64(), v["stops"][1]["rows"].as_array().unwrap().len()), (Some(7), 0));
        let cut = |files: &[File]| told(files, &[], &[])["stops"].as_array().unwrap().iter().map(|s| s["cut"].as_bool().unwrap()).collect::<Vec<_>>();
        assert_eq!(cut(&[file("a.rs", vec![row("add", 0, 1)]), File { path: "big.bin".into(), added: 7, removed: 2, rows: None }]), [false, true], "each says it of itself");
        assert_eq!(told(&[file("a.rs", vec![Row { text: "é".repeat(900), ..row("add", 0, 1) }])], &[], &[])["stops"][0]["rows"][0]["text"].as_str().unwrap().chars().count(), WIDE + 1);
        let all = (0..20).map(|i| file(&format!("{i}.rs"), (1..=300).map(|n| row("add", 0, n)).collect())).collect::<Vec<_>>();
        let v = told(&all, &[], &[]);
        assert_eq!((v["stops"].as_array().unwrap().iter().map(|s| s["rows"].as_array().unwrap().len()).sum::<usize>(), v["cut"].as_bool()), (ALL_ROWS, Some(true)));
    }

    #[test]
    fn a_secret_renamed_after_a_review_opened_is_still_refused_by_file() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("shop");
        std::fs::create_dir(&dir).unwrap();
        let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=A", "-c", "user.email=a@example.com"]).args(args).output().unwrap().status.success(), "{args:?}");
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.join(".env"), "KEY=hidden\nPORT=1234\n").unwrap();
        std::fs::write(dir.join("cart.txt"), "one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "init"]);
        std::fs::write(dir.join("cart.txt"), "one\ntwo\n").unwrap();
        Reviews::at(&dir).open(&mallee_review::Open::Worktree).unwrap();
        std::fs::rename(dir.join(".env"), dir.join("env.bak")).unwrap();
        assert!(super::file(dir.to_str().unwrap(), "env.bak").is_err(), "env.bak moved after review opened must be refused");
    }

    #[test]
    fn a_kept_shut_file_emptied_and_moved_to_another_name_is_hidden_by_changes_and_file() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("shop");
        std::fs::create_dir(&dir).unwrap();
        let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=A", "-c", "user.email=a@example.com"]).args(args).output().unwrap().status.success(), "{args:?}");
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.join(".env"), "KEY=hidden_one\nPORT=hidden_two\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "init"]);
        std::fs::write(dir.join("env.bak"), "KEY=hidden_one\nPORT=hidden_two\n").unwrap();
        std::fs::write(dir.join(".env"), "").unwrap();
        let v = read(dir.to_str().unwrap()).unwrap();
        assert!(!v.to_string().contains("hidden_"), "Changes must hide env.bak when .env was emptied: {v}");
        assert!(super::file(dir.to_str().unwrap(), "env.bak").is_err(), "file() must refuse env.bak when .env was emptied");
    }
}
