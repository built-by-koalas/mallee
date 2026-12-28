#[path = "../src/no_tmux.rs"]
mod no_tmux;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
};
struct Client(Child, BufReader<ChildStdout>);
impl Drop for Client {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}
impl Client {
    fn new(root: &Path) -> Self {
        Self::at(root, root)
    }
    fn at(root: &Path, home: &Path) -> Self {
        let mut c = Command::new(env!("CARGO_BIN_EXE_mallee"))
            .arg("api")
            .current_dir(root)
            .env("HOME", home)
            .env("CLAUDE_CONFIG_DIR", home.join(".claude"))
            .env("CODEX_HOME", home.join(".codex"))
            .env(
                "PATH",
                std::env::join_paths(
                    [home.to_owned(), home.join("bin")]
                        .into_iter()
                        .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
                )
                .unwrap(),
            )
            .env("SHELL", "/bin/sh")
            .env("XDG_CONFIG_HOME", home)
            .env("XDG_DATA_HOME", home)
            .env("MALLEE_MUX_TMUX_SOCKET", home.join("private"))
            .env("TMUX_TMPDIR", home)
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .stdout(Stdio::piped())
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(c.stdout.take().unwrap());
        Self(c, out)
    }
    fn request(&mut self, command: Value) -> Value {
        writeln!(
            self.0.stdin.as_mut().unwrap(),
            "{}",
            json!({"version":1,"id":17,"command":command})
        )
        .unwrap();
        let mut line = String::new();
        self.1.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap_or_else(|_| panic!("{line}"));
        assert_eq!(v["id"], 17);
        v
    }
    fn call(&mut self, c: Value) -> Value {
        let v = self.request(c);
        assert!(v.get("result").is_some(), "{v}");
        serde_json::from_value::<mallee::api::Response>(v.clone()).unwrap();
        v["result"]["data"].clone()
    }
    fn term(&mut self, a: Value) -> Value {
        self.call(json!({"op":"terminal","action":a}))
    }
    fn wait(&mut self, conn: &Value, word: &str) {
        let mut bytes = vec![];
        for _ in 0..60 {
            let data = self.term(json!({"op":"read","connection":conn,"wait_ms":100}));
            bytes.extend(STANDARD.decode(data["data"].as_str().unwrap()).unwrap());
            if String::from_utf8_lossy(&bytes).contains(word) {
                return;
            }
            if data["closed"] == true {
                break;
            }
        }
        panic!("missing {word}: {}", String::from_utf8_lossy(&bytes));
    }
}
struct Guard(Client, Value);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self
            .0
            .request(json!({"op":"terminal","action":{"op":"terminate","tab":self.1}}));
    }
}

#[test]
fn two_clients_reconnect_and_drive_one_agent() {
    let dir = tempfile::Builder::new()
        .prefix("ma-")
        .tempdir_in("/tmp")
        .unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut a = Client::new(&root);
    let mut b = Client::new(&root);
    assert_eq!(a.call(json!({"op":"hello"}))["version"], 1);
    assert_eq!(
        b.request(json!({"op":"unknown"}))["error"]["code"],
        "invalid_request"
    );
    let first = a.call(json!({"op":"sync"}));
    let before = b.call(json!({"op":"sync"}));
    assert_eq!(first["cursor"], before["cursor"]);
    let edit = json!({"op":"edit","revision":0,"edit":{"op":"save","source":include_str!("../examples/apps/brief/mallee.toml")}});
    a.call(edit.clone());
    assert_eq!(b.request(edit)["error"]["code"], "rejected");
    let sim = b.call(json!({"op":"simulate","revision":1}));
    assert_eq!(sim["records"][0]["id"], "sample");
    a.call(json!({"op":"edit","revision":1,"edit":{"op":"install"}}));
    let delta = b.call(json!({"op":"sync","cursor":first["cursor"]}));
    assert_eq!(delta["apps"][0]["manifest"]["id"], "brief");
    assert!(delta["workspace"].is_null());
    let act = |action: Value| json!({"op":"act","app":"brief","action":action});
    a.call(act(
        json!({"op":"create","id":"topic","title":"Test","fields":{}}),
    ));
    let stamp =
        b.call(json!({"op":"preview","app":"brief","record":"topic","factory":"summarize"}));
    let s=a.call(act(json!({"op":"start","id":"topic","factory":"summarize","request":"start","stamp":stamp["stamp"]})));
    let r = &s["records"][0]["runs"][0]["run"];
    let s=b.call(act(json!({"op":"submit","id":"topic","run":r["id"],"revision":r["revision"],"output":"Source: here"})));
    let key = &s["records"][0]["runs"][0]["run"]["ask"]["key"];
    let accept = json!({"op":"decide","app":"brief","key":key,"pick":"approve"});
    a.call(accept.clone());
    assert!(b.request(accept).get("error").is_some());
    let tab=a.term(json!({"op":"launch","argv":["/bin/sh","-c","echo READY; while read -r msg; do echo reply-$msg; done"]}))["id"].clone();
    let _guard = Guard(Client::new(&root), tab.clone());
    let attach = json!({"op":"attach","tab":tab,"cols":100,"rows":30});
    let conn = a.term(attach.clone())["connection"].clone();
    a.wait(&conn, "READY");
    a.term(json!({"op":"write","connection":conn,"seq":0,"data":STANDARD.encode("one\r")}));
    a.wait(&conn, "reply-one");
    assert!(
        b.term(json!({"op":"screen","tab":tab}))
            .as_str()
            .unwrap()
            .contains("reply-one")
    );
    drop(a);
    let changed = b.call(json!({"op":"sync","cursor":delta["cursor"]}));
    assert_eq!(changed["workspace"]["terminals"][0]["id"], tab);
    let mut c = Client::new(&root);
    let fresh = c.call(json!({"op":"sync"}));
    assert_eq!(fresh["cursor"], changed["cursor"]);
    let conn = c.term(attach)["connection"].clone();
    c.wait(&conn, "reply-one");
    c.term(json!({"op":"resize","connection":conn,"seq":0,"cols":80,"rows":30}));
    let write = json!({"op":"write","connection":conn,"seq":1,"data":STANDARD.encode("two\r")});
    c.term(write.clone());
    c.wait(&conn, "reply-two");
    assert!(
        c.request(json!({"op":"terminal","action":write}))
            .get("error")
            .is_some()
    );
    c.term(json!({"op":"detach","connection":conn}));
}

#[test]
fn repository_workflows_are_discoverable_without_starting_them() {
    let dir = tempfile::Builder::new()
        .prefix("ma-")
        .tempdir_in("/tmp")
        .unwrap();
    let root = dir.path().canonicalize().unwrap();
    for args in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.email=fixture@example.org",
            "-c",
            "user.name=Fixture",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "initial",
            "--allow-empty",
        ],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
    }
    let config = root.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("tui.toml"), "new-layout=true").unwrap();
    let mut client = Client::new(&root);
    let listing = client.call(json!({"op":"repository","action":{"op":"list"}}));
    let w = &listing["workflows"][0];
    let preview=client.call(json!({"op":"repository","action":{"op":"preview","workflow":w["id"],"origin":w["origin"]}}));
    assert_eq!(preview["workflow"]["id"], w["id"]);
    let of = json!({"before":{"app":w["id"],"project":root,"words":"Review"}});
    let card = client.call(json!({"op":"graph","of":of}));
    assert_eq!(card["rows"].as_array().unwrap().len(), w["steps"].as_array().unwrap().len());
    let stale = client.request(json!({"op":"graph_start","of":of,"revision":"old","request":"first"}));
    assert!(stale["error"]["message"].as_str().unwrap().contains("start card changed"));
    assert!(
        client.call(json!({"op":"sync"}))["workspace"]["runs"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let bad=client.request(json!({"op":"message","target":{"pane":"stale","pid":1,"provider":"claude","thread":"missing","cwd":root},"text":"hello"}));
    assert_eq!(bad["error"]["code"], "rejected");
}

#[test]
fn standalone_transcript_and_provider_resume() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::Builder::new()
        .prefix("ma-")
        .tempdir_in("/tmp")
        .unwrap();
    let root = dir.path().canonicalize().unwrap();
    let slug: String = root
        .to_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let log = root.join("mallee/accounts/claude/work/projects").join(slug);
    std::fs::create_dir_all(&log).unwrap();
    let id = "917280ba-a850-45d3-950b-5943e1436548";
    let turn = json!({"sessionId":id,"type":"user","timestamp":"2026-12-10T10:00:00Z","cwd":root,"message":{"role":"user","content":"outside the app"}});
    std::fs::write(log.join(format!("{id}.jsonl")), format!("{turn}\n")).unwrap();
    let script = root.join("claude");
    std::fs::write(
        &script,
        "#!/bin/sh\necho \"fixture $*\"; echo \"$CLAUDE_CONFIG_DIR\"\nexec /bin/sleep 15\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut c = Client::new(&root);
    let snap = c.call(json!({"op":"sync"}));
    assert!(
        snap["workspace"]["threads"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["id"] == id)
    );
    // A Claude read must not start another provider's session discovery.
    std::fs::create_dir(root.join("bin")).unwrap();
    std::fs::create_dir(root.join("opencode")).unwrap();
    let unrelated = root.join("bin/opencode");
    std::fs::write(
        &unrelated,
        "#!/bin/sh\ntouch \"$HOME/queried-other-provider\"\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&unrelated, std::fs::Permissions::from_mode(0o700)).unwrap();
    let turns = c.call(json!({"op":"thread","agent":"claude","id":id,"cwd":root}));
    assert_eq!(turns[0]["text"], "outside the app");
    assert!(!root.join("queried-other-provider").exists());
    let tab = c.call(json!({"op":"agent","provider":"claude","model":"sample","resume":id}))["id"]
        .clone();
    let mut screen = Value::Null;
    for _ in 0..30 {
        screen = c.term(json!({"op":"screen","tab":tab}));
        if screen.as_str().unwrap().contains("fixture") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    c.term(json!({"op":"terminate","tab":tab}));
    assert!(
        screen.as_str().unwrap().contains("/accounts/claude/work"),
        "{screen}"
    );
    let other = root.join(".claude/projects").join(log.file_name().unwrap());
    std::fs::create_dir_all(&other).unwrap();
    std::fs::copy(
        log.join(format!("{id}.jsonl")),
        other.join(format!("{id}.jsonl")),
    )
    .unwrap();
    let duplicate = c.request(json!({"op":"agent","provider":"claude","resume":id}));
    assert_eq!(
        duplicate["error"]["message"],
        "Conversation exists in multiple accounts"
    );
    assert!(
        screen
            .as_str()
            .unwrap()
            .contains(&format!("fixture --resume {id} --model sample")),
        "{screen}"
    );
}

#[test]
fn desk_uses_the_session_dispatcher_without_http() {
    let tmp = tempfile::Builder::new()
        .prefix("desk-")
        .tempdir_in("/tmp")
        .unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut c = Client::new(&root);
    let mut desk = |a: Value| c.call(json!({"op":"desk","action":a}));
    let hello = desk(json!({"op":"connect"}));
    assert_eq!(hello["event"], "hello");
    let req = |method: &str, params: Value| json!({"op":"request","method":method,"params":params});
    let places = desk(req("places", json!({})));
    assert!(places["result"]["machines"].is_array(), "{places}");
    assert!(desk(req("folders", json!({})))["result"].is_object());
    assert!(
        desk(req(
            "draft",
            json!({"thread":"new","text":"Keep this","n":1})
        ))
        .get("result")
        .is_some()
    );
    let file = desk(
        json!({"op":"upload","thread":"new","name":"hello.txt","data":STANDARD.encode("hello")}),
    );
    assert_eq!(file["result"]["size"], 5, "{file}");
    let saved = desk(req("kept", json!({"thread":"new"})));
    assert_eq!(saved["result"]["draft"], "Keep this");
    assert_eq!(saved["result"]["files"][0]["id"], file["result"]["id"]);
    let denied = desk(req("say", json!({"thread":"new","text":"unkeyed"})));
    assert!(denied.get("error").is_some());
    assert!(desk(req("apps", json!({})))["result"].is_array());
    assert!(desk(req("app_draft", json!({})))["result"]["guide"].is_string());
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    let added = desk(json!({"op":"upload","thread":"new","name":"sample.png","data":png}));
    let picture = desk(json!({"op":"picture","id":added["result"]["id"]}));
    assert_eq!(picture["data"], png);
    assert_eq!(desk(req("stop", json!({})))["result"], true);
    assert_eq!(desk(json!({"op":"connect"}))["event"], "hello");
    desk(json!({"op":"close"}));
}

#[test]
fn document_history_links_and_stale_edits() {
    let tmp = tempfile::Builder::new()
        .prefix("docs-")
        .tempdir_in("/tmp")
        .unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut a = Client::new(&root);
    let mut b = Client::new(&root);
    for (op, field, content) in [
        ("note", "body", "A paragraph"),
        (
            "design",
            "html",
            "<!--\nhome 1440x900 at 0,0\n-->\n<section data-frame=\"home\">A paragraph</section>",
        ),
    ] {
        let create = json!({"op":op,"action":{"op":"write","slug":"first","base":0,field:content}});
        assert_eq!(a.call(create.clone())["version"], 1);
        assert!(b.request(create.clone()).get("error").is_some());
        let mut edit = create;
        edit["action"]["base"] = json!(1);
        edit["action"][field] = json!(content.replace("paragraph", "sentence"));
        assert_eq!(b.call(edit.clone())["version"], 2);
        assert!(a.request(edit).get("error").is_some());
        let link = json!({"thread":"test","revision":{"kind":op,"slug":"first","version":1}});
        a.call(json!({"op":"link","link":link}));
        assert_eq!(b.call(json!({"op":"artifact","link":link})), content);
        let id = if op == "note" {
            b.call(json!({"op":"note","action":{"op":"comment","slug":"first","quote":"sentence","text":"Explain"}}))
        } else {
            b.call(json!({"op":"design","action":{"op":"comment","slug":"first","frame":"home","path":[],"tags":[],"base":2,"text":"Explain"}}))
        };
        let mut action = |action: Value| a.call(json!({"op":op,"action":action}));
        assert_eq!(action(json!({"op":"list"}))[0]["slug"], "first");
        assert_eq!(
            action(json!({"op":"comments","slug":"first"}))[0]["id"],
            id["id"]
        );
        assert_eq!(
            action(json!({"op":"search","words":["sentence"]}))[0]["slug"],
            "first"
        );
        assert_eq!(
            action(json!({"op":"version","slug":"first","version":1}))[field],
            content
        );
        if op == "note" {
            assert!(action(json!({"op":"unseen"})).is_array());
            assert_eq!(
                action(json!({"op":"revert","slug":"first","version":1,"base":2}))["body"],
                content
            );
        } else {
            action(json!({"op":"editing","slug":"first"}));
            let reply = action(json!({"op":"reply","slug":"first","id":id["id"],"text":"Updated"}));
            action(json!({"op":"resolve","id":reply["id"]}));
            action(
                json!({"op":"text","slug":"first","frame":"home","path":[],"tags":[],"base":3,"seen":"A sentence","text":"New text"}),
            );
            action(
                json!({"op":"frame","slug":"first","base":4,"name":"extra","width":200,"height":200,"x":1500,"y":0}),
            );
        }
        let read = json!({"op":op,"action":{"op":"read","slug":"first"}});
        assert_eq!(a.call(read.clone())["comments"][0]["text"], "Explain");
        a.call(json!({"op":op,"action":{"op":"resolve","id":id["id"]}}));
        assert_eq!(b.call(read)["comments"], json!([]));
    }
}

#[test]
fn workspace_client_drives_checkout_board_memory_and_job() {
    let (_tmp, root) = project();
    let mut c = Client::new(&root);
    let ws = |a: Value| json!({"op":"workspace","action":a});
    std::fs::write(root.join("story.txt"), "opening\n").unwrap();
    assert_eq!(
        c.call(ws(json!({"op":"file","path":"story.txt"})))[0]["text"],
        "opening"
    );
    assert!(
        c.request(ws(json!({"op":"file","path":"../story.txt"})))
            .get("error")
            .is_some()
    );
    assert_eq!(
        c.call(ws(
            json!({"op":"diff","path":"story.txt","uncommitted":true})
        ))[0]["text"],
        "opening"
    );
    let n = c.call(ws(json!({"op":"add_task","what":"check"})));
    assert_eq!(c.call(ws(json!({"op":"tasks"})))[0]["n"], n);
    assert!(c.call(ws(json!({"op":"inbox"}))).is_array());
    assert!(c.call(ws(json!({"op":"edits"}))).is_array());
    let target = json!({"pane":"%999","pid":1,"provider":"claude","thread":"gone","cwd":root});
    for op in [
        "screen",
        "to_protocol",
        "to_terminal",
        "interrupt",
        "end",
        "answer",
        "take_task",
    ] {
        let mut a = json!({"op":op,"target":target});
        if op == "answer" {
            a["shown"] = json!("gone");
        }
        if op == "take_task" {
            a["n"] = n.clone();
        }
        assert_eq!(c.request(ws(a))["error"]["code"], "rejected", "{op}");
    }
    let done = ws(json!({"op":"done","n":n,"result":"passed"}));
    assert_eq!(c.call(done.clone())["done"], true);
    assert!(c.request(done).get("error").is_some());
    c.call(ws(
        json!({"op":"remember","global":false,"fact":"test locally"}),
    ));
    let facts = c.call(ws(json!({"op":"memory"})));
    let forget = ws(json!({"op":"forget","global":false,"expected":facts[0][1]}));
    c.call(forget.clone());
    assert!(c.request(forget).get("error").is_some());
    let target = c.call(ws(json!({"op":"new","branch":"feature"})));
    let plan = c.call(ws(json!({"op":"removal","target":target})));
    assert!(
        c.request(ws(json!({"op":"remove","target":target,"stamp":"wrong"})))
            .get("error")
            .is_some()
    );
    assert!(Path::new(target.as_str().unwrap()).is_dir());
    c.call(ws(
        json!({"op":"remove","target":target,"stamp":plan["stamp"]}),
    ));
    assert!(!Path::new(target.as_str().unwrap()).exists());
    let j = c.call(ws(
        json!({"op":"launch","name":"check","argv":["printf","job-output"]}),
    ));
    let job = |op: &str| ws(json!({"op":op,"name":"check","run":j["id"]}));
    assert!(
        c.request(ws(json!({"op":"stop","name":"check","run":"old"})))
            .get("error")
            .is_some()
    );
    for _ in 0..50 {
        if c.call(job("logs")).to_string().contains("job-output") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(c.call(job("logs")).to_string().contains("job-output"));
    assert!(c.call(job("history")).is_array());
    c.call(job("clear"));
    assert_eq!(c.call(ws(json!({"op":"jobs"}))), json!([]));
}

fn project() -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::Builder::new()
        .prefix("ma-")
        .tempdir_in("/tmp")
        .unwrap();
    let root = tmp.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec![
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "init",
        ],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
    }
    (tmp, root)
}
#[test]
fn review_finding_survives_a_second_client() {
    let (_tmp, root) = project();
    std::fs::write(root.join("story.txt"), "Hello\n").unwrap();
    assert!(
        Command::new("git")
            .args(["add", "story.txt"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success()
    );
    let mut c = Client::new(&root);
    use std::os::unix::fs::PermissionsExt;
    let gh = root.join("gh");
    std::fs::write(&gh, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(gh, std::fs::Permissions::from_mode(0o700)).unwrap();
    let opened = c.call(json!({"op":"review","action":{"op":"open","target":"worktree"}}));
    let review = |a: Value| json!({"op":"review","slug":opened["slug"],"action":a});
    c.call(review(
        json!({"op":"add","finding":{"file":"story.txt","line":1,"body":"question: greeting?"}}),
    ));
    let mut other = Client::new(&root);
    let state = other.call(review(json!({"op":"state"})));
    let id = &state["threads"][0]["id"];
    assert!(id.is_string(), "{state}");
    for action in [
        json!({"op":"file","path":"story.txt"}),
        json!({"op":"propose_path"}),
        json!({"op":"set_path","stops":[{"file":"story.txt","line":1,"why":"Start here"}]}),
        json!({"op":"read","path":"story.txt"}),
        json!({"op":"set_summary","words":"Greeting"}),
        json!({"op":"learn","text":"Keep the greeting short"}),
        json!({"op":"rules"}),
        json!({"op":"pass"}),
        json!({"op":"verdict","verdict":"comment"}),
        json!({"op":"resolve","id":id}),
        json!({"op":"reopen","id":id}),
    ] {
        other.call(review(action));
    }
    other.call(review(json!({"op":"reply","id":id,"words":"Yes"})));
    for action in [
        json!({"op":"prs"}),
        json!({"op":"base"}),
        json!({"op":"description"}),
        json!({"op":"pull"}),
        json!({"op":"submit"}),
        json!({"op":"fix","ids":["missing"]}),
        json!({"op":"gate","name":"missing","state":"bad","why":"fixture"}),
        json!({"op":"check","id":"missing"}),
        json!({"op":"evidence","id":"missing"}),
        json!({"op":"retype","id":"missing","kind":"question"}),
        json!({"op":"wontfix","id":"missing","why":"fixture"}),
        json!({"op":"apply","id":"missing"}),
        json!({"op":"address","id":"missing","what":"fixture"}),
        json!({"op":"send_back","id":"missing","why":"fixture"}),
    ] {
        let reply = c.request(review(action.clone()));
        if !matches!(action["op"].as_str(), Some("prs" | "base" | "description")) {
            assert_eq!(reply["error"]["code"], "rejected", "{action}: {reply}");
        }
    }
    let state = c.call(review(json!({"op":"state"})));
    assert_eq!(state["threads"][0]["posts"].as_array().unwrap().len(), 2);
    assert!(
        c.request(review(json!({"op":"reply","id":"missing","words":"oops"})))
            .get("error")
            .is_some()
    );
}

#[test]
fn team_routing_validates_before_loading_a_device() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = Client::new(tmp.path());
    assert_eq!(
        c.call(json!({"op":"team","action":{"op":"remotes"}})),
        json!([])
    );
    assert_eq!(
        c.request(json!({"op":"team","action":{"op":"threads"}}))["error"]["code"],
        "rejected"
    );
    for (log, a) in [
        ("invalid", json!({"op":"show"})),
        (
            "invalid",
            json!({"op":"post","body":"fixture","code":"unapproved"}),
        ),
        ("invalid", json!({"op":"review","body":"fixture"})),
        ("invalid", json!({"op":"drafts"})),
        ("invalid", json!({"op":"drop","id":"fixture"})),
        ("invalid", json!({"op":"handoff","seq":1,"agent":"claude"})),
        ("invalid", json!({"op":"sync"})),
        ("invalid", json!({"op":"presence"})),
        ("invalid", json!({"op":"membership"})),
        ("org/thread", json!({"op":"confirm","epoch":1,"head":""})),
        ("org/thread", json!({"op":"admit","codes":["--remote"]})),
    ] {
        let v = c.request(json!({"op":"team","log":log,"action":a}));
        assert_eq!(v["error"]["code"], "rejected", "{v}");
    }
}

#[test]
fn layout_round_trip_uses_native_validation_and_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = Client::new(tmp.path());
    let ws = |a: Value| json!({"op":"workspace","action":a});
    let layout = ws(json!({"op":"layout"}));
    let before = c.call(layout.clone());
    let save = |n: &str| ws(json!({"op":"save_layout","settings":{"sidebar-width":n}}));
    assert!(c.request(save("8")).get("error").is_some());
    assert_eq!(c.call(layout.clone()), before);
    c.call(save("43"));
    assert!(
        c.call(layout.clone())
            .as_str()
            .unwrap()
            .contains("sidebar-width = 43")
    );
    c.call(ws(json!({"op":"undo_layout"})));
    assert_eq!(c.call(layout), before);
    assert!(
        c.call(ws(json!({"op":"keys"})))
            .as_str()
            .unwrap()
            .contains("[sidebar]")
    );
}

#[test]
fn stack_and_worktree_names_use_the_same_repository() {
    let (_tmp, root) = project();
    let mut c = Client::at(&root, root.parent().unwrap());
    let ws = |a: Value| json!({"op":"workspace","action":a});
    let context = c.call(ws(json!({"op":"new_context","branch":"next"})));
    assert_eq!(context["branch"], "next");
    assert!(
        c.request(ws(json!({"op":"new","branch":"next","with":"unknown"})))
            .get("error")
            .is_some()
    );
    assert_eq!(c.call(ws(json!({"op":"remote_worktrees"}))), json!([]));
    c.call(ws(
        json!({"op":"rename_tree","target":root,"label":"Example"}),
    ));
    assert_eq!(c.call(ws(json!({"op":"worktrees"})))[0]["label"], "Example");
    c.call(ws(json!({"op":"layer","name":"next"})));
    let layers = c.call(ws(json!({"op":"stack"})));
    assert!(
        layers
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["current"] == true && x["branch"] == "next"),
        "{layers}"
    );
    assert!(
        c.request(ws(json!({"op":"checkout","branch":"--help"})))
            .get("error")
            .is_some()
    );
    c.call(ws(json!({"op":"pr_lines"})));
    c.call(ws(json!({"op":"restack"})));
    c.call(ws(json!({"op":"checkout","branch":"main"})));
    c.call(ws(json!({"op":"unstack","branch":"next"})));
    c.call(ws(json!({"op":"prefix","prefix":"topic"})));
}

#[test]
fn machine_routes_use_the_selected_checkout() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, root) = project();
    let ssh = root.join("ssh");
    std::fs::write(
        &ssh,
        "#!/bin/sh\ncase \"$*\" in *worktrees*) echo '[{}]';; esac\n",
    )
    .unwrap();
    std::fs::set_permissions(ssh, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut c = Client::new(&root);
    let mut ws = |a: Value| c.call(json!({"op":"workspace","action":a}));
    ws(json!({"op":"machine_add","name":"fixture","ssh":"fixture.invalid"}));
    assert_eq!(ws(json!({"op":"machines"}))[0]["name"], "fixture");
    ws(json!({"op":"map","name":"fixture","path":"/shop"}));
    assert_eq!(ws(json!({"op":"location","name":"fixture"})), "/shop");
    ws(json!({"op":"map","name":"fixture","path":null}));
    ws(json!({"op":"machine_remove","name":"fixture"}));
    assert_eq!(ws(json!({"op":"machines"})), json!([]));
}

#[test]
fn personal_tools_use_private_state_and_a_real_terminal() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, root) = project();
    let mut c = Client::new(&root);
    let ws = |a: Value| json!({"op":"workspace","action":a});
    assert!(c.call(ws(json!({"op":"hooks"})))["entries"].is_array());
    assert_eq!(
        c.call(ws(json!({"op":"private_drafts","thread":""}))),
        json!([])
    );
    use sha2::{Digest, Sha256};
    let dir = root.join("mallee/terminal-drafts");
    std::fs::create_dir_all(&dir).unwrap();
    let name: String = Sha256::digest(format!("{}\0c1", root.display()).as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let draft = dir.join(name);
    std::fs::write(&draft, br#"["private",[]]"#).unwrap();
    let active = std::fs::File::open(&draft).unwrap();
    active.try_lock().unwrap();
    let recover = ws(json!({"op":"private_drafts","thread":"c1"}));
    assert_eq!(c.call(recover.clone()), json!([]));
    drop(active);
    assert_eq!(c.call(recover)[0]["text"], "private");
    assert!(draft.exists());
    assert!(
        c.request(ws(json!({"op":"helper","agent":"claude","task":"--new"})))
            .get("error")
            .is_some()
    );
    assert!(
        c.request(ws(json!({"op":"recap","agent":"claude","id":"absent"})))
            .get("error")
            .is_some()
    );
    let popups = root.join(".mallee/popups");
    std::fs::create_dir_all(&popups).unwrap();
    let path = popups.join("example");
    std::fs::write(&path, "#!/bin/sh\necho popup-ready\nexec /bin/sleep 12\n").unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        c.call(ws(json!({"op":"popups"})))
            .as_str()
            .unwrap()
            .contains("example")
    );
    let tab = c.call(ws(json!({"op":"popup","name":"example"})))["id"].clone();
    let mut ready = false;
    for _ in 0..50 {
        if c.term(json!({"op":"screen","tab":tab}))
            .to_string()
            .contains("popup-ready")
        {
            ready = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    c.term(json!({"op":"terminate","tab":tab}));
    assert!(ready);
}

// Never let discovery or a quota refresh reach a signed-in CLI.
fn pretend_tools(root: &Path) {
    for name in ["claude", "pi", "codex", "grok", "opencode", "agy", "gh"] {
        use std::os::unix::fs::PermissionsExt;
        let path = root.join(name);
        std::fs::write(&path, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}

#[test]
fn every_web_method_reaches_the_desk_dispatcher() {
    let (_dir, root) = project();
    pretend_tools(&root);
    let mut client = Client::new(&root);
    client.call(json!({"op":"desk","action":{"op":"connect"}}));
    let mut count = 0;
    for (source, interface) in [
        (include_str!("../web/src/wire.ts"), "Calls"),
        (include_str!("../web/src/find/calls.ts"), "FindCalls"),
        (include_str!("../web/src/back/calls.ts"), "BackCalls"),
        (include_str!("../web/src/stop/calls.ts"), "StopCalls"),
    ] {
        let (_, body) = source
            .split_once(&format!("export interface {interface} "))
            .unwrap();
        for line in body.lines().take_while(|l| !l.starts_with('}')) {
            let Some((method, _)) = line.strip_prefix("  ").and_then(|l| l.split_once(':')) else {
                continue;
            };
            if method.is_empty() || !method.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                continue;
            }
            let params = match method {
                "set" => json!({"id":"theme","value":"light"}),
                "visible" => json!({"visible":true}),
                "usage" => json!({"days":7,"by":[]}),
                "search" => json!({"words":"fixture"}),
                "kept" => json!({"thread":"new"}),
                "draft" => json!({"thread":"new","text":"fixture","n":1}),
                _ => json!({}),
            };
            let answer = client.call(json!({"op":"desk","action":{"op":"request","method":method,
                "params":params,"key":format!("fixture-{count}")}}));
            assert!(
                answer.get("result").is_some() || answer["error"].is_string(),
                "{method}: {answer}"
            );
            assert_ne!(
                answer["error"], "Mallee in the browser can't do that yet.",
                "{method}: {answer}"
            );
            if matches!(
                method,
                "home"
                    | "settings" | "set" | "undo_setting"
                    | "places"
                    | "folders"
                    | "visible"
                    | "kept"
                    | "draft"
                    | "apps"
                    | "app_draft"
                    | "factory_runs"
                    | "usage_decisions"
                    | "back_look"
                    | "stop_look"
                    | "search"
                    | "stop"
            ) {
                assert!(answer.get("result").is_some(), "{method}: {answer}");
            }
            if matches!(method, "stacks" | "stack_action") {
                assert!(answer["error"].is_string(), "no project was specified: {answer}");
            }
            if method == "stop" {
                client.call(json!({"op":"desk","action":{"op":"connect"}}));
            }
            count += 1;
        }
    }
    assert_eq!(count, 103);
}

#[test]
fn all_driver_providers_get_a_named_standalone_tab() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::Builder::new()
        .prefix("ma-")
        .tempdir_in("/tmp")
        .unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut c = Client::new(&root);
    for &provider in mallee::agents::AGENTS {
        let script = root.join(provider);
        let program = if provider == "codex" {
            include_str!("standalone_codex.py")
        } else {
            "#!/bin/sh\necho \"$0 $* $OPENCODE_CONFIG_CONTENT\"\nexec /bin/sleep 15\n"
        };
        std::fs::write(&script, program).unwrap();
        std::fs::set_permissions(script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let tab = c.call(json!({"op":"agent","provider":provider,"model":"test-model"}));
        let mut screen = String::new();
        for _ in 0..40 {
            screen = c.term(json!({"op":"screen","tab":tab["id"]})).to_string();
            if screen.contains("test-model") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        c.term(json!({"op":"terminate","tab":tab["id"]}));
        assert_eq!(tab["provider"], provider);
        assert!(screen.contains("test-model"), "{provider}: {screen}");
        if provider == "codex" {
            assert!(screen.contains(r#"-c model=\"test-model\""#), "{screen}");
        }
    }
    assert!(
        c.request(json!({"op":"agent","provider":"unlisted"}))
            .get("error")
            .is_some()
    );
}

fn story_fixture(root: &Path) {
    let slug: String = root
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let home = root.parent().unwrap();
    let dir = home.join(".claude/projects").join(slug);
    std::fs::create_dir_all(&dir).unwrap();
    let line = json!({"type":"user","cwd":root,"sessionId":"c1","timestamp":"2026-12-01T10:00:00Z","message":{"role":"user","content":"Read the plan"}});
    std::fs::write(dir.join("c1.jsonl"), format!("{line}\n")).unwrap();
    let config = home.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("tui.toml"), "new-layout=true").unwrap();
    std::fs::write(config.join("projects"), format!("{}\n", root.display())).unwrap();
    pretend_tools(home);
}

fn open_story(a: &mut Client) {
    let mut desk = |action: Value| a.call(json!({"op":"desk","action":action}));
    desk(json!({"op":"connect"}));
    let request =
        |method: &str, params: Value| json!({"op":"request","method":method,"params":params});
    let t = "claude:c1";
    for _ in 0..32 {
        let ev = desk(json!({"op":"next","wait_ms":400}));
        if ev["event"] == "home"
            && ev["threads"]
                .as_array()
                .is_some_and(|ts| ts.iter().any(|item| item["thread"] == t))
        {
            break;
        }
    }
    let opened = desk(request("open", json!({"thread":t})));
    assert_eq!(opened["result"], true, "{opened}");
    let mut ready = false;
    for _ in 0..40 {
        let event = desk(json!({"op":"next","wait_ms":250}));
        if event["event"] == "state" && event["thread"] == t {
            ready = true;
            break;
        }
    }
    assert!(ready);
    assert_eq!(desk(request("read", json!({"thread":t})))["result"], true);
}

#[test]
fn checkout_diff_groups_renames_and_folds_large_files() {
    let (_tmp, root) = project();
    story_fixture(&root);
    let mut client = Client::at(&root, root.parent().unwrap());
    let git = |args:&[&str]| assert!(Command::new("git").args(args).current_dir(&root).status().unwrap().success());
    std::fs::write(root.join("old.txt"),"Keep this\n").unwrap();
    git(&["add","old.txt"]);
    git(&["-c","user.name=t","-c","user.email=t@t","commit","-qm","base"]);
    git(&["mv","old.txt","renamed.txt"]);
    for i in 0..20 {
        std::fs::write(root.join(format!("new{i}.txt")), "no trailing newline").unwrap();
    }
    std::fs::write(root.join("huge.txt"),"hello\n".repeat(1001)).unwrap();
    std::fs::write(root.join("picture.bin"),[0;512]).unwrap();
    std::fs::write(root.join(".env"),"kept shut").unwrap();
    let diff = client.call(json!({"op":"checkout_diff","checkout":root}));
    assert_eq!(diff["git"],true);
    let files = diff["files"].as_array().unwrap();
    let file = |name:&str| files.iter().find(|f|f["file"]==name).unwrap();
    assert_eq!(file("renamed.txt")["from"],"old.txt");
    assert!(!files.iter().any(|f|f["file"]=="old.txt"));
    assert_eq!(file("new19.txt")["rows"][0]["text"],"no trailing newline");
    assert_eq!(file("new19.txt")["rows"][0]["kind"],"add");
    assert_eq!(file("huge.txt")["folded"],true);
    assert_eq!(file("picture.bin")["size"],512);
    assert!(!diff.to_string().contains("kept shut"));
}

#[test]
fn waiting_fix_uses_the_checkout_review() {
    let (_tmp, root) = project();
    story_fixture(&root);
    let home = root.parent().unwrap();
    let mut a = Client::at(&root, home);
    let mut b = Client::at(&root, home);
    std::fs::write(root.join("story.txt"), "Hello\n").unwrap();
    assert!(Command::new("git").args(["add","story.txt"]).current_dir(&root).status().unwrap().success());
    let opened = a.call(json!({"op":"review","action":{"op":"open","target":"worktree"}}));
    let review = |action: Value| json!({"op":"review","slug":opened["slug"],"action":action});
    a.call(review(json!({"op":"add","finding":{"file":"story.txt","line":1,"body":"question: greeting?"}})));
    let findings = b.call(json!({"op":"findings","checkout":root}));
    let id = &findings[0]["id"];
    assert!(id.is_string(),"{findings}");
    let edits = json!({"op":"workspace","action":{"op":"edits"}});
    assert_eq!(b.call(edits.clone())[0]["findings"],1);
    let fix = json!({"op":"remark","thread":{"agent":"claude","id":"c1","cwd":root},"action":{"op":"fix","finding":id}});
    let waiting = b.call(fix.clone());
    assert_eq!(waiting[0]["was"], "Hello");
    assert_eq!(waiting[0]["finding"], *id);
    assert_eq!(a.call(fix), waiting);
    b.call(json!({"op":"desk","action":{"op":"connect"}}));
    let diff = b.call(json!({"op":"desk","action":{"op":"request","method":"checkout_diff","params":{"checkout":root}}}));
    assert_eq!(diff["result"]["files"][0]["rows"][0]["text"], "Hello", "{diff}");
    let closed = b.call(json!({"op":"desk","action":{"op":"request","method":"resolve_finding","params":{"checkout":root,"id":id}}}));
    assert_eq!(closed["result"][0]["state"], "resolved", "{closed}");
    b.call(json!({"op":"desk","action":{"op":"close"}}));
    assert_eq!(b.call(edits)[0]["findings"],0);
}

#[test]
fn waiting_comments_across_two_connections() {
    let (_tmp, root) = project();
    story_fixture(&root);
    let home = root.parent().unwrap();
    let thread = json!({"agent":"claude","id":"c1","cwd":root});
    let change = |action: Value| json!({"op":"remark","thread":thread,"action":action});
    let read = json!({"op":"remarks","thread":thread});
    let add = |key: &str, file: &str| change(json!({"op":"add","key":key,"file":file,"line":1,"text":"Why?"}));
    std::fs::write(root.join("a.txt"), "First\nSecond\n").unwrap();
    std::fs::write(root.join("b.txt"), "Last").unwrap();
    std::os::unix::fs::symlink(home.join("claude"), root.join("outside")).unwrap();
    let mut a = Client::at(&root, home);
    let mut b = Client::at(&root, home);
    for file in ["outside", "../claude"] {
        assert!(a.request(add("bad", file)).get("error").is_some());
    }
    std::thread::scope(|s| {
        s.spawn(|| a.call(add("b", "b.txt")));
        b.call(add("a", "a.txt"));
    });
    let items = a.call(add("a", "a.txt"));
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert!(b.request(add("a","b.txt")).get("error").is_some());
    let first = &items[0]["id"];
    b.call(change(json!({"op":"edit","id":first,"text":"Keep it"})));
    a.call(add("extra", "b.txt"));
    std::fs::write(root.join("a.txt"), "New\nFirst\nSecond\n").unwrap();
    let moved = b.call(read.clone());
    assert_eq!(moved[0]["outdated"],true);
    assert_eq!(moved[0]["was"],"First");
    assert_eq!(moved[0]["text"],"Keep it");
    let mut msg = json!({"op":"say","key":"send-comments","thread":thread,"text":"","how":"after_turn","remarks":[items[1]["id"], first]});
    for c in [&mut a, &mut b] {
        open_story(c);
    }
    let web = b.call(json!({"op":"desk","action":{"op":"request","method":"remarks","params":{"thread":thread}}}));
    assert_eq!(web["result"], moved);
    assert!(a.call(msg.clone()).get("error").is_some());
    assert_eq!(b.call(read.clone()), moved);
    msg["key"] = json!("queue-comments");
    msg["target"] = json!({"agent":"claude","conv":"c1","pane":"%9999","pid":9999});
    let (one, two) = std::thread::scope(|s| {
        let one = s.spawn(|| a.call(msg.clone()));
        let two = b.call(msg.clone());
        (one.join().unwrap(), two)
    });
    assert_eq!(one["result"]["id"],"queue-comments","{one}");
    assert_eq!(one,two);
    let kept = a.call(json!({"op":"desk","action":{"op":"request","method":"kept","params":{"thread":"claude:c1"}}}));
    let queue = kept["result"]["queue"].as_array().unwrap();
    assert_eq!(queue.len(),1);
    assert!(queue[0]["text"].as_str().unwrap().starts_with("a.txt:1\n> First\nKeep it\n\nb.txt:1\n> Last\nWhy?"),"{queue:?}");
    assert_eq!(b.call(read.clone()),json!([moved[2]]));
    a.call(change(json!({"op":"remove","id":moved[2]["id"]})));
    assert_eq!(b.call(read.clone()),json!([]));
    a.call(add("more","a.txt"));
    b.call(change(json!({"op":"clear"})));
    assert_eq!(a.call(read),json!([]));
    for c in [&mut a, &mut b] {
        c.call(json!({"op":"desk","action":{"op":"close"}}));
    }
}

#[test]
fn story_messages_keep_comments_and_pictures_once_across_restart() {
    let (_tmp, root) = project();
    story_fixture(&root);
    let home = root.parent().unwrap();
    let mut picture = Value::Null;
    for first in [true, false] {
        let mut a = Client::at(&root, home);
        let places = a.call(json!({"op":"places","project":root}));
        assert_eq!(places["choices"][0]["place"], "own", "{places}");
        open_story(&mut a);
        let mut desk = |action: Value| a.call(json!({"op":"desk","action":action}));
        let request =
            |method: &str, params: Value| json!({"op":"request","method":method,"params":params});
        let t = "claude:c1";
        if first {
            let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
            let added = desk(json!({"op":"upload","thread":t,"name":"sample.png","data":png}));
            picture = added["result"]["id"].clone();
            assert!(picture.is_string(), "{added}");
        }
        let history=a.call(json!({"op":"story","of":{"kind":"thread","agent":"claude","id":"c1","cwd":root},"limit":60}));
        assert_eq!(history["items"][0]["body"]["text"],"Read the plan");
        assert!(!root.join(".git/mallee-artifacts/links.db").exists());
        let listing = a.call(json!({"op":"repository","action":{"op":"list"}}));
        let workflow = listing["workflows"][0]["id"].as_str().unwrap();
        let card = a.call(json!({"op":"say","key":"check-preview","thread":{"agent":"claude","id":"c1","cwd":root},"text":format!("/{workflow} read this"),"how":"now"}));
        assert_eq!(card["result"]["before"]["words"],"read this","{card}");
        assert!(a.call(json!({"op":"sync"}))["workspace"]["runs"].as_array().unwrap().is_empty());
        let mut msg = json!({"op":"say","key":"check-empty","thread":{"agent":"claude","id":"c1","cwd":root},"text":"","how":"after_turn","target":{"agent":"claude","conv":"c1","pane":"%9999","pid":9999}});
        let empty = a.call(msg.clone());
        assert!(
            empty["error"]
                .as_str()
                .is_some_and(|e| e.contains("Write a message")),
            "{empty}"
        );
        msg["key"] = json!("check-picture");
        msg["comments"] = json!([{"file":"src/shop.rs","line":3,"was":"sale()","text":"Try this"}]);
        msg["pictures"] = json!([picture]);
        let told = a.call(msg.clone());
        assert_eq!(told["result"]["id"], "check-picture", "{told}");
        assert_eq!(a.call(msg), told);
        let kept = a.call(json!({"op":"desk","action":request("kept",json!({"thread":t}))}));
        let q = &kept["result"]["queue"];
        assert_eq!(q.as_array().unwrap().len(), 1, "{kept}");
        let words = q[0]["text"].as_str().unwrap();
        assert!(
            words.contains("sale()") && words.contains("Try this"),
            "{words}"
        );
        assert_eq!(q[0]["files"][0]["id"], picture);
        a.call(json!({"op":"desk","action":{"op":"close"}}));
    }
}

#[test]
fn desk_and_native_terminal_share_the_open_threads_tab() {
    let (_tmp, root) = project();
    let slug: String = root
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let home = root.parent().unwrap();
    let dir = home.join(".claude/projects").join(slug);
    std::fs::create_dir_all(&dir).unwrap();
    let line = json!({"type":"user","cwd":root,"sessionId":"c1","timestamp":"2026-12-01T10:00:00Z","message":{"role":"user","content":"Read the plan"}});
    std::fs::write(dir.join("c1.jsonl"), format!("{line}\n")).unwrap();
    let mut a = Client::at(&root, home);
    let mut b = Client::at(&root, home);
    let mut desk = |action: Value| a.call(json!({"op":"desk","action":action}));
    desk(json!({"op":"connect"}));
    let request =
        |method: &str, params: Value| json!({"op":"request","method":method,"params":params});
    let t = "claude:c1";
    for _ in 0..32 {
        let ev = desk(json!({"op":"next","wait_ms":400}));
        if ev["event"] == "home"
            && ev["threads"]
                .as_array()
                .is_some_and(|ts| ts.iter().any(|item| item["thread"] == t))
        {
            break;
        }
    }
    let opened = desk(request("open", json!({"thread":t})));
    assert_eq!(opened["result"], true, "{opened}");
    let mut ready = false;
    for _ in 0..40 {
        let event = desk(json!({"op":"next","wait_ms":250}));
        if event["event"] == "state" && event["thread"] == t {
            ready = true;
            break;
        }
    }
    assert!(ready);
    assert_eq!(desk(request("read", json!({"thread":t})))["result"], true);
    let mut create = request("terminal_tab", json!({"thread":t,"op":"create"}));
    create["key"] = json!("create-test-tab");
    let tabs = desk(create.clone());
    let id = tabs["result"][0]["id"].clone();
    assert!(id.is_string(), "{tabs}");
    let repeat = desk(create);
    let native = b.term(json!({"op":"screen","tab":id}));
    let mut end = request("terminal_tab", json!({"thread":t,"op":"end","tab":id}));
    end["key"] = json!("close-test-tab");
    let closed = desk(end);
    assert_eq!(closed["result"], json!([]), "{closed}");
    assert_eq!(repeat, tabs);
    assert!(native.is_string());
    assert_eq!(desk(request("home", json!({})))["result"], true);
    desk(json!({"op":"close"}));
}

#[test]
fn forget_project_keeps_files_and_stays_empty_until_reopened() {
    use std::fs;
    let (_tmp, root) = project();
    let home = root.parent().unwrap();
    let config = home.join("mallee");
    fs::create_dir_all(&config).unwrap();
    let file = config.join("projects");
    let log = home.join(".claude/projects/shop/one.jsonl");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    let words = json!({"cwd":root}).to_string();
    fs::write(&log, &words).unwrap();
    fs::write(root.join("cart"), "keep").unwrap();
    let mut client = Client::at(home, home);
    let forget = json!({"op":"side_set","forget_project":root});
    assert!(client.request(forget.clone()).get("error").is_some());
    fs::write(config.join("tui.toml"), "new-layout = true\n").unwrap();
    let listed = |c: &mut Client| c.call(json!({"op":"side","group":"project"}))
        .as_array().unwrap().iter().find(|row| row["kind"] == "project" && row["project"] == json!(root))
        .map(|row| row["saved"] == true);
    assert_eq!(listed(&mut client), Some(false), "first use finds projects from history");
    assert!(client.request(forget.clone()).get("error").is_some(), "not a saved entry");
    let other = home.join("project-other");
    fs::create_dir(&other).unwrap();
    let saved = format!("{}\n{}\n", root.display(), other.display());
    fs::write(&file, &saved).unwrap();
    for request in [
        json!({"op":"side_set","forget_project":root.join(".git")}),
        json!({"op":"side_set","forget_project":root,"forget_missing":other}),
        json!({"op":"side_set","forget_project":root,"group":"state"}),
    ] {
        assert!(client.request(request).get("error").is_some());
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), saved);
    client.call(forget.clone());
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("{}\n", other.display()));
    assert!(client.request(forget).get("error").is_some());
    client.call(json!({"op":"side_set","forget_project":other}));
    assert_eq!(fs::read_to_string(&file).unwrap(), "");
    assert_eq!(listed(&mut client), None);
    let mut again = Client::at(home, home);
    assert_eq!(listed(&mut again), None);
    mallee::alone::opened(&file, root.to_str().unwrap());
    assert_eq!(listed(&mut again), Some(true));
    assert_eq!(fs::read_to_string(root.join("cart")).unwrap(), "keep");
    assert_eq!(fs::read_to_string(log).unwrap(), words);
}

#[test]
fn forget_missing_only_removes_the_selected_recent_project() {
    let (_tmp, root) = project();
    let home = root.parent().unwrap();
    let config = home.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    let file = config.join("projects");
    let missing = home.join("old place");
    let keep = format!("{}\n{}-other\n", root.display(), missing.display());
    let original = format!("{}\n{keep}", missing.display());
    std::fs::write(&file, &original).unwrap();
    let mut client = Client::at(&root, home);
    let forget = json!({"op":"side_set","forget_missing":missing});
    assert!(client.request(forget.clone()).get("error").is_some());
    std::fs::write(config.join("tui.toml"), "new-layout = true\n").unwrap();
    std::fs::create_dir(&missing).unwrap();
    assert!(client.request(forget.clone()).get("error").is_some());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    std::fs::rename(&missing, home.join("returned")).unwrap();
    assert!(client.request(json!({"op":"side_set","forget_missing":missing,"group":"state"})).get("error").is_some());
    client.call(forget.clone());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), keep);
    assert!(client.request(forget).get("error").is_some());
    assert!(home.join("returned").is_dir());
}

#[test]
fn frame_sidebar_matches_both_clients_and_tracks_workflow_decisions() {
    use std::fs;
    let (_tmp, root) = project();
    let home = root.parent().unwrap();
    use std::os::unix::fs::PermissionsExt;
    for name in mallee::agents::AGENTS {
        let path = home.join(name);
        fs::write(&path, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let plain = home.join("notes-app");
    fs::create_dir(&plain).unwrap();
    let config = home.join("mallee");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("projects"),
        format!("{}\n{}\n", root.display(), plain.display()),
    )
    .unwrap();
    for (cwd, id) in [
        (&root, "story"),
        (&root, "archived"),
        (&root, "hidden"),
        (&plain, "notes"),
    ] {
        let slug: String = cwd
            .to_str()
            .unwrap()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let dir = home.join(".claude/projects").join(slug);
        fs::create_dir_all(&dir).unwrap();
        let turn = json!({"sessionId":id,"type":"user","timestamp":"2026-12-10T10:00:00Z","cwd":cwd,"message":{"role":"user","content":id}});
        fs::write(dir.join(format!("{id}.jsonl")), format!("{turn}\n")).unwrap();
    }
    fs::write(config.join("archived"), "archived\n").unwrap();
    fs::write(config.join("hidden"), "hidden\t9999999999\n").unwrap();
    let mut c = Client::at(&root, home);
    let layout = |settings: Value| json!({"op":"workspace","action":{"op":"save_layout","settings":settings}});
    let side = |group: &str| json!({"op":"side","group":group});
    assert!(c.request(side("project")).get("error").is_some());
    c.call(layout(json!({"sidebar-width":"43"})));
    assert!(
        !fs::read_to_string(config.join("tui.toml"))
            .unwrap()
            .contains("new-layout")
    );
    c.call(layout(json!({"new-layout":"true"})));
    let rows = c.call(side("project"));
    let threads = |v: &Value| {
        let mut ids: Vec<_> = v
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == "thread")
            .map(|r| r["thread"]["id"].as_str().unwrap().to_owned())
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(threads(&rows), ["notes", "story"], "{rows}");
    assert_eq!(threads(&c.call(side("state"))), threads(&rows));
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .all(|r| r["project"] != json!(plain) || r["kind"] != "worktree")
    );
    let more = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "more")
        .unwrap();
    assert_eq!(more["folded"], true);
    c.call(json!({"op":"side_set","group":"state","fold":[more["id"],false]}));
    let mut other = Client::at(&root, home);
    assert_eq!(other.call(json!({"op":"side"}))[0]["name"], "Idle");
    let open = other.call(side("project"));
    assert!(
        open.as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == more["id"] && r["folded"] == false)
    );
    other.call(json!({"op":"desk","action":{"op":"connect"}}));
    let web = other.call(
        json!({"op":"desk","action":{"op":"request","method":"side","params":{"group":"project"}}}),
    );
    assert_eq!(web["result"], open, "{web}");
    let origin = json!({"agent":"claude","id":"story","cwd":root});
    let rev = c.call(json!({"op":"edit","revision":0,"edit":{"op":"starter"}}))["revision"].clone();
    c.call(json!({"op":"edit","revision":rev,"edit":{"op":"install"}}));
    let act = |action: Value| json!({"op":"act","app":"brief","action":action});
    c.call(act(
        json!({"op":"create","id":"topic","title":"Fixture","fields":{}}),
    ));
    let stamp = c
        .call(json!({"op":"preview","app":"brief","record":"topic","factory":"summarize"}))["stamp"]
        .clone();
    let run=c.call(act(json!({"op":"start","id":"topic","factory":"summarize","stamp":stamp,"request":"one","origin_thread":origin})))["records"][0]["runs"][0]["run"].clone();
    let offers=c.call(json!({"op":"offers","checkout":root,"side":"right","thread":origin,"words":""}));
    let graph=offers.as_array().unwrap().iter().find(|o|o["opens"]["tab"]["run"]==run["id"]).unwrap();
    assert_eq!(graph["group"],"From this thread");
    assert_eq!(graph["name"],run["setup"]["workflow"]["title"]);
    let pane = |tab: Value| json!({"current":0,"tabs":[tab]});
    let tab = c.term(json!({"op":"create"}))["id"].clone();
    let mut panes = json!({"revision":0,"right_open":true,
        "left":{"panes":[pane(json!({"kind":"thread","agent":"claude","id":"story","cwd":root}))],"front":0,"split":"beside"},
        "right":{"panes":[pane(json!({"kind":"run","run":run["id"]})),pane(json!({"kind":"terminal","tab":tab}))],"front":1,"split":"below"}});
    let save =
        |p: &Value| json!({"op":"save_panes","checkout":root,"expect":p["revision"],"panes":p});
    let saved = c.call(save(&panes));
    panes["revision"] = json!(1);
    assert_eq!(saved["panes"], panes);
    let read = json!({"op":"panes","checkout":root});
    assert_eq!(other.call(read.clone()), saved);
    c.term(json!({"op":"terminate","tab":tab}));
    let mut second = other.call(read.clone())["panes"].clone();
    assert_eq!(second["right"]["panes"].as_array().unwrap().len(), 1);
    assert_eq!(second["right"]["front"], 0);
    second["left"]["panes"].as_array_mut().unwrap().push(pane(
        json!({"kind":"step","run":run["id"],"step":run["steps"][0]["id"],"kept":true}),
    ));
    second["left"]["front"] = json!(1);
    second["right_open"] = json!(false);
    c.call(save(&second));
    second["revision"] = json!(2);
    assert_eq!(other.call(read)["panes"], second);
    let before = other.call(json!({"op":"sync"}));
    let ask=c.call(act(json!({"op":"submit","id":"topic","run":run["id"],"revision":run["revision"],"output":"Source: example"})))["records"][0]["runs"][0]["run"]["ask"].clone();
    let runs = other.call(json!({"op":"desk","action":{"op":"request","method":"factory_runs","params":{}}}));
    assert_eq!(runs["result"][0]["origin_thread"],origin,"{runs}");
    assert_eq!(runs["result"][0]["ask"]["key"],ask["key"]);
    let board = mallee::board::file(root.to_str().unwrap());
    let assignment=json!({"n":1,"what":"Check","by":"s8","agent":"claude","pid":8,"name":"Helper",
        "attempts":[{"agent":"claude","thread":"story","started":1,"ended":null}]});
    fs::write(&board,json!([assignment]).to_string()).unwrap();
    let tasks=json!({"op":"tasks","checkout":root});
    let held=c.call(tasks.clone());
    assert_eq!(held[0]["group"],"Waiting on you");
    assert_eq!(held[0]["run"],run["id"]);
    let inbox = c.call(json!({"op":"inbox"}));
    assert_eq!(inbox.as_array().unwrap().len(),1);
    assert_eq!(inbox[0]["thread"],origin);
    assert_eq!(inbox[0]["run"],run["id"]);
    assert_eq!(inbox[0]["kind"],"decision");
    assert_eq!(inbox[0]["step"],ask["key"]["step"]);
    let browser = other.call(json!({"op":"desk","action":{"op":"request","method":"inbox","params":{}}}));
    assert_eq!(browser["result"], inbox);
    let waiting = other.call(side("state"));
    assert_eq!(waiting[0]["name"], "Waiting on you", "{waiting}");
    assert_eq!(waiting[1]["thread"], origin);
    let changed = other.call(json!({"op":"sync","cursor":before["cursor"]}));
    let t = &changed["workspace"]["threads"][0];
    assert_eq!(t["state"], "asks", "{changed}");
    assert!(t["asks"].is_string());
    #[derive(serde::Deserialize)]
    struct Old {
        running: bool,
    }
    assert!(!serde_json::from_value::<Old>(t.clone()).unwrap().running);
    c.call(json!({"op":"decide","app":"brief","key":ask["key"],"pick":"approve"}));
    assert_eq!(other.call(side("state"))[0]["name"], "Idle");
    assert_eq!(other.call(json!({"op":"inbox"})),json!([]));
    assert_eq!(other.call(tasks.clone())[0]["group"],"Working");
    other.call(json!({"op":"task","checkout":root,"action":{"op":"done","n":1,"result":"OK"}}));
    other.call(json!({"op":"workspace","action":{"op":"reopen_task","n":1}}));
    let returned=c.call(tasks);
    let task=&returned[0];
    assert_eq!(task["group"],"To do");
    assert_eq!(task["by"],"");
    assert_eq!(task["pid"],0);
    assert!(task["thread"].is_null());
    assert!(task["attempts"][0]["ended"].is_number());
}

#[test]
fn panes_conflict_retry_crash_and_removal() {
    use std::fs;
    let (_tmp, root) = project();
    let home = root.parent().unwrap();
    let mut a = Client::at(&root, home);
    let mut b = Client::at(&root, home);
    let ws = |action: Value| json!({"op":"workspace","action":action});
    let checkout = a.call(ws(json!({"op":"new","branch":"feature"})));
    let read = json!({"op":"panes","checkout":checkout});
    assert!(a.request(read.clone()).get("error").is_some());
    a.call(ws(
        json!({"op":"save_layout","settings":{"new-layout":"true"}}),
    ));
    let blank = a.call(read.clone())["panes"].clone();
    assert_eq!(blank["left"]["panes"], json!([]));
    assert_eq!(blank["right_open"], false);
    let save =
        |v: Value| json!({"op":"save_panes","checkout":checkout,"expect":v["revision"],"panes":v});
    let add = |mut v: Value, name: &str| {
        v["right_open"] = json!(true);
        v["right"]["panes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"tabs":[{"kind":"page","page":name}],"current":0}));
        v
    };
    let first = save(add(blank.clone(), "changes"));
    let second = save(add(blank.clone(), "inbox"));
    let (one, two) = std::thread::scope(|s| {
        let f = s.spawn(|| a.call(first));
        let g = b.call(second);
        (f.join().unwrap(), g)
    });
    assert_ne!(one["stale"], two["stale"]);
    assert_eq!(one["panes"], two["panes"]);
    let next = if one["stale"] == true {
        "changes"
    } else {
        "inbox"
    };
    let saved = b.call(save(add(two["panes"].clone(), next)));
    assert_eq!(saved["stale"], false);
    assert_eq!(saved["panes"]["revision"], 2);
    let dir = home.join("mallee/panes");
    fs::write(dir.join(".interrupted"), "{").unwrap();
    assert_eq!(a.call(read.clone()), saved);
    for wrong in ["duplicate", "side", "index", "front", "third"] {
        let mut v = saved["panes"].clone();
        match wrong {
            "duplicate" => v["right"]["panes"][1] = v["right"]["panes"][0].clone(),
            "side" => v["right"]["panes"][0]["tabs"][0] = json!({"kind":"begin","id":"x"}),
            "index" => v["right"]["panes"][0]["current"] = json!(1),
            "front" => v["right"]["front"] = json!(2),
            _ => v = add(v, "apps"),
        }
        assert!(a.request(save(v)).get("error").is_some(), "{wrong}");
    }
    assert_eq!(b.call(read), saved);
    let preview = a.call(ws(json!({"op":"removal","target":checkout})));
    a.call(ws(
        json!({"op":"remove","target":checkout,"stamp":preview["stamp"]}),
    ));
    assert!(!fs::read_dir(dir).unwrap().any(|entry| {
        entry
            .unwrap()
            .path()
            .extension()
            .is_some_and(|x| x == "json")
    }));
}

#[test]
fn layout_actions_rebind_and_close_only_the_named_tab() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    let config = root.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("tui.toml"), "new-layout=true").unwrap();
    let mut c = Client::new(&root);
    let at = json!({"checkout":root,"sides":1,"tab":{"kind":"page","page":"usage"}});
    let actions = json!({"op":"actions","at":at});
    let chat = json!({"op":"do","at":at,"id":"workspace.mode","target":"chat"});
    c.call(chat.clone());
    assert!(c.request(chat).get("error").is_some());
    let mut other = Client::new(&root);
    let list = other.call(actions.clone());
    assert!(list.as_array().unwrap().iter().any(|a| a["id"] == "workspace.mode" && a["target"] == "canvas"));
    other.call(json!({"op":"do","at":at,"id":"workspace.mode","target":"canvas"}));
    let before = c.call(json!({"op":"sync"}));
    assert_eq!(c.call(actions.clone())[0]["key"], "x");
    std::fs::write(config.join("keys.toml"), "[workspace]\ninbox='J'\n").unwrap();
    let rows = c.call(actions);
    assert_eq!(rows[0]["key"], "J");
    let focus = rows.as_array().unwrap().iter().find(|a| a["id"] == "pane.focus").unwrap();
    assert_eq!(focus["choices"][3]["mode"], "review");
    assert_eq!(focus["choices"][1]["name"], "Prompt");
    let changed = c.call(json!({"op":"sync","cursor":before["cursor"]}));
    assert_ne!(before["workspace"]["action_revision"],changed["workspace"]["action_revision"]);
    let show=Command::new(env!("CARGO_BIN_EXE_mallee")).args(["keys","show"])
        .env("HOME",&root).env("XDG_CONFIG_HOME",&root).current_dir(&root).output().unwrap();
    assert!(show.status.success(), "{}",String::from_utf8_lossy(&show.stderr));
    let bindings=std::str::from_utf8(&show.stdout).unwrap().parse::<toml::Table>().unwrap();
    assert_eq!(bindings["workspace"]["inbox"].as_str(),Some("J"));
    assert_eq!(bindings["panes"]["last-tab"].as_str(),Some(";"));
    let row = |id:&str| rows.as_array().unwrap().iter().find(|r|r["id"]==id).unwrap();
    assert!(row("workspace.stack")["blocked"].is_string());
    let action=|id:&str|json!({"op":"do","id":id,"at":at});
    assert!(c.request(action("workspace.focus"))["error"].to_string().contains("This is done in the client."));
    c.call(action("workspace.usage"));
    let mut close=action("pane.close_document");
    assert!(c.request(close.clone()).get("error").is_some());
    close["target"]=row("pane.close_document")["target"].clone();
    assert_eq!(c.call(close)["panes"]["right_open"],false);
}

#[test]
fn split_checks_room_and_the_original_tab_and_restores_across_clients() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    let config = root.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("tui.toml"), "new-layout=true").unwrap();
    let mut a = Client::new(&root);
    let mut b = Client::new(&root);
    let page = |name: &str| json!({"kind":"page","page":name});
    let change = |op: &str, name: &str| {
        json!({"op":"pane_action","checkout":root,
        "action":{"action":op,"tab":page(name)}})
    };
    let read = json!({"op":"panes","checkout":root});
    let original = a.call(change("open", "usage"));
    for tab in [json!({"kind":"file","path":"moved.txt"}),json!({"kind":"thread","agent":"claude","id":"gone","cwd":root})] {
        let missing = a.request(json!({"op":"pane_action","checkout":root,"action":{"action":"open","tab":tab}}));
        assert_eq!(missing["error"]["kind"],"gone","{missing}");
        assert_eq!(b.call(read.clone()),original,"missing tab must not move focus or change revision");
    }
    assert_eq!(original["panes"]["left"]["panes"], json!([]));
    let mut at = json!({"checkout":root,"tab":page("usage"),"sides":2,
        "room":{"unit":"pixels","width":959,"height":519}});
    let actions = |at: &Value| json!({"op":"actions","at":at});
    let row = |items: &Value, name: &str| {
        items
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == name)
            .unwrap()
            .clone()
    };
    let small = a.call(actions(&at));
    let split = "pane.split_right";
    assert!(
        row(&small, split)["blocked"]
            .as_str()
            .unwrap()
            .contains("wider")
    );
    assert!(
        row(&small, "pane.split_down")["blocked"]
            .as_str()
            .unwrap()
            .contains("higher")
    );
    let target = row(&small, split)["target"].clone();
    let act = |at: &Value| json!({"op":"do","id":split,"at":at,"target":target});
    assert!(a.request(act(&at)).get("error").is_some());
    assert_eq!(b.call(read.clone()), original);
    at["room"]["width"] = json!(960);
    let split_reply = a.call(act(&at));
    let side = &split_reply["panes"]["right"];
    assert_eq!(side["panes"][0]["tabs"], json!([page("usage")]));
    assert_eq!(side["panes"][1]["tabs"], json!([page("new")]));
    assert_eq!(side["front"], 1);
    assert_eq!(b.call(read.clone()), split_reply);
    assert!(b.request(act(&at)).get("error").is_some());
    let opened = b.call(change("open", "inbox"));
    assert_eq!(
        opened["panes"]["right"]["panes"][1]["tabs"],
        json!([page("inbox")])
    );
    a.call(change("close", "usage"));
    assert!(a.request(act(&at)).get("error").is_some());
    let kept = b.call(read);
    assert_eq!(kept["panes"]["right"]["panes"].as_array().unwrap().len(), 1);
    assert_eq!(
        kept["panes"]["right"]["panes"][0]["tabs"],
        json!([page("inbox")])
    );
}

#[test]
fn closing_shared_terminals_follows_the_foreground_program() {
    let (_tmp, root) = project();
    let home = root.parent().unwrap();
    let config = home.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("tui.toml"), "new-layout=true").unwrap();
    let mut a = Client::at(&root, home);
    let mut b = Client::at(&root, home);
    let shell = a.term(json!({"op":"create"}));
    let tab = &shell["id"];
    let _guard = Guard(Client::at(&root, home), tab.clone());
    assert_eq!(shell["ours"], true);
    assert_eq!(shell["cwd"], json!(root));
    let conn = a.term(json!({"op":"attach","tab":tab,"cols":80,"rows":24}))["connection"].clone();
    let wait = |client: &mut Client, field: &str, expected: Value| {
        for _ in 0..40 {
            let state = client.call(json!({"op":"sync"}));
            let actual = &state["workspace"]["terminals"][0];
            if actual.get(field) == Some(&expected) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("Expected {field}={expected}");
    };
    wait(&mut b, "running", Value::Null);
    let start = |seq: u32| json!({"op":"write","connection":conn,"seq":seq,"data":STANDARD.encode("sleep 30\r")});
    a.term(start(0));
    wait(&mut b, "running", json!("sleep"));
    let close = |sure: bool| json!({"op":"terminal","action":{"op":"close","tab":tab,"sure":sure}});
    let refused = b.request(close(false));
    assert!(
        refused
            .to_string()
            .contains("sleep is running. Close again to stop it."),
        "{refused}"
    );
    a.term(json!({"op":"interrupt","tab":tab}));
    wait(&mut b, "running", Value::Null);
    a.term(start(1));
    wait(&mut b, "running", json!("sleep"));
    std::thread::scope(|s| {
        let one = s.spawn(|| a.call(close(true)));
        let two = b.call(close(true));
        assert_eq!(one.join().unwrap(), json!([]));
        assert_eq!(two, json!([]));
    });
    let job = a.term(json!({"op":"launch","argv":["/bin/sh","-c","echo finished; echo ran >> starts; exit 7"]}));
    let _job = Guard(Client::at(&root, home), job["id"].clone());
    wait(&mut b, "ended", json!(7));
    assert!(
        b.term(json!({"op":"screen","tab":job["id"]}))
            .as_str()
            .unwrap()
            .contains("finished")
    );
    a.term(json!({"op":"restart","tab":job["id"]}));
    wait(&mut b, "ended", json!(7));
    assert_eq!(std::fs::read_to_string(root.join("starts")).unwrap(), "ran\nran\n");
    assert_eq!(
        a.term(json!({"op":"close","tab":job["id"],"sure":false})),
        json!([])
    );

    let other = a.term(json!({"op":"create"}))["id"].clone();
    let _other = Guard(Client::at(&root, home), other.clone());
    let conn = a.term(json!({"op":"attach","tab":other,"cols":80,"rows":24}))["connection"].clone();
    let socket = std::fs::read_dir(config.join("web"))
        .unwrap()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("pty-"))
        .unwrap()
        .path();
    assert!(
        Command::new("tmux")
            .arg("-S")
            .arg(socket)
            .args([
                "set-option",
                "-u",
                "-t",
                &format!("tab-{}", other.as_str().unwrap()),
                "@mallee_ours"
            ])
            .status()
            .unwrap()
            .success()
    );
    let left = a.term(json!({"op":"close","tab":other,"sure":true}));
    assert_eq!(left[0]["ours"], false);
    assert!(
        a.request(json!({"op":"terminal","action":{"op":"read","connection":conn}}))
            .get("error")
            .is_some()
    );
    assert!(b.term(json!({"op":"screen","tab":other})).is_string());
}

#[test]
fn new_tab_offers_and_commands_stay_in_the_selected_folder() {
    let (_tmp, root) = project();
    let home = root.parent().unwrap();
    pretend_tools(home);
    let config = home.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    let mut c = Client::at(&root, home);
    let list =
        |side: &str, words: &str| json!({"op":"offers","checkout":root,"side":side,"words":words});
    assert!(c.request(list("right", "")).get("error").is_some());
    std::fs::write(config.join("tui.toml"), "new-layout=true").unwrap();
    let right = c.call(list("right", ""));
    let review = root.join("review file.js");
    std::fs::write(&review, "let added = true;").unwrap();
    let files = c.call(list("review", ""));
    let file = files.as_array().unwrap().iter().find(|v| v["name"] == "review file.js").unwrap();
    assert_eq!(file["opens"]["argv"][0], "nvim");
    assert_eq!(file["opens"]["argv"][4], "review file.js");
    std::fs::remove_file(review).unwrap();
    let names = |rows: &Value| {
        rows.as_array()
            .unwrap()
            .iter()
            .map(|o| o["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&right),
        ["Terminal", "Changes", "Tasks", "Docs", "Files"]
    );
    let open = |opens: &Value| json!({"op":"open_offer","checkout":root,"opens":opens});
    assert_eq!(
        c.call(open(&right[1]["opens"])),
        json!({"kind":"page","page":"changes"})
    );
    c.call(json!({"op":"desk","action":{"op":"connect"}}));
    let request = |method: &str, params: Value| json!({"op":"desk","action":{"op":"request","method":method,"params":params,"key":"one-offer-press"}});
    let web = c.call(request(
        "offers",
        json!({"checkout":root,"side":"right","words":""}),
    ));
    assert_eq!(web["result"], right);
    let press = request(
        "open_offer",
        json!({"checkout":root,"opens":right[0]["opens"]}),
    );
    let first = c.call(press.clone());
    assert_eq!(first["result"]["kind"], "terminal", "{first}");
    let id = &first["result"]["tab"];
    let _guard = Guard(Client::at(&root, home), id.clone());
    assert_eq!(first, c.call(press));
    assert_eq!(
        c.call(request("editor", json!({"checkout":root,"tab":id})))["result"],
        Value::Null
    );
    assert_eq!(
        c.term(json!({"op":"close","tab":id,"sure":false})),
        json!([])
    );
    let left = c.call(list("left", ""));
    assert_eq!(left[0]["group"], "Agents");
    let draft = c.call(open(&left[1]["opens"]));
    assert_eq!(draft["kind"], "begin");
    assert_eq!(draft["provider"], left[1]["name"]);
    assert_eq!(
        c.call(json!({"op":"sync"}))["workspace"]["terminals"],
        json!([])
    );
    std::fs::write(
        root.join("package.json"),
        r#"{"scripts":{"dev":"touch bad","two words; echo oops":"touch bad"}}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("Makefile"),
        "X := $(shell touch bad)\nbuild: test\n\ttouch bad\n",
    )
    .unwrap();
    std::fs::write(root.join("justfile"), "check:\n    touch bad\n").unwrap();
    for side in ["left", "right"] {
        let rows = c.call(list(side, ""));
        let all = names(&rows);
        assert!(
            all.ends_with(&[
                "npm run dev".into(),
                "npm run two words; echo oops".into(),
                "make build".into(),
                "just check".into()
            ]),
            "{all:?}"
        );
        assert_eq!(
            c.call(list(side, "twO words"))[0]["opens"]["argv"],
            json!(["npm", "run", "two words; echo oops"])
        );
    }
    assert!(!root.join("bad").exists());
    let plain = home.join("folder");
    std::fs::create_dir(&plain).unwrap();
    let mut b = Client::at(&plain, home);
    let rows = b.call(json!({"op":"offers","checkout":plain,"side":"right","words":""}));
    assert_eq!(names(&rows), ["Terminal", "Tasks", "Docs", "Files"]);
    let command = "printf '%s' '$(printf literal)' > file && printf '%s' \"$(printf ' value')\" | cat >> file\nprintf '!' >> file;";
    let rows = c.call(list("right", command));
    assert_eq!(rows[0]["opens"], json!({"kind":"shell","command":command}));
    assert!(!root.join("file").exists());
    let tab = c.call(open(&rows[0]["opens"]))["tab"].clone();
    let _guard = Guard(Client::at(&root, home), tab.clone());
    let conn = c.term(json!({"op":"attach","tab":tab,"cols":100,"rows":30}))["connection"].clone();
    c.term(json!({"op":"write","connection":conn,"seq":0,"data":STANDARD.encode("echo still''here\r")}));
    c.wait(&conn, "stillhere");
    assert_eq!(
        std::fs::read_to_string(root.join("file")).unwrap(),
        "$(printf literal) value!"
    );
    assert!(c.call(json!({"op":"editor","tab":tab})).is_null());
}

#[test]
fn editor_reports_only_its_own_live_buffer() {
    let (_tmp, root) = project();
    let home = root.parent().unwrap();
    let config = home.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("tui.toml"), "new-layout=true").unwrap();
    std::fs::write(root.join("fixture.txt"), "one\ntwo\n").unwrap();
    let mut c = Client::at(&root, home);
    let tab=c.call(json!({"op":"open_offer","checkout":root,"opens":{"kind":"run","argv":["nvim","-u","NONE","-i","NONE","fixture.txt"]}}))["tab"].clone();
    let _guard = Guard(Client::at(&root, home), tab.clone());
    let conn = c.term(json!({"op":"attach","tab":tab,"cols":100,"rows":30}))["connection"].clone();
    let place = |c: &mut Client, line, unsaved| {
        let expected = json!({"file":"fixture.txt","line":line,"unsaved":unsaved});
        for _ in 0..40 {
            let value = c.call(json!({"op":"editor","tab":tab}));
            if value == expected {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("expected {expected}");
    };
    place(&mut c, 1, false);
    c.term(json!({"op":"write","connection":conn,"seq":0,"data":STANDARD.encode("GAtest\x1b")}));
    place(&mut c, 2, true);
    assert_eq!(
        std::fs::read_to_string(root.join("fixture.txt")).unwrap(),
        "one\ntwo\n"
    );
}

#[test]
fn document_tabs_keep_versions_and_conflicts_in_a_plain_folder() {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    let mut a = Client::at(&root, root.parent().unwrap());
    let mut b = Client::at(&root, root.parent().unwrap());
    let write = |body: &str, base: u32| json!({"op":"write","slug":"search","base":base,"body":body});
    a.call(json!({"op":"note","action":write("original",0)}));
    let html = "<!-- Wide 320x240 at 0,0 -->\n<section data-frame=\"Wide\"><h1>Empty results</h1></section>";
    a.call(json!({"op":"design","action":{"op":"write","slug":"empty","base":0,"html":html}}));
    a.call(json!({"op":"link","link":{"thread":"c1","revision":{"kind":"design","slug":"empty","version":1}}}));
    let thread = json!({"cwd":root,"id":"c1","agent":"claude"});
    let list = a.call(json!({"op":"documents","checkout":root,"thread":thread}));
    assert_eq!(list[0]["name"],"empty");
    assert_eq!(list[0]["here"],true);
    assert_eq!(list[1]["here"],false);
    b.call(json!({"op":"desk","action":{"op":"connect"}}));
    let mut ask = |method:&str, params:Value| b.call(json!({"op":"desk","action":{"op":"request","method":method,"params":params}}));
    assert_eq!(ask("documents",json!({"checkout":root,"thread":thread}))["result"],list);
    a.call(json!({"op":"link","link":{"thread":"claude:c1","revision":{"kind":"note","slug":"search","version":1}}}));
    let owned = a.call(json!({"op":"documents","checkout":root,"thread":thread}));
    assert_eq!(owned.as_array().unwrap().len(), 2);
    assert!(owned.as_array().unwrap().iter().all(|item| item["here"] == true));
    assert!(ask("documents",json!({"checkout":home.path()}))["error"].is_string());
    let note = json!({"op":"read","slug":"search"});
    assert_eq!(ask("note",json!({"checkout":root,"action":note}))["result"]["body"],"original");
    a.call(json!({"op":"note","action":write("theirs",1)}));
    assert!(ask("note",json!({"checkout":root,"action":write("mine",1)}))["error"].is_string());
    assert_eq!(ask("note",json!({"checkout":root,"action":write("mine",2)}))["result"]["version"],3);
    assert_eq!(a.call(json!({"op":"note","action":{"op":"version","slug":"search","version":2}}))["body"],"theirs");
    let edit = json!({"op":"text","slug":"empty","base":1,"frame":"Wide","path":[0],"tags":["h1"],"seen":"Empty results","text":"Empty"});
    let updated = ask("design",json!({"checkout":root,"action":edit,"preview":true}));
    assert_eq!(updated["result"]["version"],2,"{updated}");
    assert!(updated["result"]["frames"][0]["src"].as_str().unwrap().starts_with("/api/frame/"));
    assert!(updated["result"].get("html").is_none());
    let revert = json!({"op":"revert","slug":"empty","base":2,"version":1});
    assert_eq!(ask("design",json!({"checkout":root,"action":revert}))["result"]["version"],3);
    let previous = a.call(json!({"op":"design","action":{"op":"version","slug":"empty","version":2}}));
    assert!(previous["html"].as_str().unwrap().contains(">Empty</h1>"));
    assert_eq!(a.call(json!({"op":"design","action":{"op":"read","slug":"empty"}}))["design"]["html"],html);
    b.call(json!({"op":"desk","action":{"op":"close"}}));
}

#[test]
fn graph_keeps_frozen_rows_and_attempts_across_clients() {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    let mut a = Client::at(&root, root.parent().unwrap());
    let mut b = Client::at(&root, root.parent().unwrap());
    let source = r#"version=2
id="repair"
name="Repair"
entry="tasks"
permissions=["records","factories"]
pages=[{id="tasks",title="Tasks",fields=["goal"],actions=["work"]}]
[[factories]]
id="work"
title="Repair"
retries=2
steps=[
{id="fix",title="Fix",owner="Writer",action="worker",text="Make a change",route={after=[]}},
{id="tests",title="Tests",owner="Tester",action="worker",text="Test",route={after=["fix"],input="fix"}},
{id="review",title="Review",owner="Reviewer",action="worker",text="Inspect",route={after=["fix"],input="fix"}},
{id="approve",title="Approve",owner="You",action="review",text="Keep?",back="fix",route={after=["tests","review"],input="fix"}}
]"#;
    let save = |revision,source:&str| json!({"op":"edit","revision":revision,"edit":{"op":"save","source":source}});
    let install = |revision| json!({"op":"edit","revision":revision,"edit":{"op":"install"}});
    a.call(save(0,source));
    let draft = a.call(json!({"op":"graph","of":{"draft":{"app":"repair"}}}));
    assert_eq!(draft["rows"][1].as_array().unwrap().len(),2);
    a.call(install(1));
    let act = |action:Value|json!({"op":"act","app":"repair","action":action});
    a.call(act(json!({"op":"create","id":"a","title":"Fix","fields":{}})));
    let record = json!({"before":{"app":"repair","project":root,"words":"Fix","record":"a"}});
    let before = a.call(json!({"op":"graph","of":record}));
    assert_eq!(before["rows"],draft["rows"]);
    assert!(a.call(json!({"op":"sync"}))["apps"][0]["state"]["records"][0]["runs"].as_array().unwrap().is_empty());
    let started = a.call(json!({"op":"graph_start","of":record,"revision":before["revision"],"request":"one"}));
    let id = &started["id"];
    let read=json!({"op":"graph","of":{"run":id}});
    let worker=|step:&str,command:Value|act(json!({"op":"worker","id":"a","run":id,"step":step,"attempt":1,"command":command}));
    a.call(worker("fix",json!({"complete":{"output":"Fixed"}})));
    let running=b.call(read.clone());
    assert_eq!(running["done"],1);
    assert!(running["rows"][1].as_array().unwrap().iter().all(|s|s["state"]=="working"));
    a.call(worker("review",json!("pause")));
    let paused=b.call(read.clone());
    assert_eq!(paused["rows"][1][1]["state"],"stopped");
    assert_eq!(paused["rows"][1][0],running["rows"][1][0]);
    a.call(worker("review",json!("resume")));
    for step in ["tests","review"] {
        a.call(worker(step,json!({"complete":{"output":"OK"}})));
    }
    let waiting=b.call(read.clone());
    assert_eq!(waiting["waits"]["step"],"approve");
    assert_eq!(waiting["rows"][2][0]["state"],"asks");
    assert_eq!(waiting["back"][0]["to"],"fix");
    a.call(save(2,&source.replace("title=\"Review\"","title=\"New review\"")));
    a.call(install(3));
    assert_eq!(b.call(read.clone()),waiting);
    b.call(json!({"op":"desk","action":{"op":"connect"}}));
    let browser=b.call(json!({"op":"desk","action":{"op":"request","method":"graph","params":{"of":{"run":id}}}}));
    assert_eq!(browser["result"],waiting);
    let answer=|q:&Value,pick:&str,reason:&str|json!({
        "op":"graph_answer","run":id,"key":q["key"],"seen":q["seen"],"pick":pick,"reason":reason
    });
    let q=&waiting["waits"];
    let mut stale=answer(q,"approve","");
    stale["seen"]=json!("superseded");
    assert_eq!(a.request(stale)["error"]["message"],"The change is newer than this question. Look again.");
    let mut stale=answer(q,"approve","");
    stale["key"]=json!(format!("{}0",q["key"].as_str().unwrap()));
    assert!(a.request(stale)["error"]["message"].is_string());
    assert!(a.request(answer(q,"send_back"," "))["error"].is_object());
    assert_eq!(b.call(read.clone()),waiting);
    let mut current=waiting.clone();
    for attempt in 2..=3 {
        let sent=a.call(answer(&current["waits"],"send_back","Try the empty query again"));
        assert_eq!(sent["back"][0]["taken"],true);
        assert!(b.request(answer(q,"approve",""))["error"].is_object());
        for step in ["fix","tests","review"] {
            let mut cmd=worker(step,json!({"complete":{"output":"OK"}}));
            cmd["action"]["attempt"]=json!(attempt);
            a.call(cmd);
        }
        current=b.call(read.clone());
        assert_eq!(current["rows"][0][0]["attempts"].as_array().unwrap().len(),attempt);
        assert_eq!(current["waits"]["step"],"approve");
    }
    let story = |attempt| json!({"op":"story","of":{"kind":"step","run":id,"step":"fix","attempt":attempt},"limit":10});
    assert_eq!(b.call(story(1))["items"][1]["body"]["parts"][0]["data"], "Fixed");
    assert_eq!(b.call(story(3))["items"][1]["body"]["parts"][0]["data"], "OK");
    assert!(b.request(story(4))["error"].is_object());
    let last=answer(&current["waits"],"approve","");
    let done=b.call(last.clone());
    assert_eq!(done["state"],"done");
    assert!(a.request(last)["error"].is_object());
    assert_eq!(a.call(read)["answers"].as_array().unwrap().len(),3);
    let of = json!({"before":{"app":"repair","project":root,"words":"Check the checkout"}});
    let card = a.call(json!({"op":"graph","of":of}));
    let origin = json!({"agent":"claude","id":"c1","cwd":root});
    let start = json!({"op":"graph_start","of":of,"revision":card["revision"],"request":"second","origin_thread":origin});
    let mut stale = start.clone();
    stale["of"]["before"]["words"] = json!("Run something else");
    assert!(a.request(stale)["error"].is_object());
    let mut invalid = start.clone();
    invalid["request"] = json!("BAD!");
    assert!(a.request(invalid)["error"].is_object());
    assert_eq!(a.call(json!({"op":"sync"}))["apps"][0]["state"]["records"].as_array().unwrap().len(), 1);
    let launched = a.call(start.clone());
    assert_eq!(b.call(start)["id"], launched["id"]);
    let snapshot = a.call(json!({"op":"sync"}));
    let records = snapshot["apps"][0]["state"]["records"].as_array().unwrap();
    assert_eq!(records.len(), 2);
    let task = records.iter().find(|r|r["title"]=="Check the checkout").unwrap();
    assert_eq!(task["runs"][0]["run"]["origin_thread"], origin);
    assert_eq!(task["runs"].as_array().unwrap().len(), 1);
    let step = |graph:&Value, command:&str| json!({"op":"graph_control","run":launched["id"],"revision":graph["revision"],
        "action":{"op":"step","step":"review","attempt":1,"command":command}});
    let mut fix = worker("fix",json!({"complete":{"output":"Fixed"}}));
    fix["action"]["id"]=task["id"].clone();
    fix["action"]["run"]=launched["id"].clone();
    a.call(fix);
    let parallel = a.call(json!({"op":"graph","of":{"run":launched["id"]}}));
    let paused = b.call(step(&parallel,"stop"));
    assert!(a.request(step(&parallel,"go_on"))["error"].is_object());
    let resumed = a.call(step(&paused,"go_on"));
    let paused = b.call(step(&resumed,"stop"));
    let retry = a.call(step(&paused,"start_over"));
    assert_eq!(retry["rows"][1][1]["attempts"][1]["number"], 2);
    assert_eq!(retry["rows"][1][0], parallel["rows"][1][0]);
    assert!(b.request(step(&retry,"stop"))["error"].is_object());
    let stopped = a.call(json!({"op":"graph_control","run":launched["id"],"revision":retry["revision"],"action":{"op":"stop_run"}}));
    assert_eq!(stopped["state"], "stopped");
}

#[test]
fn graph_messages_reach_only_the_displayed_agent_attempt() {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    std::fs::write(home.path().join("pi"), r#"#!/bin/sh
if grep -q 'Check spaces too'; then echo 'Spaces handled'; else sleep 5; echo 'Late result'; fi
"#).unwrap();
    let mut a = Client::at(&root, root.parent().unwrap());
    let mut b = Client::at(&root, root.parent().unwrap());
    let source = r#"version=2
id="repair"
name="Repair"
entry="tasks"
permissions=["records","factories","pi"]
pages=[{id="tasks",title="Tasks",fields=["goal"],actions=["work"]}]
[[factories]]
id="work"
title="Repair"
steps=[
{id="fix",title="Fix",owner="Writer",action="pi",text="Repair it",route={after=[]}},
{id="approve",title="Approve",owner="You",action="review",text="Ready?",back="fix",route={after=["fix"],input="fix"}}
]"#;
    a.call(json!({"op":"edit","revision":0,"edit":{"op":"save","source":source}}));
    a.call(json!({"op":"edit","revision":1,"edit":{"op":"install"}}));
    let of = json!({"before":{"app":"repair","project":root,"words":"Empty search"}});
    let card = a.call(json!({"op":"graph","of":of}));
    let first = a.call(json!({"op":"graph_start","of":of,"revision":card["revision"],"request":"spaces"}));
    let send = json!({"op":"graph_control","run":first["id"],"revision":first["revision"],
        "action":{"op":"step","step":"fix","attempt":1,"command":{"message":{"text":"Check spaces too"}}}});
    let second = b.call(send.clone());
    assert_eq!(second["rows"][0][0]["attempts"][1]["number"], 2);
    assert!(a.request(send)["error"].is_object());
    for _ in 0..60 {
        let g = a.call(json!({"op":"graph","of":{"run":first["id"]}}));
        if g["state"] == "asks" {
            assert_eq!(g["rows"][0][0]["line"], "Spaces handled");
            assert_eq!(g["waits"]["about"],json!(["Spaces handled"]));
            assert_eq!(g["waits"]["words"],"Ready?");
            assert_eq!(g["waits"]["choices"][0]["name"],"Approve");
            let story = b.call(json!({"op":"story","of":{"kind":"step","run":first["id"],"step":"fix","attempt":1},"limit":10}));
            assert_eq!(story["items"][1]["body"]["text"], "Check spaces too");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("fixture agent did not reach approval");
}

#[test]
fn graph_parallel_providers_keep_their_own_attempts() {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    std::fs::write(home.path().join("pi"), r#"#!/bin/sh
input=$(cat)
case "$input" in
  *"Act as Reviewer."*)
    echo "$input" >> "$HOME/reviews"
    n=0
    while [ ! -f "$HOME/release" ] && [ "$n" -lt 100 ]; do sleep .1; n=$((n+1)); done
    echo Reviewed ;;
  *"Check spaces too"*) echo "Fixed spaces" ;;
  *) echo "$input" > "$HOME/writing"; sleep 8; echo "Late result" ;;
esac
"#).unwrap();
    let mut a = Client::at(&root, root.parent().unwrap());
    let mut b = Client::at(&root, root.parent().unwrap());
    let source = r#"version=2
id="repair"
name="Repair"
entry="tasks"
permissions=["records","factories","pi"]
pages=[{id="tasks",title="Tasks",fields=["goal"],actions=["work"]}]
[[factories]]
id="work"
title="Repair"
steps=[
{id="plan",title="Plan",owner="Planner",action="compose",text="The plan",route={after=[]}},
{id="fix",title="Fix",owner="Writer",action="pi",text="Fix it",route={after=["plan"],input="plan"}},
{id="review",title="Review",owner="Reviewer",action="pi",text="Review it",route={after=["plan"],input="plan"}},
{id="approve",title="Approve",owner="You",action="review",text="Ready?",back="fix",route={after=["fix","review"],input="fix"}}
]"#;
    a.call(json!({"op":"edit","revision":0,"edit":{"op":"save","source":source}}));
    a.call(json!({"op":"edit","revision":1,"edit":{"op":"install"}}));
    let of = json!({"before":{"app":"repair","project":root,"words":"Empty search"}});
    let card = a.call(json!({"op":"graph","of":of}));
    let first = a.call(json!({"op":"graph_start","of":of,"revision":card["revision"],"request":"parallel"}));
    let reviews = home.path().join("reviews");
    let writing = home.path().join("writing");
    let wait = || std::thread::sleep(std::time::Duration::from_millis(100));
    for _ in 0..40 {
        if reviews.exists() && writing.exists() { break; }
        wait();
    }
    assert!(reviews.exists() && writing.exists(), "{first}");
    let mut current = first.clone();
    for (attempt, command) in [
        (1, json!("stop")),
        (1, json!("go_on")),
        (1, json!("start_over")),
        (2, json!({"message":{"text":"Check spaces too"}})),
    ] {
        current = b.call(json!({"op":"graph_control","run":first["id"],"revision":current["revision"],
            "action":{"op":"step","step":"fix","attempt":attempt,"command":command}}));
        assert_eq!(current["rows"][1][1]["attempts"], first["rows"][1][1]["attempts"]);
    }
    let read = json!({"op":"graph","of":{"run":first["id"]}});
    for _ in 0..40 {
        let g = a.call(read.clone());
        if g["rows"][1][0]["line"] == "Fixed spaces" { break; }
        wait();
    }
    let g = a.call(read.clone());
    assert_eq!(g["rows"][1][0]["line"], "Fixed spaces", "{g}");
    assert!(g["rows"][1][1]["attempts"][0]["ended"].is_null());
    std::fs::write(home.path().join("release"), "").unwrap();
    for _ in 0..40 {
        let g = b.call(read.clone());
        if g["state"] == "asks" {
            assert_eq!(g["rows"][1][1]["line"], "Reviewed");
            let prompts = std::fs::read_to_string(reviews).unwrap();
            assert_eq!(prompts.matches("Act as Reviewer.").count(), 1);
            assert!(!prompts.contains("Check spaces too"));
            return;
        }
        wait();
    }
    panic!("parallel steps did not join");
}

#[test]
fn builder_drafts_keep_fifty_edits_per_app_across_clients() {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    let mut a = Client::at(&root, root.parent().unwrap());
    let mut b = Client::at(&root, root.parent().unwrap());
    let edit = |revision: u64, edit: Value| json!({"op":"edit","revision":revision,"edit":edit});
    a.call(edit(0, json!({"op":"starter"})));
    let installed = a.call(edit(1, json!({"op":"install"})));
    let original = installed["source"].as_str().unwrap();
    for n in 0..50 {
        a.call(edit(2+n,json!({"op":"save","source":format!("# {n}\n{original}")})));
    }
    assert!(b.request(edit(2, json!({"op":"undo"})))["error"].is_object());
    let other = b.call(edit(52, json!({"op":"blank"})));
    assert_eq!(other["undo_count"],0);
    b.call(edit(53, json!({"op":"install"})));
    b.call(edit(54, json!({"op":"save","source":"broken = ["})));
    let back = a.call(edit(55, json!({"op":"open","id":"brief"})));
    assert_eq!(back["undo_count"],50);
    for n in 0..50 {
        let d = a.call(edit(56+n, json!({"op":"undo"})));
        if n == 49 { assert_eq!(d["source"], original); }
    }
    assert!(a.request(edit(106, json!({"op":"undo"})))["error"].is_object());
    let invalid = b.call(edit(106, json!({"op":"open","id":"my-app"})));
    assert_eq!(invalid["source"], "broken = [");
    assert_eq!(invalid["problems"][0]["field"], "source");
    assert!(a.request(edit(107, json!({"op":"install"})))["error"].is_object());
    assert_eq!(a.call(edit(107,json!({"op":"undo"})))["source"], other["source"]);
}

#[test]
fn builder_import_is_a_draft_and_never_replaces_an_existing_app() {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    let mut a = Client::at(&root, root.parent().unwrap());
    let source = include_str!("../examples/apps/brief/mallee.toml");
    let import = |revision, text: &str| json!({"op":"edit","revision":revision,"edit":{"op":"import","source":text}});
    assert!(a.request(import(0,"bad"))["error"].is_object());
    let draft = a.call(import(0,source));
    assert_eq!(draft["source"],source);
    assert_eq!(draft["undo_count"],0);
    assert!(a.request(import(1,source))["error"].is_object());
    let review = a.call(json!({"op":"installing","revision":1}));
    assert_eq!(review["new_permissions"],json!(["records","factories"]));
    assert!(a.call(json!({"op":"sync"}))["apps"].as_array().unwrap().is_empty());
    a.call(json!({"op":"edit","revision":1,"edit":{"op":"install"}}));
    assert!(a.request(import(2,source))["error"].is_object());
    assert_eq!(a.call(json!({"op":"draft"}))["revision"],2);
}

#[test]
fn builder_install_preview_matches_the_reviewed_revision() {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    let mut a = Client::at(&root, root.parent().unwrap());
    let mut b = Client::at(&root, root.parent().unwrap());
    a.call(json!({"op":"edit","revision":0,"edit":{"op":"starter"}}));
    let new = b.call(json!({"op":"installing","revision":1}));
    assert_eq!(new["added"], json!(["Write","Source check","Brief"]));
    assert_eq!(new["new_permissions"], json!(["records","factories"]));
    assert!(a.call(json!({"op":"sync"}))["apps"].as_array().unwrap().is_empty());
    a.call(json!({"op":"edit","revision":1,"edit":{"op":"install"}}));
    b.call(json!({"op":"edit","revision":2,"edit":{"op":"assign","factory":"summarize","step":"write","agent":"pi"}}));
    let diff = a.call(json!({"op":"installing","revision":3}));
    assert_eq!(diff["changed"],json!(["Write"]));
    assert_eq!(diff["may_use"],json!(["pi"]));
    assert_eq!(diff["new_permissions"],json!(["pi"]));
    b.call(json!({"op":"edit","revision":3,"edit":{"op":"undo"}}));
    assert!(a.request(json!({"op":"installing","revision":3}))["error"].is_object());
    assert!(a.request(json!({"op":"edit","revision":3,"edit":{"op":"install"}}))["error"].is_object());
    assert_eq!(a.call(json!({"op":"installing","revision":4}))["changed"], json!([]));
}

#[test]
fn builder_changes_graph_without_clients_rewriting_toml() {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    let mut a = Client::at(&root, root.parent().unwrap());
    let mut b = Client::at(&root, root.parent().unwrap());
    let request = |revision:u64, edit:Value| json!({"op":"edit","revision":revision,"edit":edit});
    let source = "# preserve this\nversion = 1\nid = \"my-app\"\nname = 'Project' # exact name\nentry = \"home\"\npermissions = [\"records\"]\nfactories = []\npages = [{id=\"home\",title=\"Home\",fields=[\"notes\"]}]\n";
    a.call(request(0,json!({"op":"save","source":source})));
    let add = |kind:&str,at:Value| json!({"op":"add_step","factory":"work","kind":kind,"at":at});
    let edits = [
        add("agent",json!("end")),
        add("decision",json!("end")),
        add("agent",json!({"before":"review-1"})),
        add("agent",json!({"beside":"worker-2"})),
        json!({"op":"set_step","factory":"work","step":"worker-3","field":"name","value":"Lint"}),
        json!({"op":"move_step","factory":"work","step":"worker-3","at":{"after":"worker-1"}}),
        json!({"op":"remove_step","factory":"work","step":"worker-3"}),
    ];
    let graph = json!({"op":"graph","of":{"draft":{"app":"my-app"}}});
    for (i, edit) in edits.iter().enumerate() {
        let saved = a.call(request(i as u64+1,edit.clone()));
        let text = saved["source"].as_str().unwrap();
        assert!(text.contains("name = 'Project' # exact name") && text.starts_with("# preserve this"),"{text}");
        assert_eq!(saved["problems"], json!([]), "{text}");
        let g = b.call(graph.clone());
        assert_eq!(g["revision"],(i+2).to_string());
        match i {
            4 => assert_eq!(g["rows"][1][1]["name"],"Lint"),
            5 => assert_eq!(g["rows"][2][0]["id"],"worker-2"),
            6 => assert!(!saved["notes"].as_array().unwrap().is_empty()),
            _ => {}
        }
    }
    let mut draft = Value::Null;
    for i in 0..edits.len() {
        draft = b.call(request((i+1+edits.len()) as u64,json!({"op":"undo"})));
    }
    assert_eq!(draft["source"],source);
}

#[test]
fn builder_suggestions_are_read_only_until_applied_once() {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    std::fs::write(home.path().join("claude"), r#"#!/bin/sh
case "$*" in *"--safe-mode --tools  --strict-mcp-config --no-session-persistence"*) ;; *) exit 1;; esac
cat >> "$HOME/prompts"
echo >> "$HOME/prompts"
cat "$HOME/output"
"#).unwrap();
    let emit = |edits: Value| std::fs::write(home.path().join("output"),
        json!({"is_error":false,"result":edits.to_string()}).to_string()).unwrap();
    let mut a = Client::at(&root,root.parent().unwrap());
    let mut b = Client::at(&root,root.parent().unwrap());
    let original = a.call(json!({"op":"draft"}));
    let ask = json!({"op":"suggest","revision":0,"words":"Draft the article and check it."});
    emit(json!([{"op":"install"}]));
    assert!(a.request(ask.clone())["error"].to_string().contains("only step edits"));
    emit(json!([
        {"op":"add_step","factory":"work","kind":"agent","at":"end"},
        {"op":"set_step","factory":"work","step":"worker-1","field":"name","value":"Draft"},
        {"op":"assign","factory":"work","step":"worker-1","agent":"pi"},
        {"op":"add_step","factory":"work","kind":"decision","at":"end"}
    ]));
    let p = a.call(ask.clone());
    assert_eq!(p["rows"][0][0]["name"],"Draft");
    assert_eq!(p["rows"][1][0]["kind"],"question");
    assert_eq!(b.call(json!({"op":"draft"})),original);
    let apply = json!({"op":"apply","id":p["id"]});
    assert_eq!(a.call(apply.clone())["undo_count"],1);
    assert!(a.request(apply)["error"].is_object());
    let preview = b.call(json!({"op":"installing","revision":1}));
    assert_eq!(preview["may_use"],json!(["pi"]));
    assert_eq!(preview["new_permissions"],json!(["records","factories","pi"]));
    assert!(b.call(json!({"op":"sync"}))["apps"].as_array().unwrap().is_empty());
    assert_eq!(b.call(json!({"op":"edit","revision":1,"edit":{"op":"undo"}}))["source"],original["source"]);
    let pending = a.call(json!({"op":"suggest","revision":2,"words":"Draft the article and check it."}));
    b.call(json!({"op":"edit","revision":2,"edit":{"op":"starter"}}));
    assert!(a.request(json!({"op":"apply","id":pending["id"]}))["error"].to_string().contains("changed meanwhile"));
    let prompts = std::fs::read_to_string(home.path().join("prompts")).unwrap();
    assert_eq!(prompts.matches("Draft the article and check it.").count(),3);
}

#[test]
fn builder_commands_need_a_reviewed_project_and_use_literal_arguments() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    let check = root.join("check");
    std::fs::write(&check,r#"#!/bin/sh
printf '%s\n' "$@" >> arguments
if [ ! -f first ]; then touch first; exit 3; fi
"#).unwrap();
    std::fs::set_permissions(&check,std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut a = Client::at(&root,root.parent().unwrap());
    let mut b = Client::at(&root,root.parent().unwrap());
    let edit = |revision:u64,edit:Value|json!({"op":"edit","revision":revision,"edit":edit});
    let d = a.call(edit(0,json!({"op":"add_step","factory":"work","kind":"command","at":"end"})));
    assert_eq!(d["problems"][0]["step"],"command-1");
    let draft = a.call(json!({"op":"graph","of":{"draft":{"app":"my-app"}}}));
    assert_eq!(draft["rows"][0][0]["kind"],"command");
    assert!(a.request(edit(1,json!({"op":"install"})))["error"].is_object());
    let cmd = "./check 'hello there' '{title}' '$HOME'";
    a.call(edit(1,json!({"op":"set_step","factory":"work","step":"command-1","field":"text","value":cmd})));
    let review = b.call(json!({"op":"installing","revision":2}));
    assert_eq!(review["may_run"],json!([cmd]));
    assert_eq!(review["new_permissions"],json!(["records","factories","commands"]));
    a.call(json!({"op":"simulate","revision":2}));
    a.call(json!({"op":"simulate","revision":2,"fail":true}));
    a.call(edit(2,json!({"op":"install"})));
    a.call(json!({"op":"act","app":"my-app","action":{"op":"create","id":"one","title":"Try", "fields":{}}}));
    let preview = a.call(json!({"op":"preview","app":"my-app","factory":"work","record":"one"}));
    let old_start = json!({"op":"act","app":"my-app","action":{"op":"start","factory":"work","id":"one","stamp":preview["stamp"],"request":"old"}});
    assert!(a.request(old_start)["error"].to_string().contains("start card"));
    let of = json!({"before":{"app":"my-app","project":root,"words":"Try","record":"one"}});
    let card = b.call(json!({"op":"graph","of":of}));
    assert_eq!(card["about"][2][1],cmd);
    assert_eq!(card["rows"][0][0]["kind"],"command");
    let args = root.join("arguments");
    assert!(!args.exists());
    let run = a.call(json!({"op":"graph_start","of":of,"revision":card["revision"],"request":"check"}));
    let read = json!({"op":"graph","of":{"run":run["id"]}});
    for _ in 0..60 {
        let g = b.call(read.clone());
        if g["state"]=="asks" {
            assert_eq!(g["rows"][0][0]["attempts"][0]["state"],"failed");
            assert_eq!(std::fs::read_to_string(&args).unwrap(),"hello there\n{title}\n$HOME\n");
            a.call(json!({"op":"graph_answer","run":g["id"],"key":g["waits"]["key"],"seen":g["waits"]["seen"],"pick":"again"}));
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    for _ in 0..60 {
        let g = b.call(read.clone());
        if g["state"]=="done" {
            assert_eq!(g["rows"][0][0]["attempts"][1]["state"],"done");
            assert_eq!(std::fs::read_to_string(args).unwrap().lines().count(),6);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("command did not finish: {}",a.call(read));
}

#[test]
fn builder_web_and_native_clients_share_a_single_revision() {
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let root = home.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    std::fs::write(home.path().join("claude"),r#"#!/bin/sh
cat >/dev/null
echo '{"is_error":false,"result":"[{\"op\":\"add_step\",\"factory\":\"work\",\"kind\":\"agent\",\"at\":\"end\"}]"}'
"#).unwrap();
    let mut web = Client::at(&root,root.parent().unwrap());
    let mut native = Client::at(&root,root.parent().unwrap());
    web.call(json!({"op":"desk","action":{"op":"connect"}}));
    let mut ask = |method:&str, params:Value| {
        let r = web.call(json!({"op":"desk","action":{"op":"request","method":method,
            "params":params,"key":format!("builder-{}",method.replace("_","-"))}}));
        assert!(r["result"].is_object(),"{method}: {r}");
        r["result"].clone()
    };
    let preview = ask("suggest", json!({"revision":0,"words":"Add an agent."}));
    assert_eq!(native.call(json!({"op":"draft"}))["revision"],0);
    let applied = ask("apply",json!({"id":preview["id"]}));
    assert_eq!(applied["revision"],1);
    let changed = native.call(json!({"op":"edit","revision":1,"edit":{"op":"set_step","factory":"work","step":"worker-1","field":"name","value":"Write"}}));
    assert_eq!(ask("app_draft",json!({}))["source"], changed["source"]);
    assert_eq!(ask("installing",json!({"revision":2}))["added"],json!(["Write"]));
    assert_eq!(ask("app_edit",json!({"revision":2,"edit":{"op":"undo"}}))["revision"],3);
    assert_eq!(native.call(json!({"op":"draft"}))["revision"],3);
}

#[test]
fn inbox_tasks_are_checkout_scoped_and_reopen_without_an_owner() {
    let home=tempfile::tempdir_in("/tmp").unwrap();
    let root=home.path().canonicalize().unwrap().join("plain");
    std::fs::create_dir(&root).unwrap();
    story_fixture(&root);
    let mut c=Client::at(&root,root.parent().unwrap());
    let change=|action:Value|json!({"op":"task","checkout":root,"action":action});
    let read=json!({"op":"tasks","checkout":root});
    let file=mallee::board::file(root.to_str().unwrap());
    let broken=br#"[{"n":7,"what":"Keep me"},"#;
    std::fs::write(&file,broken).unwrap();
    assert!(c.request(read.clone())["error"].is_object());
    let add=change(json!({"op":"add_task","what":"Check the result"}));
    assert!(c.request(add.clone())["error"].is_object());
    assert_eq!(std::fs::read(&file).unwrap(),broken);
    std::fs::remove_file(&file).unwrap();
    c.call(add);
    let rows=c.call(read.clone());
    assert_eq!(rows[0]["group"],"To do");
    let n=&rows[0]["n"];
    c.call(change(json!({"op":"done","n":n,"result":"Checked"})));
    assert_eq!(c.call(read.clone())[0]["group"],"Done");
    c.call(json!({"op":"desk","action":{"op":"connect"}}));
    let back=json!({"op":"reopen_task","n":n});
    let reply=c.call(json!({"op":"desk","action":{"op":"request","method":"task","params":{"checkout":root,"action":back},"key":"reopen-once"}}));
    assert_eq!(reply["result"],true,"{reply}");
    assert_eq!(c.call(read),rows);
    assert!(c.request(change(back))["error"].is_object());
    assert!(c.request(json!({"op":"tasks","checkout":root.parent().unwrap()}))["error"].is_object());
}

#[test]
fn limits_only_launch_the_requested_provider_on_an_explicit_ask() {
    use std::fs;
    let tmp=tempfile::tempdir_in("/tmp").unwrap();
    let home=tmp.path().canonicalize().unwrap();
    let root=home.join("example");
    fs::create_dir(&root).unwrap();
    story_fixture(&root);
    for agent in ["agy","grok","opencode"] {
        fs::write(home.join(agent),format!("#!/bin/sh\necho {agent} >> \"$HOME/contacts\"\nexit 1\n")).unwrap();
    }
    let mut c=Client::at(&root,&home);
    let limits=|agent:&str,ask:bool|json!({"op":"limits","agent":agent,"ask":ask});
    for agent in ["agy","grok","opencode","claude","pi","codex"] {
        let row=c.call(limits(agent,false));
        assert_eq!(row["name"],agent);
        assert!(row["limits"].as_array().unwrap().is_empty());
        assert!(row["limits_why"].is_string());
    }
    assert!(c.request(limits("other",true))["error"].is_object());
    let contacts=home.join("contacts");
    assert!(!contacts.exists());
    let row=c.call(limits("grok",true));
    assert_eq!(row["name"],"grok");
    assert_eq!(fs::read_to_string(contacts).unwrap(),"grok\n");
    let thread=json!({"agent":"claude","id":"c1","cwd":root});
    assert_eq!(c.call(json!({"op":"used","thread":thread})),json!({"input":null,"output":null}));
    let count=c.call(json!({"op":"usage","days":7,"by":["agent","day"]}));
    assert_eq!(count["askable"],json!(["agy","grok","opencode"]));
    assert_eq!(count["agents"].as_array().unwrap().len(),6);
    assert_eq!(count["by"],json!(["agent","day"]));
    assert_eq!(count["days"],7);
}

#[test]
fn popup_trust_is_bound_to_the_project_name_and_reviewed_bytes() {
    use std::{fs,os::unix::fs::PermissionsExt};
    let tmp=tempfile::tempdir_in("/tmp").unwrap();
    let home=tmp.path().canonicalize().unwrap();
    let root=home.join("project");
    let dir=root.join(".mallee/popups");
    fs::create_dir_all(&dir).unwrap();
    story_fixture(&root);
    let tool=dir.join("demo");
    let script=|v|format!("#!/bin/sh\necho {v} \"$MALLEE_AGENT $MALLEE_POPUP\" > \"$MALLEE_ROOT/started\"\nexec cat\n");
    fs::write(&tool,script(1)).unwrap();
    fs::set_permissions(&tool,fs::Permissions::from_mode(0o700)).unwrap();
    let mut a=Client::at(&root,&home);
    let mut b=Client::at(&root,&home);
    let open=|name:&str,trust:Value|json!({"op":"popup","checkout":root,"name":name,"agent":"pi","trust":trust});
    let listing=json!({"op":"popups","checkout":root});
    for name in ["..","../demo","demo/other","demo..sh"] {
        assert!(a.request(open(name,Value::Null))["error"].is_object());
    }
    let first=a.call(open("demo",Value::Null));
    assert_eq!(first["kind"],"confirm");
    assert_eq!(first["sha256"].as_str().unwrap().len(),64);
    fs::write(&tool,script(2)).unwrap();
    let second=b.call(open("demo",first["sha256"].clone()));
    assert_eq!(second["kind"],"confirm");
    assert_ne!(second["sha256"],first["sha256"]);
    assert!(!root.join("started").exists());
    let launch=a.call(open("demo",second["sha256"].clone()));
    let id=launch["tab"]["id"].clone();
    let guard=Guard(Client::at(&root,&home),id.clone());
    assert!(id.is_string(),"{launch}");
    for _ in 0..40 {
        if root.join("started").exists(){break}
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(fs::read_to_string(root.join("started")).unwrap(),"2 pi demo\n");
    assert_eq!(b.call(open("demo",Value::Null))["tab"]["id"],id);
    assert!(b.request(open("type",Value::Null))["error"].is_object());
    assert_eq!(b.call(json!({"op":"sync"}))["workspace"]["terminals"],json!([]));
    let rows=b.call(listing.clone());
    let entry=rows.as_array().unwrap().iter().find(|t|t["name"]=="demo").unwrap();
    assert_eq!(entry["trusted"],true);
    assert_eq!(entry["open"],id);
    drop(guard);
    fs::write(&tool,script(3)).unwrap();
    assert_eq!(a.call(open("demo",Value::Null))["kind"],"confirm");
    assert_eq!(fs::read_to_string(root.join("started")).unwrap(),"2 pi demo\n");
}

#[test]
fn news_routes_a_run_to_one_window_and_skips_reconnects() {
    let (_dir, root) = project();
    pretend_tools(&root);
    let config = root.join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    let mut a = Client::new(&root);
    let mut b = Client::new(&root);
    let news = json!({"op":"news"});
    assert!(a.request(news.clone()).get("error").is_some());
    std::fs::write(config.join("tui.toml"), "new-layout=true").unwrap();
    for client in [&mut a,&mut b] {
        client.call(json!({"op":"looks","thread":"other"}));
        assert_eq!(client.call(news.clone()),json!([]));
    }
    a.call(json!({"op":"looks","thread":null}));
    a.call(json!({"op":"edit","revision":0,"edit":{"op":"save","source":include_str!("../examples/apps/brief/mallee.toml")}}));
    a.call(json!({"op":"edit","revision":1,"edit":{"op":"install"}}));
    let act = |action:Value| json!({"op":"act","app":"brief","action":action});
    a.call(act(json!({"op":"create","id":"topic","title":"Test","fields":{}})));
    let stamp=a.call(json!({"op":"preview","app":"brief","record":"topic","factory":"summarize"}));
    let s=a.call(act(json!({"op":"start","id":"topic","factory":"summarize","request":"start","stamp":stamp["stamp"]})));
    let r=&s["records"][0]["runs"][0]["run"];
    a.call(act(json!({"op":"submit","id":"topic","run":r["id"],"revision":r["revision"],"output":"Source: here"})));
    let waiting=b.call(json!({"op":"inbox"}));
    assert_eq!(a.call(news.clone()),json!([]));
    let events=b.call(news.clone());
    assert_eq!(events.as_array().unwrap().len(),1);
    assert_eq!(events[0]["id"],waiting[0]["id"]);
    assert_eq!(events[0]["opens"]["run"],r["id"]);
    assert_eq!(events[0]["what"],"asks");
    assert_eq!(b.call(news.clone()),json!([]));
    drop(b);
    let mut c=Client::new(&root);
    c.call(json!({"op":"looks","thread":"other"}));
    assert_eq!(c.call(news),json!([]));
}

#[cfg(target_os = "macos")]
#[test]
fn failed_layout_replacement_keeps_last_undo() {
    let (home, root) = project();
    let dir = home.path().join("mallee");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tui.toml");
    let original = "# keep this\nnew-layout = true\n";
    std::fs::write(&path, original).unwrap();
    let mut client = Client::at(&root, home.path());
    let flags = |flag: &str| assert!(Command::new("chflags").arg(flag).arg(&path).status().unwrap().success());
    for saved in [false, true] {
        if saved {
            client.call(json!({"op":"set","id":"sidebar-width","value":"43"}));
        }
        let before = std::fs::read(&path).unwrap();
        flags("uchg");
        let failed = client.request(json!({"op":"set","id":"theme","value":"light"}));
        flags("nouchg");
        assert!(failed.get("error").is_some(), "{failed}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(dir.join("tui.undo.json").exists(), saved);
        assert_eq!(client.call(json!({"op":"settings"}))["can_undo"], saved);
    }
    client.call(json!({"op":"undo_setting"}));
    assert_eq!(std::fs::read_to_string(path).unwrap(), original);
}

#[test]
fn settings_round_trip_and_two_concurrent_clients() {
    let (home, root) = project();
    let dir = home.path().join("mallee");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tui.toml");
    std::fs::write(&path, "# keep this\nnew-layout = true\n").unwrap();
    let mut a = Client::at(&root,home.path());
    let mut b = Client::at(&root,home.path());
    let read = json!({"op":"settings"});
    let set = |id:&str,value:&str|json!({"op":"set","id":id,"value":value});
    let initial = a.call(read.clone());
    let pages = initial["pages"].as_array().unwrap();
    assert_eq!(pages.iter().map(|p|p["name"].as_str().unwrap()).collect::<Vec<_>>(),["Window","Canvas","Chat","Notices","Questions"]);
    let value = |settings:&Value,id:&str| settings["pages"].as_array().unwrap().iter()
        .flat_map(|p|p["rows"].as_array().unwrap()).find(|r|r["id"]==id).unwrap()["value"].clone();
    for row in pages.iter().flat_map(|p|p["rows"].as_array().unwrap()) {
        let id=row["id"].as_str().unwrap();
        let next=row["choices"].as_array().unwrap().iter().find(|pair|pair[0]!=row["value"]).unwrap()[0].as_str().unwrap();
        let changed=a.call(set(id,next));
        assert_eq!(value(&changed,id),next,"{id}");
        let restored=a.call(json!({"op":"undo_setting"}));
        assert_eq!(value(&restored,id),row["value"],"{id}");
    }
    std::thread::scope(|s|{
        s.spawn(||a.call(set("sidebar-width","43")));
        s.spawn(||b.call(set("theme","light")));
    });
    let saved=a.call(read.clone());
    assert_eq!(value(&saved,"sidebar-width"),"43");
    assert_eq!(value(&saved,"theme"),"light");
    assert!(std::fs::read_to_string(&path).unwrap().contains("# keep this"));
    assert!(b.request(set("sidebar-width","1")).get("error").is_some());
    let side = json!({"op":"side","group":"project"});
    let before = a.call(side.clone());
    std::fs::write(&path,"# bad\ntheme = ]\n").unwrap();
    assert_eq!(a.call(side.clone()), before);
    let failed=a.call(read);
    assert!(failed["problem"].as_str().unwrap().contains("Line 2"),"{:?}",failed["problem"]);
    assert_eq!(value(&failed,"theme"),"light");
    std::fs::write(&path,"new-layout = false\n").unwrap();
    assert!(a.request(side).get("error").is_some());
}

#[test]
fn machine_snapshots_do_not_wait_for_a_hanging_peer() {
    use std::{fs,os::unix::fs::PermissionsExt,time::{Duration,Instant}};
    let (_home,root)=project();
    let dir=root.join("mallee");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("projects"),format!("{}\n",root.display())).unwrap();
    fs::write(dir.join("tui.toml"),"new-layout = true\n").unwrap();
    fs::write(dir.join("runtimes.json"),r#"[{"name":"fast","ssh":"fast.invalid"},{"name":"slow","ssh":"slow.invalid"}]"#).unwrap();
    let linked = root.parent().unwrap().join("linked");
    assert!(Command::new("git").current_dir(&root).args(["worktree","add","-q","-b","demo"])
        .arg(&linked).status().unwrap().success());
    let ssh=root.join("ssh");
    fs::write(&ssh,r#"#!/bin/sh
case "$*" in
  *slow.invalid*) touch "$HOME/accepted"; exec sleep 15 ;;
  *fast.invalid*) echo '[{"path":"/shop","branch":"main","windows":[{"pane":"%1","agent":"claude","name":"Sample"}]}]' ;;
  *) exit 255 ;;
esac
"#).unwrap();
    fs::set_permissions(ssh,fs::Permissions::from_mode(0o700)).unwrap();
    let mut c=Client::new(&root);
    c.call(json!({"op":"hello"}));
    let remote=json!({"op":"workspace","action":{"op":"remote_worktrees"}});
    let start=Instant::now();
    c.call(remote.clone());
    while !root.join("accepted").is_file() {
        assert!(start.elapsed()<Duration::from_secs(1),"slow fixture never took its connection");
        std::thread::sleep(Duration::from_millis(2));
    }
    let accepted=Instant::now();
    loop {
        let rows=c.call(remote.clone());
        if rows[0]["answers"]==true {
            assert_eq!(rows[0]["name"],"fast");
            assert_eq!(rows[0]["worktrees"][0]["windows"][0]["agent"],"claude");
            eprintln!("fast peer visible after {:?}, {:?} after the slow peer took its connection",start.elapsed(),accepted.elapsed());
            assert!(accepted.elapsed()<Duration::from_millis(200),"{:?}",accepted.elapsed());
            break;
        }
        assert!(start.elapsed()<Duration::from_secs(1),"{rows}");
        std::thread::sleep(Duration::from_millis(5));
    }
    let side=c.call(json!({"op":"side","group":"project"}));
    let trees: Vec<_> = side.as_array().unwrap().iter()
        .filter(|r| r["kind"]=="worktree" && r["machine"].is_null())
        .map(|r| r["note"].as_str().unwrap()).collect();
    assert_eq!(trees, ["main", "demo"]);
    let sample=side.as_array().unwrap().iter().find(|r| r["name"]=="Sample").unwrap();
    assert_eq!(sample["remote"],json!({"address":null,"target":"@fast","pane":"%1","offline":false}));
    let tree=side.as_array().unwrap().iter().find(|r| r["kind"]=="worktree" && r["machine"]=="fast").unwrap();
    assert_eq!(tree["note"],"fast · main");
    let grouped=c.call(json!({"op":"side","group":"state"}));
    let remote=grouped.as_array().unwrap().iter().find(|r| r["name"]=="Sample").unwrap();
    assert_eq!(remote["note"],"fast · project");
    let mut snapshot=||c.call(json!({"op":"sync"}))["workspace"]["machines"].clone();
    let rows=snapshot();
    assert_eq!(rows[0]["name"],"local","{rows}");
    assert_eq!(rows[1]["name"],"fast");
    assert_eq!(rows[1]["threads"][0]["agent"],"claude");
    assert!(rows[2]["since"].is_null(),"{rows}");
    std::thread::sleep(Duration::from_millis(5300).saturating_sub(accepted.elapsed()));
    let after=snapshot();
    assert_eq!(after[2]["answers"],false);
    assert!(after[2]["since"].is_number(),"{after}");
}

#[test]
fn find_appends_late_sources_and_returns_open_targets() {
    let (tmp,root)=project();
    let config=tmp.path().join("mallee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("tui.toml"),"new-layout = true\n").unwrap();
    std::fs::write(root.join("inbox.txt"),"sample").unwrap();
    let mut c=Client::at(&root,tmp.path());
    let place=json!({"checkout":root,"sides":1});
    let mut find=|words:&str|{
        let mut before=vec![];
        for _ in 0..100 {
            let result=c.call(json!({"op":"find","words":words,"place":place,"limit":100}));
            let rows=result["rows"].as_array().unwrap();
            assert!(rows.starts_with(&before));
            if result["pending"]==false{return rows.clone()}
            before=rows.clone();
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("lookup did not finish")
    };
    let rows=find("inbox");
    for kind in ["page","file"]{
        assert!(rows.iter().any(|r|r["opens"]["tab"]["kind"]==kind),"{rows:?}");
    }
    assert!(find("split").iter().any(|r|r["opens"]["kind"]=="action"));
    assert!(find("xyznotaword").is_empty());
}
