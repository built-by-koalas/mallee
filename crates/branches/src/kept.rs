//! What git said, kept until a file it read it from changes. A mallee asks the same few things of every
//! checkout every few seconds, and a program started each time costs far more than a look at the files'
//! times (macOS checks each one it starts). Only here: another machine's files are not looked at.

use crate::{Worktree, at};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Asked again after this long whatever the files say, while someone looks and while no one does: git's
/// settings and the files in a submodule are not looked at.
const AT_MOST: (Duration, Duration) = (Duration::from_secs(60), Duration::from_secs(300));
static AWAY: AtomicBool = AtomicBool::new(false);

/// Whether anyone looks at what this program shows; so until it is told otherwise.
pub fn looked(on: bool) {
    AWAY.store(!on, Relaxed);
}

fn at_most() -> Duration {
    if AWAY.load(Relaxed) { AT_MOST.1 } else { AT_MOST.0 }
}

/// A file written this close to the question may be written again in the same tick of its clock; one from
/// later than the question is by a clock ahead of this one, and never trusted.
const SETTLED: i64 = 2;
/// Past this many tracked files, `git status` each time is the cheaper look.
const MANY: usize = 20_000;

/// Which file is there and when it, its name or its mode last changed; None where there is none.
type Mark = Option<(u64, i64, i64, u64)>;

fn mark(path: &Path) -> Mark {
    std::fs::symlink_metadata(path).ok().map(|m| (m.ino(), m.ctime(), m.ctime_nsec(), m.len()))
}

fn seconds() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn settled(mark: &Mark, asked: i64) -> bool {
    mark.is_none_or(|m| m.1 < asked - SETTLED)
}

struct Said {
    at: Instant,
    files: Vec<(PathBuf, Mark)>,
    said: Result<String, String>,
}

/// Whether git answered: with words, or that there is no such thing. Any other failure is asked again.
fn answered(said: &Result<String, String>, files: &[(PathBuf, Mark)]) -> bool {
    match said {
        Ok(_) => true,
        // `rev-parse --verify --quiet` says no by saying nothing
        Err(e) if e.starts_with("git rev-parse --verify --quiet ") => e.ends_with(": "),
        Err(e) if e.contains("not a git repository") => files.iter().all(|(_, m)| m.is_none()),
        Err(e) => e.starts_with("git symbolic-ref ") && e.contains("is not a symbolic ref"),
    }
}

type Answers = HashMap<(PathBuf, String), Said>;
static SAID: Mutex<Option<Answers>> = Mutex::new(None);

/// `crate::git`, asked again only once one of the files that answer was read from (`read`) has changed.
pub(crate) fn git(dir: &Path, args: &[&str], read: impl FnOnce() -> Vec<PathBuf>) -> Result<String, String> {
    if !at::At::now().is_here() {
        return crate::git(dir, args);
    }
    let key = (std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()), args.join("\n"));
    let lock = || SAID.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = lock().get_or_insert_default().get(&key)
        && s.at.elapsed() < at_most() && s.files.iter().all(|(f, was)| mark(f) == *was)
    {
        return s.said.clone();
    }
    let asked = seconds();
    let said = crate::git(dir, args);
    let files: Vec<_> = read().into_iter().map(|f| { let m = mark(&f); (f, m) }).collect();
    let mut all = lock();
    let all = all.get_or_insert_default();
    all.retain(|k, s| *k != key && s.at.elapsed() < AT_MOST.1);
    if !files.is_empty() && files.iter().all(|(_, m)| settled(m, asked)) && answered(&said, &files) {
        all.insert(key, Said { at: Instant::now(), files, said: said.clone() });
    }
    said
}

/// What says which repository `dir` is in, or that it is in none: each .git from it up to the first there is.
pub(crate) fn placed(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for d in std::fs::canonicalize(dir).iter().flat_map(|d| d.ancestors()) {
        out.push(d.join(".git"));
        if d.join(".git").exists() { break; }
    }
    out
}

/// What says every branch, worktree and head of a repository. Git writes a ref through a file renamed
/// into place, so its folder's time says it too.
pub(crate) fn refs(common: &Path) -> Vec<PathBuf> {
    fn folders(dir: PathBuf, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) { folders(e.path(), out); }
        }
        out.push(dir);
    }
    let mut out = ["HEAD", "config", "packed-refs", "reftable", "worktrees"].map(|f| common.join(f)).to_vec();
    folders(common.join("refs"), &mut out);
    for w in std::fs::read_dir(common.join("worktrees")).into_iter().flatten().flatten() {
        out.extend(["HEAD", "gitdir", "locked", "reftable"].map(|f| w.path().join(f)));
        // a worktree's own refs: a rebase or bisect in it
        folders(w.path().join("refs"), &mut out);
    }
    out
}

struct Tree {
    index: Mark,
    /// `git ls-files -z`
    files: String,
    seen: u64,
    at: Instant,
    changed: u64,
}

static TREES: Mutex<Option<HashMap<PathBuf, Tree>>> = Mutex::new(None);

/// Everything `git status` would read, as one number, and whether all of it had settled when `asked`:
/// the index, the head, what is ignored here, each tracked file, each folder of one (a new file changes its
/// folder's time), and each submodule's head and index.
fn seen(w: &Worktree, index: &Mark, files: &str, asked: i64) -> (u64, bool) {
    let (mut hash, mut still) = (DefaultHasher::new(), settled(index, asked));
    index.hash(&mut hash);
    w.head.hash(&mut hash);
    let mut look = |path: PathBuf| {
        let m = mark(&path);
        still &= settled(&m, asked);
        m.hash(&mut hash);
    };
    look(w.path.clone());
    look(w.git_dir.join("HEAD"));
    let common = std::fs::read_to_string(w.git_dir.join("commondir")).map_or(w.git_dir.clone(), |c| w.git_dir.join(c.trim()));
    look(common.join("info/exclude"));
    let mut folders = HashSet::new();
    for f in files.split_terminator('\0') {
        look(w.path.join(f));
        // a folder tracked as a file is a submodule
        if std::fs::symlink_metadata(w.path.join(f)).is_ok_and(|m| m.is_dir()) {
            let git = w.path.join(f).join(".git");
            let own = std::fs::read_to_string(&git).ok().and_then(|s| Some(w.path.join(f).join(s.strip_prefix("gitdir:")?.trim()))).unwrap_or(git);
            // (a commit on the branch it is on leaves HEAD as it was: its log has it)
            for file in ["HEAD", "logs/HEAD", "index"] { look(own.join(file)); }
        }
        let mut up = f;
        while let Some((dir, _)) = up.rsplit_once('/') {
            if !folders.insert(dir) { break; }
            look(w.path.join(dir));
            up = dir;
        }
    }
    (hash.finish(), still)
}

/// How many files are changed, added or untracked in a worktree: `git status`, run again only once
/// something it reads has changed.
pub fn changed(w: &Worktree) -> u64 { try_changed(w).unwrap_or(0) }

/// A failed Git status is distinct from a clean worktree.
pub fn try_changed(w: &Worktree) -> Option<u64> {
    let status = || crate::git(&w.path, &["--no-optional-locks", "status", "--porcelain"]).map(|s| s.lines().count() as u64);
    if !at::At::now().is_here() || w.git_dir.as_os_str().is_empty() {
        return status().ok();
    }
    let lock = || TREES.lock().unwrap_or_else(|e| e.into_inner());
    let was = lock().get_or_insert_default().remove(&w.path);
    let (asked, index) = (seconds(), mark(&w.git_dir.join("index")));
    let (files, before) = match was {
        Some(t) if t.index == index => (t.files, Some((t.seen, t.at, t.changed))),
        _ => match crate::git(&w.path, &["ls-files", "-z"]) {
            Ok(files) => (files, None),
            Err(_) => return status().ok(),
        },
    };
    if files.bytes().filter(|&b| b == 0).count() > MANY {
        return status().ok();
    }
    // looked at before git is: what changes meanwhile is seen next time
    let (seen, still) = seen(w, &index, &files, asked);
    let (changed, at, seen) = match before {
        Some((s, at, n)) if s == seen && at.elapsed() < at_most() => (n, at, seen),
        _ => match status() {
            // 0 is no worktree's number, so the next look asks again
            Ok(n) => (n, Instant::now(), if still { seen } else { 0 }),
            Err(_) => return None,
        },
    };
    lock().get_or_insert_default().insert(w.path.clone(), Tree { index, files, seen, at, changed });
    Some(changed)
}

#[cfg(test)]
thread_local! { pub(crate) static RUN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) }; }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Repo;

    fn run(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git").current_dir(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// Written long enough ago for an answer to be kept.
    fn settle() {
        std::thread::sleep(Duration::from_millis(SETTLED as u64 * 1000 + 1100));
    }

    #[test]
    fn an_answer_is_kept_until_what_it_was_read_from_changes() {
        let tmp = std::env::temp_dir().canonicalize().unwrap().join(format!("mallee-kept-{}", std::process::id()));
        let root = tmp.join("shop");
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        run(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("src/deep/a"), "a\n").unwrap();
        run(&root, &["add", "."]);
        run(&root, &["commit", "-qm", "a"]);
        settle();
        let list = || Repo::at(&root, tmp.join("home")).unwrap().worktrees().unwrap();
        let kept = |w: &Worktree| TREES.lock().unwrap().as_ref().and_then(|t| t.get(&w.path)).is_some_and(|t| t.seen != 0);
        let one = list();
        assert_eq!((one.len(), changed(&one[0])), (1, 0));
        assert!(kept(&one[0]), "an idle checkout's status is kept");
        let refs = |args: &str| SAID.lock().unwrap().as_ref().unwrap().keys().any(|k| k.0 == root && k.1.starts_with(args));
        assert!(refs("worktree\nlist") && refs("rev-parse"));

        let plain = tmp.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(crate::common_dir(&plain), None);
        run(&plain, &["init", "-q"]);
        assert_eq!(crate::common_dir(&plain), Some(plain.join(".git")), "a folder made a repository");

        // each kind of change is seen at once
        std::fs::write(root.join("src/deep/a"), "b\n").unwrap();
        assert_eq!(changed(&one[0]), 1, "an edit");
        settle();
        assert_eq!(changed(&one[0]), 1);
        assert!(kept(&one[0]));
        std::fs::write(root.join("src/new"), "").unwrap();
        assert_eq!(changed(&one[0]), 2, "a new file in a folder with no tracked file of its own");
        run(&root, &["add", "."]);
        run(&root, &["commit", "-qm", "b"]);
        let after = list();
        assert_ne!(after[0].head, one[0].head, "a commit");
        assert_eq!(changed(&after[0]), 0);
        run(&root, &["branch", "feat/x"]);
        run(&root, &["worktree", "add", "-q", "../shop.x", "feat/x"]);
        assert_eq!(list().len(), 2, "a worktree");
        run(&root, &["switch", "-qc", "other"]);
        assert_eq!(list()[0].branch.as_deref(), Some("other"), "a switch");
        std::fs::remove_dir_all(tmp).unwrap();
    }

    /// The gits started meanwhile.
    fn runs(f: impl FnOnce()) -> Vec<String> {
        RUN.take();
        f();
        RUN.take()
    }

    #[test]
    fn sidebar_labels_do_not_probe_the_base_branch() {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!("mallee-labels-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        run(&root, &["init", "-q", "-b", "main"]);
        run(&root, &["commit", "--allow-empty", "-qm", "start"]);
        let repo = Repo::at(&root, root.join("home")).unwrap();
        let commands = runs(|| assert_eq!(repo.checkout_names().unwrap(), [(root.clone(), "main".into())]));
        assert_eq!(commands, ["worktree list --porcelain"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn git_is_started_again_only_for_a_change() {
        let tmp = std::env::temp_dir().canonicalize().unwrap().join(format!("mallee-kept-runs-{}", std::process::id()));
        let (root, lib) = (tmp.join("shop"), tmp.join("lib"));
        for d in [&root, &lib] {
            std::fs::create_dir_all(d).unwrap();
            run(d, &["init", "-q", "-b", "main"]);
            std::fs::write(d.join("a"), "a\n").unwrap();
            run(d, &["add", "."]);
            run(d, &["commit", "-qm", "a"]);
        }
        run(&root, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", lib.to_str().unwrap(), "lib"]);
        run(&root, &["commit", "-qm", "lib"]);
        settle();
        let look = || { let l = Repo::at(&root, tmp.join("home")).unwrap().worktrees().unwrap(); (l[0].head.clone(), changed(&l[0])) };
        let first = look();
        assert_eq!(first.1, 0);
        // one whole look with everything settled, then nothing to ask
        assert_eq!(runs(|| assert_eq!(look(), first)), Vec::<String>::new());

        // refs packed: the same answer, asked again; then a branch moved in them
        run(&root, &["pack-refs", "--all"]);
        assert!(!runs(|| assert_eq!(look(), first)).is_empty(), "packed-refs");
        settle();
        look();
        assert_eq!(runs(|| assert_eq!(look(), first)), Vec::<String>::new());

        let packed = root.join(".git/packed-refs");
        let had = std::fs::read_to_string(&packed).unwrap();
        std::fs::write(&packed, format!("{had}{} refs/heads/moved\n", first.0)).unwrap();
        assert!(!runs(|| assert_eq!(look(), first)).is_empty(), "packed-refs alone");

        std::fs::write(root.join("junk"), "").unwrap();
        assert_eq!(look().1, 1);
        settle();
        look();
        std::fs::write(root.join(".git/info/exclude"), "junk\n").unwrap();
        assert_eq!(look().1, 0, "ignored here");
        settle();
        look();
        run(&root.join("lib"), &["commit", "-q", "--allow-empty", "-m", "b"]);
        assert_eq!(look().1, 1, "a submodule's own commit");

        // what went wrong is asked again, though no file changed
        settle();
        let odd = || git(&root, &["no-such-command"], || vec![root.join("a")]);
        assert!(odd().is_err());
        assert_eq!(runs(|| assert!(odd().is_err())).len(), 1, "an error kept");
        // a branch that isn't there is an answer
        let none = || git(&root, &["rev-parse", "--verify", "--quiet", "nope"], || vec![root.join("a")]);
        assert!(none().is_err());
        assert_eq!(runs(|| assert!(none().is_err())).len(), 0);

        // a file from a clock ahead of this one: never trusted
        assert!(!settled(&Some((1, seconds() + 60, 0, 1)), seconds()));
        assert!(settled(&Some((1, seconds() - 60, 0, 1)), seconds()));
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn an_answer_is_taken_for_less_long_while_someone_looks() {
        assert_eq!(at_most(), Duration::from_secs(60));
        looked(false);
        assert_eq!(at_most(), Duration::from_secs(300));
        looked(true);
        assert_eq!(at_most(), Duration::from_secs(60));
    }
}
