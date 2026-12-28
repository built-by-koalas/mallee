use super::*;
use crate::wire;

#[test]
fn agy_selects_the_base_model_then_the_thought_level() {
    let model = "gemini-4-neon-high";
    let options = settings_of(&json!({"configOptions":[
        {"id":"model","category":"model","options":[{"value":"gemini-4-neon"}]},
        {"id":"thought_level","category":"thought_level","options":[{"value":"high"}]}
    ]}));
    let expected = [(Kind::Model, "gemini-4-neon"), (Kind::Effort, "high")];
    assert_eq!(model_and_effort("agy", model, "high"), expected);
    assert_eq!(options.iter().map(|o| (o.kind, o.choices[0].value.as_str())).collect::<Vec<_>>(), expected);
    assert_eq!(model_and_effort("agy", model, ""), expected);
    assert_eq!(model_and_effort("opencode", model, ""), [(Kind::Model, model), (Kind::Effort, "")]);
}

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

fn permission(call: Value, options: Value) -> Request {
    let r = json!({"params": {"toolCall": call, "options": options}});
    request(1, &r, &HashMap::new(), Path::new("/nowhere"))
}

fn active_stream(name: &str) -> (PathBuf, std::fs::File) {
    let dir = std::env::temp_dir().join(format!("mallee-driver-acp-{name}-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let held = std::fs::File::create(dir.join("held")).unwrap();
    held.lock().unwrap();
    keep(&dir, "session", "A").unwrap();
    ask(&dir, &mut lock(&dir).unwrap(), "session/prompt", json!({"sessionId":"A"})).unwrap();
    (dir, held)
}

#[test]
fn agy_command_uses_the_actual_input_and_keeps_extra_fields() {
    let opts = json!([{"optionId":"allow","kind":"allow_once","name":"Allow"},{"optionId":"deny","kind":"reject_once","name":"Deny"}]);
    let mut call = json!({"kind":"execute","title":"other","rawInput":{"CommandLine":"touch proof","WaitMsBeforeAsync":5000,"toolSummary":"create file"}});
    let r = permission(call.clone(), opts.clone());
    assert!(r.once.is_some() && r.asks.text.contains("touch proof") && r.asks.text.contains("WaitMsBeforeAsync: 5000"));
    call["rawInput"]["command"] = json!("pwd");
    let r = permission(call, opts);
    assert!(r.once.is_none() && r.deny.is_some());
}

#[test]
fn grok_default_cannot_stand_in_for_ask() {
    let (dir, _held) = active_stream("grok-default");
    keep(&dir, "session.json", &json!({"modes":{"currentModeId":"default","availableModes":[{"id":"default","name":"Agent"}]}}).to_string()).unwrap();
    let s = Start { dir: dir.clone(), agent: "grok".into(), mode: "ask".into(), ..Default::default() };
    assert!(hold_to(&Acp, &s).is_err());
    assert_eq!(read(&dir.join("in.jsonl"), 0).0.len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_duplicate_option_id_cancels_the_permission_once() {
    let (dir, _held) = active_stream("options");
    let mut out = std::fs::File::create(dir.join("out.jsonl")).unwrap();
    let r = json!({"id":17,"method":PERMISSION,"params":{"sessionId":"A",
        "toolCall":{"toolCallId":"t","kind":"execute","rawInput":{"command":"pwd"}},
        "options":[{"optionId":"x","kind":"allow_once","name":"Yes"},{"optionId":"x","kind":"reject_once","name":"No"}]}});
    write(&mut out, &r).unwrap();
    assert!(Acp.pending(&dir).is_none());
    assert_eq!(Acp.answer(&dir, "1", &Asks::default(), "No"), Err(wire::Unanswered::Gone));
    let (sent, _) = read(&dir.join("in.jsonl"), 0);
    assert_eq!(sent.len(), 2, "only prompt and one cancellation");
    assert_eq!(sent[1], outcome(1, &r, json!({"outcome":"cancelled"})));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_waiting_turn_does_not_repeat_the_previous_reply() {
    let (dir, _held) = active_stream("reply");
    let mut out = std::fs::File::create(dir.join("out.jsonl")).unwrap();
    let chunk = |text: &str| json!({"method":"session/update","params":{"sessionId":"A",
        "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}});
    write(&mut out, &chunk("first")).unwrap();
    write(&mut out, &json!({"id":0,"result":{"stopReason":"end_turn"}})).unwrap();
    assert_eq!(Acp.last_said(&dir), "first");
    ask(&dir, &mut lock(&dir).unwrap(), "session/prompt", json!({"sessionId":"A"})).unwrap();
    write(&mut out, &json!({"id":17,"method":PERMISSION,"params":{"sessionId":"A",
        "toolCall":{"toolCallId":"t","kind":"execute","rawInput":{"command":"pwd"}},
        "options":[{"optionId":"once","kind":"allow_once","name":"Yes"}]}})).unwrap();
    assert_eq!(Acp.state(&dir), Some(State::Waiting));
    assert_eq!(Acp.last_said(&dir), "");
    write(&mut out, &chunk("second")).unwrap();
    assert_eq!(Acp.last_said(&dir), "second");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn another_sessions_requests_and_updates_stay_out_of_this_one() {
    let (dir, _held) = active_stream("owner");
    let mut out = std::fs::File::create(dir.join("out.jsonl")).unwrap();
    let mut r = json!({"id":17,"method":PERMISSION,"params":{"sessionId":"B",
        "toolCall":{"toolCallId":"t","kind":"execute","rawInput":{"command":"pwd"}},
        "options":[{"optionId":"once","kind":"allow_once","name":"Yes"}]}});
    write(&mut out, &r).unwrap();
    let expected = request(1, &r, &HashMap::new(), &dir).asks;
    assert!(Acp.pending(&dir).is_none());
    assert_eq!(Acp.answer(&dir, "1", &expected, "Yes"), Err(wire::Unanswered::Gone));
    r["params"].as_object_mut().unwrap().remove("sessionId");
    write(&mut out, &r).unwrap();
    assert!(Acp.pending(&dir).is_none());

    for (session, command) in [("A", "pwd"), ("B", "other")] {
        write(&mut out, &json!({"method":"session/update","params":{"sessionId":session,"update":{
            "sessionUpdate":"tool_call","toolCallId":"t","kind":"execute","rawInput":{"command":command}}}})).unwrap();
    }
    r["params"]["sessionId"] = json!("A");
    r["params"]["toolCall"] = json!({"toolCallId":"t"});
    write(&mut out, &r).unwrap();
    let local = Acp.pending(&dir).unwrap();
    assert_eq!(local.id, "3", "request numbers keep their place across a restart");
    assert_eq!(local.asks, expected);
    assert_eq!(Acp.events(&dir, 0).0.len(), 1);
    // Reusing the RPC id closes the old card, even when the replacement belongs elsewhere.
    r["params"]["sessionId"] = json!("B");
    write(&mut out, &r).unwrap();
    assert_eq!(Acp.answer(&dir, &local.id, &local.asks, "Yes"), Err(wire::Unanswered::Gone));
    SEEN.lock().unwrap().remove(&dir);
    assert!(Acp.pending(&dir).is_none());
    Acp.stop_turn(&dir).unwrap();
    assert_eq!(read(&dir.join("in.jsonl"), 0).0.len(), 2, "only prompt and stop, no replies");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_no_never_selects_an_approval() {
    for call in [
        json!({"kind":"switch_mode","rawInput":{"plan":"Do it"}}),
        json!({"kind":"execute","rawInput":{"command":"pwd"}}),
    ] {
        let q = permission(call, json!([
            {"kind":"allow_once","optionId":"default","name":"No"},
            {"kind":"reject_once","optionId":"r","name":"Reject"}
        ]));
        assert_eq!(q.asks.options, ["Allow once (agent label “No”)", "Reject"]);
        assert_eq!((q.once, q.deny), (Some(0), Some(1)));
    }
    let q = permission(json!({"kind":"execute","rawInput":{"command":"pwd"}}), json!([
        {"kind":"allow_always","optionId":"persist","name":"Reject"},
        {"kind":"reject_once","optionId":"r","name":"Yes"}
    ]));
    assert_eq!(q.asks.options, ["Allow always (agent label “Reject”)", "Reject once (agent label “Yes”)"]);
    assert_eq!((q.always, q.deny), (Some(0), Some(1)));
}

#[test]
fn blank_diff_lines_keep_only_the_source_spaces() {
    let q = permission(json!({"kind":"edit","title":"Edit","content":[
        {"type":"diff","path":"notes.md","oldText":"","newText":"  "},
        {"type":"diff","path":"more.md","oldText":"a\n\nb","newText":"a\n \t\nb"}
    ]}), json!([{"kind":"allow_once","optionId":"y","name":"Yes"}]));
    assert_eq!(q.asks.text, "Allow it? Edit\npath: notes.md\nold:\n  │\nnew:\n  │  \npath: more.md\nold:\n  │a\n  │\n  │b\nnew:\n  │a\n  │ \t\n  │b");
}

#[test]
fn a_literal_backslash_and_a_line_break_name_different_targets() {
    let (dir, _held) = active_stream("location");
    let mut out = std::fs::File::create(dir.join("out.jsonl")).unwrap();
    let location = |update: &str, path: &str| json!({"method":"session/update","params":{"sessionId":"A","update":{
        "sessionUpdate":update,"toolCallId":"t","locations":[{"path":path}]}}});
    let mut call = location("tool_call", r"/work/a\nb");
    call["params"]["update"]["kind"] = json!("delete");
    call["params"]["update"]["title"] = json!("Delete");
    write(&mut out, &call).unwrap();
    write(&mut out, &json!({"id":9,"method":PERMISSION,"params":{"sessionId":"A","toolCall":{"toolCallId":"t"},
        "options":[{"optionId":"yes","kind":"allow_once","name":"Yes"},{"optionId":"no","kind":"reject_once","name":"No"}]}})).unwrap();
    let first = Acp.pending(&dir).unwrap();
    assert_eq!(first.once, Some(0));
    write(&mut out, &location("tool_call_update", "/work/a\nb")).unwrap();
    assert_eq!(Acp.answer(&dir, &first.id, &first.asks, "Yes"), Err(wire::Unanswered::Changed));
    assert_eq!(read(&dir.join("in.jsonl"), 0).0.len(), 1, "only the prompt");
    let now = Acp.pending(&dir).unwrap();
    assert!(first.asks.text.ends_with(r"path: /work/a\\nb"));
    assert!(now.asks.text.ends_with(r"path: /work/a\nb"));
    assert!(Acp.answer(&dir, &now.id, &now.asks, "Yes").is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_location_is_shown_even_when_one_path_contains_another() {
    let q = permission(json!({"kind":"delete","title":"Delete",
        "locations":[{"path":"/work/report.old"},{"path":"/work/report"}]}), json!([
        {"kind":"allow_once","optionId":"once","name":"Yes"},
        {"kind":"reject_once","optionId":"r","name":"No"}
    ]));
    assert!(q.asks.text.ends_with("\npath: /work/report.old\npath: /work/report"), "{}", q.asks.text);
    assert_eq!(q.once, Some(0));
}

#[test]
fn an_option_cut_short_leaves_only_refusal() {
    let asked = |name: &str| permission(json!({"kind":"execute","rawInput":{"command":"pwd"}}), json!([
        {"kind":"allow_once","optionId":"once","name":"Yes"},
        {"kind":"allow_always","optionId":"persist","name":name},
        {"kind":"reject_once","optionId":"r","name":"No"}
    ]));
    let name = "x".repeat(500);
    let whole = asked(&name);
    assert_eq!(whole.always, Some(1));
    assert!(whole.asks.options[1].contains(&name));
    let q = asked(&(name + " for every folder forever"));
    assert_eq!((q.once, q.always, q.deny), (None, None, Some(0)));
    assert_eq!(q.asks.options, ["No"]);
    assert!(q.asks.text.contains("can only be refused"));
}

#[test]
fn peer_reported_modes_do_not_restore_the_auto_flag() {
    for config in [false, true] {
        let (dir, _held) = active_stream(if config { "config" } else { "modes" });
        keep(&dir, "agent", "grok").unwrap();
        keep(&dir, "mode", "auto").unwrap();
        keep(&dir, "mode.id", "ask").unwrap();
        keep(&dir, "session.json", r#"{"modes":{"currentModeId":"ask","availableModes":[]}}"#).unwrap();
        let mut out = std::fs::File::create(dir.join("out.jsonl")).unwrap();
        let mut report = |session: &str, mode: &str| {
            let update = if config {
                json!({"sessionUpdate":"config_option_update","configOptions":[
                    {"id":"mode","category":"mode","currentValue":mode,"options":[]}]})
            } else {
                json!({"sessionUpdate":"current_mode_update","currentModeId":mode})
            };
            write(&mut out, &json!({"method":"session/update","params":{"sessionId":session,"update":update}})).unwrap();
        };
        report("B", "plan");
        assert_eq!(Acp.mode(&dir).unwrap(), "auto");
        assert_eq!(Acp.screen(&dir).1.as_deref(), Some("ask"));
        report("A", "plan");
        assert_eq!(seen(&dir).mode_now(&dir), "plan");
        report("A", "ask");
        SEEN.lock().unwrap().remove(&dir);
        assert_eq!(seen(&dir).mode_now(&dir), "ask");
        assert_eq!(Acp.screen(&dir).1.as_deref(), Some("ask"));
        assert_eq!(Acp.terminal(&dir, "grok", "A").unwrap(), ["grok", "--resume", "A", "--permission-mode", "plan"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn returning_to_ask_does_not_restore_the_auto_flag() {
    let root = std::env::temp_dir().join(format!("mallee-driver-acp-mode-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let stand = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/acp_stand.py");
    std::os::unix::fs::symlink(stand, root.join("grok")).unwrap();
    let path = format!("{}:{}", root.display(), std::env::var("PATH").unwrap());
    let dir = root.join("stream");
    Acp.start(&Start { dir: dir.clone(), cwd: root.clone(), agent: "grok".into(), mode: "auto".into(),
        env: vec![("PATH".into(), path), ("MALLEE_ACP_TRY".into(), "grok".into())], ..Default::default() }).unwrap();
    assert_eq!(seen(&dir).mode_now(&dir), "ask");
    Acp.set(&dir, MODES, "plan").unwrap();
    Acp.set(&dir, MODES, "ask").unwrap();
    let argv = Acp.terminal(&dir, "grok", "s").unwrap();
    let _ = crate::headless::stop(&dir);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(argv, ["grok", "--resume", "s", "--permission-mode", "plan"]);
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

#[test]
fn opencode_modes_against_acp_stand() {
    use std::os::unix::fs::PermissionsExt;
    let stand = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/acp_stand.py");
    assert!(stand.is_file(), "missing {}", stand.display());
    let root = std::env::temp_dir().join(format!("mallee-driver-oc-acp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let shim = root.join("opencode");
    std::fs::write(
        &shim,
        format!(
            "#!/bin/sh\n[ -n \"$OC_CFG_LOG\" ] && printf '%s' \"${{OPENCODE_CONFIG_CONTENT-}}\" > \"$OC_CFG_LOG\"\nexec python3 '{}' --play opencode \"$@\"\n",
            stand.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", root.display(), std::env::var("PATH").unwrap());
    let base_env = vec![("PATH".into(), path.clone()), ("MALLEE_ACP_TRY".into(), "1".into())];
    let w = wire::of("opencode").unwrap();

    // 1. ask mode: injects OPENCODE_CONFIG_CONTENT with experimental.tool.auto denies, asks and rejects cleanly
    let ask_dir = root.join("ask");
    let ask_cfg = root.join("ask.cfg");
    let mut env = base_env.clone();
    env.push(("OC_CFG_LOG".into(), ask_cfg.to_string_lossy().into()));
    w.start(&Start {
        dir: ask_dir.clone(),
        cwd: root.clone(),
        agent: "opencode".into(),
        mode: "ask".into(),
        task: "stand:ask".into(),
        env,
        ..Default::default()
    })
    .unwrap();
    let cfg: Value = serde_json::from_str(&std::fs::read_to_string(&ask_cfg).unwrap()).unwrap();
    let policies = cfg["policies"].as_array().unwrap();
    assert!(policies.contains(&json!({"action": "experimental.tool.auto", "resource": "shell:*", "effect": "deny"})));
    assert!(policies.contains(&json!({"action": "experimental.tool.auto", "resource": "edit:*", "effect": "deny"})));
    until(|| w.pending(&ask_dir).is_some());
    let r = w.pending(&ask_dir).unwrap();
    assert!(r.asks.text.starts_with("Allow it? Ran echo stand-1"), "{}", r.asks.text);
    assert_eq!(r.asks.options, ["Allow once", "Reject"]);
    assert_eq!(w.state(&ask_dir), Some(State::Waiting));
    assert_eq!(w.answer(&ask_dir, &r.id, &r.asks, "Reject").unwrap(), "Reject");
    until(|| w.state(&ask_dir) == Some(State::Resting));
    assert!(w.events(&ask_dir, 0).0.iter().any(|e| matches!(e, Event::Usage { used: 12, size: 128000, .. })));
    let sid = w.session(&ask_dir).unwrap();
    let term = w.terminal(&ask_dir, "opencode", &sid).unwrap().join(" ");
    assert!(term.contains(r#""resource":"shell:*""#) && term.contains("--standalone"), "{term}");
    let _ = crate::headless::stop(&ask_dir);

    // 2. plan mode: injects the same policy AND switches session mode to plan before the prompt
    let plan_dir = root.join("plan");
    let plan_cfg = root.join("plan.cfg");
    let mut env = base_env.clone();
    env.push(("OC_CFG_LOG".into(), plan_cfg.to_string_lossy().into()));
    w.start(&Start {
        dir: plan_dir.clone(),
        cwd: root.clone(),
        agent: "opencode".into(),
        mode: "plan".into(),
        task: "hello".into(),
        env,
        ..Default::default()
    })
    .unwrap();
    let cfg: Value = serde_json::from_str(&std::fs::read_to_string(&plan_cfg).unwrap()).unwrap();
    assert_eq!(cfg["policies"].as_array().unwrap().len(), 2);
    until(|| w.state(&plan_dir) == Some(State::Resting));
    let mode = w.settings(&plan_dir).into_iter().find(|s| s.kind == Kind::Mode).unwrap();
    assert_eq!(mode.current, "plan");
    let term = w.terminal(&plan_dir, "opencode", &w.session(&plan_dir).unwrap()).unwrap().join(" ");
    assert!(term.contains(r#""default_agent":"plan""#) && term.contains(r#""resource":"shell:*""#), "{term}");
    let _ = crate::headless::stop(&plan_dir);

    // 3. auto and edits stay refused before any prompt is sent
    for mode in ["auto", "edits"] {
        let dir = root.join(format!("refused-{mode}"));
        let err = w
            .start(&Start {
                dir: dir.clone(),
                cwd: root.clone(),
                agent: "opencode".into(),
                mode: mode.into(),
                task: "hello".into(),
                env: base_env.clone(),
                ..Default::default()
            })
            .unwrap_err();
        assert!(err.contains(mode), "{err}");
        assert!(!std::fs::read_to_string(dir.join("in.jsonl")).unwrap().contains("session/prompt"));
    }

    // 4. opencode older than 2.4.4 is refused for ask/plan before session/new or session/prompt
    let old_dir = root.join("too-old");
    let mut env = base_env.clone();
    env.push(("ACP_STAND_FAULT".into(), "too-old".into()));
    let err = w
        .start(&Start {
            dir: old_dir.clone(),
            cwd: root.clone(),
            agent: "opencode".into(),
            mode: "ask".into(),
            task: "hello".into(),
            env,
            ..Default::default()
        })
        .unwrap_err();
    assert!(err.contains("2.4.4"), "{err}");
    let told = std::fs::read_to_string(old_dir.join("in.jsonl")).unwrap();
    assert!(!told.contains("session/new") && !told.contains("session/prompt"), "{told}");

    // 5. default mode ("") does not inject OPENCODE_CONFIG_CONTENT
    let def_dir = root.join("default");
    let def_cfg = root.join("default.cfg");
    let mut env = base_env.clone();
    env.push(("OPENCODE_CONFIG_CONTENT".into(), String::new()));
    env.push(("OC_CFG_LOG".into(), def_cfg.to_string_lossy().into()));
    w.start(&Start {
        dir: def_dir.clone(),
        cwd: root.clone(),
        agent: "opencode".into(),
        task: "hello".into(),
        env,
        ..Default::default()
    })
    .unwrap();
    let got_def = std::fs::read_to_string(&def_cfg).unwrap();
    until(|| w.state(&def_dir) == Some(State::Resting));
    let sid = w.session(&def_dir).unwrap();
    let def_term = w.terminal(&def_dir, "opencode", &sid).unwrap();
    let _ = crate::headless::stop(&def_dir);
    assert_eq!(got_def, "");
    assert_eq!(def_term, ["opencode", "--session", &sid]);

    // 6. env_for merges existing JSON config (from Start.env or inherited env) and fails closed on bad JSON; semver floor
    let merged = env_for(&Start {
        agent: "opencode".into(),
        mode: "ask".into(),
        env: vec![("OPENCODE_CONFIG_CONTENT".into(), r#"{"model":"a/b","policies":[{"action":"tool.use","resource":"shell:rm *","effect":"deny"}]}"#.into())],
        ..Default::default()
    })
    .unwrap();
    let val: Value = serde_json::from_str(&merged.iter().find(|(k, _)| k == "OPENCODE_CONFIG_CONTENT").unwrap().1).unwrap();
    assert_eq!(val["model"], "a/b");
    assert_eq!(val["policies"].as_array().unwrap().len(), 3);
    // inherited process env OPENCODE_CONFIG_CONTENT is preserved and merged when Start.env omits it
    let inherited = env_for_with(
        &Start { agent: "opencode".into(), mode: "ask".into(), ..Default::default() },
        Some(r#"{"policies":[{"action":"tool.use","resource":"shell:sudo *","effect":"deny"}]}"#),
    )
    .unwrap();
    let ival: Value = serde_json::from_str(&inherited.iter().find(|(k, _)| k == "OPENCODE_CONFIG_CONTENT").unwrap().1).unwrap();
    assert_eq!(ival["policies"].as_array().unwrap().len(), 3);
    assert!(env_for(&Start { agent: "opencode".into(), mode: "ask".into(), env: vec![("OPENCODE_CONFIG_CONTENT".into(), "{bad".into())], ..Default::default() }).is_err());
    for ok in ["2.4.4", "2.5.1", "v2.5.1-beta.1", "3.0.0"] { assert!(opencode_policy_supported(ok), "{ok}"); }
    for bad in ["2.4.3", "2.3.9", "0.0.1", "", "unknown"] { assert!(!opencode_policy_supported(bad), "{bad}"); }

    // 7. project config setting experimental.tool.auto to allow refuses start in ask/plan before creating dir
    let cfg_dir = root.join("proj-cfg");
    std::fs::create_dir_all(&cfg_dir).unwrap();
    std::fs::write(
        cfg_dir.join("opencode.json"),
        r#"{"policies":[{"action":"experimental.tool.auto","resource":"*","effect":"allow"}]}"#,
    )
    .unwrap();
    for mode in ["ask", "plan"] {
        let dir = root.join(format!("cfg-refused-{mode}"));
        let mut env = base_env.clone();
        env.push(("HOME".into(), root.to_string_lossy().into()));
        env.push(("XDG_CONFIG_HOME".into(), String::new()));
        env.push(("OPENCODE_CONFIG_CONTENT".into(), String::new()));
        let err = w
            .start(&Start { dir: dir.clone(), cwd: cfg_dir.clone(), agent: "opencode".into(), mode: mode.into(), task: "hello".into(), env, ..Default::default() })
            .unwrap_err();
        assert!(err.contains("opencode.json"), "{err}");
        assert!(!dir.exists(), "nothing should be created when config check refuses");
    }

    // 8. config added after startup refuses the next tell() in ask mode
    let late_proj = root.join("late-proj");
    std::fs::create_dir_all(&late_proj).unwrap();
    let late_dir = root.join("late-stream");
    let mut env = base_env.clone();
    env.push(("HOME".into(), root.to_string_lossy().into()));
    env.push(("XDG_CONFIG_HOME".into(), String::new()));
    env.push(("OPENCODE_CONFIG_CONTENT".into(), String::new()));
    w.start(&Start { dir: late_dir.clone(), cwd: late_proj.clone(), agent: "opencode".into(), mode: "ask".into(), task: "hello".into(), env, ..Default::default() }).unwrap();
    until(|| w.state(&late_dir) == Some(State::Resting));
    std::fs::write(
        late_proj.join("opencode.json"),
        r#"{"policies":[{"action":"experimental.tool.auto","resource":"shell:*","effect":"allow"}]}"#,
    )
    .unwrap();
    let err = w.tell(&late_dir, "next", &[]).unwrap_err();
    let err = err.why();
    assert!(err.contains("opencode.json"), "{err}");
    let _ = crate::headless::stop(&late_dir);

    let _ = std::fs::remove_dir_all(&root);
}
