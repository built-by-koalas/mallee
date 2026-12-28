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

/// Append server messages to an active turn. The stand-in won't resolve these requests for us.
fn stream(name: &str) -> (Run, PathBuf, std::fs::File) {
    let (guard, s) = run(name, "slow", &[]);
    Codex.start(&s).unwrap();
    until(|| Seen::of(&s.dir).turn);
    let out = std::fs::OpenOptions::new().append(true).open(s.dir.join("out.jsonl")).unwrap();
    (guard, s.dir, out)
}

#[test]
fn async_choice_reopens_once_and_starts_one_follow_up() {
    let (_guard, s) = run("async-fruit", "fruit", &[]);
    Codex.start(&s).unwrap();
    let q = asked(&s.dir);
    assert_eq!(Codex.state(&s.dir), Some(State::Waiting));
    assert_eq!(q.asks.options, ["Pear", "Plum"]);
    assert!(!q.permission && !q.custom);
    assert!(Codex.answer_as(&s.dir, &q.id, &q.asks, Answer::Words("other")).is_err());
    assert!(Codex.answer_as(&s.dir, "stale", &q.asks, Answer::Choice(0)).is_err());
    std::thread::scope(|scope| {
        let send = || Codex.answer_as(&s.dir, &q.id, &q.asks, Answer::Choice(1));
        let one = scope.spawn(send);
        let two = scope.spawn(send);
        assert_ne!(one.join().unwrap().is_ok(), two.join().unwrap().is_ok());
    });
    assert!(Codex.answer_as(&s.dir, &q.id, &q.asks, Answer::Choice(0)).is_err());
    rests(&s.dir);
    SEEN.lock().unwrap().remove(&s.dir);
    assert!(Codex.pending(&s.dir).is_none());
    assert_eq!(Seen::of(&s.dir).said, "done: Plum");
}

#[test]
fn active_async_question_steers_only_once_even_after_a_reconnect() {
    let (_guard, s) = run("working-choice", "fruit-working", &[]);
    Codex.start(&s).unwrap();
    let q = asked(&s.dir);
    assert_eq!(Codex.state(&s.dir), Some(State::Waiting));
    Codex.answer_as(&s.dir, &q.id, &q.asks, Answer::Choice(1)).unwrap();
    SEEN.lock().unwrap().remove(&s.dir);
    assert!(Codex.pending(&s.dir).is_none());
    assert!(Codex.answer_as(&s.dir, &q.id, &q.asks, Answer::Choice(0)).is_err());
    let lines = read(&s.dir.join("in.jsonl"), 0).0;
    let sent: Vec<_> = lines.iter().filter(|v| v["method"] == "turn/steer").collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["params"]["expectedTurnId"], "tu-1");
    assert_eq!(sent[0]["params"]["input"][0]["text"], "Plum");
}

#[test]
fn streamed_async_question_waits_and_can_be_dismissed_without_a_send() {
    let (_guard, s) = run("async-item", "fruit-item", &[]);
    Codex.start(&s).unwrap();
    let q = asked(&s.dir);
    assert_eq!(q.asks.options, ["Pear", "Plum"]);
    assert!(Codex.tell(&s.dir, "unreviewed follow-up", &[]).is_err());
    Codex.stop_turn(&s.dir).unwrap();
    rests(&s.dir);
    SEEN.lock().unwrap().remove(&s.dir);
    assert!(Codex.pending(&s.dir).is_none());
    assert!(Codex.answer_as(&s.dir, &q.id, &q.asks, Answer::Choice(0)).is_err());
    let count = || read(&s.dir.join("in.jsonl"), 0).0.iter().filter(|v| v["method"] == "turn/start").count();
    assert_eq!(count(), 1);
    Codex.tell(&s.dir, "after stop", &[]).unwrap();
    rests(&s.dir);
    assert_eq!(Seen::of(&s.dir).said, "done: after stop");
    assert_eq!(count(), 2);
}

#[test]
fn only_this_threads_requests_can_be_shown_or_answered() {
    let (_run, dir, mut out) = stream("foreign");
    let other = json!({"id":17,"method":COMMAND,"params":{"threadId":"other","turnId":"b1","itemId":"c","command":"pwd","cwd":"/work"}});
    write(&mut out, &other).unwrap();
    let unowned = json!({"id":18,"method":COMMAND,"params":{"command":"pwd","cwd":"/work"}});
    write(&mut out, &unowned).unwrap();
    assert!(Codex.pending(&dir).is_none());
    let expected = request(&other, &Seen::default(), &Map::new()).asks;
    assert!(Codex.answer(&dir, "1", &expected, "Yes").is_err());
    assert!(!read(&dir.join("in.jsonl"), 0).0.iter().any(|r| r["id"] == 17 || r["id"] == 18));
}

#[test]
fn a_rename_names_both_ends_of_the_edit() {
    let change = json!({"type":"fileChange","id":"f","status":"declined","changes":[
        {"path":"a, b","kind":{"type":"update","move_path":"c"}},{"path":"d","kind":{"type":"delete"}}]});
    let events = item(&change, true);
    assert!(matches!(events.as_slice(), [Event::Step { files: Some(files), status: Status::Declined, .. }] if files == &["a, b", "c", "d"]));
}

#[test]
fn a_foreign_patch_or_resolution_cannot_change_a_local_file_card() {
    let (_run, dir, mut out) = stream("patch");
    let changes = |path| json!([{"path":path,"kind":{"type":"add"},"diff":"+line"}]);
    let item = |thread, path| json!({"method":"item/started","params":{"threadId":thread,
        "item":{"type":"fileChange","id":"f","changes":changes(path)}}});
    write(&mut out, &item("th-1", "mine")).unwrap();
    write(&mut out, &item("other", "wrong")).unwrap();
    write(&mut out, &json!({"method":"item/fileChange/patchUpdated","params":{"threadId":"other","itemId":"f","changes":changes("theirs")}})).unwrap();
    write(&mut out, &json!({"id":19,"method":FILES,"params":{"threadId":"th-1","turnId":"tu-1","itemId":"f"}})).unwrap();
    let here = Codex.pending(&dir).unwrap();
    assert_eq!(here.asks.text, "Allow it to change files?\nadd mine\n  +line");
    write(&mut out, &json!({"method":"serverRequest/resolved","params":{"threadId":"other","requestId":19}})).unwrap();
    assert_eq!(Codex.pending(&dir).unwrap().id, here.id);
}

#[test]
fn an_approval_cannot_be_replayed_if_the_answer_log_fails() {
    let (_run, dir, mut out) = stream("once");
    write(&mut out, &json!({"id":18,"method":COMMAND,"params":{"threadId":"th-1","turnId":"tu-1","command":"pwd"}})).unwrap();
    let q = Codex.pending(&dir).unwrap();
    std::fs::create_dir(dir.join("answered.jsonl")).unwrap();
    let send = || Codex.answer(&dir, &q.id, &q.asks, "Yes");
    send().unwrap();
    SEEN.lock().unwrap().remove(&dir);
    assert_eq!(send(), Err(super::super::Unanswered::Gone));
    let told = read(&dir.join("in.jsonl"), 0).0;
    assert_eq!(told.iter().filter(|r| r["id"] == 18 && r["result"]["decision"] == "accept").count(), 1);
    assert!(Codex.pending(&dir).is_none());
}

#[test]
fn an_unreadable_reply_cannot_be_retried_from_a_second_client() {
    use std::os::unix::fs::PermissionsExt;
    let (_run, dir, mut out) = stream("unreadable");
    write(&mut out, &json!({"id":18,"method":COMMAND,"params":{"threadId":"th-1","turnId":"tu-1","command":"pwd"}})).unwrap();
    let q = Codex.pending(&dir).unwrap();
    let send = || Codex.answer(&dir, &q.id, &q.asks, "Yes");
    send().unwrap();
    let log = dir.join("in.jsonl");
    let before = std::fs::read(&log).unwrap();
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o200)).unwrap();
    SEEN.lock().unwrap().remove(&dir);
    assert!(send().is_err());
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(std::fs::read(&log).unwrap(), before);
    // A short read just before the receipt's newline must also withhold the offer.
    std::fs::write(&log, &before[..before.len() - 1]).unwrap();
    SEEN.lock().unwrap().remove(&dir);
    assert!(Codex.pending(&dir).is_none());
    assert!(send().is_err());
    std::fs::write(&log, &before).unwrap();
    assert!(Codex.pending(&dir).is_none());
    // An active thread must at least have its opening request, even on a fresh read.
    std::fs::write(&log, "").unwrap();
    SEEN.lock().unwrap().remove(&dir);
    assert!(send().is_err());
}

#[test]
fn a_malformed_reply_line_is_not_evidence_that_nothing_went() {
    let (_run, dir, mut out) = stream("corrupt-reply");
    write(&mut out, &json!({"id":18,"method":COMMAND,"params":{"threadId":"th-1","turnId":"tu-1","command":"pwd"}})).unwrap();
    let q = Codex.pending(&dir).unwrap();
    std::io::Write::write_all(&mut lock(&dir).unwrap(), b"{broken}\n").unwrap();
    assert!(Codex.answer(&dir, &q.id, &q.asks, "Yes").is_err());
    assert!(Codex.pending(&dir).is_none());
}

#[test]
fn a_damaged_receipt_cannot_reopen_a_sent_approval() {
    let (_run, dir, mut out) = stream("bad-receipt");
    for id in [18, 19] {
        write(&mut out, &json!({"id":id,"method":COMMAND,"params":{"threadId":"th-1","turnId":"tu-1","command":"pwd"}})).unwrap();
    }
    let q = Codex.pending(&dir).unwrap();
    let send = || Codex.answer(&dir, &q.id, &q.asks, "Yes");
    send().unwrap();
    let log = dir.join("in.jsonl");
    let original = std::fs::read_to_string(&log).unwrap();
    // Detach the fixture from tail -f. Truncating its live input can replay turn/start and close both requests.
    std::fs::rename(&log, dir.join("original.jsonl")).unwrap();
    // 2 is a real number, but belongs to the other request.
    for number in ["null", "0", "2", "3", r#""1""#] {
        let damaged = original.replace(r#""mallee":1"#, &format!(r#""mallee":{number}"#));
        assert_ne!(original, damaged);
        std::fs::write(&log, &damaged).unwrap();
        SEEN.lock().unwrap().remove(&dir);
        assert!(send().is_err(), "{number}");
        assert!(Codex.pending(&dir).is_none());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), damaged);
    }
    std::fs::write(&log, original).unwrap();
    SEEN.lock().unwrap().remove(&dir);
    assert_eq!(Codex.pending(&dir).unwrap().id, "2");
}

#[test]
fn an_old_reply_requires_its_separate_receipt() {
    let (_run, dir, mut out) = stream("old-reply");
    write(&mut out, &json!({"id":18,"method":COMMAND,"params":{"threadId":"th-1","turnId":"tu-1","command":"pwd"}})).unwrap();
    let q = Codex.pending(&dir).unwrap();
    write(&mut lock(&dir).unwrap(), &json!({"id":18,"result":{"decision":"accept"}})).unwrap();
    let before = std::fs::read(dir.join("in.jsonl")).unwrap();
    for entry in ["", "1", "bad\n", "null\n", "2\n", "1\n"] {
        std::fs::write(dir.join("answered.jsonl"), entry).unwrap();
        SEEN.lock().unwrap().remove(&dir);
        assert!(Codex.answer(&dir, &q.id, &q.asks, "Yes").is_err(), "{entry:?}");
        assert!(Codex.pending(&dir).is_none());
        assert_eq!(std::fs::read(dir.join("in.jsonl")).unwrap(), before);
        assert_eq!(Codex.state(&dir) == Some(State::Working), entry == "1\n");
    }
}

#[test]
fn a_spare_receipt_after_an_old_pair_prevents_a_retry() {
    let (_run, dir, mut out) = stream("spare-receipt");
    for id in [17, 18] {
        write(&mut out, &json!({"id":id,"method":COMMAND,"params":{"threadId":"th-1","turnId":"tu-1","command":"pwd"}})).unwrap();
    }
    write(&mut lock(&dir).unwrap(), &json!({"id":17,"result":{"decision":"accept"}})).unwrap();
    let receipts = dir.join("answered.jsonl");
    std::fs::write(&receipts, "1\n").unwrap();
    let q = Codex.pending(&dir).unwrap();
    assert_eq!(q.id, "2");
    let before = std::fs::read(dir.join("in.jsonl")).unwrap();
    for entries in ["1\n2\n", "1\n2", "1\nnull\n", "1\nbad\n"] {
        std::fs::write(&receipts, entries).unwrap();
        SEEN.lock().unwrap().remove(&dir);
        assert!(Codex.answer(&dir, &q.id, &q.asks, "Yes").is_err(), "{entries:?}");
        assert!(Codex.pending(&dir).is_none());
        assert_eq!(std::fs::read(dir.join("in.jsonl")).unwrap(), before);
    }
}

#[test]
fn a_method_cannot_hide_a_reply_or_its_receipt() {
    let (_run, dir, mut out) = stream("conflicting-method");
    write(&mut out, &json!({"id":18,"method":COMMAND,"params":{"threadId":"th-1","turnId":"tu-1","command":"pwd"}})).unwrap();
    let q = Codex.pending(&dir).unwrap();
    let log = dir.join("in.jsonl");
    let start = std::fs::read(&log).unwrap();
    for reply in [
        json!({"id":18,"method":"","result":{"decision":"accept"},"_meta":{"mallee":1}}),
        json!({"id":18,"method":"turn/start","result":{"decision":"accept"}}),
        json!({"id":18,"method":"turn/start","error":{"code":-32601}}),
        json!({"id":18,"method":"turn/start","_meta":{"mallee":1}}),
    ] {
        std::fs::write(&log, &start).unwrap();
        write(&mut lock(&dir).unwrap(), &reply).unwrap();
        let before = std::fs::read(&log).unwrap();
        SEEN.lock().unwrap().remove(&dir);
        assert!(Codex.answer(&dir, &q.id, &q.asks, "Yes").is_err(), "{reply}");
        assert!(Codex.pending(&dir).is_none());
        assert_eq!(std::fs::read(&log).unwrap(), before);
    }
}

#[test]
fn a_damaged_saved_answer_cannot_reopen_the_first_field() {
    let (_run, s) = run("broken-field", "ask-same", &[]);
    Codex.start(&s).unwrap();
    let first = asked(&s.dir);
    Codex.answer(&s.dir, &first.id, &first.asks, "Apple").unwrap();
    let next = asked(&s.dir);
    let saved = s.dir.join(format!("answers-{}.json", first.id));
    let good = std::fs::read(&saved).unwrap();
    for damaged in ["{", "{}", r#"{"b":{"answers":["Pear"]}}"#, r#"{"a":null}"#,
        r#"{"a":{"answers":[]}}"#, r#"{"a":{"answers":["Green"]}}"#] {
        std::fs::write(&saved, damaged).unwrap();
        assert!(Codex.answer(&s.dir, &next.id, &next.asks, "Pear").is_err(), "{damaged}");
        assert!(Codex.pending(&s.dir).is_none(), "{damaged}");
        assert!(matches!(Codex.state(&s.dir), Some(State::Failed(_))));
        assert!(Codex.answer(&s.dir, &first.id, &first.asks, "Pear").is_err());
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), damaged);
    }
    std::fs::write(&saved, good).unwrap();
    assert_eq!(Codex.pending(&s.dir).unwrap().id, next.id);
    assert_eq!(Codex.state(&s.dir), Some(State::Waiting));
}

#[test]
fn two_fields_with_the_same_id_cannot_be_answered_as_one() {
    let (_run, dir, mut out) = stream("repeated-field");
    let ask = json!({"id":9,"method":QUESTIONS,"params":{"threadId":"th-1","turnId":"tu-1",
        "questions":[{"id":"a","question":"Colour?","options":[{"label":"Red"},{"label":"Blue"}]},
                     {"id":"a","question":"Size?","options":[{"label":"Small"},{"label":"Large"}]}]}});
    write(&mut out, &ask).unwrap();
    let first = request(&ask, &Seen::default(), &Map::new());
    assert!(Codex.answer(&dir, "1", &first.asks, "Red").is_err());
    assert!(Codex.pending(&dir).is_none());
    assert!(matches!(Codex.state(&dir), Some(State::Failed(_))));
    assert!(!read(&dir.join("in.jsonl"), 0).0.iter().any(|l| l["id"] == 9));
}

#[test]
fn an_unsent_final_answer_keeps_the_previous_fields() {
    let (_run, s) = run("retry-last", "ask", &[]);
    Codex.start(&s).unwrap();
    let first = asked(&s.dir);
    Codex.answer(&s.dir, &first.id, &first.asks, "Apple").unwrap();
    let last = asked(&s.dir);
    assert!(Codex.answer(&s.dir, &last.id, &last.asks, &"x".repeat(super::super::LINE)).is_err());
    assert_eq!(Codex.pending(&s.dir).unwrap().id, last.id);
    Codex.answer(&s.dir, &last.id, &last.asks, "again").unwrap();
    rests(&s.dir);
    assert!(Codex.last_said(&s.dir).contains("Apple"));
}

#[test]
fn edits_keep_the_human_reviewer_through_followups() {
    let (_run, mut s) = run("edits", "first", &[]);
    s.mode = "edits".into();
    Codex.start(&s).unwrap();
    rests(&s.dir);
    assert_eq!(Codex.mode(&s.dir).as_deref(), Ok("edits"));
    Codex.tell(&s.dir, "next", &[]).unwrap();
    rests(&s.dir);
    let lines = read(&s.dir.join("in.jsonl"), 0).0;
    let turns: Vec<_> = lines.iter().filter(|v| v["method"] == "turn/start").collect();
    assert_eq!(turns.len(), 2);
    for turn in turns {
        assert_eq!(turn["params"]["sandboxPolicy"]["type"], "workspaceWrite");
        assert_eq!(turn["params"]["approvalsReviewer"], "user");
        assert_eq!(turn["params"]["approvalPolicy"], "on-request");
    }
}

#[test]
fn returning_to_the_opening_settings_beats_an_older_local_mode() {
    let (_run, mut s) = run("back-to-ask", "hello", &[]);
    s.mode = "ask".into();
    Codex.start(&s).unwrap();
    rests(&s.dir);
    Codex.set(&s.dir, "mode", "auto").unwrap();
    Codex.tell(&s.dir, "next", &[]).unwrap();
    rests(&s.dir);
    let mut out = std::fs::OpenOptions::new().append(true).open(s.dir.join("out.jsonl")).unwrap();
    write(&mut out, &json!({"method":"thread/settings/updated","params":{"threadId":"th-1",
        "threadSettings":{"approvalPolicy":"on-request","approvalsReviewer":"user","sandboxPolicy":{"type":"readOnly"}}}})).unwrap();
    Codex.tell(&s.dir, "again", &[]).unwrap();
    let told = read(&s.dir.join("in.jsonl"), 0).0;
    let params = &told.last().unwrap()["params"];
    assert_eq!(params["approvalsReviewer"], "user");
    assert_eq!(params["sandboxPolicy"]["type"], "readOnly");
    assert_eq!(Codex.mode(&s.dir).as_deref(), Ok("ask"));
}

#[test]
fn the_question_keeps_its_qualifier_and_each_choice_its_original_value() {
    let (_run, dir, mut out) = stream("qualifier");
    let question = "x".repeat(2000) + " only in the temporary folder";
    let options = json!([{"label":"Red\nBlue"},{"label":"Red\\nBlue"}]);
    write(&mut out, &json!({"id":9,"method":QUESTIONS,"params":{"threadId":"th-1","turnId":"tu-1",
        "questions":[{"id":"a","question":question,"options":options},{"id":"b","question":"Again?","options":options}]}})).unwrap();
    let q = Codex.pending(&dir).unwrap();
    assert_ne!(q.asks.options[0], q.asks.options[1]);
    assert!(q.asks.text.ends_with(" only in the temporary folder"));
    Codex.answer(&dir, &q.id, &q.asks, &q.asks.options[0]).unwrap();
    let q = Codex.pending(&dir).unwrap();
    Codex.answer(&dir, &q.id, &q.asks, &q.asks.options[1]).unwrap();
    let told = read(&dir.join("in.jsonl"), 0).0;
    assert_eq!(told.last().unwrap()["result"]["answers"], json!({"a":{"answers":["Red\nBlue"]},"b":{"answers":["Red\\nBlue"]}}));
}

#[test]
fn a_question_too_large_for_the_card_can_only_be_skipped() {
    let (_run, dir, mut out) = stream("cut-question");
    write(&mut out, &json!({"id":9,"method":QUESTIONS,"params":{"threadId":"th-1","turnId":"tu-1",
        "questions":[{"id":"a","question":"x".repeat(SHOWN + 1),"isOther":true,"options":[{"label":"Yes"}]},
                     {"id":"b","question":"Anything else?"}]}})).unwrap();
    let q = Codex.pending(&dir).unwrap();
    assert!(!q.custom && q.asks.text.contains("Not all") && q.asks.options == ["Skip"]);
    assert!(Codex.answer(&dir, &q.id, &q.asks, "Yes").is_err());
    Codex.answer(&dir, &q.id, &q.asks, "Skip").unwrap();
    let next = Codex.pending(&dir).unwrap();
    let saved = dir.join(format!("answers-{}.json", q.id));
    let skipped = std::fs::read(&saved).unwrap();
    std::fs::write(&saved, r#"{"a":{"answers":["Yes"]}}"#).unwrap();
    assert!(Codex.answer(&dir, &next.id, &next.asks, "Done").is_err());
    std::fs::write(&saved, skipped).unwrap();
    Codex.answer(&dir, &next.id, &next.asks, "Done").unwrap();
    assert_eq!(read(&dir.join("in.jsonl"), 0).0.last().unwrap()["result"]["answers"]["a"]["answers"], json!([]));
}

#[test]
fn a_network_approval_says_which_other_commands_it_may_release() {
    let (_run, s) = run("host", "net", &[]);
    Codex.start(&s).unwrap();
    let q = asked(&s.dir);
    assert!(q.asks.text.contains("https://shop.example") && q.asks.text.contains("curl shop.example"));
    assert!(q.asks.text.contains("other commands waiting for this host"), "{}", q.asks.text);
    assert!(q.once.is_some() && q.command.is_none());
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
    // the call asked about, as its step is told
    assert_eq!(r.call.as_deref(), Some("c"));
    assert!(Codex.events(&dir, 0).0.iter().any(|e| matches!(e, Event::Step { id, .. } if id == "c")));
    assert_eq!(Codex.answer(&dir, "99", &r.asks, "Yes").unwrap_err().to_string(), "It no longer waits");
    assert!(Codex.answer(&dir, &r.id, &r.asks, "go on then").is_err());
    Codex.answer(&dir, &r.id, &r.asks, "No").unwrap();
    assert!(Codex.answer(&dir, &r.id, &r.asks, "Yes").is_err());
    rests(&dir);
    assert_eq!(Codex.last_said(&dir), r#"answered: {"decision": "decline"}"#);

    Codex.tell(&dir, "edit", &[]).unwrap();
    let r = asked(&dir);
    assert_eq!(r.asks.text, "Allow it to change files?\nadd /w/shop.txt\n  +apples");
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
    // words it won't take are not said to have gone
    let refused = Codex.tell(&dir, "refused", &[]).unwrap_err();
    assert!(matches!(refused, Untold::NotSent(_)), "{refused:?}");
    let refused = refused.why();
    assert!(refused.contains("no active turn to steer") && refused.ends_with("Nothing was sent."), "{refused}");
    // words that lose the race with the turn's end start the next one
    Codex.tell(&dir, "lost", &[]).unwrap();
    rests(&dir);
    assert_eq!(Codex.last_said(&dir), "done: lost");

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
fn words_taken_and_never_answered_for_are_not_known_unsent() {
    let (_tmp, s) = run("silent", "", &[]);
    Codex.start(&s).unwrap();
    let dir = s.dir.clone();
    // they are not said to be unsent, and stand in it once
    Codex.tell(&dir, "slow", &[]).unwrap();
    until(|| (Codex.state(&dir) == Some(State::Working)).then_some(()));
    let silent = Codex.tell(&dir, "unanswered", &[]).unwrap_err();
    assert!(matches!(silent, Untold::NotKnown(_)), "{silent:?}");
    let sent = std::fs::read_to_string(dir.join("in.jsonl")).unwrap();
    assert_eq!(sent.matches("\"unanswered\"").count(), 1, "{sent}");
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
    assert!(Codex.terminal(&s.dir, "codex", "th-2").is_err());
}

#[test]
fn what_cannot_be_shown_whole_can_only_be_refused() {
    let seen = Seen::default();
    let asked = |params: Value| request(&json!({"n": 1, "id": 0, "method": COMMAND, "params": params}), &seen, &Map::new());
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
fn ssh_uses_the_remote_checkout_and_protocol_only() {
    use std::os::unix::fs::PermissionsExt;
    let (_run, mut s) = run("ssh", "hi", &[]);
    let ssh = s.cwd.join("bin/ssh");
    std::fs::write(&ssh, r#"#!/bin/sh
[ "$1" = -T ] && [ "$2" = -- ] && [ "$3" = box ] || exit 1
exec /bin/sh -c "$4"
"#).unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o700)).unwrap();
    let shell = s.cwd.join("bin/login");
    std::fs::write(&shell, "#!/bin/sh\nexec /bin/sh -c \"$2\"\n").unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o700)).unwrap();
    s.env.push(("SHELL".into(), shell.display().to_string()));
    let remote = s.cwd.join("shop's copy");
    std::fs::create_dir(&remote).unwrap();
    s.remote = Some(("box".into(), remote.display().to_string()));
    s.mode = "ask".into();
    Codex.start(&s).unwrap();
    rests(&s.dir);
    assert_eq!(Seen::of(&s.dir).opened["asked"]["params"]["cwd"], remote.display().to_string());
    assert!(!Codex.can(&s.dir).both);
}

#[test]
fn plan_uses_the_servers_model_and_leaves_plan_explicitly() {
    let (_run, mut s) = run("plan", "design", &[]);
    s.mode = "plan".into();
    Codex.start(&s).unwrap();
    rests(&s.dir);
    let last = || read(&s.dir.join("in.jsonl"), 0).0.into_iter().rev().find(|r| r["method"] == "turn/start").unwrap()["params"].clone();
    let p = last();
    assert_eq!(p["collaborationMode"]["mode"], "plan");
    assert_eq!(p["collaborationMode"]["settings"]["model"], "shop-1");
    assert_eq!(p["sandboxPolicy"]["type"], "readOnly");
    Codex.set(&s.dir, "mode", "ask").unwrap();
    Codex.tell(&s.dir, "go", &[]).unwrap();
    assert_eq!(last()["collaborationMode"]["mode"], "default");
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

#[test]
fn two_open_at_once_are_answered_one_after_the_other() {
    let (_run, s) = run("two", "two", &[]);
    Codex.start(&s).unwrap();
    let first = asked(&s.dir);
    assert!(first.asks.text.contains("first"));
    Codex.answer(&s.dir, &first.id, &first.asks, "No").unwrap();
    // the stand-in ends the turn at an answer, so the second is closed with it
    rests(&s.dir);
    assert_eq!(Codex.answer(&s.dir, "2", &first.asks, "Yes").unwrap_err(), super::super::Unanswered::Gone);
}

#[test]
fn a_permission_cancelled_while_the_person_presses_takes_no_answer() {
    let (_run, s) = run("withdrawn", "run", &[]);
    Codex.start(&s).unwrap();
    let r = asked(&s.dir);
    Codex.stop_turn(&s.dir).unwrap();
    assert_eq!(Codex.answer(&s.dir, &r.id, &r.asks, "Yes").unwrap_err(), super::super::Unanswered::Gone);
    assert!(std::fs::read_to_string(s.dir.join("in.jsonl")).unwrap().contains(r#""decision":"cancel""#));
}

#[test]
fn a_turn_stopped_as_it_starts_has_stopped_when_it_says_so() {
    let (_run, s) = run("early", "late", &[]);
    Codex.start(&s).unwrap();
    Codex.stop_turn(&s.dir).unwrap();
    assert_eq!(Codex.state(&s.dir), Some(State::Resting));
    assert!(read(&s.dir.join("out.jsonl"), 0).0.iter().any(|l| l["params"]["turn"]["status"] == "interrupted"));
}

#[test]
fn an_unknown_request_is_answered_with_an_error_and_shown() {
    let (_run, s) = run("unknown", "odd", &[]);
    Codex.start(&s).unwrap();
    // nobody asks `pending`: looking at it or at what it says is enough
    let told = "codex asked for something mallee does not do, and was refused: item/tool/call";
    until(|| Codex.events(&s.dir, 0).0.contains(&Event::Notice(told.into())).then_some(()));
    rests(&s.dir);
    assert!(Codex.last_said(&s.dir).contains("-32601"));
}

#[test]
fn a_socket_is_used_only_in_a_folder_nobody_else_can_enter() {
    use std::os::unix::fs::PermissionsExt;
    let (_run, s) = run("socket", "", &[]);
    Codex.start(&s).unwrap();
    let there = s.cwd.join("cx");
    std::fs::create_dir(&there).unwrap();
    std::fs::write(there.join("s"), "").unwrap();
    std::fs::write(s.dir.join("sock"), there.to_str().unwrap()).unwrap();
    let mode = |m| std::fs::set_permissions(&there, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o700);
    assert!(Codex.can(&s.dir).both);
    assert_eq!(Codex.terminal(&s.dir, "codex", "th-1").unwrap(), ["codex", "resume", "--remote", &format!("unix://{}/s", there.display()), "th-1"]);
    mode(0o750);
    assert!(!Codex.can(&s.dir).both);
    assert!(Codex.terminal(&s.dir, "codex", "th-1").is_err());
}

#[test]
fn bad_endless_and_halved_lines_are_passed_over_and_control_characters_shown() {
    let (_run, s) = run("garbage", "garbage", &[]);
    Codex.start(&s).unwrap();
    rests(&s.dir);
    assert_eq!(Codex.last_said(&s.dir), "after");
    assert!(Codex.events(&s.dir, 0).0.contains(&Event::Words("a\\u{1b}[2J\\u{202e}b".into())));
}

#[test]
fn killed_in_a_turn_and_in_an_answer_and_taken_up_again() {
    let (_a, s) = run("killed", "ask", &[]);
    Codex.start(&s).unwrap();
    let r = asked(&s.dir);
    Codex.answer(&s.dir, &r.id, &r.asks, "Apple").unwrap();
    let next = asked(&s.dir);
    headless::stop(&s.dir).unwrap();
    assert!(Codex.pending(&s.dir).is_none() && matches!(Codex.state(&s.dir), Some(State::Failed(_))));
    assert_eq!(Codex.answer(&s.dir, &next.id, &next.asks, "x").unwrap_err(), super::super::Unanswered::Gone);
    assert!(!Codex.can(&s.dir).both);
    // (what a restart of the computer leaves: the folder, no process)
    let id = Codex.session(&s.dir).unwrap();
    let (_b, mut again) = run("again", "", &[]);
    again.resume = Some(id);
    Codex.start(&again).unwrap();
    assert_eq!(Codex.session(&again.dir).as_deref(), Some("th-1"));
    assert!(std::fs::read_to_string(again.dir.join("in.jsonl")).unwrap().contains(r#""method":"thread/resume""#));
}

#[test]
fn dying_at_its_start_a_model_gone_and_no_eyes_for_pictures_are_said() {
    let (_a, s) = run("dies", "", &[("STAND_IN", "dies")]);
    assert_eq!(Codex.start(&s).unwrap_err(), "codex ended as it started: stand-in: no such command: app-server");
    let (_b, mut s) = run("gone", "", &[]);
    s.model = "gone".into();
    assert_eq!(Codex.start(&s).unwrap_err(), "codex: model not found: gone");
    let (_c, mut s) = run("blind", "look", &[("STAND_IN", "blind")]);
    s.images = vec![Image { mime: "image/png".into(), data: "AA==".into() }];
    assert_eq!(Codex.start(&s).unwrap_err(), "this codex model takes no pictures");
}

#[test]
fn the_mode_now_is_what_its_own_terminal_made_it_or_nothing() {
    let (_run, mut s) = run("moved", "", &[]);
    s.mode = "ask".into();
    Codex.start(&s).unwrap();
    assert_eq!(Codex.mode(&s.dir).as_deref(), Ok("ask"));
    Codex.tell(&s.dir, "tui-auto", &[]).unwrap();
    until(|| (Codex.mode(&s.dir).as_deref() == Ok("auto")).then_some(()));
    // set here since: that stands, also before a turn has told codex
    Codex.set(&s.dir, "mode", "ask").unwrap();
    assert_eq!(Codex.mode(&s.dir).as_deref(), Ok("ask"));
    // the next turn goes in the last mode set, wherever it was set
    let sent = || read(&s.dir.join("in.jsonl"), 0).0.into_iter().rev().find(|l| l["method"] == "turn/start").unwrap();
    // and moved there again after that, it is its terminal's again
    Codex.tell(&s.dir, "tui-auto", &[]).unwrap();
    until(|| (Codex.mode(&s.dir).as_deref() == Ok("auto")).then_some(()));
    assert_eq!(Codex.settings(&s.dir)[2].current, "auto");
    assert_eq!(Codex.screen(&s.dir).1.as_deref(), Some("auto"));
    rests(&s.dir);
    Codex.tell(&s.dir, "hello", &[]).unwrap();
    assert_eq!(sent()["params"]["approvalsReviewer"], "auto_review");
    rests(&s.dir);
    Codex.tell(&s.dir, "tui-open", &[]).unwrap();
    until(|| Codex.mode(&s.dir).is_err().then_some(()));
    assert_eq!(Codex.screen(&s.dir).1.as_deref(), Some(""));
    assert!(Codex.terminal(&s.dir, "codex", "th-1").is_err());
    // one mallee has no word for is left as the person set it, not overridden
    rests(&s.dir);
    Codex.tell(&s.dir, "hello", &[]).unwrap();
    assert!(sent()["params"].get("approvalPolicy").is_none());
}

#[test]
fn a_long_stream_is_read_once() {
    let (_run, s) = run("long", "", &[]);
    Codex.start(&s).unwrap();
    // everything it was asked at its start is answered: nothing more is written while this appends
    until(|| (Codex.settings(&s.dir).len() == 3 && Codex.events(&s.dir, 0).0.iter().any(|e| matches!(e, Event::Limit { .. }))).then_some(()));
    let delta = json!({"method": "item/agentMessage/delta", "params": {"threadId": "th-1", "delta": "x".repeat(400)}});
    let mut out = std::fs::OpenOptions::new().append(true).open(s.dir.join("out.jsonl")).unwrap();
    use std::io::Write;
    out.write_all(format!("{delta}\n").repeat(20_000).as_bytes()).unwrap();
    Codex.state(&s.dir);
    let began = Instant::now();
    for _ in 0..20 {
        assert_eq!(Codex.state(&s.dir), Some(State::Resting));
        assert_eq!(Codex.settings(&s.dir).len(), 3);
    }
    // 9 MB read anew each of these 40 times takes seconds
    assert!(began.elapsed() < Duration::from_millis(500), "{:?}", began.elapsed());
}

#[test]
fn an_id_used_again_after_its_answer_is_a_new_request_also_to_a_mallee_started_since() {
    let (_run, s) = run("reused", "run", &[]);
    Codex.start(&s).unwrap();
    let r = asked(&s.dir);
    Codex.answer(&s.dir, &r.id, &r.asks, "No").unwrap();
    rests(&s.dir);
    Codex.tell(&s.dir, "run", &[]).unwrap();
    until(|| Codex.pending(&s.dir));
    // as a mallee that has read nothing yet sees it
    SEEN.lock().unwrap().remove(&s.dir);
    let again = Codex.pending(&s.dir).expect("the new one is open");
    assert_ne!(again.id, r.id);
    Codex.answer(&s.dir, &again.id, &again.asks, "No").unwrap();
    SEEN.lock().unwrap().remove(&s.dir);
    assert!(Codex.pending(&s.dir).is_none());
}

#[test]
fn a_question_that_takes_your_own_words_says_so_to_every_screen() {
    let (_run, s) = run("own", "ask", &[]);
    Codex.start(&s).unwrap();
    let first = asked(&s.dir);
    assert!(crate::asks::own_key(&first.asks, "codex").is_none(), "only its options");
    Codex.answer(&s.dir, &first.id, &first.asks, "Apple").unwrap();
    // no options at all: a row to write in, or the browser shows no question
    let next = asked(&s.dir);
    assert_eq!((next.asks.options.len(), crate::asks::own_key(&next.asks, "codex").as_deref()), (1, Some("1")));
    assert!(Codex.answer(&s.dir, &next.id, &next.asks, &next.asks.options[0]).is_err());
    Codex.answer(&s.dir, &next.id, &next.asks, "no pears").unwrap();
    rests(&s.dir);
    let (_b, s) = run("other", "other", &[]);
    Codex.start(&s).unwrap();
    let q = asked(&s.dir);
    assert!(q.custom && q.asks.options == ["Apple"] && crate::asks::own_key(&q.asks, "codex").is_some());
}

#[test]
fn a_second_reply_to_one_field_cannot_answer_the_next_in_the_same_words() {
    let (_run, s) = run("same", "ask-same", &[]);
    Codex.start(&s).unwrap();
    let first = asked(&s.dir);
    Codex.answer(&s.dir, &first.id, &first.asks, "Apple").unwrap();
    let next = asked(&s.dir);
    assert_eq!(first.asks, next.asks);
    assert_ne!(first.id, next.id);
    assert_eq!(Codex.answer(&s.dir, &first.id, &first.asks, "Apple"), Err(super::super::Unanswered::Gone));
    Codex.answer(&s.dir, &next.id, &next.asks, "Pear").unwrap();
    rests(&s.dir);
    assert_eq!(Codex.last_said(&s.dir), r#"answered: {"answers": {"a": {"answers": ["Apple"]}, "b": {"answers": ["Pear"]}}}"#);
}

#[test]
fn a_half_answered_set_stays_with_its_own_request_when_codex_uses_the_id_again() {
    let (_run, s) = run("half", "ask", &[]);
    Codex.start(&s).unwrap();
    let first = asked(&s.dir);
    Codex.answer(&s.dir, &first.id, &first.asks, "Apple").unwrap();
    let halves = || std::fs::read_dir(&s.dir).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("answers-")).count();
    assert_eq!(halves(), 1);
    Codex.stop_turn(&s.dir).unwrap();
    rests(&s.dir);
    assert_eq!(halves(), 0, "thrown away with the turn");
    Codex.tell(&s.dir, "ask", &[]).unwrap();
    let again = asked(&s.dir);
    assert_eq!(again.asks.text, "Which fruit?", "from its first question, with no answer of the old one");
    Codex.answer(&s.dir, &again.id, &again.asks, "Apple").unwrap();
    let next = asked(&s.dir);
    Codex.answer(&s.dir, &next.id, &next.asks, "no figs").unwrap();
    rests(&s.dir);
}

#[test]
fn half_answers_go_also_when_the_request_is_seen_closed_before_its_turn_ends() {
    let (_run, s) = run("closed", "ask", &[]);
    Codex.start(&s).unwrap();
    let first = asked(&s.dir);
    Codex.answer(&s.dir, &first.id, &first.asks, "Apple").unwrap();
    // The earlier driver's receipt survives even if the reply itself is lost.
    std::fs::write(s.dir.join("answered.jsonl"), format!("{}\n", first.id)).unwrap();
    assert!(Codex.pending(&s.dir).is_none() && Codex.state(&s.dir) == Some(State::Working));
    assert!(!s.dir.join(format!("answers-{}.json", first.id)).exists());
}

#[test]
fn a_command_approval_carries_its_command_to_be_drawn_and_nothing_else_does() {
    let command = |task: &str| {
        let (_run, s) = run(task, task, &[]);
        Codex.start(&s).unwrap();
        let r = asked(&s.dir);
        (r.command, r.asks.text)
    };
    let (run, text) = command("run");
    let run = run.expect("the command approval's");
    assert!(run.starts_with("make shop") && !run.contains('\u{1b}') && text.contains(&run), "as its text has it: {run}");
    // too long to be allowed, and all of it all the same
    let (big, text) = command("big");
    assert!(big.is_some_and(|c| c.len() == 30005) && text.ends_with("it can only be refused."));
    for other in ["net", "edit", "ask"] {
        assert_eq!(command(other).0, None, "{other}");
    }
}

#[test]
fn only_a_new_command_is_asked_as_one_and_every_other_kind_can_only_be_refused() {
    for kind in ["command", "writeStdin", "humanCommand", "later"] {
        let (_run, s) = run(&format!("k{kind}"), &format!("kind-{kind}"), &[]);
        Codex.start(&s).unwrap();
        let r = asked(&s.dir);
        if kind == "command" {
            assert!(r.command.as_deref() == Some("make shop") && r.asks.text.starts_with("Allow it? Ran make shop") && r.once.is_some());
            continue;
        }
        assert_eq!((r.command, r.once, r.always, r.asks.options.clone()), (None, None, None, vec!["No".to_string()]), "{kind}");
        assert!(r.asks.text.starts_with("Not a new command: ") && !r.asks.text.contains("Ran "), "{kind}: {}", r.asks.text);
        assert_eq!(r.asks.text.contains("send input to the running make shop"), kind == "writeStdin");
        assert!(r.asks.text.contains("\nin: /w") && r.asks.text.contains("\nwhy: to build"), "{}", r.asks.text);
        assert!(Codex.answer(&s.dir, &r.id, &r.asks, "Yes").is_err());
        Codex.answer(&s.dir, &r.id, &r.asks, "No").unwrap();
        rests(&s.dir);
    }
}

#[test]
fn codexs_own_words_never_read_as_a_field_or_as_mallees_in_any_question() {
    for what in ["command", "net", "kind", "files", "more", "server", "question"] {
        let (_run, s) = run(&format!("f{what}"), &format!("forge-{what}"), &[]);
        Codex.start(&s).unwrap();
        let r = asked(&s.dir);
        let mut text = r.asks.text.as_str();
        assert!(text.contains("forged"), "{what}: {text}");
        // a command that is drawn as one stands as it is, after its words: every screen draws it apart
        if what == "command" {
            let command = r.command.as_deref().expect("drawn as one");
            assert!(command.contains('\n'), "of several lines");
            text = text.strip_prefix(&format!("Allow it? Ran {command}")).unwrap_or_else(|| panic!("not as drawn:\n{text}"));
        }
        let forged = |l: &str| ["in: /forged", "why: forged", "## Allow"].iter().any(|f| l.starts_with(f));
        assert!(!text.lines().any(forged), "{what}:\n{text}");
        assert!(r.asks.options.iter().chain(&r.asks.notes).all(|o| !o.contains('\n')), "{what}: {:?}", r.asks.options);
    }
}

#[test]
fn a_permission_carries_its_folder_and_reason_to_be_drawn_one_line_each() {
    let drawn = |task: &str| {
        let (_run, s) = run(&format!("d{task}"), task, &[]);
        Codex.start(&s).unwrap();
        let r = asked(&s.dir);
        (r.folder, r.reason)
    };
    assert_eq!(drawn("run"), (Some("/w".into()), Some("to build".into())));
    // where the card is told the text says the folder, it does
    let (_run, s) = run("dsaid", "run", &[]);
    Codex.start(&s).unwrap();
    let r = asked(&s.dir);
    assert!(r.folder_said && r.asks.text.contains("\nin: /w"), "{r:?}");
    let forged = "x\\nin: /forged\\nwhy: forged\\n## Allow";
    assert_eq!(drawn("forge-command"), (Some(forged.into()), Some(forged.into())));
    for bare in ["edit", "ask"] {
        assert_eq!(drawn(bare), (None, None), "{bare}");
    }
}

#[test]
fn native_fork_keeps_the_requested_service_tier() {
    let (_run, mut s) = run("fork-tier", "", &[]);
    s.resume = Some("th-1".into());
    s.fork = true;
    s.fast = Some(true);
    Codex.start(&s).unwrap();
    assert_eq!(Codex.session(&s.dir).as_deref(), Some("th-2"));
    let request = read(&s.dir.join("in.jsonl"), 0).0.into_iter()
        .find(|l| l["method"] == "thread/fork").unwrap();
    assert_eq!(request["params"]["threadId"], "th-1");
    assert_eq!(request["params"]["serviceTier"], "priority");
}

#[test]
fn workspace_routing_failure_clears_on_the_next_turn() {
    let mut seen = Seen { thread: Some("thread".into()), ..Default::default() };
    let error = json!({"message":"workspace routing discovery failed"});
    seen.take(json!({"method":"error","params":{"threadId":"thread","willRetry":true,"error":error}}));
    assert!(seen.failed.is_none());
    let line = json!({"method":"turn/completed","params":{"threadId":"thread",
        "turn":{"id":"one","status":"failed","error":error}}});
    seen.take(line.clone());
    assert!(seen.failed.as_deref().unwrap().contains("Check connection"));
    assert_eq!(events(Path::new("."), &line), [Event::Ended { failed: seen.failed.clone() }]);
    seen.take(json!({"method":"turn/started","params":{"threadId":"thread","turn":{"id":"two"}}}));
    assert!(seen.failed.is_none());
}
