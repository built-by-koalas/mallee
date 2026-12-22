//! `mallee web`: who is answered, what is never shown, and a window's stream from the list to a thread at rest.
//! With a home and a tmux of the test's own; no agent is there to be started.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Web { dir: PathBuf, mallee: Child, host: String, key: String, _temp: tempfile::TempDir }

impl Drop for Web {
    fn drop(&mut self) {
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
        for program in ["open", "xdg-open", "claude"] {
            let file = dir.join("bin").join(program);
            std::fs::write(&file, format!("#!/bin/sh\necho \"$*\" >> \"$HOME/ran-{program}\"\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let shop = dir.join("shop");
        let slug: String = shop.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let kept = dir.join(".claude/projects").join(slug);
        std::fs::create_dir_all(&kept).unwrap();
        let line = |role: &str, text: &str| json!({"type": role, "cwd": shop, "sessionId": "c1", "timestamp": "2026-12-01T10:00:00Z", "message": {"role": role, "content": text}}).to_string();
        std::fs::write(kept.join("c1.jsonl"), format!("{}\n{}\n", line("user", "Fix the empty search"), line("assistant", "<script>alert(1)</script> is fixed"))).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_mallee"));
        c.arg("web").current_dir(&shop).env("HOME", &dir).env("MALLEE_MUX", "tmux").env("MALLEE_MUX_TMUX_SOCKET", dir.join("mux")).env("TMUX_TMPDIR", &dir)
            .env("PATH", format!("{}:{}", dir.join("bin").display(), std::env::var("PATH").unwrap())).stdout(Stdio::piped());
        for k in ["TMUX", "TMUX_PANE", "CLAUDE_CONFIG_DIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"] { c.env_remove(k); }
        assert!(Command::new("git").args(["init", "-q"]).arg(&shop).status().unwrap().success());
        let mut mallee = c.spawn().unwrap();
        let mut said = String::new();
        BufReader::new(mallee.stdout.as_mut().unwrap()).read_line(&mut said).unwrap();
        let (host, key) = said.trim().strip_prefix("Mallee: http://").and_then(|a| a.split_once("/#k=")).unwrap_or_else(|| panic!("{said}"));
        Self { host: host.into(), key: key.into(), dir, mallee, _temp: temp }
    }

    fn send(&self, head: &str, body: &str) -> TcpStream {
        let mut s = TcpStream::connect(&self.host).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        write!(s, "{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        s
    }

    /// The status, and all that was said.
    fn status(&self, head: &str, body: &str) -> (u16, String) {
        let mut said = String::new();
        self.send(head, body).read_to_string(&mut said).unwrap();
        (said.split(' ').nth(1).and_then(|n| n.parse().ok()).unwrap_or(0), said)
    }

    fn call(&self, stream: &Value, method: &str, params: Value) -> Value {
        let head = format!("POST /api/do HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nX-Mallee-Key: {1}\r\nContent-Type: application/json", self.host, self.key);
        let (status, said) = self.status(&head, &json!({"stream": stream, "method": method, "params": params}).to_string());
        assert_eq!(status, 200, "{said}");
        serde_json::from_str(said.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    fn window(&self) -> Window {
        let head = format!("GET /api/stream HTTP/1.1\r\nHost: {}\r\nX-Mallee-Key: {}", self.host, self.key);
        let mut lines = BufReader::new(self.send(&head, ""));
        let mut line = String::new();
        while line != "\r\n" { line.clear(); assert!(lines.read_line(&mut line).unwrap() > 0); }
        Window(lines)
    }
}

struct Window(BufReader<TcpStream>);

impl Window {
    /// The next line that is no sign of life.
    fn next(&mut self) -> Value {
        loop {
            let mut line = String::new();
            assert!(self.0.read_line(&mut line).unwrap() > 0, "the stream ended");
            let line: Value = serde_json::from_str(&line).unwrap();
            if line["event"] != "still" { return line; }
        }
    }

    fn until(&mut self, ok: impl Fn(&Value) -> bool) -> Value {
        loop { let line = self.next(); if ok(&line) { return line; } }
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

    // the browser was given a file, which only this person can read
    let ran = web.dir.join(if cfg!(target_os = "macos") { "ran-open" } else { "ran-xdg-open" });
    let given = (0..100).find_map(|_| {
        std::thread::sleep(Duration::from_millis(50));
        std::fs::read_to_string(&ran).ok().filter(|s| s.ends_with('\n'))
    }).expect("no browser was opened");
    assert!(!given.contains(key.as_str()), "{given}");
    let file = PathBuf::from(given.trim());
    assert!(std::fs::read_to_string(&file).unwrap().contains(&format!("http://{host}/#k={key}")));
    let mode = |p: &std::path::Path| p.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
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
    for method in ["say", "answer", "interrupt", "start", "fix", "plan-start", "select", "new", "quit", "watch"] {
        assert_eq!(web.call(stream, method, json!({"thread": "claude:c1", "text": "x"}))["code"], "unsupported", "{method}");
    }
    assert_eq!(web.call(&json!("another"), "home", json!({}))["code"], "stream");
    assert_eq!(web.call(stream, "open", json!({"thread": "claude:nobody"}))["code"], "gone");

    // of the one refused nothing was said; of this one first that it is open
    assert_eq!(web.call(stream, "open", json!({"thread": "claude:c1"})), json!({"result": true}));
    assert_eq!(window.until(|v| v["event"] == "opened"), json!({"event": "opened", "thread": "claude:c1"}));
    let said = window.until(|v| v["turn"]["kind"] == "said");
    assert_eq!(said["turn"]["text"], "<script>alert(1)</script> is fixed", "as it was written: the page shows it as text");
    let state = window.until(|v| v["event"] == "state" && v["thread"] == "claude:c1");
    assert!(state["target"].is_null() && state["asks"].is_null());
    let asked_for_a_start = std::fs::read_to_string(web.dir.join("ran-claude")).unwrap_or_default();
    assert!(!asked_for_a_start.contains("--resume"), "looking starts nobody: {asked_for_a_start}");

    // its child ends with it, and with mallee web all of them
    let children = || String::from_utf8(Command::new("pgrep").args(["-P", &web.mallee.id().to_string(), "-f", "connect --koala"]).output().unwrap().stdout).unwrap().lines().count();
    let soon = |n: usize| (0..100).any(|_| children() == n || { std::thread::sleep(Duration::from_millis(100)); false });
    assert!(soon(1));
    drop(window);
    assert!(soon(0), "a window that is gone keeps no child");
    let windows: Vec<Window> = (0..4).map(|_| { let mut w = web.window(); assert_eq!(w.next()["event"], "hello"); w }).collect();
    let mut one_more = web.window();
    assert_eq!(one_more.next()["event"], "over");
    drop(windows);
    assert!(soon(0));
}
