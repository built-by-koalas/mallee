use super::*;
use crate::{
    Catalog, Project, Theme,
    machines::tests::{click, private, tap, thread, until},
};
use gpui::{TestAppContext, VisualTestContext, px, size};
use std::{fs, process::Command};

/// What box's mallee says of its worktree: one claude in it, asking this.
fn says(inbox: &str) -> String {
    let window = format!(r#"{{"index":1,"pane":"%3","agent":"claude","inbox":{{"said":"","doing":"","sign_in":false,{inbox},"notes":[],"own":""}}}}"#);
    format!(r#"[{{"name":"phone","branch":"phone-app","path":"/h/mallee.phone","windows":[{window}]}}]"#)
}

#[test]
fn two_projects_that_are_one_folder_there_show_its_agent_once() {
    let asks = says(r#""question":"Which format?","prompt":"p1","options":["CSV","JSON"]"#);
    let machine = |answers| Machine { name: "box".into(), answers, worktrees: serde_json::from_str(&asks).unwrap(), ..Default::default() };
    let mut there = There::default();
    for root in ["/b", "/a"] {
        there.projects.insert(root.into(), Followed::default());
        assert!(!there.hear(root, Machine { name: "box".into(), ..Default::default() }), "being asked is no news");
        assert!(there.hear(root, machine(Some(true))) && !there.hear(root, machine(Some(true))));
    }
    assert_eq!(there.agents().iter().map(|a| a.root.as_str()).collect::<Vec<_>>(), ["/a"]);
    for root in ["/a", "/b"] {
        there.hear(root, machine(Some(false)));
    }
    assert_eq!(there.unread().iter().map(|u| u.waited).collect::<Vec<_>>(), [1]);
}

#[test]
fn what_the_filter_read_of_a_machine_before_is_not_shown_as_now() {
    let asks = says(r#""question":"Which format?","prompt":"p1","options":["CSV","JSON"]"#);
    let machine = |answers, detail: &str| {
        let worktrees = serde_json::from_str(&asks).unwrap();
        Machine { name: "box".into(), answers, detail: detail.into(), worktrees, ..Default::default() }
    };
    let read = [machine(Some(true), "")];
    let mut there = There::default();
    let filter = |there: &There| (placed(there, "/a", &read).len(), there.answers("/a", &read[0]));
    assert_eq!(filter(&there), (1, Some(true)), "nobody follows it: what was read is all there is");
    there.projects.insert("/a".into(), Followed::default());
    for (now, shows) in [
        (machine(Some(true), ""), (1, Some(true))),
        (machine(None, ""), (0, Some(true))),
        (machine(None, "its mallee said nothing"), (0, Some(true))),
        (machine(Some(false), ""), (1, Some(false))),
    ] {
        there.hear("/a", now);
        assert_eq!(filter(&there), shows);
    }
}

#[test]
fn who_asks_on_another_machine_is_in_the_inbox_and_answered_there_and_a_lost_machine_is_said() {
    if !private() {
        return;
    }
    let home = std::env::var("HOME").unwrap();
    let root = format!("{home}/src/mallee");
    let there = Path::new(&std::env::var("FAKE").unwrap()).join("box");
    let say_of = |project: &str, inbox: &str| {
        fs::write(there.join("next"), says(inbox).replace("/h/mallee", &format!("/h/{project}"))).unwrap();
        fs::rename(there.join("next"), there.join(format!("says-{project}"))).unwrap();
    };
    let say = |inbox: &str| say_of("mallee", inbox);
    machine::save("box", "dev@box", None).unwrap();
    say(r#""question":"Which format?","prompt":"p1","options":["CSV","JSON"]"#);

    let mut app = TestAppContext::single();
    app.set_global(Theme::dark());
    app.update(|cx| cx.bind_keys(crate::bindings(cfg!(target_os = "macos"))));
    let koala = crate::Thread { project: None, pane: None, ..thread("%9", "koala", State::Idle, "", None) };
    // More projects than sshd takes sessions: each is on box too, and in the last one an agent asks as well.
    let mut roots = vec![root.clone()];
    for n in 1..12 {
        let other = format!("{home}/src/p{n}");
        for to in [Path::new(&other), &there.join(format!("src/p{n}"))] {
            assert!(Command::new("git").args(["clone", "-q", &root]).arg(to).status().unwrap().success());
        }
        roots.push(other);
    }
    let projects = roots.iter().map(|root| Project { root: root.clone(), threads: vec![] }).collect();
    let (view, cx) = app.add_window_view(|_, _| Shell { data: Some(Catalog { projects, koala, unread: Default::default() }), ..Default::default() });
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1440.), px(900.)));
    let waiting = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.there.agents().iter().filter(|a| a.state == State::Waiting).count());
    let unread = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.there.unread().iter().map(Unread::words).collect::<Vec<_>>());
    // Polled: `until` itself only looks.
    macro_rules! wait {
        ($what:expr, $ready:expr) => {
            for i in 0.. {
                cx.run_until_parked();
                if $ready {
                    break;
                }
                assert!(i < 1500, "waited for {}", $what);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
    }

    // Asked for the first time: not that nothing waits.
    view.update(cx, |s, cx| {
        s.follow_there(cx);
        s.there.hear(&root, Machine { name: "box".into(), ..Default::default() });
    });
    assert_eq!(unread(cx), ["Asking box who waits there…"]);
    wait!("the question", waiting(cx) == 1);
    wait!("all twelve projects", unread(cx).is_empty());
    let calls = || fs::read_to_string(there.with_file_name("calls")).unwrap().lines().filter(|l| *l == "box").count();
    assert_eq!(calls(), 1, "one connection for all of box's projects");
    say_of("p11", r#""question":"And here?","prompt":"p9","options":["Yes","No"]"#);
    wait!("the question in the twelfth", waiting(cx) == 2);
    say_of("p11", r#""question":null,"options":[]"#);
    wait!("the twelfth to go on", waiting(cx) == 1);
    assert_eq!(calls(), 1);
    assert!(cx.debug_bounds("state-inbox").is_some());

    // On its machine's row, and in the filter its worktree is one with an agent that waits.
    click(cx, "Machines");
    assert!(cx.debug_bounds("machine-waits").is_some());
    click(cx, "box");
    view.update(cx, |s, cx| {
        s.worktrees_for_palette(cx);
        s.reread_worktrees(&root, true, cx);
    });
    let phone = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.worktree_entries().into_iter().find(|e| e.key.machine == "box" && e.name == "phone"));
    wait!("box's worktrees in the filter", phone(cx).is_some());
    let entry = phone(cx).unwrap();
    assert_eq!((entry.waiting, entry.unreachable), (1, false));
    let words = view.read_with(cx, |s, _| s.there_words(&entry.key)).unwrap();
    assert_eq!(words, "claude runs here on box. What it asks you is in Inbox.");

    // Its worktree's row opens the Inbox; the choice sent goes to that agent there, for that question.
    tap(cx, "worktree-phone-app");
    assert!(cx.debug_bounds("inbox-row-0").is_some() && cx.debug_bounds("inbox-unread").is_none());
    for key in ["enter", "2", "enter"] {
        cx.simulate_keystrokes(key);
        // It counts once its question was there long enough to be read.
        cx.run_until_parked();
        cx.executor().advance_clock(crate::compose::sight::READ);
        cx.run_until_parked();
    }
    until(cx, "the answer", || there.join("answered").exists());
    let answered = fs::read_to_string(there.join("answered")).unwrap();
    assert_eq!(answered, "worktree inbox-answer ~/src/mallee phone %3 p1 2\n");
    say(r#""question":null,"options":[]"#);
    wait!("the agent to go on", waiting(cx) == 0);
    assert!(cx.debug_bounds("state-inbox").is_none() && cx.debug_bounds("inbox-row-0").is_none());

    // One that cannot be answered from here says how.
    say(r#""question":"Pick several","options":[]"#);
    wait!("the next question", waiting(cx) == 1);
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    tap(cx, "inbox-open-thread");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(copied, format!("cd '{root}' && mallee go 'phone@box' '--pane' '%3'"));

    // The Inbox, Machines, the filter and a thread on box say the same of it.
    let pane = mallee::mux::Pane { machine: "box".into(), ssh: "dev@box".into(), ..Default::default() };
    let all_say_offline = |cx: &mut VisualTestContext| {
        let o = pane.watch_machine().unwrap_err().to_string();
        assert!(o.starts_with("box is offline. Last seen"), "{o}");
        assert_eq!(unread(cx), [format!("{o} Agents that wait there are not shown; 1 waited on you then.")]);
        view.read_with(cx, |s, _| {
            assert_eq!(s.there.offline["box"].to_string(), o);
            assert_eq!(s.there_words(&entry.key).unwrap(), format!("{o} Agents that run there are not shown."));
        });
        assert!(phone(cx).unwrap().unreachable);
        assert!(waiting(cx) == 0 && cx.debug_bounds("inbox-unread").is_some());
    };
    let look = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(LOOK);
        cx.run_until_parked();
    };
    // Found silent by another look at it, such as the thread's, while its connection here still stands. (Lost an hour
    // from now, so that what the connection still says does not clear it.)
    let hex: String = "dev@box".bytes().map(|b| format!("{b:02x}")).collect();
    let reach = Path::new(&home).join("config/mallee/reach").join(hex);
    let now = mallee::session::now() as u64 * 1000;
    // Locked, as mallee does: the connection keeps saying there that box answers, and would write back what it read before.
    let found = |lost: Option<u64>| {
        let mut file = fs::File::options().write(true).open(&reach).unwrap();
        file.lock().unwrap();
        file.set_len(0).unwrap();
        let lost = lost.map_or("null".into(), |at| at.to_string());
        std::io::Write::write_all(&mut file, format!(r#"{{"seen":{now},"lost":{lost}}}"#).as_bytes()).unwrap();
    };
    found(Some(now + 3_600_000));
    look(cx);
    all_say_offline(cx);
    found(None);
    // Back: what it said before may be long answered, so it is asked, and says it again though it is the same.
    view.update(cx, |s, cx| {
        s.hear_offline(HashMap::new(), cx);
        assert!(s.there.agents().is_empty() && s.worktree_entries().iter().all(|e| !e.unreachable && e.waiting == 0));
        assert_eq!(s.there.unread().iter().map(Unread::words).collect::<Vec<_>>(), ["Asking box who waits there…"]);
    });
    wait!("box to say it again", waiting(cx) == 1 && unread(cx).is_empty());

    // Lost: it is no longer shown as asking, and which machine and what waited there is said instead.
    fs::write(there.join("away"), "").unwrap();
    // Its connection has ended before the look that counts: while it stands, its next word says that box is there.
    wait!("box to be lost", {
        let ended = view.read_with(cx, |s, _| s.there.projects[&root].machines.iter().any(|m| m.name == "box" && m.answers == Some(false)));
        look(cx);
        ended && view.read_with(cx, |s, _| s.there.offline.contains_key("box"))
    });
    all_say_offline(cx);
    fs::remove_file(there.join("away")).unwrap();
    view.read_with(cx, |s, _| s.there.again());
    // (only the next look says that it is back)
    wait!("box to be back", {
        look(cx);
        waiting(cx) == 1
    });
    wait!("all its projects", unread(cx).is_empty());
    assert!(cx.debug_bounds("inbox-unread").is_none());
    look(cx);
    assert!(view.read_with(cx, |s, _| s.there.offline.is_empty()) && !phone(cx).unwrap().unreachable);
    pane.watch_machine().unwrap();
}
