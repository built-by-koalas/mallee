//! `mallee web`: who is answered, what is never shown, and a window's stream from the list to a thread at rest.
//! With a home and a tmux of the test's own; no agent is there to be started.
#[path = "../src/no_tmux.rs"]
mod no_tmux;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// claude's box: what is typed there and what was sent with Enter, done at once. "run …" asks for leave first,
/// and "late …" doesn't read the answer before there is a file `reads`.
const AGENT: &str = r#"#!/usr/bin/env python3
import json, os, re, subprocess, sys, time, tty
from pathlib import Path
home, typed = Path.home(), ""
kept = next((home / ".claude/projects").glob("*/c1.jsonl"))
tty.setraw(0)
os.write(1, b"\033[?2004h")
def tag(key, value): subprocess.run(["tmux", "set", "-p", "-t", os.environ["TMUX_PANE"], "@mallee_" + key, value], check=True)
def write(role, *content):
    with kept.open("a") as f: print(json.dumps(dict(type=role, cwd=os.getcwd(), sessionId="c1", version="2.1.355", message=dict(role=role, model="opus", content=content))), file=f)
def show(text): os.write(1, ("\033[2J\033[H" + text).replace("\n", "\r\n").encode())
def draw(): show(f"──────────\n❯ {typed}\n──────────\n? for shortcuts")
def run(command, late=False):
    write("assistant", dict(type="tool_use", id="t1", name="Bash", input=dict(command=command)))
    tag("permission", command)
    tag("state", "asks")
    show("─" * 100 + f"\n Bash command\n\n   {command}\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. Yes, and don't ask again\n   3. No\n\n Esc to cancel")
    while late and not (home / "reads").exists(): time.sleep(.05)
    with (home / "keys").open("ab", buffering=0) as f: f.write(os.read(0, 1))
    write("user", dict(type="tool_result", tool_use_id="t1", content="ok"))
(home / "typed").touch()
draw()
while got := os.read(0, 65536):
    with (home / "typed").open("ab") as f: f.write(got)
    for part in re.split(r"(\033\[20[01]~|\r)", got.decode()):
        if part == "\r":
            words, typed = typed, ""
            with (home / "sent").open("a") as f: print(words, file=f)
            tag("state", "busy")
            write("user", dict(type="text", text=words))
            if words.startswith("run "): run(words[4:])
            if words.startswith("late "): run(words[5:], late=True)
            write("assistant", dict(type="text", text="Done: " + words))
            tag("state", "done")
        elif not part.startswith("\033"): typed += part
    draw()
"#;

/// This mallee, as run in a terminal of the shop, with nothing of the person's.
fn mallee(dir: &std::path::Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_mallee"));
    c.args(args).current_dir(dir.join("shop")).env("HOME", dir).env("MALLEE_MUX", "tmux").env("MALLEE_MUX_TMUX_SOCKET", dir.join("mux")).env("TMUX_TMPDIR", dir)
        .env("PATH", format!("{}:{}", dir.join("bin").display(), std::env::var("PATH").unwrap())).env("DISPLAY", ":9");
    for k in ["TMUX", "TMUX_PANE", "SSH_CONNECTION", "SSH_TTY", "CLAUDE_CONFIG_DIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"] { c.env_remove(k); }
    c
}

struct Web { dir: PathBuf, mallee: Child, host: String, key: String, _temp: tempfile::TempDir }

impl Drop for Web {
    fn drop(&mut self) {
        // (one a test began itself, too)
        let mut stop = mallee(&self.dir, &["web", "stop"]);
        let _ = within("mallee web stop", move || stop.output());
        let _ = self.mallee.kill();
        let _ = self.mallee.wait();
        let _ = Command::new("tmux").arg("-S").arg(self.dir.join("mux")).arg("kill-server").output();
    }
}

impl Web {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        for d in ["bin", "shop"] { std::fs::create_dir(dir.join(d)).unwrap(); }
        std::fs::write(dir.join("bin/agent"), AGENT).unwrap();
        std::fs::set_permissions(dir.join("bin/agent"), std::fs::Permissions::from_mode(0o700)).unwrap();
        for program in ["open", "xdg-open", "claude"] {
            let file = dir.join("bin").join(program);
            std::fs::write(&file, format!("#!/bin/sh\necho \"$*\" >> \"$HOME/ran-{program}\"\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let shop = dir.join("shop");
        let slug: String = shop.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let kept = dir.join(".claude/projects").join(slug);
        std::fs::create_dir_all(&kept).unwrap();
        let line = |role: &str, content: Value| json!({"type": role, "cwd": shop, "sessionId": "c1", "timestamp": "2026-12-01T10:00:00Z", "message": {"role": role, "content": content}}).to_string();
        std::fs::write(kept.join("c1.jsonl"), format!("{}\n{}\n", line("user", json!("Fix the empty search")), line("assistant", json!([{"type": "text", "text": "<script>alert(1)</script> is fixed"}])))).unwrap();
        assert!(Command::new("git").args(["init", "-q"]).arg(&shop).status().unwrap().success());
        // the server by itself, so that the test has its process
        let mut mallee = mallee(&dir, &["web", "--serve"]).process_group(0).stdout(Stdio::piped()).spawn().unwrap();
        let mut out = BufReader::new(mallee.stdout.take().unwrap());
        let said = within("the server's first line", move || { let mut said = String::new(); out.read_line(&mut said).map(|_| said) }).unwrap().unwrap();
        assert_eq!(said, "ready\n");
        let mut web = Self { host: String::new(), key: String::new(), dir, mallee, _temp: temp };
        let (host, code) = web.address(&[]);
        web.host = host;
        let (status, told) = web.enter(&code);
        assert_eq!(status, 200, "{told}");
        web.key = told["key"].as_str().unwrap().into();
        web
    }

    /// `mallee web … --no-open`: the host and the code of the address it prints.
    fn address(&self, args: &[&str]) -> (String, String) {
        let out = output(mallee(&self.dir, &[&["web"], args, &["--no-open"]].concat()));
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let (host, code) = said.lines().next().and_then(|l| l.strip_prefix("Mallee: http://")).and_then(|a| a.split_once("/#c=")).unwrap_or_else(|| panic!("{out:?}"));
        (host.into(), code.into())
    }

    fn enter(&self, code: &str) -> (u16, Value) {
        let (status, said) = self.status(&format!("POST /api/enter HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nContent-Type: application/json", self.host), &json!({"code": code}).to_string());
        (status, serde_json::from_str(said.split_once("\r\n\r\n").unwrap().1).unwrap())
    }

    fn send(&self, head: &str, body: &str) -> TcpStream {
        let mut s = TcpStream::connect(&self.host).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        s.write_all(format!("{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        s
    }

    fn tmux(&self, args: &[&str]) -> String {
        let out = Command::new("tmux").arg("-S").arg(self.dir.join("mux")).args(["-f", "/dev/null"]).args(args).env("HOME", &self.dir).env_remove("TMUX").output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// The tmux session mallee keeps the shop's agents in: a pane in one of any other name is no agent of this folder.
    fn session(&self) -> String { mallee::tmux::session(self.dir.join("shop").to_str().unwrap()) }

    /// The kept thread's agent, running in a pane as mallee starts one.
    fn agent(&self) {
        let (shop, agent, session) = (self.dir.join("shop"), self.dir.join("bin/agent"), self.session());
        let pane = self.tmux(&["new-session", "-dP", "-F", "#{pane_id}", "-s", &session, "-x", "120", "-y", "40", "-c", shop.to_str().unwrap(), agent.to_str().unwrap()]);
        self.tmux(&["set", "-t", &session, "@mallee", "1"]);
        for (key, value) in [("@mallee", "1"), ("@mallee_started", "1"), ("@mallee_space", session.as_str()), ("@mallee_agent", "claude"), ("@mallee_session", "c1"), ("@mallee_state", "done")] {
            self.tmux(&["set", "-p", "-t", &pane, key, value]);
        }
        soon("the agent did not start", || self.tmux(&["capture-pane", "-pt", &pane]).contains('❯') && self.dir.join("typed").exists());
    }

    /// The windows' processes, each with its group.
    fn children(&self) -> Vec<(String, String)> {
        let all = Command::new("ps").args(["-ax", "-o", "ppid=", "-o", "pid=", "-o", "pgid=", "-o", "args="]).output().unwrap().stdout;
        String::from_utf8_lossy(&all).lines().filter(|l| l.contains("connect --koala")).filter_map(|l| {
            let mut n = l.split_whitespace();
            (n.next()? == self.mallee.id().to_string()).then_some((n.next()?.to_owned(), n.next()?.to_owned()))
        }).collect()
    }

    /// The status, and all that was said.
    fn status(&self, head: &str, body: &str) -> (u16, String) {
        let mut said = String::new();
        self.send(head, body).read_to_string(&mut said).unwrap();
        (said.split(' ').nth(1).and_then(|n| n.parse().ok()).unwrap_or(0), said)
    }

    fn call(&self, stream: &Value, method: &str, params: Value) -> Value { self.press(stream, method, params, None) }

    /// Something the person does, under this key.
    fn press(&self, stream: &Value, method: &str, params: Value, key: Option<&str>) -> Value {
        let head = format!("POST /api/do HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nX-Mallee-Key: {1}\r\nContent-Type: application/json", self.host, self.key);
        let (status, said) = self.status(&head, &json!({"stream": stream, "method": method, "params": params, "key": key}).to_string());
        assert_eq!(status, 200, "{said}");
        serde_json::from_str(said.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    fn window(&self) -> Window {
        let head = format!("GET /api/stream HTTP/1.1\r\nHost: {}\r\nX-Mallee-Key: {}", self.host, self.key);
        let mut lines = BufReader::new(self.send(&head, ""));
        let mut line = String::new();
        while line != "\r\n" { line.clear(); assert!(lines.read_line(&mut line).unwrap() > 0); }
        Window(lines, vec![])
    }
}

fn soon(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..150 {
        if ok() { return; }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("{what}");
}

/// What `f` gives, or what was waited for after a minute: nothing here may wait without an end.
fn within<T: Send + 'static>(what: &str, f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || tell.send(f()));
    told.recv_timeout(LATE).map_err(|_| format!("{what}: nothing after {LATE:?}"))
}

const LATE: Duration = Duration::from_secs(60);

fn output(mut c: Command) -> std::process::Output { within(&format!("{c:?}"), move || c.output()).unwrap().unwrap() }

#[track_caller]
fn ended(child: &mut Child) -> std::process::ExitStatus {
    let late = Instant::now() + LATE;
    loop {
        if let Some(status) = child.try_wait().unwrap() { return status; }
        assert!(Instant::now() < late, "{} doesn't end", child.id());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A window's stream, and what it said.
struct Window(BufReader<TcpStream>, Vec<String>);

impl Window {
    /// The next line that is no sign of life. Those go on for ever, so that no read ends by itself.
    #[track_caller]
    fn next(&mut self) -> Value {
        let late = Instant::now() + LATE;
        loop {
            let mut line = String::new();
            let read = self.0.read_line(&mut line);
            assert!(matches!(read, Ok(1..)) && Instant::now() < late, "{read:?}. The last it said: {:#?}", &self.1[self.1.len().saturating_sub(8)..]);
            let told: Value = serde_json::from_str(&line).unwrap();
            if told["event"] != "still" {
                self.1.push(line.chars().take(1500).collect());
                return told;
            }
        }
    }

    #[track_caller]
    fn until(&mut self, ok: impl Fn(&Value) -> bool) -> Value {
        let late = Instant::now() + LATE;
        loop {
            let line = self.next();
            if ok(&line) { return line; }
            assert!(Instant::now() < late, "not among what it said: {:#?}", &self.1[self.1.len().saturating_sub(8)..]);
        }
    }
}

#[test]
fn only_its_own_page_with_the_key_is_answered_and_the_key_is_in_no_ones_arguments() {
    let web = Web::new();
    let (host, key) = (&web.host, &web.key);
    let own = format!("Host: {host}\r\nOrigin: http://{host}\r\nX-Mallee-Key: {key}\r\nContent-Type: application/json");
    let ask = json!({"stream": "x", "method": "home", "params": {}}).to_string();
    let post = |headers: &str| web.status(&format!("POST /api/do HTTP/1.1\r\n{headers}"), &ask).0;
    assert_eq!(post(&own), 200);
    let port = host.rsplit(':').next().unwrap();
    for (from, to, status) in [
        (format!("Host: {host}"), "Host: shop.example".to_owned(), 403),
        (format!("Host: {host}"), format!("Host: localhost:{port}"), 403),
        (format!("Origin: http://{host}\r\n"), String::new(), 403),
        (format!("Origin: http://{host}"), "Origin: http://127.0.0.1:3000".into(), 403),
        (format!("X-Mallee-Key: {key}\r\n"), String::new(), 401),
        (key.clone(), "0".repeat(key.len()), 401),
        ("application/json".into(), "text/plain".into(), 415),
    ] {
        assert_eq!(post(&own.replace(&from, &to)), status, "{from} -> {to}");
    }
    let (status, long) = web.status(&format!("POST /api/do HTTP/1.1\r\n{own}"), &"a".repeat(3 << 20));
    assert!(status == 413 && long.contains("too long"), "{status}: {long}");
    let get = |path: &str, headers: &str| web.status(&format!("GET {path} HTTP/1.1\r\n{headers}"), "");
    for path in ["/", "/app.js", "/t/claude:c1", "/api/stream"] {
        assert_eq!(get(path, &format!("Host: shop.example:{port}\r\nX-Mallee-Key: {key}")).0, 403, "{path}");
    }
    assert_eq!(get("/api/stream", &format!("Host: {host}")).0, 401);
    assert_eq!(get(&format!("/api/stream?k={key}"), &format!("Host: {host}")).0, 401, "never in the address of a request");
    assert_eq!(get("/api/stream", &format!("Host: {host}\r\nOrigin: http://127.0.0.1:3000\r\nX-Mallee-Key: {key}")).0, 403);
    let (status, page) = get("/t/claude:c1", &format!("Host: {host}"));
    assert_eq!(status, 200);
    for said in ["default-src 'none'", "frame-ancestors 'none'", "nosniff", "no-referrer", "no-store", "<!doctype html>"] { assert!(page.contains(said), "{said}: {page}"); }
    assert!(!page.contains(key.as_str()) && !page.to_lowercase().contains("access-control"));

    // the same is asked of who has no key yet
    let (_, code) = web.address(&["claude:c1"]);
    let enter = |headers: &str, code: &str| web.status(&format!("POST /api/enter HTTP/1.1\r\n{headers}"), &json!({"code": code}).to_string()).0;
    let bare = own.replace(&format!("X-Mallee-Key: {key}\r\n"), "");
    for (headers, code, status) in [
        (bare.replace(&format!("Origin: http://{host}\r\n"), ""), code.as_str(), 403),
        (bare.replace(&format!("Origin: http://{host}"), "Origin: http://127.0.0.1:3000"), &code, 403),
        (bare.replace("application/json", "text/plain"), &code, 415),
        (bare.clone(), "", 401),
        (bare.clone(), key.as_str(), 401),
    ] { assert_eq!(enter(&headers, code), status, "{headers}"); }
    assert_eq!(web.enter(&code), (200, json!({"key": key, "thread": "claude:c1"})));
    assert_eq!(web.enter(&code).0, 401, "good once");

    // the browser was given a file, which only this person can read
    let opens = mallee(&web.dir, &["web"]).stdout(Stdio::piped()).spawn().unwrap();
    let ran = web.dir.join(if cfg!(target_os = "macos") { "ran-open" } else { "ran-xdg-open" });
    let given = (0..100).find_map(|_| {
        std::thread::sleep(Duration::from_millis(50));
        std::fs::read_to_string(&ran).ok().filter(|s| s.ends_with('\n'))
    }).expect("no browser was opened");
    assert!(!given.contains(key.as_str()), "{given}");
    let file = PathBuf::from(given.trim());
    let leads = std::fs::read_to_string(&file).unwrap();
    let code = leads.split_once(&format!("http://{host}/#c=")).unwrap().1.split('"').next().unwrap();
    let mode = |p: &std::path::Path| p.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
    // as it comes there, all is said; one that can't read the file never does, and the person is told the address
    assert_eq!(web.enter(code).0, 200);
    let said = |opens: Child| { let out = within("mallee web", move || opens.wait_with_output()).unwrap().unwrap(); (out.status.success(), String::from_utf8(out.stdout).unwrap()) };
    let (done, told) = said(opens);
    assert!(done && told.contains("is open in the browser") && !told.contains("http") && !file.exists(), "{told}");
    let (done, told) = said(mallee(&web.dir, &["web"]).stdout(Stdio::piped()).spawn().unwrap());
    let code = told.split_once(&format!("http://{host}/#c=")).unwrap_or_else(|| panic!("{told}")).1.lines().next().unwrap();
    assert!(done && web.enter(code).0 == 200, "{told}");
}

#[test]
fn there_is_one_server_which_goes_on_until_it_is_stopped() {
    let mut web = Web::new();
    let dir = web.dir.clone();
    let runs = |args: &[&str]| { let out = output(mallee(&dir, args)); (out.status.success(), String::from_utf8(out.stdout).unwrap()) };
    let mode = |f: &str| std::fs::metadata(dir.join(".config/mallee/web").join(f)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(""), 0o700);
    assert_eq!(web.address(&[]).0, web.host, "it is the one that runs");
    let mut window = web.window();
    window.next();
    assert!(runs(&["web", "stop"]).1.contains("is stopped"));
    let over = window.until(|v| v["event"] == "over");
    assert_eq!(over["code"], "stopped");
    assert!(ended(&mut web.mallee).success());
    assert_eq!(runs(&["web", "stop"]), (true, "Mallee in the browser is not running.\n".into()));

    // two at once begin one, and what they were run from is gone already
    let hosts = std::thread::scope(|s| { let two = [0; 2].map(|_| s.spawn(|| web.address(&[]).0)); two.map(|t| t.join().unwrap()) });
    assert_eq!(hosts[0], hosts[1]);
    let (host, code) = web.address(&[]);
    assert_eq!(host, hosts[0]);
    web.host = host;
    assert_eq!(web.enter("not it").0, 401);
    let old = std::mem::take(&mut web.key);
    let (status, told) = web.enter(&code);
    web.key = told["key"].as_str().unwrap().into();
    assert!(status == 200 && web.key != old);
    // stopped from the page
    let mut window = web.window();
    let stream = window.next()["stream"].clone();
    assert_eq!(web.call(&stream, "stop", json!({})), json!({"result": true}));
    assert_eq!(window.until(|v| v["event"] == "over")["code"], "stopped");
    soon("the server is still there", || TcpStream::connect(&web.host).is_err());
}

#[test]
fn a_window_gets_the_list_then_a_thread_and_can_do_nothing_more() {
    let web = Web::new();
    let mut window = web.window();
    let hello = window.next();
    assert_eq!((hello["event"].as_str(), hello["version"].as_str()), (Some("hello"), Some(env!("CARGO_PKG_VERSION"))));
    let stream = &hello["stream"];
    let listed = |v: &Value| v["event"] == "home" && v["threads"].as_array().is_some_and(|t| t.iter().any(|t| t["thread"] == "claude:c1"));
    let list = window.until(listed);
    assert_eq!(list["threads"][0]["title"], "Fix the empty search");
    for method in ["fix", "plan-start", "select", "new", "quit", "watch"] {
        assert_eq!(web.call(stream, method, json!({"thread": "claude:c1", "text": "x"}))["code"], "unsupported", "{method}");
    }
    assert_eq!(web.call(&json!("another"), "home", json!({}))["code"], "stream");
    let there = json!({"machine": "elsewhere", "project": web.dir.join("shop"), "agent": "claude", "model": "", "effort": "", "text": "Fix the cart"});
    assert_eq!(web.press(stream, "start", there, Some("start-there"))["code"], "unsupported", "only this computer");
    assert_eq!(web.call(stream, "open", json!({"thread": "claude:nobody"}))["code"], "gone");

    // of the one refused nothing was said; of this one first that it is open
    assert_eq!(web.call(stream, "open", json!({"thread": "claude:c1"})), json!({"result": true}));
    assert_eq!(window.until(|v| v["event"] == "opened"), json!({"event": "opened", "thread": "claude:c1"}));
    // (its state comes before its words)
    let state = window.until(|v| v["event"] == "state" && v["thread"] == "claude:c1");
    assert!(state["target"].is_null() && state["asks"].is_null());
    let said = window.until(|v| v["turn"]["kind"] == "said");
    assert_eq!(said["turn"]["text"], "<script>alert(1)</script> is fixed", "as it was written: the page shows it as text");
    let asked_for_a_start = std::fs::read_to_string(web.dir.join("ran-claude")).unwrap_or_default();
    assert!(!asked_for_a_start.contains("--resume"), "looking starts nobody: {asked_for_a_start}");

    // asked at once, each is told its own
    std::thread::scope(|s| {
        let (there, nobody) = (s.spawn(|| web.call(stream, "open", json!({"thread": "claude:c1"}))), s.spawn(|| web.call(stream, "open", json!({"thread": "claude:nobody"}))));
        let (there, nobody) = (there.join().unwrap(), nobody.join().unwrap());
        assert_eq!(there, json!({"result": true}));
        // (gone, or that another was opened: whichever came first)
        assert!(nobody["error"].is_string() && nobody.get("result").is_none(), "{nobody}");
    });

    // its child ends with it
    let left = |n: usize| soon(&format!("not {n} children"), || web.children().len() == n);
    left(1);
    drop(window);
    left(0);
    let windows: Vec<Window> = (0..3).map(|_| { let mut w = web.window(); assert_eq!(w.next()["event"], "hello"); w }).collect();
    let mut one_more = web.window();
    let over = one_more.next();
    assert_eq!((&over["event"], &over["code"]), (&json!("over"), &json!("windows")));
    drop(windows);
    left(0);
}

#[test]
fn a_running_agent_is_one_windows_at_a_time_and_nothing_is_typed_to_it() {
    let mut web = Web::new();
    web.agent();
    let live = |w: &mut Window| {
        let hello = w.next();
        w.until(|v| v["event"] == "home" && v["threads"].as_array().is_some_and(|t| t.iter().any(|t| t["thread"] == "claude:c1" && t["live"] == true)));
        hello["stream"].clone()
    };
    let (mut one, mut two) = (web.window(), web.window());
    let (first, second) = (live(&mut one), live(&mut two));
    let open = |stream: &Value| web.call(stream, "open", json!({"thread": "claude:c1"}));
    // a phone of an older mallee has it, then a mallee in some terminal, whose program has any name: beside that it opens
    let pane = web.tmux(&["list-panes", "-t", &web.session(), "-F", "#{pane_id}"]);
    let mut other = Command::new("sleep").arg("120").spawn().unwrap();
    let owner = other.id().to_string();
    for tag in ["@mallee_follower", "@mallee_phone"] { web.tmux(&["set", "-p", "-t", &pane, tag, &owner]); }
    assert_eq!(open(&first)["code"], "occupied");
    web.tmux(&["set", "-pu", "-t", &pane, "@mallee_phone"]);
    assert_eq!(open(&first), json!({"result": true}));
    assert_eq!(web.tmux(&["show", "-pqv", "-t", &pane, "@mallee_follower"]), owner, "it stays the terminal's");
    let _ = other.kill();
    let _ = other.wait();
    let state = one.until(|v| v["event"] == "state" && v["thread"] == "claude:c1");
    assert!(state["target"].is_object(), "{state}");
    assert_eq!(open(&second)["code"], "occupied");
    drop(one);
    soon("it is still the first window's", || open(&second)["result"] == true);

    // what is sent to the group, as ⌃C is, reaches mallee web alone. The window's process ends by its stdin.
    // (not -INT itself, which a test run started with & has ignored)
    // (the first window's process can still be ending)
    soon("the first window's process is left", || web.children().len() == 1);
    let children = web.children();
    assert_eq!(children.len(), 1, "{children:?}");
    let (child, group) = &children[0];
    assert_eq!(child, group, "in a group of its own");
    assert!(Command::new("kill").args(["-TERM", "--", &format!("-{}", web.mallee.id())]).status().unwrap().success());
    ended(&mut web.mallee);
    soon("the window's process is left", || !Command::new("kill").args(["-0", child]).stderr(Stdio::null()).status().unwrap().success());
    assert_eq!(std::fs::read_to_string(web.dir.join("typed")).unwrap(), "", "looking types nothing");
}

/// tmux that answers nothing about the agent for `$HOME/blind` seconds after a paste; at the first look in that time,
/// or else right before the Enter, `$HOME/play` happens. (Without a control client each look is a tmux of its own.)
const BLIND: &str = r#"#!/bin/sh
case " $* " in
  *" -C "*) exit 1;;
  *" paste-buffer "*) REAL "$@"; r=$?; echo $(($(date +%s) + $(cat "$HOME/blind"))) > "$HOME/until"; exit $r;;
  *" if-shell "*Enter*) if mv "$HOME/play" "$HOME/played" 2>/dev/null; then . "$HOME/played"; fi;;
  *" list-panes "*|*" show-options "*|*" display "*|*" display-message "*|*" capture-pane "*)
    if [ -e "$HOME/until" ] && [ $(date +%s) -lt $(cat "$HOME/until") ]; then
      if mv "$HOME/play" "$HOME/played" 2>/dev/null; then . "$HOME/played"; fi
      exit 1
    fi;;
esac
exec REAL "$@"
"#;

#[test]
fn words_pasted_while_tmux_does_not_answer_go_once_or_are_said_to_stand_there() {
    let real = Command::new("sh").args(["-c", "command -v tmux"]).output().unwrap();
    let real = String::from_utf8(real.stdout).unwrap();
    // unseen for a moment; for longer than is waited; and in that moment: it asks, someone types on after the words, or
    // sends them and begins their own. Seen all the while: it asks between the last look and the Enter, or that step fails.
    // What the agent was sent then, and what stands in its box.
    for (blind, play, went, left) in [
        ("3", "", 1, "❯"), ("60", "", 0, "❯ Fix the cart"), ("3", "TMUX set -p -t PANE @mallee_state asks", 0, "❯ Fix the cart"),
        ("3", "TMUX send-keys -t PANE -l ' and mine'", 0, "❯ Fix the cart and mine"),
        ("3", "TMUX send-keys -t PANE -l '?'", 0, "❯ Fix the cart?"),
        ("3", "TMUX send-keys -t PANE Enter; sleep .5; TMUX send-keys -t PANE -l 'half a'", 1, "❯ half a"),
        ("0", "TMUX set -p -t PANE @mallee_state asks", 0, "❯ Fix the cart"), ("0", "TMUX set -p -t PANE @mallee_permission another", 0, "❯ Fix the cart"),
        ("0", "exit 1", 0, "❯ Fix the cart"),
    ] {
        let web = Web::new();
        web.agent();
        let pane = web.tmux(&["list-panes", "-a", "-F", "#{pane_id}"]);
        std::fs::write(web.dir.join("blind"), blind).unwrap();
        let tmux = format!("{} -S '{}'", real.trim(), web.dir.join("mux").display());
        std::fs::write(web.dir.join("play"), play.replace("TMUX", &tmux).replace("PANE", &pane)).unwrap();
        std::fs::write(web.dir.join("bin/tmux"), BLIND.replace("REAL", real.trim())).unwrap();
        std::fs::set_permissions(web.dir.join("bin/tmux"), std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut window = web.window();
        let stream = window.next()["stream"].clone();
        window.until(|v| v["event"] == "home" && v["threads"].as_array().is_some_and(|t| t.iter().any(|t| t["thread"] == "claude:c1" && t["live"] == true)));
        assert_eq!(web.call(&stream, "open", json!({"thread": "claude:c1"})), json!({"result": true}));
        let target = window.until(|v| v["event"] == "state" && v["target"].is_object())["target"].clone();
        let told = web.press(&stream, "say", json!({"thread": "claude:c1", "text": "Fix the cart", "target": target}), Some("say-blind"));
        assert!(web.dir.join("until").exists(), "it was never blind: {told}");
        let sent = || std::fs::read_to_string(web.dir.join("sent")).unwrap_or_default();
        if play.is_empty() && blind == "3" {
            assert!(told["result"].is_object(), "{told}");
            soon("it did not arrive", || sent() == "Fix the cart\n");
        } else {
            assert!(told["code"].is_null() && told["error"].as_str().is_some_and(|e| e.contains("may already be in Terminal") && e.contains("didn't press Enter") == (play != "exit 1") && !e.contains("Nothing was sent")), "{told}");
        }
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(sent(), "Fix the cart\n".repeat(went), "{blind} {play}");
        let screen = web.tmux(&["capture-pane", "-p", "-t", &pane]);
        assert!(screen.lines().any(|l| l.trim_end() == left), "{blind} {play}: {screen}");
    }
}

#[test]
fn words_reach_the_agent_once_and_those_that_wait_go_in_their_turn() {
    let web = Web::new();
    web.agent();
    let mut window = web.window();
    let stream = window.next()["stream"].clone();
    window.until(|v| v["event"] == "home" && v["threads"].as_array().is_some_and(|t| t.iter().any(|t| t["thread"] == "claude:c1" && t["live"] == true)));
    assert_eq!(web.call(&stream, "open", json!({"thread": "claude:c1"})), json!({"result": true}));
    let target = window.until(|v| v["event"] == "state" && v["target"].is_object())["target"].clone();
    let sent = || std::fs::read_to_string(web.dir.join("sent")).unwrap_or_default();
    let say = |text: &str, target: &Value| json!({"thread": "claude:c1", "text": text, "target": target});

    assert!(web.call(&stream, "say", say("No key", &target))["error"].is_string());
    let (mut other, mut there) = (target.clone(), target.clone());
    (other["pid"], there["machine"]) = (json!(1), json!("elsewhere"));
    let gone = web.press(&stream, "say", say("To another", &other), Some("say-other"));
    assert_eq!(gone["code"], "gone");
    assert_eq!(web.press(&stream, "say", say("To another machine", &there), Some("say-there"))["code"], "unsupported");
    assert_eq!(sent(), "");

    web.call(&stream, "draft", json!({"thread": "claude:c1", "text": "Fix the cart"}));
    let first = web.press(&stream, "say", say("Fix the cart", &target), Some("say-first"));
    assert!(first["result"].is_object(), "{first}");
    let mut again = say("Fix the cart", &target);
    again["n"] = json!(2);
    assert_eq!(web.press(&stream, "say", again, Some("say-first")), first, "the same press with a later draft");
    soon("it did not arrive", || sent() == "Fix the cart\n");

    // a second one waits, also for another window, and goes once
    assert_eq!(web.press(&stream, "queue", json!({"thread": "claude:c1", "text": "Then the search", "target": target}), Some("wait-first")), json!({"result": {"id": "wait-first"}}));
    let kept = || web.call(&json!("any"), "kept", json!({"thread": "claude:c1"}))["result"].clone();
    let mut now = kept();
    assert!(now["sent"][0].as_object_mut().unwrap().remove("age").is_some_and(|age| age.is_u64()));
    assert_eq!(now, json!({"draft": "", "queue": [{"id": "wait-first", "text": "Then the search"}], "sent": [
        {"key": "say-other", "text": "To another", "seen": 0, "failed": gone["error"]},
        {"key": "say-first", "text": "Fix the cart", "seen": 0, "through": first["result"]["through"]}]}));
    let at_rest = web.press(&stream, "say", json!({"thread": "claude:c1", "queued": "wait-first"}), Some("send-rest"));
    assert_eq!(at_rest["code"], "gone", "it starts no agent");
    let go = |key: &str| web.press(&stream, "say", json!({"thread": "claude:c1", "target": target, "queued": "wait-first"}), Some(key));
    window.until(|v| v["turn"]["text"] == "Done: Fix the cart");
    // (until its screen was looked at again as well)
    std::thread::sleep(Duration::from_secs(3));
    let told = go("send-first");
    assert!(told["result"].is_object(), "{told}");
    soon("it did not arrive", || sent() == "Fix the cart\nThen the search\n");
    assert_eq!(kept()["queue"], json!([]));
    assert_eq!(go("send-again")["code"], "changed", "never a second time");

    // a permission: nothing but the question shown is answered, and once
    window.until(|v| v["turn"]["text"] == "Done: Then the search");
    std::thread::sleep(Duration::from_secs(3));
    let told = web.press(&stream, "say", say("run npm test", &target), Some("say-run-first"));
    assert!(told["result"].is_object(), "{told}");
    let asks = window.until(|v| v["asks"]["request"].is_string() && v["asks"]["whole"] == true)["asks"].clone();
    assert_eq!((asks["kind"].as_str(), asks["command"].as_str(), asks["deny"].as_u64()), (Some("permission"), Some("npm test"), Some(3)), "{asks}");
    let answer = |question: &Value, key: &str| web.press(&stream, "answer", json!({"thread": "claude:c1", "target": target, "question": question, "n": [1]}), Some(key));
    let keys = || std::fs::read_to_string(web.dir.join("keys")).unwrap_or_default();
    let mut other = asks.clone();
    other["command"] = json!("npm start");
    assert_eq!(answer(&other, "yes-other")["code"], "changed");
    other.as_object_mut().unwrap().remove("command");
    assert_eq!(answer(&other, "yes-blind")["code"], "changed", "shown without its command");
    assert_eq!(keys(), "");
    let yes = answer(&asks, "yes-first");
    assert_eq!(yes, json!({"result": true}));
    assert_eq!(answer(&asks, "yes-first"), yes, "the same press again");
    let no = web.press(&stream, "answer", json!({"thread": "claude:c1", "target": target, "question": asks, "n": [3]}), Some("yes-first"));
    assert_eq!(no["code"], "changed", "{no}");
    window.until(|v| v["turn"]["text"] == "Done: run npm test");
    assert_eq!(answer(&asks, "yes-later")["code"], "changed");
    assert_eq!(keys(), "1");
    assert_eq!(sent().lines().count(), 3, "and nothing was typed besides");

    // an agent that hasn't read its answer yet gets no second one, which its next question would take
    std::thread::sleep(Duration::from_secs(3));
    let told = web.press(&stream, "say", say("late npm ci", &target), Some("say-late-one"));
    assert!(told["result"].is_object(), "{told}");
    let late = window.until(|v| v["asks"]["command"] == "npm ci" && v["asks"]["request"].is_string() && v["asks"]["whole"] == true)["asks"].clone();
    // (it may say that the question still stands)
    let first = answer(&late, "late-first");
    assert!(first["code"].is_null(), "{first}");
    let presses = std::cell::Cell::new(0);
    soon("it is not said that it may be there", || {
        presses.set(presses.get() + 1);
        let told = answer(&late, &format!("late-again-{}", presses.get()));
        assert!(told["result"].is_null(), "{told}");
        told["code"] == "answered"
    });
    std::fs::write(web.dir.join("reads"), "").unwrap();
    window.until(|v| v["turn"]["text"] == "Done: late npm ci");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((keys().as_str(), std::fs::read_to_string(web.dir.join("typed")).unwrap().ends_with("late npm ci\u{1b}[201~\r")), ("11", true), "one key, and nothing after it");

    // "Use it here"
    let mut two = web.window();
    let second = two.next()["stream"].clone();
    two.until(|v| v["event"] == "home" && v["threads"].as_array().is_some_and(|t| t.iter().any(|t| t["live"] == true)));
    assert_eq!(web.call(&second, "open", json!({"thread": "claude:c1"}))["code"], "occupied");
    assert_eq!(web.call(&second, "open", json!({"thread": "claude:c1", "take": true})), json!({"result": true}));
    assert_eq!(window.until(|v| v["event"] == "taken"), json!({"event": "taken", "thread": "claude:c1"}));
    two.until(|v| v["event"] == "opened");
    assert_eq!(web.press(&stream, "say", say("From the first", &target), Some("say-late"))["code"], "changed", "the first window has it no more");
}
