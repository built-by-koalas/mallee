use crate::{acts, alone, mux, sub, switching};
use std::{fs::{File, TryLockError}, path::{Path, PathBuf}};

// A new pane is missing from the input locks until it is published. An attached
// agent terminal can also send input directly for as long as it stays open.
pub(crate) fn opening(cwd: &str) -> Result<Option<File>, String> {
    let path = mallee_branches::resolved(Path::new(cwd));
    let Some(dir) = path.ancestors().find(|p| p.join(".git").exists()) else { return Ok(None) };
    let Ok(file) = File::open(dir) else { return Ok(None) };
    Ok(shared(file.try_lock_shared())?.then_some(file))
}

// On a filesystem without directory locks, hold refuses the checkout change.
// Ordinary agent starts and Terminal views must still work there.
fn shared(lock: Result<(), TryLockError>) -> Result<bool, String> {
    match lock {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Err("The checkout is changing. Wait for it to finish and try again.".into()),
        Err(TryLockError::Error(_)) => Ok(false),
    }
}

#[test]
fn starts_can_do_without_locks_but_never_pass_a_checkout_change() {
    assert_eq!(shared(Ok(())), Ok(true));
    let unsupported = std::io::ErrorKind::Unsupported.into();
    assert_eq!(shared(Err(TryLockError::Error(unsupported))), Ok(false));
    assert_eq!(shared(Err(TryLockError::WouldBlock)).unwrap_err(), "The checkout is changing. Wait for it to finish and try again.");
}

fn here(p: &mux::Pane, dir: &Path, trees: &[(PathBuf, String)]) -> bool {
    if !p.machine.is_empty() || p.alive == Some(false) { return false; }
    if p.folder().is_empty() { return p.in_directory(&dir.to_string_lossy()); }
    // A helper can share its lead's session while working in a checkout of its own.
    alone::checkout_path(p.folder(), trees.iter().map(|(path, _)| path.as_path())) == Some(dir)
}

/// Keep new input out from the last check of each agent until the checkout settles.
pub(super) fn hold(repo: &mallee_branches::Repo, dir: &Path) -> Result<Vec<File>, String> {
    let trees = repo.checkout_names()?;
    if !trees.iter().any(|(path, _)| path == dir) { return Err("The worktree changed. Check it and try again.".into()); }
    let checkout = File::open(dir).map_err(|e| e.to_string())?;
    checkout.try_lock().map_err(|e| match e {
        std::fs::TryLockError::WouldBlock => "Wait for the agent to start or close its Terminal before changing this worktree.".into(),
        std::fs::TryLockError::Error(e) => e.to_string(),
    })?;
    let mut locks = vec![checkout];
    for p in mux::try_all_panes()?.into_iter().filter(|p| here(p, dir, &trees)) {
        locks.push(mux::input_known(&p.id)?);
        switching::may_go(&p.id)?;
        if mux::starting(&p.id) || acts::just_sent(&p.id) || !mux::try_tagged(&p.id, "queued")?.is_empty() || !sub::at_rest(&p) {
            let mut agent = p.agent;
            if let Some(first) = agent.get_mut(..1) { first.make_ascii_uppercase(); }
            let name = dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy();
            return Err(format!("{agent} is working or asking a question in {name}. Wait for it to finish or stop it first."));
        }
    }
    Ok(locks)
}

#[test]
fn only_live_local_agents_in_this_checkout_hold_it() {
    let tmp = tempfile::tempdir().unwrap();
    let main = tmp.path().canonicalize().unwrap();
    let other = main.join("other");
    let trees = [(main.clone(), "main".into()), (other.clone(), "price".into())];
    let mut p = mux::Pane { cwd: main.join("src").to_string_lossy().into_owned(), ..Default::default() };
    assert!(here(&p, &main, &trees));
    p.worktree = other.to_string_lossy().into_owned();
    assert!(!here(&p, &main, &trees) && here(&p, &other, &trees));
    p.machine = "remote".into();
    assert!(!here(&p, &other, &trees));
    p.machine.clear();
    p.alive = Some(false);
    assert!(!here(&p, &other, &trees));
}
