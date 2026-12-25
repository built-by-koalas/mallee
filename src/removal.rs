//! Inspect one exact checkout, fail closed on lookup errors and never terminate a process.
use crate::{impact::Preview, job::Run, mux, tmux};
use sha2::{Digest, Sha256};
use std::{os::unix::fs::MetadataExt, path::Path};

fn git(path: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = std::process::Command::new("git").current_dir(path).arg("--no-optional-locks").args(args).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(out.stdout) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
}

// Git folds ignored trees into one status row. Editing a nested file does not touch its
// parent's timestamps. Include each entry, without reading file contents or following links.
fn stamp_ignored(path: &Path, hash: &mut Sha256) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let m = path.symlink_metadata()?;
    let bytes = path.as_os_str().as_bytes();
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
    for n in [m.dev(), m.ino(), m.len(), m.ctime() as u64, m.ctime_nsec() as u64, m.mtime() as u64, m.mtime_nsec() as u64] {
        hash.update(n.to_le_bytes());
    }
    if m.is_dir() {
        let mut entries = std::fs::read_dir(path)?.map(|e| e.map(|e| e.file_name())).collect::<Result<Vec<_>, _>>()?;
        entries.sort_unstable();
        for name in entries { stamp_ignored(&path.join(name), hash)?; }
    }
    Ok(())
}

fn changes(p: &mut Preview, status: &[u8], hash: &mut Sha256) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;

    let mut entries = status.split(|b| *b == 0).filter(|s| !s.is_empty());
    while let Some(row) = entries.next() {
        if row.len() < 4 || row[2] != b' ' { return Err("could not read Git status".into()); }
        let name = &row[3..];
        let samples = match &row[..2] {
            b"!!" => {
                p.ignored += 1;
                let file = Path::new(&p.path).join(std::ffi::OsStr::from_bytes(name.strip_suffix(b"/").unwrap_or(name)));
                stamp_ignored(&file, hash).map_err(|e| format!("{}: {e}", file.display()))?;
                &mut p.ignored_samples
            }
            b"??" => {
                p.untracked += 1;
                &mut p.samples
            }
            xy => {
                if xy.iter().any(|c| matches!(c, b'R' | b'C')) {
                    entries.next().ok_or("incomplete rename from Git")?;
                }
                p.tracked += 1;
                &mut p.samples
            }
        };
        if samples.len() < 4 {
            samples.push(String::from_utf8_lossy(name).chars().map(|c| if c.is_control() { '�' } else { c }).collect());
        }
    }
    Ok(())
}

fn running(path: &str) -> Result<Vec<String>, String> {
    let mut found = std::collections::BTreeSet::new();
    let session = tmux::session(path);
    let fmt = "#{session_name}\t#{pane_id}\t#{pane_dead}\t#{@mallee_agent}\t#{@mallee_worktree}\t#{@mallee_space}\t#{pane_current_command}\t#{pane_current_path}\t#{session_path}\t#{@mallee_checkout}\t#{@mallee_job}";
    let rows = match tmux::run(&["list-panes", "-a", "-F", fmt]) {
        Ok(rows) => rows,
        Err(e) if e.contains("no server running") || e.contains("error connecting") && e.contains("No such file or directory") => String::new(),
        Err(e) => return Err(format!("could not check running terminals: {e}")),
    };
    for line in rows.lines() {
        let fields: Vec<_> = line.splitn(11, '\t').collect();
        let [place, pane, dead, agent, wt, space, program, cwd, base, owner, metadata] = fields.as_slice() else {
            return Err("could not identify a running terminal".into());
        };
        if *dead == "1" { continue; }
        if place.starts_with("mallee-job-") && let Ok(job) = serde_json::from_str::<Run>(metadata) {
            if job.wt == path { found.insert(format!("job {} ({})", job.name, job.owner)); }
            continue;
        }
        let owns = |dir: &str| !dir.is_empty() && Path::new(dir).starts_with(path);
        if owns(wt) || owns(owner) || owns(cwd) || (wt.is_empty() && (*space == session || *place == session || owns(base))) {
            let who = if agent.is_empty() { *program } else { *agent };
            found.insert(format!("{who} {pane} in {place}"));
        }
    }
    if mux::under() != mux::Mux::Tmux {
        for pane in mux::all_panes() {
            if pane.worktree.trim_end_matches('/') == path || pane.worktree.is_empty() && pane.session == session {
                found.insert(format!("{} {}", pane.agent, pane.id));
            }
        }
    }
    Ok(found.into_iter().collect())
}

/// The one worktree `target` means, to be taken away: a path is its own top, never a folder in it, and a word that is
/// one's name and another's branch is neither.
fn meant(repo: &mallee_branches::Repo, target: &str) -> Result<mallee_branches::Worktree, String> {
    let at = if target.contains('/') || target == "." { std::fs::canonicalize(target).ok() } else { None };
    let all = repo.worktrees()?;
    let fits: Vec<_> = all.iter().filter(|w| at.as_ref() == Some(&w.path) || w.name.eq_ignore_ascii_case(target)
        || w.branch.as_deref() == Some(target) || w.path.file_name().is_some_and(|n| n == target)).collect();
    match fits[..] {
        // (its path again: one whose .git is gone is refused there)
        [w] => repo.resolve(w.path.to_str().ok_or("worktree path is not UTF-8")?),
        [] => Err(format!("no worktree called {target:?}. Give its name, its branch or its own folder")),
        _ => Err(format!("{target:?} could be {}. Give the full path", fits.iter().map(|w| w.path.display().to_string()).collect::<Vec<_>>().join(" or "))),
    }
}

pub fn preview(root: &str, target: &str) -> Result<Preview, String> {
    let repo = mallee_branches::Repo::open(Path::new(root))?;
    let w = meant(&repo, target)?;
    if w.main { return Err(format!("{target} is the main checkout")); }
    let path = w.path.to_str().ok_or("worktree path is not UTF-8")?;
    let mut p = Preview {
        name: w.name, path: path.into(), branch: w.branch, head: w.head,
        ..Default::default()
    };
    if !w.adopted { p.blockers.push("Mallee did not make this worktree. Delete it with git worktree remove".into()); }
    if w.git_dir.join("locked").exists() { p.blockers.push("Git has locked this worktree".into()); }
    if p.branch.is_none() && !git(&w.path, &["rev-list", "-1", "HEAD", "--not", "--branches", "--remotes", "--tags"])?.is_empty() {
        p.blockers.push("Detached commits have no branch or tag. Create a branch first".into());
    }
    let status = git(&w.path, &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignored=matching", "--ignore-submodules=none"])?;
    let mut hash = Sha256::new();
    // Same path, branch and HEAD can all be reused by a freshly created checkout.
    let m = w.path.join(".git").symlink_metadata().map_err(|e| e.to_string())?;
    for n in [m.dev(), m.ino(), m.ctime() as u64, m.ctime_nsec() as u64] { hash.update(n.to_le_bytes()); }
    hash.update(&status);
    changes(&mut p, &status, &mut hash)?;
    p.running = running(path)?;
    hash.update(serde_json::to_vec(&p).map_err(|e| e.to_string())?);
    p.stamp = crate::hex(&hash.finalize()[..16]);
    Ok(p)
}

/// A worktree just made for something that may not start, to be taken back while nothing in it changed.
pub struct Made {
    pub path: String,
    root: String,
    stamp: String,
    /// The branch, and the commit it began at, when it was made with it.
    branch: Option<(String, String)>,
}

/// `alone::create_worktree` on this machine.
pub fn make(spec: &crate::branch::WorktreeSpec) -> Result<Made, String> {
    let root = spec.checkout.clone();
    let before = git(Path::new(&root), &["for-each-ref", "--format=%(refname)", "refs/heads"])?;
    let path = crate::alone::create_worktree(spec)?;
    // One that cannot be looked at has no stamp, and is never taken back.
    let p = preview(&root, &path).unwrap_or_default();
    let branch = p.branch.map(|b| format!("refs/heads/{b}")).filter(|b| !String::from_utf8_lossy(&before).lines().any(|l| l == b));
    let branch = branch.and_then(|b| {
        let tip = git(Path::new(&root), &["rev-parse", "--verify", &b]).ok()?;
        Some((b, String::from_utf8_lossy(&tip).trim().to_owned()))
    });
    Ok(Made { path, root, stamp: p.stamp, branch })
}

impl Made {
    /// Takes it away, and the branch if that was made with it: both only as they were made. Else why it stays, or
    /// the branch that does.
    pub fn take_back(self) -> Result<Option<String>, String> {
        // Ignored files are the project's own, copied in as it was made: one changed since changes the stamp.
        remove(&self.root, &self.path, Some(&self.stamp), true)?;
        let Some((branch, tip)) = self.branch else { return Ok(None) };
        let gone = git(Path::new(&self.root), &["update-ref", "-d", &branch, &tip]).is_ok();
        Ok((!gone).then(|| branch.trim_start_matches("refs/heads/").to_owned()))
    }
}

pub fn describe(p: &Preview) -> String {
    let mut lines = vec![format!("{} · {}", p.name, p.path), match &p.branch {
        Some(branch) => format!("Branch {branch} stays"),
        None => format!("Detached at {}", p.head),
    }];
    lines.extend(p.problems());
    if p.ignored > 0 { lines.push(p.ignored_note()); }
    if p.blocked() { lines.push("Removal blocked".into()); }
    else { lines.push(format!("Confirmation: {}", p.stamp)); }
    lines.join("\n")
}

pub fn remove(root: &str, target: &str, stamp: Option<&str>, ignored: bool) -> Result<String, String> {
    let p = preview(root, target)?;
    if p.blocked() { return Err(format!("{} stays: {}", p.name, p.problems().join(" · "))); }
    if stamp.is_some_and(|stamp| stamp != p.stamp) { return Err("Worktree changed. Review a fresh preview before removing it".into()); }
    if p.ignored > 0 && (stamp.is_none() || !ignored) {
        return Err(format!("{} stays: {}. Review mallee worktree preview first, then use --confirm <stamp> --include-ignored", p.name, p.ignored_note()));
    }
    let repo = mallee_branches::Repo::open(Path::new(root))?;
    let file = crate::api::panes::file(&p.path);
    let _turn = if file.exists() || crate::api::side::enabled() { Some(crate::files::turn(&file)?) } else { None };
    let record = repo.remove(&p.path, false)?;
    if let Err(e) = std::fs::remove_file(&file) && e.kind() != std::io::ErrorKind::NotFound {
        return Err(format!("Removed the worktree but could not forget its tabs: {e}"));
    }
    if p.branch.is_some() { Ok(format!("removed {}; its branch stays", record.name)) } else { Ok(format!("removed {} (detached)", record.name)) }
}
