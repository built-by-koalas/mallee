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
use std::sync::{Arc, Mutex, atomic::{AtomicU64, Ordering::Relaxed}, mpsc};
use std::time::{Duration, Instant};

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

/// A browser keeps six connections to one address, and each window's stream holds one.
const WINDOWS: usize = 4;
const BODY: usize = 1 << 20;
/// A line at least this often, by which the page knows that it is still connected.
const STILL: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(30);

struct Server {
    key: String,
    /// 127.0.0.1 and its port, as the page's own requests name it
    host: String,
    streams: Mutex<HashMap<String, Arc<Stream>>>,
}

/// A window's child, and what it was asked.
struct Stream {
    /// None once the window is gone: the child then lets its thread go and ends
    stdin: Mutex<Option<ChildStdin>>,
    asked: Mutex<HashMap<u64, Asked>>,
    next: AtomicU64,
}

struct Asked {
    answer: mpsc::Sender<Value>,
    /// of `open` and `home`: the line that comes in the stream where the thread changes
    opened: Option<Value>,
}

/// A line of the child's: an answer, or an event.
#[derive(Deserialize)]
struct Line { id: Option<u64>, event: Option<String> }

#[derive(Deserialize)]
struct Ask {
    stream: String,
    method: String,
    #[serde(default)]
    params: Value,
}

/// mallee web [--no-open]: serves until ⌃C. The agents go on after it.
pub fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a != "--no-open") { return Err("mallee web [--no-open]".into()); }
    crate::mux::missing()?;
    let (listener, port) = http::listen(7447..7467)?;
    let server = Server { key: http::key()?, host: format!("127.0.0.1:{port}"), streams: Mutex::default() };
    // behind the #, so that it is in no request
    let url = format!("http://{}/#k={}", server.host, server.key);
    println!("Mallee: {url}\n(If the browser shows nothing, open this address. ⌃C to stop; your agents go on)");
    if args.is_empty() && let Err(e) = http::open_browser(&url) { eprintln!("The browser could not be opened: {e}"); }
    http::answer(&listener, move |stream| server.handle(stream));
    Ok(())
}

/// What is passed on of a request, with only the fields it has. None: not a method of the page's.
fn passed(method: &str, p: &Value) -> Option<Value> {
    match method {
        "open" => Some(json!({"thread": p["thread"]})),
        "home" | "places" => Some(json!({})),
        _ => None,
    }
}

fn refused(error: &str, code: &str) -> Value { json!({"error": error, "code": code}) }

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
        let Some(params) = passed(&ask.method, &ask.params) else { return refused("Mallee in the browser can't do that yet.", "unsupported") };
        let Some(stream) = self.streams.lock().unwrap().get(&ask.stream).cloned() else { return refused("The connection was lost. Nothing was sent.", "stream") };
        let opened = match ask.method.as_str() {
            "open" => Some(json!({"event": "opened", "thread": params["thread"]})),
            "home" => Some(json!({"event": "opened"})),
            _ => None,
        };
        let (answer, answers) = mpsc::channel();
        let id = stream.next.fetch_add(1, Relaxed);
        stream.asked.lock().unwrap().insert(id, Asked { answer, opened });
        if !stream.tell(&json!({"id": id, "method": ask.method, "params": params})) {
            stream.asked.lock().unwrap().remove(&id);
            return refused("The connection was lost. Nothing was sent.", "stream");
        }
        // (its answer can still come, and a thread open by then says so in the stream)
        answers.recv_timeout(ANSWER).unwrap_or_else(|e| match e {
            mpsc::RecvTimeoutError::Timeout => json!({"error": "Mallee did not answer. Try again."}),
            mpsc::RecvTimeoutError::Disconnected => refused("The connection was lost.", "stream"),
        })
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
                hear(&stream, out, &name, send);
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
    let stream = Stream { stdin: Mutex::new(child.stdin.take()), asked: Mutex::default(), next: AtomicU64::new(1) };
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
fn hear(stream: &Stream, out: impl Read, name: &str, send: mpsc::SyncSender<String>) {
    let mut out = BufReader::new(out);
    let mut line = String::new();
    let mut first = true;
    loop {
        line.clear();
        if !matches!(out.read_line(&mut line), Ok(1..)) || !line.ends_with('\n') { return; }
        if std::mem::take(&mut first) {
            let host = serde_json::from_str::<Value>(&line).unwrap_or_default()["host"].take();
            let hello = json!({"event": "hello", "stream": name, "host": host, "version": env!("CARGO_PKG_VERSION")});
            // only this computer's threads
            if send.send(hello.to_string()).is_err() || !stream.tell(&json!({"id": 0, "method": "watch", "params": {"local": true, "changes": true}})) { return; }
            continue;
        }
        let Ok(head) = serde_json::from_str::<Line>(&line) else { continue };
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
    fn tell(&self, request: &Value) -> bool {
        self.stdin.lock().unwrap().as_mut().is_some_and(|to| to.write_all(format!("{request}\n").as_bytes()).is_ok())
    }
}
