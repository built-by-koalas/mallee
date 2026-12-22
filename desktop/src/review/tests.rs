use super::*;
use crate::{Shell, ThreadKey, ThreadView};
use gpui::{Entity, TestAppContext, VisualTestContext, size};
use mallee::{
    alone,
    review::{Add, NewStop, Open},
};
use std::{fs, process::Command};

/// A selector made at run time, as `debug_bounds` takes them.
pub(crate) fn selector(id: String) -> &'static str {
    id.leak()
}

pub(crate) fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

/// A branch with one commit to review: three stops on its path, and an agent's major finding on the first.
pub(crate) struct Fixture {
    top: PathBuf,
    pub repo: PathBuf,
    pub slug: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.top);
    }
}

pub(crate) fn fixture(name: &str) -> Fixture {
    let top = std::env::temp_dir().join(format!("mallee-review-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&top);
    fs::create_dir_all(&top).unwrap();
    let repo = top.join("plans");
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(["-c", "user.email=test@example.invalid"])
            .args(args)
            .current_dir(&top)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-qb", "main", "plans"]);
    // The reviewer's name, as an agent files it.
    git(&["-C", "plans", "config", "user.name", "claude"]);
    fs::create_dir(repo.join("src")).unwrap();
    let lines = |change: bool| {
        (1..=30)
            .map(|n| match n {
                4 if change => "    let active = self.session.plan()?;".to_owned(),
                20 if change => "    send(text)".to_owned(),
                n => format!("    line({n});"),
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    };
    fs::write(repo.join("src/plan.rs"), lines(false)).unwrap();
    git(&["-C", "plans", "add", "."]);
    git(&["-C", "plans", "commit", "-qm", "first"]);
    git(&["-C", "plans", "checkout", "-qb", "fixes"]);
    fs::write(repo.join("src/plan.rs"), lines(true)).unwrap();
    fs::write(repo.join("src/test.rs"), "fn switches() {}\n").unwrap();
    git(&["-C", "plans", "add", "."]);
    git(&["-C", "plans", "commit", "-qm", "fixes"]);
    let reviews = Reviews::at(&repo);
    let slug = reviews.open(&Open::Range("main..HEAD".into())).unwrap().slug;
    let on = reviews.on(&slug);
    let stop = |file: &str, line, why: &str, part: &str| NewStop {
        file: file.into(),
        line,
        why: why.into(),
        part: part.into(),
        ..Default::default()
    };
    on.set_path(&[
        stop("src/plan.rs", 4, "Check the plan before sending. A draft can outlive the plan.", "Keep comments on the right plan"),
        stop("src/plan.rs", 20, "Send the text", ""),
        stop("src/test.rs", 1, "Replay a plan switch", "Tests"),
    ])
    .unwrap();
    on.as_agent(true)
        .add(&Add {
            file: "src/plan.rs".into(),
            line: 4,
            body: "Same revision, different plan\nIf you switch plans, this sends A's comment to B.".into(),
            kind: Some("issue".into()),
            severity: Some("major".into()),
            ..Default::default()
        })
        .unwrap();
    Fixture { top, repo, slug }
}

/// The shell on the fixture's checkout, its thread `claude` with no transcript to resume, and the Review tab open.
pub(crate) fn open<'a>(f: &Fixture, app: &'a mut TestAppContext) -> (Entity<Shell>, Entity<ReviewView>, &'a mut VisualTestContext) {
    app.set_global(Theme::dark());
    let path = f.repo.to_str().unwrap();
    let tree = alone::checkout_status(path, path).unwrap();
    let (shell, cx) = app.add_window_view(|_, cx| {
        let doc = cx.new(|cx| {
            ThreadView::new(mallee::readers::Conversation { agent: "claude", cwd: path.into(), ..Default::default() }, cx)
        });
        Shell { tree: Some(tree), hidden: true, document: Some(doc), selected: Some(ThreadKey::Pane("fixture".into())), ..Default::default() }
    });
    cx.simulate_resize(size(px(1440.), px(900.)));
    shell.update(cx, |s, cx| s.open_review(None, cx));
    cx.run_until_parked();
    let view = shell.read_with(cx, |s, _| s.current_tabs().unwrap().review.clone().unwrap().1);
    assert!(view.read_with(cx, |v, _| v.loaded()));
    (shell, view, cx)
}

pub(crate) fn heading(view: &Entity<ReviewView>, cx: &mut VisualTestContext) -> (usize, String) {
    view.read_with(cx, |v, _| (v.step, title(&v.state().unwrap().path[v.step].why).0.to_owned()))
}

#[test]
fn the_arrows_step_through_the_path_and_count_the_stops_passed() {
    let f = fixture("step");
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    assert_eq!(heading(&view, cx), (0, "Check the plan before sending".into()));
    assert!(cx.debug_bounds("review-title").is_some());
    // The first stop has nothing before it.
    click(cx, "review-previous");
    assert_eq!(heading(&view, cx).0, 0);
    click(cx, "review-next");
    assert_eq!(heading(&view, cx), (1, "Send the text".into()));
    click(cx, "review-next");
    assert_eq!(heading(&view, cx), (2, "Replay a plan switch".into()));
    // Another file is read when its stop is shown; the last stop has nothing after it.
    view.read_with(cx, |v, _| assert!(matches!(v.rows.get("src/test.rs"), Some(Ok(rows)) if !rows.is_empty())));
    click(cx, "review-next");
    assert_eq!(heading(&view, cx).0, 2);
    click(cx, "review-previous");
    assert_eq!(heading(&view, cx).0, 1);
    view.read_with(cx, |v, _| assert_eq!(v.seen, HashSet::from([0, 1, 2])));
    // The review picker opens, closes on its own button and on Escape.
    let menu = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.menu);
    click(cx, "review-base");
    assert!(menu(cx) == Some(Menu::Base));
    click(cx, "review-base");
    assert!(menu(cx).is_none());
    click(cx, "review-base");
    cx.simulate_keystrokes("escape");
    assert!(menu(cx).is_none());
    click(cx, "review-more");
    assert!(menu(cx) == Some(Menu::More));
    click(cx, "review-more");
    assert!(menu(cx).is_none());
}

#[test]
fn resolving_a_finding_writes_the_review_and_takes_it_off_its_line() {
    let f = fixture("resolve");
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    let id = Reviews::at(&f.repo).on(&f.slug).state().unwrap().threads[0].id.clone();
    let resolve = selector(format!("resolve-{id}"));
    assert!(cx.debug_bounds(resolve).is_some());
    let writes = std::rc::Rc::new(std::cell::Cell::new(0));
    let wrote = writes.clone();
    cx.update(|_, cx| cx.subscribe(&view, move |_, _: &Wrote, _| wrote.set(wrote.get() + 1)).detach());
    // While it writes, its Resolve is gone, and a second one does nothing.
    view.update(cx, |v, cx| {
        v.resolve(id.clone(), cx);
        v.resolve(id.clone(), cx);
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(cx.debug_bounds(resolve).is_none());
    cx.run_until_parked();
    assert_eq!(writes.get(), 1);
    view.read_with(cx, |v, _| assert!(v.resolving.is_empty() && v.write_note.is_none()));
    let state = Reviews::at(&f.repo).on(&f.slug).state().unwrap();
    assert_eq!(state.threads[0].state, "resolved");
    view.read_with(cx, |v, _| assert_eq!(v.state().unwrap().threads[0].state, "resolved"));
    assert!(cx.debug_bounds(resolve).is_none());
}

#[test]
fn split_shows_a_removed_line_beside_the_line_that_replaced_it() {
    let f = fixture("split");
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    let (del, add) = view.read_with(cx, |v, _| {
        let rows = v.rows["src/plan.rs"].as_ref().unwrap();
        let at = |kind: &str| rows.iter().position(|r| r.kind == kind && r.old.or(r.new) == Some(4)).unwrap();
        (at("del"), at("add"))
    });
    let (del_id, add_id) = (selector(format!("review-row-{del}")), selector(format!("review-row-{add}")));
    let top = |cx: &mut VisualTestContext, id: &'static str| cx.debug_bounds(id).map(|b| b.top());
    assert!(top(cx, del_id) < top(cx, add_id));
    click(cx, "review-layout");
    assert!(view.read_with(cx, |v, _| v.split));
    // The added line is drawn in the removed line's row, on its right.
    let (left, right) = (cx.debug_bounds(del_id).unwrap(), cx.debug_bounds(add_id).unwrap());
    assert_eq!(left.top(), right.top());
    assert!(right.left() >= left.right());
    // Each half quotes its own line.
    click(cx, add_id);
    view.read_with(cx, |v, _| {
        assert_eq!(v.line, Some(add));
        assert_eq!(v.quote().unwrap().1, "let active = self.session.plan()?;");
    });
    click(cx, del_id);
    view.read_with(cx, |v, _| assert_eq!((v.line, v.quote().unwrap().1), (Some(del), "line(4);".into())));
    click(cx, "review-layout");
    assert!(!view.read_with(cx, |v, _| v.split));
    assert!(top(cx, del_id) < top(cx, add_id));
}

#[test]
fn a_stop_whose_line_is_not_in_the_change_lights_and_quotes_nothing() {
    let f = fixture("outside");
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    // The first stop's line, once its code is gone: the review keeps it, detached.
    view.update(cx, |v, cx| {
        let Some(Ok(state)) = &mut v.state else { panic!("no review") };
        state.path[0].detached = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("review-no-line").is_some());
    assert!(cx.debug_bounds("review-row-0").is_none());
    view.read_with(cx, |v, _| assert_eq!((v.quoted(), v.quote()), (None, None)));
}

#[test]
fn a_title_ends_at_a_sentence_not_an_abbreviation() {
    assert_eq!(title("Use e.g. a map. Then more"), ("Use e.g. a map", "Then more"));
    assert_eq!(title("Check the plan before sending. A draft can outlive the plan."), ("Check the plan before sending", "A draft can outlive the plan."));
    assert_eq!(title("Send the text."), ("Send the text", ""));
    assert_eq!(title("And then..."), ("And then...", ""));
}

#[test]
fn a_reply_quotes_its_line_and_stays_here_when_it_cannot_be_sent() {
    let f = fixture("reply");
    let mut app = TestAppContext::single();
    let (shell, view, cx) = open(&f, &mut app);
    let host = mallee::places::this_host();
    view.read_with(cx, |v, _| assert_eq!(v.to, Some(format!("claude on {host}"))));
    let words = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let heard = words.clone();
    cx.update(|_, cx| cx.subscribe(&view, move |_, Reply(w): &Reply, _| heard.borrow_mut().push(w.clone())).detach());
    // The thread's composer has words of its own.
    let doc = shell.read_with(cx, |s, _| s.document.clone().unwrap());
    doc.update(cx, |d, _| d.input_mut().buf.set("mine"));
    let line = view.read_with(cx, |v, _| {
        v.rows["src/plan.rs"].as_ref().unwrap().iter().position(|r| r.kind == "add" && r.new == Some(4)).unwrap()
    });
    click(cx, selector(format!("review-row-{line}")));
    click(cx, "review-reply");
    cx.simulate_input("Compare the plan ID too.");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    // The finding on that line goes along, by its id and in its words.
    let id = view.read_with(cx, |v, _| v.state().unwrap().threads[0].id.clone());
    let sent = format!(
        "src/plan.rs:4 `let active = self.session.plan()?;`\n\nReview finding {id}, major, from claude:\n> Same revision, different plan\n\
         > If you switch plans, this sends A's comment to B.\n\nCompare the plan ID too."
    );
    assert_eq!(*words.borrow(), [sent]);
    // With no conversation to resume it fails: the reply stays here, saying why, and the composer keeps its own.
    view.read_with(cx, |v, _| {
        assert_eq!(v.reply.buf.text, "Compare the plan ID too.");
        assert!(v.reply_note.as_ref().unwrap().contains("No conversation to resume."));
        assert!(v.write_note.is_none() && !v.replying);
    });
    assert!(cx.debug_bounds("review-reply-note").is_some());
    doc.read_with(cx, |d, _| assert_eq!(d.input().buf.text, "mine"));
    // × drops the quote: the words go as they are.
    click(cx, "review-unquote");
    click(cx, "review-reply");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(words.borrow()[1], "Compare the plan ID too.");
    doc.read_with(cx, |d, _| assert_eq!(d.input().buf.text, "mine"));
    // A thread delivering takes nothing more until it is done.
    doc.update(cx, |d, cx| {
        assert!(d.say("one".into(), cx).is_some());
        assert!(d.say("two".into(), cx).is_none());
    });
    cx.run_until_parked();
}

#[test]
fn with_no_thread_to_send_to_the_reply_says_so() {
    let f = fixture("alone");
    let mut app = TestAppContext::single();
    let (shell, view, cx) = open(&f, &mut app);
    shell.update(cx, |s, cx| {
        s.document = None;
        s.review_view(None, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert_eq!(v.to, None));
    assert!(cx.debug_bounds("review-no-agent").is_some() && cx.debug_bounds("review-reply").is_none());
}

#[test]
fn the_review_tab_shown_again_reads_what_changed_outside() {
    let f = fixture("outside-write");
    let mut app = TestAppContext::single();
    let (shell, view, cx) = open(&f, &mut app);
    let id = Reviews::at(&f.repo).on(&f.slug).state().unwrap().threads[0].id.clone();
    shell.update(cx, |s, cx| s.open_tab(crate::tabs::Tab::Note("plan".into()), cx));
    Reviews::at(&f.repo).on(&f.slug).resolve(&id).unwrap();
    shell.update(cx, |s, cx| s.open_tab(crate::tabs::Tab::Review, cx));
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert_eq!(v.state().unwrap().threads[0].state, "resolved"));
}

#[test]
fn a_range_of_whole_hashes_is_named_by_short_ones() {
    let (a, b) = ("0e87fcec54088e5ed532e15fc2c5c63b02149368", "054a986c06914e74aacf65ede15e7e8a84b950d9");
    assert_eq!(short_ends(&format!("{a}..{b}")), "0e87fce..054a986");
    assert_eq!(short_ends("main..fix/draft"), "main..fix/draft");
}

#[test]
fn a_review_with_no_reading_path_is_read_by_its_findings() {
    let f = fixture("no-path");
    let on = Reviews::at(&f.repo).on(&f.slug);
    on.set_path(&[]).unwrap();
    on.add(&Add { body: "Say what the release needs".into(), ..Default::default() }).unwrap();
    let ids: Vec<_> = on.state().unwrap().threads.iter().map(|t| t.id.clone()).collect();
    let resolve = |i: usize| selector(format!("resolve-{}", ids[i]));
    let mut app = TestAppContext::single();
    let (shell, view, cx) = open(&f, &mut app);
    // The first finding, under its line, to resolve and reply to.
    assert!(cx.debug_bounds(resolve(0)).is_some() && cx.debug_bounds("review-reply").is_some());
    view.read_with(cx, |v, _| assert_eq!(v.quote().unwrap().0, "src/plan.rs:4"));
    // Then the one about no file.
    click(cx, "review-next");
    assert!(cx.debug_bounds(resolve(1)).is_some() && cx.debug_bounds(resolve(0)).is_none());
    view.read_with(cx, |v, _| assert_eq!((v.step, v.quote()), (1, None)));
    // A path written meanwhile doesn't take the finding away; one clicked in the panel opens, resolved or not.
    on.set_path(&[NewStop { file: "src/test.rs".into(), line: 1, why: "Replay a plan switch".into(), ..Default::default() }]).unwrap();
    on.resolve(&ids[0]).unwrap();
    view.update(cx, |v, cx| v.refresh(cx));
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert_eq!(v.stop().unwrap().id, ids[1]));
    click(cx, "panel-toggle");
    click(cx, "panel-Review");
    click(cx, "panel-row-2");
    view.read_with(cx, |v, _| assert_eq!((v.step, v.stop().unwrap().id), (1, ids[0].clone())));
    assert!(cx.debug_bounds("review-row-3").is_some() && cx.debug_bounds(resolve(0)).is_none());
    // Another review picked: the panel's finding is the checkout's own.
    view.update(cx, |v, _| v.slug = Some(f.slug.clone()));
    shell.update(cx, |s, cx| s.open_review(Some(Step::Finding(ids[1].clone())), cx));
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert_eq!((v.slug.clone(), v.stop().unwrap().id), (None, ids[1].clone())));
}

#[test]
fn an_open_review_follows_what_an_agent_writes() {
    let f = fixture("follow");
    let on = Reviews::at(&f.repo).on(&f.slug);
    let path = |stops: &[&str]| {
        let stops: Vec<_> = stops.iter().map(|why| NewStop { file: "src/plan.rs".into(), line: 20, why: (*why).into(), ..Default::default() }).collect();
        on.set_path(&stops).unwrap();
    };
    path(&[]);
    on.resolve(&on.state().unwrap().threads[0].id).unwrap();
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    let writes = std::rc::Rc::new(std::cell::Cell::new(0));
    let wrote = writes.clone();
    cx.update(|_, cx| cx.subscribe(&view, move |_, _: &Wrote, _| wrote.set(wrote.get() + 1)).detach());
    let recheck = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(RECHECK);
        cx.run_until_parked();
    };
    recheck(cx);
    assert_eq!(writes.get(), 0, "nothing changed");
    // A path and a finding written outside show with nothing clicked, and the panel hears of it.
    path(&["Send the text", "Then again"]);
    on.as_agent(true).add(&Add { file: "src/plan.rs".into(), line: 20, body: "Sent twice".into(), ..Default::default() }).unwrap();
    recheck(cx);
    assert_eq!(writes.get(), 1);
    let id = Reviews::at(&f.repo).on(&f.slug).state().unwrap().threads[1].id.clone();
    assert!(cx.debug_bounds(selector(format!("resolve-{id}"))).is_some());
    view.read_with(cx, |v, _| assert_eq!(v.state().unwrap().path.len(), 2));
}

/// The line of the fixture's finding changed by a later commit, and the review opened again: its id.
pub(crate) fn outdate(f: &Fixture) -> String {
    let file = f.repo.join("src/plan.rs");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("self.session.plan()?", "self.plan_now()")).unwrap();
    let args = ["-c", "user.email=test@example.invalid", "commit", "-qam", "another plan"];
    assert!(Command::new("git").args(args).current_dir(&f.repo).status().unwrap().success());
    let state = Reviews::at(&f.repo).open(&Open::Range("main..HEAD".into())).unwrap();
    let t = &state.threads[0];
    assert_eq!((state.slug.as_str(), t.state.as_str(), t.standing.as_str()), (f.slug.as_str(), "detached", "open"));
    t.id.clone()
}

#[test]
fn a_finding_whose_line_changed_stays_open_with_its_line_as_it_was() {
    let f = fixture("outdated");
    let id = outdate(&f);
    let (resolve, was) = (selector(format!("resolve-{id}")), selector(format!("was-{id}")));
    // A stop next to it, whose own line is still there.
    let stop = NewStop { file: "src/plan.rs".into(), line: 5, why: "Read what follows".into(), ..Default::default() };
    Reviews::at(&f.repo).on(&f.slug).set_path(&[stop]).unwrap();
    let mut app = TestAppContext::single();
    let (shell, view, cx) = open(&f, &mut app);
    for split in [false, true] {
        view.update(cx, |v, cx| {
            v.split = split;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds(resolve).is_some() && cx.debug_bounds(was).is_some(), "where its line was, split {split}");
    }
    // The row it shows under answers it, and the one after does not; above every row it shows under the first.
    view.update(cx, |v, _| {
        let f = v.state().unwrap().threads[0].clone();
        let rows = v.rows["src/plan.rs"].as_ref().unwrap();
        let (at, first) = (was_at(rows, &f), was_at(rows, &Finding { line: 0, ..f }));
        assert_eq!(first, 0);
        (v.line, v.quoting) = (Some(at), true);
        assert_eq!(v.answered().map(|f| &f.id), Some(&id));
        v.line = Some(at + 1);
        assert!(v.answered().is_none());
        v.line = None;
    });
    shell.update(cx, |s, cx| s.open_review(Some(Step::Finding(id.clone())), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds(resolve).is_some() && cx.debug_bounds(was).is_some() && cx.debug_bounds("review-no-line").is_some());
    // A reply takes the line as it was along: the file has it no more.
    view.read_with(cx, |v, _| {
        assert_eq!(v.quote(), Some(("src/plan.rs:4 as it was".into(), "let active = self.session.plan()?;".into())));
        assert_eq!(v.answered().unwrap().id, id);
    });
    // Its file out of the change altogether, it still shows.
    view.update(cx, |v, cx| {
        v.rows.insert("src/plan.rs".into(), Err("not in this change".into()));
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds(resolve).is_some());
    // Resolved, it is settled, though its line is still gone.
    click(cx, resolve);
    view.read_with(cx, |v, _| {
        let (t, open) = (&v.state().unwrap().threads[0], v.state().unwrap().verdict.open);
        assert_eq!((t.state.as_str(), t.standing.as_str(), open), ("detached", "resolved", 0));
    });
    assert!(cx.debug_bounds(resolve).is_none());
}

#[test]
fn a_quoted_line_is_followed_as_its_file_changes() {
    let f = fixture("follow-line");
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    let row = |kind: &str, text: &str| Row { kind: kind.into(), text: text.into(), ..Default::default() };
    view.update(cx, |v, _| {
        let file = "src/plan.rs".to_owned();
        v.rows.insert(file.clone(), Ok(vec![row("add", "a"), row("add", "b")]));
        v.line = Some(1);
        let rows = Ok(vec![row("add", "new"), row("add", "a"), row("add", "b")]);
        v.follow_line(&file, &rows);
        assert_eq!((v.line, v.quoting), (Some(2), true));
        v.rows.insert(file.clone(), rows);
        v.follow_line(&file, &Ok(vec![row("add", "a")]));
        assert_eq!((v.line, v.quoting), (None, false));
    });
}

#[test]
fn a_reply_the_agent_has_is_kept_under_its_finding() {
    let f = fixture("reply-kept");
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    let posts = || Reviews::at(&f.repo).on(&f.slug).state().unwrap().threads[0].posts.len();
    let id = view.read_with(cx, |v, _| v.state().unwrap().threads[0].id.clone());
    // Delivered as the shell does it, with an agent that takes it.
    let send = |words: &str, outcome: Result<(), String>, cx: &mut VisualTestContext| {
        view.update(cx, |v, cx| {
            v.reply.buf.set(words);
            v.send(cx);
            v.replying(cx);
            let taken = outcome.is_ok();
            v.delivered(outcome, cx);
            assert_eq!(v.sent.is_some(), taken);
        });
        cx.run_until_parked();
    };
    send("Compare the plan ID too.", Err("offline".into()), cx);
    assert_eq!(posts(), 1);
    // The shell's own delivery fails here (no conversation to resume), so only the page's part is asked.
    send("Compare the plan ID too.", Ok(()), cx);
    assert_eq!(posts(), 2);
    assert!(cx.debug_bounds(selector(format!("reply-{id}-1"))).is_some());
    // Another line is no reply to it.
    let line = view.read_with(cx, |v, _| v.rows["src/plan.rs"].as_ref().unwrap().iter().position(|r| r.new == Some(5)).unwrap());
    click(cx, selector(format!("review-row-{line}")));
    view.read_with(cx, |v, _| assert!(v.answered().is_none()));
    send("And this?", Ok(()), cx);
    assert_eq!(posts(), 2);
}

#[test]
fn a_runs_own_review_is_followed_and_stays_the_one_shown() {
    let f = fixture("follow-kept");
    let on = Reviews::at(&f.repo).on(&f.slug);
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    click(cx, "review-next");
    view.update(cx, |v, cx| v.show_kept(f.slug.clone(), cx));
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert_eq!((v.slug.as_deref(), v.step, v.state().unwrap().slug.as_str()), (Some(&*f.slug), 0, &*f.slug)));
    let had = view.read_with(cx, |v, _| v.state().unwrap().threads.len());
    on.as_agent(true).add(&Add { file: "src/plan.rs".into(), line: 20, body: "Sent twice".into(), ..Default::default() }).unwrap();
    cx.executor().advance_clock(RECHECK);
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert_eq!((v.slug.as_deref(), v.state().unwrap().threads.len()), (Some(&*f.slug), had + 1)));
}
