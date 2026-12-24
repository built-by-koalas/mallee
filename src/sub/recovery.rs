//! Keep the refused turn on its owner. Never replay a command or a question on another pane.
use super::{mux, tag, Phase, State};

pub(super) fn held(p: &mux::Pane) -> bool {
    let mark = tag(&p.id, "limit_hold");
    !mark.is_empty() && mark == tag(&p.id, "sent")
}

pub(super) fn waiting(p: &mux::Pane) -> String {
    let id = super::id_of(&p.id);
    format!("\nTask queued with {id}. Wait here to preserve progress. Inspect with mallee sub recover {id}, cancel with mallee sub stop {id}.")
}

fn clean(folder: &str) -> Result<String, String> {
    let status = std::process::Command::new("git").arg("-C").arg(folder)
        .args(["status", "--porcelain", "--untracked-files=normal"]).output().map_err(|e| e.to_string())?;
    if !status.status.success() { return Err("Cannot verify checkout".into()); }
    if !status.stdout.is_empty() { return Err("Reconcile local edits with the original helper before transferring".into()); }
    let head = super::git(folder, &["rev-parse", "--verify", "HEAD"]);
    if head.is_empty() { return Err("No verified revision".into()); }
    Ok(head)
}

fn checkpoint(p: &mux::Pane) -> Result<String, String> {
    p.current(&mux::try_all_panes()?)?;
    if !p.machine.is_empty() || !p.factory.is_empty() || p.conversation().is_empty() {
        return Err("Recovery requires a local helper with a known conversation".into());
    }
    for key in ["giving", "typed", "pending", "queued"] {
        if !mux::try_tagged(&p.id, key)?.is_empty() { return Err("Reconcile pending delivery first".into()); }
    }
    if super::observe(p).0 == State::Waiting { return Err("Answer the original question first".into()); }
    super::closable(p, Some(p.conversation())).map_err(|e| e.to_string())?;
    if crate::jobs::list()?.iter().any(|j| j.run.wt == p.folder() && j.status.live()) {
        return Err("Reconcile active jobs in this checkout first".into());
    }
    let head = clean(p.folder())?;
    let sent = mux::try_tagged(&p.id, "sent")?;
    if sent.is_empty() { return Err("Cannot identify the original dispatch".into()); }
    let conv = crate::readers::find(Some(&p.agent), &[p.folder().into()], p.conversation())
        .ok_or("Cannot reconcile the original transcript")?;
    let turns = crate::readers::Follower::new(conv).changes();
    let brief = crate::handoff::brief(&turns).ok_or("No readable task to hand over")?;
    let receipt = (&p.id, p.pid, p.conversation(), &p.task, sent, head, brief, turns.last());
    Ok(crate::notes::hash(&serde_json::to_vec(&receipt).map_err(|e| e.to_string())?))
}

pub(super) fn run(root: &str, args: &[String]) -> Result<(), String> {
    let (name, rest) = args.split_first().ok_or(super::HELP)?;
    let p = super::sub(name)?;
    if crate::halt::by_agent() && (super::me().is_empty() || p.parent != super::me()) {
        return Err("Only inspect your own helpers".into());
    }
    if !p.factory.is_empty() { return Err("Use the factory Inbox to reconcile this step".into()); }
    let _lock = mux::pane_lock(&p.id, "held")?.ok_or("Delivery or recovery in progress")?;
    let reason = match super::phase(&p).0 {
        Phase::Limit(says) => says,
        Phase::Resting if held(&p) => "Previous limit. Check capacity before resuming on this helper.".into(),
        _ => return Err("No settled limit. Resolve outstanding questions and commands on the original helper.".into()),
    };
    if rest.is_empty() && !held(&p) {
        let sent = mux::try_tagged(&p.id, "sent")?;
        if !sent.is_empty() { mux::tag(&p.id, "limit_hold", &sent); }
    }
    println!("{reason}{}", waiting(&p));
    if rest.is_empty() {
        match checkpoint(&p) {
            Ok(key) => println!("Check the transcript, commits and external command results first. To authorize a short transfer use mallee sub recover {} --to AGENT:MODEL --checked {key}", super::id_of(&p.id)),
            Err(why) => println!("{why}"),
        }
        return Ok(());
    }
    let [to, target, checked, key] = rest else { return Err(super::HELP.into()) };
    if to != "--to" || checked != "--checked" || crate::halt::by_agent() {
        return Err("Only the person can confirm a transfer".into());
    }
    let (agent, model) = super::kind_and_model(target)?;
    if !matches!(agent, "claude" | "codex") || super::routing::capacity(&mallee_threads::usage::limits(agent), model, super::now()).is_none_or(|n| n <= 0.0) {
        return Err("No confirmed capacity on that subscription. Task remains queued.".into());
    }
    super::check_sub_model(&crate::models::load()?, agent, model, "", None)?;
    let sent = mux::try_tagged(&p.id, "sent")?;
    if checkpoint(&p)? != *key || mux::try_tagged(&p.id, "recovery")? == sent {
        return Err("Changed or previously attempted transfer. Reconcile both threads before proceeding.".into());
    }
    // Persist intent before handing off. A crash cannot authorize another attempt.
    mux::tag(&p.id, "recovery", &sent);
    if mux::try_tagged(&p.id, "recovery")? != sent { return Err("Could not record transfer intent".into()); }
    super::models(root, &[target.clone(), super::id_of(&p.id), "--fresh".into()])
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_interrupted_edit_blocks_transfer() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_str().unwrap();
        super::super::git(root, &["init", "-q"]);
        super::super::git(root, &["-c", "user.email=test@example.invalid", "-c", "user.name=Test", "commit", "--allow-empty", "-qm", "base"]);
        assert!(super::clean(root).is_ok());
        std::fs::write(temp.path().join("unfinished"), "partial").unwrap();
        assert!(super::clean(root).unwrap_err().contains("local edits"));
    }
}
