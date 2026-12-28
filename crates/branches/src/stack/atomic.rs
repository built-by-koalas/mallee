//! The app cannot leave a stopped rebase for a person at a terminal.
use super::{Layer, Repo, git, rebasing};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

struct Tip {
    branch: String,
    before: String,
    after: String,
}

#[derive(Default)]
pub(super) struct Undo {
    started: bool,
    abort: bool,
    tips: Vec<Tip>,
}

impl Repo {
    /// Restack a local checkout under the caller's repository lock. The CLI uses
    /// restack instead, so it can leave a conflict open for manual resolution.
    pub fn restack_atomic(&self, dir: &Path, branch: &str, base: Option<&str>) -> Result<Vec<Layer>, String> {
        crate::at::here_only("a restack")?;
        crate::check_branch(branch)?;
        if rebasing(dir).is_some() || git(dir, &["branch", "--show-current"])? != branch {
            return Err("The checkout changed. Check its branch before restacking.".into());
        }
        let mut undo = Undo::default();
        let result = self.restack_inner(dir, branch, base, Some(&mut undo));
        let Err(reason) = result else { return result };
        if !undo.started { return Err(reason); }
        if let Err(e) = undo.restore(self, dir, branch) {
            let here = git(dir, &["symbolic-ref", "--short", "HEAD"])
                .or_else(|_| git(dir, &["rev-parse", "--short", "HEAD"]).map(|id| format!("detached at {id}")))
                .unwrap_or_else(|_| "unknown".into());
            let mut info = format!("{reason}\nCouldn't put the stack back: {e}\nHEAD is {here}.");
            if rebasing(dir).is_some() { info.push_str(" A rebase is still open. Check git status before using git rebase --abort."); }
            for t in undo.tips {
                let now = git(dir, &["rev-parse", "--verify", &format!("refs/heads/{}", t.branch)]).unwrap_or_else(|_| "unknown".into());
                info.push_str(&format!("\n{} was {}, restacked to {}, now {now}.", t.branch, t.before, t.after));
            }
            return Err(format!("{info}\nSave any edits. Check the branch reflogs before restoring the original tips, then switch back to {branch}."));
        }
        Err(format!("{reason} Nothing changed."))
    }
}

// A clean status can hide ignored files. Even a rebase that later aborts
// can overwrite them while checking out its parent or an intermediate commit.
pub(super) fn check(dir: &Path, layers: &[Layer], moves: &BTreeSet<&str>, base: &str) -> Result<(), String> {
    if moves.is_empty() { return Ok(()); }
    let out = Command::new("git").current_dir(dir).args(["ls-files", "--others", "--directory", "--no-empty-directory", "-z"])
        .env("GIT_NO_LAZY_FETCH", "1").output().map_err(|e| e.to_string())?;
    if !out.status.success() { return Err("Couldn't check for local files. Nothing changed.".into()); }
    let paths = std::str::from_utf8(&out.stdout).map_err(|_| "Couldn't read a local file name. Nothing changed.")?;
    let paths: Vec<_> = paths.split_terminator('\0').map(|p| format!(":(literal,icase){}", p.trim_end_matches('/'))).collect();
    for l in layers.iter().filter(|l| moves.contains(l.branch.as_str())) {
        crate::check_branch(&l.branch)?;
        crate::check_branch(&l.parent)?;
        let parent = git(dir, &["rev-parse", "--symbolic-full-name", "--verify", &l.parent])?;
        if parent != format!("refs/heads/{}", l.parent) && !(l.parent == base && parent == format!("refs/remotes/{base}")) {
            return Err(format!("Couldn't verify the branch under {}. Read the stack again.", l.branch));
        }
        if paths.is_empty() { continue; }
        let range = format!("{}...{}", l.parent, l.branch);
        let mut args = vec!["rev-list", "--full-history", "-1", &range, "--"];
        args.extend(paths.iter().map(String::as_str));
        if !git(dir, &args)?.is_empty() {
            return Err(format!("Restacking {} could overwrite local files. Move them out of the way first.", l.branch));
        }
    }
    Ok(())
}

impl Undo {
    pub(super) fn rebase(&mut self, repo: &Repo, dir: &Path, layer: &Layer, old: &str, before: &str) -> Result<(), String> {
        // Rebase detached so the result is ours, even if another writer moved
        // the branch. Both the advance and the undo require the exact old tip.
        let branch = &layer.branch;
        let head = format!("refs/heads/{branch}");
        if old.is_empty() || git(dir, &["rev-parse", "--verify", &head])? != before {
            return Err(format!("{branch} changed. Read the stack again."));
        }
        self.started = true;
        git(dir, &["switch", "--detach", "--no-overwrite-ignore", "--no-recurse-submodules", before])?;
        let detached = || git(dir, &["branch", "--show-current"]).map(|b| b.is_empty());
        if !detached()? || git(dir, &["rev-parse", "HEAD"])? != before {
            return Err("The checkout changed during the switch.".into());
        }
        if let Err(e) = git(dir, &["-c", "rebase.updateRefs=false", "rebase", "--no-autostash", "--onto", &layer.parent, old]) {
            self.abort = rebasing(dir).is_some();
            return Err(e);
        }
        if !detached()? || repo.held(dir)?.iter().any(|(b, _)| b == branch) {
            return Err(format!("{branch} is now checked out."));
        }
        let after = git(dir, &["rev-parse", "HEAD"])?;
        git(dir, &["update-ref", "--no-deref", &head, &after, before])?;
        self.tips.push(Tip { branch: branch.clone(), before: before.into(), after });
        Ok(())
    }

    fn restore(&self, repo: &Repo, dir: &Path, branch: &str) -> Result<(), String> {
        if self.abort { git(dir, &["rebase", "--abort"])?; }
        if !self.tips.is_empty() {
            if let Some((held, _)) = repo.held(dir)?.into_iter().find(|(b, _)| self.tips.iter().any(|t| t.branch == *b)) {
                return Err(format!("{held} is now checked out."));
            }
            let mut child = Command::new("git").current_dir(dir).args(["update-ref", "--no-deref", "--stdin"])
                .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
            let mut input = child.stdin.take().unwrap();
            // EOF before commit must discard even a partially written transaction.
            let sent = (|| {
                writeln!(input, "start")?;
                for t in &self.tips { writeln!(input, "update refs/heads/{} {} {}", t.branch, t.before, t.after)?; }
                writeln!(input, "commit")
            })();
            drop(input);
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            sent.map_err(|e| e.to_string())?;
            if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()); }
        }
        super::switch(dir, branch)
    }
}
