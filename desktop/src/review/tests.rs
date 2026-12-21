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
}

#[test]
fn resolving_a_finding_writes_the_review_and_takes_it_off_its_line() {
    let f = fixture("resolve");
    let mut app = TestAppContext::single();
    let (_, view, cx) = open(&f, &mut app);
    let id = Reviews::at(&f.repo).on(&f.slug).state().unwrap().threads[0].id.clone();
    let resolve = selector(format!("resolve-{id}"));
    assert!(cx.debug_bounds(resolve).is_some());
    click(cx, resolve);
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
    let (del, add) = (selector(format!("review-row-{del}")), selector(format!("review-row-{add}")));
    let top = |cx: &mut VisualTestContext, id: &'static str| cx.debug_bounds(id).map(|b| b.top());
    assert!(top(cx, del) < top(cx, add));
    click(cx, "review-layout");
    assert!(view.read_with(cx, |v, _| v.split));
    // The added line is drawn in the removed line's row, on its right.
    assert!(top(cx, del).is_some() && top(cx, add).is_none());
    click(cx, "review-layout");
    assert!(!view.read_with(cx, |v, _| v.split));
    assert!(top(cx, add).is_some());
}

#[test]
fn a_reply_quotes_its_line_and_goes_to_the_threads_agent() {
    let f = fixture("reply");
    let mut app = TestAppContext::single();
    let (shell, view, cx) = open(&f, &mut app);
    let host = crate::bars::this_host();
    view.read_with(cx, |v, _| assert_eq!(v.to, format!("claude on {host}")));
    let line = view.read_with(cx, |v, _| {
        v.rows["src/plan.rs"].as_ref().unwrap().iter().position(|r| r.kind == "add" && r.new == Some(4)).unwrap()
    });
    click(cx, selector(format!("review-row-{line}")));
    click(cx, "review-reply");
    cx.simulate_input("Compare the plan ID too.");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let sent = "src/plan.rs:4 `let active = self.session.plan()?;`\n\nCompare the plan ID too.";
    // The thread's composer sent it; with no conversation to resume, it waits in that composer's draft.
    let doc = shell.read_with(cx, |s, _| s.document.clone().unwrap());
    doc.read_with(cx, |d, _| assert_eq!(d.input().buf.text, sent));
    view.read_with(cx, |v, _| assert!(v.reply.buf.text.is_empty()));
    // × drops the quote: the words go as they are.
    click(cx, "review-unquote");
    click(cx, "review-reply");
    cx.simulate_input("Thanks");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    doc.read_with(cx, |d, _| assert_eq!(d.input().buf.text, format!("Thanks\n{sent}")));
}
