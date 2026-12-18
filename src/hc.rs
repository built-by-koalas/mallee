//! mallee's agents in herdr-core's terminals: one of Herdr's, started without mallee, taken up as
//! mallee's (MALLEE_JOIN).

use mallee_mux::hc;

/// An agent running in a terminal mallee did not start (one of Herdr's) made one of mallee's, to follow:
/// labelled as mallee labels its own, with the thread its process has open. Which agent it is.
pub fn adopt(t: &str, root: &str) -> Result<String, String> {
    let v = hc::get(t).ok_or_else(|| format!("mallee: no terminal {t}"))?;
    // what it says it is, else the program it runs (an agent says so only while it reports its state)
    let program = v["foreground"]["argv"][0].as_str().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    let app = v["status"]["app"].as_str().filter(|a| !a.is_empty()).unwrap_or(program);
    let agent = if app == "claude-code" { "claude" } else { app };
    if !crate::mux::AGENTS.contains(&agent) {
        return Err(format!("mallee: {t} runs no agent mallee knows ({})", if app.is_empty() { "none says so" } else { app }));
    }
    let pid = v["foreground"]["pid"].as_u64().map(|p| p.to_string()).unwrap_or_default();
    let cwd = v["foreground"]["cwd"].as_str().or(v["cwd"].as_str()).unwrap_or(root);
    // what its process says it has open (claude's session file, grok's lease, even before its thread has
    // a line), else a guess among every thread
    let conv = crate::threads::session(&pid, agent).or_else(|| crate::threads::of(&crate::threads::all(), &pid, agent, cwd).map(|c| c.id.clone())).unwrap_or_default();
    let mut labels = vec!["label".to_string(), t.to_string(), "mallee=1".into(), format!("mallee_space={}", crate::tmux::session(root)), format!("mallee_agent={agent}")];
    if !conv.is_empty() {
        labels.push(format!("mallee_conv={conv}"));
    }
    hc::run(&labels.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(agent.to_string())
}
