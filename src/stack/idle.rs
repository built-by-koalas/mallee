use crate::{acts, alone, mux, sub, switching};
use std::{fs::File, path::{Path, PathBuf}};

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
    let mut locks = Vec::new();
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
