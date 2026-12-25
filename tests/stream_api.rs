#[path = "../src/no_tmux.rs"]
mod no_tmux;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};
struct Host {
    child: Child,
    lines: mpsc::Receiver<String>,
    root: std::path::PathBuf,
    _dir: tempfile::TempDir,
}
impl Drop for Host {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}
impl Host {
    fn new(flag: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("ms-")
            .tempdir_in("/tmp")
            .unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_mallee"))
            .args(["api", flag])
            .current_dir(&root)
            .env("HOME", &root)
            .env("XDG_CONFIG_HOME", &root)
            .env("XDG_DATA_HOME", &root)
            .env("CLAUDE_CONFIG_DIR", root.join(".claude"))
            .env("CODEX_HOME", root.join(".codex"))
            .env("TMUX_TMPDIR", &root)
            .env("MALLEE_MUX_TMUX_SOCKET", root.join("mux"))
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            root,
            _dir: dir,
        }
    }
    fn next(&self) -> Value {
        serde_json::from_str(&self.lines.recv_timeout(Duration::from_secs(10)).unwrap()).unwrap()
    }
    fn call(&mut self, method: &str, params: Value) -> Value {
        writeln!(
            self.child.stdin.as_mut().unwrap(),
            "{}",
            request(method, params)
        )
        .unwrap();
        loop {
            let v = self.next();
            if v["id"] == 7 {
                assert!(v.get("error").is_none(), "{v}");
                return v["result"].clone();
            }
        }
    }
}
fn request(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":7,"method":method,"params":params})
}
#[test]
fn push_without_read_requests() {
    let mut h = Host::new("--rpc");
    h.call("subscribe", json!({"topics":["git"]}));
    let snap = h.next();
    assert_eq!(snap["params"]["reset"], true);
    assert_eq!(snap["params"]["updates"][0]["topic"], "git");
    let slug: String = h
        .root
        .to_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let dir = h.root.join(".claude/projects").join(slug);
    std::fs::create_dir_all(&dir).unwrap();
    let id = "917280ba-a850-45d3-950b-5943e1436548";
    let mut log = std::fs::File::create(dir.join(format!("{id}.jsonl"))).unwrap();
    let turn = |text: &str| json!({"sessionId":id,"type":"user","timestamp":"2026-12-10T10:00:00Z","cwd":h.root,"message":{"role":"user","content":text}});
    writeln!(log, "{}", turn("hello")).unwrap();
    let key = json!({"agent":"claude","id":id,"cwd":h.root});
    let next = turn("again");
    let initial = h.call("watch_thread", key);
    assert_eq!(initial["turns"][0]["text"], "hello");
    writeln!(log, "{next}").unwrap();
    let update = h.next();
    assert_eq!(update["method"], "turns");
    assert!(update["params"]["turns"].to_string().contains("again"));
    let terminal = |action: Value| json!({"op":"terminal","action":action});
    let tab = h.call(
        "call",
        terminal(json!({"op":"launch","argv":["/bin/sh","-c","printf ready; exec sleep 8"]})),
    )["data"]["id"]
        .clone();
    let conn = h.call(
        "call",
        terminal(json!({"op":"attach","tab":tab,"cols":80,"rows":24})),
    )["data"]["connection"]
        .clone();
    h.call("watch_terminal", json!({"connection":conn}));
    let mut raw = vec![];
    for i in 0..32 {
        let v = h.next();
        assert_eq!(v["method"], "output");
        assert_eq!(v["params"]["seq"], i);
        raw.extend(
            STANDARD
                .decode(v["params"]["data"].as_str().unwrap())
                .unwrap(),
        );
        if String::from_utf8_lossy(&raw).contains("ready") {
            break;
        }
    }
    h.call("call", terminal(json!({"op":"terminate","tab":tab})));
    assert!(String::from_utf8_lossy(&raw).contains("ready"));
}
