//! Layer 8: live delivery, bounded reads, quotas, slow readers, lifetimes and expiring presence.
use super::*;
use mallee::relay::{LIMITS, Limits, serve_with};
use std::io::{BufRead, BufReader};
use std::sync::mpsc;
use std::time::{Duration, Instant};

// Generous for loaded build machines. A passing run never waits this long.
const WAIT: Duration = Duration::from_secs(60);

/// A relay served in this process, so a test can shrink its limits.
struct Local {
    input: BufReader<std::io::PipeReader>,
    output: Option<std::io::PipeWriter>,
    server: std::thread::JoinHandle<Result<(), String>>,
}

impl Local {
    fn open(dir: &Path, limits: Limits) -> Self {
        let (requests, output) = std::io::pipe().unwrap();
        let (input, replies) = std::io::pipe().unwrap();
        let root = dir.join("mallee");
        let server = std::thread::spawn(move || serve_with(&root, &limits, BufReader::new(requests), replies));
        Self { input: BufReader::new(input), output: Some(output), server }
    }
    fn resumed(dir: &Path, limits: Limits, client: &Client) -> Self {
        let mut local = Self::open(dir, limits);
        client.session.resume(&mut local.input, local.output.as_mut().unwrap()).unwrap();
        local
    }
    fn request(&mut self, line: &str) -> Value {
        writeln!(self.output.as_mut().unwrap(), "{line}").unwrap();
        self.receive()
    }
    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.input.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn close(mut self) -> Result<(), String> {
        self.output.take();
        self.server.join().unwrap()
    }
}

/// Frames from a pipe, readable with a timeout. The channel closes at end of stream.
fn frames(input: impl BufRead + Send + 'static) -> mpsc::Receiver<Value> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in input.lines() {
            let Ok(line) = line else { return };
            if tx.send(serde_json::from_str(&line).unwrap()).is_err() {
                return;
            }
        }
    });
    rx
}

fn watch(after: i64) -> String {
    json!({"op":"watch","log":"lab/l","after":after}).to_string()
}

fn append(s: &Server, ids: impl IntoIterator<Item = String>) -> Vec<Value> {
    let input: String =
        ids.into_iter().map(|id| format!("{}\n", s.ada.append_json("lab/l", &id, id.as_bytes()))).collect();
    s.serve(&input)
}

/// A watching relay process. A watch never reads stdin again, so end it explicitly.
struct Watching(std::process::Child);

impl Drop for Watching {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start a watch on a fresh relay process and return the frames it sends.
fn watcher(s: &Server, client: &Client, after: i64) -> (Watching, mpsc::Receiver<Value>) {
    let mut child = relay(s.path()).args(["serve", "--stdio"]).spawn().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    client.session.resume(&mut output, child.stdin.as_mut().unwrap()).unwrap();
    writeln!(child.stdin.as_mut().unwrap(), "{}", watch(after)).unwrap();
    (Watching(child), frames(output))
}

fn raw_pipe(s: &Server) -> Pipe {
    let mut p = Pipe::open(s.path());
    assert_eq!(p.receive()["relay"], 9);
    p
}

fn events(s: &Server) -> i64 {
    s.db().query_row("SELECT count(*) FROM thread_events", [], |r| r.get(0)).unwrap()
}

#[test]
fn watch_replays_to_a_boundary_then_streams_concurrent_appends_exactly_once() {
    let s = Server::new();
    let bo = s.register("bo");
    append(&s, ["r1".into(), "r2".into()]);
    let (_p, rx) = watcher(&s, &bo, 0);
    assert_eq!(rx.recv_timeout(WAIT).unwrap()["seq"], 1);
    assert_eq!(rx.recv_timeout(WAIT).unwrap()["seq"], 2);
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), json!({"op":"end","log":"lab/l","seq":2}));
    // Two writers race each other and the boundary. Every commit arrives once, in log order.
    std::thread::scope(|scope| {
        for name in ["x", "y"] {
            let s = &s;
            scope.spawn(move || append(s, (0..10).map(|i| format!("{name}{i}"))));
        }
    });
    let mut last = 2;
    let mut ids = std::collections::BTreeSet::new();
    while last < 22 {
        let frame = rx.recv_timeout(WAIT).unwrap();
        match frame["op"].as_str().unwrap() {
            "event" => {
                assert_eq!(frame["seq"], last + 1, "gap or duplicate: {frame}");
                assert!(ids.insert(frame["id"].as_str().unwrap().to_owned()));
                last += 1;
            }
            "end" => assert_eq!(frame["seq"], last),
            _ => panic!("{frame}"),
        }
    }
    assert_eq!(ids.len(), 20);
}

#[test]
fn removal_and_logout_cut_live_streams_before_the_next_event() {
    let s = Server::new();
    let bo = s.register("bo");
    let cy = s.register("cy");
    let (_w, rx) = watcher(&s, &cy, 0);
    assert_eq!(rx.recv_timeout(WAIT).unwrap()["op"], "end");
    let token = cy.credentials()["token"].as_str().unwrap().to_owned();
    assert_eq!(raw_pipe(&s).request(&json!({"op":"logout","token":token}).to_string())["op"], "loggedout");
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), json!({"op":"unauthorized"}));
    assert!(rx.recv_timeout(WAIT).is_err(), "the stream must close");

    let (mut w, rx) = watcher(&s, &bo, 0);
    assert_eq!(rx.recv_timeout(WAIT).unwrap()["op"], "end");
    let started = Instant::now();
    s.ada.changed(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"account","target":"bo"}));
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), json!({"op":"forbidden"}));
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    assert!(rx.recv_timeout(WAIT).is_err(), "the stream must close");
    assert!(w.0.wait().unwrap().success());
}

#[test]
fn watch_reports_rollback_and_divergence_like_read() {
    let s = Server::new();
    append(&s, ["a".into()]);
    let cp: String =
        s.db().query_row("SELECT digest FROM thread_events WHERE log='lab/l' AND seq=1", [], |r| r.get(0)).unwrap();
    let ask = |line: String| s.pipe().request(&line);
    assert_eq!(ask(watch(5)), json!({"op":"ahead"}));
    assert_eq!(
        ask(json!({"op":"watch","log":"lab/l","after":1,"checkpoint":"0".repeat(64)}).to_string())["op"],
        "diverged"
    );
    assert_eq!(ask(json!({"op":"watch","log":"lab/l","after":0,"checkpoint":cp}).to_string())["op"], "invalid");
    assert_eq!(raw_pipe(&s).request(&watch(0))["op"], "unauthorized");

    // A client that saw more than a restored relay quarantines instead of following it.
    let bo = s.register("bo");
    let old = s.snapshot();
    append(&s, ["b".into(), "c".into()]);
    let mut p = Pipe::open(s.path());
    bo.session.sync(bo.root(), "lab/l", &mut p.output, p.child.stdin.as_mut().unwrap()).unwrap();
    let mut p = Pipe::open(old.path());
    let err = bo
        .session
        .watch(
            bo.root(),
            "lab/l",
            &mut p.output,
            p.child.stdin.as_mut().unwrap(),
            &mut Vec::new(),
            &mut None,
            &mut false,
        )
        .unwrap_err();
    assert!(matches!(&err, mallee::relay::client::SyncError::Other(e) if e.contains("quarantined")), "{err:?}");
}

#[test]
fn a_client_watch_verifies_live_posts_survives_drops_and_resyncs_on_a_new_epoch() {
    let s = Server::new();
    let bo = s.register("bo");
    append(&s, ["old".into()]);
    let mut shown = None;
    let bo = &bo;
    let run = |shown: &mut Option<i64>, during: &dyn Fn(&mut std::process::Child)| {
        let mut p = Pipe::open(s.path());
        let mut stdin = p.child.stdin.take().unwrap();
        let mut display = Vec::new();
        // If `during` panics, the scope still joins the watcher, so end the relay to unblock it.
        struct Kill(u32);
        impl Drop for Kill {
            fn drop(&mut self) {
                let _ = Command::new("kill").args(["-9", &self.0.to_string()]).status();
            }
        }
        let pid = p.child.id();
        let result = std::thread::scope(|scope| {
            // Owned here, so unwinding drops it before the scope joins the watcher.
            let _relay = Kill(pid);
            let output = &mut p.output;
            let display = &mut display;
            let watching = scope
                .spawn(move || bo.session.watch(bo.root(), "lab/l", output, &mut stdin, display, shown, &mut false));
            during(&mut p.child);
            watching.join().unwrap()
        });
        (result.unwrap_err(), String::from_utf8(display).unwrap())
    };
    let local_head = || {
        let mut out = Vec::new();
        bo.session.read(bo.root(), "lab/l", &mut out).unwrap();
        String::from_utf8(out).unwrap().lines().count() as i64 - 1
    };
    let wait_for = |n: i64| {
        let start = Instant::now();
        while local_head() < n {
            assert!(start.elapsed() < WAIT, "bo never stored event {n}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    // A drop ends the watch with a retryable disconnect after storing what arrived.
    let (err, shown_text) = run(&mut shown, &|relay| {
        wait_for(1);
        append(&s, ["live".into()]);
        wait_for(2);
        relay.kill().unwrap();
    });
    assert!(matches!(&err, mallee::relay::client::SyncError::Other(e) if e == "relay disconnected"), "{err:?}");
    let ids: Vec<Value> = shown_text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert!(ids.iter().any(|v| v["id"] == "old") && ids.iter().any(|v| v["id"] == "live"), "{shown_text}");
    assert_eq!(shown, Some(2));
    // Reconnecting prints only what is new, and a rotation asks the caller to reconnect for keys.
    append(&s, ["missed".into()]);
    let (err, text) = run(&mut shown, &|_| {
        wait_for(3);
        s.register("cy");
        append(&s, ["rotated".into()]);
    });
    assert!(matches!(&err, mallee::relay::client::SyncError::Other(e) if e.contains("membership changed")), "{err:?}");
    assert!(text.contains("\"missed\"") && !text.contains("\"old\""), "{text}");
}

#[test]
fn reads_are_paged_and_sync_follows_every_page() {
    let s = Server::new();
    let bo = s.register("bo");
    append(&s, (0..5).map(|i| format!("p{i}")));
    let paged = || Limits { page: 2, ..LIMITS };
    let mut l = Local::resumed(s.path(), paged(), &s.ada);
    assert_eq!(l.request(r#"{"op":"read","log":"lab/l","after":0}"#)["seq"], 1);
    assert_eq!(l.receive()["seq"], 2);
    assert_eq!(l.receive(), json!({"op":"end","log":"lab/l","seq":2,"more":true}));
    l.close().unwrap();
    let mut l = Local::open(s.path(), paged());
    bo.session.sync(bo.root(), "lab/l", &mut l.input, l.output.as_mut().unwrap()).unwrap();
    l.close().unwrap();
    let mut out = Vec::new();
    bo.session.read(bo.root(), "lab/l", &mut out).unwrap();
    assert!(String::from_utf8(out).unwrap().ends_with("{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":5}\n"));
    // A relay that claims more without progress is refused instead of looping.
    let (ok, _) = bo.scripted("lab/l", b"{\"op\":\"end\",\"log\":\"lab/l\",\"seq\":5,\"more\":true}\n");
    assert!(!ok);
}

#[test]
fn quotas_refuse_new_events_but_keep_receipts_and_drafts() {
    let s = Server::new();
    let thread = || Limits { thread_events: 2, ..LIMITS };
    let mut l = Local::resumed(s.path(), thread(), &s.ada);
    let a = s.ada.append_json("lab/l", "a", b"a");
    assert_eq!(l.request(&a)["seq"], 1);
    assert_eq!(l.request(&s.ada.append_json("lab/l", "b", b"b"))["seq"], 2);
    assert_eq!(l.request(&s.ada.append_json("lab/l", "c", b"c")), json!({"op":"quota"}));
    assert_eq!(l.request(&a)["seq"], 1, "a retry of a committed event keeps its receipt");
    assert_eq!(l.request(&s.ada.append_json("lab/a", "c", b"c"))["seq"], 1, "the quota is per thread");
    l.close().unwrap();

    let mut l = Local::resumed(s.path(), Limits { store_bytes: 1, ..LIMITS }, &s.ada);
    assert_eq!(l.request(&s.ada.append_json("lab/b", "d", b"d")), json!({"op":"quota"}));
    l.close().unwrap();
    s.ada.queue("kept", b"kept").unwrap();
    let mut l = Local::open(s.path(), thread());
    let err = s.ada.session.sync(s.ada.root(), "lab/l", &mut l.input, l.output.as_mut().unwrap()).unwrap_err();
    assert!(matches!(&err, mallee::relay::client::SyncError::Other(e) if e.contains("quota")), "{err:?}");
    l.close().unwrap();
    // The draft survives and goes out once there is room.
    let mut p = Pipe::open(s.path());
    s.ada.session.sync(s.ada.root(), "lab/l", &mut p.output, p.child.stdin.as_mut().unwrap()).unwrap();
    assert_eq!(events(&s), 4);
}

#[test]
fn slow_readers_are_cut_off_without_stalling_other_writers() {
    let s = Server::new();
    let bo = s.register("bo");
    // More frames than the 64-frame queue plus the pipe buffer can hold.
    let big = vec![7u8; 8 * 1024];
    let input: String =
        (0..100).map(|i| format!("{}\n", s.ada.append_json("lab/l", &format!("big{i}"), &big))).collect();
    assert!(s.serve(&input).iter().all(|r| r["op"] == "stored"));
    let mut l = Local::resumed(s.path(), Limits { patience: Duration::from_millis(300), ..LIMITS }, &bo);
    writeln!(l.output.as_mut().unwrap(), "{}", watch(0)).unwrap();
    // bo never reads. Others keep writing while the stalled worker waits.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(s.pipe().request(&s.ada.append_json("lab/l", "meanwhile", b"m"))["op"], "stored");
    let started = Instant::now();
    while !l.server.is_finished() {
        assert!(started.elapsed() < WAIT, "a stalled reader held its worker");
        std::thread::sleep(Duration::from_millis(20));
    }
    let err = l.server.join().unwrap().unwrap_err();
    assert!(err.contains("slow relay reader"), "{err}");
}

#[test]
fn connections_end_after_their_lifetime() {
    let s = Server::new();
    let limits = || Limits { lifetime: Duration::from_secs(8), ..LIMITS };
    let mut l = Local::resumed(s.path(), limits(), &s.ada);
    let started = Instant::now();
    assert_eq!(l.request(&watch(0))["op"], "end");
    let mut rest = String::new();
    assert_eq!(l.input.read_line(&mut rest).unwrap(), 0, "the stream closes at the deadline");
    assert!(started.elapsed() < WAIT);
    l.close().unwrap();
    // An idle request loop stops serving once the deadline passes.
    let mut l = Local::resumed(s.path(), limits(), &s.ada);
    std::thread::sleep(Duration::from_millis(8500));
    writeln!(l.output.as_mut().unwrap(), r#"{{"op":"read","log":"lab/l","after":0}}"#).unwrap();
    let mut reply = String::new();
    assert_eq!(l.input.read_line(&mut reply).unwrap(), 0, "{reply}");
    l.close().unwrap();
}

#[test]
fn heartbeats_recheck_access_on_a_quiet_stream() {
    let s = Server::new();
    let mut l = Local::resumed(s.path(), Limits { heartbeat: Duration::from_millis(200), ..LIMITS }, &s.ada);
    assert_eq!(l.request(&watch(0)), json!({"op":"end","log":"lab/l","seq":0}));
    assert_eq!(l.receive(), json!({"op":"end","log":"lab/l","seq":0}));
    // The session lapses with the clock. No commit wakes the stream, so only a heartbeat can notice.
    s.db().execute("UPDATE sessions SET expires = unixepoch() + 1", []).unwrap();
    let started = Instant::now();
    loop {
        let seen = l.receive();
        if seen["op"] == "unauthorized" {
            break;
        }
        assert_eq!(seen, json!({"op":"end","log":"lab/l","seq":0}));
        assert!(started.elapsed() < Duration::from_secs(4));
    }
}

#[test]
fn presence_expires_follows_membership_and_never_enters_the_log() {
    let s = Server::new();
    let bo = s.register("bo");
    append(&s, ["a".into()]);
    let before: String = s.db().query_row("SELECT group_concat(digest) FROM thread_events", [], |r| r.get(0)).unwrap();
    let here = |client: &Client, ttl: u32| {
        let mut l = Local::resumed(s.path(), LIMITS, client);
        let reply = l.request(&json!({"op":"presence","log":"lab/l","ttl":ttl}).to_string());
        l.close().unwrap();
        reply
    };
    let accounts = |reply: &Value| -> Vec<String> {
        reply["here"].as_array().unwrap().iter().map(|h| h["account"].as_str().unwrap().to_owned()).collect()
    };
    let ada = s.ada.credentials()["user"]["account"].as_str().unwrap().to_owned();
    let bo_id = bo.credentials()["user"]["account"].as_str().unwrap().to_owned();
    assert_eq!(accounts(&here(&s.ada, 60)), std::slice::from_ref(&ada));
    assert_eq!(accounts(&here(&bo, 1)).len(), 2);
    let after: String = s.db().query_row("SELECT group_concat(digest) FROM thread_events", [], |r| r.get(0)).unwrap();
    assert_eq!(before, after, "presence must not touch the ordered log");
    std::thread::sleep(Duration::from_millis(2100));
    assert_eq!(accounts(&here(&s.ada, 60)), std::slice::from_ref(&ada), "bo's presence expired");
    assert_eq!(accounts(&here(&bo, 60)).len(), 2);
    assert!(accounts(&here(&bo, 0)).iter().all(|a| *a != bo_id), "ttl 0 leaves");
    here(&bo, 60);
    s.ada.changed(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"account","target":"bo"}));
    assert_eq!(accounts(&here(&s.ada, 60)), [ada], "a removed member disappears at once");
    assert_eq!(here(&bo, 60), json!({"op":"forbidden"}));
    assert_eq!(here(&s.ada, 301), json!({"op":"invalid"}));
    let mut l = Local::open(s.path(), LIMITS);
    assert_eq!(l.receive()["relay"], 9);
    assert_eq!(l.request(r#"{"op":"presence","log":"lab/l","ttl":5}"#), json!({"op":"unauthorized"}));
}

#[test]
fn schema_7_upgrade_adds_presence_and_keeps_posts_and_drafts() {
    let s = Server::new();
    let sync = || {
        let mut p = Pipe::open(s.path());
        s.ada.session.sync(s.ada.root(), "lab/l", &mut p.output, p.child.stdin.as_mut().unwrap()).unwrap();
    };
    s.ada.queue("kept", b"kept").unwrap();
    sync();
    s.ada.queue("draft", b"draft").unwrap();
    s.db().execute_batch("DROP TABLE presence; PRAGMA user_version=7;").unwrap();
    let copy = std::fs::read_dir(s.ada.root().join("relay"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "db"))
        .unwrap();
    rusqlite::Connection::open(copy).unwrap().pragma_update(None, "user_version", 7).unwrap();
    sync();
    assert_eq!(events(&s), 2);
    assert_eq!(s.pipe().request(r#"{"op":"presence","log":"lab/l","ttl":5}"#)["op"], "present");
}

/// Reports each printed line, so a test can act once a client is live.
struct Lines(mpsc::Sender<()>);

impl Write for Lines {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = self.0.send(());
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_live_stream_cannot_inject_a_removed_members_old_epoch_post() {
    let s = Server::new();
    let bo = s.register("bo");
    let (_, old) = bo.seal("lab/l", "late", b"after removal");
    s.ada.changed(s.path(), "lab", json!({"action":"thread_unshare","thread":"l","kind":"account","target":"bo"}));
    s.ada.membership(s.path(), Membership::Rotate { org: "lab", thread: "l" }).unwrap();
    append(&s, ["new".into()]);
    let mut p = Pipe::open(s.path());
    let mut stdin = p.child.stdin.take().unwrap();
    let (tx, live) = mpsc::channel();
    let err = std::thread::scope(|scope| {
        let output = &mut p.output;
        let ada = &s.ada;
        let watching = scope.spawn(move || {
            ada.session.watch(ada.root(), "lab/l", output, &mut stdin, &mut Lines(tx), &mut None, &mut false)
        });
        // Printing starts only after the replay boundary. If it never does, the watch has already failed.
        if live.recv_timeout(WAIT).is_ok() {
            s.db()
                .execute(
                    "INSERT INTO thread_events(log,seq,id,body,digest) VALUES('lab/l',2,'late',?1,?2)",
                    rusqlite::params![STANDARD.decode(&old).unwrap(), "2".repeat(64)],
                )
                .unwrap();
        } else {
            p.child.kill().unwrap();
        }
        watching.join().unwrap().unwrap_err()
    });
    p.child.kill().unwrap();
    assert!(matches!(&err, mallee::relay::client::SyncError::Other(e) if e.contains("older epoch")), "{err:?}");
}

#[test]
fn presence_hides_expired_devices_and_revoked_sessions_and_lists_a_member_once() {
    let s = Server::new();
    let bo = s.register("bo");
    let cy = s.register("cy");
    // Two routes to the thread must not list bo twice.
    s.ada.changed(s.path(), "lab", json!({"action":"group_create","group":"design"}));
    s.ada.changed(s.path(), "lab", json!({"action":"group_add","group":"design","account":"bo"}));
    s.ada.changed(s.path(), "lab", json!({"action":"thread_share","thread":"l","kind":"group","target":"design"}));
    let here = |client: &Client| {
        let reply = client.pipe(s.path()).request(r#"{"op":"presence","log":"lab/l","ttl":300}"#);
        let mut devices: Vec<String> =
            reply["here"].as_array().unwrap().iter().map(|h| h["device"].as_str().unwrap().to_owned()).collect();
        devices.sort();
        devices
    };
    let sorted = |clients: &[&Client]| {
        let mut devices: Vec<String> = clients.iter().map(|c| c.session.device().unwrap()).collect();
        devices.sort();
        devices
    };
    here(&bo);
    here(&cy);
    assert_eq!(here(&s.ada), sorted(&[&s.ada, &bo, &cy]));
    s.ada.changed(s.path(), "lab", json!({"action":"revoke","account":"bo"}));
    assert_eq!(here(&s.ada), sorted(&[&s.ada, &cy]), "a revoked session is gone");
    s.db()
        .execute("UPDATE device_keys SET expires=unixepoch() WHERE signing=?1", [cy.session.device().unwrap()])
        .unwrap();
    assert_eq!(here(&s.ada), sorted(&[&s.ada]), "an expired device is gone");
}

#[test]
fn bad_names_and_unknown_remotes_are_refused_before_the_keychain_or_disk() {
    let dir = tempfile::tempdir().unwrap();
    let fails = |args: &[&str], expected: &str| {
        let result = run(dir.path(), args, b"");
        let error = String::from_utf8_lossy(&result.stderr).into_owned();
        assert!(!result.status.success() && error.contains(expected), "{args:?}: {error}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "{args:?} touched the data directory");
    };
    for command in [&["whoami"][..], &["login", "ada"], &["logout"], &["watch", "lab/l"], &["roster", "fingerprint"]] {
        fails(&[command, &["--remote", "nope"]].concat(), "no relay remote named nope");
        fails(&[command, &["--remote", "--stdio"]].concat(), "invalid relay remote name");
    }
    fails(&["whoami", "--stdio", "--remote", "lab"], "mallee relay serve --stdio");
    fails(&["login", "Ada"], "account names start with");
    fails(&["signup", "Ada", "--password-stdin"], "account names start with");
    fails(&["remote", "remove", "nope"], "no relay remote named nope");
}
