//! `mallee web`: mallee in the browser of this computer. Each window has a stream of its own, a `mallee connect --koala
//! --sessions` as a phone has over ssh, so that what holds for a phone's answers holds here: this only carries lines
//! between the two. `web/src/wire.ts` has all that the page and this say to each other.
//!
//! The page can say words to agents and allow commands. So: 127.0.0.1 alone, each request with the key of this start
//! from a page of this very address, and only the methods listed here.
use crate::{alone, local_http as http};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, atomic::{AtomicU64, Ordering::Relaxed}, mpsc};
use std::time::{Duration, Instant};

mod words;
use words::Words;

/// The built page: `npm run build` in `web`.
const PAGE: &[u8] = include_bytes!("../web/dist/index.html");
const FILES: &[(&str, &str, &[u8])] = &[
    ("/app.js", "text/javascript; charset=utf-8", include_bytes!("../web/dist/app.js")),
    ("/app.css", "text/css; charset=utf-8", include_bytes!("../web/dist/app.css")),
    ("/agy.png", "image/png", include_bytes!("../web/dist/agy.png")),
    ("/claude.png", "image/png", include_bytes!("../web/dist/claude.png")),
    ("/codex.png", "image/png", include_bytes!("../web/dist/codex.png")),
    ("/grok.png", "image/png", include_bytes!("../web/dist/grok.png")),
    ("/koala-small-idle.png", "image/png", include_bytes!("../web/dist/koala-small-idle.png")),
    ("/koala-small-think.png", "image/png", include_bytes!("../web/dist/koala-small-think.png")),
    ("/mallee.png", "image/png", include_bytes!("../web/dist/mallee.png")),
    ("/opencode.png", "image/png", include_bytes!("../web/dist/opencode.png")),
    ("/pi.png", "image/png", include_bytes!("../web/dist/pi.png")),
];
const HEADERS: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; \
base-uri 'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'\r\n\
X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Resource-Policy: same-origin\r\n";

/// A browser keeps six connections to one address, and each window's stream holds one. The rest are for a No or a Stop
/// while a start or some words are still on their way.
const WINDOWS: usize = 3;
const BODY: usize = 1 << 20;
/// A line at least this often, by which the page knows that it is still connected.
const STILL: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(30);
/// A worktree made and an agent started.
const START: Duration = Duration::from_secs(120);

struct Server {
    key: String,
    /// 127.0.0.1 and its port, as the page's own requests name it
    host: String,
    streams: Mutex<HashMap<String, Arc<Stream>>>,
    words: Words,
    /// what was done, by the key of each: tried again, it gets the answer there was
    // ponytail: kept until mallee web ends, with its words; let go of by age if a day of them grows large
    done: Mutex<HashMap<String, Done>>,
}

/// What was asked under a key, and its answer: locked while it is on its way.
struct Done { what: String, answer: Arc<Mutex<Option<Value>>> }

/// A window's child, and what it was asked.
struct Stream {
    /// None once the window is gone: the child then lets its thread go and ends
    stdin: Mutex<Option<ChildStdin>>,
    asked: Mutex<HashMap<u64, Asked>>,
    next: AtomicU64,
    /// this computer, as the child names it
    host: OnceLock<String>,
    /// the one it has open
    thread: Mutex<Option<String>>,
    /// what that asks, as the window was told it last
    asks: Mutex<Value>,
}

struct Asked {
    answer: mpsc::Sender<Value>,
    /// the line that comes in the stream where the thread changes, once that is done
    opened: Option<Value>,
}

/// A line of the child's: an answer, or an event.
#[derive(Deserialize)]
struct Line {
    id: Option<u64>,
    event: Option<String>,
    thread: Option<String>,
    was: Option<String>,
    asks: Option<Value>,
    threads: Option<Vec<Named>>,
}

/// A thread, and the id it had before its agent named the conversation.
#[derive(Deserialize)]
struct Named { thread: String, was: Option<String> }

#[derive(Deserialize)]
struct Ask {
    stream: String,
    method: String,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    key: Option<String>,
}

/// mallee web [--no-open]: serves until ⌃C. The agents go on after it.
pub fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a != "--no-open") { return Err("mallee web [--no-open]".into()); }
    crate::mux::missing()?;
    let (listener, port) = http::listen(7447..7467)?;
    let server = Server { key: http::key()?, host: format!("127.0.0.1:{port}"), streams: Mutex::default(), words: Words { dir: crate::config_file("browser-words"), run: http::key()? }, done: Mutex::default() };
    // behind the #, so that it is in no request
    let url = format!("http://{}/#k={}", server.host, server.key);
    println!("Mallee: {url}\n(If the browser shows nothing, open this address. ⌃C to stop; your agents go on)");
    if args.is_empty() && let Err(e) = http::open_browser(&url) { eprintln!("The browser could not be opened: {e}"); }
    http::answer(&listener, move |stream| server.handle(stream));
    Ok(())
}

/// What is passed on of a request, with only the fields it has. None: not a method of the page's.
fn passed(method: &str, p: &Value) -> Option<Value> {
    let target = || match &p["target"] {
        Value::Null => Value::Null,
        t => json!({"pane": t["pane"], "pid": t["pid"], "agent": t["agent"], "conv": t["conv"], "machine": t["machine"]}),
    };
    Some(match method {
        "open" | "read" => json!({"thread": p["thread"]}),
        "home" | "places" => json!({}),
        "say" => json!({"thread": p["thread"], "target": target(), "text": p["text"], "steer": p["steer"] == true}),
        "interrupt" => json!({"thread": p["thread"], "target": target()}),
        "start" => json!({"machine": p["machine"], "project": p["project"], "worktree": p["worktree"], "branch": p["branch"],
            "agent": p["agent"], "model": p["model"], "effort": p["effort"], "text": p["text"]}),
        // each field of the question, missing ones too: one the child would pass over because it isn't there is a difference
        "answer" => {
            let question: serde_json::Map<_, _> = QUESTION.iter().map(|&k| (k.to_owned(), p["question"][k].clone())).collect();
            let mut answer = json!({"thread": p["thread"], "target": target(), "question": question});
            for k in ["n", "text", "ticked"] { if let Some(v) = p.get(k) { answer[k] = v.clone(); } }
            answer
        }
        _ => return None,
    })
}

/// All of a question but the agent's own cursor and ticks, which move while it is the same.
const QUESTION: [&str; 19] = ["request", "prompt", "kind", "text", "options", "notes", "multi", "tabs", "tab", "custom", "write_in",
    "asked_by", "machine", "cwd", "command", "whole", "once", "deny", "plan"];

/// Whether this answers what the window was shown last, and may from there. The child then holds it to what is asked now.
fn answers(shown: &Value, p: &Value) -> Result<(), Value> {
    let asked = &p["question"];
    if !shown.is_object() || QUESTION.iter().any(|&k| asked[k] != shown[k]) { return Err(refused("The question changed or closed. Nothing was sent.", "changed")); }
    if !shown["request"].is_string() { return Err(refused("This can only be answered in its own terminal. Nothing was sent.", "unsupported")); }
    // what it lets run isn't known whole: a no is all it can be given
    let no = shown["deny"].is_u64() && p["n"] == json!([shown["deny"]]) && p.get("text").is_none();
    if shown["kind"] != "question" && shown["whole"] != true && !no {
        return Err(refused("The whole request is shown only in its own terminal. Answer it there. Nothing was sent.", "unsupported"));
    }
    Ok(())
}

fn refused(error: &str, code: &str) -> Value { json!({"error": error, "code": code}) }

fn lost() -> Value { refused("The connection was lost. Nothing was sent.", "stream") }

fn maybe() -> Value { refused("The connection was lost on the way. Look whether it was done before you do it again.", "maybe") }

/// Whether it is known that nothing was done: then the same can be tried again.
fn nothing_was_sent(told: &Value) -> bool {
    matches!(told["code"].as_str(), Some("gone" | "changed" | "occupied" | "unsupported" | "stream"))
}

impl Server {
    fn handle(&self, stream: TcpStream) -> std::io::Result<()> {
        let Some(mut r) = http::Request::read(&stream)? else { return Ok(()) };
        let say = |status: u16, v: Value| http::reply(&stream, status, HEADERS, &v);
        // a page of any other address, by whatever name, is not this one
        if r.header("host") != self.host { return say(403, refused("Open the address mallee web printed.", "key")); }
        let api = r.path.starts_with("/api/");
        if !api {
            if r.method != "GET" { return say(405, json!({"error": "Only GET."})); }
            let page = ("", "text/html; charset=utf-8", PAGE);
            // a thread's own address is the page's as well
            let file = FILES.iter().find(|(path, ..)| *path == r.path).unwrap_or(&page);
            return http::send(&stream, 200, file.1, &format!("{HEADERS}Cache-Control: no-store\r\n"), file.2);
        }
        if !http::same(r.header("x-mallee-key"), &self.key) { return say(401, refused("Open the address mallee web printed.", "key")); }
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/api/stream") => self.stream(stream),
            ("POST", "/api/do") => {
                if r.header("origin") != format!("http://{}", self.host) { return say(403, json!({"error": "Another page asked for this."})); }
                if r.header("content-type").split(';').next() != Some("application/json") { return say(415, json!({"error": "Only JSON."})); }
                if r.len > BODY { return say(413, json!({"error": "This is too long to send."})); }
                match serde_json::from_slice::<Ask>(&r.body()?) {
                    Ok(ask) => say(200, self.ask(&ask)),
                    Err(e) => say(400, json!({"error": format!("Not a request: {e}")})),
                }
            }
            _ => say(404, json!({"error": "There is no such thing."})),
        }
    }

    fn ask(&self, ask: &Ask) -> Value {
        if !matches!(ask.method.as_str(), "say" | "interrupt" | "start" | "queue" | "answer") { return self.act(ask, ""); }
        let Some(key) = ask.key.as_deref().filter(|k| (8..=64).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')) else {
            return json!({"error": "Send a key of its own with each thing done."});
        };
        self.once(key, format!("{} {}", ask.method, ask.params), || self.act(ask, key))
    }

    /// Does what was asked under this key, once.
    fn once(&self, key: &str, what: String, act: impl FnOnce() -> Value) -> Value {
        let answer = {
            let mut done = self.done.lock().unwrap();
            let done = done.entry(key.into()).or_insert_with(|| Done { what: what.clone(), answer: Arc::default() });
            if done.what != what { return refused("That was asked for something else before. Nothing was sent.", "changed"); }
            done.answer.clone()
        };
        // (tried again while it is on its way, it waits here)
        let Ok(mut answer) = answer.lock() else { return maybe() };
        if let Some(told) = &*answer { return told.clone(); }
        let told = act();
        // a start is known by its key on disk too: asked again it goes on where it failed, and gives a thread that began
        if told.get("result").is_some() || !(what.starts_with("start ") || nothing_was_sent(&told)) { *answer = Some(told.clone()); }
        told
    }

    fn act(&self, ask: &Ask, key: &str) -> Value {
        let (method, p) = (ask.method.as_str(), &ask.params);
        if let Some(told) = self.words.asked(method, p, key) {
            return told.map_or_else(|e| json!({"error": e}), |told| json!({"result": told}));
        }
        let Some(mut params) = passed(method, p) else { return refused("Mallee in the browser can't do that yet.", "unsupported") };
        let Some(stream) = self.streams.lock().unwrap().get(&ask.stream).cloned() else { return lost() };
        let host = stream.host.get().map_or("", String::as_str);
        let machine = if method == "start" { &params["machine"] } else { &params["target"]["machine"] };
        if (method == "start" || !params["target"].is_null()) && machine != host {
            return refused("That is on another machine. Use Mallee in a terminal for it. Nothing was sent.", "unsupported");
        }
        let thread = p["thread"].as_str().unwrap_or("");
        match method {
            "open" => {
                if p["take"] == true { self.let_go(thread, &stream); }
                stream.ask(method, params, Some(json!({"event": "opened", "thread": thread})), false)
            }
            "home" => stream.ask(method, params, Some(json!({"event": "opened"})), false),
            "start" => {
                params["key"] = json!(key);
                stream.ask(method, params, None, true)
            }
            // a message that waited, with nobody there who pressed anything: only to the agent that was looked at, at rest
            "say" if let Some(queued) = p.get("queued") => {
                let id = queued.as_str().unwrap_or("");
                if params["target"].is_null() || p["steer"] == true { return refused("A message that waits goes only to an agent that runs and rests. Nothing was sent.", "gone"); }
                params["text"] = match self.words.take(thread, id, &params["target"]) {
                    Ok(text) => json!(text),
                    Err(e) => return refused(&e, "changed"),
                };
                let told = stream.ask(method, params, None, true);
                // (not written down, it stays held: never twice)
                let _ = self.words.settle(thread, id, &told);
                told
            }
            "say" => {
                // one at rest is told once its agent runs, and can still come back unsent: the page clears that draft
                let sent = (!params["target"].is_null()).then(|| params["text"].as_str().unwrap_or("").to_owned());
                let told = stream.ask(method, params, None, true);
                if let Some(text) = sent && told.get("result").is_some() {
                    let _ = self.words.sent(thread, &text);
                    // it can have had its new name meanwhile, and the draft with it
                    if let Some(now) = stream.thread.lock().unwrap().clone().filter(|now| now != thread) { let _ = self.words.sent(&now, &text); }
                }
                told
            }
            "answer" => {
                if let Err(why) = answers(&stream.asks.lock().unwrap(), p) { return why; }
                stream.ask(method, params, None, true)
            }
            _ => stream.ask(method, params, None, method == "interrupt"),
        }
    }

    /// Every other window that has this thread open lets it go, and is told.
    fn let_go(&self, thread: &str, mine: &Arc<Stream>) {
        let others: Vec<_> = self.streams.lock().unwrap().values().filter(|s| !Arc::ptr_eq(s, mine) && s.thread.lock().unwrap().as_deref() == Some(thread)).cloned().collect();
        for other in others { other.ask("home", json!({}), Some(json!({"event": "taken", "thread": thread})), false); }
    }

    /// A window's stream, for as long as the window reads it.
    fn stream(&self, socket: TcpStream) -> std::io::Result<()> {
        let name = http::key().map_err(std::io::Error::other)?;
        write!(&socket, "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\n{HEADERS}Cache-Control: no-store\r\nConnection: close\r\n\r\n")?;
        let started = {
            let mut streams = self.streams.lock().unwrap();
            if streams.len() >= WINDOWS {
                // (tried again by itself it would be refused for ever)
                Err(json!({"event": "over", "code": "windows", "error": format!("Mallee is open in {WINDOWS} windows already. Close one of them first.")}))
            } else {
                begin().map(|(child, stream)| { streams.insert(name.clone(), stream.clone()); (child, stream) }).map_err(|e| json!({"event": "over", "error": format!("Mallee could not start: {e}")}))
            }
        };
        let (mut child, stream) = match started {
            Ok(started) => started,
            Err(over) => return writeln!(&socket, "{over}"),
        };
        let (out, err) = (child.stdout.take().expect("piped"), alone::last_words(child.stderr.take().expect("piped")));
        // a window that reads slowly holds its child up, and nothing piles up here
        let (send, lines) = mpsc::sync_channel::<String>(64);
        std::thread::scope(|s| {
            // the window's end is seen at once: the next one can open the thread it had
            s.spawn(|| {
                let _ = socket.set_read_timeout(None);
                let _ = (&socket).read(&mut [0]);
                self.gone(&name, &stream);
            });
            s.spawn(|| {
                hear(&stream, out, &name, &self.words, send);
                self.gone(&name, &stream);
            });
            let mut write = |line: &str| (&socket).write_all(format!("{line}\n").as_bytes()).is_ok();
            loop {
                let ok = match lines.recv_timeout(STILL) {
                    Ok(line) => write(&line),
                    Err(mpsc::RecvTimeoutError::Timeout) => write(r#"{"event":"still"}"#),
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        ended(&mut child);
                        let said = err.read();
                        let why = said.lines().last().filter(|l| !l.trim().is_empty()).unwrap_or("Mallee stopped.");
                        write(&json!({"event": "over", "error": why}).to_string());
                        break;
                    }
                };
                if !ok { break; }
            }
            drop(lines);
            self.gone(&name, &stream);
            let _ = socket.shutdown(Shutdown::Both);
            ended(&mut child);
        });
        Ok(())
    }

    fn gone(&self, name: &str, stream: &Stream) {
        self.streams.lock().unwrap().remove(name);
        stream.stdin.lock().unwrap().take();
        stream.asked.lock().unwrap().clear();
    }
}

fn begin() -> Result<(Child, Arc<Stream>), String> {
    let exe = crate::executable().map_err(|e| e.to_string())?;
    // in a group of its own: ⌃C at the terminal, or closing it, ends `mallee web`, and the child by its stdin, once words
    // on their way are said. In the terminal's group they could stay half typed
    let mut child = Command::new(exe).args(["connect", "--koala", "--sessions"]).process_group(0)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let stream = Stream { stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1), host: OnceLock::new(), thread: Mutex::default(), asks: Mutex::default() };
    Ok((child, Arc::new(stream)))
}

/// Waits for a child whose stdin is closed. Never ended by force: words can be on their way to an agent.
fn ended(child: &mut Child) {
    let late = Instant::now() + Duration::from_secs(30);
    while Instant::now() < late {
        if !matches!(child.try_wait(), Ok(None)) { return; }
        std::thread::sleep(Duration::from_millis(50));
    }
    eprintln!("A closed window's process ({}) does not end. The thread it had can't be opened in the browser until it does.", child.id());
    let _ = child.wait();
}

/// All the child says, until it ends or nobody takes it.
fn hear(stream: &Stream, out: impl Read, name: &str, words: &Words, send: mpsc::SyncSender<String>) {
    let mut out = BufReader::new(out);
    let mut line = String::new();
    let mut first = true;
    loop {
        line.clear();
        if !matches!(out.read_line(&mut line), Ok(1..)) || !line.ends_with('\n') { return; }
        if std::mem::take(&mut first) {
            let host = serde_json::from_str::<Value>(&line).unwrap_or_default()["host"].take();
            let _ = stream.host.set(host.as_str().unwrap_or("").to_owned());
            let hello = json!({"event": "hello", "stream": name, "host": host, "version": env!("CARGO_PKG_VERSION")});
            // only this computer's threads
            if send.send(hello.to_string()).is_err() || !stream.tell(&json!({"id": 0, "method": "watch", "params": {"local": true, "changes": true}})) { return; }
            continue;
        }
        let Ok(head) = serde_json::from_str::<Line>(&line) else { continue };
        // (before the window hears of the new name and asks for what is kept under it)
        for t in head.threads.iter().flatten() { if let Some(was) = &t.was { let _ = words.moved(was, &t.thread); } }
        if head.event.as_deref() == Some("state") {
            if let (Some(now), Some(was)) = (&head.thread, &head.was) { let _ = words.moved(was, now); }
            *stream.thread.lock().unwrap() = head.thread;
            *stream.asks.lock().unwrap() = head.asks.unwrap_or_default();
        }
        let told = match (head.event.as_deref(), head.id) {
            (Some("home" | "agents" | "reset" | "turn" | "state" | "note" | "send_failed"), _) => line.trim_end().to_owned(),
            (None, Some(id)) => {
                let Some(asked) = stream.asked.lock().unwrap().remove(&id) else { continue };
                let mut answer: Value = serde_json::from_str(&line).unwrap_or_default();
                let done = answer.get("error").is_none();
                if let Some(a) = answer.as_object_mut() { a.remove("id"); }
                let _ = asked.answer.send(answer);
                // here, before anything of the thread
                let Some(opened) = asked.opened.filter(|_| done) else { continue };
                opened.to_string()
            }
            _ => continue,
        };
        if send.send(told).is_err() { return; }
    }
}

impl Stream {
    /// `opened`: the line for the stream once it is done. `acts`: not known to have come to nothing, it may have been done.
    fn ask(&self, method: &str, params: Value, opened: Option<Value>, acts: bool) -> Value {
        let (answer, answers) = mpsc::channel();
        let id = self.next.fetch_add(1, Relaxed);
        self.asked.lock().unwrap().insert(id, Asked { answer, opened });
        if !self.tell(&json!({"id": id, "method": method, "params": params})) {
            self.asked.lock().unwrap().remove(&id);
            return lost();
        }
        // (its answer can still come, and a thread open by then says so in the stream)
        answers.recv_timeout(if method == "start" { START } else { ANSWER }).unwrap_or_else(|e| match e {
            _ if acts => maybe(),
            mpsc::RecvTimeoutError::Timeout => json!({"error": "Mallee did not answer. Try again."}),
            mpsc::RecvTimeoutError::Disconnected => lost(),
        })
    }

    fn tell(&self, request: &Value) -> bool {
        self.stdin.lock().unwrap().as_mut().is_some_and(|to| to.write_all(format!("{request}\n").as_bytes()).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(dir: &std::path::Path) -> Server {
        Server { key: String::new(), host: String::new(), streams: Mutex::default(), words: Words { dir: dir.join("words"), run: "today".into() }, done: Mutex::default() }
    }

    #[test]
    fn what_is_done_is_done_once_and_what_came_to_nothing_can_be_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let server = server(dir.path());
        let times = std::sync::atomic::AtomicUsize::new(0);
        let once = |key: &str, what: &str, told: Value| server.once(key, what.into(), || { times.fetch_add(1, Relaxed); told });
        let through = json!({"result": {"through": 3}});
        assert_eq!(once("one-press", "say hello", through.clone()), through);
        assert_eq!(once("one-press", "say hello", json!({"error": "a second time"})), through);
        assert_eq!(once("one-press", "say goodbye", through.clone())["code"], "changed");
        assert_eq!(times.load(Relaxed), 1);
        // nobody knows, or it can be half typed: the same is never tried again
        for told in [maybe(), json!({"error": "The prompt changed after paste."})] {
            let key = format!("key-{}", times.load(Relaxed));
            assert_eq!(once(&key, "say hello", told.clone()), told);
            assert_eq!(once(&key, "say hello", through.clone()), told);
        }
        assert_eq!(times.load(Relaxed), 3);
        assert_eq!(once("three-press", "say hello", lost()), lost());
        assert_eq!(once("three-press", "say hello", through.clone()), through);
        assert_eq!(once("four-press", "start {}", maybe()), maybe());
        assert_eq!(once("four-press", "start {}", through.clone()), through, "its own key on disk says whether it began");

        // two at once: the second waits for the first, and does nothing
        std::thread::scope(|s| {
            let slow = || server.once("five-press", "say hello".into(), || { times.fetch_add(1, Relaxed); std::thread::sleep(Duration::from_millis(200)); through.clone() });
            let before = times.load(Relaxed);
            let (a, b) = (s.spawn(slow), s.spawn(slow));
            assert_eq!((a.join().unwrap(), b.join().unwrap()), (through.clone(), through.clone()));
            assert_eq!(times.load(Relaxed), before + 1);
        });
    }

    #[test]
    fn an_answer_is_to_what_was_shown_and_a_yes_only_to_all_of_it() {
        let shown = json!({"request": "r1", "prompt": "r1", "kind": "permission", "text": "Bash command", "options": ["Yes", "No"], "notes": [], "selected": 1,
            "multi": false, "ticked": [], "tabs": [], "tab": 0, "custom": false, "write_in": null, "asked_by": {"name": "", "agent": "claude"},
            "machine": "here", "cwd": "~/shop", "command": "npm test", "whole": true, "once": 1, "deny": 2});
        // as the page has it: nothing for null, and the agent's cursor may have moved
        let mut seen = shown.clone();
        seen.as_object_mut().unwrap().remove("write_in");
        seen["selected"] = json!(2);
        let code = |shown: &Value, seen: &Value, n: u64| answers(shown, &json!({"question": seen, "n": [n]})).err().map(|e| e["code"].as_str().unwrap().to_owned());
        assert_eq!((code(&shown, &seen, 1), code(&shown, &seen, 2)), (None, None));
        for (key, other) in [("request", json!("r2")), ("command", json!("rm -rf build")), ("command", Value::Null), ("cwd", json!("/")), ("kind", json!("question")),
            ("whole", json!(false)), ("options", json!(["No", "Yes"])), ("deny", json!(1))] {
            let mut seen = seen.clone();
            seen[key] = other;
            assert_eq!(code(&shown, &seen, 1).as_deref(), Some("changed"), "{key}");
        }
        assert_eq!(code(&Value::Null, &seen, 2).as_deref(), Some("changed"), "it is closed");

        let part = |change: &[(&str, Value)]| { let mut q = shown.clone(); for (k, v) in change { q[*k] = v.clone(); } q };
        let cut = part(&[("whole", json!(false))]);
        assert_eq!((code(&cut, &cut, 1).as_deref(), code(&cut, &cut, 2)), (Some("unsupported"), None), "only a no");
        let words = answers(&cut, &json!({"question": cut, "n": [2], "text": "yes"}));
        assert!(words.is_err() && answers(&cut, &json!({"question": cut, "text": "yes"})).is_err());
        let unsure = part(&[("whole", json!(false)), ("deny", Value::Null)]);
        assert!(code(&unsure, &unsure, 2).is_some());
        let drawn = part(&[("request", Value::Null)]);
        assert_eq!(code(&drawn, &drawn, 2).as_deref(), Some("unsupported"));
        let question = part(&[("kind", json!("question")), ("whole", Value::Null)]);
        assert_eq!(code(&question, &question, 1), None);

        let sent = passed("answer", &json!({"thread": "claude:c1", "question": {"request": "r1", "more": 1}, "n": [1], "prompt": true})).unwrap();
        assert_eq!((sent["question"].as_object().unwrap().len(), &sent["n"], sent.get("text"), sent.get("prompt")), (QUESTION.len(), &json!([1]), None, None));
        assert!(sent["question"].get("command").is_some_and(Value::is_null), "said to be missing");
    }

    #[test]
    fn a_request_is_passed_on_with_its_own_fields_alone() {
        let all = json!({"thread": "claude:c1", "text": "Hello", "steer": "yes", "prompt": true, "hand": true, "conv": "c2",
            "target": {"pane": "%1", "pid": 7, "agent": "claude", "conv": "c1", "machine": "box", "more": 1}});
        let target = json!({"pane": "%1", "pid": 7, "agent": "claude", "conv": "c1", "machine": "box"});
        assert_eq!(passed("say", &all).unwrap(), json!({"thread": "claude:c1", "target": target, "text": "Hello", "steer": false}));
        assert_eq!(passed("interrupt", &all).unwrap(), json!({"thread": "claude:c1", "target": target}));
        assert_eq!(passed("open", &all).unwrap(), json!({"thread": "claude:c1"}));
        for method in ["fix", "plan-start", "select", "new", "quit", "watch", "inbox-answer", "mode", ""] { assert!(passed(method, &all).is_none(), "{method}"); }
    }
}
