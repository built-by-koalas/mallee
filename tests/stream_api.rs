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
        Self::start(flag, false)
    }
    fn start(flag: &str, live: bool) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("ms-")
            .tempdir_in("/tmp")
            .unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mallee"));
        if !live {
            cmd.env(
                "PATH",
                std::env::join_paths(
                    std::iter::once(root.clone())
                        .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
                )
                .unwrap(),
            )
            .env("HOME", &root)
            .env("CLAUDE_CONFIG_DIR", root.join(".claude"))
            .env("CODEX_HOME", root.join(".codex"));
        }
        let mut child = cmd
            .args(["api", flag])
            .current_dir(&root)
            .env("XDG_CONFIG_HOME", &root)
            .env("XDG_DATA_HOME", &root)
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

use std::net::TcpStream;
use tungstenite::{Message, WebSocket};
struct Peer(WebSocket<TcpStream>);
impl Peer {
    fn raw(info: &Value) -> Self {
        let url = info["url"].as_str().unwrap();
        let stream =
            TcpStream::connect(url.trim_start_matches("ws://").trim_end_matches('/')).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(12)))
            .unwrap();
        Self(tungstenite::client(url, stream).unwrap().0)
    }
    fn open(info: &Value) -> Self {
        let mut p = Self::raw(info);
        p.0.send(Message::text(info["token"].as_str().unwrap().to_owned()))
            .unwrap();
        assert_eq!(p.next()["method"], "ready");
        p
    }
    fn next(&mut self) -> Value {
        let frame = self.0.read().unwrap();
        serde_json::from_str(frame.to_text().unwrap()).unwrap()
    }
    fn call(&mut self, method: &str, params: Value) -> Value {
        self.0
            .send(Message::text(request(method, params).to_string()))
            .unwrap();
        loop {
            let v = self.next();
            if v["id"] == 7 {
                assert!(v.get("error").is_none(), "{v}");
                return v["result"]["data"].clone();
            }
        }
    }
    fn sub(&mut self, topic: &str, after: Value) -> Value {
        self.call("subscribe", json!({"topics":[topic],"after":after}));
        let v = self.next();
        assert_eq!(v["method"], "changes");
        v["params"].clone()
    }
}
#[test]
fn authenticated_clients_replay_and_recover() {
    let h = Host::new("--ws");
    let info = h.next();
    let mut denied = Peer::raw(&info);
    denied.0.send(Message::text("wrong")).unwrap();
    assert!(denied.0.read().is_err());
    let mut a = Peer::open(&info);
    let mut b = Peer::open(&info);
    let snap = a.sub("git", Value::Null);
    assert_eq!(snap, b.sub("git", Value::Null));
    drop(b);
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&h.root)
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(h.root.join("file with spaces"), "one").unwrap();
    let first = a.next()["params"].clone();
    let mut c = Peer::open(&info);
    let replay = c.sub("git", snap["position"].clone());
    assert_eq!(first, replay);
    assert_eq!(replay["reset"], false);
    let mut pos = replay["position"].clone();
    pos["epoch"] = json!("retired");
    let fresh = c.sub("git", pos);
    assert_eq!(fresh["reset"], true);
    let mut update = fresh;
    for _ in 0..3 {
        if update["updates"][0]["data"]["files"]
            .as_array()
            .is_some_and(|files| files.iter().any(|f| f["path"] == "file with spaces"))
        {
            return;
        }
        update = c.next()["params"].clone();
    }
    panic!("missing change");
}

#[test]
#[ignore = "runs two paid provider turns with the signed-in Claude and Codex CLIs"]
fn live_gatherly_reconnect() {
    let h = Host::start("--ws", true);
    let info = h.next();
    let mut driver = Peer::open(&info);
    let toml = include_str!("../examples/apps/gatherly/mallee.toml")
        .replace("\"claude\"]", "\"claude\", \"codex\"]")
        .replace(
            "owner = \"Editor\", action = \"claude\"",
            "owner = \"Editor\", action = \"codex\"",
        );
    assert!(toml.contains("action = \"codex\""));
    driver.call(
        "call",
        json!({"op":"edit","revision":0,"edit":{"op":"save","source":toml}}),
    );
    driver.call(
        "call",
        json!({"op":"edit","revision":1,"edit":{"op":"install"}}),
    );
    let act = |action: Value| json!({"op":"act","app":"gatherly","action":action});
    driver.call("call",act(json!({"op":"create","id":"books","title":"Book Exchange","fields":{"facts":"Saturday at the library. Bring a book.","audience":"Neighbours"}})));
    let stamp = driver.call(
        "call",
        json!({"op":"preview","app":"gatherly","record":"books","factory":"announce"}),
    );
    let mut a = Peer::open(&info);
    let mut b = Peer::open(&info);
    let first = a.sub("workflows", Value::Null);
    assert_eq!(first, b.sub("workflows", Value::Null));
    for client in [&a, &b] {
        client
            .0
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(325)))
            .unwrap();
    }
    driver.call("call",act(json!({"op":"start","id":"books","factory":"announce","request":"one","stamp":stamp["stamp"]})));
    let mut position = first["position"].clone();
    let mut frames = [0, 0];
    let mut reconnected = false;
    loop {
        let update = a.next()["params"].clone();
        assert_eq!(update["reset"], false);
        let app = &update["updates"][0]["data"][0];
        let job = &app["state"]["records"][0]["runs"][0];
        let run = &job["run"];
        let step = run["at"].as_str().unwrap_or("");
        let preview = app["streams"]
            .as_object()
            .unwrap()
            .values()
            .next()
            .and_then(Value::as_str)
            .unwrap_or("");
        if !preview.is_empty() && matches!(step, "draft" | "edit") {
            frames[usize::from(step == "edit")] += 1;
            if !reconnected {
                drop(b);
                b = Peer::open(&info);
                b.0.get_ref()
                    .set_read_timeout(Some(Duration::from_secs(325)))
                    .unwrap();
                assert_eq!(b.sub("workflows", position), update);
                reconnected = true;
            } else {
                assert_eq!(b.next()["params"], update)
            }
        } else {
            assert_eq!(b.next()["params"], update)
        }
        position = update["position"].clone();
        eprintln!(
            "step {step}, preview {} bytes, state {}",
            preview.len(),
            run["state"]
        );
        assert_eq!(
            run["state"]["kind"] != "stopped",
            true,
            "{:?}",
            job["events"]
        );
        if !run["ask"].is_null() {
            assert_eq!(step, "approve", "{:?}", job["events"]);
            assert!(reconnected && frames.iter().all(|n| *n > 0), "{frames:?}");
            assert!(job["artifacts"].to_string().contains("Book Exchange"));
            let mut notices = Peer::open(&info);
            let n = notices.sub("notifications", Value::Null);
            assert_eq!(n["updates"][0]["data"][0]["key"], run["ask"]["key"]);
            // This disposable workflow only saves the copy locally.
            let decision =
                json!({"op":"decide","app":"gatherly","key":run["ask"]["key"],"pick":"approve"});
            let finished = driver.call("call", decision.clone());
            assert_eq!(finished["state"]["kind"], "finished", "{finished}");
            for observer in [&mut a, &mut b] {
                loop {
                    let event = observer.next();
                    let current = &event["params"]["updates"][0]["data"][0]["state"]["records"][0]
                        ["runs"][0]["run"];
                    if current["state"]["kind"] == "finished" {
                        assert_eq!(current["id"], run["id"]);
                        assert!(current["ask"].is_null());
                        break;
                    }
                }
            }
            assert_eq!(notices.next()["params"]["updates"][0]["data"], json!([]));
            driver
                .0
                .send(Message::text(request("call", decision).to_string()))
                .unwrap();
            assert_eq!(driver.next()["error"]["code"], -32000);
            eprintln!(
                "matching preview frames {frames:?}, saved, observers finished, duplicate refused"
            );
            break;
        }
    }
}

#[test]
fn files_outside_git_are_invalidated_twice() {
    let h = Host::new("--ws");
    let info = h.next();
    let mut p = Peer::open(&info);
    let initial = p.sub("files", Value::Null);
    assert_eq!(initial["updates"][0]["data"]["watching"], true);
    for data in ["one", "two"] {
        std::fs::write(h.root.join("chapter.txt"), data).unwrap();
        loop {
            let v = p.next();
            let files = &v["params"]["updates"][0]["data"];
            if files["rescan"] == true
                || files["paths"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("chapter.txt"))
            {
                break;
            }
        }
    }
    assert!(
        p.call("call", json!({"op":"files"}))
            .as_array()
            .unwrap()
            .contains(&json!("chapter.txt"))
    );
}

impl Peer {
    fn terminal(&mut self, action: Value) -> Value {
        self.call("call", json!({"op":"terminal","action":action}))
    }
    fn attach(&mut self, tab: &Value) -> Value {
        let conn =
            self.terminal(json!({"op":"attach","tab":tab,"cols":96,"rows":30}))["connection"]
                .clone();
        self.call("watch_terminal", json!({"connection":conn}));
        conn
    }
    fn see(&mut self, word: &str) {
        let mut raw = vec![];
        for _ in 0..64 {
            let v = self.next();
            assert_eq!(v["method"], "output");
            assert_eq!(v["params"]["closed"], false);
            raw.extend(
                STANDARD
                    .decode(v["params"]["data"].as_str().unwrap())
                    .unwrap(),
            );
            if String::from_utf8_lossy(&raw).contains(word) {
                return;
            }
        }
        panic!("missing {word}");
    }
}

#[test]
fn clients_can_leave_and_return_to_the_same_program() {
    let h = Host::new("--ws");
    let info = h.next();
    let mut a = Peer::open(&info);
    let mut b = Peer::open(&info);
    let tab=a.terminal(json!({"op":"launch","argv":["/bin/sh","-c","echo online; n=0; while read x; do n=$((n+1)); echo output-$n-$x; done"]}))["id"].clone();
    let conn = a.attach(&tab);
    b.attach(&tab);
    a.see("online");
    b.see("online");
    a.terminal(json!({"op":"write","connection":conn,"seq":0,"data":STANDARD.encode("first\r")}));
    b.see("output-1-first");
    drop(a);
    drop(b);
    let mut c = Peer::open(&info);
    let conn = c.attach(&tab);
    c.see("output-1-first");
    c.terminal(json!({"op":"resize","connection":conn,"seq":0,"cols":100,"rows":32}));
    c.terminal(json!({"op":"write","connection":conn,"seq":1,"data":STANDARD.encode("second\r")}));
    c.see("output-2-second");
    c.terminal(json!({"op":"terminate","tab":tab}));
    loop {
        if c.next()["params"]["closed"] == true {
            break;
        }
    }
}

#[test]
fn standalone_agent_prompt_points_to_live_tab() {
    use std::os::unix::fs::PermissionsExt;
    let h = Host::new("--ws");
    let script = h.root.join("codex");
    std::fs::write(&script,"#!/bin/sh\nprintf '  Which colour?\\n\\n› 1. Red\\n  2. Blue\\n\\n  Press enter to confirm or esc to cancel\\n'\nexec sleep 10\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let info = h.next();
    let mut observer = Peer::open(&info);
    observer.sub("notifications", Value::Null);
    let mut driver = Peer::open(&info);
    let tab = driver.call("call", json!({"op":"agent","provider":"codex"}));
    assert_eq!(tab["provider"], "codex");
    let notice = observer.next();
    let prompt = &notice["params"]["updates"][0]["data"][0];
    assert_eq!(prompt["tab"], tab["id"]);
    assert_eq!(prompt["options"], json!(["Red", "Blue"]));
    driver.terminal(json!({"op":"terminate","tab":tab["id"]}));
    assert_eq!(observer.next()["params"]["updates"][0]["data"], json!([]));
}

#[test]
fn workspace_observer_can_refresh_documents_without_polling() {
    let h = Host::start("--ws", false);
    let info = h.next();
    let mut a = Peer::open(&info);
    let mut b = Peer::open(&info);
    let first = b.sub("workspace", Value::Null);
    let old = &first["updates"][0]["data"]["documents"];
    assert!(old.is_string());
    a.call(
        "call",
        json!({"op":"note","action":{"op":"write","slug":"shared","base":0,"body":"available"}}),
    );
    loop {
        let next = b.next();
        if next["params"]["updates"][0]["data"]["documents"]
            .as_str()
            .is_some_and(|d| old != d)
        {
            break;
        }
    }
    let read = b.call(
        "call",
        json!({"op":"note","action":{"op":"read","slug":"shared","peek":true}}),
    );
    assert_eq!(read["note"]["body"], "available", "{read}");
}

#[test]
fn sidebar_fold_invalidates_only_its_project_on_workspace() {
    let mut host = Host::new("--rpc");
    let config = host.root.join("mallee");
    let other = host.root.join("shop");
    let second = host.root.join("notes-app");
    for dir in [&config, &other, &second] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(
        config.join("projects"),
        format!("{}\n{}\n", other.display(), second.display()),
    )
    .unwrap();
    std::fs::write(config.join("tui.toml"), "new-layout = true\n").unwrap();
    host.call("subscribe", json!({"topics":["workspace"]}));
    let project = other.to_str().unwrap();
    let unchanged = second.to_str().unwrap();
    let snapshot = |host: &Host| loop {
        let event = host.next();
        let revisions = &event["params"]["updates"][0]["data"]["side_revisions"];
        if revisions[project].is_string() {
            break revisions.clone();
        }
    };
    let before = snapshot(&host);
    host.call(
        "call",
        json!({"op":"side_set","fold":[format!("project:{project}"),true]}),
    );
    let after = snapshot(&host);
    assert_ne!(before[project], after[project]);
    assert!(before[unchanged].is_string());
    assert_eq!(before[unchanged], after[unchanged]);
}

#[test]
fn watched_story_matches_a_fresh_read_and_pages_by_id() {
    let mut h = Host::new("--rpc");
    let config = h.root.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("tui.toml"), "new-layout=true").unwrap();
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
    let log = dir.join(format!("{id}.jsonl"));
    let root = h.root.clone();
    let write = |text: &str| {
        let user = json!({"sessionId":id,"type":"user","timestamp":"2026-12-10T10:00:00Z","cwd":root,"message":{"role":"user","content":"hello"}});
        let agent = json!({"sessionId":id,"type":"assistant","timestamp":"2026-12-10T10:00:01Z","cwd":root,"message":{"id":"a","role":"assistant","content":[{"type":"text","text":text}]}});
        std::fs::write(&log, format!("{user}\n{agent}\n")).unwrap();
    };
    write("partial");
    let of = json!({"kind":"thread","agent":"claude","id":id,"cwd":root});
    let initial = h.call("watch_story", json!({"of":of,"limit":60}));
    assert_eq!(initial["items"][0]["body"]["text"], "hello");
    assert_eq!(initial["items"][1]["body"]["parts"][0]["data"], "partial");
    write("partial reply");
    let change = h.next();
    assert_eq!(change["method"], "story");
    let delta = &change["params"]["items"];
    assert_eq!(delta.as_array().unwrap().len(), 1);
    assert_eq!(delta[0]["id"], initial["items"][1]["id"]);
    let page = h.call("call", json!({"op":"story","of":of,"limit":1}));
    assert_eq!(page["data"]["items"], *delta);
    assert_eq!(page["data"]["more"], true);
    let old = h.call(
        "call",
        json!({"op":"story","of":of,"limit":1,"before":delta[0]["id"]}),
    );
    assert_eq!(old["data"]["items"][0], initial["items"][0]);
    assert_eq!(old["data"]["more"], false);
}

#[test]
fn news_only_reaches_the_last_window_and_never_replays() {
    let h = Host::new("--ws");
    let info=h.next();
    let config=h.root.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("tui.toml"),"new-layout=true").unwrap();
    let mut driver=Peer::open(&info);
    let mut first=Peer::open(&info);
    let mut last=Peer::open(&info);
    for window in [&mut first,&mut last] {
        window.call("call",json!({"op":"looks","thread":"elsewhere"}));
        window.sub("notifications",Value::Null);
    }
    driver.call("call",json!({"op":"edit","revision":0,"edit":{"op":"save","source":include_str!("../examples/apps/brief/mallee.toml")}}));
    driver.call("call",json!({"op":"edit","revision":1,"edit":{"op":"install"}}));
    let act=|action:Value|json!({"op":"act","app":"brief","action":action});
    driver.call("call",act(json!({"op":"create","id":"topic","title":"Test","fields":{}})));
    let stamp=driver.call("call",json!({"op":"preview","app":"brief","record":"topic","factory":"summarize"}));
    let s=driver.call("call",act(json!({"op":"start","id":"topic","factory":"summarize","request":"start","stamp":stamp["stamp"]})));
    let r=&s["records"][0]["runs"][0]["run"];
    let s=driver.call("call",act(json!({"op":"submit","id":"topic","run":r["id"],"revision":r["revision"],"output":"Source: here"})));
    let ask=&s["records"][0]["runs"][0]["run"]["ask"];
    let mut pending=Value::Null;
    for window in [&mut first,&mut last] {
        let change=window.next()["params"].clone();
        assert_eq!(change["updates"][0]["topic"],"notifications");
        pending=change["position"].clone();
    }
    let news=last.next()["params"]["updates"][0].clone();
    assert_eq!(news["topic"],"news");
    assert_eq!(news["data"][0]["opens"]["run"],r["id"]);
    drop(last);
    let mut back=Peer::open(&info);
    back.call("call",json!({"op":"looks","thread":"elsewhere"}));
    back.call("subscribe",json!({"topics":["notifications"],"after":pending}));
    driver.call("call",json!({"op":"decide","app":"brief","key":ask["key"],"pick":"approve"}));
    for window in [&mut first,&mut back] {
        let cleared=window.next()["params"]["updates"][0].clone();
        assert_eq!(cleared,json!({"topic":"notifications","data":[]}));
    }
}
