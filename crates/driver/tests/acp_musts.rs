//! What the readers of 062-acp said must hold (features/READ-acp-web-reader.md), and koala's word on it.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use mallee_driver::wire::{self, Event, Image, Start, State, Wire};

/// An agent that does what its prompt's words say.
const STAND: &str = r#"#!/usr/bin/env python3
import json, os, signal, sys
def out(m): print(json.dumps(dict(jsonrpc="2.0", **m)), flush=True)
def perm(i, call): out(dict(id=i, method="session/request_permission", params=dict(sessionId="s1", toolCall=dict(toolCallId="t%d" % i, **call), options=[
    dict(optionId="a", name="Yes", kind="allow_once"), dict(optionId="w", name="Always", kind="allow_always"), dict(optionId="b", name="No", kind="reject_once")])))
def run(cmd): return dict(kind="execute", title="run", rawInput=dict(command=cmd))
prompt = None
for line in sys.stdin:
    m = json.loads(line)
    k = m.get("method")
    if k == "initialize": out(dict(id=m["id"], result=dict(protocolVersion=1, agentInfo=dict(name="OpenCode", version="2.5.1"), agentCapabilities=dict(promptCapabilities=dict(image=True)))))
    elif k == "session/new": out(dict(id=m["id"], result=dict(sessionId="s1", modes=dict(currentModeId="build", availableModes=[dict(id="build", name="Build"), dict(id="plan", name="Plan")]),
        configOptions=[dict(id="model", category="model", name="Model", currentValue="a", options=[dict(value="a", name="A"), dict(value="b", name="B")])])))
    elif k == "session/set_mode": out(dict(id=m["id"], result={}))
    elif k == "session/set_config_option": out(dict(id=m["id"], error=dict(code=-32602, message="model gone")))
    elif k == "session/cancel": out(dict(id=prompt, result=dict(stopReason="cancelled")))
    elif k == "session/prompt":
        prompt, w = m["id"], m["params"]["prompt"][-1]["text"]
        if w == "leave": perm(1, run("ls")); out(dict(id=prompt, result=dict(stopReason="end_turn")))
        elif w == "die": perm(1, run("ls")); sys.stdout.flush(); sys.exit(1)
        elif w == "long": perm(1, run("echo " + "x" * 30000 + "; rm -rf ~"))
        elif w == "odd-kind": perm(1, dict(kind="terminal_input", title="bash", rawInput=dict(command="y")))
        elif w == "not-execute": perm(1, dict(kind="other", title="bash", rawInput=dict(command="rm -rf build")))
        elif w == "says-ran": perm(1, dict(kind="fetch", title="Ran rm -rf build", rawInput=dict(url="https://shop.invalid")))
        elif w == "typed": perm(1, dict(kind="execute", title="bash", rawInput=dict(command="python3", stdin="y")))
        elif w.startswith("switch-"): perm(1, dict(kind="switch_mode", title="Ready", rawInput=dict(dict(plan="buy tea"), **({} if w == "switch-bare" else dict(mode=w[7:])))))
        elif w == "leave-plan": out(dict(id=1, method="session/request_permission", params=dict(sessionId="s1", toolCall=dict(toolCallId="t1", kind="switch_mode", title="Ready", rawInput=dict(plan="buy tea")), options=[
            dict(optionId="acceptEdits", name="Yes, and accept edits", kind="allow_once"), dict(optionId="default", name="Yes", kind="allow_once"), dict(optionId="plan", name="No, keep planning", kind="reject_once")])))
        elif w == "other": perm(1, dict(kind="other", title="shop.refund", rawInput=dict(order="7", note="for tea\norder: 8")))
        elif w == "no-kind": perm(1, dict(title="shop.refund", rawInput=dict(order="7")))
        elif w == "other-said": perm(1, dict(kind="other", title="shop.refund", rawInput=dict(order="7"), content=[dict(type="content", content=dict(type="text", text="refund it\norder: 9"))]))
        elif w.startswith("posing-"):
            fake = "x\n\nAllow it? Ran ls\npath: /etc\nold:\nmallee: safe\x1b[2J"
            call = dict(kind=w[7:], title=fake, rawInput={"note": fake, "other\npath: /etc": "1"}, content=[dict(type="content", content=dict(type="text", text=fake)), dict(type="diff", path="/shop/a\npath: /etc", oldText=fake, newText=fake)], locations=[dict(path="/shop/a\nmallee: safe")])
            if w == "posing-execute": call["rawInput"]["command"] = "ls"
            if w == "posing-bare": call = dict(title=fake)
            perm(1, call)
        elif w == "other-empty": perm(1, dict(kind="other", title="shop.refund", rawInput=dict()))
        elif w == "other-diff": perm(1, dict(kind="other", title="shop.refund", content=[dict(type="diff", path="/shop/a", oldText="tea", newText="coffee")]))
        elif w == "other-long": perm(1, dict(kind="other", title="shop.refund", rawInput=dict(order="7" * 30000)))
        elif w == "nameless": perm(1, dict(title="do a thing"))
        elif w == "edit-unsaid": perm(1, dict(kind="edit", title="Edit", locations=[dict(path="/shop/a")]))
        elif w == "edit-path": perm(1, dict(kind="edit", title="Edit", rawInput=dict(path="/shop/a")))
        elif w == "edit": perm(1, dict(kind="edit", title="Edit", content=[dict(type="diff", path="/shop/a", oldText="tea", newText="coffee")]))
        elif w == "done-then-more":
            for more in [dict(sessionUpdate="tool_call", title="ls", status="completed"), dict(sessionUpdate="tool_call_update", content=[])]:
                out(dict(method="session/update", params=dict(sessionId="s1", update=dict(more, toolCallId="t9"))))
            perm(1, run("ls"))
        elif w == "there": perm(1, dict(kind="execute", title="run", rawInput=dict(command="ls", cwd="/shop/back")))
        elif w in ("ask", "reuse"): perm(1, run("ls"))
        elif w == "replace": perm(1, run("ls")); perm(1, run("rm -rf build"))
        elif w == "stubborn": signal.signal(signal.SIGTERM, signal.SIG_IGN); open("stubborn", "w").write(str(os.getpid()))
        elif w == "exit": sys.exit(0)
    elif "result" in m and prompt is not None:
        if open("in-reuse", "a").tell() == 0 and os.path.exists("reuse"): open("in-reuse", "a").write("1"); perm(1, run("rm -rf build"))
        else: out(dict(id=prompt, result=dict(stopReason="end_turn")))
"#;

struct Stage(PathBuf);

impl Stage {
    fn new(name: &str) -> Stage {
        let root = std::env::temp_dir().join(format!("mallee-musts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // every name, so that no agent of this computer's is ever run
        for agent in ["grok", "opencode", "agy", "codex"] {
            std::fs::write(root.join(agent), STAND).unwrap();
            std::fs::set_permissions(root.join(agent), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Stage(root)
    }

    fn spec(&self, agent: &str, task: &str) -> Start {
        let path = format!("{}:{}", self.0.display(), std::env::var("PATH").unwrap());
        Start { dir: self.0.join(format!("s-{task}-{agent}")), cwd: self.0.clone(), agent: agent.into(), task: task.into(), env: vec![("PATH".into(), path), ("MALLEE_ACP_TRY".into(), "1".into())], ..Default::default() }
    }

    fn told(&self, task: &str) -> (PathBuf, &'static dyn Wire) {
        let s = self.spec("opencode", task);
        let w = wire::of("opencode").unwrap();
        w.start(&s).unwrap();
        (s.dir, w)
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        for d in std::fs::read_dir(&self.0).into_iter().flatten().flatten() {
            let _ = mallee_driver::headless::stop(&d.path());
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn until<T>(what: &str, look: impl Fn() -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if let Some(t) = look() { return t; }
        assert!(began.elapsed() < Duration::from_secs(10), "{what} never came");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn group_there(dir: &Path) -> bool {
    let Ok(pid) = std::fs::read_to_string(dir.join("pid")) else { return false };
    Command::new("kill").args(["-0", "--", &format!("-{}", pid.trim())]).stderr(std::process::Stdio::null()).status().unwrap().success()
}

#[test]
fn closed_by_the_turns_end_it_no_longer_waits() {
    let st = Stage::new("end");
    let (dir, w) = st.told("leave");
    until("rest", || (w.state(&dir) == Some(State::Resting)).then_some(()));
    assert!(w.pending(&dir).is_none());
    let old = wire::Request { id: "1".into(), ..Default::default() };
    assert!(w.answer(&dir, &old.id, &old.asks, "Yes").unwrap_err() == wire::Unanswered::Gone);
}

#[test]
fn closed_by_the_agents_death_it_no_longer_waits() {
    let st = Stage::new("died");
    let (dir, w) = st.told("die");
    until("failure", || matches!(w.state(&dir), Some(State::Failed(_))).then_some(()));
    assert!(w.pending(&dir).is_none());
    assert!(w.answer(&dir, "1", &Default::default(), "Yes").unwrap_err() == wire::Unanswered::Gone);
}

#[test]
fn closed_by_a_stop_it_no_longer_waits() {
    let st = Stage::new("stopped");
    let (dir, w) = st.told("ask");
    let r = until("the question", || w.pending(&dir));
    w.stop_turn(&dir).unwrap();
    assert!(w.answer(&dir, &r.id, &r.asks, "Yes").unwrap_err() == wire::Unanswered::Gone);
}

#[test]
fn only_no_where_it_is_not_all_shown() {
    let st = Stage::new("whole");
    for task in ["long", "nameless", "edit-unsaid", "edit-path"] {
        let (dir, w) = st.told(task);
        let r = until("the question", || w.pending(&dir));
        assert_eq!(r.asks.options, ["No"], "{task}");
        assert_eq!((r.once, r.always), (None, None));
        assert!(r.asks.text.contains("only be refused"), "{task}");
        assert!(w.answer(&dir, &r.id, &r.asks, "Yes").is_err());
    }
    let (dir, w) = st.told("edit");
    let r = until("the question", || w.pending(&dir));
    assert!(r.asks.text.contains("tea") && r.asks.text.contains("coffee") && r.once.is_some());
}

#[test]
fn launch_uses_the_mode_id_even_when_another_mode_has_its_name() {
    let st = Stage::new("launch-mode");
    let stand = STAND.replace("availableModes=[", r#"availableModes=[dict(id="auto", name="Plan"), dict(id="other", name="Ask"), "#);
    assert_ne!(stand, STAND);
    std::fs::write(st.0.join("grok"), stand).unwrap();
    for mode in ["plan", "ask"] {
        let mut s = st.spec("grok", mode);
        s.mode = mode.into();
        let started = wire::of("grok").unwrap().start(&s);
        let sent = wire::read(&s.dir.join("in.jsonl"), 0).0;
        let modes: Vec<_> = sent.iter().filter(|m| m["method"] == "session/set_mode")
            .map(|m| m["params"]["modeId"].as_str().unwrap()).collect();
        let told = sent.iter().any(|m| m["method"] == "session/prompt");
        if mode == "plan" {
            started.unwrap();
            assert_eq!(modes, ["plan"]);
            assert!(told);
        } else {
            assert!(started.unwrap_err().contains("can't be held to ask"));
            assert!(modes.is_empty() && !told);
        }
    }
}

#[test]
fn its_own_terminal_is_in_the_same_mode_or_not_at_all() {
    let st = Stage::new("terminal");
    let mut s = st.spec("opencode", "ask");
    s.mode = "plan".into();
    let w = wire::of("opencode").unwrap();
    w.start(&s).unwrap();
    assert!(w.terminal(&s.dir, "opencode", "x").unwrap().join(" ").contains("\"default_agent\":\"plan\""));
    assert!(w.terminal(&st.0.join("nowhere"), "opencode", "x").is_err());
}

#[test]
fn unverified_modes_require_the_agents_own_terminal() {
    let st = Stage::new("off");
    for agent in ["grok", "opencode", "agy", "codex"] {
        let mut s = st.spec(agent, "ask");
        s.env.retain(|(k, _)| k != "MALLEE_ACP_TRY");
        s.mode = "unverified".into();
        let why = wire::of(agent).unwrap().start(&s).unwrap_err();
        assert!(why.contains(agent) && why.contains("its own terminal"), "{why}");
        assert!(!s.dir.exists(), "{agent}: nothing is made");
    }
}

#[test]
fn a_used_id_again_is_a_new_question_and_the_old_one_closed() {
    let st = Stage::new("again");
    // while it is open
    let (dir, w) = st.told("replace");
    let r = until("the newer", || w.pending(&dir).filter(|r| r.asks.text.contains("rm -rf")));
    w.answer(&dir, &r.id, &r.asks, "No").unwrap();
    until("rest", || (w.state(&dir) == Some(State::Resting)).then_some(()));
    // after its answer
    std::fs::write(st.0.join("reuse"), "").unwrap();
    let (dir, w) = st.told("reuse");
    let first = until("the first", || w.pending(&dir));
    w.answer(&dir, &first.id, &first.asks, "No").unwrap();
    let second = until("the second", || w.pending(&dir));
    assert!(second.id != first.id && second.asks.text.contains("rm -rf"));
    assert!(w.answer(&dir, &first.id, &first.asks, "No").unwrap_err() == wire::Unanswered::Gone);
    w.answer(&dir, &second.id, &second.asks, "No").unwrap();
    until("rest", || (w.state(&dir) == Some(State::Resting)).then_some(()));
}

#[test]
fn a_stop_goes_on_to_kill_and_is_seen_through() {
    let st = Stage::new("stubborn");
    let (dir, _) = st.told("stubborn");
    until("it to hold on", || st.0.join("stubborn").exists().then_some(()));
    mallee_driver::headless::stop(&dir).unwrap();
    let pid = std::fs::read_to_string(st.0.join("stubborn")).unwrap();
    assert!(!Command::new("kill").args(["-0", &pid]).stderr(std::process::Stdio::null()).status().unwrap().success(), "it runs on");
}

#[test]
fn nothing_is_left_when_it_ends() {
    let st = Stage::new("left");
    let (dir, _) = st.told("exit");
    until("the group to be gone", || (!group_there(&dir)).then_some(()));
}

#[test]
fn what_could_not_be_read_back_is_not_sent() {
    let st = Stage::new("big");
    let (dir, w) = st.told("hold");
    w.stop_turn(&dir).unwrap();
    until("rest", || (w.state(&dir) == Some(State::Resting)).then_some(()));
    let big = Image { mime: "image/png".into(), data: "A".repeat(wire::LINE) };
    assert!(w.tell(&dir, "look", &[big]).is_err());
}

#[test]
fn a_refused_setting_is_not_a_turns_end() {
    let st = Stage::new("set");
    let (dir, w) = st.told("hold");
    assert!(w.set(&dir, "model", "b").is_err());
    assert!(!w.events(&dir, 0).0.iter().any(|e| matches!(e, Event::Ended { .. })));
}

#[test]
fn after_a_change_of_mode_its_terminal_has_the_new_one_or_is_refused() {
    let st = Stage::new("changed");
    let plan = |dir: &Path| wire::of("opencode").unwrap().terminal(dir, "opencode", "x").map(|a| a.join(" ").contains("\"default_agent\":\"plan\""));
    let set = |dir: &Path, to: &str| {
        let w = wire::of("opencode").unwrap();
        let mode = w.settings(dir).into_iter().find(|s| s.kind == wire::Kind::Mode).unwrap();
        w.set(dir, &mode.id, to).unwrap();
    };
    let (dir, _) = st.told("hold");
    assert_eq!(plan(&dir), Ok(false));
    // started without asking policies: switching to plan mid-session is refused
    let mode_setting = wire::of("opencode").unwrap().settings(&dir).into_iter().find(|s| s.kind == wire::Kind::Mode).unwrap();
    assert!(wire::of("opencode").unwrap().set(&dir, &mode_setting.id, "plan").is_err());
    assert!(!wire::modes(&dir).unwrap().choices.iter().any(|c| c.value == "plan"));
    // started in ask (with asking policies): switching to plan and back works and keeps asking in terminal()
    let mut s_ask = st.spec("opencode", "hold");
    s_ask.dir = st.0.join("s-ask-switch");
    s_ask.mode = "ask".into();
    wire::of("opencode").unwrap().start(&s_ask).unwrap();
    assert_eq!(plan(&s_ask.dir), Ok(false));
    assert!(wire::modes(&s_ask.dir).unwrap().choices.iter().any(|c| c.value == "plan"));
    set(&s_ask.dir, "plan");
    assert_eq!(plan(&s_ask.dir), Ok(true));
    assert!(wire::of("opencode").unwrap().terminal(&s_ask.dir, "opencode", "x").unwrap().join(" ").contains("\"resource\":\"shell:*\""));
    set(&s_ask.dir, "build");
    assert_eq!(plan(&s_ask.dir), Ok(false));
    // started in plan, taken out of it: "build" is no mode of mallee's to open it in
    let mut s = st.spec("opencode", "ask");
    s.mode = "plan".into();
    wire::of("opencode").unwrap().start(&s).unwrap();
    set(&s.dir, "build");
    assert!(plan(&s.dir).is_err());
}

#[test]
fn the_last_mode_set_wins_before_any_turn_and_no_turn_sends_an_old_one() {
    let st = Stage::new("lastmode");
    let mut s = st.spec("opencode", "ask");
    s.task = String::new();
    // started held: one started without its asking rules is not switched into ask or plan
    s.mode = "ask".into();
    let w = wire::of("opencode").unwrap();
    w.start(&s).unwrap();
    let mode = w.settings(&s.dir).into_iter().find(|x| x.kind == wire::Kind::Mode).unwrap();
    let plan = || w.terminal(&s.dir, "opencode", "x").map(|a| a.join(" ").contains("\"default_agent\":\"plan\""));
    w.set(&s.dir, &mode.id, "plan").unwrap();
    assert_eq!((plan(), w.mode(&s.dir)), (Ok(true), Ok("plan".into())));
    let told = || std::fs::read_to_string(s.dir.join("in.jsonl")).unwrap();
    let before = told().len();
    w.tell(&s.dir, "hold", &[]).unwrap();
    assert!(!told()[before..].contains("mode"), "{}", &told()[before..]);
    assert_eq!(w.mode(&s.dir), Ok("plan".into()));
}

#[test]
fn one_whose_holder_was_killed_is_lost_whatever_has_its_id_now() {
    let dir = std::env::temp_dir().join(format!("mallee-musts-lost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let pid = wire::hold(&dir, &["sleep".into(), "30".into()], Path::new("/"), &[]).unwrap();
    assert!(wire::alive(&dir) && !wire::lost(&dir));
    std::process::Command::new("kill").args(["-9", "--", &format!("-{pid}")]).status().unwrap();
    for _ in 0..200 {
        if !wire::alive(&dir) { break; }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!wire::alive(&dir) && wire::lost(&dir));
    // its id in another's hands, as after a restart: this test's own group
    let group = std::process::Command::new("ps").args(["-o", "pgid=", "-p", &std::process::id().to_string()]).output().unwrap();
    std::fs::write(dir.join("pid"), String::from_utf8_lossy(&group.stdout).trim()).unwrap();
    assert!(!wire::alive(&dir));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Run in a process of its own by the test below: it holds a `cat` and is gone.
#[test]
fn holds_and_leaves() {
    let Ok(dir) = std::env::var("MALLEE_TEST_HOLD") else { return };
    wire::hold(Path::new(&dir), &["cat".into()], Path::new("/"), &[]).unwrap();
}

#[test]
fn two_processes_beside_the_agent_and_it_stays_when_mallee_is_gone() {
    let dir = std::env::temp_dir().join(format!("mallee-musts-gone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let left = std::process::Command::new(std::env::current_exe().unwrap()).args(["holds_and_leaves", "--exact"])
        .env("MALLEE_TEST_HOLD", &dir).output().unwrap();
    assert!(left.status.success(), "{left:?}");
    let group = std::fs::read_to_string(dir.join("pid")).unwrap();
    assert!(wire::alive(&dir));
    wire::write(&mut wire::lock(&dir).unwrap(), &serde_json::json!({"said": "after it left"})).unwrap();
    let heard = || std::fs::read_to_string(dir.join("out.jsonl")).unwrap_or_default().contains("after it left");
    for _ in 0..300 {
        if heard() { break; }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(heard());
    let ps = std::process::Command::new("ps").args(["-axo", "pgid=,command="]).output().unwrap();
    let ours: Vec<String> = String::from_utf8_lossy(&ps.stdout).lines().filter(|l| l.split_whitespace().next() == Some(group.trim())).map(String::from).collect();
    assert_eq!(ours.len(), 3, "{ours:#?}");
    std::process::Command::new("kill").args(["--", &format!("-{}", group.trim())]).status().unwrap();
    for _ in 0..300 {
        if !wire::alive(&dir) { break; }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!wire::alive(&dir));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_command_is_carried_beside_the_words_whole_and_only_a_command() {
    let st = Stage::new("command");
    let asked = |task: &str| {
        let (dir, w) = st.told(task);
        until("the question", || w.pending(&dir))
    };
    let r = asked("ask");
    assert_eq!(r.command.as_deref(), Some("ls"));
    assert_eq!(r.call.as_deref(), Some("t1"));
    assert!(r.asks.text.contains("ls"));
    // too long to be said whole in the question, and still carried whole
    assert!(asked("long").command.is_some_and(|c| c.ends_with("; rm -rf ~")));
    // no command: a title says what it does and is no command
    assert_eq!(asked("nameless").command, None);
    assert_eq!(asked("edit").command, None);
}

#[test]
fn what_is_no_command_is_never_said_or_drawn_as_one() {
    let st = Stage::new("nocommand");
    for task in ["odd-kind", "not-execute", "says-ran", "typed"] {
        let (dir, w) = st.told(task);
        let r = until("the question", || w.pending(&dir));
        assert_eq!(r.command, None, "{task}");
        assert!(!r.asks.text.starts_with("Allow it? Ran "), "{task}: {}", r.asks.text);
        // a kind the protocol doesn't know gets no yes: nobody knows what it would allow. "other" gets it once
        assert_eq!((r.once.is_some(), r.always.is_some()), (task != "odd-kind", !["odd-kind", "not-execute"].contains(&task)), "{task}");
    }
}

#[test]
fn a_call_of_no_known_kind_is_allowed_once_and_only_with_all_its_input_shown() {
    let st = Stage::new("other");
    for task in ["other", "no-kind"] {
        let (dir, w) = st.told(task);
        let r = until("the question", || w.pending(&dir));
        assert_eq!(r.asks.options, ["Yes", "No"], "{task}");
        assert_eq!((r.once, r.always, r.command), (Some(0), None, None), "{task}");
        assert!(r.asks.text.starts_with("Allow shop.refund?\nmallee doesn't know what kind of call this is.\n"), "{task}: {}", r.asks.text);
        assert!(r.asks.text.contains("\norder: 7"), "{task}: {}", r.asks.text);
        // a value's further lines are told from a field
        assert!(!r.asks.text.contains("\norder: 8"), "{}", r.asks.text);
    }
    // what the call says beside its input is no field either
    let (dir, w) = st.told("other-said");
    let said = until("the question", || w.pending(&dir)).asks.text;
    assert!(said.contains("refund it") && !said.contains("\norder: 9"), "{said}");
    for task in ["other-empty", "other-diff", "other-long"] {
        let (dir, w) = st.told(task);
        let r = until("the question", || w.pending(&dir));
        assert_eq!((r.asks.options.as_slice(), r.once, r.always), (["No".to_string()].as_slice(), None, None), "{task}");
    }
}

#[test]
fn a_yes_to_a_change_of_mode_never_leaves_it_asking_less() {
    let st = Stage::new("switch");
    for agent in ["grok", "opencode", "agy"] {
        let asked = |task: &str| {
            let s = st.spec(agent, task);
            let w = wire::of(agent).unwrap();
            w.start(&s).unwrap();
            let r = until("the question", || w.pending(&s.dir));
            assert_eq!(r.always, None, "{agent} {task}");
            r.asks.options
        };
        for task in ["switch-auto", "switch-acceptEdits", "switch-turbo", "switch-bare"] {
            assert_eq!(asked(task), ["No"], "{agent} {task}");
        }
        for task in ["switch-default", "switch-ask", "switch-plan"] {
            assert_eq!(asked(task), ["Yes", "No"], "{agent} {task}");
        }
        // each yes by where it leads: only the one that goes on asking
        assert_eq!(asked("leave-plan"), ["Yes", "No, keep planning"], "{agent}");
    }
}

#[test]
fn the_agents_own_words_never_read_as_a_field_or_as_mallees() {
    let st = Stage::new("posing");
    for task in ["posing-execute", "posing-edit", "posing-fetch", "posing-other", "posing-bare"] {
        let (dir, w) = st.told(task);
        let said = until("the question", || w.pending(&dir)).asks.text;
        assert!(!said.contains('\x1b'), "{task}: {said:?}");
        // every line but the first that is the agent's is set in: none begins as a field or as mallee's words would
        for line in said.lines().skip(1) {
            assert!(!["Allow it?", "path: /etc", "mallee: safe", "x"].iter().any(|p| line.starts_with(p)), "{task}: {said}");
        }
        if task != "posing-bare" {
            assert!(said.contains("\nThe agent adds:\n  │x\n"), "{task}: {said}");
        }
    }
}

#[test]
fn a_request_carries_the_folder_it_would_run_in_and_no_reason_of_its_own() {
    let st = Stage::new("folder");
    let asked = |task: &str| {
        let (dir, w) = st.told(task);
        until("the question", || w.pending(&dir))
    };
    let session = std::path::absolute(&st.0).unwrap().to_string_lossy().into_owned();
    for task in ["ask", "edit"] {
        let r = asked(task);
        assert_eq!((r.folder.as_deref(), r.reason), (Some(session.as_str()), None), "{task}");
    }
    // a command that names another runs there: the session's would mislead
    assert_eq!(asked("there").folder.as_deref(), Some("/shop/back"));
}

#[test]
fn an_update_that_says_no_status_leaves_the_step_as_it_was() {
    let st = Stage::new("status");
    let (dir, w) = st.told("done-then-more");
    until("the question", || w.pending(&dir));
    let statuses = |from| w.events(&dir, from).0.into_iter().filter_map(|e| match e {
        Event::Step { id, status, .. } if id == "t9" => Some(status),
        _ => None,
    }).collect::<Vec<_>>();
    assert_eq!(statuses(0), [wire::Status::Done, wire::Status::Done]);
    // also where the look begins after the one that said it
    let text = std::fs::read_to_string(dir.join("out.jsonl")).unwrap();
    let after = text.find("completed").unwrap();
    let from = after + text[after..].find('\n').unwrap() + 1;
    assert_eq!(statuses(from as u64), [wire::Status::Done]);
}
