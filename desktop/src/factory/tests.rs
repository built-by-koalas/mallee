use super::*;
use crate::{Project, Theme, inbox::Item, tabs::Tab};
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
pub(crate) fn waiting() -> Run {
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
    let data = Catalog { projects: vec![Project { root: ROOT.into(), threads }], koala, unread: Default::default() };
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
    let asked = ("Keep my draft · koala · Plan v2 · this computer".to_owned(), State::Waiting, "Approve Plan v2?".to_owned());
    view.read_with(cx, |s, _| {
        assert_eq!(lines(s), [asked], "its finished subs are not news of their own");
        assert!(s.inbox_waits());
    });
    // Nor is one seen to finish just now.
    run.revision += 1;
    view.update(cx, |s, cx| {
        s.finished.insert(ThreadKey::Pane("%2".into()));
        s.took_runs(vec![(ROOT.into(), vec![run.clone()])], cx);
        assert_eq!(lines(s).len(), 1);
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
    // It still asks while the run stops and once it has: its row, its line and the mark beside Inbox stay.
    for state in [RunState::Stopping, RunState::Stopped { why: "You stopped it".into() }] {
        run.revision += 1;
        run.state = state;
        view.update(cx, |s, cx| s.took_runs(vec![(ROOT.into(), vec![run.clone()])], cx));
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            let run = s.data.as_ref().unwrap().projects[0].threads.iter().find(|t| is_run(t)).unwrap();
            assert_eq!(run.subs.iter().find(|t| t.title() == "draft-plan").unwrap().state, State::Waiting);
            assert_eq!(lines(s).iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["Keep my draft › draft-plan"]);
        });
        assert!(cx.debug_bounds("state-inbox").is_some());
    }
}

#[test]
fn a_runs_own_question_goes_quiet_while_it_stops() {
    let mut app = TestAppContext::single();
    let mut run = waiting();
    let (view, cx) = shell(&mut app, &run);
    assert!(cx.debug_bounds("state-inbox").is_some());
    run.state = RunState::Stopping;
    took(&view, &mut run, cx);
    assert!(cx.debug_bounds("state-inbox").is_none());
    let marks = |state| (attempt_state(state, &RunState::Stopping), attempt_state(state, &RunState::NeedsYou));
    assert_eq!(marks(AttemptState::Waiting), (State::Idle, State::Waiting));
    assert_eq!(marks(AttemptState::Inconclusive), (State::Idle, State::Waiting));
    assert_eq!(marks(AttemptState::Asking), (State::Waiting, State::Waiting), "its agent really asks");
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

/// A project with one commit, and a small `./check`.
struct Garden(std::path::PathBuf);

impl Garden {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mallee-desktop-factory-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let garden = Self(dir.canonicalize().unwrap());
        std::fs::write(garden.0.join("check"), "#!/bin/sh\n").unwrap();
        garden.git(&["init", "-q", "-b", "main"]);
        garden.commit();
        garden
    }

    fn git(&self, args: &[&str]) {
        let set = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "maintenance.auto=false"];
        let out = std::process::Command::new("git").current_dir(&self.0).args(set).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-qm", "change"]);
    }

    fn file(&self) -> Option<String> {
        std::fs::read_to_string(self.0.join(factory::FILE)).ok()
    }
}

impl Drop for Garden {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn garden_shell<'a>(app: &'a mut TestAppContext, garden: &Garden) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (view, cx) = shell(app, &waiting());
    cx.executor().allow_parking();
    view.update(cx, |s, _| {
        s.factory.runs.clear();
        let mut one = listed("%1", "Make saving atomic", State::Idle);
        one.head.cwd = garden.0.to_string_lossy().into();
        s.data.as_mut().unwrap().projects = vec![Project { root: garden.0.to_string_lossy().into(), threads: vec![one] }];
    });
    (view, cx)
}

/// Git is asked on a thread of its own.
fn until(cx: &mut VisualTestContext, ready: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..500 {
        settle(cx);
        if ready(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("waited");
}

fn settle(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
}

#[test]
fn setup_changes_nothing_until_save_writes_the_file_that_was_shown() {
    let garden = Garden::new("setup");
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    view.update(cx, |s, cx| s.open_factory(0, cx));
    cx.run_until_parked();
    let Some(crate::relay::Page::Factory(setup)) = view.read_with(cx, |s, _| s.page.clone()) else { panic!("no Factory") };
    // The template's checks have no commands: they are written here, one per check.
    click(cx, "factory-step-test");
    for name in ["factory-check-regression", "factory-check-suite"] {
        click(cx, name);
        cx.simulate_input("sh check");
        click(cx, "factory-keep");
    }
    click(cx, "factory-returns");
    click(cx, "pick-1 automatic return, then ask");
    click(cx, "factory-preview");
    assert!(cx.debug_bounds("factory-file").is_some() || cx.debug_bounds("factory-save").is_some());
    assert_eq!(setup.read_with(cx, |v, _| v.title()), format!("{} › Factory › Preview", garden.0.file_name().unwrap().to_string_lossy()));
    assert_eq!(garden.file(), None, "a preview writes nothing");
    // Someone else's file since is not written over.
    std::fs::create_dir_all(garden.0.join(".mallee")).unwrap();
    std::fs::write(garden.0.join(factory::FILE), "schema = 1\n").unwrap();
    click(cx, "factory-save");
    assert!(setup.read_with(cx, |v, _| v.note_words().contains("changed since you opened it")));
    assert_eq!(garden.file().as_deref(), Some("schema = 1\n"));
    std::fs::remove_file(garden.0.join(factory::FILE)).unwrap();
    click(cx, "factory-save");
    let text = garden.file().expect("saved");
    assert!(text.contains(r#"argv = ["sh", "check"]"#) && text.contains("automatic_returns = 1"), "{text}");
    assert!(text.contains("# A role with no agent"), "the template's words stay");
    setup.read_with(cx, |v, _| assert!(v.note_words().starts_with("Saved .mallee/factory.toml. Commit it"), "{}", v.note_words()));
}

#[test]
fn a_new_thread_shows_a_workflow_before_it_starts_and_says_what_is_missing() {
    let garden = Garden::new("pick");
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    view.update(cx, |s, cx| s.open_new_thread(false, "Keep my draft when I switch", cx));
    cx.run_until_parked();
    // Off until picked: nothing of it shows.
    assert!(cx.debug_bounds("new-workflow").is_none());
    click(cx, "chip-workflow");
    click(cx, "option-Bug fix · template");
    settle(cx);
    settle(cx);
    assert!(cx.debug_bounds("workflow-step-accept").is_some());
    // The template is no file of this project's yet, so Start starts nothing and says so.
    click(cx, "new-send");
    let page = view.read_with(cx, |s, _| s.new_thread.clone()).unwrap();
    assert_eq!(page.read_with(cx, |v, _| v.said()), "Before it can start: Save this as .mallee/factory.toml.");
    // Landed with its commands chosen, it has nothing missing, on a branch named from the words.
    std::fs::create_dir_all(garden.0.join(".mallee")).unwrap();
    std::fs::write(garden.0.join(factory::FILE), factory::BUG_FIX.replace("argv = []", r#"argv = ["sh", "check"]"#)).unwrap();
    garden.commit();
    page.update(cx, |v, cx| v.pick_workflow(Some((factory::Origin::Reviewed, "bug_fix".into())), cx));
    settle(cx);
    settle(cx);
    let shown = page.read_with(cx, |v, _| v.shown_run()).expect("a preview");
    assert!(cx.debug_bounds("workflow-asks-fix").is_some(), "what its agent asks is beside the step");
    assert!(cx.debug_bounds("workflow-asks-accept").is_none(), "the person's own step has none");
    assert_eq!(shown.branch.as_deref(), Some("keep-my-draft-when"));
    let left: Vec<_> = shown.gaps.iter().map(|g| g.what.as_str()).filter(|w| !w.starts_with("Install") && !w.contains("agent")).collect();
    assert_eq!(left, [""; 0], "only an agent this computer may lack");
    // Words not previewed yet are not started.
    page.update_in(cx, |v, window, cx| {
        use crate::compose::input::Field;
        v.input_mut().replace(None, " now");
        v.edited(window, cx);
        v.send(cx);
    });
    assert_eq!(page.read_with(cx, |v, _| v.said()), "Reading what it would do. Start it once its steps show.");
    assert!(factory::runs(&garden.0).unwrap().is_empty());
}

#[test]
fn an_agent_the_run_only_now_started_is_under_it() {
    let run = waiting();
    let mut data = Catalog { projects: vec![Project { root: ROOT.into(), threads: vec![listed("%1", "Make saving atomic", State::Working)] }], koala: listed("%9", "koala", State::Idle), unread: Default::default() };
    let mut new = listed("%7", "draft-fix", State::Working);
    new.pane = Some(std::sync::Arc::new(mallee::mux::Pane { id: "%7".into(), factory: run.id.clone(), ..Default::default() }));
    data.projects[0].threads.push(new);
    place(&mut data, &HashMap::from([(ROOT.to_owned(), vec![run])]));
    let [other, run] = &data.projects[0].threads[..] else { panic!("the new agent is listed beside its run") };
    assert_eq!((other.head.pane.as_str(), run.subs.len(), run.subs[0].head.pane.as_str()), ("%1", 1, "%7"));
}

#[test]
fn an_approval_asked_for_again_is_shown_as_stale() {
    let mut app = TestAppContext::single();
    let mut run = waiting();
    let answer = |pick, title: &str, bound: &[&str]| factory::Answered { key: asks("Plan v1").key, title: title.into(), pick, reason: String::new(), at: 0, bound: bound.iter().map(|b| (*b).to_owned()).collect() };
    // Another question of the same step, allowed: not an approval of the plan.
    run.answered = vec![answer(Pick::Approve, "The change edits what checks it", &["head 3f9e1c2"])];
    let (view, cx) = shell(&mut app, &run);
    click(cx, "Keep my draft");
    let page = page(&view, cx);
    assert!(cx.debug_bounds("run-note").is_none());
    let mut now = |answered, bound: &[&str], cx: &mut VisualTestContext| {
        (run.revision, run.answered) = (run.revision + 1, answered);
        run.ask.as_mut().unwrap().bound = bound.iter().map(|b| (*b).to_owned()).collect();
        view.update(cx, |s, cx| s.took_runs(vec![(ROOT.into(), vec![run.clone()])], cx));
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("run-note").is_some(), page.read_with(cx, |v, _| !v.note_words().is_empty()));
        page.read_with(cx, |v, _| v.note_words())
    };
    let approved = |bound: &[&str]| vec![answer(Pick::Approve, "Plan asks you", bound)];
    let same = "What you approved has changed since. Your approval no longer counts.";
    assert_eq!(now(approved(&["Plan v1"]), &["Plan v3"], cx), "Plan changed to v3. Your approval no longer counts.");
    // The checks or the worktree changed under the same plan; Review only names nothing; an older answer kept nothing.
    assert_eq!(now(approved(&["Plan v2"]), &["Plan v2"], cx), same);
    assert_eq!(now(approved(&[]), &[], cx), same);
    assert_eq!(now(approved(&[]), &["Plan v2"], cx), same);
    // Sent back since, it is asked again because the person said so.
    let sent_back = [approved(&["Plan v1"]), vec![answer(Pick::SendBack, "Plan asks you", &["Plan v1"])]].concat();
    assert_eq!(now(sent_back, &["Plan v2"], cx), "");
}

#[test]
fn a_runs_agent_keeps_its_name_once_its_terminal_closes() {
    let mut run = waiting();
    let mut closed = listed("", "You do one step, Reproduce, of a longer run", State::Idle);
    (closed.pane, closed.head.conv.id) = (None, "c1".into());
    run.steps[1].attempts[0].sub.as_mut().unwrap().conversation = Some("c1".into());
    let mut data = Catalog { projects: vec![Project { root: ROOT.into(), threads: vec![closed] }], koala: listed("%9", "koala", State::Idle), unread: Default::default() };
    place(&mut data, &HashMap::from([(ROOT.to_owned(), vec![run])]));
    assert_eq!(data.projects[0].threads[0].subs[0].title(), "draft-repro");
}

#[test]
fn factory_is_one_place_at_a_time_with_designs_notes_and_new_thread() {
    let garden = Garden::new("places");
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    let at = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        view.read_with(cx, |s, _| assert!(s.machines.is_none()));
        view.read_with(cx, |s, _| (s.in_designs, s.in_notes, matches!(s.page, Some(crate::relay::Page::Factory(_))), s.new_thread_view().is_some()))
    };
    view.update(cx, |s, cx| s.open_designs(cx));
    assert_eq!(at(cx), (true, false, false, false));
    view.update(cx, |s, cx| s.open_factory(0, cx));
    assert_eq!(at(cx), (false, false, true, false));
    view.update(cx, |s, cx| s.open_designs(cx));
    assert_eq!(at(cx), (true, false, false, false));
    view.update(cx, |s, cx| s.open_factory(0, cx));
    view.update(cx, |s, cx| s.open_notes(cx));
    assert_eq!(at(cx), (false, true, false, false));
    view.update(cx, |s, cx| s.open_factory(0, cx));
    assert_eq!(at(cx), (false, false, true, false));
    view.update(cx, |s, cx| s.open_new_thread(false, "", cx));
    assert_eq!(at(cx), (false, false, false, true));
    // Machines takes the place of each, and each its.
    let (_home, _one) = crate::sidebar::tests::private_home();
    for place in ["factory", "designs", "notes", "new thread", "a thread"] {
        view.update(cx, |s, cx| {
            s.open_factory(0, cx);
            s.open_machines(crate::machines::At::List, cx);
            assert!(s.machines.is_some() && s.page.is_none(), "over Factory");
            match place {
                "factory" => s.open_factory(0, cx),
                "designs" => s.open_designs(cx),
                "notes" => s.open_notes(cx),
                "new thread" => s.open_new_thread(false, "", cx),
                _ => s.select(ThreadKey::Pane("%1".into()), cx),
            }
        });
        let there = [place == "designs", place == "notes", place == "factory", place == "new thread"];
        assert_eq!(<[bool; 4]>::from(at(cx)), there, "{place} over Machines");
    }
    // An open right sidebar waits behind Factory, which has no button for it, and behind Machines and Notes. Its key
    // shows it beside the thread, and does not close it unseen.
    cx.simulate_resize(size(px(760.), px(600.)));
    let left = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.debug_bounds("list-options").is_some()
    };
    view.update(cx, |s, cx| s.open_factory(0, cx));
    assert!(left(cx));
    view.update(cx, |s, cx| s.toggle_panel(cx));
    assert!(!left(cx) && cx.debug_bounds("checkout-panel").is_some());
    type Open = fn(&mut Shell, &mut Context<Shell>);
    let over: [(&str, Open); 4] = [
        ("Factory", |s, cx| s.open_factory(0, cx)),
        ("Machines", |s, cx| s.open_machines(crate::machines::At::List, cx)),
        ("Notes", |s, cx| s.open_notes(cx)),
        ("Designs", |s, cx| s.open_designs(cx)),
    ];
    for (name, open) in over {
        view.update(cx, open);
        assert!(left(cx) && cx.debug_bounds("checkout-panel").is_none(), "{name}");
        view.update(cx, |s, cx| s.toggle_panel(cx));
        assert!(!left(cx) && cx.debug_bounds("checkout-panel").is_some(), "{name}");
        view.read_with(cx, |s, _| assert!(!s.whole_width(), "{name}"));
        // A tab of the thread comes up in its place; with no thread there is none, and the page stays.
        view.update(cx, |s, cx| s.select(ThreadKey::Pane("%1".into()), cx));
        for (tab, picked) in [(Tab::File("x".into()), true), (Tab::File("x".into()), false)] {
            view.update(cx, open);
            let key = view.read_with(cx, |s, _| s.selected.clone());
            view.update(cx, |s, cx| {
                s.selected = key.clone().filter(|_| picked);
                s.open_tab(tab, cx);
                s.activate_tab(1, cx);
                assert_eq!(s.whole_width(), !picked, "{name}");
                s.selected = key;
            });
        }
        view.update(cx, open);
        view.update(cx, |s, cx| {
            s.activate_tab(0, cx);
            assert!(!s.whole_width(), "{name}: the thread itself");
        });
    }
}

/// Set up in Factory, a workflow was still said to miss what it had.
#[test]
fn new_thread_left_for_factory_reads_its_workflow_again() {
    let garden = Garden::new("set-up");
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    view.update(cx, |s, cx| s.open_new_thread(false, "Keep my draft", cx));
    let new = view.read_with(cx, |s, _| s.new_thread.clone()).unwrap();
    std::fs::create_dir_all(garden.0.join(".mallee")).unwrap();
    std::fs::write(garden.0.join(factory::FILE), factory::BUG_FIX).unwrap();
    garden.commit();
    new.update(cx, |v, cx| v.pick_workflow(Some((factory::Origin::Reviewed, "bug_fix".into())), cx));
    let gaps = |cx: &mut VisualTestContext| {
        until(cx, |cx| new.read_with(cx, |v, cx| v.up_to_date(cx)));
        new.read_with(cx, |v, _| v.shown_run().unwrap_or_else(|| panic!("{:?}", v.why_not())).gaps.len())
    };
    let before = gaps(cx);
    view.update(cx, |s, cx| s.open_factory(0, cx));
    std::fs::write(garden.0.join(factory::FILE), factory::BUG_FIX.replace("argv = []", r#"argv = ["sh", "check"]"#)).unwrap();
    garden.commit();
    view.update(cx, |s, cx| s.open_new_thread(false, "", cx));
    assert!(view.read_with(cx, |s, _| s.new_thread.as_ref() == Some(&new)));
    assert!(gaps(cx) < before);
}

/// Each page asked every agent again.
#[test]
fn factory_has_the_agents_the_window_reads() {
    let garden = Garden::new("agents");
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    // Being read already, they are not asked by the page.
    view.update(cx, |s, cx| {
        s.agents_read = Some(gpui::Task::ready(()));
        s.open_factory(0, cx);
    });
    settle(cx);
    let known = |cx: &mut VisualTestContext| view.read_with(cx, |s, cx| match &s.page {
        Some(crate::relay::Page::Factory(page)) => page.read(cx).agents(),
        _ => panic!("no Factory"),
    });
    assert_eq!(known(cx), 0);
    // Opened first, it has the window read them, and shows them as they come.
    view.update(cx, |s, cx| {
        s.agents_read = None;
        s.open_factory(0, cx);
        assert!(s.agents_read.is_some());
    });
    until(cx, |cx| view.read_with(cx, |s, _| s.agents.is_some()));
    assert!(known(cx) > 0);
}

/// ⌘K kept the worktrees it had read before a run made one.
#[test]
fn a_worktree_a_run_makes_is_found_by_name() {
    let garden = Garden::new("made");
    let root = garden.0.to_string_lossy().into_owned();
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    let mut run = waiting();
    (run.root, run.worktree) = (root.clone(), None);
    took(&view, &mut run, cx);
    view.update(cx, |s, cx| s.narrow(&root, cx));
    for (name, one) in [("side", true), ("other", false)] {
        garden.git(&["worktree", "add", "-q", "-b", name, name]);
        run.worktree = Some(format!("{root}/{name}"));
        run.revision += 1;
        view.update(cx, |s, cx| match one {
            true => s.took_run(run.clone(), cx),
            false => s.took_runs(vec![(root.clone(), vec![run.clone()])], cx),
        });
        until(cx, |cx| view.read_with(cx, |s, _| s.worktree_entries().iter().any(|e| e.name == name)));
    }
}

fn took(view: &Entity<Shell>, run: &mut Run, cx: &mut VisualTestContext) {
    run.revision += 1;
    let root = view.read_with(cx, |s, _| s.data.as_ref().unwrap().projects[0].root.clone());
    view.update(cx, |s, cx| s.took_runs(vec![(root, vec![run.clone()])], cx));
    cx.run_until_parked();
}

#[test]
fn a_digit_typed_in_the_reason_is_a_word_of_it() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, &waiting());
    click(cx, "Keep my draft");
    let page = page(&view, cx);
    cx.simulate_keystrokes("2");
    cx.simulate_input("see line 1");
    cx.run_until_parked();
    page.read_with(cx, |v, cx| assert_eq!((v.chosen(), v.reason(cx).as_str()), (Some(1), "see line 1")));
}

#[test]
fn an_answer_too_late_shows_what_is_asked_now_and_keeps_saying_so() {
    let garden = Garden::new("late");
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    let mut run = waiting();
    run.root = garden.0.to_string_lossy().into();
    took(&view, &mut run, cx);
    click(cx, "Keep my draft");
    let page = page(&view, cx);
    click(cx, "run-option-1");
    // The plan moves on, and this window has not read it yet.
    (run.revision, run.ask) = (run.revision + 1, Some(asks("Plan v3")));
    let folder = garden.0.join(".git/mallee/factory").join(&run.id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("run.json"), serde_json::to_vec(&run).unwrap()).unwrap();
    click(cx, "run-send");
    let said = "Plan changed to v3. Your answer was not sent.";
    page.read_with(cx, |v, _| assert_eq!((v.note_words().as_str(), v.run.ask.as_ref()), (said, run.ask.as_ref())));
    took(&view, &mut run, cx);
    page.read_with(cx, |v, _| assert_eq!(v.note_words(), said));
}

#[test]
fn a_question_is_answerable_only_while_the_run_waits_on_it() {
    let mut app = TestAppContext::single();
    let mut run = waiting();
    let (view, cx) = shell(&mut app, &run);
    click(cx, "Keep my draft");
    let page = page(&view, cx);
    cx.simulate_keystrokes("1");
    run.state = RunState::Unknown { why: "git did not answer".into() };
    took(&view, &mut run, cx);
    assert!(cx.debug_bounds("run-ask").is_none() && cx.debug_bounds("run-carry-on").is_some());
    view.read_with(cx, |s, _| {
        let items = s.inbox_items();
        assert_eq!((items[0].place.as_str(), items[0].said.as_str()), ("Keep my draft · koala · this computer", "git did not answer"));
    });
    page.update(cx, |v, cx| v.send(cx));
    cx.simulate_keystrokes("2");
    page.read_with(cx, |v, _| assert_eq!((v.chosen(), v.note_words()), (None, String::new())));
    // Known again, the same question is back with the choice made on it.
    run.state = RunState::NeedsYou;
    took(&view, &mut run, cx);
    page.read_with(cx, |v, _| assert_eq!(v.chosen(), Some(0)));
    run.state = RunState::Stopping;
    took(&view, &mut run, cx);
    assert!(cx.debug_bounds("run-ask").is_none() && cx.debug_bounds("run-send").is_none());
}

#[test]
fn a_runs_review_opens_by_its_own_name() {
    let garden = Garden::new("review");
    let mut app = TestAppContext::single();
    let mut run = waiting();
    run.root = garden.0.to_string_lossy().into();
    run.worktree = Some(run.root.clone());
    let review = |slug: &str| Evidence::Review { slug: slug.into(), commit: "3f9e1c2aa".into(), findings: 1, blockers: 0, warnings: 1 };
    let at = run.steps.iter().position(|s| s.id == "review").unwrap();
    run.steps[at].attempts = vec![attempt(1, sub("draft-review", "%5"), "failed", "one blocker", vec![review("pass-1")]), attempt(2, sub("draft-review-2", "%6"), "passed", "clean", vec![review("pass-2")])];
    let (view, cx) = garden_shell(&mut app, &garden);
    took(&view, &mut run, cx);
    for button in ["run-left-review", "run-review"] {
        view.update(cx, |s, cx| s.select(key(&run), cx));
        cx.run_until_parked();
        // As a person reading another review left it.
        let shown = view.update(cx, |s, cx| {
            s.open_review(None, cx);
            s.review_view(None, cx)
        });
        let shown = shown.unwrap();
        shown.update(cx, |v, cx| v.show_kept("another".into(), cx));
        view.update(cx, |s, cx| s.activate_tab(0, cx));
        cx.run_until_parked();
        click(cx, button);
        view.read_with(cx, |s, _| assert_eq!(s.active_tab(), Some(&Tab::Review)));
        assert_eq!(shown.read_with(cx, |v, _| v.slug.clone()).as_deref(), Some("pass-2"), "{button}");
    }
    // Pressed before the checkout is read: still the run's own once it is, not the checkout's.
    let tree = view.update(cx, |s, cx| {
        s.activate_tab(0, cx);
        s.tabs.get_mut(&key(&run)).unwrap().review = None;
        s.tree_read = None;
        s.tree.take()
    });
    assert!(tree.is_some());
    cx.run_until_parked();
    click(cx, "run-review");
    view.read_with(cx, |s, _| assert!(s.active_tab() == Some(&Tab::Review) && s.tabs[&key(&run)].review.is_none()));
    view.update(cx, |s, cx| s.set_tree(tree, cx));
    cx.run_until_parked();
    let shown = view.update(cx, |s, cx| s.review_view(None, cx)).unwrap();
    assert_eq!(shown.read_with(cx, |v, _| v.slug.clone()).as_deref(), Some("pass-2"));
    // Its tab closed before the checkout is read: Review opened by itself later is the checkout's again.
    let tree = view.update(cx, |s, cx| {
        s.close_tab(cx);
        s.tree_read = None;
        s.tree.take()
    });
    assert!(tree.is_some());
    cx.run_until_parked();
    click(cx, "run-review");
    view.update(cx, |s, cx| {
        assert_eq!(s.tabs[&key(&run)].review_asked.as_deref(), Some("pass-2"));
        s.close_tab(cx);
        assert_eq!(s.active_tab(), None);
        s.set_tree(tree, cx);
        s.open_review(None, cx);
    });
    cx.run_until_parked();
    let shown = view.update(cx, |s, cx| s.review_view(None, cx)).unwrap();
    assert_ne!(shown.read_with(cx, |v, _| v.slug.clone()).as_deref(), Some("pass-2"));
}

#[test]
fn a_reading_begun_before_a_run_started_does_not_drop_it() {
    let mut app = TestAppContext::single();
    let (view, cx) = shell(&mut app, &waiting());
    let began = view.read_with(cx, |s, _| s.factory.taken);
    let mut new = waiting();
    (new.id, new.thread) = ("ffffffff".into(), "factory:ffffffff".into());
    view.update(cx, |s, cx| {
        s.took_run(new, cx);
        s.took_reading(began, vec![(ROOT.into(), vec![waiting()])], cx);
        assert_eq!(s.factory.runs[ROOT].len(), 2);
        s.took_reading(s.factory.taken, vec![(ROOT.into(), vec![waiting()])], cx);
        assert_eq!(s.factory.runs[ROOT].len(), 1, "one begun since counts");
    });
}

#[test]
fn a_command_being_written_is_kept_when_another_or_another_step_is_opened() {
    let garden = Garden::new("writing");
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    view.update(cx, |s, cx| s.open_factory(0, cx));
    cx.run_until_parked();
    let Some(crate::relay::Page::Factory(setup)) = view.read_with(cx, |s, _| s.page.clone()) else { panic!("no Factory") };
    let argv = |name: &str, cx: &mut VisualTestContext| setup.read_with(cx, |v, _| v.argv(name));
    click(cx, "factory-step-test");
    // Looked at and left as it was, nothing is changed.
    click(cx, "factory-check-regression");
    click(cx, "factory-check-suite");
    assert!(!setup.read_with(cx, |v, _| v.changed()));
    cx.simulate_input("sh suite");
    click(cx, "factory-check-regression");
    cx.simulate_input("sh one");
    click(cx, "factory-step-fix");
    assert_eq!((argv("suite", cx), argv("regression", cx)), (vec!["sh".into(), "suite".into()], vec!["sh".into(), "one".into()]));
    // One that cannot be kept stays open.
    click(cx, "factory-step-test");
    click(cx, "factory-check-suite");
    cx.simulate_input(" 'x");
    click(cx, "factory-step-fix");
    assert!(cx.debug_bounds("factory-keep").is_some());
    assert_eq!(setup.read_with(cx, |v, _| v.note_words().to_owned()), "A quote is not closed.");
}

#[test]
fn a_preview_stays_with_its_workflow_and_save_writes_only_changes() {
    let garden = Garden::new("same");
    std::fs::create_dir_all(garden.0.join(".mallee")).unwrap();
    std::fs::write(garden.0.join(factory::FILE), factory::BUG_FIX.replace("argv = []", r#"argv = ["sh", "check"]"#)).unwrap();
    garden.commit();
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    view.update(cx, |s, cx| s.open_factory(0, cx));
    cx.run_until_parked();
    let Some(crate::relay::Page::Factory(setup)) = view.read_with(cx, |s, _| s.page.clone()) else { panic!("no Factory") };
    setup.update(cx, |v, cx| {
        assert!(v.opens(setup::Field::Workflow));
        v.preview(cx);
        assert!(!v.opens(setup::Field::Workflow), "while the preview is on its way");
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("factory-save").is_some());
    click(cx, "factory-save");
    assert_eq!(setup.read_with(cx, |v, _| v.note_words().to_owned()), "", "nothing changed, nothing saved");
}

#[test]
fn what_a_run_would_do_is_read_again_for_another_checkout_an_attachment_and_another_agent() {
    use crate::compose::{attach::Attaching, input::Field as _};
    let garden = Garden::new("again");
    garden.git(&["worktree", "add", "-q", "-b", "side", "side"]);
    let side = garden.0.join("side");
    std::fs::create_dir_all(side.join(".mallee")).unwrap();
    std::fs::write(side.join(factory::FILE), factory::BUG_FIX).unwrap();
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    view.update(cx, |s, cx| s.open_new_thread(false, "Look at it", cx));
    let page = view.read_with(cx, |s, _| s.new_thread.clone()).unwrap();
    page.update(cx, |v, cx| v.pick_workflow(Some((factory::Origin::BuiltIn, "review_only".into())), cx));
    let ready = |cx: &mut VisualTestContext| {
        settle(cx);
        settle(cx);
        page.read_with(cx, |v, cx| (v.shown_run().map(|p| (p.input.goal, p.input.choice.unwrap().agent)), v.up_to_date(cx)))
    };
    let (Some(_), true) = ready(cx) else { panic!("not read") };
    let side = side.to_string_lossy().into_owned();
    until(cx, |cx| page.read_with(cx, |v, _| v.trees.len()) == 2);
    click(cx, "chip-checkout");
    cx.simulate_input("side");
    cx.simulate_keystrokes("enter");
    assert_eq!(page.read_with(cx, |v, _| v.cwd.clone()), side);
    let (Some(_), true) = ready(cx) else { panic!("not read for the checkout") };
    click(cx, "chip-workflow");
    assert!(cx.debug_bounds("option-Bug fix · draft").is_some(), "its own workflows, not the other checkout's");
    cx.simulate_keystrokes("escape");
    // Attached with a key, and taken off with its ×.
    page.update_in(cx, |v, window, cx| {
        v.attach_mut().set_all(vec![mallee::compose::Attachment::Pr { number: 68, title: "Release".into() }]);
        v.input_mut().replace(None, " @rel");
        v.edited(window, cx);
        window.focus(&v.field_focus().clone(), cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    let (with, true) = ready(cx) else { panic!("not read with what is attached") };
    assert!(with.unwrap().0.contains("#68"));
    click(cx, "unattach-0");
    let (without, true) = ready(cx) else { panic!("not read without it") };
    assert!(!without.unwrap().0.contains("#68"));
    // The agent in hand turns out not to be installed.
    let there = mallee::agents::AgentInfo { name: "another".into(), installed: true, ..Default::default() };
    page.update(cx, |v, cx| v.set_agents(std::sync::Arc::new(vec![there]), vec![], cx));
    let (agent, true) = ready(cx) else { panic!("not read for the agent") };
    assert_eq!(agent.unwrap().1, "another");
}

#[test]
fn a_plan_written_again_shows_its_version_not_when_the_last_one_was_answered() {
    let mut app = TestAppContext::single();
    let mut run = waiting();
    let answer = |attempt, pick| factory::Answered { key: AskKey { attempt, ..asks("Plan v1").key }, title: "Plan asks you".into(), pick, reason: String::new(), at: 0, bound: vec![] };
    let again = attempt(2, sub("draft-plan-2", "%4"), "waiting", "", vec![Evidence::Note { slug: "plan".into(), version: 3 }]);
    (run.answered, run.state) = (vec![answer(1, Pick::SendBack)], RunState::Unknown { why: "git did not answer".into() });
    run.steps[2].attempts.push(again.clone());
    let (view, cx) = shell(&mut app, &run);
    click(cx, "Keep my draft");
    let word = |cx: &mut VisualTestContext| page(&view, cx).read_with(cx, |v, _| v.left("plan", 2, &again).0);
    assert_eq!(word(cx), "v3", "asked, though not known to go on");
    run.ask = None;
    took(&view, &mut run, cx);
    assert_eq!(word(cx), "v3", "stopped: only the first was answered");
    run.answered.push(answer(2, Pick::Approve));
    took(&view, &mut run, cx);
    assert!(word(cx).contains(':'), "when it was approved");
}

/// The run's page on `run`, opened as a click in the sidebar does.
fn opened<'a>(app: &'a mut TestAppContext, run: &Run) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (view, cx) = shell(app, run);
    click(cx, "Keep my draft");
    (view, cx)
}

#[test]
fn a_long_question_is_scrolled_to_its_end_by_wheel_and_keys() {
    let mut app = TestAppContext::single();
    let mut run = waiting();
    let ask = run.ask.as_mut().unwrap();
    ask.question += &"\nOne more line on what it is about.".repeat(60);
    let (_, cx) = opened(&mut app, &run);
    let send = |cx: &mut VisualTestContext| cx.debug_bounds("run-send").unwrap().bottom();
    let page = cx.debug_bounds("run-page").unwrap();
    assert!(page.bottom() <= px(900.) && send(cx) > page.bottom(), "Send starts out of sight");
    let top = send(cx);
    cx.simulate_event(gpui::ScrollEvent { position: page.center(), delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-9000.))), ..Default::default() });
    cx.run_until_parked();
    assert!(send(cx) < page.bottom(), "by wheel");
    cx.simulate_keystrokes("home");
    assert_eq!(send(cx), top);
    for keys in ["end", "pagedown pagedown pagedown pagedown"] {
        cx.simulate_keystrokes(keys);
        assert!(send(cx) < page.bottom(), "by {keys}");
        cx.simulate_keystrokes("home");
    }
    cx.simulate_keystrokes("down");
    assert!(send(cx) < top);
    // An answer that wants a reason shows its field, and Send under it.
    cx.simulate_keystrokes("home 2");
    assert!(cx.debug_bounds("field-Reason").is_some_and(|f| f.top() > page.top()) && send(cx) < page.bottom());
}

#[test]
fn a_question_takes_keys_from_the_sidebar_and_again_after_the_last_one() {
    let mut app = TestAppContext::single();
    let mut run = waiting();
    let (view, cx) = opened(&mut app, &run);
    let chosen = |view: &Entity<Shell>, cx: &mut VisualTestContext| page(view, cx).read_with(cx, |v, _| v.chosen());
    // Its page was there before; opened again, it has the keyboard again.
    click(cx, "Make saving atomic");
    click(cx, "Keep my draft");
    cx.simulate_keystrokes("1");
    assert_eq!(chosen(&view, cx), Some(0));
    // Answered from the reason's field, which goes with its question.
    cx.simulate_keystrokes("2");
    cx.simulate_input("too wide");
    run.ask = None;
    took(&view, &mut run, cx);
    run.ask = Some(asks("Plan v3"));
    took(&view, &mut run, cx);
    cx.simulate_keystrokes("1");
    assert_eq!(chosen(&view, cx), Some(0), "the next question");
}

#[test]
fn a_plan_is_approved_with_its_words_on_the_page() {
    let garden = Garden::new("words");
    let mut notes = mallee::notes::Notes::open(&mallee::notes::repo_dir_in(&garden.0).unwrap()).unwrap();
    for body in ["Saves nothing yet.", "## Scope\n\nSaves each draft.\n\n- A keeps its own"] {
        notes.write("plan", Some("Plan: drafts".into()), None, body.into(), None, "draft-plan", None).unwrap();
    }
    let mut app = TestAppContext::single();
    let mut run = waiting();
    run.root = garden.0.to_string_lossy().into();
    let (view, cx) = opened(&mut app, &run);
    let words = |view: &Entity<Shell>, cx: &mut VisualTestContext| page(view, cx).read_with(cx, |v, _| v.plan_words());
    assert_eq!(words(&view, cx), Some(Ok("## Scope\n\nSaves each draft.\n\n- A keeps its own".into())));
    let (plan, option) = (cx.debug_bounds("run-plan").unwrap(), cx.debug_bounds("run-option-1").unwrap());
    assert!(plan.bottom() <= option.top(), "read before it is answered");
    // Not before they show.
    page(&view, cx).update_in(cx, |v, window, cx| {
        v.still_reading();
        v.pick(0, window, cx);
        v.send(cx);
        assert_eq!(v.note_words(), "Its words are still being read. Send it once they show.");
    });
    // The version asked about: not the newest, nor the one the step last left.
    run.ask = Some(asks("Plan v1"));
    took(&view, &mut run, cx);
    assert_eq!(words(&view, cx), Some(Ok("Saves nothing yet.".into())));
    run.ask = Some(asks("Plan v9"));
    took(&view, &mut run, cx);
    assert_eq!(words(&view, cx), Some(Err("its note is gone".into())));
    // Only what is to be approved.
    run.ask.as_mut().unwrap().kind = AskKind::Paused;
    took(&view, &mut run, cx);
    assert!(words(&view, cx).is_none() && cx.debug_bounds("run-plan").is_none());
}

#[test]
fn a_plan_changed_by_a_reader_pauses_the_run_and_its_new_version_is_asked_for() {
    let mut app = TestAppContext::single();
    let mut run = waiting();
    let first = asks("Plan v1");
    run.answered = vec![factory::Answered { key: first.key, title: first.title, pick: Pick::Approve, reason: String::new(), at: 0, bound: first.bound }];
    let mut paused = asks("Plan v1");
    paused.key = AskKey { step: "review".into(), ..paused.key };
    (paused.kind, paused.title, paused.bound) = (AskKind::Paused, "Review needs you".into(), vec![]);
    paused.question = "draft-review may only read, and the plan you approved changed during its step: v1 is now v2".into();
    run.ask = Some(paused);
    let (view, cx) = opened(&mut app, &run);
    let note = |view: &Entity<Shell>, cx: &mut VisualTestContext| page(view, cx).read_with(cx, |v, _| v.note_words());
    assert_eq!(note(&view, cx), "", "its question says it");
    view.read_with(cx, |s, _| assert!(s.inbox_items().iter().any(|i| i.said.contains("v1 is now v2") && i.state == State::Waiting)));
    run.ask = Some(asks("Plan v2"));
    run.ask.as_mut().unwrap().key.attempt = 2;
    took(&view, &mut run, cx);
    assert_eq!(note(&view, cx), "Plan changed to v2. Your approval no longer counts.");
}

#[test]
fn a_finished_run_shows_the_agent_it_left_open() {
    let mut app = TestAppContext::single();
    let mut run = waiting();
    (run.ask, run.state) = (None, RunState::Finished { ends: "Ready for PR".into() });
    let (view, cx) = opened(&mut app, &run);
    assert!(cx.debug_bounds("run-open-draft-plan").is_none(), "its terminal is gone");
    view.update(cx, |s, cx| {
        let run = s.data.as_mut().unwrap().projects[0].threads.iter_mut().find(|t| is_run(t)).unwrap();
        let sub = run.subs.iter_mut().find(|t| t.head.pane == "%3").unwrap();
        std::sync::Arc::make_mut(sub.pane.as_mut().unwrap()).alive = Some(true);
        sub.state = State::Idle;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("run-open-draft-plan").is_none(), "one at rest is only just being closed");
    view.update(cx, |s, cx| {
        let run = s.data.as_mut().unwrap().projects[0].threads.iter_mut().find(|t| is_run(t)).unwrap();
        run.subs.iter_mut().find(|t| t.head.pane == "%3").unwrap().state = State::Waiting;
        cx.notify();
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| assert!(s.inbox_items().iter().any(|i| i.key == ThreadKey::Pane("%3".into()) && i.state == State::Waiting)));
    click(cx, "run-open-draft-plan");
    view.read_with(cx, |s, _| assert_eq!(s.selected, Some(ThreadKey::Pane("%3".into()))));
    // And back by the name over it.
    click(cx, "parent-0");
    view.read_with(cx, |s, _| assert!(s.run().is_some()));
}

/// The walk's: Down and Enter in the Factory menu sent the words to a plain agent.
#[test]
fn the_factory_menu_has_the_keyboard_and_a_start_keeps_the_words_typed_since() {
    let garden = Garden::new("keys");
    std::fs::create_dir_all(garden.0.join(".mallee")).unwrap();
    std::fs::write(garden.0.join(factory::FILE), factory::BUG_FIX.replace("argv = []", r#"argv = ["sh", "check"]"#)).unwrap();
    garden.commit();
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    view.update(cx, |s, cx| s.open_new_thread(false, "Keep my draft", cx));
    cx.run_until_parked();
    let new = view.read_with(cx, |s, _| s.new_thread.clone()).unwrap();
    click(cx, "chip-workflow");
    settle(cx);
    cx.simulate_input("z 1");
    cx.simulate_keystrokes("down enter");
    settle(cx);
    settle(cx);
    new.read_with(cx, |v, _| {
        assert_eq!((v.words(), v.said()), ("Keep my draft".into(), String::new()), "nothing typed, nothing sent");
        assert!(!v.is_starting() && v.shown_run().is_some(), "a workflow is picked");
    });
    assert!(cx.debug_bounds("new-menu").is_none());
    // From the Branch line a menu takes the keyboard too, and gives it back to the words.
    new.update(cx, |v, cx| v.pick_workflow(Some((factory::Origin::Reviewed, "bug_fix".into())), cx));
    settle(cx);
    settle(cx);
    click(cx, "field-Branch");
    click(cx, "chip-workflow");
    cx.simulate_input("z");
    cx.simulate_keystrokes("escape");
    cx.simulate_input("!");
    settle(cx);
    settle(cx);
    new.read_with(cx, |v, _| assert_eq!(v.words(), "Keep my draft!"));
    // Enter takes the option, and starts no run from the line.
    for chip in ["chip-model", "chip-effort"] {
        click(cx, "field-Branch");
        click(cx, chip);
        cx.simulate_input("z");
        cx.simulate_keystrokes("enter");
        new.read_with(cx, |v, cx| assert!(v.menu.is_none() && v.said().is_empty() && !v.is_starting() && v.shown_run().is_some_and(|p| p.input.branch.as_deref() == Some("keep-my-draft")), "{:?}", v.up_to_date(cx)));
    }
    // A start that fails gives the words back, before those typed since; one that works leaves only those.
    let mut run = waiting();
    run.root = garden.0.to_string_lossy().into();
    for (result, left) in [(Err("No room".to_owned()), "Keep my draft!\nand this"), (Ok(run), "and this")] {
        new.update(cx, |v, cx| v.starts_with("Keep my draft!", result, cx));
        assert!(new.read_with(cx, |v, _| v.is_starting() && v.words().is_empty()));
        cx.simulate_input("and this");
        settle(cx);
        new.read_with(cx, |v, _| assert_eq!(v.words(), left));
    }
    // The run is shown, and the page with those words is kept.
    view.read_with(cx, |s, _| assert!(s.run().is_some() && s.kept_new.contains(&new)));
}

#[test]
fn a_run_takes_the_branch_named_for_a_new_worktree() {
    let garden = Garden::new("branch");
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    view.update(cx, |s, cx| s.open_new_thread(false, "Keep my draft", cx));
    let new = view.read_with(cx, |s, _| s.new_thread.clone()).unwrap();
    until(cx, |cx| new.read_with(cx, |v, _| !v.trees.is_empty()));
    let make = |cx: &mut VisualTestContext, branch: &str| {
        click(cx, "chip-checkout");
        cx.simulate_input(branch);
        click(cx, "worktrees-new");
        until(cx, |cx| {
            cx.simulate_keystrokes("enter");
            cx.debug_bounds("worktree-picker").is_none()
        });
    };
    let branch = |cx: &mut VisualTestContext| {
        until(cx, |cx| new.read_with(cx, |v, cx| v.up_to_date(cx)));
        new.read_with(cx, |v, _| v.shown_run().unwrap_or_else(|| panic!("{:?}", v.why_not())).input.branch)
    };
    // The worktree named first, then the workflow; and the other way round.
    make(cx, "keep-it");
    new.update(cx, |v, cx| v.pick_workflow(Some((factory::Origin::Template, "bug_fix".into())), cx));
    assert_eq!(branch(cx).as_deref(), Some("keep-it"));
    make(cx, "or-this");
    assert_eq!(branch(cx).as_deref(), Some("or-this"));
    // Factory off: the worktree is an agent's to be made again, and not left out without a word.
    let tree = |cx: &mut VisualTestContext| new.read_with(cx, |v, _| v.new_tree().cloned());
    let pick = |cx: &mut VisualTestContext, workflow| {
        new.update(cx, |v, cx| v.pick_workflow(workflow, cx));
        settle(cx);
    };
    assert_eq!(tree(cx), None);
    pick(cx, None);
    assert_eq!(tree(cx).as_deref(), Some("or-this"));
    // A review makes none, and says so.
    pick(cx, Some((factory::Origin::BuiltIn, factory::REVIEW_ONLY.into())));
    until(cx, |cx| new.read_with(cx, |v, cx| v.up_to_date(cx)));
    make(cx, "and-that");
    new.read_with(cx, |v, _| assert!(v.new_tree().is_none() && v.said().contains("makes no worktree"), "{}", v.said()));
    pick(cx, None);
    assert_eq!(tree(cx).as_deref(), Some("and-that"));
}

/// A run has no terminal of its own: the worktree it asks from was among those without agents.
#[test]
fn a_runs_worktree_has_its_mark_while_it_works_or_asks() {
    let garden = Garden::new("mark");
    garden.git(&["worktree", "add", "-q", "-b", "side", "side"]);
    let root = garden.0.to_string_lossy().into_owned();
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    let mut run = waiting();
    (run.root, run.worktree) = (root.clone(), Some(format!("{root}/side")));
    run.steps.iter_mut().flat_map(|s| &mut s.attempts).for_each(|a| a.sub = None);
    for (state, waits, works) in [(RunState::NeedsYou, 1, 0), (RunState::Working, 0, 1), (RunState::Stopped { why: "you".into() }, 0, 0)] {
        run.state = state;
        took(&view, &mut run, cx);
        view.update(cx, |s, cx| s.narrow(&root, cx));
        let side = view.read_with(cx, |s, _| s.worktree_entries().into_iter().find(|e| e.name == "side").unwrap());
        assert_eq!((side.waiting, side.running, side.agents.is_empty()), (waits, works, waits + works == 0));
    }
}

#[test]
fn a_list_narrowed_to_a_worktree_hides_no_question_and_no_run_just_started() {
    let garden = Garden::new("narrow");
    garden.git(&["worktree", "add", "-q", "-b", "side", "side"]);
    let root = garden.0.to_string_lossy().into_owned();
    let side = format!("{root}/side");
    let mut app = TestAppContext::single();
    let (view, cx) = garden_shell(&mut app, &garden);
    view.update(cx, |s, _| s.data.as_mut().unwrap().projects[0].threads.push(listed("%2", "draft-repro", State::Waiting)));
    let mut run = waiting();
    (run.root, run.worktree) = (root.clone(), Some(root.clone()));
    took(&view, &mut run, cx);
    view.update(cx, |s, cx| s.narrow(&side, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("Keep my draft").is_none(), "another worktree's is not listed");
    // A thread there that was hidden for good is folded away in its own row, not gone.
    view.update(cx, |s, cx| {
        let mut old = listed("%7", "Try the old diff view", State::Idle);
        (old.head.id, old.head.cwd) = ("old-1".into(), side.clone());
        s.data.as_mut().unwrap().projects[0].threads.push(old);
        s.marks.archived = vec!["old-1".into()];
        s.place_agents(cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("Try the old diff view").is_none());
    click(cx, "Archived");
    assert!(cx.debug_bounds("Try the old diff view").is_some());
    // The run's question, and that of an agent of it.
    let asks: Vec<_> = view.read_with(cx, |s, _| s.inbox_items().into_iter().filter(|i| i.state == State::Waiting).map(|i| i.key).collect());
    assert!(asks.contains(&key(&run)) && asks.contains(&ThreadKey::Pane("%2".into())), "{asks:?}");
    assert!(cx.debug_bounds("state-inbox").is_some());
    // One started here works in a worktree of its own: the list shows them all again, with it.
    let mut new = run.clone();
    (new.id, new.thread, new.worktree) = ("ffffffff".into(), "factory:ffffffff".into(), None);
    view.update(cx, |s, cx| s.open_new_thread(false, "", cx));
    let page = view.read_with(cx, |s, _| s.new_thread.clone()).unwrap();
    page.update(cx, |v, cx| v.starts_with("Keep my draft", Ok(new.clone()), cx));
    settle(cx);
    view.read_with(cx, |s, _| assert!(s.worktree_filter().is_none() && s.selected == Some(key(&new))));
    // One that reviews a worktree is listed with it.
    view.update(cx, |s, cx| s.narrow(&side, cx));
    (new.id, new.thread, new.worktree) = ("eeeeeeee".into(), "factory:eeeeeeee".into(), Some(side.clone()));
    view.update(cx, |s, cx| s.open_new_thread(false, "", cx));
    let page = view.read_with(cx, |s, _| s.new_thread.clone()).unwrap();
    page.update(cx, |v, cx| v.starts_with("Look at it", Ok(new.clone()), cx));
    settle(cx);
    view.read_with(cx, |s, _| assert!(s.worktree_filter().is_some() && s.selected == Some(key(&new))));
    assert!(cx.debug_bounds("Keep my draft").is_some());
}
