//! The task stays on its pane as "pending". The name lock serializes admission with new starts.
use super::{mux, names, tag, tmux, State};

const LIMIT: &str = "sub-limit";

pub(super) fn limit(session: &str) -> Option<usize> {
    crate::kept::values(LIMIT).into_iter().find(|(s, _)| s == session)?.1.parse().ok()
}

pub(super) fn configure(root: &str, args: &[String]) -> Result<(), String> {
    let session = tmux::session(root);
    let _lock = names::lock()?;
    let usage = "mallee sub limit [positive number | off]";
    match args {
        [] => {}
        [n] if n == "off" => { crate::kept::set_value(LIMIT, &session, None)?; }
        [n] if n.parse::<usize>().is_ok_and(|n| n > 0) => { crate::kept::set_value(LIMIT, &session, Some(n))?; }
        _ => return Err(usage.into()),
    }
    println!("Helper limit here: {}", limit(&session).map_or_else(|| "off".into(), |n| n.to_string()));
    Ok(())
}

// Called with the name lock held. A task being typed reserves its place until the agent shows work.
// Approvals keep their place, so answering one cannot oversubscribe the cap.
pub(super) fn room(session: &str, panes: &[mux::Pane], ticket: u128) -> Result<bool, String> {
    let Some(mut left) = limit(session) else { return Ok(true) };
    for p in panes.iter().filter(|p| p.session == session && !p.parent.is_empty() && p.factory.is_empty() && p.alive != Some(false)) {
        let queued = mux::try_tagged(&p.id, "queued")?;
        if !queued.is_empty() {
            if queued.parse::<u128>().map_err(|_| "Invalid helper queue position")? < ticket { return Ok(false); }
            continue;
        }
        if mux::starting(&p.id) || !mux::try_tagged(&p.id, "pending")?.is_empty()
            || crate::acts::just_sent(&p.id) || matches!(super::state(p), State::Working | State::Waiting) {
            left -= 1;
            if left == 0 { return Ok(false); }
        }
    }
    Ok(true)
}

pub(super) fn admit(p: &mux::Pane) -> Result<bool, String> {
    let ticket = mux::try_tagged(&p.id, "queued")?;
    if ticket.is_empty() { return Ok(true); }
    let _lock = names::lock()?;
    let panes = mux::try_all_panes()?;
    p.current(&panes)?;
    if !room(&p.session, &panes, ticket.parse().map_err(|_| "Invalid helper queue position")?)? { return Ok(false); }
    mux::untag(&p.id, "queued");
    Ok(mux::try_tagged(&p.id, "queued")?.is_empty())
}

pub(super) fn shown(p: &mux::Pane, phase: &super::Phase) -> String {
    if matches!(phase, super::Phase::Resting) && !tag(&p.id, "queued").is_empty() { "queued".into() }
    else { super::said_phase(phase) }
}
