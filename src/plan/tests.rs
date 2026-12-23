use super::*;
use std::fs;

struct Dir(PathBuf);
impl Drop for Dir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

/// A conversation's own folder, made up, and its transcript there (as deep as agy keeps its).
fn session(name: &str) -> (Dir, PathBuf) {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("mallee-plan-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".system_generated/logs")).unwrap();
    let transcript = dir.join(".system_generated/logs/transcript_full.jsonl");
    (Dir(dir), transcript)
}

fn write(file: &Path, text: &str, secs: u64) -> String {
    fs::write(file, text).unwrap();
    fs::File::options().write(true).open(file).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
    file.to_str().unwrap().into()
}

const T: u64 = 1_700_000_000; // 2023-11-14T22:13:20Z
const LATER: &str = "2023-11-14T22:13:25Z";

fn tool(n: u64, name: &str, file: &str, note: &str) -> Turn {
    Turn { n, kind: "tool".into(), name: name.into(), file: file.into(), note: note.into(), ..Default::default() }
}
fn gives(n: u64, name: &str, file: &str, plan: &str) -> Turn { Turn { plan: Some(plan.into()), ..tool(n, name, file, "") } }
fn asked(n: u64, text: &str, at: &str) -> Turn { Turn { n, kind: "asked".into(), text: text.into(), at: at.into(), ..Default::default() } }
fn says(n: u64, text: &str, plan: Option<&str>) -> Turn { Turn { n, kind: "said".into(), text: text.into(), plan: plan.map(Into::into), ..Default::default() } }

#[test]
fn claudes_plan_file_shows_however_written_until_it_is_started() {
    let (dir, _) = session("claude");
    let log = dir.0.join("thread.jsonl");
    let file = write(&dir.0.join("plan-for-review.md"), "# Plan", T);
    let find = |t: &[Turn]| waiting("claude", &log, t.iter()).map(|p| p.key());
    assert_eq!(find(&[tool(1, "Write", "/tmp/a/notes.md", "")]), None, "a file of another name is no plan");
    let copied = tool(2, "Bash", "", &format!("cp /t/plan-for-review.md {file} && echo ok"));
    assert_eq!(find(std::slice::from_ref(&copied)), Some((T * 1_000_000_000, file.clone())));
    let mut turns = vec![copied, asked(3, &start_words(&file), LATER), tool(4, "Bash", "", &format!("cat {file}")), tool(5, "Read", &file, "")];
    assert_eq!(find(&turns), None, "read again once started, not shown again");
    write(Path::new(&file), "# Plan 2", T + 100);
    assert_eq!(find(&turns), Some(((T + 100) * 1_000_000_000, file.clone())), "a newer version, however written");
    turns.truncate(1);
    assert_eq!(find(&[tool(9, "Read", &file, "")]), None, "one only read is not this thread's");
}

#[test]
fn claudes_plan_mode_is_started_by_its_own_approval_and_not_by_a_refusal() {
    let (dir, _) = session("claude-mode");
    let log = dir.0.join("t.jsonl");
    let file = write(&dir.0.join("p.md"), "# On disk", T);
    let mut t = gives(1, "ExitPlanMode", &file, "# As called");
    let found = waiting("claude", &log, [&t].into_iter()).unwrap();
    assert_eq!((found.text().as_str(), &found.from), ("# On disk", &From::File(file.into())));
    t.status = "error".into();
    assert!(waiting("claude", &log, [&t].into_iter()).is_some(), "sent back with changes");
    t.status = "ok".into();
    assert!(find("claude", &log, [&t].into_iter()).unwrap().started);
    // on another machine there is no file here: the words it called with
    let far = gives(1, "ExitPlanMode", "/nowhere/p.md", "# As called");
    assert_eq!(waiting("claude", &log, [&far].into_iter()).unwrap().text(), "# As called");
}

#[test]
fn codexs_proposed_plan_is_replaced_by_the_next_and_started_by_its_own_words() {
    let find = |t: &[Turn]| waiting("codex", Path::new(""), t.iter()).map(|p| (p.version, p.text()));
    let mut turns = vec![asked(1, "plan it", ""), says(2, "One", Some("# One"))];
    assert_eq!(find(&turns), Some((2, "# One".into())));
    turns.push(asked(3, &comment_words("", "One", "two instead"), ""));
    assert_eq!(find(&turns), Some((2, "# One".into())), "a comment does not start it");
    turns.push(says(4, "Two", Some("# Two")));
    assert_eq!(find(&turns), Some((4, "# Two".into())));
    for start in ["Implement the plan.", &start_words("")] {
        assert_eq!(find(&[&turns[..], &[asked(5, start, "")]].concat()), None);
    }
    assert!(find(&[&turns[..], &[asked(5, "Implement the plan. But not yet", "")]].concat()).is_some());
}

#[test]
fn groks_plan_is_its_words_then_the_file_it_revises_until_it_is_approved() {
    let (dir, log) = session("grok");
    let given = gives(1, "CreatePlan", "", "# Add mul");
    // its plans folder is the person's: the file rule is tried on the folder itself
    assert_eq!(waiting("grok", &log, [&given].into_iter()).unwrap().from, From::Turn("# Add mul".into()));
    let file = write(&dir.0.join("a.plan.md"), "---\nname: Add\ntodos:\n  []\n---\n\n# Add mul, revised\n", T);
    let revised = Plan { agent: "grok".into(), from: From::File(owned(&file, std::slice::from_ref(&dir.0)).unwrap()), version: 1, started: false, asked: None, log: PathBuf::new() };
    assert_eq!(revised.text(), "# Add mul, revised\n", "its fields over it left out");
    let edit = tool(2, "StrReplace", &file, "");
    assert_eq!(named("grok", &edit), Some(file.as_str()));
    let go = asked(3, "Add mul\n\nImplement the plan as specified, it is attached for your reference. Do NOT edit the plan file itself.", "");
    assert!(find("grok", &log, [&given, &go].into_iter()).unwrap().started);
    // it writes its steps' state in the file once it starts: later than the minute its turn gives
    assert!(said_after("grok", "2023-11-14T22:13:00Z", T * 1_000_000_000));
    assert!(!said_after("claude", "2023-11-14T22:13:00Z", T * 1_000_000_000), "changed since");
}

#[test]
fn agys_plan_is_the_file_it_wants_feedback_on_in_its_own_conversation() {
    let (dir, log) = session("agy");
    let file = write(&dir.0.join("implementation_plan.md"), "# Mul", T);
    let turns = [gives(1, "write", &file, "# Mul"), tool(2, "edit", &file, "")];
    let p = waiting("agy", &log, turns.iter()).unwrap();
    assert_eq!((p.key(), p.text()), ((T * 1_000_000_000, file.clone()), "# Mul".into()));
    // in its plan mode agy keeps what is said with /plan before it
    let go = asked(3, &format!("/plan {}", start_words(&file)), LATER);
    assert_eq!(said(&go.text), Some(Said::Start));
    assert!(waiting("agy", &log, turns.iter().chain([&go])).is_none());
}

#[test]
fn an_agent_with_no_plan_of_its_own_writes_one_where_it_is_asked() {
    for (agent, dir) in [("opencode", opencode_dir()), ("pi", crate::data_dir().join("plans"))] {
        assert_eq!(asked_dir(agent), dir);
        assert_eq!(ask(agent, "/model x"), None, "a command goes as it is");
    }
    assert_eq!((ask("claude", "plan it"), ask("agy", "plan it"), ask("grok", "plan it")), (None, None, None));
    let sent = format!("plan it{ASKED}/d/mallee-1.md{ASKED_END}");
    assert_eq!((title(&sent), title("plan it If this asks for a…"), title("plan it"), title("If only…")), ("plan it", "plan it", "plan it", "If only…"));
    assert_eq!(said(&sent), Some(Said::Asked("plan it")));
}

#[test]
fn a_to_do_list_and_a_file_like_any_other_are_no_plan() {
    let (dir, log) = session("todo");
    let file = write(&dir.0.join("task.md"), "- [ ] one", T);
    for (agent, name) in [("claude", "TodoWrite"), ("codex", "update_plan"), ("opencode", "todowrite"), ("grok", "TodoWrite"), ("agy", "update_steps"), ("agy", "write"), ("pi", "write")] {
        assert_eq!(find(agent, &log, [&tool(1, name, &file, "")].into_iter()), None, "{agent} {name}");
    }
}

#[test]
fn a_path_from_a_transcript_is_only_a_file_of_this_conversation() {
    let (dir, _) = session("paths");
    let (other, _) = session("paths-other");
    let mine = std::slice::from_ref(&dir.0);
    let file = write(&dir.0.join("p.md"), "x", T);
    assert!(owned(&file, mine).is_some());
    let secret = write(&other.0.join("s.md"), "x", T);
    assert!(owned(&secret, mine).is_none(), "another folder's");
    assert!(owned(&format!("{}/../{}/s.md", dir.0.display(), other.0.file_name().unwrap().to_str().unwrap()), mine).is_none(), "out by ..");
    std::os::unix::fs::symlink(&secret, dir.0.join("link.md")).unwrap();
    std::os::unix::fs::symlink(&other.0, dir.0.join("sub")).unwrap();
    for bad in ["link.md", "sub/s.md", ".system_generated", "gone.md"] {
        assert!(owned(dir.0.join(bad).to_str().unwrap(), mine).is_none(), "{bad}");
    }
    assert!(owned("p.md", mine).is_none(), "a path from nowhere");
    // swapped after it was found: neither followed nor waited on
    assert_eq!(read(Path::new(&file)).as_deref(), Some("x"));
    assert_eq!(read(&dir.0.join("link.md")), None);
    assert_eq!(read(&dir.0.join("sub/s.md")), None, "a folder on the way");
    let pipe = dir.0.join("pipe.md");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    assert_eq!(read(&pipe), None);
    fs::File::create(dir.0.join("long.md")).unwrap().set_len(CAP + 1).unwrap();
    assert!(owned(dir.0.join("long.md").to_str().unwrap(), mine).is_none(), "too long");
}

#[test]
fn a_reply_goes_through_the_agents_own_approval_and_no_other_question() {
    let asks = |text: &str, options: &[&str], own: &str| Asks { text: text.into(), options: options.iter().map(|o| o.to_string()).collect(), own: own.into(), ..Default::default() };
    let note = Reply::Comment { line: "Step".into(), words: "why?".into() };
    let choose = |n| Some(Through::Prompt(asks::Reply::Choices(vec![n])));
    let claude = asks("Would you like to proceed?", &["Yes, and use auto mode", "Yes, manually approve edits", "Tell Claude what to change"], "");
    assert_eq!(prompt("claude", &claude, &Reply::Start), choose(2), "never the one that lets edits go ahead");
    let words = Some(Through::Prompt(asks::Reply::Words("On the line \"Step\": why?".into())));
    assert_eq!(prompt("claude", &claude, &note), words);
    let codex = asks("Implement this plan?", &["Yes, implement this plan", "Yes, clear context and implement", "No, stay in Plan mode"], "");
    assert_eq!(prompt("codex", &codex, &Reply::Start), choose(1));
    assert_eq!(prompt("codex", &codex, &note), Some(Through::Away(asks::Reply::Choices(vec![3]))));
    let grok = asks(mallee_driver::asks::GROK_PLAN, &["Approve and build", "Quit the plan"], "s");
    assert_eq!((prompt("grok", &grok, &Reply::Start), prompt("grok", &grok, &note)), (choose(1), words));
    let typing = asks(mallee_driver::asks::GROK_PLAN, &["Back to the plan"], "");
    // permissions, trust and choices of each agent, and one agent's approval on another's screen
    for (agent, a) in [
        ("grok", &typing), ("codex", &claude), ("agy", &grok), ("pi", &codex),
        ("claude", &asks("Do you want to proceed?", &["Yes", "Yes, and don't ask again", "No"], "")),
        ("claude", &asks("Would you like to proceed?", &["Yes", "No"], "")),
        ("grok", &asks("grok asks to: run rm", &["Yes, proceed", "No, reject"], "")),
        ("agy", &asks("Accept this file edit?", &["Yes, accept this change", "No, reject this change"], "")),
        ("opencode", &asks("Allow edit?", &["Allow once", "Always allow", "Reject"], "")),
        ("codex", &asks("Trust this folder?", &["Trust and continue", "Back"], "")),
    ] {
        assert_eq!((prompt(agent, a, &Reply::Start), prompt(agent, a, &note)), (None, None), "{agent}: {}", a.text);
    }
}

#[test]
fn a_comment_left_behind_by_its_no_says_that_the_no_went() {
    let asks = "Answer the pending question first. Nothing was sent.";
    assert_eq!(no_went(true, asks.into()), "The no went. Your comment was not sent. Answer the pending question first.");
    assert_eq!(no_went(false, asks.into()), "Answer the pending question first. Your comment was not sent.", "it may be the same question still");
    // one that may be there is not said to be unsent
    let maybe = format!("The task {} there. It is slow. Nothing was sent.", crate::remote::machine::MAYBE_SENT);
    assert_eq!(no_went(true, maybe.clone()), maybe);
}

#[test]
fn a_plan_replaced_or_started_since_it_was_shown_is_not_replied_to() {
    let (dir, _) = session("replaced");
    let log = dir.0.join("t.jsonl");
    let line = |role: &str, text: &str| format!("{}\n", serde_json::json!({"type": "response_item", "timestamp": "2023-11-14T22:13:20Z", "payload": {"type": "message", "role": role, "content": [{"type": "input_text", "text": text}]}}));
    let one = line("assistant", "<proposed_plan>\n# One\n</proposed_plan>");
    let shown = Plan { agent: "codex".into(), from: From::Turn("# One".into()), version: 1, started: false, asked: None, log: log.clone() };
    fs::write(&log, &one).unwrap();
    assert!(shown.current());
    fs::write(&log, one.clone() + &line("assistant", "<proposed_plan>\n# Two\n</proposed_plan>")).unwrap();
    assert!(!shown.current(), "another is asked about now");
    fs::write(&log, one + &line("user", "Implement the plan.")).unwrap();
    assert!(!shown.current(), "started in its own terminal");
}

#[test]
fn a_command_gives_claudes_plan_only_where_it_writes_it() {
    let f = "/p/plan-for-review.md";
    for c in [format!("cp /t/a.md {f}"), format!("mkdir -p /p && cat > '{f}' <<'EOF'\n# P\nEOF"), format!("echo x | tee {f} >/dev/null")] {
        assert_eq!(put(&c, "/plan-for-review.md"), Some(f), "{c}");
    }
    for c in [format!("cat {f}"), format!("ls -l {f} 2>/dev/null"), format!("cp {f} /t/a.md"), format!("grep x {f} > /t/out")] {
        assert_eq!(put(&c, "/plan-for-review.md"), None, "{c}");
    }
}

#[test]
fn claudes_other_accounts_keep_their_plans_in_their_own_home() {
    let (dir, _) = session("account");
    for d in ["plans", "projects/x"] { fs::create_dir_all(dir.0.join(d)).unwrap(); }
    let file = write(&dir.0.join("plans/plan-for-review.md"), "# P", T);
    assert!(waiting("claude", &dir.0.join("projects/x/id.jsonl"), [&tool(1, "Write", &file, "")].into_iter()).is_some());
}

#[test]
fn a_changed_or_started_plan_is_not_replied_to() {
    let (dir, _) = session("stale");
    let file = write(&dir.0.join("p.md"), "x", T);
    let plan = Plan { agent: "pi".into(), from: From::File(file.clone().into()), version: T * 1_000_000_000, started: false, asked: None, log: PathBuf::new() };
    let never = |_: &str| -> Result<(), String> { panic!("sent") };
    assert!(deliver(&mux::Pane::default(), &Plan { started: true, ..plan.clone() }, &Reply::Start, never).is_err());
    write(Path::new(&file), "y", T + 1);
    assert!(deliver(&mux::Pane::default(), &plan, &Reply::Start, never).is_err());
}

#[test]
fn a_row_of_the_plan_as_drawn_quotes_its_whole_line() {
    let plan = "# Plan\n\n- Deploy it tomorrow\n- Deploy\n\n## Current state\n\n- No type hints, to match `add`'s style (say if you\n  want both)\n3. Keep __main__ short\n";
    assert_eq!(quote(plan, "Current state"), "Current state");
    assert_eq!(quote(plan, "  • No type hints, to match add's style"), "No type hints, to match `add`'s style (say if you");
    assert_eq!(quote(plan, "    (say if you"), "No type hints, to match `add`'s style (say if you", "a row it wrapped onto");
    assert_eq!(quote(plan, "3. Keep main short"), "3. Keep __main__ short");
    assert_eq!(quote(plan, "   "), "");
    assert_eq!(quote(plan, "• Deploy"), "Deploy", "the line it is, before one it is part of");
}

#[test]
fn what_is_said_of_a_plan_reads_back() {
    for file in ["/p/plan-for-review.md", ""] {
        let text = comment_words(file, "Keep \"it\" short", "why?\nand how");
        assert!(text.starts_with("On the plan: why?\n"));
        assert_eq!(said(&text), Some(Said::Comment { line: "Keep \"it\" short".into(), words: "why?\nand how" }));
        assert_eq!(said(&start_words(file)), Some(Said::Start));
    }
    assert_eq!(said("Start the plan"), None);
    assert_eq!(said("On the plan: just talking"), None);
}

#[test]
fn a_plans_steps_are_its_numbered_headings_or_items_or_bullets() {
    let shown = |t: &str| steps(t).into_iter().map(|(l, t)| (l.to_string(), t)).collect::<Vec<_>>();
    let is = |v: &[(&str, &str)]| v.iter().map(|(l, t)| (l.to_string(), t.to_string())).collect::<Vec<_>>();
    assert_eq!(shown("# P\n## Why\n### Step 1: **Store**\n1. a detail\n## 2. `Api`\n"), is(&[("### Step 1: **Store**", "Store"), ("## 2. `Api`", "Api")]));
    assert_eq!(shown("# P\n1. **One** thing\n   1. inside\n- note\n```\n3. code\n```\n2) Two\n2.5 times\n"), is(&[("1. **One** thing", "One thing"), ("2) Two", "Two")]));
    assert_eq!(shown("- [ ] Do\n  - inside\n* This\n"), is(&[("- [ ] Do", "Do"), ("* This", "This")]));
    assert_eq!(shown("# Only words\n\nNo list."), []);
    assert_eq!(quote_line("## 2. `Api`"), "2. `Api`");
}

#[test]
fn a_comment_given_at_the_agents_own_approval_reads_as_the_others_do() {
    let a = Asks { text: "Would you like to proceed?".into(), options: ["Yes, manually approve edits", "Tell Claude what to change"].map(String::from).to_vec(), ..Default::default() };
    let line = "Say \"hi\": twice";
    let Some(Through::Prompt(asks::Reply::Words(sent))) = prompt("claude", &a, &Reply::Comment { line: line.into(), words: "Why?\nOnce will do.".into() }) else { panic!() };
    assert_eq!(said(&sent), Some(Said::Comment { line: line.into(), words: "Why?\nOnce will do." }));
    assert_eq!(shown(&sent), format!("On the plan, “{line}”:\nWhy?\nOnce will do."));
    for own in ["On the line 4: why?", "On the line \"x\" why?", "On the line \"x\": "] { assert_eq!(said(own), None, "{own}"); }
}

#[test]
fn only_a_plan_that_was_seen_and_is_what_claude_asks_about_may_be_started() {
    let (dir, _) = session("unseen");
    let log = dir.0.join("t.jsonl");
    let path = dir.0.join("p.md");
    let file = write(&path, "# Beds\n", T);
    let mut call = gives(1, "ExitPlanMode", &file, "# Beds");
    let found = |t: &Turn| waiting("claude", &log, [t].into_iter()).unwrap();
    let plan = found(&call);
    assert_eq!(plan.may_start(&plan.text()), Ok(()), "alike but for the empty line at its end");
    let lines = gives(1, "ExitPlanMode", &file, "# Beds\n\n1. Dig");
    write(&path, "# Beds  \r\n\r\n1. Dig\r\n", T);
    assert_eq!(found(&lines).may_start(&found(&lines).text()), Ok(()), "other line breaks, and spaces before them");
    write(&path, "# Beds\n1. Dig\n", T);
    assert!(found(&lines).may_start(&found(&lines).text()).is_err(), "a line less is another plan");
    write(&path, "# Beds\n", T);
    // written to after claude asked: the file is what is shown, and its box can stand on the words before
    write(&path, "# Beds and the table\n", T + 1);
    assert!(plan.may_start("# Beds\n").unwrap_err().contains("another version"));
    assert_eq!(Plan { asked: None, ..plan }.may_start("# Beds\n"), Err(CHANGED.into()), "nobody asks: it is only not what was seen");
    let plan = found(&call);
    assert_eq!(plan.text(), "# Beds and the table\n");
    assert!(plan.may_start(&plan.text()).unwrap_err().contains("claude may be asking about another version"));
    // sent back with changes, it asks about nothing: the file is the plan
    call.status = "error".into();
    let plan = found(&call);
    assert_eq!(plan.may_start(&plan.text()), Ok(()));
    // there, and not to be read (a link in its place, for root too): what is shown is no plan, whoever's it is
    fs::rename(&path, dir.0.join("q.md")).unwrap();
    std::os::unix::fs::symlink(dir.0.join("q.md"), &path).unwrap();
    assert!(plan.text().ends_with("is gone"));
    for agent in ["claude", "agy"] {
        let plan = Plan { agent: agent.into(), ..plan.clone() };
        assert!(plan.may_start(&plan.text()).unwrap_err().contains(&format!("{agent} may be asking")));
    }
}

/// claude's box stands on the screen: its yes goes only to the plan its open call gives.
#[test]
fn a_start_at_claudes_box_is_for_the_plan_it_asks_about_and_no_earlier_one() {
    let (dir, _) = session("earlier");
    let log = dir.0.join("t.jsonl");
    let line = |kind: &str, part: serde_json::Value| format!("{}\n", serde_json::json!({"type": kind, "uuid": part["id"], "timestamp": "2023-11-14T22:13:20Z", "message": {"role": kind, "content": [part]}}));
    let call = |id: &str, input: serde_json::Value| line("assistant", serde_json::json!({"type": "tool_use", "id": id, "name": "ExitPlanMode", "input": input}));
    let back = line("user", serde_json::json!({"type": "tool_result", "tool_use_id": "p1", "is_error": true, "content": "Not yet"}));
    let first = call("p1", serde_json::json!({"plan": "# Beds"}));
    let beds = Plan { agent: "claude".into(), from: From::Turn("# Beds".into()), version: 1, started: false, asked: None, log: log.clone() };
    // (each in a transcript of its own: an agent only adds to one, and it is read on from where it ended)
    let says = |name: &str, text: &str| { let log = dir.0.join(format!("{name}.jsonl")); fs::write(&log, text).unwrap(); Plan { log, ..beds.clone() }.is_asked() };
    assert_eq!(says("first", &first), Ok(()));
    let sent_back = first + &back;
    fs::write(&log, &sent_back).unwrap();
    assert!(beds.current(), "no newer one is known: that look alone lets it go");
    for (what, more) in [("its call isn't read yet", String::new()), ("without its words", call("p2", serde_json::json!({}))), ("another plan's", call("p2", serde_json::json!({"plan": "# Sheds"})))] {
        assert!(says(what, &(sent_back.clone() + &more)).unwrap_err().contains("another version"), "{what}");
    }
    fs::write(&log, sent_back + &call("p2", serde_json::json!({"plan": "# Beds\n"}))).unwrap();
    assert_eq!(beds.is_asked(), Ok(()), "asked again in the same words");
    let file = write(&dir.0.join("p.md"), "# Beds\n", T);
    let filed = Plan { from: From::File(file.into()), ..beds.clone() };
    assert_eq!(filed.is_asked(), Ok(()), "with a file as well");
    write(&dir.0.join("p.md"), "# Sheds\n", T);
    assert!(filed.is_asked().is_err(), "its file says another thing");
    fs::remove_file(&log).unwrap();
    for log in [log.clone(), PathBuf::new()] { assert!(Plan { log, ..beds.clone() }.is_asked().is_err(), "no transcript"); }
}
