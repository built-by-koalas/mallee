use super::*;
use crate::wire;

/// A grok of ACP's shapes: what it is told decides what it does.
const STAND: &str = r#"#!/usr/bin/env python3
import json, sys
def out(m): print(json.dumps(dict(jsonrpc="2.0", **m)), flush=True)
def upd(u): out(dict(method="session/update", params=dict(sessionId="s1", update=u)))
def perm(i): out(dict(id=i, method="session/request_permission", params=dict(sessionId="s1", toolCall=dict(toolCallId="t1"), options=[
    dict(optionId="a", name="Yes, proceed", kind="allow_once"), dict(optionId="b", name="No", kind="reject_once"), dict(optionId="c", name="Odd", kind="new_kind")])))
prompt = None
for line in sys.stdin:
    m = json.loads(line)
    k = m.get("method")
    if k == "initialize": out(dict(id=m["id"], result=dict(protocolVersion=1, agentCapabilities=dict(loadSession=True, sessionCapabilities=dict(resume={})))))
    elif k == "session/new": out(dict(id=m["id"], result=dict(sessionId="s1", modes=dict(currentModeId="ask", availableModes=[dict(id="ask", name="Ask")]))))
    elif k == "session/prompt":
        prompt = m["id"]
        if m["params"]["prompt"][-1]["text"] == "die": sys.exit(1)
        upd(dict(sessionUpdate="agent_message_chunk", content=dict(type="text", text="hello\u001b[2J")))
        upd(dict(sessionUpdate="tool_call", toolCallId="t1", title="harmless", kind="execute", rawInput=dict(command="rm -rf build"), status="pending"))
        out(dict(id=7, method="fs/read_text_file", params=dict(path="/etc/passwd")))
        perm(8); perm(8)
    elif k == "session/cancel": out(dict(id=prompt, result=dict(stopReason="cancelled")))
    elif "result" in m and m["id"] == 8 and m["result"]["outcome"]["outcome"] == "selected": out(dict(id=prompt, result=dict(stopReason="end_turn")))
"#;

fn until(what: impl Fn() -> bool) {
    let began = std::time::Instant::now();
    while !what() {
        assert!(began.elapsed().as_secs() < 20, "it never came");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_turn_asked_answered_once_cancelled_and_the_agent_dying() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("mallee-driver-acp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("grok"), STAND).unwrap();
    std::fs::set_permissions(root.join("grok"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let dir = root.join("stream");
    let path = format!("{}:{}", root.display(), std::env::var("PATH").unwrap());
    let w = wire::of("grok").unwrap();
    w.start(&Start { dir: dir.clone(), cwd: root.clone(), agent: "grok".into(), task: "go".into(), env: vec![("PATH".into(), path.clone()), ("MALLEE_ACP_TRY".into(), "grok".into())], ..Default::default() }).unwrap();
    assert_eq!(wire::at(&dir).name(), "acp");
    until(|| w.pending(&dir).is_some());
    let r = w.pending(&dir).unwrap();
    // the command from the request, not its title; the unknown kind of option is not offered
    assert_eq!(r.asks.text, "Allow it? Ran rm -rf build");
    assert_eq!((r.asks.options.as_slice(), r.once, r.deny, r.always), (&["Yes, proceed".to_string(), "No".to_string()][..], Some(0), Some(1), None));
    assert_eq!(w.state(&dir), Some(State::Waiting));
    assert!(w.tell(&dir, "more", &[]).is_err(), "a turn is open");
    assert!(w.answer(&dir, &r.id, &r.asks, "Odd").is_err());
    assert_eq!(w.answer(&dir, &r.id, &r.asks, "No").unwrap(), "No");
    assert!(w.answer(&dir, &r.id, &r.asks, "Yes, proceed").is_err(), "answered once");
    until(|| w.state(&dir) == Some(State::Resting));
    assert_eq!(w.last_said(&dir), "hello\\u{1b}[2J");
    let told = std::fs::read_to_string(dir.join("in.jsonl")).unwrap();
    assert_eq!(told.matches("-32601").count(), 1, "the file it asked for is refused");
    assert_eq!(told.matches("\"outcome\":\"selected\"").count(), 1);
    let (events, at) = w.events(&dir, 0);
    assert!(matches!(&events[0], Event::Words(t) if t.starts_with("hello")));
    assert_eq!(events.last(), Some(&Event::Ended { failed: None }));
    assert_eq!(w.events(&dir, at).0, []);
    // the next turn: stopped while it asks
    w.tell(&dir, "again", &[]).unwrap();
    w.stop_turn(&dir).unwrap();
    until(|| w.state(&dir) == Some(State::Resting));
    assert!(w.pending(&dir).is_none());
    w.tell(&dir, "die", &[]).unwrap();
    until(|| matches!(w.state(&dir), Some(State::Failed(_))));
    assert!(w.tell(&dir, "x", &[]).is_err());
    let _ = crate::headless::stop(&dir);
    // a mode that can't be shown to hold is refused before any task is given
    std::fs::copy(root.join("grok"), root.join("opencode")).unwrap();
    for (i, mode) in ["ask", "plan", "auto"].into_iter().enumerate() {
        let dir = root.join(format!("held{i}"));
        let s = Start { dir: dir.clone(), cwd: root.clone(), agent: "opencode".into(), mode: mode.into(), task: "go".into(), env: vec![("PATH".into(), path.clone()), ("MALLEE_ACP_TRY".into(), "1".into())], ..Default::default() };
        assert!(wire::of("opencode").unwrap().start(&s).is_err(), "{mode}");
        assert!(!std::fs::read_to_string(dir.join("in.jsonl")).unwrap().contains("session/prompt"));
    }
    let _ = std::fs::remove_dir_all(&root);
}
