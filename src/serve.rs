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

use std::io::{self, BufRead, Write};
use std::os::fd::AsFd;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::types::{Asks, Turn};
use crate::{Msg, Open, Session, agents, home::Home, koala, mux, recap};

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

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Refusal {
    Gone,
    Occupied,
    Changed,
    PlanChanged,
    ReviewChanged,
    Unsupported(String),
    /// Nothing was typed: it passes by itself, and a message may wait for it.
    Busy(String),
    /// Nothing was typed: it was stopped, and what waited waits until a person sends something.
    Held(String),
    /// Nothing was typed: words stand in the agent's own box, or its own screen is open. Those are the person's.
    Draft(String),
    OwnScreen(String),
    /// No key went: one that went for this question before may still be read.
    Answered(String),
    /// Nobody knows whether it was done.
    Maybe(String),
    /// No key went: another message had just begun a turn.
    AnotherTurn(String),
    /// Nothing was typed: it was gone on from there already, or something newer was said to it.
    WentOn,
    /// A switch of the model that wasn't made, nothing changed: its code, and why.
    NotSwitched(&'static str, String),
    /// Anything else. Words that were being sent can stand in the agent's box.
    Message(String),
}

/// A model the list or the person's rules refuse.
pub(crate) fn not_offered(no: crate::models::No) -> Refusal {
    use crate::models::No;
    let code = match no { No::Rule(_) => "rule", No::NotOffered(_) => "not_offered", No::Limit(..) => "limit" };
    Refusal::NotSwitched(code, no.to_string())
}

/// A switch that was refused, as every other call says it.
pub(crate) fn not_switched(why: crate::session::NotSwitched) -> Refusal {
    use crate::session::NotSwitched::*;
    let said = why.to_string();
    match why {
        Busy(_) => Refusal::Busy(said),
        Asks(_) => Refusal::NotSwitched("asks", said),
        Draft(_) => Refusal::Draft(said),
        OwnScreen(_) => Refusal::OwnScreen(said),
        Unsupported(_) if said == crate::switching::CUT => Refusal::NotSwitched("cut", said),
        Unsupported(_) => Refusal::Unsupported(said),
        Maybe(_) => Refusal::Maybe(said),
        Gone(_) => Refusal::NotSwitched("gone", said),
        NotOffered(no) => not_offered(no),
        Failed(_) => Refusal::NotSwitched("failed", said),
    }
}

#[test]
fn a_switch_that_was_refused_has_a_code() {
    use crate::session::NotSwitched::*;
    // (a page takes an error without one for something that may have gone)
    for (why, code) in [(Busy("x".into()), "busy"), (Asks("x".into()), "asks"), (Draft("x".into()), "draft"), (OwnScreen("x".into()), "own_screen"),
        (Unsupported("x".into()), "unsupported"), (Gone("x".into()), "gone"), (Maybe("x".into()), "maybe"), (Failed("x".into()), "failed")] {
        let reply = not_switched(why).reply(Value::Null);
        assert_eq!((reply["code"].as_str(), reply["error"].as_str()), (Some(code), Some("x")));
    }
}

pub(crate) const WENT_ON: &str = "Someone went on from there already, or wrote something since. Nothing was sent.";

impl<T: Into<String>> From<T> for Refusal {
    fn from(message: T) -> Self { Self::Message(message.into()) }
}

impl Refusal {
    /// Its words alone.
    pub(crate) fn said(self) -> String { self.reply(Value::Null)["error"].as_str().unwrap_or_default().into() }

    pub(crate) fn reply(self, id: Value) -> Value {
        match self {
            Self::Gone => json!({"id": id, "code": "gone", "error": "The saved agent is no longer available in that pane."}),
            Self::Occupied => json!({"id": id, "code": "occupied", "error": "This chat is open on another connection. Retry after it disconnects."}),
            Self::Changed => json!({"id": id, "code": "changed", "error": "The question changed or closed. Nothing was sent."}),
            Self::PlanChanged => json!({"id": id, "code": "changed", "error": crate::plan::CHANGED}),
            Self::ReviewChanged => json!({"id": id, "code": "changed", "error": "The review changed. Look at it again first. Nothing was sent."}),
            Self::Unsupported(error) => json!({"id": id, "code": "unsupported", "error": error}),
            Self::Busy(error) => json!({"id": id, "code": "busy", "error": error}),
            Self::Held(error) => json!({"id": id, "code": "held", "error": error}),
            Self::Draft(error) => json!({"id": id, "code": "draft", "error": error}),
            Self::OwnScreen(error) => json!({"id": id, "code": "own_screen", "error": error}),
            Self::Answered(error) => json!({"id": id, "code": "answered", "error": error}),
            Self::Maybe(error) => json!({"id": id, "code": "maybe", "error": error}),
            Self::AnotherTurn(error) => json!({"id": id, "code": "another_turn", "error": error}),
            Self::WentOn => json!({"id": id, "code": "went_on", "error": WENT_ON}),
            Self::NotSwitched(code, error) => json!({"id": id, "code": code, "error": error}),
            Self::Message(error) => json!({"id": id, "error": error}),
        }
    }
}

#[derive(serde::Serialize)]
#[serde(tag = "event", rename = "turn")]
struct TurnEvent<'a> {
    turn: &'a Turn,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<bool>,
}

/// A turn as a phone shows it: of a word about a plan, what the person said.
fn told<'a>(s: &Session, t: &'a Turn) -> std::borrow::Cow<'a, Turn> {
    use std::borrow::Cow;
    let text = crate::plan::shown(&t.text);
    if !s.phone() || t.kind != "asked" || text == t.text { return Cow::Borrowed(t); }
    Cow::Owned(Turn { text: text.into_owned(), ..t.clone() })
}

// The writer owns a separate fd, never the global stdout lock (which Rust flushes on exit).
// The session can prepare one line while the last is writing. Waiting for space or the final
// flush must never extend the heartbeat deadline, even if SSH leaves the pipe open forever.
struct Output {
    line: Vec<u8>,
    send: mpsc::SyncSender<Vec<u8>>,
    ready: mpsc::Receiver<Vec<u8>>,
    timeout: Option<Duration>,
    deadline: Option<Instant>,
}

impl Output {
    fn new(mut sink: impl Write + Send + 'static, s: &Session, heartbeat: Duration) -> Self {
        let session = s.tx.clone();
        let timeout = s.koala_project.as_ref().map(|_| heartbeat);
        let (send, lines) = mpsc::sync_channel::<Vec<u8>>(1);
        let (done, ready) = mpsc::sync_channel(1);
        done.send(Vec::new()).unwrap();
        thread::spawn(move || {
            for mut line in lines {
                if sink.write_all(&line).and_then(|()| sink.flush()).is_err() {
                    let _ = session.send(Msg::Request(None));
                    break;
                }
                line.clear();
                if done.send(line).is_err() { break; }
            }
        });
        Self { line: Vec::new(), send, ready, timeout, deadline: None }
    }

    fn completed(&self) -> io::Result<Vec<u8>> {
        let Some(timeout) = self.timeout else {
            return self.ready.recv().map_err(|_| io::ErrorKind::BrokenPipe.into());
        };
        let wait = match self.deadline {
            Some(at) => at.checked_duration_since(Instant::now()).ok_or(io::ErrorKind::TimedOut)?,
            None => timeout,
        };
        self.ready.recv_timeout(wait).map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => io::ErrorKind::TimedOut.into(),
            mpsc::RecvTimeoutError::Disconnected => io::ErrorKind::BrokenPipe.into(),
        })
    }
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.line.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let spare = self.completed()?;
        self.send.send(std::mem::replace(&mut self.line, spare)).map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

pub fn run(args: &[String]) -> Result<(), String> {
    run_with_project(args, None)
}

pub fn run_with_project(args: &[String], project: Option<std::path::PathBuf>) -> Result<(), String> {
    crate::mux::missing()?;
    let sessions = project.is_some() && args.iter().any(|a| a == "--sessions");
    let machines = if project.is_some() && !sessions {
        mallee_machines::Store::mallee().all().unwrap_or_default().into_iter().filter(|m| m.name != "local").map(|m| m.name).collect()
    } else { Vec::new() };
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let open = Open { agent: flag("--agent"), model: flag("--model"), effort: flag("--effort"), new: sessions || args.iter().any(|a| a == "--new") };
    let fresh = open.new;
    let stdout = std::io::stdout().as_fd().try_clone_to_owned().map_err(|e| e.to_string())?;
    crate::mux::go_beside();
    let mut s = Session::open_with_pickers(open, false, project.clone())?;
    if sessions {
        s.phone_home();
        let tx = s.tx.clone();
        thread::spawn(move || {
            agents::discover(|list| { let _ = tx.send(Msg::Agents(list)); });
            // (a model that is new or gone, and what is left: looked at each minute, said when it reads otherwise)
            loop {
                thread::sleep(Duration::from_secs(60));
                if tx.send(Msg::Agents(agents::all())).is_err() { return; }
            }
        });
    } else if s.phone_lease.is_none() { let _ = crate::hooks::ensure(); }
    let tx = s.tx.clone();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(Msg::Request(Some(line))).is_err() {
                return;
            }
        }
        let _ = tx.send(Msg::Request(None));
    });
    let out = Output::new(std::fs::File::from(stdout), &s, Duration::from_secs(45));
    let mut home = project.as_ref().filter(|_| sessions).map(|dir| Home::new(dir.clone()));
    let key = if sessions { only_mallee(args.iter().any(|a| a == "--phone")) } else { None };
    if let Some(home) = &mut home {
        home.web = args.iter().any(|a| a == "--web") && ["SSH_CONNECTION", "SSH_ORIGINAL_COMMAND"].iter().all(|k| std::env::var_os(k).is_none());
        home.peer_models = args == ["--sessions", "--peer-models"];
        home.new_layout = home.web && crate::web::current_layout()["new_layout"] == true;
        s.new_layout_web = home.new_layout;
    }
    let hello = project.as_ref().map(|_| if let Some(home) = &home { with_home(sessions_greeting(key), &home.host) }
        else { greeting(machines, crate::alone::projects(&crate::config_file("projects"))) });
    let inbox = project.map(|dir| {
        let tx = s.tx.clone();
        let root = s.root.to_string_lossy().into_owned();
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let reader = thread::spawn(move || {
            let wait = |d| matches!(stopped.recv_timeout(d), Err(std::sync::mpsc::RecvTimeoutError::Timeout));
            if sessions {
                let mut last = String::new();
                loop {
                    let now = koala::snapshot(&root).to_string();
                    if now != last {
                        if tx.send(Msg::Snapshot(now.clone())).is_err() { break; }
                        last = now;
                    }
                    if !wait(Duration::from_secs(2)) { break; }
                }
            } else if let Err(e) = crate::alone::snapshots(&dir.to_string_lossy(), |line| tx.send(Msg::Snapshot(line.into())).is_ok(), wait) {
                let _ = tx.send(Msg::Failed(e));
            }
        });
        (stop, reader)
    });
    let result = stream(&mut s, out, hello, fresh, home);
    // the agent keeps running, as when mallee's screen quits; tmux's client let go of as a client asks
    s.unfollow();
    if s.phone_lease.take().is_none() { mux::release(&s.pane()); }
    if let Some((stop, reader)) = inbox {
        drop(stop);
        let _ = reader.join();
    }
    mallee_mux::tmux::let_go();
    match result {
        Err(e) if !matches!(e.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::TimedOut) => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// What the phone asks sshd to run, up to its folder in base64 (`command` in `ios/Mallee/Machine.swift`; a test on
/// each side holds the text). The folder is under the home in the first, as given in the second.
const ASKED: [&str; 2] = [
    r#"exec sh -c 'export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; dir=$(printf %s "$1" | base64 -d) || exit 1; cd -- "$HOME$dir" || exit 1; exec mallee connect --koala --sessions' mallee "#,
    r#"exec sh -c 'export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; dir=$(printf %s "$1" | base64 -d) || exit 1; cd -- "$dir" || exit 1; exec mallee connect --koala --sessions' mallee "#,
];

/// The folder in what a phone asked for, or nothing when it is any other command.
fn asked_folder(asked: &str, home: &str) -> Option<std::path::PathBuf> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let (under, dir) = ASKED.iter().enumerate().find_map(|(i, start)| Some((i == 0, asked.strip_prefix(start)?)))?;
    let dir = String::from_utf8(STANDARD.decode(dir).ok()?).ok()?;
    if dir.contains(char::is_control) || under && (home.is_empty() || !dir.starts_with('/')) { return None; }
    Some(if under { format!("{home}{dir}") } else { dir }.into())
}

/// `--phone`, in the line of the phone's key (`command="… mallee connect --phone"`): sshd runs that
/// whatever is asked, and hands over what was asked as text. It is never run. Only the folder is read from it, and
/// anything but the phone's own request is refused.
pub fn enter_asked() -> Result<(), String> {
    let asked = std::env::var("SSH_ORIGINAL_COMMAND").unwrap_or_default();
    let dir = asked_folder(&asked, &std::env::var("HOME").unwrap_or_default()).ok_or("This key can only run mallee.")?;
    // the phone knows a missing folder by `cd:`
    std::env::set_current_dir(dir).map_err(|e| format!("cd: {e}"))
}

/// Whether the key the phone came with can run only mallee. Said only where it is known: the key is open when sshd itself
/// started this for what was asked. Not when its line or a wrapper chose the command, nor over Tailscale SSH, which
/// starts it from tailscaled and never reads authorized_keys.
fn only_mallee(phone: bool) -> Option<bool> {
    if phone { return Some(true); }
    if std::env::var_os("SSH_ORIGINAL_COMMAND").is_some() || std::env::var_os("SSH_CONNECTION").is_none() { return None; }
    let parent = std::os::unix::process::parent_id().to_string();
    let out = std::process::Command::new("ps").args(["-o", "comm=", "-p", &parent]).stdin(std::process::Stdio::null()).output().ok()?;
    by_sshd(&String::from_utf8_lossy(&out.stdout)).then_some(false)
}

/// `sshd`, or `sshd-session` since OpenSSH 9.8; a Mac gives the path or the title: `sshd-session: jo@notty`.
fn by_sshd(parent: &str) -> bool {
    let name = parent.split_whitespace().next().unwrap_or_default().trim_end_matches(':');
    matches!(name.rsplit('/').next(), Some("sshd" | "sshd-session"))
}

fn sessions_greeting(only_mallee: Option<bool>) -> Value {
    let mut hello = json!({"connect": crate::alone::CONNECT, "koala": 1, "sessions": true});
    if let Some(only) = only_mallee { hello["only_mallee"] = json!(only); }
    hello
}

/// A phone that sees `home` may send `watch`, and gets the list of every thread instead of koala's alone.
fn with_home(mut hello: Value, host: &str) -> Value {
    hello["home"] = json!(1);
    hello["host"] = json!(host);
    hello["version"] = json!(env!("CARGO_PKG_VERSION"));
    hello
}

fn greeting(machines: Vec<String>, projects: Vec<String>) -> Value {
    json!({"connect": crate::alone::CONNECT, "koala": 1, "machines": machines, "projects": projects})
}

fn opened(s: &Session) -> Value {
    json!({"event": "opened", "root": s.root, "branch": s.branch, "agent": s.agent, "model": s.model, "pane": s.pane()})
}

fn stream(s: &mut Session, mut out: Output, hello: Option<Value>, fresh: bool, mut home: Option<Home>) -> io::Result<()> {
    let mut said = Said::default();
    if let Some(hello) = hello { say(&mut out, &hello)?; }
    say(&mut out, &opened(s))?;
    let mut agents_told = Value::Null;
    let mut watching = false;
    let mut next = None;
    'session: loop {
        // Drain a batch up to the next request. Its answer must include all earlier events.
        while let Some(msg) = next.take().or_else(|| s.rx.try_recv().ok()) {
            if out.deadline.is_some_and(|at| Instant::now() >= at) { break 'session; }
            if let Msg::Snapshot(line) = msg {
                writeln!(out, "{line}")?;
                out.flush()?;
                continue;
            }
            if let Msg::Home(news) = msg {
                if let Some(home) = &mut home { home.news(s, news); }
                continue;
            }
            if s.sessions && let Msg::Agents(list) = &msg {
                let host = home.as_ref().map_or("this computer", |h| h.host.as_str());
                // (a phone chooses among whole names, and shows no rules)
                let mut told = if home.as_ref().is_some_and(|h| h.web) { catalog_agents(list, host, &s.recent) } else { told_agents(list, host) };
                // (a phone reads no `usable`, and would offer it)
                if home.as_ref().is_some_and(|h| h.web) { with_gone(&mut told, &agents_told); }
                if told != agents_told {
                    say(&mut out, &json!({"event":"agents", "agents":told}))?;
                    agents_told = told;
                }
            }
            if matches!(msg, Msg::Request(_)) {
                next = Some(msg);
                break;
            }
            let failure = match &msg {
                Msg::Started(Err(e)) if s.sessions || s.starting.as_ref().is_some_and(|st| st.words.is_some() || st.conv.is_some()) => Some(e),
                Msg::SendFailed(at, e) | Msg::HandedOn(at, Err(e)) if *at == s.target().epoch => Some(e),
                _ => None,
            };
            if let Some(e) = failure {
                let disconnected = e == crate::session::CODEX_LOCKED || (s.home() && matches!(msg, Msg::Started(_)));
                say(&mut out, &json!({"event": "send_failed", "error": e, "disconnected": disconnected}))?;
            }
            // up, but not put in the old one's place, which was spoken to meanwhile: the words did not go
            let (words, pane) = (matches!(msg, Msg::Started(Ok(_))) && s.starting.as_ref().is_some_and(|st| st.words.is_some()), s.pane());
            let took = said.take(s, msg);
            if words && s.starting.is_none() && s.pane() == pane { say(&mut out, &json!({"event": "send_failed", "error": s.note, "disconnected": false}))?; }
            if let Some(Msg::Recap(kind, Some(text))) = took {
                say(&mut out, &json!({"event": "recap", "kind": format!("{kind:?}").to_lowercase(), "text": text}))?;
            }
        }
        if let Some(home) = &mut home {
            let (lines, afresh) = home.tick(s);
            for line in lines { say(&mut out, &line)?; }
            if afresh { said = Said { sent: true, ..Default::default() }; }
            if let Some(list) = home.changed() { say(&mut out, &list)?; }
        }
        // another machine's thread is the open one: this session has nothing to tell
        let elsewhere = home.as_ref().is_some_and(|h| h.phone.far.is_some());
        let checked = Instant::now();
        if out.deadline.is_some_and(|at| checked >= at) { break; }
        s.settle();
        if !elsewhere && s.rests().is_some_and(|at| at <= checked) { s.dirty = true; }
        if !elsewhere && std::mem::take(&mut s.dirty) {
            if !watching && !s.home() {
                s.watch(false);
                watching = true;
            }
            said.web = home.as_ref().is_some_and(|h| h.web);
            said.tell(s, &mut out)?;
        }
        match next.take() {
            Some(Msg::Request(None)) => break,
            Some(Msg::Request(Some(line))) if line.trim().is_empty() => {}
            Some(Msg::Request(Some(line))) => {
                match serde_json::from_str::<Request>(&line) {
                    Ok(r) if r.method == "quit" => {
                        say(&mut out, &Answer { id: r.id, result: true })?;
                        break;
                    }
                    // Opt in on the first ping. A phone that loses its network may never close stdin.
                    Ok(r) if let Some(timeout) = out.timeout && r.method == "ping" => {
                        out.deadline = Some(Instant::now() + timeout);
                        say(&mut out, &Answer { id: r.id, result: true })?;
                    }
                    Ok(r) if r.method == "turns" && !elsewhere => {
                        let result: Vec<_> = s.before.iter().chain(s.live.values().map(|t| &**t)).collect();
                        say(&mut out, &Answer { id: r.id, result })?;
                    }
                    Ok(r) => {
                        s.dirty = true;
                        let result = if let Some(home) = &mut home {
                            match home.request(s, &r.method, &r.params, &r.id) {
                                Some(result) => result,
                                None => continue, // answered in its time, by `tick`
                            }
                        } else if s.sessions {
                            session_request(s, &r.method, &r.params)
                        } else if matches!(r.method.as_str(), "attach" | "reconnect") && !fresh {
                            Err(format!("{} needs serve --new", r.method).into())
                        } else if let Some(dir) = &s.koala_project && r.method == "inbox-answer" {
                            inbox_answer(dir, &r.params).map_err(Refusal::from)
                        } else { ask(s, &r.method, &r.params) };
                        match result {
                            Ok(result) => say(&mut out, &Answer { id: r.id, result })?,
                            Err(e) => say(&mut out, &e.reply(r.id))?,
                        }
                    }
                    Err(e) => say(&mut out, &json!({"id": null, "error": format!("not a request: {e}")}))?,
                }
            }
            _ => next = match s.next_settle(checked).into_iter().chain(out.deadline).chain(s.rests().filter(|_| !elsewhere)).min() {
                Some(at) => s.rx.recv_timeout(at.saturating_duration_since(Instant::now())).ok(),
                None => s.rx.recv().ok(),
            },
        }
    }
    out.completed()?;
    Ok(())
}

pub(crate) fn session_request(s: &mut Session, method: &str, p: &Value) -> Result<Value, Refusal> {
    if method == "state" { return Ok(state(s)); }
    if s.starting.is_some() { return Err("Wait for the new koala to start.".into()); }
    let target = || serde_json::from_value::<koala::Target>(p["target"].clone()).map_err(|_| Refusal::Gone);
    match method {
        "home" => s.phone_home(),
        "select" => {
            let target = target()?;
            let root = s.root.to_string_lossy();
            let mut pane = mux::panes(&root).into_iter().find(|p| p.id == target.pane && koala::main_agent(p) && koala::Target::of(p) == target).ok_or(Refusal::Gone)?;
            if koala::Target::selected(s).as_ref() == Some(&target) { return Ok(json!(true)); }
            let lease = mux::pane_lock(&pane.id, "phone")?.ok_or(Refusal::Occupied)?;
            pane.follower = mux::tagged(&pane.id, "follower");
            if pane.followed_elsewhere() && !koala::desktops().contains_key(&pane.follower) {
                return Err(Refusal::Occupied);
            }
            s.phone_home();
            s.agent = pane.agent;
            s.model = pane.model;
            s.effort = pane.effort;
            s.phone_lease = Some(lease);
            s.target.lock().unwrap().observing = Some((pane.pid, target.conv));
            s.retarget(pane.id);
        }
        "new" => {
            let choice = choice(&s.agents, p)?;
            let _ = crate::hooks::ensure();
            s.phone_home();
            (s.agent, s.model, s.effort) = choice;
            s.start(None);
        }
        "say" | "interrupt" | "answer" => {
            if s.phone_lease.is_none() || koala::Target::selected(s) != Some(target()?) { return Err(Refusal::Gone); }
            return ask(s, method, p);
        }
        _ => return Err(format!("no koala method {method}").into()),
    }
    Ok(json!(true))
}

/// The agents as the browser's `agents` event tells them: enriched with `models::catalog`
/// (per agent `usable`, `why`, `until`, `switches`, `more`; per model `rule`, `usable`, `why`,
/// `until`, `efforts`), keeping `AgentInfo`'s existing fields and `missing` for uninstalled ones.
pub(crate) fn catalog_agents(agents: &[agents::AgentInfo], machine: &str, recent: &[(String, String)]) -> Value {
    let rules = crate::models::load();
    let mut entries = crate::models::catalog_with(agents, recent, &rules);
    crate::models::mark_limits(&mut entries);
    let mut told = json!(entries);
    if let Ok(rules) = rules { say_defaults(&mut told, agents, &rules); }
    say_missing(&mut told, machine);
    told
}

/// Report only what an unnamed start resolves to or the agent marked as its
/// own default. Discovery can supply the list after AgentInfo was created.
pub(crate) fn say_defaults(told: &mut Value, agents: &[agents::AgentInfo], rules: &[crate::models::Rule]) {
    let last = crate::session::last_chosen();
    for (row, a) in told.as_array_mut().into_iter().flatten().zip(agents) {
        if !a.installed || row["usable"] == false { continue; }
        let previous = last.as_ref().filter(|(name, _)| name == &a.name).map(|(_, m)| m.as_str());
        let Ok(start) = crate::models::may_start_person_in(rules, &a.name, "", "", &a.models, previous) else { continue };
        let mut candidates = a.models.iter().filter(|m| {
            if !start.model.is_empty() { m.id == start.model }
            else { m.default || m.id == a.model }
        });
        let Some(m) = candidates.next() else { continue };
        if candidates.next().is_some() || m.id.is_empty() || m.id == "default" { continue; }
        let (model, effort) = (a.name == "agy").then(|| agents::split_agy_effort(&m.id)).flatten()
            .unwrap_or((&m.id, &m.effort));
        if !effort.is_empty() && !a.efforts.iter().any(|e| e == effort) { continue; }
        if crate::models::may_start_person_in(rules, &a.name, model, effort, &a.models, None).is_err() { continue; }
        row["default_model"] = json!(model);
        if !effort.is_empty() { row["default_effort"] = json!(effort); }
    }
}

/// A model its agent listed the last time and doesn't now is told once more, as one that can't be taken. An agent that
/// lists none couldn't be asked.
fn with_gone(told: &mut Value, before: &Value) {
    for a in told.as_array_mut().into_iter().flatten() {
        let name = a["name"].as_str().unwrap_or("").to_string();
        let Some(was) = before.as_array().and_then(|all| all.iter().find(|w| w["name"] == name.as_str())) else { continue };
        let Some(now) = a["models"].as_array_mut().filter(|m| !m.is_empty()) else { continue };
        let why = format!("no longer listed by {name}");
        for m in was["models"].as_array().into_iter().flatten() {
            if m["why"] == why.as_str() || now.iter().any(|n| n["id"] == m["id"]) { continue; }
            let mut gone = m.clone();
            (gone["usable"], gone["why"]) = (json!(false), json!(why));
            now.push(gone);
        }
    }
}

/// The agents as a phone is told them: one that isn't there says so, and where.
pub(crate) fn told_agents(agents: &[agents::AgentInfo], machine: &str) -> Value {
    let mut told = json!(agents);
    say_missing(&mut told, machine);
    told
}

/// By the name the phone's own host has for that machine, whatever it calls itself.
pub(crate) fn say_missing(agents: &mut Value, machine: &str) {
    for a in agents.as_array_mut().into_iter().flatten().filter(|a| a["installed"] == false) {
        a["missing"] = json!(format!("Not installed on {machine}"));
    }
}

/// Whether an agent's own command does all it does without a screen only its terminal shows: a list to pick from, a page
/// to read, something copied there. Not opencode's undo: it puts the words in its own box, and nothing is typed over those.
fn without_a_screen(agent: &str, command: &str) -> bool {
    match command {
        "compact" | "clear" | "new" | "init" | "reload" => true,
        // codex's review asks first what to review
        "context" | "review" => agent == "claude",
        _ => false,
    }
}

/// A command of an agent's, or a skill. Without `text` it needs a screen that only the agent's terminal shows.
struct Offered { name: String, about: String, text: Option<String>, own: bool }

/// The agent's own, then the skills it finds in `folder`.
fn offered(agent: &str, folder: &std::path::Path) -> Vec<Offered> {
    use crate::slash;
    let own = slash::builtins(agent);
    let mut all: Vec<_> = own.iter().map(|(name, about)| Offered { name: name.to_string(), about: koala::short(about), text: without_a_screen(agent, name).then(|| format!("/{name}")), own: true }).collect();
    all.extend(slash::skills(agent, folder).into_iter().filter(|s| !own.iter().any(|(name, _)| *name == s.name))
        .map(|s| Offered { about: koala::short(&s.about), text: Some(slash::call_skill(agent, &s.name, "")), name: s.name, own: false }));
    all
}

/// The commands of one agent for the page's `/`. Taken, their `text` only comes into the box, and is sent as any words are.
/// So what `say` refuses there as mallee's own isn't one of them, and nothing here ends or clears a conversation. What
/// changes what the agent may do, or takes something back, has no `text`. No `commands`: they can't be listed.
pub(crate) fn commands(agent: &str, folder: &std::path::Path) -> Value {
    use crate::slash;
    if slash::builtins(agent).is_empty() { return json!({"agent": agent}); }
    // (a skill by the name of one of these would be the agent's command)
    let theirs: Vec<String> = slash::native(agent).iter().flat_map(|(_, names)| names.split(' ')).map(|name| format!("/{name}")).collect();
    let plain = |name: &str| name.len() <= 64 && name.chars().all(|c| c.is_alphanumeric() || "-_.:".contains(c));
    let rows: Vec<Value> = offered(agent, folder).into_iter().filter(|c| {
        let typed = c.text.clone().unwrap_or_else(|| format!("/{}", c.name));
        plain(&c.name) && !slash::of_mallee(&typed) && (c.own || !theirs.contains(&typed))
    }).take(500).map(|c| {
        let about: String = c.about.chars().filter(|c| !crate::names::misleads(*c)).collect();
        let mut row = json!({"name": c.name, "about": about, "kind": if c.own { "own" } else { "skill" }});
        if let Some(text) = c.text { row["text"] = json!(text); }
        row
    }).collect();
    json!({"agent": agent, "commands": rows})
}

/// Every agent a thread in `folder` can go on with, each with its commands and what to type for one: its own, then the
/// skills it finds there. agy's and grok's can't be listed: they have no `commands`.
pub(crate) fn composer(agents: &[agents::AgentInfo], machine: &str, folder: &std::path::Path) -> Value {
    let mut told = told_agents(agents, machine);
    for (a, info) in told.as_array_mut().into_iter().flatten().zip(agents) {
        if crate::slash::builtins(&info.name).is_empty() || !info.installed { continue; }
        let all: Vec<Value> = offered(&info.name, folder).into_iter().filter_map(|c| Some(json!({"name": c.name, "about": c.about, "text": c.text?}))).collect();
        a["commands"] = json!(all);
    }
    json!({"machine": machine, "agents": told})
}

/// The agent, model and effort a phone chose, of those it was told, preserving refusal kind [`crate::models::No`].
pub(crate) fn choice_no(agents: &[agents::AgentInfo], p: &Value) -> Result<(String, String, String), crate::models::No> {
    use crate::models::No;
    let name = p["agent"].as_str().ok_or_else(|| No::NotOffered("Choose an agent.".into()))?;
    let agent = agents
        .iter()
        .find(|a| a.name == name && a.installed)
        .ok_or_else(|| No::NotOffered("Choose an installed agent.".into()))?;
    let model = p["model"].as_str().ok_or_else(|| No::NotOffered("Choose a model.".into()))?;
    let effort = p["effort"].as_str().ok_or_else(|| No::NotOffered("Choose an effort.".into()))?;
    if !model.is_empty()
        && !agent.models.iter().any(|m| {
            m.id == model || (name == "agy" && agents::split_agy_effort(&m.id).is_some_and(|(b, _)| b == model))
        })
    {
        return Err(No::NotOffered("Choose a listed model.".into()));
    }
    if !effort.is_empty() && !agent.efforts.iter().any(|e| e == effort) {
        return Err(No::NotOffered("Choose a listed effort.".into()));
    }
    let rules = crate::models::load().map_err(No::Rule)?;
    let last = crate::session::last_chosen().filter(|(a, m)| a == &name && !m.is_empty()).map(|(_, m)| m);
    let started = crate::models::may_start_person_in(&rules, &name, &model, effort, &agent.models, last.as_deref())?;
    Ok((name.into(), started.model, effort.into()))
}

/// The agent, model and effort a phone chose, of those it was told.
pub(crate) fn choice(agents: &[agents::AgentInfo], p: &Value) -> Result<(String, String, String), Refusal> {
    choice_no(agents, p).map_err(|e| Refusal::Message(e.to_string()))
}

pub(crate) fn inbox_answer(dir: &std::path::Path, p: &Value) -> Result<Value, String> {
    let field = |key: &str| p[key].as_str().map(str::to_owned).ok_or_else(|| format!("Missing {key}"));
    let n = p["n"].as_u64().ok_or("Choose a numbered option")?;
    crate::alone::run_for(&["inbox-answer".into(), dir.to_string_lossy().into_owned(), field("worktree")?,
        field("pane")?, field("prompt")?, n.to_string()], !crate::sub::by_an_agent()).map(Value::String)
}

fn read_answer(mut question: Asks, shown: &Value, p: &Value) -> Result<(Asks, crate::asks::Reply), String> {
    use crate::asks::Reply;
    if !p["question"].is_object() { return Err("Echo the displayed question before answering.".into()); }
    let reply = Reply::read(p, shown)?;
    if let Reply::Words(text) = &reply && text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err("Remove control characters from the answer.".into());
    }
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

/// Only the exact one-time choice for a complete, separately displayed change.
pub(crate) fn tall_yes(once: bool, question: &Value) -> Option<&str> {
    question["change"]["id"].as_str().filter(|id| once && !id.is_empty()
        && question["command"].is_null() && question["deny"].is_u64()
        && question["kind"] == "permission" && question["plan"] != true && question["no_plan"] != false)
}

fn ask(s: &mut Session, method: &str, p: &Value) -> Result<Value, Refusal> {
    let text = |k: &str| p[k].as_str().filter(|t| !t.trim().is_empty());
    if s.phone_lease.is_some() && !matches!(method, "state" | "say" | "answer" | "interrupt") {
        return Err("Open the koala on the desktop to do that.".into());
    }
    // not sent before and pressed again, and the terminal sent the same words since they first left: they went, and don't go twice
    // ponytail: words typed in the agent's own screen are seen only once a turn has them
    if method == "say" && let (Some(age), Some(words)) = (p["again"].as_u64(), text("text")) && crate::acts::went_since(&s.pane(), words, age) {
        return Ok(json!({"through": 0}));
    }
    match method {
        // Before Claude loads history the folder request itself pins the destination in phone_answer.
        "answer" if s.opened.is_some() && s.agent == "claude" && s.state.asks.as_ref()
            .is_some_and(|a| crate::asks::claude_folder(a, &crate::mux::cwd(&s.pane()))) => s.target().check_unattached()?,
        "say" | "answer" if s.phone_lease.is_some() => s.target().check_phone()?,
        "say" | "shared_say" | "answer" | "mode" | "model" => s.target().check_input()?,
        "interrupt" => {
            crate::acts::hold(&s.pane());
            if s.phone_lease.is_some() { s.target().check_unattached()?; }
            s.target().check_stop()?;
        }
        _ => {}
    }
    // what ends or changes the agent someone has in hand on this computer is theirs to do
    let theirs = match method {
        "mode" | "model" | "fork" => true,
        // (going back from one not started yet changes nothing there)
        "hand" => s.hand_next.as_ref().is_none_or(|h| Some(h.from.as_str()) != p["agent"].as_str()),
        "say" => s.hand_next.as_ref().is_some_and(|h| !h.fork),
        "open" => p["hand"] == true,
        _ => false,
    };
    if theirs && mux::in_a_terminal(&s.pane()) {
        return Err("This thread is open in Mallee on the computer. Do that there.".into());
    }
    match method {
        "open" | "attach" if s.koala_project.is_some() => {
            return Err("Use reconnect with the saved koala thread and pane.".into());
        }
        "attach" => {
            let group = p["group"].as_u64().and_then(|g| u32::try_from(g).ok()).ok_or("attach needs a foreground process")?;
            s.attach_terminal(text("pane").ok_or("attach needs a terminal")?, group, text("id"))?;
        }
        "say" if p["prompt"] == true && s.state.asks.is_some() => return Err("Answer the pending question first".into()),
        "say" if s.phone_lease.is_some() => {
            // A cold select can still be reading its first snapshot when the phone sends.
            let through = if s.sessions {
                s.live.keys().next_back().copied().or_else(|| {
                    let t = s.target();
                    if t.address().is_empty() { return None; }
                    let c = crate::session::find(&t, &s.root.to_string_lossy())?;
                    crate::readers::Follower::new(c).changes().last().map(|turn| turn.n)
                }).unwrap_or(0)
            } else { 0 };
            s.phone_prompt(text("text").ok_or("say: no text")?, p["steer"] == true, p["waited"] == true)?;
            if s.sessions { return Ok(json!({"through": through})); }
        }
        "say" => s.say(text("text").ok_or("say: no text")?),
        "shared_say" => {
            let id = text("conv").ok_or("missing thread")?;
            let agent = text("agent").ok_or("missing agent")?;
            let words = text("text").ok_or("empty shared prompt")?;
            let target = s.starting.as_ref().map_or(s.conv.as_ref(), |st| st.conv.as_ref());
            if !target.is_some_and(|c| c.id == id && c.agent == agent)
                || (s.starting.is_none() && (s.home() || s.agent != agent))
                || s.busy || s.state.asks.is_some() || s.state.sign_in || s.hand_next.is_some()
                || s.pending.is_some() || words.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
            {
                return Err("Check the original agent, thread and pending permissions before sending".into());
            }
            s.say(words);
        }
        "interrupt" if s.withdraw_prompt() => return Ok(json!({"withdrawn": true})),
        "interrupt" => {
            s.interrupt();
            // nothing was stopped: its reason is the answer, not a note beside a yes
            if s.phone() && s.stopping.is_none() {
                let why = std::mem::take(&mut s.note);
                if why.ends_with(crate::acts::ANOTHER_TURN) { return Err(Refusal::AnotherTurn(crate::acts::ANOTHER_TURN.into())); }
                return Err(if why.is_empty() || why == "Interrupted" { "It has stopped already.".into() } else { why.into() });
            }
        }
        "mode" => s.take_mode(text("mode").ok_or("mode: no mode")?),
        "model" if s.koala_project.is_some() && s.home() && s.starting.is_none() && s.conv.is_none() => {
            let model = text("model").ok_or("model: no model")?;
            let started = crate::models::may_start_session(&s.agents, &s.agent, model, text("effort").unwrap_or(&s.effort), None, None).map_err(String::from)?;
            s.model = started.model;
            if let Some(effort) = text("effort") { s.effort = effort.into(); }
        }
        "model" => { s.try_switch(text("model").ok_or("model: no model")?, text("effort")).map_err(not_switched)?; }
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
            let opened = s.opened.is_some();
            let a = s.state.asks.clone().ok_or_else(|| if opened { Refusal::Changed } else { "The agent is no longer asking".into() })?;
            let shown = state(s)["asks"].take();
            if opened && p["question"].is_object() && !(crate::asks::unchanged(&p["question"], &shown) && crate::open::plan_as_read(s, &p["question"], &shown)) { return Err(Refusal::Changed); }
            let (expected, reply) = read_answer(a, &shown, p)?;
            if crate::sub::by_an_agent() {
                let pane = mux::all_panes().into_iter().find(|p| p.id == s.pane()).ok_or("The agent is no longer there. Nothing was sent.")?;
                crate::sub::by_command(&pane, &expected, p["question"]["request"].as_str().filter(|_| !pane.stream.is_empty()), &reply)?;
            }
            if opened {
                let request = p["question"]["request"].as_str().ok_or("This question can only be answered on its own screen.")?;
                // refusing is always open; for all else, what it lets run is known whole
                let refuses = matches!(&reply, crate::asks::Reply::Choices(ns) if ns.iter().map(|&n| json!(n)).eq([shown["deny"].clone()]));
                // (its Start asks this for itself: `open::Home::reply_plan`)
                if (shown["plan"] == true || s.plan_question().is_some()) && !refuses && matches!(&reply, crate::asks::Reply::Choices(_)) { s.may_approve(p["question"]["plan_version"].is_string())?; }
                // an edit taller than its window, by the change that was shown whole, and only for this once
                if !p["question"]["change"].is_null() && p["question"]["change"] != shown["change"] { return Err(Refusal::Changed); }
                let once = matches!(&reply, crate::asks::Reply::Choices(ns) if ns.iter().map(|&n| json!(n)).eq([shown["once"].clone()]));
                let change = tall_yes(once && p["question"]["change"] == shown["change"], &shown);
                if shown["kind"] == "permission" && shown["whole"] != true && !refuses && change.is_none() { return Err("Answer this on its machine: the whole request is shown there.".into()); }
                let said = s.phone_answer(&expected, reply, request, &shown, change, refuses).map_err(|e| if e == crate::asks::ANSWERED { Refusal::Answered(e) } else { e.into() });
                return if said? { Ok(json!(true)) } else { Err(Refusal::Changed) };
            }
            s.reply(&expected, &reply, p["question"]["request"].as_str())?;
        }
        "open" | "reconnect" => {
            let id = text("id").ok_or("open: no id")?;
            let root = s.root.to_string_lossy().into_owned();
            let c = crate::readers::list_all(std::slice::from_ref(&root)).into_iter().find(|c| c.id == id)
                .ok_or_else(|| if method == "reconnect" { Refusal::Gone } else { format!("open: no thread {id} here (threads lists them)").into() })?;
            let panes = Session::project_panes(&root, s.koala_project.as_deref());
            let h = crate::session::head(c, &panes);
            if method == "reconnect" {
                // Restoring a tab may only observe the exact existing agent. Never launch or hand off.
                let pane = text("pane").ok_or("reconnect: no pane")?;
                if !s.home() || s.starting.is_some() || h.agent != s.agent || h.pane != pane
                    || !panes.iter().any(|p| p.id == pane && p.parent.is_empty())
                    || !crate::mux::alive(pane)
                {
                    return Err(Refusal::Gone);
                }
                if s.phone() && let Some(p) = panes.iter().find(|p| p.id == pane)
                    && crate::koala::desktops().contains_key(&p.follower) && crate::koala::main_agent(p) {
                    s.phone_lease = Some(crate::mux::pane_lock(pane, "phone")?.ok_or(Refusal::Occupied)?);
                    s.target.lock().unwrap().observing = Some((p.pid, id.to_owned()));
                } else if panes.iter().any(|p| p.id == pane && p.watched) || !crate::koala::claim(pane, s.koala_project.as_deref(), s.phone())? {
                    return Err(Refusal::Occupied);
                }
                s.retarget(h.pane.clone());
                s.found(h);
            } else {
                s.take_up(h, p["hand"].as_bool().unwrap_or(false));
            }
        }
        other => return Err(format!("no method {other}").into()),
    }
    Ok(json!(true))
}

/// The session as an interface shows it, besides its turns.
pub(crate) fn state(s: &Session) -> Value {
    if s.state.asks.is_none() { s.rested(None, &Default::default()); }
    let asks = s.state.asks.as_ref().filter(|a| !a.options.is_empty()).map(|a| {
        let mut shown = crate::asks::describe(a, &s.agent);
        if s.phone_lease.is_some() {
            // a sub's stream names each request itself
            if s.target().opened.is_some_and(|p| !p.stream.is_empty()) {
                shown["request"] = json!(a.prompt);
                return shown;
            }
            let stable = crate::asks::permission(&s.pane()).is_some();
            if !stable || (!a.own.is_empty() && !crate::asks::takes_note(a)) { shown["custom"] = json!(false); }
            if (stable || a.ticked.is_empty()) && matches!(crate::tmux::line_input(&s.pane()), Ok(false)) {
                shown["request"] = json!(s.rested(crate::asks::pane_prompt(&s.pane(), &s.agent, a), a));
            } else {
                shown["custom"] = json!(false);
            }
        }
        shown
    });
    let asks = asks.filter(|shown| !s.answered_just_now(&shown["request"]));
    let pane = s.pane();
    let mode = if crate::wired::is(&pane) { &s.state.mode } else { &s.mode };
    let mut value = json!({
        "event": "state", "agent": s.agent, "model": s.model, "effort": s.effort, "pane": pane, "mode": mode,
        "conv": s.conv.as_ref().map_or(String::new(), |c| c.id.clone()),
        "busy": s.busy, "stopping": s.stopping.is_some(), "interrupted": s.stopped.is_some(), "background": s.state.background,
        "starting": s.starting.is_some(), "recapping": s.recapping, "asks": asks, "sign_in": s.state.sign_in,
        "writing": s.state.live.writing, "doing": s.state.live.doing, "pending": s.pending.as_ref().map(|words| if s.phone() { crate::plan::shown(words) } else { words.into() }),
        "unconfirmed": !s.busy && s.unconfirmed(),
    });
    if s.sessions {
        let target = koala::Target::selected(s);
        if let Some(t) = &target { value["conv"] = json!(t.conv); }
        value["target"] = json!(target);
    }
    if let Some((id, sides)) = &s.cut { value["cut"] = json!({"id": id, "sides": sides}); }
    else if let Some(w) = s.switch.as_ref().filter(|w| w.at != crate::switching::At::Done && !w.put_away) {
        value["switch"] = json!({"id": w.id, "to": {"agent": if w.agent.is_empty() { s.runs() } else { &w.agent }, "model": w.model, "effort": w.effort}, "at": w.at, "error": w.why.map(|why| why.said())});
    }
    if let Some(open) = &s.opened {
        open.tell(s, &mut value);
        if let Some(answered) = crate::asks::answered_from(&s.state.moved_on) { value["answered"] = answered; }
    }
    value
}

/// What was last told, so only what changed is told again.
#[derive(Default)]
struct Said {
    web: bool,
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

    fn tell(&mut self, s: &Session, out: &mut impl Write) -> io::Result<()> {
        // another conversation, or what came before it changed (a handoff, one taken up, the earlier ones
        // read): `reset`, and all of it told afresh, so an interface never keeps another's turns
        let conv = s.conv.as_ref().map_or(String::new(), |c| c.id.clone());
        let before = (!s.before.is_empty()).then_some(s.before_revision);
        // The first snapshot can replace thousands of turns already visible in a read-only canvas.
        let initial = !self.sent && !conv.is_empty() && !s.live.is_empty();
        // (one told and gone, as what a stream said is once the transcript is read: said only by telling all afresh)
        let gone = self.previous.iter().any(|(n, old)| old.is_some() && !s.live.contains_key(n));
        if initial || gone || conv != self.conv || before != self.before || (self.sent && s.live.is_empty() && s.before.is_empty()) {
            if self.sent || initial {
                say(out, &json!({"event": "reset", "count": s.before.len() + s.live.len()}))?;
            }
            self.conv = conv;
            self.before = before;
            for t in &s.before {
                say(out, &TurnEvent { turn: &told(s, t), before: Some(true) })?;
            }
            for t in s.live.values() {
                say(out, &TurnEvent { turn: &told(s, t), before: None })?;
            }
        } else {
            for (n, old) in &self.previous {
                if let Some(t) = s.live.get(n) && old.as_deref() != Some(t) {
                    say(out, &TurnEvent { turn: &told(s, t), before: None })?;
                }
            }
        }
        self.previous.clear();
        self.sent = !s.live.is_empty() || !s.before.is_empty();
        let mut now = state(s);
        if self.web && let Some(p) = s.target().opened {
            now["agent_terminal"] = json!(p.managed && p.machine.is_empty() && p.terminal.is_none()
                && (p.stream.is_empty() || (crate::wired::is(&p.id) && p.agent == "codex")));
        }
        if now != self.state {
            say(out, &now)?;
            self.state = now;
        }
        if s.note != self.note {
            say(out, &json!({"event": "note", "text": s.note}))?;
            self.note = s.note.clone();
        }
        Ok(())
    }
}

fn say(out: &mut impl Write, v: &impl serde::Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *out, v)?;
    writeln!(out)?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_called_open_only_under_sshd() {
        for sshd in ["sshd\n", "sshd-session\n", "/usr/sbin/sshd\n", "sshd-session: jo@notty\n", "sshd: jo@notty\n"] { assert!(by_sshd(sshd), "{sshd}"); }
        for other in ["", "tailscaled\n", "sh\n", "/home/sshd/wrapper\n", "sshdog\n"] { assert!(!by_sshd(other), "{other}"); }
    }

    #[test]
    fn a_tall_edit_needs_a_distinct_change_and_a_one_time_choice() {
        let mut q = json!({"kind":"permission","deny":3,"change":{"id":"c1"}});
        assert_eq!(tall_yes(true, &q), Some("c1"));
        assert_eq!(tall_yes(false, &q), None);
        q["command"] = json!("also a command");
        assert_eq!(tall_yes(true, &q), None);
    }

    /// In a process with a tmux server of its own: a message is said only to a terminal that runs.
    #[test]
    fn a_number_said_to_an_approval_goes_back() {
        use std::process::Command;
        if std::env::var_os("MALLEE_SERVE_ALONE").is_none() {
            let home = tempfile::tempdir().unwrap();
            let mut run = Command::new(std::env::current_exe().unwrap());
            run.args(["--exact", "serve::tests::a_number_said_to_an_approval_goes_back", "--nocapture"]).current_dir(home.path()).env("MALLEE_SERVE_ALONE", "1");
            for var in ["HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "TMUX_TMPDIR"] { run.env(var, home.path()); }
            for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX_TMUX_SOCKET"] { run.env_remove(var); }
            let out = run.output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
            return;
        }
        let tmux = |args: &[&str]| String::from_utf8(Command::new("tmux").args(args).output().unwrap().stdout).unwrap().trim().to_string();
        let pane = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "sleep 60"]);
        let (tx, rx) = mpsc::channel();
        let target = crate::session::Target { pane, agent: "claude".into(), ..Default::default() };
        let mut s = Session::new("/x".into(), "claude".into(), std::sync::Arc::new(std::sync::Mutex::new(target)), tx, mpsc::channel().1);
        s.state.asks = Some(Asks { prompt: Some("p".into()), text: "Bash command\nrm -rf ~\nDo you want to proceed?".into(),
            options: vec!["Yes".into(), "No".into()], ..Default::default() });
        let said = ask(&mut s, "say", &json!({"text":"1"}));
        let why = rx.try_iter().find_map(|m| match m { Msg::SendFailed(_, why) => Some(why), _ => None });
        tmux(&["kill-server"]);
        assert!(said.is_ok() && s.state.asks.is_some());
        assert_eq!(why.as_deref(), Some(crate::session::ON_CARD));
    }

    #[test]
    fn the_pages_commands_are_none_that_end_a_conversation_or_change_what_the_agent_may_do() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["copy-check", "sandbox", "fix", "two words", "turned\u{202e}"] {
            let skill = dir.path().join(".claude/skills").join(name);
            std::fs::create_dir_all(&skill).unwrap();
            std::fs::write(skill.join("SKILL.md"), "---\ndescription: Reads\u{202e} the words\n---\n").unwrap();
        }
        let of = |agent: &str, name: &str| commands(agent, dir.path())["commands"].as_array().unwrap().iter().find(|c| c["name"] == name).cloned();
        assert_eq!(of("claude", "copy-check"), Some(json!({"name": "copy-check", "about": "Reads the words", "kind": "skill", "text": "/copy-check"})));
        // (claude's own /sandbox, mallee's /fix, and names that would be other words once typed)
        for name in ["sandbox", "fix", "two words", "turned\u{202e}"] { assert!(of("claude", name).is_none(), "{name}"); }
        assert_eq!(of("claude", "compact").unwrap()["text"], "/compact");
        for (agent, name) in [("claude", "permissions"), ("claude", "add-dir"), ("claude", "rewind"), ("claude", "cost"), ("codex", "approvals"), ("opencode", "undo"), ("opencode", "redo")] {
            assert!(of(agent, name).unwrap().get("text").is_none(), "{agent} {name}");
        }
        for agent in ["claude", "codex", "pi", "opencode"] {
            for c in commands(agent, dir.path())["commands"].as_array().unwrap() {
                if let Some(text) = c["text"].as_str() { assert!(!crate::slash::of_mallee(text), "{agent}: {text} is refused as it is sent"); }
            }
            for name in ["clear", "new", "quit", "exit"] { assert!(of(agent, name).is_none(), "{agent} {name}"); }
        }
        for agent in ["agy", "grok"] { assert_eq!(commands(agent, dir.path()), json!({"agent": agent})); }
    }

    #[test]
    fn the_composer_is_told_each_agents_commands_and_why_one_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        for skills in [".claude/skills/tidy-beds", ".agents/skills/water-beds"] {
            let skill = dir.path().join(skills);
            std::fs::create_dir_all(&skill).unwrap();
            std::fs::write(skill.join("SKILL.md"), "---\ndescription: Tidies up\n---\n").unwrap();
        }
        let agent = |name: &str, installed| agents::AgentInfo { name: name.into(), installed, efforts: vec!["high".into()],
            models: vec![agents::Model { id: "one".into(), label: "One".into(), ..Default::default() }], ..Default::default() };
        let list = [agent("claude", true), agent("codex", true), agent("agy", true), agent("grok", true), agent("pi", false), agent("opencode", true)];
        let told = composer(&list, "MacBook", dir.path());
        assert_eq!(told["machine"], "MacBook");
        let of = |i: usize, name: &str| told["agents"][i]["commands"].as_array().unwrap().iter().find(|c| c["name"] == name).cloned();
        assert_eq!(of(0, "compact").unwrap()["text"], "/compact");
        assert_eq!(of(0, "tidy-beds"), Some(json!({"name": "tidy-beds", "about": "Tidies up", "text": "/tidy-beds"})));
        assert_eq!(of(1, "water-beds").unwrap()["text"], "Use the water-beds skill.");
        assert!(of(1, "tidy-beds").is_none(), "claude's alone");
        for name in ["mcp", "permissions", "memory", "agents", "rewind", "status"] { assert!(of(0, name).is_none(), "{name} opens a screen"); }
        for name in ["approvals", "review", "diff", "mention"] { assert!(of(1, name).is_none(), "{name} opens a screen"); }
        for name in ["undo", "redo"] { assert!(of(5, name).is_none(), "{name} leaves words in its box"); }
        assert!(of(5, "compact").is_some());
        for i in [2, 3, 4] { assert!(told["agents"][i].get("commands").is_none(), "{}", told["agents"][i]); }
        assert_eq!(told["agents"][4]["missing"], "Not installed on MacBook");
        assert!(told["agents"][0].get("missing").is_none());
        assert_eq!((&told["agents"][0]["models"][0]["label"], &told["agents"][0]["efforts"]), (&json!("One"), &json!(["high"])));
        // what a phone read of an agent before is there as it was
        let was = json!(list);
        for (now, was) in told["agents"].as_array().unwrap().iter().zip(was.as_array().unwrap()) {
            for (key, value) in was.as_object().unwrap() { assert_eq!(&now[key], value); }
        }
    }

    #[test]
    fn choosing_effort_before_the_first_message_only_updates_the_launch_settings() {
        for agent in ["opencode", "claude"] {
            let (tx, rx) = mpsc::channel();
            let mut s = Session::new("/agent".into(), agent.into(), Default::default(), tx, rx);
            s.koala_project = Some("/project".into());
            ask(&mut s, "model", &json!({"model":"opus","effort":"high"})).unwrap();
            assert_eq!((&*s.model, &*s.effort), ("opus", "high"));
            assert!(s.home() && s.starting.is_none() && s.note.is_empty());
        }
    }

    #[test]
    fn phone_wire_fixture() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/agent".into(), "claude".into(), Default::default(), tx, rx);
        s.sessions = true;
        *s.target.lock().unwrap() = crate::session::Target {
            pane: "%2".into(), observing: Some((17, "chat".into())), conversation: "chat".into(), agent: s.agent.clone(), ..Default::default()
        };
        s.conv = Some(crate::readers::Conversation { id: "chat".into(), ..Default::default() });
        s.model = "opus".into();
        s.effort = "medium".into();
        s.before.push(Turn { n: 1, kind: "asked".into(), text: "Earlier".into(), ..Default::default() });
        s.live.insert(1, Box::new(Turn { n: 1, kind: "said".into(), text: "Ready 🐨".into(), ..Default::default() }));
        s.state.asks = Some(Asks { text: "Which build?".into(), options: vec!["Debug".into(), "Release".into()],
            ticked: vec![true, false], tabs: vec![("Build".into(), false)], ..Default::default() });
        s.state.live.writing = "Checking".into();
        let mut out = Vec::new();
        say(&mut out, &sessions_greeting(None)).unwrap();
        say(&mut out, &opened(&s)).unwrap();
        Said::default().tell(&s, &mut out).unwrap();
        let agent = agents::AgentInfo { name: s.agent.clone(), installed: true, efforts: vec!["medium".into()],
            models: vec![agents::Model { id: s.model.clone(), label: "Opus".into(), ..Default::default() }], ..Default::default() };
        say(&mut out, &json!({"event":"agents","agents":[agent]})).unwrap();
        say(&mut out, &json!({"event":"koalas","koalas":[{"target":koala::Target::selected(&s), "model":s.model, "effort":s.effort,
            "title":"Checks", "doing":"Testing", "busy":false, "waiting":true, "current":true}]})).unwrap();
        say(&mut out, &Refusal::Occupied.reply(json!(3))).unwrap();
        say(&mut out, &Refusal::Gone.reply(json!(4))).unwrap();
        say(&mut out, &Answer { id: json!(5), result: json!({"through":1}) }).unwrap();
        let fixture = "ios/MalleeTests/koala.jsonl";
        if std::env::var("UPDATE_PHONE_FIXTURE").as_deref() == Ok("1") {
            std::fs::write(fixture, &out).unwrap();
        }
        assert_eq!(String::from_utf8(out).unwrap(), std::fs::read_to_string(fixture).unwrap());
    }

    #[test]
    fn headless_pane_has_no_agent_terminal() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/shop".into(), "claude".into(), Default::default(), tx, rx);
        s.sessions = true;
        for (stream, expected) in [("", true), ("stream", false)] {
            let p = crate::mux::Pane { id: "%5".into(), pid: 7, agent: "claude".into(), managed: true, stream: stream.into(), ..Default::default() };
            *s.target.lock().unwrap() = crate::session::Target {
                pane: p.id.clone(), observing: Some((p.pid, String::new())), agent: p.agent.clone(), opened: Some(std::sync::Arc::new(p)), ..Default::default()
            };
            let mut said = Said { web: true, ..Default::default() };
            said.tell(&s, &mut Vec::new()).unwrap();
            assert_eq!(said.state["agent_terminal"], expected);
        }
    }

    /// One of every line of the list of threads and what follows from it, in made-up words, for the phone's own
    /// tests: UPDATE_PHONE_FIXTURE=1 writes it.
    #[test]
    fn phone_v2_fixture() {
        let mut home = crate::home::sample();
        let mut out = Vec::new();
        let mut hello = with_home(sessions_greeting(None), &home.host);
        // (this program's own; the kept line has one of its own, which no release changes)
        assert_eq!(hello["version"], env!("CARGO_PKG_VERSION"));
        hello["version"] = json!("0.4.4");
        say(&mut out, &hello).unwrap();
        say(&mut out, &Answer { id: json!(2), result: true }).unwrap();
        say(&mut out, &home.changed().unwrap()).unwrap();
        assert!(home.changed().is_none());
        say(&mut out, &Answer { id: json!(3), result: true }).unwrap();
        say(&mut out, &home.sample_change()).unwrap();
        // a thread opened: the answer first, then all of it
        say(&mut out, &Answer { id: json!(4), result: true }).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/agent".into(), "claude".into(), Default::default(), tx, rx);
        (s.sessions, s.busy, s.model, s.effort) = (true, true, "opus".into(), "high".into());
        *s.target.lock().unwrap() = crate::session::Target {
            pane: "%2".into(), observing: Some((7, "7d1f".into())), conversation: "7d1f".into(), agent: s.agent.clone(), ..Default::default()
        };
        s.conv = Some(crate::readers::Conversation { id: "7d1f".into(), ..Default::default() });
        let edit = Turn { n: 2, kind: "tool".into(), name: "Edit".into(), text: "Edited factory.rs".into(), status: "ok".into(), file: "src/factory.rs".into(),
            patch: "@@ -1,2 +1,3 @@\n use std::io;\n-fn run() {}\n+fn run() -> io::Result<()> {\n+}".into(), ..Default::default() };
        for t in [Turn { n: 1, kind: "asked".into(), text: "Build the factory core".into(), at: "2026-11-30T10:26:40Z".into(), ..Default::default() }, edit] {
            s.live.insert(t.n, Box::new(t));
        }
        home.sample_open(&mut s);
        let mut said = Said { sent: true, ..Default::default() };
        said.tell(&s, &mut out).unwrap();
        // said while it works, then one that could not be typed
        say(&mut out, &Answer { id: json!(5), result: json!({"through": 2}) }).unwrap();
        say(&mut out, &json!({"event": "send_failed", "thread": "claude:5a77", "error": "Answer the startup question first. Your message is still in the composer.", "disconnected": false})).unwrap();
        // what a permission lets run; one run on another machine, whose conversation is there
        say(&mut out, &home.sample_leave(&mut s)).unwrap();
        say(&mut out, &Answer { id: json!(9), result: true }).unwrap();
        say(&mut out, &Refusal::Changed.reply(json!(10))).unwrap();
        home.sample_elsewhere(&mut s);
        Said { sent: true, ..Default::default() }.tell(&s, &mut out).unwrap();
        // where a thread can start, and one started
        let agent = agents::AgentInfo { name: "claude".into(), installed: true, efforts: vec!["medium".into(), "high".into()],
            models: vec![agents::Model { id: "opus".into(), label: "Opus".into(), ..Default::default() }], ..Default::default() };
        say(&mut out, &Answer { id: json!(11), result: home.places(&[agent]) }).unwrap();
        say(&mut out, &Answer { id: json!(12), result: json!({"thread": "pane:812:%14"}) }).unwrap();
        // at rest it has no target
        s.phone_home();
        say(&mut out, &Answer { id: json!(6), result: true }).unwrap();
        s.agent = "claude".into();
        home.sample_open(&mut s);
        Said { sent: true, ..Default::default() }.tell(&s, &mut out).unwrap();
        say(&mut out, &Refusal::Gone.reply(json!(7))).unwrap();
        say(&mut out, &Refusal::Unsupported("Mallee on cellar is older. Update it to open its threads.".into()).reply(json!(8))).unwrap();
        // the plan it gave, and a reply to a version of it that is gone
        let markdown = "# Factory core\n\n## 1. Store the runs\n\nOne file for each run.\n\n## 2. Read them back\n";
        s.live.insert(3, Box::new(Turn { n: 3, kind: "tool".into(), name: "ExitPlanMode".into(), plan: Some(markdown.into()), ..Default::default() }));
        *s.plan_read.borrow_mut() = None;
        Said { sent: true, ..Default::default() }.tell(&s, &mut out).unwrap();
        say(&mut out, &Answer { id: json!(13), result: crate::open::plan(&s).unwrap() }).unwrap();
        say(&mut out, &Refusal::PlanChanged.reply(json!(14))).unwrap();
        say(&mut out, &home.sample_approval(&mut s)).unwrap();
        // a comment and Start as the agent has them, told as the person said them
        for (n, text) in [(4, crate::plan::comment_words("", "2. Read them back", "Newest first?")), (5, crate::plan::start_words(""))] {
            let t = Turn { n, kind: "asked".into(), text, at: "2026-11-30T10:31:00Z".into(), ..Default::default() };
            say(&mut out, &TurnEvent { turn: &told(&s, &t), before: None }).unwrap();
        }
        // its changes with their findings, a fix sent, and one for a finding settled since
        say(&mut out, &Answer { id: json!(15), result: crate::phone_review::sample() }).unwrap();
        say(&mut out, &Answer { id: json!(16), result: json!({"through": 5}) }).unwrap();
        say(&mut out, &Refusal::ReviewChanged.reply(json!(17))).unwrap();
        let fixture = "ios/MalleeTests/home.jsonl";
        if std::env::var("UPDATE_PHONE_FIXTURE").as_deref() == Ok("1") {
            std::fs::write(fixture, &out).unwrap();
        }
        assert_eq!(String::from_utf8(out).unwrap(), std::fs::read_to_string(fixture).unwrap());
    }

    #[test]
    fn slow_desktop_writes_do_not_expire_like_a_phone() {
        struct Slow;
        impl Write for Slow {
            fn write(&mut self, line: &[u8]) -> io::Result<usize> {
                thread::sleep(Duration::from_millis(25));
                Ok(line.len())
            }
            fn flush(&mut self) -> io::Result<()> { Ok(()) }
        }
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx.clone(), rx);
        let out = Output::new(Slow, &s, Duration::from_millis(5));
        tx.send(Msg::Request(None)).unwrap();
        stream(&mut s, out, None, true, None).unwrap();
    }

    #[test]
    fn heartbeat_expires_while_the_writer_and_next_snapshot_are_blocked() {
        struct Stalled(mpsc::Sender<()>, mpsc::Receiver<()>);
        impl Write for Stalled {
            fn write(&mut self, line: &[u8]) -> io::Result<usize> {
                let row: Value = serde_json::from_slice(line).unwrap();
                if row == json!({"id":9,"result":true}) {
                    self.0.send(()).unwrap();
                    let _ = self.1.recv_timeout(Duration::from_secs(3));
                }
                Ok(line.len())
            }
            fn flush(&mut self) -> io::Result<()> { Ok(()) }
        }
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx.clone(), rx);
        s.koala_project = Some("/x".into());
        let (blocked, started) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let timeout = Duration::from_millis(75);
        let out = Output::new(Stalled(blocked, wait), &s, timeout);
        tx.send(Msg::Request(Some(json!({"id":9,"method":"ping"}).to_string()))).unwrap();
        tx.send(Msg::Snapshot("[]".into())).unwrap();
        tx.send(Msg::Request(None)).unwrap();
        let start = Instant::now();
        let result = stream(&mut s, out, None, true, None);
        drop(release);
        assert!(started.try_recv().is_ok());
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!((timeout..Duration::from_secs(2)).contains(&start.elapsed()));
    }

    #[test]
    fn serve_requires_the_displayed_question_even_for_a_single_choice() {
        let a = Asks { text: "Allow?".into(), options: vec!["Allow".into(), "Deny".into()], ..Default::default() };
        let q = crate::asks::describe(&a, "claude");
        for p in [json!({"n":[1]}), json!({"text":"yes"}), json!({"n":[1],"question":null})] {
            assert!(read_answer(a.clone(), &q, &p).is_err(), "{p}");
        }
        let p = json!({"n":[2], "question":q});
        assert_eq!(read_answer(a, &q, &p).unwrap().1, crate::asks::Reply::Choices(vec![2]));
    }

    #[test]
    fn a_write_in_includes_the_final_checkboxes_only_for_the_echoed_question() {
        let a = Asks { options: vec!["Core".into(), "Bench".into(), "Type something".into()],
            ticked: vec![true, false, false], ..Default::default() };
        let q = crate::asks::describe(&a, "claude");
        let mut p = json!({"question": q, "ticked": [false, true, false], "text": "Also test SSH"});
        let (expected, reply) = read_answer(a.clone(), &q, &p).unwrap();
        assert_eq!(expected.ticked, [false, true, false]);
        assert_eq!(reply, crate::asks::Reply::Words("Also test SSH".into()));
        p["question"]["options"][0] = json!("Changed");
        assert!(read_answer(a.clone(), &q, &p).is_err());
        assert!(read_answer(a.clone(), &q, &json!({"text":"Other", "ticked":[false,true,false]})).is_err());
        assert!(read_answer(a, &q, &json!({"question":q, "text":"Other", "ticked":[true]})).is_err());
    }

    #[test]
    fn only_a_stalled_idle_prompt_is_unconfirmed() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        s.koala_project = Some("/x".into());
        s.pending = Some("Keep me".into());
        s.first = s.pending.clone();
        assert_eq!(state(&s)["unconfirmed"], false);
        s.first = None;
        s.sent = Some(Instant::now());
        assert_eq!(state(&s)["unconfirmed"], false);
        s.sent = None;
        s.busy = true;
        assert_eq!(state(&s)["unconfirmed"], false);
        s.busy = false;
        assert_eq!(state(&s)["unconfirmed"], true);
        assert_eq!(state(&s)["pending"], "Keep me");
        s.state.working = true;
        assert_eq!(state(&s)["unconfirmed"], false);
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
        said.tell(&s, &mut Vec::new()).unwrap();
        said.take(&mut s, Msg::Turns(0, (1..=3).map(|n| Turn { n, ..Default::default() }).collect()));
        let mut out = Vec::new();
        said.tell(&s, &mut out).unwrap();
        let rows: Vec<Value> = out.as_slice().lines().map(|line| serde_json::from_str(&line.unwrap()).unwrap()).collect();
        assert_eq!(rows[0], json!({"event":"reset","count":3}));
        for (i, row) in rows[1..4].iter().enumerate() { assert_eq!(row["turn"]["n"], i + 1); }
    }

    #[test]
    fn protocol_mode_updates_are_display_only_and_clear_when_unknown() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "opencode".into(), Default::default(), tx, rx);
        s.target.lock().unwrap().pane = "w-abc123".into();
        s.mode = "ask".into();
        let mut said = Said::default();
        for mode in ["build", "plan", ""] {
            said.take(&mut s, Msg::State(0, crate::types::WindowState { mode: mode.into(), ..Default::default() }));
            let mut out = Vec::new();
            said.tell(&s, &mut out).unwrap();
            let row: Value = serde_json::from_slice(&out).unwrap();
            assert_eq!(row["mode"], mode);
            assert_eq!(s.mode, "ask");
            assert_eq!(s.planned("hello".into()), "hello");
        }
        s.target.lock().unwrap().pane.clear();
        assert_eq!(state(&s)["mode"], "ask");
    }

    #[test]
    fn only_what_changed_is_told_again() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "claude".into(), Default::default(), tx, rx);
        let mut said = Said::default();
        let told = |said: &mut Said, s: &Session| {
            let mut out = Vec::new();
            said.tell(s, &mut out).unwrap();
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
    fn a_turn_told_and_gone_is_told_as_gone() {
        let (tx, rx) = mpsc::channel();
        let mut s = Session::new("/x".into(), "grok".into(), Default::default(), tx, rx);
        let mut said = Said::default();
        let told = |said: &mut Said, s: &Session| {
            let mut out = Vec::new();
            said.tell(s, &mut out).unwrap();
            String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str::<Value>(l).unwrap())
                .filter_map(|v| v["turn"]["text"].as_str().map(String::from).or_else(|| (v["event"] == "reset").then(|| "reset".into()))).collect::<Vec<_>>()
        };
        let turn = |n, kind: &str, text: &str| Turn { n, kind: kind.into(), text: text.into(), ..Default::default() };
        let (asked, reply) = (turn(0, "asked", "count"), turn(1, "said", "Three."));
        said.take(&mut s, Msg::Unwritten(0, vec![asked.clone(), reply]));
        assert_eq!(told(&mut said, &s), ["count", "Three."]);
        // at work again, the reply is gone
        said.take(&mut s, Msg::Unwritten(0, vec![asked]));
        assert_eq!(told(&mut said, &s), ["reset", "count"]);
        // its transcript numbers from 1: nothing of the stream's stays beside it
        said.take(&mut s, Msg::Turns(0, vec![turn(1, "asked", "count"), turn(2, "said", "Four.")]));
        assert_eq!(told(&mut said, &s), ["reset", "count", "Four."]);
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
        said.tell(&s, &mut out).unwrap();
        let events: Vec<Value> = out.lines().map(|l| serde_json::from_str(&l.unwrap()).unwrap()).collect();
        assert_eq!(events.len(), 3);
        assert_eq!(events[0]["turn"]["text"], "first");
        assert_eq!(events[1]["turn"]["text"], "edited");
        assert_eq!(events[2]["event"], "state");
        assert!(said.previous.is_empty());
    }

    /// In a process of its own: that it is beside the terminals holds for all of it.
    #[test]
    fn words_for_an_agent_still_starting_are_refused_at_once() {
        use std::process::Command;
        if std::env::var_os("MALLEE_SERVE_BESIDE").is_none() {
            let home = tempfile::tempdir().unwrap();
            let mut run = Command::new(std::env::current_exe().unwrap());
            run.args(["--exact", "serve::tests::words_for_an_agent_still_starting_are_refused_at_once", "--nocapture"]).current_dir(home.path()).env("MALLEE_SERVE_BESIDE", "1");
            for var in ["HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "TMUX_TMPDIR"] { run.env(var, home.path()); }
            for var in ["TMUX", "TMUX_PANE", "MALLEE_MUX_TMUX_SOCKET"] { run.env_remove(var); }
            let out = run.output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
            return;
        }
        let tmux = |args: &[&str]| String::from_utf8(Command::new("tmux").args(args).output().unwrap().stdout).unwrap().trim().to_string();
        let pane = tmux(&["-f", "/dev/null", "new-session", "-d", "-P", "-F", "#{pane_id}", "sleep 60"]);
        mux::go_beside();
        mux::starts_up(&pane);
        let (tx, rx) = mpsc::channel();
        let target = crate::session::Target { pane, agent: "claude".into(), ..Default::default() };
        let mut s = Session::new("/x".into(), "claude".into(), std::sync::Arc::new(std::sync::Mutex::new(target.clone())), tx, mpsc::channel().1);
        let said = ask(&mut s, "say", &json!({"text":"fix it"}));
        // before the call is answered: nothing is left waiting
        let why = rx.try_iter().find_map(|m| match m { Msg::SendFailed(_, why) => Some(why), _ => None });
        // the terminal sent these: pressed again they are answered as sent, and go nowhere. All others take the usual way, refused here
        crate::acts::went(&target.pane, "fix it");
        std::thread::sleep(Duration::from_millis(50));
        let goes = |text: &str, again: Value| {
            let (tx, rx) = mpsc::channel();
            let mut s = Session::new("/x".into(), "claude".into(), std::sync::Arc::new(std::sync::Mutex::new(target.clone())), tx, mpsc::channel().1);
            let told = ask(&mut s, "say", &json!({"text": text, "again": again})).ok();
            (rx.try_iter().any(|m| matches!(m, Msg::SendFailed(..))), told == Some(json!({"through": 0})))
        };
        let same = goes("fix it", json!(60_000));
        // other words; sent before these first left; no age that can be read
        let others = [("fix that", json!(60_000)), ("fix it", json!(1)), ("fix it", json!(-60_000)), ("fix it", json!("60000")), ("fix it", Value::Null), ("fix it", json!(u64::MAX))].map(|(text, again)| goes(text, again));
        // told to the agent that was there before
        let pid = mux::pid(&target.pane).unwrap();
        mux::tag(&target.pane, "went", &mux::tagged(&target.pane, "went").replace(&format!(" {pid} "), " 1 "));
        let before = goes("fix it", json!(60_000));
        tmux(&["kill-server"]);
        assert_eq!((same, others, before), ((false, true), [(true, false); 6], (true, false)));
        assert!(said.is_ok() && s.pending.is_none());
        assert_eq!(why.as_deref(), Some(mux::STILL_STARTING));
    }

    #[test]
    fn catalog_agents_carries_catalog_fields_and_keeps_models_toml_errors() {
        if std::env::var_os("MALLEE_SERVE_CATALOG_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let cfg = home.path().join("mallee");
            std::fs::create_dir_all(&cfg).unwrap();
            std::fs::write(
                cfg.join("models.toml"),
                "\"claude:fable\" = \"never\"\n\"claude:opus\" = \"first choice for shop code\"\n",
            )
            .unwrap();
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "serve::tests::catalog_agents_carries_catalog_fields_and_keeps_models_toml_errors", "--nocapture"])
                .env("MALLEE_SERVE_CATALOG_TEST", "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path())
                .env_remove("CODEX_HOME")
                .env_remove("CLAUDE_CONFIG_DIR")
                .output()
                .unwrap();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        let list = [
            agents::AgentInfo {
                name: "claude".into(),
                installed: true,
                efforts: vec!["low".into(), "high".into()],
                models: vec![
                    agents::Model { id: "opus".into(), label: "Opus".into(), ..Default::default() },
                    agents::Model { id: "fable".into(), label: "Fable".into(), ..Default::default() },
                ],
                ..Default::default()
            },
            agents::AgentInfo {
                name: "agy".into(),
                installed: true,
                efforts: vec!["low".into(), "high".into()],
                models: vec![
                    agents::Model { id: "gemini-4-carbon-low".into(), label: "Gemini 4 Carbon (Low)".into(), ..Default::default() },
                    agents::Model { id: "gemini-4-carbon-high".into(), label: "Gemini 4 Carbon (High)".into(), default: true, ..Default::default() },
                ],
                ..Default::default()
            },
            agents::AgentInfo { name: "pi".into(), installed: false, ..Default::default() },
        ];
        let told = catalog_agents(&list, "shop-box", &[]);
        let claude = &told[0];
        assert_eq!(claude["name"], "claude");
        assert_eq!(claude["installed"], true);
        assert_eq!(claude["efforts"], json!(["low", "high"]));
        assert_eq!(claude["usable"], true);
        assert_eq!(claude["switches"], "typed");
        assert_eq!(claude["more"], 0);
        assert!(claude.get("why").is_none());
        assert!(claude.get("until").is_none());
        assert_eq!(claude["models"][0]["id"], "opus");
        assert_eq!(claude["models"][0]["rule"], "first choice for shop code");
        assert_eq!(claude["models"][0]["usable"], true);
        assert_eq!(claude["models"][1]["id"], "fable");
        assert_eq!(claude["models"][1]["rule"], "never");
        assert_eq!(claude["models"][1]["usable"], false);
        assert_eq!(claude["models"][1]["why"], "your rule: never");
        let agy = &told[1];
        assert_eq!(agy["switches"], "restart");
        assert_eq!(agy["models"][0]["id"], "gemini-4-carbon");
        assert_eq!(agy["models"][0]["efforts"], json!(["low", "high"]));
        assert_eq!(agy["default_model"], "gemini-4-carbon");
        assert_eq!(agy["default_effort"], "high");
        assert!(claude.get("default_model").is_none(), "the first allowed model is not a default");
        let mut home = crate::home::sample();
        home.web = true;
        home.sources.tips.insert(home.sources.roots[0].clone(), "1".repeat(40));
        let local = &home.places(&list)["machines"][0];
        assert_eq!(local["projects"][0]["worktrees"][0]["tip"], "1".repeat(40));
        assert_eq!(local["agents"][1]["default_model"], agy["default_model"]);
        assert_eq!(local["agents"][1]["default_effort"], agy["default_effort"]);
        let mut defaults = list.clone();
        defaults[1].models[0].default = true;
        assert!(catalog_agents(&defaults, "shop-box", &[])[1].get("default_model").is_none(), "two defaults are ambiguous");
        defaults[0].models[0].effort = "low".into();
        std::fs::write(crate::config_file("last"), "claude\nopus\n").unwrap();
        let resumed = catalog_agents(&defaults, "shop-box", &[]);
        assert_eq!(resumed[0]["default_model"], "opus");
        assert_eq!(resumed[0]["default_effort"], "low");
        let pi = &told[2];
        assert_eq!(pi["usable"], false);
        assert_eq!(pi["why"], "not installed");
        assert_eq!(pi["missing"], "Not installed on shop-box");
        // Broken models.toml marks every agent and model unusable with its error instead of ignoring rules.
        let cfg = std::path::PathBuf::from(std::env::var_os("XDG_CONFIG_HOME").unwrap()).join("mallee/models.toml");
        std::fs::write(&cfg, "bad = [\n").unwrap();
        let broken = catalog_agents(&list, "shop-box", &[]);
        for a in broken.as_array().unwrap() {
            assert!(a.get("default_model").is_none());
            assert_eq!(a["usable"], false);
            assert!(a["why"].as_str().is_some_and(|w| w.contains("models.toml")));
            for m in a["models"].as_array().unwrap() {
                assert_eq!(m["usable"], false);
                assert!(m["why"].as_str().is_some_and(|w| w.contains("models.toml")));
            }
        }
    }

    #[test]
    fn a_model_that_is_gone_is_told_once_more() {
        let list = |ids: &[&str]| json!([{"name": "agy", "models": ids.iter().map(|id| json!({"id": id, "usable": true})).collect::<Vec<_>>()}]);
        let mut told = list(&["shop-one"]);
        with_gone(&mut told, &list(&["shop-one", "shop-two"]));
        assert_eq!(told[0]["models"][1], json!({"id": "shop-two", "usable": false, "why": "no longer listed by agy"}));
        let mut next = list(&["shop-one"]);
        with_gone(&mut next, &told);
        assert_eq!(next, list(&["shop-one"]));
        let mut unasked = list(&[]);
        with_gone(&mut unasked, &list(&["shop-one"]));
        assert_eq!(unasked, list(&[]));
    }
}
