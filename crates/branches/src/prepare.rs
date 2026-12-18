//! A new worktree readied as mallee readies one before its setup runs: the paths
//! the config's `clone` names come over from the main checkout, and with `commit_times` its files
//! carry their last commit's time.

use crate::git;
use std::collections::HashMap;
use std::fs::{File, FileTimes};
use std::path::{Component, Path};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Readies `path`, a new worktree of the repository whose main checkout is `root`.
pub fn prepare(root: &Path, path: &Path, clone: &[String], commit_times: bool) -> Result<(), String> {
    for pattern in clone {
        clone_into(root, path, pattern)?;
    }
    if commit_times {
        for (name, at) in last_commits(path)? {
            // a tracked file the checkout left out (sparse, or deleted) is not an error
            if let Ok(f) = File::open(path.join(&name)) {
                f.set_times(FileTimes::new().set_accessed(at).set_modified(at)).map_err(|e| format!("{name}: {e}"))?;
            }
        }
    }
    Ok(())
}

/// What a pattern matches in the main checkout, copied to the same place in the worktree; never
/// over what the worktree has already.
fn clone_into(root: &Path, path: &Path, pattern: &str) -> Result<(), String> {
    let p = Path::new(pattern);
    if p.is_absolute() || p.components().all(|c| c == Component::CurDir) || p.components().next() == Some(Component::ParentDir) {
        return Err(format!("clone {pattern:?}: name a path inside the repository"));
    }
    let all = glob::glob(&root.join(p).to_string_lossy()).map_err(|e| format!("clone {pattern:?}: {e}"))?;
    for from in all.flatten() {
        let Ok(rel) = from.strip_prefix(root) else { continue };
        let to = path.join(rel);
        if to.symlink_metadata().is_ok() {
            continue;
        }
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        copy_tree(&from, &to).map_err(|e| format!("clone {}: {e}", rel.display()))?;
    }
    Ok(())
}

/// A file or folder copied with its modes and times: a copy-on-write clone where the disk makes
/// them (APFS, btrfs, xfs), else a plain copy.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    let cp = |args: &[&str]| {
        let out = crate::at::command(Command::new("cp").args(args).arg(from).arg(to)).output().map_err(|e| format!("cp: {e}"))?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
    };
    if cfg!(target_os = "macos") {
        if cp(&["-cRp"]).is_ok() {
            return Ok(());
        }
        // -c fails outright on a volume without clones, and may leave part of a copy
        let _ = std::fs::remove_dir_all(to).or_else(|_| std::fs::remove_file(to));
        return cp(&["-Rp"]);
    }
    cp(&["-R", "--reflink=auto", "--preserve=mode,timestamps,links"])
}

/// Each tracked file and the time of the last commit that touched it (CommitTimes).
fn last_commits(dir: &Path) -> Result<HashMap<String, SystemTime>, String> {
    let listed = git(dir, &["-c", "core.quotepath=off", "ls-files"])?;
    let want: std::collections::HashSet<&str> = listed.lines().filter(|l| !l.is_empty()).collect();
    // newest first: the first time a path appears is its last change
    let history = git(dir, &["-c", "core.quotepath=off", "log", "--format=@%ct", "--name-only", "--no-renames", "HEAD"])?;
    let mut times = HashMap::new();
    let mut at = UNIX_EPOCH;
    for line in history.lines() {
        if times.len() == want.len() {
            break;
        }
        if let Some(stamp) = line.strip_prefix('@') {
            at = UNIX_EPOCH + Duration::from_secs(stamp.parse().map_err(|_| format!("git log gave a time {stamp:?}"))?);
        } else if want.contains(line) {
            times.entry(line.to_string()).or_insert(at);
        }
    }
    Ok(times)
}
