//! The task stays on its pane as "pending". The name lock serializes admission with new starts.
use super::{mux, names, tag, tmux, State};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

const LIMIT: &str = "sub-limit";

pub(super) fn limit(session: &str) -> Option<usize> {
    crate::kept::values(LIMIT).into_iter().find(|(s, _)| s == session)?.1.parse().ok().filter(|n| *n > 0)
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
            if super::state(p) == State::Failed { continue; }
            if queued.parse::<u128>().map_err(|_| "Invalid helper queue position")? < ticket { return Ok(false); }
            continue;
        }
        // A headless Claude without hooks still has a turn until its stream records a result.
        if !p.stream.is_empty() && !crate::wired::is(&p.id) {
            let dir = std::path::Path::new(&p.stream);
            if dir.join("exit").exists() { continue; }
            if dir.join("told").exists() {
                use mallee_driver::wire::{self, State};
                if matches!(wire::at(dir).state(dir), Some(State::Resting | State::Failed(_))) { continue; }
                left -= 1;
                if left == 0 { return Ok(false); }
                continue;
            }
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
    // Keep the first ticket until delivery settles. No later ticket can take its slot.
    room(&p.session, &panes, ticket.parse().map_err(|_| "Invalid helper queue position")?)
}

pub(super) fn shown(p: &mux::Pane, phase: &super::Phase) -> String {
    if matches!(phase, super::Phase::Resting) && !tag(&p.id, "queued").is_empty() { "queued".into() }
    else { super::said_phase(phase) }
}

// A shell may start helpers without keeping a manager or "sub wait" open.
pub(super) fn wake(root: &str) -> std::io::Result<()> {
    let mut child = Command::new(crate::executable()?).args(["sub", "_dispatch"]).current_dir(root)
        .process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

pub(super) fn dispatch(root: &str) -> Result<(), String> {
    let session = tmux::session(root);
    let Some(worker) = mux::pane_lock(&session, "dispatch")? else { return Ok(()) };
    loop {
        std::thread::sleep(std::time::Duration::from_millis(750));
        // Exit under the same lock that publishes new tickets, so a new wake cannot be lost.
        let guard = names::lock()?;
        let mut first = None;
        for p in mux::try_all_panes()?.into_iter().filter(|p| p.session == session && !p.parent.is_empty() && p.alive != Some(false)) {
            let Ok(ticket) = tag(&p.id, "queued").parse::<u128>() else { continue };
            if super::state(&p) != State::Failed && first.as_ref().is_none_or(|(n, _)| ticket < *n) {
                first = Some((ticket, p));
            }
        }
        let Some((_, p)) = first else { drop(worker); return Ok(()) };
        drop(guard);
        if mux::starting(&p.id) || crate::halt::of(&p.id).is_some() || p.can_send().is_err() { continue; }
        let task = tag(&p.id, "pending");
        if !task.is_empty() && matches!(super::observe(&p).0, State::Idle | State::Done) {
            let _ = super::give_held(&p, &task);
        }
    }
}
