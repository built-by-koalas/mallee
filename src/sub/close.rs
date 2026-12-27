//! mallee sub close and resume: a helper put away, and taken up again with its conversation, its name and its place
//! under its lead. Nothing is typed to one that comes back, and nothing comes back by itself.
use super::{tag, under};
use crate::{agents, halt, mux, readers, session, tmux};
use std::path::PathBuf;

/// What is kept of a closed helper, a file each.
#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
#[serde(default)]
pub(crate) struct Closed {
    pub name: String,
    pub agent: String,
    pub conv: String,
    /// the worktree its lead's mallee counts it in, and the folder it works in
    pub root: String,
    pub cwd: String,
    /// its lead's conversation: a pane's number is another's after a restart
    pub lead: String,
    pub model: String,
    pub effort: String,
    pub plan: bool,
    pub task: String,
    /// a task it was not told yet: said to the person, never sent
    pub pending: String,
    /// koala's own: the project it was opened for
    pub koala: String,
    pub worktree: String,
    pub base: String,
    pub branch: String,
}

impl Closed {
    /// By its name; koala, which has none on its pane, as koala.
    pub(super) fn called(&self) -> &str {
        if self.name.is_empty() && std::path::Path::new(&self.root) == session::config_file("agent") { "koala" } else { &self.name }
    }
}

fn folder() -> PathBuf { session::config_file("closed-subs") }

fn file(conv: &str) -> PathBuf { folder().join(format!("{conv}.json")) }

pub(crate) fn closed() -> Vec<Closed> {
    let each = std::fs::read_dir(folder()).into_iter().flatten().flatten();
    let mut all: Vec<Closed> = each.filter(|f| f.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|f| serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok()).collect();
    all.sort_by(|a, b| (&a.name, &a.conv).cmp(&(&b.name, &b.conv)));
    all
}

pub(super) fn conversation(agent: &str, conv: &str, cwd: &str) -> Option<readers::Conversation> {
    readers::list_all(&mallee_threads::thread::under(cwd, &[])).into_iter().find(|c| c.agent == agent && c.id == conv)
}

pub(super) fn record(panes: &[mux::Pane], p: &mux::Pane, root: &str, conv: String, cwd: String) -> Closed {
    // its own screen may have been put in plan since it started
    let started = tag(&p.id, "mode");
    let plan = started == "plan" || p.agent == "claude" && super::mode_again(&started, &mux::capture(&p.id)) == "plan";
    // (koala's session goes by its home's path as mallee says it, not as the pane resolved it)
    let home = session::config_file("agent").to_string_lossy().into_owned();
    let root = if p.session == crate::tmux::session(&home) { home } else { root.into() };
    Closed {
        koala: tag(&p.id, "koala_project"),
        name: if p.parent.is_empty() { String::new() } else { p.name.clone() }, agent: p.agent.clone(), conv, root, cwd,
        lead: panes.iter().find(|l| l.id == p.parent).map(|l| crate::koala::Target::of(l).conv).unwrap_or_default(),
        model: p.model.clone(), effort: p.effort.clone(), plan, task: p.task.clone(), pending: tag(&p.id, "pending"),
        worktree: tag(&p.id, "worktree"), base: tag(&p.id, "base"), branch: tag(&p.id, "branch"),
    }
}

/// Puts a record where `resume` finds it.
pub(super) fn keep(c: &Closed) -> Result<(), String> {
    let to = file(&c.conv);
    std::fs::create_dir_all(folder()).and_then(|()| std::fs::write(&to, serde_json::to_vec(c)?)).map_err(|e| format!("{}: {e}", to.display()))
}

/// `close`; with `helpers`, those under it first, the lowest first. Each is looked at before any is ended.
pub(crate) fn close_with(root: &str, p: &mux::Pane, helpers: bool) -> Result<String, String> {
    let panes = mux::try_all_panes()?;
    let under = under(&panes, &p.id);
    if under.is_empty() { return close(root, p); }
    let names = under.iter().map(|h| super::called(h)).collect::<Vec<_>>().join(", ");
    if !helpers { return Err(format!("{0} not closed: it has helpers of its own ({names}). mallee sub close {0} --with-helpers closes them with it.", p.name)); }
    if let Some(busy) = under.iter().copied().chain([p]).find(|h| !super::at_rest(h)) { return Err(format!("Nothing closed: {} is at work, asks something, or waits for its task.", super::called(busy))); }
    let mut said = vec![];
    for h in under.iter().rev().copied().chain([p]) {
        said.push(close(root, h).map_err(|e| said.iter().chain([&e]).cloned().collect::<Vec<_>>().join("\n"))?);
    }
    Ok(said.join("\n"))
}

/// Ends a helper through `end_agent` and keeps what `resume` needs. Its worktree stays as it is.
pub(crate) fn close(root: &str, p: &mux::Pane) -> Result<String, String> {
    let panes = mux::try_all_panes()?;
    let not = |why: String| Err(format!("{} not closed: {why}", p.name));
    let helpers: Vec<&str> = under(&panes, &p.id).iter().map(|h| super::called(h)).collect();
    if !helpers.is_empty() { return not(format!("it has helpers of its own ({}).", helpers.join(", "))); }
    let goes_on = crate::wired::is(&p.id) && { let dir = crate::wired::dir(&p.id); mallee_driver::wire::at(&dir).can(&dir).resume };
    if !p.machine.is_empty() || !p.stream.is_empty() && !goes_on { return not("one on another machine, or headless, can't be taken up again yet.".into()); }
    // (held until it has ended: a task sent meanwhile would be lost with it)
    let _input = mux::input(&p.id)?;
    // (over a protocol there is no screen to read a half-typed line off)
    if !crate::wired::is(&p.id) && let Err(e) = tmux::check_draft(&p.id, &p.agent) { return not(e); }
    if !super::at_rest(p) { return not("it is at work, asks something, or waits for its task. mallee sub wait it, or interrupt it, first.".into()); }
    let mut one = vec![p.clone()];
    super::place_sessions(&mut one);
    let conv = crate::koala::Target::of(&one[0]).conv;
    let worktree = tag(&p.id, "worktree");
    let cwd = if worktree.is_empty() { mux::cwd(&p.id) } else { worktree };
    // (the id names its file)
    // (over a protocol its own stream says which session it is: no transcript is needed)
    if conv.is_empty() || conv.contains(['/', '.']) || !goes_on && conversation(&p.agent, &conv, &cwd).is_none() {
        return not("its thread isn't found, so it couldn't be taken up again. mallee sub stop ends it.".into());
    }
    let kept = record(&panes, p, root, conv, cwd);
    // written first, so that a crash in between doesn't lose it; taken away again where it didn't end
    let to = file(&kept.conv);
    keep(&kept).map_err(|e| format!("{} not closed: {e}", p.name))?;
    if let Err(e) = super::end_held(p) {
        let _ = std::fs::remove_file(to);
        return not(e);
    }
    Ok(format!("{0} {1} closed. mallee sub resume {0} takes it up again.", if kept.name.is_empty() { &kept.conv } else { &kept.name }, kept.agent))
}

/// Starts a closed helper on its conversation again: its name, or its conversation's id. Without one, those that are
/// closed. `asker`: the conversation of the agent that asks, which has its own helpers alone; none, a person asks.
/// `helpers`: those closed under it come back too.
pub(crate) fn resume(key: Option<&str>, asker: Option<&str>, helpers: bool) -> Result<String, String> {
    let mut all = closed();
    if let Some(own) = asker { all.retain(|c| !own.is_empty() && c.lead == own); }
    let Some(key) = key else {
        let rows: Vec<String> = all.iter().map(|c| format!("{:<16}  {:<8}  {}  [{}]  {}", super::back::plain(&c.name), c.agent, super::back::plain(&c.task), super::back::plain(&c.cwd), c.conv)).collect();
        return Ok(if rows.is_empty() { "no closed helpers".into() } else { rows.join("\n") });
    };
    let mut found = all.iter().filter(|c| c.name == key || c.conv == key);
    let c = found.next().ok_or_else(|| format!("no closed helper {key}: mallee sub resume lists them"))?;
    if found.next().is_some() { return Err(format!("several closed helpers are named {key}: give the thread's id, at the end of its row in mallee sub resume")); }
    let mut said = vec![start(c, halt::Who::of_command())?];
    let mut leads = vec![c.conv.clone()];
    while helpers && let Some(lead) = leads.pop() {
        for h in closed().into_iter().filter(|h| h.lead == lead) {
            match start(&h, halt::Who::of_command()) {
                Ok(s) => { said.push(s); leads.push(h.conv); }
                Err(e) => said.push(e),
            }
        }
    }
    Ok(said.join("\n"))
}

/// One of them, on its conversation, asking leave as before or more. Nothing is sent to it.
pub(crate) fn start(c: &Closed, who: halt::Who) -> Result<String, String> {
    let called = c.called();
    let called = if called.is_empty() { &c.agent } else { called };
    let not = |why: String| format!("{called} not resumed: {why}");
    if !std::path::Path::new(&c.cwd).is_dir() { return Err(not(format!("its folder {} is gone.", c.cwd))); }
    let closed_as = |pane: &str| for (k, v) in [("task", &c.task), ("worktree", &c.worktree), ("base", &c.base), ("branch", &c.branch)] {
        if !v.is_empty() { mux::tag(pane, k, v); }
    };
    if let Some(old) = crate::wired::last_of(&c.agent, &c.conv) {
        closed_as(&super::go_on_wired(&old, None, who).map_err(not)?);
        let _ = std::fs::remove_file(file(&c.conv));
        return Ok(format!("{called} resumed. Nothing was sent to it."));
    }
    let conv = conversation(&c.agent, &c.conv, &c.cwd).ok_or_else(|| not("its thread is gone.".into()))?;
    let (pane, lead) = {
        let _names = super::names::lock().map_err(not)?;
        let panes = mux::try_all_panes().map_err(not)?;
        if !c.name.is_empty() { super::names::available(&panes, &c.name).map_err(not)?; }
        // (held until the new pane says its conversation: of two that ask at once one starts it)
        let _turn = mux::resuming(&conv, |_| false).map_err(not)?;
        let lead = panes.iter().find(|l| !c.lead.is_empty() && l.alive != Some(false) && crate::koala::Target::of(l).conv == c.lead);
        let mode = if c.plan { "plan" } else { "ask" };
        if conv.agent == "opencode" {
            agents::opencode_ask_allowed(std::path::Path::new(&c.cwd), &[]).map_err(not)?;
        }
        let argv = agents::argv(conv.agent, &c.model, &c.effort, &readers::resume(&conv));
        let argv = agents::in_shown_mode(conv.agent, mode, "ask", &c.model, argv);
        let mut argv = super::interactive_argv(argv, None, "", &c.cwd, "");
        if !c.koala.is_empty() { argv.splice(0..0, ["env".into(), format!("MALLEE_KOALA_PROJECT={}", c.koala)]); }
        let parent = (!c.name.is_empty()).then(|| (lead.map_or("-", |l| &l.id), c.name.as_str()));
        let pane = if conv.agent == "codex" {
            let (lead, name) = parent.unwrap_or(("", ""));
            let env = (!c.koala.is_empty()).then(|| ("MALLEE_KOALA_PROJECT".into(), c.koala.clone())).into_iter().collect();
            mux::open_wired(&c.root, lead, name, mallee_driver::wire::Start {
                cwd: (&c.cwd).into(), agent: conv.agent.into(), model: c.model.clone(), effort: c.effort.clone(),
                mode: mode.into(), resume: Some(c.conv.clone()), env, ..Default::default()
            }, who)
        } else {
            mux::open_with_parent(&c.root, &c.cwd, conv.agent, &argv, parent, "", who)
        }.map_err(not)?;
        mux::starts_up(&pane);
        for (k, v) in [("conv", &c.conv), ("task", &c.task), ("model", &c.model), ("effort", &c.effort), ("worktree", &c.worktree), ("base", &c.base), ("branch", &c.branch), ("koala_project", &c.koala)] {
            if !v.is_empty() { mux::tag(&pane, k, v); }
        }
        mux::tag(&pane, "mode", mode);
        mux::tag(&pane, "since", &super::now().to_string());
        (pane, lead.map(|l| super::called(l).to_string()))
    };
    let up = crate::ready(&pane, conv.agent);
    mux::untag(&pane, "starting");
    // (it runs, at a screen of its own that a person answers: resumed all the same)
    let waits = matches!(&up, Err(e) if e == crate::session::UNKNOWN);
    if !waits { up.map_err(not)?; }
    let _ = std::fs::remove_file(file(&c.conv));
    let under = match lead {
        Some(l) => format!(", under {l} again"),
        None if c.name.is_empty() => String::new(),
        None => ", its lead isn't running, so it is nobody's helper now".into(),
    };
    let unsent = if c.pending.is_empty() { String::new() } else { format!(" It had a task it was not told yet, and it was not sent: {}", super::back::plain(&c.pending)) };
    let (is, how) = if waits { (crate::session::UNKNOWN.trim_start_matches("it "), ": answer it in its terminal") } else { ("resumed", "") };
    Ok(format!("{called} {is}{under}{how}. Nothing was sent to it.{unsent}"))
}

/// Management never selects a top-level conversation or a similarly named helper in another checkout.
pub(crate) fn managed(session: Option<&str>) -> Result<String, String> {
    let root = super::root()?;
    let lead = if halt::by_agent() {
        let own = super::me();
        let panes = mux::try_all_panes()?;
        let pane = panes.iter().find(|p| p.id == own).ok_or("Cannot identify the lead")?;
        let id = crate::koala::Target::of(pane).conv;
        if id.is_empty() { return Err("Cannot identify the lead session".into()); }
        Some(id)
    } else { None };
    let all: Vec<_> = closed().into_iter()
        .filter(|c| !c.name.is_empty() && c.root == root && lead.as_ref().is_none_or(|id| c.lead == *id))
        .collect();
    if let Some(id) = session {
        let c = all.iter().find(|c| c.conv == id).ok_or("No such saved helper here. Check sub_closed.")?;
        if !file(id).exists() { return Err("Already resumed".into()); }
        return start(c, halt::Who::of_command());
    }
    let rows: Vec<_> = all.iter().map(|c| serde_json::json!({
        "session":c.conv,"name":c.name,"agent":c.agent,"model":c.model,"folder":c.cwd,"branch":c.branch,"task":c.task
    })).collect();
    Ok(serde_json::json!(rows).to_string())
}
