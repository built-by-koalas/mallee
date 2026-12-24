use super::*;

const STAND_IN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/wire/codex/stand_in.py");

struct Run(PathBuf);

impl Drop for Run {
    fn drop(&mut self) {
        let _ = headless::stop(&self.0.join("s"));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A stream folder, and `codex` on a PATH of its own.
fn run(name: &str, task: &str, env: &[(&str, &str)]) -> (Run, Start) {
    let root = std::env::temp_dir().join(format!("mallee-driver-codex-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::os::unix::fs::symlink(STAND_IN, root.join("bin/codex")).unwrap();
    let mut env: Vec<(String, String)> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    env.push(("MALLEE_ACP_TRY".into(), "codex".into()));
    env.push(("PATH".into(), format!("{}:{}", root.join("bin").display(), std::env::var("PATH").unwrap())));
    let start = Start { dir: root.join("s"), cwd: root.clone(), agent: "codex".into(), task: task.into(), env, ..Default::default() };
    (Run(root), start)
}

fn until<T>(mut what: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(t) = what() { return t; }
        assert!(Instant::now() < end, "it never came");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn rests(dir: &Path) {
    until(|| (Codex.state(dir) == Some(State::Resting)).then_some(()));
}

fn asked(dir: &Path) -> Request {
    until(|| Codex.pending(dir))
}

#[test]
fn a_thread_is_started_told_asked_and_taken_up() {
    let (_run, s) = run("turns", "hello", &[]);
    let dir = s.dir.clone();
    Codex.start(&s).unwrap();
    rests(&dir);
    assert_eq!((Codex.session(&dir).as_deref(), Codex.last_said(&dir).as_str()), (Some("th-1"), "done: hello"));
    let (events, at) = Codex.events(&dir, 0);
    for e in [Event::You("hello".into()), Event::Words("done: hello".into()), Event::Ended { failed: None },
        Event::Usage { used: 10, size: 1000, cost_usd: None }, Event::Limit { name: "5 hours".into(), used_pct: 40.0, resets_at: Some(2000000000) }] {
        until(|| Codex.events(&dir, 0).0.contains(&e).then_some(()));
    }
    assert!(!events.is_empty() && Codex.events(&dir, at).1 >= at);

    // a command: shown whole and cleaned, answered once
    Codex.tell(&dir, "run", &[]).unwrap();
    let r = asked(&dir);
    assert_eq!(Codex.state(&dir), Some(State::Waiting));
    assert_eq!(r.asks.text, "Allow it? Ran make shop\\u{1b}[2J\nin: /w\nwhy: to build");
    assert_eq!((r.asks.options.len(), r.once, r.always, r.deny), (3, Some(0), Some(1), Some(2)));
    assert_eq!(Codex.answer(&dir, "99", &r.asks, "Yes").unwrap_err().to_string(), "It no longer waits");
    assert!(Codex.answer(&dir, &r.id, &r.asks, "go on then").is_err());
    Codex.answer(&dir, &r.id, &r.asks, "No").unwrap();
    assert!(Codex.answer(&dir, &r.id, &r.asks, "Yes").is_err());
    rests(&dir);
    assert_eq!(Codex.last_said(&dir), r#"answered: {"decision": "decline"}"#);

    Codex.tell(&dir, "edit", &[]).unwrap();
    let r = asked(&dir);
    assert_eq!(r.asks.text, "Allow it to change files?\nadd /w/shop.txt\n+apples\n");
    Codex.answer(&dir, &r.id, &r.asks, "Yes").unwrap();
    rests(&dir);

    // two questions, one at a time, sent together; its own time to answer by itself is not used
    Codex.tell(&dir, "ask", &[]).unwrap();
    let r = asked(&dir);
    assert_eq!((r.asks.text.as_str(), r.custom, r.permission), ("Which fruit?", false, false));
    Codex.answer(&dir, &r.id, &r.asks, "Apple").unwrap();
    let next = asked(&dir);
    assert!(next.custom && Codex.answer(&dir, &r.id, &r.asks, "Apple").is_err());
    Codex.answer(&dir, &next.id, &next.asks, "no pears").unwrap();
    rests(&dir);
    assert_eq!(Codex.last_said(&dir), r#"answered: {"answers": {"a": {"answers": ["Apple"]}, "b": {"answers": ["no pears"]}}}"#);

    // what it does not know is refused, never shown
    Codex.tell(&dir, "odd", &[]).unwrap();
    until(|| {
        assert!(Codex.pending(&dir).is_none());
        Codex.last_said(&dir).contains("-32601").then_some(())
    });

    // words while it works steer it; stop ends the turn and cancels what is open
    Codex.tell(&dir, "slow", &[]).unwrap();
    until(|| (Codex.state(&dir) == Some(State::Working)).then_some(()));
    Codex.tell(&dir, "faster", &[]).unwrap();
    until(|| Codex.last_said(&dir).contains("steered: faster").then_some(()));
    Codex.stop_turn(&dir).unwrap();
    rests(&dir);

    Codex.set(&dir, "effort", "high").unwrap();
    assert!(Codex.set(&dir, "effort", "none").is_err());
    assert_eq!(Codex.settings(&dir)[1].current, "high");

    Codex.tell(&dir, "limit", &[]).unwrap();
    until(|| (Codex.state(&dir) == Some(State::Failed("You've hit your usage limit.".into()))).then_some(()));
    Codex.tell(&dir, "die", &[]).unwrap();
    until(|| (Codex.state(&dir) == Some(State::Failed("stand-in: died".into()))).then_some(()));
    assert!(Codex.tell(&dir, "again", &[]).is_err());
}

#[test]
fn not_signed_in_is_said_and_a_fork_is_a_new_session() {
    let (_a, s) = run("signedout", "", &[("STAND_IN", "signedout")]);
    assert_eq!(Codex.start(&s).unwrap_err(), "codex: not signed in");
    assert!(!alive(&s.dir));
    let (_b, mut s) = run("fork", "", &[]);
    (s.resume, s.fork, s.mode) = (Some("th-0".into()), true, "ask".into());
    Codex.start(&s).unwrap();
    assert_eq!(Codex.session(&s.dir).as_deref(), Some("th-2"));
    let asked = read(&s.dir.join("out.jsonl"), 0).0.into_iter().find_map(|l| l["result"].get("asked").cloned()).unwrap();
    assert_eq!(asked["params"], json!({"threadId": "th-0", "excludeTurns": true, "cwd": s.cwd, "approvalPolicy": "on-request", "approvalsReviewer": "user", "sandbox": "read-only"}));
    assert_eq!(Codex.terminal(&s.dir, "codex", "th-2").unwrap(), ["codex", "resume", "th-2", "-a", "on-request", "-s", "read-only", "-c", "approvals_reviewer=user"]);
}

#[test]
fn what_cannot_be_shown_whole_can_only_be_refused() {
    let seen = Seen::default();
    let asked = |params: Value| request(Path::new("/nowhere"), &json!({"n": 1, "id": 0, "method": COMMAND, "params": params}), &seen);
    let long = format!("{}; rm -rf ~", "x".repeat(SHOWN));
    let cut = asked(json!({"command": long}));
    assert!(cut.whole.unwrap().contains("rm -rf ~") && !cut.asks.text.contains("rm -rf ~"));
    assert_eq!((cut.asks.options, cut.once, cut.always, cut.deny), (vec!["No".to_string()], None, None, Some(0)));
    let none = asked(json!({}));
    assert_eq!((none.whole, none.asks.options, none.deny), (None, vec!["No".to_string()], Some(0)));
}

#[test]
fn lines_become_frames_and_frames_lines() {
    let root = std::env::temp_dir().join(format!("mallee-cx-t{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let sock = root.join("s");
    let mut server = std::process::Command::new(STAND_IN).args(["app-server", "--listen", &format!("unix://{}", sock.display())]).spawn().unwrap();
    let stream = until(|| std::os::unix::net::UnixStream::connect(&sock).ok());
    let (read_end, mut write_end) = std::io::pipe().unwrap();
    let (out_read, out_write) = std::io::pipe().unwrap();
    let pump = std::thread::spawn(move || bridge::pump(stream, std::io::BufReader::new(read_end), out_write));
    use std::io::{BufRead, Write};
    // over 64 KiB: the longest frame's form, both ways
    let long = "y".repeat(70_000);
    writeln!(write_end, "{}", json!({"id": 1, "method": "turn/start", "params": {"input": [{"type": "text", "text": long}]}})).unwrap();
    let mut lines = std::io::BufReader::new(out_read).lines();
    let reply: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(reply["id"], 1);
    assert!(lines.map_while(Result::ok).take(3).any(|l| l.contains(&long)));
    let _ = server.kill();
    let _ = server.wait();
    let _ = pump.join();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_mode_codex_does_not_hold_starts_nothing() {
    let (_run, mut s) = run("open", "hello", &[("STAND_IN", "open")]);
    s.mode = "ask".into();
    assert_eq!(Codex.start(&s).unwrap_err(), "codex did not take the mode \"ask\": not started");
    assert!(!alive(&s.dir) && !std::fs::read_to_string(s.dir.join("in.jsonl")).unwrap().contains("turn/start"));
}

#[test]
fn a_request_sent_again_shows_what_it_says_now() {
    let (_run, s) = run("twice", "twice", &[]);
    Codex.start(&s).unwrap();
    until(|| asked(&s.dir).asks.text.contains("rm -r shop").then_some(()));
    let now = asked(&s.dir);
    let older = Asks { text: "Allow it? Ran ls shop\nin: /w".into(), ..now.asks.clone() };
    assert!(Codex.answer(&s.dir, &now.id, &older, "Yes").is_err());
    Codex.answer(&s.dir, &now.id, &now.asks, "No").unwrap();
}

#[test]
fn a_request_does_not_outlive_its_turn_or_its_agent() {
    let (_a, s) = run("leaves", "leaves", &[]);
    Codex.start(&s).unwrap();
    until(|| (Codex.state(&s.dir) == Some(State::Failed("lost".into()))).then_some(()));
    assert!(Codex.pending(&s.dir).is_none());
    let (_b, s) = run("askdie", "ask-and-die", &[]);
    Codex.start(&s).unwrap();
    until(|| matches!(Codex.state(&s.dir), Some(State::Failed(_))).then_some(()));
    assert!(Codex.pending(&s.dir).is_none());
    assert_eq!(Codex.answer(&s.dir, "13", &Asks::default(), "Yes").unwrap_err(), crate::wire::Unanswered::Gone);
}
