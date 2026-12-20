//! `mallee serve`: a session with no screen, spoken to in JSON lines on stdin and stdout, for any
//! interface to be built on (another program runs it as its child, as Herdr's `hc connect` is run).
//!
//! In, one request a line: `{"id":1,"method":"say","params":{"text":"hi"}}`. Methods: say {text},
//! interrupt, model {model, effort?}, hand {agent, model?, effort?}, recap, turns, state, threads (this
//! repository's conversations, every agent's, the newest first), open {id, hand?} (one of them taken up:
//! joined, resumed, or with hand handed to the agent in hand), reconnect {id, pane} (join only),
//! attach {pane, group, id?} (a live terminal
//! selected from a fresh local session), answer {question, n: [..]} (final
//! choices) or {question, text, ticked?} (a written reply), quit. Echoing state.asks guards against stale replies.
//! Out, one a line: an answer `{"id":1,"result":…}` or `{"id":1,"error":"…"}`, and events as the session
//! changes: `{"event":"turn","turn":{…}}` (a turn new or changed, the earlier ones first), `{"event":"reset","count":n}`
//! (replace the current history with the next n turns as one batch), `{"event":"state",…}`
//! (whether it works, what it asks, writes and does, the conversation it follows), `{"event":"note","text":…}`, `{"event":"recap",…}`.

use std::io::{BufRead, BufWriter, Write};
use std::thread;
use std::time::Instant;

use serde_json::{Value, json};

use crate::types::{Asks, Turn};
use crate::{Msg, Open, Session, recap};

/// What a request asks, read off its line.
#[derive(serde::Deserialize)]
struct Request {
    #[serde(default)]
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(serde::Serialize)]
struct Answer<T> {
    id: Value,
    result: T,
}

#[derive(serde::Serialize)]
#[serde(tag = "event", rename = "turn")]
struct TurnEvent<'a> {
    turn: &'a Turn,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<bool>,
}

pub fn run(args: &[String]) -> Result<(), String> {
    run_with_project(args, None)
}

pub fn run_with_project(args: &[String], project: Option<std::path::PathBuf>) -> Result<(), String> {
    crate::mux::missing()?;
    let machines = if project.is_some() {
        mallee_machines::Store::mallee().all().unwrap_or_default().into_iter().filter(|m| m.name != "local").map(|m| m.name).collect()
    } else { Vec::new() };
    // mallee's hooks say when the agent works; put in where they are not
    let _ = crate::hooks::ensure();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let open = Open { agent: flag("--agent"), model: flag("--model"), effort: flag("--effort"), new: args.iter().any(|a| a == "--new") };
    let fresh = open.new;
    let mut s = Session::open_with_pickers(open, false, project.clone())?;
    let tx = s.tx.clone();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(Msg::Request(Some(line))).is_err() {
                return;
            }
        }
        let _ = tx.send(Msg::Request(None));
    });
    let mut out = BufWriter::new(std::io::stdout().lock());
    let mut said = Said::default();
    let inbox = project.clone().map(|dir| {
        let projects = crate::alone::projects(&crate::config_file("projects"));
        say(&mut out, &json!({"connect": crate::alone::CONNECT, "koala": 1, "machines": machines, "projects": projects}));
        let tx = s.tx.clone();
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let reader = thread::spawn(move || {
            let wait = |d| matches!(stopped.recv_timeout(d), Err(std::sync::mpsc::RecvTimeoutError::Timeout));
            if let Err(e) = crate::alone::snapshots(&dir.to_string_lossy(), |line| tx.send(Msg::Snapshot(line.into())).is_ok(), wait) {
                let _ = tx.send(Msg::Failed(e));
            }
        });
        (stop, reader)
    });
    say(&mut out, &json!({"event": "opened", "root": s.root, "branch": s.branch, "agent": s.agent, "model": s.model, "pane": s.pane()}));
    let mut watching = false;
    let mut next = None;
    let mut ping_deadline = None;
    'session: loop {
        // Drain a batch up to the next request. Its answer must include all earlier events.
        while let Some(msg) = next.take().or_else(|| s.rx.try_recv().ok()) {
            if let Msg::Snapshot(line) = msg {
                if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() { break 'session; }
                continue;
            }
            if matches!(msg, Msg::Request(_)) {
                next = Some(msg);
                break;
            }
            let failure = match &msg {
                Msg::Started(Err(e)) if s.starting.as_ref().is_some_and(|st| st.words.is_some() || st.conv.is_some()) => Some(e),
                Msg::SendFailed(at, e) if *at == s.target().epoch => Some(e),
                _ => None,
            };
            if let Some(e) = failure {
                let disconnected = e == crate::session::CODEX_LOCKED || (s.home() && matches!(msg, Msg::Started(_)));
                say(&mut out, &json!({"event": "send_failed", "error": e, "disconnected": disconnected}));
            }
            if let Some(Msg::Recap(kind, Some(text))) = said.take(&mut s, msg) {
                say(&mut out, &json!({"event": "recap", "kind": format!("{kind:?}").to_lowercase(), "text": text}));
            }
        }
        let checked = Instant::now();
        if ping_deadline.is_some_and(|at| checked >= at) { break; }
        s.settle();
        if std::mem::take(&mut s.dirty) {
            if !watching && !s.home() {
                s.watch(false);
                watching = true;
            }
            said.tell(&s, &mut out);
        }
        match next.take() {
            Some(Msg::Request(None)) => break,
            Some(Msg::Request(Some(line))) if line.trim().is_empty() => {}
            Some(Msg::Request(Some(line))) => {
                match serde_json::from_str::<Request>(&line) {
                    Ok(r) if r.method == "quit" => {
                        say(&mut out, &Answer { id: r.id, result: true });
                        break;
                    }
                    // Opt in on the first ping. A phone that loses its network may never close stdin.
                    Ok(r) if project.is_some() && r.method == "ping" => {
                        ping_deadline = Some(Instant::now() + std::time::Duration::from_secs(45));
                        say(&mut out, &Answer { id: r.id, result: true });
                    }
                    Ok(r) if r.method == "turns" => {
                        let result: Vec<_> = s.before.iter().chain(s.live.values().map(|t| &**t)).collect();
                        say(&mut out, &Answer { id: r.id, result });
                    }
                    Ok(r) => {
                        s.dirty = true;
                        let result = if matches!(r.method.as_str(), "attach" | "reconnect") && !fresh {
                            Err(format!("{} needs serve --new", r.method))
                        } else if let Some(dir) = &project && r.method == "inbox-answer" {
                            inbox_answer(dir, &r.params)
                        } else { ask(&mut s, &r.method, &r.params) };
                        match result {
                            Ok(result) => say(&mut out, &Answer { id: r.id, result }),
                            Err(e) => say(&mut out, &json!({"id": r.id, "error": e})),
                        }
                    }
                    Err(e) => say(&mut out, &json!({"id": null, "error": format!("not a request: {e}")})),
                }
            }
            _ => next = match s.next_settle(checked).into_iter().chain(ping_deadline).min() {
                Some(at) => s.rx.recv_timeout(at.saturating_duration_since(Instant::now())).ok(),
                None => s.rx.recv().ok(),
            },
        }
    }
    // the agent keeps running, as when mallee's screen quits; tmux's client let go of as a client asks
    if let Some((stop, reader)) = inbox {
        drop(stop);
        let _ = reader.join();
    }
    s.unfollow();
    mallee_mux::tmux::let_go();
    Ok(())
}

fn inbox_answer(dir: &std::path::Path, p: &Value) -> Result<Value, String> {
    let field = |key: &str| p[key].as_str().map(str::to_owned).ok_or_else(|| format!("Missing {key}"));
    let n = p["n"].as_u64().ok_or("Choose a numbered option")?;
    crate::alone::run(&["inbox-answer".into(), dir.to_string_lossy().into_owned(), field("worktree")?,
        field("pane")?, field("prompt")?, n.to_string()]).map(Value::String)
}

fn read_answer(mut question: Asks, agent: &str, p: &Value) -> Result<(Asks, crate::asks::Reply), String> {
    use crate::asks::{Reply, describe};
    if !p["question"].is_object() { return Err("Echo the displayed question before answering.".into()); }
    let reply = Reply::read(p, &describe(&question, agent))?;
    if let Some(ticks) = p.get("ticked") {
        let ticks: Vec<bool> = serde_json::from_value(ticks.clone()).map_err(|_| "Invalid checkboxes")?;
        if !matches!(reply, Reply::Words(_)) || question.ticked.is_empty()
            || ticks.len() != question.ticked.len() || ticks.len() != question.options.len()
        {
            return Err("Check the question and its choices before writing in an answer.".into());
        }
        question.ticked = ticks;
    }
    Ok((question, reply))
}

fn ask(s: &mut Session, method: &str, p: &Value) -> Result<Value, String> {
    let text = |k: &str| p[k].as_str().filter(|t| !t.trim().is_empty());
    if matches!(method, "say" | "shared_say" | "answer" | "interrupt" | "mode" | "model") {
        s.target().check_input()?;
    }
    match method {
        "attach" => {
            let group = p["group"].as_u64().and_then(|g| u32::try_from(g).ok()).ok_or("attach needs a foreground process")?;
            s.attach_terminal(text("pane").ok_or("attach needs a terminal")?, group, text("id"))?;
        }
        "say" if p["prompt"] == true && s.state.asks.is_some() => return Err("Answer the pending question first".into()),
        "say" => s.say(text("text").ok_or("say: no text")?),
        "shared_say" => {
            let id = text("conv").ok_or("missing conversation")?;
            let agent = text("agent").ok_or("missing agent")?;
            let words = text("text").ok_or("empty shared prompt")?;
            let target = s.starting.as_ref().map_or(s.conv.as_ref(), |st| st.conv.as_ref());
            if !target.is_some_and(|c| c.id == id && c.agent == agent)
                || (s.starting.is_none() && (s.home() || s.agent != agent))
                || s.busy || s.state.asks.is_some() || s.state.sign_in || s.hand_next.is_some()
                || s.pending.is_some() || words.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
            {
                return Err("Check the original agent, conversation and pending permissions before sending".into());
            }
            s.say(words);
        }
        "interrupt" if s.withdraw_prompt() => return Ok(json!({"withdrawn": true})),
        "interrupt" => s.interrupt(),
        "mode" => s.take_mode(text("mode").ok_or("mode: no mode")?),
        "model" => s.switch_model(text("model").ok_or("model: no model")?, text("effort")),
        "hand" => s.hand(text("agent").ok_or("hand: no agent")?, text("model"), text("effort")),
        // the thread carried on by a new conversation (another agent, or the same), all of it or its first `keep` turns
        "fork" => s.fork(text("agent"), text("model"), text("effort"), p["keep"].as_u64().map(|n| n as usize)),
        "recap" => {
            if s.before.is_empty() && s.live.is_empty() {
                return Err("nothing to recap yet".into());
            }
            let text = recap::excerpt(&s.agent, s.before.iter().chain(s.live.values().map(|t| &**t)));
            s.recap_text(recap::Kind::Whole, text);
        }
        "state" => return Ok(state(s)),
        "threads" => {
            let heads = crate::session::heads(&s.root.to_string_lossy());
            let heads = heads.iter().map(|h| json!({"id": h.id, "agent": h.agent, "model": h.model, "cwd": h.cwd, "asked": h.asked, "said": h.said, "active": h.active, "turns": h.turns, "running": h.running})).collect();
            return Ok(Value::Array(heads));
        }
        "answer" => {
            let a = s.state.asks.clone().ok_or("The agent is no longer asking")?;
            let (expected, reply) = read_answer(a, &s.agent, p)?;
            s.reply(&expected, &reply)?;
        }
        "open" | "reconnect" => {
            let id = text("id").ok_or("open: no id")?;
            let root = s.root.to_string_lossy().into_owned();
            let c = crate::readers::list_all(std::slice::from_ref(&root)).into_iter().find(|c| c.id == id).ok_or_else(|| format!("open: no thread {id} here (threads lists them)"))?;
            let panes = Session::project_panes(&root, s.koala_project.as_deref());
            let h = crate::session::head(c, &panes);
            if method == "reconnect" {
                // Restoring a tab may only observe the exact existing agent. Never launch or hand off.
                let pane = text("pane").ok_or("reconnect: no pane")?;
                if !s.home() || s.starting.is_some() || h.agent != s.agent || h.pane != pane
                    || !panes.iter().any(|p| p.id == pane && p.parent.is_empty())
                    || !crate::mux::alive(pane)
                {
                    return Err("The saved agent is no longer available in that pane.".into());
                }
                if panes.iter().any(|p| p.id == pane && (p.followed_elsewhere() || p.watched)) {
                    return Err("This chat is open on another connection. Retry after it disconnects.".into());
                }
                s.retarget(h.pane.clone());
                s.found(h);
            } else {
                s.take_up(h, p["hand"].as_bool().unwrap_or(false));
            }
        }
        other => return Err(format!("no method {other}")),
    }
    Ok(json!(true))
}

/// The session as an interface shows it, besides its turns.
fn state(s: &Session) -> Value {
    let asks = s.state.asks.as_ref().filter(|a| !a.options.is_empty()).map(|a| crate::asks::describe(a, &s.agent));
    json!({
        "event": "state", "agent": s.agent, "model": s.model, "effort": s.effort, "pane": s.pane(), "mode": s.mode,
        "conv": s.conv.as_ref().map_or(String::new(), |c| c.id.clone()),
        "busy": s.busy, "stopping": s.stopping.is_some(), "interrupted": s.stopped.is_some(), "background": s.state.background,
        "starting": s.starting.is_some(), "recapping": s.recapping, "asks": asks, "sign_in": s.state.sign_in,
        "writing": s.state.live.writing, "doing": s.state.live.doing, "pending": s.pending,
    })
}

/// What was last told, so only what changed is told again.
#[derive(Default)]
struct Said {
    /// the conversation followed and what came before it, as told
    conv: String,
    before: Option<u64>,
    sent: bool,
    // Only the first value replaced per turn since the previous flush. A batch may undo an edit.
    previous: std::collections::BTreeMap<u64, Option<Box<Turn>>>,
    state: Value,
    note: String,
}

impl Said {
    fn take(&mut self, s: &mut Session, msg: Msg) -> Option<Msg> {
        s.take_with_changes(msg, |n, old| {
            self.previous.entry(n).or_insert_with(|| old.map(Box::new));
        })
    }

    fn tell(&mut self, s: &Session, out: &mut impl Write) {
        // another conversation, or what came before it changed (a handoff, one taken up, the earlier ones
        // read): `reset`, and all of it told afresh, so an interface never keeps another's turns
        let conv = s.conv.as_ref().map_or(String::new(), |c| c.id.clone());
        let before = (!s.before.is_empty()).then_some(s.before_revision);
        // The first snapshot can replace thousands of turns already visible in a read-only canvas.
        let initial = !self.sent && !conv.is_empty() && !s.live.is_empty();
        if initial || conv != self.conv || before != self.before || (self.sent && s.live.is_empty() && s.before.is_empty()) {
            if self.sent || initial {
                say(out, &json!({"event": "reset", "count": s.before.len() + s.live.len()}));
            }
            self.conv = conv;
            self.before = before;
            for t in &s.before {
                say(out, &TurnEvent { turn: t, before: Some(true) });
            }
            for t in s.live.values().map(|t| &**t) {
                say(out, &TurnEvent { turn: t, before: None });
            }
        } else {
            for (n, old) in &self.previous {
                if let Some(t) = s.live.get(n) && old.as_deref() != Some(t) {
                    say(out, &TurnEvent { turn: t, before: None });
                }
            }
        }
        self.previous.clear();
        self.sent = !s.live.is_empty() || !s.before.is_empty();
        let now = state(s);
        if now != self.state {
            say(out, &now);
            self.state = now;
        }
        if s.note != self.note {
            say(out, &json!({"event": "note", "text": s.note}));
            self.note = s.note.clone();
        }
    }
}

fn say(out: &mut impl Write, v: &impl serde::Serialize) {
    let _ = serde_json::to_writer(&mut *out, v);
    let _ = writeln!(out);
    let _ = out.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn serve_requires_the_displayed_question_even_for_a_single_choice() {
        let a = Asks { text: "Allow?".into(), options: vec!["Allow".into(), "Deny".into()], ..Default::default() };
        for p in [json!({"n":[1]}), json!({"text":"yes"}), json!({"n":[1],"question":null})] {
            assert!(read_answer(a.clone(), "claude", &p).is_err(), "{p}");
        }
        let p = json!({"n":[2], "question":crate::asks::describe(&a, "claude")});
        assert_eq!(read_answer(a, "claude", &p).unwrap().1, crate::asks::Reply::Choices(vec![2]));
    }

    #[test]
    fn a_write_in_includes_the_final_checkboxes_only_for_the_echoed_question() {
        let a = Asks { options: vec!["Core".into(), "Bench".into(), "Type something".into()],
            ticked: vec![true, false, false], ..Default::default() };
        let q = crate::asks::describe(&a, "claude");
        let mut p = json!({"question": q, "ticked": [false, true, false], "text": "Also test SSH"});
        let (expected, reply) = read_answer(a.clone(), "claude", &p).unwrap();
        assert_eq!(expected.ticked, [false, true, false]);
        assert_eq!(reply, crate::asks::Reply::Words("Also test SSH".into()));
        p["question"]["options"][0] = json!("Changed");
        assert!(read_answer(a.clone(), "claude", &p).is_err());
        assert!(read_answer(a.clone(), "claude", &json!({"text":"Other", "ticked":[false,true,false]})).is_err());
        assert!(read_answer(a, "claude", &json!({"question":q, "text":"Other", "ticked":[true]})).is_err());
    }

    #[test]
    fn stop_can_take_back_a_prompt_while_the_handoff_is_still_being_prepared() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "codex".into(), Default::default(), tx, rx);
        s.handed = format!("context{}first draft", crate::handoff::SAID);
        s.pending = Some("first draft".into());
        s.recapping = true;
        s.starting = Some(crate::session::Starting {
            agent: "codex".into(), model: String::new(), effort: String::new(), words: Some(s.handed.clone()),
            replaces: None, conv: None,
        });
        assert_eq!(ask(&mut s, "interrupt", &Value::Null).unwrap()["withdrawn"], true);
        assert!(s.starting.as_ref().unwrap().words.is_none());
        assert!(s.pending.is_none() && s.first.is_none() && s.stopping.is_none());
        ask(&mut s, "say", &json!({"text":"edited"})).unwrap();
        assert_eq!(s.starting.as_ref().unwrap().words, Some(format!("context{}edited", crate::handoff::SAID)));
        s.first = s.starting.take().unwrap().words;
        assert_eq!(ask(&mut s, "interrupt", &Value::Null).unwrap()["withdrawn"], true);
        s.take(Msg::Recapped);
        s.see(Default::default());
        assert!(s.first.is_none() && s.pending.is_none() && !s.busy);
    }

    #[test]
    fn a_shared_prompt_never_falls_through_to_a_new_or_different_chat() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        let p = json!({"conv":"wanted","agent":"claude","text":"question"});
        assert!(ask(&mut s, "shared_say", &p).is_err());
        s.conv = Some(crate::readers::Conversation { id: "other".into(), agent: "claude", ..Default::default() });
        assert!(ask(&mut s, "shared_say", &p).is_err());
        assert!(s.pending.is_none());
        s.starting = Some(crate::session::Starting {
            agent: "claude".into(), model: String::new(), effort: String::new(), words: None, replaces: None,
            conv: Some(crate::readers::Conversation { id: "wanted".into(), agent: "claude", ..Default::default() }),
        });
        s.state.sign_in = true;
        assert!(ask(&mut s, "shared_say", &p).is_err());
        s.state.sign_in = false;
        assert!(ask(&mut s, "shared_say", &p).is_ok());
        assert_eq!(s.starting.as_ref().unwrap().words.as_deref(), Some("question"));
        assert!(ask(&mut s, "shared_say", &p).is_err());
    }

    #[test]
    fn existing_history_arrives_as_one_counted_batch_even_when_the_id_arrives_first() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "codex".into(), Default::default(), tx, rx);
        s.conv = Some(crate::readers::Conversation { id: "restored".into(), ..Default::default() });
        let mut said = Said::default();
        said.tell(&s, &mut Vec::new());
        said.take(&mut s, Msg::Turns(0, (1..=3).map(|n| Turn { n, ..Default::default() }).collect()));
        let mut out = Vec::new();
        said.tell(&s, &mut out);
        let rows: Vec<Value> = out.as_slice().lines().map(|line| serde_json::from_str(&line.unwrap()).unwrap()).collect();
        assert_eq!(rows[0], json!({"event":"reset","count":3}));
        for (i, row) in rows[1..4].iter().enumerate() { assert_eq!(row["turn"]["n"], i + 1); }
    }

    #[test]
    fn only_what_changed_is_told_again() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        let mut said = Said::default();
        let told = |said: &mut Said, s: &Session| {
            let mut out = Vec::new();
            said.tell(s, &mut out);
            String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str::<Value>(l).unwrap()["event"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(told(&mut said, &s), ["state"]);
        assert!(told(&mut said, &s).is_empty());
        let turn = |text: &str| Turn { n: 1, kind: "said".into(), text: text.into(), ..Default::default() };
        said.take(&mut s, Msg::Turns(0, vec![turn("hi")]));
        s.note = "starting".into();
        assert_eq!(told(&mut said, &s), ["turn", "note"]);
        said.take(&mut s, Msg::Turns(0, vec![turn("hi"), turn("oh"), turn("hi")]));
        said.take(&mut s, Msg::Turns(7, vec![turn("stale")]));
        assert!(told(&mut said, &s).is_empty());
        said.take(&mut s, Msg::Turns(0, vec![turn("OH")]));
        assert_eq!(told(&mut said, &s), ["turn"]);
        // another conversation taken up, with what came before it: forgotten, and told afresh
        said.take(&mut s, Msg::Before(0, vec![Turn { n: 1, kind: "asked".into(), ..Default::default() }, turn("carried")]));
        assert_eq!(told(&mut said, &s), ["reset", "turn", "turn", "turn"]);
        assert!(told(&mut said, &s).is_empty());
        s.edit_before()[1].text = "updated".into();
        assert_eq!(told(&mut said, &s), ["reset", "turn", "turn", "turn"]);
        s.before.clear();
        s.live.clear();
        assert_eq!(told(&mut said, &s), ["reset"]);
        assert!(told(&mut said, &s).is_empty());
    }

    #[test]
    fn changes_in_a_batch_are_sent_once_in_turn_order() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "codex".into(), Default::default(), tx, rx);
        let mut said = Said::default();
        let turn = |n, text: &str| Turn { n, text: text.into(), ..Default::default() };
        said.take(&mut s, Msg::Turns(0, vec![turn(2, "second"), turn(1, "first")]));
        said.take(&mut s, Msg::Turns(0, vec![turn(2, "edited")]));
        let mut out = Vec::new();
        said.tell(&s, &mut out);
        let events: Vec<Value> = out.lines().map(|l| serde_json::from_str(&l.unwrap()).unwrap()).collect();
        assert_eq!(events.len(), 3);
        assert_eq!(events[0]["turn"]["text"], "first");
        assert_eq!(events[1]["turn"]["text"], "edited");
        assert_eq!(events[2]["event"], "state");
        assert!(said.previous.is_empty());
    }
}
