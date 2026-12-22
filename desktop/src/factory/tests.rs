use super::*;
use crate::{Project, Theme, inbox::Item};
use gpui::{TestAppContext, VisualTestContext, px, size};
use mallee::factory::{Attempt, Ask, AskKey, AskKind, Base, By, Choice, Choose, Evidence, Host, Input, Origin, Pick, Planned, Preview, RunStep};
use serde_json::json;

const ROOT: &str = "/dev/null/garden";

/// Bug fix with its checks chosen, as a preview with nothing missing.
fn preview() -> Preview {
    let file = factory::BUG_FIX.replace("argv = []", "argv = [\"./check\"]");
    let workflow = factory::parse(&file, factory::FILE, Origin::Reviewed).unwrap().remove(0);
    let choice = Choice { agent: "claude".into(), model: None, effort: None };
    let steps = workflow.steps.iter().map(|step| Planned {
        by: match workflow.roles.get(&step.owner) {
            Some(r) => By::Agent { role: step.owner.clone(), choice: Some(choice.clone()), mode: r.mode, edits: r.mode == factory::Mode::Edits, asks: None },
            None => By::Person,
        },
        step: step.clone(),
        skipped: (step.id == "gather").then(|| "the steps were in your message".into()),
    });
    Preview {
        steps: steps.collect(),
        workflow: workflow.clone(),
        input: Input { goal: "Keep my draft\nwhen I switch threads".into(), provided: true, branch: Some("draft-switch".into()), choice: Some(choice), ..Default::default() },
        base: Base { name: "main".into(), commit: "a81c2e4f00".into() },
        host: Host { name: "local".into(), label: "this Mac".into(), ssh: None },
        branch: Some("fix/draft-switch".into()),
        commands: vec![],
        leaves: vec![],
        stops: vec![],
        ends: "Ready for PR".into(),
        gaps: vec![],
    }
}

fn sub(name: &str, pane: &str) -> serde_json::Value {
    json!({"name": name, "pane": pane, "conversation": null, "choice": {"agent": "claude", "model": null, "effort": null}})
}

fn attempt(number: u32, sub: serde_json::Value, state: &str, line: &str, evidence: Vec<Evidence>) -> Attempt {
    serde_json::from_value(json!({
        "number": number, "sub": sub, "state": state, "line": line, "started": number, "ended": null, "added": 0, "removed": 0,
        "evidence": evidence, "from": null, "review": null, "seen": null,
    })).unwrap()
}

/// A run that waits at Plan: Reproduce passed, `draft-plan` wrote v2.
fn waiting() -> Run {
    let setup = preview();
    let steps: Vec<_> = setup.steps.iter().map(|p| RunStep { id: p.step.id.clone(), skipped: p.skipped.clone(), passed: false, attempts: vec![] }).collect();
    let mut run: Run = serde_json::from_value(json!({
        "id": "0a1b2c3d", "thread": "factory:0a1b2c3d", "revision": 4, "setup": setup, "rules": "", "mallee": "0.3.0", "root": ROOT,
        "worktree": "/dev/null/garden.fix", "head": "3f9e1c2aa", "state": {"kind": "needs_you"}, "active_seconds": 1140, "limit_seconds": 1800,
        "returns_used": 1, "returns_allowed": 2, "at": "plan", "steps": steps, "prepared": [], "ask": null, "answered": [], "fixed": [], "path": [],
        "pr_draft": null, "started": mallee::session::now() - 60, "changed": mallee::session::now(),
        "returned": null, "own_checks": null, "stop": false, "launched": 0,
    })).unwrap();
    run.steps[1].attempts = vec![attempt(1, sub("draft-repro", "%2"), "passed", "draft lost on a81c2e4", vec![])];
    run.steps[1].passed = true;
    run.steps[2].attempts = vec![attempt(1, sub("draft-plan", "%3"), "waiting", "Saves each draft", vec![Evidence::Note { slug: "plan".into(), version: 2 }])];
    run.ask = Some(asks("Plan v2"));
    run
}

fn asks(bound: &str) -> Ask {
    let option = |pick, label: &str, needs_reason| Choose { pick, label: label.into(), consequence: "then Fix".into(), needs_reason };
    Ask {
        key: AskKey { run: "0a1b2c3d".into(), step: "plan".into(), attempt: 1, inputs: bound.into() },
        kind: AskKind::Approve,
        title: "Plan asks you".into(),
        question: format!("Approve {bound}?"),
        recommend: Some(Pick::Approve),
        why: "Only switching loses it.".into(),
        bound: vec![bound.into()],
        diff: None,
        options: vec![option(Pick::Approve, &format!("Approve {bound}"), false), option(Pick::SendBack, "Send back to Reproduce", true)],
    }
}

fn listed(pane: &str, title: &str, state: State) -> Thread {
    let now = mallee::session::now();
    Thread {
        head: ConversationHead { pane: pane.into(), asked: title.into(), agent: "claude".into(), cwd: ROOT.into(), conv: Conversation { active: now, ..Default::default() }, ..Default::default() },
        pane: Some(std::sync::Arc::new(mallee::mux::Pane { id: pane.into(), agent: "claude".into(), alive: Some(false), ..Default::default() })),
        state,
        project: Some(0),
        remote: None,
        subs: vec![],
        day: Day::Today,
        started: now,
    }
}

fn shell<'a>(app: &'a mut TestAppContext, run: &Run) -> (Entity<Shell>, &'a mut VisualTestContext) {
    app.set_global(Theme::dark());
    let threads = vec![listed("%1", "Make saving atomic", State::Working), listed("%3", "draft-plan", State::Done), listed("%2", "draft-repro", State::Done)];
    let mut koala = listed("%9", "koala", State::Idle);
    koala.project = None;
    let data = Catalog { projects: vec![Project { root: ROOT.into(), threads, other_checkouts: vec![] }], koala, waiting: false, unread: Default::default() };
    let (view, cx) = app.add_window_view(|_, _| Shell { data: Some(data), selected: Some(ThreadKey::Pane("%1".into())), ..Default::default() });
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1440.), px(900.)));
    view.update(cx, |s, cx| s.took_runs(vec![(ROOT.into(), vec![run.clone()])], cx));
    cx.run_until_parked();
    (view, cx)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")).center();
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
}

fn page(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<run::RunView> {
    view.update(cx, |s, cx| s.run_view(cx)).expect("a run selected")
}

/// The list's roots, each with its subs.
fn tree(view: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<(String, Vec<String>)> {
    view.read_with(cx, |s, _| {
        let threads = &s.data.as_ref().unwrap().projects[0].threads;
        threads.iter().map(|t| (t.title().to_owned(), t.subs.iter().map(|t| t.title().to_owned()).collect())).collect()
    })
}

#[test]
fn a_run_is_listed_once_over_its_subs_and_opens_its_own_page() {
    let mut app = TestAppContext::single();
    let run = waiting();
    let (view, cx) = shell(&mut app, &run);
    let nested = vec![("Make saving atomic".to_owned(), vec![]), ("Keep my draft".to_owned(), vec!["draft-repro".to_owned(), "draft-plan".to_owned()])];
    assert_eq!(tree(&view, cx), nested, "in the order its steps ran");
    // Read again with nothing but its revision changed, it is still there once.
    let mut later = run.clone();
    later.revision += 1;
    view.update(cx, |s, cx| s.took_runs(vec![(ROOT.into(), vec![later])], cx));
    assert_eq!(tree(&view, cx), nested);
    // A reading begun before an answer does not take the answer back.
    view.update(cx, |s, cx| s.took_runs(vec![(ROOT.into(), vec![run.clone()])], cx));
    view.read_with(cx, |s, _| assert_eq!(s.factory.runs[ROOT][0].revision, 5));

    click(cx, "Keep my draft");
    assert!(cx.debug_bounds("run-page").is_some() && cx.debug_bounds("run-ask").is_some());
    view.read_with(cx, |s, _| {
        assert_eq!(s.selected, Some(key(&run)));
        assert_eq!(s.checkout(), Some((ROOT, "/dev/null/garden.fix")), "its panel and Review are its worktree's");
    });
    // A note a step left opens beside it, and a step opens its sub's own thread.
    click(cx, "run-left-plan");
    view.read_with(cx, |s, _| assert_eq!(s.active_tab(), Some(&Tab::Note("plan".into()))));
    view.update(cx, |s, cx| s.activate_tab(0, cx));
    cx.run_until_parked();
    click(cx, "run-step-reproduce");
    view.read_with(cx, |s, _| assert_eq!(s.thread().unwrap().title(), "draft-repro"));
    assert!(cx.debug_bounds("run-page").is_none());
}

#[test]
fn the_inbox_lists_a_runs_question_once_and_opens_the_run() {
    let lines = |s: &Shell| s.inbox_items().iter().map(|i: &Item| (i.place.clone(), i.state, i.said.clone())).collect::<Vec<_>>();
    let mut app = TestAppContext::single();
    let mut run = waiting();
    let (view, cx) = shell(&mut app, &run);
    let asked = ("Keep my draft · koala · Plan v2 · this Mac".to_owned(), State::Waiting, "Approve Plan v2?".to_owned());
    view.read_with(cx, |s, _| {
        assert_eq!(lines(s), [asked], "its finished subs are not news of their own");
        assert!(s.data.as_ref().unwrap().waiting);
    });
    click(cx, "sidebar-inbox");
    click(cx, "inbox-row-0");
    view.read_with(cx, |s, _| assert!(s.inbox.is_none() && s.run().is_some()));
    // A sub that asks has the line; its run has none.
    run.revision += 1;
    run.ask = None;
    run.steps[2].attempts[0].state = AttemptState::Asking;
    view.update(cx, |s, cx| {
        for t in s.data.as_mut().unwrap().projects[0].threads.iter_mut().flat_map(|t| &mut t.subs) {
            if t.title() == "draft-plan" {
                t.state = State::Waiting;
            }
        }
        s.took_runs(vec![(ROOT.into(), vec![run.clone()])], cx);
    });
    view.read_with(cx, |s, _| assert_eq!(lines(s).iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["Keep my draft › draft-plan"]));
    cx.run_until_parked();
    assert!(cx.debug_bounds("run-open-sub").is_some());
}

#[test]
fn a_choice_is_sent_only_for_the_question_it_was_made_on() {
    let mut app = TestAppContext::single();
    let mut run = waiting();
    let (view, cx) = shell(&mut app, &run);
    click(cx, "Keep my draft");
    let page = page(&view, cx);
    let note = |cx: &mut VisualTestContext| page.read_with(cx, |v, _| v.note_words());
    // Nothing is chosen for the person, what koala recommends included.
    click(cx, "run-send");
    assert_eq!(note(cx), "Choose an option first.");
    cx.simulate_keystrokes("2");
    cx.run_until_parked();
    click(cx, "run-send");
    assert_eq!(note(cx), "Say why first: it goes with your answer.");
    // There is no such run on disk: the choice stays, to send again.
    click(cx, "run-option-1");
    click(cx, "run-send");
    cx.executor().allow_parking();
    cx.run_until_parked();
    assert!(note(cx).starts_with("No run 0a1b2c3d here") || note(cx).contains("/dev/null"), "{}", note(cx));
    assert!(page.read_with(cx, |v, _| v.chosen()) == Some(0));
    // The plan moves on under it: the choice is let go, and nothing of it is sent.
    run.revision += 1;
    run.ask = Some(asks("Plan v3"));
    view.update(cx, |s, cx| s.took_runs(vec![(ROOT.into(), vec![run.clone()])], cx));
    cx.run_until_parked();
    assert_eq!(note(cx), "Plan changed to v3. Your answer was not sent.");
    assert_eq!(page.read_with(cx, |v, _| v.chosen()), None);
}
