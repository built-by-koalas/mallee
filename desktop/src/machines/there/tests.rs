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
    let read = [Machine { name: "box".into(), worktrees: view.read_with(cx, |s, _| s.there.projects[&root].machines[0].worktrees.clone()), ..Default::default() }];
    let entries = view.read_with(cx, |s, _| mallee::worktrees::entries(&read, &placed(&s.there, &root, &read)));
    assert_eq!((entries[0].name.as_str(), entries[0].waiting), ("phone", 1));
    let words = view.read_with(cx, |s, _| s.there_words(&entries[0].key)).unwrap();
    assert_eq!(words, "claude runs here on box. What it asks you is in Inbox.");

    // Its worktree's row opens the Inbox; the choice sent goes to that agent there, for that question.
    tap(cx, "worktree-phone-app");
    assert!(cx.debug_bounds("inbox-row-0").is_some() && cx.debug_bounds("inbox-unread").is_none());
    for key in ["enter", "2", "enter"] {
        cx.simulate_keystrokes(key);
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

    // Lost: it is no longer shown as asking, and which machine and what waited there is said instead.
    fs::write(there.join("away"), "").unwrap();
    wait!("box to be lost", !unread(cx).is_empty());
    let said = unread(cx);
    assert_eq!(said, ["box can't be read now, so agents that wait there are not shown. Last read just now, when 1 agent waited on you."]);
    assert!(waiting(cx) == 0 && cx.debug_bounds("inbox-unread").is_some());
    // The page, open all the while, is read again as box goes and as it comes back.
    let offline = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.machines.as_ref().unwrap().offline.contains_key("box"));
    wait!("the page to say so", offline(cx));
    fs::remove_file(there.join("away")).unwrap();
    view.read_with(cx, |s, _| s.there.again());
    wait!("box to be back", waiting(cx) == 1);
    wait!("all its projects", unread(cx).is_empty());
    assert!(cx.debug_bounds("inbox-unread").is_none());
    wait!("the page to say box is back", !offline(cx));
}
